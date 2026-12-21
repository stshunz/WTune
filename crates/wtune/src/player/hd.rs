//! Composición de capas y tipografía en alta resolución.
use super::*;

pub struct Texto {
    x: i32,
    y: i32,
    s: String,
    size: usize,
    col: u32,
    end: i32,
    ms: Option<u64>,
}

impl Texto { pub(super) fn above(&self,y:i32)->bool { self.y<2*y } }
fn glyph_hd(c: char, size: usize) -> &'static [u8] {
    let code = if (32..=255).contains(&(c as usize)) {
        c as usize
    } else {
        63
    };
    let p = (size * 224 + code - 32) * 2305;
    &include_bytes!("../letras_hd.bin")[p..p + 2305]
}

pub fn logical_width(s: &str, size: usize) -> i32 {
    (s.chars().map(|c| glyph_hd(c, size)[0] as i32).sum::<i32>() + 1) / 2
}

pub fn enqueue(
    l: &mut Lienzo,
    x: i32,
    y: i32,
    s: &str,
    size: usize,
    col: u32,
    end: i32,
    ms: Option<u64>,
) {
    let x = x * 2;
    let end = end * 2;
    if ms.is_some() && s.chars().map(|c| glyph_hd(c, size)[0] as i32).sum::<i32>() > end - x {
        l.rodando = true;
    }
    l.rotulos.push(Texto {
        x,
        y: y * 2,
        s: s.to_owned(),
        size,
        col,
        end,
        ms,
    });
}

pub fn compose(l: &Lienzo, buf: &mut Vec<u32>, aviso: bool) {
    let w = l.ancho * 2;
    buf.resize(w * l.alto * 2, 0);
    for (row, scaled) in l.px.chunks_exact(l.ancho).zip(buf.chunks_exact_mut(2 * w)) {
        let (first, next) = scaled.split_at_mut(w);
        for (pair, pixel) in first.chunks_exact_mut(2).zip(row) {
            pair.fill(*pixel)
        }
        next.copy_from_slice(first);
    }
    for layer in &l.layers {
        layer.draw(buf, w, aviso);
    }
    for dial in &l.agujas { dial.scale(buf, w); }
    for text in &l.rotulos {
        let mut at = text.x;
        if let Some(ms) = text.ms {
            let overflow = text
                .s
                .chars()
                .map(|c| glyph_hd(c, text.size)[0] as i32)
                .sum::<i32>()
                - (text.end - text.x);
            if overflow > 0 {
                let phase = (ms / 15 % (overflow as u64 * 2 + 180)) as i32;
                at -= (phase - 90)
                    .min(2 * overflow + 180 - phase)
                    .clamp(0, overflow);
            }
        }
        for c in text.s.chars() {
            if at >= text.end {
                break;
            }
            let b = glyph_hd(c, text.size);
            let step = b[0] as i32;
            let left = (text.x.max(0) - at).max(0);
            let right = (text.end.min(w as i32) - at).min(48).min(step + 4);
            if left < right {
                for j in 0..48 {
                    let py = text.y + j;
                    if py < 0 || py >= l.alto as i32 * 2 {
                        continue;
                    }
                    for i in left..right {
                        let a = b[(1 + j * 48 + i) as usize];
                        if a == 0 {
                            continue;
                        }
                        let px = at + i;
                        if aviso
                            && (72..124).contains(&py)
                            && (w as i32 - 312..w as i32 - 24).contains(&px)
                        {
                            continue;
                        }
                        let p = py as usize * w + px as usize;
                        buf[p] = mix(buf[p], text.col, a as i32);
                    }
                }
            }
            at += step;
        }
    }
    // El puntero pasa por delante de la serigrafía de la escala.
    for needle in &l.agujas {
        needle.draw(buf, w);
    }
}

// Coordenadas de diseño y ampliación final. Se conserva el tamaño de Deck.
pub fn layout(w: i32, h: i32, full: bool, percent: i32) -> (i32, i32, i32) {
    let (a, b) = if full && w >= 1440 && h >= 900 {
        if percent == 0 {
            (w * 5 / 6, h * 5 / 6)
        } else {
            (w * percent / 100, h * percent / 100)
        }
    } else {
        (w, h)
    };
    let scale = if b >= 640 && a >= 1000 {
        2 * (b / 720).max(1)
    } else {
        1
    };
    ((a / scale).max(320), (b / scale).max(200), scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_hd() {
        assert_eq!(layout(1920, 1080, true, 0), (800, 450, 2));
        assert_eq!(layout(1920, 1080, false, 0), (960, 540, 2));
        assert_eq!(layout(1920, 1080, true, 100), (960, 540, 2));
        assert_eq!(layout(1280, 800, true, 0), (640, 400, 2));
        assert_eq!(layout(3840, 2160, true, 0), (800, 450, 4));
    }
    #[test]
    fn tiempo_completo() {
        let mut l = Lienzo::nuevo(100, 30);
        l.hd = true;
        right(&mut l, 95, 0, "0:38", 0, WHITE);
        let t = &l.rotulos[0];
        let longitud =
            t.s.chars()
                .map(|c| glyph_hd(c, t.size)[0] as i32)
                .sum::<i32>();
        assert!((0..=1).contains(&(t.end - t.x - longitud)));
    }
    #[test]
    fn texto_nativo() {
        let mut l = Lienzo::nuevo(180, 30);
        l.hd = true;
        label(&mut l, 0, 0, "Bit Garden", 3, WHITE, 180, None);
        let mut v = vec![];
        compose(&l, &mut v, false);
        assert!(v.chunks_exact(2).any(|p| p[0] != p[1]));
        assert!(v.chunks_exact(720).any(|p| p[..360] != p[360..]));
    }
}
