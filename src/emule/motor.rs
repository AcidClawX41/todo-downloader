//! El motor de la red eD2k: busca quién tiene cada archivo, espera su turno en
//! la cola de cada uno, baja, comprueba y comparte lo que ya es bueno.
//!
//! CÓMO SE ENCUENTRA A LA GENTE. Se está en UN servidor de forma fija, y los
//! demás se visitan de vez en cuando; además, cada fuente cuenta qué otras
//! conoce, y se pregunta en Kad, la red sin servidores.
//!
//! EL «ID BAJO». Si nadie puede conectar con este equipo (router, proxy), se
//! puede bajar de quien sí admite conexiones, pero no de otro en el mismo caso.
//!
//! LO QUE NO SE ANUNCIA NO LLEGA. En la presentación se declara lo que se
//! entiende; se dejan fuera la compresión, los paquetes múltiples y las firmas
//! de créditos, y así los demás hablan la versión sencilla del protocolo.
//!
//! LOS PLAZOS importan: eMule echa a quien pregunta por lo mismo antes de diez
//! minutos.

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{SocketAddr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;
use tokio::time::{sleep, sleep_until, timeout, Instant};

use super::kad::{Kad, Nodo};
use super::archivo::{escribir_en, leer_en, Archivo, Bloque, Comprobar, Ficha, Hash, PARTE};
use super::{
    con_largo, conectar, entrada, etiqueta_num, identidad, limpiar, paquete, publica, recibir, Canal, Lector, Nombre,
    Salida, Valor, CUANTOS,
};
use crate::limite::Limite;
use crate::router::{Puerto, Via};
use crate::torrents::Par;

const ED2K: u8 = 0xE3;
const EMULE: u8 = 0xC5;

/// Conexiones con otros usuarios a la vez.
const CONEXIONES: usize = 120;
const FUENTES: usize = 500;
/// A cuántos se les manda a la vez.
const HUECOS: usize = 4;
/// Lo que se le da a uno antes de pasar turno, si hay otros esperando.
const TANDA: u64 = PARTE;
/// Cada cuánto se vuelve a preguntar a una fuente.
const REPASO: Duration = Duration::from_secs(22 * 60);
/// Quien no puede llamarnos cuando nos toca nos guarda el turno, y hay que
/// volver antes. Nunca por debajo de diez minutos.
const REPASO_BAJO: Duration = Duration::from_secs(12 * 60);
const VISITAS: Duration = Duration::from_secs(25 * 60);
const TROZO: u64 = 10_240;
/// Preguntas seguidas que se le hacen a un servidor; después, una cada veinte
/// segundos. Los de ahora contestan a siete cada 28 y tiran las demás sin decir
/// nada: aquel archivo se quedaba sin fuentes hasta la vuelta siguiente.
const CREDITO: f64 = 5.0;
/// Entre una consulta a Kad y la siguiente: allí tiran a quien repite mucho.
const ENTRE_KAD: Duration = Duration::from_secs(8);
/// Cada cuánto se vuelve a mirar un archivo, y a decir que se tiene. Lo segundo
/// se olvida a las cinco horas.
const REPASO_KAD: Duration = Duration::from_secs(60 * 60);
/// Cuando de un archivo no se conoce a nadie.
const REPASO_KAD_SOLO: Duration = Duration::from_secs(15 * 60);
const ANUNCIO_KAD: Duration = Duration::from_secs(5 * 3600 - 600);
/// Lo más grande que admite la red.
pub const MAXIMO: u64 = 256 << 30;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Opciones {
    /// 0 = uno cualquiera.
    pub puerto: u16,
    pub upnp: bool,
    pub baja_kbps: u32,
    pub sube_kbps: u32,
    /// Seguir compartiendo lo que ya está entero.
    pub compartir: bool,
    /// Buscar también en Kad.
    pub kad: bool,
}

impl Default for Opciones {
    fn default() -> Self {
        Self { puerto: 0, upnp: false, baja_kbps: 0, sube_kbps: 0, compartir: true, kad: true }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Trato {
    Nada,
    Conectando,
    /// Esperando turno en su cola. 0 = no ha dicho en qué puesto.
    EnSuCola(u32),
    NosManda,
    /// No tiene nada de lo que falta.
    SinNada,
    EnNuestraCola,
    LeMandamos,
}

/// Alguien que tiene el archivo, o que lo quiere.
struct Fuente {
    trato: Trato,
    conectada: bool,
    /// Cuándo toca preguntarle. `None` = no se le pregunta: vino a por el
    /// archivo, o es alguien a quien solo se llega por el servidor.
    proxima: Option<Instant>,
    fallos: u8,
    tiene: Option<Vec<bool>>,
    programa: String,
    bajado: u64,
    subido: u64,
    /// Por el servidor: su número en él.
    bajo: Option<u32>,
    fuentes_pedidas: Option<Instant>,
}

impl Fuente {
    fn nueva(proxima: Option<Instant>) -> Self {
        Self {
            trato: Trato::Nada,
            conectada: false,
            proxima,
            fallos: 0,
            tiene: None,
            programa: String::new(),
            bajado: 0,
            subido: 0,
            bajo: None,
            fuentes_pedidas: None,
        }
    }
}

struct Bajada {
    a: Archivo,
    fuentes: HashMap<SocketAddrV4, Fuente>,
    error: Option<String>,
    /// Cuándo se preguntó a cada servidor.
    preguntado: HashMap<SocketAddrV4, Instant>,
    /// Cuándo se miró en Kad, y cuándo se dijo allí que se tiene.
    en_kad: Option<Instant>,
    dicho_en_kad: Option<Instant>,
    comprobando: usize,
    /// Puede haber partes enteras sin comprobar, o estar todo y sin acabar.
    repasar: bool,
    /// Segundos sin bajar ni subir nada.
    quieto: u32,
    bajado: u64,
    v_baja: f64,
    v_sube: f64,
    antes: (u64, u64),
}

impl Bajada {
    fn nueva(a: Archivo) -> Self {
        let antes = (0, a.ficha.subido);
        Self {
            a,
            fuentes: HashMap::new(),
            error: None,
            preguntado: HashMap::new(),
            en_kad: None,
            dicho_en_kad: None,
            comprobando: 0,
            repasar: true,
            quieto: 0,
            bajado: 0,
            v_baja: 0.0,
            v_sube: 0.0,
            antes,
        }
    }

    fn quiere(&self) -> bool {
        !self.a.ficha.pausada && !self.a.ficha.acabada && self.error.is_none()
    }

    /// Con todas las partes buenas, le quita el `.part`.
    fn rematar(&mut self) {
        if self.a.todo_bueno() {
            if let Err(e) = self.a.acabar() {
                self.error = Some(e.to_string());
            }
        }
    }

    fn da(&self, compartir: bool) -> bool {
        let f = &self.a.ficha;
        !f.pausada && self.error.is_none() && f.hay_algo_bueno() && (compartir || !f.acabada)
    }

    /// Cuántos tienen cada parte.
    fn escasez(&self) -> Vec<u32> {
        let mut v = vec![0; self.a.ficha.partes()];
        for t in self.fuentes.values().filter_map(|f| f.tiene.as_ref()) {
            v.iter_mut().zip(t).for_each(|(n, si)| *n += u32::from(*si));
        }
        v
    }
}

/// Los turnos pedidos a alguien, con su misma cuenta: pedir de más es que nos
/// bloquee dos horas.
///
/// eMule cuenta por archivo, y de eso ya se ocupa `Fuente::proxima`. aMule
/// (`CheckForAggressive`) cuenta por persona: cada petición a menos de diez
/// minutos de la anterior suma 3, una con más resta 1, y con 10 bloquea.
#[derive(Clone, Copy)]
struct Pedida {
    ultima: Instant,
    puntos: u32,
    /// Se está en su cola: pedirle otra cosa cambiaría lo que se le pidió.
    en_cola: bool,
}

/// Lo que se espera a que venga alguien a quien se le ha pedido que llame.
/// Sobra para que salgan todas las que caben en la lista, una por segundo.
/// Muchos no vienen nunca, y sin olvidarlos la lista se llenaba en unas horas:
/// desde ahí no se llamaba a nadie más, ni a ellos otra vez.
const LLAMADA: Duration = Duration::from_secs(14 * 60);

const SEGUIDAS: Duration = Duration::from_secs(10 * 60);

impl Pedida {
    fn tras(antes: Option<&Self>, ahora: Instant, por_persona: bool) -> Self {
        let puntos = match antes {
            Some(p) if por_persona && ahora - p.ultima < SEGUIDAS => p.puntos + 3,
            Some(p) => p.puntos.saturating_sub(1),
            None => 0,
        };
        Self { ultima: ahora, puntos, en_cola: true }
    }

    /// ¿Se le puede pedir otro turno sin que cuente como insistir?
    fn admite(&self, ahora: Instant) -> bool {
        let hace = ahora - self.ultima;
        if self.en_cola { hace >= REPASO_BAJO - Duration::from_secs(10) } else { hace >= SEGUIDAS || self.puntos + 3 < 10 }
    }
}

#[derive(Default)]
struct Dentro {
    bajadas: HashMap<Hash, Bajada>,
    /// Con quién se está hablando: a la misma persona, una sola conexión.
    hablando: HashSet<SocketAddrV4>,
    echados: HashSet<SocketAddrV4>,
    /// Los turnos que se han pedido a cada uno.
    pedidas: HashMap<SocketAddrV4, Pedida>,
    /// Cuánto se puede preguntar aún a cada servidor, y desde cuándo.
    credito: HashMap<SocketAddrV4, (f64, Instant)>,
    /// Nuestro número en el servidor fijo. 0 = no se está en ninguno.
    id: u32,
    servidor: Option<SocketAddrV4>,
    /// Números bajos a los que hay que pedir que nos llamen, y para qué.
    llamar: VecDeque<u32>,
    llamados: HashMap<u32, (Hash, Instant)>,
    /// Los que nos han pedido, por el servidor, que vayamos nosotros a ellos.
    devolver: Vec<SocketAddrV4>,
    /// Quién espera a que le mandemos algo, por orden de llegada.
    turno: Vec<Turno>,
    sin_vpn: bool,
    /// Se está escuchando en el puerto.
    oye: bool,
}

impl Dentro {
    fn olvidar_llamadas(&mut self, ahora: Instant) {
        self.llamados.retain(|_, (_, t)| ahora - *t < LLAMADA);
    }
}

/// Por dónde se entra: los servidores, y los primeros conocidos de Kad.
#[derive(Default)]
pub struct Entradas {
    pub servidores: Vec<SocketAddrV4>,
    pub nodos: Vec<Nodo>,
}

/// Se miran cuando ya se puede salir a la red.
pub type Servidores = std::pin::Pin<Box<dyn std::future::Future<Output = Entradas> + Send>>;

struct Turno {
    quien: Hash,
    visto: Instant,
    conectado: bool,
}

pub struct Motor {
    d: Mutex<Dentro>,
    salida: Salida,
    compartir: bool,
    con_kad: bool,
    kad: std::sync::OnceLock<Kad>,
    quien: Hash,
    puerto: u16,
    baja: Limite,
    sube: Limite,
    huecos: Arc<Semaphore>,
    carpeta: Option<PathBuf>,
    /// En las pruebas todos están en este equipo.
    solo_publicas: bool,
    tarea: Mutex<Option<tokio::task::AbortHandle>>,
    router: Mutex<Option<Puerto>>,
}

/// Cómo va una descarga, para enseñarla.
#[derive(Clone, Debug, PartialEq)]
pub enum Estado {
    /// Nadie conocido todavía.
    Buscando,
    /// Se espera turno; en cuántas colas y el mejor puesto conocido.
    Esperando(usize, Option<u32>),
    Bajando,
    Comprobando,
    Pausada,
    Compartiendo,
    Acabada,
    Error(String),
}

pub struct Vista {
    pub hash: Hash,
    pub nombre: String,
    pub ruta: PathBuf,
    pub bytes: u64,
    pub bajado: u64,
    pub subido: u64,
    pub v_baja: f64,
    pub v_sube: f64,
    pub acabada: bool,
    pub estado: Estado,
    /// Las que lo tienen entero, las que tienen una parte y las que aún no se
    /// sabe.
    pub enteras: usize,
    pub a_trozos: usize,
    pub por_ver: usize,
}

/// Cómo va la conexión con la red.
pub struct Red {
    pub servidor: Option<SocketAddrV4>,
    pub id_alto: bool,
    pub puerto: u16,
    /// El puerto está libre y se escucha en él.
    pub oye: bool,
    pub sin_vpn: bool,
    /// Qué ha contestado el router, si se le ha pedido abrir el puerto.
    pub router: Option<crate::router::Estado>,
    /// Cuántos contestaron en la última consulta a Kad.
    pub kad: usize,
}

fn bajo(id: u32) -> bool {
    id < 0x0100_0000
}

fn ip_de(id: u32) -> std::net::Ipv4Addr {
    id.to_le_bytes().into()
}

impl Motor {
    /// Abre lo que se dejó a medias en `carpeta` y sale a la red. Sin carpeta,
    /// no recuerda nada.
    pub fn abrir(
        servidores: Servidores,
        carpeta: Option<PathBuf>,
        o: &Opciones,
        salida: Salida,
        solo_publicas: bool,
    ) -> Result<Arc<Self>> {
        let puerto = match o.puerto {
            0 => std::net::TcpListener::bind("0.0.0.0:0")?.local_addr()?.port(),
            p => p,
        };
        let mut d = Dentro::default();
        let mut quien = identidad();
        if let Some(c) = &carpeta {
            std::fs::create_dir_all(c)?;
            for e in std::fs::read_dir(c)?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")) {
                if let Ok(a) = Archivo::abrir(&e) {
                    d.bajadas.insert(a.ficha.hash, Bajada::nueva(a));
                }
            }
            quien = la_de_siempre(&c.join("yo"), quien, !d.bajadas.is_empty());
        }
        let m = Arc::new(Self {
            d: Mutex::new(d),
            compartir: o.compartir,
            // Va por UDP, que se saltaría el proxy.
            con_kad: o.kad && salida.proxy.is_none(),
            kad: std::sync::OnceLock::new(),
            quien,
            puerto,
            baja: Limite::nuevo(),
            sube: Limite::nuevo(),
            huecos: Arc::new(Semaphore::new(HUECOS)),
            carpeta,
            solo_publicas,
            salida,
            tarea: Mutex::new(None),
            router: Mutex::new(None),
        });
        m.limitar(o.baja_kbps, o.sube_kbps);
        let t = tokio::spawn(latido(m.clone(), servidores, o.upnp));
        if let Ok(mut x) = m.tarea.lock() {
            *x = Some(t.abort_handle());
        }
        Ok(m)
    }

    fn d(&self) -> MutexGuard<'_, Dentro> {
        self.d.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Pide al router que abra el puerto, o lo cierra.
    fn router(&self, abrir: bool) {
        if let Ok(mut r) = self.router.lock() {
            *r = abrir.then(|| Puerto::abrir(self.puerto, &[Via::Tcp]));
        }
    }

    pub fn limitar(&self, baja: u32, sube: u32) {
        self.baja.poner(baja);
        self.sube.poner(sube);
    }

    /// Corta la red y guarda.
    pub fn cerrar(&self) {
        if let Some(t) = self.tarea.lock().ok().and_then(|mut t| t.take()) {
            t.abort();
        }
        self.router(false);
        self.guardar();
        self.d().bajadas.values_mut().for_each(|b| b.a.soltar());
    }

    pub fn anadir(&self, e: &super::Enlace, carpeta: &Path) -> bool {
        let mut d = self.d();
        if let Some(b) = d.bajadas.get_mut(&e.hash) {
            // Ya está: se aprovechan las fuentes que traiga.
            sumar(b, e.fuentes.iter().copied(), self);
            return false;
        }
        let otras = d.bajadas.values().map(|b| b.a.ficha.ruta.clone()).collect();
        let mut b = Bajada::nueva(Archivo::nuevo(Ficha::nueva(e.hash, &e.nombre, e.bytes, carpeta).sin_chocar(&otras)));
        sumar(&mut b, e.fuentes.iter().copied(), self);
        d.bajadas.insert(e.hash, b);
        drop(d);
        self.guardar();
        true
    }

    pub fn pausar(&self, h: &Hash, si: bool) {
        if let Some(b) = self.d().bajadas.get_mut(h) {
            b.a.ficha.pausada = si;
            b.a.sucia = true;
            if !si && b.error.take().is_some() {
                b.repasar = true;
            }
        }
    }

    pub fn quitar(&self, h: &Hash, tambien_entero: bool) {
        let Some(b) = self.d().bajadas.remove(h) else { return };
        b.a.borrar(tambien_entero);
        if let Some(c) = &self.carpeta {
            let _ = std::fs::remove_file(ficha_en(c, h));
        }
    }

    fn guardar(&self) {
        let Some(c) = &self.carpeta else { return };
        for (h, b) in self.d().bajadas.iter_mut().filter(|(_, b)| b.a.sucia) {
            if let Err(e) = b.a.guardar(&ficha_en(c, h)) {
                b.error = Some(e.to_string());
            }
        }
    }

    pub fn red(&self) -> Red {
        let d = self.d();
        Red { servidor: d.servidor.filter(|_| d.id != 0), id_alto: !bajo(d.id), puerto: self.puerto, oye: d.oye, sin_vpn: d.sin_vpn, kad: self.kad.get().map_or(0, Kad::vivos), router: self.router.lock().ok().and_then(|r| r.as_ref().map(Puerto::estado)) }
    }

    pub fn vistas(&self) -> Vec<Vista> {
        let d = self.d();
        let mut v: Vec<Vista> = d
            .bajadas
            .values()
            .map(|b| {
                let f = &b.a.ficha;
                let colas: Vec<u32> =
                    b.fuentes.values().filter_map(|f| if let Trato::EnSuCola(n) = f.trato { Some(n) } else { None }).collect();
                let entera = |f: &&Fuente| f.tiene.as_ref().is_some_and(|t| t.iter().all(|x| *x));
                let estado = if let Some(e) = &b.error {
                    Estado::Error(e.clone())
                } else if f.pausada {
                    Estado::Pausada
                } else if f.acabada {
                    if self.compartir { Estado::Compartiendo } else { Estado::Acabada }
                } else if b.fuentes.values().any(|f| f.trato == Trato::NosManda) {
                    Estado::Bajando
                } else if b.comprobando > 0 {
                    Estado::Comprobando
                } else if colas.is_empty() {
                    Estado::Buscando
                } else {
                    Estado::Esperando(colas.len(), colas.iter().copied().filter(|n| *n > 0).min())
                };
                let enteras = b.fuentes.values().filter(entera).count();
                // Quien nos lo pide lo está bajando, aunque no diga cuánto tiene.
                let pide = |f: &&Fuente| matches!(f.trato, Trato::LeMandamos | Trato::EnNuestraCola);
                let sabidas = b.fuentes.values().filter(|f| f.tiene.is_some() || pide(f)).count();
                Vista {
                    hash: f.hash,
                    nombre: f.nombre.clone(),
                    ruta: f.ruta.clone(),
                    bytes: f.bytes,
                    bajado: f.bajado(),
                    subido: f.subido,
                    v_baja: b.v_baja,
                    v_sube: b.v_sube,
                    acabada: f.acabada,
                    estado,
                    enteras,
                    a_trozos: sabidas - enteras,
                    por_ver: b.fuentes.len() - sabidas,
                }
            })
            .collect();
        v.sort_by(|a, b| a.nombre.cmp(&b.nombre).then(a.hash.cmp(&b.hash)));
        v
    }

    /// La gente de un archivo: primero con quien hay algo en marcha.
    pub fn gente(&self, h: &Hash) -> Vec<Par> {
        let d = self.d();
        let Some(b) = d.bajadas.get(h) else { return Vec::new() };
        let orden = |f: &Fuente| match f.trato {
            Trato::NosManda => 0,
            Trato::LeMandamos => 1,
            Trato::EnSuCola(0) => 1 << 20,
            Trato::EnSuCola(n) => 2 + n.min(1 << 19),
            Trato::EnNuestraCola => 1 << 21,
            Trato::Conectando => 1 << 22,
            Trato::SinNada => 1 << 23,
            Trato::Nada => 1 << 24,
        };
        let mut v: Vec<_> = b.fuentes.iter().filter(|(_, f)| !f.programa.is_empty() || f.conectada).collect();
        v.sort_by_key(|(a, f)| (orden(f), **a));
        v.into_iter()
            .take(200)
            .map(|(a, f)| Par {
                direccion: a.to_string(),
                programa: f.programa.clone(),
                // Negativo: no lo ha dicho.
                tiene: f.tiene.as_ref().map_or(-1.0, |t| t.iter().filter(|x| **x).count() as f32 / t.len().max(1) as f32),
                bajado: f.bajado,
                subido: f.subido,
                via: match f.trato {
                    Trato::NosManda => crate::msg_lang("Te manda", "Sending to you").into(),
                    Trato::LeMandamos => crate::msg_lang("Le mandas", "You send").into(),
                    Trato::EnSuCola(0) => crate::msg_lang("En su cola", "In their queue").into(),
                    Trato::EnSuCola(n) => crate::i18n::puesto_en_cola(n),
                    Trato::EnNuestraCola => crate::msg_lang("Espera su turno", "Waiting for a slot").into(),
                    Trato::Conectando => crate::msg_lang("Conectando", "Connecting").into(),
                    Trato::SinNada => crate::msg_lang("Nada que te falte", "Nothing you need").into(),
                    Trato::Nada => "—".into(),
                },
            })
            .collect()
    }

    /// Lo que se ofrece a los servidores.
    fn ofrecido(&self) -> Vec<(Hash, String, u64, bool)> {
        let d = self.d();
        let mut v: Vec<_> = d
            .bajadas
            .values()
            .filter(|b| b.da(self.compartir))
            .map(|b| (b.a.ficha.hash, b.a.ficha.nombre.clone(), b.a.ficha.bytes, b.a.ficha.acabada))
            .collect();
        v.sort();
        v
    }
}

fn ficha_en(c: &Path, h: &Hash) -> PathBuf {
    c.join(format!("{}.json", super::archivo::en_hex(h)))
}

/// Quién se es en la red. Los demás guardan el turno por este número, así que
/// se mantiene mientras haya algo a medias; sin nada, se estrena otro, para que
/// no se pueda seguir a nadie de un mes a otro.
fn la_de_siempre(r: &Path, nueva: Hash, conservar: bool) -> Hash {
    let vieja = std::fs::read(r).ok().and_then(|v| Hash::try_from(v).ok()).filter(|_| conservar);
    let h = vieja.unwrap_or(nueva);
    let _ = std::fs::write(r, h);
    h
}

fn sumar(b: &mut Bajada, v: impl Iterator<Item = SocketAddrV4>, m: &Motor) {
    for a in v {
        if b.fuentes.len() >= FUENTES {
            return;
        }
        if a.port() == 0 || (m.solo_publicas && !publica(*a.ip())) {
            continue;
        }
        b.fuentes.entry(a).or_insert_with(|| Fuente::nueva(Some(Instant::now())));
    }
}

fn escuchar(puerto: u16, salida: &Salida) -> Result<tokio::net::TcpListener> {
    let s = tokio::net::TcpSocket::new_v4()?;
    salida.atar(&s, Some(puerto))?;
    Ok(s.listen(64)?)
}

// ---------------------------------------------------------------- latido

/// Lo que mantiene vivo el motor. Todo lo demás cuelga de aquí: al parar esta
/// tarea se cae la red entera.
async fn latido(m: Arc<Motor>, servidores: Servidores, upnp: bool) {
    repasar(&m);
    m.d().sin_vpn = !crate::torrents::hay_vpn(&m.salida.adaptador);
    crate::torrents::esperar_vpn(&m.salida.adaptador, true).await;
    let Entradas { servidores, nodos } = servidores.await;
    let servidores = Arc::new(servidores);
    if m.con_kad {
        let _ = m.kad.set(Kad::nuevo(nodos, m.nodos().as_deref(), m.salida.clone(), m.solo_publicas));
    }
    loop {
        // Sin la VPN pedida no sale nada, ni siquiera se escucha.
        crate::torrents::esperar_vpn(&m.salida.adaptador, true).await;
        m.d().sin_vpn = false;
        let mut red = JoinSet::new();
        // Con un proxy nadie puede llegar hasta aquí, y escuchar enseñaría la
        // dirección de verdad.
        if m.salida.proxy.is_none() {
            red.spawn(recibir_gente(m.clone()));
            // Con una VPN elegida abriría la conexión de casa, no la suya.
            m.router(upnp && m.salida.adaptador.is_empty());
        }
        red.spawn(servidor_fijo(m.clone(), servidores.clone()));
        red.spawn(visitas(m.clone(), servidores.clone()));
        red.spawn(cada_segundo(m.clone()));
        red.spawn(por_kad(m.clone()));
        crate::torrents::esperar_vpn(&m.salida.adaptador, false).await;
        red.shutdown().await;
        m.router(false);
        m.fuera_del_servidor();
        let mut d = m.d();
        (d.sin_vpn, d.oye) = (true, false);
    }
}

/// Busca en Kad, archivo por archivo, y dice allí lo que se tiene.
async fn por_kad(m: Arc<Motor>) {
    let Some(kad) = m.kad.get().filter(|k| !k.vacio()) else { return };
    loop {
        sleep(if m.solo_publicas { ENTRE_KAD } else { Duration::from_millis(300) }).await;
        let Some((h, bytes, anunciar)) = m.toca_en_kad() else { continue };
        if anunciar {
            let _ = kad.anunciar(&h, bytes, &m.quien, m.puerto).await;
        } else if let Ok(v) = kad.fuentes(&h, bytes).await {
            m.llegan_de_kad(&h, v);
        }
        if let Some(r) = m.nodos() {
            kad.guardar(&r);
        }
        if kad.vivos() == 0 {
            // No hay red, o no deja pasar esto: se prueba otra vez, sin prisa.
            if let Some(b) = m.d().bajadas.get_mut(&h) {
                *(if anunciar { &mut b.dicho_en_kad } else { &mut b.en_kad }) = None;
            }
            sleep(Duration::from_secs(120)).await;
        }
    }
}

async fn cada_segundo(m: Arc<Motor>) {
    let mut gente = JoinSet::new();
    let mut n = 0u64;
    loop {
        sleep(Duration::from_secs(1)).await;
        n += 1;
        while gente.try_join_next().is_some() {}
        repasar(&m);
        let mut ir = Vec::new();
        {
            let mut d = m.d();
            let d = &mut *d;
            let ahora = Instant::now();
            // Con lo que dura un bloqueo sobra para acordarse de los puntos.
            d.pedidas.retain(|_, p| ahora - p.ultima < Duration::from_secs(2 * 3600));
            d.turno.retain(|t| t.conectado || ahora - t.visto < Duration::from_secs(3600));
            d.olvidar_llamadas(ahora);
            for (h, b) in &mut d.bajadas {
                let (baja, sube) = (b.bajado - b.antes.0, b.a.ficha.subido - b.antes.1);
                b.antes = (b.bajado, b.a.ficha.subido);
                b.quieto = if baja + sube == 0 { b.quieto.saturating_add(1) } else { 0 };
                if b.quieto > 10 || b.a.ficha.pausada {
                    b.a.soltar();
                }
                b.v_baja = b.v_baja * 0.7 + baja as f64 * 0.3;
                b.v_sube = b.v_sube * 0.7 + sube as f64 * 0.3;
                if b.v_baja < 1.0 {
                    b.v_baja = 0.0;
                }
                if b.v_sube < 1.0 {
                    b.v_sube = 0.0;
                }
                if !b.quiere() {
                    continue;
                }
                for (a, f) in &mut b.fuentes {
                    if ir.len() < 10
                        && gente.len() + ir.len() < CONEXIONES
                        && !f.conectada
                        && f.proxima.is_some_and(|t| t <= ahora)
                        && !d.echados.contains(a)
                        && !d.hablando.contains(a)
                        && d.pedidas.get(a).is_none_or(|p| p.admite(ahora))
                    {
                        f.proxima = None;
                        f.trato = Trato::Conectando;
                        d.hablando.insert(*a);
                        ir.push((*h, *a));
                    }
                }
            }
        }
        for (h, a) in ir {
            gente.spawn(llamar(m.clone(), h, a));
        }
        // En su línea: dentro del `for`, el candado duraría todo el bucle.
        let devolver = std::mem::take(&mut m.d().devolver);
        for a in devolver {
            if gente.len() < CONEXIONES && m.d().hablando.insert(a) {
                gente.spawn(devolver_llamada(m.clone(), a));
            }
        }
        if n.is_multiple_of(5) {
            m.guardar();
        }
    }
}

/// Lo que se quedó entero y sin comprobar, o comprobado y sin acabar: al cerrar a
/// medias, o por un error que ya se ha arreglado.
fn repasar(m: &Arc<Motor>) {
    let mut d = m.d();
    for (h, b) in d.bajadas.iter_mut().filter(|(_, b)| b.repasar && b.comprobando == 0) {
        b.repasar = false;
        if !b.a.mirar_disco() {
            let d = b.a.ficha.ruta.parent().unwrap_or(Path::new(""));
            b.error = Some(crate::i18n::sin_carpeta(&d.to_string_lossy()));
            continue;
        }
        for c in b.a.pendientes() {
            tokio::spawn(comprobar(m.clone(), *h, c));
        }
        b.rematar();
    }
}

/// Va a buscar a una fuente.
async fn llamar(m: Arc<Motor>, h: Hash, a: SocketAddrV4) {
    let _hablando = Hablando(m.clone(), a);
    let s = timeout(Duration::from_secs(30), conectar(a, &m.salida)).await;
    let Ok(Ok(s)) = s else {
        if let Some(b) = m.d().bajadas.get_mut(&h) {
            if let Some(f) = b.fuentes.get_mut(&a) {
                f.trato = Trato::Nada;
                f.fallos += 1;
                f.proxima = Some(Instant::now() + Duration::from_secs(600) * u32::from(f.fallos));
                if f.fallos >= 3 {
                    b.fuentes.remove(&a);
                }
            }
        }
        return;
    };
    let _ = Charla::nueva(&m, s, a, Some(h)).llevar(false).await;
}

struct Hablando(Arc<Motor>, SocketAddrV4);

impl Drop for Hablando {
    fn drop(&mut self) {
        self.0.d().hablando.remove(&self.1);
    }
}

async fn recibir_gente(m: Arc<Motor>) {
    let mut gente = JoinSet::new();
    // El puerto puede estar aún cogido por la conexión anterior, o por otro
    // programa que ya se cerrará.
    let l = loop {
        match escuchar(m.puerto, &m.salida) {
            Ok(l) => break l,
            Err(_) => sleep(Duration::from_secs(2)).await,
        }
    };
    m.d().oye = true;
    loop {
        let Ok((s, SocketAddr::V4(a))) = l.accept().await else {
            sleep(Duration::from_millis(200)).await;
            continue;
        };
        while gente.try_join_next().is_some() {}
        if gente.len() < CONEXIONES {
            let m = m.clone();
            gente.spawn(async move {
                let _ = Charla::nueva(&m, Box::new(s), a, None).llevar(true).await;
            });
        }
    }
}

async fn comprobar(m: Arc<Motor>, h: Hash, c: Comprobar) {
    if let Some(b) = m.d().bajadas.get_mut(&h) {
        b.comprobando += 1;
    }
    let r = tokio::task::spawn_blocking(move || (c.hacer(), c)).await;
    let mut candado = m.d();
    let d = &mut *candado;
    let Some(b) = d.bajadas.get_mut(&h) else { return };
    b.comprobando -= 1;
    match r {
        Ok((Ok(bien), c)) => {
            if let Some(malo) = b.a.comprobada(&c, bien) {
                b.fuentes.remove(&malo);
                d.echados.insert(malo);
            }
        }
        Ok((Err(e), _)) => b.error = Some(e.to_string()),
        Err(e) => b.error = Some(e.to_string()),
    }
    b.rematar();
    if b.a.ficha.acabada {
        // Sin esperar a los cinco segundos: cortado ahora, se bajaría otra vez.
        drop(candado);
        m.guardar();
    }
}

// ------------------------------------------------------------- servidores

/// Pide las fuentes de un archivo.
fn pedir_fuentes(h: &Hash, bytes: u64) -> Vec<u8> {
    let mut b = h.to_vec();
    if let Ok(n) = u32::try_from(bytes) {
        b.extend(n.to_le_bytes());
    } else {
        b.extend([0; 4]);
        b.extend(bytes.to_le_bytes());
    }
    paquete(0x19, &b)
}

/// Quién tiene un archivo, según un servidor: su número en él y su puerto.
fn leer_fuentes(d: &[u8]) -> Result<(Hash, Vec<(u32, u16)>)> {
    let mut l = Lector(d);
    let h = l.trozo(16)?.try_into()?;
    let n = l.numero(1)?;
    let v = (0..n).map_while(|_| Some((l.numero(4).ok()? as u32, l.numero(2).ok()? as u16))).collect();
    Ok((h, v))
}

impl Motor {
    /// Lo que un servidor ha contestado. Con los de número bajo solo se puede
    /// hacer algo si es el servidor fijo y a nosotros sí se nos puede llamar.
    fn llegan_fuentes(&self, d: &[u8], fijo: bool) {
        let Ok((h, v)) = leer_fuentes(d) else { return };
        let mut g = self.d();
        let g = &mut *g;
        let Some(b) = g.bajadas.get_mut(&h) else { return };
        let yo = g.id;
        let altas = v.iter().filter(|(id, p)| !bajo(*id) && (*id != yo || *p != self.puerto));
        sumar(b, altas.map(|(id, p)| SocketAddrV4::new(ip_de(*id), *p)), self);
        if fijo && !bajo(yo) {
            for (id, _) in v.into_iter().filter(|(id, _)| bajo(*id) && *id != 0) {
                if g.llamados.len() < FUENTES && g.llamados.insert(id, (h, Instant::now())).is_none() {
                    g.llamar.push_back(id);
                }
            }
        }
    }

    fn nodos(&self) -> Option<PathBuf> {
        Some(self.carpeta.as_ref()?.join("nodos"))
    }

    /// Lo siguiente que hacer en Kad: antes buscar que anunciar, y de cada cosa,
    /// lo que lleve más tiempo sin hacerse.
    fn toca_en_kad(&self) -> Option<(Hash, u64, bool)> {
        let mut d = self.d();
        // Si no nos pueden llamar, no sirve de nada decir que se tiene.
        let nos_llaman = !bajo(d.id);
        let hace = |t: Option<Instant>, cada| t.is_none_or(|t| t.elapsed() > cada);
        let buscar = d.bajadas.values_mut().filter(|b| b.quiere() && b.fuentes.len() < FUENTES).filter(|b| hace(b.en_kad, if b.fuentes.is_empty() { REPASO_KAD_SOLO } else { REPASO_KAD }));
        if let Some(b) = buscar.min_by_key(|b| b.en_kad) {
            b.en_kad = Some(Instant::now());
            return Some((b.a.ficha.hash, b.a.ficha.bytes, false));
        }
        let decir = d.bajadas.values_mut().filter(|b| nos_llaman && b.da(self.compartir) && hace(b.dicho_en_kad, ANUNCIO_KAD));
        let b = decir.min_by_key(|b| b.dicho_en_kad)?;
        b.dicho_en_kad = Some(Instant::now());
        Some((b.a.ficha.hash, b.a.ficha.bytes, true))
    }

    fn llegan_de_kad(&self, h: &Hash, v: Vec<SocketAddrV4>) {
        let mut d = self.d();
        let yo = SocketAddrV4::new(ip_de(d.id), self.puerto);
        if let Some(b) = d.bajadas.get_mut(h) {
            sumar(b, v.into_iter().filter(|a| *a != yo), self);
        }
    }

    /// Los archivos por los que toca preguntar a un servidor.
    fn por_preguntar(&self, s: SocketAddrV4, cada: Duration, de_golpe: bool) -> Vec<(Hash, u64)> {
        let mut d = self.d();
        let d = &mut *d;
        let c = d.credito.entry(s).or_insert_with(|| (CREDITO, Instant::now()));
        *c = (CREDITO.min(c.0 + c.1.elapsed().as_secs_f64() / 20.0), Instant::now());
        if c.0 < if de_golpe { CREDITO } else { 1.0 } {
            return Vec::new();
        }
        let mut v: Vec<_> = d
            .bajadas
            .iter_mut()
            .filter(|(_, b)| b.quiere() && b.fuentes.len() < FUENTES)
            .filter(|(_, b)| b.preguntado.get(&s).is_none_or(|t| t.elapsed() > cada))
            .collect();
        // Primero de los que nunca se ha preguntado, y luego los más antiguos.
        v.sort_by_key(|(_, b)| b.preguntado.get(&s).copied());
        v.truncate(c.0 as usize);
        c.0 -= v.len() as f64;
        v.into_iter()
            .map(|(h, b)| {
                b.preguntado.insert(s, Instant::now());
                (*h, b.a.ficha.bytes)
            })
            .collect()
    }

    fn fuera_del_servidor(&self) {
        let mut d = self.d();
        d.id = 0;
        d.servidor = None;
        d.llamar.clear();
        d.llamados.clear();
    }

    fn hay_que_estar(&self) -> bool {
        self.d().bajadas.values().any(|b| b.quiere() || b.da(self.compartir))
    }
}

async fn servidor_fijo(m: Arc<Motor>, lista: Arc<Vec<SocketAddrV4>>) {
    let mut espera = 5;
    loop {
        for s in lista.iter().take(CUANTOS * 2) {
            while !m.hay_que_estar() {
                sleep(Duration::from_secs(1)).await;
            }
            let t = Instant::now();
            let _ = estar_en(&m, *s).await;
            m.fuera_del_servidor();
            // Estuvo un buen rato: fue un corte, no un rechazo.
            espera = if t.elapsed() > Duration::from_secs(120) { 5 } else { (espera * 2).min(120) };
            sleep(Duration::from_secs(espera)).await;
        }
        sleep(Duration::from_secs(5)).await;
    }
}

async fn estar_en(m: &Arc<Motor>, a: SocketAddrV4) -> Result<()> {
    let mut s = timeout(Duration::from_secs(20), conectar(a, &m.salida)).await??;
    s.write_all(&entrada(&m.quien, m.puerto)).await?;
    m.d().servidor = Some(a);
    let mut t = Tubo::nuevo(s);
    let mut ofrecido = Vec::new();
    let mut opciones = 0;
    let mut ultimo = Instant::now();
    let mut dentro = false;
    let entro = Instant::now();
    loop {
        match timeout(Duration::from_secs(1), t.siguiente()).await {
            Ok(p) => match p? {
                (_, 0x40, d) => {
                    let mut l = Lector(&d);
                    let id = l.numero(4)? as u32;
                    if id == 0 {
                        bail!("no deja entrar");
                    }
                    opciones = l.numero(4).unwrap_or(0);
                    m.d().id = id;
                    dentro = true;
                }
                (_, 0x05, _) => bail!("rechazado"),
                (_, 0x42, d) => m.llegan_fuentes(&d, true),
                // Alguien de número bajo quiere algo nuestro: hay que ir a él.
                (_, 0x35, d) => {
                    let mut l = Lector(&d);
                    let ip = ip_de(l.numero(4)? as u32);
                    let quien = SocketAddrV4::new(ip, l.numero(2)? as u16);
                    if publica(ip) || !m.solo_publicas {
                        m.d().devolver.push(quien);
                    }
                }
                _ => {}
            },
            Err(_) if !dentro && entro.elapsed() > Duration::from_secs(40) => bail!("no contesta"),
            Err(_) => {}
        }
        if !dentro {
            continue;
        }
        if !m.hay_que_estar() {
            return Ok(());
        }
        // De doscientos en doscientos, y los demás en la vuelta siguiente.
        let ahora = m.ofrecido();
        ofrecido.retain(|x| ahora.contains(x));
        let nuevos: Vec<_> = ahora.into_iter().filter(|x| !ofrecido.contains(x)).take(200).collect();
        // Uno vacío cada pocos minutos es el «sigo aquí» de la red.
        if !nuevos.is_empty() || ultimo.elapsed() > Duration::from_secs(240) {
            let id = m.d().id;
            t.manda(&ofrecer(&nuevos, id, m.puerto, opciones)).await?;
            ofrecido.extend(nuevos);
            ultimo = Instant::now();
        }
        for (h, n) in m.por_preguntar(a, Duration::from_secs(15 * 60), false) {
            t.manda(&pedir_fuentes(&h, n)).await?;
            ultimo = Instant::now();
        }
        // De uno en uno: el servidor corta a quien pide muchas llamadas.
        let llamar = m.d().llamar.pop_front();
        if let Some(id) = llamar {
            t.manda(&paquete(0x1C, &id.to_le_bytes())).await?;
        }
    }
}

async fn devolver_llamada(m: Arc<Motor>, a: SocketAddrV4) {
    let _hablando = Hablando(m.clone(), a);
    if let Ok(Ok(s)) = timeout(Duration::from_secs(30), conectar(a, &m.salida)).await {
        let _ = Charla::nueva(&m, s, a, None).llevar(false).await;
    }
}

/// Lo que se comparte, para que otros lo encuentren.
fn ofrecer(v: &[(Hash, String, u64, bool)], id: u32, puerto: u16, opciones: u64) -> Vec<u8> {
    let mut b = (v.len() as u32).to_le_bytes().to_vec();
    for (h, nombre, bytes, entero) in v {
        b.extend(h);
        // Los servidores que comprimen usan ese hueco para decir si está entero.
        if opciones & 1 != 0 {
            let n = if *entero { 0xFB } else { 0xFC };
            b.extend([n; 6]);
        } else {
            b.extend(if bajo(id) { 0 } else { id }.to_le_bytes());
            b.extend(if bajo(id) { 0 } else { puerto }.to_le_bytes());
        }
        let alto = (bytes >> 32) as u32;
        b.extend((2 + u32::from(alto > 0)).to_le_bytes());
        b.extend([0x02, 1, 0, 0x01]);
        con_largo(&mut b, nombre);
        etiqueta_num(&mut b, 0x02, *bytes as u32);
        if alto > 0 {
            etiqueta_num(&mut b, 0x3A, alto);
        }
    }
    paquete(0x15, &b)
}

/// Pregunta a los otros servidores, que conocen a otra gente.
async fn visitas(m: Arc<Motor>, lista: Arc<Vec<SocketAddrV4>>) {
    loop {
        sleep(Duration::from_secs(3)).await;
        let fijo = m.d().servidor;
        let mut todas = JoinSet::new();
        for s in lista.iter().take(CUANTOS).copied().filter(|s| Some(*s) != fijo) {
            let v = m.por_preguntar(s, VISITAS, true);
            if !v.is_empty() {
                let m = m.clone();
                todas.spawn(async move { timeout(Duration::from_secs(40), visitar(&m, s, v)).await });
            }
        }
        while todas.join_next().await.is_some() {}
    }
}

async fn visitar(m: &Arc<Motor>, a: SocketAddrV4, archivos: Vec<(Hash, u64)>) -> Result<()> {
    let mut s = conectar(a, &m.salida).await?;
    s.write_all(&entrada(&m.quien, m.puerto)).await?;
    let mut faltan = archivos.len();
    while faltan > 0 {
        match recibir(&mut s).await? {
            (0x40, _) => {
                for (h, n) in &archivos {
                    s.write_all(&pedir_fuentes(h, *n)).await?;
                }
            }
            (0x05, _) => bail!("rechazado"),
            (0x42, d) => {
                m.llegan_fuentes(&d, false);
                faltan -= 1;
            }
            _ => {}
        }
    }
    let _ = s.shutdown().await;
    Ok(())
}

// --------------------------------------------------------------- paquetes

/// Una conexión, leída de forma que se pueda dejar a medias: lo que ya ha
/// llegado se guarda para la siguiente vez.
struct Tubo {
    r: ReadHalf<Box<dyn Canal>>,
    w: WriteHalf<Box<dyn Canal>>,
    b: Vec<u8>,
}

impl Tubo {
    fn nuevo(s: Box<dyn Canal>) -> Self {
        let (r, w) = tokio::io::split(s);
        Self { r, w, b: Vec::with_capacity(16 << 10) }
    }

    async fn siguiente(&mut self) -> Result<(u8, u8, Vec<u8>)> {
        const TOPE: usize = 2 << 20;
        loop {
            if self.b.len() >= 6 {
                let clase = self.b[0];
                let n = u32::from_le_bytes([self.b[1], self.b[2], self.b[3], self.b[4]]) as usize;
                if !matches!(clase, ED2K | EMULE | 0xD4) || n == 0 || n > TOPE {
                    bail!("no habla eD2k");
                }
                if self.b.len() >= 5 + n {
                    let resto = self.b.split_off(5 + n);
                    let p = std::mem::replace(&mut self.b, resto);
                    if clase != 0xD4 {
                        return Ok((clase, p[5], p[6..].to_vec()));
                    }
                    let mut suelto = Vec::new();
                    use std::io::Read;
                    flate2::read::ZlibDecoder::new(&p[6..]).take(TOPE as u64 * 2).read_to_end(&mut suelto)?;
                    return Ok((EMULE, p[5], suelto));
                }
            }
            if self.r.read_buf(&mut self.b).await? == 0 {
                bail!("ha colgado");
            }
        }
    }

    async fn manda(&mut self, p: &[u8]) -> Result<()> {
        timeout(Duration::from_secs(60), self.w.write_all(p)).await??;
        Ok(())
    }
}

fn de(clase: u8, orden: u8, datos: &[u8]) -> Vec<u8> {
    let mut p = paquete(orden, datos);
    p[0] = clase;
    p
}

/// Quién es el otro, según él.
#[derive(Default)]
struct Otro {
    quien: Hash,
    id: u32,
    puerto: u16,
    programa: String,
    intercambia: bool,
}

fn saludo(m: &Motor) -> Vec<u8> {
    let mut b = m.quien.to_vec();
    b.extend(m.d().id.to_le_bytes());
    b.extend(m.puerto.to_le_bytes());
    b.extend(6u32.to_le_bytes());
    // El nombre de quien lo usa, que es público, y el del programa: el mismo.
    for n in [0x01, 0x55] {
        b.extend([0x02, 1, 0, n]);
        con_largo(&mut b, "Todo Downloader");
    }
    etiqueta_num(&mut b, 0x11, 0x3C);
    etiqueta_num(&mut b, 0xFB, 0x0000_C800);
    // Nombres en UTF-8, intercambio de fuentes (versión 3), y nadie puede pedir
    // la lista de lo que se comparte.
    etiqueta_num(&mut b, 0xFA, 1 << 28 | 3 << 12 | 1 << 2);
    // Archivos de más de 4 GB.
    etiqueta_num(&mut b, 0xFE, 1 << 4);
    let s = m.d().servidor;
    b.extend(s.map_or([0; 4], |s| s.ip().octets()));
    b.extend(s.map_or(0, |s| s.port()).to_le_bytes());
    b
}

fn leer_saludo(mut l: Lector) -> Result<Otro> {
    let mut o = Otro { quien: l.trozo(16)?.try_into()?, id: l.numero(4)? as u32, puerto: l.numero(2)? as u16, ..Default::default() };
    let mut version = None;
    let mut modificado = String::new();
    for _ in 0..l.numero(4)?.min(100) {
        match l.etiqueta() {
            Ok((Nombre::Num(0xFB), Valor::Num(n))) => version = Some(n as u32),
            Ok((Nombre::Num(0xFA), Valor::Num(n))) => o.intercambia = n >> 12 & 15 != 0,
            Ok((Nombre::Num(0x55), Valor::Texto(t))) => modificado = limpiar(&t),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    o.programa = programa(version);
    if !modificado.is_empty() {
        o.programa = format!("{} · {}", o.programa, modificado.chars().take(24).collect::<String>());
    }
    Ok(o)
}

/// El programa que usa el otro. No todos dicen la verdad.
fn programa(v: Option<u32>) -> String {
    let Some(v) = v else { return "eD2k".into() };
    let (a, b, c) = (v >> 17 & 0x7F, v >> 10 & 0x7F, v >> 7 & 7);
    match v >> 24 {
        0 => format!("eMule {a}.{b}{}", (b'a' + c as u8) as char),
        2 => format!("xMule {a}.{b}.{c}"),
        3 => format!("aMule {a}.{b}.{c}"),
        4 | 0x28 => "Shareaza".into(),
        5 => "eMule Plus".into(),
        6 => "Hydranode".into(),
        0x0A | 0x34 | 0x98 => "MLDonkey".into(),
        0x14 => "lphant".into(),
        0x32 => "eDonkey Hybrid".into(),
        _ => "eD2k".into(),
    }
}

// ---------------------------------------------------------------- charla

struct Pendiente {
    b: Bloque,
    datos: Vec<u8>,
}

/// Una conversación con otro usuario. Por la misma conexión se puede bajar de
/// él y mandarle a la vez.
struct Charla<'a> {
    m: &'a Arc<Motor>,
    t: Tubo,
    a: SocketAddrV4,
    otro: Otro,
    /// Lo que se le pide.
    quiero: Option<Hash>,
    pend: Vec<Pendiente>,
    preguntado: Option<Instant>,
    /// Nos ha dado el turno y no se lo hemos devuelto.
    me_da: bool,
    oido: Instant,
    /// Lo que se le da.
    doy: Option<Hash>,
    pedidos: VecDeque<(u64, u64)>,
    /// Lo ya servido en este turno: los demás repiten cada petición con lo que
    /// tienen en marcha, y cuentan con que se descarte.
    servidos: HashSet<(u64, u64)>,
    hueco: Option<OwnedSemaphorePermit>,
    dado: u64,
    en_mano: Option<(u64, Vec<u8>, usize)>,
    puede: Instant,
}

impl<'a> Charla<'a> {
    fn nueva(m: &'a Arc<Motor>, s: Box<dyn Canal>, a: SocketAddrV4, quiero: Option<Hash>) -> Self {
        Self {
            m,
            t: Tubo::nuevo(s),
            a,
            otro: Otro::default(),
            quiero,
            pend: Vec::new(),
            preguntado: None,
            me_da: false,
            oido: Instant::now(),
            doy: None,
            pedidos: VecDeque::new(),
            servidos: HashSet::new(),
            hueco: None,
            dado: 0,
            en_mano: None,
            puede: Instant::now(),
        }
    }

    /// Hace algo con lo apuntado de esta fuente en un archivo.
    fn con<R>(&self, h: Option<Hash>, f: impl FnOnce(&mut Bajada, SocketAddrV4) -> R) -> Option<R> {
        self.m.d().bajadas.get_mut(&h?).map(|b| f(b, self.a))
    }

    fn trato(&self, h: Option<Hash>, t: Trato) {
        self.con(h, |b, a| {
            if let Some(f) = b.fuentes.get_mut(&a) {
                f.trato = t;
            }
        });
    }

    async fn llevar(mut self, entrante: bool) -> Result<()> {
        timeout(Duration::from_secs(40), self.presentarse(entrante)).await??;
        // De los que llegan, el puerto de verdad es el que dicen.
        let _hablando = if entrante {
            self.a.set_port(self.otro.puerto);
            let nuevo = {
                let mut d = self.m.d();
                if d.echados.contains(&self.a) || self.otro.quien == self.m.quien {
                    bail!("no");
                }
                let id = self.otro.id;
                let nuevo = d.hablando.insert(self.a);
                self.quiero = d.llamados.remove(&id).map(|x| x.0).filter(|_| bajo(id)).or_else(|| {
                    let b = d.bajadas.iter().find(|(_, b)| b.quiere() && b.fuentes.contains_key(&self.a));
                    b.map(|(h, _)| *h).filter(|_| nuevo)
                });
                nuevo
            };
            nuevo.then(|| Hablando(self.m.clone(), self.a))
        } else {
            None
        };
        self.apuntar(self.quiero);
        // Si es alguien en cuya cola se está, viene a dar el turno: volver a
        // preguntarle ahora contaría como insistir.
        let sabido = self.con(self.quiero, |b, a| b.fuentes.get(&a).is_some_and(|f| f.tiene.is_some()));
        if sabido == Some(false) {
            self.preguntar().await?;
        }
        self.bucle().await
    }

    /// Se apunta que se está con él en este archivo.
    fn apuntar(&self, h: Option<Hash>) {
        let (programa, id) = (self.otro.programa.clone(), self.otro.id);
        self.con(h, |b, a| {
            let f = b.fuentes.entry(a).or_insert_with(|| Fuente::nueva(None));
            f.conectada = true;
            f.fallos = 0;
            f.programa = programa;
            f.bajo = bajo(id).then_some(id);
        });
    }

    async fn presentarse(&mut self, entrante: bool) -> Result<()> {
        if !entrante {
            let mut b = vec![16];
            b.extend(saludo(self.m));
            self.t.manda(&paquete(0x01, &b)).await?;
        }
        loop {
            match self.t.siguiente().await? {
                (ED2K, 0x01, d) => {
                    self.otro = leer_saludo(Lector(d.get(1..).unwrap_or_default()))?;
                    self.t.manda(&paquete(0x4C, &saludo(self.m))).await?;
                    if entrante {
                        return Ok(());
                    }
                }
                (ED2K, 0x4C, d) if !entrante => {
                    self.otro = leer_saludo(Lector(&d))?;
                    return Ok(());
                }
                _ => {}
            }
        }
    }

    /// Si tiene otro de los que se buscan, se sigue con ese sin colgar. Con el
    /// turno ya dado, además, se conserva.
    async fn pasar_a_otro(&mut self) -> Result<()> {
        if let Some(h) = self.quiero {
            self.dejar(h);
        }
        let a = self.a;
        let otro = {
            let mut d = self.m.d();
            let ahora = Instant::now();
            // Ya no se está en su cola: si se añade otro archivo que tiene,
            // pedírselo no es insistir.
            let puede = d.pedidas.get_mut(&a).is_none_or(|p| {
                p.en_cola = false;
                p.admite(ahora)
            });
            let mut v = d.bajadas.iter_mut().filter(|(h, b)| puede && b.quiere() && Some(**h) != self.quiero);
            v.find_map(|(h, b)| {
                let f = b.fuentes.get_mut(&a)?;
                (!f.conectada && f.proxima.is_some_and(|t| t <= ahora)).then(|| {
                    f.proxima = None;
                    *h
                })
            })
        };
        self.quiero = otro;
        self.apuntar(otro);
        self.preguntado = None;
        if otro.is_none() {
            // El hueco, para otro.
            if std::mem::take(&mut self.me_da) {
                self.t.manda(&paquete(0x56, &[])).await?;
            }
            return Ok(());
        }
        // Está en la función que llama a esta: sin caja, no tendría tamaño.
        Box::pin(self.preguntar()).await
    }

    /// ¿Tiene el archivo? ¿Qué partes?
    async fn preguntar(&mut self) -> Result<()> {
        let Some(h) = self.quiero else { return Ok(()) };
        self.preguntado = Some(Instant::now());
        self.oido = Instant::now();
        self.t.manda(&paquete(0x58, &h)).await?;
        if self.con(self.quiero, |b, _| b.a.ficha.partes_de_red()).unwrap_or(1) > 1 {
            self.t.manda(&paquete(0x4F, &h)).await?;
        }
        Ok(())
    }

    /// Ya se sabe lo que tiene: a la cola, si vale la pena.
    async fn sabido(&mut self, tiene: Vec<bool>) -> Result<()> {
        let Some(h) = self.quiero else { return Ok(()) };
        let intercambia = self.otro.intercambia;
        let Some((interesa, faltan_hashes, pedir)) = self.con(self.quiero, |b, a| {
            let interesa = b.a.interesa(|p| tiene.get(p).copied().unwrap_or(false));
            let pocas = b.fuentes.len() < FUENTES / 2;
            let mut pedir = false;
            if let Some(f) = b.fuentes.get_mut(&a) {
                f.tiene = Some(tiene);
                f.trato = if interesa { Trato::EnSuCola(0) } else { Trato::SinNada };
                pedir = intercambia && pocas && f.fuentes_pedidas.is_none_or(|t| t.elapsed() > Duration::from_secs(2400));
                if pedir {
                    f.fuentes_pedidas = Some(Instant::now());
                }
            }
            (interesa, b.a.ficha.faltan_hashes(), pedir)
        }) else {
            return Ok(());
        };
        if pedir {
            // La petición clásica: a la moderna, fuera de un paquete múltiple,
            // aMule contesta colgando.
            self.t.manda(&de(EMULE, 0x81, &h)).await?;
        }
        if faltan_hashes {
            self.t.manda(&paquete(0x51, &h)).await?;
        } else if interesa {
            {
                let mut d = self.m.d();
                let p = Pedida::tras(d.pedidas.get(&self.a), Instant::now(), !self.otro.programa.starts_with("eMule"));
                d.pedidas.insert(self.a, p);
            }
            self.t.manda(&paquete(0x54, &h)).await?;
        } else {
            self.pasar_a_otro().await?;
        }
        Ok(())
    }

    /// Le pide más, para que siempre tenga algo por mandar.
    async fn pedir_bloques(&mut self) -> Result<()> {
        let Some(h) = self.quiero else { return Ok(()) };
        if self.pend.len() > 3 {
            return Ok(());
        }
        let ya: Vec<Bloque> = self.pend.iter().map(|p| p.b).collect();
        let v = self
            .con(self.quiero, |b, a| {
                if !b.quiere() {
                    return Vec::new();
                }
                let hay = b.escasez();
                let tiene = b.fuentes.get(&a).and_then(|f| f.tiene.clone()).unwrap_or_default();
                b.a.elegir(a, |p| tiene.get(p).copied().unwrap_or(false), &hay, 3, &ya)
            })
            .unwrap_or_default();
        if v.is_empty() {
            if self.pend.is_empty() {
                // No le queda nada que nos sirva.
                self.trato(self.quiero, Trato::SinNada);
                self.pasar_a_otro().await?;
            }
            return Ok(());
        }
        let grande = v.iter().any(|b| b.fin > u64::from(u32::MAX));
        let mut p = h.to_vec();
        for de_que in [|b: &Bloque| b.ini, |b: &Bloque| b.fin] {
            for i in 0..3 {
                let n = v.get(i).map_or(0, de_que);
                p.extend(&n.to_le_bytes()[..if grande { 8 } else { 4 }]);
            }
        }
        self.pend.extend(v.into_iter().map(|b| Pendiente { b, datos: Vec::with_capacity((b.fin - b.ini) as usize) }));
        self.t.manda(&if grande { de(EMULE, 0xA3, &p) } else { paquete(0x47, &p) }).await
    }

    /// Un trozo de un bloque.
    async fn llega(&mut self, d: &[u8], n: usize) -> Result<()> {
        let mut l = Lector(d);
        let h: Hash = l.trozo(16)?.try_into()?;
        let (ini, fin) = (l.numero(n)?, l.numero(n)?);
        if Some(h) != self.quiero || fin.checked_sub(ini) != Some(l.0.len() as u64) {
            bail!("manda lo que no es");
        }
        let largo = l.0.len();
        self.con(self.quiero, |b, a| {
            b.bajado += largo as u64;
            if let Some(f) = b.fuentes.get_mut(&a) {
                f.bajado += largo as u64;
                f.trato = Trato::NosManda;
            }
        });
        // Solo lo que se ha pedido y en su orden; lo repetido se tira.
        let Some(i) = self.pend.iter().position(|p| p.b.ini + p.datos.len() as u64 == ini && fin <= p.b.fin) else {
            return Ok(());
        };
        self.pend[i].datos.extend(l.0);
        if fin == self.pend[i].b.fin {
            let p = self.pend.remove(i);
            self.bloque_entero(p).await?;
            self.pedir_bloques().await?;
        }
        sleep_until(self.m.baja.cobrar(largo)).await;
        Ok(())
    }

    async fn bloque_entero(&mut self, p: Pendiente) -> Result<()> {
        let b = p.b;
        let f = self.con(self.quiero, |x, _| {
            x.a.soltar(b);
            x.a.para_escribir(b)
        });
        let r = match f {
            Some(Ok(Some(f))) => tokio::task::spawn_blocking(move || escribir_en(&f, &p.datos, b.ini)).await?,
            Some(Err(e)) => Err(e),
            _ => return Ok(()),
        };
        if let Err(e) = r {
            // Disco lleno, casi siempre.
            self.con(self.quiero, |b, _| b.error = Some(e.to_string()));
            bail!("disco");
        }
        if let (Some(h), Some(Some(c))) = (self.quiero, self.con(self.quiero, |x, a| x.a.escrito(b, a))) {
            // Aparte: si esta conexión se corta, la comprobación sigue.
            tokio::spawn(comprobar(self.m.clone(), h, c));
        }
        Ok(())
    }

    async fn bucle(&mut self) -> Result<()> {
        let mut tic = tokio::time::interval(Duration::from_secs(1));
        loop {
            let manda = self.hueco.is_some() && (self.en_mano.is_some() || !self.pedidos.is_empty());
            tokio::select! {
                p = self.t.siguiente() => {
                    let (clase, orden, d) = p?;
                    self.oido = Instant::now();
                    self.atiende(clase, orden, &d).await?;
                }
                _ = sleep_until(self.puede), if manda => self.mandar().await?,
                _ = tic.tick() => self.repasa().await?,
            }
        }
    }

    async fn repasa(&mut self) -> Result<()> {
        if let Some(h) = self.quiero {
            if self.con(self.quiero, |b, _| b.quiere()) != Some(true) {
                if !self.pend.is_empty() {
                    let _ = self.t.manda(&paquete(0x56, &[])).await;
                }
                self.dejar(h);
                self.quiero = None;
            }
        }
        // Mientras tanto se puede haber añadido otro archivo que esta persona
        // tenga.
        let ahora = Instant::now();
        if self.quiero.is_none() && self.m.d().pedidas.get(&self.a).is_none_or(|p| p.admite(ahora)) {
            self.pasar_a_otro().await?;
        }
        if let Some(h) = self.doy {
            let compartir = self.m.compartir;
            if self.con(self.doy, |b, _| b.da(compartir)) != Some(true) {
                self.no_dar_mas(h);
            } else if self.hueco.is_none() {
                self.dar_turno().await?;
            }
        }
        // Se le pidió algo y no manda.
        if !self.pend.is_empty() && self.oido.elapsed() > Duration::from_secs(100) {
            bail!("no manda");
        }
        // Dado un hueco, no pide.
        if self.hueco.is_some() && self.pedidos.is_empty() && self.en_mano.is_none() && self.oido.elapsed() > Duration::from_secs(60) {
            bail!("no pide");
        }
        if (self.quiero.is_none() && self.doy.is_none() && self.oido.elapsed() > Duration::from_secs(30))
            || (self.pend.is_empty() && self.hueco.is_none() && self.oido.elapsed() > Duration::from_secs(300))
        {
            bail!("no hay más que hablar");
        }
        Ok(())
    }

    async fn atiende(&mut self, clase: u8, orden: u8, d: &[u8]) -> Result<()> {
        let suyo = |d: &[u8]| -> Option<Hash> { d.get(..16)?.try_into().ok() };
        let mio = suyo(d).is_some() && suyo(d) == self.quiero;
        match (clase, orden) {
            // ---- lo que contesta a lo nuestro
            (ED2K, 0x59) if mio => {
                // De una sola parte no hay más que saber: lo tiene.
                if self.con(self.quiero, |b, _| b.a.ficha.partes_de_red()) == Some(1) {
                    self.sabido(vec![true]).await?;
                }
            }
            (ED2K, 0x50) if mio => {
                let mut l = Lector(&d[16..]);
                let n = l.numero(2)? as usize;
                let partes = self.con(self.quiero, |b, _| (b.a.ficha.partes(), b.a.ficha.partes_de_red()));
                let Some((partes, de_red)) = partes else { return Ok(()) };
                let tiene = if n == 0 {
                    vec![true; partes]
                } else if n == de_red || n == partes {
                    let bits = l.trozo(n.div_ceil(8))?;
                    (0..partes).map(|p| bits[p / 8] & 1 << (p % 8) != 0).collect()
                } else {
                    bail!("habla de otro archivo");
                };
                self.sabido(tiene).await?;
            }
            (ED2K, 0x48) if mio => {
                self.con(self.quiero, |b, a| b.fuentes.remove(&a));
                self.pasar_a_otro().await?;
            }
            (ED2K, 0x52) if mio => {
                let mut l = Lector(&d[16..]);
                let n = l.numero(2)?;
                let v = (0..n).map(|_| Ok(l.trozo(16)?.try_into()?)).collect::<Result<Vec<Hash>>>()?;
                if self.con(self.quiero, |b, _| b.a.poner_hashes(v)) == Some(false) {
                    bail!("huellas falsas");
                }
                let tiene = self.con(self.quiero, |b, a| b.fuentes.get(&a).and_then(|f| f.tiene.clone())).flatten();
                if let Some(t) = tiene {
                    self.sabido(t).await?;
                }
            }
            (EMULE, 0x60) => self.trato(self.quiero, Trato::EnSuCola(Lector(d).numero(2)? as u32)),
            (ED2K, 0x5C) => self.trato(self.quiero, Trato::EnSuCola(Lector(d).numero(4)? as u32)),
            (ED2K, 0x55) => {
                self.me_da = self.quiero.is_some();
                if self.quiero.is_none() {
                    self.t.manda(&paquete(0x56, &[])).await?;
                } else if self.con(self.quiero, |b, a| b.fuentes.get(&a).is_some_and(|f| f.tiene.is_some())) == Some(true) {
                    self.pedir_bloques().await?;
                } else {
                    // Nos toca antes de saber qué tiene: se pregunta, y ya lo
                    // volverá a dar.
                    self.preguntar().await?;
                }
            }
            (ED2K, 0x57) => {
                self.me_da = false;
                self.soltar();
                self.trato(self.quiero, Trato::EnSuCola(0));
            }
            (ED2K, 0x46) => self.llega(d, 4).await?,
            (EMULE, 0xA2) => self.llega(d, 8).await?,
            (EMULE, 0x40 | 0xA1) => bail!("comprime sin que se le pida"),
            (EMULE, 0x82) => self.mas_fuentes(d)?,
            // ---- lo que pide él
            (ED2K, 0x58 | 0x4F | 0x51 | 0x54 | 0x47) | (EMULE, 0xA3) => {
                let Some(h) = suyo(d) else { bail!("petición cortada") };
                self.pide(orden, h, &d[16..]).await?;
            }
            (ED2K, 0x56 | 0x49) => {
                if let Some(h) = self.doy {
                    self.no_dar_mas(h);
                }
            }
            (ED2K, 0x01) => {
                self.t.manda(&paquete(0x4C, &saludo(self.m))).await?;
            }
            (EMULE, 0x01) => self.t.manda(&de(EMULE, 0x02, &[0x3C, 1, 0, 0, 0, 0])).await?,
            (EMULE, 0x97) => self.t.manda(&de(EMULE, 0x98, &self.a.ip().octets())).await?,
            _ => {}
        }
        Ok(())
    }

    /// Otras fuentes que él conoce.
    fn mas_fuentes(&mut self, d: &[u8]) -> Result<()> {
        let mut l = Lector(d);
        let h: Hash = l.trozo(16)?.try_into()?;
        let n = l.numero(2)? as usize;
        // La versión 1 no lleva quién es cada uno, y la 4 añade un byte.
        let cada = l.0.len() / n.max(1);
        if n > 0 && !(matches!(cada, 12 | 28 | 29) && l.0.len() == n * cada) {
            return Ok(());
        }
        let mut nuevas = Vec::new();
        for _ in 0..n {
            let id = l.numero(4)? as u32;
            let puerto = l.numero(2)? as u16;
            l.trozo(cada - 6)?;
            // Desde la versión 3, que es la que se pide, la dirección va al revés.
            let id = if cada > 12 { id.swap_bytes() } else { id };
            if !bajo(id) && (id != self.m.d().id || puerto != self.m.puerto) {
                nuevas.push(SocketAddrV4::new(ip_de(id), puerto));
            }
        }
        // Solo del archivo por el que se preguntó.
        if Some(h) == self.quiero {
            let m = self.m;
            self.con(self.quiero, |b, _| sumar(b, nuevas.into_iter(), m));
        }
        Ok(())
    }

    async fn pide(&mut self, orden: u8, h: Hash, resto: &[u8]) -> Result<()> {
        let compartir = self.m.compartir;
        let f = self.con(Some(h), |b, _| b.da(compartir).then(|| b.a.ficha.clone())).flatten();
        let Some(f) = f else {
            return self.t.manda(&paquete(0x48, &h)).await;
        };
        let mut b = h.to_vec();
        match orden {
            0x58 => {
                con_largo(&mut b, &f.nombre);
                self.t.manda(&paquete(0x59, &b)).await?;
            }
            0x4F => {
                if f.acabada {
                    b.extend([0, 0]);
                } else {
                    let n = f.partes_de_red();
                    b.extend((n as u16).to_le_bytes());
                    let mut bits = vec![0u8; n.div_ceil(8)];
                    (0..n).filter(|p| f.parte_buena(*p)).for_each(|p| bits[p / 8] |= 1 << (p % 8));
                    b.extend(bits);
                }
                self.t.manda(&paquete(0x50, &b)).await?;
            }
            0x51 => {
                b.extend((f.hashes().len() as u16).to_le_bytes());
                f.hashes().iter().for_each(|x| b.extend(x));
                self.t.manda(&paquete(0x52, &b)).await?;
            }
            0x54 => {
                if self.doy != Some(h) {
                    // Con el turno ya dado, cambiar de archivo no lo quita.
                    let hueco = self.hueco.take();
                    if let Some(antes) = self.doy {
                        self.no_dar_mas(antes);
                    }
                    self.doy = Some(h);
                    if hueco.is_some() {
                        self.hueco = hueco;
                        self.apuntar(self.doy);
                        return self.t.manda(&paquete(0x55, &[])).await;
                    }
                    self.apuntar(self.doy);
                    if self.quiero != self.doy {
                        self.trato(self.doy, Trato::EnNuestraCola);
                    }
                }
                {
                    let mut d = self.m.d();
                    let quien = self.otro.quien;
                    let ahora = Instant::now();
                    match d.turno.iter_mut().find(|t| t.quien == quien) {
                        Some(t) => (t.visto, t.conectado) = (ahora, true),
                        None => d.turno.push(Turno { quien, visto: ahora, conectado: true }),
                    }
                }
                if self.hueco.is_none() && !self.dar_turno().await? {
                    let puesto = self.m.d().turno.iter().position(|t| t.quien == self.otro.quien).unwrap_or(0) + 1;
                    let mut b = (puesto.min(0xFFFF) as u16).to_le_bytes().to_vec();
                    b.extend([0; 10]);
                    self.t.manda(&de(EMULE, 0x60, &b)).await?;
                }
            }
            _ => {
                let n = if orden == 0xA3 { 8 } else { 4 };
                let mut l = Lector(resto);
                let v = (0..6).map(|_| l.numero(n)).collect::<Result<Vec<_>>>()?;
                for i in 0..3 {
                    let p = (v[i], v[i + 3]);
                    if p.0 < p.1 && self.pedidos.len() < 30 && self.doy == Some(h) && self.servidos.insert(p) {
                        self.pedidos.push_back(p);
                    }
                }
            }
        }
        Ok(())
    }

    /// Le toca si hay hueco y nadie de los que están esperaba antes.
    async fn dar_turno(&mut self) -> Result<bool> {
        let toca = {
            let mut d = self.m.d();
            let delante = d.turno.iter().take_while(|t| t.quien != self.otro.quien).filter(|t| t.conectado).count();
            if delante < self.m.huecos.available_permits() {
                self.hueco = self.m.huecos.clone().try_acquire_owned().ok();
            }
            if self.hueco.is_some() {
                d.turno.retain(|t| t.quien != self.otro.quien);
            }
            self.hueco.is_some()
        };
        if toca {
            self.dado = 0;
            self.oido = Instant::now();
            self.t.manda(&paquete(0x55, &[])).await?;
        }
        Ok(toca)
    }

    /// El siguiente trozo de lo que ha pedido.
    async fn mandar(&mut self) -> Result<()> {
        let Some(h) = self.doy else { return Ok(()) };
        if self.en_mano.is_none() {
            let Some((ini, fin)) = self.pedidos.pop_front() else { return Ok(()) };
            // Lo que no es bueno o no existe, no se da: se calla, como eMule.
            let Some(f) = self.con(self.doy, |b, _| b.a.para_leer(ini, fin)).flatten() else { return Ok(()) };
            let r = tokio::task::spawn_blocking(move || {
                let mut v = vec![0; (fin - ini) as usize];
                leer_en(&f, &mut v, ini).map(|()| v)
            })
            .await?;
            match r {
                Ok(v) => self.en_mano = Some((ini, v, 0)),
                Err(e) => {
                    // Lo han movido o borrado.
                    self.con(self.doy, |b, _| b.error = Some(e.to_string()));
                    bail!("disco");
                }
            }
        }
        let Some((ini, v, van)) = &mut self.en_mano else { return Ok(()) };
        let n = (v.len() - *van).min(TROZO as usize);
        let (a, z) = (*ini + *van as u64, *ini + (*van + n) as u64);
        let grande = z > u64::from(u32::MAX);
        let mut p = h.to_vec();
        let ancho = if grande { 8 } else { 4 };
        p.extend(&a.to_le_bytes()[..ancho]);
        p.extend(&z.to_le_bytes()[..ancho]);
        p.extend(&v[*van..*van + n]);
        *van += n;
        if *van == v.len() {
            self.en_mano = None;
        }
        let p = if grande { de(EMULE, 0xA2, &p) } else { paquete(0x46, &p) };
        self.t.manda(&p).await?;
        self.oido = Instant::now();
        self.puede = self.m.sube.cobrar(n);
        self.dado += n as u64;
        self.con(self.doy, |b, a| {
            b.a.ficha.subido += n as u64;
            b.a.sucia = true;
            if let Some(f) = b.fuentes.get_mut(&a) {
                f.subido += n as u64;
                if f.trato != Trato::NosManda {
                    f.trato = Trato::LeMandamos;
                }
            }
        });
        // Que pase el siguiente.
        if self.dado >= TANDA && self.en_mano.is_none() && self.m.d().turno.iter().any(|t| t.conectado) {
            self.hueco = None;
            self.pedidos.clear();
            self.servidos.clear();
            self.t.manda(&paquete(0x57, &[])).await?;
            self.m.d().turno.push(Turno { quien: self.otro.quien, visto: Instant::now(), conectado: true });
            if self.quiero != self.doy {
                self.trato(self.doy, Trato::EnNuestraCola);
            }
        }
        Ok(())
    }

    /// Lo pedido y no recibido, libre para otros.
    fn soltar(&mut self) {
        let v: Vec<_> = self.pend.drain(..).map(|p| p.b).collect();
        self.con(self.quiero, |b, _| v.into_iter().for_each(|x| b.a.soltar(x)));
    }

    /// Se acaba de pedirle este archivo: cuándo volver.
    fn dejar(&mut self, h: Hash) {
        self.soltar();
        let preguntado = self.preguntado;
        let yo_bajo = bajo(self.m.d().id);
        let sigue = self.doy == Some(h);
        self.con(Some(h), |b, a| {
            b.a.se_va(a);
            let Some(f) = b.fuentes.get_mut(&a) else { return };
            f.conectada = sigue;
            let cuando = match f.trato {
                Trato::SinNada => REPASO * 2,
                // Se ha cortado a medias: en cuanto deje de contar como insistir.
                Trato::NosManda => REPASO_BAJO,
                _ if yo_bajo => REPASO_BAJO,
                _ => REPASO,
            };
            // En su cola se sigue estando aunque se corte.
            if !matches!(f.trato, Trato::EnSuCola(_) | Trato::SinNada) {
                f.trato = Trato::Nada;
            }
            if let Some(t) = preguntado {
                let t = (t + cuando).max(Instant::now() + Duration::from_secs(30));
                f.proxima = f.bajo.is_none().then_some(t);
            }
        });
    }

    fn no_dar_mas(&mut self, h: Hash) {
        self.doy = None;
        self.hueco = None;
        self.pedidos.clear();
        self.servidos.clear();
        self.en_mano = None;
        let (quien, quiero) = (self.otro.quien, self.quiero);
        self.m.d().turno.retain(|t| t.quien != quien);
        self.con(Some(h), |b, a| {
            if quiero != Some(h) {
                let Some(f) = b.fuentes.get_mut(&a) else { return };
                f.trato = Trato::Nada;
                f.conectada = false;
                // Quien viene a por lo que falta suele tener otros trozos.
                if f.proxima.is_none() && f.bajo.is_none() && b.a.interesa(|_| true) {
                    f.proxima = Some(Instant::now() + Duration::from_secs(60));
                }
            }
        });
    }
}

/// Pase lo que pase (corte, error, apagado de golpe), lo apuntado se deshace.
impl Drop for Charla<'_> {
    fn drop(&mut self) {
        let (quien, doy, quiero) = (self.otro.quien, self.doy, self.quiero);
        let esperaba = doy.is_some() && self.hueco.is_none();
        if let Some(h) = quiero {
            self.dejar(h);
        }
        if esperaba {
            // Conserva el puesto: si vuelve, no empieza de cero.
            if let Some(t) = self.m.d().turno.iter_mut().find(|t| t.quien == quien) {
                t.conectado = false;
            }
        } else if let Some(h) = doy {
            self.no_dar_mas(h);
        }
        for h in [quiero, doy].into_iter().flatten() {
            self.con(Some(h), |b, a| {
                if let Some(f) = b.fuentes.get_mut(&a) {
                    f.conectada = false;
                    if matches!(f.trato, Trato::Conectando | Trato::NosManda | Trato::LeMandamos | Trato::EnNuestraCola) {
                        f.trato = Trato::Nada;
                    }
                }
                // Vino a por el archivo y no se puede volver a él.
                b.fuentes.retain(|_, f| f.conectada || f.proxima.is_some() || f.trato == Trato::Conectando);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::archivo::huellas;
    use super::super::Enlace;
    use super::*;
    use tokio::net::{TcpListener, TcpStream};

    fn carpeta(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("td-ed2k-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn datos(n: usize) -> Vec<u8> {
        (0..n as u32).map(|i| (i.wrapping_mul(2654435761) >> 11) as u8).collect()
    }

    async fn motor(servidores: Vec<SocketAddrV4>, c: Option<PathBuf>, sube: u32) -> Arc<Motor> {
        let o = Opciones { sube_kbps: sube, ..Default::default() };
        abierto(servidores, c, &o).await
    }

    async fn abierto(servidores: Vec<SocketAddrV4>, c: Option<PathBuf>, o: &Opciones) -> Arc<Motor> {
        let nodos = std::env::var("TD_NODOS").ok().map(|r| super::super::kad::leer_lista(&std::fs::read(r).unwrap()).unwrap());
        let e = Entradas { servidores, nodos: nodos.unwrap_or_default() };
        let m = Motor::abrir(Box::pin(std::future::ready(e)), c, o, Salida::default(), false).unwrap();
        hasta("escucha", || m.red().oye).await;
        m
    }

    fn aqui(p: u16) -> SocketAddrV4 {
        SocketAddrV4::new([127, 0, 0, 1].into(), p)
    }

    fn enlace(v: &[u8], fuentes: Vec<SocketAddrV4>) -> Enlace {
        Enlace { hash: huellas(v).0, nombre: "La cosa.bin".into(), bytes: v.len() as u64, fuentes }
    }

    fn sembrar(m: &Motor, ruta: &Path) {
        let f = Ficha::entera(ruta);
        m.d().bajadas.insert(f.hash, Bajada::nueva(Archivo::nuevo(f)));
    }

    async fn hasta(que: &str, f: impl Fn() -> bool) {
        for _ in 0..300 {
            if f() {
                return;
            }
            sleep(Duration::from_millis(100)).await;
        }
        panic!("no llega: {que}");
    }

    /// Un servidor de mentira: da a cada uno su dirección como número, recuerda
    /// lo que ofrece, y a quien pregunta le dice quién lo tiene. Con `bajos`,
    /// a los que ofrecen algo les da un número bajo y hace de recadero.
    async fn servidor(bajos: bool) -> SocketAddrV4 {
        type Gente = Arc<Mutex<Vec<(Hash, u32, u16)>>>;
        type Recados = Arc<Mutex<Vec<(u32, u32, u16)>>>;
        async fn uno(s: TcpStream, gente: Gente, recados: Recados, n: u32, bajos: bool) -> Result<()> {
            let mut t = Tubo::nuevo(Box::new(s));
            let (_, 0x01, d) = t.siguiente().await? else { bail!("?") };
            let puerto = u16::from_le_bytes([d[20], d[21]]);
            // El primero en entrar es el que siembra.
            let id = if bajos && n == 0 { 7 } else { u32::from_le_bytes([127, 0, 0, 1]) };
            let mut b = id.to_le_bytes().to_vec();
            b.extend(0u32.to_le_bytes());
            t.manda(&paquete(0x40, &b)).await?;
            loop {
                if let Ok(p) = timeout(Duration::from_millis(100), t.siguiente()).await {
                    match p? {
                        (_, 0x15, d) if d.len() > 20 => gente.lock().unwrap().push((d[4..20].try_into()?, id, puerto)),
                        (_, 0x19, d) => {
                            let h: Hash = d[..16].try_into()?;
                            let v: Vec<_> = gente.lock().unwrap().iter().filter(|x| x.0 == h && x.2 != puerto).copied().collect();
                            let mut b = h.to_vec();
                            b.push(v.len() as u8);
                            for (_, id, p) in v {
                                b.extend(id.to_le_bytes());
                                b.extend(p.to_le_bytes());
                            }
                            t.manda(&paquete(0x42, &b)).await?;
                        }
                        (_, 0x1C, d) => recados.lock().unwrap().push((u32::from_le_bytes(d[..4].try_into()?), id, puerto)),
                        _ => {}
                    }
                }
                let r = {
                    let mut r = recados.lock().unwrap();
                    r.iter().position(|x| x.0 == id).map(|i| r.remove(i))
                };
                if let Some((_, ip, p)) = r {
                    let mut b = ip.to_le_bytes().to_vec();
                    b.extend(p.to_le_bytes());
                    t.manda(&paquete(0x35, &b)).await?;
                }
            }
        }
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let p = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (gente, recados) = (Gente::default(), Recados::default());
            let mut n = 0;
            loop {
                let (s, _) = l.accept().await.unwrap();
                tokio::spawn(uno(s, gente.clone(), recados.clone(), n, bajos));
                n += 1;
            }
        });
        aqui(p)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn se_encuentra_se_baja_y_se_vuelve_a_compartir() {
        let d = carpeta("todo");
        let v = datos(PARTE as usize * 2 + 300_000);
        std::fs::create_dir_all(d.join("a")).unwrap();
        std::fs::write(d.join("a/La cosa.bin"), &v).unwrap();
        let s = servidor(false).await;
        let a = motor(vec![s], None, 0).await;
        sembrar(&a, &d.join("a/La cosa.bin"));
        hasta("el que siembra entra", || a.red().servidor.is_some()).await;
        assert!(a.red().id_alto);
        sleep(Duration::from_millis(1500)).await;

        let b = motor(vec![s], None, 0).await;
        assert!(b.anadir(&enlace(&v, vec![]), &d.join("b")));
        hasta("b lo tiene", || b.vistas()[0].acabada).await;
        assert_eq!(std::fs::read(d.join("b/La cosa.bin")).unwrap(), v);
        assert_eq!((b.vistas()[0].enteras, b.vistas()[0].estado.clone()), (1, Estado::Compartiendo));
        assert_eq!(a.vistas()[0].subido, v.len() as u64);

        // El primero se va: el tercero lo saca del segundo.
        a.cerrar();
        let c = motor(vec![], None, 0).await;
        c.anadir(&enlace(&v, vec![aqui(a.puerto), aqui(b.puerto)]), &d.join("c"));
        hasta("c lo tiene", || c.vistas()[0].acabada).await;
        assert_eq!(std::fs::read(d.join("c/La cosa.bin")).unwrap(), v);
        assert_eq!(b.vistas()[0].subido, v.len() as u64);
        b.cerrar();
        c.cerrar();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_quien_no_se_puede_llamar_se_le_avisa_por_el_servidor() {
        let d = carpeta("bajo");
        let v = datos(400_000);
        std::fs::write(d.join("x.bin"), &v).unwrap();
        let s = servidor(true).await;
        let a = motor(vec![s], None, 0).await;
        sembrar(&a, &d.join("x.bin"));
        hasta("el que siembra entra", || a.red().servidor.is_some()).await;
        assert!(!a.red().id_alto);
        sleep(Duration::from_millis(1500)).await;
        let b = motor(vec![s], None, 0).await;
        b.anadir(&enlace(&v, vec![]), &d.join("b"));
        hasta("b lo tiene", || b.vistas()[0].acabada).await;
        a.cerrar();
        b.cerrar();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn se_para_se_recuerda_y_se_guarda_cola() {
        let d = carpeta("para");
        let v = datos(3_000_000);
        std::fs::write(d.join("x.bin"), &v).unwrap();
        // 600 KB/s: tarda unos cinco segundos.
        let a = motor(vec![], None, 600).await;
        sembrar(&a, &d.join("x.bin"));
        let memoria = d.join("memoria");
        let b = motor(vec![], Some(memoria.clone()), 0).await;
        let e = enlace(&v, vec![aqui(a.puerto)]);
        assert!(b.anadir(&e, &d.join("b")));
        assert!(!b.anadir(&e, &d.join("b")));
        hasta("baja", || b.vistas()[0].bajado > 400_000).await;
        assert_eq!(b.vistas()[0].estado, Estado::Bajando);
        let g = b.gente(&e.hash);
        assert_eq!((g.len(), g[0].tiene, g[0].programa.as_str()), (1, 1.0, "eMule 0.50a · Todo Downloader"));
        b.pausar(&e.hash, true);
        sleep(Duration::from_millis(1500)).await;
        let parado = b.vistas()[0].bajado;
        sleep(Duration::from_millis(700)).await;
        assert_eq!((b.vistas()[0].bajado, b.vistas()[0].estado.clone()), (parado, Estado::Pausada));
        assert!(b.gente(&e.hash).iter().all(|p| !p.via.contains("manda")));
        let yo = b.quien;
        b.cerrar();

        // Otro arranque: sigue siendo quien era y con lo que tenía.
        let b = motor(vec![], Some(memoria.clone()), 0).await;
        assert_eq!(b.quien, yo);
        assert_eq!((b.vistas()[0].bajado, b.vistas()[0].estado.clone()), (parado, Estado::Pausada));
        b.pausar(&e.hash, false);
        b.anadir(&e, &d.join("b"));
        hasta("acaba", || b.vistas()[0].acabada).await;
        assert_eq!(std::fs::read(d.join("b/La cosa.bin")).unwrap(), v);
        b.quitar(&e.hash, false);
        assert!(d.join("b/La cosa.bin").exists() && b.vistas().is_empty());
        b.cerrar();
        // Sin nada a medias, otra identidad.
        let b = motor(vec![], Some(memoria), 0).await;
        assert_ne!(b.quien, yo);
        b.cerrar();
        a.cerrar();
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Los de tamaño exacto llevan una parte de más, vacía, y la red la cuenta.
    #[tokio::test(flavor = "multi_thread")]
    async fn los_de_tamano_exacto_acaban() {
        let d = carpeta("exacto");
        for n in [PARTE as usize - 1, PARTE as usize, PARTE as usize * 2] {
            let v = datos(n);
            let (x, b) = (d.join("x.bin"), d.join(n.to_string()));
            std::fs::write(&x, &v).unwrap();
            let a = motor(vec![], None, 0).await;
            sembrar(&a, &x);
            let m = motor(vec![], None, 0).await;
            m.anadir(&enlace(&v, vec![aqui(a.puerto)]), &b);
            hasta("acaba", || m.vistas()[0].acabada).await;
            assert!(std::fs::read(b.join("La cosa.bin")).unwrap() == v, "{n}");
            a.cerrar();
            m.cerrar();
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Se ha borrado el `.part` por fuera: error, y con ▶ empieza de nuevo. Se
    /// quedaba buscando para siempre, porque todas las partes eran ya buenas.
    #[tokio::test(flavor = "multi_thread")]
    async fn tras_un_error_al_acabar_se_puede_seguir() {
        let d = carpeta("error");
        let v = datos(1_500_000);
        std::fs::write(d.join("x.bin"), &v).unwrap();
        let a = motor(vec![], None, 700).await;
        sembrar(&a, &d.join("x.bin"));
        let b = motor(vec![], None, 0).await;
        let e = enlace(&v, vec![aqui(a.puerto)]);
        b.anadir(&e, &d.join("b"));
        hasta("baja", || b.vistas()[0].bajado > 0).await;
        std::fs::remove_file(d.join("b/La cosa.bin.part")).unwrap();
        hasta("falla", || matches!(b.vistas()[0].estado, Estado::Error(_))).await;
        b.pausar(&e.hash, false);
        // De otro: al de antes no se le pide enseguida, que contaría como insistir.
        let c = motor(vec![], None, 0).await;
        sembrar(&c, &d.join("x.bin"));
        b.anadir(&enlace(&v, vec![aqui(c.puerto)]), &d.join("b"));
        hasta("acaba", || b.vistas()[0].acabada).await;
        c.cerrar();
        assert!(std::fs::read(d.join("b/La cosa.bin")).unwrap() == v);
        a.cerrar();
        b.cerrar();
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Cerrado de golpe justo al acabar, antes o después de quitarle el `.part`.
    #[tokio::test(flavor = "multi_thread")]
    async fn cortado_justo_al_acabar_no_se_vuelve_a_bajar() {
        let d = carpeta("justo");
        for con_part in [true, false] {
            let memoria = d.join(format!("memoria {con_part}"));
            std::fs::create_dir_all(&memoria).unwrap();
            let x = d.join(format!("{con_part}.bin"));
            std::fs::write(&x, datos(500_000)).unwrap();
            let f = Ficha::sin_acabar(&x);
            if con_part {
                std::fs::rename(&x, d.join("true.bin.part")).unwrap();
            }
            Archivo::nuevo(f.clone()).guardar(&ficha_en(&memoria, &f.hash)).unwrap();
            let m = motor(vec![], Some(memoria), 0).await;
            hasta("está", || m.vistas()[0].acabada).await;
            assert!(x.exists() && std::fs::read_dir(&d).unwrap().flatten().all(|e| e.path().extension().is_none_or(|e| e != "part")));
            m.cerrar();
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Al abrir con el disco externo sin enchufar se daba por perdido lo bajado, y
    /// al enchufarlo se empezaba de nuevo encima.
    #[tokio::test(flavor = "multi_thread")]
    async fn sin_su_disco_no_se_olvida_lo_bajado() {
        let d = carpeta("disco");
        let (memoria, disco) = (d.join("memoria"), d.join("disco"));
        let v = datos(3_000_000);
        std::fs::write(d.join("x.bin"), &v).unwrap();
        let a = motor(vec![], None, 600).await;
        sembrar(&a, &d.join("x.bin"));
        let b = motor(vec![], Some(memoria.clone()), 0).await;
        let e = enlace(&v, vec![aqui(a.puerto)]);
        b.anadir(&e, &disco);
        hasta("baja", || b.vistas()[0].bajado > 400_000).await;
        b.pausar(&e.hash, true);
        sleep(Duration::from_millis(1500)).await;
        let bajado = b.vistas()[0].bajado;
        // En pausa se suelta: abierto, Windows no dejaría.
        hasta("se puede quitar el disco", || std::fs::rename(&disco, d.join("quitado")).is_ok()).await;
        b.cerrar();
        a.cerrar();
        let b = motor(vec![], Some(memoria.clone()), 0).await;
        b.pausar(&e.hash, false);
        hasta("lo dice", || matches!(b.vistas()[0].estado, Estado::Error(_))).await;
        b.cerrar();
        std::fs::rename(d.join("quitado"), &disco).unwrap();
        let b = motor(vec![], Some(memoria), 0).await;
        assert_eq!(b.vistas()[0].bajado, bajado);
        b.cerrar();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn de_la_misma_persona_se_sacan_varios() {
        let d = carpeta("varios");
        let a = motor(vec![], None, 0).await;
        let b = motor(vec![], None, 0).await;
        // Uno que no tiene, y tres que sí.
        for i in 0..4 {
            let mut v = datos(500_000);
            v[0] = i;
            if i > 0 {
                std::fs::write(d.join(format!("{i}.bin")), &v).unwrap();
                sembrar(&a, &d.join(format!("{i}.bin")));
            }
            b.anadir(&enlace(&v, vec![aqui(a.puerto)]), &d.join("b"));
        }
        let t = Instant::now();
        hasta("los tres", || b.vistas().iter().filter(|v| v.acabada).count() == 3).await;
        assert!(t.elapsed() < Duration::from_secs(12));
        // Se llaman igual y van a la misma carpeta: cada uno en su archivo.
        let rutas: HashSet<_> = b.d().bajadas.values().map(|b| b.a.ficha.ruta.clone()).collect();
        assert_eq!(rutas.len(), 4);
        // Y otro que se añade cuando ya no quedaba nada que pedirle.
        sleep(Duration::from_millis(1500)).await;
        let mut v = datos(500_000);
        v[0] = 9;
        std::fs::write(d.join("9.bin"), &v).unwrap();
        sembrar(&a, &d.join("9.bin"));
        b.anadir(&enlace(&v, vec![aqui(a.puerto)]), &d.join("b"));
        hasta("el añadido después", || b.vistas().iter().filter(|v| v.acabada).count() == 4).await;
        a.cerrar();
        b.cerrar();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn al_servidor_se_le_pregunta_sin_pasarse_y_ninguno_se_queda_sin_turno() {
        let m = motor(vec![], None, 0).await;
        let d = carpeta("credito");
        for i in 0..12u8 {
            m.anadir(&Enlace { hash: [i; 16], nombre: format!("{i}"), bytes: 1000, fuentes: vec![] }, &d);
        }
        let (s, cada) = (aqui(4661), Duration::from_secs(900));
        let mut vistos: HashSet<Hash> = m.por_preguntar(s, cada, false).into_iter().map(|x| x.0).collect();
        assert_eq!((vistos.len(), m.por_preguntar(s, cada, false).len()), (5, 0));
        // Otro servidor lleva su cuenta.
        assert_eq!(m.por_preguntar(aqui(4662), cada, true).len(), 5);
        for _ in 0..7 {
            m.d().credito.get_mut(&s).unwrap().0 += 1.0;
            assert!(m.por_preguntar(s, cada, true).is_empty());
            let v = m.por_preguntar(s, cada, false);
            assert_eq!(v.len(), 1);
            vistos.insert(v[0].0);
        }
        assert_eq!(vistos.len(), 12);
        m.cerrar();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn a_quien_no_devuelve_la_llamada_se_le_olvida_y_se_vuelve_a_probar() {
        let m = motor(vec![], None, 0).await;
        let d = carpeta("llamadas");
        let h = [3; 16];
        m.anadir(&Enlace { hash: h, nombre: "x".into(), bytes: 1000, fuentes: vec![] }, &d);
        m.d().id = u32::from_le_bytes([80, 1, 2, 3]);
        let responde = |desde: u32| {
            let mut b = h.to_vec();
            b.push(200);
            (desde..desde + 200).for_each(|i| b.extend([&i.to_le_bytes()[..], &[0x36, 0x12]].concat()));
            m.llegan_fuentes(&b, true);
        };
        [1, 201, 401, 601].into_iter().for_each(responde);
        assert_eq!(m.d().llamados.len(), FUENTES);
        assert_eq!(m.d().llamar.len(), FUENTES);
        // Han salido todas y no ha venido nadie.
        m.d().llamar.clear();
        responde(1);
        assert!(m.d().llamar.is_empty());
        m.d().olvidar_llamadas(Instant::now() + LLAMADA);
        responde(1);
        assert_eq!(m.d().llamar.len(), 200);
        m.cerrar();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn se_ofrece_todo_aunque_sea_mucho() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let s = aqui(l.local_addr().unwrap().port());
        let dichos = Arc::new(Mutex::new(HashSet::new()));
        let oye = dichos.clone();
        tokio::spawn(async move {
            let (s, _) = l.accept().await.unwrap();
            let mut t = Tubo::nuevo(Box::new(s));
            t.manda(&paquete(0x40, &[127, 0, 0, 1, 0, 0, 0, 0])).await.unwrap();
            while let Ok((_, orden, d)) = t.siguiente().await {
                if orden != 0x15 {
                    continue;
                }
                let mut l = Lector(&d);
                for _ in 0..l.numero(4).unwrap() {
                    let h: Hash = l.trozo(16).unwrap().try_into().unwrap();
                    l.trozo(6).unwrap();
                    for _ in 0..l.numero(4).unwrap() {
                        l.etiqueta().unwrap();
                    }
                    assert!(oye.lock().unwrap().insert(h), "repetido");
                }
            }
        });
        let d = carpeta("muchos");
        let m = motor(vec![s], None, 0).await;
        for i in 0..230u32 {
            let r = d.join(format!("{i}"));
            std::fs::write(&r, i.to_le_bytes()).unwrap();
            sembrar(&m, &r);
        }
        hasta("los 230", || dichos.lock().unwrap().len() == 230).await;
        m.cerrar();
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Una sesión larga en poco rato. Se mira a mano:
    /// `cargo test --release aguante_ed2k -- --ignored --nocapture`
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "de aguante"]
    async fn aguante_ed2k() {
        let d = carpeta("aguante");
        let a = motor(vec![], None, 0).await;
        let b = motor(vec![], None, 0).await;
        let vueltas = std::env::var("TD_VUELTAS").ok().and_then(|v| v.parse().ok()).unwrap_or(120u32);
        for i in 0..vueltas {
            let mut v = datos(3_000_000);
            v[..4].copy_from_slice(&i.to_le_bytes());
            let r = d.join("s.bin");
            std::fs::write(&r, &v).unwrap();
            sembrar(&a, &r);
            let e = enlace(&v, vec![aqui(a.puerto)]);
            // Mientras, gente que molesta: basura, paquetes enormes a medias,
            // saludos que no siguen y cortes.
            for k in 0..8u32 {
                let p = a.puerto;
                tokio::spawn(async move {
                    let Ok(mut s) = TcpStream::connect(aqui(p)).await else { return };
                    let b = match k % 4 {
                        0 => datos(5000),
                        1 => [&[0xE3, 0xFF, 0xFF, 0x1F, 0, 1][..], &datos(100_000)].concat(),
                        2 => paquete(0x01, &[16]),
                        _ => vec![],
                    };
                    let _ = s.write_all(&b).await;
                    sleep(Duration::from_millis(300)).await;
                });
            }
            assert!(b.anadir(&e, &d.join("b")), "{i}");
            hasta("bajado", || b.vistas().iter().any(|v| v.acabada)).await;
            assert_eq!(std::fs::read(d.join("b/La cosa.bin")).unwrap(), v, "{i}");
            b.quitar(&e.hash, true);
            a.quitar(&e.hash, false);
            let _ = std::fs::remove_dir_all(d.join("b"));
            if i % (vueltas / 12).max(1) == 0 || i + 1 == vueltas {
                let (x, y) = (a.d(), b.d());
                println!("vuelta {i}: {} · hablando {}/{} · turnos {} · pedidas {} · bajadas {}/{}", crate::torrents::gasto(), x.hablando.len(), y.hablando.len(), x.turno.len(), y.pedidas.len(), x.bajadas.len(), y.bajadas.len());
            }
        }
        a.cerrar();
        b.cerrar();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_un_amule_no_se_le_piden_mas_turnos_de_los_que_aguanta() {
        let t = Instant::now();
        let s = |n| t + Duration::from_secs(n);
        let pide = |p: Option<Pedida>, n, por_persona| Some(Pedida { en_cola: false, ..Pedida::tras(p.as_ref(), s(n), por_persona) });
        // Cuatro seguidas; la quinta sería el bloqueo.
        let mut p = None;
        for i in 0..4 {
            assert!(p.is_none_or(|p: Pedida| p.admite(s(i))), "{i}");
            p = pide(p, i, true);
        }
        assert!(!p.unwrap().admite(s(4)) && !p.unwrap().admite(s(600)) && p.unwrap().admite(s(603)));
        // Tras esperar, una; y otra vez a esperar, que los puntos no se van de golpe.
        p = pide(p, 603, true);
        assert!(p.unwrap().puntos == 8 && !p.unwrap().admite(s(604)));
        // eMule cuenta por archivo: varios suyos, sin espera.
        p = None;
        (0..30).for_each(|i| p = pide(p, i, false));
        assert!(p.unwrap().admite(s(30)));
        // En su cola se espera, tenga los puntos que tenga.
        let en_cola = Pedida::tras(None, t, false);
        assert!(!en_cola.admite(s(600)) && en_cola.admite(s(720)));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn con_los_huecos_llenos_se_espera_turno() {
        let d = carpeta("cola");
        let v = datos(1_500_000);
        std::fs::write(d.join("x.bin"), &v).unwrap();
        let a = motor(vec![], None, 1500).await;
        sembrar(&a, &d.join("x.bin"));
        let mut todos = Vec::new();
        for i in 0..HUECOS + 2 {
            let m = motor(vec![], None, 0).await;
            m.anadir(&enlace(&v, vec![aqui(a.puerto)]), &d.join(i.to_string()));
            todos.push(m);
        }
        let h = huellas(&v).0;
        let en_cola = || todos.iter().filter(|m| matches!(m.vistas()[0].estado, Estado::Esperando(1, Some(_)))).count();
        hasta("dos en cola", || en_cola() == 2).await;
        assert_eq!(a.gente(&h).len(), HUECOS + 2);
        hasta("todos acaban", || todos.iter().all(|m| m.vistas()[0].acabada)).await;
        assert!(a.d().turno.is_empty());
        assert_eq!(a.huecos.available_permits(), HUECOS);
        todos.iter().for_each(|m| m.cerrar());
        a.cerrar();
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Contra un aMule o un eMule de verdad que esté en marcha en este equipo.
    /// `TD_BAJAR` es un enlace ed2k con su fuente; `TD_DAR`, un archivo que se
    /// le ofrece; `TD_PUERTO`, por dónde. Dura lo que diga `TD_SEGUNDOS`.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn con_un_programa_de_verdad() {
        let v = |n: &str| std::env::var(n).ok();
        let d = carpeta("verdad");
        let servidores = v("TD_SERVIDOR").iter().map(|s| s.parse().unwrap()).collect();
        let o = Opciones { puerto: v("TD_PUERTO").map_or(0, |p| p.parse().unwrap()), sube_kbps: v("TD_SUBE").map_or(0, |p| p.parse().unwrap()), ..Default::default() };
        let m = abierto(servidores, Some(d.join("memoria")), &o).await;
        if let Some(r) = v("TD_DAR") {
            sembrar(&m, Path::new(&r));
            let f = Ficha::entera(Path::new(&r));
            println!("ed2k://|file|nuestro.bin|{}|{}|/|sources,127.0.0.1:{}|/", f.bytes, super::super::archivo::en_hex(&f.hash), m.puerto);
        }
        let e = v("TD_BAJAR").map(|l| Enlace::leer(&l).unwrap());
        if let Some(e) = &e {
            m.anadir(e, &d);
        }
        for _ in 0..v("TD_SEGUNDOS").map_or(30, |s| s.parse().unwrap()) {
            sleep(Duration::from_secs(1)).await;
            for x in m.vistas() {
                let g: Vec<_> = m.gente(&x.hash).iter().map(|p| format!("{} {} {:.0}% {} b{} s{}", p.direccion, p.programa, p.tiene * 100.0, p.via, p.bajado, p.subido)).collect();
                println!("{} {:?} {}/{} subido {} {g:?}", x.nombre, x.estado, x.bajado, x.bytes, x.subido);
            }
        }
        if let Some(e) = e {
            let x = m.vistas().into_iter().find(|x| x.hash == e.hash).unwrap();
            assert!(x.acabada);
            assert_eq!(huellas(&std::fs::read(x.ruta).unwrap()).0, e.hash);
        }
        m.cerrar();
    }

    #[test]
    fn se_leen_los_enlaces() {
        let e = Enlace::leer("ed2k://|file|Un%20libro%20%28bueno%29.pdf|12345|31D6CFE0D16AE931B73C59D7E0C089C0|h=ABC|/|sources,1.2.3.4:4662,malo|/").unwrap();
        assert_eq!((e.nombre.as_str(), e.bytes, e.hash[0]), ("Un libro (bueno).pdf", 12345, 0x31));
        assert_eq!(e.fuentes, [SocketAddrV4::new([1, 2, 3, 4].into(), 4662)]);
        for mal in [
            "ed2k://|server|1.2.3.4|4662|/",
            "ed2k://|file|x|0|31D6CFE0D16AE931B73C59D7E0C089C0|/",
            "ed2k://|file|x|12|31D6|/",
            "ed2k://|file|x|12|31D6CFE0D16AE931B73C59D7E0C089Cñ|/",
            "https://a.com",
            "",
        ] {
            assert_eq!(Enlace::leer(mal), None, "{mal}");
        }
        assert_eq!(programa(Some(0xC800)), "eMule 0.50a");
        assert_eq!(programa(Some(3 << 24 | 2 << 17 | 3 << 10 | 3 << 7)), "aMule 2.3.3");
    }
}
