//! Temas portables. Solo se leen recursos conocidos, sin extraer el ZIP al disco.
use super::*;
use std::collections::HashMap;
use std::io::Read;
use wtune_core::inflate::{crc32, inflate};

#[derive(Clone, Copy)]
pub struct Tema {
    pub accent: u32,
    pub background: u32,
    pub panel: u32,
    pub sky: u32,
    pub horizon: u32,
    pub sun: u32,
}
const PULSE: Tema = Tema {
    accent: 0xff59efc2,
    background: 0xff0c101c,
    panel: 0xff171e30,
    sky: 0xff393481,
    horizon: 0xffff746e,
    sun: 0xffffdc90,
};
pub struct Catalogo {
    dir: PathBuf,
    nombres: Vec<String>,
    i: usize,
    pub tema: Tema,
    pub amp: Option<Amp>,
}
impl Catalogo {
    pub fn nuevo(raiz: &Path, preferido: &str) -> Self {
        let dir = raiz.join("skins");
        let mut nombres = vec![
            "WTune Hi-Fi".into(),
            "WTune Pulse".into(),
            "Original".into(),
        ];
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.trim() == n
                && !n.chars().any(char::is_control)
                && e.file_type().is_ok_and(|f| f.is_file())
                && matches!(
                    n.to_lowercase().rsplit('.').next(),
                    Some("skin" | "wsz" | "zip" | "wal")
                )
                && n.contains('.')
            {
                nombres.push(n)
            }
        }
        nombres.push("Classic HD".into());
        nombres[3..].sort();
        let mut c = Self {
            dir,
            nombres,
            i: 0,
            tema: PULSE,
            amp: None,
        };
        if let Some(i) = c.nombres.iter().position(|v| v == preferido) {
            c.cargar(i);
        }
        c
    }
    pub fn nombre(&self) -> &str {
        &self.nombres[self.i]
    }
    pub fn hifi(&self) -> bool {
        self.i == 0
    }
    pub fn original(&self) -> bool {
        self.i == 2
    }
    pub fn cambiar(&mut self, lado: i32) {
        let n = self.nombres.len();
        for paso in 1..=n {
            let i = (self.i + if lado < 0 { n - paso } else { paso }) % n;
            if self.cargar(i) {
                break;
            }
        }
    }
    fn cargar(&mut self, i: usize) -> bool {
        let n = &self.nombres[i];
        let mut tema = PULSE;
        let mut amp = None;
        if i == 0 {
            tema.accent = 0xff67e8ec;
        }
        if n=="Classic HD" {
            // Classic HD se dibuja en Rust, sin atlas de una skin externa.
            amp=Some(Amp(HashMap::new(),[0xff86ff90,0xffffffff,0xff080c0e,0xff213c81],true));
        }else if i >= 3 {
            let leer = || -> Option<(Tema, Option<Amp>)> {
                let mut d = Vec::new();
                let custom = n.to_lowercase().ends_with(".skin");
                let max = if custom { 16384 } else { 16 * 1024 * 1024 };
                std::fs::File::open(self.dir.join(n))
                    .ok()?
                    .take(max + 1)
                    .read_to_end(&mut d)
                    .ok()?;
                if d.len() > max as usize {
                    return None;
                }
                if !custom {
                    return Some((PULSE, Some(Amp::abrir(&d)?)));
                }
                let mut t = PULSE;
                let mut ok = false;
                for l in std::str::from_utf8(&d)
                    .ok()?
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && !s.starts_with('#'))
                {
                    let (k, v) = l.split_once('=')?;
                    let v = v.trim().trim_start_matches('#');
                    if v.len() != 6 {
                        return None;
                    }
                    *match k.trim() {
                        "accent" => &mut t.accent,
                        "background" => &mut t.background,
                        "panel" => &mut t.panel,
                        "sky" => &mut t.sky,
                        "horizon" => &mut t.horizon,
                        "sun" => &mut t.sun,
                        _ => return None,
                    } = 0xff000000 | u32::from_str_radix(v, 16).ok()?;
                    ok = true;
                }
                ok.then_some((t, None))
            };
            let Some((t, a)) = leer() else {
                warn!("skins", "Skin incompatible: {n}");
                return false;
            };
            tema = t;
            amp = a;
        }
        if let Some(a) = amp.as_mut() {
            if !a.modern() && n.eq_ignore_ascii_case("Classic.wsz") {
                a.2 = true;
            }
        }
        self.i = i;
        self.tema = tema;
        self.amp = amp;
        info!("skins", "Skin: {n}");
        true
    }
}

