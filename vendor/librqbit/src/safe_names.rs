//! Todo Downloader: los nombres de dentro de un torrent, como se pueden guardar aquí.
//!
//! Quien hace el torrent no sabe en qué sistema se va a bajar. En Windows «Película: el
//! final?.mkv» no se puede crear, «a:b» crea un flujo oculto, «NUL» es la nada, y dos
//! nombres que solo cambian en las mayúsculas son el mismo archivo.

use std::collections::HashSet;
use std::path::PathBuf;

const MAX: usize = 255;
/// Con sitio para numerarlo.
const CUT: usize = 240;

/// Lo que mide un nombre para el sistema: Windows cuenta en UTF-16, los demás en bytes.
fn size(s: &str, windows: bool) -> usize {
    if windows {
        s.encode_utf16().count()
    } else {
        s.len()
    }
}

/// El nombre y su extensión, con el punto. Una larguísima no es una extensión.
fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 && name.len() - i <= 17 => name.split_at(i),
        _ => (name, ""),
    }
}

fn component(name: &str, windows: bool) -> String {
    let mut s = name.replace('\0', "_");
    if windows {
        let bad = |c: char| c < ' ' || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*');
        s = s.replace(bad, "_");
        // Los puntos y espacios del final los quita él solo, pero no los de una carpeta.
        s.truncate(s.trim_end_matches(['.', ' ']).len());
        let stem = s.split('.').next().unwrap_or_default().trim_end().to_uppercase();
        let port = |p: &str| {
            stem.strip_prefix(p).is_some_and(|n| {
                matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
            })
        };
        if matches!(&*stem, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || port("COM") || port("LPT") {
            s.insert(0, '_');
        }
        if s.is_empty() {
            s.push('_');
        }
    }
    if size(&s, windows) > MAX {
        let (stem, ext) = split(&s);
        let mut left = CUT - size(ext, windows);
        let fits = |c: &char| {
            let n = if windows { c.len_utf16() } else { c.len_utf8() };
            let ok = n <= left;
            left = left.saturating_sub(n);
            ok
        };
        let stem: String = stem.chars().take_while(fits).collect();
        s = format!("{}{ext}", stem.trim_end());
    }
    s
}

/// La ruta de cada archivo, a partir de sus tramos. `ignore_case`: en ese sistema las
/// mayúsculas no distinguen un archivo de otro.
pub fn safe_paths<'a>(
    files: impl Iterator<Item = Vec<std::borrow::Cow<'a, str>>>,
    windows: bool,
    ignore_case: bool,
) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    files
        .map(|parts| {
            let mut parts: Vec<String> = parts.iter().map(|p| component(p, windows)).collect();
            let Some(name) = parts.pop() else {
                return PathBuf::new();
            };
            let folder: PathBuf = parts.iter().collect();
            let mut is_new = |name: &str| {
                let p = folder.join(name);
                seen.insert(match p.to_str().filter(|_| ignore_case) {
                    Some(s) => PathBuf::from(s.to_lowercase()),
                    None => p,
                })
            };
            if is_new(&name) {
                return folder.join(name);
            }
            let (stem, ext) = split(&name);
            let numbered = (2u32..)
                .map(|n| format!("{stem} ({n}){ext}"))
                .find(|n| is_new(n));
            folder.join(numbered.unwrap_or(name))
        })
        .collect()
}
