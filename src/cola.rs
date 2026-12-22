//! La cola en disco: lo que queda por bajar sobrevive al cierre de la app.
//!
//! SQLITE Y NO UN JSON. Con miles de filas, un JSON se reescribe entero por
//! cada cambio, y un corte a media escritura lo deja inservible. SQLite ya va
//! compilado en la aplicación (lo usa la lectura de cookies de Firefox).
//!
//! SE GUARDA SOBRE LA MARCHA, NO AL SALIR. La versión publicada se compila con
//! `panic = "abort"`: si la app se cae no se ejecuta ningún código de cierre.
//!
//! POR COMPARACIÓN Y NO POR AVISO. Las filas se tocan desde muchos sitios
//! (eventos, botones, expansión de carpetas…). Pedir a cada uno que avise de
//! que hay que guardar es pedir que alguno se olvide, y lo olvidado se
//! notaría al perder una descarga. Aquí se saca una huella de cada fila y se
//! escribe solo la que ha cambiado.
//!
//! LO TERMINADO NO SE GUARDA. Volvería cada vez en «Completadas», y además
//! impediría volver a encolar el mismo enlace.
//!
//! UNA SOLA VENTANA. La base se abre con cierre exclusivo: dos aplicaciones
//! con la misma cola bajarían lo mismo sobre el mismo `.part`. El cierre lo
//! suelta el sistema al morir el proceso, también si se le mata.

use rusqlite::{params, Connection, ErrorCode, OpenFlags};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};

/// Versión del formato. Una base de una versión MÁS NUEVA no se toca.
const FORMATO: i64 = 3;

/// En qué estaba una fila.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Estado {
    /// Añadida, sin iniciar.
    EnCola,
    /// Iniciada: bajando, resolviendo o esperando turno.
    EnMarcha,
    /// La paró el usuario.
    Pausada,
    Fallida,
}

impl Estado {
    fn num(self) -> i64 {
        match self {
            Estado::EnCola => 0,
            Estado::EnMarcha => 1,
            Estado::Pausada => 2,
            Estado::Fallida => 3,
        }
    }

    fn de(n: i64) -> Self {
        match n {
            1 => Estado::EnMarcha,
            2 => Estado::Pausada,
            3 => Estado::Fallida,
            _ => Estado::EnCola,
        }
    }
}

/// Lo que se guarda de una fila de la cola. Ver `Row` para cada campo.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Fila {
    pub id: u64,
    /// Quién va antes.
    pub orden: i64,
    pub nombre: String,
    pub url: String,
    pub pagina: String,
    pub autor: String,
    pub motor: String,
    pub bytes: u64,
    pub bajado: u64,
    pub estado: Estado,
    pub error: String,
    pub error_completo: String,
    pub portada: String,
    pub cookie: String,
    pub num_en_post: u32,
    pub audio: String,
    /// Carpeta en la que se empezó a bajar. Vacía = no se ha empezado.
    pub carpeta: String,
    /// Ver `Calidad::clave`. Vacía = la de siempre.
    pub calidad: String,
    pub titulo: String,
}

impl Fila {
    fn huella(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.hash(&mut h);
        h.finish()
    }
}

/// Cómo ha ido la apertura.
pub enum Apertura {
    Lista { cola: Cola, filas: Vec<Fila>, apartada: Option<PathBuf> },
    /// La tiene otra ventana de la aplicación.
    Ocupada,
    /// La escribió una versión más nueva.
    MasNueva,
    Fallo(String),
}

struct Orden {
    borrar: Vec<u64>,
    poner: Vec<Fila>,
    /// Lo que hay en disco ya no es de fiar: se vacía antes de poner.
    desde_cero: bool,
}

/// La cola abierta. Escribe en un hilo propio: añadir quinientos enlaces no
/// puede congelar la ventana esperando al disco.
pub struct Cola {
    tx: Option<mpsc::Sender<Orden>>,
    hilo: Option<std::thread::JoinHandle<()>>,
    /// Huella de lo último mandado a guardar de cada fila.
    guardado: HashMap<u64, u64>,
    fallo: Arc<Mutex<Option<String>>>,
    desde_cero: bool,
}

