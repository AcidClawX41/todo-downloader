//! Kad: la red de eMule sin servidores. Encuentra a quien no está en ningún
//! servidor conocido, y sigue funcionando si se caen todos.
//!
//! CÓMO SE BUSCA. Cada equipo tiene un número de 128 bits, y lo que se sabe de
//! un archivo lo guardan los equipos con el número más parecido a su huella (o
//! a la de la palabra, al buscar por nombre). Se pregunta a los conocidos quién
//! está más cerca, a esos otra vez, y al llegar se les pregunta por el archivo.
//!
//! SOLO SE PREGUNTA. No se contesta a los demás ni se guarda nada suyo, así que
//! nadie nos anota: cada consulta sale por un puerto nuevo que se cierra al
//! acabar, y no hay que abrir nada en el router.
//!
//! Va por UDP, que no pasa por el proxy: con uno puesto, no se usa.
//!
//! LOS NÚMEROS se guardan aquí con el byte que más pesa delante, como las
//! huellas; en la red van en cuatro trozos, cada uno del revés.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{bail, Result};
use md4::{Digest, Md4};
use tokio::net::UdpSocket;
use tokio::time::{timeout, Instant};

use super::{condiciones, limpiar, publica, Hallazgo, Lector, Nombre, Salida, Tipo, Valor};

/// De dónde salen los primeros conocidos.
pub const LISTA: &str = "https://upd.emule-security.org/nodes.dat";

type Num = [u8; 16];

const KAD: u8 = 0xE4;
const KAD_COMPRIMIDO: u8 = 0xE5;
const QUIEN_ESTA_CERCA: u8 = 0x21;
const ESTOS: u8 = 0x29;
const POR_PALABRA: u8 = 0x33;
const POR_FUENTES: u8 = 0x34;
const HALLADO: u8 = 0x3B;
const LO_TENGO: u8 = 0x44;
const APUNTADO: u8 = 0x4B;

/// Cuántos se recuerdan de una vez para otra.
const MEMORIA: usize = 400;
/// A cuántos de los más cercanos se les pregunta por el archivo.
const CERCANOS: usize = 10;
const A_LA_VEZ: usize = 8;
/// Muchos se han ido sin avisar: no se espera más por cada uno.
const POR_CADA_UNO: Duration = Duration::from_secs(3);
const CAMINO: Duration = Duration::from_secs(20);
const A_LO_SUMO: usize = 150;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Nodo {
    pub num: Num,
    pub a: SocketAddrV4,
}

fn en_la_red(n: &Num) -> Num {
    let mut r = *n;
    r.chunks_mut(4).for_each(<[u8]>::reverse);
    r
}

fn distancia(a: &Num, b: &Num) -> Num {
    std::array::from_fn(|i| a[i] ^ b[i])
}

impl Lector<'_> {
    fn num(&mut self) -> Result<Num> {
        Ok(en_la_red(self.trozo(16)?.try_into()?))
    }

    /// Un equipo, si es de los que hablan la versión actual.
    fn nodo(&mut self) -> Result<Option<Nodo>> {
        let num = self.num()?;
        let ip = Ipv4Addr::from(self.numero(4)? as u32);
        let udp = self.numero(2)? as u16;
        self.trozo(2)?;
        let version = self.numero(1)?;
        // Al 53 no: sería usar a otros para llenar de basura un servidor de nombres.
        Ok((version > 1 && !matches!(udp, 0 | 53)).then_some(Nodo { num, a: SocketAddrV4::new(ip, udp) }))
    }
}

/// Lee un `nodes.dat`, del formato que sea.
pub fn leer_lista(d: &[u8]) -> Result<Vec<Nodo>> {
    let mut l = Lector(d);
    if l.numero(4)? != 0 {
        bail!("nodes.dat demasiado antiguo");
    }
    let version = l.numero(4)?;
    let mut n = l.numero(4)?;
    let de_arranque = version == 3 && n == 1;
    if de_arranque {
        n = l.numero(4)?;
    }
    let mut v = Vec::new();
    for _ in 0..n {
        let x = l.nodo()?;
        if version >= 2 && !de_arranque {
            l.trozo(9)?;
        }
        v.extend(x);
    }
    Ok(v)
}

