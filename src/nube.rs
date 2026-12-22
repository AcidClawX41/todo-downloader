//! Guardar en la nube a través de su carpeta en el ordenador.
//!
//! La aplicación no sube nada ni pide ninguna cuenta: OneDrive, Google Drive,
//! Dropbox, MEGA… ya tienen un programa que sincroniza una carpeta. Aquí se
//! buscan esas carpetas para ofrecerlas, y se evita el problema que traen:
//! bajar DENTRO de una haría que el programa de la nube subiera el archivo a
//! medias una y otra vez, o lo bloqueara mientras se escribe. Lo que va a la
//! nube se baja aparte y se mueve allí entero (ver `trasladar`).

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nube {
    pub nombre: String,
    pub ruta: PathBuf,
}

/// Busca las carpetas sincronizadas. Toca el disco y puede tardar si hay una
/// unidad de red caída: no llamar desde la ventana.
pub fn buscar() -> Vec<Nube> {
    let mut v: Vec<Nube> = Vec::new();
    let mut pon = |nombre: &str, ruta: PathBuf| {
        if ruta.is_dir() && !v.iter().any(|n| n.ruta == ruta) {
            v.push(Nube { nombre: nombre.into(), ruta });
        }
    };
    let var = |k: &str| std::env::var_os(k).filter(|s| !s.is_empty()).map(PathBuf::from);
    let casa = var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();

    // OneDrive deja su carpeta en variables de entorno, la personal y la de
    // trabajo por separado.
    for (k, n) in [("OneDriveConsumer", "OneDrive"), ("OneDriveCommercial", "OneDrive (trabajo)"), ("OneDrive", "OneDrive")] {
        if let Some(r) = var(k) {
            pon(n, r);
        }
    }
    // Dropbox la apunta en un JSON, porque se puede mover a otro disco.
    let datos = [var("APPDATA").map(|d| d.join("Dropbox")), var("LOCALAPPDATA").map(|d| d.join("Dropbox")), Some(casa.join(".dropbox"))];
    for d in datos.into_iter().flatten() {
        if let Ok(t) = std::fs::read_to_string(d.join("info.json")) {
            for r in rutas_de_dropbox(&t) {
                pon("Dropbox", r);
            }
        }
    }
    // Google Drive monta una unidad propia, con la carpeta en el idioma del
    // sistema.
    if cfg!(windows) {
        for letra in 'D'..='Z' {
            for c in ["Mi unidad", "My Drive", "Meu Drive", "Mon Drive", "Meine Ablage", "Il mio Drive"] {
                pon("Google Drive", PathBuf::from(format!("{letra}:\\{c}")));
            }
        }
    }
    // En macOS todas cuelgan de aquí: «OneDrive-Personal», «GoogleDrive-…».
    if cfg!(target_os = "macos") {
        if let Ok(dir) = std::fs::read_dir(casa.join("Library/CloudStorage")) {
            for e in dir.flatten() {
                pon(&e.file_name().to_string_lossy(), e.path());
            }
        }
        pon("iCloud Drive", casa.join("Library/Mobile Documents/com~apple~CloudDocs"));
    }
    for (n, r) in [
        ("OneDrive", "OneDrive"),
        ("Dropbox", "Dropbox"),
        ("Google Drive", "Google Drive"),
        ("iCloud Drive", "iCloudDrive"),
        ("MEGA", "MEGA"),
        ("MEGA", "Documents/MEGA"),
        ("Nextcloud", "Nextcloud"),
        ("pCloud", "pCloudDrive"),
        ("Proton Drive", "Proton Drive"),
    ] {
        pon(n, casa.join(r));
    }
    // En Linux, además, lo que se monte con rclone y parecidos.
    if cfg!(target_os = "linux") {
        if let Ok(t) = std::fs::read_to_string("/proc/mounts") {
            for (n, r) in montadas(&t) {
                pon(&n, r);
            }
        }
    }
    v
}

fn rutas_de_dropbox(json: &str) -> Vec<PathBuf> {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    ["personal", "business"].iter().filter_map(|k| v[k]["path"].as_str()).map(PathBuf::from).collect()
}

