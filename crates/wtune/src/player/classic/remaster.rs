//! Classic HD. Geometría en unidades del original, trazo y letras a resolución de salida.
use super::*;
const FACE: u32 = 0xff353542;
const EDGE: u32 = 0xff13131c;
const LIGHT: u32 = 0xffcdd2dd;
const GOLD: u32 = 0xffffd66b;
const GREEN: u32 = 0xff5dff62;
const LCD: u32 = 0xff060b0a;
struct Surface {
    l: Lienzo,
    z: i32,
}
impl Surface {
    fn new(w: i32, h: i32, z: i32) -> Self {
        let mut l = Lienzo::nuevo((w * z) as usize, (h * z) as usize);
        l.limpiar(FACE);
        Self { l, z }
    }
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        let z = self.z;
        self.l.caja(x * z, y * z, w * z, h * z, c)
    }
    fn bevel(&mut self, x: i32, y: i32, w: i32, h: i32, raised: bool) {
        let z = self.z;
        let (a, b) = if raised {
            (0xfff1f5ff, 0xff566170)
        } else {
            (EDGE, 0xff9a9ba8)
        };
        self.l.marco(x * z, y * z, w * z, h * z, 1, EDGE);
        for j in 1..=z {
            self.l.caja(x * z + j, y * z + j, w * z - 2 * j, 1, a);
            self.l.caja(x * z + j, y * z + j, 1, h * z - 2 * j, a);
            self.l
                .caja(x * z + j, (y + h) * z - 1 - j, w * z - 2 * j, 1, b);
            self.l
                .caja((x + w) * z - 1 - j, y * z + j, 1, h * z - 2 * j, b);
        }
    }
    fn button(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let z = self.z;
        for j in 0..h * z {
            self.l.caja(
                x * z,
                y * z + j,
                w * z,
                1,
                mix(0xffe6edf2, 0xff97a8b9, 230 * j / (h * z)),
            );
        }
        self.bevel(x, y, w, h, true);
    }
    fn text(&mut self, x: i32, cy: i32, w: i32, sz: i32, s: &str, color: u32, center: bool) {
        let z = self.z;
        let sizes = [8i32, 12, 14, 16, 18, 21, 24, 28];
        let id = sizes
            .iter()
            .enumerate()
            .min_by_key(|(_, n)| (**n - sz * z).abs())
            .unwrap()
            .0;
        let glyph = |c: char| {
            let n = if (32..=255).contains(&(c as usize)) {
                c as usize
            } else {
                63
            };
            let off = (id * 224 + n - 32) * 1025;
            &include_bytes!("../../classic.bin")[off..off + 1025]
        };
        let mut left = x * z;
        let right = ((x + w) * z).min(self.l.ancho as i32);
        if center {
            left += ((w * z - s.chars().map(|c| glyph(c)[0] as i32).sum::<i32>()) / 2).max(0);
        }
        let top = cy * z - (sizes[id] * 6 + 5) / 10;
        for c in s.chars() {
            let g = glyph(c);
            if left + g[0] as i32 > right {
                break;
            }
            for j in 0..32i32 {
                let py = top + j;
                if py < 0 || py >= self.l.alto as i32 {
                    continue;
                }
                for k in 0..(g[0] as i32 + 2).min(32).min(right - left) {
                    let a = g[(1 + j * 32 + k) as usize];
                    if a > 0 && left + k >= 0 {
                        let p = py as usize * self.l.ancho + (left + k) as usize;
                        self.l.px[p] = mix(self.l.px[p], color, a as i32);
                    }
                }
            }
            left += g[0] as i32;
        }
    }
    fn header(&mut self, w: i32, name: &str, span: i32) {
        let left = (w - span) / 2;
        self.rect(0, 0, w, 14, 0xff282835);
        for x in [9, w - left + 3] {
            self.rect(x, 5, left - 12, 5, EDGE);
            self.rect(x, 6, left - 12, 1, 0xffffeca2);
            self.rect(x, 8, left - 12, 1, 0xffce993e);
        }
        self.text(left, 7, span, 8, name, WHITE, true);
    }
    fn transport(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let z = self.z;
        for i in 0..5 {
            let bx = x + i * w;
            self.button(bx, y, w, h);
            let cx = (bx + w / 2) * z;
            let cy = (y + h / 2) * z;
            let radius = h * z * 27 / 100;
            let bar = (radius / 3).max(1);
            match i {
                2 => {
                    for j in [-1, 1] {
                        self.l.caja(
                            cx + j * radius / 2 - bar / 2,
                            cy - radius,
                            bar,
                            2 * radius,
                            EDGE,
                        )
                    }
                }
                3 => self.l.caja(
                    cx - radius + 1,
                    cy - radius + 1,
                    2 * radius - 2,
                    2 * radius - 2,
                    EDGE,
                ),
                _ => {
                    let d = if i == 0 { -1 } else { 1 };
                    for yy in -radius..=radius {
                        let width = (radius - yy.abs()) * 3 / 2;
                        let p = cx - d * (radius * 2 / 3);
                        self.l
                            .caja(if d == 1 { p } else { p - width }, cy + yy, width, 1, EDGE);
                    }
                    if i != 1 {
                        self.l.caja(
                            cx + d * radius - bar / 2,
                            cy - radius,
                            bar,
                            radius * 2,
                            EDGE,
                        );
                    }
                }
            }
        }
    }
}
pub fn panel(r: &Reproductor, iu: &Interfaz, z: i32) -> Lienzo {
    let mut b = Surface::new(275, 116, z);
    b.header(275, "WINAMP", 48);
    b.rect(17, 21, 86, 44, LCD);
    b.bevel(17, 21, 86, 44, false);
    b.text(
        21,
        33,
        13,
        9,
        if r.sonando() {
            ">"
        } else if r.pausa {
            "II"
        } else {
            "-"
        },
        GREEN,
        true,
    );
    b.text(34, 33, 66, 13, &reloj(r.segundos()), GREEN, true);
    visual(&mut b.l, r, iu, 22 * z, 44 * z, 76 * z, 17 * z, GREEN);
    b.rect(107, 21, 158, 15, LCD);
    b.bevel(107, 21, 158, 15, false);
    let entry = r.actual.and_then(|i| r.lista.get(i));
    let name = entry.map_or("WTUNE", |e| &e.nombre);
    b.text(111, 28, 150, 8, &name.to_uppercase(), GREEN, false);
    b.text(108, 46, 76, 7, "44.1 kHz    16 BIT", LIGHT, false);
    b.text(182, 46, 49, 7, "STEREO", GREEN, true);
    b.text(234, 46, 30, 7, "PCM", LIGHT, true);
    b.rect(108, 59, 66, 8, EDGE);
    let v = iu.volumen as i32 * 54 / 100;
    for i in 0..64 {
        b.rect(109 + i, 60, 1, 6, mix(0xffc65813, GOLD, i * 4));
    }
    b.button(107 + v, 57, 14, 12);
    for i in [4, 7, 10] {
        b.rect(107 + v + i, 61, 1, 4, EDGE);
    }
    b.text(178, 63, 38, 7, &format!("{}%", iu.volumen), WHITE, true);
    for (x, s) in [(219, "EQ"), (242, "PL")] {
        b.button(x, 56, 23, 13);
        b.text(x, 62, 23, 7, s, EDGE, true);
    }
    b.rect(16, 72, 248, 10, EDGE);
    b.bevel(16, 72, 248, 10, false);
    let pos = r
        .actual
        .and_then(|i| r.dura(i))
        .map_or(0., |s| (r.segundos() / s.max(0.01)).clamp(0., 1.));
    let x = 17 + (pos * 217.) as i32;
    b.rect(x, 73, 28, 8, GOLD);
    b.bevel(x, 73, 28, 8, true);
    b.transport(16, 88, 23, 18);
    b.button(136, 89, 22, 16);
    b.text(136, 97, 22, 8, "M", EDGE, true);
    b.button(164, 89, 46, 16);
    b.text(164, 97, 46, 7, "SHUFFLE", EDGE, true);
    if r.shuffle.enabled{b.rect(168,101,38,2,0xff008636);}
    b.button(210, 89, 28, 16);
    b.text(
        210,
        97,
        28,
        7,
        match r.repetir {
            Repetir::No => "REP",
            Repetir::Una => "1",
            Repetir::Todas => "ALL",
        },
        EDGE,
        true,
    );
    if r.repetir != Repetir::No {
        b.rect(214, 101, 20, 1, 0xff008636);
    }
    for j in 0..18 * z {
        let n = j % (9 * z);
        let x = (if j < 9 * z { 258 } else { 256 }) * z - n / 2;
        b.l.caja(
            x,
            88 * z + j,
            if j < 9 * z {
                n * 2 / 3 + 1
            } else {
                (9 * z - n) * 2 / 3 + 1
            },
            1,
            GOLD,
        );
    }
    b.bevel(0, 0, 275, 116, true);
    b.l
}
fn equal(iu: &Interfaz, z: i32) -> Lienzo {
    let mut b = Surface::new(275, 116, z);
    b.header(275, "WINAMP EQUALIZER", 98);
    for (x, w, t) in [
        (12, 28, if iu.eq.on { "ON" } else { "OFF" }),
        (40, 34, "AUTO"),
        (215, 49, "PRESETS"),
    ] {
        b.button(x, 17, w, 14);
        b.text(x, 24, w, 7, t, EDGE, true);
    }
    if iu.eq.on {
        b.rect(16, 28, 20, 1, 0xff0a9126);
    }
    b.rect(85, 16, 115, 19, LCD);
    for i in 0..10 {
        b.rect(88 + i * 12, 18, 1, 15, 0xff193638);
    }
    b.rect(86, 25, 113, 1, 0xff516467);
    for i in 0..108 * z {
        let n = (i / (12 * z)) as usize;
        let t = i % (12 * z);
        let db = iu.eq.db[n + 1] as i32 * (12 * z - t) + iu.eq.db[n + 2] as i32 * t;
        b.l.caja(88 * z + i, 25 * z - db / 21, 1, z, GREEN);
    }
    for (v, s) in [(42, "+12 dB"), (69, "0 dB"), (95, "-12 dB")] {
        b.text(39, v, 35, 7, s, GOLD, true);
    }
    for (i, &x) in SLIDERS.iter().enumerate() {
        b.rect(x + 4, 39, 6, 61, EDGE);
        b.rect(x + 5, 40, 4, 59, GOLD);
        b.rect(x + 5, 40, 1, 59, 0xffaa7c2d);
        let y = 64 - iu.eq.db[i] as i32 * 26 / 12;
        b.button(x, y, 14, 11);
        b.rect(x + 4, y + 4, 6, 1, EDGE);
        b.rect(x + 4, y + 6, 6, 1, EDGE);
        if iu.eq_focus == Some(i) {
            b.l.marco((x - 1) * z, 37 * z, 16 * z, 65 * z, z, GREEN);
        }
        let s = [
            "PREAMP", "60", "170", "310", "600", "1K", "3K", "6K", "12K", "14K", "16K",
        ][i];
        b.text(
            if i == 0 { 7 } else { x - 2 },
            107,
            if i == 0 { 42 } else { 18 },
            6,
            s,
            WHITE,
            true,
        );
    }
    b.bevel(0, 0, 275, 116, true);
    b.l
}
pub(super) fn draw(l: &mut Lienzo, r: &Reproductor, iu: &Interfaz, g: &Layout, a: &Amp) {
    let z = g.zoom;
    detail::native(l, panel(r, iu, z), g.x, g.y);
    detail::native(l, equal(iu, z), g.x, g.eq_y());
    let (x, y, w, h) = (g.px, g.y, g.pw, g.ph);
    l.caja(x, y, w, h, FACE);
    l.caja(x + 9, y + 19, w - 29, h - 57, a.1[2]);
    let mut head = Surface::new(w, 20, iu.detalle);
    head.header(w, "WINAMP PLAYLIST", 108);
    head.bevel(0, 0, w, 19, true);
    detail::native(l, head.l, x, y);
    l.caja(x + w - 16, y + 20, 10, h - 58, EDGE);
    let mut foot = Surface::new(w, 38, iu.detalle);
    for (bx, s) in [(4, "ADD"), (67, "SEL"), (97, "M"), (w - 41, "LIST")] {
        if bx + 28 <= w - 147 || bx == w - 41 {
            foot.button(bx, 9, if s == "LIST" { 37 } else { 28 }, 20);
            foot.text(bx, 19, if s == "LIST" { 37 } else { 28 }, 8, s, EDGE, true);
        }
    }
    foot.transport(w - 146, 21, 9, 14);
    foot.rect(w - 146, 3, 101, 16, LCD);
    let total = r
        .actual
        .and_then(|i| r.dura(i))
        .map(reloj)
        .unwrap_or_else(|| "--:--".into());
    foot.text(
        w - 146,
        11,
        101,
        9,
        &format!("{} / {}", reloj(r.segundos()), total),
        GREEN,
        true,
    );
    detail::native(l, foot.l, x, y + h - 38);
}
