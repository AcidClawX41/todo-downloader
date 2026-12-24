//! El control de la cola: quién va antes, entre qué horas, y qué se ha bajado
//! ya. Lo que se ve de esto está en `control_ui.rs`.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

// ---------------------------------------------------------------- turnos

/// Los huecos de descarga. Un semáforo atiende por orden de llegada, y «esta
/// primero» pide justo lo contrario.
pub struct Turnos(Mutex<Sala>);

struct Sala {
    /// Negativo: se ha bajado el número de descargas con más en marcha.
    libres: isize,
    aforo: usize,
    /// Con su orden compartido: moverse en la lista vale mientras se espera.
    esperan: Vec<(Arc<AtomicI64>, oneshot::Sender<Hueco>)>,
}

pub type Turno = oneshot::Receiver<Hueco>;

/// Los de la cola de descargas.
pub fn cola() -> &'static Arc<Turnos> {
    static C: OnceLock<Arc<Turnos>> = OnceLock::new();
    C.get_or_init(|| Turnos::nuevo(1))
}

/// Un hueco ocupado. Al soltarlo, pasa el siguiente.
pub struct Hueco(Arc<Turnos>);

impl Drop for Hueco {
    fn drop(&mut self) {
        let t = self.0.clone();
        let mut s = t.sala();
        s.libres += 1;
        t.repartir(&mut s);
    }
}

impl Turnos {
    pub fn nuevo(aforo: usize) -> Arc<Self> {
        Arc::new(Self(Mutex::new(Sala { libres: aforo as isize, aforo, esperan: Vec::new() })))
    }

    fn sala(&self) -> MutexGuard<'_, Sala> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn repartir(self: &Arc<Self>, s: &mut Sala) {
        while s.libres > 0 {
            let Some(i) = (0..s.esperan.len()).min_by_key(|i| s.esperan[*i].0.load(Ordering::Relaxed)) else { return };
            let (_, tx) = s.esperan.swap_remove(i);
            match tx.send(Hueco(self.clone())) {
                Ok(()) => s.libres -= 1,
                // Ya no esperaba. Soltarlo aquí volvería a entrar en la sala,
                // que está cerrada con llave; y no se ha llegado a gastar.
                Err(h) => sin_soltar(h),
            }
        }
    }

    /// Cuántas a la vez. Lo que está en marcha acaba.
    pub fn aforo(self: &Arc<Self>, n: usize) {
        let mut s = self.sala();
        if s.aforo != n {
            s.libres += n as isize - s.aforo as isize;
            s.aforo = n;
            self.repartir(&mut s);
        }
    }

    /// Cuántas van a bajar a la vez con lo que hay ahora.
    pub fn a_la_vez(&self) -> usize {
        let s = self.sala();
        let dentro = usize::try_from(s.aforo as isize - s.libres).unwrap_or(0);
        (dentro + s.esperan.len()).min(s.aforo.max(dentro)).max(1)
    }

    #[cfg(test)]
    pub fn libres(&self) -> isize {
        self.sala().libres
    }

    /// Pasa antes quien tenga el `orden` más bajo.
    pub fn pedir(self: &Arc<Self>, orden: Arc<AtomicI64>) -> Turno {
        let (tx, rx) = oneshot::channel();
        let mut s = self.sala();
        s.esperan.push((orden, tx));
        self.repartir(&mut s);
        rx
    }
}

fn sin_soltar(h: Hueco) {
    // Sin su `drop`, pero sin perder la cuenta de referencias de dentro.
    let h = std::mem::ManuallyDrop::new(h);
    // SAFETY: `h` no se vuelve a usar ni se suelta, así que el `Arc` se saca
    // una sola vez.
    drop(unsafe { std::ptr::read(&h.0) });
}

// --------------------------------------------------------------- horario

/// Entre qué horas se baja. En minutos desde medianoche, hora local.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Horario {
    pub activo: bool,
    pub desde: u16,
    pub hasta: u16,
    /// Fuera de esas horas: 0 = parar; si no, seguir a esta velocidad (KiB/s).
    pub fuera_kbps: u32,
}

impl Default for Horario {
    fn default() -> Self {
        Self { activo: false, desde: 60, hasta: 8 * 60, fuera_kbps: 0 }
    }
}

