//! Lee de una pasada el índice de un volumen NTFS, la $MFT: ahí está la ficha de
//! cada archivo, con su nombre, su carpeta y lo que ocupa. Es mucho más rápido que
//! recorrer las carpetas y enseña también lo que Windows no deja ver.
//!
//! SOLO LECTURA. Y nada de lo que hay en el disco se da por bueno: un volumen
//! estropeado, o preparado con mala idea, da un error o una entrada RARA, nunca un
//! pánico, un bucle sin fin ni una reserva de memoria enorme.
//!
//! Con un volumen crudo de Windows (`\\.\C:`) solo valen lecturas alineadas a sector.
//! Aquí van siempre alineadas a 4096, que sirve para cualquier disco.

use super::{Entrada, CARPETA, ENLACE, EN_LA_NUBE, OCULTO, RARO, SISTEMA};
use crate::msg_lang;
use anyhow::{anyhow, ensure, Context, Result};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

const TROZO: usize = 4 << 20;
const PAGINA: usize = 4096;
/// Lo más grande que NTFS sabe llevar, en volumen y en archivo: 8 PB.
const TOPE: u64 = 1 << 53;
/// Una $ATTRIBUTE_LIST no pasa de aquí en ningún Windows.
const TOPE_LISTA: u64 = 256 << 10;
const RAIZ: u32 = 5;
const BADCLUS: u32 = 8;
/// Los primeros registros son los archivos del propio NTFS.
const DEL_SISTEMA: u32 = 16;

// Tipos de atributo.
const INFORMACION: u32 = 0x10;
const LISTA: u32 = 0x20;
const NOMBRE: u32 = 0x30;
const DATOS: u32 = 0x80;
const INDICE: u32 = 0xA0;
const REPARSE: u32 = 0xC0;

/// Lee el árbol entero. El primero es la raíz (nombre vacío, padre 0); `padre` es la
/// posición en la lista, y puede ir detrás de sus hijos. No hay ciclos.
///
/// Con error (no es NTFS, el índice está roto, se ha pedido parar) no hay árbol a medias.
/// - Los otros nombres de un archivo van seguidos detrás del primero, con ENLACE, 0
///   bytes y el mismo tamaño lógico.
/// - RARO lleva todo lo que no se puede tocar con seguridad por su ruta: nombre que no
///   es Unicode o que en una ruta diría otra cosa, y lo que ha perdido su carpeta, que
///   se cuelga de la raíz sin estar de verdad en ella.
pub fn leer<R: Read + Seek>(disco: &mut R, parar: &AtomicBool, avance: &AtomicU64) -> Result<Vec<Entrada>> {
    let mut lector = Lector::abrir(disco)?;
    let vol = lector.vol;
    let (tramos, mut falta) = lector.mapa_mft()?;
    let mut arbol = Arbol::nuevo();
    // Con clusters más pequeños que un registro, uno puede quedar partido entre dos tramos.
    let mut resto: Vec<u8> = Vec::with_capacity(vol.registro);
    let mut num = 0u32;
    for (lcn, n) in tramos {
        let mut pos = lcn * vol.cluster;
        let mut queda = (n * vol.cluster).min(falta);
        falta -= queda;
        while queda > 0 {
            ensure!(!parar.load(Relaxed), msg_lang("Parado", "Stopped"));
            let t = queda.min(TROZO as u64) as usize;
            let mut b = lector.leer(pos, t)?;
            pos += t as u64;
            queda -= t as u64;
            let antes = num;
            if !resto.is_empty() {
                let (cola, sigue) = b.split_at_mut((vol.registro - resto.len()).min(t));
                resto.extend_from_slice(cola);
                b = sigue;
                if resto.len() == vol.registro {
                    arbol.registro(num, &mut resto, &vol);
                    num += 1;
                    resto.clear();
                }
            }
            let mut enteros = b.chunks_exact_mut(vol.registro);
            for r in &mut enteros {
                arbol.registro(num, r, &vol);
                num += 1;
            }
            resto.extend_from_slice(enteros.into_remainder());
            avance.fetch_add((num - antes) as u64, Relaxed);
        }
    }
    arbol.acabar(&mut lector, parar)
}

fn roto() -> anyhow::Error {
    anyhow!(msg_lang("El índice del disco está dañado", "The disk index is damaged"))
}

// ── Leer del disco ───────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug)]
struct Volumen {
    sector: u64,
    cluster: u64,
    clusters: u64,
    /// Bytes de cada ficha.
    registro: usize,
    /// Cluster donde empieza la $MFT.
    mft: u64,
}

impl Volumen {
    /// Del sector de arranque; `None` si no es NTFS o sus cuentas no tienen sentido.
    fn de(b: &[u8]) -> Option<Self> {
        if b.get(3..11)? != b"NTFS    " || b.get(510..512)? != [0x55, 0xAA] {
            return None;
        }
        let sector = u16_en(b, 0x0B)? as u64;
        // Desde 128 sectores por cluster ya no cabe el número: va el exponente, en negativo.
        let por_cluster = match b[0x0D] {
            n @ 0..=128 => n as u64,
            n => 1u64.checked_shl(n.wrapping_neg() as u32)?,
        };
        let cluster = sector.checked_mul(por_cluster)?;
        if !(512..=4096).contains(&sector) || !sector.is_power_of_two() || !cluster.is_power_of_two() || cluster > 2 << 20 {
            return None;
        }
        let registro = match b[0x40] as i8 {
            n @ 1.. => n as u64 * cluster,
            n @ -12..=-10 => 1 << -n,
            _ => return None,
        };
        let bytes = u64_en(b, 0x28)?.checked_mul(sector).filter(|b| *b <= TOPE)?;
        let v = Volumen { sector, cluster, clusters: bytes / cluster, registro: registro as usize, mft: u64_en(b, 0x30)? };
        ([1024, 2048, 4096].contains(&registro) && v.mft > 0 && v.mft < v.clusters).then_some(v)
    }

    fn bytes(&self) -> u64 {
        self.clusters * self.cluster
    }
}

/// Trozos seguidos del disco: (primer cluster, cuántos).
type Tramos = Vec<(u64, u64)>;

struct Lector<'a, R> {
    disco: &'a mut R,
    buf: Vec<u8>,
    /// Desde aquí la memoria también está alineada: lo exige un disco abierto sin caché.
    ini: usize,
    vol: Volumen,
}

impl<'a, R: Read + Seek> Lector<'a, R> {
    fn abrir(disco: &'a mut R) -> Result<Self> {
        let buf = vec![0u8; TROZO + 3 * PAGINA];
        let ini = buf.as_ptr() as usize % PAGINA;
        let ini = (PAGINA - ini) % PAGINA;
        // Unas cuentas provisionales que dejan leer justo el sector de arranque.
        let vol = Volumen { sector: 4096, cluster: 4096, clusters: 1, registro: 4096, mft: 0 };
        let mut l = Lector { disco, buf, ini, vol };
        let b = l.leer(0, PAGINA)?;
        l.vol = Volumen::de(b).ok_or_else(|| anyhow!(msg_lang("El disco no es NTFS", "The disk is not NTFS")))?;
        Ok(l)
    }

    /// Lee `len` bytes (hasta TROZO) desde donde sea; al disco se le pide alineado.
    fn leer(&mut self, pos: u64, len: usize) -> Result<&mut [u8]> {
        let (p, len) = (PAGINA as u64, len.min(TROZO));
        let desde = pos / p * p;
        let fin = pos + len as u64;
        // Redondear no debe pasarse del final del volumen, que acaba en sector pero no siempre en 4096.
        let hasta = fin.next_multiple_of(p).min(fin.next_multiple_of(self.vol.sector).max(self.vol.bytes()));
        let sobra = (pos - desde) as usize;
        let b = &mut self.buf[self.ini..][..(hasta - desde) as usize];
        self.disco
            .seek(SeekFrom::Start(desde))
            .and_then(|_| self.disco.read_exact(b))
            .context(msg_lang("No se puede leer el disco", "The disk cannot be read"))?;
        Ok(&mut b[sobra..sobra + len])
    }

    /// `len` bytes de un archivo, desde el byte `desde`, siguiendo sus tramos.
    fn leer_de(&mut self, tramos: &[(u64, u64)], mut desde: u64, len: usize) -> Result<Vec<u8>> {
        let mut v = Vec::with_capacity(len);
        for (lcn, n) in tramos {
            let mide = n * self.vol.cluster;
            while desde < mide && v.len() < len {
                let t = (mide - desde).min((len - v.len()) as u64) as usize;
                let b = self.leer(lcn * self.vol.cluster + desde, t)?;
                v.extend_from_slice(b);
                desde += b.len() as u64;
            }
            if v.len() == len {
                return Ok(v);
            }
            desde -= mide;
        }
        Err(roto())
    }

    /// Dónde está la propia $MFT y cuántos bytes suyos valen. Su primera ficha lo dice;
    /// si está tan troceada que no cabe, sigue en otras, que se leen con lo ya sabido.
    fn mapa_mft(&mut self) -> Result<(Tramos, u64)> {
        let vol = self.vol;
        let mut r = self.leer_de(&[(vol.mft, vol.clusters - vol.mft)], 0, vol.registro)?;
        if !preparar(&mut r) || u64_en(&r, 0x20) != Some(0) {
            return Err(roto());
        }
        let mut tramos = Tramos::new();
        let mut mide = 0;
        let mut otras: Vec<(u64, u64)> = Vec::new(); // (primer VCN, registro)
        for a in atributos(&r) {
            match a.tipo {
                DATOS if a.nombre.is_empty() && a.vcn() == Some(0) => {
                    tramos = a.tramos(vol.clusters).ok_or_else(roto)?;
                    // Más allá de lo «inicializado» hay restos de antes, no fichas.
                    mide = a.real().min(u64_en(a.crudo, 0x38).unwrap_or(0));
                }
                LISTA => {
                    let lista = match a.valor() {
                        Some(v) => v.to_vec(),
                        None => {
                            let largo = a.real();
                            ensure!(largo <= TOPE_LISTA, roto());
                            self.leer_de(&a.tramos(vol.clusters).ok_or_else(roto)?, 0, largo as usize)?
                        }
                    };
                    otras = datos_en_lista(&lista);
                }
                _ => {}
            }
        }
        otras.sort_unstable();
        let mut hay: u64 = tramos.iter().map(|t| t.1).sum();
        for (vcn, num) in otras {
            if vcn < hay {
                continue; // el de la primera ficha
            }
            // Cada trozo sigue justo donde acabó el anterior, así que esto termina siempre.
            let pos = num.checked_mul(vol.registro as u64).filter(|p| *p < mide).ok_or_else(roto)?;
            let mut r = self.leer_de(&tramos, pos, vol.registro)?;
            ensure!(vcn == hay && preparar(&mut r) && u64_en(&r, 0x20).is_some_and(|b| b != 0 && numero(b) == Some(0)), roto());
            let mas = atributos(&r).find(|a| a.tipo == DATOS && a.nombre.is_empty() && a.vcn() == Some(vcn));
            let mas = mas.and_then(|a| a.tramos(vol.clusters)).filter(|m| !m.is_empty()).ok_or_else(roto)?;
            // Más clusters que el volumen entero: hay alguno repetido.
            hay = mas.iter().try_fold(hay, |s, t| s.checked_add(t.1)).filter(|s| *s <= vol.clusters).ok_or_else(roto)?;
            tramos.extend(mas);
        }
        // Un mismo sitio dos veces haría leer sin fin algo pequeño.
        let mut orden = tramos.clone();
        orden.sort_unstable();
        ensure!(orden.windows(2).all(|p| p[0].0 + p[0].1 <= p[1].0), roto());
        let registros = mide / vol.registro as u64;
        ensure!(registros > RAIZ as u64 && registros < u32::MAX as u64 && hay.saturating_mul(vol.cluster) >= mide, roto());
        Ok((tramos, registros * vol.registro as u64))
    }
}