fn escribir_lista(v: &[Nodo]) -> Vec<u8> {
    let mut b = vec![0; 4];
    b.extend(1u32.to_le_bytes());
    b.extend((v.len() as u32).to_le_bytes());
    for n in v {
        b.extend(en_la_red(&n.num));
        b.extend(u32::from(*n.a.ip()).to_le_bytes());
        b.extend(n.a.port().to_le_bytes());
        b.extend([0, 0, 8]);
    }
    b
}

/// Lo que trae un paquete: la orden y los datos, ya sueltos.
fn abrir(d: &[u8]) -> Option<(u8, Vec<u8>)> {
    match d {
        [KAD, orden, r @ ..] => Some((*orden, r.to_vec())),
        [KAD_COMPRIMIDO, orden, r @ ..] => {
            let mut v = Vec::new();
            flate2::read::ZlibDecoder::new(r).take(1 << 18).read_to_end(&mut v).ok()?;
            Some((*orden, v))
        }
        _ => None,
    }
}

type Etiquetas = Vec<(Nombre, Valor)>;

/// Los resultados de un paquete sobre `destino`. Lo leído antes de un error vale.
fn leer_hallados(d: &[u8], destino: &Num) -> Vec<(Num, Etiquetas)> {
    let mut v = Vec::new();
    let mut l = Lector(d);
    let mut leer = || -> Result<()> {
        l.trozo(16)?;
        if l.num()? != *destino {
            bail!("no es lo que se preguntó");
        }
        for _ in 0..l.numero(2)? {
            let quien = l.num()?;
            let e = (0..l.numero(1)?).map(|_| l.etiqueta()).collect::<Result<_>>()?;
            v.push((quien, e));
        }
        Ok(())
    };
    let _ = leer();
    v
}

fn numero(e: &Etiquetas, cual: u8) -> Option<u64> {
    e.iter().find_map(|(n, v)| match v {
        Valor::Num(x) if *n == Nombre::Num(cual) => Some(*x),
        _ => None,
    })
}

/// Una fuente, si se puede ir a ella. A quien está detrás de un router se llega
/// pidiéndoselo a un tercero, y eso no se hace.
fn fuente(e: &Etiquetas) -> Option<SocketAddrV4> {
    matches!(numero(e, 0xFF)?, 1 | 4).then_some(())?;
    let puerto = u16::try_from(numero(e, 0xFD)?).ok()?;
    Some(SocketAddrV4::new(Ipv4Addr::from(u32::try_from(numero(e, 0xFE)?).ok()?), puerto))
}

fn archivo(hash: Num, e: &Etiquetas) -> Option<Hallazgo> {
    let nombre = e.iter().find_map(|(n, v)| match v {
        Valor::Texto(t) if *n == Nombre::Num(0x01) => Some(limpiar(t)),
        _ => None,
    })?;
    let bytes = numero(e, 0x02)?;
    // Hay quien dice tener millones para salir el primero. Y quien lo publica
    // cuenta a los demás, no a sí mismo: uno hay siempre.
    let fuentes = numero(e, 0x15).filter(|n| *n <= 65_500).unwrap_or(0).max(1) as u32;
    (bytes > 0 && !nombre.is_empty()).then_some(Hallazgo { hash, nombre, bytes, fuentes, completas: 0, sin_saber: fuentes })
}

/// Las palabras por las que se puede preguntar, como las separa la red.
fn palabras(t: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for p in t.split(|c| " ()[]{}<>,._-!?:;\\/\"".contains(c)).filter(|p| p.len() >= 3).map(str::to_lowercase) {
        if !v.contains(&p) {
            v.push(p);
        }
    }
    v
}

struct Candidato {
    n: Nodo,
    lejos: Num,
    preguntado: Option<Instant>,
    contesta: bool,
}

impl Candidato {
    fn perdido(&self) -> bool {
        !self.contesta && self.preguntado.is_some_and(|t| t.elapsed() >= POR_CADA_UNO)
    }
}

pub struct Kad {
    salida: Salida,
    /// Los conocidos, y las veces seguidas que no han contestado.
    nodos: Mutex<HashMap<SocketAddrV4, (Num, u8)>>,
    vivos: Mutex<usize>,
    solo_publicas: bool,
}

impl Kad {
    pub fn nuevo(nodos: Vec<Nodo>, memoria: Option<&Path>, salida: Salida, solo_publicas: bool) -> Self {
        let de_antes = memoria.and_then(|r| leer_lista(&std::fs::read(r).ok()?).ok()).unwrap_or_default();
        let nodos = nodos.into_iter().chain(de_antes).filter(|n| !solo_publicas || publica(*n.a.ip()));
        Self { salida, nodos: Mutex::new(nodos.map(|n| (n.a, (n.num, 0))).collect()), vivos: Mutex::default(), solo_publicas }
    }

