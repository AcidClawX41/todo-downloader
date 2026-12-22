//! Bajar los motores (yt-dlp, gallery-dl, FFmpeg, Deno) comprobando que lo que
//! llega es lo que publicó su proyecto, y sin perder el que ya funcionaba.
//!
//! LO QUE NO CUBRE: la huella sale del mismo sitio que el archivo. Protege de
//! una descarga corrupta o cambiada por el camino, no de que alguien se haga
//! con la cuenta del proyecto.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use ring::digest;
use tokio::io::AsyncWriteExt;

use crate::msg_lang;

/// Dónde publica cada proyecto las huellas de sus archivos.
fn sumas(url: &str) -> Option<String> {
    let carpeta = url.rsplit_once('/')?.0;
    if url.contains("/yt-dlp/yt-dlp/") {
        Some(format!("{carpeta}/SHA2-256SUMS"))
    } else if url.contains("/yt-dlp/FFmpeg-Builds/") {
        Some(format!("{carpeta}/checksums.sha256"))
    } else if url.contains("/denoland/deno/") {
        Some(format!("{url}.sha256sum"))
    } else {
        None
    }
}

/// La huella de `nombre` dentro de un archivo de sumas. Deno publica la de
/// Windows con otro formato (`Hash : …`), y ahí solo hay una.
fn huella_de(texto: &str, nombre: &str) -> Option<String> {
    let es = |p: &&str| p.len() == 64 && p.bytes().all(|b| b.is_ascii_hexdigit());
    let una = |l: &str| l.split_whitespace().find(es).map(str::to_ascii_lowercase);
    texto
        .lines()
        .filter(|l| l.split_whitespace().last().is_some_and(|u| u.trim_start_matches('*') == nombre))
        .find_map(una)
        .or_else(|| texto.lines().filter(|l| l.trim_start().starts_with("Hash")).find_map(una))
}

/// Lo mismo, según la API de GitHub, que calcula la de todo lo que se sube.
fn huella_de_api(v: &serde_json::Value, nombre: &str) -> Option<String> {
    let a = v["assets"].as_array()?.iter().find(|a| a["name"] == nombre)?;
    Some(a["digest"].as_str()?.strip_prefix("sha256:")?.to_ascii_lowercase())
}

/// La huella que debe tener lo que hay en `url`. `None` si su proyecto no la
/// publica y GitHub no la da; un error, si la publica pero no se ha podido leer.
async fn esperada(client: &reqwest::Client, url: &str) -> Result<Option<String>> {
    let nombre = url.rsplit('/').next().unwrap_or("");
    let pedir = |u: String| client.get(u).timeout(Duration::from_secs(20)).send();
    if let Some(s) = sumas(url) {
        let texto = async { pedir(s).await?.error_for_status()?.text().await }.await;
        let h = texto.ok().and_then(|t| huella_de(&t, nombre));
        return h.map(Some).context(msg_lang(
            "no se ha podido leer la huella que publica su proyecto, y sin ella no se instala: prueba otra vez",
            "the checksum its project publishes could not be read, and without it nothing is installed: try again",
        ));
    }
    // https://github.com/<dueño>/<proyecto>/releases/…
    let mut p = url.split('/').skip(3);
    let (Some(d), Some(q)) = (p.next(), p.next()) else { return Ok(None) };
    let api = async {
        let r = pedir(format!("https://api.github.com/repos/{d}/{q}/releases/latest")).await?;
        r.error_for_status()?.json::<serde_json::Value>().await
    };
    Ok(api.await.ok().and_then(|v| huella_de_api(&v, nombre)))
}

/// Baja `url` a `dest` si su huella es la que debe. Devuelve si se ha podido
/// comprobar.
pub async fn bajar(client: &reqwest::Client, url: &str, dest: &Path, progreso: impl Fn(f32)) -> Result<bool> {
    if let Some(d) = dest.parent() {
        tokio::fs::create_dir_all(d).await?;
    }
    let tmp = PathBuf::from(format!("{}.part", dest.display()));
    // Dos veces: si publican una versión nueva entre leer la huella y bajar el
    // archivo, no coinciden, y a la segunda sí.
    for ultima in [false, true] {
        let debe = esperada(client, url).await?;
        let tiene = a_disco(client, url, &tmp, &progreso).await;
        let bien = match (&tiene, &debe) {
            (Ok(t), Some(d)) => t == d,
            (r, _) => r.is_ok(),
        };
        if bien {
            tokio::fs::rename(&tmp, dest).await?;
            return Ok(debe.is_some());
        }
        let _ = tokio::fs::remove_file(&tmp).await;
        tiene?;
        if ultima {
            break;
        }
    }
    bail!(msg_lang(
        "lo descargado no coincide con la huella que publica su proyecto: se ha borrado y no se instala",
        "what was downloaded does not match the checksum its project publishes: it was deleted and is not installed",
    ))
}