/// Abre la cola, o dice por qué no se puede.
pub fn abrir(ruta: &Path) -> Apertura {
    match abrir_base(ruta) {
        Ok(c) => lista(c, None),
        Err(Problema::Ocupada) => Apertura::Ocupada,
        Err(Problema::MasNueva) => Apertura::MasNueva,
        Err(Problema::Otro(e)) => Apertura::Fallo(e),
        // Dañada: se aparta con otro nombre, no se borra, y se empieza otra.
        Err(Problema::Danada) => match apartar(ruta) {
            Ok(aparte) => match abrir_base(ruta) {
                Ok(c) => lista(c, Some(aparte)),
                Err(_) => Apertura::Fallo("SQLite".into()),
            },
            Err(e) => Apertura::Fallo(e.to_string()),
        },
    }
}

fn lista(mut con: Connection, apartada: Option<PathBuf>) -> Apertura {
    let filas = match leer(&con) {
        Ok(f) => f,
        Err(e) => return Apertura::Fallo(e.to_string()),
    };
    let guardado = filas.iter().map(|f| (f.id, f.huella())).collect();
    let fallo = Arc::new(Mutex::new(None));
    let aviso = fallo.clone();
    let (tx, rx) = mpsc::channel::<Orden>();
    let hilo = std::thread::Builder::new().name("cola".into()).spawn(move || {
        while let Ok(o) = rx.recv() {
            if let Err(e) = escribir(&mut con, &o) {
                if let Ok(mut a) = aviso.lock() {
                    *a = Some(e.to_string());
                }
            }
        }
        // Vuelca el diario en la base y la deja en un solo archivo.
        let _ = con.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    });
    match hilo {
        Ok(h) => Apertura::Lista {
            cola: Cola { tx: Some(tx), hilo: Some(h), guardado, fallo, desde_cero: false },
            filas,
            apartada,
        },
        Err(e) => Apertura::Fallo(e.to_string()),
    }
}

impl Cola {
    /// Guarda lo que haya cambiado. `filas` es la cola ENTERA: lo que falte en
    /// ella se borra.
    pub fn guardar(&mut self, filas: impl Iterator<Item = Fila>) {
        let mut ahora = HashMap::with_capacity(self.guardado.len());
        let mut poner = Vec::new();
        for f in filas {
            let h = f.huella();
            ahora.insert(f.id, h);
            if self.desde_cero || self.guardado.get(&f.id) != Some(&h) {
                poner.push(f);
            }
        }
        let borrar: Vec<u64> = self.guardado.keys().filter(|id| !ahora.contains_key(id)).copied().collect();
        self.guardado = ahora;
        let desde_cero = std::mem::take(&mut self.desde_cero);
        if poner.is_empty() && borrar.is_empty() && !desde_cero {
            return;
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(Orden { borrar, poner, desde_cero });
        }
    }

    /// El último fallo al escribir (disco lleno…), si lo ha habido. Lo que no
    /// se escribió se vuelve a mandar entero en el siguiente `guardar`.
    pub fn fallo(&mut self) -> Option<String> {
        let f = self.fallo.lock().ok()?.take()?;
        self.desde_cero = true;
        Some(f)
    }

