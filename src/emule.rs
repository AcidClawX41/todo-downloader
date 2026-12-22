//! Búsqueda en la red eD2k, la de eMule.
//!
//! Aquí está lo de BUSCAR: entra en unos cuantos servidores como un cliente más,
//! pregunta y junta lo que dicen. De bajar se encarga `motor`, y del disco,
//! `archivo`.
//!
//! El protocolo no está documentado; las estructuras de aquí se han contrastado
//! con el código de aMule. Todo número va en little-endian.

pub mod archivo;
pub mod kad;
pub mod motor;

use std::collections::HashMap;
use std::io::Read;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// De dónde sale la lista de servidores si el usuario no pone otra.
pub const LISTA: &str = "https://upd.emule-security.org/server.met";

/// Por si la lista no se puede bajar: los más concurridos en diciembre de 2026.
const DE_RESERVA: &[(&str, u16)] = &[
    ("176.123.5.89", 4725),
    ("176.125.242.230", 5555),
    ("85.17.116.222", 6082),
    ("91.208.162.87", 4232),
    ("176.116.0.51", 6555),
    ("85.121.5.137", 4232),
    ("91.208.162.182", 4232),
    ("77.42.68.79", 4232),
];

/// A cuántos se pregunta a la vez. Cada uno solo conoce lo de sus usuarios, y
/// con los más concurridos ya se cubre casi toda la red.
const CUANTOS: usize = 8;
const PACIENCIA: Duration = Duration::from_secs(25);
const PAGINAS: usize = 3;

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Tipo {
    #[default]
    Todo,
    Video,
    Sonido,
    Imagen,
    Documento,
    /// Programas, comprimidos e imágenes de disco: la red los junta.
    Programa,
}

