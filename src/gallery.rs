//! Explorador de galerías: listar antes de descargar.
//!
//! Mismo camino que el navegador de boorus: `gallery-dl -j --no-download`
//! vuelca los metadatos de cada archivo SIN bajar nada, se muestran en una
//! rejilla con miniaturas, y el usuario elige qué quiere.
//!
//! La diferencia con Booru es el modelo de datos. En un booru cada post es un
//! archivo; en Instagram o Weibo una publicación puede tener 10 imágenes y un
//! vídeo, así que hace falta saber a qué publicación pertenece cada archivo y
//! qué posición ocupa dentro de ella.
//!
//! POR QUÉ EL PARSEO ES TAN TOLERANTE: cada extractor de gallery-dl nombra los
//! campos a su manera, y algunos devuelven los números como cadena. Instagram
//! usa `post_shortcode`/`num`/`count`; Weibo anida la publicación entera en
//! `status` (ver `de_weibo`). Exigir un esquema concreto haría que el
//! explorador se quedara en blanco en cuanto un extractor cambie una clave.

use serde_json::Value;

/// Un archivo concreto dentro de una publicación.
#[derive(Clone, Debug, Default)]
pub struct GalleryItem {
    /// URL directa al archivo original (lo que se descarga)
    pub url: String,
    /// Nombre sugerido por el extractor, si lo hay
    pub filename: String,
    pub ext: String,
    pub width: u32,
    pub height: u32,
    /// Tamaño en bytes si el extractor lo conoce (a menudo 0)
    pub filesize: u64,
    pub is_video: bool,
    /// Identificador de la publicación: agrupa los archivos de un carrusel
    pub post_id: String,
    /// Posición dentro de la publicación (1-based) y total de archivos en ella
    pub index_in_post: u32,
    pub count_in_post: u32,
    pub author: String,
    pub description: String,
    pub date: String,
    /// URL de la publicación, para reintentar si el enlace de CDN caduca
    pub post_url: String,
    /// Imagen para la previsualización. En un vídeo NO puede ser el propio
    /// archivo (no se decodifica como imagen), así que si el extractor no da
    /// una portada, se queda vacía y la rejilla muestra un marcador.
    pub thumb_url: String,
    /// Pista de audio aparte, cuando la máxima calidad de un vídeo llega en
    /// dos archivos (Threads, por DASH): la descarga baja `url` y esto, y
    /// ffmpeg los junta. Vacía en todo lo demás.
    pub audio_url: String,
    /// Marcado en la rejilla
    pub selected: bool,
}

impl GalleryItem {
    /// ¿Pertenece a un carrusel de varios archivos?
    pub fn is_carousel(&self) -> bool {
        self.count_in_post > 1
    }

    /// Resolución legible, o «—» si el extractor no la aporta.
    pub fn resolution(&self) -> String {
        if self.width > 0 && self.height > 0 {
            format!("{}×{}", self.width, self.height)
        } else {
            "—".into()
        }
    }

    /// Etiqueta de posición dentro de la publicación: «3/10».
    pub fn position(&self) -> String {
        if self.count_in_post > 1 {
            format!("{}/{}", self.index_in_post.max(1), self.count_in_post)
        } else {
            String::new()
        }
    }

    /// Resumen de una línea para la lista.
    pub fn summary(&self) -> String {
        let mut s = String::new();
        if self.is_video {
            s.push_str(if crate::i18n::lang() == crate::i18n::Lang::Es { "VÍDEO  " } else { "VIDEO  " });
        }
        // La resolución solo si se conoce. En un listado de archivos —los
        // pesos de un modelo, por ejemplo— no existe, y un «—» al principio de
        // cada ficha es ruido que empuja lo que sí importa hacia el final.
        if self.width > 0 && self.height > 0 {
            s.push_str(&self.resolution());
        }
        if self.filesize > 0 {
            if !s.is_empty() {
                s.push_str("  ·  ");
            }
            // «3783.0 MB» hay que traducirlo mentalmente; «3.7 GB» no.
            let mb = self.filesize as f64 / 1_048_576.0;
            if mb >= 1024.0 {
                s.push_str(&format!("{:.1} GB", mb / 1024.0));
            } else {
                s.push_str(&format!("{mb:.1} MB"));
            }
        }
        if !self.ext.is_empty() {
            if !s.is_empty() {
                s.push_str("  ·  ");
            }
            s.push_str(&self.ext.to_uppercase());
        }
        let pos = self.position();
        if !pos.is_empty() {
            let del = if crate::i18n::lang() == crate::i18n::Lang::Es { "del post" } else { "in post" };
            s.push_str(&format!("  ·  {pos} {del}"));
        }
        if !self.date.is_empty() {
            // Solo la parte de fecha: la hora no ayuda a decidir qué bajar
            let d = self.date.split(['T', ' ']).next().unwrap_or(&self.date);
            s.push_str(&format!("  ·  {d}"));
        }
        s
    }
}

// ------------------------- Lectura tolerante de campos -------------------------

/// Entero que puede venir como número o como cadena. Varios extractores de
/// booru y de Weibo devuelven `"1080"` en vez de `1080`.
fn num(meta: &Value, keys: &[&str]) -> u64 {
    for k in keys {
        match meta.get(*k) {
            Some(Value::Number(n)) => {
                if let Some(v) = n.as_u64() {
                    return v;
                }
                if let Some(v) = n.as_f64() {
                    if v >= 0.0 {
                        return v as u64;
                    }
                }
            }
            Some(Value::String(s)) => {
                if let Ok(v) = s.trim().parse::<u64>() {
                    return v;
                }
            }
            _ => {}
        }
    }
    0
}

/// Un texto que vive DENTRO de otro objeto: `thumbnail.url`, `image.thumb_url`…
///
/// Hace falta porque no todos los extractores ponen la portada en un campo
/// plano. Patreon la mete dentro de `thumbnail`, y buscarla como texto suelto
/// devolvía vacío sin que nadie se enterara: se acababa bajando el original.
fn anidado(meta: &Value, rutas: &[(&str, &str)]) -> String {
    for (padre, hijo) in rutas {
        if let Some(x) = meta.get(*padre).and_then(|p| p.get(*hijo)).and_then(|x| x.as_str()) {
            if !x.trim().is_empty() {
                return x.trim().to_string();
            }
        }
    }
    String::new()
}

/// Un texto a DOS niveles de profundidad: `file.image_urls.thumbnail`.
///
/// Patreon lo necesita. Su extractor mete en `file` el archivo concreto que se
/// está emitiendo, y ahí dentro `image_urls` trae diez variantes de tamaño.
/// El campo `image` del post, en cambio, es la PORTADA: la misma para los
/// treinta y cinco archivos de la publicación. Leer esa portada es lo que
/// hacía que la rejilla enseñara la misma imagen repetida.
fn anidado2(meta: &Value, raiz: &str, medio: &str, hojas: &[&str]) -> String {
    let Some(obj) = meta.get(raiz).and_then(|r| r.get(medio)) else {
        return String::new();
    };
    for h in hojas {
        if let Some(x) = obj.get(*h).and_then(|x| x.as_str()) {
            if !x.trim().is_empty() {
                return x.trim().to_string();
            }
        }
    }
    String::new()
}

/// Número a tres niveles: `file.metadata.dimensions.w`.
///
/// Es la resolución REAL del archivo. Sin esto, Patreon mostraba 620×749 en
/// todas las fichas —el tamaño de la portada— cuando los originales son de
/// varios miles de píxeles.
fn num3(meta: &Value, ruta: [&str; 3], hoja: &str) -> u64 {
    let mut cur = meta;
    for paso in ruta {
        match cur.get(paso) {
            Some(v) => cur = v,
            None => return 0,
        }
    }
    num(cur, &[hoja])
}

/// Primera cadena no vacía de entre varias claves posibles.
fn text(meta: &Value, keys: &[&str]) -> String {
    for k in keys {
        if let Some(s) = meta.get(*k).and_then(|v| v.as_str()) {
            if !s.trim().is_empty() {
                return s.trim().to_string();
            }
        }
        // Weibo anida parte de los metadatos dentro de `status`
        if let Some(inner) = meta.get("status").and_then(|s| s.get(*k)).and_then(|v| v.as_str()) {
            if !inner.trim().is_empty() {
                return inner.trim().to_string();
            }
        }
    }
    String::new()
}

const VIDEO_EXTS: &[&str] = &["mp4", "mov", "webm", "mkv", "m4v", "avi"];

/// ¿Esa extensión es de vídeo? Lo usa el resolutor nativo de Patreon, que
/// construye sus fichas sin pasar por `parse_listing`.
pub fn es_extension_de_video(ext: &str) -> bool {
    VIDEO_EXTS.contains(&ext)
}

