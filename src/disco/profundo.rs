//! Leer el índice del disco necesita permiso de administrador.
//!
//! No se pide para todo el programa: se abre otra copia de él, que solo lee ese
//! índice, lo deja en un archivo temporal y se cierra. Windows pregunta antes.

use super::*;
use anyhow::{bail, Result};
#[cfg(windows)]
use std::io::{BufReader, BufWriter, Read, Write};

const LEER: &str = "--disco-indice";

/// Solo en Windows y en discos NTFS.
pub fn se_puede(u: &Unidad) -> bool {
    cfg!(windows) && u.sistema.eq_ignore_ascii_case("NTFS")
}

/// ¿Nos han abierto para esto? Entonces se hace y no hay ventana.
#[cfg_attr(not(windows), allow(clippy::needless_bool))]
pub fn ayudante() -> bool {
    let a: Vec<String> = std::env::args().skip(1).take(4).collect();
    if a.first().is_none_or(|x| x != LEER) {
        return false;
    }
    #[cfg(windows)]
    if let [_, unidad, salida] = &a[..] {
        crate::disco_ui::poner_idioma();
        let _ = guardar(Path::new(salida), leer_indice(unidad));
    }
    true
}

#[cfg(windows)]
pub(super) fn leer_indice(unidad: &str) -> Result<Vec<Entrada>> {
    let b = unidad.as_bytes();
    if b.len() != 2 || !b[0].is_ascii_alphabetic() || b[1] != b':' {
        bail!("unidad");
    }
    let mut f = std::fs::File::open(format!(r"\\.\{unidad}"))?;
    super::mft::leer(&mut f, &Default::default(), &Default::default())
}

/// Lo leído, para pasarlo de una copia a la otra.
#[cfg(windows)]
fn guardar(salida: &Path, r: Result<Vec<Entrada>>) -> Result<()> {
    // Nunca encima de algo que ya exista: se escribe con permiso para todo.
    let mut f = BufWriter::with_capacity(1 << 20, std::fs::OpenOptions::new().write(true).create_new(true).open(salida)?);
    match r {
        Err(e) => {
            f.write_all(b"TDE1")?;
            f.write_all(e.to_string().as_bytes())?;
        }
        Ok(v) => {
            f.write_all(b"TDI1")?;
            f.write_all(&(v.len() as u32).to_le_bytes())?;
            for e in v {
                f.write_all(&e.padre.to_le_bytes())?;
                f.write_all(&e.bytes.to_le_bytes())?;
                f.write_all(&e.logico.to_le_bytes())?;
                f.write_all(&e.marcas.to_le_bytes())?;
                f.write_all(&e.fecha.to_le_bytes())?;
                let n = &e.nombre.as_bytes()[..e.nombre.len().min(u16::MAX as usize)];
                f.write_all(&(n.len() as u16).to_le_bytes())?;
                f.write_all(n)?;
            }
        }
    }
    f.flush()?;
    Ok(())
}

#[cfg(windows)]
fn recuperar(salida: &Path) -> Result<Vec<Entrada>> {
    let mut f = BufReader::with_capacity(1 << 20, std::fs::File::open(salida)?);
    let mut c = [0u8; 4];
    f.read_exact(&mut c)?;
    if &c == b"TDE1" {
        let mut t = String::new();
        f.take(4096).read_to_string(&mut t)?;
        bail!("{t}");
    }
    if &c != b"TDI1" {
        bail!("formato");
    }
    f.read_exact(&mut c)?;
    let n = u32::from_le_bytes(c);
    let mut v = Vec::with_capacity(n.min(4_000_000) as usize);
    let mut b = [0u8; 28];
    let mut nombre = Vec::new();
    for _ in 0..n {
        f.read_exact(&mut b)?;
        let u32_en = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let u64_en = |i: usize| u64::from(u32_en(i)) | u64::from(u32_en(i + 4)) << 32;
        let u16_en = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
        nombre.resize(u16_en(26) as usize, 0);
        f.read_exact(&mut nombre)?;
        v.push(Entrada {
            padre: u32_en(0),
            bytes: u64_en(4),
            logico: u64_en(12),
            marcas: u16_en(20),
            fecha: u32_en(22),
            nombre: String::from_utf8_lossy(&nombre).into_owned(),
        });
    }
    Ok(v)
}

/// El archivo de paso entre las dos copias. Se quita solo.
#[cfg(windows)]
struct Paso(PathBuf);

