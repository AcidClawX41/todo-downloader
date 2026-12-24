//! La pestaña Disco: qué ocupa cada cosa, en una lista y en un mapa, y mandar a
//! la papelera lo que se marque.
//!
//! No depende del resto de la aplicación: también es la ventana suelta que se
//! abre desde el clic derecho de Windows (`Suelta`).

use super::*;
use disco::mapa::{self, Caja, Cuadro};
use disco::papelera::{self, Fallo, Pedido, Reglas, Veto};
use disco::recorrer::Avance;
#[cfg(windows)]
use disco::clic_derecho;
use disco::{profundo, Arbol, Clase, Unidad, CARPETA, CERRADA, ENLACE, EN_LA_NUBE, OCULTO, RARO, SISTEMA};
use hf::tam_legible;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::mpsc;

const FILA: f32 = 24.0;

#[derive(Clone, Copy, PartialEq, Default, Debug)]
enum Apartado {
    #[default]
    Mapa,
    Grandes,
    Tipos,
}

#[derive(Clone, Copy, PartialEq, Default, Debug)]
enum Cuales {
    #[default]
    Todos,
    Ocultos,
    /// Sin tocar desde hace más de un año.
    Viejos,
}

struct Marcha {
    rx: mpsc::Receiver<Result<Option<(Arbol, u64)>, String>>,
    avance: Arc<Avance>,
    desde: Instant,
    ruta: PathBuf,
    profundo: bool,
    /// Lo que hay usado en la unidad, para la barra. 0 si es una carpeta.
    usado: u64,
}

struct Quitando {
    rx: mpsc::Receiver<(u32, Result<(), Fallo>)>,
    van: usize,
    son: usize,
}

/// Lo que se pide desde la lista, el mapa o el menú.
enum Accion {
    Elegir(u32),
    Desplegar(u32),
    Entrar(u32),
    Marcar(u32),
    Ensenar(u32),
    Copiar(u32),
    /// Abrir el sitio donde se quita de verdad.
    Quitar(Veto),
}

#[derive(Default)]
pub struct Estado {
    unidades: Vec<Unidad>,
    marcha: Option<Marcha>,
    arbol: Option<Arbol>,
    unidad: Option<Unidad>,
    profundo: bool,
    cerradas: u64,
    tardo: Duration,
    reglas: Option<Reglas>,
    vetos: HashMap<u32, Option<Veto>>,
    apartado: Apartado,
    /// La carpeta que se está mirando.
    dentro: u32,
    abiertas: HashSet<u32>,
    filas: Option<Vec<(u32, u16)>>,
    elegido: Option<u32>,
    /// Hay que bajar la lista hasta el elegido.
    buscarlo: bool,
    menu_de: Option<u32>,
    marcados: BTreeSet<u32>,
    filtro: String,
    cuales: Cuales,
    grandes: Option<Vec<u32>>,
    tipos: Option<[(u64, u32); 8]>,
    cuadros: Vec<Cuadro>,
    cuadros_de: Option<(u64, u32, [i32; 4])>,
    confirmar: bool,
    /// Preguntando si se reinicia Windows, para soltar lo ya borrado.
    reiniciar: bool,
    quitando: Option<Quitando>,
    quitado: u64,
    fallos: Vec<(PathBuf, Fallo)>,
    error: Option<String>,
    #[cfg(windows)]
    en_clic_derecho: Option<bool>,
}

/// Los siete primeros se distinguen también con daltonismo cuando van seguidos;
/// el nombre y la lista dicen lo mismo sin depender del color.
fn color(c: Clase) -> Color32 {
    let rgb = Color32::from_rgb;
    match c {
        Clase::Video => rgb(0x33, 0x8c, 0xed),
        Clase::Imagen => rgb(0xe7, 0x66, 0x24),
        Clase::Disco => rgb(0x00, 0xa8, 0x88),
        Clase::Comprimido => rgb(0xd2, 0x8e, 0x05),
        Clase::Sonido => rgb(0xe2, 0x4d, 0x8b),
        Clase::Programa => rgb(0x0a, 0xac, 0x23),
        Clase::Documento => rgb(0x98, 0x87, 0xef),
        Clase::Otro => rgb(0x72, 0x7a, 0x8a),
    }
}

fn nombre_clase(c: Clase) -> &'static str {
    match c {
        Clase::Video => msg_lang("Vídeo", "Video"),
        Clase::Imagen => msg_lang("Imágenes", "Images"),
        Clase::Disco => msg_lang("Juegos, ISO y modelos", "Games, ISO and models"),
        Clase::Comprimido => msg_lang("Comprimidos", "Archives"),
        Clase::Sonido => msg_lang("Sonido", "Audio"),
        Clase::Programa => msg_lang("Programas", "Programs"),
        Clase::Documento => msg_lang("Documentos", "Documents"),
        Clase::Otro => msg_lang("Otros", "Other"),
    }
}

/// Por qué no se puede marcar, y cómo se quita de verdad.
fn texto_veto(v: Veto) -> &'static str {
    match v {
        Veto::Raiz => msg_lang("Es el disco entero.", "This is the whole drive."),
        Veto::Sistema if !cfg!(windows) => msg_lang("Es del sistema: sin esto puede no arrancar.", "Belongs to the system: without it the computer may not start."),
        Veto::Sistema => msg_lang(
            "Es del sistema: sin esto puede no arrancar. Para limpiarlo, usa Configuración → Sistema → Almacenamiento.",
            "Belongs to the system: without it the computer may not start. To clean it, use Settings → System → Storage.",
        ),
        Veto::Programas if cfg!(target_os = "macos") => msg_lang("Es de un programa instalado. Quítalo desde la carpeta Aplicaciones.", "Belongs to an installed program. Remove it from the Applications folder."),
        Veto::Programas if !cfg!(windows) => msg_lang(
            "Es de un programa instalado. Quítalo con lo mismo con lo que lo instalaste.",
            "Belongs to an installed program. Remove it with whatever installed it.",
        ),
        Veto::Programas => msg_lang(
            "Es de un programa o juego instalado. Desinstálalo desde Configuración → Aplicaciones, o desde su tienda (Steam, Epic…).",
            "Belongs to an installed program or game. Uninstall it from Settings → Apps, or from its store (Steam, Epic…).",
        ),
        Veto::Paginacion => msg_lang(
            "Es la memoria virtual de Windows. Su tamaño se cambia en Configuración avanzada del sistema → Rendimiento.",
            "This is Windows virtual memory. Its size is set in Advanced system settings → Performance.",
        ),
        Veto::Hibernacion => msg_lang(
            "Guarda la memoria al hibernar. Se quita apagando la hibernación: «powercfg /h off» en una consola de administrador.",
            "Holds the memory when hibernating. Turn hibernation off to remove it: “powercfg /h off” in an administrator console.",
        ),
        Veto::Restauracion => msg_lang(
            "Son los puntos de restauración. Se borran en Protección del sistema → Configurar.",
            "These are the restore points. Delete them in System Protection → Configure.",
        ),
        Veto::WindowsViejo => msg_lang(
            "Es tu Windows anterior. Se quita en Configuración → Almacenamiento → Archivos temporales.",
            "This is your previous Windows. Remove it in Settings → Storage → Temporary files.",
        ),
        Veto::Papelera => msg_lang("Es la papelera. Vacíala desde el escritorio.", "This is the Recycle Bin. Empty it from the desktop."),
        Veto::Borrado => msg_lang(
            "Ya está borrado, pero algún programa lo tiene abierto. El sitio vuelve al reiniciar: «Reiniciar», no «Apagar».",
            "Already deleted, but some program still has it open. The space comes back after a restart: “Restart”, not “Shut down”.",
        ),
        Veto::Contenedor => msg_lang("Es una carpeta principal: abre y elige lo de dentro.", "This is a main folder: open it and pick from inside."),
        Veto::Propio => msg_lang("Aquí está Todo Downloader o lo que guarda.", "Todo Downloader or its data lives here."),
        Veto::SinRuta => msg_lang("Su nombre o su sitio no son normales: no se puede tocar con seguridad.", "Its name or location is unusual: it cannot be handled safely."),
        Veto::OtroDisco => msg_lang("Tiene otro disco dentro.", "Another drive is mounted inside."),
    }
}