    /// Espera a que lo mandado esté escrito y cierra la base.
    pub fn cerrar(&mut self) {
        self.tx = None;
        if let Some(h) = self.hilo.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Cola {
    fn drop(&mut self) {
        self.cerrar();
    }
}

enum Problema {
    Ocupada,
    MasNueva,
    Danada,
    Otro(String),
}

impl From<rusqlite::Error> for Problema {
    fn from(e: rusqlite::Error) -> Self {
        match e.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => Problema::Ocupada,
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => Problema::Danada,
            _ => Problema::Otro(e.to_string()),
        }
    }
}

fn abrir_base(ruta: &Path) -> Result<Connection, Problema> {
    if let Some(dir) = ruta.parent() {
        std::fs::create_dir_all(dir).map_err(|e| Problema::Otro(e.to_string()))?;
    }
    solo_del_usuario(ruta).map_err(|e| Problema::Otro(e.to_string()))?;
    let con = Connection::open_with_flags(ruta, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)?;
    // Un momento de margen: al reabrir enseguida, la anterior puede estar
    // terminando de cerrarse.
    con.busy_timeout(std::time::Duration::from_millis(1500))?;
    // El orden importa: con el cierre exclusivo puesto ANTES de pasar a WAL,
    // SQLite no usa memoria compartida y el cierre dura lo que la conexión.
    con.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
    con.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))?;
    con.pragma_update(None, "synchronous", "NORMAL")?;
    con.execute_batch("BEGIN EXCLUSIVE; COMMIT;")?;

    let version: i64 = con.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version > FORMATO {
        return Err(Problema::MasNueva);
    }
    let salud: String = con.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    if salud != "ok" {
        return Err(Problema::Danada);
    }
    con.execute_batch(
        "CREATE TABLE IF NOT EXISTS cola (
            id INTEGER PRIMARY KEY, nombre TEXT NOT NULL, url TEXT NOT NULL, pagina TEXT NOT NULL,
            autor TEXT NOT NULL, motor TEXT NOT NULL, bytes INTEGER NOT NULL, bajado INTEGER NOT NULL,
            estado INTEGER NOT NULL, error TEXT NOT NULL, error_completo TEXT NOT NULL,
            portada TEXT NOT NULL, cookie TEXT NOT NULL, num_en_post INTEGER NOT NULL,
            audio TEXT NOT NULL, carpeta TEXT NOT NULL,
            calidad TEXT NOT NULL DEFAULT '', titulo TEXT NOT NULL DEFAULT '',
            orden INTEGER NOT NULL DEFAULT 0
        );",
    )?;
    // La primera versión no guardaba la calidad ni el título, y la segunda iba
    // siempre por orden de llegada. En una sola operación: un corte a medias no
    // puede dejar una columna sí y otra no.
    let mut cambio = String::new();
    if version == 1 {
        cambio += "ALTER TABLE cola ADD COLUMN calidad TEXT NOT NULL DEFAULT '';
                   ALTER TABLE cola ADD COLUMN titulo TEXT NOT NULL DEFAULT '';";
    }
    if version == 1 || version == 2 {
        cambio += "ALTER TABLE cola ADD COLUMN orden INTEGER NOT NULL DEFAULT 0; UPDATE cola SET orden = id;";
    }
    con.execute_batch(&format!("BEGIN; {cambio} PRAGMA user_version = {FORMATO}; COMMIT;"))?;
    Ok(con)
}

