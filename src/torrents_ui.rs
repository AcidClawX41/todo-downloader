//! La pestaña Torrent: añadir eligiendo archivos, ver con quién se está
//! conectado, y las opciones de privacidad.

use super::*;
use torrents::{AlTerminar, Archivo, Client, Contenido, Handle, Opciones, Par, Snapshot, State, Visto};

/// Lo que necesita la pestaña entre un repintado y el siguiente.
#[derive(Default)]
pub struct Estado {
    entrada: String,
    /// Se está mirando qué traen los nuevos; se puede dejar de esperar.
    mirando: Vec<(String, tokio::task::AbortHandle)>,
    /// Los que se estaban mirando al cambiar de sesión: se miran con la nueva.
    pub pendientes: Vec<String>,
    /// Ya se sabe lo que traen: falta elegir. De uno en uno, que se pueden pegar
    /// varios a la vez, y con los bytes libres en el destino.
    elegir: std::collections::VecDeque<(Contenido, Option<u64>)>,
    /// El que tiene los detalles abiertos (su hash) y en qué apartado.
    abierto: Option<(String, Detalle)>,
    pares: Pares,
    banderas: paises::Banderas,
    /// Se ha pedido borrar también los archivos y falta confirmarlo.
    borrar: Option<u64>,
    pub compartido: torrents::Compartido,
    guardar_en: Option<Instant>,
    /// Los que ya se pararon por estar enteros: si el usuario los vuelve a
    /// poner en marcha, es que quiere compartir.
    ya_parados: std::collections::HashSet<String>,
    /// Con qué opciones se abrió la sesión.
    abierta_con: Option<(Opciones, Option<String>)>,
    limites: torrents::Limits,
    adaptadores: Vec<String>,
    adaptadores_a: Option<Instant>,
    /// El adaptador de la VPN ha desaparecido y se espera a que vuelva.
    pub sin_vpn: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Detalle {
    Pares,
    Archivos,
}

/// La sesión, que se abre al hacer falta y una sola vez. Al cambiarla por otra,
/// la que estuviera a medio abrir se deja: si acababa después, salían dos veces
/// los mismos torrents, y seguía en marcha con las opciones de antes.
pub struct Sesion<T = Arc<Client>> {
    celda: Arc<tokio::sync::OnceCell<T>>,
    vale: tokio::sync::watch::Sender<()>,
}

impl<T> Default for Sesion<T> {
    fn default() -> Self {
        Self { celda: Arc::default(), vale: tokio::sync::watch::channel(()).0 }
    }
}

impl<T: Clone + Send + Sync + 'static> Sesion<T> {
    fn abriendo(&self) -> bool {
        !self.celda.initialized() && self.vale.receiver_count() > 0
    }

    /// `None` = ya no es esta.
    fn abrir<F>(&self, como: impl FnOnce() -> F + Send + 'static) -> impl std::future::Future<Output = Option<anyhow::Result<T>>> + Send + 'static
    where
        F: std::future::Future<Output = anyhow::Result<T>> + Send,
    {
        let (celda, mut vale) = (self.celda.clone(), self.vale.subscribe());
        async move {
            tokio::select! {
                biased;
                _ = vale.changed() => None,
                r = celda.get_or_try_init(como) => Some(r.cloned()),
            }
        }
    }
}

impl Estado {
    /// Devuelve el que se puede añadir ya, sin preguntar.
    fn recibir(&mut self, c: Contenido, libre: Option<u64>) -> Option<Contenido> {
        // Si no cabe se pregunta, aunque solo haya un archivo: lleno, el disco
        // para a medias este y todo lo demás.
        if c.archivos.len() > 1 || libre.is_some_and(|l| c.elegido() > l) {
            self.elegir.push_back((c, libre));
            return None;
        }
        Some(c)
    }

    /// Cuántos se están mirando todavía.
    fn cuantos_mirando(&mut self) -> usize {
        self.mirando.retain(|(_, t)| !t.is_finished());
        self.mirando.len()
    }

    fn aplazar(&mut self) {
        self.cuantos_mirando();
        self.pendientes.extend(self.mirando.drain(..).map(|(de, t)| {
            t.abort();
            de
        }));
    }
}

/// Los conectados de un torrent, mirados una vez por segundo: hace falta la
/// lista anterior para saber a qué velocidad va cada uno.
#[derive(Default)]
pub struct Pares {
    hash: String,
    cuando: Option<Instant>,
    pub lista: Vec<(Par, f64, f64)>,
}

impl Pares {
    pub fn mirar(&mut self, hash: String, pares: impl FnOnce() -> Vec<Par>) {
        if self.hash != hash {
            *self = Pares { hash, ..Default::default() };
        }
        let paso = self.cuando.map(|c| c.elapsed().as_secs_f64());
        if paso.is_some_and(|p| p < 1.0) {
            return;
        }
        let antes: std::collections::HashMap<String, (u64, u64)> =
            self.lista.drain(..).map(|(p, _, _)| (p.direccion, (p.bajado, p.subido))).collect();
        self.lista = pares()
            .into_iter()
            .map(|p| {
                let v = |ahora: u64, antes: u64| ahora.saturating_sub(antes) as f64 / paso.unwrap_or(1.0);
                let (b, s) = antes.get(&p.direccion).map_or((0.0, 0.0), |a| (v(p.bajado, a.0), v(p.subido, a.1)));
                (p, b, s)
            })
            .collect();
        self.cuando = Some(Instant::now());
    }
}

/// Aviso de lo que implica el proxy. Vacío si no hay nada que decir.
pub fn aviso_proxy(o: &Opciones, url: &str) -> Result<Option<String>, &'static str> {
    if !o.proxy {
        return Ok(None);
    }
    match red::normalizar(url) {
        // El motor no distingue socks5 de socks5h: siempre le da al proxy la
        // dirección, nunca un nombre.
        Ok(p) if p.starts_with("socks5h://") => Ok(Some(p)),
        _ => Err(msg_lang(
            "Los torrents necesitan un proxy SOCKS5: ponlo en Ajustes, en «Red».",
            "Torrents need a SOCKS5 proxy: set it in Settings, under “Network”.",
        )),
    }
}

impl App {
    fn limites_torrent(&self) -> torrents::Limits {
        torrents::Limits { download_kbps: self.settings.torrent_down_kbps, upload_kbps: self.settings.torrent_up_kbps }
    }

