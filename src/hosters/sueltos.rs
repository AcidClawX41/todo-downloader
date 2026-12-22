//! Pixeldrain, SendSpace y 1fichier.

use super::*;

// ============================= Pixeldrain =============================
//
// API pública y sin cuenta: <https://pixeldrain.com/api>

pub(super) async fn pixeldrain(c: &Red<'_>, url: &str) -> Result<Hallado> {
    let base = "https://pixeldrain.com/api";
    let id = capture(r"^/(?:u|l|api/file|api/list)/([A-Za-z0-9_-]+)", ruta(url)).ok_or_else(cambiado)?;
    let es_lista = ruta(url).starts_with("/l/") || ruta(url).starts_with("/api/list/");
    let v = c.json(c.client.get(if es_lista { format!("{base}/list/{id}") } else { format!("{base}/file/{id}/info") })).await?;
    if v["success"] == false {
        return Err(match v["value"].as_str() {
            Some("not_found") => ya_no_esta(),
            o => anyhow::anyhow!("{}", v["message"].as_str().or(o).unwrap_or("API")),
        });
    }
    if !es_lista {
        // Lo que limita a quien no paga lo dice aquí, no al bajar.
        if v["availability"].as_str().is_some_and(|a| a.contains("captcha")) {
            bail!(msg_lang("pide una prueba de «no soy un robot»: ábrelo en el navegador", "it asks for an “I am not a robot” check: open it in the browser"));
        }
        let nombre = v["name"].as_str().unwrap_or(&id).to_string();
        return Ok(Hallado::Archivo(Directo { url: format!("{base}/file/{id}?download"), nombre, cookie: String::new() }));
    }
    let mut todo = Recogida::default();
    let sitio = dentro(Path::new(""), v["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or(&id));
    for x in v["files"].as_array().into_iter().flatten() {
        if let Some(k) = x["id"].as_str() {
            todo.pon(format!("https://pixeldrain.com/u/{k}"), x["name"].as_str().unwrap_or(k), &sitio)?;
        }
    }
    Ok(todo.fin())
}

// ============================= SendSpace =============================

pub(super) async fn sendspace(c: &Red<'_>, url: &str) -> Result<Hallado> {
    let r = c.pedir(c.client.get(url)).await?;
    if r.status().as_u16() == 404 {
        return Err(ya_no_esta());
    }
    let html = r.text().await?;
    let (url, nombre) = sendspace_leer(&html).ok_or_else(|| {
        if html.contains("captcha") {
            anyhow::anyhow!(msg_lang("pide una prueba de «no soy un robot»: ábrelo en el navegador", "it asks for an “I am not a robot” check: open it in the browser"))
        } else {
            ya_no_esta()
        }
    })?;
    Ok(Hallado::Archivo(Directo { url, nombre, cookie: String::new() }))
}

fn sendspace_leer(html: &str) -> Option<(String, String)> {
    let boton = capture(r#"(<a[^>]*id="download_button"[^>]*>)"#, html)?;
    let url = sin_html(&capture(r#"href="(https?://[^"]+)""#, &boton)?);
    let nombre = capture(r#"class="bgray"><b>([^<]+)<"#, html).map_or_else(|| descifrar(ruta(&url).rsplit('/').next().unwrap_or("")), |n| sin_html(&n));
    Some((url, nombre))
}

// ============================= 1fichier =============================
//
// Sin cuenta: se pide la página, se pulsa su botón y da un enlace. Entre uno y
// otro hay que esperar, y no atiende a servidores ni a algunas VPN.

/// `1fichier.com/?clave`, y el antiguo `clave.1fichier.com`.
pub(super) fn un_fichier_id(url: &str) -> Option<String> {
    let vale = |k: &str| (5..=20).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric());
    if ruta(url) != "/" {
        return None;
    }
    let h = host_of(url)?.to_ascii_lowercase();
    let h = h.strip_prefix("www.").unwrap_or(&h);
    if let Some(k) = UN_FICHIER.iter().find_map(|s| h.strip_suffix(s)?.strip_suffix('.')) {
        return vale(k).then(|| k.to_string());
    }
    url.split_once('?')?.1.split(['&', '#']).next().filter(|k| vale(k)).map(str::to_string)
}

pub(super) async fn un_fichier(c: &Red<'_>, url: &str) -> Result<Hallado> {
    let id = un_fichier_id(url).ok_or_else(cambiado)?;
    let pagina = format!("https://1fichier.com/?{id}&lg=en");
    let r = c.pedir(c.client.get(&pagina).header("cookie", "LG=en")).await?;
    if r.status().as_u16() == 404 {
        return Err(ya_no_esta());
    }
    let html = r.text().await?;
    let nombre = un_fichier_nombre(&html);
    if let Some(e) = un_fichier_fallo(&html) {
        return Err(e);
    }
    let r = c
        .client
        .post(&pagina)
        .header("cookie", "LG=en")
        .header("referer", &pagina)
        .header("content-type", "application/x-www-form-urlencoded")
        .body("");
    let html = c.pedir(r).await?.text().await?;
    match un_fichier_enlace(&html) {
        Some(url) => Ok(Hallado::Archivo(Directo { nombre: nombre.unwrap_or(id), url, cookie: String::new() })),
        None => Err(un_fichier_fallo(&html).unwrap_or_else(cambiado)),
    }
}

/// Lo que se ve de una página, en una línea.
fn a_la_vista(html: &str) -> String {
    let sin = Regex::new(r"(?is)<(script|style)\b.*?</(script|style)>|<[^>]*>").map_or_else(|_| html.into(), |r| r.replace_all(html, " ").into_owned());
    sin_html(&sin).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn un_fichier_fallo(html: &str) -> Option<anyhow::Error> {
    let t = a_la_vista(html);
    let e = |s: String| Some(anyhow::anyhow!(s));
    if t.contains("professional infrastructure detected") {
        return e(msg_lang("no atiende a servidores ni a algunas VPN: prueba sin ella", "it does not serve data centres or some VPNs: try without one").into());
    }
    if let Some(n) = capture(r"(?i)you must wait (?:at least )?(\d+) minute", &t) {
        return e(format!("{} {n} min", msg_lang("sin cuenta hay que esperar entre descargas:", "without an account you have to wait between downloads:")));
    }
    if t.contains("reserved access to the subscribers") {
        return e(msg_lang("quien lo subió solo lo da a cuentas de pago", "whoever uploaded it only gives it to paid accounts").into());
    }
    if t.contains("limited due to high demand") || t.contains("You must wait") || t.contains("already downloading") {
        return e(msg_lang("sin cuenta no hay hueco ahora mismo: prueba más tarde", "no free slot right now: try later").into());
    }
    if Regex::new(r#"<input[^>]*name="pass""#).is_ok_and(|r| r.is_match(html)) {
        return Some(con_contrasena());
    }
    None
}

fn un_fichier_nombre(html: &str) -> Option<String> {
    capture(r#"(?is)<td[^>]*class="normal"[^>]*>\s*<span[^>]*font-weight:\s*bold[^>]*>([^<]+)<"#, html).map(|n| sin_html(n.trim()))
}

fn un_fichier_enlace(html: &str) -> Option<String> {
    capture(r#"(?is)<a[^>]*href="(https?://[^"]+)"[^>]*>[^<]*(?:start your download|click here to download)"#, html)
        .or_else(|| capture(r#"href="(https?://[a-z]+-\d+\.1fichier\.com/[^"]+)""#, html))
        .map(|u| sin_html(&u))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_enlace_de_sendspace_sale_de_su_boton() {
        let html = r#"<h2 class="bgray"><b>a &amp; b.bin</b></h2><a id="download_button" class="x" href="https://fs12n4.sendspace.com/dl/e9/6b/0p/a.bin" title="x">Download</a>"#;
        assert_eq!(sendspace_leer(html), Some(("https://fs12n4.sendspace.com/dl/e9/6b/0p/a.bin".into(), "a & b.bin".into())));
        assert_eq!(sendspace_leer("<title>Free File Transfer</title>"), None);
    }

    #[test]
    fn de_1fichier_se_leen_las_dos_formas_del_enlace() {
        assert_eq!(un_fichier_id("https://1fichier.com/?abcdefghij0123456789&af=1").as_deref(), Some("abcdefghij0123456789"));
        assert_eq!(un_fichier_id("http://zrzmi0.dl4free.com/").as_deref(), Some("zrzmi0"));
        assert_eq!(un_fichier_id("https://1fichier.com/?lg=en"), None);
        assert_eq!(un_fichier_id("https://1fichier.com/dir/abcdef"), None);
    }

    #[test]
    fn lo_que_contesta_1fichier_se_dice_en_claro() {
        let f = |h: &str| un_fichier_fallo(h).map(|e| e.to_string()).unwrap_or_default();
        assert!(f(r#"<div class="ct_warn">Without subscription, you must wait 43 minutes</div>"#).contains("43 min"));
        assert!(f("<p>Accès restreint – professional <b>infrastructure</b> detected.</p>").contains("VPN"));
        assert!(!f(r#"<form><input type="password" name="pass"></form>"#).is_empty());
        assert!(un_fichier_fallo(r#"<form method="post"><input type="submit" value="Access to download"></form>"#).is_none());
        let u = "https://a-12.1fichier.com/p123456789";
        assert_eq!(un_fichier_enlace(&format!(r#"<a href="{u}" class="ok btn-general btn-orange">Click here to download the file</a>"#)).as_deref(), Some(u));
        assert_eq!(un_fichier_nombre(r#"<table><tr><td class="normal"><span style="font-weight:bold">uno &amp; dos.bin</span>"#).as_deref(), Some("uno & dos.bin"));
    }
}
