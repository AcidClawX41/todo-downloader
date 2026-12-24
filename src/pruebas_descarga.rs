//! Servidores que se portan mal, de verdad y locales: lo que hace una descarga
//! cuando le mienten, le cortan o la mandan a otro sitio.

use super::*;
use pruebas_reanudar::spec;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::atomic::AtomicUsize;

pub struct Pide {
    /// La cabecera entera, en minúsculas.
    cab: String,
    rango: Option<(usize, Option<usize>)>,
    /// Cuántas van con esta, desde cero.
    num: usize,
}

/// Un servidor que contesta lo que diga `f`. Devuelve su dirección, sin barra.
pub fn servir(f: impl Fn(Pide, &mut TcpStream) + Send + Sync + 'static) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let f = Arc::new(f);
    std::thread::spawn(move || {
        for (num, s) in l.incoming().flatten().enumerate() {
            let f = f.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut cab = String::new();
                while r.read_line(&mut cab).unwrap_or(0) > 0 && !cab.ends_with("\r\n\r\n") {}
                if cab.is_empty() {
                    return;
                }
                let cab = cab.to_ascii_lowercase();
                let rango = cab.lines().find_map(|l| l.strip_prefix("range: bytes=")).map(|v| {
                    let (i, f) = v.trim().split_once('-').unwrap();
                    (i.parse().unwrap(), f.parse().ok())
                });
                f(Pide { cab, rango, num }, &mut { s });
            });
        }
    });
    base
}

/// Como un servidor normal. `sello` va de ETag; `hasta` corta la conexión ahí.
fn dar(s: &mut TcpStream, p: &Pide, datos: &[u8], sello: &str, hasta: usize) {
    let n = datos.len();
    let (cab, cuerpo): (String, &[u8]) = match p.rango {
        Some((i, _)) if i >= n => (format!("416 X\r\nContent-Range: bytes */{n}"), &[]),
        Some((i, f)) => {
            let f = f.unwrap_or(n - 1).min(n - 1);
            (format!("206 X\r\nContent-Range: bytes {i}-{f}/{n}"), &datos[i..=f])
        }
        None => ("200 OK".into(), datos),
    };
    let _ = write!(s, "HTTP/1.1 {cab}\r\nContent-Length: {}\r\nETag: \"{sello}\"\r\nConnection: close\r\n\r\n", cuerpo.len());
    let _ = s.write_all(&cuerpo[..cuerpo.len().min(hasta)]);
}

fn datos(n: usize, semilla: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u32).wrapping_mul(2654435761).rotate_left(9) as u8 ^ semilla).collect()
}

struct Caso(PathBuf);

