//! Todo Downloader — By Eric V. Gramunt
//! Gestor de descargas tipo JDownloader2 en Rust + egui. Ligero, moderno, sin bloatware.
//! yt-dlp integrado: se instala automáticamente desde Ajustes (release oficial de GitHub).
//!
//! Funciones:
//! - Cola con descargas concurrentes (tokio + reqwest), progreso y velocidad en vivo
//! - Pausa / reanudación real (HTTP Range sobre archivos .part)
//! - LinkGrabber: captura automática de enlaces TikTok desde el portapapeles
//! - Importación de TXT / JSON exportados por "TikTok Video Downloader HQ.js"
//! - Arrastrar y soltar archivos TXT/JSON sobre la ventana
//! - Fallback automático a yt-dlp cuando un enlace CDN ha caducado (403/404)
//! - Subcarpeta por autor, nombres sanitizados, reintentos con backoff
//! - UI moderna: sidebar, tarjetas de estadísticas, tema oscuro con acento TikTok

#![cfg_attr(windows, windows_subsystem = "windows")]

mod anadir;
mod artistas;
mod avisos;
mod booru;
mod buscar_x;
mod calidad;
mod cola;
mod control;
mod control_ui;
mod cookies;
mod disco;
mod disco_ui;
mod ehentai;
mod ehentai_red;
mod gallery;
mod hf;
mod hosters;
mod i18n;
mod icono;
mod limite;
mod llavero;
mod kemono;
mod mega;
mod motor_js;
mod motores;
mod novedades;
mod nube;
mod paises;
#[cfg(test)]
mod pruebas_descarga;
#[cfg(test)]
mod pruebas_reanudar;
#[cfg(test)]
mod pruebas_mega;
mod receiver;
mod red;
mod emule;
mod emule_ui;
mod router;
mod scripts;
mod threads;
mod torrents;
mod torrents_ui;
mod v2ph;
mod ventana;
mod ytdlp_plugins;
use calidad::Calidad;
use i18n::{t, Lang};

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Color32, Margin, RichText, Rounding, Stroke};
use egui_extras::{Column, TableBuilder};
use regex::Regex;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::sync::Semaphore;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                  (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";
const URL_RE: &str = r#"https?://[^\s"'<>]+"#;
const MAX_RETRIES: u32 = 3;

// ---------- Enlaces de apoyo al proyecto ----------
//
// EDITA SOLO ESTAS TRES LÍNEAS con tus usuarios reales. Un enlace que siga
// conteniendo «TU_USUARIO» no se muestra: es preferible ocultar el botón a
// enseñar uno roto.
//
// Ko-fi        -> https://ko-fi.com/manage  (tu nombre de página)
// PayPal.Me    -> https://paypal.me/  (crea el enlace; PayPal no permite
//                 cambiarlo después, así que elige bien el nombre)
// GitHub       -> el propio usuario, si tienes Sponsors activado
const KOFI_URL: &str = "https://ko-fi.com/ericdev";
const PAYPAL_URL: &str = "https://paypal.me/EricValls";
const SPONSORS_URL: &str = "https://github.com/sponsors/AcidClawX41";

/// Un enlace sin configurar no debe pintarse
fn link_ready(url: &str) -> bool {
    !url.contains("TU_USUARIO")
}


// ============================= Temas =============================
//
// Los colores no son constantes: se leen de una paleta intercambiable en
// caliente, para poder ofrecer varias «skins». Se accede por funciones cortas
// (bg(), card(), accent()…) que resuelven contra la paleta activa.

/// Skin seleccionable por el usuario
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Theme {
    /// Oscuro con acento rosa TikTok (el de siempre)
    #[default]
    Classic,
    /// Gris pizarra, sin rosa: discreto para entornos de trabajo
    Sober,
    /// Rosa intenso, con halos difuminados de fondo y gloss rosa al pasar
    HotPink,
    /// Casi negro, violeta y azul hielo: los colores del icono de noche
    Nocturna,
}

impl Theme {
    const ALL: [Theme; 4] = [Theme::Classic, Theme::Nocturna, Theme::Sober, Theme::HotPink];

    /// Etiqueta traducida. Antes estaba escrita a fuego en español y no
    /// respetaba el idioma elegido.
    fn label(self, lang: Lang) -> &'static str {
        match self {
            Theme::Classic => t(lang, "theme.classic"),
            Theme::Sober => t(lang, "theme.sober"),
            Theme::Nocturna => t(lang, "theme.night"),
            Theme::HotPink => "Hot Pink", // nombre propio: igual en ambos idiomas
        }
    }

    /// ¿Pinta halos difuminados de fondo?
    fn has_glow(self) -> bool {
        matches!(self, Theme::HotPink)
    }

    fn palette(self) -> Palette {
        let rgb = Color32::from_rgb;
        match self {
            Theme::Classic => Palette {
                bg: rgb(15, 17, 21),
                panel: rgb(21, 24, 31),
                card: rgb(30, 34, 45),
                card_hover: rgb(38, 43, 57),
                accent: rgb(254, 44, 85),
                cyan: rgb(37, 244, 238),
                text: rgb(232, 234, 240),
                muted: rgb(138, 144, 160),
                green: rgb(61, 220, 132),
                amber: rgb(255, 180, 84),
                red: rgb(255, 84, 112),
            },
            // Azul pizarra, acento sobrio: nada llama la atención
            Theme::Sober => Palette {
                bg: rgb(18, 20, 24),
                panel: rgb(25, 28, 33),
                card: rgb(34, 38, 44),
                card_hover: rgb(45, 50, 58),
                accent: rgb(96, 132, 178),
                cyan: rgb(126, 176, 200),
                text: rgb(226, 229, 234),
                muted: rgb(139, 146, 158),
                green: rgb(104, 176, 130),
                amber: rgb(206, 168, 106),
                red: rgb(203, 106, 116),
            },
            // Rosa por todas partes, sobre un fondo cálido oscuro
            Theme::HotPink => Palette {
                bg: rgb(22, 10, 20),
                panel: rgb(32, 14, 29),
                card: rgb(46, 20, 41),
                card_hover: rgb(68, 28, 60),
                accent: rgb(255, 45, 130),
                cyan: rgb(255, 140, 200),
                text: rgb(255, 236, 247),
                muted: rgb(196, 148, 180),
                green: rgb(94, 226, 158),
                amber: rgb(255, 190, 120),
                red: rgb(255, 96, 130),
            },
            Theme::Nocturna => Palette {
                bg: rgb(7, 6, 12),
                panel: rgb(12, 10, 20),
                card: rgb(21, 17, 34),
                card_hover: rgb(36, 28, 58),
                accent: rgb(138, 76, 222),
                cyan: rgb(126, 206, 246),
                text: rgb(222, 220, 236),
                muted: rgb(140, 134, 164),
                green: rgb(88, 206, 142),
                amber: rgb(255, 190, 70),
                red: rgb(240, 92, 122),
            },
        }
    }
}

#[derive(Clone, Copy)]
struct Palette {
    bg: Color32,
    panel: Color32,
    card: Color32,
    card_hover: Color32,
    accent: Color32,
    cyan: Color32,
    text: Color32,
    muted: Color32,
    green: Color32,
    amber: Color32,
    red: Color32,
}

/// Paleta activa. RwLock porque solo se escribe al cambiar de tema; las
/// lecturas por frame son miles pero baratísimas y sin contención.
fn palette() -> &'static std::sync::RwLock<Palette> {
    static P: std::sync::OnceLock<std::sync::RwLock<Palette>> = std::sync::OnceLock::new();
    P.get_or_init(|| std::sync::RwLock::new(Theme::Classic.palette()))
}

fn set_palette(theme: Theme) {
    if let Ok(mut p) = palette().write() {
        *p = theme.palette();
    }
}

macro_rules! pal {
    ($($fn_name:ident => $field:ident),* $(,)?) => {
        $(
            #[allow(non_snake_case)]
            fn $fn_name() -> Color32 {
                palette().read().map(|p| p.$field).unwrap_or(Color32::GRAY)
            }
        )*
    };
}

pal! {
    BG => bg, PANEL => panel, CARD => card, CARD_HOVER => card_hover,
    ACCENT => accent, CYAN => cyan, TEXT => text, GRIS => muted,
    GREEN => green, AMBER => amber, RED => red,
}

thread_local! {
    /// Mientras se pinta lo de dentro de un cristal (`App::cristal`).
    static EN_CRISTAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Lo secundario. Más claro sobre un cristal: encima de una foto, el gris de
/// siempre se pierde.
#[allow(non_snake_case)]
fn MUTED() -> Color32 {
    if EN_CRISTAL.get() { Color32::from_rgb(196, 203, 214) } else { GRIS() }
}

fn main() -> eframe::Result<()> {
    if disco::profundo::ayudante() {
        return Ok(());
    }
    if let Some(ruta) = disco::clic_derecho::pedida() {
        return disco_ui::ventana_suelta(ruta);
    }
    // Enlace recibido por línea de comandos: al pulsar un magnet en el
    // navegador, Windows lanza el programa con la URL como argumento.
    // También acepta una ruta a un .torrent (arrastrar sobre el ejecutable).
    let cli_link = std::env::args().nth(1).filter(|a| {
        let l = a.to_ascii_lowercase();
        l.starts_with("magnet:") || l.ends_with(".torrent")
    });

    // Si ya hay una instancia abierta, se le pasa el enlace por el receptor
    // local y salimos: así el clic en un magnet no abre una segunda ventana.
    if let Some(link) = &cli_link {
        if forward_to_running_instance(link) {
            return Ok(());
        }
    }

    // Icono de la ventana (barra de título, Alt+Tab, barra de tareas).
    // Es independiente del icono del .exe, que incrusta build.rs en Windows.
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1160.0, 700.0])
        // Mínimo calculado para que la tabla nunca recorte la columna de acciones
        .with_min_inner_size([1000.0, 520.0])
        .with_title("Todo Downloader");
    if let Some(icon) = icono::Icono::guardado().ventana() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        #[cfg(windows)]
        event_loop_builder: Some(Box::new(ventana::cerrar_minimizada)),
        ..Default::default()
    };
    eframe::run_native(
        ID_AJUSTES,
        options,
        Box::new(move |cc| Ok(Box::new(ventana::Ventana::nueva(App::new(cc, cli_link), &cc.egui_ctx)))),
    )
}

/// Registra (o quita) Todo Downloader como manejador de los enlaces `magnet:`.
///
/// Se escribe en HKEY_CURRENT_USER, así que **no hace falta ser administrador**
/// y solo afecta a este usuario. Windows abre el programa registrado aquí
/// cuando pulsas un magnet en el navegador, pasándole la URL como argumento.
///
/// Se usa `reg.exe` en vez de una dependencia del registro para no añadir otro
/// crate por cuatro claves.
#[cfg(windows)]
fn set_magnet_handler(enable: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    const KEY: &str = r"HKCU\Software\Classes\magnet";

    let run = |args: Vec<String>| -> Result<(), String> {
        let out = std::process::Command::new("reg")
            .args(&args)
            .creation_flags(NO_WINDOW)
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    };

    if !enable {
        // Quitar el registro: Windows vuelve al manejador anterior (qBittorrent…)
        return run(vec!["delete".into(), KEY.into(), "/f".into()]);
    }

    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .into_owned();

    // Estructura estándar de un protocolo: la clave, el marcador URL Protocol,
    // y el comando con "%1" (la URL que pasa Windows).
    run(vec!["add".into(), KEY.into(), "/ve".into(), "/d".into(), "URL:magnet".into(), "/f".into()])?;
    run(vec!["add".into(), KEY.into(), "/v".into(), "URL Protocol".into(), "/d".into(), String::new(), "/f".into()])?;
    run(vec![
        "add".into(),
        format!(r"{KEY}\shell\open\command"),
        "/ve".into(),
        "/d".into(),
        format!("\"{exe}\" \"%1\""),
        "/f".into(),
    ])?;

    // --- Registro como aplicación con capacidades ---
    //
    // Windows 10/11 protege el programa por defecto con `UserChoice`, una clave
    // firmada con un hash que NINGUNA aplicación puede escribir (es a propósito,
    // para impedir secuestros de asociaciones). Por eso lo anterior no basta si
    // ya hay otro cliente puesto por defecto.
    //
    // La vía legítima es publicar las «capacidades» de la app para que aparezca
    // en Configuración → Aplicaciones predeterminadas y sea el USUARIO quien la
    // elija. Eso es lo que se registra aquí.
    const CAP: &str = r"HKCU\Software\TodoDownloader\Capabilities";
    run(vec!["add".into(), CAP.into(), "/v".into(), "ApplicationName".into(), "/d".into(), "Todo Downloader".into(), "/f".into()])?;
    run(vec![
        "add".into(), CAP.into(), "/v".into(), "ApplicationDescription".into(),
        "/d".into(), "Lightweight download manager with BitTorrent".into(), "/f".into(),
    ])?;
    run(vec![
        "add".into(), format!(r"{CAP}\URLAssociations"), "/v".into(), "magnet".into(),
        "/d".into(), "TodoDownloader.Magnet".into(), "/f".into(),
    ])?;
    // ProgID al que apunta la asociación
    const PROGID: &str = r"HKCU\Software\Classes\TodoDownloader.Magnet";
    run(vec!["add".into(), PROGID.into(), "/ve".into(), "/d".into(), "Magnet Link".into(), "/f".into()])?;
    run(vec![
        "add".into(), format!(r"{PROGID}\shell\open\command"), "/ve".into(),
        "/d".into(), format!("\"{exe}\" \"%1\""), "/f".into(),
    ])?;
    // Alta en el listado de aplicaciones registradas del sistema
    run(vec![
        "add".into(), r"HKCU\Software\RegisteredApplications".into(),
        "/v".into(), "Todo Downloader".into(),
        "/d".into(), r"Software\TodoDownloader\Capabilities".into(), "/f".into(),
    ])?;
    Ok(())
}

/// ¿Somos ya el manejador de magnet? (compara la ruta registrada con la nuestra)
#[cfg(windows)]
fn is_magnet_handler() -> bool {
    use std::os::windows::process::CommandExt;
    let Ok(exe) = std::env::current_exe() else { return false };
    let exe = exe.to_string_lossy().to_ascii_lowercase();
    let out = std::process::Command::new("reg")
        .args(["query", r"HKCU\Software\Classes\magnet\shell\open\command", "/ve"])
        .creation_flags(0x0800_0000)
        .output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .to_ascii_lowercase()
            .contains(&exe),
        _ => false,
    }
}

#[cfg(not(windows))]
fn set_magnet_handler(_enable: bool) -> Result<(), String> {
    Err("solo disponible en Windows".into())
}

#[cfg(not(windows))]
fn is_magnet_handler() -> bool {
    false
}

/// Intenta entregar el enlace a una instancia ya en marcha usando el receptor
/// local (el mismo de Click'n'Load). Devuelve true si lo aceptó.
///
/// Se prueban los puertos habituales porque el receptor es configurable; con
/// que uno responda, la instancia viva se queda el enlace.
fn forward_to_running_instance(link: &str) -> bool {
    use std::io::{Read, Write};
    use std::net::TcpStream;

    // El puerto por defecto primero; los siguientes cubren cambios manuales.
    for port in [9777u16, 9778, 9779] {
        let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) else { continue };
        let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
        let body = if link.to_ascii_lowercase().starts_with("magnet:") {
            serde_json::json!({ "items": [ { "url": link } ] })
        } else {
            // La otra copia tiene otra carpeta de trabajo: va la ruta entera.
            let ruta = std::path::absolute(link).unwrap_or_else(|_| link.into());
            serde_json::json!({ "torrent": ruta.to_string_lossy() })
        }
        .to_string();
        let req = format!(
            "POST /add HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        if s.write_all(req.as_bytes()).is_err() {
            continue;
        }
        let mut resp = String::new();
        let _ = s.read_to_string(&mut resp);
        // Aceptar cero es no haberlo querido: entonces se abre aquí.
        if resp.starts_with("HTTP/1.1 200") && !resp.ends_with("\r\n0 accepted") {
            return true;
        }
    }
    false
}

/// Elementos por página al explorar una galería.
///
/// Deliberadamente bajo. Instagram espacia sus peticiones 6-12 segundos, así
/// que pedir 200 de golpe deja la exploración parada varios minutos sin
/// mostrar nada. Mejor traer poco y enseñarlo enseguida.
const GALLERY_PER_PAGE: u32 = 30;

/// Cuántos elementos pedir por tanda, según lo caro que le salga al extractor.
///
/// FACEBOOK ES UN CASO APARTE, y no por capricho suyo: su extractor no puede
/// enumerar en bloque. `extract_set` recorre las fotos de una en una, pidiendo
/// la PÁGINA HTML COMPLETA de cada una para sacar su URL y el id de la
/// siguiente.
///
/// Y NO TIENE ACCESO ALEATORIO, que es lo que decide el número. Cada tanda es
/// una invocación nueva de gallery-dl con `--range`, y para llegar a la foto 9
/// hay que recorrer otra vez de la 1 a la 8. Paginar de ocho en ocho cuesta
/// 8 + 16 + 24 + 32… : para cuarenta fotos son ciento veinte peticiones en vez
/// de cuarenta. Cuanto más pequeña la tanda, PEOR el total.
///
/// Así que la tanda es GRANDE: una de 24 cuesta 24 peticiones, mientras que
/// tres de 8 cuestan 8+16+24 = 48 para el mismo resultado. Cuanto más pequeña
/// la tanda, peor el total. La cadena sigue activa pero con presupuesto corto
/// —ver `paginas_encadenadas`— porque ese recorrido se paga igual lo pida la
/// aplicación o lo pida el usuario a mano.
///
/// X, en cambio, va instantáneo: su extractor usa la API de GraphQL y devuelve
/// una tanda entera con todos sus medios en UNA respuesta. La diferencia no
/// está en la aplicación, está en lo que cada sitio deja hacer.
/// Cuántas páginas puede traer la carga encadenada en segundo plano.
///
/// V2PH: NINGUNA. Allí cada «página» es un álbum entero y encadenar dispara
/// su límite de peticiones.
///
/// FACEBOOK: unas pocas. Aquí el razonamiento cambió sobre la marcha y merece
/// quedar escrito, porque el primer intento fue peor que el problema.
///
/// Su extractor no sabe saltar: para dar la tanda 2 recorre otra vez la 1. Al
/// verlo, la reacción fue quitarle la cadena para no multiplicar el trabajo.
/// Error: ese recorrido se paga IGUAL cuando el usuario pulsa «Cargar más»,
/// así que lo único que se consiguió fue obligarle a pulsar. El coste no
/// dependía de quién lo pidiera.
///
/// Si cuesta lo mismo, que lo haga la aplicación. Pero con presupuesto corto:
/// tres tandas —24, 48 y 72— dan setenta y dos elementos sin intervención y
/// paran ahí, en vez de las cuarenta páginas del resto de sitios, que aquí
/// serían miles de peticiones. «Cargar más» rearma la cadena para quien
/// quiera seguir sabiendo lo que cuesta.
fn paginas_encadenadas(url: &str) -> u32 {
    if v2ph::is_v2ph(url) {
        return 0;
    }
    // Kemono: una «página» son CINCUENTA publicaciones, que en un creador de
    // ilustraciones son del orden de mil archivos. Encadenar páginas solas
    // llenaría la rejilla con decenas de miles de fichas; aquí se trae una y
    // «Cargar más» pide la siguiente.
    if kemono::es_kemono(url) {
        return 0;
    }
    // Threads y E-Hentai tampoco: recorren sus propias páginas.
    if is_threads(url) || ehentai::es_ehentai(url) {
        return 0;
    }
    match host_of(&url.to_ascii_lowercase()) {
        Some(h) if host_matches(&h, "facebook.com") => 3,
        _ => GALLERY_AUTO_PAGES,
    }
}

fn per_page_de(url: &str) -> u32 {
    match host_of(&url.to_ascii_lowercase()) {
        Some(h) if host_matches(&h, "facebook.com") => 24,
        _ => GALLERY_PER_PAGE,
    }
}

/// Páginas que se traen SOLAS detrás de la primera.
///
/// POR QUÉ NO SE SUBE `GALLERY_PER_PAGE` EN SU LUGAR: a Instagram se le frena
/// a propósito entre 6 y 12 segundos por petición (ver `galdl_pacing`), y
/// gallery-dl saca una docena de publicaciones por petición. Pedir 150 de una
/// vez son ocho peticiones seguidas, o sea más de un minuto mirando una
/// pantalla vacía, porque no se pinta nada hasta que vuelve la página entera.
///
/// Encadenando páginas se ve la primera tanda enseguida y la rejilla sigue
/// creciendo sola mientras el usuario mira. El tiempo total es el mismo; lo
/// que cambia es que deja de ser tiempo muerto.
///
/// EL TOPE NO ES UN LÍMITE DE DISEÑO, ES UNA RED DE SEGURIDAD. La cadena se
/// para sola en cuanto una página vuelve vacía —fin del perfil— o falla, así
/// que en la práctica recorre el perfil entero. Este número solo impide que un
/// extractor que nunca deje de devolver resultados se quede pidiendo páginas
/// para siempre. 40 × 30 = 1200 elementos, más de lo que tiene casi cualquier
/// perfil; si se alcanza, «Cargar más» rearma la cadena.
const GALLERY_AUTO_PAGES: u32 = 40;

// ============================= Modelo =============================

#[derive(Clone, PartialEq)]
enum Status {
    Queued,
    Waiting,
    Downloading,
    Resolving, // yt-dlp
    /// Comprobando el MAC de MEGA antes de renombrar el .part.
    /// Es su propio estado a propósito: en un archivo grande la pasada de
    /// integridad tarda, y sin fase visible parecería que se ha colgado.
    Verifying,
    Paused,
    /// MEGA no da más datos a esta conexión hasta ese momento (segundos
    /// Unix). Espera sola y sigue donde iba; no ocupa hueco de descarga.
    Cupo(u64),
    Done,
    Error(String),
}

impl Status {
    /// `engine` permite mostrar el motor real que está trabajando: antes la
    /// etiqueta decía siempre «yt-dlp», incluso cuando corría gallery-dl.
    fn label(&self, lang: Lang, engine: Engine) -> String {
        match self {
            Status::Queued => t(lang, "status.queued").into(),
            Status::Waiting => t(lang, "status.waiting").into(),
            Status::Downloading => t(lang, "status.downloading").into(),
            Status::Resolving => match engine {
                Engine::GalleryDl => "gallery-dl".into(),
                Engine::YtDlp => "yt-dlp".into(),
                // El motor nativo no «resuelve» nada con yt-dlp; está
                // esperando a que el servidor conteste.
                Engine::Http => t(lang, "status.connecting").into(),
                Engine::FileHost => t(lang, "status.resolving_host").into(),
                Engine::Cyberdrop => "cyberdrop-dl".into(),
                Engine::Mega => t(lang, "status.resolving_mega").into(),
            },
            Status::Verifying => t(lang, "status.verifying").into(),
            Status::Paused => t(lang, "status.paused").into(),
            Status::Cupo(h) => i18n::cupo(lang, h.saturating_sub(mega::ahora())),
            Status::Done => t(lang, "status.done").into(),
            // Etiqueta corta: el mensaje íntegro se ve al pasar el ratón, así
            // la pill nunca se sale de su columna.
            Status::Error(_) => t(lang, "status.error").into(),
        }
    }

    /// Mensaje resumido para el tooltip cuando no hay detalle completo
    fn brief(&self) -> String {
        match self {
            Status::Error(e) => e.clone(),
            Status::Cupo(_) => msg_lang(
                "MEGA limita los datos por conexión cada pocas horas. Seguirá sola donde iba.",
                "MEGA limits the data per connection every few hours. It will carry on by itself where it was.",
            )
            .into(),
            _ => String::new(),
        }
    }
    fn color(&self) -> Color32 {
        match self {
            Status::Done => GREEN(),
            Status::Downloading | Status::Resolving | Status::Verifying => CYAN(),
            Status::Paused => AMBER(),
            Status::Cupo(_) => AMBER(),
            Status::Error(_) => RED(),
            _ => MUTED(),
        }
    }
    fn is_active(&self) -> bool {
        matches!(
            self,
            Status::Waiting | Status::Downloading | Status::Resolving | Status::Verifying | Status::Cupo(_)
        )
    }
}

struct Row {
    id: u64,
    filename: String,
    url: String,
    page_url: String,
    author: String,
    engine: Engine,
    size: u64,
    downloaded: u64,
    speed: f64,
    status: Status,
    gal_files: u64,
    /// Nombre del archivo que gallery-dl está escribiendo ahora mismo
    gal_current: String,
    error_full: String,
    cancel: Arc<AtomicBool>,
    /// URL de la portada del post; vacía si el origen no la proporcionó
    thumb_url: String,
    /// Cookie de descarga (GoFile la exige); vacía si no aplica
    dl_cookie: String,
    /// Posición del archivo dentro de su publicación, cuando viene de la
    /// rejilla de un listado. 0 = desconocida. Ver `rango_respaldo`.
    num_en_post: u32,
    /// Pista de audio aparte (vídeo de Threads a máxima calidad): se baja
    /// después del vídeo y ffmpeg la junta. Ver `anadir_audio`.
    audio_url: String,
    /// Carpeta en la que se empezó a bajar; `None` = aún no se ha iniciado y
    /// manda la de Ajustes. Sin esto, cambiar la carpeta con una descarga a
    /// medias la empezaba de cero en la nueva y abandonaba el `.part`.
    dir: Option<PathBuf>,
    /// Hasta qué resolución, o solo el sonido. Solo cuenta con yt-dlp.
    calidad: Calidad,
    /// Título del vídeo, para enseñarlo mientras se baja con otro nombre.
    /// Vacío = se enseña `filename`. Ver `entregar_video`.
    titulo: String,
    /// Quién baja antes: el más bajo. Compartido con la descarga, que puede
    /// estar esperando turno cuando se cambia.
    orden: Arc<AtomicI64>,
    /// Ese enlace ya se bajó, hace estos días. No empieza sola hasta que el
    /// usuario diga que la quiere otra vez.
    repetida: Option<u32>,
}

impl Row {
    /// Las galerías no: volver a un perfil a por lo nuevo es lo normal, y lo
    /// que ya se tiene lo sabe gallery-dl.
    fn se_recuerda(&self) -> bool {
        self.engine != Engine::GalleryDl
    }

    fn clave_historial(&self) -> String {
        let calidad = if self.engine == Engine::YtDlp { self.calidad.clave() } else { String::new() };
        control::clave(&self.url, &calidad)
    }

    /// Lo que se lee en la tabla.
    fn rotulo(&self) -> &str {
        if self.titulo.is_empty() { &self.filename } else { &self.titulo }
    }

    /// Lo que se guarda en disco, o `None` si no hay nada que recordar: lo
    /// terminado. `era_activa` = se está cerrando la app con ella en marcha.
    fn a_fila(&self, era_activa: bool) -> Option<cola::Fila> {
        let (estado, error) = match &self.status {
            Status::Done => return None,
            Status::Error(e) => (cola::Estado::Fallida, e.clone()),
            Status::Queued => (cola::Estado::EnCola, String::new()),
            Status::Paused if !era_activa => (cola::Estado::Pausada, String::new()),
            _ => (cola::Estado::EnMarcha, String::new()),
        };
        Some(cola::Fila {
            id: self.id,
            nombre: self.filename.clone(),
            url: self.url.clone(),
            pagina: self.page_url.clone(),
            autor: self.author.clone(),
            motor: self.engine.clave().into(),
            bytes: self.size,
            bajado: self.downloaded,
            estado,
            error,
            error_completo: self.error_full.clone(),
            portada: self.thumb_url.clone(),
            cookie: self.dl_cookie.clone(),
            num_en_post: self.num_en_post,
            audio: self.audio_url.clone(),
            carpeta: self.dir.as_ref().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
            calidad: self.calidad.clave(),
            titulo: self.titulo.clone(),
            orden: self.orden.load(Ordering::Relaxed),
        })
    }

    /// La fila guardada, de vuelta. Lo que estaba en marcha vuelve en PAUSA:
    /// abrir la aplicación no es pedirle que descargue.
    fn de_fila(f: cola::Fila) -> Option<Self> {
        let engine = Engine::de_clave(&f.motor)?;
        let dir = (!f.carpeta.is_empty()).then(|| PathBuf::from(&f.carpeta));
        // Se cerró justo entre acabar de bajar y apuntarlo: ya está hecha.
        // Solo con un archivo suelto de tamaño conocido; los demás motores
        // comprueban ellos mismos lo que ya tienen.
        let completa = f.estado == cola::Estado::EnMarcha
            && matches!(engine, Engine::Http | Engine::FileHost)
            && f.bytes > 0
            && f.audio.is_empty()
            && dir.as_ref().is_some_and(|d| {
                let ruta = d.join(&f.nombre);
                std::fs::metadata(&ruta).is_ok_and(|m| m.is_file() && m.len() == f.bytes)
                    && !PathBuf::from(format!("{}.part", ruta.display())).exists()
            });
        Some(Row {
            id: f.id,
            filename: f.nombre,
            url: f.url,
            page_url: f.pagina,
            author: f.autor,
            engine,
            size: f.bytes,
            downloaded: if completa { f.bytes } else { f.bajado },
            speed: 0.0,
            status: match f.estado {
                _ if completa => Status::Done,
                cola::Estado::EnCola => Status::Queued,
                cola::Estado::EnMarcha | cola::Estado::Pausada => Status::Paused,
                cola::Estado::Fallida => Status::Error(f.error),
            },
            gal_files: 0,
            gal_current: String::new(),
            error_full: f.error_completo,
            cancel: Arc::new(AtomicBool::new(false)),
            thumb_url: f.portada,
            dl_cookie: f.cookie,
            num_en_post: f.num_en_post,
            audio_url: f.audio,
            dir,
            calidad: Calidad::de_clave(&f.calidad),
            titulo: f.titulo,
            orden: Arc::new(AtomicI64::new(f.orden)),
            repetida: None,
        })
    }
}

/// Otro nombre para la fila `i`, si ahora mismo hay otra bajando a ese mismo
/// archivo: las dos escribirían en el mismo `.part`. Pasa con las capturas, que
/// ponen el autor y el número de la publicación, y con un vídeo en dos calidades.
fn nombre_que_choca(filas: &[Row], i: usize, dir_de: impl Fn(&Row) -> PathBuf) -> Option<String> {
    let f = &filas[i];
    if matches!(f.engine, Engine::GalleryDl | Engine::Cyberdrop) {
        return None;
    }
    let dir = dir_de(f);
    let otra = |r: &Row, n: &str| r.id != f.id && r.filename.eq_ignore_ascii_case(n) && dir_de(r) == dir;
    filas.iter().any(|r| r.status.is_active() && otra(r, &f.filename)).then(|| {
        numerar(&f.filename, |n| n == f.filename || filas.iter().any(|r| otra(r, n)) || dir.join(n).exists())
    })
}

/// ¿El fallo es de la CARPETA (disco lleno, unidad que no está, sin permiso) y
/// no de la descarga? Entonces reintentar tiene que ir a la carpeta que haya
/// ahora en Ajustes, que es lo que se cambia para arreglarlo.
/// Dice cuál: el sistema lo cuenta en inglés y con un número.
fn fallo_de_carpeta(error: &str) -> Option<&'static str> {
    // Códigos del sistema tal y como los escribe Rust: «(os error 28)». No
    // cambian con el idioma, y los de red son otros.
    #[cfg(windows)]
    const CODIGOS: [&[u32]; 4] = [&[39, 112], &[5], &[19], &[2, 3, 21]];
    #[cfg(not(windows))]
    const CODIGOS: [&[u32]; 4] = [&[28, 122], &[13], &[30], &[2, 20]];
    let cual = CODIGOS.iter().position(|v| v.iter().any(|c| error.contains(&format!("(os error {c})"))))?;
    Some(match cual {
        0 => msg_lang("No queda sitio en el disco", "The disk is full"),
        1 => msg_lang("Sin permiso para escribir en la carpeta", "No permission to write to the folder"),
        2 => msg_lang("El disco es de solo lectura", "The disk is read-only"),
        _ => msg_lang("No se encuentra la carpeta", "The folder cannot be found"),
    })
}

/// Un archivo resuelto por un hoster, para expandir la fila origen en varias
struct HostItem {
    url: String,
    filename: String,
    /// Dentro de la de destino. Vacía, en la de destino misma.
    carpeta: PathBuf,
    cookie: String,
    /// Motor de la fila resultante: `Mega` en las carpetas de MEGA y `FileHost`
    /// en las demás. Cada una saca su enlace cuando le toca.
    engine: Engine,
}

// Algunas variantes solo se emiten en Windows (instalador de ffmpeg)
#[cfg_attr(not(windows), allow(dead_code))]
enum Ev {
    Status(u64, Status),
    Size(u64, u64),
    Progress(u64, u64, f64),
    Clipboard(Vec<String>),
    Received(Vec<receiver::Incoming>, receiver::Destino),
    ReceivedTorrent(String),
    /// (id, nº de archivos completados, nombre del que acaba de escribirse)
    GalFiles(u64, u64, String),
    ErrorDetail(u64, String),
    /// La descarga se guarda con otro nombre del que se encoló: la vista
    /// previa de Kemono (`…_preview.jpg`) en lugar del original, o al revés.
    Renamed(u64, String),
    /// yt-dlp dice cómo se titula el vídeo que está bajando.
    Titulo(u64, String),
    /// Lo que ofrece un vídeo, para la ventana de añadir. El número es el de
    /// la consulta: la respuesta a una anterior se tira.
    Calidades(u64, Result<calidad::Info, String>),
    Llavero(llavero::Aviso),
    /// Carpetas de la nube encontradas en este ordenador.
    Nubes(Vec<nube::Nube>),
    /// Dirección con la que se sale a internet, o por qué no se sale.
    ProxyProbado(Result<String, String>),
    /// Motor de JavaScript para YouTube. `None` = no hay ninguno.
    Js(Option<motor_js::Motor>),
    JsProgress(f32),
    JsError(String),
    /// Aviso pasajero generado fuera de la interfaz.
    Toast(String),
    CookieFallback,
    DisableCookies,
    YtDlp(Option<String>),
    YtDlpProgress(f32),
    YtDlpError(String),
    GalDl(Option<String>),
    /// Lo que contesta `gallery-dl --version` (p. ej. «1.32.17»).
    GalDlVersion(Option<String>),
    /// Última versión publicada de gallery-dl, sin la «v».
    GalDlUltima(Option<String>),
    GalDlProgress(f32),
    GalDlError(String),
    Ffmpeg(Option<String>),
    FfmpegProgress(f32),
    FfmpegError(String),
    ProfileEntries(Vec<ProfileEntry>),
    ProfileError(String),
    /// Miniatura descargada y decodificada, lista para subir a la GPU
    Thumb(u64, Option<egui::ColorImage>),
    /// Un hoster resolvió su URL en estos archivos directos: se expande la fila
    FileHostResolved(u64, Vec<HostItem>),
    Cyberdrop(Option<String>),
    CyberdropProgress(f32),
    CyberdropError(String),
    /// La sesión BitTorrent quedó lista (creada de forma perezosa al 1er torrent)
    /// y con ella los torrents que ha recuperado de la sesión anterior
    /// Lo que trae un torrent que aún no se ha añadido.
    TorrentContenido(Box<torrents::Contenido>),
    /// El adaptador de la VPN ha desaparecido (`false`) o ha vuelto.
    TorrentVpn(String, bool),
    /// Lo que va contestando la búsqueda de eMule, y con quién se pudo hablar.
    Emule(u64, Vec<emule::Hallazgo>),
    /// Lo que se ha encontrado en Kad.
    EmuleKad(u64, Vec<emule::Hallazgo>),
    /// La última versión publicada de esta aplicación, y cuándo se miró.
    Novedad(String, u64),
    EmuleFin(u64, Result<(usize, usize), String>),
    TorrentClientReady(Arc<torrents::Client>, Vec<Arc<librqbit::ManagedTorrent>>),
    /// Torrent añadido: id de la app, handle de librqbit, nombre provisional
    TorrentAdded(u64, Arc<librqbit::ManagedTorrent>, String),
    TorrentError(String),
    /// Resultados de explorar una galería (Instagram, Weibo): (elementos, página)
    GalleryResults(Vec<gallery::GalleryItem>, u32, u64),
    GalleryError(String, u64),
    /// El listado en flujo ha terminado de recorrer. No trae elementos: esos
    /// ya se fueron entregando por tandas según llegaban.
    GalleryDone(u64),
    /// Un aviso que NO es un error: la lista salió bien, pero hay algo que
    /// mirar antes de descargar (dos formatos del mismo peso, varias
    /// cuantizaciones…). Va aparte porque `gallery_error` solo se pinta
    /// cuando el listado viene vacío, y esto acompaña a un listado bueno.
    GalleryNotice(String, u64),
    /// Por dónde va la lectura de un perfil de Threads, tras cada página que
    /// llega a la rejilla; `None` = se ha leído entero.
    ThreadsSigue(Option<Box<ThreadsSigue>>, u64),
    /// Miniatura de un elemento de galería ya decodificada (índice, imagen)
    GalleryThumb(usize, egui::ColorImage, u64),
    /// Dimensiones REALES del archivo previsualizado, antes de reducirlo.
    ///
    /// La miniatura descarga y decodifica la imagen completa y luego la encoge
    /// a 320 px. Hasta ahora esas dimensiones se tiraban, y un item capturado
    /// del navegador —que no las trae— se quedaba con «—» para siempre aunque
    /// la aplicación acabara de tener el archivo entero en memoria.
    GalleryDims(usize, u32, u32, u64),
    /// Lo que dice la página de una foto de E-Hentai que está a la vista.
    /// `None` = no se ha podido leer.
    GalleryInfo(usize, Option<Box<ehentai_red::Info>>, u64),
    /// Miniatura de una entrada del análisis de perfil (TikTok, Bilibili…)
    ProfileThumb(usize, egui::ColorImage),
    /// La miniatura no se pudo obtener (CDN caducado, anti-hotlink, formato
    /// que no decodifica). Sin este aviso la celda se quedaba con los puntos
    /// suspensivos para siempre, dando a entender que seguía cargando.
    /// `true` = rejilla de perfil, `false` = rejilla de galería.
    ThumbFailed(usize, bool),
    /// Resultado de iniciar sesión en V2PH: (usuario, cookie) o el motivo
    V2phLogin(Result<(String, String), String>),
    /// User-Agent que el navegador declaró al visitar el receptor local
    DetectedUa(String),
    /// Resultados de una búsqueda en un booru, con su número de generación
    BooruResults(Vec<booru::Post>, u64),
    BooruError(String, u64),
    /// Registro de un reintento con `-v`, ya redactado.
    GaldlVerbose(String),
    /// Una miniatura que no se pudo traer, con el motivo.
    BooruThumbFallo(String),
    /// Artistas cosechados de una etiqueta de personaje.
    ArtistasListos(Vec<artistas::Artista>, u64),
    ArtistasError(String, u64),
    /// Página que se está cosechando, de cuántas.
    ArtistasProgreso(u32, u32, u64),
    /// Qué aportó cada fuente. No es un error: la búsqueda salió bien y esto
    /// dice CON QUÉ. Sin ello, una cosecha que se cae deja al usuario con una
    /// lista más corta y ninguna forma de saber que le falta media.
    ArtistasAviso(String, bool, u64),
    /// Cómo se llama ese personaje en chino. Sale del wiki de Danbooru y es
    /// lo que se busca de verdad en Weibo: `#飞鸟马时#`, no `toki_(blue_archive)`.
    ArtistasAlias(Vec<String>, u64),
    /// Miniatura de muestra de un artista, indexada por hash de su URL.
    ArtThumb(u64, egui::ColorImage),
    /// Imágenes encontradas por la exploración de carpetas del pase de fondos.
    FondosEncontrados(Vec<PathBuf>, u64),
    /// Miniatura de un post de booru ya decodificada
    BooruThumb(u64, egui::ColorImage),
    /// La lista pública de creadores de Kemono o de Coomer, ya parseada.
    /// Son cien mil entradas: va en `Arc` para que el hilo de la interfaz no
    /// la copie, y se guarda por sitio para no volver a pedirla en la sesión.
    KemonoCreadores(kemono::Sitio, Arc<Vec<kemono::Creador>>, u64),
    KemonoError(String, u64),
}

/// Motor de descarga por tarea
#[derive(Clone, Copy, PartialEq, Debug)]
enum Engine {
    Http,      // enlace directo a archivo (CDN)
    YtDlp,     // página de vídeo (TikTok, YouTube, Instagram, X…)
    GalleryDl, // post de imágenes (TikTok /photo/, Douyin /note/)
    FileHost,  // sitios de compartir archivos, resueltos en Rust: ver `hosters`
    Cyberdrop, // motor opcional para hosters difíciles (Bunkr, Cyberdrop…): necesita Python
    Mega,      // enlaces públicos de MEGA: descifrado nativo en Rust (src/mega)
}

impl Engine {
    /// Nombre con el que se guarda en la cola. NO se cambian: las bases ya
    /// escritas los llevan.
    fn clave(self) -> &'static str {
        match self {
            Engine::Http => "http",
            Engine::YtDlp => "yt-dlp",
            Engine::GalleryDl => "gallery-dl",
            Engine::FileHost => "filehost",
            Engine::Cyberdrop => "cyberdrop",
            Engine::Mega => "mega",
        }
    }

    fn de_clave(clave: &str) -> Option<Self> {
        use Engine::*;
        [Http, YtDlp, GalleryDl, FileHost, Cyberdrop, Mega].into_iter().find(|e| e.clave() == clave)
    }
}

/// Entrada detectada al analizar un perfil
#[derive(Clone)]
struct ProfileEntry {
    selected: bool,
    id: String,
    title: String,
    url: String,
    is_image: bool,
    /// Portada que devuelve yt-dlp; alimenta la miniatura de la cola
    thumb: String,
}

/// Sitios que el LinkGrabber captura por defecto
const KNOWN_SITES: &[&str] = &[
    "tiktok.com", "douyin.com", "youtube.com", "youtu.be", "instagram.com",
    "twitter.com", "x.com", "reddit.com", "twitch.tv", "vimeo.com",
    "facebook.com", "bilibili.com", "b23.tv", "soundcloud.com", "dailymotion.com",
    "bunkr.", "cyberdrop.",
    "saint.to", "saint2.su", "pixl.li",
    // Donde guardan los archivos TikTok, Douyin, Instagram, Threads y Facebook:
    // es lo que copian los scripts de captura cuando no pueden llamar aquí.
    "tiktokcdn.com", "tiktokcdn-us.com", "tiktokcdn-eu.com", "douyinpic.com", "douyinvod.com",
    "cdninstagram.com", "fbcdn.net",
    // Álbumes resueltos de forma nativa (src/v2ph.rs)
    "v2ph.com",
];

/// ¿Lo recoge el LinkGrabber al copiarlo?
///
/// MEGA y los sitios de compartir archivos, por su reconocedor y no por el
/// nombre: así entra lo compartido y no la portada ni la carpeta propia. Los
/// documentos de Google, solo pegándolos: copiar la dirección del que se está
/// escribiendo es lo más normal del mundo, y no es querer bajarlo.
fn se_recoge(url: &str) -> bool {
    // Por servidor: «dropbox.com» y «netflix.com» contienen «x.com». Los que
    // acaban en punto cambian de terminación cada poco.
    let h = host_of(&url.to_ascii_lowercase()).unwrap_or_default();
    KNOWN_SITES.iter().any(|s| if s.ends_with('.') { h.contains(s) } else { host_matches(&h, s) })
        || mega::is_mega_url(url)
        || (hosters::is_filehost(url) && !url.contains("docs.google.com"))
}

/// ¿Es un enlace directo a archivo (descargable por HTTP puro)?
fn is_direct_media(url: &str) -> bool {
    const EXTS: &[&str] = &[
        "mp4", "webm", "mov", "mkv", "avi", "mp3", "m4a", "wav",
        "jpg", "jpeg", "png", "webp", "gif", "zip", "rar", "7z", "pdf",
        // Pesos de modelos de IA. Un `.safetensors` de 300 MB no se parece en
        // nada a un vídeo, pero sin estar aquí caía al último caso de
        // `engine_for_url` —yt-dlp— y acababa en disco como `.mp4`. Es el
        // mismo fallo que tuvieron las imágenes de X en la v1.7.0.
        "safetensors", "gguf", "ckpt", "pt", "pth", "bin", "onnx", "npz",
    ];
    // Por `url_extension` y no comparando el final de la ruta: X sirve sus
    // imágenes como `…/media/<id>?format=jpg&name=orig`, sin extensión en la
    // ruta. Mirando solo la ruta no eran «medios directos», así que caían al
    // último caso de `engine_for_url` —yt-dlp— y este descargaba una imagen
    // como si fuera un vídeo. De ahí los `.unknown_video` en disco: ese nombre
    // es de yt-dlp, su marcador para un formato cuya extensión no conoce.
    url_extension(url).is_some_and(|e| EXTS.contains(&e.as_str()))
        || url.contains("tiktokcdn")
        || url.contains("douyinvod")
        || url.contains("mime_type=video")
}

/// Sitios cuyo contenido es mayoritariamente galerías de imágenes y cuyo
/// listado de perfil yt-dlp no puede enumerar: los gestiona gallery-dl entero.
/// Sitios que se enrutan a gallery-dl comparando el HOST, no la cadena.
///
/// POR QUÉ POR HOST: la comprobación por subcadena que había aquí no podía
/// admitir a X. `"x.com"` está dentro de `linux.com`, `netflix.com`, `vox.com`
/// y `box.com`, así que cualquiera de esos habría acabado en gallery-dl. Es
/// el mismo error que ya se corrigió en el enrutado de Weibo, donde
/// `passport.weibo.com` se colaba por contener `weibo.com`.
const GALLERY_HOSTS: &[&str] = &[
    "instagram.com",
    "pinterest.com",
    "pinterest.es",
    "deviantart.com",
    "flickr.com",
    "tumblr.com",
    "artstation.com",
    // Boorus con dominio propio
    "e621.net",
    "e926.net",
    "yande.re",
    "rule34.xxx",
    "tbib.org",
    "hypnohub.net",
    // Weibo: gallery-dl trae extractores de perfil, álbum, post y vídeo,
    // y descarga fotos y vídeos del mismo post en una sola pasada.
    "weibo.com",
    "weibo.cn",
    // X: gallery-dl mantiene el extractor bajo el nombre `twitter`, pero su
    // `root` ya es `https://x.com`. Cubre perfil, media, likes, listas,
    // búsquedas y tweets sueltos. Los dos dominios siguen activos.
    "x.com",
    "twitter.com",
    // Facebook: fotos, álbumes, sets, vídeos y fotos de perfil.
    "facebook.com",
    // Pixiv y Fanbox: entre los dos son la MITAD de las fuentes que publican
    // los boorus, y sin ellos el descubridor de artistas encontraba el perfil
    // y luego no sabía abrirlo. `PixivUserExtractor` y `FanboxCreatorExtractor`
    // existen en gallery-dl desde hace años.
    "pixiv.net",
    "fanbox.cc",
    // Patreon: gallery-dl cubre creador, post suelto, colección y —lo más
    // útil— `patreon.com/home`, que es el feed de TODAS tus suscripciones
    // activas de una vez. Necesita la cookie `session_id`, y salta por su
    // cuenta los posts que tu cuenta no puede ver (`current_user_can_view`):
    // usa tu suscripción para ver lo que ya pagas, no elude ningún muro.
    "patreon.com",
    "fb.watch",
    // Bluesky
    "bsky.app",
    // Kemono y Coomer: gallery-dl trae extractor de creador, post, búsqueda
    // y servidores de Discord. Un creador o un post se LISTAN desde aquí por
    // su API (ver `kemono.rs`); lo demás, y la descarga entera desde
    // Descargas, van por gallery-dl. Se incluyen los dominios antiguos: los
    // enlaces guardados hace un año siguen funcionando en el sitio.
    "kemono.cr",
    "kemono.su",
    "kemono.party",
    "coomer.st",
    "coomer.su",
    "coomer.party",
];

/// Boorus cuyo nombre no es el dominio entero: `danbooru.donmai.us`,
/// `gelbooru.com`, `safebooru.org`, `konachan.net` y `konachan.com`. Aquí sí
/// tiene sentido buscar dentro del host, pero SOLO del host: nunca de la URL
/// completa, donde una ruta o un parámetro podrían contener la palabra.
const GALLERY_KEYWORDS: &[&str] = &["danbooru", "gelbooru", "safebooru", "aibooru", "konachan"];

fn is_gallery_site(url: &str) -> bool {
    let Some(host) = host_of(&url.to_ascii_lowercase()) else {
        return false;
    };
    GALLERY_HOSTS.iter().any(|s| host_matches(&host, s))
        || GALLERY_KEYWORDS.iter().any(|k| host.contains(k))
}

/// Normaliza URLs de perfil que los extractores no reconocen con parámetros.
/// Weibo es el caso claro: `weibo.com/u/123?layerid=…` (la URL que copia el
/// navegador al abrir un post) no la reconoce gallery-dl, pero `weibo.com/u/123` sí.
fn normalize_profile_url(url: &str) -> String {
    let u = url.trim();
    if let Some(limpia) = facebook_por_numero(u)
        .or_else(|| facebook_grupo_por_numero(u))
        .or_else(|| facebook_grupo_desde_foto(u))
    {
        return limpia;
    }
    let low = u.to_ascii_lowercase();
    if (low.contains("weibo.com") || low.contains("weibo.cn")) && low.contains("/u/") {
        if let Some(base) = u.split('?').next() {
            return base.trim_end_matches('/').to_string();
        }
    }
    u.to_string()
}

/// Un perfil de Facebook por número (`profile.php?id=…`), con SOLO su `id`.
///
/// Lo que cuelga detrás —el `&locale=es_ES` que Facebook añade a quien lo usa
/// en español, `&sk=photos`, el `&mibextid=` de lo compartido desde el móvil—
/// rompe el extractor de gallery-dl: su patrón de perfil deja de casar con el
/// número, retrocede y toma «profile.php» por nombre de usuario, y reparte la
/// pestaña de fotos a `facebook.com/profile.php/photos`, que no es de nadie.
/// Resultado: `[]` y código 0, sin un error, y «comprueba tu sesión» a quien
/// la tiene bien. Comprobado con gallery-dl 1.33.0-dev (24/10/2026): con el
/// `id` solo, reparte a `facebook.com/<id>/photos`, que es lo correcto.
fn facebook_por_numero(url: &str) -> Option<String> {
    let host = host_of(url)?;
    if !host_matches(&host, "facebook.com") {
        return None;
    }
    let resto = url.split_once("://")?.1;
    let (ruta, query) = resto.split_once('/')?.1.split_once('?')?;
    if !ruta.trim_end_matches('/').eq_ignore_ascii_case("profile.php") {
        return None;
    }
    let id = query.split('#').next()?.split('&').find_map(|par| par.strip_prefix("id="))?;
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
        .then(|| format!("https://www.facebook.com/profile.php?id={id}"))
}

/// Un GRUPO de Facebook por número, como el conjunto de sus fotos:
/// `media/set/?set=g.<grupo>`.
///
/// gallery-dl no tiene extractor para `facebook.com/groups/<id>` («Unsupported
/// URL»), pero sí para un conjunto de fotos, y las de un grupo son el
/// conjunto `g.<id>`. Comprobado con una sesión de verdad (25/10/2026,
/// gallery-dl 1.33.0-dev): Facebook sirve esa página y gallery-dl recorre el
/// grupo foto a foto. Una publicación del grupo (`…/posts/…`, `…/permalink/…`)
/// ya la lee gallery-dl tal cual, y un grupo con NOMBRE no se puede convertir
/// sin abrir su página: esos se quedan como están.
fn facebook_grupo_por_numero(url: &str) -> Option<String> {
    let host = host_of(url)?;
    if !host_matches(&host, "facebook.com") {
        return None;
    }
    let ruta = url.split_once("://")?.1.split_once('/')?.1.split(['?', '#']).next()?;
    let mut segs = ruta.strip_prefix("groups/")?.split('/').filter(|s| !s.is_empty());
    let id = segs.next().filter(|id| id.bytes().all(|b| b.is_ascii_digit()))?;
    if matches!(segs.next(), Some("posts" | "permalink")) {
        return None;
    }
    Some(format!("https://www.facebook.com/media/set/?set=g.{id}"))
}

/// Una foto de un GRUPO de Facebook (`photo/?fbid=…&set=g.<grupo>`), pedida
/// como el conjunto entero desde ella.
///
/// gallery-dl no tiene extractor para un grupo (`facebook.com/groups/<id>` es
/// «Unsupported URL»), pero sí para un conjunto de fotos a partir de una:
/// `photo/?fbid=<foto>&set=<conjunto>&setextract`, y las fotos de un grupo
/// son el conjunto `g.<grupo>`. Su patrón quiere esos tres parámetros
/// seguidos y en ese orden, así que el enlace se rehace limpio: el que se
/// copia del navegador suele llevar detrás `__cft__` y `__tn__`. Solo en
/// Perfil, que es para listar muchas: pegada en Descargas, una foto es esa
/// foto.
fn facebook_grupo_desde_foto(url: &str) -> Option<String> {
    let host = host_of(url)?;
    if !host_matches(&host, "facebook.com") {
        return None;
    }
    let (ruta, query) = url.split_once("://")?.1.split_once('/')?.1.split_once('?')?;
    if !matches!(ruta.trim_end_matches('/'), "photo" | "photo.php") {
        return None;
    }
    let param = |nombre: &str| {
        query.split('#').next()?.split('&').find_map(|par| par.strip_prefix(nombre)?.strip_prefix('='))
    };
    let fbid = param("fbid").filter(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))?;
    let grupo = param("set")?.strip_prefix("g.").filter(|g| !g.is_empty() && g.bytes().all(|b| b.is_ascii_digit()))?;
    Some(format!("https://www.facebook.com/photo/?fbid={fbid}&set=g.{grupo}&setextract"))
}

/// ¿Es la página de un grupo de Facebook? Lo que gallery-dl no sabe listar:
/// una publicación del grupo (`…/posts/…`, `…/permalink/…`) sí la lee.
fn es_grupo_facebook(url: &str) -> bool {
    let Some(host) = host_of(url) else { return false };
    let ruta = url.split_once("://").and_then(|(_, r)| r.split_once('/')).map_or("", |(_, r)| r);
    let ruta = ruta.split(['?', '#']).next().unwrap_or("");
    host_matches(&host, "facebook.com")
        && ruta.starts_with("groups/")
        && !ruta.contains("/posts/")
        && !ruta.contains("/permalink/")
}

/// Fuerza UTF-8 en la entrada/salida de los ayudantes escritos en Python.
///
/// POR QUÉ: en Windows, yt-dlp y gallery-dl heredan la página de códigos del
/// sistema (cp1252 en un Windows en español). Cuando el título de un vídeo
/// trae un carácter que esa página no sabe representar —un emoji, un kanji,
/// unas comillas tipográficas— el `TextIOWrapper` de stdout revienta al
/// escribirlo y el intérprete aborta con `OSError: [Errno 22] Invalid
/// argument`. El vídeo no falla por el vídeo: falla por su título, y por eso
/// los de al lado del mismo perfil se descargan sin problema.
///
/// `PYTHONIOENCODING` fija la codificación de stdout/stderr; `PYTHONUTF8`
/// activa el modo UTF-8 completo, que además cubre los nombres de archivo.
/// En Linux y macOS ya es lo normal, así que no cambia nada allí.
///
/// Y el proxy, si lo hay: es el único sitio por el que pasan todos.
fn utf8_env(cmd: &mut tokio::process::Command) {
    cmd.env("PYTHONIOENCODING", "utf-8");
    cmd.env("PYTHONUTF8", "1");
    red::entorno(cmd);
}

/// Reescribe un perfil de Weibo hacia la pestaña «álbum».
///
/// ESTO NO ES UN APAÑO NI UNA PREFERENCIA ESTÉTICA: es lo que decide la
/// resolución de las imágenes. Los dos caminos de gallery-dl no son
/// equivalentes.
///
/// - `tabtype=feed` → `/ajax/statuses/mymblog`. Devuelve las publicaciones tal
///   como vienen en el muro, y el `pic_infos` de ese listado trae variantes ya
///   reducidas: por eso el explorador enseñaba 810×1080 mientras el mismo post
///   pegado a mano bajaba a resolución completa. Además responde 403 a quien no
///   lleve sesión (necesita las cookies `SUB` y `SUBP` de `.weibo.com`).
///
/// - `tabtype=album` → `/ajax/profile/getImageWall`, y por cada entrada vuelve
///   a pedir la publicación con `/ajax/statuses/show`, que es EXACTAMENTE la
///   misma llamada que hace el extractor de post suelto. Misma respuesta, mismo
///   `largest`, misma resolución que copiando la URL del post.
///
/// De regalo, el muro de fotos solo lista publicaciones con imagen o vídeo: las
/// de texto no aparecen, que es justo lo que se quería en la rejilla.
fn weibo_album_url(url: &str) -> Option<String> {
    let host = host_of(url)?;
    if !(host_matches(&host, "weibo.com") || host_matches(&host, "weibo.cn")) {
        return None;
    }
    let low = url.to_ascii_lowercase();
    // Ya se probó el álbum, o no es una URL de perfil
    if low.contains("tabtype=album") || !low.contains("/u/") {
        return None;
    }
    let base = url.split('?').next()?.trim_end_matches('/');
    Some(format!("{base}?tabtype=album"))
}

/// Vuelta atrás: del muro de fotos al feed.
///
/// El álbum es mejor cuando funciona, pero no todas las cuentas lo tienen
/// poblado. Si vuelve vacío, se prueba el feed antes de rendirse.
fn weibo_feed_url(url: &str) -> Option<String> {
    let host = host_of(url)?;
    if !(host_matches(&host, "weibo.com") || host_matches(&host, "weibo.cn")) {
        return None;
    }
    if !url.to_ascii_lowercase().contains("tabtype=album") {
        return None;
    }
    let base = url.split('?').next()?.trim_end_matches('/');
    Some(format!("{base}?tabtype=feed"))
}

/// Elige un texto según el idioma actual de la aplicación.
///
/// Los mensajes de los motores se construyen dentro de tareas asíncronas que no
/// reciben los ajustes, así que consultan el idioma global (ver `i18n::lang`).
/// Antes estaban fijos en castellano, y quien tuviera la aplicación en inglés
/// recibía las instrucciones en un idioma que quizá no lee.
fn msg_lang(es: &'static str, en: &'static str) -> &'static str {
    if i18n::lang() == i18n::Lang::Es { es } else { en }
}

/// Directorio que se le pasa a yt-dlp en `--ffmpeg-location`, si procede.
///
/// EL CASO QUE ROMPÍA LINUX: la detección devuelve la ruta completa cuando usa
/// el ffmpeg integrado (solo Windows lo instala solo), pero la palabra
/// «ffmpeg» a secas cuando lo encuentra en el PATH del sistema, que es lo
/// normal en Linux y macOS.
///
/// Y `Path::new("ffmpeg").parent()` NO devuelve `None`: devuelve una ruta
/// VACÍA. Así que se acababa pasando `--ffmpeg-location ""`, yt-dlp buscaba el
/// binario en un directorio inexistente, no lo encontraba, y no podía fusionar
/// los flujos de vídeo y audio. El vídeo se descargaba pero salía mudo o en
/// dos archivos, solo fuera de Windows.
///
/// Sin el argumento, yt-dlp busca ffmpeg en el PATH él solo, que es justo lo
/// que hace falta cuando el binario vino del sistema.
fn ffmpeg_location_arg(ff: &str) -> Option<String> {
    let dir = std::path::Path::new(ff).parent()?;
    if dir.as_os_str().is_empty() {
        return None;
    }
    Some(dir.to_string_lossy().into_owned())
}

/// Motor capaz de resolver una URL de PÁGINA cuando el enlace directo falla.
/// `None` = ningún motor la soporta (p. ej. douyin.com/note/…: yt-dlp no tiene
/// extractor de notas y gallery-dl no tiene extractor de Douyin).
fn fallback_engine(page_url: &str) -> Option<Engine> {
    let u = page_url.to_ascii_lowercase();

    // Threads no tiene extractor en ningún motor: yt-dlp solo diría
    // «Unsupported URL» y taparía el error real del enlace. Su renovación es
    // nativa (`threads_url_fresca`).
    if is_threads(&u) {
        return None;
    }

    // Douyin: solo los vídeos sueltos tienen extractor; las notas (carruseles
    // de imágenes) no las soporta ninguno de los dos motores.
    if u.contains("douyin.com") {
        return if u.contains("/video/") { Some(Engine::YtDlp) } else { None };
    }
    // Posts de imágenes de TikTok
    if u.contains("/photo/") {
        return Some(Engine::GalleryDl);
    }
    if is_gallery_site(&u) || es_bilibili_de_fotos(&u) {
        return Some(Engine::GalleryDl);
    }
    Some(Engine::YtDlp)
}

/// Una publicación o los artículos de BiliBili: fotos, que yt-dlp no baja. Los
/// vídeos, sí, y se quedan con él.
fn es_bilibili_de_fotos(url: &str) -> bool {
    if !host_of(url).is_some_and(|h| host_matches(&h, "bilibili.com")) {
        return false;
    }
    let ruta = url.split_once("://").and_then(|(_, r)| r.split_once('/')).map_or("", |(_, r)| r);
    let ruta = ruta.split(['?', '#']).next().unwrap_or("").trim_end_matches('/');
    ruta.starts_with("opus/") || ruta.ends_with("/article") || ruta.ends_with("/upload/opus")
}

/// Un vídeo de Douyin abierto encima de otra página (`?modal_id=…`) o compartido
/// desde el móvil (`iesdouyin.com/share/video/…`), con la dirección de siempre,
/// que es la única que entiende yt-dlp.
fn douyin_a_video(url: &str) -> Option<String> {
    let h = host_of(url)?;
    if !host_matches(&h, "douyin.com") && !host_matches(&h, "iesdouyin.com") {
        return None;
    }
    let (ruta, consulta) = url.split_once("://")?.1.split_once('/')?.1.split_once('?').unwrap_or((url.split_once("://")?.1.split_once('/')?.1, ""));
    let id = consulta
        .split(['&', '#'])
        .find_map(|p| p.strip_prefix("modal_id="))
        .or_else(|| ruta.strip_prefix("share/video/").map(|r| r.trim_end_matches('/')))?;
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then(|| format!("https://www.douyin.com/video/{id}"))
}

/// Los enlaces cortos de compartir de Douyin y TikTok: hasta abrirlos no se sabe
/// si llevan a un vídeo o a unas fotos, y cada cosa la baja un motor.
fn es_enlace_corto(url: &str) -> bool {
    host_of(url).is_some_and(|h| {
        matches!(h.as_str(), "v.douyin.com" | "vm.tiktok.com" | "vt.tiktok.com")
            || (host_matches(&h, "tiktok.com") && url.contains(".com/t/"))
    })
}

/// A dónde lleva un enlace corto. `None` si no contesta: que lo intente el motor.
async fn abrir_enlace_corto(client: &reqwest::Client, url: &str) -> Option<String> {
    let r = client.get(url).timeout(Duration::from_secs(20)).send().await.ok()?;
    let fin = r.url().to_string();
    (!es_enlace_corto(&fin)).then(|| douyin_a_video(&fin).unwrap_or(fin))
}

/// `--range` para el respaldo por página: baja SOLO el archivo que falló, no
/// la publicación entera.
///
/// Un carrusel de Instagram, o un post de Weibo con nueve Live Photos, tiene
/// muchos archivos. Cuando caducaba el enlace de UNO, reintentar la página sin
/// más los bajaba todos, y otra vez por cada enlace caducado del mismo post,
/// con el nombre de gallery-dl al lado de los que ya había bajado la rejilla.
/// En Weibo pasa siempre que se encola más de una hora después de listar: es
/// lo que duran sus enlaces firmados de vídeo (medido, `Expires=` a 60 min).
///
/// Solo donde la numeración del listado es la misma que dará gallery-dl al
/// reintentar, porque las dos salen del MISMO extractor: Instagram y Weibo.
/// Kemono y Patreon numeran en su lector nativo, con otro orden; y en Facebook
/// el número es la posición en el álbum, no en la página de la foto. Si aun así
/// el rango no encaja y no escribe nada, `run_gallerydl` repite sin él.
fn rango_respaldo(page_url: &str, num: u32) -> Option<String> {
    if num == 0 {
        return None;
    }
    let host = host_of(page_url)?;
    (host_matches(&host, "instagram.com") || es_weibo(&host)).then(|| num.to_string())
}

/// URL de PERFIL de Douyin. Ni yt-dlp ni gallery-dl tienen extractor de perfiles
/// para Douyin (solo vídeos sueltos), así que no se puede enumerar: hay que usar
/// el script de consola del navegador.
fn is_douyin_profile(url: &str) -> bool {
    let u = url.to_ascii_lowercase();
    u.contains("douyin.com") && (u.contains("/user/") || !u.contains("/video/"))
}

/// El feed de TODAS tus suscripciones de Patreon.
///
/// Merece aviso propio: es la única URL soportada por la aplicación que puede
/// encolar cientos de archivos de quince creadores distintos sin que se vea
/// venir. Un creador suelto se intuye por su tamaño; `/home` no.
fn is_patreon_home(url: &str) -> bool {
    let u = url.to_ascii_lowercase();
    let Some(host) = host_of(&u) else { return false };
    host_matches(&host, "patreon.com")
        && u.split(['?', '#'])
            .next()
            .is_some_and(|p| p.trim_end_matches('/').ends_with("/home"))
}

/// Normaliza una URL de Hugging Face a su forma descargable.
///
/// LO QUE SE COPIA DEL NAVEGADOR ES `/blob/`, y eso es la PÁGINA del archivo,
/// no el archivo. La que descarga es `/resolve/`. Medido contra el sitio:
///
/// ```text
/// GET …/resolve/main/model.safetensors
///   → 302 hacia us.aws.cdn.hf.co/… (enlace firmado)
///   → accept-ranges: bytes, y la CDN responde 206
///   → x-linked-size: 334643276   ← el tamaño real, en cabecera
/// ```
///
/// Devuelve `None` si no es de Hugging Face o si ya está en forma descargable.
fn normalizar_huggingface(url: &str) -> Option<String> {
    if !es_huggingface(url) {
        return None;
    }
    // `/blob/` → `/resolve/`. Solo ese segmento: un repo que se llame «blob»
    // no debe reescribirse, y por eso se buscan las barras a los lados.
    let cambiado = url.replacen("/blob/", "/resolve/", 1);
    (cambiado != url).then_some(cambiado)
}

/// URL de Threads. No existe extractor —ni en gallery-dl ni en yt-dlp— y no
/// puede haberlo fácilmente: Meta firma los enlaces de su CDN, así que la URL
/// del original solo existe dentro de la respuesta JSON que pide la propia
/// página. Se captura desde el navegador (pestaña Capturar).
///
/// Por HOST y no por `contains`: `threads.com` está dentro de `nsthreads.com`
/// o de `threads.com.atacante.example`, y esa confusión ya costó un fallo con
/// `passport.weibo.com`.
fn is_threads(url: &str) -> bool {
    host_of(&url.to_ascii_lowercase())
        .map(|h| host_matches(&h, "threads.com") || host_matches(&h, "threads.net"))
        .unwrap_or(false)
}

/// Hosters "difíciles" (ofuscación cambiante, guerra de scrapers) que solo
/// cubre el motor opcional cyberdrop-dl. No se resuelven de forma nativa porque
/// cambian cada semana a propósito para romper a los descargadores.
const CYBERDROP_SITES: &[&str] = &[
    "bunkr.", "cyberdrop.me", "cyberdrop.to", "cyberfile.me", "pixl.li",
    "jpg.church", "jpg5.su", "saint.to", "saint2.su", "gofile.io/d/",
];

/// ¿La URL la maneja el motor opcional cyberdrop-dl? (excluye lo que ya
/// resolvemos de forma nativa, que tiene prioridad).
fn is_cyberdrop_site(url: &str) -> bool {
    let u = url.to_ascii_lowercase();
    if hosters::is_filehost(&u) {
        return false;
    }
    CYBERDROP_SITES.iter().any(|s| u.contains(s))
}

fn engine_for_url(url: &str) -> Engine {
    // MEGA va primero: sus enlaces no se parecen a nada de lo de abajo y el
    // descifrado es inseparable de la descarga, así que ningún otro motor
    // puede encargarse de ellos.
    if mega::is_mega_url(url) {
        return Engine::Mega;
    }
    // Sitios de compartir archivos (MediaFire, Drive…): resolución nativa
    if hosters::is_filehost(url) {
        return Engine::FileHost;
    }
    if is_cyberdrop_site(url) {
        return Engine::Cyberdrop;
    }
    // Un archivo de Kemono/Coomer ANTES de los hosts de galería: comparte
    // dominio con las páginas, pero es un enlace directo (el hash del
    // contenido) y lo baja el motor nativo, con reanudación.
    if kemono::es_archivo(url) {
        return Engine::Http;
    }
    // El `.mov` de un Live Photo de Weibo, por el mismo motivo: ver
    // `es_medio_weibo`.
    if es_medio_weibo(url) {
        return Engine::Http;
    }
    if is_gallery_site(url) || es_bilibili_de_fotos(url) {
        return Engine::GalleryDl;
    }
    // Hugging Face antes que nada: sus URLs de `/resolve/` acaban en el nombre
    // del archivo, pero las de `/blob/` no, y ninguna de las dos es una página
    // de vídeo. Dejarlas caer al final las mandaba a yt-dlp.
    //
    // Solo los ARCHIVOS. La página de un repositorio también está en este host
    // y es HTML: mandarla al motor HTTP guardaría la página con nombre de
    // modelo, que es un fallo peor que un error, porque parece que funcionó.
    // Esas se interceptan en `add_url_ext` y van al listado de la pestaña
    // Perfil; si alguna se cuela hasta aquí, cae al final y el motor externo
    // dice «Unsupported URL», que al menos es verdad.
    if es_huggingface(url) && hf::clasificar_ruta(url) == hf::Destino::Archivo {
        return Engine::Http;
    }
    if is_direct_media(url) {
        Engine::Http
    } else if url.contains("/photo/") || url.contains("/note/") {
        Engine::GalleryDl
    } else {
        Engine::YtDlp
    }
}

/// Variantes de una URL de imagen ordenadas de mayor a menor calidad.
///
/// Los CDN de ByteDance (Douyin/TikTok) codifican el procesado en la ruta con
/// `~tplv-…`: marca de agua, reescalado y recompresión. `~noop` significa «sin
/// procesar», es decir, el original sin marca y a resolución completa.
/// Se devuelve también la URL tal cual como último recurso.
fn quality_variants(url: &str) -> Vec<String> {
    let mut out = Vec::new();

    if let Some(pos) = url.find("~tplv-") {
        // Separar la parte procesada de la extensión y el query
        let (head, rest) = url.split_at(pos);
        let after = &rest[1..]; // sin la '~'
        let ext = after
            .split(['?', '#'])
            .next()
            .and_then(|s| s.rsplit('.').next())
            .filter(|e| (2..=5).contains(&e.len()))
            .unwrap_or("jpeg")
            .to_string();
        let query = url.split_once('?').map(|(_, q)| format!("?{q}")).unwrap_or_default();

        // Original sin procesar (sin marca de agua, resolución completa)
        out.push(format!("{head}~noop.{ext}{query}"));
        out.push(format!("{head}~tplv-obj.{ext}{query}"));
    }

    out.push(url.to_string()); // la original tal cual siempre al final
    out.dedup();
    out
}

/// Referer correcto para cada CDN. Los servidores de imágenes de ByteDance y
/// Weibo comprueban el origen (anti-hotlink) y rechazan un referer ajeno.
fn referer_for(url: &str) -> &'static str {
    let u = url.to_ascii_lowercase();
    if u.contains("douyin") || u.contains("douyinpic") || u.contains("douyinvod") {
        "https://www.douyin.com/"
    } else if u.contains("sinaimg") || u.contains("weibo") {
        "https://weibo.com/"
    } else if u.contains("cdninstagram") || u.contains("instagram") {
        "https://www.instagram.com/"
    // Bilibili: sus CDN (upos-…bilivideo.com, hdslb.com) rechazan cualquier
    // petición sin Referer del propio sitio (anti-hotlink estricto).
    } else if u.contains("bilibili") || u.contains("bilivideo") || u.contains("hdslb") {
        "https://www.bilibili.com/"
    } else if u.contains("tiktok") || u.contains("bytecdn") || u.contains("ibyteimg") {
        "https://www.tiktok.com/"
    // X: `pbs.twimg.com` y `video.twimg.com`. Hoy sirven sin Referer, pero
    // mandarlo cuesta nada y es lo que haría el navegador.
    } else if u.contains("twimg.com") {
        "https://x.com/"
    } else if u.contains("bsky.app") || u.contains("bsky.network") {
        "https://bsky.app/"
    // Facebook comprueba el origen en sus CDN de medios.
    } else if u.contains("fbcdn.net") || u.contains("facebook.com") {
        "https://www.facebook.com/"
    // Pixiv y Fanbox comparten infraestructura: las imágenes salen de
    // `i.pximg.net` y `downloads.fanbox.cc`, y las dos rechazan cualquier
    // petición sin Referer del sitio. Sin esto, la rejilla saldría entera con
    // las miniaturas rotas — peor que no ofrecerla.
    } else if u.contains("pximg.net") || u.contains("pixiv.net") {
        "https://www.pixiv.net/"
    } else if u.contains("fanbox.cc") {
        "https://www.fanbox.cc/"
    } else if u.contains("v2ph.com") {
        "https://www.v2ph.com/"
    // Kemono y Coomer: `kemono.cr/data/…` redirige al servidor de ficheros
    // (`n2.kemono.cr`) y `img.kemono.cr` sirve las miniaturas. Hoy no exigen
    // Referer, pero es lo que manda el navegador y cuesta nada.
    } else if u.contains("kemono.") {
        "https://kemono.cr/"
    } else if u.contains("coomer.") {
        "https://coomer.st/"
    } else {
        ""
    }
}

/// Extensión real del archivo a partir de la URL (sin query ni fragmento)
fn url_extension(url: &str) -> Option<String> {
    // Dos límites distintos a propósito, porque las dos ramas de abajo no son
    // lo mismo.
    //
    // En la RUTA la extensión es la del archivo y las hay largas: los pesos de
    // modelos de IA usan `.safetensors`, once caracteres. Con el tope de cinco
    // que había, `model.safetensors` se quedaba SIN extensión reconocida y
    // caía al cajón de sastre de yt-dlp, que lo guardaba como `.mp4`.
    //
    // En la QUERY el valor de `format=` es la convención de X para sus
    // imágenes (`?format=jpg`) y ahí sí es siempre corto. Ensancharlo
    // convertiría cualquier parámetro largo que se llame «format» en una
    // extensión inventada, así que se queda como estaba.
    let plausible_ruta = |e: &str| {
        (2..=12).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric())
    };
    let plausible_query = |e: &str| {
        (2..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric())
    };

    let (path, query) = match url.split_once('?') {
        Some((p, q)) => (p, q.split('#').next().unwrap_or("")),
        None => (url.split('#').next().unwrap_or(url), ""),
    };

    // El punto es obligatorio. `rsplit('.')` sobre un segmento que no lo lleva
    // devuelve el segmento ENTERO, así que `/v/abc` se tomaba por un archivo
    // «.abc». Nunca dio problemas mientras esto solo bautizaba archivos, pero
    // ahora `is_direct_media` decide el MOTOR con ello: un segmento corto y
    // alfanumérico bastaba para que una página pasara por archivo directo.
    if let Some((_, ext)) = path.rsplit('/').next().and_then(|n| n.rsplit_once('.')) {
        if plausible_ruta(ext) {
            return Some(ext.to_ascii_lowercase());
        }
    }

    // X sirve las imágenes como `…/media/HPLIPCOWcAAfDwJ?format=jpg&name=orig`:
    // el tipo va en la QUERY, no en la ruta. Mirando solo la ruta no hay
    // extensión que encontrar, y el respaldo de más abajo las bautizaba a todas
    // como vídeo. Es la convención del propio sitio, no una heurística.
    query
        .split('&')
        .filter_map(|p| p.split_once('='))
        .find(|(k, _)| *k == "format" || *k == "ext")
        .map(|(_, v)| v)
        .filter(|v| plausible_query(v))
        .map(|v| v.to_ascii_lowercase())
}

/// Extensión y tipo de un archivo que llega del script del navegador a la
/// rejilla de selección: `(extensión, es_vídeo)`.
///
/// La extensión NO es decorativa: al encolar, la rejilla la pasa como la real,
/// y eso decide el motor y el nombre del archivo. Por eso no puede ser una
/// suposición cualquiera, que es lo que era —`jpg` para todo lo que no la
/// llevara en la URL—:
///
///  - Un vídeo de Threads servido desde una ruta SIN extensión (los CDN de
///    Meta usan `/o1/v/t16/f2/m69/AQ…` para muchos) se guardaba como `.jpg`,
///    aunque el script ya había dicho que era vídeo. Ahora es `mp4`.
///  - Una PÁGINA de vídeo de Douyin o TikTok (`…/video/<id>`) no tiene
///    extensión que dar: se queda vacía, así que encolarla la manda a yt-dlp,
///    que es quien la resuelve. Con el `jpg`, el motor HTTP bajaba el HTML de
///    la página y lo guardaba como una foto.
///
/// `dice_video` va primero porque es el único dato que NO es una deducción:
/// el script lo leyó de la API del sitio.
fn tipo_capturado(url: &str, dice_video: bool) -> (String, bool) {
    let u = url.to_ascii_lowercase();
    let es_pagina_video =
        u.contains("/video/") && (u.contains("douyin.com") || u.contains("tiktok.com"));
    let ext_url = url_extension(url);
    let es_video = dice_video
        || es_pagina_video
        || ext_url.as_deref().is_some_and(gallery::es_extension_de_video);
    let ext = match ext_url {
        Some(e) => e,
        None if es_pagina_video => String::new(),
        None if es_video => "mp4".into(),
        None => "jpg".into(),
    };
    (ext, es_video)
}

/// ¿Es un enlace de medios de Weibo que redirige al archivo?
///
/// El vídeo de un Live Photo llega como
/// `video.weibo.com/media/play?livephoto=…`, que responde con un 302 al `.mov`
/// de `livephoto.us.sinaimg.cn`. Ese host cuelga de `weibo.com`, así que caía
/// en gallery-dl, y gallery-dl no tiene extractor para esa ruta («Unsupported
/// URL»): el `.mov` de cada Live Photo de la rejilla fallaba. Es un archivo
/// directo, y lo baja el motor HTTP siguiendo la redirección.
fn es_medio_weibo(url: &str) -> bool {
    host_of(url).is_some_and(|h| h == "video.weibo.com")
        && url
            .split_once("://")
            .and_then(|(_, r)| r.split_once('/'))
            .is_some_and(|(_, ruta)| ruta.starts_with("media/play"))
}

/// Hash corto y estable de la URL, para nombrar archivos sin identificador
fn short_hash(url: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut h);
    format!("{:x}", h.finish() & 0xFFFF_FFFF)
}

enum RowAction {
    Calidad(Calidad),
    Pause,
    Resume,
    OpenDir,
    Remove,
    Mover(control_ui::Mover),
}

/// Con este nombre guarda eframe los ajustes. No se cambia: se perderían.
const ID_AJUSTES: &str = "todo-downloader-evg";

#[derive(Clone, Copy, PartialEq)]
enum View {
    Downloads,
    Artistas,
    Profile,
    Capture,
    Booru,
    Kemono,
    Torrents,
    Emule,
    Disco,
    Support,
    Done,
    Failed,
    Settings,
}

/// Usuario y clave de API de un booru.
///
/// La clave es un secreto con el mismo valor que una contraseña —lo dicen los
/// dos sitios con esas palabras—, así que no se imprime nunca: ni en el
/// diagnóstico, ni en el comando visible, ni en los errores. `Debug` se
/// implementa a mano justo para eso.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Eq)]
#[serde(default)]
struct BooruCred {
    user: String,
    key: String,
}

impl BooruCred {
    fn completo(&self) -> bool {
        !self.user.trim().is_empty() && !self.key.trim().is_empty()
    }
}

impl std::fmt::Debug for BooruCred {
    /// Un `{:?}` descuidado en un `dbg!` o en un mensaje de error no puede ser
    /// la vía por la que se escape una clave.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "BooruCred {{ user: {:?}, key: <{}> }}",
            self.user,
            if self.key.is_empty() { "vacía" } else { "oculta" }
        )
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
struct Settings {
    dest: String,
    concurrency: usize,
    per_author: bool,
    clipboard_watch: bool,
    auto_start_clipboard: bool,
    /// Al abrir, seguir con lo que estaba bajando al cerrar. Apagado: vuelve en
    /// pausa.
    continuar_al_abrir: bool,
    /// Nombres de las claves que están en el llavero del sistema.
    en_llavero: std::collections::BTreeSet<String>,
    /// Tope de toda la cola, en KiB/s. 0 = sin límite.
    limite_kbps: u32,
    horario: control::Horario,
    /// Recordar lo bajado: el aviso de repetidos y el archivo de gallery-dl.
    historial: bool,
    avisar_fin: bool,
    descomprimir: bool,
    grab_any_url: bool,
    use_browser_cookies: bool,
    cookies_browser: String,
    cookies_file: String,
    /// Usuario de V2PH, solo para poder enseñar de quién es la sesión
    /// User-Agent con el que salen las peticiones a los sitios que lo
    /// necesitan. Vacío = el de la aplicación.
    ///
    /// POR QUÉ EXISTE: Cloudflare ata la cookie `cf_clearance` —la que
    /// certifica que superaste su verificación— a la IP **y al User-Agent**
    /// del navegador que la obtuvo. Si la aplicación reutiliza ese cookies.txt
    /// diciendo ser otro navegador, Cloudflare la descarta y vuelve el 403.
    /// Esto no falsea nada: hace que un permiso ya concedido se pueda usar.
    user_agent: String,
    v2ph_user: String,
    /// Cookie devuelta por V2PH al iniciar sesión.
    ///
    /// AQUÍ NO HAY CONTRASEÑA Y NO LA HABRÁ: se guarda lo mismo que guardaría
    /// un navegador, una credencial de sesión revocable desde el propio sitio.
    v2ph_session: String,
    lang: Lang,
    /// Skin de la interfaz
    theme: Theme,
    /// La skin Nocturna, aparte de `theme`: una versión anterior no la conoce, y
    /// con un tema que no entiende daría por perdidos todos los ajustes.
    nocturna: bool,
    /// Ruta a una imagen de fondo para el panel principal (vacío = ninguna)
    bg_image: String,
    /// Intensidad del fondo, 0.0–1.0. Bajo por defecto para no estorbar
    bg_opacity: f32,
    /// Sigma del desenfoque gaussiano del fondo (0 = nítido)
    bg_blur: f32,
    /// Una imagen fija o un pase de diapositivas.
    /// Token de acceso de Hugging Face, opcional.
    ///
    /// Su propia respuesta lo pide: «You are sending unauthenticated requests
    /// to the HF Hub. Please set a HF_TOKEN to enable higher rate limits and
    /// faster downloads». No hace falta para modelos públicos, pero sin él
    /// compartes el cupo con el resto de internet.
    ///
    /// Es un secreto: viaja en la cabecera, nunca en la línea de comandos, y
    /// no aparece en ningún diagnóstico.
    hf_token: String,
    /// Conexiones simultáneas POR ARCHIVO en las descargas directas.
    ///
    /// Distinto de `concurrency`, que son archivos a la vez. Esto trocea UN
    /// archivo entre varias conexiones, que es lo que un navegador no hace y
    /// la razón de que baje más despacio en archivos grandes.
    ///
    /// Solo se aplica a archivos pesados y con servidores que demuestren
    /// admitir rangos; ver `vale_la_pena_trocear` y `sondear`.
    http_conexiones: u8,
    /// Páginas de booru que cosecha el descubridor de artistas.
    ///
    /// Medido sobre `yukinoshita_yukino`: 3 páginas dan 17 artistas y 8 dan
    /// 36. Profundizar más que dobla el resultado, y el coste es tiempo. Cinco
    /// por defecto —33 artistas— porque es donde la curva deja de ser gratis.
    art_paginas: u32,
    bg_modo: ModoFondo,
    /// Carpetas del pase. Varias a propósito: los fondos nunca están en una sola.
    bg_carpetas: Vec<String>,
    /// Mirar también dentro de las subcarpetas.
    bg_recursivo: bool,
    /// Orden del pase: aleatorio o alfabético.
    bg_aleatorio: bool,
    /// Minutos entre cambios.
    bg_minutos: u32,
    /// Segundos de fundido entre una imagen y la siguiente. 0 = corte seco.
    bg_fundido: f32,
    /// Salir siempre por IPv4, aunque el sitio publique IPv6.
    ///
    /// POR QUÉ EXISTE. Un sitio detrás de Cloudflare publica direcciones de
    /// las dos familias, y Windows resuelve poniendo las IPv6 delante. En una
    /// red sin salida IPv6 —lo normal en muchas casas— un cliente que las
    /// pruebe en orden se queda esperando hasta agotar el plazo, sin un solo
    /// error del sitio: nunca llegó a hablar con él.
    ///
    /// Los navegadores no caen porque implementan «Happy Eyeballs» (RFC 8305):
    /// lanzan IPv4 e IPv6 a la vez y se quedan con la primera que conteste. La
    /// librería `requests` de Python, que es la que usa gallery-dl, NO lo hace,
    /// y `reqwest` tampoco por omisión.
    ///
    /// Eso explicaba el reparto exacto de los fallos: Danbooru, AIBooru y
    /// Konachan —los tres tras Cloudflare, los tres con IPv6— no iban; Gelbooru
    /// y yande.re —solo IPv4— iban. Y en Linux funcionaba todo, porque su
    /// resolutor descarta los destinos IPv6 cuando la máquina no tiene una
    /// dirección IPv6 global.
    forzar_ipv4: bool,
    /// Proxy propio del usuario (ver `red.rs`), y si está encendido.
    proxy_url: String,
    proxy_on: bool,
    /// Kemono/Coomer: si el archivo original no llega, guardar la vista previa
    /// (JPEG de unos 533×800) con `_preview` en el nombre.
    ///
    /// Encendido por omisión. Desde junio de 2026 los servidores de originales
    /// de los dos sitios no entregan nada (ver `kemono::url_miniatura`); con
    /// esto apagado, una cola de Kemono es una lista de errores. Quien quiera
    /// originales o nada, lo apaga.
    kemono_preview: bool,
    /// Credenciales de boorus, por clave de extractor.
    ///
    /// Antes eran UN par global, porque solo Gelbooru las pedía. Desde el
    /// agosto de 2026 también las usan Danbooru, AIBooru y e621, y cada uno tiene su
    /// cuenta: un par global habría mandado el usuario de un sitio a otro,
    /// que es la misma clase de fallo que mandar las cookies de un sitio a
    /// otro. Los dos campos viejos siguen ahí solo para migrar lo guardado.
    booru_creds: std::collections::BTreeMap<String, BooruCred>,
    /// OBSOLETOS. Se vuelcan a `booru_creds["gelbooru"]` al arrancar y ya no
    /// se escriben. No se borran para no perder lo que el usuario ya tenía.
    booru_user: String,
    booru_key: String,
    receiver_enabled: bool,
    receiver_port: u16,
    /// Un post suelto capturado del navegador, ¿va a la rejilla de selección?
    ///
    /// Capturar un perfil y capturar un post son gestos distintos: del perfil
    /// quieres todo, del post sueles querer elegir dos o tres fotos de un
    /// carrusel. Activado, un post llega a la rejilla con miniaturas y
    /// casillas; desactivado, entra entero en la cola.
    ///
    /// El script manda su propia preferencia (`mode`), y esta solo decide
    /// cuando no la manda —texto plano, scripts antiguos— o cuando el script
    /// dice explícitamente «que lo decida la app».
    post_to_grid: bool,
    /// Al elegir formato de vídeo, ¿mandar el bitrate por delante del códec?
    ///
    /// POR QUÉ EXISTE: yt-dlp ordena por `res, fps, hdr, vcodec, …, br`. El
    /// códec pesa MÁS que el bitrate, y su preferencia por defecto es
    /// `av01 > vp9 > h264`, o sea el encode más eficiente, que es también el
    /// de menos bitrate: a 1080p, AV1 ronda los 1500–2000 kbps donde el AVC
    /// pasa de 4000. Resolución y fps ya salían al máximo; el bitrate no.
    ///
    /// Activado, se pasa `-S res,fps,hdr,tbr`: misma resolución y mismos fps,
    /// pero de los encodes disponibles se coge el de más bitrate. Suele ser
    /// H.264, que además es el que reproduce y edita cualquier cosa.
    ///
    /// Desactivado, manda el criterio de fábrica de yt-dlp: archivos bastante
    /// más pequeños con códecs modernos. Ninguna de las dos opciones es «la
    /// buena»; por eso es una casilla y no una constante.
    prefer_bitrate: bool,
    /// Con qué calidad entran los vídeos nuevos (ver `Calidad::clave`).
    calidad: String,
    /// Carpeta de destino de los torrents (vacío = <dest>/Torrents)
    torrent_dir: String,
    /// Límite de descarga de torrents en KiB/s (0 = sin límite)
    torrent_down_kbps: u32,
    /// Límite de subida de torrents en KiB/s (0 = sin límite)
    torrent_up_kbps: u32,
    torrent: torrents::Opciones,
    /// Lista de servidores de eMule. Vacía, la de `emule::LISTA`.
    emule_lista: String,
    emule: emule::motor::Opciones,
    /// Vacía, «eMule» dentro de la carpeta de descargas.
    emule_dir: String,
    aviso_version: bool,
    /// Cuándo se preguntó por última vez y qué se contestó.
    version_mirada: u64,
    version_vista: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dest: dirs_download().join("Todo Downloads").to_string_lossy().into_owned(),
            concurrency: 3,
            per_author: true,
            clipboard_watch: true,
            auto_start_clipboard: false,
            continuar_al_abrir: false,
            en_llavero: Default::default(),
            limite_kbps: 0,
            horario: control::Horario::default(),
            historial: true,
            avisar_fin: true,
            descomprimir: false,
            grab_any_url: false,
            use_browser_cookies: false,
            cookies_browser: "firefox".into(),
            cookies_file: String::new(),
            user_agent: String::new(),
            v2ph_user: String::new(),
            v2ph_session: String::new(),
            lang: Lang::detect(),
            theme: Theme::default(),
            nocturna: false,
            bg_image: String::new(),
            bg_opacity: 0.22,
            bg_blur: 0.0,
            hf_token: String::new(),
            // Cuatro es lo que usan los gestores de descargas de siempre: nota
            // muchísimo frente a una sola conexión y sigue siendo educado con
            // el servidor. Ocho ya solo compensa en enlaces muy lejanos.
            http_conexiones: 4,
            art_paginas: 5,
            bg_modo: ModoFondo::default(),
            bg_carpetas: Vec::new(),
            bg_recursivo: true,
            // Cinco minutos: suficiente para no cansar, poco para notarlo.
            bg_minutos: 5,
            bg_aleatorio: true,
            bg_fundido: 1.0,
            // Apagado por omisión: quien SÍ tenga IPv6 no debe perderlo por
            // un problema que no tiene.
            forzar_ipv4: false,
            proxy_url: String::new(),
            proxy_on: false,
            kemono_preview: true,
            booru_creds: std::collections::BTreeMap::new(),
            booru_user: String::new(),
            booru_key: String::new(),
            post_to_grid: true,
            prefer_bitrate: true,
            calidad: String::new(),
            receiver_enabled: true,
            receiver_port: 9777,
            torrent_dir: String::new(),
            torrent_down_kbps: 0,
            torrent_up_kbps: 0,
            torrent: Default::default(),
            emule_lista: String::new(),
            emule: Default::default(),
            emule_dir: String::new(),
            aviso_version: true,
            version_mirada: 0,
            version_vista: String::new(),
        }
    }
}

impl Settings {
    /// Credenciales de un booru, o unas vacías si no las hay.
    fn cred(&self, key: &str) -> BooruCred {
        self.booru_creds.get(key).cloned().unwrap_or_default()
    }

    /// Carpeta efectiva de torrents: la elegida, o <dest>/Torrents por defecto.
    fn emule_folder(&self) -> PathBuf {
        match self.emule_dir.trim() {
            "" => PathBuf::from(&self.dest).join("eMule"),
            d => PathBuf::from(d),
        }
    }

    fn torrent_folder(&self) -> PathBuf {
        if self.torrent_dir.trim().is_empty() {
            PathBuf::from(&self.dest).join("Torrents")
        } else {
            PathBuf::from(self.torrent_dir.trim())
        }
    }
}

/// Argumentos de cookies. Un archivo cookies.txt tiene prioridad porque no
/// depende de que el navegador esté cerrado.
/// Cookie de sesión para el motor HTTP nativo, cuando el CDN de destino la
/// necesita.
///
/// EL DESEQUILIBRIO QUE ARREGLA. Un perfil se LISTA con gallery-dl, que recibe
/// las cookies; pero cada archivo se DESCARGA con el motor nativo, que hasta
/// ahora solo mandaba el `Referer` y la cookie de GoFile. Para casi todos los
/// sitios da igual, y el código ya lo tenía razonado sitio por sitio: el CDN de
/// X y el de Bluesky son públicos, y los de Facebook, Instagram y Patreon van
/// firmados en la propia URL.
///
/// FANBOX ES LA EXCEPCIÓN. Sus archivos viven en `downloads.fanbox.cc` con
/// rutas sin firma —`/images/post/<id>/<hash>.jpeg`—, así que el control de
/// acceso tiene que estar en otro sitio, y gallery-dl los baja con la sesión
/// puesta porque comparte el mismo `requests.Session` que usó para listar.
///
/// NO HE PODIDO COMPROBAR que el CDN la exija: no tengo sesión de Fanbox y el
/// host no responde desde donde se escribió esto. Se manda igualmente porque
/// el coste es cero y el riesgo también: es la sesión del propio usuario
/// viajando al dominio al que pertenece, no a un tercero.
///
/// SOLO DESDE UN `cookies.txt`, que es leer un archivo pequeño. Leer la base de
/// Firefox implica copiarla y abrir SQLite, y esto se resuelve al arrancar cada
/// fila: en una tanda de cien archivos serían cien copias de la base.
fn cookie_descarga(s: &Settings, url: &str) -> String {
    const CON_SESION: &[&str] = &["fanbox.cc"];

    let Some(host) = host_of(url) else { return String::new() };
    if !CON_SESION.iter().any(|d| host_matches(&host, d)) {
        return String::new();
    }
    let ruta = s.cookies_file.trim();
    if ruta.is_empty() {
        return String::new();
    }
    std::fs::read_to_string(ruta)
        .ok()
        .and_then(|txt| {
            // El dominio del CDN, no el del host: las cookies de `.fanbox.cc`
            // valen para `downloads.fanbox.cc`, que es como las emitió el sitio.
            CON_SESION
                .iter()
                .find(|d| host_matches(&host, d))
                .and_then(|d| v2ph::cookie_header_de(&txt, d))
        })
        .unwrap_or_default()
}

/// Resuelve un archivo de Kemono/Coomer: la URL final y las cookies que hacen
/// falta para que el servidor de ficheros conteste.
///
/// LO QUE PASABA. `kemono.cr/data/…` no sirve el archivo: responde `302` hacia
/// el servidor de ficheros de turno (`n2.kemono.cr`) y, en esa misma
/// respuesta, deja cuatro cookies de DDoS-Guard para `.kemono.cr`. Un
/// navegador —y gallery-dl, que usa un `requests.Session` con su tarro— sigue
/// la redirección CON esas cookies. El cliente de `reqwest` de la aplicación
/// no tiene tarro: seguía la redirección sin ellas, y el servidor de
/// ficheros dejaba la conexión en espera. Medido en uso: cuarenta filas en
/// «Descargando 0 %» sin tamaño, mientras gallery-dl bajaba los mismos
/// archivos sin problema por el respaldo de la página.
///
/// Así que la redirección se hace a mano: una petición sin seguir
/// redirecciones, se lee `Location` y los `Set-Cookie`, y la descarga de
/// verdad va al servidor final con la cabecera `Cookie` puesta. Si el sitio
/// contesta directamente con el archivo (sin 302), se devuelve la URL tal
/// cual. Si contesta otra cosa, `None`: el camino normal sigue como antes.
async fn kemono_resolver_archivo(url: &str) -> Option<(String, String)> {
    let req = cliente_sin_redireccion()
        .get(url).header(reqwest::header::REFERER, referer_for(url));
    let r = tokio::time::timeout(Duration::from_secs(30), req.send()).await.ok()?.ok()?;
    let cookies: Vec<String> = r
        .headers()
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        // Solo `nombre=valor`, sin atributos (Domain, Path, Expires…).
        .filter_map(|c| c.split(';').next().map(|p| p.trim().to_string()))
        .filter(|p| p.contains('='))
        .collect();
    let cookie = cookies.join("; ");
    if r.status().is_redirection() {
        let destino = r.headers().get(reqwest::header::LOCATION)?.to_str().ok()?.to_string();
        // `Location` puede venir relativa; se resuelve contra la original.
        let destino = if destino.starts_with("http") {
            destino
        } else {
            let base = url.split_once("://")?;
            let host = base.1.split('/').next()?;
            format!("{}://{host}{destino}", base.0)
        };
        return Some((destino, cookie));
    }
    if r.status().is_success() {
        return Some((url.to_string(), cookie));
    }
    None
}

/// Descarga un archivo de Kemono/Coomer.
///
/// 1. EL ORIGINAL, salvo que el disyuntor diga que los servidores de ficheros
///    del sitio están caídos (`kemono::originales_caidos`). Con su
///    redirección y sus cookies resueltas a mano, y DOS intentos, no tres: con
///    la avería activa cada intento cuesta hasta 15 s, y el tercero no ha
///    servido nunca para nada.
/// 2. Si falla por caída del servidor, se ARMA EL DISYUNTOR: los demás
///    archivos de la cola van directos al paso 3 durante diez minutos, en vez
///    de esperar cada uno su propio timeout.
/// 3. LA VISTA PREVIA, si el ajuste está encendido y el archivo es una imagen.
///    Se guarda con `_preview.jpg` en el nombre, la fila se renombra para que
///    se vea, y se avisa una vez por sesión.
///
/// Nunca cae a gallery-dl por la página: para Kemono la página es el post
/// entero, y cuarenta filas del mismo post eran cuarenta descargas del post
/// completo, en paralelo y con otros nombres. Y sus enlaces no caducan: no
/// hay «enlace nuevo» que pedir.
async fn run_kemono_archivo(client: &reqwest::Client, spec: DlSpec, tx: &UnboundedSender<Ev>) {
    static AVISADO: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

    let Some(sitio) = kemono::sitio_de_archivo(&spec.url) else {
        let _ = tx.send(Ev::Status(spec.id, Status::Error("Kemono: URL".into())));
        return;
    };
    let url_original = spec.url.clone();

    // Si la fila ya se había renombrado a vista previa (un reintento), el
    // original vuelve a su nombre: `…_preview.jpg` → `….png`.
    let nombre_actual = spec.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ext_original = url_extension(&url_original).unwrap_or_else(|| "bin".into());
    let nombre_original = match nombre_actual.strip_suffix("_preview.jpg") {
        Some(base) => format!("{base}.{ext_original}"),
        None => nombre_actual.clone(),
    };
    let dir = spec.path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let ruta_original = dir.join(&nombre_original);
    if nombre_original != nombre_actual {
        let _ = tx.send(Ev::Renamed(spec.id, nombre_original.clone()));
    }

    let _ = tx.send(Ev::Status(spec.id, Status::Resolving));
    let mut ultimo_error: String;
    // PAUSAR TIENE QUE PARAR AQUÍ TAMBIÉN. `try_http` solo mira la bandera
    // mientras recibe datos, y con la avería no llega a recibir nada: la
    // fila pausada seguía resolviendo, reintentando y durmiendo, y acababa
    // en vista previa o en Error en vez de en Pausada.
    let pausada = || spec.cancel.load(Ordering::Relaxed);
    macro_rules! si_pausada {
        () => {
            if pausada() {
                let _ = tx.send(Ev::Status(spec.id, Status::Paused));
                return;
            }
        };
    }

    if kemono::originales_caidos(sitio) {
        ultimo_error = msg_lang(
            "los servidores de originales no respondían hace un momento (se reintenta solo a los diez minutos)",
            "the original-file servers were not answering a moment ago (retried automatically after ten minutes)",
        )
        .into();
    } else {
        let mut s = DlSpec { path: ruta_original.clone(), ..spec.clone() };
        if let Some((destino, cookie)) = kemono_resolver_archivo(&url_original).await {
            s.url = destino;
            if !cookie.is_empty() {
                s.cookie = cookie;
            }
        }
        si_pausada!();
        let _ = tx.send(Ev::Status(spec.id, Status::Downloading));
        // Dos fallos seguidos sin avanzar, y no dos en total: detrás se tira lo
        // que haya a medias, y podían ser gigas.
        let mut intentos = Intentos::de(&s.path);
        loop {
            si_pausada!();
            match try_http(client, &s, tx).await {
                Ok(HttpOutcome::Done) => {
                    kemono::marcar_originales_vivos(sitio);
                    let _ = tx.send(Ev::Status(spec.id, Status::Done));
                    return;
                }
                Ok(HttpOutcome::Cancelled) => {
                    let _ = tx.send(Ev::Status(spec.id, Status::Paused));
                    return;
                }
                // 403/404/410: de ESE archivo. Reintentarlo no cambia nada.
                Ok(HttpOutcome::Expired(code)) => {
                    ultimo_error = format!("HTTP {code}");
                    break;
                }
                Err(e) => {
                    ultimo_error = e.to_string();
                    if intentos.otro() != Some(1) {
                        break;
                    }
                    let ms = if ultimo_error.contains("429") { 8000 } else { 3000 };
                    mega::sleep_cancellable(Rechazo::espera_tras(&e, Duration::from_millis(ms)), &spec.cancel).await;
                }
            }
        }
        if kemono::error_es_caida(&ultimo_error) {
            kemono::marcar_originales_caidos(sitio);
        }
    }

    si_pausada!();
    // --- La vista previa ---
    if spec.kemono_preview {
        if let Some(miniatura) = kemono::url_miniatura(&url_original) {
            let nombre_prev = kemono::nombre_preview(&nombre_original);
            let ruta_prev = dir.join(&nombre_prev);
            // Lo que el original dejara a medias no sirve para nada ahora y
            // ocupa sitio con un nombre que parece válido.
            let parte = PathBuf::from(format!("{}.part", ruta_original.display()));
            descartar_part(&parte).await;

            let _ = tx.send(Ev::Renamed(spec.id, nombre_prev.clone()));
            let _ = tx.send(Ev::Status(spec.id, Status::Downloading));
            let s = DlSpec {
                url: miniatura,
                page_url: String::new(),
                path: ruta_prev,
                cookie: String::new(),
                conexiones: 1,
                ..spec.clone()
            };
            let mut error_prev = String::new();
            for intento in 1..=MAX_RETRIES as u64 {
                si_pausada!();
                match try_http(client, &s, tx).await {
                    Ok(HttpOutcome::Done) => {
                        let _ = tx.send(Ev::Status(spec.id, Status::Done));
                        if !AVISADO[if sitio == kemono::Sitio::Kemono { 0 } else { 1 }].swap(true, Ordering::Relaxed) {
                            let _ = tx.send(Ev::Toast(i18n::kemono_previews(i18n::lang(), sitio.nombre())));
                        }
                        return;
                    }
                    Ok(HttpOutcome::Cancelled) => {
                        let _ = tx.send(Ev::Status(spec.id, Status::Paused));
                        return;
                    }
                    Ok(HttpOutcome::Expired(code)) => {
                        error_prev = format!("HTTP {code}");
                        break;
                    }
                    Err(e) => {
                        error_prev = e.to_string();
                        if intento < MAX_RETRIES as u64 {
                            tokio::time::sleep(Duration::from_millis(1500 * intento)).await;
                        }
                    }
                }
            }
            ultimo_error = format!("{ultimo_error}\n{} {error_prev}", msg_lang("Vista previa:", "Preview:"));
        }
    }

    let _ = tx.send(Ev::ErrorDetail(
        spec.id,
        format!("{ultimo_error}\n\n{}", i18n::t(i18n::lang(), "kemono.error_archivo")),
    ));
    let resumen: String = ultimo_error.lines().next().unwrap_or("").chars().take(60).collect();
    let _ = tx.send(Ev::Status(spec.id, Status::Error(resumen)));
}

/// ¿Entrega ahora mismo el sitio sus archivos originales?
///
/// Se pregunta con UNO solo —el primero que sea imagen— y un byte
/// (`Range: bytes=0-0`), con plazo corto. Lo usa el listado para avisar
/// ANTES de encolar, y su respuesta arma o desarma el disyuntor, así que la
/// cola que venga detrás no tiene que volver a descubrirlo archivo a archivo.
async fn kemono_sondear_originales(client: &reqwest::Client, url: &str) -> bool {
    let Some(sitio) = kemono::sitio_de_archivo(url) else { return true };
    // Tres respuestas posibles, no dos. `None` = la respuesta habla de ESE
    // archivo (un 404, un 403), no del servidor, y no toca el disyuntor: un
    // primer archivo borrado del nodo armaba diez minutos de vistas previas
    // para todo el sitio, y con la opción apagada, diez minutos de errores
    // sin intentar siquiera el original.
    let prueba = async {
        let r = match cliente_sin_redireccion()
            .get(url)
            .header(reqwest::header::REFERER, referer_for(url))
            .send()
            .await
        {
            Ok(r) => r,
            Err(_) => return Some(false),
        };
        let estado = r.status();
        if estado.is_server_error() {
            return Some(false);
        }
        if estado.is_client_error() {
            return None;
        }
        let cookie: String = r
            .headers()
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok()?.split(';').next().map(|p| p.trim().to_string()))
            .filter(|p| p.contains('='))
            .collect::<Vec<_>>()
            .join("; ");
        let destino = if estado.is_redirection() {
            let l = r.headers().get(reqwest::header::LOCATION)?.to_str().ok()?.to_string();
            if l.starts_with("http") { l } else { return None }
        } else {
            return Some(true);
        };
        let mut req = client
            .get(&destino)
            .header(reqwest::header::RANGE, "bytes=0-0")
            .header(reqwest::header::REFERER, referer_for(url));
        if !cookie.is_empty() {
            req = req.header(reqwest::header::COOKIE, cookie);
        }
        match req.send().await {
            Err(_) => Some(false),
            Ok(r) if r.status().is_success() => Some(true),
            Ok(r) if r.status().is_server_error() => Some(false),
            Ok(_) => None,
        }
    };
    match tokio::time::timeout(Duration::from_secs(20), prueba).await {
        Ok(Some(true)) => {
            kemono::marcar_originales_vivos(sitio);
            true
        }
        // Timeout del sondeo entero, conexión cortada o 5xx: el servidor.
        Ok(Some(false)) | Err(_) => {
            kemono::marcar_originales_caidos(sitio);
            false
        }
        // Un 4xx de ese archivo: no se sabe nada del resto. Sin aviso.
        Ok(None) => true,
    }
}

/// Rutas de gallery-dl y yt-dlp tal como se detectaron, para quien no tiene
/// los ajustes a mano: los resolutores nativos reciben solo los argumentos de
/// cookies, y la exportación de cookies de Chromium (ver `cookies_por_motor`)
/// necesita saber a qué binario llamar. Mismo razonamiento que `i18n::lang`:
/// hay UN gallery-dl detectado por aplicación, y un global lo describe sin
/// arrastrar dos campos por una docena de firmas.
static MOTORES: std::sync::Mutex<(Option<String>, Option<String>)> = std::sync::Mutex::new((None, None));

/// El navegador del que leer cookies, o vacío si la casilla está apagada.
fn navegador_cookies(s: &Settings) -> String {
    if s.use_browser_cookies {
        s.cookies_browser.trim().to_string()
    } else {
        String::new()
    }
}

/// Especificación de navegador para gallery-dl, ACOTADA A UN DOMINIO.
///
/// Su sintaxis es `BROWSER[/DOMAIN][+KEYRING][:PROFILE][::CONTAINER]`, con el
/// dominio justo detrás del nombre. Acotar importa: lo que se exporta a
/// disco un momento son las cookies de ESE sitio, no la sesión entera del
/// navegador. Un punto delante hace que entren también los subdominios
/// (`www.patreon.com`), que es como el navegador las guarda.
fn spec_navegador_galdl(nav: &str, dominio: &str) -> String {
    let dom = format!("/.{}", dominio.trim_start_matches('.'));
    match nav.find(['+', ':', '/']) {
        // Ya trae dominio: se respeta lo que puso el usuario.
        Some(i) if nav.as_bytes()[i] == b'/' => nav.to_string(),
        Some(i) => format!("{}{dom}{}", &nav[..i], &nav[i..]),
        None => format!("{nav}{dom}"),
    }
}

/// Cookies de un navegador CHROMIUM para un dominio, sacadas a través de los
/// motores, que sí saben descifrarlas en Linux y macOS.
///
/// EL PROBLEMA QUE RESUELVE. Los motores nativos —Patreon por su API, V2PH—
/// hacen sus propias peticiones y hasta ahora solo sabían leer Firefox, cuya
/// base no está cifrada. Chromium cifra el valor de cada cookie con una clave
/// que en Linux guarda GNOME Keyring o KWallet y en macOS el Llavero. Eso ya
/// lo hacen gallery-dl y yt-dlp (`cookies.py` en los dos, el uno portado del
/// otro), y reimplementarlo aquí serían tres almacenes de claves y D-Bus por
/// ahorrar un proceso. Así que se les pide a ellos.
///
/// CÓMO. gallery-dl tiene `--cookies-export FILE`, que al terminar un trabajo
/// vuelca el tarro de la sesión en formato Netscape, y `--cookies-from-browser
/// chrome/.dominio`, que carga del navegador SOLO ese dominio. El «trabajo» es
/// `SESION_URL_FICTICIA`, un enlace directo en un dominio que no existe, con
/// `--no-download`: no sale ninguna petición, y lo único que ocurre es cargar
/// las cookies y escribirlas. Si eso no da nada, yt-dlp con
/// `--cookies-from-browser --cookies FILE --simulate` hace lo mismo, sin
/// filtro de dominio; se filtra aquí al leer, y por eso la carpeta temporal
/// es privada (0700 en Linux y macOS).
///
/// El archivo vive lo que dura la lectura y luego se borra; lo que se guarda
/// es la cabecera `Cookie` en memoria, media hora, para que en macOS el
/// permiso del Llavero —que `security` pide por cada proceso— no salte en
/// cada página. Un fallo se recuerda dos minutos por el mismo motivo.
///
/// QUÉ ESTÁ PROBADO Y QUÉ NO. Probado, con gallery-dl 1.32.17 y yt-dlp
/// 2026.10.21 y un `cookies.txt` de entrada: los dos escriben el archivo de
/// salida con estos mismos argumentos. Esa prueba destapó que la URL
/// ficticia original la reclamaba el extractor de Patreon y no exportaba nada
/// (ver `SESION_URL_FICTICIA`). Sin probar: la lectura del NAVEGADOR en sí,
/// porque donde se escribió esto no hay navegador ni llavero; esa parte es
/// código de gallery-dl y yt-dlp, no de aquí. Si falla, el listador cae a
/// «sin sesión» como antes, nunca a un error nuevo.
async fn cookies_por_motor(nav: &str, dominio: &str) -> Option<String> {
    /// Por clave `navegador|dominio`: cuándo se obtuvo y qué (o nada).
    type Cache = std::collections::HashMap<String, (Instant, Option<String>)>;
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Cache>> = std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(Cache::new()));
    let clave = format!("{nav}|{dominio}");
    let en_cache = || -> Option<Option<String>> {
        let (cuando, valor) = cache.lock().ok()?.get(&clave).cloned()?;
        let vigente = if valor.is_some() { 30 * 60 } else { 2 * 60 };
        (cuando.elapsed().as_secs() < vigente).then_some(valor)
    };
    if let Some(v) = en_cache() {
        return v;
    }
    // UNA CONSULTA A LA VEZ POR CLAVE. Tres filas de Patreon que caducan a la
    // vez lanzaban tres gallery-dl contra el MISMO archivo temporal: uno lo
    // leía y lo borraba, otro borraba el del tercero antes de que lo leyera,
    // y un «sin sesión» podía quedarse dos minutos en caché, con los posts de
    // pago resolviéndose como bloqueados. Esperando aquí, el segundo y el
    // tercero se encuentran la respuesta del primero ya en caché. En macOS
    // ahorra además dos avisos del Llavero.
    type Cerrojos = std::collections::HashMap<String, Arc<tokio::sync::Mutex<()>>>;
    static CERROJOS: std::sync::OnceLock<std::sync::Mutex<Cerrojos>> = std::sync::OnceLock::new();
    let cerrojo = CERROJOS
        .get_or_init(|| std::sync::Mutex::new(Cerrojos::new()))
        .lock()
        .map(|mut m| m.entry(clave.clone()).or_default().clone())
        .unwrap_or_else(|_| Arc::new(tokio::sync::Mutex::new(())));
    let _turno = cerrojo.lock().await;
    if let Some(v) = en_cache() {
        return v;
    }

    let (galdl, ytdlp) = MOTORES.lock().map(|m| m.clone()).unwrap_or((None, None));
    let dir = ytdlp_dir().join("sesion-tmp");
    let _ = tokio::fs::create_dir_all(&dir).await;
    // yt-dlp vuelca TODO el tarro del navegador, un instante, antes de que se
    // filtre y se borre. Que nadie más del sistema pueda leerlo entretanto.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).await;
    }
    // Nombre propio por llamada, por si dos claves distintas coinciden en el
    // mismo dominio (dos navegadores): el cerrojo es por clave, no por archivo.
    static SECUENCIA: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SECUENCIA.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!("{}-{}-{n}.txt", dominio.trim_start_matches('.'), std::process::id()));
    let tmp_s = tmp.to_string_lossy().into_owned();
    let dir_s = dir.to_string_lossy().into_owned();

    async fn ejecutar(programa: &str, args: &[String]) {
        let mut cmd = tokio::process::Command::new(programa);
        utf8_env(&mut cmd);
        cmd.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null()).kill_on_drop(true);
        #[cfg(windows)]
        {
            cmd.creation_flags(0x0800_0000);
        }
        if let Ok(hijo) = cmd.spawn() {
            // Dos minutos: en macOS el Llavero puede estar esperando a que el
            // usuario pulse «Permitir».
            let _ = tokio::time::timeout(Duration::from_secs(120), hijo.wait_with_output()).await;
        }
    }
    async fn leer(tmp: &PathBuf, dominio: &str) -> Option<String> {
        let txt = tokio::fs::read_to_string(tmp).await.ok()?;
        let _ = tokio::fs::remove_file(tmp).await;
        v2ph::cookie_header_de(&txt, dominio).filter(|h| !h.trim().is_empty())
    }

    let mut resultado = None;
    if let Some(g) = &galdl {
        let args = vec![
            "--cookies-from-browser".to_string(),
            spec_navegador_galdl(nav, dominio),
            "--cookies-export".into(),
            tmp_s.clone(),
            "--no-download".into(),
            "-q".into(),
            "-D".into(),
            dir_s.clone(),
            "--".into(),
            SESION_URL_FICTICIA.to_string(),
        ];
        ejecutar(g, &args).await;
        resultado = leer(&tmp, dominio).await;
    }
    if resultado.is_none() {
        if let Some(y) = &ytdlp {
            let args = vec![
                "--cookies-from-browser".to_string(),
                nav.to_string(),
                "--cookies".into(),
                tmp_s.clone(),
                "--simulate".into(),
                "--quiet".into(),
                "--no-warnings".into(),
                "--ignore-errors".into(),
                "--".into(),
                SESION_URL_FICTICIA.to_string(),
            ];
            ejecutar(y, &args).await;
            resultado = leer(&tmp, dominio).await;
        }
    }
    let _ = tokio::fs::remove_file(&tmp).await;
    if let Ok(mut c) = cache.lock() {
        c.insert(clave, (Instant::now(), resultado.clone()));
    }
    resultado
}

/// URL que se le da a gallery-dl y a yt-dlp cuando solo se quiere que
/// carguen las cookies del navegador y las vuelquen a un archivo.
///
/// NO PUEDE SER DEL SITIO, y esto ya falló una vez. Se usaba
/// `https://patreon.com/todo-downloader-sesion.png`, pensando que la
/// atendería el extractor genérico de enlaces directos. No: la reclama el
/// extractor de PATREON —su patrón de creador acepta `patreon.com/<lo que
/// sea>`—, que intenta abrir esa «página de creador», choca con el desafío
/// de Cloudflare y termina con error SIN exportar nada. Comprobado con
/// gallery-dl 1.32.17: `ChallengeError … exit=8`, y ningún archivo.
///
/// `.invalid` es un dominio reservado (RFC 2606) que nunca resuelve, así que
/// ningún extractor lo reclama y no sale ni una petición a ningún sitio. Las
/// cookies se acotan al dominio por la especificación del navegador
/// (`chrome/.patreon.com`), no por la URL. Comprobado con las dos
/// herramientas: gallery-dl con `--no-download` sale con 0 y escribe el
/// archivo; yt-dlp falla al resolver, sale con 1, y aun así lo reescribe.
const SESION_URL_FICTICIA: &str = "https://todo-downloader.invalid/sesion.png";

/// Cabecera `Cookie` de un dominio para un motor NATIVO, por el camino que el
/// usuario tenga configurado, en este orden:
///
/// 1. `--cookies <archivo>`: el cookies.txt, que es una elección explícita.
/// 2. `--cookies-from-browser firefox`: la base de Firefox, leída aquí mismo.
/// 3. `--cookies-from-browser <chromium>`: exportadas por gallery-dl o yt-dlp
///    (ver `cookies_por_motor`). En Windows, Chrome 127+ las cifra con
///    App-Bound Encryption y esto no puede funcionar; se intenta igual porque
///    cuesta un proceso y hay navegadores que aún no lo aplican.
///
/// `None` = sin sesión. Los que llaman siguen sin ella, como siempre hicieron.
async fn sesion_nativa(dominio: &str, cookies: &[String]) -> Option<String> {
    if let Some(i) = cookies.iter().position(|a| a == "--cookies") {
        let ruta = cookies.get(i + 1)?;
        let txt = tokio::fs::read_to_string(ruta).await.ok()?;
        return v2ph::cookie_header_de(&txt, dominio);
    }
    let i = cookies.iter().position(|a| a == "--cookies-from-browser")?;
    let nav = cookies.get(i + 1)?.trim().to_string();
    if nav.is_empty() {
        return None;
    }
    if nav.to_ascii_lowercase().starts_with("firefox") {
        let dominio = dominio.to_string();
        return tokio::task::spawn_blocking(move || {
            crate::cookies::firefox_cookie_header_diag(&dominio).cookie
        })
        .await
        .ok()
        .flatten();
    }
    cookies_por_motor(&nav, dominio).await
}

fn cookie_args(s: &Settings) -> Vec<String> {
    if !s.cookies_file.trim().is_empty() {
        vec!["--cookies".into(), s.cookies_file.trim().to_string()]
    } else if s.use_browser_cookies {
        vec!["--cookies-from-browser".into(), s.cookies_browser.clone()]
    } else {
        Vec::new()
    }
}

/// Detecta fallos de acceso a las cookies del navegador en Windows:
///  - DB bloqueada porque el navegador está abierto
///  - App-Bound Encryption de Chrome 127+ (DPAPI ya no puede descifrar)
///  - permisos insuficientes
fn is_cookie_error(msg: &str) -> bool {
    let m = msg.to_ascii_lowercase();
    m.contains("dpapi")
        || m.contains("failed to decrypt")
        || m.contains("cookie database")
        || (m.contains("could not copy") && m.contains("cookie"))
        || (m.contains("permission denied") && m.contains("cookie"))
        || (m.contains("cookies") && m.contains("decrypt"))
}

/// Host de una URL, en minúsculas, sin userinfo ni puerto.
/// `None` si no es una URL absoluta (sin esquema) o no tiene host.
fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit('@').next()?; // descarta usuario:clave@
    let host = host.split(':').next()?; // descarta :puerto
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

/// ¿`host` es exactamente `suffix` o un subdominio suyo?
///
/// Comparación estructural, no por subcadena. Con `contains()`,
/// «weibo.com.atacante.net» pasaba por ser weibo.com, y «passport.weibo.com»
/// era indistinguible de «weibo.com» — que es justo lo que rompía el routing.
fn host_matches(host: &str, suffix: &str) -> bool {
    host == suffix || host.ends_with(&format!(".{suffix}"))
}

/// ¿Este sitio necesita cookies desde el PRIMER intento?
///
/// YouTube **no**, y es importante: en cuanto yt-dlp encuentra cookies de
/// cuenta de YouTube cambia al cliente `web_creator`, que exige un PO Token
/// ligado al ID del vídeo. Sin proveedor de PO Token se descartan TODOS los
/// formatos y la descarga muere con «Requested format is not available»
/// aunque el vídeo sea público (yt-dlp#16569). El contenido público se baja
/// sin problema sin cookies.
///
/// Instagram, Weibo y las redes sociales **sí**: sin sesión devuelven 401 o
/// una página de login antes de listar nada, así que empezar sin cookies solo
/// gasta una petición.
///
/// Para todo lo demás se empieza sin cookies y se escala solo si el error lo
/// pide (ver `needs_auth_error`): menos exposición de las cookies del usuario
/// a sitios que no las necesitan.
fn needs_cookies_upfront(url: &str) -> bool {
    const AUTH_FIRST: &[&str] = &[
        "instagram.com",
        "weibo.com",
        "weibo.cn",
        "facebook.com",
        "twitter.com",
        "x.com",
        // Douyin rechaza al extractor de yt-dlp sin cookies con «Fresh cookies
        // (not necessarily logged in) are needed». No pide cuenta: pide una
        // sesión de visitante. La propia vista Perfil ya lo avisaba —«necesario
        // para Douyin»— pero esta política no se había enterado, así que el
        // primer intento salía a pelo y fallaba siempre.
        "douyin.com",
        // Fanbox exige la cookie `FANBOXSESSID`: sin ella su extractor avisa y
        // devuelve poco o nada, y el síntoma sería «este artista no tiene nada».
        "fanbox.cc",
        // Patreon: sin la cookie `session_id` solo se ven los posts públicos.
        // El extractor avisa, pero el resultado que llegaría a la interfaz
        // sería una lista corta o vacía, y el usuario leería «este creador no
        // tiene nada» en vez de «te falta la sesión». Un fallo mudo más, y de
        // los que ya han costado caro en este proyecto.
        "patreon.com",
    ];
    let Some(host) = host_of(url) else { return false };
    AUTH_FIRST.iter().any(|s| host_matches(&host, s))
}

/// ¿El error indica que hace falta autenticarse DE VERDAD?
///
/// Distinto de `is_cookie_error`, que detecta cookies ilegibles. Este decide
/// si merece la pena reintentar *añadiendo* cookies: login, vídeo privado,
/// restricción de edad, contenido solo para miembros.
fn needs_auth_error(msg: &str) -> bool {
    let m = msg.to_ascii_lowercase();
    m.contains("login required")
        || m.contains("sign in to confirm")
        || m.contains("this video is private")
        || m.contains("private video")
        || m.contains("members-only")
        || m.contains("join this channel")
        || m.contains("age-restricted")
        || m.contains("confirm your age")
        || m.contains("account associated with this")
        || m.contains("http error 401")
        || m.contains("http error 403")
        // La pista que yt-dlp añade a TODO error de «hace falta cuenta», sea
        // del sitio que sea (`raise_login_required`): NicoNico, Bilibili…
        // Ninguna de las frases de arriba la cubría, así que esos vídeos no
        // llegaban a reintentarse con las cookies configuradas.
        || m.contains("how-do-i-pass-cookies-to-yt-dlp")
        // Douyin. No dice «login», dice que la sesión de visitante caducó, así
        // que ninguna de las frases de arriba lo pillaba y la descarga moría
        // sin llegar a reintentar con las cookies que el usuario ya tenía
        // configuradas.
        || m.contains("fresh cookies")
}

/// Autor de la carpeta para lo que se encola desde la rejilla: el MÁS
/// FRECUENTE entre las fichas, no el primero.
///
/// Todo lo que se encola de una vez va a una sola carpeta, y antes mandaba la
/// primera ficha con autor. En Weibo el listado trae los reenvíos con su autor
/// ORIGINAL (`retweets=original`), igual que X trae los retuits: si el perfil
/// empezaba por un reenvío, el perfil entero acababa en la carpeta de otra
/// persona. El dueño del perfil es, con diferencia, quien más fichas tiene.
/// En empate gana el que apareció antes, que es lo que se hacía.
fn autor_mayoritario<'a>(autores: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut cuenta: Vec<(&str, usize)> = Vec::new();
    for a in autores.filter(|a| !a.is_empty()) {
        match cuenta.iter_mut().find(|(b, _)| *b == a) {
            Some((_, n)) => *n += 1,
            None => cuenta.push((a, 1)),
        }
    }
    // `max_by_key` devuelve el ÚLTIMO de los empatados; recorrer al revés
    // hace que gane el primero.
    cuenta.into_iter().rev().max_by_key(|(_, n)| *n).map(|(a, _)| a.to_string())
}

/// Nombre del autor/perfil deducido de la propia URL.
///
/// Hasta ahora el autor solo lo aportaban la vista Perfil y el capturador del
/// navegador. Pegar un perfil de Instagram en Descargas dejaba el autor vacío
/// y, aunque «Crear subcarpeta por autor» estuviese activado, todo caía suelto
/// en la raíz de la carpeta de descargas mezclado con lo demás.
///
/// Devuelve cadena vacía cuando la URL no identifica a un autor. Es preferible
/// no crear carpeta a inventarse una con un trozo cualquiera de la ruta.
fn author_from_url(url: &str) -> String {
    let Some(host) = host_of(url) else { return String::new() };

    let path = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let path = path.split(['?', '#']).next().unwrap_or("");
    let segs: Vec<&str> = path.split('/').skip(1).filter(|s| !s.is_empty()).collect();
    let first = segs.first().copied().unwrap_or("");

    /// Segmentos que son secciones del sitio, no perfiles.
    const NOT_PROFILES: &[&str] = &[
        "p", "tv", "reel", "reels", "stories", "explore", "accounts", "direct",
        "status", "i", "home", "search", "hashtag", "watch", "shorts", "channel",
        "video", "photo", "note", "u", "tag", "pin", "media", "about", "help",
    ];

    /// Valida que el segmento parezca un nombre de usuario y no basura.
    fn as_user(seg: &str) -> String {
        let s = seg.trim_start_matches('@');
        let plausible = !s.is_empty()
            && s.len() <= 40
            && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
        if plausible && !NOT_PROFILES.contains(&s.to_ascii_lowercase().as_str()) {
            s.to_string()
        } else {
            String::new()
        }
    }

    // Weibo identifica al autor con un número: weibo.com/u/1234567.
    // Se prefija para que la carpeta no sea un número suelto sin contexto.
    //
    // Un post lleva el mismo número delante: `weibo.com/1234567/QvRHJ0FYJ`,
    // como `x.com/alguien/status/1` en X. Antes caía en la raíz mientras el
    // perfil del mismo autor iba a su carpeta.
    if host_matches(&host, "weibo.com") || host_matches(&host, "weibo.cn") {
        let id = match first {
            "u" | "profile" => segs.get(1).copied().unwrap_or(""),
            _ => first,
        };
        if id.len() >= 5 && id.bytes().all(|b| b.is_ascii_digit()) {
            return format!("weibo_{id}");
        }
        return String::new();
    }

    // TikTok, Douyin y YouTube marcan el perfil con @: exigirlo evita tomar
    // «watch» o «video» por un nombre de usuario.
    if host_matches(&host, "tiktok.com")
        || host_matches(&host, "douyin.com")
        || host_matches(&host, "youtube.com")
    {
        return if first.starts_with('@') { as_user(first) } else { String::new() };
    }

    // Sitios donde el primer segmento de la ruta es el perfil
    const FIRST_SEG_IS_USER: &[&str] = &[
        "instagram.com", "twitter.com", "x.com", "tumblr.com",
        "deviantart.com", "artstation.com",
    ];
    let pinterest = host == "pinterest.com"
        || host.starts_with("pinterest.")
        || host.contains(".pinterest.");
    if pinterest || FIRST_SEG_IS_USER.iter().any(|s| host_matches(&host, s)) {
        return as_user(first);
    }

    String::new()
}

fn dirs_download() -> PathBuf {
    if let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        PathBuf::from(home).join("Downloads")
    } else {
        PathBuf::from(".")
    }
}

/// «foto.jpg» → «foto (2).jpg». El primero se queda como está.
fn numerado(nombre: &str, n: usize) -> String {
    match nombre.rsplit_once('.') {
        _ if n < 2 => nombre.to_string(),
        Some((t, e)) if !t.is_empty() => format!("{t} ({n}).{e}"),
        _ => format!("{nombre} ({n})"),
    }
}

/// Saneado de un nombre de archivo que CONSERVA su extensión. `sanitize`
/// recorta por el final, y un nombre largo perdía el `.gguf`: un modelo sin su
/// extensión no lo reconoce quien lo carga.
fn sanitize_conservando_ext(nombre: &str, max: usize) -> String {
    match nombre.rsplit_once('.') {
        // Con alguna letra: «¿Qué es esto...?» no tiene extensión.
        Some((tronco, ext)) if !tronco.trim().is_empty() && (1..=12).contains(&ext.len()) && ext.contains(char::is_alphanumeric) => {
            let ext = sanitize(ext, 12);
            let tronco = sanitize(tronco, max.saturating_sub(ext.chars().count() + 1).max(1));
            format!("{tronco}.{ext}")
        }
        _ => sanitize(nombre, max),
    }
}

/// El nombre que trae el propio enlace —el último tramo de la ruta,
/// descodificado—, cuando lo es: con extensión, y no la de un script de
/// servidor (`download.php?id=…` no se llama así). `None` para las rutas de
/// CDN que no son un nombre (`…/oQx3…/`, `…/media/GbX1?format=jpg`), que
/// siguen con su hash corto.
fn nombre_de_url(url: &str) -> Option<String> {
    const SCRIPTS: &[&str] = &["php", "asp", "aspx", "jsp", "cgi", "html", "htm", "shtml", "do", "action"];
    let sin_esquema = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let camino = sin_esquema.split_once('/').map(|(_, c)| c).unwrap_or("");
    let ultimo = camino.split(['?', '#']).next().unwrap_or("").rsplit('/').next().unwrap_or("");
    let nombre = hf::descodificar(ultimo);
    let (tronco, ext) = nombre.rsplit_once('.')?;
    if tronco.trim().is_empty()
        || !(1..=12).contains(&ext.len())
        || !ext.chars().all(|c| c.is_ascii_alphanumeric())
        || SCRIPTS.contains(&ext.to_ascii_lowercase().as_str())
    {
        return None;
    }
    Some(sanitize_conservando_ext(&nombre, 150))
}

/// `nombre` si está libre; si no, `nombre (2).ext`, `(3)`…, como un navegador.
fn numerar(nombre: &str, ocupado: impl Fn(&str) -> bool) -> String {
    if !ocupado(nombre) {
        return nombre.to_string();
    }
    let (tronco, ext) = match nombre.rsplit_once('.') {
        Some((t, e)) if !t.is_empty() => (t, format!(".{e}")),
        _ => (nombre, String::new()),
    };
    (2..10_000)
        .map(|n| format!("{tronco} ({n}){ext}"))
        .find(|c| !ocupado(c))
        .unwrap_or_else(|| nombre.to_string())
}

fn sanitize(name: &str, maxlen: usize) -> String {
    // Los que no admite Windows, los de control, y los que dan la vuelta al
    // texto: con uno, «foto…gpj.exe» se lee «fotoexe.jpg».
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r#"[<>:"/\\|?*\p{Cc}\u{200e}\u{200f}\u{202a}-\u{202e}\u{2066}-\u{2069}]"#).unwrap());
    let s = re.replace_all(name, "").trim().to_string();
    // El disco no admite más de 255 por nombre, y no cuenta letras: bytes, o en
    // Windows medias palabras. El resto es para «(2)», la extensión y `.part`.
    let mut cabe = 220;
    let s: String = s
        .chars()
        .take(maxlen)
        .take_while(|c| {
            let n = if cfg!(windows) { c.len_utf16() } else { c.len_utf8() };
            let entra = cabe >= n;
            cabe -= n.min(cabe);
            entra
        })
        .collect();
    let s = s.trim_end_matches(['.', ' ']).to_string();
    if s.is_empty() {
        return "video".into();
    }
    // Nombres de dispositivo reservados en Windows (CON, NUL, COM1…)
    const RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM1", "COM2", "COM3", "COM4", "COM5",
        "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4",
        "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    // Para Windows, «COM¹» y «CON .txt» también lo son.
    let stem = s.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase().replace('¹', "1").replace('²', "2").replace('³', "3");
    if RESERVED.contains(&stem.as_str()) {
        format!("_{s}")
    } else {
        s
    }
}

fn fmt_size(b: f64) -> String {
    let mut b = b;
    for unit in ["B", "KB", "MB", "GB"] {
        if b < 1024.0 || unit == "GB" {
            return format!("{b:.1} {unit}");
        }
        b /= 1024.0;
    }
    unreachable!()
}

/// Tiempo restante en formato compacto (12s, 4m, 1h 20m, 2d)
fn fmt_eta(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "—".into();
    }
    let s = secs as u64;
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m", s / 60)
    } else if s < 86_400 {
        format!("{}h {}m", s / 3600, (s % 3600) / 60)
    } else {
        format!("{}d {}h", s / 86_400, (s % 86_400) / 3600)
    }
}

// ============================= App =============================

struct App {
    rows: Vec<Row>,
    /// La cola en disco. `None` = no se ha podido abrir; `cola_aviso` dice por qué.
    cola: Option<cola::Cola>,
    /// Aviso fijo sobre la tabla de Descargas. Vacío = todo bien.
    cola_aviso: String,
    /// Cuándo toca mirar otra vez si hay algo que guardar.
    cola_siguiente: Instant,
    /// Cuántas filas había y cuál era la última al guardar: si cambia, se
    /// guarda ya, sin esperar.
    cola_forma: (usize, u64),
    /// Filas que siguen solas al abrir. Ver `seguir_cola`.
    cola_por_seguir: std::collections::HashSet<u64>,
    /// Motores cuya comprobación inicial ya ha contestado, un bit cada uno.
    motores_vistos: u8,
    arranque: Instant,
    next_id: u64,
    settings: Settings,
    rt: tokio::runtime::Runtime,
    tx: UnboundedSender<Ev>,
    rx: UnboundedReceiver<Ev>,
    control: control_ui::Control,
    llavero: llavero::Llavero,
    logo: icono::Logo,
    historial: control::Historial,
    client: reqwest::Client,
    clip_enabled: Arc<AtomicBool>,
    grab_any_flag: Arc<AtomicBool>,
    /// Último error del buscador de boorus, tal cual lo dijo gallery-dl.
    /// Persistente a propósito: ver el comentario de `Ev::BooruError`.
    booru_error: String,
    /// Registro de un reintento con `-v`, cuando el usuario lo pide.
    ///
    /// POR QUÉ EXISTE. Un fallo que dice «no respondió en 45 s» y nada más es
    /// el peor diagnóstico posible: no distingue un sitio caído de una
    /// credencial mal puesta, de un cortafuegos que acepta la conexión y no
    /// contesta. `gallery-dl -v` registra cada petición y cada respuesta, y
    /// con eso la diferencia se ve en una línea.
    galdl_verbose: String,
    galdl_verbose_corriendo: bool,
    /// Cuántas miniaturas fallaron y por qué la primera.
    ///
    /// Se guarda solo el primer motivo: cuarenta fallos del mismo CDN son un
    /// fallo, no cuarenta, y repetirlo cuarenta veces esconde el dato.
    booru_thumb_fallos: (u32, String),
    /// Corta la búsqueda en curso. Como en la exploración de perfiles, subir el
    /// epoch solo descarta el resultado: el proceso seguiría pidiendo páginas a
    /// un sitio que ya no interesa, y con un ritmo de 1,5 s eso son minutos.
    booru_cancel: Arc<AtomicBool>,
    recv_enabled: Arc<AtomicBool>,
    /// Por qué el receptor NO está escuchando, si es que no lo está. `None` es
    /// «el puerto está abierto». Se guarda para poder decirlo en la interfaz en
    /// vez de afirmar que escucha porque la casilla esté marcada.
    recv_error: Option<String>,
    capture_site: usize, // índice en `App::CAPTURA`
    ytdlp_ok: Option<bool>,
    ytdlp_cmd: Option<String>,
    ytdlp_installing: bool,
    ytdlp_progress: f32,
    galdl_cmd: Option<String>,
    /// Días desde que se descargó el gallery-dl integrado; `None` si es el del
    /// sistema o no se puede saber. Instagram cambia su API cada pocas
    /// semanas, así que un binario viejo es la primera sospecha.
    galdl_edad_dias: Option<u64>,
    /// Versión del gallery-dl en uso, y la última publicada. Instagram cambia
    /// su API cada pocas semanas: saber si se va por detrás es lo primero que
    /// hay que mirar cuando falla.
    galdl_version: Option<String>,
    galdl_ultima: Option<String>,
    /// Ya se preguntó a GitHub en esta sesión. Se pregunta UNA vez, y solo
    /// cuando hace falta (Ajustes abierto, o Instagram vacío): la aplicación
    /// no hace peticiones que nadie le ha pedido al arrancar.
    galdl_ultima_pedida: bool,
    galdl_installing: bool,
    galdl_progress: f32,
    ffmpeg_cmd: Option<String>,
    ffmpeg_installing: bool,
    ffmpeg_progress: f32,
    cyberdrop_cmd: Option<String>,
    cyberdrop_installing: bool,
    cyberdrop_progress: f32,
    profile_url: String,
    profile_want_videos: bool,
    /// Portadas del análisis de perfil, por índice en `profile_entries`
    profile_thumbs: std::collections::HashMap<usize, egui::TextureHandle>,
    profile_pending: std::collections::HashSet<usize>,
    profile_failed: std::collections::HashSet<usize>,
    profile_want_images: bool,
    profile_analyzing: bool,
    profile_entries: Vec<ProfileEntry>,
    view: View,
    /// Ventana «Añadir enlaces». `None` = cerrada.
    anadir: Option<anadir::Ventana>,
    /// Lo elegido en esa ventana, mientras se dan de alta sus enlaces.
    alta: Option<anadir::Alta>,
    /// Consulta de calidades en curso (ver `Ev::Calidades`).
    consulta_num: u64,
    nubes: Arc<Vec<nube::Nube>>,
    /// Cómo ha ido la última prueba del proxy (`None`: en curso o sin hacer).
    proxy_probando: bool,
    proxy_dice: Option<Result<String, String>>,
    js: Option<motor_js::Motor>,
    js_installing: bool,
    js_progress: f32,
    search: String,
    toast: String,
    toast_until: Option<Instant>,
    /// Texturas de miniatura ya subidas a la GPU, por id de fila
    thumbs: std::collections::HashMap<u64, egui::TextureHandle>,
    /// Ids con descarga de miniatura en curso (o fallida: no se reintenta)
    thumbs_pending: std::collections::HashSet<u64>,
    /// Las que no se han podido traer, para no pedirlas en cada fotograma.
    thumbs_malas: std::collections::HashSet<u64>,
    // ---- BitTorrent ----
    torrent_client: Option<Arc<torrents::Client>>,
    /// La sesión se crea UNA vez aunque la pidan dos a la vez: la que recupera
    /// los torrents al abrir y un magnet que llegue mientras tanto.
    torrent_sesion: torrents_ui::Sesion,
    torrents: Vec<torrents::Handle>,
    next_torrent_id: u64,
    torrent_ui: torrents_ui::Estado,
    emule: emule_ui::Estado,
    disco: disco_ui::Estado,
    /// Si los magnet son nuestros, y cuándo se miró: en Windows es arrancar
    /// `reg.exe`, y Ajustes lo hacía en cada fotograma.
    magnet: Option<(Instant, bool)>,
    /// Ancla del desplazamiento automático con el botón central del ratón
    autoscroll: Option<egui::Pos2>,
    /// Textura del fondo personalizado y ruta con la que se cargó
    bg_texture: Option<Fondo>,
    /// Dónde se ha pintado en este fotograma, para que el cristal de encima
    /// enseñe justo el trozo que tapa.
    bg_rect: egui::Rect,
    bg_loaded_from: String,
    /// Imagen original en memoria: permite re-difuminar sin releer del disco
    bg_source: Option<image::DynamicImage>,
    /// Marca que hay que regenerar la textura (cambió la ruta o el desenfoque)
    bg_dirty: bool,
    // ---- Pase de diapositivas ----
    /// Rutas indexadas. Se guardan RUTAS, no imágenes: diez mil texturas serían
    /// gigabytes; diez mil rutas son unos cientos de kilobytes.
    bg_lista: Vec<PathBuf>,
    /// Posición actual dentro de `bg_lista`.
    bg_indice: usize,
    /// Cuándo toca el siguiente cambio.
    bg_cambio: Option<Instant>,
    /// La imagen que SALE durante el fundido.
    bg_saliente: Option<Fondo>,
    /// Avance del fundido, 0.0 → 1.0. Fuera del fundido vale 1.0.
    bg_mezcla: f32,
    /// Hay una exploración de carpetas en marcha.
    bg_escaneando: bool,
    /// Descarta los resultados de una exploración que ya no interesa.
    bg_escaneo_epoch: u64,
    /// Firma de los ajustes con los que se indexó, para no reexplorar en vano.
    bg_firma: String,
    // ---- Animación de la pestaña de apoyo ----
    /// Fotogramas del GIF elegido: (textura, duración en segundos)
    tip_frames: Vec<(egui::TextureHandle, f32)>,
    /// Instante en que empezó la animación, para saber qué fotograma toca
    tip_started: Option<Instant>,
    /// Se pone al entrar en la pestaña: fuerza elegir otro GIF al azar
    tip_reload: bool,
    // ---- Kemono / Coomer ----
    /// Sitio elegido en la pestaña: índice en `kemono::Sitio::ALL`.
    kemono_sitio: usize,
    kemono_busqueda: String,
    /// Clave de servicio por la que filtrar («patreon»), o vacío para todos.
    kemono_servicio: String,
    /// Texto y etiqueta con los que filtrar las publicaciones del creador que
    /// se abra: viajan en la URL (`?q=` y `?tag=`) y la API los aplica.
    kemono_q: String,
    kemono_tag: String,
    /// Listas de creadores ya descargadas, una por sitio.
    kemono_creadores: std::collections::HashMap<kemono::Sitio, Arc<Vec<kemono::Creador>>>,
    kemono_cargando: bool,
    kemono_error: String,
    kemono_resultados: Vec<kemono::Creador>,
    kemono_epoch: u64,
    // ---- Booru Browser ----
    booru_site: usize,
    booru_tags: String,
    /// Estado de la `cf_clearance` del booru elegido, con memoria.
    ///
    /// `(ruta del cookies.txt, dominio, estado, cuándo se miró)`. Mirarlo
    /// exige LEER el archivo, y esto se pinta sesenta veces por segundo: sin
    /// recordarlo, abrir la pestaña Booru sería leer un archivo de cookies en
    /// bucle. Se vuelve a mirar al cambiar de sitio o de archivo, y si no,
    /// cada pocos segundos —que es lo que tarda alguien en reexportarlo.
    booru_cf: Option<(String, String, Option<v2ph::Clearance>, std::time::Instant)>,
    booru_page: u32,
    /// Generación de la búsqueda en curso. Una respuesta con un número
    /// distinto llega de una búsqueda que el usuario ya descartó, y pisarla
    /// mostraría resultados de otro personaje o de otro sitio.
    booru_epoch: u64,
    booru_posts: Vec<booru::Post>,
    /// Explorador de galerías: elementos listados sin descargar
    gallery_items: Vec<gallery::GalleryItem>,
    gallery_page: u32,
    /// Igual que en Booru: descarta listados de un perfil ya abandonado
    gallery_epoch: u64,
    /// Filtro PROPIO de la rejilla de galerías. Separado del de TikTok a
    /// propósito: son dos flujos distintos y compartir el estado hacía que
    /// tocar uno cambiara el otro sin que se viera la relación.
    gallery_want_images: bool,
    gallery_want_videos: bool,
    gallery_loading: bool,
    /// Páginas que quedan por traer solas detrás de la actual
    /// Contraseña tecleada en Ajustes. NO se persiste: solo existe mientras
    /// la ventana está abierta, y se borra en cuanto se usa.
    v2ph_pass: String,
    v2ph_busy: bool,
    gallery_prefetch_left: u32,
    /// Hay una página viajando en segundo plano (no bloquea la rejilla)
    gallery_prefetching: bool,
    /// Bandera de parada de la exploración. Se levanta al pulsar «Detener» o
    /// «Limpiar lista» y llega hasta el proceso de gallery-dl, que se mata.
    ///
    /// POR QUÉ NO BASTA EL EPOCH: el epoch descarta los RESULTADOS, pero el
    /// proceso sigue vivo pidiendo páginas. En Facebook eso son minutos de
    /// peticiones que ya no le importan a nadie, y con la aplicación cerrada
    /// se quedarían huérfanas.
    gallery_cancel: Arc<AtomicBool>,
    /// URL del perfil que se está explorando
    gallery_url: String,
    /// Último motivo de fallo, íntegro y legible en la propia vista
    gallery_error: String,
    gallery_aviso: String,
    /// Por dónde va un perfil de Threads, para «Cargar más» (ver
    /// `threads_recorrer`).
    threads_sigue: Option<Box<ThreadsSigue>>,
    /// Con qué fuentes salió la última búsqueda de artistas.
    art_aviso: String,
    /// Nombres del personaje en chino, para buscarlo en Weibo.
    art_alias: Vec<String>,
    /// ¿Salió la búsqueda con todas sus fuentes?
    ///
    /// Viaja como dato y no se adivina mirando el principio del mensaje: eso
    /// era comparar contra un texto TRADUCIDO, y bastaba con anteponerle una
    /// línea —como hace ahora la traza de la sesión— para que dejara de
    /// acertar. Un color que miente es peor que no tener color.
    art_aviso_ok: bool,
    /// A qué red china llevan los ejemplos en chino.
    art_red: artistas::RedChina,
    /// Hay un listado en flujo recorriendo ahora mismo.
    ///
    /// Se necesita porque el listado ya no llega de golpe: la primera tanda
    /// aparece a los pocos segundos y el extractor sigue trabajando. Sin esta
    /// bandera, esa primera tanda apagaría el indicador de actividad y daría a
    /// entender que ya está todo.
    gallery_flujo: bool,
    /// Texturas de previsualización, por índice en `gallery_items`
    gallery_thumbs: std::collections::HashMap<usize, egui::TextureHandle>,
    /// Índices con petición en vuelo, para no pedir la misma dos veces
    gallery_pending: std::collections::HashSet<usize>,
    gallery_failed: std::collections::HashSet<usize>,
    /// Fotos de E-Hentai de las que ya se ha pedido la resolución.
    gallery_info_pedida: std::collections::HashSet<usize>,
    /// De esas, cuántas no han contestado aún.
    gallery_info_vuelo: usize,
    booru_searching: bool,
    booru_min_w: u32,
    /// Filtro de clasificación: "" = todo, si no la letra del booru (g/s/q/e)
    booru_rating: String,
    // ---- Descubridor de artistas ----
    /// Etiqueta buscada, tal como la escribe el usuario.
    art_tag: String,
    art_lista: Vec<artistas::Artista>,
    art_buscando: bool,
    art_error: String,
    art_epoch: u64,
    /// Corta la cosecha en curso. Como en el resto de la aplicación, subir el
    /// epoch solo descarta el resultado: la bandera para el trabajo de verdad.
    art_cancel: Arc<AtomicBool>,
    /// Página actual y total, para que una espera larga no parezca un cuelgue.
    art_progreso: (u32, u32),
    /// Miniaturas de muestra, por hash de la URL. Se indexan así y no por
    /// posición porque la lista se reordena en cada búsqueda.
    art_thumbs: std::collections::HashMap<u64, egui::TextureHandle>,
    art_pidiendo: std::collections::HashSet<u64>,
    booru_thumbs: std::collections::HashMap<u64, egui::TextureHandle>,
    booru_pending: std::collections::HashSet<u64>,
}

impl App {
    /// Credenciales de API listas para usar, indexadas por DOMINIO.
    ///
    /// La tabla de ajustes va por clave de extractor (`danbooru`) y quien pide
    /// solo conoce el host de la URL (`danbooru.donmai.us`). La traducción
    /// sale de `booru::SITES`, que es la única lista, para que añadir un sitio
    /// no obligue a acordarse de una segunda tabla.
    fn api_boorus(&self) -> std::collections::HashMap<String, (String, String)> {
        booru::SITES
            .iter()
            .filter(|s| s.admite_clave())
            .filter_map(|s| {
                let c = self.settings.cred(s.key);
                c.completo().then(|| {
                    (
                        s.dominio().to_string(),
                        (c.user.trim().to_string(), c.key.trim().to_string()),
                    )
                })
            })
            .collect()
    }

    fn new(cc: &eframe::CreationContext<'_>, cli_link: Option<String>) -> Self {
        let mut settings: Settings = cc
            .storage
            .and_then(|s| eframe::get_value(s, eframe::APP_KEY))
            .unwrap_or_default();

        // El idioma se publica en un global para que los mensajes generados
        // fuera de la interfaz —motores de MEGA y V2PH, resolutores— salgan en
        // el idioma elegido y no en el que se escribió el código.
        i18n::set_lang(settings.lang);

        // Migración de rutas por defecto antiguas (…/TikTok, …/TodoDownloader)
        // a la nueva carpeta genérica "Todo Downloads", solo si nunca se personalizó.
        for legacy in ["TikTok", "TodoDownloader"] {
            if settings.dest == dirs_download().join(legacy).to_string_lossy().as_ref() {
                settings.dest = Settings::default().dest;
                break;
            }
        }

        // Migración de las credenciales globales de booru a la tabla por sitio.
        // Eran de Gelbooru —el único que las pedía— así que ahí van. Se hace
        // una sola vez: si ya hay entrada, lo guardado manda.
        if !settings.booru_user.trim().is_empty() || !settings.booru_key.trim().is_empty() {
            settings
                .booru_creds
                .entry("gelbooru".to_string())
                .or_insert_with(|| BooruCred {
                    user: std::mem::take(&mut settings.booru_user),
                    key: std::mem::take(&mut settings.booru_key),
                });
            // Se vacían pase lo que pase: si la entrada ya existía, estos dos
            // son una copia vieja de un secreto, y un secreto duplicado es un
            // secreto que alguien olvidará borrar.
            settings.booru_user.clear();
            settings.booru_key.clear();
        }

        load_cjk_font(&cc.egui_ctx);
        // La paleta debe estar puesta ANTES de construir el estilo
        if settings.nocturna {
            settings.theme = Theme::Nocturna;
        }
        set_palette(settings.theme);
        apply_theme(&cc.egui_ctx);

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .expect("tokio runtime");

        let (tx, rx) = unbounded_channel::<Ev>();

        settings.proxy_on &= red::normalizar(&settings.proxy_url).is_ok();
        // Los ajustes llevan claves (Hugging Face, boorus, sesión de V2PH, proxy)
        // y se escriben legibles para cualquiera del equipo. En Windows la
        // carpeta ya es solo del usuario.
        #[cfg(unix)]
        if let Some(d) = eframe::storage_dir(ID_AJUSTES) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700));
        }
        red::poner(if settings.proxy_on { red::normalizar(&settings.proxy_url).ok() } else { None });
        let client = construir_cliente(settings.forzar_ipv4);
        red::guardar_general(&client);

        let clip_enabled = Arc::new(AtomicBool::new(settings.clipboard_watch));
        let grab_any_flag = Arc::new(AtomicBool::new(settings.grab_any_url));
        spawn_clipboard_watcher(tx.clone(), clip_enabled.clone(), grab_any_flag.clone());

        // Receptor local (Click'n'Load): recibe los enlaces del script del navegador
        let recv_enabled = Arc::new(AtomicBool::new(settings.receiver_enabled));
        let recv_error = {
            let tx_r = tx.clone();
            receiver::spawn(settings.receiver_port, recv_enabled.clone(), move |r| {
                let _ = tx_r.send(match r {
                    receiver::Recibido::Enlaces(items, destino) => Ev::Received(items, destino),
                    receiver::Recibido::UserAgent(ua) => Ev::DetectedUa(ua),
                    receiver::Recibido::Torrent(ruta) => Ev::ReceivedTorrent(ruta),
                });
            })
            .err()
            .map(|e| e.to_string())
        };
        // Limpieza defensiva: si la app se cerró de golpe durante una búsqueda,
        // el archivo temporal de credenciales pudo quedar huérfano.
        let _ = std::fs::remove_file(ytdlp_dir().join("booru-auth.json"));

        spawn_ytdlp_check(tx.clone());
        spawn_galdl_check(tx.clone());
        spawn_ffmpeg_check(tx.clone());
        spawn_js_check(tx.clone());
        spawn_cyberdrop_check(tx.clone());

        let mut app = Self {
            rows: Vec::new(),
            cola: None,
            cola_aviso: String::new(),
            cola_siguiente: Instant::now(),
            cola_forma: (0, 0),
            cola_por_seguir: std::collections::HashSet::new(),
            motores_vistos: 0,
            arranque: Instant::now(),
            next_id: 0,
            control: control_ui::Control::default(),
            llavero: llavero::Llavero::default(),
            logo: icono::Logo::default(),
            historial: control::Historial::abrir(dir_datos().join("historial.bin")),
            settings,
            rt,
            tx,
            rx,
            client,
            clip_enabled,
            grab_any_flag,
            booru_error: String::new(),
            galdl_verbose: String::new(),
            galdl_verbose_corriendo: false,
            booru_thumb_fallos: (0, String::new()),
            booru_cancel: Arc::new(AtomicBool::new(false)),
            recv_enabled,
            recv_error,
            capture_site: 0,
            ytdlp_ok: None,
            ytdlp_cmd: None,
            ytdlp_installing: false,
            ytdlp_progress: 0.0,
            galdl_cmd: None,
            galdl_installing: false,
            galdl_edad_dias: None,
            galdl_version: None,
            galdl_ultima: None,
            galdl_ultima_pedida: false,
            galdl_progress: 0.0,
            ffmpeg_cmd: None,
            ffmpeg_installing: false,
            ffmpeg_progress: 0.0,
            cyberdrop_cmd: None,
            cyberdrop_installing: false,
            cyberdrop_progress: 0.0,
            profile_url: String::new(),
            profile_want_videos: true,
            profile_thumbs: std::collections::HashMap::new(),
            profile_pending: std::collections::HashSet::new(),
            profile_failed: std::collections::HashSet::new(),
            profile_want_images: true,
            profile_analyzing: false,
            profile_entries: Vec::new(),
            view: View::Downloads,
            anadir: None,
            alta: None,
            consulta_num: 0,
            nubes: Arc::default(),
            proxy_probando: false,
            proxy_dice: None,
            js: None,
            js_installing: false,
            js_progress: 0.0,
            search: String::new(),
            toast: String::new(),
            toast_until: None,
            thumbs: std::collections::HashMap::new(),
            thumbs_pending: std::collections::HashSet::new(),
            thumbs_malas: std::collections::HashSet::new(),
            torrent_client: None,
            torrent_sesion: torrents_ui::Sesion::default(),
            torrents: Vec::new(),
            next_torrent_id: 0,
            torrent_ui: Default::default(),
            disco: Default::default(),
            magnet: None,
            emule: Default::default(),
            autoscroll: None,
            bg_texture: None,
            bg_rect: egui::Rect::NOTHING,
            bg_loaded_from: String::new(),
            bg_source: None,
            bg_dirty: false,
            bg_lista: Vec::new(),
            bg_indice: 0,
            bg_cambio: None,
            bg_saliente: None,
            bg_mezcla: 1.0,
            bg_escaneando: false,
            bg_escaneo_epoch: 0,
            bg_firma: String::new(),
            tip_frames: Vec::new(),
            tip_started: None,
            tip_reload: true,
            kemono_sitio: 0,
            kemono_busqueda: String::new(),
            kemono_servicio: String::new(),
            kemono_q: String::new(),
            kemono_tag: String::new(),
            kemono_creadores: std::collections::HashMap::new(),
            kemono_cargando: false,
            kemono_error: String::new(),
            kemono_resultados: Vec::new(),
            kemono_epoch: 0,
            booru_site: 0,
            booru_tags: String::new(),
            booru_cf: None,
            booru_page: 1,
            booru_epoch: 0,
            booru_posts: Vec::new(),
            gallery_items: Vec::new(),
            gallery_page: 1,
            gallery_epoch: 0,
            gallery_want_images: true,
            gallery_want_videos: true,
            gallery_loading: false,
            v2ph_pass: String::new(),
            v2ph_busy: false,
            gallery_prefetch_left: 0,
            gallery_prefetching: false,
            gallery_cancel: Arc::new(AtomicBool::new(false)),
            gallery_url: String::new(),
            gallery_error: String::new(),
            gallery_aviso: String::new(),
            threads_sigue: None,
            art_aviso: String::new(),
            art_alias: Vec::new(),
            art_aviso_ok: false,
            art_red: artistas::RedChina::default(),
            gallery_flujo: false,
            gallery_thumbs: std::collections::HashMap::new(),
            gallery_pending: std::collections::HashSet::new(),
            gallery_failed: std::collections::HashSet::new(),
            gallery_info_pedida: std::collections::HashSet::new(),
            gallery_info_vuelo: 0,
            booru_searching: false,
            booru_min_w: 0,
            booru_rating: String::new(),
            art_tag: String::new(),
            art_lista: Vec::new(),
            art_buscando: false,
            art_error: String::new(),
            art_epoch: 0,
            art_cancel: Arc::new(AtomicBool::new(false)),
            art_progreso: (0, 0),
            art_thumbs: std::collections::HashMap::new(),
            art_pidiendo: std::collections::HashSet::new(),
            booru_thumbs: std::collections::HashMap::new(),
            booru_pending: std::collections::HashSet::new(),
        };
        app.abrir_llavero();
        app.abrir_cola();
        // Después de la cola: hace falta saber qué hay a medias.
        app.limpiar_en_curso();
        let tx = app.tx.clone();
        std::thread::spawn(move || tx.send(Ev::Nubes(nube::buscar())));
        app.recuperar_torrents();
        app.recuperar_emule();

        app.mirar_novedades();
        // Enlace recibido por línea de comandos (clic en un magnet del navegador)
        if let Some(link) = cli_link {
            app.view = View::Torrents;
            app.add_torrent(link);
        }
        app
    }

    /// Carpeta donde se recuerdan los torrents, o `None` si la cola es de otra
    /// ventana: dos sesiones sobre la misma lista se la pisarían.
    fn memoria_torrents(&self) -> Option<PathBuf> {
        self.cola.is_some().then(|| dir_datos().join("torrents"))
    }

    /// Trae los torrents de la sesión anterior. Sin ninguno no se abre la
    /// sesión: arrancaría la red de pares para nada.
    fn recuperar_torrents(&mut self) {
        let Some(carpeta) = self.memoria_torrents() else { return };
        self.torrent_ui.compartido = torrents::Compartido::abrir(Some(carpeta.join("compartido.json")));
        if torrents::preparar_memoria(&carpeta, !self.settings.continuar_al_abrir) > 0 {
            let sesion = self.sesion_torrent();
            self.rt.spawn(sesion);
        }
    }

    /// Desplazamiento automático estilo navegador: clic central para anclar,
    /// luego el desplazamiento va en la dirección y a la velocidad que marque
    /// la distancia del ratón al ancla. Otro clic, o Esc, lo cancela.
    ///
    /// Se implementa inyectando delta de scroll en la entrada del frame, antes
    /// de pintar nada: así lo consume el área de scroll que esté bajo el ratón,
    /// sea la tabla, los ajustes o la vista de perfil.
    fn handle_autoscroll(&mut self, ctx: &egui::Context) {
        let (middle, other, esc, pos) = ctx.input(|i| {
            (
                i.pointer.button_pressed(egui::PointerButton::Middle),
                i.pointer.button_pressed(egui::PointerButton::Primary)
                    || i.pointer.button_pressed(egui::PointerButton::Secondary),
                i.key_pressed(egui::Key::Escape),
                i.pointer.hover_pos(),
            )
        });

        if middle {
            self.autoscroll = if self.autoscroll.is_some() { None } else { pos };
        } else if (other || esc) && self.autoscroll.is_some() {
            self.autoscroll = None;
        }

        let (Some(anchor), Some(p)) = (self.autoscroll, pos) else { return };

        // Zona muerta: sin ella el más mínimo temblor de mano ya desplaza
        const DEAD: f32 = 14.0;
        let dy = p.y - anchor.y;
        if dy.abs() > DEAD {
            // Ratón por debajo del ancla → bajar (delta de scroll negativo)
            let step = ((dy.abs() - DEAD) / 4.0).min(90.0) * -dy.signum();
            ctx.input_mut(|i| {
                i.smooth_scroll_delta.y += step;
                i.raw_scroll_delta.y += step;
            });
        }

        // Indicador del ancla, por encima de todo
        let painter =
            ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("__autoscroll")));
        painter.circle_filled(anchor, 16.0, Color32::from_black_alpha(170));
        painter.circle_stroke(anchor, 16.0, Stroke::new(1.5f32, CYAN()));
        for dir in [-1.0f32, 1.0] {
            let base = anchor.y + dir * 4.0;
            painter.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(anchor.x, base + dir * 6.0),
                    egui::pos2(anchor.x - 4.5, base),
                    egui::pos2(anchor.x + 4.5, base),
                ],
                CYAN(),
                Stroke::NONE,
            ));
        }
        ctx.set_cursor_icon(egui::CursorIcon::ResizeVertical);
        ctx.request_repaint(); // movimiento continuo mientras esté activo
    }

    /// Vuelca lo capturado del navegador en la rejilla de selección.
    ///
    /// Se ACUMULA en vez de reemplazar: capturar tres posts seguidos de la
    /// misma cosplayer y elegir al final entre todos es el uso natural. Para
    /// vaciar ya está el botón «Limpiar lista».
    ///
    /// Los duplicados se descartan por URL, que es lo que de verdad identifica
    /// un archivo: el mismo post capturado dos veces no debe aparecer doble.
    fn recibir_en_galeria(&mut self, items: Vec<receiver::Incoming>) {
        let mut ya: std::collections::HashSet<String> =
            self.gallery_items.iter().map(|g| g.url.clone()).collect();

        let mut nuevos = 0usize;
        for it in items {
            if it.url.is_empty() || !ya.insert(it.url.clone()) {
                continue;
            }
            let (ext, es_video) = tipo_capturado(&it.url, it.is_video);
            self.gallery_items.push(gallery::GalleryItem {
                url: it.url,
                filename: it.title.clone(),
                ext,
                // Si el script las trae, son las del ORIGINAL. Si no, quedan a
                // cero y `Ev::GalleryDims` las rellena midiendo la miniatura.
                width: it.w,
                height: it.h,
                filesize: 0,
                is_video: es_video,
                post_id: it.id.clone(),
                // El capturador de Threads manda la posición dentro del
                // carrusel; los demás, cero, que es «archivo suelto».
                index_in_post: it.num,
                count_in_post: it.count,
                author: it.author,
                description: it.title,
                date: String::new(),
                post_url: it.page_url,
                thumb_url: it.thumb,
                // La pista de audio de un vídeo de Threads a máxima calidad.
                audio_url: it.audio,
                selected: false,
            });
            nuevos += 1;
        }

        if nuevos > 0 {
            // La captura no es una búsqueda: no se toca el epoch ni la página,
            // para no cancelar una exploración que estuviera en marcha.
            self.gallery_error.clear();
            self.gallery_aviso.clear();
            self.view = View::Profile;
            let msg = i18n::received(self.settings.lang, nuevos);
            self.toast(msg);
        }
    }

    // ---------------- Vista Artistas ----------------

    /// Descubridor de artistas: del nombre de un personaje a los perfiles.
    fn artistas_ui(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.lang;
        self.titulo(ui, t(lang, "art.title"), RichText::new(t(lang, "art.subtitle")).size(12.5));
        ui.add_space(12.0);

        let mut buscar = false;
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(760.0));
            ui.label(RichText::new(t(lang, "art.tag")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            fila(ui, |ui| {
                let te = ui.add_sized(
                    [360.0, 30.0],
                    campo(&mut self.art_tag)
                        .hint_text(pista_gris("yukinoshita_yukino")),
                );
                if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    buscar = true;
                }
                if self.art_buscando {
                    ui.spinner();
                    if self.art_progreso.1 > 0 {
                        ui.label(
                            RichText::new(i18n::art_page(
                                lang,
                                self.art_progreso.0,
                                self.art_progreso.1,
                            ))
                            .size(11.5)
                            .color(CYAN()),
                        );
                    }
                    if soft_button(ui, t(lang, "gal.stop")).clicked() {
                        self.art_cancel.store(true, Ordering::Relaxed);
                        self.art_buscando = false;
                        self.art_epoch += 1;
                        self.art_aviso.clear();
                        self.art_alias.clear();
                        self.art_aviso_ok = false;
                        self.art_error = t(lang, "gal.stopped").to_string();
                    }
                } else if primary_button(ui, t(lang, "art.search")).clicked() {
                    buscar = true;
                }
                // Los boorus nombran a los personajes con su convención, no con
                // la del fandom. Sin ejemplos, la primera búsqueda casi siempre
                // falla y parece que la función no sirve.
                egui::ComboBox::from_id_source("art_ejemplos")
                    .selected_text(t(lang, "booru.samples"))
                    .show_ui(ui, |ui| {
                        for (nombre, tag) in booru::SAMPLE_TAGS {
                            if ui.selectable_label(false, *nombre).clicked() {
                                self.art_tag = (*tag).to_string();
                                buscar = true;
                            }
                        }
                    });
            });
            ui.add_space(4.0);
            // En su propia fila: con el de los ejemplos no cabían en la ventana
            // más estrecha, y el de Weibo o Bilibili quedaba fuera de ella.
            fila(ui, |ui| {
                // Segundo desplegable: los mismos personajes EN CHINO, y sin
                // pasar por ninguna etiqueta de booru.
                //
                // NO BUSCA AQUÍ, ABRE ALLÍ, y la diferencia no es pereza:
                // gallery-dl tiene nueve extractores de Weibo y ninguno busca
                // —solo perfiles, pestañas de perfil, álbumes y posts sueltos—.
                // Enumerar un hashtag desde la aplicación no se puede. Lo que
                // sí se puede es dejarte en la búsqueda de un clic; de ahí
                // copias el perfil que te interese y ESE se lista y se
                // descarga con vistas previas.
                egui::ComboBox::from_id_source("art_ejemplos_chinos")
                    .selected_text(t(lang, "art.samples_cn"))
                    .show_ui(ui, |ui| {
                        for e in artistas::EJEMPLOS_CHINOS {
                            // «la serie» lo pone la interfaz, no la lista: si
                            // fuera parte de la etiqueta saldría en castellano
                            // dentro de la interfaz en inglés.
                            let fila = if e.serie {
                                format!(
                                    "{}   ·   {} ({})",
                                    e.chino,
                                    e.etiqueta,
                                    t(lang, "art.cn_serie")
                                )
                            } else {
                                format!("{}   ·   {}", e.chino, e.etiqueta)
                            };
                            if ui.selectable_label(false, fila).clicked() {
                                let _ = open::that(self.art_red.url(e.chino));
                            }
                        }
                    });
                egui::ComboBox::from_id_source("art_red_china")
                    .selected_text(self.art_red.nombre())
                    .show_ui(ui, |ui| {
                        for r in [artistas::RedChina::Weibo, artistas::RedChina::Bilibili] {
                            ui.selectable_value(&mut self.art_red, r, r.nombre());
                        }
                    });
            });
            ui.label(RichText::new(t(lang, "art.samples_cn_note")).size(11.0).color(MUTED()));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(t(lang, "art.depth")).size(12.0).color(MUTED()));
                ui.add(egui::Slider::new(&mut self.settings.art_paginas, 1..=10).show_value(false));
                ui.label(
                    RichText::new(i18n::art_depth(lang, self.settings.art_paginas))
                        .size(12.0)
                        .color(MUTED()),
                );
            });
            ui.label(RichText::new(t(lang, "art.depth_note")).size(11.0).color(MUTED()));
            ui.add_space(4.0);
            ui.label(RichText::new(t(lang, "art.how")).size(11.5).color(MUTED()));
        });

        if !self.art_error.is_empty() {
            ui.add_space(8.0);
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width().min(760.0));
                ui.label(RichText::new(&self.art_error).size(11.5).color(AMBER()).monospace());
            });
        }

        if buscar && !self.art_buscando {
            let tag = self.art_tag.trim().to_string();
            if tag.is_empty() {
                self.art_error = t(lang, "art.need_tag").to_string();
            } else {
                self.art_buscando = true;
                self.art_error.clear();
                self.art_lista.clear();
                self.art_epoch += 1;
                self.art_aviso.clear();
                self.art_alias.clear();
                self.art_aviso_ok = false;
                // Se baja la bandera al empezar. Sin esto, la primera
                // cancelación dejaría el buscador inservible para siempre.
                self.art_cancel.store(false, Ordering::Relaxed);
                self.art_progreso = (0, 0);
                self.rt.spawn(cosechar_artistas(
                    self.client.clone(),
                    tag,
                    self.settings.art_paginas,
                    self.settings.cookies_file.clone(),
                    if self.settings.use_browser_cookies {
                        self.settings.cookies_browser.clone()
                    } else {
                        String::new()
                    },
                    ua_efectivo(&self.settings),
                    self.api_boorus(),
                    self.tx.clone(),
                    self.art_epoch,
                    self.art_cancel.clone(),
                ));
            }
        }

        if self.art_lista.is_empty() {
            return;
        }
        ui.add_space(10.0);
        // El nombre chino del personaje, que es lo que se busca en Weibo.
        //
        // ES UN ENLACE, NO UN LISTADO, y la diferencia importa: gallery-dl
        // tiene nueve extractores de Weibo y NINGUNO busca — solo perfiles,
        // pestañas de perfil, álbumes y posts sueltos. Enumerar un hashtag
        // desde aquí no se puede. Lo que sí se puede es llevarte a la búsqueda
        // en un clic; de ahí copias el perfil que te interese y ese sí se
        // lista y se descarga.
        if !self.art_alias.is_empty() {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(t(lang, "art.en_chino")).size(11.5).color(MUTED()));
                for nombre in &self.art_alias {
                    if soft_button(ui, &format!("#{nombre}#")).clicked() {
                        let _ = open::that(artistas::url_busqueda_weibo(nombre));
                    }
                }
            });
            ui.label(RichText::new(t(lang, "art.en_chino_nota")).size(11.0).color(MUTED()));
            ui.add_space(4.0);
        }

        // Con qué fuentes salió esto. Si Danbooru no contestó, la lista no
        // está mal: está INCOMPLETA, y son dos cosas distintas.
        if !self.art_aviso.is_empty() {
            ui.label(
                RichText::new(&self.art_aviso)
                    .size(11.5)
                    .color(if self.art_aviso_ok { MUTED() } else { AMBER() }),
            );
            ui.add_space(4.0);
        }
        ui.label(
            RichText::new(i18n::art_found(lang, self.art_lista.len()))
                .size(12.0)
                .color(MUTED()),
        );
        ui.add_space(6.0);

        // Recogidos antes del bucle: dentro se toma `&self.art_lista` prestado.
        let rt = self.rt.handle().clone();
        let client = self.client.clone();
        let tx = self.tx.clone();
        let mut pedir: Vec<(u64, String)> = Vec::new();
        let mut a_perfil: Option<String> = None;
        let mut a_cola: Option<(String, String)> = None;

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for a in &self.art_lista {
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width().min(760.0));
                    ui.horizontal(|ui| {
                        // Muestras: reconocer a un artista de un vistazo vale
                        // más que su nombre, que muchas veces es un alias.
                        for m in a.muestras.iter().take(4) {
                            let h = hash_url(m);
                            if let Some(tex) = self.art_thumbs.get(&h) {
                                ui.add(
                                    egui::Image::new(tex)
                                        .fit_to_exact_size(egui::vec2(64.0, 64.0))
                                        .rounding(Rounding::same(6.0)),
                                );
                            } else {
                                if !self.art_pidiendo.contains(&h) && pedir.len() < 24 {
                                    pedir.push((h, m.clone()));
                                }
                                let (r, _) = ui.allocate_exact_size(
                                    egui::vec2(64.0, 64.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect_filled(r, Rounding::same(6.0), CARD_HOVER());
                            }
                        }
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            let p = a.principal();
                            ui.label(RichText::new(&p.id).size(15.0).strong().color(Color32::WHITE));
                            ui.label(
                                RichText::new(i18n::art_posts(lang, a.posts))
                                    .size(11.5)
                                    .color(CYAN()),
                            );
                            // Una fila por casa del artista. Los abiertos van
                            // primero: son los que puede usar ahora mismo, y
                            // los de pago por creador quedan como información,
                            // no como la única salida.
                            for perfil in a.perfiles() {
                                ui.horizontal(|ui| {
                                    let (color, etiqueta) = if perfil.sitio.abierto() {
                                        (GREEN(), perfil.sitio.nombre().to_string())
                                    } else {
                                        (AMBER(), format!("{} 🔒", perfil.sitio.nombre()))
                                    };
                                    ui.label(RichText::new(etiqueta).size(10.5).color(color));
                                    ui.label(RichText::new(&perfil.url).size(10.5).color(MUTED()));
                                    if ui
                                        .small_button(t(lang, "art.to_profile"))
                                        .on_hover_text(&perfil.url)
                                        .clicked()
                                    {
                                        a_perfil = Some(perfil.url.clone());
                                    }
                                });
                            }
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if primary_button(ui, t(lang, "art.to_queue")).clicked() {
                                let p = a.principal();
                                a_cola = Some((p.url.clone(), p.id.clone()));
                            }
                        });
                    });
                });
                ui.add_space(6.0);
            }
        });

        for (h, url) in pedir {
            self.art_pidiendo.insert(h);
            rt.spawn(fetch_booru_thumb(
                client.clone(),
                h,
                url,
                tx.clone(),
                Ev::ArtThumb,
            ));
        }
        if let Some(u) = a_perfil {
            self.profile_url = u;
            self.view = View::Profile;
        }
        if let Some((u, autor)) = a_cola {
            self.add_url(&u, &autor, "", &u, "", "");
            self.view = View::Downloads;
        }
    }

    /// Controles del pase, y los que valen para los tres modos.
    ///
    /// La intensidad y el desenfoque van al PIE y separados por una línea, no
    /// dentro del bloque de la imagen fija. Se aplican igual en el pase, y
    /// tenerlos ahí arriba sugería que pertenecían solo a ella.
    fn bg_pase_ui(&mut self, ui: &mut egui::Ui, lang: Lang) {
        if self.settings.bg_modo == ModoFondo::Pase {
            ui.add_space(4.0);
            // --- Carpetas ---
            let mut quitar: Option<usize> = None;
            for (i, c) in self.settings.bg_carpetas.clone().iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(c).size(11.0).color(CYAN()));
                    if soft_button(ui, t(lang, "set.bg_remove")).clicked() {
                        quitar = Some(i);
                    }
                });
            }
            if let Some(i) = quitar {
                self.settings.bg_carpetas.remove(i);
                self.bg_firma.clear(); // reindexar
            }
            ui.horizontal(|ui| {
                if soft_button(ui, t(lang, "set.bg_add_folder")).clicked() {
                    if let Some(p) = rfd::FileDialog::new().pick_folder() {
                        let s = p.to_string_lossy().into_owned();
                        if !self.settings.bg_carpetas.contains(&s) {
                            self.settings.bg_carpetas.push(s);
                            self.bg_firma.clear();
                        }
                    }
                }
                if ui
                    .checkbox(&mut self.settings.bg_recursivo, t(lang, "set.bg_recursive"))
                    .changed()
                {
                    self.bg_firma.clear();
                }
                if soft_button(ui, t(lang, "set.bg_rescan")).clicked() {
                    self.bg_firma.clear();
                }
            });

            // --- Estado, siempre dicho. Una carpeta vacía no puede dejar el
            // fondo en blanco sin explicar por qué.
            if self.bg_escaneando {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(t(lang, "set.bg_scanning")).size(11.5).color(CYAN()));
                });
            } else if self.settings.bg_carpetas.is_empty() {
                ui.label(RichText::new(t(lang, "set.bg_no_folders")).size(11.5).color(AMBER()));
            } else if self.bg_lista.is_empty() {
                ui.label(RichText::new(t(lang, "set.bg_empty")).size(11.5).color(AMBER()));
            } else {
                ui.label(
                    RichText::new(i18n::bg_found(lang, self.bg_lista.len()))
                        .size(11.5)
                        .color(GREEN()),
                );
            }

            // --- Orden, ritmo y fundido ---
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(t(lang, "set.bg_order")).size(12.0).color(MUTED()));
                for (al, k) in [(false, "set.bg_seq"), (true, "set.bg_shuffle")] {
                    if ui
                        .selectable_label(self.settings.bg_aleatorio == al, t(lang, k))
                        .clicked()
                    {
                        self.settings.bg_aleatorio = al;
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(t(lang, "set.bg_every")).size(12.0).color(MUTED()));
                // Mínimo un minuto a propósito: permitir «cada 5 segundos»
                // sería ofrecer algo que nadie debería usar.
                if ui
                    .add(egui::Slider::new(&mut self.settings.bg_minutos, 1..=60).show_value(false))
                    .changed()
                {
                    self.programar_fondo();
                }
                ui.label(
                    RichText::new(i18n::bg_minutes(lang, self.settings.bg_minutos))
                        .size(12.0)
                        .color(MUTED()),
                );
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(t(lang, "set.bg_fade")).size(12.0).color(MUTED()));
                ui.add(egui::Slider::new(&mut self.settings.bg_fundido, 0.0..=3.0).show_value(false));
                ui.label(
                    RichText::new(if self.settings.bg_fundido < 0.05 {
                        t(lang, "set.bg_fade_off").to_string()
                    } else {
                        format!("{:.1} s", self.settings.bg_fundido)
                    })
                    .size(12.0)
                    .color(MUTED()),
                );
            });
            // Sin esto, ajustar el desenfoque con un pase de diez minutos
            // significa esperar diez minutos para verlo en otra imagen.
            if !self.bg_lista.is_empty() && soft_button(ui, t(lang, "set.bg_next")).clicked() {
                let ctx = ui.ctx().clone();
                self.avanzar_fondo(&ctx);
            }
        }

        // --- Comunes a los tres modos ---
        if self.settings.bg_modo != ModoFondo::Ninguno {
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(t(lang, "set.bg_opacity")).size(12.0).color(MUTED()));
                ui.add(egui::Slider::new(&mut self.settings.bg_opacity, 0.0..=0.85).show_value(false));
                ui.label(
                    RichText::new(format!("{:.0}%", self.settings.bg_opacity * 100.0))
                        .size(12.0)
                        .color(MUTED()),
                );
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(t(lang, "set.bg_blur")).size(12.0).color(MUTED()));
                let resp =
                    ui.add(egui::Slider::new(&mut self.settings.bg_blur, 0.0..=24.0).show_value(false));
                // Difuminar cuesta CPU: se recalcula al SOLTAR, no mientras se
                // arrastra, o la interfaz se atascaría.
                if resp.drag_stopped() || (resp.changed() && !resp.dragged()) {
                    self.bg_dirty = true;
                }
                ui.label(
                    RichText::new(if self.settings.bg_blur < 0.1 {
                        t(lang, "set.bg_blur_off").to_string()
                    } else {
                        format!("{:.0}", self.settings.bg_blur)
                    })
                    .size(12.0)
                    .color(MUTED()),
                );
            });
        }
    }

    /// Firma de los ajustes que afectan al índice del pase.
    ///
    /// Sirve para no reexplorar el disco en cada frame: mientras la firma no
    /// cambie, la lista sigue valiendo.
    fn bg_firma_actual(&self) -> String {
        format!(
            "{}|{}",
            self.settings.bg_recursivo,
            self.settings.bg_carpetas.join("\u{1}")
        )
    }

    /// Lanza la exploración de carpetas en un hilo aparte.
    fn explorar_fondos(&mut self) {
        let firma = self.bg_firma_actual();
        self.bg_firma = firma;
        self.bg_escaneo_epoch += 1;
        let ep = self.bg_escaneo_epoch;

        if self.settings.bg_carpetas.is_empty() {
            self.bg_lista.clear();
            self.bg_escaneando = false;
            return;
        }
        self.bg_escaneando = true;
        let carpetas = self.settings.bg_carpetas.clone();
        let rec = self.settings.bg_recursivo;
        let tx = self.tx.clone();
        // Un hilo normal y no una tarea de tokio: esto es E/S de disco
        // bloqueante, y ocupar un hilo del runtime dejaría a las descargas
        // esperando por culpa de un fondo.
        std::thread::spawn(move || {
            let v = escanear_fondos(&carpetas, rec);
            let _ = tx.send(Ev::FondosEncontrados(v, ep));
        });
    }

    /// Pasa a la siguiente imagen del pase.
    ///
    /// La textura actual se guarda como saliente para poder fundir. Decodificar
    /// aquí es aceptable porque ocurre una vez cada varios minutos; hacerlo por
    /// adelantado complicaría el estado sin ganancia perceptible.
    fn avanzar_fondo(&mut self, ctx: &egui::Context) {
        if self.bg_lista.is_empty() {
            return;
        }
        let n = self.bg_lista.len();
        self.bg_indice = if self.settings.bg_aleatorio && n > 1 {
            // Al azar pero nunca la misma dos veces seguidas: repetir el fondo
            // en un cambio parece que la función no funciona.
            let salto = 1 + (azar_usize() % (n - 1));
            (self.bg_indice + salto) % n
        } else {
            (self.bg_indice + 1) % n
        };

        let ruta = self.bg_lista[self.bg_indice].to_string_lossy().into_owned();
        let Some(src) = load_bg_source(&ruta) else {
            // Un archivo ilegible no puede parar el pase: se salta y se
            // reprograma. Sin esto, una imagen corrupta congelaría el fondo.
            self.programar_fondo();
            return;
        };
        self.bg_saliente = self.bg_texture.take();
        self.bg_source = Some(src);
        self.bg_loaded_from = ruta;
        self.bg_dirty = true;
        self.bg_mezcla = if self.settings.bg_fundido > 0.01 && self.bg_saliente.is_some() {
            0.0
        } else {
            1.0
        };
        self.programar_fondo();
        ctx.request_repaint();
    }

    /// Fija cuándo toca el próximo cambio.
    fn programar_fondo(&mut self) {
        let m = self.settings.bg_minutos.max(1) as u64;
        self.bg_cambio = Some(Instant::now() + Duration::from_secs(m * 60));
    }

    /// Corta la exploración en curso: mata el proceso, corta la cadena de
    /// páginas y descarta las respuestas que ya vengan de camino.
    ///
    /// Las tres cosas hacen falta. Matar el proceso sin tocar el epoch dejaría
    /// entrar la última respuesta a medio parsear; subir el epoch sin matar el
    /// proceso dejaría a gallery-dl pidiendo páginas para nadie.
    fn detener_exploracion(&mut self) {
        self.gallery_cancel.store(true, Ordering::Relaxed);
        self.gallery_flujo = false;
        self.gallery_prefetch_left = 0;
        self.gallery_prefetching = false;
        self.gallery_loading = false;
        self.gallery_epoch += 1;
        // Un perfil de Threads se queda donde iba, y el aviso lo dice: el de
        // «leyendo…» ya no es verdad, y «Cargar más» sigue desde ahí.
        if let Some(s) = self.threads_sigue.as_deref().filter(|_| is_threads(&self.gallery_url)) {
            self.gallery_aviso = aviso_threads(self.settings.lang, s, i18n::FaseThreads::Tanda);
        }
    }

    /// Pregunta UNA vez por sesión cuál es la última versión de gallery-dl.
    fn pedir_ultima_galdl(&mut self) {
        if self.galdl_ultima_pedida {
            return;
        }
        self.galdl_ultima_pedida = true;
        let client = self.client.clone();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let _ = tx.send(Ev::GalDlUltima(galdl_ultima_publicada(&client).await));
        });
    }

    /// ¿Va el gallery-dl en uso por detrás de la última versión publicada?
    fn galdl_desfasado(&self) -> bool {
        match (&self.galdl_version, &self.galdl_ultima) {
            (Some(a), Some(u)) => version_anterior(a, u),
            _ => false,
        }
    }

    fn toast(&mut self, msg: impl Into<String>) {
        self.toast = msg.into();
        self.toast_until = Some(Instant::now() + Duration::from_secs(4));
    }

    /// Lista un creador o un post de Kemono/Coomer en la rejilla de Perfil.
    ///
    /// `pagina` 1 empieza de cero —limpia lo que hubiera—; las siguientes
    /// AÑADEN, igual que en V2PH. Lo llaman el botón Analizar, «Cargar más» y
    /// la pestaña Kemono al abrir un creador de la búsqueda.
    fn explorar_kemono(&mut self, url: String, pagina: u32) {
        // Al dominio actual: `kemono.su` y `kemono.party` se reconocen, pero
        // la API se pide en `kemono.cr`, y la URL que se enseña debe ser la
        // que de verdad se está consultando.
        let url = kemono::clasificar(&url).map(|d| d.url_web()).unwrap_or(url);
        if pagina <= 1 {
            self.profile_url = url.clone();
            self.profile_entries.clear();
            self.profile_thumbs.clear();
            self.profile_pending.clear();
            self.profile_failed.clear();

            self.gallery_url = url.clone();
            self.gallery_items.clear();
            self.gallery_error.clear();
            self.gallery_aviso.clear();
            self.gallery_page = 1;
        }
        self.gallery_loading = true;
        self.gallery_flujo = false;
        self.gallery_prefetch_left = 0;
        self.gallery_prefetching = false;
        self.gallery_epoch += 1;
        let ep = self.gallery_epoch;
        self.gallery_cancel.store(false, Ordering::Relaxed);
        self.rt.spawn(browse_kemono(
            self.client.clone(),
            url,
            pagina,
            self.tx.clone(),
            ep,
            self.gallery_cancel.clone(),
        ));
    }

    /// Lee un post o un perfil de Threads sin navegador (ver `threads.rs`) y
    /// lo pone en la rejilla. Un perfil llega por páginas, en flujo, hasta una
    /// tanda; el resto, con «Cargar más» (`seguir_threads`).
    fn explorar_threads(&mut self, url: String) {
        let url = threads::clasificar(&url).map(|d| d.url_web()).unwrap_or(url);
        let es_perfil = matches!(threads::clasificar(&url), Some(threads::Destino::Perfil { .. }));
        self.profile_url = url.clone();
        self.profile_entries.clear();
        self.profile_thumbs.clear();
        self.profile_pending.clear();
        self.profile_failed.clear();

        self.gallery_url = url.clone();
        self.gallery_items.clear();
        self.gallery_error.clear();
        self.gallery_aviso.clear();
        self.threads_sigue = None;
        self.gallery_page = 1;
        self.gallery_loading = true;
        // Un perfil va en flujo, como un listado de gallery-dl: la primera
        // tanda no es el final, y lo que lo apaga es `GalleryDone`.
        self.gallery_flujo = es_perfil;
        self.gallery_prefetching = es_perfil;
        self.gallery_prefetch_left = 0;
        self.gallery_epoch += 1;
        let ep = self.gallery_epoch;
        self.gallery_cancel.store(false, Ordering::Relaxed);
        self.rt.spawn(browse_threads(
            self.client.clone(),
            url,
            cookie_args(&self.settings),
            ua_efectivo(&self.settings),
            self.tx.clone(),
            ep,
            self.gallery_cancel.clone(),
        ));
    }

    /// Pone en la rejilla una galería de E-Hentai (ver `ehentai.rs`).
    fn explorar_ehentai(&mut self, url: String) {
        self.profile_entries.clear();
        self.profile_thumbs.clear();
        self.profile_pending.clear();
        self.profile_failed.clear();

        self.gallery_url = url.clone();
        self.gallery_items.clear();
        self.gallery_error.clear();
        self.gallery_aviso.clear();
        self.gallery_info_pedida.clear();
        self.gallery_info_vuelo = 0;
        self.gallery_page = 1;
        self.gallery_loading = true;
        // Va en flujo: la primera página no es el final.
        self.gallery_flujo = true;
        self.gallery_prefetching = true;
        self.gallery_prefetch_left = 0;
        self.gallery_epoch += 1;
        let ep = self.gallery_epoch;
        self.gallery_cancel.store(false, Ordering::Relaxed);
        self.rt.spawn(ehentai_red::listar(
            self.client.clone(),
            url,
            cookie_args(&self.settings),
            self.tx.clone(),
            ep,
            self.gallery_cancel.clone(),
        ));
    }

    /// «Cargar más» en un perfil de Threads: la tanda siguiente, desde donde
    /// se quedó la anterior (o donde se detuvo).
    fn seguir_threads(&mut self) {
        let Some(sigue) = self.threads_sigue.as_deref() else { return };
        let mut sigue = sigue.clone();
        // Lo que ya está en la rejilla no se repite, aunque se detuviera
        // justo entre una página y el aviso de por dónde iba.
        sigue.vistas.extend(self.gallery_items.iter().map(|i| i.post_id.clone()));
        self.gallery_error.clear();
        self.gallery_loading = true;
        self.gallery_flujo = true;
        self.gallery_prefetching = true;
        self.gallery_prefetch_left = 0;
        self.gallery_epoch += 1;
        let ep = self.gallery_epoch;
        self.gallery_cancel.store(false, Ordering::Relaxed);
        self.rt.spawn(threads_recorrer(
            self.client.clone(),
            sigue,
            self.gallery_page,
            cookie_args(&self.settings),
            self.tx.clone(),
            ep,
            self.gallery_cancel.clone(),
        ));
    }

    /// Filtra la lista de creadores ya descargada con lo escrito en la
    /// pestaña. Si la lista del sitio aún no está, la pide primero y vuelve
    /// a entrar aquí cuando llegue.
    fn buscar_creadores_kemono(&mut self) {
        let sitio = kemono::Sitio::ALL[self.kemono_sitio.min(kemono::Sitio::ALL.len() - 1)];
        let Some(lista) = self.kemono_creadores.get(&sitio).cloned() else {
            if self.kemono_cargando {
                return;
            }
            self.kemono_cargando = true;
            self.kemono_error.clear();
            self.kemono_epoch += 1;
            self.rt.spawn(descargar_creadores_kemono(
                self.client.clone(),
                sitio,
                self.tx.clone(),
                self.kemono_epoch,
            ));
            return;
        };
        const MAX: usize = 80;
        self.kemono_resultados = kemono::buscar(&lista, &self.kemono_busqueda, &self.kemono_servicio, MAX)
            .into_iter()
            .cloned()
            .collect();
        if self.kemono_resultados.is_empty() && !self.kemono_busqueda.trim().is_empty() {
            self.toast(t(self.settings.lang, "kemono.sin_resultados"));
        }
    }

    fn idx(&self, id: u64) -> Option<usize> {
        self.rows.iter().position(|r| r.id == id)
    }

    // -------------------- Alta de tareas --------------------

    #[allow(clippy::too_many_arguments)]
    fn add_url(&mut self, url: &str, author: &str, title: &str, page_url: &str, vid_id: &str, thumb: &str) {
        self.add_url_ext(url, author, title, page_url, vid_id, thumb, "", "");
    }

    /// Igual que `add_url`, pero con la extensión REAL cuando quien llama ya la
    /// sabe.
    ///
    /// POR QUÉ HACE FALTA: la rejilla de perfiles la conoce —gallery-dl la
    /// publica en el campo `extension` de cada archivo, y es la que se pinta
    /// debajo de cada miniatura— y hasta ahora la tiraba, dejando que el nombre
    /// se dedujera otra vez de la URL. En X eso falla siempre: sus imágenes son
    /// `…/media/<id>?format=jpg&name=orig`, sin extensión en la ruta, así que la
    /// deducción no encontraba nada y caía al respaldo. Y el respaldo era `mp4`.
    /// Resultado: un perfil entero de fotos guardado como vídeos.
    #[allow(clippy::too_many_arguments)]
    fn add_url_ext(
        &mut self,
        url: &str,
        author: &str,
        title: &str,
        page_url: &str,
        vid_id: &str,
        thumb: &str,
        ext_hint: &str,
        // Nombre con el que guardar, cuando quien llama ya lo conoce y no hay
        // nada que deducir. Vacío = se construye como siempre.
        //
        // El listado de Hugging Face lo sabe: el repositorio publica la ruta
        // exacta de cada archivo. Pasándolo por la construcción normal
        // —autor, identificador, título, recorte a 110— salía esto:
        //
        //   Comfy-OrgHunyuanImage_2.1_ComfyUI_split_filesdiffusion_…_sp.safetensors
        //
        // y ComfyUI no reconoce eso. No es un nombre feo: es un archivo que no
        // sirve para aquello por lo que se ha bajado.
        nombre_exacto: &str,
    ) {
        let trimmed = url.trim();
        if let Some(e) = emule::Enlace::leer(trimmed) {
            return self.emule_pegados(vec![e]);
        }
        // Canal seguro: forzar HTTPS en cualquier enlace http:// (TLS obligatorio)
        let upgraded;
        let url: &str = if let Some(rest) = trimmed.strip_prefix("http://") {
            upgraded = format!("https://{rest}");
            &upgraded
        } else {
            trimmed
        };
        // Canonicalización ANTES de deduplicar y de enrutar. Sin esto, el
        // formato moderno y el antiguo del mismo archivo de MEGA se encolarían
        // como dos filas distintas y se descargaría dos veces.
        // Hugging Face: lo que se copia del navegador es la PÁGINA del
        // archivo, no el archivo. Se reescribe antes de deduplicar, o la misma
        // descarga entraría dos veces según de dónde la hubieras copiado.
        let hf_url;
        let url: &str = match normalizar_huggingface(url) {
            Some(u) => { hf_url = u; &hf_url }
            None => url,
        };
        // Un perfil de Facebook por número, con solo su `id`, o gallery-dl
        // no baja nada: ver `facebook_por_numero`. Un grupo por número, como
        // el conjunto de sus fotos: ver `facebook_grupo_por_numero`. Con y
        // sin `&locale=` es lo mismo, así que también va antes de deduplicar.
        let fb_url;
        let url: &str = match facebook_por_numero(url).or_else(|| facebook_grupo_por_numero(url)) {
            Some(u) => { fb_url = u; &fb_url }
            None => url,
        };
        let dy_url;
        let url: &str = match douyin_a_video(url) {
            Some(u) => { dy_url = u; &dy_url }
            None => url,
        };
        // Un repositorio no es un archivo: son shards, configuración y
        // tokenizador. Encolarlo bajaría el HTML de la página con nombre de
        // modelo —un fallo que parece un acierto hasta que intentas cargarlo—,
        // así que se manda al listado, donde se elige. Mismo criterio que con
        // los perfiles de Threads: la ruta que sí funciona está a un clic.
        if es_huggingface(url) && hf::clasificar_ruta(url) != hf::Destino::Archivo {
            self.profile_url = url.to_string();
            self.view = View::Profile;
            self.toast(t(self.settings.lang, "queue.hf_repo"));
            return;
        }
        // Threads, igual: la PÁGINA de un post o de un perfil no es un
        // archivo, y ningún motor externo la entiende —yt-dlp respondía
        // «Unsupported URL»—. Se lee en Perfil, donde se elige qué bajar.
        if threads::clasificar(url).is_some() {
            self.profile_url = url.to_string();
            self.view = View::Profile;
            self.toast(t(self.settings.lang, "queue.threads"));
            return;
        }
        // Una galería de E-Hentai, también: se eligen las fotos en Perfil. Una
        // foto suelta no: esa se baja (ver `ehentai_red::descargar`).
        if ehentai::galeria(url).is_some() {
            self.profile_url = url.to_string();
            self.view = View::Profile;
            self.toast(t(self.settings.lang, "queue.ehentai"));
            return;
        }
        let canonical;
        let url: &str = match mega::canonicalize(url) {
            Some(c) => {
                canonical = c;
                &canonical
            }
            None => url,
        };

        // El mismo vídeo en 1080p y en MP3 son dos descargas, no un repetido.
        let calidad = self.calidad_de_alta();
        if url.is_empty()
            || self.rows.iter().any(|r| r.url == url && (r.engine != Engine::YtDlp || r.calidad == calidad))
        {
            return;
        }
        // Un elemento del listado ES un archivo directo: gallery-dl ya lo
        // resolvió y hasta publicó su extensión. Cuando quien llama la aporta,
        // manda sobre cualquier deducción por la forma de la URL — y solo se
        // corrige el caso de yt-dlp, que es el cajón de sastre del final de
        // `engine_for_url`, para no pisar a MEGA ni a los hosters.
        let engine = match engine_for_url(url) {
            Engine::YtDlp if !ext_hint.is_empty() || ehentai::es_foto(url) => Engine::Http,
            otro => otro,
        };

        // Un archivo de Hugging Face pegado suelto —en Descargas, por el
        // LinkGrabber, en un TXT— se guarda igual que si se hubiera elegido en
        // el listado: en la carpeta de su repositorio y con su nombre EXACTO.
        // Con el nombre de siempre, un hash corto de la URL, salía
        // `78ac96db.gguf`, y un modelo con otro nombre no lo encuentra quien
        // lo carga: ComfyUI busca en su carpeta el nombre que publica el repo.
        let hf_archivo = if nombre_exacto.is_empty() && es_huggingface(url) {
            hf::archivo_de_url(url)
        } else {
            None
        };
        // Un enlace pegado a mano, sin nada que lo describa: ni autor, ni
        // título, ni identificador, ni la extensión que publica un listado.
        let sin_contexto = matches!(engine, Engine::Http)
            && author.is_empty()
            && title.trim().is_empty()
            && vid_id.is_empty()
            && ext_hint.is_empty();

        // Autor para agrupar en subcarpeta. Si quien llama no lo aporta
        // (LinkGrabber, pegar enlaces, importar TXT/JSON, reintento) se deduce
        // de la URL. A propósito NO entra en el nombre del archivo: así los
        // enlaces pegados conservan exactamente el nombre de siempre y el
        // cambio se limita a dónde se guardan.
        let derived = match (&hf_archivo, author.is_empty()) {
            (Some((repo, _)), true) => repo.id().to_string(),
            (None, true) => author_from_url(url),
            (_, false) => String::new(),
        };
        let folder_author: &str = if author.is_empty() { &derived } else { author };

        // Identificador del post: el que envía el capturador, el de la URL,
        // o un hash corto y estable de la propia URL (nunca un contador, que
        // producía nombres opacos tipo «100001.mp4»).
        // Compiladas una vez: con quinientos enlaces de golpe, hacerlo por cada
        // uno dejaba la ventana parada más de un segundo.
        static RE_POST: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
        static RE_BV: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
        let re_post = RE_POST.get_or_init(|| Regex::new(r"/(?:video|note|photo)/(\d+)").unwrap());
        let re_bv = RE_BV.get_or_init(|| Regex::new(r"/(BV[0-9A-Za-z]{8,12})").unwrap());
        let vid = if !vid_id.is_empty() {
            vid_id.to_string()
        } else if let Some(m) = re_post.captures(url) {
            m[1].to_string()
        // Bilibili usa IDs alfanuméricos (BV1xx…): sin esto caía al hash opaco
        } else if let Some(m) = re_bv.captures(url) {
            m[1].to_string()
        } else {
            short_hash(url)
        };

        let mut parts: Vec<&str> = Vec::new();
        if !author.is_empty() {
            parts.push(author);
        }
        parts.push(&vid);
        // Un título que YA es un nombre de archivo («8-2-2025-1.png») no
        // lleva la extensión dos veces. Kemono da el nombre con ella, y salía
        // «….png.png». Se recorta solo cuando coincide con la que se va a
        // añadir, para no tocar un título que lleve un punto por otra razón.
        let title: &str = if !ext_hint.is_empty() {
            let sufijo = format!(".{}", ext_hint.to_ascii_lowercase());
            title
                .strip_suffix(sufijo.as_str())
                .or_else(|| title.strip_suffix(sufijo.to_ascii_uppercase().as_str()))
                .unwrap_or(title)
        } else {
            title
        };
        let t = sanitize(title, 40);
        if !t.is_empty() && !title.trim().is_empty() {
            parts.push(&t);
        }
        let stem = sanitize(&parts.join("_"), 110);

        // Quien conoce el nombre manda. Se sanea igual —Windows no admite
        // `:` ni `?` en un nombre de archivo— pero no se le añade nada.
        let filename = if !nombre_exacto.is_empty() {
            sanitize(nombre_exacto, 150)
        } else if let Some((_, ruta)) = &hf_archivo {
            // Como el listado (`hf::nombres`): el nombre tal cual, y la carpeta
            // que lo contiene delante solo si otra fila de la cola ya lo usa
            // en esa carpeta (`vae_config.json`). Contra el DISCO no se mira:
            // un archivo con ese nombre en la carpeta del repo es este mismo,
            // y volver a bajarlo lo repara en vez de dejar una copia `(2)` que
            // ningún cargador busca.
            let carpeta = self.dir_de_alta(folder_author);
            let base = sanitize_conservando_ext(ruta.rsplit('/').next().unwrap_or(ruta), 150);
            let con_padre = ruta.rsplit('/').nth(1).map(|p| sanitize_conservando_ext(&format!("{p}_{base}"), 150));
            match con_padre {
                Some(c) if self.nombre_en_cola(&carpeta, &base) => numerar(&c, |n| self.nombre_en_cola(&carpeta, n)),
                _ => numerar(&base, |n| self.nombre_en_cola(&carpeta, n)),
            }
        } else if let Some(propio) = sin_contexto.then(|| nombre_de_url(url)).flatten() {
            // Un enlace directo pegado a mano conserva el nombre que trae, como
            // en un navegador, y se numera si otra fila o un archivo de esa
            // carpeta ya lo tiene (`foto (2).jpg`). Las rutas de CDN sin nombre
            // siguen con el hash corto de siempre.
            let carpeta = self.dir_de_alta(folder_author);
            numerar(&propio, |n| self.nombre_en_cola(&carpeta, n) || carpeta.join(n).exists())
        } else {
            match engine {
            // Enlace directo: conservamos la extensión real (.jpeg, .webp, .mp4…)
            // pero con un nombre legible, no el identificador del CDN.
            Engine::Http => {
                // Orden deliberado: lo que el extractor AFIRMA, luego lo que la
                // URL demuestra, y solo al final una suposición. `mp4` sigue
                // siendo el último recurso porque un enlace suelto pegado a
                // mano suele ser vídeo, pero ya no decide nada que se supiera.
                let ext = if !ext_hint.is_empty() {
                    ext_hint.to_ascii_lowercase()
                } else {
                    url_extension(url).unwrap_or_else(|| "mp4".into())
                };
                format!("{stem}.{ext}")
            }
            // gallery-dl baja el post/galería completo: puede incluir vídeo,
            // así que la etiqueta no debe prometer solo imágenes.
            Engine::GalleryDl => {
                format!("{stem} {}", i18n::t(self.settings.lang, "label.gallery"))
            }
            // El mismo vídeo en otra calidad se llama igual, y yt-dlp lo daría
            // por bajado.
            Engine::YtDlp => {
                let carpeta = self.dir_de_alta(folder_author);
                numerar(&format!("{stem}.{}", calidad.ext()), |n| self.nombre_en_cola(&carpeta, n))
            }
            // Se resuelve al iniciar; el nombre real llega con cada archivo.
            Engine::FileHost => format!("{} ({})", stem, hosters::host_name(url)),
            Engine::Cyberdrop => format!("{stem} (cyberdrop-dl)"),
            // El nombre real viene cifrado en los atributos y solo se conoce
            // tras resolver el enlace; esto es solo la etiqueta provisional.
            Engine::Mega => format!("{stem} (MEGA)"),
            }
        };

        self.push_row(url, page_url, folder_author, engine, filename, thumb, "");
    }

    /// Inserta una fila en la cola. `cookie` solo lo usan los enlaces directos
    /// resueltos por un hoster (GoFile). Centralizado para no repetir el struct.
    #[allow(clippy::too_many_arguments)]
    fn push_row(
        &mut self,
        url: &str,
        page_url: &str,
        author: &str,
        engine: Engine,
        filename: String,
        thumb: &str,
        cookie: &str,
    ) {
        self.next_id += 1;
        let mut fila = Row {
            id: self.next_id,
            filename,
            url: url.to_string(),
            page_url: page_url.to_string(),
            author: author.to_string(),
            engine,
            size: 0,
            downloaded: 0,
            speed: 0.0,
            status: Status::Queued,
            gal_files: 0,
            gal_current: String::new(),
            error_full: String::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            thumb_url: if thumb.starts_with("http") { thumb.to_string() } else { String::new() },
            dl_cookie: cookie.to_string(),
            num_en_post: 0,
            audio_url: String::new(),
            dir: self.alta.as_ref().and_then(|a| a.carpeta.clone()),
            calidad: if engine == Engine::YtDlp { self.calidad_de_alta() } else { Calidad::default() },
            titulo: String::new(),
            orden: Arc::new(AtomicI64::new(self.next_id as i64)),
            repetida: None,
        };
        self.mirar_historial(&mut fila);
        self.rows.push(fila);
    }

    /// Calidad de lo que se está añadiendo: la elegida en la ventana, o la de
    /// Ajustes para lo que llega por otro lado (navegador, portapapeles…).
    fn calidad_de_alta(&self) -> Calidad {
        self.alta.as_ref().map_or_else(|| Calidad::de_clave(&self.settings.calidad), |a| a.calidad)
    }

    /// Carpeta de lo que se está añadiendo.
    fn dir_de_alta(&self, autor: &str) -> PathBuf {
        self.alta.as_ref().and_then(|a| a.carpeta.clone()).unwrap_or_else(|| self.dest_dir(autor))
    }

    /// Carpeta donde se baja lo que va a la nube, hasta que está entero. Una
    /// por descarga, y siempre la misma: así se reanuda.
    fn en_curso(dir: &std::path::Path, r: &Row) -> PathBuf {
        let clave = format!("{}\n{}\n{}", dir.display(), r.url, r.calidad.clave());
        dir_datos().join("en-curso").join(short_hash(&clave))
    }

    /// Borra lo que dejaron a medias las descargas que ya no están en la cola.
    /// Solo si la cola se ha podido leer: sin ella no se sabe cuáles son.
    fn limpiar_en_curso(&self) {
        if self.cola.is_none() {
            return;
        }
        let vivas: std::collections::HashSet<PathBuf> =
            self.rows.iter().filter_map(|r| Some(Self::en_curso(r.dir.as_deref()?, r))).collect();
        if let Ok(dir) = std::fs::read_dir(dir_datos().join("en-curso")) {
            for e in dir.flatten().filter(|e| !vivas.contains(&e.path())) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }

    /// Recupera la cola de la sesión anterior.
    fn abrir_cola(&mut self) {
        let lang = self.settings.lang;
        let (filas, apartada) = match cola::abrir(&dir_datos().join("cola.db")) {
            cola::Apertura::Lista { cola, filas, apartada } => {
                self.cola = Some(cola);
                (filas, apartada)
            }
            cola::Apertura::Ocupada => {
                self.cola_aviso = t(lang, "cola.ocupada").into();
                return;
            }
            cola::Apertura::MasNueva => {
                self.cola_aviso = t(lang, "cola.mas_nueva").into();
                return;
            }
            cola::Apertura::Fallo(e) => {
                self.cola_aviso = i18n::cola_sin_guardar(lang, &e);
                return;
            }
        };
        if let Some(ruta) = apartada {
            // Lo que estaba a medias se aparta con ella: sin sus filas parecería
            // de nadie, y se borraría.
            let mut aparte = ruta.clone().into_os_string();
            aparte.push("-en-curso");
            let _ = std::fs::rename(dir_datos().join("en-curso"), aparte);
            self.cola_aviso = i18n::cola_danada(lang, &ruta.display().to_string());
        }
        let en_marcha: std::collections::HashSet<u64> =
            filas.iter().filter(|f| f.estado == cola::Estado::EnMarcha).map(|f| f.id).collect();
        self.next_id = filas.iter().map(|f| f.id).max().unwrap_or(0);
        let mut rows: Vec<Row> = filas.into_iter().filter_map(Row::de_fila).collect();
        // Lo que no se llegó a empezar sigue pendiente de que se diga si se quiere.
        rows.iter_mut().filter(|r| r.status == Status::Queued).for_each(|r| self.mirar_historial(r));
        self.rows = rows;
        if self.rows.is_empty() {
            return;
        }
        self.toast(i18n::cola_recuperada(lang, self.rows.len()));
        if self.settings.continuar_al_abrir {
            self.cola_por_seguir = en_marcha;
        }
    }

    /// Sigue con lo que estaba bajando al cerrar, si el usuario lo ha pedido.
    ///
    /// No en el mismo arranque: aún se está comprobando dónde están yt-dlp,
    /// gallery-dl y ffmpeg, y sus filas acabarían en «no instalado». Se espera
    /// a los tres, con un tope por si alguno no contesta.
    fn seguir_cola(&mut self) {
        const TODOS: u8 = 0b111;
        if self.cola_por_seguir.is_empty()
            || (self.motores_vistos != TODOS && self.arranque.elapsed() < Duration::from_secs(20))
        {
            return;
        }
        let ids = std::mem::take(&mut self.cola_por_seguir);
        for i in 0..self.rows.len() {
            if self.rows[i].status == Status::Paused && ids.contains(&self.rows[i].id) {
                self.start_row(i);
            }
        }
    }

    /// Guarda en disco lo que haya cambiado en la cola: enseguida si hay filas
    /// de más o de menos, y si no, una vez por segundo.
    fn guardar_cola(&mut self) {
        let forma = (self.rows.len(), self.next_id);
        if self.cola.is_none() || (forma == self.cola_forma && Instant::now() < self.cola_siguiente) {
            return;
        }
        self.cola_forma = forma;
        self.cola_siguiente = Instant::now() + Duration::from_secs(1);
        let Some(cola) = &mut self.cola else { return };
        if let Some(e) = cola.fallo() {
            // Disco lleno, casi siempre. Se vuelve a intentar, con calma.
            self.cola_siguiente = Instant::now() + Duration::from_secs(30);
            self.cola_aviso = i18n::cola_sin_guardar(self.settings.lang, &e);
        }
        cola.guardar(self.rows.iter().filter_map(|r| r.a_fila(false)));
    }

    /// Cierre ordenado: apunta la cola y PARA lo que esté bajando.
    ///
    /// Lo segundo importa tanto como lo primero. yt-dlp y gallery-dl son
    /// programas aparte, y al cerrar la ventana seguían bajando solos; al
    /// reabrir y continuar, habría dos escribiendo el mismo archivo.
    fn cerrar_cola(&mut self) {
        let activas: std::collections::HashSet<u64> =
            self.rows.iter().filter(|r| r.status.is_active()).map(|r| r.id).collect();
        if let Some(c) = &mut self.cola {
            c.guardar(self.rows.iter().filter_map(|r| r.a_fila(true)));
        }
        self.pause_all();
        // Los motores miran la orden cada 150 ms. El tope es para no dejar la
        // ventana colgada si uno está esperando a un servidor que no contesta.
        let tope = Instant::now() + Duration::from_secs(2);
        while self.rows.iter().any(|r| r.status.is_active()) && Instant::now() < tope {
            while let Ok(ev) = self.rx.try_recv() {
                match ev {
                    Ev::Status(id, st) => {
                        if let Some(i) = self.idx(id) {
                            self.rows[i].status = st;
                        }
                    }
                    Ev::Progress(id, hecho, _) => {
                        if let Some(i) = self.idx(id) {
                            self.rows[i].downloaded = hecho;
                        }
                    }
                    Ev::Size(id, total) => {
                        if let Some(i) = self.idx(id) {
                            self.rows[i].size = total;
                        }
                    }
                    Ev::Renamed(id, nombre) => {
                        if let Some(i) = self.idx(id) {
                            self.rows[i].filename = nombre;
                            self.rows[i].titulo.clear();
                        }
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if let Some(mut c) = self.cola.take() {
            c.guardar(self.rows.iter().filter_map(|r| r.a_fila(activas.contains(&r.id))));
            c.cerrar();
        }
    }

    fn add_plain_urls(&mut self, text: &str) -> usize {
        let mut n = 0;
        let mut ed2k = Vec::new();
        for line in text.lines().map(str::trim).filter(|l| anadir::es_enlace(l)) {
            n += 1;
            if let Some(e) = emule::Enlace::leer(line) {
                ed2k.push(e);
            } else if line.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("ed2k:")) {
                // De un servidor o una lista, o cortado al copiarlo.
                n -= 1;
            } else if line.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("magnet:")) {
                self.view = View::Torrents;
                self.add_torrent(line.to_string());
            } else {
                self.add_url(line, "", "", "", "", "");
            }
        }
        if !ed2k.is_empty() {
            self.emule_pegados(ed2k);
        }
        n
    }

    /// El script dice QUÉ capturó, no a dónde va. Para un post suelto manda el
    /// ajuste, que así se puede cambiar sin reinstalar nada en el navegador.
    fn va_a_rejilla(&self, destino: receiver::Destino) -> bool {
        match destino {
            receiver::Destino::Seleccion => true,
            receiver::Destino::Post => self.settings.post_to_grid,
            receiver::Destino::Cola | receiver::Destino::Auto => false,
        }
    }

    fn import_path(&mut self, path: &std::path::Path) {
        let lang = self.settings.lang;
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("torrent")) {
            self.view = View::Torrents;
            self.add_torrent(path.to_string_lossy().into_owned());
            return;
        }
        let Ok(content) = std::fs::read_to_string(path) else {
            self.toast(i18n::read_error(lang, &path.display().to_string()));
            return;
        };
        if path.extension().map(|e| e.eq_ignore_ascii_case("json")).unwrap_or(false) {
            match serde_json::from_str::<serde_json::Value>(&content) {
                Ok(v) => {
                    let mut n = 0;
                    let a_rejilla = self.va_a_rejilla(receiver::destino_de(&v));
                    let mut elegir = Vec::new();
                    if let Some(videos) = v.get("videos").and_then(|x| x.as_array()) {
                        for vd in videos {
                            let g = |k: &str| vd.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
                            let url = [g("hqUrl"), g("playAddr"), g("downloadAddr"), g("pageUrl")]
                                .into_iter()
                                .find(|u| !u.is_empty())
                                .unwrap_or_default();
                            if url.is_empty() {
                                continue;
                            }
                            n += 1;
                            if a_rejilla {
                                elegir.extend(receiver::leer_uno(vd, &url));
                                continue;
                            }
                            self.add_url(&url, &g("author"), &g("title"), &g("pageUrl"), &g("id"), &g("thumb"));
                        }
                    }
                    // Lo mismo que si el script hubiera podido mandarlo.
                    if !elegir.is_empty() {
                        self.recibir_en_galeria(elegir);
                    }
                    self.toast(i18n::imported_json(lang, n));
                }
                Err(e) => self.toast(i18n::invalid_json(lang, &e.to_string())),
            }
        } else {
            let n = self.add_plain_urls(&content);
            self.toast(i18n::imported_txt(lang, n));
        }
    }

    // -------------------- Motor --------------------

    /// ¿Va otra fila de la cola a escribir `nombre` en esa carpeta? Se compara
    /// la CARPETA y no el autor: con «una carpeta por autor» apagado, todas
    /// comparten la de destino. Sin distinguir mayúsculas, como Windows.
    fn nombre_en_cola(&self, carpeta: &std::path::Path, nombre: &str) -> bool {
        self.rows
            .iter()
            .any(|r| r.filename.eq_ignore_ascii_case(nombre) && self.dir_de(r) == carpeta)
    }

    /// Carpeta de una fila: donde se empezó, o la que toque ahora.
    fn dir_de(&self, r: &Row) -> PathBuf {
        r.dir.clone().unwrap_or_else(|| self.dest_dir(&r.author))
    }

    fn dest_dir(&self, author: &str) -> PathBuf {
        let mut d = PathBuf::from(&self.settings.dest);
        if self.settings.per_author && !author.is_empty() {
            d = d.join(sanitize(author, 60));
        }
        d
    }

    fn start_row(&mut self, i: usize) {
        if self.rows[i].status.is_active() || self.rows[i].status == Status::Done {
            return;
        }
        self.rows[i].repetida = None;
        let dir = self.dir_de(&self.rows[i]);
        // OJO: aquí había un std::fs::create_dir_all, es decir E/S SÍNCRONA en
        // el hilo de la interfaz. Con una fila suelta no se nota; al expandir
        // una carpeta de MEGA se llama 100+ veces seguidas y, con un antivirus
        // inspeccionando cada acceso, la ventana se queda «No responde».
        // La carpeta se crea dentro de la tarea asíncrona, y al llegarle el turno:
        // «Iniciar todo» con miles de filas lanzaba cientos de hilos a la vez.

        // Lo que va a una carpeta de la nube se baja aparte (ver `nube.rs`).
        // Las galerías no: gallery-dl mira en el destino qué tiene ya.
        let aparte = (matches!(self.rows[i].engine, Engine::Http | Engine::YtDlp | Engine::Mega | Engine::FileHost)
            && nube::dentro(&dir, &self.nubes))
        .then(|| Self::en_curso(&dir, &self.rows[i]));

        if let Some(n) = nombre_que_choca(&self.rows, i, |r| self.dir_de(r)) {
            self.rows[i].filename = n;
        }
        let row = &mut self.rows[i];
        row.cancel = Arc::new(AtomicBool::new(false));
        row.status = Status::Waiting;
        row.speed = 0.0;
        row.dir = Some(dir.clone());

        let spec = DlSpec {
            id: row.id,
            url: row.url.clone(),
            page_url: row.page_url.clone(),
            path: aparte.as_ref().unwrap_or(&dir).join(&row.filename),
            entrega: dir.clone(),
            calidad: row.calidad,
            js: self.js.clone(),
            engine: row.engine,
            extra_args: cookie_args(&self.settings),
            ffmpeg: self.ffmpeg_cmd.clone(),
            prefer_bitrate: self.settings.prefer_bitrate,
            cancel: row.cancel.clone(),
            lang: self.settings.lang,
            // La de GoFile manda: la resolvió el hoster para ESE archivo.
            cookie: if row.dl_cookie.is_empty() {
                cookie_descarga(&self.settings, &row.url)
            } else {
                row.dl_cookie.clone()
            },
            // Solo a Hugging Face, y solo si hay token. Mandar una credencial
            // a un host que no la pidió es la clase de descuido que ya rompió
            // los boorus en la v1.7.0.
            auth: {
                let es_hf = host_of(&row.url).is_some_and(|h| {
                    host_matches(&h, "huggingface.co") || host_matches(&h, "hf.co")
                });
                let t = self.settings.hf_token.trim();
                if es_hf && !t.is_empty() { format!("Bearer {t}") } else { String::new() }
            },
            conexiones: self.settings.http_conexiones,
            kemono_preview: self.settings.kemono_preview,
            num_en_post: row.num_en_post,
            audio_url: row.audio_url.clone(),
            orden: row.orden.clone(),
            historial: self.settings.historial,
        };
        let turno = Some(control::cola().pedir(spec.orden.clone()));
        let client = self.client.clone();
        let tx = self.tx.clone();
        let ytdlp = self.ytdlp_cmd.clone();
        let galdl = self.galdl_cmd.clone();
        let cyberdrop = self.cyberdrop_cmd.clone();
        self.rt.spawn(async move {
            let Some(aparte) = aparte else {
                download_task(client, spec, turno, tx, ytdlp, galdl, cyberdrop).await;
                return;
            };
            let id = spec.id;
            // «Hecho» no se dice hasta que está en su sitio. El motor no sabe
            // nada de esto: sus avisos pasan por aquí, y ese se retiene.
            let (tx2, mut rx2) = unbounded_channel::<Ev>();
            let tarea = tokio::spawn(download_task(client, spec, turno, tx2, ytdlp, galdl, cyberdrop));
            let mut hecho = false;
            while let Some(ev) = rx2.recv().await {
                match ev {
                    Ev::Status(_, Status::Done) => hecho = true,
                    otro => {
                        let _ = tx.send(otro);
                    }
                }
            }
            let _ = tarea.await;
            if !hecho {
                return;
            }
            let _ = tx.send(Ev::Status(id, Status::Verifying));
            let (de, a) = (aparte.clone(), dir.clone());
            let r = tokio::task::spawn_blocking(move || nube::trasladar(&de, &a)).await;
            let e = match r {
                Ok(Ok(())) => {
                    let _ = tx.send(Ev::Status(id, Status::Done));
                    return;
                }
                Ok(Err(e)) => e.to_string(),
                Err(e) => e.to_string(),
            };
            let _ = tx.send(Ev::ErrorDetail(id, i18n::nube_sin_mover(i18n::lang(), &e, &aparte.display().to_string())));
            let _ = tx.send(Ev::Status(id, Status::Error(msg_lang("no se ha podido mover a la nube", "could not be moved to the cloud folder").into())));
        });
    }

    fn start_all(&mut self) {
        let idxs: Vec<usize> = self
            .rows
            .iter()
            .enumerate()
            // Lo que ya se bajó espera a que se diga: ver `avisos_de_cola`.
            .filter(|(_, r)| matches!(r.status, Status::Queued | Status::Paused) && r.repetida.is_none())
            .map(|(i, _)| i)
            .collect();
        let n = idxs.len();
        for i in idxs {
            self.start_row(i);
        }
        if n > 0 {
            let msg = i18n::starting(self.settings.lang, n);
            self.toast(msg);
        }
    }

    fn pause_all(&mut self) {
        for r in &mut self.rows {
            if r.status.is_active() {
                r.cancel.store(true, Ordering::Relaxed);
            }
        }
    }

    fn retry_failed(&mut self) {
        let idxs: Vec<usize> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| matches!(r.status, Status::Error(_)))
            .map(|(i, _)| i)
            .collect();
        for i in idxs {
            self.rows[i].status = Status::Queued;
            self.rows[i].downloaded = 0;
            self.rows[i].error_full.clear();
            self.start_row(i);
        }
    }

    fn clear_done(&mut self) {
        self.rows.retain(|r| r.status != Status::Done);
    }

    // -------------------- Eventos --------------------

    /// Lo que hay que hacer se vea o no la ventana (ver `ventana`).
    fn trabajar(&mut self, ctx: &egui::Context) {
        self.drain_events(ctx);
        self.guardar_cola();
        self.seguir_cola();
        self.atender_torrents();
        self.atender_emule();
        self.atender_control(ctx);
    }

    fn drain_events(&mut self, ctx: &egui::Context) {
        let mut clip_batch: Vec<String> = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                Ev::Status(id, st) => {
                    if let Some(i) = self.idx(id) {
                        self.rows[i].status = st;
                        if let Status::Error(e) = &self.rows[i].status {
                            if let Some(que) = fallo_de_carpeta(e).or_else(|| fallo_de_carpeta(&self.rows[i].error_full)) {
                                let entero = if self.rows[i].error_full.is_empty() { e.clone() } else { self.rows[i].error_full.clone() };
                                self.rows[i].error_full = format!("{que}\n\n{entero}");
                                self.rows[i].status = Status::Error(que.into());
                                self.rows[i].dir = None;
                            }
                        }
                        // Parada, con error o comprobándose, ya no baja nada:
                        // si no, el total de arriba la seguía contando.
                        if self.rows[i].status != Status::Downloading {
                            self.rows[i].speed = 0.0;
                        }
                        if self.rows[i].status == Status::Done && self.rows[i].size > 0 {
                            self.rows[i].downloaded = self.rows[i].size;
                        }
                        if matches!(self.rows[i].status, Status::Done | Status::Error(_)) {
                            self.fila_acabada(i);
                        }
                    }
                }
                Ev::Size(id, sz) => {
                    if let Some(i) = self.idx(id) {
                        self.rows[i].size = sz;
                    }
                }
                Ev::Progress(id, done, speed) => {
                    if let Some(i) = self.idx(id) {
                        self.rows[i].downloaded = done;
                        self.rows[i].speed = speed;
                        // yt-dlp ya está transfiriendo: pasa de "resolviendo" a "descargando"
                        if self.rows[i].status == Status::Resolving && done > 0 {
                            self.rows[i].status = Status::Downloading;
                        }
                    }
                }
                Ev::Clipboard(links) => clip_batch.extend(links),
                Ev::ReceivedTorrent(ruta) => {
                    self.view = View::Torrents;
                    self.add_torrent(ruta);
                }
                Ev::Received(items, destino) => {
                    // Los magnet van al motor BitTorrent, no a la cola HTTP.
                    // Es la vía por la que llega un clic en un magnet cuando la
                    // app ya estaba abierta (la lanza forward_to_running_instance).
                    let (magnets, links): (Vec<_>, Vec<_>) = items
                        .into_iter()
                        .partition(|i| i.url.to_ascii_lowercase().starts_with("magnet:"));
                    for m in magnets {
                        self.view = View::Torrents;
                        self.add_torrent(m.url);
                    }
                    let items = links;

                    if self.va_a_rejilla(destino) && !items.is_empty() {
                        self.recibir_en_galeria(items);
                    } else {
                        let before = self.rows.len();
                        for it in &items {
                            self.add_url(&it.url, &it.author, &it.title, &it.page_url, &it.id, &it.thumb);
                        }
                        let added = self.rows.len() - before;
                        if added > 0 {
                            let msg = i18n::received(self.settings.lang, added);
                            self.toast(msg);
                            if self.settings.auto_start_clipboard {
                                self.start_all();
                            }
                        }
                    }
                }
                Ev::GalFiles(id, n, name) => {
                    if let Some(i) = self.idx(id) {
                        self.rows[i].gal_files = n;
                        self.rows[i].gal_current = name;
                        if self.rows[i].status == Status::Resolving {
                            self.rows[i].status = Status::Downloading;
                        }
                    }
                }
                Ev::Titulo(id, titulo) => {
                    if let Some(i) = self.idx(id) {
                        self.rows[i].titulo = titulo;
                    }
                }
                Ev::Calidades(n, r) => self.recibir_calidades(n, r),
                Ev::Llavero(a) => self.recibir_llavero(a),
                Ev::ProxyProbado(r) => {
                    self.proxy_probando = false;
                    self.proxy_dice = Some(r);
                }
                Ev::Nubes(n) => self.nubes = Arc::new(n),
                Ev::Js(m) => {
                    self.js = m;
                    self.js_installing = false;
                }
                Ev::JsProgress(p) => {
                    self.js_installing = true;
                    self.js_progress = p;
                }
                Ev::JsError(e) => {
                    self.js_installing = false;
                    let msg = i18n::install_error(self.settings.lang, "Deno", &e);
                    self.toast(msg);
                }
                Ev::ErrorDetail(id, detail) => {
                    if let Some(i) = self.idx(id) {
                        self.rows[i].error_full = detail;
                    }
                }
                Ev::Renamed(id, nombre) => {
                    if let Some(i) = self.idx(id) {
                        self.rows[i].filename = nombre;
                        self.rows[i].titulo.clear();
                    }
                }
                Ev::Toast(msg) => self.toast(msg),
                Ev::CookieFallback => {
                    let msg = t(self.settings.lang, "toast.cookie_fallback");
                    self.toast(msg);
                }
                Ev::DisableCookies => {
                    // Las cookies del navegador no son legibles (App-Bound Encryption
                    // u otro fallo): se desactivan para no reintentar en cada descarga.
                    if self.settings.use_browser_cookies {
                        self.settings.use_browser_cookies = false;
                        let msg = t(self.settings.lang, "toast.cookies_disabled");
                        self.toast(msg);
                    }
                }
                Ev::YtDlp(cmd) => {
                    self.motores_vistos |= 0b001;
                    if let Ok(mut m) = MOTORES.lock() {
                        m.1 = cmd.clone();
                    }
                    self.ytdlp_ok = Some(cmd.is_some());
                    self.ytdlp_cmd = cmd;
                    self.ytdlp_installing = false;
                }
                Ev::YtDlpProgress(p) => {
                    self.ytdlp_installing = true;
                    self.ytdlp_progress = p;
                }
                Ev::YtDlpError(e) => {
                    self.ytdlp_installing = false;
                    let msg = i18n::install_error(self.settings.lang, "yt-dlp", &e);
                    self.toast(msg);
                }
                Ev::GalDl(cmd) => {
                    self.motores_vistos |= 0b010;
                    // Cuántos días tiene el binario integrado. Se mide aquí,
                    // una vez, y no en cada fotograma de Ajustes.
                    self.galdl_edad_dias = cmd
                        .as_deref()
                        .filter(|c| *c != "gallery-dl")
                        .and_then(|c| std::fs::metadata(c).ok())
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.elapsed().ok())
                        .map(|d| d.as_secs() / 86_400);
                    if let Ok(mut m) = MOTORES.lock() {
                        m.0 = cmd.clone();
                    }
                    self.galdl_version = None;
                    if let Some(c) = cmd.clone() {
                        let tx = self.tx.clone();
                        self.rt.spawn(async move {
                            let _ = tx.send(Ev::GalDlVersion(galdl_version_de(&c).await));
                        });
                    }
                    self.galdl_cmd = cmd;
                    self.galdl_installing = false;
                }
                Ev::GalDlVersion(v) => self.galdl_version = v,
                Ev::GalDlUltima(v) => self.galdl_ultima = v,
                Ev::GalDlProgress(p) => {
                    self.galdl_installing = true;
                    self.galdl_progress = p;
                }
                Ev::GalDlError(e) => {
                    self.galdl_installing = false;
                    let msg = i18n::install_error(self.settings.lang, "gallery-dl", &e);
                    self.toast(msg);
                }
                Ev::Ffmpeg(cmd) => {
                    self.motores_vistos |= 0b100;
                    self.ffmpeg_cmd = cmd;
                    self.ffmpeg_installing = false;
                }
                Ev::FfmpegProgress(p) => {
                    self.ffmpeg_installing = true;
                    self.ffmpeg_progress = p;
                }
                Ev::FfmpegError(e) => {
                    self.ffmpeg_installing = false;
                    let msg = i18n::install_error(self.settings.lang, "ffmpeg", &e);
                    self.toast(msg);
                }
                Ev::ProfileEntries(entries) => {
                    self.profile_analyzing = false;
                    let n = entries.len();
                    self.profile_entries = entries;
                    let msg = i18n::profile_analyzed(self.settings.lang, n);
                    self.toast(msg);
                }
                Ev::ProfileError(e) => {
                    self.profile_analyzing = false;
                    let msg = i18n::profile_error(self.settings.lang, &e);
                    self.toast(msg);
                }
                Ev::Thumb(id, None) => {
                    self.thumbs_pending.remove(&id);
                    self.thumbs_malas.insert(id);
                }
                Ev::Thumb(id, Some(img)) => {
                    self.thumbs_pending.remove(&id);
                    let tex = ctx.load_texture(
                        format!("thumb_{id}"),
                        img,
                        egui::TextureOptions::LINEAR,
                    );
                    self.thumbs.insert(id, tex);
                }
                Ev::FileHostResolved(id, items) => {
                    // La fila del hoster se sustituye por una fila HTTP por
                    // archivo resuelto; se heredan autor y carpeta de la origen.
                    let (author, page_url, dir, en) = match self.idx(id) {
                        Some(i) => {
                            let r = &self.rows[i];
                            (r.author.clone(), r.page_url.clone(), r.dir.clone(), self.dir_de(r))
                        }
                        None => continue,
                    };
                    self.rows.retain(|r| r.id != id);
                    let n = items.len();
                    let mut new_ids = Vec::new();
                    // Dos con el mismo nombre en la misma carpeta escribirían en
                    // el mismo `.part`. Sin mayúsculas: para Windows son iguales.
                    let clave = |d: PathBuf, n: &str| d.join(n).to_string_lossy().to_lowercase();
                    let mut hay: std::collections::HashSet<String> =
                        self.rows.iter().map(|r| clave(self.dir_de(r), &r.filename)).collect();
                    for it in items {
                        // Evitar duplicados si ya estaba en cola
                        if self.rows.iter().any(|r| r.url == it.url) {
                            continue;
                        }
                        let name = sanitize_conservando_ext(&it.filename, 150);
                        let va = en.join(&it.carpeta);
                        let name = (1..).map(|n| numerado(&name, n)).find(|n| hay.insert(clave(va.clone(), n))).unwrap_or(name);
                        self.push_row(&it.url, &page_url, &author, it.engine, name, "", &it.cookie);
                        if let Some(r) = self.rows.last_mut() {
                            r.dir = if it.carpeta.as_os_str().is_empty() { dir.clone() } else { Some(va) };
                        }
                        new_ids.push(self.next_id);
                    }
                    // Arrancar de inmediato lo resuelto (el usuario ya dio a iniciar)
                    for id in new_ids {
                        if let Some(i) = self.idx(id) {
                            self.start_row(i);
                        }
                    }
                    self.toast(i18n::host_resolved(self.settings.lang, n));
                }
                Ev::Cyberdrop(cmd) => {
                    self.cyberdrop_cmd = cmd;
                    self.cyberdrop_installing = false;
                }
                Ev::CyberdropProgress(p) => {
                    self.cyberdrop_installing = true;
                    self.cyberdrop_progress = p;
                }
                Ev::CyberdropError(e) => {
                    self.cyberdrop_installing = false;
                    let msg = i18n::install_error(self.settings.lang, "cyberdrop-dl", &e);
                    self.toast(msg);
                }
                Ev::TorrentContenido(c) => self.torrent_contenido(*c),
                Ev::TorrentVpn(cual, esta) if cual == self.settings.torrent.adaptador => {
                    if !esta {
                        self.torrent_ui.sin_vpn = true;
                        // La sesión ya está cerrada: sus botones no harían nada, y lo
                        // que se añadiera con ella no llegaba a ninguna parte.
                        if self.torrent_client.take().is_some() {
                            self.torrent_soltar_sesion();
                        }
                    } else if self.torrent_ui.sin_vpn {
                        self.torrent_ui.sin_vpn = false;
                        self.reabrir_torrents();
                    }
                }
                Ev::TorrentVpn(..) => {}
                Ev::Emule(vez, v) => self.emule.llega(vez, v),
                Ev::EmuleKad(vez, v) => self.emule.llega_kad(vez, v),
                Ev::Novedad(v, cuando) => self.novedad(v, cuando),
                Ev::EmuleFin(vez, r) => self.emule.termina(vez, r),
                Ev::TorrentClientReady(c, recordados) => {
                    self.torrent_ui.sin_vpn = false;
                    for inner in recordados {
                        let id = self.next_torrent_id;
                        self.next_torrent_id += 1;
                        self.torrents.push(torrents::Handle { id, inner, name: "torrent".into() });
                    }
                    if c.perdidos > 0 {
                        self.toast(i18n::torrents_perdidos(c.perdidos));
                    }
                    self.torrent_client = Some(c);
                    for de in std::mem::take(&mut self.torrent_ui.pendientes) {
                        self.add_torrent(de);
                    }
                }
                // Ya estaba en la lista (de la sesión anterior, casi siempre):
                // pedirlo otra vez es querer que siga, no tenerlo dos veces.
                Ev::TorrentAdded(_, handle, _)
                    if self.torrents.iter().any(|t| t.inner.info_hash() == handle.info_hash()) =>
                {
                    if let Some(c) = self.torrent_client.clone() {
                        self.rt.spawn(async move { c.resume(&handle).await });
                    }
                    self.toast(t(self.settings.lang, "torrent.ya_estaba"));
                }
                Ev::TorrentAdded(id, handle, name) => {
                    self.torrents.push(torrents::Handle { id, inner: handle, name });
                    self.toast(t(self.settings.lang, "torrent.added"));
                }
                Ev::TorrentError(e) => {
                    self.toast(i18n::torrent_error(self.settings.lang, &e));
                }
                Ev::GalleryResults(_, _, epoch) if epoch != self.gallery_epoch => {}
                Ev::GalleryError(_, epoch) if epoch != self.gallery_epoch => {}
                Ev::GalleryDone(epoch) if epoch != self.gallery_epoch => {}
                Ev::GalleryDone(_) => {
                    self.gallery_flujo = false;
                    self.gallery_loading = false;
                    self.gallery_prefetching = false;
                }
                Ev::GalleryNotice(_, epoch) if epoch != self.gallery_epoch => {}
                Ev::GalleryNotice(msg, _) => self.gallery_aviso = msg,
                Ev::ThreadsSigue(_, epoch) if epoch != self.gallery_epoch => {}
                Ev::ThreadsSigue(sigue, _) => self.threads_sigue = sigue,
                Ev::GalleryResults(items, page, _) => {
                    self.gallery_loading = false;
                    // En flujo lo apaga `GalleryDone`: aquí el extractor sigue
                    // recorriendo y decir que ha acabado sería mentir.
                    if !self.gallery_flujo {
                        self.gallery_prefetching = false;
                    }
                    self.gallery_page = page;

                    // Encadenar la siguiente página en silencio. Se hace ANTES
                    // de mover `items`, y solo si esta tanda trajo algo: una
                    // página vacía significa que el perfil se acabó.
                    if !items.is_empty() && self.gallery_prefetch_left > 0 {
                        // El epoch NO se toca en ninguna de las dos ramas: esta
                        // página pertenece a la misma búsqueda y sus resultados
                        // deben acumularse, no reemplazar.
                        if v2ph::is_v2ph(&self.gallery_url) {
                            self.gallery_prefetch_left -= 1;
                            self.gallery_prefetching = true;
                            self.rt.spawn(browse_v2ph(
                                self.client.clone(),
                                self.gallery_url.clone(),
                                page + 1,
                                self.settings.v2ph_session.clone(),
                                self.settings.cookies_file.clone(),
                                navegador_cookies(&self.settings),
                                ua_efectivo(&self.settings),
                                self.tx.clone(),
                                self.gallery_epoch,
                            ));
                        } else if let Some(prog) = self.galdl_cmd.clone() {
                            self.gallery_prefetch_left -= 1;
                            self.gallery_prefetching = true;
                            self.rt.spawn(browse_gallery(
                                prog,
                                self.gallery_url.clone(),
                                page + 1,
                                per_page_de(&self.gallery_url),
                                cookie_args(&self.settings),
                                self.tx.clone(),
                                self.gallery_epoch,
                                self.gallery_cancel.clone(),
                            ));
                        }
                    }

                    if items.is_empty() && page > 1 {
                        self.toast(t(self.settings.lang, "gal.no_more"));
                    } else if page > 1 {
                        // «Cargar más» AÑADE. Reemplazar perdía lo ya marcado y
                        // además invalidaba las miniaturas ya descargadas.
                        self.gallery_items.extend(items);
                    } else {
                        // Una lista vacía en la primera página NO puede quedarse
                        // en silencio: el usuario ve la pantalla igual que antes
                        // y no sabe si falló, si está cargando o si no hay nada.
                        // En Instagram la causa casi siempre es la sesión.
                        // Kemono no pasa por gallery-dl ni pide sesión, y
                        // Threads tampoco: su tarjeta y su aviso ya dicen lo
                        // que pasa.
                        if items.is_empty()
                            && !kemono::es_kemono(&self.gallery_url)
                            && !is_threads(&self.gallery_url)
                            && !ehentai::es_ehentai(&self.gallery_url)
                        {
                            self.toast(t(self.settings.lang, "gal.empty"));
                        }
                        self.gallery_items = items;
                        self.gallery_thumbs.clear();
                        self.gallery_pending.clear();
                        self.gallery_failed.clear();
                    }
                }
                Ev::DetectedUa(ua) => {
                    self.settings.user_agent = ua;
                    self.toast(t(self.settings.lang, "set.ua_detected"));
                }
                Ev::V2phLogin(r) => {
                    self.v2ph_busy = false;
                    // La contraseña se borra pase lo que pase, también si falla
                    self.v2ph_pass.clear();
                    match r {
                        Ok((usuario, cookie)) => {
                            self.settings.v2ph_user = usuario;
                            self.settings.v2ph_session = cookie;
                            self.toast(t(self.settings.lang, "v2ph.ok"));
                        }
                        Err(e) => {
                            self.settings.v2ph_session.clear();
                            self.toast(e);
                        }
                    }
                }
                Ev::ThumbFailed(idx, es_perfil) => {
                    if es_perfil {
                        self.profile_pending.remove(&idx);
                        self.profile_failed.insert(idx);
                    } else {
                        self.gallery_pending.remove(&idx);
                        self.gallery_failed.insert(idx);
                    }
                }
                Ev::ProfileThumb(idx, img) => {
                    self.profile_pending.remove(&idx);
                    let tex =
                        ctx.load_texture(format!("prof_{idx}"), img, egui::TextureOptions::LINEAR);
                    self.profile_thumbs.insert(idx, tex);
                }
                // ÉPOCA OBLIGATORIA EN LOS DOS.
                //
                // Estos eventos solo llevan un ÍNDICE, y un índice no
                // significa nada por sí solo: el 7 de un listado y el 7 del
                // siguiente son cosas distintas. Sin esta guarda, una
                // miniatura que llegaba tarde del listado anterior se pintaba
                // encima del elemento 7 del nuevo — y el resultado era una
                // rejilla con las FECHAS de un creador y las IMÁGENES de otro.
                Ev::GalleryDims(_, _, _, ep) if ep != self.gallery_epoch => {}
                Ev::GalleryThumb(_, _, ep) if ep != self.gallery_epoch => {}
                Ev::GalleryDims(idx, w, h, _) => {
                    // Solo si el extractor no las sabía. Un dato medido por
                    // nosotros no debe pisar al que vino de la fuente.
                    if let Some(it) = self.gallery_items.get_mut(idx) {
                        // En un vídeo lo que se ha decodificado es la PORTADA,
                        // no el vídeo. Enseñar «360×640» al lado de un 1080p
                        // sería mentir, así que se deja en blanco.
                        if it.width == 0 && it.height == 0 && !it.is_video {
                            it.width = w;
                            it.height = h;
                        }
                    }
                }
                Ev::GalleryInfo(_, _, ep) if ep != self.gallery_epoch => {}
                Ev::GalleryInfo(idx, info, _) => {
                    self.gallery_info_vuelo = self.gallery_info_vuelo.saturating_sub(1);
                    if let (Some(it), Some(info)) = (self.gallery_items.get_mut(idx), info) {
                        // Lo que se enseña es lo que se va a bajar; las dos
                        // versiones, al pasar el ratón.
                        let foto = &info.foto;
                        let original = foto.original.as_ref().unwrap_or(&foto.web);
                        let baja = if info.con_sesion { original } else { &foto.web };
                        (it.width, it.height, it.filesize) = (baja.ancho, baja.alto, baja.bytes);
                        if !info.con_sesion && foto.original.is_some() {
                            it.ext = ehentai::extension(&foto.web.url).unwrap_or_else(|| "webp".into());
                        }
                        it.description = i18n::eh_foto(self.settings.lang, foto);
                    }
                }
                Ev::GalleryThumb(idx, img, _) => {
                    self.gallery_pending.remove(&idx);
                    let tex = ctx.load_texture(
                        format!("gal_{idx}"),
                        img,
                        egui::TextureOptions::LINEAR,
                    );
                    self.gallery_thumbs.insert(idx, tex);
                }
                Ev::GalleryError(msg, _) => {
                    self.gallery_flujo = false;
                    self.gallery_loading = false;
                    // Si lo que ha fallado es una página que nadie pidió y ya
                    // hay resultados en pantalla, se corta la cadena y se calla.
                    // Sacar un error rojo por algo que el usuario no ha hecho,
                    // teniendo delante una rejilla que funciona, solo asusta.
                    if self.gallery_prefetching && !self.gallery_items.is_empty() {
                        self.gallery_prefetching = false;
                        self.gallery_prefetch_left = 0;
                    } else {
                        // El texto íntegro se queda en la vista; el toast avisa
                        self.gallery_error = msg.clone();
                        self.toast(msg.lines().next().unwrap_or("").to_string());
                    }
                }
                Ev::BooruResults(posts, epoch) if epoch != self.booru_epoch => {
                    // Respuesta de una búsqueda ya descartada: se ignora sin
                    // tocar el indicador de carga, que pertenece a la actual.
                    let _ = posts;
                }
                // Resultados de una búsqueda que ya no interesa.
                Ev::ArtistasAviso(_, _, ep) if ep != self.art_epoch => {}
                Ev::ArtistasAviso(a, completo, _) => {
                    self.art_aviso = a;
                    self.art_aviso_ok = completo;
                }
                Ev::ArtistasAlias(_, ep) if ep != self.art_epoch => {}
                Ev::ArtistasAlias(v, _) => self.art_alias = v,
                Ev::ArtistasProgreso(_, _, ep) if ep != self.art_epoch => {}
                Ev::ArtistasProgreso(p, total, _) => {
                    self.art_progreso = (p, total);
                }
                Ev::ArtistasListos(_, ep) | Ev::ArtistasError(_, ep) if ep != self.art_epoch => {}
                Ev::ArtistasListos(v, _) => {
                    self.art_buscando = false;
                    self.art_error.clear();
                    self.art_lista = v;
                    self.art_thumbs.clear();
                    self.art_pidiendo.clear();
                    if self.art_lista.is_empty() {
                        self.art_error = t(self.settings.lang, "art.none").to_string();
                    }
                }
                Ev::ArtistasError(e, _) => {
                    self.art_buscando = false;
                    self.art_lista.clear();
                    self.art_error = e;
                }
                Ev::ArtThumb(h, img) => {
                    self.art_pidiendo.remove(&h);
                    let tex =
                        ctx.load_texture(format!("art_{h}"), img, egui::TextureOptions::LINEAR);
                    self.art_thumbs.insert(h, tex);
                }
                // Exploración vieja: llegó tarde y las carpetas ya cambiaron.
                Ev::FondosEncontrados(_, ep) if ep != self.bg_escaneo_epoch => {}
                Ev::FondosEncontrados(v, _) => {
                    self.bg_escaneando = false;
                    self.bg_lista = v;
                    self.bg_indice = 0;
                    // Que la primera imagen entre en el siguiente frame.
                    self.bg_cambio = None;
                }
                Ev::KemonoCreadores(_, _, ep) | Ev::KemonoError(_, ep) if ep != self.kemono_epoch => {}
                Ev::KemonoCreadores(sitio, lista, _) => {
                    self.kemono_cargando = false;
                    self.kemono_error.clear();
                    self.kemono_creadores.insert(sitio, lista);
                    self.buscar_creadores_kemono();
                }
                Ev::KemonoError(e, _) => {
                    self.kemono_cargando = false;
                    self.kemono_error = e;
                }
                Ev::BooruError(_, epoch) if epoch != self.booru_epoch => {}
                Ev::BooruResults(posts, _) => {
                    self.booru_searching = false;
                    self.booru_error.clear();
                    self.booru_thumb_fallos = (0, String::new());
                    let n = posts.len();
                    self.booru_posts = posts;
                    // Las miniaturas de la búsqueda anterior ya no sirven
                    self.booru_thumbs.clear();
                    self.booru_pending.clear();
                    self.toast(i18n::booru_found(self.settings.lang, n));
                }
                Ev::BooruError(e, _) => {
                    self.booru_searching = false;
                    // Además del aviso pasajero, se GUARDA. El toast dura
                    // cuatro segundos y luego la pestaña quedaba en blanco sin
                    // nada que explicara por qué: parecía que la búsqueda no
                    // había llegado a hacerse. Todas las demás vistas de la
                    // aplicación conservan su error a la vista; esta no.
                    self.booru_error = e.clone();
                    // Un error nuevo invalida el detalle del anterior: dejarlo
                    // sería enseñar el registro de otra búsqueda.
                    self.galdl_verbose.clear();
                    self.toast(i18n::booru_error(self.settings.lang, &e));
                }
                Ev::BooruThumbFallo(m) => {
                    self.booru_thumb_fallos.0 += 1;
                    if self.booru_thumb_fallos.1.is_empty() {
                        self.booru_thumb_fallos.1 = m;
                    }
                }
                Ev::GaldlVerbose(t) => {
                    self.galdl_verbose_corriendo = false;
                    self.galdl_verbose = t;
                }
                Ev::BooruThumb(id, img) => {
                    self.booru_pending.remove(&id);
                    let tex = ctx.load_texture(
                        format!("booru_{id}"),
                        img,
                        egui::TextureOptions::LINEAR,
                    );
                    self.booru_thumbs.insert(id, tex);
                }
            }
        }
        if !clip_batch.is_empty() {
            let before = self.rows.len();
            for l in &clip_batch {
                self.add_url(l, "", "", "", "", "");
            }
            let added = self.rows.len() - before;
            if added > 0 {
                let msg = i18n::clip_captured(self.settings.lang, added);
                self.toast(msg);
                if self.settings.auto_start_clipboard {
                    self.start_all();
                }
            }
        }
    }
}

// ============================= Descarga =============================

#[derive(Clone)]
struct DlSpec {
    id: u64,
    url: String,
    page_url: String,
    path: PathBuf,
    /// Carpeta donde acabará. Casi siempre la de `path`; otra si va a la nube.
    entrega: PathBuf,
    calidad: Calidad,
    js: Option<motor_js::Motor>,
    engine: Engine,
    extra_args: Vec<String>,
    ffmpeg: Option<String>,
    /// Ver `Settings::prefer_bitrate`
    prefer_bitrate: bool,
    cancel: Arc<AtomicBool>,
    lang: Lang,
    /// Cookie de descarga (GoFile); vacía si no aplica
    cookie: String,
    /// Valor de `Authorization`, ya montado. Vacío si no aplica.
    ///
    /// La POLÍTICA de a quién se le manda vive donde se construye el `DlSpec`,
    /// no aquí: `try_http` solo pone la cabecera si viene. Así el motor no
    /// repite comprobaciones de host, y añadir otro sitio con token no obliga
    /// a tocarlo.
    auth: String,
    /// Conexiones simultáneas para ESTE archivo. 1 = comportamiento clásico.
    ///
    /// Viaja en el `DlSpec` y no se lee de los ajustes dentro del motor: así
    /// una descarga en marcha no cambia de estrategia a mitad porque el
    /// usuario haya movido el deslizador.
    conexiones: u8,
    /// Ver `Settings::kemono_preview`. Viaja en el spec por el mismo motivo
    /// que `conexiones`: una descarga en marcha no cambia de criterio a mitad.
    kemono_preview: bool,
    /// Ver `Row::num_en_post`.
    num_en_post: u32,
    /// Ver `Row::audio_url`.
    audio_url: String,
    /// Ver `Row::orden`.
    orden: Arc<AtomicI64>,
    /// Ver `Settings::historial`.
    historial: bool,
}

/// Espera turno para bajar. `None` = no hay que seguir, y ya se ha dicho por qué.
async fn reservar_hueco(turno: Option<control::Turno>, spec: &DlSpec, tx: &UnboundedSender<Ev>) -> Option<control::Hueco> {
    let mut turno = turno.unwrap_or_else(|| control::cola().pedir(spec.orden.clone()));
    let hueco = loop {
        // Se puede esperar horas, si es por el horario: la pausa tiene que
        // notarse también aquí.
        match tokio::time::timeout(Duration::from_millis(200), &mut turno).await {
            Ok(Ok(h)) => break h,
            // Los huecos son del programa entero y no se cierran nunca.
            Ok(Err(_)) => return None,
            Err(_) if spec.cancel.load(Ordering::Relaxed) => {
                let _ = tx.send(Ev::Status(spec.id, Status::Paused));
                return None;
            }
            Err(_) => {}
        }
    };
    if spec.cancel.load(Ordering::Relaxed) {
        let _ = tx.send(Ev::Status(spec.id, Status::Paused));
        return None;
    }
    if let Some(dir) = spec.path.parent() {
        let _ = tokio::fs::create_dir_all(dir).await;
    }
    Some(hueco)
}

/// `esperar`, hasta que se pulse Pausa: `None`. Sin esto, con un servidor que
/// se queda callado no se miraba la pausa hasta que volvía a decir algo.
async fn o_pausa<F: std::future::Future>(cancel: &AtomicBool, esperar: F) -> Option<F::Output> {
    let pausada = async {
        while !cancel.load(Ordering::Relaxed) {
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    };
    tokio::select! {
        biased;
        r = esperar => Some(r),
        () = pausada => None,
    }
}

/// Lleva la cuenta de los intentos de una descarga. Los que han avanzado no
/// gastan: un archivo de horas por una línea que se corta cada poco acababa en
/// error a la tercera, aunque cada vez bajara cientos de megas.
struct Intentos {
    part: PathBuf,
    mayor: u64,
    fallos: u32,
}

impl Intentos {
    fn de(ruta: &std::path::Path) -> Self {
        let part = PathBuf::from(format!("{}.part", ruta.display()));
        Intentos { mayor: Self::van(&part), part, fallos: 0 }
    }

    /// Cuánto hay bajado. Por trozos, el `.part` mide lo que el final desde el
    /// principio: lo dice su estado.
    fn van(part: &std::path::Path) -> u64 {
        let tramos = std::fs::read_to_string(ruta_estado(part)).ok().and_then(|t| parsear_estado(&t, t.lines().nth(1)?.trim().parse().ok()?));
        tramos.map_or_else(|| std::fs::metadata(part).map_or(0, |m| m.len()), |v| v.iter().map(|(i, c, _)| c - i).sum())
    }

    /// Ha fallado otra vez: cuántas van seguidas sin avanzar, o `None` si ya son
    /// demasiadas. Contra el MÁXIMO visto: quien no sabe reanudar empieza de cero
    /// cada vez, y bajar siempre lo mismo no es avanzar.
    fn otro(&mut self) -> Option<u32> {
        let van = Self::van(&self.part);
        self.fallos = if van > self.mayor { 1 } else { self.fallos + 1 };
        self.mayor = self.mayor.max(van);
        (self.fallos < MAX_RETRIES).then_some(self.fallos)
    }
}

/// Espera a que MEGA vuelva a dar datos, si no los da. `false` = el usuario ha
/// pulsado Pausa.
///
/// Por la hora del reloj y no contando: si el ordenador se suspende, al
/// despertar ya habrá pasado.
async fn esperar_cupo(spec: &DlSpec, tx: &UnboundedSender<Ev>) -> bool {
    let mut dicho = None;
    while let Some(h) = mega::cupo_hasta() {
        if dicho != Some(h) {
            dicho = Some(h);
            let _ = tx.send(Ev::Status(spec.id, Status::Cupo(h)));
        }
        if mega::sleep_cancellable(Duration::from_secs(1), &spec.cancel).await {
            let _ = tx.send(Ev::Status(spec.id, Status::Paused));
            return false;
        }
    }
    if dicho.is_some() {
        let _ = tx.send(Ev::Status(spec.id, Status::Waiting));
    }
    true
}

#[allow(clippy::too_many_arguments)]
async fn download_task(
    client: reqwest::Client,
    mut spec: DlSpec,
    // Pedido al iniciarla. Pedirlo aquí daría el primer hueco a la que antes
    // arranque, no a la primera de la lista. `None` = se pide ahora.
    mut turno: Option<control::Turno>,
    tx: UnboundedSender<Ev>,
    ytdlp: Option<String>,
    galdl: Option<String>,
    cyberdrop: Option<String>,
) {
    // MEGA va aparte: cuando se agota el cupo hay que esperar horas, y
    // esperar sin soltar el hueco pararía todas las demás descargas.
    if spec.engine == Engine::Mega {
        if mega::cupo_hasta().is_some() {
            turno = None;
        }
        while esperar_cupo(&spec, &tx).await {
            let Some(_hueco) = reservar_hueco(turno.take(), &spec, &tx).await else { return };
            // Puede haberse agotado mientras se esperaba el hueco.
            if mega::cupo_hasta().is_none() && !run_mega(&red::vigente(&client), &mut spec, &tx).await {
                return;
            }
        }
        return;
    }
    // 1fichier solo da un archivo a la vez. Se espera ANTES de pedir el hueco:
    // con él en la mano, tres de estos paraban la cola entera.
    let mut _uno = None;
    if spec.engine == Engine::FileHost && hosters::de_uno_en_uno(&spec.url) {
        _uno = hosters::turno_libre();
        if _uno.is_none() {
            turno = None;
            let Some(t) = o_pausa(&spec.cancel, hosters::turno()).await else {
                let _ = tx.send(Ev::Status(spec.id, Status::Paused));
                return;
            };
            _uno = t;
        }
    }
    let Some(_permit) = reservar_hueco(turno, &spec, &tx).await else { return };

    if spec.engine == Engine::YtDlp && es_enlace_corto(&spec.url) {
        let _ = tx.send(Ev::Status(spec.id, Status::Resolving));
        if let Some(Some(u)) = o_pausa(&spec.cancel, abrir_enlace_corto(&client, &spec.url)).await {
            if engine_for_url(&u) == Engine::GalleryDl {
                spec.engine = Engine::GalleryDl;
            }
            spec.url = u;
        }
    }

    match spec.engine {
        Engine::YtDlp => {
            run_ytdlp(&spec, &spec.url.clone(), &tx, ytdlp.as_deref()).await;
            return;
        }
        Engine::GalleryDl => {
            run_gallerydl(&spec, &spec.url.clone(), &tx, galdl.as_deref(), None).await;
            return;
        }
        Engine::FileHost => {
            run_filehost(&client, &spec, &tx, galdl.as_deref()).await;
            return;
        }
        Engine::Cyberdrop => {
            run_cyberdrop(&spec, &spec.url.clone(), &tx, cyberdrop.as_deref()).await;
            return;
        }
        Engine::Mega | Engine::Http => {}
    }

    let _ = tx.send(Ev::Status(spec.id, Status::Downloading));
    let mut last_err = String::new();
    let mut expired = false;

    // E-Hentai: lo encolado es la página de la foto, no la imagen.
    if ehentai::es_foto(&spec.url) {
        ehentai_red::descargar(&client, spec, &tx).await;
        return;
    }

    // Kemono/Coomer van por su propio camino: original con su redirección y
    // sus cookies, disyuntor de caídas y vista previa de respaldo. Ver
    // `run_kemono_archivo`.
    if kemono::es_archivo(&spec.url) {
        run_kemono_archivo(&client, spec, &tx).await;
        return;
    }

    // Variantes de calidad: se intenta primero el original sin procesar
    // (sin marca de agua, resolución completa) y se va bajando.
    let variants = quality_variants(&spec.url);

    'outer: for (vi, variant) in variants.iter().enumerate() {
        let is_last = vi + 1 == variants.len();
        let vspec = DlSpec { url: variant.clone(), ..spec.clone() };

        let mut intentos = Intentos::de(&spec.path);
        loop {
            match try_http(&client, &vspec, &tx).await {
                Ok(HttpOutcome::Done) => {
                    // Vídeo a máxima calidad en dos pistas: falta el audio.
                    if !spec.audio_url.is_empty() {
                        anadir_audio(&client, &spec, &tx).await;
                    }
                    let _ = tx.send(Ev::Status(spec.id, Status::Done));
                    return;
                }
                Ok(HttpOutcome::Cancelled) => {
                    let _ = tx.send(Ev::Status(spec.id, Status::Paused));
                    return;
                }
                Ok(HttpOutcome::Expired(code)) => {
                    last_err = format!("HTTP {code}");
                    // Variante no disponible: probar la siguiente sin reintentos
                    if !is_last {
                        continue 'outer;
                    }
                    expired = true;
                    break 'outer;
                }
                Err(e) => {
                    last_err = e.to_string();
                    let Some(van) = intentos.otro() else { break };
                    // Un 429 es «vuelve más tarde», y 1,2 s no es más
                    // tarde para un servidor de ficheros que cuenta las
                    // conexiones por dirección, como los de Kemono.
                    let ms = if last_err.contains("429") { 8000 } else { 1200 };
                    if mega::sleep_cancellable(Rechazo::espera_tras(&e, Duration::from_millis(ms * van as u64)), &spec.cancel).await {
                        let _ = tx.send(Ev::Status(spec.id, Status::Paused));
                        return;
                    }
                }
            }
        }
        if !is_last {
            continue;
        }
    }

    // Respaldo por URL de página, SOLO si algún motor la soporta.
    // Antes se mandaba siempre a yt-dlp, que con douyin.com/note/… responde
    // «Unsupported URL» y ocultaba el error real del enlace directo.
    if !spec.page_url.is_empty() && (expired || !last_err.is_empty()) {
        // Patreon: el enlace nuevo sale de la API, no de la página (que es un
        // desafío de Cloudflare para gallery-dl). Se vuelve a entrar con el
        // enlace fresco y SIN `page_url`, para que un segundo fallo no pueda
        // encadenar reintentos sin fin. El permiso del semáforo se suelta
        // antes: con una sola conexión permitida, pedir otro sin soltar este
        // sería esperarse a uno mismo.
        if patreon_post_id(&spec.page_url).is_some() {
            if let Some(nueva) = patreon_url_fresca(&spec).await {
                let spec2 = DlSpec { url: nueva, page_url: String::new(), ..spec.clone() };
                drop(_permit);
                Box::pin(download_task(client, spec2, None, tx, ytdlp, galdl, cyberdrop)).await;
                return;
            }
        }
        // Threads, igual: el enlace nuevo sale de leer otra vez su post, que
        // es lo que hizo la rejilla. Ningún motor externo tiene extractor.
        if is_threads(&spec.page_url) {
            if let Some((nueva, audio)) = threads_url_fresca(&client, &spec).await {
                let spec2 = DlSpec { url: nueva, audio_url: audio, page_url: String::new(), ..spec.clone() };
                drop(_permit);
                Box::pin(download_task(client, spec2, None, tx, ytdlp, galdl, cyberdrop)).await;
                return;
            }
        }
        match fallback_engine(&spec.page_url) {
            Some(Engine::YtDlp) => {
                run_ytdlp(&spec, &spec.page_url.clone(), &tx, ytdlp.as_deref()).await;
                return;
            }
            Some(Engine::GalleryDl) if galdl.is_some() => {
                let rango = rango_respaldo(&spec.page_url, spec.num_en_post);
                run_gallerydl(&spec, &spec.page_url.clone(), &tx, galdl.as_deref(), rango).await;
                return;
            }
            _ => {} // ningún motor la soporta: se informa del error original
        }
    }

    // Un 401/403 de Hugging Face tiene una causa concreta y repetida, y
    // «HTTP 403» a secas no la menciona.
    if es_huggingface(&spec.url) && (last_err.contains("401") || last_err.contains("403")) {
        last_err.push_str(msg_lang(
            "\n\nHugging Face deja LISTAR los archivos de un modelo con licencia, pero no \
             descargarlos. Abre su página en el navegador, pulsa «Agree and access repository» \
             con la MISMA cuenta del token, y pon ese token en Ajustes → Hugging Face.",
            "\n\nHugging Face lets you LIST the files of a gated model but not download them. \
             Open its page in the browser, press «Agree and access repository» with THE SAME \
             account as the token, and set that token in Settings → Hugging Face.",
        ));
    }
    let mut short: String = last_err.chars().take(60).collect();
    if let Some((corto, largo)) = expired.then(|| por_que_no_esta(&last_err, &spec.url, &spec.page_url)).flatten() {
        short = format!("{short} · {corto}");
        last_err = format!("{last_err}\n\n{largo}");
    }
    let _ = tx.send(Ev::ErrorDetail(spec.id, last_err));
    let _ = tx.send(Ev::Status(spec.id, Status::Error(short)));
}

/// Qué significa un 403, 404 o 410 y qué hacer: en breve para la fila, y entero
/// para el detalle. `None` si no se puede decir nada seguro.
fn por_que_no_esta(error: &str, url: &str, pagina: &str) -> Option<(&'static str, &'static str)> {
    // Lo que añaden las redes a los enlaces que solo valen unas horas.
    const FIRMAS: &[&str] =
        &["expires=", "x-expires=", "expire=", "oe=", "token-time=", "x-amz-expires=", "exp=", "hdnts="];
    let consulta = url.split_once('?').map_or("", |(_, q)| q).to_ascii_lowercase();
    let firmado = consulta.split('&').any(|p| FIRMAS.iter().any(|f| p.starts_with(f)));
    if firmado || (!pagina.is_empty() && pagina != url && error.contains("403")) {
        return Some((
            msg_lang("enlace caducado", "link expired"),
            msg_lang(
                "El enlace ha caducado: muchos sitios los dan para unas horas. Vuelve a analizar la página de donde salió y añádelo otra vez.",
                "The link has expired: many sites hand them out for a few hours only. Analyse the page it came from again and add it once more.",
            ),
        ));
    }
    (error.contains("404") || error.contains("410")).then(|| {
        (
            msg_lang("ya no está", "no longer there"),
            msg_lang("El archivo ya no está en el servidor.", "The file is no longer on the server."),
        )
    })
}

enum HttpOutcome {
    Done,
    Cancelled,
    Expired(u16),
}

/// Carpeta de donde salen los GIF de la pestaña de apoyo: `tips/` junto al
/// ejecutable. Deliberadamente NO se incrustan en el binario ni se publican en
/// el repositorio: así cada quien pone los suyos sin redistribuir obra ajena.
fn tips_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("tips")))
        .unwrap_or_else(|| PathBuf::from("tips"))
}

/// Elige un GIF al azar de `tips/` y decodifica sus fotogramas.
///
/// Sin dependencia de números aleatorios: basta con los nanosegundos del reloj
/// como semilla, que para elegir una imagen sobra.
fn load_random_tip_gif(ctx: &egui::Context) -> Vec<(egui::TextureHandle, f32)> {
    use image::AnimationDecoder;

    let dir = tips_dir();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .map(|e| e.eq_ignore_ascii_case("gif"))
                .unwrap_or(false)
        })
        .collect();
    if files.is_empty() {
        return Vec::new();
    }
    files.sort(); // orden estable antes de sortear

    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as usize)
        .unwrap_or(0);
    let path = &files[seed % files.len()];

    let Ok(file) = std::fs::File::open(path) else { return Vec::new() };
    let Ok(decoder) = image::codecs::gif::GifDecoder::new(std::io::BufReader::new(file)) else {
        return Vec::new();
    };
    let Ok(frames) = decoder.into_frames().collect_frames() else { return Vec::new() };

    frames
        .into_iter()
        .enumerate()
        // Tope de fotogramas: un GIF largo no debe llenar la memoria de vídeo
        .take(120)
        .filter_map(|(i, f)| {
            let (num, den) = f.delay().numer_denom_ms();
            // Muchos GIF declaran 0 ms; los navegadores usan 100 ms en ese caso
            let ms = if den == 0 { 100.0 } else { num as f32 / den as f32 };
            let secs = if ms < 10.0 { 0.1 } else { ms / 1000.0 };
            let buf = f.into_buffer();
            let (w, h) = buf.dimensions();
            if w == 0 || h == 0 {
                return None;
            }
            let img = egui::ColorImage::from_rgba_unmultiplied(
                [w as usize, h as usize],
                buf.as_raw(),
            );
            Some((
                ctx.load_texture(format!("tip_{i}"), img, egui::TextureOptions::NEAREST),
                secs,
            ))
        })
        .collect()
}

/// Limita cuántas miniaturas se piden a la vez, en toda la aplicación.
///
/// Cuatro simultáneas es el punto en que ningún CDN de booru protesta. Con las
/// 40 de golpe que se lanzaban antes, cada sitio reaccionaba distinto: Danbooru
/// devolvía una página de bloqueo en todas, yande.re dejaba pasar dos o tres,
/// y AIBooru o Safebooru lo aguantaban. Ese «depende del booru» era, en el
/// fondo, un problema de ritmo, no de compatibilidad.
fn thumb_gate() -> &'static Arc<Semaphore> {
    static G: std::sync::OnceLock<Arc<Semaphore>> = std::sync::OnceLock::new();
    // Ocho a la vez. Las portadas salen del CDN (scontent.cdninstagram.com,
    // sinaimg.cn…), NO de la API con límite de ritmo, así que aquí el freno no
    // protegía de nada y con 150 elementos en pantalla se notaba.
    G.get_or_init(|| Arc::new(Semaphore::new(8)))
}

/// Referer del sitio al que pertenece un CDN de booru. Varios lo comprueban
/// para evitar el hotlinking.
fn booru_referer(url: &str) -> &'static str {
    let u = url.to_ascii_lowercase();
    if u.contains("donmai.us") {
        "https://danbooru.donmai.us/"
    } else if u.contains("aibooru") {
        "https://aibooru.online/"
    } else if u.contains("yande.re") {
        "https://yande.re/"
    } else if u.contains("konachan") {
        "https://konachan.com/"
    } else if u.contains("e621") || u.contains("e926") {
        "https://e621.net/"
    } else if u.contains("safebooru") {
        "https://safebooru.org/"
    } else if u.contains("gelbooru") {
        "https://gelbooru.com/"
    } else {
        ""
    }
}

/// Escribe el archivo temporal de credenciales para gallery-dl.
///
/// En Unix se crea con permisos **0600** (solo el propietario lee y escribe)
/// ANTES de volcar el contenido, para que no exista ni un instante con permisos
/// abiertos. En Windows va en la carpeta de datos de la app, dentro del perfil
/// del usuario, que ya hereda una ACL restringida a ese usuario.
async fn write_booru_auth(json: &str) -> Option<PathBuf> {
    let dir = ytdlp_dir();
    tokio::fs::create_dir_all(&dir).await.ok()?;
    let path = dir.join("booru-auth.json");

    #[cfg(unix)]
    {
        // `mode()` lo aporta el propio tokio::fs::OpenOptions en Unix; el trait
        // de std sobraba y solo generaba un aviso en Linux y macOS.
        use tokio::io::AsyncWriteExt;
        let mut f = tokio::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)
            .await
            .ok()?;
        f.write_all(json.as_bytes()).await.ok()?;
        f.flush().await.ok()?;
    }
    #[cfg(not(unix))]
    {
        tokio::fs::write(&path, json).await.ok()?;
    }
    Some(path)
}

/// Lanza `gallery-dl -j` para listar posts SIN descargarlos.
///
/// `--range` pagina: 40 resultados por página. Es el mismo binario que ya usa
/// la app para descargar galerías, así que no añade ninguna dependencia nueva.
/// Ejecuta un motor capturando su salida, CON LÍMITE DE TIEMPO.
///
/// `Command::output()` no tiene tope: si gallery-dl se queda esperando a un
/// booru que no responde, o reintentando internamente tras un bloqueo por
/// ritmo, la tarea no termina nunca. Como el evento de resultado nunca llega,
/// la interfaz se queda con el indicador girando para siempre y no hay forma
/// de recuperarse salvo reiniciar. Es el mismo patrón de fallo mudo que ya
/// apareció en MEGA: algo que no vuelve y nadie lo cuenta.
///
/// Al agotarse el plazo se mata el ÁRBOL de procesos, no solo el hijo:
/// gallery-dl es un empaquetado PyInstaller y deja un nieto de Python vivo si
/// se termina únicamente el lanzador.
/// Ejecuta un proceso leyendo su stdout LÍNEA A LÍNEA, y llama a `por_linea`
/// con cada una según llega. Las de stderr van a `por_aviso`, también según
/// llegan, y se devuelven además todas juntas al final.
///
/// La diferencia con `run_capture_timeout` no es de estilo: aquella espera a
/// que el proceso termine para entregar nada, y con un listado en flujo eso
/// anularía la ventaja entera. Aquí cada línea se entrega en cuanto gallery-dl
/// la escribe, así que la rejilla se llena mientras el extractor sigue
/// trabajando.
///
/// EL PLAZO ES DE INACTIVIDAD, NO TOTAL. Antes era total: cinco minutos desde
/// el arranque, aunque gallery-dl estuviera entregando resultados sin parar.
/// Un perfil grande de Instagram —seis a doce segundos entre peticiones— o de
/// X se cortaba a los cinco minutos. Y como el corte salía con el mismo tipo
/// de error que «Detener», el que llama lo descartaba en silencio: la rejilla
/// se quedaba a medias y el indicador de «trayendo más» girando para siempre.
/// Ahora cuenta el tiempo desde la última línea, de stdout o de stderr, y el
/// corte por plazo sale como `TimedOut`, distinto de la parada (`Interrupted`).
///
/// LAS ESPERAS DECLARADAS NO SON INACTIVIDAD. Cuando X o Instagram limitan las
/// peticiones, gallery-dl lo anuncia por stderr —«Waiting for 15 minutes until
/// 13:45:12 (rate limit)»— y se queda dormido hasta esa hora. Tras un aviso
/// así se concede `espera_declarada` en vez de `inactividad`: matarlo a los
/// cinco minutos de una espera de quince tiraba un listado que iba a seguir.
///
/// EL BUCLE NO ESPERA DIRECTAMENTE SOBRE `next_line`. Un `select!` que cancela
/// una lectura a medias puede perder lo que llevaba en el búfer, así que las
/// líneas viajan por canales —cuya recepción sí es segura de cancelar— y el
/// bucle principal alterna entre recibirlas y comprobar la parada y el plazo.
async fn run_lineas_timeout<F, G>(
    mut cmd: tokio::process::Command,
    inactividad: Duration,
    espera_declarada: Duration,
    cancelar: Option<Arc<AtomicBool>>,
    mut por_linea: F,
    mut por_aviso: G,
) -> std::io::Result<(std::process::ExitStatus, String)>
where
    F: FnMut(&str),
    G: FnMut(&str),
{
    use tokio::io::{AsyncBufReadExt, BufReader};

    cmd.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    // Unix: grupo de procesos propio, o `kill_tree` no alcanza al nieto (ver
    // ytdlp_exec): sin él, el grupo que mata no existe y solo moría el cargador.
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }
    let mut child = cmd.spawn()?;
    let salida = child.stdout.take();
    let errores = child.stderr.take();

    // stderr en su propia tarea: hay que drenarlo mientras tanto o el hijo se
    // bloquearía al llenar la tubería. Cada línea se reenvía al bucle (para
    // los avisos y para contar actividad) y se acumula para devolverla entera.
    let (etx, mut erx) = unbounded_channel::<String>();
    let t_err = tokio::spawn(async move {
        let mut s = String::new();
        if let Some(h) = errores {
            let mut lineas = BufReader::new(h).lines();
            while let Ok(Some(l)) = lineas.next_line().await {
                s.push_str(&l);
                s.push('\n');
                let _ = etx.send(l);
            }
        }
        s
    });

    let (ltx, mut lrx) = unbounded_channel::<String>();
    tokio::spawn(async move {
        let Some(h) = salida else { return };
        let mut lineas = BufReader::new(h).lines();
        while let Ok(Some(l)) = lineas.next_line().await {
            if ltx.send(l).is_err() {
                break;
            }
        }
    });

    let abortar = |kind: std::io::ErrorKind, motivo: &'static str, es: &'static str| {
        std::io::Error::new(kind, if i18n::lang() == i18n::Lang::Es { es } else { motivo })
    };
    let mut ultima = Instant::now();
    let mut margen = inactividad;
    let mut stdout_abierto = true;
    let mut stderr_abierto = true;

    loop {
        tokio::select! {
            linea = lrx.recv(), if stdout_abierto => match linea {
                Some(l) => {
                    ultima = Instant::now();
                    margen = inactividad;
                    por_linea(&l);
                }
                // stdout cerrado: el proceso ha terminado de escribir.
                None => stdout_abierto = false,
            },
            linea = erx.recv(), if stderr_abierto => match linea {
                Some(l) => {
                    ultima = Instant::now();
                    margen = if es_espera_declarada(&l) { espera_declarada } else { inactividad };
                    por_aviso(&l);
                }
                None => stderr_abierto = false,
            },
            _ = tokio::time::sleep(Duration::from_millis(200)) => {}
        }
        // Se mata el ÁRBOL, no solo el proceso: gallery-dl es Python y puede
        // tener hijos propios, y matar solo al padre dejaría al nieto pidiendo
        // páginas sin que nadie escuche la respuesta.
        if cancelar.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
            kill_tree(&mut child).await;
            let _ = child.wait().await;
            return Err(abortar(std::io::ErrorKind::Interrupted, "search stopped", "búsqueda detenida"));
        }
        if !stdout_abierto {
            if let Some(estado) = child.try_wait()? {
                return Ok((estado, t_err.await.unwrap_or_default()));
            }
        }
        if ultima.elapsed() >= margen {
            kill_tree(&mut child).await;
            let _ = child.wait().await;
            return Err(abortar(
                std::io::ErrorKind::TimedOut,
                "no output for too long",
                "demasiado tiempo sin respuesta",
            ));
        }
    }
}

/// ¿Es una línea de gallery-dl anunciando que se queda esperando por límite
/// de peticiones? Su formato, en `extractor/common.py:wait`:
/// `Waiting for 15 minutes until 13:45:12 (rate limit)`, y en Instagram
/// `… (429 Too Many Requests)`.
fn es_espera_declarada(linea: &str) -> bool {
    linea.contains("Waiting for ") && linea.contains(" until ")
}

/// La hora hasta la que espera, tal como la escribe gallery-dl («13:45:12»).
fn hora_de_espera(linea: &str) -> Option<String> {
    let resto = linea.split(" until ").nth(1)?;
    let hora: String = resto.chars().take_while(|c| c.is_ascii_digit() || *c == ':').collect();
    (hora.len() >= 5).then_some(hora)
}

async fn run_capture_timeout(
    mut cmd: tokio::process::Command,
    limite: Duration,
    cancelar: Option<Arc<AtomicBool>>,
) -> std::io::Result<(std::process::ExitStatus, String, String)> {
    use tokio::io::AsyncReadExt;

    cmd.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    // Unix: grupo de procesos propio, o `kill_tree` no alcanza al nieto (ver
    // ytdlp_exec), que además mantendría abierta la tubería que se espera abajo.
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }
    let mut child = cmd.spawn()?;
    let mut so = child.stdout.take();
    let mut se = child.stderr.take();

    // Las tuberías se drenan en paralelo: si se llenan, el hijo se bloquea
    // escribiendo y el tope de tiempo saltaría por un motivo equivocado.
    let t_out = tokio::spawn(async move {
        let mut s = String::new();
        if let Some(h) = so.as_mut() {
            let _ = h.read_to_string(&mut s).await;
        }
        s
    });
    let t_err = tokio::spawn(async move {
        let mut s = String::new();
        if let Some(h) = se.as_mut() {
            let _ = h.read_to_string(&mut s).await;
        }
        s
    });

    let fin = Instant::now() + limite;
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        // Parada pedida por el usuario. Se mata el ÁRBOL, no solo el proceso:
        // gallery-dl es Python y puede tener hijos propios, y matar solo al
        // padre dejaría al nieto pidiendo páginas a Facebook sin que nadie
        // escuche la respuesta.
        if cancelar.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
            kill_tree(&mut child).await;
            let _ = child.wait().await;
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                msg_lang("búsqueda detenida", "search stopped"),
            ));
        }
        if Instant::now() >= fin {
            kill_tree(&mut child).await;
            let _ = child.wait().await;
            // LO QUE YA HABÍA DICHO NO SE TIRA.
            //
            // Antes se devolvía «el motor no respondió a tiempo» y punto: todo
            // lo que el motor hubiera escrito antes de que lo matáramos se
            // perdía. Y ahí es donde está siempre la causa —un 403, un desafío,
            // un reintento en bucle—, así que el diagnóstico quedaba reducido a
            // «tardó mucho», que no dice nada. Al matar el árbol las tuberías
            // se cierran y los lectores terminan, así que basta con esperarlos.
            let err = t_err.await.unwrap_or_default();
            let cola: Vec<&str> = err
                .lines()
                .filter(|l| !l.trim().is_empty())
                .rev()
                .take(3)
                .collect();
            let detalle = if cola.is_empty() {
                msg_lang(
                    "(el motor no llegó a decir nada antes de agotar el plazo)",
                    "(the engine said nothing before it ran out of time)",
                )
                .to_string()
            } else {
                cola.into_iter().rev().collect::<Vec<_>>().join(" | ")
            };
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!(
                    "{} — {detalle}",
                    msg_lang("el motor no respondió a tiempo", "the engine did not respond in time")
                ),
            ));
        }
        tokio::time::sleep(Duration::from_millis(120)).await;
    };

    Ok((
        status,
        t_out.await.unwrap_or_default(),
        t_err.await.unwrap_or_default(),
    ))
}

/// Repite UNA búsqueda con el registro detallado de gallery-dl.
///
/// Solo a petición del usuario y con `--range 1-1`: pedir una sola entrada
/// basta para ver el intercambio HTTP entero y es lo más suave que se le puede
/// hacer a un sitio que acaba de fallar.
///
/// `-v` escribe por la salida de errores cada petición, cada respuesta y cada
/// cabecera. Ahí dentro van la cookie y la autorización, así que **nada de
/// esto se enseña sin pasar antes por `redactar_verbose`**.
#[allow(clippy::too_many_arguments)]
async fn galdl_verbose(
    program: String,
    url: String,
    auth_cfg: Option<String>,
    cookies: Vec<String>,
    ua: String,
    ipv4: bool,
    tx: UnboundedSender<Ev>,
) {
    let cfg_path = match &auth_cfg {
        Some(json) => write_booru_auth(json).await,
        None => None,
    };
    let mut cmd = tokio::process::Command::new(&program);
    utf8_env(&mut cmd);
    cmd.args(["-j", "-v", "--range", "1-1", "--no-download"]);
    // Las mismas condiciones que la búsqueda real: un reintento que salga por
    // otro camino describiría un fallo distinto del que se investiga.
    if ipv4 {
        cmd.args(["-o", "source-address=0.0.0.0"]);
    }
    if !cookies.is_empty() {
        cmd.args(&cookies);
    }
    if !ua.trim().is_empty() {
        cmd.args(["--user-agent", ua.trim()]);
    }
    if let Some(p) = &cfg_path {
        cmd.arg("-c").arg(p);
    }
    cmd.arg("--").arg(&url);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }

    // SE LEE EN FLUJO, NO CON `output()`.
    //
    // `output()` espera a que el proceso TERMINE. Si se cuelga, al agotarse el
    // plazo se pierde todo lo que ya había escrito — y esta función existe
    // precisamente para recoger eso. La primera versión hacía justo eso y dejó
    // un informe vacío en el único caso que importaba: `gallery-dl -v` imprime
    // su versión, su configuración y CADA reintento de conexión antes de
    // colgarse, y ahí estaba la respuesta.
    cmd.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    // Unix: grupo propio, para que el plazo mate también al nieto (ver kill_tree).
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }
    let mut hijo = match cmd.spawn() {
        Ok(h) => h,
        Err(e) => {
            let _ = tx.send(Ev::GaldlVerbose(format!("no se pudo lanzar gallery-dl: {e}")));
            return;
        }
    };
    let mut lineas: Vec<String> = Vec::new();
    {
        use tokio::io::AsyncBufReadExt;
        let err = hijo.stderr.take();
        let out = hijo.stdout.take();
        let (tx_l, mut rx_l) = tokio::sync::mpsc::unbounded_channel::<String>();
        // `-v` escribe el registro por la salida de ERRORES y los resultados
        // por la normal. Las dos interesan, y en el mismo orden en que salen.
        if let Some(e) = err {
            let tx_l = tx_l.clone();
            tokio::spawn(async move {
                let mut l = tokio::io::BufReader::new(e).lines();
                while let Ok(Some(x)) = l.next_line().await {
                    if tx_l.send(x).is_err() {
                        break;
                    }
                }
            });
        }
        if let Some(o) = out {
            let tx_l = tx_l.clone();
            tokio::spawn(async move {
                let mut l = tokio::io::BufReader::new(o).lines();
                while let Ok(Some(x)) = l.next_line().await {
                    if tx_l.send(x).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx_l);
        let plazo = tokio::time::sleep(Duration::from_secs(60));
        tokio::pin!(plazo);
        loop {
            tokio::select! {
                l = rx_l.recv() => match l {
                    Some(l) => lineas.push(l),
                    None => break,
                },
                _ = &mut plazo => {
                    // El plazo NO tira lo recogido: se anota y se conserva.
                    lineas.push(msg_lang(
                        "— plazo de 60 s agotado; esto es lo que llegó a decir —",
                        "— 60 s deadline reached; this is what it managed to say —",
                    ).to_string());
                    break;
                }
            }
        }
    }
    kill_tree(&mut hijo).await;
    if let Some(p) = &cfg_path {
        let _ = tokio::fs::remove_file(p).await;
    }

    let texto = if lineas.is_empty() {
        msg_lang(
            "gallery-dl no llegó a escribir ni una línea. Eso no es lentitud del sitio: \
             ni siquiera arrancó el registro.",
            "gallery-dl did not write a single line. That is not the site being slow: \
             the log never even started.",
        )
        .to_string()
    } else {
        lineas.join("\n")
    };
    let _ = tx.send(Ev::GaldlVerbose(redactar_verbose(&texto)));
}

/// Quita del registro detallado todo lo que sea un secreto.
///
/// `-v` vuelca las cabeceras enteras, y ahí van la cookie de sesión y la
/// autorización básica —que es el usuario y la clave de API en base64—. Un
/// registro pensado para pegarse en un informe de fallo NO puede llevarlas.
fn redactar_verbose(texto: &str) -> String {
    let mut fuera = String::with_capacity(texto.len());
    for linea in texto.lines() {
        let bajo = linea.to_ascii_lowercase();
        let sensible = ["cookie", "authorization", "api_key", "api-key", "set-cookie"]
            .iter()
            .any(|k| bajo.contains(k));
        if sensible {
            // Se conserva el NOMBRE de la cabecera —saber que iba una
            // autorización es el dato útil; su valor, nunca— pero SOLO si la
            // línea tiene forma de cabecera.
            //
            // La versión anterior cortaba por el primer `:` sin comprobarlo, y
            // una línea como `api_key=SECRETO` no tiene ninguno: el «nombre»
            // pasaba a ser la línea entera, secreto incluido. Lo cazó su
            // propio test antes de compilar.
            let cabecera = linea
                .split_once(':')
                .map(|(n, _)| {
                    let n = n.trim();
                    !n.is_empty()
                        && n.len() <= 40
                        && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                })
                .unwrap_or(false);
            if cabecera {
                let nombre = linea.split(':').next().unwrap_or("").trim();
                fuera.push_str(&format!("{nombre}: <redactado>"));
            } else {
                // Sin forma de cabecera no hay parte segura que salvar.
                fuera.push_str("<línea redactada>");
            }
        } else {
            fuera.push_str(linea);
        }
        fuera.push('\n');
    }
    // Últimas líneas: el final es donde está el fallo, y un volcado entero no
    // cabe en la pantalla ni en un informe.
    let lineas: Vec<&str> = fuera.lines().collect();
    let desde = lineas.len().saturating_sub(60);
    lineas[desde..].join("\n")
}

/// Prueba de conexión por capas contra un sitio.
///
/// POR QUÉ EXISTE. «No respondió en 45 s» junta en un mismo mensaje cuatro
/// averías que se arreglan de formas distintas:
///
/// 1. El nombre no se resuelve, o resuelve a una dirección falsa → DNS.
/// 2. Resuelve bien pero el puerto 443 no abre → cortafuegos, ruta o antivirus.
/// 3. Abre pero el saludo TLS falla → certificados, o algo interceptando.
/// 4. Todo va y el sitio contesta un error → ahí sí, credenciales o permisos.
///
/// Sin separarlas se buscó el fallo en las cookies, en el User-Agent, en la
/// clave de API y en el proxy del sistema. Ninguna era. Esta función lo dice
/// en cuatro líneas, y usa el cliente NATIVO de Rust: si el resultado difiere
/// de lo que hace gallery-dl, eso también es un dato —señalaría al binario de
/// Python y no a la red.
async fn probar_conexion(client: &reqwest::Client, host: &str) -> Vec<String> {
    let mut pasos = Vec::new();
    let es = i18n::lang() == i18n::Lang::Es;

    // 1. DNS. Se enseñan las direcciones: una respuesta como 0.0.0.0 o
    //    127.0.0.1 delata un filtro de contenido en el resolutor.
    let t0 = std::time::Instant::now();
    let ips: Vec<String> = match tokio::net::lookup_host(format!("{host}:443")).await {
        Ok(it) => it.map(|a| a.ip().to_string()).collect(),
        Err(e) => {
            pasos.push(format!("1) DNS: {} — {e}", if es { "FALLA" } else { "FAILED" }));
            return pasos;
        }
    };
    if ips.is_empty() {
        pasos.push(format!("1) DNS: {}", if es { "sin direcciones" } else { "no addresses" }));
        return pasos;
    }
    pasos.push(format!("1) DNS: {} ({} ms)", ips.join(", "), t0.elapsed().as_millis()));

    // 2. TCP, PROBANDO IPv4 E IPv6 POR SEPARADO.
    //
    // Aquí está el fallo que costó dos días. Un sitio detrás de Cloudflare
    // publica direcciones de las dos familias, y Windows resuelve poniendo las
    // IPv6 DELANTE. Si la red no tiene salida IPv6 —lo normal en muchas casas—
    // un cliente que pruebe en orden se queda esperando hasta agotar el plazo.
    //
    // Los navegadores no caen porque implementan «Happy Eyeballs» (RFC 8305):
    // lanzan las dos a la vez y se quedan con la que conteste. La librería
    // `requests` de Python, que es la que usa gallery-dl, NO lo hace.
    //
    // Y por eso Gelbooru y yande.re funcionaban: no están detrás de Cloudflare
    // y solo tienen IPv4, así que no hay nada que probar en el orden malo.
    let mut ok4 = false;
    let mut ok6 = false;
    let mut hay6 = false;
    for ip in &ips {
        let v6 = ip.contains(':');
        if v6 {
            hay6 = true;
        }
        if (v6 && ok6) || (!v6 && ok4) {
            continue;
        }
        let dir = if v6 { format!("[{ip}]:443") } else { format!("{ip}:443") };
        let t1 = std::time::Instant::now();
        let r = tokio::time::timeout(Duration::from_secs(6), tokio::net::TcpStream::connect(&dir)).await;
        let fam = if v6 { "IPv6" } else { "IPv4" };
        match r {
            Ok(Ok(_)) => {
                if v6 {
                    ok6 = true;
                } else {
                    ok4 = true;
                }
                pasos.push(format!("2) TCP {fam} {ip}: OK ({} ms)", t1.elapsed().as_millis()));
            }
            Ok(Err(e)) => pasos.push(format!(
                "2) TCP {fam} {ip}: {} — {e}",
                if es { "RECHAZADO" } else { "REFUSED" }
            )),
            Err(_) => pasos.push(format!(
                "2) TCP {fam} {ip}: {}",
                if es { "SIN RESPUESTA en 6 s" } else { "NO ANSWER in 6 s" }
            )),
        }
    }
    if hay6 && !ok6 && ok4 {
        // El veredicto, escrito para que no haga falta interpretarlo.
        pasos.push(if es {
            "\n➤ DIAGNÓSTICO: este sitio publica IPv6, tu red NO tiene salida IPv6, y Windows \
             prueba primero las IPv6. El navegador lo disimula porque lanza las dos a la vez; \
             gallery-dl no. Activa «Forzar IPv4» en Ajustes → Red."
                .to_string()
        } else {
            "\n\u{27a4} DIAGNOSIS: this site publishes IPv6, your network has NO IPv6 route, and \
             Windows tries IPv6 first. Your browser hides it by racing both at once; gallery-dl \
             does not. Turn on «Force IPv4» in Settings \u{2192} Network."
                .to_string()
        });
    }
    if !ok4 && !ok6 {
        return pasos;
    }

    // 3 y 4. TLS y HTTP, con el cliente nativo.
    let t2 = std::time::Instant::now();
    let url = format!("https://{host}/");
    match tokio::time::timeout(Duration::from_secs(15), client.get(&url).send()).await {
        Ok(Ok(r)) => pasos.push(format!(
            "3) HTTPS: {} ({} ms)",
            r.status().as_u16(),
            t2.elapsed().as_millis()
        )),
        Ok(Err(e)) => pasos.push(format!("3) HTTPS: {} — {e}", if es { "FALLA" } else { "FAILED" })),
        Err(_) => pasos.push(if es {
            "3) HTTPS: sin respuesta en 15 s, aunque el TCP sí abría".to_string()
        } else {
            "3) HTTPS: no answer in 15 s, even though TCP did open".to_string()
        }),
    }
    pasos
}

/// Cambia una URL de colección de Patreon por la del creador, si hace falta.
///
/// Devuelve la original cuando no es una colección o cuando no se puede
/// averiguar la campaña: fallar hacia lo de antes es mejor que no listar nada.
///
/// Las cookies salen de los argumentos que ya lleva gallery-dl —`--cookies
/// <archivo>`— para no tener que pasar los ajustes hasta aquí y para que las
/// dos vías usen exactamente la misma sesión.
async fn patreon_resolver_coleccion(url: String, cookies: &[String]) -> String {
    let Some(coleccion) = patreon_coleccion_id(&url) else {
        return url;
    };
    let cliente = match red::constructor()
        .connect_timeout(Duration::from_secs(10))
        .build()
    {
        Ok(c) => c,
        Err(_) => return url,
    };
    let api = format!("https://www.patreon.com/api/collection/{coleccion}");
    let mut req = cliente.get(&api).header(reqwest::header::USER_AGENT, UA);
    // `--cookies <ruta>`: se lee el archivo y se filtra por dominio, igual que
    // en el resto de la aplicación. Una colección privada no se lista sin esto.
    if let Some(h) = patreon_cookie_header(cookies).await {
        req = req.header(reqwest::header::COOKIE, h);
    }
    let Ok(r) = tokio::time::timeout(Duration::from_secs(15), req.send()).await else {
        return url;
    };
    let Ok(r) = r else { return url };
    if !r.status().is_success() {
        return url;
    }
    let Ok(txt) = r.text().await else { return url };
    match patreon_campaign_de_json(&txt) {
        Some(c) => patreon_url_por_creador(&c, &coleccion),
        None => url,
    }
}

/// User-Agent de la app de Android, que es el que su API acepta sin discutir.
/// Es el mismo que usa gallery-dl para Patreon.
const PATREON_UA: &str = "Patreon/126.24.0.9 (Android; Android 14; Scale/2.10)";

/// Cabecera `Cookie` para patreon.com sacada de los argumentos `--cookies`.
///
/// Se comparte entre el resolutor de colecciones y el de posts: los dos hablan
/// con la API y los dos necesitan la sesión para ver contenido de pago.
async fn patreon_cookie_header(cookies: &[String]) -> Option<String> {
    // Por `sesion_nativa`: cookies.txt, Firefox leído aquí, o Chromium a
    // través de los motores. ESTE ERA EL AGUJERO: antes solo se miraba el
    // cookies.txt, y con la casilla «usar cookies del navegador» marcada los
    // resolutores de Patreon salían SIN sesión. Un post de pago que el usuario
    // tiene pagado volvía como `current_user_can_view: false` y la aplicación
    // respondía «bloqueado por nivel» con la sesión a un palmo.
    sesion_nativa("patreon.com", cookies).await
}

/// Lista los archivos de UN post de Patreon hablando con su API.
///
/// POR QUÉ NO LO HACE gallery-dl. Su `PatreonPostExtractor` no usa la API:
/// descarga el HTML del post y busca dentro `window.patreon = {"bootstrap":…}`.
/// Patreon ya no sirve esa página así, y el resultado es este —comprobado con
/// `-v`, sin cookies y con otro creador, así que no depende de la sesión—:
///
/// ```text
/// [patreon][debug] JSONDecodeError: Expecting value: line 1 column 1 (char 0)
/// "error": "AbortExtraction", "message": "Unable to extract bootstrap data"
/// ```
///
/// Y CON sesión es peor, porque no avisa: el `except KeyError` de su código
/// hace `return ()`, de modo que termina con código 0, sin errores ni avisos y
/// con `[]` por toda salida. Desde fuera es indistinguible de un post vacío.
///
/// El listado del creador sí funciona porque ese sí va por la API. Así que
/// aquí se hace lo mismo para un post suelto: `/api/posts/{id}`, que devuelve
/// cada archivo con su `download_url`, sus miniaturas y su resolución real.
async fn patreon_listar_post(
    url: &str,
    cookies: &[String],
) -> Result<Vec<gallery::GalleryItem>, String> {
    let id = patreon_post_id(url).ok_or("no es un post")?;
    let api = format!(
        "https://www.patreon.com/api/posts/{id}\
         ?include=images,attachments_media,media\
         &fields%5Bmedia%5D=id,image_urls,download_url,metadata,file_name\
         &fields%5Bpost%5D=title,published_at,current_user_can_view,url"
    );

    let cliente = red::constructor()
        .connect_timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    // El User-Agent de la app de Android es el que usa gallery-dl para Patreon
    // y el que la API acepta sin discutir.
    let mut req = cliente
        .get(&api)
        .header(reqwest::header::USER_AGENT, PATREON_UA);
    if let Some(h) = patreon_cookie_header(cookies).await {
        req = req.header(reqwest::header::COOKIE, h);
    }

    let r = tokio::time::timeout(Duration::from_secs(20), req.send())
        .await
        .map_err(|_| "tiempo agotado".to_string())?
        .map_err(|e| e.to_string())?;
    let estado = r.status();
    let txt = r.text().await.map_err(|e| e.to_string())?;
    if !estado.is_success() {
        return Err(format!("HTTP {}", estado.as_u16()));
    }
    patreon_items_de_json(&txt, url)
}

/// Convierte la respuesta de `/api/posts/{id}` en fichas de la rejilla.
///
/// Separado de la petición A PROPÓSITO: así se puede probar contra una
/// respuesta real guardada, sin red y sin sesión. Es donde está el riesgo —el
/// JSON:API de Patreon reparte los datos entre `data` e `included`— y lo que
/// Índice `id de archivo -> atributos` de la sección `included`.
///
/// El JSON:API de Patreon reparte los datos: en `data` va la publicación, y
/// los archivos viven aparte en `included`, referidos por identificador. Un
/// listado trae los de TODAS sus publicaciones en el mismo saco.
fn patreon_indice_medios(v: &serde_json::Value) -> std::collections::HashMap<&str, &serde_json::Value> {
    let mut medios = std::collections::HashMap::new();
    if let Some(inc) = v.get("included").and_then(|i| i.as_array()) {
        for it in inc {
            if it.get("type").and_then(|t| t.as_str()) != Some("media") {
                continue;
            }
            if let Some(mid) = it.get("id").and_then(|i| i.as_str()) {
                if let Some(a) = it.get("attributes") {
                    medios.insert(mid, a);
                }
            }
        }
    }
    medios
}

/// Fichas de UNA publicación. Lo comparten el post suelto y el listado.
///
/// `post` es un elemento de `data`; `medios` el índice de `included`.
fn patreon_items_de_post(
    post: &serde_json::Value,
    medios: &std::collections::HashMap<&str, &serde_json::Value>,
    autor: &str,
    url_post: &str,
) -> Vec<gallery::GalleryItem> {
    let attrs = post.get("attributes");
    let leer_txt = |k: &str| {
        attrs
            .and_then(|a| a.get(k))
            .and_then(|t| t.as_str())
            .unwrap_or_default()
            .to_string()
    };
    let titulo = leer_txt("title");
    let fecha = leer_txt("published_at");
    let id = post.get("id").and_then(|i| i.as_str()).unwrap_or_default();

    // `relationships` marca el ORDEN, que es el del carrusel y el que espera
    // ver quien mira la publicación.
    let mut orden: Vec<&str> = Vec::new();
    for rel in ["images", "attachments_media", "media"] {
        if let Some(datos) = post
            .pointer(&format!("/relationships/{rel}/data"))
            .and_then(|d| d.as_array())
        {
            for d in datos {
                if let Some(mid) = d.get("id").and_then(|i| i.as_str()) {
                    if !orden.contains(&mid) {
                        orden.push(mid);
                    }
                }
            }
        }
    }

    let total = orden.len() as u32;
    let mut out = Vec::new();
    for (i, mid) in orden.iter().enumerate() {
        let Some(a) = medios.get(mid) else { continue };
        let urls = a.get("image_urls");
        let directa = a
            .get("download_url")
            .and_then(|u| u.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                urls.and_then(|u| u.get("original"))
                    .and_then(|u| u.as_str())
                    .map(str::to_string)
            });
        let Some(directa) = directa else { continue };

        let nombre = a
            .get("file_name")
            .and_then(|n| n.as_str())
            .unwrap_or_default()
            .to_string();
        let ext = nombre
            .rsplit('.')
            .next()
            .filter(|e| (2..=5).contains(&e.len()))
            .unwrap_or("")
            .to_ascii_lowercase();
        // La miniatura de ESTE archivo, no la portada del post
        let thumb = ["thumbnail", "thumbnail_small", "default_small", "thumbnail_large"]
            .iter()
            .find_map(|k| urls.and_then(|u| u.get(*k)).and_then(|u| u.as_str()))
            .unwrap_or_default()
            .to_string();
        let dims = a.pointer("/metadata/dimensions");
        let leer = |k: &str| {
            dims.and_then(|d| d.get(k))
                .and_then(|n| n.as_u64())
                .unwrap_or(0) as u32
        };

        out.push(gallery::GalleryItem {
            url: directa,
            filename: nombre,
            is_video: gallery::es_extension_de_video(&ext),
            ext,
            width: leer("w"),
            height: leer("h"),
            filesize: 0,
            post_id: id.to_string(),
            index_in_post: i as u32 + 1,
            count_in_post: total.max(1),
            author: autor.to_string(),
            description: titulo.chars().take(160).collect(),
            date: fecha.clone(),
            post_url: url_post.to_string(),
            thumb_url: thumb,
            audio_url: String::new(),
            selected: false,
        });
    }
    out
}

/// Convierte la respuesta de `/api/posts/{id}` en fichas de la rejilla.
///
/// Separado de la petición A PROPÓSITO: así se puede probar contra una
/// respuesta real guardada, sin red y sin sesión. Es donde está el riesgo —el
/// JSON:API de Patreon reparte los datos entre `data` e `included`— y lo que
/// se rompería en silencio si mañana cambian un nombre de campo.
fn patreon_items_de_json(txt: &str, url: &str) -> Result<Vec<gallery::GalleryItem>, String> {
    let v: serde_json::Value = serde_json::from_str(txt).map_err(|e| e.to_string())?;

    // Un post por encima de tu nivel de suscripción responde 200 con este
    // campo en falso y sin archivos. Merece un mensaje propio: no es un fallo.
    if v.pointer("/data/attributes/current_user_can_view").and_then(|b| b.as_bool()) == Some(false) {
        return Err(crate::i18n::t(crate::i18n::lang(), "patreon.post_bloqueado").to_string());
    }
    let Some(post) = v.get("data") else {
        return Err(crate::i18n::t(crate::i18n::lang(), "patreon.post_sin_archivos").to_string());
    };
    let medios = patreon_indice_medios(&v);
    let out = patreon_items_de_post(post, &medios, &patreon_autor_de_url(url), url);
    if out.is_empty() {
        return Err(crate::i18n::t(crate::i18n::lang(), "patreon.post_sin_archivos").to_string());
    }
    Ok(out)
}

/// Consulta de listado, pidiendo SOLO lo que la rejilla usa.
///
/// Dos diferencias con lo que pide gallery-dl, y las dos se notan:
///
/// - `page[count]=100` en vez de los 20 por defecto. Medido contra la API real:
///   20 publicaciones tardan 0,8 s y 100 tardan 1,8 s, así que traerlas de cien
///   en cien sale a menos de la mitad de tiempo por publicación, y encima ahorra
///   la espera entre peticiones que hay que respetar entre una página y otra.
/// - `include=images,attachments_media` y cuatro campos, frente a la docena de
///   relaciones que pide gallery-dl —campaign, access_rules, audio, poll,
///   user, native_video_insights…—. Su respuesta pesa 394 KB por cada veinte
///   publicaciones; esta, 212 KB: **1,9 veces menos** que descargar y parsear.
fn patreon_url_listado(campaign: &str, coleccion: Option<&str>, cursor: Option<&str>) -> String {
    let mut u = format!(
        "https://www.patreon.com/api/posts\
         ?filter%5Bcampaign_id%5D={campaign}\
         &filter%5Bis_draft%5D=false\
         &filter%5Bcontains_exclusive_posts%5D=true\
         &include=images,attachments_media\
         &fields%5Bmedia%5D=id,image_urls,download_url,metadata,file_name\
         &fields%5Bpost%5D=title,published_at,current_user_can_view,url\
         &page%5Bcount%5D=100"
    );
    match coleccion {
        Some(c) => {
            // El orden DE LA COLECCIÓN, no el cronológico: es el que su autor
            // decidió y el que se ve en la web.
            u.push_str(&format!("&filter%5Bcollection_id%5D={c}&sort=collection_order"));
        }
        None => u.push_str("&sort=-published_at"),
    }
    if let Some(c) = cursor {
        u.push_str("&page%5Bcursor%5D=");
        u.push_str(&porcentaje(c));
    }
    u
}

/// Escapa un valor para meterlo en una query. El cursor de Patreon es una
/// cadena opaca que puede traer `+`, `=` o `/`, y sin escapar rompe la URL.
///
/// A mano y no con un crate: es la única cosa de la aplicación que lo necesita,
/// y una dependencia entera para veinte líneas se paga en cada compilación.
fn porcentaje(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Fichas de una PÁGINA de listado (`/api/posts?filter[...]`), y el cursor
/// para pedir la siguiente.
///
/// Las publicaciones bloqueadas por nivel se saltan en silencio: en un listado
/// son normales y no son un error, a diferencia de cuando pides una concreta.
fn patreon_items_de_listado(
    txt: &str,
    autor: &str,
) -> Result<(Vec<gallery::GalleryItem>, Option<String>), String> {
    let v: serde_json::Value = serde_json::from_str(txt).map_err(|e| e.to_string())?;
    let medios = patreon_indice_medios(&v);
    let mut out = Vec::new();

    if let Some(datos) = v.get("data").and_then(|d| d.as_array()) {
        for post in datos {
            if post.pointer("/attributes/current_user_can_view").and_then(|b| b.as_bool())
                == Some(false)
            {
                continue;
            }
            // `url` de la publicación viene en los atributos; si falta, se
            // deja vacío antes que inventar un enlace que no existe.
            let url_post = post
                .pointer("/attributes/url")
                .and_then(|u| u.as_str())
                .unwrap_or_default();
            out.extend(patreon_items_de_post(post, &medios, autor, url_post));
        }
    }

    let siguiente = v
        .pointer("/meta/pagination/cursors/next")
        .and_then(|c| c.as_str())
        .filter(|c| !c.is_empty())
        .map(str::to_string);
    Ok((out, siguiente))
}

/// El nombre del creador tal y como aparece en la URL del post.
fn patreon_autor_de_url(url: &str) -> String {
    let sin_esquema = url.split("//").nth(1).unwrap_or(url);
    let mut partes = sin_esquema.split('/').skip(1).filter(|p| !p.is_empty());
    match partes.next() {
        // `patreon.com/c/Nombre` y `patreon.com/cw/Nombre`: el creador va
        // DETRÁS del prefijo, no en él. Sin esto el autor salía como «c».
        Some("c") | Some("cw") => partes.next().unwrap_or("patreon").to_string(),
        Some(p) if p != "posts" => p.to_string(),
        _ => "patreon".into(),
    }
}

/// Lista una colección o un creador de Patreon por su API, en flujo.
///
/// POR QUÉ NO SE DELEGA EN gallery-dl AQUÍ TAMPOCO. Funcionar, funciona —este
/// camino sí usa la API—, pero pide veinte publicaciones por página y arrastra
/// una docena de relaciones que la rejilla no mira. Medido contra la API real:
///
/// | | Peticiones para 100 publicaciones | Tiempo |
/// |---|---|---|
/// | gallery-dl | 5 páginas de 20, 394 KB cada una | ~10 s |
/// | esto | 1 página de 100, 877 KB | ~1,9 s |
///
/// A eso se suma que cada arranque de gallery-dl descomprime un Python entero,
/// y que entre página y página hay que respetar el espaciado de peticiones.
///
/// Devuelve `false` si no puede con ello, y entonces el que llama sigue por
/// gallery-dl: es más lento, pero es preferible a dejar la rejilla vacía.
async fn patreon_listar_por_api(
    url: &str,
    cookies: &[String],
    tx: &UnboundedSender<Ev>,
    page: u32,
    epoch: u64,
    cancelar: &Arc<AtomicBool>,
) -> bool {
    let coleccion = patreon_coleccion_id(url);
    let Some(campaign) = patreon_campaign_id(url, cookies).await else {
        return false;
    };
    let autor = patreon_autor_de_url(url);

    let Ok(cliente) = red::constructor()
        .connect_timeout(Duration::from_secs(10))
        .build()
    else {
        return false;
    };
    let cookie = patreon_cookie_header(cookies).await;

    let mut cursor: Option<String> = None;
    let mut algo = false;
    let mut lotes: u32 = 0;
    loop {
        if cancelar.load(Ordering::Relaxed) {
            break;
        }
        let api = patreon_url_listado(&campaign, coleccion.as_deref(), cursor.as_deref());
        let mut req = cliente
            .get(&api)
            .header(reqwest::header::USER_AGENT, PATREON_UA)
            .header(reqwest::header::CONTENT_TYPE, "application/vnd.api+json");
        if let Some(h) = &cookie {
            req = req.header(reqwest::header::COOKIE, h.clone());
        }
        let Ok(Ok(r)) = tokio::time::timeout(Duration::from_secs(30), req.send()).await else {
            // Si ya se enviaron páginas, cortar aquí es mejor que empezar de
            // cero por gallery-dl y duplicar todo lo que ya está en pantalla.
            return algo;
        };
        if !r.status().is_success() {
            return algo;
        }
        let Ok(txt) = r.text().await else { return algo };
        let Ok((items, siguiente)) = patreon_items_de_listado(&txt, &autor) else {
            return algo;
        };
        if !items.is_empty() {
            // CADA LOTE CON SU NÚMERO. Iban todos como `page` (la 1), y la
            // rejilla trata la página 1 como «sustituir»: cada lote de cien
            // borraba el anterior y solo quedaba el último. Con una colección
            // o un creador de más de cien publicaciones, se veía una parte.
            let n = page + lotes;
            lotes += 1;
            algo = true;
            let _ = tx.send(Ev::GalleryResults(items, n, epoch));
        }
        match siguiente {
            Some(c) => cursor = Some(c),
            None => break,
        }
        // Espaciado entre páginas: menos que con gallery-dl porque son cinco
        // veces menos peticiones, pero no cero. El 429 sigue existiendo.
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    algo
}

/// Una petición a la API de Kemono/Coomer, con la cabecera que exige.
///
/// El cliente compartido manda un `Accept` de imágenes por defecto; aquí se
/// SUSTITUYE por `text/css`, que es lo que la API pide (ver `kemono.rs`).
/// Sin esto la respuesta es un 403 con un texto explicándolo.
async fn kemono_get(client: &reqwest::Client, url: &str) -> Result<String, String> {
    let req = client
        .get(url)
        .header(reqwest::header::ACCEPT, kemono::ACCEPT)
        .header(reqwest::header::REFERER, referer_for(url));
    let r = tokio::time::timeout(Duration::from_secs(40), req.send())
        .await
        .map_err(|_| msg_lang("la API no contestó a tiempo", "the API did not answer in time").to_string())?
        .map_err(|e| e.to_string())?;
    let estado = r.status();
    let txt = r.text().await.map_err(|e| e.to_string())?;
    if !estado.is_success() {
        // El cuerpo de un 403 es una frase legible; el de un 404, un JSON
        // con `error`. Las dos se enseñan recortadas: dicen más que el código.
        let detalle: String = txt.chars().take(160).collect();
        return Err(format!("HTTP {} — {}", estado.as_u16(), detalle.trim()));
    }
    Ok(txt)
}

/// Con qué se lee Threads con la sesión del usuario: la cabecera `Cookie` de
/// threads.com y el User-Agent de su navegador, que es con el que Meta conoce
/// esa sesión.
#[derive(Clone)]
struct SesionThreads {
    cookie: String,
    ua: String,
}

/// Por qué no se ha podido leer una página de Threads.
#[derive(Debug)]
enum ErrorThreads {
    /// El muro de «inicia sesión»: Threads no enseña eso a visitantes.
    PideSesion,
    /// La carcasa de error, sin datos.
    NoServida,
    Http(u16),
    Red(String),
}

impl ErrorThreads {
    fn texto(&self, lang: Lang) -> String {
        match self {
            ErrorThreads::PideSesion => i18n::threads_pide_sesion(lang, i18n::SesionThreads::SinConfigurar),
            ErrorThreads::NoServida => i18n::threads_no_servida(lang),
            ErrorThreads::Http(c) => i18n::threads_http(lang, *c),
            ErrorThreads::Red(e) => format!("Threads: {e}"),
        }
    }
}

/// Pide una página de Threads como la pide un navegador —con las cabeceras
/// `Sec-Fetch-*`, sin las cuales llega la carcasa de error— y la lee.
///
/// Sin `sesion`, como un visitante, y devuelve además las cookies que le ha
/// puesto threads.com (`csrftoken`, `ig_did`): un navegador las devolvería en
/// las peticiones siguientes, y la paginación las devuelve igual. Con
/// `sesion`, con sus cookies, y devuelve esas.
async fn threads_leer(
    client: &reqwest::Client,
    destino: &threads::Destino,
    sesion: Option<&SesionThreads>,
) -> Result<(threads::Lectura, String), ErrorThreads> {
    let mut req = client
        .get(destino.url_web())
        .header(reqwest::header::USER_AGENT, sesion.map_or(UA, |s| s.ua.as_str()))
        .timeout(Duration::from_secs(40));
    for (k, v) in threads::CABECERAS {
        req = req.header(*k, *v);
    }
    if let Some(s) = sesion {
        req = req.header(reqwest::header::COOKIE, &s.cookie);
    }
    let resp = req.send().await.map_err(|e| ErrorThreads::Red(e.to_string()))?;
    // Con sesión, acabar en la página de entrar es que la sesión no vale.
    let ruta = resp.url().path();
    if sesion.is_some() && (ruta.starts_with("/login") || ruta.starts_with("/accounts/login")) {
        return Err(ErrorThreads::PideSesion);
    }
    if !resp.status().is_success() {
        return Err(ErrorThreads::Http(resp.status().as_u16()));
    }
    let cookie = match sesion {
        Some(s) => s.cookie.clone(),
        None => cookies_puestas(resp.headers()),
    };
    let html = resp.text().await.map_err(|e| ErrorThreads::Red(e.to_string()))?;
    match threads::leer_html(&html, destino) {
        // Sin una sola publicación, el muro de «inicia sesión» lo explica: ese
        // perfil no se enseña a visitantes.
        Some(l) if l.publicaciones == 0 && threads::pide_sesion(&html) => Err(ErrorThreads::PideSesion),
        Some(l) => Ok((l, cookie)),
        None if threads::pide_sesion(&html) => Err(ErrorThreads::PideSesion),
        None => Err(ErrorThreads::NoServida),
    }
}

/// Las cookies que pone una respuesta (`Set-Cookie`), como cabecera `Cookie`.
fn cookies_puestas(cabeceras: &reqwest::header::HeaderMap) -> String {
    cabeceras
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|v| v.split(';').next())
        .map(str::trim)
        .filter(|par| par.split_once('=').is_some_and(|(n, v)| !n.is_empty() && !v.is_empty()))
        .collect::<Vec<_>>()
        .join("; ")
}

/// Por qué no se ha podido leer con la sesión del usuario.
#[derive(Debug)]
enum FalloSesion {
    Sesion(i18n::SesionThreads),
    Otro(ErrorThreads),
}

/// Lee con la sesión de threads.com del usuario, por el camino que tenga
/// configurado (ver `sesion_nativa`), y SOLO con las cookies de threads.com.
async fn threads_leer_con_sesion(
    client: &reqwest::Client,
    destino: &threads::Destino,
    cookies: &[String],
    ua: &str,
) -> Result<(threads::Lectura, SesionThreads), FalloSesion> {
    if cookies.is_empty() {
        return Err(FalloSesion::Sesion(i18n::SesionThreads::SinConfigurar));
    }
    let cookie = sesion_nativa("threads.com", cookies)
        .await
        .ok_or(FalloSesion::Sesion(i18n::SesionThreads::SinCookies))?;
    let sesion = SesionThreads { cookie, ua: ua.to_string() };
    match threads_leer(client, destino, Some(&sesion)).await {
        Ok((l, _)) if l.publicaciones > 0 || l.hay_mas => Ok((l, sesion)),
        Ok(_) | Err(ErrorThreads::PideSesion) => Err(FalloSesion::Sesion(i18n::SesionThreads::NoBasta)),
        Err(e) => Err(FalloSesion::Otro(e)),
    }
}

/// Por dónde va la lectura de un perfil de Threads, para que «Cargar más»
/// siga desde ahí.
#[derive(Clone)]
struct ThreadsSigue {
    pag: threads::Paginador,
    /// La cabecera `Cookie` de las peticiones: las del visitante o las de la
    /// sesión del usuario. Solo va a www.threads.com (`threads::URL_CONSULTA`).
    cookie: String,
    /// El User-Agent con el que se leyó la página del perfil.
    ua: String,
    /// El del navegador del usuario, por si hay que pasar a su sesión.
    ua_navegador: String,
    vistas: std::collections::HashSet<String>,
    publicaciones: usize,
    archivos: usize,
}

fn aviso_threads(lang: Lang, s: &ThreadsSigue, fase: i18n::FaseThreads) -> String {
    i18n::threads_perfil(lang, &s.pag.usuario, s.publicaciones, s.archivos, fase, s.pag.con_sesion())
}

/// Páginas que se piden por tanda, de 15 hilos: unos 300, poco más de un
/// minuto con las pausas. @zuck entero son 12; uno más grande sigue con
/// «Cargar más».
const THREADS_PAGINAS_POR_TANDA: u32 = 20;

/// La pausa entre páginas: de 2,5 a 4 s, como quien baja con la rueda.
/// Medido con ella: doce páginas seguidas sin un bloqueo. Se corta en cuanto
/// se pulsa «Detener»; `false` = detenido.
async fn pausa_threads(cancelar: &AtomicBool) -> bool {
    let ruido = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_millis());
    let mut quedan = 2500 + u64::from(ruido % 1500);
    while quedan > 0 {
        if cancelar.load(Ordering::Relaxed) {
            return false;
        }
        let paso = quedan.min(200);
        tokio::time::sleep(Duration::from_millis(paso)).await;
        quedan -= paso;
    }
    !cancelar.load(Ordering::Relaxed)
}

/// Por qué ha fallado una página de un perfil.
enum CorteThreads {
    Http(u16, String),
    Red(String),
    Pagina(threads::FalloPagina),
}

impl CorteThreads {
    /// Threads ha dejado de servir al visitante (una página en vez de datos,
    /// un «inicia sesión», 401/403): con la sesión del usuario puede que sí.
    /// Un 429 no: es el ritmo, y con la cuenta del usuario sería peor.
    fn es_rechazo(&self) -> bool {
        matches!(self, CorteThreads::Http(401 | 403, _) | CorteThreads::Pagina(_))
    }

    fn texto(&self, lang: Lang) -> String {
        let m = match self {
            CorteThreads::Http(c, dice) => i18n::MotivoThreads::Http(*c, dice),
            CorteThreads::Red(e) => i18n::MotivoThreads::Red(e),
            CorteThreads::Pagina(threads::FalloPagina::NoEsJson) => i18n::MotivoThreads::NoEsJson,
            CorteThreads::Pagina(threads::FalloPagina::SinDatos(dice)) => i18n::MotivoThreads::Meta(dice),
        };
        i18n::threads_motivo(lang, m)
    }
}

/// Pide y lee la página siguiente de un perfil.
async fn threads_pagina(client: &reqwest::Client, sigue: &mut ThreadsSigue) -> Result<threads::Pagina, CorteThreads> {
    let Some(pet) = sigue.pag.peticion(&sigue.cookie) else {
        return Ok(threads::Pagina::default());
    };
    let mut req = client
        .post(threads::URL_CONSULTA)
        .header(reqwest::header::USER_AGENT, &sigue.ua)
        .form(&pet.cuerpo)
        .timeout(Duration::from_secs(40));
    for (k, v) in &pet.cabeceras {
        req = req.header(*k, v);
    }
    if !sigue.cookie.is_empty() {
        req = req.header(reqwest::header::COOKIE, &sigue.cookie);
    }
    let resp = req.send().await.map_err(|e| CorteThreads::Red(e.to_string()))?;
    let estado = resp.status().as_u16();
    let cuerpo = resp.text().await.map_err(|e| CorteThreads::Red(e.to_string()))?;
    if !(200..300).contains(&estado) {
        return Err(CorteThreads::Http(estado, threads::mensaje_de_error(&cuerpo)));
    }
    sigue.pag.leer_pagina(&cuerpo, &mut sigue.vistas).map_err(CorteThreads::Pagina)
}

/// Pasa a la sesión del usuario a mitad de un perfil, desde el mismo punto:
/// se lee la página del perfil con sus cookies, para tener las fichas de esa
/// sesión, y se sigue con el cursor que se llevaba.
async fn threads_pasar_a_sesion(
    client: &reqwest::Client,
    sigue: &mut ThreadsSigue,
    cookies: &[String],
) -> Result<(), i18n::SesionThreads> {
    let destino = threads::Destino::Perfil { usuario: sigue.pag.usuario.clone() };
    let (lectura, sesion) = match threads_leer_con_sesion(client, &destino, cookies, &sigue.ua_navegador).await {
        Ok(x) => x,
        Err(FalloSesion::Sesion(s)) => return Err(s),
        Err(FalloSesion::Otro(_)) => return Err(i18n::SesionThreads::NoBasta),
    };
    let mut pag = lectura.paginador.filter(|p| p.con_sesion()).ok_or(i18n::SesionThreads::NoBasta)?;
    pag.seguir_desde(&sigue.pag);
    sigue.pag = pag;
    sigue.cookie = sesion.cookie;
    sigue.ua = sesion.ua;
    Ok(())
}

/// Recorre las páginas siguientes de un perfil y las va poniendo en la
/// rejilla según llegan, con una pausa entre una y otra. Lo llaman el
/// análisis, tras la página del perfil, y «Cargar más».
///
/// Tras cada página manda por dónde va (`Ev::ThreadsSigue`): si se detiene,
/// la aplicación se queda con lo último que llegó a la rejilla, y «Cargar
/// más» sigue desde ahí.
async fn threads_recorrer(
    client: reqwest::Client,
    mut sigue: ThreadsSigue,
    mut pagina_ui: u32,
    cookies: Vec<String>,
    tx: UnboundedSender<Ev>,
    epoch: u64,
    cancelar: Arc<AtomicBool>,
) {
    let lang = i18n::lang();
    let mut motivo: Option<String> = None;
    // A la sesión se pasa una vez como mucho, y solo si Threads deja de
    // servir al visitante.
    let mut sesion_probada = sigue.pag.con_sesion();
    let mut pedidas = 0;
    while sigue.pag.hay_mas() && pedidas < THREADS_PAGINAS_POR_TANDA {
        if !pausa_threads(&cancelar).await {
            return;
        }
        pedidas += 1;
        match threads_pagina(&client, &mut sigue).await {
            Ok(pag) => {
                // Lo que llega tras «Detener» no entra: la aplicación ya se
                // quedó con la página anterior, y esta se volverá a pedir.
                if cancelar.load(Ordering::Relaxed) {
                    return;
                }
                sigue.publicaciones += pag.publicaciones;
                sigue.archivos += pag.items.len();
                if !pag.items.is_empty() {
                    pagina_ui += 1;
                    let _ = tx.send(Ev::GalleryResults(pag.items, pagina_ui, epoch));
                }
                let _ = tx.send(Ev::ThreadsSigue(sigue.pag.hay_mas().then(|| Box::new(sigue.clone())), epoch));
                let _ = tx.send(Ev::GalleryNotice(aviso_threads(lang, &sigue, i18n::FaseThreads::Leyendo), epoch));
            }
            Err(e) if !sesion_probada && e.es_rechazo() => {
                sesion_probada = true;
                // Si la sesión entra, se repite la misma página con ella.
                if let Err(s) = threads_pasar_a_sesion(&client, &mut sigue, &cookies).await {
                    motivo = Some(format!("{} {}", e.texto(lang), i18n::threads_sesion_breve(lang, s)));
                    break;
                }
            }
            Err(e) => {
                motivo = Some(e.texto(lang));
                break;
            }
        }
    }
    if cancelar.load(Ordering::Relaxed) {
        return;
    }
    let fase = match &motivo {
        Some(m) => i18n::FaseThreads::Cortado(m),
        None if sigue.pag.hay_mas() => i18n::FaseThreads::Tanda,
        None => i18n::FaseThreads::Completo,
    };
    let _ = tx.send(Ev::GalleryNotice(aviso_threads(lang, &sigue, fase), epoch));
    let _ = tx.send(Ev::GalleryDone(epoch));
}

/// Lista un post o un perfil de Threads en la rejilla (ver `threads.rs`).
///
/// Primero como visitante. La sesión del usuario solo entra si así no se ve
/// nada: el muro de «inicia sesión», o un perfil que a un visitante le sale
/// vacío (privado). Un perfil sigue después página a página, solo, hasta una
/// tanda (`threads_recorrer`).
async fn browse_threads(
    client: reqwest::Client,
    url: String,
    cookies: Vec<String>,
    ua_navegador: String,
    tx: UnboundedSender<Ev>,
    epoch: u64,
    cancelar: Arc<AtomicBool>,
) {
    let lang = i18n::lang();
    let Some(destino) = threads::clasificar(&url) else {
        let _ = tx.send(Ev::GalleryError(t(lang, "profile.threads_unsupported").to_string(), epoch));
        let _ = tx.send(Ev::GalleryDone(epoch));
        return;
    };
    let visita = threads_leer(&client, &destino, None).await;
    let nada = match &visita {
        Ok((l, _)) => l.publicaciones == 0 && !l.hay_mas,
        Err(e) => matches!(e, ErrorThreads::PideSesion),
    };
    // (lectura, cabecera Cookie, User-Agent con que se leyó, ¿con sesión?)
    let leido: Result<(threads::Lectura, String, String, bool), String> = if nada && !cancelar.load(Ordering::Relaxed) {
        match threads_leer_con_sesion(&client, &destino, &cookies, &ua_navegador).await {
            Ok((l, s)) => Ok((l, s.cookie, s.ua, true)),
            // Vacío para un visitante y sin sesión que lo cambie: se queda así.
            Err(_) if visita.is_ok() => visita.map(|(l, c)| (l, c, UA.to_string(), false)).map_err(|e| e.texto(lang)),
            Err(FalloSesion::Sesion(s)) => Err(i18n::threads_pide_sesion(lang, s)),
            Err(FalloSesion::Otro(e)) => Err(e.texto(lang)),
        }
    } else {
        visita.map(|(l, c)| (l, c, UA.to_string(), false)).map_err(|e| e.texto(lang))
    };
    if cancelar.load(Ordering::Relaxed) {
        return;
    }
    let (mut lectura, cookie, ua, con_sesion) = match leido {
        Ok(x) => x,
        Err(e) => {
            let _ = tx.send(Ev::GalleryError(e, epoch));
            let _ = tx.send(Ev::GalleryDone(epoch));
            return;
        }
    };
    let threads::Destino::Perfil { usuario } = &destino else {
        // Un post: entero, de una vez.
        if lectura.items.is_empty() {
            let _ = tx.send(Ev::GalleryNotice(t(lang, "threads.post_texto").to_string(), epoch));
        }
        let _ = tx.send(Ev::GalleryResults(lectura.items, 1, epoch));
        let _ = tx.send(Ev::GalleryDone(epoch));
        return;
    };

    // El aviso va ANTES que la lista, como en Kemono: la rejilla lo pinta
    // encima en cuanto llegan los archivos.
    match lectura.paginador.take().filter(|p| p.hay_mas()) {
        Some(pag) => {
            let sigue = ThreadsSigue {
                pag,
                cookie,
                ua,
                ua_navegador,
                vistas: std::mem::take(&mut lectura.vistas),
                publicaciones: lectura.publicaciones,
                archivos: lectura.items.len(),
            };
            let _ = tx.send(Ev::GalleryNotice(aviso_threads(lang, &sigue, i18n::FaseThreads::Leyendo), epoch));
            let mut pagina_ui = 0;
            if !lectura.items.is_empty() {
                pagina_ui = 1;
                let _ = tx.send(Ev::GalleryResults(lectura.items, 1, epoch));
            }
            let _ = tx.send(Ev::ThreadsSigue(Some(Box::new(sigue.clone())), epoch));
            threads_recorrer(client, sigue, pagina_ui, cookies, tx, epoch, cancelar).await;
        }
        None => {
            // Todo el perfil cabía en su página, o la página no trae con qué
            // pedir el resto.
            let fase = if lectura.hay_mas { i18n::FaseThreads::SinConsulta } else { i18n::FaseThreads::Completo };
            let aviso =
                i18n::threads_perfil(lang, usuario, lectura.publicaciones, lectura.items.len(), fase, con_sesion);
            let _ = tx.send(Ev::GalleryNotice(aviso, epoch));
            if !lectura.items.is_empty() {
                let _ = tx.send(Ev::GalleryResults(lectura.items, 1, epoch));
            }
            let _ = tx.send(Ev::GalleryDone(epoch));
        }
    }
}

/// El enlace nuevo de un archivo de Threads cuya firma ha caducado: se vuelve
/// a leer su post y se busca el mismo archivo (ver `threads::url_fresca`).
async fn threads_url_fresca(client: &reqwest::Client, spec: &DlSpec) -> Option<(String, String)> {
    let destino = threads::clasificar(&spec.page_url)?;
    let threads::Destino::Post { codigo, .. } = &destino else { return None };
    let (lectura, _) = threads_leer(client, &destino, None).await.ok()?;
    threads::url_fresca(&lectura, &spec.url, codigo, spec.num_en_post)
}

/// Junta la pista de audio con el vídeo recién descargado.
///
/// La máxima calidad de un vídeo de Threads llega en dos archivos (ver
/// `threads::mejor_dash`): el vídeo ya está completo en `spec.path`, aquí se
/// baja el audio —cientos de KB— y ffmpeg los junta SIN recodificar
/// (`-c copy`, VP9 + AAC en MP4; medido: 1920×1080 + audio, 26 s, 4,8 MB).
///
/// Si algo falla —sin ffmpeg, el audio caducado, ffmpeg que se queja— el
/// vídeo se queda como está: completo, a máxima calidad y sin audio, que es
/// lo que se pidió priorizar. Se avisa, eso sí; el de «falta ffmpeg» una sola
/// vez por sesión, para no repetirlo en cada vídeo de una cola.
async fn anadir_audio(client: &reqwest::Client, spec: &DlSpec, tx: &UnboundedSender<Ev>) {
    static AVISADO_SIN_FFMPEG: AtomicBool = AtomicBool::new(false);
    let nombre = spec.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let avisar = |motivo: i18n::SinAudio| {
        let _ = tx.send(Ev::Toast(i18n::video_sin_audio(i18n::lang(), &nombre, motivo)));
    };
    let Some(ffmpeg) = spec.ffmpeg.as_deref() else {
        if !AVISADO_SIN_FFMPEG.swap(true, Ordering::Relaxed) {
            avisar(i18n::SinAudio::FaltaFfmpeg);
        }
        return;
    };
    let audio = PathBuf::from(format!("{}.audio.part", spec.path.display()));
    // ffmpeg deduce el contenedor por la extensión: tiene que acabar en .mp4.
    let mezcla = PathBuf::from(format!("{}.mezcla.mp4", spec.path.display()));

    let bajado: Result<(), String> = async {
        let resp = client
            .get(&spec.audio_url)
            .header(reqwest::header::REFERER, referer_for(&spec.audio_url))
            .timeout(Duration::from_secs(120))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }
        let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
        tokio::fs::write(&audio, &bytes).await.map_err(|e| e.to_string())
    }
    .await;
    if bajado.is_err() {
        let _ = tokio::fs::remove_file(&audio).await;
        avisar(i18n::SinAudio::AudioNoBajado);
        return;
    }

    let mut cmd = tokio::process::Command::new(ffmpeg);
    cmd.args(["-v", "error", "-y", "-i"])
        .arg(&spec.path)
        .arg("-i")
        .arg(&audio)
        .args(["-map", "0:v:0", "-map", "1:a:0", "-c", "copy", "-movflags", "+faststart"])
        .arg(&mezcla);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }
    let junto = matches!(cmd.output().await, Ok(o) if o.status.success())
        && tokio::fs::rename(&mezcla, &spec.path).await.is_ok();
    let _ = tokio::fs::remove_file(&audio).await;
    if !junto {
        let _ = tokio::fs::remove_file(&mezcla).await;
        avisar(i18n::SinAudio::FfmpegFallo);
    }
}

/// Lista una página de un creador, o un post suelto, de Kemono/Coomer.
///
/// Una página son cincuenta publicaciones (lo que devuelve la API por
/// petición), con todos sus archivos. Antes de la primera se pide el perfil
/// para saber el nombre del creador —que es el autor de cada ficha y la
/// carpeta de destino— y cuántas publicaciones tiene, que se enseña como
/// aviso para que se sepa cuántas veces hay que pulsar «Cargar más».
async fn browse_kemono(
    client: reqwest::Client,
    url: String,
    pagina: u32,
    tx: UnboundedSender<Ev>,
    epoch: u64,
    cancelar: Arc<AtomicBool>,
) {
    let fin = |tx: &UnboundedSender<Ev>| {
        let _ = tx.send(Ev::GalleryDone(epoch));
    };
    let Some(destino) = kemono::clasificar(&url).filter(|d| d.nativo()) else {
        let _ = tx.send(Ev::GalleryError(
            msg_lang(
                "Kemono: esa URL no es un creador ni un post. Para un servidor de Discord, pégala en Descargas.",
                "Kemono: that URL is neither a creator nor a post. For a Discord server, paste it into Downloads.",
            )
            .to_string(),
            epoch,
        ));
        fin(&tx);
        return;
    };
    let sitio = destino.sitio();

    // El perfil: nombre y número de publicaciones. Si falla no se para nada:
    // el autor cae al `{service}_{id}` de la URL, que sigue siendo único.
    let perfil = match destino.api_perfil() {
        Some(api) => kemono_get(&client, &api).await.ok().and_then(|t| kemono::perfil_de_json(&t).ok()),
        None => None,
    };
    let autor = match &perfil {
        Some(p) if !p.nombre.is_empty() => p.nombre.clone(),
        _ => match &destino {
            kemono::Destino::Creador { service, user, .. } | kemono::Destino::Post { service, user, .. } => {
                format!("{service}_{user}")
            }
            kemono::Destino::Otro(_) => sitio.nombre().to_string(),
        },
    };
    if cancelar.load(Ordering::Relaxed) {
        fin(&tx);
        return;
    }

    // El aviso que ya se ha enseñado sobre la rejilla, para AMPLIARLO si el
    // sondeo de originales sale mal en vez de sustituirlo.
    let mut aviso_previo = String::new();
    let resultado = match &destino {
        kemono::Destino::Post { .. } => {
            let api = destino.api_post().unwrap_or_default();
            kemono_get(&client, &api).await.and_then(|t| kemono::items_de_post_json(&t, sitio, &autor))
        }
        kemono::Destino::Creador { q, tag, .. } => {
            let api = destino.api_posts(pagina).unwrap_or_default();
            let r = kemono_get(&client, &api).await.and_then(|t| kemono::items_de_listado(&t, sitio, &autor));
            if let (Ok(items), Some(p)) = (&r, &perfil) {
                aviso_previo = i18n::kemono_resumen(
                    i18n::lang(),
                    sitio.nombre(),
                    &autor,
                    p.post_count,
                    pagina,
                    items.iter().map(|i| i.post_id.as_str()).collect::<std::collections::HashSet<_>>().len(),
                    !q.is_empty() || !tag.is_empty(),
                );
                let _ = tx.send(Ev::GalleryNotice(aviso_previo.clone(), epoch));
            }
            r
        }
        kemono::Destino::Otro(_) => unreachable!("filtrado arriba"),
    };
    match resultado {
        Ok(items) => {
            // La primera imagen sirve de sonda. Se toma ANTES de mover la
            // lista, y la rejilla se pinta ya: el sondeo puede tardar.
            let sonda = items
                .iter()
                .find(|i| kemono::url_miniatura(&i.url).is_some())
                .map(|i| i.url.clone());
            let _ = tx.send(Ev::GalleryResults(items, pagina, epoch));
            if let Some(u) = sonda {
                if !cancelar.load(Ordering::Relaxed) && !kemono_sondear_originales(&client, &u).await {
                    let mut aviso = aviso_previo.clone();
                    if !aviso.is_empty() {
                        aviso.push('\n');
                    }
                    aviso.push_str(&i18n::kemono_caido(i18n::lang(), sitio.nombre()));
                    let _ = tx.send(Ev::GalleryNotice(aviso, epoch));
                }
            }
        }
        Err(e) => {
            let _ = tx.send(Ev::GalleryError(format!("{}: {e}", sitio.nombre()), epoch));
        }
    }
    fin(&tx);
}

/// Baja la lista pública de creadores de un sitio (3-6 MB) y la parsea fuera
/// del hilo de la interfaz. Una vez por sesión y por sitio.
async fn descargar_creadores_kemono(
    client: reqwest::Client,
    sitio: kemono::Sitio,
    tx: UnboundedSender<Ev>,
    epoch: u64,
) {
    let api = format!("{}/api/v1/creators", sitio.root());
    let txt = match kemono_get(&client, &api).await {
        Ok(t) => t,
        Err(e) => {
            let _ = tx.send(Ev::KemonoError(format!("{}: {e}", sitio.nombre()), epoch));
            return;
        }
    };
    let parseado = tokio::task::spawn_blocking(move || kemono::creadores_de_json(&txt)).await;
    match parseado {
        Ok(Ok(lista)) => {
            let _ = tx.send(Ev::KemonoCreadores(sitio, Arc::new(lista), epoch));
        }
        Ok(Err(e)) => {
            let _ = tx.send(Ev::KemonoError(format!("{}: {e}", sitio.nombre()), epoch));
        }
        Err(e) => {
            let _ = tx.send(Ev::KemonoError(e.to_string(), epoch));
        }
    }
}

/// El identificador de campaña, que es lo que la API pide para filtrar.
///
/// De una colección se saca por `/api/collection/{id}`; de una URL de creador,
/// pidiendo su página. Se reaprovecha `patreon_campaign_de_json`, que ya es
/// tolerante a las dos formas en que puede venir.
async fn patreon_campaign_id(url: &str, cookies: &[String]) -> Option<String> {
    // `patreon.com/id:10554032`: la campaña viene dada. Es la forma que
    // gallery-dl también entiende sin pedir nada.
    if let Some(id) = patreon_id_de_url(url) {
        return Some(id);
    }
    let cliente = red::constructor()
        .connect_timeout(Duration::from_secs(10))
        .build()
        .ok()?;
    let coleccion = patreon_coleccion_id(url);
    let api = match &coleccion {
        Some(c) => format!("https://www.patreon.com/api/collection/{c}"),
        // UN CREADOR SE RESUELVE POR SU `vanity`, NO POR SU PÁGINA.
        //
        // Antes esto devolvía `None` y el creador se dejaba a gallery-dl, que
        // saca la campaña DESCARGANDO LA PÁGINA del creador y buscando dentro
        // el `__NEXT_DATA__`. Medido el 21 de octubre de 2026: esa página
        // responde 403 «Just a moment…» —el desafío de Cloudflare— a cualquier
        // cliente que no sea un navegador, y Python no lo es. Resultado:
        // «Unable to extract campaign ID», con o sin sesión.
        //
        // La API no está detrás del desafío. `GET /api/campaigns?filter[vanity]=`
        // devuelve la campaña con su identificador, sin sesión, y no distingue
        // mayúsculas (`kei_artworks` encuentra a `Kei_Artworks`). Una campaña
        // para adultos también sale: se comprobó con una marcada `is_nsfw`.
        None => match patreon_vanity_de_url(url) {
            Some(v) => format!(
                "https://www.patreon.com/api/campaigns\
                 ?filter%5Bvanity%5D={}&fields%5Bcampaign%5D=vanity&json-api-version=1.0",
                porcentaje(&v)
            ),
            None => return None,
        },
    };
    let mut req = cliente.get(&api).header(reqwest::header::USER_AGENT, PATREON_UA);
    if let Some(h) = patreon_cookie_header(cookies).await {
        req = req.header(reqwest::header::COOKIE, h);
    }
    let r = tokio::time::timeout(Duration::from_secs(15), req.send()).await.ok()?.ok()?;
    if !r.status().is_success() {
        return None;
    }
    let txt = r.text().await.ok()?;
    if coleccion.is_some() {
        patreon_campaign_de_json(&txt)
    } else {
        patreon_campaign_de_vanity_json(&txt)
    }
}

/// `patreon.com/id:10554032`: el número de campaña puesto en la URL.
fn patreon_id_de_url(url: &str) -> Option<String> {
    let u = url.to_ascii_lowercase();
    if !host_of(&u).is_some_and(|h| host_matches(&h, "patreon.com")) {
        return None;
    }
    let resto = u.split("/id:").nth(1)?;
    let id: String = resto.chars().take_while(|c| c.is_ascii_digit()).collect();
    (!id.is_empty()).then_some(id)
}

/// El nombre de creador («vanity») de una URL de Patreon, si es de un creador.
///
/// Reconoce `patreon.com/Nombre`, `patreon.com/Nombre/posts`,
/// `patreon.com/c/Nombre` y `patreon.com/cw/Nombre`. Un post, una colección,
/// `/home` o cualquier ruta reservada del sitio devuelven `None`: ahí no hay
/// creador que resolver, y tomar «posts» por un nombre mandaría a la API a
/// buscar un creador llamado así.
fn patreon_vanity_de_url(url: &str) -> Option<String> {
    let host = host_of(&url.to_ascii_lowercase())?;
    if !host_matches(&host, "patreon.com") {
        return None;
    }
    let sin_esquema = url.split_once("://")?.1;
    let ruta = sin_esquema.split(['?', '#']).next()?;
    let mut seg = ruta.split('/').skip(1).filter(|s| !s.is_empty());
    let primero = seg.next()?;
    let vanity = match primero {
        "c" | "cw" => seg.next()?,
        p => p,
    };
    let resto: Vec<&str> = seg.collect();
    let solo_posts = resto.len() == 1 && resto[0].eq_ignore_ascii_case("posts");
    if !(resto.is_empty() || solo_posts) {
        return None;
    }
    // Las rutas del propio sitio. La lista sale del patrón del extractor de
    // gallery-dl más las que la web usa para sus páginas.
    const RESERVADAS: &[&str] = &[
        "home", "create", "login", "signup", "search", "posts", "messages", "collection", "user",
        "profile", "api", "join", "checkout", "settings", "explore", "m", "bepatron", "policy",
        "about", "legal", "pricing", "product", "features", "apps", "hc", "c", "cw",
    ];
    let low = vanity.to_ascii_lowercase();
    if RESERVADAS.contains(&low.as_str()) || low.starts_with("id:") {
        return None;
    }
    if !vanity.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) {
        return None;
    }
    Some(vanity.to_string())
}

/// Saca el identificador de campaña de `/api/campaigns?filter[vanity]=…`.
///
/// Viene como lista: `{"data":[{"id":"10554032","type":"campaign",…}]}`. Vacía
/// cuando el creador no existe o cerró (`{"data":[]}`), y con `errors` cuando
/// el nombre no es válido. Las dos devuelven `None`.
fn patreon_campaign_de_vanity_json(texto: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(texto).ok()?;
    let id = v
        .get("data")?
        .as_array()?
        .iter()
        .find(|c| c.get("type").and_then(|t| t.as_str()) == Some("campaign"))?
        .get("id")?;
    let id = id.as_str().map(str::to_string).or_else(|| id.as_u64().map(|n| n.to_string()))?;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_digit())).then_some(id)
}

/// Cambia la URL de un creador de Patreon por su forma `id:campaña`, que
/// gallery-dl acepta SIN descargar la página del creador.
///
/// Es lo que permite que la descarga entera desde Descargas siga funcionando
/// aunque la página esté detrás del desafío de Cloudflare: la campaña se
/// resuelve aquí por la API (ver `patreon_campaign_id`) y gallery-dl recibe
/// el número hecho. Los parámetros de la URL original —`?filters[tag]=`,
/// `?sort=`— se conservan, que gallery-dl los lee tal cual.
///
/// Si no se puede resolver, devuelve la original: fallar hacia lo de antes es
/// mejor que no intentarlo.
async fn patreon_resolver_creador(url: &str, cookies: &[String]) -> String {
    if patreon_vanity_de_url(url).is_none() {
        return url.to_string();
    }
    let Some(campaign) = patreon_campaign_id(url, cookies).await else {
        return url.to_string();
    };
    let query = url.split_once('?').map(|(_, q)| q.split('#').next().unwrap_or("")).unwrap_or("");
    if query.is_empty() {
        format!("https://www.patreon.com/id:{campaign}")
    } else {
        format!("https://www.patreon.com/id:{campaign}?{query}")
    }
}

/// `{post}/{hash}` de un enlace del CDN de Patreon: lo que identifica a un
/// archivo concreto aunque cambie la firma.
///
/// Un enlace es `…/patreon-media/p/post/166592250/3cbea275…/eyJ3IjoxMDgwfQ==/1.png?token-…`.
/// La firma (`token-hash`, `token-time`) caduca; el post y el hash del medio,
/// no. Con esto se encuentra el mismo archivo en una respuesta fresca de la
/// API sin fiarse del nombre, que se repite («1.png») entre publicaciones.
fn patreon_media_clave(url: &str) -> Option<String> {
    let resto = url.split("/patreon-media/p/post/").nth(1)?;
    let mut seg = resto.split('/');
    let post = seg.next()?;
    let hash = seg.next()?;
    if post.is_empty() || hash.is_empty() || !post.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(format!("{post}/{hash}"))
}

/// Enlace FRESCO para un archivo de Patreon cuyo enlace de CDN caducó.
///
/// El respaldo general reintentaba por la URL de la publicación con gallery-dl,
/// y gallery-dl resuelve un post DESCARGANDO SU PÁGINA: la misma que ahora
/// responde con el desafío de Cloudflare. Así que el reintento moría en un
/// 403 y el archivo se daba por perdido. La API no está detrás del desafío,
/// y `patreon_listar_post` ya sabe hablar con ella: se pide el post otra vez
/// y se busca el mismo archivo —por su hash de medio, no por su nombre— con
/// una firma nueva.
async fn patreon_url_fresca(spec: &DlSpec) -> Option<String> {
    let items = patreon_listar_post(&spec.page_url, &spec.extra_args).await.ok()?;
    let clave = patreon_media_clave(&spec.url);
    if let Some(clave) = &clave {
        if let Some(it) = items.iter().find(|i| patreon_media_clave(&i.url).as_deref() == Some(clave)) {
            return Some(it.url.clone());
        }
    }
    // Sin hash que comparar (un adjunto, que va por `/file?h=…`): el nombre.
    let nombre = spec.path.file_name()?.to_string_lossy().into_owned();
    patreon_por_nombre(&nombre, items.iter().map(|i| (i.filename.as_str(), i.url.as_str())))
}

/// El enlace cuyo archivo se guardó con `nombre`, o `None` si no hay
/// exactamente uno.
///
/// POR EL NOMBRE COMPLETO, NO POR SUFIJO. Con `ends_with`, la fila
/// `…_11.zip` casaba con el adjunto `1.zip` —«…_11.zip» termina en «1.zip»—
/// y se guardaba el contenido de otro archivo con el nombre de este, sin
/// error. Aquí se reconstruye el final exacto que pone `add_url_ext`
/// (`_<título sin extensión>.<ext>`) y se exige que solo uno encaje.
fn patreon_por_nombre<'a>(nombre: &str, items: impl Iterator<Item = (&'a str, &'a str)>) -> Option<String> {
    let mut encontrados = items.filter(|(archivo, _)| {
        if archivo.is_empty() {
            return false;
        }
        let (base, ext) = archivo.rsplit_once('.').unwrap_or((archivo, ""));
        let fin = if ext.is_empty() {
            format!("_{}", sanitize(base, 40))
        } else {
            format!("_{}.{}", sanitize(base, 40), ext.to_ascii_lowercase())
        };
        nombre.ends_with(&fin) || nombre == *archivo
    });
    let primero = encontrados.next()?;
    if encontrados.next().is_some() {
        return None;
    }
    Some(primero.1.to_string())
}

/// El número de una colección de Patreon, si la URL es de una.
fn patreon_coleccion_id(url: &str) -> Option<String> {
    let u = url.to_ascii_lowercase();
    if !host_of(&u).is_some_and(|h| host_matches(&h, "patreon.com")) {
        return None;
    }
    // 1. En la RUTA: /collection/1580921
    if let Some(resto) = u.split("/collection/").nth(1) {
        let id: String = resto.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !id.is_empty() {
            return Some(id);
        }
    }
    // 2. En la QUERY: …/posts/titulo-168115193?collection=1580921
    //
    // Es la forma que reparte la propia web cuando abres un post desde una
    // colección, y solo se miraba la ruta: la URL pasaba tal cual a gallery-dl
    // y su extractor de posts se iba vacío sin decir nada.
    let query = u.split('?').nth(1)?;
    for par in query.split('&') {
        // `continue`, NO `?`: un parámetro suelto sin «=» —los hay— abortaba
        // la función entera y la colección que venía detrás no se llegaba a mirar.
        let Some((k, v)) = par.split_once('=') else { continue };
        if k == "collection" {
            let id: String = v.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !id.is_empty() {
                return Some(id);
            }
        }
    }
    None
}

/// Identificador numérico de un post de Patreon a partir de su URL.
///
/// El número va SIEMPRE al final del slug: `.../posts/yukino-oregairu-168115193`.
/// Devuelve `None` para las URL de creador o de colección, que tienen su propio
/// camino y sí funcionan por el extractor.
fn patreon_post_id(url: &str) -> Option<String> {
    let u = url.to_ascii_lowercase();
    if !host_of(&u).is_some_and(|h| host_matches(&h, "patreon.com")) {
        return None;
    }
    let resto = u.split("/posts/").nth(1)?;
    let slug = resto.split(['?', '#', '/']).next()?;
    let id: String = slug.rsplit('-').next()?.chars().filter(|c| c.is_ascii_digit()).collect();
    (id.len() >= 6).then_some(id)
}

/// Saca el identificador de campaña de la respuesta de `/api/collection/N`.
///
/// TOLERANTE A PROPÓSITO. gallery-dl lo busca en un solo sitio:
///
/// ```python
/// campaign_id = text.extr(collection["thumbnail"]["url"], "/campaign/", "/")
/// ```
///
/// y cuando esa URL no tiene esa forma, el filtro sale vacío y Patreon
/// contesta `400 Bad Request` —lo dice un comentario del propio gallery-dl—.
/// Aquí se prueban las dos vías que puede haber, en orden de fiabilidad:
///
/// 1. La relación `campaign` del JSON:API, que es donde le corresponde estar.
/// 2. Cualquier `/campaign/<número>/` del cuerpo, que cubre la de la miniatura
///    y cualquier otra URL que lo lleve dentro.
fn patreon_campaign_de_json(texto: &str) -> Option<String> {
    // 1. La relación, por el camino formal.
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(texto) {
        let id = v
            .get("data")
            .and_then(|d| d.get("relationships"))
            .and_then(|r| r.get("campaign"))
            .and_then(|c| c.get("data"))
            .and_then(|d| d.get("id"))
            .and_then(|i| i.as_str().map(str::to_string).or_else(|| i.as_u64().map(|n| n.to_string())));
        if let Some(id) = id {
            if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
                return Some(id);
            }
        }
    }
    // 2. Rebuscando por el cuerpo entero.
    let mut resto = texto;
    while let Some(i) = resto.find("/campaign/") {
        resto = &resto[i + "/campaign/".len()..];
        let id: String = resto.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !id.is_empty() {
            return Some(id);
        }
    }
    None
}

/// La misma colección, pedida por la vía del CREADOR.
///
/// POR QUÉ FUNCIONA. `PatreonCreatorExtractor` acepta un creador con la forma
/// `id:<campaña>` —lo resuelve sin mirar ninguna miniatura— y convierte los
/// parámetros `filters[...]` de la URL en filtros de la API. Así que esto:
///
/// ```text
/// patreon.com/id:123?filters[collection_id]=456
/// ```
///
/// acaba pidiendo la misma colección, pero con el `filter[campaign_id]` bien
/// puesto, que es justo lo que faltaba.
fn patreon_url_por_creador(campaign: &str, coleccion: &str) -> String {
    format!("https://www.patreon.com/id:{campaign}?filters[collection_id]={coleccion}")
}

/// ¿Es una URL de Patreon?
///
/// Importa porque Patreon falla de una manera propia: el proceso termina con
/// código 0, sin una línea en la salida de errores, y devuelve `[]`. El aviso
/// general de «suele ser falta de sesión» manda entonces a mirar unas cookies
/// que están bien.
///
/// LO QUE SE SABE, MEDIDO: de dos colecciones del mismo creador, una lista y
/// la otra no; y una PUBLICACIÓN SUELTA de un creador afectado también
/// devuelve vacío. Eso descarta el extractor de colecciones, porque las
/// publicaciones sueltas usan otro distinto.
///
/// Lo que queda por ver está en `PatreonPostExtractor`:
///
/// ```python
/// try:
///     post = bootstrap["post"]
/// except KeyError:
///     self.log.debug(bootstrap)   # solo visible con -v
///     return ()                   # ← la lista vacía
/// ```
///
/// Cuando la página no trae la clave que espera, se calla y devuelve nada. Ese
/// `debug` es el dato que falta, y solo sale con `-v`: de ahí el botón de
/// repetir con detalle en la pestaña Perfil.
fn es_patreon(url: &str) -> bool {
    host_of(&url.to_ascii_lowercase()).is_some_and(|h| host_matches(&h, "patreon.com"))
}

/// Qué proxy le está imponiendo el sistema a gallery-dl sin que nadie lo pida.
///
/// ESTA ES LA DIFERENCIA ENTRE WINDOWS Y LINUX. La opción `proxy-env` de
/// gallery-dl viene a `true` de fábrica, y su documentación dice:
///
/// > Collect proxy configuration information from environment variables
/// > (`HTTP_PROXY`, `HTTPS_PROXY`, `NO_PROXY`) **and Windows Registry
/// > settings**.
///
/// En Linux no hay registro. Así que el mismo binario, en la misma máquina y
/// la misma red, sale por caminos distintos según el sistema — y un proxy
/// muerto o mal configurado ahí produce exactamente lo que se observó: la
/// conexión no llega a establecerse, cinco reintentos con espera creciente, y
/// ni una línea de error del sitio, porque con el sitio nunca se habló.
///
/// Que un sitio funcione y otro no encaja igual: la lista de excepciones
/// (`ProxyOverride`) decide quién se salta el proxy.
///
/// Se lee con `reg.exe` y no con un crate del registro, por el mismo motivo
/// que `set_magnet_handler`: no añadir una dependencia por cuatro claves.
fn proxy_del_sistema() -> Vec<String> {
    let mut hallazgos = Vec::new();
    for v in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "NO_PROXY"] {
        if let Ok(x) = std::env::var(v) {
            if !x.trim().is_empty() {
                hallazgos.push(format!("{v}={x}"));
            }
        }
        // Las variables de entorno distinguen mayúsculas en algunos sistemas.
        if let Ok(x) = std::env::var(v.to_ascii_lowercase()) {
            if !x.trim().is_empty() {
                hallazgos.push(format!("{}={x}", v.to_ascii_lowercase()));
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        const KEY: &str =
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings";
        let leer = |valor: &str| -> Option<String> {
            let out = std::process::Command::new("reg")
                .args(["query", KEY, "/v", valor])
                .creation_flags(NO_WINDOW)
                .output()
                .ok()?;
            if !out.status.success() {
                return None;
            }
            let txt = String::from_utf8_lossy(&out.stdout).into_owned();
            // La línea tiene tres campos: «    ProxyServer    REG_SZ    valor».
            // Se saltan el nombre y el tipo y se une el resto: un ProxyServer
            // puede llevar varios cuando define uno por protocolo.
            let linea = txt.lines().find(|l| l.trim_start().starts_with(valor))?;
            let resto: Vec<&str> = linea.split_whitespace().skip(2).collect();
            (!resto.is_empty()).then(|| resto.join(" "))
        };
        let activo = leer("ProxyEnable").map(|v| v.ends_with('1')).unwrap_or(false);
        if activo {
            hallazgos.push(format!(
                "registro de Windows: ProxyEnable=1, ProxyServer={}",
                leer("ProxyServer").unwrap_or_else(|| "?".into())
            ));
            if let Some(o) = leer("ProxyOverride") {
                hallazgos.push(format!("excepciones del proxy: {o}"));
            }
        }
    }
    hallazgos
}

/// Tope para una búsqueda en un booru.
///
/// Corto a propósito. Un booru sano contesta en 2-5 segundos; pasados 25 no
/// está pensando, está bloqueando o reintentando por dentro. Esperar 90 s
/// «por si acaso» solo consigue que el usuario crea que la aplicación se ha
/// colgado, que es exactamente el problema que este tope venía a resolver.
/// Plazo base de una búsqueda en un booru.
///
/// Eran 25 s y se quedaban cortos. Danbooru, AIBooru, Konachan y e621 están
/// detrás de Cloudflare: la primera petición puede llevarse varios segundos
/// resolviendo su comprobación antes de que empiece nada. Safebooru y yande.re
/// no lo están, y son justo los dos que nunca han fallado.
///
/// 45 s no arregla un sitio caído, pero deja de cortar a uno que solo es lento.
const BOORU_TIMEOUT: Duration = Duration::from_secs(45);

/// Cómo se presenta la aplicación ante quien pide que los clientes se
/// identifiquen.
///
/// Danbooru lo dice con estas palabras en su `help:api`:
///
/// > Clients should identify themselves with a unique User-Agent header that
/// > contains your user ID. **Don't impersonate browsers or use the default
/// > header of your library.** Badly-behaved bots will be banned swiftly.
///
/// Hasta la v1.8.5 se le mandaba un User-Agent de Chrome sobre la huella TLS
/// de `requests`, que no es un disfraz convincente sino una contradicción: un
/// bot fingiendo ser navegador puntúa peor que uno que dice su nombre. El
/// nombre de usuario va dentro cuando se conoce, que es lo más parecido al
/// `user #id` que piden y lo que permite que un administrador sepa a quién
/// avisar antes de banear. Fuente: danbooru.donmai.us/wiki_pages/help:api.
fn ua_identificado(usuario: &str) -> String {
    let base = concat!(
        "TodoDownloader/",
        env!("CARGO_PKG_VERSION"),
        " (+https://github.com/AcidClawX41/todo-downloader)"
    );
    let u = usuario.trim();
    if u.is_empty() {
        base.to_string()
    } else {
        format!("{base} (user {u})")
    }
}

/// Con qué se habla a un booru: cookies y User-Agent, según lo que pida.
///
/// Dos contratos distintos, y meterlos en el mismo saco es lo que causó el
/// 403 de la v1.8.5:
///
/// - Sitios que PIDEN identificación (Danbooru, e621): se les dice quién eres.
///   Ni cookies de navegador ni User-Agent prestado.
/// - El resto (AIBooru, Konachan): sesión del navegador como siempre. AIBooru
///   lleva además su clave de API, que va por otro camino —el archivo de
///   configuración— y no tiene nada que ver con el User-Agent.
///
/// LOS DOS CASOS ESTABAN JUNTOS Y ERA UN FALLO: a AIBooru se le mandaba un
/// User-Agent propio porque admitía clave, y pasó de contestar 403 a no
/// contestar nada hasta agotar el plazo. Su fork no pide identificación; solo
/// Danbooru y e621 lo piden.
fn sesion_para_booru(
    site: &booru::Site,
    settings: &Settings,
    cred: &BooruCred,
) -> (Vec<String>, String) {
    // NI UNA COOKIE A LA FAMILIA DANBOORU, tenga clave o no.
    //
    // Medido, no deducido: la versión de Linux de la v1.8.5 lista Danbooru y
    // AIBooru con «sin cookies» en la barra lateral, sin cuenta y sin clave de
    // API. Lo único que la de Windows hacía de más era mandar un `cookies.txt`
    // con una `cf_clearance` vieja de esos dominios.
    //
    // Una cookie caducada NO es equivalente a ninguna cookie: la primera
    // presenta un permiso inválido y se gana un rechazo; la segunda entra por
    // la puerta normal. Es el mismo fallo que las cookies de YouTube en la
    // v1.6.0 —mandar credenciales a quien no las pide— y ya está en dos sitios
    // más de este archivo.
    if site.se_identifica() || site.admite_clave() {
        return (Vec::new(), ua_identificado(&cred.user));
    }
    let ck = if booru_needs_cookies(site.dominio()) {
        cookie_args(settings)
    } else {
        Vec::new()
    };
    (ck, settings.user_agent.clone())
}

/// ¿Este booru está detrás de Cloudflare?
///
/// OJO: esto ya NO decide por sí solo si se mandan cookies.
/// Lo decide `sesion_para_booru`, y a los sitios con clave de API no se les
/// manda ninguna aunque estén en esta lista: la clave hace ese trabajo mejor.
/// En la práctica el único que sigue llegando aquí es Konachan, que ni
/// publica política de clientes ni ofrece clave.
///
/// Danbooru, AIBooru, Konachan y e621 están **detrás de Cloudflare**, y son
/// exactamente los cuatro que fallan. Safebooru y yande.re no lo están, y son
/// los dos que nunca han dado problemas. Eso no es casualidad: la comprobación
/// de Cloudflare se pasa una vez en el navegador y deja una cookie
/// `cf_clearance`; sin ella, cada petición vuelve a empezar por el desafío, y
/// ahí es donde se va el tiempo hasta agotar el plazo.
///
/// Y hay una segunda razón, propia de cada sitio: en Danbooru y AIBooru, quien
/// ha iniciado sesión puede buscar con más etiquetas y ve el catálogo completo.
/// La sesión no solo desatasca, también amplía lo que se puede pedir.
///
/// POR QUÉ NO A TODOS: mandar cookies donde no hacen falta ya rompió YouTube en
/// la v1.6.0. La política de este proyecto es enviarlas solo donde constan
/// necesarias, y esta lista es esa constancia.
fn booru_needs_cookies(url: &str) -> bool {
    let u = url.to_ascii_lowercase();
    ["donmai.us", "aibooru.online", "konachan.com", "konachan.net", "e621.net", "e926.net"]
        .iter()
        .any(|h| u.contains(h))
}

/// Segundos entre peticiones al buscar en un booru.
///
/// No todos aprietan igual. Danbooru y AIBooru comparten motor y el límite
/// para quien no ha iniciado sesión es estrecho; Konachan es un servidor
/// pequeño y lento. Safebooru, e621 y yande.re aguantan bastante más, y
/// castigarlos con la misma pausa solo haría la búsqueda lenta sin motivo.
fn booru_pacing(url: &str) -> &'static str {
    let u = url.to_ascii_lowercase();
    if u.contains("donmai.us") || u.contains("aibooru") || u.contains("konachan") {
        "1.5"
    } else {
        "0.5"
    }
}
/// Silencio máximo de gallery-dl mientras lista una galería, sin contar las
/// esperas que él mismo anuncia (ver `run_lineas_timeout`). Cinco minutos
/// sobran: Instagram se espacia de 6 a 12 s entre peticiones, y Facebook, el
/// más lento, entrega algo con cada foto.
const GALLERY_TIMEOUT: Duration = Duration::from_secs(300);

/// Tras un «Waiting for … until …» de gallery-dl: la ventana de X es de quince
/// minutos, y se deja un margen.
const GALLERY_ESPERA_LIMITE: Duration = Duration::from_secs(20 * 60);

#[allow(clippy::too_many_arguments)]
async fn booru_search(
    program: String,
    url: String,
    page: u32,
    per_page: u32,
    auth_cfg: Option<String>,
    tx: UnboundedSender<Ev>,
    epoch: u64,
    cancelar: Arc<AtomicBool>,
    cookies: Vec<String>,
    ua: String,
    ipv4: bool,
) {
    let first = (page.saturating_sub(1)) * per_page + 1;
    let last = first + per_page - 1;

    // Credenciales en archivo temporal, NO en la línea de comandos (ver
    // booru::auth_config). Se borra pase lo que pase, también si falla.
    let cfg_path = match &auth_cfg {
        Some(json) => write_booru_auth(json).await,
        None => None,
    };

    let mut cmd = tokio::process::Command::new(&program);
    utf8_env(&mut cmd);
    cmd.args(["-j", "--range", &format!("{first}-{last}"), "--no-download"]);
    // RITMO ENTRE PETICIONES. Todas las demás invocaciones de gallery-dl de
    // esta aplicación lo llevan; esta era la única que no, y se notaba justo
    // en los sitios con el límite más estrecho.
    //
    // Y pesa más de lo que parece por cómo funciona `--range`: es un filtro
    // sobre lo que el extractor va emitiendo, no un salto. Para darte la
    // página 5 el extractor recorre igualmente los 200 primeros posts, o sea
    // varias llamadas a la API. Sin pausa entre ellas, Danbooru y AIBooru
    // —mismo motor, límite anónimo estrecho— y Konachan responden 429 o
    // simplemente dejan de contestar.
    cmd.args(["--sleep-request", booru_pacing(&url)]);

    // FORZAR IPv4. `source-address` ata el zócalo del cliente a una dirección
    // local; con la comodía IPv4 el resultado es que las direcciones IPv6 del
    // sitio ni se intentan. gallery-dl no tiene un `-4` como yt-dlp, y esta es
    // la vía que su documentación deja.
    if ipv4 {
        cmd.args(["-o", "source-address=0.0.0.0"]);
    }

    // SESIÓN DEL NAVEGADOR, solo para los sitios que la necesitan.
    if !cookies.is_empty() {
        cmd.args(&cookies);
    }
    // El User-Agent va JUNTO a las cookies y no por su cuenta.
    //
    // Cloudflare ata la cookie `cf_clearance` a tu dirección **y al
    // User-Agent que la obtuvo**. Mandar la cookie con un User-Agent distinto
    // —el de gallery-dl— la invalida: el desafío vuelve a saltar y parece que
    // la sesión no sirva. Es el mismo motivo por el que Ajustes tiene el botón
    // «Detectar desde mi navegador».
    if !ua.trim().is_empty() {
        cmd.args(["--user-agent", ua.trim()]);
    }

    // Copia legible del comando, SIN datos sensibles: del cookies.txt solo el
    // nombre del archivo —nunca la ruta del perfil de usuario— y del
    // User-Agent solo si lo hay, no cuál. Lo que interesa comparar son las
    // OPCIONES, no las credenciales.
    let cmd_visible = {
        let mut v: Vec<String> = vec![
            "gallery-dl".into(),
            "-j".into(),
            "--range".into(),
            format!("{first}-{last}"),
            "--no-download".into(),
            "--sleep-request".into(),
            booru_pacing(&url).into(),
        ];
        if cfg_path.is_some() {
            v.push("-c <credenciales>".into());
        }
        let mut it = cookies.iter();
        while let (Some(k), Some(val)) = (it.next(), it.next()) {
            let mostrado = if k == "--cookies" {
                std::path::Path::new(val)
                    .file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "cookies.txt".into())
            } else {
                val.clone()
            };
            v.push(format!("{k} {mostrado}"));
        }
        if !ua.trim().is_empty() {
            // EL NUESTRO SE ENSEÑA ENTERO. Ocultar el User-Agent del navegador
            // tiene sentido —identifica al usuario—, pero el de la aplicación
            // es público a propósito: está para que un administrador sepa
            // quién llama. Taparlo dejó un diagnóstico en el que no se podía
            // ver cuál de los dos se estaba mandando, que era justo el dato
            // que hacía falta para entender un plazo agotado sin respuesta.
            if ua.starts_with("TodoDownloader/") {
                v.push(format!("--user-agent \"{}\"", ua.trim()));
            } else {
                v.push("--user-agent <el tuyo>".into());
            }
        }
        v.push(format!("\"{url}\""));
        v.join(" ")
    };
    if let Some(p) = &cfg_path {
        cmd.arg("-c").arg(p);
    }
    cmd.arg("--").arg(&url);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }

    // El plazo crece con la profundidad de la página, porque el coste crece
    // con ella: la página 5 obliga al extractor a recorrer 200 posts. Un tope
    // fijo de 25 s funcionaba en la primera página y cortaba las siguientes,
    // que es exactamente la forma que tenía el fallo: «al principio va y luego
    // deja de responder».
    let plazo = BOORU_TIMEOUT + Duration::from_secs(20 * u64::from(page.saturating_sub(1)).min(9));
    let result = run_capture_timeout(cmd, plazo, Some(cancelar)).await;

    // Borrado inmediato: el archivo solo existe mientras dura la búsqueda
    if let Some(p) = &cfg_path {
        let _ = tokio::fs::remove_file(p).await;
    }

    match result {
        Ok((_st, stdout, stderr)) => {
            let stdout = stdout.as_str();
            if stdout.trim().is_empty() {
                let err = stderr.as_str();
                let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("sin resultados");
                let msg: String = last.chars().take(300).collect();
                // UN PLAZO AGOTADO NO ES UN RECHAZO. Si el sistema está
                // imponiendo un proxy, decirlo aquí ahorra buscar el fallo en
                // las credenciales, que es donde no está.
                let px = proxy_del_sistema();
                let extra = if px.is_empty() {
                    String::new()
                } else {
                    format!(
                        "\n\n{}\n  {}",
                        msg_lang(
                            "OJO: el sistema le está imponiendo un proxy a gallery-dl. Un proxy \
                             muerto o con excepciones explica que unos sitios vayan y otros no, \
                             y que en Linux funcione y en Windows no —solo Windows tiene registro.",
                            "NOTE: the system is forcing a proxy on gallery-dl. A dead proxy, or \
                             one with exceptions, explains why some sites work and others do not, \
                             and why Linux works and Windows does not \u{2014} only Windows has a registry.",
                        ),
                        px.join("\n  ")
                    )
                };
                let _ = tx.send(Ev::BooruError(
                    format!("{msg}{extra}\n\n$ {cmd_visible}"),
                    epoch,
                ));
                return;
            }
            match booru::parse(stdout) {
                Ok(posts) => {
                    let _ = tx.send(Ev::BooruResults(posts, epoch));
                }
                Err(e) => {
                    let _ = tx.send(Ev::BooruError(e, epoch));
                }
            }
        }
        Err(e) => {
            // Con el comando delante. Es la única forma de comparar lo que hace
            // el buscador con lo que hace una descarga de galería completa, que
            // usa el MISMO gallery-dl contra el MISMO sitio y sí funciona: si
            // los dos caminos difieren, la diferencia está aquí escrita.
            let _ = tx.send(Ev::BooruError(format!("{e}\n\n$ {}", cmd_visible), epoch));
        }
    }
}

/// Hash corto y estable de una URL, para indexar miniaturas sin depender de la
/// posición en una lista que se reordena en cada búsqueda.
fn hash_url(u: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    u.hash(&mut h);
    h.finish()
}

/// Cosecha una etiqueta de personaje y devuelve los artistas que la dibujan.
///
/// POR QUÉ VARIAS PÁGINAS: con una sola, un artista con tres posts y otro con
/// dieciocho aparecen casi igualados y el orden por relevancia deja de
/// significar nada. Tres páginas —trescientos posts— bastan para que la
/// diferencia se vea, medido sobre datos reales.
///
/// El ritmo entre páginas no es cortesía opcional: es un sitio público que no
/// nos debe nada y al que se le piden trescientos posts de golpe.
#[allow(clippy::too_many_arguments)]
/// Sesión y User-Agent para hablar con un booru desde `reqwest`.
///
/// POR QUÉ HACE FALTA, y es la causa de que la cosecha de Danbooru volviera
/// vacía mientras la pestaña Booru sí entraba: aquella habla por gallery-dl,
/// que recibe las cookies y el User-Agent; la cosecha usaba `reqwest` pelado,
/// sin ninguna de las dos cosas. Danbooru y AIBooru están detrás de Cloudflare
/// y sin `cf_clearance` —que va atada al User-Agent que la ganó— devuelven el
/// desafío en vez de datos.
///
/// El `cookies.txt` manda sobre el navegador, igual que en el resto de la
/// aplicación, y se filtra POR DOMINIO: un `cookies.txt` exportado lleva la
/// sesión de todos los sitios visitados, y mandarle a Danbooru la de Instagram
/// no es un descuido menor.
struct SesionBooru {
    ua: String,
    /// Credenciales de API por dominio, para Basic Auth.
    ///
    /// La cosecha pega a `posts.json` de Danbooru y de AIBooru, que son
    /// exactamente los dos sitios que ofrecen clave. Con ella desaparece el
    /// tope de paginación del anónimo —que es el que corta la cosecha a
    /// medias— y deja de hacer falta pelearse con la `cf_clearance`.
    api: std::collections::HashMap<String, (String, String)>,
    /// Cabecera `Cookie` por dominio. Vacía si no hay nada que mandar.
    cookies: std::collections::HashMap<String, String>,
    /// Por qué NO se manda sesión, cuando no se manda. Sin esto, un
    /// `cookies.txt` ilegible o un navegador que no se puede leer dejaban a la
    /// cosecha saliendo a pelo sin que nadie se enterara.
    traza: Vec<String>,
}

/// Resuelve la sesión. **Bloquea**: lee un archivo y, si toca, la base de
/// datos de cookies de Firefox, que hay que copiar antes de abrir porque el
/// navegador la tiene bloqueada mientras corre. Por eso se llama desde
/// `spawn_blocking` y no desde el hilo de la interfaz, que se quedaría
/// congelado el tiempo que tarde el disco.
fn sesion_booru(
    cookies_file: String,
    navegador: String,
    ua: String,
    api: std::collections::HashMap<String, (String, String)>,
) -> SesionBooru {
    let mut cookies = std::collections::HashMap::new();
    let mut traza: Vec<String> = Vec::new();

    // LOS DOMINIOS SALEN DE `booru::SITES`, no de una lista aparte.
    //
    // La versión anterior traía dos escritos a mano —Danbooru y AIBooru— y esa
    // clase de lista se queda desfasada en silencio: el día que se añada un
    // booru, la cosecha dejaría de mandarle sesión y nadie sabría por qué.
    // yande.re y Konachan no la piden hoy, pero mandársela no cuesta nada y no
    // sale de su dominio.
    let dominios: Vec<String> = booru::SITES.iter().map(|s| s.dominio().to_string()).collect();

    let ruta = cookies_file.trim();
    if !ruta.is_empty() {
        match std::fs::read_to_string(ruta) {
            Ok(txt) => {
                for d in &dominios {
                    if let Some(h) = v2ph::cookie_header_de(&txt, d) {
                        cookies.insert(d.clone(), h);
                    }
                }
            }
            // Un cookies.txt configurado que no se puede leer es un fallo del
            // usuario que merece decirse, no tragarse.
            // `msg_lang` toma `&'static str` y aquí el texto lleva el error
            // dentro, así que se compone a mano.
            Err(e) => traza.push(if i18n::lang() == i18n::Lang::Es {
                format!("no se pudo leer el cookies.txt ({e})")
            } else {
                format!("could not read the cookies.txt ({e})")
            }),
        }
    }

    // Solo si el archivo no dio nada para ese dominio: el mismo orden de
    // prioridad que ya usa el resto de la aplicación.
    let nav = navegador.trim().to_ascii_lowercase();
    if !nav.is_empty() {
        if nav == "firefox" {
            for d in &dominios {
                if cookies.contains_key(d) {
                    continue;
                }
                if let Some(h) = cookies::firefox_cookie_header_diag(d).cookie {
                    cookies.insert(d.clone(), h);
                }
            }
        } else if cookies.is_empty() {
            // LEER EL NAVEGADOR SOLO CUBRE FIREFOX, y callarse aquí era el
            // fallo: con Chrome seleccionado la cosecha no mandaba nada y el
            // usuario veía «Danbooru no respondió» creyendo que su sesión iba
            // dentro. Chromium cifra sus cookies y ninguna herramienta externa
            // las lee en Windows.
            traza.push(if i18n::lang() == i18n::Lang::Es {
                format!(
                    "tienes «{nav}» seleccionado, pero leer cookies del navegador solo \
                     funciona con Firefox: usa un cookies.txt"
                )
            } else {
                format!(
                    "you have «{nav}» selected, but reading browser cookies only works with \
                     Firefox: use a cookies.txt instead"
                )
            });
        }
    }

    // Solo se descartan las cookies de quien pide identificación: ahí una
    // cookie de navegador junto a un Basic Auth de API es la incoherencia que
    // hay que evitar. AIBooru quiere las dos cosas y se las queda.
    cookies.retain(|d, _| {
        !booru::SITES
            .iter()
            .any(|s| s.dominio() == d && s.se_identifica())
    });

    SesionBooru { ua, api, cookies, traza }
}

impl SesionBooru {
    /// Aplica User-Agent y, si la hay, la cookie de ESE dominio.
    fn aplicar(&self, req: reqwest::RequestBuilder, url: &str) -> reqwest::RequestBuilder {
        let host = host_of(url).unwrap_or_default();
        // CREDENCIALES ANTES QUE COOKIES, y excluyentes.
        //
        // Con clave de API no hace falta la sesión del navegador, y mandar las
        // dos cosas es la incoherencia que este ADR viene a quitar: una cookie
        // de sesión de navegador junto a un Basic Auth de API no se parece a
        // nada que haga un cliente de verdad.
        if let Some((u, k)) = self.api.get(&host) {
            // El User-Agent depende de si ESE sitio pide identificación, no de
            // si hay clave: son cosas independientes. AIBooru lleva clave y
            // aun así quiere que se le hable como a un navegador.
            let ua = match booru::SITES.iter().find(|s| s.dominio() == host) {
                Some(s) if s.se_identifica() => ua_identificado(u),
                _ => self.ua.clone(),
            };
            return req
                .header(reqwest::header::USER_AGENT, ua)
                .basic_auth(u, Some(k));
        }
        let mut req = req.header(reqwest::header::USER_AGENT, &self.ua);
        if let Some(h) = self.cookies.get(&host).cloned() {
            req = req.header(reqwest::header::COOKIE, h);
        }
        req
    }
}

/// Lo que ha dado un booru con el motor de Danbooru.
struct CosechaBooru {
    posts: Vec<artistas::PostBooru>,
    nombres: Vec<String>,
    /// Al menos una página con contenido.
    ///
    /// NO es lo mismo que «no falló»: una etiqueta que ese booru no tiene
    /// devuelve `[]` con un 200 perfectamente correcto. Se distinguen porque
    /// al usuario le importan cosas distintas — «ahí no hay nada de este
    /// personaje» y «ahí no me dejan entrar» piden respuestas distintas.
    ok: bool,
    fallo: Option<String>,
    cancelado: bool,
}

/// Cosecha en un booru que corre el motor de Danbooru.
///
/// Danbooru y AIBooru sirven el mismo `posts.json` con los mismos campos, así
/// que el bucle es uno solo. Tener dos copias de esto era la forma segura de
/// arreglar un fallo en una y dejarlo vivo en la otra.
async fn cosechar_como_danbooru(
    client: &reqwest::Client,
    sesion: &SesionBooru,
    url_de: impl Fn(u32) -> String,
    paginas: u32,
    cancelar: &Arc<AtomicBool>,
) -> CosechaBooru {
    let mut r = CosechaBooru {
        posts: Vec::new(),
        nombres: Vec::new(),
        ok: false,
        fallo: None,
        cancelado: false,
    };
    for p in 1..=paginas.max(1) {
        if cancelar.load(Ordering::Relaxed) {
            r.cancelado = true;
            return r;
        }
        tokio::time::sleep(Duration::from_millis(900)).await;
        if cancelar.load(Ordering::Relaxed) {
            r.cancelado = true;
            return r;
        }
        let url = url_de(p);
        let resp = match sesion.aplicar(client.get(&url), &url).send().await {
            Ok(resp) => resp,
            Err(e) => {
                r.fallo = Some(e.to_string());
                break;
            }
        };
        if !resp.status().is_success() {
            r.fallo = Some(format!("HTTP {}", resp.status().as_u16()));
            break;
        }
        let Ok(txt) = resp.text().await else {
            r.fallo = Some(msg_lang("respuesta ilegible", "unreadable response").to_string());
            break;
        };
        let lote = artistas::parse_posts_danbooru(&txt);
        if lote.is_empty() {
            break;
        }
        r.ok = true;
        for q in &lote {
            if !q.artista.is_empty() && !r.nombres.contains(&q.artista) {
                r.nombres.push(q.artista.clone());
            }
        }
        r.posts.extend(lote);
    }
    r
}

#[allow(clippy::too_many_arguments)]
async fn cosechar_artistas(
    client: reqwest::Client,
    tag: String,
    paginas: u32,
    cookies_file: String,
    navegador: String,
    ua: String,
    api: std::collections::HashMap<String, (String, String)>,
    tx: UnboundedSender<Ev>,
    epoch: u64,
    cancelar: Arc<AtomicBool>,
) {
    // Fuera del hilo de la interfaz: leer la base de Firefox toca disco.
    let sesion =
        tokio::task::spawn_blocking(move || sesion_booru(cookies_file, navegador, ua, api))
        .await
        .unwrap_or_else(|_| SesionBooru {
            ua: UA.to_string(),
            api: std::collections::HashMap::new(),
            cookies: std::collections::HashMap::new(),
            traza: Vec::new(),
        });
    // Cómo se llama en chino. Una petición, al principio, para que el nombre
    // esté disponible mientras el resto de la cosecha sigue trabajando.
    let url_wiki = artistas::url_wiki(&tag);
    if let Ok(r) = sesion.aplicar(client.get(&url_wiki), &url_wiki).send().await {
        if r.status().is_success() {
            if let Ok(txt) = r.text().await {
                let alias = artistas::alias_chinos(&txt);
                if !alias.is_empty() {
                    let _ = tx.send(Ev::ArtistasAlias(alias, epoch));
                }
            }
        }
    }

    let mut posts: Vec<artistas::PostBooru> = Vec::new();
    let mut fallo: Option<String> = None;
    let mut hechas: Vec<&str> = Vec::new();
    let mut fallidas: Vec<String> = Vec::new();

    // ---- Primera cosecha: los boorus de MOEBOORU ----
    //
    // ERA UN BLOQUE ESCRITO A MANO PARA yande.re. Ahora es una tabla, y por el
    // mismo motivo que `booru::SITES`: añadir una fuente tiene que ser una
    // línea, no copiar cuarenta. Konachan entró así, sin tocar el parseo.
    //
    // Aportan los artistas ORIGINALES: su campo `source` apunta a la
    // publicación de la que salió cada imagen.
    let paginas_por_fuente = paginas.max(1);
    let total_pasos = (artistas::BOORUS_MOEBOORU.len() as u32) * paginas_por_fuente;
    let mut paso = 0u32;

    for host in artistas::BOORUS_MOEBOORU {
        let mut dio_algo = false;
        let mut suyo: Option<String> = None;
        for p in 1..=paginas_por_fuente {
            // Parada pedida por el usuario. Se comprueba ANTES de dormir y
            // antes de pedir: varias fuentes con pausa son muchos segundos, y
            // sin esto no había forma de cambiar de personaje sin esperar.
            if cancelar.load(Ordering::Relaxed) {
                return;
            }
            if paso > 0 {
                tokio::time::sleep(Duration::from_millis(900)).await;
                if cancelar.load(Ordering::Relaxed) {
                    return;
                }
            }
            paso += 1;
            let _ = tx.send(Ev::ArtistasProgreso(paso, total_pasos, epoch));
            let url = artistas::url_cosecha_moebooru(host, &tag, p);
            match client.get(&url).send().await {
                Ok(r) if r.status().is_success() => match r.text().await {
                    Ok(txt) => {
                        let lote = artistas::parse_posts(&txt);
                        // Una página vacía significa que la etiqueta se acabó
                        // en ESTE booru: se pasa al siguiente, no se corta todo.
                        if lote.is_empty() {
                            break;
                        }
                        dio_algo = true;
                        posts.extend(lote);
                    }
                    Err(e) => {
                        suyo = Some(e.to_string());
                        break;
                    }
                },
                Ok(r) => {
                    suyo = Some(format!("HTTP {}", r.status().as_u16()));
                    break;
                }
                Err(e) => {
                    suyo = Some(e.to_string());
                    break;
                }
            }
        }
        if dio_algo {
            hechas.push(host);
        } else if let Some(e) = suyo {
            fallidas.push(format!("{host} ({e})"));
            // Se conserva por si NINGUNA fuente da nada: el mensaje de error
            // final necesita algo concreto que enseñar.
            fallo = Some(e);
        }
    }
    // ---- Segunda cosecha: los boorus del motor de DANBOORU ----
    //
    // También una tabla. Son ESTRICTAMENTE ADICIONALES: contestan a veces con
    // un desafío de Cloudflare que no hay forma de resolver desde aquí, y su
    // fallo no puede vaciar lo que los Moebooru ya han dado. Pero tampoco se
    // traga: cada una dice si respondió y por qué no.
    //
    // Danbooru trae el NOMBRE del artista en `tag_string_artist`, que es la
    // llave de su base de fichas —donde están las redes chinas—. AIBooru trae
    // a quien todos los demás rechazan por norma: los que generan con IA.
    let mut nombres: Vec<String> = Vec::new();

    for (nombre, host) in artistas::BOORUS_DANBOORU {
        let c = cosechar_como_danbooru(
            &client,
            &sesion,
            |p| artistas::url_cosecha_danbooru_en(host, &tag, p),
            paginas,
            &cancelar,
        )
        .await;
        if c.cancelado {
            return;
        }
        if c.ok {
            hechas.push(nombre);
        } else if let Some(e) = c.fallo {
            // Un «HTTP 403» a secas manda a buscar en el sitio equivocado. Lo
            // que Cloudflare pide es UNA cookie concreta, y aquí se sabe si
            // iba dentro de lo que se mandó: decirlo convierte «no respondió»
            // en algo que el usuario puede arreglar en dos minutos.
            // Con clave de API, culpar a Cloudflare sería mandar al usuario a
            // buscar donde no está: ahí un 403 significa credenciales o
            // permisos, no desafío. Cada camino tiene su propia explicación.
            // `*host`: recorrer `&[(&str, &str)]` da `&&str`, y con un
            // `HashMap<String, _>` el genérico se infiere ANTES de que pueda
            // saltar la coerción, así que pide `String: Borrow<&str>` —que no
            // existe—. En `push` y en `format!` sí coacciona sola; aquí no.
            let nota = if sesion.api.contains_key(*host) {
                msg_lang(
                    ", con tu clave de API: revisa que sea correcta",
                    ", with your API key: check that it is correct",
                )
            } else if !sesion
                .cookies
                .get(*host)
                .is_some_and(|h| v2ph::header_tiene_clearance(h))
            {
                msg_lang(", sin cf_clearance", ", no cf_clearance")
            } else {
                ""
            };
            fallidas.push(format!("{nombre} ({e}{nota})"));
        }
        // Un 200 con la lista vacía no es un fallo: esa etiqueta no está en
        // ese booru y punto. No se anuncia como avería lo que no lo es.
        for n in c.nombres {
            if !nombres.contains(&n) {
                nombres.push(n);
            }
        }
        posts.extend(c.posts);
    }

    // Un fallo a mitad no tira lo ya cosechado: es mejor una lista corta que
    // ninguna, y la interfaz dirá que está incompleta.
    if posts.is_empty() {
        let msg = fallo.unwrap_or_else(|| {
            msg_lang("sin resultados para esa etiqueta", "no results for that tag").to_string()
        });
        let _ = tx.send(Ev::ArtistasError(msg, epoch));
        return;
    }

    // Qué aportó cada fuente. La versión anterior de esto se callaba cuando
    // Danbooru fallaba, y el resultado era una lista sin un solo artista chino
    // y ninguna pista de por qué: exactamente el fallo mudo que este proyecto
    // lleva persiguiendo desde la v1.5.
    // Lo que la sesión NO pudo aportar va delante: un `cookies.txt` ilegible o
    // un navegador que no se puede leer explican el 403 mucho mejor que el
    // propio 403.
    let prefijo_sesion = if sesion.traza.is_empty() {
        String::new()
    } else {
        format!("{}  ", sesion.traza.join("  "))
    };
    // Se nombra CADA fuente, la que dio y la que no, con su motivo. Un aviso
    // que solo dijera «incompleto» obligaría a adivinar cuál de las tres se
    // cayó, y cada ausencia cuesta gente distinta: sin Danbooru faltan las
    // redes chinas, sin AIBooru faltan los que generan con IA.
    let mut aviso = if hechas.is_empty() {
        msg_lang("Ninguna fuente respondió.", "No source answered.").to_string()
    } else {
        format!(
            "{} {}.",
            msg_lang("Cosechado de:", "Harvested from:"),
            hechas.join(", ")
        )
    };
    if !fallidas.is_empty() {
        aviso.push(' ');
        aviso.push_str(msg_lang("No respondieron:", "No answer from:"));
        aviso.push(' ');
        aviso.push_str(&fallidas.join(", "));
        aviso.push_str(msg_lang(
            ". Danbooru y AIBooru dan una clave de API gratuita en tu perfil: con ella se \
             acabaron el desafío de Cloudflare y el tope de páginas del anónimo. Se pone \
             una vez, en Ajustes.",
            ". Danbooru and AIBooru give you a free API key on your profile page: with one, \
             Cloudflare's challenge and the anonymous page cap both go away. You set it \
             once, in Settings.",
        ));
        if !hechas.contains(&"Danbooru") {
            aviso.push(' ');
            aviso.push_str(msg_lang(
                "Sin Danbooru faltan los artistas que solo están ahí, que son la mayoría \
                 de los que publican en Weibo o Lofter.",
                "Without Danbooru the artists that exist only there are missing, and those \
                 are most of the ones who publish on Weibo or Lofter.",
            ));
        }
        if !hechas.contains(&"AIBooru") {
            aviso.push(' ');
            aviso.push_str(msg_lang(
                "Sin AIBooru faltan los artistas de IA: ni Danbooru ni yande.re catalogan \
                 esa obra, así que no los cubre ninguna otra fuente.",
                "Without AIBooru the AI artists are missing: neither Danbooru nor yande.re \
                 catalogue that work, so no other source covers them.",
            ));
        }
    }
    // Completo = las TRES cosechas Y sin nada que reprocharle a la sesión.
    let completo = fallidas.is_empty() && sesion.traza.is_empty();
    let _ = tx.send(Ev::ArtistasAviso(
        format!("{prefijo_sesion}{aviso}"),
        completo,
        epoch,
    ));

    let mut lista = artistas::agrupar(&posts);
    enriquecer_artistas(&client, &sesion, &mut lista, &nombres, &posts, &tx, epoch, &cancelar).await;
    let _ = tx.send(Ev::ArtistasListos(lista, epoch));
}

/// Cuántos artistas se enriquecen con su ficha de Danbooru.
///
/// Cada uno cuesta una petición. Veinticinco cubre de sobra lo que se mira de
/// verdad —la lista se ordena por posts del personaje, y de la mitad para
/// abajo casi todos tienen uno o dos— sin convertir una búsqueda en cien
/// peticiones.
const ARTISTAS_ENRIQUECIDOS: usize = 25;

/// Le pregunta a la base de artistas de Danbooru por las demás casas de cada
/// artista, y las fusiona.
///
/// AQUÍ ES DONDE APARECEN LAS REDES CHINAS. El campo `source` de un post da
/// UNA dirección: la de esa imagen. La ficha del artista las da todas, y ahí
/// están Weibo y Lofter, que en el `source` de yande.re no salen nunca —
/// medido: 135 fuentes de tres etiquetas de gacha, cero.
#[allow(clippy::too_many_arguments)]
async fn enriquecer_artistas(
    client: &reqwest::Client,
    sesion: &SesionBooru,
    lista: &mut Vec<artistas::Artista>,
    nombres: &[String],
    posts: &[artistas::PostBooru],
    tx: &UnboundedSender<Ev>,
    epoch: u64,
    cancelar: &Arc<AtomicBool>,
) {
    let mut consultas = 0usize;
    let total = lista.len().min(ARTISTAS_ENRIQUECIDOS);

    for (i, a) in lista.iter_mut().take(ARTISTAS_ENRIQUECIDOS).enumerate() {
        if cancelar.load(Ordering::Relaxed) {
            return;
        }
        let _ = tx.send(Ev::ArtistasProgreso(i as u32 + 1, total as u32, epoch));
        let id = a.principal().id.clone();
        if let Some(nuevos) = ficha_artista(client, sesion, &id).await {
            a.fusionar(nuevos);
        }
        consultas += 1;
        if consultas < total {
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
    }

    // Nombres que Danbooru atribuyó pero cuyo `source` no nombraba a nadie —una
    // URL de obra de Pixiv, por ejemplo—. Son justo los que más interesan: un
    // artista que solo publica en chino no deja rastro en el `source`, pero sí
    // tiene ficha. Solo entran si la ficha da alguna dirección; ofrecer una
    // fila sin ninguna sería un hueco, no un resultado.
    for nombre in nombres.iter().take(ARTISTAS_ENRIQUECIDOS) {
        if cancelar.load(Ordering::Relaxed) {
            return;
        }
        let clave = nombre.to_ascii_lowercase();
        if lista
            .iter()
            .any(|a| a.perfiles().iter().any(|p| p.id.to_ascii_lowercase() == clave))
        {
            continue;
        }
        let Some(perfiles) = ficha_artista(client, sesion, nombre).await else { continue };
        let suyos: Vec<&artistas::PostBooru> =
            posts.iter().filter(|p| &p.artista == nombre).collect();
        let muestras: Vec<String> = suyos
            .iter()
            .filter(|p| !p.preview.is_empty())
            .take(artistas::MUESTRAS)
            .map(|p| p.preview.clone())
            .collect();
        if let Some(a) = artistas::Artista::desde_perfiles(perfiles, suyos.len() as u32, muestras) {
            lista.push(a);
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }

    // El orden se rehace: los añadidos traen sus propios recuentos.
    lista.sort_by(|a, b| {
        b.posts
            .cmp(&a.posts)
            .then_with(|| a.principal().id.cmp(&b.principal().id))
    });
}

/// Una consulta a la ficha. `None` si no responde o no aporta nada.
/// Las demás direcciones de un artista, buscándolas en cada booru por turno.
///
/// SE PREGUNTA EN LOS DOS, y hasta ahora solo en Danbooru. Un artista que
/// genera con IA está en AIBooru y **no puede estar en Danbooru**, que rechaza
/// esa obra por norma: la cosecha lo encontraba y el enriquecimiento lo dejaba
/// sin un solo perfil, o sea una fila con un nombre y nada donde pulsar.
///
/// En orden y con corte en el primero que responde: al artista corriente, que
/// está en Danbooru, esto no le cuesta ni una petición de más.
async fn ficha_artista(
    client: &reqwest::Client,
    sesion: &SesionBooru,
    id: &str,
) -> Option<Vec<artistas::Perfil>> {
    for (n, host) in artistas::BOORUS_FICHA.iter().enumerate() {
        // Espaciado solo ENTRE boorus, no antes del primero.
        if n > 0 {
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        let url = artistas::url_ficha_artista_en(host, id);
        let Ok(r) = sesion.aplicar(client.get(&url), &url).send().await else {
            continue;
        };
        if !r.status().is_success() {
            continue;
        }
        let Ok(txt) = r.text().await else { continue };
        let perfiles = artistas::perfiles_de_ficha(&txt);
        if !perfiles.is_empty() {
            return Some(perfiles);
        }
    }
    None
}

/// Descarga la miniatura de un post de booru para la rejilla.
/// `hecho` decide a qué evento va la imagen: la misma descarga sirve para la
/// rejilla de boorus y para las muestras del descubridor de artistas. Duplicar
/// esta función solo para cambiar el evento habría duplicado también la cola
/// global, el Referer y el reintento — y con ellos, la próxima corrección.
/// User-Agent para el CDN de un booru.
///
/// `None` = el del cliente, que imita a un navegador.
///
/// EL CDN APLICA LA MISMA REGLA QUE LA API. `cdn.donmai.us` devolvía 403 a las
/// cuarenta miniaturas —en Windows y en Linux— con el Referer correcto puesto.
/// Lo que iba mal era el User-Agent: la ayuda de Danbooru pide, con estas
/// palabras, «don't impersonate browsers», y su cortafuegos lo cumple también
/// delante de las imágenes. AIBooru, mismo motor y fork sin esa regla, servía
/// sus miniaturas sin problema — la misma asimetría que ya se vio en la API.
fn ua_cdn_booru(url: &str) -> Option<String> {
    let host = host_of(url)?;
    booru::SITES
        .iter()
        .find(|s| {
            let d = s.dominio().trim_start_matches("www.");
            // Por sufijo: la imagen vive en `cdn.donmai.us` y el sitio se
            // llama `danbooru.donmai.us`. Comparar el host entero fallaría.
            host == d || host.ends_with(&format!(".{}", raiz(d))) && raiz(&host) == raiz(d)
        })
        .filter(|s| s.se_identifica())
        .map(|_| ua_identificado(""))
}

/// Pone nuestro nombre en la petición si el sitio del archivo lo pide.
///
/// Va en TODO lo que se le pide a ese CDN, no solo en las miniaturas: con el
/// User-Agent de navegador, Danbooru enseñaba la rejilla y contestaba 403 a
/// cada original.
fn identificarse(req: reqwest::RequestBuilder, url: &str) -> reqwest::RequestBuilder {
    match ua_cdn_booru(url) {
        Some(ua) => req.header(reqwest::header::USER_AGENT, ua),
        None => req,
    }
}

/// Los dos últimos trozos de un dominio: `cdn.donmai.us` → `donmai.us`.
fn raiz(host: &str) -> String {
    let p: Vec<&str> = host.rsplitn(3, '.').collect();
    match p.len() {
        0 | 1 => host.to_string(),
        _ => format!("{}.{}", p[1], p[0]),
    }
}

async fn fetch_booru_thumb(
    client: reqwest::Client,
    id: u64,
    url: String,
    tx: UnboundedSender<Ev>,
    hecho: fn(u64, egui::ColorImage) -> Ev,
) {
    const MAX: usize = 4 * 1024 * 1024;

    // Cola global de miniaturas. Sin esto se lanzaban 40 peticiones de golpe
    // al mismo CDN y varios boorus respondían con una página de desafío en vez
    // de la imagen: Danbooru bloqueaba todas, yande.re dejaba pasar unas pocas
    // y AIBooru lo toleraba. De ahí que «dependiera del booru».
    let _permit = thumb_gate().acquire().await.ok();

    // Referer del propio sitio: varios CDN de boorus lo comprueban
    let referer = booru_referer(&url);

    // Un reintento: los bloqueos por ritmo son transitorios y se van solos
    let mut bytes = None;
    // POR QUÉ FALLÓ, no solo que falló. Cuarenta recuadros en blanco sin una
    // sola pista es el mismo fallo mudo que este proyecto lleva persiguiendo
    // desde la v1.5: la rejilla de Danbooru salió vacía y no había forma de
    // saber si era el CDN, el Referer o que no se llegaba a conectar.
    let mut motivo = String::new();
    for attempt in 0..2u32 {
        // Primero la grande, donde la haya; si falla, la de siempre.
        let mut req = client.get(if attempt == 0 { booru::miniatura_grande(&url) } else { url.clone() });
        if !referer.is_empty() {
            req = req.header(reqwest::header::REFERER, referer);
        }
        req = identificarse(req, &url);
        // Plazo propio y corto. Sin él, un destino que no contesta se lleva
        // los quince segundos del cliente por intento, y con la cola de
        // miniaturas en serie eso deja la rejilla entera en blanco.
        match tokio::time::timeout(Duration::from_secs(8), req.send()).await {
            Ok(Ok(resp)) if resp.status().is_success() => {
                if let Ok(b) = resp.bytes().await {
                    // Un CDN que responde HTML es una página de bloqueo, no
                    // una imagen: se descarta y se reintenta.
                    if b.is_empty() {
                        motivo = "respuesta vacía".into();
                    } else if b.len() > MAX {
                        motivo = format!("demasiado grande ({} KB)", b.len() / 1024);
                    } else if b.starts_with(b"<") {
                        motivo = "el CDN devolvió una página, no una imagen".into();
                    } else {
                        bytes = Some(b);
                        break;
                    }
                }
            }
            Ok(Ok(resp)) => motivo = format!("HTTP {}", resp.status().as_u16()),
            Ok(Err(e)) => motivo = e.to_string(),
            Err(_) => motivo = msg_lang(
                "sin respuesta en 8 s (¿IPv6 sin salida? prueba «Forzar IPv4»)",
                "no answer in 8 s (no IPv6 route? try «Force IPv4»)",
            )
            .to_string(),
        }
        if attempt == 0 {
            tokio::time::sleep(Duration::from_millis(700)).await;
        }
    }
    let Some(bytes) = bytes else {
        if motivo.is_empty() {
            motivo = msg_lang("motivo desconocido", "unknown reason").to_string();
        }
        // El host, no la URL entera: identifica al culpable sin llenar la
        // pantalla con una ruta de CDN de doscientos caracteres.
        let host = host_of(&url).unwrap_or_default();
        let _ = tx.send(Ev::BooruThumbFallo(format!("{host}: {motivo}")));
        return;
    };

    let img = tokio::task::spawn_blocking(move || {
        let im = image::load_from_memory(&bytes).ok()?;
        // Solo se encoge: `thumbnail` también agranda, y sería memoria tirada.
        let im = if im.width().max(im.height()) > 360 { im.thumbnail(360, 360) } else { im };
        let rgba = im.to_rgba8();
        let (w, h) = rgba.dimensions();
        Some(egui::ColorImage::from_rgba_unmultiplied(
            [w as usize, h as usize],
            rgba.as_raw(),
        ))
    })
    .await
    .ok()
    .flatten();
    if let Some(img) = img {
        let _ = tx.send(hecho(id, img));
    }
}

/// Descarga y decodifica una miniatura. Silenciosa ante cualquier fallo: una
/// portada caída jamás debe generar ruido; la fila simplemente queda sin imagen.
async fn fetch_thumb(client: reqwest::Client, url: String) -> Option<egui::ColorImage> {
    const MAX_THUMB: usize = 6 * 1024 * 1024;

    // Mismo límite global que las miniaturas de booru: una cola de 300 posts
    // no debe lanzar 300 peticiones simultáneas al CDN.
    let _permit = thumb_gate().acquire().await.ok();

    let mut req = identificarse(client.get(&url), &url);
    // Referer del sitio de origen; si no es un dominio conocido, se prueba
    // con el del booru correspondiente.
    let referer = {
        let r = referer_for(&url);
        if r.is_empty() { booru_referer(&url) } else { r }
    };
    if !referer.is_empty() {
        req = req.header(reqwest::header::REFERER, referer);
    }
    let resp = req.send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    // Una respuesta HTML es una página de bloqueo, no una imagen
    if bytes.is_empty() || bytes.len() > MAX_THUMB || bytes.starts_with(b"<") {
        return None;
    }

    // Decodificar y reescalar fuera del pool async (trabajo de CPU)
    tokio::task::spawn_blocking(move || {
        let im = image::load_from_memory(&bytes).ok()?;
        // 96 px de lado mayor: nítido en la tabla y ligero en la GPU (~37 KB)
        let im = im.thumbnail(96, 96);
        let rgba = im.to_rgba8();
        let (w, h) = rgba.dimensions();
        Some(egui::ColorImage::from_rgba_unmultiplied(
            [w as usize, h as usize],
            rgba.as_raw(),
        ))
    })
    .await
    .ok()
    .flatten()
}

// ===================== DESCARGA POR TROZOS (multiconexión) =====================
//
// Un navegador baja un archivo con UNA conexión. Sobre un CDN eso rara vez
// satura la línea: el techo no es tu ancho de banda, es el de ESE flujo TCP
// concreto —ventana, pérdida, distancia al nodo—. Pedir a varias conexiones a
// la vez un rango distinto del mismo archivo es lo que llevan haciendo los
// gestores de descargas de siempre, y es la diferencia entre bajar un modelo de
// 6 GB en veinte minutos o en cinco.
//
// Medido contra Hugging Face antes de escribir una línea:
//
//   GET …/resolve/main/diffusion_pytorch_model.safetensors
//     → 302 a us.aws.cdn.hf.co (URL firmada)
//     → accept-ranges: bytes ; el CDN responde 206 Partial Content
//     → x-linked-size: 334643276
//
// CONFIRMADO EN USO: durante una descarga de Hugging Face aparece un fichero
// `.tdseg` junto al `.part`. Ese fichero SOLO lo escribe esta ruta, así que es
// la prueba de que el troceado se aplica de verdad y no está cayendo en
// silencio a una sola conexión — que era el modo de fallo silencioso que más
// preocupaba aquí.
//
// Nada de esto se aplica a ciegas, y las tres restricciones son deliberadas:
//
//   1. Solo si el servidor lo DEMUESTRA. No basta con que anuncie
//      `accept-ranges`: se le pide un byte y se exige un 206 con
//      `content-range`. Un servidor que anuncia rangos y no los respeta
//      devolvería el archivo entero por cada hilo, y ocho copias escribiéndose
//      encima serían un archivo corrupto sin un solo error por pantalla.
//   2. Solo en archivos que lo justifiquen. Trocear una miniatura de 200 KB
//      añade latencia, multiplica peticiones y contra un booru es la vía rápida
//      a que te limiten. Se mira la extensión ANTES de gastar el sondeo.
//   3. Y con caída limpia. Cualquier «no» de los anteriores vuelve al camino de
//      una sola conexión, que es el que lleva funcionando desde la v1.0 y que
//      esta función no toca.

/// Por debajo de esto no se trocea: el sondeo y las peticiones extra cuestan
/// más de lo que se gana.
const UMBRAL_TROZOS: u64 = 8 * 1024 * 1024;

/// Tamaño mínimo de cada tramo. Ocho conexiones sobre un archivo de 10 MB son
/// ocho peticiones para 1,2 MB cada una: todo latencia y ninguna ganancia.
const TRAMO_MINIMO: u64 = 4 * 1024 * 1024;

/// Cuánto se acumula en memoria antes de escribir a disco, por conexión.
/// Escribir cada trozo de red por separado son cientos de miles de syscalls;
/// acumular medio mega las reduce sin que el progreso se note a saltos.
const BUFER_ESCRITURA: usize = 512 * 1024;

/// Tope duro de conexiones por archivo, pase lo que pase en los ajustes.
const MAX_CONEXIONES: u64 = 16;

/// Cabeceras de la descarga, ya resueltas y en propiedad.
///
/// Se pasan por valor a cada hilo en lugar de compartir el `DlSpec`: un
/// `RequestBuilder` no se puede clonar y `spec` no es `'static`.
#[derive(Clone)]
struct Cabeceras {
    /// `&'static str` y no `String`: `referer_for` devuelve una constante de la
    /// tabla de sitios. Copiarla a un `String` por hilo no aportaría nada.
    referer: &'static str,
    auth: String,
    cookie: String,
    /// Nuestro nombre, donde el sitio lo pide: ver `identificarse`.
    ua: Option<String>,
}

impl Cabeceras {
    fn de(spec: &DlSpec) -> Self {
        Self {
            // Ojo: el Referer sale de la URL ORIGINAL, no de la del CDN. Es una
            // comprobación anti-hotlink y espera el origen de la página.
            referer: referer_for(&spec.url),
            auth: spec.auth.clone(),
            cookie: spec.cookie.clone(),
            ua: ua_cdn_booru(&spec.url),
        }
    }

    /// Para pedir directamente a donde redirigió el sitio. El token y las cookies
    /// son de quien se pidieron, no del CDN: el cliente HTTP los quita solo al
    /// seguir una redirección, y aquí se le pide la dirección final a mano.
    fn hacia(mut self, spec: &DlSpec, url: &str) -> Self {
        let quien = |u: &str| reqwest::Url::parse(u).ok().map(|u| (u.host_str().map(str::to_string), u.port_or_known_default()));
        if quien(&spec.url) != quien(url) {
            self.auth.clear();
            self.cookie.clear();
        }
        self
    }

    fn aplicar(&self, mut req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        // Sin compresión, y esto NO es opcional aquí. `reqwest` va compilado
        // con gzip y lo descomprime solo; si un servidor comprimiera una
        // respuesta parcial, `content-range` hablaría de los bytes comprimidos
        // y nosotros escribiríamos los descomprimidos en ese desplazamiento.
        // El archivo saldría corrupto sin un solo error por pantalla.
        req = req.header(reqwest::header::ACCEPT_ENCODING, "identity");
        if !self.referer.is_empty() {
            req = req.header(reqwest::header::REFERER, self.referer);
        }
        if let Some(ua) = &self.ua {
            req = req.header(reqwest::header::USER_AGENT, ua);
        }
        if !self.auth.is_empty() {
            req = req.header(reqwest::header::AUTHORIZATION, &self.auth);
        }
        if !self.cookie.is_empty() {
            req = req.header(reqwest::header::COOKIE, &self.cookie);
        }
        req
    }
}

/// Qué se aprende del sondeo de un byte.
enum Sondeo {
    /// Admite rangos de verdad y se sabe el tamaño: se puede trocear.
    Trozos { url_final: String, total: u64, origen: Origen },
    /// Responde, pero sin rangos verificados o sin tamaño: una sola conexión.
    Simple,
    /// 403/404/410: el enlace ya no vale y hay que probar otra variante.
    Caducado(u16),
}

/// ¿Merece la pena gastar una petición extra en preguntar si admite rangos?
///
/// El sondeo cuesta un viaje de ida y vuelta. En una tanda de 300 miniaturas de
/// un booru serían 300 viajes tirados, así que se pregunta solo cuando la
/// extensión sugiere algo pesado: pesos de modelos, comprimidos y multimedia.
/// Sin extensión conocida, no se sondea. Esto es lo que garantiza que las
/// descargas de imágenes se comporten exactamente igual que antes.
fn vale_la_pena_trocear(url: &str) -> bool {
    const PESADOS: &[&str] = &[
        // Pesos de modelos de IA: el caso que motivó todo esto
        "safetensors", "gguf", "ckpt", "pt", "pth", "bin", "onnx", "npz", "pkl",
        // Comprimidos
        "zip", "rar", "7z", "tar", "gz", "xz", "zst", "iso",
        // Multimedia grande
        "mp4", "mkv", "webm", "mov", "avi", "flac", "wav", "m4a", "m4b",
    ];
    url_extension(url).is_some_and(|e| PESADOS.contains(&e.as_str()))
}

/// Pide un solo byte para averiguar tamaño y soporte de rangos.
async fn sondear(client: &reqwest::Client, spec: &DlSpec) -> anyhow::Result<Sondeo> {
    let req = Cabeceras::de(spec)
        .aplicar(client.get(&spec.url))
        .header(reqwest::header::RANGE, "bytes=0-0");
    let resp = req.send().await?;
    let code = resp.status().as_u16();

    if matches!(code, 403 | 404 | 410) {
        return Ok(Sondeo::Caducado(code));
    }
    if !resp.status().is_success() {
        return Err(Rechazo::de(&resp).into());
    }
    // Un 200 aquí significa que el servidor IGNORÓ el Range y está mandando el
    // archivo entero. Es exactamente el caso que corrompería el resultado.
    if code != 206 {
        return Ok(Sondeo::Simple);
    }

    // Hugging Face redirige a un CDN con URL firmada. Resolverla UNA vez y
    // repartir esa misma URL entre los hilos evita que cada uno negocie su
    // propio redirección y su propia firma.
    let url_final = resp.url().to_string();

    // `content-range: bytes 0-0/334643276`. Si el total viene como «*», el
    // servidor no lo sabe y no hay nada que repartir.
    let total = total_de_rango(&resp);

    match total {
        Some(t) if t >= UMBRAL_TROZOS => Ok(Sondeo::Trozos { url_final, total: t, origen: Origen::de(&resp, t) }),
        _ => Ok(Sondeo::Simple),
    }
}

/// Reparte `total` bytes entre `conexiones` tramos. Devuelve `(inicio, cursor,
/// fin)` con `fin` INCLUSIVO, que es como los cuenta la cabecera `Range`.
///
/// Función pura y con test: es donde un error de un byte se convierte en un
/// archivo corrupto.
fn repartir(total: u64, conexiones: u8) -> Vec<(u64, u64, u64)> {
    if total == 0 {
        return Vec::new();
    }
    let por_tamano = (total / TRAMO_MINIMO).max(1);
    let n = (conexiones as u64).clamp(1, MAX_CONEXIONES).min(por_tamano);
    let base = total / n;
    (0..n)
        .map(|i| {
            let ini = i * base;
            let fin = if i + 1 == n { total - 1 } else { (i + 1) * base - 1 };
            (ini, ini, fin)
        })
        .collect()
}

/// Ruta del fichero de estado que acompaña al `.part`.
fn ruta_estado(part: &std::path::Path) -> PathBuf {
    let mut s = part.as_os_str().to_os_string();
    s.push(".tdseg");
    PathBuf::from(s)
}

/// Serializa el estado de los tramos.
///
/// Sin esto, cancelar un modelo de 6 GB al 90 % lo tiraría entero. El `.part`
/// de una descarga troceada tiene AGUJEROS —cada hilo escribe en su zona—, así
/// que su tamaño en disco no dice absolutamente nada sobre cuánto se ha bajado.
/// La ruta de una sola conexión sí puede fiarse del tamaño; esta no.
fn serializar_estado(total: u64, tramos: &[(u64, u64, u64)]) -> String {
    let mut s = format!("tdseg1\n{total}\n");
    for (ini, cur, fin) in tramos {
        s.push_str(&format!("{ini},{cur},{fin}\n"));
    }
    s
}

/// Escribe el estado sin que un cierre a media escritura lo deje a medias.
async fn guardar_estado(estado: &std::path::Path, texto: String) -> std::io::Result<()> {
    let mut tmp = estado.as_os_str().to_os_string();
    tmp.push(".tmp");
    tokio::fs::write(&tmp, texto).await?;
    tokio::fs::rename(&tmp, estado).await
}

/// Lee el estado y lo VALIDA contra el tamaño real del archivo remoto.
///
/// Devuelve `None` ante cualquier cosa rara —cabecera distinta, total que no
/// coincide, cursor fuera de su tramo, huecos entre tramos—. Es la diferencia
/// entre empezar de cero (lento) y escribir sobre un archivo mal reanudado
/// (silenciosamente corrupto).
fn parsear_estado(texto: &str, total: u64) -> Option<Vec<(u64, u64, u64)>> {
    let mut lineas = texto.lines();
    if lineas.next()?.trim() != "tdseg1" {
        return None;
    }
    if lineas.next()?.trim().parse::<u64>().ok()? != total {
        return None;
    }

    let mut tramos = Vec::new();
    for linea in lineas {
        let linea = linea.trim();
        if linea.is_empty() {
            continue;
        }
        let mut campos = linea.split(',');
        let ini = campos.next()?.trim().parse::<u64>().ok()?;
        let cur = campos.next()?.trim().parse::<u64>().ok()?;
        let fin = campos.next()?.trim().parse::<u64>().ok()?;
        if campos.next().is_some() {
            return None;
        }
        // `cur == fin + 1` es el tramo terminado; más allá es basura.
        if ini > fin || cur < ini || cur > fin + 1 {
            return None;
        }
        tramos.push((ini, cur, fin));
    }

    // La cobertura tiene que ser exacta: de 0 a total-1, sin huecos ni solapes.
    if tramos.is_empty() || tramos[0].0 != 0 || tramos.last()?.2 != total - 1 {
        return None;
    }
    if tramos.windows(2).any(|p| p[1].0 != p[0].2 + 1) {
        return None;
    }
    Some(tramos)
}

/// Escritura posicional: cada hilo escribe en SU desplazamiento del mismo
/// archivo, sin turnarse un cursor compartido y sin necesidad de mutex.
#[cfg(unix)]
fn escribir_en(f: &std::fs::File, pos: u64, buf: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    f.write_all_at(buf, pos)
}

#[cfg(windows)]
fn escribir_en(f: &std::fs::File, pos: u64, buf: &[u8]) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    // `seek_write` puede escribir menos de lo pedido; no existe un
    // `write_all_at` en Windows, así que el bucle lo hace aquí.
    let mut hecho = 0usize;
    while hecho < buf.len() {
        let n = f.seek_write(&buf[hecho..], pos + hecho as u64)?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "seek_write no escribió nada",
            ));
        }
        hecho += n;
    }
    Ok(())
}

/// Vuelca el búfer a disco y solo ENTONCES avanza el cursor y el contador.
///
/// El orden importa: si se contara al recibir de la red, un tramo que falla a
/// medias y se reintenta sumaría dos veces los mismos bytes y la barra pasaría
/// del 100 %. Aquí lo que se cuenta es lo que está en el disco.
async fn volcar(
    arch: &Arc<std::fs::File>,
    pos: &mut u64,
    buf: &mut Vec<u8>,
    cursor: &std::sync::atomic::AtomicU64,
    bajados: &std::sync::atomic::AtomicU64,
) -> anyhow::Result<()> {
    if buf.is_empty() {
        return Ok(());
    }
    let datos = std::mem::take(buf);
    let n = datos.len() as u64;
    let f = arch.clone();
    let p = *pos;
    // La escritura es bloqueante. Con ocho hilos golpeando el disco a la vez,
    // hacerla en el hilo de tokio atascaría también las lecturas de red.
    tokio::task::spawn_blocking(move || escribir_en(&f, p, &datos)).await??;
    *pos += n;
    cursor.store(*pos, Ordering::Relaxed);
    bajados.fetch_add(n, Ordering::Relaxed);
    Ok(())
}

/// Baja un tramo desde donde lo dejó su cursor. `true` = el usuario canceló.
#[allow(clippy::too_many_arguments)]
async fn bajar_tramo(
    client: &reqwest::Client,
    url: &str,
    cab: &Cabeceras,
    arch: &Arc<std::fs::File>,
    cursor: &std::sync::atomic::AtomicU64,
    fin: u64,
    bajados: &std::sync::atomic::AtomicU64,
    cancel: &Arc<AtomicBool>,
    origen: &Origen,
) -> anyhow::Result<bool> {
    let inicio = cursor.load(Ordering::Relaxed);
    let pedido = cab.aplicar(client.get(url)).header(reqwest::header::RANGE, format!("bytes={inicio}-{fin}")).send();
    let Some(resp) = o_pausa(cancel, pedido).await else { return Ok(true) };
    let resp = resp?;

    // Si el servidor deja de honrar rangos a mitad de la descarga, lo que viene
    // detrás es el archivo entero desde el byte 0. Escribirlo dentro de este
    // tramo sería corrupción sin un solo mensaje de error.
    let code = resp.status().as_u16();
    if !resp.status().is_success() {
        return Err(Rechazo::de(&resp).into());
    }
    if code != 206 {
        anyhow::bail!("el servidor dejó de aceptar rangos (HTTP {code})");
    }
    // Un tramo que se corta vuelve a pedir horas después de empezar: lo que hay
    // en el servidor puede ser ya otro archivo.
    if !origen.mismo_que(&Origen::de(&resp, total_de_rango(&resp).unwrap_or(0))) {
        return Err(Cambiado.into());
    }
    if inicio_de_rango(&resp).is_some_and(|i| i != inicio) {
        anyhow::bail!(msg_lang("el servidor ha dado un trozo que no es el pedido", "the server sent a different part than the one requested"));
    }

    let mut resp = resp;
    let mut buf: Vec<u8> = Vec::with_capacity(BUFER_ESCRITURA);
    let mut pos = inicio;
    let mut escrito = Instant::now();

    loop {
        let trozo = match o_pausa(cancel, resp.chunk()).await {
            Some(Ok(Some(t))) if !cancel.load(Ordering::Relaxed) => t,
            Some(Ok(None)) => break,
            Some(Ok(Some(_))) | None => {
                volcar(arch, &mut pos, &mut buf, cursor, bajados).await?;
                return Ok(true);
            }
            // Lo que ya había llegado vale: se guarda antes de contar el corte.
            Some(Err(e)) => {
                volcar(arch, &mut pos, &mut buf, cursor, bajados).await?;
                return Err(e.into());
            }
        };
        buf.extend_from_slice(&trozo);
        limite::COLA.pasar(trozo.len(), cancel).await;
        // O cada segundo: con una línea lenta, medio mega tarda, y mientras tanto
        // la fila parecería parada.
        if buf.len() >= BUFER_ESCRITURA || escrito.elapsed() >= Duration::from_secs(1) {
            volcar(arch, &mut pos, &mut buf, cursor, bajados).await?;
            escrito = Instant::now();
        }
    }
    volcar(arch, &mut pos, &mut buf, cursor, bajados).await?;
    Ok(false)
}

/// Espera a que acabe algún tramo, para ocupar su conexión. `false` = no baja
/// ninguno, y esperar no sirve.
async fn relevo(cursores: &[std::sync::atomic::AtomicU64], fines: &[u64], bajados: &std::sync::atomic::AtomicU64, cancel: &AtomicBool) -> bool {
    let quedan = || cursores.iter().zip(fines).filter(|(c, f)| c.load(Ordering::Relaxed) <= **f).count();
    let (habia, mut van, mut quieto) = (quedan(), bajados.load(Ordering::Relaxed), Instant::now());
    // El último no tiene a quién esperar.
    while habia > 1 && quieto.elapsed() < Duration::from_secs(20) {
        if mega::sleep_cancellable(Duration::from_millis(300), cancel).await || quedan() < habia {
            return true;
        }
        let ahora = bajados.load(Ordering::Relaxed);
        if ahora != van {
            (van, quieto) = (ahora, Instant::now());
        }
    }
    false
}

/// Descarga troceada completa: reparte, lanza los hilos, informa y ensambla.
#[allow(clippy::too_many_arguments)]
async fn descarga_troceada(
    client: &reqwest::Client,
    spec: &DlSpec,
    url: &str,
    total: u64,
    part: &std::path::Path,
    estado: &std::path::Path,
    tx: &UnboundedSender<Ev>,
    origen: Origen,
) -> anyhow::Result<HttpOutcome> {
    use std::sync::atomic::AtomicU64;

    // Reanudar si hay un estado válido para ESTE tamaño Y su `.part` sigue
    // ahí. Un estado huérfano —el usuario borró el `.part` a mano, por
    // ejemplo— llevaría a abrir en modo reanudación un archivo que no existe.
    let previo = match tokio::fs::try_exists(part).await {
        Ok(true) => tokio::fs::read_to_string(estado)
            .await
            .ok()
            .and_then(|s| parsear_estado(&s, total)),
        _ => None,
    };
    let reanuda = previo.is_some();
    let tramos = previo.unwrap_or_else(|| repartir(total, spec.conexiones));
    if tramos.is_empty() {
        anyhow::bail!("no hay nada que repartir");
    }

    // El estado va ANTES que la reserva de espacio. Entre las dos cosas la app
    // puede cerrarse, y un `.part` del tamaño final, lleno de ceros y sin
    // estado al lado, parece un archivo completo.
    if !reanuda {
        let _ = tokio::fs::remove_file(part).await;
        guardar_estado(estado, serializar_estado(total, &tramos)).await?;
    }
    let arch = {
        let mut op = std::fs::OpenOptions::new();
        op.write(true).read(true);
        if reanuda {
            op.open(part)?
        } else {
            op.create(true).truncate(true).open(part)?
        }
    };
    // Reservar el tamaño final de golpe: los hilos escriben en desplazamientos
    // dispersos, y sin esto el primero que escriba al final crearía un archivo
    // con agujeros a base de extensiones sucesivas.
    arch.set_len(total)?;
    let arch = Arc::new(arch);

    let cursores: Arc<Vec<AtomicU64>> =
        Arc::new(tramos.iter().map(|(_, c, _)| AtomicU64::new(*c)).collect());
    let ya: u64 = tramos.iter().map(|(i, c, _)| c - i).sum();
    let bajados = Arc::new(AtomicU64::new(ya));

    let _ = tx.send(Ev::Size(spec.id, total));

    let cab = Cabeceras::de(spec).hacia(spec, url);
    let fines: Arc<Vec<u64>> = Arc::new(tramos.iter().map(|t| t.2).collect());
    let origen = Arc::new(origen);
    let cambiado = Arc::new(AtomicBool::new(false));
    let mut tareas = Vec::with_capacity(tramos.len());
    for (idx, (_, _, fin)) in tramos.iter().enumerate() {
        let (client, url, cab) = (client.clone(), url.to_string(), cab.clone());
        let (arch, cursores, bajados, fines) = (arch.clone(), cursores.clone(), bajados.clone(), fines.clone());
        let (cancel, origen, cambiado) = (spec.cancel.clone(), origen.clone(), cambiado.clone());
        let fin = *fin;
        tareas.push(tokio::spawn(async move {
            let mut fallos = 0u32;
            loop {
                let antes = cursores[idx].load(Ordering::Relaxed);
                if antes > fin {
                    return Ok::<bool, anyhow::Error>(false); // tramo terminado
                }
                if cancel.load(Ordering::Relaxed) {
                    return Ok(true);
                }
                // Ok(false) sin haber llegado al final = la conexión se cortó
                // limpiamente antes de tiempo. Se reintenta desde el cursor.
                let fallo = match bajar_tramo(
                    &client, &url, &cab, &arch, &cursores[idx], fin, &bajados, &cancel, &origen,
                )
                .await
                {
                    Ok(true) => return Ok(true),
                    Ok(false) => None,
                    // El disco no se arregla insistiendo.
                    Err(e) if e.is::<std::io::Error>() => return Err(e),
                    Err(e) if e.is::<Cambiado>() => {
                        cambiado.store(true, Ordering::Relaxed);
                        return Err(e);
                    }
                    Err(e) => Some(e),
                };

                let ahora = cursores[idx].load(Ordering::Relaxed);
                if ahora > fin {
                    return Ok(false);
                }
                // Solo cuenta como fallo si NO se avanzó nada. Una conexión que
                // baja 200 MB y se corta no debe gastar un reintento.
                if ahora > antes {
                    fallos = 0;
                } else {
                    fallos += 1;
                    if fallos > MAX_RETRIES {
                        // Hay sitios que no dan más de una o dos conexiones a la
                        // vez: si los demás tramos bajan, se espera a que acabe uno.
                        if !relevo(&cursores, &fines, &bajados, &cancel).await {
                            return Err(fallo
                                .unwrap_or_else(|| anyhow::anyhow!("el tramo {idx} no avanza")));
                        }
                        // Otra tanda, espaciada: el sitio puede tardar un momento
                        // en dar por libre la conexión.
                        fallos = 1;
                    }
                }
                mega::sleep_cancellable(Duration::from_millis(800 * fallos.max(1) as u64), &cancel).await;
            }
        }));
    }

    // Informe de progreso y persistencia del estado mientras los hilos trabajan.
    let t0 = Instant::now();
    let mut ultimo_guardado = Instant::now();
    loop {
        tokio::time::sleep(Duration::from_millis(150)).await;
        if cambiado.load(Ordering::Relaxed) {
            // Los demás tramos son del archivo de antes: no valen, ni lo bajado.
            tareas.iter().for_each(|t| t.abort());
            for t in tareas {
                let _ = t.await;
            }
            drop(arch);
            descartar_part(part).await;
            return Err(Cambiado.into());
        }
        let hecho = bajados.load(Ordering::Relaxed);
        let vel = hecho.saturating_sub(ya) as f64 / t0.elapsed().as_secs_f64().max(0.001);
        let _ = tx.send(Ev::Progress(spec.id, hecho, vel));

        let acabado = tareas.iter().all(|h| h.is_finished());
        if acabado || ultimo_guardado.elapsed() >= Duration::from_secs(2) {
            let foto: Vec<(u64, u64, u64)> = tramos
                .iter()
                .enumerate()
                .map(|(i, (ini, _, fin))| (*ini, cursores[i].load(Ordering::Relaxed), *fin))
                .collect();
            // Primero los datos y después el estado que dice que están. Al
            // revés, un corte de luz deja un estado que da por escritos trozos
            // que el sistema aún tenía en memoria: ceros en medio del archivo.
            let a = arch.clone();
            if matches!(tokio::task::spawn_blocking(move || a.sync_data()).await, Ok(Ok(()))) {
                let _ = guardar_estado(estado, serializar_estado(total, &foto)).await;
            }
            ultimo_guardado = Instant::now();
        }
        if acabado {
            break;
        }
    }

    let mut cancelado = false;
    let mut error: Option<anyhow::Error> = None;
    for t in tareas {
        match t.await {
            Ok(Ok(true)) => cancelado = true,
            Ok(Ok(false)) => {}
            Ok(Err(e)) => error = Some(e),
            Err(e) => error = Some(anyhow::anyhow!("hilo de descarga interrumpido: {e}")),
        }
    }

    if let Some(e) = error {
        // Se conservan `.part` y estado: el reintento retoma donde se quedó.
        return Err(e);
    }
    if cancelado {
        return Ok(HttpOutcome::Cancelled);
    }

    // Comprobación final. Entregar un modelo de 6 GB al que le falta un tramo
    // es peor que fallar: el error solo aparecería al cargarlo en otro programa.
    for (i, (_, _, fin)) in tramos.iter().enumerate() {
        let cur = cursores[i].load(Ordering::Relaxed);
        if cur <= *fin {
            anyhow::bail!("tramo {i} incompleto: {cur} de {}", fin + 1);
        }
    }
    arch.sync_all()?;
    drop(arch);
    let real = tokio::fs::metadata(part).await?.len();
    if real != total {
        anyhow::bail!("tamaño final {real} ≠ {total} esperados");
    }

    tokio::fs::rename(part, &spec.path).await?;
    let _ = tokio::fs::remove_file(estado).await;
    let _ = tokio::fs::remove_file(Origen::ruta(part)).await;
    let _ = tx.send(Ev::Progress(spec.id, total, 0.0));
    Ok(HttpOutcome::Done)
}

/// Qué archivo era el que se dejó a medias, según el servidor.
///
/// POR QUÉ. El `.part` se reanudaba mirando solo su tamaño. En minutos es
/// seguro; con una cola que se reabre días después, si el servidor ha cambiado
/// el archivo saldrían dos mitades de dos archivos distintos, pegadas y sin un
/// solo error.
///
/// Va en un fichero junto al `.part`, y no en la base de la cola, porque es de
/// ESE archivo: una misma fila puede bajar varios (original y vista previa,
/// vídeo y audio), y así sigue valiendo aunque la base se pierda.
#[derive(Debug, Default, Clone, PartialEq)]
struct Origen {
    /// 0 = el servidor no lo dijo.
    total: u64,
    etag: String,
    modificado: String,
}

impl Origen {
    fn de(resp: &reqwest::Response, total: u64) -> Self {
        let cab = |n: reqwest::header::HeaderName| {
            resp.headers().get(n).and_then(|v| v.to_str().ok()).unwrap_or_default().trim().to_string()
        };
        // La marca de «débil» y el sufijo que añade la compresión no cambian de
        // qué archivo se habla.
        let etag = cab(reqwest::header::ETAG);
        let etag = etag.trim_start_matches("W/").trim_matches('"').trim_end_matches("-gzip").to_string();
        Origen { total, etag, modificado: cab(reqwest::header::LAST_MODIFIED) }
    }

    /// ¿Pueden ser el mismo archivo? Basta con que UNO de los dos sellos
    /// coincida: los servidores en grupo suelen dar el mismo archivo con una
    /// etiqueta distinta en cada máquina, y exigir las dos tiraría descargas
    /// buenas. Por eso no se usa `If-Range`, que deja decidir al servidor. Si
    /// no hay nada que comparar se reanuda, como siempre.
    fn mismo_que(&self, otro: &Origen) -> bool {
        if self.total > 0 && otro.total > 0 && self.total != otro.total {
            return false;
        }
        let mut comparado = false;
        for (a, b) in [(&self.etag, &otro.etag), (&self.modificado, &otro.modificado)] {
            if !a.is_empty() && !b.is_empty() {
                if a == b {
                    return true;
                }
                comparado = true;
            }
        }
        !comparado
    }

    fn ruta(part: &std::path::Path) -> PathBuf {
        let mut s = part.as_os_str().to_os_string();
        s.push(".tdorigen");
        PathBuf::from(s)
    }

    async fn leer(part: &std::path::Path) -> Option<Self> {
        let texto = tokio::fs::read_to_string(Self::ruta(part)).await.ok()?;
        let mut l = texto.lines();
        if l.next()? != "tdorigen1" {
            return None;
        }
        Some(Origen {
            total: l.next()?.parse().ok()?,
            etag: l.next()?.to_string(),
            modificado: l.next()?.to_string(),
        })
    }

    async fn guardar(&self, part: &std::path::Path) {
        let texto = format!("tdorigen1\n{}\n{}\n{}\n", self.total, self.etag, self.modificado);
        let _ = tokio::fs::write(Self::ruta(part), texto).await;
    }
}

/// El servidor ha dicho que no, y a lo mejor cuándo volver (`Retry-After`).
#[derive(Debug)]
struct Rechazo {
    codigo: u16,
    espera: Option<u64>,
}

impl Rechazo {
    fn de(resp: &reqwest::Response) -> Self {
        // En segundos, o la hora: «Wed, 21 Oct 2026 07:28:00 GMT».
        let espera = resp.headers().get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()).and_then(|v| {
            let v = v.trim();
            v.parse().ok().or_else(|| {
                let hasta = chrono::DateTime::parse_from_rfc2822(v).ok()?.timestamp();
                u64::try_from(hasta).ok().map(|h| h.saturating_sub(mega::ahora()))
            })
        });
        Rechazo { codigo: resp.status().as_u16(), espera }
    }

    /// Cuánto esperar para volver a intentarlo: lo que pida, si lo pide. Con un
    /// tope, porque mientras tanto se ocupa un hueco de la cola.
    fn espera_tras(e: &anyhow::Error, si_no: Duration) -> Duration {
        let pide = e.downcast_ref::<Rechazo>().and_then(|r| r.espera);
        pide.map_or(si_no, |s| Duration::from_secs(s.clamp(1, 120)))
    }
}

impl std::fmt::Display for Rechazo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HTTP {}", self.codigo)
    }
}

impl std::error::Error for Rechazo {}

/// El servidor ha cambiado el archivo por otro mientras se bajaba.
#[derive(Debug)]
struct Cambiado;

impl std::fmt::Display for Cambiado {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(msg_lang("el archivo ha cambiado en el servidor mientras se bajaba", "the file changed on the server while it was downloading"))
    }
}

impl std::error::Error for Cambiado {}

/// Descarta lo que haya a medias de un archivo, con sus ficheros de estado.
async fn descartar_part(part: &std::path::Path) {
    let _ = tokio::fs::remove_file(part).await;
    let _ = tokio::fs::remove_file(ruta_estado(part)).await;
    let _ = tokio::fs::remove_file(Origen::ruta(part)).await;
}

/// Total de `Content-Range: bytes 5-9/10` o `bytes */10`.
fn total_de_rango(resp: &reqwest::Response) -> Option<u64> {
    let v = resp.headers().get(reqwest::header::CONTENT_RANGE)?.to_str().ok()?;
    v.rsplit_once('/')?.1.trim().parse().ok()
}

/// Dónde empieza lo que manda: el 5 de `bytes 5-9/10`.
fn inicio_de_rango(resp: &reqwest::Response) -> Option<u64> {
    let v = resp.headers().get(reqwest::header::CONTENT_RANGE)?.to_str().ok()?;
    v.trim().strip_prefix("bytes")?.split('-').next()?.trim().parse().ok()
}

/// ¿Es que lo recibido no es un gzip desde el principio, y no la línea?
fn no_se_descomprime(e: &reqwest::Error) -> bool {
    let mut e: Option<&dyn std::error::Error> = Some(e);
    while let Some(x) = e {
        if x.downcast_ref::<std::io::Error>().is_some_and(|i| i.kind() == std::io::ErrorKind::InvalidData) {
            return true;
        }
        e = x.source();
    }
    false
}

/// Por debajo de esto no se anota el origen ni se reanuda sin él: volver a
/// bajar un mega no cuesta nada, y anotar cada foto sería un archivo más que
/// crear y borrar por cada una.
const UMBRAL_ORIGEN: u64 = 1024 * 1024;

async fn try_http(
    client: &reqwest::Client,
    spec: &DlSpec,
    tx: &UnboundedSender<Ev>,
) -> anyhow::Result<HttpOutcome> {
    let part = PathBuf::from(format!("{}.part", spec.path.display()));
    let estado = ruta_estado(&part);

    // Un estado sin su `.part` es de otra descarga (alguien borró el `.part` a
    // mano). Si se quedara, el próximo `.part` se tomaría por troceado.
    if estado.exists() && !part.exists() {
        let _ = tokio::fs::remove_file(&estado).await;
    }

    // ¿Hay una descarga troceada a medias? Entonces hay que TERMINARLA como
    // troceada, aunque el ajuste esté ahora en 1: ese `.part` tiene agujeros y
    // la ruta de una conexión lo daría por reanudable a partir de su tamaño,
    // que aquí no significa nada. Corromper el archivo del usuario no es una
    // opción; retomarlo donde se quedó sí.
    let a_medias = part.exists() && estado.exists();

    if a_medias || (spec.conexiones > 1 && vale_la_pena_trocear(&spec.url)) {
        let Some(sondeo) = o_pausa(&spec.cancel, sondear(client, spec)).await else {
            return Ok(HttpOutcome::Cancelled);
        };
        match sondeo {
            Ok(Sondeo::Caducado(code)) => return Ok(HttpOutcome::Expired(code)),

            Ok(Sondeo::Trozos { url_final, total, origen }) if a_medias || !part.exists() => {
                // El servidor ya tiene otro archivo: lo que hay no sirve.
                if a_medias && Origen::leer(&part).await.is_some_and(|antes| !antes.mismo_que(&origen)) {
                    descartar_part(&part).await;
                }
                origen.guardar(&part).await;
                return descarga_troceada(client, spec, &url_final, total, &part, &estado, tx, origen).await;
            }
            // Hay un `.part` pero SIN fichero de estado: viene de la ruta de una
            // sola conexión. Se respeta y se reanuda por ahí, en vez de tirar lo
            // que ya estaba bajado por empezar a trocear ahora.
            Ok(Sondeo::Trozos { .. }) => {}

            Ok(Sondeo::Simple) if a_medias => {
                // El servidor ya no admite rangos y el `.part` tiene agujeros:
                // no hay forma honesta de continuarlo. Se descarta y se empieza
                // de cero, que es lento pero correcto.
                descartar_part(&part).await;
            }
            Ok(Sondeo::Simple) => {}

            // Un sondeo fallido con una descarga troceada a medias NO puede
            // caer a la vía de una conexión, y esto es lo más importante de
            // toda la función: ese `.part` está preasignado al tamaño final y
            // lleno de huecos, así que `offset` valdría el total y la vía
            // clásica daría por terminado un archivo de ceros. Se propaga el
            // error y el reintento vuelve a sondear.
            Err(e) if a_medias => return Err(e),
            // Sin nada que perder, el sondeo es solo un extra: si falla, no se
            // da la descarga por perdida sin intentar siquiera la vía de siempre.
            Err(_) => {}
        }
    }

    let mut offset = tokio::fs::metadata(&part).await.map(|m| m.len()).unwrap_or(0);
    let antes = Origen::leer(&part).await;
    if antes.is_none() && offset < UMBRAL_ORIGEN {
        offset = 0;
    }

    // Dos vueltas como mucho: si lo que hay a medias resulta ser de otro
    // archivo, se pide entero desde el principio.
    let mut resp = loop {
        let mut req = identificarse(client.get(&spec.url), &spec.url);
        // Sin comprimir, o no se sabría cuánto ocupa ni se podría reanudar.
        req = req.header(reqwest::header::ACCEPT_ENCODING, "identity");
        // Referer correspondiente al CDN de destino (anti-hotlink)
        let referer = referer_for(&spec.url);
        if !referer.is_empty() {
            req = req.header(reqwest::header::REFERER, referer);
        }
        // Cookie de descarga que exige el hoster (GoFile: accountToken=…)
        if !spec.auth.is_empty() {
            req = req.header(reqwest::header::AUTHORIZATION, &spec.auth);
        }
        if !spec.cookie.is_empty() {
            req = req.header(reqwest::header::COOKIE, &spec.cookie);
        }
        if offset > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={offset}-"));
        }
        let Some(resp) = o_pausa(&spec.cancel, req.send()).await else {
            return Ok(HttpOutcome::Cancelled);
        };
        let resp = resp?;
        let code = resp.status().as_u16();

        if code == 403 || code == 404 || code == 410 {
            return Ok(HttpOutcome::Expired(code));
        }
        // «No hay nada a partir de ahí»: o el `.part` está entero —la app se cerró
        // justo antes de ponerle su nombre— o no es de este archivo. Entero, solo
        // si consta de qué archivo era: un `.part` reservado por la descarga por
        // trozos también mide lo que el final, y está lleno de ceros.
        if code == 416 && offset > 0 {
            let ahora = Origen::de(&resp, total_de_rango(&resp).unwrap_or(0));
            if ahora.total == offset && antes.as_ref().is_some_and(|a| a.mismo_que(&ahora)) {
                tokio::fs::rename(&part, &spec.path).await?;
                let _ = tokio::fs::remove_file(Origen::ruta(&part)).await;
                let _ = tx.send(Ev::Size(spec.id, offset));
                let _ = tx.send(Ev::Progress(spec.id, offset, 0.0));
                return Ok(HttpOutcome::Done);
            }
            offset = 0;
            continue;
        }
        if !resp.status().is_success() {
            return Err(Rechazo::de(&resp).into());
        }
        if code == 206 && offset > 0 {
            let ahora = Origen::de(&resp, total_de_rango(&resp).unwrap_or(0));
            // O no empieza donde se le ha dicho: detrás de lo que hay no encaja.
            if antes.as_ref().is_some_and(|a| !a.mismo_que(&ahora)) || inicio_de_rango(&resp).is_some_and(|i| i != offset) {
                offset = 0;
                continue;
            }
        }
        break resp;
    };

    // Un enlace que ya no vale, muchos lo contestan con su página y un «todo
    // bien»: quedaría guardada con el nombre del archivo.
    let web = spec.path.extension().is_some_and(|e| e.to_string_lossy().to_lowercase().starts_with("htm"));
    let mut primero = None;
    if hosters::es_pagina(&resp) && !web {
        // Fuera de los sitios de compartir no basta con la etiqueta: PHP se la
        // pone a todo lo que no diga otra cosa. Se mira cómo empieza.
        if spec.engine != Engine::FileHost {
            let Some(trozo) = o_pausa(&spec.cancel, resp.chunk()).await else { return Ok(HttpOutcome::Cancelled) };
            primero = trozo?;
        }
        if primero.as_ref().is_none_or(|t| hosters::empieza_como_pagina(t)) {
            anyhow::bail!(msg_lang("el sitio ha dado una página en vez del archivo", "the site returned a page instead of the file"));
        }
    }

    let resuming = resp.status().as_u16() == 206 && offset > 0;
    let sin_largo = !resp.headers().contains_key(reqwest::header::CONTENT_LENGTH);
    let base = if resuming { offset } else { 0 };
    // El del archivo, si lo dice: hay servidores que dan menos de lo pedido, y
    // contar solo lo que mandan daba por entero un archivo a falta del final.
    let total = resuming.then(|| total_de_rango(&resp)).flatten().or_else(|| resp.content_length().map(|len| base + len));
    if let Some(total) = total {
        let _ = tx.send(Ev::Size(spec.id, total));
    }
    if !resuming {
        // Lo de la vez anterior ya no vale para lo que se va a escribir.
        let origen = Origen::de(&resp, total.unwrap_or(0));
        if total.is_none_or(|t| t >= UMBRAL_ORIGEN) {
            origen.guardar(&part).await;
        } else if antes.is_some() {
            let _ = tokio::fs::remove_file(Origen::ruta(&part)).await;
        }
    }

    let mut file = if resuming {
        tokio::fs::OpenOptions::new().append(true).open(&part).await?
    } else {
        tokio::fs::File::create(&part).await?
    };

    let mut downloaded = base;
    let t0 = Instant::now();
    let mut session_bytes: u64 = 0;
    let mut last_emit = Instant::now();

    loop {
        let trozo = match primero.take() {
            Some(c) => Some(Ok(Some(c))),
            None => o_pausa(&spec.cancel, resp.chunk()).await,
        };
        let chunk = match trozo {
            Some(Ok(Some(c))) if !spec.cancel.load(Ordering::Relaxed) => c,
            Some(Ok(None)) => break,
            // Se conserva el .part para reanudar, y entero: lo que quedara por
            // escribir se perdería al soltar el archivo.
            Some(Ok(Some(_))) | None => {
                file.flush().await.ok();
                return Ok(HttpOutcome::Cancelled);
            }
            Some(Err(e)) => {
                file.flush().await.ok();
                // Hay quien comprime aunque se le pida que no. Lo que hay a medias
                // está descomprimido, y el rango cuenta bytes comprimidos: por ahí
                // no se sigue nunca, hay que empezar otra vez.
                if resuming && sin_largo && session_bytes == 0 && no_se_descomprime(&e) {
                    drop(file);
                    descartar_part(&part).await;
                }
                return Err(e.into());
            }
        };
        file.write_all(&chunk).await?;
        downloaded += chunk.len() as u64;
        session_bytes += chunk.len() as u64;
        limite::COLA.pasar(chunk.len(), &spec.cancel).await;

        if last_emit.elapsed() >= Duration::from_millis(150) {
            let speed = session_bytes as f64 / t0.elapsed().as_secs_f64().max(0.001);
            let _ = tx.send(Ev::Progress(spec.id, downloaded, speed));
            last_emit = Instant::now();
        }
    }
    file.flush().await?;
    drop(file);
    if let Some(t) = total.filter(|t| downloaded < *t) {
        anyhow::bail!("{}: {downloaded} / {t} bytes", msg_lang("ha llegado incompleto", "it arrived incomplete"));
    }
    tokio::fs::rename(&part, &spec.path).await?;
    if antes.is_some() || total.is_none_or(|t| t >= UMBRAL_ORIGEN) {
        let _ = tokio::fs::remove_file(Origen::ruta(&part)).await;
    }
    let _ = tx.send(Ev::Progress(spec.id, downloaded, 0.0));
    Ok(HttpOutcome::Done)
}

/// Resultado de ejecutar un motor externo
struct ExecOutcome {
    ok: bool,
    stderr: String,
    /// El usuario pulsó Pausa y se mató el subproceso
    killed: bool,
    /// Archivos que gallery-dl dice haber escrito (o saltado por existir ya):
    /// una línea de stdout por archivo. yt-dlp no informa así y deja cero.
    archivos: u64,
    /// Extensión con la que yt-dlp ha dejado el archivo, y título del vídeo.
    ext: String,
    titulo: String,
}

/// Mata el proceso **y toda su descendencia**.
///
/// Imprescindible: yt-dlp y gallery-dl se distribuyen como binarios PyInstaller
/// «onefile». Lo que se lanza es un bootloader que se descomprime en `_MEIxxxx`
/// y arranca el intérprete de Python real **en un proceso hijo aparte**.
/// `TerminateProcess` sobre el bootloader deja vivo a ese nieto, que sigue
/// descargando huérfano — exactamente el síntoma de «pulso Pausa y no para».
///
/// En Windows se delega en `taskkill /T`, que recorre el árbol. En Unix basta
/// con la señal al grupo de procesos, que el hijo lidera.
async fn kill_tree(child: &mut tokio::process::Child) {
    #[cfg(windows)]
    {
        if let Some(pid) = child.id() {
            let mut k = tokio::process::Command::new("taskkill");
            k.args(["/F", "/T", "/PID", &pid.to_string()]);
            k.creation_flags(0x0800_0000); // sin ventana de consola
            let _ = k.status().await;
        }
    }
    // Unix: como el hijo lidera su propio grupo (process_group(0) al lanzar),
    // un PID negativo envía SIGKILL a TODO el grupo, alcanzando también al
    // intérprete de Python que PyInstaller ejecuta como proceso nieto. Sin
    // esto, matar solo al bootloader dejaba al nieto descargando huérfano.
    //
    // Se llama a kill(2) directamente. Antes se lanzaba el programa
    // `kill -9 -pid`, y el de procps-ng 4 (Ubuntu 24.04 y posteriores) no toma
    // «-pid» como grupo: no mataba nada y aun así salía con 0, así que Pausa
    // dejaba al nieto descargando. Sin programa externo no hay forma distinta
    // de leer los argumentos en cada sistema, ni dependencia del PATH.
    #[cfg(unix)]
    {
        if let Some(pgid) = child.id().and_then(|p| libc::pid_t::try_from(p).ok()) {
            // Nunca 0 ni 1: kill(0) es el grupo de esta aplicación y kill(-1),
            // todos los procesos del usuario.
            if pgid > 1 {
                // SAFETY: kill(2) no lee ni escribe memoria de este proceso; con
                // un grupo que ya no existe solo devuelve ESRCH, que aquí sobra.
                unsafe {
                    libc::kill(-pgid, libc::SIGKILL);
                }
            }
        }
    }
    // Respaldo directo al proceso
    let _ = child.start_kill();
}

/// Espera a que termine el hijo, **vigilando la cancelación**.
///
/// Antes se hacía `child.wait().await` a secas: pulsar Pausa marcaba el flag
/// pero nadie se lo decía a los motores, que seguían descargando el perfil
/// entero. Ahora se sondea cada 150 ms y se mata el árbol de procesos.
///
/// Se sondea con `try_wait()` en vez de `tokio::select!` a propósito: select
/// necesitaría prestar `child` mutablemente en dos ramas a la vez.
async fn wait_or_kill(
    child: &mut tokio::process::Child,
    cancel: &Arc<AtomicBool>,
) -> std::io::Result<(std::process::ExitStatus, bool)> {
    let mut killed = false;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok((status, killed));
        }
        if !killed && cancel.load(Ordering::Relaxed) {
            kill_tree(child).await;
            killed = true;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

/// Lanza yt-dlp leyendo su salida en streaming para reportar progreso real.
/// Se detiene de inmediato si el usuario pulsa Pausa.
async fn ytdlp_exec(
    program: &str,
    args: &[String],
    id: u64,
    tx: &UnboundedSender<Ev>,
    cancel: &Arc<AtomicBool>,
) -> std::io::Result<ExecOutcome> {
    use tokio::io::{AsyncBufReadExt, BufReader};

    let mut cmd = tokio::process::Command::new(program);
    utf8_env(&mut cmd);
    cmd.args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    // Unix: el hijo lidera su propio grupo de procesos, para poder matar el
    // árbol entero (incluido el nieto de Python de PyInstaller) al pausar.
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }

    let mut child = cmd.spawn()?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    // Lector de progreso: líneas "TDPROG|descargado|total|velocidad"
    let tx_prog = tx.clone();
    let progress_task = tokio::spawn(async move {
        let (mut ext, mut titulo) = (String::new(), String::new());
        let Some(out) = stdout else { return (ext, titulo) };
        let mut lines = BufReader::new(out).lines();
        let mut last_total: u64 = 0;
        while let Ok(Some(line)) = lines.next_line().await {
            if let Some(e) = line.trim().strip_prefix("TDEXT|") {
                ext = e.trim().to_string();
            } else if let Some(t) = line.trim().strip_prefix("TDTIT|") {
                if let Ok(t) = serde_json::from_str::<String>(t) {
                    titulo.clone_from(&t);
                    let _ = tx_prog.send(Ev::Titulo(id, t));
                }
            }
            let Some(rest) = line.trim().strip_prefix("TDPROG|") else { continue };
            let f: Vec<&str> = rest.split('|').collect();
            if f.len() < 3 {
                continue;
            }
            let num = |s: &str| s.trim().parse::<f64>().unwrap_or(0.0);
            let done = num(f[0]) as u64;
            let total = num(f[1]) as u64;
            let speed = num(f[2]);
            if total > 0 && total != last_total {
                last_total = total;
                let _ = tx_prog.send(Ev::Size(id, total));
            }
            let _ = tx_prog.send(Ev::Progress(id, done, speed));
        }
        (ext, titulo)
    });

    // stderr en su propia tarea: hay que drenar la tubería mientras esperamos,
    // o el hijo se bloquearía al llenarla.
    let err_task = tokio::spawn(async move {
        let mut buf = String::new();
        if let Some(e) = stderr {
            let mut lines = BufReader::new(e).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                buf.push_str(&l);
                buf.push('\n');
            }
        }
        buf
    });

    let (status, killed) = wait_or_kill(&mut child, cancel).await?;
    let (ext, titulo) = progress_task.await.unwrap_or_default();
    let stderr = err_task.await.unwrap_or_default();
    Ok(ExecOutcome { ok: status.success() && !killed, stderr, killed, archivos: 0, ext, titulo })
}

/// ¿La URL pertenece a Bilibili? (incluye el acortador b23.tv)
fn is_bilibili(url: &str) -> bool {
    let u = url.to_ascii_lowercase();
    u.contains("bilibili.com") || u.contains("b23.tv")
}

/// ¿La URL es de NicoNico? (incluye el acortador nico.ms)
fn is_niconico(url: &str) -> bool {
    host_of(url).is_some_and(|h| host_matches(&h, "nicovideo.jp") || host_matches(&h, "nico.ms"))
}

/// ¿La URL es de YouTube?
fn is_youtube(url: &str) -> bool {
    host_of(url).is_some_and(|h| ["youtube.com", "youtu.be", "youtube-nocookie.com"].iter().any(|d| host_matches(&h, d)))
}

/// Lo que un sitio concreto necesita de yt-dlp, se baje o solo se consulte.
fn ytdlp_args_de_sitio(url: &str, js: Option<&motor_js::Motor>) -> Vec<String> {
    // Bilibili cambió su web el 22/10/2026 y yt-dlp aún no lo sigue: el plugin
    // propio pide la página que sí trae los datos (ver `ytdlp_plugins.rs`).
    // Solo para Bilibili: al resto no le hace falta, y así un plugin que algún
    // día no cargara no ensuciaría los errores de otros sitios.
    // Si no se puede escribir, la descarga se intenta igual, y el error de
    // yt-dlp, con su pista (`pista_ytdlp`), dirá por qué.
    if is_bilibili(url) {
        return ytdlp_plugins::preparar(&ytdlp_dir().join("plugins")).map(|d| ytdlp_plugins::args(&d)).unwrap_or_default();
    }
    match js {
        Some(m) if is_youtube(url) => m.args(),
        _ => Vec::new(),
    }
}

/// `ytdlp_exec`, y otra vez sin el motor de JavaScript si es un yt-dlp que no
/// conoce esa opción.
async fn ytdlp_exec_js(
    program: &str,
    args: &[String],
    id: u64,
    tx: &UnboundedSender<Ev>,
    cancel: &Arc<AtomicBool>,
) -> std::io::Result<ExecOutcome> {
    let r = ytdlp_exec(program, args, id, tx, cancel).await?;
    if r.ok || r.killed || !motor_js::no_la_conoce(&r.stderr) {
        return Ok(r);
    }
    ytdlp_exec(program, &motor_js::sin_opcion(args), id, tx, cancel).await
}

/// Le pone a lo que ha bajado yt-dlp su nombre definitivo, y da la fila por
/// hecha.
///
/// La extensión de verdad solo se sabe ahora: se pide «lo mejor» y puede salir
/// MKV o WebM. Y un enlace pegado suelto no trae título, así que se baja con
/// un código (`1a2b3c4d.mp4`) y al terminar se llama como el vídeo. No antes:
/// yt-dlp reanuda por el nombre, y no puede cambiar a mitad.
fn entregar_video(spec: &DlSpec, dir: &std::path::Path, stem: &str, trabajo: &str, r: &ExecOutcome, tx: &UnboundedSender<Ev>) {
    let ext = if r.ext.is_empty() { spec.calidad.ext() } else { &r.ext };
    let de = dir.join(format!("{trabajo}.{ext}"));
    // «1a2b3c4d», o «1a2b3c4d (2)» si el mismo está también en otra calidad.
    let es_codigo = stem.strip_prefix(&short_hash(&spec.url)).is_some_and(|x| x.is_empty() || x.starts_with(" ("));
    let nombre = if es_codigo && !r.titulo.trim().is_empty() {
        // Un vídeo puede haber quedado en cualquiera de los contenedores; el
        // sonido solo choca con el de su formato.
        let otras: &[&str] = if spec.calidad.es_audio() { &[] } else { &["mp4", "mkv", "webm"] };
        numerar(&format!("{}.{ext}", sanitize(&r.titulo, 120)), |n| {
            let p = spec.entrega.join(n);
            p.exists() || otras.iter().any(|e| p.with_extension(e).exists())
        })
    } else {
        format!("{stem}.{ext}")
    };
    // Si no está con el nombre que se esperaba, se deja como esté: lo bajado
    // está bien, y la fila no puede decir que ha fallado.
    if de.is_file() && (de == dir.join(&nombre) || std::fs::rename(&de, dir.join(&nombre)).is_ok()) {
        let _ = tx.send(Ev::Renamed(spec.id, nombre));
    }
    let _ = tx.send(Ev::Status(spec.id, Status::Done));
}

/// Pregunta a yt-dlp qué calidades tiene un vídeo. No baja nada.
async fn consultar_calidades(
    program: String,
    url: String,
    cookies: Vec<String>,
    js: Option<motor_js::Motor>,
    bitrate: bool,
) -> Result<calidad::Info, String> {
    let sitio = ytdlp_args_de_sitio(&url, js.as_ref());
    let pedir = |con_cookies: bool, con_js: bool| {
        let mut a: Vec<String> = ["-J", "--no-playlist", "--flat-playlist", "--playlist-end", "1", "--socket-timeout", "30"].map(String::from).into();
        a.extend(sitio.iter().cloned());
        if con_cookies {
            a.extend(cookies.iter().cloned());
        }
        a.extend(["--".into(), url.clone()]);
        let a = if con_js { a } else { motor_js::sin_opcion(&a) };
        let mut cmd = tokio::process::Command::new(&program);
        utf8_env(&mut cmd);
        cmd.args(a).stdin(std::process::Stdio::null()).kill_on_drop(true);
        #[cfg(windows)]
        {
            cmd.creation_flags(0x0800_0000);
        }
        async move {
            match tokio::time::timeout(Duration::from_secs(90), cmd.output()).await {
                Ok(Ok(o)) => Ok(o),
                Ok(Err(e)) => Err(e.to_string()),
                Err(_) => Err(msg_lang("yt-dlp no contesta", "yt-dlp is not answering").to_string()),
            }
        }
    };
    // Misma política de cookies que al bajar (ver `run_ytdlp`).
    let primero = !cookies.is_empty() && needs_cookies_upfront(&url);
    let (mut con_cookies, mut con_js) = (primero, true);
    let mut out = pedir(con_cookies, con_js).await?;
    for _ in 0..2 {
        if out.status.success() {
            break;
        }
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        if con_js && motor_js::no_la_conoce(&err) {
            con_js = false;
        } else if !con_cookies && !cookies.is_empty() && needs_auth_error(&err) {
            con_cookies = true;
        } else {
            break;
        }
        out = pedir(con_cookies, con_js).await?;
    }
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let linea = err.lines().rev().find(|l| l.starts_with("ERROR:")).or_else(|| err.lines().last()).unwrap_or("yt-dlp");
        return Err(pista_ytdlp(&url, &err).map_or_else(|| linea.chars().take(300).collect(), String::from));
    }
    match calidad::leer(&out.stdout, bitrate) {
        calidad::Leido::Video(i) => Ok(i),
        calidad::Leido::Lista => Err(msg_lang(
            "Eso es una lista o un canal: pégalo en Perfil y elige los vídeos.",
            "That is a playlist or a channel: paste it in Profile and pick the videos.",
        )
        .into()),
        calidad::Leido::Nada => Err(msg_lang("Ese enlace no dice qué calidades tiene.", "That link does not say which qualities it has.").into()),
    }
}

async fn run_ytdlp(spec: &DlSpec, url: &str, tx: &UnboundedSender<Ev>, program: Option<&str>) {
    let Some(program) = program else {
        let _ = tx.send(Ev::Status(
            spec.id,
            Status::Error(msg_lang("yt-dlp no instalado (ver Ajustes)", "yt-dlp is not installed (see Settings)").into()),
        ));
        return;
    };

    // Bilibili solo sirve DASH (vídeo y audio SIEMPRE separados): sin ffmpeg
    // no hay forma de obtener un archivo completo. Mejor un error claro ahora
    // que el críptico «Requested merging of multiple formats» de yt-dlp.
    //
    // NicoNico, igual desde su paso a DMS: solo publica pistas de vídeo y de
    // audio por separado, en HLS cifrado con AES-128. Sin ffmpeg, el selector
    // sin fusión (`b`) no encuentra nada y yt-dlp responde «Requested format is
    // not available» (medido con sm9, 24/10/2026).
    let falta_ffmpeg = if spec.ffmpeg.is_some() {
        None
    } else if is_bilibili(url) {
        Some(msg_lang(
            "Bilibili necesita ffmpeg (Ajustes → instalar ffmpeg)",
            "Bilibili requires ffmpeg (Settings → install ffmpeg)",
        ))
    } else if spec.calidad.es_audio() {
        Some(msg_lang(
            "Guardar solo el sonido necesita ffmpeg (Ajustes → instalar ffmpeg)",
            "Saving only the audio requires ffmpeg (Settings → install ffmpeg)",
        ))
    } else if is_niconico(url) {
        Some(msg_lang(
            "NicoNico necesita ffmpeg: publica el vídeo y el audio por separado (Ajustes → instalar ffmpeg)",
            "NicoNico requires ffmpeg: it publishes video and audio separately (Settings → install ffmpeg)",
        ))
    } else {
        None
    };
    if let Some(msg) = falta_ffmpeg {
        let _ = tx.send(Ev::ErrorDetail(spec.id, msg.into()));
        let _ = tx.send(Ev::Status(spec.id, Status::Error(msg.into())));
        return;
    }

    let _ = tx.send(Ev::Status(spec.id, Status::Resolving));

    let dir = spec.path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let stem = spec
        .path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "video".into());
    // `%` ESCAPADO. `-o` no recibe un nombre: recibe una PLANTILLA, y en ella
    // `%(campo)s` es una sustitución. Un título con un porcentaje —«50% OFF»,
    // «100%»— hace que yt-dlp intente interpretar lo que venga detrás como un
    // campo suyo. `sanitize` no lo quita, y con razón: no es un carácter
    // prohibido por Windows, es un carácter con significado para el motor. Son
    // dos problemas distintos y se arreglan en sitios distintos.
    // EL SONIDO SE BAJA CON OTRO NOMBRE. Para sacar un MP3, yt-dlp baja la
    // pista como `nombre.webm`, la convierte y BORRA el `.webm`. Si con ese
    // nombre ya estaba el vídeo, lo daría por bajado y lo borraría.
    let trabajo = if spec.calidad.es_audio() { format!("{stem}.tdaudio") } else { stem.clone() };
    let tmpl = dir.join(format!("{}.%(ext)s", trabajo.replace('%', "%%")));

    // Argumentos base, con plantilla de progreso legible por la app
    let mut base = vec![
        "--no-playlist".into(),
        "-o".into(), tmpl.to_string_lossy().into_owned(),
        // Progreso en streaming, una línea por actualización
        // SILENCIO EN stdout, PROGRESO APARTE.
        //
        // Sin `--quiet`, yt-dlp escribe «[download] Destination: <ruta>» por
        // la salida estándar. Si esa ruta lleva caracteres que la página de
        // códigos heredada no sabe representar —chino, kanji, emoji— el
        // `TextIOWrapper` revienta con `OSError: [Errno 22] Invalid argument`
        // y el vídeo falla por su TÍTULO, no por el vídeo.
        //
        // `utf8_env` ya fija `PYTHONIOENCODING`, pero un yt-dlp empaquetado
        // con PyInstaller no siempre lo respeta —el error observado seguía
        // diciendo `encoding='cp1252'` con esas variables puestas—. Callar la
        // salida quita el problema de raíz en vez de confiar en que el otro
        // lado obedezca.
        //
        // `--progress` está documentado como «muestra el progreso INCLUSO en
        // modo silencioso», así que la plantilla `TDPROG|` sigue llegando. Y
        // los errores van por stderr, que no se toca: el diagnóstico se
        // conserva entero.
        "--quiet".into(),
        "--newline".into(),
        "--progress".into(),
        "--progress-template".into(),
        "TDPROG|%(progress.downloaded_bytes)s|%(progress.total_bytes,progress.total_bytes_estimate)s|%(progress.speed)s".into(),
        // El título y la extensión final. No rompen el silencio de arriba: `j`
        // escribe JSON con todo lo que no es ASCII como \\uXXXX, y una
        // extensión siempre lo es.
        "--print".into(), "before_dl:TDTIT|%(title)j".into(),
        "--print".into(), "after_move:TDEXT|%(ext)s".into(),
        // Amabilidad con el servidor
        "--sleep-requests".into(), "1.5".into(),
        "--retries".into(), "5".into(),
        "--fragment-retries".into(), "5".into(),
        "--retry-sleep".into(), "exp=2:60".into(),
        "--socket-timeout".into(), "30".into(),
        // Sin --no-warnings a propósito: los avisos de yt-dlp son justo lo que
        // explica por qué falla una descarga (runtime JS ausente, challenge no
        // resuelto, PO token, extracción de firma). Silenciarlos dejaba a la
        // app y al usuario a ciegas. El panel de error muestra solo la última
        // línea relevante; la salida íntegra queda en Ev::ErrorDetail.
    ];

    // Qué formato y en qué orden de preferencia (ver `Calidad::args`).
    //
    // Bilibili antepone el bitrate SIEMPRE, no es opcional: publica cada
    // resolución en AVC y HEVC, y el AVC suele traer bastante más bitrate
    // (4174k frente a 2503k a 1080p). Sin esto se elige el peor de los dos.
    //
    // Para el resto manda el ajuste del usuario. Ver `Settings::prefer_bitrate`
    // para el porqué: el criterio de fábrica de yt-dlp pone el códec por
    // delante del bitrate y acaba prefiriendo AV1, que es el encode más
    // pequeño.
    base.extend(spec.calidad.args(spec.ffmpeg.is_some(), is_bilibili(url) || spec.prefer_bitrate, is_youtube(url)));
    if let Some(k) = limite::COLA.parte(control::cola().a_la_vez()) {
        base.extend(["--limit-rate".into(), format!("{k}K")]);
    }
    base.extend(ytdlp_args_de_sitio(url, spec.js.as_ref()));

    // Indicar a yt-dlp dónde está nuestro ffmpeg integrado
    if let Some(dir) = spec.ffmpeg.as_deref().and_then(ffmpeg_location_arg) {
        base.push("--ffmpeg-location".into());
        base.push(dir);
    }

    // Throttle global: evita que varios procesos golpeen la API a la vez
    throttle().await;

    // Política de cookies (ver needs_cookies_upfront). Antes se pasaban a TODA
    // descarga, y eso es lo que rompía YouTube: con cookies de cuenta yt-dlp
    // exige un PO Token que no tenemos y descarta todos los formatos.
    let has_cookies = !spec.extra_args.is_empty();
    let cookies_first = has_cookies && needs_cookies_upfront(url);

    // fin de opciones (`--`): la URL nunca se interpreta como flag
    let build = |with_cookies: bool| -> Vec<String> {
        let mut a = base.clone();
        if with_cookies {
            a.extend(spec.extra_args.iter().cloned());
        }
        a.push("--".into());
        a.push(url.to_string());
        a
    };

    let entrega = |r: &ExecOutcome| entregar_video(spec, &dir, &stem, &trabajo, r, tx);

    let first = match ytdlp_exec_js(program, &build(cookies_first), spec.id, tx, &spec.cancel).await {
        Ok(r) => r,
        Err(e) => {
            let _ = tx.send(Ev::Status(spec.id, Status::Error(format!("yt-dlp: {e}"))));
            return;
        }
    };

    // Pausa del usuario: no es un fallo, es una parada solicitada
    if first.killed {
        let _ = tx.send(Ev::Status(spec.id, Status::Paused));
        return;
    }
    if first.ok {
        entrega(&first);
        return;
    }

    let err = first.stderr;

    // Escalada: se fue sin cookies y el sitio pide autenticación de verdad
    // (login, privado, edad, solo miembros). Ahora sí tiene sentido añadirlas.
    let retry_with_cookies = !cookies_first && has_cookies && needs_auth_error(&err);

    // Camino inverso: se fueron con cookies y resultaron ilegibles
    // (App-Bound Encryption de Chrome 127+, DB bloqueada…): reintentar sin ellas.
    let retry_without_cookies = cookies_first && is_cookie_error(&err);

    if retry_with_cookies || retry_without_cookies {
        if retry_without_cookies {
            let _ = tx.send(Ev::CookieFallback);
            let _ = tx.send(Ev::DisableCookies);
        }
        match ytdlp_exec_js(program, &build(retry_with_cookies), spec.id, tx, &spec.cancel).await {
            Ok(r) if r.killed => {
                let _ = tx.send(Ev::Status(spec.id, Status::Paused));
            }
            Ok(r) if r.ok => entrega(&r),
            Ok(r) => report_ytdlp_error(spec.id, url, &err, r.stderr, &tmpl.to_string_lossy(), tx),
            Err(e) => {
                let _ = tx.send(Ev::Status(spec.id, Status::Error(format!("yt-dlp: {e}"))));
            }
        }
        return;
    }

    report_ytdlp_error(spec.id, url, "", err, &tmpl.to_string_lossy(), tx);
}

/// Reporta un fallo de yt-dlp conservando la salida completa.
///
/// La etiqueta corta busca primero una línea `ERROR:`; antes se cogía la
/// última línea no vacía, que con los avisos ya visibles suele ser un
/// `WARNING:` irrelevante en lugar del error real.
///
/// `first` es la salida del primer intento cuando hubo dos: sin ella se
/// perdería la razón por la que se decidió reintentar.
/// El fallo, con el NOMBRE DE SALIDA que se intentó.
///
/// Sin él, un `[Errno 22] Invalid argument` no dice si el problema es la
/// longitud de la ruta, un carácter que el sistema no admite o la codificación
/// de la consola: los tres dan el mismo error y ninguno menciona el archivo.
/// Costó una tarde entera de suposiciones averiguar cuál era. No es un secreto
/// —es una ruta de descarga del propio usuario— así que se enseña entera.
fn report_ytdlp_error(
    id: u64,
    url: &str,
    first: &str,
    last_out: String,
    salida: &str,
    tx: &UnboundedSender<Ev>,
) {
    let brief = last_out
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with("ERROR:"))
        .or_else(|| last_out.lines().rev().find(|l| !l.trim().is_empty()))
        .unwrap_or("error yt-dlp");
    // La pista, si la hay, es lo que se lee en la fila: dice qué hacer.
    let pista = pista_ytdlp(url, &format!("{first}\n{last_out}"));
    let short: String = pista.unwrap_or(brief.trim()).chars().take(60).collect();

    let full = if first.is_empty() {
        last_out
    } else {
        format!("--- intento 1 ---\n{first}\n--- intento 2 ---\n{last_out}")
    };
    let full = format!(
        "{}{full}\n\n{}\n  {salida}\n  ({} caracteres)",
        pista.map(|p| format!("{p}\n\n")).unwrap_or_default(),
        msg_lang("Nombre de salida que se intentó:", "Output name it tried:"),
        salida.chars().count()
    );
    let _ = tx.send(Ev::ErrorDetail(id, full));
    let _ = tx.send(Ev::Status(id, Status::Error(short)));
}

/// Qué hacer ante los errores de yt-dlp que tienen una causa conocida en
/// Bilibili y NicoNico. `None` = el mensaje de yt-dlp ya es lo mejor que hay.
///
/// Los textos que se buscan son los de yt-dlp 2026.10.21 (`bilibili.py`,
/// `niconico.py`, `common.py`): cambian poco, y si cambian, se pierde la
/// pista pero el error de yt-dlp se sigue viendo entero debajo.
fn pista_ytdlp(url: &str, err: &str) -> Option<&'static str> {
    let e = err.to_ascii_lowercase();
    if is_bilibili(url) {
        // Un yt-dlp del sistema anterior a `--plugin-dirs` rechaza la opción
        // con la que se carga el plugin de Bilibili.
        if e.contains("no such option") && e.contains("plugin-dirs") {
            return Some(msg_lang(
                "Tu yt-dlp es demasiado antiguo para Bilibili: actualízalo en Ajustes → Motores.",
                "Your yt-dlp is too old for Bilibili: update it in Settings → Engines.",
            ));
        }
        // Con paréntesis: un «412» suelto puede estar dentro del BV del vídeo.
        if e.contains("blocked by server")
            || e.contains("rejected by server")
            || e.contains("(412)")
            || e.contains("(352)")
            || e.contains("http error 412")
            || e.contains("exceeded the rate limit")
        {
            return Some(msg_lang(
                "Bilibili ha bloqueado temporalmente las peticiones (su control antibots: 412/352). Espera unos minutos; con tu sesión del navegador (Ajustes → Cookies del navegador) suele dejar de pasar.",
                "Bilibili is temporarily blocking requests (its anti-bot control: 412/352). Wait a few minutes; with your browser session (Settings → Browser cookies) it usually stops happening.",
            ));
        }
        if e.contains("geo-restricted") || e.contains("geo restriction") || e.contains("may be deleted") {
            return Some(msg_lang(
                "Bilibili dice que el vídeo no existe para ti: se ha borrado o solo se ve desde China (bloqueo regional).",
                "Bilibili says the video does not exist for you: it was deleted or can only be watched from China (region lock).",
            ));
        }
        if e.contains("premium members only") || e.contains("supporter-only") || e.contains("purchase") {
            return Some(msg_lang(
                "Ese vídeo es de pago o para miembros premium (大会员): hace falta una cuenta que lo tenga, con su sesión en Ajustes → Cookies del navegador.",
                "That video is paid or for premium members (大会员): it needs an account that has it, with its session in Settings → Browser cookies.",
            ));
        }
        if e.contains("unable to extract initial state") {
            return Some(msg_lang(
                "Bilibili ha vuelto a cambiar su web y yt-dlp no la entiende. Actualiza yt-dlp (Ajustes → Motores); la aplicación ya corrige el cambio del 22/10/2026.",
                "Bilibili has changed its site again and yt-dlp cannot read it. Update yt-dlp (Settings → Engines); the application already handles the change of 22/10/2026.",
            ));
        }
        if e.contains("how-do-i-pass-cookies-to-yt-dlp") {
            return Some(msg_lang(
                "Bilibili pide iniciar sesión para ese vídeo (o para su mejor calidad): abre bilibili.com en el navegador elegido en Ajustes, o carga un cookies.txt.",
                "Bilibili asks you to sign in for that video (or for its best quality): open bilibili.com in the browser selected in Settings, or load a cookies.txt.",
            ));
        }
    }
    if is_niconico(url) {
        if e.contains("geo restriction") || e.contains("not available from your location") {
            return Some(msg_lang(
                "NicoNico solo deja ver ese vídeo desde Japón (bloqueo regional).",
                "NicoNico only lets that video be watched from Japan (region lock).",
            ));
        }
        if e.contains("sensitive content setting") {
            return Some(msg_lang(
                "Ese vídeo de NicoNico es contenido sensible: actívalo en la configuración de tu cuenta y usa su sesión (Ajustes → Cookies del navegador).",
                "That NicoNico video is sensitive content: enable it in your account settings and use its session (Settings → Browser cookies).",
            ));
        }
        if e.contains("how-do-i-pass-cookies-to-yt-dlp") || e.contains("logged in") || e.contains("login is required") {
            return Some(msg_lang(
                "NicoNico pide iniciar sesión para ese vídeo: entra en nicovideo.jp en el navegador elegido en Ajustes, o carga un cookies.txt.",
                "NicoNico asks you to sign in for that video: sign in to nicovideo.jp in the browser selected in Settings, or load a cookies.txt.",
            ));
        }
        // «has been deleted», no «deleted» a secas: ffmpeg dice «Deleting
        // original file» al fusionar, y eso no es un vídeo borrado.
        if e.contains("has been deleted") || e.contains("video was deleted") || e.contains("削除") {
            return Some(msg_lang("Ese vídeo de NicoNico se ha borrado.", "That NicoNico video has been deleted."));
        }
    }
    None
}

/// Descarga un enlace público de MEGA con el motor nativo de `src/mega`.
///
/// Un enlace de ARCHIVO se descarga aquí. Un enlace de CARPETA se enumera y la
/// fila se expande en una por archivo, reutilizando el mismo mecanismo que ya
/// usan los hosters nativos: así cada archivo tiene su propio progreso, su
/// pausa y su error, en vez de una barra única y opaca.
/// Devuelve `true` si se ha quedado sin cupo: hay que esperar y repetir.
async fn run_mega(client: &reqwest::Client, spec: &mut DlSpec, tx: &UnboundedSender<Ev>) -> bool {
    // Pausar mientras 100 filas están resolviendo debe notarse YA. Sin esta
    // comprobación, cada tarea encolada seguía haciendo su petición aunque el
    // usuario ya hubiera pulsado Pausa.
    if spec.cancel.load(Ordering::Relaxed) {
        let _ = tx.send(Ev::Status(spec.id, Status::Paused));
        return false;
    }
    let _ = tx.send(Ev::Status(spec.id, Status::Resolving));

    let link = match mega::parse(&spec.url) {
        Ok(l) => l,
        Err(e) => {
            // Aquí no hay enlace parseado, así que no hay nada que redactar:
            // se informa sin incluir la URL, que podría llevar la clave.
            let _ = tx.send(Ev::ErrorDetail(spec.id, e.to_string()));
            let _ = tx.send(Ev::Status(spec.id, Status::Error(e.to_string())));
            return false;
        }
    };

    /// Diagnóstico con el enlace YA REDACTADO.
    ///
    /// Saber qué enlace falló es justo lo que hace falta para dar soporte, y
    /// `redacted()` deja el identificador visible pero sustituye la clave por
    /// [REDACTED]. Volcar `spec.url` tal cual filtraría la clave al log.
    fn detail(link: &mega::MegaLink, e: &mega::MegaError) -> String {
        format!("{e}\n\nenlace: {}\nid: {}", link.redacted(), link.handle())
    }
    let id = spec.id;
    let cancel = spec.cancel.clone();
    let pausada = || {
        let _ = tx.send(Ev::Status(id, Status::Paused));
        false
    };
    // Todo error de MEGA pasa por aquí: el de cupo no es un fallo, es esperar.
    let fallo = |link: &mega::MegaLink, e: &mega::MegaError| -> bool {
        if let mega::MegaError::TransferQuotaExceeded(segundos) = e {
            mega::agotar_cupo(*segundos);
            return true;
        }
        let _ = tx.send(Ev::ErrorDetail(id, detail(link, e)));
        let _ = tx.send(Ev::Status(id, Status::Error(e.to_string())));
        false
    };

    // ---------------- Carpeta pública: expandir en una fila por archivo -------
    //
    // OJO: cada archivo se encola como `/folder/H#K/file/NODE`, que también
    // parsea como Folder pero designa UN archivo. Si se volviera a expandir, cada
    // fila se borraría y se recrearía con otro id en un bucle infinito que
    // explora sin descargar nunca nada. Por eso decide el listado: lo que no es
    // carpeta no se expande, y al expandir solo se encolan archivos.
    let (query_link, folder) = match &link {
        mega::MegaLink::Folder(d) => {
            // Una carpeta grande tarda, y sus filas empiezan a bajar al llegar.
            let entries = match o_pausa(&cancel, mega::folder::list_cached(client, d)).await {
                Some(_) if cancel.load(Ordering::Relaxed) => return pausada(),
                None => return pausada(),
                Some(Ok(e)) => e,
                Some(Err(e)) => return fallo(&link, &e),
            };
            let nodo = d.node.as_deref().map(|n| entries.iter().find(|e| e.handle == n));
            match nodo {
                Some(None) => return fallo(&link, &mega::MegaError::NotFound),
                // Necesita el handle de la carpeta para la API y su PROPIA clave
                // de 32 bytes: la de la carpeta son 16 y no lo descifra.
                Some(Some(e)) if !e.is_folder => {
                    (mega::MegaFileLink { handle: e.handle.clone(), key_b64: e.key_b64() }, Some(d.handle.clone()))
                }
                _ => {
                    let items: Vec<HostItem> = mega::folder::repartir(&entries, d.node.as_deref())
                        .into_iter()
                        .map(|(carpeta, e)| HostItem {
                            url: format!("https://mega.nz/folder/{}#{}/file/{}", d.handle, d.key_b64, e.handle),
                            filename: e.name.clone(),
                            carpeta: carpeta.iter().map(|c| sanitize(&c.to_string_lossy(), 80)).collect(),
                            cookie: String::new(),
                            engine: Engine::Mega,
                        })
                        .collect();
                    if items.is_empty() {
                        let aviso = msg_lang(
                            "MEGA: la carpeta no contiene archivos descargables",
                            "MEGA: the folder contains no downloadable files",
                        );
                        let _ = tx.send(Ev::Status(spec.id, Status::Error(aviso.into())));
                        return false;
                    }
                    let _ = tx.send(Ev::FileHostResolved(spec.id, items));
                    return false;
                }
            }
        }

        // ---- Enlace de archivo suelto ----
        mega::MegaLink::File(f) => (f.clone(), None),
    };

    // A propósito NO se usa el throttle() global: está calibrado para yt-dlp y
    // gallery-dl raspando perfiles, y mantiene su candado durante 1,8 s. Con 107
    // archivos de una carpeta eso son más de tres minutos de espera serializada
    // en los que la aplicación parece colgada. El comando `g` de MEGA es barato,
    // el listado ya está cacheado, y el límite real lo imponen el semáforo de
    // concurrencia y el backoff ante los errores -3/-4.
    let mirar = async {
        mega::gate().await;
        mega::resolve_file(client, &query_link, folder.as_deref()).await
    };
    let info = match o_pausa(&cancel, mirar).await {
        Some(_) if cancel.load(Ordering::Relaxed) => return pausada(),
        None => return pausada(),
        Some(Ok(i)) => i,
        Some(Err(e)) => return fallo(&link, &e),
    };

    // El tamaño real llega con los metadatos: nunca se muestra un 0 % inventado
    let _ = tx.send(Ev::Size(spec.id, info.size));

    // El nombre viene cifrado en los atributos: se sanea antes de tocar el disco
    //
    // Solo la primera vez: la fila de una carpeta ya trae el suyo, numerado si
    // hacía falta, y la de un enlace suelto lo guarda al saberlo. Dos enlaces con
    // el mismo nombre escribían en el mismo `.part`.
    let provisional = spec.path.file_name().is_none_or(|n| n.to_string_lossy().ends_with("(MEGA)"));
    if provisional {
        let nombre = nombre_sin_usar(&spec.path.with_file_name(""), &sanitize_conservando_ext(&info.name, 150));
        spec.path = spec.path.with_file_name(&nombre);
        let _ = tx.send(Ev::Renamed(id, nombre));
    }
    let final_path = spec.path.clone();
    let part_path = PathBuf::from(format!("{}.part", final_path.display()));

    let tx_p = tx.clone();
    let tx_f = tx.clone();
    let cb = mega::Callbacks {
        progress: &move |done, speed| {
            let _ = tx_p.send(Ev::Progress(id, done, speed));
        },
        phase: &move |ph| {
            let st = match ph {
                mega::MegaPhase::FetchingMetadata => Status::Resolving,
                mega::MegaPhase::Downloading => Status::Downloading,
                mega::MegaPhase::VerifyingIntegrity => Status::Verifying,
                // Lo dice quien lo ha llamado: dicho dos veces, contaba dos
                // descargas en el aviso y descomprimía dos veces.
                mega::MegaPhase::Completed => return,
            };
            let _ = tx_f.send(Ev::Status(id, st));
        },
    };

    match mega::download_file(
        client,
        &query_link,
        folder.as_deref(),
        &info,
        &part_path,
        &final_path,
        &spec.cancel,
        &cb,
    )
    .await
    {
        Ok(_) => {
            let _ = tx.send(Ev::Status(spec.id, Status::Done));
        }
        Err(mega::MegaError::Cancelled) => {
            let _ = tx.send(Ev::Status(spec.id, Status::Paused));
        }
        Err(e) => {
            return fallo(&link, &e);
        }
    }
    false
}

/// Descarga y decodifica la previsualización de un elemento de galería.
///
/// Reutiliza la misma compuerta global que las miniaturas de booru: los CDN de
/// Instagram y Weibo responden con una página de bloqueo si les llegan treinta
/// peticiones a la vez. Y el Referer es obligatorio: son CDN anti-hotlink, y
/// `referer_for` ya sabe cuál toca para cada uno.
async fn fetch_gallery_thumb(
    client: reqwest::Client,
    idx: usize,
    url: String,
    tx: UnboundedSender<Ev>,
    epoch: u64,
) {
    fetch_preview_thumb(client, idx, url, tx, false, epoch).await
}

/// Descarga la portada de una entrada del análisis de perfil.
async fn fetch_profile_thumb(
    client: reqwest::Client,
    idx: usize,
    url: String,
    tx: UnboundedSender<Ev>,
) {
    // El análisis de perfil no encadena listados, así que no hay época que
    // confundir: se le pasa 0 y las guardas lo dejan pasar.
    fetch_preview_thumb(client, idx, url, tx, true, 0).await
}

/// Cuerpo común de ambas: sólo cambia el evento con el que se responde.
async fn fetch_preview_thumb(
    client: reqwest::Client,
    idx: usize,
    url: String,
    tx: UnboundedSender<Ev>,
    es_perfil: bool,
    epoch: u64,
) {
    const MAX: usize = 8 * 1024 * 1024;
    let _permit = thumb_gate().acquire().await.ok();

    // Todo camino que no acaba en imagen tiene que avisar. Si no, la celda se
    // queda cargando eternamente y encima nunca se reintenta.
    let fallo = || {
        let _ = tx.send(Ev::ThumbFailed(idx, es_perfil));
    };

    let referer = referer_for(&url);
    let mut req = client.get(&url);
    if !referer.is_empty() {
        req = req.header(reqwest::header::REFERER, referer);
    }
    let Ok(resp) = req.send().await else {
        fallo();
        return;
    };
    if !resp.status().is_success() {
        fallo();
        return;
    }
    let Ok(bytes) = resp.bytes().await else {
        fallo();
        return;
    };
    // Una respuesta HTML es una página de bloqueo, no una imagen
    if bytes.is_empty() || bytes.len() > MAX || bytes.starts_with(b"<") {
        fallo();
        return;
    }

    // Decodificar y reescalar fuera del pool async: es trabajo de CPU y
    // bloquearía a las tareas de descarga.
    let img = tokio::task::spawn_blocking(move || {
        let im = image::load_from_memory(&bytes).ok()?;
        // ANTES de encoger: estas son las dimensiones del archivo de verdad.
        let reales = (im.width(), im.height());
        let im = im.thumbnail(320, 320);
        let rgba = im.to_rgba8();
        let (w, h) = rgba.dimensions();
        Some((
            egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw()),
            reales,
        ))
    })
    .await
    .ok()
    .flatten();

    match img {
        Some((img, (rw, rh))) => {
            if es_perfil {
                let _ = tx.send(Ev::ProfileThumb(idx, img));
            } else {
                // El tamaño en bytes NO se manda a propósito. La vista previa
                // baja la variante que trae el extractor, pero la descarga
                // prueba antes `~noop` —el original sin procesar—, así que el
                // archivo final puede pesar otra cosa. Las dimensiones sí
                // valen: describen la imagen, y las variantes de ByteDance
                // cambian la compresión, no el número de píxeles.
                let _ = tx.send(Ev::GalleryDims(idx, rw, rh, epoch));
                let _ = tx.send(Ev::GalleryThumb(idx, img, epoch));
            }
        }
        None => fallo(),
    }
}

/// Lista una galería con gallery-dl SIN descargar nada.
///
/// El ritmo entre peticiones lo marca `galdl_pacing`: Instagram corta sesiones
/// con facilidad, así que explorar debe ser tan pausado como descargar.
// Mismo criterio que `browse_gallery_hop`, justo debajo: son los parámetros de
// una invocación de gallery-dl, todos obligatorios y ninguno agrupable en algo
// con sentido propio. Envolverlos en una estructura solo para contentar al lint
// añadiría un tipo que no significa nada.
#[allow(clippy::too_many_arguments)]
async fn browse_gallery(
    program: String,
    url: String,
    page: u32,
    per_page: u32,
    cookies: Vec<String>,
    tx: UnboundedSender<Ev>,
    epoch: u64,
    cancelar: Arc<AtomicBool>,
) {
    // Weibo se explora por el muro de fotos, no por el feed: ver weibo_album_url
    let url = weibo_album_url(&url).unwrap_or(url);
    browse_gallery_hop(program, url, page, per_page, cookies, tx, 0, epoch, cancelar).await
}

/// `instagram.com/usuario/posts/` → `instagram.com/usuario/info/`. Solo para
/// perfiles: un post suelto o una historia no tienen ficha.
fn url_ficha_instagram(url: &str) -> Option<String> {
    let ruta = url.split(['?', '#']).next()?.split_once("instagram.com/")?.1;
    let mut p = ruta.split('/').filter(|s| !s.is_empty());
    let usuario = p.next()?;
    if ["p", "tv", "reel", "reels", "stories", "explore", "share", "accounts"].contains(&usuario) {
        return None;
    }
    match p.next() {
        None | Some("posts" | "reels" | "photos") => Some(format!("https://www.instagram.com/{usuario}/info/")),
        _ => None,
    }
}

/// La ficha de un perfil de Instagram, con la misma sesión y el mismo ritmo.
async fn preguntar_ficha_instagram(
    program: &str,
    url: &str,
    cookies: &[String],
    cancelar: &Arc<AtomicBool>,
) -> Option<gallery::FichaInstagram> {
    let mut args = gallery::list_args_flujo(url);
    let sep = args.iter().position(|a| a == "--").unwrap_or(0);
    let mut antes = cookies.to_vec();
    antes.extend(["--sleep-request".to_string(), galdl_pacing(url).to_string()]);
    args.splice(sep..sep, antes);
    let mut cmd = tokio::process::Command::new(program);
    utf8_env(&mut cmd);
    cmd.args(&args);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }
    let mut lineas = Vec::new();
    let plazo = Duration::from_secs(90);
    let _ = run_lineas_timeout(cmd, plazo, plazo, Some(cancelar.clone()), |l| lineas.push(l.to_string()), |_| {}).await;
    gallery::ficha_instagram(&lineas)
}

/// Tope de redirecciones de extractor. Instagram necesita una
/// (`/usuario/` → `/usuario/posts/`); más de tres es una cadena rota.
const MAX_GALLERY_HOPS: u32 = 3;

#[allow(clippy::too_many_arguments)]
async fn browse_gallery_hop(
    program: String,
    url: String,
    page: u32,
    per_page: u32,
    cookies: Vec<String>,
    tx: UnboundedSender<Ev>,
    hops: u32,
    epoch: u64,
    cancelar: Arc<AtomicBool>,
) {
    // `page` y `per_page` ya no paginan nada: el listado va en FLUJO, de una
    // sola pasada. Se conservan en la firma porque el evento de resultados los
    // lleva y porque V2PH —que no usa esta función— sí pagina de verdad.
    let _ = (page, per_page);

    // UNA COLECCIÓN DE PATREON SE PIDE POR LA VÍA DEL CREADOR.
    //
    // Su extractor de colecciones saca el identificador de campaña de la URL
    // de la miniatura, y cuando esa URL no lo lleva, el filtro va vacío y
    // Patreon contesta 400. Medido con `-v`:
    //
    //     &filter%5Bcampaign_id%5D=&filter…  HTTP/1.1" 400 314
    //
    // El de creadores no tiene ese problema, y acepta el filtro de colección
    // por la URL. Si no se puede averiguar la campaña, se sigue con la
    // original y el aviso explica lo que pasó.
    // UN POST SUELTO DE PATREON NO PASA POR gallery-dl.
    //
    // Su extractor de posts scrapea el HTML y ya no encuentra el bootstrap: con
    // sesión termina en `[]` sin error ni aviso, que es indistinguible de un
    // post vacío. La API sí responde, así que se resuelve aquí (ver
    // `patreon_listar_post`) y la rejilla se llena igual que con cualquier otro
    // sitio. Si falla, se explica y NO se cae a gallery-dl: haría lo mismo y se
    // perdería el motivo.
    if patreon_post_id(&url).is_some() {
        match patreon_listar_post(&url, &cookies).await {
            Ok(items) => {
                let _ = tx.send(Ev::GalleryResults(items, page, epoch));
                let _ = tx.send(Ev::GalleryDone(epoch));
            }
            Err(e) => {
                let _ = tx.send(Ev::GalleryError(e, epoch));
                let _ = tx.send(Ev::GalleryDone(epoch));
            }
        }
        return;
    }

    // UNA COLECCIÓN SE PIDE A LA API DIRECTAMENTE: cinco veces menos espera.
    //
    // gallery-dl también va por la API aquí, pero trae veinte publicaciones por
    // página y arrastra una docena de relaciones que la rejilla no usa (ver
    // `patreon_listar_por_api` para los números medidos). Si esto no puede,
    // devuelve false y se sigue por el camino de siempre.
    //
    // Y UN CREADOR TAMBIÉN, desde octubre de 2026: su campaña se resuelve por
    // `filter[vanity]` (ver `patreon_campaign_id`) y el listado es el mismo
    // que el de una colección. gallery-dl habría tenido que descargar la
    // página del creador, que ahora es un desafío de Cloudflare.
    // Con `?filters[…]=` en la URL, el creador va por gallery-dl (con
    // `id:campaña`), que SÍ los aplica; el listado nativo los ignoraría y
    // enseñaría todas las publicaciones como si fueran las filtradas.
    let con_filtros = url.to_ascii_lowercase().contains("filters[")
        || url.to_ascii_lowercase().contains("filters%5b");
    if (patreon_coleccion_id(&url).is_some() || (patreon_vanity_de_url(&url).is_some() && !con_filtros))
        && patreon_listar_por_api(&url, &cookies, &tx, page, epoch, &cancelar).await
    {
        let _ = tx.send(Ev::GalleryDone(epoch));
        return;
    }

    let url = patreon_resolver_coleccion(url, &cookies).await;
    // Si la vía nativa no pudo, que gallery-dl al menos no tenga que pasar
    // por la página: con `id:campaña` va directo a la API.
    let url = patreon_resolver_creador(&url, &cookies).await;

    let mut args = gallery::list_args_flujo(&url);
    // Se clonan porque el salto de extractor vuelve a necesitarlas
    let cookies_next = cookies.clone();
    // Las cookies van ANTES del `--`, que cierra la lista de opciones
    let sep = args.iter().position(|a| a == "--").unwrap_or(args.len());
    for (i, c) in cookies.into_iter().enumerate() {
        args.insert(sep + i, c);
    }
    let sep = args.iter().position(|a| a == "--").unwrap_or(0);
    args.insert(sep, galdl_pacing(&url).to_string());
    args.insert(sep, "--sleep-request".into());
    // Opciones propias del listado (ver `galdl_opts_listado`), antes del `--`.
    let sep = args.iter().position(|a| a == "--").unwrap_or(0);
    for (i, o) in galdl_opts_listado(&url).into_iter().enumerate() {
        args.insert(sep + i, o);
    }

    let mut cmd = tokio::process::Command::new(&program);
    utf8_env(&mut cmd);
    cmd.args(&args);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }

    // Las líneas se acumulan y se sueltan por tandas.
    //
    // POR QUÉ SE RETIENE LA ÚLTIMA. En X, la portada de un vídeo llega como
    // una entrada propia justo DETRÁS de su vídeo, y `parse_listing` las
    // empareja mirando el elemento anterior. Si el corte de una tanda cayera
    // entre los dos, esa portada se perdería. Retener una línea cuesta nada y
    // garantiza que el par nunca se parte.
    const TANDA: usize = 24;
    let mut crudas: Vec<String> = Vec::new();
    let mut pendientes: Vec<String> = Vec::new();
    let mut enviados = 0usize;
    let mut cola: Vec<String> = Vec::new();
    let mut tanda_n: u32 = 0;

    let suelta = |pend: &mut Vec<String>, cola: &mut Vec<String>, enviados: &mut usize,
                      tanda_n: &mut u32, forzar: bool| {
        if pend.is_empty() || (!forzar && pend.len() <= TANDA) {
            return;
        }
        // Con `forzar` se va todo; si no, se deja la última para el par.
        let corte = if forzar { pend.len() } else { pend.len() - 1 };
        let trozo: Vec<String> = pend.drain(..corte).collect();
        // Una tanda ilegible se descarta y se sigue: no puede tumbar el
        // listado entero. Si al final no salió NADA, el diagnóstico completo
        // —con el comando, el código de salida y el stderr— va en el error.
        if let Ok(l) = gallery::parse_listing(&format!("[{}]", trozo.join(","))) {
            for q in l.queued {
                if !cola.contains(&q) {
                    cola.push(q);
                }
            }
            if !l.items.is_empty() {
                *enviados += l.items.len();
                *tanda_n += 1;
                let _ = tx.send(Ev::GalleryResults(l.items, *tanda_n, epoch));
            }
        }
    };

    // ¿Hay un aviso de espera en pantalla? Se retira en cuanto vuelven a
    // llegar resultados: dejarlo diría que sigue esperando cuando ya no.
    let en_espera = AtomicBool::new(false);
    let resultado = run_lineas_timeout(
        cmd,
        GALLERY_TIMEOUT,
        GALLERY_ESPERA_LIMITE,
        Some(cancelar.clone()),
        |linea| {
            let l = linea.trim();
            if l.is_empty() {
                return;
            }
            if en_espera.swap(false, Ordering::Relaxed) {
                let _ = tx.send(Ev::GalleryNotice(String::new(), epoch));
            }
            crudas.push(l.to_string());
            pendientes.push(l.to_string());
            suelta(&mut pendientes, &mut cola, &mut enviados, &mut tanda_n, false);
        },
        // Una espera por límite de peticiones se CUENTA. Sin esto, X dormía
        // quince minutos y la pantalla se quedaba igual que si se hubiera
        // colgado.
        |aviso| {
            if es_espera_declarada(aviso) {
                en_espera.store(true, Ordering::Relaxed);
                let hora = hora_de_espera(aviso).unwrap_or_default();
                let _ = tx.send(Ev::GalleryNotice(i18n::galdl_espera(i18n::lang(), &hora), epoch));
            }
        },
    )
    .await;
    suelta(&mut pendientes, &mut cola, &mut enviados, &mut tanda_n, true);

    let (estado, stderr) = match resultado {
        Ok(o) => o,
        // Una parada pedida por el usuario no es un fallo y no viaja como tal.
        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => return,
        // Plazo agotado: SÍ se dice, y lo ya listado se queda. Antes salía
        // como si fuera una parada y se callaba.
        Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
            let minutos = GALLERY_TIMEOUT.as_secs() / 60;
            if enviados > 0 {
                let _ = tx.send(Ev::GalleryNotice(i18n::listado_cortado(i18n::lang(), minutos), epoch));
            } else {
                let _ = tx.send(Ev::GalleryError(
                    format!("gallery-dl: {e}\n\n{}", i18n::listado_cortado(i18n::lang(), minutos)),
                    epoch,
                ));
            }
            let _ = tx.send(Ev::GalleryDone(epoch));
            return;
        }
        Err(e) => {
            let _ = tx.send(Ev::GalleryError(format!("gallery-dl: {e}"), epoch));
            let _ = tx.send(Ev::GalleryDone(epoch));
            return;
        }
    };
    // Lo que ya se entregó no se vuelve a entregar: a partir de aquí solo se
    // decide qué hacer si NO salió nada.
    if enviados > 0 {
        // PERO SI gallery-dl TERMINÓ CON ERROR, LA LISTA ESTÁ INCOMPLETA, y eso
        // se dice. X corta a mitad de perfil con un 429 o un «Unable to
        // retrieve Tweets», Instagram con un 401: antes se daba por buena la
        // mitad sin avisar, y el usuario creía tener el perfil entero.
        if !estado.success() {
            let ultima = stderr
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim()
                .to_string();
            let pista = galdl_hint(i18n::lang(), &url, &stderr).unwrap_or("");
            let _ = tx.send(Ev::GalleryNotice(
                i18n::listado_incompleto(i18n::lang(), &ultima, pista),
                epoch,
            ));
        }
        let _ = tx.send(Ev::GalleryDone(epoch));
        return;
    }
    let stdout_completo = format!("[{}]", crudas.join(","));
    let stdout = stdout_completo.as_str();
    let stderr = stderr.as_str();

    // Comando ejecutado, con la ruta del cookies.txt REDACTADA. Sin esto no hay
    // forma de saber si el problema es lo que se pide o lo que se responde.
    let cmdline: String = {
        let mut v: Vec<String> = Vec::new();
        let mut saltar = false;
        for a in &args {
            if saltar {
                v.push("[REDACTADO]".into());
                saltar = false;
                continue;
            }
            if a == "--cookies" {
                saltar = true;
            }
            v.push(a.clone());
        }
        format!("gallery-dl {}", v.join(" "))
    };

    // El stderr se conserva SIEMPRE, no solo cuando no hay JSON. gallery-dl
    // puede devolver `[]` perfectamente válido y explicar el porqué por stderr
    // («login required», «no results», un aviso del extractor). Descartarlo
    // dejaba al usuario con un «no devolvió nada» sin causa, que es justo el
    // fallo mudo que ya costó caro en el motor de MEGA.
    // Fuera del cierre: lo necesitan tanto el mensaje de 403 como el del
    // listado vacío, y son dos sitios distintos.
    let de_weibo = host_of(&url).is_some_and(|h| es_weibo(&h));
    // El espaciado de X y Patreon se bajó a 0,5 s sin poder medir su límite
    // real: no hay forma de hacerlo sin arriesgar la cuenta de quien lo use.
    // Si la apuesta sale mal, el sitio contesta 429 — y un número suelto no le
    // dice a nadie qué hacer con él.
    let rapido = host_of(&url)
        .is_some_and(|h| es_x(&h) || host_matches(&h, "patreon.com") || es_weibo(&h));
    let motivo = |extra: &str| -> String {
        let err: String = stderr
            .lines()
            .filter(|l| !l.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let err = if err.is_empty() { "(stderr vacío)".to_string() } else { err };
        // Los primeros caracteres del JSON tal cual: si es `[]`, el extractor
        // corrió bien y sencillamente no obtuvo nada de Instagram, que es un
        // diagnóstico completamente distinto a un fallo de argumentos.
        let crudo: String = stdout.trim().chars().take(300).collect();
        // Pista específica del sitio. El texto genérico habla de Instagram, que
        // en un 403 de Weibo despista más de lo que ayuda.
        let extra = if rapido && (err.contains("429") || stdout.contains("429")) {
            format!(
                "{extra}\n\n{}",
                msg_lang(
                    "El sitio ha respondido 429: demasiadas peticiones. La aplicación \
                     espacia las peticiones a X, Patreon y Weibo medio segundo, que va bien \
                     en general pero depende de la cuenta y del momento. Espera unos \
                     minutos antes de reintentarlo; si se repite a menudo, hay que volver a \
                     subir el espaciado.",
                    "The site answered 429: too many requests. The application spaces X, \
                     Patreon and Weibo requests half a second apart, which is fine in \
                     general but depends on the account and the moment. Wait a few minutes \
                     before retrying; if it keeps happening, the spacing should go back up.",
                )
            )
        } else if let Some(pista) = galdl_hint(i18n::lang(), &url, &err) {
            // Los consejos por sitio —sesión de X, versión vieja para
            // Instagram…— solo se usaban en las DESCARGAS. Los listados, que
            // es donde X e Instagram fallan, se quedaban con el texto crudo.
            format!("{extra}\n\n{pista}")
        } else if de_weibo && (err.contains("403") || stdout.contains("403")) {
            format!(
                "{extra}\n\n{}",
                msg_lang(
                    "Weibo responde 403 cuando la petición no lleva sesión: gallery-dl \
                     necesita las cookies SUB y SUBP del dominio .weibo.com. Comprueba que \
                     tienes la sesión abierta en el MISMO navegador que has elegido en \
                     Ajustes, o exporta un cookies.txt de Weibo.",
                    "Weibo answers 403 when the request carries no session: gallery-dl needs \
                     the SUB and SUBP cookies from the .weibo.com domain. Check that you are \
                     signed in on the SAME browser selected in Settings, or export a Weibo \
                     cookies.txt.",
                )
            )
        } else {
            extra.to_string()
        };
        format!(
            "{extra}\n\n$ {cmdline}\n\n{}: {}\n\nstderr:\n{err}\n\nstdout ({} bytes):\n{crudo}",
            msg_lang("código de salida", "exit code"),
            estado.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into()),
            stdout.len(),
        )
        .chars()
        .take(1500)
        .collect()
    };

    // Se decide primero y se actúa después: el reintento por el muro de fotos
    // de Weibo tiene que poder salir tanto de un listado vacío como de un
    // error, y con la estructura anterior habría que duplicarlo en cada rama.
    enum Accion {
        Listado(Vec<gallery::GalleryItem>),
        Salto(String),
        Fallo(String),
    }

    let accion = if crudas.is_empty() {
        Accion::Fallo(motivo(msg_lang("gallery-dl no devolvió JSON.", "gallery-dl returned no JSON.")))
    } else {
        match gallery::parse_listing(stdout) {
            Ok(l) if !l.items.is_empty() => Accion::Listado(l.items),
            // gallery-dl delega en otro extractor: se sigue la pista.
            Ok(l) if !l.queued.is_empty() => Accion::Salto(l.queued[0].clone()),
            Ok(_) => {
                // Un listado vacío SIN error no es un fallo de red. En Weibo
                // los saltos silenciosos del extractor —reenvíos, 快转, «me
                // gusta» y vídeos de película— ya vienen todos activados por
                // `opts_weibo`, así que si aún así no sale nada, la causa es
                // otra y hay que decir cuál puede ser.
                let pista = if de_weibo {
                    msg_lang(
                        "\n\nLos reenvíos, los 快转, los «赞过» y los vídeos de película ya \
                         vienen activados, así que un resultado vacío apunta a otra cosa: \
                         sesión caducada, post borrado o visible solo para seguidores.",
                        "\n\nRetweets, 快转, 赞过 likes and movie videos are all enabled \
                         already, so an empty result points elsewhere: an expired session, a \
                         deleted post, or one visible to followers only.",
                    )
                } else {
                    ""
                };
                Accion::Fallo(format!(
                    "{}{pista}",
                    motivo(msg_lang(
                        "gallery-dl no encontró archivos en este perfil.",
                        "gallery-dl found no files in this profile.",
                    ))
                ))
            }
            Err(e) => Accion::Fallo(motivo(&e)),
        }
    };

    // Cookies ilegibles (la base de datos del navegador bloqueada o sin
    // permiso, el llavero que no responde…): la DESCARGA ya reintentaba sin
    // ellas y el LISTADO no, así que quien tenía la cuenta configurada veía un
    // error donde un visitante veía la lista. Weibo y X listan lo público sin
    // sesión. Mismo aviso y misma desactivación que en las descargas.
    if matches!(accion, Accion::Fallo(_))
        && !cookies_next.is_empty()
        && is_cookie_error(stderr)
        && hops < MAX_GALLERY_HOPS
    {
        let _ = tx.send(Ev::CookieFallback);
        let _ = tx.send(Ev::DisableCookies);
        Box::pin(browse_gallery_hop(
            program, url, page, per_page, Vec::new(), tx, hops + 1, epoch, cancelar,
        ))
        .await;
        return;
    }

    // Si el muro de fotos no da nada (cuenta sin álbum poblado), se prueba el
    // feed antes de rendirse, aun sabiendo que su resolución es menor.
    let accion = match accion {
        Accion::Fallo(m) => match weibo_feed_url(&url) {
            Some(alt) => Accion::Salto(alt),
            None => Accion::Fallo(m),
        },
        otro => otro,
    };

    match accion {
        Accion::Listado(items) => {
            let _ = tx.send(Ev::GalleryResults(items, page, epoch));
        }
        Accion::Salto(siguiente) => {
            // Tope de saltos para que una cadena circular no cuelgue la app
            if hops < MAX_GALLERY_HOPS {
                Box::pin(browse_gallery_hop(
                    program, siguiente, page, per_page, cookies_next, tx, hops + 1, epoch,
                    cancelar,
                ))
                .await;
            } else {
                let _ = tx.send(Ev::GalleryError(motivo(
                    msg_lang("gallery-dl encadena demasiadas redirecciones de extractor.", "gallery-dl chains too many extractor redirects."),
                ), epoch));
                let _ = tx.send(Ev::GalleryDone(epoch));
            }
        }
        Accion::Fallo(m) => {
            // Instagram vacío y sin fallar: se le pregunta por la ficha del
            // perfil, que dice si es privado o cuántas publicaciones tiene.
            // Suponerlo mandaba a actualizar motores y a renovar cookies que
            // estaban bien.
            if estado.success()
                && host_of(&url.to_ascii_lowercase()).is_some_and(|h| host_matches(&h, "instagram.com"))
            {
                if let Some(info) = url_ficha_instagram(&url) {
                    let _ = tx.send(Ev::GalleryNotice(msg_lang("Preguntando a Instagram por qué…", "Asking Instagram why…").to_string(), epoch));
                    let ficha = preguntar_ficha_instagram(&program, &info, &cookies_next, &cancelar).await;
                    if cancelar.load(Ordering::Relaxed) {
                        return;
                    }
                    let _ = tx.send(Ev::GalleryNotice(i18n::instagram_porque(i18n::lang(), ficha.as_ref()), epoch));
                }
            }
            let _ = tx.send(Ev::GalleryError(m, epoch));
            let _ = tx.send(Ev::GalleryDone(epoch));
        }
    }
}

/// Inicia sesión en V2PH y devuelve la cookie resultante.
///
/// LA CONTRASEÑA NO SE GUARDA EN NINGÚN SITIO. Entra por parámetro, viaja en
/// una sola petición hacia el propio V2PH, y se destruye al terminar esta
/// función. Lo único que sobrevive es la cookie que devuelve el sitio, que es
/// exactamente lo que guarda un navegador.
///
/// Tres pasos, y el tercero no es opcional:
///   1. Pedir el formulario, para obtener el testigo anti-CSRF y la cookie inicial.
///   2. Enviarlo SIN seguir redirecciones: la cookie de sesión viaja en la
///      cabecera del 302, y si reqwest lo sigue solo veríamos la de la página
///      de destino.
///   3. COMPROBAR que la sesión sirve de verdad pidiendo la segunda página de
///      un álbum. Un 200 en el login no significa nada: muchos sitios
///      devuelven el formulario otra vez cuando la contraseña es incorrecta.
async fn v2ph_login(
    client: &reqwest::Client,
    usuario: &str,
    clave: &str,
    album_prueba: &str,
    ua: &str,
) -> Result<String, String> {
    use reqwest::header::{COOKIE, SET_COOKIE};

    const LOGIN: &str = "https://www.v2ph.com/login";

    let recoger = |r: &reqwest::Response| -> Vec<String> {
        r.headers()
            .get_all(SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok().map(|s| s.to_string()))
            .collect()
    };

    // Cliente propio SIN redirecciones automáticas, solo para el envío
    let sin_redir = red::constructor()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(ua)
        .build()
        .map_err(|e| e.to_string())?;

    // 1) Formulario
    let r1 = v2ph_headers(
        client
            .get(LOGIN)
            .header(reqwest::header::REFERER, "https://www.v2ph.com/"),
        ua,
    )
    .send()
        .await
        .map_err(|e| format!("{}: {e}", msg_lang("no se pudo abrir la página de acceso", "could not open the sign-in page")))?;
    let estado = r1.status().as_u16();
    let url_final = r1.url().to_string();
    let cookies1 = recoger(&r1);
    let html = r1.text().await.map_err(|e| e.to_string())?;

    let form = match v2ph::parse_login_form(&html, LOGIN) {
        Some(f) => f,
        None if v2ph::es_desafio_cloudflare(&html) => {
            // No es un fallo nuestro ni del usuario: V2PH cierra `/login`
            // detrás de la verificación de Cloudflare, que exige ejecutar
            // JavaScript. Ningún cliente HTTP la pasa, por muchas cabeceras
            // que mande. El camino que SÍ funciona es reutilizar la sesión
            // que el navegador ya obtuvo superándola.
            return Err(msg_lang(
                "V2PH protege su página de acceso con la verificación de Cloudflare, que \
                 exige un navegador de verdad. Entrar desde la aplicación no es posible ahí.\n\n\
                 USA ESTO EN SU LUGAR: entra en V2PH con tu navegador, exporta un cookies.txt \
                 con una extensión como «Get cookies.txt LOCALLY» y selecciónalo en Ajustes → \
                 Cookies. Los álbumes se listan enteros con ese archivo; esa parte del sitio \
                 no está protegida.",
                "V2PH protects its login page with Cloudflare's bot challenge, which requires \
                 a real browser. Signing in from the application is not possible there.\n\n\
                 USE THIS INSTEAD: sign in to V2PH with your browser, export a cookies.txt \
                 with an extension such as «Get cookies.txt LOCALLY» and select it in \
                 Settings → Cookies. Albums list completely with that file; that part of the \
                 site is not challenged.",
            )
            .into());
        }
        None => {
            // Sin esta huella, «no se encuentra el formulario» puede querer
            // decir cuatro cosas distintas y no hay forma de saber cuál.
            let titulo = html
                .split_once("<title>")
                .and_then(|(_, r)| r.split_once("</title>"))
                .map(|(t, _)| t.trim().to_string())
                .unwrap_or_else(|| "(sin título)".into());
            let formularios = html.matches("<form").count();
            let hay_clave = html.contains("password");
            let ya_dentro = v2ph::sesion_iniciada(&html);
            return Err(format!(
                "No se encontró el formulario de acceso.\n\n\
                 HTTP {estado} · {} bytes · {formularios} formulario(s) · \
                 campo de contraseña: {} · sesión ya iniciada: {}\n\
                 Título: {titulo}\n\
                 URL final: {url_final}\n\n\
                 Primeros caracteres:\n{}",
                html.len(),
                if hay_clave { "sí" } else { "NO" },
                if ya_dentro { "sí" } else { "no" },
                html.chars().take(400).collect::<String>()
            ));
        }
    };

    let mut cookies = v2ph::merge_cookies("", &cookies1);

    // 2) Envío
    let mut campos: Vec<(String, String)> = form.ocultos.clone();
    campos.push((form.campo_usuario.clone(), usuario.to_string()));
    campos.push((form.campo_clave.clone(), clave.to_string()));
    if let Some(rec) = &form.campo_recordar {
        // Marcar «recordarme» SIEMPRE: sin ella el sitio entrega una cookie
        // que muere al cerrar el navegador, y aquí no hay navegador que cerrar.
        campos.push((rec.clone(), "1".into()));
    }

    let r2 = v2ph_headers(
        sin_redir
            .post(&form.action)
            .header(COOKIE, cookies.as_str())
            .header(reqwest::header::REFERER, LOGIN)
            .header("Origin", "https://www.v2ph.com")
            // Un envío de formulario NO es una navegación limpia: el sitio
            // espera «same-origin» aquí, y decir otra cosa delata al programa.
            .header("Sec-Fetch-Site", "same-origin"),
        ua,
    )
    .form(&campos)
    .send()
        .await
        .map_err(|e| format!("{}: {e}", msg_lang("no se pudo enviar el formulario", "could not submit the form")))?;

    cookies = v2ph::merge_cookies(&cookies, &recoger(&r2));

    // 3) Verificación contra el sitio real
    let prueba = v2ph_headers(
        client
            .get(album_prueba)
            .header(COOKIE, cookies.as_str())
            .header(reqwest::header::REFERER, "https://www.v2ph.com/"),
        ua,
    )
    .send()
        .await
        .map_err(|e| format!("{}: {e}", msg_lang("no se pudo comprobar la sesión", "could not verify the session")))?
        .text()
        .await
        .map_err(|e| e.to_string())?;

    if v2ph::requiere_sesion(&prueba) {
        return Err(msg_lang(
            "usuario o contraseña incorrectos, o la cuenta no puede abrir más álbumes hoy",
            "wrong username or password, or the account cannot open more albums today",
        )
        .into());
    }
    Ok(cookies)
}

// ============================= Explorador de V2PH =============================

/// Espaciado entre peticiones a V2PH.
///
/// Empezó en 400 ms y se subió a 900 tras comerse un 403 durante las pruebas:
/// el sitio corta cuando ve ráfagas. Un álbum de 38 fotos son 4 peticiones y
/// un perfil entero pueden ser cientos, así que ir despacio no es prudencia
/// teórica, es la diferencia entre que funcione y que no.
const V2PH_GAP: Duration = Duration::from_millis(900);

/// Tope de páginas de un mismo álbum. Un álbum real ronda las 4-9; cualquier
/// cosa por encima de esto es una respuesta rota o un bucle, no un álbum.
const V2PH_MAX_ALBUM_PAGES: u32 = 60;

/// Álbum contra el que se comprueba que una sesión sirve, cuando el usuario
/// no está explorando ninguno. Se pide su SEGUNDA página, que es justo lo que
/// V2PH niega a quien no ha entrado.
const V2PH_ALBUM_PRUEBA: &str = "https://www.v2ph.com/album/YTY-12258?page=2";

/// Catálogo de álbumes de un listado, construido a demanda.
///
/// POR QUÉ SE CACHEA: la rejilla pide un álbum por página, y sin caché cada
/// página volvería a descargar el listado entero para localizar el siguiente.
/// Es el mismo motivo por el que se cachea el listado de carpetas de MEGA.
struct V2phCatalogo {
    albums: Vec<v2ph::AlbumCard>,
    /// Siguiente página del listado que queda por pedir
    next_page: u32,
    last_page: u32,
    when: Instant,
}

fn v2ph_cache() -> &'static tokio::sync::Mutex<std::collections::HashMap<String, V2phCatalogo>> {
    static C: std::sync::OnceLock<
        tokio::sync::Mutex<std::collections::HashMap<String, V2phCatalogo>>,
    > = std::sync::OnceLock::new();
    C.get_or_init(|| tokio::sync::Mutex::new(std::collections::HashMap::new()))
}

const V2PH_CACHE_TTL: Duration = Duration::from_secs(600);

/// User-Agent a usar: el que haya puesto el usuario, o el de la aplicación.
fn ua_efectivo(s: &Settings) -> String {
    let u = s.user_agent.trim();
    if u.is_empty() {
        UA.to_string()
    } else {
        u.to_string()
    }
}

/// Cabeceras que manda un navegador de verdad al pedir una página.
///
/// POR QUÉ HACEN FALTA: una petición con solo `User-Agent` y `Referer` se
/// distingue a simple vista de una hecha por Firefox. Los cortafuegos de
/// aplicación miran justo esto —qué cabeceras vienen y en qué orden— antes de
/// decidir si eres un navegador o un programa. No es una garantía, pero
/// parecerse cuesta cero y no parecerse cuesta un 403.
fn v2ph_headers(req: reqwest::RequestBuilder, ua: &str) -> reqwest::RequestBuilder {
    // El User-Agent va explícito y no por el del cliente: tiene que coincidir
    // con el del navegador que ganó la cookie de Cloudflare.
    req.header(reqwest::header::USER_AGENT, ua)
        .header(
        reqwest::header::ACCEPT,
        "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8",
    )
    .header(reqwest::header::ACCEPT_LANGUAGE, "es-ES,es;q=0.9,en;q=0.8")
    .header("Upgrade-Insecure-Requests", "1")
    .header("Sec-Fetch-Dest", "document")
    .header("Sec-Fetch-Mode", "navigate")
    .header("Sec-Fetch-Site", "same-origin")
    .header("Sec-Fetch-User", "?1")
}

async fn v2ph_get(
    client: &reqwest::Client,
    url: &str,
    cookie: Option<&str>,
    ua: &str,
) -> Result<String, String> {
    let mut req = v2ph_headers(
        client
            .get(url)
            .header(reqwest::header::REFERER, "https://www.v2ph.com/"),
        ua,
    );
    if let Some(c) = cookie {
        req = req.header(reqwest::header::COOKIE, c);
    }
    let resp = req.send().await.map_err(|e| e.to_string())?;
    let estado = resp.status().as_u16();
    if !resp.status().is_success() {
        // Esperar no quita una comprobación: hay que pasarla en el navegador.
        if estado == 403 && v2ph::es_desafio_cloudflare(&resp.text().await.unwrap_or_default()) {
            return Err(msg_lang(
                "la página pide una comprobación de Cloudflare («¿eres humano?») que la \
                 aplicación no puede ni debe pasar por ti. Ábrela en tu navegador y manda desde \
                 allí las fotos con el script de la pestaña Capturar.",
                "the page asks for a Cloudflare check (“are you human?”) that the application \
                 cannot and should not pass for you. Open it in your browser and send the photos \
                 from there with the script in the Capture tab.",
            )
            .to_string());
        }
        // El 403 no es «no tienes permiso»: es el sitio cortándonos por
        // parecer un programa. Decirlo importa, porque la reacción correcta
        // es esperar, no cambiar de ajustes.
        return Err(match estado {
            403 => msg_lang(
                "HTTP 403 — V2PH está rechazando las peticiones de la aplicación. Suele ser \
                 un bloqueo temporal por hacer demasiadas seguidas: espera un rato (o cambia \
                 de IP si usas VPN) y reintenta. La misma página seguirá abriéndose bien en \
                 el navegador.",
                "HTTP 403 — V2PH is refusing the application's requests. This is usually a \
                 temporary block for making too many in a row: wait a while (or change IP if \
                 you use a VPN) and retry. The same page will still open fine in your browser.",
            )
            .to_string(),
            429 => msg_lang(
                "HTTP 429 — demasiadas peticiones. Espera unos minutos.",
                "HTTP 429 — too many requests. Wait a few minutes.",
            )
            .to_string(),
            _ => format!("HTTP {estado}"),
        });
    }
    resp.text().await.map_err(|e| e.to_string())
}

/// Álbum número `idx` (base 0) de un listado, pidiendo páginas solo hasta
/// llegar a él.
async fn v2ph_album_at(
    client: &reqwest::Client,
    kind: &str,
    slug: &str,
    idx: usize,
    cookie: Option<&str>,
    ua: &str,
) -> Result<Option<v2ph::AlbumCard>, String> {
    let clave = format!("{kind}/{slug}");
    let mut cache = v2ph_cache().lock().await;

    // Poda perezosa: sin esto una sesión larga acumularía catálogos caducados
    cache.retain(|_, c| c.when.elapsed() < V2PH_CACHE_TTL);

    let cat = cache.entry(clave).or_insert_with(|| V2phCatalogo {
        albums: Vec::new(),
        next_page: 1,
        last_page: 1,
        when: Instant::now(),
    });

    // Pedir páginas del listado hasta cubrir el índice o agotarlo
    while cat.albums.len() <= idx && cat.next_page <= cat.last_page {
        let url = v2ph::listing_url(kind, slug, cat.next_page);
        let html = v2ph_get(client, &url, cookie, ua).await?;
        if cat.next_page == 1 {
            cat.last_page = v2ph::last_page(&html);
        }
        let tanda = v2ph::listing_albums(&html);
        // Una página sin álbumes significa que el listado se acabó de verdad,
        // aunque la paginación prometiera más
        if tanda.is_empty() {
            break;
        }
        cat.albums.extend(tanda);
        cat.next_page += 1;
        if cat.albums.len() <= idx {
            tokio::time::sleep(V2PH_GAP).await;
        }
    }

    Ok(cat.albums.get(idx).cloned())
}

/// Descarga todas las páginas de un álbum y devuelve sus fotos en orden.
///
/// NO SE FÍA DE LA PAGINACIÓN. La primera versión leía el enlace «Último» para
/// saber cuántas páginas recorrer, y cuando ese marcado no se reconocía el
/// álbum se quedaba en las 10 fotos de la primera página SIN DECIR NADA: no
/// había error, solo un álbum de 38 fotos que parecía tener 10.
///
/// Ahora se camina hasta agotar: se pide la página siguiente mientras aporte
/// fotos que no se hayan visto ya. Un sitio que devuelva la última página, la
/// primera o una vacía cuando te pasas del final produce el mismo resultado —
/// ninguna foto nueva — y el recorrido termina solo. La paginación, si se
/// entiende, se usa solo como cota superior para ahorrar una petición.
async fn v2ph_album_completo(
    client: &reqwest::Client,
    id: &str,
    cookie: Option<&str>,
    ua: &str,
    // De dónde salió (o no salió) la sesión, para poder explicarlo si falla
    origen: &str,
) -> Result<(String, Option<String>, Vec<String>), String> {
    let primera = v2ph_get(client, &v2ph::album_url(id, 1), cookie, ua).await?;
    let titulo = v2ph::title(&primera);
    let modelo = v2ph::actor_slug(&primera);

    // Si la paginación se entiende, acota. Si no, se camina a ciegas hasta
    // que una página no aporte nada nuevo.
    let declaradas = v2ph::last_page(&primera);
    let tope = if declaradas > 1 {
        declaradas.min(V2PH_MAX_ALBUM_PAGES)
    } else {
        V2PH_MAX_ALBUM_PAGES
    };

    let mut vistas: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut fotos: Vec<String> = Vec::new();
    for u in v2ph::album_photos(&primera) {
        if vistas.insert(u.clone()) {
            fotos.push(u);
        }
    }
    if fotos.is_empty() {
        return Err(format!(
            "{}\n\n{}",
            msg_lang(
                "la página del álbum no contiene ninguna imagen de cdn.v2ph.com/photos/.",
                "the album page contains no image from cdn.v2ph.com/photos/.",
            ),
            v2ph::album_url(id, 1)
        ));
    }

    let mut p = 2;
    while p <= tope {
        tokio::time::sleep(V2PH_GAP).await;
        let html = match v2ph_get(client, &v2ph::album_url(id, p), cookie, ua).await {
            Ok(h) => h,
            // Cortar aquí y devolver 10 de 38 en silencio es justo el fallo
            // mudo que se acaba de corregir. Si una página no se puede pedir,
            // se dice: el usuario prefiere reintentar a llevarse un álbum
            // incompleto creyendo que está entero.
            Err(e) => {
                return Err(format!(
                    "{} {p}: {e}\n\n{} {}.",
                    msg_lang("página del álbum", "album page"),
                    msg_lang("Se habían reunido", "Collected so far:"),
                    fotos.len()
                ))
            }
        };
        // El sitio deja ver la primera página a cualquiera y pide sesión para
        // el resto. Sin decirlo, un álbum de 38 fotos parece tener 10.
        if v2ph::requiere_sesion(&html) {
            let cabecera = msg_lang(
                "V2PH pide iniciar sesión para ver más allá de la foto",
                "V2PH requires a session to see past photo",
            );
            let que_hacer = msg_lang(
                "QUÉ HACER: exporta un cookies.txt desde un navegador donde tengas la sesión \
                 abierta y selecciónalo en Ajustes → Cookies. El acceso desde la propia \
                 aplicación no sirve en V2PH: su página de login está tras una verificación \
                 anti-bot que exige un navegador de verdad.",
                "WHAT TO DO: export a cookies.txt from a browser where you are signed in and \
                 select it in Settings → Cookies. Signing in from the application does not \
                 work on V2PH: its login page sits behind a bot challenge that needs a real \
                 browser.",
            );
            let cupo = msg_lang(
                "Si ya tienes sesión y aun así sale esto, tu cuenta puede haber agotado el \
                 cupo de álbumes del día. Compruébalo abriendo esta dirección en el navegador:",
                "If you do have a session and still see this, your account may have used up \
                 its daily album allowance. Check by opening this address in your browser:",
            );
            let sesion = msg_lang("Sesión usada en esta petición:", "Session used for this request:");
            return Err(format!(
                "{cabecera} {}.\n\n{sesion}\n{origen}\n\n{que_hacer}\n\n{cupo}\n{}",
                fotos.len(),
                v2ph::album_url(id, 2)
            ));
        }
        let nuevas: Vec<String> = v2ph::album_photos(&html)
            .into_iter()
            .filter(|u| vistas.insert(u.clone()))
            .collect();
        // Ninguna foto nueva = fin del álbum, tanto si la página vino vacía
        // como si el sitio ha repetido contenido al pasarnos del final.
        if nuevas.is_empty() {
            break;
        }
        fotos.extend(nuevas);
        p += 1;
    }

    Ok((titulo, modelo, fotos))
}

/// Convierte un álbum ya resuelto en elementos de la rejilla.
fn v2ph_items(
    id: &str,
    titulo: &str,
    modelo: Option<&str>,
    fotos: Vec<String>,
) -> Vec<gallery::GalleryItem> {
    let total = fotos.len() as u32;
    let post_url = v2ph::album_url(id, 1);
    let autor = modelo.unwrap_or(id).to_string();
    fotos
        .into_iter()
        .enumerate()
        .map(|(i, u)| {
            let filename = u
                .rsplit('/')
                .next()
                .unwrap_or("")
                .split('.')
                .next()
                .unwrap_or("")
                .to_string();
            gallery::GalleryItem {
                // El sitio sirve el original directamente en la página, así que
                // la vista previa y la descarga son la MISMA URL. No existe una
                // miniatura más pequeña que pedir: el propio navegador se baja
                // la imagen entera para enseñarte el álbum.
                thumb_url: u.clone(),
                url: u,
                filename,
                ext: "jpg".into(),
                width: 0,
                height: 0,
                filesize: 0,
                is_video: false,
                post_id: id.to_string(),
                index_in_post: i as u32 + 1,
                count_in_post: total.max(1),
                author: autor.clone(),
                description: titulo.chars().take(160).collect(),
                date: String::new(),
                post_url: post_url.clone(),
                audio_url: String::new(),
                selected: false,
            }
        })
        .collect()
}

/// Explorador nativo de V2PH para la rejilla de vista previa.
///
/// El significado de `page` depende del tipo de URL:
/// - Álbum: la página 1 trae el álbum COMPLETO (todas sus páginas internas).
///   Cualquier página posterior viene vacía, que es como se señala «no hay más».
/// - Listado (modelo, agencia, categoría, país): la página N es el álbum N.
///   Así la carga encadenada que ya existe va trayendo un álbum tras otro sin
///   que el usuario tenga que pedirlo.
// Nueve argumentos porque son nueve datos independientes que la tarea
// necesita y ninguno se deduce de otro. Agruparlos en un struct es un refactor
// razonable, pero no uno que toque hacer dentro de un hotfix.
#[allow(clippy::too_many_arguments)]
async fn browse_v2ph(
    client: reqwest::Client,
    url: String,
    page: u32,
    // Cookie obtenida al iniciar sesión desde Ajustes, si la hay
    sesion: String,
    cookies_txt: String,
    // Navegador del que leer cookies, o vacío si la casilla está apagada.
    // Firefox se lee aquí; Chromium, a través de los motores (Linux y macOS).
    navegador: String,
    ua: String,
    tx: UnboundedSender<Ev>,
    epoch: u64,
) {
    // La sesión se resuelve UNA vez por exploración, no por petición.
    //
    // Orden: primero el cookies.txt si lo hay, porque es una elección explícita
    // del usuario y debe poder ganarle a la detección automática. Si no, se
    // lee Firefox directamente. Leer el navegador toca disco y descomprime un
    // SQLite, así que se hace fuera del hilo asíncrono.
    let (cookie, origen): (Option<String>, String) = if !sesion.trim().is_empty() {
        // Sesión iniciada desde la propia aplicación: es la más fiable, porque
        // la dio el sitio directamente en respuesta al acceso.
        let n = sesion.matches('=').count();
        (
            Some(sesion.clone()),
            format!(
                "{} ({n})",
                msg_lang("sesión iniciada en la app, cookies", "signed in from the app, cookies")
            ),
        )
    } else {
        let ruta = cookies_txt.trim().to_string();
        let del_archivo = if ruta.is_empty() {
            None
        } else {
            tokio::fs::read_to_string(&ruta)
                .await
                .ok()
                .and_then(|t| v2ph::cookie_header(&t))
        };
        match del_archivo {
            Some(c) => {
                let n = c.matches('=').count();
                (Some(c), format!("cookies.txt: {n} · v2ph.com"))
            }
            None if !navegador.is_empty() && !navegador.to_ascii_lowercase().starts_with("firefox") => {
                // Chromium: lo exportan gallery-dl o yt-dlp, que sí descifran
                // sus cookies en Linux y macOS (ver `cookies_por_motor`).
                let h = cookies_por_motor(&navegador, "v2ph.com").await;
                let n = h.as_ref().map(|c| c.matches('=').count()).unwrap_or(0);
                let traza = if h.is_some() {
                    format!("{navegador} → gallery-dl/yt-dlp: {n} · v2ph.com")
                } else {
                    format!(
                        "{navegador}: {}",
                        msg_lang(
                            "gallery-dl y yt-dlp no pudieron exportar cookies de v2ph.com (en Windows, Chrome 127+ las cifra y no se pueden leer; en Linux hace falta GNOME Keyring o KWallet; en macOS, permiso del Llavero)",
                            "gallery-dl and yt-dlp could not export v2ph.com cookies (on Windows, Chrome 127+ encrypts them and they cannot be read; on Linux it needs GNOME Keyring or KWallet; on macOS, Keychain permission)",
                        )
                    )
                };
                (h, traza)
            }
            None if !navegador.is_empty() => {
                let h = tokio::task::spawn_blocking(|| {
                    cookies::firefox_cookie_header_diag("v2ph.com")
                })
                .await
                .unwrap_or(cookies::Hallazgo {
                    cookie: None,
                    traza: msg_lang(
                        "la lectura de Firefox no llegó a terminar",
                        "reading Firefox did not finish",
                    )
                    .into(),
                });
                let extra = if ruta.is_empty() {
                    String::new()
                } else {
                    format!(
                        "\n{} ({ruta})",
                        msg_lang(
                            "cookies.txt indicado, pero sin cookies de v2ph.com",
                            "cookies.txt selected, but it holds no v2ph.com cookies",
                        )
                    )
                };
                (h.cookie, format!("{}{extra}", h.traza))
            }
            None if ruta.is_empty() => (
                None,
                msg_lang(
                    "no hay cookies.txt y «usar cookies del navegador» está desactivado, o el \
                     navegador elegido no es Firefox",
                    "no cookies.txt, and «use browser cookies» is off or the selected browser \
                     is not Firefox",
                )
                .into(),
            ),
            None => (
                None,
                format!(
                    "{} ({ruta})",
                    msg_lang(
                        "cookies.txt indicado pero sin cookies de v2ph.com, y la lectura del \
                         navegador no está activada",
                        "cookies.txt selected but with no v2ph.com cookies, and browser \
                         reading is not enabled",
                    )
                ),
            ),
        }
    };
    let cookie = cookie.as_deref();
    let Some(clase) = v2ph::classify(&url) else {
        let _ = tx.send(Ev::GalleryError(
            format!("{}\n\n{url}", msg_lang("V2PH: no se reconoce esta URL.", "V2PH: unrecognised URL.")),
            epoch,
        ));
        return;
    };

    let resultado = match clase {
        v2ph::V2phUrl::Album { id, .. } => {
            if page > 1 {
                Ok(Vec::new()) // el álbum entero ya vino en la página 1
            } else {
                v2ph_album_completo(&client, &id, cookie, &ua, &origen)
                    .await
                    .map(|(titulo, modelo, fotos)| v2ph_items(&id, &titulo, modelo.as_deref(), fotos))
            }
        }
        v2ph::V2phUrl::Listing { kind, slug, .. } => {
            match v2ph_album_at(&client, &kind, &slug, (page - 1) as usize, cookie, &ua).await {
                Ok(None) => Ok(Vec::new()), // se acabaron los álbumes
                Ok(Some(card)) => v2ph_album_completo(&client, &card.id, cookie, &ua, &origen).await.map(
                    |(titulo, modelo, fotos)| {
                        v2ph_items(&card.id, &titulo, modelo.as_deref(), fotos)
                    },
                ),
                Err(e) => Err(e),
            }
        }
    };

    match resultado {
        Ok(items) => {
            let _ = tx.send(Ev::GalleryResults(items, page, epoch));
        }
        Err(e) => {
            // Un 403 con cookies puestas y el User-Agent por defecto tiene una
            // causa concreta y muy repetida: la `cf_clearance` del cookies.txt
            // está atada al navegador que la ganó, y si la petición dice ser
            // otro, Cloudflare la tira. Decirlo ahorra media tarde.
            let pista = if e.contains("403") && cookie.is_some() && ua == UA {
                msg_lang(
                    "\n\nPROBABLE CAUSA: estás enviando cookies pero con el User-Agent por \
                     defecto de la aplicación. Si esas cookies incluyen la «cf_clearance» de \
                     Cloudflare, solo valen acompañadas del MISMO User-Agent del navegador \
                     que la obtuvo.\nVe a Ajustes → User-Agent y pulsa «Detectar desde mi \
                     navegador».",
                    "\n\nLIKELY CAUSE: you are sending cookies but with the application's \
                     default User-Agent. If those cookies include Cloudflare's «cf_clearance», \
                     they only work alongside the SAME User-Agent of the browser that earned \
                     it.\nGo to Settings → User-Agent and press «Detect from my browser».",
                )
            } else {
                ""
            };
            let _ = tx.send(Ev::GalleryError(format!("V2PH: {e}{pista}"), epoch));
        }
    }
}

/// ¿Es una URL de Hugging Face? El host se comprueba AQUÍ y en un solo sitio:
/// `huggingface.co.atacante.example` contiene la cadena «huggingface.co» y no
/// es Hugging Face.
fn es_huggingface(url: &str) -> bool {
    host_of(url)
        .is_some_and(|h| host_matches(&h, "huggingface.co") || host_matches(&h, "hf.co"))
}

/// Lista un repositorio de Hugging Face y lo manda a la rejilla.
///
/// No hace falta token para los repos públicos; si lo hay se manda, porque es
/// lo único que abre los modelos con licencia aceptada y los privados.
async fn browse_hf(
    client: reqwest::Client,
    repo: hf::Repo,
    revision: String,
    token: String,
    tx: UnboundedSender<Ev>,
    epoch: u64,
) {
    let api = hf::url_api(&repo, &revision);
    let mut req = client.get(&api);
    if !token.is_empty() {
        req = req.header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"));
    }

    let cuerpo = match req.send().await {
        Ok(r) => {
            let code = r.status().as_u16();
            match r.text().await {
                // Un 401/403 aquí tiene una causa muy concreta y muy repetida,
                // y decirla ahorra media tarde: el modelo tiene licencia y hay
                // que aceptarla en su página con la misma cuenta del token.
                Ok(detalle) if code == 401 || code == 403 => {
                    let _ = tx.send(Ev::GalleryError(
                        format!(
                            "{}\n\nHTTP {code}\n{api}\n\n{detalle}",
                            msg_lang(
                                "Hugging Face no deja ver este repositorio. Si el modelo tiene \
                                 licencia («Gated model»), hay que entrar a su página con el \
                                 navegador, aceptar las condiciones con LA MISMA cuenta del \
                                 token, y poner ese token en Ajustes → Hugging Face.",
                                "Hugging Face will not list this repository. If the model is \
                                 gated, open its page in the browser, accept the terms with THE \
                                 SAME account as the token, and set that token in Settings → \
                                 Hugging Face.",
                            )
                        ),
                        epoch,
                    ));
                    return;
                }
                Ok(cuerpo) => cuerpo,
                Err(e) => {
                    let _ = tx.send(Ev::GalleryError(format!("Hugging Face: {e}"), epoch));
                    return;
                }
            }
        }
        Err(e) => {
            let _ = tx.send(Ev::GalleryError(format!("Hugging Face: {e}\n{api}"), epoch));
            return;
        }
    };

    let mut listado = match hf::parsear_arbol(&cuerpo) {
        Ok(l) => l,
        Err(e) => {
            // Con el cuerpo recortado: sin él, «JSON ilegible» no se diagnostica.
            let muestra: String = cuerpo.chars().take(400).collect();
            let _ = tx.send(Ev::GalleryError(format!("Hugging Face: {e}\n{api}\n\n{muestra}"), epoch));
            return;
        }
    };

    // El nombre de cada archivo se decide mirando la lista ENTERA: solo lleva
    // carpeta delante el que la necesita para no pisar a otro.
    let nombres = hf::nombres(&listado.archivos);

    let items: Vec<gallery::GalleryItem> = listado
        .archivos
        .iter()
        .zip(nombres)
        .map(|(a, nombre)| gallery::GalleryItem {
            url: hf::url_descarga(&repo, &revision, &a.ruta),
            filename: nombre,
            ext: a.ruta.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default(),
            filesize: a.bytes,
            // Ni vídeo ni imagen: la rejilla enseña el marcador y la ficha.
            is_video: false,
            post_id: a.ruta.clone(),
            author: match &repo {
                hf::Repo::Modelo(id) | hf::Repo::Dataset(id) => id.clone(),
            },
            description: format!("{}  ·  {}", a.ruta, hf::tam_legible(a.bytes)),
            post_url: hf::url_descarga(&repo, &revision, &a.ruta),
            selected: a.marcado,
            ..Default::default()
        })
        .collect();

    // ¿Hay condiciones que aceptar? El árbol se lista igual —Hugging Face
    // deja VER los archivos de un repositorio con licencia— pero cada descarga
    // devolvería un 403. Preguntarlo cuesta 66 bytes y ahorra encolar
    // cincuenta gigas condenados. Si la petición falla, se calla: es un extra,
    // no una condición para listar.
    let mut peticion = client.get(hf::url_gated(&repo));
    if !token.is_empty() {
        peticion = peticion.header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"));
    }
    if let Ok(r) = peticion.send().await {
        if let Ok(txt) = r.text().await {
            if let Some(modo) = hf::parsear_gated(&txt) {
                // El primero de la lista: manda sobre cualquier otro aviso.
                listado.avisos.insert(0, hf::Aviso::ConLicencia(modo));
            }
        }
    }

    // El resumen va SIEMPRE, no solo cuando hay avisos: veintidós nombres de
    // archivo no dicen si lo que has marcado son cuatro gigas o sesenta.
    //
    // Dice lo que VIENE marcado, que no deja de ser cierto. Antes decía
    // «Marcados 0 de 12» como si fuera el estado, y al marcar uno seguía
    // diciéndolo; lo que llevas marcado y su peso los cuenta, al momento, el
    // contador de la rejilla.
    let (n_marc, b_marc) = listado.marcado();
    let (n_tot, b_tot) = listado.total();
    let (marc, tot) = (hf::tam_legible(b_marc), hf::tam_legible(b_tot));
    let mut texto = vec![match (i18n::lang(), n_marc) {
        (i18n::Lang::Es, 0) => format!("{n_tot} archivos, {tot} en total; ninguno viene marcado."),
        (i18n::Lang::Es, 1) => format!("{n_tot} archivos, {tot} en total; viene marcado 1 ({marc})."),
        (i18n::Lang::Es, _) => format!("{n_tot} archivos, {tot} en total; vienen marcados {n_marc} ({marc})."),
        (_, 0) => format!("{n_tot} files, {tot} in total; none comes ticked."),
        (_, 1) => format!("{n_tot} files, {tot} in total; 1 comes ticked ({marc})."),
        (_, _) => format!("{n_tot} files, {tot} in total; {n_marc} come ticked ({marc})."),
    }];
    texto.extend(listado.avisos.iter().map(i18n::hf_aviso));
    let _ = tx.send(Ev::GalleryNotice(texto.join("\n"), epoch));
    let _ = tx.send(Ev::GalleryResults(items, 1, epoch));
}

// ============================= Hilos auxiliares =============================

fn spawn_clipboard_watcher(tx: UnboundedSender<Ev>, enabled: Arc<AtomicBool>, grab_any: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let Ok(mut cb) = arboard::Clipboard::new() else { return };
        let re = Regex::new(URL_RE).unwrap();
        let mut last = String::new();
        loop {
            std::thread::sleep(Duration::from_millis(900));
            if !enabled.load(Ordering::Relaxed) {
                continue;
            }
            if let Ok(text) = cb.get_text() {
                if text != last {
                    last = text.clone();
                    let any = grab_any.load(Ordering::Relaxed);
                    let links: Vec<String> = re
                        .find_iter(&text)
                        .map(|m| m.as_str().to_string())
                        .filter(|u| any || se_recoge(u))
                        .collect();
                    if !links.is_empty() && tx.send(Ev::Clipboard(links)).is_err() {
                        return;
                    }
                }
            }
        }
    });
}

/// Lanza gallery-dl contando en vivo los archivos descargados (una línea = un archivo).
/// Se detiene de inmediato si el usuario pulsa Pausa.
async fn galdl_exec(
    program: &str,
    args: &[String],
    id: u64,
    tx: &UnboundedSender<Ev>,
    cancel: &Arc<AtomicBool>,
) -> std::io::Result<ExecOutcome> {
    use tokio::io::{AsyncBufReadExt, BufReader};

    let mut cmd = tokio::process::Command::new(program);
    utf8_env(&mut cmd);
    cmd.args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }
    // Unix: grupo de procesos propio (ver ytdlp_exec) para matar el árbol.
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }

    let mut child = cmd.spawn()?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let tx_files = tx.clone();
    let counter = tokio::spawn(async move {
        let Some(out) = stdout else { return 0 };
        let mut lines = BufReader::new(out).lines();
        let mut n: u64 = 0;
        while let Ok(Some(line)) = lines.next_line().await {
            let l = line.trim();
            if l.is_empty() {
                continue;
            }
            n += 1;
            // gallery-dl imprime la ruta completa de cada archivo escrito;
            // nos quedamos con el nombre para mostrar en qué va.
            let name = l
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(l)
                .chars()
                .take(48)
                .collect::<String>();
            let _ = tx_files.send(Ev::GalFiles(id, n, name));
        }
        n
    });

    // stderr en su propia tarea: hay que drenar la tubería mientras esperamos
    let err_task = tokio::spawn(async move {
        let mut buf = String::new();
        if let Some(e) = stderr {
            let mut lines = BufReader::new(e).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                buf.push_str(&l);
                buf.push('\n');
            }
        }
        buf
    });

    let (status, killed) = wait_or_kill(&mut child, cancel).await?;
    let archivos = counter.await.unwrap_or(0);
    let stderr = err_task.await.unwrap_or_default();
    Ok(ExecOutcome { ok: status.success() && !killed, stderr, killed, archivos, ext: String::new(), titulo: String::new() })
}

/// Historial de archivos ya descargados por gallery-dl.
///
/// Sin esto, «Reintentar» un perfil que se cortó en el archivo 54 vuelve a
/// empezar por el 1 y se estrella siempre en el mismo punto: nunca terminaría.
/// Con el historial, cada reintento avanza.
fn galdl_archive_path() -> PathBuf {
    ytdlp_dir().join("descargados.sqlite3")
}

/// Espaciado entre peticiones según el sitio. Instagram es el más agresivo
/// cortando sesiones, así que se le da mucho más aire que al resto.
fn galdl_pacing(url: &str) -> &'static str {
    let Some(host) = host_of(&url.to_ascii_lowercase()) else {
        return "1.5";
    };
    if host_matches(&host, "instagram.com") {
        // gallery-dl acepta rangos: elige un valor aleatorio dentro
        return "6.0-12.0";
    }
    // X, Patreon y Weibo van por API con respuestas por lotes, así que el
    // número de peticiones es bajo y el espaciado pesa proporcionalmente más.
    //
    // ESTO EMPEZÓ SIENDO UNA APUESTA: no hay forma de medir el límite real de
    // esos sitios sin arriesgar la cuenta de quien lo use, así que se bajó sin
    // evidencia y con el 429 como red.
    //
    // PROBADO EN USO y sin un solo 429, sobre perfiles grandes de X y de
    // Patreon. Queda anotado porque quien lea esto merece saber que el número
    // no salió de ningún sitio y que DESPUÉS se comprobó, en vez de
    // encontrarse una advertencia que ya no describe la realidad. La red del
    // 429 se queda: otra cuenta o un mal día siguen siendo posibles.
    //
    // De Weibo, lo único que este proyecto tiene registrado es un 403 SIN
    // SESIÓN, que es autenticación y no ritmo. Nada indica que limite por
    // frecuencia, así que entra en el grupo rápido.
    //
    // BILIBILI NO ENTRA, y no por olvido. Su espaciado vive en `run_analyze`
    // (yt-dlp) y está puesto por un síntoma observado: responde **412** si la
    // paginación va demasiado seguida. Bajarlo sería deshacer un arreglo hecho
    // sobre un fallo real para ganar unos segundos.
    if es_x(&host) || host_matches(&host, "patreon.com") || es_weibo(&host) {
        return "0.5";
    }
    "1.5"
}

/// Argumentos comunes de gallery-dl para una descarga
fn galdl_base_args(dir: &std::path::Path, url: &str, historial: bool) -> Vec<String> {
    let mut v = vec![
        "-D".into(),
        dir.to_string_lossy().into_owned(),
        "--sleep-request".into(),
        galdl_pacing(url).into(),
    ];
    // Sin él, lo que ya está en la carpeta se salta igual: lo mira en el disco.
    if historial {
        v.extend(["--download-archive".into(), galdl_archive_path().to_string_lossy().into_owned()]);
    }
    if let Some(k) = limite::COLA.parte(control::cola().a_la_vez()) {
        v.extend(["--limit-rate".into(), format!("{k}k")]);
    }
    v.extend(galdl_site_opts(url));
    v
}

/// Ajustes por sitio para gallery-dl, cuando su plantilla por defecto no
/// aguanta en Windows.
///
/// PATREON. Su plantilla es `{id}_{title}_{num:>02}.{extension}`, y en Patreon
/// el título es una frase entera. Un post real da esto:
///
/// ```text
/// 166592250_Sorry I was gone for a while umm so ...noises now (_´～｀_)_01.png
/// ```
///
/// Ciento cinco caracteres solo el nombre. En una carpeta de prueba corta cabe;
/// bajo `…\Downloads\Todo Downloads\<autor>\` se acerca al límite de 260 de
/// Windows, y pasarse ahí da `[Errno 22] Invalid argument` — un error que no
/// menciona la longitud por ningún lado y que parece cualquier otra cosa.
///
/// Se recorta el título a 60 y se conservan `id` y `num`, que son los que
/// identifican el archivo de verdad. El título sigue estando para reconocerlo
/// de un vistazo, que es para lo único que sirve en un nombre de archivo.
/// Opciones de Weibo, iguales para listar y para descargar.
///
/// EL FALLO QUE ARREGLAN: `weibo.com/7187265342/QvRHJ0FYJ` devolvía `[]` con
/// código de salida 0 y stderr vacío. No era una sesión caducada ni un
/// problema de cookies. El extractor de gallery-dl 1.32.9 trae TRES
/// interruptores apagados que descartan contenido en silencio, y los tres se
/// registran a nivel `debug`, así que no llegan ni a stderr:
///
/// ```python
/// self.retweets = self.config("retweets", False)   # weibo.py:36
/// self.movies   = self.config("movies",   False)   # weibo.py:39
/// self.likes    = self.config("likes",    False)   # weibo.py:40
///
/// if "ori_mid" in status and not self.retweets:            # 84  快转
///     self.log.debug("Skipping %s (快转 retweet)", ...); continue
/// if "retweeted_status" in status and not self.retweets:   # 88  reenvío
///     self.log.debug("Skipping %s (retweet)", ...);        continue
/// if is_like(...) and not self.likes:                      # 107 赞过
///     self.log.debug("Skipping %s (赞过 like)", ...);      continue
/// if info.get("type") != "5" or self.movies:               # 180 vídeo «movie»
///     ...else: self.log.debug("%s: Ignoring 'movie' video", ...)
/// ```
///
/// LOS TRES SE ACTIVAN. El criterio es del usuario, no del programa: si pega
/// una dirección o la ve en la rejilla del perfil, la quiere. Decidir por él
/// que un reenvío «no es obra suya» y esconderlo es exactamente el fallo mudo
/// que este proyecto lleva persiguiendo desde la v1.5: lista vacía, cero
/// errores y nada que leer.
///
/// `retweets=original` en vez de `true` porque las imágenes son del autor
/// ORIGINAL: con `original`, gallery-dl usa los metadatos del post citado, así
/// que los archivos se nombran y se atribuyen a quien hizo la foto, y el
/// `post_url` para reintentar apunta al post original — el que seguirá
/// existiendo si el reenvío desaparece.
///
/// `gifs`, `videos` y `livephoto` ya vienen activados de fábrica; no hace
/// falta repetirlos y hacerlo solo añadiría ruido a la línea de comandos.
fn opts_weibo() -> Vec<String> {
    opts_de("weibo", &["retweets=original", "likes=true", "movies=true"])
}

/// Interruptores de X que esconden contenido, apagados de fábrica.
///
/// `twitter.py` de gallery-dl 1.32.9, mismo patrón que Weibo y con el mismo
/// aviso a nivel `debug` que no llega a stderr:
///
/// ```python
/// self.retweets = self.config("retweets", False)   # :40
/// self.pinned   = self.config("pinned",   False)   # :43
/// self.quoted   = self.config("quoted",   False)   # :44
///
/// if not self.retweets and "retweeted_status_id_str" in data:
///     self.log.debug("Skipping %s (retweet)", ...);      continue   # :107
/// if not self.quoted and "quoted_by_id_str" in data:
///     self.log.debug("Skipping %s (quoted tweet)", ...); continue   # :110
/// ```
///
/// `pinned` es el más sangrante de los tres: el tuit fijado es LO PRIMERO que
/// se ve al abrir un perfil, y con el valor por defecto ni se pide.
///
/// Lo que se queda fuera y por qué: `cards` son las miniaturas de enlaces
/// externos —no es obra de quien publica, y en modo `ytdl` además invoca a
/// yt-dlp—; `ads` son tuits promocionados; `twitpic` es un servicio muerto
/// desde 2017 y cada intento cuesta una petición; `unavailable` insiste en
/// medios que el propio sitio ya ha marcado como no servibles.
fn opts_x() -> Vec<String> {
    opts_de("twitter", &["retweets=true", "quoted=true", "pinned=true"])
}

/// Lo mismo en Bluesky: `bluesky.py:40` y `:538`.
///
/// Con `reposts` o `quoted` activados, el extractor de perfil cambia su
/// objetivo por defecto de `media` a `posts` (`bluesky.py:229-230`), que es
/// justo el feed que se ve al abrir el perfil en el navegador. Sin ellos solo
/// mira la pestaña de medios, y los reposts no están ahí.
fn opts_bluesky() -> Vec<String> {
    opts_de("bluesky", &["reposts=true", "quoted=true"])
}

/// Monta los pares `-o extractor.<sitio>.<opción>`.
fn opts_de(sitio: &str, opciones: &[&str]) -> Vec<String> {
    opciones
        .iter()
        .flat_map(|o| ["-o".to_string(), format!("extractor.{sitio}.{o}")])
        .collect()
}

/// X y su nombre antiguo, por host y no por subcadena.
fn es_x(host: &str) -> bool {
    host_matches(host, "x.com") || host_matches(host, "twitter.com")
}

fn galdl_site_opts(url: &str) -> Vec<String> {
    let Some(host) = host_of(&url.to_ascii_lowercase()) else {
        return Vec::new();
    };
    if host_matches(&host, "patreon.com") {
        return vec![
            "-o".into(),
            "extractor.patreon.filename={id}_{title[:60]}_{num:>02}.{extension}".into(),
        ];
    }
    if es_weibo(&host) {
        return opts_weibo();
    }
    if es_x(&host) {
        return opts_x();
    }
    if host_matches(&host, "bsky.app") {
        return opts_bluesky();
    }
    Vec::new()
}

/// Los cuatro dominios de Weibo, distinguidos por host y no por subcadena.
/// `passport.weibo.com` contiene «weibo.com» y no es lo mismo.
/// ¿Es la URL de una BÚSQUEDA en una red china, y no un perfil?
///
/// `s.weibo.com/weibo?q=…` y `search.bilibili.com/all?keyword=…` son justo lo
/// que produce el desplegable «En chino…», así que es de esperar que alguien
/// las pegue aquí. gallery-dl contesta `Unsupported URL`, que es verdad —tiene
/// nueve extractores de Weibo y ninguno busca— pero no dice qué hacer con esa
/// verdad. Reconocerlas permite contestar algo aprovechable.
fn es_busqueda_china(url: &str) -> bool {
    let Some(host) = host_of(&url.to_ascii_lowercase()) else {
        return false;
    };
    (host == "s.weibo.com" && url.contains("/weibo?"))
        || (host == "search.bilibili.com")
        || (es_weibo(&host) && url.contains("/search"))
}

fn es_weibo(host: &str) -> bool {
    host_matches(host, "weibo.com") || host_matches(host, "weibo.cn")
}

/// Ajustes por sitio para el LISTADO de la rejilla. Distintos de los de
/// descarga, y esa distinción no es cosmética.
///
/// X: la portada de un vídeo existe, pero su extractor la emite solo si se le
/// pide —`videos_previews = self.config("previews", False)`—, y por eso los
/// vídeos salían en la rejilla con un triángulo en vez de imagen.
///
/// PERO SOLO AL LISTAR. En la descarga, `previews=true` hace que gallery-dl
/// baje también el póster como un archivo más: acabarías con un JPEG suelto al
/// lado de cada vídeo sin haberlo pedido. Poner esta opción en
/// `galdl_base_args` —que es la ruta de DESCARGA— no arreglaba la rejilla y
/// además ensuciaba las descargas. Aquí sí está en su sitio.
fn galdl_opts_listado(url: &str) -> Vec<String> {
    // Todo lo del sitio vale también aquí, y hereda en vez de repetirse: si un
    // interruptor se pone solo en una de las dos rutas, el perfil se lista
    // bien y luego se descarga vacío, que es un fallo especialmente molesto
    // porque parece que el listado mintió.
    let mut v = galdl_site_opts(url);

    let Some(host) = host_of(&url.to_ascii_lowercase()) else {
        return v;
    };
    // SOLO al listar. La miniatura del vídeo hace falta para la rejilla, pero
    // en la descarga dejaría un JPEG suelto tirado junto a cada vídeo.
    if es_x(&host) {
        v.extend(opts_de("twitter", &["previews=true"]));
    }
    // INSTAGRAM: LOS VÍDEOS COMO MP4 DIRECTO, NO COMO `ytdl:`.
    //
    // Por omisión gallery-dl entrega cada vídeo con manifiesto DASH —casi
    // todos los reels y vídeos actuales— como `ytdl:<post>/<n>.mp4`
    // (`instagram.py`, `videos_dash`). No es una URL: es una contraseña para
    // su propio descargador, que la resuelve con el manifiesto que lleva en
    // metadatos privados. Fuera de ese proceso no significa nada, y `-j` ni
    // siquiera imprime el manifiesto. La rejilla la encolaba tal cual: iba a
    // gallery-dl, que se la daba a yt-dlp como si fuera un post, y acababa
    // bajando el post entero con otro nombre, o fallando.
    //
    // Con `videos=merged` entrega `video_url`: el MP4 progresivo, con audio,
    // que el motor nativo baja y reanuda como cualquier otro archivo, y con
    // las dimensiones de ESE archivo en vez de las del DASH. La descarga del
    // perfil entero desde Descargas no lleva esto: ahí gallery-dl sí tiene el
    // manifiesto y puede montar la mejor calidad.
    if host_matches(&host, "instagram.com") {
        v.extend(opts_de("instagram", &["videos=merged"]));
    }
    v
}

/// Traduce errores crípticos de gallery-dl a algo accionable.
/// Devuelve `None` si no hay nada mejor que decir que el mensaje original.
fn galdl_hint(lang: Lang, url: &str, err: &str) -> Option<&'static str> {
    let u = url.to_ascii_lowercase();
    let e = err.to_ascii_lowercase();
    if u.contains("instagram.com")
        && (e.contains("401") || e.contains("unauthorized") || e.contains("login"))
    {
        return Some(i18n::t(lang, "err.instagram_login"));
    }
    // INSTAGRAM CAMBIA SU API CADA POCAS SEMANAS, y gallery-dl la sigue: entre
    // el 12 de septiembre y el 17 de octubre de 2026 su registro de cambios
    // trae seis arreglos de Instagram (`posts`, `reels`, `doc_id`, `user`…).
    // Un binario de hace dos meses falla con un `KeyError`, un `TypeError` o
    // un 400 del GraphQL que no es de cookies ni de red: es de versión. Ese
    // es el consejo que se da, antes de mandar a nadie a revisar su sesión.
    if u.contains("instagram.com")
        && ["keyerror", "typeerror", "attributeerror", "doc_id", "graphql", "400", "unsupported url"]
            .iter()
            .any(|m| e.contains(m))
    {
        return Some(i18n::t(lang, "err.instagram_galdl_viejo"));
    }
    // X. Los textos son los de `extractor/twitter.py` de gallery-dl 1.32.17.
    if let Some(host) = host_of(&u) {
        if es_x(&host) {
            // Cuenta protegida o bloqueo: no es la sesión ni la versión.
            if e.contains("tweets are protected") {
                return Some(i18n::t(lang, "err.x_protegida"));
            }
            if e.contains("temporarily locked") || e.contains("blocked your account") {
                return Some(i18n::t(lang, "err.x_bloqueada"));
            }
            // Sin sesión o con una que X ya no acepta.
            if e.contains("authenticated cookies")
                || e.contains("could not authenticate")
                || e.contains("auth_token")
                || e.contains("login page")
                || e.contains("401")
            {
                return Some(i18n::t(lang, "err.x_sesion"));
            }
            // X cambia sus consultas y la clave de cada petición cada pocas
            // semanas: gallery-dl 1.32.12 arregló la extracción de la clave
            // (`ondemand.s.…a.js`) y la 1.32.15 detecta el salto al login.
            if ["keyerror", "typeerror", "attributeerror", "transaction", "ondemand", "404 not found", "unsupported url"]
                .iter()
                .any(|m| e.contains(m))
            {
                return Some(i18n::t(lang, "err.x_galdl_viejo"));
            }
        }
    }
    // UNA COOKIE CADUCADA NO ES UNA COOKIE QUE FALTA.
    //
    // gallery-dl lo dice con todas las letras —«cookies: fanbox.cc/FANBOXSESSID
    // expired at …»— y luego añade «no cookie set», que es la consecuencia. Si
    // solo se mira el segundo mensaje, la aplicación responde «comprueba que
    // has iniciado sesión», el usuario mira el navegador, ve que sí lo está, y
    // se queda sin saber que el problema es un cookies.txt viejo en disco.
    if e.contains("expired at") || (e.contains("cookie") && e.contains("expired")) {
        return Some(i18n::t(lang, "err.cookie_expired"));
    }
    // FANBOX: un 403 en `post.info` NO es falta de sesión.
    //
    // La sesión está entrando —si no, gallery-dl avisaría de que falta la
    // cookie, como hacía antes—. Ese 403 significa que esos posts exigen un
    // plan de pago de ESE creador. En Fanbox «Following» es gratis y no da
    // acceso a nada: lo que abre los posts es «Support». Decir «comprueba tu
    // sesión» mandaría a mirar justo donde no está el problema.
    if e.contains("api.fanbox.cc/post.info") && e.contains("403") {
        return Some(i18n::t(lang, "err.fanbox_plan"));
    }
    None
}

/// Descarga un post de imágenes (TikTok /photo/, Douyin /note/) con gallery-dl
/// `rango`: solo ese archivo de la publicación (`--range`), para el respaldo
/// de un enlace caducado. Ver `rango_respaldo`.
async fn run_gallerydl(
    spec: &DlSpec,
    url: &str,
    tx: &UnboundedSender<Ev>,
    program: Option<&str>,
    rango: Option<String>,
) {
    let Some(program) = program else {
        let _ = tx.send(Ev::Status(
            spec.id,
            Status::Error(msg_lang("gallery-dl no instalado (ver Ajustes)", "gallery-dl is not installed (see Settings)").into()),
        ));
        return;
    };
    let _ = tx.send(Ev::Status(spec.id, Status::Resolving));

    throttle().await;

    // Un creador de Patreon se le entrega a gallery-dl como `id:campaña`, que
    // resuelve sin descargar la página del creador (ver `patreon_resolver_creador`).
    let url_resuelta = patreon_resolver_creador(url, &spec.extra_args).await;
    let url: &str = url_resuelta.as_str();

    let dir = spec.path.parent().map(|p| p.to_path_buf()).unwrap_or_default();

    /// Publica el fallo con una explicación útil cuando la hay, y **con el
    /// comando delante**.
    ///
    /// POR QUÉ EL COMANDO: sin él, un fallo de gallery-dl solo se puede
    /// diagnosticar adivinando qué argumentos le pasó la aplicación. Con
    /// Patreon eso costó tres rondas de conjeturas —incluida una equivocada
    /// mía— hasta que se reprodujo el comando a mano. La pestaña Booru ya lo
    /// enseña desde hace unas horas y ahí cerró en una captura lo que aquí
    /// seguía abierto.
    ///
    /// Redactado: del `cookies.txt` solo el nombre, nunca la ruta del perfil
    /// de usuario. Lo que se compara son las OPCIONES, no las credenciales.
    fn report(spec: &DlSpec, url: &str, err: String, args: &[String], tx: &UnboundedSender<Ev>) {
        let mut visible = vec!["gallery-dl".to_string()];
        let mut saltar = false;
        for a in args {
            if saltar {
                saltar = false;
                continue;
            }
            match a.as_str() {
                "--cookies" => {
                    visible.push("--cookies <tu cookies.txt>".into());
                    saltar = true;
                }
                "--cookies-from-browser" => {
                    visible.push("--cookies-from-browser".into());
                }
                _ => visible.push(a.clone()),
            }
        }
        let cmd = visible.join(" ");

        let last = err
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("error gallery-dl");
        let detalle = match galdl_hint(spec.lang, url, &err) {
            // El consejo va primero en el tooltip; el error crudo, debajo
            Some(hint) => format!("{hint}\n\n{err}\n\n$ {cmd}"),
            None => format!("{err}\n\n$ {cmd}"),
        };
        let resumen = galdl_hint(spec.lang, url, &err).unwrap_or(last);
        let _ = tx.send(Ev::ErrorDetail(spec.id, detalle));
        let _ = tx.send(Ev::Status(spec.id, Status::Error(resumen.chars().take(60).collect())));
    }

    // gallery-dl imprime una ruta por archivo descargado: contamos líneas
    // para dar progreso en vivo.
    let mut args = galdl_base_args(&dir, url, spec.historial);
    args.extend(spec.extra_args.iter().cloned());
    if let Some(n) = &rango {
        args.push("--range".into());
        args.push(n.clone());
    }
    args.push("--".into());
    args.push(url.to_string());

    match galdl_exec(program, &args, spec.id, tx, &spec.cancel).await {
        // Pausa del usuario: parada solicitada, no un fallo. Lo ya descargado
        // queda anotado en el historial, así que Reanudar continúa desde ahí.
        Ok(r) if r.killed => {
            let _ = tx.send(Ev::Status(spec.id, Status::Paused));
        }
        // Un `--range` que no ha escrito NADA no es un éxito: la numeración no
        // encajaba con la del listado. Se repite sin él —la publicación
        // entera, lo que se hacía siempre— antes que dar por hecha una
        // descarga vacía.
        Ok(r) if r.ok && r.archivos == 0 && rango.is_some() => {
            Box::pin(run_gallerydl(spec, url, tx, Some(program), None)).await;
        }
        Ok(r) if r.ok => {
            let _ = tx.send(Ev::Status(spec.id, Status::Done));
        }
        Ok(r) => {
            // Cookies ilegibles (App-Bound Encryption, BD bloqueada…): se
            // reintenta sin ellas, que basta para los perfiles públicos.
            if is_cookie_error(&r.stderr) && !spec.extra_args.is_empty() {
                let _ = tx.send(Ev::CookieFallback);
                let _ = tx.send(Ev::DisableCookies);
                let mut retry = galdl_base_args(&dir, url, spec.historial);
                retry.push("--".into());
                retry.push(url.to_string());
                match galdl_exec(program, &retry, spec.id, tx, &spec.cancel).await {
                    Ok(r2) if r2.killed => {
                        let _ = tx.send(Ev::Status(spec.id, Status::Paused));
                    }
                    Ok(r2) if r2.ok => {
                        let _ = tx.send(Ev::Status(spec.id, Status::Done));
                    }
                    Ok(r2) => report(spec, url, r2.stderr, &retry, tx),
                    Err(e) => {
                        let _ = tx.send(Ev::Status(spec.id, Status::Error(format!("gallery-dl: {e}"))));
                    }
                }
            } else {
                report(spec, url, r.stderr, &args, tx);
            }
        }
        Err(e) => {
            let _ = tx.send(Ev::Status(spec.id, Status::Error(format!("gallery-dl: {e}"))));
        }
    }
}

/// Un sitio de compartir archivos: ver `hosters`. Una carpeta se convierte en
/// una fila por archivo; un archivo se baja aquí, con un enlace fresco en cada
/// intento, porque los que dan estos sitios valen unas horas.
async fn run_filehost(client: &reqwest::Client, spec: &DlSpec, tx: &UnboundedSender<Ev>, galdl: Option<&str>) {
    let sitio = hosters::host_name(&spec.url);
    let _ = tx.send(Ev::Status(spec.id, Status::Resolving));
    let mut nombre = spec.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut fallo;
    let mut intentos: Option<Intentos> = None;
    loop {
        let hallado = o_pausa(&spec.cancel, hosters::mirar(client, &spec.url, &spec.cancel)).await;
        let d = match hallado.unwrap_or(Ok(hosters::Hallado::GalleryDl)) {
            _ if spec.cancel.load(Ordering::Relaxed) => {
                let _ = tx.send(Ev::Status(spec.id, Status::Paused));
                return;
            }
            Ok(hosters::Hallado::Archivo(d)) => d,
            Ok(hosters::Hallado::Carpeta(v)) => {
                // Las filas las crea el hilo de la interfaz, que es quien puede
                // tocar la cola.
                let v = v.into_iter().map(|h| HostItem {
                    engine: Engine::FileHost,
                    url: h.pagina,
                    filename: h.nombre,
                    carpeta: h.carpeta,
                    cookie: String::new(),
                });
                let _ = tx.send(Ev::FileHostResolved(spec.id, v.collect()));
                return;
            }
            Ok(hosters::Hallado::GalleryDl) => {
                run_gallerydl(spec, &spec.url, tx, galdl, None).await;
                return;
            }
            // Lo que contesta el sitio no cambia por insistir. Que no conteste,
            // cuando ya se estaba bajando, es la línea.
            Err(e) => {
                fallo = e.to_string();
                let red = e.chain().any(|c| c.is::<reqwest::Error>());
                let Some(van) = intentos.as_mut().filter(|_| red).and_then(|i| i.otro()) else { break };
                if mega::sleep_cancellable(Duration::from_millis(1500 * van as u64), &spec.cancel).await {
                    let _ = tx.send(Ev::Status(spec.id, Status::Paused));
                    return;
                }
                continue;
            }
        };
        // Pegado suelto, la fila no sabía cómo se llama.
        if nombre.ends_with(&format!("({sitio})")) {
            nombre = nombre_sin_usar(&spec.path.with_file_name(""), &sanitize_conservando_ext(&d.nombre, 150));
            let _ = tx.send(Ev::Renamed(spec.id, nombre.clone()));
        }
        let s = DlSpec {
            url: d.url,
            page_url: String::new(),
            path: spec.path.with_file_name(&nombre),
            cookie: d.cookie,
            auth: String::new(),
            conexiones: if hosters::una_conexion(&spec.url) { 1 } else { spec.conexiones },
            ..spec.clone()
        };
        let mut pide = None;
        let intentos = intentos.get_or_insert_with(|| Intentos::de(&s.path));
        let _ = tx.send(Ev::Status(spec.id, Status::Downloading));
        match try_http(client, &s, tx).await {
            Ok(HttpOutcome::Done) => {
                let _ = tx.send(Ev::Status(spec.id, Status::Done));
                return;
            }
            Ok(HttpOutcome::Cancelled) => {
                let _ = tx.send(Ev::Status(spec.id, Status::Paused));
                return;
            }
            Ok(HttpOutcome::Expired(codigo)) => fallo = format!("HTTP {codigo}"),
            Err(e) => {
                fallo = e.to_string();
                pide = Some(e);
            }
        }
        let Some(van) = intentos.otro() else { break };
        let espera = Duration::from_millis(1500 * van as u64);
        if mega::sleep_cancellable(pide.map_or(espera, |e| Rechazo::espera_tras(&e, espera)), &spec.cancel).await {
            let _ = tx.send(Ev::Status(spec.id, Status::Paused));
            return;
        }
    }
    let fallo = format!("{sitio}: {fallo}");
    let _ = tx.send(Ev::ErrorDetail(spec.id, fallo.clone()));
    let _ = tx.send(Ev::Status(spec.id, Status::Error(fallo.chars().take(60).collect())));
}

/// Un nombre que no tenga ya otra descarga, ni la carpeta: dos enlaces sueltos
/// a «foto.jpg» escribirían en el mismo `.part`.
fn nombre_sin_usar(dir: &std::path::Path, nombre: &str) -> String {
    static DADOS: std::sync::Mutex<std::collections::BTreeSet<String>> = std::sync::Mutex::new(std::collections::BTreeSet::new());
    let mut dados = DADOS.lock().unwrap_or_else(|e| e.into_inner());
    (1..)
        .map(|n| numerado(nombre, n))
        .find(|n| {
            let p = dir.join(n);
            !p.exists() && !dir.join(format!("{n}.part")).exists() && dados.insert(p.to_string_lossy().to_lowercase())
        })
        .unwrap_or_else(|| nombre.into())
}

/// Motor opcional cyberdrop-dl para hosters difíciles (Bunkr, Cyberdrop…).
/// Requiere que el usuario lo haya instalado desde Ajustes (necesita Python).
async fn run_cyberdrop(spec: &DlSpec, url: &str, tx: &UnboundedSender<Ev>, program: Option<&str>) {
    let Some(program) = program else {
        let msg = i18n::t(spec.lang, "err.need_cyberdrop");
        let _ = tx.send(Ev::ErrorDetail(spec.id, msg.into()));
        let _ = tx.send(Ev::Status(spec.id, Status::Error(msg.chars().take(60).collect())));
        return;
    };
    let _ = tx.send(Ev::Status(spec.id, Status::Resolving));
    throttle().await;

    let dir = spec.path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    // cyberdrop-dl baja a su propia estructura; se le fija la carpeta de destino.
    let args: Vec<String> = vec![
        "--download-folder".into(),
        dir.to_string_lossy().into_owned(),
        "--disable-progress-bar".into(),
        "--no-ui".into(),
        url.to_string(),
    ];

    // Reutiliza el ejecutor de gallery-dl: misma mecánica (cuenta líneas de
    // stdout como archivos, mata el árbol al pausar).
    match galdl_exec(program, &args, spec.id, tx, &spec.cancel).await {
        Ok(r) if r.killed => {
            let _ = tx.send(Ev::Status(spec.id, Status::Paused));
        }
        Ok(r) if r.ok => {
            let _ = tx.send(Ev::Status(spec.id, Status::Done));
        }
        Ok(r) => {
            let last = r.stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("error cyberdrop-dl");
            let _ = tx.send(Ev::ErrorDetail(spec.id, r.stderr.clone()));
            let _ = tx.send(Ev::Status(spec.id, Status::Error(last.chars().take(60).collect())));
        }
        Err(e) => {
            let _ = tx.send(Ev::Status(spec.id, Status::Error(format!("cyberdrop-dl: {e}"))));
        }
    }
}

/// Espaciado mínimo entre lanzamientos de yt-dlp/gallery-dl (anti rate-limit).
/// Serializa el arranque de procesos sin serializar las descargas en sí.
async fn throttle() {
    use std::sync::OnceLock;
    use tokio::sync::Mutex;
    static GATE: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    const MIN_GAP: Duration = Duration::from_millis(1800);

    let gate = GATE.get_or_init(|| Mutex::new(None));
    let mut last = gate.lock().await;
    if let Some(prev) = *last {
        let elapsed = prev.elapsed();
        if elapsed < MIN_GAP {
            tokio::time::sleep(MIN_GAP - elapsed).await;
        }
    }
    *last = Some(Instant::now());
}

/// Ejecuta yt-dlp en modo enumeración de playlist
async fn run_analyze(
    program: &str,
    url: &str,
    extra_args: &[String],
) -> std::io::Result<std::process::Output> {
    let mut cmd = tokio::process::Command::new(program);
    utf8_env(&mut cmd);
    // --sleep-requests: Bilibili responde 412 (bloqueo temporal) si las
    // peticiones de paginación van demasiado seguidas; espaciarlas lo evita.
    cmd.args([
        "--flat-playlist", "-J", "--no-warnings", "--playlist-end", "2000",
        "--sleep-requests", "1", "--retries", "3", "--retry-sleep", "exp=2:30",
    ]);
    for a in extra_args {
        cmd.arg(a);
    }
    cmd.arg("--"); // fin de opciones: la URL nunca puede interpretarse como flag
    cmd.arg(url);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }
    cmd.output().await
}

/// Analiza un perfil (TikTok/Douyin) con yt-dlp --flat-playlist y devuelve sus posts.
/// Si las cookies del navegador fallan (DB bloqueada en Windows), reintenta sin ellas.
async fn analyze_profile(program: String, url: String, extra_args: Vec<String>, tx: UnboundedSender<Ev>) {
    let out = run_analyze(&program, &url, &extra_args).await;

    let out = match out {
        Err(e) => {
            let _ = tx.send(Ev::ProfileError(e.to_string()));
            return;
        }
        Ok(o) if !o.status.success() && !extra_args.is_empty() => {
            let err = String::from_utf8_lossy(&o.stderr).to_string();
            if is_cookie_error(&err) {
                // Reintento sin cookies: la mayoría de perfiles son públicos
                let _ = tx.send(Ev::CookieFallback);
                match run_analyze(&program, &url, &[]).await {
                    Ok(o2) => o2,
                    Err(e) => {
                        let _ = tx.send(Ev::ProfileError(e.to_string()));
                        return;
                    }
                }
            } else {
                o
            }
        }
        Ok(o) => o,
    };

    match Ok::<_, std::io::Error>(out) {
        Ok(out) if out.status.success() => {
            match serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                Ok(v) => {
                    let mut entries = Vec::new();
                    let push = |entries: &mut Vec<ProfileEntry>, e: &serde_json::Value| {
                        let g = |k: &str| e.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
                        let mut u = g("url");
                        if u.is_empty() {
                            u = g("webpage_url");
                        }
                        if u.is_empty() {
                            return;
                        }
                        let title = {
                            let t = g("title");
                            if t.is_empty() { g("id") } else { t }
                        };
                        let is_image = u.contains("/photo/") || u.contains("/note/");
                        // Portada: yt-dlp la da como `thumbnail` suelto o como
                        // lista `thumbnails[]`. Sin esto la cola salía sin
                        // miniaturas aunque el análisis fuera perfecto.
                        let thumb = {
                            let direct = g("thumbnail");
                            if !direct.is_empty() {
                                direct
                            } else {
                                e.get("thumbnails")
                                    .and_then(|t| t.as_array())
                                    .and_then(|arr| arr.last())
                                    .and_then(|t| t.get("url"))
                                    .and_then(|u| u.as_str())
                                    .unwrap_or("")
                                    .to_string()
                            }
                        };
                        entries.push(ProfileEntry {
                            selected: true,
                            id: g("id"),
                            title,
                            url: u,
                            is_image,
                            thumb,
                        });
                    };
                    if let Some(arr) = v.get("entries").and_then(|e| e.as_array()) {
                        for e in arr {
                            push(&mut entries, e);
                        }
                    } else {
                        push(&mut entries, &v); // era un post individual
                    }
                    let _ = tx.send(Ev::ProfileEntries(entries));
                }
                Err(e) => {
                    let _ = tx.send(Ev::ProfileError(format!("JSON inválido: {e}")));
                }
            }
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr);
            let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("error yt-dlp");
            // El 412 de Bilibili al listar un perfil es su control antibots,
            // y en bruto no le dice a nadie qué hacer.
            let msg = match pista_ytdlp(&url, &err) {
                Some(p) => format!("{p}\n\n{}", last.chars().take(160).collect::<String>()),
                None => last.chars().take(120).collect(),
            };
            let _ = tx.send(Ev::ProfileError(msg));
        }
        Err(e) => {
            let _ = tx.send(Ev::ProfileError(e.to_string()));
        }
    }
}

/// El cliente HTTP de la aplicación. Se vuelve a crear al cambiar el proxy.
fn construir_cliente(ipv4: bool) -> reqwest::Client {
    // Sin Referer fijo: se calcula por petición según el dominio (ver
    // `referer_for`). Mandar el de TikTok a un CDN de Douyin activaba su
    // protección anti-hotlink y tumbaba las descargas de imágenes.
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(reqwest::header::USER_AGENT, UA.parse().unwrap());
    headers.insert(
        reqwest::header::ACCEPT,
        "image/avif,image/webp,image/apng,image/*,video/*,*/*;q=0.8".parse().unwrap(),
    );
    let mut cb = red::constructor()
        .default_headers(headers)
        .connect_timeout(Duration::from_secs(15))
        // PLAZO POR LECTURA, no total: se reinicia con cada trozo que
        // llega, así que no corta una descarga grande y lenta. Lo que sí
        // corta es un servidor que acepta la conexión y luego no manda
        // nada. Sin esto, `send()` esperaba indefinidamente las cabeceras
        // de los servidores de Kemono y las filas se quedaban al 0 %
        // «Descargando» para siempre, sin error y sin reintento.
        .read_timeout(Duration::from_secs(60));
    if ipv4 {
        // Atarse a la dirección IPv4 comodín obliga a un zócalo IPv4, con
        // lo que las direcciones IPv6 del sitio ni se intentan.
        cb = cb.local_address(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED));
    }
    cb.build().expect("reqwest client")
}

/// Carpeta de datos de la aplicación: la cola y los motores integrados.
fn dir_datos() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
    } else {
        std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join(".local/share"))
            .unwrap_or_else(|| PathBuf::from("."))
    };
    base.join("TodoDownloader")
}

/// Carpeta donde Todo Downloader guarda su copia integrada de yt-dlp
fn ytdlp_dir() -> PathBuf {
    dir_datos().join("bin")
}

fn ytdlp_bundled_path() -> PathBuf {
    ytdlp_dir().join(if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" })
}

fn ytdlp_release_url() -> &'static str {
    if cfg!(windows) {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe"
    } else {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp"
    }
}

fn galdl_bundled_path() -> PathBuf {
    ytdlp_dir().join(if cfg!(windows) { "gallery-dl.exe" } else { "gallery-dl.bin" })
}

/// URLs candidatas del binario de gallery-dl, en orden de preferencia.
/// Los builds oficiales viven en gdl-org/builds; mikf/gallery-dl ya no adjunta
/// ejecutables a sus releases (por eso se mantiene solo como respaldo histórico).
fn galdl_release_urls() -> &'static [&'static str] {
    #[cfg(windows)]
    {
        &[
            "https://github.com/gdl-org/builds/releases/latest/download/gallery-dl_windows.exe",
            "https://github.com/mikf/gallery-dl/releases/latest/download/gallery-dl.exe",
        ]
    }
    #[cfg(target_os = "macos")]
    {
        &["https://github.com/gdl-org/builds/releases/latest/download/gallery-dl_macos"]
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        &[
            "https://github.com/gdl-org/builds/releases/latest/download/gallery-dl_linux",
            "https://github.com/mikf/gallery-dl/releases/latest/download/gallery-dl.bin",
        ]
    }
}

/// Detecta gallery-dl: primero la copia integrada, luego el PATH del sistema
fn spawn_galdl_check(tx: UnboundedSender<Ev>) {
    std::thread::spawn(move || {
        let bundled = galdl_bundled_path();
        if bundled.exists() {
            let _ = tx.send(Ev::GalDl(Some(bundled.to_string_lossy().into_owned())));
            return;
        }
        let ok = responde("gallery-dl", "--version", LIMITE_DETECCION);
        let _ = tx.send(Ev::GalDl(if ok { Some("gallery-dl".into()) } else { None }));
    });
}

/// Versión de un gallery-dl: la primera línea de `--version`.
async fn galdl_version_de(programa: &str) -> Option<String> {
    let mut cmd = tokio::process::Command::new(programa);
    cmd.arg("--version").stdin(std::process::Stdio::null()).kill_on_drop(true);
    utf8_env(&mut cmd);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }
    let out = tokio::time::timeout(Duration::from_secs(30), cmd.output()).await.ok()?.ok()?;
    let v = String::from_utf8_lossy(&out.stdout).lines().next()?.trim().to_string();
    (!v.is_empty() && version_numeros(&v).is_some()).then_some(v)
}

/// Última versión publicada de gallery-dl.
///
/// De `mikf/gallery-dl` y no de `gdl-org/builds`, que es de donde se baja el
/// binario: el número que importa es el de la versión del código, y es el que
/// aparece en el registro de cambios cuando se busca un arreglo.
async fn galdl_ultima_publicada(client: &reqwest::Client) -> Option<String> {
    ultima_publicada(client, "mikf/gallery-dl").await
}

/// La última versión publicada de un proyecto, de la API de GitHub.
async fn ultima_publicada(client: &reqwest::Client, proyecto: &str) -> Option<String> {
    // 1. La API. Anónima permite 60 peticiones por hora y por dirección, y
    //    detrás de una red compartida eso se agota.
    let api = async {
        let r = client
            .get(format!("https://api.github.com/repos/{proyecto}/releases/latest"))
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .send()
            .await
            .ok()?;
        if !r.status().is_success() {
            return None;
        }
        let v: serde_json::Value = r.json().await.ok()?;
        let tag = v.get("tag_name")?.as_str()?.trim().trim_start_matches('v').to_string();
        version_numeros(&tag).map(|_| tag)
    };
    if let Ok(Some(v)) = tokio::time::timeout(Duration::from_secs(20), api).await {
        return Some(v);
    }
    // 2. La redirección de la web, que no tiene ese límite: `/releases/latest`
    //    responde 302 hacia `/releases/tag/v1.32.17`.
    let web = async {
        let r = cliente_sin_redireccion()
            .get(format!("https://github.com/{proyecto}/releases/latest"))
            .send()
            .await
            .ok()?;
        version_de_location(r.headers().get(reqwest::header::LOCATION)?.to_str().ok()?)
    };
    tokio::time::timeout(Duration::from_secs(20), web).await.ok().flatten()
}

/// `…/releases/tag/v1.32.17` → «1.32.17».
fn version_de_location(location: &str) -> Option<String> {
    let tag = location.trim().trim_end_matches('/').rsplit("/tag/").next()?;
    let tag = tag.trim_start_matches('v');
    (location.contains("/tag/") && version_numeros(tag).is_some()).then(|| tag.to_string())
}

/// Cliente que NO sigue redirecciones, compartido. Lo usan quienes necesitan
/// leer el `Location` o las cookies de una respuesta 302 antes de seguirla.
fn cliente_sin_redireccion() -> reqwest::Client {
    red::sin_redireccion(|| {
        red::constructor()
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(UA)
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .build()
            .expect("reqwest client")
    })
}

/// «1.32.17», «v1.32.13-dev» o «1.32.17\n» → (1, 32, 17).
fn version_numeros(v: &str) -> Option<(u32, u32, u32)> {
    let v = v.trim().trim_start_matches('v');
    let v = v.split(|c: char| !(c.is_ascii_digit() || c == '.')).next()?;
    let mut it = v.split('.').map(|p| p.parse::<u32>());
    let a = it.next()?.ok()?;
    let b = it.next()?.ok()?;
    let c = it.next().unwrap_or(Ok(0)).ok()?;
    Some((a, b, c))
}

/// ¿`actual` es anterior a `ultima`? Si alguna no se entiende, `false`: mejor
/// no avisar que avisar en falso.
fn version_anterior(actual: &str, ultima: &str) -> bool {
    match (version_numeros(actual), version_numeros(ultima)) {
        (Some(a), Some(u)) => a < u,
        _ => false,
    }
}

/// Verificación post-descarga: el binario debe responder a --version.
/// Si no, se elimina (protección frente a descargas corruptas o manipuladas).
async fn verify_tool(path: &PathBuf) -> bool {
    let mut cmd = tokio::process::Command::new(path);
    cmd.arg("--version");
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }
    matches!(cmd.output().await, Ok(o) if o.status.success())
}

// ---------------- ffmpeg integrado ----------------

fn ffmpeg_bundled_path() -> PathBuf {
    ytdlp_dir().join(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" })
}

/// Builds oficiales que mantiene el propio equipo de yt-dlp: garantiza
/// compatibilidad y evita depender de terceros.
#[cfg_attr(not(windows), allow(dead_code))]
fn ffmpeg_release_url() -> &'static str {
    if cfg!(windows) {
        "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download/ffmpeg-master-latest-win64-gpl.zip"
    } else {
        "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download/ffmpeg-master-latest-linux64-gpl.tar.xz"
    }
}

/// Lanza un binario solo para saber si responde, con límite de tiempo.
///
/// POR QUÉ HACE FALTA UN LÍMITE: `Command::output()` espera indefinidamente. Un
/// lanzador de Python huérfano —un `cyberdrop-dl.exe` cuyo intérprete ya no
/// existe— o un antivirus que intercepta el ejecutable para analizarlo pueden
/// dejar el proceso parado, y con él el hilo de detección. La aplicación se
/// queda entonces sin saber NUNCA si ese motor está disponible: ni presente ni
/// ausente, simplemente sin respuesta, y en la barra lateral no aparece nada.
///
/// La salida se tira a `null` a propósito. A estas comprobaciones solo les
/// importa el código de salida, y así el hijo tampoco puede bloquearse
/// llenando una tubería que nadie lee.
fn responde(programa: &str, arg: &str, limite: Duration) -> bool {
    let mut cmd = std::process::Command::new(programa);
    cmd.arg(arg)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }

    let Ok(mut hijo) = cmd.spawn() else {
        return false; // no está en el PATH: respuesta legítima, no un fallo
    };

    let fin = Instant::now() + limite;
    loop {
        match hijo.try_wait() {
            Ok(Some(estado)) => return estado.success(),
            Ok(None) => {
                if Instant::now() >= fin {
                    // Se mata y se recoge: un zombi por cada arranque no.
                    let _ = hijo.kill();
                    let _ = hijo.wait();
                    return false;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => return false,
        }
    }
}

/// Margen para que un binario conteste a `--version`. Cinco segundos es mucho
/// para un proceso sano y poco para dejar la interfaz sin información.
const LIMITE_DETECCION: Duration = Duration::from_secs(5);

fn spawn_ffmpeg_check(tx: UnboundedSender<Ev>) {
    std::thread::spawn(move || {
        let bundled = ffmpeg_bundled_path();
        if bundled.exists() {
            let _ = tx.send(Ev::Ffmpeg(Some(bundled.to_string_lossy().into_owned())));
            return;
        }
        let ok = responde("ffmpeg", "-version", LIMITE_DETECCION);
        let _ = tx.send(Ev::Ffmpeg(if ok { Some("ffmpeg".into()) } else { None }));
    });
}

/// Busca un motor de JavaScript para YouTube (ver `motor_js.rs`).
fn spawn_js_check(tx: UnboundedSender<Ev>) {
    std::thread::spawn(move || {
        let version = |p: &str| {
            // Con límite, por lo mismo que `responde`; y la salida, después.
            if !responde(p, "--version", LIMITE_DETECCION) {
                return None;
            }
            let mut c = std::process::Command::new(p);
            c.arg("--version").stdin(std::process::Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                c.creation_flags(0x0800_0000);
            }
            Some(String::from_utf8_lossy(&c.output().ok()?.stdout).into_owned())
        };
        let _ = tx.send(Ev::Js(motor_js::buscar(&ytdlp_dir(), version)));
    });
}

/// Instala Deno, el que recomienda yt-dlp, desde sus publicaciones oficiales.
async fn install_deno(client: reqwest::Client, tx: UnboundedSender<Ev>) {
    let r: anyhow::Result<()> = async {
        let url = motor_js::paquete().ok_or_else(|| {
            anyhow::anyhow!(msg_lang("no hay Deno para este sistema: instala Node 22 o posterior", "there is no Deno for this system: install Node 22 or later"))
        })?;
        let bin = ytdlp_dir();
        let zip = bin.join("deno.zip");
        let tx2 = tx.clone();
        motores::bajar(&client, &url, &zip, move |p| {
            let _ = tx2.send(Ev::JsProgress(p * 0.95));
        })
        .await?;
        let zip2 = zip.clone();
        let sacado = tokio::task::spawn_blocking(move || motor_js::extraer(&zip2, &bin)).await;
        let _ = tokio::fs::remove_file(&zip).await;
        let exe = sacado??;
        if !verify_tool(&exe).await {
            let _ = tokio::fs::remove_file(&exe).await;
            anyhow::bail!(msg_lang("el programa descargado no arranca", "the downloaded program does not start"));
        }
        let _ = tx.send(Ev::Js(Some(motor_js::Motor { tipo: "deno", ruta: exe.to_string_lossy().into_owned() })));
        Ok(())
    }
    .await;
    if let Err(e) = r {
        let _ = tx.send(Ev::JsError(e.to_string()));
    }
}

/// Detecta cyberdrop-dl en el PATH. A diferencia de yt-dlp/gallery-dl, no se
/// distribuye como binario suelto: se instala con `uv tool install` y queda
/// accesible por PATH (o en ~/.local/bin).
fn spawn_cyberdrop_check(tx: UnboundedSender<Ev>) {
    std::thread::spawn(move || {
        for cand in cyberdrop_candidates() {
            // El caso real que motivó el límite: un `cyberdrop-dl.exe` dejado
            // por un Python que ya se desinstaló. El lanzador no encuentra su
            // intérprete y se queda ahí, a veces con el antivirus de por medio.
            if responde(&cand, "--version", LIMITE_DETECCION) {
                let _ = tx.send(Ev::Cyberdrop(Some(cand)));
                return;
            }
        }
        let _ = tx.send(Ev::Cyberdrop(None));
    });
}

/// Rutas candidatas del ejecutable de cyberdrop-dl
fn cyberdrop_candidates() -> Vec<String> {
    let mut v = vec!["cyberdrop-dl".to_string()];
    if let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        let bin = PathBuf::from(home).join(".local").join("bin");
        let exe = bin.join(if cfg!(windows) { "cyberdrop-dl.exe" } else { "cyberdrop-dl" });
        v.push(exe.to_string_lossy().into_owned());
    }
    v
}

/// Instala cyberdrop-dl mediante `uv` (que a su vez trae un Python gestionado).
/// Es la vía oficial del proyecto; no hay binario autónomo. Todo el proceso se
/// hace en segundo plano y se informa del resultado.
async fn install_cyberdrop(tx: UnboundedSender<Ev>) {
    let _ = tx.send(Ev::CyberdropProgress(0.1));

    // 1) Asegurar uv. Si no está, instalarlo con el script oficial.
    let uv = match ensure_uv(&tx).await {
        Ok(u) => u,
        Err(e) => {
            let _ = tx.send(Ev::CyberdropError(e));
            return;
        }
    };
    let _ = tx.send(Ev::CyberdropProgress(0.5));

    // 2) uv tool install cyberdrop-dl-patched (el paquete mantenido en PyPI)
    let mut cmd = tokio::process::Command::new(&uv);
    red::entorno(&mut cmd);
    cmd.args([
        "tool", "install", "--managed-python", "-p", "<3.14",
        "--force", "cyberdrop-dl-patched>=10.0,<11.0",
    ]);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }
    match cmd.output().await {
        Ok(o) if o.status.success() => {
            let _ = tx.send(Ev::CyberdropProgress(0.95));
            // Verificar que quedó accesible
            for cand in cyberdrop_candidates() {
                if verify_tool(&PathBuf::from(&cand)).await {
                    let _ = tx.send(Ev::Cyberdrop(Some(cand)));
                    return;
                }
            }
            let _ = tx.send(Ev::CyberdropError(
                msg_lang("instalado, pero no se encontró en el PATH; reinicia la app", "installed, but not found on PATH; restart the app").into(),
            ));
        }
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr);
            let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("uv falló");
            let _ = tx.send(Ev::CyberdropError(last.chars().take(200).collect()));
        }
        Err(e) => {
            let _ = tx.send(Ev::CyberdropError(e.to_string()));
        }
    }
}

/// Devuelve la ruta a `uv`, instalándolo con el script oficial si falta.
async fn ensure_uv(tx: &UnboundedSender<Ev>) -> Result<String, String> {
    // ¿Ya está?
    for cand in uv_candidates() {
        let mut c = tokio::process::Command::new(&cand);
        c.arg("--version");
        #[cfg(windows)]
        {
            c.creation_flags(0x0800_0000);
        }
        if matches!(c.output().await, Ok(o) if o.status.success()) {
            return Ok(cand);
        }
    }

    let _ = tx.send(Ev::CyberdropProgress(0.25));

    // Instalar uv con el script oficial de astral.sh
    #[cfg(windows)]
    let install = {
        let mut c = tokio::process::Command::new("powershell");
        c.args([
            "-NoProfile", "-ExecutionPolicy", "ByPass", "-c",
            "irm https://astral.sh/uv/install.ps1 | iex",
        ]);
        red::entorno(&mut c);
        c.creation_flags(0x0800_0000);
        c.status().await
    };
    #[cfg(not(windows))]
    let install = {
        let mut c = tokio::process::Command::new("sh");
        red::entorno(&mut c);
        c.args(["-c", "curl -LsSf https://astral.sh/uv/install.sh | sh"]).status().await
    };

    match install {
        Ok(s) if s.success() => {
            for cand in uv_candidates() {
                let mut c = tokio::process::Command::new(&cand);
                c.arg("--version");
                #[cfg(windows)]
                {
                    c.creation_flags(0x0800_0000);
                }
                if matches!(c.output().await, Ok(o) if o.status.success()) {
                    return Ok(cand);
                }
            }
            Err(msg_lang("uv se instaló pero no se encuentra; reinicia la app", "uv was installed but cannot be found; restart the app").into())
        }
        Ok(_) => Err(msg_lang("no se pudo instalar uv (gestor de Python)", "could not install uv (the Python manager)").into()),
        Err(e) => Err(format!("{}: {e}", msg_lang("no se pudo instalar uv", "could not install uv"))),
    }
}

fn uv_candidates() -> Vec<String> {
    let mut v = vec!["uv".to_string()];
    if let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        let bin = PathBuf::from(home).join(".local").join("bin");
        v.push(bin.join(if cfg!(windows) { "uv.exe" } else { "uv" }).to_string_lossy().into_owned());
    }
    v
}

/// Descarga el zip oficial y extrae SOLO ffmpeg y ffprobe (el resto del
/// paquete son cabeceras y librerías que no necesitamos).
#[cfg(windows)]
async fn install_ffmpeg(client: reqwest::Client, tx: UnboundedSender<Ev>) {
    let dir = ytdlp_dir();
    let zip_path = dir.join("ffmpeg_tmp.zip");

    let tx2 = tx.clone();
    if let Err(e) = motores::bajar(&client, ffmpeg_release_url(), &zip_path, move |p| {
        // El zip es grande: el 90% del progreso es la descarga
        let _ = tx2.send(Ev::FfmpegProgress(p * 0.9));
    })
    .await
    {
        let _ = tx.send(Ev::FfmpegError(e.to_string()));
        return;
    }

    let _ = tx.send(Ev::FfmpegProgress(0.93));
    let dir2 = dir.clone();
    let zip2 = zip_path.clone();
    let extracted = tokio::task::spawn_blocking(move || extract_ffmpeg(&zip2, &dir2)).await;
    let _ = tokio::fs::remove_file(&zip_path).await;

    match extracted {
        Ok(Ok(())) => {
            let path = ffmpeg_bundled_path();
            if verify_tool_arg(&path, "-version").await {
                let _ = tx.send(Ev::Ffmpeg(Some(path.to_string_lossy().into_owned())));
            } else {
                let _ = tokio::fs::remove_file(&path).await;
                let _ = tx.send(Ev::FfmpegError(
                    msg_lang("el binario extraído no superó la verificación", "the extracted binary failed verification").into(),
                ));
            }
        }
        Ok(Err(e)) => {
            let _ = tx.send(Ev::FfmpegError(e.to_string()));
        }
        Err(e) => {
            let _ = tx.send(Ev::FfmpegError(e.to_string()));
        }
    }
}

/// Extrae ffmpeg.exe y ffprobe.exe del zip, ignorando la estructura de carpetas
#[cfg(windows)]
fn extract_ffmpeg(zip_path: &std::path::Path, dest_dir: &std::path::Path) -> anyhow::Result<()> {
    let file = std::fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    let mut found = 0;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let name = entry.name().map(|n| n.to_ascii_lowercase()).unwrap_or_default();
        let wanted = name.ends_with("/bin/ffmpeg.exe") || name.ends_with("/bin/ffprobe.exe");
        if !wanted {
            continue;
        }
        let out_name = if name.ends_with("ffmpeg.exe") { "ffmpeg.exe" } else { "ffprobe.exe" };
        let out_path = dest_dir.join(out_name);
        let mut out = std::fs::File::create(&out_path)?;
        std::io::copy(&mut entry, &mut out)?;
        found += 1;
    }

    if found == 0 {
        anyhow::bail!(msg_lang("no se encontró ffmpeg.exe dentro del paquete", "ffmpeg.exe was not found inside the package"));
    }
    Ok(())
}

#[cfg(not(windows))]
async fn install_ffmpeg(_client: reqwest::Client, tx: UnboundedSender<Ev>) {
    let _ = tx.send(Ev::FfmpegError(
        msg_lang("instalación automática disponible solo en Windows: usa el gestor de paquetes del sistema", "automatic installation is Windows-only: use your system package manager").into(),
    ));
}

/// Verificación post-instalación con un argumento concreto
#[cfg_attr(not(windows), allow(dead_code))]
async fn verify_tool_arg(path: &PathBuf, arg: &str) -> bool {
    let mut cmd = tokio::process::Command::new(path);
    cmd.arg(arg);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }
    matches!(cmd.output().await, Ok(o) if o.status.success())
}

/// Instala gallery-dl (motor de imágenes) desde GitHub Releases.
/// Prueba cada URL candidata hasta que una funcione.
async fn install_gallerydl(client: reqwest::Client, tx: UnboundedSender<Ev>) {
    let dest = galdl_bundled_path();
    let mut result = Err(anyhow::anyhow!("sin URLs candidatas"));
    for url in galdl_release_urls() {
        let tx2 = tx.clone();
        result = motores::instalar(&client, url, &dest, move |p| {
            let _ = tx2.send(Ev::GalDlProgress(p));
        })
        .await;
        if result.is_ok() {
            break;
        }
    }
    let _ = tx.send(match result {
        Ok(_) => Ev::GalDl(Some(dest.to_string_lossy().into_owned())),
        Err(e) => Ev::GalDlError(e.to_string()),
    });
}

/// Detecta yt-dlp: primero la copia integrada, luego el PATH del sistema
fn spawn_ytdlp_check(tx: UnboundedSender<Ev>) {
    std::thread::spawn(move || {
        let bundled = ytdlp_bundled_path();
        if bundled.exists() {
            let _ = tx.send(Ev::YtDlp(Some(bundled.to_string_lossy().into_owned())));
            return;
        }
        let ok = responde("yt-dlp", "--version", LIMITE_DETECCION);
        let _ = tx.send(Ev::YtDlp(if ok { Some("yt-dlp".into()) } else { None }));
    });
}

/// Descarga el binario oficial de yt-dlp desde GitHub Releases (integración nativa)
async fn install_ytdlp(client: reqwest::Client, tx: UnboundedSender<Ev>) {
    let dest = ytdlp_bundled_path();
    let tx2 = tx.clone();
    let r = motores::instalar(&client, ytdlp_release_url(), &dest, move |p| {
        let _ = tx2.send(Ev::YtDlpProgress(p));
    })
    .await;
    let _ = tx.send(match r {
        Ok(_) => Ev::YtDlp(Some(dest.to_string_lossy().into_owned())),
        Err(e) => Ev::YtDlpError(e.to_string()),
    });
}

// ============================= Tema =============================

/// Busca una fuente CJK recorriendo los directorios donde la deja cada
/// distribución, en vez de dar por buena una ruta concreta.
///
/// EL FALLO QUE ARREGLA: las dos rutas de Linux que había codificadas eran de
/// Debian y Ubuntu (`/usr/share/fonts/opentype/noto/…`). En Arch —y por tanto
/// en Manjaro y Garuda— Noto CJK vive en `/usr/share/fonts/noto-cjk/`, así que
/// no se encontraba nada, la función salía sin decir palabra y los títulos
/// chinos de Douyin y TikTok se veían como «□□□».
///
/// Se comparan NOMBRES de archivo, no rutas completas, porque el nombre del
/// paquete cambia entre distribuciones pero el de la fuente no.
#[cfg(all(unix, not(target_os = "macos")))]
fn buscar_fuente_linux(patrones: &[&str]) -> Option<Vec<u8>> {
    const DIRS: &[&str] = &[
        "/usr/share/fonts/noto-cjk",        // Arch, Manjaro, Garuda
        "/usr/share/fonts/opentype/noto",   // Debian, Ubuntu
        "/usr/share/fonts/truetype/wqy",    // Debian, Ubuntu (WenQuanYi)
        "/usr/share/fonts/google-noto-cjk", // Fedora
        "/usr/share/fonts/noto",            // openSUSE y varias
        "/usr/share/fonts/adobe-source-han-sans-otc-fonts",
        "/usr/share/fonts/truetype",
        "/usr/share/fonts/opentype",
        "/usr/share/fonts",
    ];
    // Un nivel de subdirectorios: suficiente para `/usr/share/fonts/<paquete>/`
    // sin recorrer el árbol entero, que en un sistema con muchas fuentes
    // instaladas costaría más que el arranque.
    let mut candidatos: Vec<std::path::PathBuf> = Vec::new();
    for d in DIRS {
        let Ok(entradas) = std::fs::read_dir(d) else { continue };
        for e in entradas.flatten() {
            let ruta = e.path();
            if ruta.is_dir() {
                if let Ok(sub) = std::fs::read_dir(&ruta) {
                    candidatos.extend(sub.flatten().map(|x| x.path()).filter(|p| p.is_file()));
                }
            } else {
                candidatos.push(ruta);
            }
        }
    }

    for patron in patrones {
        for ruta in &candidatos {
            let Some(nombre) = ruta.file_name().and_then(|n| n.to_str()) else { continue };
            let n = nombre.to_ascii_lowercase();
            if !n.contains(patron) {
                continue;
            }
            if !(n.ends_with(".ttc") || n.ends_with(".otf") || n.ends_with(".ttf")) {
                continue;
            }
            if let Ok(datos) = std::fs::read(ruta) {
                return Some(datos);
            }
        }
    }
    None
}

/// En Windows y macOS las rutas exactas bastan, así que no hay nada que buscar.
#[cfg(not(all(unix, not(target_os = "macos"))))]
fn buscar_fuente_linux(_: &[&str]) -> Option<Vec<u8>> {
    None
}

/// Las fuentes de la interfaz: las de egui, con dos respaldos al final de la
/// familia proporcional, que es con la que se pinta casi todo.
///
/// - **Hack**, la monoespaciada que egui ya trae, pone los símbolos que les
///   faltan a Ubuntu-Light y a las de emoji: →, ▸, ●, ▲, ↑, ↓. Sin ella salían
///   como un cuadrado salvo que la fuente CJK del sistema los tuviera, y ▸ no
///   lo tiene casi ninguna. No ocupa nada: ya va dentro del ejecutable.
/// - Las **del sistema** que haya para el chino y el japonés, y para el coreano.
fn fuentes_de_la_app(del_sistema: Vec<Vec<u8>>) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .push("Hack".to_owned());
    // Los dibujos, primero de `emoji-icon-font`: los de NotoEmoji salen torcidos
    // y pequeños. Queda detrás para los que solo tiene ella.
    for v in fonts.families.values_mut() {
        let sitio = |v: &[String], n: &str| v.iter().position(|x| x == n);
        if let (Some(noto), Some(iconos)) = (sitio(v, "NotoEmoji-Regular"), sitio(v, "emoji-icon-font")) {
            v.swap(noto, iconos);
        }
    }
    for (i, data) in del_sistema.into_iter().enumerate() {
        let nombre = format!("sistema{i}");
        fonts.font_data.insert(nombre.clone(), egui::FontData::from_owned(data));
        // Como respaldo (al final): solo se usa para los glifos que falten
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push(nombre.clone());
        }
    }
    fonts
}

/// Carga las fuentes del sistema para el chino, el japonés y el coreano.
/// Sin esto, los títulos de Douyin/TikTok en chino se ven como cuadrados «□».
fn load_cjk_font(ctx: &egui::Context) {
    // De cada grupo, la primera que haya: rutas exactas (Windows y macOS
    // instalan siempre las mismas) y, en Linux, trozos del nombre por orden de
    // preferencia. Sans antes que Serif porque la interfaz es sans.
    const GRUPOS: [(&[&str], &[&str]); 2] = [
        (
            &[
                // Windows — .ttf primero por ser el formato más simple de parsear
                "C:/Windows/Fonts/simhei.ttf",
                "C:/Windows/Fonts/msyh.ttc",
                "C:/Windows/Fonts/simsun.ttc",
                "C:/Windows/Fonts/msgothic.ttc",
                // macOS
                "/System/Library/Fonts/PingFang.ttc",
                "/Library/Fonts/Arial Unicode.ttf",
            ],
            &["notosanscjk", "sourcehansans", "wqy-microhei", "wqy-zenhei", "notoserifcjk", "sourcehanserif"],
        ),
        // El coreano va aparte: en Windows y macOS las de arriba no lo traen, y
        // los nombres coreanos de eMule salían como «□□□».
        (
            &["C:/Windows/Fonts/malgun.ttf", "C:/Windows/Fonts/gulim.ttc", "/System/Library/Fonts/AppleSDGothicNeo.ttc"],
            &["nanumgothic.ttf", "notosanskr", "unbatang", "undotum", "baekmuk"],
        ),
    ];
    let v = GRUPOS
        .iter()
        .filter_map(|(rutas, nombres)| rutas.iter().find_map(|p| std::fs::read(p).ok()).or_else(|| buscar_fuente_linux(nombres)))
        .collect();
    // Siempre, haya fuentes o no: el respaldo de Hack no depende de ellas.
    ctx.set_fonts(fuentes_de_la_app(v));
}

/// Qué pinta detrás del panel principal.
///
/// `Imagen` es el valor por defecto **a propósito, y eso evita escribir código
/// de migración**: unos ajustes de la v1.7.0 no tienen este campo, así que
/// serde lo rellena con `Imagen`, y con su `bg_image` de siempre se comportan
/// exactamente igual que antes. Una instalación nueva también cae en `Imagen`,
/// pero con la ruta vacía, que es «sin fondo». `Ninguno` existe para apagarlo
/// sin perder la ruta elegida.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
enum ModoFondo {
    Ninguno,
    #[default]
    Imagen,
    Pase,
}

/// Extensiones que el pase acepta.
///
/// Del GIF solo se usa el primer fotograma: un fondo animado es otra función y
/// otra conversación sobre consumo, no un efecto secundario de esta.
const BG_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "gif"];

/// Tope de imágenes que el pase indexa.
///
/// Alguien apuntará a `C:\` sin querer. Diez mil rutas son unos cientos de
/// kilobytes y bastan para no repetir fondo en años; recorrer medio disco
/// entero no aportaría nada y dejaría la exploración colgada un minuto.
const BG_MAX_IMAGENES: usize = 10_000;

/// Número al azar, sin dependencias.
///
/// Los nanosegundos del reloj bastan y sobran aquí: entre una llamada y la
/// siguiente pasan minutos, así que no hay correlación posible. Añadir un
/// generador de verdad —o una dependencia— para elegir un fondo sería
/// desproporcionado. Es la misma solución que ya usa el sorteo de los GIF.
fn azar_usize() -> usize {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as usize ^ (d.as_secs() as usize).rotate_left(17))
        .unwrap_or(0)
}

fn es_imagen_de_fondo(p: &std::path::Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .is_some_and(|e| BG_EXTS.contains(&e.as_str()))
}

/// Recorre las carpetas elegidas y devuelve las imágenes encontradas.
///
/// Se ejecuta en un hilo aparte: una carpeta de red o un disco lento con miles
/// de archivos congelaría la interfaz si se recorriera dentro del frame.
///
/// El recorrido es iterativo, con su propia pila, y no sigue enlaces
/// simbólicos: un enlace que apunte a un antecesor haría girar a un recorrido
/// recursivo hasta agotar la memoria.
fn escanear_fondos(carpetas: &[String], recursivo: bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut pila: Vec<PathBuf> = carpetas
        .iter()
        .filter(|c| !c.trim().is_empty())
        .map(PathBuf::from)
        .collect();
    let mut vistas: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();

    while let Some(dir) = pila.pop() {
        if out.len() >= BG_MAX_IMAGENES {
            break;
        }
        // Canonicalizar antes de marcar: dos carpetas elegidas pueden solaparse
        // y sin esto se listarían las mismas imágenes dos veces.
        let clave = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if !vistas.insert(clave) {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entrada in rd.flatten() {
            let p = entrada.path();
            match entrada.file_type() {
                Ok(t) if t.is_dir() => {
                    if recursivo {
                        pila.push(p);
                    }
                }
                // El tope va en la guarda: el `while` de fuera ya corta entre
                // directorios, pero un solo directorio con veinte mil archivos
                // los metería todos antes de volver a comprobarlo.
                Ok(t) if t.is_file() && es_imagen_de_fondo(&p) && out.len() < BG_MAX_IMAGENES => {
                    out.push(p);
                }
                _ => {}
            }
        }
    }
    // Orden estable: el modo secuencial debe dar la misma vuelta en cada
    // arranque, y `read_dir` no garantiza ningún orden.
    out.sort();
    out
}

/// Carga una imagen de disco y la sube como textura de fondo.
///
/// Se reescala a 1920 px de ancho como máximo: un wallpaper 4K ocuparía ~33 MB
/// de memoria de vídeo sin ninguna ganancia visual al ir difuminado y a baja
/// opacidad detrás de la interfaz.
fn load_bg_source(path: &str) -> Option<image::DynamicImage> {
    let img = image::open(path).ok()?;
    Some(if img.width() > 1920 {
        img.resize(1920, u32::MAX, image::imageops::FilterType::Triangle)
    } else {
        img
    })
}

/// Genera la textura de fondo aplicando desenfoque gaussiano si procede.
///
/// Truco de rendimiento: un desenfoque fuerte **destruye el detalle fino**, así
/// que no tiene sentido calcularlo a 1920 px (sería lentísimo, O(n) por píxel).
/// Se reduce antes a 720 px y la GPU lo reescala con filtrado lineal: mismo
/// resultado visual, una fracción del coste.
fn make_bg_texture(ctx: &egui::Context, src: &image::DynamicImage, blur: f32) -> Option<Fondo> {
    let reducir = |ancho, sigma| {
        let small = src.resize(ancho, u32::MAX, image::imageops::FilterType::Triangle).to_rgba8();
        image::imageops::blur(&small, sigma)
    };
    let cargar = |rgba: image::RgbaImage| {
        let (w, h) = rgba.dimensions();
        (w > 0 && h > 0).then(|| {
            let color = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
            ctx.load_texture("bg_image", color, egui::TextureOptions::LINEAR)
        })
    };
    Some(Fondo {
        imagen: cargar(if blur > 0.1 { reducir(720, blur) } else { src.to_rgba8() })?,
        // Siempre muy desenfocada, sea como sea la de detrás.
        cristal: cargar(reducir(240, 5.0 + blur / 3.0))?,
    })
}

/// La imagen de fondo, y la misma muy desenfocada para verla tras un cristal.
struct Fondo {
    imagen: egui::TextureHandle,
    cristal: egui::TextureHandle,
}

/// Qué parte de una imagen se ve al cubrir `rect` **sin deformarla**.
///
/// Emula el `background-size: cover` de CSS: se recorta por el eje que sobra y
/// se centra, así una foto apaisada en una ventana alta no sale estirada.
fn uv_cubriendo(imagen: egui::Vec2, rect: egui::Rect) -> egui::Rect {
    let img_ar = imagen.x / imagen.y.max(1.0);
    let rect_ar = rect.width() / rect.height().max(1.0);
    let parte = if img_ar > rect_ar { egui::vec2(rect_ar / img_ar, 1.0) } else { egui::vec2(1.0, img_ar / rect_ar) };
    egui::Rect::from_center_size(egui::pos2(0.5, 0.5), parte)
}

/// De `uv`, que cubre `todo`, el trozo que cae en `parte`.
fn uv_de_un_trozo(uv: egui::Rect, todo: egui::Rect, parte: egui::Rect) -> egui::Rect {
    let p = |q: egui::Pos2| uv.lerp_inside((q - todo.min) / todo.size());
    egui::Rect::from_min_max(p(parte.min), p(parte.max))
}

/// Pinta la imagen de fondo cubriendo el rectángulo dado, sin deformarla.
fn paint_bg_image(ui: &egui::Ui, tex: &egui::TextureHandle, rect: egui::Rect, opacity: f32) {
    if opacity <= 0.001 || rect.width() < 1.0 || rect.height() < 1.0 {
        return;
    }
    let uv = uv_cubriendo(tex.size_vec2(), rect);

    // El tint blanco con alfa actúa como opacidad global de la imagen
    let tint = Color32::from_white_alpha((opacity.clamp(0.0, 1.0) * 255.0) as u8);
    ui.painter().image(tex.id(), rect, uv, tint);
}

/// Halos difuminados de fondo, al estilo de un desenfoque gaussiano.
///
/// egui no tiene desenfoque, así que se imita apilando círculos concéntricos
/// con muy poca opacidad cada uno: al acumularse dan una caída suave del
/// centro al borde, indistinguible de un degradado radial difuminado.
fn paint_bg_glow(ctx: &egui::Context, theme: Theme) {
    if !theme.has_glow() {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::background());
    let r = ctx.screen_rect();
    let accent = ACCENT();
    let cyan = CYAN();

    // (posición relativa, radio relativo al ancho, color)
    let blobs = [
        (egui::pos2(r.left() + r.width() * 0.18, r.top() + r.height() * 0.12), 0.42f32, accent),
        (egui::pos2(r.right() - r.width() * 0.08, r.bottom() - r.height() * 0.10), 0.38, cyan),
        (egui::pos2(r.center().x, r.bottom() + r.height() * 0.06), 0.30, accent),
    ];

    const STEPS: usize = 26;
    for (pos, rel, color) in blobs {
        let radius = r.width() * rel;
        for i in 0..STEPS {
            let t = i as f32 / STEPS as f32;
            // Capas de fuera hacia dentro; la opacidad se acumula en el centro
            painter.circle_filled(pos, radius * (1.0 - t), color.gamma_multiply(0.014));
        }
    }
}

fn apply_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();

    // Tipografía
    use egui::{FontFamily, FontId, TextStyle};
    style.text_styles = [
        (TextStyle::Heading, FontId::new(24.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(14.5, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(14.5, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(11.5, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
    ]
    .into();

    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(14.0, 7.0);
    style.spacing.slider_width = 180.0;
    style.animation_time = 0.18; // transiciones suaves en hover

    let mut v = egui::Visuals::dark();
    v.override_text_color = Some(TEXT());
    v.panel_fill = BG();
    v.window_fill = PANEL();
    v.window_rounding = Rounding::same(12.0);
    v.window_stroke = Stroke::new(1.0f32,CARD_HOVER());
    // Fondo de TextEdit / ProgressBar. Con el de la tarjeta, un campo vacío no
    // se veía: solo quedaba su rótulo.
    v.extreme_bg_color = CARD_HOVER();
    // Las filas alternas, del color del tema: con uno fijo salían verdosas en los
    // temas rosa y violeta.
    v.faint_bg_color = CARD().lerp_to_gamma(BG(), 0.5);
    v.selection.bg_fill = ACCENT().gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0f32,ACCENT());
    v.slider_trailing_fill = true;
    v.hyperlink_color = CYAN();

    let r = Rounding::same(8.0);
    v.widgets.noninteractive.rounding = r;
    v.widgets.noninteractive.bg_fill = CARD();
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0f32,TEXT());
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0f32,Color32::from_rgb(40, 45, 58));

    v.widgets.inactive.rounding = r;
    // Relleno de botones. Con el color de la tarjeta, dentro de una no se veían:
    // «Pegar» o «Archivo…» parecían texto suelto.
    v.widgets.inactive.weak_bg_fill = aclara(CARD_HOVER(), 0.03);
    // Casillas y círculos sin marcar. Con el color de la tarjeta no se veían,
    // y parecía que solo existía la opción marcada.
    v.widgets.inactive.bg_fill = MUTED().gamma_multiply(0.45);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0f32,TEXT());
    v.widgets.inactive.bg_stroke = Stroke::NONE;

    v.widgets.hovered.rounding = r;
    v.widgets.hovered.weak_bg_fill = aclara(CARD_HOVER(), 0.1);
    v.widgets.hovered.bg_fill = CARD_HOVER();
    v.widgets.hovered.fg_stroke = Stroke::new(1.2f32,Color32::WHITE);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0f32,ACCENT().gamma_multiply(0.6));
    v.widgets.hovered.expansion = 1.6; // el botón "crece" al pasar el ratón

    v.widgets.active.rounding = r;
    v.widgets.active.weak_bg_fill = ACCENT().gamma_multiply(0.5);
    v.widgets.active.bg_fill = ACCENT().gamma_multiply(0.5);
    v.widgets.active.fg_stroke = Stroke::new(1.2f32,Color32::WHITE);

    v.widgets.open.rounding = r;
    v.widgets.open.weak_bg_fill = CARD_HOVER();
    v.widgets.open.bg_fill = CARD_HOVER();

    style.visuals = v;
    ctx.set_style(style);
}

// ============================= Componentes UI =============================

/// Una casilla de texto de una línea. Con `add_sized` egui dejaba lo escrito
/// pegado al borde de arriba; el ejemplo en gris no hace caso de
/// `vertical_align`, y por eso el margen es lo que falta hasta los 30 de alto.
fn campo(texto: &mut dyn egui::TextBuffer) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(texto).vertical_align(egui::Align::Center).margin(Margin::symmetric(8.0, 6.0))
}

/// Una fila con cosas de distinto alto (rótulo, casilla, botón, desplegable),
/// todas centradas. En un `horizontal` normal cada una más alta que la anterior
/// quedaba más abajo, en escalera.
fn fila<R>(ui: &mut egui::Ui, dentro: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = ALTO_FILA;
        ui.horizontal(dentro).inner
    })
    .inner
}

/// Un botón que abre un menú, del alto de los `small_button` de al lado.
fn menu_bajo(ui: &mut egui::Ui, texto: &str, dentro: impl FnOnce(&mut egui::Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().button_padding.y = 0.0;
        ui.menu_button(texto, dentro);
    });
}

/// Lo que mide un botón normal con la letra de la interfaz.
const ALTO_FILA: f32 = 31.0;

/// Ancho para la columna que se lleva el resto de una tabla, dadas las `otras`.
///
/// `Column::remainder` crece pero no encoge: un nombre cortado ocupa justo el
/// ancho que había, y ese es el mínimo que egui guarda para la vez siguiente.
/// Al estrechar la ventana, los botones de cada fila se quedaban fuera.
fn lo_que_queda(ui: &egui::Ui, otras: &[f32], minimo: f32) -> f32 {
    let huecos = ui.spacing().item_spacing.x * otras.len() as f32 + ui.spacing().scroll.allocated_width();
    (ui.available_width() - otras.iter().sum::<f32>() - huecos).floor().max(minimo)
}

/// El mismo color, con algo de blanco.
fn aclara(c: Color32, parte: f32) -> Color32 {
    let v = |x: u8| (f32::from(x) + (255.0 - f32::from(x)) * parte) as u8;
    Color32::from_rgb(v(c.r()), v(c.g()), v(c.b()))
}

/// El ejemplo de dentro de un campo vacío, en gris: con el color normal
/// parecía que ya había algo escrito.
fn pista_gris(texto: impl Into<String>) -> RichText {
    RichText::new(texto).color(MUTED())
}

impl App {
    /// Un cristal esmerilado, para los listados: deja ver la imagen de fondo que tiene detrás,
    /// desenfocada y oscurecida lo justo para que las letras se lean con
    /// cualquier foto. Sin imagen de fondo, una tarjeta normal.
    ///
    /// egui no sabe desenfocar lo ya pintado. Se pinta de nuevo el trozo que
    /// cae detrás, de una copia desenfocada al cargarla: no cuesta nada más.
    fn cristal(&mut self, ui: &mut egui::Ui, margen: Margin, dentro: impl FnOnce(&mut Self, &mut egui::Ui)) {
        let op = self.settings.bg_opacity;
        let r = Rounding::same(12.0);
        let marco = egui::Frame::none().rounding(r).inner_margin(margen);
        if !self.hay_fondo() {
            marco.fill(CARD()).stroke(Stroke::new(1.0f32, CARD_HOVER())).show(ui, |ui| dentro(self, ui));
            return;
        }
        // El tamaño no se sabe hasta tener lo de dentro, que va encima.
        let detras = ui.painter().add(egui::Shape::Noop);
        let rect = marco
            .show(ui, |ui| {
                let v = ui.visuals_mut();
                v.faint_bg_color = Color32::from_black_alpha(48);
                v.widgets.inactive.weak_bg_fill = Color32::from_rgba_premultiplied(30, 32, 36, 30);
                let antes = EN_CRISTAL.replace(true);
                dentro(self, ui);
                EN_CRISTAL.set(antes);
            })
            .response
            .rect;
        let mut v = vec![egui::Shape::rect_filled(rect, r, BG())];
        for (fondo, parte) in [(&self.bg_saliente, 1.0 - self.bg_mezcla), (&self.bg_texture, self.bg_mezcla)] {
            let Some(f) = fondo else { continue };
            let tinte = Color32::from_white_alpha(((op * parte).clamp(0.0, 1.0) * 255.0) as u8);
            let mut s = egui::epaint::RectShape::filled(rect, r, tinte);
            s.fill_texture_id = f.cristal.id();
            s.uv = uv_de_un_trozo(uv_cubriendo(f.cristal.size_vec2(), self.bg_rect), self.bg_rect, rect);
            v.push(s.into());
        }
        v.push(egui::Shape::rect_filled(rect, r, CARD().gamma_multiply(0.76)));
        v.push(egui::Shape::rect_stroke(rect.shrink(0.5), r, Stroke::new(1.0f32, Color32::from_white_alpha(38))));
        ui.painter().set(detras, egui::Shape::Vec(v));
    }

    fn hay_fondo(&self) -> bool {
        self.settings.bg_modo != ModoFondo::Ninguno && self.bg_texture.is_some() && self.settings.bg_opacity > 0.001
    }

    /// El título de una pestaña y la línea que la explica.
    fn titulo(&mut self, ui: &mut egui::Ui, titulo: &str, explica: RichText) {
        self.cristal_si_hay_fondo(ui, |_, ui| pinta_titulo(ui, titulo, explica));
    }

    /// Lo que se dice cuando una lista está vacía, centrado.
    fn mensaje_vacio(&mut self, ui: &mut egui::Ui, icono: &str, texto: &str) {
        // Del ancho del texto: centrado, el recuadro se iría hasta los bordes.
        let ancho = ui.fonts(|f| f.layout(texto.to_string(), egui::FontId::proportional(15.0), MUTED(), 860.0).size().x);
        ui.vertical_centered(|ui| {
            self.cristal_si_hay_fondo(ui, |_, ui| {
                ui.set_max_width((ancho + 4.0).min(ui.available_width()));
                ui.label(RichText::new(icono).size(42.0));
                ui.add_space(6.0);
                ui.label(RichText::new(texto).size(15.0).color(MUTED()));
            });
        });
    }

    /// Un aviso de una línea que va suelto, fuera de toda tarjeta.
    fn aviso_suelto(&mut self, ui: &mut egui::Ui, dentro: impl FnOnce(&mut Self, &mut egui::Ui)) {
        self.cristal_si_hay_fondo(ui, |app, ui| {
            ui.horizontal_wrapped(|ui| dentro(app, ui));
        });
    }

    /// Un panel que se despliega. Cerrado, el cristal es solo el de su título;
    /// abierto, crece hasta cubrir las opciones, que van en letra pequeña y gris
    /// y sobre una foto no se leían.
    fn plegable(&mut self, ui: &mut egui::Ui, id: &str, titulo: &str, dentro: impl FnOnce(&mut Self, &mut egui::Ui)) {
        self.cristal_si_hay_fondo(ui, |app, ui| {
            egui::CollapsingHeader::new(RichText::new(titulo).size(12.5).color(MUTED())).id_source(id).show(ui, |ui| dentro(app, ui));
        });
    }

    /// Para un título suelto: cristal del tamaño del texto con imagen de fondo,
    /// y sin ella el texto tal cual, sin tarjeta.
    fn cristal_si_hay_fondo(&mut self, ui: &mut egui::Ui, dentro: impl FnOnce(&mut Self, &mut egui::Ui)) {
        if self.hay_fondo() {
            self.cristal(ui, Margin::symmetric(16.0, 10.0), |app, ui| {
                // Una explicación larga baja de línea en vez de tapar la foto
                // de lado a lado.
                ui.set_max_width(ui.available_width().min(900.0));
                dentro(app, ui);
            });
        } else {
            dentro(self, ui);
        }
    }
}

fn pinta_titulo(ui: &mut egui::Ui, titulo: &str, explica: RichText) {
    ui.label(RichText::new(titulo).size(24.0).strong().color(Color32::WHITE));
    if !explica.is_empty() {
        ui.add_space(4.0);
        ui.label(explica.color(MUTED()));
    }
}

/// Columnas y ancho de cada miniatura para llenar `ancho` de lado a lado.
fn rejilla_booru(ancho: f32) -> (usize, f32) {
    const IDEAL: f32 = 200.0;
    const APARTE: f32 = 22.0; // los dos márgenes de la ficha y el hueco entre fichas
    let cols = (((ancho + 10.0) / (IDEAL + APARTE)).floor() as usize).max(1);
    (cols, ((ancho + 10.0) / cols as f32 - APARTE).floor().max(60.0))
}

/// Alto de la rejilla para que ella y el botón de añadir quepan justos en la
/// ventana. En una ventana baja manda el mínimo, y la página se desplaza.
fn alto_rejilla_booru(ventana: f32, gastado: f32) -> f32 {
    const BOTON: f32 = 56.0; // el botón, su separación y un respiro
    (ventana - gastado - BOTON).max(340.0)
}

fn card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(CARD())
        .rounding(Rounding::same(12.0))
        .inner_margin(Margin::symmetric(16.0, 12.0))
}

fn stat_card(ui: &mut egui::Ui, ancho: f32, value: String, label: &str, color: Color32) {
    card_frame().show(ui, |ui| {
        ui.set_width(ancho - 32.0);
        ui.vertical(|ui| {
            ui.label(RichText::new(value).size(22.0).strong().color(color));
            ui.label(RichText::new(label).size(11.5).color(MUTED()));
        });
    });
}

/// Efecto "gloss" animado: brillo superior + halo de acento al pasar el ratón
fn gloss_paint(ui: &egui::Ui, resp: &egui::Response) {
    let t = ui.ctx().animate_bool(resp.id.with("gloss"), resp.hovered());
    if t <= 0.0 {
        return;
    }
    let rect = resp.rect;
    let mut top = rect;
    top.set_height(rect.height() * 0.5);
    let top_round = Rounding {
        nw: 8.0,
        ne: 8.0,
        sw: 0.0,
        se: 0.0,
    };
    let painter = ui.painter();
    // `from_white_alpha(26)` no es un 10 % de blanco sino mucho más, y con él no
    // se leía la mitad de arriba del texto.
    let luz = (20.0 * t) as u8;
    painter.rect_filled(top, top_round, Color32::from_rgba_premultiplied(luz, luz, luz, luz));
    painter.rect_stroke(
        rect,
        Rounding::same(8.0),
        Stroke::new(1.0f32, ACCENT().gamma_multiply(0.55 * t)),
    );
}

fn primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let resp = ui.add(
        egui::Button::new(RichText::new(text).color(Color32::WHITE).strong())
            .fill(ACCENT())
            .rounding(Rounding::same(8.0)),
    );
    gloss_paint(ui, &resp);
    resp
}

/// Botón secundario con el mismo efecto gloss en hover
fn soft_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let resp = ui.button(text);
    gloss_paint(ui, &resp);
    resp
}

fn status_pill(ui: &mut egui::Ui, status: &Status, lang: Lang, engine: Engine) -> egui::Response {
    // Pintada de una pieza: un `Frame` dentro de una celda de la tabla se estira
    // al alto de la fila.
    let color = status.color();
    let galley = ui.painter().layout_no_wrap(status.label(lang, engine), egui::FontId::proportional(12.0), color);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + egui::vec2(20.0, 6.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, Rounding::same(20.0), color.gamma_multiply(0.15));
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
    resp
}

/// Un indicador de estado de la barra lateral: un punto y su texto.
///
/// El punto se pinta, no se escribe: «●» solo lo tiene Hack, que lo dibuja
/// pequeño, y cada fuente CJK del sistema lo hace de un tamaño distinto, así
/// que salía distinto en cada ordenador. `lleno: false` es un aro, para lo que
/// está apagado.
///
/// Es UN solo widget a propósito: dentro de un `horizontal_wrapped`, un
/// `ui.horizontal` anidado no salta de línea como una pieza, y el último motor
/// de la fila quedaba fuera del panel, invisible.
fn indicador(ui: &mut egui::Ui, texto: &str, color: Color32, lleno: bool) -> egui::Response {
    const PUNTO: f32 = 8.0;
    const HUECO: f32 = 5.0;
    let galley = ui.painter().layout_no_wrap(texto.to_owned(), egui::FontId::proportional(11.5), color);
    let tam = egui::vec2(PUNTO + HUECO + galley.size().x, galley.size().y.max(PUNTO));
    let (rect, resp) = ui.allocate_exact_size(tam, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let centro = egui::pos2(rect.left() + PUNTO / 2.0, rect.center().y);
        if lleno {
            ui.painter().circle_filled(centro, 4.0, color);
        } else {
            ui.painter().circle_stroke(centro, 3.5, egui::Stroke::new(1.2f32, color));
        }
        let texto_en = egui::pos2(rect.left() + PUNTO + HUECO, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(texto_en, galley, color);
    }
    resp
}

fn nav_item(ui: &mut egui::Ui, selected: bool, icon: &str, label: &str, badge: usize) -> bool {
    let text = if badge > 999 {
        // Con cuatro cifras no cabía en una línea y descolocaba el menú.
        format!("{icon}   {label} ·{badge}")
    } else if badge > 0 {
        format!("{icon}   {label}   ·{badge}")
    } else {
        format!("{icon}   {label}")
    };
    let rt = if selected {
        RichText::new(text).color(Color32::WHITE).strong()
    } else {
        RichText::new(text).color(MUTED())
    };
    let btn = egui::Button::new(rt)
        .wrap_mode(egui::TextWrapMode::Truncate)
        .fill(if selected { ACCENT().gamma_multiply(0.25) } else { Color32::TRANSPARENT })
        .rounding(Rounding::same(8.0))
        .min_size(egui::vec2(176.0, ui.spacing().interact_size.y));
    let resp = ui.add(btn);
    gloss_paint(ui, &resp);
    resp.clicked()
}

// ============================= UI principal =============================

impl eframe::App for App {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, &self.llavero.para_disco(&self.settings));
        self.llevar_al_llavero();
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.cerrar_cola();
        self.emule.cerrar();
        self.cerrar_torrents();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.trabajar(ctx);
        // Halos difuminados de fondo (solo en los temas que los usan)
        paint_bg_glow(ctx, self.settings.theme);

        // Cargar la imagen de fondo cuando cambie la ruta elegida.
        //
        // Solo en el modo de imagen fija: en el pase, `bg_loaded_from` lleva la
        // imagen que toca ahora, y compararla con `bg_image` haría que cada
        // frame intentase volver a la fija y peleara con el pase.
        if self.settings.bg_modo == ModoFondo::Imagen
            && self.bg_loaded_from != self.settings.bg_image
        {
            self.bg_loaded_from = self.settings.bg_image.clone();
            self.bg_source = if self.settings.bg_image.trim().is_empty() {
                None
            } else {
                load_bg_source(&self.settings.bg_image)
            };
            self.bg_dirty = true;
        }
        // Regenerar la textura solo cuando hace falta (cambio de imagen o de
        // desenfoque al soltar el deslizador), nunca en cada frame.
        if self.bg_dirty {
            self.bg_dirty = false;
            self.bg_texture = self
                .bg_source
                .as_ref()
                .and_then(|s| make_bg_texture(ctx, s, self.settings.bg_blur));
        }

        // ---- Pase de diapositivas ----
        if self.settings.bg_modo == ModoFondo::Pase {
            // Reindexar solo si cambiaron las carpetas o el recursivo.
            if self.bg_firma != self.bg_firma_actual() && !self.bg_escaneando {
                self.explorar_fondos();
            }
            // Primera imagen: en cuanto haya lista y no haya nada puesto.
            if self.bg_cambio.is_none() && !self.bg_lista.is_empty() {
                self.bg_indice = if self.settings.bg_aleatorio {
                    azar_usize() % self.bg_lista.len()
                } else {
                    0
                };
                let ruta = self.bg_lista[self.bg_indice].to_string_lossy().into_owned();
                self.bg_source = load_bg_source(&ruta);
                self.bg_loaded_from = ruta;
                self.bg_dirty = true;
                self.bg_mezcla = 1.0;
                self.programar_fondo();
            }
            // ¿Toca cambiar?
            if self.bg_cambio.is_some_and(|t| Instant::now() >= t) {
                self.avanzar_fondo(ctx);
            }
            // Avance del fundido. Solo aquí se pide repintado continuo: fuera
            // del fundido la aplicación vuelve a estar quieta, que es lo que
            // debe hacer un gestor de descargas.
            if self.bg_mezcla < 1.0 {
                let dt = ctx.input(|i| i.stable_dt).min(0.1);
                self.bg_mezcla =
                    (self.bg_mezcla + dt / self.settings.bg_fundido.max(0.05)).min(1.0);
                if self.bg_mezcla >= 1.0 {
                    self.bg_saliente = None; // liberar la textura que sale
                }
                ctx.request_repaint();
            } else if let Some(t) = self.bg_cambio {
                // LA PIEZA CLAVE. egui repinta por eventos, no en bucle: sin
                // esto el fondo solo cambiaría cuando movieras el ratón, que es
                // peor que no cambiarlo. Se pide un despertar programado.
                ctx.request_repaint_after(t.saturating_duration_since(Instant::now()));
            }
        } else if self.bg_saliente.is_some() {
            // Al salir del modo pase no debe quedarse un fundido a medias.
            self.bg_saliente = None;
            self.bg_mezcla = 1.0;
        }
        // Antes de pintar: el delta inyectado debe llegar al área de scroll
        self.handle_autoscroll(ctx);

        // Drag & drop de TXT/JSON
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        for p in dropped {
            self.import_path(&p);
        }

        let n_active = self.rows.iter().filter(|r| r.status.is_active()).count();
        let n_queue = self
            .rows
            .iter()
            .filter(|r| matches!(r.status, Status::Queued | Status::Paused))
            .count();
        let n_done = self.rows.iter().filter(|r| r.status == Status::Done).count();
        let n_failed = self
            .rows
            .iter()
            .filter(|r| matches!(r.status, Status::Error(_)))
            .count();
        let global_speed: f64 = self.rows.iter().map(|r| r.speed).sum();

        // ---------------- Sidebar ----------------
        egui::SidePanel::left("sidebar")
            .exact_width(208.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(PANEL())
                    .inner_margin(Margin::symmetric(16.0, 18.0)),
            )
            .show(ctx, |ui| {
                let lang = self.settings.lang;

                // ESTADO ABAJO, CON SU SITIO RESERVADO. Antes se pintaba de abajo
                // arriba encima de lo que hubiera, y desde la pestaña Kemono la
                // navegación ya no cabía a 700 px de alto —el tamaño con el que
                // arranca la ventana—: «Ajustes» quedaba debajo de «sin
                // cookies». Un panel inferior reserva su alto, y la navegación
                // se desplaza si aun así no cabe (la ventana admite 520 px).
                egui::TopBottomPanel::bottom("sidebar_estado")
                    .frame(egui::Frame::none().inner_margin(Margin { top: 10.0, ..Default::default() }))
                    .show_separator_line(false)
                    .resizable(false)
                    .show_inside(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        // Los motores, juntos en vez de uno por línea: verde si
                        // está, ámbar si falta, y el porqué al pasar el ratón.
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            let motor = |ui: &mut egui::Ui, nombre: &str, color: Color32, tip: &str| {
                                indicador(ui, nombre, color, true).on_hover_ui(|ui| {
                                    ui.set_max_width(360.0);
                                    ui.label(tip);
                                });
                            };
                            match self.ytdlp_ok {
                                Some(true) => motor(ui, "yt-dlp", GREEN(), t(lang, "side.ytdlp_active")),
                                Some(false) => motor(ui, "yt-dlp", AMBER(), t(lang, "side.ytdlp_tip")),
                                None => motor(ui, "yt-dlp…", MUTED(), "yt-dlp"),
                            }
                            if self.galdl_cmd.is_some() {
                                motor(ui, "gallery-dl", GREEN(), t(lang, "side.galdl_active"));
                            } else {
                                motor(ui, "gallery-dl", AMBER(), t(lang, "side.galdl_tip"));
                            }
                            if self.ffmpeg_cmd.is_some() {
                                motor(ui, "ffmpeg", GREEN(), t(lang, "side.ffmpeg_active"));
                            } else {
                                motor(ui, "ffmpeg", AMBER(), t(lang, "side.ffmpeg_tip"));
                            }
                            // MEGA no necesita binario auxiliar: va compilado dentro.
                            motor(ui, "MEGA", GREEN(), t(lang, "set.mega"));
                            // cyberdrop-dl es opcional: solo se anuncia si está presente
                            if self.cyberdrop_cmd.is_some() {
                                motor(ui, "cyberdrop-dl", GREEN(), t(lang, "side.cyberdrop_active"));
                            }
                        });
                        if self.settings.clipboard_watch {
                            indicador(ui, t(lang, "side.grabber_active"), CYAN(), true);
                        }
                        // Estado real de las cookies: la app las desactiva sola si
                        // resultan ilegibles, y sin este aviso no había forma de
                        // saber que se estaba descargando sin sesión.
                        if !cookie_args(&self.settings).is_empty() {
                            indicador(ui, t(lang, "side.cookies_on"), GREEN(), true);
                        } else {
                            indicador(ui, t(lang, "side.cookies_off"), MUTED(), false)
                                .on_hover_ui(|ui| {
                                    // Sin `set_max_width` el tooltip sale en una
                                    // columna de una palabra, igual que el toast.
                                    ui.set_max_width(420.0);
                                    ui.label(t(lang, "side.cookies_off_tip"));
                                });
                        }
                        ui.add_space(6.0);
                        ui.label(RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).size(11.0).color(MUTED()));
                        self.novedad_ui(ui);
                        ui.label(RichText::new("By Eric V. Gramunt").size(11.5).color(MUTED()));
                    });

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            self.logo.pintar(ui, self.settings.theme.into(), 44.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.label(RichText::new("Todo").size(16.0).strong().color(Color32::WHITE));
                                ui.label(RichText::new("Downloader").size(16.0).strong().color(CYAN()));
                            });
                        });
                        ui.add_space(12.0);

                        // Las 13 entradas se aprietan antes que esconder Ajustes.
                        let paso = ((ui.available_height() - 14.0) / 13.0).clamp(22.0, 42.0);
                        ui.spacing_mut().interact_size.y = (paso - 1.0).min(34.0);
                        ui.spacing_mut().button_padding.y = 2.0;
                        ui.spacing_mut().item_spacing.y = paso - ui.spacing().interact_size.y;
                        if nav_item(ui, self.view == View::Downloads, "📥", t(lang, "nav.downloads"), n_queue + n_active) {
                            self.view = View::Downloads;
                        }
                        if nav_item(ui, self.view == View::Profile, "🔍", t(lang, "nav.profile"), self.profile_entries.len()) {
                            self.view = View::Profile;
                        }
                        if nav_item(ui, self.view == View::Capture, "📡", t(lang, "nav.capture"), 0) {
                            self.view = View::Capture;
                        }
                        if nav_item(ui, self.view == View::Artistas, "🎨", t(lang, "nav.artists"), self.art_lista.len()) {
                            self.view = View::Artistas;
                        }
                        if nav_item(ui, self.view == View::Booru, "🖼", t(lang, "nav.booru"), self.booru_posts.len()) {
                            self.view = View::Booru;
                        }
                        if nav_item(ui, self.view == View::Kemono, "🗁", t(lang, "nav.kemono"), self.kemono_resultados.len()) {
                            self.view = View::Kemono;
                        }
                        if nav_item(ui, self.view == View::Torrents, "🌀", t(lang, "nav.torrents"), self.torrents.len()) {
                            self.view = View::Torrents;
                        }
                        if nav_item(ui, self.view == View::Emule, "🐴", "eMule", self.emule.bajando()) {
                            self.view = View::Emule;
                        }
                        if nav_item(ui, self.view == View::Disco, "💾", t(lang, "nav.disk"), 0) {
                            self.view = View::Disco;
                        }
                        if nav_item(ui, self.view == View::Done, "✅", t(lang, "nav.completed"), n_done) {
                            self.view = View::Done;
                        }
                        if nav_item(ui, self.view == View::Failed, "⚠", t(lang, "nav.errors"), n_failed) {
                            self.view = View::Failed;
                        }
                        ui.add_space(8.0);
                        if nav_item(ui, self.view == View::Settings, "⚙", t(lang, "nav.settings"), 0) {
                            self.view = View::Settings;
                        }
                        // Justo debajo de Ajustes, con el corazón para que destaque
                        if nav_item(ui, self.view == View::Support, "❤", t(lang, "nav.tip"), 0) {
                            if self.view != View::Support {
                                self.tip_reload = true; // otro GIF en cada visita
                            }
                            self.view = View::Support;
                        }
                    });
            });

        // ---------------- Panel central ----------------
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG())
                    .inner_margin(Margin::symmetric(22.0, 18.0)),
            )
            .show(ctx, |ui| {
                // Fondo personalizado: se pinta lo primero, así queda DETRÁS de
                // todo el contenido. Solo aquí; la barra lateral sigue sólida
                // para que el menú se lea siempre.
                if self.settings.bg_modo != ModoFondo::Ninguno {
                    let full = ui.max_rect().expand2(egui::vec2(22.0, 18.0)); // compensa el margen
                    self.bg_rect = full;
                    let op = self.settings.bg_opacity;
                    // Durante un fundido se pintan las dos, con la opacidad
                    // repartida. La suma se mantiene constante, así que el
                    // fondo no parpadea a mitad de transición.
                    if let Some(sal) = &self.bg_saliente {
                        paint_bg_image(ui, &sal.imagen, full, op * (1.0 - self.bg_mezcla));
                    }
                    if let Some(tex) = &self.bg_texture {
                        paint_bg_image(ui, &tex.imagen, full, op * self.bg_mezcla);
                    }
                }

                match self.view {
                    // Vistas de formulario: con scroll vertical para que nada quede tapado
                    View::Settings => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.settings_ui(ui));
                    }
                    View::Profile => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.profile_ui(ui));
                    }
                    View::Capture => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.capture_ui(ui));
                    }
                    View::Artistas => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.artistas_ui(ui));
                    }
                    View::Booru => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .id_source("booru_scroll")
                            .show(ui, |ui| self.booru_ui(ui));
                    }
                    View::Kemono => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .id_source("kemono_scroll")
                            .show(ui, |ui| self.kemono_ui(ui));
                    }
                    View::Support => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .id_source("support_scroll")
                            .show(ui, |ui| self.support_ui(ui));
                    }
                    View::Emule => self.emule_ui(ui),
                    View::Disco => {
                        // Con una imagen de fondo, sobre un cristal como los demás:
                        // el título y la lista iban directos sobre la foto.
                        let mut disco = std::mem::take(&mut self.disco);
                        let mut aviso = None;
                        if self.hay_fondo() {
                            self.cristal(ui, Margin::symmetric(16.0, 10.0), |_, ui| aviso = disco.ui(ui));
                        } else {
                            aviso = disco.ui(ui);
                        }
                        self.disco = disco;
                        if let Some(t) = aviso {
                            self.toast(t);
                        }
                    }
                    View::Torrents => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.torrents_ui(ui));
                    }
                    _ => self.queue_ui(ui, n_active, n_done, n_failed, global_speed),
                }

                // Toast
                if let Some(until) = self.toast_until {
                    if Instant::now() < until {
                        egui::Area::new(egui::Id::new("toast"))
                            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -18.0])
                            .show(ctx, |ui| {
                                egui::Frame::none()
                                    .fill(CARD_HOVER())
                                    .rounding(Rounding::same(10.0))
                                    .inner_margin(Margin::symmetric(16.0, 9.0))
                                    .stroke(Stroke::new(1.0f32,ACCENT().gamma_multiply(0.5)))
                                    .show(ui, |ui| {
                                        // Un `Area` no hereda ancho de nadie, así
                                        // que sin esto egui estruja el texto a la
                                        // anchura mínima y un aviso largo sale en
                                        // una columna de una palabra por línea.
                                        ui.set_max_width(480.0);
                                        ui.label(RichText::new(&self.toast).color(TEXT()));
                                    });
                            });
                    }
                }
            });

        self.ventana_anadir(ctx);

        if self.rows.iter().any(|r| r.status.is_active()) {
            ctx.request_repaint_after(Duration::from_millis(150));
        } else {
            ctx.request_repaint_after(Duration::from_millis(600));
        }
    }
}

impl App {
    // ---------------- Vista de cola ----------------

    fn queue_ui(&mut self, ui: &mut egui::Ui, n_active: usize, n_done: usize, n_failed: usize, global_speed: f64) {
        // Tarjetas de estadísticas
        let lg = self.settings.lang;
        // Las cinco caben siempre: en la ventana más estrecha la última se salía.
        let ancho = ((ui.available_width() - 40.0) / 5.0).floor().min(152.0);
        ui.horizontal(|ui| {
            stat_card(ui, ancho, format!("{}", self.rows.len()), t(lg, "stat.total"), Color32::WHITE);
            stat_card(ui, ancho, format!("{n_active}"), t(lg, "stat.active"), CYAN());
            stat_card(ui, ancho, format!("{n_done}"), t(lg, "stat.completed"), GREEN());
            stat_card(ui, ancho, format!("{n_failed}"), t(lg, "stat.errors"), if n_failed > 0 { RED() } else { MUTED() });
            stat_card(
                ui,
                ancho,
                if global_speed > 0.0 { format!("{}/s", fmt_size(global_speed)) } else { "—".into() },
                t(lg, "stat.speed"),
                ACCENT(),
            );
        });
        // Aviso de sesión. Solo aparece cuando REALMENTE viene a cuento: hay un
        // fallo que parece de autenticación y, además, no se están mandando
        // cookies. Un aviso permanente se ignora; este señala la causa justo
        // cuando el usuario está mirando el error.
        let sin_cookies = cookie_args(&self.settings).is_empty();
        let fallo_de_sesion = sin_cookies
            && self.rows.iter().any(|r| match &r.status {
                Status::Error(e) => needs_auth_error(e),
                _ => false,
            });
        if fallo_de_sesion {
            ui.add_space(10.0);
            egui::Frame::none()
                .fill(CARD())
                .rounding(Rounding::same(8.0))
                .inner_margin(Margin::symmetric(12.0, 8.0))
                .stroke(Stroke::new(1.0f32, AMBER().gamma_multiply(0.6)))
                .show(ui, |ui| {
                    ui.set_max_width(ui.available_width());
                    ui.label(RichText::new(t(lg, "queue.no_session")).size(11.5).color(AMBER()));
                });
        }
        ui.add_space(14.0);

        // Barra de acciones
        let lang = self.settings.lang;
        fila(ui, |ui| {
            // En una ventana estrecha se aprietan los botones para que quepa
            // también la búsqueda, que si no caía encima de «Importar».
            if ui.available_width() < 900.0 {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.spacing_mut().button_padding.x = 9.0;
            }
            match self.view {
                View::Downloads => {
                    if primary_button(ui, t(lang, "btn.start_all")).clicked() {
                        self.start_all();
                    }
                    if soft_button(ui, t(lang, "btn.pause_all")).clicked() {
                        self.pause_all();
                    }
                    if soft_button(ui, t(lang, "btn.add_links")).clicked() {
                        self.abrir_anadir();
                    }
                    if soft_button(ui, t(lang, "btn.clear_all")).clicked() {
                        let n = self.rows.len();
                        self.rows.retain(|r| r.status.is_active());
                        let removed = n - self.rows.len();
                        if removed > 0 {
                            self.toast(i18n::cleared(lang, removed));
                        }
                    }
                    if soft_button(ui, t(lang, "btn.import")).clicked() {
                        if let Some(p) = rfd::FileDialog::new()
                            .add_filter(msg_lang("Exportación de TikTok", "TikTok export"), &["txt", "json"])
                            .pick_file()
                        {
                            self.import_path(&p);
                        }
                    }
                }
                View::Done => {
                    if soft_button(ui, t(lang, "btn.clean_completed")).clicked() {
                        self.clear_done();
                    }
                    if soft_button(ui, t(lang, "btn.open_dest")).clicked() {
                        let _ = open::that(&self.settings.dest);
                    }
                }
                View::Failed => {
                    if primary_button(ui, t(lang, "btn.retry_all")).clicked() {
                        self.retry_failed();
                    }
                }
                View::Settings | View::Profile | View::Capture | View::Torrents | View::Booru
                | View::Kemono | View::Artistas | View::Support | View::Emule | View::Disco => {}
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Suelta sobre la foto, la casilla necesita borde y letra clara.
                let mut pista = pista_gris(t(lang, "btn.search_hint"));
                if self.hay_fondo() {
                    ui.visuals_mut().extreme_bg_color = CARD();
                    ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.0f32, Color32::from_white_alpha(70));
                    pista = pista.color(TEXT());
                }
                ui.add_sized([ui.available_width().min(200.0), 30.0], campo(&mut self.search).hint_text(pista));
            });
        });
        ui.add_space(12.0);

        if !self.cola_aviso.is_empty() {
            self.aviso_suelto(ui, |app, ui| {
                ui.label(RichText::new(&app.cola_aviso).size(12.0).color(AMBER()));
                if app.cola.is_some() && ui.small_button("✖").clicked() {
                    app.cola_aviso.clear();
                }
            });
            ui.add_space(8.0);
        }

        if self.view == View::Downloads {
            self.avisos_de_cola(ui);
        }

        if let (Some(h), true) = (mega::cupo_hasta(), self.rows.iter().any(|r| matches!(r.status, Status::Cupo(_)))) {
            self.aviso_suelto(ui, |_, ui| {
                ui.label(RichText::new(i18n::cupo_aviso(lang, h.saturating_sub(mega::ahora()))).size(12.0).color(AMBER()));
                if ui.small_button(msg_lang("Reintentar ya", "Retry now")).clicked() {
                    mega::olvidar_cupo();
                }
            });
            ui.add_space(8.0);
        }

        // Filtrado
        let search = self.search.to_lowercase();
        let view = self.view;
        let visible: Vec<usize> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| match view {
                View::Downloads => r.status != Status::Done && !matches!(r.status, Status::Error(_)),
                View::Done => r.status == Status::Done,
                View::Failed => matches!(r.status, Status::Error(_)),
                View::Settings | View::Profile | View::Capture | View::Torrents | View::Booru
                | View::Kemono | View::Artistas | View::Support | View::Emule | View::Disco => false,
            })
            .filter(|(_, r)| {
                search.is_empty()
                    || r.filename.to_lowercase().contains(&search)
                    || r.titulo.to_lowercase().contains(&search)
                    || r.author.to_lowercase().contains(&search)
            })
            .map(|(i, _)| i)
            .collect();

        if visible.is_empty() {
            let (icon, msg) = match view {
                View::Done => ("✅", t(lang, "empty.done")),
                View::Failed => ("🎉", t(lang, "empty.failed")),
                _ => ("⬇", t(lang, "empty.queue")),
            };
            ui.add_space(60.0);
            self.mensaje_vacio(ui, icon, msg);
            return;
        }

        // Tabla
        let mut actions: Vec<(usize, RowAction)> = Vec::new();

        // Miniaturas: se sacan los campos como locales para poder mutar el set
        // de pendientes dentro del closure de la tabla sin pelear con el borrow
        // checker (self queda prestado inmutablemente por rows/thumbs).
        let mut thumbs_pending = std::mem::take(&mut self.thumbs_pending);
        let mut a_la_vista = std::collections::HashSet::new();
        let thumb_client = self.client.clone();
        let thumb_tx = self.tx.clone();
        let rt_handle = self.rt.handle().clone();
        // Margen derecho reducido: deja hueco a la barra de scroll para que no
        // se coma la última columna (los botones de acción) al estrechar la ventana.
        egui::Frame::none()
            .fill(CARD())
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin {
                left: 16.0,
                right: 6.0,
                top: 12.0,
                bottom: 12.0,
            })
            .show(ui, |ui| {
                let ultima = if view == View::Downloads { 106.0 } else { 78.0 };
                let barra = if ui.available_width() < 800.0 { 110.0 } else { 150.0 };
                let nombre = lo_que_queda(ui, &[80.0, barra, 90.0, 130.0, ultima], 140.0);
                TableBuilder::new(ui)
                    .striped(true)
                    // La tabla gestiona su propio scroll. Antes iba envuelta en
                    // un ScrollArea externo: dos áreas de scroll anidadas hacían
                    // que la fila superior se cortara por la mitad.
                    .auto_shrink([false, false])
                    // egui_extras limita la tabla a 800 px de alto por defecto;
                    // en pantalla completa eso dejaba medio panel vacío.
                    .max_scroll_height(f32::INFINITY)
                    .min_scrolled_height(0.0)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    // clip(true): los nombres largos se recortan en vez de empujar
                    // al resto de columnas fuera de la vista
                    .column(Column::exact(nombre).clip(true))
                    .column(Column::exact(80.0))
                    .column(Column::exact(barra))
                    .column(Column::exact(90.0))
                    .column(Column::exact(130.0))
                    .column(Column::exact(ultima))
                    .header(26.0, |mut h| {
                        for key in ["col.file", "col.size", "col.progress", "col.speed", "col.status", ""] {
                            h.col(|ui| {
                                let txt = if key.is_empty() { "" } else { t(lang, key) };
                                ui.label(RichText::new(txt).size(11.0).color(MUTED()).strong());
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(46.0, visible.len(), |mut row| {
                            let v = row.index();
                            let i = visible[v];
                            let r = &self.rows[i];
                            row.col(|ui| {
                                // Miniatura de la portada, si el origen la proporcionó.
                                // La descarga se lanza de forma perezosa: solo para las
                                // filas que llegan a pintarse (la tabla es virtual).
                                if let Some(tex) = self.thumbs.get(&r.id) {
                                    let ts = tex.size_vec2();
                                    let h = 38.0f32;
                                    let w = (ts.x / ts.y.max(1.0) * h).clamp(21.0, 68.0);
                                    ui.add(
                                        egui::Image::new(egui::load::SizedTexture::new(
                                            tex.id(),
                                            egui::vec2(w, h),
                                        ))
                                        .rounding(Rounding::same(5.0)),
                                    );
                                } else if !r.thumb_url.is_empty()
                                    && !self.thumbs_malas.contains(&r.id)
                                    && !thumbs_pending.contains(&r.id)
                                {
                                    thumbs_pending.insert(r.id);
                                    let (id, tx) = (r.id, thumb_tx.clone());
                                    let pide = fetch_thumb(thumb_client.clone(), r.thumb_url.clone());
                                    rt_handle.spawn(async move { tx.send(Ev::Thumb(id, pide.await)) });
                                }
                                a_la_vista.insert(r.id);
                                if r.engine == Engine::YtDlp {
                                    if let Some(c) = anadir::boton_calidad(ui, r) {
                                        actions.push((i, RowAction::Calidad(c)));
                                    }
                                }
                                if let Some(d) = r.repetida {
                                    ui.label(RichText::new(i18n::ya_bajado(lang, d)).size(11.0).color(AMBER()));
                                }
                                // Recortado aquí y no solo en la columna: lo que
                                // el texto pide de más ensancha la tabla, y los
                                // botones acababan fuera de la ventana.
                                ui.add(egui::Label::new(RichText::new(r.rotulo()).color(TEXT())).truncate())
                                    .on_hover_text(&r.url);
                            });
                            row.col(|ui| {
                                // gallery-dl no da bytes totales: mostramos archivos descargados
                                let txt = if r.engine == Engine::GalleryDl && r.gal_files > 0 {
                                    i18n::files_done(lang, r.gal_files)
                                } else if r.size > 0 {
                                    fmt_size(r.size as f64)
                                } else {
                                    "—".into()
                                };
                                ui.label(RichText::new(txt).color(MUTED()));
                            });
                            row.col(|ui| {
                                // Las galerías no conocen el total de archivos hasta
                                // terminar (saberlo exigiría una pasada previa que
                                // duplicaría las peticiones y dispararía el rate-limit).
                                // Así que en vez de un 0% falso se usa una barra
                                // animada indeterminada con el recuento en vivo.
                                let gallery_running = r.engine == Engine::GalleryDl
                                    && r.status != Status::Done
                                    && !matches!(r.status, Status::Error(_));
                                if gallery_running {
                                    let label = if r.gal_files > 0 {
                                        i18n::files_done(lang, r.gal_files)
                                    } else {
                                        t(lang, "gal.analyzing").to_string()
                                    };
                                    ui.add(
                                        egui::ProgressBar::new(0.999)
                                            .fill(ACCENT().gamma_multiply(0.55))
                                            .animate(r.status.is_active())
                                            .text(RichText::new(label).size(11.0)),
                                    )
                                    .on_hover_text(if r.gal_current.is_empty() {
                                        t(lang, "gal.analyzing").to_string()
                                    } else {
                                        format!("{}\n{}", t(lang, "gal.current"), r.gal_current)
                                    });
                                    return;
                                }
                                let frac = if r.size > 0 {
                                    r.downloaded as f32 / r.size as f32
                                } else if r.status == Status::Done {
                                    1.0
                                } else {
                                    0.0
                                };
                                ui.add(
                                    // Sin nada bajado, ni la punta: a 0 % egui
                                    // pinta un redondel entero.
                                    egui::ProgressBar::new(frac)
                                        .fill(match (r.status == Status::Done, frac > 0.0) {
                                            (true, _) => GREEN(),
                                            (_, true) => ACCENT(),
                                            _ => Color32::TRANSPARENT,
                                        })
                                        .text(RichText::new(format!("{:.0}%", (frac * 100.0).floor())).color(if r.status == Status::Done { BG() } else { TEXT() })),
                                );
                            });
                            row.col(|ui| {
                                ui.label(
                                    RichText::new(if r.speed > 0.0 {
                                        format!("{}/s", fmt_size(r.speed))
                                    } else {
                                        "—".into()
                                    })
                                    .color(CYAN()),
                                );
                            });
                            row.col(|ui| {
                                let resp = status_pill(ui, &r.status, lang, r.engine);
                                // Detalle completo del fallo al pasar el ratón
                                let detail = if !r.error_full.is_empty() {
                                    r.error_full.clone()
                                } else {
                                    r.status.brief()
                                };
                                if !detail.is_empty() {
                                    resp.on_hover_text(detail);
                                }
                            });
                            row.col(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.spacing_mut().button_padding.x = 8.0;
                                match r.status {
                                    Status::Downloading
                                    | Status::Waiting
                                    | Status::Resolving
                                    | Status::Cupo(_)
                                    | Status::Verifying => {
                                        if ui.small_button("⏸").on_hover_text(t(lang, "tip.pause")).clicked() {
                                            actions.push((i, RowAction::Pause));
                                        }
                                    }
                                    Status::Paused | Status::Queued => {
                                        if ui.small_button("▶").on_hover_text(t(lang, "tip.start")).clicked() {
                                            actions.push((i, RowAction::Resume));
                                        }
                                    }
                                    Status::Done => {
                                        if ui.small_button("🗀").on_hover_text(t(lang, "tip.open_folder")).clicked() {
                                            actions.push((i, RowAction::OpenDir));
                                        }
                                    }
                                    Status::Error(_) => {
                                        if ui.small_button("🔁").on_hover_text(t(lang, "tip.retry")).clicked() {
                                            actions.push((i, RowAction::Resume));
                                        }
                                    }
                                }
                                if !r.status.is_active()
                                    && ui
                                        .small_button("🗑")
                                        .on_hover_text(t(lang, "tip.remove"))
                                        .clicked()
                                {
                                    actions.push((i, RowAction::Remove));
                                }
                                if view == View::Downloads && visible.len() > 1 {
                                    ui.style_mut().spacing.button_padding.y = 0.0;
                                    ui.menu_button("↕", |ui| {
                                        let mut m = None;
                                        if ui.button(msg_lang("Esta primero", "This one first")).clicked() {
                                            m = Some(control_ui::Mover::Primero);
                                        }
                                        if v > 0 && ui.button(msg_lang("Subir", "Move up")).clicked() {
                                            m = Some(control_ui::Mover::Con(visible[v - 1]));
                                        }
                                        if v + 1 < visible.len() && ui.button(msg_lang("Bajar", "Move down")).clicked() {
                                            m = Some(control_ui::Mover::Con(visible[v + 1]));
                                        }
                                        if let Some(m) = m {
                                            actions.push((i, RowAction::Mover(m)));
                                            ui.close_menu();
                                        }
                                    })
                                    .response
                                    .on_hover_text(msg_lang("Orden en la cola", "Order in the queue"));
                                }
                            });
                        });
                    });
        });

        // Devolver el set de pendientes (se sacó como local para el closure)
        self.thumbs_pending = thumbs_pending;
        // Tope de memoria: al llegar se sueltan las que no se ven, y al volver a
        // ellas se piden otra vez. Antes, a partir de la 512 no salía ninguna más.
        if self.thumbs.len() > 512 {
            self.thumbs.retain(|id, _| a_la_vista.contains(id));
            let hay: std::collections::HashSet<u64> = self.rows.iter().map(|r| r.id).collect();
            self.thumbs_malas.retain(|id| hay.contains(id));
        }

        // Aplicar acciones fuera del préstamo de la tabla
        let mut to_remove: Vec<usize> = Vec::new();
        for (i, a) in actions {
            match a {
                RowAction::Calidad(c) => {
                    let r = &mut self.rows[i];
                    if let Some((tronco, _)) = r.filename.rsplit_once('.') {
                        r.filename = format!("{tronco}.{}", c.ext());
                    }
                    r.calidad = c;
                    r.size = 0;
                    r.downloaded = 0;
                    // Un error era de la calidad anterior.
                    r.status = Status::Queued;
                    r.error_full.clear();
                }
                RowAction::Pause => self.rows[i].cancel.store(true, Ordering::Relaxed),
                RowAction::Resume => {
                    self.rows[i].status = Status::Queued;
                    self.start_row(i);
                }
                RowAction::OpenDir => {
                    let dir = self.dir_de(&self.rows[i]);
                    let _ = open::that(dir);
                }
                RowAction::Remove => to_remove.push(i),
                RowAction::Mover(m) => self.mover(i, m),
            }
        }
        to_remove.sort_unstable_by(|a, b| b.cmp(a));
        for i in to_remove {
            let id = self.rows[i].id;
            self.thumbs.remove(&id); // liberar la textura de la GPU
            self.rows.remove(i);
        }
        if !self.rows.is_sorted_by_key(|r| r.orden.load(Ordering::Relaxed)) {
            self.rows.sort_by_key(|r| r.orden.load(Ordering::Relaxed));
        }
    }

    // ---------------- Vista de perfil ----------------

    fn profile_ui(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.lang;
        self.titulo(ui, t(lang, "profile.title"), RichText::new(t(lang, "profile.subtitle")));
        ui.add_space(14.0);

        // Qué se puede pegar aquí. Va plegado porque son cinco líneas que se
        // leen una vez: quien ya lo sabe no debería tener que rodearlas cada
        // vez que abre la vista, y quien no lo sabe no tiene forma de
        // averiguarlo sin probar sitio por sitio.
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(720.0));
            egui::CollapsingHeader::new(
                RichText::new(t(lang, "profile.sites")).size(11.0).color(MUTED()).strong(),
            )
            .id_source("sitios_soportados")
            .default_open(false)
            .show(ui, |ui| {
                ui.add_space(2.0);
                for k in [
                    "profile.sites_grid",
                    "profile.sites_whole",
                    "profile.sites_patreon",
                    "profile.sites_kemono",
                    "profile.sites_cookies",
                    "profile.sites_capture",
                    "profile.sites_no",
                ] {
                    ui.label(RichText::new(t(lang, k)).size(11.5).color(MUTED()));
                    ui.add_space(4.0);
                }
                ui.label(RichText::new(t(lang, "profile.sites_note")).size(11.5).color(CYAN()));
            });
        });
        ui.add_space(10.0);

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(720.0));
            ui.label(RichText::new(t(lang, "profile.url_label")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            fila(ui, |ui| {
                ui.add_sized(
                    [420.0, 30.0],
                    campo(&mut self.profile_url)
                        .hint_text(pista_gris(msg_lang(
                            "https://www.tiktok.com/@usuario  ·  weibo.com/u/…",
                            "https://www.tiktok.com/@user  ·  weibo.com/u/…",
                        ))),
                );
                if soft_button(ui, t(lang, "btn.paste")).clicked() {
                    if let Ok(mut cb) = arboard::Clipboard::new() {
                        if let Ok(t) = cb.get_text() {
                            self.profile_url = t.trim().to_string();
                        }
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(t(lang, "profile.want")).color(MUTED()));
                ui.checkbox(&mut self.profile_want_videos, t(lang, "profile.videos"));
                ui.checkbox(&mut self.profile_want_images, t(lang, "profile.images"));
            });
            ui.checkbox(
                &mut self.settings.use_browser_cookies,
                t(lang, "profile.cookies_inline"),
            );
            if is_patreon_home(&self.profile_url) {
                ui.label(RichText::new(t(lang, "profile.patreon_home")).size(11.5).color(AMBER()));
            } else if is_threads(&self.profile_url) {
                ui.label(RichText::new(t(lang, "profile.threads_note")).size(11.5).color(CYAN()));
                // El perfil completo necesita la sesión del navegador: a un clic.
                if ui.small_button(t(lang, "profile.threads_capturador")).clicked() {
                    self.view = View::Capture;
                    self.capture_site = 3;
                }
            } else if ehentai::es_ehentai(&self.profile_url) {
                ui.label(RichText::new(t(lang, "profile.eh_note")).size(11.5).color(CYAN()));
            } else if is_douyin_profile(&self.profile_url) {
                ui.label(RichText::new(t(lang, "profile.douyin_note")).size(11.5).color(RED()));
            } else if es_huggingface(&self.profile_url)
                && matches!(hf::clasificar_ruta(&self.profile_url), hf::Destino::Repo { .. })
            {
                ui.label(RichText::new(t(lang, "profile.hf_note")).size(11.5).color(CYAN()));
            } else if kemono::clasificar(&self.profile_url).is_some_and(|d| d.nativo()) {
                ui.label(RichText::new(t(lang, "profile.kemono_note")).size(11.5).color(CYAN()));
            } else if is_gallery_site(&self.profile_url) {
                ui.label(RichText::new(t(lang, "profile.gallery_note")).size(11.5).color(AMBER()));
            }
            ui.add_space(8.0);
            if self.profile_analyzing {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(t(lang, "profile.analyzing")).color(CYAN()));
                });
            } else if primary_button(ui, t(lang, "btn.analyze")).clicked() {
                let url = self.profile_url.trim().to_string();
                if url.is_empty() || !url.starts_with("http") {
                    self.toast(t(lang, "profile.need_url"));
                } else if es_busqueda_china(&url) {
                    // Se responde ANTES de gastar una llamada a gallery-dl que
                    // solo diría «Unsupported URL».
                    self.toast(t(lang, "profile.busqueda_china"));
                } else if es_huggingface(&url) {
                    // Un modelo no es un archivo: son shards, configuración y
                    // tokenizador. Se listan y el usuario elige, igual que una
                    // galería. La API es abierta y no necesita gallery-dl.
                    match hf::clasificar_ruta(&url) {
                        hf::Destino::Repo { repo, revision } => {
                            self.profile_entries.clear();
                            self.profile_thumbs.clear();
                            self.profile_pending.clear();
                            self.profile_failed.clear();

                            self.gallery_url = url.clone();
                            self.gallery_items.clear();
                            self.gallery_error.clear();
                            self.gallery_aviso.clear();
                            self.gallery_loading = true;
                            self.gallery_page = 1;
                            // Una sola petición trae el árbol entero: no hay
                            // páginas que encadenar.
                            self.gallery_prefetch_left = 0;
                            self.gallery_prefetching = false;
                            self.gallery_epoch += 1;
                            let ep = self.gallery_epoch;
                            self.rt.spawn(browse_hf(
                                self.client.clone(),
                                repo,
                                revision,
                                self.settings.hf_token.trim().to_string(),
                                self.tx.clone(),
                                ep,
                            ));
                        }
                        // Un archivo suelto ya sabe descargarse solo.
                        hf::Destino::Archivo => {
                            self.add_url(&url, "", "", &url, "", "");
                            self.view = View::Downloads;
                        }
                        hf::Destino::Coleccion => self.toast(t(lang, "profile.hf_coleccion")),
                        hf::Destino::Espacio => self.toast(t(lang, "profile.hf_espacio")),
                        hf::Destino::Otro => self.toast(t(lang, "profile.hf_otro")),
                    }
                } else if is_threads(&url) {
                    // Un post se lee entero, y de un perfil lo que Threads
                    // enseña sin sesión: ver `threads.rs`. Una URL de Threads
                    // que no es ni lo uno ni lo otro —la portada, una
                    // búsqueda— no tiene nada que leer: al capturador.
                    if threads::clasificar(&url).is_some() {
                        self.explorar_threads(url.clone());
                    } else {
                        self.view = View::Capture;
                        self.capture_site = 3;
                        self.toast(t(lang, "profile.threads_unsupported"));
                    }
                } else if ehentai::es_ehentai(&url) {
                    self.explorar_ehentai(url);
                } else if is_douyin_profile(&url) {
                    self.toast(t(lang, "profile.douyin_unsupported"));
                } else if v2ph::es_del_sitio(&url) && !v2ph::is_v2ph(&url) {
                    self.toast(msg_lang(
                        "V2PH: pega la página de un álbum, una modelo, una agencia o una categoría; esta no tiene fotos que leer.",
                        "V2PH: paste the page of an album, model, agency or category; this one has no photos to read.",
                    ));
                } else if v2ph::is_v2ph(&url) {
                    // V2PH no lo cubre ningún motor externo: gallery-dl no
                    // trae extractor y no hace falta, porque el sitio entrega
                    // HTML plano con las URLs originales dentro.
                    self.profile_entries.clear();
                    self.profile_thumbs.clear();
                    self.profile_pending.clear();
                    self.profile_failed.clear();

                    self.gallery_url = url.clone();
                    self.gallery_items.clear();
                    self.gallery_error.clear();
                    self.gallery_aviso.clear();
                    self.gallery_loading = true;
                    self.gallery_page = 1;
                    // SIN carga encadenada en V2PH. En Instagram cada página
                    // es UNA petición; aquí cada «página» es un álbum entero,
                    // o sea entre 4 y 9. Encadenar cuatro convierte un análisis
                    // en un rastreo de treinta peticiones seguidas, que es
                    // justo lo que el sitio corta con un 403. Aquí se trae un
                    // álbum y el usuario pide el siguiente si lo quiere.
                    self.gallery_prefetch_left = 0;
                    self.gallery_prefetching = false;
                    self.gallery_epoch += 1;
                    let ep = self.gallery_epoch;
                    self.rt.spawn(browse_v2ph(
                        self.client.clone(),
                        url,
                        1,
                        self.settings.v2ph_session.clone(),
                        self.settings.cookies_file.clone(),
                        navegador_cookies(&self.settings),
                        ua_efectivo(&self.settings),
                        self.tx.clone(),
                        ep,
                    ));
                } else if kemono::clasificar(&url).is_some_and(|d| d.nativo()) {
                    // Kemono y Coomer: por su API, sin gallery-dl y con las
                    // miniaturas del sitio. Ver `explorar_kemono`.
                    self.explorar_kemono(url, 1);
                } else if gallery::is_browsable(&host_of(&url).unwrap_or_default()) {
                    // Instagram y Weibo: en vez de tragarse el perfil entero,
                    // se LISTA primero y el usuario elige. gallery-dl con
                    // `-j --no-download` da los metadatos sin bajar un byte.
                    if let Some(prog) = self.galdl_cmd.clone() {
                        let url = normalize_profile_url(&url);
                        // Simétrico: explorar una galería limpia el análisis
                        self.profile_entries.clear();
                        self.profile_thumbs.clear();
                        self.profile_pending.clear();
                        self.profile_failed.clear();

                        self.gallery_url = url.clone();
                        self.gallery_items.clear();
                        self.gallery_error.clear();
                        self.gallery_aviso.clear();
                        self.gallery_loading = true;
                        self.gallery_page = 1;
                        // Sin cadena de páginas: el listado va en flujo y de
                        // una sola pasada. `paginas_encadenadas` solo queda
                        // para V2PH, que sí pagina de verdad.
                        self.gallery_prefetch_left = 0;
                        self.gallery_flujo = true;
                        self.gallery_prefetching = true;
                        let tx = self.tx.clone();
                        let cookies = cookie_args(&self.settings);
                        self.gallery_epoch += 1;
                        let ep = self.gallery_epoch;
                        let pp = per_page_de(&url);
                        self.gallery_cancel.store(false, Ordering::Relaxed);
                        let cancel = self.gallery_cancel.clone();
                        self.rt.spawn(browse_gallery(prog, url, 1, pp, cookies, tx, ep, cancel));
                    } else {
                        self.toast(t(lang, "profile.need_galdl"));
                    }
                } else if is_gallery_site(&url) {
                    // Instagram, Weibo, Pinterest…: yt-dlp no puede enumerar el
                    // perfil. gallery-dl lo descarga completo de una pasada.
                    if self.galdl_cmd.is_some() {
                        // Quitar parámetros que rompen el extractor (?layerid=… en Weibo)
                        let url = normalize_profile_url(&url);
                        let author = Regex::new(r"(?:instagram\.com|pinterest\.[a-z]+|tumblr\.com)/([\w.\-]+)|weibo\.c[nom]+/u/(\d+)")
                            .unwrap()
                            .captures(&url)
                            .map(|c| {
                                c.get(1).or_else(|| c.get(2))
                                    .map(|m| m.as_str().to_string())
                                    .unwrap_or_default()
                            })
                            .unwrap_or_default();
                        let before = self.rows.len();
                        self.add_url(&url, &author, "", &url, "", "");
                        // Arrancar de inmediato: en estos sitios no hay lista previa
                        // que revisar, así que esperar a "Iniciar" solo confunde.
                        if self.rows.len() > before {
                            let i = self.rows.len() - 1;
                            self.start_row(i);
                        }
                        self.toast(t(lang, "profile.gallery_queued"));
                        self.view = View::Downloads;
                    } else {
                        self.toast(t(lang, "profile.need_galdl"));
                    }
                } else if let Some(prog) = self.ytdlp_cmd.clone() {
                    // Son dos flujos distintos en la misma vista: dejar la
                    // rejilla de una búsqueda anterior de Instagram mientras se
                    // analiza un perfil de TikTok confunde y además mezcla dos
                    // conjuntos de casillas en pantalla.
                    self.gallery_items.clear();
                    self.gallery_error.clear();
                    self.gallery_aviso.clear();
                    self.gallery_url.clear();
                    self.gallery_thumbs.clear();
                    self.gallery_pending.clear();
                        self.gallery_failed.clear();

                    self.profile_analyzing = true;
                    self.profile_entries.clear();
                    self.profile_thumbs.clear();
                    self.profile_pending.clear();
                        self.profile_failed.clear();
                    let args = cookie_args(&self.settings);
                    let tx = self.tx.clone();
                    self.rt.spawn(analyze_profile(prog, url, args, tx));
                } else {
                    self.toast(t(lang, "profile.need_ytdlp"));
                }
            }
        });

        // ---------------- Explorador de galerías (Instagram, Weibo) ----------
        if self.gallery_loading {
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(t(lang, "gal.listing")).color(CYAN()));
                // Salida de emergencia. Un listado de Facebook puede tardar
                // minutos, y hasta ahora la única forma de pararlo era cerrar
                // la aplicación.
                if soft_button(ui, t(lang, "gal.stop")).clicked() {
                    self.detener_exploracion();
                    self.toast(t(lang, "gal.stopped"));
                }
            });
        }

        let mut aviso_dicho = false;
        if !self.gallery_loading && self.gallery_items.is_empty() && !self.gallery_url.is_empty() {
            ui.add_space(12.0);
            card_frame().show(ui, |ui| {
                // «Suele ser falta de sesión» es cierto EN GENERAL y falso
                // para las colecciones de Patreon, que fallan por otra cosa.
                // Mandar a revisar las cookies a quien las tiene bien es
                // gastarle el tiempo, que es lo que este proyecto persigue.
                // Threads no pasa por gallery-dl: ni su «no devolvió nada» ni
                // su «Repetir con detalle» dicen nada aquí. Lo que haya que
                // decir es el error, o el aviso de debajo; y si el perfil
                // sigue —una tanda de solo texto—, poder seguir.
                if is_threads(&self.gallery_url) {
                    let texto = if self.gallery_error.is_empty() {
                        t(lang, "threads.sin_archivos").to_string()
                    } else {
                        self.gallery_error.clone()
                    };
                    ui.label(RichText::new(texto).size(12.0).color(AMBER()));
                    if self.threads_sigue.is_some() && soft_button(ui, t(lang, "gal.more")).clicked() {
                        self.seguir_threads();
                    }
                    return;
                }
                // E-Hentai tampoco es gallery-dl: solo hay que decir su error.
                if ehentai::es_ehentai(&self.gallery_url) {
                    ui.label(RichText::new(&self.gallery_error).size(12.0).color(AMBER()));
                    return;
                }
                let host_perfil = host_of(&self.profile_url.to_ascii_lowercase()).unwrap_or_default();
                let es_ig = host_matches(&host_perfil, "instagram.com");
                // «Unsupported URL» no es la sesión: gallery-dl no tiene
                // extractor para esa dirección. Decir «comprueba tus cookies»
                // a quien ha pegado un grupo de Facebook le hace buscar el
                // fallo donde no está.
                if self.gallery_error.contains("Unsupported URL") {
                    let clave = if es_grupo_facebook(&self.profile_url) { "gal.fb_grupo" } else { "gal.no_soportada" };
                    ui.label(RichText::new(t(lang, clave)).size(12.0).color(AMBER()));
                } else if es_x(&host_perfil) {
                    if self.galdl_cmd.is_some() {
                        self.pedir_ultima_galdl();
                    }
                    let texto = i18n::x_vacio(
                        lang,
                        self.galdl_version.as_deref(),
                        self.galdl_ultima.as_deref(),
                        self.galdl_desfasado(),
                    );
                    ui.label(RichText::new(texto).size(12.0).color(AMBER()));
                } else if es_ig && !self.gallery_aviso.is_empty() {
                    // Lo que ha contestado el propio Instagram.
                    ui.label(RichText::new(&self.gallery_aviso).size(12.5).color(AMBER()));
                    aviso_dicho = true;
                } else if es_ig {
                    // Instagram vacío con código 0 era, casi siempre, versión.
                    // Se pide la última aquí, que es cuando hace falta saberla.
                    if self.galdl_cmd.is_some() {
                        self.pedir_ultima_galdl();
                    }
                    let texto = i18n::instagram_vacio(
                        lang,
                        self.galdl_version.as_deref(),
                        self.galdl_ultima.as_deref(),
                        self.galdl_desfasado(),
                    );
                    ui.label(RichText::new(texto).size(12.0).color(AMBER()));
                } else if kemono::es_kemono(&self.gallery_url) {
                    // Un lote de Kemono puede venir entero de solo texto. No es
                    // gallery-dl ni la sesión, y sin «Cargar más» aquí —el de la
                    // rejilla no se pinta con la rejilla vacía— no había forma
                    // de llegar a las publicaciones siguientes.
                    ui.label(RichText::new(t(lang, "kemono.lote_vacio")).size(12.0).color(AMBER()));
                    if matches!(kemono::clasificar(&self.gallery_url), Some(kemono::Destino::Creador { .. }))
                        && soft_button(ui, t(lang, "gal.more")).clicked()
                    {
                        let url = self.gallery_url.clone();
                        self.gallery_prefetch_left = paginas_encadenadas(&url);
                        self.explorar_kemono(url, self.gallery_page + 1);
                    }
                } else {
                    let clave = if es_patreon(&self.profile_url) {
                        "gal.empty_patreon_col"
                    } else {
                        "gal.empty"
                    };
                    ui.label(RichText::new(t(lang, clave)).size(12.0).color(AMBER()));
                }
                // MISMO BOTÓN QUE EN EL BUSCADOR DE BOORUS, y por el mismo
                // motivo: `PatreonPostExtractor` hace `self.log.debug(bootstrap)`
                // y luego `return ()` cuando la página no trae la clave que
                // espera. Ese `debug` SOLO se ve con `-v`. Sin él, el fallo es
                // una lista vacía y nada más.
                //
                // Kemono no: se lista con su API, sin gallery-dl.
                if !kemono::es_kemono(&self.gallery_url) { ui.horizontal(|ui| {
                    if self.galdl_verbose_corriendo {
                        ui.label(
                            RichText::new(t(lang, "booru.verbose_corriendo")).size(11.5).color(MUTED()),
                        );
                    } else if soft_button(ui, t(lang, "booru.verbose")).clicked() {
                        if let Some(prog) = self.galdl_cmd.clone() {
                            let ck = cookie_args(&self.settings);
                            let ua = ua_efectivo(&self.settings);
                            let url = self.profile_url.trim().to_string();
                            self.galdl_verbose.clear();
                            self.galdl_verbose_corriendo = true;
                            self.rt.spawn(galdl_verbose(
                                prog,
                                url,
                                None,
                                ck,
                                ua,
                                self.settings.forzar_ipv4,
                                self.tx.clone(),
                            ));
                        }
                    }
                }); }
                if !self.galdl_verbose.is_empty() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(t(lang, "booru.verbose_hint")).size(11.0).color(MUTED()));
                    ui.add(
                        egui::TextEdit::multiline(&mut self.galdl_verbose.as_str())
                            .desired_width(f32::INFINITY)
                            .desired_rows(14)
                            .font(egui::TextStyle::Monospace),
                    );
                }
                if !self.gallery_error.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new(t(lang, "gal.reason")).size(11.0).color(MUTED()));
                    // Seleccionable a propósito: el texto de gallery-dl es lo
                    // que hace falta copiar para diagnosticar.
                    ui.add(
                        egui::TextEdit::multiline(&mut self.gallery_error.as_str())
                            .desired_width(f32::INFINITY)
                            .desired_rows(12)
                            .font(egui::TextStyle::Monospace),
                    );
                }
            });
        }

        // Un aviso NO es un error: la lista está bien y hay algo que mirar.
        // Se pinta pegado a la rejilla, que es donde se toma la decisión.
        if !self.gallery_aviso.is_empty() && !aviso_dicho {
            ui.add_space(12.0);
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width().min(880.0));
                ui.label(RichText::new(t(lang, "gal.aviso")).size(11.0).color(AMBER()).strong());
                ui.add_space(4.0);
                ui.label(RichText::new(&self.gallery_aviso).size(12.0).color(TEXT()));
            });
        }

        if !self.gallery_items.is_empty() {
            ui.add_space(12.0);

            let visibles: Vec<usize> = self
                .gallery_items
                .iter()
                .enumerate()
                .filter(|(_, it)| {
                    if it.is_video { self.gallery_want_videos } else { self.gallery_want_images }
                })
                .map(|(i, _)| i)
                .collect();
            let marcados = visibles.iter().filter(|&&i| self.gallery_items[i].selected).count();

            // Vaciar la rejilla se DIFIERE hasta después de pintarla. `visibles`
            // guarda índices de `gallery_items`, y la cuadrícula de abajo hace
            // `self.gallery_items[i]` con ellos: limpiar el vector aquí en medio
            // deja esos índices apuntando a la nada y el acceso revienta.
            // Es el mismo patrón que ya usaba la lista de perfil.
            let mut vaciar_galeria = false;

            card_frame().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.gallery_want_images, t(lang, "gal.images"));
                    ui.checkbox(&mut self.gallery_want_videos, t(lang, "gal.videos"));
                    ui.separator();
                    if soft_button(ui, t(lang, "gal.select_all")).clicked() {
                        for &i in &visibles {
                            self.gallery_items[i].selected = true;
                        }
                    }
                    if soft_button(ui, t(lang, "gal.select_none")).clicked() {
                        for it in self.gallery_items.iter_mut() {
                            it.selected = false;
                        }
                    }
                    // Vaciar la rejilla sin tener que analizar otra cosa. Se
                    // corta también la precarga: si no, la cadena seguiría
                    // trayendo páginas para una lista que ya no existe.
                    if soft_button(ui, t(lang, "btn.clear_list")).clicked() {
                        vaciar_galeria = true;
                    }
                    // Lo filtrado no puede quedarse marcado a escondidas: si no
                    // se ve, no se encola.
                    for (i, it) in self.gallery_items.iter_mut().enumerate() {
                        if it.selected && !visibles.contains(&i) {
                            it.selected = false;
                        }
                    }
                    ui.separator();
                    let ocultos = self.gallery_items.len() - visibles.len();
                    // Y cuánto pesa lo marcado, al momento, cuando se sabe de
                    // TODO lo marcado: en un modelo de Hugging Face es la
                    // diferencia entre cuatro gigas y sesenta. Si de alguno no
                    // se sabe, no se enseña: una suma parcial engañaría.
                    let pesos: Vec<u64> = self.gallery_items.iter().filter(|i| i.selected).map(|i| i.filesize).collect();
                    let contador = if !pesos.is_empty() && pesos.iter().all(|&b| b > 0) {
                        format!("{} / {}  ·  {}", marcados, visibles.len(), hf::tam_legible(pesos.iter().sum()))
                    } else {
                        format!("{} / {}", marcados, visibles.len())
                    };
                    ui.label(RichText::new(contador).size(12.0).color(MUTED()));
                    // Cuántos hay de cada clase, contando SOBRE EL TOTAL y no
                    // sobre lo visible: al filtrar por vídeos, saber cuántas
                    // imágenes hay detrás es justo lo que se quiere ver.
                    let n_vid = self.gallery_items.iter().filter(|i| i.is_video).count();
                    let n_img = self.gallery_items.len() - n_vid;
                    ui.label(
                        RichText::new(format!("🖼 {n_img}   🎬 {n_vid}"))
                            .size(11.5)
                            .color(CYAN()),
                    );
                    if ocultos > 0 {
                        // Sin esto, filtrar parece «se ha perdido la mitad»
                        ui.label(
                            RichText::new(i18n::hidden_by_filter(lang, ocultos))
                                .size(11.0)
                                .color(AMBER()),
                        );
                    }
                });

                ui.add_space(6.0);

                // Rejilla con previsualización.
                //
                // OJO CON EL ANCHO: `horizontal_wrapped` decide dónde envolver
                // usando `available_width()`. Dentro de un ScrollArea ese ancho
                // no está acotado, así que sin fijarlo la rejilla colocaba las
                // 60 celdas en UNA fila infinita que se salía de la ventana y
                // no dejaba nada que desplazar hacia abajo.
                const CELDA: f32 = 150.0;
                const ALTO_CELDA: f32 = 250.0;
                let ancho_util = ui.available_width();
                let es_eh = ehentai::es_ehentai(&self.gallery_url);

                egui::ScrollArea::vertical()
                    .max_height(520.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                    ui.set_max_width(ancho_util);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                        for &i in &visibles {
                            let (thumb_url, is_video, marcado, resumen, pos, carrusel, nombre) = {
                                let it = &self.gallery_items[i];
                                (
                                    it.thumb_url.clone(),
                                    it.is_video,
                                    it.selected,
                                    it.summary(),
                                    it.position(),
                                    it.is_carousel(),
                                    it.filename.clone(),
                                )
                            };

                            // Pedir la miniatura una sola vez por elemento
                            if !thumb_url.is_empty()
                                && !self.gallery_thumbs.contains_key(&i)
                                && !self.gallery_pending.contains(&i)
                                && !self.gallery_failed.contains(&i)
                            {
                                self.gallery_pending.insert(i);
                                self.rt.spawn(fetch_gallery_thumb(
                                    self.client.clone(),
                                    i,
                                    thumb_url.clone(),
                                    self.tx.clone(),
                                    self.gallery_epoch,
                                ));
                            }

                            // Cada celda va en su propio ámbito de id. Sin esto
                            // las respuestas de egui colisionan entre celdas y
                            // los clics se pierden.
                            let mut sel = marcado;
                            let descripcion = self.gallery_items[i].description.clone();

                            let celda = ui.allocate_ui(egui::vec2(CELDA, ALTO_CELDA), |ui| {
                            ui.set_max_width(CELDA);
                            ui.push_id(i, |ui| {
                                let marco = egui::Frame::none()
                                    .fill(if marcado { ACCENT().linear_multiply(0.30) } else { CARD() })
                                    .rounding(6.0)
                                    .inner_margin(4.0);
                                marco.show(ui, |ui| {
                                    ui.set_min_width(CELDA - 10.0);
                                    ui.set_max_width(CELDA - 10.0);
                                    ui.vertical_centered(|ui| {
                                        let alto = CELDA - 10.0;

                                        // ImageButton y checkbox son widgets REALES.
                                        // Antes se pintaba la celda y se intentaba
                                        // capturar el clic con `interact()` sobre la
                                        // respuesta de `allocate_ui`, que no registra
                                        // la interacción de forma fiable: se podía
                                        // marcar todo o nada, pero no una sola.
                                        let clic = if let Some(tex) = self.gallery_thumbs.get(&i) {
                                            let t = tex.size_vec2();
                                            let k = (alto / t.x.max(1.0)).min(alto / t.y.max(1.0));
                                            ui.add(
                                                egui::ImageButton::new((tex.id(), t * k))
                                                    .frame(false),
                                            )
                                            .clicked()
                                        } else {
                                            let etiqueta = if thumb_url.is_empty()
                                                || self.gallery_failed.contains(&i)
                                            {
                                                if is_video { "▶" } else { "📄" }
                                            } else {
                                                "…"
                                            };
                                            ui.add_sized(
                                                [alto, alto],
                                                egui::Button::new(
                                                    RichText::new(etiqueta).size(22.0).color(MUTED()),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        };
                                        if clic {
                                            sel = !sel;
                                        }

                                        ui.horizontal(|ui| {
                                            ui.checkbox(&mut sel, "");
                                            if is_video {
                                                ui.label(
                                                    RichText::new(msg_lang("VÍDEO", "VIDEO")).size(9.5).color(AMBER()),
                                                );
                                            }
                                            if carrusel && !pos.is_empty() {
                                                ui.label(
                                                    RichText::new(format!("🗐 {pos}"))
                                                        .size(9.5)
                                                        .color(CYAN()),
                                                );
                                            }
                                        });
                                        // Sin miniatura, el nombre ES la única
                                        // forma de saber qué hay en la celda.
                                        // Treinta y dos rectángulos idénticos
                                        // con el nombre escondido en el globo
                                        // de ayuda no son una lista: son un
                                        // muro. Con imagen no hace falta, que
                                        // ya se ve lo que es.
                                        if thumb_url.is_empty() && !nombre.is_empty() {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&nombre).size(9.5).color(TEXT()),
                                                )
                                                .wrap(),
                                            );
                                        }
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(resumen).size(9.0).color(MUTED()),
                                            )
                                            .wrap(),
                                        );
                                    });
                                })
                                .response
                            })
                            .response
                            .on_hover_text(if descripcion.is_empty() {
                                String::from("sin descripción")
                            } else {
                                descripcion
                            });
                            });

                            // En E-Hentai la resolución sale de la página de
                            // cada foto: se piden solo las que están a la vista.
                            if es_eh
                                && self.gallery_info_vuelo < ehentai_red::INFO_A_LA_VEZ
                                && self.gallery_items[i].width == 0
                                && ui.is_rect_visible(celda.response.rect)
                                && self.gallery_info_pedida.insert(i)
                            {
                                self.gallery_info_vuelo += 1;
                                self.rt.spawn(ehentai_red::informar(
                                    self.client.clone(),
                                    i,
                                    self.gallery_items[i].url.clone(),
                                    cookie_args(&self.settings),
                                    self.tx.clone(),
                                    self.gallery_epoch,
                                    self.gallery_cancel.clone(),
                                ));
                            }

                            if sel != marcado {
                                self.gallery_items[i].selected = sel;
                            }
                        }
                    });
                });

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if primary_button(ui, t(lang, "gal.queue_selected")).clicked() {
                        let autor = autor_mayoritario(self.gallery_items.iter().map(|i| i.author.as_str()))
                            .unwrap_or_else(|| author_from_url(&self.gallery_url));
                        // Copiada antes del bucle: dentro se llama a
                        // `&mut self` y no se puede seguir prestando el campo.
                        let url_galeria = self.gallery_url.clone();
                        let elegidos: Vec<gallery::GalleryItem> = self
                            .gallery_items
                            .iter()
                            .filter(|i| i.selected)
                            .cloned()
                            .collect();
                        let n = elegidos.len();
                        for it in elegidos {
                            // El enlace de la publicación va como page_url: si la
                            // URL de CDN caduca, el motor puede reintentar por ahí.
                            // En un listado de archivos el nombre NO se
                            // deduce: viene dado. En una galería sí, porque
                            // ahí `filename` es una etiqueta del extractor y
                            // no un nombre único dentro de una carpeta.
                            // E-Hentai también lo sabe: es el de la galería.
                            let de_eh = if ehentai::es_foto(&it.url) {
                                sanitize_conservando_ext(&it.filename, 150)
                            } else {
                                String::new()
                            };
                            let exacto: &str =
                                if es_huggingface(&url_galeria) { &it.filename } else { &de_eh };
                            let antes = self.rows.len();
                            self.add_url_ext(
                                &it.url,
                                &autor,
                                &it.filename,
                                &it.post_url,
                                &it.post_id,
                                "",
                                &it.ext,
                                exacto,
                            );
                            // Su posición en la publicación: si el enlace
                            // caduca, el respaldo baja solo este archivo.
                            if self.rows.len() > antes {
                                if let Some(r) = self.rows.last_mut() {
                                    r.num_en_post = it.index_in_post;
                                    r.audio_url = it.audio_url.clone();
                                }
                            }
                        }
                        self.toast(i18n::added_links(lang, n));
                        if n > 0 {
                            self.view = View::Downloads;
                        }
                    }
                    // «Cargar más» solo donde de verdad queda algo: V2PH
                    // pagina álbum a álbum. Los demás se recorren enteros de
                    // una pasada, así que el botón solo podía repetir trabajo.
                    // Kemono pagina de cincuenta en cincuenta publicaciones, y
                    // también a petición: ver `paginas_encadenadas`.
                    // En Kemono, solo para un CREADOR: un post suelto no tiene
                    // página siguiente, y pedirla lo volvía a traer entero y
                    // duplicaba cada archivo en la rejilla.
                    // En Threads, cuando el perfil sigue (`threads_sigue`) y
                    // no hay ya una tanda en marcha.
                    let threads_mas = self.threads_sigue.is_some()
                        && is_threads(&self.gallery_url)
                        && !self.gallery_prefetching;
                    if (v2ph::is_v2ph(&self.gallery_url)
                        || threads_mas
                        || matches!(
                            kemono::clasificar(&self.gallery_url),
                            Some(kemono::Destino::Creador { .. })
                        ))
                        && !self.gallery_loading
                        && soft_button(ui, t(lang, "gal.more")).clicked()
                    {
                        if threads_mas {
                            self.seguir_threads();
                        } else {
                            let next = self.gallery_page + 1;
                            let url = self.gallery_url.clone();
                            // Pedirlo a mano rearma la carga automática, salvo en
                            // V2PH: ver el comentario del análisis.
                            self.gallery_prefetch_left = paginas_encadenadas(&url);
                            if kemono::es_kemono(&url) {
                                self.explorar_kemono(url, next);
                            } else if v2ph::is_v2ph(&url) {
                                self.gallery_loading = true;
                                self.gallery_epoch += 1;
                                let ep = self.gallery_epoch;
                                self.rt.spawn(browse_v2ph(
                                    self.client.clone(),
                                    url,
                                    next,
                                    self.settings.v2ph_session.clone(),
                                    self.settings.cookies_file.clone(),
                                    navegador_cookies(&self.settings),
                                    ua_efectivo(&self.settings),
                                    self.tx.clone(),
                                    ep,
                                ));
                            } else if let Some(prog) = self.galdl_cmd.clone() {
                                self.gallery_loading = true;
                                let tx = self.tx.clone();
                                let cookies = cookie_args(&self.settings);
                                self.gallery_epoch += 1;
                                let ep = self.gallery_epoch;
                                self.gallery_cancel.store(false, Ordering::Relaxed);
                                self.rt.spawn(browse_gallery(
                                    prog, url.clone(), next, per_page_de(&url), cookies, tx, ep,
                                    self.gallery_cancel.clone(),
                                ));
                            }
                        }
                    }
                    if self.gallery_prefetching {
                        ui.spinner();
                        ui.label(
                            RichText::new(t(lang, "gal.prefetching")).size(10.5).color(MUTED()),
                        );
                        // Con la rejilla ya llena, el «Detener» de arriba no se
                        // pinta: un listado en flujo, o un perfil de Threads
                        // que va por su tanda, se para desde aquí.
                        if ui.small_button(t(lang, "gal.stop")).clicked() {
                            self.detener_exploracion();
                            self.toast(t(lang, "gal.stopped"));
                        }
                    }
                    // Los enlaces de CDN de las redes sociales sí caducan en
                    // horas. Los de Hugging Face no: `/resolve/` es una URL
                    // estable que redirige a una firmada NUEVA en cada
                    // petición. Meter prisa donde no la hay es tan malo como
                    // no avisar donde sí.
                    // Los de E-Hentai, tampoco: se encola la página de la foto.
                    if !es_huggingface(&self.gallery_url)
                        && !kemono::es_kemono(&self.gallery_url)
                        && !ehentai::es_ehentai(&self.gallery_url)
                    {
                        ui.label(
                            RichText::new(t(lang, "gal.expiry_note"))
                                .size(10.5)
                                .color(AMBER()),
                        );
                    }
                });
            });

            // Ahora sí: la rejilla ya está pintada y nadie usa los índices.
            if vaciar_galeria {
                let n = self.gallery_items.len();
                self.gallery_items.clear();
                self.gallery_thumbs.clear();
                self.gallery_pending.clear();
                self.gallery_failed.clear();
                self.gallery_error.clear();
                self.gallery_aviso.clear();
                self.gallery_url.clear();
                self.gallery_page = 1;
                self.threads_sigue = None;
                // Detiene además el proceso que esté listando: vaciar la lista
                // y dejar a gallery-dl trabajando para llenarla otra vez no es
                // lo que nadie espera de un botón llamado «Limpiar lista».
                // Sube el epoch, así que las respuestas en vuelo se descartan.
                self.detener_exploracion();
                self.toast(i18n::list_cleared(lang, n));
            }
        }

        // Resultados del análisis
        if !self.profile_entries.is_empty() {
            ui.add_space(12.0);
            let visible: Vec<usize> = self
                .profile_entries
                .iter()
                .enumerate()
                .filter(|(_, e)| if e.is_image { self.profile_want_images } else { self.profile_want_videos })
                .map(|(i, _)| i)
                .collect();
            let selected = visible.iter().filter(|&&i| self.profile_entries[i].selected).count();
            let n_vid = self.profile_entries.iter().filter(|e| !e.is_image).count();
            let n_img = self.profile_entries.len() - n_vid;

            // Acciones de borrado, diferidas: modificar la lista mientras se
            // pinta rompería los índices de `visible`.
            let mut clear_all = false;
            let mut remove_selected = false;
            let mut drop_one: Option<usize> = None;

            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width().min(720.0));
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(i18n::posts_summary(lang, self.profile_entries.len(), n_vid, n_img))
                            .strong(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Vaciar la lista entera (distinto de «Ninguno», que solo desmarca)
                        if soft_button(ui, t(lang, "btn.clear_list")).clicked() {
                            clear_all = true;
                        }
                        // Quitar de la lista lo que esté marcado
                        if selected > 0 && soft_button(ui, t(lang, "btn.remove_selected")).clicked() {
                            remove_selected = true;
                        }
                        if soft_button(ui, t(lang, "btn.none")).clicked() {
                            for e in &mut self.profile_entries {
                                e.selected = false;
                            }
                        }
                        if soft_button(ui, t(lang, "btn.all")).clicked() {
                            for e in &mut self.profile_entries {
                                e.selected = true;
                            }
                        }
                    });
                });
                ui.separator();
                // Rejilla con portada. yt-dlp ya devuelve una miniatura por
                // entrada (`ProfileEntry::thumb`), así que la vista de TikTok
                // puede enseñar lo mismo que la de Instagram en vez de una
                // lista de títulos con la que se elige a ciegas.
                const CELDA_P: f32 = 132.0;
                const ALTO_P: f32 = 210.0;
                let ancho_p = ui.available_width();

                egui::ScrollArea::vertical()
                    .max_height(430.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                    ui.set_max_width(ancho_p);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                        for &i in &visible {
                            let (thumb, es_img, marcada, titulo, id_post, url) = {
                                let e = &self.profile_entries[i];
                                (
                                    e.thumb.clone(),
                                    e.is_image,
                                    e.selected,
                                    e.title.chars().take(48).collect::<String>(),
                                    e.id.clone(),
                                    e.url.clone(),
                                )
                            };

                            if thumb.starts_with("http")
                                && !self.profile_thumbs.contains_key(&i)
                                && !self.profile_pending.contains(&i)
                                && !self.profile_failed.contains(&i)
                            {
                                self.profile_pending.insert(i);
                                self.rt.spawn(fetch_profile_thumb(
                                    self.client.clone(),
                                    i,
                                    thumb.clone(),
                                    self.tx.clone(),
                                ));
                            }

                            let mut sel = marcada;
                            let mut borrar = false;

                            ui.allocate_ui(egui::vec2(CELDA_P, ALTO_P), |ui| {
                            ui.set_max_width(CELDA_P);
                            ui.push_id(("prof", i), |ui| {
                                let marco = egui::Frame::none()
                                    .fill(if marcada { ACCENT().linear_multiply(0.30) } else { CARD() })
                                    .rounding(6.0)
                                    .inner_margin(4.0);
                                marco.show(ui, |ui| {
                                    ui.set_min_width(CELDA_P - 10.0);
                                    ui.set_max_width(CELDA_P - 10.0);
                                    ui.vertical_centered(|ui| {
                                        let alto = CELDA_P - 12.0;
                                        let clic = if let Some(tex) = self.profile_thumbs.get(&i) {
                                            let t = tex.size_vec2();
                                            let k = (alto / t.x.max(1.0)).min(alto / t.y.max(1.0));
                                            ui.add(
                                                egui::ImageButton::new((tex.id(), t * k)).frame(false),
                                            )
                                            .clicked()
                                        } else {
                                            let etq = if thumb.starts_with("http")
                                                && !self.profile_failed.contains(&i)
                                            {
                                                "…"
                                            } else if es_img {
                                                "🖼"
                                            } else {
                                                "🎬"
                                            };
                                            ui.add_sized(
                                                [alto, alto],
                                                egui::Button::new(
                                                    RichText::new(etq).size(20.0).color(MUTED()),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        };
                                        if clic {
                                            sel = !sel;
                                        }

                                        ui.horizontal(|ui| {
                                            ui.checkbox(&mut sel, "");
                                            ui.label(
                                                RichText::new(if es_img { "🖼" } else { "🎬" })
                                                    .size(10.0),
                                            );
                                            if ui
                                                .small_button("🗑")
                                                .on_hover_text(t(lang, "tip.remove"))
                                                .clicked()
                                            {
                                                borrar = true;
                                            }
                                        });
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(titulo).size(9.0).color(MUTED()),
                                            )
                                            .wrap(),
                                        );
                                    });
                                })
                                .response
                            })
                            .response
                            .on_hover_text(format!("{id_post}\n{url}"));
                            });

                            if sel != marcada {
                                self.profile_entries[i].selected = sel;
                            }
                            if borrar {
                                drop_one = Some(i);
                            }
                        }
                    });
                });
                ui.separator();
                if primary_button(ui, &i18n::add_selected(lang, selected)).clicked() && selected > 0 {
                    let author = {
                        let re = Regex::new(r"@([\w.\-]+)").unwrap();
                        re.captures(&self.profile_url)
                            .map(|c| c[1].to_string())
                            .unwrap_or_default()
                    };
                    let to_add: Vec<(String, String, String, String)> = visible
                        .iter()
                        .filter(|&&i| self.profile_entries[i].selected)
                        .map(|&i| {
                            let e = &self.profile_entries[i];
                            (e.url.clone(), e.title.clone(), e.id.clone(), e.thumb.clone())
                        })
                        .collect();
                    let n = to_add.len();
                    for (url, title, id, thumb) in to_add {
                        self.add_url(&url, &author, &title, &url, &id, &thumb);
                    }
                    self.toast(i18n::added_to_queue(lang, n));
                    self.view = View::Downloads;
                }
            });

            // Aplicar los borrados fuera del pintado de la lista
            if clear_all {
                let n = self.profile_entries.len();
                self.profile_entries.clear();
                self.toast(i18n::list_cleared(lang, n));
            } else if remove_selected {
                let before = self.profile_entries.len();
                self.profile_entries.retain(|e| !e.selected);
                let n = before - self.profile_entries.len();
                self.toast(i18n::list_cleared(lang, n));
            } else if let Some(i) = drop_one {
                if i < self.profile_entries.len() {
                    self.profile_entries.remove(i);
                }
            }
        }
    }

    // ---------------- Vista Capturar (Click'n'Load) ----------------

    /// Sitios del selector de la pestaña Capturar, con su script y el nombre
    /// con el que se guarda. Una sola lista para el selector, el botón de
    /// copiar, el de guardar y la vista previa: antes eran tres cadenas de
    /// `if` separadas y añadir un sitio obligaba a acordarse de las tres.
    const CAPTURA: &'static [(&'static str, &'static str)] = &[
        ("TikTok", "capturador_tiktok.js"),
        ("Douyin", "capturador_douyin.js"),
        ("V2PH", "capturador_v2ph.js"),
        ("Threads", "capturador_threads.js"),
    ];

    fn script_captura(&self) -> String {
        let p = self.settings.receiver_port;
        match self.capture_site {
            1 => scripts::douyin(p),
            2 => scripts::v2ph(p),
            3 => scripts::threads(p),
            _ => scripts::tiktok(p),
        }
    }

    fn capture_ui(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.lang;
        self.titulo(ui, t(lang, "cap.title"), RichText::new(t(lang, "cap.subtitle")));
        ui.add_space(14.0);

        // Estado del receptor
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(760.0));
            ui.horizontal(|ui| {
                // El orden importa: si el puerto no se pudo abrir, da igual lo
                // que diga la casilla. Decir «escuchando» sin escuchar convierte
                // un fallo de dos segundos en una tarde de desconcierto.
                if self.recv_error.is_some() {
                    ui.label(RichText::new(t(lang, "cap.bind_failed")).color(RED()));
                    ui.label(
                        RichText::new(format!("127.0.0.1:{}", self.settings.receiver_port))
                            .color(MUTED()),
                    );
                } else if self.settings.receiver_enabled {
                    ui.label(RichText::new(t(lang, "cap.listening")).color(GREEN()));
                    ui.label(
                        RichText::new(format!("127.0.0.1:{}", self.settings.receiver_port))
                            .color(CYAN()),
                    );
                } else {
                    ui.label(RichText::new(t(lang, "cap.off")).color(AMBER()));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let chk = ui.checkbox(&mut self.settings.receiver_enabled, t(lang, "cap.enable"));
                    if chk.changed() {
                        self.recv_enabled
                            .store(self.settings.receiver_enabled, Ordering::Relaxed);
                    }
                });
            });
            if let Some(e) = self.recv_error.clone() {
                ui.add_space(4.0);
                ui.label(RichText::new(t(lang, "cap.bind_help")).size(11.5).color(AMBER()));
                ui.label(RichText::new(e).size(11.0).color(MUTED()).monospace());
            }
            ui.label(RichText::new(t(lang, "cap.note_restart")).size(11.5).color(MUTED()));
        });
        ui.add_space(12.0);

        // Selector de sitio + pasos
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(760.0));
            ui.label(RichText::new(t(lang, "cap.site")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for (i, (name, _)) in Self::CAPTURA.iter().enumerate() {
                    let sel = self.capture_site == i;
                    let btn = egui::Button::new(
                        RichText::new(*name).color(if sel { Color32::WHITE } else { MUTED() }),
                    )
                    .fill(if sel { ACCENT() } else { CARD_HOVER() })
                    .rounding(Rounding::same(8.0));
                    let r = ui.add(btn);
                    gloss_paint(ui, &r);
                    if r.clicked() {
                        self.capture_site = i;
                    }
                }
            });
            ui.add_space(8.0);
            ui.label(t(lang, "cap.step1"));
            ui.label(t(lang, "cap.step2"));
            ui.label(t(lang, "cap.step3"));
            ui.add_space(10.0);

            let script = self.script_captura();

            ui.horizontal(|ui| {
                if primary_button(ui, t(lang, "cap.copy")).clicked() {
                    ui.output_mut(|o| o.copied_text = script.clone());
                    self.toast(t(lang, "cap.copied"));
                }
                if soft_button(ui, t(lang, "cap.save")).clicked() {
                    let name = Self::CAPTURA
                        .get(self.capture_site)
                        .map(|(_, f)| *f)
                        .unwrap_or("capturador.js");
                    if let Some(p) = rfd::FileDialog::new().set_file_name(name).save_file() {
                        match std::fs::write(&p, &script) {
                            Ok(_) => self.toast(i18n::saved_to(lang, &p.display().to_string())),
                            Err(e) => self.toast(format!("{e}")),
                        }
                    }
                }
            });
        });
        ui.add_space(12.0);

        // ---- Captura de un post suelto ----
        // Va en su propia tarjeta a propósito: los tres de arriba se pegan en
        // la consola cada vez, estos dos se instalan UNA vez. Mezclarlos hacía
        // pensar que también había que pegarlos en cada post.
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(760.0));
            ui.label(RichText::new(t(lang, "cap.post_title")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            ui.label(RichText::new(t(lang, "cap.post_help")).size(11.5).color(MUTED()));
            ui.add_space(8.0);

            let puerto = self.settings.receiver_port;

            ui.horizontal(|ui| {
                if primary_button(ui, t(lang, "cap.post_us")).clicked() {
                    let s = scripts::userscript(puerto);
                    ui.output_mut(|o| o.copied_text = s);
                    self.toast(t(lang, "cap.post_copied"));
                }
                if soft_button(ui, t(lang, "cap.post_us_save")).clicked() {
                    let s = scripts::userscript(puerto);
                    if let Some(p) = rfd::FileDialog::new()
                        .set_file_name("todo-downloader-post.user.js")
                        .save_file()
                    {
                        match std::fs::write(&p, &s) {
                            Ok(_) => self.toast(i18n::saved_to(lang, &p.display().to_string())),
                            Err(e) => self.toast(format!("{e}")),
                        }
                    }
                }
                if soft_button(ui, t(lang, "cap.post_bm")).clicked() {
                    let s = scripts::bookmarklet(puerto);
                    ui.output_mut(|o| o.copied_text = s);
                    self.toast(t(lang, "cap.post_copied"));
                }
            });

            ui.add_space(8.0);
            ui.label(RichText::new(t(lang, "cap.post_us_note")).size(11.5).color(MUTED()));
            ui.add_space(4.0);
            ui.label(RichText::new(t(lang, "cap.post_bm_note")).size(11.5).color(AMBER()));
        });
        ui.add_space(12.0);

        // Vista previa del script
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(760.0));
            ui.label(RichText::new(t(lang, "cap.preview")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            let script = self.script_captura();
            egui::ScrollArea::vertical()
                .max_height(220.0)
                .id_source("script_preview")
                .show(ui, |ui| {
                    let mut txt = script;
                    ui.add(
                        egui::TextEdit::multiline(&mut txt)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(f32::INFINITY)
                            .interactive(false),
                    );
                });
        });
    }

    // ---------------- Vista Apoyar ----------------

    fn support_ui(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.lang;

        // Al entrar en la pestaña se sortea otro GIF
        if self.tip_reload {
            self.tip_reload = false;
            self.tip_frames = load_random_tip_gif(ui.ctx());
            self.tip_started = Some(Instant::now());
        }

        self.titulo(ui, t(lang, "tip.title"), RichText::new(t(lang, "tip.subtitle")));
        ui.add_space(14.0);

        // ---- Mensaje ----
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(720.0));
            ui.label(RichText::new(t(lang, "tip.msg1")).size(13.5).color(TEXT()));
            ui.add_space(8.0);
            ui.label(RichText::new(t(lang, "tip.msg2")).size(13.0).color(MUTED()));
            ui.add_space(8.0);
            ui.label(RichText::new(t(lang, "tip.msg3")).size(13.0).color(TEXT()));
            ui.add_space(8.0);
            ui.label(RichText::new(t(lang, "tip.msg4")).size(12.5).color(MUTED()));
            ui.add_space(6.0);
            ui.label(RichText::new(t(lang, "tip.thanks")).size(14.0).strong().color(ACCENT()));
        });
        ui.add_space(14.0);

        // ---- Botones ----
        let links: Vec<(&str, &str, Color32)> = [
            ("support.kofi", KOFI_URL, ACCENT()),
            ("support.paypal", PAYPAL_URL, CYAN()),
            ("support.sponsors", SPONSORS_URL, GREEN()),
        ]
        .into_iter()
        .filter(|(_, url, _)| link_ready(url))
        .collect();

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(720.0));
            ui.label(RichText::new(t(lang, "support.title")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            ui.label(RichText::new(t(lang, "support.body")).size(13.0).color(TEXT()));
            ui.add_space(10.0);
            if links.is_empty() {
                // Ningún enlace configurado todavía: se explica en vez de
                // dejar una tarjeta vacía sin sentido.
                ui.label(RichText::new(t(lang, "tip.no_links")).size(12.0).color(AMBER()));
            } else {
                ui.horizontal_wrapped(|ui| {
                    for (key, url, color) in &links {
                        let btn = egui::Button::new(
                            RichText::new(t(lang, key)).size(14.0).color(disco_ui::tinta_sobre(*color)).strong(),
                        )
                        .fill(*color)
                        .rounding(Rounding::same(10.0))
                        .min_size(egui::vec2(150.0, 40.0));
                        let resp = ui.add(btn);
                        gloss_paint(ui, &resp);
                        if resp.clicked() {
                            if let Err(e) = open::that(*url) {
                                self.toast(format!("{e}"));
                            }
                        }
                    }
                });
            }
            ui.add_space(6.0);
            ui.label(RichText::new(t(lang, "support.optional")).size(11.5).color(MUTED()));
        });

        // ---- Animación, enmarcada y pegada bajo el panel de apoyo ----
        //
        // Va aquí abajo a propósito: primero el mensaje y los botones, y la
        // animación como remate visual. Si no hay ningún GIF en la carpeta,
        // simplemente no se dibuja nada — nunca se enseña la ruta interna al
        // usuario, que además quedaría fea en una captura.
        if !self.tip_frames.is_empty() {
            // Fotograma que toca según el tiempo transcurrido, en bucle
            let total: f32 = self.tip_frames.iter().map(|(_, d)| *d).sum::<f32>().max(0.05);
            let elapsed = self
                .tip_started
                .map(|s| s.elapsed().as_secs_f32())
                .unwrap_or(0.0)
                % total;
            let mut acc = 0.0;
            let mut idx = 0;
            for (i, (_, d)) in self.tip_frames.iter().enumerate() {
                acc += *d;
                if elapsed < acc {
                    idx = i;
                    break;
                }
            }
            let (tex, _) = &self.tip_frames[idx];
            let ts = tex.size_vec2();

            // Se ajusta al ancho del panel de arriba para que queden alineados,
            // sin deformar la imagen y con tope de altura.
            let panel_w = ui.available_width().min(720.0);
            let mut w = panel_w;
            let mut h = w / ts.x.max(1.0) * ts.y;
            if h > 240.0 {
                h = 240.0;
                w = h / ts.y.max(1.0) * ts.x;
            }

            ui.add_space(10.0);
            // Marco oscuro estilizado: borde negro grueso + halo del acento
            egui::Frame::none()
                .fill(Color32::BLACK)
                .rounding(Rounding::same(14.0))
                .inner_margin(Margin::same(6.0))
                .stroke(Stroke::new(2.0f32, ACCENT().gamma_multiply(0.55)))
                .show(ui, |ui| {
                    ui.set_width(panel_w);
                    ui.vertical_centered(|ui| {
                        ui.add(
                            egui::Image::new(egui::load::SizedTexture::new(
                                tex.id(),
                                egui::vec2(w, h),
                            ))
                            .rounding(Rounding::same(9.0)),
                        );
                    });
                });
            // Repintado continuo para que la animación corra
            ui.ctx().request_repaint_after(Duration::from_millis(60));
        }
    }


    // ---------------- Vista Kemono / Coomer ----------------

    fn kemono_ui(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.lang;
        self.titulo(ui, t(lang, "kemono.title"), RichText::new(t(lang, "kemono.subtitle")));
        ui.add_space(14.0);

        let sitio = kemono::Sitio::ALL[self.kemono_sitio.min(kemono::Sitio::ALL.len() - 1)];
        let mut buscar = false;
        // (URL del creador, filtros) que se abre en Perfil al pulsar en un resultado.
        let mut abrir: Option<String> = None;

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(860.0));
            // Sitio
            ui.horizontal_wrapped(|ui| {
                for (i, s) in kemono::Sitio::ALL.iter().enumerate() {
                    let sel = self.kemono_sitio == i;
                    let btn = egui::Button::new(
                        RichText::new(s.nombre()).color(if sel { Color32::WHITE } else { MUTED() }),
                    )
                    .fill(if sel { ACCENT() } else { CARD_HOVER() })
                    .rounding(Rounding::same(8.0));
                    let r = ui.add(btn);
                    gloss_paint(ui, &r);
                    if r.clicked() && !sel {
                        self.kemono_sitio = i;
                        // Los servicios de un sitio no existen en el otro.
                        self.kemono_servicio.clear();
                        self.kemono_resultados.clear();
                        self.kemono_error.clear();
                    }
                }
            });
            ui.add_space(8.0);

            // Servicio
            ui.horizontal_wrapped(|ui| {
                // Sin poder partirse en dos líneas: así queda a la altura de los demás.
                ui.spacing_mut().interact_size.y = 27.0;
                ui.add_sized([0.0, 27.0], egui::Label::new(RichText::new(t(lang, "kemono.servicio")).size(12.0).color(MUTED())).extend());
                let todos = self.kemono_servicio.is_empty();
                if ui.selectable_label(todos, RichText::new(t(lang, "kemono.todos")).size(12.0)).clicked() {
                    self.kemono_servicio.clear();
                }
                for (clave, nombre) in sitio.servicios() {
                    let sel = self.kemono_servicio == *clave;
                    if ui.selectable_label(sel, RichText::new(*nombre).size(12.0)).clicked() {
                        self.kemono_servicio = if sel { String::new() } else { clave.to_string() };
                    }
                }
            });
            ui.add_space(8.0);

            // Nombre del creador
            ui.label(RichText::new(t(lang, "kemono.creador")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            fila(ui, |ui| {
                let te = ui.add_sized(
                    [360.0, 30.0],
                    campo(&mut self.kemono_busqueda).hint_text(pista_gris(t(lang, "kemono.creador_hint"))),
                );
                if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    buscar = true;
                }
                if self.kemono_cargando {
                    ui.spinner();
                    ui.label(RichText::new(t(lang, "kemono.cargando")).size(11.5).color(CYAN()));
                } else if primary_button(ui, t(lang, "kemono.buscar")).clicked() {
                    buscar = true;
                }
            });

            // Filtros de las publicaciones del creador que se abra
            ui.add_space(6.0);
            fila(ui, |ui| {
                ui.label(RichText::new(t(lang, "kemono.filtros")).size(12.0).color(MUTED()));
                ui.add_sized(
                    [220.0, 26.0],
                    campo(&mut self.kemono_q).hint_text(pista_gris(t(lang, "kemono.q_hint"))),
                );
                ui.add_sized(
                    [160.0, 26.0],
                    campo(&mut self.kemono_tag).hint_text(pista_gris(t(lang, "kemono.tag_hint"))),
                );
            });
            ui.add_space(6.0);
            ui.label(RichText::new(t(lang, "kemono.nota")).size(11.5).color(MUTED()));
            if !self.kemono_error.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(&self.kemono_error).size(11.5).color(RED()));
            }
        });

        if buscar {
            self.buscar_creadores_kemono();
        }

        // Resultados
        if !self.kemono_resultados.is_empty() {
            ui.add_space(12.0);
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width().min(860.0));
                ui.label(
                    RichText::new(i18n::kemono_encontrados(lang, self.kemono_resultados.len()))
                        .size(12.0)
                        .color(MUTED()),
                );
                ui.add_space(6.0);
                for c in &self.kemono_resultados {
                    ui.horizontal(|ui| {
                        if primary_button(ui, t(lang, "kemono.abrir")).clicked() {
                            abrir = Some(c.url(sitio));
                        }
                        ui.label(RichText::new(&c.nombre).strong().color(TEXT()));
                        ui.label(
                            RichText::new(sitio.servicio_legible(&c.service)).size(12.0).color(CYAN()),
                        );
                        ui.label(
                            RichText::new(i18n::kemono_favoritos(lang, c.favoritos)).size(11.5).color(MUTED()),
                        );
                        if ui.link(RichText::new("↗").size(12.0).color(CYAN())).on_hover_text(c.url(sitio)).clicked() {
                            let _ = open::that(c.url(sitio));
                        }
                    });
                }
            });
        }

        if let Some(mut url) = abrir {
            // Los filtros viajan en la URL, que es como los entiende tanto la
            // API como `kemono::clasificar`. Así la misma URL pegada a mano en
            // Perfil haría exactamente lo mismo.
            let mut params: Vec<String> = Vec::new();
            if !self.kemono_q.trim().is_empty() {
                params.push(format!("q={}", kemono::query_escape(self.kemono_q.trim())));
            }
            if !self.kemono_tag.trim().is_empty() {
                params.push(format!("tag={}", kemono::query_escape(self.kemono_tag.trim())));
            }
            if !params.is_empty() {
                url.push('?');
                url.push_str(&params.join("&"));
            }
            self.profile_url = url.clone();
            self.view = View::Profile;
            self.explorar_kemono(url, 1);
        }
    }

    // ---------------- Vista Booru ----------------

    fn booru_ui(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.lang;
        // El hueco que da la ventana, medido antes de pintar nada: ver `alto`.
        let alto_ventana = ui.available_height();
        self.titulo(ui, t(lang, "booru.title"), RichText::new(t(lang, "booru.subtitle")));
        ui.add_space(14.0);

        let site = &booru::SITES[self.booru_site.min(booru::SITES.len() - 1)];
        let mut do_search = false;

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            // Selector de sitio
            ui.horizontal_wrapped(|ui| {
                for (i, s) in booru::SITES.iter().enumerate() {
                    let sel = self.booru_site == i;
                    let btn = egui::Button::new(
                        RichText::new(s.name).color(if sel { Color32::WHITE } else { MUTED() }),
                    )
                    .fill(if sel { ACCENT() } else { CARD_HOVER() })
                    .rounding(Rounding::same(8.0));
                    let r = ui.add(btn);
                    gloss_paint(ui, &r);
                    if r.clicked() {
                        self.booru_site = i;
                        self.booru_page = 1;
                    }
                }
            });
            ui.add_space(8.0);

            // Etiquetas
            ui.label(RichText::new(t(lang, "booru.tags")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            fila(ui, |ui| {
                let te = ui.add_sized(
                    [420.0, 30.0],
                    campo(&mut self.booru_tags)
                        .hint_text(pista_gris("landscape scenery 1girl  ·  rating:general")),
                );
                // Enter también busca
                if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    do_search = true;
                }
                if self.booru_searching {
                    ui.spinner();
                    // Un sitio lento puede tenerte esperando el plazo entero.
                    // Sin esto la única salida era cerrar la aplicación, y
                    // cambiar de booru mientras tanto no hacía nada.
                    if soft_button(ui, t(lang, "gal.stop")).clicked() {
                        self.booru_cancel.store(true, Ordering::Relaxed);
                        self.booru_searching = false;
                        self.booru_epoch += 1;
                        self.booru_error = t(lang, "gal.stopped").to_string();
                    }
                } else if primary_button(ui, t(lang, "booru.search")).clicked() {
                    do_search = true;
                }

                // Ejemplos: además de dar por dónde empezar, enseñan la
                // convención de nombres de los boorus, que no es evidente.
                egui::ComboBox::from_id_source("booru_samples")
                    .selected_text(t(lang, "booru.samples"))
                    .width(190.0)
                    .show_ui(ui, |ui| {
                        for (label, tag) in booru::SAMPLE_TAGS {
                            if ui.selectable_label(false, *label).on_hover_text(*tag).clicked() {
                                self.booru_tags = tag.to_string();
                                self.booru_page = 1;
                                do_search = true;
                            }
                        }
                    });
            });

            // Filtros
            ui.add_space(6.0);
            fila(ui, |ui| {
                ui.label(RichText::new(t(lang, "booru.min_width")).size(12.0).color(MUTED()));
                ui.add(egui::DragValue::new(&mut self.booru_min_w).suffix(" px").range(0..=8000));
                ui.add_space(10.0);
                ui.label(RichText::new(t(lang, "booru.rating")).size(12.0).color(MUTED()));
                for (code, key) in [("", "booru.rating_all"), ("g", "booru.rating_safe"), ("s", "booru.rating_sensitive")] {
                    let sel = self.booru_rating == code;
                    if ui
                        .selectable_label(sel, RichText::new(t(lang, key)).size(12.0))
                        .clicked()
                    {
                        self.booru_rating = code.to_string();
                    }
                }
            });

            let cred = self.settings.cred(site.key);
            if site.needs_auth {
                if !cred.completo() {
                    ui.label(RichText::new(t(lang, "booru.needs_auth")).size(11.5).color(AMBER()));
                } else if !cred.user.trim().chars().all(|c| c.is_ascii_digit()) {
                    // Rellenado pero mal. Sin esto, Gelbooru contesta que
                    // faltan las credenciales que sí están puestas, y no hay
                    // forma de saber que el problema es el formato.
                    ui.label(RichText::new(t(lang, "set.booru_user_nan")).size(11.5).color(RED()));
                }
            } else if let Some(url_clave) = site.api_key_url {
                // NO es un error: el sitio funciona sin clave. Pero es la
                // diferencia entre pelearse con Cloudflare cada media hora y
                // no volver a pensar en ello, así que se dice antes de
                // buscar y no después del 403. Fuente: danbooru.donmai.us/wiki_pages/help:api.
                if cred.completo() {
                    ui.label(RichText::new(t(lang, "booru.api_ok")).size(11.5).color(GREEN()));
                } else {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(RichText::new(t(lang, "booru.api_sugerida")).size(11.5).color(AMBER()));
                        if ui.link(RichText::new(t(lang, "booru.api_generar")).size(11.5).color(CYAN())).clicked() {
                            let _ = open::that(url_clave);
                        }
                    });
                }
            }
            if self.galdl_cmd.is_none() {
                ui.label(RichText::new(t(lang, "profile.need_galdl")).size(11.5).color(RED()));
            }

            // Estado de la sesión ANTES de buscar, no después de fallar.
            // Estos cuatro sitios están tras Cloudflare y sin sesión la
            // búsqueda se va en el desafío hasta agotar el plazo.
            let url_prev = booru::search_url(site, &self.booru_tags);
            // Solo para quien SÍ usa cookies. A Danbooru y e621 no se les
            // manda ninguna, así que enseñar ahí el estado de una sesión que
            // no se usa sería describir algo que no ocurre.
            if !site.se_identifica() && !cred.completo() && booru_needs_cookies(&url_prev) {
                let ck = cookie_args(&self.settings);
                let con_ua = !self.settings.user_agent.trim().is_empty();
                if ck.is_empty() {
                    ui.label(RichText::new(t(lang, "booru.cf_none")).size(11.5).color(AMBER()));
                } else if !con_ua {
                    ui.label(RichText::new(t(lang, "booru.cf_no_ua")).size(11.5).color(AMBER()));
                } else {
                    // QUÉ sesión, no solo que hay una. Un cookies.txt tiene
                    // prioridad sobre el navegador elegido, así que se puede
                    // tener Chrome seleccionado y estar mandando un archivo
                    // viejo exportado de Firefox sin enterarse. Decir «se manda
                    // tu sesión» sin decir cuál es la misma clase de mentira
                    // que decía el receptor cuando afirmaba estar escuchando.
                    let fuente = if ck.first().map(|a| a == "--cookies").unwrap_or(false) {
                        std::path::Path::new(ck.get(1).map(|s| s.as_str()).unwrap_or(""))
                            .file_name()
                            .map(|f| f.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "cookies.txt".into())
                    } else {
                        ck.get(1).cloned().unwrap_or_default()
                    };
                    // «Se manda tu sesión» era verdad y aun así el aviso
                    // mentía: el archivo puede traer treinta cookies del sitio
                    // y ninguna ser la `cf_clearance` que el 403 pide, o
                    // traerla caducada. Un VERDE junto a un 403 es el peor
                    // aviso posible, así que aquí se mira lo que hay dentro.
                    let es_archivo = ck.first().map(|a| a == "--cookies").unwrap_or(false);
                    let ruta = if es_archivo {
                        ck.get(1).cloned().unwrap_or_default()
                    } else {
                        String::new()
                    };
                    let dominio = site.dominio().to_string();
                    let fresco = self
                        .booru_cf
                        .as_ref()
                        .is_some_and(|(r, d, _, t)| {
                            *r == ruta && *d == dominio && t.elapsed().as_secs() < 3
                        });
                    if !fresco {
                        let est: Option<v2ph::Clearance> = if es_archivo {
                            let ahora = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_secs() as i64)
                                .unwrap_or(0);
                            // Un archivo ilegible no se puede juzgar, y decir
                            // «ausente» sería inventarse el motivo: `None`.
                            std::fs::read_to_string(&ruta)
                                .ok()
                                .map(|txt| v2ph::clearance_de(&txt, &dominio, ahora))
                        } else if ck.get(1).is_some_and(|n| n.eq_ignore_ascii_case("firefox")) {
                            // Del navegador solo llega la cabecera ya montada:
                            // se sabe si está, no cuándo caduca. Y leerlo solo
                            // funciona con Firefox; con cualquier otro no se
                            // sabe nada, y eso NO es lo mismo que «no está».
                            match cookies::firefox_cookie_header_diag(&dominio).cookie {
                                Some(h) if v2ph::header_tiene_clearance(&h) => {
                                    Some(v2ph::Clearance::Presente)
                                }
                                Some(_) => Some(v2ph::Clearance::Ausente),
                                None => None,
                            }
                        } else {
                            None
                        };
                        self.booru_cf =
                            Some((ruta.clone(), dominio.clone(), est, std::time::Instant::now()));
                    }
                    let est = self.booru_cf.as_ref().and_then(|(_, _, e, _)| *e);
                    // El caso por defecto —`None` y `Presente`— vuelve al aviso
                    // de siempre: dice lo que se sabe seguro, que la sesión y
                    // el User-Agent salen, sin prometer que sirvan.
                    let (txt_cf, color_cf) = match est {
                        Some(v2ph::Clearance::Vigente { queda }) => (
                            format!(
                                "{}  ({} {})",
                                t(lang, "booru.cf_viva"),
                                queda / 60,
                                t(lang, "booru.cf_min")
                            ),
                            GREEN(),
                        ),
                        Some(v2ph::Clearance::Caducada { hace }) => (
                            format!(
                                "{}  ({} {})",
                                t(lang, "booru.cf_caducada"),
                                hace / 60,
                                t(lang, "booru.cf_min")
                            ),
                            AMBER(),
                        ),
                        // `SinDominio` va aquí y no al caso por defecto: un
                        // archivo sin NI UNA cookie de este sitio es todavía
                        // menos válido que uno al que solo le falta la
                        // `cf_clearance`, y dejarlo caer en el verde repetiría
                        // exactamente el fallo que este bloque viene a quitar.
                        Some(v2ph::Clearance::Ausente) | Some(v2ph::Clearance::SinDominio) => {
                            (t(lang, "booru.cf_falta").to_string(), AMBER())
                        }
                        _ => (t(lang, "booru.cf_ok").to_string(), GREEN()),
                    };
                    ui.label(
                        RichText::new(format!("{txt_cf}  ({fuente})"))
                            .size(11.5)
                            .color(color_cf),
                    );
                    if ck.first().map(|a| a == "--cookies").unwrap_or(false)
                        && self.settings.use_browser_cookies
                    {
                        ui.label(RichText::new(t(lang, "booru.cf_file_wins")).size(11.0).color(AMBER()));
                    }
                }
            }
        });

        // Lo que respondió gallery-dl, a la vista hasta la siguiente búsqueda.
        // Distinguir un 429 de un «no hay resultados» o de un sitio caído es la
        // diferencia entre esperar un minuto y perder una tarde.
        if !self.booru_error.is_empty() {
            ui.add_space(8.0);
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width().min(760.0));
                ui.label(RichText::new(t(lang, "booru.failed")).size(11.0).color(RED()).strong());
                ui.add_space(4.0);
                ui.label(RichText::new(&self.booru_error).size(11.5).color(AMBER()).monospace());
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if soft_button(ui, t(lang, "booru.copy_diag")).clicked() {
                        let d = self.booru_error.clone();
                        ui.output_mut(|o| o.copied_text = d);
                        self.toast(t(lang, "cap.post_copied"));
                    }
                    // REPETIR CON DETALLE. Un «no respondió en 45 s» no
                    // distingue un sitio caído de una credencial mal puesta ni
                    // de un cortafuegos que retiene la petición. `-v` sí.
                    // Es a petición, y con `--range 1-1`: lo más suave que se
                    // le puede pedir a un sitio que acaba de fallar.
                    if self.galdl_verbose_corriendo {
                        ui.label(RichText::new(t(lang, "booru.verbose_corriendo")).size(11.5).color(MUTED()));
                    } else if soft_button(ui, t(lang, "booru.probar")).clicked() {
                        // LA PRUEBA DE RED VA PRIMERO. Separa DNS, TCP y TLS,
                        // que es lo que distingue «no llego» de «no me dejan»
                        // — y no lo hace gallery-dl, sino el cliente nativo:
                        // si uno llega y el otro no, el sospechoso cambia.
                        let host = site.dominio().to_string();
                        let cl = self.client.clone();
                        let tx = self.tx.clone();
                        self.galdl_verbose.clear();
                        self.galdl_verbose_corriendo = true;
                        self.rt.spawn(async move {
                            let pasos = probar_conexion(&cl, &host).await;
                            let mut t = format!("--- {host} ---\n");
                            t.push_str(&pasos.join("\n"));
                            for p in proxy_del_sistema() {
                                t.push_str(&format!("\nproxy del sistema: {p}"));
                            }
                            let _ = tx.send(Ev::GaldlVerbose(t));
                        });
                    } else if soft_button(ui, t(lang, "booru.verbose")).clicked() {
                        if let Some(prog) = self.galdl_cmd.clone() {
                            let c = self.settings.cred(site.key);
                            let auth = booru::auth_config(site, &c.user, &c.key);
                            let (ck, ua) = sesion_para_booru(site, &self.settings, &c);
                            let url = booru::search_url(site, &self.booru_tags);
                            self.galdl_verbose.clear();
                            self.galdl_verbose_corriendo = true;
                            self.rt.spawn(galdl_verbose(
                                prog, url, auth, ck, ua, self.settings.forzar_ipv4, self.tx.clone(),
                            ));
                        }
                    }
                });
                if !self.galdl_verbose.is_empty() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(t(lang, "booru.verbose_hint")).size(11.0).color(MUTED()));
                    egui::ScrollArea::vertical()
                        .max_height(220.0)
                        .id_source("galdl_verbose")
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(&self.galdl_verbose).size(10.5).monospace().color(MUTED()),
                            );
                        });
                    if soft_button(ui, t(lang, "booru.copy_diag")).clicked() {
                        let d = self.galdl_verbose.clone();
                        ui.output_mut(|o| o.copied_text = d);
                        self.toast(t(lang, "cap.post_copied"));
                    }
                }
                ui.add_space(4.0);
                // Ayuda específica cuando el motor ya ha dicho QUÉ pasa. La
                // guía genérica de abajo es para cuando no lo dice.
                if self.booru_error.to_ascii_lowercase().contains("cloudflare")
                    || self.booru_error.contains("403")
                {
                    ui.label(RichText::new(t(lang, "booru.cf_403")).size(11.5).color(AMBER()));
                    // El dominio del sitio ACTIVO, no uno fijo. La cookie va
                    // atada a quien la emitió, así que nombrar otro manda al
                    // usuario a por algo que no le sirve.
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t(lang, "booru.cf_visita")).size(11.5).color(AMBER()));
                        if soft_button(ui, site.dominio()).clicked() {
                            let _ = open::that(format!("https://{}/", site.dominio()));
                        }
                    });
                    ui.add_space(4.0);
                }
                ui.label(RichText::new(t(lang, "booru.failed_help")).size(11.0).color(MUTED()));
            });
        }

        if do_search && !self.booru_searching {
            if let Some(prog) = self.galdl_cmd.clone() {
                // Buscar otra cosa es empezar: en la página 7 de lo nuevo puede
                // no haber nada.
                self.booru_page = 1;
                self.booru_searching = true;
                self.booru_posts.clear();
                self.booru_error.clear();
                let url = booru::search_url(site, &self.booru_tags);
                let c = self.settings.cred(site.key);
                let auth = booru::auth_config(site, &c.user, &c.key);
                let tx = self.tx.clone();
                let page = self.booru_page;
                self.booru_epoch += 1;
                let ep = self.booru_epoch;
                // Se baja la bandera al empezar. Sin esto, la primera
                // cancelación dejaría el buscador inservible para siempre.
                self.booru_cancel.store(false, Ordering::Relaxed);
                let cancel = self.booru_cancel.clone();
                let (ck, ua) = sesion_para_booru(site, &self.settings, &c);
                self.rt.spawn(booru_search(
                    prog, url, page, 40, auth, tx, ep, cancel, ck, ua, self.settings.forzar_ipv4,
                ));
            } else {
                self.toast(t(lang, "profile.need_galdl"));
            }
        }

        // Vacía pero no la primera: hace falta poder volver.
        if self.booru_posts.is_empty() && (self.booru_page < 2 || self.booru_searching) {
            return;
        }
        ui.add_space(12.0);

        // Filtrado local (resolución y clasificación)
        let min_w = self.booru_min_w;
        let rating = self.booru_rating.clone();
        let visible: Vec<usize> = self
            .booru_posts
            .iter()
            .enumerate()
            .filter(|(_, p)| p.width >= min_w)
            .filter(|(_, p)| rating.is_empty() || p.rating == rating)
            .map(|(i, _)| i)
            .collect();

        let sel_count = visible.iter().filter(|&&i| self.booru_posts[i].selected).count();

        // Barra de acciones (aplicadas tras pintar, para no romper índices)
        let mut set_all: Option<bool> = None;
        let mut page_delta: i32 = 0;
        // Al pasar de página se sigue viendo la de antes hasta que llega la
        // nueva, y con la línea ocupada tarda. Lo que se marcara mientras se
        // perdía: apagada, se ve que aún no es la que se ha pedido.
        let cargando = self.booru_searching;
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(i18n::booru_summary(lang, visible.len(), sel_count)).strong(),
                );
                // Cuarenta recuadros en blanco tienen que decir por qué.
                if self.booru_thumb_fallos.0 > 0 {
                    ui.label(
                        RichText::new(format!(
                            "  ⚠ {} {} — {}",
                            self.booru_thumb_fallos.0,
                            t(lang, "booru.thumb_fallos"),
                            self.booru_thumb_fallos.1
                        ))
                        .size(11.0)
                        .color(AMBER()),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if soft_button(ui, "▶").on_hover_text(t(lang, "booru.next")).clicked() {
                        page_delta = 1;
                    }
                    ui.label(RichText::new(format!("{}", self.booru_page)).color(CYAN()));
                    if self.booru_page > 1
                        && soft_button(ui, "◀").on_hover_text(t(lang, "booru.prev")).clicked()
                    {
                        page_delta = -1;
                    }
                    ui.add_space(10.0);
                    ui.add_enabled_ui(!cargando, |ui| {
                        if soft_button(ui, t(lang, "btn.none")).clicked() {
                            set_all = Some(false);
                        }
                        if soft_button(ui, t(lang, "btn.all")).clicked() {
                            set_all = Some(true);
                        }
                    });
                });
            });
        });
        ui.add_space(8.0);

        // Rejilla de miniaturas
        let (cols, celda) = rejilla_booru(ui.available_width() - ui.spacing().scroll.allocated_width());
        let caja = egui::vec2(celda, (celda * 1.3).round());
        // Lo que quede de ventana, menos el botón de abajo. Se mide desde el
        // principio de la página y no desde el cursor: al bajar la página, el
        // cursor sube, y la rejilla crecería sin fin.
        //
        // NO con `clip_rect()`: egui lo recorta solo cuando la página ya no
        // cabe, así que la rejilla crecía, dejaba de caber, encogía y volvía a
        // caber, un fotograma sí y otro no. Con descargas en marcha se repinta
        // sin parar y el botón de añadir saltaba: el clic caía en la foto de
        // debajo y la desmarcaba.
        let gastado = ui.cursor().top() - ui.min_rect().top();
        let alto = alto_rejilla_booru(alto_ventana, gastado);
        let client = self.client.clone();
        let tx = self.tx.clone();
        let rt = self.rt.handle().clone();
        let mut pending = std::mem::take(&mut self.booru_pending);
        let mut toggle: Option<usize> = None;

        egui::ScrollArea::vertical()
            .id_source("booru_rejilla")
            .max_height(alto)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if cargando {
                    ui.disable();
                }
                egui::Grid::new("booru_grid").spacing([10.0, 10.0]).show(ui, |ui| {
                    for (n, &i) in visible.iter().enumerate() {
                        let p = &self.booru_posts[i];
                        // Descarga perezosa de la miniatura
                        if !self.booru_thumbs.contains_key(&p.id)
                            && !pending.contains(&p.id)
                            && pending.len() < 60
                        {
                            pending.insert(p.id);
                            rt.spawn(fetch_booru_thumb(
                                client.clone(),
                                p.id,
                                p.preview_url.clone(),
                                tx.clone(),
                                Ev::BooruThumb,
                            ));
                        }

                        let sel = p.selected;
                        egui::Frame::none()
                            .fill(if sel { ACCENT().gamma_multiply(0.25) } else { CARD() })
                            .rounding(Rounding::same(10.0))
                            .stroke(Stroke::new(
                                if sel { 2.0f32 } else { 1.0f32 },
                                if sel { ACCENT() } else { CARD_HOVER() },
                            ))
                            .inner_margin(Margin::same(6.0))
                            .show(ui, |ui| {
                                ui.set_width(celda);
                                ui.vertical(|ui| {
                                    // La imagen entera, sin deformarla: para
                                    // elegir hay que verla como es.
                                    let resp = ui.allocate_response(caja, egui::Sense::click());
                                    ui.painter().rect_filled(resp.rect, Rounding::same(6.0), BG());
                                    if let Some(tex) = self.booru_thumbs.get(&p.id) {
                                        let ts = tex.size_vec2().max(egui::vec2(1.0, 1.0));
                                        let cabe = ts * (caja / ts).min_elem();
                                        egui::Image::new(egui::load::SizedTexture::new(tex.id(), cabe))
                                            .rounding(Rounding::same(6.0))
                                            .paint_at(ui, egui::Rect::from_center_size(resp.rect.center(), cabe));
                                    }
                                    if resp.clicked() {
                                        toggle = Some(i);
                                    }
                                    // Datos útiles sin saturar: resolución y peso
                                    ui.label(
                                        RichText::new(format!("{}×{}", p.width, p.height))
                                            .size(10.5)
                                            .color(if p.width >= 1920 { GREEN() } else { MUTED() }),
                                    );
                                    ui.horizontal(|ui| {
                                        // Marca los vídeos: los boorus también
                                        // alojan webm/mp4 y conviene saberlo
                                        // antes de encolar 40 «imágenes».
                                        if !p.is_image() {
                                            ui.label(RichText::new("🎬").size(10.0).color(CYAN()));
                                        }
                                        ui.label(
                                            RichText::new(format!(".{}", p.ext))
                                                .size(10.0)
                                                .color(MUTED()),
                                        );
                                        if p.file_size > 0 {
                                            ui.label(
                                                RichText::new(fmt_size(p.file_size as f64))
                                                    .size(10.0)
                                                    .color(MUTED()),
                                            );
                                        }
                                    });
                                    // Autor, si el booru lo expone. Se recorta
                                    // para no romper la rejilla.
                                    if !p.artist.is_empty() {
                                        let a: String = p.artist.chars().take(20).collect();
                                        ui.label(RichText::new(a).size(9.5).color(ACCENT()))
                                            .on_hover_text(&p.artist);
                                    }
                                });
                            });

                        if (n + 1) % cols == 0 {
                            ui.end_row();
                        }
                    }
                });
            });

        self.booru_pending = pending;
        if let Some(i) = toggle {
            self.booru_posts[i].selected = !self.booru_posts[i].selected;
        }
        if let Some(v) = set_all {
            for &i in &visible {
                self.booru_posts[i].selected = v;
            }
        }
        if page_delta != 0 {
            self.booru_page = (self.booru_page as i32 + page_delta).max(1) as u32;
            if let Some(prog) = self.galdl_cmd.clone() {
                self.booru_searching = true;
                let url = booru::search_url(site, &self.booru_tags);
                let c = self.settings.cred(site.key);
                let auth = booru::auth_config(site, &c.user, &c.key);
                self.booru_epoch += 1;
                let ep = self.booru_epoch;
                self.booru_cancel.store(false, Ordering::Relaxed);
                let cancel = self.booru_cancel.clone();
                let (ck, ua) = sesion_para_booru(site, &self.settings, &c);
                self.rt.spawn(booru_search(
                    prog,
                    url,
                    self.booru_page,
                    40,
                    auth,
                    self.tx.clone(),
                    ep,
                    cancel,
                    ck,
                    ua,
                    self.settings.forzar_ipv4,
                ));
            }
        }

        ui.add_space(10.0);
        if primary_button(ui, &i18n::booru_add(lang, sel_count)).clicked() && sel_count > 0 {
            let site_name = site.name.to_string();
            let chosen: Vec<(String, String, String, String)> = visible
                .iter()
                .filter(|&&i| self.booru_posts[i].selected)
                .map(|&i| {
                    let p = &self.booru_posts[i];
                    (
                        p.file_url.clone(),
                        p.id.to_string(),
                        p.preview_url.clone(),
                        // El primer artista etiquetado sirve de carpeta/autor:
                        // así la subcarpeta por autor tiene sentido también aquí.
                        p.artist.split_whitespace().next().unwrap_or("").to_string(),
                    )
                })
                .collect();
            let n = chosen.len();
            for (url, id, thumb, artist) in chosen {
                // El original va por el motor HTTP nativo: máxima calidad y
                // reanudación. La miniatura alimenta la vista de la cola.
                let author = if artist.is_empty() { site_name.clone() } else { artist };
                self.add_url(&url, &author, "", "", &id, &thumb);
            }
            // Ya están en la cola: al volver a por más, se empieza de cero.
            self.booru_posts.iter_mut().for_each(|p| p.selected = false);
            self.toast(i18n::added_to_queue(lang, n));
            self.view = View::Downloads;
        }
    }

    // ---------------- Vista de ajustes ----------------

    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.lang;
        // Aquí sí: quien abre Ajustes está mirando sus motores.
        if self.galdl_cmd.is_some() {
            self.pedir_ultima_galdl();
        }
        self.titulo(ui, t(lang, "set.title"), RichText::new(""));
        ui.add_space(16.0);

        // ---- Idioma ----
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "set.language")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            fila(ui, |ui| {
                ui.label(t(lang, "set.language_label"));
                for l in Lang::ALL {
                    let selected = self.settings.lang == l;
                    let btn = egui::Button::new(
                        RichText::new(l.label()).color(if selected { Color32::WHITE } else { MUTED() }),
                    )
                    .fill(if selected { ACCENT() } else { CARD_HOVER() })
                    .rounding(Rounding::same(8.0));
                    let resp = ui.add(btn);
                    gloss_paint(ui, &resp);
                    if resp.clicked() {
                        self.settings.lang = l;
                        i18n::set_lang(l);
                    }
                }
            });
        });
        ui.add_space(12.0);

        // ---- Tema / skin ----
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "set.theme")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for th in Theme::ALL {
                    let selected = self.settings.theme == th;
                    // Cada botón se tiñe con el acento de SU tema: se ve al vuelo
                    let swatch = th.palette().accent;
                    let btn = egui::Button::new(
                        RichText::new(th.label(lang)).color(if selected { Color32::WHITE } else { MUTED() }),
                    )
                    .fill(if selected { swatch } else { CARD_HOVER() })
                    .stroke(Stroke::new(1.0f32, swatch.gamma_multiply(0.7)))
                    .rounding(Rounding::same(8.0));
                    let resp = ui.add(btn);
                    gloss_paint(ui, &resp);
                    if resp.clicked() && !selected {
                        self.settings.theme = th;
                        // Aplicar en caliente: paleta primero, luego el estilo
                        set_palette(th);
                        apply_theme(ui.ctx());
                        icono::Icono::from(th).aplicar(ui.ctx());
                    }
                }
            });
            ui.label(RichText::new(t(lang, "set.theme_note")).size(11.5).color(MUTED()));

            // ---- Imagen de fondo personalizada ----
            ui.add_space(10.0);
            ui.label(RichText::new(t(lang, "set.bg_image")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            // Selector de modo. Los tres son excluyentes y cada uno enseña solo
            // sus propios controles: mezclarlos dejaba la tarjeta ilegible.
            ui.horizontal(|ui| {
                for (m, k) in [
                    (ModoFondo::Ninguno, "set.bg_none"),
                    (ModoFondo::Imagen, "set.bg_one"),
                    (ModoFondo::Pase, "set.bg_slideshow"),
                ] {
                    if ui
                        .selectable_label(self.settings.bg_modo == m, t(lang, k))
                        .clicked()
                    {
                        self.settings.bg_modo = m;
                        if m == ModoFondo::Pase {
                            // Forzar reindexado al entrar: las carpetas pueden
                            // haber cambiado desde la última vez.
                            self.bg_firma.clear();
                        } else {
                            self.bg_cambio = None;
                            self.bg_saliente = None;
                            self.bg_mezcla = 1.0;
                        }
                        if m == ModoFondo::Imagen {
                            self.bg_loaded_from.clear(); // recargar la fija
                        }
                    }
                }
            });
            ui.add_space(6.0);
            if self.settings.bg_modo == ModoFondo::Imagen {
            ui.horizontal(|ui| {
                if soft_button(ui, t(lang, "set.bg_pick")).clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter(msg_lang("Imagen", "Image"), &["png", "jpg", "jpeg", "webp", "bmp"])
                        .pick_file()
                    {
                        self.settings.bg_image = p.to_string_lossy().into_owned();
                    }
                }
                if !self.settings.bg_image.is_empty()
                    && soft_button(ui, t(lang, "set.bg_clear")).clicked()
                {
                    self.settings.bg_image.clear();
                }
            });
            if !self.settings.bg_image.is_empty() {
                // Nombre del archivo, no la ruta entera: cabe y se lee mejor
                let name = std::path::Path::new(&self.settings.bg_image)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                ui.label(RichText::new(name).size(11.0).color(CYAN()));
            }
            }
            self.bg_pase_ui(ui, lang);
            ui.label(RichText::new(t(lang, "set.bg_note")).size(11.5).color(MUTED()));
        });
        ui.add_space(12.0);

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "set.folder")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            fila(ui, |ui| {
                let mut dest = self.settings.dest.clone();
                if ui
                    .add_sized([380.0, 30.0], campo(&mut dest))
                    .changed()
                {
                    self.settings.dest = dest;
                }
                if soft_button(ui, t(lang, "btn.browse")).clicked() {
                    if let Some(d) = rfd::FileDialog::new().pick_folder() {
                        self.settings.dest = d.to_string_lossy().into_owned();
                    }
                }
                if soft_button(ui, t(lang, "btn.open")).clicked() {
                    let _ = open::that(&self.settings.dest);
                }
            });
            ui.checkbox(&mut self.settings.per_author, t(lang, "set.per_author"));
        });
        ui.add_space(12.0);

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "set.downloads")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(t(lang, "set.concurrency"));
                ui.add(egui::Slider::new(&mut self.settings.concurrency, 1..=8).show_value(false));
                ui.label(self.settings.concurrency.to_string());
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(t(lang, "set.conexiones"));
                ui.add(egui::Slider::new(&mut self.settings.http_conexiones, 1..=8).show_value(false));
                ui.label(self.settings.http_conexiones.to_string());
            });
            ui.label(RichText::new(t(lang, "set.conexiones_note")).size(11.5).color(MUTED()));
            ui.add_space(6.0);
            self.ajuste_control(ui);
            ui.add_space(6.0);
            ui.checkbox(&mut self.settings.continuar_al_abrir, t(lang, "set.continuar"));
            ui.label(RichText::new(t(lang, "set.continuar_note")).size(11.5).color(MUTED()));
            ui.add_space(6.0);
            self.ajuste_calidad(ui);
            ui.add_space(6.0);
            ui.checkbox(&mut self.settings.prefer_bitrate, t(lang, "set.prefer_br"));
            ui.label(RichText::new(t(lang, "set.prefer_br_note")).size(11.5).color(MUTED()));
            ui.add_space(8.0);
            ui.checkbox(&mut self.settings.post_to_grid, t(lang, "set.post_grid"));
            ui.label(RichText::new(t(lang, "set.post_grid_note")).size(11.5).color(MUTED()));
        });
        ui.add_space(12.0);

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            self.ajuste_novedades(ui);
        });
        ui.add_space(12.0);

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            self.ajuste_llavero(ui);
        });
        ui.add_space(12.0);

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "set.linkgrabber")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            let clip = ui.checkbox(
                &mut self.settings.clipboard_watch,
                t(lang, "set.clip_watch"),
            );
            if clip.changed() {
                self.clip_enabled
                    .store(self.settings.clipboard_watch, Ordering::Relaxed);
            }
            if self.settings.clipboard_watch {
                ui.checkbox(
                    &mut self.settings.auto_start_clipboard,
                    t(lang, "set.clip_autostart"),
                );
                let any = ui.checkbox(
                    &mut self.settings.grab_any_url,
                    t(lang, "set.clip_any"),
                );
                if any.changed() {
                    self.grab_any_flag
                        .store(self.settings.grab_any_url, Ordering::Relaxed);
                }
            }
        });
        ui.add_space(12.0);

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "set.receiver")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            let chk = ui.checkbox(&mut self.settings.receiver_enabled, t(lang, "cap.enable"));
            if chk.changed() {
                self.recv_enabled
                    .store(self.settings.receiver_enabled, Ordering::Relaxed);
            }
            fila(ui, |ui| {
                ui.label(t(lang, "set.receiver_port"));
                ui.add(egui::DragValue::new(&mut self.settings.receiver_port).range(1024..=65535));
            });
            ui.label(RichText::new(t(lang, "cap.note_restart")).size(11.5).color(MUTED()));
        });
        ui.add_space(12.0);

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "set.cookies")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            ui.checkbox(
                &mut self.settings.use_browser_cookies,
                t(lang, "set.cookies_use"),
            );
            if self.settings.use_browser_cookies {
                fila(ui, |ui| {
                    ui.label(t(lang, "set.cookies_browser"));
                    egui::ComboBox::from_id_source("cookies_browser")
                        .selected_text(&self.settings.cookies_browser)
                        .show_ui(ui, |ui| {
                            // Firefox primero: es el único no afectado por App-Bound Encryption
                            for b in ["firefox", "chrome", "edge", "brave", "opera", "vivaldi", "chromium"] {
                                let label = if b == "firefox" { "firefox  ✔" } else { b };
                                ui.selectable_value(&mut self.settings.cookies_browser, b.to_string(), label);
                            }
                        });
                });
                ui.label(RichText::new(t(lang, "set.cookies_note")).size(11.5).color(MUTED()));
                // App-Bound Encryption es una protección de Windows. En Linux
                // y macOS las cookies de Chromium SÍ se pueden leer, así que
                // enseñar ahí este aviso desanima de algo que funciona.
                if cfg!(windows) && self.settings.cookies_browser != "firefox" {
                    ui.label(RichText::new(t(lang, "set.cookies_warn")).size(11.5).color(AMBER()));
                } else if self.settings.cookies_browser != "firefox" {
                    ui.label(RichText::new(t(lang, "set.cookies_unix")).size(11.5).color(CYAN()));
                }
            }
            ui.add_space(6.0);
            ui.label(RichText::new(t(lang, "set.cookies_file")).size(11.5).color(MUTED()));
            fila(ui, |ui| {
                let mut f = self.settings.cookies_file.clone();
                if ui
                    .add_sized([300.0, 26.0], campo(&mut f).hint_text(pista_gris("cookies.txt")))
                    .changed()
                {
                    self.settings.cookies_file = f;
                }
                if soft_button(ui, t(lang, "btn.pick_file")).clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("cookies.txt", &["txt"])
                        .pick_file()
                    {
                        self.settings.cookies_file = p.to_string_lossy().into_owned();
                    }
                }
                if !self.settings.cookies_file.is_empty() && soft_button(ui, t(lang, "btn.clear")).clicked() {
                    self.settings.cookies_file.clear();
                }
            });
            if !self.settings.cookies_file.is_empty() {
                ui.label(RichText::new(t(lang, "set.cookies_file_note")).size(11.5).color(MUTED()));
            }

            ui.add_space(8.0);
            ui.separator();
            ui.label(RichText::new(t(lang, "set.ua")).size(11.0).color(MUTED()).strong());
            fila(ui, |ui| {
                let ancho = (ui.available_width() - 90.0).max(200.0);
                ui.add_sized(
                    [ancho, 26.0],
                    campo(&mut self.settings.user_agent)
                        .hint_text(pista_gris(UA)),
                );
                if soft_button(ui, t(lang, "set.ua_clear")).clicked() {
                    self.settings.user_agent.clear();
                }
            });
            ui.horizontal(|ui| {
                // Se le abre al navegador una dirección del receptor local: al
                // pedirla manda su User-Agent en la cabecera, y de ahí se lee.
                // Nada que teclear, nada que adivinar, y vale para cualquier
                // navegador y cualquier sistema.
                if primary_button(ui, t(lang, "set.ua_detect")).clicked() {
                    if self.settings.receiver_enabled {
                        let url = format!("http://127.0.0.1:{}/ua", self.settings.receiver_port);
                        if open::that(&url).is_err() {
                            self.toast(url);
                        }
                    } else {
                        // Sin receptor no hay a quién preguntar
                        self.toast(t(lang, "set.ua_need_receiver"));
                    }
                }
                if !self.settings.user_agent.is_empty() {
                    ui.label(RichText::new("✔").size(13.0).color(GREEN()));
                }
            });
            ui.label(RichText::new(t(lang, "set.ua_note")).size(11.5).color(MUTED()));
        });
        ui.add_space(12.0);

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "set.history")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            self.ajuste_historial(ui);
            ui.add_space(6.0);
            let archive = galdl_archive_path();
            let size = std::fs::metadata(&archive).map(|m| m.len()).unwrap_or(0);
            ui.label(
                RichText::new(if size > 0 {
                    format!("{}  ·  {}", archive.display(), fmt_size(size as f64))
                } else {
                    archive.display().to_string()
                })
                .size(11.0)
                .color(MUTED()),
            );
            if soft_button(ui, t(lang, "btn.clear_history")).clicked() {
                let habia = self.historial.cuantos() > 0;
                if let Err(e) = self.historial.borrar() {
                    self.cola_aviso = i18n::cola_sin_guardar(lang, &e.to_string());
                }
                let msg = if std::fs::remove_file(&archive).is_ok() || habia {
                    t(lang, "toast.history_cleared")
                } else {
                    t(lang, "toast.history_empty")
                };
                self.toast(msg);
            }
            ui.label(RichText::new(t(lang, "set.history_note")).size(11.5).color(MUTED()));
        });
        ui.add_space(12.0);

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "eng.ytdlp")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            if self.ytdlp_installing {
                ui.add(
                    egui::ProgressBar::new(self.ytdlp_progress)
                        .fill(CYAN())
                        .show_percentage(),
                );
                ui.label(RichText::new(t(lang, "eng.ytdlp_downloading")).color(MUTED()));
            } else if self.ytdlp_ok == Some(true) {
                ui.label(RichText::new(t(lang, "eng.ytdlp_ok")).color(GREEN()));
                if let Some(cmd) = &self.ytdlp_cmd {
                    ui.label(RichText::new(cmd.as_str()).size(11.5).color(MUTED()));
                }
                if soft_button(ui, t(lang, "btn.update_latest")).clicked() {
                    self.ytdlp_installing = true;
                    self.ytdlp_progress = 0.0;
                    let client = self.client.clone();
                    let tx = self.tx.clone();
                    self.rt.spawn(install_ytdlp(client, tx));
                }
            } else {
                ui.label(RichText::new(t(lang, "eng.ytdlp_missing")).color(AMBER()));
                if primary_button(ui, t(lang, "eng.install_ytdlp")).clicked() {
                    self.ytdlp_installing = true;
                    self.ytdlp_progress = 0.0;
                    let client = self.client.clone();
                    let tx = self.tx.clone();
                    self.rt.spawn(install_ytdlp(client, tx));
                }
                ui.label(RichText::new(t(lang, "eng.ytdlp_note")).size(11.5).color(MUTED()));
            }
        });
        ui.add_space(12.0);

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "eng.galdl")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            if self.galdl_installing {
                ui.add(
                    egui::ProgressBar::new(self.galdl_progress)
                        .fill(CYAN())
                        .show_percentage(),
                );
                ui.label(RichText::new(t(lang, "eng.galdl_downloading")).color(MUTED()));
            } else if let Some(cmd) = self.galdl_cmd.clone() {
                ui.label(RichText::new(t(lang, "eng.galdl_ok")).color(GREEN()));
                ui.label(RichText::new(cmd).size(11.5).color(MUTED()));
                if let Some(v) = &self.galdl_version {
                    let (texto, color) = if self.galdl_desfasado() {
                        (i18n::galdl_version(lang, v, self.galdl_ultima.as_deref(), true), AMBER())
                    } else {
                        (i18n::galdl_version(lang, v, self.galdl_ultima.as_deref(), false), MUTED())
                    };
                    ui.label(RichText::new(texto).size(11.5).color(color));
                }
                if let Some(dias) = self.galdl_edad_dias {
                    // Más de tres semanas es más de dos versiones de gallery-dl,
                    // que sale cada semana. Con Instagram eso es la diferencia
                    // entre listar y un `KeyError`.
                    let (texto, color) = if dias > 21 {
                        (i18n::galdl_edad(lang, dias, true), AMBER())
                    } else {
                        (i18n::galdl_edad(lang, dias, false), MUTED())
                    };
                    ui.label(RichText::new(texto).size(11.5).color(color));
                }
                if soft_button(ui, t(lang, "btn.update_latest")).clicked() {
                    self.galdl_installing = true;
                    self.galdl_progress = 0.0;
                    let client = self.client.clone();
                    let tx = self.tx.clone();
                    self.rt.spawn(install_gallerydl(client, tx));
                }
            } else {
                ui.label(RichText::new(t(lang, "eng.galdl_missing")).color(AMBER()));
                if primary_button(ui, t(lang, "eng.install_galdl")).clicked() {
                    self.galdl_installing = true;
                    self.galdl_progress = 0.0;
                    let client = self.client.clone();
                    let tx = self.tx.clone();
                    self.rt.spawn(install_gallerydl(client, tx));
                }
                ui.label(RichText::new(t(lang, "eng.galdl_note")).size(11.5).color(MUTED()));
            }
        });
        ui.add_space(12.0);

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "eng.ffmpeg")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            if self.ffmpeg_installing {
                ui.add(
                    egui::ProgressBar::new(self.ffmpeg_progress)
                        .fill(CYAN())
                        .show_percentage(),
                );
                ui.label(RichText::new(t(lang, "eng.ffmpeg_downloading")).color(MUTED()));
            } else if let Some(cmd) = self.ffmpeg_cmd.clone() {
                ui.label(RichText::new(t(lang, "eng.ffmpeg_ok")).color(GREEN()));
                ui.label(RichText::new(cmd).size(11.5).color(MUTED()));
                ui.label(RichText::new(t(lang, "eng.ffmpeg_quality_on")).size(11.5).color(CYAN()));
            } else {
                ui.label(RichText::new(t(lang, "eng.ffmpeg_missing")).color(AMBER()));
                if primary_button(ui, t(lang, "eng.install_ffmpeg")).clicked() {
                    self.ffmpeg_installing = true;
                    self.ffmpeg_progress = 0.0;
                    let client = self.client.clone();
                    let tx = self.tx.clone();
                    self.rt.spawn(install_ffmpeg(client, tx));
                }
                ui.label(RichText::new(t(lang, "eng.ffmpeg_note")).size(11.5).color(MUTED()));
            }
        });
        ui.add_space(12.0);

        self.ajuste_motor_js(ui);

        // ---- Cuenta de V2PH ----
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "set.v2ph")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);

            if self.settings.v2ph_session.is_empty() {
                fila(ui, |ui| {
                    ui.label(RichText::new(t(lang, "set.v2ph_user")).size(12.0).color(MUTED()));
                    ui.add_sized(
                        [200.0, 26.0],
                        campo(&mut self.settings.v2ph_user),
                    );
                });
                fila(ui, |ui| {
                    ui.label(RichText::new(t(lang, "set.v2ph_pass")).size(12.0).color(MUTED()));
                    // password(true): ni a la vista ni en una captura de pantalla
                    ui.add_sized(
                        [200.0, 26.0],
                        campo(&mut self.v2ph_pass).password(true),
                    );
                });
                ui.horizontal(|ui| {
                    let listo = !self.settings.v2ph_user.trim().is_empty()
                        && !self.v2ph_pass.is_empty()
                        && !self.v2ph_busy;
                    if primary_button(ui, t(lang, "set.v2ph_login")).clicked() && listo {
                        self.v2ph_busy = true;
                        let usuario = self.settings.v2ph_user.trim().to_string();
                        // La contraseña se MUEVE a la tarea: no queda copia aquí
                        let clave = std::mem::take(&mut self.v2ph_pass);
                        let cliente = self.client.clone();
                        let ua = ua_efectivo(&self.settings);
                        let tx = self.tx.clone();
                        // Se verifica contra la segunda página de un álbum real:
                        // es justo lo que el sitio niega sin sesión.
                        let prueba = self.gallery_url.clone();
                        self.rt.spawn(async move {
                            let album = if v2ph::is_v2ph(&prueba) {
                                match v2ph::classify(&prueba) {
                                    Some(v2ph::V2phUrl::Album { id, .. }) => v2ph::album_url(&id, 2),
                                    _ => V2PH_ALBUM_PRUEBA.to_string(),
                                }
                            } else {
                                V2PH_ALBUM_PRUEBA.to_string()
                            };
                            let r = v2ph_login(&cliente, &usuario, &clave, &album, &ua)
                                .await
                                .map(|c| (usuario.clone(), c));
                            let _ = tx.send(Ev::V2phLogin(r));
                        });
                    }
                    if self.v2ph_busy {
                        ui.spinner();
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(i18n::v2ph_signed_in(lang, &self.settings.v2ph_user))
                            .size(12.0)
                            .color(GREEN()),
                    );
                    if soft_button(ui, t(lang, "set.v2ph_logout")).clicked() {
                        self.settings.v2ph_session.clear();
                        self.toast(t(lang, "v2ph.out"));
                    }
                });
            }
            ui.label(RichText::new(t(lang, "set.v2ph_note")).size(11.5).color(MUTED()));
        });
        ui.add_space(12.0);

        // ---- Red ----
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "set.red")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            if ui
                .checkbox(&mut self.settings.forzar_ipv4, t(lang, "set.ipv4"))
                .changed()
            {
                // El cliente nativo se construye una vez al arrancar, así que
                // cambiarlo aquí no basta. Decirlo es mejor que dejar al
                // usuario preguntándose por qué no cambió nada.
                self.toast(t(lang, "set.ipv4_reinicio"));
            }
            ui.label(RichText::new(t(lang, "set.ipv4_note")).size(11.5).color(MUTED()));
            ui.add_space(8.0);
            self.ajuste_proxy(ui);
        });
        ui.add_space(12.0);

        // ---- Kemono / Coomer ----
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new("KEMONO / COOMER").size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            ui.checkbox(&mut self.settings.kemono_preview, t(lang, "set.kemono_preview"));
            ui.label(RichText::new(t(lang, "set.kemono_preview_note")).size(11.5).color(MUTED()));
        });
        ui.add_space(12.0);

        // ---- Credenciales de boorus ----
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "set.booru")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            // UNA FILA POR SITIO. Antes era un par global porque solo
            // Gelbooru pedía credenciales; ahora también las usan
            // Danbooru, AIBooru y e621, y cada uno tiene su propia cuenta.
            // Compartirlas habría mandado el usuario de un sitio a otro.
            for site in booru::SITES.iter().filter(|s| s.needs_auth || s.admite_clave()) {
                // Gelbooru es el único que pide un identificador numérico;
                // los demás, el nombre de usuario. La pista tiene que decir
                // cuál, porque escribir el nombre donde va el número es
                // exactamente el error que el sitio no sabe explicar.
                let pista = if site.key == "gelbooru" {
                    t(lang, "set.booru_hint_id")
                } else {
                    t(lang, "set.booru_hint_user")
                };
                let c = self.settings.booru_creds.entry(site.key.to_string()).or_default();
                fila(ui, |ui| {
                    // Ancho fijo para que las cuatro casillas queden en
                    // columna y no escalonadas según lo largo del nombre.
                    ui.add_sized(
                        [72.0, 24.0],
                        egui::Label::new(RichText::new(site.name).size(12.0).color(MUTED()).strong())
                            .selectable(false),
                    );
                    ui.add_sized(
                        [140.0, 30.0],
                        campo(&mut c.user).hint_text(pista_gris(pista)),
                    );
                    // password(true): la clave no queda a la vista de nadie
                    // que mire la pantalla ni en una captura — que es
                    // justamente como se filtran.
                    ui.add_sized(
                        [200.0, 30.0],
                        campo(&mut c.key)
                            .password(true)
                            .hint_text(pista_gris(t(lang, "set.booru_hint_key"))),
                    );
                    if let Some(u) = site.api_key_url {
                        if ui.small_button(t(lang, "set.booru_get_key")).clicked() {
                            let _ = open::that(u);
                        }
                    }
                });
                // Aviso in situ, no en la documentación. El campo aceptaba
                // cualquier cosa y Gelbooru respondía «needed to access the
                // API» aunque estuviera relleno, lo cual no señala a ninguna
                // parte. Solo Gelbooru usa un identificador numérico; los
                // demás usan el nombre de usuario.
                let u = c.user.trim();
                if site.key == "gelbooru" && !u.is_empty() && !u.chars().all(|ch| ch.is_ascii_digit())
                {
                    ui.label(RichText::new(t(lang, "set.booru_user_nan")).size(11.5).color(RED()));
                }
            }
            ui.add_space(4.0);
            ui.label(RichText::new(t(lang, "set.booru_api_note")).size(11.5).color(MUTED()));
            ui.add_space(4.0);
            ui.label(RichText::new(t(lang, "set.booru_where")).size(11.5).color(MUTED()));
            ui.add_space(4.0);
            ui.label(RichText::new(t(lang, "set.booru_auth_note")).size(11.5).color(AMBER()));
        });
        ui.add_space(12.0);

        // ---- Hugging Face ----
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "set.hf")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            fila(ui, |ui| {
                ui.label(RichText::new(t(lang, "set.hf_token")).size(12.0).color(MUTED()));
                // password(true): un token es una credencial, y no tiene por
                // qué quedar a la vista de quien mire la pantalla ni en una
                // captura de las que acabas mandando para pedir ayuda.
                ui.add_sized(
                    [300.0, 26.0],
                    campo(&mut self.settings.hf_token).password(true),
                );
            });
            ui.label(RichText::new(t(lang, "set.hf_note")).size(11.5).color(MUTED()));
        });
        ui.add_space(12.0);

        // ---- Manejador de enlaces magnet ----
        // Solo en Windows: en los demás el botón no puede hacer nada.
        if cfg!(windows) {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "set.magnet")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            let mirado = self.magnet.filter(|m| m.0.elapsed() < Duration::from_secs(5));
            let (_, is_handler) = *self.magnet.insert(mirado.unwrap_or_else(|| (Instant::now(), is_magnet_handler())));
            if is_handler {
                ui.label(RichText::new(t(lang, "set.magnet_on")).color(GREEN()));
                if soft_button(ui, t(lang, "set.magnet_unregister")).clicked() {
                    self.magnet = None;
                    match set_magnet_handler(false) {
                        Ok(()) => self.toast(t(lang, "set.magnet_removed")),
                        Err(e) => self.toast(e.to_string()),
                    }
                }
            } else {
                ui.label(RichText::new(t(lang, "set.magnet_off")).color(AMBER()));
                if primary_button(ui, t(lang, "set.magnet_register")).clicked() {
                    self.magnet = None;
                    match set_magnet_handler(true) {
                        Ok(()) => self.toast(t(lang, "set.magnet_done")),
                        Err(e) => self.toast(e.to_string()),
                    }
                }
            }
            ui.label(RichText::new(t(lang, "set.magnet_note")).size(11.5).color(MUTED()));
            // Windows protege la asociación por defecto con UserChoice: si ya
            // hay otro cliente puesto, hay que cambiarlo a mano en Configuración.
            ui.add_space(4.0);
            ui.label(RichText::new(t(lang, "set.magnet_userchoice")).size(11.5).color(AMBER()));
            if soft_button(ui, t(lang, "set.magnet_open_settings")).clicked() {
                let _ = open::that("ms-settings:defaultapps");
            }
        });
        ui.add_space(12.0);
        }

        // ---- cyberdrop-dl (opcional, hosters difíciles) ----
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "eng.cyberdrop")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            if self.cyberdrop_installing {
                ui.add(
                    egui::ProgressBar::new(self.cyberdrop_progress)
                        .fill(CYAN())
                        .show_percentage(),
                );
                ui.label(RichText::new(t(lang, "eng.cyberdrop_downloading")).color(MUTED()));
            } else if let Some(cmd) = self.cyberdrop_cmd.clone() {
                ui.label(RichText::new(t(lang, "eng.cyberdrop_ok")).color(GREEN()));
                ui.label(RichText::new(cmd).size(11.5).color(MUTED()));
            } else {
                ui.label(RichText::new(t(lang, "eng.cyberdrop_missing")).color(AMBER()));
                if primary_button(ui, t(lang, "eng.install_cyberdrop")).clicked() {
                    self.cyberdrop_installing = true;
                    self.cyberdrop_progress = 0.0;
                    let tx = self.tx.clone();
                    self.rt.spawn(install_cyberdrop(tx));
                }
                ui.label(RichText::new(t(lang, "eng.cyberdrop_note")).size(11.5).color(MUTED()));
            }
        });
        ui.add_space(12.0);

        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(t(lang, "about")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            ui.label(format!(
                "Todo Downloader v{} — By Eric V. Gramunt",
                env!("CARGO_PKG_VERSION")
            ));
            ui.label(RichText::new(t(lang, "about.tech")).color(MUTED()));
        });
    }
}

// ============================= Tests =============================
//
// Lógica pura, sin red y sin subprocesos: se ejecutan igual en Windows,
// Linux y macOS. Cubren las decisiones que rompieron YouTube y el routing.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_enlace_caducado_se_distingue_de_uno_borrado() {
        let que = |url: &str, pagina: &str, e: &str| {
            por_que_no_esta(e, url, pagina).map(|r| r.0.contains("caducado") || r.0.contains("expired"))
        };
        assert_eq!(que("https://c.net/a.jpg?_nc=1&oe=66AA", "", "HTTP 403"), Some(true));
        assert_eq!(que("https://c.net/a.jpg", "https://sitio.net/post/1", "HTTP 403"), Some(true));
        assert_eq!(que("https://c.net/a.jpg", "https://sitio.net/post/1", "HTTP 404"), Some(false));
        assert_eq!(que("https://c.net/a.zip", "", "HTTP 410"), Some(false));
        // Un 403 de un enlace pegado a mano puede ser cualquier cosa.
        assert_eq!(que("https://c.net/a.zip?name=1", "", "HTTP 403"), None);
    }

    #[test]
    fn host_of_extrae_el_dominio() {
        assert_eq!(host_of("https://www.youtube.com/watch?v=abc").as_deref(), Some("www.youtube.com"));
        assert_eq!(host_of("https://weibo.com/tv/show/1034:53278").as_deref(), Some("weibo.com"));
        assert_eq!(host_of("https://passport.weibo.com/visitor/visitor?a=1").as_deref(), Some("passport.weibo.com"));
        // Puerto, userinfo, mayúsculas y punto final no deben confundirlo
        assert_eq!(host_of("https://EXAMPLE.com:8443/x").as_deref(), Some("example.com"));
        assert_eq!(host_of("https://user:pass@weibo.com/x").as_deref(), Some("weibo.com"));
        assert_eq!(host_of("https://weibo.com./x").as_deref(), Some("weibo.com"));
        // Sin esquema no es una URL absoluta
        assert_eq!(host_of("weibo.com/tv/show/1"), None);
        assert_eq!(host_of(""), None);
    }

    /// Un perfil de Facebook por número llega a gallery-dl con solo su `id`.
    /// Con `&locale=es_ES` detrás —lo que copia de la barra quien usa Facebook
    /// en español—, gallery-dl repartía a `facebook.com/profile.php/photos` y
    /// devolvía `[]` sin error (ver `facebook_por_numero`).
    #[test]
    fn un_perfil_de_facebook_por_numero_va_solo_con_su_id() {
        let limpio = "https://www.facebook.com/profile.php?id=61576447853539";
        for u in [
            "https://www.facebook.com/profile.php?id=61576447853539&locale=es_ES",
            "https://m.facebook.com/profile.php?id=61576447853539&mibextid=ZbWKwL",
            "https://web.facebook.com/profile.php?sk=photos&id=61576447853539#fotos",
            "https://www.facebook.com/profile.php/?id=61576447853539",
            " https://www.facebook.com/profile.php?id=61576447853539 ",
        ] {
            assert_eq!(normalize_profile_url(u), limpio, "{u}");
        }
        // Un perfil con nombre ya lo reparte bien gallery-dl: no se toca.
        assert_eq!(
            normalize_profile_url("https://www.facebook.com/zuck?locale=es_ES"),
            "https://www.facebook.com/zuck?locale=es_ES"
        );
        assert_eq!(facebook_por_numero("https://www.facebook.com/profile.php?id=abc"), None);
        assert_eq!(facebook_por_numero("https://www.facebook.com/photo.php?fbid=1&id=2"), None);
        assert_eq!(facebook_por_numero("https://facebook.com.atacante.example/profile.php?id=1"), None);
    }

    /// Un grupo de Facebook es «Unsupported URL» para gallery-dl, pero una
    /// foto del grupo con `&setextract` recorre todas las del grupo. Su patrón
    /// quiere `fbid`, `set` y `setextract` seguidos: el enlace se rehace.
    #[test]
    fn una_foto_de_un_grupo_de_facebook_trae_el_grupo_entero() {
        let todo = "https://www.facebook.com/photo/?fbid=10161234567890&set=g.1172007927763734&setextract";
        for u in [
            "https://www.facebook.com/photo/?fbid=10161234567890&set=g.1172007927763734",
            "https://www.facebook.com/photo/?fbid=10161234567890&set=g.1172007927763734&__cft__[0]=AZW&__tn__=EH-R",
            "https://m.facebook.com/photo.php?set=g.1172007927763734&fbid=10161234567890",
            todo,
        ] {
            assert_eq!(normalize_profile_url(u), todo, "{u}");
        }
        // La foto de un álbum o de un perfil se queda como está.
        let album = "https://www.facebook.com/photo/?fbid=1&set=a.2";
        assert_eq!(normalize_profile_url(album), album);
        assert_eq!(facebook_grupo_desde_foto("https://www.facebook.com/photo/?set=g.1"), None, "sin foto de partida");

        // El aviso de grupo solo sale para uno con nombre: los de número se
        // convierten (ver la prueba siguiente).
        assert!(es_grupo_facebook("https://www.facebook.com/groups/fans.de.lycoris"));
        assert!(es_grupo_facebook("https://www.facebook.com/groups/1172007927763734"));
        assert!(es_grupo_facebook("https://www.facebook.com/groups/1172007927763734/media?locale=es_ES"));
        assert!(!es_grupo_facebook("https://www.facebook.com/groups/1172007927763734/posts/987654321"), "una publicación sí la lee");
        assert!(!es_grupo_facebook("https://www.facebook.com/zuck"));
    }

    /// Un grupo de Facebook por número se lista como el conjunto de sus fotos,
    /// `media/set/?set=g.<id>`: lo que gallery-dl sí lee. Comprobado con una
    /// sesión de verdad el 25/10/2026: la rejilla se llena con las del grupo.
    #[test]
    fn un_grupo_de_facebook_por_numero_se_lista_como_su_conjunto() {
        let conjunto = "https://www.facebook.com/media/set/?set=g.1172007927763734";
        for u in [
            "https://www.facebook.com/groups/1172007927763734",
            "https://www.facebook.com/groups/1172007927763734?locale=es_ES",
            "https://www.facebook.com/groups/1172007927763734/media",
            "https://web.facebook.com/groups/1172007927763734/media/photos/",
        ] {
            assert_eq!(normalize_profile_url(u), conjunto, "{u}");
        }
        // Una publicación del grupo ya la lee gallery-dl: no se toca.
        let post = "https://www.facebook.com/groups/1172007927763734/posts/987654321";
        assert_eq!(normalize_profile_url(post), post);
        assert_eq!(facebook_grupo_por_numero("https://www.facebook.com/groups/1172007927763734/permalink/9/"), None);
        // Uno con nombre necesitaría abrir su página para saber el número.
        assert_eq!(facebook_grupo_por_numero("https://www.facebook.com/groups/fans.de.lycoris"), None);
        assert_eq!(facebook_grupo_por_numero("https://facebook.com.atacante.example/groups/1"), None);
    }

    /// X no se podía añadir mientras el enrutado comparaba subcadenas: hay
    /// dominios muy comunes que contienen «x.com» y no tienen nada que ver.
    #[test]
    fn el_enrutado_de_galerias_mira_el_host_no_la_cadena() {
        for u in ["https://mega.nz/folder/AbCdEfGh#0123456789abcdefghijkl/folder/IjKlMnOp", "https://www.mediafire.com/file/abcdefghij12345/a.7z/file", "https://youtu.be/x", "https://vm.tiktok.com/x", "https://x.com/a", "https://bunkr.si/a/x"] {
            assert!(se_recoge(u), "{u}");
        }
        for u in ["https://docs.google.com/document/d/1AbCdEfGhIjKlMnOpQrStUvWxYz012345/edit", "https://www.dropbox.com/home", "https://www.netflix.com/title/1", "https://example.org/?u=https://x.com/a"] {
            assert!(!se_recoge(u), "{u}");
        }
        assert!(is_gallery_site("https://x.com/uchiha22631"));
        assert!(is_gallery_site("https://twitter.com/algo"));
        assert!(is_gallery_site("https://mobile.x.com/algo/media"));
        assert!(is_gallery_site("https://www.facebook.com/alguien/photos"));
        assert!(is_gallery_site("https://www.instagram.com/alguien/"));

        // Lo que la comprobación por subcadena habría mandado a gallery-dl
        assert!(!is_gallery_site("https://www.linux.com/articulo"));
        assert!(!is_gallery_site("https://www.netflix.com/title/123"));
        assert!(!is_gallery_site("https://vox.com/algo"));
        assert!(!is_gallery_site("https://box.com/s/abc"));
        // Y el impostor de siempre
        assert!(!is_gallery_site("https://x.com.atacante.net/robar"));
    }

    /// Los boorus se buscan dentro del HOST, no de la URL entera: una ruta
    /// que contenga «danbooru» no debe cambiar el motor.
    #[test]
    fn los_boorus_se_reconocen_por_el_host() {
        assert!(is_gallery_site("https://danbooru.donmai.us/posts?tags=x"));
        assert!(is_gallery_site("https://gelbooru.com/index.php"));
        assert!(is_gallery_site("https://konachan.net/post"));
        assert!(!is_gallery_site("https://ejemplo.com/wiki/danbooru"));
    }

    /// Threads no tiene extractor, así que se desvía a la pestaña Capturar
    /// antes de gastar una llamada a gallery-dl que solo diría «Unsupported
    /// URL». Confundirlo con otro sitio desviaría a un sitio que sí funciona.
    /// X sirve las imágenes con el tipo en la QUERY, no en la ruta. Sin esto
    /// no se reconocían como archivo directo, caían al cajón de sastre de
    /// `engine_for_url` —yt-dlp— y un perfil entero de fotos se guardaba como
    /// vídeos `.mp4` (y en disco, como `.unknown_video`, que es el marcador de
    /// yt-dlp para un formato cuya extensión no conoce).
    /// Todo símbolo de los textos de la interfaz tiene que estar en las
    /// fuentes que trae egui: uno que falta se pinta como un cuadrado vacío.
    /// Así estuvieron 🧲 en la pestaña Capturar, 🗂 en la de Kemono, ❏ en los
    /// carruseles de la rejilla, 🧹 en dos botones y ✓ en siete textos. Lo
    /// chino y japonés queda fuera: para eso se carga una fuente CJK del
    /// sistema (`load_cjk_font`).
    #[test]
    fn la_rejilla_de_boorus_y_su_boton_caben_en_la_ventana() {
        assert_eq!(alto_rejilla_booru(1200.0, 400.0), 744.0);
        // En una ventana baja, un mínimo que se pueda usar.
        assert_eq!(alto_rejilla_booru(500.0, 400.0), 340.0);
    }

    #[test]
    fn la_rejilla_de_boorus_llena_el_ancho_sin_pasarse() {
        for ancho in [300.0f32, 700.0, 1030.0, 1750.0, 3400.0] {
            let (cols, celda) = rejilla_booru(ancho);
            let usado = cols as f32 * (celda + 12.0) + (cols - 1) as f32 * 10.0;
            assert!(usado <= ancho && ancho - usado < 10.0 + cols as f32, "{ancho}: {cols} x {celda} = {usado}");
        }
        assert!(rejilla_booru(1750.0).0 >= 7);
    }

    #[test]
    fn un_aviso_de_una_linea_no_ocupa_todo_el_ancho() {
        // `aviso_suelto` cuenta con esto para que el cristal sea del tamaño del texto.
        let ctx = egui::Context::default();
        let mut ancho = 0.0;
        for _ in 0..2 {
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.set_max_width(900.0);
                    let r = egui::Frame::none().inner_margin(10.0).show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Aviso corto");
                            let _ = ui.small_button("Quitar");
                        });
                    });
                    ancho = r.response.rect.width();
                });
            });
        }
        assert!(ancho > 60.0 && ancho < 300.0, "{ancho}");
    }

    #[test]
    fn los_dibujos_salen_de_la_fuente_que_no_los_tuerce() {
        for v in fuentes_de_la_app(Vec::new()).families.values() {
            let sitio = |n: &str| v.iter().position(|x| x == n);
            assert!(sitio("emoji-icon-font") < sitio("NotoEmoji-Regular"), "{v:?}");
        }
        // Estas dos carpetas solo las tiene NotoEmoji.
        for (f, s) in [("main", include_str!("main.rs")), ("i18n", include_str!("i18n.rs")), ("disco_ui", include_str!("disco_ui.rs")), ("torrents_ui", include_str!("torrents_ui.rs")), ("emule_ui", include_str!("emule_ui.rs")), ("anadir", include_str!("anadir.rs"))] {
            assert!(!s.contains(['\u{1F4C1}', '\u{1F4C2}']), "{f}");
        }
    }

    #[test]
    fn el_estado_no_se_estira_al_alto_de_la_fila_y_un_boton_se_ve_en_su_tarjeta() {
        let ctx = egui::Context::default();
        let mut alto = 0.0;
        for _ in 0..2 {
            let _ = ctx.run(Default::default(), |ctx| {
                apply_theme(ctx);
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.allocate_ui_with_layout(egui::vec2(130.0, 54.0), egui::Layout::left_to_right(egui::Align::Center).with_main_justify(true), |ui| {
                        alto = status_pill(ui, &Status::Paused, Lang::Es, Engine::Http).rect.height();
                    });
                });
            });
        }
        assert!(alto > 10.0 && alto < 26.0, "{alto}");
        assert_ne!(ctx.style().visuals.widgets.inactive.weak_bg_fill, CARD());
        assert_ne!(ctx.style().visuals.widgets.inactive.weak_bg_fill, CARD_HOVER());
    }

    #[test]
    fn la_tabla_encoge_con_la_ventana() {
        let ctx = egui::Context::default();
        let mut derecha = 0.0;
        for ancho in [1200.0, 1200.0, 1200.0, 700.0, 700.0, 700.0] {
            let entrada = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(ancho, 400.0))), ..Default::default() };
            let _ = ctx.run(entrada, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let nombre = lo_que_queda(ui, &[80.0, 106.0], 140.0);
                    TableBuilder::new(ui).column(Column::exact(nombre).clip(true)).column(Column::exact(80.0)).column(Column::exact(106.0)).body(|b| {
                        b.rows(20.0, 1, |mut f| {
                            f.col(|ui| {
                                ui.add(egui::Label::new("nombre larguísimo ".repeat(40)).truncate());
                            });
                            f.col(|_| {});
                            derecha = f.col(|_| {}).1.rect.right();
                        });
                    });
                });
            });
            assert!(derecha <= ancho && derecha > ancho - 40.0, "{derecha} de {ancho}");
        }
    }

    #[test]
    fn lo_de_una_fila_queda_centrado() {
        let ctx = egui::Context::default();
        let mut centros = Vec::new();
        for _ in 0..2 {
            centros.clear();
            let _ = ctx.run(Default::default(), |ctx| {
                apply_theme(ctx);
                egui::CentralPanel::default().show(ctx, |ui| {
                    fila(ui, |ui| {
                        centros.push(ui.label("Puerto:").rect.center().y);
                        centros.push(ui.add_sized([200.0, 30.0], campo(&mut String::new())).rect.center().y);
                        centros.push(ui.add(egui::DragValue::new(&mut 5)).rect.center().y);
                        centros.push(egui::ComboBox::from_id_source("c").selected_text("Weibo").show_ui(ui, |_| {}).response.rect.center().y);
                    });
                });
            });
        }
        assert!(centros.iter().all(|c| (c - centros[0]).abs() <= 1.0), "{centros:?}");
    }

    #[test]
    fn el_cristal_ensena_el_trozo_de_fondo_que_tapa() {
        let r = |x, y, w, h| egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h));
        let todo = r(200.0, 0.0, 1000.0, 500.0);
        // Una foto cuadrada en una ventana apaisada: se ve la mitad de su alto.
        let uv = uv_cubriendo(egui::vec2(800.0, 800.0), todo);
        assert_eq!(uv, egui::Rect::from_min_max(egui::pos2(0.0, 0.25), egui::pos2(1.0, 0.75)));
        assert_eq!(uv_de_un_trozo(uv, todo, todo), uv);
        let t = uv_de_un_trozo(uv, todo, r(700.0, 250.0, 500.0, 250.0));
        assert_eq!(t, egui::Rect::from_min_max(egui::pos2(0.5, 0.5), egui::pos2(1.0, 0.75)));
        // Y con una estrecha se recorta el ancho.
        assert_eq!(uv_cubriendo(egui::vec2(400.0, 100.0), r(0.0, 0.0, 200.0, 100.0)).width(), 0.5);
    }

    #[test]
    fn los_simbolos_de_la_interfaz_existen_en_las_fuentes_de_egui() {
        use ab_glyph::Font as _;
        // Las fuentes que la aplicación usa de verdad, sin la CJK del sistema
        // (no está en todos), y solo las de la familia PROPORCIONAL, que es
        // con la que se pinta la interfaz. Antes se miraban todas las de egui,
        // Hack incluida, que entonces solo estaba en la monoespaciada: así
        // pasaron ▸ y → sin glifo en un texto normal.
        let defs = fuentes_de_la_app(Vec::new());
        let fuentes: Vec<ab_glyph::FontRef<'_>> = defs.families[&egui::FontFamily::Proportional]
            .iter()
            .filter_map(|nombre| defs.font_data.get(nombre))
            .filter_map(|d| ab_glyph::FontRef::try_from_slice_and_index(&d.font, d.index).ok())
            .collect();
        assert!(fuentes.len() >= 3, "egui trae sus fuentes");
        let es_cjk = |c: char| matches!(c as u32, 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF);
        let mut faltan = std::collections::BTreeSet::new();
        for (nombre, texto) in [("i18n.rs", include_str!("i18n.rs")), ("disco_ui.rs", include_str!("disco_ui.rs")), ("main.rs", include_str!("main.rs"))] {
            // Solo el código de la aplicación: las pruebas no se pintan.
            let codigo = texto.split("\n#[cfg(test)]\nmod tests").next().unwrap_or(texto);
            for (n, linea) in codigo.lines().enumerate() {
                if linea.trim_start().starts_with("//") {
                    continue;
                }
                for c in caracteres_de_literales(linea) {
                    if (c as u32) >= 0x2190 && !es_cjk(c) && !fuentes.iter().any(|f| f.glyph_id(c).0 != 0) {
                        faltan.insert(format!("{c} (U+{:04X}) en {nombre}:{}", c as u32, n + 1));
                    }
                }
            }
        }
        assert!(
            faltan.is_empty(),
            "símbolos sin glifo en las fuentes de egui:\n{}",
            faltan.into_iter().collect::<Vec<_>>().join("\n")
        );
    }

    /// Los caracteres que hay dentro de los literales `"…"` de una línea.
    fn caracteres_de_literales(linea: &str) -> Vec<char> {
        let mut dentro = false;
        let mut escapado = false;
        let mut out = Vec::new();
        for c in linea.chars() {
            match (dentro, escapado, c) {
                (true, true, _) => escapado = false,
                (true, false, '\\') => escapado = true,
                (_, false, '"') => dentro = !dentro,
                (true, false, c) => out.push(c),
                _ => {}
            }
        }
        out
    }

    /// Bilibili y NicoNico: los errores con causa conocida llevan una pista
    /// que dice qué hacer, y lo que no se reconoce no inventa ninguna.
    #[test]
    fn las_pistas_de_bilibili_y_niconico() {
        let bili = "https://www.bilibili.com/video/BV1RbHK6AEei";
        let nico = "https://www.nicovideo.jp/watch/sm9";
        let p = |u: &str, e: &str| pista_ytdlp(u, e).unwrap_or("");
        assert!(p(bili, "ERROR: [BilibiliSpaceVideo] 1: Request is blocked by server (412), please wait").contains("412"));
        assert!(p(bili, "ERROR: [BiliBili] x: This video may be deleted or geo-restricted.").contains("China"));
        assert!(p(bili, "ERROR: [BiliBili] x: Unable to extract initial state; please report").contains("yt-dlp"));
        assert!(p(bili, "ERROR: x: This video is for premium members only. Use --cookies-from-browser").contains("大会员"));
        assert!(p(nico, "ERROR: [niconico] sm1: This video is not available from your location due to geo restriction").contains("Jap"));
        assert!(p(nico, "ERROR: [niconico] sm1: Sensitive content setting must be enabled").contains("sensible") || p(nico, "Sensitive content setting must be enabled").contains("sensitive"));
        assert!(!p(nico, "ERROR: Login is required to access age-restricted content. See  https://github.com/yt-dlp/yt-dlp/wiki/FAQ#how-do-i-pass-cookies-to-yt-dlp  for how").is_empty());
        // Un «412» dentro del identificador del vídeo no es un bloqueo.
        assert_eq!(pista_ytdlp("https://www.bilibili.com/video/BV1x412y7abc", "ERROR: [BiliBili] 1x412y7abc: Some other error"), None);
        // Fusionar borra los temporales: eso no es un vídeo borrado.
        assert_eq!(pista_ytdlp(nico, "Deleting original file x.f1.mp4"), None);
        assert!(!p(bili, "yt-dlp: error: no such option: --plugin-dirs").is_empty());
        // Y otros sitios no reciben pistas de estos dos.
        assert_eq!(pista_ytdlp("https://www.youtube.com/watch?v=x", "Request is blocked by server (412)"), None);
    }

    #[test]
    fn niconico_se_reconoce_por_el_host() {
        assert!(is_niconico("https://www.nicovideo.jp/watch/sm9"));
        assert!(is_niconico("https://nico.ms/sm9"));
        assert!(is_niconico("https://sp.nicovideo.jp/watch/sm9"));
        assert!(!is_niconico("https://nicovideo.jp.atacante.example/watch/sm9"));
        assert!(!is_niconico("https://www.bilibili.com/video/BV1"));
        assert_eq!(engine_for_url("https://www.nicovideo.jp/watch/sm9"), Engine::YtDlp);
        assert_eq!(engine_for_url("https://www.bilibili.com/video/BV1RbHK6AEei"), Engine::YtDlp);
    }

    /// El error de «hace falta cuenta» de yt-dlp, de cualquier sitio, hace
    /// que se reintente con las cookies configuradas.
    #[test]
    fn el_aviso_de_cuenta_de_yt_dlp_escala_a_cookies() {
        assert!(needs_auth_error(
            "ERROR: [niconico] sm1: Login is required to access age-restricted content. Use --cookies, \
             --cookies-from-browser, --username and --password. See  https://github.com/yt-dlp/yt-dlp/wiki/FAQ#how-do-i-pass-cookies-to-yt-dlp  for how to manually pass cookies"
        ));
        assert!(!needs_auth_error("ERROR: [niconico] sm1: Requested format is not available"));
    }

    #[test]
    fn las_imagenes_de_x_no_son_video() {
        let u = "https://pbs.twimg.com/media/HPd2NSoWcAAKujc?format=jpg&name=orig";
        assert_eq!(url_extension(u).as_deref(), Some("jpg"));
        assert!(is_direct_media(u));
        assert_eq!(engine_for_url(u), Engine::Http);

        // La ruta con extensión sigue teniendo prioridad sobre la query.
        assert_eq!(
            url_extension("https://cdn.example/v/a.mp4?format=jpg").as_deref(),
            Some("mp4")
        );
        // Y un `format=` que no es una extensión plausible no se acepta.
        assert_eq!(url_extension("https://cdn.example/v/abc?format=algolargo"), None);
        // Un segmento SIN punto no es una extensión: `/v/abc` no es «.abc».
        // `rsplit('.')` devolvía el segmento entero y colaba, y desde que
        // `is_direct_media` decide el motor con esto, colar significaba tratar
        // una página como si fuera un archivo.
        assert_eq!(url_extension("https://cdn.example/v/abc"), None);
        assert_eq!(url_extension("https://cdn.example/v/mp4"), None);
        assert!(!is_direct_media("https://cdn.example/v/mp4"));
        // Con punto sí, y el punto puede estar en cualquier parte del nombre.
        assert_eq!(url_extension("https://cdn.example/v/a.b.png").as_deref(), Some("png"));
    }
    /// Patreon entra por host, como todo lo demás desde la v1.7.0. Y entra
    /// también en la lista de cookies de entrada: sin `session_id` el
    /// extractor solo ve los posts públicos, y el síntoma sería «este creador
    /// no tiene nada» en vez de «te falta la sesión».
    /// El título de un post de Patreon es una frase entera. Con la plantilla
    /// por defecto un nombre real ocupaba 105 caracteres, y bajo la carpeta de
    /// descargas eso roza el límite de 260 de Windows — que se manifiesta como
    /// `[Errno 22] Invalid argument`, un error que no menciona la longitud.
    /// Respuesta REAL de `/api/posts/{id}`, capturada el 2026-09-06 y saneada
    /// de tokens de CDN. Se conserva la estructura entera —`data`/`included`,
    /// `image_urls`, `metadata.dimensions`— y la portada de 620 px, que es
    /// justo lo que NO debe acabar en las fichas.
    const PATREON_POST_JSON: &str = include_str!("testdata/patreon_post.json");
    const PATREON_POST_URL: &str =
        "https://www.patreon.com/Kei_Artworks/posts/sorry-i-was-gone-166592250";

    /// El post que gallery-dl devolvía vacío ahora se lee por la API.
    #[test]
    fn un_post_de_patreon_se_lee_entero_desde_la_api() {
        let items =
            patreon_items_de_json(PATREON_POST_JSON, PATREON_POST_URL).unwrap();
        assert_eq!(items.len(), 3, "el post tiene tres imágenes");
        for (i, it) in items.iter().enumerate() {
            assert!(it.url.starts_with("https://"), "enlace directo al original");
            assert_eq!(it.index_in_post, i as u32 + 1, "el orden es el del carrusel");
            assert_eq!(it.count_in_post, 3);
            assert_eq!(it.post_id, "166592250");
            assert_eq!(it.author, "Kei_Artworks");
            assert_eq!(it.post_url, PATREON_POST_URL, "queda la URL del post para reintentar");
        }
    }

    /// EL BUG DE LAS MINIATURAS REPETIDAS. `image` es la portada del post y sale
    /// idéntica en todos sus archivos; la buena está en `file.image_urls`.
    #[test]
    fn cada_archivo_de_un_post_trae_su_miniatura_y_su_resolucion() {
        let items =
            patreon_items_de_json(PATREON_POST_JSON, PATREON_POST_URL).unwrap();
        let distintas: std::collections::HashSet<_> = items.iter().map(|i| &i.thumb_url).collect();
        assert_eq!(distintas.len(), items.len(), "ninguna miniatura se repite");
        for it in &items {
            // La portada lleva {"w":620} en base64 dentro de la ruta
            assert!(!it.thumb_url.contains("eyJ3Ijo2MjB9"), "no puede ser la portada");
            assert!(
                it.width > 1000 && it.height > 1000,
                "la resolución es la del archivo ({}×{}), no los 620×749 de la portada",
                it.width,
                it.height
            );
        }
    }

    /// Sin archivos hay dos motivos muy distintos, y confundirlos manda al
    /// usuario a revisar cookies que están bien.
    #[test]
    fn los_dos_motivos_de_un_post_sin_archivos_se_distinguen() {
        let bloqueado =
            r#"{"data":{"attributes":{"current_user_can_view":false},"relationships":{}}}"#;
        let solo_texto =
            r#"{"data":{"attributes":{"current_user_can_view":true},"relationships":{}}}"#;
        let e1 = patreon_items_de_json(bloqueado, PATREON_POST_URL).unwrap_err();
        let e2 = patreon_items_de_json(solo_texto, PATREON_POST_URL).unwrap_err();
        assert_ne!(e1, e2, "no pueden dar el mismo mensaje");
        assert!(!e1.is_empty() && !e2.is_empty());
    }

    #[test]
    fn el_autor_sale_bien_lleve_o_no_prefijo_la_url() {
        assert_eq!(patreon_autor_de_url("https://www.patreon.com/BluuAI/posts/x-1"), "BluuAI");
        // `/c/` y `/cw/` son prefijos: el creador va detrás, no en ellos
        assert_eq!(patreon_autor_de_url("https://www.patreon.com/c/BluuAI/posts/x-1"), "BluuAI");
        assert_eq!(patreon_autor_de_url("https://www.patreon.com/cw/BluuAI"), "BluuAI");
    }

    /// Página REAL de `/api/posts?filter[campaign_id]=…`, saneada de tokens y
    /// recortada a veinte publicaciones. Conserva lo que importa: la mezcla de
    /// publicaciones visibles y de pago, y el cursor de la siguiente página.
    const PATREON_LISTADO_JSON: &str = include_str!("testdata/patreon_listado.json");

    /// Lo que sustituye a las cinco páginas de gallery-dl.
    #[test]
    fn una_pagina_de_listado_se_lee_entera() {
        let (items, cursor) = patreon_items_de_listado(PATREON_LISTADO_JSON, "Kei_Artworks").unwrap();
        // Veinte publicaciones: doce visibles con 36 archivos, y ocho de pago
        // con 48. SIN suscripción las bloqueadas se descartan — llenar la
        // rejilla de cosas que no se pueden bajar sería peor que no mostrarlas.
        assert_eq!(items.len(), 36, "solo los archivos de las publicaciones visibles");
        assert!(cursor.is_some(), "queda cursor para seguir paginando");
        for it in &items {
            assert!(it.url.starts_with("https://"));
            assert!(!it.post_url.is_empty(), "la URL del post es la red de seguridad");
            assert_eq!(it.author, "Kei_Artworks");
        }
    }

    /// El mismo fallo que en los posts sueltos, pero a escala de listado.
    #[test]
    fn en_un_listado_tampoco_se_repiten_las_miniaturas() {
        let (items, _) = patreon_items_de_listado(PATREON_LISTADO_JSON, "x").unwrap();
        let unicas: std::collections::HashSet<_> = items.iter().map(|i| &i.thumb_url).collect();
        assert_eq!(unicas.len(), items.len(), "cada archivo con la suya");
    }

    #[test]
    fn los_archivos_de_una_publicacion_van_numerados_en_orden() {
        let (items, _) = patreon_items_de_listado(PATREON_LISTADO_JSON, "x").unwrap();
        let primero = items[0].post_id.clone();
        let mismos: Vec<_> = items.iter().filter(|i| i.post_id == primero).collect();
        assert!(mismos.len() > 1, "el primero es un carrusel");
        for (n, it) in mismos.iter().enumerate() {
            assert_eq!(it.index_in_post, n as u32 + 1);
            assert_eq!(it.count_in_post, mismos.len() as u32);
        }
    }

    /// El cursor de Patreon trae `:` y padding base64. Sin escapar rompe la URL
    /// y la paginación se queda en la primera página.
    #[test]
    fn la_url_de_listado_se_construye_bien() {
        let c = "03:eyJ2IjoxLCJjIjoiMTUxNDgzMTMxIn0=";
        let u = patreon_url_listado("123", Some("456"), Some(c));
        assert!(u.contains("%3A"), "los dos puntos escapados");
        assert!(u.contains("%3D"), "el padding base64 escapado");
        assert!(u.contains("page%5Bcount%5D=100"), "cien por página, no veinte");
        assert!(u.contains("collection_id%5D=456"));
        assert!(u.contains("sort=collection_order"), "el orden que puso su autor");

        // Sin colección, lo natural es lo más reciente primero
        let u2 = patreon_url_listado("123", None, None);
        assert!(u2.contains("sort=-published_at"));
        assert!(!u2.contains("collection_id"));
        assert!(!u2.contains("cursor"), "la primera página no lleva cursor");
    }

    /// La URL que reparte la web al abrir un post DESDE una colección lleva el
    /// número en la query, no en la ruta. Solo se miraba la ruta, así que esa
    /// URL pasaba tal cual a gallery-dl y su extractor de posts se iba vacío.
    #[test]
    fn una_coleccion_se_reconoce_tambien_en_la_query() {
        let u = "https://www.patreon.com/BluuAI/posts/yukino-oregairu-168115193?collection=1580921";
        assert_eq!(patreon_coleccion_id(u).as_deref(), Some("1580921"));
        // En la ruta se sigue reconociendo igual
        assert_eq!(
            patreon_coleccion_id("https://www.patreon.com/collection/1580921").as_deref(),
            Some("1580921")
        );
        // Un parámetro suelto sin «=» no debe abortar la búsqueda
        assert_eq!(
            patreon_coleccion_id("https://www.patreon.com/x/posts/t-166592250?foo&collection=99")
                .as_deref(),
            Some("99")
        );
    }

    /// El identificador del post va al final del slug. De él depende que se
    /// pida por la API en vez de por el extractor roto.
    #[test]
    fn el_numero_de_un_post_de_patreon_sale_del_final_del_slug() {
        assert_eq!(
            patreon_post_id(
                "https://www.patreon.com/BluuAI/posts/yukino-oregairu-168115193?collection=1580921"
            )
            .as_deref(),
            Some("168115193")
        );
        // Creador y colección NO son posts: tienen su propio camino
        assert_eq!(patreon_post_id("https://www.patreon.com/c/BluuAI"), None);
        assert_eq!(patreon_post_id("https://www.patreon.com/collection/1580921"), None);
        // Sin número al final no hay post que pedir
        assert_eq!(patreon_post_id("https://www.patreon.com/x/posts/"), None);
        assert_eq!(patreon_post_id("https://www.patreon.com/x/posts/hola-12"), None);
        // Y un dominio que solo EMPIEZA por patreon.com no cuela
        assert_eq!(
            patreon_post_id("https://patreon.com.atacante.example/x/posts/t-166592250"),
            None
        );
    }

    #[test]
    fn patreon_acorta_el_titulo_en_el_nombre() {
        let o = galdl_site_opts("https://www.patreon.com/c/Kei_Artworks/posts");
        assert_eq!(o.len(), 2, "debe pasar -o y su valor");
        assert_eq!(o[0], "-o");
        assert!(o[1].contains("extractor.patreon.filename="));
        assert!(o[1].contains("{title[:60]}"), "el título va acotado");
        assert!(
            o[1].contains("{id}") && o[1].contains("{num:>02}"),
            "lo que identifica el archivo de verdad se conserva"
        );

        // A los demás sitios no se les toca la plantilla.
        assert!(galdl_site_opts("https://www.instagram.com/alguien").is_empty());
        // Ni a un impostor que solo contenga el nombre.
        assert!(galdl_site_opts("https://patreon.com.atacante.example/c/x").is_empty());
    }

    /// La portada de un vídeo de X existe, pero su extractor la emite solo si
    /// se le pide: `videos_previews = self.config("previews", False)`. Sin
    /// esto, los vídeos salían en la rejilla con un triángulo y sin imagen.
    #[test]
    fn x_pide_las_portadas_de_los_videos() {
        let previews = "extractor.twitter.previews=true";
        // En el LISTADO, no en la descarga: `previews=true` al bajar dejaría
        // un JPEG de póster tirado al lado de cada vídeo. Los DEMÁS
        // interruptores de X sí van en las dos rutas.
        assert!(
            !galdl_site_opts("https://x.com/alguien").iter().any(|a| a == previews),
            "las portadas no van en la descarga"
        );
        for u in ["https://x.com/alguien", "https://twitter.com/alguien/media"] {
            let o = galdl_opts_listado(u);
            assert!(o.iter().any(|a| a == previews), "{u}");
            // Y el listado hereda lo del sitio en vez de reemplazarlo.
            assert!(o.iter().any(|a| a == "extractor.twitter.pinned=true"), "{u}");
        }
        // Y el impostor de siempre no recibe nada.
        assert!(galdl_opts_listado("https://x.com.atacante.example/alguien").is_empty());
    }
    #[test]
    fn patreon_se_enruta_y_recibe_la_sesion() {
        for u in [
            "https://www.patreon.com/c/Kei_Artworks/posts",
            "https://www.patreon.com/home",
            "https://patreon.com/posts/166592250",
            "https://www.patreon.com/collection/12345",
        ] {
            assert!(is_gallery_site(u), "debería ir a gallery-dl: {u}");
            assert_eq!(engine_for_url(u), Engine::GalleryDl, "{u}");
            assert!(needs_cookies_upfront(u), "necesita la sesión de entrada: {u}");
        }
        // Impostores por subcadena, el error que costó el enrutado de X.
        assert!(!is_gallery_site("https://patreon.com.atacante.example/c/x"));
        assert!(!is_gallery_site("https://nopatreon.com/c/x"));
        assert!(!needs_cookies_upfront("https://patreon.com.atacante.example/home"));
    }

    /// Kemono y Coomer: un creador o un post se listan por su API desde
    /// `kemono.rs`; todo lo demás del sitio, y la descarga entera desde
    /// Descargas, van por gallery-dl. Sin sesión: la API es pública.
    #[test]
    fn kemono_se_enruta_a_gallery_dl_y_no_pide_sesion() {
        for u in [
            "https://kemono.cr/patreon/user/135298579",
            "https://kemono.cr/patreon/user/135298579/post/121604542",
            "https://kemono.su/fanbox/user/123",
            "https://www.kemono.party/fanbox/user/123",
            "https://coomer.st/onlyfans/user/alguien",
            "https://coomer.su/fansly/user/alguien",
            "https://kemono.cr/discord/server/123/456",
        ] {
            assert!(is_gallery_site(u), "debería ir a gallery-dl: {u}");
            assert_eq!(engine_for_url(u), Engine::GalleryDl, "{u}");
            assert!(!needs_cookies_upfront(u), "la API es pública: {u}");
            // Nada de cadena de páginas: cada tanda son 50 publicaciones.
            assert_eq!(paginas_encadenadas(u), 0, "{u}");
        }
        // Un archivo del sitio va al motor HTTP, con el Referer del sitio.
        let archivo = "https://kemono.cr/data/c8/90/c890722a0ddf757cc84a8bc13002464557738cd70cb30079140344d4e9384cbe.png";
        assert_eq!(engine_for_url(archivo), Engine::Http);
        assert_eq!(referer_for(archivo), "https://kemono.cr/");
        assert_eq!(referer_for("https://img.kemono.cr/thumbnail/data/x.png"), "https://kemono.cr/");
        assert_eq!(referer_for("https://n2.coomer.st/data/x.mp4"), "https://coomer.st/");
        // Impostores por subcadena.
        assert!(!is_gallery_site("https://kemono.cr.atacante.example/patreon/user/1"));
        assert!(!is_gallery_site("https://ejemplo.com/kemono.cr/patreon/user/1"));
    }

    fn spec_http(id: u64, url: String, path: PathBuf) -> DlSpec {
        DlSpec {
            id,
            url,
            page_url: String::new(),
            path,
            entrega: PathBuf::new(),
            calidad: Calidad::default(),
            js: None,
            engine: Engine::Http,
            extra_args: Vec::new(),
            ffmpeg: None,
            prefer_bitrate: false,
            cancel: Arc::new(AtomicBool::new(false)),
            lang: Lang::Es,
            cookie: String::new(),
            auth: String::new(),
            conexiones: 1,
            kemono_preview: false,
            num_en_post: 0,
            audio_url: String::new(),
            orden: Arc::new(AtomicI64::new(0)),
            historial: false,
        }
    }

    /// Un servidor que manda `da` bytes de lo que se le pide y corta. `da` = 0:
    /// contesta las cabeceras y se queda callado. `reanuda`: si entiende `Range`.
    fn servidor_que_corta(datos: Arc<Vec<u8>>, da: usize, reanuda: bool) -> (String, Arc<std::sync::atomic::AtomicU64>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/a.bin", l.local_addr().unwrap());
        let veces = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let v = veces.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { return };
                let (datos, v) = (datos.clone(), v.clone());
                std::thread::spawn(move || {
                    let mut b = [0u8; 4096];
                    let n = s.read(&mut b).unwrap_or(0);
                    v.fetch_add(1, Ordering::Relaxed);
                    let pide = String::from_utf8_lossy(&b[..n]).to_ascii_lowercase();
                    let de = pide
                        .split_once("range: bytes=")
                        .filter(|_| reanuda)
                        .and_then(|(_, r)| r.split(['-', '\r']).next()?.parse::<usize>().ok());
                    let t = datos.len();
                    let cab = match de {
                        Some(d) => format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {d}-{}/{t}\r\nContent-Length: {}\r\n", t - 1, t - d),
                        None => format!("HTTP/1.1 200 OK\r\nContent-Length: {t}\r\n"),
                    };
                    let _ = s.write_all(format!("{cab}ETag: \"x\"\r\nConnection: close\r\n\r\n").as_bytes());
                    if da == 0 {
                        std::thread::sleep(Duration::from_secs(30));
                    }
                    let d = de.unwrap_or(0);
                    let _ = s.write_all(&datos[d..(d + da).min(t)]);
                    let _ = s.flush();
                    // Que llegue lo escrito antes del corte.
                    std::thread::sleep(Duration::from_millis(100));
                });
            }
        });
        (url, veces)
    }

    fn acabar(spec: DlSpec) -> Vec<Status> {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        rt.block_on(download_task(reqwest::Client::builder().no_proxy().build().unwrap(), spec, None, tx, None, None, None));
        std::iter::from_fn(|| rx.try_recv().ok()).filter_map(|e| if let Ev::Status(_, s) = e { Some(s) } else { None }).collect()
    }

    /// Danbooru enseñaba la rejilla y contestaba 403 a cada original: solo las
    /// miniaturas decían nuestro nombre. Con foto (una conexión) y con vídeo
    /// (sondeo y trozos), que van por caminos distintos.
    #[test]
    fn a_danbooru_se_le_dice_quienes_somos_tambien_al_descargar() {
        use std::io::{BufRead, Write};
        let dir = tempfile_dir("danbooru");
        let oyente = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let dir_srv = oyente.local_addr().unwrap();
        std::thread::spawn(move || {
            for c in oyente.incoming() {
                let mut c = c.unwrap();
                let (mut ua, mut linea) = (String::new(), String::new());
                let mut l = std::io::BufReader::new(c.try_clone().unwrap());
                while l.read_line(&mut linea).unwrap_or(0) > 2 {
                    if linea.to_lowercase().starts_with("user-agent:") {
                        ua.push_str(linea.trim());
                    }
                    linea.clear();
                }
                let r = if ua.contains("TodoDownloader/") && !ua.contains("Mozilla") { "200 OK" } else { "403 Forbidden" };
                let _ = write!(c, "HTTP/1.1 {r}\r\nContent-Length: 4\r\nConnection: close\r\n\r\nfoto");
            }
        });
        let baja = |host: &str, nombre: &str, conexiones| {
            let cliente = reqwest::Client::builder().no_proxy().user_agent(UA).resolve(host, dir_srv).build().unwrap();
            let mut spec = spec_http(1, format!("http://{host}:{}/original/{nombre}", dir_srv.port()), dir.join(nombre));
            spec.conexiones = conexiones;
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            tokio::runtime::Runtime::new().unwrap().block_on(download_task(cliente, spec, None, tx, None, None, None));
            std::iter::from_fn(|| rx.try_recv().ok()).filter_map(|e| if let Ev::Status(_, s) = e { Some(s) } else { None }).last()
        };
        assert!(baja("cdn.donmai.us", "a.jpg", 1) == Some(Status::Done));
        assert!(baja("cdn.donmai.us", "b.mp4", 4) == Some(Status::Done));
        assert!(baja("static1.e621.net", "c.jpg", 1) == Some(Status::Done));
        // A los demás se les sigue hablando como siempre.
        assert!(matches!(baja("files.yande.re", "d.jpg", 1), Some(Status::Error(_))));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Un original de verdad: `cargo test danbooru_en_vivo -- --ignored`.
    #[test]
    #[ignore = "usa la red"]
    fn danbooru_en_vivo() {
        let dir = tempfile_dir("danbooru-vivo");
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let c = reqwest::Client::builder().user_agent(UA).build().unwrap();
            let api = "https://danbooru.donmai.us/posts.json?limit=10&tags=rating:general";
            let v: serde_json::Value = identificarse(c.get(api), api).send().await.unwrap().json().await.unwrap();
            let url = v.as_array().unwrap().iter().find_map(|p| p["file_url"].as_str()).unwrap().to_string();
            println!("{url}");
            download_task(c, spec_http(1, url, dir.join("foto")), None, tx, None, None, None).await;
        });
        let fin = std::iter::from_fn(|| rx.try_recv().ok()).filter_map(|e| if let Ev::Status(_, s) = e { Some(s) } else { None }).last();
        assert!(fin == Some(Status::Done));
        println!("{} bytes", std::fs::metadata(dir.join("foto")).unwrap().len());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Con una línea que se corta, a la tercera vez acababa en error aunque
    /// cada intento avanzara. Y quien no sabe reanudar no puede dar vueltas.
    #[test]
    fn una_descarga_que_avanza_no_se_da_por_perdida() {
        let dir = tempfile_dir("corta");
        let datos: Arc<Vec<u8>> = Arc::new((0..6_000_000u32).map(|i| (i % 251) as u8).collect());
        let (url, veces) = servidor_que_corta(datos.clone(), 1_100_000, true);
        let fin = acabar(spec_http(1, url, dir.join("a.bin")));
        assert!(fin.last() == Some(&Status::Done));
        assert!(*datos == std::fs::read(dir.join("a.bin")).unwrap(), "idéntico");
        assert!(veces.load(Ordering::Relaxed) >= 6);

        let (url, veces) = servidor_que_corta(datos, 1_100_000, false);
        let fin = acabar(spec_http(2, url, dir.join("b.bin")));
        assert!(matches!(fin.last(), Some(Status::Error(_))));
        assert!(veces.load(Ordering::Relaxed) <= 4, "sin reanudar no se insiste siempre");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// La pausa solo se miraba al llegar datos: con el servidor callado, el
    /// botón no hacía nada.
    #[test]
    fn se_puede_pausar_aunque_el_servidor_se_calle() {
        let dir = tempfile_dir("callado");
        for conexiones in [1, 4] {
            let (url, _) = servidor_que_corta(Arc::new(vec![7; 9_000_000]), 0, true);
            let mut spec = spec_http(1, url, dir.join(format!("a{conexiones}.bin")));
            spec.conexiones = conexiones;
            let cancel = spec.cancel.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(500));
                cancel.store(true, Ordering::Relaxed);
            });
            let t = Instant::now();
            assert!(acabar(spec).last() == Some(&Status::Paused));
            assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    fn tempfile_dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("td-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Cada enlace, al motor que lo entiende.
    #[test]
    fn douyin_y_bilibili_van_a_quien_sabe_bajarlos() {
        let v = Some("https://www.douyin.com/video/7395513031184190774".to_string());
        for u in [
            "https://www.douyin.com/user/MS4wLjAB?modal_id=7395513031184190774",
            "https://www.douyin.com/user/MS4wLjAB?from=x&modal_id=7395513031184190774&a=b",
            "https://www.iesdouyin.com/share/video/7395513031184190774/?region=CN",
        ] {
            assert_eq!(douyin_a_video(u), v, "{u}");
        }
        for u in ["https://www.douyin.com/video/7395513031184190774", "https://www.douyin.com/user/X", "https://ejemplo.com/?modal_id=1", "https://www.douyin.com"] {
            assert_eq!(douyin_a_video(u), None, "{u}");
        }
        for u in ["https://www.bilibili.com/opus/12345?spm=1", "https://space.bilibili.com/9/article", "https://space.bilibili.com/9/upload/opus/"] {
            assert_eq!(engine_for_url(u), Engine::GalleryDl, "{u}");
        }
        for u in ["https://www.bilibili.com/video/BV1xx411c7mD", "https://space.bilibili.com/9/video", "https://t.bilibili.com/9"] {
            assert_eq!(engine_for_url(u), Engine::YtDlp, "{u}");
        }
        for u in ["https://v.douyin.com/abc/", "https://vm.tiktok.com/x", "https://www.tiktok.com/t/x/"] {
            assert!(es_enlace_corto(u), "{u}");
        }
        assert!(!es_enlace_corto("https://www.tiktok.com/@ana/video/1"));
        assert!(se_recoge("https://p16-common-sign.tiktokcdn-eu.com/a~noop.jpeg?x=1"));
        assert!(se_recoge("https://scontent-mad1-1.cdninstagram.com/v/a.jpg"));
    }

    /// La máxima calidad de Threads de punta a punta, con el código de la
    /// aplicación: leer el post, bajar la pista de vídeo de 1080p y juntarle
    /// el audio con ffmpeg (`anadir_audio`). Necesita red, ffmpeg y ffprobe:
    /// `cargo test -- --ignored threads_maxima_calidad_en_vivo`
    #[test]
    #[ignore]
    fn threads_maxima_calidad_en_vivo() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let client = reqwest::Client::builder().build().unwrap();
            let d = threads::clasificar("https://www.threads.com/@netflix/post/De1nYC8Eggo").unwrap();
            let v = threads_leer(&client, &d, None).await.expect("post").0.items.remove(0);
            assert!(!v.audio_url.is_empty(), "la máxima calidad llega en dos pistas");
            let dir = std::env::temp_dir().join(format!("td-threads-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("netflix_De1nYC8Eggo.mp4");
            let video = client.get(&v.url).send().await.unwrap().bytes().await.unwrap();
            std::fs::write(&path, &video).unwrap();
            let spec = DlSpec {
                id: 1,
                url: v.url.clone(),
                page_url: v.post_url.clone(),
                path: path.clone(),
                entrega: PathBuf::new(),
                calidad: Calidad::default(),
                js: None,
                engine: Engine::Http,
                extra_args: Vec::new(),
                ffmpeg: Some("ffmpeg".into()),
                prefer_bitrate: false,
                cancel: Arc::new(AtomicBool::new(false)),
                lang: Lang::Es,
                cookie: String::new(),
                auth: String::new(),
                conexiones: 1,
                kemono_preview: false,
                num_en_post: 0,
                audio_url: v.audio_url.clone(),
                orden: Arc::new(AtomicI64::new(0)),
                historial: false,
            };
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            anadir_audio(&client, &spec, &tx).await;
            assert!(rx.try_recv().is_err(), "sin avisos: el audio se ha juntado");
            let sonda = std::process::Command::new("ffprobe")
                .args(["-v", "error", "-show_entries", "stream=codec_type,width,height", "-of", "csv=p=0"])
                .arg(&path)
                .output()
                .unwrap();
            let salida = String::from_utf8_lossy(&sonda.stdout).to_string();
            let _ = std::fs::remove_dir_all(&dir);
            assert!(salida.contains("audio"), "{salida}");
            assert!(salida.contains("1920,1080"), "{salida}");
        });
    }

    /// Threads de verdad, con el mismo `threads_leer` que usa la aplicación:
    /// un post de vídeo, uno con carrusel y un perfil, sin sesión. Lo que
    /// comprueba es el contrato que no controla nadie de aquí: que con las
    /// cabeceras de navegación threads.com sirva las publicaciones en el HTML.
    /// `cargo test -- --ignored threads_en_vivo`
    #[test]
    #[ignore]
    fn threads_en_vivo() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let client = reqwest::Client::builder().build().unwrap();

            let d = threads::clasificar("https://www.threads.com/@netflix/post/De1nYC8Eggo").unwrap();
            let (l, _) = threads_leer(&client, &d, None).await.expect("post de vídeo");
            assert_eq!(l.items.len(), 1);
            let v = &l.items[0];
            assert!(v.is_video && v.ext == "mp4", "{v:?}");
            assert!(v.width >= 1280, "{}x{}", v.width, v.height);

            let d = threads::clasificar("https://www.threads.com/@nasa/post/Decc755lYhC").unwrap();
            let (l, _) = threads_leer(&client, &d, None).await.expect("post con carrusel");
            assert_eq!(l.items.len(), 4, "{:?}", l.items.iter().map(|i| &i.url).collect::<Vec<_>>());
            assert!(l.items.iter().all(|i| i.count_in_post == 4 && !i.is_video));

            let d = threads::clasificar("https://www.threads.com/@nasa").unwrap();
            let (l, cookie) = threads_leer(&client, &d, None).await.expect("perfil");
            assert!(l.publicaciones >= 1, "{}", l.publicaciones);
            assert!(l.items.iter().all(|i| i.author == "nasa"));
            eprintln!("perfil @nasa: {} publicaciones, {} archivos, más: {}", l.publicaciones, l.items.len(), l.hay_mas);
            assert!(l.paginador.as_ref().is_some_and(|p| p.hay_mas() && !p.con_sesion()), "{:?}", l.paginador);
            assert!(cookie.contains("csrftoken="), "threads.com pone sus cookies al visitante: {cookie:?}");
        });
    }

    /// Un perfil ENTERO sin sesión, con el mismo código que la aplicación:
    /// `browse_threads` y su recorrido, recogiendo los eventos que llegarían a
    /// la interfaz. @zuck son 12 páginas, ~50 s. Otro perfil, con
    /// `TD_THREADS_USUARIO=…`. `cargo test -- --ignored threads_perfil_en_vivo --nocapture`
    #[test]
    #[ignore]
    fn threads_perfil_en_vivo() {
        let usuario = std::env::var("TD_THREADS_USUARIO").unwrap_or_else(|_| "zuck".into());
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let client = reqwest::Client::builder().build().unwrap();
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let url = format!("https://www.threads.com/@{usuario}");
            browse_threads(client, url, Vec::new(), UA.into(), tx, 1, Arc::new(AtomicBool::new(false))).await;
            let (mut items, mut paginas, mut aviso, mut sigue, mut fin) = (Vec::new(), Vec::new(), String::new(), None, false);
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    Ev::GalleryResults(i, p, _) => {
                        paginas.push(p);
                        items.extend(i);
                    }
                    Ev::GalleryNotice(a, _) => aviso = a,
                    Ev::ThreadsSigue(s, _) => sigue = s,
                    Ev::GalleryError(e, _) => panic!("{e}"),
                    Ev::GalleryDone(_) => fin = true,
                    _ => {}
                }
            }
            eprintln!("@{usuario}: {} archivos en {} entregas; aviso final: {aviso}", items.len(), paginas.len());
            assert!(fin, "acaba con GalleryDone");
            assert!(!items.is_empty());
            assert!(paginas.windows(2).all(|w| w[1] == w[0] + 1), "páginas seguidas: {paginas:?}");
            let mut urls = std::collections::HashSet::new();
            assert!(items.iter().all(|i| urls.insert(i.url.split('?').next().unwrap_or("").to_string())), "sin repetidos");
            assert!(items.iter().all(|i| i.author.eq_ignore_ascii_case(&usuario)));
            let completo = aviso.contains("perfil completo") || aviso.contains("whole profile");
            assert!(completo || sigue.is_some(), "o se ha leído entero, o «Cargar más» puede seguir: {aviso}");
            assert!(!aviso.contains('⚠'), "sin cortes: {aviso}");
        });
    }

    /// Una galería de E-Hentai de verdad, con el código de la aplicación:
    /// listarla entera, sus miniaturas, y bajar la foto que se pega suelta.
    /// `TD_EH_URL` cambia la galería; con `TD_EH_COOKIES=<cookies.txt>` prueba
    /// además que baja el ORIGINAL, que es lo que no se pudo medir sin cuenta.
    /// `cargo test -- --ignored ehentai_en_vivo --nocapture`
    #[test]
    #[ignore]
    fn ehentai_en_vivo() {
        let url = std::env::var("TD_EH_URL").unwrap_or_else(|_| "https://e-hentai.org/s/3621bd7609/4138432-8".into());
        let cookies: Vec<String> =
            std::env::var("TD_EH_COOKIES").map(|c| vec!["--cookies".into(), c]).unwrap_or_default();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let client = reqwest::Client::builder().user_agent(UA).build().unwrap();
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            ehentai_red::listar(client.clone(), url.clone(), cookies.clone(), tx.clone(), 1, Arc::new(AtomicBool::new(false))).await;
            tokio::time::sleep(Duration::from_secs(8)).await; // las miniaturas van aparte
            let (mut items, mut minis, mut fin) = (Vec::new(), std::collections::HashSet::new(), false);
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    Ev::GalleryResults(i, p, _) => {
                        eprintln!("página {p}: {} fotos", i.len());
                        items.extend(i);
                    }
                    Ev::GalleryThumb(i, img, _) => {
                        assert!(img.size[0] > 20 && img.size[1] > 20);
                        minis.insert(i);
                    }
                    Ev::GalleryNotice(a, _) => eprintln!("{a}"),
                    Ev::GalleryError(e, _) => panic!("{e}"),
                    Ev::GalleryDone(_) => fin = true,
                    _ => {}
                }
            }
            assert!(fin && !items.is_empty());
            assert_eq!(items.len(), items[0].count_in_post as usize, "la galería entera");
            assert!(items.iter().enumerate().all(|(i, it)| it.index_in_post == i as u32 + 1), "en orden y sin repetir");
            eprintln!("{} fotos, {} miniaturas", items.len(), minis.len());

            let elegida = items.iter().find(|i| i.selected).unwrap_or(&items[0]).clone();
            if ehentai::es_foto(&url) {
                assert_eq!(elegida.index_in_post, ehentai::posicion(&url), "la pegada llega marcada");
            }
            let dir = std::env::temp_dir().join(format!("td-eh-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let spec = DlSpec {
                id: 1,
                url: elegida.url.clone(),
                page_url: elegida.post_url.clone(),
                path: dir.join(&elegida.filename),
                entrega: PathBuf::new(),
                calidad: Calidad::default(),
                js: None,
                engine: Engine::Http,
                extra_args: cookies.clone(),
                ffmpeg: None,
                prefer_bitrate: false,
                cancel: Arc::new(AtomicBool::new(false)),
                lang: Lang::Es,
                cookie: String::new(),
                auth: String::new(),
                conexiones: 4,
                kemono_preview: false,
                num_en_post: elegida.index_in_post,
                audio_url: String::new(),
                orden: Arc::new(AtomicI64::new(0)),
                historial: false,
            };
            ehentai_red::descargar(&client, spec, &tx).await;
            let mut hecho = false;
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    Ev::Status(_, Status::Done) => hecho = true,
                    Ev::Toast(a) | Ev::ErrorDetail(_, a) => eprintln!("aviso: {a}"),
                    _ => {}
                }
            }
            let nombres: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
            let medidas: Vec<_> = nombres.iter().map(|n| image::image_dimensions(dir.join(n)).unwrap()).collect();
            let _ = std::fs::remove_dir_all(&dir);
            eprintln!("bajado: {nombres:?} {medidas:?}");
            assert!(hecho);
            assert_eq!(nombres.len(), 1, "sin restos");
            if !cookies.is_empty() {
                assert!(!nombres[0].contains("px."), "con sesión tiene que ser el original: {nombres:?}");
            }
        });
    }

    /// La paginación CON SESIÓN, la parte que no se pudo medir donde se
    /// escribió (ver `threads.rs`). Necesita un cookies.txt con la sesión de
    /// threads.com, y lee por defecto un perfil que Threads no enseña a
    /// visitantes (@nasawebb):
    /// `TD_THREADS_COOKIES=~/cookies.txt cargo test -- --ignored threads_sesion_en_vivo --nocapture`
    /// No imprime ni una cookie ni un token: solo recuentos.
    #[test]
    #[ignore]
    fn threads_sesion_en_vivo() {
        let Ok(ruta) = std::env::var("TD_THREADS_COOKIES") else {
            panic!("falta TD_THREADS_COOKIES=<ruta de un cookies.txt con la sesión de threads.com>");
        };
        let usuario = std::env::var("TD_THREADS_USUARIO").unwrap_or_else(|_| "nasawebb".into());
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let client = reqwest::Client::builder().build().unwrap();
            let cookies = vec!["--cookies".to_string(), ruta];
            let d = threads::Destino::Perfil { usuario: usuario.clone() };
            let (l, sesion) = match threads_leer_con_sesion(&client, &d, &cookies, UA).await {
                Ok(x) => x,
                Err(e) => panic!("la página del perfil con la sesión: {e:?}"),
            };
            eprintln!("@{usuario} con sesión: {} publicaciones, {} archivos en su página", l.publicaciones, l.items.len());
            let pag = l.paginador.expect("la página trae su consulta");
            assert!(pag.con_sesion(), "la página no reconoce la sesión (sin fb_dtsg o sin id): {pag:?}");
            if !pag.hay_mas() {
                eprintln!("el perfil cabe en su página: no hay página siguiente que probar");
                return;
            }
            let mut sigue = ThreadsSigue {
                pag,
                cookie: sesion.cookie,
                ua: sesion.ua,
                ua_navegador: UA.into(),
                vistas: l.vistas,
                publicaciones: l.publicaciones,
                archivos: l.items.len(),
            };
            for n in 1..=2 {
                assert!(pausa_threads(&AtomicBool::new(false)).await);
                match threads_pagina(&client, &mut sigue).await {
                    Ok(p) => eprintln!("página {n} con sesión: {} publicaciones nuevas, {} archivos", p.publicaciones, p.items.len()),
                    Err(e) => panic!("página {n} con sesión: {}", e.texto(Lang::Es)),
                }
                if !sigue.pag.hay_mas() {
                    break;
                }
            }
        });
    }

    /// Prueba EN VIVO contra la API, fuera de la tanda normal porque depende
    /// de la red. Se lanza con `cargo test -- --ignored kemono_api`. Es la
    /// que demuestra que la cabecera `Accept: text/css` sigue valiendo y que
    /// la respuesta —que el servidor manda comprimida— se descomprime sola.
    #[test]
    #[ignore]
    fn kemono_api_en_vivo() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let client = reqwest::Client::builder().build().unwrap();
            let d = kemono::clasificar("https://kemono.cr/patreon/user/135298579").unwrap();
            let perfil = kemono_get(&client, &d.api_perfil().unwrap()).await.expect("perfil");
            let p = kemono::perfil_de_json(&perfil).expect("perfil json");
            assert_eq!(p.nombre, "Thebardspirit");
            assert!(p.post_count > 500, "{}", p.post_count);
            let pagina = kemono_get(&client, &d.api_posts(1).unwrap()).await.expect("posts");
            let items = kemono::items_de_listado(&pagina, kemono::Sitio::Kemono, &p.nombre).expect("listado");
            assert!(items.len() > 50, "{}", items.len());
            let posts: std::collections::HashSet<&str> = items.iter().map(|i| i.post_id.as_str()).collect();
            // La API pagina por offset de 50, pero una página puede traer
            // MENOS: medido el 21 de octubre de 2026, la primera de este
            // creador trajo 40 de sus 542. Lo que sí es fijo es el tope.
            assert!((1..=50).contains(&posts.len()), "{}", posts.len());
            // Y la miniatura del primero existe de verdad.
            let r = client
                .get(&items[0].thumb_url)
                .header(reqwest::header::REFERER, referer_for(&items[0].thumb_url))
                .send()
                .await
                .expect("miniatura");
            assert!(r.status().is_success(), "{}", r.status());
            // Sin la cabecera, 403: es el contrato del sitio.
            let r = client.get(d.api_perfil().unwrap()).send().await.unwrap();
            assert_eq!(r.status().as_u16(), 403);
        });
    }

    /// Un creador se resuelve por su `vanity` contra la API, no descargando
    /// su página: la página es un desafío de Cloudflare para todo lo que no
    /// sea un navegador, y por ahí es por donde gallery-dl se caía.
    #[test]
    fn patreon_creador_se_resuelve_por_vanity_y_no_por_la_pagina() {
        for u in [
            "https://www.patreon.com/c/Kei_Artworks/posts",
            "https://www.patreon.com/c/Kei_Artworks",
            "https://www.patreon.com/cw/Kei_Artworks/",
            "https://www.patreon.com/Kei_Artworks",
            "https://patreon.com/Kei_Artworks/posts?filters[tag]=sketch",
        ] {
            assert_eq!(patreon_vanity_de_url(u).as_deref(), Some("Kei_Artworks"), "{u}");
        }
        // Lo que NO es un creador: ahí no hay nada que resolver por vanity.
        for u in [
            "https://www.patreon.com/posts/sorry-i-was-166592250",
            "https://www.patreon.com/collection/12345",
            "https://www.patreon.com/home",
            "https://www.patreon.com/id:10554032",
            "https://www.patreon.com/user?u=93825903",
            "https://www.patreon.com/c/",
            "https://www.patreon.com/Kei_Artworks/membership",
            "https://www.patreon.com/login",
            "https://patreon.com.atacante.example/Kei_Artworks",
        ] {
            assert!(patreon_vanity_de_url(u).is_none(), "{u}");
        }
        // `id:` viene hecho y se conserva la query, que gallery-dl lee.
        assert_eq!(
            patreon_id_de_url("https://www.patreon.com/id:10554032?filters[tag]=x").as_deref(),
            Some("10554032")
        );
        assert!(patreon_id_de_url("https://www.patreon.com/c/Kei_Artworks").is_none());

        // La respuesta real de `/api/campaigns?filter[vanity]=kei_artworks`,
        // recortada a lo que se lee.
        let real = r#"{"data":[{"id":"10554032","type":"campaign","attributes":{"vanity":"Kei_Artworks"}}],"meta":{"pagination":{"total":1}}}"#;
        assert_eq!(patreon_campaign_de_vanity_json(real).as_deref(), Some("10554032"));
        // Creador cerrado: `data` vacío. Nombre inválido: `errors`.
        assert!(patreon_campaign_de_vanity_json(r#"{"data":[],"meta":{}}"#).is_none());
        assert!(patreon_campaign_de_vanity_json(
            r#"{"errors":[{"code_name":"CampaignNotFound","status":"404"}]}"#
        )
        .is_none());

        // El archivo se reconoce por post y hash de medio, no por la firma.
        let cdn = "https://c10.patreonusercontent.com/4/patreon-media/p/post/166592250/3cbea275b1b645d69c917870268e0d82/eyJ3IjoxMDgwfQ%3D%3D/1.png?token-hash=abc&token-time=1793836800";
        assert_eq!(
            patreon_media_clave(cdn).as_deref(),
            Some("166592250/3cbea275b1b645d69c917870268e0d82")
        );
        assert!(patreon_media_clave("https://www.patreon.com/file?h=1&i=2").is_none());
    }

    /// En vivo, fuera de la tanda normal: `cargo test -- --ignored patreon_api`.
    /// Demuestra que la API resuelve la campaña sin sesión y que la página del
    /// creador, que es lo que gallery-dl usaba, responde con el desafío.
    #[test]
    #[ignore]
    fn patreon_api_en_vivo() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let id = patreon_campaign_id("https://www.patreon.com/c/kei_artworks/posts", &[]).await;
            assert_eq!(id.as_deref(), Some("10554032"));
            assert_eq!(
                patreon_resolver_creador("https://www.patreon.com/c/Kei_Artworks/posts?sort=published_at", &[]).await,
                "https://www.patreon.com/id:10554032?sort=published_at"
            );
            // Un post NO se toca: no es un creador.
            let post = "https://www.patreon.com/posts/sorry-i-was-166592250";
            assert_eq!(patreon_resolver_creador(post, &[]).await, post);
            // Y el post suelto sigue saliendo por la API, con sus archivos.
            let items = patreon_listar_post(post, &[]).await.expect("post por API");
            assert!(!items.is_empty());
            assert!(items.iter().all(|i| patreon_media_clave(&i.url).is_some() || i.url.contains("/file?")));
        });
    }

    /// La especificación de navegador de gallery-dl lleva el dominio justo
    /// detrás del nombre, antes del llavero y del perfil. Ponerlo en otro
    /// sitio exporta la sesión entera o no exporta nada.
    /// Un enlace caducado de Patreon se busca por el nombre COMPLETO con el que
    /// se guardó. Por sufijo, `…_11.zip` casaba con `1.zip`.
    #[test]
    fn el_enlace_fresco_de_patreon_es_el_del_mismo_archivo() {
        let items = [("1.zip", "https://cdn/1"), ("11.zip", "https://cdn/11"), ("portada.png", "https://cdn/p")];
        let buscar = |n: &str| patreon_por_nombre(n, items.iter().copied());
        assert_eq!(buscar("Kei_166592250_11.zip").as_deref(), Some("https://cdn/11"));
        assert_eq!(buscar("Kei_166592250_1.zip").as_deref(), Some("https://cdn/1"));
        assert_eq!(buscar("Kei_166592250_portada.png").as_deref(), Some("https://cdn/p"));
        assert!(buscar("Kei_166592250_otro.zip").is_none());
        // Dos archivos que darían el mismo nombre: mejor ninguno que el malo.
        let dobles = [("a.png", "https://cdn/a1"), ("a.png", "https://cdn/a2")];
        assert!(patreon_por_nombre("X_1_a.png", dobles.iter().copied()).is_none());
    }

    /// La URL ficticia del puente de cookies no puede ser de ningún sitio con
    /// extractor propio: con la de Patreon, gallery-dl abría su página y no
    /// exportaba nada.
    #[test]
    fn la_url_del_puente_de_cookies_no_es_de_ningun_sitio() {
        let host = host_of(SESION_URL_FICTICIA).unwrap();
        assert!(host.ends_with(".invalid"), "{host}");
        assert!(!is_gallery_site(SESION_URL_FICTICIA));
        assert!(kemono::sitio_de_archivo(SESION_URL_FICTICIA).is_none());
        // Termina en una extensión de imagen: es lo que hace que la atienda el
        // extractor de enlaces directos de gallery-dl y no ninguno de sitio.
        assert!(SESION_URL_FICTICIA.ends_with(".png"));
    }

    #[test]
    fn el_navegador_se_acota_al_dominio_para_gallery_dl() {
        assert_eq!(spec_navegador_galdl("chrome", "patreon.com"), "chrome/.patreon.com");
        assert_eq!(spec_navegador_galdl("chrome", ".patreon.com"), "chrome/.patreon.com");
        assert_eq!(spec_navegador_galdl("chrome:Profile 1", "v2ph.com"), "chrome/.v2ph.com:Profile 1");
        assert_eq!(spec_navegador_galdl("chromium+kwallet", "v2ph.com"), "chromium/.v2ph.com+kwallet");
        assert_eq!(
            spec_navegador_galdl("brave+gnomekeyring:Default", "v2ph.com"),
            "brave/.v2ph.com+gnomekeyring:Default"
        );
        // Quien ya acotó, manda.
        assert_eq!(spec_navegador_galdl("chrome/.otro.com", "v2ph.com"), "chrome/.otro.com");
        // La casilla apagada no manda navegador alguno.
        let mut s = Settings { use_browser_cookies: false, cookies_browser: "chrome".into(), ..Default::default() };
        assert_eq!(navegador_cookies(&s), "");
        s.use_browser_cookies = true;
        assert_eq!(navegador_cookies(&s), "chrome");
    }

    /// En vivo: `kemono.cr/data/…` redirige al servidor de ficheros y deja las
    /// cookies de DDoS-Guard en la misma respuesta. Es lo que el motor nativo
    /// tiene que llevarse consigo. `cargo test -- --ignored kemono_redir`.
    #[test]
    #[ignore]
    fn kemono_redireccion_en_vivo() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let u = "https://kemono.cr/data/88/df/88df6e1c2d21355e6cfa943b2069d31e717afeefb55ff2b88c5a134fd3e00604.png";
            let (destino, cookie) = kemono_resolver_archivo(u).await.expect("302 con Location");
            assert!(destino.starts_with("https://") && destino.contains("kemono.cr/data/"), "{destino}");
            assert_ne!(destino, u, "debería ser el servidor de ficheros, no la portada");
            assert!(cookie.contains("__ddg"), "cookies de DDoS-Guard: {cookie}");
            assert!(!cookie.contains("Domain="), "solo nombre=valor: {cookie}");
            // Coomer: mismo software, misma redirección (`n3.coomer.st`) y
            // mismas cookies. Comprobado el 21 de octubre de 2026.
            let u = "https://coomer.st/data/56/0b/560b7d65dc462caebf9a1530d95bd47374a0fdf2e40a585c83f3046b4ab1ba1e.jpg";
            let (destino, cookie) = kemono_resolver_archivo(u).await.expect("302 con Location");
            assert!(destino.contains("coomer.st/data/") && destino != u, "{destino}");
            assert!(cookie.contains("__ddg"), "{cookie}");
            assert!(kemono::es_archivo(&destino), "el servidor final también es del sitio: {destino}");
        });
    }

    /// DE PUNTA A PUNTA, en vivo: la ruta de descarga de Kemono con los
    /// originales caídos. Reproduce el fallo visto en uso («error sending
    /// request» contra `n1.kemono.cr`) y comprueba lo que tiene que pasar
    /// después: la fila se renombra a `…_preview.jpg`, el archivo es un JPEG
    /// de verdad, el disyuntor queda armado y la SEGUNDA descarga ya no espera
    /// al servidor muerto. `cargo test -- --ignored kemono_descarga`.
    #[test]
    #[ignore]
    fn kemono_descarga_en_vivo_con_originales_caidos() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let dir = std::env::temp_dir().join(format!("td-kemono-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let client = reqwest::Client::builder()
                .user_agent(UA)
                .connect_timeout(Duration::from_secs(15))
                .read_timeout(Duration::from_secs(60))
                .build()
                .unwrap();
            let spec = |id: u64, hash: &str, nombre: &str| DlSpec {
                id,
                url: format!("https://kemono.cr/data/{}/{}/{hash}.png", &hash[..2], &hash[2..4]),
                page_url: "https://kemono.cr/patreon/user/135298579/post/121604542".into(),
                path: dir.join(nombre),
                entrega: PathBuf::new(),
                calidad: Calidad::default(),
                js: None,
                engine: Engine::Http,
                extra_args: Vec::new(),
                ffmpeg: None,
                prefer_bitrate: false,
                cancel: Arc::new(AtomicBool::new(false)),
                lang: Lang::Es,
                cookie: String::new(),
                auth: String::new(),
                conexiones: 1,
                kemono_preview: true,
                num_en_post: 0,
                audio_url: String::new(),
                orden: Arc::new(AtomicI64::new(0)),
                historial: false,
            };
            kemono::marcar_originales_vivos(kemono::Sitio::Kemono);

            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let t0 = Instant::now();
            run_kemono_archivo(
                &client,
                spec(1, "c890722a0ddf757cc84a8bc13002464557738cd70cb30079140344d4e9384cbe", "TB_121604542_5-2-2025-1.png"),
                &tx,
            )
            .await;
            let primera = t0.elapsed();
            drop(tx);
            let mut renombrada = String::new();
            let mut final_ok = false;
            while let Some(ev) = rx.recv().await {
                match ev {
                    Ev::Renamed(1, n) => renombrada = n,
                    Ev::Status(1, Status::Done) => final_ok = true,
                    Ev::Status(1, Status::Error(e)) => panic!("terminó en error: {e}"),
                    _ => {}
                }
            }
            let ruta = dir.join("TB_121604542_5-2-2025-1_preview.jpg");
            let bytes = std::fs::read(&ruta).unwrap_or_default();
            // Si algún día el original vuelve, esto bajaría el PNG: también vale.
            let original = dir.join("TB_121604542_5-2-2025-1.png");
            if original.exists() {
                eprintln!("el original respondió: la avería parece resuelta");
                return;
            }
            assert!(final_ok, "la fila no terminó");
            assert_eq!(renombrada, "TB_121604542_5-2-2025-1_preview.jpg");
            assert!(bytes.starts_with(&[0xFF, 0xD8]), "no es un JPEG: {} bytes", bytes.len());
            assert!(kemono::originales_caidos(kemono::Sitio::Kemono), "el disyuntor debería estar armado");

            // La segunda ya no pregunta al servidor muerto.
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let t1 = Instant::now();
            run_kemono_archivo(
                &client,
                spec(2, "b0f50af30b803a30d0f88e011fc660d4f23d6240fa30fa12e3050b9218409dcb", "TB_121604542_5-2-2025-2.png"),
                &tx,
            )
            .await;
            let segunda = t1.elapsed();
            drop(tx);
            let mut ok2 = false;
            while let Some(ev) = rx.recv().await {
                if let Ev::Status(2, Status::Done) = ev {
                    ok2 = true;
                }
            }
            assert!(ok2);
            assert!(dir.join("TB_121604542_5-2-2025-2_preview.jpg").exists());
            eprintln!("primera: {primera:?}, segunda: {segunda:?}");
            assert!(segunda < primera, "la segunda debería saltarse el original");
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    /// El plazo del listado es de INACTIVIDAD. Con procesos reales que imitan
    /// a gallery-dl: uno que tarda más que el plazo sin dejar de escribir
    /// termina bien; uno callado se corta con `TimedOut`; uno que anuncia una
    /// espera la sobrevive; y la parada sigue siendo `Interrupted`, que el
    /// listado calla, a diferencia del plazo agotado, que ahora se dice.
    #[cfg(unix)]
    #[test]
    fn el_plazo_del_listado_es_de_inactividad_y_respeta_las_esperas() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let sh = |guion: &str| {
                let mut c = tokio::process::Command::new("sh");
                c.args(["-c", guion]);
                c
            };
            let corto = Duration::from_millis(1200);

            // 1. Escribe cada 0,5 s durante ~2,5 s con un plazo de 1,2 s.
            let mut lineas = 0;
            let r = run_lineas_timeout(
                sh("for i in 1 2 3 4 5; do echo \"[3,\\\"x$i\\\"]\"; sleep 0.5; done"),
                corto,
                corto,
                None,
                |_| lineas += 1,
                |_| {},
            )
            .await;
            assert!(r.is_ok(), "{r:?}");
            assert_eq!(lineas, 5);

            // 2. Callado más que el plazo: se corta, y se distingue de una parada.
            let t0 = Instant::now();
            let r = run_lineas_timeout(sh("sleep 5"), corto, corto, None, |_| {}, |_| {}).await;
            assert_eq!(r.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
            assert!(t0.elapsed() < Duration::from_secs(4), "{:?}", t0.elapsed());

            // 3. Anuncia una espera por stderr y duerme más que el plazo normal.
            let mut avisos = Vec::new();
            let r = run_lineas_timeout(
                sh("echo '[twitter][info] Waiting for 1 minutes until 13:45:12 (rate limit)' >&2; sleep 2; echo '[1]'"),
                corto,
                Duration::from_secs(5),
                None,
                |_| {},
                |a| avisos.push(a.to_string()),
            )
            .await;
            let (estado, stderr) = r.expect("la espera declarada no es inactividad");
            assert!(estado.success());
            assert!(stderr.contains("Waiting for 1 minutes"), "{stderr}");
            assert_eq!(avisos.len(), 1);

            // 4. Detener.
            let parar = Arc::new(AtomicBool::new(false));
            let p2 = parar.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(300)).await;
                p2.store(true, Ordering::Relaxed);
            });
            let r = run_lineas_timeout(
                sh("while true; do echo '[1]'; sleep 0.1; done"),
                corto,
                corto,
                Some(parar),
                |_| {},
                |_| {},
            )
            .await;
            assert_eq!(r.unwrap_err().kind(), std::io::ErrorKind::Interrupted);
        });
    }

    /// Detener un listado, o agotar su plazo, mata también al NIETO. gallery-dl
    /// de PyInstaller corre Python como hijo del cargador: si solo muere el
    /// cargador, el nieto sigue pidiendo páginas —con las cookies de quien lo
    /// usa— sin que nadie lea la respuesta.
    #[cfg(unix)]
    #[test]
    fn detener_un_listado_mata_tambien_al_nieto() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let dir = std::env::temp_dir().join(format!("td-nieto-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            // El nieto deja una marca al cabo de 1,5 s si sigue vivo.
            let sh = |marca: &std::path::Path| {
                let mut c = tokio::process::Command::new("sh");
                c.args(["-c", &format!("(sleep 1.5; touch '{}') & wait", marca.display())]);
                c
            };
            let corto = Duration::from_millis(400);

            let m1 = dir.join("lineas");
            let r = run_lineas_timeout(sh(&m1), corto, corto, None, |_| {}, |_| {}).await;
            assert_eq!(r.unwrap_err().kind(), std::io::ErrorKind::TimedOut);

            let m2 = dir.join("captura");
            let parar = Arc::new(AtomicBool::new(false));
            let p2 = parar.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(300)).await;
                p2.store(true, Ordering::Relaxed);
            });
            let r = run_capture_timeout(sh(&m2), Duration::from_secs(10), Some(parar)).await;
            assert_eq!(r.unwrap_err().kind(), std::io::ErrorKind::Interrupted);

            tokio::time::sleep(Duration::from_secs(2)).await;
            let vivos: Vec<_> = [&m1, &m2].into_iter().filter(|m| m.exists()).collect();
            let _ = std::fs::remove_dir_all(&dir);
            assert!(vivos.is_empty(), "el nieto siguió vivo tras la parada: {vivos:?}");
        });
    }

    /// Las esperas que gallery-dl anuncia no son inactividad, y su hora se
    /// enseña tal cual. Formato de `extractor/common.py:wait`.
    #[test]
    fn las_esperas_de_gallery_dl_se_reconocen() {
        let x = "[twitter][info] Waiting for 15 minutes until 13:45:12 (rate limit)";
        let ig = "[instagram][info] Waiting for 1 minutes until 12:41:19 (429 Too Many Requests)";
        assert!(es_espera_declarada(x));
        assert!(es_espera_declarada(ig));
        assert_eq!(hora_de_espera(x).as_deref(), Some("13:45:12"));
        assert_eq!(hora_de_espera(ig).as_deref(), Some("12:41:19"));
        assert!(!es_espera_declarada("[twitter][debug] Sleeping 0.50 seconds (request)"));
        assert!(!es_espera_declarada("[instagram][error] HttpError: 401 Unauthorized"));
    }

    /// Cada fallo de X lleva al consejo que le toca, con los textos reales de
    /// gallery-dl. Mandar a revisar la sesión a quien tiene una cuenta
    /// protegida delante, o a actualizar a quien no tiene sesión, es tiempo
    /// perdido.
    #[test]
    fn los_fallos_de_x_tienen_su_consejo() {
        let u = "https://x.com/alguien";
        let pista = |e: &str| galdl_hint(Lang::Es, u, e);
        let es = |k: &'static str| Some(i18n::t(Lang::Es, k));
        assert_eq!(
            pista("[twitter][error] AuthRequired: authenticated cookies needed to access this timeline"),
            es("err.x_sesion")
        );
        assert_eq!(pista("[twitter][error] AbortExtraction: 'Could not authenticate you'"), es("err.x_sesion"));
        assert_eq!(pista("[twitter][error] AuthorizationError: alguien's Tweets are protected"), es("err.x_protegida"));
        assert_eq!(pista("[twitter][error] AuthorizationError: Account temporarily locked"), es("err.x_bloqueada"));
        assert_eq!(pista("[twitter][error] KeyError: 'data'"), es("err.x_galdl_viejo"));
        assert_eq!(pista("[twitter][error] HttpError: '404 Not Found' for 'https://x.com/i/api/graphql/…'"), es("err.x_galdl_viejo"));
        // Lo de X no se le dice a otro sitio, ni a un impostor.
        assert_eq!(galdl_hint(Lang::Es, "https://www.instagram.com/a", "Could not authenticate you"), None);
        assert_eq!(galdl_hint(Lang::Es, "https://x.com.atacante.net/a", "authenticated cookies needed"), None);
    }

    /// Instagram se lista con los vídeos como MP4 directo: el `ytdl:` que
    /// gallery-dl usa por omisión no es descargable fuera de su proceso.
    #[test]
    fn instagram_se_lista_con_videos_directos() {
        let o = galdl_opts_listado("https://www.instagram.com/alguien/");
        assert!(o.iter().any(|a| a == "extractor.instagram.videos=merged"), "{o:?}");
        // Solo al listar: descargando el perfil entero, gallery-dl sí tiene el
        // manifiesto DASH y puede montar la mejor calidad.
        assert!(!galdl_site_opts("https://www.instagram.com/alguien/").iter().any(|a| a.contains("videos=")));
        assert!(galdl_opts_listado("https://instagram.com.atacante.example/a").is_empty());
    }

    /// La comparación de versiones decide si se le dice a alguien «actualiza»
    /// cuando Instagram falla. Un falso positivo manda a hacer algo inútil; un
    /// falso negativo esconde la causa más probable.
    #[test]
    fn la_ficha_de_instagram_solo_se_pide_de_perfiles() {
        let f = |u: &str| url_ficha_instagram(u);
        let info = Some("https://www.instagram.com/fulano/info/".to_string());
        assert_eq!(f("https://www.instagram.com/fulano/posts/"), info);
        assert_eq!(f("https://www.instagram.com/fulano/?hl=es"), info);
        for u in ["https://www.instagram.com/p/AbC/", "https://www.instagram.com/fulano/tagged/", "https://www.instagram.com/stories/x/1/", "https://www.instagram.com/"] {
            assert_eq!(f(u), None, "{u}");
        }
    }

    #[test]
    fn instagram_vacio_no_culpa_a_la_version_ni_a_las_cookies() {
        // El caso real: gallery-dl 1.32.22-dev, un perfil carga y otro da `[]`.
        let nuevo = i18n::instagram_vacio(Lang::Es, Some("1.32.22-dev:2026.11.23"), Some("1.32.23"), true);
        assert!(nuevo.contains("aceptado") && !nuevo.contains("Actualizar"), "{nuevo}");
        assert!(i18n::instagram_vacio(Lang::Es, Some("1.32.10"), Some("1.32.23"), true).contains("Actualizar"));
        let f = |p, privado, s| i18n::instagram_porque(Lang::Es, Some(&gallery::FichaInstagram { publicaciones: p, privado, lo_sigues: s }));
        assert!(f(Some(312), false, Some(false)).contains("312 publicaciones"));
        assert!(f(Some(5), true, Some(false)).contains("PRIVADO"));
        assert!(f(Some(0), false, None).contains("0 publicaciones"));
        assert!(!f(None, false, None).contains(" 0 "));
    }

    #[test]
    fn las_versiones_de_gallery_dl_se_comparan_bien() {
        assert_eq!(version_numeros("1.32.17"), Some((1, 32, 17)));
        assert_eq!(version_numeros("v1.32.17"), Some((1, 32, 17)));
        assert_eq!(version_numeros("1.32.13-dev\n"), Some((1, 32, 13)));
        assert_eq!(version_numeros("1.33"), Some((1, 33, 0)));
        assert_eq!(version_numeros("gallery-dl"), None);
        assert_eq!(version_numeros(""), None);

        assert!(version_anterior("1.32.12", "1.32.17"));
        // 1.32.9 es ANTERIOR a 1.32.17: compararlas como texto diría lo contrario.
        assert!(version_anterior("1.32.9", "1.32.17"));
        assert!(version_anterior("1.31.10", "1.32.0"));
        assert!(!version_anterior("1.32.17", "1.32.17"));
        assert!(!version_anterior("1.33.0", "1.32.17"));
        // Una de desarrollo con el mismo número no es «anterior».
        assert!(!version_anterior("1.32.17-dev", "1.32.17"));
        assert!(!version_anterior("raro", "1.32.17"));
        // La compilación que instala el botón de actualizar es de desarrollo,
        // con fecha. Tiene que leerse como 1.33.0, no como «no se entiende».
        assert_eq!(version_numeros("1.33.0-dev:2026.10.24"), Some((1, 33, 0)));
        assert!(!version_anterior("1.33.0-dev:2026.10.24", "1.32.17"));

        // El respaldo por la redirección de la web.
        assert_eq!(
            version_de_location("https://github.com/mikf/gallery-dl/releases/tag/v1.32.17").as_deref(),
            Some("1.32.17")
        );
        assert_eq!(version_de_location("/mikf/gallery-dl/releases/tag/v1.33.0/").as_deref(), Some("1.33.0"));
        assert!(version_de_location("https://github.com/mikf/gallery-dl/releases").is_none());
        assert!(version_de_location("https://github.com/login").is_none());
    }

    /// `/home` son TODAS las suscripciones a la vez: puede encolar cientos de
    /// archivos y merece un aviso que un creador suelto no necesita.
    #[test]
    fn el_feed_de_patreon_se_distingue_de_un_creador() {
        assert!(is_patreon_home("https://www.patreon.com/home"));
        assert!(is_patreon_home("https://patreon.com/home/"));
        assert!(is_patreon_home("https://www.patreon.com/home?filter=all"));
        assert!(!is_patreon_home("https://www.patreon.com/c/Kei_Artworks/posts"));
        assert!(!is_patreon_home("https://www.patreon.com/c/home_studio"));
        assert!(!is_patreon_home("https://otro.example/home"));
    }
    /// El pase filtra por extensión y recorre subcarpetas sin seguir enlaces
    /// simbólicos ni repetir carpetas solapadas.
    #[test]
    fn el_pase_indexa_solo_imagenes_y_baja_a_las_subcarpetas() {
        let raiz = std::env::temp_dir().join(format!("td_bg_{}", std::process::id()));
        let sub = raiz.join("sub");
        let _ = std::fs::create_dir_all(&sub);
        for (d, n) in [(&raiz, "a.jpg"), (&raiz, "b.PNG"), (&raiz, "notas.txt"),
                       (&raiz, "sin_extension"), (&sub, "c.webp")] {
            let _ = std::fs::write(d.join(n), b"x");
        }
        let carpetas = vec![raiz.to_string_lossy().into_owned()];

        let rec = escanear_fondos(&carpetas, true);
        assert_eq!(rec.len(), 3, "jpg + PNG (mayúsculas) + webp de la subcarpeta");

        let plano = escanear_fondos(&carpetas, false);
        assert_eq!(plano.len(), 2, "sin recursivo, la subcarpeta no cuenta");

        // La misma carpeta dos veces no duplica: se canonicaliza antes.
        let dup = vec![carpetas[0].clone(), carpetas[0].clone()];
        assert_eq!(escanear_fondos(&dup, true).len(), 3);

        // Orden estable: el modo secuencial debe dar la misma vuelta siempre,
        // y `read_dir` no garantiza ningún orden.
        assert_eq!(rec, escanear_fondos(&carpetas, true));

        let _ = std::fs::remove_dir_all(&raiz);
    }

    #[test]
    fn el_pase_reconoce_las_extensiones_esperadas() {
        use std::path::Path;
        for n in ["a.jpg", "a.jpeg", "a.PNG", "a.WebP", "a.bmp", "a.gif"] {
            assert!(es_imagen_de_fondo(Path::new(n)), "debería valer: {n}");
        }
        for n in ["a.txt", "a.mp4", "a", "a.jpg.txt", "a.psd"] {
            assert!(!es_imagen_de_fondo(Path::new(n)), "no debería valer: {n}");
        }
    }

    /// Unos ajustes de la v1.7.0 no tienen `bg_modo`. Que serde lo rellene con
    /// `Imagen` es lo que evita escribir código de migración: el fondo fijo de
    /// quien actualice sigue funcionando igual.
    #[test]
    fn los_ajustes_viejos_conservan_su_fondo() {
        let viejo = r#"{"bg_image":"C:/fondos/uno.jpg","bg_opacity":0.39}"#;
        let s: Settings = serde_json::from_str(viejo).unwrap();
        assert_eq!(s.bg_modo, ModoFondo::Imagen);
        assert_eq!(s.bg_image, "C:/fondos/uno.jpg");
        assert!((s.bg_opacity - 0.39).abs() < 1e-6);
        // Y una instalación nueva cae en Imagen con la ruta vacía, que es
        // exactamente «sin fondo».
        assert_eq!(Settings::default().bg_modo, ModoFondo::Imagen);
        assert!(Settings::default().bg_image.is_empty());
    }
    /// El reparto de tramos es donde un error de un byte se convierte en un
    /// archivo corrupto, así que se comprueban los invariantes, no ejemplos.
    #[test]
    fn el_reparto_cubre_el_archivo_entero() {
        for (total, n) in [
            (100u64 << 20, 4u8),
            (8 << 20, 8),
            (10 << 20, 8),
            (1, 4),
            (6 * 1024 * 1024 * 1024, 8),
            (9 << 20, 3),
            (UMBRAL_TROZOS, 2),
        ] {
            let t = repartir(total, n);
            assert!(!t.is_empty(), "sin tramos para {total}");
            assert_eq!(t[0].0, 0, "no empieza en 0 ({total}, {n})");
            assert_eq!(t.last().unwrap().2, total - 1, "no acaba en total-1");
            assert!(
                t.windows(2).all(|p| p[1].0 == p[0].2 + 1),
                "hueco o solape entre tramos ({total}, {n})"
            );
            let suma: u64 = t.iter().map(|(i, _, f)| f - i + 1).sum();
            assert_eq!(suma, total, "los tramos no suman el total ({total}, {n})");
            assert!(t.len() as u64 <= n as u64, "más tramos que conexiones");
            // El cursor arranca pegado al inicio de su tramo.
            assert!(t.iter().all(|(i, c, _)| i == c));
        }
        assert!(repartir(0, 4).is_empty());
        // El tope duro manda por encima de los ajustes.
        assert!(repartir(1 << 30, 255).len() <= MAX_CONEXIONES as usize);
        // Y el tamaño mínimo de tramo también: 10 MiB no se parte en ocho.
        assert_eq!(repartir(10 << 20, 8).len(), 2);
    }

    /// Sin este fichero, cancelar un modelo de 6 GB al 90 % lo tiraría entero.
    /// Y un estado mal validado es peor: reanudaría sobre bytes equivocados.
    #[test]
    fn el_estado_de_los_tramos_va_y_vuelve() {
        let total = 100u64 << 20;
        let mut t = repartir(total, 4);
        t[1].1 += 1234; // un tramo a medias
        let texto = serializar_estado(total, &t);
        assert_eq!(parsear_estado(&texto, total), Some(t.clone()));

        // El total tiene que coincidir: si el archivo remoto cambió, el `.part`
        // que hay en disco ya no vale para nada.
        assert!(parsear_estado(&texto, total + 1).is_none());

        assert!(parsear_estado("", 1).is_none());
        assert!(parsear_estado("tdseg2\n100\n0,0,99\n", 100).is_none());
        // Cobertura incompleta, hueco, cursor fuera de su tramo y campo de más.
        assert!(parsear_estado("tdseg1\n100\n0,0,49\n", 100).is_none());
        assert!(parsear_estado("tdseg1\n100\n0,0,49\n60,60,99\n", 100).is_none());
        assert!(parsear_estado("tdseg1\n100\n0,999,49\n50,50,99\n", 100).is_none());
        assert!(parsear_estado("tdseg1\n100\n0,0,49,7\n50,50,99\n", 100).is_none());
        // Y lo que sí es válido no se rechaza.
        assert!(parsear_estado("tdseg1\n100\n0,0,49\n50,50,99\n", 100).is_some());
        // `cursor == fin + 1` es el tramo TERMINADO, no un desbordamiento.
        assert!(parsear_estado("tdseg1\n100\n0,50,49\n50,100,99\n", 100).is_some());
    }

    /// El sondeo cuesta un viaje de ida y vuelta. Contra una tanda de 300
    /// miniaturas de un booru serían 300 viajes tirados, así que esta función
    /// es la que garantiza que las descargas de imágenes sigan yendo por el
    /// camino de siempre, byte por byte igual que antes.
    #[test]
    fn solo_se_sondea_lo_que_pesa() {
        for u in [
            "https://cdn.hf.co/x/model.safetensors",
            "https://a.b/pesos.gguf",
            "https://a.b/v.mp4",
            "https://a.b/p.zip",
            "https://a.b/w.ckpt",
        ] {
            assert!(vale_la_pena_trocear(u), "debería sondearse: {u}");
        }
        for u in [
            "https://booru.example/img/1234.jpg",
            "https://a.b/foto.png",
            "https://a.b/x.webp",
            "https://a.b/doc.json",
            // Sin extensión reconocible no se gasta el sondeo.
            "https://huggingface.co/org/modelo",
            "https://a.b/pagina",
        ] {
            assert!(!vale_la_pena_trocear(u), "NO debería sondearse: {u}");
        }
    }

    /// El host se comprueba en UN solo sitio, y los impostores no pasan.
    /// `huggingface.co.atacante.example` contiene la cadena «huggingface.co».
    #[test]
    fn los_impostores_de_hugging_face_no_cuelan() {
        assert!(es_huggingface("https://huggingface.co/Qwen/X"));
        assert!(es_huggingface("https://hf.co/Qwen/X"));
        assert!(es_huggingface("https://cdn-lfs.huggingface.co/a/b"));
        assert!(!es_huggingface("https://huggingface.co.atacante.example/x"));
        assert!(!es_huggingface("https://nohuggingface.co/x"));
        assert!(!es_huggingface("https://ejemplo.com/huggingface.co/x"));
    }

    /// La página de un repositorio TAMBIÉN vive en este host y es HTML.
    /// Mandarla al motor HTTP guardaría la página con nombre de modelo: un
    /// fallo peor que un error, porque parece que ha funcionado.
    #[test]
    fn solo_los_archivos_de_hugging_face_van_al_motor_http() {
        assert_eq!(
            engine_for_url("https://huggingface.co/Qwen/X/resolve/main/m.safetensors"),
            Engine::Http
        );
        assert_eq!(
            engine_for_url("https://huggingface.co/Qwen/X/blob/main/m.safetensors"),
            Engine::Http
        );
        // La página del repo no. Cae al motor externo, que dirá que no la
        // soporta, y eso al menos es verdad.
        assert_ne!(engine_for_url("https://huggingface.co/Qwen/Qwen3-32B"), Engine::Http);
        assert_ne!(engine_for_url("https://huggingface.co/collections/Qwen/qwen38"), Engine::Http);
        // El impostor no recibe trato de Hugging Face: ni se le enruta por
        // host, ni se le reescribe la URL, ni se le manda el token.
        //
        // Ojo con lo que se afirma aquí. La versión anterior de este test
        // pedía que un `.bin` suyo NO fuera al motor HTTP, y eso estaba mal:
        // un `.bin` es un archivo directo en cualquier host, y bajarlo por
        // HTTP es exactamente lo correcto. Lo que el impostor no puede hacer
        // es entrar por la puerta de Hugging Face. Por eso se prueba con una
        // ruta sin extensión, que es donde se nota la diferencia: a Hugging
        // Face se le enruta igual y a un desconocido no.
        let impostor = "https://huggingface.co.atacante.example/Qwen/X/resolve/main/config";
        assert!(!es_huggingface(impostor));
        assert!(normalizar_huggingface(impostor).is_none());
        assert_ne!(engine_for_url(impostor), Engine::Http);
        // El mismo camino en el host de verdad sí va por HTTP.
        assert_eq!(
            engine_for_url("https://huggingface.co/Qwen/X/resolve/main/config"),
            Engine::Http
        );
    }

    /// Lo que se ve en un perfil se tiene que poder descargar. gallery-dl trae
    /// apagados varios interruptores que esconden contenido EN SILENCIO —el
    /// aviso va a nivel `debug` y no llega ni a stderr—, y el criterio de qué
    /// merece la pena bajar es del usuario, no del programa.
    #[test]
    fn los_perfiles_no_esconden_nada_a_medias() {
        // X: reenvíos, citas y —el más sangrante— el tuit FIJADO, que es lo
        // primero que se ve al abrir un perfil y ni se pedía.
        for u in ["https://x.com/alguien", "https://twitter.com/alguien", "https://x.com/a/status/1"] {
            for o in [galdl_site_opts(u), galdl_opts_listado(u)] {
                for esperada in [
                    "extractor.twitter.retweets=true",
                    "extractor.twitter.quoted=true",
                    "extractor.twitter.pinned=true",
                ] {
                    assert!(o.iter().any(|a| a == esperada), "falta {esperada} en {u}");
                }
            }
        }
        // Bluesky: los reposts no están en la pestaña de medios, y activarlos
        // hace que el extractor mire el feed de posts, que es el que se ve.
        for u in ["https://bsky.app/profile/alguien.bsky.social"] {
            for o in [galdl_site_opts(u), galdl_opts_listado(u)] {
                assert!(o.iter().any(|a| a == "extractor.bluesky.reposts=true"), "{u}");
                assert!(o.iter().any(|a| a == "extractor.bluesky.quoted=true"), "{u}");
            }
        }
        // Lo que NO se activa, y no por descuido: tarjetas de enlaces externos
        // (no son obra de quien publica), tuits promocionados, y twitpic, que
        // lleva muerto desde 2017 y cuesta una petición por intento.
        let o = galdl_site_opts("https://x.com/alguien");
        for descartada in ["cards", "ads", "twitpic", "unavailable"] {
            assert!(
                !o.iter().any(|a| a.contains(descartada)),
                "no debería activarse: {descartada}"
            );
        }
        // Por host, no por subcadena.
        assert!(es_x("x.com") && es_x("twitter.com") && es_x("mobile.twitter.com"));
        assert!(!es_x("x.com.atacante.example"));
        assert!(galdl_site_opts("https://x.com.atacante.example/a").is_empty());
        assert!(galdl_site_opts("https://bsky.app.atacante.example/a").is_empty());
    }

    /// `weibo.com/7187265342/QvRHJ0FYJ` devolvía `[]` con código 0 y stderr
    /// vacío. Son REENVÍOS: las imágenes están en el post citado, y el
    /// extractor los descarta por defecto registrándolo a nivel `debug`, así
    /// que ni siquiera salía en el diagnóstico.
    #[test]
    fn weibo_pide_los_reenvios_en_las_dos_rutas() {
        for u in [
            "https://weibo.com/7187265342/QvRHJ0FYJ",
            "https://weibo.com/6260799632/R3Xgzu5B2",
            "https://m.weibo.cn/status/123",
            "https://weibo.com/u/7187265342",
        ] {
            for o in [galdl_site_opts(u), galdl_opts_listado(u)] {
                // Los tres, y en las DOS rutas: si un interruptor se pone solo
                // en una, el perfil se lista bien y luego se descarga vacío.
                for esperada in [
                    "extractor.weibo.retweets=original",
                    "extractor.weibo.likes=true",
                    "extractor.weibo.movies=true",
                ] {
                    assert!(o.iter().any(|a| a == esperada), "falta {esperada} en {u}");
                }
                // Cada opción va precedida de su `-o`.
                assert_eq!(o.iter().filter(|a| *a == "-o").count(), 3, "{u}");
            }
        }
        // Por host, no por subcadena: `passport.weibo.com` es el envoltorio de
        // visitante, no un post, y `weibo.com.atacante.example` no es Weibo.
        assert!(!es_weibo("weibo.com.atacante.example"));
        assert!(!es_weibo("noweibo.com"));
        assert!(es_weibo("passport.weibo.com"));
        assert!(es_weibo("m.weibo.cn"));
        // Y no se le cuela a nadie más: X tiene los suyos, pero ninguno de
        // Weibo, e Instagram no tiene ninguno.
        assert!(!galdl_site_opts("https://x.com/alguien").iter().any(|a| a.contains("weibo")));
        // Instagram lleva `videos=merged` al listar (ver
        // `instagram_se_lista_con_videos_directos`), y nada más.
        assert_eq!(
            galdl_opts_listado("https://www.instagram.com/alguien"),
            ["-o", "extractor.instagram.videos=merged"]
        );
    }

    /// El espaciado no es el mismo para todos, y la diferencia está medida o
    /// razonada, no elegida a ojo.
    #[test]
    fn el_espaciado_va_por_sitio() {
        assert_eq!(galdl_pacing("https://www.instagram.com/alguien"), "6.0-12.0");
        // X y Patreon van por API con respuestas por lotes: pocas peticiones,
        // así que el espaciado pesa proporcionalmente más.
        for u in [
            "https://x.com/alguien",
            "https://twitter.com/alguien",
            "https://www.patreon.com/c/alguien/posts",
        ] {
            assert_eq!(galdl_pacing(u), "0.5", "{u}");
        }
        // Todo lo demás se queda como estaba.
        // Weibo también: su extractor va por API y lo único registrado aquí es
        // un 403 sin sesión, que es autenticación y no ritmo.
        assert_eq!(galdl_pacing("https://weibo.com/u/1"), "0.5");
        assert_eq!(galdl_pacing("https://m.weibo.cn/status/1"), "0.5");
        // Bilibili NO baja: su espaciado está en `run_analyze` y responde 412
        // si la paginación va demasiado seguida. Aquí ni siquiera se le
        // pregunta, pero que conste que no cae en el grupo rápido.
        assert_eq!(galdl_pacing("https://space.bilibili.com/1"), "1.5");
        for u in ["https://danbooru.donmai.us/posts", "no-soy-una-url"] {
            assert_eq!(galdl_pacing(u), "1.5", "{u}");
        }
        assert_eq!(galdl_pacing("https://weibo.com.atacante.example/u/1"), "1.5");
        // Por host, no por subcadena: un impostor no hereda el ritmo rápido.
        assert_eq!(galdl_pacing("https://x.com.atacante.example/a"), "1.5");
        assert_eq!(galdl_pacing("https://instagram.com.atacante.example/a"), "1.5");
    }

    /// Un perfil se LISTA con gallery-dl, que recibe las cookies, pero cada
    /// archivo se DESCARGA con el motor nativo, que no las recibía. Para casi
    /// todos los sitios da igual —el CDN de X es público, los de Facebook e
    /// Instagram van firmados— pero los archivos de Fanbox viven en rutas SIN
    /// firma, así que el control de acceso tiene que estar en la sesión.
    #[test]
    fn la_sesion_de_descarga_va_solo_donde_hace_falta() {
        let mut s = Settings::default();
        // Sin `cookies.txt` no hay nada que mandar, ni siquiera a Fanbox.
        assert_eq!(cookie_descarga(&s, "https://downloads.fanbox.cc/images/post/1/a.jpeg"), "");

        s.cookies_file = "no-existe-este-archivo.txt".into();
        assert_eq!(cookie_descarga(&s, "https://downloads.fanbox.cc/images/post/1/a.jpeg"), "");

        // Y a los CDN que no la necesitan no se les manda NUNCA, haya archivo
        // o no. Mandar la sesión a quien no la pidió es el fallo que ya rompió
        // YouTube en la v1.6.0 y los boorus en la v1.7.0.
        for u in [
            "https://pbs.twimg.com/media/abc?format=jpg",
            "https://cdn.bsky.app/img/feed_fullsize/abc.jpg",
            "https://scontent.cdninstagram.com/v/abc.jpg",
            "https://i.pximg.net/img-original/abc.png",
            "https://c10.patreonusercontent.com/4/patreon-media/p/post/1/a.png",
            // Y un impostor que contiene el dominio bueno.
            "https://fanbox.cc.atacante.example/images/post/1/a.jpeg",
        ] {
            assert_eq!(cookie_descarga(&s, u), "", "no debería llevar sesión: {u}");
        }
    }

    /// El desplegable «En chino…» produce URLs de búsqueda, así que es de
    /// esperar que alguien las pegue en Perfil. gallery-dl solo diría
    /// «Unsupported URL»: cierto, pero sin nada que hacer con ello.
    #[test]
    fn una_busqueda_china_no_se_confunde_con_un_perfil() {
        for u in [
            "https://s.weibo.com/weibo?q=%23远坂凛%23",
            "https://search.bilibili.com/all?keyword=远坂凛",
            "https://weibo.com/search?q=algo",
        ] {
            assert!(es_busqueda_china(u), "es una búsqueda: {u}");
        }
        // Un PERFIL sí se lista, y no debe caer en esta rama.
        for u in [
            "https://weibo.com/u/5366453585",
            "https://weibo.com/n/DarkAnglicanQpQ",
            "https://space.bilibili.com/12345",
            "https://www.bilibili.com/video/BV1xx411c7mD",
            "https://x.com/alguien",
        ] {
            assert!(!es_busqueda_china(u), "no es una búsqueda: {u}");
        }
        // Por host, como todo lo demás.
        assert!(!es_busqueda_china("https://s.weibo.com.atacante.example/weibo?q=1"));
    }

    /// Fuente: danbooru.donmai.us/wiki_pages/help:api. Danbooru pide por escrito que los clientes NO imiten
    /// navegadores; hasta la v1.8.5 se le mandaba un User-Agent de Chrome.
    #[test]
    fn a_quien_pide_identificacion_se_le_dice_el_nombre() {
        let anon = ua_identificado("");
        assert!(anon.starts_with("TodoDownloader/"), "{anon}");
        assert!(anon.contains(env!("CARGO_PKG_VERSION")), "{anon}");
        assert!(anon.contains("github.com/AcidClawX41"), "{anon}");
        // Lo que NO puede parecer, bajo ningún concepto, es un navegador.
        for palabra in ["Mozilla", "Chrome", "Firefox", "Safari", "AppleWebKit", "Gecko"] {
            assert!(!anon.contains(palabra), "{anon} contiene «{palabra}»");
        }

        // Con usuario, va dentro: es lo más parecido al `user #id` que piden,
        // y es lo que permite avisar a alguien antes de banearlo.
        let con = ua_identificado("eric");
        assert!(con.contains("user eric"), "{con}");
        // Espacios sobrantes no crean un «(user )» vacío.
        assert_eq!(ua_identificado("   "), anon);
    }

    /// Un secreto que se imprime deja de serlo, y `{:?}` se cuela en cualquier
    /// mensaje de error sin que nadie lo decida.
    #[test]
    fn una_clave_de_api_no_se_imprime_nunca() {
        let c = BooruCred { user: "eric".into(), key: "SECRETO123".into() };
        let d = format!("{c:?}");
        assert!(!d.contains("SECRETO123"), "la clave se ha escapado: {d}");
        assert!(d.contains("eric"), "el usuario sí puede verse: {d}");
        assert!(d.contains("oculta"), "{d}");
        // Una vacía se distingue de una puesta, sin decir cuál es.
        let v = BooruCred { user: "eric".into(), key: String::new() };
        assert!(format!("{v:?}").contains("vacía"));

        assert!(c.completo());
        assert!(!v.completo());
        assert!(!BooruCred { user: "  ".into(), key: "K".into() }.completo());
    }

    /// `-v` vuelca las cabeceras ENTERAS, y ahí van la cookie de sesión y la
    /// autorización básica —que es usuario y clave en base64—. Un registro
    /// hecho para pegarse en un informe de fallo no puede llevarlas.
    #[test]
    fn el_registro_detallado_no_lleva_secretos() {
        // La versión de dentro es parte del EJEMPLO, no un dato: lo que se
        // prueba es que la línea del User-Agent sobreviva a la redacción.
        let crudo = "\
GET /posts.json HTTP/1.1
User-Agent: TodoDownloader/1.8.5
Cookie: cf_clearance=SECRETO_UNO; user_id=42
Authorization: Basic ZXJpYzpTRUNSRVRPX0RPUw==
api_key=SECRETO_TRES
[urllib3][debug] https://danbooru.donmai.us:443 \"GET /posts.json?api_key=SECRETO_CINCO\"
< HTTP/1.1 200 OK
Set-Cookie: sesion=SECRETO_CUATRO; Path=/";
        let r = redactar_verbose(crudo);
        for secreto in [
            "SECRETO_UNO",
            "ZXJpYzpTRUNSRVRPX0RPUw",
            "SECRETO_TRES",
            "SECRETO_CUATRO",
            "SECRETO_CINCO",
            "user_id=42",
        ] {
            assert!(!r.contains(secreto), "se ha escapado «{secreto}»:\n{r}");
        }
        // Lo que SÍ tiene que sobrevivir: saber que iban, y todo lo demás.
        assert!(r.contains("Cookie: <redactado>"), "{r}");
        assert!(r.contains("Authorization: <redactado>"), "{r}");
        // Sin forma de cabecera no se salva nada: `api_key=X` no tiene dos
        // puntos, y cortar por ahí dejaba el secreto dentro del «nombre».
        assert!(r.contains("<línea redactada>"), "{r}");
        assert!(r.contains("GET /posts.json"), "{r}");
        assert!(r.contains("200 OK"), "{r}");
        assert!(r.contains("TodoDownloader/1.8.5"), "el nuestro es público: {r}");

        // Un volcado largo se recorta por el FINAL, que es donde está el fallo.
        let largo: String = (0..200).map(|i| format!("linea {i}\n")).collect();
        let r = redactar_verbose(&largo);
        assert!(r.lines().count() <= 60, "{}", r.lines().count());
        assert!(r.contains("linea 199"), "se queda el final, no el principio");
        assert!(!r.contains("linea 0\n"), "el principio se descarta");
    }

    /// El registro con `-v` lo dejó por escrito: `filter[campaign_id]=` vacío
    /// y `400 Bad Request`. gallery-dl saca ese identificador de la URL de la
    /// miniatura de la colección y solo de ahí; cuando no está, se rinde.
    #[test]
    fn una_coleccion_de_patreon_se_pide_por_la_via_del_creador() {
        assert_eq!(
            patreon_coleccion_id("https://www.patreon.com/collection/1696097?view=expanded"),
            Some("1696097".into())
        );
        assert_eq!(patreon_coleccion_id("https://patreon.com/collection/123"), Some("123".into()));
        assert_eq!(patreon_coleccion_id("https://www.patreon.com/c/SeibaArts"), None);
        // Nunca por subcadena del host.
        assert_eq!(patreon_coleccion_id("https://patreon.com.falso.example/collection/9"), None);

        // La campaña, por la relación del JSON:API — donde le toca estar.
        let j = r#"{"data":{"relationships":{"campaign":{"data":{"id":"98765"}}}}}"#;
        assert_eq!(patreon_campaign_de_json(j), Some("98765".into()));
        // O por la miniatura, que es la única vía que usa gallery-dl.
        let j = r#"{"data":{"attributes":{"thumbnail":{"url":
            "https://c10.patreonusercontent.com/4/patreon-media/campaign/4242/x.jpg"}}}}"#;
        assert_eq!(patreon_campaign_de_json(j), Some("4242".into()));
        // Sin ninguna de las dos se rinde: inventarse un número daría un 400
        // igual, pero sin saber por qué.
        assert_eq!(patreon_campaign_de_json(r#"{"data":{"attributes":{}}}"#), None);
        assert_eq!(patreon_campaign_de_json("no soy json"), None);

        // Y la URL resultante, que es la que sí lleva `filter[campaign_id]`.
        let u = patreon_url_por_creador("98765", "1696097");
        assert_eq!(u, "https://www.patreon.com/id:98765?filters[collection_id]=1696097");
        // `id:` es lo que hace que el extractor de creadores no tenga que
        // deducir nada, y `filters[...]` lo que convierte en filtro de la API.
        assert!(u.contains("/id:"), "{u}");
        assert!(u.contains("filters[collection_id]"), "{u}");
    }

    /// Un `.safetensors` de 300 MB no se parece a un vídeo, pero sin estar en
    /// la lista caía al cajón de sastre de `engine_for_url` —yt-dlp— y se
    /// guardaba como `.mp4`. Es el mismo fallo que tuvieron las imágenes de X.
    #[test]
    fn los_modelos_de_ia_no_son_video() {
        let u = "https://huggingface.co/org/modelo/resolve/main/model.safetensors";
        assert_eq!(url_extension(u).as_deref(), Some("safetensors"));
        assert!(is_direct_media(u));
        assert_eq!(engine_for_url(u), Engine::Http);

        for e in ["gguf", "ckpt", "pt", "pth", "bin", "onnx"] {
            let u = format!("https://ejemplo.com/pesos.{e}");
            assert!(is_direct_media(&u), "debería ser archivo directo: {u}");
        }
    }

    /// Hugging Face enruta por HOST, no por extensión: una URL de `/blob/`
    /// acaba en el nombre del archivo pero es una PÁGINA, y una de `/resolve/`
    /// de un repo sin extensión tampoco es un vídeo.
    #[test]
    fn hugging_face_se_normaliza_y_se_enruta() {
        // Lo que se copia del navegador es /blob/, que es la página.
        assert_eq!(
            normalizar_huggingface("https://huggingface.co/org/m/blob/main/a.safetensors")
                .as_deref(),
            Some("https://huggingface.co/org/m/resolve/main/a.safetensors")
        );
        // Ya descargable: no se toca.
        assert!(normalizar_huggingface("https://huggingface.co/org/m/resolve/main/a.bin").is_none());
        // El dominio corto también cuenta.
        assert!(normalizar_huggingface("https://hf.co/org/m/blob/main/a.bin").is_some());
        // Y los impostores no.
        assert!(normalizar_huggingface("https://huggingface.co.atacante.example/x/blob/y").is_none());
        assert!(normalizar_huggingface("https://ejemplo.com/org/m/blob/main/a.bin").is_none());

        // Enrutado: un ARCHIVO va al motor HTTP aunque su ruta no acabe en una
        // extensión conocida. La página del repositorio NO, que es HTML; de eso
        // se ocupa `solo_los_archivos_de_hugging_face_van_al_motor_http`.
        assert_eq!(engine_for_url("https://hf.co/org/m/resolve/main/config"), Engine::Http);
        // El impostor sigue sin colar.
        assert_ne!(
            engine_for_url("https://huggingface.co.atacante.example/x"),
            Engine::Http
        );
    }
    #[test]
    fn threads_se_reconoce_por_el_host() {
        assert!(is_threads("https://www.threads.com/@alguien"));
        assert!(is_threads("https://threads.net/@alguien/post/ABC"));
        assert!(is_threads("HTTPS://WWW.THREADS.COM/@Alguien"));
        // Impostores y falsos positivos por subcadena
        assert!(!is_threads("https://nsthreads.com/@alguien"));
        assert!(!is_threads("https://threads.com.atacante.example/@x"));
        assert!(!is_threads("https://ejemplo.com/threads.com/@x"));
        assert!(!is_threads("https://www.instagram.com/alguien"));
    }

    #[test]
    fn host_matches_rechaza_dominios_impostores() {
        assert!(host_matches("weibo.com", "weibo.com"));
        assert!(host_matches("passport.weibo.com", "weibo.com"));
        assert!(host_matches("m.weibo.cn", "weibo.cn"));
        // Lo que la comprobación por subcadena dejaba pasar
        assert!(!host_matches("weibo.com.atacante.net", "weibo.com"));
        assert!(!host_matches("notweibo.com", "weibo.com"));
        assert!(!host_matches("weibo.company", "weibo.com"));
        assert!(!host_matches("pixeldrain.com.evil.net", "pixeldrain.com"));
    }

    #[test]
    fn youtube_no_recibe_cookies_de_entrada() {
        // Regresión de yt-dlp#16569: con cookies de cuenta, YouTube exige un
        // PO Token y descarta todos los formatos.
        assert!(!needs_cookies_upfront("https://www.youtube.com/watch?v=95wP2VKGEXE"));
        assert!(!needs_cookies_upfront("https://youtu.be/95wP2VKGEXE"));
        // Tampoco los sitios que funcionan bien sin sesión
        assert!(!needs_cookies_upfront("https://www.tiktok.com/@user/video/123"));
        assert!(!needs_cookies_upfront("https://www.bilibili.com/video/BV1xx411c7mD"));
    }

    #[test]
    fn instagram_y_redes_si_reciben_cookies_de_entrada() {
        assert!(needs_cookies_upfront("https://www.instagram.com/p/Cxyz/"));
        assert!(needs_cookies_upfront("https://instagram.com/usuario"));
        assert!(needs_cookies_upfront("https://weibo.com/u/1234567"));
        assert!(needs_cookies_upfront("https://m.weibo.cn/status/123"));
        assert!(needs_cookies_upfront("https://x.com/user/status/1"));
        // Un dominio que solo *contiene* el nombre no cuenta
        assert!(!needs_cookies_upfront("https://instagram.com.atacante.net/p/1"));
    }

    #[test]
    fn errores_de_autenticacion_se_distinguen_de_los_de_formato() {
        assert!(needs_auth_error("ERROR: [youtube] abc: Sign in to confirm you're not a bot"));
        assert!(needs_auth_error("ERROR: Private video. Sign in if you've been granted access"));
        assert!(needs_auth_error("ERROR: unable to download: HTTP Error 401: Unauthorized"));
        assert!(needs_auth_error("ERROR: This video is age-restricted"));

        // El error que provocaba el bug NO es de autenticación: si lo fuera,
        // reintentaríamos con cookies y volveríamos a caer en la misma trampa.
        assert!(!needs_auth_error(
            "ERROR: [youtube] abc: Requested format is not available. Use --list-formats"
        ));
        assert!(!needs_auth_error("ERROR: Unsupported URL: https://passport.weibo.com/"));
    }

    #[test]
    fn is_cookie_error_no_confunde_formato_con_cookies() {
        assert!(is_cookie_error("Failed to decrypt with DPAPI"));
        assert!(is_cookie_error("could not copy the cookie database"));
        // El fallo fatal de gallery-dl con Chrome abierto en Windows: también
        // lo detecta el listado de la rejilla, que ahora reintenta sin cookies.
        assert!(is_cookie_error(
            "[gallery-dl][error] PermissionError: [Errno 13] Permission denied: \
             'C:\\Users\\x\\AppData\\Local\\Google\\Chrome\\User Data\\Default\\Network\\Cookies'"
        ));
        assert!(!is_cookie_error("ERROR: Requested format is not available"));
        assert!(!is_cookie_error("ERROR: HTTP Error 403: Forbidden"));
    }

    #[test]
    fn sin_ffmpeg_nunca_se_piden_flujos_separados() {
        // Pedir bv*+ba sin fusionador aborta con OSError [Errno 2]
        let sin = Calidad::default().args(false, false, false)[1].clone();
        assert!(!sin.contains('+'), "selector sin ffmpeg no debe fusionar: {sin}");
        assert_eq!(sin, "b");
        // Con ffmpeg sí, que es como se pasa de 720p en YouTube
        assert_eq!(Calidad::default().args(true, false, false)[1], "bv*+ba/b");
    }

    /// El orden por defecto de yt-dlp es `res, fps, hdr, vcodec, …, br`: el
    /// códec pesa más que el bitrate y prefiere AV1, el encode más pequeño.
    /// Este orden mete `tbr` donde iba `vcodec`, sin tocar `res` ni `fps`.
    /// El caso real: un post suelto de Douyin moría con «Fresh cookies … are
    /// needed» sin llegar a reintentar, teniendo cookies configuradas.
    #[test]
    fn douyin_lleva_cookies_desde_el_primer_intento() {
        assert!(needs_cookies_upfront("https://www.douyin.com/video/7395513031184190772"));
        assert!(needs_cookies_upfront("https://www.douyin.com/note/123"));
        // Y no se le pegan a quien no las necesita
        assert!(!needs_cookies_upfront("https://www.youtube.com/watch?v=abc"));
        assert!(!needs_cookies_upfront("https://www.tiktok.com/@u/video/1"));
    }

    #[test]
    fn la_sesion_caducada_de_douyin_pide_reintento_con_cookies() {
        assert!(needs_auth_error(
            "ERROR: [Douyin] 7395513031184190772: Fresh cookies (not necessarily logged in) are needed"
        ));
    }

    #[test]
    fn el_orden_por_bitrate_no_sacrifica_resolucion_ni_fps() {
        let orden = Calidad::default().args(true, true, false)[3].clone();
        let campos: Vec<&str> = orden.split(',').collect();
        assert_eq!(campos[0], "res", "la resolución tiene que decidir primero");
        assert_eq!(campos[1], "fps");
        assert!(!campos.contains(&"vcodec"), "el códec no debe desempatar antes que el bitrate");
        assert_eq!(campos.last(), Some(&"tbr"));
    }

    #[test]
    fn el_ffmpeg_del_path_no_genera_una_ubicacion_vacia() {
        // Caso de Linux y macOS: la detección devuelve la palabra a secas.
        // Pasar `--ffmpeg-location ""` impedía fusionar vídeo y audio.
        assert_eq!(ffmpeg_location_arg("ffmpeg"), None);
        assert_eq!(ffmpeg_location_arg("ffmpeg.exe"), None);
        assert_eq!(ffmpeg_location_arg(""), None);
    }

    #[test]
    fn el_ffmpeg_integrado_si_aporta_su_directorio() {
        assert_eq!(
            ffmpeg_location_arg("/home/eric/.local/share/td/bin/ffmpeg").as_deref(),
            Some("/home/eric/.local/share/td/bin")
        );
        assert_eq!(ffmpeg_location_arg("/usr/bin/ffmpeg").as_deref(), Some("/usr/bin"));
    }

    #[test]
    fn el_muro_de_fotos_solo_se_propone_para_perfiles_de_weibo() {
        assert_eq!(
            weibo_album_url("https://weibo.com/u/2304291523?tabtype=feed").as_deref(),
            Some("https://weibo.com/u/2304291523?tabtype=album")
        );
        assert_eq!(
            weibo_album_url("https://weibo.com/u/2304291523").as_deref(),
            Some("https://weibo.com/u/2304291523?tabtype=album")
        );
        // Ya se probó el álbum: no se reintenta en bucle
        assert_eq!(weibo_album_url("https://weibo.com/u/123?tabtype=album"), None);
        // Y la vuelta atrás solo aplica desde el álbum, nunca al revés
        assert_eq!(
            weibo_feed_url("https://weibo.com/u/123?tabtype=album").as_deref(),
            Some("https://weibo.com/u/123?tabtype=feed")
        );
        assert_eq!(weibo_feed_url("https://weibo.com/u/123?tabtype=feed"), None);
        assert_eq!(weibo_feed_url("https://www.instagram.com/alguien/"), None);
        // No es un perfil
        assert_eq!(weibo_album_url("https://weibo.com/tv/show/1034:53278"), None);
        // Otros sitios
        assert_eq!(weibo_album_url("https://www.instagram.com/alguien/"), None);
        // Dominio impostor
        assert_eq!(weibo_album_url("https://weibo.com.atacante.net/u/1"), None);
    }

    #[test]
    fn author_from_url_agrupa_perfiles() {
        // El caso que dejaba todo suelto en la raíz
        assert_eq!(author_from_url("https://www.instagram.com/fate_stay_art/posts/"), "fate_stay_art");
        assert_eq!(author_from_url("https://instagram.com/fate_stay_art"), "fate_stay_art");
        assert_eq!(author_from_url("https://www.tiktok.com/@usuario/video/123"), "usuario");
        assert_eq!(author_from_url("https://x.com/alguien/status/1"), "alguien");
        assert_eq!(author_from_url("https://weibo.com/u/1234567"), "weibo_1234567");
        assert_eq!(author_from_url("https://www.youtube.com/@canal/videos"), "canal");
    }

    /// Un post de Weibo lleva delante el número de su autor, como un tuit
    /// lleva el usuario: va a la misma carpeta que el perfil.
    #[test]
    fn author_from_url_reconoce_los_posts_de_weibo() {
        assert_eq!(author_from_url("https://weibo.com/7187265342/QvRHJ0FYJ"), "weibo_7187265342");
        assert_eq!(author_from_url("https://weibo.com/2803301701?tabtype=album"), "weibo_2803301701");
        assert_eq!(author_from_url("https://m.weibo.cn/profile/2803301701"), "weibo_2803301701");
        // Sin el número del autor en la URL no se inventa carpeta.
        assert_eq!(author_from_url("https://m.weibo.cn/detail/5347681787446955"), "");
        assert_eq!(author_from_url("https://m.weibo.cn/status/QvRHJ0FYJ"), "");
        assert_eq!(author_from_url("https://weibo.com/n/DarkAnglicanQpQ"), "");
        assert_eq!(author_from_url("https://s.weibo.com/weibo?q=%23tag%23"), "");
        assert_eq!(author_from_url("https://weibo.com/u/../../etc"), "");
    }

    /// La carpeta es la del autor que más fichas tiene, no la del primero: un
    /// perfil de Weibo que empieza por un reenvío no se va a otra carpeta.
    #[test]
    fn la_carpeta_de_la_rejilla_es_la_del_autor_mayoritario() {
        let a = |v: &[&str]| autor_mayoritario(v.iter().copied());
        assert_eq!(a(&["weibo_9", "weibo_1", "weibo_1", "", "weibo_1"]).as_deref(), Some("weibo_1"));
        // Empate: el primero, como antes.
        assert_eq!(a(&["ana", "luis", "luis", "ana"]).as_deref(), Some("ana"));
        assert_eq!(a(&["", "solo"]).as_deref(), Some("solo"));
        assert_eq!(a(&["", ""]), None);
        assert_eq!(a(&[]), None);
    }

    /// Lo que la rejilla guarda de un archivo capturado decide el motor y el
    /// nombre al encolarlo.
    #[test]
    fn un_archivo_capturado_lleva_la_extension_que_toca() {
        // Vídeo de Threads sin extensión en la ruta: mp4, no jpg.
        assert_eq!(
            tipo_capturado("https://scontent.cdninstagram.com/o1/v/t16/f2/m69/AQOabc?efg=x&oe=1", true),
            ("mp4".to_string(), true)
        );
        // La extensión de la URL manda cuando la hay.
        assert_eq!(
            tipo_capturado("https://scontent.cdninstagram.com/v/t51.29350-15/1_n.jpg?stp=dst-jpg", false),
            ("jpg".to_string(), false)
        );
        assert_eq!(tipo_capturado("https://e.com/v/clip.webm", false), ("webm".to_string(), true));
        // Una PÁGINA de vídeo no tiene extensión: así la resuelve yt-dlp.
        let (ext, video) = tipo_capturado("https://www.douyin.com/video/7350000000000000000", false);
        assert_eq!((ext.as_str(), video), ("", true));
        assert_eq!(engine_for_url("https://www.douyin.com/video/7350000000000000000"), Engine::YtDlp);
        // Una imagen sin extensión sigue siendo jpg.
        assert_eq!(tipo_capturado("https://cdn.example/img/abc", false), ("jpg".to_string(), false));
    }

    /// El respaldo de un enlace caducado baja solo ESE archivo donde la
    /// numeración del listado y la del reintento salen del mismo extractor.
    #[test]
    fn el_respaldo_acota_al_archivo_solo_donde_la_numeracion_encaja() {
        assert_eq!(rango_respaldo("https://www.instagram.com/p/ABC/", 3).as_deref(), Some("3"));
        assert_eq!(rango_respaldo("https://weibo.com/5366453585/Kwepv6uNc", 5).as_deref(), Some("5"));
        assert_eq!(rango_respaldo("https://m.weibo.cn/detail/4676818931548338", 1).as_deref(), Some("1"));
        // Posición desconocida: la publicación entera, como siempre.
        assert_eq!(rango_respaldo("https://weibo.com/5366453585/Kwepv6uNc", 0), None);
        // Numeración propia (Kemono, Patreon) o de otra cosa (Facebook).
        assert_eq!(rango_respaldo("https://kemono.cr/patreon/user/1/post/2", 2), None);
        assert_eq!(rango_respaldo("https://www.patreon.com/posts/x-166592250", 2), None);
        assert_eq!(rango_respaldo("https://www.facebook.com/photo/?fbid=1", 57), None);
        assert_eq!(rango_respaldo("https://weibo.com.atacante.example/1/abc", 2), None);
    }

    /// El `.mov` de un Live Photo de Weibo es un archivo directo, aunque su
    /// host cuelgue de weibo.com. El resto de Weibo sigue yendo a gallery-dl.
    #[test]
    fn el_mov_de_un_live_photo_de_weibo_lo_baja_el_motor_http() {
        let mov = "https://video.weibo.com/media/play?livephoto=https%3A%2F%2Fus.sinaimg.cn%2F0015RD.mov&Expires=1&ssig=x";
        assert!(es_medio_weibo(mov));
        assert_eq!(engine_for_url(mov), Engine::Http);
        assert_eq!(engine_for_url("https://weibo.com/7187265342/QvRHJ0FYJ"), Engine::GalleryDl);
        assert_eq!(engine_for_url("https://weibo.com/u/7187265342"), Engine::GalleryDl);
        assert!(!es_medio_weibo("https://video.weibo.com/show?fid=1034:5347678176083988"));
        assert!(!es_medio_weibo("https://video.weibo.com.atacante.example/media/play?x=1"));
    }

    /// El respaldo de un enlace caducado baja solo ESE archivo donde la
    /// numeración del listado y la del reintento salen del mismo extractor.
    #[test]
    fn el_respaldo_por_pagina_pide_solo_el_archivo_que_fallo() {
        assert_eq!(rango_respaldo("https://weibo.com/1669879400/Rk0q6vfib", 5).as_deref(), Some("5"));
        assert_eq!(rango_respaldo("https://m.weibo.cn/detail/5347681787446955", 2).as_deref(), Some("2"));
        assert_eq!(rango_respaldo("https://www.instagram.com/p/ABC/", 3).as_deref(), Some("3"));
        // Posición desconocida: la publicación entera, como siempre.
        assert_eq!(rango_respaldo("https://www.instagram.com/p/ABC/", 0), None);
        // Numeración propia (Kemono, Patreon) o de otra cosa (Facebook): no.
        assert_eq!(rango_respaldo("https://kemono.cr/patreon/user/1/post/2", 3), None);
        assert_eq!(rango_respaldo("https://www.patreon.com/posts/titulo-166592250", 3), None);
        assert_eq!(rango_respaldo("https://www.facebook.com/photo/?fbid=1", 57), None);
        assert_eq!(rango_respaldo("https://instagram.com.atacante.example/p/ABC/", 3), None);
    }

    #[test]
    fn author_from_url_no_inventa_carpetas() {
        // Posts sueltos: no hay perfil, no debe crearse carpeta
        assert_eq!(author_from_url("https://www.instagram.com/p/Cxyz/"), "");
        assert_eq!(author_from_url("https://www.instagram.com/reel/Cxyz/"), "");
        assert_eq!(author_from_url("https://www.instagram.com/stories/x/1"), "");
        // Vídeos de YouTube: «watch» no es un usuario
        assert_eq!(author_from_url("https://www.youtube.com/watch?v=95wP2VKGEXE"), "");
        assert_eq!(author_from_url("https://youtu.be/95wP2VKGEXE"), "");
        // Weibo sin /u/ y sitios sin concepto de perfil
        assert_eq!(author_from_url("https://weibo.com/tv/show/1034:53278"), "");
        assert_eq!(author_from_url("https://www.bilibili.com/video/BV1xx411c7mD"), "");
        assert_eq!(author_from_url("https://cdn.example.com/a/b/c.mp4"), "");
        // Ni URLs raras ni dominios impostores
        assert_eq!(author_from_url("https://instagram.com.atacante.net/victima/"), "");
        assert_eq!(author_from_url("no-es-una-url"), "");
        assert_eq!(author_from_url("https://www.instagram.com/"), "");
    }

    #[test]
    fn author_from_url_rechaza_segmentos_no_plausibles() {
        // Nada que pueda escaparse de la carpeta de destino ni reventar la ruta
        assert_eq!(author_from_url("https://instagram.com/..%2F..%2Fetc/"), "");
        assert_eq!(author_from_url("https://instagram.com/a b c/"), "");
        let largo = "x".repeat(60);
        assert_eq!(author_from_url(&format!("https://instagram.com/{largo}/")), "");
    }

    /// Un enlace pegado a mano conserva el nombre que trae; uno de CDN sin
    /// nombre sigue con su hash, y nada pierde la extensión.
    #[test]
    fn los_enlaces_pegados_conservan_su_nombre() {
        assert_eq!(
            nombre_de_url("https://images-assets.nasa.gov/image/as17-148-22727/as17-148-22727~orig.jpg").as_deref(),
            Some("as17-148-22727~orig.jpg")
        );
        assert_eq!(
            nombre_de_url("https://example.com/files/Informe%20final.pdf?dl=1#p2").as_deref(),
            Some("Informe final.pdf")
        );
        // Rutas de CDN que no son un nombre, carpetas y scripts de servidor
        assert_eq!(nombre_de_url("https://v16m.tiktokcdn.com/abc/oQx3pL0/?a=1988"), None);
        assert_eq!(nombre_de_url("https://pbs.twimg.com/media/GbX1abc?format=jpg&name=orig"), None);
        assert_eq!(nombre_de_url("https://example.com/download.php?id=7"), None);
        assert_eq!(nombre_de_url("https://example.com/.htaccess"), None);
        // Nada sale con `/` ni sin extensión, por largo que sea
        let largo = format!("https://e.com/{}.safetensors", "x".repeat(300));
        let n = nombre_de_url(&largo).unwrap();
        assert!(n.ends_with(".safetensors") && n.chars().count() <= 150, "{n}");
        assert_eq!(nombre_de_url("https://e.com/a%2Fb.jpg").as_deref(), Some("ab.jpg"));
        // Numerar como un navegador
        let ocupados = ["a.gguf", "a (2).gguf", "LEEME"];
        let libre = |n: &str| ocupados.contains(&n);
        assert_eq!(numerar("b.gguf", libre), "b.gguf");
        assert_eq!(numerar("a.gguf", libre), "a (3).gguf");
        assert_eq!(numerar("LEEME", libre), "LEEME (2)");
    }

    #[test]
    fn sanitize_neutraliza_nombres_peligrosos() {
        assert!(!sanitize("../../etc/passwd", 60).contains('/'));
        assert!(!sanitize("a\\b:c*d?e", 60).contains('\\'));
        assert_eq!(sanitize("CON", 60), "_CON");
        assert_eq!(sanitize("nul.txt", 60), "_nul.txt");
        assert_eq!(sanitize("   ", 60), "video");
        assert_eq!(sanitize("nombre.", 60), "nombre");
    }

    /// Pausa tiene que matar también a los NIETOS. gallery-dl de PyInstaller es
    /// un cargador que lanza a Python como hijo: si solo muere el cargador, el
    /// nieto sigue descargando el perfil entero y con la tubería de stdout
    /// abierta, así que la fila se queda en «Descargando» para siempre.
    #[cfg(unix)]
    #[test]
    fn kill_tree_mata_tambien_a_los_nietos() {
        use tokio::io::AsyncReadExt;
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let mut cmd = tokio::process::Command::new("sh");
            // El `sleep` en segundo plano es el nieto: hereda la tubería.
            cmd.args(["-c", "sleep 30 & wait"])
                .stdout(std::process::Stdio::piped())
                .process_group(0);
            let mut hijo = cmd.spawn().unwrap();
            let mut salida = hijo.stdout.take().unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            kill_tree(&mut hijo).await;
            let _ = hijo.wait().await;
            // La tubería solo se cierra cuando muere TODO el grupo.
            let mut resto = Vec::new();
            let cerrada = tokio::time::timeout(Duration::from_secs(5), salida.read_to_end(&mut resto)).await;
            assert!(cerrada.is_ok(), "el nieto sigue vivo: kill_tree no ha matado al grupo de procesos");
        });
    }
}