/// Comando de listado: metadatos, sin descargar, paginado.
///
/// `--no-download` es la garantía de que explorar no consume ancho de banda ni
/// escribe nada; `--range` es lo que permite traer de 30 en 30 en vez de
/// esperar a que Instagram entregue un perfil de 2000 publicaciones.
/// Argumentos para listar EN FLUJO: una sola invocación, sin `--range`.
///
/// POR QUÉ ESTO SUSTITUYE A LA PAGINACIÓN. `--range` no salta, FILTRA: para
/// dar la página 10 el extractor recorre otra vez de la 1 a la 9. Con treinta
/// por página y cuarenta páginas encadenadas, llegar al final costaba unas
/// ochocientas veinte unidades de recorrido para mil doscientos elementos, más
/// cuarenta arranques de un binario PyInstaller que descomprime Python cada
/// vez. De ahí que cada tanda tardara más que la anterior.
///
/// `output.jsonl` es la salida por la que se cambia. No está en la ayuda de la
/// línea de comandos, pero su `DataJob` hace esto:
///
/// ```python
/// def out(self, msg):
///     self.file.write(util.json_dumps(msg))
///     self.file.write("\n")
///     self.file.flush()      # por elemento
/// ```
///
/// Es decir: una línea JSON por elemento, volcada en el acto, con la misma
/// tupla `[3, "url", {…}]` que ya entiende `parse_listing`. Un recorrido, y la
/// rejilla se llena según llegan las cosas en vez de por tandas completas.
///
/// Sin tope de elementos a propósito: el botón ■ Parar mata el árbol de
/// procesos, así que quien decide hasta dónde llegar es quien mira la pantalla.
pub fn list_args_flujo(url: &str) -> Vec<String> {
    vec![
        "-j".into(),
        "-o".into(),
        "output.jsonl=true".into(),
        "--no-download".into(),
        "--".into(),
        url.to_string(),
    ]
}

/// Lo que Instagram dice de un perfil en su ficha (`…/usuario/info/`).
#[derive(Debug, Default, PartialEq)]
pub struct FichaInstagram {
    pub publicaciones: Option<u64>,
    pub privado: bool,
    /// ¿Lo sigue la cuenta de la sesión? `None` si no lo dice.
    pub lo_sigues: Option<bool>,
}

/// La ficha, de las líneas de `gallery-dl -j -o output.jsonl=true …/info/`.
pub fn ficha_instagram(lineas: &[String]) -> Option<FichaInstagram> {
    lineas.iter().find_map(|l| {
        let v: Value = serde_json::from_str(l.trim()).ok()?;
        let campos = v.as_array()?;
        // 2 = «directorio», la única entrada que da ese extractor.
        if campos.first()?.as_i64()? != 2 {
            return None;
        }
        let u = campos.last()?.as_object()?;
        // `count_media` lo pone gallery-dl, y vale 0 TAMBIÉN cuando no lo
        // encuentra: un cero suyo no prueba nada. El de Instagram, sí.
        let suyas = u.get("media_count").and_then(Value::as_u64);
        let publicaciones = suyas.or_else(|| u.get("count_media").and_then(Value::as_u64).filter(|n| *n > 0));
        Some(FichaInstagram {
            publicaciones,
            privado: u.get("is_private").and_then(Value::as_bool).unwrap_or(false),
            lo_sigues: u
                .get("friendship_status")
                .and_then(|f| f.get("following"))
                .or_else(|| u.get("followed_by_viewer"))
                .and_then(Value::as_bool),
        })
    })
}

/// Resultado de listar: archivos y, en su caso, URLs que hay que seguir.
#[derive(Debug, Default)]
pub struct Listing {
    pub items: Vec<GalleryItem>,
    /// Entradas de tipo 6 («queue»): gallery-dl dice que esa URL se expande en
    /// otro extractor y que hay que volver a preguntarle por ella.
    pub queued: Vec<String>,
}

/// Parsea la salida de `gallery-dl -j`.
///
/// Devuelve `Err` con el mensaje del extractor cuando el propio gallery-dl
/// informa de un error (por ejemplo Instagram sin sesión válida).
pub fn parse_listing(json: &str) -> Result<Listing, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let arr = root.as_array().ok_or(if crate::i18n::lang() == crate::i18n::Lang::Es {
        "respuesta inesperada de gallery-dl"
    } else {
        "unexpected reply from gallery-dl"
    })?;
    let mut out: Vec<GalleryItem> = Vec::new();
    let mut queued: Vec<String> = Vec::new();

    for entry in arr {
        let Some(fields) = entry.as_array() else { continue };
        let kind = fields.first().and_then(|k| k.as_u64()).unwrap_or(0);
        let Some(meta) = fields.last() else { continue };

        // Error explícito del extractor: se propaga tal cual para que el
        // usuario vea «necesitas cookies» en vez de una rejilla vacía.
        if let Some(err) = meta.get("error").and_then(|e| e.as_str()) {
            let msg = meta.get("message").and_then(|m| m.as_str()).unwrap_or(err);
            return Err(msg.to_string());
        }

        // Tipo 6 = «queue»: no es un archivo, es una URL que gallery-dl delega
        // en otro extractor. Instagram lo usa para los perfiles: el extractor
        // `user` devuelve un puntero a `/posts/` y ahí es donde están las fotos.
        // Sin seguir esta pista, un perfil parece vacío aunque tenga 300 posts.
        if kind == 6 {
            if let Some(u) = fields.get(1).and_then(|u| u.as_str()) {
                if u.starts_with("http") {
                    queued.push(u.to_string());
                }
            }
            continue;
        }

        // Tipo 3 = archivo. El tipo 2 es la entrada de directorio y solo trae
        // metadatos del post; contarla produciría duplicados.
        if kind != 3 {
            continue;
        }
        let Some(url) = fields.get(1).and_then(|u| u.as_str()) else { continue };
        if url.is_empty() {
            continue;
        }
        // `ytdl:…` NO ES UNA URL. Es lo que gallery-dl pone en los vídeos de
        // Instagram con manifiesto DASH (y en X con `videos=ytdl`): un aviso
        // para su propio descargador, que solo funciona dentro del mismo
        // proceso. Se cambia por el enlace directo que viaja en los metadatos;
        // si no lo hay, la ficha no se ofrece, porque encolarla sería encolar
        // un fallo. El listado ya pide `videos=merged` para que no ocurra.
        let directa;
        let url = if url.starts_with("ytdl:") {
            directa = text(meta, &["video_url", "audio_url"]);
            if !directa.starts_with("http") {
                continue;
            }
            directa.as_str()
        } else {
            url
        };

        // PORTADA DE UN VÍDEO DE X, no un archivo suelto.
        //
        // Con `extractor.twitter.previews=true`, X emite el póster de cada
        // vídeo como una ENTRADA APARTE, justo detrás del vídeo. Añadirla como
        // un archivo más llenaría la rejilla de JPEG duplicados y «Marcar
        // todo» se los bajaría. Lo que se quiere es lo contrario: que sea la
        // miniatura del vídeo que la precede, que sin ella salía con un
        // triángulo y sin imagen.
        if text(meta, &["type"]) == "preview" {
            if let Some(anterior) = out.last_mut() {
                if anterior.is_video && anterior.thumb_url.is_empty() {
                    anterior.thumb_url = url.to_string();
                }
            }
            continue;
        }

        let ext = text(meta, &["extension"]).to_ascii_lowercase();
        let ext = if ext.is_empty() {
            url.split(['?', '#'])
                .next()
                .and_then(|p| p.rsplit('.').next())
                .filter(|e| (2..=5).contains(&e.len()))
                .unwrap_or("")
                .to_ascii_lowercase()
        } else {
            ext
        };

        let typename = text(meta, &["typename", "type", "media_type"]).to_ascii_lowercase();
        let is_video = VIDEO_EXTS.contains(&ext.as_str())
            || typename.contains("video")
            || meta.get("video_url").and_then(|v| v.as_str()).is_some_and(|s| !s.is_empty());

        let count = num(meta, &["count", "num_total", "total"]) as u32;
        let index = num(meta, &["num", "index"]) as u32;

        let mut item = GalleryItem {
            url: url.to_string(),
            filename: text(meta, &["filename", "name"]),
            ext,
            // La resolución del ARCHIVO, no la de la portada del post.
            // Patreon la publica en `file.metadata.dimensions`; el resto de
            // extractores la dan plana y siguen entrando por la segunda vía.
            width: {
                let w = num3(meta, ["file", "metadata", "dimensions"], "w");
                if let Some((w, _)) = dims_de_video_x(url) {
                    w
                } else if w > 0 {
                    w as u32
                } else {
                    num(meta, &["width", "image_width"]) as u32
                }
            },
            height: {
                let h = num3(meta, ["file", "metadata", "dimensions"], "h");
                if let Some((_, h)) = dims_de_video_x(url) {
                    h
                } else if h > 0 {
                    h as u32
                } else {
                    num(meta, &["height", "image_height"]) as u32
                }
            },
            filesize: num(meta, &["filesize", "size", "file_size"]),
            is_video,
            post_id: {
                let t = text(meta, &["post_shortcode", "shortcode", "post_id", "pid", "id", "status_id"]);
                // X da el identificador del tuit como NÚMERO en `tweet_id`, y
                // `text` solo lee cadenas: se perdía, y el nombre del archivo
                // llevaba un hash en vez del número del tuit.
                if t.is_empty() {
                    match num(meta, &["tweet_id"]) {
                        0 => t,
                        id => id.to_string(),
                    }
                } else {
                    t
                }
            },
            index_in_post: index,
            count_in_post: count.max(1),
            author: text(meta, &["username", "owner", "screen_name", "nick", "user"]),
            description: {
                let d = text(meta, &["description", "text", "content", "caption", "title"]);
                d.chars().take(160).collect()
            },
            date: text(meta, &["date", "created_at", "post_date"]),
            post_url: post_url_de(meta),
            audio_url: String::new(),
            thumb_url: {
                // Se prefiere una portada explícita: bajar el original a tamaño
                // completo solo para previsualizar 30 elementos es tirar ancho
                // de banda y velocidad.
                //
                // `thumbnail_url` ES UNA CLAVE PROPIA Y FALTABA. En Patreon,
                // `thumbnail` es un OBJETO —`{"url": …, "large_url": …}`— así
                // que buscarlo como texto no encontraba nada y se acababa
                // bajando el PNG original, de varios megas, para un recuadro
                // de 180 píxeles. Con ciento veintisiete elementos, eso es la
                // diferencia entre segundos y minutos.
                // PRIMERO, la miniatura DEL ARCHIVO.
                //
                // En Patreon esto es lo único que distingue una ficha de otra:
                // `image` (el campo de más abajo) es la portada del post y sale
                // idéntica en los treinta y cinco archivos que contiene, así
                // que la rejilla enseñaba la misma imagen repetida mientras las
                // descargas —que usan otro campo— sí eran las correctas.
                //
                // Se pide de menor a mayor: 180 px basta para el recuadro y
                // `original` sería bajarse el PNG entero para previsualizar.
                let del_archivo = anidado2(
                    meta,
                    "file",
                    "image_urls",
                    &["thumbnail", "thumbnail_small", "default_small", "thumbnail_large", "default"],
                );

                let t = if !del_archivo.is_empty() {
                    del_archivo
                } else {
                    text(
                        meta,
                        &[
                            "display_url",
                            "thumbnail_url",
                            "thumbnail",
                            "preview_url",
                            "thumb",
                            "cover",
                            "image",
                        ],
                    )
                };
                // Y si viene anidado, se entra a buscarlo.
                let t = if t.is_empty() {
                    anidado(meta, &[("thumbnail", "url"), ("image", "thumb_url"), ("image", "url")])
                } else {
                    t
                };
                if !t.is_empty() {
                    t
                } else if !is_video {
                    // Para imágenes el propio archivo sirve de vista previa
                    url.to_string()
                } else {
                    String::new()
                }
            },
            selected: false,
        };

        // Weibo deja la publicación entera dentro de `status`: lo genérico de
        // arriba no la ve. Ver `de_weibo`.
        if text(meta, &["category"]) == "weibo" {
            if let Some(w) = de_weibo(meta, url, is_video) {
                if !w.post_id.is_empty() {
                    item.post_id = w.post_id;
                }
                if w.count > 0 {
                    item.count_in_post = w.count;
                }
                if !w.author.is_empty() {
                    item.author = w.author;
                }
                if !w.post_url.is_empty() {
                    item.post_url = w.post_url;
                }
                if !w.texto.is_empty() {
                    item.description = w.texto.chars().take(160).collect();
                }
                if !w.portada.is_empty() {
                    item.thumb_url = w.portada;
                }
            }
        }

        out.push(item);
    }

    Ok(Listing { items: out, queued })
}

