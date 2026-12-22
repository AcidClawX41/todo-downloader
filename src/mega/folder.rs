//! Carpetas públicas: enumeración de nodos sin iniciar sesión.
//!
//! Derivado de megalib 0.11.1 `src/public.rs::open_folder`,
//! `parse_public_node` y `decrypt_public_node_key`.
//!
//! El esquema: la clave del enlace de carpeta son 16 bytes (no 32 como en los
//! archivos sueltos). Con ella se descifra, por AES-128-ECB, la clave de cada
//! nodo que devuelve el comando `f`. Cada nodo trae después sus atributos
//! cifrados con su propia clave.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::json;

use super::crypto;
use super::error::{MegaError, Result};
use super::link::MegaFolderLink;

/// Tope de nodos que se aceptan de una respuesta. Una carpeta hostil o rota no
/// debe poder hacer crecer la memoria sin límite.
const MAX_NODES: usize = 100_000;

/// Un elemento de la carpeta, ya descifrado.
#[derive(Debug, Clone)]
pub struct MegaFolderEntry {
    pub handle: String,
    pub parent: Option<String>,
    /// Nombre saneado del propio nodo
    pub name: String,
    pub size: u64,
    pub is_folder: bool,
    /// Clave del nodo. Para archivos son 32 bytes: los que necesita `FileKey`.
    key: Vec<u8>,
}

impl MegaFolderEntry {
    /// Clave del archivo en base64url, en el formato que espera `resolve_file`.
    pub fn key_b64(&self) -> String {
        crypto::base64url_encode(&self.key)
    }
}

/// Sanea un componente de ruta. Se rechaza todo lo que pueda escaparse del
/// directorio de destino: `..`, separadores, rutas absolutas y letras de
/// unidad. Un nombre que venga cifrado desde MEGA no es de fiar.
fn safe_component(name: &str) -> Option<String> {
    let n = name.trim();
    if n.is_empty() || n == "." || n == ".." {
        return None;
    }
    if n.contains('/') || n.contains('\\') || n.contains('\0') {
        return None;
    }
    // "C:" o similar
    if n.len() >= 2 && n.as_bytes()[1] == b':' {
        return None;
    }
    let cleaned: String = n
        .chars()
        .filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
        .filter(|c| !c.is_control())
        .collect();
    let cleaned = cleaned.trim().trim_end_matches('.').to_string();
    if cleaned.is_empty() {
        return None;
    }
    Some(cleaned.chars().take(120).collect())
}

/// Cuánto se considera fresco un listado de carpeta.
const CACHE_TTL: Duration = Duration::from_secs(600);

type Cache = tokio::sync::Mutex<HashMap<String, (Instant, Arc<Vec<MegaFolderEntry>>)>>;

fn cache() -> &'static Cache {
    static C: OnceLock<Cache> = OnceLock::new();
    C.get_or_init(|| tokio::sync::Mutex::new(HashMap::new()))
}

/// Listado de carpeta con caché.
///
/// ESTO NO ES UNA OPTIMIZACIÓN, ES UN REQUISITO. Cada archivo de una carpeta
/// necesita su clave de nodo, que solo viene en el listado. Sin caché, encolar
/// una carpeta de 107 archivos lanzaba 107 peticiones `a:f` idénticas en pocos
/// segundos: MEGA lo corta por límite de ritmo y fallan TODAS las descargas.
/// Con caché es una sola petición para toda la carpeta.
///
/// El candado se mantiene durante la petición a propósito: si diez tareas
/// arrancan a la vez y todas fallan la caché, solo una consulta y las demás
/// esperan a su resultado en vez de repetir la llamada.
pub async fn list_cached(
    client: &reqwest::Client,
    link: &MegaFolderLink,
) -> Result<Arc<Vec<MegaFolderEntry>>> {
    let mut map = cache().lock().await;

    if let Some((when, entries)) = map.get(&link.handle) {
        if when.elapsed() < CACHE_TTL {
            return Ok(entries.clone());
        }
    }

    let fresh = Arc::new(list(client, link).await?);
    map.insert(link.handle.clone(), (Instant::now(), fresh.clone()));

    // Poda perezosa: sin esto, una sesión larga acumularía listados caducados
    map.retain(|_, (when, _)| when.elapsed() < CACHE_TTL);
    Ok(fresh)
}