    /// La sesión BitTorrent, creándola si hace falta. `None` = no ha abierto, y
    /// ya se ha dicho por qué.
    pub fn sesion_torrent(&mut self) -> impl std::future::Future<Output = Option<Arc<Client>>> + Send + 'static {
        let folder = self.settings.torrent_folder();
        let limits = self.limites_torrent();
        let memoria = self.memoria_torrents();
        let tx = self.tx.clone();
        let o = self.settings.torrent.clone();
        let proxy = aviso_proxy(&o, &self.settings.proxy_url);
        if !self.torrent_sesion.celda.initialized() {
            self.torrent_ui.abierta_con = Some((o.clone(), proxy.clone().ok().flatten()));
            self.torrent_ui.limites = limits;
        }
        let ev = tx.clone();
        let sesion = self.torrent_sesion.abrir(move || async move {
            let proxy = proxy.map_err(|e| anyhow::anyhow!(e))?;
            let vpn = o.adaptador.clone();
            if !torrents::hay_vpn(&vpn) {
                tokio::spawn(vigilar_vpn(std::sync::Weak::new(), vpn.clone(), tx.clone()));
                anyhow::bail!(i18n::vpn_no_esta(&vpn));
            }
            let c = Arc::new(Client::new(folder, limits, o, proxy, memoria).await?);
            if !vpn.is_empty() {
                tokio::spawn(vigilar_vpn(Arc::downgrade(&c), vpn, tx.clone()));
            }
            let _ = tx.send(Ev::TorrentClientReady(c.clone(), c.recordados()));
            anyhow::Ok(c)
        });
        async move {
            match sesion.await? {
                Ok(c) => Some(c),
                Err(e) => {
                    let _ = ev.send(Ev::TorrentError(format!("{e:#}")));
                    None
                }
            }
        }
    }

    /// Cierra la sesión y la vuelve a abrir con las opciones de ahora.
    ///
    /// Solo si los torrents se recuerdan: en otro caso se perderían al cerrar.
    pub fn reabrir_torrents(&mut self) {
        if self.memoria_torrents().is_none() {
            return;
        }
        let vieja = self.torrent_client.take();
        self.torrents.clear();
        self.torrent_soltar_sesion();
        let sesion = self.sesion_torrent();
        self.rt.spawn(async move {
            if let Some(v) = vieja {
                v.parar().await;
            }
            sesion.await
        });
    }

    /// La de ahora ya no sirve: la próxima vez se abre otra.
    pub fn torrent_soltar_sesion(&mut self) {
        self.torrent_ui.aplazar();
        self.torrent_sesion = Sesion::default();
    }

    /// Al cerrar la aplicación: que quede apuntado lo bajado y lo compartido. Con
    /// tope, que un disco atascado no la deje abierta.
    pub fn cerrar_torrents(&mut self) {
        self.torrent_ui.guardar_en = None;
        self.atender_torrents();
        if let Some(c) = self.torrent_client.take() {
            let _ = self.rt.block_on(async { tokio::time::timeout(Duration::from_secs(4), c.parar()).await });
        }
    }

    /// Mira qué trae un magnet, una URL .torrent o un archivo. Si solo trae un
    /// archivo se añade ya; si no, se pregunta cuáles.
    pub fn add_torrent(&mut self, source: String) {
        let src = source.trim().to_string();
        if src.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        let sesion = self.sesion_torrent();
        let de = src.clone();
        let id = self.next_torrent_id;
        self.next_torrent_id += 1;
        let tarea = self.rt.spawn(async move {
            let Some(client) = sesion.await else { return };
            let _ = tx.send(match client.ver(&src).await {
                Ok(Visto::Nuevo(c)) => Ev::TorrentContenido(Box::new(c)),
                Ok(Visto::Ya(h)) => Ev::TorrentAdded(id, h, "torrent".into()),
                Err(e) => Ev::TorrentError(torrents::decir(&e)),
            });
        });
        self.torrent_ui.mirando.push((de, tarea.abort_handle()));
    }

    pub fn torrent_contenido(&mut self, c: Contenido) {
        if let Some(c) = self.torrent_ui.recibir(c, torrents::libre_en(&self.settings.torrent_folder())) {
            self.anadir_contenido(c);
        }
    }

    fn anadir_contenido(&mut self, c: Contenido) {
        let id = self.next_torrent_id;
        self.next_torrent_id += 1;
        // Como destino de ESTE torrent se pasa la carpeta de ahora: la de la
        // sesión es la que había al abrirla.
        let base = self.settings.torrent_folder();
        // Varios archivos sueltos en la carpeta de todos serían un lío.
        let fuera = if c.archivos.len() > 1 && !c.nombre.is_empty() { base.join(sanitize(&c.nombre, 120)) } else { base };
        let nombre = c.nombre.clone();
        let tx = self.tx.clone();
        let sesion = self.sesion_torrent();
        self.rt.spawn(async move {
            let Some(client) = sesion.await else { return };
            let _ = tx.send(match client.add(c, fuera.to_string_lossy().into_owned()).await {
                Ok(h) => Ev::TorrentAdded(id, h, nombre),
                Err(e) => Ev::TorrentError(torrents::decir(&e)),
            });
        });
    }

    /// Lo que hay que hacer aunque no se esté mirando la pestaña: contar lo
    /// compartido y parar los que ya han cumplido.
    pub fn atender_torrents(&mut self) {
        if self.torrents.is_empty() || self.torrent_ui.guardar_en.is_some_and(|c| Instant::now() < c) {
            return;
        }
        self.torrent_ui.guardar_en = Some(Instant::now() + Duration::from_secs(2));
        for h in &self.torrents {
            let s = h.snapshot();
            if s.state != State::Live {
                continue;
            }
            let hash = h.hash();
            let subido = self.torrent_ui.compartido.sumar(&hash, s.uploaded);
            if !s.finished {
                // Se le han pedido más archivos: cuando acabe, a parar otra vez.
                self.torrent_ui.ya_parados.remove(&hash);
            } else if self.settings.torrent.al_terminar.cumplido(subido, s.total) && self.torrent_ui.ya_parados.insert(hash) {
                if let Some(c) = self.torrent_client.clone() {
                    let h = h.inner.clone();
                    self.rt.spawn(async move { c.pause(&h).await });
                }
            }
        }
        self.torrent_ui.compartido.guardar();
        let l = self.limites_torrent();
        if let Some(c) = self.torrent_client.as_ref().filter(|_| l != self.torrent_ui.limites) {
            c.limitar(l);
            self.torrent_ui.limites = l;
        }
    }

    pub fn torrents_ui(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.lang;
        self.titulo(ui, t(lang, "torrent.title"), RichText::new(t(lang, "torrent.subtitle")));
        ui.add_space(14.0);
        self.torrent_alta(ui);
        ui.add_space(12.0);
        self.plegable(ui, "torrent_opts", t(lang, "torrent.options"), Self::torrent_carpeta);
        if self.hay_fondo() {
            ui.add_space(8.0);
        }
        self.plegable(ui, "torrent_priv", msg_lang("🔒  Privacidad y conexión", "🔒  Privacy & connection"), Self::torrent_privacidad);
        ui.add_space(10.0);
        if self.torrent_ui.sin_vpn {
            let v = i18n::vpn_esperando(&self.settings.torrent.adaptador);
            self.aviso_suelto(ui, |_, ui| {
                ui.label(RichText::new(v).color(AMBER()));
            });
            ui.add_space(8.0);
        }

        if self.torrents.is_empty() {
            ui.add_space(40.0);
            let nada = if self.torrent_sesion.abriendo() { msg_lang("Abriendo la conexión…", "Opening the connection…") } else { t(lang, "torrent.empty") };
            self.mensaje_vacio(ui, "🌀", nada);
        }
        for h in self.torrents.clone() {
            self.torrent_tarjeta(ui, &h);
            ui.add_space(10.0);
        }
        self.torrent_ventana_elegir(ui.ctx());
        self.torrent_ventana_borrar(ui.ctx());
        ui.ctx().request_repaint_after(Duration::from_millis(700));
    }

    fn torrent_alta(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.lang;
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(760.0));
            ui.label(RichText::new(t(lang, "torrent.add_label")).size(11.0).color(MUTED()).strong());
            ui.add_space(4.0);
            fila(ui, |ui| {
                ui.add_sized(
                    [440.0, 30.0],
                    campo(&mut self.torrent_ui.entrada)
                        .hint_text(pista_gris(msg_lang("magnet:?xt=…   ·   https://…/archivo.torrent", "magnet:?xt=…   ·   https://…/file.torrent"))),
                );
                if soft_button(ui, t(lang, "btn.paste")).clicked() {
                    if let Ok(txt) = arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                        self.torrent_ui.entrada = txt.trim().to_string();
                    }
                }
                if soft_button(ui, t(lang, "torrent.pick_file")).clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("torrent", &["torrent"]).pick_files() {
                        for r in p {
                            self.add_torrent(r.to_string_lossy().into_owned());
                        }
                    }
                }
            });
            ui.add_space(8.0);
            if primary_button(ui, t(lang, "torrent.add_btn")).clicked() {
                let src = std::mem::take(&mut self.torrent_ui.entrada);
                self.add_torrent(src);
            }
            let n = self.torrent_ui.cuantos_mirando();
            if n > 0 {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(i18n::torrent_buscando(n)).color(CYAN()));
                    if ui.small_button(msg_lang("Cancelar", "Cancel")).clicked() {
                        self.torrent_ui.mirando.drain(..).for_each(|(_, t)| t.abort());
                    }
                });
            }
            ui.label(RichText::new(t(lang, "torrent.legal")).size(11.0).color(AMBER()));
        });
    }

    fn torrent_carpeta(&mut self, ui: &mut egui::Ui) {
        let lang = self.settings.lang;
        ui.add_space(4.0);
        ui.label(RichText::new(t(lang, "torrent.folder_label")).size(11.0).color(MUTED()).strong());
        ui.add_space(4.0);
        fila(ui, |ui| {
            let mut dir = self.settings.torrent_folder().to_string_lossy().into_owned();
            if ui.add_sized([380.0, 28.0], campo(&mut dir)).changed() {
                self.settings.torrent_dir = dir;
            }
            if soft_button(ui, t(lang, "btn.browse")).clicked() {
                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                    self.settings.torrent_dir = d.to_string_lossy().into_owned();
                }
            }
            if soft_button(ui, t(lang, "btn.open")).clicked() {
                let _ = open::that(self.settings.torrent_folder());
            }
        });
        ui.add_space(8.0);
        ui.label(RichText::new(t(lang, "torrent.limits_label")).size(11.0).color(MUTED()).strong());
        ui.add_space(4.0);
        fila(ui, |ui| {
            let kib = |v| egui::DragValue::new(v).suffix(" KiB/s").range(0..=1_000_000);
            ui.label(RichText::new(format!("↓ {}", t(lang, "torrent.down_limit"))).size(12.0).color(MUTED()));
            ui.add(kib(&mut self.settings.torrent_down_kbps));
            ui.add_space(12.0);
            ui.label(RichText::new(format!("↑ {}", t(lang, "torrent.up_limit"))).size(12.0).color(MUTED()));
            ui.add(kib(&mut self.settings.torrent_up_kbps));
            ui.label(RichText::new(t(lang, "torrent.limit_zero")).size(11.0).color(MUTED()));
        });
        ui.add_space(8.0);
        ui.label(RichText::new(msg_lang("CUANDO ESTÉ ENTERO", "ONCE COMPLETE")).size(11.0).color(MUTED()).strong());
        let al = &mut self.settings.torrent.al_terminar;
        fila(ui, |ui| {
            ui.radio_value(al, AlTerminar::Compartir, msg_lang("Seguir compartiendo", "Keep sharing"));
            let mut r = if let AlTerminar::Hasta(r) = *al { r } else { 100 };
            if ui.radio(matches!(al, AlTerminar::Hasta(_)), msg_lang("Compartir hasta el", "Share up to")).clicked() {
                *al = AlTerminar::Hasta(r);
            }
            let activo = matches!(al, AlTerminar::Hasta(_));
            if ui.add_enabled(activo, egui::DragValue::new(&mut r).suffix(" %").range(1..=10_000)).changed() {
                *al = AlTerminar::Hasta(r);
            }
            ui.radio_value(al, AlTerminar::Parar, msg_lang("Parar", "Stop"));
        });
        ui.label(
            RichText::new(msg_lang(
                "100 % es devolver tanto como se ha bajado. Si todos paran al terminar, el torrent se muere.",
                "100% is giving back as much as you downloaded. If everyone stops when done, the torrent dies.",
            ))
            .size(11.0)
            .color(MUTED()),
        );
        ui.add_space(6.0);
    }

    fn torrent_privacidad(&mut self, ui: &mut egui::Ui) {
        ui.set_max_width(ui.available_width().min(760.0)); // a secas, en una ventana estrecha ensancha la página
        ui.add_space(4.0);
        let nota = |ui: &mut egui::Ui, es, en| {
            ui.label(RichText::new(msg_lang(es, en)).size(11.0).color(MUTED()));
            ui.add_space(4.0);
        };
        let o = &mut self.settings.torrent;

        ui.checkbox(&mut o.proxy, msg_lang("Usar el proxy de Ajustes (SOCKS5)", "Use the proxy from Settings (SOCKS5)"));
        if let Err(e) = aviso_proxy(o, &self.settings.proxy_url) {
            ui.label(RichText::new(e).size(12.0).color(AMBER()));
        }
        nota(
            ui,
            "Todo va por el proxy. Lo que un SOCKS5 no puede llevar (DHT, trackers UDP, conexiones que llegan) se apaga, porque enseñaría tu dirección; un magnet sin trackers web no encontrará a nadie.",
            "Everything goes through the proxy. What a SOCKS5 cannot carry (DHT, UDP trackers, incoming connections) is switched off, because it would show your address; a magnet with no web trackers will find nobody.",
        );

        fila(ui, |ui| {
            ui.label(msg_lang("Solo con esta VPN:", "Only with this VPN:"));
            if self.torrent_ui.adaptadores_a.is_none_or(|a| a.elapsed() > Duration::from_secs(2)) {
                self.torrent_ui.adaptadores = torrents::adaptadores();
                self.torrent_ui.adaptadores_a = Some(Instant::now());
            }
            // Con la cantidad en el id: el desplegable recuerda su altura, y el
            // adaptador de una VPN recién conectada quedaría fuera de ella.
            egui::ComboBox::from_id_source(("torrent_vpn", self.torrent_ui.adaptadores.len()))
                .width(220.0)
                .selected_text(if o.adaptador.is_empty() { msg_lang("Cualquier conexión", "Any connection") } else { &o.adaptador })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut o.adaptador, String::new(), msg_lang("Cualquier conexión", "Any connection"));
                    for a in &self.torrent_ui.adaptadores {
                        ui.selectable_value(&mut o.adaptador, a.clone(), a);
                    }
                });
        });
        if cfg!(windows) {
            nota(
                ui,
                "Conéctala y elige aquí su adaptador. Si se cae, todos los torrents se cortan en un segundo y siguen cuando vuelve.",
                "Connect it and pick its adapter here. If it drops, all torrents are cut within a second and carry on when it returns.",
            );
        } else {
            nota(
                ui,
                "Conéctala y elige aquí su adaptador. Los torrents no usan ningún otro; si se cae se cortan, y siguen cuando vuelve.",
                "Connect it and pick its adapter here. Torrents use no other; if it drops they are cut, and carry on when it returns.",
            );
        }

        let libre = !o.proxy;
        ui.add_enabled_ui(libre, |ui| {
            ui.checkbox(&mut o.dht, msg_lang("DHT: encontrar a otros sin tracker", "DHT: find others without a tracker"));
        });
        nota(
            ui,
            "Hace falta para casi todos los magnet. A cambio, tu dirección queda apuntada en una red pública junto al torrent.",
            "Needed for almost every magnet. In exchange, your address is listed in a public network next to the torrent.",
        );
        ui.checkbox(&mut o.trackers, msg_lang("Trackers", "Trackers"));
        ui.add_enabled_ui(libre, |ui| {
            ui.checkbox(&mut o.lan, msg_lang("Anunciarse en la red local", "Announce on the local network"));
            ui.checkbox(&mut o.entrantes, msg_lang("Aceptar conexiones que llegan", "Accept incoming connections"));
            ui.add_enabled_ui(o.entrantes, |ui| {
                fila(ui, |ui| {
                    ui.add_space(22.0);
                    ui.checkbox(&mut o.upnp, msg_lang("Pedir al router que abra el puerto (UPnP)", "Ask the router to open the port (UPnP)"));
                    ui.label(msg_lang("Puerto:", "Port:"));
                    ui.add(egui::DragValue::new(&mut o.puerto).range(0..=65535));
                });
            });
        });
        let pide = o.upnp && o.entrantes && libre;
        let router = self.torrent_client.as_ref().and_then(|c| Some((c.router()?, c.puerto()?)));
        estado_router(ui, pide, !o.adaptador.is_empty(), router);
        nota(
            ui,
            "Con el puerto abierto se conecta con más gente y suele ir más rápido. 0 = uno distinto cada vez.",
            "With the port open you reach more people and it is usually faster. 0 = a different one each time.",
        );

        fila(ui, |ui| {
            ui.label(msg_lang("Lista de bloqueo:", "Blocklist:"));
            ui.add(
                campo(&mut o.bloqueo)
                    .hint_text(pista_gris(msg_lang("https://… o un archivo", "https://… or a file")))
                    .desired_width(330.0),
            );
            if soft_button(ui, msg_lang("Elegir…", "Choose…")).clicked() {
                if let Some(p) = rfd::FileDialog::new().pick_file() {
                    o.bloqueo = p.to_string_lossy().into_owned();
                }
            }
        });
        nota(
            ui,
            "Direcciones con las que no conectar, en formato P2P (.p2p, .txt o .gz). Si no se puede leer, los torrents no arrancan.",
            "Addresses not to connect to, in P2P format (.p2p, .txt or .gz). If it cannot be read, torrents do not start.",
        );
        nota(
            ui,
            "El motor no cifra el protocolo: tu proveedor puede ver que usas BitTorrent, aunque no qué si vas por VPN o proxy. Ninguna de estas opciones te hace anónimo del todo.",
            "The engine does not encrypt the protocol: your provider can see you use BitTorrent, though not through a VPN or proxy. None of these options makes you fully anonymous.",
        );

        let ahora = (o.clone(), aviso_proxy(o, &self.settings.proxy_url).ok().flatten());
        let misma = |a: &(Opciones, Option<String>)| {
            // Qué hacer al terminar no es de la conexión.
            Opciones { al_terminar: ahora.0.al_terminar, ..a.0.clone() } == ahora.0 && a.1 == ahora.1
        };
        if self.torrent_ui.abierta_con.as_ref().is_some_and(|a| !misma(a)) {
            if self.cola.is_none() {
                nota(ui, "Se aplicará la próxima vez que abras la aplicación.", "It will apply the next time you open the app.");
            } else if primary_button(ui, msg_lang("Aplicar y reconectar", "Apply and reconnect")).clicked() {
                self.reabrir_torrents();
            }
        } else if let Some(c) = &self.torrent_client {
            let puerto = c.puerto().map_or_else(|| msg_lang("ninguno", "none").into(), |p| p.to_string());
            ui.label(RichText::new(i18n::torrent_conexion(&puerto, c.bloqueados())).size(11.5).color(GREEN()));
        }
        ui.add_space(6.0);
    }

    fn torrent_tarjeta(&mut self, ui: &mut egui::Ui, h: &Handle) {
        let lang = self.settings.lang;
        let snap = h.snapshot();
        let hash = h.hash();
        let compartido = self.torrent_ui.compartido.sumar(&hash, if snap.state == State::Live { snap.uploaded } else { 0 });

        self.cristal(ui, Margin::symmetric(16.0, 12.0), |app, ui| {
            ui.set_width(ui.available_width().min(880.0));
            ui.horizontal(|ui| {
                // Los botones primero: el nombre se queda con lo que sobre, y si
                // no cabe acaba en puntos suspensivos y entero al pasar el ratón.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    app.torrent_botones(ui, h, &snap);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(h.display_name()).size(14.0).color(TEXT()).strong()).truncate());
                    });
                });
            });
            ui.add_space(6.0);
            ui.add(
                egui::ProgressBar::new(snap.progress)
                    .desired_height(7.0)
                    .fill(if snap.finished { GREEN() } else { ACCENT() }),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (texto, color) = match snap.state {
                    State::Initializing => (msg_lang("Comprobando", "Checking"), MUTED()),
                    State::Live if snap.finished => (t(lang, "torrent.state_seeding"), GREEN()),
                    State::Live => (t(lang, "torrent.state_down"), CYAN()),
                    State::Paused if snap.finished => (msg_lang("Entero, sin compartir", "Complete, not sharing"), MUTED()),
                    State::Paused => (t(lang, "status.paused"), AMBER()),
                    State::Error => (t(lang, "status.error"), RED()),
                };
                chip(ui, texto.to_string(), color);
                if snap.state == State::Live {
                    chip(ui, i18n::semillas(snap.semillas), if snap.semillas > 0 { GREEN() } else { MUTED() });
                    chip(ui, i18n::clientes(snap.clientes), if snap.clientes > 0 { CYAN() } else { MUTED() });
                    if !snap.finished {
                        chip(ui, format!("↓ {}/s", fmt_size(snap.baja)), CYAN());
                        let falta = snap.total.saturating_sub(snap.downloaded) as f64;
                        chip(ui, format!("⏱ {}", if snap.baja > 1.0 { fmt_eta(falta / snap.baja) } else { "—".into() }), MUTED());
                    }
                    if snap.sube > 0.0 {
                        chip(ui, format!("↑ {}/s", fmt_size(snap.sube)), MUTED());
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let ratio = compartido as f64 / snap.total.max(1) as f64;
                    ui.label(
                        RichText::new(format!(
                            "{} / {}   ·   ↑ {} ({ratio:.2})",
                            fmt_size(snap.downloaded as f64),
                            fmt_size(snap.total as f64),
                            fmt_size(compartido as f64)
                        ))
                        .size(11.5)
                        .color(MUTED()),
                    );
                });
            });
            if let Some(err) = &snap.error {
                ui.add_space(4.0);
                ui.label(RichText::new(err).size(11.0).color(RED()));
            }

            let abierto = app.torrent_ui.abierto.as_ref().filter(|(a, _)| *a == hash).map(|(_, d)| *d);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for (d, texto) in [
                    (Detalle::Pares, msg_lang("Semillas y clientes", "Seeders & leechers")),
                    (Detalle::Archivos, msg_lang("Archivos", "Files")),
                ] {
                    if ui.selectable_label(abierto == Some(d), RichText::new(texto).size(12.0)).clicked() {
                        app.torrent_ui.abierto = (abierto != Some(d)).then(|| (hash.clone(), d));
                    }
                }
            });
            match abierto {
                Some(Detalle::Pares) => {
                    app.torrent_ui.pares.mirar(hash, || h.pares());
                    let via = msg_lang("VÍA", "VIA");
                    if snap.state == State::Live {
                        tabla_pares(ui, &app.torrent_ui.pares.lista, &mut app.torrent_ui.banderas, via);
                    } else {
                        ui.label(RichText::new(msg_lang("Parado: no está conectado con nadie.", "Stopped: not connected to anyone.")).size(12.0).color(MUTED()));
                    }
                }
                Some(Detalle::Archivos) => {
                    let mut v = h.archivos();
                    let sesion = app.torrent_client.is_some();
                    if ui.add_enabled_ui(sesion, |ui| lista_archivos(ui, &mut v, true)).inner {
                        let elegidos: Vec<usize> = v.iter().filter(|a| a.elegido).map(|a| a.n).collect();
                        if let (Some(c), false) = (app.torrent_client.clone(), elegidos.is_empty()) {
                            let (h, tx) = (h.inner.clone(), app.tx.clone());
                            app.rt.spawn(async move {
                                if let Err(e) = c.elegir_archivos(&h, elegidos).await {
                                    let _ = tx.send(Ev::TorrentError(format!("{e:#}")));
                                }
                            });
                        }
                    }
                }
                None => {}
            }
        });
    }

    fn torrent_botones(&mut self, ui: &mut egui::Ui, h: &Handle, snap: &Snapshot) {
        let lang = self.settings.lang;
        // Sin la VPN no hay sesión: lo quitado volvía con ella, y ▶ no hacía nada.
        let sesion = self.torrent_client.is_some();
        ui.add_enabled_ui(sesion, |ui| {
            menu_bajo(ui, "🗑", |ui| {
                if ui.button(t(lang, "torrent.remove")).clicked() {
                    self.quitar_torrent(h.id, false);
                    ui.close_menu();
                }
                if ui.button(msg_lang("Quitar y borrar los archivos…", "Remove and delete the files…")).clicked() {
                    self.torrent_ui.borrar = Some(h.id);
                    ui.close_menu();
                }
            });
        });
        if ui.small_button("🔗").on_hover_text(msg_lang("Copiar el enlace magnet", "Copy the magnet link")).clicked() {
            match h.magnet() {
                Some(m) => {
                    ui.ctx().copy_text(m);
                    self.toast(msg_lang("Enlace copiado.", "Link copied."));
                }
                None => self.toast(msg_lang(
                    "Es de un tracker privado: el enlace no serviría a otros y llevaría tu clave.",
                    "It is from a private tracker: the link would not work for others and would carry your key.",
                )),
            }
        }
        if ui.small_button("🗀").on_hover_text(msg_lang("Abrir la carpeta", "Open the folder")).clicked() {
            let _ = open::that(h.inner.output_folder());
        }
        // Con error también está parado: sin ▶ no había forma de seguir.
        let parado = matches!(snap.state, State::Paused | State::Error);
        let pista = match (parado, snap.finished) {
            (true, true) => msg_lang("Compartir", "Share"),
            (true, false) => t(lang, "tip.start"),
            (false, true) => msg_lang("Dejar de compartir", "Stop sharing"),
            (false, false) => t(lang, "tip.pause"),
        };
        if ui.add_enabled(sesion, egui::Button::new(if parado { "▶" } else { "⏸" }).small()).on_hover_text(pista).clicked() {
            // Pedido a mano es querer compartir, también después de reiniciar: si
            // no, «Parar» lo volvía a parar a los dos segundos.
            let hash = h.hash();
            if parado && snap.finished && self.settings.torrent.al_terminar.cumplido(self.torrent_ui.compartido.total(&hash), snap.total) {
                self.torrent_ui.ya_parados.insert(hash);
            }
            if let Some(c) = self.torrent_client.clone() {
                let i = h.inner.clone();
                self.rt.spawn(async move { if parado { c.resume(&i).await } else { c.pause(&i).await } });
            }
        }
        ui.label(
            RichText::new(porciento(snap.progress))
                .size(13.0)
                .strong()
                .color(if snap.finished { GREEN() } else { CYAN() }),
        );
    }

    fn quitar_torrent(&mut self, id: u64, borrar: bool) {
        let Some(c) = self.torrent_client.clone() else { return };
        let Some(i) = self.torrents.iter().position(|h| h.id == id) else { return };
        let h = self.torrents.remove(i);
        self.torrent_ui.compartido.olvidar(&h.hash());
        self.torrent_ui.ya_parados.remove(&h.hash());
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            if let Some(r) = c.remove(&h.inner, borrar).await.first() {
                let _ = tx.send(Ev::TorrentError(i18n::torrent_sin_borrar(&r.to_string_lossy())));
            }
        });
    }

    fn torrent_ventana_borrar(&mut self, ctx: &egui::Context) {
        let Some(id) = self.torrent_ui.borrar else { return };
        let Some(h) = self.torrents.iter().find(|h| h.id == id).filter(|_| self.torrent_client.is_some()) else {
            self.torrent_ui.borrar = None;
            return;
        };
        let (nombre, donde) = (h.display_name(), h.inner.output_folder().to_string_lossy().into_owned());
        egui::Window::new(msg_lang("¿Borrar los archivos?", "Delete the files?")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_max_width(460.0);
            ui.label(RichText::new(nombre).strong());
            ui.label(RichText::new(donde).size(11.5).color(MUTED()));
            ui.label(msg_lang("Se borra lo que ha bajado este torrent. No se puede deshacer.", "What this torrent downloaded is deleted. This cannot be undone."));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if primary_button(ui, msg_lang("Borrar", "Delete")).clicked() {
                    self.quitar_torrent(id, true);
                    self.torrent_ui.borrar = None;
                }
                if soft_button(ui, msg_lang("Cancelar", "Cancel")).clicked() {
                    self.torrent_ui.borrar = None;
                }
            });
        });
    }

    fn torrent_ventana_elegir(&mut self, ctx: &egui::Context) {
        let Some((mut c, libre)) = self.torrent_ui.elegir.pop_front() else { return };
        let detras = self.torrent_ui.elegir.len();
        let mut abierta = true;
        let mut empezar = false;
        egui::Window::new(msg_lang("Elegir archivos", "Choose files")).collapsible(false).open(&mut abierta).default_width(620.0).pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.screen_rect().center()).show(ctx, |ui| {
            ui.label(RichText::new(&c.nombre).strong());
            if detras > 0 {
                ui.label(RichText::new(i18n::torrent_detras(detras)).size(12.0).color(MUTED()));
            }
            ui.horizontal(|ui| {
                for (texto, si) in [(msg_lang("Todos", "All"), true), (msg_lang("Ninguno", "None"), false)] {
                    if ui.small_button(texto).clicked() {
                        c.archivos.iter_mut().for_each(|a| a.elegido = si);
                    }
                }
            });
            lista_archivos(ui, &mut c.archivos, false);
            let elegidos = c.archivos.iter().filter(|a| a.elegido);
            let (n, bytes) = elegidos.fold((0, 0), |(n, b), a| (n + 1, b + a.bytes));
            ui.add_space(4.0);
            ui.label(RichText::new(i18n::torrent_elegidos(n, &fmt_size(bytes as f64))).size(12.0).color(MUTED()));
            if let Some(l) = libre {
                let cabe = bytes <= l;
                let texto = i18n::torrent_sitio(&fmt_size(bytes as f64), &fmt_size(l as f64), cabe);
                ui.label(RichText::new(texto).size(12.0).color(if cabe { MUTED() } else { AMBER() }));
            }
            ui.add_enabled_ui(n > 0, |ui| empezar = primary_button(ui, msg_lang("⬇  Descargar", "⬇  Download")).clicked());
        });
        if empezar {
            self.anadir_contenido(c);
        } else if abierta {
            self.torrent_ui.elegir.push_front((c, libre));
        }
    }
}

