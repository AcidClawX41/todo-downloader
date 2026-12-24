//! Sitios donde la gente comparte archivos — By Eric V. Gramunt
//!
//! Convierten la PÁGINA de un archivo o de una carpeta en algo que el motor
//! HTTP de la aplicación sabe bajar, con su reanudación y sus reintentos. En
//! Rust, sin programas externos.
//!
//! Dos clases de respuesta, y la diferencia importa:
//!
//! - Un **archivo** da un enlace directo, que en casi todos vale unas horas. Por
//!   eso no se guarda: la fila conserva la página y saca uno fresco cada vez que
//!   arranca. Así se puede pausar hoy y seguir mañana.
//! - Una **carpeta** da la página de cada archivo que tiene dentro, con su sitio
//!   en el árbol. Cada uno será una fila, que se resolverá sola a su turno.
//!
//! Lo que pide una prueba de «no soy un robot» o una cuenta de pago no se
//! intenta: se dice, y ya está. Los que cambian cada semana para romper a los
//! descargadores (Bunkr, Cyberdrop…) son cosa del motor opcional cyberdrop-dl.

mod gofile;
mod mediafire;
mod nubes;
mod sueltos;

use crate::{host_matches, host_of, msg_lang};
use anyhow::{bail, Result};
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Tope de archivos de una carpeta: más no caben en una cola que se pueda usar.
const TOPE: usize = 20_000;

/// Un enlace del que ya se puede bajar.
#[derive(Debug, PartialEq)]
pub struct Directo {
    pub url: String,
    pub nombre: String,
    /// La que exige GoFile. Vacía en los demás.
    pub cookie: String,
}

/// Un archivo de una carpeta: la página que lo da, y dónde va.
#[derive(Debug, PartialEq)]
pub struct Hijo {
    pub pagina: String,
    pub nombre: String,
    pub carpeta: PathBuf,
}

#[derive(Debug, PartialEq)]
pub enum Hallado {
    Archivo(Directo),
    Carpeta(Vec<Hijo>),
    /// El sitio ha cambiado algo que gallery-dl, que se actualiza solo, puede
    /// que ya sepa.
    GalleryDl,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sitio {
    MediaFire,
    Pixeldrain,
    GoFile,
    Dropbox,
    Drive,
    Yandex,
    SendSpace,
    UnFichier,
}

/// Los nombres con los que 1fichier da los mismos enlaces: <https://1fichier.com/api.html>
const UN_FICHIER: &[&str] = &[
    "1fichier.com", "alterupload.com", "cjoint.net", "desfichiers.com", "dfichiers.com", "megadl.fr",
    "mesfichiers.org", "piecejointe.net", "pjointe.com", "tenvoi.com", "dl4free.com",
];

/// Por servidor exacto, y no por «contiene»: los enlaces directos salen de
/// `download123.mediafire.com` o `store-1.gofile.io`, y esos ya están resueltos.
fn sitio(url: &str) -> Option<Sitio> {
    let h = host_of(&url.to_ascii_lowercase())?;
    let h = h.strip_prefix("www.").unwrap_or(&h);
    let ruta = ruta(url);
    let es = |inicios: &[&str]| inicios.iter().any(|i| ruta.starts_with(i));
    Some(match h {
        "mediafire.com" | "app.mediafire.com" if mediafire::leer(url).is_some() => Sitio::MediaFire,
        "pixeldrain.com" | "pixeldrain.net" | "pixeldra.in" if es(&["/u/", "/l/", "/api/file/", "/api/list/"]) => Sitio::Pixeldrain,
        "gofile.io" if es(&["/d/"]) => Sitio::GoFile,
        "dropbox.com" if es(&["/s/", "/sh/", "/scl/", "/e/scl/"]) => Sitio::Dropbox,
        "drive.google.com" | "docs.google.com" | "drive.usercontent.google.com" if nubes::drive_leer(url).is_some() => Sitio::Drive,
        "yadi.sk" if es(&["/d/", "/i/"]) => Sitio::Yandex,
        _ if h.starts_with("disk.yandex.") && es(&["/d/", "/i/"]) => Sitio::Yandex,
        "sendspace.com" if es(&["/file/"]) => Sitio::SendSpace,
        _ if UN_FICHIER.iter().any(|s| host_matches(h, s)) && sueltos::un_fichier_id(url).is_some() => Sitio::UnFichier,
        _ => return None,
    })
}

pub fn is_filehost(url: &str) -> bool {
    sitio(url).is_some()
}

/// Nombre legible, para etiquetas y mensajes.
pub fn host_name(url: &str) -> &'static str {
    match sitio(url) {
        Some(Sitio::MediaFire) => "MediaFire",
        Some(Sitio::Pixeldrain) => "Pixeldrain",
        Some(Sitio::GoFile) => "GoFile",
        Some(Sitio::Dropbox) => "Dropbox",
        Some(Sitio::Drive) => "Google Drive",
        Some(Sitio::Yandex) => "Yandex Disk",
        Some(Sitio::SendSpace) => "SendSpace",
        Some(Sitio::UnFichier) => "1fichier",
        None => "hoster",
    }
}

