//! MEGA sin cupo, de principio a fin, contra un MEGA de mentira y local: el
//! cifrado es el de verdad, así que si la descarga se reanudara mal el
//! resumen final no cuadraría.

use super::*;
use aes::cipher::{BlockEncrypt, KeyInit};
use mega::crypto::{base64url_encode, CtrCipher, FileKey, MacHasher};
use std::io::{Read, Write};

/// Un enlace público con su contenido cifrado y sus atributos.
fn cifrar(claro: &[u8], nombre: &str) -> (String, Vec<u8>, String) {
    let mut k = FileKey { aes_key: [7; 16], iv: [3; 8], mac: [0; 8] };
    let mut m = MacHasher::new(&k);
    m.update(claro);
    k.mac = m.finalize();
    let mut cifrado = claro.to_vec();
    CtrCipher::new(&k).apply(&mut cifrado, 0);

    let cola: Vec<u8> = k.iv.iter().chain(&k.mac).copied().collect();
    let publica: Vec<u8> = k.aes_key.iter().zip(&cola).map(|(a, b)| a ^ b).chain(cola.iter().copied()).collect();

    let mut at = format!("MEGA{{\"n\":\"{nombre}\"}}").into_bytes();
    at.resize(at.len().next_multiple_of(16), 0);
    let aes = aes::Aes128::new(&k.aes_key.into());
    let mut previo = [0u8; 16];
    for b in at.chunks_mut(16) {
        for (x, p) in b.iter_mut().zip(previo) {
            *x ^= p;
        }
        aes.encrypt_block(b.into());
        previo.copy_from_slice(b);
    }
    (base64url_encode(&publica), cifrado, base64url_encode(&at))
}

/// Contesta como la API y como el almacén. Mientras `sin_cupo`, corta a la
/// mitad la primera descarga y a lo demás responde 509.
fn servir(cifrado: Vec<u8>, at: String, sin_cupo: Arc<AtomicBool>, rangos: Arc<std::sync::Mutex<Vec<usize>>>) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let g = format!("{base}/dl");
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut pide = Vec::new();
            let mut b = [0u8; 4096];
            // La cabecera, y el cuerpo del POST si aún no ha llegado.
            while !(pide.windows(4).any(|w| w == b"\r\n\r\n") && (pide.starts_with(b"GET") || pide.ends_with(b"]"))) {
                let n = s.read(&mut b).unwrap();
                if n == 0 {
                    break;
                }
                pide.extend_from_slice(&b[..n]);
            }
            let pide = String::from_utf8_lossy(&pide).to_lowercase();
            if pide.starts_with("post") {
                let r = serde_json::json!([{ "s": cifrado.len(), "at": at, "g": g }]).to_string();
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{r}", r.len());
                continue;
            }
            let desde = pide.split_once("range: bytes=").and_then(|(_, r)| r.split('-').next()?.parse().ok()).unwrap_or(0);
            rangos.lock().unwrap().push(desde);
            if sin_cupo.load(Ordering::Relaxed) && desde > 0 {
                let _ = write!(s, "HTTP/1.1 509 X\r\nX-MEGA-Time-Left: 7200\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                continue;
            }
            let hasta = if sin_cupo.load(Ordering::Relaxed) { cifrado.len() / 2 } else { cifrado.len() };
            let _ = write!(
                s,
                "HTTP/1.1 {}\r\nContent-Length: {}\r\nContent-Range: bytes {desde}-{}/{}\r\nConnection: close\r\n\r\n",
                if desde > 0 { "206 Partial Content" } else { "200 OK" },
                cifrado.len() - desde,
                cifrado.len() - 1,
                cifrado.len()
            );
            let _ = s.write_all(&cifrado[desde..hasta]);
        }
    });
    base
}

#[test]
fn sin_cupo_espera_sin_ocupar_hueco_y_sigue_donde_iba() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _solo = rt.block_on(mega::CUPO_EN_PRUEBAS.lock());
    mega::olvidar_cupo();
    let claro: Vec<u8> = (0..900_001u32).map(|i| i.wrapping_mul(2654435761).rotate_left(9) as u8).collect();
    let (clave, cifrado, at) = cifrar(&claro, "vídeo.bin");
    let (sin_cupo, rangos) = (Arc::new(AtomicBool::new(true)), Arc::default());
    let base = servir(cifrado, at, sin_cupo.clone(), Arc::clone(&rangos));
    mega::api::API_DE_PRUEBA.set(base).unwrap();

    let dir = std::env::temp_dir().join(format!("td-mega-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let spec = || {
        let mut s = pruebas_reanudar::spec(&format!("https://mega.nz/file/ABC12345#{clave}"), dir.join("vídeo.bin"), 1);
        s.engine = Engine::Mega;
        s.cancel = cancel.clone();
        s
    };
    // Un solo hueco: si la que espera lo retuviera, no pasaría nadie más.
    let sem = Arc::new(Semaphore::new(1));
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let (tx, mut rx) = unbounded_channel();
    let lanzar = || rt.spawn(download_task(client.clone(), spec(), sem.clone(), tx.clone(), None, None, None));
    let mut hasta = |quiero: &dyn Fn(&Status) -> bool| {
        rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(20), async {
                loop {
                    if let Some(Ev::Status(_, s)) = rx.recv().await {
                        if quiero(&s) {
                            return s;
                        }
                        if let Status::Error(e) = s {
                            panic!("{e}");
                        }
                    }
                }
            })
            .await
            .expect("no llegó el estado")
        })
    };

    let t = lanzar();
    let Status::Cupo(h) = hasta(&|s| matches!(s, Status::Cupo(_))) else { unreachable!() };
    assert!((7190..=7200).contains(&(h - mega::ahora())));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(sem.available_permits(), 1);

    // Pausa mientras espera: para enseguida y no pide nada.
    let pedidas = rangos.lock().unwrap().len();
    cancel.store(true, Ordering::Relaxed);
    hasta(&|s| *s == Status::Paused);
    rt.block_on(t).unwrap();

    // Continuar: sigue esperando sin preguntar otra vez a MEGA.
    cancel.store(false, Ordering::Relaxed);
    let t = lanzar();
    hasta(&|s| matches!(s, Status::Cupo(_)));
    assert_eq!(rangos.lock().unwrap().len(), pedidas);

    // Hay cupo otra vez y el usuario pulsa «Reintentar ya».
    sin_cupo.store(false, Ordering::Relaxed);
    mega::olvidar_cupo();
    hasta(&|s| *s == Status::Done);
    rt.block_on(t).unwrap();
    assert!(std::fs::read(dir.join("vídeo.bin")).unwrap() == claro);
    assert_eq!(rangos.lock().unwrap().last(), Some(&450_000));
    let _ = std::fs::remove_dir_all(&dir);
}
