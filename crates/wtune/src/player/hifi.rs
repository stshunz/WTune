//! WTune Hi-Fi. Panel del receptor WT-01 y sus instrumentos.
use super::*;

const INK: u32 = 0xff24282d;
const SILVER: u32 = 0xffccd0d1;
const GLASS: u32 = 0xff0a131a;
const CYAN: u32 = 0xff75f5ff;
const ICE: u32 = 0xffdbfcff;
const DIM: u32 = 0xffafc9d1;
const ORANGE: u32 = 0xffff7628;

pub fn fits(w: i32, h: i32) -> bool {
    w >= 500 && h >= 320
}

// Potencia media por canal. Las constantes de integración dependen del tiempo,
// no del tamaño de los bloques ni de la frecuencia de refresco.
pub fn medir(v: &mut [f32; 2], pcm: &[i16]) {
    let n = pcm.len() / 2;
    if n == 0 {
        return;
    }
    let mut e = [0f64; 2];
    for p in pcm.chunks_exact(2) {
        for c in 0..2 {
            let f = p[c] as f64 / 32768.;
            e[c] += f * f
        }
    }
    for c in 0..2 {
        let rms = (e[c] / n as f64).sqrt() as f32;
        let tau = if rms > v[c] { 0.085 } else { 0.27 };
        v[c] += (rms - v[c]) * (1. - (-(n as f32) / (HZ as f32 * tau)).exp());
    }
}
fn grad(l: &mut Lienzo, x: i32, y: i32, w: i32, h: i32, a: u32, b: u32) {
    for j in 0..h {
        l.caja(x, y + j, w, 1, mix(a, b, 255 * j / (h - 1).max(1)))
    }
}
fn center(l: &mut Lienzo, x: i32, y: i32, s: &str, size: usize, c: u32) {
    label(
        l,
        x - width(s, size) / 2,
        y,
        s,
        size,
        c,
        l.ancho as i32,
        None,
    )
}
fn line(l: &mut Lienzo, x: i32, y: i32, u: i32, v: i32, c: u32) {
    let n = (x - u).abs().max((y - v).abs()).max(1);
    for i in 0..=n {
        let xx = x as f32 + (u - x) as f32 * i as f32 / n as f32;
        let yy = y as f32 + (v - y) as f32 * i as f32 / n as f32;
        let (a, b) = if (x - u).abs() > (y - v).abs() {
            (0, 1)
        } else {
            (1, 0)
        };
        let f = if b == 1 { yy.fract() } else { xx.fract() };
        for j in 0..2 {
            let (px, py) = (xx as i32 + a * j, yy as i32 + b * j);
            if px >= 0 && px < l.ancho as i32 && py >= 0 && py < l.alto as i32 {
                let p = py as usize * l.ancho + px as usize;
                l.px[p] = mix(
                    l.px[p],
                    c,
                    ((if j == 0 { 1. - f } else { f }) * 255.) as i32,
                )
            }
        }
    }
}
fn metal(l: &mut Lienzo, x: i32, y: i32, w: i32, h: i32) {
    let mut seed = 42u32;
    for j in 0..h {
        let k = j * 255 / h;
        let base = if k < 80 {
            mix(0xffe6e8e7, 0xffb7bcbe, k * 3)
        } else {
            mix(0xffb7bcbe, 0xffd5d7d6, k - 80)
        };
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let grain = (seed >> 28) as i32 - 8;
        for i in (0..w).step_by(5) {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let shade = (grain + (seed >> 29) as i32 - 4) / 2;
            let c = (base as i64 + shade as i64 * 0x10101) as u32;
            l.caja(x + i, y + j, 5.min(w - i), 1, c)
        }
    }
    l.caja(x, y, w, 1, 0xfffafaf9);
    l.caja(x, y + h - 2, w, 2, 0xff777b7e)
}
fn recess(l: &mut Lienzo, x: i32, y: i32, w: i32, h: i32) {
    round(l, x - 1, y - 1, w + 2, h + 3, 6, 0xfff3f5f4);
    round(l, x - 1, y - 2, w + 2, h + 2, 6, 0xff777d80);
    round(l, x, y, w, h, 5, 0xff14191d);
    round(l, x + 2, y + 2, w - 4, h - 4, 4, 0xff363d41);
    round(l, x + 3, y + 3, w - 6, h - 6, 3, GLASS);
}
fn screw(l: &mut Lienzo, x: i32, y: i32) {
    round(l, x - 4, y - 3, 9, 9, 4, 0xfff4f4f3);
    round(l, x - 4, y - 4, 9, 9, 4, 0xff757a7e);
    round(l, x - 3, y - 3, 7, 7, 3, 0xffa4aaad);
    line(l, x - 2, y + 2, x + 2, y - 2, INK)
}
fn dial(l: &mut Lienzo, x: i32, y: i32, r: i32, vol: i32) {
    let ang = |v: i32| (v as f32 / 100. - 0.5) * 4.7;
    let point = |v, d: i32| {
        (
            x + (ang(v).sin() * d as f32).round() as i32,
            y - (ang(v).cos() * d as f32).round() as i32,
        )
    };
    for v in (0..=100).step_by(5) {
        let (a, b) = point(v, r + 4);
        let (u, t) = point(v, r + if v % 25 == 0 { 9 } else { 6 });
        line(l, a, b, u, t, INK)
    }
    round(
        l,
        x - r - 1,
        y - r + 2,
        r * 2 + 3,
        r * 2 + 3,
        r + 1,
        0xff7c8286,
    );
    for j in -r..=r {
        for i in -r..=r {
            let d = ((i * i + j * j) as f32).sqrt();
            if d > r as f32 {
                continue;
            }
            let theta = (j as f32).atan2(i as f32);
            let edge = r as f32 - d;
            let c = if edge < 1.6 {
                INK
            } else if edge < 4.5 {
                mix(
                    0xff4d5154,
                    0xffd1d6d7,
                    (118. + 100. * (theta * 78.).cos()) as i32,
                )
            } else if edge < 6. {
                if j < 0 {
                    0xffffffff
                } else {
                    0xff878c8f
                }
            } else {
                let k = 121.
                    + 60. * (theta * 2. + 1.8).cos()
                    + 48. * (theta * 4. - 0.8).sin()
                    + 14. * (d * 3.).cos();
                mix(0xff767c80, 0xffffffff, k as i32)
            };
            l.caja(x + i, y + j, 1, 1, c);
        }
    }
    let (a, b) = point(vol, r / 3);
    let (u, t) = point(vol, r - 5);
    for k in -1..=1 {
        line(l, a + k, b, u + k, t, INK)
    }
    line(l, a, b, u, t, ORANGE)
}
// La escala del instrumento es lineal en amplitud. 0 VU equivale a -12 dBFS RMS.
// Render the dial on the HD surface, using pixel coverage for each stroke.
fn stroke(buf: &mut [u32], stride: usize, a: (f32, f32), b: (f32, f32), width: f32, color: u32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let inv = (dx * dx + dy * dy).max(0.001).recip();
    let r = width * 0.5 + 0.5;
    let left = ((a.0.min(b.0) - r).floor() as i32).max(0);
    let right = ((a.0.max(b.0) + r).ceil() as i32).min(stride as i32);
    let top = ((a.1.min(b.1) - r).floor() as i32).max(0);
    let bottom = ((a.1.max(b.1) + r).ceil() as i32).min((buf.len() / stride) as i32);
    for y in top..bottom {
        for x in left..right {
            let (px, py) = (x as f32 + 0.5 - a.0, y as f32 + 0.5 - a.1);
            let f = ((px * dx + py * dy) * inv).clamp(0., 1.);
            let dist = ((px - f * dx).powi(2) + (py - f * dy).powi(2)).sqrt();
            let idx = y as usize * stride + x as usize;
            buf[idx] = mix(buf[idx], color, ((r - dist).clamp(0., 1.) * 255.) as i32);
        }
    }
}