/// La cola lleva cookies de descarga y enlaces de MEGA con su clave. SQLite
/// copia estos permisos a su diario. En Windows, la carpeta de datos ya es
/// solo del usuario.
fn solo_del_usuario(ruta: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(ruta)?;
        std::fs::set_permissions(ruta, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = ruta;
    Ok(())
}

/// Aparta una base dañada, con su diario: el diario de una base no puede
/// quedarse junto a otra.
fn apartar(ruta: &Path) -> std::io::Result<PathBuf> {
    let cuando = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let con_sufijo = |s: &str| {
        let mut r = ruta.as_os_str().to_os_string();
        r.push(s);
        PathBuf::from(r)
    };
    let aparte = con_sufijo(&format!(".danada-{cuando}"));
    std::fs::rename(ruta, &aparte)?;
    for d in ["-wal", "-shm", "-journal"] {
        let _ = std::fs::rename(con_sufijo(d), con_sufijo(&format!(".danada-{cuando}{d}")));
    }
    Ok(aparte)
}

fn leer(con: &Connection) -> rusqlite::Result<Vec<Fila>> {
    let mut st = con.prepare(
        "SELECT id, nombre, url, pagina, autor, motor, bytes, bajado, estado, error, error_completo,
                portada, cookie, num_en_post, audio, carpeta, calidad, titulo, orden FROM cola ORDER BY orden, id",
    )?;
    let filas = st.query_map([], |r| {
        Ok(Fila {
            id: r.get::<_, i64>(0)? as u64,
            nombre: r.get(1)?,
            url: r.get(2)?,
            pagina: r.get(3)?,
            autor: r.get(4)?,
            motor: r.get(5)?,
            bytes: r.get::<_, i64>(6)? as u64,
            bajado: r.get::<_, i64>(7)? as u64,
            estado: Estado::de(r.get(8)?),
            error: r.get(9)?,
            error_completo: r.get(10)?,
            portada: r.get(11)?,
            cookie: r.get(12)?,
            num_en_post: r.get(13)?,
            audio: r.get(14)?,
            carpeta: r.get(15)?,
            calidad: r.get(16)?,
            titulo: r.get(17)?,
            orden: r.get(18)?,
        })
    })?;
    filas.collect()
}

fn escribir(con: &mut Connection, o: &Orden) -> rusqlite::Result<()> {
    let tx = con.transaction()?;
    if o.desde_cero {
        tx.execute("DELETE FROM cola", [])?;
    }
    {
        let mut borrar = tx.prepare_cached("DELETE FROM cola WHERE id = ?1")?;
        for id in &o.borrar {
            borrar.execute([*id as i64])?;
        }
        let mut poner = tx.prepare_cached(
            "INSERT OR REPLACE INTO cola VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
        )?;
        for f in &o.poner {
            poner.execute(params![
                f.id as i64, f.nombre, f.url, f.pagina, f.autor, f.motor, f.bytes as i64, f.bajado as i64,
                f.estado.num(), f.error, f.error_completo, f.portada, f.cookie, f.num_en_post, f.audio, f.carpeta,
                f.calidad, f.titulo, f.orden,
            ])?;
        }
    }
    tx.commit()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fila(id: u64) -> Fila {
        Fila {
            id,
            orden: id as i64,
            nombre: format!("vídeo {id}.mp4"),
            url: format!("https://ejemplo.org/{id}"),
            pagina: String::new(),
            autor: "Ñandú".into(),
            motor: "http".into(),
            bytes: 6_000_000_000,
            bajado: id,
            estado: Estado::EnCola,
            error: String::new(),
            error_completo: String::new(),
            portada: String::new(),
            cookie: "accountToken=x".into(),
            num_en_post: 3,
            audio: String::new(),
            carpeta: "/tmp/a".into(),
            calidad: "1080-mp4".into(),
            titulo: "Un título".into(),
        }
    }

    fn carpeta(nombre: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("td-cola-{nombre}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn abierta(ruta: &Path) -> (Cola, Vec<Fila>, Option<PathBuf>) {
        match abrir(ruta) {
            Apertura::Lista { cola, filas, apartada } => (cola, filas, apartada),
            Apertura::Ocupada => panic!("ocupada"),
            Apertura::MasNueva => panic!("más nueva"),
            Apertura::Fallo(e) => panic!("{e}"),
        }
    }

    #[test]
    fn vuelve_todo_en_su_orden_y_solo_se_escribe_lo_que_cambia() {
        let d = carpeta("vuelve");
        let r = d.join("cola.db");
        let (mut c, vacia, _) = abierta(&r);
        assert!(vacia.is_empty());
        let mut filas: Vec<Fila> = (1..=500).map(fila).collect();
        c.guardar(filas.iter().cloned());
        filas[7].estado = Estado::Fallida;
        filas[7].error = "HTTP 503".into();
        filas.remove(3);
        c.guardar(filas.iter().cloned());
        c.cerrar();

        let (mut c, leidas, apartada) = abierta(&r);
        assert_eq!(leidas, filas);
        assert!(apartada.is_none());
        assert_eq!(leidas[1].id, 2);
        // Lo recién leído no cuenta como cambio.
        let antes = c.guardado.clone();
        c.guardar(leidas.into_iter());
        assert_eq!(antes, c.guardado);
        // «Esta primero».
        filas[200].orden = -1;
        c.guardar(filas.iter().cloned());
        c.cerrar();
        assert_eq!(abierta(&r).1[0], filas[200]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&r).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// La cola de la primera versión se conserva al actualizar.
    #[test]
    fn la_de_la_version_anterior_se_pone_al_dia() {
        let d = carpeta("anterior");
        std::fs::create_dir_all(&d).unwrap();
        let r = d.join("cola.db");
        let con = Connection::open(&r).unwrap();
        con.execute_batch(
            "CREATE TABLE cola (
                id INTEGER PRIMARY KEY, nombre TEXT NOT NULL, url TEXT NOT NULL, pagina TEXT NOT NULL,
                autor TEXT NOT NULL, motor TEXT NOT NULL, bytes INTEGER NOT NULL, bajado INTEGER NOT NULL,
                estado INTEGER NOT NULL, error TEXT NOT NULL, error_completo TEXT NOT NULL,
                portada TEXT NOT NULL, cookie TEXT NOT NULL, num_en_post INTEGER NOT NULL,
                audio TEXT NOT NULL, carpeta TEXT NOT NULL
            );
            INSERT INTO cola VALUES (7,'a.mp4','u','','','yt-dlp',9,4,2,'','','','',0,'','/x');
            PRAGMA user_version = 1;",
        )
        .unwrap();
        drop(con);
        for _ in 0..2 {
            let (_c, filas, apartada) = abierta(&r);
            assert!(apartada.is_none());
            assert_eq!((filas[0].id, filas[0].bajado, filas[0].calidad.as_str(), filas[0].orden), (7, 4, "", 7));
        }
        let (mut c, ..) = abierta(&r);
        c.guardar([fila(8)].into_iter());
        c.cerrar();
        assert_eq!(abierta(&r).1, [fila(8)]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn la_segunda_ventana_no_la_abre() {
        let d = carpeta("segunda");
        let r = d.join("cola.db");
        let (c, ..) = abierta(&r);
        assert!(matches!(abrir(&r), Apertura::Ocupada));
        drop(c);
        drop(abierta(&r));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn la_danada_se_aparta_y_la_de_otra_version_no_se_toca() {
        let d = carpeta("danada");
        std::fs::create_dir_all(&d).unwrap();
        let r = d.join("cola.db");
        std::fs::write(&r, "esto no es una base de datos, ni de lejos".repeat(40)).unwrap();
        let (c, filas, apartada) = abierta(&r);
        assert!(filas.is_empty());
        assert!(std::fs::read_to_string(apartada.expect("se dice dónde está")).unwrap().starts_with("esto no es"));
        drop(c);

        let con = Connection::open(&r).unwrap();
        con.pragma_update(None, "user_version", FORMATO + 1).unwrap();
        drop(con);
        assert!(matches!(abrir(&r), Apertura::MasNueva));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn tras_un_fallo_se_reescribe_entera() {
        let d = carpeta("fallo");
        let r = d.join("cola.db");
        let (mut c, ..) = abierta(&r);
        c.guardar((1..=3).map(fila));
        *c.fallo.lock().unwrap() = Some("disk full".into());
        assert_eq!(c.fallo().as_deref(), Some("disk full"));
        assert!(c.fallo().is_none());
        c.guardar((2..=4).map(fila));
        c.cerrar();
        let (_c, filas, _) = abierta(&r);
        assert_eq!(filas.iter().map(|f| f.id).collect::<Vec<_>>(), [2, 3, 4]);
        let _ = std::fs::remove_dir_all(&d);
    }
}
