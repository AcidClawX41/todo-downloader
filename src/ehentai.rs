//! E-Hentai: una galería en la rejilla de Perfil, foto a foto y sin torrent.
//!
//! LO QUE SE MIDIÓ ANTES DE ESCRIBIR ESTO (22 de diciembre de 2026), sin cuenta
//! y sobre una galería de 19 fotos:
//!
//! - La API pública (`api.e-hentai.org/api.php`, método `gdata`) da el título,
//!   la categoría, quién la subió, las etiquetas, cuántas fotos y cuánto pesan
//!   en total. De cada foto, nada.
//! - La página de la galería lista de 20 en 20: la dirección de la página de
//!   cada foto (`/s/<clave>/<galería>-<n>`), su nombre ORIGINAL en el `title`,
//!   y las miniaturas todas en UNA imagen, cada una con su desplazamiento.
//! - La resolución y el peso solo están en la página de la foto. Allí la imagen
//!   que se ve es una versión reducida, a 1280 px de ancho en WebP; el original
//!   (6000×4000 en la muestra) va detrás de «Download original», y sin sesión
//!   esa dirección redirige a `bounce_login.php`.
//!
//! DE AHÍ EL DISEÑO. Lo que se encola es la página de la foto, que es estable,
//! y no la imagen, cuya dirección lleva una firma con caducidad. La imagen se
//! resuelve cuando le toca bajar: el original con la sesión del usuario, y sin
//! ella la de 1280, que se guarda con su anchura en el nombre para que no pase
//! por el original.
//!
//! CON SESIÓN lo comprobó el autor el mismo día, en Windows: el original llega
//! (938×1250 y 621 KB, donde la web enseña 114,6 KiB). Esa foto tiene además
//! las MISMAS medidas en las dos versiones, así que la reducida no se reconoce
//! por la resolución: por eso los avisos dan también el peso.
//! `ehentai_en_vivo` lo vuelve a probar con un cookies.txt.

use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

/// Adonde se piden los datos de una galería.
pub const URL_API: &str = "https://api.e-hentai.org/api.php";

/// Una galería: `e-hentai.org/g/<gid>/<token>/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Galeria {
    pub gid: u64,
    pub token: String,
}

impl Galeria {
    /// La página `n` (desde 0) de la lista de fotos.
    pub fn url_pagina(&self, n: u32) -> String {
        let base = format!("https://e-hentai.org/g/{}/{}/", self.gid, self.token);
        if n == 0 { base } else { format!("{base}?p={n}") }
    }

    /// El cuerpo de la petición de sus datos a la API.
    pub fn peticion(&self) -> Value {
        serde_json::json!({ "method": "gdata", "gidlist": [[self.gid, self.token]], "namespace": 1 })
    }
}

/// La ruta de una URL de E-Hentai, en trozos. `None` si es de otro sitio.
fn trozos(url: &str) -> Option<Vec<&str>> {
    let (host, ruta) = url.trim().split_once("://")?.1.split_once('/')?;
    if !["e-hentai.org", "www.e-hentai.org", "g.e-hentai.org"].iter().any(|h| host.eq_ignore_ascii_case(h)) {
        return None;
    }
    Some(ruta.split(['?', '#']).next()?.split('/').filter(|s| !s.is_empty()).collect())
}