fn texto_fallo(f: &Fallo) -> String {
    let s = |es: &'static str, en: &'static str| msg_lang(es, en).to_string();
    match f {
        Fallo::Vetado(v) => texto_veto(*v).into(),
        Fallo::EnUso(q) if q.is_empty() => s("Lo tiene abierto otro programa. Ciérralo y vuelve a probar.", "Another program has it open. Close it and try again."),
        Fallo::EnUso(q) => format!("{} {}. {}", msg_lang("Lo tiene abierto", "Open in"), q.join(", "), msg_lang("Ciérralo y vuelve a probar.", "Close it and try again.")),
        Fallo::SinPermiso => s(
            "Windows no te deja: es de otro usuario o del sistema.",
            "You are not allowed to: it belongs to another user or to the system.",
        ),
        Fallo::NoEsta => s("Ya no está, o ha cambiado. Vuelve a escanear.", "It is gone, or it has changed. Scan again."),
        Fallo::Cancelado => s("Cancelado: sigue en su sitio.", "Cancelled: it is still there."),
        Fallo::RutaLarga => s("La ruta es demasiado larga para la papelera. Acorta el nombre de alguna carpeta.", "The path is too long for the Recycle Bin. Shorten a folder name."),
        Fallo::NombreRaro => s("La papelera no admite ese nombre. Cámbiaselo y vuelve a probar.", "The Recycle Bin does not accept that name. Rename it and try again."),
        Fallo::Otro(e) => e.clone(),
    }
}

/// Lo que conviene saber de algo que se ve en la lista y no se entiende.
fn que_es(a: &Arbol, n: u32) -> Option<&'static str> {
    if a.marca(n, CERRADA) {
        return Some(msg_lang("No se ha podido mirar entera: hace falta permiso.", "Could not be read completely: permission needed."));
    }
    if a.marca(n, EN_LA_NUBE) {
        return Some(msg_lang("Está solo en la nube: aquí no ocupa.", "Only in the cloud: takes no space here."));
    }
    if a.marca(n, ENLACE) {
        return Some(msg_lang("Es un enlace, u otro nombre de un archivo ya contado: no ocupa.", "A link, or another name of a file already counted: takes no space."));
    }
    match a.nombre(n) {
        "$Deleted" => Some(msg_lang(
            "Archivos ya borrados que algún programa todavía tiene abiertos. El sitio vuelve al cerrarlo o al reiniciar.",
            "Files already deleted that some program still has open. The space comes back when it closes or after a restart.",
        )),
        "$MFT" => Some(msg_lang("El índice del disco: dónde está cada archivo.", "The drive's index: where each file is.")),
        "WinSxS" => Some(msg_lang("Componentes de Windows. Ocupa menos de lo que parece.", "Windows components. Takes less than it seems.")),
        _ => None,
    }
}

fn fecha(s: u32) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_opt(i64::from(s), 0).single() {
        Some(d) if s > 0 => d.format("%d/%m/%Y").to_string(),
        _ => "—".into(),
    }
}

fn cuantos_archivos(n: u32) -> String {
    format!("{} {}", miles(u64::from(n)), if n == 1 { msg_lang("archivo", "file") } else { msg_lang("archivos", "files") })
}

fn miles(n: u64) -> String {
    let s = n.to_string();
    let punto = if i18n::lang() == Lang::Es { '.' } else { ',' };
    let mut v = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            v.push(punto);
        }
        v.push(c);
    }
    v
}

/// Abre la carpeta donde está, con él elegido si se puede.
fn ensenar(ruta: &std::path::Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Una comilla no puede estar en un nombre de Windows.
        let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", ruta.display())).spawn();
    }
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg("-R").arg(ruta).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(d) = ruta.parent() {
        let _ = open::that(d);
    }
}

/// Dónde se quita de verdad lo que aquí no se deja: el texto del botón, y lo que abre.
#[cfg(windows)]
fn donde_se_quita(v: Veto) -> Option<(&'static str, String)> {
    // Con la ruta entera: por el nombre solo, podría abrirse otro.
    let propio = |exe: &str| format!(r"{}\System32\{exe}", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()));
    Some(match v {
        Veto::Programas => (msg_lang("Desinstalar en Windows…", "Uninstall in Windows…"), "ms-settings:appsfeatures".into()),
        Veto::Sistema | Veto::WindowsViejo => (msg_lang("Abrir Almacenamiento…", "Open Storage…"), "ms-settings:storagesense".into()),
        Veto::Restauracion => (msg_lang("Abrir Protección del sistema…", "Open System Protection…"), propio("SystemPropertiesProtection.exe")),
        Veto::Paginacion => (msg_lang("Abrir Rendimiento…", "Open Performance…"), propio("SystemPropertiesPerformance.exe")),
        Veto::Papelera => (msg_lang("Abrir la papelera", "Open the Recycle Bin"), String::new()),
        _ => return None,
    })
}

#[cfg(not(windows))]
fn donde_se_quita(v: Veto) -> Option<(&'static str, String)> {
    (cfg!(target_os = "macos") && v == Veto::Programas).then(|| (msg_lang("Abrir Aplicaciones", "Open Applications"), "/Applications".into()))
}

/// Lo que ocupan los archivos ya borrados que alguien tiene abiertos.
fn retenido(a: &Arbol) -> u64 {
    let dentro = |n: u32, como: &str| a.hijos(n).iter().copied().find(|x| a.nombre(*x) == como);
    dentro(0, "$Extend").and_then(|n| dentro(n, "$Deleted")).map_or(0, |n| a.bytes(n))
}

/// Un reinicio entero, que no guarda nada de lo abierto. Sin `/f` y con cero
/// segundos, el programa que tenga algo sin guardar puede pararlo.
fn reiniciar_windows() -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const SIN_VENTANA: u32 = 0x0800_0000;
        let exe = format!(r"{}\System32\shutdown.exe", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()));
        let r = std::process::Command::new(exe).args(["/r", "/t", "0"]).creation_flags(SIN_VENTANA).output()?;
        if !r.status.success() {
            return Err(std::io::Error::other(String::from_utf8_lossy(&r.stderr).trim().to_string()));
        }
    }
    Ok(())
}

fn abrir_papelera() {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg("shell:RecycleBinFolder").spawn();
    #[cfg(target_os = "macos")]
    let _ = open::that(PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".Trash"));
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = open::that("trash:///");
}

impl Estado {
    pub fn escanear(&mut self, ctx: &egui::Context, ruta: PathBuf, profundo: bool) {
        self.parar();
        self.error = None;
        self.unidades = disco::unidades();
        self.unidad = disco::es_unidad(&ruta).then(|| self.unidades.iter().find(|u| u.ruta == ruta).cloned()).flatten();
        let (tx, rx) = mpsc::channel();
        let avance = Arc::new(Avance::default());
        let (av, r, ctx) = (avance.clone(), ruta.clone(), ctx.clone());
        std::thread::spawn(move || {
            let visto = if profundo { profundo::escanear(&r).map_err(|e| e.to_string()) } else { disco::recorrer::recorrer(&r, &av).map_err(|e| e.to_string()) };
            let cerradas = av.cerradas.load(Ordering::Relaxed);
            let _ = tx.send(visto.map(|v| v.map(|v| (Arbol::montar(r, v), cerradas))));
            ctx.request_repaint();
        });
        let usado = self.unidad.as_ref().map_or(0, |u| u.total - u.libre);
        self.marcha = Some(Marcha { rx, avance, desde: Instant::now(), ruta, profundo, usado });
    }

    pub fn parar(&mut self) {
        if let Some(m) = self.marcha.take() {
            m.avance.parar.store(true, Ordering::Relaxed);
        }
    }

