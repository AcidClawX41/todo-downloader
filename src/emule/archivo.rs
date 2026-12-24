//! Un archivo de la red eD2k en el disco: qué trozos hay y cuáles son buenos.
//!
//! La red parte los archivos en PARTES de 9,28 MB, cada una con su huella, y
//! las pide por BLOQUES de 180 KB. Un bloque se apunta al escribirlo; una parte
//! no se da por buena ni se comparte hasta comprobar su huella.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::net::SocketAddrV4;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, Result};
use md4::{Digest, Md4};
use serde::{Deserialize, Serialize};

pub type Hash = [u8; 16];

pub const PARTE: u64 = 9_728_000;
pub const BLOQUE: u64 = 184_320;
/// Bloques de una parte entera. El último es más corto.
const POR_PARTE: usize = PARTE.div_ceil(BLOQUE) as usize;

pub fn en_hex(h: &Hash) -> String {
    h.iter().map(|b| format!("{b:02X}")).collect()
}

/// Lo que se recuerda de una descarga entre un arranque y otro.
#[derive(Serialize, Deserialize, Clone)]
pub struct Ficha {
    pub hash: Hash,
    pub nombre: String,
    pub bytes: u64,
    /// Dónde queda al acabar. Mientras, con `.part` detrás.
    pub ruta: PathBuf,
    pub pausada: bool,
    pub acabada: bool,
    pub subido: u64,
    /// La huella de cada parte. Vacío hasta que alguien las manda.
    hashes: Vec<Hash>,
    buenas: Vec<bool>,
    /// Un bit por bloque.
    bloques: Vec<u8>,
}

/// Un trozo pedido a alguien: su número, dónde empieza y dónde acaba.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Bloque {
    pub n: usize,
    pub ini: u64,
    pub fin: u64,
}

pub struct Archivo {
    pub ficha: Ficha,
    /// Hay algo que apuntar en el disco.
    pub sucia: bool,
    /// Cuántos tienen pedido cada bloque.
    pedidos: HashMap<usize, u32>,
    /// Quién ha puesto algo en cada parte que aún no es buena.
    aportan: HashMap<usize, HashSet<SocketAddrV4>>,
    /// Partes que han salido malas: se le piden enteras a uno solo, y así se
    /// sabe quién las estropea.
    sospechosas: HashMap<usize, Option<SocketAddrV4>>,
    f: Option<Arc<File>>,
}

/// Qué hacer cuando se ha escrito un bloque.
pub struct Comprobar {
    parte: usize,
    debe: Hash,
    f: Arc<File>,
    ini: u64,
    fin: u64,
}

impl Comprobar {
    /// Lee la parte del disco y la compara. Tarda: fuera de los hilos de red.
    pub fn hacer(&self) -> std::io::Result<bool> {
        let mut h = Md4::new();
        let mut b = vec![0; 1 << 20];
        let mut a = self.ini;
        while a < self.fin {
            let n = (self.fin - a).min(b.len() as u64) as usize;
            leer_en(&self.f, &mut b[..n], a)?;
            h.update(&b[..n]);
            a += n as u64;
        }
        let bien = Hash::from(h.finalize()) == self.debe;
        if bien {
            // Que esté en el disco antes de apuntar que lo está.
            self.f.sync_data()?;
        }
        Ok(bien)
    }
}

impl Ficha {
    pub fn nueva(hash: Hash, nombre: &str, bytes: u64, carpeta: &Path) -> Self {
        let mut f = Self {
            hash,
            nombre: nombre.into(),
            bytes,
            ruta: PathBuf::new(),
            pausada: false,
            acabada: false,
            subido: 0,
            hashes: Vec::new(),
            buenas: Vec::new(),
            bloques: Vec::new(),
        };
        f.buenas = vec![false; f.partes()];
        f.bloques = vec![0; (f.partes() * POR_PARTE).div_ceil(8)];
        f.ruta = libre(carpeta, &crate::sanitize(nombre, 150), &HashSet::new());
        f
    }

