//! Qué ocupa el disco: se recorre una unidad o una carpeta y sale un árbol con
//! lo que ocupa cada cosa, también lo oculto.
//!
//! Aquí está el árbol. `recorrer` mira carpeta por carpeta, `mft` lee de una
//! vez el índice de un disco NTFS (como administrador), `mapa` lo dibuja y
//! `papelera` decide qué se puede quitar.

pub mod clic_derecho;
pub mod mapa;
// Solo se usa en Windows; en los demás, para sus pruebas.
#[cfg_attr(not(windows), allow(dead_code))]
pub mod mft;
pub mod papelera;
pub mod profundo;
pub mod recorrer;

use std::path::{Path, PathBuf};

pub const CARPETA: u16 = 1;
pub const OCULTO: u16 = 2;
pub const SISTEMA: u16 = 4;
/// Un enlace, u otro nombre del mismo archivo: no ocupa.
pub const ENLACE: u16 = 8;
/// De OneDrive y parecidos, sin nada en el disco.
pub const EN_LA_NUBE: u16 = 16;
/// Con su ruta no se llega a él con seguridad (nombre que no es Unicode, o sin
/// carpeta): se enseña, pero no se puede tocar.
pub const RARO: u16 = 32;
/// No se ha podido mirar dentro.
pub const CERRADA: u16 = 64;

/// Una cosa encontrada, en el orden en que salga.
#[derive(Clone, Debug, Default)]
pub struct Entrada {
    /// Posición de su carpeta en la misma lista. La raíz es la 0.
    pub padre: u32,
    pub nombre: String,
    /// Lo que ocupa en el disco, que no siempre es lo que mide.
    pub bytes: u64,
    pub logico: u64,
    pub marcas: u16,
    /// Segundos Unix de la última modificación.
    pub fecha: u32,
}

struct Nodo {
    nombre: (u32, u16),
    marcas: u16,
    padre: u32,
    /// Trozo de `Arbol::orden` con sus hijos, de mayor a menor.
    hijos: (u32, u32),
    archivos: u32,
    fecha: u32,
    bytes: u64,
    logico: u64,
}

/// El árbol entero. Con dos millones de archivos son unos 150 MB: los nombres
/// van todos juntos y los hijos en una sola lista.
pub struct Arbol {
    pub raiz: PathBuf,
    nodos: Vec<Nodo>,
    nombres: String,
    orden: Vec<u32>,
    /// Sube con cada cambio, para saber si hay que volver a dibujar.
    pub version: u64,
}

impl Arbol {
    pub fn montar(raiz: PathBuf, entradas: Vec<Entrada>) -> Self {
        let n = entradas.len().min(u32::MAX as usize - 1);
        let mut nombres = String::with_capacity(entradas.iter().map(|e| e.nombre.len()).sum());
        let mut nodos = Vec::with_capacity(n.max(1));
        // Los hijos de cada una, contando primero cuántos son.
        let mut cuantos = vec![0u32; n + 1];
        for (i, e) in entradas.into_iter().take(n).enumerate() {
            let padre = if (e.padre as usize) < n && e.padre as usize != i { e.padre } else { 0 };
            if i > 0 {
                cuantos[padre as usize] += 1;
            }
            // Un nombre no pasa de 255 letras, pero que lo que venga mal no parta una.
            let mut l = e.nombre.len().min(60_000);
            while !e.nombre.is_char_boundary(l) {
                l -= 1;
            }
            let ini = nombres.len() as u32;
            nombres.push_str(&e.nombre[..l]);
            nodos.push(Nodo {
                nombre: (ini, l as u16),
                marcas: e.marcas,
                padre,
                hijos: (0, 0),
                archivos: u32::from(e.marcas & CARPETA == 0),
                fecha: e.fecha,
                bytes: e.bytes,
                // El otro nombre de un archivo ya contado no vuelve a sumar.
                logico: if e.marcas & ENLACE != 0 { 0 } else { e.logico },
            });
        }
        if nodos.is_empty() {
            nodos.push(Nodo { nombre: (0, 0), marcas: CARPETA, padre: 0, hijos: (0, 0), archivos: 0, fecha: 0, bytes: 0, logico: 0 });
        }
        let mut suma = 0;
        for (nodo, c) in nodos.iter_mut().zip(&cuantos) {
            nodo.hijos = (suma, 0);
            suma += c;
        }
        let mut orden = vec![0u32; suma as usize];
        for i in 1..nodos.len() {
            let p = nodos[i].padre as usize;
            let h = &mut nodos[p].hijos;
            orden[(h.0 + h.1) as usize] = i as u32;
            h.1 += 1;
        }
        let mut a = Self { raiz, nodos, nombres, orden, version: 0 };
        a.sumar();
        a
    }