/// Los que no dan más de una conexión por archivo a quien no paga.
pub fn una_conexion(url: &str) -> bool {
    matches!(sitio(url), Some(Sitio::UnFichier | Sitio::SendSpace))
}

/// 1fichier, además, solo un archivo a la vez: el segundo lo rechaza.
pub fn de_uno_en_uno(url: &str) -> bool {
    sitio(url) == Some(Sitio::UnFichier)
}

type Turno = Option<tokio::sync::SemaphorePermit<'static>>;
static UNO: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

/// El turno de uno de esos, si no hay otro bajando.
pub fn turno_libre() -> Turno {
    UNO.try_acquire().ok()
}

/// El mismo, esperando.
pub async fn turno() -> Turno {
    UNO.acquire().await.ok()
}

/// Qué hay detrás de una página.
pub async fn mirar(client: &reqwest::Client, url: &str, parar: &AtomicBool) -> Result<Hallado> {
    let c = Red { client, parar };
    let h = match sitio(url) {
        Some(Sitio::MediaFire) => mediafire::mirar(&c, url).await?,
        Some(Sitio::Pixeldrain) => sueltos::pixeldrain(&c, url).await?,
        Some(Sitio::GoFile) => gofile::mirar(&c, url).await?,
        Some(Sitio::Dropbox) => nubes::dropbox(&c, url).await?,
        Some(Sitio::Drive) => nubes::drive(&c, url).await?,
        Some(Sitio::Yandex) => nubes::yandex(&c, url).await?,
        Some(Sitio::SendSpace) => sueltos::sendspace(&c, url).await?,
        Some(Sitio::UnFichier) => sueltos::un_fichier(&c, url).await?,
        None => bail!(msg_lang("no se reconoce el enlace", "the link was not recognised")),
    };
    if h == Hallado::Carpeta(Vec::new()) {
        bail!(msg_lang("la carpeta está vacía", "the folder is empty"));
    }
    Ok(h)
}

// ============================= para todos =============================

fn ya_no_esta() -> anyhow::Error {
    anyhow::anyhow!(msg_lang("ya no está: lo han borrado o ha caducado", "it is gone: deleted or expired"))
}

fn con_contrasena() -> anyhow::Error {
    anyhow::anyhow!(msg_lang("está protegido con contraseña: ábrelo en el navegador", "it is password protected: open it in the browser"))
}

/// El sitio ha cambiado su página o su API.
fn cambiado() -> anyhow::Error {
    anyhow::anyhow!(msg_lang("la página no trae el enlace: puede que el sitio haya cambiado", "the page has no link in it: the site may have changed"))
}

struct Red<'a> {
    client: &'a reqwest::Client,
    parar: &'a AtomicBool,
}