    fn n(&self) -> MutexGuard<'_, HashMap<SocketAddrV4, (Num, u8)>> {
        self.nodos.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn vacio(&self) -> bool {
        self.n().is_empty()
    }

    /// Cuántos contestaron la última vez. 0 = no se está en la red.
    pub fn vivos(&self) -> usize {
        self.vivos.lock().map_or(0, |v| *v)
    }

    pub fn guardar(&self, r: &Path) {
        let v: Vec<_> = self.n().iter().map(|(a, (num, _))| Nodo { num: *num, a: *a }).collect();
        if !v.is_empty() {
            let _ = std::fs::write(r, escribir_lista(&v));
        }
    }

    async fn puerto(&self) -> Result<UdpSocket> {
        if self.salida.proxy.is_some() {
            bail!("Kad no pasa por el proxy");
        }
        self.salida.udp().await
    }

    /// Los que contestan de entre los más cercanos a `destino`, por orden.
    async fn cerca(&self, s: &UdpSocket, destino: &Num) -> Vec<Nodo> {
        let mut v: Vec<Candidato> = Vec::new();
        let mut ips = HashSet::new();
        let nuevo = |v: &mut Vec<Candidato>, ips: &mut HashSet<Ipv4Addr>, n: Nodo| {
            // Uno por dirección: si no, un solo equipo podría hacerse pasar por
            // todos los que rodean a un archivo.
            if (!self.solo_publicas || publica(*n.a.ip())) && ips.insert(*n.a.ip()) {
                let lejos = distancia(&n.num, destino);
                let i = v.partition_point(|c| c.lejos < lejos);
                v.insert(i, Candidato { n, lejos, preguntado: None, contesta: false });
            }
        };
        let mut conocidos: Vec<_> = self.n().iter().map(|(a, (num, _))| Nodo { num: *num, a: *a }).collect();
        conocidos.sort_by_key(|n| distancia(&n.num, destino));
        conocidos.into_iter().take(60).for_each(|n| nuevo(&mut v, &mut ips, n));

        let principio = Instant::now();
        let mut b = vec![0; 8 << 10];
        while principio.elapsed() < CAMINO {
            let volando = v.iter().filter(|c| c.preguntado.is_some() && !c.contesta && !c.perdido()).count();
            let hechos = v.iter().filter(|c| c.preguntado.is_some()).count();
            let caben = A_LA_VEZ.saturating_sub(volando).min(A_LO_SUMO.saturating_sub(hechos));
            let mut nuevos = 0;
            let cabeza = v.iter_mut().filter(|c| !c.perdido()).take(CERCANOS + 2);
            for c in cabeza.filter(|c| c.preguntado.is_none()).take(caben) {
                // 11 = que diga hasta once. Lleva su número, para que no conteste
                // otro que ahora tenga esa dirección.
                let mut p = vec![KAD, QUIEN_ESTA_CERCA, 11];
                p.extend(en_la_red(destino));
                p.extend(en_la_red(&c.n.num));
                let _ = s.send_to(&p, c.n.a).await;
                c.preguntado = Some(Instant::now());
                nuevos += 1;
            }
            if volando + nuevos == 0 {
                break;
            }
            let Ok(Ok((n, SocketAddr::V4(de)))) = timeout(Duration::from_millis(200), s.recv_from(&mut b)).await else { continue };
            let Some((ESTOS, d)) = abrir(&b[..n]) else { continue };
            let mut l = Lector(&d);
            if l.num().ok() != Some(*destino) {
                continue;
            }
            let Some(c) = v.iter_mut().find(|c| c.n.a == de && c.preguntado.is_some() && !c.contesta) else { continue };
            c.contesta = true;
            for _ in 0..l.numero(1).unwrap_or(0) {
                match l.nodo() {
                    Ok(Some(n)) => nuevo(&mut v, &mut ips, n),
                    Ok(None) => {}
                    Err(_) => break,
                }
            }
        }
        self.recordar(&v);
        v.into_iter().filter(|c| c.contesta).map(|c| c.n).collect()
    }

