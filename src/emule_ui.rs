//! La pestaña eMule: buscar, y abrir lo encontrado en eMule o aMule.

use super::*;
use emule::{Hallazgo, Juntos, Salida, Tipo};
use std::collections::HashSet;

/// Cuántos enlaces se abren de una vez: cada uno es un aviso a otro programa.
const DE_GOLPE: usize = 20;

#[derive(Default)]
pub struct Estado {
    palabras: String,
    tipo: Tipo,
    min_mb: u32,
    juntos: Juntos,
    marcados: HashSet<[u8; 16]>,
    en_marcha: Option<tokio::task::AbortHandle>,
    /// De qué búsqueda es lo que llega: lo de una anterior se tira.
    vez: u64,
    fin: Option<Result<(usize, usize), String>>,
}

impl Estado {
    pub fn cuantos(&self) -> usize {
        self.juntos.lista.len()
    }

    pub fn llega(&mut self, vez: u64, v: Vec<Hallazgo>) {
        if vez == self.vez {
            self.juntos.sumar(v);
        }
    }

    pub fn termina(&mut self, vez: u64, r: Result<(usize, usize), String>) {
        if vez == self.vez {
            self.en_marcha = None;
            self.fin = Some(r);
        }
    }

    fn enlaces(&self) -> Vec<String> {
        self.juntos.lista.iter().filter(|h| self.marcados.contains(&h.hash)).map(Hallazgo::enlace).collect()
    }
}

impl App {
    fn emule_buscar(&mut self) {
        let palabras = self.emule.palabras.trim().to_string();
        // Con una o dos letras los servidores no contestan nada útil.
        if palabras.chars().count() < 3 {
            self.toast(msg_lang("Escribe al menos tres letras.", "Type at least three letters."));
            return;
        }
        // Las mismas condiciones que los torrents: quien allí ha pedido no salir
        // sin su VPN o su proxy no espera que aquí se haga.
        let proxy = match torrents_ui::aviso_proxy(&self.settings.torrent, &self.settings.proxy_url) {
            Ok(p) => p,
            Err(e) => return self.toast(e),
        };
        let adaptador = self.settings.torrent.adaptador.clone();
        if !torrents::hay_vpn(&adaptador) {
            let e = i18n::vpn_no_esta(&adaptador);
            return self.toast(i18n::emule_error(&e));
        }
        let e = &mut self.emule;
        if let Some(t) = e.en_marcha.take() {
            t.abort();
        }
        e.vez += 1;
        e.fin = None;
        e.juntos = Juntos::default();
        e.marcados.clear();
        let (vez, tipo, min) = (e.vez, e.tipo, u64::from(e.min_mb) << 20);
        let lista = match self.settings.emule_lista.trim() {
            "" => emule::LISTA.to_string(),
            l => l.to_string(),
        };
        let (tx, http) = (self.tx.clone(), red::vigente(&self.client));
        let tarea = self.rt.spawn(async move {
            let servidores = match bajar_lista(&http, &lista).await {
                Ok(v) if !v.is_empty() => v,
                _ => emule::de_reserva(),
            };
            let t = tx.clone();
            let r = emule::buscar(&servidores, &palabras, tipo, min, &Salida { proxy, adaptador }, move |v| {
                let _ = t.send(Ev::Emule(vez, v));
            })
            .await;
            let _ = tx.send(Ev::EmuleFin(vez, r.map_err(|e| e.to_string())));
        });
        self.emule.en_marcha = Some(tarea.abort_handle());
    }

    fn emule_abrir(&mut self, enlaces: Vec<String>) {
        for e in enlaces.iter().take(DE_GOLPE) {
            let _ = open::that_detached(e);
        }
        // Que no haya quien los abra no siempre se puede saber: en Linux el
        // sistema contesta que sí antes de mirarlo.
        self.toast(if enlaces.len() > DE_GOLPE {
            msg_lang(
                "Se han abierto los 20 primeros. Para el resto, copia los enlaces y pégalos en eMule.",
                "The first 20 were opened. For the rest, copy the links and paste them into eMule.",
            )
        } else {
            msg_lang(
                "Enviado a eMule. Si no se abre nada, instala eMule (Windows) o aMule (Linux y macOS).",
                "Sent to eMule. If nothing opens, install eMule (Windows) or aMule (Linux and macOS).",
            )
        });
    }