/// Corta la sesión en cuanto falta la VPN y avisa cuando vuelve.
async fn vigilar_vpn(c: std::sync::Weak<Client>, adaptador: String, tx: UnboundedSender<Ev>) {
    // Sin sesión que cortar, es que ya faltaba al ir a abrirla.
    let habia = c.strong_count() > 0;
    if habia {
        while torrents::hay_vpn(&adaptador) {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if c.strong_count() == 0 {
                return;
            }
        }
        let Some(c) = c.upgrade() else { return };
        let _ = tx.send(Ev::TorrentVpn(adaptador.clone(), false));
        c.parar().await;
    } else {
        let _ = tx.send(Ev::TorrentVpn(adaptador.clone(), false));
    }
    torrents::esperar_vpn(&adaptador, true).await;
    let _ = tx.send(Ev::TorrentVpn(adaptador, true));
}

/// Debajo de la casilla del router: qué ha pasado al pedírselo. Lo usan
/// Torrent y eMule.
pub fn estado_router(ui: &mut egui::Ui, pide: bool, con_vpn: bool, router: Option<(crate::router::Estado, u16)>) {
    if !pide {
        return;
    }
    let (texto, bien) = match router {
        _ if con_vpn => (
            msg_lang(
                "Con «Solo con esta VPN» no se le pide: abriría tu conexión de casa, no la de la VPN.",
                "Not asked while “Only with this VPN” is set: it would open your home connection, not the VPN's.",
            )
            .to_string(),
            None,
        ),
        Some((e, puerto)) => i18n::router(&e, puerto),
        None => return,
    };
    let color = match bien {
        Some(true) => GREEN(),
        Some(false) => AMBER(),
        None => MUTED(),
    };
    ui.label(RichText::new(texto).size(11.5).color(color));
}