/// Lista el contenido de una carpeta pública.
///
/// Devuelve los nodos con su nombre ya saneado; el primero es la raíz.
pub async fn list(
    client: &reqwest::Client,
    link: &MegaFolderLink,
) -> Result<Vec<MegaFolderEntry>> {
    let raw = crypto::base64url_decode(&link.key_b64)?;
    if raw.len() != 16 {
        return Err(MegaError::InvalidKey);
    }
    let mut folder_key = [0u8; 16];
    folder_key.copy_from_slice(&raw);

    let resp = super::api::request(
        client,
        json!({ "a": "f", "c": 1, "r": 1 }),
        Some(&link.handle),
    )
    .await?;

    let nodes = resp
        .get("f")
        .and_then(|v| v.as_array())
        .ok_or(MegaError::MalformedResponse("la carpeta no trae nodos"))?;

    if nodes.len() > MAX_NODES {
        return Err(MegaError::MalformedResponse("demasiados nodos"));
    }

    leer(nodes, &folder_key)
}

/// Los elementos que manda MEGA, descifrados con la clave del enlace.
fn leer(nodes: &[serde_json::Value], folder_key: &[u8; 16]) -> Result<Vec<MegaFolderEntry>> {
    // El primer nodo es la raíz: su clave compartida es la del enlace
    let raiz = nodes.first().and_then(|n| n.get("h")).and_then(|v| v.as_str()).unwrap_or("");
    let mut out: Vec<MegaFolderEntry> = Vec::new();

    for (idx, n) in nodes.iter().enumerate() {
        let Some(handle) = n.get("h").and_then(|v| v.as_str()) else { continue };
        let Some(t) = n.get("t").and_then(|v| v.as_i64()) else { continue };
        // t: 0 = archivo, 1 = carpeta, 2 = raíz. Lo demás no nos interesa.
        if t > 2 {
            continue;
        }
        let is_root = idx == 0;

        let a = n.get("a").and_then(|v| v.as_str()).unwrap_or("");
        let nombre = |clave: &[u8]| crypto::decrypt_attributes_with(a, &crypto::node_attr_key(clave)?).ok();
        let mut claves = if is_root {
            vec![folder_key.to_vec()]
        } else {
            claves_del_nodo(n.get("k").and_then(|v| v.as_str()).unwrap_or(""), raiz, folder_key)
        };
        // La buena es la que abre el nombre. Si ninguna, la primera.
        let i = claves.iter().position(|k| nombre(k).is_some()).unwrap_or(0);
        // Sin `k` utilizable se usa la clave de la carpeta, que es lo habitual
        // en carpetas públicas planas.
        let node_key = if claves.is_empty() { folder_key.to_vec() } else { claves.swap_remove(i) };
        let name = nombre(&node_key).unwrap_or_else(|| if is_root { "MEGA".into() } else { handle.to_string() });

        let Some(safe) = safe_component(&name) else {
            // Un nombre que no se puede sanear se descarta: mejor perder un
            // archivo que escribir fuera de la carpeta de destino.
            continue;
        };

        out.push(MegaFolderEntry {
            handle: handle.to_string(),
            parent: n.get("p").and_then(|v| v.as_str()).map(|s| s.to_string()),
            name: safe,
            size: n.get("s").and_then(|v| v.as_u64()).unwrap_or(0),
            is_folder: t != 0,
            key: node_key,
        });
    }

    Ok(out)
}