impl Tipo {
    fn en_la_red(self) -> Option<&'static str> {
        Some(match self {
            Tipo::Todo => return None,
            Tipo::Video => "Video",
            Tipo::Sonido => "Audio",
            Tipo::Imagen => "Image",
            Tipo::Documento => "Doc",
            Tipo::Programa => "Pro",
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hallazgo {
    pub hash: [u8; 16],
    pub nombre: String,
    pub bytes: u64,
    pub fuentes: u32,
    /// Cuántas de ellas lo tienen entero: las semillas.
    pub completas: u32,
    /// De cuántas no dice el servidor si lo tienen entero.
    pub sin_saber: u32,
}

impl Hallazgo {
    /// Semillas y clientes. Nada si el servidor no los distingue: no se inventa.
    pub fn reparto(&self) -> Option<(u32, u32)> {
        let resto = self.fuentes.saturating_sub(self.sin_saber);
        (resto > 0 || self.fuentes == 0).then(|| (self.completas, resto.saturating_sub(self.completas)))
    }

    pub fn enlace(&self) -> String {
        enlace_de(&self.nombre, self.bytes, &self.hash)
    }

    /// Lo que se ejecuta con dos clics: en esta red es la forma habitual de
    /// colar un virus con el nombre de otra cosa.
    pub fn ejecutable(&self) -> bool {
        const EXT: &[&str] = &[
            "exe", "msi", "scr", "bat", "cmd", "com", "pif", "vbs", "vbe", "js", "jse", "wsf", "hta", "ps1", "lnk",
            "jar", "reg", "cpl", "apk",
        ];
        self.nombre.rsplit_once('.').is_some_and(|(_, e)| EXT.contains(&e.trim().to_ascii_lowercase().as_str()))
    }
}

fn codificar(s: &str) -> String {
    let mut r = String::with_capacity(s.len());
    for b in s.bytes() {
        // Los bytes de fuera del ASCII son letras de otros idiomas en UTF-8.
        if b.is_ascii_alphanumeric() || b"-_.()[]!,'&+".contains(&b) {
            r.push(b as char);
        } else {
            r += &format!("%{b:02X}");
        }
    }
    r
}

/// Fuera lo que no se ve: con los caracteres que cambian el sentido de la
/// escritura, un `fotoexe.jpg` puede ser en realidad `fotogpj.exe`.
fn limpiar(s: &str) -> String {
    let invisible = |c: char| {
        c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
    };
    s.chars().filter(|c| !invisible(*c)).collect::<String>().trim().to_string()
}

/// Cómo salir a la red.
#[derive(Clone, Default)]
pub struct Salida {
    /// `socks5h://…` ya comprobado.
    pub proxy: Option<String>,
    /// Solo por este adaptador. Vacío, por el que sea.
    pub adaptador: String,
}

impl Salida {
    /// Que la conexión solo pueda ir por el adaptador pedido. Con un puerto,
    /// además se queda en él.
    fn atar(&self, s: &tokio::net::TcpSocket, puerto: Option<u16>) -> Result<()> {
        #[allow(unused_mut)]
        let mut ip = Ipv4Addr::UNSPECIFIED;
        if !self.adaptador.is_empty() {
            #[cfg(target_os = "linux")]
            s.bind_device(Some(self.adaptador.as_bytes()))?;
            // En los demás se sale con su dirección, y el sistema no la usa
            // por otro sitio. Si ya no está, falla, que es lo que se quiere.
            #[cfg(not(target_os = "linux"))]
            {
                ip = crate::torrents::ipv4_de(&self.adaptador).context("VPN")?;
            }
        }
        if puerto.is_some() || !ip.is_unspecified() {
            #[cfg(unix)]
            s.set_reuseaddr(true)?;
            s.bind(SocketAddrV4::new(ip, puerto.unwrap_or(0)).into())?;
        }
        Ok(())
    }
}

impl Salida {
    /// Un puerto UDP nuevo, por el adaptador pedido.
    async fn udp(&self) -> Result<tokio::net::UdpSocket> {
        #[allow(unused_mut)]
        let mut ip = Ipv4Addr::UNSPECIFIED;
        #[cfg(not(target_os = "linux"))]
        if !self.adaptador.is_empty() {
            ip = crate::torrents::ipv4_de(&self.adaptador).context("VPN")?;
        }
        let s = tokio::net::UdpSocket::bind(SocketAddrV4::new(ip, 0)).await?;
        #[cfg(target_os = "linux")]
        if !self.adaptador.is_empty() {
            s.bind_device(Some(self.adaptador.as_bytes()))?;
        }
        Ok(s)
    }
}

/// Para pasárselo a otros.
pub fn enlace_de(nombre: &str, bytes: u64, hash: &[u8; 16]) -> String {
    format!("ed2k://|file|{}|{bytes}|{}|/", codificar(nombre), archivo::en_hex(hash))
}

/// Un archivo de la red: el de un enlace, o el de una búsqueda.
#[derive(Clone, Debug, PartialEq)]
pub struct Enlace {
    pub hash: [u8; 16],
    pub nombre: String,
    pub bytes: u64,
    pub fuentes: Vec<SocketAddrV4>,
}

impl Enlace {
    /// `ed2k://|file|nombre|bytes|huella|…|/|sources,ip:puerto,…|/`
    pub fn leer(s: &str) -> Option<Self> {
        let s = crate::red::descodificar(s.trim());
        let mut p = s.get(..8).filter(|i| i.eq_ignore_ascii_case("ed2k://|")).and(s.get(8..))?.split('|');
        if !p.next()?.eq_ignore_ascii_case("file") {
            return None;
        }
        let nombre = limpiar(p.next()?);
        let bytes: u64 = p.next()?.parse().ok()?;
        let h = p.next()?;
        if h.len() != 32 || !h.is_ascii() || nombre.is_empty() || !(1..=motor::MAXIMO).contains(&bytes) {
            return None;
        }
        let mut hash = [0; 16];
        for (i, b) in hash.iter_mut().enumerate() {
            *b = u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).ok()?;
        }
        let fuentes = p
            .filter_map(|x| x.strip_prefix("sources,"))
            .flat_map(|x| x.split(','))
            .filter_map(|x| x.parse().ok())
            .collect();
        Some(Self { hash, nombre, bytes, fuentes })
    }
}

impl From<&Hallazgo> for Enlace {
    fn from(h: &Hallazgo) -> Self {
        Self { hash: h.hash, nombre: h.nombre.clone(), bytes: h.bytes, fuentes: Vec::new() }
    }
}

// ---------------------------------------------------------------- lectura

/// Lo que llega de la red, sin fiarse de ningún tamaño que diga.
struct Lector<'a>(&'a [u8]);

impl<'a> Lector<'a> {
    fn trozo(&mut self, n: usize) -> Result<&'a [u8]> {
        if n > self.0.len() {
            bail!("respuesta cortada");
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn numero(&mut self, n: usize) -> Result<u64> {
        Ok(self.trozo(n)?.iter().rev().fold(0, |t, b| t << 8 | u64::from(*b)))
    }
    fn texto(&mut self, n: usize) -> Result<String> {
        Ok(String::from_utf8_lossy(self.trozo(n)?).into_owned())
    }

    /// Una etiqueta. El nombre es un número o, en las antiguas, un texto.
    fn etiqueta(&mut self) -> Result<(Nombre, Valor)> {
        let mut tipo = self.numero(1)? as u8;
        let nombre = if tipo & 0x80 != 0 {
            tipo &= 0x7F;
            Nombre::Num(self.numero(1)? as u8)
        } else {
            match self.numero(2)? as usize {
                1 => Nombre::Num(self.numero(1)? as u8),
                n => Nombre::Txt(self.texto(n)?),
            }
        };
        let otro = |r: Result<&[u8]>| r.map(|_| Valor::Otro);
        let valor = match tipo {
            0x01 => otro(self.trozo(16))?,
            0x02 => {
                let n = self.numero(2)? as usize;
                Valor::Texto(self.texto(n)?)
            }
            0x03 => Valor::Num(self.numero(4)?),
            0x04 => otro(self.trozo(4))?,
            0x05 => otro(self.trozo(1))?,
            0x06 => {
                let n = self.numero(2)? as usize;
                otro(self.trozo(n / 8 + 1))?
            }
            0x07 => {
                let n = self.numero(4)? as usize;
                otro(self.trozo(n))?
            }
            0x08 => Valor::Num(self.numero(2)?),
            0x09 => Valor::Num(self.numero(1)?),
            0x0B => Valor::Num(self.numero(8)?),
            // Bytes sueltos. Con ocho, en Kad, es el tamaño de un archivo.
            0x0A => match self.numero(1)? as usize {
                8 => Valor::Num(self.numero(8)?),
                n => otro(self.trozo(n))?,
            },
            0x11..=0x20 => Valor::Texto(self.texto(usize::from(tipo) - 0x10)?),
            // Sin saber cuánto ocupa no se puede seguir leyendo.
            _ => bail!("etiqueta desconocida {tipo:#x}"),
        };
        Ok((nombre, valor))
    }
}

#[derive(PartialEq, Debug)]
enum Nombre {
    Num(u8),
    Txt(String),
}

#[derive(PartialEq, Debug)]
enum Valor {
    Texto(String),
    Num(u64),
    Otro,
}

/// Los resultados de un paquete, y si el servidor tiene más.
fn leer_resultados(d: &[u8]) -> (Vec<Hallazgo>, bool) {
    let mut l = Lector(d);
    let mut v = Vec::new();
    let n = l.numero(4).unwrap_or(0);
    for _ in 0..n {
        match un_resultado(&mut l) {
            Ok(h) if h.bytes > 0 && !h.nombre.is_empty() => v.push(h),
            Ok(_) => {}
            // Lo leído hasta aquí vale; del resto ya no se sabe dónde empieza.
            Err(_) => return (v, false),
        }
    }
    (v, l.numero(1).is_ok_and(|m| m == 1))
}

fn un_resultado(l: &mut Lector) -> Result<Hallazgo> {
    let hash = l.trozo(16)?.try_into()?;
    l.trozo(6)?; // quién lo tiene: su número y su puerto
    let mut h = Hallazgo { hash, nombre: String::new(), bytes: 0, fuentes: 0, completas: 0, sin_saber: 0 };
    let mut enteras = None;
    let mut alto = 0;
    for _ in 0..l.numero(4)? {
        match l.etiqueta()? {
            (Nombre::Num(0x01), Valor::Texto(t)) => h.nombre = limpiar(&t),
            (Nombre::Num(0x02), Valor::Num(n)) => h.bytes = n,
            (Nombre::Num(0x3A), Valor::Num(n)) => alto = n,
            (Nombre::Num(0x15), Valor::Num(n)) => h.fuentes = n as u32,
            (Nombre::Num(0x30), Valor::Num(n)) => enteras = Some(n as u32),
            _ => {}
        }
    }
    h.bytes |= alto << 32;
    match enteras {
        Some(n) => h.completas = n.min(h.fuentes),
        None => h.sin_saber = h.fuentes,
    }
    Ok(h)
}

/// Lee un `server.met` y deja los más concurridos primero.
pub fn leer_lista(d: &[u8]) -> Result<Vec<SocketAddrV4>> {
    let mut l = Lector(d);
    if !matches!(l.numero(1)?, 0x0E | 0xE0) {
        bail!("no es una lista de servidores");
    }
    let mut v = Vec::new();
    for _ in 0..l.numero(4)? {
        let ip: [u8; 4] = l.trozo(4)?.try_into()?;
        let puerto = l.numero(2)? as u16;
        let mut usuarios = 0;
        for _ in 0..l.numero(4)? {
            if let (Nombre::Txt(t), Valor::Num(n)) = l.etiqueta()? {
                if t == "users" {
                    usuarios = n;
                }
            }
        }
        if publica(ip.into()) && puerto != 0 {
            v.push((usuarios, SocketAddrV4::new(ip.into(), puerto)));
        }
    }
    v.sort_by_key(|(u, _)| std::cmp::Reverse(*u));
    Ok(v.into_iter().map(|(_, a)| a).collect())
}

/// Una lista ajena no debe poder mandar la aplicación contra la red de casa.
fn publica(i: Ipv4Addr) -> bool {
    let o = i.octets();
    !(i.is_private() || i.is_loopback() || i.is_link_local() || i.is_multicast() || i.is_unspecified() || i.is_broadcast())
        && !(o[0] == 100 && (64..128).contains(&o[1]))
        && o[0] != 0
        && o[0] < 240
}

pub fn de_reserva() -> Vec<SocketAddrV4> {
    DE_RESERVA.iter().filter_map(|(i, p)| Some(SocketAddrV4::new(i.parse().ok()?, *p))).collect()
}

// --------------------------------------------------------------- escritura

fn etiqueta_num(b: &mut Vec<u8>, nombre: u8, v: u32) {
    b.extend([0x03, 1, 0, nombre]);
    b.extend(v.to_le_bytes());
}

fn con_largo(b: &mut Vec<u8>, t: &str) {
    b.extend((t.len() as u16).to_le_bytes());
    b.extend(t.as_bytes());
}

fn paquete(orden: u8, datos: &[u8]) -> Vec<u8> {
    let mut b = vec![0xE3];
    b.extend((datos.len() as u32 + 1).to_le_bytes());
    b.push(orden);
    b.extend(datos);
    b
}

/// La presentación. No lleva nada del usuario ni de su equipo.
fn entrada(quien: &[u8; 16], puerto: u16) -> Vec<u8> {
    let mut b = quien.to_vec();
    b.extend([0; 4]);
    b.extend(puerto.to_le_bytes());
    b.extend(4u32.to_le_bytes());
    b.extend([0x02, 1, 0, 0x01]);
    con_largo(&mut b, "emule");
    etiqueta_num(&mut b, 0x11, 0x3C);
    // Comprimir, etiquetas nuevas, UTF-8 y archivos de más de 4 GB.
    etiqueta_num(&mut b, 0x20, 0x0001 | 0x0008 | 0x0010 | 0x0100);
    etiqueta_num(&mut b, 0xFB, 0x0000_C800);
    paquete(0x01, &b)
}

/// Uno distinto en cada búsqueda: con el mismo se podrían ir juntando. Los dos
/// bytes fijos son los que llevan todos los clientes modernos.
fn identidad() -> [u8; 16] {
    use std::hash::{BuildHasher, Hasher};
    let azar = || std::collections::hash_map::RandomState::new().build_hasher().finish().to_le_bytes();
    let mut h = [0; 16];
    h[..8].copy_from_slice(&azar());
    h[8..].copy_from_slice(&azar());
    h[5] = 14;
    h[14] = 111;
    h
}

fn pregunta(palabras: &str, tipo: Tipo, min_bytes: u64) -> Vec<u8> {
    paquete(0x16, &condiciones(palabras, tipo, min_bytes))
}

/// Las palabras y lo demás que se pide, unido con «y» por delante. Vacío si no
/// se pide nada.
fn condiciones(palabras: &str, tipo: Tipo, min_bytes: u64) -> Vec<u8> {
    let mut partes = Vec::new();
    if !palabras.is_empty() {
        let mut b = vec![0x01];
        con_largo(&mut b, palabras);
        partes.push(b);
    }
    if let Some(t) = tipo.en_la_red() {
        let mut b = vec![0x02];
        con_largo(&mut b, t);
        b.extend([1, 0, 0x03]);
        partes.push(b);
    }
    if min_bytes > 0 {
        let mut b = vec![0x03];
        b.extend((min_bytes.min(u64::from(u32::MAX)) as u32).to_le_bytes());
        b.extend([0x01, 1, 0, 0x02]);
        partes.push(b);
    }
    let mut b = Vec::new();
    for (i, p) in partes.iter().enumerate() {
        if i + 1 < partes.len() {
            b.extend([0x00, 0x00]);
        }
        b.extend(p);
    }
    b
}

// ------------------------------------------------------------ conversación

/// Un paquete, ya descomprimido: la orden y lo que trae.
async fn recibir(s: &mut (impl AsyncRead + Unpin)) -> Result<(u8, Vec<u8>)> {
    const TOPE: u32 = 4 << 20;
    let clase = s.read_u8().await?;
    let n = s.read_u32_le().await?;
    if !matches!(clase, 0xE3 | 0xD4) || n == 0 || n > TOPE {
        bail!("no habla eD2k");
    }
    let orden = s.read_u8().await?;
    let mut d = vec![0; n as usize - 1];
    s.read_exact(&mut d).await?;
    if clase == 0xD4 {
        let mut suelto = Vec::new();
        flate2::read::ZlibDecoder::new(&d[..]).take(u64::from(TOPE) * 4).read_to_end(&mut suelto)?;
        d = suelto;
    }
    Ok((orden, d))
}

async fn preguntar(
    mut s: impl AsyncRead + AsyncWrite + Unpin,
    pregunta: &[u8],
    llega: &(dyn Fn(Vec<Hallazgo>) + Sync),
) -> Result<()> {
    s.write_all(&entrada(&identidad(), 4662)).await?;
    let mut paginas = 0;
    let mut dentro = false;
    loop {
        match recibir(&mut s).await? {
            (0x40, d) if !dentro => {
                if Lector(&d).numero(4)? == 0 {
                    bail!("no deja entrar");
                }
                dentro = true;
                s.write_all(pregunta).await?;
            }
            (0x05, _) => bail!("rechazado"),
            (0x33, d) => {
                let (v, mas) = leer_resultados(&d);
                let vacio = v.is_empty();
                llega(v);
                paginas += 1;
                if !mas || vacio || paginas == PAGINAS {
                    let _ = s.shutdown().await;
                    return Ok(());
                }
                s.write_all(&paquete(0x21, &[])).await?;
            }
            _ => {}
        }
    }
}

trait Canal: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Canal for T {}

async fn conectar(a: SocketAddrV4, salida: &Salida) -> Result<Box<dyn Canal>> {
    if let Some(p) = &salida.proxy {
        let u = reqwest::Url::parse(p)?;
        let donde = (u.host_str().context("proxy sin dirección")?, u.port().unwrap_or(1080));
        let s = if u.username().is_empty() {
            tokio_socks::tcp::Socks5Stream::connect(donde, a).await?
        } else {
            let limpio = |t: &str| crate::red::descodificar(t);
            let (quien, clave) = (limpio(u.username()), limpio(u.password().unwrap_or("")));
            tokio_socks::tcp::Socks5Stream::connect_with_password(donde, a, &quien, &clave).await?
        };
        return Ok(Box::new(s));
    }
    let s = tokio::net::TcpSocket::new_v4()?;
    salida.atar(&s, None)?;
    Ok(Box::new(s.connect(a.into()).await?))
}

/// Pregunta a los primeros servidores de la lista a la vez. `llega` recibe lo de
/// cada uno en cuanto contesta. Devuelve cuántos han contestado y a cuántos se
/// ha preguntado; es un error si no ha contestado ninguno.
pub async fn buscar(
    servidores: &[SocketAddrV4],
    palabras: &str,
    tipo: Tipo,
    min_bytes: u64,
    salida: &Salida,
    llega: impl Fn(Vec<Hallazgo>) + Send + Sync + 'static,
) -> Result<(usize, usize)> {
    let p = std::sync::Arc::new((pregunta(palabras, tipo, min_bytes), salida.clone(), llega));
    let mut todos = tokio::task::JoinSet::new();
    for a in servidores.iter().take(CUANTOS).copied() {
        let p = p.clone();
        todos.spawn(async move {
            let ir = async {
                let s = conectar(a, &p.1).await?;
                preguntar(s, &p.0, &p.2).await
            };
            tokio::time::timeout(PACIENCIA, ir).await.map_err(|_| anyhow!("no contesta"))?
        });
    }
    let total = todos.len();
    let mut bien = 0;
    let mut fallo = None;
    while let Some(r) = todos.join_next().await {
        match r {
            Ok(Ok(())) => bien += 1,
            Ok(Err(e)) => fallo = Some(e),
            Err(e) => fallo = Some(e.into()),
        }
    }
    match fallo {
        Some(e) if bien == 0 => Err(e),
        _ => Ok((bien, total)),
    }
}

/// Junta lo de varios servidores. Cada cliente está en uno solo, así que las
/// fuentes se suman; de los nombres se queda el que tiene más gente.
#[derive(Default)]
pub struct Juntos {
    donde: HashMap<[u8; 16], (usize, u32)>,
    pub lista: Vec<Hallazgo>,
}

impl Juntos {
    pub fn sumar(&mut self, nuevos: Vec<Hallazgo>) {
        for h in nuevos {
            if let Some((i, mejor)) = self.donde.get_mut(&h.hash) {
                let ya = &mut self.lista[*i];
                ya.fuentes = ya.fuentes.saturating_add(h.fuentes);
                ya.completas = ya.completas.saturating_add(h.completas);
                ya.sin_saber = ya.sin_saber.saturating_add(h.sin_saber);
                if h.fuentes > *mejor {
                    *mejor = h.fuentes;
                    ya.nombre = h.nombre;
                }
            } else {
                self.donde.insert(h.hash, (self.lista.len(), h.fuentes));
                self.lista.push(h);
            }
        }
        self.ordenar();
    }