    /// Lo de dentro a cada carpeta, de abajo arriba. Lo que forme un círculo
    /// (un índice estropeado) no cuelga de la raíz, y se queda fuera.
    fn sumar(&mut self) {
        let mut visto = Vec::with_capacity(self.nodos.len());
        visto.push(0u32);
        let mut i = 0;
        while let Some(&n) = visto.get(i) {
            visto.extend_from_slice(self.hijos(n));
            i += 1;
        }
        for &n in visto.iter().skip(1).rev() {
            let (b, l, c, p) = {
                let x = &self.nodos[n as usize];
                (x.bytes, x.logico, x.archivos, x.padre as usize)
            };
            let p = &mut self.nodos[p];
            p.bytes = p.bytes.saturating_add(b);
            p.logico = p.logico.saturating_add(l);
            p.archivos = p.archivos.saturating_add(c);
        }
        for n in visto {
            self.ordenar(n);
        }
    }

    fn ordenar(&mut self, n: u32) {
        let (a, b) = self.nodos[n as usize].hijos;
        let nodos = &self.nodos;
        self.orden[a as usize..(a + b) as usize].sort_by_key(|h| std::cmp::Reverse(nodos[*h as usize].bytes));
    }

    pub fn hijos(&self, n: u32) -> &[u32] {
        let (a, b) = self.nodos[n as usize].hijos;
        &self.orden[a as usize..(a + b) as usize]
    }

    pub fn nombre(&self, n: u32) -> &str {
        let (a, l) = self.nodos[n as usize].nombre;
        &self.nombres[a as usize..a as usize + l as usize]
    }

    pub fn bytes(&self, n: u32) -> u64 {
        self.nodos[n as usize].bytes
    }

    pub fn logico(&self, n: u32) -> u64 {
        self.nodos[n as usize].logico
    }

    pub fn archivos(&self, n: u32) -> u32 {
        self.nodos[n as usize].archivos
    }

    pub fn fecha(&self, n: u32) -> u32 {
        self.nodos[n as usize].fecha
    }

    pub fn marca(&self, n: u32, m: u16) -> bool {
        self.nodos[n as usize].marcas & m != 0
    }

    pub fn padre(&self, n: u32) -> Option<u32> {
        (n != 0).then(|| self.nodos[n as usize].padre)
    }

    #[cfg(test)]
    pub fn total(&self) -> usize {
        self.nodos.len()
    }

    /// De `n` a la raíz, empezando por la raíz.
    pub fn cadena(&self, n: u32) -> Vec<u32> {
        let mut v = vec![n];
        while let Some(p) = self.padre(v[v.len() - 1]) {
            v.push(p);
        }
        v.reverse();
        v
    }

    pub fn ruta(&self, n: u32) -> PathBuf {
        self.cadena(n).into_iter().skip(1).fold(self.raiz.clone(), |r, i| r.join(self.nombre(i)))
    }

    /// ¿Está `n` dentro de `de`, o es ella?
    pub fn dentro(&self, n: u32, de: u32) -> bool {
        self.cadena(n).contains(&de)
    }

