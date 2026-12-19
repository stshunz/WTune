//! Composición de gráficos al tamaño de salida, antes de los rótulos HD.
use super::*;

pub struct Layer {
    x: usize,
    y: usize,
    width: usize,
    pixels: Vec<u32>,
}
impl Layer {
    pub fn draw(&self, out: &mut [u32], stride: usize, aviso: bool) {
        for (dy, row) in self.pixels.chunks_exact(self.width).enumerate() {
            let y = self.y + dy;
            let start = y * stride + self.x;
            let dest = &mut out[start..start + self.width];
            if aviso && (72..124).contains(&y) {
                for (i, p) in row.iter().enumerate() {
                    if !(stride - 312..stride - 24).contains(&(self.x + i)) {
                        dest[i] = *p;
                    }
                }
            } else {
                dest.copy_from_slice(row);
            }
        }
    }
}

// Catmull-Rom separable. Muestreo en el centro de cada píxel, sin leer
// fuera del sprite. Los cuatro pesos suman exactamente 256.
fn axis(src: usize, dst: usize, sharp: bool) -> Vec<([usize; 4], [i32; 4])> {
    (0..dst)
        .map(|i| {
            let p = (i as f64 + 0.5) * src as f64 / dst as f64 - 0.5;
            let j = p.floor() as i32;
            let t = p - j as f64;
            // Solo al ampliar: limita la transición entre dos texels a un píxel
            // de salida. En escalas enteras cada texel mantiene su color exacto.
            let t = if sharp && dst >= 2 * src {
                (0.5 + (t - 0.5) * dst as f64 / src as f64).clamp(0., 1.)
            } else {
                t
            };
            let a = (-128. * t * (1. - t) * (1. - t)).round() as i32;
            let c = (128. * t * (1. + 4. * t - 3. * t * t)).round() as i32;
            let d = (-128. * t * t * (1. - t)).round() as i32;
            (
                [-1, 0, 1, 2].map(|k| (j + k).clamp(0, src as i32 - 1) as usize),
                [a, 256 - a - c - d, c, d],
            )
        })
        .collect()
}
fn sample(p: [u32; 4], k: [i32; 4]) -> u32 {
    let channel = |s: u32| {
        let [a, b, c, d] = p.map(|v| ((v >> s) & 255) as i32);
        (((a * k[0] + b * k[1] + c * k[2] + d * k[3] + 128) >> 8).clamp(0, 255) as u32) << s
    };
    0xff000000 | channel(0) | channel(8) | channel(16)
}
// Replicar la cuadrícula original, sin interpolar ni redondear 825 a 826.
pub fn native(l:&mut Lienzo,b:Lienzo,x:i32,y:i32){
    let f=if l.hd{2}else{1};
    if x<0 || y<0 || x as usize*f+b.ancho>l.ancho*f || y as usize*f+b.alto>l.alto*f{return;}
    if l.hd {l.layers.push(Layer{x:x as usize*f,y:y as usize*f,width:b.ancho,pixels:b.px});}
    else {l.imagen(x,y,b.ancho,&b.px);}
}
pub fn integer_panel(l: &mut Lienzo, b: &Lienzo, x: i32, y: i32, zoom: usize) {
    let f = if l.hd { 2 } else { 1 };
    let width = b.ancho * zoom;
    let height = b.alto * zoom;
    if zoom == 0
        || x < 0
        || y < 0
        || x as usize * f + width > l.ancho * f
        || y as usize * f + height > l.alto * f
    {
        return;
    }
    if !l.hd && zoom == 1 {
        l.imagen(x, y, b.ancho, &b.px);
        return;
    }
    let mut pixels = vec![0; width * height];
    for (row, block) in
        b.px.chunks_exact(b.ancho)
            .zip(pixels.chunks_exact_mut(width * zoom))
    {
        let (first, rest) = block.split_at_mut(width);
        for (c, run) in row.iter().zip(first.chunks_exact_mut(zoom)) {
            run.fill(*c);
        }
        for copy in rest.chunks_exact_mut(width) {
            copy.copy_from_slice(first);
        }
    }
    if l.hd {
        l.layers.push(Layer {
            x: x as usize * f,
            y: y as usize * f,
            width,
            pixels,
        });
    } else {
        l.imagen(x, y, width, &pixels);
    }
}
pub fn bitmap(l: &mut Lienzo, b: &Lienzo, x: i32, y: i32, w: i32, h: i32) {
    if w <= 0 || h <= 0 || x < 0 || y < 0 || x + w > l.ancho as i32 || y + h > l.alto as i32 {
        return;
    }
    let f = if l.hd { 2 } else { 1 };
    let (dw, dh) = (w as usize * f, h as usize * f);
    // Reservar el ajuste de píxel para los rótulos y mandos pequeños.
    // Mantener la interpolación suave en las carcasas y botones circulares.
    let crisp = |row: usize| match (b.ancho, b.alto) {
        (275, 116) => row < 39 || (56..70).contains(&row) || (89..105).contains(&row),
        (354, 149) => false,
        _ => b.alto <= 38,
    };
    let col = axis(b.ancho, dw, false);
    let aligned = axis(b.ancho, dw, true);
    let mut tmp = Vec::with_capacity(dw * b.alto);
    for (j, row) in b.px.chunks_exact(b.ancho).enumerate() {
        for &(idx, k) in if crisp(j) { &aligned } else { &col } {
            tmp.push(sample(idx.map(|i| row[i]), k));
        }
    }
    let mut pixels = Vec::with_capacity(dw * dh);
    let vertical = axis(b.alto, dh, true);
    for (j, soft) in axis(b.alto, dh, false).into_iter().enumerate() {
        let (idx, k) = if crisp(j * b.alto / dh) {
            vertical[j]
        } else {
            soft
        };
        let rows = idx.map(|j| &tmp[j * dw..(j + 1) * dw]);
        for i in 0..dw {
            pixels.push(sample(rows.map(|r| r[i]), k));
        }
    }
    if l.hd {
        l.layers.push(Layer {
            x: x as usize * f,
            y: y as usize * f,
            width: dw,
            pixels,
        });
    } else {
        l.imagen(x, y, dw, &pixels);
    }
}

