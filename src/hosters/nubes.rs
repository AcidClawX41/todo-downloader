//! Lo que la gente comparte desde su nube: Dropbox, Google Drive y Yandex Disk.
//! Solo lo público; para lo demás está el navegador.

use super::*;
use serde_json::Value;

// ============================= Dropbox =============================

/// Con `dl=1` da el archivo; y si no lo puede dar, una página.
fn dropbox_directo(url: &str) -> String {
    let (base, q) = url.split('#').next().unwrap_or(url).split_once('?').unwrap_or((url, ""));
    let q: Vec<&str> = q.split('&').filter(|p| !p.is_empty() && !p.starts_with("dl=") && !p.starts_with("raw=")).collect();
    format!("{base}?{}dl=1", q.iter().map(|p| format!("{p}&")).collect::<String>()).replace("dropbox.com/e/scl/", "dropbox.com/scl/")
}

pub(super) async fn dropbox(c: &Red<'_>, url: &str) -> Result<Hallado> {
    let mut url = url.to_string();
    // Los antiguos no llevan la clave: la da la redirección.
    if ruta(&url).starts_with("/sh/") {
        let r = c.pedir(c.client.get(&url)).await?;
        if r.status().as_u16() == 404 || r.url().path().starts_with("/sh/") {
            return Err(ya_no_esta());
        }
        url = r.url().to_string();
    }
    // Una carpeta también se deja bajar entera en un zip, pero sin poder
    // reanudar ni elegir: se mira antes si lo es.
    if ruta(&url).starts_with("/scl/fo/") {
        if let Some(h) = dropbox_carpeta(c, &url).await? {
            return Ok(h);
        }
    }
    let directo = dropbox_directo(&url);
    let r = c.pedir(c.client.get(&directo)).await?;
    if r.status().as_u16() == 404 || r.status().as_u16() == 410 {
        return Err(ya_no_esta());
    }
    if es_pagina(&r) || !r.status().is_success() {
        bail!(msg_lang("no lo da sin entrar: es privado, lo han quitado o ha pasado su límite de tráfico", "it is not given without signing in: private, removed, or over its traffic limit"));
    }
    let nombre = nombre_de(&r).unwrap_or_else(|| descifrar(ruta(&url).rsplit('/').next().unwrap_or("dropbox")));
    Ok(Hallado::Archivo(Directo { url: directo, nombre, cookie: String::new() }))
}

/// `None` si el enlace es de un archivo de dentro de la carpeta.
async fn dropbox_carpeta(c: &Red<'_>, url: &str) -> Result<Option<Hallado>> {
    let p: Vec<String> = ruta(url).split('/').skip(3).map(descifrar).collect();
    let (Some(k), Some(h)) = (p.first(), p.get(1)) else { return Err(cambiado()) };
    let clave = parametro(url, "rlkey").unwrap_or_default();
    // Su página lleva una marca contra peticiones falsas: va en la galleta y
    // repetida en el formulario.
    let r = c.pedir(c.client.head("https://www.dropbox.com/")).await?;
    let galletas: Vec<String> = r
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| Some(v.to_str().ok()?.split(';').next()?.to_string()))
        .collect();
    let marca = galletas.iter().find_map(|g| g.strip_prefix("t=")).ok_or_else(cambiado)?;

    let mut todo = Recogida::default();
    let mut faltan = vec![(h.clone(), String::new(), PathBuf::new())];
    let mut primera = true;
    while let Some((h, dentro_de, padre)) = faltan.pop() {
        let mut vale = String::new();
        loop {
            let mut campos = vec![
                ("is_xhr", "true"), ("t", marca), ("sub_path", &dentro_de), ("link_key", k),
                ("secure_hash", &h), ("rlkey", &clave), ("link_type", "s"),
            ];
            if !vale.is_empty() {
                campos.push(("voucher", &vale));
            }
            let cuerpo: Vec<String> = campos.iter().map(|(k, v)| format!("{k}={}", cifrar(v))).collect();
            let r = c
                .client
                .post("https://www.dropbox.com/list_shared_link_folder_entries")
                .header("cookie", galletas.join("; "))
                .header("origin", "https://www.dropbox.com")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(cuerpo.join("&"));
            let r = c.pedir(r).await?;
            if !r.status().is_success() {
                // Un archivo suelto de una carpeta contesta así.
                if primera && p.len() > 2 {
                    return Ok(None);
                }
                return Err(ya_no_esta());
            }
            let v: Value = serde_json::from_str(&r.text().await?).map_err(|_| cambiado())?;
            let Some(nombre) = v["folder"]["filename"].as_str() else { return Ok(None) };
            primera = false;
            let sitio = dentro(&padre, nombre);
            let huellas = v["share_tokens"].as_array().into_iter().flatten();
            for (x, t) in v["entries"].as_array().into_iter().flatten().zip(huellas) {
                let (Some(n), Some(href)) = (x["filename"].as_str(), x["href"].as_str()) else { continue };
                if x["is_dir"] == true {
                    let Some(h) = t["secureHash"].as_str() else { continue };
                    let en = t["subPath"].as_str().map_or_else(|| format!("{dentro_de}/{n}"), str::to_string);
                    faltan.push((h.into(), en, sitio.clone()));
                } else {
                    todo.pon(href.into(), n, &sitio)?;
                }
            }
            let otra = v["next_request_voucher"].as_str().unwrap_or("");
            if v["has_more_entries"] != true || otra.is_empty() || otra == vale {
                break;
            }
            vale = otra.into();
        }
    }
    // Copiado mientras se miraba uno: se quería ese.
    if let Some(n) = parametro(url, "preview") {
        if let Some(i) = todo.0.iter().position(|x| x.nombre == n) {
            todo.0 = vec![todo.0.swap_remove(i)];
        }
    }
    Ok(Some(todo.fin()))
}