/// Chip compacto (texto) con fondo tenue del color dado.
pub fn chip(ui: &mut egui::Ui, text: String, color: Color32) {
    egui::Frame::none()
        .fill(color.gamma_multiply(0.14))
        .rounding(Rounding::same(7.0))
        .inner_margin(Margin::symmetric(8.0, 2.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.5).color(color));
        });
}

/// Al principio con un decimal: en 50 GB, el primer 1 % son 500 MB y parecería
/// que no baja nada. Siempre hacia abajo, que un 100 % sea que está entero.
fn porciento(p: f32) -> String {
    let p = p * 100.0;
    if p > 0.0 && p < 10.0 {
        format!("{:.1}%", (p * 10.0).floor() / 10.0)
    } else {
        format!("{:.0}%", p.floor())
    }
}

/// El país de cada conectado. `None` si es de la red de casa o no se sabe.
fn pais_de(p: &Par) -> Option<paises::Pais> {
    let a: std::net::SocketAddr = p.direccion.parse().ok()?;
    paises::de(a.ip())
}

/// Cuánta gente hay de cada país y cuánto va y viene, con los que más mueven
/// delante.
fn por_paises(ui: &mut egui::Ui, pares: &[(Par, f64, f64)], banderas: &mut paises::Banderas) {
    let mut v: Vec<(paises::Pais, usize, f64, f64)> = Vec::new();
    for (p, baja, sube) in pares {
        let Some(pais) = pais_de(p) else { continue };
        match v.iter_mut().find(|x| x.0 == pais) {
            Some(x) => *x = (pais, x.1 + 1, x.2 + baja, x.3 + sube),
            None => v.push((pais, 1, *baja, *sube)),
        }
    }
    if v.is_empty() {
        return;
    }
    v.sort_by(|a, b| (b.2 + b.3).total_cmp(&(a.2 + a.3)).then(b.1.cmp(&a.1)).then(a.0.nombre().cmp(b.0.nombre())));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(5.0, 6.0);
        for (pais, n, baja, sube) in v {
            let mut t = format!("{} {n}", pais.nombre());
            if baja > 0.0 {
                t += &format!("  ↓ {}/s", fmt_size(baja));
            }
            if sube > 0.0 {
                t += &format!("  ↑ {}/s", fmt_size(sube));
            }
            // La bandera y su texto van juntos: partidos entre dos líneas no se
            // sabía de quién era cada velocidad.
            let ancho = ui.fonts(|f| f.layout_no_wrap(t.clone(), egui::FontId::proportional(11.5), TEXT()).size().x);
            if ui.available_size_before_wrap().x < ancho + 25.0 {
                ui.end_row();
            }
            banderas.pintar(ui, pais);
            ui.add(egui::Label::new(RichText::new(t).size(11.5).color(TEXT())).extend());
            ui.add_space(10.0);
        }
    });
    ui.add_space(6.0);
}

