//! Receptor local estilo "Click'n'Load": un endpoint HTTP mínimo escuchando
//! SOLO en 127.0.0.1 que recibe los enlaces capturados por el script del
//! navegador y los mete directamente en la cola.
//!
//! Seguridad:
//!  - Bind exclusivo a 127.0.0.1 (nunca accesible desde la red).
//!  - Opt-in: se activa desde Ajustes.
//!  - Cuerpo limitado a 8 MiB; solo se aceptan URLs http(s).
//!  - No ejecuta nada de lo recibido: únicamente encola descargas.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const MAX_BODY: usize = 8 * 1024 * 1024;

/// Un enlace recibido del navegador
#[derive(Debug, Clone)]
pub struct Incoming {
    pub url: String,
    pub author: String,
    pub title: String,
    pub page_url: String,
    pub id: String,
    /// URL de la portada (opcional): se usa solo para la miniatura de la cola
    pub thumb: String,
    /// Dimensiones reales del archivo, cuando el sitio las publica en su API.
    ///
    /// POR QUÉ VIENEN DEL SCRIPT: la aplicación sabe medir una imagen cuando la
    /// descarga, pero la miniatura que se descarga para la rejilla es la copia
    /// PEQUEÑA a propósito. Medirla daría «320×400» junto a un archivo de
    /// 1440×1800. El único sitio donde consta el tamaño del original es la
    /// respuesta de la API, y ahí solo llega el script. Cero significa
    /// «desconocido», y entonces sí se mide la miniatura.
    pub w: u32,
    pub h: u32,
    /// El script ya sabe si el archivo es un vídeo. Deducirlo de la extensión
    /// falla en los CDN que no la llevan en la ruta.
    pub is_video: bool,
    /// Posición (1-based) y total dentro de un carrusel, si el script los
    /// manda. Cero = archivo suelto o script antiguo.
    pub num: u32,
    pub count: u32,
    /// Pista de audio aparte: el capturador de Threads manda la máxima
    /// calidad de un vídeo como vídeo + audio (DASH). Vacía si no hay.
    pub audio: String,
}

/// A dónde quiere el script que vayan los enlaces que manda.
///
/// POR QUÉ LO DECIDE EL SCRIPT Y NO SOLO LA APP: capturar un perfil entero y
/// capturar un post suelto son gestos distintos. Del perfil quieres todo; del
/// post sueles querer elegir. El script sabe cuál de los dos hizo el usuario,
/// la aplicación no. `Auto` deja la última palabra al ajuste, que es lo que
/// reciben el texto plano y los scripts antiguos que no mandan nada.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Destino {
    /// Texto plano o scripts antiguos que no dicen nada: a la cola.
    #[default]
    Auto,
    /// Captura de un POST suelto. El script no dice a dónde va, solo QUÉ es;
    /// el destino lo decide el ajuste de la aplicación. Así cambiar de idea no
    /// obliga a reinstalar el userscript en el navegador.
    Post,
    /// Forzar cola
    Cola,
    /// Forzar rejilla de selección
    Seleccion,
}

/// Lo que el receptor puede entregarle a la aplicación.
pub enum Recibido {
    /// Enlaces capturados por el script del navegador
    Enlaces(Vec<Incoming>, Destino),
    /// Ruta de un `.torrent` del disco. Ver `torrent_local`.
    Torrent(String),
    /// User-Agent del navegador que visitó `/ua`.
    ///
    /// POR QUÉ AQUÍ: la aplicación no puede preguntarle su User-Agent al
    /// navegador, pero el navegador lo manda solo en CADA petición. Basta con
    /// abrirle una dirección propia y leer la cabecera. Sin adivinar versiones,
    /// sin leer archivos de configuración y sin depender del navegador ni del
    /// sistema operativo.
    UserAgent(String),
}

