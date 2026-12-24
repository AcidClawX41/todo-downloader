//! El escaneo normal: carpeta por carpeta y con varios hilos. No hace falta ser
//! administrador; lo que no se puede abrir se apunta y se dice.

use super::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};

/// Cómo va, para enseñarlo.
#[derive(Default)]
pub struct Avance {
    pub cosas: AtomicU64,
    pub bytes: AtomicU64,
    pub cerradas: AtomicU64,
    pub parar: AtomicBool,
}

struct Pila {
    porver: Vec<(u32, PathBuf)>,
    /// Hilos que están mirando una carpeta: pueden traer más.
    mirando: usize,
}

struct Comun {
    entradas: Vec<Entrada>,
    /// En Linux y macOS, los archivos con varios nombres que ya se han contado.
    #[cfg(unix)]
    vistos: std::collections::HashSet<(u64, u64)>,
}

/// `None` si se ha parado. Falla si no se puede leer ni la primera.
pub fn recorrer(raiz: &Path, avance: &Avance) -> std::io::Result<Option<Vec<Entrada>>> {
    std::fs::read_dir(raiz)?;
    #[cfg(unix)]
    let dev = {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(raiz)?.dev()
    };
    #[cfg(windows)]
    let dev = 0;
    let comun = Mutex::new(Comun {
        entradas: vec![Entrada { marcas: CARPETA, ..Default::default() }],
        #[cfg(unix)]
        vistos: Default::default(),
    });
    let pila = Mutex::new(Pila { porver: vec![(0, raiz.to_path_buf())], mirando: 0 });
    let hay = Condvar::new();
    let hilos = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 12);
    std::thread::scope(|s| {
        for _ in 0..hilos {
            s.spawn(|| loop {
                let mut p = pila.lock().unwrap_or_else(|e| e.into_inner());
                let (n, ruta) = loop {
                    if avance.parar.load(Ordering::Relaxed) {
                        hay.notify_all();
                        return;
                    }
                    if let Some(x) = p.porver.pop() {
                        break x;
                    }
                    if p.mirando == 0 {
                        hay.notify_all();
                        return;
                    }
                    p = hay.wait(p).unwrap_or_else(|e| e.into_inner());
                };
                p.mirando += 1;
                drop(p);
                let mas = carpeta(n, &ruta, dev, &comun, avance);
                let mut p = pila.lock().unwrap_or_else(|e| e.into_inner());
                p.mirando -= 1;
                p.porver.extend(mas);
                hay.notify_all();
            });
        }
    });
    if avance.parar.load(Ordering::Relaxed) {
        return Ok(None);
    }
    Ok(Some(comun.into_inner().unwrap_or_else(|e| e.into_inner()).entradas))
}

/// Mira una carpeta y devuelve las que tiene dentro.
fn carpeta(n: u32, ruta: &Path, dev: u64, comun: &Mutex<Comun>, avance: &Avance) -> Vec<(u32, PathBuf)> {
    let mut v = Vec::new();
    let mut cerrada = false;
    match std::fs::read_dir(larga(ruta)) {
        Ok(l) => {
            for e in l {
                if avance.parar.load(Ordering::Relaxed) {
                    return Vec::new();
                }
                let Ok(e) = e else {
                    cerrada = true;
                    continue;
                };
                if let Some(x) = una(&e, n, dev) {
                    v.push(x);
                }
            }
        }
        Err(_) => cerrada = true,
    }
    let mut c = comun.lock().unwrap_or_else(|e| e.into_inner());
    if cerrada {
        c.entradas[n as usize].marcas |= CERRADA;
        avance.cerradas.fetch_add(1, Ordering::Relaxed);
    }
    avance.cosas.fetch_add(v.len() as u64, Ordering::Relaxed);
    let mut mas = Vec::new();
    let mut suma = 0;
    #[cfg_attr(windows, allow(unused_mut, unused_variables))]
    for (mut e, entrar, ino) in v {
        // En Windows no se sabe sin abrir cada uno: ahí lo hace el escaneo profundo.
        #[cfg(unix)]
        if let Some(i) = ino {
            if !c.vistos.insert(i) {
                e.bytes = 0;
                e.marcas |= ENLACE;
            }
        }
        suma += e.bytes;
        if entrar {
            mas.push((c.entradas.len() as u32, ruta.join(&e.nombre)));
        }
        c.entradas.push(e);
    }
    avance.bytes.fetch_add(suma, Ordering::Relaxed);
    mas
}

