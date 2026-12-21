//! WTune Pulse. Todo el dibujo usa las coordenadas del lienzo de SDL.
pub mod mouse;
pub mod classic;
pub mod folders;
pub mod hd;
pub mod detail;
pub mod hifi;
use super::*;
use skins::Tema;
const WHITE: u32 = 0xfff6f7ff;
const MUTE: u32 = 0xffa4afc8;
fn mix(a: u32, b: u32, f: i32) -> u32 {
    let k = f.clamp(0, 255) as u32;
    let ch = |n: u32| ((((a >> n) & 255) * (255 - k) + ((b >> n) & 255) * k) / 255) << n;
    0xff000000 | ch(16) | ch(8) | ch(0)
}
fn round(l: &mut Lienzo, x: i32, y: i32, w: i32, h: i32, r: i32, c: u32) {
    let r = r.min(h / 2).min(w / 2);
    for i in 0..r {
        let dx = r - ((r * r - (r - i - 1).pow(2)) as f32).sqrt() as i32;
        for j in [i, h - 1 - i] {
            l.caja(x + dx, y + j, w - 2 * dx, 1, c)
        }
    }
    l.caja(x, y + r, w, h - 2 * r, c)
}
fn glyph(c: char, size: usize) -> &'static [u8] {
    let n = if (32..=255).contains(&(c as usize)) {
        c as usize
    } else {
        63
    };
    let p = (size * 224 + n - 32) * 577;
    &include_bytes!("letras.bin")[p..p + 577]
}
fn width(s: &str, size: usize) -> i32 {
    s.chars().map(|c| glyph(c, size)[0] as i32).sum()
}
fn label(
    l: &mut Lienzo,
    x: i32,
    y: i32,
    s: &str,
    size: usize,
    col: u32,
    end: i32,
    ms: Option<u64>,
) {
    if l.hd {
        return hd::enqueue(l, x, y, s, size, col, end, ms);
    }
    let size = if size >= 3 { 1 } else { size };
    let mut at = x;
    if let Some(ms) = ms {
        let overflow = width(s, size) - (end - x);
        if overflow > 0 {
            l.rodando = true;
            let v = (ms / 30 % (overflow as u64 * 2 + 90)) as i32;
            at -= (v - 45).min(2 * overflow + 90 - v).clamp(0, overflow);
        }
    }
    for c in s.chars() {
        let b = glyph(c, size);
        let step = b[0] as i32;
        if at >= end {
            break;
        }
        if at + 24 > x {
            for j in 0..24 {
                if !(0..l.alto as i32).contains(&(y + j)) {
                    continue;
                }
                for i in (x - at).max(0)..24.min(end - at) {
                    let a = b[(1 + j * 24 + i) as usize];
                    if a == 0 || at + i < 0 || at + i >= l.ancho as i32 {
                        continue;
                    }
                    let p = (y + j) as usize * l.ancho + (at + i) as usize;
                    l.px[p] = mix(l.px[p], col, a as i32)
                }
            }
        }
        at += step;
    }
}
fn right(l: &mut Lienzo, x: i32, y: i32, s: &str, size: usize, c: u32) {
    let advance = if l.hd {
        hd::logical_width(s, size)
    } else {
        width(s, size)
    };
    label(l, x - advance, y, s, size, c, x, None)
}
fn logo(l: &mut Lienzo, x: i32, y: i32, a: u32) {
    for (i, h) in [9, 17, 11, 22, 14, 7].into_iter().enumerate() {
        round(l, x + i as i32 * 4, y + 12 - h / 2, 3, h, 1, a)
    }
    label(l, x + 30, y, "WTune", 2, WHITE, x + 125, None);
}
// Paisaje pixel a pixel. Las filas de reflejos y las estrellas se conservan entre cuadros.
fn paisaje(l: &mut Lienzo, x: i32, y: i32, w: i32, h: i32, t: Tema) {
    let mut seed = 715u32;
    let mut rand = |m: i32| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ((seed >> 8) % (m.max(1) as u32)) as i32
    };
    let base = h * 3 / 4;
    let cx = w * 57 / 100;
    let rad = (h * 28 / 100).min(w / 5);
    for j in 0..h {
        let c = if j < base {
            mix(t.sky, t.horizon, 255 * j * j / (base * base))
        } else {
            mix(t.sky, t.background, (j - base) * 210 / (h - base))
        };
        l.caja(x, y + j, w, 1, c);
    }
    for _ in 0..w / 3 {
        let (u, v) = (x + rand(w - 6) + 3, y + rand(base * 2 / 3) + 2);
        let c = mix(t.sky, WHITE, 80 + rand(175));
        l.caja(u, v, 1, 1, c);
        if rand(14) == 0 {
            l.caja(u - 1, v, 3, 1, c);
            l.caja(u, v - 2, 1, 5, c)
        }
    }
    for j in -rad..rad {
        let dx = ((rad * rad - j * j) as f32).sqrt() as i32;
        if j > 0 && j % 6 < 1 + j * 3 / rad {
            continue;
        }
        l.caja(
            x + cx - dx,
            y + h / 2 + j,
            dx * 2,
            1,
            mix(t.sun, t.horizon, 110 * (rad + j) / rad),
        )
    }
    for layer in 0..3 {
        let mut last = 0;
        let mut b = 0;
        for u in 0..w {
            if u % 16 == 0 {
                last = b;
                b = rand(h / 5)
            }
            let noise = (last * (16 - u % 16) + b * (u % 16)) / 16;
            let elev = ((u - cx).abs() * h / w * (4 + layer) / 6 + noise - layer * h / 13).max(0);
            let top = base - elev;
            let c = mix(t.sky, t.background, layer * 100);
            if elev > 0 {
                l.caja(
                    x + u,
                    y + top,
                    1,
                    elev,
                    if layer == 0 { mix(c, t.horizon, 98) } else { c },
                );
            }
            if layer == 2 && elev > 6 && rand(5) == 0 {
                let size = rand(elev / 2) + 4;
                for j in 0..size {
                    let d = (j / 4 - (j % 5) / 2).max(0).min(u).min(w - u - 1);
                    l.caja(x + u - d, y + top - size + j, 2 * d + 1, 1, c)
                }
            }
        }
    }
    for _ in 0..w {
        let j = rand(h - base);
        let u = rand(w);
        let near = (u - cx).abs() < rand(rad + j);
        l.caja(
            x + u,
            y + base + j,
            (2 + rand(12)).min(w - u),
            1,
            if near {
                mix(t.horizon, t.sun, rand(190))
            } else {
                mix(t.sky, t.background, rand(200))
            },
        )
    }
    for j in 0..9 {
        let d = 9 - ((81 - (8 - j) * (8 - j)) as f32).sqrt() as i32;
        for yy in [y + j, y + h - 1 - j] {
            l.caja(x, yy, d, 1, t.background);
            l.caja(x + w - d, yy, d, 1, t.background)
        }
    }
}
pub fn inicio(l: &mut Lienzo, iu: &Interfaz) {
    let (w, h) = iu.tam;
    let t = iu.skins.tema;
    let es = iu.idioma == Idioma::Es;
    l.limpiar(t.background);
    logo(l, 20, 10, t.accent);
    let a = w.min(620) - 48;
    let x = (w - a) / 2;
    let y = (h - 230) / 2;
    if iu.skins.hifi() {
        hifi::preview(l, x, y + 8, a, 127, iu)
    } else {
        paisaje(l, x, y + 8, a, 127, t);
    }
    label(
        l,
        x,
        y + 149,
        if es {
            "Tu música chiptune"
        } else {
            "Your chiptune library"
        },
        2,
        WHITE,
        w,
        None,
    );
    label(
        l,
        x,
        y + 180,
        if es {
            "A / Enter   Añadir carpeta de música"
        } else {
            "A / Enter   Add music folder"
        },
        1,
        t.accent,
        w,
        None,
    );
    label(
        l,
        x,
        y + 205,
        "Start / M    Menu   /   Skins",
        0,
        MUTE,
        w,
        None,
    )
}
pub fn visual(
    l: &mut Lienzo,
    r: &Reproductor,
    iu: &Interfaz,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    c: u32,
) {
    if iu.con_barras {
        let n = espectro::BARRAS as i32;
        for (k, v) in iu.espectro.barras.iter().enumerate() {
            let a = (h as f32 * v) as i32;
            let x0 = k as i32 * w / n;
            l.caja(
                x + x0,
                y + h - a.max(1),
                ((k as i32 + 1) * w / n - x0 - 1).max(1),
                a.max(1),
                c,
            )
        }
    } else {
        let mut last = h / 2;
        for u in 0..w {
            let j = if iu.onda.is_empty() || !r.sonando() {
                h / 2
            } else {
                h / 2
                    + iu.onda[u as usize * iu.onda.len() / w as usize] as i32 * (h / 2 - 1) / 32768
            };
            l.caja(x + u, y + j.min(last), 1, (j - last).abs() + 1, c);
            last = j
        }
    }
}
pub fn pintar(l: &mut Lienzo, r: &Reproductor, iu: &Interfaz) {
    let (w, h) = iu.tam;
    let tema = iu.skins.tema;
    let a = tema.accent;
    let es = iu.idioma == Idioma::Es;
    if iu.skins.hifi() && hifi::fits(w, h) {
        return hifi::draw(l, r, iu);
    }
    let amp = iu.skins.amp.as_ref();
    if let Some(a) = amp.filter(|_| classic::fits(w, h)) {
        return classic::draw(l, r, iu, a);
    }
    if w < 510 || h < 308 {
        return pintar_sonando(l, r, iu);
    }
    l.limpiar(tema.background);
    let margin = 20;
    let wide = w >= 510 && h >= 308;
    let split = if wide { (w * 47 / 100).max(295) } else { w };
    let aw = split - 30;
    let bottom = h - 77;
    let e = r.actual.and_then(|i| r.lista.get(i));
    let f = e.and_then(|e| e.ficha.as_ref());
    let total = r.actual.and_then(|i| r.dura(i));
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
    logo(l, margin, 10, a);
    let skin = iu.skins.nombre();
    label(
        l,
        (w - margin - width(skin, 1)).max(329),
        15,
        skin,
        1,
        MUTE,
        w - margin,
        Some(iu.ms),
    );
    let y = 48;
    let mut art = (bottom - y - 84).clamp(82, 245);
    if let Some(amp) = amp {
        let p = amp.panel(r, iu);
        let scale = ((aw as f32 / 275.).min((bottom - y - 83).max(116) as f32 / 116.)).max(1.);
        let sw = (275. * scale) as i32;
        let sh = (116. * scale) as i32;
        art = sh;
        detail::bitmap(l, &p, margin + (aw - sw) / 2, y, sw, sh);
        if !wide {
            return;
        }
    } else {
        paisaje(l, margin, y, aw, art, tema);
        if let Some(Estado::Lista(img))=e.map(|entry|iu.caratulas.track(&entry.ruta)){
            let side=art.min(108)-12;
            let img=img.miniatura(side as usize,tema.background);
            l.imagen(margin+(aw-img.ancho as i32)/2,y+(art-img.alto as i32)/2,img.ancho,&img.px);
        }
        round(
            l,
            margin + 10,
            y + 10,
            18 + width(status, 0),
            18,
            8,
            tema.background,
        );
        label(
            l,
            margin + 19,
            y + 13,
            status,
            0,
            if r.pausa || iu.rapido { AMBAR } else { a },
            split,
            None,
        );
    }
    let title = e.map_or("WTune", |e| e.nombre.as_str());
    let ty = y + art + 9;
    if ty + 38 <= bottom {
        label(l, margin, ty, title, 2, WHITE, split - 10, Some(iu.ms));
        if let Some(f) = f {
            let sub = [&f.autor, &f.juego, &f.sistema, &f.formato]
                .into_iter()
                .filter(|s| !s.is_empty())
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join("   /   ");
            label(l, margin, ty + 26, &sub, 0, MUTE, split - 10, Some(iu.ms));
        }
    }
    if bottom - ty >= 62 {
        let vh = (bottom - ty - 52).clamp(10, 62);
        visual(
            l,
            r,
            iu,
            margin,
            bottom - vh - 8,
            aw,
            vh,
            if iu.skins.nombre() == "WTune Pulse" {
                VERDE
            } else {
                a
            },
        )
    }
    let q = split + 12;
    let end = w - margin;
    label(
        l,
        q,
        y,
        if es {
            "Lista de reproducción"
        } else {
            "Play queue"
        },
        1,
        WHITE,
        end - 36,
        None,
    );
    right(l, end, y, &format!("{:02}", r.lista.len()), 1, a);
    if r.lista.is_empty() && iu.con_biblioteca {
        label(
            l,
            q,
            y + 35,
            if es {
                "A / Enter   Biblioteca"
            } else {
                "A / Enter   Library"
            },
            1,
            a,
            end,
            None,
        );
    }
    let rows = ((bottom - y - 24) / 28).max(1) as usize;
    let start = r.first(rows);
    for (i, item) in r.lista.iter().enumerate().skip(start).take(rows) {
        let yy = y + 23 + (i - start) as i32 * 28;
        let active = r.actual == Some(i) && r.hay_cancion();
        let sel = r.cursor == i;
        let c = if active {
            a
        } else if item.fallo.is_some() {
            MUTE
        } else {
            WHITE
        };
        if sel {
            round(l, q - 6, yy, end - q + 6, 26, 6, tema.panel);
            round(l, q - 6, yy + 6, 3, 14, 1, a)
        }
        if active {
            for (j, v) in [6, 12, 8].into_iter().enumerate() {
                l.caja(q + 6 + j as i32 * 4, yy + 19 - v, 2, v, a)
            }
        } else {
            label(
                l,
                q + 4,
                yy + 6,
                &format!("{:02}", i + 1),
                0,
                MUTE,
                q + 28,
                None,
            )
        }
        label(
            l,
            q + 30,
            yy + 6,
            &item.nombre,
            if sel { 4 } else { 3 },
            c,
            end - 52,
            sel.then_some(iu.ms),
        );
        let d = if item.fallo.is_some() {
            "!".into()
        } else {
            r.dura(i).map(reloj).unwrap_or_else(|| "--:--".into())
        };
        right(l, end - 8, yy + 6, &d, 0, if active { a } else { MUTE })
    }
    let bar = w - 2 * margin - 84;
    let pos =
        (bar as f64 * total.map_or(0., |s| (r.segundos() / s.max(0.001)).clamp(0., 1.))) as i32;
    label(
        l,
        margin,
        bottom + 1,
        &reloj(r.segundos()),
        0,
        WHITE,
        margin + 40,
        None,
    );
    right(
        l,
        end,
        bottom + 1,
        &total.map(reloj).unwrap_or_else(|| "--:--".into()),
        0,
        MUTE,
    );
    round(
        l,
        margin + 42,
        bottom + 6,
        bar,
        4,
        2,
        mix(tema.panel, WHITE, 35),
    );
    round(l, margin + 42, bottom + 6, pos, 4, 2, a);
    round(l, margin + 38 + pos, bottom + 4, 8, 8, 4, a);
    let cy = bottom + 40;
    let mid = w / 2;
    detail::controls(l, mid, cy, r.sonando(), a, tema.background);
    let rep = t(
        iu.idioma,
        match r.repetir {
            Repetir::No => T::RepNo,
            Repetir::Una => T::RepUna,
            Repetir::Todas => T::RepTodas,
        },
    );
    label(
        l,
        margin,
        cy - 6,
        &format!("{}   /   {}", t(iu.idioma, T::Repetir), rep),
        0,
        MUTE,
        mid - 64,
        None,
    );
    right(l, end, cy - 6, &format!("{}%", iu.volumen), 0, WHITE);
    round(l, end - 108, cy - 2, 70, 4, 2, mix(tema.panel, WHITE, 35));
    round(l, end - 108, cy - 2, 70 * iu.volumen as i32 / 100, 4, 2, a);
    let keys = if es {
        "A  Elegir    B  Convertir    X  Pausa    L3  Pantalla    Start  Menú"
    } else {
        "A  Select    B  Convert    X  Pause    L3  Display    Start  Menu"
    };
    label(l, (w - width(keys, 0)) / 2, h - 15, keys, 0, MUTE, w, None)
}