    /// Otro nombre si el suyo es el de una descarga que aún no ha escrito nada:
    /// mirando solo el disco, dos con el mismo nombre compartirían el `.part`.
    pub fn sin_chocar(mut self, otras: &HashSet<PathBuf>) -> Self {
        if let (true, Some(d)) = (otras.contains(&self.ruta), self.ruta.parent()) {
            self.ruta = libre(d, &crate::sanitize(&self.nombre, 150), otras);
        }
        self
    }

    /// Partes con algo dentro.
    pub fn partes(&self) -> usize {
        self.bytes.div_ceil(PARTE) as usize
    }

    /// Las que cuenta la red: con un tamaño exacto, una más, vacía.
    pub fn partes_de_red(&self) -> usize {
        (self.bytes / PARTE + 1) as usize
    }

    fn limites(&self, parte: usize) -> (u64, u64) {
        let a = parte as u64 * PARTE;
        (a, (a + PARTE).min(self.bytes))
    }

    fn de_parte(&self, parte: usize) -> impl Iterator<Item = Bloque> {
        let (a, z) = self.limites(parte);
        (0..(z - a).div_ceil(BLOQUE)).map(move |i| Bloque {
            n: parte * POR_PARTE + i as usize,
            ini: a + i * BLOQUE,
            fin: (a + (i + 1) * BLOQUE).min(z),
        })
    }

    fn esta(&self, n: usize) -> bool {
        self.bloques[n / 8] & 1 << (n % 8) != 0
    }

    fn poner(&mut self, n: usize, si: bool) {
        let m = 1 << (n % 8);
        if si {
            self.bloques[n / 8] |= m;
        } else {
            self.bloques[n / 8] &= !m;
        }
    }

    pub fn bajado(&self) -> u64 {
        if self.acabada {
            return self.bytes;
        }
        (0..self.partes()).flat_map(|p| self.de_parte(p)).filter(|b| self.esta(b.n)).map(|b| b.fin - b.ini).sum()
    }

    pub fn parte_buena(&self, p: usize) -> bool {
        self.acabada || self.buenas.get(p).copied().unwrap_or(false)
    }

    pub fn hay_algo_bueno(&self) -> bool {
        self.acabada || self.buenas.contains(&true)
    }

    /// Faltan las huellas de las partes: sin ellas no se puede empezar.
    pub fn faltan_hashes(&self) -> bool {
        self.bytes >= PARTE && self.hashes.is_empty()
    }

    pub fn hashes(&self) -> &[Hash] {
        &self.hashes
    }

    fn hash_de(&self, p: usize) -> Option<Hash> {
        if self.bytes < PARTE {
            Some(self.hash)
        } else {
            self.hashes.get(p).copied()
        }
    }

    fn en_curso(&self) -> PathBuf {
        if self.acabada {
            return self.ruta.clone();
        }
        let mut r = self.ruta.clone().into_os_string();
        r.push(".part");
        r.into()
    }

    /// ¿Vale lo leído del disco? Un archivo de datos tocado a mano no debe
    /// poder tirar la aplicación.
    fn coherente(&self) -> bool {
        self.bytes > 0
            && self.buenas.len() == self.partes()
            && self.bloques.len() == (self.partes() * POR_PARTE).div_ceil(8)
            && (self.hashes.is_empty() || self.hashes.len() == self.partes_de_red())
            && self.ruta.file_name().is_some()
    }
}

/// Un nombre que no pise nada de lo que haya.
fn libre(carpeta: &Path, nombre: &str, otras: &HashSet<PathBuf>) -> PathBuf {
    let hay = |r: &Path| otras.contains(r) || r.exists() || PathBuf::from(format!("{}.part", r.display())).exists();
    let r = carpeta.join(nombre);
    if !hay(&r) {
        return r;
    }
    let (t, e) = nombre.rsplit_once('.').map_or((nombre, String::new()), |(t, e)| (t, format!(".{e}")));
    (2..).map(|i| carpeta.join(format!("{t} ({i}){e}"))).find(|r| !hay(r)).unwrap_or(r)
}