    fn recibir(&mut self) {
        if let Some(m) = &self.marcha {
            let r = match m.rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => Err("—".into()),
            };
            let (tardo, hondo) = (m.desde.elapsed(), m.profundo);
            self.marcha = None;
            match r {
                Ok(Some((a, cerradas))) => {
                    let (unidad, unidades) = (self.unidad.take(), std::mem::take(&mut self.unidades));
                    let (apartado, cuales) = (self.apartado, self.cuales);
                    *self = Self { arbol: Some(a), unidad, unidades, apartado, cuales, profundo: hondo, cerradas, tardo, reglas: Some(Reglas::nuevas()), ..Default::default() };
                    self.abiertas.insert(0);
                }
                Ok(None) if hondo => self.error = Some(msg_lang("Sin permiso de administrador no se puede leer el índice del disco.", "The drive's index cannot be read without administrator permission.").into()),
                Ok(None) => {}
                Err(e) => self.error = Some(format!("{} {e}", msg_lang("No se ha podido escanear:", "Could not scan:"))),
            }
        }
    }

    fn recibir_quitados(&mut self) -> Option<String> {
        let q = self.quitando.as_mut()?;
        let mut llegan = Vec::new();
        let acaba = loop {
            match q.rx.try_recv() {
                Ok(x) => llegan.push(x),
                Err(e) => break e == mpsc::TryRecvError::Disconnected,
            }
        };
        q.van += llegan.len();
        let a = self.arbol.as_mut()?;
        for (n, r) in llegan {
            match r {
                Ok(()) => {
                    self.quitado += a.bytes(n);
                    self.marcados.remove(&n);
                    if self.elegido.is_some_and(|e| a.dentro(e, n)) {
                        self.elegido = None;
                    }
                    if a.dentro(self.dentro, n) {
                        self.dentro = a.padre(n).unwrap_or(0);
                    }
                    a.quitar(n);
                }
                Err(f) => self.fallos.push((a.ruta(n), f)),
            }
            (self.filas, self.grandes, self.tipos) = (None, None, None);
        }
        if !acaba {
            return None;
        }
        self.quitando = None;
        let bytes = std::mem::take(&mut self.quitado);
        self.unidades = disco::unidades();
        if let Some(u) = &mut self.unidad {
            u.libre = self.unidades.iter().find(|x| x.ruta == u.ruta).map_or(u.libre, |x| x.libre);
        }
        (bytes > 0).then(|| {
            let t = tam_legible(bytes);
            if i18n::lang() == Lang::Es {
                format!("{t} en la papelera. El sitio vuelve al vaciarla.")
            } else {
                format!("{t} in the Recycle Bin. The space comes back once you empty it.")
            }
        })
    }

    fn quitar_marcados(&mut self, ctx: &egui::Context) {
        let Some(a) = &self.arbol else { return };
        let v: Vec<(u32, Pedido)> = self.marcados.iter().map(|&n| (n, Pedido { ruta: a.ruta(n), carpeta: a.marca(n, CARPETA) })).collect();
        let (tx, rx) = mpsc::channel();
        self.fallos.clear();
        self.quitando = Some(Quitando { rx, van: 0, son: v.len() });
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let reglas = Reglas::nuevas();
            for (n, p) in v {
                if tx.send((n, papelera::a_la_papelera(&reglas, &p))).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
    }

    fn veto(&mut self, n: u32) -> Option<Veto> {
        let (Some(a), Some(r)) = (&self.arbol, &self.reglas) else { return Some(Veto::Raiz) };
        *self.vetos.entry(n).or_insert_with(|| if a.cadena(n).iter().any(|x| a.marca(*x, RARO)) { Some(Veto::SinRuta) } else { r.veto(&a.ruta(n)) })
    }

    /// Marca o desmarca. Una carpeta marcada ya incluye lo de dentro.
    fn marcar(&mut self, n: u32) {
        if n == 0 || self.marcados.remove(&n) || self.veto(n).is_some() {
            return;
        }
        let Some(a) = &self.arbol else { return };
        if a.cadena(n).iter().any(|x| self.marcados.contains(x)) {
            return;
        }
        self.marcados.retain(|&m| !a.dentro(m, n));
        self.marcados.insert(n);
    }

    fn hacer(&mut self, ctx: &egui::Context, acc: Vec<Accion>) {
        for x in acc {
            let Some(a) = &self.arbol else { return };
            match x {
                Accion::Elegir(n) => {
                    // Que se vea en la lista, aunque su carpeta estuviera cerrada.
                    self.abiertas.extend(a.cadena(n).into_iter().rev().skip(1));
                    (self.elegido, self.filas, self.buscarlo) = (Some(n), None, true);
                }
                Accion::Desplegar(n) => {
                    if !self.abiertas.remove(&n) {
                        self.abiertas.insert(n);
                    }
                    self.filas = None;
                }
                Accion::Entrar(n) => {
                    let n = if a.marca(n, CARPETA) { n } else { a.padre(n).unwrap_or(0) };
                    self.abiertas.insert(n);
                    (self.dentro, self.filas) = (n, None);
                }
                Accion::Marcar(n) => self.marcar(n),
                Accion::Ensenar(n) => ensenar(&a.ruta(n)),
                Accion::Quitar(Veto::Papelera) => abrir_papelera(),
                Accion::Quitar(v) => {
                    if let Some((_, que)) = donde_se_quita(v) {
                        let _ = open::that(que);
                    }
                }
                Accion::Copiar(n) => ctx.copy_text(a.ruta(n).to_string_lossy().into_owned()),
            }
        }
    }

    /// Devuelve lo que haya que avisar.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<String> {
        self.recibir();
        let aviso = self.recibir_quitados();
        if self.marcha.is_some() || self.quitando.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(120));
        }
        // Lo que se confirma es lo que se ha leído: detrás no se cambia nada.
        if self.confirmar || self.reiniciar || self.quitando.is_some() {
            ui.disable();
        }
        if self.marcha.is_some() {
            self.escaneando(ui);
        } else if self.arbol.is_some() {
            self.resultado(ui);
        } else {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.portada(ui));
        }
        self.ventana_confirmar(ui.ctx());
        self.ventana_reiniciar(ui.ctx());
        self.ventana_fallos(ui.ctx());
        aviso
    }

    fn portada(&mut self, ui: &mut egui::Ui) {
        if self.unidades.is_empty() {
            self.unidades = disco::unidades();
        }
        ui.label(RichText::new(msg_lang("Qué ocupa tu disco", "What fills your drive")).size(22.0).strong());
        ui.label(
            RichText::new(msg_lang(
                "Mira todas las carpetas, también las ocultas, y enseña lo que más ocupa. Escanear no cambia nada.",
                "Looks at every folder, hidden ones included, and shows what takes the most space. Scanning changes nothing.",
            ))
            .color(MUTED()),
        );
        ui.add_space(10.0);
        if let Some(e) = &self.error {
            ui.label(RichText::new(format!("⚠ {e}")).color(AMBER()));
            ui.add_space(6.0);
        }
        let mut pide = None;
        for u in &self.unidades {
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width().min(860.0));
                ui.horizontal(|ui| {
                    let ruta = u.ruta.to_string_lossy();
                    ui.label(RichText::new(ruta.trim_end_matches('\\')).size(17.0).strong());
                    if !u.nombre.is_empty() && u.nombre != ruta {
                        ui.label(RichText::new(&u.nombre).size(14.0));
                    }
                    ui.label(RichText::new(&u.sistema).size(11.0).color(MUTED()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !profundo::se_puede(u) {
                            if primary_button(ui, msg_lang("Analizar", "Scan")).clicked() {
                                pide = Some((u.ruta.clone(), false));
                            }
                            return;
                        }
                        // Primero el profundo: en un C: con millón y medio de archivos
                        // tarda segundos, y el otro, minutos.
                        if primary_button(ui, msg_lang("Escaneo profundo", "Deep scan"))
                            .on_hover_text(msg_lang(
                                "Lee de una vez el índice del disco: tarda segundos y ve también lo que no te deja abrir Windows. Pide permiso de administrador, solo para leer.",
                                "Reads the drive's index in one go: it takes seconds and also sees what Windows will not let you open. Asks for administrator permission, only to read.",
                            ))
                            .clicked()
                        {
                            pide = Some((u.ruta.clone(), true));
                        }
                        if soft_button(ui, msg_lang("Escaneo normal", "Normal scan"))
                            .on_hover_text(msg_lang(
                                "Carpeta por carpeta y sin permiso de administrador. En un disco grande tarda minutos.",
                                "Folder by folder and without administrator permission. On a large drive it takes minutes.",
                            ))
                            .clicked()
                        {
                            pide = Some((u.ruta.clone(), false));
                        }
                    });
                });
                ui.add_space(4.0);
                let usado = u.total - u.libre;
                let parte = usado as f32 / u.total.max(1) as f32;
                barra(ui, parte, if parte > 0.9 { AMBER() } else { CYAN() }, 8.0);
                ui.add_space(3.0);
                ui.label(
                    RichText::new(format!("{} {} {} {}", tam_legible(u.libre), msg_lang("libres", "free"), msg_lang("de", "of"), tam_legible(u.total)))
                        .size(12.0)
                        .color(MUTED()),
                );
            });
            ui.add_space(8.0);
        }
        ui.horizontal(|ui| {
            if soft_button(ui, msg_lang("🗀 Elegir una carpeta…", "🗀 Choose a folder…")).clicked() {
                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                    pide = Some((d, false));
                }
            }
            if soft_button(ui, msg_lang("Abrir la papelera", "Open the Recycle Bin")).clicked() {
                abrir_papelera();
            }
        });
        #[cfg(windows)]
        {
            ui.add_space(8.0);
            let mut esta = *self.en_clic_derecho.get_or_insert_with(clic_derecho::puesto);
            if ui.checkbox(&mut esta, msg_lang("Ponerlo en el clic derecho de Windows, sobre carpetas y unidades", "Add it to the Windows right-click menu, on folders and drives")).changed() {
                if let Err(e) = clic_derecho::poner(esta) {
                    self.error = Some(e);
                }
                self.en_clic_derecho = Some(clic_derecho::puesto());
            }
        }
        if let Some((ruta, hondo)) = pide {
            self.escanear(&ui.ctx().clone(), ruta, hondo);
        }
    }

    fn escaneando(&mut self, ui: &mut egui::Ui) {
        let Some(m) = &self.marcha else { return };
        let (cosas, bytes) = (m.avance.cosas.load(Ordering::Relaxed), m.avance.bytes.load(Ordering::Relaxed));
        let mut para = false;
        ui.add_space(ui.available_height() * 0.25);
        ui.vertical_centered(|ui| {
            ui.add(egui::Spinner::new().size(34.0).color(ACCENT()));
            ui.add_space(10.0);
            ui.label(RichText::new(m.ruta.to_string_lossy()).size(18.0).strong());
            ui.add_space(4.0);
            if m.profundo {
                ui.label(msg_lang("Leyendo el índice del disco…", "Reading the drive's index…"));
                ui.label(RichText::new(msg_lang("Si Windows pregunta, acepta: solo es para leer.", "If Windows asks, accept: it is only for reading.")).color(MUTED()));
            } else {
                ui.label(format!("{} {} · {}", miles(cosas), msg_lang("archivos y carpetas", "files and folders"), tam_legible(bytes)));
                if m.usado > 0 {
                    ui.add_space(8.0);
                    let ancho = 360.0;
                    let (r, _) = ui.allocate_exact_size(egui::vec2(ancho, 6.0), egui::Sense::hover());
                    pinta_barra(ui, r, (bytes as f32 / m.usado as f32).min(1.0), CYAN());
                }
                ui.add_space(12.0);
                para = soft_button(ui, msg_lang("Cancelar", "Cancel")).clicked();
            }
        });
        if para {
            self.parar();
        }
    }

    fn resultado(&mut self, ui: &mut egui::Ui) {
        let mut acc = Vec::new();
        self.cabecera(ui, &mut acc);
        if self.arbol.is_none() || self.marcha.is_some() {
            return;
        }
        if !self.marcados.is_empty() || self.quitando.is_some() {
            egui::TopBottomPanel::bottom("disco_pie").frame(egui::Frame::none().inner_margin(Margin { top: 8.0, ..Default::default() })).show_separator_line(false).show_inside(ui, |ui| self.pie(ui));
        }
        match self.apartado {
            Apartado::Mapa => {
                let alto = ui.available_height();
                egui::TopBottomPanel::bottom("disco_mapa")
                    .resizable(true)
                    .default_height(alto * 0.5)
                    .height_range(110.0..=(alto - 130.0).max(120.0))
                    .frame(egui::Frame::none().inner_margin(Margin { top: 8.0, ..Default::default() }))
                    .show_inside(ui, |ui| {
                        self.leyenda(ui);
                        self.mapa(ui, &mut acc);
                    });
                self.lista(ui, &mut acc);
            }
            Apartado::Grandes => self.mayores(ui, &mut acc),
            Apartado::Tipos => self.por_tipos(ui),
        }
        self.hacer(&ui.ctx().clone(), acc);
    }

    fn cabecera(&mut self, ui: &mut egui::Ui, acc: &mut Vec<Accion>) {
        let Some(a) = &self.arbol else { return };
        let mut volver = false;
        let mut otra = None;
        ui.horizontal(|ui| {
            volver = soft_button(ui, "⬅").on_hover_text(msg_lang("Elegir otro disco o carpeta", "Choose another drive or folder")).clicked();
            if soft_button(ui, "🔄").on_hover_text(msg_lang("Volver a escanear", "Scan again")).clicked() {
                otra = Some(self.profundo);
            }
            ui.add_space(4.0);
            // Dónde se está: cada trozo lleva a su carpeta.
            let cadena = a.cadena(self.dentro);
            let salta = cadena.len().saturating_sub(4);
            for (i, n) in cadena.iter().enumerate().filter(|(i, _)| *i == 0 || *i > salta) {
                if i > 0 {
                    ui.label(RichText::new(if i == salta + 1 && salta > 0 { "› … ›" } else { "›" }).color(MUTED()));
                }
                let t = if i == 0 { a.raiz.to_string_lossy().into_owned() } else { recorta(a.nombre(*n), 26) };
                if ui.add(egui::Label::new(RichText::new(t).size(15.0).strong()).selectable(false).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    acc.push(Accion::Entrar(*n));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for (x, t) in [(Apartado::Tipos, msg_lang("Por tipo", "By type")), (Apartado::Grandes, msg_lang("Los más grandes", "Biggest files")), (Apartado::Mapa, msg_lang("Carpetas y mapa", "Folders and map"))] {
                    if ui.selectable_label(self.apartado == x, t).clicked() {
                        self.apartado = x;
                    }
                }
            });
        });
        let mut hondo = false;
        ui.horizontal_wrapped(|ui| {
            let mut t = format!("{} · {}", tam_legible(a.bytes(self.dentro)), cuantos_archivos(a.archivos(self.dentro)));
            if let Some(u) = &self.unidad {
                t += &format!(" · {} {}", tam_legible(u.libre), msg_lang("libres", "free"));
            }
            t += &format!(" · {:.1} s", self.tardo.as_secs_f32());
            ui.label(RichText::new(t).size(12.0).color(MUTED()));
            if self.cerradas > 0 {
                ui.label(RichText::new(format!("⚠ {} {}", miles(self.cerradas), if self.cerradas == 1 { msg_lang("carpeta sin permiso", "folder without permission") } else { msg_lang("carpetas sin permiso", "folders without permission") })).size(12.0).color(AMBER()));
            }
            // Lo usado que no sale en la lista: justo lo que no se entiende
            // cuando un disco está lleno y no se sabe de qué.
            if let Some(u) = &self.unidad {
                let falta = (u.total - u.libre).saturating_sub(a.bytes(0));
                if falta > 1 << 30 && falta > (u.total - u.libre) / 50 {
                    ui.label(RichText::new(format!("⚠ {} {}", tam_legible(falta), msg_lang("usados que no se ven aquí", "in use that cannot be seen here"))).size(12.0).color(AMBER()));
                    hondo = profundo::se_puede(u) && !self.profundo && ui.small_button(msg_lang("Buscarlos con el escaneo profundo", "Find them with the deep scan")).clicked();
                }
            }
        });
        let retenido = if self.profundo { retenido(a) } else { 0 };
        if retenido > 100 << 20 {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("⚠ {} {}", tam_legible(retenido), msg_lang("ya borrados que algún programa todavía retiene.", "already deleted that some program is still holding.")))
                        .size(12.0)
                        .color(AMBER()),
                );
                self.reiniciar |= ui.small_button(msg_lang("Liberarlos reiniciando…", "Free them by restarting…")).clicked();
            });
        }
        ui.add_space(4.0);
        if hondo {
            otra = Some(true);
        }
        if let Some(hondo) = otra {
            let ruta = a.raiz.clone();
            self.escanear(&ui.ctx().clone(), ruta, hondo);
        } else if volver {
            *self = Self { apartado: self.apartado, ..Default::default() };
        }
    }

    fn pie(&mut self, ui: &mut egui::Ui) {
        let Some(a) = &self.arbol else { return };
        fila(ui, |ui| {
            if let Some(q) = &self.quitando {
                ui.spinner();
                ui.label(format!("{} {}/{}", msg_lang("Mandando a la papelera…", "Moving to the Recycle Bin…"), q.van, q.son));
                return;
            }
            let suma = self.marcados.iter().map(|&n| a.bytes(n)).sum();
            ui.label(RichText::new(tam_legible(suma)).size(18.0).strong());
            let n = self.marcados.len();
            ui.label(RichText::new(format!("{n} {}", if n == 1 { msg_lang("marcado", "selected") } else { msg_lang("marcados", "selected") })).color(MUTED()));
            if primary_button(ui, msg_lang("🗑 Mandar a la papelera…", "🗑 Move to the Recycle Bin…")).clicked() {
                self.confirmar = true;
            }
            if soft_button(ui, msg_lang("Desmarcar", "Clear")).clicked() {
                self.marcados.clear();
            }
        });
    }

    fn lista(&mut self, ui: &mut egui::Ui, acc: &mut Vec<Accion>) {
        let Some(a) = &self.arbol else { return };
        let filas = self.filas.take().unwrap_or_else(|| {
            let mut v = Vec::new();
            let mut pila: Vec<(u32, u16)> = a.hijos(self.dentro).iter().rev().map(|n| (*n, 0)).collect();
            while let Some((n, h)) = pila.pop() {
                v.push((n, h));
                if self.abiertas.contains(&n) {
                    pila.extend(a.hijos(n).iter().rev().map(|n| (*n, h + 1)));
                }
            }
            v
        });
        titulos(ui);
        ui.spacing_mut().item_spacing.y = 2.0;
        let mut zona = egui::ScrollArea::vertical().id_source("disco_lista").auto_shrink([false, false]);
        if std::mem::take(&mut self.buscarlo) {
            if let Some(i) = self.elegido.and_then(|e| filas.iter().position(|f| f.0 == e)) {
                let paso = FILA + ui.spacing().item_spacing.y;
                zona = zona.vertical_scroll_offset((i as f32 * paso - ui.available_height() / 2.0).max(0.0));
            }
        }
        zona.show_rows(ui, FILA, filas.len(), |ui, r| {
            for (n, h) in &filas[r] {
                self.fila(ui, *n, Some(*h), acc);
            }
        });
        self.filas = Some(filas);
    }

    /// Una fila. Sin `hondo` es la lista de los más grandes, que enseña dónde está.
    fn fila(&mut self, ui: &mut egui::Ui, n: u32, hondo: Option<u16>, acc: &mut Vec<Accion>) {
        let veto = self.veto(n);
        let Some(a) = &self.arbol else { return };
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), FILA), egui::Sense::click());
        let carpeta = a.marca(n, CARPETA);
        let (casilla, dentro) = (self.marcados.contains(&n), a.cadena(n).iter().rev().skip(1).any(|x| self.marcados.contains(x)));
        let c = Columnas::de(rect);
        let p = ui.painter_at(rect);
        if self.elegido == Some(n) {
            p.rect_filled(rect, 6.0, ACCENT().gamma_multiply(0.22));
        } else if resp.hovered() {
            p.rect_filled(rect, 6.0, CARD_HOVER());
        }
        // La casilla, o por qué no la hay.
        let caja = egui::Rect::from_center_size(egui::pos2(rect.left() + 14.0, rect.center().y), egui::vec2(14.0, 14.0));
        if veto.is_some() {
            p.text(caja.center(), egui::Align2::CENTER_CENTER, "🔒", egui::FontId::proportional(11.0), MUTED());
        } else {
            let lleno = casilla || dentro;
            p.rect(caja, 3.0, if lleno { ACCENT() } else { Color32::TRANSPARENT }, Stroke::new(1.2f32, if lleno { ACCENT() } else { MUTED() }));
            if lleno {
                let (c, k) = (caja.center(), Stroke::new(1.8f32, Color32::WHITE));
                p.line_segment([c + egui::vec2(-3.5, 0.0), c + egui::vec2(-1.0, 3.0)], k);
                p.line_segment([c + egui::vec2(-1.0, 3.0), c + egui::vec2(4.0, -3.0)], k);
            }
        }
        let sangria = 30.0 + f32::from(hondo.unwrap_or(0).min(30)) * 16.0;
        let flecha = egui::Rect::from_min_size(egui::pos2(rect.left() + sangria, rect.top()), egui::vec2(18.0, FILA));
        if hondo.is_some() && !a.hijos(n).is_empty() {
            let c = flecha.center();
            let v = if self.abiertas.contains(&n) { [(-4.0, -2.0), (4.0, -2.0), (0.0, 3.0)] } else { [(-2.0, -4.0), (3.0, 0.0), (-2.0, 4.0)] };
            p.add(egui::Shape::convex_polygon(v.iter().map(|(x, y)| c + egui::vec2(*x, *y)).collect(), MUTED(), Stroke::NONE));
        }
        let mut x = flecha.right() + 2.0;
        if carpeta {
            // Pintada: la del texto sale torcida y muy pequeña.
            let o = egui::pos2(x, rect.center().y - 5.5);
            p.rect_filled(egui::Rect::from_min_size(o, egui::vec2(7.0, 4.0)), 1.5, AMBER());
            p.rect_filled(egui::Rect::from_min_size(o + egui::vec2(0.0, 2.0), egui::vec2(14.0, 9.5)), 1.5, AMBER());
        } else {
            p.rect_filled(egui::Rect::from_center_size(egui::pos2(x + 7.0, rect.center().y), egui::vec2(10.0, 10.0)), 2.0, color(Clase::de(a.nombre(n))));
        }
        x += 21.0;
        let tenue = a.marca(n, OCULTO | SISTEMA | ENLACE | EN_LA_NUBE | CERRADA);
        let tinta = if tenue { MUTED() } else { TEXT() };
        let mut nombre = a.nombre(n).to_string();
        if a.marca(n, OCULTO) {
            nombre += msg_lang("  · oculto", "  · hidden");
        }
        let sitio = c.barra.left() - 10.0 - x;
        let g = una_linea(ui, &nombre, 13.0, tinta, sitio);
        let ancho = g.size().x;
        p.galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, tinta);
        if hondo.is_none() && sitio - ancho > 80.0 {
            let donde = a.padre(n).map(|d| a.ruta(d).to_string_lossy().into_owned()).unwrap_or_default();
            let g = una_linea(ui, &donde, 11.0, MUTED(), sitio - ancho - 14.0);
            p.galley(egui::pos2(x + ancho + 14.0, rect.center().y - g.size().y / 2.0), g, MUTED());
        }
        let de = if hondo.is_some() { a.padre(n).unwrap_or(0) } else { 0 };
        let parte = a.bytes(n) as f32 / a.bytes(de).max(1) as f32;
        pinta_barra(ui, c.barra, parte, CYAN());
        let pon = |x: f32, t: String, k: Color32| p.text(egui::pos2(x, rect.center().y), egui::Align2::RIGHT_CENTER, t, egui::FontId::proportional(12.5), k);
        pon(c.parte, format!("{:.1} %", parte * 100.0), MUTED());
        pon(c.ocupa, tam_legible(a.bytes(n)), TEXT());
        pon(c.archivos, if carpeta { miles(u64::from(a.archivos(n))) } else { String::new() }, MUTED());
        pon(c.fecha, fecha(a.fecha(n)), MUTED());

        let raton = resp.interact_pointer_pos();
        if resp.double_clicked() {
            acc.push(if carpeta { Accion::Entrar(n) } else { Accion::Ensenar(n) });
        } else if resp.clicked() {
            acc.push(match raton {
                Some(q) if q.x < rect.left() + 28.0 => Accion::Marcar(n),
                Some(q) if carpeta && hondo.is_some() && q.x < flecha.right() + 2.0 => Accion::Desplegar(n),
                _ => Accion::Elegir(n),
            });
        }
        let resp = resp.on_hover_ui_at_pointer(|ui| self.pista(ui, n, veto));
        resp.context_menu(|ui| self.menu(ui, n, veto, acc));
    }

    fn pista(&self, ui: &mut egui::Ui, n: u32, veto: Option<Veto>) {
        let Some(a) = &self.arbol else { return };
        ui.set_max_width(440.0);
        ui.label(RichText::new(a.ruta(n).to_string_lossy()).strong());
        let mut t = tam_legible(a.bytes(n));
        // Comprimido, disperso o en la nube: lo que mide no es lo que ocupa.
        if a.logico(n) > a.bytes(n) + a.bytes(n) / 5 + (1 << 20) {
            t += &format!(" ({} {})", msg_lang("mide", "size"), tam_legible(a.logico(n)));
        }
        if a.marca(n, CARPETA) {
            t += &format!(" · {}", cuantos_archivos(a.archivos(n)));
        }
        ui.label(t);
        if let Some(q) = que_es(a, n) {
            ui.label(RichText::new(q).color(CYAN()));
        }
        if let Some(v) = veto {
            ui.label(RichText::new(format!("🔒 {}", texto_veto(v))).color(AMBER()));
        }
    }

    fn menu(&self, ui: &mut egui::Ui, n: u32, veto: Option<Veto>, acc: &mut Vec<Accion>) {
        let Some(a) = &self.arbol else { return };
        ui.set_min_width(210.0);
        ui.label(RichText::new(recorta(a.nombre(n), 40)).strong());
        ui.label(RichText::new(tam_legible(a.bytes(n))).size(11.5).color(MUTED()));
        ui.separator();
        let mut pon = |ui: &mut egui::Ui, t: &str, x: Accion| {
            if ui.button(t).clicked() {
                acc.push(x);
                ui.close_menu();
            }
        };
        if a.marca(n, CARPETA) {
            pon(ui, msg_lang("Ver solo esta carpeta", "Show only this folder"), Accion::Entrar(n));
        }
        pon(ui, msg_lang("Mostrar en la carpeta", "Show in folder"), Accion::Ensenar(n));
        pon(ui, msg_lang("Copiar la ruta", "Copy the path"), Accion::Copiar(n));
        ui.separator();
        match veto {
            Some(v) => {
                ui.set_max_width(320.0);
                ui.label(RichText::new(format!("🔒 {}", texto_veto(v))).size(11.5).color(MUTED()));
                if let Some((t, _)) = donde_se_quita(v) {
                    pon(ui, t, Accion::Quitar(v));
                }
            }
            None if self.marcados.contains(&n) => pon(ui, msg_lang("Desmarcar", "Unmark"), Accion::Marcar(n)),
            None => pon(ui, msg_lang("Marcar para quitar", "Mark for removal"), Accion::Marcar(n)),
        }
    }

    fn leyenda(&mut self, ui: &mut egui::Ui) {
        let Some(a) = &self.arbol else { return };
        let tipos = self.tipos.get_or_insert_with(|| a.por_tipo());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(12.0, 2.0);
            for c in Clase::TODAS {
                if tipos[c as usize].0 > 0 {
                    muestra(ui, c, nombre_clase(c));
                }
            }
        });
        ui.add_space(4.0);
    }

    fn mapa(&mut self, ui: &mut egui::Ui, acc: &mut Vec<Accion>) {
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click());
        {
            let Some(a) = &self.arbol else { return };
            let clave = (a.version, self.dentro, [rect.left(), rect.top(), rect.width(), rect.height()].map(|v| v.round() as i32));
            if self.cuadros_de != Some(clave) {
                self.cuadros = mapa::cuadros(a, self.dentro, Caja { x: rect.left(), y: rect.top(), w: rect.width(), h: rect.height() });
                self.cuadros_de = Some(clave);
            }
        }
        let sobre = resp.hover_pos().and_then(|q| mapa::en(&self.cuadros, q.x, q.y)).map(|q| q.n);
        if resp.secondary_clicked() {
            self.menu_de = sobre;
        }
        let vetos = (sobre.and_then(|n| self.veto(n)), self.menu_de.and_then(|n| self.veto(n)));
        let Some(a) = &self.arbol else { return };
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 4.0, PANEL());
        let mut malla = egui::Mesh::default();
        let mut textos = Vec::new();
        for q in &self.cuadros {
            let r = caja(q.caja);
            if !q.hoja {
                if q.titulo {
                    p.rect_filled(r.shrink(0.5), 2.0, CARD());
                    textos.push((egui::pos2(r.left() + 5.0, r.top() + mapa::TITULO / 2.0), a.nombre(q.n), r.width() - 10.0, 11.0, TEXT()));
                }
                continue;
            }
            let marcado = !self.marcados.is_empty() && a.cadena(q.n).iter().any(|x| self.marcados.contains(x));
            // Casi blanco: ningún tipo es de ese color.
            let base = if marcado { Color32::from_rgb(236, 239, 245) } else { color(clase_de(a, q.n)) };
            almohadilla(&mut malla, r.shrink(if r.width() > 14.0 && r.height() > 14.0 { 1.0 } else { 0.4 }), base);
            if r.width() > 58.0 && r.height() > 20.0 {
                textos.push((egui::pos2(r.left() + 6.0, r.top() + 11.0), a.nombre(q.n), r.width() - 12.0, 11.5, tinta_sobre(base)));
                if r.height() > 36.0 {
                    textos.push((egui::pos2(r.left() + 6.0, r.top() + 26.0), "", r.width() - 12.0, 10.5, tinta_sobre(base)));
                }
            }
        }
        // Todo de una vez: son miles.
        p.add(egui::Shape::mesh(malla));
        let mut anterior = 0;
        for (i, (en, t, ancho, tam, k)) in textos.iter().enumerate() {
            let tamano;
            let t = if t.is_empty() {
                // Debajo del nombre va lo que ocupa.
                tamano = textos.get(anterior).and_then(|x| mapa::en(&self.cuadros, x.0.x, x.0.y)).map(|q| tam_legible(a.bytes(q.n))).unwrap_or_default();
                tamano.as_str()
            } else {
                anterior = i;
                t
            };
            let g = una_linea(ui, t, *tam, *k, *ancho);
            p.galley(*en - egui::vec2(0.0, g.size().y / 2.0), g, *k);
        }
        // Lo elegido y lo que hay debajo del ratón, con su marco.
        for (n, k) in [(self.elegido, Color32::WHITE), (sobre, Color32::from_white_alpha(170))] {
            if let Some(q) = n.and_then(|n| self.cuadros.iter().find(|q| q.n == n)) {
                p.rect_stroke(caja(q.caja).shrink(1.0), 2.0, Stroke::new(2.0f32, k));
            }
        }
        if let Some(n) = sobre {
            if resp.double_clicked() {
                acc.push(Accion::Entrar(n));
            } else if resp.clicked() {
                acc.push(Accion::Elegir(n));
            }
        }
        let resp = match sobre {
            Some(n) => resp.on_hover_ui_at_pointer(|ui| self.pista(ui, n, vetos.0)),
            None => resp,
        };
        if let Some(n) = self.menu_de {
            resp.context_menu(|ui| self.menu(ui, n, vetos.1, acc));
        }
    }

    fn mayores(&mut self, ui: &mut egui::Ui, acc: &mut Vec<Accion>) {
        let antes = (self.filtro.clone(), self.cuales);
        ui.horizontal(|ui| {
            ui.add(campo(&mut self.filtro).hint_text(msg_lang("Buscar por nombre o .extensión", "Search by name or .extension")).desired_width(260.0));
            for (x, t) in [(Cuales::Todos, msg_lang("Todos", "All")), (Cuales::Ocultos, msg_lang("Ocultos y del sistema", "Hidden and system")), (Cuales::Viejos, msg_lang("Sin cambios en un año", "Unchanged for a year"))] {
                ui.selectable_value(&mut self.cuales, x, t);
            }
        });
        ui.add_space(4.0);
        if antes != (self.filtro.clone(), self.cuales) {
            self.grandes = None;
        }
        let Some(a) = &self.arbol else { return };
        let v = self.grandes.take().unwrap_or_else(|| {
            let (busca, cuales) = (self.filtro.trim().to_lowercase(), self.cuales);
            let viejo = chrono::Local::now().timestamp() - 365 * 86400;
            a.grandes(1000, |a, i| {
                (match cuales {
                    Cuales::Todos => true,
                    // También lo que está dentro de una carpeta oculta.
                    Cuales::Ocultos => a.cadena(i).iter().any(|x| a.marca(*x, OCULTO | SISTEMA)),
                    Cuales::Viejos => a.fecha(i) > 0 && i64::from(a.fecha(i)) < viejo,
                }) && (busca.is_empty() || a.nombre(i).to_lowercase().contains(&busca))
            })
        });
        if v.is_empty() {
            ui.label(RichText::new(msg_lang("No hay ninguno así.", "None like that.")).color(MUTED()));
        } else {
            titulos(ui);
            ui.spacing_mut().item_spacing.y = 2.0;
            egui::ScrollArea::vertical().id_source("disco_grandes").auto_shrink([false, false]).show_rows(ui, FILA, v.len(), |ui, r| {
                for n in &v[r] {
                    self.fila(ui, *n, None, acc);
                }
            });
        }
        self.grandes = Some(v);
    }

    fn por_tipos(&mut self, ui: &mut egui::Ui) {
        let Some(a) = &self.arbol else { return };
        let v = *self.tipos.get_or_insert_with(|| a.por_tipo());
        let total = v.iter().map(|x| x.0).sum::<u64>().max(1);
        let mayor = v.iter().map(|x| x.0).max().unwrap_or(1).max(1);
        let mut orden = Clase::TODAS;
        orden.sort_by_key(|c| std::cmp::Reverse(v[*c as usize].0));
        ui.add_space(6.0);
        egui::Grid::new("disco_tipos").num_columns(5).spacing([18.0, 10.0]).show(ui, |ui| {
            for c in orden.into_iter().filter(|c| v[*c as usize].1 > 0) {
                let (bytes, cuantos) = v[c as usize];
                muestra(ui, c, nombre_clase(c));
                let (r, _) = ui.allocate_exact_size(egui::vec2((ui.ctx().available_rect().width() * 0.3).clamp(160.0, 520.0), 14.0), egui::Sense::hover());
                let mut lleno = r;
                lleno.set_width((r.width() * bytes as f32 / mayor as f32).max(1.0));
                ui.painter().rect_filled(lleno, Rounding { ne: 4.0, se: 4.0, ..Default::default() }, color(c));
                ui.label(RichText::new(tam_legible(bytes)).strong());
                ui.label(RichText::new(format!("{:.1} %", bytes as f64 * 100.0 / total as f64)).color(MUTED()));
                ui.label(RichText::new(cuantos_archivos(cuantos)).color(MUTED()));
                ui.end_row();
            }
        });
    }

    fn ventana_confirmar(&mut self, ctx: &egui::Context) {
        if !self.confirmar {
            return;
        }
        let Some(a) = self.arbol.as_ref().filter(|_| !self.marcados.is_empty()) else {
            self.confirmar = false;
            return;
        };
        let mut v: Vec<u32> = self.marcados.iter().copied().collect();
        v.sort_by_key(|n| std::cmp::Reverse(a.bytes(*n)));
        let (mut si, mut no) = (false, ctx.input(|i| i.key_pressed(egui::Key::Escape)));
        egui::Window::new(msg_lang("¿Mandar esto a la papelera?", "Move this to the Recycle Bin?"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(560.0);
                egui::ScrollArea::vertical().max_height(230.0).show(ui, |ui| {
                    for n in &v {
                        ui.horizontal(|ui| {
                            ui.add_sized([84.0, 18.0], egui::Label::new(RichText::new(tam_legible(a.bytes(*n))).strong()));
                            let t = a.ruta(*n).to_string_lossy().into_owned();
                            ui.add(egui::Label::new(&t).truncate()).on_hover_text(&t);
                        });
                    }
                });
                ui.separator();
                ui.label(RichText::new(tam_legible(v.iter().map(|n| a.bytes(*n)).sum())).size(18.0).strong());
                if v.iter().any(|n| papelera::de_programas(&a.ruta(*n))) {
                    ui.label(
                        RichText::new(msg_lang(
                            "⚠ Hay cosas que guarda un programa: puede perder ajustes o partidas, o tener que volver a bajarlas.",
                            "⚠ Some of it is kept by a program: it may lose settings or saves, or have to download it again.",
                        ))
                        .color(AMBER()),
                    );
                }
                ui.label(
                    RichText::new(if cfg!(windows) {
                        msg_lang(
                            "Podrás recuperarlo desde la papelera. El sitio no vuelve hasta que la vacíes. Si algo no cabe en ella, Windows te preguntará.",
                            "You can get it back from the Recycle Bin. The space does not come back until you empty it. If something does not fit, Windows will ask.",
                        )
                    } else {
                        msg_lang(
                            "Podrás recuperarlo desde la papelera. El sitio no vuelve hasta que la vacíes.",
                            "You can get it back from the trash. The space does not come back until you empty it.",
                        )
                    })
                    .size(12.0)
                    .color(MUTED()),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    si = primary_button(ui, msg_lang("Mandar a la papelera", "Move to the Recycle Bin")).clicked();
                    no |= soft_button(ui, msg_lang("Cancelar", "Cancel")).clicked();
                });
            });
        if si {
            self.quitar_marcados(ctx);
        }
        self.confirmar = !si && !no;
    }

    fn ventana_reiniciar(&mut self, ctx: &egui::Context) {
        if !self.reiniciar {
            return;
        }
        let (mut si, mut no) = (false, ctx.input(|i| i.key_pressed(egui::Key::Escape)));
        egui::Window::new(msg_lang("¿Reiniciar Windows ahora?", "Restart Windows now?")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(msg_lang(
                "Esos archivos ya están borrados, pero un programa o un servicio los tiene abiertos. Al reiniciar los suelta, y el sitio vuelve.",
                "Those files are already deleted, but a program or a service has them open. A restart makes it let go, and the space comes back.",
            ));
            ui.add_space(4.0);
            ui.label(RichText::new(msg_lang("⚠ Guarda antes lo que tengas a medias: se cierra todo.", "⚠ Save your work first: everything will be closed.")).color(AMBER()));
            ui.add_space(4.0);
            ui.label(
                RichText::new(msg_lang(
                    "«Apagar» y volver a encender puede no bastar: Windows guarda parte de lo que había abierto para arrancar antes.",
                    "“Shut down” and turning it on again may not be enough: Windows keeps part of what was open, to start faster.",
                ))
                .size(12.0)
                .color(MUTED()),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                si = primary_button(ui, msg_lang("Reiniciar ahora", "Restart now")).clicked();
                no |= soft_button(ui, msg_lang("Ahora no", "Not now")).clicked();
            });
        });
        if si {
            if let Err(e) = reiniciar_windows() {
                self.error = Some(format!("{} {e}", msg_lang("No se ha podido reiniciar:", "Could not restart:")));
            }
        }
        self.reiniciar = !si && !no;
    }

    fn ventana_fallos(&mut self, ctx: &egui::Context) {
        if self.fallos.is_empty() || self.quitando.is_some() {
            return;
        }
        let mut cerrar = false;
        egui::Window::new(msg_lang("Esto sigue en su sitio", "This is still there")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_width(560.0);
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                for (r, f) in &self.fallos {
                    ui.label(RichText::new(r.to_string_lossy()).strong());
                    ui.label(RichText::new(texto_fallo(f)).color(AMBER()));
                    ui.add_space(6.0);
                }
            });
            cerrar = primary_button(ui, msg_lang("Entendido", "Got it")).clicked();
        });
        if cerrar {
            self.fallos.clear();
        }
    }
}

