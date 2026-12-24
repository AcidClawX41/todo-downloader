//! Un tope de velocidad, compartido por todo lo que pase por él.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use tokio::time::Instant;

/// El de la cola de descargas.
pub static COLA: Limite = Limite::nuevo();

pub struct Limite {
    /// KiB/s. 0 = sin tope.
    kbps: AtomicU32,
    /// Hasta cuándo está gastado lo que ya ha pasado.
    hasta: Mutex<Option<Instant>>,
}

impl Limite {
    pub const fn nuevo() -> Self {
        Self { kbps: AtomicU32::new(0), hasta: Mutex::new(None) }
    }

    /// Lo que le toca a un programa aparte, que se limita él solo y no se entera
    /// de los demás: un reparto a partes iguales. `None` = sin tope.
    pub fn parte(&self, entre: usize) -> Option<u32> {
        let tope = self.kbps.load(Ordering::Relaxed);
        (tope > 0).then(|| (tope / entre.max(1) as u32).max(1))
    }

    pub fn poner(&self, kbps: u32) {
        // Lo que se deba del tope anterior no cuenta: con uno muy bajo serían
        // muchos segundos parado.
        if self.kbps.swap(kbps, Ordering::Relaxed) != kbps {
            if let Ok(mut h) = self.hasta.lock() {
                *h = None;
            }
        }
    }

    /// Apunta que han pasado `n` bytes y dice cuándo se puede seguir.
    pub fn cobrar(&self, n: usize) -> Instant {
        let ahora = Instant::now();
        let tope = self.kbps.load(Ordering::Relaxed);
        if tope == 0 {
            return ahora;
        }
        let Ok(mut h) = self.hasta.lock() else { return ahora };
        // Lo no gastado se pierde: guardarlo daría un golpe al volver de un
        // rato parado.
        let desde = h.unwrap_or(ahora).max(ahora);
        let fin = desde + Duration::from_secs_f64(n as f64 / (f64::from(tope) * 1024.0));
        *h = Some(fin);
        fin
    }

    /// Lo mismo, esperando. Con un tope bajo son muchos segundos, y entre medias
    /// se puede pulsar Pausa o quitar el tope: entonces no se espera más.
    pub async fn pasar(&self, n: usize, cancel: &AtomicBool) {
        let fin = self.cobrar(n);
        let tope = self.kbps.load(Ordering::Relaxed);
        while Instant::now() < fin && !cancel.load(Ordering::Relaxed) && self.kbps.load(Ordering::Relaxed) == tope {
            tokio::time::sleep_until(fin.min(Instant::now() + Duration::from_millis(150))).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// 64 KiB a 1 KiB/s es un minuto sin hacer caso.
    #[tokio::test]
    async fn la_pausa_y_el_cambio_de_tope_se_notan_enseguida() {
        let (l, pausa) = (Arc::new(Limite::nuevo()), Arc::new(AtomicBool::new(false)));
        for que in ["pausa", "sin tope"] {
            pausa.store(false, Ordering::Relaxed);
            l.poner(0);
            l.poner(1);
            let (l2, p2) = (l.clone(), pausa.clone());
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(400)).await;
                if que == "pausa" { p2.store(true, Ordering::Relaxed) } else { l2.poner(0) }
            });
            let t = Instant::now();
            l.pasar(64 << 10, &pausa).await;
            let s = t.elapsed().as_secs_f64();
            assert!((0.35..3.0).contains(&s), "{que}: {s}");
        }
    }

    #[tokio::test]
    async fn entre_todos_no_pasan_del_tope() {
        let l = Arc::new(Limite::nuevo());
        l.poner(1000);
        let t = Instant::now();
        let mut v = tokio::task::JoinSet::new();
        for _ in 0..4 {
            let l = l.clone();
            v.spawn(async move {
                for _ in 0..8 {
                    tokio::time::sleep_until(l.cobrar(16 << 10)).await;
                }
            });
        }
        while v.join_next().await.is_some() {}
        // 512 KiB a 1000 KiB/s.
        let s = t.elapsed().as_secs_f64();
        assert!((0.45..0.9).contains(&s), "{s}");
        // Muchas a la vez con un tope bajo: la cuenta no se perdona...
        l.poner(100);
        let t = Instant::now();
        let fin = (0..40).map(|_| l.cobrar(64 << 10)).max().unwrap();
        assert!((25.0..26.0).contains(&(fin - t).as_secs_f64()));
        // ...salvo que se cambie el tope.
        l.poner(200);
        assert!(l.cobrar(20 << 10) - t < Duration::from_secs(1));
        assert_eq!((l.parte(3), l.parte(0)), (Some(66), Some(200)));
        l.poner(0);
        assert!(l.cobrar(1 << 30) <= Instant::now());
    }
}
