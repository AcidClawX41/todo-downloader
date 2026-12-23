//! Lo que se ve y se decide del control de la cola (ver `control.rs`).

use crate::control::{self, Horario};
use crate::*;

/// Lo que se recuerda entre fotogramas.
#[derive(Default)]
pub struct Control {
    /// El usuario ha pedido bajar ya: hasta que vuelva a ser la hora.
    saltado: bool,
    fuera: bool,
    /// Paradas por el horario, no por el usuario: siguen solas.
    paradas: std::collections::HashSet<u64>,
    /// Lo acabado desde que la cola se puso en marcha: bien y mal.
    lote: (usize, usize),
    en_marcha: bool,
    /// Trabaja el hilo de fondo: la ventana no se está pintando (ver `ventana`).
    sin_ver: bool,
}

pub enum Mover {
    Primero,
    /// Cambiarse con otra fila.
    Con(usize),
}

pub fn kib(v: &mut u32) -> egui::DragValue<'_> {
    egui::DragValue::new(v).speed(25).range(0..=1_000_000).custom_formatter(|n, _| {
        if n < 1.0 { msg_lang("sin límite", "no limit").into() } else { format!("{n:.0} KB/s") }
    }).custom_parser(|s| s.trim_end_matches(|c: char| !c.is_ascii_digit()).trim().parse().ok())
}

fn reloj(v: &mut u16) -> egui::DragValue<'_> {
    egui::DragValue::new(v)
        .speed(5)
        .range(0..=1439)
        .custom_formatter(|n, _| control::hora(n as u16))
        .custom_parser(|s| control::leer_hora(s).map(f64::from))
}

impl App {
    fn dentro_de_horario(&self) -> bool {
        self.control.saltado || self.settings.horario.dentro(control::minuto_del_dia())
    }

    /// Pone el límite, abre o cierra la cola según la hora, y avisa cuando
    /// acaba. En cada fotograma: son cuatro comparaciones.
    pub fn atender_control(&mut self, ctx: &egui::Context) {
        let h = &self.settings.horario;
        if h.dentro(control::minuto_del_dia()) {
            self.control.saltado = false;
        }
        let dentro = self.dentro_de_horario();
        let parar = !dentro && self.settings.horario.fuera_kbps == 0;
        self.control.fuera = !dentro;
        let tope = if dentro || parar { self.settings.limite_kbps } else { self.settings.horario.fuera_kbps };
        limite::COLA.poner(tope);
        control::cola().aforo(if parar { 0 } else { self.settings.concurrency });
        if parar {
            for r in &self.rows {
                // Lo que está terminando (comprobar, mover) se deja acabar.
                if matches!(r.status, Status::Downloading | Status::Resolving) && !r.cancel.swap(true, Ordering::Relaxed) {
                    self.control.paradas.insert(r.id);
                }
            }
        }
        if !self.control.paradas.is_empty() {
            // Ya paradas, vuelven a la cola: esperarán a que haya hueco.
            for i in 0..self.rows.len() {
                if self.rows[i].status == Status::Paused && self.control.paradas.remove(&self.rows[i].id) {
                    self.start_row(i);
                }
            }
            let quedan: std::collections::HashSet<u64> =
                self.rows.iter().filter(|r| r.status.is_active()).map(|r| r.id).collect();
            self.control.paradas.retain(|id| quedan.contains(id));
        }
        self.avisar_al_acabar(ctx);
    }

    pub fn sin_ver(&mut self, si: bool) {
        self.control.sin_ver = si;
    }

    fn avisar_al_acabar(&mut self, ctx: &egui::Context) {
        let activas = self.rows.iter().any(|r| r.status.is_active());
        if activas {
            self.control.en_marcha = true;
            return;
        }
        if !std::mem::take(&mut self.control.en_marcha) {
            return;
        }
        let (bien, mal) = std::mem::take(&mut self.control.lote);
        // En pausa no ha acabado: la ha parado el usuario.
        if !self.settings.avisar_fin || bien + mal == 0 || self.rows.iter().any(|r| r.status == Status::Paused) {
            return;
        }
        let texto = i18n::cola_acabada(self.settings.lang, bien, mal);
        // Minimizada, egui no se entera de que ha perdido el foco: lo sabría al
        // pintar.
        if self.control.sin_ver || !ctx.input(|i| i.focused) {
            avisos::enviar(msg_lang("Descargas terminadas", "Downloads finished"), &texto);
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        }
        self.toast(texto);
    }

    /// Una fila ha acabado.
    pub fn fila_acabada(&mut self, i: usize) {
        let r = &self.rows[i];
        if r.status != Status::Done {
            self.control.lote.1 += 1;
            return;
        }
        self.control.lote.0 += 1;
        if self.settings.historial && r.se_recuerda() {
            let c = r.clave_historial();
            self.historial.apuntar(&c);
        }
        let r = &self.rows[i];
        if self.settings.descomprimir && r.filename.to_ascii_lowercase().ends_with(".zip") {
            let (id, zip, tx) = (r.id, self.dir_de(r).join(&r.filename), self.tx.clone());
            self.rt.spawn_blocking(move || {
                let dicho = match control::descomprimir(&zip) {
                    Ok((n, d)) => i18n::zip_abierto(i18n::lang(), n, &d.display().to_string()),
                    Err(e) => i18n::zip_mal(i18n::lang(), &e.to_string()),
                };
                let _ = tx.send(Ev::ErrorDetail(id, dicho.clone()));
                let _ = tx.send(Ev::Toast(dicho));
            });
        }
    }