async fn a_disco(client: &reqwest::Client, url: &str, tmp: &Path, progreso: &impl Fn(f32)) -> Result<String> {
    let mut r = client.get(url).send().await?;
    if !r.status().is_success() {
        bail!("HTTP {}", r.status().as_u16());
    }
    let total = r.content_length().unwrap_or(0);
    let mut f = tokio::fs::File::create(tmp).await?;
    let mut h = digest::Context::new(&digest::SHA256);
    let mut van = 0;
    while let Some(c) = r.chunk().await? {
        h.update(&c);
        f.write_all(&c).await?;
        van += c.len() as u64;
        if total > 0 {
            progreso(van as f32 / total as f32);
        }
    }
    f.flush().await?;
    Ok(h.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

/// Con otro nombre delante del suyo: en Windows la extensión tiene que seguir
/// siendo `.exe` para poder arrancarlo.
fn con_prefijo(dest: &Path, p: &str) -> PathBuf {
    dest.with_file_name(format!("{p}{}", dest.file_name().unwrap_or_default().to_string_lossy()))
}

/// Baja un programa suelto y lo pone en su sitio SOLO si arranca. El de antes se
/// guarda al lado (`anterior-…`), por si el nuevo da problemas.
pub async fn instalar(client: &reqwest::Client, url: &str, dest: &Path, progreso: impl Fn(f32)) -> Result<bool> {
    let nuevo = con_prefijo(dest, "nuevo-");
    let comprobado = bajar(client, url, &nuevo, progreso).await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&nuevo, std::fs::Permissions::from_mode(0o755))?;
    }
    if !crate::verify_tool(&nuevo).await {
        let _ = tokio::fs::remove_file(&nuevo).await;
        bail!(msg_lang(
            "el programa descargado no arranca: se deja el que había",
            "the downloaded program does not start: the one you had is kept",
        ));
    }
    relevar(&nuevo, dest)?;
    Ok(comprobado)
}

fn relevar(nuevo: &Path, dest: &Path) -> Result<()> {
    if dest.exists() {
        // Apartarlo, y no escribir encima: en Windows un programa en marcha se
        // puede cambiar de nombre, pero no sustituir.
        std::fs::rename(dest, con_prefijo(dest, "anterior-")).context(msg_lang(
            "el motor está en uso: espera a que acaben las descargas",
            "the engine is in use: wait for the downloads to finish",
        ))?;
    }
    if let Err(e) = std::fs::rename(nuevo, dest) {
        let _ = std::fs::rename(con_prefijo(dest, "anterior-"), dest);
        return Err(e.into());
    }
    Ok(())
}

/// Para las pruebas que salen a internet. `TD_CA` añade certificados raíz, para
/// redes que ponen el suyo.
#[cfg(test)]
pub fn cliente_de_prueba() -> reqwest::Client {
    let mut c = reqwest::Client::builder().user_agent("TodoDownloader");
    if let Some(ca) = std::env::var_os("TD_CA") {
        for x in reqwest::Certificate::from_pem_bundle(&std::fs::read(ca).unwrap()).unwrap() {
            c = c.add_root_certificate(x);
        }
    }
    c.build().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "64dc23fcd1838b1c085d20b4e60c63add7d8847f93348f58f28dc91ddf9a07cf";
    const B: &str = "4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6";

    #[test]
    fn la_huella_se_lee_en_los_formatos_que_publican() {
        let t = format!("{A}  yt-dlp\n{B}  yt-dlp.exe\n");
        assert_eq!(huella_de(&t, "yt-dlp").as_deref(), Some(A));
        assert_eq!(huella_de(&t, "yt-dlp.exe").as_deref(), Some(B));
        // La de otro archivo no vale.
        assert_eq!(huella_de(&t, "yt-dlp_macos"), None);
        assert_eq!(huella_de(&format!("{B} *deno.zip"), "deno.zip").as_deref(), Some(B));
        let win = format!("\r\nAlgorithm : SHA256\r\nHash      : {}\r\nPath      : C:\\a\\deno.zip\r\n", A.to_uppercase());
        assert_eq!(huella_de(&win, "deno.zip").as_deref(), Some(A));
        assert_eq!(huella_de("<html>Not Found</html>", "yt-dlp"), None);
        let v = serde_json::json!({"assets": [{"name": "x", "digest": null}, {"name": "gallery-dl_linux", "digest": format!("sha256:{A}")}]});
        assert_eq!(huella_de_api(&v, "gallery-dl_linux").as_deref(), Some(A));
        assert_eq!(huella_de_api(&v, "x"), None);
    }

    #[test]
    fn el_motor_de_antes_no_se_pierde() {
        let d = std::env::temp_dir().join(format!("td-motores-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let dest = d.join("motor.exe");
        let nuevo = con_prefijo(&dest, "nuevo-");
        let lee = |n: &str| std::fs::read_to_string(d.join(n)).ok();
        for v in ["uno", "dos", "tres"] {
            std::fs::write(&nuevo, v).unwrap();
            relevar(&nuevo, &dest).unwrap();
        }
        assert_eq!((lee("motor.exe").as_deref(), lee("anterior-motor.exe").as_deref()), (Some("tres"), Some("dos")));
        // Falta el nuevo: el que había vuelve a su sitio.
        assert!(relevar(&nuevo, &dest).is_err());
        assert_eq!(lee("motor.exe").as_deref(), Some("tres"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// `cargo test -- --ignored los_motores_de_verdad`: baja los de verdad.
    #[tokio::test]
    #[ignore]
    async fn los_motores_de_verdad_pasan_la_comprobacion() {
        let d = std::env::temp_dir().join(format!("td-motores-red-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let c = cliente_de_prueba();
        let y = d.join("yt-dlp");
        assert!(instalar(&c, crate::ytdlp_release_url(), &y, |_| {}).await.unwrap());
        let deno = crate::motor_js::paquete().unwrap();
        assert!(bajar(&c, &deno, &d.join("deno.zip"), |_| {}).await.unwrap());
        assert!(esperada(&c, crate::ffmpeg_release_url()).await.unwrap().is_some());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