/// Dónde va cada columna, contando desde la derecha.
struct Columnas {
    barra: egui::Rect,
    parte: f32,
    ocupa: f32,
    archivos: f32,
    fecha: f32,
}

impl Columnas {
    fn de(r: egui::Rect) -> Self {
        let fecha = r.right() - 10.0;
        let archivos = fecha - 88.0;
        let ocupa = archivos - 76.0;
        let parte = ocupa - 80.0;
        let barra = egui::Rect::from_min_max(egui::pos2(parte - 156.0, r.center().y - 3.0), egui::pos2(parte - 56.0, r.center().y + 3.0));
        Self { barra, parte, ocupa, archivos, fecha }
    }
}

fn titulos(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 18.0), egui::Sense::hover());
    let c = Columnas::de(r);
    let p = ui.painter();
    let pon = |x: f32, al, t: &str| p.text(egui::pos2(x, r.center().y), al, t, egui::FontId::proportional(11.0), MUTED());
    pon(r.left() + 52.0, egui::Align2::LEFT_CENTER, msg_lang("Nombre", "Name"));
    pon(c.barra.left(), egui::Align2::LEFT_CENTER, msg_lang("Parte", "Share"));
    pon(c.ocupa, egui::Align2::RIGHT_CENTER, msg_lang("Ocupa", "Size"));
    pon(c.archivos, egui::Align2::RIGHT_CENTER, msg_lang("Archivos", "Files"));
    pon(c.fecha, egui::Align2::RIGHT_CENTER, msg_lang("Cambiado", "Changed"));
}

