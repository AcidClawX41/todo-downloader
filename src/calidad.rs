//! Qué se guarda de un vídeo que baja yt-dlp: hasta qué resolución, o solo el
//! sonido y en qué formato. Y qué calidades ofrece de verdad un vídeo.
//!
//! Aquí no hay red ni procesos: se decide qué pedirle a yt-dlp y se entiende
//! lo que contesta. Lanzarlo es cosa de `main.rs`.

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sonido {
    Mp3,
    M4a,
    Opus,
}

impl Sonido {
    pub const TODOS: [Sonido; 3] = [Sonido::Mp3, Sonido::M4a, Sonido::Opus];

    pub fn ext(self) -> &'static str {
        match self {
            Sonido::Mp3 => "mp3",
            Sonido::M4a => "m4a",
            Sonido::Opus => "opus",
        }
    }

    pub fn nombre(self) -> &'static str {
        match self {
            Sonido::Mp3 => "MP3",
            Sonido::M4a => "M4A",
            Sonido::Opus => "Opus",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Calidad {
    /// `tope` es la resolución máxima (`None` = la mejor que haya). `mp4`
    /// prefiere H.264 y AAC y lo entrega en MP4, que lo abre todo.
    Video { tope: Option<u32>, mp4: bool },
    Audio(Sonido),
}

impl Default for Calidad {
    fn default() -> Self {
        Calidad::Video { tope: None, mp4: false }
    }
}

/// Las que se ofrecen sin haber mirado el vídeo.
pub const TOPES: [u32; 7] = [2160, 1440, 1080, 720, 480, 360, 240];

impl Calidad {
    /// Cómo se escribe en los ajustes y en la cola. La de siempre es «».
    pub fn clave(self) -> String {
        match self {
            Calidad::Video { tope: None, mp4: false } => String::new(),
            Calidad::Video { tope: None, mp4: true } => "mp4".into(),
            Calidad::Video { tope: Some(t), mp4: false } => t.to_string(),
            Calidad::Video { tope: Some(t), mp4: true } => format!("{t}-mp4"),
            Calidad::Audio(s) => s.ext().into(),
        }
    }

    /// Lo que no se entienda es la de siempre.
    pub fn de_clave(c: &str) -> Self {
        if let Some(s) = Sonido::TODOS.into_iter().find(|s| s.ext() == c) {
            return Calidad::Audio(s);
        }
        let (num, mp4) = match c.strip_suffix("mp4") {
            Some(r) => (r.trim_end_matches('-'), true),
            None => (c, false),
        };
        Calidad::Video { tope: num.parse().ok().filter(|t| *t > 0), mp4 }
    }

    pub fn es_audio(self) -> bool {
        matches!(self, Calidad::Audio(_))
    }

    /// Extensión que tendrá, a falta de saber la real: con la de siempre,
    /// yt-dlp puede acabar entregando MKV o WebM (ver `ExecOutcome::ext`).
    pub fn ext(self) -> &'static str {
        match self {
            Calidad::Video { .. } => "mp4",
            Calidad::Audio(s) => s.ext(),
        }
    }

    /// Etiqueta corta para la fila: «1080p», «MP4 720p», «MP3»… Vacía con la
    /// de siempre, que no hay nada que contar.
    pub fn etiqueta(self) -> String {
        match self {
            Calidad::Video { tope, mp4 } => {
                let t = tope.map(|t| format!("{t}p")).unwrap_or_default();
                format!("{}{t}", if mp4 { "MP4 " } else { "" }).trim().to_string()
            }
            Calidad::Audio(s) => s.nombre().into(),
        }
    }

    /// Los argumentos de yt-dlp.
    ///
    /// EL TOPE VA EN EL ORDEN (`-S res:1080`) Y NO EN UN FILTRO
    /// (`[height<=1080]`): `res` es el lado CORTO, así que un vídeo vertical de
    /// 1080×1920 cuenta como 1080p, y si no hay nada tan pequeño se coge lo
    /// más cercano en vez de fallar.
    ///
    /// EL IDIOMA (`lang`) VA DELANTE DEL BITRATE, detrás de la imagen. Con
    /// `-S res,fps,hdr,tbr` a secas, el bitrate pesaba más que el idioma y en
    /// un vídeo con pistas dobladas se bajaba la doblada si traía unos kbps
    /// más que la original. Y no puede ir el primero: los formatos con imagen
    /// y sonido juntos llevan idioma y los de solo imagen no, así que un 360p
    /// ganaba a un 2160p.
    ///
    /// En YouTube se pide `bv+ba` (imagen sola + sonido) antes que nada por lo
    /// mismo: dentro de una resolución, el formato junto ganaría por idioma.
    /// En el resto de sitios el mejor a veces es el junto, y se queda `bv*`.
    pub fn args(self, ffmpeg: bool, bitrate: bool, youtube: bool) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        let mut pon = |a: &str, b: &str| {
            v.push(a.into());
            v.push(b.into());
        };
        match self {
            Calidad::Audio(s) => {
                // Se pide la pista que ya viene en ese formato: copiarla no
                // pierde nada. A MP3 siempre hay que convertir. Si el sitio no
                // da el sonido aparte hay que bajar un vídeo, y entonces uno
                // pequeño: el mejor puede ocupar gigas y suena igual.
                pon("-f", match s {
                    Sonido::Mp3 => "ba/b[height<=480]/b",
                    Sonido::M4a => "ba[ext=m4a]/ba[acodec^=mp4a]/ba/b[height<=480]/b",
                    Sonido::Opus => "ba[acodec^=opus]/ba/b[height<=480]/b",
                });
                pon("--audio-format", s.ext());
                // 0 = la mejor de las variables (unos 245 kbps en MP3).
                pon("--audio-quality", "0");
                v.push("--extract-audio".into());
                v.push("--embed-metadata".into());
            }
            Calidad::Video { tope, mp4 } => {
                let mp4 = mp4 && ffmpeg;
                pon("-f", match (ffmpeg, youtube) {
                    (false, _) => "b",
                    (true, true) => "bv+ba/bv*+ba/b",
                    (true, false) => "bv*+ba/b",
                });
                let res = tope.map_or("res".to_string(), |t| format!("res:{t}"));
                if mp4 {
                    pon("-S", &format!("{res},fps,vcodec:h264,lang,acodec:aac,tbr"));
                    pon("--merge-output-format", "mp4");
                    pon("--remux-video", "mp4");
                } else if bitrate {
                    pon("-S", &format!("{res},fps,hdr,lang,tbr"));
                } else if tope.is_some() || youtube {
                    pon("-S", &res);
                }
            }
        }
        v
    }
}

