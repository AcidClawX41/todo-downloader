//! El proxy de la aplicación: uno, el que ponga el usuario, y solo cuando él
//! lo enciende.
//!
//! Es un valor global por lo mismo que el idioma (ver `i18n.rs`): lo necesitan
//! una docena de sitios que crean su propio cliente o lanzan un programa, y
//! uno solo que se olvidara saldría a internet por su cuenta sin que se
//! notara. Por eso todo cliente se crea con `constructor`, y todo programa
//! externo lleva `entorno`.
//!
//! No cubre los torrents, que tienen su propio ajuste (ver `torrents.rs`), ni
//! cyberdrop-dl.

use crate::egui;
use std::sync::RwLock;

static PROXY: RwLock<Option<String>> = RwLock::new(None);

/// Los clientes que se reparten entre muchas peticiones. Se tiran al cambiar
/// el proxy y se crean de nuevo al pedirlos: uno guardado para siempre
/// seguiría saliendo por donde salía antes.
static SIN_REDIRECCION: RwLock<Option<reqwest::Client>> = RwLock::new(None);
static GENERAL: RwLock<Option<reqwest::Client>> = RwLock::new(None);

/// A lo que se le habla directamente aunque haya proxy: este mismo ordenador.
const SIN_PROXY: &str = "localhost,127.0.0.1,::1";

/// Entiende lo que se pega en Ajustes y lo deja como lo quieren los clientes.
///
/// `socks5` pasa a `socks5h`: la diferencia es quién pregunta el nombre del
/// sitio al DNS. Con el primero lo haría este ordenador, y quien lleva la red
/// seguiría viendo a dónde se entra.
pub fn normalizar(texto: &str) -> Result<String, &'static str> {
    let t = texto.trim();
    let mal = crate::msg_lang(
        "No se entiende. Debe ser como http://servidor:8080 o socks5://usuario:clave@servidor:1080",
        "Not understood. It should look like http://server:8080 or socks5://user:password@server:1080",
    );
    let con_esquema = if t.contains("://") { t.to_string() } else { format!("http://{t}") };
    let u = reqwest::Url::parse(&con_esquema).map_err(|_| mal)?;
    let esquema = match u.scheme() {
        "http" | "https" => u.scheme(),
        "socks5" | "socks5h" => "socks5h",
        _ => return Err(mal),
    };
    if u.host_str().is_none_or(str::is_empty) || u.port_or_known_default().is_none() || !matches!(u.path(), "" | "/") {
        return Err(mal);
    }
    let resto = con_esquema.split_once("://").map_or("", |(_, r)| r).trim_end_matches('/');
    let listo = format!("{esquema}://{resto}");
    reqwest::Proxy::all(&listo).map_err(|_| mal)?;
    Ok(listo)
}

/// Pone el proxy (ya normalizado) o lo quita.
pub fn poner(p: Option<String>) {
    if let Ok(mut g) = PROXY.write() {
        *g = p;
    }
    for c in [&SIN_REDIRECCION, &GENERAL] {
        if let Ok(mut g) = c.write() {
            *g = None;
        }
    }
}

fn guardado(sitio: &RwLock<Option<reqwest::Client>>, crear: impl FnOnce() -> reqwest::Client) -> reqwest::Client {
    if let Some(c) = sitio.read().ok().and_then(|g| g.clone()) {
        return c;
    }
    let c = crear();
    if let Ok(mut g) = sitio.write() {
        *g = Some(c.clone());
    }
    c
}

pub fn sin_redireccion(crear: impl FnOnce() -> reqwest::Client) -> reqwest::Client {
    guardado(&SIN_REDIRECCION, crear)
}

/// Deja a mano el cliente general para `vigente`.
pub fn guardar_general(c: &reqwest::Client) {
    if let Ok(mut g) = GENERAL.write() {
        *g = Some(c.clone());
    }
}

/// El cliente general de AHORA. Para lo que espera horas: al empezar se le dio
/// uno, y mientras tanto puede haberse encendido o apagado el proxy.
pub fn vigente(antiguo: &reqwest::Client) -> reqwest::Client {
    GENERAL.read().ok().and_then(|g| g.clone()).unwrap_or_else(|| antiguo.clone())
}