    pub fn emule_ui(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new(msg_lang("Buscar en la red de eMule", "Search the eMule network")).size(24.0).strong().color(Color32::WHITE));
        ui.add_space(4.0);
        ui.label(
            RichText::new(msg_lang(
                "Busca aquí y descarga con eMule o aMule, que son libres: los enlaces se abren en ellos.",
                "Search here and download with eMule or aMule, both free software: links open in them.",
            ))
            .color(MUTED()),
        );
        ui.add_space(12.0);
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(900.0));
            let mut ir = false;
            ui.horizontal(|ui| {
                let r = ui.add_sized(
                    [380.0, 30.0],
                    egui::TextEdit::singleline(&mut self.emule.palabras)
                        .hint_text(pista_gris(msg_lang("Palabras que busques", "Words to look for"))),
                );
                ir = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let nombre = |t| match t {
                    Tipo::Todo => msg_lang("Todo", "Everything"),
                    Tipo::Video => msg_lang("Vídeo", "Video"),
                    Tipo::Sonido => msg_lang("Sonido", "Audio"),
                    Tipo::Imagen => msg_lang("Imágenes", "Images"),
                    Tipo::Documento => msg_lang("Documentos", "Documents"),
                    Tipo::Programa => msg_lang("Programas y comprimidos", "Programs & archives"),
                };
                egui::ComboBox::from_id_source("emule_tipo").width(150.0).selected_text(nombre(self.emule.tipo)).show_ui(ui, |ui| {
                    for t in [Tipo::Todo, Tipo::Video, Tipo::Sonido, Tipo::Imagen, Tipo::Documento, Tipo::Programa] {
                        ui.selectable_value(&mut self.emule.tipo, t, nombre(t));
                    }
                });
                ui.label(RichText::new(msg_lang("Desde", "At least")).size(12.0).color(MUTED()));
                ui.add(egui::DragValue::new(&mut self.emule.min_mb).suffix(" MB").range(0..=4095));
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if let Some(t) = &self.emule.en_marcha {
                    ui.spinner();
                    ui.label(RichText::new(msg_lang("Preguntando a los servidores…", "Asking the servers…")).color(CYAN()));
                    if ui.small_button(msg_lang("Parar", "Stop")).clicked() {
                        t.abort();
                        self.emule.en_marcha = None;
                    }
                } else {
                    ir |= primary_button(ui, msg_lang("🔍  Buscar", "🔍  Search")).clicked();
                }
                match &self.emule.fin {
                    Some(Ok((bien, total))) => {
                        ui.label(RichText::new(i18n::emule_resumen(self.emule.cuantos(), *bien, *total)).size(12.0).color(MUTED()));
                    }
                    Some(Err(e)) => {
                        ui.label(RichText::new(i18n::emule_error(e)).size(12.0).color(RED()));
                    }
                    None => {}
                }
            });
            ui.label(
                RichText::new(msg_lang(
                    "⚠ Aquí cualquiera pone el nombre que quiera: desconfía de los programas y de lo que no pese lo que debería. Descarga solo material legal.",
                    "⚠ Anyone can name a file anything here: be wary of programs and of anything that is not the size it should be. Download only legal material.",
                ))
                .size(11.0)
                .color(AMBER()),
            );
            ui.label(
                RichText::new(msg_lang(
                    "Los servidores ven tu dirección y lo que buscas. Se respetan la VPN y el proxy elegidos en Torrent.",
                    "The servers see your address and what you search for. The VPN and proxy chosen in Torrent are respected.",
                ))
                .size(11.0)
                .color(MUTED()),
            );
            if ir {
                self.emule_buscar();
            }
            egui::CollapsingHeader::new(RichText::new(msg_lang("Lista de servidores", "Server list")).size(12.0).color(MUTED())).show(ui, |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.settings.emule_lista).hint_text(pista_gris(emule::LISTA)).desired_width(480.0));
                ui.label(
                    RichText::new(msg_lang(
                        "Un server.met. Si no se puede bajar, se usan ocho servidores conocidos.",
                        "A server.met. If it cannot be downloaded, eight well-known servers are used.",
                    ))
                    .size(11.0)
                    .color(MUTED()),
                );
            });
        });
        ui.add_space(10.0);
        if self.emule.juntos.lista.is_empty() {
            return;
        }
        let n = self.emule.marcados.len();
        ui.horizontal(|ui| {
            ui.add_enabled_ui(n > 0, |ui| {
                if primary_button(ui, &i18n::emule_abrir(n)).clicked() {
                    let v = self.emule.enlaces();
                    self.emule_abrir(v);
                }
                if soft_button(ui, msg_lang("📋  Copiar enlaces", "📋  Copy links")).clicked() {
                    let v = self.emule.enlaces().join("\n");
                    ui.ctx().copy_text(v);
                    self.toast(msg_lang("Enlaces copiados.", "Links copied."));
                }
                if soft_button(ui, msg_lang("Desmarcar", "Unselect")).clicked() {
                    self.emule.marcados.clear();
                }
            });
        });
        ui.add_space(6.0);
        self.emule_tabla(ui);
    }

    fn emule_tabla(&mut self, ui: &mut egui::Ui) {
        let mut abrir = None;
        let Estado { juntos, marcados, .. } = &mut self.emule;
        TableBuilder::new(ui)
            .striped(true)
            .auto_shrink([false, false])
            .max_scroll_height(f32::INFINITY)
            .min_scrolled_height(0.0)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(26.0))
            .column(Column::remainder().at_least(200.0).clip(true))
            .column(Column::exact(90.0))
            .column(Column::exact(90.0))
            .column(Column::exact(90.0))
            .column(Column::exact(44.0))
            .header(24.0, |mut h| {
                for c in [
                    "",
                    msg_lang("ARCHIVO", "FILE"),
                    msg_lang("TAMAÑO", "SIZE"),
                    msg_lang("FUENTES", "SOURCES"),
                    msg_lang("ENTERAS", "COMPLETE"),
                    "",
                ] {
                    h.col(|ui| {
                        ui.label(RichText::new(c).size(11.0).color(MUTED()).strong());
                    });
                }
            })
            .body(|body| {
                body.rows(26.0, juntos.lista.len(), |mut fila| {
                    let h = &juntos.lista[fila.index()];
                    fila.col(|ui| {
                        let mut si = marcados.contains(&h.hash);
                        if ui.checkbox(&mut si, "").changed() {
                            if si {
                                marcados.insert(h.hash);
                            } else {
                                marcados.remove(&h.hash);
                            }
                        }
                    });
                    fila.col(|ui| {
                        if h.ejecutable() {
                            ui.label(RichText::new("⚠").color(AMBER())).on_hover_text(msg_lang(
                                "Se ejecuta al abrirlo: comprueba de dónde sale antes de hacerlo.",
                                "It runs when opened: check where it comes from first.",
                            ));
                        }
                        ui.add(egui::Label::new(RichText::new(&h.nombre).size(12.5)).truncate());
                    });
                    fila.col(|ui| {
                        ui.label(RichText::new(fmt_size(h.bytes as f64)).size(12.0).color(MUTED()));
                    });
                    fila.col(|ui| {
                        ui.label(RichText::new(h.fuentes.to_string()).size(12.0).color(if h.fuentes > 4 { GREEN() } else { AMBER() }));
                    });
                    fila.col(|ui| {
                        ui.label(RichText::new(h.completas.to_string()).size(12.0).color(if h.completas > 0 { GREEN() } else { MUTED() }));
                    });
                    fila.col(|ui| {
                        if ui.small_button("⬇").on_hover_text(msg_lang("Abrir en eMule o aMule", "Open in eMule or aMule")).clicked() {
                            abrir = Some(h.enlace());
                        }
                    });
                });
            });
        if let Some(e) = abrir {
            self.emule_abrir(vec![e]);
        }
    }
}

async fn bajar_lista(http: &reqwest::Client, url: &str) -> anyhow::Result<Vec<std::net::SocketAddrV4>> {
    let r = http.get(url).timeout(Duration::from_secs(12)).send().await?.error_for_status()?;
    if r.content_length().is_some_and(|n| n > 2 << 20) {
        anyhow::bail!("lista demasiado grande");
    }
    emule::leer_lista(&r.bytes().await?)
}
