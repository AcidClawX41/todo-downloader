//! MediaFire. Las carpetas y los nombres, por su API pública:
//! <https://www.mediafire.com/developers/core_api>. El enlace del archivo solo
//! está en su página: la API no lo da sin una cuenta.

use super::*;
use serde_json::Value;

const API: &str = "https://www.mediafire.com/api/1.5";

#[derive(Debug, PartialEq)]
pub(super) enum Enlace {
    Archivo(String),
    Carpeta(String),
    /// `mediafire.com/?clave`: los antiguos no dicen cuál de las dos cosas son.
    Cualquiera(String),
}

pub(super) fn leer(url: &str) -> Option<Enlace> {
    let vale = |k: &str| (11..=31).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric());
    let r: Vec<&str> = ruta(url).split('/').filter(|x| !x.is_empty()).collect();
    let suelta = || {
        let q = url.split_once(['?', '#'])?.1.trim_start_matches('/').split(['&', '#', ',', '/', '=']).next()?;
        vale(q).then(|| q.to_string())
    };
    match r[..] {
        ["file" | "file_premium" | "download" | "view" | "listen" | "watch", k, ..] if vale(k) => Some(Enlace::Archivo(k.into())),
        ["folder", k, ..] if vale(k) => Some(Enlace::Carpeta(k.into())),
        ["download.php" | "i" | "view" | "file"] => suelta().map(Enlace::Archivo),
        // `app.mediafire.com/clave` y `mediafire.com/clave`
        [k] if vale(k) => Some(Enlace::Cualquiera(k.into())),
        [] => suelta().map(Enlace::Cualquiera),
        _ => None,
    }
}

pub(super) async fn mirar(c: &Red<'_>, url: &str) -> Result<Hallado> {
    match leer(url).ok_or_else(cambiado)? {
        Enlace::Archivo(k) => archivo(c, &k).await,
        Enlace::Carpeta(k) => carpeta(c, &k).await,
        Enlace::Cualquiera(k) => match api(c, &format!("folder/get_info.php?folder_key={k}")).await {
            Ok(_) => carpeta(c, &k).await,
            Err(_) => archivo(c, &k).await,
        },
    }
}

async fn api(c: &Red<'_>, que: &str) -> Result<Value> {
    respuesta(c.json(c.client.get(format!("{API}/{que}&response_format=json"))).await?)
}

fn respuesta(mut v: Value) -> Result<Value> {
    let r = v["response"].take();
    if r["result"] == "Success" {
        return Ok(r);
    }
    Err(match r["error"].as_u64() {
        // Clave que no existe, mal escrita, o de algo borrado.
        Some(105 | 110 | 111 | 112) => ya_no_esta(),
        Some(114) => anyhow::anyhow!(msg_lang("es privado", "it is private")),
        Some(293) => anyhow::anyhow!(msg_lang("retirado por una reclamación de derechos", "taken down after a copyright claim")),
        _ => anyhow::anyhow!("{}", r["message"].as_str().unwrap_or("API")),
    })
}

async fn archivo(c: &Red<'_>, k: &str) -> Result<Hallado> {
    let i = api(c, &format!("file/get_info.php?quick_key={k}")).await?;
    let i = &i["file_info"];
    if i["password_protected"] == "yes" {
        return Err(con_contrasena());
    }
    let nombre = i["filename"].as_str().unwrap_or("mediafire").to_string();
    // Su propia dirección: con otra, MediaFire contesta con una redirección a
    // una página de error que parece un bloqueo.
    let pagina = i["links"]["normal_download"].as_str().map_or_else(|| format!("https://www.mediafire.com/file/{k}/x/file"), str::to_string);
    let html = c.pagina(&pagina).await?;
    let url = enlace(&html).ok_or_else(|| {
        if html.contains("captcha") && !html.contains("downloadButton") {
            anyhow::anyhow!(msg_lang("pide una prueba de «no soy un robot»: ábrelo en el navegador", "it asks for an “I am not a robot” check: open it in the browser"))
        } else {
            cambiado()
        }
    })?;
    Ok(Hallado::Archivo(Directo { url, nombre, cookie: String::new() }))
}

