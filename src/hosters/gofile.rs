//! GoFile. Se entra como invitado, igual que su página, y cada petición va
//! firmada con lo que calcula su `wt.obf.js`. Esa firma la cambian de vez en
//! cuando: si deja de valer, el enlace se le pasa a gallery-dl.

use super::*;
use ring::digest;
use serde_json::Value;
use tokio::sync::Mutex;

/// La cuenta de invitado, una para toda la sesión: crear una por archivo hace
/// que GoFile corte.
static CUENTA: Mutex<Option<String>> = Mutex::const_new(None);

fn firma(ua: &str, cuenta: &str, segundos: u64) -> String {
    let texto = format!("{ua}::en-US::{cuenta}::{}::12af056dacea0b", segundos / 14_400);
    digest::digest(&digest::SHA256, texto.as_bytes()).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

async fn cuenta(c: &Red<'_>) -> Result<String> {
    let mut k = CUENTA.lock().await;
    if let Some(t) = &*k {
        return Ok(t.clone());
    }
    let v = c.json(c.client.post("https://api.gofile.io/accounts").header("user-agent", crate::UA)).await?;
    let t = v["data"]["token"].as_str().ok_or_else(cambiado)?.to_string();
    *k = Some(t.clone());
    Ok(t)
}

enum Fallo {
    Definitivo(anyhow::Error),
    Firma,
}

fn fallo(estado: &str) -> Fallo {
    Fallo::Definitivo(match estado {
        "error-notFound" => ya_no_esta(),
        "error-passwordRequired" | "error-passwordWrong" => con_contrasena(),
        "error-rateLimit" => anyhow::anyhow!(msg_lang("GoFile pide ir más despacio: prueba en unos minutos", "GoFile asks to slow down: try again in a few minutes")),
        // Con la firma que no toca contesta que hace falta ser de pago.
        _ => return Fallo::Firma,
    })
}

async fn contenido(c: &Red<'_>, id: &str, cuenta: &str, pagina: u32) -> std::result::Result<Value, Fallo> {
    let ahora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let r = c
        .client
        .get(format!("https://api.gofile.io/contents/{id}?contentFilter=&page={pagina}&pageSize=1000&sortField=name&sortDirection=1"))
        .header("user-agent", crate::UA)
        .header("x-website-token", firma(crate::UA, cuenta, ahora))
        .header("x-bl", "en-US")
        .bearer_auth(cuenta);
    let mut v = c.json(r).await.map_err(Fallo::Definitivo)?;
    if v["status"] != "ok" {
        return Err(fallo(v["status"].as_str().unwrap_or("")));
    }
    let d = v["data"].take();
    if d["canAccess"] == false {
        return Err(Fallo::Definitivo(con_contrasena()));
    }
    Ok(d)
}

pub(super) async fn mirar(c: &Red<'_>, url: &str) -> Result<Hallado> {
    let id = capture(r"/d/([A-Za-z0-9-]+)", url).ok_or_else(cambiado)?;
    let cuenta = cuenta(c).await?;
    match recorrer(c, &id, &cuenta).await {
        Ok(h) => Ok(h),
        Err(Fallo::Firma) => Ok(Hallado::GalleryDl),
        Err(Fallo::Definitivo(e)) => Err(e),
    }
}

async fn recorrer(c: &Red<'_>, id: &str, cuenta: &str) -> std::result::Result<Hallado, Fallo> {
    let mut todo = Recogida::default();
    let mut faltan = vec![(id.to_string(), PathBuf::new())];
    while let Some((id, padre)) = faltan.pop() {
        for pagina in 1.. {
            let d = contenido(c, &id, cuenta, pagina).await?;
            let nombre = d["name"].as_str().unwrap_or(&id);
            if d["type"] == "file" {
                let url = d["link"].as_str().ok_or(Fallo::Firma)?.to_string();
                return Ok(Hallado::Archivo(Directo { url, nombre: nombre.into(), cookie: format!("accountToken={cuenta}") }));
            }
            let sitio = dentro(&padre, nombre);
            // Sin `serde_json/preserve_order` el mapa sale por identificador.
            let mut v: Vec<&Value> = d["children"].as_object().into_iter().flat_map(|m| m.values()).collect();
            v.sort_by_key(|x| x["name"].as_str().unwrap_or("").to_lowercase());
            for x in &v {
                let Some(k) = x["code"].as_str().or(x["id"].as_str()) else { continue };
                if x["type"] == "folder" {
                    faltan.push((k.into(), sitio.clone()));
                } else {
                    let n = x["name"].as_str().unwrap_or(k);
                    todo.pon(format!("https://gofile.io/d/{k}"), n, &sitio).map_err(Fallo::Definitivo)?;
                }
            }
            if v.len() < 1000 {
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
    fn la_firma_es_la_de_su_pagina_y_dura_cuatro_horas() {
        let f = firma("UA", "cuenta", 1_797_958_997);
        // printf 'UA::en-US::cuenta::124858::12af056dacea0b' | sha256sum
        assert_eq!(f, "c3c3e130519086432cb1a9f3cadad084d2e2da3ad4af09ec22f0e68fbbffaafc");
        assert_eq!(f, firma("UA", "cuenta", 1_797_958_997 - 1_797_958_997 % 14_400));
        assert_ne!(f, firma("UA", "cuenta", 1_797_958_997 + 14_400));
    }

    #[test]
    fn lo_que_no_se_reconoce_es_cosa_de_la_firma() {
        assert!(matches!(fallo("error-notPremium"), Fallo::Firma));
        assert!(matches!(fallo("error-notFound"), Fallo::Definitivo(_)));
        assert!(matches!(fallo("error-passwordRequired"), Fallo::Definitivo(_)));
    }
}