// ----------------------------------- Weibo -----------------------------------

/// Lo que la rejilla necesita de una publicación de Weibo y que su extractor
/// deja DENTRO de `status`, no en la raíz de cada archivo.
///
/// Medido en volcados reales (24 de octubre de 2026, gallery-dl 1.32.17: un
/// álbum de 25 fotos, la pestaña de vídeos de un perfil y dos álbumes con Live
/// Photos). La raíz solo trae `url`, `width`, `height`, `num`, `type`,
/// `filename` y `extension`. Con las claves genéricas, todas las fichas salían:
///
///  - sin publicación: el id es `status.id`, un NÚMERO de dieciséis cifras que
///    `text` no lee, o `status.mid` como cadena;
///  - sin carrusel: el total es `status.count`, así que los nueve archivos de
///    un post se veían como nueve sueltos;
///  - sin autor: está a dos niveles, en `status.user`;
///  - con el enlace del CDN como «página»: el reintento de un vídeo caducado
///    —llevan `Expires=` de unas horas— volvía a pedir el mismo enlace muerto;
///  - con el texto en HTML: `status.text` trae los hashtags como `<a href=…>`;
///  - y los vídeos, sin portada, aunque `page_info.page_pic` la tiene.
#[derive(Debug, Default)]
struct DeWeibo {
    post_id: String,
    count: u32,
    author: String,
    post_url: String,
    texto: String,
    portada: String,
}

fn de_weibo(meta: &Value, url: &str, es_video: bool) -> Option<DeWeibo> {
    let st = meta.get("status")?;
    let solo_digitos = |s: &String| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let post_id = cadena(st, "mid")
        .or_else(|| cadena(st, "idstr"))
        .or_else(|| entero(st, "id"))
        .filter(solo_digitos)
        .unwrap_or_default();
    let uid = st
        .get("user")
        .and_then(|u| cadena(u, "idstr").or_else(|| entero(u, "id")))
        .filter(solo_digitos)
        .unwrap_or_default();
    // `weibo.com/<uid>/<mblogid>` es la dirección que da el propio sitio y la
    // que el extractor de post de gallery-dl acepta. Sin `mblogid`, la forma
    // móvil por id numérico vale para los dos.
    let mblogid = cadena(st, "mblogid").filter(|m| m.bytes().all(|b| b.is_ascii_alphanumeric()));
    let post_url = match mblogid {
        Some(m) if !uid.is_empty() => format!("https://weibo.com/{uid}/{m}"),
        _ if !post_id.is_empty() => format!("https://m.weibo.cn/detail/{post_id}"),
        _ => String::new(),
    };
    Some(DeWeibo {
        count: num(st, &["count"]).min(u32::MAX as u64) as u32,
        // El mismo formato que `author_from_url` da a `weibo.com/u/<uid>`: un
        // post suelto y el perfil entero acaban en la misma carpeta.
        author: if uid.is_empty() { String::new() } else { format!("weibo_{uid}") },
        texto: cadena(st, "text_raw").unwrap_or_default(),
        portada: portada_weibo(st, url, es_video),
        post_id,
        post_url,
    })
}

