//! Sistema de idiomas de Todo Downloader — By Eric V. Gramunt
//!
//! Para añadir un idioma nuevo:
//!   1. Añade una variante al enum `Lang` y su entrada en `Lang::ALL` / `label()`.
//!   2. Añade la columna correspondiente en cada `entry!` de la tabla `t()`.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU8, Ordering};

/// Idioma actual de la interfaz, accesible desde cualquier parte.
///
/// POR QUÉ UN GLOBAL: los mensajes de error se generan dentro de tareas
/// asíncronas —el motor de MEGA, el de V2PH, los resolutores de hosters— que
/// no reciben ni deben recibir un puntero a los ajustes. La alternativa era
/// arrastrar un parámetro `Lang` por una docena de firmas que no tienen nada
/// que ver con la interfaz, o dejar los mensajes en un solo idioma. Esto
/// último es lo que había, y es un fallo: un usuario con la aplicación en
/// inglés recibía instrucciones en castellano.
///
/// La aplicación tiene un único idioma a la vez, así que un valor global es
/// una representación fiel de la realidad, no un atajo.
static IDIOMA: AtomicU8 = AtomicU8::new(0);

/// Fija el idioma que usarán los mensajes generados fuera de la interfaz.
pub fn set_lang(l: Lang) {
    IDIOMA.store(match l { Lang::Es => 0, Lang::En => 1 }, Ordering::Relaxed);
}

/// Idioma actual, para código que no tiene acceso a los ajustes.
pub fn lang() -> Lang {
    if IDIOMA.load(Ordering::Relaxed) == 1 { Lang::En } else { Lang::Es }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[derive(Default)]
pub enum Lang {
    #[default]
    Es,
    En,
}


impl Lang {
    pub const ALL: [Lang; 2] = [Lang::Es, Lang::En];

    /// Nombre mostrado en el selector
    pub fn label(self) -> &'static str {
        match self {
            Lang::Es => "Español",
            Lang::En => "English",
        }
    }

    /// Detecta el idioma del sistema; por defecto español
    pub fn detect() -> Self {
        // Unix / entornos con LANG definido
        let raw = std::env::var("LANG")
            .or_else(|_| std::env::var("LC_ALL"))
            .or_else(|_| std::env::var("LANGUAGE"))
            .unwrap_or_default()
            .to_ascii_lowercase();
        if raw.starts_with("en") {
            return Lang::En;
        }
        if raw.starts_with("es") {
            return Lang::Es;
        }

        // Windows: preguntar al sistema por el idioma de la UI
        #[cfg(windows)]
        {
            // CREATE_NO_WINDOW: la aplicación es `windows_subsystem = "windows"`
            // y no tiene consola, así que sin este flag Windows le regala una
            // ventana nueva al proceso hijo. Se veía parpadear en el PRIMER
            // arranque, que es el único momento en que se detecta el idioma.
            use std::os::windows::process::CommandExt;
            let mut ps = std::process::Command::new("powershell");
            ps.args(["-NoProfile", "-Command", "(Get-Culture).TwoLetterISOLanguageName"])
                .creation_flags(0x0800_0000);
            if let Ok(out) = ps.output() {
                let code = String::from_utf8_lossy(&out.stdout).trim().to_ascii_lowercase();
                if code == "es" {
                    return Lang::Es;
                }
                if !code.is_empty() {
                    // Cualquier otro idioma → inglés, que es más universal
                    return Lang::En;
                }
            }
        }

        Lang::default()
    }
}