    /// Lo de Kad, que va el último. Ahí están también los de los servidores: de
    /// lo ya encontrado solo se suman los que haya de más.
    pub fn sumar_kad(&mut self, nuevos: Vec<Hallazgo>) {
        for h in nuevos {
            if let Some((i, _)) = self.donde.get(&h.hash) {
                let ya = &mut self.lista[*i];
                let mas = h.fuentes.saturating_sub(ya.fuentes);
                ya.fuentes += mas;
                ya.sin_saber += mas;
            } else {
                self.donde.insert(h.hash, (self.lista.len(), h.fuentes));
                self.lista.push(h);
            }
        }
        self.ordenar();
    }

    fn ordenar(&mut self) {
        self.lista.sort_by_key(|h| std::cmp::Reverse((h.fuentes, h.bytes)));
        for (i, h) in self.lista.iter().enumerate() {
            if let Some(d) = self.donde.get_mut(&h.hash) {
                d.0 = i;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::net::TcpListener;

    fn resultado(hash: u8, nombre: &str, bytes: u64, fuentes: u32) -> Vec<u8> {
        let mut b = vec![hash; 16];
        b.extend([1, 2, 3, 4, 0x36, 0x12]);
        b.extend(5u32.to_le_bytes());
        // Un nombre a la antigua, y lo demás con etiquetas cortas, como llegan.
        b.extend([0x02, 1, 0, 0x01]);
        con_largo(&mut b, nombre);
        b.extend([0x83, 0x02]);
        b.extend((bytes as u32).to_le_bytes());
        b.extend([0x89, 0x3A, (bytes >> 32) as u8]);
        b.extend([0x88, 0x15]);
        b.extend((fuentes as u16).to_le_bytes());
        b.extend([0x93, 0x03]);
        b.extend(b"Pro");
        b
    }

    #[test]
    fn semillas_y_clientes_solo_si_el_servidor_lo_dice() {
        let callado = resultado(7, "a.iso", 10, 52);
        let mut habla = resultado(7, "a.iso", 10, 9);
        habla[22] += 1; // una etiqueta más
        habla.extend([0x89, 0x30, 3]);
        let lee = |b: &[u8]| un_resultado(&mut Lector(b)).unwrap();
        assert_eq!(lee(&callado).reparto(), None);
        assert_eq!(lee(&habla).reparto(), Some((3, 6)));
        let mut j = Juntos::default();
        j.sumar(vec![lee(&callado)]);
        j.sumar(vec![lee(&habla)]);
        // Kad cuenta a los mismos: si dice menos no cambia nada, y si dice más
        // se suma la diferencia.
        let antes = j.lista[0].clone();
        let de_kad = |fuentes| vec![Hallazgo { fuentes, sin_saber: fuentes, completas: 0, ..antes.clone() }];
        j.sumar_kad(de_kad(1));
        assert_eq!((j.lista.len(), &j.lista[0]), (1, &antes));
        let mut mas = Juntos::default();
        mas.sumar(vec![antes.clone()]);
        mas.sumar_kad(de_kad(antes.fuentes + 5));
        mas.sumar_kad(vec![Hallazgo { hash: [9; 16], ..antes.clone() }]);
        assert_eq!(mas.lista.len(), 2);
        assert_eq!((mas.lista[0].fuentes, mas.lista[0].sin_saber), (antes.fuentes + 5, antes.sin_saber + 5));
        assert_eq!((j.lista[0].fuentes, j.lista[0].reparto()), (61, Some((3, 6))));
    }

    fn respuesta(v: &[Vec<u8>], mas: u8) -> Vec<u8> {
        let mut b = (v.len() as u32).to_le_bytes().to_vec();
        b.extend(v.concat());
        b.push(mas);
        b
    }

    fn comprimido(orden: u8, d: &[u8]) -> Vec<u8> {
        let mut z = flate2::read::ZlibEncoder::new(d, flate2::Compression::fast());
        let mut c = Vec::new();
        z.read_to_end(&mut c).unwrap();
        let mut b = paquete(orden, &c);
        b[0] = 0xD4;
        b
    }

    /// Un servidor que exige lo que exige uno de verdad, en su orden.
    async fn servidor(paginas: Vec<Vec<u8>>, visto: Arc<Mutex<Vec<u8>>>) -> SocketAddrV4 {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let std::net::SocketAddr::V4(a) = l.local_addr().unwrap() else { panic!() };
        tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let (orden, d) = recibir(&mut s).await.unwrap();
            assert_eq!((orden, d[5], d[14]), (0x01, 14, 111));
            assert_eq!(u32::from_le_bytes(d[22..26].try_into().unwrap()), 4);
            let mut l = Lector(&d[26..]);
            for _ in 0..4 {
                l.etiqueta().unwrap();
            }
            assert!(l.0.is_empty());
            let mut b = paquete(0x38, b"\x04\0hola");
            b.extend(paquete(0x40, &[9, 0, 0, 0, 0x19, 1, 0, 0]));
            b.extend(paquete(0x34, &[0; 8]));
            s.write_all(&b).await.unwrap();
            let (orden, d) = recibir(&mut s).await.unwrap();
            assert_eq!(orden, 0x16);
            *visto.lock().unwrap() = d;
            for (i, p) in paginas.iter().enumerate() {
                if i > 0 {
                    assert_eq!(recibir(&mut s).await.unwrap().0, 0x21);
                }
                s.write_all(p).await.unwrap();
            }
        });
        a
    }

    #[tokio::test]
    async fn busca_en_varios_servidores_y_junta_lo_que_dicen() {
        let visto = Arc::new(Mutex::new(Vec::new()));
        let a = servidor(
            vec![
                paquete(0x33, &respuesta(&[resultado(1, "Ubuntu 26.04.iso", 6_000_000_000, 12)], 1)),
                comprimido(0x33, &respuesta(&[resultado(2, "señal|rara.exe", 900, 3)], 0)),
            ],
            visto.clone(),
        )
        .await;
        let b = servidor(
            vec![paquete(0x33, &respuesta(&[resultado(1, "ubuntu-26.04-desktop.iso", 6_000_000_000, 40)], 0))],
            Default::default(),
        )
        .await;
        let muerto = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 1);
        let junto = Arc::new(Mutex::new(Juntos::default()));
        let j = junto.clone();
        let r = buscar(&[a, muerto, b], "ubuntu 26.04", Tipo::Programa, 700, &Salida::default(), move |v| {
            j.lock().unwrap().sumar(v)
        })
        .await
        .unwrap();
        assert_eq!(r, (2, 3));
        let v = &junto.lock().unwrap().lista;
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].nombre.as_str(), v[0].bytes, v[0].fuentes), ("ubuntu-26.04-desktop.iso", 6_000_000_000, 52));
        assert_eq!(v[1].enlace(), "ed2k://|file|se%C3%B1al%7Crara.exe|900|02020202020202020202020202020202|/");
        assert!(v[1].ejecutable());
        // «y» «palabras» «y» tipo tamaño, como lo manda aMule.
        assert_eq!(
            *visto.lock().unwrap(),
            [
                &[0, 0, 1, 12, 0][..],
                b"ubuntu 26.04",
                &[0, 0, 2, 3, 0],
                b"Pro",
                &[1, 0, 3, 3],
                &700u32.to_le_bytes(),
                &[1, 1, 0, 2]
            ]
            .concat()
        );
    }

    #[tokio::test]
    async fn si_no_contesta_ninguno_es_un_error() {
        let muerto = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 1);
        assert!(buscar(&[muerto], "x", Tipo::Todo, 0, &Salida::default(), |_| {}).await.is_err());
    }

    #[test]
    fn una_respuesta_cortada_o_falsa_no_rompe_nada() {
        let d = respuesta(&[resultado(1, "uno.avi", 5, 1), resultado(2, "dos.avi", 5, 1)], 0);
        for n in 0..d.len() {
            assert!(leer_resultados(&d[..n]).0.len() <= 2);
        }
        assert_eq!(leer_resultados(&d[..d.len() - 20]).0.len(), 1);
        // Dice que trae cuatro mil millones, y no trae ninguno.
        assert!(leer_resultados(&[0xFF; 4]).0.is_empty());
    }

    #[test]
    fn el_nombre_no_puede_esconder_la_extension() {
        let (v, _) = leer_resultados(&respuesta(&[resultado(1, "foto\u{202E}gpj.exe", 5, 1)], 0));
        assert_eq!(v[0].nombre, "fotogpj.exe");
        assert!(v[0].ejecutable());
    }

    #[test]
    fn la_lista_de_servidores_se_ordena_y_no_apunta_a_casa() {
        let mut d = vec![0xE0];
        d.extend(4u32.to_le_bytes());
        for (ip, usuarios) in [([5, 6, 7, 8], 10u32), ([192, 168, 1, 1], 99), ([9, 9, 9, 9], 50), ([127, 0, 0, 1], 99)] {
            d.extend(ip);
            d.extend(4232u16.to_le_bytes());
            d.extend(2u32.to_le_bytes());
            d.extend([0x02, 1, 0, 0x01]);
            con_largo(&mut d, "Servidor");
            d.extend([0x03, 5, 0]);
            d.extend(b"users");
            d.extend(usuarios.to_le_bytes());
        }
        let v: Vec<String> = leer_lista(&d).unwrap().iter().map(|a| a.to_string()).collect();
        assert_eq!(v, ["9.9.9.9:4232", "5.6.7.8:4232"]);
        assert!(leer_lista(b"<html>").is_err());
        assert!(de_reserva().iter().all(|a| publica(*a.ip())) && de_reserva().len() == DE_RESERVA.len());
    }
}
