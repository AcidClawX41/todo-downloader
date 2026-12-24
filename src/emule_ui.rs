//! La pestaña eMule: buscar en la red, bajar de ella sin otro programa, y ver
//! con quién.

use super::*;
use emule::motor::{self, Motor, Opciones, Vista};
use emule::{Enlace, Hallazgo, Juntos, Salida, Tipo};
use std::collections::HashSet;

type Hash = [u8; 16];

#[derive(Clone, Copy, PartialEq, Default)]
enum Apartado {
    #[default]
    Buscar,
    Descargas,
}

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
    apartado: Apartado,
    enlace: String,
    motor: Option<Arc<Motor>>,
    /// Con qué se abrió: si cambia, hay que volver a conectar.
    abierto_con: Option<(Opciones, Option<String>, String)>,
    vistas: Vec<Vista>,
    mirado: Option<Instant>,
    sin_acabar: HashSet<Hash>,
    detalle: Option<Hash>,
    pares: torrents_ui::Pares,
    banderas: paises::Banderas,
    borrar: Option<Hash>,
    /// En la última búsqueda, Kad encontró algo.
    con_kad: bool,
}

impl Estado {
    /// Las que no están enteras.
    pub fn bajando(&self) -> usize {
        self.vistas.iter().filter(|v| !v.acabada).count()
    }

    pub fn cerrar(&mut self) {
        if let Some(m) = self.motor.take() {
            m.cerrar();
        }
    }

    pub fn llega(&mut self, vez: u64, v: Vec<Hallazgo>) {
        if vez == self.vez {
            self.juntos.sumar(v);
        }
    }

    pub fn llega_kad(&mut self, vez: u64, v: Vec<Hallazgo>) {
        if vez == self.vez {
            self.con_kad = !v.is_empty();
            self.juntos.sumar_kad(v);
        }
    }

    pub fn termina(&mut self, vez: u64, r: Result<(usize, usize), String>) {
        if vez == self.vez {
            self.en_marcha = None;
            self.fin = Some(r);
        }
    }

    fn elegidos(&self) -> impl Iterator<Item = &Hallazgo> {
        self.juntos.lista.iter().filter(|h| self.marcados.contains(&h.hash))
    }
}

