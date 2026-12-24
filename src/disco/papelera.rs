//! Qué se puede quitar, y mandarlo a la papelera, de donde se recupera.
//!
//! Las reglas pecan de prudentes. Lo de Windows, los programas instalados y las
//! carpetas de las que cuelga todo lo demás no se pueden ni marcar, y se dice
//! cómo se quitan de verdad. Se vuelve a mirar justo antes, con la ruta que
//! sale después de seguir los enlaces.

use super::recorrer::larga;
use super::*;

/// Por qué no se deja quitar algo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Veto {
    Raiz,
    Sistema,
    Programas,
    Paginacion,
    Hibernacion,
    Restauracion,
    WindowsViejo,
    Papelera,
    /// Ya está borrado, y Windows espera a que lo suelte quien lo tiene abierto.
    Borrado,
    /// Usuarios, tu carpeta, Documentos, AppData… Lo de dentro sí se puede.
    Contenedor,
    /// El propio programa o lo que guarda.
    Propio,
    /// Con un nombre que no es normal, o sin saber dónde está (ver `RARO`).
    SinRuta,
    /// Tiene otro disco montado dentro.
    #[cfg_attr(windows, allow(dead_code))]
    OtroDisco,
}

/// Lo que hay que saber de este equipo para decidir.
pub struct Reglas {
    propias: Vec<PathBuf>,
    #[cfg_attr(windows, allow(dead_code))]
    montajes: Vec<PathBuf>,
}

impl Reglas {
    pub fn nuevas() -> Self {
        let exe = std::env::current_exe().ok();
        let datos = eframe::storage_dir(crate::ID_AJUSTES);
        #[cfg(target_os = "linux")]
        let montajes = {
            let t = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
            // Aquí todos, también los de red: nada montado se quita.
            t.lines().filter_map(|l| l.split(' ').nth(1)).map(|r| PathBuf::from(r.replace("\\040", " ").replace("\\134", "\\"))).collect()
        };
        #[cfg(all(unix, not(target_os = "linux")))]
        let montajes = montajes().into_iter().map(|m| m.0).collect();
        #[cfg(windows)]
        let montajes = Vec::new();
        let propias = exe.into_iter().chain(datos).flat_map(|p| [std::fs::canonicalize(&p).ok().map(|c| sin_prefijo(&c)), Some(p)]).flatten().collect();
        Self { propias, montajes }
    }

    /// Mirando solo la ruta. Es lo que se usa al pintar.
    pub fn veto(&self, ruta: &Path) -> Option<Veto> {
        let ruta = sin_prefijo(ruta);
        if self.propias.iter().any(|p| empieza(p, &ruta)) {
            return Some(Veto::Propio);
        }
        #[cfg(windows)]
        return de_windows(&trozos(&ruta));
        #[cfg(unix)]
        {
            if self.montajes.iter().any(|m| m != Path::new("/") && m.starts_with(&ruta)) {
                return Some(Veto::OtroDisco);
            }
            // Otro disco puede ser el Windows o el Linux de al lado: valen las
            // reglas de los dos, contando desde donde está montado.
            let suyo = self.montajes.iter().filter(|m| *m != Path::new("/") && ruta.starts_with(m)).max_by_key(|m| m.as_os_str().len());
            de_unix(&trozos(&ruta)).or_else(|| {
                let r = trozos(ruta.strip_prefix(suyo?).ok()?);
                de_windows(&r).or_else(|| de_unix(&r))
            })
        }
    }

    /// Lo mismo, pero con la ruta que sale tras seguir los enlaces, los nombres
    /// cortos (`PROGRA~1`) y las letras inventadas con `subst`.
    fn veto_de_verdad(&self, ruta: &Path) -> Option<Veto> {
        self.veto(ruta).or_else(|| {
            let padre = std::fs::canonicalize(ruta.parent()?).ok()?;
            // El nombre corto del último trozo solo sale al seguirlo entero; si
            // es un enlace, lo que se quita es el enlace y no a dónde va.
            let entera = std::fs::symlink_metadata(ruta).ok().filter(|m| !m.is_symlink()).and_then(|_| std::fs::canonicalize(ruta).ok());
            self.veto(&padre.join(ruta.file_name()?)).or_else(|| self.veto(&entera?))
        })
    }
}

