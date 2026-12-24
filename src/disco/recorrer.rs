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
    /// Los archivos que pueden tener varios nombres y ya se han contado, y dónde.
    vistos: std::collections::HashMap<(u64, u64), u32>,
}

/// `None` si se ha parado. Falla si no se puede leer ni la primera.
pub fn recorrer(raiz: &Path, avance: &Avance) -> std::io::Result<Option<Vec<Entrada>>> {
    std::fs::read_dir(raiz)?;
    #[cfg(unix)]
    let dev = {
        use std::os::unix::fs::MetadataExt;
        // El segundo, si en un Mac se mira el disco entero (ver `ya_sale`).
        [std::fs::metadata(raiz)?.dev(), u64::from(cfg!(target_os = "macos") && raiz == Path::new("/"))]
    };
    // En NTFS cada archivo tiene su número; en los demás no es de fiar.
    #[cfg(windows)]
    let dev = [u64::from(unidades().iter().any(|u| u.sistema == "NTFS" && raiz.starts_with(&u.ruta))), 0];
    let comun = Mutex::new(Comun {
        entradas: vec![Entrada { marcas: CARPETA, ..Default::default() }],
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
fn carpeta(n: u32, ruta: &Path, dev: [u64; 2], comun: &Mutex<Comun>, avance: &Avance) -> Vec<(u32, PathBuf)> {
    let mut v = Vec::new();
    #[cfg_attr(windows, allow(unused_mut))]
    let mut cerrada;
    #[cfg(windows)]
    match lista_ampliada(ruta).or_else(|_| lista_corriente(ruta)) {
        Ok((l, entera)) => {
            cerrada = !entera;
            v.extend(l.into_iter().map(|f| una(f, n, ruta, dev[0] == 1)));
        }
        Err(_) => cerrada = true,
    }
    #[cfg(unix)]
    match std::fs::read_dir(ruta) {
        Ok(l) => {
            cerrada = false;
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
    for (mut e, entrar, ino) in v {
        if let Some(i) = ino {
            let aqui = c.entradas.len() as u32;
            let primero = *c.vistos.entry(i).or_insert(aqui);
            if primero != aqui {
                // Windows solo pone al día el nombre por el que se escribió: vale
                // el que diga más.
                let p = &mut c.entradas[primero as usize];
                p.bytes = p.bytes.max(e.bytes);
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

/// macOS tiene los datos en otro volumen, y sus carpetas (`/Users`,
/// `/Applications`…) salen en su sitio y otra vez donde está montado, con el mismo
/// número. Aquí cuentan las primeras; de lo segundo, solo lo que no está en otra parte.
#[cfg(unix)]
fn ya_sale(ruta: &Path, m: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(r) = ruta.strip_prefix("/System/Volumes/Data") else { return false };
    !r.as_os_str().is_empty() && std::fs::symlink_metadata(Path::new("/").join(r)).is_ok_and(|x| (x.dev(), x.ino()) == (m.dev(), m.ino()))
}

type Una = (Entrada, bool, Option<(u64, u64)>);

/// El nombre, y si se ha podido leer tal cual.
#[cfg(unix)]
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
fn una(e: &std::fs::DirEntry, padre: u32, dev: [u64; 2]) -> Option<Una> {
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
    let repe = dev[1] == 1 && m.is_dir() && ya_sale(&e.path(), &m);
    if repe {
        marcas |= ENLACE;
    }
    let mismo = m.dev() == dev[0] && !repe;
    let bytes = if mismo { m.blocks() * 512 } else { 0 };
    let ino = (m.is_file() && m.nlink() > 1).then(|| (m.dev(), m.ino()));
    let entrar = m.is_dir() && mismo && raro == 0;
    Some((Entrada { padre, nombre, bytes, logico: if m.is_file() { m.len() } else { 0 }, marcas, fecha: fecha(&m) }, entrar, ino))
}

/// Lo que dice Windows de un archivo en la lista de su carpeta.
#[cfg(windows)]
struct Ficha {
    nombre: std::ffi::OsString,
    atributos: u32,
    /// Enlace o unión: lleva a otro sitio.
    enlace: bool,
    mide: u64,
    /// Lo reservado en el disco, si la lista lo dice.
    ocupa: Option<u64>,
    fecha: u32,
    id: u64,
}

#[cfg(windows)]
fn una(f: Ficha, padre: u32, carpeta: &Path, ids: bool) -> Una {
    let a = f.atributos;
    let es_carpeta = a & 0x10 != 0 && !f.enlace;
    let ruta = || carpeta.join(&f.nombre);
    // OFFLINE, RECALL_ON_OPEN y RECALL_ON_DATA_ACCESS: está en la nube. Abrir
    // esas carpetas haría que se bajara su lista.
    let nube = a & (0x1000 | 0x4_0000 | 0x40_0000) != 0;
    let bytes = if f.enlace || a & 0x10 != 0 {
        0
    // Disperso, comprimido o con algo especial: la lista no siempre lo tiene al día.
    } else if nube || a & (0x200 | 0x800 | 0x400) != 0 {
        ocupa(&ruta()).or(f.ocupa).unwrap_or(if nube { 0 } else { f.mide })
    } else {
        // Uno corriente ocupa lo que mide, a trozos de 4 KB; lo más pequeño cabe en
        // el índice.
        let entero = if f.mide <= 700 { 0 } else { f.mide.div_ceil(4096) * 4096 };
        match f.ocupa {
            // Dice menos: lo tiene comprimido Windows por su cuenta (CompactOS), que
            // no lo marca y aquí da una cifra que no vale. Hay que preguntarlo. Los
            // pequeños son muchos y la diferencia, poca.
            Some(o) if o < entero && f.mide > 16 << 10 => ocupa(&ruta()).unwrap_or(entero),
            Some(o) => o.max(entero),
            None => entero,
        }
    };
    let entrar = es_carpeta && a & 0x4_0000 == 0;
    let id = (ids && f.id != 0 && a & 0x10 == 0 && !f.enlace).then_some((0, f.id));
    let (nombre, raro) = match f.nombre.into_string() {
        Ok(s) => (s, 0),
        Err(o) => (o.to_string_lossy().into_owned(), RARO),
    };
    let mut marcas = raro;
    for (si, marca) in [(a & 2 != 0, OCULTO), (a & 4 != 0, SISTEMA), (f.enlace, ENLACE), (es_carpeta, CARPETA), (nube && bytes == 0, EN_LA_NUBE)] {
        if si {
            marcas |= marca;
        }
    }
    let logico = if a & 0x10 != 0 { 0 } else { f.mide };
    (Entrada { padre, nombre, bytes, logico, marcas, fecha: f.fecha }, entrar && raro == 0, id)
}

/// La lista ampliada de una carpeta: con lo que ocupa cada archivo y su número en
/// el disco, de una vez y sin abrir ninguno. `Err` = no se puede abrir, o ese
/// disco no la da (algunos de red). El `bool` es si ha llegado entera.
#[cfg(windows)]
fn lista_ampliada(ruta: &Path) -> std::io::Result<(Vec<Ficha>, bool)> {
    use std::os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{FileIdBothDirectoryInfo, FileIdBothDirectoryRestartInfo, GetFileInformationByHandleEx, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY};
    const ES_ENLACE: u32 = 0x2000_0000; // en la etiqueta: «lleva a otro nombre»
    let d = std::fs::OpenOptions::new().access_mode(FILE_LIST_DIRECTORY).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(larga(ruta))?;
    // De ocho en ocho bytes, que es como Windows alinea cada ficha.
    let mut buf = vec![0u64; 8 << 10];
    let largo = buf.len() * 8;
    let mut v = Vec::new();
    let mut clase = FileIdBothDirectoryRestartInfo;
    loop {
        // SAFETY: el identificador vive mientras viva `d`, y el tamaño es el de `buf`.
        if unsafe { GetFileInformationByHandleEx(d.as_raw_handle() as _, clase, buf.as_mut_ptr().cast(), largo as u32) } == 0 {
            let e = std::io::Error::last_os_error();
            return match e.raw_os_error() {
                Some(18) => Ok((v, true)), // no hay más
                Some(2) if v.is_empty() => Ok((v, true)), // la raíz de un disco vacío
                _ if clase == FileIdBothDirectoryRestartInfo => Err(e),
                _ => Ok((v, false)),
            };
        }
        clase = FileIdBothDirectoryInfo;
        let mut en = 0usize;
        loop {
            let letras = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
            if en % 8 != 0 || en + std::mem::size_of::<FILE_ID_BOTH_DIR_INFO>() > largo {
                return Ok((v, false));
            }
            // SAFETY: se acaba de comprobar que cabe entera y que está alineada.
            let f = unsafe { &*buf.as_ptr().cast::<u8>().add(en).cast::<FILE_ID_BOTH_DIR_INFO>() };
            let n = f.FileNameLength as usize;
            if en + letras + n > largo {
                return Ok((v, false));
            }
            // SAFETY: las letras van detrás de la ficha, y también caben.
            let nombre = std::ffi::OsString::from_wide(unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>().add(en + letras).cast::<u16>(), n / 2) });
            if nombre != "." && nombre != ".." {
                v.push(Ficha {
                    nombre,
                    atributos: f.FileAttributes,
                    // Con la marca 0x400, ahí va la etiqueta de lo especial que tiene.
                    enlace: f.FileAttributes & 0x400 != 0 && f.EaSize & ES_ENLACE != 0,
                    mide: f.EndOfFile.max(0) as u64,
                    ocupa: Some(f.AllocationSize.max(0) as u64),
                    fecha: u32::try_from((f.LastWriteTime / 10_000_000 - 11_644_473_600).max(0)).unwrap_or(u32::MAX),
                    id: f.FileId as u64,
                });
            }
            if f.NextEntryOffset == 0 {
                break;
            }
            en += f.NextEntryOffset as usize;
        }
    }
}

/// La de siempre, para los discos que no dan la otra.
#[cfg(windows)]
fn lista_corriente(ruta: &Path) -> std::io::Result<(Vec<Ficha>, bool)> {
    use std::os::windows::fs::MetadataExt;
    let mut entera = true;
    let mut v = Vec::new();
    for e in std::fs::read_dir(larga(ruta))? {
        let Ok((e, m)) = e.and_then(|e| e.metadata().map(|m| (e, m))) else {
            entera = false;
            continue;
        };
        v.push(Ficha { nombre: e.file_name(), atributos: m.file_attributes(), enlace: m.is_symlink(), mide: m.len(), ocupa: None, fecha: fecha(&m), id: 0 });
    }
    Ok((v, entera))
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
            // Corto: en ext4, uno que lleve a una ruta larga gasta un bloque.
            std::os::unix::fs::symlink(".", d.join("vuelta")).unwrap();
        }
        std::fs::hard_link(d.join(".oculto"), d.join("otro nombre")).unwrap();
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

    /// En un Mac, `/Users` y `/Applications` salen también en el volumen de los datos.
    #[cfg(target_os = "macos")]
    #[test]
    fn el_disco_de_un_mac_sale_con_los_datos_y_una_vez() {
        let av = Avance::default();
        let a = Arbol::montar("/".into(), recorrer(Path::new("/"), &av).unwrap().unwrap());
        let de = |r: &str| a.hijos(0).iter().copied().find(|n| a.nombre(*n) == r).unwrap();
        for n in a.hijos(0) {
            println!("{:>8} MB {}", a.bytes(*n) >> 20, a.nombre(*n));
        }
        let (mide, libre) = espacio(Path::new("/")).unwrap();
        println!("{} MB en total, {} usados, {} sin abrir", a.bytes(0) >> 20, (mide - libre) >> 20, av.cerradas.load(Ordering::Relaxed));
        assert!(a.bytes(de("Users")) > 1 << 20 && a.bytes(de("Applications")) > 1 << 20);
        assert!(a.bytes(0) < mide - libre + (1 << 30), "algo sale dos veces");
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
        // Contra lo que dice Windows de cada uno, abriéndolo.
        #[cfg(windows)]
        {
            let (mut iguales, mut mal, mut de_mas) = (0, Vec::new(), 0i64);
            for i in a.grandes(20_000, |_, _| true) {
                match ocupa(&a.ruta(i)) {
                    Some(b) if b == a.bytes(i) => iguales += 1,
                    Some(b) => {
                        de_mas += a.bytes(i) as i64 - b as i64;
                        mal.push((a.bytes(i), b, a.ruta(i)));
                    }
                    None => {}
                }
            }
            println!("{iguales} iguales, {} distintos ({de_mas} de más): {:#?}", mal.len(), &mal[..mal.len().min(12)]);
        }
        // Y contra el índice entero, carpeta a carpeta: dónde está lo que no suma.
        #[cfg(windows)]
        if let Ok(e) = profundo::leer_indice(&raiz.to_string_lossy()[..2]) {
            let b = Arbol::montar(raiz.clone(), e);
            let hasta = |a: &Arbol, hondo: usize| {
                let mut v = std::collections::HashMap::new();
                let mut porver = vec![(0u32, 0usize)];
                while let Some((n, h)) = porver.pop() {
                    v.insert(a.ruta(n), a.bytes(n) as i64);
                    if h < hondo {
                        porver.extend(a.hijos(n).iter().map(|x| (*x, h + 1)));
                    }
                }
                v
            };
            let (va, vb) = (hasta(&a, 4), hasta(&b, 4));
            let mut dif: Vec<_> = vb.iter().map(|(r, n)| (n - va.get(r).copied().unwrap_or(0), va.contains_key(r), r)).collect();
            dif.sort_by_key(|x| std::cmp::Reverse(x.0.abs()));
            println!("el índice suma {}; lo que falta:", b.bytes(0));
            dif.iter().take(30).for_each(|x| println!("    {x:?}"));
            // Y archivo a archivo.
            let hojas = |a: &Arbol| -> std::collections::HashMap<PathBuf, (u64, u64, bool)> {
                (1..a.total() as u32).filter(|i| !a.marca(*i, CARPETA)).map(|i| (a.ruta(i), (a.bytes(i), a.logico(i), a.marca(i, ENLACE)))).collect()
            };
            let (ha, hb) = (hojas(&a), hojas(&b));
            let nada = (0, 0, false);
            let mut dif: Vec<_> = hb.iter().map(|(r, x)| (*ha.get(r).unwrap_or(&nada), *x, r)).filter(|(a, b, _)| a.0 != b.0).collect();
            let suma = |v: &[_], si: fn(&((u64, u64, bool), (u64, u64, bool), &PathBuf)) -> bool| v.iter().filter(|x| si(x)).fold((0, 0i64), |s, x| (s.0 + 1, s.1 + x.1 .0 as i64 - x.0 .0 as i64));
            println!("de menos {:?}, de más {:?}, no salen {:?}, con otros nombres {:?}", suma(&dif, |x| x.0 .0 < x.1 .0), suma(&dif, |x| x.0 .0 > x.1 .0), suma(&dif, |x| x.0 == (0, 0, false)), suma(&dif, |x| x.0 .2 || x.1 .2));
            dif.sort_by_key(|x| std::cmp::Reverse(x.1 .0 as i64 - x.0 .0 as i64));
            dif.iter().take(25).chain(dif.iter().rev().take(15)).for_each(|x| println!("    {x:?}"));
        }
        for i in a.grandes(10, |_, _| true) {
            println!("  {} {}", a.bytes(i), a.ruta(i).display());
        }
    }
}