impl Red<'_> {
    /// Manda la petición, y si el sitio está ocupado espera y vuelve a probar.
    async fn pedir(&self, r: reqwest::RequestBuilder) -> Result<reqwest::Response> {
        for intento in 1.. {
            if self.parar.load(Ordering::Relaxed) {
                bail!(msg_lang("en pausa", "paused"));
            }
            let q = r.try_clone().ok_or_else(cambiado)?.timeout(Duration::from_secs(30));
            let espera = match q.send().await {
                Ok(x) if x.status().as_u16() != 429 && !x.status().is_server_error() => return Ok(x),
                Ok(x) if intento == 3 => bail!("HTTP {}", x.status().as_u16()),
                Ok(x) => x.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(2 * intento),
                Err(e) if intento == 3 => return Err(e.without_url().into()),
                Err(_) => intento,
            };
            tokio::time::sleep(Duration::from_secs(espera.min(20))).await;
        }
        unreachable!()
    }

    async fn pagina(&self, url: &str) -> Result<String> {
        Ok(self.pedir(self.client.get(url)).await?.text().await?)
    }

    async fn json(&self, r: reqwest::RequestBuilder) -> Result<serde_json::Value> {
        serde_json::from_str(&self.pedir(r).await?.text().await?).map_err(|_| cambiado())
    }
}

/// Los archivos que va dando un árbol de carpetas.
#[derive(Default)]
struct Recogida(Vec<Hijo>);

impl Recogida {
    fn pon(&mut self, pagina: String, nombre: &str, carpeta: &Path) -> Result<()> {
        if self.0.len() == TOPE {
            bail!("{} {TOPE} {}", msg_lang("la carpeta tiene más de", "the folder has more than"), msg_lang("archivos", "files"));
        }
        self.0.push(Hijo { pagina, nombre: nombre.into(), carpeta: carpeta.into() });
        Ok(())
    }

    fn fin(self) -> Hallado {
        Hallado::Carpeta(self.0)
    }
}

/// Un nombre que viene de fuera, como carpeta: uno solo, y que no suba.
fn dentro(de: &Path, nombre: &str) -> PathBuf {
    de.join(crate::sanitize(nombre, 100))
}

fn capture(pat: &str, text: &str) -> Option<String> {
    Some(Regex::new(pat).ok()?.captures(text)?.get(1)?.as_str().to_string())
}

/// Lo que va tras el servidor, sin parámetros. Empieza siempre por `/`.
fn ruta(url: &str) -> &str {
    let r = url.split_once("://").map_or(url, |x| x.1);
    r.find('/').map_or("/", |i| r[i..].split(['?', '#']).next().unwrap_or("/"))
}

fn parametro(url: &str, cual: &str) -> Option<String> {
    let q = url.split_once('?')?.1.split('#').next()?;
    let v = q.split('&').find_map(|p| p.split_once('=').filter(|(k, _)| *k == cual))?.1;
    Some(descifrar(&v.replace('+', " "))).filter(|v| !v.is_empty())
}

/// Los `%XX`.
fn descifrar(s: &str) -> String {
    String::from_utf8_lossy(&descifrar_bytes(s)).into_owned()
}

fn descifrar_bytes(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut v = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let x = (b[i] == b'%').then(|| u8::from_str_radix(std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?, 16).ok()).flatten();
        v.push(x.unwrap_or(b[i]));
        i += if x.is_some() { 3 } else { 1 };
    }
    v
}

fn cifrar(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// Las letras que el HTML escribe con nombre o con número.
fn sin_html(s: &str) -> String {
    let mut v = String::new();
    let mut r = s;
    while let Some(i) = r.find('&') {
        v.push_str(&r[..i]);
        r = &r[i..];
        let letra = r.find(';').filter(|f| *f < 10).and_then(|f| {
            let n = &r[1..f];
            let c = match n {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                _ => {
                    let n = n.strip_prefix('#')?;
                    char::from_u32(n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())?)?
                }
            };
            Some((c, f + 1))
        });
        let (c, n) = letra.unwrap_or(('&', 1));
        v.push(c);
        r = &r[n..];
    }
    v + r
}