fn word(d: &[u8], p: usize) -> Option<usize> {
    Some(u16::from_le_bytes(d.get(p..p + 2)?.try_into().ok()?) as usize)
}
fn num(d: &[u8], p: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(p..p + 4)?.try_into().ok()?) as usize)
}
struct Bmp {
    w: usize,
    h: usize,
    px: Vec<u32>,
}
// BMP RLE4 y RLE8, filas de abajo arriba. Los bloques literales se
// alinean a palabras de dos bytes, incluso en las filas de ancho impar.
fn rle(data: &[u8], w: usize, h: usize, b: usize, stride: usize) -> Option<Vec<u8>> {
    let mut out = vec![0; stride * h];
    let (mut x, mut y, mut p) = (0usize, 0usize, 0usize);
    loop {
        let n = *data.get(p)? as usize;
        let v = *data.get(p + 1)?;
        p += 2;
        if n == 0 {
            match v {
                0 => {
                    x = 0;
                    y += 1;
                    if y > h {
                        return None;
                    }
                    continue;
                }
                1 => return Some(out),
                2 => {
                    x += *data.get(p)? as usize;
                    y += *data.get(p + 1)? as usize;
                    p += 2;
                    if x > w || y >= h {
                        return None;
                    }
                    continue;
                }
                _ => {}
            }
        }
        let count = if n == 0 { v as usize } else { n };
        if y >= h || x + count > w {
            return None;
        }
        for i in 0..count {
            let val = if n == 0 { *data.get(p + i * b / 8)? } else { v };
            let dst = &mut out[y * stride + x * b / 8];
            if b == 8 {
                *dst = val;
            } else {
                let nibble = if i % 2 == 0 { val >> 4 } else { val & 15 };
                *dst |= if x % 2 == 0 { nibble << 4 } else { nibble };
            }
            x += 1;
        }
        if n == 0 {
            p += (count * b).div_ceil(16) * 2;
        }
    }
}
impl Bmp {
    fn leer(d: &[u8]) -> Option<Self> {
        if !d.starts_with(b"BM") || word(d, 26)? != 1 {
            return None;
        }
        let cab = num(d, 14)?;
        let (w, alto, b, off) = (num(d, 18)?, num(d, 22)? as i32, word(d, 28)?, num(d, 10)?);
        let h = alto.unsigned_abs() as usize;
        if cab < 40
            || cab > 256
            || off < 14 + cab
            || !(1..=2048).contains(&w)
            || !(1..=2048).contains(&h)
            || w * h > 600000
            || !matches!(b, 1 | 4 | 8 | 24 | 32)
        {
            return None;
        }
        let stride = (w * b).div_ceil(32) * 4;
        let expanded;
        let datos = match (num(d, 30)?, b) {
            (0, _) => d.get(off..)?.get(..stride * h)?,
            (1, 8) | (2, 4) if alto > 0 => {
                expanded = rle(d.get(off..)?, w, h, b, stride)?;
                &expanded[..]
            }
            _ => return None,
        };
        let pal = d.get(14 + cab..off)?;
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            let fila = &datos[if alto > 0 { h - y - 1 } else { y } * stride..];
            for x in 0..w {
                let rgb = if b <= 8 {
                    let idx = (fila[x * b / 8] as usize >> (8 - b - x * b % 8)) & ((1 << b) - 1);
                    pal.get(idx * 4..idx * 4 + 3)?
                } else {
                    &fila[x * (b / 8)..]
                };
                px.push(
                    0xff000000 | ((rgb[2] as u32) << 16) | ((rgb[1] as u32) << 8) | rgb[0] as u32,
                )
            }
        }
        Some(Self { w, h, px })
    }
}
pub struct Amp(HashMap<String, Bmp>, pub [u32; 4], bool);
fn colores(data: &[u8], pal: &mut [u32; 4]) {
    for line in String::from_utf8_lossy(data).lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let Some(i) = ["normal", "current", "normalbg", "selectedbg"]
            .iter()
            .position(|name| name.eq_ignore_ascii_case(key.trim()))
        else {
            continue;
        };
        let v = value.trim().trim_start_matches('#');
        if v.len() == 6 {
            if let Ok(c) = u32::from_str_radix(v, 16) {
                pal[i] = 0xff000000 | c;
            }
        }
    }
}
impl Amp {
    fn abrir(d: &[u8]) -> Option<Self> {
        let fin = (d.len().saturating_sub(65557)..=d.len().checked_sub(22)?)
            .rev()
            .find(|&p| d[p..].starts_with(b"PK\x05\x06"))?;
        let mut p = num(d, fin + 16)?;
        let n = word(d, fin + 10)?;
        if n > 1024 {
            return None;
        }
        let mut map = HashMap::new();
        let mut classic = false;
        let mut pal = [0xff55ff55, 0xffffffff, 0xff000000, 0xff183c7a];
        let mut budget = 8 * 1024 * 1024;
        for _ in 0..n {
            let z = d.get(p..)?;
            if !z.starts_with(b"PK\x01\x02") {
                return None;
            }
            let len = word(z, 28)?;
            let raw = z.get(46..46 + len)?;
            p += 46 + len + word(z, 30)? + word(z, 32)?;
            let path = String::from_utf8_lossy(raw)
                .replace('\\', "/")
                .to_ascii_lowercase();
            let mut parts = path.rsplit('/');
            let name = parts.next()?;
            let parent = parts.next().unwrap_or("");
            let modern = match [name, parent] {
                ["main.png", "window"] => Some("chassis"),
                ["display.png", "player"] => Some("display"),
                ["player_buttons.png", "player"] => Some("transport"),
                ["eq_bg.png", "player"] => Some("equalizer"),
                ["button_eq.png", "player"] => Some("thumb"),
                ["buttons_pl.png", "player"] => Some("plbuttons"),
                ["buttons_eq.png", "player"] => Some("eqbuttons"),
                _ => None,
            };
            let key = if let Some(key) = modern {
                key
            } else if name == "pledit.txt" {
                "pledit.txt"
            } else if let Some(key) = name.strip_suffix(".bmp") {
                key
            } else {
                continue;
            };
            if modern.is_none()
                && !matches!(
                    key,
                    "main"
                        | "eqmain"
                        | "pledit"
                        | "pledit.txt"
                        | "titlebar"
                        | "numbers"
                        | "nums_ex"
                        | "playpaus"
                        | "cbuttons"
                        | "volume"
                        | "balance"
                        | "shufrep"
                        | "monoster"
                        | "posbar"
                        | "text"
                )
                || map.contains_key(key)
            {
                continue;
            }
            let size = num(z, 24)?;
            if size > budget || word(z, 8)? & 1 != 0 {
                return None;
            }
            budget -= size;
            let local = d.get(num(z, 42)?..)?;
            if !local.starts_with(b"PK\x03\x04") {
                return None;
            }
            let start = 30 + word(local, 26)? + word(local, 28)?;
            let packed = local.get(start..)?.get(..num(z, 20)?)?;
            let data = match word(z, 10)? {
                0 if packed.len() == size => packed.to_vec(),
                8 => inflate(packed, size).ok()?,
                _ => return None,
            };
            if data.len() != size || crc32(&data) as usize != num(z, 16)? {
                return None;
            }
            // Reconocer Main.bmp de Classic aunque se cambie el nombre del archivo.
            if key == "main" {
                classic = num(z, 16)? == 0xd6b1652c;
            }
            if key == "pledit.txt" {
                if size <= 65536 {
                    colores(&data, &mut pal)
                }
                continue;
            }
            if modern.is_some() {
                let w = u32::from_be_bytes(data.get(16..20)?.try_into().ok()?);
                let h = u32::from_be_bytes(data.get(20..24)?.try_into().ok()?);
                if w > 512 || h > 256 {
                    return None;
                }
                let im = png::leer(&data).ok()?;
                map.insert(
                    key.to_string(),
                    Bmp {
                        w: im.ancho,
                        h: im.alto,
                        px: im.px,
                    },
                );
            } else if let Some(b) = Bmp::leer(&data) {
                map.insert(key.to_string(), b);
            }
        }
        if [
            ("chassis", 354, 126),
            ("display", 307, 143),
            ("transport", 149, 150),
            ("equalizer", 318, 89),
            ("thumb", 34, 23),
            ("plbuttons", 320, 57),
            ("eqbuttons", 143, 58),
        ]
        .iter()
        .all(|&(key, w, h)| map.get(key).is_some_and(|b| b.w == w && b.h == h))
        {
            return Some(Self(
                map,
                [0xffd9e8ff, 0xff85efff, 0xff0a162a, 0xff294e82],
                false,
            ));
        }
        map.remove("chassis");
        let m = map.get("main")?;
        (m.w >= 275 && m.h >= 116).then_some(Self(map, pal, classic))
    }
    pub fn pixel_art(&self) -> bool {
        self.2
    }
    pub fn modern(&self) -> bool {
        self.0.contains_key("chassis")
    }
    pub fn tiene_eq(&self) -> bool {
        if self.modern() || self.0.is_empty() {
            return true;
        }
        self.0
            .get("eqmain")
            .is_some_and(|b| b.w >= 275 && b.h >= 116)
    }
    pub fn tiene_lista(&self) -> bool {
        self.0
            .get("pledit")
            .is_some_and(|b| b.w >= 275 && b.h >= 110)
    }
    pub fn pixel(&self, key: &str, x: usize, y: usize) -> Option<u32> {
        let b = self.0.get(key)?;
        (x < b.w && y < b.h).then(|| b.px[y * b.w + x])
    }
    pub fn copiar(
        &self,
        l: &mut Lienzo,
        key: &str,
        src: (usize, usize, usize, usize),
        dst: (i32, i32),
    ) {
        let Some(b) = self.0.get(key) else { return };
        let (sx, sy, w, h) = src;
        let (x, y) = dst;
        if x < 0 || y < 0 || sx >= b.w || sy >= b.h || x as usize >= l.ancho || y as usize >= l.alto
        {
            return;
        }
        let w = w.min(b.w - sx).min(l.ancho - x as usize);
        for j in 0..h.min(b.h - sy).min(l.alto - y as usize) {
            let p = (y as usize + j) * l.ancho + x as usize;
            let q = (sy + j) * b.w + sx;
            l.px[p..p + w].copy_from_slice(&b.px[q..q + w]);
        }
    }
    pub fn panel(&self, r: &Reproductor, iu: &Interfaz) -> Lienzo {
        if self.modern() {
            return player::classic::modern::panel(self, r, iu);
        }
        let mut l = Lienzo::nuevo(275, 116);
        let blit = |l: &mut Lienzo,
                    key: &str,
                    sx: usize,
                    sy: usize,
                    w: usize,
                    h: usize,
                    x: usize,
                    y: usize| {
            if let Some(b) = self.0.get(key) {
                if sx + w <= b.w && sy + h <= b.h && x + w <= 275 && y + h <= 116 {
                    for row in 0..h {
                        let a = (sy + row) * b.w + sx;
                        let p = (y + row) * 275 + x;
                        l.px[p..p + w].copy_from_slice(&b.px[a..a + w]);
                    }
                }
            }
        };
        blit(&mut l, "main", 0, 0, 275, 116, 0, 0);
        blit(&mut l, "titlebar", 27, 0, 275, 14, 0, 0);
        blit(&mut l, "cbuttons", 0, 0, 114, 18, 16, 88);
        blit(&mut l, "cbuttons", 114, 0, 22, 16, 136, 89);
        blit(&mut l, "shufrep", 28, if r.shuffle.enabled{30}else{0}, 47, 15, 164, 89);
        blit(
            &mut l,
            "shufrep",
            0,
            if r.repetir == Repetir::No { 0 } else { 30 },
            28,
            15,
            210,
            89,
        );
        blit(
            &mut l,
            "shufrep",
            0,
            if self.tiene_eq() { 73 } else { 61 },
            46,
            12,
            219,
            58,
        );
        blit(&mut l, "monoster", 0, 0, 29, 12, 212, 41);
        blit(&mut l, "monoster", 29, 12, 27, 12, 239, 41);
        let v = iu.volumen as usize;
        blit(&mut l, "volume", 0, v * 27 / 100 * 15, 68, 13, 107, 57);
        blit(&mut l, "volume", 15, 422, 14, 11, 107 + v * 54 / 100, 58);
        blit(&mut l, "balance", 9, 0, 38, 13, 177, 57);
        blit(&mut l, "balance", 15, 422, 14, 11, 189, 58);
        blit(&mut l, "posbar", 0, 0, 248, 10, 16, 72);
        let elapsed = r.segundos() as usize;
        let f = r
            .actual
            .and_then(|i| r.dura(i))
            .map_or(0., |s| (r.segundos() / s.max(0.001)).clamp(0., 1.));
        blit(
            &mut l,
            "posbar",
            248,
            0,
            29,
            10,
            16 + (219. * f) as usize,
            72,
        );
        blit(
            &mut l,
            "playpaus",
            if !r.hay_cancion() {
                18
            } else if r.pausa {
                9
            } else {
                0
            },
            0,
            9,
            9,
            26,
            28,
        );
        let sec = elapsed % 60;
        let min = elapsed / 60;
        for (x, n) in [
            (48, min / 10 % 10),
            (60, min % 10),
            (78, sec / 10),
            (90, sec % 10),
        ] {
            blit(
                &mut l,
                if self.0.contains_key("numbers") {
                    "numbers"
                } else {
                    "nums_ex"
                },
                n * 9,
                0,
                9,
                13,
                x,
                26,
            );
        }
        let title = r
            .actual
            .and_then(|i| r.lista.get(i))
            .map_or("WTUNE", |e| &e.nombre);
        if self.0.contains_key("text") {
            for (i, c) in title
                .to_ascii_uppercase()
                .chars()
                .chain(std::iter::repeat(' '))
                .take(31)
                .enumerate()
            {
                let (x, y) = match c {
                    'A'..='Z' => (c as usize - 65, 0),
                    '0'..='9' => (c as usize - 48, 6),
                    _ => (29, 0),
                };
                blit(&mut l, "text", x * 5, y, 5, 6, 111 + i * 5, 27);
            }
        } else {
            l.texto(111, 26, title, VERDE, 1, 265)
        }
        super::player::visual(&mut l, r, iu, 24, 43, 75, 16, self.1[1]);
        l
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Prueba opcional con skins/Winamp-Modern.wal del usuario"]
    fn winamp_modern_atlas() {
        let data = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"),"/../../skins/Winamp-Modern.wal")).unwrap();
        let a = Amp::abrir(&data).unwrap();
        assert!(a.modern() && a.tiene_eq());
        assert_eq!(a.0.len(), 7);
        assert!(Amp::abrir(&data[..data.len() / 2]).is_none());
    }
    #[test]
    fn classic_hd_without_external_files() {
        let c=Catalogo::nuevo(std::path::Path::new("/nonexistent-wtune-fixture"),"Classic HD");
        let a=c.amp.unwrap();
        assert!(a.tiene_eq() && a.pixel_art() && !a.modern());
    }
    #[test]
    fn bmp_rle() {
        assert_eq!(
            rle(&[0, 3, 7, 8, 9, 0, 0, 0, 3, 2, 0, 1], 3, 2, 8, 4).unwrap(),
            [7, 8, 9, 0, 2, 2, 2, 0]
        );
        assert_eq!(
            rle(&[3, 0xab, 1, 0xc0, 0, 1], 4, 1, 4, 4).unwrap(),
            [0xab, 0xac, 0, 0]
        );
        assert!(rle(&[5, 0, 0, 1], 4, 1, 8, 4).is_none());
        assert!(rle(&[0, 3, 7], 4, 1, 8, 4).is_none());
    }
    #[test]
    fn playlist_colors() {
        let mut p = [42; 4];
        colores(b"[Text]\r\nNormal=#abcdef\r\nCURRENT = 103050\r\nNormalBG=#000000\r\nSelectedBG=#zzz123", &mut p);
        assert_eq!(p, [0xffabcdef, 0xff103050, 0xff000000, 42]);
    }
    #[test]
    fn bmp_palette_and_padding() {
        let mut d = vec![0; 66];
        d[..2].copy_from_slice(b"BM");
        d[10] = 62;
        d[14] = 40;
        d[18] = 2;
        d[22] = 1;
        d[26] = 1;
        d[28] = 4;
        d[56] = 255;
        d[59] = 255;
        d[62] = 1;
        assert_eq!(Bmp::leer(&d).unwrap().px, vec![0xffff0000, 0xff00ff00]);
        assert!(Bmp::leer(&d[..65]).is_none());
    }
    #[test]
    fn malformed() {
        for n in 0..90 {
            let d = vec![255; n];
            assert!(Amp::abrir(&d).is_none());
            assert!(Bmp::leer(&d).is_none());
        }
    }
    #[test]
    fn cycle() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut c = Catalogo::nuevo(&p, "Amatista.skin");
        assert_eq!(c.tema.accent, 0xffcfabff);
        c.cambiar(-1);
        assert!(c.original());
        c.cambiar(1);
        assert_eq!(c.nombre(), "Amatista.skin");
    }
}