    /// Marca la fila recién añadida si ese enlace ya se bajó alguna vez.
    pub fn mirar_historial(&self, r: &mut Row) {
        if self.settings.historial && r.se_recuerda() {
            r.repetida = self.historial.hace(&r.clave_historial());
        }
    }

    pub fn avisos_de_cola(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.lang;
        if self.control.fuera && self.rows.iter().any(|r| r.status.is_active()) {
            let h = &self.settings.horario;
            let texto = if h.fuera_kbps == 0 {
                i18n::fuera_de_hora(lang, &control::hora(h.desde))
            } else {
                i18n::fuera_de_hora_lento(lang, h.fuera_kbps, &control::hora(h.desde))
            };
            self.aviso_suelto(ui, |app, ui| {
                ui.label(RichText::new(texto).size(12.0).color(AMBER()));
                if ui.small_button(msg_lang("Bajar ya sin esperar", "Download now anyway")).clicked() {
                    app.control.saltado = true;
                }
            });
            ui.add_space(8.0);
        }
        let n = self.rows.iter().filter(|r| r.repetida.is_some()).count();
        if n > 0 {
            self.aviso_suelto(ui, |app, ui| {
                ui.label(RichText::new(i18n::repetidas(lang, n)).size(12.0).color(AMBER()));
                if ui.small_button(msg_lang("Bajar otra vez", "Download again")).clicked() {
                    for i in 0..app.rows.len() {
                        if app.rows[i].repetida.is_some() {
                            app.start_row(i);
                        }
                    }
                }
                if ui.small_button(msg_lang("Quitar", "Remove")).clicked() {
                    app.rows.retain(|r| r.repetida.is_none());
                }
            });
            ui.add_space(8.0);
        }
    }

    /// Quién va antes que quién. `otra` es la fila con la que se cambia.
    pub fn mover(&mut self, i: usize, m: Mover) {
        let orden = |r: &Row| r.orden.load(Ordering::Relaxed);
        match m {
            Mover::Primero => {
                let antes = self.rows.iter().map(orden).min().unwrap_or(0) - 1;
                self.rows[i].orden.store(antes, Ordering::Relaxed);
            }
            Mover::Con(j) => {
                let (a, b) = (orden(&self.rows[i]), orden(&self.rows[j]));
                self.rows[i].orden.store(b, Ordering::Relaxed);
                self.rows[j].orden.store(a, Ordering::Relaxed);
            }
        }
    }

    pub fn ajuste_control(&mut self, ui: &mut egui::Ui) {
        let nota = |ui: &mut egui::Ui, s: &str| ui.label(RichText::new(s).size(11.5).color(MUTED()));
        ui.horizontal(|ui| {
            ui.label(msg_lang("Límite de velocidad de la cola:", "Queue speed limit:"));
            ui.add(kib(&mut self.settings.limite_kbps));
        });
        nota(ui, msg_lang(
            "Para todas juntas. Con yt-dlp y gallery-dl es aproximado: son programas aparte, y a cada uno le toca su parte al empezar. Los torrents y eMule tienen el suyo en su pestaña.",
            "For all of them together. With yt-dlp and gallery-dl it is approximate: they are separate programs, and each gets its share when it starts. Torrents and eMule have their own in their tab.",
        ));
        ui.add_space(6.0);
        let h: &mut Horario = &mut self.settings.horario;
        ui.checkbox(&mut h.activo, msg_lang("Bajar solo entre estas horas", "Only download between these hours"));
        if h.activo {
            ui.horizontal(|ui| {
                ui.label(msg_lang("De", "From"));
                ui.add(reloj(&mut h.desde));
                ui.label(msg_lang("a", "to"));
                ui.add(reloj(&mut h.hasta));
            });
            ui.horizontal(|ui| {
                ui.label(msg_lang("El resto del día:", "The rest of the day:"));
                let mut parar = h.fuera_kbps == 0;
                if ui.radio_value(&mut parar, true, msg_lang("parar", "stop")).clicked() {
                    h.fuera_kbps = 0;
                }
                if ui.radio_value(&mut parar, false, msg_lang("ir más despacio", "slow down")).clicked() && h.fuera_kbps == 0 {
                    h.fuera_kbps = 500;
                }
                if !parar {
                    ui.add(kib(&mut h.fuera_kbps).range(1..=1_000_000));
                }
            });
            nota(ui, msg_lang(
                "Todo Downloader tiene que estar abierto. No afecta a los torrents ni a eMule.",
                "Todo Downloader has to be open. It does not affect torrents or eMule.",
            ));
        }
        ui.add_space(6.0);
        ui.checkbox(&mut self.settings.avisar_fin, msg_lang("Avisar cuando acabe toda la cola", "Notify me when the whole queue is done"));
        ui.checkbox(&mut self.settings.descomprimir, msg_lang("Descomprimir los ZIP al acabar", "Extract ZIP files when done"));
        nota(ui, msg_lang(
            "En una carpeta con su nombre, y el ZIP se queda. Los que intentan escribir fuera de ella o se expanden sin medida se rechazan.",
            "Into a folder with its name; the ZIP stays. Those that try to write outside it or expand without limit are refused.",
        ));
    }

    pub fn ajuste_historial(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.lang;
        ui.checkbox(&mut self.settings.historial, msg_lang("Avisar si un enlace ya se bajó", "Warn when a link was already downloaded"));
        ui.label(
            RichText::new(i18n::historial_nota(lang, self.historial.cuantos())).size(11.5).color(MUTED()),
        );
    }
}