impl Horario {
    pub fn dentro(&self, ahora: u16) -> bool {
        // Las mismas dos horas es todo el día.
        !self.activo
            || self.desde == self.hasta
            || if self.desde < self.hasta {
                (self.desde..self.hasta).contains(&ahora)
            } else {
                // Pasa por medianoche.
                ahora >= self.desde || ahora < self.hasta
            }
    }
}

pub fn minuto_del_dia() -> u16 {
    use chrono::Timelike;
    (chrono::Local::now().num_seconds_from_midnight() / 60) as u16
}

pub fn hora(m: u16) -> String {
    format!("{:02}:{:02}", m / 60 % 24, m % 60)
}

/// «2:30», «02:30», «2» o «230».
pub fn leer_hora(s: &str) -> Option<u16> {
    let s = s.trim();
    let (h, m) = match s.split_once([':', '.', 'h']) {
        Some((h, m)) => (h, if m.is_empty() { "0" } else { m }),
        None if s.len() > 2 && s.is_ascii() => s.split_at(s.len() - 2),
        None => (s, "0"),
    };
    let (h, m): (u16, u16) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Una velocidad escrita a mano, en KiB/s: «500», «500 KB/s», «2 MB/s», «1,5 mb».
pub fn leer_kib(s: &str) -> Option<f64> {
    let s = s.trim().to_lowercase().replace(',', ".");
    let (n, unidad) = s.split_at(s.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(s.len()));
    let por = match unidad.trim_start().chars().next() {
        Some('m') => 1024.0,
        Some('g') => 1024.0 * 1024.0,
        _ => 1.0,
    };
    Some(n.parse::<f64>().ok()? * por)
}

// ------------------------------------------------------------- historial

/// Lo que ya se ha bajado alguna vez, para avisar de los repetidos.
///
/// NO SE GUARDAN LOS ENLACES: solo una huella de cada uno y el día. Sirve
/// igual para reconocer un enlace, y quien abra el archivo no ve una lista de
/// lo que se ha descargado.
pub struct Historial {
    ruta: PathBuf,
    v: HashMap<[u8; 16], u32>,
}

const FICHA: usize = 20;

fn huella(clave: &str) -> [u8; 16] {
    let mut h = [0; 16];
    h.copy_from_slice(&ring::digest::digest(&ring::digest::SHA256, clave.as_bytes()).as_ref()[..16]);
    h
}

fn hoy() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| (d.as_secs() / 86_400) as u32)
}

impl Historial {
    pub fn abrir(ruta: PathBuf) -> Self {
        let d = std::fs::read(&ruta).unwrap_or_default();
        // Un corte al escribir deja como mucho una ficha a medias al final: se
        // recorta, o descolocaría todas las que vinieran detrás.
        if !d.len().is_multiple_of(FICHA) {
            if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&ruta) {
                let _ = f.set_len((d.len() / FICHA * FICHA) as u64);
            }
        }
        let v = d
            .as_chunks::<FICHA>()
            .0
            .iter()
            .filter_map(|c| Some((c[..16].try_into().ok()?, u32::from_le_bytes(c[16..].try_into().ok()?))))
            .collect();
        Self { ruta, v }
    }

    pub fn cuantos(&self) -> usize {
        self.v.len()
    }

    /// Hace cuántos días se bajó.
    pub fn hace(&self, clave: &str) -> Option<u32> {
        self.v.get(&huella(clave)).map(|d| hoy().saturating_sub(*d))
    }

    pub fn apuntar(&mut self, clave: &str) {
        let h = huella(clave);
        if self.v.insert(h, hoy()) == Some(hoy()) {
            return;
        }
        let mut f = h.to_vec();
        f.extend(hoy().to_le_bytes());
        // Si no se puede escribir, vale para esta sesión: no es para molestar.
        let mut o = std::fs::OpenOptions::new();
        o.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        let _ = o.open(&self.ruta).and_then(|mut a| a.write_all(&f));
    }

    pub fn borrar(&mut self) -> std::io::Result<()> {
        self.v.clear();
        match std::fs::remove_file(&self.ruta) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// Con qué se reconoce un enlace otra vez.
///
/// Los de los CDN (Instagram, TikTok…) llevan una firma que cambia cada vez y
/// salen de un servidor distinto: del mismo archivo solo se repite la ruta.
pub fn clave(url: &str, calidad: &str) -> String {
    let base = red_sin_firma(url).unwrap_or_else(|| url.to_string());
    format!("{base}\n{calidad}")
}

fn red_sin_firma(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url).ok()?;
    u.query()?;
    let ultimo = u.path_segments()?.next_back()?;
    let (tronco, ext) = ultimo.rsplit_once('.')?;
    // Un nombre corto («image.jpg?id=7») puede ser de cualquiera: ahí manda lo
    // que lleva detrás.
    if tronco.len() < 16 || !(2..=4).contains(&ext.len()) {
        return None;
    }
    let h = u.host_str()?;
    let dominio: Vec<&str> = h.rsplit('.').take(2).collect();
    Some(format!("{}{}", dominio.join("."), u.path()))
}