fn caja(c: Caja) -> egui::Rect {
    egui::Rect::from_min_size(egui::pos2(c.x, c.y), egui::vec2(c.w, c.h))
}

fn pinta_barra(ui: &egui::Ui, r: egui::Rect, parte: f32, k: Color32) {
    ui.painter().rect_filled(r, r.height() / 2.0, CARD_HOVER());
    let mut lleno = r;
    lleno.set_width(r.width() * parte.clamp(0.0, 1.0));
    if lleno.width() >= 1.0 {
        ui.painter().rect_filled(lleno, r.height() / 2.0, k);
    }
}

fn barra(ui: &mut egui::Ui, parte: f32, k: Color32, alto: f32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), alto), egui::Sense::hover());
    pinta_barra(ui, r, parte, k);
}

fn muestra(ui: &mut egui::Ui, c: Clase, t: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 14.0), egui::Sense::hover());
        ui.painter().rect_filled(egui::Rect::from_center_size(r.center(), egui::vec2(10.0, 10.0)), 2.0, color(c));
        ui.label(RichText::new(t).size(11.5));
    });
}

/// Un texto que, si no cabe, acaba en puntos suspensivos.
fn una_linea(ui: &egui::Ui, t: &str, tam: f32, k: Color32, ancho: f32) -> Arc<egui::Galley> {
    let mut j = egui::text::LayoutJob::simple_singleline(t.into(), egui::FontId::proportional(tam), k);
    j.wrap = egui::text::TextWrapping::truncate_at_width(ancho.max(8.0));
    ui.painter().layout_job(j)
}