/// Sin el `\\?\` que pone Windows al seguir una ruta.
fn sin_prefijo(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    match (s.strip_prefix(r"\\?\UNC\"), s.strip_prefix(r"\\?\")) {
        (Some(r), _) => format!(r"\\{r}").into(),
        (_, Some(r)) => r.into(),
        _ => p.into(),
    }
}

/// ¿Está `p` dentro de `dentro`? En Windows, sin distinguir mayúsculas.
fn empieza(p: &Path, dentro: &Path) -> bool {
    if cfg!(windows) {
        Path::new(&p.to_string_lossy().to_lowercase()).starts_with(dentro.to_string_lossy().to_lowercase())
    } else {
        p.starts_with(dentro)
    }
}

/// Los trozos de la ruta después de la unidad, en minúsculas. Windows no hace
/// caso de los puntos y espacios del final.
fn trozos(p: &Path) -> Vec<String> {
    use std::path::Component as C;
    p.components()
        .filter_map(|c| match c {
            C::Normal(n) => Some(n.to_string_lossy().trim_end_matches(['.', ' ']).to_lowercase()),
            // Un «..» sin resolver no se sabe a dónde va: como si fuera la raíz.
            C::ParentDir => Some("..".into()),
            _ => None,
        })
        .collect()
}

fn de_windows(r: &[String]) -> Option<Veto> {
    let r: Vec<&str> = r.iter().map(String::as_str).collect();
    if r.contains(&"..") {
        return Some(Veto::Raiz);
    }
    match r[..] {
        [] => Some(Veto::Raiz),
        ["$extend", "$deleted", ..] => Some(Veto::Borrado),
        ["windows.old", ..] => Some(Veto::WindowsViejo),
        // XboxGames: los juegos de la aplicación Xbox, en cualquier disco.
        ["program files" | "program files (x86)" | "programdata" | "xboxgames" | "windowsapps", ..] => Some(Veto::Programas),
        ["pagefile.sys" | "swapfile.sys"] => Some(Veto::Paginacion),
        ["hiberfil.sys"] => Some(Veto::Hibernacion),
        ["system volume information", ..] => Some(Veto::Restauracion),
        ["$recycle.bin" | "recycler", ..] => Some(Veto::Papelera),
        ["windows" | "recovery" | "boot" | "efi" | "bootmgr" | "bootnxt" | "documents and settings" | "perflogs" | "config.msi" | "msocache", ..] => Some(Veto::Sistema),
        [x, ..] if x.starts_with('$') || x.starts_with("dumpstack.log") => Some(Veto::Sistema),
        ["users"] => Some(Veto::Contenedor),
        ["users", "default" | "all users" | "default user", ..] => Some(Veto::Sistema),
        ["users", _] => Some(Veto::Contenedor),
        ["users", _, x] if x.starts_with("ntuser") => Some(Veto::Sistema),
        ["users", _, x] if DE_CASA.contains(&x) || x == "appdata" || x.starts_with("onedrive") => Some(Veto::Contenedor),
        ["users", _, "appdata", "local" | "roaming" | "locallow"] => Some(Veto::Contenedor),
        ["users", _, "appdata", _, "microsoft" | "packages"] | ["users", _, "appdata", "local", "temp"] => Some(Veto::Contenedor),
        // Lo de los programas que se instalan sin permiso de administrador.
        ["users", _, "appdata", "local", "programs", ..] => Some(Veto::Programas),
        ["users", _, "appdata", _, "microsoft", "windows" | "credentials" | "protect" | "crypto" | "vault", ..] => Some(Veto::Sistema),
        _ => None,
    }
}

const DE_CASA: [&str; 10] = ["desktop", "documents", "downloads", "pictures", "music", "videos", "saved games", "favorites", "contacts", "searches"];

#[cfg_attr(windows, allow(dead_code))]
fn de_unix(r: &[String]) -> Option<Veto> {
    let r: Vec<&str> = r.iter().map(String::as_str).collect();
    if r.contains(&"..") {
        return Some(Veto::Raiz);
    }
    match r[..] {
        [] => Some(Veto::Raiz),
        ["home" | "users" | "media" | "mnt" | "volumes" | "srv" | "tmp" | "root" | "private"] => Some(Veto::Contenedor),
        ["bin" | "boot" | "dev" | "etc" | "lib" | "lib32" | "lib64" | "libx32" | "proc" | "run" | "sbin" | "snap" | "sys" | "usr" | "var" | "lost+found" | "swapfile" | "swap.img" | "system" | "library" | "cores", ..] => {
            Some(Veto::Sistema)
        }
        ["opt" | "applications", ..] => Some(Veto::Programas),
        // En macOS, /private tiene dentro /etc y /var.
        ["private", "etc" | "var", ..] => Some(Veto::Sistema),
        ["home" | "users", _] => Some(Veto::Contenedor),
        ["home" | "users", _, ".ssh" | ".gnupg" | ".pki", ..] => Some(Veto::Sistema),
        ["home" | "users", _, x] if DE_CASA.contains(&x) => Some(Veto::Contenedor),
        ["home" | "users", _, "library" | ".config" | ".local" | ".cache" | ".var" | "documentos" | "descargas" | "imágenes" | "vídeos" | "música" | "escritorio"] => Some(Veto::Contenedor),
        ["home" | "users", _, ".local", "share"] | ["home" | "users", _, "library", _] => Some(Veto::Contenedor),
        _ => None,
    }
}

/// ¿Guarda aquí sus cosas algún programa? Se puede quitar, pero se avisa.
pub fn de_programas(ruta: &Path) -> bool {
    trozos(ruta).iter().any(|x| ["appdata", ".config", ".local", ".var", "steamapps", "library"].contains(&x.as_str()))
}

/// Por qué no se ha podido quitar algo.
#[cfg_attr(not(windows), allow(dead_code))] // dos solo pasan en Windows
#[derive(Clone, PartialEq, Debug)]
pub enum Fallo {
    Vetado(Veto),
    /// Abierto por estos programas, si se sabe cuáles son.
    EnUso(Vec<String>),
    SinPermiso,
    /// Ya no estaba, o ha cambiado desde el escaneo.
    NoEsta,
    Cancelado,
    /// Windows no admite en la papelera rutas de más de 258 letras.
    RutaLarga,
    /// Acaba en punto o en espacio, o se llama como un aparato (CON, NUL…).
    NombreRaro,
    Otro(String),
}

#[derive(Clone, Debug)]
pub struct Pedido {
    pub ruta: PathBuf,
    pub carpeta: bool,
}

/// Lo último que se mira antes de tocar algo.
fn comprobar(reglas: &Reglas, p: &Pedido) -> Result<(), Fallo> {
    if let Some(v) = reglas.veto_de_verdad(&p.ruta) {
        return Err(Fallo::Vetado(v));
    }
    match std::fs::symlink_metadata(larga(&p.ruta)) {
        // Si donde había un archivo hay una carpeta, no es lo que se marcó.
        Ok(m) if m.is_dir() == p.carpeta => Ok(()),
        Ok(_) => Err(Fallo::NoEsta),
        Err(e) => Err(motivo(&p.ruta, &e)),
    }
}

pub fn a_la_papelera(reglas: &Reglas, p: &Pedido) -> Result<(), Fallo> {
    comprobar(reglas, p)?;
    mandar(&p.ruta)?;
    if std::fs::symlink_metadata(larga(&p.ruta)).is_ok() {
        return Err(Fallo::Cancelado);
    }
    Ok(())
}

#[cfg(not(windows))]
fn mandar(ruta: &Path) -> Result<(), Fallo> {
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut t = trash::TrashContext::new();
    // Pidiéndoselo al Finder, macOS exige antes un permiso, y sin él no se borra nada.
    #[cfg(target_os = "macos")]
    trash::macos::TrashContextExtMacos::set_delete_method(&mut t, trash::macos::DeleteMethod::NsFileManager);
    t.delete(ruta).map_err(|e| Fallo::Otro(e.to_string()))
}

#[cfg(windows)]
fn mandar(ruta: &Path) -> Result<(), Fallo> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{SHFileOperationW, SHFILEOPSTRUCTW};
    let ruta = sin_prefijo(ruta);
    // La papelera entiende las rutas a su manera: «foo.» sería «foo», que puede
    // ser otro archivo.
    if !std::path::absolute(&ruta).is_ok_and(|r| r.as_os_str() == ruta.as_os_str()) {
        return Err(Fallo::NombreRaro);
    }
    if ruta.as_os_str().encode_wide().count() > 258 {
        return Err(Fallo::RutaLarga);
    }
    // Acaba en dos ceros: es una lista de una sola ruta.
    let de: Vec<u16> = ruta.as_os_str().encode_wide().chain([0, 0]).collect();
    // SAFETY: es una estructura de datos sencillos, y a cero vale.
    let mut o: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    o.wFunc = 3; // FO_DELETE
    o.pFrom = de.as_ptr();
    // ALLOWUNDO, NOCONFIRMATION, NOERRORUI y WANTNUKEWARNING: si algo no cabe en
    // la papelera, que Windows pregunte en vez de perderlo.
    o.fFlags = 0x40 | 0x10 | 0x400 | 0x4000;
    // SAFETY: `de` vive hasta el final y acaba en dos ceros.
    let r = unsafe { SHFileOperationW(&mut o) };
    if o.fAnyOperationsAborted != 0 {
        return Err(Fallo::Cancelado);
    }
    match r {
        0 => Ok(()),
        // Los errores de esta función son solo suyos: se mira por qué con otra.
        _ => Err(por_que_no(&ruta).unwrap_or_else(|| Fallo::Otro(format!("error {r:#x}")))),
    }
}