impl Archivo {
    pub fn nuevo(ficha: Ficha) -> Self {
        Self {
            ficha,
            sucia: true,
            pedidos: HashMap::new(),
            aportan: HashMap::new(),
            sospechosas: HashMap::new(),
            f: None,
        }
    }

    /// Lo que se dejó a medias. Si su archivo ya no está o se quedó corto, lo
    /// apuntado no vale y se empieza de nuevo.
    pub fn abrir(ruta: &Path) -> Result<Self> {
        let ficha: Ficha = serde_json::from_slice(&std::fs::read(ruta)?)?;
        if !ficha.coherente() {
            bail!("ficha dañada");
        }
        let mut a = Self::nuevo(ficha);
        a.sucia = false;
        if a.ficha.acabada {
            return Ok(a);
        }
        a.mirar_disco();
        Ok(a)
    }

    /// Olvida lo que ya no está en el disco. `false` = no está ni la carpeta, que
    /// puede ser de un disco sin enchufar: no se olvida nada.
    pub fn mirar_disco(&mut self) -> bool {
        self.f = None;
        if self.ficha.acabada {
            return true;
        }
        if self.ficha.bajado() > 0 && self.ficha.ruta.parent().is_some_and(|d| !d.exists()) {
            return false;
        }
        let mide = |r: &Path| std::fs::metadata(r).map(|m| m.len());
        let hay = mide(&self.ficha.en_curso());
        // Se cortó después de quitarle el `.part` y antes de apuntarlo.
        if hay.is_err() && self.todo_bueno() && mide(&self.ficha.ruta).is_ok_and(|n| n == self.ficha.bytes) {
            self.ficha.acabada = true;
            self.sucia = true;
            return true;
        }
        let hay = hay.unwrap_or(0);
        for p in 0..self.ficha.partes() {
            let perdido: Vec<_> = self.ficha.de_parte(p).filter(|b| b.fin > hay && self.ficha.esta(b.n)).collect();
            if !perdido.is_empty() {
                self.ficha.buenas[p] = false;
                perdido.iter().for_each(|b| self.ficha.poner(b.n, false));
                self.sucia = true;
            }
        }
        true
    }

