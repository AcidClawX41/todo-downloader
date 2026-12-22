//! Las claves, en el llavero del sistema: Administrador de credenciales en
//! Windows, Llavero en macOS, GNOME Keyring o KWallet en Linux.
//!
//! En los ajustes solo queda el NOMBRE de las que están allí. Sin llavero, que
//! en un Linux mínimo es lo normal, se siguen guardando en los ajustes, dentro
//! de una carpeta que solo puede leer el usuario.
//!
//! El proxy se queda fuera: hace falta antes que nada al arrancar, y si el
//! llavero estuviera cerrado se saldría a internet sin él.

use std::collections::{BTreeMap, BTreeSet};

use crate::*;

const SERVICIO: &str = "Todo Downloader";
const HF: &str = "huggingface";
const V2PH: &str = "v2ph";
const BOORU: &str = "booru:";

type Claves = BTreeMap<String, String>;

/// El llavero puede preguntar al usuario, y eso no puede parar la ventana:
/// todo lo que llama aquí va en un hilo aparte.
fn entrada(nombre: &str) -> keyring::Result<keyring::Entry> {
    keyring::Entry::new(SERVICIO, nombre)
}

fn leer(nombres: BTreeSet<String>) -> Result<Claves, String> {
    let mut v = Claves::new();
    for n in nombres {
        match entrada(&n).and_then(|e| e.get_secret()) {
            Ok(s) => {
                v.insert(n, String::from_utf8_lossy(&s).into_owned());
            }
            // La ha borrado alguien desde fuera.
            Err(keyring::Error::NoEntry) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(v)
}

/// Solo cuenta si después se lee igual.
fn guardar(nombre: &str, valor: &str) -> Result<(), String> {
    let e = entrada(nombre).map_err(|e| e.to_string())?;
    e.set_secret(valor.as_bytes()).map_err(|e| e.to_string())?;
    match e.get_secret() {
        Ok(s) if s == valor.as_bytes() => Ok(()),
        Ok(_) => Err("≠".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// Las que hay puestas ahora mismo.
fn puestas(s: &Settings) -> Claves {
    let mut v = Claves::new();
    v.insert(HF.into(), s.hf_token.clone());
    v.insert(V2PH.into(), s.v2ph_session.clone());
    for (k, c) in &s.booru_creds {
        v.insert(format!("{BOORU}{k}"), c.key.clone());
    }
    v.retain(|_, x| !x.is_empty());
    v
}

fn poner(s: &mut Settings, nombre: &str, valor: String) {
    match nombre {
        HF => s.hf_token = valor,
        V2PH => s.v2ph_session = valor,
        _ => {
            if let Some(k) = nombre.strip_prefix(BOORU) {
                s.booru_creds.entry(k.to_string()).or_default().key = valor;
            }
        }
    }
}

#[derive(Default)]
pub struct Llavero {
    /// Se ha podido leer. Hasta entonces no se sabe qué hay, y no se toca.
    listo: bool,
    guardadas: Claves,
    /// Lo que no ha querido guardar, para no insistir con lo mismo.
    rechazadas: Claves,
    ocupado: bool,
    fallo: String,
}

pub enum Aviso {
    Leidas(Result<Claves, String>),
    /// Nombre, valor y si ha quedado guardada (o borrada, si va vacía).
    Hecho(Vec<(String, String, Result<(), String>)>),
}

impl Llavero {
    /// Los ajustes tal y como van al disco: sin las claves que ya están en el
    /// llavero, y con sus nombres.
    pub fn para_disco(&self, s: &Settings) -> Settings {
        let mut d = s.clone();
        let hay = puestas(s);
        let mut fuera: BTreeSet<String> = hay.iter().filter(|(n, v)| self.guardadas.get(*n) == Some(v)).map(|(n, _)| n.clone()).collect();
        for n in &fuera {
            poner(&mut d, n, String::new());
        }
        if !self.listo {
            // Siguen allí aunque no se hayan podido leer.
            fuera.extend(s.en_llavero.iter().filter(|n| !hay.contains_key(*n)).cloned());
        }
        d.en_llavero = fuera;
        d.nocturna = d.theme == Theme::Nocturna;
        if d.nocturna {
            d.theme = Theme::Classic;
        }
        d
    }

    /// Lo que falta por llevar o por borrar (con el valor vacío).
    fn pendientes(&self, s: &Settings) -> Vec<(String, String)> {
        if !self.listo || self.ocupado {
            return Vec::new();
        }
        let hay = puestas(s);
        let nuevas = hay.iter().filter(|(n, v)| self.guardadas.get(*n) != Some(v) && self.rechazadas.get(*n) != Some(v));
        let borradas = self.guardadas.keys().filter(|n| !hay.contains_key(*n)).map(|n| (n.clone(), String::new()));
        nuevas.map(|(n, v)| (n.clone(), v.clone())).chain(borradas).collect()
    }
}

impl App {
    pub fn abrir_llavero(&mut self) {
        let nombres = self.settings.en_llavero.clone();
        if nombres.is_empty() {
            self.llavero.listo = true;
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Ev::Llavero(Aviso::Leidas(leer(nombres))));
        });
    }

    pub fn recibir_llavero(&mut self, a: Aviso) {
        let l = &mut self.llavero;
        match a {
            Aviso::Leidas(Ok(v)) => {
                let hay = puestas(&self.settings);
                for (n, x) in &v {
                    // Si mientras tanto se ha escrito otra, manda la nueva.
                    if !hay.contains_key(n) {
                        poner(&mut self.settings, n, x.clone());
                    }
                }
                l.guardadas = v;
                l.listo = true;
            }
            Aviso::Leidas(Err(e)) => l.fallo = e,
            Aviso::Hecho(v) => {
                l.ocupado = false;
                for (n, x, r) in v {
                    match r {
                        Ok(()) if x.is_empty() => {
                            l.guardadas.remove(&n);
                        }
                        Ok(()) => {
                            l.rechazadas.remove(&n);
                            l.guardadas.insert(n, x);
                        }
                        Err(e) => {
                            l.fallo = e;
                            // La anterior podría seguir allí, y ya no es la buena.
                            l.guardadas.remove(&n);
                            l.rechazadas.insert(n, x);
                        }
                    }
                }
            }
        }
    }

    /// Lleva al llavero lo que haya cambiado. Se llama al guardar los ajustes,
    /// cada medio minuto: escribiendo una clave no se guarda letra a letra.
    pub fn llevar_al_llavero(&mut self) {
        let v = self.llavero.pendientes(&self.settings);
        if v.is_empty() {
            return;
        }
        self.llavero.ocupado = true;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let hecho = v
                .into_iter()
                .map(|(n, x)| {
                    let r = if x.is_empty() {
                        match entrada(&n).and_then(|e| e.delete_credential()) {
                            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                            Err(e) => Err(e.to_string()),
                        }
                    } else {
                        guardar(&n, &x)
                    };
                    (n, x, r)
                })
                .collect();
            let _ = tx.send(Ev::Llavero(Aviso::Hecho(hecho)));
        });
    }

    pub fn ajuste_llavero(&mut self, ui: &mut egui::Ui) {
        let l = &self.llavero;
        ui.label(RichText::new(msg_lang("CLAVES", "KEYS")).size(11.0).color(MUTED()).strong());
        ui.add_space(4.0);
        let (texto, color) = if !l.listo && !l.fallo.is_empty() {
            (msg_lang("El llavero del sistema no se ha abierto. Las claves que guarda no se pueden usar hasta que se abra: reinicia la aplicación y permite el acceso, o escríbelas otra vez.",
                "The system keyring did not open. The keys it holds cannot be used until it does: restart the app and allow access, or type them again."), AMBER())
        } else if !l.rechazadas.is_empty() {
            (msg_lang("Alguna clave no ha cabido en el llavero del sistema, o no hay llavero: esas se guardan en los ajustes, en una carpeta que solo puede leer tu usuario.",
                "Some keys did not fit in the system keyring, or there is none: those are kept in the settings, in a folder only your user can read."), AMBER())
        } else {
            (msg_lang("Las claves de Hugging Face y de los boorus y la sesión de V2PH se guardan en el llavero del sistema, no en los ajustes.",
                "Hugging Face and booru keys and the V2PH session are kept in the system keyring, not in the settings."), MUTED())
        };
        let r = ui.label(RichText::new(texto).size(11.5).color(color));
        if !l.fallo.is_empty() {
            r.on_hover_text(&l.fallo);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ajustes() -> Settings {
        let mut s = Settings { hf_token: "hf_x".into(), v2ph_session: "s=1".into(), ..Default::default() };
        s.booru_creds.insert("gelbooru".into(), BooruCred { user: "yo".into(), key: "k".into() });
        s
    }

    #[test]
    fn al_disco_solo_va_lo_que_no_esta_en_el_llavero() {
        let s = ajustes();
        let mut l = Llavero { listo: true, ..Default::default() };
        // Nada guardado aún: todo sigue en los ajustes.
        let d = l.para_disco(&s);
        assert_eq!((puestas(&d).len(), d.en_llavero.len()), (3, 0));
        assert_eq!(l.pendientes(&s).len(), 3);

        l.guardadas = puestas(&s);
        let d = l.para_disco(&s);
        assert!(puestas(&d).is_empty());
        assert_eq!(d.en_llavero.iter().map(String::as_str).collect::<Vec<_>>(), ["booru:gelbooru", "huggingface", "v2ph"]);
        assert_eq!(d.booru_creds["gelbooru"].user, "yo");
        assert!(l.pendientes(&s).is_empty());

        // Una cambiada va al disco hasta que se guarde; una borrada, se quita.
        let mut s2 = s.clone();
        s2.hf_token = "hf_y".into();
        s2.v2ph_session.clear();
        let d2 = l.para_disco(&s2);
        assert_eq!(d2.hf_token, "hf_y");
        assert_eq!(d2.en_llavero.len(), 1);
        assert_eq!(l.pendientes(&s2), [("huggingface".to_string(), "hf_y".to_string()), ("v2ph".to_string(), String::new())]);

        // Cerrado: no se olvida lo que guarda, ni se borra nada de él.
        let cerrado = Llavero::default();
        let d3 = cerrado.para_disco(&d);
        assert_eq!(d3.en_llavero, d.en_llavero);
        assert!(cerrado.pendientes(&d).is_empty());
        let mut otra = d.clone();
        otra.hf_token = "hf_z".into();
        let d4 = cerrado.para_disco(&otra);
        assert_eq!((d4.hf_token.as_str(), d4.en_llavero.len()), ("hf_z", 2));
    }

    /// Con el llavero de verdad: `cargo test llavero -- --ignored`.
    #[test]
    #[ignore = "escribe en el llavero del sistema"]
    fn el_de_verdad() {
        let n = "prueba-automatica";
        guardar(n, "ñandú\u{1F511}=1").unwrap();
        guardar(n, "otra").unwrap();
        assert_eq!(leer([n.to_string(), "no-existe".into()].into()).unwrap(), [(n.to_string(), "otra".to_string())].into());
        eprintln!("larga: {:?}", guardar(n, &"x".repeat(4000)));
        entrada(n).unwrap().delete_credential().unwrap();
        assert!(leer([n.to_string()].into()).unwrap().is_empty());
    }
}
