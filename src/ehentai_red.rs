//! La parte de E-Hentai que toca la red y la cola. Lo que se lee de sus
//! páginas, y por qué se hace así, está en `ehentai.rs`.

use super::*;
use ehentai::{Fallo, Foto, Galeria};
use std::sync::Mutex;

/// Fotos por las que la rejilla pregunta a la vez. Pocas a propósito: al bajar
/// deprisa por ella, las que solo pasan de largo no hacen cola delante de las
/// que se han quedado a la vista.
pub const INFO_A_LA_VEZ: usize = 2;

/// Lo que lee la rejilla de una foto que se está viendo.
pub struct Info {
    pub foto: Foto,
    /// ¿Se bajará el original? Es de lo que hay que enseñar la resolución.
    pub con_sesion: bool,
}

/// Espera el turno: UNA página de E-Hentai por segundo, entre todo lo que haga
/// la aplicación. El sitio veta la IP «for excessive pageloads», y con varias
/// descargas a la vez y la rejilla preguntando, sin esto se iría de ritmo.
async fn turno() {
    static ULTIMA: tokio::sync::Mutex<Option<Instant>> = tokio::sync::Mutex::const_new(None);
    let mut ultima = ULTIMA.lock().await;
    if let Some(falta) = ultima.and_then(|u| Duration::from_secs(1).checked_sub(u.elapsed())) {
        tokio::time::sleep(falta).await;
    }
    *ultima = Some(Instant::now());
}

/// Pide una página de e-hentai.org, con la sesión si la hay.
async fn pagina(client: &reqwest::Client, url: &str, cookie: &str) -> Result<String, Fallo> {
    turno().await;
    let mut req = client.get(url).timeout(Duration::from_secs(40));
    if !cookie.is_empty() {
        req = req.header(reqwest::header::COOKIE, cookie);
    }
    let resp = req.send().await.map_err(|e| Fallo::Otro(e.to_string()))?;
    let estado = resp.status();
    let html = resp.text().await.map_err(|e| Fallo::Otro(e.to_string()))?;
    if estado.is_success() {
        return Ok(html);
    }
    Err(match ehentai::motivo(&html) {
        Fallo::Otro(t) => Fallo::Otro(format!("HTTP {} {t}", estado.as_u16()).trim().to_string()),
        otro => otro,
    })
}

/// La sesión de e-hentai.org del usuario, o vacío si no ha iniciado ninguna.
///
/// Se recuerda cinco minutos: la pide cada fila de la cola, y leer Firefox es
/// copiar su base y abrirla.
async fn sesion(cookies: &[String]) -> String {
    type Memoria = Option<(Instant, Vec<String>, String)>;
    static MEMORIA: Mutex<Memoria> = Mutex::new(None);
    if let Some((cuando, de, valor)) = MEMORIA.lock().ok().and_then(|m| m.clone()) {
        if de == cookies && cuando.elapsed().as_secs() < 300 {
            return valor;
        }
    }
    let valor = sesion_nativa("e-hentai.org", cookies).await.filter(|c| ehentai::con_sesion(c)).unwrap_or_default();
    if let Ok(mut m) = MEMORIA.lock() {
        *m = Some((Instant::now(), cookies.to_vec(), valor.clone()));
    }
    valor
}

/// Lista una galería en la rejilla, página a página. Si lo que se ha pegado es
/// UNA foto, se abre su galería con esa foto ya marcada.
pub async fn listar(
    client: reqwest::Client,
    url: String,
    cookies: Vec<String>,
    tx: UnboundedSender<Ev>,
    epoch: u64,
    cancelar: Arc<AtomicBool>,
) {
    if let Err(f) = listar_galeria(&client, &url, &cookies, &tx, epoch, &cancelar).await {
        let _ = tx.send(Ev::GalleryError(i18n::eh_fallo(i18n::lang(), &f), epoch));
    }
    let _ = tx.send(Ev::GalleryDone(epoch));
}