/// La última columna, `via`, es la que cambia de una red a otra.
pub fn tabla_pares(ui: &mut egui::Ui, pares: &[(Par, f64, f64)], banderas: &mut paises::Banderas, via: &str) {
    ui.add_space(4.0);
    if pares.is_empty() {
        ui.label(RichText::new(msg_lang("Nadie conectado todavía.", "Nobody connected yet.")).size(12.0).color(MUTED()));
        return;
    }
    por_paises(ui, pares, banderas);
    let semillas: Vec<_> = pares.iter().filter(|(p, _, _)| p.tiene >= 1.0).collect();
    let clientes: Vec<_> = pares.iter().filter(|(p, _, _)| p.tiene < 1.0).collect();
    // A lo ancho: encogida, la barra caía encima de la última columna.
    egui::ScrollArea::vertical().id_source("pares").max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
        for (titulo, lista, color) in [
            (i18n::semillas_titulo(semillas.len()), semillas, GREEN()),
            (i18n::clientes_titulo(clientes.len()), clientes, CYAN()),
        ] {
            if lista.is_empty() {
                continue;
            }
            ui.label(RichText::new(&titulo).size(11.5).strong().color(color));
            egui::Grid::new(("pares", color)).num_columns(7).spacing([18.0, 4.0]).striped(true).show(ui, |ui| {
                let cab = |ui: &mut egui::Ui, s: &str| {
                    ui.label(RichText::new(s).size(10.5).color(MUTED()));
                };
                cab(ui, msg_lang("PAÍS", "COUNTRY"));
                cab(ui, msg_lang("DIRECCIÓN", "ADDRESS"));
                cab(ui, msg_lang("PROGRAMA", "PROGRAM"));
                cab(ui, msg_lang("TIENE", "HAS"));
                cab(ui, msg_lang("TE MANDA", "SENDS YOU"));
                cab(ui, msg_lang("LE MANDAS", "YOU SEND"));
                cab(ui, via);
                ui.end_row();
                for (p, baja, sube) in lista {
                    let v = |b: f64| if b > 0.0 { format!("{}/s", fmt_size(b)) } else { "—".into() };
                    let t = |s: String| RichText::new(s).size(12.0);
                    ui.horizontal(|ui| match pais_de(p) {
                        Some(pais) => {
                            banderas.pintar(ui, pais);
                            ui.label(t(pais.nombre().into()));
                        }
                        None => {
                            ui.label(t("—".into()).color(MUTED()));
                        }
                    });
                    ui.label(t(p.direccion.clone()));
                    ui.label(t(if p.programa.is_empty() { "?".into() } else { p.programa.chars().take(34).collect() }));
                    ui.label(t(if p.tiene < 0.0 { "—".into() } else { format!("{:.0}%", (p.tiene * 100.0).floor()) }));
                    ui.label(t(v(*baja)).color(CYAN()));
                    ui.label(t(v(*sube)));
                    ui.label(t(p.via.clone()).color(MUTED()));
                    ui.end_row();
                }
            });
            ui.add_space(6.0);
        }
        ui.label(
            RichText::new(msg_lang(
                "El país se mira aquí, sin preguntar a nadie; con una VPN sale el de la VPN. Datos: NRO (nro.net), CC BY 4.0.",
                "The country is looked up here, without asking anyone; behind a VPN it is the VPN's. Data: NRO (nro.net), CC BY 4.0.",
            ))
            .size(10.5)
            .color(MUTED()),
        );
    });
}

