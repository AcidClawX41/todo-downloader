//! Reanudar contra un servidor de verdad, local: lo que decide si un `.part`
//! de hace días se continúa o se tira. Un error aquí es un archivo corrupto
//! sin ningún aviso.

use super::*;
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::AtomicUsize;

/// Lo que sirve el servidor. Se puede cambiar en marcha.
#[derive(Clone)]
struct Archivo {
    datos: Vec<u8>,
    etag: &'static str,
    fecha: &'static str,
}

struct Servidor {
    url: String,
    archivo: Arc<std::sync::Mutex<Archivo>>,
    /// Bytes de cuerpo enviados.
    enviados: Arc<AtomicUsize>,
}

fn servir(archivo: Archivo, nombre: &str) -> Servidor {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/{nombre}", l.local_addr().unwrap());
    let archivo = Arc::new(std::sync::Mutex::new(archivo));
    let enviados = Arc::new(AtomicUsize::new(0));
    let (a, e) = (archivo.clone(), enviados.clone());
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let (a, e) = (a.lock().unwrap().clone(), e.clone());
            std::thread::spawn(move || {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut rango = None;
                loop {
                    let mut linea = String::new();
                    if r.read_line(&mut linea).unwrap_or(0) == 0 || linea == "\r\n" {
                        break;
                    }
                    if let Some(v) = linea.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        let (i, f) = v.trim().split_once('-').unwrap();
                        rango = Some((i.parse::<usize>().unwrap(), f.parse::<usize>().ok()));
                    }
                }
                let n = a.datos.len();
                let (cab, cuerpo): (String, &[u8]) = match rango {
                    Some((i, _)) if i >= n => (format!("416 Range Not Satisfiable\r\nContent-Range: bytes */{n}"), &[]),
                    Some((i, f)) => {
                        let f = f.unwrap_or(n - 1).min(n - 1);
                        (format!("206 Partial Content\r\nContent-Range: bytes {i}-{f}/{n}"), &a.datos[i..=f])
                    }
                    None => ("200 OK".into(), &a.datos),
                };
                let mut s = s;
                let _ = write!(
                    s,
                    "HTTP/1.1 {cab}\r\nContent-Length: {}\r\nETag: \"{}\"\r\nLast-Modified: {}\r\nConnection: close\r\n\r\n",
                    cuerpo.len(), a.etag, a.fecha
                );
                for trozo in cuerpo.chunks(64 * 1024) {
                    if s.write_all(trozo).is_err() {
                        return;
                    }
                    e.fetch_add(trozo.len(), Ordering::Relaxed);
                }
            });
        }
    });
    Servidor { url, archivo, enviados }
}

fn datos(n: usize, semilla: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u32).wrapping_mul(2654435761).rotate_left(9) as u8 ^ semilla).collect()
}

const LUNES: &str = "Mon, 14 Dec 2026 10:00:00 GMT";
const MARTES: &str = "Tue, 15 Dec 2026 10:00:00 GMT";

pub fn spec(url: &str, path: PathBuf, conexiones: u8) -> DlSpec {
    DlSpec {
        id: 1,
        url: url.into(),
        page_url: String::new(),
        path,
        entrega: PathBuf::new(),
        calidad: Calidad::default(),
        js: None,
        engine: Engine::Http,
        extra_args: Vec::new(),
        ffmpeg: None,
        prefer_bitrate: false,
        cancel: Arc::new(AtomicBool::new(false)),
        lang: Lang::Es,
        cookie: String::new(),
        auth: String::new(),
        conexiones,
        kemono_preview: false,
        num_en_post: 0,
        audio_url: String::new(),
        orden: Arc::new(AtomicI64::new(0)),
        historial: false,
    }
}

struct Caso {
    dir: PathBuf,
    rt: tokio::runtime::Runtime,
    client: reqwest::Client,
}

impl Caso {
    fn nuevo(nombre: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("td-reanudar-{nombre}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Caso {
            dir,
            rt: tokio::runtime::Runtime::new().unwrap(),
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
        }
    }