fn hexadecimal(s: &str) -> bool {
    s.len() == 10 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// La galería de una URL, o `None` si no es la de una.
pub fn galeria(url: &str) -> Option<Galeria> {
    match trozos(url)?.as_slice() {
        ["g", gid, token, ..] if hexadecimal(token) => {
            Some(Galeria { gid: gid.parse().ok()?, token: token.to_string() })
        }
        _ => None,
    }
}

/// ¿Es la página de UNA foto (`/s/<clave>/<gid>-<n>`)? Es lo que se encola.
pub fn es_foto(url: &str) -> bool {
    matches!(trozos(url).as_deref(), Some(["s", clave, resto])
        if hexadecimal(clave) && resto.split_once('-').is_some_and(|(g, n)| g.parse::<u64>().is_ok() && n.parse::<u32>().is_ok()))
}

/// Algo de E-Hentai que se sabe listar en Perfil: una galería, o una foto suya.
pub fn es_ehentai(url: &str) -> bool {
    galeria(url).is_some() || es_foto(url)
}

/// La posición en su galería de la foto de una URL `/s/…-<n>`. 0 si no lo es.
pub fn posicion(url: &str) -> u32 {
    trozos(url).and_then(|t| t.get(2)?.split_once('-')?.1.parse().ok()).unwrap_or(0)
}

/// La galería a la que pertenece la página de una foto, que la enlaza.
pub fn galeria_de_foto(html: &str) -> Option<Galeria> {
    static R: OnceLock<Regex> = OnceLock::new();
    let r = R.get_or_init(|| Regex::new(r#"href="(https://e-hentai\.org/g/\d+/[0-9a-f]{10}/?)""#).unwrap());
    galeria(&r.captures(html)?[1])
}

/// ¿Lleva esta cabecera `Cookie` una sesión iniciada?
pub fn con_sesion(cookie: &str) -> bool {
    let valor = |nombre: &str| {
        cookie.split(';').filter_map(|p| p.trim().split_once('=')).find(|(n, _)| *n == nombre).map_or("", |(_, v)| v)
    };
    !matches!(valor("ipb_member_id"), "" | "0") && !matches!(valor("ipb_pass_hash"), "" | "0")
}

/// Los datos de una galería, de la API.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Datos {
    pub titulo: String,
    pub categoria: String,
    pub subida_por: String,
    /// `AAAA-MM-DD`
    pub fecha: String,
    pub fotos: u32,
    pub bytes: u64,
    pub nota: String,
    pub etiquetas: Vec<String>,
}

impl Datos {
    /// ¿La etiqueta el propio sitio como sexualización de menores? Esas la
    /// aplicación no las lista ni las baja, tampoco dibujadas.
    pub fn de_menores(&self) -> bool {
        self.etiquetas.iter().any(|e| {
            let valor = e.rsplit(':').next().unwrap_or(e).to_ascii_lowercase();
            matches!(valor.as_str(), "lolicon" | "shotacon" | "toddlercon" | "low lolicon" | "low shotacon")
        })
    }
}

/// Lee la respuesta de `gdata`. El error es lo que dice la API.
pub fn leer_datos(json: &str) -> Result<Datos, String> {
    let v: Value = serde_json::from_str(json).map_err(|_| recortar(json))?;
    let g = v.get("gmetadata").and_then(|g| g.get(0)).ok_or_else(|| recortar(json))?;
    if let Some(e) = g.get("error").and_then(Value::as_str) {
        return Err(e.to_string());
    }
    // Los números llegan unas veces como tales y otras entre comillas.
    let num = |k: &str| match g.get(k) {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        _ => 0,
    };
    let txt = |k: &str| desescapar(g.get(k).and_then(Value::as_str).unwrap_or(""));
    Ok(Datos {
        titulo: txt("title"),
        categoria: txt("category"),
        subida_por: txt("uploader"),
        fecha: crate::threads::fecha_de_unix(num("posted") as i64),
        fotos: num("filecount") as u32,
        bytes: num("filesize"),
        nota: txt("rating"),
        etiquetas: g
            .get("tags")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(desescapar).collect())
            .unwrap_or_default(),
    })
}

/// Una foto en la lista de la galería.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ficha {
    /// Posición en la galería, desde 1.
    pub n: u32,
    /// La página de la foto: lo que se encola.
    pub url: String,
    /// El nombre del archivo original.
    pub nombre: String,
    /// La imagen con las miniaturas de toda la página…
    pub tira: String,
    /// …y el trozo que es la de esta foto: x, ancho y alto.
    pub recorte: (u32, u32, u32),
}