/// Traduce una clave. Si la clave no existe, devuelve la propia clave (fallo visible pero no fatal).
pub fn t(lang: Lang, key: &'static str) -> &'static str {
    macro_rules! entry {
        ($es:expr, $en:expr) => {
            match lang {
                Lang::Es => $es,
                Lang::En => $en,
            }
        };
    }

    match key {
        // ---------- Navegación ----------
        "nav.downloads" => entry!("Descargas", "Downloads"),
        "nav.profile" => entry!("Perfil", "Profile"),
        "nav.completed" => entry!("Completadas", "Completed"),
        "nav.errors" => entry!("Errores", "Errors"),
        "nav.capture" => entry!("Capturar", "Capture"),
        "nav.settings" => entry!("Ajustes", "Settings"),

        // ---------- Vista Capturar ----------
        "cap.title" => entry!("Capturar desde el navegador", "Capture from the browser"),
        "cap.subtitle" => entry!(
            "Para lo que ningún extractor puede (perfiles de Douyin, Threads, contenido con sesión): el script corre en la pestaña del perfil, lee lo que la propia página recibe y te lo trae a la aplicación.",
            "For what no extractor can reach (Douyin profiles, Threads, session-gated content): the script runs in the profile tab, reads what the page itself receives, and brings it into the application."
        ),
        "cap.listening" => entry!("● Receptor escuchando en", "● Receiver listening on"),
        "cap.off" => entry!("● Receptor desactivado", "● Receiver disabled"),
        "nav.artists" => entry!("Artistas", "Artists"),
        "art.title" => entry!("Descubrir artistas", "Discover artists"),
        "art.subtitle" => entry!(
            "Escribe un personaje y te digo qué perfiles lo dibujan, ordenados por cuántas veces. De ahí, a la cola o a la pestaña Perfil.",
            "Type a character and I will tell you which profiles draw them, ranked by how often. From there, to the queue or to the Profile tab."
        ),
        "art.depth" => entry!("Profundidad:", "Depth:"),
        "art.depth_note" => entry!(
            "Cuántas páginas del booru se recorren. Medido sobre Yukino: 3 páginas dan 17 artistas y 8 dan 36 — profundizar más que dobla el resultado, y lo que cuesta es tiempo. Se para sola cuando la etiqueta se agota.",
            "How many booru pages are walked. Measured on Yukino: 3 pages give 17 artists and 8 give 36 — going deeper more than doubles the result, and what it costs is time. It stops on its own when the tag runs out."
        ),
        "art.tag" => entry!("PERSONAJE (ETIQUETA DE BOORU)", "CHARACTER (BOORU TAG)"),
        "art.en_chino" => entry!("En chino, para Weibo:", "In Chinese, for Weibo:"),
        "art.en_chino_nota" => entry!(
            "Abre la búsqueda de esa etiqueta en Weibo. Ningún extractor sabe enumerar una búsqueda de Weibo, así que esto es un atajo, no un listado: de los resultados copia el perfil que te interese y pégalo en Perfil, que eso sí se lista y se descarga.",
            "Opens that tag's search on Weibo. No extractor can enumerate a Weibo search, so this is a shortcut and not a listing: from the results, copy the profile you want and paste it into Profile, which does list and download."
        ),
        "art.cn_serie" => entry!("la serie", "the series"),
        "art.samples_cn" => entry!("En chino…", "In Chinese…"),
        "art.samples_cn_note" => entry!(
            "Los mismos personajes escritos como se buscan en China. Al pulsarlos se abre la búsqueda en Weibo o Bilibili: ningún extractor sabe enumerar una búsqueda de esas redes, así que esto es un atajo, no un listado. De los resultados copia el perfil que te interese y pégalo en Perfil, que eso sí se lista y se descarga.",
            "The same characters written the way they are searched for in China. Clicking one opens the search on Weibo or Bilibili: no extractor can enumerate a search on those networks, so this is a shortcut and not a listing. From the results, copy the profile you want and paste it into Profile, which does list and download."
        ),
        "art.search" => entry!("🎨  Descubrir", "🎨  Discover"),
        "art.how" => entry!(
            "No busca en X ni en Pixiv: lee el campo «source» de los posts de yande.re, que apunta al post ORIGINAL del artista. Ese índice lo mantienen miles de personas y sale gratis. Las cuentas oficiales y las tiendas caen solas al fondo, porque el orden es por cuántas veces han dibujado a ESE personaje.",
            "It does not search X or Pixiv: it reads the «source» field of yande.re posts, which points at the artist's ORIGINAL post. That index is maintained by thousands of people and costs nothing. Official accounts and stores sink to the bottom on their own, because the ranking is by how often they drew THAT character."
        ),
        "art.need_tag" => entry!("Escribe una etiqueta, o elige un ejemplo.", "Type a tag, or pick an example."),
        "art.none" => entry!(
            "Ningún post de esa etiqueta dice de dónde salió. Prueba con un personaje más popular: cuantos más posts, más fuentes atribuidas.",
            "No post with that tag says where it came from. Try a more popular character: the more posts, the more attributed sources."
        ),
        "art.to_profile" => entry!("Ver en Perfil", "Open in Profile"),
        "art.to_queue" => entry!("＋ A la cola", "＋ To queue"),
        "booru.copy_diag" => entry!("📋 Copiar diagnóstico", "📋 Copy diagnostics"),
        "booru.cf_file_wins" => entry!(
            "⚠ Tienes marcado el navegador, pero el cookies.txt tiene prioridad y es el que se manda. Si querías la sesión del navegador, vacía el archivo en Ajustes.",
            "⚠ You have the browser ticked, but the cookies.txt takes priority and is what gets sent. If you meant the browser session, clear the file in Settings."
        ),
        "booru.cf_403" => entry!(
            "Un «Cloudflare challenge (403)» aquí NO significa que falten cookies: significa que la cookie cf_clearance no vale para ESTE sitio. Va atada al dominio que la emitió y al User-Agent que la consiguió, y dura poco —del orden de media hora—. Visita en el navegador el sitio que aparece abajo, y exporta el cookies.txt justo después, con el mismo navegador cuyo User-Agent tengas puesto.",
            "A «Cloudflare challenge (403)» here does NOT mean cookies are missing: it means the cf_clearance cookie is not valid for THIS site. It is tied to the domain that issued it and to the User-Agent that earned it, and it is short-lived — around half an hour. Visit the site named below in your browser and export the cookies.txt right afterwards, from the same browser whose User-Agent you have set."
        ),
        "booru.cf_visita" => entry!("Consigue la cookie visitando:", "Get the cookie by visiting:"),
        "booru.cf_none" => entry!(
            "▸ Este sitio está detrás de Cloudflare y no se le está mandando ninguna sesión. Sin ella cada petición vuelve a empezar por la comprobación y la búsqueda suele agotar el plazo. Actívala en Ajustes → Cookies del navegador, o carga un cookies.txt.",
            "▸ This site sits behind Cloudflare and no session is being sent. Without one, every request starts over at the challenge and the search usually runs out of time. Turn it on in Settings → Browser cookies, or load a cookies.txt."
        ),
        "booru.cf_no_ua" => entry!(
            "▸ Se mandan cookies, pero NO hay User-Agent. Cloudflare ata la cookie cf_clearance al User-Agent que la obtuvo, así que sin él la sesión no vale de nada. Ajustes → «Detectar desde mi navegador».",
            "▸ Cookies are being sent, but there is NO User-Agent. Cloudflare ties the cf_clearance cookie to the User-Agent that earned it, so without it the session is worthless. Settings → «Detect from my browser»."
        ),
        "booru.cf_ok" => entry!(
            "▸ Se manda tu sesión y tu User-Agent: es lo que este sitio necesita para no plantarte la comprobación de Cloudflare en cada búsqueda.",
            "▸ Your session and your User-Agent are being sent: that is what this site needs so it does not put Cloudflare's challenge in front of every search."
        ),
        "booru.cf_viva" => entry!(
            "▸ Se manda tu sesión, tu User-Agent y una cookie cf_clearance válida para ESTE sitio.",
            "▸ Your session, your User-Agent and a valid cf_clearance cookie for THIS site are being sent."
        ),
        "booru.cf_caducada" => entry!(
            "⚠ La cookie cf_clearance de este sitio está en el archivo, pero CADUCÓ. Dura del orden de media hora: vuelve a visitar el sitio en el navegador y exporta el cookies.txt otra vez.",
            "⚠ This site's cf_clearance cookie is in the file, but it has EXPIRED. It lasts around half an hour: visit the site in your browser again and export the cookies.txt afresh."
        ),
        "booru.cf_falta" => entry!(
            "⚠ Se manda tu sesión, pero NO lleva la cookie cf_clearance de este sitio, que es la única que evita el 403. Visita el sitio en el navegador y exporta el cookies.txt justo después.",
            "⚠ Your session is being sent, but it does NOT carry this site's cf_clearance cookie, which is the only one that avoids the 403. Visit the site in your browser and export the cookies.txt right afterwards."
        ),
        "booru.cf_min" => entry!("min", "min"),
        "booru.api_ok" => entry!(
            "▸ Se usa tu clave de API de este sitio: sin topes de paginación y sin depender de ninguna cookie que caduque.",
            "▸ Your API key for this site is being used: no pagination caps and no dependency on any cookie that expires."
        ),
        "booru.api_sugerida" => entry!(
            "▸ Este sitio ofrece clave de API. Con ella desaparecen el tope de páginas, el de etiquetas por búsqueda y el desafío de Cloudflare. Es gratis y se pone una vez, en Ajustes.",
            "▸ This site offers an API key. With one, the page cap, the tags-per-search cap and Cloudflare's challenge all go away. It is free and you set it once, in Settings."
        ),
        "booru.api_generar" => entry!("Generar la clave →", "Generate the key →"),
        "set.booru_get_key" => entry!("Generar clave", "Generate key"),
        "set.booru_api_note" => entry!(
            "Danbooru, AIBooru y e621 dan una clave de API gratuita en tu perfil. No es obligatoria, pero levanta los límites del anónimo y evita el 403 de Cloudflare. Gelbooru sí la exige, y ahí el usuario es tu ID numérico, no tu nombre. Trata cada clave como una contraseña: no se muestra nunca en los diagnósticos.",
            "Danbooru, AIBooru and e621 give you a free API key on your profile page. It is not required, but it lifts the anonymous limits and avoids Cloudflare's 403. Gelbooru does require one, and there the user is your numeric ID, not your name. Treat every key like a password: it is never shown in diagnostics."
        ),
        "booru.probar" => entry!("📡 Probar la conexión", "📡 Test the connection"),
        "booru.thumb_fallos" => entry!("miniaturas no cargaron", "thumbnails did not load"),
        "booru.verbose" => entry!("🔍 Repetir con detalle", "🔍 Retry with details"),
        "booru.verbose_corriendo" => entry!("Repitiendo con detalle…", "Retrying with details…"),
        "booru.verbose_hint" => entry!(
            "Registro de gallery-dl para UNA sola entrada. Las cookies y la autorización salen redactadas: se ve QUE iban, nunca su valor. Se puede pegar en un informe de fallo tal cual.",
            "gallery-dl's log for a SINGLE entry. Cookies and authorization are redacted: you can see THAT they were sent, never their value. Safe to paste into a bug report as-is."
        ),
        "booru.failed" => entry!("LA BÚSQUEDA NO DEVOLVIÓ NADA — ESTO DIJO GALLERY-DL:", "THE SEARCH RETURNED NOTHING — THIS IS WHAT GALLERY-DL SAID:"),
        "booru.failed_help" => entry!(
            "429 o «rate limit»: el sitio te está frenando, espera un minuto. «Not Found» o etiqueta sin resultados: prueba la etiqueta en la web del booru. «more than N tags»: Danbooru y AIBooru limitan las etiquetas por búsqueda a quien no ha iniciado sesión. Timeout o error de conexión: el sitio está caído o bloqueado desde tu red.",
            "429 or «rate limit»: the site is throttling you, wait a minute. «Not Found» or a tag with no posts: try the tag on the booru's own website. «more than N tags»: Danbooru and AIBooru cap the number of tags per search for users who are not signed in. Timeout or connection error: the site is down or blocked from your network."
        ),
        "cap.enable" => entry!("Activar receptor", "Enable receiver"),
        "cap.bind_failed" => entry!("● El receptor NO ha podido abrir el puerto", "● The receiver could NOT open its port"),
        "cap.bind_help" => entry!(
            "Lo captura todo pero no llega nada: el script dirá «App no encontrada» y caerá al botón 💾 Guardar JSON. Casi siempre es otra copia de Todo Downloader abierta, que se quedó con el puerto. Cierra la otra y reinicia esta, o cambia el puerto aquí abajo y reinicia.",
            "Everything gets captured and nothing arrives: the script will say «App not found» and fall back to the 💾 Save JSON button. It is almost always another copy of Todo Downloader that took the port. Close the other one and restart this, or change the port below and restart."
        ),
        "cap.note_restart" => entry!(
            "Solo escucha en 127.0.0.1 (nunca desde la red). Cambiar el puerto requiere reiniciar la app.",
            "Listens on 127.0.0.1 only (never from the network). Changing the port requires restarting the app."
        ),
        "cap.site" => entry!("SITIO", "SITE"),
        "cap.step1" => entry!(
            "1. Abre el perfil en el navegador y pulsa F12 → pestaña «Consola».",
            "1. Open the profile in your browser and press F12 → «Console» tab."
        ),
        "cap.step2" => entry!(
            "2. Copia el script con el botón de abajo y pégalo en la consola. Pulsa Enter.",
            "2. Copy the script with the button below, paste it into the console and press Enter."
        ),
        "cap.step3" => entry!(
            "3. Espera a que termine. TikTok, Douyin y V2PH van a «Descargas»; Threads va a «Perfil», con vista previa para elegir qué bajas.",
            "3. Wait for it to finish. TikTok, Douyin and V2PH go to «Downloads»; Threads goes to «Profile», with previews so you can pick what to fetch."
        ),
        "cap.copy" => entry!("📋  Copiar script", "📋  Copy script"),
        "cap.save" => entry!("💾 Guardar como .js", "💾 Save as .js"),
        "cap.copied" => entry!(
            "Script copiado — pégalo en la consola del navegador (F12)",
            "Script copied — paste it into the browser console (F12)"
        ),
        "cap.preview" => entry!("VISTA PREVIA DEL SCRIPT", "SCRIPT PREVIEW"),
        "set.receiver" => entry!("RECEPTOR LOCAL (CAPTURA DESDE EL NAVEGADOR)", "LOCAL RECEIVER (BROWSER CAPTURE)"),
        "set.receiver_port" => entry!("Puerto (requiere reiniciar):", "Port (requires restart):"),

        // ---------- Estados ----------
        "status.queued" => entry!("En cola", "Queued"),
        "status.waiting" => entry!("Esperando", "Waiting"),
        "status.downloading" => entry!("Descargando", "Downloading"),
        "status.connecting" => entry!("conectando…", "connecting…"),
        "status.paused" => entry!("Pausado", "Paused"),
        "status.done" => entry!("Completado", "Completed"),
        "status.error" => entry!("Error", "Error"),
        "label.gallery" => entry!("(galería completa)", "(full gallery)"),

        // ---------- Tarjetas de estadísticas ----------
        "stat.total" => entry!("EN TOTAL", "TOTAL"),
        "stat.active" => entry!("ACTIVAS", "ACTIVE"),
        "stat.completed" => entry!("COMPLETADAS", "COMPLETED"),
        "stat.errors" => entry!("ERRORES", "ERRORS"),
        "stat.speed" => entry!("VELOCIDAD", "SPEED"),

        // ---------- Acciones ----------
        "btn.start_all" => entry!("▶  Iniciar todo", "▶  Start all"),
        "btn.pause_all" => entry!("⏸  Pausar todo", "⏸  Pause all"),
        "btn.add_links" => entry!("➕  Añadir enlaces", "➕  Add links"),
        "btn.import" => entry!("📂  Importar TXT/JSON", "📂  Import TXT/JSON"),
        "btn.clean_completed" => entry!("🗑  Limpiar completados", "🗑  Clear completed"),
        "btn.clear_all" => entry!("🗑  Vaciar cola", "🗑  Empty queue"),
        "btn.open_dest" => entry!("📁  Abrir carpeta destino", "📁  Open destination folder"),
        "btn.retry_all" => entry!("🔁  Reintentar todos", "🔁  Retry all"),
        "btn.search_hint" => entry!("🔍  Buscar…", "🔍  Search…"),
        "btn.paste" => entry!("📋 Pegar", "📋 Paste"),
        "btn.analyze" => entry!("🔍  Analizar perfil", "🔍  Analyze profile"),
        "btn.all" => entry!("Todos", "All"),
        "btn.none" => entry!("Ninguno", "None"),
        "btn.browse" => entry!("Examinar…", "Browse…"),
        "btn.open" => entry!("📁 Abrir", "📁 Open"),
        "btn.update_latest" => entry!("🔄 Actualizar a la última versión", "🔄 Update to latest version"),
        "btn.cancel" => entry!("Cancelar", "Cancel"),

        // ---------- Tabla ----------
        "col.file" => entry!("ARCHIVO", "FILE"),
        "col.size" => entry!("TAMAÑO", "SIZE"),
        "col.progress" => entry!("PROGRESO", "PROGRESS"),
        "col.speed" => entry!("VELOCIDAD", "SPEED"),
        "col.status" => entry!("ESTADO", "STATUS"),

        // ---------- Tooltips de fila ----------
        "tip.pause" => entry!("Pausar", "Pause"),
        "tip.start" => entry!("Iniciar", "Start"),
        "tip.open_folder" => entry!("Abrir carpeta", "Open folder"),
        "tip.retry" => entry!("Reintentar", "Retry"),
        "tip.remove" => entry!("Quitar", "Remove"),

        // ---------- Estados vacíos ----------
        "empty.done" => entry!("Aún no hay descargas completadas", "No completed downloads yet"),
        "empty.failed" => entry!("Ningún error — todo en orden", "No errors — all good"),
        "empty.queue" => entry!(
            "Arrastra un TXT/JSON exportado, analiza un perfil en la pestaña «Perfil»,\no copia URLs (TikTok, YouTube, Instagram…) — el LinkGrabber las capturará solo",
            "Drop an exported TXT/JSON, analyze a profile in the «Profile» tab,\nor copy URLs (TikTok, YouTube, Instagram…) — the LinkGrabber will catch them"
        ),

        // ---------- Ventana Añadir enlaces ----------
        "add.title" => entry!("Añadir enlaces", "Add links"),
        "add.hint" => entry!(
            "Uno por línea: vídeos de YouTube o TikTok, archivos directos, MEGA, MediaFire, Drive…, magnet: o ed2k://…",
            "One per line: YouTube or TikTok videos, direct files, MEGA, MediaFire, Drive…, magnet: or ed2k://…"
        ),
        "add.confirm" => entry!("Añadir a la cola", "Add to queue"),

        // ---------- Vista Perfil ----------
        "profile.title" => entry!("Descargar un perfil completo", "Download a full profile"),
        "profile.subtitle" => entry!(
            "Perfiles de TikTok, Weibo, Bilibili y V2PH: analiza y elige qué descargar. Instagram, X, Facebook, Pinterest y Bluesky: descarga completa con gallery-dl, y casi todos necesitan cookies. Threads: posts y perfiles enteros, aquí mismo y sin cuenta (tu sesión, solo para los perfiles que Threads esconde). Douyin: desde la pestaña Capturar.",
            "TikTok, Weibo, Bilibili and V2PH profiles: analyze and pick what to download. Instagram, X, Facebook, Pinterest and Bluesky: full download via gallery-dl, and most of them need cookies. Threads: posts and whole profiles, right here and without an account (your session, only for the profiles Threads hides). Douyin: from the Capture tab."
        ),
        "profile.url_label" => entry!("URL DEL PERFIL", "PROFILE URL"),
        "profile.want" => entry!("Quiero descargar:", "I want to download:"),
        "profile.videos" => entry!("🎬 Vídeos (del análisis)", "🎬 Videos (from analysis)"),
        "profile.images" => entry!("🖼 Imágenes (del análisis)", "🖼 Images (from analysis)"),
        "profile.cookies_inline" => entry!(
            "Usar cookies del navegador (necesario para Douyin y perfiles privados)",
            "Use browser cookies (required for Douyin and private profiles)"
        ),
        "profile.analyzing" => entry!(
            "Analizando perfil… puede tardar un poco en perfiles grandes",
            "Analyzing profile… this may take a while on large profiles"
        ),
        "profile.busqueda_china" => entry!(
            "Eso es una BÚSQUEDA, no un perfil, y ningún extractor sabe enumerar una búsqueda de Weibo ni de Bilibili. Ábrela en el navegador, mira quién publica lo que te interesa, y pega AQUÍ la dirección de ese perfil: esa sí se lista con vistas previas y se descarga.",
            "That is a SEARCH, not a profile, and no extractor can enumerate a Weibo or Bilibili search. Open it in your browser, see who posts what you want, and paste THAT profile's address here: that one does list with previews and download."
        ),
        "profile.need_url" => entry!("Pega primero la URL del perfil", "Paste the profile URL first"),
        "profile.gallery_queued" => entry!(
            "📸 Descargando el perfil entero con gallery-dl (imágenes y vídeos). Puede tardar: no hay lista previa.",
            "📸 Downloading the whole profile with gallery-dl (images and videos). It may take a while: there is no preview list."
        ),
        "profile.douyin_unsupported" => entry!(
            "❌ Douyin no permite listar perfiles: ni yt-dlp ni gallery-dl tienen extractor de perfiles. Usa el script de consola «douyin_batch_downloader.js» y luego Importar TXT/JSON.",
            "❌ Douyin profiles cannot be listed: neither yt-dlp nor gallery-dl has a profile extractor. Use the «douyin_batch_downloader.js» console script, then Import TXT/JSON."
        ),
        "profile.douyin_note" => entry!(
            "❌ Douyin: los PERFILES no se pueden analizar (no existe extractor). Vídeos sueltos sí funcionan, pero exigen cookies.txt. Para el perfil entero usa el script de consola y luego «Importar TXT/JSON».",
            "❌ Douyin: PROFILES cannot be analyzed (no extractor exists). Single videos do work, but require cookies.txt. For a whole profile use the console script, then «Import TXT/JSON»."
        ),
        "profile.patreon_home" => entry!(
            "▸ patreon.com/home es el feed de TODAS tus suscripciones activas. Puede encolar cientos de archivos de golpe, y no hay listado previo: se descarga entero. Para una sola cuenta, pega la URL de ese creador. gallery-dl salta por su cuenta los posts que tu cuenta no puede ver.",
            "▸ patreon.com/home is the feed of ALL your active subscriptions. It can queue hundreds of files at once, and there is no listing first: it downloads whole. For a single account, paste that creator's URL. gallery-dl skips posts your account cannot see on its own."
        ),
        "profile.threads_unsupported" => entry!(
            "Esa dirección de Threads no es un perfil ni un post. Te he abierto la pestaña Capturar: con su userscript, abre en el navegador lo que quieras bajar y pulsa el botón. Lo capturado vuelve a la rejilla de Perfil.",
            "That Threads address is neither a profile nor a post. I have opened the Capture tab: with its userscript, open what you want in the browser and press the button. What it captures comes back to the Profile grid."
        ),
        "profile.threads_capturador" => entry!(
            "📡 Alternativa: el capturador de Threads (userscript)",
            "📡 Alternative: the Threads capturer (userscript)"
        ),
        "threads.post_texto" => entry!(
            "Este post de Threads no tiene fotos ni vídeos: es solo texto.",
            "This Threads post has no photos or videos: it is text only."
        ),
        "threads.sin_archivos" => entry!(
            "Todavía no hay fotos ni vídeos que enseñar: el aviso de abajo dice por qué.",
            "No photos or videos to show yet: the notice below says why."
        ),
        "profile.threads_note" => entry!(
            "▸ Threads sin navegador: un post se lee entero, con sus fotos y vídeos a resolución original. Un perfil se lee ENTERO, de 15 en 15 publicaciones y sin iniciar sesión, hasta donde Threads lo enseña a visitantes. Si lo esconde (pide iniciar sesión, o es privado y lo sigues), se usa tu sesión de threads.com: «Usar cookies del navegador» o un cookies.txt en Ajustes.",
            "▸ Threads without a browser: a post is read whole, with its photos and videos at original resolution. A profile is read WHOLE, 15 posts at a time and without signing in, as far as Threads shows it to visitors. If it hides it (asks you to sign in, or it is private and you follow it), your threads.com session is used: «Use browser cookies» or a cookies.txt in Settings."
        ),
        "profile.need_galdl" => entry!(
            "Instala primero gallery-dl en Ajustes (un clic)",
            "Install gallery-dl first in Settings (one click)"
        ),
        "profile.gallery_note" => entry!(
            "ℹ Instagram, X, Facebook, Weibo y Bluesky se exploran con vista previa: analiza y elige qué bajar, con su resolución. Pinterest y similares se descargan enteros. Instagram, X y Facebook EXIGEN sesión para listar: cookies del navegador o un cookies.txt en Ajustes.\n⏳ Facebook lista MUY despacio, y no es cosa de la app: su extractor abre la página completa de CADA foto, una por una, y no sabe saltar. Llegan de 24 en 24 y se traen tres tandas solas, hasta 72; a partir de ahí, «Cargar más». Cada tanda tarda más que la anterior porque vuelve a recorrer lo ya visto, y eso cuesta igual lo pida la app o lo pidas tú. Para un perfil grande sale más a cuenta pegar la URL en Descargas y bajarlo entero.",
            "ℹ Instagram, X, Facebook, Weibo and Bluesky are browsed with previews: analyze, then pick what to download, resolution included. Pinterest and similar are downloaded whole. Instagram, X and Facebook REQUIRE a session to list: browser cookies or a cookies.txt in Settings.\n⏳ Facebook lists VERY slowly, and that is not the application: its extractor opens the full page of EVERY photo, one at a time, and cannot skip ahead. They arrive 24 at a time and three batches are fetched on their own, up to 72; after that, «Load more». Each batch takes longer than the last because it walks everything already seen, and that costs the same whether the app asks or you do. For a large profile it is quicker to paste the URL into Downloads and get the whole thing."
        ),
        "profile.need_ytdlp" => entry!(
            "Instala primero yt-dlp en Ajustes (un clic)",
            "Install yt-dlp first in Settings (one click)"
        ),

        // ---------- Ajustes ----------
        "set.title" => entry!("Ajustes", "Settings"),
        "set.folder" => entry!("CARPETA DE DESCARGA", "DOWNLOAD FOLDER"),
        "set.per_author" => entry!("Crear subcarpeta por autor", "Create a subfolder per author"),
        "set.downloads" => entry!("DESCARGAS", "DOWNLOADS"),
        "set.conexiones" => entry!("Conexiones por archivo:", "Connections per file:"),
        "set.conexiones_note" => entry!(
            "Trocea UN archivo grande entre varias conexiones, que es justo lo que no hace un navegador. Solo se aplica a archivos pesados (modelos, comprimidos, vídeo) y a servidores que demuestren admitir descarga por rangos; en cualquier otro caso se usa una sola conexión, como siempre. Pon 1 si un servidor te limita por abrir varias.",
            "Splits ONE large file across several connections \u{2014} precisely what a browser will not do. It only applies to heavy files (models, archives, video) and to servers that prove they support ranged downloads; anything else uses a single connection, as before. Set it to 1 if a server rate-limits you for opening several."
        ),
        "set.continuar" => entry!("Al abrir, seguir con lo que estaba bajando", "On opening, carry on with what was downloading"),
        "set.continuar_note" => entry!(
            "La cola y los torrents se guardan siempre. Sin marcar, lo que estaba bajando al cerrar vuelve en pausa y continúa cuando pulses Iniciar.",
            "The queue and the torrents are always saved. When off, whatever was downloading on closing comes back paused and carries on when you press Start."
        ),
        "cola.ocupada" => entry!(
            "⚠ Todo Downloader ya está abierto en otra ventana, que es la que guarda la cola. Lo que añadas en esta se perderá al cerrarla.",
            "⚠ Todo Downloader is already open in another window, which is the one saving the queue. Whatever you add in this one is lost on closing it."
        ),
        "cola.mas_nueva" => entry!(
            "⚠ La cola guardada es de una versión más nueva de Todo Downloader. Esta no la toca, y tampoco guarda la suya.",
            "⚠ The saved queue comes from a newer version of Todo Downloader. This one leaves it alone and does not save its own."
        ),
        "set.concurrency" => entry!("Descargas simultáneas:", "Simultaneous downloads:"),
        "set.prefer_br" => entry!("Priorizar bitrate sobre eficiencia de códec",
                                  "Prefer bitrate over codec efficiency"),
        "set.prefer_br_note" => entry!(
            "Misma resolución y mismos fps, pero de los formatos disponibles se coge el de más bitrate: normalmente H.264, que pesa más y lo reproduce todo. Desactivado se usan códecs modernos (AV1/VP9), con archivos bastante más pequeños.",
            "Same resolution and same fps, but of the available formats the one with the highest bitrate is taken: usually H.264, which is larger and plays everywhere. Turned off, modern codecs (AV1/VP9) are used, with considerably smaller files."),
        "set.language" => entry!("IDIOMA / LANGUAGE", "LANGUAGE / IDIOMA"),
        "set.language_label" => entry!("Idioma de la interfaz:", "Interface language:"),
        "set.linkgrabber" => entry!("LINKGRABBER (PORTAPAPELES)", "LINKGRABBER (CLIPBOARD)"),
        "set.clip_watch" => entry!(
            "Capturar automáticamente URLs copiadas (TikTok, YouTube, Instagram, X…)",
            "Automatically capture copied URLs (TikTok, YouTube, Instagram, X…)"
        ),
        "set.clip_autostart" => entry!(
            "Iniciar la descarga automáticamente al capturar",
            "Start downloading automatically when captured"
        ),
        "set.clip_any" => entry!(
            "Capturar CUALQUIER URL, no solo sitios de vídeo conocidos",
            "Capture ANY URL, not just known video sites"
        ),
        "set.cookies" => entry!("COOKIES DEL NAVEGADOR", "BROWSER COOKIES"),
        "set.cookies_use" => entry!(
            "Usar la sesión de mi navegador en yt-dlp y gallery-dl",
            "Use my browser session in yt-dlp and gallery-dl"
        ),
        "set.cookies_browser" => entry!("Navegador:", "Browser:"),
        "set.cookies_note" => entry!(
            "Usa la sesión que ya tienes iniciada en ese navegador (TikTok, Douyin, YouTube…). Necesario para Douyin, perfiles privados o contenido con restricción de edad.",
            "Uses the session already signed in on that browser (TikTok, Douyin, YouTube…). Required for Douyin, private profiles or age-restricted content."
        ),
        "set.cookies_unix" => entry!(
            "ℹ En Linux y macOS las cookies de Chromium las leen gallery-dl y yt-dlp (Linux: GNOME Keyring o KWallet; macOS: pedirá permiso del Llavero, elige «Permitir siempre»). Los motores nativos —Patreon, V2PH— las obtienen a través de ellos, acotadas al sitio que las necesita. Si un sitio sigue sin ver tu sesión, el cookies.txt de abajo es la vía segura.",
            "ℹ On Linux and macOS, Chromium cookies are read by gallery-dl and yt-dlp (Linux: GNOME Keyring or KWallet; macOS: it will ask for Keychain permission, choose «Always allow»). The native engines — Patreon, V2PH — get them through those, limited to the site that needs them. If a site still cannot see your session, the cookies.txt below is the safe route."
        ),
        "set.cookies_warn" => entry!(
            "⚠ EN WINDOWS, Chrome 127+ (y Edge/Brave/Opera) cifran sus cookies con App-Bound Encryption y ninguna herramienta externa puede leerlas. Usa Firefox, o el archivo cookies.txt de abajo. En Linux y macOS sí se pueden leer (macOS pedirá permiso del Llavero).",
            "⚠ ON WINDOWS, Chrome 127+ (and Edge/Brave/Opera) encrypt cookies with App-Bound Encryption and no external tool can read them. Use Firefox, or the cookies.txt file below. On Linux and macOS they can be read (macOS will ask for Keychain permission)."
        ),

        // ---------- Motores ----------
        "eng.ytdlp" => entry!("MOTOR YT-DLP (INTEGRADO)", "YT-DLP ENGINE (BUILT-IN)"),
        "eng.galdl" => entry!("MOTOR GALLERY-DL (IMÁGENES, INTEGRADO)", "GALLERY-DL ENGINE (IMAGES, BUILT-IN)"),
        "eng.ytdlp_downloading" => entry!(
            "Descargando yt-dlp desde GitHub Releases…",
            "Downloading yt-dlp from GitHub Releases…"
        ),
        "eng.galdl_downloading" => entry!(
            "Descargando gallery-dl desde GitHub Releases…",
            "Downloading gallery-dl from GitHub Releases…"
        ),
        "eng.ytdlp_ok" => entry!("yt-dlp: instalado ✔", "yt-dlp: installed ✔"),
        "eng.galdl_ok" => entry!("gallery-dl: instalado ✔", "gallery-dl: installed ✔"),
        "eng.ytdlp_missing" => entry!(
            "yt-dlp: no instalado — necesario para enlaces de página y CDN caducados",
            "yt-dlp: not installed — required for page links and expired CDN links"
        ),
        "eng.galdl_missing" => entry!(
            "gallery-dl: no instalado — necesario para posts de imágenes (TikTok /photo/, Douyin /note/)",
            "gallery-dl: not installed — required for image posts (TikTok /photo/, Douyin /note/)"
        ),
        "eng.install_ytdlp" => entry!(
            "⬇  Instalar yt-dlp automáticamente",
            "⬇  Install yt-dlp automatically"
        ),
        "eng.install_galdl" => entry!(
            "⬇  Instalar gallery-dl automáticamente",
            "⬇  Install gallery-dl automatically"
        ),
        "eng.ytdlp_note" => entry!(
            "Se descarga el binario oficial de github.com/yt-dlp y se guarda junto a la app. Sin Python ni pip.",
            "Downloads the official binary from github.com/yt-dlp and stores it next to the app. No Python, no pip."
        ),
        "eng.galdl_note" => entry!(
            "Se descarga el binario oficial de github.com/mikf/gallery-dl. Sin Python ni pip.",
            "Downloads the official binary from github.com/mikf/gallery-dl. No Python, no pip."
        ),

        // ---------- ffmpeg ----------
        "eng.ffmpeg" => entry!("FFMPEG (INTEGRADO)", "FFMPEG (BUILT-IN)"),
        "eng.ffmpeg_ok" => entry!("ffmpeg: instalado ✔", "ffmpeg: installed ✔"),
        "eng.ffmpeg_quality_on" => entry!(
            "▲ Máxima calidad activada: se pueden fusionar vídeo y audio separados (1080p+ en YouTube y similares).",
            "▲ Maximum quality enabled: separate video and audio streams can be merged (1080p+ on YouTube and similar)."
        ),
        "eng.ffmpeg_missing" => entry!(
            "ffmpeg: no instalado — sin él la calidad se limita a los archivos ya fusionados",
            "ffmpeg: not installed — without it quality is limited to pre-merged files"
        ),
        "eng.install_ffmpeg" => entry!(
            "⬇  Instalar ffmpeg automáticamente",
            "⬇  Install ffmpeg automatically"
        ),
        "eng.ffmpeg_downloading" => entry!(
            "Descargando y extrayendo ffmpeg (~160 MB, tarda un poco)…",
            "Downloading and extracting ffmpeg (~160 MB, takes a while)…"
        ),
        "eng.ffmpeg_note" => entry!(
            "Build oficial del equipo de yt-dlp (github.com/yt-dlp/FFmpeg-Builds). Solo se extraen ffmpeg y ffprobe.",
            "Official build by the yt-dlp team (github.com/yt-dlp/FFmpeg-Builds). Only ffmpeg and ffprobe are extracted."
        ),
        // ---------- Historial de gallery-dl ----------
        "set.history" => entry!("HISTORIAL", "HISTORY"),
        "set.history_note" => entry!(
            "gallery-dl anota lo ya descargado para que «Reintentar» continúe donde se cortó \
             en vez de empezar de cero. Vacíalo si quieres volver a bajar algo que ya tenías.",
            "gallery-dl records what it already downloaded so that “Retry” resumes where it \
             stopped instead of starting over. Clear it if you want to re-download something."
        ),
        "btn.clear_history" => entry!("🗑  Vaciar historial", "🗑  Clear history"),
        "toast.history_cleared" => entry!("Historial vaciado", "History cleared"),
        "toast.history_empty" => entry!("El historial ya estaba vacío", "History was already empty"),

        // ---------- Errores con explicación ----------
        "err.fanbox_plan" => entry!(
            "Tu sesión SÍ está entrando: lo que pasa es que esos posts exigen un plan de pago de ese creador. En Fanbox, «Following» es gratis y no abre nada; lo que da acceso es «Support». Prueba con un creador al que apoyes de verdad, o con uno que tenga posts públicos.",
            "Your session IS getting through: those posts simply require a paid plan on that creator. On Fanbox, «Following» is free and unlocks nothing; «Support» is what grants access. Try a creator you actually support, or one with public posts."
        ),
        "err.cookie_expired" => entry!(
            "Tu cookies.txt tiene la sesión de ese sitio CADUCADA. No es que falte: es que ya no vale. Vuelve a exportarlo con el sitio abierto en el navegador, o vacía el campo del archivo en Ajustes para que se use la sesión del navegador, que se relee en cada búsqueda y no envejece en disco.",
            "Your cookies.txt holds an EXPIRED session for that site. It is not missing: it is no longer valid. Export it again with the site open in your browser, or clear the file field in Settings so the browser session is used instead — that one is re-read on every search and does not go stale on disk."
        ),
        "err.instagram_galdl_viejo" => entry!(
            "Instagram cambia su API cada pocas semanas y gallery-dl la sigue (seis arreglos de Instagram entre el 12 de septiembre y el 17 de octubre de 2026). Este error es típico de un gallery-dl viejo, no de las cookies: ve a Ajustes → Motores y pulsa «Actualizar a la última versión». Si persiste con el binario de hoy, entonces sí: revisa la sesión.",
            "Instagram changes its API every few weeks and gallery-dl keeps up (six Instagram fixes between 12 September and 17 October 2026). This error is typical of an outdated gallery-dl, not of cookies: go to Settings → Engines and press «Update to latest». If it persists with today's binary, then yes: check your session."
        ),
        "err.x_sesion" => entry!(
            "X no ve una sesión válida. gallery-dl necesita la cookie «auth_token» (y «ct0») del dominio .x.com: abre x.com —no twitter.com— en el navegador elegido en Ajustes y comprueba que sigues dentro. Si usas un cookies.txt, expórtalo de nuevo con x.com abierto; las cookies antiguas de twitter.com no valen, y una sesión cerrada o caducada da exactamente este error.",
            "X does not see a valid session. gallery-dl needs the «auth_token» (and «ct0») cookie of the .x.com domain: open x.com —not twitter.com— in the browser selected in Settings and check you are still signed in. If you use a cookies.txt, export it again with x.com open; old twitter.com cookies do not count, and a signed-out or expired session gives exactly this error."
        ),
        "err.x_protegida" => entry!(
            "Esta cuenta de X es privada (tuits protegidos). Solo se puede listar con una sesión de una cuenta que la siga y haya sido aceptada; no es un fallo de la aplicación ni de la versión.",
            "This X account is private (protected Tweets). It can only be listed with the session of an account that follows it and was accepted; it is not an application or version problem."
        ),
        "err.x_bloqueada" => entry!(
            "X ha bloqueado temporalmente tu cuenta o esta cuenta te tiene bloqueado. Ábrela en el navegador: X suele pedir una verificación para desbloquearla. Espera un rato antes de volver a listar; insistir alarga el bloqueo.",
            "X has temporarily locked your account, or this account has blocked you. Open X in your browser: it usually asks for a verification to unlock it. Wait a while before listing again; insisting makes the lock longer."
        ),
        "err.x_galdl_viejo" => entry!(
            "Este error es típico de un gallery-dl desactualizado, no de las cookies: X cambia sus consultas y la clave que exige en cada petición cada pocas semanas (gallery-dl 1.32.12 arregló esa clave y la 1.32.15 detecta el salto a la página de login). Ve a Ajustes → Motores, mira tu versión y pulsa «Actualizar a la última versión».",
            "This error is typical of an outdated gallery-dl, not of cookies: X changes its queries and the key it requires on every request every few weeks (gallery-dl 1.32.12 fixed that key and 1.32.15 detects the redirect to the login page). Go to Settings → Engines, check your version and press «Update to latest»."
        ),
        "err.instagram_login" => entry!(
            "Instagram exige sesión para listar el perfil entero: activa las cookies en Ajustes \
             (Firefox, o un archivo cookies.txt) y pulsa Reintentar",
            "Instagram requires a signed-in session to list a full profile: enable cookies in \
             Settings (Firefox, or a cookies.txt file) and press Retry"
        ),

        "side.cookies_on" => entry!("cookies activas", "cookies enabled"),
        "side.cookies_off" => entry!("sin cookies", "no cookies"),
        "side.cookies_off_tip" => entry!(
            "Sin sesión del navegador solo funcionan con garantía los enlaces directos y \
             YouTube público.\n\nInstagram, Weibo, Douyin, TikTok privado, V2PH y la mayoría \
             de galerías necesitan cookies: sin ellas el sitio responde 401 o 403, o entrega \
             una versión recortada.\n\nActívalas en Ajustes → Cookies del navegador, o \
             indica un cookies.txt exportado con una extensión.",
            "Without a browser session, only direct links and public YouTube are reliable.\
             \n\nInstagram, Weibo, Douyin, private TikTok, V2PH and most galleries need \
             cookies: without them the site answers 401 or 403, or serves a cut-down \
             version.\n\nTurn them on in Settings → Browser cookies, or point to a \
             cookies.txt exported with an extension."),
        "profile.sites" => entry!("SITIOS SOPORTADOS", "SUPPORTED SITES"),
        "profile.sites_grid" => entry!(
            "▸ Con vista previa y selección, viendo resolución y tipo de cada archivo:  TikTok · Instagram · X (Twitter) · Facebook · Weibo · Bilibili · Bluesky · V2PH · Kemono · Coomer · E-Hentai",
            "▸ With preview and selection, showing each file's resolution and type:  TikTok · Instagram · X (Twitter) · Facebook · Weibo · Bilibili · Bluesky · V2PH · Kemono · Coomer · E-Hentai"),
        "profile.sites_whole" => entry!(
            "▸ Se descargan enteros, sin listado previo:  Patreon · Pinterest · Tumblr · DeviantArt · Flickr · ArtStation · boorus (Danbooru, Gelbooru, Safebooru, e621, Konachan, yande.re, rule34…)",
            "▸ Downloaded whole, with no listing first:  Patreon · Pinterest · Tumblr · DeviantArt · Flickr · ArtStation · boorus (Danbooru, Gelbooru, Safebooru, e621, Konachan, yande.re, rule34…)"),
        "profile.sites_patreon" => entry!(
            "▸ Patreon:  un creador, un post, una colección, o «patreon.com/home» para TODAS tus suscripciones a la vez. Necesita tu sesión, y solo trae lo que tu cuenta ya puede ver — los posts por encima de tu tramo se saltan. OJO: si el creador comparte su obra con un enlace a MEGA o Google Drive en vez de subirla al post, ese enlace NO se sigue; cópialo y pégalo en Descargas (MEGA tiene motor propio; Drive no está soportado).",
            "▸ Patreon:  a creator, a post, a collection, or «patreon.com/home» for ALL your subscriptions at once. It needs your session, and it only brings what your account can already see — posts above your tier are skipped. NOTE: if the creator shares their work as a MEGA or Google Drive link instead of uploading it to the post, that link is NOT followed; copy it into Downloads (MEGA has its own engine; Drive is not supported)."),
        "profile.sites_cookies" => entry!(
            "▸ Necesitan tu sesión:  Instagram, X, Facebook, Douyin y cualquier perfil privado o con restricción de edad. Actívala en Ajustes → Cookies del navegador, o carga un cookies.txt. Weibo funciona sin ella con los perfiles públicos y con ella ve lo de tu cuenta. En Threads solo hace falta para los perfiles que no enseña a visitantes, o los privados que sigues, y se usa esa misma.",
            "▸ Need your session:  Instagram, X, Facebook, Douyin and any private or age-restricted profile. Turn it on in Settings → Browser cookies, or load a cookies.txt. Weibo works without it for public profiles, and with it sees what your account sees. On Threads it is only needed for the profiles it hides from visitors, or private ones you follow, and that same one is used."),
        "profile.sites_capture" => entry!(
            "▸ Desde la pestaña Capturar:  los perfiles de Douyin, que no lista ningún extractor: se leen desde el navegador con la sesión que ya tienes abierta. Threads se lee aquí mismo, posts y perfiles enteros, y su capturador queda como alternativa; lo que trae acaba igualmente en esta rejilla. Para un post suelto de Douyin o TikTok, el capturador de posts es más rápido que analizar el perfil entero.",
            "▸ From the Capture tab:  Douyin profiles, which no extractor lists: they are read from the browser using the session you already have open. Threads is read right here, posts and whole profiles, and its capturer stays as an alternative; what it brings ends up in this same grid. For a single Douyin or TikTok post, the post capturer is quicker than analyzing the whole profile."),
        "profile.sites_no" => entry!(
            "▸ No soportado:  los servicios de streaming con DRM (Netflix, Disney+, Prime Video y similares). No es una limitación que se pueda enrutar desde aquí: el contenido va cifrado y saltárselo sería eludir una medida técnica de protección.",
            "▸ Not supported:  DRM-protected streaming services (Netflix, Disney+, Prime Video and the like). This is not something that can be routed from here: the content is encrypted, and getting around that would be circumventing a technological protection measure."),
        "profile.sites_note" => entry!(
            "Los demás sitios con vídeo —YouTube, X, Reddit, Twitch, Vimeo y otros mil— funcionan pegando el enlace directamente en Descargas.",
            "Any other video site — YouTube, X, Reddit, Twitch, Vimeo and a thousand more — works by pasting the link straight into Downloads."),
        "cap.post_title" => entry!("BOTÓN EN LA PROPIA PÁGINA (RECOMENDADO PARA THREADS)", "A BUTTON ON THE PAGE ITSELF (RECOMMENDED FOR THREADS)"),
        "cap.post_help" => entry!(
            "Se instala una vez y aparece un botón flotante: «⬇ Capturar este post» en cada publicación de Douyin y TikTok, y «⬇ Capturar este perfil» en Threads. En Threads es la mejor opción y no solo por comodidad: engancha antes de que la página pida nada, así que no se pierde lo que cargue mientras tanto, y usa GM_xmlhttpRequest, que sí alcanza a la aplicación en Chrome y Vivaldi.",
            "You install it once and a floating button appears: «⬇ Capture this post» on every Douyin and TikTok publication, and «⬇ Capture this profile» on Threads. On Threads this is the better option, and not only for convenience: it hooks in before the page requests anything, so nothing loaded meanwhile is lost, and it uses GM_xmlhttpRequest, which does reach the application on Chrome and Vivaldi."),
        "cap.post_us" => entry!("Copiar userscript", "Copy userscript"),
        "cap.post_us_save" => entry!("Guardar .user.js", "Save .user.js"),
        "cap.post_bm" => entry!("Copiar bookmarklet", "Copy bookmarklet"),
        "cap.post_us_note" => entry!(
            "USERSCRIPT — necesita Tampermonkey o Violentmonkey. Es la opción recomendada en Chrome y Vivaldi: usa GM_xmlhttpRequest, que llega a la aplicación sin tropezar con el bloqueo de red privada del navegador.",
            "USERSCRIPT — needs Tampermonkey or Violentmonkey. This is the recommended option on Chrome and Vivaldi: it uses GM_xmlhttpRequest, which reaches the application without hitting the browser's private-network block."),
        "cap.post_bm_note" => entry!(
            "BOOKMARKLET — sin instalar nada: pega el texto copiado como DIRECCIÓN de un marcador nuevo y arrástralo a la barra. Ojo: corre dentro de la página, y hay sitios (Threads) y navegadores que no la dejan hablar con la aplicación. Entonces cae al respaldo de guardar JSON.",
            "BOOKMARKLET — nothing to install: paste the copied text as the ADDRESS of a new bookmark and drag it to the bar. Careful: it runs inside the page, and some sites (Threads) and browsers will not let it reach the application. It then falls back to saving a JSON."),
        "cap.post_copied" => entry!("Copiado. Ahora pégalo donde toque.", "Copied. Now paste it where it belongs."),
        "set.post_grid" => entry!(
            "Los posts sueltos van a la rejilla de selección",
            "Single posts go to the selection grid"),
        "set.post_grid_note" => entry!(
            "Activado, capturar un post lo abre en Perfil con miniaturas y casillas para que elijas qué bajar. Desactivado, entra entero en la cola. La captura de un PERFIL completo no se ve afectada: esa siempre va a la rejilla.",
            "Turned on, capturing a post opens it in Profile with thumbnails and checkboxes so you can pick what to download. Turned off, it goes straight into the queue in full. Capturing a whole PROFILE is unaffected: that always goes to the grid."),
        "queue.no_session" => entry!(
            "⚠ Este fallo parece falta de sesión y ahora mismo no se están enviando cookies. \
             Actívalas en Ajustes → Cookies del navegador, o carga un cookies.txt, y pulsa Reintentar.",
            "⚠ This failure looks like a missing session, and no cookies are being sent right \
             now. Turn them on in Settings → Browser cookies, or load a cookies.txt, then press Retry."),
        "side.cyberdrop_active" => entry!("● cyberdrop-dl activo", "● cyberdrop-dl active"),

        "status.resolving_host" => entry!("Resolviendo…", "Resolving…"),
        "status.resolving_mega" => entry!("resolviendo MEGA", "resolving MEGA"),
        "gal.listing" => entry!("Listando publicaciones (sin descargar)…", "Listing posts (nothing downloaded)…"),
        "gal.images" => entry!("Imágenes", "Images"),
        "gal.videos" => entry!("Vídeos", "Videos"),
        "gal.select_all" => entry!("Marcar todo", "Select all"),
        "gal.select_none" => entry!("Desmarcar", "Select none"),
        "gal.queue_selected" => entry!("Añadir seleccionados a la cola", "Add selected to queue"),
        "gal.more" => entry!("Cargar más", "Load more"),
        "gal.prefetching" => entry!("trayendo más en segundo plano…", "fetching more in the background…"),
        "gal.stop" => entry!("■ Detener", "■ Stop"),
        "gal.stopped" => entry!("Exploración detenida", "Search stopped"),
        "gal.no_more" => entry!("No hay más publicaciones", "No more posts"),
        "gal.aviso" => entry!("ANTES DE DESCARGAR", "BEFORE YOU DOWNLOAD"),
        "profile.hf_note" => entry!(
            "Repositorio de Hugging Face: se listan sus archivos con el tamaño y eliges cuáles. Viene marcado el modelo completo (pesos más configuración y tokenizador), sin el README ni la licencia.",
            "Hugging Face repository: its files are listed with their size and you pick which ones. The complete model comes ticked (weights plus config and tokenizer), without the README or the licence."
        ),
        "profile.hf_coleccion" => entry!(
            "Eso es una COLECCIÓN, no un repositorio: es un índice de varios modelos. Abre el modelo que quieras y pega SU dirección.",
            "That is a COLLECTION, not a repository \u{2014} it is an index of several models. Open the model you want and paste ITS address."
        ),
        "profile.hf_espacio" => entry!(
            "Eso es un Space: una aplicación de demostración, no los pesos de un modelo.",
            "That is a Space: a demo application, not a model's weights."
        ),
        "profile.hf_otro" => entry!(
            "Esa dirección de Hugging Face no es un repositorio. Hace falta la página de un modelo o de un dataset, del estilo huggingface.co/autor/nombre.",
            "That Hugging Face address is not a repository. It needs a model or dataset page, of the form huggingface.co/owner/name."
        ),
        "queue.ehentai" => entry!(
            "La galería se lista en Perfil: pulsa Analizar para ver sus fotos y elegir cuáles bajas.",
            "The gallery is listed in Profile: press Analyze to see its photos and pick which to fetch."
        ),
        "profile.eh_note" => entry!(
            "▸ E-Hentai: se listan las fotos de la galería y eliges cuáles, sin torrent. Con tu cuenta de e-hentai.org se bajan los ORIGINALES («Usar cookies del navegador», o un cookies.txt en Ajustes si usas Chrome o Edge en Windows, que no dejan leer las suyas); sin ella, la copia que enseña la web, reducida o más comprimida. Si pegas una foto suelta, se abre su galería con esa foto marcada.",
            "▸ E-Hentai: the gallery's photos are listed and you pick which, no torrent. With your e-hentai.org account you get the ORIGINALS («Use browser cookies», or a cookies.txt in Settings if you use Chrome or Edge on Windows, which do not let theirs be read); without it, the copy the site shows, reduced or more compressed. Paste a single photo and its gallery opens with that photo ticked."
        ),
        "queue.threads" => entry!(
            "Threads se lista en Perfil: pulsa Analizar para ver sus fotos y vídeos y elegir qué bajar.",
            "Threads is listed in Profile: press Analyze to see its photos and videos and pick what to fetch."
        ),
        "queue.hf_repo" => entry!(
            "Un modelo son muchos archivos. Se ha abierto en Perfil para que elijas cuáles.",
            "A model is many files. It has been opened in Profile so you can pick which ones."
        ),
        "gal.empty_patreon_col" => entry!(
            "Tu sesión funciona: el motor terminó sin error y sin avisos, pero devolvió cero publicaciones. No son las cookies. El extractor de Patreon lee la página en HTML y busca dentro un bloque de datos que Patreon ya no sirve así, de modo que se va vacío en silencio. Las publicaciones sueltas ya no pasan por ahí —se piden a la API—, así que prueba a abrir una directamente. Si esto te ocurre en una colección o en un creador, «Repetir con detalle» enseña lo que encontró.",
            "Your session works: the engine finished with no error and no warnings, but returned zero posts. It is not the cookies. Patreon's extractor reads the page as HTML and looks for a data block Patreon no longer serves that way, so it comes back empty without saying so. Single posts no longer go through it —they are fetched from the API— so try opening one directly. If this happens on a collection or a creator, «Retry with details» shows what it found."
        ),
        "patreon.post_bloqueado" => entry!(
            "Esa publicación está por encima de tu nivel de suscripción: Patreon la reconoce pero no entrega los archivos. Con otra cuenta o subiendo de nivel aparecería aquí.",
            "That post is above your membership tier: Patreon acknowledges it but does not hand over the files. With another account, or a higher tier, it would show up here."
        ),
        "patreon.post_sin_archivos" => entry!(
            "La publicación existe y tu sesión la ve, pero no lleva ningún archivo adjunto: puede ser solo texto, o un enlace externo a MEGA o Drive que Patreon no aloja.",
            "The post exists and your session can see it, but it carries no files: it may be text only, or an external MEGA/Drive link that Patreon does not host."
        ),
        "kemono.lote_vacio" => entry!(
            "Ninguna de estas publicaciones trae archivos ni imágenes: son de solo texto. «Cargar más» trae las siguientes.",
            "None of these posts has files or images: they are text only. «Load more» fetches the next ones."
        ),
        "gal.no_soportada" => entry!(
            "gallery-dl no reconoce esta dirección (dice «Unsupported URL»): no tiene extractor para ella, y no es cosa de la sesión. Prueba con la dirección del perfil, la de una foto o la de una publicación.",
            "gallery-dl does not recognise this address (it says “Unsupported URL”): it has no extractor for it, and it is not your session. Try the address of the profile, of a photo or of a post."
        ),
        "gal.fb_grupo" => entry!(
            "Esta dirección de grupo de Facebook va por NOMBRE, y para listarlo hace falta su número (gallery-dl dice «Unsupported URL»; no es cosa de tu sesión). Un grupo pegado con su número (facebook.com/groups/123…) se lista directamente. Para este: en el navegador, abre una foto del grupo desde su pestaña «Archivos multimedia» y pega aquí su enlace. Lleva el número (…&set=g.…), y la aplicación recorre desde ella todas las fotos del grupo.",
            "This Facebook group address uses a NAME, and listing it needs its number (gallery-dl says “Unsupported URL”; it is not your session). A group pasted with its number (facebook.com/groups/123…) is listed directly. For this one: in the browser, open a photo of the group from its «Media» tab and paste its link here. It carries the number (…&set=g.…), and the app walks every photo of the group from it."
        ),
        "gal.empty" => entry!("gallery-dl no devolvió nada. Suele ser falta de sesión: comprueba que la tienes abierta en el navegador elegido en Ajustes, o usa un cookies.txt.",
                               "gallery-dl returned nothing. This is usually a missing session: check that you are logged in on the browser selected in Settings, or use a cookies.txt file."),
        "gal.reason" => entry!("Lo que dijo gallery-dl:", "What gallery-dl said:"),
        "gal.expiry_note" => entry!("Los enlaces caducan en horas: descarga pronto lo que marques",
                                    "Links expire within hours: download your selection soon"),
        "status.verifying" => entry!("verificando integridad", "verifying integrity"),
        "set.mega" => entry!("MEGA: enlaces publicos activos (nativo, sin cuenta)",
                             "MEGA: public links active (native, no account)"),
        "side.mega_active" => entry!("● MEGA activo", "● MEGA active"),

        // ---------- BitTorrent ----------
        "nav.torrents" => entry!("Torrent", "Torrent"),
        "nav.disk" => entry!("Disco", "Disk"),
        "torrent.title" => entry!("Descargas por Torrent", "Torrent downloads"),
        "torrent.subtitle" => entry!(
            "Pega un enlace magnet o un archivo .torrent. Sin anuncios, sin otro programa que instalar.",
            "Paste a magnet link or a .torrent file. No ads, no other program to install."
        ),
        "torrent.add_label" => entry!("MAGNET O ARCHIVO .TORRENT", "MAGNET OR .TORRENT FILE"),
        "torrent.pick_file" => entry!("📄 Archivo…", "📄 File…"),
        "torrent.add_btn" => entry!("➕ Añadir torrent", "➕ Add torrent"),
        "torrent.ya_estaba" => entry!("Ese torrent ya está en la lista: continúa", "That torrent is already in the list: carrying on"),
        "torrent.added" => entry!("Torrent añadido", "Torrent added"),
        "torrent.empty" => entry!("No hay torrents activos", "No active torrents"),
        "torrent.remove" => entry!("Quitar de la lista (conserva archivos)", "Remove from list (keeps files)"),
        "torrent.state_down" => entry!("Descargando", "Downloading"),
        "torrent.state_seeding" => entry!("Compartiendo", "Seeding"),
        "torrent.legal" => entry!(
            "⚠ Al descargar por torrent también compartes (subes) el contenido. Úsalo solo con material legal.",
            "⚠ Downloading via torrent also shares (uploads) the content. Use only with legal material."
        ),
        // ---------- Manejador de magnet ----------
        // ---------- Booru Browser ----------
        "nav.booru" => entry!("Booru", "Booru"),

        // ---------- Kemono / Coomer ----------
        "nav.kemono" => entry!("Kemono", "Kemono"),
        "kemono.title" => entry!("Kemono y Coomer", "Kemono and Coomer"),
        "kemono.subtitle" => entry!(
            "Busca un creador por nombre, ábrelo en Perfil con sus miniaturas y elige qué bajar. Un enlace de kemono.cr o coomer.st pegado directamente en Perfil hace lo mismo.",
            "Search a creator by name, open them in Profile with thumbnails and pick what to download. A kemono.cr or coomer.st link pasted straight into Profile does the same."
        ),
        "kemono.servicio" => entry!("Servicio:", "Service:"),
        "kemono.todos" => entry!("Todos", "All"),
        "kemono.creador" => entry!("NOMBRE DEL CREADOR", "CREATOR NAME"),
        "kemono.creador_hint" => entry!("Thebardspirit  ·  o su identificador numérico", "Thebardspirit  ·  or their numeric id"),
        "kemono.buscar" => entry!("🔍 Buscar creador", "🔍 Search creator"),
        "kemono.cargando" => entry!(
            "descargando la lista de creadores (3-6 MB, una vez por sesión)…",
            "downloading the creator list (3-6 MB, once per session)…"
        ),
        "kemono.filtros" => entry!("Al abrir, filtrar sus publicaciones:", "When opening, filter their posts:"),
        "kemono.q_hint" => entry!("texto en el título o el cuerpo", "text in the title or body"),
        "kemono.tag_hint" => entry!("etiqueta", "tag"),
        "kemono.nota" => entry!(
            "ℹ No hace falta cuenta ni cookies: la API es pública. El creador se abre en Perfil de 50 publicaciones en 50 («Cargar más» trae las siguientes), las más recientes primero. Para bajar un creador ENTERO sin elegir, pega su URL en Descargas: lo hace gallery-dl de una pasada. Los enlaces de archivo son hashes y no caducan.\n⚠ Desde junio de 2026 los servidores de ARCHIVOS ORIGINALES de Kemono y Coomer no entregan nada (avería del sitio). Mientras dure, las imágenes se guardan como vista previa JPEG de unos 533×800 con «_preview» en el nombre (se puede apagar en Ajustes) y los vídeos fallan. Al listar se comprueba y se avisa.",
            "ℹ No account or cookies needed: the API is public. The creator opens in Profile 50 posts at a time («Load more» fetches the next ones), newest first. To download a WHOLE creator without picking, paste their URL into Downloads: gallery-dl does it in one pass. File links are hashes and do not expire.\n⚠ Since June 2026 Kemono's and Coomer's ORIGINAL-FILE servers deliver nothing (a site outage). While it lasts, images are saved as a JPEG preview of about 533×800 with «_preview» in the name (can be turned off in Settings) and videos fail. Listing checks it and warns."
        ),
        "kemono.abrir" => entry!("Abrir en Perfil", "Open in Profile"),
        "kemono.error_archivo" => entry!(
            "Kemono/Coomer: el servidor de archivos originales no entregó el archivo. Desde junio de 2026 sus servidores de originales están averiados (lo documenta gallery-dl, mikf/gallery-dl#9442), y no es algo que se pueda arreglar desde aquí. Si es una imagen y tienes activada «Guardar la vista previa» en Ajustes, se guarda la versión reducida; los vídeos y los archivos comprimidos no tienen vista previa. Pulsa Reintentar más adelante: si el sitio se recupera, bajará el original.",
            "Kemono/Coomer: the original-file server did not deliver the file. Since June 2026 their original-file servers have been broken (documented by gallery-dl, mikf/gallery-dl#9442), and it is not something that can be fixed from here. If it is an image and «Save the preview» is on in Settings, the reduced version is saved; videos and archives have no preview. Press Retry later: if the site recovers, the original will download."
        ),
        "set.kemono_preview" => entry!(
            "Kemono/Coomer: si el original no llega, guardar la vista previa (JPEG reducido, con «_preview» en el nombre)",
            "Kemono/Coomer: if the original does not arrive, save the preview (reduced JPEG, with «_preview» in the name)"
        ),
        "set.kemono_preview_note" => entry!(
            "Desde junio de 2026 los servidores de archivos originales de Kemono y Coomer no entregan nada; solo responde el de miniaturas, con imágenes de unos 533×800. Con esto activado se guarda esa versión, nombrada para que no se confunda con el original. Apágalo si prefieres originales o nada. Vídeos y archivos comprimidos no tienen vista previa.",
            "Since June 2026 Kemono's and Coomer's original-file servers deliver nothing; only the thumbnail server answers, with images of about 533×800. With this on, that version is saved, named so it cannot be mistaken for the original. Turn it off if you prefer originals or nothing. Videos and archives have no preview."
        ),
        "kemono.sin_resultados" => entry!("Ningún creador con ese nombre en este sitio", "No creator by that name on this site"),
        "profile.kemono_note" => entry!(
            "ℹ Kemono/Coomer: se lista por su API pública, sin sesión, con las miniaturas del sitio. Llegan 50 publicaciones por tanda, las más recientes primero; «Cargar más» trae las siguientes. Las imágenes incrustadas en el texto de un post solo aparecen al abrir ese post suelto. Un servidor de Discord se pega en Descargas.",
            "ℹ Kemono/Coomer: listed through its public API, no session needed, with the site's own thumbnails. Posts arrive 50 at a time, newest first; «Load more» fetches the next ones. Images embedded in a post's text only appear when that single post is opened. A Discord server goes into Downloads."
        ),
        "profile.sites_kemono" => entry!(
            "▸ Kemono y Coomer:  un creador o un post, por su API pública y sin sesión, con miniaturas. La pestaña Kemono busca creadores por nombre. Un creador entero pegado en Descargas se baja de una pasada con gallery-dl.",
            "▸ Kemono and Coomer:  a creator or a post, through its public API with no session, with thumbnails. The Kemono tab searches creators by name. A whole creator pasted into Downloads is fetched in one pass by gallery-dl."),
        "booru.title" => entry!("Buscador de boorus", "Booru browser"),
        "booru.subtitle" => entry!(
            "Busca por etiquetas, revisa las miniaturas y descarga solo lo que elijas, siempre en calidad original.",
            "Search by tags, review the thumbnails and download only what you pick — always the original quality."
        ),
        "booru.tags" => entry!("ETIQUETAS (separadas por espacios)", "TAGS (space separated)"),
        "booru.search" => entry!("🔍  Buscar", "🔍  Search"),
        "booru.samples" => entry!("✨  Ejemplos…", "✨  Examples…"),
        "booru.min_width" => entry!("Ancho mínimo:", "Min width:"),
        "booru.rating" => entry!("Clasificación:", "Rating:"),
        "booru.rating_all" => entry!("Todo", "All"),
        "booru.rating_safe" => entry!("General", "General"),
        "booru.rating_sensitive" => entry!("Sensible", "Sensitive"),
        "booru.next" => entry!("Página siguiente", "Next page"),
        "booru.prev" => entry!("Página anterior", "Previous page"),
        "booru.needs_auth" => entry!(
            "⚠ Este sitio exige credenciales de API: añádelas en Ajustes → Cuentas de booru.",
            "⚠ This site requires API credentials: add them in Settings → Booru accounts."
        ),
        "set.ua" => entry!("USER-AGENT (AVANZADO)", "USER-AGENT (ADVANCED)"),
        "set.ua_clear" => entry!("Por defecto", "Default"),
        "set.ua_detect" => entry!("🔎  Detectar desde mi navegador", "🔎  Detect from my browser"),
        "set.ua_detected" => entry!("✔ User-Agent detectado y guardado", "✔ User-Agent detected and saved"),
        "set.ua_need_receiver" => entry!(
            "Activa antes «Receptor local» en esta misma pantalla: es quien lee el dato del navegador.",
            "Enable «Local receiver» above first: it is what reads the value from the browser."
        ),
        "set.ua_note" => entry!(
            "Déjalo vacío salvo que un sitio protegido por Cloudflare te rechace pese a tener un cookies.txt válido. La cookie «cf_clearance» que certifica que superaste la verificación está atada a tu IP Y a tu User-Agent: si no coincide, se descarta. El botón abre una página local en tu navegador predeterminado y lee el dato de la propia petición. Si quieres el de OTRO navegador, pega esa dirección en él.",
            "Leave empty unless a Cloudflare-protected site rejects you despite a valid cookies.txt. The «cf_clearance» cookie proving you passed the check is tied to your IP AND your User-Agent: a mismatch makes it worthless. The button opens a local page in your default browser and reads the value from the request itself. For a DIFFERENT browser, paste that address into it."
        ),
        "set.v2ph" => entry!("CUENTA DE V2PH", "V2PH ACCOUNT"),
        "set.v2ph_user" => entry!("Usuario:", "Username:"),
        "set.v2ph_pass" => entry!("Contraseña:", "Password:"),
        "set.v2ph_login" => entry!("Iniciar sesión", "Sign in"),
        "set.v2ph_logout" => entry!("Cerrar sesión", "Sign out"),
        "set.v2ph_note" => entry!(
            "V2PH solo enseña las 10 primeras fotos de un álbum a quien no ha entrado. La contraseña se envía a V2PH y NO se guarda en ningún sitio: solo se conserva la credencial de sesión que devuelve el sitio, igual que haría un navegador. Cerrar sesión la borra.",
            "V2PH only shows the first 10 photos of an album to visitors. Your password is sent to V2PH and is NOT stored anywhere: only the session credential the site returns is kept, exactly as a browser would. Signing out deletes it."
        ),
        "v2ph.ok" => entry!("Sesión de V2PH iniciada y comprobada", "Signed in to V2PH and verified"),
        "v2ph.out" => entry!("Sesión de V2PH cerrada", "Signed out of V2PH"),
        "set.red" => entry!("RED", "NETWORK"),
        "set.ipv4" => entry!("Forzar IPv4", "Force IPv4"),
        "set.ipv4_reinicio" => entry!(
            "Se aplicará del todo al reiniciar la aplicación.",
            "It will fully apply after restarting the application."
        ),
        "set.ipv4_note" => entry!(
            "Actívalo si un sitio abre en el navegador pero aquí se queda esperando sin dar ningún error. Los sitios tras Cloudflare publican IPv6, y Windows lo prueba primero: si tu red no tiene salida IPv6, la conexión se agota sin llegar a hablar con el sitio. El navegador lo disimula porque prueba las dos a la vez; gallery-dl no. Usa «Probar la conexión» en la pestaña Booru para saber si es tu caso.",
            "Turn this on if a site opens in your browser but hangs here with no error at all. Cloudflare-fronted sites publish IPv6 and Windows tries it first: with no IPv6 route on your network, the connection times out without ever reaching the site. Your browser hides it by racing both; gallery-dl does not. Use «Test the connection» in the Booru tab to find out if this is your case."
        ),
        "set.booru" => entry!("CUENTAS DE BOORU", "BOORU ACCOUNTS"),
        "set.hf" => entry!("HUGGING FACE", "HUGGING FACE"),
        "set.hf_token" => entry!("Token de acceso:", "Access token:"),
        "set.hf_note" => entry!(
            "Opcional. Los modelos públicos se bajan sin él, pero la propia respuesta de Hugging Face avisa: sin token compartes el cupo con todo internet y las descargas van más lentas. Se saca en huggingface.co → Settings → Access Tokens, con permiso de solo lectura. Viaja en la cabecera Authorization, nunca en la línea de comandos, y no sale en ningún diagnóstico.",
            "Optional. Public models download without it, but Hugging Face's own response warns that without a token you share the quota with the whole internet and downloads are slower. Get one at huggingface.co → Settings → Access Tokens, read-only is enough. It travels in the Authorization header, never on the command line, and never appears in any diagnostic."
        ),
        "set.booru_hint_user" => entry!("usuario", "username"),
        "set.booru_hint_id" => entry!("user_id (numérico)", "user_id (numeric)"),
        "set.booru_hint_key" => entry!("clave de API", "API key"),
        "set.booru_where" => entry!(
            "Gelbooru: los dos están en gelbooru.com → Account → Options → «API Access Credentials», en una línea con esta forma:\n&api_key=<clave>&user_id=<número>\nEl user_id es el NÚMERO, no tu nombre de usuario: con el nombre, la API responde «'api-key' & 'user-id' needed to access the API» aunque los hayas rellenado.",
            "Gelbooru: both are at gelbooru.com → Account → Options → «API Access Credentials», on a line shaped like this:\n&api_key=<key>&user_id=<number>\nThe user_id is the NUMBER, not your username: with the name, the API answers «'api-key' & 'user-id' needed to access the API» even though you filled both in."
        ),
        "set.booru_user_nan" => entry!(
            "⚠ Esto no es un número. Gelbooru espera el user_id numérico; con el nombre de usuario rechaza la petición.",
            "⚠ That is not a number. Gelbooru expects the numeric user_id; with a username it rejects the request."
        ),
        "set.booru_auth_note" => entry!(
            "Cada clave va SOLO a su sitio, nunca a otro. Antes había un único par para todos, y un user-id de Gelbooru presentado a Danbooru como nombre de usuario dejaba la búsqueda colgada hasta agotar el plazo.",
            "Each key goes ONLY to its own site, never to another. There used to be a single pair for all of them, and a Gelbooru user-id offered to Danbooru as a username left the search hanging until it timed out."
        ),

        "gal.analyzing" => entry!("Analizando…", "Analyzing…"),
        "gal.current" => entry!("Descargando ahora:", "Downloading now:"),

        // ---------- Pestaña «Tip my Work» ----------
        "nav.tip" => entry!("Invítame a algo", "Tip my Work"),
        "tip.title" => entry!("¡Invítame a un café o a una cerveza!", "Buy me a coffee or a Beer!"),
        "tip.subtitle" => entry!(
            "Gratis, abierto y sin anuncios — y quiero que siga siendo así.",
            "Free, open and ad-free — and I'd like to keep it that way."
        ),
        "tip.msg1" => entry!(
            "Todo Downloader y mis otras herramientas son gratuitas, de código abierto, sin anuncios y sin telemetría, y me gustaría que siguieran siéndolo.",
            "Todo Downloader and my other software tools are free, open source, ad-free and telemetry-free — and I would like to keep them that way."
        ),
        "tip.msg2" => entry!(
            "Las desarrollo y mantengo después del trabajo, en mi tiempo libre. Cada cambio en una web, cada extractor que se rompe y cada fallo propio de una plataforma lleva su tiempo de investigar y arreglar.",
            "I develop and maintain them after work and during my free time. Every website change, broken extractor and platform-specific bug takes time to investigate and fix."
        ),
        "tip.msg3" => entry!(
            "Si Todo Downloader te ha ahorrado horas de descargas manuales, invitarme a un café o a una cerveza es una forma sencilla de ayudar a que el proyecto siga vivo y bien mantenido.",
            "If Todo Downloader has saved you hours of manual downloading, buying me a coffee or a beer is a small way to help keep the project alive and actively maintained."
        ),
        "tip.msg4" => entry!(
            "El apoyo es totalmente opcional y no hay ninguna función bloqueada tras una donación.",
            "Support is completely optional, and no features are locked behind donations."
        ),
        "tip.thanks" => entry!("¡Gracias! ;)", "Thank you! ;)"),
        "tip.no_links" => entry!(
            "Aún no hay enlaces configurados: edita KOFI_URL, PAYPAL_URL y SPONSORS_URL al principio de src/main.rs.",
            "No links configured yet: edit KOFI_URL, PAYPAL_URL and SPONSORS_URL at the top of src/main.rs."
        ),

        // ---------- Apoyo al proyecto ----------

        "support.title" => entry!("❤  APOYAR EL PROYECTO", "❤  SUPPORT THIS PROJECT"),
        "support.body" => entry!(
            "Todo Downloader es gratuito, de código abierto, sin anuncios y sin telemetría. Si te ahorra tiempo, puedes apoyar su desarrollo.",
            "Todo Downloader is free, open source, ad-free and telemetry-free. If it saves you time, you can support its development."
        ),
        "support.kofi" => entry!("☕  Ko-fi", "☕  Ko-fi"),
        "support.paypal" => entry!("PayPal", "PayPal"),
        "support.sponsors" => entry!("GitHub Sponsors", "GitHub Sponsors"),
        "support.optional" => entry!(
            "Totalmente opcional: no hay ninguna función bloqueada. Los botones solo abren el navegador; la aplicación nunca ve pagos ni datos bancarios.",
            "Entirely optional — no feature is ever locked. The buttons just open your browser; the app never sees payments or banking details."
        ),

        "set.theme" => entry!("TEMA", "THEME"),
        "theme.classic" => entry!("Clásico", "Classic"),
        "theme.sober" => entry!("Sobrio", "Sober"),
        "theme.night" => entry!("Nocturna", "Night"),
        "set.bg_image" => entry!("FONDO", "BACKGROUND"),
        "set.bg_none" => entry!("Ninguno", "None"),
        "set.bg_one" => entry!("Una imagen", "One image"),
        "set.bg_slideshow" => entry!("Pase de diapositivas", "Slideshow"),
        "set.bg_add_folder" => entry!("＋ Añadir carpeta…", "＋ Add folder…"),
        "set.bg_remove" => entry!("Quitar", "Remove"),
        "set.bg_recursive" => entry!("Incluir subcarpetas", "Include subfolders"),
        "set.bg_rescan" => entry!("↻ Volver a explorar", "↻ Rescan"),
        "set.bg_scanning" => entry!("Buscando imágenes…", "Looking for images…"),
        "set.bg_no_folders" => entry!(
            "⚠ Añade al menos una carpeta. Sin carpetas no hay pase.",
            "⚠ Add at least one folder. Without folders there is no slideshow."
        ),
        "set.bg_empty" => entry!(
            "⚠ No hay ninguna imagen en esas carpetas. Se admiten jpg, png, webp, bmp y gif (del gif, solo el primer fotograma).",
            "⚠ No images in those folders. jpg, png, webp, bmp and gif are accepted (of a gif, only the first frame)."
        ),
        "set.bg_order" => entry!("Orden:", "Order:"),
        "set.bg_seq" => entry!("Secuencial", "Sequential"),
        "set.bg_shuffle" => entry!("Aleatorio", "Random"),
        "set.bg_every" => entry!("Cambiar cada:", "Change every:"),
        "set.bg_fade" => entry!("Fundido:", "Fade:"),
        "set.bg_fade_off" => entry!("sin fundido", "no fade"),
        "set.bg_next" => entry!("⏭ Siguiente ahora", "⏭ Next now"),
        "set.bg_pick" => entry!("🖼  Elegir imagen…", "🖼  Choose image…"),
        "set.bg_clear" => entry!("Quitar fondo", "Remove background"),
        "set.bg_opacity" => entry!("Intensidad:", "Strength:"),
        "set.bg_blur" => entry!("Desenfoque:", "Blur:"),
        "set.bg_blur_off" => entry!("nítido", "sharp"),
        "set.bg_note" => entry!(
            "Se aplica solo al panel principal; la barra lateral sigue sólida para que el menú se lea siempre. Baja la intensidad si molesta al leer.",
            "Applied to the main panel only; the sidebar stays solid so the menu is always readable. Lower the strength if it hurts legibility."
        ),
        "set.theme_note" => entry!(
            "Clásico: oscuro con acento rosa. Nocturna: casi negro y violeta, y cambia también el icono. Sobrio: gris pizarra, discreto. Hot Pink: rosa intenso con halos difuminados de fondo.",
            "Classic: dark with pink accent. Night: near-black and violet, and it changes the icon too. Sober: slate grey, understated. Hot Pink: vivid pink with soft background glows."
        ),

        "btn.clear_list" => entry!("🗑  Vaciar lista", "🗑  Clear list"),
        "btn.remove_selected" => entry!("🗑  Quitar marcados", "🗑  Remove checked"),

        "set.magnet" => entry!("ENLACES MAGNET", "MAGNET LINKS"),
        "set.magnet_on" => entry!(
            "Todo Downloader abre los enlaces magnet ✔",
            "Todo Downloader opens magnet links ✔"
        ),
        "set.magnet_off" => entry!(
            "Otro programa (qBittorrent, µTorrent…) abre los enlaces magnet",
            "Another program (qBittorrent, µTorrent…) opens magnet links"
        ),
        "set.magnet_register" => entry!("🔗  Abrir los magnet con Todo Downloader", "🔗  Open magnet links with Todo Downloader"),
        "set.magnet_unregister" => entry!("Dejar de gestionar los magnet", "Stop handling magnet links"),
        "set.magnet_done" => entry!("Listo: los magnet abrirán Todo Downloader", "Done: magnet links will open Todo Downloader"),
        "set.magnet_removed" => entry!("Registro eliminado", "Registration removed"),
        "set.magnet_note" => entry!(
            "Se registra solo para tu usuario (HKCU), sin permisos de administrador. Si la app ya está abierta, el enlace va a esa ventana en vez de abrir otra.",
            "Registered for your user only (HKCU), no admin rights needed. If the app is already running, the link goes to that window instead of opening another."
        ),
        "set.magnet_userchoice" => entry!(
            "⚠ Si ya tienes otro cliente por defecto (qBittorrent…), Windows lo protege con «UserChoice» y ninguna app puede cambiarlo por código. Ve a Configuración → Aplicaciones → Aplicaciones predeterminadas → Elegir predeterminados por tipo de vínculo → MAGNET, y selecciona Todo Downloader.",
            "⚠ If another client is already the default (qBittorrent…), Windows protects it with “UserChoice” and no app can change it programmatically. Go to Settings → Apps → Default apps → Choose defaults by link type → MAGNET, and pick Todo Downloader."
        ),
        "set.magnet_open_settings" => entry!("⚙  Abrir Configuración de Windows", "⚙  Open Windows Settings"),

        "torrent.options" => entry!("⚙  Carpeta y velocidad", "⚙  Folder & speed"),
        "torrent.folder_label" => entry!("CARPETA DE DESTINO", "DOWNLOAD FOLDER"),
        "torrent.limits_label" => entry!("LÍMITES DE VELOCIDAD", "SPEED LIMITS"),
        "torrent.down_limit" => entry!("Descarga:", "Download:"),
        "torrent.up_limit" => entry!("Subida:", "Upload:"),
        "torrent.limit_zero" => entry!("0 = sin límite", "0 = unlimited"),

        // ---------- Hosters de archivos ----------
        "err.need_cyberdrop" => entry!(
            "Este hoster necesita el motor cyberdrop-dl: instálalo en Ajustes (requiere Python)",
            "This host needs the cyberdrop-dl engine: install it in Settings (requires Python)"
        ),
        "eng.cyberdrop" => entry!("MOTOR CYBERDROP-DL (HOSTERS DIFÍCILES)", "CYBERDROP-DL ENGINE (HARD HOSTS)"),
        "eng.cyberdrop_ok" => entry!("cyberdrop-dl: instalado ✔", "cyberdrop-dl: installed ✔"),
        "eng.cyberdrop_missing" => entry!(
            "cyberdrop-dl: no instalado — opcional, para Bunkr, Cyberdrop y similares",
            "cyberdrop-dl: not installed — optional, for Bunkr, Cyberdrop and similar"
        ),
        "eng.install_cyberdrop" => entry!("⬇  Instalar cyberdrop-dl", "⬇  Install cyberdrop-dl"),
        "eng.cyberdrop_downloading" => entry!(
            "Instalando cyberdrop-dl vía uv (descarga Python, tarda un poco)…",
            "Installing cyberdrop-dl via uv (downloads Python, takes a while)…"
        ),
        "eng.cyberdrop_note" => entry!(
            "Opcional. Usa Python gestionado por uv (~astral.sh). Solo hace falta para los sitios que se defienden de los descargadores; MediaFire, Drive, Dropbox, GoFile y los demás NO lo necesitan.",
            "Optional. Uses Python managed by uv (~astral.sh). Only needed for hosts that fight downloaders; MediaFire, Drive, Dropbox, GoFile and the rest do NOT need it."
        ),

        "side.ffmpeg_active" => entry!("● ffmpeg activo", "● ffmpeg active"),
        "side.ffmpeg_missing" => entry!("● ffmpeg ausente", "● ffmpeg missing"),
        "side.ffmpeg_tip" => entry!(
            "Sin ffmpeg no se puede fusionar vídeo+audio: la calidad máxima queda limitada. Instálalo en Ajustes.",
            "Without ffmpeg, video+audio cannot be merged: maximum quality is limited. Install it in Settings."
        ),

        // ---------- Sidebar / estado ----------
        "side.ytdlp_active" => entry!("● yt-dlp activo", "● yt-dlp active"),
        "side.ytdlp_missing" => entry!("● yt-dlp ausente", "● yt-dlp missing"),
        "side.galdl_active" => entry!("● gallery-dl activo", "● gallery-dl active"),
        "side.galdl_missing" => entry!("● gallery-dl ausente", "● gallery-dl missing"),
        "side.grabber_active" => entry!("LinkGrabber activo", "LinkGrabber active"),
        "side.ytdlp_tip" => entry!(
            "Instálalo con un clic en Ajustes — necesario para enlaces de página y CDN caducados",
            "Install it with one click in Settings — required for page links and expired CDN links"
        ),
        "side.galdl_tip" => entry!(
            "Motor de imágenes (TikTok /photo/, Douyin /note/) — instálalo en Ajustes",
            "Image engine (TikTok /photo/, Douyin /note/) — install it in Settings"
        ),

        // ---------- Avisos ----------
        "toast.cookie_fallback" => entry!(
            "⚠ No se pudo leer las cookies del navegador. Reintentando sin ellas…",
            "⚠ Could not read the browser cookies. Retrying without them…"
        ),
        "toast.cookies_disabled" => entry!(
            "🍪 Cookies del navegador desactivadas automáticamente (no son legibles). Usa un archivo cookies.txt si necesitas sesión.",
            "🍪 Browser cookies disabled automatically (unreadable). Use a cookies.txt file if you need a session."
        ),
        "set.cookies_file" => entry!("Archivo cookies.txt (alternativa):", "cookies.txt file (alternative):"),
        "set.cookies_file_note" => entry!(
            "Exporta tus cookies con una extensión tipo «Get cookies.txt» y selecciona el archivo aquí. No requiere cerrar el navegador y tiene prioridad sobre la opción anterior.",
            "Export your cookies with an extension like «Get cookies.txt» and pick the file here. It doesn't require closing the browser and takes priority over the option above."
        ),
        "btn.pick_file" => entry!("Seleccionar…", "Pick file…"),
        "btn.clear" => entry!("Quitar", "Clear"),

        // ---------- Acerca de ----------
        "about" => entry!("ACERCA DE", "ABOUT"),
        "about.tech" => entry!(
            "Rust + egui · tokio · reqwest. Sin bloatware.",
            "Rust + egui · tokio · reqwest. No bloatware."
        ),

        _ => key,
    }
}

// ---------- Cadenas con formato ----------

pub fn imported_json(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es if n == 1 => "Importado 1 vídeo desde JSON".into(),
        Lang::Es => format!("Importados {n} vídeos desde JSON"),
        Lang::En if n == 1 => "Imported 1 video from JSON".into(),
        Lang::En => format!("Imported {n} videos from JSON"),
    }
}

