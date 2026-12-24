//! La ventana «Añadir enlaces»: qué se baja de cada vídeo y dónde se guarda.
//!
//! Con un solo vídeo se pueden pedir a yt-dlp las calidades que tiene de
//! verdad, con lo que ocupa cada una. Con varios se elige una para todos.

use super::*;
use calidad::{Info, Sonido, TOPES};

/// Lo elegido para los enlaces que se están dando de alta.
pub struct Alta {
    pub calidad: Calidad,
    /// `None` = la de Ajustes, con su subcarpeta por autor.
    pub carpeta: Option<PathBuf>,
}

enum Consulta {
    Ninguna,
    Leyendo,
    Lista(Box<Info>),
    Fallo(String),
}

pub struct Ventana {
    texto: String,
    /// Enlaces del texto que bajará yt-dlp. Se recalcula al cambiar el texto
    /// y no en cada fotograma: puede haber cientos.
    videos: Vec<String>,
    enlaces: usize,
    calidad: Calidad,
    carpeta: Option<PathBuf>,
    consulta: Consulta,
    /// Número de la última consulta pedida. Ver `Ev::Calidades`.
    num: u64,
}

/// Lo que se puede pegar: también torrents y eMule, que van a su pestaña.
pub fn es_enlace(l: &str) -> bool {
    let l = l.trim_start().as_bytes();
    ["http://", "https://", "magnet:", "ed2k://"].iter().any(|p| l.len() > p.len() && l[..p.len()].eq_ignore_ascii_case(p.as_bytes()))
}

/// Los enlaces que irán a yt-dlp, y cuántos hay en total.
fn repartir(texto: &str) -> (Vec<String>, usize) {
    let todos: Vec<&str> = texto.lines().map(str::trim).filter(|l| es_enlace(l)).collect();
    let videos = todos
        .iter()
        .filter(|u| u.starts_with("http"))
        .filter(|u| engine_for_url(u) == Engine::YtDlp)
        // Estos se abren en Perfil o tienen motor propio (ver `add_url_ext`).
        .filter(|u| threads::clasificar(u).is_none() && !ehentai::es_ehentai(u) && !es_huggingface(u))
        .map(|u| u.to_string())
        .collect();
    (videos, todos.len())
}

fn aprox(bytes: u64) -> String {
    if bytes == 0 { String::new() } else { format!("≈ {}", fmt_size(bytes as f64)) }
}

fn nombre_calidad(c: Calidad) -> String {
    match c {
        Calidad::Video { tope: None, .. } => msg_lang("La mejor que haya", "The best there is").into(),
        Calidad::Video { tope: Some(t), .. } => match t {
            2160 => "2160p (4K)".into(),
            1440 => "1440p (2K)".into(),
            1080 => "1080p (Full HD)".into(),
            720 => "720p (HD)".into(),
            t => format!("{t}p"),
        },
        Calidad::Audio(s) => s.nombre().into(),
    }
}

fn nota_sonido(s: Sonido) -> &'static str {
    match s {
        Sonido::Mp3 => msg_lang("lo reproduce todo; se convierte y pierde un poco", "plays everywhere; converted, loses a little"),
        Sonido::M4a => msg_lang("AAC; YouTube ya lo da así y no se convierte", "AAC; YouTube already serves it, so no conversion"),
        Sonido::Opus => msg_lang("el mejor de YouTube, sin convertir", "YouTube's best, not converted"),
    }
}