pub fn border(l: &mut Lienzo, x: i32, y: i32, w: i32, h: i32) {
    if !l.hd {
        return;
    }
    let mut b = Lienzo::nuevo(w as usize, h as usize);
    for (j, row) in b.px.chunks_exact_mut(w as usize).enumerate() {
        let p = (y as usize + j) * l.ancho + x as usize;
        row.copy_from_slice(&l.px[p..p + w as usize]);
    }
    bitmap(l, &b, x, y, w, h);
}

pub fn controls(l: &mut Lienzo, mx: i32, my: i32, playing: bool, accent: u32, bg: u32) {
    let f = if l.hd { 2 } else { 1 };
    let width = 112 * f;
    let mut pixels = Vec::with_capacity(width * 36 * f);
    for j in 0..36 * f {
        for i in 0..width {
            let x = (i as f32 + 0.5) / f as f32 - 56.;
            let y = ((j as f32 + 0.5) / f as f32 - 18.).abs();
            let blend = |a, b, d: f32| {
                mix(
                    a,
                    b,
                    ((d * f as f32 + 0.5).clamp(0., 1.) * 255.).round() as i32,
                )
            };
            let triangle = |u: f32| (u + 5.).min((6. - u - y * 1.6) * 0.53);
            let p = if x.abs() < 20. {
                let disc = blend(bg, accent, 17. - (x * x + y * y).sqrt());
                let icon = if playing {
                    (2. - (x.abs() - 3.5).abs()).min(6.5 - y)
                } else {
                    triangle(x - 1.)
                };
                blend(disc, bg, icon)
            } else {
                let u = x.abs();
                blend(
                    bg,
                    WHITE,
                    triangle(u - 46.).max((1. - (u - 53.).abs()).min(6.5 - y)),
                )
            };
            pixels.push(p)
        }
    }
    if l.hd {
        l.layers.push(Layer {
            x: (mx - 56) as usize * f,
            y: (my - 18) as usize * f,
            width,
            pixels,
        });
    } else {
        l.imagen(mx - 56, my - 18, width, &pixels);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edges_and_flat_color() {
        for n in [1, 12, 275, 736] {
            for (idx, k) in axis(275, n, true) {
                assert!(idx.iter().all(|i| *i < 275));
                assert_eq!(sample([0xff12a7ce; 4], k), 0xff12a7ce);
            }
        }
    }
    #[test]
    fn integer_scale_preserves_thin_strokes() {
        let src = [0xff0b1720, 0xffeefaff, 0xff0b1720];
        for (i, (idx, k)) in axis(3, 6, true).into_iter().enumerate() {
            assert_eq!(sample(idx.map(|j| src[j]), k), src[i / 2]);
        }
    }
    #[test]
    fn odd_width_no_blur() {
        let mut l = Lienzo::nuevo(413, 174);
        l.hd = true;
        let mut b = Lienzo::nuevo(275, 116);
        for (i, c) in b.px.iter_mut().enumerate() {
            *c = 0xff000000 | i as u32;
        }
        integer_panel(&mut l, &b, 0, 0, 3);
        let mut out = vec![0; 826 * 348];
        l.layers[0].draw(&mut out, 826, false);
        for row in 0..348 {
            for col in 0..825 {
                assert_eq!(out[row * 826 + col], b.px[row / 3 * 275 + col / 3]);
            }
            assert_eq!(out[row * 826 + 825], 0);
        }
    }
    #[test]
    fn smooth_disc() {
        let mut l = Lienzo::nuevo(200, 100);
        l.hd = true;
        controls(&mut l, 100, 50, true, 0xffffffff, 0xff000000);
        let p = &l.layers[0].pixels;
        assert!(p.iter().any(|v| *v != 0xffffffff && *v != 0xff000000));
        for y in 0..72 {
            for x in 76..148 {
                assert_eq!(p[y * 224 + x], p[(71 - y) * 224 + 223 - x]);
            }
        }
    }
}