    /// Los archivos que más ocupan y cumplen `vale`, de mayor a menor.
    pub fn grandes(&self, cuantos: usize, vale: impl Fn(&Self, u32) -> bool) -> Vec<u32> {
        let mut v: Vec<u32> = (1..self.nodos.len() as u32).filter(|&i| !self.marca(i, CARPETA) && self.bytes(i) > 0 && vale(self, i)).collect();
        if v.len() > cuantos {
            v.select_nth_unstable_by_key(cuantos, |i| std::cmp::Reverse(self.bytes(*i)));
            v.truncate(cuantos);
        }
        v.sort_by_key(|i| std::cmp::Reverse(self.bytes(*i)));
        v
    }

    /// Lo que ocupa cada tipo, y cuántos archivos son.
    pub fn por_tipo(&self) -> [(u64, u32); Clase::TODAS.len()] {
        let mut v = [(0, 0); Clase::TODAS.len()];
        for i in 1..self.nodos.len() as u32 {
            if !self.marca(i, CARPETA) {
                let c = &mut v[Clase::de(self.nombre(i)) as usize];
                *c = (c.0 + self.bytes(i), c.1 + 1);
            }
        }
        v
    }

    /// Quita del árbol algo que ya no está en el disco.
    pub fn quitar(&mut self, n: u32) {
        if n == 0 {
            return;
        }
        let (b, l, c) = (self.bytes(n), self.logico(n), self.archivos(n));
        let p = self.nodos[n as usize].padre;
        let (a, k) = self.nodos[p as usize].hijos;
        let trozo = &mut self.orden[a as usize..(a + k) as usize];
        let Some(i) = trozo.iter().position(|x| *x == n) else { return };
        trozo[i..].rotate_left(1);
        self.nodos[p as usize].hijos.1 -= 1;
        // Y lo de dentro deja de contar en los listados por tipo y por tamaño.
        let mut dentro = vec![n];
        while let Some(x) = dentro.pop() {
            dentro.extend_from_slice(self.hijos(x));
            let x = &mut self.nodos[x as usize];
            (x.bytes, x.logico, x.archivos, x.hijos.1) = (0, 0, 0, 0);
        }
        let mut s = Some(p);
        while let Some(x) = s {
            let y = &mut self.nodos[x as usize];
            y.bytes = y.bytes.saturating_sub(b);
            y.logico = y.logico.saturating_sub(l);
            y.archivos = y.archivos.saturating_sub(c);
            s = self.padre(x);
            if let Some(q) = s {
                self.ordenar(q);
            }
        }
        self.version += 1;
    }
}

/// De qué es un archivo, por su extensión.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Clase {
    Video,
    Imagen,
    Disco,
    Comprimido,
    Sonido,
    Programa,
    Documento,
    Otro,
}

impl Clase {
    pub const TODAS: [Self; 8] =
        [Self::Video, Self::Imagen, Self::Disco, Self::Comprimido, Self::Sonido, Self::Programa, Self::Documento, Self::Otro];

    pub fn de(nombre: &str) -> Self {
        let Some((antes, e)) = nombre.rsplit_once('.') else { return Self::Otro };
        if antes.is_empty() || e.len() > 12 {
            return Self::Otro;
        }
        match e.to_ascii_lowercase().as_str() {
            "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "flv" | "m4v" | "ts" | "m2ts" | "mpg" | "mpeg" | "vob" | "bik" | "usm" => Self::Video,
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "heic" | "avif" | "jxl" | "psd" | "svg" | "raw" | "cr2" | "nef" | "arw" | "dng" => Self::Imagen,
            "iso" | "img" | "vhd" | "vhdx" | "vmdk" | "vdi" | "qcow2" | "bin" | "pak" | "ucas" | "utoc" | "vpk" | "wad" | "bsa" | "ba2" | "rpf" | "bundle" | "assets" | "forge" | "big"
            | "dat" | "gguf" | "safetensors" | "ckpt" | "pt" | "onnx" => Self::Disco,
            "zip" | "rar" | "7z" | "gz" | "xz" | "zst" | "bz2" | "tar" | "tgz" | "cab" | "part" | "wim" | "esd" => Self::Comprimido,
            "mp3" | "flac" | "wav" | "ogg" | "opus" | "m4a" | "aac" | "wma" | "aiff" | "ape" | "wem" | "bnk" => Self::Sonido,
            "exe" | "dll" | "sys" | "msi" | "msix" | "appx" | "so" | "dylib" | "deb" | "rpm" | "appimage" | "jar" | "apk" | "lib" | "a" | "o" | "pdb" | "node" | "ocx" => Self::Programa,
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "txt" | "md" | "csv" | "json" | "xml" | "html" | "epub" | "log" | "db" | "sqlite" | "pst" | "ost" => Self::Documento,
            _ => Self::Otro,
        }
    }
}