/// Las fotos de una página de la galería.
pub fn leer_lista(html: &str) -> Vec<Ficha> {
    static ENLACE: OnceLock<Regex> = OnceLock::new();
    static TITULO: OnceLock<Regex> = OnceLock::new();
    static ESTILO: OnceLock<Regex> = OnceLock::new();
    let enlace = ENLACE.get_or_init(|| {
        Regex::new(r#"(?s)<a href="(https://e-hentai\.org/s/[0-9a-f]{10}/\d+-(\d+))">(.*?)</a>"#).unwrap()
    });
    let titulo = TITULO.get_or_init(|| Regex::new(r#"title="Page \d+: ([^"]*)""#).unwrap());
    let estilo = ESTILO.get_or_init(|| {
        Regex::new(r"width:(\d+)px;height:(\d+)px;background:transparent url\(([^)]+)\)(?: -?(\d+)(?:px)?)?").unwrap()
    });
    let mut vistas = std::collections::HashSet::new();
    enlace
        .captures_iter(html)
        .filter_map(|c| {
            let dentro = c.get(3)?.as_str();
            let n: u32 = c[2].parse().ok()?;
            // El título y el estilo identifican una miniatura: fuera quedan
            // los demás enlaces a `/s/` que pueda llevar la página.
            let nombre = desescapar(&titulo.captures(dentro)?[1]);
            let (tira, recorte) = match estilo.captures(dentro) {
                Some(e) => {
                    let num = |i: usize| e.get(i).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
                    (desescapar(e[3].trim_matches(['\'', '"'])), (num(4), num(1), num(2)))
                }
                None => (String::new(), (0, 0, 0)),
            };
            vistas.insert(n).then(|| Ficha { n, url: c[1].to_string(), nombre, tira, recorte })
        })
        .collect()
}

/// Un archivo de imagen y lo que se sabe de él.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Imagen {
    pub url: String,
    pub ancho: u32,
    pub alto: u32,
    pub bytes: u64,
}

/// Lo que dice la página de una foto.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Foto {
    /// Nombre del archivo original.
    pub nombre: String,
    /// La imagen que se ve en la página.
    pub web: Imagen,
    /// «Download original». `None` = la que se ve ya es la original.
    pub original: Option<Imagen>,
    /// La clave para pedirla a otro servidor si el que ha tocado no responde.
    pub otro_servidor: String,
}

/// Por qué una página no se puede leer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fallo {
    /// Se ha acabado el cupo de imágenes de la IP o de la cuenta.
    Cupo,
    /// El sitio ha vetado la IP un rato, con lo que dice.
    Vetado(String),
    /// La galería lleva un aviso de contenido que hay que aceptar en la web.
    Aviso,
    /// Etiquetada como sexualización de menores: ver `Datos::de_menores`.
    Menores,
    /// Otra cosa, con lo que diga la página.
    Otro(String),
}