pub fn imported_txt(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es if n == 1 => "Importado 1 enlace desde TXT".into(),
        Lang::Es => format!("Importados {n} enlaces desde TXT"),
        Lang::En if n == 1 => "Imported 1 link from TXT".into(),
        Lang::En => format!("Imported {n} links from TXT"),
    }
}

pub fn cleared(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es if n == 1 => "🗑 1 elemento quitado de la cola".into(),
        Lang::Es => format!("🗑 {n} elementos quitados de la cola"),
        Lang::En if n == 1 => "🗑 1 item removed from the queue".into(),
        Lang::En => format!("🗑 {n} items removed from the queue"),
    }
}

pub fn received(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es if n == 1 => "📡 1 enlace recibido del navegador".into(),
        Lang::Es => format!("📡 {n} enlaces recibidos del navegador"),
        Lang::En if n == 1 => "📡 1 link received from the browser".into(),
        Lang::En => format!("📡 {n} links received from the browser"),
    }
}

pub fn saved_to(lang: Lang, path: &str) -> String {
    match lang {
        Lang::Es => format!("Guardado en {path}"),
        Lang::En => format!("Saved to {path}"),
    }
}

pub fn v2ph_signed_in(lang: Lang, usuario: &str) -> String {
    match lang {
        Lang::Es => format!("Sesión iniciada como {usuario}"),
        Lang::En => format!("Signed in as {usuario}"),
    }
}