/// El usuario y la clave de una URL van con `%XX`; el proxy los espera sueltos.
pub fn descodificar(t: &str) -> String {
    let b = t.as_bytes();
    let mut r = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let par = b.get(i + 1..i + 3).and_then(|p| std::str::from_utf8(p).ok());
        match par.and_then(|p| u8::from_str_radix(p, 16).ok()) {
            Some(c) if b[i] == b'%' => {
                r.push(c);
                i += 3;
            }
            _ => {
                r.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&r).into_owned()
}

pub fn actual() -> Option<String> {
    PROXY.read().ok()?.clone()
}

/// El punto de partida de TODO cliente HTTP de la aplicación.
pub fn constructor() -> reqwest::ClientBuilder {
    constructor_con(actual())
}

fn constructor_con(proxy: Option<String>) -> reqwest::ClientBuilder {
    let c = reqwest::Client::builder();
    match proxy.and_then(|p| reqwest::Proxy::all(p).ok()) {
        // Poner uno a mano desactiva el del sistema.
        Some(p) => c.proxy(p.no_proxy(reqwest::NoProxy::from_string(SIN_PROXY))),
        None => c,
    }
}

/// Lo mismo para yt-dlp y gallery-dl. Por variables de entorno y no por
/// `--proxy`: la línea de órdenes de un programa la puede leer cualquiera en
/// este ordenador, y ahí iría la clave.
pub fn entorno(cmd: &mut tokio::process::Command) {
    let Some(p) = actual() else { return };
    for k in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        // En Linux son variables distintas en mayúsculas y en minúsculas, y
        // cada programa mira unas.
        cmd.env(k, &p).env(k.to_ascii_lowercase(), &p);
    }
    cmd.env("NO_PROXY", SIN_PROXY).env("no_proxy", SIN_PROXY);
}

/// Con qué dirección se sale a internet: «203.0.113.7 (ES)».
///
/// Lo contesta Cloudflare, en una página pensada para eso.
async fn probar(proxy: String) -> Result<String, String> {
    let c = constructor_con(Some(proxy)).timeout(std::time::Duration::from_secs(20)).build().map_err(|e| e.to_string())?;
    let r = c.get("https://www.cloudflare.com/cdn-cgi/trace").send().await.map_err(|e| causa(&e))?;
    let t = r.error_for_status().map_err(|e| causa(&e))?.text().await.map_err(|e| causa(&e))?;
    leer_traza(&t).ok_or_else(|| "?".into())
}

/// La causa de fondo: la de fuera solo dice «error sending request».
fn causa(e: &reqwest::Error) -> String {
    let mut e: &dyn std::error::Error = e;
    while let Some(s) = e.source() {
        e = s;
    }
    e.to_string()
}

fn leer_traza(t: &str) -> Option<String> {
    let campo = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)).map(str::trim).filter(|v| !v.is_empty());
    let ip = campo("ip=")?;
    Some(campo("loc=").map_or(ip.to_string(), |p| format!("{ip} ({p})")))
}

impl crate::App {
    /// Enciende o apaga el proxy. Falso si la dirección no vale: entonces se
    /// queda apagado y se dice, que es mejor que creer que se sale por él.
    fn encender_proxy(&mut self, si: bool) {
        let valor = match si.then(|| normalizar(&self.settings.proxy_url)).transpose() {
            Ok(v) => v,
            Err(e) => {
                self.settings.proxy_on = false;
                self.proxy_dice = Some(Err(e.into()));
                return;
            }
        };
        self.settings.proxy_on = si;
        self.proxy_dice = None;
        poner(valor);
        self.client = crate::construir_cliente(self.settings.forzar_ipv4);
        guardar_general(&self.client);
        // El cupo apuntado era el de la otra conexión.
        crate::mega::olvidar_cupo();
        if si {
            self.probar_proxy();
        }
    }