    pub fn guardar(&mut self, ruta: &Path) -> Result<()> {
        let tmp = ruta.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(&self.ficha)?)?;
        std::fs::rename(&tmp, ruta)?;
        self.sucia = false;
        Ok(())
    }

    fn archivo(&mut self) -> std::io::Result<Arc<File>> {
        if let Some(f) = &self.f {
            return Ok(f.clone());
        }
        let r = self.ficha.en_curso();
        let f = if self.ficha.acabada {
            File::open(r)?
        } else {
            if let Some(d) = r.parent() {
                std::fs::create_dir_all(d)?;
            }
            File::options().read(true).write(true).create(true).truncate(false).open(r)?
        };
        Ok(self.f.insert(Arc::new(f)).clone())
    }

    /// Lo cierra hasta que vuelva a hacer falta: abierto, Windows no deja mover su
    /// carpeta ni quitar el disco.
    pub fn soltar(&mut self) {
        self.f = None;
    }

    /// Las huellas de las partes. Solo valen si juntas dan la del archivo.
    pub fn poner_hashes(&mut self, v: Vec<Hash>) -> bool {
        let mut h = Md4::new();
        v.iter().for_each(|x| h.update(x));
        let bien = v.len() == self.ficha.partes_de_red() && Hash::from(h.finalize()) == self.ficha.hash;
        if bien && self.ficha.hashes.is_empty() {
            self.ficha.hashes = v;
            self.sucia = true;
        }
        bien
    }

    /// ¿Tiene algo que falte?
    pub fn interesa(&self, tiene: impl Fn(usize) -> bool) -> bool {
        !self.ficha.acabada && (0..self.ficha.partes()).any(|p| !self.ficha.buenas[p] && tiene(p))
    }

    /// Reserva hasta `n` bloques para pedírselos a `quien`: primero de lo ya
    /// empezado, para tener pronto partes que compartir, y luego de lo que
    /// menos gente tiene, que es lo que puede desaparecer.
    pub fn elegir(
        &mut self,
        quien: SocketAddrV4,
        tiene: impl Fn(usize) -> bool,
        cuantos_la_tienen: &[u32],
        n: usize,
        ya: &[Bloque],
    ) -> Vec<Bloque> {
        let mut partes: Vec<usize> = (0..self.ficha.partes())
            .filter(|p| !self.ficha.buenas[*p] && tiene(*p))
            .filter(|p| self.sospechosas.get(p).is_none_or(|d| d.is_none_or(|d| d == quien)))
            .collect();
        partes.sort_by_key(|p| {
            let empezada = self.ficha.de_parte(*p).any(|b| self.ficha.esta(b.n) || self.pedidos.contains_key(&b.n));
            (!empezada, cuantos_la_tienen.get(*p).copied().unwrap_or(0), *p)
        });
        let mut v = Vec::new();
        // Si todo lo que falta está ya pedido, se repite: que el final no
        // dependa del más lento.
        for repetir in [false, true] {
            for p in &partes {
                for b in self.ficha.de_parte(*p) {
                    let pedido = self.pedidos.contains_key(&b.n);
                    if v.len() < n && !self.ficha.esta(b.n) && pedido == repetir && !ya.contains(&b) {
                        v.push(b);
                    }
                }
            }
            if !v.is_empty() || !ya.is_empty() {
                break;
            }
        }
        for b in &v {
            *self.pedidos.entry(b.n).or_default() += 1;
            if let Some(d) = self.sospechosas.get_mut(&(b.n / POR_PARTE)) {
                *d = Some(quien);
            }
        }
        v
    }

    pub fn soltar(&mut self, b: Bloque) {
        if let Some(n) = self.pedidos.get_mut(&b.n) {
            *n -= 1;
            if *n == 0 {
                self.pedidos.remove(&b.n);
            }
        }
    }

    /// Se ha ido. Una parte sospechosa a medias se tira: de otro, entera.
    pub fn se_va(&mut self, quien: SocketAddrV4) {
        let suyas: Vec<usize> = self.sospechosas.iter().filter(|(_, d)| **d == Some(quien)).map(|(p, _)| *p).collect();
        for p in suyas {
            self.sospechosas.insert(p, None);
            if !self.ficha.buenas[p] {
                self.vaciar(p);
            }
        }
    }

    fn vaciar(&mut self, p: usize) {
        let v: Vec<_> = self.ficha.de_parte(p).collect();
        v.iter().for_each(|b| self.ficha.poner(b.n, false));
        self.aportan.remove(&p);
        self.sucia = true;
    }

    /// Dónde escribir un bloque que ha llegado, o `None` si ya no hace falta.
    pub fn para_escribir(&mut self, b: Bloque) -> std::io::Result<Option<Arc<File>>> {
        if self.ficha.acabada || self.ficha.esta(b.n) {
            return Ok(None);
        }
        self.archivo().map(Some)
    }

    /// El bloque ya está escrito. Si con él se completa su parte, qué comprobar.
    pub fn escrito(&mut self, b: Bloque, quien: SocketAddrV4) -> Option<Comprobar> {
        if self.ficha.acabada {
            return None;
        }
        let p = b.n / POR_PARTE;
        self.ficha.poner(b.n, true);
        self.aportan.entry(p).or_default().insert(quien);
        self.sucia = true;
        self.por_comprobar(p)
    }

    fn por_comprobar(&mut self, parte: usize) -> Option<Comprobar> {
        if self.ficha.buenas[parte] || !self.ficha.de_parte(parte).all(|b| self.ficha.esta(b.n)) {
            return None;
        }
        let (ini, fin) = self.ficha.limites(parte);
        Some(Comprobar { parte, debe: self.ficha.hash_de(parte)?, f: self.archivo().ok()?, ini, fin })
    }

    /// Lo que se cerró entero pero sin comprobar.
    pub fn pendientes(&mut self) -> Vec<Comprobar> {
        if self.ficha.acabada {
            return Vec::new();
        }
        (0..self.ficha.partes()).filter_map(|p| self.por_comprobar(p)).collect()
    }

    /// Apunta cómo ha salido. Si es mala, devuelve a quién echar: solo si la
    /// puso uno solo.
    pub fn comprobada(&mut self, c: &Comprobar, bien: bool) -> Option<SocketAddrV4> {
        self.sucia = true;
        if bien {
            self.ficha.buenas[c.parte] = true;
            self.aportan.remove(&c.parte);
            self.sospechosas.remove(&c.parte);
            return None;
        }
        let quien = self.aportan.remove(&c.parte).unwrap_or_default();
        self.vaciar(c.parte);
        self.sospechosas.insert(c.parte, None);
        (quien.len() == 1).then(|| quien.into_iter().next()).flatten()
    }

    pub fn todo_bueno(&self) -> bool {
        !self.ficha.acabada && self.ficha.buenas.iter().all(|b| *b)
    }

    /// Le quita el `.part`.
    pub fn acabar(&mut self) -> std::io::Result<()> {
        let de = self.ficha.en_curso();
        // En Windows no se puede cambiar de nombre lo que está abierto.
        self.f = None;
        if self.ficha.ruta.exists() {
            let (d, n) = (self.ficha.ruta.parent(), self.ficha.ruta.file_name());
            if let (Some(d), Some(n)) = (d, n) {
                self.ficha.ruta = libre(d, &n.to_string_lossy(), &HashSet::new());
            }
        }
        std::fs::rename(de, &self.ficha.ruta)?;
        self.ficha.acabada = true;
        self.sucia = true;
        Ok(())
    }

    /// Algo que ha pedido otro, si es de lo que se puede dar.
    pub fn para_leer(&mut self, ini: u64, fin: u64) -> Option<Arc<File>> {
        let vale = ini < fin
            && fin <= self.ficha.bytes
            && fin - ini <= BLOQUE * 3
            && (ini / PARTE..=(fin - 1) / PARTE).all(|p| self.ficha.parte_buena(p as usize));
        vale.then(|| self.archivo().ok()).flatten()
    }

    /// Se quita de la lista. Lo que está a medias se borra siempre: sin su
    /// ficha no sirve para nada.
    pub fn borrar(mut self, tambien_entero: bool) {
        self.f = None;
        if !self.ficha.acabada || tambien_entero {
            let _ = std::fs::remove_file(self.ficha.en_curso());
        }
    }
}

