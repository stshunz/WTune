use super::*;

#[derive(Clone, Copy)]
pub struct Bar {
    x: i32,
    y: i32,
    len: i32,
    rows: usize,
    total: usize,
    first: usize,
    pub(super) cols: usize,
}
impl Bar {
    pub fn new(x: i32, y: i32, len: i32, rows: usize, total: usize, first: usize) -> Self {
        Self {
            x,
            y,
            len,
            rows,
            total,
            first,
            cols: 1,
        }
    }
    fn max(self) -> usize {
        self.total.saturating_sub(self.rows)
    }
    fn thumb(self) -> i32 {
        ((self.len as i64 * self.rows as i64 / self.total.max(1) as i64) as i32)
            .clamp(16, self.len.max(16))
    }
    fn travel(self) -> i32 {
        (self.len - self.thumb()).max(1)
    }
    fn top(self) -> i32 {
        self.y + (self.travel() as i64 * self.first as i64 / self.max().max(1) as i64) as i32
    }
    fn index(self, top: i32) -> usize {
        let travel = self.travel() as i64;
        (((top - self.y).clamp(0, self.travel()) as i64 * self.max() as i64 + travel / 2) / travel)
            as usize
    }
    fn apply(self, iu: &mut Interfaz, r: &mut Reproductor, n: usize) {
        let n = n.min(self.max());
        if iu.vista == Vista::Menu {
            iu.cursor_menu = if n == 0 { 0 } else { n + self.rows - 1 };
        } else if iu.vista == Vista::Sonando {
            r.scroll = Some(n);
        } else {
            let grid = iu.vista == Vista::Biblioteca && iu.en_rejilla();
            let b = if iu.vista == Vista::Explorador {
                &mut iu.explorador
            } else {
                &mut iu.biblioteca
            };
            let offset = if grid { self.rows - 1 } else { self.rows / 2 };
            b.cursor = ((n + offset) * self.cols + b.cursor % self.cols)
                .min(b.items.len().saturating_sub(1));
        }
    }
}
fn compact(iu: &Interfaz) -> bool {
    let (w, h) = iu.tam;
    iu.skins.original()
        || (!(w >= 510 && h >= 308)
            && !(iu.skins.hifi() && hifi::fits(w, h))
            && !(iu.skins.amp.is_some() && classic::fits(w, h)))
}
fn bar(iu: &Interfaz, r: &Reproductor) -> Option<Bar> {
    let (w, h) = iu.tam;
    let b = match iu.vista {
        Vista::Sonando => {
            if compact(iu) {
                let rows = ((h - 192) / 14).max(1) as usize;
                Bar::new(w - 10, 165, h - 192, rows, r.lista.len(), r.first(rows))
            } else if iu.skins.hifi() && hifi::fits(w, h) {
                hifi::scrollbar(iu, r)
            } else if iu.skins.amp.is_some() && classic::fits(w, h) {
                classic::scrollbar(iu, r)
            } else {
                let rows = ((h - 149) / 28).max(1) as usize;
                Bar::new(
                    w - 10,
                    71,
                    rows as i32 * 28,
                    rows,
                    r.lista.len(),
                    r.first(rows),
                )
            }
        }
        Vista::Biblioteca | Vista::Explorador => folders::scrollbar(iu, r),
        Vista::Menu if w >= 550 && h >= 300 => {
            let (rows, step) = menu_rows(iu);
            Bar::new(
                w - 317,
                51,
                rows as i32 * step,
                rows,
                iu.menu.len(),
                iu.cursor_menu.saturating_sub(rows - 1),
            )
        }
        _ => return None,
    };
    (b.max() > 0 && b.len > 16).then_some(b)
}
fn back(iu: &Interfaz) -> (i32, i32, i32) {
    let (w, h) = iu.tam;
    if iu.skins.hifi() && hifi::fits(w, h) {
        (w - 201, 10, 99)
    } else if compact(iu) {
        (110, 2, 94)
    } else {
        (140, 6, 104)
    }
}
pub fn draw(l: &mut Lienzo, iu: &Interfaz, r: &Reproductor) {
    let es = iu.idioma == Idioma::Es;
    if iu.vista == Vista::Menu && iu.tam.0 >= 550 && iu.tam.1 >= 300 {
        round(l, 145, 8, 80, 25, 5, 0xff202c41);
        label(
            l,
            154,
            13,
            if es { "< Volver" } else { "< Back" },
            1,
            iu.skins.tema.accent,
            224,
            None,
        );
    }
    if iu.vista == Vista::Sonando {
        let (x, y, bw) = back(iu);
        let hi = iu.skins.hifi() && hifi::fits(iu.tam.0, iu.tam.1);
        let ink = if hi { 0xffb1f1ff } else { iu.skins.tema.accent };
        round(l, x, y, bw, 24, 5, if hi { 0xff152731 } else { 0xff202c41 });
        if !hi && !compact(iu) {
            round(l, 252, y, 68, 24, 5, 0xff202c41);
            for j in 0..3 {
                l.caja(261, y + 7 + 4 * j, 10, 2, ink);
            }
            label(
                l,
                277,
                y + 5,
                if es { "Menú" } else { "Menu" },
                1,
                WHITE,
                318,
                None,
            );
        }
        for i in 0..6 {
            l.caja(x + 9 + i, y + 11 - i, 2, 2, ink);
            l.caja(x + 9 + i, y + 11 + i, 2, 2, ink);
        }
        l.caja(x + 10, y + 11, 11, 2, ink);
        label(
            l,
            x + 26,
            y + 5,
            if iu.idioma == Idioma::Es {
                "Biblioteca"
            } else {
                "Library"
            },
            1,
            ink,
            x + bw - 2,
            None,
        );
    }
    if let Some(b) = bar(iu, r) {
        let color = if iu.drag_bar.is_some() {
            WHITE
        } else if iu.vista == Vista::Sonando && iu.skins.hifi() {
            0xff62deee
        } else if iu.vista == Vista::Sonando && iu.skins.amp.is_some() {
            0xffb9c9e6
        } else {
            iu.skins.tema.accent
        };
        round(l, b.x - 4, b.y, 8, b.len, 4, 0xff29374b);
        round(l, b.x - 4, b.top(), 8, b.thumb(), 4, color);
    }
}
pub fn wheel(iu: &mut Interfaz, r: &mut Reproductor, dy: f32) {
    if let Some(b) = bar(iu, r) {
        iu.wheel_rest -= dy;
        let delta = iu.wheel_rest.trunc() as i32;
        iu.wheel_rest -= delta as f32;
        if delta != 0 {
            b.apply(iu, r, b.first.saturating_add_signed(delta as isize));
        }
    }
}
pub fn drag(iu: &mut Interfaz, r: &mut Reproductor, y: i32) {
    if let Some((view, offset)) = iu.drag_bar {
        if iu.vista == view {
            if let Some(b) = bar(iu, r) {
                b.apply(iu, r, b.index(y - offset));
                return;
            }
        }
        iu.drag_bar = None;
    }
}
pub fn press(
    iu: &mut Interfaz,
    r: &mut Reproductor,
    x: i32,
    y: i32,
    button: u8,
) -> Option<Option<Orden>> {
    if !matches!(button, 1 | 3 | 4) {
        return None;
    }
    iu.drag_bar = None;
    iu.eq_drag = None;
    if button == 3 && iu.vista == Vista::Sonando {
        let (w, h) = iu.tam;
        let hit = if compact(iu) {
            compact_at(iu, r, x, y)
        } else if iu.skins.hifi() && hifi::fits(w, h) {
            hifi::track_at(iu, r, x, y)
        } else if iu.skins.amp.is_some() && classic::fits(w, h) {
            classic::track_at(iu, r, x, y)
        } else {
            pulse_at(iu, r, x, y)
        };
        if let Some(i) = hit {
            iu.eq_focus = None;
            r.cursor = i;
            return Some(Some(Orden::Opciones));
        }
    }
    let (bx, by, bw) = back(iu);
    if iu.vista == Vista::Menu
        && iu.tam.0 >= 550
        && iu.tam.1 >= 300
        && (145..225).contains(&x)
        && (8..33).contains(&y)
    {
        return Some(Some(Orden::Atras));
    }
    if button != 1
        && iu.vista == Vista::Biblioteca
        && iu.biblioteca.pila.is_empty()
        && r.hay_cancion()
    {
        return Some(Some(Orden::Repetir));
    }
    if button != 1
        || (iu.vista == Vista::Sonando && (bx..bx + bw).contains(&x) && (by..by + 24).contains(&y))
    {
        iu.eq_focus = None;
        if iu.vista == Vista::Sonando {
            iu.con_biblioteca = true;
        }
        return Some(Some(Orden::Atras));
    }
    if let Some(b) = bar(iu, r) {
        if (x - b.x).abs() <= 8 && (b.y..b.y + b.len).contains(&y) {
            let mut off = y - b.top();
            if !(0..b.thumb()).contains(&off) {
                off = b.thumb() / 2;
                b.apply(iu, r, b.index(y - off));
            }
            iu.drag_bar = Some((iu.vista, off));
            return Some(None);
        }
    }
    if iu.vista == Vista::Sonando && compact(iu) {
        if let Some(i) = compact_at(iu, r, x, y) {
            r.cursor = i;
            return Some(Some(Orden::Tocar));
        }
    }
    None
}

fn compact_at(iu: &Interfaz, r: &Reproductor, x: i32, y: i32) -> Option<usize> {
    if !(0..iu.tam.0 - 17).contains(&x) || !(165..iu.tam.1 - 27).contains(&y) {
        return None;
    }
    let rows = ((iu.tam.1 - 192) / 14).max(1) as usize;
    let row = ((y - 165) / 14) as usize;
    let i = r.first(rows) + row;
    (row < rows && i < r.lista.len()).then_some(i)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_endpoints_and_limits() {
        for n in [10, 33, 50000] {
            let b = Bar::new(510, 82, 144, 6, n, 0);
            assert_eq!(b.index(-5), 0);
            assert_eq!(b.index(b.y + b.len - b.thumb()), n - 6);
            assert_eq!(b.index(2000), n - 6);
            assert_eq!(Bar { first: n - 6, ..b }.top() + b.thumb(), b.y + b.len);
        }
    }
}
