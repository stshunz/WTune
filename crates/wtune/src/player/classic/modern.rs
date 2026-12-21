//! Adaptación del atlas de Winamp Modern 5.66. Ningún script del WAL se ejecuta.
use super::*;
const BLUE: u32 = 0xff89edff;
const DARK: u32 = 0xff101c32;
const KNOBS: [i32; 11] = [106, 158, 176, 194, 212, 230, 248, 266, 284, 302, 320];

fn paste(
    l: &mut Lienzo,
    a: &Amp,
    key: &str,
    (sx, sy, w, h): (usize, usize, usize, usize),
    x: usize,
    y: usize,
) {
    for j in 0..h.min(l.alto.saturating_sub(y)) {
        for i in 0..w.min(l.ancho.saturating_sub(x)) {
            if let Some(c) = a.pixel(key, sx + i, sy + j) {
                let p = (y + j) * l.ancho + x + i;
                l.px[p] = mix(l.px[p], c, (c >> 24) as i32);
            }
        }
    }
}
fn shell() -> Lienzo {
    let mut b = Lienzo::nuevo(354, 149);
    b.limpiar(0xff0c101c);
    round(&mut b, 0, 0, 354, 146, 7, 0xff8392aa);
    for j in 1..24 {
        b.caja(3, j, 348, 1, mix(0xfff4f6fb, 0xff8995ab, j * 10));
    }
    b.caja(2, 22, 350, 1, 0xff545d74);
    for i in 0..3 {
        b.caja(322 + i * 9, 9, 5, 5, 0xff485775);
    }
    b
}
pub fn panel(a: &Amp, r: &Reproductor, iu: &Interfaz) -> Lienzo {
    let mut b = shell();
    paste(&mut b, a, "chassis", (0, 0, 354, 126), 0, 23);
    paste(&mut b, a, "display", (0, 0, 307, 67), 23, 28);
    paste(&mut b, a, "display", (0, 84, 60, 59), 27, 32);
    for dx in (87..266).step_by(60) {
        paste(
            &mut b,
            a,
            "display",
            (60, 84, (266 - dx).min(60), 59),
            dx,
            32,
        );
    }
    paste(&mut b, a, "display", (243, 84, 60, 59), 266, 32);
    b.caja(30, 69, 294, 1, 0xff536f9e);
    visual(&mut b, r, iu, 184, 39, 132, 25, BLUE);
    let pos = r
        .actual
        .and_then(|i| r.dura(i))
        .map_or(0., |d| (r.segundos() / d.max(0.01)).clamp(0., 1.));
    round(&mut b, 15, 101, 140, 6, 3, DARK);
    round(&mut b, 16, 102, (138. * pos) as i32, 4, 2, 0xff4b99e8);
    paste(&mut b, a, "transport", (0, 0, 149, 29), 7, 114);
    paste(&mut b, a, "transport", (0, 40, 149, 29), 7, 114);
    round(&mut b, 183, 101, 125, 7, 3, DARK);
    let v = 120 * iu.volumen as i32 / 100;
    round(&mut b, 185, 102, v, 5, 2, 0xff3872b4);
    round(&mut b, 182 + v, 99, 8, 11, 3, WHITE);
    round(
        &mut b,
        167,
        119,
        84,
        19,
        6,
        if r.repetir == Repetir::No {
            0xff445067
        } else {
            0xff214f8c
        },
    );
    round(&mut b,257,119,86,19,6,if r.shuffle.enabled{0xff214f8c}else{0xff445067});
    b
}
fn eq(a: &Amp, iu: &Interfaz) -> Lienzo {
    let mut b = shell();
    for j in 23..145 {
        b.caja(2, j, 350, 1, mix(0xffe6ebf5, 0xff8f9db6, (j - 23) * 2));
    }
    paste(&mut b, a, "equalizer", (0, 0, 318, 89), 18, 31);
    round(&mut b, 22, 47, 70, 23, 5, DARK);
    b.caja(98, 110, 236, 10, 0xff8993a5);
    for (j, w) in [20, 33, 49].into_iter().enumerate() {
        paste(
            &mut b,
            a,
            "eqbuttons",
            (8, 21 + j * 14, w, 9),
            34,
            78 + j * 14,
        );
    }
    round(
        &mut b,
        59,
        79,
        7,
        7,
        3,
        if iu.eq.on { 0xff45ffff } else { DARK },
    );
    for (i, &cx) in KNOBS.iter().enumerate() {
        let y = 71 - iu.eq.db[i] as i32 * 28 / 12;
        if iu.eq_focus == Some(i) {
            b.marco(cx - 8, 31, 17, 80, 2, 0xff2073be);
        }
        paste(
            &mut b,
            a,
            "thumb",
            (if iu.eq_drag == Some(i) { 18 } else { 0 }, 0, 13, 23),
            (cx - 6) as usize,
            (y - 11) as usize,
        );
    }
    b
}
pub(super) fn draw(l: &mut Lienzo, r: &Reproductor, iu: &Interfaz, a: &Amp, g: &Layout) {
    let (x, y, w, h) = (g.x, g.y, g.w, g.h);
    let tx = |u: i32| x + u * w / 354;
    let ty = |v: i32| y + v * h / 149;
    let ey = |v: i32| g.eq_y() + v * h / 149;
    detail::bitmap(l, &panel(a, r, iu), x, y, w, h);
    detail::bitmap(l, &eq(a, iu), x, g.eq_y(), w, h);
    let title = r
        .actual
        .and_then(|i| r.lista.get(i))
        .map_or("WTune", |e| &e.nombre);
    let total = r
        .actual
        .and_then(|i| r.dura(i))
        .map(reloj)
        .unwrap_or_else(|| "--:--".into());
    let time = format!("{} / {}", reloj(r.segundos()), total);
    let small = w < 300;
    label(
        l,
        tx(12),
        ty(11) - 6,
        "WINAMP   MODERN",
        1,
        DARK,
        tx(318),
        None,
    );
    label(
        l,
        tx(36),
        ty(51) - 7,
        &time,
        if small { 0 } else { 1 },
        WHITE,
        tx(181),
        None,
    );
    label(
        l,
        tx(35),
        ty(80) - 7,
        title,
        if small { 0 } else { 4 },
        WHITE,
        tx(320),
        Some(iu.ms),
    );
    label(
        l,
        tx(169),
        ty(128) - 6,
        match r.repetir {
            Repetir::No => " REP OFF",
            Repetir::Una => " REP 1",
            Repetir::Todas => " REP ALL",
        },
        0,
        WHITE,
        tx(251),
        None,
    );
    label(l,tx(264),ty(128)-6,if r.shuffle.enabled{"SHUF ON"}else{"SHUF OFF"},0,if r.shuffle.enabled{BLUE}else{WHITE},tx(344),None);
    right(
        l,
        tx(309),
        ty(11) - 6,
        &format!("VOL  {}%", iu.volumen),
        0,
        DARK,
    );
    label(l, tx(10), ey(11) - 6, "EQUALIZER", 1, DARK, tx(170), None);
    let i = iu.eq_focus.or(iu.eq_drag).unwrap_or(0);
    right(
        l,
        tx(309),
        ey(11) - 6,
        &format!("{}  {:+} dB", NAMES[i], iu.eq.db[i]),
        0,
        DARK,
    );
    label(
        l,
        tx(28),
        ey(58) - 6,
        if iu.eq.on { "EQ ON" } else { "EQ OFF" },
        0,
        BLUE,
        tx(97),
        None,
    );
    label(l, tx(76), ey(132) - 6, "PREAMP", 0, DARK, tx(144), None);
    for (i, s) in [
        "60", "170", "310", "600", "1k", "3k", "6k", "12k", "14k", "16k",
    ]
    .iter()
    .enumerate()
    {
        if w < 300 && i % 2 == 1 {
            continue;
        }
        let tw = if l.hd {
            hd::logical_width(s, 0)
        } else {
            width(s, 0)
        };
        label(
            l,
            tx(KNOBS[i + 1]) - tw / 2,
            ey(if w < 300 {
                132
            } else if i % 2 == 0 {
                119
            } else {
                135
            }) - 6,
            s,
            0,
            DARK,
            tx(350),
            None,
        )
    }
    let (px, pw, ph) = (g.px, g.pw, g.ph);
    l.caja(px, y, pw, ph, 0xff93a2b9);
    l.caja(px + 3, y + 19, pw - 6, ph - 56, a.1[2]);
    for j in 0..18 {
        l.caja(
            px + 2,
            y + j,
            pw - 4,
            1,
            mix(0xfff5f7fb, 0xff9aa7bf, j * 13),
        );
    }
    label(l, px + 12, y + 2, "PLAYLIST", 1, DARK, px + pw - 55, None);
    right(
        l,
        px + pw - 10,
        y + 3,
        &format!("{:02}", r.lista.len()),
        0,
        DARK,
    );
    let mut foot = Lienzo::nuevo(pw as usize, 36);
    for j in 0..36 {
        foot.caja(0, j, pw, 1, mix(0xffd9dfeb, 0xff919eb4, j * 6));
    }
    paste(&mut foot, a, "plbuttons", (4, 0, 37, 13), 10, 11);
    paste(&mut foot, a, "plbuttons", (95, 0, 31, 13), 47, 11);
    paste(&mut foot, a, "plbuttons", (134, 0, 38, 13), 84, 11);
    detail::bitmap(l, &foot, px, y + ph - 37, pw, 36);
    right(l, px + pw - 9, y + ph - 26, &time, 0, DARK);
}
pub(super) fn adjust(iu: &mut Interfaz, aj: &mut Ajustes, i: usize, v: i32) {
    iu.eq.db[i] = ((71 - v) as f32 * 12. / 28.).round().clamp(-12., 12.) as i8;
    iu.eq.on = true;
    save(iu, aj)
}
pub(super) fn click(
    iu: &mut Interfaz,
    r: &mut Reproductor,
    aj: &mut Ajustes,
    g: &Layout,
    x: i32,
    y: i32,
) -> Option<Orden> {
    if x >= g.px && x < g.px + g.pw && y < g.y + g.ph {
        match x - g.px {
            9..=45 => {
                return Some(if iu.con_biblioteca {
                    Orden::Atras
                } else {
                    Orden::Menu
                })
            }
            46..=80 => {
                if let Some(i) = r.actual {
                    r.cursor = i;
                }
            }
            81..=124 => return Some(Orden::Menu),
            _ => {}
        }
        return None;
    }
    if x < g.x || x >= g.x + g.w {
        return None;
    }
    let u = (x - g.x) * 354 / g.w;
    let v = (y - g.y) * 149 / g.h;
    if v < 23 {
        return Some(Orden::Menu);
    }
    if (113..145).contains(&v) {
        return match u {
            7..=36 => Some(Orden::Anterior),
            37..=66 if !r.sonando() => Some(Orden::Pausa),
            67..=96 => Some(Orden::Pausa),
            97..=126 => Some(Orden::Parar),
            127..=155 => Some(Orden::Siguiente),
            166..=252 => Some(Orden::Repetir),
            257..=343 => {aj.toggle_shuffle(r);None},
            _ => None,
        };
    }
    if (95..113).contains(&v) && (178..313).contains(&u) {
        iu.cambiar_volumen(
            aj,
            ((u - 185) * 100 / 120).clamp(0, 100) - iu.volumen as i32,
            Instant::now(),
        );
    }
    let v = (y - g.eq_y()) * 149 / g.h;
    if (32..=116).contains(&v) {
        if let Some(i) = KNOBS.iter().position(|cx| (cx - u).abs() <= 8) {
            iu.eq_drag = Some(i);
            adjust(iu, aj, i, v);
        } else if (23..90).contains(&u) {
            match v {
                50..=89 => iu.eq.on = !iu.eq.on,
                90..=102 => iu.eq.db[0] = -iu.eq.db[1..].iter().copied().max().unwrap_or(0).max(0),
                103..=116 => iu.eq.preset(),
                _ => return None,
            }
            save(iu, aj);
        }
    }
    None
}