type Una = (Entrada, bool, Option<(u64, u64)>);

/// El nombre, y si se ha podido leer tal cual.
fn nombre(e: &std::fs::DirEntry) -> (String, u16) {
    match e.file_name().into_string() {
        Ok(s) => (s, 0),
        Err(o) => (o.to_string_lossy().into_owned(), RARO),
    }
}

fn fecha(m: &std::fs::Metadata) -> u32 {
    let d = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    d.map_or(0, |d| u32::try_from(d.as_secs()).unwrap_or(u32::MAX))
}

#[cfg(unix)]
fn una(e: &std::fs::DirEntry, padre: u32, dev: u64) -> Option<Una> {
    use std::os::unix::fs::MetadataExt;
    let m = e.metadata().ok()?;
    let (nombre, raro) = nombre(e);
    let mut marcas = raro | if nombre.starts_with('.') { OCULTO } else { 0 };
    if m.is_symlink() {
        marcas |= ENLACE;
    } else if m.is_dir() {
        marcas |= CARPETA;
    }
    // Otro disco montado dentro no es de este.
    let mismo = m.dev() == dev;
    let bytes = if mismo { m.blocks() * 512 } else { 0 };
    let ino = (m.is_file() && m.nlink() > 1).then(|| (m.dev(), m.ino()));
    let entrar = m.is_dir() && mismo && raro == 0;
    Some((Entrada { padre, nombre, bytes, logico: if m.is_file() { m.len() } else { 0 }, marcas, fecha: fecha(&m) }, entrar, ino))
}

#[cfg(windows)]
fn una(e: &std::fs::DirEntry, padre: u32, _dev: u64) -> Option<Una> {
    use std::os::windows::fs::MetadataExt;
    // De la propia lista de la carpeta: sin abrir nada, y por eso va rápido.
    let m = e.metadata().ok()?;
    let a = m.file_attributes();
    let (nombre, raro) = nombre(e);
    let mut marcas = raro;
    for (bit, marca) in [(2, OCULTO), (4, SISTEMA)] {
        if a & bit != 0 {
            marcas |= marca;
        }
    }
    let enlace = m.is_symlink();
    if enlace {
        marcas |= ENLACE;
    } else if m.is_dir() {
        marcas |= CARPETA;
    }
    // OFFLINE, RECALL_ON_OPEN y RECALL_ON_DATA_ACCESS: está en la nube. Abrir
    // esas carpetas haría que se bajara su lista.
    let nube = a & (0x1000 | 0x4_0000 | 0x40_0000) != 0;
    // Disperso, comprimido o con algo especial: lo que mide no es lo que ocupa.
    let bytes = if enlace || m.is_dir() {
        0
    } else if nube || a & (0x200 | 0x800 | 0x400) != 0 {
        ocupa(&e.path()).unwrap_or(if nube { 0 } else { m.len() })
    } else {
        // A trozos de 4 KB, que es lo que se reserva. Lo más pequeño cabe en el índice.
        if m.len() <= 700 { 0 } else { m.len().div_ceil(4096) * 4096 }
    };
    if nube && bytes == 0 {
        marcas |= EN_LA_NUBE;
    }
    let entrar = m.is_dir() && !enlace && raro == 0 && a & 0x4_0000 == 0;
    Some((Entrada { padre, nombre, bytes, logico: if m.is_dir() { 0 } else { m.len() }, marcas, fecha: fecha(&m) }, entrar, None))
}

