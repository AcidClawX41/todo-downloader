//! «Ver qué ocupa» en el menú del clic derecho de Windows, sobre carpetas y
//! unidades. Solo para este usuario, y se quita con la misma casilla.

#[cfg(windows)]
const DONDE: [&str; 2] = [r"HKCU\Software\Classes\Directory\shell\TodoDownloader", r"HKCU\Software\Classes\Drive\shell\TodoDownloader"];

#[cfg(windows)]
fn reg(args: &[&str]) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let o = std::process::Command::new("reg").args(args).creation_flags(0x0800_0000).output().map_err(|e| e.to_string())?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&o.stderr).trim().to_string())
    }
}

#[cfg(windows)]
pub fn poner(si: bool) -> Result<(), String> {
    if !si {
        return DONDE.iter().try_for_each(|k| reg(&["delete", k, "/f"]).map(|_| ()));
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.to_string_lossy().into_owned();
    let texto = crate::msg_lang("Ver qué ocupa con Todo Downloader", "See what takes up space with Todo Downloader");
    for k in DONDE {
        reg(&["add", k, "/v", "MUIVerb", "/d", texto, "/f"])?;
        reg(&["add", k, "/v", "Icon", "/d", &format!("\"{exe}\""), "/f"])?;
        // El punto: de una unidad llega `C:\`, y esa barra se comería la comilla.
        reg(&["add", &format!(r"{k}\command"), "/ve", "/d", &format!("\"{exe}\" --analizar \"%1\\.\""), "/f"])?;
    }
    Ok(())
}

/// ¿Está puesto, y apunta a este programa?
#[cfg(windows)]
pub fn puesto() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let exe = exe.to_string_lossy().to_lowercase();
    reg(&["query", &format!(r"{}\command", DONDE[0]), "/ve"]).is_ok_and(|t| t.to_lowercase().contains(&exe))
}

/// La carpeta que se ha pedido al abrir el programa, si es para esto.
pub fn pedida() -> Option<std::path::PathBuf> {
    let mut a = std::env::args_os().skip(1);
    (a.next()? == "--analizar").then_some(())?;
    limpia(&a.next()?.to_string_lossy())
}

fn limpia(s: &str) -> Option<std::path::PathBuf> {
    let s = s.strip_suffix(r"\.").unwrap_or(s);
    let s = if s.ends_with(':') { format!(r"{s}\") } else { s.to_string() };
    let p = std::path::PathBuf::from(s);
    p.is_dir().then_some(p)
}

#[cfg(test)]
mod tests {
    #[test]
    fn la_ruta_del_clic_derecho_llega_limpia() {
        let d = std::env::temp_dir();
        assert_eq!(super::limpia(&format!(r"{}\.", d.display())), Some(d));
        assert_eq!(super::limpia("no está"), None);
        #[cfg(windows)]
        assert_eq!(super::limpia(r"C:\\."), Some(r"C:\\".into()));
    }

    /// En la máquina de pruebas: lo pone, lo mira y lo quita.
    #[cfg(windows)]
    #[test]
    #[ignore = "escribe en el registro"]
    fn se_pone_y_se_quita() {
        super::poner(true).unwrap();
        assert!(super::puesto());
        println!("{}", super::reg(&["query", super::DONDE[1], "/s"]).unwrap());
        super::poner(false).unwrap();
        assert!(!super::puesto());
    }
}
