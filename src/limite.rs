//! Un tope de velocidad, compartido por todo lo que pase por él.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use tokio::time::Instant;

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

    pub fn poner(&self, kbps: u32) {
        self.kbps.store(kbps, Ordering::Relaxed);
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
        // rato parado. Y lo que se deba de un tope anterior más bajo, a los
        // dos segundos prescribe.
        let desde = h.unwrap_or(ahora).clamp(ahora, ahora + Duration::from_secs(2));
        let fin = desde + Duration::from_secs_f64(n as f64 / (f64::from(tope) * 1024.0));
        *h = Some(fin);
        fin
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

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
        l.poner(0);
        assert!(l.cobrar(1 << 30) <= Instant::now());
    }
}