#[cfg(unix)]
pub fn leer_en(f: &File, b: &mut [u8], a: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(f, b, a)
}

#[cfg(unix)]
pub fn escribir_en(f: &File, b: &[u8], a: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(f, b, a)
}

#[cfg(windows)]
pub fn leer_en(f: &File, mut b: &mut [u8], mut a: u64) -> std::io::Result<()> {
    while !b.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_read(f, b, a)?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        b = &mut b[n..];
        a += n as u64;
    }
    Ok(())
}

#[cfg(windows)]
pub fn escribir_en(f: &File, mut b: &[u8], mut a: u64) -> std::io::Result<()> {
    while !b.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_write(f, b, a)?;
        b = &b[n..];
        a += n as u64;
    }
    Ok(())
}

#[cfg(test)]
impl Ficha {
    /// Con todas las partes buenas, y a falta de quitarle el `.part`.
    pub fn sin_acabar(ruta: &Path) -> Self {
        let mut f = Self::entera(ruta);
        f.acabada = false;
        f.buenas.fill(true);
        f.bloques.fill(255);
        f
    }

    /// La de un archivo que ya está entero.
    pub fn entera(ruta: &Path) -> Self {
        let d = std::fs::read(ruta).unwrap();
        let (h, hashes) = huellas(&d);
        let mut f = Self::nueva(h, "x", d.len() as u64, Path::new("/no"));
        f.nombre = ruta.file_name().unwrap().to_string_lossy().into();
        (f.ruta, f.hashes, f.acabada) = (ruta.into(), hashes, true);
        f
    }
}