/// Una resolución que el vídeo tiene de verdad.
#[derive(Debug, Clone, PartialEq)]
pub struct Opcion {
    /// El lado corto: lo que se le pide a yt-dlp con `res:`.
    pub res: u32,
    pub ancho: u32,
    pub alto: u32,
    pub fps: u32,
    pub hdr: bool,
    /// Imagen y sonido juntos, aproximado. 0 = el sitio no lo dice.
    pub bytes: u64,
}

/// Lo que se enseña de un vídeo antes de bajarlo.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Info {
    pub titulo: String,
    pub autor: String,
    pub segundos: u64,
    pub miniatura: String,
    /// De mayor a menor.
    pub opciones: Vec<Opcion>,
    /// Lo que ocupa el sonido tal cual lo da el sitio. 0 = no lo dice.
    pub audio_bytes: u64,
}

/// Lo que ha contestado `yt-dlp -J`.
#[derive(Debug, PartialEq)]
pub enum Leido {
    Video(Info),
    /// Una lista o un canal: tiene su sitio en Perfil.
    Lista,
    /// En directo: no hay tamaño ni final.
    Nada,
}

/// Entiende la salida de `yt-dlp -J`. `bitrate` es el mismo ajuste con el que
/// se bajará: de él depende cuál de los formatos de cada resolución toca, y
/// por tanto el tamaño.
pub fn leer(json: &[u8], bitrate: bool) -> Leido {
    let Ok(v) = serde_json::from_slice::<Value>(json) else { return Leido::Nada };
    if v["_type"].as_str().is_some_and(|t| t.contains("list")) || v["entries"].is_array() {
        return Leido::Lista;
    }
    let txt = |k: &str| v[k].as_str().unwrap_or_default().trim().to_string();
    let segundos = v["duration"].as_f64().unwrap_or(0.0).max(0.0) as u64;
    let num = |f: &Value, k: &str| f[k].as_f64().filter(|n| n.is_finite() && *n > 0.0).unwrap_or(0.0);
    let bytes = |f: &Value| {
        let exacto = num(f, "filesize").max(0.0);
        let b = if exacto > 0.0 { exacto } else { num(f, "filesize_approx") };
        // Sin tamaño pero con bitrate y duración, sale de multiplicar.
        if b > 0.0 { b as u64 } else { (num(f, "tbr") * 125.0 * segundos as f64) as u64 }
    };
    let vacio = Vec::new();
    let formatos = v["formats"].as_array().unwrap_or(&vacio);
    let codec = |f: &Value, k: &str| f[k].as_str().unwrap_or("?").to_string();

    // yt-dlp los da de peor a mejor según su propio criterio.
    let audio_bytes = formatos
        .iter()
        .filter(|f| codec(f, "vcodec") == "none" && !matches!(codec(f, "acodec").as_str(), "none"))
        .max_by_key(|f| (f["language_preference"].as_i64().unwrap_or(-1), num(f, "tbr") as u64))
        .map_or(0, bytes);

    let mut opciones: Vec<(Opcion, f64)> = Vec::new();
    for f in formatos {
        let (ancho, alto) = (num(f, "width") as u32, num(f, "height") as u32);
        // Las tiras de miniaturas también tienen alto, y no son vídeo.
        if alto == 0 || codec(f, "vcodec") == "none" || f["ext"] == "mhtml" {
            continue;
        }
        let res = if ancho == 0 { alto } else { ancho.min(alto) };
        let b = bytes(f);
        let sin_sonido = codec(f, "acodec") == "none";
        let o = Opcion {
            res,
            ancho,
            alto,
            fps: num(f, "fps").round() as u32,
            hdr: f["dynamic_range"].as_str().is_some_and(|d| d != "SDR"),
            bytes: if b > 0 && sin_sonido { b + audio_bytes } else { b },
        };
        let tbr = num(f, "tbr");
        match opciones.iter_mut().find(|(x, _)| x.res == res) {
            // El mismo desempate que hará yt-dlp: fps, HDR y, según el ajuste,
            // el bitrate o su propio orden (el último gana).
            Some((x, t)) => {
                let gana = (o.fps, o.hdr).cmp(&(x.fps, x.hdr)).then(if bitrate {
                    tbr.total_cmp(t)
                } else {
                    std::cmp::Ordering::Greater
                });
                if gana.is_ge() {
                    *x = o;
                    *t = tbr;
                }
            }
            None => opciones.push((o, tbr)),
        }
    }
    let mut opciones: Vec<Opcion> = opciones.into_iter().map(|(o, _)| o).collect();
    opciones.sort_by_key(|o| std::cmp::Reverse(o.res));
    if v["is_live"] == true || (opciones.is_empty() && audio_bytes == 0 && formatos.is_empty() && v["url"].is_null()) {
        return Leido::Nada;
    }
    Leido::Video(Info {
        titulo: txt("title"),
        autor: [txt("uploader"), txt("channel"), txt("creator")].into_iter().find(|s| !s.is_empty()).unwrap_or_default(),
        segundos,
        miniatura: txt("thumbnail"),
        opciones,
        audio_bytes,
    })
}