fn menu_rows(iu:&Interfaz)->(usize,i32){
    let space=iu.tam.1-80;
    let step=(space/iu.menu.len().max(1) as i32).clamp(19,23);
    ((space/step).max(1) as usize,step)
}
pub fn menu(l: &mut Lienzo, r: &Reproductor, iu: &Interfaz) {
    let (w, h) = iu.tam;
    let tema = iu.skins.tema;
    let a = tema.accent;
    l.limpiar(tema.background);
    logo(l, 20, 10, a);
    let heading=if iu.seleccion.is_some(){
        if iu.idioma==Idioma::Es {"PISTA"}else{"TRACK"}
    }else{t(iu.idioma,T::Menu)};
    right(l,w-20,15,heading,1,MUTE);
    let pw = w - 340;
    let (filas,step)=menu_rows(iu);
    let inicio = iu.cursor_menu.saturating_sub(filas - 1);
    for (j, (i, o)) in iu
        .menu
        .iter()
        .enumerate()
        .skip(inicio)
        .take(filas)
        .enumerate()
    {
        let y = 53 + j as i32 * step;
        let sel = i == iu.cursor_menu;
        if sel {
            round(l, 16, y - 2, pw, step-1, 5, tema.panel);
            round(l, 16, y + 1, 3, 14, 1, a);
        }
        let s = texto_de_opcion(o, iu, r);
        label(
            l,
            28,
            y,
            &s,
            1,
            if sel { a } else { WHITE },
            pw + 6,
            sel.then_some(iu.ms),
        );
    }
    let x = w - 299;
    let y = h / 2 - 78;
    if iu.menu.first()==Some(&OpcionMenu::Conservar){
        if let Some(c)=&iu.export.confirm{
            let es=iu.idioma==Idioma::Es;
            round(l,x,y-12,275,170,9,tema.panel);
            label(l,x+14,y,if es{"¿Eliminar original?"}else{"Delete original?"},1,AMBAR,w-32,None);
            label(l,x+14,y+30,&c.src.to_string_lossy(),1,WHITE,w-36,Some(iu.ms));
            label(l,x+14,y+70,if es{"Copia guardada"}else{"Saved copy"},1,a,w-36,None);
            label(l,x+14,y+97,&c.dst.to_string_lossy(),1,WHITE,w-36,Some(iu.ms));
            label(l,x+14,y+130,if es{"Esta acción es irreversible"}else{"This cannot be undone"},0,AMBAR,w-32,None);
            return
        }
    }
    if let Some(sel)=&iu.seleccion {
        let es=iu.idioma==Idioma::Es;
        let entry=&sel.pista;
        round(l,x,y-12,275,170,9,tema.panel);
        let all=matches!(iu.menu.get(iu.cursor_menu),Some(OpcionMenu::Guardar(_,true)));
        let title=match (es,all,sel.archivo.is_some()){
            (true,true,true)=>"ARCHIVO COMPLETO",
            (true,true,false)=>"LISTA COMPLETA",
            (true,false,_)=>"PISTA SELECCIONADA",
            (false,true,true)=>"ENTIRE FILE",
            (false,true,false)=>"ENTIRE QUEUE",
            (false,false,_)=>"SELECTED TRACK",
        };
        label(l,x+14,y+3,title,1,a,w-28,None);
        let name=if all {
            format!("{} {}",sel.total(r),if es{"pistas"}else{"tracks"})
        }else{entry.nombre.clone()};
        label(l,x+14,y+28,&name,2,WHITE,w-40,Some(iu.ms));
        let fmt=match iu.menu.get(iu.cursor_menu){
            Some(OpcionMenu::Guardar(f,_))=>format!("{}   ·   ",f.ext().to_uppercase()),
            _=>String::new(),
        };
        label(l,x+14,y+59,&format!("{fmt}44.1 kHz   ·   Stereo"),0,MUTE,w-38,None);
        l.caja(x+14,y+86,245,1,MUTE);
        label(l,x+14,y+98,if es{"Carpeta de destino"}else{"Destination folder"},0,MUTE,w-35,None);
        let dir=iu.destino.as_deref().unwrap_or_else(||Path::new("output/"));
        label(l,x+14,y+118,&dir.to_string_lossy(),1,a,w-35,Some(iu.ms));
        label(l,18,h-24,if es{"A / Enter   Elegir       B / Esc   Volver"}else{"A / Enter   Select       B / Esc   Back"},0,MUTE,w,None);
        return;
    }
    label(l, x, y - 23, "SKIN", 1, a, w, None);
    if iu.skins.nombre()=="Classic HD" {
        let z=if l.hd {2}else{1};
        detail::native(l,classic::remaster::panel(r,iu,z),x,y);
    }else if let Some(amp) = &iu.skins.amp {
        let p = amp.panel(r, iu);
        if amp.pixel_art(){ detail::integer_panel(l,&p,x,y,if l.hd {2}else{1}); } else {detail::bitmap(l, &p, x, y, 275, 116)}
    } else if iu.skins.hifi() {
        hifi::preview(l, x, y, 275, 116, iu)
    } else if iu.skins.original() {
        l.caja(x, y, 275, 116, FONDO);
        l.caja(x, y, 275, 26, CABECERA);
        l.texto(x + 10, y + 5, "WTUNE", CLARO, 2, w);
        for j in 0..5 {
            l.caja(
                x + 10,
                y + 38 + 14 * j,
                220 - j * 13,
                5,
                if j == 0 { VERDE } else { GRIS },
            )
        }
    } else {
        paisaje(l, x, y, 275, 116, tema)
    }
    label(
        l,
        x,
        y + 128,
        iu.skins.nombre(),
        1,
        WHITE,
        w - 20,
        Some(iu.ms),
    );
    let s = if iu.idioma == Idioma::Es {
        "A / Enter   Elegir         < >   Cambiar         B / Esc   Volver"
    } else {
        "A / Enter   Select         < >   Change         B / Esc   Back"
    };
    label(l, (w - width(s, 0)) / 2, h - 24, s, 0, MUTE, w, None)
}