/// La huella de un archivo y las de sus partes.
#[cfg(test)]
pub fn huellas(d: &[u8]) -> (Hash, Vec<Hash>) {
    let md4 = |d: &[u8]| Hash::from(Md4::digest(d));
    if (d.len() as u64) < PARTE {
        return (md4(d), Vec::new());
    }
    let mut v: Vec<Hash> = d.chunks(PARTE as usize).map(md4).collect();
    if (d.len() as u64).is_multiple_of(PARTE) {
        v.push(md4(&[]));
    }
    (md4(&v.concat()), v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn datos(n: usize) -> Vec<u8> {
        (0..n as u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect()
    }

    fn carpeta(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("td-emule-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn uno(n: u8) -> SocketAddrV4 {
        SocketAddrV4::new([1, 1, 1, n].into(), 4662)
    }

    /// Escribe un bloque y comprueba la parte si toca. A quién echar.
    fn llega(a: &mut Archivo, b: Bloque, d: &[u8], quien: SocketAddrV4) -> Option<SocketAddrV4> {
        let f = a.para_escribir(b).unwrap().unwrap();
        escribir_en(&f, &d[b.ini as usize..b.fin as usize], b.ini).unwrap();
        a.soltar(b);
        let c = a.escrito(b, quien)?;
        let bien = c.hacer().unwrap();
        a.comprobada(&c, bien)
    }

    #[test]
    fn la_huella_es_la_de_la_red() {
        // Las de prueba del propio MD4 (RFC 1320).
        assert_eq!(en_hex(&huellas(b"").0), "31D6CFE0D16AE931B73C59D7E0C089C0");
        assert_eq!(en_hex(&huellas(b"abc").0), "A448017AAF21D8525FC10AE87AA6729D");
        // De tamaño exacto, una parte vacía de más, como eMule.
        let (_, v) = huellas(&datos(PARTE as usize));
        assert_eq!((v.len(), en_hex(&v[1])), (2, "31D6CFE0D16AE931B73C59D7E0C089C0".into()));
    }

    #[test]
    fn se_baja_se_corta_y_sigue_donde_estaba() {
        let d = carpeta("sigue");
        let v = datos(PARTE as usize * 2 + 500_000);
        let (h, partes) = huellas(&v);
        let mut a = Archivo::nuevo(Ficha::nueva(h, "cosa.bin", v.len() as u64, &d));
        assert!(a.ficha.faltan_hashes());
        assert!(!a.poner_hashes(vec![[0; 16]; 3]));
        assert!(a.poner_hashes(partes));
        let todas = |_: usize| true;
        for _ in 0..60 {
            for b in a.elegir(uno(1), todas, &[], 1, &[]) {
                assert_eq!(llega(&mut a, b, &v, uno(1)), None);
            }
        }
        assert!(a.ficha.parte_buena(0) && !a.ficha.parte_buena(1));
        assert!(a.para_leer(0, 1000).is_some() && a.para_leer(PARTE, PARTE + 10).is_none());
        let ficha = d.join("f.json");
        a.guardar(&ficha).unwrap();
        let antes = a.ficha.bajado();
        drop(a);

        let mut a = Archivo::abrir(&ficha).unwrap();
        assert_eq!(a.ficha.bajado(), antes);
        while let Some(b) = a.elegir(uno(1), todas, &[], 1, &[]).first().copied() {
            llega(&mut a, b, &v, uno(1));
        }
        assert!(a.todo_bueno());
        // Mientras tanto ha aparecido otro con el mismo nombre: no se pisa.
        std::fs::write(d.join("cosa.bin"), "mío").unwrap();
        a.acabar().unwrap();
        assert_eq!(std::fs::read(d.join("cosa (2).bin")).unwrap(), v);
        assert_eq!(std::fs::read(d.join("cosa.bin")).unwrap(), "mío".as_bytes());

        // El .part ha desaparecido: lo apuntado no vale.
        let mut a = Archivo::nuevo(Ficha::nueva([1; 16], "otra", 1000, &d));
        a.ficha.poner(0, true);
        a.guardar(&ficha).unwrap();
        assert_eq!(Archivo::abrir(&ficha).unwrap().ficha.bajado(), 0);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn se_descubre_a_quien_manda_basura() {
        let d = carpeta("basura");
        let v = datos(BLOQUE as usize * 4);
        let malo = vec![7; v.len()];
        let mut a = Archivo::nuevo(Ficha::nueva(huellas(&v).0, "x", v.len() as u64, &d));
        // Entre dos no se sabe de quién es la culpa.
        for i in 0..4 {
            let q = uno(1 + i % 2);
            let b = a.elegir(q, |_| true, &[], 1, &[])[0];
            assert_eq!(llega(&mut a, b, if i == 1 { &malo } else { &v }, q), None);
        }
        assert_eq!(a.ficha.bajado(), 0);
        // Ahora, uno solo: el otro no puede meter mano.
        let b = a.elegir(uno(2), |_| true, &[], 1, &[])[0];
        assert!(a.elegir(uno(1), |_| true, &[], 1, &[]).is_empty());
        assert_eq!(llega(&mut a, b, &malo, uno(2)), None);
        // Se va a medias: lo suyo se tira.
        a.se_va(uno(2));
        assert_eq!(a.ficha.bajado(), 0);
        let mut echado = None;
        for b in a.elegir(uno(2), |_| true, &[], 4, &[]) {
            echado = llega(&mut a, b, &malo, uno(2));
        }
        assert_eq!(echado, Some(uno(2)));
        a.se_va(uno(2));
        for b in a.elegir(uno(1), |_| true, &[], 4, &[]) {
            llega(&mut a, b, &v, uno(1));
        }
        assert!(a.todo_bueno());
        // Windows no quita una carpeta con un archivo abierto.
        drop(a);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn primero_lo_empezado_luego_lo_escaso_y_al_final_se_repite() {
        let mut a = Archivo::nuevo(Ficha::nueva([1; 16], "x", PARTE * 3, Path::new("/no")));
        let hay = [5, 1, 5];
        let b = a.elegir(uno(1), |_| true, &hay, 2, &[]);
        assert_eq!(b[0].ini, PARTE);
        // Otro sigue con la misma parte, sin repetir bloques.
        let c = a.elegir(uno(2), |_| true, &hay, 1, &[]);
        assert_eq!(c[0].ini, PARTE + 2 * BLOQUE);
        // Quien solo tiene la última, de la última.
        assert_eq!(a.elegir(uno(3), |p| p == 2, &hay, 1, &[])[0].ini, PARTE * 2);
        let mut a = Archivo::nuevo(Ficha::nueva([1; 16], "x", 1000, Path::new("/no")));
        let b = a.elegir(uno(1), |_| true, &[], 3, &[]);
        assert_eq!(b.len(), 1);
        assert_eq!(a.elegir(uno(1), |_| true, &[], 3, &b), []);
        assert_eq!(a.elegir(uno(2), |_| true, &[], 3, &[]), b);
    }
}
