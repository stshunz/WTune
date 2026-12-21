//! Winamp clásico. El mapa de botones se calcula junto con la geometría del dibujo.
use super::*;
use skins::Amp;
pub mod modern;
pub mod remaster;

const SLIDERS: [i32; 11] = [21, 78, 96, 114, 132, 150, 168, 186, 204, 222, 240];
const NAMES: [&str; 11] = [
    "PREAMP", "60 Hz", "170 Hz", "310 Hz", "600 Hz", "1 kHz", "3 kHz", "6 kHz", "12 kHz", "14 kHz",
    "16 kHz",
];

pub fn fits(w: i32, h: i32) -> bool {
    w >= 500 && h >= 300
}

struct Layout {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    px: i32,
    pw: i32,
    ph: i32,
    zoom: i32,
    rows: usize,
    first: usize,
}
// Tamaño en píxeles enteros de la textura final. Reservar espacio para
// las duraciones y los controles de la lista, también en ventanas estrechas.
fn pixel_zoom(room: i32, ph: i32, f: i32) -> i32 {
    ((room - 235) * f / 275)
        .min((ph - 4) * f / 232)
        .min(room * 56 * f / 27500)
        .max(0)
}
impl Layout {
    fn new(iu: &Interfaz, r: &Reproductor) -> Self {
        let (w, h) = iu.tam;
        let x = if w >= 600 { 16 } else { 6 };
        let y = if h >= 345 { 44 } else { 35 };
        let ph = h - y - 30;
        let f = iu.detalle;
        let zoom = if iu.skins.amp.as_ref().is_some_and(Amp::pixel_art) {
            pixel_zoom(w - 3 * x, ph, f).max(i32::from(iu.skins.nombre()=="Classic HD"))
        } else {
            0
        };
        let (sw, sh) = if zoom > 0 {
            ((275 * zoom + f - 1) / f, 116 * zoom / f)
        } else {
            let sw = ((w - 3 * x) * 49 / 100).min((ph - 4) * 275 / 232).max(220);
            (sw, sw * 116 / 275)
        };
        let px = x * 2 + sw;
        let pw = w - px - x;
        let rows = ((ph - 64) / 21).max(1) as usize;
        let first = r.first(rows);
        Self {
            x,
            y,
            w: sw,
            h: sh,
            px,
            pw,
            ph,
            zoom,
            rows,
            first,
        }
    }
    fn eq_y(&self) -> i32 {
        self.y + self.h + 4
    }
    fn uv(&self, x: i32, y: i32, top: i32) -> (i32, i32) {
        ((x - self.x) * 275 / self.w, (y - top) * 116 / self.h)
    }
}
fn equalizer(amp: &Amp, iu: &Interfaz) -> Lienzo {
    let mut l = Lienzo::nuevo(275, 116);
    let eq = iu.eq;
    let mut copy = |sx, sy, w, h, x, y| amp.copiar(&mut l, "eqmain", (sx, sy, w, h), (x, y));
    copy(0, 0, 275, 116, 0, 0);
    copy(0, 134, 275, 14, 0, 0);
    copy(if eq.on { 69 } else { 10 }, 119, 26, 12, 14, 18);
    copy(36, 119, 32, 12, 40, 18);
    copy(224, 164, 44, 12, 217, 18);
    copy(0, 294, 113, 19, 86, 17);
    copy(0, 314, 113, 1, 86, 26 - eq.db[0] as i32 * 8 / 12);
    for (i, x) in SLIDERS.iter().enumerate() {
        let step = ((12 + eq.db[i] as i32) * 27 + 12) / 24;
        let offset = ((12 - eq.db[i] as i32) * 52 + 12) / 24;
        copy(
            13 + 15 * (step % 14) as usize,
            164 + 65 * (step / 14) as usize,
            14,
            63,
            *x,
            38,
        );
        copy(
            0,
            if iu.eq_focus == Some(i) { 176 } else { 164 },
            11,
            11,
            *x + 1,
            38 + offset,
        );
    }
    let mut prev = 26;
    for x in 0..109 {
        let i = (x / 12).min(8) as usize;
        let t = x - i as i32 * 12;
        let g = eq.db[i + 1] as i32 * (12 - t) + eq.db[i + 2] as i32 * t;
        let y = 26 - g / 18;
        let col = amp
            .pixel("eqmain", 115, (y - 17) as usize)
            .unwrap_or(amp.1[1]);
        if x == 0 {
            prev = y
        }
        l.caja(88 + x, y.min(prev), 1, 1 + (prev - y).abs(), col);
        prev = y
    }
    if let Some(i) = iu.eq_focus {
        l.marco(SLIDERS[i] - 1, 37, 16, 65, 1, 0xffffbf4c)
    }
    l
}
fn frame(l: &mut Lienzo, a: &Amp, g: &Layout, r: &Reproductor) {
    let (x, y, w, h) = (g.px, g.y, g.pw, g.ph);
    l.caja(x, y, w, h, a.1[2]);
    if !a.tiene_lista() {
        l.marco(x, y, w, h, 2, a.1[0]);
        center(l, x + w / 2, y + 4, "WTune", a.1[1]);
        return;
    }
    let mut copy = |sx, sy, sw: i32, sh: i32, dx, dy| {
        a.copiar(
            l,
            "pledit",
            (sx, sy, sw as usize, sh as usize),
            (x + dx, y + dy),
        )
    };
    for j in (20..h - 38).step_by(29) {
        let n = 29.min(h - 38 - j);
        copy(0, 42, 12, n, 0, j);
        copy(31, 42, 20, n, w - 20, j)
    }
    let title = (w - 100) / 2;
    for j in (25..w - 25).step_by(25) {
        copy(127, 0, 25.min(w - 25 - j), 20, j, 0)
    }
    copy(0, 0, 25, 20, 0, 0);
    copy(26, 0, 100, 20, title, 0);
    copy(153, 0, 25, 20, w - 25, 0);
    let left = (w - 150).min(125);
    copy(0, 72, left, 38, 0, h - 38);
    for j in (left..w - 150).step_by(25) {
        copy(179, 0, 25.min(w - 150 - j), 38, j, h - 38)
    }
    copy(126, 72, 150, 38, w - 150, h - 38);
    if !a.pixel_art() {
        detail::border(l, x, y, w, 20);
        detail::border(l, x, y + h - 38, w, 38);
        detail::border(l, x, y + 20, 12, h - 58);
        detail::border(l, x + w - 20, y + 20, 20, h - 58);
    }
    let time = reloj(r.segundos());
    let total = r
        .actual
        .and_then(|i| r.dura(i))
        .map(reloj)
        .unwrap_or_else(|| "--:--".into());
    center(
        l,
        x + w - 100,
        y + h - 31,
        &format!("{time} / {total}"),
        a.1[1],
    );
}
fn center(l: &mut Lienzo, cx: i32, y: i32, s: &str, c: u32) {
    label(l, cx - width(s, 0) / 2, y, s, 0, c, cx + 53, None)
}
fn contrast(fg: u32, bg: u32) -> u32 {
    let lum = |c: u32| (((c >> 16) & 255) * 299 + ((c >> 8) & 255) * 587 + (c & 255) * 114) / 1000;
    if lum(fg).abs_diff(lum(bg)) >= 65 {
        fg
    } else if lum(bg) < 128 {
        0xffffffff
    } else {
        0xff101010
    }
}
pub fn draw(l: &mut Lienzo, r: &Reproductor, iu: &Interfaz, a: &Amp) {
    let g = Layout::new(iu, r);
    let (w, h) = iu.tam;
    let es = iu.idioma == Idioma::Es;
    let accent = contrast(a.1[1], 0xff0c101c);
    l.limpiar(0xff0c101c);
    logo(l, g.x, (g.y - 25) / 2, accent);
    let name = iu.skins.nombre();
    label(
        l,
        (w - g.x - width(name, 1)).max(329),
        (g.y - 14) / 2,
        name,
        1,
        MUTE,
        w - g.x,
        Some(iu.ms),
    );
    let hd=name=="Classic HD" && g.zoom>0;
    if hd {remaster::draw(l,r,iu,&g,a);}
    else if a.modern() {
        modern::draw(l, r, iu, a, &g);
    } else {
        let draw_panel = |l: &mut Lienzo, b: &Lienzo, y: i32| {
            if g.zoom > 0 {
                detail::integer_panel(l, b, g.x, y, g.zoom as usize)
            } else {
                detail::bitmap(l, b, g.x, y, g.w, g.h)
            }
        };
        draw_panel(l, &a.panel(r, iu), g.y);
        if a.tiene_eq() {
            draw_panel(l, &equalizer(a, iu), g.eq_y())
        } else {
            round(l, g.x, g.eq_y(), g.w, g.h, 5, 0xff152131);
            visual(l, r, iu, g.x + 8, g.eq_y() + 8, g.w - 16, g.h - 16, accent)
        }
    }
    let free = g.y + g.ph - g.eq_y() - g.h;
    if free >= 18 {
        let song = r
            .actual
            .and_then(|i| r.lista.get(i))
            .map_or("WTune", |e| &e.nombre);
        let meta = r
            .actual
            .and_then(|i| r.lista.get(i))
            .and_then(|e| e.ficha.as_ref())
            .map(|f| {
                [&f.autor, &f.juego, &f.sistema, &f.formato]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join("   /   ")
            })
            .unwrap_or_default();
        label(
            l,
            g.x,
            g.eq_y() + g.h + (free - 14) / 2,
            if a.modern() && !meta.is_empty() {
                &meta
            } else {
                song
            },
            1,
            WHITE,
            g.x + g.w,
            Some(iu.ms),
        )
    }
    if !a.modern() && !hd {
        frame(l, a, &g, r);
    }
    let [normal, current, bg, selected] = a.1;
    let left = g.px + 13;
    let right_edge = g.px + g.pw - 20;
    if r.lista.is_empty() {
        label(
            l,
            left + 5,
            g.y + 38,
            if es {
                "A / Enter   Biblioteca"
            } else {
                "A / Enter   Library"
            },
            1,
            contrast(current, bg),
            right_edge,
            None,
        )
    }
    for (i, e) in r.lista.iter().enumerate().skip(g.first).take(g.rows) {
        let y = g.y + 23 + (i - g.first) as i32 * 21;
        let sel = r.cursor == i;
        let active = r.actual == Some(i);
        if sel {
            l.caja(left - 1, y, right_edge - left + 1, 21, selected)
        }
        let c = contrast(
            if active { current } else { normal },
            if sel { selected } else { bg },
        );
        label(
            l,
            left + 3,
            y + 4,
            &format!("{}.", i + 1),
            0,
            c,
            left + 26,
            None,
        );
        let dur = if e.fallo.is_some() {
            "!".into()
        } else {
            r.dura(i).map(reloj).unwrap_or_else(|| "--:--".into())
        };
        right(l, right_edge - 4, y + 4, &dur, 0, c);
        label(
            l,
            left + 29,
            y + 3,
            &e.nombre,
            if active || sel { 4 } else { 3 },
            c,
            right_edge - 45,
            sel.then_some(iu.ms),
        )
    }
    let help = if let Some(i) = iu.eq_focus {
        format!(
            "{}  {:+} dB    A  ON/OFF    Y  Presets    X  Reset    B  {}",
            NAMES[i],
            iu.eq.db[i],
            if es { "Volver" } else { "Back" }
        )
    } else if a.tiene_eq() {
        if es {
            "B  Convertir    X  Pausa    R3  EQ    L3  Pantalla    Start  Menú"
        } else {
            "B  Convert    X  Pause    R3  EQ    L3  Display    Start  Menu"
        }
        .into()
    } else {
        if es {"B  Convertir    X  Pausa    L3  Pantalla    Start  Menú"}else{"B  Convert    X  Pause    L3  Display    Start  Menu"}.into()
    };
    label(
        l,
        ((w - width(&help, 0)) / 2).max(4),
        h - 21,
        &help,
        0,
        MUTE,
        w - 4,
        None,
    )
}