// ------------------------------------------------------------------- zip

/// Descomprime en una carpeta con el nombre del ZIP, junto a él. Devuelve
/// cuántos archivos salen y dónde.
pub fn descomprimir(zip: &Path) -> anyhow::Result<(usize, PathBuf)> {
    // Una bomba: unos KB que se vuelven cientos de GB.
    const RAZON: u64 = 200;
    const SIEMPRE_BIEN: u64 = 1 << 30;
    const ARCHIVOS: usize = 100_000;
    let bytes = std::fs::metadata(zip)?.len();
    let mut a = zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(zip)?))?;
    if a.len() > ARCHIVOS {
        anyhow::bail!(crate::msg_lang("trae demasiados archivos", "it holds too many files"));
    }
    let tope = SIEMPRE_BIEN.max(bytes.saturating_mul(RAZON));
    let padre = zip.parent().unwrap_or(Path::new("."));
    let nombre = zip.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let destino = (1..1000)
        .map(|n| padre.join(if n == 1 { nombre.clone() } else { format!("{nombre} ({n})") }))
        .find(|d| !d.exists())
        .ok_or_else(|| anyhow::anyhow!("nombre"))?;
    std::fs::create_dir_all(&destino)?;
    let r = sacar(&mut a, &destino, tope);
    if r.is_err() {
        // Solo lo de aquí dentro: la carpeta la acaba de crear esta función.
        let _ = std::fs::remove_dir_all(&destino);
    }
    Ok((r?, destino))
}

/// El nombre que trae el ZIP, hecho ruta relativa y con cada parte admisible en
/// Windows. `None` = se sale de la carpeta («../../algo», «C:\\algo», «/algo»).
///
/// No se usa `enclosed_name`: en Windows también da `None` a un nombre con «:» o
/// a un «CON.txt», que no se salen de ningún sitio y aquí solo se limpian.
fn ruta_dentro(nombre: &str) -> Option<PathBuf> {
    let unidad = nombre.as_bytes().get(1) == Some(&b':') && nombre.as_bytes()[0].is_ascii_alphabetic();
    if unidad || nombre.starts_with(['/', '\\']) || nombre.contains('\0') {
        return None;
    }
    let mut partes: Vec<&str> = Vec::new();
    for p in nombre.split(['/', '\\']) {
        match p {
            "" | "." => {}
            ".." => {
                partes.pop()?;
            }
            _ => partes.push(p),
        }
    }
    (!partes.is_empty()).then(|| partes.iter().map(|p| crate::sanitize_conservando_ext(p, 150)).collect())
}