#[cfg(windows)]
fn ocupa(p: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
    let w: Vec<u16> = larga(p).as_os_str().encode_wide().chain([0]).collect();
    let mut alto = 0u32;
    // SAFETY: la ruta acaba en cero y `alto` es nuestro.
    unsafe {
        SetLastError(0);
        let bajo = windows_sys::Win32::Storage::FileSystem::GetCompressedFileSizeW(w.as_ptr(), &mut alto);
        (bajo != u32::MAX || GetLastError() == 0).then_some(u64::from(alto) << 32 | u64::from(bajo))
    }
}

/// La ruta tal cual para Windows, sin el tope de 260 letras y sin que quite los
/// puntos y espacios del final. Donde no hace falta, la misma.
pub fn larga(p: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let s = p.as_os_str().to_string_lossy();
        if s.starts_with(r"\\?\") {
            return p.into();
        }
        if let Some(r) = s.strip_prefix(r"\\") {
            return format!(r"\\?\UNC\{r}").into();
        }
        if s.as_bytes().get(1) == Some(&b':') {
            return format!(r"\\?\{}", s.replace('/', r"\")).into();
        }
    }
    p.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn salen_las_carpetas_hondas_los_ocultos_y_los_enlaces_no_suman() {
        let d = std::env::temp_dir().join(format!("td-disco-{}", std::process::id()));
        let hondo = (0..30).fold(d.clone(), |p, i| p.join(format!("carpeta con un nombre largo {i}")));
        std::fs::create_dir_all(larga(&hondo)).unwrap();
        std::fs::write(larga(&hondo.join("ñandú.bin")), vec![7u8; 300_000]).unwrap();
        std::fs::write(d.join(".oculto"), vec![7u8; 100_000]).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&d, d.join("vuelta")).unwrap();
            std::fs::hard_link(d.join(".oculto"), d.join("otro nombre")).unwrap();
        }
        let av = Avance::default();
        let a = Arbol::montar(d.clone(), recorrer(&d, &av).unwrap().unwrap());
        let g = a.grandes(9, |_, _| true);
        assert_eq!(a.ruta(g[0]), hondo.join("ñandú.bin"));
        assert_eq!(g.len(), 2, "el segundo nombre del mismo archivo no ocupa");
        assert!((400_000..700_000).contains(&a.bytes(0)), "{}", a.bytes(0));
        assert_eq!(av.cerradas.load(Ordering::Relaxed), 0);
        av.parar.store(true, Ordering::Relaxed);
        assert!(recorrer(&d, &av).unwrap().is_none());
        assert!(recorrer(&d.join("no está"), &Avance::default()).is_err());
        std::fs::remove_dir_all(larga(&d)).unwrap();
    }

    /// Una carpeta de verdad, para medir: `TD_MIRAR=/ cargo test disco_de_verdad -- --ignored --nocapture`
    #[test]
    #[ignore = "para medir a mano"]
    fn disco_de_verdad() {
        let raiz = PathBuf::from(std::env::var("TD_MIRAR").unwrap_or_else(|_| if cfg!(windows) { "C:\\".into() } else { "/".into() }));
        let t = std::time::Instant::now();
        let av = Avance::default();
        let e = recorrer(&raiz, &av).unwrap().unwrap();
        let visto = t.elapsed();
        let a = Arbol::montar(raiz.clone(), e);
        println!("{} cosas, {} bytes, {} sin abrir; {visto:?} + {:?} montar; {:?}", a.total(), a.bytes(0), av.cerradas.load(Ordering::Relaxed), t.elapsed() - visto, espacio(&raiz));
        for i in a.grandes(10, |_, _| true) {
            println!("  {} {}", a.bytes(i), a.ruta(i).display());
        }
    }
}