/// Nubes montadas como disco, de `/proc/mounts`.
fn montadas(texto: &str) -> Vec<(String, PathBuf)> {
    const TIPOS: &[&str] = &["fuse.rclone", "fuse.google-drive-ocamlfuse", "fuse.onedriver", "fuse.pcloudfs"];
    texto
        .lines()
        .filter_map(|l| {
            let mut c = l.split(' ');
            let (origen, punto, tipo) = (c.next()?, c.next()?, c.next()?);
            // El espacio va escrito como \040.
            TIPOS.contains(&tipo).then(|| {
                (origen.replace("\\040", " ").trim_end_matches(':').to_string(), PathBuf::from(punto.replace("\\040", " ")))
            })
        })
        .collect()
}

/// ¿Está `dir` dentro de alguna?
pub fn dentro(dir: &Path, nubes: &[Nube]) -> bool {
    nubes.iter().any(|n| dir.starts_with(&n.ruta))
}

/// Mueve a `destino` lo que hay en `desde` y borra `desde`.
///
/// Suele ser otro disco, y entre discos no se puede renombrar: se copia, se
/// comprueba el tamaño y solo entonces se borra el original. Cada archivo se
/// escribe con otro nombre y se renombra al acabar, para que nunca haya uno a
/// medias con su nombre de verdad.
pub fn trasladar(desde: &Path, destino: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(destino)?;
    for e in std::fs::read_dir(desde)? {
        let e = e?;
        let (de, a) = (e.path(), destino.join(e.file_name()));
        if e.file_type()?.is_dir() {
            trasladar(&de, &a)?;
            continue;
        }
        if std::fs::rename(&de, &a).is_ok() {
            continue;
        }
        let mut tmp = a.as_os_str().to_os_string();
        tmp.push(".tdnube");
        let tmp = PathBuf::from(tmp);
        let copiado = std::fs::copy(&de, &tmp).and_then(|n| {
            if n != de.metadata()?.len() {
                return Err(std::io::Error::other("copia incompleta"));
            }
            std::fs::rename(&tmp, &a)
        });
        if let Err(e) = copiado {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        std::fs::remove_file(&de)?;
    }
    std::fs::remove_dir(desde)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_encuentran_las_carpetas_que_dicen_los_programas() {
        assert_eq!(
            rutas_de_dropbox(r#"{"personal":{"path":"D:\\Dropbox","host":1},"business":{"path":"/b"}}"#),
            [PathBuf::from("D:\\Dropbox"), PathBuf::from("/b")]
        );
        assert!(rutas_de_dropbox("roto").is_empty());
        let m = "gdrive: /home/e/Mi\\040nube fuse.rclone rw 0 0\n/dev/sda1 / ext4 rw 0 0\n";
        assert_eq!(montadas(m), [("gdrive".to_string(), PathBuf::from("/home/e/Mi nube"))]);
    }

    #[test]
    fn dentro_compara_carpetas_y_no_letras() {
        let n = [Nube { nombre: "x".into(), ruta: "/c/OneDrive".into() }];
        assert!(dentro(Path::new("/c/OneDrive/Vídeos"), &n) && dentro(Path::new("/c/OneDrive"), &n));
        assert!(!dentro(Path::new("/c/OneDrive2"), &n));
    }

    #[test]
    fn el_traslado_no_deja_nada_atras() {
        let base = std::env::temp_dir().join(format!("td-nube-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (de, a) = (base.join("de"), base.join("a"));
        std::fs::create_dir_all(de.join("sub")).unwrap();
        std::fs::create_dir_all(&a).unwrap();
        std::fs::write(de.join("v.mp4"), "nuevo").unwrap();
        std::fs::write(de.join("sub/s.srt"), "s").unwrap();
        std::fs::write(a.join("v.mp4"), "viejo").unwrap();
        trasladar(&de, &a).unwrap();
        assert_eq!(std::fs::read_to_string(a.join("v.mp4")).unwrap(), "nuevo");
        assert!(a.join("sub/s.srt").exists() && !de.exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