/// Lee la página de una foto.
pub fn leer_foto(html: &str) -> Result<Foto, Fallo> {
    static IMG: OnceLock<Regex> = OnceLock::new();
    static MEDIDAS: OnceLock<Regex> = OnceLock::new();
    static ORIGINAL: OnceLock<Regex> = OnceLock::new();
    static NL: OnceLock<Regex> = OnceLock::new();
    let img = IMG.get_or_init(|| Regex::new(r#"<img id="img" src="([^"]+)""#).unwrap());
    let medidas = MEDIDAS
        .get_or_init(|| Regex::new(r"<div>([^<]+?) :: (\d+) x (\d+) :: ([\d.]+) ([KMG]?i?B)[^<]*</div>").unwrap());
    let original = ORIGINAL.get_or_init(|| {
        Regex::new(r#"<a href="(https://e-hentai\.org/fullimg[^"]+)"[^>]*>Download original (\d+) x (\d+) ([\d.]+) ([KMG]?i?B)"#)
            .unwrap()
    });
    let nl = NL.get_or_init(|| Regex::new(r"nl\('([0-9-]+)'\)").unwrap());

    let Some(src) = img.captures(html).map(|c| desescapar(&c[1])) else {
        return Err(motivo(html));
    };
    // Con el cupo agotado, la página es normal y la imagen es este cartel.
    if src.contains("/509.gif") || src.contains("/509s.gif") {
        return Err(Fallo::Cupo);
    }
    let m = medidas.captures(html).ok_or_else(|| motivo(html))?;
    Ok(Foto {
        nombre: desescapar(&m[1]),
        web: Imagen { url: src, ancho: entero(&m[2]), alto: entero(&m[3]), bytes: peso(&m[4], &m[5]) },
        original: original.captures(html).map(|o| Imagen {
            url: desescapar(&o[1]),
            ancho: entero(&o[2]),
            alto: entero(&o[3]),
            bytes: peso(&o[4], &o[5]),
        }),
        otro_servidor: nl.captures(html).map(|c| c[1].to_string()).unwrap_or_default(),
    })
}

/// Qué ha pasado cuando la página no trae lo que tocaba.
pub fn motivo(html: &str) -> Fallo {
    if html.contains("temporarily banned") {
        return Fallo::Vetado(recortar(html));
    }
    if html.contains("Content Warning") && html.contains("nw=") {
        return Fallo::Aviso;
    }
    if html.contains("exceeded your image viewing limits") {
        return Fallo::Cupo;
    }
    Fallo::Otro(recortar(html))
}

/// El nombre con el que se guarda una foto: su posición delante, para que la
/// carpeta conserve el orden de la galería y dos fotos que se llamen igual no
/// se pisen. Si el nombre ya ES su posición (`003.jpg`), se queda.
pub fn nombre_en_disco(n: u32, nombre: &str) -> String {
    let raiz = nombre.rsplit_once('.').map_or(nombre, |(r, _)| r);
    if raiz.parse::<u32>() == Ok(n) { nombre.to_string() } else { format!("{n:03}_{nombre}") }
}

/// Nombre de la versión reducida: `001_a.jpg` → `001_a_1280px.webp`. Que no
/// pueda confundirse con el original, ni continuar su `.part` a medias.
pub fn nombre_reducido(nombre: &str, ancho: u32, ext: &str) -> String {
    let base = nombre_original(nombre);
    let raiz = base.rsplit_once('.').map_or(base.as_str(), |(r, _)| r);
    format!("{raiz}_{ancho}px.{ext}")
}

/// Deshace `nombre_reducido`, para un reintento: sin la anchura. La extensión
/// la vuelve a poner quien sabe qué archivo es.
pub fn nombre_original(nombre: &str) -> String {
    let Some((raiz, ext)) = nombre.rsplit_once('.') else { return nombre.to_string() };
    match raiz.strip_suffix("px").and_then(|r| r.rsplit_once('_')) {
        Some((base, ancho)) if !ancho.is_empty() && ancho.bytes().all(|b| b.is_ascii_digit()) => format!("{base}.{ext}"),
        _ => nombre.to_string(),
    }
}

/// La extensión de una URL de imagen, sin inventarla.
pub fn extension(url: &str) -> Option<String> {
    let ruta = url.split(['?', '#']).next()?;
    let ext = ruta.rsplit('/').next()?.rsplit_once('.')?.1.to_ascii_lowercase();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp" | "avif").then_some(ext)
}

fn entero(s: &str) -> u32 {
    s.parse().unwrap_or(0)
}

/// `2.14` y `MiB` → bytes. Son redondeados: sirven para enseñarlos.
fn peso(cifra: &str, unidad: &str) -> u64 {
    let mult = match unidad.as_bytes().first() {
        Some(b'K') => 1024.0,
        Some(b'M') => 1024.0 * 1024.0,
        Some(b'G') => 1024.0 * 1024.0 * 1024.0,
        _ => 1.0,
    };
    (cifra.parse::<f64>().unwrap_or(0.0) * mult) as u64
}

/// El texto de una página, sin etiquetas y en una línea corta: para decir qué
/// ha contestado el sitio.
fn recortar(html: &str) -> String {
    static ETIQUETA: OnceLock<Regex> = OnceLock::new();
    let sin = ETIQUETA
        .get_or_init(|| Regex::new(r"(?s)<(script|style|head)\b.*?</(script|style|head)>|<[^>]*>").unwrap())
        .replace_all(html, " ");
    desescapar(&sin).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect()
}

fn desescapar(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tres miniaturas tal como llegan, con la imagen compartida, y un enlace
    /// a una foto que no es una miniatura.
    const LISTA: &str = r#"<a href="https://e-hentai.org/s/65b7a4c369/4374195-1">portada</a>
<div id="gdt" class="gt200"><a href="https://e-hentai.org/s/65b7a4c369/4374195-1"><div title="Page 1: 7M200032.jpg" style="width:200px;height:133px;background:transparent url(https://zoycbewnml.hath.network/c2/k5e/4374195-0.webp) -0px 0 no-repeat"></div></a><a href="https://e-hentai.org/s/c26d417c46/4374195-2"><div title="Page 2: A &amp; B.jpg" style="width:200px;height:290px;background:transparent url(https://zoycbewnml.hath.network/c2/k5e/4374195-0.webp) -200px 0 no-repeat"></div></a><a href="https://e-hentai.org/s/58ffc392de/4374195-3"><div title="Page 3: 7M200107.jpg" style="width:200px;height:300px;background:transparent url(https://zoycbewnml.hath.network/c2/k5e/4374195-0.webp) -400px 0 no-repeat"></div></a></div>"#;

    const FOTO: &str = r#"<div>7M200032.jpg :: 1280 x 853 :: 140.5 KiB</div><img id="img" src="https://d.l.hath.network/h/bb758b/keystamp=1797931500-a3;fileindex=250862067;xres=1280/7M200032.webp" style="" onerror="this.onerror=null; nl('46264-499425')" />
<a href="https://e-hentai.org/fullimg/4374195/1/5e6rfaaapcx/7M200032.jpg">Download original 6000 x 4000 2.14 MiB</a>"#;

    #[test]
    fn clasifica_galerias_y_fotos() {
        let g = galeria("https://e-hentai.org/g/4374195/218e844d7c/?p=2").unwrap();
        assert_eq!((g.gid, g.token.as_str()), (4374195, "218e844d7c"));
        assert_eq!(g.url_pagina(0), "https://e-hentai.org/g/4374195/218e844d7c/");
        assert_eq!(g.url_pagina(3), "https://e-hentai.org/g/4374195/218e844d7c/?p=3");
        assert!(es_foto("https://e-hentai.org/s/65b7a4c369/4374195-1"));
        assert!(!es_foto("https://e-hentai.org/g/4374195/218e844d7c/"));
        assert_eq!(posicion("https://e-hentai.org/s/3621bd7609/4138432-8"), 8);
        let pie = r#"<div class="sb"><a href="https://e-hentai.org/g/4138432/5d30695d8f/"><img></a></div>"#;
        assert_eq!(galeria_de_foto(pie).map(|g| g.gid), Some(4138432));
        for u in [
            "https://e-hentai.org/",
            "https://e-hentai.org/tag/other:non-nude",
            "https://e-hentai.org/g/4374195/",
            "https://e-hentai.org/g/abc/218e844d7c/",
            "https://e-hentai.org.atacante.example/g/4374195/218e844d7c/",
        ] {
            assert_eq!(galeria(u), None, "{u}");
        }
    }

    #[test]
    fn lee_los_datos_de_la_api() {
        let d = leer_datos(r#"{"gmetadata":[{"gid":4374195,"title":"Faira Star - Sakura Miku","category":"Cosplay","uploader":"b217285","posted":"1796219104","filecount":"19","filesize":47517382,"rating":"2.72","tags":["parody:vocaloid","other:non-nude"]}]}"#).unwrap();
        assert_eq!((d.titulo.as_str(), d.fotos, d.bytes), ("Faira Star - Sakura Miku", 19, 47_517_382));
        assert_eq!((d.fecha.as_str(), d.etiquetas.len()), ("2026-12-02", 2));
        let e = leer_datos(r#"{"gmetadata":[{"gid":1,"error":"Key missing, or incorrect key provided."}]}"#);
        assert_eq!(e.unwrap_err(), "Key missing, or incorrect key provided.");
        assert!(leer_datos("<html>caído</html>").unwrap_err().contains("caído"));
        assert!(!d.de_menores());
        for e in ["female:lolicon", "male:shotacon", "female:toddlercon"] {
            assert!(Datos { etiquetas: vec![e.into()], ..Default::default() }.de_menores(), "{e}");
        }
    }

    #[test]
    fn la_lista_da_nombre_original_y_recorte() {
        let l = leer_lista(LISTA);
        assert_eq!(l.len(), 3, "el enlace que no es miniatura, fuera, y sin repetir la 1");
        assert_eq!((l[0].n, l[0].nombre.as_str(), l[0].recorte), (1, "7M200032.jpg", (0, 200, 133)));
        assert_eq!((l[1].nombre.as_str(), l[1].recorte), ("A & B.jpg", (200, 200, 290)));
        assert_eq!(l[2].recorte.0, 400);
        assert_eq!(l[0].tira, l[2].tira, "una imagen para toda la página");
        assert!(l.iter().all(|f| es_foto(&f.url)));
    }

    #[test]
    fn la_pagina_de_la_foto_da_la_que_se_ve_y_el_original() {
        let f = leer_foto(FOTO).unwrap();
        assert_eq!((f.web.ancho, f.web.alto, f.web.bytes), (1280, 853, 143_872));
        assert!(f.web.url.ends_with("/7M200032.webp"));
        let o = f.original.unwrap();
        assert_eq!((o.ancho, o.alto), (6000, 4000));
        assert!(o.url.contains("/fullimg/") && o.bytes > 2_000_000);
        assert_eq!(f.otro_servidor, "46264-499425");
        // Una foto pequeña no ofrece original: la que se ve ya lo es.
        let sin = FOTO.split("<a href").next().unwrap();
        assert_eq!(leer_foto(sin).unwrap().original, None);
    }

    #[test]
    fn distingue_por_que_no_hay_foto() {
        let cartel = FOTO.replace("https://d.l.hath.network/h/bb758b/keystamp=1797931500-a3;fileindex=250862067;xres=1280/7M200032.webp", "https://ehgt.org/g/509.gif");
        assert_eq!(leer_foto(&cartel), Err(Fallo::Cupo));
        let veto = "Your IP address has been temporarily banned for excessive pageloads. The ban expires in 59 minutes";
        assert!(matches!(leer_foto(veto), Err(Fallo::Vetado(t)) if t.contains("59 minutes")));
        let aviso = r#"<h1>Content Warning</h1><a href="https://e-hentai.org/g/1/218e844d7c/?nw=session">View</a>"#;
        assert_eq!(motivo(aviso), Fallo::Aviso);
        assert_eq!(leer_foto("<p>Key missing</p>"), Err(Fallo::Otro("Key missing".into())));
    }

    #[test]
    fn los_nombres_en_disco() {
        assert_eq!(nombre_en_disco(1, "7M200032.jpg"), "001_7M200032.jpg");
        assert_eq!(nombre_en_disco(3, "003.jpg"), "003.jpg");
        assert_eq!(nombre_en_disco(4, "003.jpg"), "004_003.jpg");
        let r = nombre_reducido("001_7M200032.jpg", 1280, "webp");
        assert_eq!(r, "001_7M200032_1280px.webp");
        assert_eq!(nombre_reducido(&r, 1280, "webp"), r, "un reintento no acumula sufijos");
        assert_eq!(nombre_original(&r), "001_7M200032.webp");
        assert_eq!(nombre_original("001_foto_px.jpg"), "001_foto_px.jpg");
        assert_eq!(extension("https://x/h/a;xres=1280/7M.webp").as_deref(), Some("webp"));
    }

    #[test]
    fn reconoce_una_sesion_iniciada() {
        assert!(con_sesion("ipb_member_id=123; ipb_pass_hash=abc; sk=x"));
        assert!(!con_sesion("ipb_member_id=0; ipb_pass_hash=0"));
        assert!(!con_sesion("nw=1"));
        assert!(!con_sesion(""));
    }
}