/// Los archivos con su casilla. `true` = se ha cambiado alguna.
fn lista_archivos(ui: &mut egui::Ui, v: &mut [Archivo], con_progreso: bool) -> bool {
    let mut cambiado = false;
    let alto = 22.0;
    ui.add_space(4.0);
    egui::ScrollArea::vertical().id_source("archivos").max_height(320.0).auto_shrink([false, true]).show_rows(ui, alto, v.len(), |ui, r| {
        for a in &mut v[r] {
            ui.horizontal(|ui| {
                ui.set_height(alto);
                // El tamaño primero, y al nombre lo que quede: los hay larguísimos.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut s = fmt_size(a.bytes as f64);
                    if con_progreso && a.elegido {
                        s = format!("{}   {s}", porciento(a.parte()));
                    }
                    ui.add_space(12.0); // el sitio de la barra
                    ui.label(RichText::new(s).size(11.5).color(MUTED()));
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        cambiado |= ui.checkbox(&mut a.elegido, "").changed();
                        ui.add(egui::Label::new(RichText::new(&a.nombre).size(12.5)).truncate());
                    });
                });
            });
        }
    });
    cambiado
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Se pinta de verdad, a varios anchos, y se mira dónde ha caído cada cosa.
    #[test]
    fn cada_pais_va_en_su_linea_y_sin_pisar_a_otro() {
        let par = |ip: &str| Par { direccion: format!("{ip}:1"), programa: String::new(), tiene: 1.0, bajado: 0, subido: 0, via: String::new() };
        // Los de la captura que lo enseñó: Reino Unido, Sudáfrica, Alemania…
        let ips = ["128.232.0.1", "137.158.0.1", "141.20.1.1", "143.248.0.1", "130.206.0.1", "130.89.0.1", "128.250.0.1", "166.111.0.1", "131.114.0.1"];
        let pares: Vec<_> = ips.iter().map(|i| (par(i), 681.3 * 1024.0, 6.7 * 1024.0 * 1024.0)).collect();
        for ancho in [320.0, 500.0, 640.0, 853.0, 1100.0] {
            let ctx = egui::Context::default();
            let mut banderas = paises::Banderas::default();
            let mut sale = Vec::new();
            for _ in 0..3 {
                let entrada = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(ancho, 900.0))), ..Default::default() };
                let o = ctx.run(entrada, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| por_paises(ui, &pares, &mut banderas));
                });
                sale = o.shapes;
            }
            let (mut textos, mut dibujos) = (Vec::new(), Vec::new());
            for s in &sale {
                match &s.shape {
                    egui::Shape::Text(t) => {
                        assert_eq!(t.galley.rows.len(), 1, "partido a {ancho}: {}", t.galley.text());
                        textos.push(t.visual_bounding_rect());
                    }
                    egui::Shape::Rect(r) if r.fill_texture_id != egui::TextureId::default() => dibujos.push(r.rect),
                    egui::Shape::Mesh(m) => dibujos.push(m.calc_bounds()),
                    _ => {}
                }
            }
            assert_eq!((textos.len(), dibujos.len()), (ips.len(), ips.len()), "a {ancho}");
            for (t, b) in textos.iter().zip(&dibujos) {
                assert!((t.center().y - b.center().y).abs() < 6.0 && b.right() <= t.left(), "a {ancho}: {b:?} {t:?}");
                assert!(t.right() <= ancho, "se sale a {ancho}: {t:?}");
            }
            let todo: Vec<_> = textos.iter().chain(&dibujos).collect();
            for (i, a) in todo.iter().enumerate() {
                assert!(todo[i + 1..].iter().all(|b| !a.shrink(0.5).intersects(b.shrink(0.5))), "se pisan a {ancho}");
            }
        }
    }

    /// Se pegan tres de golpe: hay que poder elegir en los tres. El último tapaba
    /// a los otros, que se perdían sin decir nada.
    #[test]
    fn varios_a_la_vez_esperan_su_turno_para_elegir() {
        let c = |nombre: &str, n: usize| {
            let a = |n| Archivo { n, nombre: n.to_string(), bytes: 100, bajado: 0, elegido: true };
            Contenido::de_prueba(nombre, (0..n).map(a).collect())
        };
        let mut e = Estado::default();
        assert!(e.recibir(c("a", 2), None).is_none());
        assert!(e.recibir(c("suelto", 1), Some(100)).is_some());
        assert!(e.recibir(c("no cabe", 1), Some(99)).is_none());
        assert!(e.recibir(c("b", 3), None).is_none());
        assert_eq!(e.elegir.iter().map(|(c, _)| c.nombre.as_str()).collect::<Vec<_>>(), ["a", "no cabe", "b"]);
    }

    /// «Aplicar y reconectar» cuando la anterior no había acabado de abrir, por
    /// una lista de bloqueo que no contesta: la vieja se deja, y no llega nunca.
    #[tokio::test]
    async fn la_sesion_que_se_cambia_a_medio_abrir_se_deja() {
        let abiertas = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let lenta = |n: usize, ms| {
            let a = abiertas.clone();
            move || async move {
                tokio::time::sleep(Duration::from_millis(ms)).await;
                a.fetch_add(1, Ordering::SeqCst);
                anyhow::Ok(n)
            }
        };
        let mut s = Sesion::<usize>::default();
        // La que abre y otra que espera a la misma: tampoco puede abrirla ella.
        let (a, b) = (tokio::spawn(s.abrir(lenta(1, 200))), tokio::spawn(s.abrir(lenta(1, 200))));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(s.abriendo());
        s = Sesion::default();
        assert!(!s.abriendo());
        assert_eq!(s.abrir(lenta(2, 0)).await.unwrap().unwrap(), 2);
        assert!(a.await.unwrap().is_none() && b.await.unwrap().is_none());
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(abiertas.load(Ordering::SeqCst), 1);
        assert_eq!(s.abrir(lenta(3, 0)).await.unwrap().unwrap(), 2);
    }

    #[test]
    fn el_porcentaje_no_dice_cero_si_algo_hay_ni_cien_si_algo_falta() {
        let p = |b: f64, de: f64| porciento((b / de) as f32);
        // 241 MB de 50,1 GB.
        assert_eq!(p(241.4, 51302.0), "0.4%");
        assert_eq!((p(0.0, 1.0), p(9.99, 100.0), p(10.0, 100.0)), ("0%".into(), "9.9%".into(), "10%".into()));
        assert_eq!((p(99.99, 100.0), p(1.0, 1.0)), ("99%".into(), "100%".into()));
    }
}
