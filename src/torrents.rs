//! Motor BitTorrent nativo (magnet + .torrent) sobre librqbit — By Eric V. Gramunt
//!
//! librqbit es un cliente BitTorrent en Rust puro (Apache-2.0), embebido como
//! librería: DHT (para que los magnet funcionen sin tracker), trackers UDP/HTTP,
//! uTP, PEX y UPnP para abrir el puerto en el router. No hay proceso externo ni
//! Python — encaja con la filosofía «todo integrado» de la app.
//!
//! Diseño deliberadamente aislado del resto del motor de descargas: los torrents
//! tienen su propio ciclo de vida (enjambre, seeding, ratio) que no cabe en el
//! modelo «una URL → un archivo» de la cola HTTP. Aquí se envuelve librqbit en
//! una fachada mínima que la UI consulta cada frame.
//!
//! `stats()` de librqbit es SÍNCRONO (devuelve una instantánea), así que el
//! progreso se lee directo en el pintado, sin canal de eventos.

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use librqbit::limits::LimitsConfig;
use librqbit::{AddTorrent, AddTorrentOptions, Session, SessionOptions, SessionPersistenceConfig, TorrentStatsState};

/// Texto en el idioma activo. Estos mensajes nacen dentro de tareas async, que
/// no tienen acceso a los ajustes, de ahí el idioma global de `i18n`.
fn m(es: &'static str, en: &'static str) -> &'static str {
    if crate::i18n::lang() == crate::i18n::Lang::Es { es } else { en }
}

/// Un torrent gestionado, tal como lo necesita la UI.
#[derive(Clone)]
pub struct Handle {
    /// Identificador interno asignado por la app (para la lista de la UI)
    pub id: u64,
    /// Handle real de librqbit
    pub inner: Arc<librqbit::ManagedTorrent>,
    /// Nombre mostrado (se rellena en cuanto se conocen los metadatos)
    pub name: String,
}

/// Instantánea de estado para pintar una fila. Todo derivado de `stats()`.
pub struct Snapshot {
    pub state: State,
    pub error: Option<String>,
    pub progress: f32, // 0.0..=1.0
    pub downloaded: u64,
    pub total: u64,
    pub uploaded: u64,
    pub finished: bool,
    /// Peers conectados en este momento (0 si el torrent no está «vivo»).
    /// BitTorrent no distingue seeders de leechers a nivel agregado sin
    /// inspeccionar cada peer, así que se muestra el total conectado.
    pub peers: usize,
}

#[derive(PartialEq, Clone, Copy)]
pub enum State {
    Initializing,
    Live,
    Paused,
    Error,
}

impl Handle {
    /// Lee el estado actual (barato y síncrono).
    pub fn snapshot(&self) -> Snapshot {
        let s = self.inner.stats();
        let total = s.total_bytes.max(1);
        // Peers conectados: solo disponibles cuando el torrent está «vivo».
        let peers = s.live.as_ref().map(|l| l.snapshot.peer_stats.live).unwrap_or(0);
        Snapshot {
            state: match s.state {
                TorrentStatsState::Initializing => State::Initializing,
                TorrentStatsState::Live => State::Live,
                TorrentStatsState::Paused => State::Paused,
                TorrentStatsState::Error => State::Error,
            },
            error: s.error,
            progress: (s.progress_bytes as f32 / total as f32).clamp(0.0, 1.0),
            downloaded: s.progress_bytes,
            total: s.total_bytes,
            uploaded: s.uploaded_bytes,
            finished: s.finished,
            peers,
        }
    }

    /// Nombre real del torrent si ya se conocen los metadatos, o el provisional.
    pub fn display_name(&self) -> String {
        // El nombre definitivo aparece en los metadatos una vez resueltos.
        let n = self.inner.name();
        match n {
            Some(name) if !name.is_empty() => name,
            _ => self.name.clone(),
        }
    }
}

/// Fachada del cliente BitTorrent. Se crea de forma perezosa (la primera vez
/// que el usuario añade un torrent) para no arrancar DHT si no se usa.
pub struct Client {
    session: Arc<Session>,
}

/// Límites de velocidad en KiB/s (0 = sin límite), como los guarda la app.
#[derive(Clone, Copy, Default)]
pub struct Limits {
    pub download_kbps: u32,
    pub upload_kbps: u32,
}

impl Limits {
    fn to_config(self) -> LimitsConfig {
        let bps = |kb: u32| NonZeroU32::new(kb.saturating_mul(1024));
        LimitsConfig {
            download_bps: bps(self.download_kbps),
            upload_bps: bps(self.upload_kbps),
        }
    }
}

impl Client {
    /// Crea la sesión (arranca DHT, escucha en el puerto) con la carpeta base y
    /// los límites de velocidad elegidos por el usuario. Operación async.
    ///
    /// `memoria` es la carpeta donde se recuerdan los torrents entre sesiones;
    /// los que hubiera vuelven solos (ver `recordados`). `None` = no recordar.
    pub async fn new(download_dir: PathBuf, limits: Limits, memoria: Option<PathBuf>) -> anyhow::Result<Self> {
        tokio::fs::create_dir_all(&download_dir).await.ok();
        let opts = SessionOptions {
            ratelimits: limits.to_config(),
            fastresume: memoria.is_some(),
            persistence: memoria.map(|folder| SessionPersistenceConfig::Json { folder: Some(folder) }),
            ..Default::default()
        };
        let session = Session::new_with_opts(download_dir, opts).await?;
        Ok(Self { session })
    }

