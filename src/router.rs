//! Pedir al router que abra un puerto (UPnP IGD), y saber qué ha contestado.
//!
//! Antes lo hacía `librqbit-upnp`, que solo entiende un tipo de conexión
//! (WANIPConnection:1): los routers con PPPoE y los de la segunda versión no
//! abrían nada, y nadie se enteraba.
//!
//! Lo abierto caduca solo: si el programa se cierra de golpe, el router lo
//! cierra. Al terminar bien se cierra en el momento.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::{Client, Url};
use tokio::net::UdpSocket;

const GRUPO: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900);
/// Lo que se le pide que dure, y cada cuánto se renueva.
const DURA: u32 = 1200;
const RENOVAR: Duration = Duration::from_secs(500);
const OTRA_VEZ: Duration = Duration::from_secs(120);
/// Lo que se busca: el router entero y, por si solo contesta a eso, su conexión.
const BUSCAR: [&str; 5] = [
    "urn:schemas-upnp-org:device:InternetGatewayDevice:1",
    "urn:schemas-upnp-org:device:InternetGatewayDevice:2",
    "urn:schemas-upnp-org:service:WANIPConnection:1",
    "urn:schemas-upnp-org:service:WANPPPConnection:1",
    "upnp:rootdevice",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Via {
    Tcp,
    Udp,
}

impl Via {
    fn nombre(self) -> &'static str {
        match self {
            Self::Tcp => "TCP",
            Self::Udp => "UDP",
        }
    }
}

/// En qué ha quedado, para enseñarlo.
#[derive(Clone, PartialEq, Debug, Default)]
pub enum Estado {
    #[default]
    Preguntando,
    /// Abierto, y si la dirección que tiene el router es de verdad la de
    /// Internet. Si no, hay otro router delante (el del proveedor, casi
    /// siempre) y desde fuera no se llega.
    Abierto { directo: bool },
    /// No ha contestado ningún router.
    Nadie,
    /// Ese puerto ya lo tiene otro equipo de la casa.
    Ocupado,
    /// Ha dicho que no, con su número de error.
    No(u32),
}

/// Mientras exista, el puerto se mantiene abierto; al soltarlo, se cierra.
pub struct Puerto {
    estado: Arc<Mutex<Estado>>,
    tarea: tokio::task::AbortHandle,
}

impl Puerto {
    /// Hay que llamarlo desde dentro del runtime.
    pub fn abrir(puerto: u16, vias: &'static [Via]) -> Self {
        Self::con(puerto, vias, None)
    }

    /// `solo`: a quién preguntar, en vez de a toda la red. Para las pruebas.
    fn con(puerto: u16, vias: &'static [Via], solo: Option<SocketAddrV4>) -> Self {
        let estado = Arc::new(Mutex::new(Estado::default()));
        let tarea = tokio::spawn(mantener(puerto, vias, solo, estado.clone())).abort_handle();
        Self { estado, tarea }
    }

    pub fn estado(&self) -> Estado {
        self.estado.lock().map(|e| e.clone()).unwrap_or_default()
    }
}

impl Drop for Puerto {
    fn drop(&mut self) {
        self.tarea.abort();
    }
}

async fn mantener(puerto: u16, vias: &'static [Via], solo: Option<SocketAddrV4>, estado: Arc<Mutex<Estado>>) {
    // Directo: el router está en casa, y por un proxy no se llega a él.
    let Ok(web) = Client::builder().no_proxy().timeout(Duration::from_secs(6)).redirect(reqwest::redirect::Policy::none()).build() else { return };
    let mut abierto = Cerrar(Vec::new());
    loop {
        let r = intentar(&web, puerto, vias, solo, &mut abierto).await;
        let bien = matches!(r, Estado::Abierto { .. });
        if let Ok(mut e) = estado.lock() {
            *e = r;
        }
        tokio::time::sleep(if bien { RENOVAR } else { OTRA_VEZ }).await;
    }
}

/// Lo que se ha abierto. Al cortar la tarea se cierra, si todavía hay con qué.
struct Cerrar(Vec<(Client, Conexion, u16, Via)>);

impl Drop for Cerrar {
    fn drop(&mut self) {
        let v = std::mem::take(&mut self.0);
        if let (Ok(rt), false) = (tokio::runtime::Handle::try_current(), v.is_empty()) {
            rt.spawn(async move {
                for (web, c, puerto, via) in v {
                    let _ = c.pedir(&web, "DeletePortMapping", &quien(puerto, via)).await;
                }
            });
        }
    }
}