/// Una unidad del equipo.
#[derive(Clone, Debug, PartialEq)]
pub struct Unidad {
    pub ruta: PathBuf,
    pub nombre: String,
    pub sistema: String,
    pub total: u64,
    pub libre: u64,
}

#[cfg(windows)]
pub fn unidades() -> Vec<Unidad> {
    use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
    // SAFETY: sin parámetros.
    let hay = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| hay & (1 << i) != 0)
        .filter_map(|i| {
            let ruta = format!("{}:\\", (b'A' + i) as char);
            let w: Vec<u16> = ruta.encode_utf16().chain([0]).collect();
            // Extraíble, fijo o en memoria. Los de red y los CD, a mano.
            // SAFETY: la ruta acaba en cero.
            if !matches!(unsafe { GetDriveTypeW(w.as_ptr()) }, 2 | 3 | 6) {
                return None;
            }
            let (mut libre, mut total, mut suyo) = (0u64, 0u64, 0u64);
            let (mut nombre, mut sistema) = ([0u16; 261], [0u16; 64]);
            // SAFETY: todo apunta a memoria nuestra, con su tamaño.
            unsafe {
                if GetDiskFreeSpaceExW(w.as_ptr(), &mut suyo, &mut total, &mut libre) == 0 {
                    return None;
                }
                GetVolumeInformationW(w.as_ptr(), nombre.as_mut_ptr(), 260, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), sistema.as_mut_ptr(), 63);
            }
            let texto = |v: &[u16]| String::from_utf16_lossy(&v[..v.iter().position(|c| *c == 0).unwrap_or(0)]);
            Some(Unidad { ruta: ruta.into(), nombre: texto(&nombre), sistema: texto(&sistema), total, libre })
        })
        .collect()
}

#[cfg(unix)]
pub fn unidades() -> Vec<Unidad> {
    let mut v: Vec<Unidad> = Vec::new();
    for (ruta, sistema) in montajes() {
        let Some((total, libre)) = espacio(&ruta) else { continue };
        let nombre = ruta.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // El mismo disco montado dos veces sale una.
        if total > 0 && !v.iter().any(|u| (u.total, u.libre) == (total, libre)) {
            v.push(Unidad { ruta, nombre, sistema, total, libre });
        }
    }
    v
}

/// Los discos de verdad que hay montados, y dónde.
#[cfg(target_os = "linux")]
pub fn montajes() -> Vec<(PathBuf, String)> {
    let t = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let de_verdad = ["ext2", "ext3", "ext4", "btrfs", "xfs", "f2fs", "zfs", "ntfs", "ntfs3", "fuseblk", "vfat", "exfat", "bcachefs", "overlay"];
    let mut v: Vec<(PathBuf, String)> = t
        .lines()
        .filter_map(|l| {
            let mut c = l.split(' ');
            let (_, r, s) = (c.next()?, c.next()?, c.next()?);
            let r = r.replace("\\040", " ").replace("\\011", "\t").replace("\\134", "\\");
            (de_verdad.contains(&s) && !r.starts_with("/snap/") && !r.starts_with("/boot") && !r.starts_with("/var/lib/docker")).then(|| (PathBuf::from(r), s.to_string()))
        })
        .collect();
    v.sort();
    v
}

#[cfg(all(unix, not(target_os = "linux")))]
pub fn montajes() -> Vec<(PathBuf, String)> {
    let otros = std::fs::read_dir("/Volumes").into_iter().flatten().flatten().map(|e| e.path()).filter(|p| !p.is_symlink());
    std::iter::once(PathBuf::from("/")).chain(otros).map(|p| (p, String::new())).collect()
}