/// El nombre que da el servidor con el archivo.
fn nombre_de(r: &reqwest::Response) -> Option<String> {
    leer_disposicion(r.headers().get("content-disposition")?.as_bytes())
}

fn leer_disposicion(h: &[u8]) -> Option<String> {
    // Muchos servidores viejos mandan el nombre en Latin-1, sin decirlo.
    let latin1 = |b: &[u8]| b.iter().map(|b| *b as char).collect::<String>();
    let h = String::from_utf8(h.to_vec()).unwrap_or_else(|_| latin1(h));
    // `filename*=UTF-8'es'%C3%B1.zip`: juego de letras, idioma y nombre.
    let amplio = Regex::new(r#"(?i)filename\*\s*=\s*"?([\w-]+)'[^']*'([^;"]+)"#).ok()?.captures(&h).map(|c| {
        let b = descifrar_bytes(c[2].trim());
        if c[1].eq_ignore_ascii_case("iso-8859-1") { latin1(&b) } else { String::from_utf8_lossy(&b).into_owned() }
    });
    let nombre = amplio
        .or_else(|| Some(capture(r#"(?i)filename\s*=\s*"((?:[^"\\]|\\.)+)""#, &h)?.replace("\\\"", "\"").replace(r"\\", r"\")))
        .or_else(|| capture(r#"(?i)filename\s*=\s*([^;"]+)"#, &h))?;
    // Alguno manda la ruta que tenía en su disco.
    let nombre = nombre.rsplit(['/', '\\']).next()?.trim();
    (!nombre.is_empty()).then(|| nombre.to_string())
}

pub fn es_pagina(r: &reqwest::Response) -> bool {
    r.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|t| t.contains("text/html"))
}

/// Lo mismo, por dentro.
pub fn empieza_como_pagina(b: &[u8]) -> bool {
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b).trim_ascii_start();
    ["<!doctype html", "<html", "<head", "<body", "<script", "<meta", "<title", "<!--"]
        .iter()
        .any(|p| b.len() >= p.len() && b[..p.len()].eq_ignore_ascii_case(p.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_las_paginas_y_no_los_enlaces_ya_resueltos() {
        for (u, n) in [
            ("https://www.mediafire.com/file/abcdefghij12345/a.7z/file", "MediaFire"),
            ("http://www.mediafire.com/?abcdefghij123", "MediaFire"),
            ("https://app.mediafire.com/folder/abc123def4567", "MediaFire"),
            ("https://pixeldrain.com/u/AbCd1234", "Pixeldrain"),
            ("https://pixeldrain.com/l/AbCd1234", "Pixeldrain"),
            ("https://gofile.io/d/AbCd1234", "GoFile"),
            ("https://www.dropbox.com/scl/fi/r2/D.MP4?rlkey=w&dl=0", "Dropbox"),
            ("https://drive.google.com/file/d/0BAbCdEfGh-12IjKlMnOpQrStUvW/edit?pli=1", "Google Drive"),
            ("https://drive.google.com/drive/u/0/folders/1AbCdEfGhIjKlMnOpQrStUvWxYz012345", "Google Drive"),
            ("https://docs.google.com/spreadsheets/d/1AbCdEfGhIjKlMnOpQrStUvWxYz012345/edit#gid=0", "Google Drive"),
            ("https://yadi.sk/d/AbCdEfGh123456", "Yandex Disk"),
            ("https://disk.yandex.com.tr/i/AbCdEfGh123456", "Yandex Disk"),
            ("https://www.sendspace.com/file/0pahr2", "SendSpace"),
            ("https://1fichier.com/?abcdefghij0123456789&af=3", "1fichier"),
            ("https://abcdefghij.1fichier.com/", "1fichier"),
        ] {
            assert_eq!(host_name(u), n, "{u}");
        }
        for u in [
            "https://download1591.mediafire.com/abc/abcdefghij12345/a.7z",
            "https://www.mediafire.com/",
            "https://store-eu-par-21.gofile.io/download/web/fefd/uno.bin",
            "https://fs12n4.sendspace.com/dl/e98a/uno.bin",
            "https://www.dropbox.com/home",
            "https://drive.google.com/drive/my-drive",
            "https://docs.google.com/forms/d/e/1FAIpQLSd/viewform",
            "https://1fichier.com/tarifs.html",
            "https://a-12.1fichier.com/p123456789",
            "https://mediafire.com.example.net/file/abcdefghij12345",
            "https://disk.yandex.com/client/disk",
        ] {
            assert_eq!(host_name(u), "hoster", "{u}");
        }
    }

    #[test]
    fn se_leen_las_letras_raras_de_enlaces_y_paginas() {
        assert_eq!(descifrar("all%204one%2"), "all 4one%2");
        assert_eq!(descifrar("%C3%B1%zz%ñ"), "ñ%zz%ñ");
        assert_eq!(cifrar("dos ñ.txt"), "dos%20%C3%B1.txt");
        assert_eq!(sin_html("Tom &amp; Jerry&#39;s &#xF1; & &raro; <b>"), "Tom & Jerry's ñ & &raro; <b>");
        assert_eq!(parametro("https://a.b/?x=1&rlkey=a%2Fb+c#z", "rlkey").as_deref(), Some("a/b c"));
        assert_eq!((ruta("https://a.b/c/d?e#f"), ruta("https://a.b?x")), ("/c/d", "/"));
    }

    #[test]
    fn el_nombre_que_da_el_servidor_se_lee_en_todas_sus_formas() {
        for (h, n) in [
            ("attachment; filename=\"plain.zip\"; filename*=UTF-8''%C3%B1and%C3%BA%20%3B1.zip", "ñandú ;1.zip"),
            ("attachment; filename*=utf-8'es'%C3%B1.zip", "ñ.zip"),
            ("attachment; filename*=\"UTF-8''%C3%B1.zip\"", "ñ.zip"),
            ("attachment; filename*=ISO-8859-1''caf%E9.zip", "café.zip"),
            ("attachment; filename=\"a \\\"b\\\"; c.zip\"", "a \"b\"; c.zip"),
            ("attachment; filename = suelto.zip ; x=1", "suelto.zip"),
            ("attachment; filename=\"../../.config/autostart/x.desktop\"", "x.desktop"),
            ("attachment; filename=\"C:\\\\fotos\\\\a.jpg\"", "a.jpg"),
            ("attachment; filename=\"\"; filename*=UTF-8''b.zip", "b.zip"),
        ] {
            assert_eq!(leer_disposicion(h.as_bytes()).as_deref(), Some(n), "{h}");
        }
        assert_eq!(leer_disposicion(b"attachment; filename=\"caf\xE9.zip\"").as_deref(), Some("café.zip"));
        for h in ["attachment", "attachment; filename=\"\"", "attachment; filename=\"/\""] {
            assert_eq!(leer_disposicion(h.as_bytes()), None, "{h}");
        }
    }

    /// `cargo test hosters_reales -- --ignored --nocapture --test-threads 1`, con
    /// los enlaces en `ENLACES`, separados por espacios.
    #[tokio::test]
    #[ignore]
    async fn hosters_reales() {
        let c = reqwest::Client::builder().user_agent(crate::UA).build().unwrap();
        for u in std::env::var("ENLACES").unwrap_or_default().split_whitespace() {
            println!("\n{} {u}", host_name(u));
            match mirar(&c, u, &AtomicBool::new(false)).await {
                Ok(Hallado::Carpeta(v)) => {
                    println!("  {} archivos", v.len());
                    for h in v.iter().take(4).chain(v.iter().skip(4).filter(|h| h.carpeta.components().count() > 1).take(3)) {
                        println!("  {} | {} | {}", h.carpeta.display(), h.nombre, h.pagina);
                    }
                    println!("  → {:?}", mirar(&c, &v[0].pagina, &AtomicBool::new(false)).await.map_err(|e| e.to_string()));
                }
                Ok(o) => println!("  {o:?}"),
                Err(e) => println!("  ERROR {e}"),
            }
        }
    }
}