    /// Los torrents que han vuelto de la sesión anterior, en su orden.
    pub fn recordados(&self) -> Vec<Arc<librqbit::ManagedTorrent>> {
        let mut v: Vec<_> = self.session.with_torrents(|t| t.map(|(id, h)| (id, h.clone())).collect());
        v.sort_by_key(|(id, _)| *id);
        v.into_iter().map(|(_, h)| h).collect()
    }

    /// Añade un magnet, una URL http(s) a un .torrent, o una ruta local .torrent.
    /// `output_folder` fija la carpeta de destino de ESTE torrent (opcional).
    /// Devuelve el handle de librqbit; el `id` lo asigna quien llama.
    pub async fn add(
        &self,
        source: &str,
        output_folder: Option<String>,
    ) -> anyhow::Result<Arc<librqbit::ManagedTorrent>> {
        let src = source.trim();
        let add = if src.starts_with("magnet:") || src.starts_with("http://") || src.starts_with("https://") {
            AddTorrent::from_url(src)
        } else {
            // Ruta local a un archivo .torrent
            let bytes = tokio::fs::read(src).await?;
            AddTorrent::from_bytes(bytes)
        };
        let resp = self
            .session
            .add_torrent(
                add,
                Some(AddTorrentOptions {
                    overwrite: true,
                    output_folder,
                    ..Default::default()
                }),
            )
            .await?;
        resp.into_handle().ok_or_else(|| {
            anyhow::anyhow!(m(
                "no se pudo iniciar el torrent (¿lista solo?)",
                "could not start the torrent (list-only?)",
            ))
        })
    }

    pub async fn pause(&self, h: &Arc<librqbit::ManagedTorrent>) {
        let _ = self.session.pause(h).await;
    }

    pub async fn resume(&self, h: &Arc<librqbit::ManagedTorrent>) {
        let _ = self.session.unpause(h).await;
    }

    /// Elimina el torrent de la sesión. `delete_files` decide si borra lo bajado.
    pub async fn remove(&self, h: &Arc<librqbit::ManagedTorrent>, delete_files: bool) {
        let id = h.id();
        let _ = self.session.delete(id.into(), delete_files).await;
    }
}

/// Prepara la lista de torrents recordados ANTES de abrir la sesión, y dice
/// cuántos hay. Con `en_pausa`, los deja todos parados.
///
/// Se hace sobre el archivo y no después de abrir porque librqbit arranca cada
/// torrent al cargarlo: pausarlos luego ya sería tarde. Y una lista ilegible
/// se aparta con otro nombre, o la sesión no abriría y la pestaña dejaría de
/// funcionar del todo.
pub fn preparar_memoria(carpeta: &Path, en_pausa: bool) -> usize {
    let ruta = carpeta.join("session.json");
    let Ok(texto) = std::fs::read_to_string(&ruta) else { return 0 };
    let leida = serde_json::from_str::<serde_json::Value>(&texto).ok();
    let Some((mut json, n)) = leida.and_then(|j| j.get("torrents")?.as_object().map(|t| t.len()).map(|n| (j, n))) else {
        let _ = std::fs::rename(&ruta, carpeta.join("session.json.danada"));
        return 0;
    };
    if en_pausa {
        if let Some(t) = json["torrents"].as_object_mut() {
            for v in t.values_mut() {
                v["is_paused"] = true.into();
            }
        }
        let tmp = carpeta.join("session.json.pausa");
        if std::fs::write(&tmp, json.to_string()).is_ok() {
            let _ = std::fs::rename(&tmp, &ruta);
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limites() -> Limits {
        Limits::default()
    }

    /// Un torrent de un archivo que ya está en disco: no hace falta red.
    async fn torrent_local(dir: &Path) -> PathBuf {
        let datos = dir.join("hola.bin");
        std::fs::write(&datos, vec![7u8; 300_000]).unwrap();
        let t = librqbit::create_torrent(&datos, Default::default()).await.unwrap();
        let ruta = dir.join("hola.torrent");
        std::fs::write(&ruta, t.as_bytes().unwrap()).unwrap();
        ruta
    }

    #[test]
    fn los_torrents_vuelven_en_pausa_y_los_quitados_no() {
        let dir = std::env::temp_dir().join(format!("td-torrents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let memoria = dir.join("memoria");
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let t = torrent_local(&dir).await;
            let salida = Some(dir.to_string_lossy().into_owned());
            {
                let c = Client::new(dir.clone(), limites(), Some(memoria.clone())).await.unwrap();
                assert!(c.recordados().is_empty());
                let h = c.add(t.to_str().unwrap(), salida).await.unwrap();
                assert!(!h.is_paused());
                c.session.stop().await;
            }
            assert_eq!(preparar_memoria(&memoria, true), 1);
            let c = Client::new(dir.clone(), limites(), Some(memoria.clone())).await.unwrap();
            let v = c.recordados();
            assert_eq!(v.len(), 1);
            assert!(v[0].is_paused());
            assert_eq!(v[0].name().as_deref(), Some("hola.bin"));
            c.remove(&v[0], false).await;
            c.session.stop().await;
            assert_eq!(preparar_memoria(&memoria, true), 0);
            assert!(dir.join("hola.bin").exists());
        });
        std::fs::write(memoria.join("session.json"), "{\"torr").unwrap();
        assert_eq!(preparar_memoria(&memoria, true), 0);
        assert!(!memoria.join("session.json").exists() && memoria.join("session.json.danada").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