    fn recordar(&self, v: &[Candidato]) {
        let vivos = v.iter().filter(|c| c.contesta).count();
        if let Ok(mut x) = self.vivos.lock() {
            *x = vivos;
        }
        // Si no contesta nadie, lo que falla es la conexión de aquí.
        if vivos == 0 {
            return;
        }
        let mut g = self.n();
        for c in v.iter().filter(|c| c.preguntado.is_some()) {
            if c.contesta {
                if g.len() < MEMORIA || g.contains_key(&c.n.a) {
                    g.insert(c.n.a, (c.n.num, 0));
                }
            } else if let Some(x) = g.get_mut(&c.n.a) {
                x.1 += 1;
                if x.1 > 2 {
                    g.remove(&c.n.a);
                }
            }
        }
    }

    /// Va hasta los más cercanos a `destino` y les manda `pregunta`. `llega`
    /// recibe lo que contesta cada uno.
    async fn ir(&self, destino: &Num, orden: u8, pregunta: &[u8], mut llega: impl FnMut(u8, &[u8]) + Send) -> Result<()> {
        let s = self.puerto().await?;
        let v = self.cerca(&s, destino).await;
        if v.is_empty() {
            bail!("no contesta nadie de la red Kad");
        }
        let mut p = vec![KAD, orden];
        p.extend(en_la_red(destino));
        p.extend(pregunta);
        // Los que caen lejos no guardan nada de esto y lo rechazarían.
        let v: Vec<_> = v.iter().filter(|n| !self.solo_publicas || n.num[0] == destino[0]).take(CERCANOS).collect();
        for n in &v {
            let _ = s.send_to(&p, n.a).await;
        }
        let principio = Instant::now();
        let mut b = vec![0; 64 << 10];
        let mut calla = Duration::from_secs(5);
        while principio.elapsed() < Duration::from_secs(12) {
            let Ok(r) = timeout(calla, s.recv_from(&mut b)).await else { break };
            let Ok((n, SocketAddr::V4(de))) = r else { continue };
            if !v.iter().any(|x| x.a == de) {
                continue;
            }
            if let Some((o, d)) = abrir(&b[..n]).filter(|(o, _)| *o != ESTOS) {
                llega(o, &d);
                calla = Duration::from_millis(2500);
            }
        }
        Ok(())
    }

    /// Quién tiene un archivo.
    pub async fn fuentes(&self, hash: &Num, bytes: u64) -> Result<Vec<SocketAddrV4>> {
        let mut p = vec![0, 0];
        p.extend(bytes.to_le_bytes());
        let mut v = HashSet::new();
        self.ir(hash, POR_FUENTES, &p, |o, d| {
            if o == HALLADO {
                v.extend(leer_hallados(d, hash).iter().filter_map(|(_, e)| fuente(e)));
            }
        })
        .await?;
        Ok(v.into_iter().collect())
    }

    /// Los archivos con esas palabras en el nombre.
    pub async fn buscar(&self, texto: &str, tipo: Tipo, min_bytes: u64) -> Result<Vec<Hallazgo>> {
        let mut resto = palabras(texto);
        // Se va a quien guarda UNA palabra, y las otras se le ponen de condición:
        // la más larga suele ser la que menos archivos tiene.
        let Some(i) = (0..resto.len()).max_by_key(|i| resto[*i].len()) else { bail!("palabras demasiado cortas para Kad") };
        let destino = Num::from(Md4::digest(resto.remove(i)));
        let c = condiciones(&resto.join(" "), tipo, min_bytes);
        let mut p = if c.is_empty() { vec![0, 0] } else { vec![0, 0x80] };
        p.extend(c);
        let mut v: HashMap<Num, Hallazgo> = HashMap::new();
        self.ir(&destino, POR_PALABRA, &p, |o, d| {
            if o != HALLADO {
                return;
            }
            for h in leer_hallados(d, &destino).iter().filter_map(|(h, e)| archivo(*h, e)) {
                // Todos cuentan a la misma gente: vale el que más sabe, no la suma.
                match v.get(&h.hash) {
                    Some(ya) if ya.fuentes >= h.fuentes => {}
                    _ => drop(v.insert(h.hash, h)),
                }
            }
        })
        .await?;
        Ok(v.into_values().collect())
    }