pub struct Needle {
    radius: i32,
    angle: f32,
    cx: i32,
    cy: i32,
    u: i32,
    v: i32,
}
impl Needle {
    pub fn scale(&self, buf: &mut [u32], stride: usize) {
        let coord = |f: f32, d: f32| {
            let (sin, cos) = ((2. * f - 1.) * self.angle).sin_cos();
            (
                2. * (self.cx as f32 + d * sin),
                2. * (self.cy as f32 - d * cos),
            )
        };
        let r = self.radius as f32;
        let zero = 1. / 1.41254;
        let red = 0xffb52b1b;
        for (lo, hi, width, color) in [(0., zero, 1.8, INK), (zero, 1., 4., red)] {
            let count = ((hi - lo) * r * self.angle).ceil().max(1.) as usize;
            let mut last = coord(lo, r);
            for k in 1..=count {
                let next = coord(lo + (hi - lo) * k as f32 / count as f32, r);
                stroke(buf, stride, last, next, width, color);
                last = next;
            }
        }
        // Every labelled value sits directly over a major graduation.
        let mut last = 0.;
        for db in [-20, -10, -7, -5, -3, 0, 1, 2, 3] {
            let f = (10f32.powf(db as f32 / 20.) * zero).min(1.);
            let n = ((f - last) * r * self.angle * 0.46).round().clamp(1., 7.) as i32;
            for k in 0..n {
                let t = last + (f - last) * k as f32 / n as f32;
                stroke(
                    buf,
                    stride,
                    coord(t, r),
                    coord(t, r + if k == 0 { 5. } else { 2.8 }),
                    if k == 0 { 2. } else { 1.25 },
                    if t >= zero { red } else { INK },
                );
            }
            last = f;
        }
        stroke(buf, stride, coord(1., r), coord(1., r + 5.), 2., red);
    }