/// De una $ATTRIBUTE_LIST, en qué registros siguen los datos sin nombre.
fn datos_en_lista(mut b: &[u8]) -> Vec<(u64, u64)> {
    let mut v = Vec::new();
    while let (Some(tipo), Some(largo)) = (u32_en(b, 0), u16_en(b, 4)) {
        if largo < 0x1A || largo as usize > b.len() {
            break;
        }
        if let (DATOS, 0, Some(vcn), Some(re)) = (tipo, b[6], u64_en(b, 8), u64_en(b, 0x10)) {
            v.push((vcn, re & 0xFFFF_FFFF_FFFF));
        }
        b = &b[largo as usize..];
    }
    v
}

// ── Una ficha por dentro ─────────────────────────────────────────────────────

fn u16_en(b: &[u8], p: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(p..p + 2)?.try_into().ok()?))
}

fn u32_en(b: &[u8], p: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(p..p + 4)?.try_into().ok()?))
}

fn u64_en(b: &[u8], p: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(p..p + 8)?.try_into().ok()?))
}

/// El registro al que apunta una referencia (los 16 bits altos dicen cuántas veces se ha reutilizado).
fn numero(referencia: u64) -> Option<u32> {
    u32::try_from(referencia & 0xFFFF_FFFF_FFFF).ok()
}

/// ¿Es una ficha en uso y entera? Le devuelve los dos últimos bytes de cada 512, que
/// NTFS cambia por un contador para notar una escritura a medias.
fn preparar(r: &mut [u8]) -> bool {
    if !r.starts_with(b"FILE") || u16_en(r, 0x16).unwrap_or(0) & 1 == 0 {
        return false;
    }
    let (Some(ini), Some(n)) = (u16_en(r, 4), u16_en(r, 6)) else { return false };
    let (ini, n) = (ini as usize, n as usize);
    if n != r.len() / 512 + 1 || ini + 2 * n > 510 {
        return false;
    }
    let cuenta = [r[ini], r[ini + 1]];
    for i in 1..n {
        let fin = i * 512 - 2;
        if r[fin..fin + 2] != cuenta {
            return false;
        }
        r.copy_within(ini + 2 * i..ini + 2 * i + 2, fin);
    }
    true
}

struct Atributo<'a> {
    tipo: u32,
    /// En UTF-16. Vacío en los datos de siempre; con nombre, un flujo alternativo.
    nombre: &'a [u8],
    crudo: &'a [u8],
}

fn atributos(r: &[u8]) -> impl Iterator<Item = Atributo<'_>> {
    let usado = r.len().min(u32_en(r, 0x18).unwrap_or(0) as usize);
    let mut b = r[..usado].get(u16_en(r, 0x14).unwrap_or(0) as usize..).unwrap_or(&[]);
    std::iter::from_fn(move || {
        let (tipo, largo) = (u32_en(b, 0)?, u32_en(b, 4)? as usize);
        if tipo == u32::MAX || largo < 0x18 || largo > b.len() {
            return None;
        }
        let (crudo, sigue) = b.split_at(largo);
        b = sigue;
        // Un nombre que se sale no es «sin nombre»: se daría por el contenido del archivo.
        let en = u16_en(crudo, 0x0A)? as usize;
        let nombre = if crudo[9] == 0 { &[][..] } else { crudo.get(en..en + 2 * crudo[9] as usize)? };
        Some(Atributo { tipo, nombre, crudo })
    })
}

impl<'a> Atributo<'a> {
    /// Lo que guarda, si cabe en la propia ficha.
    fn valor(&self) -> Option<&'a [u8]> {
        if self.crudo[8] != 0 {
            return None;
        }
        self.crudo.get(u16_en(self.crudo, 0x14)? as usize..)?.get(..u32_en(self.crudo, 0x10)? as usize)
    }

    /// Si está fuera de la ficha, a partir de qué cluster suyo habla este trozo.
    fn vcn(&self) -> Option<u64> {
        if self.crudo[8] == 0 { None } else { u64_en(self.crudo, 0x10) }
    }

    fn real(&self) -> u64 {
        u64_en(self.crudo, 0x30).filter(|n| *n <= TOPE).unwrap_or(0)
    }

    /// Lo reservado en disco. En los comprimidos y dispersos eso cuenta también los
    /// huecos; lo que ocupan de verdad va aparte, en un campo que solo tienen ellos.
    fn reservado(&self) -> u64 {
        const COMPRIMIDO_O_DISPERSO: u16 = 0x80FF;
        let tramos = u16_en(self.crudo, 0x20).unwrap_or(0);
        let aparte = u16_en(self.crudo, 0x0C).unwrap_or(0) & COMPRIMIDO_O_DISPERSO != 0 && tramos >= 0x48;
        u64_en(self.crudo, if aparte { 0x40 } else { 0x28 }).unwrap_or(0)
    }

    /// Sus trozos en el disco. `None` si están mal o hay huecos: lo que se lee aquí no los tiene.
    fn tramos(&self, clusters: u64) -> Option<Tramos> {
        self.vcn()?;
        let mut b = self.crudo.get(u16_en(self.crudo, 0x20)? as usize..)?;
        let (mut v, mut lcn) = (Tramos::new(), 0i64);
        while let Some((&cab, sigue)) = b.split_first().filter(|(c, _)| **c != 0) {
            let (l, o) = ((cab & 15) as usize, (cab >> 4) as usize);
            let (n, salto) = (con_signo(sigue.get(..l)?)?, con_signo(sigue.get(l..l + o)?)?);
            lcn = lcn.checked_add(salto)?;
            let (ini, n) = (u64::try_from(lcn).ok()?, u64::try_from(n).ok().filter(|n| *n > 0)?);
            ini.checked_add(n).filter(|fin| *fin <= clusters)?;
            v.push((ini, n));
            b = &sigue[l + o..];
        }
        Some(v)
    }
}

/// Entero con signo de 1 a 8 bytes.
fn con_signo(b: &[u8]) -> Option<i64> {
    let mut v = [if *b.last()? & 0x80 != 0 { 0xFF } else { 0 }; 8];
    v.get_mut(..b.len())?.copy_from_slice(b);
    Some(i64::from_le_bytes(v))
}

/// 100 ns desde 1601 → segundos desde 1970.
fn segundos(t: u64) -> u32 {
    (t / 10_000_000).saturating_sub(11_644_473_600).min(u32::MAX as u64) as u32
}

/// Un nombre, y si es de los que no se pueden tocar.
fn texto(utf16: &[u8]) -> (String, bool) {
    let mut s = String::with_capacity(utf16.len() / 2);
    let mut raro = false;
    for c in char::decode_utf16(utf16.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]))) {
        // Dentro de una ruta, estos llevarían a OTRO archivo («:» a un flujo suyo).
        // Windows no deja ponerlos, pero Linux y un disco preparado a mano, sí.
        raro |= matches!(c, Err(_) | Ok('/' | '\\' | ':' | '\0'));
        s.push(c.unwrap_or(char::REPLACEMENT_CHARACTER));
    }
    raro |= matches!(s.as_str(), "." | "..");
    (s, raro)
}

/// Lo que se va sabiendo de un archivo, en una ficha o en varias.
#[derive(Default)]
struct Ficha {
    /// Ha salido la principal, y no solo una continuación.
    base: bool,
    /// Sigue en otras.
    sigue: bool,
    carpeta: bool,
    /// Referencia a la carpeta, nombre, RARO.
    nombres: Vec<(u64, String, bool)>,
    bytes: u64,
    logico: u64,
    /// El contenido no está en la propia ficha.
    fuera: bool,
    atributos: u32,
    fecha: u32,
    /// Qué clase de «reparse point» es (0: ninguno), o el cluster donde lo pone.
    etiqueta: u32,
    etiqueta_en: Option<u64>,
}

impl Ficha {
    fn sumar(&mut self, r: &[u8], num: u32, vol: &Volumen) {
        for a in atributos(r) {
            match (a.tipo, a.valor()) {
                (INFORMACION, Some(v)) => {
                    self.fecha = segundos(u64_en(v, 8).unwrap_or(0));
                    self.atributos = u32_en(v, 0x20).unwrap_or(0);
                }
                (LISTA, _) => self.sigue = true,
                (NOMBRE, Some(v)) => {
                    // El espacio 2 es el nombre corto (DOCUME~1) de otro que también está.
                    let (Some(padre), Some(&n @ 1..)) = (u64_en(v, 0), v.get(0x40)) else { continue };
                    let Some(utf16) = v.get(0x42..0x42 + 2 * n as usize).filter(|_| v[0x41] != 2) else { continue };
                    let (s, raro) = texto(utf16);
                    self.nombres.push((padre, s, raro));
                }
                (DATOS, Some(v)) if a.nombre.is_empty() => self.logico = v.len() as u64,
                (DATOS | INDICE, None) if a.vcn() == Some(0) => {
                    // $BadClus:$Bad «mide» como el volumen entero y no ocupa nada.
                    if num != BADCLUS || a.nombre != b"$\0B\0a\0d\0" {
                        self.bytes = self.bytes.saturating_add(a.reservado().min(vol.bytes()));
                    }
                    if a.tipo == DATOS && a.nombre.is_empty() {
                        self.logico = a.real();
                        self.fuera = true;
                    }
                }
                (REPARSE, Some(v)) => self.etiqueta = u32_en(v, 0).unwrap_or(0),
                // Con un destino largo no cabe en la ficha.
                (REPARSE, None) => self.etiqueta_en = a.tramos(vol.clusters).and_then(|t| Some(t.first()?.0)),
                _ => {}
            }
        }
    }

    /// Para lo que llega de una continuación.
    fn unir(&mut self, otra: Ficha) {
        self.base |= otra.base;
        self.carpeta |= otra.carpeta;
        self.nombres.extend(otra.nombres);
        self.bytes = self.bytes.saturating_add(otra.bytes);
        self.logico = self.logico.max(otra.logico);
        self.fuera |= otra.fuera;
        self.atributos |= otra.atributos;
        self.fecha = self.fecha.max(otra.fecha);
        self.etiqueta |= otra.etiqueta;
        self.etiqueta_en = self.etiqueta_en.or(otra.etiqueta_en);
    }

    fn marcas(&self, num: u32) -> u16 {
        let mut m = if self.carpeta { CARPETA } else { 0 };
        if self.atributos & 2 != 0 {
            m |= OCULTO;
        }
        if self.atributos & 4 != 0 || num < DEL_SISTEMA && num != RAIZ {
            m |= SISTEMA;
        }
        // OFFLINE, RECALL_ON_OPEN y RECALL_ON_DATA_ACCESS
        if self.atributos & 0x44_1000 != 0 && self.bytes == 0 && self.logico > 0 {
            m |= EN_LA_NUBE;
        }
        m | de_etiqueta(self.etiqueta, self.vacio())
    }

    /// Dice medir algo y no hay nada, ni en el disco ni en la ficha.
    fn vacio(&self) -> bool {
        self.fuera && self.bytes == 0 && self.logico > 0
    }
}