fn quien(puerto: u16, via: Via) -> String {
    format!("<NewRemoteHost></NewRemoteHost><NewExternalPort>{puerto}</NewExternalPort><NewProtocol>{}</NewProtocol>", via.nombre())
}

async fn intentar(web: &Client, puerto: u16, vias: &[Via], solo: Option<SocketAddrV4>, abierto: &mut Cerrar) -> Estado {
    let mut peor = Estado::Nadie;
    for (c, fuera) in conexiones(web, solo).await {
        let mut fallo = None;
        for via in vias {
            match c.abrir(web, puerto, *via).await {
                Ok(()) => {
                    if !abierto.0.iter().any(|(_, x, p, v)| (x, *p, *v) == (&c, puerto, *via)) {
                        abierto.0.push((web.clone(), c.clone(), puerto, *via));
                    }
                }
                Err(e) => fallo = fallo.or(Some(e)),
            }
        }
        match fallo {
            None => return Estado::Abierto { directo: fuera.is_none_or(de_internet) },
            Some(718) => peor = Estado::Ocupado,
            Some(n) if peor == Estado::Nadie => peor = Estado::No(n),
            Some(_) => {}
        }
    }
    peor
}

/// ¿Es una dirección a la que se llega desde fuera? Las 100.64.x son las que
/// reparte el proveedor cuando varios clientes comparten una.
fn de_internet(i: Ipv4Addr) -> bool {
    let cgnat = i.octets()[0] == 100 && (64..128).contains(&i.octets()[1]);
    !(i.is_private() || i.is_loopback() || i.is_link_local() || i.is_unspecified() || cgnat)
}

/// La conexión a Internet de un router: a dónde y cómo se le pide.
#[derive(Clone, PartialEq, Debug)]
struct Conexion {
    url: Url,
    tipo: String,
    /// Nuestra dirección en la red de ese router.
    yo: Ipv4Addr,
}

impl Conexion {
    async fn abrir(&self, web: &Client, puerto: u16, via: Via) -> Result<(), u32> {
        let mut dura = DURA;
        loop {
            let args = format!(
                "{}<NewInternalPort>{puerto}</NewInternalPort><NewInternalClient>{}</NewInternalClient><NewEnabled>1</NewEnabled>\
                 <NewPortMappingDescription>Todo Downloader</NewPortMappingDescription><NewLeaseDuration>{dura}</NewLeaseDuration>",
                quien(puerto, via),
                self.yo
            );
            match self.pedir(web, "AddPortMapping", &args).await {
                Ok(_) => return Ok(()),
                // Hay routers que solo saben abrir para siempre: se cierra al salir.
                Err(725 | 402) if dura != 0 => dura = 0,
                Err(e) => return Err(e),
            }
        }
    }

    /// Una orden al router. El error es el número que da él, o 0 si no contesta.
    async fn pedir(&self, web: &Client, orden: &str, args: &str) -> Result<String, u32> {
        let t = &self.tipo;
        let cuerpo = format!(
            "<?xml version=\"1.0\"?>\r\n<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
             s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{orden} xmlns:u=\"{t}\">{args}</u:{orden}></s:Body></s:Envelope>\r\n"
        );
        let r = web
            .post(self.url.clone())
            .header("Content-Type", "text/xml; charset=\"utf-8\"")
            .header("SOAPAction", format!("\"{t}#{orden}\""))
            .body(cuerpo)
            .send()
            .await
            .map_err(|_| 0u32)?;
        let bien = r.status().is_success();
        let estado = u32::from(r.status().as_u16());
        let x = leer(r).await.ok_or(0u32)?;
        if bien {
            Ok(x)
        } else {
            Err(entre(&x, "errorCode").and_then(|n| n.trim().parse().ok()).unwrap_or(estado))
        }
    }
}

/// Un router no manda más que unos pocos KB; lo que pase de ahí no lo es.
async fn leer(mut r: reqwest::Response) -> Option<String> {
    let mut v = Vec::new();
    while let Some(b) = r.chunk().await.ok()? {
        v.extend_from_slice(&b);
        if v.len() > 512 * 1024 {
            return None;
        }
    }
    Some(String::from_utf8_lossy(&v).into_owned())
}