    pub fn draw(&self, buf: &mut [u32], stride: usize) {
        let (x, y, u, v) = (self.cx * 2, self.cy * 2, self.u * 2, self.v * 2);
        // Distancia perpendicular al eje. Solo se recorre una banda estrecha.
        let slope = (u - x) as f32 / (y - v).max(1) as f32;
        let cos = (1. + slope * slope).sqrt().recip();
        let top = y - 6;
        for py in v.max(0)..top.min((buf.len() / stride) as i32) {
            let t = (y - py) as f32 / (y - v).max(1) as f32;
            let center = x as f32 + (y - py) as f32 * slope;
            let thickness = 2.0 - 1.0 * t;
            for px in (center as i32 - 7).max(0)..(center as i32 + 12).min(stride as i32) {
                let d = (px as f32 + 0.5 - center) * cos;
                let p = py as usize * stride + px as usize;
                let shade = (thickness + 1. - (d - 2.6 * cos).abs()).clamp(0., 1.);
                let alpha = (thickness + 0.5 - d.abs()).clamp(0., 1.);
                buf[p] = mix(buf[p], 0xff57332a, (shade * 85.) as i32);
                buf[p] = mix(buf[p], 0xff231b17, (alpha * 255.) as i32);
            }
        }
        // Tapa opaca delante del eje, con las esquinas superiores redondeadas.
        for py in top.max(0)..(y + 8).min((buf.len() / stride) as i32) {
            for px in (x - 36).max(0)..(x + 36).min(stride as i32) {
                let dx = ((px as f32 + 0.5 - x as f32).abs() - 25.).max(0.);
                let dy = ((top + 11 - py) as f32 - 0.5).max(0.);
                let p = py as usize * stride + px as usize;
                let alpha = (11.5 - (dx * dx + dy * dy).sqrt()).clamp(0., 1.);
                buf[p] = mix(buf[p], INK, (alpha * 255.) as i32);
            }
        }
    }
}