fn de_etiqueta(etiqueta: u32, vacio: bool) -> u16 {
    // Windows marca con este bit todo lo que está en lugar de otra cosa: symlinks,
    // uniones, los enlaces de WSL… Lo comprimido por el sistema o OneDrive no lo llevan.
    if etiqueta & 0x2000_0000 != 0 {
        ENLACE
    } else if etiqueta & 0xFFFF_0FFF == 0x9000_001A && vacio {
        EN_LA_NUBE
    } else {
        0
    }
}

// ── El árbol ─────────────────────────────────────────────────────────────────

/// Una etiqueta de reparse por leer: su cluster, qué entradas son y si están vacías.
struct Lejos {
    lcn: u64,
    desde: u32,
    n: u32,
    vacio: bool,
}

struct Arbol {
    /// Hasta `acabar`, `padre` es el número de registro, no la posición.
    entradas: Vec<Entrada>,
    /// De cada entrada, la reutilización que esperaba en su carpeta.
    esperada: Vec<u16>,
    /// De cada registro, su entrada (MAX: ninguna) y su reutilización.
    sitio: Vec<(u32, u16)>,
    /// Las que están en varias fichas, por su referencia.
    partidas: BTreeMap<u64, Ficha>,
    lejos: Vec<Lejos>,
    /// La de turno, para no reservar memoria en cada una.
    ficha: Ficha,
}

impl Arbol {
    fn nuevo() -> Self {
        let raiz = Entrada { padre: RAIZ, nombre: String::new(), bytes: 0, logico: 0, marcas: CARPETA, fecha: 0 };
        Arbol { entradas: vec![raiz], esperada: vec![0], sitio: Vec::new(), partidas: BTreeMap::new(), lejos: Vec::new(), ficha: Ficha::default() }
    }

    fn registro(&mut self, num: u32, r: &mut [u8], vol: &Volumen) {
        self.sitio.push((u32::MAX, 0));
        if !preparar(r) {
            return;
        }
        let (Some(veces), Some(flags), Some(base)) = (u16_en(r, 0x10), u16_en(r, 0x16), u64_en(r, 0x20)) else { return };
        let mut nombres = std::mem::take(&mut self.ficha.nombres);
        nombres.clear();
        self.ficha = Ficha { base: base == 0, nombres, ..Default::default() };
        if base != 0 {
            let Some(num) = numero(base) else { return };
            self.ficha.sumar(r, num, vol);
            let f = std::mem::take(&mut self.ficha);
            self.partidas.entry(base).or_default().unir(f);
            return;
        }
        self.sitio[num as usize].1 = veces;
        self.ficha.carpeta = flags & 2 != 0;
        self.ficha.sumar(r, num, vol);
        let mut f = std::mem::take(&mut self.ficha);
        if f.sigue || f.nombres.is_empty() {
            self.partidas.entry(num as u64 | (veces as u64) << 48).or_default().unir(f);
        } else {
            self.poner(num, &mut f);
            self.ficha = f;
        }
    }

    fn poner(&mut self, num: u32, f: &mut Ficha) {
        let mut marcas = f.marcas(num);
        if num == RAIZ {
            self.sitio[num as usize].0 = 0;
            let r = &mut self.entradas[0];
            (r.bytes, r.marcas, r.fecha) = (f.bytes, marcas | CARPETA, f.fecha);
            return;
        }
        if f.nombres.is_empty() {
            // Los registros que NTFS se guarda no tienen nombre ni nada dentro. Con algo
            // dentro, el nombre se ha perdido: se enseña para que las cuentas salgan.
            if f.bytes == 0 && !f.carpeta {
                return;
            }
            f.nombres.push((u64::MAX, format!("#{num}"), true));
        }
        let desde = self.entradas.len() as u32;
        self.sitio[num as usize].0 = desde;
        if let Some(lcn) = f.etiqueta_en {
            self.lejos.push(Lejos { lcn, desde, n: f.nombres.len() as u32, vacio: f.vacio() });
        }
        let mut bytes = f.bytes;
        for (padre, nombre, raro) in f.nombres.drain(..) {
            let m = marcas | if raro { RARO } else { 0 };
            self.entradas.push(Entrada { padre: numero(padre).unwrap_or(u32::MAX), nombre, bytes, logico: f.logico, marcas: m, fecha: f.fecha });
            self.esperada.push((padre >> 48) as u16);
            (bytes, marcas) = (0, marcas | ENLACE);
        }
    }

    fn acabar<R: Read + Seek>(mut self, lector: &mut Lector<R>, parar: &AtomicBool) -> Result<Vec<Entrada>> {
        for (referencia, mut f) in std::mem::take(&mut self.partidas) {
            // Sin la principal, es el resto de algo que ya no está.
            if let Some(num) = numero(referencia).filter(|_| f.base) {
                self.poner(num, &mut f);
            }
        }
        self.lejos.sort_unstable_by_key(|l| l.lcn);
        for l in &self.lejos {
            ensure!(!parar.load(Relaxed), msg_lang("Parado", "Stopped"));
            // Si esto no se deja leer, solo se pierde saber que es un enlace.
            if let Some(etiqueta) = lector.leer(l.lcn * lector.vol.cluster, 512).ok().and_then(|b| u32_en(b, 0)) {
                let m = de_etiqueta(etiqueta, l.vacio);
                self.entradas[l.desde as usize..][..l.n as usize].iter_mut().for_each(|e| e.marcas |= m);
            }
        }
        // De número de registro a posición. Si la carpeta ya no es la que era (se borró
        // y su ficha es de otro), no cuelga de nadie.
        for i in 1..self.entradas.len() {
            let espera = self.esperada[i];
            let en = self.sitio.get(self.entradas[i].padre as usize).filter(|s| espera == 0 || s.1 == espera).map(|s| s.0);
            match en.filter(|p| self.entradas.get(*p as usize).is_some_and(|c| c.marcas & CARPETA != 0)) {
                Some(p) => self.entradas[i].padre = p,
                None => a_la_raiz(&mut self.entradas[i]),
            }
        }
        self.entradas[0].padre = 0;
        romper_ciclos(&mut self.entradas);
        Ok(self.entradas)
    }
}

fn a_la_raiz(e: &mut Entrada) {
    e.padre = 0;
    e.marcas |= RARO;
}