fn pulse_at(iu:&Interfaz,r:&Reproductor,x:i32,y:i32)->Option<usize>{
    let (w,h)=iu.tam;
    if x<(w*47/100).max(295)+6 || x>=w-17 || !(71..h-77).contains(&y){return None}
    let rows=((h-149)/28).max(1) as usize;
    let row=((y-71)/28) as usize;
    let i=r.first(rows)+row;
    (row<rows && i<r.lista.len()).then_some(i)
}

// El ratón y el toque de SDL envían las mismas órdenes que el mando.
pub fn click(
    iu: &mut Interfaz,
    r: &mut Reproductor,
    aj: &mut Ajustes,
    x: i32,
    y: i32,
    button: u8,
) -> Option<Orden> {
    let (w, h) = iu.tam;
    if button==3 && iu.vista==Vista::Biblioteca && y>=if folders::fits(iu){72}else{32}
        && (0..w).contains(&x) && (0..h).contains(&y) && !iu.biblioteca.items.is_empty() {
        let old=iu.biblioteca.cursor;
        if folder_click(iu,r,aj,x,y)==Some(Orden::Tocar) &&
            iu.biblioteca.elegido().is_some_and(|it| !it.carpeta && !playlist::is_list(&it.ruta)) {
            return Some(Orden::Opciones)
        }
        iu.biblioteca.cursor=old;
    }
    if let Some(action)=mouse::press(iu,r,x,y,button){return action;}
    if button != 1 || !(0..w).contains(&x) || !(0..h).contains(&y) {
        return None;
    }
    match iu.vista {
        Vista::Menu => {
            let modern = w >= 550 && h >= 300;
            let (rows, step, y0, left, right) = if modern {
                let (rows,step)=menu_rows(iu);
                (rows,step,51,16,w-324)
            } else {
                let rows = ((h - 56) / 20) as usize;
                let pw = (w - 80).min(460);
                (
                    rows,
                    20,
                    (h - iu.menu.len().min(rows) as i32 * 20 - 24) / 2 + 11,
                    (w - pw) / 2,
                    (w + pw) / 2,
                )
            };
            if x < left || x >= right || y < y0 || y >= y0 + step * rows as i32 {
                return Some(Orden::Atras);
            }
            let n = iu.cursor_menu.saturating_sub(rows - 1) + ((y - y0) / step) as usize;
            let opt = iu.menu.get(n)?;
            iu.cursor_menu = n;
            Some(if matches!(opt, OpcionMenu::Skin | OpcionMenu::Volumen) {
                if x < (left + right) / 2 {
                    Orden::Izquierda
                } else {
                    Orden::Derecha
                }
            } else {
                Orden::Tocar
            })
        }
        Vista::Sonando => {
            if iu.skins.amp.is_some() && classic::fits(w, h) {
                return classic::click(iu, r, aj, x, y);
            }
            if iu.skins.hifi() && hifi::fits(w, h) {
                return hifi::click(iu, r, aj, x, y);
            }
            if y < 40 {
                return Some(Orden::Menu);
            }
            if iu.skins.original() {
                return None;
            }
            let wide = w >= 510 && h >= 308;
            let split = if wide { (w * 47 / 100).max(295) } else { w };
            let bottom = h - 77;
            if iu.skins.amp.is_some() {
                let aw = split - 30;
                let s = (aw as f32 / 275.)
                    .min((bottom - 48 - 83).max(116) as f32 / 116.)
                    .max(1.);
                let u = ((x - 20 - (aw - (275. * s) as i32) / 2) as f32 / s) as i32;
                let v = ((y - 48) as f32 / s) as i32;
                if (88..106).contains(&v) {
                    return match u {
                        16..=38 => Some(Orden::Anterior),
                        39..=61 if !r.sonando() => Some(Orden::Pausa),
                        62..=84 => Some(Orden::Pausa),
                        85..=107 => Some(Orden::Parar),
                        108..=129 => Some(Orden::Siguiente),
                        136..=157 => Some(Orden::Menu),
                        210..=237 => Some(Orden::Repetir),
                        _ => None,
                    };
                }
                if (57..70).contains(&v) && (107..175).contains(&u) {
                    iu.cambiar_volumen(
                        aj,
                        (u - 107) * 100 / 67 - iu.volumen as i32,
                        Instant::now(),
                    );
                    return None;
                }
            }
            if !wide {
                return None;
            }
            if y >= bottom + 18 && y <= bottom + 59 {
                if (x - w / 2).abs() < 21 {
                    return Some(Orden::Pausa);
                }
                if (x - w / 2).abs() < 64 {
                    return Some(if x < w / 2 {
                        Orden::Anterior
                    } else {
                        Orden::Siguiente
                    });
                }
                if x < w / 2 {
                    return Some(Orden::Repetir);
                }
                if (w - 130..=w - 55).contains(&x) {
                    iu.cambiar_volumen(
                        aj,
                        ((x - w + 128) * 100 / 70).clamp(0, 100) - iu.volumen as i32,
                        Instant::now(),
                    );
                }
            }
            if x >= split + 6 && y >= 71 && y < bottom {
                if r.lista.is_empty() && iu.con_biblioteca {
                    return Some(Orden::Tocar);
                }
                if let Some(i)=pulse_at(iu,r,x,y) {
                    r.cursor=i;
                    return Some(Orden::Tocar);
                }
            }
            None
        }
        Vista::Biblioteca | Vista::Explorador => {
            folder_click(iu,r,aj,x,y)
        }
    }
}