fn meter(l: &mut Lienzo, x: i32, y: i32, w: i32, h: i32, rms: f32, ch: &str) {
    let cx = x + w / 2;
    let bottom = y + h;
    // La escala y la aguja comparten un eje fijo bajo la tapa negra.
    // Limitar el ángulo mantiene las marcas dentro de la ventana.
    let cy = bottom - 4;
    let radius = h - if h < 70 { 23 } else { 27 };
    let angle = ((w / 2 - 12) as f32 / (radius + 12) as f32)
        .clamp(0., 1.)
        .asin()
        .min(1.02);
    let coord = |f: f32, d: i32| {
        let a = (2. * f - 1.) * angle;
        (
            cx + (a.sin() * d as f32).round() as i32,
            cy - (a.cos() * d as f32).round() as i32,
        )
    };
    for j in 0..h {
        let v = (j * 100 / h - 45).abs();
        for i in 0..w {
            let edge = (i * 100 / w - 50).abs();
            let k = (v * v / 24 + edge * edge / 28 + (6 - j).max(0) * 18).min(235);
            let c = mix(0xffffefb8, 0xffe09539, k);
            l.caja(x + i, y + j, 1, 1, c)
        }
    }
    let red = 0xffbc321e;
    let zero = 1. / 1.41254;
    if !l.hd {
        for i in 0..=w {
            let f = i as f32 / w as f32;
            let (u, v) = coord(f, radius);
            let col = if f >= zero { red } else { 0xff4c3724 };
            if v < bottom - 5 {
                l.caja(u, v, 1, if f >= zero { 3 } else { 1 }, col)
            }
        }
        for i in 0..=28 {
            let f = i as f32 / 28.;
            let (u, v) = coord(f, radius);
            let (a, b) = coord(f, radius + if i % 2 == 0 { 5 } else { 3 });
            line(l, u, v, a, b, if f >= zero { red } else { INK });
        }
    }
    for db in [-20, -10, -7, -5, -3, 0, 1, 2, 3] {
        if (radius < 84 || w < 190) && matches!(db, -7 | -5 | 1 | 2) {
            continue;
        }
        let f = 10f32.powf(db as f32 / 20.) * zero;
        let (u, v) = coord(f, radius + 12);
        center(
            l,
            u,
            v - 6,
            &db.to_string(),
            0,
            if db >= 0 { red } else { INK },
        );
    }
    center(l, cx, y + (h * 52 / 100 - 6).max(28), "VU", 1, 0xff59472c);
    label(l, x + 7, bottom - 18, ch, 1, 0xff6a4624, x + w, None);
    let f = (rms * 3.981072 * zero).clamp(0., 1.);
    let (u, v) = coord(f, radius + 2);
    if l.hd {
        l.agujas.push(Needle {
            cx,
            cy,
            u,
            v,
            radius,
            angle,
        });
    } else {
        line(l, cx + 2, cy, u + 2, v, 0xffc28f51);
        line(l, cx, cy, u, v, 0xff231d17);
        line(l, cx + 1, cy, u + 1, v, 0xff5b2b1c);
        round(l, cx - 18, bottom - 7, 36, 13, 6, INK);
    }
    l.caja(x, bottom, w, 6, GLASS);
}
pub fn preview(l: &mut Lienzo, x: i32, y: i32, w: i32, h: i32, iu: &Interfaz) {
    metal(l, x, y, w, h);
    let mw = (w - 30) / 2;
    recess(l, x + 7, y + 9, w - 14, h - 18);
    for i in 0..2 {
        meter(
            l,
            x + 12 + i * (mw + 6),
            y + 15,
            mw,
            h - 31,
            iu.vu[i as usize],
            if i == 0 { "L" } else { "R" },
        )
    }
}
fn digits(l: &mut Lienzo, mut x: i32, y: i32, s: &str) {
    let dim = 0xff183139;
    for c in s.chars() {
        if c == ':' {
            for k in [6, 15] {
                l.caja(x + 1, y + k, 3, 3, CYAN)
            }
            x += 7;
            continue;
        }
        let bits =
            [63, 6, 91, 79, 102, 109, 125, 7, 127, 111][c.to_digit(10).unwrap_or(0) as usize];
        for (j, (u, v, w, h)) in [
            (2, 0, 9, 2),
            (11, 2, 2, 8),
            (11, 13, 2, 8),
            (2, 21, 9, 2),
            (0, 13, 2, 8),
            (0, 2, 2, 8),
            (2, 10, 9, 3),
        ]
        .into_iter()
        .enumerate()
        {
            let on = bits & (1 << j) != 0;
            if on {
                l.caja(x + u - 1, y + v - 1, w + 2, h + 2, 0xff16535b)
            }
            l.caja(x + u, y + v, w, h, if on { CYAN } else { dim })
        }
        x += 16
    }
}
struct Layout {
    split: i32,
    base: i32,
    rows: usize,
    start: usize,
    key: i32,
}
impl Layout {
    fn new(w: i32, h: i32, r: &Reproductor) -> Self {
        let split = (w * 59 / 100).max(307);
        let base = h - 87;
        let rows = ((base - 88) / 24).max(1) as usize;
        let start = r.first(rows);
        Self {
            split,
            base,
            rows,
            start,
            key: ((split - 30) / 5).min(82),
        }
    }
}
fn keycap(l: &mut Lienzo, x: i32, y: i32, w: i32, index: i32, active: bool) {
    let c = if active { CYAN } else { 0xffe9eded };
    round(l, x, y, w - 2, 38, 4, 0xff777d80);
    round(l, x, y - 1, w - 2, 37, 4, 0xff181c1f);
    grad(l, x + 2, y + 1, w - 6, 31, 0xff596066, 0xff24292f);
    l.caja(x + 3, y + 1, w - 8, 1, 0xff879096);
    let cx = x + (w - 2) / 2;
    let cy = y + 15;
    match index {
        0 | 4 => {
            let d = if index == 0 { -1 } else { 1 };
            triangle(l, cx, cy, d, c);
            l.caja(cx + d * 7 - 1, cy - 6, 2, 13, c)
        }
        1 => triangle(l, cx + 1, cy, 1, c),
        2 => {
            for j in [-5, 2] {
                l.caja(cx + j, cy - 6, 4, 13, c)
            }
        }
        _ => l.caja(cx - 5, cy - 5, 11, 11, c),
    }
    if active {
        l.caja(cx - 9, y + 27, 18, 3, 0xff20626a);
        l.caja(cx - 8, y + 28, 16, 1, CYAN)
    }
}
pub fn draw(l: &mut Lienzo, r: &Reproductor, iu: &Interfaz) {
    let (w, h) = iu.tam;
    let Layout {
        split,
        base,
        rows,
        start,
        key,
    } = Layout::new(w, h, r);
    let es = iu.idioma == Idioma::Es;
    metal(l, 0, 0, w, h);
    for x in [9, w - 10] {
        for y in [10, h - 11] {
            screw(l, x, y)
        }
    }
    for (i, v) in [9, 16, 11, 20, 13, 7].into_iter().enumerate() {
        l.caja(20 + 4 * i as i32, 22 - v / 2, 3, v, 0xffe35417)
    }
    label(l, 50, 10, "WTune", 2, INK, 137, None);
    label(l, 137, 16, "HI-FI   /   WT-01", 1, INK, w - 120, None);
    for i in 0..((w - 470) / 6).max(0) {
        let x = 257 + i * 6;
        l.caja(x, 16, 3, 14, 0xfff0f2f1);
        l.caja(x, 15, 3, 14, 0xff54585b)
    }
    for i in 0..3 {
        l.caja(w - 83, 17 + i * 5, 12, 2, INK)
    }
    label(
        l,
        w - 64,
        15,
        if es { "MENÚ" } else { "MENU" },
        1,
        INK,
        w,
        None,
    );
    let x = 17;
    let top = 45;
    let dh = (h - 231).clamp(105, 124);
    let dw = split - x - 5;
    recess(l, x, top, dw, dh);
    let size = (dh - 16).min(96);
    let ax = x + 10;
    let ay = top + (dh - size) / 2;
    let item = r.actual.and_then(|i| r.lista.get(i));
    let cover = item.map(|e| iu.caratulas.track(&e.ruta));
    if let Some(Estado::Lista(img)) = cover {
        let src = img.ancho.max(img.alto);
        let a = img.ancho * size as usize / src;
        let b = img.alto * size as usize / src;
        for j in 0..b {
            for i in 0..a {
                l.caja(
                    ax + (size - a as i32) / 2 + i as i32,
                    ay + (size - b as i32) / 2 + j as i32,
                    1,
                    1,
                    img.px[(j * img.alto / b) * img.ancho + i * img.ancho / a],
                )
            }
        }
    } else {
        paisaje(l, ax, ay, size, size, iu.skins.tema);
    }
    let tx = ax + size + 13;
    let end = x + dw - 12;
    let status = t(
        iu.idioma,
        if !r.hay_cancion() {
            T::Parado
        } else if r.pausa {
            T::Pausa
        } else if iu.rapido {
            T::Rapido
        } else {
            T::Sonando
        },
    );
    let lit = if r.sonando() { CYAN } else { AMBAR };
    round(l, tx, ay + 4, 6, 6, 3, lit);
    label(l, tx + 12, ay, status, 0, lit, end - 46, None);
    right(
        l,
        end,
        ay,
        &format!("TR {:02}", r.actual.map_or(0, |i| i + 1)),
        0,
        DIM,
    );
    let title = item.map_or("WTune", |e| e.nombre.as_str());
    label(l, tx, ay + 15, title, 2, ICE, end, Some(iu.ms));
    if let Some(f) = item.and_then(|e| e.ficha.as_ref()) {
        let sub = [&f.autor, &f.juego, &f.sistema, &f.formato]
            .into_iter()
            .map(String::as_str)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("  /  ");
        label(l, tx, ay + 39, &sub, 0, DIM, end, Some(iu.ms))
    }
    let sec = r.segundos().max(0.) as u64;
    let time = format!("{:02}:{:02}", sec / 60, sec % 60);
    digits(l, tx, ay + size - 30, &time);
    let vx = tx + width_clock(&time) + 8;
    if end - vx > 30 {
        visual(l, r, iu, vx, ay + size - 30, end - vx, 23, CYAN)
    }
    let total = r.actual.and_then(|i| r.dura(i));
    let f = total.map_or(0., |s| (r.segundos() / s.max(0.001)).clamp(0., 1.));
    l.caja(tx, ay + size - 1, end - tx, 2, 0xff253c45);
    l.caja(tx, ay + size - 1, ((end - tx) as f64 * f) as i32, 2, ORANGE);
    let my = top + dh + 12;
    let mh = base - my;
    recess(l, x, my, dw, mh);
    let mw = (dw - 22) / 2;
    for i in 0..2 {
        meter(
            l,
            x + 7 + i * (mw + 8),
            my + 7,
            mw,
            mh - 16,
            iu.vu[i as usize],
            if i == 0 { "L" } else { "R" },
        )
    }
    let q = split + 7;
    let end = w - 17;
    recess(l, q, top, end - q, base - top);
    let qx = q + 12;
    label(
        l,
        qx,
        top + 12,
        if es { "PISTAS" } else { "TRACKS" },
        1,
        ICE,
        end - 45,
        None,
    );
    let sx = end - 106;
    round(
        l,
        sx,
        top + 7,
        60,
        21,
        5,
        if r.shuffle.enabled { CYAN } else { 0xff253847 },
    );
    center(
        l,
        sx + 30,
        top + 11,
        if es { "RANDOM" } else { "SHUFFLE" },
        0,
        if r.shuffle.enabled { GLASS } else { ICE },
    );
    right(
        l,
        end - 13,
        top + 12,
        &format!("{:02}", r.lista.len()),
        1,
        CYAN,
    );
    l.caja(qx, top + 31, end - qx - 12, 1, 0xff263940);
    if r.lista.is_empty() && iu.con_biblioteca {
        label(
            l,
            qx,
            top + 49,
            if es { "Sin pistas" } else { "No tracks" },
            1,
            ICE,
            end - 10,
            None,
        );
        label(
            l,
            qx,
            top + 72,
            if es {
                "A / Enter   Biblioteca"
            } else {
                "A / Enter   Library"
            },
            0,
            CYAN,
            end - 10,
            None,
        );
    }
    let end = if r.lista.len() > rows { end - 10 } else { end };
    for (i, e) in r.lista.iter().enumerate().skip(start).take(rows) {
        let yy = top + 37 + (i - start) as i32 * 24;
        let active = r.actual == Some(i) && r.hay_cancion();
        let sel = r.cursor == i;
        if sel {
            l.caja(q + 6, yy, end - q - 12, 23, 0xff16313b);
            l.caja(q + 6, yy, 2, 23, CYAN)
        }
        let c = if active {
            CYAN
        } else if e.fallo.is_some() {
            ORANGE
        } else {
            ICE
        };
        if active && r.sonando() {
            triangle(l, qx + 7, yy + 11, 1, CYAN)
        } else {
            label(
                l,
                qx,
                yy + 5,
                &format!("{:02}", i + 1),
                0,
                DIM,
                qx + 22,
                None,
            )
        }
        label(
            l,
            qx + 24,
            yy + 5,
            &e.nombre,
            if sel { 4 } else { 3 },
            c,
            end - 52,
            sel.then_some(iu.ms),
        );
        right(
            l,
            end - 13,
            yy + 5,
            &if e.fallo.is_some() {
                "!".into()
            } else {
                r.dura(i).map(reloj).unwrap_or("--:--".into())
            },
            0,
            if active { CYAN } else { DIM },
        )
    }
    if base - 82 - (r.lista.len().min(rows) as i32) * 24 >= 33 {
        l.caja(qx, base - 32, end - qx - 12, 1, 0xff263940);
        label(l, qx, base - 25, "STEREO", 0, DIM, end - 80, None);
        right(
            l,
            end - 13,
            base - 25,
            &format!("{:.1} kHz", HZ as f32 / 1000.),
            0,
            DIM,
        );
    }
    let ky = base + 22;
    for i in 0..5 {
        keycap(
            l,
            x + i * key,
            ky,
            key,
            i,
            match i {
                1 => r.sonando(),
                2 => r.pausa,
                3 => !r.hay_cancion(),
                _ => false,
            },
        )
    }
    let rep = match r.repetir {
        Repetir::No => "OFF",
        Repetir::Una => "1",
        Repetir::Todas => "ALL",
    };
    let rx = w - 164;
    if w >= 550 {
        center(
            l,
            rx - 45,
            base + 17,
            if es { "VISOR" } else { "DISPLAY" },
            0,
            INK,
        );
        round(l, rx - 71, base + 33, 52, 25, 4, INK);
        if iu.con_barras {
            for (i, ht) in [5, 9, 13, 6, 11, 8, 4].into_iter().enumerate() {
                l.caja(rx - 58 + i as i32 * 4, base + 52 - ht, 3, ht, CYAN)
            }
        } else {
            for j in 0..29 {
                let pos = |n: i32| base + 45 + ((n as f32 * 0.43).sin() * 6.) as i32;
                line(l, rx - 60 + j, pos(j), rx - 59 + j, pos(j + 1), CYAN)
            }
        }
    }
    label(
        l,
        rx,
        base + 17,
        if es { "REPETIR" } else { "REPEAT" },
        0,
        INK,
        w,
        None,
    );
    round(l, rx, base + 33, 51, 25, 4, INK);
    center(
        l,
        rx + 25,
        base + 39,
        rep,
        1,
        if rep == "OFF" { SILVER } else { CYAN },
    );
    let knob = w - 59;
    dial(l, knob, base + 40, 28, iu.volumen as i32);
    center(l, knob, h - 18, &format!("VOL  {}%", iu.volumen), 0, INK);
    label(
        l,
        x + 4,
        h - 20,
        if es {
            "B  Convertir    X  Pausa    L1/R1  Pista    L3  Pantalla    Start  Menú"
        } else {
            "B  Convert    X  Pause    L1/R1  Track    L3  Display    Start  Menu"
        },
        0,
        INK,
        rx,
        None,
    )
}
fn width_clock(s: &str) -> i32 {
    s.len() as i32 * 16 - 9
}
pub(super) fn track_at(iu:&Interfaz,r:&Reproductor,x:i32,y:i32)->Option<usize>{
    let (w,h)=iu.tam;
    let g=Layout::new(w,h,r);
    if !(g.split+13..w-23).contains(&x) || !(82..g.base).contains(&y){return None}
    let row=((y-82)/24) as usize;
    (row<g.rows && g.start+row<r.lista.len()).then_some(g.start+row)
}

