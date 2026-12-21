//! Biblioteca y selector de carpetas. El ratón y el dibujo comparten medidas.
use super::*;
const TOP: i32 = 72;
const ROW: i32 = 24;
pub fn fits(iu: &Interfaz) -> bool {
    iu.tam.0 >= 500 && iu.tam.1 >= 300
}
struct Layout {
    split: i32,
    first: usize,
    rows: usize,
    end: i32,
    grid: bool,
}
impl Layout {
    fn new(iu: &Interfaz, r: &Reproductor, ex: bool) -> Self {
        let (w, h) = iu.tam;
        let b = if ex { &iu.explorador } else { &iu.biblioteca };
        let end = h - if !ex && r.hay_cancion() { 60 } else { 35 };
        let rows = ((end - TOP) / ROW).max(1) as usize;
        let first = b
            .cursor
            .saturating_sub(rows / 2)
            .min(b.items.len().saturating_sub(rows));
        Self {
            split: w - (w * 39 / 100).clamp(204, 300),
            first,
            rows,
            end,
            grid: !ex && iu.en_rejilla(),
        }
    }
}
pub fn limits(iu: &Interfaz, r: &Reproductor) -> (i32, i32) {
    (TOP, Layout::new(iu, r, false).end)
}
fn centered(l: &mut Lienzo, x: i32, y: i32, w: i32, s: &str, size: usize, c: u32, ms: Option<u64>) {
    let n = if l.hd {
        hd::logical_width(s, size)
    } else {
        width(s, size)
    };
    label(l, x + ((w - n) / 2).max(0), y, s, size, c, x + w, ms);
}
fn folder(l: &mut Lienzo, x: i32, y: i32, k: i32, c: u32) {
    round(l, x, y, 6 * k, 5 * k, k, c);
    round(l, x, y + 2 * k, 14 * k, 9 * k, k, c);
    l.caja(x + k, y + 3 * k, 12 * k, k, mix(c, WHITE, 90));
}
pub fn tile(l: &mut Lienzo, iu: &Interfaz, it: &Item, x: i32, y: i32, sel: bool) {
    let t = iu.skins.tema;
    if sel {
        l.marco(x - 3, y - 3, LADO + 6, LADO + 6, 2, t.accent);
    }
    label(
        l,
        x,
        y + LADO + 4,
        &it.nombre,
        0,
        if sel { t.accent } else { WHITE },
        x + LADO,
        sel.then_some(iu.ms),
    );
}
pub fn draw(l: &mut Lienzo, r: &Reproductor, iu: &Interfaz, ex: bool) {
    let (w, h) = iu.tam;
    let es = iu.idioma == Idioma::Es;
    let tr = |a, b| if es { a } else { b };
    let tema = iu.skins.tema;
    let a = tema.accent;
    let b = if ex { &iu.explorador } else { &iu.biblioteca };
    let g = Layout::new(iu, r, ex);
    l.limpiar(tema.background);
    logo(l, 20, 10, a);
    label(
        l,
        144,
        15,
        if ex {
            if iu.seleccion.is_some(){tr("Carpeta de salida","Output folder")}else{tr("Añadir carpeta", "Add folder")}
        } else {
            tr("Biblioteca", "Library")
        },
        1,
        WHITE,
        w - 210,
        None,
    );
    if !ex {
        round(l, w - 211, 9, 119, 25, 6, tema.panel);
        centered(
            l,
            w - 211,
            14,
            119,
            tr("+  Añadir carpeta", "+  Add folder"),
            1,
            a,
            None,
        );
    }
    right(
        l,
        w - 20,
        14,
        if ex {
            tr("Cancelar", "Cancel")
        } else {
            tr("Menú", "Menu")
        },
        1,
        MUTE,
    );
    l.caja(20, 41, w - 40, 1, tema.panel);
    let path = b
        .ruta
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| tr("Mis carpetas", "My folders").into());
    let back = !ex && b.ruta.is_some();
    if back {
        round(l,18,44,66,22,5,tema.panel);
        label(l, 22, 48, tr("< Volver", "< Back"), 1, a, 84, None);
    }
    label(
        l,
        if back { 88 } else { 20 },
        48,
        &path,
        0,
        MUTE,
        w - 100,
        Some(iu.ms),
    );
    if !b.items.is_empty() {
        right(
            l,
            w - 20,
            48,
            &format!("{} / {}", b.cursor + 1, b.items.len()),
            0,
            MUTE,
        );
    }
    let empty = !ex && b.ruta.is_none() && b.items.is_empty();
    if g.grid {
        pintar_rejilla(l, b, iu, TOP, g.end);
    } else if empty {
        let pw = (w - 60).min(510);
        let x = (w - pw) / 2;
        let y = TOP + (g.end - TOP - 170) / 2;
        round(l, x, y, pw, 170, 10, tema.panel);
        folder(l, w / 2 - 21, y + 19, 3, a);
        centered(
            l,
            x,
            y + 62,
            pw,
            tr("Tu música chiptune", "Your chiptune library"),
            2,
            WHITE,
            None,
        );
        centered(
            l,
            x,
            y + 93,
            pw,
            tr(
                "Arrastra carpetas aquí para reproducirlas",
                "Drop folders here to play them",
            ),
            1,
            MUTE,
            None,
        );
        round(l, w / 2 - 106, y + 123, 212, 29, 6, a);
        centered(
            l,
            w / 2 - 106,
            y + 130,
            212,
            tr("+  Añadir a la biblioteca", "+  Add to library"),
            1,
            tema.background,
            None,
        );
    } else {
        let split = g.split;
        if b.items.is_empty() && b.muestra.is_empty() {
            label(
                l,
                26,
                TOP + 8,
                tr("Carpeta vacía", "Empty folder"),
                1,
                MUTE,
                split - 14,
                None,
            )
        }
        for (j, (i, it)) in b
            .items
            .iter()
            .enumerate()
            .skip(g.first)
            .take(g.rows)
            .enumerate()
        {
            let y = TOP + j as i32 * ROW;
            let sel = i == b.cursor;
            if sel {
                round(l, 16, y, split - 33, 22, 6, tema.panel);
                round(l, 16, y + 4, 3, 14, 1, a);
            }
            let c = if sel { a } else { MUTE };
            if it.subir {
                label(l, 28, y + 3, "..", 1, c, 50, None);
            } else if it.carpeta {
                folder(l, 28, y + 5, 1, c);
            } else {
                icono(l, 30, y + 7, &ICONO_NOTA, VERDE);
            }
            let name = if it.subir {
                tr("Subir un nivel", "Parent folder")
            } else {
                &it.nombre
            };
            label(
                l,
                53,
                y + 3,
                name,
                1,
                if sel { a } else { WHITE },
                split - 43,
                sel.then_some(iu.ms),
            );
            if it.carpeta {
                right(l, split - 27, y + 3, ">", 1, c);
            }
        }
        let yy = TOP + (b.items.len().saturating_sub(g.first).min(g.rows) as i32) * ROW + 7;
        if ex && !b.muestra.is_empty() && g.end - yy >= 44 {
            l.caja(23, yy, split - 50, 1, tema.panel);
            label(
                l,
                27,
                yy + 7,
                tr("PISTAS EN ESTA CARPETA", "TRACKS IN THIS FOLDER"),
                0,
                a,
                split - 25,
                None,
            );
            let count = ((g.end - yy - 24) / 19) as usize;
            for (j, it) in b.muestra.iter().take(count).enumerate() {
                let y = yy + 25 + j as i32 * 19;
                label(l, 27, y, &format!("{:02}", j + 1), 0, MUTE, 51, None);
                label(l, 53, y, &it.nombre, 0, WHITE, split - 25, None);
            }
        }
        let x = split + 8;
        let pw = w - 20 - x;
        let mid = x + pw / 2;
        let item = b.elegido();
        let path = if ex {
            b.ruta.as_deref()
        } else {
            item.map(|it| it.ruta.as_path()).or(b.ruta.as_deref())
        };
        let name = path
            .and_then(Path::file_name)
            .map(|s| s.to_string_lossy())
            .unwrap_or("/".into());
        let img=path.map(|p|if ex||item.is_none_or(|i|i.carpeta){iu.caratulas.de(p)}else{iu.caratulas.track(p)});
        let ph = g.end - TOP;
        round(l, x, TOP, pw, ph, 9, tema.panel);
        let cover_height = ph - 118;
        if cover_height >= 40 {
            let cy = TOP + 10 + cover_height / 2;
            if let Some(Estado::Lista(m)) = img
            {
                let small;
                let m=if cover_height<96{
                    small=m.miniatura(cover_height as usize,tema.panel);
                    &small
                }else{m.as_ref()};
                l.imagen(
                    mid - m.ancho as i32 / 2,
                    cy - m.alto as i32 / 2,
                    m.ancho,
                    &m.px,
                );
            } else {
                let k = (cover_height / 15).clamp(2, 6);
                folder(l, mid - 7 * k, cy - 11 * k / 2, k, a);
            }
        }
        centered(
            l,
            x + 10,
            g.end - 101,
            pw - 20,
            &name,
            1,
            WHITE,
            Some(iu.ms),
        );
        let sub = if ex {
            format!("{} {}", b.canciones, tr("pistas aquí", "tracks here"))
        } else if b.ruta.is_none() {
            path.map(|p| p.display().to_string()).unwrap_or_default()
        } else {
            format!("{} {}", b.canciones, tr("pistas aquí", "tracks here"))
        };
        centered(l, x + 10, g.end - 79, pw - 20, &sub, 0, MUTE, Some(iu.ms));
        if ex || item.is_some() {
            round(l, x + 12, g.end - 45, pw - 24, 30, 6, a);
            centered(
                l,
                x + 12,
                g.end - 38,
                pw - 24,
                if ex {
                    if iu.seleccion.is_some(){tr("Usar esta carpeta","Use this folder")}else{tr("Añadir esta carpeta", "Add this folder")}
                } else {
                    tr("Reproducir", "Play")
                },
                1,
                tema.background,
                None,
            );
        }
    }
    if !ex && r.hay_cancion() {
        if let Some(it) = r.actual.and_then(|i| r.lista.get(i)) {
            label(
                l,
                20,
                h - 51,
                &format!("{}   {}", tr("Y   Reproductor", "Y   Player"), it.nombre),
                1,
                a,
                w - 20,
                Some(iu.ms),
            );
        }
    }
    let help = if ex && iu.seleccion.is_some(){
        tr("A  Abrir    X / Espacio  Usar esta carpeta    B  Cancelar","A  Open    X / Space  Use this folder    B  Cancel")
    }else if ex {
        tr(
            "A / Enter   Abrir      X / Espacio   Añadir      B / Esc   Cancelar",
            "A / Enter   Open      X / Space   Add      B / Esc   Cancel",
        )
    } else if empty {
        tr(
            "A / Enter   Elegir carpeta       M   Menú       L3 / F11   Pantalla",
            "A / Enter   Choose folder       M   Menu       L3 / F11   Display",
        )
    } else if iu.biblioteca.elegido().is_some_and(|it|!it.carpeta && !playlist::is_list(&it.ruta)){
        tr("A  Abrir    B  Convertir    Y  Player    L3  Pantalla    Start  Menú",
           "A  Open    B  Convert    Y  Player    L3  Display    Start  Menu")
    } else {
        tr(
            "A   Abrir     X   Reproducir     B   Volver     Y   Player     Start   Menú",
            "A   Open     X   Play     B   Back     Y   Player     Start   Menu",
        )
    };
    centered(l, 12, h - 23, w - 24, help, 0, MUTE, None);
}
pub fn click(iu: &mut Interfaz, r: &Reproductor, aj: &Ajustes, x: i32, y: i32) -> Option<Orden> {
    let (w, h) = iu.tam;
    let ex = iu.vista == Vista::Explorador;
    if y < 41 {
        if !ex && (w - 211..w - 92).contains(&x) {
            iu.abrir_explorador(aj);
            iu.quieta_desde = Instant::now();
            return None;
        }
        return Some(if ex { Orden::Atras } else { Orden::Menu });
    }
    let g = Layout::new(iu, r, ex);
    if y < TOP {
        return (!ex && x < 86 && iu.biblioteca.ruta.is_some()).then_some(Orden::Atras);
    }
    if y >= g.end {
        return if !ex && r.hay_cancion() && y < h - 30 {
            Some(Orden::Repetir)
        } else {
            None
        };
    }
    let b = if ex {
        &mut iu.explorador
    } else {
        &mut iu.biblioteca
    };
    if !ex && b.items.is_empty() && b.ruta.is_none() {
        return Some(Orden::Tocar);
    }
    let i = if g.grid {
        let (cols, rows, x0) = rejilla(w, TOP, g.end);
        if x < x0 {
            return None;
        }
        let col = ((x - x0) / CASILLA_W) as usize;
        let row = ((y - TOP) / CASILLA_H) as usize;
        if row >= rows || col >= cols {
            return None;
        }
        (b.cursor / cols).saturating_sub(rows - 1) * cols + row * cols + col
    } else {
        if (g.split + 20..w - 32).contains(&x) && (g.end - 45..g.end - 15).contains(&y) {
            return Some(Orden::Pausa);
        }
        let row = ((y - TOP) / ROW) as usize;
        if row >= g.rows || x < 16 || x >= g.split - 17 {
            return None;
        }
        g.first + row
    };
    if i >= b.items.len() {
        return None;
    }
    b.cursor = i;
    Some(Orden::Tocar)
}
pub fn notice(l: &mut Lienzo, msg: &str) {
    let (w, h) = (l.ancho as i32, l.alto as i32);
    let y = h - 30;
    l.rotulos.retain(|t| t.above(y));
    l.caja(0, y, w, 30, 0xff101728);
    centered(l, 0, y + 7, w, msg, 1, 0xff75f5ff, None);
}