pub fn added_links(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es if n == 1 => "Añadido 1 enlace".into(),
        Lang::Es => format!("Añadidos {n} enlaces"),
        Lang::En if n == 1 => "Added 1 link".into(),
        Lang::En => format!("Added {n} links"),
    }
}

/// La cola de la sesión anterior ha vuelto.
pub fn cola_recuperada(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es => format!("Cola recuperada: {n} {}", segun(n, "descarga", "descargas")),
        Lang::En => format!("Queue restored: {n} {}", segun(n, "download", "downloads")),
    }
}

/// «2 h 14 min», «5 min».
fn falta(segundos: u64) -> String {
    match segundos.div_ceil(60) {
        m if m >= 60 => format!("{} h {} min", m / 60, m % 60),
        m => format!("{} min", m.max(1)),
    }
}

/// MEGA sin cupo, en la columna de estado.
pub fn cupo(lang: Lang, segundos: u64) -> String {
    match lang {
        Lang::Es => format!("Cupo · {}", falta(segundos)),
        Lang::En => format!("Quota · {}", falta(segundos)),
    }
}

pub fn cupo_aviso(lang: Lang, segundos: u64) -> String {
    let f = falta(segundos);
    match lang {
        Lang::Es => format!("MEGA ha agotado los datos gratuitos de tu conexión. Las descargas de MEGA siguen solas dentro de {f}, donde iban; las demás no esperan."),
        Lang::En => format!("MEGA has used up your connection's free data. MEGA downloads carry on by themselves in {f}, where they were; the others do not wait."),
    }
}