pub fn available(iu: &Interfaz) -> bool {
    iu.vista == Vista::Sonando
        && fits(iu.tam.0, iu.tam.1)
        && iu.skins.amp.as_ref().is_some_and(Amp::tiene_eq)
}
fn save(iu: &Interfaz, aj: &mut Ajustes) {
    aj.eq = iu.eq;
    aj.cambiado = true
}
pub fn command(iu: &mut Interfaz, o: Orden, aj: &mut Ajustes) -> bool {
    let Some(i) = iu.eq_focus else { return false };
    match o {
        Orden::Izquierda | Orden::Anterior => iu.eq_focus = Some((i + 10) % 11),
        Orden::Derecha | Orden::Siguiente => iu.eq_focus = Some((i + 1) % 11),
        Orden::Arriba | Orden::Abajo => {
            iu.eq.db[i] = (iu.eq.db[i] + if o == Orden::Arriba { 1 } else { -1 }).clamp(-12, 12);
            iu.eq.on = true;
            save(iu, aj)
        }
        Orden::Tocar => {
            iu.eq.on = !iu.eq.on;
            save(iu, aj)
        }
        Orden::Pausa => {
            iu.eq.db[i] = 0;
            save(iu, aj)
        }
        Orden::Repetir => {
            iu.eq.preset();
            save(iu, aj)
        }
        Orden::Atras => iu.eq_focus = None,
        _ => {
            iu.eq_focus = None;
            return false;
        }
    }
    true
}
fn set(iu: &mut Interfaz, aj: &mut Ajustes, i: usize, v: i32) {
    iu.eq.db[i] = ((69 - v) as f32 * 12. / 26.).round().clamp(-12., 12.) as i8;
    iu.eq.on = true;
    save(iu, aj)
}
pub fn drag(iu: &mut Interfaz, r: &Reproductor, aj: &mut Ajustes, y: i32) {
    if let Some(i) = iu.eq_drag {
        let g = Layout::new(iu, r);
        if iu.skins.amp.as_ref().is_some_and(Amp::modern) {
            modern::adjust(iu, aj, i, (y - g.eq_y()) * 149 / g.h);
            return;
        }
        let v = (y - g.eq_y()) * 116 / g.h;
        set(iu, aj, i, v);
    }
}
pub(super) fn track_at(iu:&Interfaz,r:&Reproductor,x:i32,y:i32)->Option<usize>{
    let g=Layout::new(iu,r);
    if !(g.px..g.px+g.pw-20).contains(&x) || !(g.y+23..g.y+g.ph-38).contains(&y){return None}
    let row=((y-g.y-23)/21) as usize;
    (row<g.rows && g.first+row<r.lista.len()).then_some(g.first+row)
}

