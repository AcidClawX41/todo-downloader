//! El icono de la aplicación, que va con la skin: fondo oscuro en la Nocturna y
//! rojo en las demás. Es el logo del menú, la ventana y la barra de tareas; el
//! del archivo .exe es siempre el rojo, lo pone build.rs.

use crate::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icono {
    Rojo,
    Noche,
}

impl From<Theme> for Icono {
    fn from(t: Theme) -> Self {
        if t == Theme::Nocturna { Icono::Noche } else { Icono::Rojo }
    }
}

impl Icono {
    fn dibujo(self) -> &'static [u8] {
        match self {
            Icono::Rojo => include_bytes!("../assets/iconos/rojo.png"),
            Icono::Noche => include_bytes!("../assets/iconos/noche.png"),
        }
    }

    /// A la medida justa: si reduce la tarjeta gráfica, sale dentado.
    fn a_medida(self, lado: u32) -> Option<image::RgbaImage> {
        let img = image::load_from_memory(self.dibujo()).ok()?;
        Some(img.resize_exact(lado, lado, image::imageops::FilterType::Lanczos3).into_rgba8())
    }

    /// Para la ventana. `None` si algo falla: se arranca igual, sin icono propio.
    pub fn ventana(self) -> Option<egui::IconData> {
        let img = image::load_from_memory(self.dibujo()).ok()?.into_rgba8();
        let (width, height) = img.dimensions();
        Some(egui::IconData { rgba: img.into_raw(), width, height })
    }

    /// El de la skin guardada, antes de que haya ventana: eframe lo pide al crearla y los
    /// ajustes no se cargan hasta después.
    pub fn guardado() -> Self {
        let leer = || std::fs::read_to_string(eframe::storage_dir(ID_AJUSTES)?.join("app.ron")).ok();
        leer().map_or(Icono::Rojo, |t| Self::en(&t))
    }

    fn en(ajustes: &str) -> Self {
        if ajustes.contains("nocturna:true") { Icono::Noche } else { Icono::Rojo }
    }

    /// Cambia el de la ventana que está abierta.
    pub fn aplicar(self, ctx: &egui::Context) {
        #[cfg(windows)]
        {
            let _ = ctx;
            en_windows(self);
        }
        #[cfg(not(windows))]
        if let Some(i) = self.ventana() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(Arc::new(i))));
        }
    }
}

/// En Windows son dos, y egui solo cambia el pequeño: la barra de tareas usa el
/// grande. Los anteriores no se liberan; son unos KB por cada cambio.
#[cfg(windows)]
fn en_windows(i: Icono) {
    use windows_sys::Win32::UI::{Input::KeyboardAndMouse::GetActiveWindow, WindowsAndMessaging::*};
    // SAFETY: es la ventana de este hilo, que está activa porque se acaba de
    // pulsar en ella; los bytes viven hasta que la llamada los ha copiado.
    unsafe {
        let v = GetActiveWindow();
        if v.is_null() {
            return;
        }
        for (cual, medida) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
            let lado = GetSystemMetrics(medida);
            let Some(img) = i.a_medida(lado as u32) else { continue };
            let mut b = Vec::new();
            if img.write_to(&mut std::io::Cursor::new(&mut b), image::ImageFormat::Png).is_err() {
                continue;
            }
            let h = CreateIconFromResourceEx(b.as_ptr(), b.len() as u32, 1, 0x0003_0000, lado, lado, LR_DEFAULTCOLOR);
            if !h.is_null() {
                SendMessageW(v, WM_SETICON, cual as usize, h as isize);
            }
        }
    }
}

/// El del menú, ya dibujado, con su icono y su medida en píxeles.
#[derive(Default)]
pub struct Logo(Option<(Icono, u32, egui::TextureHandle)>);

impl Logo {
    pub fn pintar(&mut self, ui: &mut egui::Ui, i: Icono, lado: f32) {
        let px = (lado * ui.ctx().pixels_per_point()).round() as u32;
        if !self.0.as_ref().is_some_and(|(j, p, _)| (*j, *p) == (i, px)) {
            let Some(img) = i.a_medida(px) else { return };
            let c = egui::ColorImage::from_rgba_unmultiplied([px as usize; 2], &img);
            self.0 = Some((i, px, ui.ctx().load_texture("logo", c, egui::TextureOptions::LINEAR)));
        }
        if let Some((_, _, t)) = &self.0 {
            ui.image((t.id(), egui::vec2(lado, lado)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Memoria(String);
    impl eframe::Storage for Memoria {
        fn get_string(&self, _: &str) -> Option<String> {
            Some(self.0.clone())
        }
        fn set_string(&mut self, _: &str, v: String) {
            self.0 = v;
        }
        fn flush(&mut self) {}
    }

    /// Se busca en el texto de los ajustes, así que tiene que escribirse así. Y la
    /// skin nueva no puede ir en `theme`: la 1.9.0 perdería todos los ajustes.
    #[test]
    fn la_skin_nocturna_se_guarda_aparte_y_trae_su_icono() {
        for (tema, icono) in [(Theme::Nocturna, Icono::Noche), (Theme::HotPink, Icono::Rojo)] {
            let mut m = Memoria(String::new());
            let s = Settings { theme: tema, ..Default::default() };
            eframe::set_value(&mut m, eframe::APP_KEY, &llavero::Llavero::default().para_disco(&s));
            assert!(!m.0.contains("theme:Nocturna"));
            assert_eq!((Icono::en(&m.0), Icono::from(tema)), (icono, icono));
            assert_eq!(icono.ventana().unwrap().width, 256);
            assert_eq!(icono.a_medida(44).unwrap().dimensions(), (44, 44));
        }
        assert_eq!(Icono::en(""), Icono::Rojo);
    }
}
