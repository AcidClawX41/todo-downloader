//! Motor BitTorrent nativo (magnet + .torrent) sobre librqbit — By Eric V. Gramunt
//!
//! librqbit es un cliente BitTorrent en Rust puro (Apache-2.0), embebido como
//! librería: DHT, trackers UDP/HTTP, uTP, PEX y UPnP. No hay proceso externo.
//! Se usa una copia con cuatro cambios (ver `vendor/CAMBIOS.md`).
//!
//! Los torrents tienen su propio ciclo de vida (enjambre, compartir, ratio),
//! que no cabe en el modelo «una URL → un archivo» de la cola HTTP. Aquí se
//! envuelve librqbit en una fachada mínima que la interfaz consulta cada frame
//! (ver `torrents_ui.rs`): `stats()` es síncrono, sin canal de eventos.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use librqbit::limits::LimitsConfig;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ConnectionOptions, ListenerMode, ListenerOptions, ManagedTorrent,
    Session, SessionOptions, SessionPersistenceConfig, TorrentStatsState,
};
use serde::{Deserialize, Serialize};

use crate::router;

/// Texto en el idioma activo. Estos mensajes nacen dentro de tareas async, que
/// no tienen acceso a los ajustes, de ahí el idioma global de `i18n`.
use crate::msg_lang as m;

/// Qué hacer con un torrent cuando ya está entero.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum AlTerminar {
    Compartir,
    /// Hasta haber subido tantas centésimas de lo que ocupa (100 = lo mismo).
    Hasta(u32),
    Parar,
}

impl Opciones {
    /// Con una VPN elegida no: abriría la conexión de casa, que es la que se
    /// quiere tapar.
    pub fn pide_router(&self) -> bool {
        self.upnp && self.entrantes && self.adaptador.is_empty()
    }
}

impl AlTerminar {
    /// ¿Ya ha compartido lo que se quería, uno que está entero?
    pub fn cumplido(self, subido: u64, total: u64) -> bool {
        match self {
            Self::Compartir => false,
            Self::Parar => true,
            Self::Hasta(r) => subido as f64 >= total as f64 * f64::from(r) / 100.0,
        }
    }
}

/// Cómo se conecta el cliente. Cambiarlo exige volver a abrir la sesión.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Opciones {
    /// Buscar a otros sin tracker. Lo que hace que un magnet suelto funcione,
    /// y también lo que apunta tu dirección en una red pública.
    pub dht: bool,
    pub trackers: bool,
    /// Anunciarse por la red local.
    pub lan: bool,
    /// Aceptar que otros se conecten a este ordenador.
    pub entrantes: bool,
    /// Pedir al router que abra el puerto.
    pub upnp: bool,
    /// 0 = el que dé el sistema.
    pub puerto: u16,
    /// Ir por el proxy de Ajustes, que ha de ser SOCKS5.
    pub proxy: bool,
    /// Nombre del adaptador de red de la VPN. Vacío = cualquiera.
    pub adaptador: String,
    /// Direcciones que no se quieren ver: archivo o URL, en formato P2P.
    pub bloqueo: String,
    pub al_terminar: AlTerminar,
}

impl Default for Opciones {
    fn default() -> Self {
        Self {
            dht: true,
            trackers: true,
            lan: false,
            entrantes: true,
            // Abrir puertos del router sin que nadie lo haya pedido, no.
            upnp: false,
            puerto: 0,
            proxy: false,
            adaptador: String::new(),
            bloqueo: String::new(),
            al_terminar: AlTerminar::Compartir,
        }
    }
}

/// Un torrent gestionado, tal como lo necesita la UI.
#[derive(Clone)]
pub struct Handle {
    /// Identificador interno asignado por la app (para la lista de la UI)
    pub id: u64,
    /// Handle real de librqbit
    pub inner: Arc<ManagedTorrent>,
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
    /// Subido desde que se puso en marcha. El acumulado, en `Compartido`.
    pub uploaded: u64,
    pub finished: bool,
    /// Conectados ahora: los que lo tienen entero y los que no.
    pub semillas: usize,
    pub clientes: usize,
    /// Bytes por segundo, contando lo que llega y no los trozos ya comprobados:
    /// en un torrent grande pasan muchos segundos entre uno y otro.
    pub baja: f64,
    pub sube: f64,
}

#[derive(PartialEq, Clone, Copy)]
pub enum State {
    Initializing,
    Live,
    Paused,
    Error,
}

/// Otro ordenador del enjambre, conectado.
pub struct Par {
    pub direccion: String,
    pub programa: String,
    /// 1.0 = lo tiene entero: es una semilla.
    pub tiene: f32,
    /// Lo que nos ha mandado y lo que le hemos mandado.
    pub bajado: u64,
    pub subido: u64,
    pub via: String,
}

/// Un archivo de dentro del torrent.
pub struct Archivo {
    /// Su número en el torrent.
    pub n: usize,
    pub nombre: String,
    pub bytes: u64,
    pub bajado: u64,
    pub elegido: bool,
}

impl Handle {
    /// Para pasárselo a otro. `None` si es de un tracker privado: su dirección
    /// lleva la clave de cada uno, y sin ella no se encuentra a nadie.
    pub fn magnet(&self) -> Option<String> {
        if self.inner.with_metadata(|m| m.info.info().private).unwrap_or(false) {
            return None;
        }
        let mut u = reqwest::Url::parse("magnet:").ok()?;
        let mut q = u.query_pairs_mut();
        q.append_pair("dn", &self.display_name());
        let mut trackers: Vec<_> = self.inner.shared().trackers.iter().map(|t| t.as_str()).collect();
        trackers.sort_unstable();
        q.extend_pairs(trackers.iter().map(|t| ("tr", t)));
        drop(q);
        // El + de los espacios no lo entienden todos.
        Some(format!("magnet:?xt=urn:btih:{}&{}", self.hash(), u.query()?.replace('+', "%20")))
    }

    /// Lee el estado actual (barato y síncrono).
    pub fn snapshot(&self) -> Snapshot {
        let s = self.inner.stats();
        let total = s.total_bytes.max(1);
        let pares = self.pares();
        let semillas = pares.iter().filter(|p| p.tiene >= 1.0).count();
        Snapshot {
            state: match s.state {
                TorrentStatsState::Initializing { .. } => State::Initializing,
                TorrentStatsState::Live => State::Live,
                TorrentStatsState::Paused => State::Paused,
                TorrentStatsState::Error => State::Error,
            },
            error: s.error.as_deref().map(explicar),
            // Con solo archivos vacíos no hay nada que contar, y está entero.
            progress: if s.finished { 1.0 } else { (s.progress_bytes as f64 / total as f64).clamp(0.0, 1.0) as f32 },
            downloaded: s.progress_bytes,
            total: s.total_bytes,
            uploaded: s.uploaded_bytes,
            finished: s.finished,
            semillas,
            clientes: pares.len() - semillas,
            baja: s.live.as_ref().map_or(0.0, |l| l.download_speed.mbps * 1024.0 * 1024.0),
            sube: s.live.as_ref().map_or(0.0, |l| l.upload_speed.mbps * 1024.0 * 1024.0),
        }
    }

    /// Nombre real del torrent si ya se conocen los metadatos, o el provisional.
    pub fn display_name(&self) -> String {
        self.inner.name().filter(|n| !n.is_empty()).unwrap_or_else(|| self.name.clone())
    }

    pub fn hash(&self) -> String {
        self.inner.info_hash().as_string()
    }

    /// Con quién está conectado ahora mismo.
    pub fn pares(&self) -> Vec<Par> {
        let Some(vivo) = self.inner.live() else { return Vec::new() };
        // Si los dos se llaman a la vez quedan dos conexiones con el mismo, y
        // contarlas aparte diría que hay el doble de gente. Primero la que
        // hicimos nosotros: en la otra, el puerto no es el suyo.
        let mut conexiones: Vec<_> = vivo.per_peer_stats_snapshot(Default::default()).peers.into_iter().collect();
        conexiones.sort_by_key(|(_, p)| p.counters.incoming_connections > 0);
        let mut v: Vec<Par> = Vec::with_capacity(conexiones.len());
        let mut visto: HashMap<String, usize> = HashMap::new();
        for (direccion, p) in conexiones {
            let quien = p.peer_id.unwrap_or_else(|| direccion.clone());
            if let Some(ya) = visto.get(&quien).and_then(|i| v.get_mut(*i)) {
                ya.bajado += p.counters.fetched_bytes;
                ya.subido += p.counters.uploaded_bytes;
                ya.tiene = ya.tiene.max(p.have.unwrap_or(0.0));
                continue;
            }
            visto.insert(quien, v.len());
            v.push(Par {
                direccion,
                programa: p.client_name.unwrap_or_default(),
                tiene: p.have.unwrap_or(0.0),
                bajado: p.counters.fetched_bytes,
                subido: p.counters.uploaded_bytes,
                via: p.conn_kind.map(|k| k.to_string().to_uppercase()).unwrap_or_default(),
            });
        }
        // Por dirección: ordenar por velocidad haría bailar la lista.
        v.sort_by(|a, b| a.direccion.cmp(&b.direccion));
        v
    }

    /// Por nombre, que es como se busca uno; dentro del torrent van en el orden
    /// en que los puso quien lo hizo.
    pub fn archivos(&self) -> Vec<Archivo> {
        let progreso = self.inner.stats().file_progress;
        let elegidos = self.inner.only_files();
        let mut v: Vec<Archivo> = self
            .inner
            .with_metadata(|m| {
                m.file_infos
                    .iter()
                    .enumerate()
                    // Los de relleno solo cuadran el tamaño de las piezas.
                    .filter(|(_, f)| !f.attrs.padding)
                    .map(|(n, f)| Archivo {
                        n,
                        nombre: f.relative_filename.to_string_lossy().into_owned(),
                        bytes: f.len,
                        bajado: progreso.get(n).copied().unwrap_or(0),
                        elegido: elegidos.as_ref().is_none_or(|e| e.contains(&n)),
                    })
                    .collect()
            })
            .unwrap_or_default();
        por_nombre(&mut v);
        v
    }
}

impl Archivo {
    /// Qué parte se tiene. Uno vacío está entero, no al 0 %.
    pub fn parte(&self) -> f32 {
        if self.bytes == 0 { 1.0 } else { (self.bajado as f64 / self.bytes as f64) as f32 }
    }
}

fn por_nombre(v: &mut [Archivo]) {
    v.sort_by_cached_key(|a| a.nombre.to_lowercase());
}