async fn listar_galeria(
    client: &reqwest::Client,
    url: &str,
    cookies: &[String],
    tx: &UnboundedSender<Ev>,
    epoch: u64,
    cancelar: &AtomicBool,
) -> Result<(), Fallo> {
    let lang = i18n::lang();
    let cookie = sesion(cookies).await;
    let (galeria, marcada): (Galeria, u32) = match ehentai::galeria(url) {
        Some(g) => (g, 0),
        None => {
            let html = pagina(client, url, &cookie).await?;
            let g = ehentai::galeria_de_foto(&html).ok_or_else(|| ehentai::motivo(&html))?;
            (g, ehentai::posicion(url))
        }
    };
    let api = client.post(ehentai::URL_API).json(&galeria.peticion()).timeout(Duration::from_secs(40));
    let resp = api.send().await.map_err(|e| Fallo::Otro(e.to_string()))?;
    let json = resp.text().await.map_err(|e| Fallo::Otro(e.to_string()))?;
    let datos = ehentai::leer_datos(&json).map_err(Fallo::Otro)?;
    if datos.de_menores() {
        return Err(Fallo::Menores);
    }
    let aviso = |corte: Option<&Fallo>| {
        let mut texto = i18n::eh_galeria(lang, &datos, !cookie.is_empty());
        if let Some(f) = corte {
            texto = format!("⚠ {}\n{texto}", i18n::eh_fallo(lang, f));
        }
        let _ = tx.send(Ev::GalleryNotice(texto, epoch));
    };
    aviso(None);

    let mut vistas = std::collections::HashSet::new();
    for p in 0.. {
        if cancelar.load(Ordering::Relaxed) {
            return Ok(());
        }
        let html = match pagina(client, &galeria.url_pagina(p), &cookie).await {
            Ok(h) => h,
            Err(f) if p > 0 => {
                aviso(Some(&f)); // lo ya listado se queda
                return Ok(());
            }
            Err(f) => return Err(f),
        };
        let mut fichas = ehentai::leer_lista(&html);
        if fichas.is_empty() && p == 0 {
            return Err(ehentai::motivo(&html));
        }
        // Una página más allá de la última repite la última.
        fichas.retain(|f| vistas.insert(f.n));
        if fichas.is_empty() || cancelar.load(Ordering::Relaxed) {
            break;
        }
        let primera = vistas.len() - fichas.len();
        let items = fichas
            .iter()
            .map(|f| gallery::GalleryItem {
                url: f.url.clone(),
                filename: ehentai::nombre_en_disco(f.n, &f.nombre),
                ext: ehentai::extension(&f.nombre).unwrap_or_else(|| "jpg".into()),
                post_id: galeria.gid.to_string(),
                index_in_post: f.n,
                count_in_post: datos.fotos,
                author: datos.titulo.clone(),
                description: f.nombre.clone(),
                date: datos.fecha.clone(),
                post_url: galeria.url_pagina(0),
                selected: f.n == marcada,
                ..Default::default()
            })
            .collect();
        let _ = tx.send(Ev::GalleryResults(items, p + 1, epoch));
        tokio::spawn(miniaturas(client.clone(), fichas, primera, tx.clone(), epoch));
        if vistas.len() as u32 >= datos.fotos {
            break;
        }
    }
    Ok(())
}

/// Las miniaturas de una página de la galería: una sola imagen para todas,
/// que se baja una vez y se recorta.
async fn miniaturas(
    client: reqwest::Client,
    fichas: Vec<ehentai::Ficha>,
    primera: usize,
    tx: UnboundedSender<Ev>,
    epoch: u64,
) {
    /// Qué recorte va en qué ficha de la rejilla.
    type Trozos = Vec<(usize, (u32, u32, u32))>;
    let mut tiras: Vec<(String, Trozos)> = Vec::new();
    for (i, f) in fichas.into_iter().enumerate() {
        match tiras.iter_mut().find(|(u, _)| *u == f.tira) {
            Some((_, v)) => v.push((primera + i, f.recorte)),
            None if !f.tira.is_empty() => tiras.push((f.tira, vec![(primera + i, f.recorte)])),
            None => {}
        }
    }
    for (url, trozos) in tiras {
        let _permiso = thumb_gate().acquire().await.ok();
        let Ok(resp) = client.get(&url).timeout(Duration::from_secs(40)).send().await else { continue };
        let Ok(bytes) = resp.bytes().await else { continue };
        let tx = tx.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let Ok(tira) = image::load_from_memory(&bytes) else { return };
            for (idx, (x, ancho, alto)) in trozos {
                if x >= tira.width() || ancho == 0 || alto == 0 {
                    continue;
                }
                let trozo = tira.crop_imm(x, 0, ancho, alto).to_rgba8();
                let (w, h) = trozo.dimensions();
                let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], trozo.as_raw());
                let _ = tx.send(Ev::GalleryThumb(idx, img, epoch));
            }
        })
        .await;
    }
}