    /// Dice que aquí se tiene un archivo. Solo sirve si se nos puede llamar.
    /// Devuelve cuántos lo han apuntado.
    pub async fn anunciar(&self, hash: &Num, bytes: u64, quien: &Num, puerto: u16) -> Result<usize> {
        let mut p = en_la_red(quien).to_vec();
        let grande = bytes > u64::from(u32::MAX);
        p.push(3);
        p.extend([0x09, 1, 0, 0xFF, if grande { 4 } else { 1 }]);
        p.extend([0x08, 1, 0, 0xFD]);
        p.extend(puerto.to_le_bytes());
        p.extend([0x0B, 1, 0, 0x02]);
        p.extend(bytes.to_le_bytes());
        let mut n = 0;
        self.ir(hash, LO_TENGO, &p, |o, d| n += usize::from(o == APUNTADO && Lector(d).num().ok() == Some(*hash))).await?;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodo(primero: u8, ip: [u8; 4]) -> Nodo {
        let mut num = [7; 16];
        num[0] = primero;
        Nodo { num, a: SocketAddrV4::new(ip.into(), 4672) }
    }

    #[test]
    fn la_lista_va_y_vuelve_y_se_leen_las_de_fuera() {
        let v = vec![nodo(1, [80, 1, 2, 3]), nodo(2, [81, 1, 2, 3])];
        let b = escribir_lista(&v);
        assert_eq!(leer_lista(&b).unwrap(), v);
        // La dirección va del revés, y cada cuatro bytes del número también.
        assert_eq!(b[12..16], [7, 7, 7, 1]);
        assert_eq!(b[28..32], [3, 2, 1, 80]);
        // La versión 2 lleva nueve bytes más; la de arranque, otro número delante.
        let mut dos = vec![0, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0];
        b[12..].chunks(25).for_each(|c| dos.extend([c, &[9; 9]].concat()));
        assert_eq!(leer_lista(&dos).unwrap(), v);
        let tres = [&[0, 0, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0], &b[12..]].concat();
        assert_eq!(leer_lista(&tres).unwrap(), v);
        for n in 0..dos.len() {
            assert!(leer_lista(&dos[..n]).is_err(), "{n}");
        }
    }

    #[test]
    fn solo_valen_las_fuentes_a_las_que_se_puede_ir() {
        let f = |tipo, puerto: u64| {
            fuente(&vec![(Nombre::Num(0xFF), Valor::Num(tipo)), (Nombre::Num(0xFE), Valor::Num(0x5101_0203)), (Nombre::Num(0xFD), Valor::Num(puerto))])
        };
        assert_eq!(f(1, 4662), Some("81.1.2.3:4662".parse().unwrap()));
        assert_eq!(f(4, 4662), f(1, 4662));
        assert_eq!((f(3, 4662), f(5, 4662), f(6, 4662), f(1, 70_000)), (None, None, None, None));
    }

    #[test]
    fn de_lo_que_se_encuentra_hay_al_menos_quien_lo_publica() {
        let a = |n| {
            let e = vec![(Nombre::Num(1), Valor::Texto("a.iso".into())), (Nombre::Num(2), Valor::Num(9)), (Nombre::Num(0x15), Valor::Num(n))];
            archivo([1; 16], &e).map(|h| (h.fuentes, h.reparto()))
        };
        assert_eq!((a(0), a(7), a(9_000_000)), (Some((1, None)), Some((7, None)), Some((1, None))));
        assert_eq!(archivo([1; 16], &vec![(Nombre::Num(1), Valor::Texto("a.iso".into()))]), None);
    }

    #[test]
    fn las_palabras_se_separan_como_en_la_red() {
        assert_eq!(palabras("Ubuntu-26.04_LTS (es) ubuntu ñu"), ["ubuntu", "lts", "ñu"]);
        assert!(palabras("a, de").is_empty());
    }

    /// Doce equipos que solo conocen a su vecino: hay que ir de uno en uno. Uno
    /// de ellos se hace pasar por muchos, otro no contesta y otro dice basura.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn se_llega_de_uno_en_uno_hasta_quien_lo_sabe() {
        let destino: Num = [0; 16];
        let ip = |i: u8| [127, 0, 7, i + 1];
        let mut v = Vec::new();
        for i in 0..12u8 {
            let s = UdpSocket::bind(SocketAddrV4::new(ip(i).into(), 0)).await.unwrap();
            let SocketAddr::V4(a) = s.local_addr().unwrap() else { unreachable!() };
            v.push((s, Nodo { num: { let mut n = [0; 16]; n[1] = 200 - i * 10; n }, a }));
        }
        let todos: Vec<Nodo> = v.iter().map(|(_, n)| *n).collect();
        for (i, (s, yo)) in v.into_iter().enumerate() {
            let todos = todos.clone();
            tokio::spawn(async move {
                let mut b = [0; 2000];
                while let Ok((n, de)) = s.recv_from(&mut b).await {
                    let de_quien = &b[2..18];
                    let mut r = match b[1] {
                        _ if i == 3 => vec![KAD, ESTOS, 1, 2, 3],
                        _ if i == 4 => continue,
                        QUIEN_ESTA_CERCA => {
                            assert_eq!((n, &b[19..35]), (35, &en_la_red(&yo.num)[..]));
                            let mut otros: Vec<Nodo> = todos.iter().skip(i + 1).take(3).copied().collect();
                            if i == 0 {
                                // El mismo equipo con veinte números, todos pegados al destino.
                                otros.extend((0..20).map(|k| { let mut n = [0; 16]; n[15] = k; Nodo { num: n, a: SocketAddrV4::new(*yo.a.ip(), 9000 + u16::from(k)) } }));
                            }
                            let mut r = [&[KAD, ESTOS], &b[3..19]].concat();
                            r.push(otros.len() as u8);
                            r.extend(&escribir_lista(&otros)[12..]);
                            r
                        }
                        POR_FUENTES => {
                            assert_eq!(b[18..n], [&[0, 0][..], &5000u64.to_le_bytes()].concat());
                            let mut r = [&en_la_red(&yo.num)[..], de_quien, &[1, 0], &[5; 16], &[3]].concat();
                            r.extend([0x09, 1, 0, 0xFF, 1, 0x08, 1, 0, 0xFD, 0x36, 0x12]);
                            r.extend([0x03, 1, 0, 0xFE, i as u8, 2, 1, 80]);
                            let mut z = flate2::write::ZlibEncoder::new(vec![KAD_COMPRIMIDO, HALLADO], flate2::Compression::fast());
                            std::io::Write::write_all(&mut z, &r).unwrap();
                            z.finish().unwrap()
                        }
                        _ => continue,
                    };
                    let _ = s.send_to(&r, de).await;
                    r.clear();
                }
            });
        }
        let k = Kad::nuevo(vec![todos[0]], None, Salida::default(), false);
        let mut f = k.fuentes(&destino, 5000).await.unwrap();
        f.sort();
        let esperadas: Vec<SocketAddrV4> =
            [0, 1, 2, 5, 6, 7, 8, 9, 10, 11].iter().map(|i| SocketAddrV4::new([80, 1, 2, *i].into(), 0x1236)).collect();
        assert_eq!(f, esperadas);
        assert_eq!((k.vivos(), k.n().len()), (10, 10));

        // Con un proxy no sale nada: se vería la dirección de verdad.
        let k = Kad::nuevo(vec![todos[0]], None, Salida { proxy: Some("socks5h://127.0.0.1:1".into()), ..Default::default() }, false);
        assert!(k.fuentes(&destino, 5000).await.is_err());
        // Y a la red de casa no se va aunque lo diga una lista.
        assert!(Kad::nuevo(todos, None, Salida::default(), true).vacio());
    }