/// El error del motor, dicho para quien lo lee: casi siempre es que falta el
/// archivo o que no queda sitio. Lo demás, la primera línea y la causa.
fn explicar(e: &str) -> String {
    if let Some(n) = e.lines().next().and_then(|l| l.strip_prefix("missing file: ")) {
        return crate::i18n::torrent_falta(n);
    }
    // Con el disco lleno también falla crear la carpeta, y eso va antes.
    // ENOSPC y EDQUOT; ERROR_HANDLE_DISK_FULL y ERROR_DISK_FULL.
    let lleno: &[&str] = if cfg!(windows) { &["(os error 39)", "(os error 112)"] } else { &["(os error 28)", "(os error 122)", "(os error 69)"] };
    if lleno.iter().any(|c| e.contains(c)) {
        return m("No queda sitio en el disco. Libera espacio y pulsa ▶ para seguir.", "The disk is full. Free some space and press ▶ to go on.").into();
    }
    if let Some(n) = e.lines().next().and_then(|l| l.strip_prefix("no folder: ")) {
        return crate::i18n::sin_carpeta(n);
    }
    // Lo que sigue a «Stack backtrace» no le sirve a nadie en pantalla.
    let e = e.split("\n\nStack backtrace").next().unwrap_or(e);
    let mut l = e.lines().map(str::trim).filter(|l| !l.is_empty() && *l != "Caused by:");
    match (l.next(), l.next_back()) {
        // Las causas vienen numeradas.
        (Some(a), Some(b)) => format!("{a}: {}", b.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start_matches(": ")),
        (Some(a), None) => a.into(),
        _ => String::new(),
    }
}

/// Un error al añadir, dicho igual que los de la lista.
pub fn decir(e: &anyhow::Error) -> String {
    explicar(&format!("{e:?}"))
}

/// Bytes libres donde está (o estará) esa carpeta. `None` si no se sabe.
pub fn libre_en(carpeta: &Path) -> Option<u64> {
    let hay = carpeta.ancestors().find(|p| p.is_dir())?;
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let ruta = std::ffi::CString::new(hay.as_os_str().as_bytes()).ok()?;
        let mut s = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        // SAFETY: la ruta acaba en cero y `s` solo se lee si la llamada ha ido bien.
        let s = unsafe { (libc::statvfs(ruta.as_ptr(), s.as_mut_ptr()) == 0).then(|| s.assume_init())? };
        #[allow(clippy::unnecessary_cast, clippy::useless_conversion)] // en macOS son de otro tamaño
        Some(u64::from(s.f_bavail) * s.f_frsize as u64)
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let ruta: Vec<u16> = hay.as_os_str().encode_wide().chain([0]).collect();
        let mut libre = 0u64;
        // SAFETY: la ruta acaba en cero y los otros dos datos son opcionales.
        let bien = unsafe {
            windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(ruta.as_ptr(), &mut libre, std::ptr::null_mut(), std::ptr::null_mut())
        };
        (bien != 0).then_some(libre)
    }
}

/// Lo que hay dentro de un torrent que todavía no se ha añadido.
pub struct Contenido {
    pub nombre: String,
    pub archivos: Vec<Archivo>,
    hash: librqbit::dht::Id20,
    bytes: Vec<u8>,
    vistos: Vec<SocketAddr>,
}

/// Lo que sale de mirar uno.
pub enum Visto {
    /// Ya está en la lista.
    Ya(Arc<ManagedTorrent>),
    Nuevo(Contenido),
}

fn es_magnet(s: &str) -> bool {
    s.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("magnet:"))
}

/// `MAGNET:` y `HTTP:` valen igual, y el motor solo los conoce en minúsculas.
fn en_minusculas(url: &str) -> String {
    match url.split_once(':') {
        Some((e, resto)) => format!("{}:{resto}", e.to_ascii_lowercase()),
        None => url.into(),
    }
}

impl Contenido {
    #[cfg(test)]
    pub fn de_prueba(nombre: &str, archivos: Vec<Archivo>) -> Self {
        Self { nombre: nombre.into(), archivos, hash: Default::default(), bytes: Vec::new(), vistos: Vec::new() }
    }


    /// Lo que mide lo elegido.
    pub fn elegido(&self) -> u64 {
        self.archivos.iter().filter(|a| a.elegido).map(|a| a.bytes).sum()
    }
}

/// Fachada del cliente BitTorrent. Se crea de forma perezosa (la primera vez
/// que el usuario añade un torrent) para no arrancar DHT si no se usa.
pub struct Client {
    session: Arc<Session>,
    /// Cuántos de los recordados no se han podido leer.
    pub perdidos: usize,
    router: std::sync::Mutex<Option<router::Puerto>>,
}

/// Límites de velocidad en KiB/s (0 = sin límite), como los guarda la app.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Limits {
    pub download_kbps: u32,
    pub upload_kbps: u32,
}

impl Limits {
    fn to_config(self) -> LimitsConfig {
        let bps = |kb: u32| NonZeroU32::new(kb.saturating_mul(1024));
        LimitsConfig { download_bps: bps(self.download_kbps), upload_bps: bps(self.upload_kbps) }
    }
}

/// Adaptadores de red con conexión, para elegir el de la VPN.
pub fn adaptadores() -> Vec<String> {
    use network_interface::{Addr, NetworkInterface, NetworkInterfaceConfig};
    let util = |a: &Addr| match a.ip() {
        // Las de «no hay red» que se pone el propio sistema.
        IpAddr::V4(i) => !i.is_link_local() && !i.is_unspecified(),
        IpAddr::V6(i) => !i.is_unicast_link_local() && !i.is_unspecified(),
    };
    let mut v: Vec<String> = NetworkInterface::show()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.internal && i.addr.iter().any(util))
        .map(|i| i.name)
        .collect();
    v.sort();
    v.dedup();
    v
}

/// ¿Se puede usar la red? Sin adaptador elegido, siempre.
pub fn hay_vpn(adaptador: &str) -> bool {
    adaptador.is_empty() || adaptadores().iter().any(|a| a == adaptador)
}

/// La dirección de un adaptador.
#[cfg(not(target_os = "linux"))]
pub fn ipv4_de(adaptador: &str) -> Option<Ipv4Addr> {
    use network_interface::{NetworkInterface, NetworkInterfaceConfig};
    let todos = NetworkInterface::show().ok()?;
    let ips = todos.into_iter().filter(|i| i.name == adaptador).flat_map(|i| i.addr);
    ips.into_iter().find_map(|a| match a.ip() {
        IpAddr::V4(i) if !i.is_link_local() && !i.is_unspecified() => Some(i),
        _ => None,
    })
}