/// El del botón de bajar: a la vista, o en base64 en un atributo aparte.
fn enlace(html: &str) -> Option<String> {
    use base64_lite::decode;
    capture(r#"href="(https?://download[0-9]*\.mediafire\.com/[^"]+)""#, html)
        .map(|u| sin_html(&u))
        .or_else(|| decode(&capture(r#"data-scrambled-url="([^"]+)""#, html)?).filter(|u| u.starts_with("http")))
}

async fn carpeta(c: &Red<'_>, k: &str) -> Result<Hallado> {
    let i = api(c, &format!("folder/get_info.php?folder_key={k}")).await?;
    let mut todo = Recogida::default();
    let mut faltan = vec![(k.to_string(), dentro(Path::new(""), i["folder_info"]["name"].as_str().unwrap_or(k)))];
    while let Some((k, sitio)) = faltan.pop() {
        for tipo in ["files", "folders"] {
            for trozo in 1.. {
                let r = api(c, &format!("folder/get_content.php?folder_key={k}&content_type={tipo}&chunk={trozo}&chunk_size=1000&filter=public")).await?;
                let r = &r["folder_content"];
                for x in r[tipo].as_array().into_iter().flatten() {
                    if let (Some(q), Some(n)) = (x["quickkey"].as_str(), x["filename"].as_str()) {
                        todo.pon(format!("https://www.mediafire.com/file/{q}/{}/file", cifrar(n)), n, &sitio)?;
                    } else if let (Some(q), Some(n)) = (x["folderkey"].as_str(), x["name"].as_str()) {
                        faltan.push((q.into(), dentro(&sitio, n)));
                    }
                }
                if r["more_chunks"] != "yes" {
                    break;
                }
            }
        }
    }
    Ok(todo.fin())
}

/// Base64 mínimo, para no traer una dependencia por un solo enlace.
mod base64_lite {
    pub fn decode(input: &str) -> Option<String> {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut v = Vec::new();
        let (mut buf, mut bits) = (0u32, 0);
        for c in input.trim().bytes().take_while(|c| *c != b'=') {
            let Some(x) = T.iter().position(|t| *t == c) else { continue };
            buf = buf << 6 | x as u32;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                v.push((buf >> bits) as u8);
            }
        }
        String::from_utf8(v).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_entienden_los_enlaces_nuevos_y_los_antiguos() {
        let (a, c, q) = (|k: &str| Enlace::Archivo(k.into()), |k: &str| Enlace::Carpeta(k.into()), |k: &str| Enlace::Cualquiera(k.into()));
        for (u, e) in [
            ("https://www.mediafire.com/file/abcdefghij12345/una_cosa.7z/file", a("abcdefghij12345")),
            ("https://www.mediafire.com/file_premium/abcdefghij12345/x/file", a("abcdefghij12345")),
            ("http://www.mediafire.com/download.php?abcdefghij12345", a("abcdefghij12345")),
            ("https://www.mediafire.com/folder/abcdefghij123/tools_and_utilities", c("abcdefghij123")),
            ("https://app.mediafire.com/abcdefghij123", q("abcdefghij123")),
            ("http://www.mediafire.com/?abcdefghij123", q("abcdefghij123")),
            ("http://www.mediafire.com/#abcdefghij123", q("abcdefghij123")),
        ] {
            assert_eq!(leer(u), Some(e), "{u}");
        }
        assert_eq!(leer("https://www.mediafire.com/upgrade/registration.php?pid=free"), None);
        assert_eq!(leer("https://www.mediafire.com/?utm_source=x"), None);
    }

    #[test]
    fn el_enlace_sale_del_boton_en_sus_dos_formas() {
        let u = "https://download1591.mediafire.com/7o0kv/abcdefghij12345/a.7z";
        assert_eq!(enlace(&format!(r#"<a aria-label="Download file" href="{u}?a=1&amp;b=2" id="downloadButton">"#)), Some(format!("{u}?a=1&b=2")));
        let b = "aHR0cHM6Ly9kb3dubG9hZDEubWVkaWFmaXJlLmNvbS9hL2IuN3o=";
        assert_eq!(enlace(&format!(r##"<a href="#" data-scrambled-url="{b}">"##)).as_deref(), Some("https://download1.mediafire.com/a/b.7z"));
        assert_eq!(enlace("<title>x</title>"), None);
    }

    #[test]
    fn un_error_de_la_api_se_dice_en_claro() {
        let v = serde_json::json!({"response": {"message": "Unknown or Invalid QuickKey", "error": 110, "result": "Error"}});
        assert_eq!(respuesta(v).unwrap_err().to_string(), ya_no_esta().to_string());
    }
}
