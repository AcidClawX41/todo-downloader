//! El mapa: cada archivo es un rectángulo tan grande como lo que ocupa. Los
//! rectángulos se hacen lo más cuadrados posible (Bruls, Huizing y van Wijk).

use super::Arbol;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caja {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Cuadro {
    pub n: u32,
    pub caja: Caja,
    /// Se pinta entera: un archivo, o una carpeta demasiado pequeña para abrirla.
    pub hoja: bool,
    /// Lleva su nombre arriba.
    pub titulo: bool,
}

pub const TITULO: f32 = 17.0;
/// Por debajo de esto no se distingue nada, y serían cientos de miles.
const MINIMO: f32 = 14.0;
const TOPE: usize = 12_000;

/// Las carpetas van antes que lo que tienen dentro: así se pintan debajo.
pub fn cuadros(a: &Arbol, raiz: u32, caja: Caja) -> Vec<Cuadro> {
    let mut v = Vec::new();
    // Por anchura: si se llega al tope, lo que falta es lo más hondo.
    let mut porver = std::collections::VecDeque::from([(raiz, caja, 0u8)]);
    while let Some((n, c, hondo)) = porver.pop_front() {
        let hoja = a.hijos(n).is_empty() || a.bytes(n) == 0 || c.w < 6.0 || c.h < 6.0 || hondo > 40 || v.len() > TOPE;
        // Una carpeta que solo tiene otra dentro no necesita dos títulos.
        let sola = a.padre(n).is_some_and(|p| p != raiz && a.hijos(p).iter().take(2).filter(|h| a.bytes(**h) > 0).count() == 1);
        let titulo = !hoja && n != raiz && !sola && c.w > 56.0 && c.h > 42.0;
        v.push(Cuadro { n, caja: c, hoja, titulo });
        if hoja {
            continue;
        }
        let m = if n == raiz { 0.0 } else { 1.0 };
        let arriba = if titulo { TITULO } else { m };
        let dentro = Caja { x: c.x + m, y: c.y + arriba, w: c.w - 2.0 * m, h: c.h - arriba - m };
        let mut hijos = Vec::new();
        repartir(a, n, dentro, &mut hijos);
        porver.extend(hijos.into_iter().map(|(h, c)| (h, c, hondo + 1)));
    }
    v
}

/// Reparte el sitio entre los hijos, que ya vienen de mayor a menor.
fn repartir(a: &Arbol, n: u32, mut queda: Caja, sale: &mut Vec<(u32, Caja)>) {
    // El total es el de la carpeta: lo que gasta ella misma queda sin pintar.
    let total = a.bytes(n) as f64;
    if queda.w <= 0.0 || queda.h <= 0.0 || total <= 0.0 {
        return;
    }
    let por_byte = f64::from(queda.w * queda.h) / total;
    let hijos: Vec<(u32, f32)> = a.hijos(n).iter().map(|&h| (h, (a.bytes(h) as f64 * por_byte) as f32)).take_while(|x| x.1 >= MINIMO).collect();
    let mut i = 0;
    while i < hijos.len() && queda.w > 1.0 && queda.h > 1.0 {
        let lado = queda.w.min(queda.h);
        // Se van metiendo en la fila mientras el peor de ella mejore.
        let (mut suma, mut peor, mut j) = (0.0f32, f32::INFINITY, i);
        while j < hijos.len() {
            let s = suma + hijos[j].1;
            let (mayor, menor) = (hijos[i].1, hijos[j].1);
            let p = (lado * lado * mayor / (s * s)).max(s * s / (lado * lado * menor));
            if p > peor {
                break;
            }
            (suma, peor, j) = (s, p, j + 1);
        }
        let ancha = queda.w >= queda.h;
        let grueso = (suma / lado).min(queda.w.max(queda.h));
        let mut en = 0.0;
        for &(h, area) in &hijos[i..j] {
            let largo = lado * area / suma;
            sale.push((h, if ancha { Caja { x: queda.x, y: queda.y + en, w: grueso, h: largo } } else { Caja { x: queda.x + en, y: queda.y, w: largo, h: grueso } }));
            en += largo;
        }
        if ancha {
            (queda.x, queda.w) = (queda.x + grueso, queda.w - grueso);
        } else {
            (queda.y, queda.h) = (queda.y + grueso, queda.h - grueso);
        }
        i = j;
    }
}

/// Lo que hay en un punto: lo más hondo.
pub fn en(v: &[Cuadro], x: f32, y: f32) -> Option<&Cuadro> {
    v.iter().rev().find(|q| (q.caja.x..q.caja.x + q.caja.w).contains(&x) && (q.caja.y..q.caja.y + q.caja.h).contains(&y))
}

#[cfg(test)]
mod tests {
    use super::super::{Entrada, CARPETA};
    use super::*;

    fn arbol(bytes: &[u64]) -> Arbol {
        let mut v = vec![Entrada { marcas: CARPETA, ..Default::default() }, Entrada { nombre: "c".into(), marcas: CARPETA, ..Default::default() }];
        v.extend(bytes.iter().enumerate().map(|(i, b)| Entrada { padre: (i % 2) as u32, nombre: format!("{i}"), bytes: *b, ..Default::default() }));
        Arbol::montar("/".into(), v)
    }

    #[test]
    fn cada_uno_ocupa_lo_suyo_sin_salirse_ni_pisarse() {
        let a = arbol(&[600, 600, 400, 300, 200, 200, 100, 100, 50, 7, 3, 0]);
        let v = cuadros(&a, 0, Caja { x: 10.0, y: 20.0, w: 900.0, h: 300.0 });
        let hojas: Vec<_> = v.iter().filter(|q| q.hoja).collect();
        assert!(hojas.len() >= 9);
        for q in &hojas {
            let c = q.caja;
            assert!(c.x >= 9.9 && c.y >= 19.9 && c.x + c.w <= 910.1 && c.y + c.h <= 320.1, "{q:?}");
        }
        for (i, p) in hojas.iter().enumerate() {
            for q in &hojas[i + 1..] {
                let (p, q) = (p.caja, q.caja);
                let w = (p.x + p.w).min(q.x + q.w) - p.x.max(q.x);
                let h = (p.y + p.h).min(q.y + q.h) - p.y.max(q.y);
                assert!(w < 0.1 || h < 0.1, "{p:?} pisa a {q:?}");
            }
        }
        // El de 600 suelto, la proporción que le toca.
        let c = v.iter().find(|q| q.n == 2).unwrap().caja;
        assert!((c.w * c.h / 270_000.0 - 600.0 / a.bytes(0) as f32).abs() < 0.01, "{c:?}");
        assert!(c.w / c.h < 3.0 && c.h / c.w < 3.0, "{c:?}");
        assert_eq!(en(&v, c.x + 5.0, c.y + 5.0).unwrap().n, 2);
        assert!(en(&v, 0.0, 0.0).is_none());
    }

    #[test]
    fn con_muchisimos_o_con_nada_no_se_atasca() {
        let a = arbol(&vec![1000; 200_000]);
        let t = std::time::Instant::now();
        let v = cuadros(&a, 0, Caja { x: 0.0, y: 0.0, w: 2000.0, h: 1000.0 });
        assert!(v.len() < 200_000 && t.elapsed().as_secs() < 5, "{} {:?}", v.len(), t.elapsed());
        assert_eq!(cuadros(&arbol(&[0, 0]), 0, Caja { x: 0.0, y: 0.0, w: 100.0, h: 100.0 }).len(), 1);
        assert_eq!(cuadros(&a, 0, Caja { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }).len(), 1);
    }
}