/// Resolución y peso de una foto que está a la vista: solo los da su página.
///
/// Tras un veto o el cupo agotado no se pregunta más durante diez minutos: son
/// un adorno de la rejilla, e insistir alarga el castigo.
///
/// Contesta SIEMPRE, con o sin datos: la rejilla lleva la cuenta de lo que
/// tiene pendiente para no preguntar por más de `INFO_A_LA_VEZ`.
pub async fn informar(
    client: reqwest::Client,
    idx: usize,
    url: String,
    cookies: Vec<String>,
    tx: UnboundedSender<Ev>,
    epoch: u64,
    cancelar: Arc<AtomicBool>,
) {
    static CALLADO: Mutex<Option<Instant>> = Mutex::new(None);
    let responder = |info: Option<Box<Info>>| {
        let _ = tx.send(Ev::GalleryInfo(idx, info, epoch));
    };
    let callado = CALLADO.lock().ok().and_then(|c| *c).is_some_and(|c| c.elapsed().as_secs() < 600);
    if cancelar.load(Ordering::Relaxed) || callado {
        return responder(None);
    }
    let cookie = sesion(&cookies).await;
    match pagina(&client, &url, &cookie).await.and_then(|h| ehentai::leer_foto(&h)) {
        Ok(foto) => responder(Some(Box::new(Info { foto, con_sesion: !cookie.is_empty() }))),
        Err(f @ (Fallo::Cupo | Fallo::Vetado(_))) => {
            if let Ok(mut c) = CALLADO.lock() {
                *c = Some(Instant::now());
            }
            let _ = tx.send(Ev::GalleryNotice(format!("⚠ {}", i18n::eh_fallo(i18n::lang(), &f)), epoch));
            responder(None);
        }
        Err(_) => responder(None),
    }
}

/// Por qué no se ha podido abrir un original.
enum SinOriginal {
    /// La sesión no vale: manda a la página de entrar.
    Sesion,
    /// Lo que ha contestado el sitio (cupo, GP…).
    Dice(String),
}

/// Sigue «Download original» hasta el archivo. La sesión solo va a
/// e-hentai.org: el archivo lo sirve otro servidor, y su dirección ya lleva
/// firma. Devuelve la dirección y la cookie con la que pedirla.
async fn abrir_original(url: &str, cookie: &str) -> Result<(String, String), SinOriginal> {
    let mut url = url.to_string();
    for _ in 0..4 {
        turno().await;
        let resp = cliente_sin_redireccion()
            .get(&url)
            .header(reqwest::header::COOKIE, cookie)
            .send()
            .await
            .map_err(|e| SinOriginal::Dice(e.to_string()))?;
        if resp.status().is_redirection() {
            let destino = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|l| l.to_str().ok())
                .and_then(|l| resp.url().join(l).ok())
                .ok_or_else(|| SinOriginal::Dice("HTTP 302".into()))?;
            if destino.path().contains("bounce_login") {
                return Err(SinOriginal::Sesion);
            }
            let propio = destino.scheme() == "https" && destino.host_str() == Some("e-hentai.org");
            url = destino.to_string();
            if !propio {
                return Ok((url, String::new()));
            }
            continue;
        }
        let es_imagen = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|c| c.to_str().ok())
            .is_some_and(|c| c.starts_with("image/"));
        if resp.status().is_success() && es_imagen {
            return Ok((url, cookie.to_string()));
        }
        let estado = resp.status().as_u16();
        let texto = resp.text().await.unwrap_or_default();
        return Err(SinOriginal::Dice(match ehentai::motivo(&texto) {
            Fallo::Otro(t) if t.is_empty() => format!("HTTP {estado}"),
            f => i18n::eh_fallo(i18n::lang(), &f),
        }));
    }
    Err(SinOriginal::Dice("HTTP 302 ×4".into()))
}