/// Cadena no vacía de una clave, recortada.
fn cadena(v: &Value, clave: &str) -> Option<String> {
    v.get(clave)
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

/// Número distinto de cero, como texto (venga como número o como cadena).
fn entero(v: &Value, clave: &str) -> Option<String> {
    match num(v, &[clave]) {
        0 => None,
        n => Some(n.to_string()),
    }
}

/// La misma URL con o sin `https:`. gallery-dl pasa a `https:` el enlace que
/// emite, pero no el que deja dentro de `status`.
fn sin_esquema(u: &str) -> &str {
    u.strip_prefix("https:").or_else(|| u.strip_prefix("http:")).unwrap_or(u)
}

/// Portada de un archivo de Weibo para la rejilla.
///
/// Primero, la de la propia API: cada foto de `pic_infos` publica sus
/// variantes, y `bmiddle` (`/wap360/`, 360 px por el lado largo) es la que el
/// muro de Weibo usa para lo mismo. Se encuentra la foto por la URL que se va
/// a descargar —`largest`— o por su `video`: así la imagen fija de un Live
/// Photo es la portada de su `.mov`, que sin esto salía con un triángulo.
///
/// Un vídeo normal trae la suya en `page_info`. Y si nada de eso aparece, una
/// imagen de `sinaimg.cn` sin firmar admite cambiar el tamaño en la ruta.
fn portada_weibo(st: &Value, url: &str, es_video: bool) -> String {
    if let Some(foto) = foto_weibo(st, url) {
        for variante in ["bmiddle", "thumbnail", "large"] {
            if let Some(u) = foto.get(variante).and_then(|v| v.get("url")).and_then(|v| v.as_str()) {
                if u.starts_with("http") {
                    return u.to_string();
                }
            }
        }
    }
    if es_video {
        let objetivo = sin_esquema(url);
        // Un post que mezcla fotos y vídeos los lista en `mix_media_info`, y
        // cada vídeo lleva su página dentro del elemento.
        let mezclado = st
            .get("mix_media_info")
            .and_then(|m| m.get("items"))
            .and_then(|i| i.as_array())
            .and_then(|items| {
                items
                    .iter()
                    .filter(|i| i.get("type").and_then(|t| t.as_str()) == Some("video"))
                    .filter_map(|i| i.get("data"))
                    .find(|d| contiene_url(d, objetivo, 0))
            });
        return mezclado
            .or_else(|| st.get("page_info"))
            .and_then(portada_de_pagina)
            .unwrap_or_default();
    }
    miniatura_sinaimg(url).unwrap_or_default()
}

/// La foto de `status` a la que pertenece `url`: por su versión `largest` (la
/// que se descarga) o por su `video` (Live Photo, o GIF servido como vídeo).
fn foto_weibo<'a>(st: &'a Value, url: &str) -> Option<&'a Value> {
    let objetivo = sin_esquema(url);
    let es_esta = |foto: &&Value| {
        ["largest", "mw2000", "original", "large"].iter().any(|k| {
            foto.get(*k)
                .and_then(|v| v.get("url"))
                .and_then(|v| v.as_str())
                .is_some_and(|u| sin_esquema(u) == objetivo)
        }) || ["video", "video_hd"]
            .iter()
            .any(|k| foto.get(*k).and_then(|v| v.as_str()).is_some_and(|u| sin_esquema(u) == objetivo))
    };
    // Con `retweets=original` el `status` YA es el original, pero en otro
    // modo las fotos de un reenvío viven en `retweeted_status`.
    [Some(st), st.get("retweeted_status")].into_iter().flatten().find_map(|raiz| {
        let sueltas = raiz.get("pic_infos").and_then(|p| p.as_object()).into_iter().flat_map(|m| m.values());
        let mezcladas = raiz
            .get("mix_media_info")
            .and_then(|m| m.get("items"))
            .and_then(|i| i.as_array())
            .into_iter()
            .flatten()
            .filter_map(|i| i.get("data"));
        sueltas.chain(mezcladas).find(es_esta)
    })
}

/// Portada de la «página» de un vídeo: `page_pic` (cadena u objeto con
/// `url`) o, si no, las variantes de `media_info.big_pic_info`.
fn portada_de_pagina(info: &Value) -> Option<String> {
    let pp = info.get("page_pic");
    let directa = pp.and_then(|v| v.as_str()).or_else(|| pp.and_then(|v| v.get("url")).and_then(|v| v.as_str()));
    let grande = || {
        let b = info.get("media_info")?.get("big_pic_info")?;
        ["pic_middle", "pic_small", "pic_big"]
            .iter()
            .find_map(|k| b.get(*k).and_then(|p| p.get("url")).and_then(|v| v.as_str()))
    };
    directa
        .filter(|u| u.starts_with("http"))
        .or_else(|| grande().filter(|u| u.starts_with("http")))
        .map(String::from)
}

/// ¿Aparece `objetivo` (sin esquema) como valor de texto en algún punto de `v`?
fn contiene_url(v: &Value, objetivo: &str, prof: u8) -> bool {
    if prof > 6 {
        return false;
    }
    match v {
        Value::String(s) => sin_esquema(s) == objetivo,
        Value::Array(a) => a.iter().any(|x| contiene_url(x, objetivo, prof + 1)),
        Value::Object(o) => o.values().any(|x| contiene_url(x, objetivo, prof + 1)),
        _ => false,
    }
}

/// `https://wx2.sinaimg.cn/large/<archivo>.jpg` → `…/orj360/<archivo>.jpg`, el
/// tamaño de las miniaturas del muro de Weibo: 59 KB frente a varios megas del
/// original, medido en una imagen de 1100×5609.
///
/// Solo sin firma: con query (`?KID=…&ssig=…`), tocar la ruta invalidaría la
/// firma y la miniatura daría 403.
fn miniatura_sinaimg(url: &str) -> Option<String> {
    let resto = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    if resto.contains(['?', '#']) {
        return None;
    }
    let (host, ruta) = resto.split_once('/')?;
    if !host.ends_with(".sinaimg.cn") {
        return None;
    }
    let (_tamano, archivo) = ruta.split_once('/')?;
    if archivo.is_empty() || archivo.contains('/') {
        return None;
    }
    let ext = archivo.rsplit_once('.')?.1.to_ascii_lowercase();
    if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp") {
        return None;
    }
    Some(format!("https://{host}/orj360/{archivo}"))
}

/// Resolución de un vídeo de X sacada de SU URL: `…/vid/avc1/1920x1080/….mp4`.
///
/// El metadato `width`/`height` de gallery-dl es el del ORIGINAL subido, y el
/// archivo que entrega es la variante de mayor bitrate, que a menudo es más
/// pequeña. Medido en un perfil real: 135 de 262 vídeos decían 3840×2160
/// cuando el archivo era de 1920×1080. La rejilla enseñaba una resolución
/// que nadie iba a recibir. La de la URL es la del archivo.
fn dims_de_video_x(url: &str) -> Option<(u32, u32)> {
    let resto = url.split_once("://")?.1;
    let (host, ruta) = resto.split_once('/')?;
    if host != "video.twimg.com" {
        return None;
    }
    let ruta = ruta.split(['?', '#']).next()?;
    ruta.split('/').find_map(|seg| {
        let (w, h) = seg.split_once('x')?;
        let (w, h) = (w.parse::<u32>().ok()?, h.parse::<u32>().ok()?);
        (w > 0 && h > 0).then_some((w, h))
    })
}

/// URL de la PUBLICACIÓN, que es la red de seguridad cuando el enlace directo
/// del CDN caduca: `download_task` reintenta desde aquí con gallery-dl.
///
/// EL CASO DE FACEBOOK: su extractor no publica `post_url` ni `permalink`, y
/// su clave `url` es el propio enlace de `fbcdn.net`. Con la búsqueda genérica,
/// `post_url` acababa siendo el enlace del CDN, así que el respaldo reintentaba
/// exactamente la URL que acababa de caducar: existía en el código y no servía
/// de nada. Sí publica el `id` de la foto, y la página es
/// `facebook.com/photo/?fbid=<id>`, así que se reconstruye.
///
/// Sin esto, explorar Facebook sería una trampa: la rejilla se llenaría y la
/// mitad de las descargas fallaría media hora después sin salida.
fn post_url_de(meta: &Value) -> String {
    let directa = text(meta, &["post_url", "permalink"]);
    if !directa.is_empty() {
        return directa;
    }
    if text(meta, &["category"]) == "facebook" {
        let id = text(meta, &["id"]);
        if !id.is_empty() {
            return format!("https://www.facebook.com/photo/?fbid={id}");
        }
    }
    // El resto de extractores sí usan `url` como enlace de la publicación.
    text(meta, &["url"])
}