/// Arranca el receptor. `on_items` se invoca con cada cosa recibida.
///
/// EL BIND SE HACE AQUÍ Y NO DENTRO DEL HILO, y el error se devuelve. Antes se
/// hacía dentro y un puerto ocupado terminaba en `return`, en silencio: la
/// pestaña Capturar seguía diciendo «Receptor escuchando en 127.0.0.1:9777»
/// porque ese rótulo solo miraba la casilla de ajustes, no si había alguien
/// escuchando de verdad. El síntoma era desconcertante —el script capturaba
/// bien y luego «no se encuentra la app»— y no había nada en ninguna parte que
/// dijera por qué. Basta con tener dos copias del programa abiertas: la segunda
/// pierde el puerto y no se entera nadie.
pub fn spawn<F>(port: u16, enabled: Arc<AtomicBool>, on_items: F) -> std::io::Result<()>
where
    F: Fn(Recibido) + Send + 'static,
{
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    let on_items = Arc::new(std::sync::Mutex::new(on_items));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            if !enabled.load(Ordering::Relaxed) {
                let _ = respond(stream, 503, "receiver disabled");
                continue;
            }
            // Cada una en su hilo: los navegadores abren conexiones de sobra y no
            // mandan nada por ellas, y la siguiente esperaba a que caducaran.
            let on_items = on_items.clone();
            let _ = std::thread::Builder::new().name("receptor".into()).spawn(move || match handle(stream) {
                Some(Recibido::Enlaces(items, _)) if items.is_empty() => {}
                Some(r) => on_items.lock().unwrap_or_else(|e| e.into_inner())(r),
                None => {}
            });
        }
    });
    Ok(())
}

/// Lee la petición, responde y devuelve los enlaces si era un POST válido
fn handle(mut stream: TcpStream) -> Option<Recibido> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));

    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut header_end = None;

    // Leer hasta el fin de cabeceras
    while header_end.is_none() && buf.len() < MAX_BODY {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                header_end = find_header_end(&buf);
            }
            Err(_) => break,
        }
    }
    let head_len = header_end?;
    let head = String::from_utf8_lossy(&buf[..head_len]).to_string();
    let first_line = head.lines().next().unwrap_or("").to_string();

    // Preflight CORS del navegador
    if first_line.starts_with("OPTIONS") {
        let _ = respond(stream, 204, "");
        return None;
    }
    if !first_line.starts_with("POST") {
        // GET /ua: el navegador viene a decirnos quién es. Su cabecera
        // User-Agent es exactamente la línea que Cloudflare asoció a la
        // cookie `cf_clearance`, así que es la que la aplicación debe repetir.
        if first_line.starts_with("GET /ua") {
            let ua = cabecera(&head, "user-agent").unwrap_or_default();
            let pagina = if ua.is_empty() {
                PAGINA_ERROR.to_string()
            } else {
                PAGINA_OK.replace("{UA}", &escapar_html(&ua))
            };
            let _ = responder_html(stream, &pagina);
            return if ua.is_empty() {
                None
            } else {
                Some(Recibido::UserAgent(ua))
            };
        }
        let _ = respond(stream, 200, "Todo Downloader receiver OK");
        return None;
    }

    // Leer el cuerpo completo según Content-Length
    let want = content_length(&head).unwrap_or(0);
    // Cortarlo y contestar que bien perdía la captura entera sin decir nada: un
    // JSON a medias no es ninguno. Se lee y se tira hasta un tope, porque a
    // quien se le cierra la puerta mientras escribe no le llega la respuesta.
    if want > MAX_BODY {
        let mut quedan = want.min(MAX_BODY * 8).saturating_sub(buf.len() - head_len);
        while quedan > 0 {
            match stream.read(&mut chunk) {
                Ok(n) if n > 0 => quedan = quedan.saturating_sub(n),
                _ => break,
            }
        }
        let _ = respond(stream, 413, "too big: send it in parts");
        return None;
    }
    while buf.len() < head_len + want {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(_) => break,
        }
    }
    if buf.len() < head_len + want {
        let _ = respond(stream, 400, "incomplete");
        return None;
    }
    let body = String::from_utf8_lossy(&buf[head_len..]).to_string();

    if let Some(ruta) = torrent_local(&head, &body) {
        let _ = respond(stream, 200, "1 accepted");
        return Some(Recibido::Torrent(ruta));
    }
    let (mut items, destino) = parse_body(&body);
    // Lo mismo que con el archivo: un torrent puede empezar sin preguntar.
    if cabecera(&head, "origin").is_some() {
        items.retain(|i| !i.url.trim_start().to_ascii_lowercase().starts_with("magnet:"));
    }
    let _ = respond(stream, 200, &format!("{} accepted", items.len()));
    Some(Recibido::Enlaces(items, destino))
}