/// Frase con un número delante, en el idioma activo: «1 semilla», «3 semillas».
fn cuantos(n: usize, es: [&str; 2], en: [&str; 2]) -> String {
    let f = if lang() == Lang::Es { es } else { en };
    format!("{n} {}", f[usize::from(n != 1)])
}

pub fn semillas(n: usize) -> String {
    cuantos(n, ["semilla", "semillas"], ["seeder", "seeders"])
}

pub fn clientes(n: usize) -> String {
    cuantos(n, ["cliente", "clientes"], ["leecher", "leechers"])
}

/// De cuántos no se sabe si lo tienen entero.
pub fn emule_reparto(n: usize) -> String {
    let g = cuantos(n, ["persona", "personas"], ["person", "people"]);
    if crate::msg_lang("es", "en") == "es" {
        format!("De {g}, el servidor no dice si lo tienen entero.")
    } else {
        format!("For {g}, the server does not say whether they have all of it.")
    }
}

pub fn semillas_titulo(n: usize) -> String {
    format!("{} · {}", semillas(n), crate::msg_lang("lo tienen entero", "have all of it"))
}

pub fn clientes_titulo(n: usize) -> String {
    format!("{} · {}", clientes(n), crate::msg_lang("todavía lo están bajando", "still downloading it"))
}

pub fn torrent_elegidos(n: usize, bytes: &str) -> String {
    format!("{} · {bytes}", cuantos(n, ["archivo elegido", "archivos elegidos"], ["file chosen", "files chosen"]))
}

pub fn torrent_falta(archivo: &str) -> String {
    if lang() == Lang::Es {
        format!("Falta «{archivo}»: se ha borrado o movido. Devuélvelo a su sitio y pulsa ▶, o pulsa ▶ para bajarlo otra vez.")
    } else {
        format!("“{archivo}” is missing: it was deleted or moved. Put it back and press ▶, or press ▶ to download it again.")
    }
}

pub fn torrent_sin_carpeta(donde: &str) -> String {
    if lang() == Lang::Es {
        format!("No se puede usar la carpeta «{donde}». Si está en un disco externo o en la red, conéctalo y vuelve a intentarlo.")
    } else {
        format!("The folder “{donde}” cannot be used. If it is on an external or network drive, connect it and try again.")
    }
}

/// Mirando qué traen los que se acaban de añadir.
pub fn torrent_buscando(n: usize) -> String {
    match (lang() == Lang::Es, n) {
        (true, 1) => "Buscando a alguien que lo tenga…".into(),
        (true, _) => format!("Buscando a alguien que los tenga ({n})…"),
        (false, 1) => "Looking for someone who has it…".into(),
        (false, _) => format!("Looking for someone who has them ({n})…"),
    }
}

/// Los que esperan detrás de este para elegir sus archivos.
pub fn torrent_detras(n: usize) -> String {
    let g = cuantos(n, ["torrent", "torrents"], ["torrent", "torrents"]);
    if lang() == Lang::Es { format!("Después, {g} más") } else { format!("Then, {g} more") }
}

/// Los que ya no se pueden seguir al volver a abrir.
pub fn torrents_perdidos(n: usize) -> String {
    let g = cuantos(n, ["torrent", "torrents"], ["torrent", "torrents"]);
    if lang() == Lang::Es {
        format!("No se ha podido recuperar {g}: los datos guardados están dañados. Al añadir otra vez lo mismo, sigue con lo ya bajado.")
    } else {
        format!("{g} could not be recovered: the saved data is damaged. Add the same again and it carries on from what was downloaded.")
    }
}

pub fn torrent_sin_borrar(donde: &str) -> String {
    if lang() == Lang::Es {
        format!("no se ha podido borrar {donde}. ¿Lo tiene abierto otro programa?")
    } else {
        format!("could not delete {donde}. Does another program have it open?")
    }
}

/// Lo que queda en el disco, y si no llega, que no cabe.
pub fn torrent_sitio(hace_falta: &str, libre: &str, cabe: bool) -> String {
    match (lang() == Lang::Es, cabe) {
        (true, true) => format!("Quedan {libre} libres en esa carpeta"),
        (true, false) => format!("⚠ No cabe: hacen falta {hace_falta} y quedan {libre}"),
        (false, true) => format!("{libre} free in that folder"),
        (false, false) => format!("⚠ It does not fit: it needs {hace_falta} and there are {libre} left"),
    }
}