/// ¿Este sitio se puede explorar antes de descargar?
///
/// Se limita a los extractores donde el listado por metadatos está probado y
/// donde el enlace directo se puede bajar después por HTTP con el Referer
/// correcto. No es una lista de «sitios soportados por gallery-dl»: es una
/// lista de sitios donde este flujo concreto funciona.
pub fn is_browsable(host: &str) -> bool {
    const SITES: &[&str] = &[
        "instagram.com",
        "weibo.com",
        "weibo.cn",
        // X: el listado trae `width`, `height` y la URL de `pbs.twimg.com`
        // con `name=orig`, que es el original. Su CDN de medios es PÚBLICO:
        // el enlace se baja después sin sesión, que es justo lo que este
        // flujo necesita. La sesión hace falta para LISTAR, no para bajar.
        "x.com",
        "twitter.com",
        // Bluesky: `cdn.bsky.app` también es público y sin firmar.
        "bsky.app",
        // Facebook es el caso delicado: sus enlaces de `fbcdn.net` van
        // firmados y caducan. Se explora igualmente porque el respaldo por
        // URL de publicación SÍ funciona —ver `post_url_de`—, así que una
        // foto cuyo enlace haya muerto se vuelve a resolver desde su página
        // en vez de quedarse en un error sin salida.
        "facebook.com",
        // Fanbox. Su extractor publica `width` y `height`, y lo único que
        // pide es la cookie `FANBOXSESSID` del navegador —que la aplicación ya
        // sabe entregar—, así que entra en la rejilla como Patreon.
        //
        // PIXIV NO ESTÁ AQUÍ, Y NO ES UN OLVIDO. Su extractor no se apaña con
        // cookies: exige un `refresh-token` de OAuth que se obtiene por un
        // procedimiento aparte y que esta aplicación no gestiona. Sin él
        // responde «'refresh-token' required» y punto. Ofrecer una rejilla que
        // siempre sale vacía sería peor que mandarlo a Descargas, que es lo que
        // se hace hoy.
        "fanbox.cc",
        // Patreon. Se midió antes de decidir, y las tres condiciones se
        // cumplen:
        //
        //  - El listado trae `width` y `height` reales (3584×4800 en la
        //    muestra), así que la rejilla no tiene que medir la miniatura.
        //  - Trae la URL de la publicación en `url`
        //    (`…/Kei_Artworks/posts/sorry-i-was-gone-166592250`), que es lo
        //    que `post_url_de` necesita para resolver de nuevo un enlace
        //    caducado. Es justo lo que a Facebook le faltaba.
        //  - Sus enlaces van firmados, pero `token-time` daba **catorce
        //    días** de margen en la muestra. Explorar con calma y elegir
        //    después cabe de sobra; una firma de una hora lo habría
        //    descartado.
        //
        // El archivo que se lista es `download_url`, el original, no la
        // variante `{"w":620}` del visor. Eso importa: las dimensiones que
        // se enseñan corresponden a lo que se va a bajar y no a una copia
        // reducida.
        "patreon.com",
        // Kemono y Coomer. Un creador o un post se listan por su API desde
        // `kemono.rs`, con miniaturas del propio sitio, y nunca llegan a
        // gallery-dl. Lo que SÍ llega aquí es el resto —un servidor de
        // Discord, por ejemplo—, que gallery-dl sabe recorrer y cuyos
        // archivos salen de `{root}/data/…`, público y sin firma.
        "kemono.cr",
        "kemono.su",
        "kemono.party",
        "coomer.st",
        "coomer.su",
        "coomer.party",
    ];
    SITES
        .iter()
        .any(|s| host == *s || host.ends_with(&format!(".{s}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_ficha_de_instagram_distingue_cero_de_no_se_sabe() {
        let f = |s: &str| ficha_instagram(&[s.to_string()]);
        assert_eq!(
            f(r#"[2, {"username":"a","media_count":312,"is_private":false,"friendship_status":{"following":false},"count_media":0}]"#),
            Some(FichaInstagram { publicaciones: Some(312), privado: false, lo_sigues: Some(false) })
        );
        assert_eq!(f(r#"[2, {"media_count":0}]"#).unwrap().publicaciones, Some(0));
        // El cero que rellena gallery-dl no es un dato.
        assert_eq!(f(r#"[2, {"count_media":0,"is_private":true}]"#), Some(FichaInstagram { publicaciones: None, privado: true, lo_sigues: None }));
        assert_eq!(f(r#"[-1, {"error":"NotFoundError","message":"x"}]"#), None);
        assert_eq!(f("no es json"), None);
    }

    /// Herramienta de diagnóstico: analiza un volcado REAL de `gallery-dl -j -o
    /// output.jsonl=true` y resume lo que vería la rejilla. No corre en la
    /// tanda normal; se lanza con
    /// `TD_LISTADO=/ruta/volcado.jsonl cargo test -- --ignored volcado_real --nocapture`.
    #[test]
    #[ignore]
    fn volcado_real_de_gallery_dl() {
        let Ok(ruta) = std::env::var("TD_LISTADO") else {
            eprintln!("sin TD_LISTADO: nada que analizar");
            return;
        };
        let txt = std::fs::read_to_string(&ruta).expect("volcado");
        let lineas: Vec<&str> = txt.lines().filter(|l| !l.trim().is_empty()).collect();
        let l = parse_listing(&format!("[{}]", lineas.join(","))).expect("se entiende");
        let videos = l.items.iter().filter(|i| i.is_video).count();
        let sin_portada = l.items.iter().filter(|i| i.is_video && i.thumb_url.is_empty()).count();
        let sin_dims = l.items.iter().filter(|i| i.width == 0 || i.height == 0).count();
        let sin_post = l.items.iter().filter(|i| i.post_id.is_empty()).count();
        let ytdl = l.items.iter().filter(|i| !i.url.starts_with("http")).count();
        let sin_autor = l.items.iter().filter(|i| i.author.is_empty()).count();
        let carrusel = l.items.iter().filter(|i| i.is_carousel()).count();
        eprintln!(
            "líneas {} → fichas {} (vídeos {videos}, sin portada {sin_portada}), sin dimensiones {sin_dims}, sin publicación {sin_post}, sin autor {sin_autor}, en carrusel {carrusel}, URLs no http {ytdl}, colas {:?}",
            lineas.len(),
            l.items.len(),
            l.queued
        );
        // `TD_MUESTRA=n` enseña las n primeras fichas tal como las vería la
        // rejilla: es lo que dice si un campo se está leyendo de donde toca.
        let muestra = std::env::var("TD_MUESTRA").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
        for i in l.items.iter().take(muestra) {
            let corta = |s: &str| s.chars().take(90).collect::<String>();
            eprintln!(
                "· {} {}×{} {}\n    post {:?} {} · autor {:?} · {:?}\n    página {}\n    miniatura {}",
                if i.is_video { "VÍDEO" } else { "imagen" },
                i.width,
                i.height,
                corta(&i.url),
                i.post_id,
                i.position(),
                i.author,
                corta(&i.description),
                corta(&i.post_url),
                corta(&i.thumb_url)
            );
        }
        assert_eq!(ytdl, 0, "ninguna ficha puede llevar una URL que no sea http");
    }

    /// Con una entrada real de X (perfil público, 24 de octubre de 2026): la
    /// resolución sale de la URL del archivo y el identificador del tuit
    /// sobrevive aunque sea un número.
    #[test]
    fn los_videos_de_x_dicen_la_resolucion_del_archivo() {
        let j = r#"[
            [3, "https://video.twimg.com/amplify_video/2113776813121941504/vid/avc1/1920x1080/oa29OYgVBG7qAyEB.mp4?tag=16",
             {"category":"twitter","type":"video","extension":"mp4","width":3840,"height":2160,
              "tweet_id":2113776971603689874,"num":1,"count":2,"filename":"oa29OYgVBG7qAyEB",
              "user":{"name":"NASA"}}],
            [3, "https://pbs.twimg.com/media/HVWk812WIAAg_hz?format=jpg&name=orig",
             {"category":"twitter","type":"preview","extension":"jpg"}],
            [3, "https://pbs.twimg.com/media/HVQq8KgXkAET_oY?format=jpg&name=orig",
             {"category":"twitter","type":"photo","extension":"jpg","width":1920,"height":1280,
              "tweet_id":2113776971603689874,"num":2,"count":2}]
        ]"#;
        let l = parse_listing(j).unwrap();
        assert_eq!(l.items.len(), 2, "la portada se empareja con el vídeo, no es una ficha");
        let v = &l.items[0];
        assert_eq!((v.width, v.height), (1920, 1080));
        assert_eq!(v.post_id, "2113776971603689874");
        assert_eq!(v.thumb_url, "https://pbs.twimg.com/media/HVWk812WIAAg_hz?format=jpg&name=orig");
        // Las fotos conservan las suyas.
        assert_eq!((l.items[1].width, l.items[1].height), (1920, 1280));

        assert_eq!(dims_de_video_x("https://video.twimg.com/tweet_video/HQQ2cXIW4AATehj.mp4"), None);
        assert_eq!(dims_de_video_x("https://otro.example/vid/avc1/1920x1080/a.mp4"), None);
    }

    /// Un vídeo de Instagram que llega como `ytdl:` se cambia por su MP4
    /// directo; uno que no trae enlace directo no se ofrece.
    #[test]
    fn los_videos_ytdl_se_cambian_por_su_enlace_directo() {
        let j = r#"[
            [3, "ytdl:https://www.instagram.com/p/ABC/1.mp4",
             {"category":"instagram","extension":"mp4","num":1,"count":2,
              "post_url":"https://www.instagram.com/p/ABC/",
              "video_url":"https://scontent.cdninstagram.com/v/abc.mp4?oe=1",
              "display_url":"https://scontent.cdninstagram.com/v/abc.jpg"}],
            [3, "ytdl:https://www.instagram.com/p/ABC/2.mp4",
             {"category":"instagram","extension":"mp4","num":2,"count":2}],
            [3, "https://scontent.cdninstagram.com/v/foto.jpg",
             {"category":"instagram","extension":"jpg","num":1,"count":1}]
        ]"#;
        let l = parse_listing(j).unwrap();
        let urls: Vec<&str> = l.items.iter().map(|i| i.url.as_str()).collect();
        assert_eq!(
            urls,
            ["https://scontent.cdninstagram.com/v/abc.mp4?oe=1", "https://scontent.cdninstagram.com/v/foto.jpg"]
        );
        assert!(l.items[0].is_video);
        assert_eq!(l.items[0].post_url, "https://www.instagram.com/p/ABC/");
        assert_eq!(l.items[0].thumb_url, "https://scontent.cdninstagram.com/v/abc.jpg");
    }

    #[test]
    fn se_exploran_los_sitios_con_cdn_publico() {
        assert!(is_browsable("www.instagram.com"));
        assert!(is_browsable("x.com"));
        assert!(is_browsable("twitter.com"));
        assert!(is_browsable("bsky.app"));
        assert!(is_browsable("www.facebook.com"));
        assert!(is_browsable("kemono.cr"));
        assert!(is_browsable("coomer.st"));
        // Y el impostor de siempre
        assert!(!is_browsable("x.com.atacante.net"));
        assert!(!is_browsable("kemono.cr.atacante.net"));
    }

    /// Sin esto, el respaldo de Facebook reintentaría el enlace de CDN que
    /// acaba de caducar, porque su extractor no publica la URL del post.
    #[test]
    fn facebook_reconstruye_la_url_de_la_publicacion() {
        let meta: Value = serde_json::from_str(
            r#"{"category":"facebook","id":"123456","url":"https://scontent.fbcdn.net/v/foto.jpg?oh=x&oe=y"}"#,
        )
        .unwrap();
        assert_eq!(post_url_de(&meta), "https://www.facebook.com/photo/?fbid=123456");
    }

    #[test]
    fn el_resto_de_sitios_conserva_su_url_de_publicacion() {
        let meta: Value = serde_json::from_str(
            r#"{"category":"instagram","post_url":"https://www.instagram.com/p/ABC/"}"#,
        )
        .unwrap();
        assert_eq!(post_url_de(&meta), "https://www.instagram.com/p/ABC/");
    }

    #[test]
    fn ignora_entradas_de_directorio_y_no_duplica() {
        // gallery-dl emite tipo 2 (directorio) y tipo 3 (archivo) por post
        let j = r#"[
            [2, {"post_id":"A"}],
            [3, "https://cdn/1.jpg", {"post_shortcode":"A","num":1,"count":2,"width":1080,"height":1350}],
            [3, "https://cdn/2.jpg", {"post_shortcode":"A","num":2,"count":2,"width":1080,"height":1350}]
        ]"#;
        let v = parse_listing(j).unwrap().items;
        assert_eq!(v.len(), 2, "solo los archivos, sin la entrada de directorio");
        assert_eq!(v[0].post_id, "A");
        assert!(v[0].is_carousel());
        assert_eq!(v[1].position(), "2/2");
    }

    #[test]
    fn extrae_resolucion_y_detecta_video() {
        let j = r#"[
            [3, "https://cdn/a.jpg", {"width":1440,"height":1800,"extension":"jpg"}],
            [3, "https://cdn/b.mp4", {"width":720,"height":1280,"extension":"mp4"}],
            [3, "https://cdn/c", {"typename":"GraphVideo"}]
        ]"#;
        let v = parse_listing(j).unwrap().items;
        assert_eq!(v[0].resolution(), "1440×1800");
        assert!(!v[0].is_video);
        assert!(v[1].is_video, "por extensión");
        assert!(v[2].is_video, "por typename");
        assert_eq!(v[2].resolution(), "—", "sin datos no se inventa resolución");
    }

    #[test]
    fn la_miniatura_nunca_apunta_a_un_video() {
        let j = r#"[
            [3, "https://cdn/a.jpg", {"extension":"jpg"}],
            [3, "https://cdn/b.mp4", {"extension":"mp4"}],
            [3, "https://cdn/c.mp4", {"extension":"mp4","display_url":"https://cdn/c.jpg"}]
        ]"#;
        let v = parse_listing(j).unwrap().items;
        // Imagen: vale el propio archivo
        assert_eq!(v[0].thumb_url, "https://cdn/a.jpg");
        // Vídeo sin portada: vacío, NO el .mp4 (no se decodifica como imagen)
        assert!(v[1].thumb_url.is_empty(), "no puede previsualizar un mp4");
        // Vídeo con portada: se usa la portada
        assert_eq!(v[2].thumb_url, "https://cdn/c.jpg");
    }

    #[test]
    fn tolera_numeros_como_cadena() {
        // Varios extractores devuelven "1080" en vez de 1080
        let j = r#"[[3,"https://cdn/x.jpg",{"width":"1080","height":"1920","filesize":"2048"}]]"#;
        let v = parse_listing(j).unwrap().items;
        assert_eq!(v[0].width, 1080);
        assert_eq!(v[0].height, 1920);
        assert_eq!(v[0].filesize, 2048);
    }

    #[test]
    fn lee_campos_anidados_de_weibo() {
        // La búsqueda genérica también entra en `status`. Sin `category` no es
        // el camino de Weibo (`de_weibo`), que tiene su propia prueba.
        let j = r#"[[3,"https://wx.sinaimg/x.jpg",{"pid":"999","status":{"text":"hola mundo"}}]]"#;
        let v = parse_listing(j).unwrap().items;
        assert_eq!(v[0].post_id, "999");
        assert_eq!(v[0].description, "hola mundo");
    }

    /// Weibo con datos REALES de gallery-dl 1.32.17 (24 de octubre de 2026),
    /// recortados: dos fotos de un post de nueve, un vídeo de la pestaña de
    /// vídeos y un Live Photo (la foto fija y su `.mov`). Antes, las cinco
    /// fichas salían sin publicación, sin autor, sin carrusel y con el enlace
    /// del CDN como página; el vídeo y el `.mov`, además, sin portada.
    #[test]
    fn weibo_lee_la_publicacion_anidada_en_status() {
        let l = parse_listing(include_str!("testdata/weibo_listado.json")).unwrap();
        assert_eq!(l.items.len(), 5);

        let (a, b) = (&l.items[0], &l.items[1]);
        assert_eq!(a.post_id, "4676818931548338");
        assert_eq!(b.post_id, a.post_id, "los archivos de un post se agrupan");
        assert_eq!((a.index_in_post, a.count_in_post), (1, 9));
        assert!(a.is_carousel());
        assert_eq!(b.position(), "2/9");
        assert_eq!(a.author, "weibo_5366453585", "mismo formato que author_from_url");
        assert_eq!(a.post_url, "https://weibo.com/5366453585/Kwepv6uNc");
        assert_eq!((a.width, a.height), (1100, 5609), "la resolución del original");
        assert!(!a.is_video);
        // La variante de 360 px que publica la API, no el JPEG original.
        assert_eq!(a.thumb_url, "https://wx2.sinaimg.cn/wap360/005Rb5IZgy1gu1qcevnegj30uk4bthdt.jpg");
        assert_eq!(b.thumb_url, "https://wx2.sinaimg.cn/wap360/005Rb5IZgy1gu1qcfllo2j31h0340b29.jpg");

        let v = &l.items[2];
        assert!(v.is_video);
        assert_eq!(v.thumb_url, "https://wx4.sinaimg.cn/orj480/0033ImPzly1ihhxh4gh9ij60u01404qg02.jpg");
        assert_eq!(v.description, "texto de prueba", "`text_raw`, no el HTML de `text`");
        assert_eq!(v.post_url, "https://weibo.com/2803301701/Rk0q6vfib", "lo que reintenta un enlace caducado");
        assert_eq!(v.author, "weibo_2803301701");
        assert_eq!((v.width, v.height, v.filesize), (1080, 1440, 32407365));
        assert!(!v.is_carousel());

        let (foto, mov) = (&l.items[3], &l.items[4]);
        assert!(!foto.is_video, "la foto fija de un Live Photo es una imagen");
        assert!(mov.is_video);
        assert_eq!(mov.ext, "mov");
        assert_eq!(foto.thumb_url, "https://wx4.sinaimg.cn/wap360/001P0DUIgy1ihf13aweumj62c0340x6p02.jpg");
        assert_eq!(mov.thumb_url, foto.thumb_url, "el .mov toma de portada su foto");
        assert_eq!(mov.post_id, foto.post_id);
        assert_eq!((foto.index_in_post, mov.index_in_post), (4, 5));
        assert!(mov.post_url.starts_with("https://weibo.com/1669879400/"));
    }

    /// Sin `pic_infos` la miniatura se deriva de la URL; sin `mblogid`, la
    /// página es la forma móvil; y sin `status`, todo queda como siempre.
    #[test]
    fn weibo_sin_datos_de_la_api_no_inventa_nada() {
        let j = r#"[
            [3,"https://wx1.sinaimg.cn/large/x1.jpg",{"category":"weibo","num":1,"width":10,"height":10,
              "status":{"id":5000000000000001,"count":2,"user":{"id":42}}}],
            [3,"https://wx1.sinaimg.cn/large/x2.jpg",{"category":"weibo","num":2}]
        ]"#;
        let l = parse_listing(j).unwrap();
        let a = &l.items[0];
        assert_eq!(a.post_id, "5000000000000001", "el id numérico también vale");
        assert_eq!(a.count_in_post, 2);
        assert_eq!(a.author, "weibo_42");
        assert_eq!(a.post_url, "https://m.weibo.cn/detail/5000000000000001");
        assert_eq!(a.thumb_url, "https://wx1.sinaimg.cn/orj360/x1.jpg");
        let b = &l.items[1];
        assert_eq!(b.post_id, "");
        assert_eq!(b.thumb_url, "https://wx1.sinaimg.cn/large/x2.jpg");
    }

    /// Un post que mezcla fotos y vídeo (`mix_media_info`): cada archivo toma
    /// la portada de SU elemento, aunque el enlace emitido sea `https:` y el
    /// que queda en `status` sea `http:`.
    #[test]
    fn weibo_mezclado_saca_cada_portada_de_su_elemento() {
        let status = serde_json::json!({"mid": "1", "count": 2, "mix_media_info": {"items": [
            {"type": "pic", "data": {
                "largest": {"url": "https://wx3.sinaimg.cn/large/foto.jpg"},
                "bmiddle": {"url": "https://wx3.sinaimg.cn/wap360/foto.jpg"}}},
            {"type": "video", "data": {
                "page_pic": {"url": "https://wx3.sinaimg.cn/orj480/portada.jpg"},
                "media_info": {"playback_list": [
                    {"play_info": {"url": "http://f.video.weibocdn.com/o0/v.mp4?Expires=1"}}]}}}
        ]}});
        let j = serde_json::json!([
            [3, "https://wx3.sinaimg.cn/large/foto.jpg",
             {"category": "weibo", "num": 1, "type": "pic", "status": status}],
            [3, "https://f.video.weibocdn.com/o0/v.mp4?Expires=1",
             {"category": "weibo", "num": 2, "type": "video", "extension": "mp4", "status": status}]
        ])
        .to_string();
        let l = parse_listing(&j).unwrap();
        assert_eq!(l.items[0].thumb_url, "https://wx3.sinaimg.cn/wap360/foto.jpg");
        assert!(l.items[1].is_video);
        assert_eq!(l.items[1].thumb_url, "https://wx3.sinaimg.cn/orj480/portada.jpg");
        assert_eq!(l.items[1].position(), "2/2");
    }

    #[test]
    fn la_miniatura_de_sinaimg_solo_se_deriva_sin_firma() {
        assert_eq!(
            miniatura_sinaimg("https://wx2.sinaimg.cn/large/abc.jpg").as_deref(),
            Some("https://wx2.sinaimg.cn/orj360/abc.jpg")
        );
        assert_eq!(
            miniatura_sinaimg("http://wx2.sinaimg.cn/mw2000/abc.gif").as_deref(),
            Some("https://wx2.sinaimg.cn/orj360/abc.gif")
        );
        // Firmada: cambiar la ruta rompería la firma.
        assert_eq!(miniatura_sinaimg("https://wx2.sinaimg.cn/large/abc.jpg?KID=imgbed,tva&ssig=x"), None);
        // Ni otros hosts, ni vídeos, ni rutas sin tamaño.
        assert_eq!(miniatura_sinaimg("https://sinaimg.cn.atacante.example/large/abc.jpg"), None);
        assert_eq!(miniatura_sinaimg("https://evilsinaimg.cn/large/abc.jpg"), None);
        assert_eq!(miniatura_sinaimg("https://f.video.weibocdn.com/o0/abc.mp4"), None);
        assert_eq!(miniatura_sinaimg("https://wx2.sinaimg.cn/abc.jpg"), None);
    }

    /// REGRESIÓN: el perfil de Instagram que parecía vacío.
    ///
    /// El extractor `user` no devuelve archivos: devuelve una entrada de tipo 6
    /// apuntando a `/posts/`. Ignorarla hacía que un perfil con cientos de
    /// publicaciones se listara como cero elementos, sin error ni aviso.
    #[test]
    fn una_entrada_de_cola_se_recoge_para_seguirla() {
        let j = r#"[[6,"https://www.instagram.com/vega_teu/posts/",
                     {"category":"instagram","subcategory":"user"}]]"#;
        let l = parse_listing(j).unwrap();
        assert!(l.items.is_empty(), "una cola no es un archivo");
        assert_eq!(l.queued, vec!["https://www.instagram.com/vega_teu/posts/"]);
    }

    #[test]
    fn una_cola_sin_url_valida_se_descarta() {
        let j = r#"[[6,"no-es-url",{}],[6,null,{}]]"#;
        assert!(parse_listing(j).unwrap().queued.is_empty());
    }

    #[test]
    fn propaga_el_error_del_extractor() {
        let j = r#"[[3,"",{"error":"AuthRequired","message":"Instagram necesita sesión"}]]"#;
        assert_eq!(parse_listing(j).unwrap_err(), "Instagram necesita sesión");
    }

    #[test]
    fn respuesta_vacia_o_rota_no_revienta() {
        assert_eq!(parse_listing("[]").unwrap().items.len(), 0);
        assert!(parse_listing("no es json").is_err());
        assert!(parse_listing("{}").is_err());
        // Entradas incompletas se saltan en vez de tumbar el listado
        assert_eq!(parse_listing(r#"[[3],[3,""],[9,"x",{}]]"#).unwrap().items.len(), 0);
    }

    /// Patreon entró en la rejilla DESPUÉS de medir, no antes: sus enlaces
    /// van firmados y explorar solo tiene sentido si sobreviven a la espera.
    /// La muestra dio catorce días de margen y una URL de publicación con la
    /// que rescatar un enlace caducado — que es lo que a Facebook le faltaba.
    #[test]
    fn patreon_es_explorable_y_conserva_la_url_del_post() {
        assert!(is_browsable("patreon.com"));
        assert!(is_browsable("www.patreon.com"));
        assert!(!is_browsable("patreon.com.atacante.example"));

        // El campo `url` del post es el permalink, y es el que rescata un
        // enlace de CDN muerto.
        let meta: Value = serde_json::from_str(
            r#"{"id":166592250,"url":"https://www.patreon.com/Kei_Artworks/posts/sorry-i-was-gone-166592250"}"#,
        )
        .unwrap();
        assert_eq!(
            post_url_de(&meta),
            "https://www.patreon.com/Kei_Artworks/posts/sorry-i-was-gone-166592250"
        );
    }
    /// X emite el póster de un vídeo como una entrada APARTE, detrás del
    /// vídeo. Debe convertirse en su miniatura, no en un archivo más: si no,
    /// la rejilla se llena de JPEG duplicados y «Marcar todo» los baja.
    #[test]
    fn la_portada_de_un_video_de_x_no_es_un_archivo_mas() {
        let j = r#"[
          [3,"https://video.twimg.com/a.mp4",
            {"extension":"mp4","type":"video","width":1280,"height":720,"num":1}],
          [3,"https://pbs.twimg.com/media/ABC?format=jpg&name=orig",
            {"extension":"jpg","type":"preview","width":1280,"height":720,"num":2}]
        ]"#;
        let l = parse_listing(j).unwrap();
        assert_eq!(l.items.len(), 1, "el póster no es un elemento propio");
        assert!(l.items[0].is_video);
        assert_eq!(l.items[0].url, "https://video.twimg.com/a.mp4");
        assert!(
            l.items[0].thumb_url.contains("pbs.twimg.com"),
            "el póster pasa a ser su miniatura: {}",
            l.items[0].thumb_url
        );
    }
    #[test]
    fn solo_los_sitios_probados_son_explorables() {
        assert!(is_browsable("instagram.com"));
        assert!(is_browsable("www.instagram.com"));
        assert!(is_browsable("weibo.com"));
        assert!(is_browsable("m.weibo.cn"));
        // Ni boorus (tienen su propia pestaña) ni dominios impostores
        assert!(!is_browsable("danbooru.donmai.us"));
        assert!(!is_browsable("instagram.com.atacante.example"));
    }


    /// El resumen de una ficha no puede inventarse lo que no sabe.
    ///
    /// En un listado de archivos —los pesos de un modelo de Hugging Face— no
    /// hay resolución, y un «—» al principio de cada una de treinta y dos
    /// fichas es ruido puro. Y «3783.0 MB» obliga a dividir mentalmente por
    /// 1024 para saber si eso cabe en el disco.
    #[test]
    fn el_resumen_no_inventa_resolucion_y_se_lee_de_un_vistazo() {
        let peso = GalleryItem {
            filename: "model-00006-of-00018.safetensors".into(),
            ext: "safetensors".into(),
            filesize: 3_957_109_648,
            ..Default::default()
        };
        let s = peso.summary();
        assert!(!s.contains('—'), "no debería haber resolución: {s}");
        assert!(s.starts_with("3.7 GB"), "{s}");
        assert!(s.contains("SAFETENSORS"), "{s}");

        // Por debajo de un giga se sigue leyendo en megas.
        let chico = GalleryItem { filesize: 3_355_443, ext: "txt".into(), ..Default::default() };
        assert!(chico.summary().starts_with("3.2 MB"), "{}", chico.summary());

        // Y donde SÍ se conoce la resolución, sigue saliendo la primera.
        let foto = GalleryItem {
            width: 1440,
            height: 1800,
            filesize: 2_097_152,
            ext: "jpg".into(),
            ..Default::default()
        };
        assert_eq!(foto.summary(), "1440×1800  ·  2.0 MB  ·  JPG");
    }


    /// El listado en flujo no lleva `--range`: ese era el coste cuadrático.
    #[test]
    fn el_listado_en_flujo_no_pagina() {
        let a = list_args_flujo("https://x.com/alguien");
        assert!(!a.iter().any(|x| x == "--range"), "sin paginar: {a:?}");
        assert!(a.iter().any(|x| x == "output.jsonl=true"), "una línea por elemento");
        assert!(a.iter().any(|x| x == "--no-download"));
        // La URL va la última y detrás del `--`, que cierra las opciones: sin
        // eso, una URL que empiece por guion se tomaría por una opción.
        assert_eq!(a.last().unwrap(), "https://x.com/alguien");
        assert_eq!(a[a.len() - 2], "--");
    }

    #[test]
    fn el_resumen_no_miente_cuando_faltan_datos() {
        let vacio = GalleryItem::default();
        let s = vacio.summary();
        // Este test pedía antes un «—» donde no hubiera resolución. Se quitó al
        // empezar a listar archivos de un modelo: ahí la resolución no es que
        // se desconozca, es que NO EXISTE, y un guion en cada una de treinta y
        // dos fichas es ruido que empuja hacia el final lo único que importa.
        //
        // El principio se mantiene igual: omitir un dato que no se tiene no es
        // mentir; inventárselo sí.
        assert!(s.is_empty(), "sin nada que decir, no se dice nada: {s}");
        assert!(!s.contains("MB") && !s.contains("GB"), "sin tamaño no se inventa: {s}");
        // `resolution()` sí sigue devolviendo «—»: ahí se pregunta
        // explícitamente por la resolución, y callar sería peor que un guion.
        assert_eq!(vacio.resolution(), "—");
        assert_eq!(vacio.position(), "", "sin carrusel no hay posición");
    }

    /// Patreon guarda la portada DENTRO de `thumbnail`, y `thumbnail_url` ni
    /// siquiera estaba en la lista de claves. El resultado era bajarse el PNG
    /// original —varios megas— para pintar un recuadro de 180 píxeles.
    #[test]
    fn la_portada_se_busca_tambien_anidada() {
        let plano: Value = serde_json::from_str(
            r#"{"thumbnail_url":"https://cdn/thumb.jpg","url":"https://cdn/original.png"}"#,
        )
        .unwrap();
        assert_eq!(
            text(&plano, &["display_url", "thumbnail_url", "thumbnail"]),
            "https://cdn/thumb.jpg"
        );

        let dentro: Value = serde_json::from_str(
            r#"{"thumbnail":{"url":"https://cdn/small.jpg","large_url":"https://cdn/big.jpg"}}"#,
        )
        .unwrap();
        // Como texto plano no está: por eso hacía falta `anidado`.
        assert_eq!(text(&dentro, &["thumbnail"]), "");
        assert_eq!(
            anidado(&dentro, &[("thumbnail", "url")]),
            "https://cdn/small.jpg"
        );
        // Se prefiere la pequeña: es una vista previa, no la descarga.
        assert_ne!(anidado(&dentro, &[("thumbnail", "url")]), "https://cdn/big.jpg");

        // Sin nada que rascar, cadena vacía y el que llama decide.
        let vacio: Value = serde_json::from_str(r#"{"thumbnail":{}}"#).unwrap();
        assert_eq!(anidado(&vacio, &[("thumbnail", "url")]), "");
    }
}

#[cfg(test)]
mod tests_patreon {
    use super::*;

    /// JSON con la forma REAL que emite gallery-dl para Patreon: el post trae
    /// `image` (la portada, 620 px de ancho, la misma para todos los archivos)
    /// y `file` con el archivo concreto. Comprobado contra la API el 2026-09-06.
    fn entrada_patreon(media_id: &str, w: u64, h: u64) -> String {
        format!(
            r#"[[3, "https://c10.patreonusercontent.com/original/{media_id}.png", {{
                "id": 166592250,
                "title": "Sorry I was gone",
                "extension": "png",
                "image": {{
                    "url": "https://c10.patreonusercontent.com/portada/eyJ3Ijo2MjB9/1.png",
                    "thumb_url": "https://c10.patreonusercontent.com/portada/thumb/1.png",
                    "width": 620,
                    "height": 749
                }},
                "file": {{
                    "file_name": "{media_id}.png",
                    "download_url": "https://c10.patreonusercontent.com/original/{media_id}.png",
                    "image_urls": {{
                        "original": "https://c10.patreonusercontent.com/original/{media_id}.png",
                        "thumbnail": "https://c10.patreonusercontent.com/thumb/{media_id}.png",
                        "default_small": "https://c10.patreonusercontent.com/small/{media_id}.png"
                    }},
                    "metadata": {{ "dimensions": {{ "w": {w}, "h": {h} }} }}
                }}
            }}]]"#
        )
    }

    #[test]
    fn cada_archivo_de_patreon_trae_su_propia_miniatura() {
        // El bug: se leía `image.thumb_url` —la portada del post— y las 35
        // fichas de una publicación salían con la MISMA imagen, mientras que
        // las descargas sí eran distintas.
        let a = parse_listing(&entrada_patreon("111", 3584, 4800)).unwrap();
        let b = parse_listing(&entrada_patreon("222", 2000, 3000)).unwrap();

        assert_eq!(a.items[0].thumb_url, "https://c10.patreonusercontent.com/thumb/111.png");
        assert_eq!(b.items[0].thumb_url, "https://c10.patreonusercontent.com/thumb/222.png");
        assert_ne!(a.items[0].thumb_url, b.items[0].thumb_url);
        // Y en ningún caso la portada
        assert!(!a.items[0].thumb_url.contains("portada"));
    }

    #[test]
    fn patreon_muestra_la_resolucion_del_archivo_no_la_de_la_portada() {
        // Salían todas «620×749» porque ese es el tamaño de la portada.
        let l = parse_listing(&entrada_patreon("111", 3584, 4800)).unwrap();
        assert_eq!(l.items[0].width, 3584);
        assert_eq!(l.items[0].height, 4800);
        assert_eq!(l.items[0].resolution(), "3584×4800");
    }

    #[test]
    fn los_extractores_sin_file_siguen_funcionando() {
        // La corrección no debe romper a los demás: sin `file`, se usan las
        // claves planas de siempre.
        let json = r#"[[3, "https://ejemplo/foto.jpg", {
            "extension": "jpg", "width": 1080, "height": 1350,
            "display_url": "https://ejemplo/thumb.jpg"
        }]]"#;
        let l = parse_listing(json).unwrap();
        assert_eq!(l.items[0].width, 1080);
        assert_eq!(l.items[0].thumb_url, "https://ejemplo/thumb.jpg");
    }
}
