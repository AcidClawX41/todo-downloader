//! La ventana y el trabajo de fondo, separados.
//!
//! egui solo llama a la aplicación cuando va a pintar, y una ventana
//! MINIMIZADA no se pinta. Todo lo que no es dibujar colgaba de ahí: con la
//! ventana abajo las descargas seguían, pero la cola no se guardaba en disco,
//! los torrents no paraban al terminar, el horario no se cumplía, el aviso de
//! «ha acabado» no salía y los mensajes de las descargas se amontonaban en
//! memoria hasta volver a abrirla. Justo en las sesiones largas.
//!
//! Aquí un hilo mira una vez por segundo si hace rato que no se pinta, y
//! entonces hace él ese trabajo.

use super::App;
use eframe::egui;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

/// Sin pintar más de esto, la ventana no se está viendo. Pintando va cada
/// 600 ms como mucho, así que no se pisan.
const SIN_PINTAR: Duration = Duration::from_secs(2);

struct Dentro {
    app: App,
    pintado: Instant,
    cerrando: bool,
}

pub struct Ventana(Arc<Mutex<Dentro>>);

impl Ventana {
    pub fn nueva(app: App, ctx: &egui::Context) -> Self {
        let d = Arc::new(Mutex::new(Dentro { app, pintado: Instant::now(), cerrando: false }));
        let (debil, ctx) = (Arc::downgrade(&d), ctx.clone());
        let hilo = std::thread::Builder::new().name("fondo".into());
        // Sin hilo se queda como antes: solo trabaja mientras se ve.
        let _ = hilo.spawn(move || fondo(&debil, &ctx));
        Self(d)
    }

    fn d(&self) -> MutexGuard<'_, Dentro> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// `Weak`: este hilo no mantiene viva la aplicación.
fn fondo(d: &Weak<Mutex<Dentro>>, ctx: &egui::Context) {
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let Some(d) = d.upgrade() else { return };
        // Si se está pintando no hace falta. Y si quedó a medias por un fallo,
        // no se toca: que lo cuente quien pinta.
        let Ok(mut d) = d.try_lock() else { continue };
        if d.cerrando {
            return;
        }
        if d.pintado.elapsed() > SIN_PINTAR {
            d.app.sin_ver(true);
            d.app.trabajar(ctx);
            d.app.sin_ver(false);
        }
    }
}

impl eframe::App for Ventana {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let mut d = self.d();
        d.app.update(ctx, frame);
        d.pintado = Instant::now();
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.d().app.save(storage);
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        let mut d = self.d();
        // La cola se cierra anotando lo que estaba en marcha; que nadie la
        // vuelva a guardar encima.
        d.cerrando = true;
        d.app.on_exit(gl);
    }
}

/// «Cerrar ventana» en la barra de tareas, con la ventana minimizada.
///
/// eframe apunta el cierre y espera a pintar para cumplirlo, y minimizada no
/// pinta: el programa seguía abierto hasta volver a levantarla. Se levanta aquí,
/// al ver pasar la orden, y el cierre sigue su camino de siempre.
#[cfg(windows)]
pub fn cerrar_minimizada(b: &mut winit::event_loop::EventLoopBuilder<eframe::UserEvent>) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, ShowWindow, MSG, SC_CLOSE, SW_RESTORE, WM_CLOSE, WM_SYSCOMMAND};
    use winit::platform::windows::EventLoopBuilderExtWindows;
    b.with_msg_hook(|m| {
        // SAFETY: winit pasa aquí el `MSG` que acaba de recoger de su cola, vivo
        // mientras dura la llamada.
        unsafe {
            let m = &*m.cast::<MSG>();
            // Los cuatro bits de abajo de una orden de sistema los usa Windows.
            let cierra = m.message == WM_CLOSE || (m.message == WM_SYSCOMMAND && m.wParam & 0xFFF0 == SC_CLOSE as usize);
            if cierra && IsIconic(m.hwnd) != 0 {
                ShowWindow(m.hwnd, SW_RESTORE);
            }
        }
        false
    });
}