/// Lo que mide y lo que tiene libre el disco de esa carpeta.
#[cfg(unix)]
pub fn espacio(ruta: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let ruta = std::ffi::CString::new(ruta.as_os_str().as_bytes()).ok()?;
    let mut s = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: la ruta acaba en cero y `s` solo se lee si la llamada ha ido bien.
    let s = unsafe { (libc::statvfs(ruta.as_ptr(), s.as_mut_ptr()) == 0).then(|| s.assume_init())? };
    #[allow(clippy::unnecessary_cast, clippy::useless_conversion)] // en macOS son de otro tamaño
    let (t, f, a) = (u64::from(s.f_blocks), u64::from(s.f_bfree), u64::from(s.f_bavail));
    #[allow(clippy::unnecessary_cast)]
    let k = s.f_frsize as u64;
    // Lo reservado para el administrador no cuenta ni como libre ni como usado.
    Some(((t - f + a) * k, a * k))
}

/// Solo para comprobar las cuentas: la interfaz lo toma de `unidades`.
#[cfg(all(windows, test))]
pub fn espacio(ruta: &Path) -> Option<(u64, u64)> {
    let r = ruta.ancestors().last()?;
    unidades().into_iter().find(|u| u.ruta == r).map(|u| (u.total, u.libre))
}

/// ¿Es una unidad entera, y no una carpeta de ella?
pub fn es_unidad(ruta: &Path) -> bool {
    #[cfg(windows)]
    return ruta.parent().is_none();
    #[cfg(unix)]
    return ruta.parent().is_none() || montajes().iter().any(|(m, _)| m == ruta);
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn e(padre: u32, nombre: &str, bytes: u64, marcas: u16) -> Entrada {
        Entrada { padre, nombre: nombre.into(), bytes, logico: bytes, marcas, fecha: 0 }
    }

    fn arbol() -> Arbol {
        // «b» va antes que su carpeta: la MFT no lleva ningún orden.
        Arbol::montar(
            PathBuf::from("/r"),
            vec![e(0, "", 0, CARPETA), e(2, "b.mkv", 50, 0), e(0, "fotos", 5, CARPETA), e(0, "a.iso", 70, OCULTO), e(2, "c.jpg", 60, 0), e(6, "x", 9, CARPETA), e(5, "y", 9, CARPETA)],
        )
    }

    #[test]
    fn cada_carpeta_suma_lo_suyo() {
        let a = arbol();
        assert_eq!((a.bytes(0), a.bytes(2), a.archivos(0)), (185, 115, 3));
        assert_eq!(a.hijos(0), [2, 3]);
        assert_eq!(a.hijos(2), [4, 1]);
        assert_eq!(a.ruta(1), Path::new("/r/fotos/b.mkv"));
        assert_eq!(a.grandes(2, |_, _| true), [3, 4]);
        assert_eq!(a.grandes(9, |a, i| a.marca(i, OCULTO)), [3]);
        assert_eq!(a.por_tipo()[Clase::Video as usize], (50, 1));
        assert!(a.dentro(1, 2) && !a.dentro(3, 2) && a.dentro(3, 0));
    }

    #[test]
    fn al_quitar_algo_se_descuenta_de_arriba() {
        let mut a = arbol();
        a.quitar(4);
        assert_eq!((a.bytes(0), a.bytes(2), a.archivos(0)), (125, 55, 2));
        assert_eq!(a.hijos(0), [3, 2]);
        assert_eq!(a.hijos(2), [1]);
        a.quitar(2);
        assert_eq!((a.bytes(0), a.archivos(0), a.hijos(0)), (70, 1, &[3][..]));
        assert_eq!(a.grandes(9, |_, _| true), [3]);
        a.quitar(2);
        a.quitar(0);
        assert_eq!(a.bytes(0), 70);
    }

    #[test]
    fn hay_alguna_unidad() {
        let u = unidades();
        println!("{u:?}");
        assert!(u.iter().all(|u| u.libre <= u.total));
        assert!(!u.is_empty() && espacio(&u[0].ruta).is_some() && es_unidad(&u[0].ruta));
    }
}