/// Qué ha contestado el router, y si es buena noticia (`None`: aún no se sabe).
pub fn router(e: &crate::router::Estado, puerto: u16) -> (String, Option<bool>) {
    use crate::router::Estado as E;
    let es = lang() == Lang::Es;
    let di = |a: String, b: String| if es { a } else { b };
    match e {
        E::Preguntando => (di("Preguntando al router…".into(), "Asking the router…".into()), None),
        E::Abierto { directo: true } => (di(format!("✔ El router ha abierto el puerto {puerto}"), format!("✔ The router opened port {puerto}")), Some(true)),
        E::Abierto { directo: false } => (
            di(
                format!("⚠ El router ha abierto el puerto {puerto}, pero tiene otro delante: tu proveedor comparte la dirección entre varios clientes (CG-NAT) o hay dos routers. Desde fuera no se llega; al proveedor puedes pedirle una dirección propia."),
                format!("⚠ The router opened port {puerto}, but there is another one in front: your provider shares the address among customers (CG-NAT) or you have two routers. It cannot be reached from outside; you can ask your provider for an address of your own."),
            ),
            Some(false),
        ),
        E::Nadie => (
            di("⚠ No ha contestado ningún router. Mira si tiene UPnP activado, o abre el puerto a mano.".into(), "⚠ No router answered. Check that it has UPnP turned on, or open the port by hand.".into()),
            Some(false),
        ),
        E::Ocupado => (
            di(format!("⚠ El puerto {puerto} ya lo usa otro equipo de tu red. Pon otro número."), format!("⚠ Port {puerto} is already used by another device on your network. Pick another number.")),
            Some(false),
        ),
        E::No(0) => (di("⚠ El router ha dejado de contestar.".into(), "⚠ The router stopped answering.".into()), Some(false)),
        E::No(n) => (
            di(format!("⚠ El router no ha querido abrirlo (error {n}). Tendrás que abrirlo a mano."), format!("⚠ The router refused to open it (error {n}). You will have to open it by hand.")),
            Some(false),
        ),
    }
}

/// Estado de la conexión: puerto y lista de bloqueo.
pub fn torrent_conexion(puerto: &str, bloqueados: usize) -> String {
    let es = lang() == Lang::Es;
    let mut s = if es { format!("En marcha. Puerto que escucha: {puerto}") } else { format!("Running. Listening port: {puerto}") };
    if bloqueados > 0 {
        s += &if es { format!(" · {bloqueados} rangos bloqueados") } else { format!(" · {bloqueados} ranges blocked") };
    }
    s
}

pub fn version_nueva(v: &str) -> String {
    match lang() {
        Lang::Es => format!("⬆ Nueva versión {v}"),
        Lang::En => format!("⬆ New version {v}"),
    }
}

/// En qué puesto se está de la cola de alguien.
pub fn puesto_en_cola(n: u32) -> String {
    match lang() {
        Lang::Es => format!("Su cola: puesto {n}"),
        Lang::En => format!("Their queue: no. {n}"),
    }
}

/// Resumen de una búsqueda de eMule.
pub fn emule_resumen(n: usize, bien: usize, total: usize, kad: bool) -> String {
    let r = cuantos(n, ["resultado", "resultados"], ["result", "results"]);
    match lang() {
        Lang::Es => format!("{r} · han contestado {bien} de {total} servidores{}", if kad { " y la red Kad" } else { "" }),
        Lang::En => format!("{r} · {bien} of {total} servers{} answered", if kad { " and the Kad network" } else { "" }),
    }
}

pub fn emule_error(e: &str) -> String {
    match lang() {
        Lang::Es => format!("No ha contestado ningún servidor ({e})."),
        Lang::En => format!("No server answered ({e})."),
    }
}

pub fn emule_bajar(n: usize) -> String {
    match lang() {
        Lang::Es => format!("⬇  Descargar ({n})"),
        Lang::En => format!("⬇  Download ({n})"),
    }
}

pub fn emule_anadidos(n: usize) -> String {
    let r = cuantos(n, ["archivo añadido", "archivos añadidos"], ["file added", "files added"]);
    match lang() {
        Lang::Es => format!("{r}. Van en «Descargas»; empezar puede tardar."),
        Lang::En => format!("{r}. See “Downloads”; starting may take a while."),
    }
}

pub fn emule_acabado(nombre: &str) -> String {
    match lang() {
        Lang::Es => format!("Descargado de eMule: {nombre}"),
        Lang::En => format!("Downloaded from eMule: {nombre}"),
    }
}

/// Los que tienen el archivo y todavía no han dicho cuánto.
pub fn emule_por_ver(n: usize) -> String {
    match lang() {
        Lang::Es => format!("{n} por preguntar"),
        Lang::En => format!("{n} to ask"),
    }
}

/// En cuántas colas se espera, y el mejor puesto.
pub fn emule_en_cola(n: usize, puesto: Option<u32>) -> String {
    let r = cuantos(n, ["cola", "colas"], ["queue", "queues"]);
    match (lang(), puesto) {
        (Lang::Es, None) => format!("Esperando turno en {r}"),
        (Lang::Es, Some(p)) => format!("Esperando turno en {r}, el mejor puesto el {p}"),
        (Lang::En, None) => format!("Waiting in {r}"),
        (Lang::En, Some(p)) => format!("Waiting in {r}, best position {p}"),
    }
}

/// Cómo va la conexión con la red.
pub fn emule_red(servidor: &str, alto: bool, puerto: u16) -> String {
    match (lang(), alto) {
        (Lang::Es, true) => format!("Conectado a {servidor} · ID alto: el puerto {puerto} está abierto y todos pueden conectar contigo"),
        (Lang::Es, false) => format!("Conectado a {servidor} · ID bajo: nadie puede conectar contigo por el puerto {puerto}"),
        (Lang::En, true) => format!("Connected to {servidor} · High ID: port {puerto} is open and everyone can reach you"),
        (Lang::En, false) => format!("Connected to {servidor} · Low ID: nobody can reach you on port {puerto}"),
    }
}

pub fn emule_puerto_ocupado(puerto: u16) -> String {
    match lang() {
        Lang::Es => format!("Otro programa usa el puerto {puerto}. Elige otro, o pon 0."),
        Lang::En => format!("Another program is using port {puerto}. Pick another, or set 0."),
    }
}

pub fn vpn_no_esta(cual: &str) -> String {
    match lang() {
        Lang::Es => format!("la VPN «{cual}» no está conectada. Se espera a que lo esté"),
        Lang::En => format!("the VPN “{cual}” is not connected. Waiting until it is"),
    }
}

pub fn vpn_esperando(cual: &str) -> String {
    match lang() {
        Lang::Es => format!("🔒 La VPN «{cual}» no está conectada: todo cortado. Sigue solo cuando vuelva."),
        Lang::En => format!("🔒 The VPN “{cual}” is not connected: everything is cut. It carries on by itself when it returns."),
    }
}

/// Varios vídeos en la ventana de añadir.
pub fn para_los_videos(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es => format!("Para los {n} vídeos de la lista:"),
        Lang::En => format!("For the {n} videos in the list:"),
    }
}

/// Lo bajado está bien, pero no ha llegado a la carpeta de la nube.
pub fn nube_sin_mover(lang: Lang, e: &str, donde: &str) -> String {
    match lang {
        Lang::Es => format!("El archivo se ha bajado bien, pero no se ha podido mover a la carpeta de la nube: {e}\n\nEstá aquí:\n  {donde}\n\nReintenta cuando la carpeta esté disponible."),
        Lang::En => format!("The file was downloaded correctly, but it could not be moved to the cloud folder: {e}\n\nIt is here:\n  {donde}\n\nRetry once the folder is available."),
    }
}

/// No se puede escribir la cola en disco.
pub fn cola_sin_guardar(lang: Lang, e: &str) -> String {
    match lang {
        Lang::Es => format!("⚠ No se puede guardar la cola en disco, así que se perdería al cerrar: {e}"),
        Lang::En => format!("⚠ The queue cannot be saved to disk, so it would be lost on closing: {e}"),
    }
}

/// La base estaba dañada y se ha apartado.
pub fn cola_danada(lang: Lang, ruta: &str) -> String {
    match lang {
        Lang::Es => format!("⚠ La cola guardada estaba dañada y se ha empezado otra. La anterior está en {ruta}"),
        Lang::En => format!("⚠ The saved queue was damaged, so a new one was started. The old one is at {ruta}"),
    }
}

pub fn starting(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es if n == 1 => "Iniciando 1 descarga".into(),
        Lang::Es => format!("Iniciando {n} descargas"),
        Lang::En if n == 1 => "Starting 1 download".into(),
        Lang::En => format!("Starting {n} downloads"),
    }
}

pub fn clip_captured(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es if n == 1 => "📋 1 enlace capturado del portapapeles".into(),
        Lang::Es => format!("📋 {n} enlaces capturados del portapapeles"),
        Lang::En if n == 1 => "📋 1 link captured from the clipboard".into(),
        Lang::En => format!("📋 {n} links captured from the clipboard"),
    }
}

/// Recuento de archivos completados de una galería. No hay total conocido:
/// gallery-dl no lo sabe hasta terminar.
pub fn files_done(lang: Lang, n: u64) -> String {
    match lang {
        Lang::Es if n == 1 => "1 archivo".into(),
        Lang::Es => format!("{n} archivos"),
        Lang::En if n == 1 => "1 file".into(),
        Lang::En => format!("{n} files"),
    }
}

pub fn list_cleared(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es if n == 1 => "🗑 1 elemento quitado de la lista".into(),
        Lang::Es => format!("🗑 {n} elementos quitados de la lista"),
        Lang::En if n == 1 => "🗑 1 item removed from the list".into(),
        Lang::En => format!("🗑 {n} items removed from the list"),
    }
}

pub fn host_resolved(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es if n == 1 => "🔗 1 archivo encontrado".into(),
        Lang::Es => format!("🔗 {n} archivos encontrados"),
        Lang::En if n == 1 => "🔗 1 file resolved from the host".into(),
        Lang::En => format!("🔗 {n} files resolved from the host"),
    }
}

pub fn booru_summary(lang: Lang, shown: usize, sel: usize) -> String {
    match lang {
        Lang::Es => format!("{shown} mostrados · {sel} seleccionados"),
        Lang::En => format!("{shown} shown · {sel} selected"),
    }
}

pub fn booru_add(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es => format!("➕  Añadir {n} a la cola"),
        Lang::En => format!("➕  Add {n} to queue"),
    }
}

/// Aviso sobre la rejilla al listar un creador de Kemono/Coomer: quién es,
/// cuántas publicaciones tiene en total y qué tanda se está viendo.
pub fn kemono_resumen(
    lang: Lang,
    sitio: &str,
    autor: &str,
    total: u64,
    pagina: u32,
    en_pagina: usize,
    filtrado: bool,
) -> String {
    let por_pagina = crate::kemono::POR_PAGINA as u64;
    let desde = (pagina as u64 - 1) * por_pagina + 1;
    // El lote son las publicaciones que se pidieron, tengan archivos o no. Se
    // contaban las que traían alguno, y un lote de solo texto decía «1–0».
    let hasta = (pagina as u64 * por_pagina).min(total).max(desde);
    let paginas = total.div_ceil(por_pagina).max(1);
    match lang {
        Lang::Es if filtrado => format!(
            "{sitio} · {autor} · {total} publicaciones en total · tanda {pagina} ({en_pagina} publicaciones que cumplen el filtro) · «Cargar más» para la siguiente"
        ),
        Lang::Es => format!(
            "{sitio} · {autor} · {total} publicaciones · tanda {pagina} de {paginas} (publicaciones {desde}–{hasta}, las más recientes primero) · «Cargar más» para la siguiente"
        ),
        Lang::En if filtrado => format!(
            "{sitio} · {autor} · {total} posts in total · batch {pagina} ({en_pagina} posts matching the filter) · «Load more» for the next one"
        ),
        Lang::En => format!(
            "{sitio} · {autor} · {total} posts · batch {pagina} of {paginas} (posts {desde}–{hasta}, newest first) · «Load more» for the next one"
        ),
    }
}

/// Cuántos días tiene el gallery-dl integrado, con aviso si son demasiados.
pub fn galdl_edad(lang: Lang, dias: u64, viejo: bool) -> String {
    match (lang, viejo) {
        (Lang::Es, true) => format!(
            "⚠ Descargado hace {dias} días. gallery-dl publica una versión por semana y Instagram cambia a ese ritmo: si Instagram falla, actualiza antes de tocar nada más."
        ),
        // Días enteros transcurridos, no de calendario: 0 es «menos de un
        // día», no «hoy», que podría ser mentira a las nueve de la mañana.
        (Lang::Es, false) if dias == 0 => "Descargado hace menos de un día.".into(),
        (Lang::Es, false) if dias == 1 => "Descargado hace 1 día.".into(),
        (Lang::Es, false) => format!("Descargado hace {dias} días."),
        (Lang::En, true) => format!(
            "⚠ Downloaded {dias} days ago. gallery-dl ships a release every week and Instagram changes at that pace: if Instagram fails, update before touching anything else."
        ),
        (Lang::En, false) if dias == 0 => "Downloaded less than a day ago.".into(),
        (Lang::En, false) if dias == 1 => "Downloaded 1 day ago.".into(),
        (Lang::En, false) => format!("Downloaded {dias} days ago."),
    }
}

/// Aviso sobre la rejilla cuando el sondeo de originales falla.
pub fn kemono_caido(lang: Lang, sitio: &str) -> String {
    match lang {
        Lang::Es => format!(
            "⚠ Los servidores de archivos originales de {sitio} no responden ahora mismo (avería del sitio desde junio de 2026). Lo que encoles se bajará como vista previa JPEG de unos 533×800, con «_preview» en el nombre, si esa opción está activa en Ajustes. Los vídeos y los archivos comprimidos fallarán hasta que el sitio se recupere."
        ),
        Lang::En => format!(
            "⚠ {sitio}'s original-file servers are not answering right now (a site outage since June 2026). Whatever you queue will be saved as a JPEG preview of about 533×800, with «_preview» in the name, if that option is on in Settings. Videos and archives will fail until the site recovers."
        ),
    }
}

/// Por qué un vídeo a máxima calidad se ha quedado sin su pista de audio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SinAudio {
    FaltaFfmpeg,
    AudioNoBajado,
    FfmpegFallo,
}

/// Aviso de un vídeo guardado a máxima calidad pero sin audio.
pub fn video_sin_audio(lang: Lang, nombre: &str, motivo: SinAudio) -> String {
    match (lang, motivo) {
        (Lang::Es, SinAudio::FaltaFfmpeg) => format!(
            "{nombre}: guardado a máxima calidad pero SIN audio, porque juntar las dos pistas necesita ffmpeg (Ajustes → instalar ffmpeg). Pasará igual con el resto de vídeos así."
        ),
        (Lang::En, SinAudio::FaltaFfmpeg) => format!(
            "{nombre}: saved at maximum quality but WITHOUT audio, because joining the two tracks needs ffmpeg (Settings → install ffmpeg). The same will happen to the other videos like it."
        ),
        (Lang::Es, SinAudio::AudioNoBajado) => format!("{nombre}: guardado a máxima calidad pero sin audio: la pista de audio no se pudo bajar."),
        (Lang::En, SinAudio::AudioNoBajado) => format!("{nombre}: saved at maximum quality but without audio: the audio track could not be downloaded."),
        (Lang::Es, SinAudio::FfmpegFallo) => format!("{nombre}: guardado a máxima calidad pero sin audio: ffmpeg no pudo juntar las pistas."),
        (Lang::En, SinAudio::FfmpegFallo) => format!("{nombre}: saved at maximum quality but without audio: ffmpeg could not join the tracks."),
    }
}

/// Los datos de una galería de E-Hentai, y con qué calidad se va a bajar.
pub fn eh_galeria(lang: Lang, d: &crate::ehentai::Datos, con_sesion: bool) -> String {
    let peso = crate::hf::tam_legible(d.bytes);
    let n = d.fotos as usize;
    let etiquetas = d.etiquetas.join(" · ");
    match lang {
        Lang::Es => format!(
            "ℹ {} — {}, subida por {} el {}, nota {}\n{n} {}, {peso} los originales · {etiquetas}\n{}",
            d.titulo, d.categoria, d.subida_por, d.fecha, d.nota,
            segun(n, "foto", "fotos"),
            if con_sesion {
                "✔ Con tu sesión se bajan los originales. Cada uno gasta del cupo de tu cuenta de E-Hentai."
            } else {
                "⚠ Sin tu sesión se baja la copia que enseña la web: de 1280 px de ancho como mucho, y más comprimida. Los originales piden cuenta: entra en e-hentai.org en tu navegador, marca «Usar cookies del navegador» (con Chrome o Edge en Windows, un cookies.txt en Ajustes) y analiza otra vez."
            },
        ),
        Lang::En => format!(
            "ℹ {} — {}, uploaded by {} on {}, rated {}\n{n} {}, {peso} the originals · {etiquetas}\n{}",
            d.titulo, d.categoria, d.subida_por, d.fecha, d.nota,
            segun(n, "photo", "photos"),
            if con_sesion {
                "✔ With your session you get the originals. Each one uses up some of your E-Hentai account's quota."
            } else {
                "⚠ Without your session you get the copy the site shows: 1280 px wide at most, and more compressed. The originals need an account: sign in to e-hentai.org on your browser, tick «Use browser cookies» (with Chrome or Edge on Windows, a cookies.txt in Settings) and analyze again."
            },
        ),
    }
}

/// Las dos versiones de una foto de E-Hentai, para el globo de su ficha.
pub fn eh_foto(lang: Lang, f: &crate::ehentai::Foto) -> String {
    let v = |i: &crate::ehentai::Imagen| format!("{}×{} · {}", i.ancho, i.alto, crate::hf::tam_legible(i.bytes));
    match (&f.original, lang) {
        (Some(o), _) => format!("{}\nOriginal: {}\nWeb: {}", f.nombre, v(o), v(&f.web)),
        (None, _) => format!("{}\nOriginal: {}", f.nombre, v(&f.web)),
    }
}

/// Por qué una foto de E-Hentai se ha guardado reducida.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EhReducida {
    SinSesion,
    SesionNoVale,
    /// Lo que ha contestado el sitio.
    Dice(String),
}

pub fn eh_reducida(lang: Lang, web: &crate::ehentai::Imagen, original: &crate::ehentai::Imagen, m: &EhReducida) -> String {
    // Con el peso: hay fotos en las que las dos versiones miden lo mismo.
    let v = |i: &crate::ehentai::Imagen| format!("{}×{}, {}", i.ancho, i.alto, crate::hf::tam_legible(i.bytes));
    let (web, original) = (v(web), v(original));
    match (lang, m) {
        (Lang::Es, EhReducida::SinSesion) => format!("E-Hentai: guardada la copia de la web ({web}). El original ({original}) pide tu cuenta de e-hentai.org: cookies del navegador, o un cookies.txt en Ajustes."),
        (Lang::En, EhReducida::SinSesion) => format!("E-Hentai: saved the site's copy ({web}). The original ({original}) needs your e-hentai.org account: browser cookies, or a cookies.txt in Settings."),
        (Lang::Es, EhReducida::SesionNoVale) => format!("E-Hentai: guardada la copia de la web ({web}). Tu sesión no vale para el original ({original}): vuelve a entrar en e-hentai.org (y exporta otra vez el cookies.txt, si usas uno)."),
        (Lang::En, EhReducida::SesionNoVale) => format!("E-Hentai: saved the site's copy ({web}). Your session is not valid for the original ({original}): sign in to e-hentai.org again (and export the cookies.txt again, if you use one)."),
        (Lang::Es, EhReducida::Dice(t)) => format!("E-Hentai: guardada la copia de la web ({web}). No ha dado el original ({original}): {t}"),
        (Lang::En, EhReducida::Dice(t)) => format!("E-Hentai: saved the site's copy ({web}). It did not give the original ({original}): {t}"),
    }
}