/// Carpetas que se contienen una a otra: solo en un disco dañado, pero quien recorra el
/// árbol no acabaría nunca.
fn romper_ciclos(v: &mut [Entrada]) {
    // Desde cuál se ha pasado ya por cada una (0: aún no).
    let mut pasada = vec![0u32; v.len()];
    for i in 1..v.len() {
        let mut p = i;
        while p != 0 && pasada[p] == 0 {
            pasada[p] = i as u32;
            p = v[p].padre as usize;
        }
        if p != 0 && pasada[p] == i as u32 {
            a_la_raiz(&mut v[p]);
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::collections::HashMap;
    use std::io;

    /// Un disco que se porta como el volumen crudo de Windows: lo que no va alineado falla.
    struct Crudo<D> {
        disco: D,
        sector: u64,
        pos: u64,
        leido: u64,
    }

    impl<D> Crudo<D> {
        fn nuevo(disco: D, sector: u64) -> Self {
            Crudo { disco, sector, pos: 0, leido: 0 }
        }
    }

    impl<D: Read + Seek> Read for Crudo<D> {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            let bien = |n: u64| n.is_multiple_of(self.sector);
            if !bien(self.pos) || !bien(b.len() as u64) || !(b.as_ptr() as usize).is_multiple_of(4096) {
                return Err(io::Error::other(format!("sin alinear: {} bytes en {}", b.len(), self.pos)));
            }
            self.disco.seek(SeekFrom::Start(self.pos))?;
            self.disco.read_exact(b)?;
            self.pos += b.len() as u64;
            self.leido += b.len() as u64;
            Ok(b.len())
        }
    }

    impl<D: Read + Seek> Seek for Crudo<D> {
        fn seek(&mut self, a: SeekFrom) -> io::Result<u64> {
            // Un volumen no sabe cuánto mide: solo vale contar desde el principio.
            let SeekFrom::Start(p) = a else { return Err(io::ErrorKind::Unsupported.into()) };
            self.pos = p;
            Ok(p)
        }
    }

    fn leer_ya<R: Read + Seek>(d: &mut R) -> Result<Vec<Entrada>> {
        leer(d, &AtomicBool::new(false), &AtomicU64::new(0))
    }

    /// Lo que se le promete a quien recorre el árbol.
    fn comprobar(v: &[Entrada]) {
        assert!(v[0].nombre.is_empty() && v[0].padre == 0 && v[0].marcas & CARPETA != 0);
        let mut hondo = vec![0u32; v.len()];
        for i in 1..v.len() {
            assert!(!v[i].nombre.is_empty());
            assert!(v[v[i].padre as usize].marcas & CARPETA != 0);
            let (mut p, mut camino) = (i, vec![]);
            while p != 0 && hondo[p] == 0 {
                camino.push(p);
                assert!(camino.len() <= v.len(), "ciclo");
                p = v[p].padre as usize;
            }
            let base = hondo[p];
            camino.iter().rev().zip(base + 1..).for_each(|(p, h)| hondo[*p] = h);
        }
    }

    fn ruta(v: &[Entrada], mut i: usize) -> String {
        let mut p = vec![];
        while i != 0 {
            p.push(v[i].nombre.as_str());
            i = v[i].padre as usize;
        }
        p.reverse();
        p.join("/")
    }

    fn por_ruta(v: &[Entrada]) -> HashMap<String, &Entrada> {
        comprobar(v);
        v.iter().enumerate().map(|(i, e)| (ruta(v, i), e)).collect()
    }

    // ── Fichas hechas a mano ─────────────────────────────────────────────────

    /// Un volumen en memoria al que se le van poniendo fichas.
    struct Fabrica {
        sector: usize,
        cluster: usize,
        registro: usize,
        clusters: usize,
        /// Dónde va la $MFT.
        tramos: Vec<(u64, u64)>,
        fichas: BTreeMap<u32, Vec<u8>>,
        extra: Vec<(usize, Vec<u8>)>,
    }

    const LEJOS: u64 = 900; // cluster libre para lo que está fuera de la ficha

    fn dentro(tipo: u32, nombre: &str, valor: &[u8]) -> Vec<u8> {
        let n: Vec<u8> = nombre.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let en = (0x18 + n.len()).next_multiple_of(8);
        let mut a = vec![0; (en + valor.len()).next_multiple_of(8)];
        let largo = a.len() as u32;
        a[0..4].copy_from_slice(&tipo.to_le_bytes());
        a[4..8].copy_from_slice(&largo.to_le_bytes());
        a[9] = (n.len() / 2) as u8;
        a[10] = 0x18;
        a[0x10..0x14].copy_from_slice(&(valor.len() as u32).to_le_bytes());
        a[0x14..0x16].copy_from_slice(&(en as u16).to_le_bytes());
        a[0x18..0x18 + n.len()].copy_from_slice(&n);
        a[en..en + valor.len()].copy_from_slice(valor);
        a
    }

    fn en_tramos(tramos: &[(u64, u64)]) -> Vec<u8> {
        let (mut v, mut antes) = (vec![], 0i64);
        for (lcn, n) in tramos {
            v.push(0x44);
            v.extend((*n as u32).to_le_bytes());
            v.extend(((*lcn as i64 - antes) as i32).to_le_bytes());
            antes = *lcn as i64;
        }
        v.push(0);
        v
    }

    /// `total`: lo que ocupa de verdad, si es comprimido o disperso.
    fn fuera(tipo: u32, nombre: &str, vcn: u64, reservado: u64, real: u64, total: Option<u64>, tramos: &[(u64, u64)]) -> Vec<u8> {
        let n: Vec<u8> = nombre.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let en_nombre = if total.is_some() { 0x48 } else { 0x40 };
        let en = (en_nombre + n.len()).next_multiple_of(8);
        let t = en_tramos(tramos);
        let mut a = vec![0; (en + t.len()).next_multiple_of(8)];
        let largo = a.len() as u32;
        let cuantos: u64 = tramos.iter().map(|t| t.1).sum();
        a[0..4].copy_from_slice(&tipo.to_le_bytes());
        a[4..8].copy_from_slice(&largo.to_le_bytes());
        a[8] = 1;
        a[9] = (n.len() / 2) as u8;
        a[10] = en_nombre as u8;
        a[0x10..0x18].copy_from_slice(&vcn.to_le_bytes());
        a[0x18..0x20].copy_from_slice(&(vcn + cuantos).wrapping_sub(1).to_le_bytes());
        a[0x20..0x22].copy_from_slice(&(en as u16).to_le_bytes());
        for (p, x) in [(0x28, reservado), (0x30, real), (0x38, real)] {
            a[p..p + 8].copy_from_slice(&x.to_le_bytes());
        }
        if let Some(x) = total {
            a[0x0D] = 0x80;
            a[0x40..0x48].copy_from_slice(&x.to_le_bytes());
        }
        a[en_nombre..en_nombre + n.len()].copy_from_slice(&n);
        a[en..en + t.len()].copy_from_slice(&t);
        a
    }

    fn datos(ocupa: u64, real: u64) -> Vec<u8> {
        fuera(DATOS, "", 0, ocupa, real, None, &[(LEJOS, 1)])
    }

    /// La reutilización de cada registro de prueba, para que todas sean distintas.
    fn re(num: u32) -> u64 {
        num as u64 | ((num as u64 % 7 + 1) << 48)
    }

    fn nombre16(padre: u32, n: &[u16], espacio: u8) -> Vec<u8> {
        let mut v = vec![0; 0x42];
        v[0..8].copy_from_slice(&re(padre).to_le_bytes());
        v[0x40] = n.len() as u8;
        v[0x41] = espacio;
        v.extend(n.iter().flat_map(|c| c.to_le_bytes()));
        dentro(NOMBRE, "", &v)
    }

    fn nombre(padre: u32, n: &str) -> Vec<u8> {
        nombre16(padre, &n.encode_utf16().collect::<Vec<_>>(), 1)
    }

    fn info(atributos: u32, segundos: u64) -> Vec<u8> {
        let mut v = [0; 0x30];
        v[8..16].copy_from_slice(&((segundos + 11_644_473_600) * 10_000_000).to_le_bytes());
        v[0x20..0x24].copy_from_slice(&atributos.to_le_bytes());
        dentro(INFORMACION, "", &v)
    }

    fn en_lista(tipo: u32, vcn: u64, num: u32) -> Vec<u8> {
        let mut v = vec![0; 0x20];
        v[0..4].copy_from_slice(&tipo.to_le_bytes());
        v[4] = 0x20;
        v[8..16].copy_from_slice(&vcn.to_le_bytes());
        v[16..24].copy_from_slice(&re(num).to_le_bytes());
        v
    }

    fn sellar(r: &mut [u8]) {
        r[4..6].copy_from_slice(&0x30u16.to_le_bytes());
        let n = r.len() / 512 + 1;
        r[6..8].copy_from_slice(&(n as u16).to_le_bytes());
        r[0x30..0x32].copy_from_slice(&[0xC5, 0x5C]);
        for i in 1..n {
            r.copy_within(i * 512 - 2..i * 512, 0x30 + 2 * i);
            r[i * 512 - 2..i * 512].copy_from_slice(&[0xC5, 0x5C]);
        }
    }

    impl Fabrica {
        fn nueva(sector: usize, cluster: usize, registro: usize) -> Self {
            let mut f = Fabrica { sector, cluster, registro, clusters: 1024, tramos: vec![(16, (64 * registro).div_ceil(cluster) as u64)], fichas: BTreeMap::new(), extra: vec![] };
            f.poner(5, 3, &[info(6, 1000), nombre(5, "."), fuera(INDICE, "$I30", 0, 4096, 4096, None, &[(LEJOS, 1)])]);
            f
        }

        fn poner_en(&mut self, num: u32, flags: u16, base: u64, atributos: &[Vec<u8>]) -> &mut Self {
            let mut r = vec![0u8; self.registro];
            r[0..4].copy_from_slice(b"FILE");
            r[0x10..0x12].copy_from_slice(&((re(num) >> 48) as u16).to_le_bytes());
            r[0x14] = 0x48;
            r[0x16..0x18].copy_from_slice(&flags.to_le_bytes());
            r[0x20..0x28].copy_from_slice(&base.to_le_bytes());
            let mut p = 0x48;
            for a in atributos.iter().map(|a| &a[..]).chain([&[0xFFu8, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0][..]]) {
                assert!(p + a.len() <= r.len(), "no cabe en la ficha {num}");
                r[p..p + a.len()].copy_from_slice(a);
                p += a.len();
            }
            r[0x18..0x1C].copy_from_slice(&(p as u32).to_le_bytes());
            sellar(&mut r);
            self.fichas.insert(num, r);
            self
        }

        fn poner(&mut self, num: u32, flags: u16, atributos: &[Vec<u8>]) -> &mut Self {
            self.poner_en(num, flags, 0, atributos)
        }

        fn mide(&self) -> u64 {
            self.tramos.iter().map(|t| t.1).sum::<u64>() * self.cluster as u64
        }

        fn imagen(&mut self) -> Vec<u8> {
            if !self.fichas.contains_key(&0) {
                let m = self.mide();
                let d = fuera(DATOS, "", 0, m, m, None, &self.tramos);
                self.poner(0, 1, &[info(6, 0), nombre(5, "$MFT"), d]);
            }
            let mut v = vec![0u8; self.clusters * self.cluster];
            v[3..11].copy_from_slice(b"NTFS    ");
            v[0x0B..0x0D].copy_from_slice(&(self.sector as u16).to_le_bytes());
            let s = self.cluster / self.sector;
            v[0x0D] = if s <= 128 { s as u8 } else { (s.trailing_zeros() as u8).wrapping_neg() };
            v[0x28..0x30].copy_from_slice(&((self.clusters * self.cluster / self.sector) as u64).to_le_bytes());
            v[0x30..0x38].copy_from_slice(&self.tramos[0].0.to_le_bytes());
            v[0x40] = if self.registro >= self.cluster { (self.registro / self.cluster) as u8 } else { (self.registro.trailing_zeros() as u8).wrapping_neg() };
            v[510..512].copy_from_slice(&[0x55, 0xAA]);
            let mut todo = vec![0u8; self.mide() as usize];
            for (n, r) in &self.fichas {
                todo[*n as usize * self.registro..][..self.registro].copy_from_slice(r);
            }
            for (lcn, n) in &self.tramos {
                let t = *n as usize * self.cluster;
                v[*lcn as usize * self.cluster..][..t].copy_from_slice(&todo[..t]);
                todo.drain(..t);
            }
            for (en, que) in &self.extra {
                v[*en..en + que.len()].copy_from_slice(que);
            }
            v
        }

        fn leer(&mut self) -> Result<Vec<Entrada>> {
            let sector = self.sector as u64;
            leer_ya(&mut Crudo::nuevo(io::Cursor::new(self.imagen()), sector))
        }
    }

    fn fallo(r: Result<Vec<Entrada>>) -> String {
        r.err().map(|e| e.to_string()).expect("tenía que dar error")
    }

    #[test]
    fn arbol_basico_en_todos_los_tamanos() {
        // Con clusters de 512 una ficha ocupa varios; con los de 2 MB caben miles en uno.
        for (sector, cluster, registro) in [(512, 512, 1024), (512, 4096, 1024), (512, 4096, 4096), (4096, 4096, 4096), (512, 65536, 1024), (512, 2 << 20, 1024), (4096, 2 << 20, 4096)] {
            let mut f = Fabrica::nueva(sector, cluster, registro);
            if cluster == 2 << 20 {
                f.clusters = 24;
                f.poner(5, 3, &[info(6, 1000), nombre(5, ".")]);
            }
            let ocupa = 3 * cluster as u64;
            let t = [(LEJOS.min(f.clusters as u64 - 1), 1)];
            f.poner(30, 1, &[info(0x20, 1_700_000_000), nombre(31, "canción.mp3"), fuera(DATOS, "", 0, ocupa, ocupa - 5, None, &t)]);
            f.poner(31, 3, &[info(0, 5), nombre16(5, &"MSICA~1".encode_utf16().collect::<Vec<_>>(), 2), nombre(5, "Música")]);
            f.poner(32, 1, &[info(0x22, 0), nombre(5, "nota.txt"), dentro(DATOS, "", b"hola")]);
            f.poner(33, 0, &[nombre(5, "borrado.txt"), datos(4096, 4096)]);
            let v = f.leer().unwrap_or_else(|e| panic!("{sector}/{cluster}/{registro}: {e:#}"));
            let m = por_ruta(&v);
            assert_eq!(v.len(), 5, "{:?}", m.keys());
            let e = m["Música/canción.mp3"];
            assert_eq!((e.bytes, e.logico, e.marcas, e.fecha), (ocupa, ocupa - 5, 0, 1_700_000_000));
            assert_eq!((m["Música"].marcas, m["Música"].bytes), (CARPETA, 0));
            let e = m["nota.txt"];
            assert_eq!((e.bytes, e.logico, e.marcas), (0, 4, OCULTO), "lo que cabe en la ficha no ocupa");
            assert_eq!(m["$MFT"].marcas, OCULTO | SISTEMA);
            assert_eq!(m["$MFT"].bytes, f.mide());
            assert_eq!((m[""].marcas, m[""].fecha), (CARPETA | OCULTO | SISTEMA, 1000));
        }
    }

    #[test]
    fn flujos_enlaces_comprimidos_y_nube() {
        let mut f = Fabrica::nueva(512, 4096, 1024);
        let t = &[(LEJOS, 1)][..];
        // Enlaces duros: el espacio lo lleva el primero.
        f.poner(30, 1, &[info(0, 7), nombre(5, "uno"), nombre(31, "dos"), nombre(5, "tres"), datos(8192, 5000)]);
        f.poner(31, 3, &[info(0, 0), nombre(5, "c"), fuera(INDICE, "$I30", 0, 12288, 12288, None, t)]);
        // Con flujos alternativos, uno de ellos dentro de la ficha.
        f.poner(32, 1, &[info(0, 0), nombre(5, "ads"), datos(4096, 10), fuera(DATOS, "copia", 0, 65536, 65000, None, t), dentro(DATOS, "Zone.Identifier", b"x")]);
        f.poner(33, 1, &[info(0x200, 0), nombre(5, "disperso"), fuera(DATOS, "", 0, 1 << 40, 1 << 40, Some(4096), t)]);
        // Comprimido por Windows (WOF): el contenido es un hueco y lo de verdad va en otro flujo.
        let wof = |v: u32| dentro(REPARSE, "", &[&v.to_le_bytes()[..], &[0; 12]].concat());
        f.poner(34, 1, &[info(0x20, 0), nombre(5, "wof.dll"), fuera(DATOS, "", 0, 1 << 20, 1 << 20, Some(0), &[]), fuera(DATOS, "WofCompressedData", 0, 300 << 10, 290_000, None, t), wof(0x8000_0017)]);
        f.poner(35, 3, &[info(0x400, 0), nombre(5, "union"), wof(0xA000_0003)]);
        f.poner(36, 1, &[info(0x400, 0), nombre(5, "symlink"), wof(0xA000_000C)]);
        // OneDrive: solo en la nube, por sus atributos o por su etiqueta; y bajado, grande y pequeño.
        f.poner(37, 1, &[info(0x40_1420, 0), nombre(5, "nube1"), fuera(DATOS, "", 0, 1 << 20, 1 << 20, Some(0), &[]), wof(0x9000_601A)]);
        f.poner(38, 1, &[info(0x420, 0), nombre(5, "nube2"), fuera(DATOS, "", 0, 1 << 20, 1 << 20, Some(0), &[]), wof(0x9000_701A)]);
        f.poner(39, 1, &[info(0x420, 0), nombre(5, "bajado"), datos(4096, 4000), wof(0x9000_601A)]);
        f.poner(40, 1, &[info(0x420, 0), nombre(5, "bajado pequeño"), dentro(DATOS, "", b"hola"), wof(0x9000_601A)]);
        // Del segundo trozo de un flujo no se cuenta el tamaño, diga lo que diga.
        f.poner(41, 1, &[info(0, 0), nombre(5, "trozo"), datos(4096, 4096), fuera(DATOS, "", 1, 1 << 30, 1 << 30, None, t)]);
        f.poner(8, 1, &[info(6, 0), nombre(5, "$BadClus"), dentro(DATOS, "", b""), fuera(DATOS, "$Bad", 0, 4 << 20, 4 << 20, None, &[])]);
        let v = f.leer().unwrap();
        let m = por_ruta(&v);
        let de = |r: &str| (m[r].bytes, m[r].logico, m[r].marcas);
        assert_eq!((de("uno"), de("c/dos"), de("tres")), ((8192, 5000, 0), (0, 5000, ENLACE), (0, 5000, ENLACE)));
        assert_eq!(de("c"), (12288, 0, CARPETA));
        assert_eq!(de("ads"), (4096 + 65536, 10, 0));
        assert_eq!(de("disperso"), (4096, 1 << 40, 0));
        assert_eq!(de("wof.dll"), (300 << 10, 1 << 20, 0));
        assert_eq!((de("union").2, de("symlink").2), (CARPETA | ENLACE, ENLACE));
        assert_eq!((de("nube1"), de("nube2")), ((0, 1 << 20, EN_LA_NUBE), (0, 1 << 20, EN_LA_NUBE)));
        assert_eq!((de("bajado"), de("bajado pequeño")), ((4096, 4000, 0), (0, 4, 0)));
        assert_eq!(de("trozo"), (4096, 4096, 0));
        assert_eq!(de("$BadClus"), (0, 0, SISTEMA | OCULTO));
    }

    #[test]
    fn continuaciones_se_suman_a_su_archivo() {
        let mut f = Fabrica::nueva(512, 4096, 1024);
        let t = &[(LEJOS, 1)][..];
        let lista = || dentro(LISTA, "", &en_lista(DATOS, 0, 29));
        // Una antes y otra después; el nombre largo, el contenido y un flujo están en ellas.
        f.poner_en(29, 1, re(30), &[datos(1 << 20, 1_000_000), nombre(5, "otro nombre")]);
        f.poner(30, 1, &[info(2, 99), lista(), nombre16(5, &"GRANDE~1".encode_utf16().collect::<Vec<_>>(), 2)]);
        f.poner_en(33, 1, re(30), &[fuera(DATOS, "s", 0, 4096, 1, None, t), fuera(DATOS, "", 256, 1 << 40, 1, None, t)]);
        // Resto de un archivo borrado cuya ficha ya es de otro: no es suyo.
        f.poner(31, 1, &[info(0, 0), nombre(5, "nuevo"), lista(), datos(4096, 1)]);
        f.poner_en(34, 1, re(31) + (1 << 48), &[fuera(DATOS, "viejo", 0, 1 << 20, 1, None, t)]);
        // Una continuación sin nadie detrás no es un archivo.
        f.poner_en(35, 1, re(60), &[nombre(5, "fantasma"), datos(4096, 1)]);
        let v = f.leer().unwrap();
        let m = por_ruta(&v);
        let e = m["otro nombre"];
        assert_eq!((e.bytes, e.logico, e.marcas, e.fecha), ((1 << 20) + 4096, 1_000_000, OCULTO, 99));
        assert_eq!(m["nuevo"].bytes, 4096);
        assert_eq!(v.len(), 4, "{:?}", m.keys());
    }

    #[test]
    fn lo_borrado_que_sigue_abierto_sale_con_su_tamano() {
        let mut f = Fabrica::nueva(512, 4096, 1024);
        f.poner(11, 3, &[info(6, 0), nombre(5, "$Extend")]);
        f.poner(28, 3, &[info(6, 0), nombre(11, "$Deleted")]);
        f.poner(40, 1, &[info(0, 0), nombre(28, "004A0000000002D11CC8AF52"), datos(3 << 30, 3 << 30)]);
        f.clusters = 1 << 20;
        // Un volumen así de grande no hace falta tenerlo entero: basta con que lo diga.
        let mut chico = Fabrica { fichas: std::mem::take(&mut f.fichas), ..Fabrica::nueva(512, 4096, 1024) };
        let mut v = chico.imagen();
        v[0x28..0x30].copy_from_slice(&(8u64 << 20).to_le_bytes());
        let v = leer_ya(&mut Crudo::nuevo(io::Cursor::new(v), 512)).unwrap();
        assert_eq!(por_ruta(&v)["$Extend/$Deleted/004A0000000002D11CC8AF52"].bytes, 3 << 30);
    }

    #[test]
    fn mft_troceada_y_descrita_en_otras_fichas() {
        // Con clusters de 512, además, las fichas quedan partidas entre dos tramos.
        for (cluster, lista_fuera) in [(4096, false), (4096, true), (512, false), (512, true)] {
            let mut f = Fabrica::nueva(512, cluster, 1024);
            let por = 32 * 1024 / cluster as u64;
            let impar = (cluster == 512) as u64; // 3 clusters de 512: ficha y media
            f.tramos = vec![(100, por + impar), (20, por), (300, por), (200, por - impar)];
            let t = f.tramos.clone();
            let m = f.mide();
            let lista = [en_lista(INFORMACION, 0, 0), en_lista(DATOS, 0, 0), en_lista(DATOS, t[0].1, 15), en_lista(DATOS, t[0].1 + t[1].1 + t[2].1, 50)].concat();
            let lista = if lista_fuera {
                f.extra.push((LEJOS as usize * cluster, lista.clone()));
                fuera(LISTA, "", 0, cluster as u64, lista.len() as u64, None, &[(LEJOS, 1)])
            } else {
                dentro(LISTA, "", &lista)
            };
            f.poner(0, 1, &[info(6, 0), lista, nombre(5, "$MFT"), fuera(DATOS, "", 0, m, m, None, &t[..1])]);
            // El último trozo lo describe la 50, que está en el segundo: hay que ir por orden.
            f.poner_en(50, 1, re(0), &[fuera(DATOS, "", t[0].1 + t[1].1 + t[2].1, 0, 0, None, &t[3..])]);
            f.poner_en(15, 1, re(0), &[fuera(DATOS, "", t[0].1, 0, 0, None, &t[1..3])]);
            for n in 60..128 {
                f.poner(n, 1, &[info(0, 0), nombre(5, &format!("f{n}")), datos(4096, n as u64)]);
            }
            let v = f.leer().unwrap_or_else(|e| panic!("{cluster} {lista_fuera}: {e:#}"));
            let mapa = por_ruta(&v);
            assert!((60..128).all(|n| mapa[&format!("f{n}")].logico == n as u64));
            assert_eq!((v.len(), mapa["$MFT"].bytes), (70, m));
            // Si falta un trozo no hay árbol a medias.
            f.fichas.remove(&50);
            fallo(f.leer());
        }
    }

    #[test]
    fn etiqueta_de_enlace_que_no_cabe_en_la_ficha() {
        let mut f = Fabrica::nueva(512, 4096, 1024);
        f.poner(30, 3, &[info(0x400, 0), nombre(5, "pnpm"), fuera(REPARSE, "", 0, 4096, 900, None, &[(LEJOS, 1)])]);
        f.poner(31, 1, &[info(0x400, 0), nombre(5, "a"), nombre(5, "b"), fuera(DATOS, "", 0, 1 << 20, 1 << 20, Some(0), &[]), fuera(REPARSE, "", 0, 4096, 900, None, &[(LEJOS + 1, 1)])]);
        f.extra = vec![(LEJOS as usize * 4096, 0xA000_0003u32.to_le_bytes().to_vec()), ((LEJOS as usize + 1) * 4096, 0x9000_001Au32.to_le_bytes().to_vec())];
        let v = f.leer().unwrap();
        let m = por_ruta(&v);
        assert_eq!((m["pnpm"].marcas, m["a"].marcas, m["b"].marcas), (CARPETA | ENLACE, EN_LA_NUBE, EN_LA_NUBE | ENLACE));
    }

    #[test]
    fn lo_que_no_se_puede_tocar_es_raro() {
        let mut f = Fabrica::nueva(512, 4096, 1024);
        f.poner(30, 1, &[nombre16(5, &[b'a' as u16, 0xD800, b'b' as u16], 0)]);
        for (i, n) in ["..", ".", "..\\Windows", "a/b", "documento:flujo"].iter().enumerate() {
            f.poner(31 + i as u32, 1, &[nombre(5, n)]);
        }
        // Su carpeta se borró y la ficha es de otra; no existe; no es una carpeta.
        let mut vieja = vec![0; 0x42];
        vieja[0..8].copy_from_slice(&(re(40) + (1 << 48)).to_le_bytes());
        (vieja[0x40], vieja[0x41]) = (1, 1);
        vieja.extend([b'h', 0]);
        f.poner(40, 3, &[nombre(5, "carpeta")]);
        f.poner(41, 1, &[dentro(NOMBRE, "", &vieja)]);
        f.poner(42, 1, &[nombre(9999, "sin carpeta")]);
        f.poner(43, 1, &[nombre(42, "en un archivo")]);
        // Dos carpetas, una dentro de otra y al revés, y una que se contiene a sí misma.
        f.poner(44, 3, &[nombre(45, "x")]).poner(45, 3, &[nombre(44, "y")]).poner(46, 3, &[nombre(46, "z")]);
        // Con contenido y sin nombre (los reservados 12 a 15, sin nada, no salen).
        f.poner(12, 1, &[info(6, 0), dentro(DATOS, "", b"")]).poner(47, 1, &[datos(4096, 1)]);
        f.poner(48, 1, &[nombre(5, "bien 😀 ñ")]);
        let v = f.leer().unwrap();
        let m = por_ruta(&v);
        let raros: Vec<_> = v.iter().filter(|e| e.marcas & RARO != 0).map(|e| e.nombre.as_str()).collect();
        assert_eq!(raros, ["a\u{FFFD}b", "..", ".", "..\\Windows", "a/b", "documento:flujo", "h", "sin carpeta", "en un archivo", "x", "z", "#47"]);
        assert_eq!((m["bien 😀 ñ"].marcas, m["#47"].bytes, m["x/y"].padre != 0), (0, 4096, true));
        assert_eq!(v.len(), 1 + raros.len() + 4, "{:?}", m.keys());
    }

    #[test]
    fn escritura_a_medias_no_se_cree() {
        let mut f = Fabrica::nueva(512, 4096, 1024);
        f.poner(30, 1, &[nombre(5, "entero"), dentro(DATOS, "", &[7; 700])]);
        f.poner(31, 1, &[nombre(5, "a medias"), datos(1, 1)]);
        f.fichas.get_mut(&31).unwrap()[1022] ^= 1;
        let v = f.leer().unwrap();
        assert_eq!(v.len(), 3);
        assert_eq!(por_ruta(&v)["entero"].logico, 700);
    }

    #[test]
    fn arranque_que_no_vale() {
        let buena = Fabrica::nueva(512, 4096, 1024).imagen();
        assert!(leer_ya(&mut io::Cursor::new(&buena)).is_ok());
        let cambios: [(usize, &[u8]); 13] = [
            (3, b"EXFAT   "), (510, &[0, 0]), (0x0B, &[0, 0]), (0x0B, &[0, 1]), (0x0B, &[0, 3]), (0x0D, &[0]), (0x0D, &[3]),
            (0x0D, &[0xF3]), (0x0D, &[0x81]), (0x28, &[0xFF; 8]), (0x30, &[0xFF; 8]), (0x40, &[0]), (0x40, &[0x80]),
        ];
        for (en, que) in cambios {
            let mut v = buena.clone();
            v[en..en + que.len()].copy_from_slice(que);
            assert_eq!(fallo(leer_ya(&mut io::Cursor::new(v))), msg_lang("El disco no es NTFS", "The disk is not NTFS"), "{en:#x} {que:?}");
        }
        for corto in [0, 100, 4095] {
            fallo(leer_ya(&mut io::Cursor::new(&buena[..corto])));
        }
    }

    #[test]
    fn mft_con_mentiras() {
        let con = |mide: u64, tramos: &[(u64, u64)]| {
            let mut f = Fabrica::nueva(512, 4096, 1024);
            f.poner(0, 1, &[nombre(5, "$MFT"), fuera(DATOS, "", 0, mide, mide, None, tramos)]);
            f.leer()
        };
        assert!(con(64 << 10, &[(16, 16)]).is_ok());
        // Tamaño disparatado, tramos que se salen o vacíos, y el mismo sitio una y otra vez.
        fallo(con(1 << 50, &[(16, 16)]));
        fallo(con(u64::MAX, &[(16, 16)]));
        fallo(con(64 << 10, &[(16, 1 << 30)]));
        fallo(con(64 << 10, &[(16, 0)]));
        fallo(con(128 << 10, &[(16, 16), (16, 16)]));
        fallo(con(128 << 10, &[(16, 16), (31, 16)]));
        fallo(con(0, &[(16, 16)]));
        // Dice tener 900 clusters y el disco se acaba antes.
        let mut f = Fabrica::nueva(512, 4096, 1024);
        f.poner(0, 1, &[nombre(5, "$MFT"), fuera(DATOS, "", 0, 900 << 12, 900 << 12, None, &[(16, 900)])]);
        let v = f.imagen();
        fallo(leer_ya(&mut io::Cursor::new(&v[..1 << 20])));
    }

    #[test]
    fn se_puede_parar_y_dice_por_donde_va() {
        let v = Fabrica::nueva(512, 4096, 1024).imagen();
        let avance = AtomicU64::new(0);
        assert_eq!(fallo(leer(&mut io::Cursor::new(&v), &AtomicBool::new(true), &avance)), msg_lang("Parado", "Stopped"));
        assert_eq!(avance.load(Relaxed), 0);
        leer(&mut io::Cursor::new(&v), &AtomicBool::new(false), &avance).unwrap();
        assert_eq!(avance.load(Relaxed), 64);
    }

    /// Azar de siempre igual (xorshift).
    struct Azar(u64);
    impl Azar {
        fn n(&mut self, hasta: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % hasta as u64) as usize
        }
    }

    #[test]
    fn basura_sin_panico() {
        let mut a = Azar(0x1234_5678_9ABC_DEF1);
        let mut buenas = 0;
        for vuelta in 0..4000 {
            let mut f = Fabrica::nueva(512, [512, 4096][vuelta % 2], [1024, 4096][vuelta / 2 % 2]);
            f.clusters = 1024;
            let t = &[(LEJOS, 1)][..];
            let m = f.mide();
            let d = fuera(DATOS, "", 0, m, m, None, &f.tramos);
            f.poner(0, 1, &[info(6, 0), dentro(LISTA, "", &en_lista(DATOS, 0, 0)), nombre(5, "$MFT"), d]);
            f.poner(30, 1, &[info(0, 7), nombre(5, "uno"), nombre(31, "dos"), datos(8192, 5000), dentro(REPARSE, "", &[1; 16])]);
            f.poner(31, 3, &[info(0, 0), dentro(LISTA, "", &en_lista(DATOS, 0, 32)), nombre(5, "c"), fuera(INDICE, "$I30", 0, 12288, 12288, None, t)]);
            f.poner_en(32, 1, re(31), &[fuera(DATOS, "s", 0, 4096, 1, Some(9), t), fuera(REPARSE, "", 0, 4096, 900, None, t)]);
            // Las averías, dentro de las fichas y antes de sellarlas: si no, no pasarían de ahí.
            // La de la propia $MFT, solo a veces: casi siempre acaba en error.
            for num in [5u32, 30, 31, 32, 0].into_iter().take(if vuelta % 4 == 0 { 5 } else { 4 }) {
                let r = f.fichas.get_mut(&num).unwrap();
                assert!(preparar(r));
                for _ in 0..a.n(6) {
                    let en = 8 + a.n(0x1F8);
                    if !(0x30..0x48).contains(&en) {
                        r[en] = [0, 1, 0x7F, 0x80, 0xFF, a.n(256) as u8][a.n(6)];
                    }
                }
                sellar(r);
            }
            let mut v = f.imagen();
            if vuelta % 8 == 0 {
                for _ in 0..a.n(4) {
                    let en = a.n(0x50);
                    v[en] = a.n(256) as u8;
                }
            }
            if let Ok(v) = leer_ya(&mut Crudo::nuevo(io::Cursor::new(v), 512)) {
                comprobar(&v);
                buenas += 1;
            }
        }
        // Si todas dieran error no se estaría probando nada.
        assert!((3000..4000).contains(&buenas), "{buenas}");
        // Y basura del todo, con y sin un arranque creíble delante.
        let arranque = Fabrica::nueva(512, 4096, 1024).imagen()[..512].to_vec();
        for vuelta in 0..200 {
            let mut v: Vec<u8> = (0..256 << 10).map(|_| a.n(256) as u8).collect();
            if vuelta % 2 == 0 {
                v[..512].copy_from_slice(&arranque);
                v[16 * 4096..][..4].copy_from_slice(b"FILE");
            }
            fallo(leer_ya(&mut io::Cursor::new(v)));
        }
    }

    // ── Volúmenes de verdad, hechos por ntfs-3g ──────────────────────────────
    //
    // Necesitan ser root, /dev/fuse y el paquete ntfs-3g; por eso van con `ignore`:
    //   cargo test disco::mft -- --ignored --nocapture
    // Todo va en una carpeta propia dentro de TMPDIR, y se borra al acabar.
    #[cfg(target_os = "linux")]
    mod ntfs3g {
        use super::*;
        use std::fs::{self, File};
        use std::io::Write;
        use std::os::unix::fs::{FileExt, MetadataExt};
        use std::path::{Path, PathBuf};
        use std::process::{Child, Command, Stdio};
        use std::time::Instant;

        struct Disco {
            dir: PathBuf,
            montado: Option<Child>,
        }

        impl Disco {
            fn nuevo(nombre: &str, megas: u64, cluster: u32, mas: &[&str]) -> Self {
                let dir = std::env::temp_dir().join(format!("mft-{nombre}-{}", std::process::id()));
                fs::create_dir_all(dir.join("m")).unwrap();
                let d = Disco { dir, montado: None };
                File::create(d.imagen()).unwrap().set_len(megas << 20).unwrap();
                orden(Command::new("mkntfs").args(["-F", "-Q", "-q", "-c", &cluster.to_string()]).args(mas).arg(d.imagen()));
                d
            }

            fn imagen(&self) -> PathBuf {
                self.dir.join("ntfs.img")
            }

            fn m(&self, r: &str) -> PathBuf {
                self.dir.join("m").join(r)
            }

            fn montar(&mut self, opciones: &str) {
                let mut h = Command::new("ntfs-3g");
                h.arg("-o").arg(format!("no_detach,streams_interface=windows,compression,{opciones}")).arg(self.imagen()).arg(self.m(""));
                self.montado = Some(h.stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("ntfs-3g"));
                let fuera = fs::metadata(&self.dir).unwrap().dev();
                for _ in 0..200 {
                    if fs::metadata(self.m("")).is_ok_and(|m| m.dev() != fuera) {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                panic!("ntfs-3g no ha montado: hace falta root y /dev/fuse");
            }

            fn desmontar(&mut self) {
                if let Some(mut h) = self.montado.take() {
                    let _ = Command::new("umount").arg(self.m("")).status();
                    let _ = h.wait(); // hasta aquí no está todo en la imagen
                }
            }

            fn info(&self, que: &[&str]) -> String {
                orden(Command::new("ntfsinfo").args(que).arg(self.imagen()))
            }

            /// Un dato de `ntfsinfo -m`, entre los del volumen.
            fn dato(&self, cual: &str) -> u64 {
                let s = self.info(&["-m"]);
                let l = s.lines().find(|l| l.trim().starts_with(cual)).unwrap_or_else(|| panic!("{cual}: {s}"));
                l.rsplit(':').next().unwrap().split_whitespace().next().unwrap().parse().unwrap()
            }

            fn leer(&self) -> Vec<Entrada> {
                let mut d = Crudo::nuevo(File::open(self.imagen()).unwrap(), 4096);
                let t = Instant::now();
                let v = leer_ya(&mut d).unwrap();
                println!("{}: {} entradas en {:?}, {} KB leídos", self.dir.display(), v.len(), t.elapsed(), d.leido >> 10);
                v
            }

            /// Compara el árbol con lo que enseña ntfs-3g al montarlo: rutas, tamaños, fechas,
            /// qué es carpeta y qué es otro nombre. `ads`: lo que hay además en otros flujos.
            fn comparar(&mut self, ads: &HashMap<&str, u64>) -> Vec<Entrada> {
                self.montar("ro,show_sys_files");
                let Volumen { cluster, registro, .. } = self.volumen();
                let (mut vistos, mut pila) = (HashMap::new(), vec![String::new()]);
                while let Some(d) = pila.pop() {
                    for e in fs::read_dir(self.m(&d)).unwrap() {
                        let n = e.unwrap().file_name().into_string().unwrap();
                        let r = if d.is_empty() { n } else { format!("{d}/{n}") };
                        if r == "nube" {
                            continue; // sin el complemento de OneDrive, ntfs-3g no la sabe mirar
                        }
                        let m = fs::symlink_metadata(self.m(&r)).unwrap();
                        if m.is_dir() {
                            pila.push(r.clone());
                        }
                        vistos.insert(r, m);
                    }
                }
                self.desmontar();
                let v = self.leer();
                let mapa = por_ruta(&v);
                assert_eq!(mapa.len(), v.len(), "rutas repetidas");
                let mut primeros = std::collections::HashSet::new();
                for (r, m) in &vistos {
                    let e = mapa.get(r).unwrap_or_else(|| panic!("falta {r}"));
                    assert_eq!(e.marcas & RARO, 0, "{r}");
                    assert_eq!(e.fecha as i64, m.mtime().max(0), "{r}");
                    if m.file_type().is_symlink() {
                        assert_ne!(e.marcas & ENLACE, 0, "{r}");
                        continue;
                    }
                    assert_eq!(e.marcas & CARPETA != 0, m.is_dir(), "{r}");
                    if !m.is_dir() {
                        assert_eq!(e.logico, m.len(), "{r}");
                    }
                    if e.marcas & ENLACE != 0 {
                        assert!(e.bytes == 0 && m.nlink() > 1, "{r}");
                        continue;
                    }
                    assert!(primeros.insert(m.ino()), "{r}: dos veces el mismo archivo");
                    // A lo que cabe en la ficha, ntfs-3g le da algún bloque de 512. A veces no
                    // se distingue de un cluster de verdad; ahí queda la cuenta total de abajo.
                    let en_ficha = m.blocks() * 512 % cluster != 0 || e.bytes == 0 && m.len() < registro as u64;
                    let ocupa = if en_ficha { 0 } else { m.blocks() * 512 };
                    if r != "$Secure" && r != "$BadClus" && !r.starts_with("$Extend/") {
                        assert_eq!(e.bytes, ocupa + ads.get(r.as_str()).copied().unwrap_or(0), "{r}");
                    }
                }
                for r in mapa.keys() {
                    assert!(r.is_empty() || r == "nube" || vistos.contains_key(r), "sobra {r}");
                }
                // Todo junto, frente a lo que el volumen tiene ocupado. Solo faltan los mapas de
                // las carpetas y las listas de atributos que no caben en su ficha.
                let suma: u64 = v.iter().map(|e| e.bytes).sum::<u64>() / cluster;
                let usado = self.dato("Volume Size in Clusters") - self.dato("Free Clusters");
                println!("  clusters ocupados: {usado}; sumados: {suma}");
                assert!(suma <= usado && usado - suma <= 8 + usado / 200, "{suma} de {usado}");
                v
            }

            fn volumen(&self) -> Volumen {
                let mut b = [0; 512];
                File::open(self.imagen()).unwrap().read_exact(&mut b).unwrap();
                Volumen::de(&b).unwrap()
            }
        }

        impl Drop for Disco {
            fn drop(&mut self) {
                self.desmontar();
                let _ = fs::remove_file(self.imagen());
                let _ = fs::remove_dir(self.m(""));
                let _ = fs::remove_dir(&self.dir);
            }
        }

        fn orden(c: &mut Command) -> String {
            let s = c.output().unwrap_or_else(|e| panic!("{c:?}: {e}"));
            assert!(s.status.success(), "{c:?}: {}", String::from_utf8_lossy(&s.stderr));
            String::from_utf8_lossy(&s.stdout).into_owned()
        }

        fn atributo(p: &Path, nombre: &str, valor: &[u8]) {
            use std::os::unix::ffi::OsStrExt;
            let (p, n) = (std::ffi::CString::new(p.as_os_str().as_bytes()).unwrap(), std::ffi::CString::new(nombre).unwrap());
            let r = unsafe { libc::lsetxattr(p.as_ptr(), n.as_ptr(), valor.as_ptr().cast(), valor.len(), 0) };
            assert_eq!(r, 0, "{nombre} en {p:?}: {}", io::Error::last_os_error());
        }

        fn reparse(etiqueta: u32, resto: &[u8]) -> Vec<u8> {
            [&etiqueta.to_le_bytes()[..], &(resto.len() as u16).to_le_bytes(), &[0, 0], resto].concat()
        }

        /// Una unión de Windows a `C:\destino`.
        fn union(destino: &str) -> Vec<u8> {
            let u: Vec<u8> = destino.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let n = u.len() as u16;
            let mut v = [0, n, n + 2, n].iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
            v.extend([&u[..], &[0, 0], &u[..], &[0, 0]].concat());
            reparse(0xA000_0003, &v)
        }

        #[test]
        #[ignore = "necesita root, /dev/fuse y ntfs-3g"]
        fn de_todo_un_poco() {
            for (cluster, mas) in [(4096, &[][..]), (512, &[]), (65536, &[]), (2 << 20, &[]), (4096, &["-s", "4096"])] {
                let grande = cluster > 65536;
                let mut d = Disco::nuevo("todo", if grande { 4000 } else { 300 }, cluster, mas);
                let c = cluster as u64;
                let en_clusters = |n: u64| n.next_multiple_of(c);
                d.montar("rw");
                for i in 0..if grande { 300 } else { 3000 } {
                    let p = d.m(&format!("cosas/{}", i % 17));
                    fs::create_dir_all(&p).unwrap();
                    fs::write(p.join(format!("archivo número {i}.dat")), vec![i as u8; i * 7]).unwrap();
                }
                let hondo = (0..60).map(|i| format!("carpeta honda {i}")).collect::<Vec<_>>().join("/");
                fs::create_dir_all(d.m(&hondo)).unwrap();
                fs::write(d.m(&hondo).join("al fondo"), [1; 5000]).unwrap();
                // 127 caracteres de 2 bytes en disco cada uno: el tope de aquí son 255 bytes en UTF-8.
                let largo = "ñ".repeat(127);
                fs::write(d.m(&largo), "x").unwrap();
                fs::write(d.m("日本語 😀 áéíóú.txt"), [2; 9000]).unwrap();
                for i in 0..40 {
                    // Tantos nombres largos no caben en una ficha: hacen falta continuaciones.
                    if i == 0 {
                        fs::write(d.m("enlazado"), [3; 200_000]).unwrap();
                    }
                    fs::hard_link(d.m("enlazado"), d.m(&format!("cosas/{}/otro nombre bien largo para el mismo archivo {i}", i % 17))).unwrap();
                }
                let f = File::create(d.m("disperso")).unwrap();
                f.write_all_at(&[4; 100], 0).unwrap();
                f.write_all_at(&[4; 100], 100 << 20).unwrap();
                drop(f);
                fs::write(d.m("con flujos"), [5; 3000]).unwrap();
                fs::write(d.m("con flujos:uno"), [5; 70_000]).unwrap();
                fs::write(d.m("con flujos:Zone.Identifier"), "[ZoneTransfer]").unwrap();
                if cluster <= 4096 {
                    // Las carpetas comprimidas de siempre solo existen con clusters de hasta 4 KB.
                    fs::create_dir(d.m("comprimida")).unwrap();
                    atributo(&d.m("comprimida"), "system.ntfs_attrib", &0x800u32.to_ne_bytes());
                    fs::write(d.m("comprimida/texto"), "comprimir ".repeat(100_000)).unwrap();
                }
                fs::write(d.m("oculto"), "").unwrap();
                atributo(&d.m("oculto"), "system.ntfs_attrib", &0x6u32.to_ne_bytes());
                fs::create_dir(d.m("union")).unwrap();
                atributo(&d.m("union"), "system.ntfs_reparse_data", &union("\\??\\C:\\cosas"));
                fs::create_dir(d.m("union larga")).unwrap();
                atributo(&d.m("union larga"), "system.ntfs_reparse_data", &union(&format!("\\??\\C:\\{}", "muy lejos\\".repeat(60))));
                // Comprimido por el sistema y archivo de OneDrive: un hueco, y lo demás aparte.
                fs::write(d.m("wof"), "").unwrap();
                fs::write(d.m("wof:WofCompressedData"), [6; 90_000]).unwrap();
                File::options().write(true).open(d.m("wof")).unwrap().set_len(10 << 20).unwrap();
                fs::write(d.m("nube"), "").unwrap();
                File::options().write(true).open(d.m("nube")).unwrap().set_len(10 << 20).unwrap();
                let huecos = ["wof", "nube"].map(|n| fs::metadata(d.m(n)).unwrap().blocks());
                atributo(&d.m("nube"), "system.ntfs_reparse_data", &reparse(0x9000_601A, &[0; 40]));
                d.desmontar();
                assert_eq!(huecos, [0, 0], "ntfs-3g no los ha dejado como huecos");
                let v = d.comparar(&HashMap::from([("con flujos", en_clusters(70_000)), ("wof", en_clusters(90_000))]));
                let m = por_ruta(&v);
                assert_eq!(m["enlazado"].marcas & ENLACE | (v.iter().filter(|e| e.logico == 200_000 && e.marcas & ENLACE != 0).count() as u16) << 8, 40 << 8);
                assert_eq!((m["disperso"].bytes <= 32 * c, m["disperso"].logico), (true, (100 << 20) + 100));
                if cluster <= 4096 {
                    let e = m["comprimida/texto"];
                    assert!(e.logico == 1_000_000 && e.bytes > 0 && e.bytes < 500_000, "{}", e.bytes);
                }
                assert_eq!(m["oculto"].marcas, OCULTO | SISTEMA);
                assert_eq!((m["union"].marcas, m["union larga"].marcas), (CARPETA | ENLACE, CARPETA | ENLACE));
                assert_eq!((m["nube"].marcas, m["nube"].logico), (EN_LA_NUBE, 10 << 20));
                assert_eq!((m["wof"].marcas, m["wof"].logico), (0, 10 << 20));
            }
        }

        #[test]
        #[ignore = "necesita root, /dev/fuse y ntfs-3g"]
        fn todo_en_mil_pedazos() {
            for (cluster, relleno) in [(4096, 16 << 10), (512, 4 << 10)] {
                let mut d = Disco::nuevo("roto", 64, cluster, &[]);
                d.montar("rw");
                // Llenarlo entero y borrar uno de cada dos: solo quedan huecos pequeños.
                let mut n = 0;
                while File::create(d.m(&format!("relleno {n}"))).and_then(|mut f| f.write_all(&vec![n as u8; relleno])).is_ok() {
                    n += 1;
                }
                (0..=n).step_by(2).for_each(|i| fs::remove_file(d.m(&format!("relleno {i}"))).unwrap());
                fs::write(d.m("en pedazos"), vec![9; 8 << 20]).unwrap();
                // Y ahora la $MFT, que tiene que crecer por esos huecos.
                let mut m = 0;
                while m < 14_000 && File::create(d.m(&format!("vacío {m}"))).is_ok() {
                    m += 1;
                }
                d.desmontar();
                let mft = d.info(&["-i", "0", "-v"]);
                println!("  relleno {n}, vacíos {m}; trozos de la $MFT: {}", mft.matches("Dumping attribute $DATA").count());
                assert!(mft.contains("$ATTRIBUTE_LIST"), "la $MFT no se ha troceado bastante para esta prueba:\n{mft}");
                let grande = orden(Command::new("ntfsinfo").args(["-F", "en pedazos"]).arg(d.imagen()));
                assert!(grande.contains("$ATTRIBUTE_LIST"), "{grande}");
                let v = d.comparar(&HashMap::new());
                assert_eq!(v.iter().filter(|e| e.nombre.starts_with("vac")).count(), m);
            }
        }

        #[test]
        #[ignore = "necesita root, /dev/fuse y ntfs-3g; tarda un par de minutos"]
        fn doscientos_mil_archivos() {
            let mut d = Disco::nuevo("muchos", 1000, 4096, &[]);
            d.montar("rw");
            let t = Instant::now();
            for i in 0..200_000 {
                if i % 1000 == 0 {
                    fs::create_dir(d.m(&format!("{}", i / 1000))).unwrap();
                }
                File::create(d.m(&format!("{}/archivo {i}.txt", i / 1000))).unwrap();
            }
            d.desmontar();
            println!("  creados en {:?}", t.elapsed());
            assert!(d.leer().len() > 200_200);
        }
    }

    /// 2 millones de fichas creíbles, sin ntfs-3g: para medir tiempo y memoria.
    #[test]
    #[ignore = "escribe 2 GB en TMPDIR; con --release, para medir"]
    fn dos_millones() {
        const N: usize = 2_000_000;
        let ruta = std::env::temp_dir().join(format!("mft-2m-{}.img", std::process::id()));
        let mut f = Fabrica::nueva(512, 4096, 1024);
        f.tramos = vec![(16, N as u64 / 4)];
        f.clusters = N / 4 + 1000;
        let mide = f.mide();
        // El arranque y las primeras fichas, de la fábrica; el resto, escrito aquí de seguido.
        let mut chico = Fabrica::nueva(512, 4096, 1024);
        chico.poner(0, 1, &[info(6, 0), nombre(5, "$MFT"), fuera(DATOS, "", 0, mide, mide, None, &f.tramos)]);
        let mut cab = chico.imagen()[..32 * 4096].to_vec();
        cab[0x28..0x30].copy_from_slice(&(f.clusters as u64 * 8).to_le_bytes());
        let mut s = io::BufWriter::with_capacity(4 << 20, std::fs::File::create(&ruta).unwrap());
        io::Write::write_all(&mut s, &cab).unwrap();
        for i in 64..N as u32 {
            f.fichas.clear();
            if i % 20 == 4 {
                f.poner(i, 3, &[info(0, 9), nombre(if i < 500 { 5 } else { (i / 20) / 20 * 20 + 4 }.max(64), &format!("carpeta {i}"))]);
            } else {
                f.poner(i, 1, &[info(0, 9), nombre(i / 20 * 20 + 4, &format!("archivo de nombre medio {i}.txt")), datos(8192, 5000)]);
            }
            io::Write::write_all(&mut s, &f.fichas[&i]).unwrap();
        }
        s.into_inner().unwrap().set_len(f.clusters as u64 * 4096).unwrap();
        let t = std::time::Instant::now();
        let v = leer_ya(&mut Crudo::nuevo(std::fs::File::open(&ruta).unwrap(), 512));
        let t = t.elapsed();
        let _ = std::fs::remove_file(&ruta);
        let v = v.unwrap();
        println!("{} entradas en {t:?}", v.len());
        if let Ok(s) = std::fs::read_to_string("/proc/self/status") {
            s.lines().filter(|l| l.starts_with("VmHWM")).for_each(|l| println!("memoria máxima: {l}"));
        }
        assert!(v.len() > N - 100);
        comprobar(&v);
    }

    /// El disco de este Windows, vivo. Sin permiso de administrador no se puede y lo dice.
    /// Para ver lo que cuenta: `cargo test disco::mft -- --nocapture`
    #[cfg(windows)]
    #[test]
    fn disco_de_este_windows() {
        use std::fs::{self, File};
        use std::io::Write;
        use std::os::windows::ffi::OsStrExt;
        use std::path::{Path, PathBuf};
        use std::process::Command;
        use windows_sys::Win32::Storage::FileSystem::{GetCompressedFileSizeW, GetDiskFreeSpaceExW};

        /// Solo lo creado aquí. La unión que hay dentro se quita sin seguirla.
        struct Carpeta(PathBuf);
        impl Drop for Carpeta {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        fn ancho(p: &Path) -> Vec<u16> {
            p.as_os_str().encode_wide().chain([0]).collect()
        }

        /// Lo que ocupa el contenido, según Windows.
        fn ocupa(p: &Path) -> u64 {
            let mut alto = 0;
            let bajo = unsafe { GetCompressedFileSizeW(ancho(p).as_ptr(), &mut alto) };
            (alto as u64) << 32 | bajo as u64
        }

        fn hijos(v: &[Entrada], padre: usize) -> HashMap<&str, usize> {
            v.iter().enumerate().skip(1).filter(|(_, e)| e.padre as usize == padre).map(|(i, e)| (e.nombre.as_str(), i)).collect()
        }

        /// La entrada de una ruta como `\\?\C:\Users\…`, bajando desde la raíz.
        fn buscar(v: &[Entrada], ruta: &Path) -> Option<usize> {
            let r = ruta.to_str()?.get(7..)?;
            r.split('\\').filter(|c| !c.is_empty()).try_fold(0, |en, c| hijos(v, en).get(c).copied())
        }

        fn crear(p: &Path, que: &[u8]) {
            let mut f = File::create(p).unwrap();
            f.write_all(que).unwrap();
            f.sync_all().unwrap();
        }

        // La ruta de verdad: TEMP puede venir con nombres cortos (RUNNER~1).
        let temporal = std::env::temp_dir().canonicalize().unwrap();
        let Some(unidad) = temporal.to_str().and_then(|t| t.strip_prefix(r"\\?\")).and_then(|t| t.get(..2)).filter(|u| u.ends_with(':')) else {
            return println!("la carpeta temporal no está en una unidad: {temporal:?}");
        };
        let volumen = format!(r"\\.\{unidad}");
        let abrir = || File::open(&volumen);
        let mut cabeza = vec![0; 4096];
        match abrir().and_then(|mut d| d.read_exact(&mut cabeza)) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return println!("{volumen}: sin permiso de administrador no se puede leer, y no se prueba"),
            // En Wine no hay volumen que leer.
            r if &cabeza[3..7] != b"NTFS" => return println!("{volumen}: no es NTFS, y no se prueba ({r:?})"),
            r => r.unwrap(),
        }
        let ahora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        let dir = Carpeta(temporal.join(format!("todo-mft-{}-{}", std::process::id(), ahora.as_nanos())));
        fs::create_dir(&dir.0).unwrap();
        let en = |n: &str| dir.0.join(n);

        let mut a = Azar(ahora.as_nanos() as u64 | 1);
        let azar: Vec<u8> = (0..3_000_000).map(|_| a.n(256) as u8).collect();
        crear(&en("grande ñ.bin"), &azar);
        fs::hard_link(en("grande ñ.bin"), en("otro nombre.bin")).unwrap();
        crear(&en("pequeño.txt"), &azar[..100]);
        crear(&en("con flujo.bin"), &azar[..10_000]);
        crear(&en("con flujo.bin:copia"), &azar[..500_000]);
        crear(&en("comprimido.txt"), "se comprime muy bien ".repeat(100_000).as_bytes());
        // Como hace Windows con sus propios archivos (CompactOS). Si no se deja, sin ello. No se
        // vuelve a abrir para escribir, ni para el sync: Windows lo descomprimiría.
        let wof = Command::new("compact").args(["/c", "/exe:xpress4k"]).arg(&en("comprimido.txt").to_str().unwrap()[4..]).output().is_ok_and(|s| s.status.success());
        let wof = wof && ocupa(&en("comprimido.txt")) < 1_000_000;
        fs::create_dir(en("destino")).unwrap();
        let union = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&en("union").to_str().unwrap()[4..]).arg(&en("destino").to_str().unwrap()[4..]).output().is_ok_and(|s| s.status.success());
        let union = union && fs::symlink_metadata(en("union")).is_ok();
        // Borrado con alguien leyéndolo todavía.
        crear(&en("borrado abierto"), &azar[..1_234_567]);
        let abierto = File::open(en("borrado abierto")).unwrap();
        fs::remove_file(en("borrado abierto")).unwrap();
        println!("{volumen}: comprimido por el sistema: {wof}; unión: {union}");

        let mirar = |v: &[Entrada]| -> Result<()> {
            let de = |n: &str| buscar(v, &en(n)).map(|i| &v[i]).with_context(|| format!("no sale {n}"));
            let (uno, otro) = (de("grande ñ.bin")?, de("otro nombre.bin")?);
            ensure!((uno.logico, otro.logico) == (3_000_000, 3_000_000), "grande: {} y {}", uno.logico, otro.logico);
            ensure!((uno.marcas ^ otro.marcas) & ENLACE != 0 && uno.bytes.min(otro.bytes) == 0, "el enlace duro cuenta dos veces");
            let (bytes, dice) = (uno.bytes.max(otro.bytes), ocupa(&en("grande ñ.bin")));
            ensure!((dice..dice + (2 << 20)).contains(&bytes), "grande: {bytes}, y Windows dice {dice}");
            let hace = (ahora.as_secs() as i64 - uno.fecha as i64).abs();
            ensure!(hace < 600, "la fecha se va {hace} s");
            let e = de("pequeño.txt")?;
            ensure!((e.logico, e.bytes) == (100, 0), "pequeño: {} y {}", e.logico, e.bytes);
            let e = de("con flujo.bin")?;
            ensure!(e.logico == 10_000 && (510_000..600_000).contains(&e.bytes), "con flujo: {} y {}", e.logico, e.bytes);
            let e = de("comprimido.txt")?;
            ensure!(e.logico == 2_100_000 && (!wof || e.bytes > 0 && e.bytes < 1_000_000), "comprimido: {} y {}", e.logico, e.bytes);
            ensure!(!union || de("union")?.marcas & (CARPETA | ENLACE) == CARPETA | ENLACE, "la unión no sale como enlace");
            Ok(())
        };
        // Windows escribe la $MFT cuando le parece, aunque el archivo ya esté en el disco.
        let mut v = Vec::new();
        let mut falta = Ok(());
        for vuelta in 1..=15 {
            let t = std::time::Instant::now();
            v = leer_ya(&mut Crudo::nuevo(abrir().unwrap(), 4096)).unwrap();
            falta = mirar(&v);
            println!("vuelta {vuelta}: {} entradas en {:?}; {falta:?}", v.len(), t.elapsed());
            if falta.is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
        falta.unwrap();
        comprobar(&v);

        // Lo que sigue solo informa: el disco está vivo y no tiene por qué cuadrar justo.
        let i = v.iter().position(|e| e.logico == 1_234_567 && e.marcas & CARPETA == 0);
        println!("borrado pero abierto: {:?}", i.map(|i| (ruta(&v, i), v[i].bytes)));
        let (mut total, mut libre) = (0, 0);
        unsafe { GetDiskFreeSpaceExW(ancho(Path::new(&format!("{unidad}\\"))).as_ptr(), std::ptr::null_mut(), &mut total, &mut libre) };
        println!("ocupado según Windows: {} MB; sumado: {} MB", (total - libre) >> 20, v.iter().map(|e| e.bytes).sum::<u64>() >> 20);
        drop(abierto);
        println!("raras: {:?}", v.iter().enumerate().filter(|(_, e)| e.marcas & RARO != 0).map(|(i, _)| ruta(&v, i)).take(20).collect::<Vec<_>>());
        let sistema = Path::new(&format!(r"{unidad}\Windows\System32")).canonicalize();
        if let Some((sistema, d)) = sistema.ok().and_then(|s| buscar(&v, &s).map(|d| (s, d))) {
            let (mut bien, mut mal) = (0, vec![]);
            for (n, i) in hijos(&v, d) {
                let (e, p) = (&v[i], sistema.join(n));
                if e.marcas & (CARPETA | ENLACE) == 0 && p.is_file() {
                    // En la ficha no ocupa; Windows, ahí, da el tamaño.
                    if e.bytes == ocupa(&p).next_multiple_of(4096) || e.bytes == 0 && e.logico < 1024 {
                        bien += 1;
                    } else {
                        mal.push((n.to_string(), e.bytes, e.logico, ocupa(&p)));
                    }
                }
            }
            println!("System32: {bien} iguales, {} distintos: {:?}", mal.len(), &mal[..mal.len().min(10)]);
        }
    }
}