pub fn click(
    iu: &mut Interfaz,
    r: &mut Reproductor,
    aj: &mut Ajustes,
    x: i32,
    y: i32,
) -> Option<Orden> {
    let g = Layout::new(iu, r);
    iu.eq_focus = None;
    iu.eq_drag = None;
    if y < g.y {
        return Some(Orden::Menu);
    }
    if iu.skins.amp.as_ref().is_some_and(Amp::modern) && (x < g.px || y >= g.y + g.ph - 38) {
        return modern::click(iu, r, aj, &g, x, y);
    }
    if x >= g.x && x < g.x + g.w {
        if y < g.y + g.h {
            let (u, v) = g.uv(x, y, g.y);
            if (88..106).contains(&v) {
                return match u {
                    16..=38 => Some(Orden::Anterior),
                    39..=61 if !r.sonando() => Some(Orden::Pausa),
                    62..=84 => Some(Orden::Pausa),
                    85..=107 => Some(Orden::Parar),
                    108..=129 => Some(Orden::Siguiente),
                    136..=157 => Some(Orden::Menu),
                    164..=209 => {aj.toggle_shuffle(r);None},
                    210..=237 => Some(Orden::Repetir),
                    _ => None,
                };
            }
            if (57..70).contains(&v) {
                match u {
                    107..=174 => iu.cambiar_volumen(
                        aj,
                        (u - 107) * 100 / 67 - iu.volumen as i32,
                        Instant::now(),
                    ),
                    219..=241 if available(iu) => iu.eq_focus = Some(0),
                    242..=265 if iu.con_biblioteca => return Some(Orden::Atras),
                    _ => {}
                }
            }
        } else if available(iu) && y >= g.eq_y() && y < g.eq_y() + g.h {
            let (u, v) = g.uv(x, y, g.eq_y());
            if (15..=32).contains(&v) {
                match u {
                    12..=39 => iu.eq.on = !iu.eq.on,
                    40..=73 => {
                        iu.eq.db[0] = -iu.eq.db[1..].iter().copied().max().unwrap_or(0).max(0)
                    }
                    215..=265 => iu.eq.preset(),
                    _ => return None,
                }
                save(iu, aj)
            } else if (37..=102).contains(&v) {
                if let Some(i) = SLIDERS
                    .iter()
                    .position(|&sx| (sx - 2..sx + 16).contains(&u))
                {
                    iu.eq_drag = Some(i);
                    set(iu, aj, i, v)
                }
            }
        }
    }
    if x >= g.px && x < g.px + g.pw {
        let (u, v) = (x - g.px, y - g.y);
        if (20..g.ph - 38).contains(&v) {
            if r.lista.is_empty() {
                return Some(Orden::Tocar);
            }
            if u >= g.pw - 20 {

                return None;
            }
            if let Some(i)=track_at(iu,r,x,y) {
                r.cursor=i;
                return Some(Orden::Tocar);
            }
        } else if (g.ph - 38..g.ph).contains(&v) {
            if v >= g.ph - 17 {
                match u - g.pw + 150 {
                    4..=11 => return Some(Orden::Anterior),
                    12..=20 if !r.sonando() => return Some(Orden::Pausa),
                    21..=29 => return Some(Orden::Pausa),
                    30..=38 => return Some(Orden::Parar),
                    39..=47 => return Some(Orden::Siguiente),
                    _ => {}
                }
            }
            if u < 39 || u > g.pw - 43 {
                return Some(if iu.con_biblioteca {
                    Orden::Atras
                } else {
                    Orden::Menu
                });
            }
            if (66..96).contains(&u) {
                if let Some(i) = r.actual {
                    r.cursor = i;
                }
            }
            if (96..125).contains(&u) {
                return Some(Orden::Menu);
            }
        }
    }
    None
}

#[cfg(test)]
mod pixel_tests {
    use super::*;
    #[test]
    fn exact_layout() {
        assert_eq!(pixel_zoom(800 - 48, 450 - 74, 2), 3);
        assert_eq!(pixel_zoom(640 - 48, 400 - 74, 2), 2);
        assert_eq!(pixel_zoom(500 - 18, 300 - 65, 1), 0);
    }
}

pub(super) fn scrollbar(iu:&Interfaz,r:&Reproductor)->mouse::Bar{
    let g=Layout::new(iu,r);
    mouse::Bar::new(g.px+g.pw-11,g.y+20,g.ph-58,g.rows,r.lista.len(),g.first)
}
