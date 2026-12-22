//! Un aviso del sistema, para cuando la ventana no está a la vista.

/// Si el sistema no puede enseñarlo, no pasa nada: dentro de la aplicación
/// también se dice.
pub fn enviar(titulo: &str, texto: &str) {
    let (titulo, texto) = (titulo.to_string(), texto.to_string());
    std::thread::spawn(move || mostrar(&titulo, &texto));
}

#[cfg(all(unix, not(target_os = "macos")))]
fn mostrar(titulo: &str, texto: &str) {
    let _ = std::process::Command::new("notify-send")
        .args(["--app-name=Todo Downloader", "--icon=folder-download", "--", titulo, texto])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

#[cfg(target_os = "macos")]
fn mostrar(titulo: &str, texto: &str) {
    // Los textos van como argumentos, no dentro del guion.
    let _ = std::process::Command::new("osascript")
        .args(["-e", "on run a", "-e", "display notification (item 2 of a) with title (item 1 of a)", "-e", "end run", "--", titulo, texto])
        .status();
}

/// Con el aviso clásico de la barra de tareas, que Windows 10 y 11 enseñan
/// como uno normal. El moderno exige registrar antes la aplicación en el
/// sistema, y esta no se instala.
#[cfg(windows)]
fn mostrar(titulo: &str, texto: &str) {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, DispatchMessageW, LoadIconW, PeekMessageW, HWND_MESSAGE, IDI_APPLICATION, MSG, PM_REMOVE,
    };
    fn poner(sitio: &mut [u16], s: &str) {
        // Uno menos: siempre queda el cero del final.
        let n = sitio.len() - 1;
        let mut i = 0;
        for c in s.chars() {
            let mut par = [0; 2];
            let u = c.encode_utf16(&mut par);
            if i + u.len() > n {
                break;
            }
            sitio[i..i + u.len()].copy_from_slice(u);
            i += u.len();
        }
    }
    let clase: Vec<u16> = "STATIC\0".encode_utf16().collect();
    // SAFETY: los punteros son nulos donde se admite o de datos que viven hasta
    // el final, y la ventana la crea, la usa y la destruye este mismo hilo.
    unsafe {
        let v = CreateWindowExW(0, clase.as_ptr(), null(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), null_mut(), null());
        if v.is_null() {
            return;
        }
        let mut n: NOTIFYICONDATAW = std::mem::zeroed();
        n.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        n.hWnd = v;
        n.uID = 1;
        n.uFlags = NIF_INFO | NIF_ICON | NIF_TIP;
        n.dwInfoFlags = NIIF_INFO;
        // El 1 es el icono del propio programa.
        n.hIcon = LoadIconW(GetModuleHandleW(null()), 1 as _);
        if n.hIcon.is_null() {
            n.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
        }
        poner(&mut n.szTip, "Todo Downloader");
        poner(&mut n.szInfoTitle, titulo);
        poner(&mut n.szInfo, texto);
        if Shell_NotifyIconW(NIM_ADD, &n) != 0 {
            let hasta = std::time::Instant::now() + std::time::Duration::from_secs(12);
            let mut m: MSG = std::mem::zeroed();
            while std::time::Instant::now() < hasta {
                while PeekMessageW(&mut m, v, 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&m);
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Shell_NotifyIconW(NIM_DELETE, &n);
        }
        DestroyWindow(v);
    }
}

#[cfg(test)]
mod tests {
    /// Para mirarlo: `cargo test avisos -- --ignored`.
    #[test]
    #[ignore = "enseña un aviso de verdad"]
    fn se_ve() {
        super::mostrar("Descargas terminadas", "Cola terminada: 12 descargadas y 1 con error. Ñandú 🎉");
    }
}