impl App {
    /// Por dónde se sale. Las mismas condiciones que los torrents: quien allí ha
    /// pedido no salir sin su VPN o su proxy no espera que aquí se haga.
    fn emule_salida(&self) -> Result<Salida, &'static str> {
        let proxy = torrents_ui::aviso_proxy(&self.settings.torrent, &self.settings.proxy_url)?;
        Ok(Salida { proxy, adaptador: self.settings.torrent.adaptador.clone() })
    }

    fn emule_servidores(&self) -> motor::Servidores {
        let lista = match self.settings.emule_lista.trim() {
            "" => emule::LISTA.to_string(),
            l => l.to_string(),
        };
        let http = red::vigente(&self.client);
        let kad = self.settings.emule.kad && !self.settings.torrent.proxy;
        Box::pin(async move {
            let nodos = async {
                if !kad {
                    return Vec::new();
                }
                bajar(&http, emule::kad::LISTA).await.and_then(|d| emule::kad::leer_lista(&d)).unwrap_or_default()
            };
            let servidores = async {
                match bajar(&http, &lista).await.and_then(|d| emule::leer_lista(&d)) {
                    Ok(v) if !v.is_empty() => v,
                    _ => emule::de_reserva(),
                }
            };
            let (servidores, nodos) = tokio::join!(servidores, nodos);
            motor::Entradas { servidores, nodos }
        })
    }

    /// El motor, abriéndolo si hace falta. `None` = no se puede, y ya se ha
    /// dicho por qué.
    fn emule_motor(&mut self) -> Option<Arc<Motor>> {
        if let Some(m) = &self.emule.motor {
            return Some(m.clone());
        }
        let r = self.emule_salida().map_err(String::from).and_then(|salida| {
            let o = self.settings.emule.clone();
            let con = (o.clone(), salida.proxy.clone(), salida.adaptador.clone());
            // Con otra ventana abierta la memoria es suya.
            let memoria = self.cola.is_some().then(|| dir_datos().join("emule"));
            let _rt = self.rt.enter();
            let m = Motor::abrir(self.emule_servidores(), memoria, &o, salida, true).map_err(|e| e.to_string())?;
            Ok((m, con))
        });
        match r {
            Ok((m, con)) => {
                self.emule.motor = Some(m.clone());
                self.emule.abierto_con = Some(con);
                self.emule.mirado = None;
                Some(m)
            }
            Err(e) => {
                self.toast(&e);
                None
            }
        }
    }

    /// Sigue con lo de la sesión anterior. Sin nada, no se conecta a nadie.
    pub fn recuperar_emule(&mut self) {
        let hay = std::fs::read_dir(dir_datos().join("emule"))
            .is_ok_and(|d| d.flatten().any(|e| e.path().extension().is_some_and(|x| x == "json")));
        if !hay || self.cola.is_none() {
            return;
        }
        let Some(m) = self.emule_motor() else { return };
        self.emule.apartado = Apartado::Descargas;
        if !self.settings.continuar_al_abrir {
            m.vistas().iter().filter(|v| !v.acabada).for_each(|v| m.pausar(&v.hash, true));
        }
    }

    /// Lo pegado fuera de la pestaña: se lleva a donde se ve bajar.
    pub fn emule_pegados(&mut self, v: Vec<Enlace>) {
        self.view = View::Emule;
        self.emule.apartado = Apartado::Descargas;
        self.emule_bajar(v);
    }

    pub fn emule_bajar(&mut self, v: Vec<Enlace>) {
        let Some(m) = self.emule_motor() else { return };
        let carpeta = self.alta.as_ref().and_then(|a| a.carpeta.clone()).unwrap_or_else(|| self.settings.emule_folder());
        let n = v.iter().filter(|e| m.anadir(e, &carpeta)).count();
        self.emule.mirado = None;
        self.toast(if n == 0 {
            msg_lang("Ya estaba en la lista.", "It was already in the list.").to_string()
        } else {
            i18n::emule_anadidos(n)
        });
    }

    /// Lo que hay que hacer aunque no se esté mirando la pestaña.
    pub fn atender_emule(&mut self) {
        let Some(m) = self.emule.motor.clone() else { return };
        if self.emule.mirado.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.emule.mirado = Some(Instant::now());
        m.limitar(self.settings.emule.baja_kbps, self.settings.emule.sube_kbps);
        self.emule.vistas = m.vistas();
        let mut acabados = Vec::new();
        let antes = std::mem::take(&mut self.emule.sin_acabar);
        for v in &self.emule.vistas {
            if !v.acabada {
                self.emule.sin_acabar.insert(v.hash);
            } else if antes.contains(&v.hash) {
                acabados.push(v.nombre.clone());
            }
        }
        for n in acabados {
            self.toast(i18n::emule_acabado(&n));
        }
    }

    fn emule_buscar(&mut self) {
        let palabras = self.emule.palabras.trim().to_string();
        // Con una o dos letras los servidores no contestan nada útil.
        if palabras.chars().count() < 3 {
            self.toast(msg_lang("Escribe al menos tres letras.", "Type at least three letters."));
            return;
        }
        let salida = match self.emule_salida() {
            Ok(s) => s,
            Err(e) => return self.toast(e),
        };
        if !torrents::hay_vpn(&salida.adaptador) {
            let e = i18n::vpn_no_esta(&salida.adaptador);
            return self.toast(i18n::emule_error(&e));
        }
        let e = &mut self.emule;
        if let Some(t) = e.en_marcha.take() {
            t.abort();
        }
        e.vez += 1;
        e.fin = None;
        e.con_kad = false;
        e.juntos = Juntos::default();
        e.marcados.clear();
        let (vez, tipo, min) = (e.vez, e.tipo, u64::from(e.min_mb) << 20);
        let (tx, servidores) = (self.tx.clone(), self.emule_servidores());
        let con_kad = self.settings.emule.kad && salida.proxy.is_none();
        let tarea = self.rt.spawn(async move {
            let motor::Entradas { servidores, nodos } = servidores.await;
            let t = tx.clone();
            let kad = emule::kad::Kad::nuevo(nodos, con_kad.then(|| dir_datos().join("emule").join("nodos")).as_deref(), salida.clone(), true);
            let por_kad = async {
                if con_kad { kad.buscar(&palabras, tipo, min).await.unwrap_or_default() } else { Vec::new() }
            };
            let por_servidores = emule::buscar(&servidores, &palabras, tipo, min, &salida, move |v| {
                let _ = t.send(Ev::Emule(vez, v));
            });
            let (mut r, v) = tokio::join!(por_servidores, por_kad);
            if r.is_err() && !v.is_empty() {
                r = Ok((0, servidores.len().min(8)));
            }
            let _ = tx.send(Ev::EmuleKad(vez, v));
            let _ = tx.send(Ev::EmuleFin(vez, r.map_err(|e| e.to_string())));
        });
        self.emule.en_marcha = Some(tarea.abort_handle());
    }

    pub fn emule_ui(&mut self, ui: &mut egui::Ui) {
        // Los dos apartados van dentro: son letras blancas sin fondo propio.
        self.cristal_si_hay_fondo(ui, |app, ui| {
            let explica = msg_lang("Busca y descarga desde aquí, sin instalar nada más.", "Search and download right here, with nothing else to install.");
            pinta_titulo(ui, msg_lang("Red de eMule", "eMule network"), RichText::new(explica));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                for (a, texto) in [
                    (Apartado::Buscar, msg_lang("🔍  Buscar", "🔍  Search").to_string()),
                    (Apartado::Descargas, format!("{} ({})", msg_lang("⬇  Descargas", "⬇  Downloads"), app.emule.vistas.len())),
                ] {
                    ui.selectable_value(&mut app.emule.apartado, a, RichText::new(texto).size(14.0));
                }
            });
        });
        ui.add_space(8.0);
        match self.emule.apartado {
            Apartado::Buscar => self.emule_busqueda(ui),
            Apartado::Descargas => self.emule_descargas(ui),
        }
    }

    fn emule_descargas(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().id_source("emule_descargas").auto_shrink([false, false]).show(ui, |ui| {
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width().min(880.0));
                fila(ui, |ui| {
                    ui.add_sized(
                        [440.0, 30.0],
                        campo(&mut self.emule.enlace).hint_text(pista_gris("ed2k://|file|…")),
                    );
                    if soft_button(ui, t(self.settings.lang, "btn.paste")).clicked() {
                        if let Ok(txt) = arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                            self.emule.enlace = txt;
                        }
                    }
                    if primary_button(ui, msg_lang("⬇  Descargar", "⬇  Download")).clicked() {
                        // Varios de una vez: al pegarlos, los saltos de línea se pierden.
                        let v: Vec<Enlace> =
                            self.emule.enlace.split("ed2k://").filter_map(|e| Enlace::leer(&format!("ed2k://{e}"))).collect();
                        if v.is_empty() {
                            self.toast(msg_lang("Pega un enlace ed2k:// de un archivo.", "Paste an ed2k:// link to a file."));
                        } else {
                            self.emule.enlace.clear();
                            self.emule_bajar(v);
                        }
                    }
                });
                self.emule_conexion(ui);
            });
            ui.add_space(4.0);
            self.plegable(ui, "emule_opts", msg_lang("Carpeta, límites y puerto", "Folder, limits & port"), Self::emule_opciones);
            ui.add_space(8.0);
            if self.emule.vistas.is_empty() {
                ui.add_space(40.0);
                self.mensaje_vacio(ui, "🐴", msg_lang("Busca algo, o pega un enlace ed2k.", "Search for something, or paste an ed2k link."));
            }
            let vistas = std::mem::take(&mut self.emule.vistas);
            for v in &vistas {
                self.emule_tarjeta(ui, v);
                ui.add_space(10.0);
            }
            self.emule.vistas = vistas;
        });
        self.emule_ventana_borrar(ui.ctx());
        ui.ctx().request_repaint_after(Duration::from_millis(700));
    }

    /// Una línea que dice cómo va la conexión.
    fn emule_conexion(&self, ui: &mut egui::Ui) {
        let Some(m) = &self.emule.motor else { return };
        let r = m.red();
        let (texto, color) = if r.sin_vpn {
            (i18n::vpn_esperando(&self.settings.torrent.adaptador), AMBER())
        } else if !r.oye && !self.settings.torrent.proxy {
            (i18n::emule_puerto_ocupado(r.puerto), AMBER())
        } else if let Some(s) = r.servidor {
            (i18n::emule_red(&s.to_string(), r.id_alto, r.puerto), if r.id_alto { GREEN() } else { AMBER() })
        } else if self.emule.vistas.is_empty() {
            return;
        } else {
            (msg_lang("Conectando con un servidor…", "Connecting to a server…").to_string(), MUTED())
        };
        ui.label(RichText::new(texto).size(11.5).color(color));
        if r.kad > 0 {
            ui.label(RichText::new(msg_lang("Kad: conectado, busca también sin servidores", "Kad: connected, also searching without servers")).size(11.5).color(GREEN()));
        }
        if r.servidor.is_some() && !r.id_alto {
            ui.label(
                RichText::new(msg_lang(
                    "Funciona, pero con menos gente. Para el ID alto, abre ese puerto TCP en el router o marca UPnP más abajo.",
                    "It works, but with fewer people. For a High ID, open that TCP port on your router or tick UPnP below.",
                ))
                .size(11.0)
                .color(MUTED()),
            );
        }
    }

    fn emule_opciones(&mut self, ui: &mut egui::Ui) {
        ui.set_max_width(ui.available_width().min(760.0)); // a secas, en una ventana estrecha ensancha la página
        let nota = |ui: &mut egui::Ui, es, en| {
            ui.label(RichText::new(msg_lang(es, en)).size(11.0).color(MUTED()));
            ui.add_space(4.0);
        };
        ui.add_space(4.0);
        fila(ui, |ui| {
            let mut dir = self.settings.emule_folder().to_string_lossy().into_owned();
            if ui.add_sized([380.0, 28.0], campo(&mut dir)).changed() {
                self.settings.emule_dir = dir;
            }
            if soft_button(ui, t(self.settings.lang, "btn.browse")).clicked() {
                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                    self.settings.emule_dir = d.to_string_lossy().into_owned();
                }
            }
        });
        ui.add_space(6.0);
        let o = &mut self.settings.emule;
        fila(ui, |ui| {
            let kib = |v| egui::DragValue::new(v).suffix(" KiB/s").range(0..=1_000_000);
            ui.label(msg_lang("↓ Bajada:", "↓ Download:"));
            ui.add(kib(&mut o.baja_kbps));
            ui.add_space(12.0);
            ui.label(msg_lang("↑ Subida:", "↑ Upload:"));
            ui.add(kib(&mut o.sube_kbps));
            ui.label(RichText::new(msg_lang("0 = sin límite", "0 = no limit")).size(11.0).color(MUTED()));
        });
        ui.checkbox(&mut o.compartir, msg_lang("Seguir compartiendo lo que ya está entero", "Keep sharing files once complete"));
        nota(
            ui,
            "Mientras algo se descarga, lo que ya tienes de ello se comparte: la red funciona así. Al quitarlo de la lista se deja de compartir.",
            "While something downloads, what you already have of it is shared: that is how the network works. Removing it from the list stops the sharing.",
        );
        ui.checkbox(&mut o.kad, msg_lang("Buscar también en Kad, la red sin servidores", "Also search Kad, the network without servers"));
        nota(
            ui,
            "Encuentra más gente, y sigue funcionando si se caen los servidores. Con un proxy no se usa: no pasaría por él.",
            "Finds more people, and keeps working if the servers go down. Not used with a proxy: it would bypass it.",
        );
        fila(ui, |ui| {
            ui.label(msg_lang("Puerto:", "Port:"));
            ui.add(egui::DragValue::new(&mut o.puerto).range(0..=65535));
            ui.checkbox(&mut o.upnp, msg_lang("Pedir al router que lo abra (UPnP)", "Ask the router to open it (UPnP)"));
        });
        let (pide, con_vpn) = (o.upnp && !self.settings.torrent.proxy, !self.settings.torrent.adaptador.is_empty());
        let router = self.emule.motor.as_ref().map(|m| m.red()).and_then(|r| Some((r.router?, r.puerto)));
        torrents_ui::estado_router(ui, pide, con_vpn, router);
        nota(
            ui,
            "0 = uno distinto cada vez. Se respetan la VPN y el proxy elegidos en Torrent; con un proxy el ID es siempre bajo.",
            "0 = a different one each time. The VPN and proxy chosen in Torrent are respected; with a proxy the ID is always low.",
        );
        nota(
            ui,
            "Quien te manda o recibe algo ve tu dirección, igual que tú la suya. La conexión no va cifrada.",
            "Whoever sends you or gets something from you sees your address, as you see theirs. The connection is not encrypted.",
        );
        let salida = self.emule_salida().ok();
        let (Some(s), Some(con)) = (salida, &self.emule.abierto_con) else { return };
        let o = &self.settings.emule;
        let igual = Opciones { baja_kbps: o.baja_kbps, sube_kbps: o.sube_kbps, ..con.0.clone() } == *o;
        if self.emule.motor.is_none() || (igual && con.1 == s.proxy && con.2 == s.adaptador) {
            return;
        }
        if self.cola.is_none() {
            nota(ui, "Se aplicará la próxima vez que abras la aplicación.", "It will apply the next time you open the app.");
        } else if primary_button(ui, msg_lang("Aplicar y reconectar", "Apply and reconnect")).clicked() {
            self.emule.cerrar();
            self.emule_motor();
        }
    }

    fn emule_tarjeta(&mut self, ui: &mut egui::Ui, v: &Vista) {
        let Some(m) = self.emule.motor.clone() else { return };
        let progreso = v.bajado as f32 / v.bytes.max(1) as f32;
        self.cristal(ui, Margin::symmetric(16.0, 12.0), |app, ui| {
            ui.set_width(ui.available_width().min(880.0));
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    app.emule_botones(ui, v, &m);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(&v.nombre).size(14.0).color(TEXT()).strong()).truncate());
                    });
                });
            });
            ui.add_space(6.0);
            ui.add(egui::ProgressBar::new(progreso).desired_height(7.0).fill(if v.acabada { GREEN() } else { ACCENT() }));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                use motor::Estado as E;
                let (texto, color) = match &v.estado {
                    E::Buscando => (msg_lang("Buscando a quien lo tenga", "Looking for someone who has it").to_string(), MUTED()),
                    E::Esperando(n, p) => (i18n::emule_en_cola(*n, *p), AMBER()),
                    E::Bajando => (msg_lang("Descargando", "Downloading").into(), CYAN()),
                    E::Comprobando => (msg_lang("Comprobando", "Checking").into(), MUTED()),
                    E::Pausada => (msg_lang("En pausa", "Paused").into(), AMBER()),
                    E::Compartiendo => (msg_lang("Entero, compartiendo", "Complete, sharing").into(), GREEN()),
                    E::Acabada => (msg_lang("Entero", "Complete").into(), GREEN()),
                    E::Error(_) => (msg_lang("Error", "Error").into(), RED()),
                };
                torrents_ui::chip(ui, texto, color);
                if !matches!(v.estado, E::Pausada | E::Acabada | E::Error(_)) {
                    torrents_ui::chip(ui, i18n::semillas(v.enteras), if v.enteras > 0 { GREEN() } else { MUTED() });
                    torrents_ui::chip(ui, i18n::clientes(v.a_trozos), if v.a_trozos > 0 { CYAN() } else { MUTED() });
                    if v.por_ver > 0 && !v.acabada {
                        torrents_ui::chip(ui, i18n::emule_por_ver(v.por_ver), MUTED());
                    }
                    if v.v_baja > 0.0 && !v.acabada {
                        torrents_ui::chip(ui, format!("↓ {}/s", fmt_size(v.v_baja)), CYAN());
                        torrents_ui::chip(ui, format!("⏱ {}", fmt_eta(v.bytes.saturating_sub(v.bajado) as f64 / v.v_baja)), MUTED());
                    }
                    if v.v_sube > 0.0 {
                        torrents_ui::chip(ui, format!("↑ {}/s", fmt_size(v.v_sube)), MUTED());
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let t = format!("{} / {}   ·   ↑ {}", fmt_size(v.bajado as f64), fmt_size(v.bytes as f64), fmt_size(v.subido as f64));
                    ui.label(RichText::new(t).size(11.5).color(MUTED()));
                });
            });
            if let motor::Estado::Error(e) = &v.estado {
                ui.add_space(4.0);
                ui.label(RichText::new(e).size(11.0).color(RED()));
            }
            ui.add_space(6.0);
            let abierto = app.emule.detalle == Some(v.hash);
            let titulo = RichText::new(msg_lang("Semillas y clientes", "Seeders & leechers")).size(12.0);
            if ui.selectable_label(abierto, titulo).clicked() {
                app.emule.detalle = (!abierto).then_some(v.hash);
            }
            if abierto {
                let e = &mut app.emule;
                e.pares.mirar(emule::archivo::en_hex(&v.hash), || m.gente(&v.hash));
                torrents_ui::tabla_pares(ui, &e.pares.lista, &mut e.banderas, msg_lang("ESTADO", "STATUS"));
            }
        });
    }

    fn emule_botones(&mut self, ui: &mut egui::Ui, v: &Vista, m: &Motor) {
        menu_bajo(ui, "🗑", |ui| {
            if ui.button(msg_lang("Quitar de la lista", "Remove from the list")).clicked() {
                // Lo que está a medias no se puede dejar: sin su ficha no
                // sirve. Que se confirme.
                if v.acabada {
                    m.quitar(&v.hash, false);
                } else {
                    self.emule.borrar = Some(v.hash);
                }
                self.emule.mirado = None;
                ui.close_menu();
            }
            if v.acabada && ui.button(msg_lang("Quitar y borrar el archivo…", "Remove and delete the file…")).clicked() {
                self.emule.borrar = Some(v.hash);
                ui.close_menu();
            }
        });
        if ui.small_button("🔗").on_hover_text(msg_lang("Copiar el enlace", "Copy the link")).clicked() {
            ui.ctx().copy_text(emule::enlace_de(&v.nombre, v.bytes, &v.hash));
            self.toast(msg_lang("Enlaces copiados.", "Links copied."));
        }
        if ui.small_button("🗀").on_hover_text(msg_lang("Abrir la carpeta", "Open the folder")).clicked() {
            if let Some(d) = v.ruta.parent() {
                let _ = open::that(d);
            }
        }
        let parado = matches!(v.estado, motor::Estado::Pausada | motor::Estado::Error(_));
        let pista = match (parado, v.acabada) {
            (true, true) => msg_lang("Compartir", "Share"),
            (true, false) => t(self.settings.lang, "tip.start"),
            (false, true) => msg_lang("Dejar de compartir", "Stop sharing"),
            (false, false) => t(self.settings.lang, "tip.pause"),
        };
        if ui.small_button(if parado { "▶" } else { "⏸" }).on_hover_text(pista).clicked() {
            m.pausar(&v.hash, !parado);
            self.emule.mirado = None;
        }
        let pc = (v.bajado as f64 * 100.0 / v.bytes.max(1) as f64).floor();
        ui.label(RichText::new(format!("{pc:.0}%")).size(13.0).strong().color(if v.acabada { GREEN() } else { CYAN() }));
    }

    fn emule_ventana_borrar(&mut self, ctx: &egui::Context) {
        let Some(h) = self.emule.borrar else { return };
        let Some(v) = self.emule.vistas.iter().find(|v| v.hash == h) else {
            self.emule.borrar = None;
            return;
        };
        let (nombre, ruta) = (v.nombre.clone(), v.ruta.to_string_lossy().into_owned());
        egui::Window::new(msg_lang("¿Borrar el archivo?", "Delete the file?")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_max_width(460.0);
            ui.label(RichText::new(nombre).strong());
            ui.label(RichText::new(ruta).size(11.5).color(MUTED()));
            ui.label(msg_lang("Se borra lo que se ha bajado. No se puede deshacer.", "What was downloaded is deleted. This cannot be undone."));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if primary_button(ui, msg_lang("Borrar", "Delete")).clicked() {
                    if let Some(m) = &self.emule.motor {
                        m.quitar(&h, true);
                    }
                    self.emule.borrar = None;
                    self.emule.mirado = None;
                }
                if soft_button(ui, msg_lang("Cancelar", "Cancel")).clicked() {
                    self.emule.borrar = None;
                }
            });
        });
    }

    fn emule_busqueda(&mut self, ui: &mut egui::Ui) {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(900.0));
            let mut ir = false;
            fila(ui, |ui| {
                let r = ui.add_sized(
                    [380.0, 30.0],
                    campo(&mut self.emule.palabras)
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
                    ui.label(RichText::new(msg_lang("Preguntando a la red…", "Asking the network…")).color(CYAN()));
                    if ui.small_button(msg_lang("Parar", "Stop")).clicked() {
                        t.abort();
                        self.emule.en_marcha = None;
                    }
                } else {
                    ir |= primary_button(ui, msg_lang("🔍  Buscar", "🔍  Search")).clicked();
                }
                match &self.emule.fin {
                    Some(Ok((bien, total))) => {
                        ui.label(RichText::new(i18n::emule_resumen(self.emule.juntos.lista.len(), *bien, *total, self.emule.con_kad)).size(12.0).color(MUTED()));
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
                    "Los servidores y los equipos de Kad ven tu dirección y lo que buscas. Se respetan la VPN y el proxy elegidos en Torrent.",
                    "The servers and the Kad peers see your address and what you search for. The VPN and proxy chosen in Torrent are respected.",
                ))
                .size(11.0)
                .color(MUTED()),
            );
            if ir {
                self.emule_buscar();
            }
            egui::CollapsingHeader::new(RichText::new(msg_lang("Lista de servidores", "Server list")).size(12.0).color(MUTED())).show(ui, |ui| {
                ui.add(campo(&mut self.settings.emule_lista).hint_text(pista_gris(emule::LISTA)).desired_width(480.0));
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
                if primary_button(ui, &i18n::emule_bajar(n)).clicked() {
                    let v = self.emule.elegidos().map(Enlace::from).collect();
                    self.emule.marcados.clear();
                    self.emule_bajar(v);
                }
                if soft_button(ui, msg_lang("📋  Copiar enlaces", "📋  Copy links")).clicked() {
                    let v: Vec<String> = self.emule.elegidos().map(Hallazgo::enlace).collect();
                    ui.ctx().copy_text(v.join("\n"));
                    self.toast(msg_lang("Enlaces copiados.", "Links copied."));
                }
                if soft_button(ui, msg_lang("Desmarcar", "Unselect")).clicked() {
                    self.emule.marcados.clear();
                }
            });
        });
        ui.add_space(6.0);
        // Con algo detrás: sobre una imagen de fondo, la cabecera y una de cada
        // dos filas no llevan color propio y no había quien las leyera.
        self.cristal(ui, Margin { left: 16.0, right: 6.0, top: 8.0, bottom: 12.0 }, |app, ui| app.emule_tabla(ui));
    }

    fn emule_tabla(&mut self, ui: &mut egui::Ui) {
        let mut bajar = None;
        let Estado { juntos, marcados, vistas, .. } = &mut self.emule;
        let nombre = lo_que_queda(ui, &[26.0, 90.0, 80.0, 80.0, 64.0, 44.0], 200.0);
        TableBuilder::new(ui)
            .striped(true)
            .auto_shrink([false, false])
            .max_scroll_height(f32::INFINITY)
            .min_scrolled_height(0.0)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(26.0))
            .column(Column::exact(nombre).clip(true))
            .column(Column::exact(90.0))
            .column(Column::exact(80.0))
            .column(Column::exact(80.0))
            .column(Column::exact(64.0))
            .column(Column::exact(44.0))
            .header(24.0, |mut h| {
                for c in [
                    "",
                    msg_lang("ARCHIVO", "FILE"),
                    msg_lang("TAMAÑO", "SIZE"),
                    msg_lang("SEMILLAS", "SEEDERS"),
                    msg_lang("CLIENTES", "LEECHERS"),
                    "TOTAL",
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
                    let ayuda = i18n::emule_reparto(h.sin_saber as usize);
                    let mut cifra = |n: Option<u32>, mas: &str, color| {
                        fila.col(|ui| {
                            let r = ui.label(RichText::new(n.map_or("—".into(), |n| format!("{n}{mas}"))).size(12.0).color(if n.unwrap_or(0) > 0 { color } else { MUTED() }));
                            if h.sin_saber > 0 {
                                r.on_hover_text(&ayuda);
                            }
                        });
                    };
                    let r = h.reparto();
                    // De los que no se sabe, cualquiera podría ser semilla: «0» a secas
                    // era decir que no hay ninguna.
                    let mas = if h.sin_saber > 0 { "+" } else { "" };
                    cifra(r.map(|r| r.0), mas, GREEN());
                    cifra(r.map(|r| r.1), mas, CYAN());
                    cifra(Some(h.fuentes), "", if h.fuentes > 4 { GREEN() } else { AMBER() });
                    fila.col(|ui| {
                        if vistas.iter().any(|v| v.hash == h.hash) {
                            ui.label("✅").on_hover_text(msg_lang("Está en Descargas", "It is in Downloads"));
                        } else if ui.small_button("⬇").on_hover_text(msg_lang("Descargar", "Download")).clicked() {
                            bajar = Some(Enlace::from(h));
                        }
                    });
                });
            });
        if let Some(e) = bajar {
            self.emule_bajar(vec![e]);
        }
    }
}

async fn bajar(http: &reqwest::Client, url: &str) -> anyhow::Result<Vec<u8>> {
    let r = http.get(url).timeout(Duration::from_secs(12)).send().await?.error_for_status()?;
    if r.content_length().is_some_and(|n| n > 2 << 20) {
        anyhow::bail!("lista demasiado grande");
    }
    Ok(r.bytes().await?.to_vec())
}