pub fn click(
    iu: &mut Interfaz,
    r: &mut Reproductor,
    aj: &mut Ajustes,
    x: i32,
    y: i32,
) -> Option<Orden> {
    let (w, h) = iu.tam;
    let Layout {
        split,
        base,
        key, ..
    } = Layout::new(w, h, r);
    if (w - 123..w - 63).contains(&x) && (52..73).contains(&y) {
        aj.toggle_shuffle(r);
        return None;
    }
    if y < 42 {
        return Some(Orden::Menu);
    }
    if x >= split + 13 && x < w - 23 && y >= 82 && y < base {
        if r.lista.is_empty() && iu.con_biblioteca {
            return Some(Orden::Tocar);
        }
        if let Some(i)=track_at(iu,r,x,y) {
            r.cursor=i;
            return Some(Orden::Tocar);
        }
    }
    if (base + 20..base + 60).contains(&y) && (17..17 + 5 * key).contains(&x) {
        return match (x - 17) / key {
            0 => Some(Orden::Anterior),
            1 if !r.sonando() => Some(Orden::Pausa),
            2 if r.hay_cancion() => Some(Orden::Pausa),
            3 => Some(Orden::Parar),
            4 => Some(Orden::Siguiente),
            _ => None,
        };
    }
    if w >= 550 && (w - 235..w - 183).contains(&x) && (base + 33..base + 58).contains(&y) {
        iu.con_barras = !iu.con_barras;
        aj.barras = iu.con_barras;
        aj.cambiado = true;
        return None;
    }
    if (w - 164..w - 113).contains(&x) && (base + 33..base + 58).contains(&y) {
        return Some(Orden::Repetir);
    }
    let dx = x - (w - 59);
    let dy = base + 40 - y;
    if (4..=36 * 36).contains(&(dx * dx + dy * dy)) {
        let v = (((dx as f32).atan2(dy as f32) / 4.7 + 0.5) * 100.)
            .round()
            .clamp(0., 100.) as i32;
        iu.cambiar_volumen(aj, v - iu.volumen as i32, Instant::now());
        iu.aviso_de_volumen = None
    }
    None
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hd_pivot_is_fixed() {
        let mut reference = Vec::new();
        for n in 0..=100 {
            let mut px = vec![0xffffefb8; 440 * 340];
            let angle = (n as f32 - 50.) * 0.0204;
            Needle {
                radius: 102,
                angle: 1.02,
                cx: 110,
                cy: 155,
                u: 110 + (angle.sin() * 108.) as i32,
                v: 155 - (angle.cos() * 108.) as i32,
            }
            .draw(&mut px, 440);
            let base = &px[304 * 440..];
            if n == 0 {
                reference = base.to_vec();
            }
            assert!(reference == base);
            assert!(px[303 * 440 + 206..303 * 440 + 234]
                .iter()
                .any(|c| (*c >> 16 & 255) < 128));
        }
    }
    #[test]
    fn needle_stays_under_cap() {
        for (w, h) in [(122, 85), (131, 55), (166, 112), (214, 166), (220, 245)] {
            let mut l = Lienzo::nuevo(w as usize, (h + 6) as usize);
            meter(&mut l, 0, 0, w, h, 0., "L");
            let base = l.px[(h - 7) as usize * l.ancho..].to_vec();
            for level in 0..=50 {
                meter(&mut l, 0, 0, w, h, level as f32 / 250., "L");
                assert_eq!(
                    &l.px[(h - 7) as usize * l.ancho..],
                    base.as_slice(),
                    "w={w} h={h} level={level}"
                );
                let row = (h - 8) as usize * l.ancho;
                let needle: Vec<_> = l.px[row..row + l.ancho]
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| **p >> 16 & 255 < 125)
                    .map(|(x, _)| x as i32)
                    .collect();
                assert!(needle.iter().any(|x| (*x - w / 2).abs() < 11));
            }
        }
    }
    #[test]
    fn stereo() {
        let mut v = [0.; 2];
        medir(&mut v, &[16384, 0].repeat(HZ as usize));
        assert!((v[0] - 0.5).abs() < 0.001 && v[1] == 0.);
        medir(&mut v, &[0, -8192].repeat(HZ as usize));
        assert!(v[0] < 0.02 && (v[1] - 0.25).abs() < 0.001)
    }
}