pub(super) fn scrollbar(iu:&Interfaz,r:&Reproductor)->mouse::Bar{
    let ex=iu.vista==Vista::Explorador;
    let b=if ex{&iu.explorador}else{&iu.biblioteca};
    let (w,h)=iu.tam;
    let g=Layout::new(iu,r,ex);
    let (top,end)=if fits(iu){(TOP,g.end)}else{zona_de_hojeo(h,ex,!ex && r.hay_cancion())};
    if g.grid{
        let(cols,rows,_)=rejilla(w,top,end);
        let mut bar=mouse::Bar::new(w-8,top,end-top,rows,b.items.len().div_ceil(cols),(b.cursor/cols).saturating_sub(rows-1));
        bar.cols=cols;
        bar
    }else if fits(iu){
        mouse::Bar::new(g.split-10,top,g.rows as i32*ROW-2,g.rows,b.items.len(),g.first)
    }else{
        let rows=((end-top)/14).max(1) as usize;
        let x=if !ex && iu.con_caratulas && matches!(b.ruta.as_ref().map(|p|iu.caratulas.de(p)),Some(Estado::Lista(_))){w-LADO-30}else{w-10};
        mouse::Bar::new(x,top-3,end-top,rows,b.items.len(),b.cursor.saturating_sub(rows/2).min(b.items.len().saturating_sub(rows)))
    }
}

pub fn conversion(l:&mut Lienzo,iu:&Interfaz){
    let job=&iu.export;
    if !job.busy() {notice(l,&job.message);return}
    let (w,h)=(l.ancho as i32,l.alto as i32);
    let a=iu.skins.tema.accent;
    let msg=match job.progress{
        Some(p)=>format!("{}     {p}%",job.message),
        None=>job.message.clone(),
    };
    notice(l,&msg);
    l.caja(0,h-4,w,4,0xff344150);
    if let Some(p)=job.progress{l.caja(0,h-4,w*p as i32/100,4,a);}
    else{
        let x=(iu.ms/5 % (w as u64*2)) as i32;
        l.caja((w-(w-x).abs())*4/5,h-4,w/5,4,a);
    }
}