fn recorta(t: &str, letras: usize) -> String {
    if t.chars().count() <= letras {
        t.into()
    } else {
        t.chars().take(letras - 1).chain(['…']).collect()
    }
}

/// De qué es un cuadro: el de una carpeta sin abrir, lo mayor que tiene dentro.
fn clase_de(a: &Arbol, mut n: u32) -> Clase {
    while let Some(&h) = a.hijos(n).first() {
        n = h;
    }
    if a.marca(n, CARPETA) { Clase::Otro } else { Clase::de(a.nombre(n)) }
}

/// Negro o blanco, lo que más se lea encima.
pub fn tinta_sobre(k: Color32) -> Color32 {
    let [r, g, b, _] = k.to_array().map(|v| (f32::from(v) / 255.0).powf(2.2));
    if 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.27 { Color32::from_rgb(12, 14, 18) } else { Color32::WHITE }
}

/// Un rectángulo con algo de luz arriba a la izquierda.
fn almohadilla(m: &mut egui::Mesh, r: egui::Rect, k: Color32) {
    let da = |f: f32| {
        let [r, g, b, _] = k.to_array().map(|v| (f32::from(v) * f).min(255.0) as u8);
        Color32::from_rgb(r, g, b)
    };
    let i = m.vertices.len() as u32;
    for (p, f) in [(r.left_top(), 1.12), (r.right_top(), 0.98), (r.right_bottom(), 0.74), (r.left_bottom(), 0.92)] {
        m.colored_vertex(p, da(f));
    }
    m.add_triangle(i, i + 1, i + 2);
    m.add_triangle(i, i + 2, i + 3);
}