fn sacar<R: std::io::Read + std::io::Seek>(a: &mut zip::ZipArchive<R>, destino: &Path, tope: u64) -> anyhow::Result<usize> {
    use std::io::Read;
    let (mut n, mut van) = (0, 0u64);
    for i in 0..a.len() {
        let mut f = a.by_index(i)?;
        let nombre = f.name().map_or_else(|_| String::from_utf8_lossy(f.name_raw()).into_owned(), |n| n.into_owned());
        let Some(limpia) = ruta_dentro(&nombre) else {
            anyhow::bail!("{}: {nombre}", crate::msg_lang("intenta escribir fuera de su carpeta", "it tries to write outside its folder"));
        };
        // Un enlace simbólico también podría sacar los siguientes de ahí.
        if f.is_symlink() {
            continue;
        }
        let sale = destino.join(limpia);
        if f.is_dir() {
            std::fs::create_dir_all(sale)?;
            continue;
        }
        if let Some(p) = sale.parent() {
            std::fs::create_dir_all(p)?;
        }
        // Se cuenta lo que SALE, no lo que el ZIP dice que saldrá.
        let quedan = tope.saturating_sub(van);
        let mut o = std::fs::File::create(&sale)?;
        let m = std::io::copy(&mut (&mut f).take(quedan + 1), &mut o)?;
        van += m;
        if m > quedan {
            anyhow::bail!(crate::msg_lang("se expande sin medida: parece una bomba ZIP", "it expands without limit: it looks like a ZIP bomb"));
        }
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn carpeta(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("td-control-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn un_nombre_raro_se_limpia_y_uno_que_se_sale_se_rechaza() {
        for malo in ["../a.txt", "a/../../b", "/etc/passwd", "\\\\pc\\c", "C:\\Windows\\a.dll", "c:a", "..\\..\\a", "a\0b", "", "./"] {
            assert_eq!(ruta_dentro(malo), None, "{malo:?}");
        }
        assert_eq!(ruta_dentro("fotos/./x/../a.jpg"), Some(Path::new("fotos").join("a.jpg")));
        assert_eq!(ruta_dentro("fotos\\한국어.jpg"), Some(Path::new("fotos").join("한국어.jpg")));
        for raro in ["Tema 1: intro.txt", "d/CON.txt", "fin. ", "a/b?.png"] {
            let r = ruta_dentro(raro).unwrap_or_else(|| panic!("{raro:?}"));
            let s = r.file_name().unwrap().to_string_lossy().into_owned();
            assert!(!s.contains([':', '?', '*', '"', '<', '>', '|']) && !s.ends_with(['.', ' ']) && s != "CON.txt", "{raro:?} -> {s:?}");
        }
    }

    #[test]
    fn pasa_primero_quien_se_dice() {
        let t = Turnos::nuevo(1);
        let o = |n| Arc::new(AtomicI64::new(n));
        let a = t.pedir(o(1)).try_recv().unwrap();
        let tercero = o(3);
        let (mut b, mut c, mut d) = (t.pedir(o(2)), t.pedir(tercero.clone()), t.pedir(o(4)));
        assert!(b.try_recv().is_err());
        assert_eq!(t.a_la_vez(), 1);
        tercero.store(-5, Ordering::Relaxed);
        drop(a);
        let c1 = c.try_recv().unwrap();
        assert!(b.try_recv().is_err());
        // El que ya no espera no gasta hueco.
        drop(b);
        drop(c1);
        let d1 = d.try_recv().unwrap();
        assert_eq!(t.libres(), 0);
        // Menos sitio con uno dentro: acaba, y no entra nadie de más.
        t.aforo(0);
        drop(d1);
        let mut e = t.pedir(o(5));
        assert!(e.try_recv().is_err());
        t.aforo(2);
        let e1 = e.try_recv().unwrap();
        assert_eq!(t.libres(), 1);
        drop(e1);
        // Concedido y no recogido: vuelve.
        drop(t.pedir(o(6)));
        assert_eq!(t.libres(), 2);
    }

    #[test]
    fn el_horario_pasa_por_medianoche() {
        let h = |d, a| Horario { activo: true, desde: d, hasta: a, fuera_kbps: 0 };
        let noche = h(23 * 60, 7 * 60);
        assert!(noche.dentro(23 * 60) && noche.dentro(0) && noche.dentro(6 * 60 + 59));
        assert!(!noche.dentro(7 * 60) && !noche.dentro(12 * 60));
        let dia = h(9 * 60, 14 * 60);
        assert!(dia.dentro(9 * 60) && !dia.dentro(14 * 60) && !dia.dentro(0));
        assert!(h(60, 60).dentro(500));
        assert!(Horario { activo: false, ..dia }.dentro(0));
        assert_eq!([leer_hora("2:30"), leer_hora("02"), leer_hora("1530"), leer_hora("7h")], [Some(150), Some(120), Some(930), Some(420)]);
        assert_eq!([leer_hora("24:00"), leer_hora("3:60"), leer_hora("ñañ"), leer_hora("")], [None; 4]);
        assert_eq!(hora(150), "02:30");
        assert!(minuto_del_dia() < 1440);
    }

    /// «2 MB/s» se quedaba en 2 KB/s: la cola parecía muerta.
    #[test]
    fn la_velocidad_se_lee_con_su_unidad() {
        for (s, v) in [("500", 500.0), ("500 KB/s", 500.0), ("2 MB/s", 2048.0), ("1,5mb", 1536.0), (" 1 GiB/s", 1048576.0), ("0", 0.0)] {
            assert_eq!(leer_kib(s), Some(v), "{s}");
        }
        assert_eq!([leer_kib("sin límite"), leer_kib(""), leer_kib("mucho 3")], [None; 3]);
    }

    #[test]
    fn el_historial_reconoce_y_no_delata() {
        let d = carpeta("hist");
        let r = d.join("historial.bin");
        let ig = |host: &str, firma: &str| format!("https://{host}/v/t51/461234567890_1234567_n.jpg?stp={firma}");
        let mut h = Historial::abrir(r.clone());
        h.apuntar(&clave(&ig("scontent-mad1-1.cdninstagram.com", "aaa"), ""));
        h.apuntar(&clave("https://youtu.be/abc", "1080-mp4"));
        h.apuntar(&clave("https://youtu.be/abc", "1080-mp4"));
        assert_eq!(std::fs::metadata(&r).unwrap().len(), 40);
        assert!(!String::from_utf8_lossy(&std::fs::read(&r).unwrap()).contains("youtu"));
        // Un corte a media ficha.
        let mut v = std::fs::read(&r).unwrap();
        v.extend([1, 2, 3]);
        std::fs::write(&r, v).unwrap();
        let mut h = Historial::abrir(r.clone());
        assert_eq!(h.cuantos(), 2);
        assert_eq!(h.hace(&clave(&ig("scontent-bcn1-1.cdninstagram.com", "bbb"), "")), Some(0));
        assert_eq!(h.hace(&clave("https://youtu.be/abc", "mp3")), None);
        assert_eq!(h.hace(&clave("https://otra.com/v/t51/461234567890_1234567_n.jpg?a", "")), None);
        assert_ne!(clave("https://a.com/image.jpg?id=1", ""), clave("https://a.com/image.jpg?id=2", ""));
        h.apuntar("otra");
        assert_eq!(Historial::abrir(r.clone()).cuantos(), 3);
        h.borrar().unwrap();
        assert_eq!(Historial::abrir(r).cuantos(), 0);
        let _ = std::fs::remove_dir_all(d);
    }

    fn hacer_zip(r: &Path, v: &[(&str, &[u8])]) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(r).unwrap());
        for (n, d) in v {
            z.start_file(*n, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
            z.write_all(d).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn el_zip_sale_en_su_carpeta_y_nunca_fuera() {
        let d = carpeta("zip");
        let r = d.join("fotos.zip");
        hacer_zip(&r, &[("a/uno.txt", b"1"), ("a/b/dos: .txt", b"22"), ("tres.txt", b"333")]);
        let (n, sale) = descomprimir(&r).unwrap();
        assert_eq!((n, sale.clone()), (3, d.join("fotos")));
        assert_eq!(std::fs::read(sale.join("a/uno.txt")).unwrap(), b"1");
        assert_eq!(descomprimir(&r).unwrap().1, d.join("fotos (2)"));

        let malo = d.join("malo.zip");
        hacer_zip(&malo, &[("bien.txt", b"1"), ("../../fuera.txt", b"x")]);
        assert!(descomprimir(&malo).is_err());
        assert!(!d.join("malo").exists() && !d.join("../fuera.txt").exists());

        // Lo que se expande más de lo permitido se corta y no deja rastro.
        let bomba = d.join("bomba.zip");
        hacer_zip(&bomba, &[("a", &vec![0; 3 << 20])]);
        let mut a = zip::ZipArchive::new(std::fs::File::open(&bomba).unwrap()).unwrap();
        std::fs::create_dir_all(d.join("b")).unwrap();
        assert!(sacar(&mut a, &d.join("b"), 1 << 20).is_err());
        let _ = std::fs::remove_dir_all(d);
    }
}