/// Las claves que puede tener un nodo. `k` tiene la forma `handle:claveBase64`,
/// una por cada carpeta COMPARTIDA que lo contiene, separadas por `/`: si alguien
/// comparte además una subcarpeta, sus archivos traen también la de esa. Solo una
/// se abre con la clave del enlace, y no siempre es la primera: antes se cogía
/// esa, y ni el nombre ni el archivo se podían descifrar.
fn claves_del_nodo(k: &str, raiz: &str, folder_key: &[u8; 16]) -> Vec<Vec<u8>> {
    let mut v: Vec<(&str, &str)> = k.split('/').filter_map(|p| p.split_once(':')).collect();
    v.sort_by_key(|(de, _)| *de != raiz);
    v.into_iter()
        .filter_map(|(_, enc)| crypto::base64url_decode(enc).ok())
        // Las más largas van cifradas para una cuenta concreta.
        .filter(|b| matches!(b.len(), 16 | 32))
        .map(|b| crypto::aes128_ecb_decrypt(&b, folder_key))
        .collect()
}

/// Los archivos que hay dentro de la carpeta `desde` (o en toda la compartida),
/// cada uno con la carpeta en la que va: la enlazada, con su nombre, y dentro
/// las suyas.
///
/// MEGA admite dos cosas con el mismo nombre en el mismo sitio, y un disco no:
/// la segunda va a «carpeta (2)» en vez de pisar a la primera.
pub fn repartir<'a>(entries: &'a [MegaFolderEntry], desde: Option<&str>) -> Vec<(PathBuf, &'a MegaFolderEntry)> {
    // Una respuesta con un ciclo de padres colgaría el bucle sin este tope.
    const MAX_DEPTH: usize = 32;
    // El primero es la raíz.
    let Some(raiz) = desde.or_else(|| entries.first().map(|e| e.handle.as_str())) else { return Vec::new() };
    let de: HashMap<&str, &MegaFolderEntry> = entries.iter().map(|e| (e.handle.as_str(), e)).collect();
    let mut usadas = std::collections::HashSet::new();
    let mut v = Vec::new();
    for e in entries.iter().filter(|e| !e.is_folder && e.size > 0) {
        let mut partes = Vec::new();
        let mut cur = e.parent.as_deref();
        let dentro = loop {
            let Some(p) = cur.and_then(|h| de.get(h)).filter(|_| partes.len() < MAX_DEPTH) else { break false };
            partes.push(p.name.as_str());
            if p.handle == raiz {
                break true;
            }
            cur = p.parent.as_deref();
        };
        // De toda la compartida no se deja nada fuera, aunque venga descolgado.
        if !dentro && desde.is_some() {
            continue;
        }
        let ultima = if partes.is_empty() { "MEGA".to_string() } else { partes.remove(0).to_string() };
        let encima: PathBuf = partes.iter().rev().collect();
        let carpeta = (1..)
            .map(|n| encima.join(if n == 1 { ultima.clone() } else { format!("{ultima} ({n})") }))
            // Sin mayúsculas: para Windows y macOS son el mismo.
            .find(|c| usadas.insert(c.join(&e.name).to_string_lossy().to_lowercase()))
            .unwrap_or_default();
        v.push((carpeta, e));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cifra(clave: &[u8; 16], datos: &[u8], encadenado: bool) -> String {
        use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
        let c = aes::Aes128::new(GenericArray::from_slice(clave));
        let (mut antes, mut v) = ([0u8; 16], Vec::new());
        for b in datos.chunks(16) {
            let mut x = [0u8; 16];
            x[..b.len()].copy_from_slice(b);
            if encadenado {
                x.iter_mut().zip(antes).for_each(|(x, a)| *x ^= a);
            }
            let mut g = GenericArray::from(x);
            c.encrypt_block(&mut g);
            antes = g.into();
            v.extend_from_slice(&g);
        }
        crypto::base64url_encode(&v)
    }

    #[test]
    fn de_varias_claves_se_coge_la_que_abre() {
        let enlace = [7u8; 16];
        let clave: Vec<u8> = (0..32).collect();
        let nombre = cifra(&crypto::node_attr_key(&clave).unwrap(), br#"MEGA{"n":"foto.jpg"}"#, true);
        let (buena, mala) = (cifra(&enlace, &clave, false), cifra(&[9; 16], &clave, false));
        // Una clave para una cuenta, que es mucho más larga, no cuenta.
        let ajena = crypto::base64url_encode(&[1; 200]);
        for k in [
            format!("RAIZ:{buena}"),
            format!("OTRA:{mala}/RAIZ:{buena}"),
            format!("RAIZ:{buena}/OTRA:{mala}"),
            // La de la raíz, con un nombre que no es el del primer elemento.
            format!("OTRA:{mala}/uno:{ajena}/DISTINTA:{buena}"),
        ] {
            let nodos = json!([{"h": "RAIZ", "t": 1, "a": ""}, {"h": "F", "p": "RAIZ", "t": 0, "s": 5, "a": nombre, "k": k}]);
            let v = leer(nodos.as_array().unwrap(), &enlace).unwrap();
            assert_eq!((v[1].name.as_str(), v[1].key.as_slice()), ("foto.jpg", clave.as_slice()), "{k}");
        }
    }

    #[test]
    fn safe_component_bloquea_travesias() {
        assert_eq!(safe_component(".."), None);
        assert_eq!(safe_component("."), None);
        assert_eq!(safe_component("a/b"), None);
        assert_eq!(safe_component("a\\b"), None);
        assert_eq!(safe_component("C:algo"), None);
        assert_eq!(safe_component(""), None);
        assert_eq!(safe_component("   "), None);
        assert_eq!(safe_component("con\0trol"), None);
    }

    #[test]
    fn safe_component_limpia_sin_romper_nombres_normales() {
        assert_eq!(safe_component("video.mp4").as_deref(), Some("video.mp4"));
        assert_eq!(safe_component(" foto .jpg ").as_deref(), Some("foto .jpg"));
        assert_eq!(safe_component("a<b>c").as_deref(), Some("abc"));
        assert_eq!(safe_component("nombre.").as_deref(), Some("nombre"));
        // Nombre absurdamente largo se recorta, no se rechaza
        let largo = "x".repeat(400);
        assert_eq!(safe_component(&largo).unwrap().len(), 120);
    }

    fn entry(h: &str, p: Option<&str>, name: &str, folder: bool) -> MegaFolderEntry {
        MegaFolderEntry {
            handle: h.into(),
            parent: p.map(|s| s.into()),
            name: name.into(),
            size: 1,
            is_folder: folder,
            key: vec![0u8; 32],
        }
    }

    fn sale(v: &[MegaFolderEntry], desde: Option<&str>) -> Vec<String> {
        repartir(v, desde).iter().map(|(c, e)| c.join(&e.name).to_string_lossy().replace('\\', "/")).collect()
    }

    #[test]
    fn cada_archivo_va_a_su_carpeta_y_ninguno_pisa_a_otro() {
        let v = [
            entry("ROOT", Some("FUERA"), "raiz", true),
            entry("NOV", Some("ROOT"), "Noviembre", true),
            entry("ANA", Some("NOV"), "Ana", true),
            entry("EVA", Some("NOV"), "Eva", true),
            entry("1", Some("ANA"), "001.jpg", false),
            entry("2", Some("EVA"), "001.jpg", false),
            entry("3", Some("EVA"), "001.JPG", false),
            entry("4", Some("ROOT"), "leeme.txt", false),
        ];
        assert_eq!(
            sale(&v, None),
            ["raiz/Noviembre/Ana/001.jpg", "raiz/Noviembre/Eva/001.jpg", "raiz/Noviembre/Eva (2)/001.JPG", "raiz/leeme.txt"]
        );
        // El enlace a una de dentro: solo lo suyo.
        assert_eq!(sale(&v, Some("ANA")), ["Ana/001.jpg"]);
        assert_eq!(sale(&v, Some("NOV")).len(), 3);
        assert!(sale(&v, Some("OTRA")).is_empty());
    }

    #[test]
    fn un_ciclo_de_padres_no_cuelga() {
        // Respuesta hostil: A es padre de B y B de A
        let v = [entry("A", Some("B"), "a", true), entry("B", Some("A"), "b", true), entry("F", Some("A"), "f", false)];
        assert!(sale(&v, Some("C")).is_empty());
        assert_eq!(sale(&v, None).len(), 1);
    }
}