    fn probar_proxy(&mut self) {
        match normalizar(&self.settings.proxy_url) {
            Err(e) => self.proxy_dice = Some(Err(e.into())),
            Ok(p) => {
                self.proxy_dice = None;
                self.proxy_probando = true;
                let tx = self.tx.clone();
                self.rt.spawn(async move {
                    let _ = tx.send(crate::Ev::ProxyProbado(probar(p).await));
                });
            }
        }
    }

    /// El proxy, dentro de la tarjeta «Red» de Ajustes.
    pub fn ajuste_proxy(&mut self, ui: &mut egui::Ui) {
        use crate::{msg_lang, AMBER, GREEN, MUTED};
        use crate::egui::RichText;
        ui.label(msg_lang("Proxy (opcional):", "Proxy (optional):"));
        ui.horizontal_wrapped(|ui| {
            // Encendido no se edita: a medio escribir no hay dirección que
            // valga, y habría que elegir entre salir sin proxy o no salir.
            ui.add_enabled(
                !self.settings.proxy_on,
                egui::TextEdit::singleline(&mut self.settings.proxy_url)
                    .hint_text(crate::pista_gris(msg_lang("socks5://usuario:clave@servidor:1080", "socks5://user:password@server:1080")))
                    .desired_width(330.0)
                    .margin(egui::vec2(8.0, 6.0)),
            );
            let hay = !self.settings.proxy_url.trim().is_empty() && !self.proxy_probando;
            if ui.add_enabled(hay, egui::Button::new(msg_lang("Probar", "Test"))).clicked() {
                self.probar_proxy();
            }
        });
        let mut si = self.settings.proxy_on;
        if ui.checkbox(&mut si, msg_lang("Descargar a través de este proxy", "Download through this proxy")).changed() {
            self.encender_proxy(si);
        }
        if self.proxy_probando {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(msg_lang("Probando…", "Testing…")).size(12.0).color(MUTED()));
            });
        }
        match &self.proxy_dice {
            Some(Ok(ip)) => {
                ui.label(RichText::new(format!("{} {ip}", msg_lang("Funciona. Los sitios verán esta dirección:", "It works. Sites will see this address:"))).size(12.0).color(GREEN()));
            }
            Some(Err(e)) => {
                ui.label(RichText::new(format!("{} {e}", msg_lang("No funciona:", "It does not work:"))).size(12.0).color(AMBER()));
            }
            None => {}
        }
        ui.label(
            RichText::new(msg_lang(
                "Vale para las descargas que empiecen a partir de ahora, también las de yt-dlp y gallery-dl. No para cyberdrop-dl, y los torrents lo encienden aparte, en su pestaña. La clave se guarda sin cifrar con el resto de los ajustes. La aplicación nunca lo enciende por su cuenta.",
                "It applies to downloads started from now on, including those of yt-dlp and gallery-dl. Not to cyberdrop-dl, and torrents switch it on separately, in their tab. The password is stored unencrypted with the other settings. The app never switches it on by itself.",
            ))
            .size(11.5)
            .color(MUTED()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_entiende_lo_que_se_suele_pegar() {
        let casos = [
            ("servidor.net:8080", Some("http://servidor.net:8080")),
            (" http://10.0.0.1:3128/ ", Some("http://10.0.0.1:3128")),
            ("socks5://127.0.0.1:1080", Some("socks5h://127.0.0.1:1080")),
            ("socks5h://u:p%40x@s.net:1080", Some("socks5h://u:p%40x@s.net:1080")),
            ("https://s.net", Some("https://s.net")),
            ("socks5://s.net", None),
            ("", None),
            ("ftp://s.net:21", None),
            ("http://s.net:8080/ruta", None),
            ("esto no es nada", None),
        ];
        for (de, a) in casos {
            assert_eq!(normalizar(de).ok().as_deref(), a, "{de}");
        }
    }

    #[test]
    fn se_lee_la_direccion_de_salida() {
        assert_eq!(leer_traza("fl=1\nip=203.0.113.7\nts=1\nloc=ES\n").as_deref(), Some("203.0.113.7 (ES)"));
        assert_eq!(leer_traza("<html>"), None);
    }
}