/// Por qué no se ha podido leer una página de E-Hentai.
pub fn eh_fallo(lang: Lang, f: &crate::ehentai::Fallo) -> String {
    use crate::ehentai::Fallo;
    match (lang, f) {
        (Lang::Es, Fallo::Cupo) => "Se ha agotado el cupo de imágenes de E-Hentai para tu conexión o tu cuenta. Se recupera solo con las horas; insistir no ayuda.".into(),
        (Lang::En, Fallo::Cupo) => "The E-Hentai image quota for your connection or account has run out. It comes back on its own over the hours; insisting does not help.".into(),
        (Lang::Es, Fallo::Vetado(t)) => format!("E-Hentai ha vetado tu conexión un rato por demasiadas páginas seguidas. Dice: «{t}»"),
        (Lang::En, Fallo::Vetado(t)) => format!("E-Hentai has blocked your connection for a while for too many pages in a row. It says: “{t}”"),
        (Lang::Es, Fallo::Aviso) => "Esta galería lleva un aviso de contenido que hay que aceptar en la propia web. Ábrela en tu navegador con tu cuenta, elige no volver a avisar y analiza otra vez con «Usar cookies del navegador».".into(),
        (Lang::En, Fallo::Aviso) => "This gallery has a content warning that must be accepted on the site itself. Open it in your browser with your account, choose not to be warned again and analyze again with «Use browser cookies».".into(),
        (Lang::Es, Fallo::Menores) => "Esta galería está etiquetada como sexualización de menores. Todo Downloader no la lista ni la descarga.".into(),
        (Lang::En, Fallo::Menores) => "This gallery is tagged as sexualising minors. Todo Downloader neither lists nor downloads it.".into(),
        (Lang::Es, Fallo::Otro(t)) => format!("E-Hentai no ha dado lo que se le pedía: {t}"),
        (Lang::En, Fallo::Otro(t)) => format!("E-Hentai did not give what was asked: {t}"),
    }
}

/// En qué punto va la lectura de un perfil de Threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaseThreads<'a> {
    /// Pidiendo páginas.
    Leyendo,
    /// Tanda acabada, y el perfil sigue: «Cargar más».
    Tanda,
    /// Leído entero.
    Completo,
    /// Threads ha dejado de servir páginas; el motivo, ya traducido.
    Cortado(&'a str),
    /// La página no trae la consulta con la que pedir más.
    SinConsulta,
}

/// El aviso de un perfil de Threads, según cómo va su lectura.
pub fn threads_perfil(
    lang: Lang,
    usuario: &str,
    publicaciones: usize,
    archivos: usize,
    fase: FaseThreads,
    con_sesion: bool,
) -> String {
    let (pubs, arch, ses) = match lang {
        Lang::Es => (
            segun(publicaciones, "publicación", "publicaciones"),
            segun(archivos, "archivo", "archivos"),
            if con_sesion { " (con tu sesión)" } else { "" },
        ),
        Lang::En => (
            segun(publicaciones, "post", "posts"),
            segun(archivos, "file", "files"),
            if con_sesion { " (with your session)" } else { "" },
        ),
    };
    let (p, a) = (publicaciones, archivos);
    match (lang, fase) {
        (Lang::Es, FaseThreads::Completo) if p == 0 && !con_sesion => format!(
            "ℹ @{usuario}: Threads no enseña ninguna publicación de este perfil a visitantes. Si es privado y lo sigues, se lee aquí mismo con tu sesión de threads.com: marca «Usar cookies del navegador» con tu cuenta abierta en ese navegador, o elige un cookies.txt en Ajustes."
        ),
        (Lang::En, FaseThreads::Completo) if p == 0 && !con_sesion => format!(
            "ℹ @{usuario}: Threads shows visitors no posts from this profile. If it is private and you follow it, it is read right here with your threads.com session: tick «Use browser cookies» with your account signed in on that browser, or pick a cookies.txt in Settings."
        ),
        (Lang::Es, FaseThreads::Completo) if p == 0 => {
            format!("ℹ @{usuario}: ni con tu sesión hay publicaciones a la vista en este perfil.")
        }
        (Lang::En, FaseThreads::Completo) if p == 0 => {
            format!("ℹ @{usuario}: not even with your session are there any posts to see on this profile.")
        }
        (Lang::Es, FaseThreads::Completo) => format!("ℹ @{usuario}: perfil completo{ses}: {p} {pubs}, {a} {arch}."),
        (Lang::En, FaseThreads::Completo) => format!("ℹ @{usuario}: whole profile{ses}: {p} {pubs}, {a} {arch}."),
        (Lang::Es, FaseThreads::Leyendo) => format!(
            "ℹ @{usuario}: leyendo el perfil entero{ses}, de 15 en 15 publicaciones y con unos segundos de pausa entre páginas, para no saturar a Threads. Van {p} {pubs} y {a} {arch}."
        ),
        (Lang::En, FaseThreads::Leyendo) => format!(
            "ℹ @{usuario}: reading the whole profile{ses}, 15 posts at a time with a few seconds between pages so as not to overload Threads. {p} {pubs} and {a} {arch} so far."
        ),
        (Lang::Es, FaseThreads::Tanda) => format!(
            "ℹ @{usuario}: van {p} {pubs} y {a} {arch}{ses}, y el perfil sigue: «Cargar más» trae las siguientes (unas 300 cada vez)."
        ),
        (Lang::En, FaseThreads::Tanda) => format!(
            "ℹ @{usuario}: {p} {pubs} and {a} {arch} so far{ses}, and the profile goes on: «Load more» brings the next ones (about 300 at a time)."
        ),
        (Lang::Es, FaseThreads::Cortado(motivo)) => format!(
            "⚠ @{usuario}: van {p} {pubs} y {a} {arch}{ses}, y aquí Threads ha dejado de servir páginas: {motivo} «Cargar más» lo reintenta desde este punto; el capturador (pestaña Capturar → Threads) lee desde tu navegador."
        ),
        (Lang::En, FaseThreads::Cortado(motivo)) => format!(
            "⚠ @{usuario}: {p} {pubs} and {a} {arch} so far{ses}, and here Threads stopped serving pages: {motivo} «Load more» retries from this point; the capturer (Capture tab → Threads) reads from your browser."
        ),
        (Lang::Es, FaseThreads::SinConsulta) => format!(
            "ℹ @{usuario}: {p} {pubs} y {a} {arch}. Esta página de Threads no trae la consulta con la que pedir el resto del perfil (Threads ha cambiado su web): para el resto, el capturador (pestaña Capturar → Threads)."
        ),
        (Lang::En, FaseThreads::SinConsulta) => format!(
            "ℹ @{usuario}: {p} {pubs} and {a} {arch}. This Threads page does not carry the query to ask for the rest of the profile (Threads has changed its site): for the rest, the capturer (Capture tab → Threads)."
        ),
    }
}

/// Por qué Threads ha dejado de servir páginas de un perfil.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotivoThreads<'a> {
    /// Un error HTTP y, si lo dice, lo que dice Meta.
    Http(u16, &'a str),
    Red(&'a str),
    /// Una página en vez de datos.
    NoEsJson,
    /// JSON sin datos, con lo que dice Meta.
    Meta(&'a str),
}

/// El motivo, como frase que acaba en punto: va dentro de `FaseThreads::Cortado`.
pub fn threads_motivo(lang: Lang, m: MotivoThreads) -> String {
    match (lang, m) {
        (Lang::Es, MotivoThreads::Http(429, _)) => {
            "demasiadas peticiones seguidas (HTTP 429). Espera unos minutos antes de seguir.".into()
        }
        (Lang::En, MotivoThreads::Http(429, _)) => {
            "too many requests in a row (HTTP 429). Wait a few minutes before going on.".into()
        }
        (_, MotivoThreads::Http(c, "")) => format!("HTTP {c}."),
        (_, MotivoThreads::Http(c, dice)) => format!("HTTP {c} ({dice})."),
        (Lang::Es, MotivoThreads::Red(e)) => format!("error de red ({e})."),
        (Lang::En, MotivoThreads::Red(e)) => format!("network error ({e})."),
        (Lang::Es, MotivoThreads::NoEsJson) => "ha contestado con una página en vez de datos, que suele ser la de iniciar sesión o una comprobación de seguridad.".into(),
        (Lang::En, MotivoThreads::NoEsJson) => "it answered with a page instead of data, usually the sign-in page or a security check.".into(),
        (Lang::Es, MotivoThreads::Meta("")) => "no ha mandado datos.".into(),
        (Lang::En, MotivoThreads::Meta("")) => "it sent no data.".into(),
        (Lang::Es, MotivoThreads::Meta(dice)) => format!("dice «{dice}»."),
        (Lang::En, MotivoThreads::Meta(dice)) => format!("it says “{dice}”."),
    }
}

/// Por qué la sesión de threads.com del usuario no ha servido, o no estaba.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SesionThreads {
    /// Ni cookies del navegador ni cookies.txt en Ajustes.
    SinConfigurar,
    /// Lo configurado no tiene cookies de threads.com.
    SinCookies,
    /// Con la sesión, Threads tampoco enseña nada.
    NoBasta,
}

/// Lo mismo en una frase corta, para añadir al motivo de un corte.
pub fn threads_sesion_breve(lang: Lang, s: SesionThreads) -> &'static str {
    match (lang, s) {
        (Lang::Es, SesionThreads::SinConfigurar) => "Con tu sesión de threads.com puede que siga: marca «Usar cookies del navegador» o elige un cookies.txt en Ajustes.",
        (Lang::En, SesionThreads::SinConfigurar) => "With your threads.com session it may go on: tick «Use browser cookies» or pick a cookies.txt in Settings.",
        (Lang::Es, SesionThreads::SinCookies) => "La sesión configurada no tiene cookies de threads.com.",
        (Lang::En, SesionThreads::SinCookies) => "The configured session has no threads.com cookies.",
        (Lang::Es, SesionThreads::NoBasta) => "Con tu sesión, tampoco.",
        (Lang::En, SesionThreads::NoBasta) => "Not with your session either.",
    }
}

/// El sustantivo en singular o en plural según la cuenta: «1 archivo», «2 archivos».
fn segun(n: usize, uno: &'static str, varios: &'static str) -> &'static str {
    if n == 1 {
        uno
    } else {
        varios
    }
}

/// Threads no ha servido la página (carcasa de error, sin datos).
pub fn threads_no_servida(lang: Lang) -> String {
    match lang {
        Lang::Es => "Threads no ha servido esa página: el post se ha borrado, la cuenta es privada o Meta no ha tomado la petición por una visita normal. Prueba con el capturador (pestaña Capturar → Threads), que lee desde tu navegador.".into(),
        Lang::En => "Threads did not serve that page: the post was deleted, the account is private, or Meta did not take the request for a normal visit. Try the capturer (Capture tab → Threads), which reads from your browser.".into(),
    }
}

/// El perfil de Threads está tras el muro de inicio de sesión, y lo que ha
/// pasado con la sesión del usuario.
pub fn threads_pide_sesion(lang: Lang, s: SesionThreads) -> String {
    match (lang, s) {
        (Lang::Es, SesionThreads::SinConfigurar) => "Threads no enseña este perfil a quien no ha iniciado sesión. Con tu sesión se lee aquí mismo: marca «Usar cookies del navegador» (arriba) con tu cuenta de threads.com abierta en ese navegador, o elige un cookies.txt en Ajustes. También está el capturador (pestaña Capturar → Threads).".into(),
        (Lang::En, SesionThreads::SinConfigurar) => "Threads does not show this profile to visitors. With your session it is read right here: tick «Use browser cookies» (above) with your threads.com account signed in on that browser, or pick a cookies.txt in Settings. There is also the capturer (Capture tab → Threads).".into(),
        (Lang::Es, SesionThreads::SinCookies) => "Threads no enseña este perfil a quien no ha iniciado sesión, y la sesión configurada no tiene cookies de threads.com: entra en threads.com con tu cuenta en ese navegador (o vuelve a exportar el cookies.txt) y analiza otra vez. También está el capturador (pestaña Capturar → Threads).".into(),
        (Lang::En, SesionThreads::SinCookies) => "Threads does not show this profile to visitors, and the configured session has no threads.com cookies: sign in to threads.com on that browser (or export the cookies.txt again) and analyze again. There is also the capturer (Capture tab → Threads).".into(),
        (Lang::Es, SesionThreads::NoBasta) => "Threads tampoco ha enseñado este perfil con tu sesión: puede que haya caducado (vuelve a entrar en threads.com en el navegador) o que la cuenta sea privada y no la sigas. El capturador (pestaña Capturar → Threads) lee lo que ves en el navegador.".into(),
        (Lang::En, SesionThreads::NoBasta) => "Threads did not show this profile with your session either: it may have expired (sign in to threads.com again in the browser), or the account is private and you do not follow it. The capturer (Capture tab → Threads) reads what you see in the browser.".into(),
    }
}

/// Threads ha respondido con un error HTTP.
pub fn threads_http(lang: Lang, codigo: u16) -> String {
    match (lang, codigo) {
        (Lang::Es, 429) => "Threads ha respondido 429: demasiadas peticiones seguidas desde tu conexión. Espera unos minutos, o usa el capturador (pestaña Capturar → Threads).".into(),
        (Lang::En, 429) => "Threads answered 429: too many requests in a row from your connection. Wait a few minutes, or use the capturer (Capture tab → Threads).".into(),
        (Lang::Es, c) => format!("Threads ha respondido HTTP {c}. Si se repite, usa el capturador (pestaña Capturar → Threads)."),
        (Lang::En, c) => format!("Threads answered HTTP {c}. If it keeps happening, use the capturer (Capture tab → Threads)."),
    }
}

/// Aviso pasajero la primera vez que se guarda una vista previa.
pub fn kemono_previews(lang: Lang, sitio: &str) -> String {
    match lang {
        Lang::Es => format!("{sitio}: originales caídos; guardando vistas previas (…_preview.jpg)"),
        Lang::En => format!("{sitio}: originals down; saving previews (…_preview.jpg)"),
    }
}

/// Línea de versión de gallery-dl en Ajustes.
pub fn galdl_version(lang: Lang, actual: &str, ultima: Option<&str>, desfasado: bool) -> String {
    match (lang, ultima, desfasado) {
        (Lang::Es, Some(u), true) => format!(
            "⚠ Versión {actual}; la última es la {u}. Instagram y otros sitios cambian a menudo y los arreglos llegan en las versiones nuevas: pulsa «Actualizar a la última versión»."
        ),
        (Lang::Es, Some(u), false) => format!("Versión {actual} (la última publicada es la {u})."),
        (Lang::Es, None, _) => format!("Versión {actual}."),
        (Lang::En, Some(u), true) => format!(
            "⚠ Version {actual}; the latest is {u}. Instagram and other sites change often and the fixes ship in new versions: press «Update to latest»."
        ),
        (Lang::En, Some(u), false) => format!("Version {actual} (the latest release is {u})."),
        (Lang::En, None, _) => format!("Version {actual}."),
    }
}

/// Por qué Instagram no ha dado publicaciones, según la ficha del perfil.
pub fn instagram_porque(lang: Lang, ficha: Option<&crate::gallery::FichaInstagram>) -> String {
    let es = lang == Lang::Es;
    let Some(f) = ficha else {
        return if es {
            "Instagram ha aceptado la consulta y no ha dado ninguna publicación, y tampoco ha querido enseñar la ficha del perfil. Ábrelo en el navegador con la misma cuenta: si ahí tampoco se ve, no es cosa de la aplicación; si se ve, espera un rato y vuelve a analizar."
        } else {
            "Instagram accepted the query and gave no posts, and would not show the profile details either. Open it in your browser with the same account: if you cannot see it there, it is not the application; if you can, wait a while and analyze again."
        }
        .to_string();
    };
    if f.privado && f.lo_sigues != Some(true) {
        return if es {
            "Este perfil es PRIVADO, y la cuenta de tus cookies no lo sigue. Instagram solo enseña sus publicaciones a quien ha aceptado."
        } else {
            "This profile is PRIVATE and the account in your cookies does not follow it. Instagram only shows its posts to people it has accepted."
        }
        .to_string();
    }
    match f.publicaciones {
        Some(0) => if es {
            "Instagram dice que este perfil tiene 0 publicaciones: no hay nada que descargar."
        } else {
            "Instagram says this profile has 0 posts: there is nothing to download."
        }
        .to_string(),
        n => {
            let cuantas = match (n, es) {
                (Some(n), true) => format!("Instagram dice que este perfil tiene {n} publicaciones, pero ahora no ha dado ninguna."),
                (Some(n), false) => format!("Instagram says this profile has {n} posts, but it gave none this time."),
                (None, true) => "Instagram enseña la ficha de este perfil, pero no ha dado ninguna publicación.".to_string(),
                (None, false) => "Instagram shows this profile's details, but gave no posts.".to_string(),
            };
            let resto = if es {
                "Tus cookies funcionan: la consulta ha sido aceptada. Ábrelo en el navegador con la misma cuenta. Si ahí tampoco se ven, el perfil está restringido para ti (edad, país o bloqueo). Si se ven, puede ser un freno pasajero por muchas consultas seguidas: espera un rato y vuelve a analizar."
            } else {
                "Your cookies work: the query was accepted. Open it in your browser with the same account. If you cannot see the posts there either, the profile is restricted for you (age, country or a block). If you can, it may be a passing limit after many queries: wait a while and analyze again."
            };
            format!("{cuantas} {resto}")
        }
    }
}

/// Instagram devolvió una lista vacía sin error.
pub fn instagram_vacio(lang: Lang, actual: Option<&str>, ultima: Option<&str>, desfasado: bool) -> String {
    let es = lang == Lang::Es;
    // De la 1.32.17 en adelante, un rechazo de Instagram sale como ERROR. Vacío
    // y sin error es que aceptó la consulta: ni versión ni sesión.
    if actual.is_some_and(|a| !crate::version_anterior(a, "1.32.17")) {
        return if es {
            "Instagram ha aceptado la consulta y no ha dado ninguna publicación de este perfil. No es la versión de gallery-dl ni parecen ser las cookies."
        } else {
            "Instagram accepted the query and gave no posts from this profile. It is not the gallery-dl version, and it does not look like the cookies."
        }
        .to_string();
    }
    let causa = if es {
        "gallery-dl no devolvió nada y terminó sin error. Con Instagram eso suele ser VERSIÓN, no sesión: hasta la 1.32.17 (17 de octubre de 2026), gallery-dl salía así —lista vacía, código 0, sin mensaje— cuando Instagram rechazaba su consulta, y esa misma versión actualizó las consultas de perfil y de publicaciones."
    } else {
        "gallery-dl returned nothing and exited without an error. With Instagram that is usually the VERSION, not the session: up to 1.32.17 (17 October 2026), gallery-dl exited exactly like this — empty list, exit code 0, no message — when Instagram rejected its query, and that same release updated the profile and posts queries."
    };
    let version = match (actual, ultima) {
        (Some(a), Some(u)) if desfasado => {
            if es {
                format!("\n⚠ Tu gallery-dl es la {a} y la última es la {u}: ve a Ajustes → Motores y pulsa «Actualizar a la última versión», y vuelve a analizar.")
            } else {
                format!("\n⚠ Your gallery-dl is {a} and the latest is {u}: go to Settings → Engines, press «Update to latest», and analyze again.")
            }
        }
        (Some(a), Some(_)) => {
            if es {
                format!("\nTu gallery-dl ({a}) está al día, así que aquí sí toca mirar la sesión: abre Instagram en el navegador elegido en Ajustes y comprueba que sigue iniciada, o exporta un cookies.txt nuevo.")
            } else {
                format!("\nYour gallery-dl ({a}) is up to date, so here it is the session: open Instagram in the browser selected in Settings and check you are still logged in, or export a fresh cookies.txt.")
            }
        }
        (Some(a), None) => {
            if es {
                format!("\nTu gallery-dl es la {a}. Si es anterior a la 1.32.17, actualízalo en Ajustes → Motores antes de revisar la sesión.")
            } else {
                format!("\nYour gallery-dl is {a}. If it is older than 1.32.17, update it in Settings → Engines before checking the session.")
            }
        }
        _ => String::new(),
    };
    format!("{causa}{version}")
}

