//! De qué país es una dirección, y su bandera.
//!
//! Los datos van DENTRO de la aplicación: preguntárselo a un servicio sería
//! contarle con quién se comparte. A cambio envejecen con cada versión, y una
//! VPN enseña el país de la VPN. Ver `tools/paises/LICENCIAS.md`.

use std::io::Read;
use std::net::IpAddr;
use std::sync::OnceLock;

use eframe::egui;

const DATOS: &[u8] = include_bytes!("../assets/paises.bin");
const BANDERAS: &[u8] = include_bytes!("../assets/banderas.png");
const COLUMNAS: usize = 16;

/// Un país: su sitio en la tabla.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Pais(u8);

struct Tabla {
    /// Código y nombre en español y en inglés.
    paises: Vec<[String; 3]>,
    /// Dónde empieza cada tramo y de quién es (0 = de nadie).
    v4: Vec<(u32, u8)>,
    /// Lo mismo, con los 48 primeros bits.
    v6: Vec<(u64, u8)>,
}

fn tabla() -> &'static Tabla {
    static T: OnceLock<Tabla> = OnceLock::new();
    // Va dentro del ejecutable: si no se lee, es que se generó mal, y lo dice
    // una prueba. Aquí, sin banderas y ya está.
    T.get_or_init(|| leer(DATOS).unwrap_or(Tabla { paises: vec![], v4: vec![], v6: vec![] }))
}

fn leer(d: &[u8]) -> Option<Tabla> {
    let mut b = Vec::new();
    flate2::read::DeflateDecoder::new(d).read_to_end(&mut b).ok()?;
    let mut r = b.into_iter();
    let texto = |r: &mut std::vec::IntoIter<u8>, n: usize| String::from_utf8(r.take(n).collect()).ok();
    let paises = (0..r.next()?)
        .map(|_| {
            let codigo = texto(&mut r, 2)?;
            let n = r.next()?.into();
            let es = texto(&mut r, n)?;
            let n = r.next()?.into();
            Some([codigo, es, texto(&mut r, n)?])
        })
        .collect::<Option<Vec<_>>>()?;
    let mut lista = || {
        let n = u32::from_le_bytes([r.next()?, r.next()?, r.next()?, r.next()?]);
        let mut a = 0u64;
        (0..n)
            .map(|_| {
                let (mut paso, mut bits) = (0, 0);
                loop {
                    let c = r.next()?;
                    paso |= u64::from(c & 127) << bits;
                    bits += 7;
                    if c < 128 {
                        break;
                    }
                }
                a += paso;
                Some((a, r.next()?))
            })
            .collect::<Option<Vec<_>>>()
    };
    let v4 = lista()?.into_iter().map(|(a, p)| (a as u32, p)).collect();
    Some(Tabla { paises, v4, v6: lista()? })
}

/// `None` para las direcciones de casa y las que no son de ningún país.
pub fn de(ip: IpAddr) -> Option<Pais> {
    fn en<T: Ord + Copy>(v: &[(T, u8)], a: T) -> u8 {
        v.partition_point(|(i, _)| *i <= a).checked_sub(1).map_or(0, |i| v[i].1)
    }
    let t = tabla();
    let p = match ip.to_canonical() {
        IpAddr::V4(i) => en(&t.v4, i.into()),
        IpAddr::V6(i) => en(&t.v6, (u128::from(i) >> 80) as u64),
    };
    (p > 0).then(|| Pais(p - 1))
}

impl Pais {
    pub fn nombre(self) -> &'static str {
        let p = &tabla().paises[usize::from(self.0)];
        crate::msg_lang(&p[1], &p[2])
    }

    /// Su trozo de la imagen con todas.
    fn recorte(self) -> egui::Rect {
        let filas = tabla().paises.len().div_ceil(COLUMNAS) as f32;
        let (c, f) = (usize::from(self.0) % COLUMNAS, usize::from(self.0) / COLUMNAS);
        let paso = egui::vec2(1.0 / COLUMNAS as f32, 1.0 / filas);
        egui::Rect::from_min_size(egui::pos2(c as f32 * paso.x, f as f32 * paso.y), paso)
    }
}

/// Las banderas, ya en la tarjeta gráfica. Se cargan la primera vez.
#[derive(Default)]
pub struct Banderas(Option<egui::TextureHandle>);

impl Banderas {
    pub fn pintar(&mut self, ui: &mut egui::Ui, p: Pais) {
        let t = self.0.get_or_insert_with(|| {
            let i = image::load_from_memory(BANDERAS).map(|i| i.into_rgba8()).unwrap_or_default();
            let tam = [i.width() as usize, i.height() as usize];
            let c = egui::ColorImage::from_rgba_unmultiplied(tam, &i);
            ui.ctx().load_texture("banderas", c, egui::TextureOptions::LINEAR)
        });
        let img = egui::Image::new((t.id(), egui::vec2(18.0, 13.5))).uv(p.recorte()).rounding(2.0);
        ui.add(img).on_hover_text(p.nombre());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codigo(ip: &str) -> Option<&'static str> {
        de(ip.parse().unwrap()).map(|p| tabla().paises[usize::from(p.0)][0].as_str())
    }

    #[test]
    fn cada_direccion_con_su_pais() {
        // Redes de países conocidos: universidades y operadoras de siempre.
        assert_eq!(codigo("158.109.0.1"), Some("ES")); // Univ. Autònoma de Barcelona
        assert_eq!(codigo("133.11.0.1"), Some("JP")); // Univ. de Tokio
        assert_eq!(codigo("18.7.22.69"), Some("US")); // MIT
        assert_eq!(codigo("111.68.96.1"), Some("PK")); // Universidades de Pakistán
        assert_eq!(codigo("14.139.1.1"), Some("IN")); // Universidades de la India
        assert_eq!(codigo("::ffff:158.109.0.1"), Some("ES"));
        assert_eq!(codigo("2001:720::1"), Some("ES")); // RedIRIS
        // Un trozo de una red alemana, repartido a otro país; y la red, después.
        assert_eq!((codigo("2.58.197.15"), codigo("2.58.197.16")), (Some("BE"), Some("DE")));
        for casa in ["127.0.0.1", "192.168.1.7", "10.0.0.1", "172.20.0.1", "::1", "fe80::1", "0.0.0.0", "255.255.255.255"] {
            assert_eq!(codigo(casa), None, "{casa}");
        }
    }

    #[test]
    fn hay_bandera_y_nombre_para_todos() {
        let t = tabla();
        assert!(t.paises.len() > 200 && t.v4.len() > 100_000 && t.v6.len() > 100_000);
        assert!(t.v4.windows(2).all(|v| v[0].0 < v[1].0) && t.v6.windows(2).all(|v| v[0].0 < v[1].0));
        assert!(t.paises.iter().flatten().all(|s| !s.is_empty()));
        assert!(t.v4.iter().all(|(_, p)| usize::from(*p) <= t.paises.len()));
        let i = image::load_from_memory(BANDERAS).unwrap();
        assert_eq!((i.width() as usize, i.height() as usize), (COLUMNAS * 40, t.paises.len().div_ceil(COLUMNAS) * 30));
    }
}