/// Lo abre pidiendo permiso para borrar, sin borrarlo, y así se sabe qué lo impide.
#[cfg(windows)]
fn por_que_no(ruta: &Path) -> Option<Fallo> {
    use std::os::windows::fs::OpenOptionsExt;
    let e = std::fs::OpenOptions::new().access_mode(0x1_0000).share_mode(7).custom_flags(0x0200_0000).open(larga(ruta)).err()?;
    Some(motivo(ruta, &e))
}

fn motivo(ruta: &Path, e: &std::io::Error) -> Fallo {
    #[cfg(windows)]
    if matches!(e.raw_os_error(), Some(32 | 33 | 1224)) {
        return Fallo::EnUso(quien_lo_tiene(ruta));
    }
    let _ = ruta;
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => Fallo::SinPermiso,
        std::io::ErrorKind::NotFound => Fallo::NoEsta,
        _ => Fallo::Otro(e.to_string()),
    }
}

/// Los programas que tienen abierto un archivo, como los llama Windows.
#[cfg(windows)]
fn quien_lo_tiene(ruta: &Path) -> Vec<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::RestartManager::{RmEndSession, RmGetList, RmRegisterResources, RmStartSession, RM_PROCESS_INFO};
    let ruta: Vec<u16> = sin_prefijo(ruta).as_os_str().encode_wide().chain([0]).collect();
    let mut sesion = 0u32;
    let mut clave = [0u16; 33];
    let mut v = Vec::new();
    // SAFETY: los tamaños que se dan son los de los vectores, y la sesión se cierra.
    unsafe {
        if RmStartSession(&mut sesion, 0, clave.as_mut_ptr()) != 0 {
            return v;
        }
        let rutas = [ruta.as_ptr()];
        if RmRegisterResources(sesion, 1, rutas.as_ptr(), 0, std::ptr::null(), 0, std::ptr::null()) == 0 {
            let mut datos: [RM_PROCESS_INFO; 16] = std::mem::zeroed();
            let (mut hacen_falta, mut hay, mut motivo) = (0u32, 16u32, 0u32);
            if RmGetList(sesion, &mut hacen_falta, &mut hay, datos.as_mut_ptr(), &mut motivo) == 0 {
                for d in datos.iter().take(hay as usize) {
                    let n = d.strAppName;
                    let n = String::from_utf16_lossy(&n[..n.iter().position(|c| *c == 0).unwrap_or(n.len())]);
                    if !n.is_empty() && !v.contains(&n) {
                        v.push(n);
                    }
                }
            }
        }
        RmEndSession(sesion);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Option<Veto> {
        de_windows(&s.split('\\').filter(|x| !x.is_empty()).map(|x| if x == ".." { x.into() } else { x.trim_end_matches(['.', ' ']).to_lowercase() }).collect::<Vec<_>>())
    }

    #[test]
    fn lo_esencial_de_windows_no_se_puede_marcar() {
        for (r, v) in [
            ("", Veto::Raiz),
            ("Windows", Veto::Sistema),
            ("WINDOWS\\System32\\drivers\\x.sys", Veto::Sistema),
            ("Windows.\\WinSxS", Veto::Sistema),
            ("Program Files (x86)\\Steam", Veto::Programas),
            ("pagefile.sys", Veto::Paginacion),
            ("hiberfil.sys", Veto::Hibernacion),
            ("System Volume Information\\{a}", Veto::Restauracion),
            ("$Extend\\$Deleted\\00", Veto::Borrado),
            ("$Extend\\$UsnJrnl", Veto::Sistema),
            ("XboxGames\\Un juego", Veto::Programas),
            ("$MFT", Veto::Sistema),
            ("$Recycle.Bin\\S-1", Veto::Papelera),
            ("Windows.old", Veto::WindowsViejo),
            ("Users", Veto::Contenedor),
            ("Users\\Ana", Veto::Contenedor),
            ("Users\\Ana\\Documents", Veto::Contenedor),
            ("Users\\Ana\\OneDrive - Casa", Veto::Contenedor),
            ("Users\\Ana\\AppData\\Local", Veto::Contenedor),
            ("Users\\Ana\\AppData\\Roaming\\Microsoft\\Protect\\x", Veto::Sistema),
            ("Users\\Ana\\NTUSER.DAT", Veto::Sistema),
            ("Juegos\\..\\Windows", Veto::Raiz),
        ] {
            assert_eq!(w(r), Some(v), "{r}");
        }
        for r in ["Juegos", "Users\\Ana\\Downloads\\x.iso", "Users\\Ana\\Desktop\\Windows", "Users\\Ana\\AppData\\Local\\Temp\\basura", "Users\\Ana\\AppData\\Local\\CrashDumps", "SteamLibrary\\steamapps"] {
            assert_eq!(w(r), None, "{r}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn lo_esencial_de_linux_y_del_disco_de_al_lado_tampoco() {
        let r = Reglas { propias: vec!["/home/ana/td/todo-downloader".into()], montajes: ["/", "/media/ana/Win", "/home/ana/nas"].map(PathBuf::from).into() };
        let v = |s: &str| r.veto(Path::new(s));
        for s in ["/", "/usr/lib/x", "/etc", "/home", "/home/ana", "/home/ana/.ssh/id", "/home/ana/.local/share", "/media", "/home/ana/../../etc/x"] {
            assert!(v(s).is_some(), "{s}");
        }
        assert_eq!(v("/home/ana/td"), Some(Veto::Propio));
        assert_eq!(v("/media/ana"), Some(Veto::OtroDisco));
        assert_eq!(v("/media/ana/Win"), Some(Veto::OtroDisco));
        assert_eq!(v("/media/ana/Win/Windows/System32"), Some(Veto::Sistema));
        assert_eq!(v("/media/ana/Win/Program Files/x"), Some(Veto::Programas));
        for s in ["/home/ana/Descargas/x.iso", "/home/ana/td/otra", "/media/ana/Win/Juegos", "/home/ana/.cache/pip"] {
            assert_eq!(v(s), None, "{s}");
        }
    }

    fn sitio(n: &str) -> PathBuf {
        // La temporal de un Mac está en /private/var, que no se toca.
        let base = if cfg!(target_os = "macos") { std::env::var_os("HOME").unwrap().into() } else { std::env::temp_dir() };
        let d = base.join(format!("td-papelera-{n}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Un enlace no sirve para llegar a lo que está vetado. Solo se pregunta: no se toca nada.
    #[cfg(unix)]
    #[test]
    fn por_un_enlace_no_se_llega_a_lo_vetado() {
        let d = sitio("enlace");
        let _ = std::os::unix::fs::symlink("/usr", d.join("u"));
        assert!(Reglas::nuevas().veto_de_verdad(&d.join("u/bin")).is_some());
        assert_eq!(Reglas::nuevas().veto_de_verdad(&d.join("u")), None, "el enlace suelto sí");
    }

    #[test]
    fn un_archivo_se_va_a_la_papelera_y_lo_que_ha_cambiado_no() {
        let d = sitio("uno");
        let p = Pedido { ruta: d.join("td prueba ñ.txt"), carpeta: false };
        std::fs::write(&p.ruta, "x").unwrap();
        let r = Reglas::nuevas();
        assert_eq!(a_la_papelera(&r, &Pedido { carpeta: true, ..p.clone() }), Err(Fallo::NoEsta));
        assert!(p.ruta.exists());
        match a_la_papelera(&r, &p) {
            Ok(()) => assert!(!p.ruta.exists()),
            // En un equipo sin papelera se dice, y se queda donde está.
            Err(e) => assert!(p.ruta.exists() && !cfg!(windows), "{e:?}"),
        }
        assert!(d.exists());
    }

    #[cfg(windows)]
    #[test]
    fn un_nombre_con_punto_final_no_se_lleva_al_de_al_lado() {
        let d = sitio("punto");
        std::fs::write(d.join("foo"), "importante").unwrap();
        let p = Pedido { ruta: d.join("foo."), carpeta: false };
        std::fs::write(larga(&p.ruta), "x").unwrap();
        assert_eq!(a_la_papelera(&Reglas::nuevas(), &p), Err(Fallo::NombreRaro));
        assert_eq!(std::fs::read(d.join("foo")).unwrap(), b"importante");
        assert!(std::fs::symlink_metadata(larga(&p.ruta)).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn se_dice_quien_tiene_abierto_un_archivo() {
        use std::os::windows::fs::OpenOptionsExt;
        let p = Pedido { ruta: sitio("uso").join("abierto.bin"), carpeta: false };
        let _abierto = std::fs::OpenOptions::new().write(true).create(true).truncate(true).share_mode(1).open(&p.ruta).unwrap();
        let mal = a_la_papelera(&Reglas::nuevas(), &p);
        assert!(matches!(&mal, Err(Fallo::EnUso(q)) if !q.is_empty()), "{mal:?}");
        assert!(p.ruta.exists());
    }
}