/// «1:02:03», «4:05». Vacío si no se sabe.
pub fn duracion(s: u64) -> String {
    match (s, s / 3600) {
        (0, _) => String::new(),
        (_, 0) => format!("{}:{:02}", s / 60, s % 60),
        (_, h) => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_clave_va_y_vuelve() {
        let mut todas = vec![Calidad::default(), Calidad::Video { tope: None, mp4: true }];
        todas.extend(TOPES.iter().flat_map(|t| {
            [Calidad::Video { tope: Some(*t), mp4: false }, Calidad::Video { tope: Some(*t), mp4: true }]
        }));
        todas.extend(Sonido::TODOS.map(Calidad::Audio));
        for c in &todas {
            assert_eq!(Calidad::de_clave(&c.clave()), *c, "{}", c.clave());
        }
        let claves: std::collections::HashSet<_> = todas.iter().map(|c| c.clave()).collect();
        assert_eq!(claves.len(), todas.len());
        assert_eq!(Calidad::default().clave(), "");
        assert_eq!(Calidad::de_clave("cualquier cosa"), Calidad::default());
        assert_eq!(Calidad::de_clave("0"), Calidad::default());
    }

    #[test]
    fn el_idioma_va_detras_de_la_imagen_y_delante_del_bitrate() {
        let a = Calidad::Video { tope: Some(1080), mp4: false }.args(true, true, true);
        assert_eq!(a, ["-f", "bv+ba/bv*+ba/b", "-S", "res:1080,fps,hdr,lang,tbr"]);
        // Fuera de YouTube y sin pedir nada, manda yt-dlp.
        assert_eq!(Calidad::default().args(true, false, false), ["-f", "bv*+ba/b"]);
        // Sin ffmpeg no se puede juntar nada ni cambiar de contenedor.
        assert_eq!(Calidad::de_clave("mp4").args(false, false, false), ["-f", "b"]);
    }

    fn muestra() -> Value {
        serde_json::json!({
            "title": " Prueba ", "uploader": "Autor", "duration": 100.4, "thumbnail": "https://x/y.jpg",
            "formats": [
                {"format_id": "sb0", "ext": "mhtml", "vcodec": "none", "acodec": "none", "width": 48, "height": 27},
                {"format_id": "251-es", "vcodec": "none", "acodec": "opus", "tbr": 160, "filesize": 2000, "language_preference": -1},
                {"format_id": "251", "vcodec": "none", "acodec": "opus", "tbr": 130, "filesize": 1600, "language_preference": 10},
                {"format_id": "18", "vcodec": "avc1", "acodec": "mp4a", "width": 640, "height": 360, "fps": 30, "tbr": 500, "filesize": 6000},
                {"format_id": "137", "vcodec": "avc1", "acodec": "none", "width": 1920, "height": 1080, "fps": 30, "tbr": 4000, "filesize": 50000},
                {"format_id": "399", "vcodec": "av01", "acodec": "none", "width": 1920, "height": 1080, "fps": 30, "tbr": 1500, "filesize": 20000},
                {"format_id": "299", "vcodec": "avc1", "acodec": "none", "width": 1280, "height": 720, "fps": 60, "tbr": 80}
            ]
        })
    }

    #[test]
    fn se_leen_las_calidades_que_tiene_el_video() {
        let j = muestra().to_string();
        let Leido::Video(i) = leer(j.as_bytes(), true) else { panic!() };
        assert_eq!((i.titulo.as_str(), i.autor.as_str(), i.segundos), ("Prueba", "Autor", 100));
        // El sonido es el original, no el doblado que pesa más.
        assert_eq!(i.audio_bytes, 1600);
        assert_eq!(i.opciones.iter().map(|o| o.res).collect::<Vec<_>>(), [1080, 720, 360]);
        // Imagen sola: se le suma el sonido. El que ya lo trae, no.
        assert_eq!(i.opciones[0].bytes, 51600);
        assert_eq!(i.opciones[2].bytes, 6000);
        // Sin tamaño: 80 kbps durante 100 s, más el sonido.
        assert_eq!(i.opciones[1].bytes, 1_000_000 + 1600);
        // Sin priorizar el bitrate, toca el último de yt-dlp.
        let Leido::Video(i) = leer(j.as_bytes(), false) else { panic!() };
        assert_eq!(i.opciones[0].bytes, 21600);
    }

    #[test]
    fn un_vertical_cuenta_por_su_lado_corto_y_lo_que_no_es_un_video_se_dice() {
        let v = serde_json::json!({"title": "v", "formats": [{"width": 1080, "height": 1920, "vcodec": "avc1", "acodec": "mp4a"}]});
        let Leido::Video(i) = leer(v.to_string().as_bytes(), true) else { panic!() };
        assert_eq!((i.opciones[0].res, i.opciones[0].bytes), (1080, 0));
        assert_eq!(leer(br#"{"_type":"playlist","entries":[]}"#, true), Leido::Lista);
        assert_eq!(leer(b"null", true), Leido::Nada);
        assert_eq!(leer(b"no es json", true), Leido::Nada);
        let mut d = muestra();
        d["is_live"] = true.into();
        assert_eq!(leer(d.to_string().as_bytes(), true), Leido::Nada);
    }

    #[test]
    fn la_duracion_se_lee_como_un_reloj() {
        assert_eq!([0, 65, 3723].map(duracion), ["", "1:05", "1:02:03"]);
    }
}