/// Aviso sobre la rejilla mientras gallery-dl espera por límite de peticiones.
pub fn galdl_espera(lang: Lang, hora: &str) -> String {
    let hasta = if hora.is_empty() { String::new() } else { format!(" ({hora})") };
    match lang {
        Lang::Es => format!(
            "⏳ El sitio ha limitado las peticiones y gallery-dl espera hasta que se abra la ventana{hasta}; después sigue solo. Lo que ya ves se puede encolar mientras tanto. «Detener» corta la espera."
        ),
        Lang::En => format!(
            "⏳ The site rate-limited the requests and gallery-dl is waiting for the window to reopen{hasta}; it then carries on by itself. What you see can be queued meanwhile. «Stop» ends the wait."
        ),
    }
}

/// El listado se cortó por inactividad.
pub fn listado_cortado(lang: Lang, minutos: u64) -> String {
    match lang {
        Lang::Es => format!(
            "⚠ El listado se ha cortado: gallery-dl pasó {minutos} minutos sin entregar nada ni anunciar ninguna espera. Lo que ya aparece en la rejilla es válido y se puede encolar; el resto del perfil no se ha listado. Vuelve a analizar más tarde, o pega la URL en Descargas para bajar el perfil entero."
        ),
        Lang::En => format!(
            "⚠ The listing was cut short: gallery-dl spent {minutos} minutes without delivering anything or announcing a wait. What is already in the grid is valid and can be queued; the rest of the profile was not listed. Analyze again later, or paste the URL into Downloads to fetch the whole profile."
        ),
    }
}

/// gallery-dl entregó parte del perfil y terminó con error.
pub fn listado_incompleto(lang: Lang, ultima: &str, pista: &str) -> String {
    let ultima: String = ultima.chars().take(220).collect();
    let pista = if pista.is_empty() { String::new() } else { format!("\n{pista}") };
    match lang {
        Lang::Es => format!(
            "⚠ La lista puede estar INCOMPLETA: gallery-dl terminó con error después de entregar lo que ves. Lo listado es válido y se puede encolar.\nÚltimo mensaje: {ultima}{pista}"
        ),
        Lang::En => format!(
            "⚠ The list may be INCOMPLETE: gallery-dl ended with an error after delivering what you see. What is listed is valid and can be queued.\nLast message: {ultima}{pista}"
        ),
    }
}

/// X devolvió una lista vacía sin error.
pub fn x_vacio(lang: Lang, actual: Option<&str>, ultima: Option<&str>, desfasado: bool) -> String {
    let es = lang == Lang::Es;
    let causa = if es {
        "gallery-dl no devolvió nada y terminó sin error. En X tiene tres causas posibles: el perfil no tiene imágenes ni vídeos propios (solo texto o solo retuits), gallery-dl está desactualizado —X cambia sus consultas cada pocas semanas—, o la sesión no es de x.com. Sin sesión, las versiones actuales no devuelven una lista vacía: dicen «authenticated cookies needed»."
    } else {
        "gallery-dl returned nothing and exited without an error. On X there are three possible causes: the profile has no images or videos of its own (text or retweets only), gallery-dl is outdated —X changes its queries every few weeks— or the session is not an x.com one. Without a session, current versions do not return an empty list: they say «authenticated cookies needed»."
    };
    let version = match (actual, ultima) {
        (Some(a), Some(u)) if desfasado => {
            if es {
                format!("\n⚠ Tu gallery-dl es la {a} y la última es la {u}: actualízalo en Ajustes → Motores y vuelve a analizar.")
            } else {
                format!("\n⚠ Your gallery-dl is {a} and the latest is {u}: update it in Settings → Engines and analyze again.")
            }
        }
        (Some(a), _) => {
            if es {
                format!("\nTu gallery-dl es la {a}. Si el perfil sí tiene imágenes, abre x.com en el navegador elegido en Ajustes y comprueba que la sesión sigue iniciada.")
            } else {
                format!("\nYour gallery-dl is {a}. If the profile does have images, open x.com in the browser selected in Settings and check you are still signed in.")
            }
        }
        _ => String::new(),
    };
    format!("{causa}{version}")
}

pub fn kemono_encontrados(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es if n == 1 => "1 creador".into(),
        Lang::Es => format!("{n} creadores (los más seguidos primero)"),
        Lang::En if n == 1 => "1 creator".into(),
        Lang::En => format!("{n} creators (most followed first)"),
    }
}

pub fn kemono_favoritos(lang: Lang, n: u64) -> String {
    match lang {
        Lang::Es => format!("♥ {n}"),
        Lang::En => format!("♥ {n}"),
    }
}

pub fn booru_found(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es if n == 1 => "🔍 1 resultado".into(),
        Lang::Es => format!("🔍 {n} resultados"),
        Lang::En if n == 1 => "🔍 1 result".into(),
        Lang::En => format!("🔍 {n} results"),
    }
}

/// Cuántas imágenes indexó el pase de fondos.
pub fn bg_found(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es if n == 1 => "1 imagen encontrada".into(),
        Lang::Es => format!("{n} imágenes encontradas"),
        Lang::En if n == 1 => "1 image found".into(),
        Lang::En => format!("{n} images found"),
    }
}

/// Minutos entre cambios, con el singular resuelto.
pub fn bg_minutes(lang: Lang, m: u32) -> String {
    match lang {
        Lang::Es if m == 1 => "cada minuto".into(),
        Lang::Es => format!("cada {m} min"),
        Lang::En if m == 1 => "every minute".into(),
        Lang::En => format!("every {m} min"),
    }
}


/// Avisos del listado de Hugging Face.
///
/// Usa el idioma global (`lang()`) porque quien los construye es una tarea de
/// fondo, que no tiene los ajustes a mano.
pub fn hf_aviso(a: &crate::hf::Aviso) -> String {
    let es = lang() == Lang::Es;
    match a {
        crate::hf::Aviso::FormatoDuplicado { safetensors, bin } => {
            if es {
                format!(
                    "Este repositorio trae los MISMOS pesos dos veces: {safetensors} en \
                     .safetensors y {bin} en .bin. Están marcados solo los .safetensors, que \
                     son el formato moderno y el que no ejecuta código al cargarse. Bajar los \
                     dos sería duplicar la descarga para nada."
                )
            } else {
                format!(
                    "This repository ships the SAME weights twice: {safetensors} as \
                     .safetensors and {bin} as .bin. Only the .safetensors are ticked — \
                     they are the modern format and the one that does not execute code when \
                     loaded. Downloading both would duplicate the transfer for nothing."
                )
            }
        }
        crate::hf::Aviso::ConLicencia(modo) => {
            let manual = modo == "manual";
            if es {
                format!(
                    "MODELO CON LICENCIA. Hugging Face deja ver la lista de archivos, pero no \
                     descargarlos hasta que aceptes sus condiciones. Abre la página del modelo \
                     en el navegador, pulsa «Agree and access repository», y pon en Ajustes el \
                     token de ESA MISMA cuenta.{}",
                    if manual {
                        " La aprobación es manual: la revisa una persona y puede tardar."
                    } else {
                        ""
                    }
                )
            } else {
                format!(
                    "GATED MODEL. Hugging Face lets you see the file list but will not serve \
                     the files until you accept its terms. Open the model page in your browser, \
                     press «Agree and access repository», and set the token of THAT SAME account \
                     in Settings.{}",
                    if manual {
                        " Approval is manual: a person reviews it and it can take a while."
                    } else {
                        ""
                    }
                )
            }
        }
        crate::hf::Aviso::Cuantizaciones(qs) => {
            let lista = qs.join(", ");
            if es {
                format!(
                    "Hay varias cuantizaciones GGUF y son ALTERNATIVAS: se elige una, no \
                     todas. Disponibles: {lista}. Ninguna viene marcada a propósito; a más \
                     bits, más calidad y más tamaño."
                )
            } else {
                format!(
                    "This repository offers several GGUF quantisations, and they are \
                     ALTERNATIVES — you pick one, not all of them. Available: {lista}. \
                     None is ticked on purpose; more bits means better quality and a bigger file."
                )
            }
        }
    }
}

/// Cuántos perfiles de artista se han encontrado.
pub fn art_found(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es if n == 1 => "1 artista encontrado".into(),
        Lang::Es => format!("{n} artistas encontrados"),
        Lang::En if n == 1 => "1 artist found".into(),
        Lang::En => format!("{n} artists found"),
    }
}

/// Posts de ESE personaje que son de ESE artista.
pub fn art_posts(lang: Lang, n: u32) -> String {
    match lang {
        Lang::Es if n == 1 => "1 post de este personaje".into(),
        Lang::Es => format!("{n} posts de este personaje"),
        Lang::En if n == 1 => "1 post of this character".into(),
        Lang::En => format!("{n} posts of this character"),
    }
}


/// Profundidad de la cosecha, en páginas.
pub fn art_depth(lang: Lang, n: u32) -> String {
    match lang {
        Lang::Es if n == 1 => "1 página (~100 posts)".into(),
        Lang::Es => format!("{n} páginas (~{} posts)", n * 100),
        Lang::En if n == 1 => "1 page (~100 posts)".into(),
        Lang::En => format!("{n} pages (~{} posts)", n * 100),
    }
}

/// Progreso de la cosecha, para que una espera larga no parezca un cuelgue.
pub fn art_page(lang: Lang, p: u32, total: u32) -> String {
    match lang {
        Lang::Es => format!("página {p} de {total}"),
        Lang::En => format!("page {p} of {total}"),
    }
}

pub fn booru_error(lang: Lang, e: &str) -> String {
    match lang {
        Lang::Es => format!("Búsqueda fallida: {e}"),
        Lang::En => format!("Search failed: {e}"),
    }
}

pub fn torrent_error(lang: Lang, e: &str) -> String {
    match lang {
        Lang::Es => format!("Error de torrent: {e}"),
        Lang::En => format!("Torrent error: {e}"),
    }
}

pub fn profile_analyzed(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es if n == 1 => "Perfil analizado: 1 publicación encontrada".into(),
        Lang::Es => format!("Perfil analizado: {n} publicaciones encontradas"),
        Lang::En if n == 1 => "Profile analyzed: 1 post found".into(),
        Lang::En => format!("Profile analyzed: {n} posts found"),
    }
}

pub fn profile_error(lang: Lang, e: &str) -> String {
    match lang {
        Lang::Es => format!("Error analizando perfil: {e}"),
        Lang::En => format!("Error analyzing profile: {e}"),
    }
}

pub fn install_error(lang: Lang, tool: &str, e: &str) -> String {
    match lang {
        Lang::Es => format!("Error instalando {tool}: {e}"),
        Lang::En => format!("Error installing {tool}: {e}"),
    }
}

pub fn added_to_queue(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es if n == 1 => "1 publicación añadida a la cola".into(),
        Lang::Es => format!("{n} publicaciones añadidas a la cola"),
        Lang::En if n == 1 => "1 post added to the queue".into(),
        Lang::En => format!("{n} posts added to the queue"),
    }
}

pub fn add_selected(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es => format!("➕  Añadir {n} a la cola"),
        Lang::En => format!("➕  Add {n} to queue"),
    }
}

pub fn posts_summary(lang: Lang, total: usize, vids: usize, imgs: usize) -> String {
    match lang {
        Lang::Es => format!(
            "{total} {} · 🎬 {vids} {} · 🖼 {imgs} de imágenes",
            segun(total, "publicación", "publicaciones"),
            segun(vids, "vídeo", "vídeos")
        ),
        Lang::En => format!(
            "{total} {} · 🎬 {vids} {} · 🖼 {imgs} {}",
            segun(total, "post", "posts"),
            segun(vids, "video", "videos"),
            segun(imgs, "image post", "image posts")
        ),
    }
}

pub fn read_error(lang: Lang, path: &str) -> String {
    match lang {
        Lang::Es => format!("No se pudo leer {path}"),
        Lang::En => format!("Could not read {path}"),
    }
}

pub fn invalid_json(lang: Lang, e: &str) -> String {
    match lang {
        Lang::Es => format!("JSON inválido: {e}"),
        Lang::En => format!("Invalid JSON: {e}"),
    }
}

/// Cuántos elementos esconde el filtro de imágenes/vídeos.
pub fn hidden_by_filter(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es if n == 1 => "(1 oculto por el filtro)".into(),
        Lang::Es => format!("({n} ocultos por el filtro)"),
        _ => format!("({n} hidden by the filter)"),
    }
}

pub fn cola_acabada(lang: Lang, bien: usize, mal: usize) -> String {
    let (uno_b, uno_m) = (bien == 1, mal == 1);
    match (lang, mal) {
        (Lang::Es, 0) => format!("Cola terminada: {bien} {}.", if uno_b { "descargada" } else { "descargadas" }),
        (Lang::Es, _) => format!("Cola terminada: {bien} {} y {mal} {}.", if uno_b { "descargada" } else { "descargadas" }, if uno_m { "con error" } else { "con errores" }),
        (_, 0) => format!("Queue finished: {bien} downloaded."),
        _ => format!("Queue finished: {bien} downloaded and {mal} failed."),
    }
}

pub fn zip_abierto(lang: Lang, n: usize, carpeta: &str) -> String {
    match lang {
        Lang::Es => format!("ZIP descomprimido: {n} {} en {carpeta}", if n == 1 { "archivo" } else { "archivos" }),
        _ => format!("ZIP extracted: {n} {} in {carpeta}", if n == 1 { "file" } else { "files" }),
    }
}

pub fn zip_mal(lang: Lang, e: &str) -> String {
    match lang {
        Lang::Es => format!("No se ha podido descomprimir el ZIP (se conserva): {e}"),
        _ => format!("The ZIP could not be extracted (it is kept): {e}"),
    }
}

pub fn fuera_de_hora(lang: Lang, desde: &str) -> String {
    match lang {
        Lang::Es => format!("Fuera del horario de descarga: la cola sigue sola a las {desde}."),
        _ => format!("Outside the download hours: the queue carries on by itself at {desde}."),
    }
}

pub fn fuera_de_hora_lento(lang: Lang, kbps: u32, desde: &str) -> String {
    match lang {
        Lang::Es => format!("Fuera del horario de descarga: a {kbps} KB/s hasta las {desde}."),
        _ => format!("Outside the download hours: at {kbps} KB/s until {desde}."),
    }
}

pub fn repetidas(lang: Lang, n: usize) -> String {
    match (lang, n) {
        (Lang::Es, 1) => "Un enlace de la cola ya lo habías bajado.".into(),
        (Lang::Es, _) => format!("{n} enlaces de la cola ya los habías bajado."),
        (_, 1) => "You had already downloaded one link in the queue.".into(),
        _ => format!("You had already downloaded {n} links in the queue."),
    }
}

pub fn ya_bajado(lang: Lang, dias: u32) -> String {
    match (lang, dias) {
        (Lang::Es, 0) => "ya bajado hoy ·".into(),
        (Lang::Es, 1) => "ya bajado ayer ·".into(),
        (Lang::Es, _) => format!("ya bajado hace {dias} días ·"),
        (_, 0) => "already downloaded today ·".into(),
        (_, 1) => "already downloaded yesterday ·".into(),
        _ => format!("already downloaded {dias} days ago ·"),
    }
}

pub fn historial_nota(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es => format!("{n} recordados, solo en este ordenador. De cada enlace se guarda una huella y el día, no el enlace. Sin marcar, tampoco se apunta lo que baja gallery-dl."),
        _ => format!("{n} remembered, only on this computer. A fingerprint and the date are kept for each link, not the link. When off, what gallery-dl downloads is not recorded either."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// «Added 1 links» y «Iniciando 1 descargas» salían en cada descarga
    /// suelta. Un recuento de uno va en singular, y concordado en español.
    #[test]
    fn los_recuentos_de_uno_van_en_singular() {
        assert_eq!(added_links(Lang::En, 1), "Added 1 link");
        assert_eq!(added_links(Lang::Es, 1), "Añadido 1 enlace");
        assert_eq!(added_links(Lang::En, 3), "Added 3 links");
        assert_eq!(starting(Lang::En, 1), "Starting 1 download");
        assert_eq!(starting(Lang::Es, 1), "Iniciando 1 descarga");
        assert_eq!(starting(Lang::Es, 2), "Iniciando 2 descargas");
        assert_eq!(files_done(Lang::En, 1), "1 file");
        assert_eq!(added_to_queue(Lang::Es, 1), "1 publicación añadida a la cola");
        assert_eq!(hidden_by_filter(Lang::Es, 1), "(1 oculto por el filtro)");
        assert_eq!(posts_summary(Lang::En, 1, 1, 0), "1 post · 🎬 1 video · 🖼 0 image posts");
        assert_eq!(posts_summary(Lang::Es, 2, 1, 1), "2 publicaciones · 🎬 1 vídeo · 🖼 1 de imágenes");
        assert_eq!(
            threads_perfil(Lang::En, "nasa", 1, 1, FaseThreads::Completo, false),
            "ℹ @nasa: whole profile: 1 post, 1 file."
        );
        assert_eq!(
            threads_perfil(Lang::Es, "nasa", 5, 6, FaseThreads::Completo, true),
            "ℹ @nasa: perfil completo (con tu sesión): 5 publicaciones, 6 archivos."
        );
        let leyendo = threads_perfil(Lang::Es, "nasa", 1, 1, FaseThreads::Leyendo, false);
        assert!(leyendo.ends_with("Van 1 publicación y 1 archivo."), "{leyendo}");
        assert_eq!(galdl_edad(Lang::En, 0, false), "Downloaded less than a day ago.");
        assert_eq!(galdl_edad(Lang::Es, 1, false), "Descargado hace 1 día.");
        // Un lote de Kemono son las publicaciones pedidas, tengan archivos o no
        let r = kemono_resumen(Lang::En, "Kemono", "godotengine", 102, 1, 0, false);
        assert!(r.contains("(posts 1–50,"), "{r}");
        let r = kemono_resumen(Lang::En, "Kemono", "godotengine", 102, 3, 2, false);
        assert!(r.contains("(posts 101–102,"), "{r}");
        // Ni un «(s)» de compromiso
        for l in [Lang::Es, Lang::En] {
            for n in [1, 2] {
                assert!(!list_cleared(l, n).contains("(s)"), "{}", list_cleared(l, n));
                assert!(!host_resolved(l, n).contains("(s)"), "{}", host_resolved(l, n));
            }
        }
    }
}