/// Espera a que el adaptador esté (o deje de estar).
pub async fn esperar_vpn(adaptador: &str, que_este: bool) {
    while hay_vpn(adaptador) != que_este {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// Lo que ven los demás y los trackers. Es el programa, nunca quién lo usa.
const PROGRAMA: &str = concat!("Todo Downloader ", env!("CARGO_PKG_VERSION"));

/// El mismo nombre en corto, como lo llevan los clientes BitTorrent delante de
/// su número al azar: «-TD2000-». `TD` no era de ninguno en las listas públicas.
fn identidad() -> librqbit::dht::Id20 {
    let n = |v: &str| v.parse().unwrap_or(0);
    let v = (n(env!("CARGO_PKG_VERSION_MAJOR")), n(env!("CARGO_PKG_VERSION_MINOR")), n(env!("CARGO_PKG_VERSION_PATCH")), 0);
    librqbit::generate_azereus_style(*b"TD", v)
}

fn opciones_de_sesion(o: &Opciones, limits: Limits, proxy: Option<String>, solo_v4: bool) -> SessionOptions {
    let comodin: IpAddr = if solo_v4 { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
    let con_proxy = proxy.is_some();
    SessionOptions {
        // Un SOCKS5 solo lleva TCP. Lo que va por UDP (DHT, uTP, red local) o
        // llega de fuera saldría sin él y enseñaría la dirección de verdad.
        dht: (o.dht && !con_proxy).then(Default::default),
        disable_local_service_discovery: !o.lan || con_proxy,
        listen: (o.entrantes && !con_proxy).then(|| ListenerOptions {
            mode: ListenerMode::TcpAndUtp,
            listen_addr: (comodin, o.puerto).into(),
            // Lo hace `router`, que entiende a más routers y dice cómo ha ido.
            enable_upnp_port_forwarding: false,
            ipv4_only: solo_v4,
            ..Default::default()
        }),
        connect: Some(ConnectionOptions { proxy_url: proxy, ..Default::default() }),
        disable_trackers: !o.trackers,
        // En Windows el motor no sabe atarse a un adaptador; ahí queda la
        // vigilancia, que cierra la sesión si desaparece.
        bind_device_name: (!cfg!(windows) && !o.adaptador.is_empty()).then(|| o.adaptador.clone()),
        blocklist_url: (!o.bloqueo.trim().is_empty()).then(|| url_de_lista(o.bloqueo.trim())),
        ratelimits: limits.to_config(),
        ipv4_only: solo_v4,
        peer_id: Some(identidad()),
        client_name_and_version: Some(PROGRAMA.into()),
        ..Default::default()
    }
}

/// La lista de bloqueo puede ser una dirección o un archivo del ordenador.
fn url_de_lista(t: &str) -> String {
    if t.starts_with("http://") || t.starts_with("https://") {
        return t.into();
    }
    reqwest::Url::from_file_path(t).map_or_else(|_| t.into(), Into::into)
}

impl Client {
    /// Crea la sesión con la carpeta base y lo que haya elegido el usuario.
    ///
    /// `memoria` es la carpeta donde se recuerdan los torrents entre sesiones;
    /// los que hubiera vuelven solos (ver `recordados`). `None` = no recordar.
    pub async fn new(
        download_dir: PathBuf,
        limits: Limits,
        o: Opciones,
        proxy: Option<String>,
        memoria: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        // El motor lleva su propio TLS y hay que decirle con qué cifrar. Falla
        // si ya se le había dicho, y no importa.
        let _ = rustls::crypto::ring::default_provider().install_default();
        tokio::fs::create_dir_all(&download_dir).await.ok();
        // Hay equipos con IPv6 apagado del todo, y ahí ni escuchar deja.
        let solo_v4 = std::net::UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0)).is_err();
        let mut opts = opciones_de_sesion(&o, limits, proxy, solo_v4);
        opts.fastresume = memoria.is_some();
        let habia = memoria.as_ref().map_or(0, |m| preparar_memoria(m, false));
        opts.persistence = memoria.map(|folder| SessionPersistenceConfig::Json { folder: Some(folder) });
        let con_proxy = opts.connect.as_ref().is_some_and(|c| c.proxy_url.is_some());
        let session = Session::new_with_opts(download_dir, opts).await?;
        let puerto = session.listen_addr().map(|a| a.port()).filter(|_| o.pide_router() && !con_proxy);
        let router = puerto.map(|p| router::Puerto::abrir(p, &[router::Via::Tcp, router::Via::Udp]));
        let perdidos = habia.saturating_sub(session.with_torrents(|t| t.count()));
        Ok(Self { session, perdidos, router: std::sync::Mutex::new(router) })
    }

    /// Qué ha contestado el router. `None` si no se le ha pedido nada.
    pub fn router(&self) -> Option<router::Estado> {
        self.router.lock().ok()?.as_ref().map(router::Puerto::estado)
    }

    /// Los torrents que han vuelto de la sesión anterior, en su orden.
    pub fn recordados(&self) -> Vec<Arc<ManagedTorrent>> {
        let mut v: Vec<_> = self.session.with_torrents(|t| t.map(|(id, h)| (id, h.clone())).collect());
        v.sort_by_key(|(id, _)| *id);
        v.into_iter().map(|(_, h)| h).collect()
    }

    pub fn puerto(&self) -> Option<u16> {
        self.session.listen_addr().map(|a| a.port())
    }

    /// Cuántos rangos de direcciones bloquea la lista.
    pub fn bloqueados(&self) -> usize {
        self.session.blocklist.len()
    }

    /// Cambia la velocidad sin tocar lo que está en marcha.
    pub fn limitar(&self, l: Limits) {
        let c = l.to_config();
        self.session.ratelimits.set_download_bps(c.download_bps);
        self.session.ratelimits.set_upload_bps(c.upload_bps);
    }

    /// Mira qué hay dentro sin bajar nada. Con un magnet hay que encontrar
    /// antes a alguien que lo tenga, y eso puede no acabar nunca.
    ///
    /// Admite un magnet, una URL http(s) a un .torrent, o una ruta local.
    /// Como `mirar`, pero primero ve si ya está en la lista.
    pub async fn ver(&self, source: &str) -> anyhow::Result<Visto> {
        // De un magnet se sabe cuál es sin preguntar a nadie: buscándolo no se
        // encuentra a nadie si aquí ya está entero, y se esperaba para siempre.
        let src = source.trim();
        let id = es_magnet(src).then(|| librqbit::Magnet::parse(&en_minusculas(src)).ok()?.as_id20()).flatten();
        if let Some(h) = id.and_then(|i| self.session.get(i.into())) {
            return Ok(Visto::Ya(h));
        }
        let c = self.mirar(src).await?;
        Ok(match self.session.get(c.hash.into()) {
            Some(h) => Visto::Ya(h),
            None => Visto::Nuevo(c),
        })
    }

    pub async fn mirar(&self, source: &str) -> anyhow::Result<Contenido> {
        let src = source.trim();
        let web = |p: &str| src.get(..p.len()).is_some_and(|s| s.eq_ignore_ascii_case(p));
        let add = if es_magnet(src) || web("http://") || web("https://") {
            AddTorrent::from_url(en_minusculas(src))
        } else {
            AddTorrent::from_bytes(tokio::fs::read(src).await?)
        };
        let o = AddTorrentOptions { list_only: true, ..Default::default() };
        let AddTorrentResponse::ListOnly(r) = self.session.add_torrent(add, Some(o)).await? else {
            anyhow::bail!(m("no se pudo leer el torrent", "could not read the torrent"));
        };
        let mut archivos: Vec<Archivo> = r
            .info
            .iter_file_details()
            .enumerate()
            .filter(|(_, f)| !f.attrs().padding)
            .map(|(n, f)| Archivo {
                n,
                nombre: f.filename.to_string(),
                bytes: f.len,
                bajado: 0,
                elegido: r.only_files.as_ref().is_none_or(|e| e.contains(&n)),
            })
            .collect();
        por_nombre(&mut archivos);
        Ok(Contenido {
            nombre: r.info.name().map(|n| n.to_string()).unwrap_or_default(),
            archivos,
            hash: r.info_hash,
            bytes: r.torrent_bytes.to_vec(),
            vistos: r.seen_peers,
        })
    }

    /// Lo añade y empieza. `carpeta` es el destino de ESTE torrent.
    pub async fn add(&self, c: Contenido, carpeta: String) -> anyhow::Result<Arc<ManagedTorrent>> {
        let elegidos: Vec<usize> = c.archivos.iter().filter(|a| a.elegido).map(|a| a.n).collect();
        let o = AddTorrentOptions {
            overwrite: true,
            output_folder: Some(carpeta),
            only_files: (elegidos.len() < c.archivos.len()).then_some(elegidos),
            initial_peers: Some(c.vistos),
            ..Default::default()
        };
        let r = self.session.add_torrent(AddTorrent::from_bytes(c.bytes), Some(o)).await?;
        r.into_handle().ok_or_else(|| anyhow::anyhow!(m("no se pudo iniciar el torrent", "could not start the torrent")))
    }

    pub async fn elegir_archivos(&self, h: &Arc<ManagedTorrent>, elegidos: Vec<usize>) -> anyhow::Result<()> {
        let entero = |h: &ManagedTorrent| h.stats().finished;
        let parado = entero(h) && h.is_paused();
        self.session.update_only_files(h, &elegidos.into_iter().collect()).await?;
        // Pararse al estar entero no es una pausa: si se le piden más, a por ellos.
        if parado && !entero(h) {
            self.resume(h).await;
        }
        Ok(())
    }

    pub async fn pause(&self, h: &Arc<ManagedTorrent>) {
        let _ = self.session.pause(h).await;
    }

    pub async fn resume(&self, h: &Arc<ManagedTorrent>) {
        let _ = self.session.unpause(h).await;
    }

    /// Elimina el torrent de la sesión. `delete_files` decide si borra lo bajado,
    /// y entonces devuelve lo que no se ha podido borrar: en Windows, lo que
    /// tenga abierto otro programa.
    pub async fn remove(&self, h: &Arc<ManagedTorrent>, delete_files: bool) -> Vec<PathBuf> {
        let rutas: Vec<PathBuf> = if delete_files {
            let base = h.output_folder().to_path_buf();
            h.with_metadata(|m| m.file_infos.iter().filter(|f| !f.attrs.padding).map(|f| base.join(&f.relative_filename)).collect()).unwrap_or_default()
        } else {
            Vec::new()
        };
        let _ = self.session.delete(h.id().into(), delete_files).await;
        rutas.into_iter().filter(|r| r.exists()).collect()
    }

    /// Corta toda conexión, DHT incluida. Lo recordado no cambia: al volver a
    /// abrir, lo que bajaba sigue bajando.
    pub async fn parar(&self) {
        if let Ok(mut r) = self.router.lock() {
            *r = None;
        }
        self.session.stop().await;
    }
}

/// Cuánto se ha compartido de cada torrent, contando otras veces que se abrió
/// la aplicación: el motor empieza de cero cada vez que se pausa.
#[derive(Default)]
pub struct Compartido {
    ruta: Option<PathBuf>,
    total: HashMap<String, u64>,
    visto: HashMap<String, u64>,
    sin_guardar: bool,
}

impl Compartido {
    pub fn abrir(ruta: Option<PathBuf>) -> Self {
        let total = ruta.as_ref().and_then(|r| serde_json::from_slice(&std::fs::read(r).ok()?).ok()).unwrap_or_default();
        Self { ruta, total, ..Default::default() }
    }

    /// Suma lo que marque ahora el contador del motor y devuelve el total.
    pub fn sumar(&mut self, hash: &str, contador: u64) -> u64 {
        let antes = self.visto.insert(hash.into(), contador).unwrap_or(0);
        // Si marca menos, se ha pausado y ha vuelto a empezar.
        let nuevo = if contador >= antes { contador - antes } else { contador };
        if nuevo == 0 {
            return self.total.get(hash).copied().unwrap_or(0);
        }
        self.sin_guardar = true;
        let t = self.total.entry(hash.into()).or_default();
        *t += nuevo;
        *t
    }

    pub fn total(&self, hash: &str) -> u64 {
        self.total.get(hash).copied().unwrap_or(0)
    }

    pub fn olvidar(&mut self, hash: &str) {
        self.visto.remove(hash);
        self.sin_guardar |= self.total.remove(hash).is_some();
    }

    pub fn guardar(&mut self) {
        if !std::mem::take(&mut self.sin_guardar) {
            return;
        }
        if let (Some(r), Ok(j)) = (&self.ruta, serde_json::to_vec(&self.total)) {
            let tmp = r.with_extension("tmp");
            if std::fs::write(&tmp, j).is_ok() {
                let _ = std::fs::rename(&tmp, r);
            }
        }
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

/// Memoria, hilos y archivos abiertos de este programa, para las de aguante.
#[cfg(all(test, target_os = "linux"))]
pub fn gasto() -> String {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let n = |k: &str| s.lines().find_map(|l| l.strip_prefix(k)?.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0);
    let abiertos = std::fs::read_dir("/proc/self/fd").map_or(0, Iterator::count);
    format!("{:.1} MB · {} hilos · {abiertos} abiertos", n("VmRSS:") as f64 / 1024.0, n("Threads:"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const PIEZA: u32 = 65536;

    /// Sin salir de este ordenador.
    fn cerrado() -> Opciones {
        Opciones { dht: false, ..Default::default() }
    }

    fn carpeta(nombre: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("td-torrents-{nombre}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Un torrent de lo que ya está en `que`, dejado al lado.
    async fn torrent_de(que: &Path, trackers: Vec<String>) -> String {
        let o = librqbit::CreateTorrentOptions { trackers, piece_length: Some(PIEZA), ..Default::default() };
        let t = librqbit::create_torrent(que, o, &librqbit::spawn_utils::BlockingSpawner::new(1)).await.unwrap();
        let ruta = que.with_extension("torrent");
        std::fs::write(&ruta, t.as_bytes().unwrap()).unwrap();
        ruta.to_string_lossy().into_owned()
    }

    async fn cliente(dir: &Path, l: Limits, o: Opciones, proxy: Option<String>) -> Client {
        Client::new(dir.to_path_buf(), l, o, proxy, None).await.unwrap()
    }

    fn local(c: &Client) -> SocketAddr {
        (Ipv4Addr::LOCALHOST, c.puerto().unwrap()).into()
    }

    async fn hasta(que: &str, mut f: impl FnMut() -> bool) {
        for _ in 0..200 {
            if f() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("no ha pasado: {que}");
    }

    fn handle(inner: Arc<ManagedTorrent>) -> Handle {
        Handle { id: 0, inner, name: String::new() }
    }

    fn texto(d: &Path) -> String {
        d.to_string_lossy().into_owned()
    }

    #[test]
    fn los_torrents_vuelven_en_pausa_y_los_quitados_no() {
        let dir = carpeta("memoria");
        let memoria = dir.join("memoria");
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            std::fs::write(dir.join("hola.bin"), vec![7u8; 300_000]).unwrap();
            let t = torrent_de(&dir.join("hola.bin"), vec![]).await;
            let abrir = || Client::new(dir.clone(), Limits::default(), cerrado(), None, Some(memoria.clone()));
            {
                let c = abrir().await.unwrap();
                assert!(c.recordados().is_empty());
                let h = c.add(c.mirar(&t).await.unwrap(), texto(&dir)).await.unwrap();
                assert!(!h.is_paused());
                c.parar().await;
            }
            assert_eq!(preparar_memoria(&memoria, true), 1);
            let c = abrir().await.unwrap();
            let v = c.recordados();
            assert_eq!(v.len(), 1);
            assert!(v[0].is_paused());
            assert_eq!(v[0].name().as_deref(), Some("hola.bin"));
            c.remove(&v[0], false).await;
            c.parar().await;
            assert_eq!(preparar_memoria(&memoria, true), 0);
            assert!(dir.join("hola.bin").exists());
        });
        std::fs::write(memoria.join("session.json"), "{\"torr").unwrap();
        assert_eq!(preparar_memoria(&memoria, true), 0);
        assert!(!memoria.join("session.json").exists() && memoria.join("session.json.danada").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Quitarlo de la lista mientras se comprueba, sin borrar los archivos: a la
    /// comprobación se le quitaban de las manos, los daba por perdidos y borraba
    /// el de verdad, creyendo que era el vacío que se crea al abrir.
    #[tokio::test(flavor = "multi_thread")]
    async fn quitarlo_mientras_se_comprueba_no_borra_nada() {
        let dir = carpeta("quitar");
        // Cada una espera un poco más antes de quitarlo; a la vez, que cerrar tarda.
        let vueltas: Vec<_> = (0..100u64)
            .map(|i| {
                let dir = dir.join(i.to_string());
                tokio::spawn(async move {
                    let memoria = dir.join("memoria");
                    std::fs::create_dir_all(&memoria).unwrap();
                    let v = datos(300_000, 1);
                    std::fs::write(dir.join("x.bin"), &v).unwrap();
                    let t = torrent_de(&dir.join("x.bin"), vec![]).await;
                    let abrir = || Client::new(dir.clone(), Limits::default(), cerrado(), None, Some(memoria.clone()));
                    let c = abrir().await.unwrap();
                    let h = c.add(c.mirar(&t).await.unwrap(), texto(&dir)).await.unwrap();
                    hasta("comprobado", || h.stats().finished).await;
                    c.parar().await;
                    let c = abrir().await.unwrap();
                    tokio::time::sleep(Duration::from_micros(i * 100)).await;
                    for h in c.recordados() {
                        c.remove(&h, false).await;
                    }
                    c.parar().await;
                    std::fs::read(dir.join("x.bin")).is_ok_and(|x| x == v)
                })
            })
            .collect();
        let mut perdidos = Vec::new();
        for (i, v) in vueltas.into_iter().enumerate() {
            if !v.await.unwrap() {
                perdidos.push(i);
            }
        }
        assert!(perdidos.is_empty(), "ha desaparecido el archivo: {perdidos:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Pausar y reanudar mientras se comprueba lo que ya hay en el disco, en
    /// cualquier momento: se queda como se ha pedido lo último, y baja.
    #[tokio::test(flavor = "multi_thread")]
    async fn pausar_y_reanudar_durante_la_comprobacion() {
        let dir = carpeta("comprobacion");
        let origen = dir.join("o");
        std::fs::create_dir_all(&origen).unwrap();
        let v: Vec<u8> = (0..6_000_000u32).map(|n| (n.wrapping_mul(2654435761) >> 11) as u8).collect();
        std::fs::write(origen.join("x.bin"), &v).unwrap();
        let t = torrent_de(&origen, vec![]).await;
        let a = cliente(&dir, Limits::default(), cerrado(), None).await;
        let b = cliente(&dir, Limits::default(), cerrado(), None).await;
        let ha = handle(a.add(a.mirar(&t).await.unwrap(), texto(&origen)).await.unwrap());
        hasta("la semilla", || ha.snapshot().finished).await;
        for i in 0..40u64 {
            // La mitad ya está: así la comprobación dura algo.
            let d = dir.join("b");
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("x.bin"), &v[..3_000_000]).unwrap();
            let mut c = b.mirar(&t).await.unwrap();
            c.vistos = vec![local(&a)];
            let h = handle(b.add(c, texto(&d)).await.unwrap());
            let rato = || tokio::time::sleep(Duration::from_micros(i * 700));
            rato().await;
            b.pause(&h.inner).await;
            if i % 2 == 0 {
                rato().await;
            }
            if i % 4 == 3 {
                tokio::time::sleep(Duration::from_millis(150)).await;
                let s = h.inner.stats();
                assert!(h.inner.is_paused() && s.live.is_none() && s.error.is_none(), "{i}: {:?}", s.error);
            }
            b.resume(&h.inner).await;
            // Si se corta la conexión, el motor tarda hasta 20 s en repetir.
            for _ in 0..600 {
                if h.snapshot().finished || h.inner.stats().error.is_some() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let s = h.inner.stats();
            assert!(s.finished, "{i}: en pausa {}, {s:?}", h.inner.is_paused());
            b.remove(&h.inner, true).await;
        }
        a.parar().await;
        b.parar().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Si otro programa puede abrir el archivo sin compartirlo con quien escribe,
    /// que es como lo abren WinRAR y muchos más.
    #[cfg(windows)]
    fn libre_para_otros(r: &Path) -> bool {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(1).open(r).is_ok()
    }

    /// Fuera de Windows no hay ese bloqueo: se mira si se tiene abierto para escribir.
    #[cfg(target_os = "linux")]
    fn libre_para_otros(r: &Path) -> bool {
        use std::os::unix::fs::MetadataExt;
        !abiertos(r).iter().any(|fd| std::fs::symlink_metadata(fd).is_ok_and(|m| m.mode() & 0o200 != 0))
    }

    #[cfg(target_os = "linux")]
    fn abiertos(r: &Path) -> Vec<PathBuf> {
        std::fs::read_dir("/proc/self/fd").unwrap().flatten().map(|e| e.path()).filter(|e| std::fs::read_link(e).is_ok_and(|d| d == r)).collect()
    }

    /// Terminado, lo puede abrir cualquiera aunque se siga compartiendo; en pausa
    /// no se tiene abierto, y al volver se comparte igual.
    #[cfg(any(windows, target_os = "linux"))]
    #[tokio::test(flavor = "multi_thread")]
    async fn lo_terminado_y_lo_pausado_queda_libre() {
        let dir = carpeta("libre");
        let origen = dir.join("o");
        std::fs::create_dir_all(&origen).unwrap();
        let v: Vec<u8> = (0..4_000_000u32).map(|n| (n.wrapping_mul(2654435761) >> 11) as u8).collect();
        std::fs::write(origen.join("x.bin"), &v).unwrap();
        let t = torrent_de(&origen, vec![]).await;
        let a = cliente(&dir, Limits::default(), cerrado(), None).await;
        let b = cliente(&dir, Limits { download_kbps: 1500, upload_kbps: 0 }, cerrado(), None).await;
        let ha = handle(a.add(a.mirar(&t).await.unwrap(), texto(&origen)).await.unwrap());
        hasta("la semilla", || ha.snapshot().finished).await;
        let de = |mut c: Contenido, x: &Client| {
            c.vistos = vec![local(x)];
            c
        };
        let hb = handle(b.add(de(b.mirar(&t).await.unwrap(), &a), texto(&dir.join("b"))).await.unwrap());
        let r = dir.join("b/x.bin");
        hasta("baja algo", || hb.snapshot().state == State::Live && hb.snapshot().progress > 0.1).await;
        assert!(!libre_para_otros(&r), "a medias: {}", hb.snapshot().progress);

        b.pause(&hb.inner).await;
        assert!(!hb.snapshot().finished && libre_para_otros(&r), "a medias y en pausa");
        b.resume(&hb.inner).await;
        b.limitar(Limits::default());
        hasta("bajado", || hb.snapshot().finished).await;
        hasta("libre mientras se comparte", || libre_para_otros(&r)).await;
        assert!(hb.snapshot().state == State::Live && std::fs::read(&r).unwrap() == v);
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            assert_eq!(std::fs::metadata(&r).unwrap().file_attributes() & 0x200, 0, "sigue marcado con huecos");
            assert!(std::fs::remove_file(&r).is_err(), "se deja borrar mientras se comparte");
        }

        b.pause(&hb.inner).await;
        #[cfg(target_os = "linux")]
        assert!(abiertos(&r).is_empty());
        let otro = r.with_extension("otro");
        std::fs::rename(&r, &otro).unwrap();
        std::fs::rename(&otro, &r).unwrap();
        b.resume(&hb.inner).await;
        a.parar().await;
        let c = cliente(&dir, Limits::default(), cerrado(), None).await;
        let hc = handle(c.add(de(c.mirar(&t).await.unwrap(), &b), texto(&dir.join("c"))).await.unwrap());
        hasta("se comparte tras la pausa", || hc.snapshot().finished).await;
        assert!(std::fs::read(dir.join("c/x.bin")).unwrap() == v);

        b.remove(&hb.inner, true).await;
        assert!(!r.exists());
        b.parar().await;
        c.parar().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Borrado por fuera, se dice, y no se vuelve a bajar hasta que se pida:
    /// ni al abrir la aplicación otra vez, ni al reanudar. Y si lo que hay en el
    /// disco ya no es lo que se bajó, no se da por bueno.
    #[tokio::test(flavor = "multi_thread")]
    async fn lo_borrado_por_fuera_no_vuelve_solo() {
        let dir = carpeta("borrado");
        let origen = dir.join("o");
        std::fs::create_dir_all(&origen).unwrap();
        let v: Vec<u8> = (0..3_000_000u32).map(|n| (n.wrapping_mul(2654435761) >> 11) as u8).collect();
        std::fs::write(origen.join("x.bin"), &v).unwrap();
        let t = torrent_de(&origen, vec![]).await;
        let a = cliente(&dir, Limits::default(), cerrado(), None).await;
        let ha = handle(a.add(a.mirar(&t).await.unwrap(), texto(&origen)).await.unwrap());
        hasta("la semilla", || ha.snapshot().finished).await;
        let r = dir.join("b/x.bin");
        let memoria = dir.join("memoria");
        let abrir = || Client::new(dir.clone(), Limits::default(), cerrado(), None, Some(memoria.clone()));

        let b = abrir().await.unwrap();
        let mut c = b.mirar(&t).await.unwrap();
        c.vistos = vec![local(&a)];
        let h = handle(b.add(c, texto(&dir.join("b"))).await.unwrap());
        hasta("bajado", || h.snapshot().finished).await;
        b.parar().await;

        // Cerrada la aplicación, se borra.
        std::fs::remove_file(&r).unwrap();
        let b = abrir().await.unwrap();
        let h = handle(b.recordados().remove(0));
        let mirado = |h: &Handle| !matches!(h.snapshot().state, State::Initializing);
        hasta("se ha mirado", || mirado(&h)).await;
        assert!(h.snapshot().state == State::Error && !r.exists(), "al abrir: {:?}, existe {}", h.snapshot().error, r.exists());
        assert!(h.snapshot().error.unwrap().contains("x.bin"));
        std::fs::write(&r, &v).unwrap();
        b.resume(&h.inner).await;
        hasta("devuelto a su sitio, vale", || h.snapshot().finished).await;

        // En pausa, se borra; reanudar lo dice, y volver a pedirlo lo baja.
        b.pause(&h.inner).await;
        std::fs::remove_file(&r).unwrap();
        b.resume(&h.inner).await;
        assert!(h.snapshot().state == State::Error && !r.exists(), "al reanudar: existe {}", r.exists());
        b.resume(&h.inner).await;
        hasta("empieza de cero", || h.snapshot().state == State::Live).await;
        assert!(!h.snapshot().finished && r.exists());
        b.remove(&h.inner, true).await;

        // Mide lo mismo, pero no es lo mismo.
        std::fs::create_dir_all(dir.join("b")).unwrap();
        std::fs::write(&r, &v).unwrap();
        let h = handle(b.add(b.mirar(&t).await.unwrap(), texto(&dir.join("b"))).await.unwrap());
        hasta("ya estaba", || h.snapshot().finished).await;
        b.parar().await;
        std::fs::write(&r, vec![0u8; v.len()]).unwrap();
        let b = abrir().await.unwrap();
        let h = handle(b.recordados().remove(0));
        hasta("se ha mirado", || mirado(&h)).await;
        assert!(!h.snapshot().finished, "da por bueno lo que no es");
        a.parar().await;
        b.parar().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Con el disco lleno se para, lo dice, y al hacer sitio ▶ lo termina.
    /// Necesita uno pequeño: `mount -t tmpfs -o size=3m tmpfs /mnt/td`, y
    /// `TD_DISCO=/mnt/td cargo test disco_lleno -- --ignored --nocapture`
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "necesita un disco pequeño"]
    async fn disco_lleno() {
        let disco = PathBuf::from(std::env::var("TD_DISCO").expect("falta TD_DISCO"));
        let dir = carpeta("lleno");
        let origen = dir.join("o");
        std::fs::create_dir_all(&origen).unwrap();
        let v: Vec<u8> = (0..2_000_000u32).map(|n| (n.wrapping_mul(2654435761) >> 11) as u8).collect();
        std::fs::write(origen.join("x.bin"), &v).unwrap();
        let t = torrent_de(&origen, vec![]).await;
        let a = cliente(&dir, Limits::default(), cerrado(), None).await;
        let b = cliente(&dir, Limits::default(), cerrado(), None).await;
        let ha = handle(a.add(a.mirar(&t).await.unwrap(), texto(&origen)).await.unwrap());
        hasta("la semilla", || ha.snapshot().finished).await;
        std::fs::write(disco.join("estorbo"), vec![1u8; 2_000_000]).unwrap();
        let mut c = b.mirar(&t).await.unwrap();
        c.vistos = vec![local(&a)];
        println!("libre {:?}, pide {}", libre_en(&disco), c.elegido());
        let h = handle(b.add(c, texto(&disco)).await.unwrap());
        hasta("se para", || h.snapshot().state == State::Error).await;
        println!("{}", h.snapshot().error.unwrap());
        std::fs::remove_file(disco.join("estorbo")).unwrap();
        b.resume(&h.inner).await;
        hasta("sigue", || h.snapshot().state == State::Live).await;
        println!("al volver: {}", h.snapshot().progress);
        assert!(!h.snapshot().finished);
        a.parar().await;
        b.parar().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Una sesión larga en poco rato: la misma sesión baja, comprueba y quita
    /// un torrent detrás de otro, con pausas por medio. Se mira a mano:
    /// `cargo test --release aguante_torrent -- --ignored --nocapture`
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "de aguante"]
    async fn aguante_torrent() {
        let dir = carpeta("aguante");
        let a = cliente(&dir, Limits::default(), cerrado(), None).await;
        let b = cliente(&dir, Limits::default(), cerrado(), None).await;
        let vueltas = std::env::var("TD_VUELTAS").ok().and_then(|v| v.parse().ok()).unwrap_or(120u32);
        for i in 0..vueltas {
            let origen = dir.join("o");
            std::fs::create_dir_all(&origen).unwrap();
            let v: Vec<u8> = (0..4_000_000u32).map(|n| ((n ^ i).wrapping_mul(2654435761) >> 11) as u8).collect();
            std::fs::write(origen.join("x.bin"), &v).unwrap();
            let t = torrent_de(&origen, vec![]).await;
            let ha = handle(a.add(a.mirar(&t).await.unwrap(), texto(&origen)).await.unwrap());
            hasta("la semilla", || ha.snapshot().finished).await;
            let mut c = b.mirar(&t).await.unwrap();
            c.vistos = vec![local(&a)];
            let hb = handle(b.add(c, texto(&dir.join("b"))).await.unwrap());
            if i % 3 == 0 {
                b.pause(&hb.inner).await;
                b.resume(&hb.inner).await;
            }
            hasta("bajado", || hb.snapshot().finished).await;
            assert!(std::fs::read(dir.join("b/x.bin")).unwrap() == v, "{i}");
            b.remove(&hb.inner, true).await;
            a.remove(&ha.inner, false).await;
            if i % (vueltas / 12).max(1) == 0 || i + 1 == vueltas {
                println!("vuelta {i}: {}", gasto());
            }
        }
        a.parar().await;
        b.parar().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Un enjambre de tres en este ordenador: uno lo tiene entero, otro solo
    /// un archivo, y el tercero baja y mira quién es quién.
    #[tokio::test(flavor = "multi_thread")]
    async fn se_distinguen_las_semillas_y_solo_baja_lo_elegido() {
        let dir = carpeta("enjambre");
        let origen = dir.join("cosas");
        std::fs::create_dir_all(&origen).unwrap();
        for (n, k) in [("a.bin", 1u32), ("b.bin", 3), ("c.bin", 7)] {
            let d: Vec<u8> = (0..1_500_000u32).map(|i| (i.wrapping_mul(2654435761).rotate_left(9) ^ k) as u8).collect();
            std::fs::write(origen.join(n), d).unwrap();
        }
        let t = torrent_de(&origen, vec![]).await;

        let semilla = cliente(&dir, Limits::default(), cerrado(), None).await;
        let hs = handle(semilla.add(semilla.mirar(&t).await.unwrap(), texto(&origen)).await.unwrap());
        hasta("la semilla está entera", || hs.snapshot().finished).await;
        assert!(hs.snapshot().state == State::Live);

        let elegir = |mut c: Contenido, si: &[&str], a: SocketAddr| {
            assert_eq!(c.archivos.iter().map(|a| a.nombre.as_str()).collect::<Vec<_>>(), ["a.bin", "b.bin", "c.bin"]);
            c.archivos.iter_mut().for_each(|a| a.elegido = si.contains(&a.nombre.as_str()));
            c.vistos = vec![a];
            c
        };
        let medio = cliente(&dir, Limits::default(), cerrado(), None).await;
        let c = elegir(medio.mirar(&t).await.unwrap(), &["a.bin"], local(&semilla));
        let hm = handle(medio.add(c, texto(&dir.join("medio"))).await.unwrap());
        hasta("el segundo termina el suyo", || hm.snapshot().finished).await;
        assert!(std::fs::read(dir.join("medio/a.bin")).unwrap() == std::fs::read(origen.join("a.bin")).unwrap());
        // No siempre cero: se baja por piezas enteras, y la que comparte con el
        // archivo elegido trae un trozo. Quién va al lado de quién lo decide el
        // orden en que el disco lista la carpeta.
        let otro = &hm.archivos()[2];
        assert!(!otro.elegido && otro.bajado < PIEZA.into(), "{}", otro.bajado);

        // Despacio, para que dé tiempo a mirar.
        let baja = cliente(&dir, Limits { download_kbps: 700, upload_kbps: 0 }, cerrado(), None).await;
        let mut c = elegir(baja.mirar(&t).await.unwrap(), &["a.bin", "c.bin"], local(&semilla));
        c.vistos.push(local(&medio));
        let h = handle(baja.add(c, texto(&dir.join("baja"))).await.unwrap());
        hasta("ve a los dos", || h.pares().len() == 2 && h.pares().iter().all(|p| p.tiene > 0.0)).await;
        let v = h.pares();
        let de = |a: SocketAddr| v.iter().find(|p| p.direccion.ends_with(&format!(":{}", a.port()))).unwrap();
        assert_eq!(de(local(&semilla)).tiene, 1.0);
        assert!((0.3..0.5).contains(&de(local(&medio)).tiene), "{}", de(local(&medio)).tiene);
        assert!(!v[0].via.is_empty() && v.iter().all(|p| p.programa == PROGRAMA), "{} {}", v[0].programa, v[1].programa);
        let s = h.snapshot();
        assert_eq!((s.semillas, s.clientes), (1, 1));

        // Cambiar de velocidad y de archivos sin parar.
        baja.limitar(Limits::default());
        baja.elegir_archivos(&h.inner, vec![0, 1, 2]).await.unwrap();
        hasta("baja entero", || h.snapshot().finished && h.archivos().iter().all(|a| a.bajado == a.bytes)).await;
        for n in ["a.bin", "b.bin", "c.bin"] {
            assert!(std::fs::read(dir.join("baja").join(n)).unwrap() == std::fs::read(origen.join(n)).unwrap(), "{n}");
        }
        for c in [semilla, medio, baja] {
            c.parar().await;
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Un SOCKS5 mínimo, que cuenta a quién se conecta.
    async fn socks() -> (u16, Arc<std::sync::Mutex<Vec<u16>>>) {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let puerto = l.local_addr().unwrap().port();
        let vistos = Arc::new(std::sync::Mutex::new(Vec::new()));
        let v = vistos.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let v = v.clone();
                tokio::spawn(async move {
                    let mut b = [0u8; 10];
                    s.read_exact(&mut b[..2]).await?;
                    let n = usize::from(b[1]);
                    s.read_exact(&mut b[..n]).await?;
                    s.write_all(&[5, 0]).await?;
                    s.read_exact(&mut b).await?;
                    let p = u16::from_be_bytes([b[8], b[9]]);
                    v.lock().unwrap().push(p);
                    let mut fuera = tokio::net::TcpStream::connect(("127.0.0.1", p)).await?;
                    s.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
                    tokio::io::copy_bidirectional(&mut s, &mut fuera).await
                });
            }
        });
        (puerto, vistos)
    }

    /// Con proxy, NADA sale por su cuenta: ni a los trackers UDP, que es por
    /// donde se escapan muchos clientes.
    /// Los trackers saben qué programa es por el nombre y por el número.
    #[tokio::test(flavor = "multi_thread")]
    async fn el_tracker_ve_el_nombre_del_programa() {
        use tokio::io::AsyncReadExt;
        let dir = carpeta("nombre");
        std::fs::write(dir.join("x.bin"), vec![3u8; 100_000]).unwrap();
        let web = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let t = torrent_de(&dir.join("x.bin"), vec![format!("http://{}/announce", web.local_addr().unwrap())]).await;
        let c = cliente(&dir, Limits::default(), cerrado(), None).await;
        c.add(c.mirar(&t).await.unwrap(), texto(&dir)).await.unwrap();
        let (mut s, _) = tokio::time::timeout(Duration::from_secs(10), web.accept()).await.expect("no pregunta").unwrap();
        let mut b = vec![0u8; 4096];
        let n = s.read(&mut b).await.unwrap();
        let p = String::from_utf8_lossy(&b[..n]).into_owned();
        let corto = String::from_utf8(identidad().0[..8].to_vec()).unwrap();
        assert!(p.replace("%2D", "-").contains(&format!("peer_id={corto}")) && corto.starts_with("-TD"), "{p}");
        assert!(p.contains(&format!("user-agent: {PROGRAMA}\r\n")), "{p}");
        c.parar().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn con_proxy_todo_va_por_el_proxy() {
        let dir = carpeta("proxy");
        std::fs::create_dir_all(dir.join("o")).unwrap();
        std::fs::write(dir.join("o/x.bin"), vec![9u8; 400_000]).unwrap();
        let udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let tracker = format!("udp://{}/announce", udp.local_addr().unwrap());
        let t = torrent_de(&dir.join("o/x.bin"), vec![tracker]).await;
        let semilla = cliente(&dir, Limits::default(), Opciones { trackers: false, ..cerrado() }, None).await;
        let hs = handle(semilla.add(semilla.mirar(&t).await.unwrap(), texto(&dir.join("o"))).await.unwrap());
        hasta("la semilla está entera", || hs.snapshot().finished).await;

        let (puerto, vistos) = socks().await;
        let c = cliente(&dir, Limits::default(), Opciones::default(), Some(format!("socks5h://127.0.0.1:{puerto}"))).await;
        assert!(c.puerto().is_none() && c.session.get_dht().is_none());
        let mut q = c.mirar(&t).await.unwrap();
        q.vistos = vec![local(&semilla)];
        let h = handle(c.add(q, texto(&dir.join("b"))).await.unwrap());
        hasta("baja por el proxy", || h.snapshot().finished).await;
        assert!(vistos.lock().unwrap().contains(&semilla.puerto().unwrap()));
        let mut b = [0u8; 64];
        let espera = Duration::from_millis(1500);
        assert!(tokio::time::timeout(espera, udp.recv(&mut b)).await.is_err(), "ha salido sin el proxy");

        // Y sin proxy sí se le pregunta: la prueba de arriba no mira a ciegas.
        let d = cliente(&dir, Limits::default(), cerrado(), None).await;
        d.add(d.mirar(&t).await.unwrap(), texto(&dir.join("d"))).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), udp.recv(&mut b)).await.expect("el tracker no recibe nada").unwrap();
        for c in [semilla, c, d] {
            c.parar().await;
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Un enjambre con el que probar la aplicación a mano: tres semillas y dos
    /// a medias, durante unos minutos, con el tracker de `TD_TRACKER`.
    /// `TD_TRACKER=http://127.0.0.1:6969/announce cargo test -- --ignored enjambre_para_mirar`
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn enjambre_para_mirar() {
        let Ok(tracker) = std::env::var("TD_TRACKER") else { return };
        let dir = std::env::temp_dir().join("td-enjambre");
        let _ = std::fs::remove_dir_all(&dir);
        let origen = dir.join("Fotos de prueba");
        std::fs::create_dir_all(&origen).unwrap();
        for n in 1..=6u32 {
            let d: Vec<u8> = (0..20_000_000u32).map(|i| (i.wrapping_mul(2654435761).rotate_left(9) ^ n) as u8).collect();
            std::fs::write(origen.join(format!("foto {n}.tif")), d).unwrap();
        }
        let t = torrent_de(&origen, vec![tracker]).await;
        let mut todos = Vec::new();
        for i in 0..5 {
            let c = cliente(&dir, Limits { download_kbps: 0, upload_kbps: 900 }, cerrado(), None).await;
            let mut q = c.mirar(&t).await.unwrap();
            let donde = if i < 3 { origen.clone() } else { dir.join(format!("medio{i}")) };
            if i >= 3 {
                q.archivos.iter_mut().for_each(|a| a.elegido = a.nombre.as_str() < if i == 3 { "foto 2" } else { "foto 4" });
            }
            let h = c.add(q, texto(&donde)).await.unwrap();
            todos.push((c, h));
        }
        println!("listo: {t}");
        tokio::time::sleep(Duration::from_secs(600)).await;
    }

    /// `n` bytes que no se repiten.
    fn datos(n: u32, k: u32) -> Vec<u8> {
        (0..n).map(|i| (i.wrapping_mul(2654435761).rotate_left(9) ^ k) as u8).collect()
    }

    /// Una semilla de lo que haya en `que`, y el .torrent.
    async fn semilla(dir: &Path, que: &Path, l: Limits) -> (Client, String) {
        let t = torrent_de(que, vec![]).await;
        let c = cliente(dir, l, cerrado(), None).await;
        let donde = if que.is_dir() { que } else { que.parent().unwrap() };
        let h = handle(c.add(c.mirar(&t).await.unwrap(), texto(donde)).await.unwrap());
        for _ in 0..200 {
            if h.snapshot().finished {
                return (c, t);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let s = h.snapshot();
        panic!("la semilla no está entera: {} {:?} {:?}", s.progress, s.error, h.inner.stats());
    }

    async fn de(c: &Client, t: &str, a: &Client) -> Contenido {
        let mut q = c.mirar(t).await.unwrap();
        q.vistos = vec![local(a)];
        q
    }

    /// Por debajo de 16 KiB/s, que es lo que mide cada petición, no se bajaba ni
    /// se subía nada: ni entonces ni al quitar el límite.
    #[tokio::test(flavor = "multi_thread")]
    async fn con_un_limite_muy_bajo_va_despacio_pero_va() {
        let dir = carpeta("limite");
        let v = datos(150_000, 1);
        std::fs::create_dir_all(dir.join("o")).unwrap();
        std::fs::write(dir.join("o/x.bin"), &v).unwrap();
        for (baja, sube) in [(0, 6), (6, 0)] {
            let (a, t) = semilla(&dir, &dir.join("o/x.bin"), Limits { download_kbps: 0, upload_kbps: sube }).await;
            let b = cliente(&dir, Limits { download_kbps: baja, upload_kbps: 0 }, cerrado(), None).await;
            let h = handle(b.add(de(&b, &t, &a).await, texto(&dir.join("b"))).await.unwrap());
            let i = std::time::Instant::now();
            hasta("llega algo", || h.pares().iter().any(|p| p.bajado > 0)).await;
            tokio::time::sleep(Duration::from_secs(4).saturating_sub(i.elapsed())).await;
            let van: u64 = h.pares().iter().map(|p| p.bajado).sum();
            assert!(van > 0 && van < 80_000, "{baja}/{sube}: {van}");
            a.limitar(Limits::default());
            b.limitar(Limits::default());
            // Lo que ya esperaba su turno con el límite de antes tampoco se queda esperando.
            let i = std::time::Instant::now();
            hasta("sin límite, del tirón", || h.snapshot().finished).await;
            assert!(i.elapsed() < Duration::from_secs(3), "{baja}/{sube}: {:?}", i.elapsed());
            b.remove(&h.inner, true).await;
            a.parar().await;
            b.parar().await;
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Pegar varios de golpe: a dos a la vez les tocaba el mismo número, y uno
    /// de los dos no entraba en la lista.
    #[tokio::test(flavor = "multi_thread")]
    async fn anadir_varios_a_la_vez_los_anade_todos() {
        let dir = carpeta("a-la-vez");
        let c = Arc::new(Client::new(dir.clone(), Limits::default(), cerrado(), None, Some(dir.join("memoria"))).await.unwrap());
        let mut v = Vec::new();
        for i in 0..8u32 {
            let r = dir.join(format!("{i}.bin"));
            std::fs::write(&r, datos(100_000, i)).unwrap();
            v.push(c.mirar(&torrent_de(&r, vec![]).await).await.unwrap());
        }
        let mut t = tokio::task::JoinSet::new();
        for q in v {
            let (c, d) = (c.clone(), texto(&dir));
            t.spawn(async move { (q.nombre.clone(), c.add(q, d).await.unwrap()) });
        }
        while let Some(r) = t.join_next().await {
            let (nombre, h) = r.unwrap();
            assert_eq!(h.name().as_deref(), Some(nombre.as_str()));
        }
        assert_eq!(c.recordados().len(), 8);
        c.parar().await;
        assert_eq!(preparar_memoria(&dir.join("memoria"), false), 8);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Uno grande, que tarda en comprobarse: mientras, se le cambian los
    /// archivos, y se quita borrando lo suyo.
    #[tokio::test(flavor = "multi_thread")]
    async fn mientras_se_comprueba_se_puede_elegir_y_quitar() {
        let dir = carpeta("comprobando");
        let o = dir.join("o");
        std::fs::create_dir_all(&o).unwrap();
        for n in ["a", "b"] {
            std::fs::File::create(o.join(n)).unwrap().set_len(120_000_000).unwrap();
        }
        let t = torrent_de(&o, vec![]).await;
        let c = cliente(&dir, Limits::default(), cerrado(), None).await;
        let h = handle(c.add(c.mirar(&t).await.unwrap(), texto(&o)).await.unwrap());
        assert!(h.snapshot().state == State::Initializing);
        let b = h.archivos().iter().find(|a| a.nombre == "b").unwrap().n;
        c.elegir_archivos(&h.inner, vec![b]).await.unwrap();
        assert!(h.archivos().iter().all(|a| a.elegido == (a.n == b)));
        assert!(h.snapshot().state == State::Initializing, "ya había acabado: la prueba no mira nada");
        hasta("comprobado", || h.snapshot().state == State::Live).await;
        assert!(h.snapshot().finished && (120_000_000..120_200_000).contains(&h.snapshot().total), "{}", h.snapshot().total);
        c.remove(&h.inner, false).await;

        let h = handle(c.add(c.mirar(&t).await.unwrap(), texto(&o)).await.unwrap());
        assert!(h.snapshot().state == State::Initializing);
        assert!(c.remove(&h.inner, true).await.is_empty());
        assert!(!o.exists());
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!o.exists() && c.recordados().is_empty());
        c.parar().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Al cerrar a mitad, lo bajado se recuerda entero. Se apuntaba cada 16 MB, y
    /// lo que iba detrás se volvía a bajar.
    #[tokio::test(flavor = "multi_thread")]
    async fn cerrar_a_mitad_no_pierde_lo_bajado() {
        let dir = carpeta("a-mitad");
        let memoria = dir.join("memoria");
        std::fs::create_dir_all(dir.join("o")).unwrap();
        std::fs::write(dir.join("o/x.bin"), datos(6_000_000, 1)).unwrap();
        let (a, t) = semilla(&dir, &dir.join("o/x.bin"), Limits::default()).await;
        let abrir = |l| Client::new(dir.clone(), l, cerrado(), None, Some(memoria.clone()));
        let b = abrir(Limits { download_kbps: 450, upload_kbps: 0 }).await.unwrap();
        let h = handle(b.add(de(&b, &t, &a).await, texto(&dir.join("b"))).await.unwrap());
        // Mientras se comprueba, lo que avanza es la comprobación.
        hasta("a mitad", || h.snapshot().state == State::Live && h.snapshot().progress > 0.5).await;
        // Y si se corta de golpe, como mucho se pierden unos segundos.
        let apuntado = std::fs::read(memoria.join(format!("{}.bitv", h.hash()))).unwrap();
        assert!(apuntado.iter().any(|b| *b != 0));
        b.parar().await;
        let antes = h.snapshot().downloaded;
        a.parar().await;
        let b = abrir(Limits::default()).await.unwrap();
        let h = handle(b.recordados().remove(0));
        hasta("se ha mirado", || h.snapshot().state != State::Initializing).await;
        assert!(antes > 3_000_000 && h.snapshot().downloaded == antes, "{antes} {}", h.snapshot().downloaded);
        b.parar().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Sin sitio en el disco, la lista se escribía a medias encima de la buena y
    /// a la vez siguiente no quedaba ningún torrent.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread")]
    async fn con_el_disco_lleno_la_lista_no_se_pierde() {
        let dir = carpeta("lista-llena");
        let memoria = dir.join("memoria");
        std::fs::write(dir.join("x.bin"), datos(100_000, 1)).unwrap();
        let t = torrent_de(&dir.join("x.bin"), vec![]).await;
        let c = Client::new(dir.clone(), Limits::default(), cerrado(), None, Some(memoria.clone())).await.unwrap();
        let h = handle(c.add(c.mirar(&t).await.unwrap(), texto(&dir)).await.unwrap());
        hasta("comprobado", || h.snapshot().finished).await;
        // Escribir en /dev/full siempre contesta que no queda sitio.
        std::os::unix::fs::symlink("/dev/full", memoria.join("session.json.tmp")).unwrap();
        c.pause(&h.inner).await;
        c.parar().await;
        assert_eq!(preparar_memoria(&memoria, false), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Si de uno se ha perdido el .torrent, los demás tienen que abrir igual: se
    /// esperaba a encontrar a alguien que lo tuviera, y la pestaña no arrancaba.
    #[tokio::test(flavor = "multi_thread")]
    async fn un_torrent_estropeado_no_deja_sin_los_demas() {
        let dir = carpeta("estropeado");
        let memoria = dir.join("memoria");
        let abrir = || Client::new(dir.clone(), Limits::default(), Opciones { trackers: true, ..cerrado() }, None, Some(memoria.clone()));
        // Un tracker que no contesta: con él se puede buscar, y no acabar nunca.
        let mudo = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let c = abrir().await.unwrap();
        for i in 0..2u32 {
            let r = dir.join(format!("{i}.bin"));
            std::fs::write(&r, datos(100_000, i)).unwrap();
            let t = torrent_de(&r, vec![format!("http://{}/announce", mudo.local_addr().unwrap())]).await;
            let h = handle(c.add(c.mirar(&t).await.unwrap(), texto(&dir)).await.unwrap());
            hasta("comprobado", || h.snapshot().finished).await;
        }
        let h = c.recordados().iter().find(|h| h.name().as_deref() == Some("0.bin")).unwrap().info_hash().as_string();
        c.parar().await;
        std::fs::write(memoria.join(format!("{h}.torrent")), "").unwrap();
        let c = tokio::time::timeout(Duration::from_secs(8), abrir()).await.expect("no abre").unwrap();
        assert_eq!(c.recordados().iter().map(|h| h.name().unwrap()).collect::<Vec<_>>(), ["1.bin"]);
        // Se dice una vez, y no más.
        assert_eq!(c.perdidos, 1);
        c.parar().await;
        assert_eq!(preparar_memoria(&memoria, false), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Con el disco externo sin enchufar, el torrent desaparecía de la lista sin
    /// decir nada. Se queda, diciendo qué pasa, y sigue al volver a enchufarlo.
    #[tokio::test(flavor = "multi_thread")]
    async fn sin_su_disco_el_torrent_sigue_en_la_lista() {
        let dir = carpeta("disco-fuera");
        let (memoria, disco) = (dir.join("memoria"), dir.join("disco"));
        let abrir = || Client::new(dir.clone(), Limits::default(), cerrado(), None, Some(memoria.clone()));
        std::fs::create_dir_all(&disco).unwrap();
        std::fs::write(disco.join("x.bin"), datos(100_000, 1)).unwrap();
        let t = torrent_de(&disco.join("x.bin"), vec![]).await;
        let c = abrir().await.unwrap();
        let h = handle(c.add(c.mirar(&t).await.unwrap(), texto(&disco)).await.unwrap());
        hasta("comprobado", || h.snapshot().finished).await;
        c.parar().await;
        std::fs::rename(&disco, dir.join("guardado")).unwrap();
        // Donde estaba no se puede crear nada, como en una letra que no existe.
        std::fs::write(&disco, "").unwrap();
        let c = abrir().await.unwrap();
        let h = handle(c.recordados().pop().expect("ha desaparecido"));
        assert!(h.snapshot().state == State::Error && h.display_name() == "x.bin");
        assert!(h.snapshot().error.unwrap().contains("disco»") || h.snapshot().error.unwrap().contains("disco”"), "{:?}", h.snapshot().error);
        c.resume(&h.inner).await;
        assert!(h.snapshot().state == State::Error);
        std::fs::remove_file(&disco).unwrap();
        std::fs::rename(dir.join("guardado"), &disco).unwrap();
        c.resume(&h.inner).await;
        hasta("sigue", || h.snapshot().finished).await;
        c.parar().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Los archivos vacíos cuentan como los demás, y no estropean la cuenta del
    /// que va detrás: nunca pasaba del principio aunque estuviera entero.
    #[tokio::test(flavor = "multi_thread")]
    async fn con_archivos_vacios_salen_las_cuentas() {
        let dir = carpeta("vacios");
        let o = dir.join("o");
        std::fs::create_dir_all(&o).unwrap();
        for (n, bytes) in [("1", 1000), ("2 vacío", 0), ("3", 100_000), ("4 vacío", 0), ("5", 200_000)] {
            std::fs::write(o.join(n), datos(bytes, 3)).unwrap();
        }
        let (a, t) = semilla(&dir, &o, Limits::default()).await;
        let b = cliente(&dir, Limits::default(), cerrado(), None).await;
        let h = handle(b.add(de(&b, &t, &a).await, texto(&dir.join("b"))).await.unwrap());
        hasta("bajado", || h.snapshot().finished).await;
        for f in h.archivos() {
            assert_eq!((f.bajado, f.parte()), (f.bytes, 1.0), "{}", f.nombre);
            assert_eq!(std::fs::read(dir.join("b").join(&f.nombre)).unwrap(), std::fs::read(o.join(&f.nombre)).unwrap());
        }
        b.remove(&h.inner, true).await;
        assert!(!dir.join("b").exists());

        // Solo uno vacío: no hay nada que bajar, y está entero.
        let mut c = de(&b, &t, &a).await;
        c.archivos.iter_mut().for_each(|a| a.elegido = a.nombre == "2 vacío");
        let h = handle(b.add(c, texto(&dir.join("b"))).await.unwrap());
        hasta("entero", || h.snapshot().state == State::Live).await;
        assert!(h.snapshot().finished && h.snapshot().progress == 1.0 && dir.join("b/2 vacío").exists());
        a.parar().await;
        b.parar().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Con el último vacío faltaba una suma, y con todo justo sobraba.
    #[tokio::test]
    async fn al_hacer_un_torrent_salen_todas_las_sumas() {
        let dir = carpeta("sumas");
        for (i, (medidas, sumas)) in [(vec![100_000, 0], 2), (vec![0, 100_000], 2), (vec![PIEZA, PIEZA], 2), (vec![1u32, 0, 0], 1usize)].into_iter().enumerate() {
            let o = dir.join(i.to_string());
            std::fs::create_dir_all(&o).unwrap();
            for (n, m) in medidas.iter().enumerate() {
                std::fs::write(o.join(n.to_string()), datos(*m, 1)).unwrap();
            }
            let op = librqbit::CreateTorrentOptions { piece_length: Some(PIEZA), ..Default::default() };
            let t = librqbit::create_torrent(&o, op, &librqbit::spawn_utils::BlockingSpawner::new(1)).await.unwrap();
            assert_eq!(t.as_info().info.data.pieces.as_ref().len(), sumas * 20, "{medidas:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// En cualquier orden: el de los archivos en un torrent es el que dé el disco
    /// de quien lo hace.
    #[tokio::test(flavor = "multi_thread")]
    async fn los_vacios_pueden_ir_en_cualquier_sitio() {
        let dir = carpeta("orden");
        let c = cliente(&dir, Limits::default(), cerrado(), None).await;
        let medidas = [("1", 1000), ("2 vacio", 0), ("3", 100_000), ("4 vacio", 0), ("5", 200_000)];
        let mut mal = Vec::new();
        for i in 0..120usize {
            // La i-ésima forma de ordenar los cinco.
            let (mut quedan, mut n, mut orden) = (medidas.to_vec(), i, Vec::new());
            while !quedan.is_empty() {
                let k = n % quedan.len();
                n /= quedan.len();
                orden.push(quedan.remove(k));
            }
            // Los dos vacíos son iguales: con un orden de los dos basta.
            if orden.iter().position(|x| x.0 == "2 vacio") > orden.iter().position(|x| x.0 == "4 vacio") {
                continue;
            }
            let o = dir.join(format!("o{i}"));
            std::fs::create_dir_all(&o).unwrap();
            let (mut todo, mut archivos) = (Vec::new(), String::new());
            for (nombre, bytes) in &orden {
                let v = datos(*bytes, 3);
                std::fs::write(o.join(nombre), &v).unwrap();
                archivos += &format!("d6:lengthi{bytes}e4:pathl{}:{nombre}ee", nombre.len());
                todo.extend(v);
            }
            let piezas: Vec<u8> = todo.chunks(PIEZA as usize).flat_map(|p| ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, p).as_ref().to_vec()).collect();
            let nombre = format!("o{i}");
            let mut t = format!("d4:infod5:filesl{archivos}e4:name{}:{nombre}12:piece lengthi{PIEZA}e6:pieces{}:", nombre.len(), piezas.len()).into_bytes();
            t.extend(piezas);
            t.extend(b"ee");
            let ruta = dir.join(format!("o{i}.torrent"));
            std::fs::write(&ruta, t).unwrap();
            let h = handle(c.add(c.mirar(&texto(&ruta)).await.unwrap(), texto(&o)).await.unwrap());
            for _ in 0..60 {
                if h.snapshot().finished {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let s = h.snapshot();
            let mal_uno = h.archivos().iter().any(|f| (f.bajado, f.parte()) != (f.bytes, 1.0));
            if !s.finished || mal_uno {
                mal.push((orden.iter().map(|x| x.1).collect::<Vec<_>>(), format!("{} {:?}", s.progress, s.error)));
            }
        }
        assert!(mal.is_empty(), "{mal:#?}");
        c.parar().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Quien hace el torrent no sabe dónde se va a bajar. Con «¿Qué?: final.mkv»
    /// Windows decía que el nombre no vale y no se podía bajar nada.
    #[test]
    fn los_nombres_que_windows_no_admite() {
        let v = |v: &[&str], windows| {
            let v = v.iter().map(|r| r.split('/').map(Into::into).collect::<Vec<std::borrow::Cow<str>>>());
            librqbit::safe_names::safe_paths(v, windows, windows).into_iter().map(|r| texto(&r).replace(std::path::MAIN_SEPARATOR, "/")).collect::<Vec<_>>()
        };
        for (n, sale) in [
            ("Qué?: \"final\" <1|2>*.mkv", "Qué__ _final_ _1_2__.mkv"),
            ("C:fuera.exe", "C_fuera.exe"),
            ("a\\b.txt", "a_b.txt"),
            ("con", "_con"),
            ("Aux .txt", "_Aux .txt"),
            ("NUL.tar.gz", "_NUL.tar.gz"),
            ("COM1.log", "_COM1.log"),
            ("COM10.log", "COM10.log"),
            ("Consejos.txt", "Consejos.txt"),
            ("fin... ", "fin"),
            (". .", "_"),
            ("Vol. 1. /x.txt", "Vol. 1/x.txt"),
            ("dos\tlíneas\n.txt", "dos_líneas_.txt"),
        ] {
            assert_eq!(v(&[n], true), [sale], "{n:?}");
            if !n.contains('\\') {
                assert_eq!(v(&[n], false), [n], "fuera de Windows vale tal cual");
            }
        }
        // Los que allí son el mismo archivo no se escriben uno encima de otro.
        assert_eq!(v(&["A/Leeme.txt", "a/LEEME.TXT", "a/leeme (2).txt", "b/leeme.txt", "x?", "x*"], true),
            ["A/Leeme.txt", "a/LEEME (2).TXT", "a/leeme (2) (2).txt", "b/leeme.txt", "x_", "x_ (2)"]);
        assert_eq!(v(&["a", "A"], false), ["a", "A"]);
        // Y los larguísimos se cortan sin perder la extensión ni partir una letra.
        let largo = |c: &str| format!("{}.mkv", c.repeat(300));
        for (n, windows) in [(largo("ñ"), true), (largo("ñ"), false), (largo("😀"), true), (largo("😀"), false)] {
            let r = &v(&[&n, &n], windows);
            let mide = |s: &str| if windows { s.encode_utf16().count() } else { s.len() };
            assert!(r[0] != r[1] && r.iter().all(|r| r.ends_with(".mkv") && (200..=255).contains(&mide(r))), "{r:?}");
        }
    }

    /// De verdad, con un nombre que aquí tampoco cabe.
    #[tokio::test(flavor = "multi_thread")]
    async fn un_nombre_larguisimo_se_baja_igual() {
        let dir = carpeta("largo");
        std::fs::create_dir_all(dir.join("o")).unwrap();
        for n in ["a".repeat(200), "b".into()] {
            std::fs::write(dir.join("o").join(n), datos(100_000, 1)).unwrap();
        }
        let t = torrent_de(&dir.join("o"), vec![]).await;
        let mut v = std::fs::read(&t).unwrap();
        let viejo = format!("200:{}", "a".repeat(200)).into_bytes();
        let i = v.windows(viejo.len()).position(|w| *w == *viejo).unwrap();
        v.splice(i..i + viejo.len(), format!("604:{}.mkv", "ñ".repeat(300)).into_bytes());
        std::fs::write(&t, v).unwrap();
        // La semilla lo tiene con el nombre cortado, que es el que le toca aquí.
        std::fs::rename(dir.join("o").join("a".repeat(200)), dir.join("o").join(format!("{}.mkv", "ñ".repeat(if cfg!(windows) { 236 } else { 118 })))).unwrap();
        let a = cliente(&dir, Limits::default(), cerrado(), None).await;
        let h = handle(a.add(a.mirar(&t).await.unwrap(), texto(&dir.join("o"))).await.unwrap());
        hasta("la semilla", || h.snapshot().finished).await;
        let b = cliente(&dir, Limits::default(), cerrado(), None).await;
        let h = handle(b.add(de(&b, &t, &a).await, texto(&dir.join("b"))).await.unwrap());
        hasta("bajado", || h.snapshot().finished).await;
        assert!(b.remove(&h.inner, true).await.is_empty() && !dir.join("b").exists());
        a.parar().await;
        b.parar().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Un magnet de algo que ya está en la lista: nadie más lo tiene, y se
    /// quedaba buscando para siempre. Y `MAGNET:` es lo mismo que `magnet:`.
    #[tokio::test(flavor = "multi_thread")]
    async fn el_que_ya_esta_se_sabe_sin_buscarlo() {
        let dir = carpeta("ya-esta");
        std::fs::write(dir.join("x.bin"), datos(100_000, 1)).unwrap();
        // Un tracker que no contesta: con él se puede buscar, y no acabar nunca.
        let mudo = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tr = format!("http://{}/announce", mudo.local_addr().unwrap());
        let t = torrent_de(&dir.join("x.bin"), vec![]).await;
        let c = cliente(&dir, Limits::default(), Opciones { trackers: true, ..cerrado() }, None).await;
        assert!(matches!(c.ver(&t).await.unwrap(), Visto::Nuevo(_)));
        let h = handle(c.add(c.mirar(&t).await.unwrap(), texto(&dir)).await.unwrap());
        let ya = async |s: String| match tokio::time::timeout(Duration::from_secs(2), c.ver(&s)).await {
            Ok(Ok(Visto::Ya(v))) => v.info_hash() == h.inner.info_hash(),
            _ => false,
        };
        assert!(ya(t.clone()).await);
        for esquema in ["magnet", "MAGNET"] {
            assert!(ya(format!("{esquema}:?xt=urn:btih:{}&tr={tr}", h.hash())).await, "{esquema}");
        }
        assert!(!ya(format!("magnet:?xt=urn:btih:{}&tr={tr}", "ab".repeat(20))).await);
        c.remove(&h.inner, false).await;
        assert!(matches!(c.ver(&t).await.unwrap(), Visto::Nuevo(_)));
        c.parar().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// El enlace que se copia se puede volver a pegar: trae el nombre, aunque
    /// lleve signos, y los trackers. El de uno privado no se da.
    #[tokio::test(flavor = "multi_thread")]
    async fn el_magnet_copiado_vale() {
        let dir = carpeta("magnet");
        std::fs::write(dir.join("Uno & dos + ñ.bin"), datos(100_000, 1)).unwrap();
        let tr = ["http://127.0.0.1:1/announce?a=b&c=d", "udp://127.0.0.1:1/"];
        let t = torrent_de(&dir.join("Uno & dos + ñ.bin"), tr.map(String::from).to_vec()).await;
        let c = cliente(&dir, Limits::default(), Opciones { trackers: true, ..cerrado() }, None).await;
        let h = handle(c.add(c.mirar(&t).await.unwrap(), texto(&dir)).await.unwrap());
        let m = h.magnet().unwrap();
        assert!(!m.contains(' ') && !m.contains('+'), "{m}");
        let v = librqbit::Magnet::parse(&m).unwrap();
        assert_eq!((v.as_id20().unwrap(), v.name.as_deref()), (h.inner.info_hash(), Some("Uno & dos + ñ.bin")));
        assert_eq!(v.trackers, tr);
        // El mismo, con la marca de privado.
        let mut b = std::fs::read(&t).unwrap();
        let i = b.windows(8).position(|w| w == b"6:pieces").unwrap();
        let fin = i + 8 + 3 + 40;
        b.splice(fin..fin, *b"7:privatei1e");
        std::fs::write(&t, b).unwrap();
        let h = handle(c.add(c.mirar(&t).await.unwrap(), texto(&dir)).await.unwrap());
        assert_eq!(h.magnet(), None);
        c.parar().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Ya entero y compartiendo, se piden más archivos: se reconecta y se bajan.
    #[tokio::test(flavor = "multi_thread")]
    async fn entero_y_se_piden_mas_archivos() {
        let dir = carpeta("mas");
        let o = dir.join("o");
        std::fs::create_dir_all(&o).unwrap();
        for i in 0..3 {
            std::fs::write(o.join(format!("{i}.bin")), datos(500_000, i)).unwrap();
        }
        let (a, t) = semilla(&dir, &o, Limits::default()).await;
        let b = cliente(&dir, Limits::default(), cerrado(), None).await;
        let mut c = de(&b, &t, &a).await;
        c.archivos.iter_mut().for_each(|a| a.elegido = a.nombre == "1.bin");
        let h = handle(b.add(c, texto(&dir.join("b"))).await.unwrap());
        hasta("el primero", || h.snapshot().finished).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let n = |n: &str| h.archivos().iter().find(|a| a.nombre == n).unwrap().n;
        b.elegir_archivos(&h.inner, vec![n("0.bin"), n("1.bin")]).await.unwrap();
        assert!(!h.snapshot().finished);
        hasta("el segundo", || h.snapshot().finished).await;
        // Parado por estar entero, igual: había que darse cuenta y pulsar ▶.
        b.pause(&h.inner).await;
        b.elegir_archivos(&h.inner, vec![0, 1, 2]).await.unwrap();
        hasta("todos", || h.snapshot().finished).await;
        // Pedir menos no lo pone en marcha.
        b.pause(&h.inner).await;
        b.elegir_archivos(&h.inner, vec![0]).await.unwrap();
        assert!(h.snapshot().state == State::Paused && h.snapshot().finished);
        for i in 0..3 {
            assert!(std::fs::read(dir.join(format!("b/{i}.bin"))).unwrap() == datos(500_000, i), "{i}");
        }
        a.parar().await;
        b.parar().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sin_el_adaptador_de_la_vpn_no_hay_red() {
        assert!(hay_vpn(""));
        assert!(!hay_vpn("Una VPN que no existe"));
        assert!(adaptadores().iter().all(|a| hay_vpn(a)));
    }

    #[test]
    fn lo_compartido_se_acumula_entre_pausas() {
        let dir = carpeta("compartido");
        let ruta = dir.join("compartido.json");
        let mut c = Compartido::abrir(Some(ruta.clone()));
        assert_eq!(c.sumar("a", 100), 100);
        assert_eq!(c.sumar("a", 150), 150);
        // Se pausa: el contador del motor vuelve a cero.
        assert_eq!(c.sumar("a", 0), 150);
        assert_eq!(c.sumar("a", 30), 180);
        c.guardar();
        let mut c = Compartido::abrir(Some(ruta));
        assert_eq!(c.sumar("a", 20), 200);
        c.olvidar("a");
        assert_eq!(c.sumar("a", 0), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn los_errores_del_motor_se_entienden() {
        assert!(explicar("missing file: cosas/x.bin\n\nStack backtrace:\n   0: a").contains("«cosas/x.bin»"));
        let lleno = if cfg!(windows) { 112 } else { 28 };
        assert!(explicar(&format!("error writing to file 0\n\nCaused by:\n    No (os error {lleno})")).contains('▶'));
        assert_eq!(explicar("uno\n\nCaused by:\n    0: dos\n    1: tres\n\nStack backtrace:\n 0: a"), "uno: tres");
        assert_eq!(explicar("uno"), "uno");
        assert!(decir(&anyhow::anyhow!("os error 3").context("no folder: E:\\Pelis")).contains("«E:\\Pelis»"));
    }

    #[test]
    fn el_sitio_libre_se_mira_aunque_la_carpeta_no_exista() {
        let t = std::env::temp_dir();
        let l = libre_en(&t.join("no/existe")).unwrap();
        assert!(l > 0 && libre_en(&t).is_some());
    }

    #[test]
    fn cuando_ha_compartido_bastante() {
        let c = |a: AlTerminar, s| a.cumplido(s, 1000);
        assert!(!c(AlTerminar::Compartir, 9000) && c(AlTerminar::Parar, 0));
        assert!(!c(AlTerminar::Hasta(150), 1499) && c(AlTerminar::Hasta(150), 1500));
    }

    #[test]
    fn la_lista_de_bloqueo_puede_ser_un_archivo() {
        assert_eq!(url_de_lista("https://s.net/l.gz"), "https://s.net/l.gz");
        #[cfg(unix)]
        assert_eq!(url_de_lista("/tmp/mi lista.p2p"), "file:///tmp/mi%20lista.p2p");
    }
}