    fn part(&self, nombre: &str) -> PathBuf {
        self.dir.join(format!("{nombre}.part"))
    }

    /// Baja y comprueba que lo que queda es `esperado`, y nada más.
    fn baja(&self, s: &Servidor, nombre: &str, conexiones: u8, esperado: &[u8]) {
        let (tx, _rx) = unbounded_channel();
        let sp = spec(&s.url, self.dir.join(nombre), conexiones);
        let r = self.rt.block_on(try_http(&self.client, &sp, &tx)).unwrap();
        assert!(matches!(r, HttpOutcome::Done));
        assert!(std::fs::read(&sp.path).unwrap() == esperado, "el contenido no es el del servidor");
        let restos: Vec<_> = std::fs::read_dir(&self.dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(restos.len(), 1, "sin restos: {restos:?}");
        std::fs::remove_file(&sp.path).unwrap();
    }

    fn deja_a_medias(&self, nombre: &str, trozo: &[u8], origen: Option<Origen>) {
        std::fs::write(self.part(nombre), trozo).unwrap();
        if let Some(o) = origen {
            self.rt.block_on(o.guardar(&self.part(nombre)));
        }
    }
}

impl Drop for Caso {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn origen(total: usize, etag: &str, fecha: &str) -> Origen {
    Origen { total: total as u64, etag: etag.into(), modificado: fecha.into() }
}

#[test]
fn una_conexion_reanuda_solo_el_mismo_archivo() {
    let c = Caso::nuevo("una");
    let (viejo, nuevo) = (datos(3_000_000, 1), datos(3_000_000, 2));
    let s = servir(Archivo { datos: viejo.clone(), etag: "a", fecha: LUNES }, "x.jpg");
    let cuanto = || s.enviados.swap(0, Ordering::Relaxed);

    // El mismo: se pide solo lo que falta.
    c.deja_a_medias("x.jpg", &viejo[..2_000_000], Some(origen(3_000_000, "a", LUNES)));
    c.baja(&s, "x.jpg", 1, &viejo);
    assert_eq!(cuanto(), 1_000_000);

    // Otra máquina del mismo servicio: otra etiqueta, misma fecha.
    c.deja_a_medias("x.jpg", &viejo[..2_000_000], Some(origen(3_000_000, "otra", LUNES)));
    c.baja(&s, "x.jpg", 1, &viejo);
    assert_eq!(cuanto(), 1_000_000);

    // Entero, a falta de cambiarle el nombre: no se baja nada.
    c.deja_a_medias("x.jpg", &viejo, Some(origen(3_000_000, "a", LUNES)));
    c.baja(&s, "x.jpg", 1, &viejo);
    assert_eq!(cuanto(), 0);

    // Del tamaño justo pero sin constancia de qué es: ceros reservados.
    c.deja_a_medias("x.jpg", &vec![0; 3_000_000], None);
    c.baja(&s, "x.jpg", 1, &viejo);

    // El servidor lo ha cambiado por otro DEL MISMO TAMAÑO: se baja entero.
    *s.archivo.lock().unwrap() = Archivo { datos: nuevo.clone(), etag: "b", fecha: MARTES };
    c.deja_a_medias("x.jpg", &viejo[..2_000_000], Some(origen(3_000_000, "a", LUNES)));
    c.baja(&s, "x.jpg", 1, &nuevo);

    // Y pequeño sin apuntar: también.
    c.deja_a_medias("x.jpg", &viejo[..500_000], None);
    c.baja(&s, "x.jpg", 1, &nuevo);
}

#[test]
fn por_trozos_reanuda_solo_el_mismo_archivo() {
    let c = Caso::nuevo("trozos");
    let n = 20 * 1024 * 1024;
    let (viejo, nuevo) = (datos(n, 1), datos(n, 2));
    let s = servir(Archivo { datos: viejo.clone(), etag: "a", fecha: LUNES }, "x.zip");
    let cuanto = || s.enviados.swap(0, Ordering::Relaxed);
    let mitad = n as u64 / 2;
    // Dos tramos, cada uno por la mitad; el resto del `.part`, a ceros.
    let a_medias = || {
        let (m, q) = (n / 2, n / 4);
        let mut p = vec![0u8; n];
        p[..q].copy_from_slice(&viejo[..q]);
        p[m..m + q].copy_from_slice(&viejo[m..m + q]);
        c.deja_a_medias("x.zip", &p, Some(origen(n, "a", LUNES)));
        let q = q as u64;
        let e = serializar_estado(n as u64, &[(0, q, mitad - 1), (mitad, mitad + q, n as u64 - 1)]);
        std::fs::write(ruta_estado(&c.part("x.zip")), e).unwrap();
    };

    c.baja(&s, "x.zip", 4, &viejo);
    cuanto();
    // Aunque ahora el ajuste sea una sola conexión.
    a_medias();
    c.baja(&s, "x.zip", 1, &viejo);
    assert_eq!(cuanto(), n / 2 + 1, "la mitad que falta y el byte del sondeo");

    *s.archivo.lock().unwrap() = Archivo { datos: nuevo.clone(), etag: "b", fecha: MARTES };
    a_medias();
    c.baja(&s, "x.zip", 4, &nuevo);

    // Un estado suelto, sin su `.part`, no puede contaminar la siguiente.
    a_medias();
    std::fs::remove_file(c.part("x.zip")).unwrap();
    c.baja(&s, "x.zip", 1, &nuevo);
}

#[test]
fn la_fila_vuelve_como_estaba_y_lo_que_bajaba_en_pausa() {
    let c = Caso::nuevo("fila");
    let fila = |motor: &str, estado| cola::Fila {
        id: 9,
        orden: -3,
        nombre: "foto (2).jpg".into(),
        url: "https://ejemplo.org/a".into(),
        pagina: "https://ejemplo.org/p".into(),
        autor: "Ñ".into(),
        motor: motor.into(),
        bytes: 5,
        bajado: 2,
        estado,
        error: String::new(),
        error_completo: String::new(),
        portada: "https://ejemplo.org/m".into(),
        cookie: "accountToken=x".into(),
        num_en_post: 4,
        audio: String::new(),
        carpeta: c.dir.to_string_lossy().into_owned(),
        calidad: "mp3".into(),
        titulo: String::new(),
    };
    for e in [Engine::Http, Engine::YtDlp, Engine::GalleryDl, Engine::FileHost, Engine::Cyberdrop, Engine::Mega] {
        let f = fila(e.clave(), cola::Estado::EnMarcha);
        let r = Row::de_fila(f.clone()).unwrap();
        assert!(r.engine == e && r.status == Status::Paused);
        // Cerrar con ella en marcha la deja en marcha; en pausa, en pausa.
        assert_eq!(r.a_fila(true), Some(f.clone()));
        assert_eq!(r.a_fila(false), Some(cola::Fila { estado: cola::Estado::Pausada, ..f }));
    }
    assert!(Row::de_fila(fila("motor del futuro", cola::Estado::EnCola)).is_none());

    // Terminó de bajar y no dio tiempo a apuntarlo.
    std::fs::write(c.dir.join("foto (2).jpg"), "12345").unwrap();
    let r = Row::de_fila(fila("http", cola::Estado::EnMarcha)).unwrap();
    assert!(r.status == Status::Done && r.a_fila(false).is_none());
    // Con su `.part` al lado, no: se está volviendo a bajar.
    std::fs::write(c.part("foto (2).jpg"), "1").unwrap();
    assert!(Row::de_fila(fila("http", cola::Estado::EnMarcha)).unwrap().status == Status::Paused);
}

#[test]
fn un_fallo_del_disco_no_se_confunde_con_uno_de_red() {
    let lleno = if cfg!(windows) { 112 } else { 28 };
    assert!(fallo_de_carpeta(&std::io::Error::from_raw_os_error(lleno).to_string()).is_some_and(|s| s.contains("disco") || s.contains("disk")));
    assert!(fallo_de_carpeta("error sending request (os error 104)").is_none());
    assert!(fallo_de_carpeta("tcp connect error (os error 10054)").is_none());
    assert!(fallo_de_carpeta("HTTP 503").is_none());
}