/// Las conexiones a Internet de los routers que contestan, con la dirección de
/// fuera de cada una. Delante, las que están conectadas: muchos routers
/// enseñan dos, y solo una vale.
async fn conexiones(web: &Client, solo: Option<SocketAddrV4>) -> Vec<(Conexion, Option<Ipv4Addr>)> {
    let mut v = Vec::new();
    for (yo, donde) in buscar(solo).await {
        let Ok(r) = web.get(donde.clone()).send().await else { continue };
        let Some(x) = leer(r).await else { continue };
        for (tipo, url) in servicios(&x, &donde) {
            let c = Conexion { url, tipo, yo };
            if v.iter().any(|(o, _)| *o == c) {
                continue;
            }
            let fuera = c.pedir(web, "GetExternalIPAddress", "").await.ok();
            let fuera = fuera.and_then(|x| entre(&x, "NewExternalIPAddress")?.trim().parse::<Ipv4Addr>().ok()).filter(|i| !i.is_unspecified());
            v.push((c, fuera));
        }
    }
    v.sort_by_key(|(_, f)| f.is_none());
    v
}

/// Pregunta por todas las redes a la vez: con una VPN o una máquina virtual, la
/// que elegiría el sistema puede no ser la del router.
async fn buscar(solo: Option<SocketAddrV4>) -> Vec<(Ipv4Addr, Url)> {
    use network_interface::{NetworkInterface, NetworkInterfaceConfig};
    let mias: Vec<Ipv4Addr> = if solo.is_some() {
        vec![Ipv4Addr::LOCALHOST]
    } else {
        let v = NetworkInterface::show().unwrap_or_default().into_iter().flat_map(|i| i.addr);
        v.filter_map(|a| if let IpAddr::V4(i) = a.ip() { Some(i) } else { None }).filter(|i| !i.is_loopback() && !i.is_link_local() && !i.is_unspecified()).collect()
    };
    let destino = solo.unwrap_or(GRUPO);
    let espera = if solo.is_some() { Duration::from_millis(400) } else { Duration::from_secs(4) };
    let mut preguntas: tokio::task::JoinSet<_> = mias.into_iter().map(|yo| preguntar(yo, destino, espera)).collect();
    let (mut v, mut vistos) = (Vec::new(), HashSet::new());
    while let Some(r) = preguntas.join_next().await {
        v.extend(r.unwrap_or_default().into_iter().filter(|(_, u): &(_, Url)| vistos.insert(u.clone())));
    }
    v
}

async fn preguntar(yo: Ipv4Addr, destino: SocketAddrV4, espera: Duration) -> Vec<(Ipv4Addr, Url)> {
    let mut v = Vec::new();
    let Ok(s) = UdpSocket::bind((yo, 0)).await else { return v };
    let _ = s.set_multicast_ttl_v4(2);
    for st in BUSCAR {
        let q = format!("M-SEARCH * HTTP/1.1\r\nHOST: {GRUPO}\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {st}\r\n\r\n");
        let _ = s.send_to(q.as_bytes(), destino).await;
    }
    let fin = tokio::time::Instant::now() + espera;
    let mut b = [0u8; 2048];
    while v.len() < 32 {
        match tokio::time::timeout_at(fin, s.recv_from(&mut b)).await {
            Ok(Ok((n, de))) => v.extend(sitio(&b[..n], de).map(|u| (yo, u))),
            // En Windows, que alguien no escuche llega como un error suelto.
            Ok(Err(_)) => tokio::time::sleep(Duration::from_millis(20)).await,
            Err(_) => break,
        }
    }
    v
}

/// Dónde dice el router que está su descripción. Solo vale si es él mismo: si
/// no, cualquiera de la red podría mandarnos a pedir cosas a otro sitio.
fn sitio(b: &[u8], de: SocketAddr) -> Option<Url> {
    let t = String::from_utf8_lossy(b);
    if !t.starts_with("HTTP/1.1 200") && !t.starts_with("HTTP/1.0 200") {
        return None;
    }
    let l = t.lines().filter_map(|l| l.split_once(':')).find(|(c, _)| c.trim().eq_ignore_ascii_case("location"))?;
    let u = Url::parse(l.1.trim()).ok()?;
    (u.scheme() == "http" && u.host_str()?.parse::<IpAddr>().ok()? == de.ip()).then_some(u)
}