    /// Contra una red de aMule de verdad: `TD_NODOS`, un nodes.dat; `TD_HASH`,
    /// `TD_BYTES` y `TD_PALABRAS`, lo que se busca en ella.
    #[tokio::test]
    #[ignore]
    async fn en_una_red_de_verdad() {
        let v = |n: &str| std::env::var(n).unwrap();
        let k = Kad::nuevo(leer_lista(&std::fs::read(v("TD_NODOS")).unwrap()).unwrap(), None, Salida::default(), true);
        let hash: Num = std::array::from_fn(|i| u8::from_str_radix(&v("TD_HASH")[i * 2..i * 2 + 2], 16).unwrap());
        let bytes = v("TD_BYTES").parse().unwrap();
        println!("fuentes {:?}", k.fuentes(&hash, bytes).await);
        println!("contestan {} · conocidos {}", k.vivos(), k.n().len());
        println!("apuntado por {:?}", k.anunciar(&hash, bytes, &super::super::identidad(), 4999).await);
        println!("fuentes {:?}", k.fuentes(&hash, bytes).await);
        println!("por nombre {:#?}", k.buscar(&v("TD_PALABRAS"), Tipo::Todo, 0).await);
        println!("con otra palabra {:?}", k.buscar(&format!("{} noesta", v("TD_PALABRAS")), Tipo::Todo, 0).await);
    }
}