/// Elige entre vídeo y sonido, y dentro de cada uno la calidad. Con `info`,
/// las de ese vídeo; sin él, las habituales.
fn elegir(ui: &mut egui::Ui, c: &mut Calidad, info: Option<&Info>, id: &str) {
    let audio = c.es_audio();
    ui.horizontal(|ui| {
        if ui.selectable_label(!audio, msg_lang("🎬 Vídeo", "🎬 Video")).clicked() && audio {
            *c = Calidad::default();
        }
        if ui.selectable_label(audio, msg_lang("🎵 Solo sonido", "🎵 Audio only")).clicked() && !audio {
            *c = Calidad::Audio(Sonido::Mp3);
        }
    });
    ui.add_space(4.0);
    if c.es_audio() {
        for s in Sonido::TODOS {
            let pesa = match (info, s) {
                (None, _) => String::new(),
                // MP3 se convierte a unos 245 kbps; los otros se copian.
                (Some(i), Sonido::Mp3) => aprox(i.segundos * 245_000 / 8),
                (Some(i), _) => aprox(i.audio_bytes),
            };
            ui.horizontal(|ui| {
                ui.radio_value(c, Calidad::Audio(s), s.nombre());
                ui.label(RichText::new(nota_sonido(s)).size(11.5).color(MUTED()));
                ui.label(RichText::new(pesa).size(11.5).color(CYAN()));
            });
        }
        return;
    }
    let Calidad::Video { mut tope, mut mp4 } = *c else { return };
    match info.filter(|i| !i.opciones.is_empty()) {
        Some(i) => {
            egui::ScrollArea::vertical().id_source(id).max_height(190.0).show(ui, |ui| {
                for (n, o) in i.opciones.iter().enumerate() {
                    // La primera es «la mejor»: así se guarda, sin tope.
                    let suyo = if n == 0 { None } else { Some(o.res) };
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut tope, suyo, RichText::new(format!("{}p", o.res)).strong());
                        let mut mas = if o.ancho > 0 { format!("{}×{}", o.ancho, o.alto) } else { String::new() };
                        if o.fps > 30 {
                            mas += &format!(" · {} fps", o.fps);
                        }
                        if o.hdr {
                            mas += " · HDR";
                        }
                        ui.label(RichText::new(mas).size(11.5).color(MUTED()));
                        ui.label(RichText::new(aprox(o.bytes)).size(11.5).color(CYAN()));
                    });
                }
            });
        }
        None => {
            ui.horizontal(|ui| {
                ui.label(msg_lang("Calidad:", "Quality:"));
                egui::ComboBox::from_id_source(id)
                    .selected_text(nombre_calidad(*c))
                    .width(190.0)
                    .show_ui(ui, |ui| {
                        for t in std::iter::once(None).chain(TOPES.map(Some)) {
                            ui.selectable_value(&mut tope, t, nombre_calidad(Calidad::Video { tope: t, mp4 }));
                        }
                    });
            });
            if tope.is_some() {
                ui.label(
                    RichText::new(msg_lang("Si un vídeo no llega a esa calidad, se baja la mejor que tenga por debajo.", "If a video does not reach that quality, the best one below it is downloaded."))
                        .size(11.5)
                        .color(MUTED()),
                );
            }
        }
    }
    ui.checkbox(&mut mp4, msg_lang("En MP4, que lo abre cualquier reproductor", "As MP4, which every player opens"));
    *c = Calidad::Video { tope, mp4 };
}

/// La etiqueta de calidad de una fila: enseña la que tiene y deja cambiarla
/// mientras no se haya empezado a bajar.
pub fn boton_calidad(ui: &mut egui::Ui, r: &Row) -> Option<Calidad> {
    let etiqueta = r.calidad.etiqueta();
    let se_puede = matches!(r.status, Status::Error(_)) || (r.downloaded == 0 && matches!(r.status, Status::Queued | Status::Paused));
    if !se_puede {
        if !etiqueta.is_empty() {
            ui.label(RichText::new(etiqueta).size(11.0).color(CYAN()));
        }
        return None;
    }
    let texto = if etiqueta.is_empty() { msg_lang("Calidad", "Quality").to_string() } else { etiqueta };
    let mut nueva = None;
    ui.menu_button(RichText::new(texto).size(11.0).color(CYAN()), |ui| {
        let mp4 = matches!(r.calidad, Calidad::Video { mp4: true, .. });
        let videos = std::iter::once(None).chain(TOPES.map(Some)).map(|tope| Calidad::Video { tope, mp4 });
        for c in videos.chain(Sonido::TODOS.map(Calidad::Audio)) {
            if ui.selectable_label(r.calidad == c, nombre_calidad(c)).clicked() {
                nueva = Some(c);
                ui.close_menu();
            }
        }
    });
    nueva.filter(|c| *c != r.calidad)
}