fn triangle(l: &mut Lienzo, x: i32, y: i32, dir: i32, c: u32) {
    for a in 0..10 {
        let d = (10 - a) * 2 / 3;
        l.caja(x + (a - 4) * dir, y - d, 1, d * 2 + 1, c)
    }
}

pub(super) fn scrollbar(iu: &Interfaz, r: &Reproductor) -> mouse::Bar {
    let g = Layout::new(iu.tam.0, iu.tam.1, r);
    mouse::Bar::new(
        iu.tam.0 - 27,
        82,
        g.rows as i32 * 24,
        g.rows,
        r.lista.len(),
        g.start,
    )
}

#[cfg(test)]
mod fullscreen_tests {
    use super::*;
    #[test]
    fn composed_needles_are_clipped_and_stereo() {
        for (w,h) in [(166,116),(214,166),(260,212),(220,245)] {
            let mut l=Lienzo::nuevo((w+20) as usize,(h+20) as usize);
            l.hd=true;
            let mut buf=Vec::new();
            let mut base=Vec::new();
            let mut previous=0;
            for step in 0..=40 {
                l.agujas.clear();
                l.rotulos.clear();
                meter(&mut l,10,10,w,h,step as f32/100.,"L");
                assert!(l.agujas[0].u>=previous);
                previous=l.agujas[0].u;
                super::super::hd::compose(&l,&mut buf,false);
                let from=4*l.ancho*(10+h-7) as usize;
                if step==0 {base=buf[from..].to_vec();}
                assert_eq!(&buf[from..],base.as_slice());
            }
        }
        let mut v=[0.;2];
        medir(&mut v,&[8192,0].repeat(44100));
        assert!((v[0]-0.25).abs()<0.001 && v[1]==0.);
    }
}