#[cfg(windows)]
impl Paso {
    fn nuevo() -> Self {
        use ring::rand::SecureRandom;
        let mut b = [0u8; 12];
        let _ = ring::rand::SystemRandom::new().fill(&mut b);
        Self(std::env::temp_dir().join(format!("td-indice-{}.tmp", b.iter().map(|x| format!("{x:02x}")).collect::<String>())))
    }
}

#[cfg(windows)]
impl Drop for Paso {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Abre la copia como administrador y espera a que acabe. `Ok(false)` si se ha
/// dicho que no en la pregunta de Windows.
#[cfg(windows)]
fn abrir(exe: &Path, args: &[&str]) -> Result<bool> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
    use windows_sys::Win32::System::Threading::WaitForSingleObject;
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SHELLEXECUTEINFOW};
    let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    if args.iter().any(|a| a.contains('"')) {
        bail!("comillas");
    }
    let (exe, verbo) = (w(&exe.to_string_lossy()), w("runas"));
    let args = w(&args.iter().map(|a| format!("\"{a}\"")).collect::<Vec<_>>().join(" "));
    // SAFETY: datos sencillos, y a cero valen.
    let mut i: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    i.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    i.fMask = 0x40 | 0x100; // NOCLOSEPROCESS y NOASYNC
    i.lpVerb = verbo.as_ptr();
    i.lpFile = exe.as_ptr();
    i.lpParameters = args.as_ptr();
    // SAFETY: los textos acaban en cero y viven hasta el final; el proceso se cierra.
    unsafe {
        if ShellExecuteExW(&mut i) == 0 {
            return match GetLastError() {
                1223 => Ok(false),
                e => bail!("error {e}"),
            };
        }
        if !i.hProcess.is_null() {
            WaitForSingleObject(i.hProcess, u32::MAX);
            CloseHandle(i.hProcess);
        }
    }
    Ok(true)
}

/// El índice de esa unidad. `None` si no se ha dado permiso.
#[cfg(windows)]
pub fn escanear(ruta: &Path) -> Result<Option<Vec<Entrada>>> {
    escanear_con(&std::env::current_exe()?, ruta)
}

#[cfg(windows)]
fn escanear_con(exe: &Path, ruta: &Path) -> Result<Option<Vec<Entrada>>> {
    let unidad: String = ruta.to_string_lossy().chars().take(2).collect();
    let t = Paso::nuevo();
    if !abrir(exe, &[LEER, &unidad, &t.0.to_string_lossy()])? {
        return Ok(None);
    }
    recuperar(&t.0).map(Some)
}

#[cfg(not(windows))]
pub fn escanear(_ruta: &Path) -> Result<Option<Vec<Entrada>>> {
    bail!("Windows")
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// El recorrido entero, con el programa de verdad como administrador:
    /// `TD_EXE=…\todo-downloader.exe cargo test con_la_copia -- --ignored --nocapture`
    #[test]
    #[ignore = "necesita el programa compilado y permiso de administrador"]
    fn con_la_copia_como_administrador() {
        let exe = PathBuf::from(std::env::var_os("TD_EXE").unwrap());
        let t = std::time::Instant::now();
        let a = Arbol::montar("C:\\".into(), escanear_con(&exe, Path::new("C:\\")).unwrap().unwrap());
        let (total, libre) = espacio(Path::new("C:\\")).unwrap();
        println!("{} cosas en {:?}; {} de {} usados", a.total(), t.elapsed(), a.bytes(0), total - libre);
        for i in a.grandes(8, |_, _| true) {
            println!("  {} {}", a.bytes(i), a.ruta(i).display());
        }
        assert!(a.bytes(0) > (total - libre) / 10 * 9 && a.bytes(0) < (total - libre) / 10 * 11);
        // Y si no es una unidad, un error y no un árbol vacío.
        assert!(escanear_con(&exe, Path::new("??")).is_err());
    }

    #[test]
    fn lo_leido_pasa_entero_de_una_copia_a_la_otra() {
        let t = Paso::nuevo();
        let v = vec![Entrada { marcas: CARPETA, ..Default::default() }, Entrada { padre: 0, nombre: "ñ 漢".into(), bytes: 1 << 40, logico: 7, marcas: OCULTO, fecha: 1_700_000_000 }];
        guardar(&t.0, Ok(v.clone())).unwrap();
        assert_eq!(format!("{:?}", recuperar(&t.0).unwrap()), format!("{v:?}"));
        // No se escribe encima de nada.
        assert!(guardar(&t.0, Ok(v)).is_err());
        let t = Paso::nuevo();
        guardar(&t.0, Err(anyhow::anyhow!("sin permiso"))).unwrap();
        assert_eq!(recuperar(&t.0).unwrap_err().to_string(), "sin permiso");
    }
}
