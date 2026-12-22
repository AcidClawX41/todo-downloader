//! El motor de JavaScript que YouTube obliga a tener.
//!
//! YouTube esconde las direcciones de sus formatos detrás de un cálculo en
//! JavaScript. Desde noviembre de 2025 yt-dlp ya no lo resuelve solo: pide un
//! motor aparte (Deno, Node, Bun o QuickJS), y sin él faltan calidades. Solo
//! busca Deno por su cuenta, así que aquí se mira qué hay y se le dice.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Motor {
    /// Como lo llama yt-dlp: `deno`, `node`, `bun`, `quickjs`.
    pub tipo: &'static str,
    /// Vacía = está en el PATH.
    pub ruta: String,
}

impl Motor {
    pub fn args(&self) -> Vec<String> {
        let v = if self.ruta.is_empty() { self.tipo.to_string() } else { format!("{}:{}", self.tipo, self.ruta) };
        vec![OPCION.into(), v]
    }
}

pub const OPCION: &str = "--js-runtimes";

/// yt-dlp anteriores a noviembre de 2025 no conocen la opción y se niegan a
/// arrancar. Tampoco la necesitan: se repite sin ella.
pub fn no_la_conoce(error: &str) -> bool {
    error.contains("no such option") && error.contains(OPCION)
}

pub fn sin_opcion(args: &[String]) -> Vec<String> {
    let mut v = args.to_vec();
    if let Some(i) = v.iter().position(|a| a == OPCION) {
        v.drain(i..(i + 2).min(v.len()));
    }
    v
}

pub fn ruta_propia(bin: &Path) -> PathBuf {
    bin.join(if cfg!(windows) { "deno.exe" } else { "deno" })
}

/// El primero que sirva: el nuestro, y luego los del sistema por el orden de
/// preferencia de yt-dlp. `version` ejecuta `programa --version`.
pub fn buscar(bin: &Path, version: impl Fn(&str) -> Option<String>) -> Option<Motor> {
    let propio = ruta_propia(bin);
    if propio.is_file() {
        return Some(Motor { tipo: "deno", ruta: propio.to_string_lossy().into_owned() });
    }
    // Las versiones mínimas que admite yt-dlp 2026.12.
    [("deno", (2, 3)), ("node", (22, 0)), ("bun", (1, 3))]
        .into_iter()
        .find(|(p, min)| version(p).as_deref().and_then(numeros).is_some_and(|v| v >= *min))
        .map(|(tipo, _)| Motor { tipo, ruta: String::new() })
}

/// «deno 2.6.1 (stable…)», «v22.4.0» → (2, 6), (22, 4).
fn numeros(texto: &str) -> Option<(u32, u32)> {
    let t = texto.split_whitespace().find(|p| p.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit()))?;
    let mut n = t.trim_start_matches('v').split('.').map(|p| p.parse::<u32>().ok());
    Some((n.next()??, n.next()??))
}

/// El paquete oficial para este ordenador, o `None` si no publican ninguno.
pub fn paquete() -> Option<String> {
    let sistema = match (std::env::consts::OS, std::env::consts::ARCH) {
        // No hay para Windows ARM en todas las versiones, y ahí el normal va
        // con la emulación.
        ("windows", _) => "x86_64-pc-windows-msvc",
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("macos", _) => "x86_64-apple-darwin",
        _ => return None,
    };
    Some(format!("https://github.com/denoland/deno/releases/latest/download/deno-{sistema}.zip"))
}

/// Saca el ejecutable del paquete, que solo trae ese archivo.
pub fn extraer(zip: &Path, bin: &Path) -> anyhow::Result<PathBuf> {
    let mut a = zip::ZipArchive::new(std::fs::File::open(zip)?)?;
    let destino = ruta_propia(bin);
    let nombre = destino.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut de = a.by_name(&nombre)?;
    // Con otro nombre hasta que esté entero: si se corta, no queda un «deno»
    // roto que parezca instalado.
    let tmp = bin.join("deno.tmp");
    std::io::copy(&mut de, &mut std::fs::File::create(&tmp)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::rename(&tmp, &destino)?;
    Ok(destino)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_elige_uno_que_yt_dlp_acepte() {
        let nada = Path::new("/no/existe");
        let con = |v: &'static [(&str, &str)]| buscar(nada, |p| v.iter().find(|(n, _)| *n == p).map(|(_, s)| s.to_string())).map(|m| m.tipo);
        assert_eq!(con(&[("deno", "deno 2.6.1 (stable, release)"), ("node", "v24.1.0")]), Some("deno"));
        assert_eq!(con(&[("deno", "deno 1.46.0"), ("node", "v22.4.0")]), Some("node"));
        assert_eq!(con(&[("node", "v18.19.0")]), None);
        assert_eq!(con(&[]), None);
    }

    #[test]
    fn un_yt_dlp_antiguo_se_repite_sin_la_opcion() {
        assert!(no_la_conoce("yt-dlp: error: no such option: --js-runtimes"));
        assert!(!no_la_conoce("no such option: --plugin-dirs"));
        let a: Vec<String> = ["-f", "b", "--js-runtimes", "node", "--", "u"].map(String::from).into();
        assert_eq!(sin_opcion(&a), ["-f", "b", "--", "u"]);
        assert_eq!(sin_opcion(&a[..2]), ["-f", "b"]);
    }
}