/// Los servicios que abren puertos, con la dirección a la que pedírselo.
fn servicios(x: &str, donde: &Url) -> Vec<(String, Url)> {
    let base = entre(x, "URLBase").and_then(|b| Url::parse(b.trim()).ok()).filter(|b| b.host() == donde.host()).unwrap_or_else(|| donde.clone());
    x.split("<service>")
        .skip(1)
        .filter_map(|s| {
            let s = s.split("</service>").next()?;
            let tipo = entre(s, "serviceType")?.trim();
            let vale = tipo.contains(":service:WANIPConnection:") || tipo.contains(":service:WANPPPConnection:");
            // Va tal cual dentro de lo que se le manda.
            let limpio = tipo.chars().all(|c| c.is_ascii_alphanumeric() || ":-._".contains(c));
            let u = base.join(entre(s, "controlURL")?.trim()).ok()?;
            (vale && limpio && u.host() == donde.host()).then(|| (tipo.to_string(), u))
        })
        .collect()
}

/// Lo que hay entre `<etiqueta>` y `</etiqueta>`, lleve o no espacio de nombres.
fn entre<'a>(x: &'a str, etiqueta: &str) -> Option<&'a str> {
    let mut resto = x;
    loop {
        let i = resto.find('<')?;
        let f = i + resto[i..].find('>')?;
        let dentro = &resto[i + 1..f];
        let nombre = dentro.split_whitespace().next().unwrap_or("");
        let despues = &resto[f + 1..];
        if nombre.rsplit(':').next() == Some(etiqueta) && !nombre.starts_with('/') {
            return Some(&despues[..despues.find("</")?]);
        }
        resto = despues;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const IP2: &str = "urn:schemas-upnp-org:service:WANIPConnection:2";
    const PPP: &str = "urn:schemas-upnp-org:service:WANPPPConnection:1";

    /// Un router de mentira: `servicios` es (tipo, dirección de fuera). Con
    /// `error`, el que da la primera vez que se le pide abrir.
    async fn router(servicios: &'static [(&'static str, &'static str)], error: u32) -> (SocketAddrV4, Arc<Mutex<Vec<String>>>) {
        let web = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let (aqui, SocketAddr::V4(ssdp)) = (web.local_addr().unwrap(), udp.local_addr().unwrap()) else { unreachable!() };
        tokio::spawn(async move {
            let mut b = [0u8; 2048];
            while let Ok((n, de)) = udp.recv_from(&mut b).await {
                assert!(b[..n].starts_with(b"M-SEARCH"));
                // Uno de fuera que se cuela: no hay que hacerle caso.
                let _ = udp.send_to(b"HTTP/1.1 200 OK\r\nLOCATION: http://192.0.2.1/x\r\n\r\n", de).await;
                let _ = udp.send_to(format!("HTTP/1.1 200 OK\r\nLocation: http://{aqui}/d.xml\r\n\r\n").as_bytes(), de).await;
            }
        });
        let pedido = Arc::new(Mutex::new(Vec::new()));
        let (p, fallos) = (pedido.clone(), Arc::new(AtomicU32::new(error)));
        tokio::spawn(async move {
            while let Ok((mut s, _)) = web.accept().await {
                let (p, fallos) = (p.clone(), fallos.clone());
                tokio::spawn(async move {
                    let mut t = String::new();
                    let mut b = [0u8; 4096];
                    while !(t.starts_with("GET") && t.contains("\r\n\r\n") || t.contains("</s:Envelope>")) {
                        let n = s.read(&mut b).await.unwrap();
                        if n == 0 {
                            return;
                        }
                        t += &String::from_utf8_lossy(&b[..n]);
                    }
                    let i = t.split("/ctl").nth(1).and_then(|x| x[..1].parse::<usize>().ok()).unwrap_or(0);
                    let (que, r) = if t.starts_with("GET") {
                        let mut x = "<root><device><serviceList><service><serviceType>urn:x:service:Otro:1</serviceType><controlURL>/ctl9</controlURL></service>".to_string();
                        for (n, (tipo, _)) in servicios.iter().enumerate() {
                            x += &format!("<service>\n<serviceType>{tipo}</serviceType><controlURL> /ctl{n} </controlURL></service>");
                        }
                        ("200 OK", x + "</serviceList></device></root>")
                    } else if t.contains("#GetExternalIPAddress") {
                        ("200 OK", format!("<s:Body><u:R xmlns:u=\"x\"><NewExternalIPAddress>{}</NewExternalIPAddress></u:R></s:Body>", servicios[i].1))
                    } else {
                        assert!(t.contains(&format!("\"{}#", servicios[i].0)) && t.contains(&format!("xmlns:u=\"{}\"", servicios[i].0)), "{t}");
                        let v = |e| entre(&t, e).unwrap_or("").to_string();
                        let orden = if t.contains("#AddPortMapping") { "abre" } else { "cierra" };
                        let e = if orden == "abre" { fallos.load(Ordering::Relaxed) } else { 0 };
                        p.lock().unwrap().push(format!("{i} {orden} {} {} {} {}", v("NewProtocol"), v("NewExternalPort"), v("NewInternalClient"), v("NewLeaseDuration")).trim_end().to_string());
                        if e == 725 {
                            fallos.store(0, Ordering::Relaxed);
                        }
                        if e > 0 {
                            ("500 Internal Server Error", format!("<s:Fault><detail><UPnPError><errorCode>{e}</errorCode></UPnPError></detail></s:Fault>"))
                        } else {
                            ("200 OK", "<ok/>".into())
                        }
                    };
                    let _ = s.write_all(format!("HTTP/1.1 {que}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{r}", r.len()).as_bytes()).await;
                });
            }
        });
        (ssdp, pedido)
    }

    async fn queda(p: &Puerto) -> Estado {
        for _ in 0..100 {
            if p.estado() != Estado::Preguntando {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        p.estado()
    }

    #[tokio::test]
    async fn abre_por_la_conexion_que_esta_en_marcha_y_cierra_al_acabar() {
        // El primero está ahí, pero la línea va por PPPoE.
        let (a, pedido) = router(&[(IP2, "0.0.0.0"), (PPP, "203.0.113.7")], 0).await;
        let p = Puerto::con(51413, &[Via::Tcp, Via::Udp], Some(a));
        assert_eq!(queda(&p).await, Estado::Abierto { directo: true });
        assert_eq!(*pedido.lock().unwrap(), ["1 abre TCP 51413 127.0.0.1 1200", "1 abre UDP 51413 127.0.0.1 1200"]);
        drop(p);
        for _ in 0..40 {
            if pedido.lock().unwrap().len() == 4 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(pedido.lock().unwrap()[2..], ["1 cierra TCP 51413", "1 cierra UDP 51413"]);
    }

    #[tokio::test]
    async fn el_que_solo_abre_para_siempre_tambien_vale() {
        let (a, pedido) = router(&[(IP2, "100.70.1.2")], 725).await;
        let p = Puerto::con(4662, &[Via::Tcp], Some(a));
        // Y detrás de la dirección compartida del proveedor no se llega.
        assert_eq!(queda(&p).await, Estado::Abierto { directo: false });
        assert_eq!(*pedido.lock().unwrap(), ["0 abre TCP 4662 127.0.0.1 1200", "0 abre TCP 4662 127.0.0.1 0"]);
    }

    #[tokio::test]
    async fn lo_que_no_se_puede_se_dice() {
        for (error, sale) in [(718, Estado::Ocupado), (606, Estado::No(606))] {
            let (a, _) = router(&[(PPP, "203.0.113.7")], error).await;
            assert_eq!(queda(&Puerto::con(4662, &[Via::Tcp], Some(a))).await, sale);
        }
        let mudo = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let SocketAddr::V4(a) = mudo.local_addr().unwrap() else { unreachable!() };
        assert_eq!(queda(&Puerto::con(4662, &[Via::Tcp], Some(a))).await, Estado::Nadie);
    }

    #[test]
    fn solo_se_hace_caso_al_router_que_contesta() {
        let de = |s: &str| sitio(format!("HTTP/1.1 200 OK\r\nLOCATION: {s}\r\n\r\n").as_bytes(), "192.168.1.1:1900".parse().unwrap());
        assert!(de("http://192.168.1.1:5000/d.xml").is_some());
        assert!(de("http://192.168.1.2/d.xml").is_none() && de("https://192.168.1.1/").is_none() && de("http://ejemplo.com/").is_none());
        let u = Url::parse("http://192.168.1.1/d.xml").unwrap();
        let s = |c: &str| servicios(&format!("<service><serviceType>{IP2}</serviceType><controlURL>{c}</controlURL></service>"), &u);
        assert!(s("http://10.0.0.1/c").is_empty() && s("/c")[0].1.as_str() == "http://192.168.1.1/c");
    }

    /// Con el router de verdad de esta red: `cargo test router_de_verdad -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "necesita un router"]
    async fn router_de_verdad() {
        let p = Puerto::abrir(51499, &[Via::Tcp, Via::Udp]);
        println!("{:?}", tokio::time::timeout(Duration::from_secs(20), async { loop { match p.estado() { Estado::Preguntando => tokio::time::sleep(Duration::from_millis(200)).await, e => break e } } }).await);
        tokio::time::sleep(Duration::from_secs(3)).await;
        drop(p);
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}