fn folder_click(iu:&mut Interfaz,r:&Reproductor,aj:&Ajustes,x:i32,y:i32)->Option<Orden>{
    let (w,h)=iu.tam;
    if folders::fits(iu){return folders::click(iu,r,aj,x,y);}
    if y < 32 {
        return Some(Orden::Menu);
    }
    let ex = iu.vista == Vista::Explorador;
    let grid = !ex && iu.en_rejilla();
    let b = if ex {
        &mut iu.explorador
    } else {
        &mut iu.biblioteca
    };
    if b.items.is_empty() && !ex {
        return Some(Orden::Tocar);
    }
    if y > h - 24 {
        return Some(Orden::Pausa);
    }
    let (y0, y1) = zona_de_hojeo(h, ex, !ex && r.hay_cancion());
    if y < y0 - 3 || y >= y1 {
        return None;
    }
    let i = if grid {
        let (cols, rows, x0) = rejilla(w, y0, y1);
        if x < x0 || y < y0 {
            return None;
        }
        let start = (b.cursor / cols)
            .saturating_sub(rows - 1)
            .min(b.items.len().div_ceil(cols).saturating_sub(rows));
        let col = ((x - x0) / CASILLA_W) as usize;
        let row = ((y - y0) / CASILLA_H) as usize;
        if col >= cols || row >= rows {
            return None;
        }
        (start + row) * cols + col
    } else {
        let rows = ((y1 - y0) / 14).max(1) as usize;
        b.cursor
            .saturating_sub(rows / 2)
            .min(b.items.len().saturating_sub(rows))
            + ((y - y0 + 3) / 14) as usize
    };
    if i >= b.items.len() {
        return None;
    }
    b.cursor = i;
    Some(Orden::Tocar)
}