impl Caso {
    fn nuevo(nombre: &str) -> Self {
        let d = std::env::temp_dir().join(format!("td-descarga-{nombre}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Caso(d)
    }
}

impl Drop for Caso {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn cliente() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

/// Insiste, como la cola, hasta que acabe o se rinda.
async fn insistir(sp: &DlSpec, veces: usize) -> Result<Vec<u8>, String> {
    let (tx, _rx) = unbounded_channel();
    let mut e = String::new();
    for _ in 0..veces {
        match try_http(&cliente(), sp, &tx).await {
            Ok(HttpOutcome::Done) => return Ok(std::fs::read(&sp.path).unwrap()),
            Ok(HttpOutcome::Expired(c)) => e = format!("HTTP {c}"),
            Ok(HttpOutcome::Cancelled) => e = "en pausa".into(),
            Err(x) => e = x.to_string(),
        }
    }
    Err(e)
}

/// La descarga entera, con sus reintentos y sus esperas. Devuelve cómo acaba.
async fn hasta_el_final(sp: DlSpec) -> Status {
    let (tx, mut rx) = unbounded_channel();
    // Con sus propios huecos: los de la cola son uno para todas las pruebas.
    let turno = control::Turnos::nuevo(1).pedir(sp.orden.clone());
    tokio::spawn(download_task(cliente(), sp, Some(turno), tx, None, None, None));
    let mut fin = Status::Queued;
    while let Some(ev) = rx.recv().await {
        if let Ev::Status(_, s) = ev {
            fin = s;
        }
    }
    fin
}

/// El token de Hugging Face y las cookies son de quien se los pidió, no del CDN
/// al que redirige. Por una conexión lo hace el propio cliente HTTP; por trozos
/// se pide directamente la dirección final.
#[tokio::test(flavor = "multi_thread")]
async fn las_credenciales_no_siguen_a_otro_servidor() {
    let c = Caso::nuevo("credenciales");
    let d = Arc::new(datos(17 << 20, 1));
    let vistas = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (d2, v2) = (d.clone(), vistas.clone());
    let cdn = servir(move |p, s| {
        v2.lock().unwrap().push(p.cab.clone());
        dar(s, &p, &d2, "a", usize::MAX);
    });
    let pedidas = Arc::new(AtomicUsize::new(0));
    let n = pedidas.clone();
    let sitio = servir(move |p, s| {
        if p.cab.contains("authorization: bearer secreto") && p.cab.contains("cookie: a=b") {
            n.fetch_add(1, Ordering::Relaxed);
        }
        let _ = write!(s, "HTTP/1.1 302 X\r\nLocation: {cdn}/firmado\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    });
    for conexiones in [1, 4] {
        let sp = DlSpec { auth: "Bearer secreto".into(), cookie: "a=b".into(), ..spec(&format!("{sitio}/x.zip"), c.0.join("x.zip"), conexiones) };
        assert!(insistir(&sp, 1).await.unwrap() == *d);
    }
    assert!(pedidas.load(Ordering::Relaxed) >= 2, "a quien las pidió sí se le mandan");
    let v = vistas.lock().unwrap();
    assert!(v.len() > 4);
    assert!(!v.iter().any(|c| c.contains("secreto") || c.contains("a=b")), "han llegado al otro servidor");
}

/// Cambian el archivo por otro del mismo tamaño mientras se baja por trozos.
#[tokio::test(flavor = "multi_thread")]
async fn si_lo_cambian_a_mitad_no_se_mezclan_los_dos() {
    let c = Caso::nuevo("cambia");
    let (viejo, nuevo) = (datos(17 << 20, 1), Arc::new(datos(17 << 20, 2)));
    let n2 = nuevo.clone();
    // El sondeo y los cuatro tramos ven el viejo, y se cortan a la mitad.
    let url = servir(move |p, s| match p.num {
        0..=4 => dar(s, &p, &viejo, "a", 2 << 20),
        _ => dar(s, &p, &n2, "b", usize::MAX),
    });
    let sp = spec(&format!("{url}/x.zip"), c.0.join("x.zip"), 4);
    assert!(insistir(&sp, 3).await.unwrap() == *nuevo, "mitades de dos archivos distintos");
}

/// El que solo da un trozo por petición, y el que empieza donde le parece.
#[tokio::test(flavor = "multi_thread")]
async fn un_trozo_que_no_es_el_pedido_no_se_da_por_bueno() {
    let c = Caso::nuevo("trozo");
    let d = Arc::new(datos(3_000_000, 1));
    let d2 = d.clone();
    let corto = servir(move |p, s| {
        let i = p.rango.map_or(0, |r| r.0);
        let f = (i + 999_999).min(d2.len() - 1);
        dar(s, &Pide { rango: Some((i, Some(f))), ..p }, &d2, "a", usize::MAX);
    });
    let d2 = d.clone();
    let desde_cero = servir(move |p, s| {
        let rango = p.rango.map(|_| (0, None));
        dar(s, &Pide { rango, ..p }, &d2, "a", usize::MAX);
    });
    for url in [corto, desde_cero] {
        let sp = spec(&format!("{url}/x.jpg"), c.0.join("x.jpg"), 1);
        let part = c.0.join("x.jpg.part");
        std::fs::write(&part, &d[..1_500_000]).unwrap();
        Origen { total: 3_000_000, etag: "a".into(), ..Default::default() }.guardar(&part).await;
        let r = insistir(&sp, 4).await.unwrap();
        assert!(r == *d, "{} de {}", r.len(), d.len());
        std::fs::remove_file(&sp.path).unwrap();
    }
}

/// Uno que comprime siempre, se lo pidan o no: el `.part` guarda lo descomprimido
/// y el rango que se le pide después cuenta bytes comprimidos.
#[tokio::test(flavor = "multi_thread")]
async fn lo_que_llega_comprimido_no_se_queda_atascado() {
    let c = Caso::nuevo("gzip");
    // Que no se deje comprimir, o el rango quedaría fuera y se empezaría de cero.
    let mut x = 1u64;
    let mut azar = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x as u8
    };
    let d: Vec<u8> = (0..4_000_000).map(|_| azar()).collect();
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(&d).unwrap();
    let z = z.finish().unwrap();
    let pedido = Arc::new(std::sync::Mutex::new(String::new()));
    let p2 = pedido.clone();
    let url = servir(move |p, s| {
        *p2.lock().unwrap() = p.cab.clone();
        let (i, cab) = match p.rango {
            Some((i, _)) if i >= z.len() => (z.len(), format!("416 X\r\nContent-Range: bytes */{}", z.len())),
            Some((i, _)) => (i, format!("206 X\r\nContent-Range: bytes {i}-{}/{}", z.len() - 1, z.len())),
            None => (0, "200 OK".into()),
        };
        let _ = write!(s, "HTTP/1.1 {cab}\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nETag: \"a\"\r\nConnection: close\r\n\r\n", z.len() - i);
        // La primera se corta.
        let _ = s.write_all(&z[i..if p.num == 0 { z.len() / 2 } else { z.len() }]);
    });
    let sp = spec(&format!("{url}/x.jpg"), c.0.join("x.jpg"), 1);
    assert!(insistir(&sp, 4).await.unwrap() == d);
    assert!(pedido.lock().unwrap().contains("accept-encoding: identity"), "se pide sin comprimir");
}

const PAGINA: &str = "\n<!DOCTYPE html><html><body>Your link has expired</body></html>";

fn pagina(s: &mut TcpStream) {
    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{PAGINA}", PAGINA.len());
}

/// «Su enlace ha caducado» con un 200 se guardaba como si fuera el vídeo, y
/// encima se llevaba por delante lo que ya había bajado.
#[tokio::test(flavor = "multi_thread")]
async fn una_pagina_de_error_no_se_guarda_como_el_archivo() {
    let c = Caso::nuevo("pagina");
    let d = datos(3_000_000, 1);
    let url = servir(|_, s| pagina(s));
    let sp = spec(&format!("{url}/x.mp4"), c.0.join("x.mp4"), 1);
    let part = c.0.join("x.mp4.part");
    std::fs::write(&part, &d[..2_000_000]).unwrap();
    Origen { total: 3_000_000, etag: "a".into(), ..Default::default() }.guardar(&part).await;
    assert!(insistir(&sp, 1).await.is_err());
    assert!(!sp.path.exists());
    assert_eq!(std::fs::metadata(&part).unwrap().len(), 2_000_000, "lo que ya había se conserva");

    // Una página que se pide como página sí se guarda...
    let sp = spec(&format!("{url}/x.html"), c.0.join("x.html"), 1);
    assert!(insistir(&sp, 1).await.unwrap() == PAGINA.as_bytes());
    // ...y un archivo mal etiquetado, que es lo que hace PHP si no se le dice nada, también.
    let d2 = d.clone();
    let php = servir(move |_, s| {
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=UTF-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", d2.len());
        let _ = s.write_all(&d2);
    });
    let sp = spec(&format!("{php}/x.png"), c.0.join("x.png"), 1);
    assert!(insistir(&sp, 1).await.unwrap() == d);
}

/// Un 503 que dice cuándo volver. Reintentar antes gasta los tres intentos.
#[tokio::test(flavor = "multi_thread")]
async fn se_espera_lo_que_pide_el_servidor() {
    let c = Caso::nuevo("espera");
    let d = datos(50_000, 1);
    let abre = Instant::now() + Duration::from_secs(5);
    let veces = Arc::new(AtomicUsize::new(0));
    let v2 = veces.clone();
    let url = servir(move |p, s| {
        v2.fetch_add(1, Ordering::Relaxed);
        if Instant::now() < abre {
            let _ = write!(s, "HTTP/1.1 503 X\r\nRetry-After: 3\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        } else {
            dar(s, &p, &d, "a", usize::MAX);
        }
    });
    let fin = hasta_el_final(spec(&format!("{url}/x.jpg"), c.0.join("x.jpg"), 1)).await;
    assert!(fin == Status::Done, "{}", fin.brief());
    assert_eq!(veces.load(Ordering::Relaxed), 3);

    // También con la hora, y sin pasarse.
    let url = servir(|p, s| {
        let v = if p.cab.contains("get /hora") { (chrono::Utc::now() + chrono::Duration::seconds(40)).to_rfc2822().replace("+0000", "GMT") } else { "9999999".into() };
        let _ = write!(s, "HTTP/1.1 429 X\r\nRetry-After: {v}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    });
    for (ruta, bien) in [("hora", 37..=40), ("mucho", 120..=120)] {
        let (tx, _rx) = unbounded_channel();
        let Err(e) = try_http(&cliente(), &spec(&format!("{url}/{ruta}"), c.0.join("y.jpg"), 1), &tx).await else { panic!() };
        let s = Rechazo::espera_tras(&e, Duration::ZERO).as_secs();
        assert!(bien.contains(&s) && e.to_string() == "HTTP 429", "{ruta}: {s}");
    }
}

/// Hay sitios que no dan más de una o dos conexiones a la vez, y contestan 503 a las
/// demás. Los tramos rechazados tienen que esperar a que acabe otro.
#[tokio::test(flavor = "multi_thread")]
async fn con_menos_conexiones_de_las_pedidas_tambien_acaba() {
    let c = Caso::nuevo("dos");
    let d = Arc::new(datos(16 << 20, 1));
    let (d2, dentro, rechazos) = (d.clone(), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let r2 = rechazos.clone();
    let url = servir(move |p, s| {
        if dentro.fetch_add(1, Ordering::SeqCst) >= 1 {
            r2.fetch_add(1, Ordering::Relaxed);
            let _ = write!(s, "HTTP/1.1 503 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        } else if let Some((i, Some(f))) = p.rango {
            let _ = write!(s, "HTTP/1.1 206 X\r\nContent-Range: bytes {i}-{f}/{}\r\nContent-Length: {}\r\nETag: \"a\"\r\nConnection: close\r\n\r\n", d2.len(), f + 1 - i);
            for t in d2[i..=f].chunks(256 << 10) {
                let _ = s.write_all(t);
                std::thread::sleep(Duration::from_millis(400));
            }
        }
        dentro.fetch_sub(1, Ordering::SeqCst);
    });
    let sp = spec(&format!("{url}/x.zip"), c.0.join("x.zip"), 4);
    let ruta = sp.path.clone();
    let fin = hasta_el_final(sp).await;
    assert!(fin == Status::Done, "{}", fin.brief());
    assert!(std::fs::read(ruta).unwrap() == *d);
    let r = rechazos.load(Ordering::Relaxed);
    assert!(r < 50, "sin insistir a lo loco: {r}");
}

/// El `.part` de una descarga por trozos mide lo que el final desde el primer
/// momento: lo que avanza está en su estado.
#[test]
fn por_trozos_tambien_se_ve_que_avanza() {
    let c = Caso::nuevo("avanza");
    let part = c.0.join("x.zip.part");
    let pon = |a: u64, b: u64| std::fs::write(ruta_estado(&part), serializar_estado(1000, &[(0, a, 499), (500, 500 + b, 999)])).unwrap();
    std::fs::write(&part, [0; 1000]).unwrap();
    pon(10, 0);
    let mut i = Intentos::de(&c.0.join("x.zip"));
    for n in 1..20 {
        pon(10 + n, n);
        assert_eq!(i.otro(), Some(1));
    }
    assert_eq!((i.otro(), i.otro()), (Some(2), None));
}

/// Se escribía de medio mega en medio mega: con una línea lenta repartida entre
/// varias conexiones, la fila se quedaba al 0 % y sin velocidad un buen rato.
#[tokio::test(flavor = "multi_thread")]
async fn por_trozos_y_despacio_se_ve_avanzar() {
    let c = Caso::nuevo("despacio");
    let d = datos(17 << 20, 1);
    let url = servir(move |p, s| match p.rango {
        Some((i, Some(f))) if f > i => {
            let _ = write!(s, "HTTP/1.1 206 X\r\nContent-Range: bytes {i}-{f}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", d.len(), f + 1 - i);
            for t in d[i..=f].chunks(10_000) {
                if s.write_all(t).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        _ => dar(s, &p, &d, "a", usize::MAX),
    });
    let sp = spec(&format!("{url}/x.zip"), c.0.join("x.zip"), 4);
    let (tx, mut rx) = unbounded_channel();
    let para = sp.cancel.clone();
    let baja = tokio::spawn(async move { try_http(&cliente(), &sp, &tx).await });
    tokio::time::sleep(Duration::from_secs(3)).await;
    para.store(true, Ordering::Relaxed);
    let _ = baja.await;
    let mut visto = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        if let Ev::Progress(_, hecho, _) = ev {
            visto.push(hecho);
        }
    }
    // El último es el de la pausa, que escribe lo que quedaba.
    visto.dedup();
    assert!(visto.len() > 3 && visto[visto.len() - 2] > 100_000, "{visto:?}");
}

/// Un nombre en japonés, ruso o con emojis cabe en el disco con lo que se le
/// pone detrás mientras se baja. Contaba letras, y el disco cuenta bytes.
#[test]
fn un_nombre_largo_que_no_es_ascii_se_puede_crear() {
    let c = Caso::nuevo("largo");
    for letra in ["a", "ñ", "Я", "漢", "🎬", "👨‍👩‍👧"] {
        let largo = letra.repeat(400);
        for n in [sanitize(&largo, 150), sanitize_conservando_ext(&format!("{largo}.mp4"), 150), sanitize(&largo, 60)] {
            assert!(n.chars().count() <= 150 && n.chars().count() >= 45, "{letra}: {}", n.chars().count());
            let r = c.0.join(format!("{}.part.tdseg.tmp", numerado(&n, 12)));
            std::fs::write(&r, "x").unwrap_or_else(|e| panic!("{letra}: {e}"));
        }
    }
    assert!(sanitize_conservando_ext(&format!("{}.gguf", "漢".repeat(400)), 150).ends_with("漢.gguf"));
}

#[test]
fn los_nombres_que_engañan_o_que_windows_reserva() {
    // «fotoexe.jpg» a la vista, y un programa de verdad.
    assert_eq!(sanitize_conservando_ext("foto\u{202e}gpj.exe", 150), "fotogpj.exe");
    assert_eq!(sanitize("a\u{2066}b\u{7f}\u{85}c", 60), "abc");
    for r in ["CON", "con .txt", "COM1.a.b", "COM¹", "lpt³.log", "CONOUT$"] {
        assert!(sanitize(r, 60).starts_with('_'), "{r}");
    }
    assert_eq!(sanitize("CONTRATO.pdf", 60), "CONTRATO.pdf");
    // Lo que va tras el último punto no siempre es una extensión.
    assert_eq!(sanitize_conservando_ext("¿Qué es esto...?", 150), "¿Qué es esto");
    assert_eq!(sanitize_conservando_ext("a.tar.gz", 150), "a.tar.gz");
}

/// Dos filas con el mismo nombre en la misma carpeta escribían a la vez en el
/// mismo `.part`: salía un archivo hecho de trozos de los dos.
#[test]
fn dos_a_la_vez_no_escriben_en_el_mismo_archivo() {
    let c = Caso::nuevo("dos-nombres");
    let fila = |id: u64, nombre: &str, dir: &str, estado: Status| {
        let mut r = Row::de_fila(cola::Fila {
            id,
            orden: id as i64,
            nombre: nombre.into(),
            url: format!("https://ejemplo.org/{id}"),
            pagina: String::new(),
            autor: String::new(),
            motor: "http".into(),
            bytes: 0,
            bajado: 0,
            estado: cola::Estado::EnCola,
            error: String::new(),
            error_completo: String::new(),
            portada: String::new(),
            cookie: String::new(),
            num_en_post: 0,
            audio: String::new(),
            carpeta: c.0.join(dir).to_string_lossy().into_owned(),
            calidad: String::new(),
            titulo: String::new(),
        })
        .unwrap();
        r.status = estado;
        r
    };
    let de = |r: &Row| r.dir.clone().unwrap();
    let mut filas = vec![
        fila(1, "Foto.jpg", "", Status::Downloading),
        fila(2, "foto.jpg", "", Status::Queued),
        fila(3, "foto.jpg", "otra", Status::Queued),
        fila(4, "foto (2).jpg", "", Status::Paused),
    ];
    // La (2) es de otra fila, y la (3) ya está en la carpeta.
    std::fs::write(c.0.join("foto (3).jpg"), "x").unwrap();
    assert_eq!(nombre_que_choca(&filas, 1, de).as_deref(), Some("foto (4).jpg"));
    assert_eq!(nombre_que_choca(&filas, 2, de), None);
    // Si la otra no está bajando, el archivo es suyo y se sigue por donde iba.
    filas[0].status = Status::Paused;
    assert_eq!(nombre_que_choca(&filas, 1, de), None);
    // La etiqueta de una galería no es un archivo.
    filas[0].status = Status::Waiting;
    filas[1].engine = Engine::GalleryDl;
    assert_eq!(nombre_que_choca(&filas, 1, de), None);
}

/// El mismo enlace en 1080p y en 720p: el segundo se baja como «código (2)» y al
/// acabar también se llama como el vídeo.
#[test]
fn en_otra_calidad_tambien_acaba_con_el_titulo() {
    let c = Caso::nuevo("calidades");
    let sp = DlSpec { entrega: c.0.clone(), ..spec("https://ejemplo.org/v", c.0.clone(), 1) };
    let (tx, mut rx) = unbounded_channel();
    let r = ExecOutcome { ok: true, stderr: String::new(), killed: false, archivos: 0, ext: "mp4".into(), titulo: "Un vídeo".into() };
    for (n, queda) in [("", "Un vídeo.mp4"), (" (2)", "Un vídeo (2).mp4")] {
        let stem = short_hash(&sp.url) + n;
        std::fs::write(c.0.join(format!("{stem}.mp4")), n).unwrap();
        entregar_video(&sp, &c.0, &stem, &stem, &r, &tx);
        assert!(matches!(rx.try_recv(), Ok(Ev::Renamed(_, x)) if x == queda));
        assert_eq!(std::fs::read_to_string(c.0.join(queda)).unwrap(), n);
        let _ = rx.try_recv();
    }
}

/// Un fallo del disco se dice enseguida: esperar a que otro tramo acabe no hace
/// sitio. Aquí el disco es un archivo en memoria sellado, que no deja escribir.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn con_un_fallo_del_disco_no_se_insiste() {
    use std::os::fd::FromRawFd;
    let c = Caso::nuevo("disco");
    let n = 17u64 << 20;
    let d = datos(n as usize, 1);
    let url = servir(move |p, s| dar(s, &p, &d, "a", usize::MAX));
    let sp = spec(&format!("{url}/x.zip"), c.0.join("x.zip"), 4);
    let part = c.0.join("x.zip.part");
    // SAFETY: el nombre acaba en cero y el descriptor es nuevo: lo cierra `File`.
    let fd = unsafe { libc::memfd_create(c"td".as_ptr(), libc::MFD_ALLOW_SEALING) };
    let mem = unsafe { std::fs::File::from_raw_fd(fd) };
    mem.set_len(n).unwrap();
    assert_eq!(unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, libc::F_SEAL_WRITE) }, 0);
    std::os::unix::fs::symlink(format!("/proc/self/fd/{fd}"), &part).unwrap();
    std::fs::write(ruta_estado(&part), serializar_estado(n, &repartir(n, 4))).unwrap();
    let t = Instant::now();
    let e = insistir(&sp, 1).await.unwrap_err();
    assert!(e.contains("(os error 1)"), "{e}");
    assert!(t.elapsed() < Duration::from_secs(4), "{:?}", t.elapsed());
}
