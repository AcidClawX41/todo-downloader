//! Avisar de que hay una versión más nueva de Todo Downloader.
//!
//! Solo AVISA: no baja ni cambia nada. Pregunta a GitHub como mucho una vez al
//! día y no manda ningún dato, aunque GitHub ve la dirección de quien pregunta,
//! como en cualquier visita. Por eso se puede apagar.

use super::*;

const DONDE: &str = "AcidClawX41/todo-downloader";
const CADA: u64 = 24 * 3600;

/// Página de la última publicada.
pub fn pagina() -> String {
    format!("https://github.com/{DONDE}/releases/latest")
}

/// ¿Toca preguntar? Una fecha del futuro es un reloj que se ha corregido.
fn toca(ultima_vez: u64, ahora: u64) -> bool {
    ultima_vez > ahora || ahora - ultima_vez >= CADA
}

impl App {
    /// Al arrancar.
    pub fn mirar_novedades(&mut self) {
        let ahora = mega::ahora();
        if !self.settings.aviso_version || !toca(self.settings.version_mirada, ahora) {
            return;
        }
        let (client, tx) = (self.client.clone(), self.tx.clone());
        self.rt.spawn(async move {
            // Sin respuesta no se apunta nada: ya se preguntará al abrir otra vez.
            if let Some(v) = ultima_publicada(&client, DONDE).await {
                let _ = tx.send(Ev::Novedad(v, ahora));
            }
        });
    }

    pub fn novedad(&mut self, version: String, cuando: u64) {
        self.settings.version_mirada = cuando;
        self.settings.version_vista = version;
    }

    /// La versión nueva, si la hay. Se compara cada vez: tras actualizar, lo
    /// apuntado por la anterior deja de ser una novedad.
    fn hay_novedad(&self) -> Option<&str> {
        let v = self.settings.version_vista.as_str();
        (self.settings.aviso_version && version_anterior(env!("CARGO_PKG_VERSION"), v)).then_some(v)
    }

    /// Bajo el número de versión, en la barra lateral.
    pub fn novedad_ui(&self, ui: &mut egui::Ui) {
        if let Some(v) = self.hay_novedad() {
            let r = ui.link(RichText::new(i18n::version_nueva(v)).size(11.5).color(GREEN()));
            if r.on_hover_text(msg_lang("Abrir la página de descarga", "Open the download page")).clicked() {
                let _ = open::that(pagina());
            }
        }
    }

    pub fn ajuste_novedades(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(
            &mut self.settings.aviso_version,
            msg_lang("Avisar cuando haya una versión nueva", "Tell me when there is a new version"),
        );
        ui.label(
            RichText::new(msg_lang(
                "Pregunta a GitHub una vez al día. No manda datos tuyos ni instala nada; GitHub ve tu dirección, como en cualquier visita.",
                "Asks GitHub once a day. It sends no data of yours and installs nothing; GitHub sees your address, as in any visit.",
            ))
            .size(11.0)
            .color(MUTED()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_pregunta_una_vez_al_dia() {
        assert!(toca(0, 1_800_000_000));
        assert!(!toca(1_800_000_000, 1_800_000_000 + CADA - 1));
        assert!(toca(1_800_000_000, 1_800_000_000 + CADA));
        assert!(toca(1_900_000_000, 1_800_000_000));
    }

    #[test]
    fn solo_avisa_si_es_mas_nueva() {
        assert!(version_anterior("2.0.0", "2.0.1") && version_anterior("1.9.0", "v2.0.0"));
        assert!(!version_anterior("2.0.0", "2.0.0") && !version_anterior("2.0.0", "1.9.0"));
        assert!(!version_anterior("2.0.0", ""));
    }

    /// Pregunta a GitHub de verdad: `cargo test -- --ignored novedades_en_vivo --nocapture`.
    #[test]
    #[ignore = "usa internet"]
    fn novedades_en_vivo() {
        let v = tokio::runtime::Runtime::new().unwrap().block_on(ultima_publicada(&crate::motores::cliente_de_prueba(), DONDE));
        println!("última publicada: {v:?}");
        assert!(v.is_some_and(|v| version_numeros(&v).is_some()));
    }
}