/// La ventana suelta del clic derecho: solo esto, sin cola, torrents ni red.
struct Suelta {
    estado: Estado,
    aviso: Option<(String, Instant)>,
}

impl eframe::App for Suelta {
    fn update(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) {
        egui::CentralPanel::default().frame(egui::Frame::none().fill(BG()).inner_margin(Margin::symmetric(18.0, 14.0))).show(ctx, |ui| {
            if let Some((t, desde)) = &self.aviso {
                if desde.elapsed() < Duration::from_secs(8) {
                    ui.label(RichText::new(t).color(GREEN()));
                    ctx.request_repaint_after(Duration::from_secs(1));
                }
            }
            if let Some(t) = self.estado.ui(ui) {
                self.aviso = Some((t, Instant::now()));
            }
        });
    }
}

/// El idioma del programa, sin abrirlo entero. Devuelve sus ajustes.
pub fn poner_idioma() -> String {
    let ajustes = eframe::storage_dir(ID_AJUSTES).and_then(|d| std::fs::read_to_string(d.join("app.ron")).ok()).unwrap_or_default();
    i18n::set_lang(if ajustes.contains("lang:En") { Lang::En } else { Lang::Es });
    ajustes
}

/// Abre solo el analizador, ya mirando esa carpeta. Con otro nombre guarda su
/// sitio en la pantalla: con el mismo, pisaría los ajustes del programa.
pub fn ventana_suelta(ruta: PathBuf) -> eframe::Result<()> {
    let ajustes = poner_idioma();
    set_palette(if ajustes.contains("nocturna:true") {
        Theme::Nocturna
    } else if ajustes.contains("theme:Sober") {
        Theme::Sober
    } else if ajustes.contains("theme:HotPink") {
        Theme::HotPink
    } else {
        Theme::Classic
    });
    let mut v = egui::ViewportBuilder::default().with_inner_size([1040.0, 700.0]).with_min_inner_size([760.0, 460.0]).with_title(format!("Todo Downloader — {}", ruta.display()));
    if let Some(i) = icono::Icono::guardado().ventana() {
        v = v.with_icon(i);
    }
    eframe::run_native(
        "todo-downloader-disco",
        eframe::NativeOptions { viewport: v, ..Default::default() },
        Box::new(move |cc| {
            load_cjk_font(&cc.egui_ctx);
            apply_theme(&cc.egui_ctx);
            let mut estado = Estado::default();
            estado.escanear(&cc.egui_ctx, ruta, false);
            Ok(Box::new(Suelta { estado, aviso: None }))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use disco::Entrada;

    fn estado() -> Estado {
        let e = |padre, nombre: &str, bytes, marcas| Entrada { padre, nombre: nombre.into(), bytes, logico: bytes, marcas, fecha: 1_600_000_000 };
        let raiz = if cfg!(target_os = "macos") { "/Users/ana/td-inventada".into() } else { std::env::temp_dir().join("td-inventada") };
        let v = vec![e(0, "", 0, CARPETA), e(0, "fotos", 0, CARPETA), e(1, "a.jpg", 5000, 0), e(1, "viaje", 0, CARPETA), e(3, "b.mp4", 90_000, OCULTO), e(0, "c.iso", 200_000, 0)];
        Estado { arbol: Some(Arbol::montar(raiz, v)), reglas: Some(Reglas::nuevas()), abiertas: [0].into(), ..Default::default() }
    }

    #[test]
    fn marcar_una_carpeta_incluye_lo_de_dentro_una_sola_vez() {
        let mut s = estado();
        s.marcar(4);
        s.marcar(2);
        s.marcar(1);
        assert_eq!(s.marcados, BTreeSet::from([1]), "lo de dentro ya va con ella");
        s.marcar(4);
        assert_eq!(s.marcados, BTreeSet::from([1]));
        s.marcar(5);
        s.marcar(1);
        assert_eq!(s.marcados, BTreeSet::from([5]));
        s.marcar(0);
        assert_eq!(s.marcados, BTreeSet::from([5]), "lo que se está mirando, entero, no");
    }

    #[test]
    fn se_pinta_en_todos_los_apartados_y_tamanos() {
        let ctx = egui::Context::default();
        let mut s = estado();
        s.marcar(5);
        for apartado in [Apartado::Mapa, Apartado::Grandes, Apartado::Tipos] {
            s.apartado = apartado;
            for (w, h) in [(1600.0, 900.0), (760.0, 460.0), (300.0, 120.0)] {
                let entrada = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))), ..Default::default() };
                for _ in 0..2 {
                    let _ = ctx.run(entrada.clone(), |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            s.ui(ui);
                        });
                    });
                }
            }
        }
        assert_eq!(s.grandes.as_ref().unwrap(), &[5, 4, 2]);
    }

    /// Lo que no se deja quitar dice qué hacer, y en Windows lleva hasta ahí.
    #[test]
    fn lo_que_no_se_quita_aqui_dice_donde() {
        assert!(donde_se_quita(Veto::Borrado).is_none() && donde_se_quita(Veto::Contenedor).is_none());
        assert_eq!(donde_se_quita(Veto::Programas).is_some(), cfg!(any(windows, target_os = "macos")));
        #[cfg(windows)]
        for v in [Veto::Restauracion, Veto::Paginacion] {
            let (_, que) = donde_se_quita(v).unwrap();
            assert!(std::path::Path::new(&que).is_file(), "{que}");
        }
    }

    #[test]
    fn lo_borrado_que_sigue_abierto_se_cuenta_aparte() {
        assert_eq!(retenido(estado().arbol.as_ref().unwrap()), 0);
        let e = |padre, nombre: &str, bytes, marcas| Entrada { padre, nombre: nombre.into(), bytes, logico: bytes, marcas, fecha: 0 };
        let v = vec![e(0, "", 0, CARPETA), e(0, "$Extend", 0, CARPETA), e(1, "$Deleted", 0, CARPETA), e(2, "00F4", 192 << 30, 0), e(1, "$UsnJrnl", 5000, 0), e(0, "$Deleted", 7, 0)];
        let mut s = Estado { arbol: Some(Arbol::montar("C:\\".into(), v)), reglas: Some(Reglas::nuevas()), profundo: true, reiniciar: true, ..Default::default() };
        assert_eq!(retenido(s.arbol.as_ref().unwrap()), 192 << 30);
        // Preguntar no reinicia nada, y se queda hasta que se conteste.
        let _ = egui::Context::default().run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                s.ui(ui);
            });
        });
        assert!(s.reiniciar);
    }

    #[test]
    fn los_numeros_se_leen() {
        assert_eq!((miles(0), miles(999), miles(1_234_567)), ("0".into(), "999".into(), "1.234.567".into()));
        assert_eq!(recorta("ñandúes", 4), "ñan…");
        assert_eq!((cuantos_archivos(1), cuantos_archivos(2_000)), ("1 archivo".into(), "2.000 archivos".into()));
    }
}