/// Baja una foto: su original con la sesión del usuario, y si no se puede, la
/// que enseña la web, con su anchura en el nombre.
pub async fn descargar(client: &reqwest::Client, spec: DlSpec, tx: &UnboundedSender<Ev>) {
    let lang = i18n::lang();
    let cookie = sesion(&spec.extra_args).await;
    let dir = spec.path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let mut nombre = spec.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let _ = tx.send(Ev::Status(spec.id, Status::Resolving));

    let mut otro_servidor = String::new();
    let mut ultimo = String::new();
    for intento in 1..=MAX_RETRIES as u64 {
        if spec.cancel.load(Ordering::Relaxed) {
            let _ = tx.send(Ev::Status(spec.id, Status::Paused));
            return;
        }
        // Las imágenes las sirven servidores de voluntarios, y alguno no
        // responde. `nl` es el botón de la propia web para pedir otro.
        let url = if otro_servidor.is_empty() { spec.url.clone() } else { format!("{}?nl={otro_servidor}", spec.url) };
        let foto = match pagina(client, &url, &cookie).await.and_then(|h| ehentai::leer_foto(&h)) {
            Ok(f) => f,
            Err(f) => {
                ultimo = i18n::eh_fallo(lang, &f);
                if !matches!(f, Fallo::Otro(_)) {
                    break; // cupo, veto o aviso: insistir no lo arregla
                }
                tokio::time::sleep(Duration::from_millis(1500 * intento)).await;
                continue;
            }
        };
        otro_servidor = foto.otro_servidor.clone();

        // Pegada suelta en Descargas, la fila no sabía cómo se llama.
        let mut base = ehentai::nombre_original(&nombre);
        if ehentai::extension(&base).is_none() {
            base = sanitize_conservando_ext(
                &ehentai::nombre_en_disco(ehentai::posicion(&spec.url), &foto.nombre),
                150,
            );
        }
        let raiz = base.rsplit_once('.').map_or(base.as_str(), |(r, _)| r).to_string();
        let con_ext = |de: &str| format!("{raiz}.{}", ehentai::extension(de).unwrap_or_else(|| "jpg".into()));

        let mut reducida: Option<Option<SinOriginal>> = None;
        let (destino, galleta, nuevo) = match &foto.original {
            None => (foto.web.url.clone(), String::new(), con_ext(&foto.web.url)),
            Some(o) => {
                let abierto = if cookie.is_empty() { Err(None) } else { abrir_original(&o.url, &cookie).await.map_err(Some) };
                match abierto {
                    Ok((u, c)) => (u, c, con_ext(&foto.nombre)),
                    Err(por_que) => {
                        reducida = Some(por_que);
                        let ext = ehentai::extension(&foto.web.url).unwrap_or_else(|| "webp".into());
                        let n = ehentai::nombre_reducido(&base, foto.web.ancho, &ext);
                        (foto.web.url.clone(), String::new(), n)
                    }
                }
            }
        };
        if nuevo != nombre {
            nombre = nuevo;
            let _ = tx.send(Ev::Renamed(spec.id, nombre.clone()));
        }
        let s = DlSpec {
            url: destino,
            page_url: String::new(),
            path: dir.join(&nombre),
            cookie: galleta,
            auth: String::new(),
            conexiones: 1,
            ..spec.clone()
        };
        let _ = tx.send(Ev::Status(spec.id, Status::Downloading));
        match try_http(client, &s, tx).await {
            Ok(HttpOutcome::Done) => {
                if let (Some(por_que), Some(o)) = (reducida, &foto.original) {
                    avisar_reducida(tx, &foto, o, por_que);
                }
                let _ = tx.send(Ev::Status(spec.id, Status::Done));
                return;
            }
            Ok(HttpOutcome::Cancelled) => {
                let _ = tx.send(Ev::Status(spec.id, Status::Paused));
                return;
            }
            Ok(HttpOutcome::Expired(code)) => ultimo = format!("HTTP {code}"),
            Err(e) => ultimo = e.to_string(),
        }
        tokio::time::sleep(Duration::from_millis(1500 * intento)).await;
    }
    let corto: String = ultimo.chars().take(60).collect();
    let _ = tx.send(Ev::ErrorDetail(spec.id, format!("E-Hentai: {ultimo}\n\n{}", spec.url)));
    let _ = tx.send(Ev::Status(spec.id, Status::Error(corto)));
}

/// Una vez por motivo y no por foto: en una galería entera serían cien avisos
/// iguales.
fn avisar_reducida(tx: &UnboundedSender<Ev>, foto: &Foto, original: &ehentai::Imagen, por_que: Option<SinOriginal>) {
    static DICHO: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let motivo = match por_que {
        None => i18n::EhReducida::SinSesion,
        Some(SinOriginal::Sesion) => i18n::EhReducida::SesionNoVale,
        Some(SinOriginal::Dice(t)) => i18n::EhReducida::Dice(t),
    };
    let texto = i18n::eh_reducida(i18n::lang(), foto.web.ancho, &format!("{}×{}", original.ancho, original.alto), &motivo);
    let clave = format!("{motivo:?}");
    if DICHO.lock().is_ok_and(|mut d| !d.contains(&clave) && { d.push(clave); true }) {
        let _ = tx.send(Ev::Toast(texto));
    }
}