/// Un archivo `.torrent` del disco, que manda otra copia de la aplicación al
/// abrirlo con esta ya en marcha.
///
/// Una PÁGINA web también puede escribir aquí, y no tiene por qué hacer que se
/// abra un archivo del usuario: el navegador siempre pone `Origin`, y con él no
/// vale. Las rutas de red tampoco: en Windows, abrir una manda las credenciales
/// de la sesión a quien esté al otro lado.
fn torrent_local(head: &str, body: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let ruta = v["torrent"].as_str()?;
    let vale = cabecera(head, "origin").is_none()
        && ruta.to_ascii_lowercase().ends_with(".torrent")
        && !ruta.starts_with("\\\\")
        && !ruta.starts_with("//")
        && std::path::Path::new(ruta).is_absolute();
    vale.then(|| ruta.to_string())
}

/// Valor de una cabecera, sin distinguir mayúsculas.
fn cabecera(head: &str, nombre: &str) -> Option<String> {
    let n = format!("{}:", nombre.to_ascii_lowercase());
    head.lines()
        .find(|l| l.to_ascii_lowercase().starts_with(&n))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// El User-Agent se pinta en una página: hay que escaparlo aunque venga de la
/// máquina del propio usuario. Una cabecera es entrada externa, siempre.
fn escapar_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

const PAGINA_OK: &str = r#"<!DOCTYPE html><html lang="es"><head><meta charset="utf-8">
<title>Todo Downloader</title><style>
body{background:#12141c;color:#e6e8ef;font-family:system-ui,sans-serif;
display:flex;align-items:center;justify-content:center;height:100vh;margin:0}
div{max-width:640px;padding:32px;text-align:center}
h1{color:#4ade80;font-size:20px;margin:0 0 12px}
code{display:block;background:#1c2030;padding:12px;border-radius:8px;
font-size:12px;word-break:break-all;margin:16px 0;color:#9aa4bf}
p{color:#8b93a8;font-size:13px;margin:0}
</style></head><body><div>
<h1>&#10003; User-Agent detectado</h1>
<code>{UA}</code>
<p>Ya está guardado en Ajustes. Puedes cerrar esta pestaña.</p>
</div></body></html>"#;

const PAGINA_ERROR: &str = r#"<!DOCTYPE html><html lang="es"><head><meta charset="utf-8">
<title>Todo Downloader</title></head><body>
<p>Tu navegador no ha enviado ningun User-Agent. Escribelo a mano en Ajustes.</p>
</body></html>"#;

/// Respuesta HTML para la página que ve el usuario en su navegador.
fn responder_html(mut stream: TcpStream, body: &str) -> std::io::Result<()> {
    let resp = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: text/html; charset=utf-8\r\n\
         Cache-Control: no-store\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(resp.as_bytes())?;
    stream.flush()
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4)
}

fn content_length(head: &str) -> Option<usize> {
    head.lines()
        .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
        .and_then(|l| l.split(':').nth(1))
        .and_then(|v| v.trim().parse().ok())
}

/// Un elemento del script: lo mismo si llega por aquí que en el JSON guardado
/// (`url` va aparte porque allí se llama de otra manera).
pub fn leer_uno(it: &serde_json::Value, url: &str) -> Option<Incoming> {
    if !is_http(url) {
        return None;
    }
    let g = |k: &str| it.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    // La miniatura también debe ser http(s); si no, se descarta
    let thumb = {
        let t = g("thumb");
        if is_http(&t) { t } else { String::new() }
    };
    // Y el audio, igual, y nunca un magnet: es un archivo que se baja.
    let audio = {
        let a = g("audio");
        if a.starts_with("https://") || a.starts_with("http://") { a } else { String::new() }
    };
    // Ausentes en los scripts antiguos y en el texto plano: cero y
    // falso son exactamente lo que la aplicación ya sabía manejar.
    let n = |k: &str| {
        it.get(k)
            .and_then(|x| x.as_u64())
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32
    };
    Some(Incoming {
        url: url.to_string(),
        author: g("author"),
        title: g("title"),
        page_url: g("pageUrl"),
        id: g("id"),
        thumb,
        w: n("w"),
        h: n("h"),
        is_video: it.get("video").and_then(|x| x.as_bool()).unwrap_or(false),
        num: n("num"),
        count: n("count"),
        audio,
    })
}

/// A dónde van los de un envío, según su `mode`.
pub fn destino_de(v: &serde_json::Value) -> Destino {
    match v.get("mode").and_then(|x| x.as_str()) {
        Some("post") => Destino::Post,
        Some("select") => Destino::Seleccion,
        Some("queue") => Destino::Cola,
        _ => Destino::Auto,
    }
}

/// Acepta JSON `{items:[{url,author,title,pageUrl,id}], mode:"select"|"queue"}`
/// o texto plano con una URL por línea.
fn parse_body(body: &str) -> (Vec<Incoming>, Destino) {
    let mut out = Vec::new();

    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
        let destino = destino_de(&v);
        if let Some(arr) = v.get("items").and_then(|x| x.as_array()) {
            for it in arr {
                out.extend(leer_uno(it, it["url"].as_str().unwrap_or("")));
            }
            return (out, destino);
        }
    }

    // Texto plano
    for line in body.lines() {
        let l = line.trim();
        if is_http(l) {
            out.push(Incoming {
                url: l.to_string(),
                author: String::new(),
                title: String::new(),
                page_url: String::new(),
                id: String::new(),
                thumb: String::new(),
                w: 0,
                h: 0,
                is_video: false,
                num: 0,
                count: 0,
                audio: String::new(),
            });
        }
    }
    (out, Destino::Auto)
}

/// Enlaces aceptados: http(s) para descargas normales y `magnet:` para
/// torrents (el clic en un magnet del navegador llega por aquí cuando ya hay
/// una instancia abierta). Cualquier otro esquema se descarta.
fn is_http(s: &str) -> bool {
    ["http://", "https://", "magnet:"].iter().any(|p| s.get(..p.len()).is_some_and(|s| s.eq_ignore_ascii_case(p)))
}

fn respond(mut stream: TcpStream, code: u16, body: &str) -> std::io::Result<()> {
    let reason = match code {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        413 => "Payload Too Large",
        503 => "Service Unavailable",
        _ => "OK",
    };
    // CORS abierto: el receptor solo escucha en localhost y solo encola URLs.
    //
    // `Access-Control-Allow-Private-Network` es imprescindible: Chrome aplica
    // "Private Network Access", que bloquea las peticiones de una web pública
    // (tiktok.com) hacia una dirección de red local (127.0.0.1) salvo que el
    // servidor lo autorice explícitamente en el preflight. Sin esta cabecera el
    // script capturaba los enlaces pero no podía entregárselos a la app.
    let resp = format!(
        "HTTP/1.1 {code} {reason}\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Methods: POST, OPTIONS\r\n\
         Access-Control-Allow-Headers: Content-Type\r\n\
         Access-Control-Allow-Private-Network: true\r\n\
         Access-Control-Max-Age: 600\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(resp.as_bytes())?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Los hay que escriben `MAGNET:`. Se rechazaba, y al pulsarlo en el
    /// navegador se abría otra ventana del programa.
    #[test]
    fn el_esquema_vale_en_mayusculas() {
        for u in ["magnet:?xt=urn:btih:00", "MAGNET:?xt=urn:btih:00", "Https://a.es/x"] {
            assert_eq!(leer_uno(&serde_json::json!({}), u).map(|i| i.url).as_deref(), Some(u));
        }
        assert!(leer_uno(&serde_json::json!({}), "file:///etc/passwd").is_none() && leer_uno(&serde_json::json!({}), "ñ").is_none());
    }

    #[test]
    fn un_torrent_del_disco_solo_lo_manda_otro_programa() {
        let cuerpo = |r: &str| serde_json::json!({ "torrent": r }).to_string();
        let ruta = if cfg!(windows) { r"C:\b\Mi disco.TORRENT" } else { "/b/Mi disco.TORRENT" };
        let programa = "POST /add HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
        assert_eq!(torrent_local(programa, &cuerpo(ruta)).as_deref(), Some(ruta));
        for web in ["Origin: https://a.com", "origin: null"] {
            let cabeza = format!("POST /add HTTP/1.1\r\n{web}\r\n\r\n");
            assert_eq!(torrent_local(&cabeza, &cuerpo(ruta)), None);
        }
        for mala in [r"\\servidor\x.torrent", "//servidor/x.torrent", "x.torrent", "/etc/passwd"] {
            assert_eq!(torrent_local(programa, &cuerpo(mala)), None, "{mala}");
        }
    }

    fn manda(puerto: u16, cabeza: &str, cuerpo: &str) -> String {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, puerto)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
        write!(s, "POST /add HTTP/1.1\r\nHost: 127.0.0.1\r\n{cabeza}Content-Length: {}\r\n\r\n{cuerpo}", cuerpo.len()).unwrap();
        let mut r = String::new();
        let _ = s.read_to_string(&mut r);
        r
    }

    fn arrancado() -> (u16, std::sync::mpsc::Receiver<Vec<String>>) {
        let puerto = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        spawn(puerto, Arc::new(AtomicBool::new(true)), move |r| {
            if let Recibido::Enlaces(v, _) = r {
                let _ = tx.send(v.into_iter().map(|i| i.url).collect());
            }
        })
        .unwrap();
        (puerto, rx)
    }

    /// Los navegadores abren conexiones de sobra por si hacen falta, y no mandan
    /// nada: la captura de detrás esperaba diez segundos por cada una.
    #[test]
    fn una_conexion_muda_no_tapa_a_las_demas() {
        let (puerto, rx) = arrancado();
        let _mudas: Vec<_> = (0..3).map(|_| TcpStream::connect((Ipv4Addr::LOCALHOST, puerto)).unwrap()).collect();
        std::thread::sleep(Duration::from_millis(100));
        assert!(manda(puerto, "", "https://a.com/x.jpg").ends_with("1 accepted"));
        assert_eq!(rx.recv_timeout(Duration::from_secs(1)).unwrap(), ["https://a.com/x.jpg"]);
    }

    /// Un magnet de un solo archivo empieza a bajar y a compartir sin preguntar.
    /// Los del navegador llegan por otra copia de la aplicación, sin `Origin`.
    #[test]
    fn una_pagina_no_puede_meter_un_torrent() {
        let (puerto, rx) = arrancado();
        let cuerpo = r#"{"items":[{"url":"magnet:?xt=urn:btih:aa"},{"url":"MAGNET:?xt=urn:btih:bb"},{"url":"https://a.com/x.jpg"}]}"#;
        assert!(manda(puerto, "Origin: https://mala.com\r\n", cuerpo).ends_with("1 accepted"));
        assert_eq!(rx.recv_timeout(Duration::from_secs(1)).unwrap(), ["https://a.com/x.jpg"]);
        assert!(manda(puerto, "", cuerpo).ends_with("3 accepted"));
    }

    /// Una captura demasiado grande se cortaba y se contestaba «0 accepted» con
    /// un 200: el script decía «Enviado» y no llegaba ni un archivo.
    #[test]
    fn lo_que_no_cabe_o_llega_a_medias_no_se_da_por_recibido() {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let en = l.local_addr().unwrap();
        let pide = |dice: usize, manda: usize| {
            let h = std::thread::spawn(move || {
                let mut s = TcpStream::connect(en).unwrap();
                s.write_all(format!("POST /add HTTP/1.1\r\nContent-Length: {dice}\r\n\r\n").as_bytes()).unwrap();
                s.write_all(&vec![b' '; manda]).unwrap();
                s.shutdown(std::net::Shutdown::Write).unwrap();
                let mut r = String::new();
                s.read_to_string(&mut r).unwrap();
                r
            });
            assert!(handle(l.accept().unwrap().0).is_none());
            h.join().unwrap()
        };
        assert!(pide(MAX_BODY + 9, MAX_BODY + 9).starts_with("HTTP/1.1 413"));
        assert!(pide(1000, 10).starts_with("HTTP/1.1 400"));
    }

    #[test]
    fn lee_dimensiones_y_tipo_del_script() {
        let body = r#"{"mode":"select","items":[
            {"url":"https://scontent.cdninstagram.com/v/a.jpg","w":1440,"h":1800,"video":false,
             "author":"alguien","id":"1","thumb":"https://scontent.cdninstagram.com/v/s.jpg"},
            {"url":"https://scontent.cdninstagram.com/v/b.mp4","w":1080,"h":1920,"video":true,"id":"2"}
        ]}"#;
        let (v, d) = parse_body(body);
        assert_eq!(d, Destino::Seleccion);
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].w, v[0].h), (1440, 1800));
        assert!(!v[0].is_video);
        // Un .mp4 de Meta no lleva extensión reconocible en muchos casos: el
        // dato bueno es el que manda el script, no el que deduce la aplicación.
        assert!(v[1].is_video);
        assert_eq!((v[1].w, v[1].h), (1080, 1920));
        // Sin num/count: archivo suelto.
        assert_eq!((v[0].num, v[0].count), (0, 0));
    }

    #[test]
    fn lee_la_posicion_dentro_del_carrusel() {
        let body = r#"{"mode":"select","items":[
            {"url":"https://scontent.cdninstagram.com/v/a.jpg","id":"9_0","num":1,"count":3},
            {"url":"https://scontent.cdninstagram.com/o1/v/t16/f2/m69/AQabc","id":"9_1","num":2,"count":3,"video":true}
        ]}"#;
        let (v, _) = parse_body(body);
        assert_eq!((v[0].num, v[0].count), (1, 3));
        assert_eq!((v[1].num, v[1].count), (2, 3));
    }

    /// El audio aparte de un vídeo de Threads a máxima calidad: solo http(s).
    #[test]
    fn lee_la_pista_de_audio_aparte() {
        let body = r#"{"mode":"select","items":[
            {"url":"https://scontent.cdninstagram.com/o1/v/t2/f2/m367/AQv","video":true,"audio":"https://scontent.cdninstagram.com/o1/v/t2/f2/m78/AQa"},
            {"url":"https://scontent.cdninstagram.com/o1/v/t2/f2/m367/AQw","video":true,"audio":"javascript:alert(1)"},
            {"url":"https://scontent.cdninstagram.com/v/a.jpg"}
        ]}"#;
        let (v, _) = parse_body(body);
        assert_eq!(v[0].audio, "https://scontent.cdninstagram.com/o1/v/t2/f2/m78/AQa");
        assert_eq!(v[1].audio, "", "lo que no es http(s) no se acepta");
        assert_eq!(v[2].audio, "");
    }

    #[test]
    fn los_scripts_antiguos_siguen_funcionando() {
        // Sin `w`, `h` ni `video`: cero y falso, que es lo que la rejilla ya
        // interpretaba como «mide tú la miniatura».
        let (v, d) = parse_body(r#"{"items":[{"url":"https://e.com/a.jpg","author":"x"}]}"#);
        assert_eq!(d, Destino::Auto);
        assert_eq!((v[0].w, v[0].h, v[0].is_video), (0, 0, false));

        let (v, _) = parse_body("https://e.com/b.jpg\nno-es-una-url\n");
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].w, v[0].h, v[0].is_video), (0, 0, false));
    }

    #[test]
    fn un_tamano_absurdo_no_desborda() {
        // `as u32` sobre un u64 gigante truncaría a un número cualquiera. El
        // cuerpo llega de un script del navegador: es entrada externa.
        let (v, _) = parse_body(r#"{"items":[{"url":"https://e.com/a.jpg","w":99999999999,"h":1}]}"#);
        assert_eq!(v[0].w, u32::MAX);
    }
}