impl App {
    pub fn abrir_anadir(&mut self) {
        if self.anadir.is_none() {
            self.anadir = Some(Ventana {
                texto: String::new(),
                videos: Vec::new(),
                enlaces: 0,
                calidad: Calidad::de_clave(&self.settings.calidad),
                carpeta: None,
                consulta: Consulta::Ninguna,
                num: 0,
            });
        }
    }

    pub fn recibir_calidades(&mut self, num: u64, r: Result<Info, String>) {
        let Some(v) = &mut self.anadir else { return };
        if v.num != num {
            return;
        }
        v.consulta = match r {
            Ok(i) => {
                // Lo que se había elegido a ciegas puede no existir en este.
                if let Calidad::Video { tope: Some(t), mp4 } = v.calidad {
                    let tope = i.opciones.iter().skip(1).map(|o| o.res).find(|r| *r <= t);
                    let mejor = i.opciones.first().is_none_or(|o| o.res <= t);
                    v.calidad = Calidad::Video { tope: if mejor { None } else { tope }, mp4 };
                }
                Consulta::Lista(Box::new(i))
            }
            Err(e) => Consulta::Fallo(e),
        };
    }

    pub fn ventana_anadir(&mut self, ctx: &egui::Context) {
        // Se saca para poder usar `self` dentro; si sigue abierta, se devuelve.
        let Some(mut v) = self.anadir.take() else { return };
        let lang = self.settings.lang;
        let (mut abierta, mut cancelar) = (true, false);
        let (mut anadir, mut empezar, mut consultar) = (false, false, false);
        egui::Window::new(t(lang, "add.title"))
            .open(&mut abierta)
            .default_size([600.0, 420.0])
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .collapsible(false)
            .show(ctx, |ui| {
                ui.label(RichText::new(t(lang, "add.hint")).color(MUTED()));
                let alto = if v.videos.len() == 1 && v.enlaces == 1 { 2 } else { 7 };
                let cambio = egui::ScrollArea::vertical()
                    .id_source("anadir_texto")
                    .max_height(170.0)
                    .show(ui, |ui| ui.add(egui::TextEdit::multiline(&mut v.texto).desired_rows(alto).desired_width(f32::INFINITY)).changed())
                    .inner;
                if cambio {
                    let antes = std::mem::take(&mut v.videos);
                    (v.videos, v.enlaces) = repartir(&v.texto);
                    if v.videos != antes {
                        v.consulta = Consulta::Ninguna;
                        v.num = 0;
                    }
                }
                if !v.videos.is_empty() {
                    ui.add_space(6.0);
                    card_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        self.parte_video(ui, &mut v, &mut consultar);
                    });
                }
                ui.add_space(6.0);
                self.parte_carpeta(ui, &mut v);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(v.enlaces > 0, |ui| {
                        if primary_button(ui, msg_lang("⬇ Descargar", "⬇ Download")).clicked() {
                            (anadir, empezar) = (true, true);
                        }
                        if soft_button(ui, t(lang, "add.confirm")).clicked() {
                            anadir = true;
                        }
                    });
                    if ui.button(t(lang, "btn.cancel")).clicked() {
                        cancelar = true;
                    }
                });
            });
        if consultar {
            self.pedir_calidades(&mut v);
        }
        if anadir {
            self.dar_de_alta(v, empezar);
        } else if abierta && !cancelar {
            self.anadir = Some(v);
        }
    }

    fn parte_video(&mut self, ui: &mut egui::Ui, v: &mut Ventana, consultar: &mut bool) {
        let info = match &v.consulta {
            Consulta::Lista(i) => Some(i.as_ref()),
            _ => None,
        };
        if let Some(i) = info {
            ui.label(RichText::new(&i.titulo).strong().color(TEXT()));
            let linea = [i.autor.clone(), calidad::duracion(i.segundos)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  ");
            ui.label(RichText::new(linea).size(11.5).color(MUTED()));
            ui.add_space(4.0);
        } else if v.videos.len() > 1 {
            ui.label(RichText::new(i18n::para_los_videos(self.settings.lang, v.videos.len())).size(11.5).color(MUTED()));
        }
        elegir(ui, &mut v.calidad, info, "anadir_calidad");
        if v.videos.len() == 1 && info.is_none() {
            ui.add_space(4.0);
            match &v.consulta {
                Consulta::Leyendo => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(msg_lang("Mirando qué calidades tiene…", "Checking which qualities it has…")).color(MUTED()));
                    });
                }
                _ if self.ytdlp_cmd.is_none() => {
                    ui.label(RichText::new(msg_lang("Falta yt-dlp: instálalo en Ajustes.", "yt-dlp is missing: install it in Settings.")).color(AMBER()));
                }
                c => {
                    if let Consulta::Fallo(e) = c {
                        ui.label(RichText::new(e).size(11.5).color(AMBER()));
                    }
                    *consultar = soft_button(ui, msg_lang("🔍 Ver las calidades de este vídeo", "🔍 See this video's qualities")).clicked();
                }
            }
        }
        if self.ffmpeg_cmd.is_none() {
            ui.label(
                RichText::new(msg_lang(
                    "Sin ffmpeg no se puede guardar solo el sonido ni pasar de 720p en YouTube: instálalo en Ajustes.",
                    "Without ffmpeg, audio only and more than 720p on YouTube are not possible: install it in Settings.",
                ))
                .size(11.5)
                .color(AMBER()),
            );
        }
        if self.js.is_none() && v.videos.iter().any(|u| is_youtube(u)) {
            ui.add_space(4.0);
            ui.label(RichText::new(msg_lang("YouTube puede esconder calidades si no hay un motor de JavaScript.", "YouTube may hide qualities without a JavaScript engine.")).size(11.5).color(AMBER()));
            self.boton_deno(ui);
        }
    }

    fn parte_carpeta(&mut self, ui: &mut egui::Ui, v: &mut Ventana) {
        ui.label(RichText::new(msg_lang("GUARDAR EN", "SAVE TO")).size(11.0).color(MUTED()).strong());
        let ruta = v.carpeta.as_ref().map_or_else(|| self.settings.dest.clone(), |c| c.display().to_string());
        ui.add(egui::Label::new(RichText::new(&ruta).color(TEXT())).truncate()).on_hover_text(&ruta);
        ui.horizontal_wrapped(|ui| {
            if soft_button(ui, msg_lang("🗀 Elegir carpeta…", "🗀 Choose folder…")).clicked() {
                if let Some(d) = rfd::FileDialog::new().set_directory(&ruta).pick_folder() {
                    v.carpeta = Some(d);
                }
            }
            for n in self.nubes.iter() {
                if ui.selectable_label(v.carpeta.as_ref() == Some(&n.ruta), &n.nombre).on_hover_text(n.ruta.display().to_string()).clicked() {
                    v.carpeta = Some(n.ruta.clone());
                }
            }
            if v.carpeta.is_some() && ui.button(msg_lang("La de siempre", "The usual one")).clicked() {
                v.carpeta = None;
            }
        });
        let nota = if self.nubes.is_empty() {
            msg_lang(
                "Para guardar en la nube, instala su programa de escritorio (OneDrive, Google Drive, Dropbox, MEGA…): su carpeta aparecerá aquí.",
                "To save to the cloud, install its desktop program (OneDrive, Google Drive, Dropbox, MEGA…): its folder will show up here.",
            )
        } else if nube::dentro(std::path::Path::new(&ruta), &self.nubes) {
            msg_lang(
                "Se baja aparte y se pone ahí cuando está entero; subirlo es cosa del programa de tu nube.",
                "It is downloaded elsewhere and placed there once complete; your cloud's own program uploads it.",
            )
        } else {
            return;
        };
        ui.label(RichText::new(nota).size(11.5).color(MUTED()));
    }

    fn pedir_calidades(&mut self, v: &mut Ventana) {
        let (Some(programa), Some(url)) = (self.ytdlp_cmd.clone(), v.videos.first().cloned()) else { return };
        self.consulta_num += 1;
        v.num = self.consulta_num;
        v.consulta = Consulta::Leyendo;
        let (num, tx, js) = (v.num, self.tx.clone(), self.js.clone());
        let (cookies, bitrate) = (cookie_args(&self.settings), self.settings.prefer_bitrate);
        self.rt.spawn(async move {
            let r = consultar_calidades(programa, url, cookies, js, bitrate).await;
            let _ = tx.send(Ev::Calidades(num, r));
        });
    }

    fn dar_de_alta(&mut self, v: Ventana, empezar: bool) {
        let antes = self.next_id;
        self.alta = Some(Alta { calidad: v.calidad, carpeta: v.carpeta });
        let n = self.add_plain_urls(&v.texto);
        self.alta = None;
        // Lo que ya se sabe del vídeo consultado: su título y su portada.
        if let (Consulta::Lista(i), [_]) = (v.consulta, v.videos.as_slice()) {
            if let Some(r) = self.rows.iter_mut().find(|r| r.id > antes && r.engine == Engine::YtDlp) {
                r.titulo = i.titulo;
                r.thumb_url = i.miniatura;
            }
        }
        if empezar {
            for i in 0..self.rows.len() {
                if self.rows[i].id > antes && self.rows[i].repetida.is_none() {
                    self.start_row(i);
                }
            }
        }
        self.toast(i18n::added_links(self.settings.lang, n));
    }

    pub fn ajuste_calidad(&mut self, ui: &mut egui::Ui) {
        ui.label(msg_lang("Vídeos nuevos (YouTube, TikTok…):", "New videos (YouTube, TikTok…):"));
        let mut c = Calidad::de_clave(&self.settings.calidad);
        elegir(ui, &mut c, None, "ajuste_calidad");
        self.settings.calidad = c.clave();
    }

    /// Botón de instalar Deno, o su progreso.
    fn boton_deno(&mut self, ui: &mut egui::Ui) {
        if self.js_installing {
            ui.add(egui::ProgressBar::new(self.js_progress).fill(CYAN()).show_percentage());
        } else if soft_button(ui, msg_lang("Instalar Deno (unos 45 MB)", "Install Deno (about 45 MB)")).clicked() {
            self.js_installing = true;
            self.js_progress = 0.0;
            self.rt.spawn(install_deno(self.client.clone(), self.tx.clone()));
        }
    }

    pub fn ajuste_motor_js(&mut self, ui: &mut egui::Ui) {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(640.0));
            ui.label(RichText::new(msg_lang("JAVASCRIPT PARA YOUTUBE", "JAVASCRIPT FOR YOUTUBE")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            match &self.js {
                Some(m) => {
                    ui.label(RichText::new(format!("{}: {}", m.tipo, msg_lang("listo ✔", "ready ✔"))).color(GREEN()));
                    if !m.ruta.is_empty() {
                        ui.label(RichText::new(&m.ruta).size(11.5).color(MUTED()));
                    }
                }
                None => {
                    ui.label(RichText::new(msg_lang("No hay ninguno instalado", "None installed")).color(AMBER()));
                    self.boton_deno(ui);
                    ui.label(
                        RichText::new(msg_lang(
                            "yt-dlp lo necesita para leer todas las calidades de YouTube. Deno es el que recomienda, y es de código abierto. También sirve Node 22 o posterior.",
                            "yt-dlp needs it to read every YouTube quality. Deno is the one it recommends, and it is open source. Node 22 or later works too.",
                        ))
                        .size(11.5)
                        .color(MUTED()),
                    );
                }
            }
        });
        ui.add_space(12.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_los_videos_dejan_elegir_calidad() {
        let (v, n) = repartir(
            "https://www.youtube.com/watch?v=abc12345678\n nota suelta\nhttps://mega.nz/file/ABC12345#LLAVE\n\
             https://ejemplo.org/foto.jpg\nhttps://e-hentai.org/g/1/abcdef0123/\nhttps://youtu.be/abc12345678",
        );
        assert_eq!(n, 5);
        assert_eq!(v, ["https://www.youtube.com/watch?v=abc12345678", "https://youtu.be/abc12345678"]);
        // Torrents y eMule cuentan, pero no son de yt-dlp.
        let (v, n) = repartir("magnet:?xt=urn:btih:aa\nED2K://|file|a|1|b|/\nmagnet:\nñ\nhttp://");
        assert!(v.is_empty());
        assert_eq!(n, 2);
    }
}