// ============================= Google Drive =============================

#[derive(Debug, PartialEq)]
pub(super) enum Drive {
    Archivo(String),
    Carpeta(String),
    /// Un documento de Google no es un archivo: se pide en el formato de Office.
    Documento(&'static str, String),
}

pub(super) fn drive_leer(url: &str) -> Option<Drive> {
    let vale = |k: &str| (19..=80).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    let r: Vec<&str> = ruta(url).split('/').filter(|x| !x.is_empty()).collect();
    let tras = |que: &str| r.iter().position(|x| *x == que).and_then(|i| r.get(i + 1)).filter(|k| vale(k)).map(|k| k.to_string());
    match r.first().copied()? {
        "drive" => tras("folders").map(Drive::Carpeta),
        "folderview" | "embeddedfolderview" => parametro(url, "id").filter(|k| vale(k)).map(Drive::Carpeta),
        "file" => tras("d").map(Drive::Archivo),
        "open" | "uc" | "download" => parametro(url, "id").filter(|k| vale(k)).map(Drive::Archivo),
        "document" => tras("d").map(|k| Drive::Documento("document", k)),
        "spreadsheets" => tras("d").map(|k| Drive::Documento("spreadsheets", k)),
        "presentation" => tras("d").map(|k| Drive::Documento("presentation", k)),
        _ => None,
    }
}

/// Los archivos de antes de 2021 piden una segunda clave, que va en el enlace.
fn drive_clave(url: &str) -> String {
    parametro(url, "resourcekey").map_or(String::new(), |k| format!("&resourcekey={}", cifrar(&k)))
}

pub(super) async fn drive(c: &Red<'_>, url: &str) -> Result<Hallado> {
    let clave = drive_clave(url);
    let directo = match drive_leer(url).ok_or_else(cambiado)? {
        Drive::Carpeta(k) => return drive_carpeta(c, &k, &clave).await,
        // `confirm`: que ya se sabe que no lo ha mirado su antivirus. Es el
        // botón «descargar de todas formas» de los de más de 100 MB.
        Drive::Archivo(k) => format!("https://drive.usercontent.google.com/download?id={k}&export=download&confirm=t{clave}"),
        Drive::Documento("presentation", k) => format!("https://docs.google.com/presentation/d/{k}/export/pptx"),
        Drive::Documento(que, k) => {
            format!("https://docs.google.com/{que}/d/{k}/export?format={}", if que == "document" { "docx" } else { "xlsx" })
        }
    };
    let r = c.pedir(c.client.get(&directo)).await?;
    let codigo = r.status().as_u16();
    if es_pagina(&r) || !r.status().is_success() {
        let privado = codigo == 401 || r.url().host_str() == Some("accounts.google.com");
        let html = r.text().await.unwrap_or_default();
        return Err(match drive_leer(url) {
            // `open?id=` no dice si es una carpeta.
            Some(Drive::Archivo(k)) if ruta(url) == "/open" => return drive_carpeta(c, &k, &clave).await,
            _ if codigo == 404 => ya_no_esta(),
            _ if privado => anyhow::anyhow!(msg_lang("es privado: hace falta que lo compartan con «cualquiera que tenga el enlace»", "it is private: it has to be shared with “anyone with the link”")),
            _ => drive_fallo(&html),
        });
    }
    let nombre = nombre_de(&r).unwrap_or_else(|| "drive".into());
    Ok(Hallado::Archivo(Directo { url: directo, nombre, cookie: String::new() }))
}

fn drive_fallo(html: &str) -> anyhow::Error {
    let h = html.to_lowercase();
    if h.contains("quota") || h.contains("too many users") {
        return anyhow::anyhow!(msg_lang(
            "lo ha bajado demasiada gente hoy y Google lo ha parado: vuelve a probar mañana",
            "too many people downloaded it today and Google has paused it: try again tomorrow"
        ));
    }
    anyhow::anyhow!(msg_lang("no se deja descargar: quien lo comparte lo tiene desactivado", "it cannot be downloaded: whoever shares it has turned that off"))
}

async fn drive_carpeta(c: &Red<'_>, k: &str, clave: &str) -> Result<Hallado> {
    let mut todo = Recogida::default();
    let mut faltan = vec![(k.to_string(), clave.to_string(), PathBuf::new())];
    // Un acceso directo puede llevar a una carpeta que contiene la primera.
    let mut vistas = std::collections::HashSet::new();
    while let Some((k, clave, padre)) = faltan.pop() {
        if !vistas.insert(k.clone()) {
            continue;
        }
        let r = c.pedir(c.client.get(format!("https://drive.google.com/embeddedfolderview?id={k}{clave}"))).await?;
        if !r.status().is_success() || r.url().host_str() != Some("drive.google.com") {
            if vistas.len() == 1 {
                bail!(msg_lang("la carpeta no existe o es privada", "the folder does not exist or is private"));
            }
            continue;
        }
        let (nombre, v) = drive_listado(&r.text().await?);
        let sitio = dentro(&padre, &nombre);
        for (n, u) in v {
            match drive_leer(&u) {
                Some(Drive::Carpeta(k)) => faltan.push((k, drive_clave(&u), sitio.clone())),
                Some(Drive::Archivo(_)) => todo.pon(u, &n, &sitio)?,
                Some(Drive::Documento(que, _)) => {
                    let ext = match que {
                        "document" => "docx",
                        "spreadsheets" => "xlsx",
                        _ => "pptx",
                    };
                    todo.pon(u, &format!("{n}.{ext}"), &sitio)?;
                }
                None => {}
            }
        }
    }
    Ok(todo.fin())
}

/// El título, y cada cosa con su nombre y su enlace.
fn drive_listado(html: &str) -> (String, Vec<(String, String)>) {
    let titulo = capture(r"(?s)<title>(.*?)</title>", html).map_or("drive".into(), |t| sin_html(t.trim()));
    let v = html
        .split(r#"class="flip-entry""#)
        .skip(1)
        .filter_map(|x| {
            let u = capture(r#"href="(https://(?:drive|docs)\.google\.com/[^"]+)""#, x)?;
            Some((sin_html(capture(r#"(?s)flip-entry-title">(.*?)</div>"#, x)?.trim()), sin_html(&u)))
        })
        .collect();
    (titulo, v)
}

// ============================= Yandex Disk =============================
//
// Su API pública: <https://yandex.com/dev/disk/api/reference/public.html>

const YANDEX: &str = "https://cloud-api.yandex.net/v1/disk/public/resources";

/// La clave de lo compartido, y qué se quiere de dentro.
fn yandex_leer(url: &str) -> Option<(String, String)> {
    let r: Vec<&str> = ruta(url).split('/').filter(|x| !x.is_empty()).collect();
    let resto = r.get(2..)?.iter().map(|x| format!("/{}", descifrar(x))).collect::<String>();
    Some((format!("https://{}/{}/{}", host_of(url)?, r[0], r[1]), resto))
}

pub(super) async fn yandex(c: &Red<'_>, url: &str) -> Result<Hallado> {
    let (clave, en) = yandex_leer(url).ok_or_else(cambiado)?;
    let mut todo = Recogida::default();
    let mut faltan = vec![(en, PathBuf::new())];
    while let Some((en, padre)) = faltan.pop() {
        for desde in (0..).step_by(1000) {
            let que = if en.is_empty() { String::new() } else { format!("&path={}", cifrar(&en)) };
            let v = c.json(c.client.get(format!("{YANDEX}?public_key={}{que}&limit=1000&offset={desde}", cifrar(&clave)))).await?;
            let nombre = match (v["error"].as_str(), v["name"].as_str()) {
                (Some(e), _) if e.contains("NotFound") => return Err(ya_no_esta()),
                (Some(e), _) if e.contains("Password") => return Err(con_contrasena()),
                (Some(e), _) => bail!("{}", v["description"].as_str().unwrap_or(e)),
                (_, n) => n.unwrap_or("yandex"),
            };
            if v["type"] == "file" {
                let url = v["file"].as_str().ok_or_else(cambiado)?.to_string();
                return Ok(Hallado::Archivo(Directo { url, nombre: nombre.into(), cookie: String::new() }));
            }
            let sitio = dentro(&padre, nombre);
            let items = v["_embedded"]["items"].as_array().map_or(&[][..], |a| a);
            for x in items {
                let (Some(n), Some(p)) = (x["name"].as_str(), x["path"].as_str()) else { continue };
                if x["type"] == "dir" {
                    faltan.push((p.into(), sitio.clone()));
                } else {
                    let p: String = p.split('/').skip(1).map(|x| format!("/{}", cifrar(x))).collect();
                    todo.pon(format!("{clave}{p}"), n, &sitio)?;
                }
            }
            if items.len() < 1000 {
                break;
            }
        }
    }
    Ok(todo.fin())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dropbox_se_le_pide_el_archivo_y_no_su_pagina() {
        assert_eq!(dropbox_directo("https://www.dropbox.com/s/ab/x.mp4"), "https://www.dropbox.com/s/ab/x.mp4?dl=1");
        assert_eq!(
            dropbox_directo("https://www.dropbox.com/e/scl/fi/r2/D.MP4?dl=0&rlkey=wc&raw=1#x"),
            "https://www.dropbox.com/scl/fi/r2/D.MP4?rlkey=wc&dl=1"
        );
    }

    #[test]
    fn de_drive_se_distinguen_archivos_carpetas_y_documentos() {
        let k = "1AbCdEfGhIjKlMnOpQrStUvWxYz012345";
        for (u, d) in [
            (format!("https://drive.google.com/file/d/{k}/view?usp=sharing"), Drive::Archivo(k.into())),
            (format!("https://drive.google.com/open?id={k}"), Drive::Archivo(k.into())),
            (format!("https://drive.google.com/uc?export=download&id={k}"), Drive::Archivo(k.into())),
            (format!("https://drive.google.com/drive/folders/{k}?usp=sharing"), Drive::Carpeta(k.into())),
            (format!("https://drive.google.com/drive/u/1/folders/{k}"), Drive::Carpeta(k.into())),
            (format!("https://docs.google.com/document/d/{k}/edit"), Drive::Documento("document", k.into())),
        ] {
            assert_eq!(drive_leer(&u), Some(d), "{u}");
        }
        assert_eq!(drive_leer("https://docs.google.com/document/u/0/"), None);
        assert_eq!(drive_clave("https://drive.google.com/file/d/x/view?usp=1&resourcekey=0-a_b"), "&resourcekey=0-a_b");
    }

    #[test]
    fn se_lee_el_listado_de_una_carpeta_de_drive() {
        let html = r#"<title>Mis &amp; tus fotos</title><div class="flip-entry" id="entry-1a"><div class="flip-entry-info">
            <a href="https://drive.google.com/file/d/1a/view?usp=drive_web&amp;resourcekey=0-x" target="_blank"><div class="flip-entry-title">uno &quot;1&quot;.jpg</div></a></div></div>
            <div class="flip-entry" id="entry-1b"><a href="https://drive.google.com/drive/folders/1b"><div class="flip-entry-title">dentro</div></a></div>"#;
        let (t, v) = drive_listado(html);
        assert_eq!(t, "Mis & tus fotos");
        assert_eq!(v[0], ("uno \"1\".jpg".into(), "https://drive.google.com/file/d/1a/view?usp=drive_web&resourcekey=0-x".into()));
        assert_eq!(v[1], ("dentro".into(), "https://drive.google.com/drive/folders/1b".into()));
    }

    #[test]
    fn de_yandex_se_saca_la_clave_y_lo_de_dentro() {
        let k = "https://disk.yandex.com/d/PvQ";
        assert_eq!(yandex_leer("https://disk.yandex.com/d/PvQ?x=1"), Some((k.into(), "".into())));
        assert_eq!(yandex_leer("https://disk.yandex.com/d/PvQ/una%20carpeta/a.opus"), Some((k.into(), "/una carpeta/a.opus".into())));
        assert_eq!(yandex_leer("https://disk.yandex.com/d"), None);
    }
}
