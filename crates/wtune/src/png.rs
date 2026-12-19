//! Leer un PNG: lo justo para las caratulas que acompanan a la musica.
//! Entiende lo que un PNG puede traer (gris, color, paleta, con o sin
//! transparencia, de 1 a 16 bits, entrelazado o no) y lo da en ARGB.

use wtune_core::inflate;

pub struct Imagen {
    pub ancho: usize,
    pub alto: usize,
    /// ARGB, una fila detras de otra.
    pub px: Vec<u32>,
}

/// Lo mas grande que se acepta, de lado.
const LADO_MAXIMO: usize = 8192;

fn be32(d: &[u8], i: usize) -> usize {
    u32::from_be_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize
}

/// El filtro de Paeth: de los tres vecinos, el que mas se parece a su suma.
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (ia, ib, ic) = (a as i32, b as i32, c as i32);
    let p = ia + ib - ic;
    let (pa, pb, pc) = ((p - ia).abs(), (p - ib).abs(), (p - ic).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

pub fn leer(d: &[u8]) -> Result<Imagen, String> {
    if d.len() < 33 || &d[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("no es un PNG".into());
    }
    let (mut ancho, mut alto, mut bits, mut tipo, mut entrelazado) = (0usize, 0usize, 0u8, 0u8, false);
    let mut paleta: Vec<u32> = Vec::new();
    // El color que hace de transparente en las imagenes sin canal alfa.
    let mut transparente: Option<[u16; 3]> = None;
    let mut comprimido = Vec::new();
    let mut i = 8;
    while i + 12 <= d.len() {
        let largo = be32(d, i);
        let nombre = &d[i + 4..i + 8];
        let Some(cuerpo) = i.checked_add(8).and_then(|a| d.get(a..a.checked_add(largo)?)) else {
            return Err("el PNG esta cortado".into());
        };
        match nombre {
            b"IHDR" if largo >= 13 => {
                ancho = be32(cuerpo, 0);
                alto = be32(cuerpo, 4);
                bits = cuerpo[8];
                tipo = cuerpo[9];
                entrelazado = cuerpo[12] == 1;
            }
            b"PLTE" => paleta = cuerpo.chunks_exact(3).map(|c| 0xFF00_0000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect(),
            b"tRNS" => match tipo {
                3 => {
                    for (k, a) in cuerpo.iter().enumerate().take(paleta.len()) {
                        paleta[k] = (paleta[k] & 0x00FF_FFFF) | (*a as u32) << 24;
                    }
                }
                0 if largo >= 2 => {
                    let g = u16::from_be_bytes([cuerpo[0], cuerpo[1]]);
                    transparente = Some([g, g, g]);
                }
                2 if largo >= 6 => transparente = Some([u16::from_be_bytes([cuerpo[0], cuerpo[1]]), u16::from_be_bytes([cuerpo[2], cuerpo[3]]), u16::from_be_bytes([cuerpo[4], cuerpo[5]])]),
                _ => {}
            },
            b"IDAT" => comprimido.extend_from_slice(cuerpo),
            b"IEND" => break,
            _ => {}
        }
        i += 12 + largo;
    }
    let canales = match tipo {
        0 | 3 => 1,
        4 => 2,
        2 => 3,
        6 => 4,
        _ => return Err(format!("PNG de un tipo que no existe ({tipo})")),
    };
    let bits_validos = match tipo {
        0 => matches!(bits, 1 | 2 | 4 | 8 | 16),
        3 => matches!(bits, 1 | 2 | 4 | 8),
        _ => matches!(bits, 8 | 16),
    };
    if ancho == 0 || alto == 0 || ancho > LADO_MAXIMO || alto > LADO_MAXIMO || !bits_validos {
        return Err(format!("PNG de {ancho}x{alto} y {bits} bits: no se acepta"));
    }
    if tipo == 3 && paleta.is_empty() {
        return Err("PNG de paleta sin paleta".into());
    }
    let bits_px = canales * bits as usize;
    let bytes_px = bits_px.div_ceil(8);
    let fila_de = |w: usize| (w * bits_px).div_ceil(8);
    // Las pasadas: una sola, o las siete del entrelazado (donde empieza y
    // cada cuanto va cada una, a lo ancho y a lo alto).
    let pasadas: &[(usize, usize, usize, usize)] = if entrelazado { &[(0, 8, 0, 8), (4, 8, 0, 8), (0, 4, 4, 8), (2, 4, 0, 4), (0, 2, 2, 4), (1, 2, 0, 2), (0, 1, 1, 2)] } else { &[(0, 1, 0, 1)] };
    let medida = |total: usize, desde: usize, cada: usize| if total > desde { (total - desde).div_ceil(cada) } else { 0 };
    let esperado: usize = pasadas.iter().map(|(x0, dx, y0, dy)| (medida(ancho, *x0, *dx), medida(alto, *y0, *dy))).filter(|(w, h)| *w > 0 && *h > 0).map(|(w, h)| h * (1 + fila_de(w))).sum();
    let datos = inflate::inflate_zlib(&comprimido, esperado + 64).map_err(|e| format!("el PNG no se descomprime: {e}"))?;
    if datos.len() < esperado {
        return Err("al PNG le faltan filas".into());
    }
    let mut px = vec![0u32; ancho * alto];
    let mut en = 0;
    for (x0, dx, y0, dy) in pasadas {
        let (w, h) = (medida(ancho, *x0, *dx), medida(alto, *y0, *dy));
        if w == 0 || h == 0 {
            continue;
        }
        let largo = fila_de(w);
        let mut anterior = vec![0u8; largo];
        let mut fila = vec![0u8; largo];
        for y in 0..h {
            let filtro = datos[en];
            fila.copy_from_slice(&datos[en + 1..en + 1 + largo]);
            en += 1 + largo;
            for k in 0..largo {
                let a = if k >= bytes_px { fila[k - bytes_px] } else { 0 };
                let b = anterior[k];
                let c = if k >= bytes_px { anterior[k - bytes_px] } else { 0 };
                fila[k] = fila[k].wrapping_add(match filtro {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => ((a as u16 + b as u16) / 2) as u8,
                    4 => paeth(a, b, c),
                    _ => return Err(format!("PNG con un filtro que no existe ({filtro})")),
                });
            }
            // El valor de un canal, llevado a 16 bits para comparar con el
            // transparente y a 8 para pintar.
            let canal = |x: usize, c: usize| -> u16 {
                match bits {
                    8 => fila[x * canales + c] as u16,
                    16 => u16::from_be_bytes([fila[(x * canales + c) * 2], fila[(x * canales + c) * 2 + 1]]),
                    _ => {
                        let bit = x * bits as usize;
                        ((fila[bit / 8] >> (8 - bits as usize - bit % 8)) & ((1 << bits) - 1)) as u16
                    }
                }
            };
            let a8 = |v: u16| -> u32 {
                match bits {
                    16 => (v >> 8) as u32,
                    8 => v as u32,
                    // De menos bits, repartido de negro a blanco.
                    _ => v as u32 * 255 / ((1u32 << bits) - 1),
                }
            };
            for x in 0..w {
                let color = match tipo {
                    3 => paleta.get(canal(x, 0) as usize).copied().unwrap_or(0xFF00_0000),
                    0 | 4 => {
                        let g = canal(x, 0);
                        let alfa = if tipo == 4 { a8(canal(x, 1)) } else if transparente == Some([g, g, g]) { 0 } else { 255 };
                        alfa << 24 | a8(g) * 0x01_0101
                    }
                    _ => {
                        let (r, g, b) = (canal(x, 0), canal(x, 1), canal(x, 2));
                        let alfa = if tipo == 6 { a8(canal(x, 3)) } else if transparente == Some([r, g, b]) { 0 } else { 255 };
                        alfa << 24 | a8(r) << 16 | a8(g) << 8 | a8(b)
                    }
                };
                px[(y0 + y * dy) * ancho + x0 + x * dx] = color;
            }
            std::mem::swap(&mut anterior, &mut fila);
        }
    }
    Ok(Imagen { ancho, alto, px })
}

impl Imagen {
    /// La imagen encogida (o agrandada) para que quepa en un cuadro de
    /// `lado`, sin deformarla, y puesta sobre un `fondo`. Al encoger, cada
    /// punto es la media de los que le tocan.
    pub fn miniatura(&self, lado: usize, fondo: u32) -> Imagen {
        let mayor = self.ancho.max(self.alto);
        let (w, h) = ((self.ancho * lado / mayor).max(1), (self.alto * lado / mayor).max(1));
        let mut px = Vec::with_capacity(w * h);
        let (fr, fg, fb) = ((fondo >> 16 & 255) as u64, (fondo >> 8 & 255) as u64, (fondo & 255) as u64);
        for y in 0..h {
            let (y0, y1) = (y * self.alto / h, ((y + 1) * self.alto / h).max(y * self.alto / h + 1).min(self.alto));
            for x in 0..w {
                let (x0, x1) = (x * self.ancho / w, ((x + 1) * self.ancho / w).max(x * self.ancho / w + 1).min(self.ancho));
                let (mut r, mut g, mut b, mut n) = (0u64, 0u64, 0u64, 0u64);
                for yy in y0..y1 {
                    for p in &self.px[yy * self.ancho + x0..yy * self.ancho + x1] {
                        let a = (p >> 24) as u64;
                        r += (p >> 16 & 255) as u64 * a + fr * (255 - a);
                        g += (p >> 8 & 255) as u64 * a + fg * (255 - a);
                        b += (p & 255) as u64 * a + fb * (255 - a);
                        n += 255;
                    }
                }
                px.push(0xFF00_0000 | ((r / n) as u32) << 16 | ((g / n) as u32) << 8 | (b / n) as u32);
            }
        }
        Imagen { ancho: w, alto: h, px }
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    fn trozo(nombre: &[u8; 4], cuerpo: &[u8]) -> Vec<u8> {
        let mut t = (cuerpo.len() as u32).to_be_bytes().to_vec();
        t.extend_from_slice(nombre);
        t.extend_from_slice(cuerpo);
        let mut para_crc = nombre.to_vec();
        para_crc.extend_from_slice(cuerpo);
        t.extend(inflate::crc32(&para_crc).to_be_bytes());
        t
    }

    /// Un PNG con estas filas ya filtradas (cada una con su byte de filtro
    /// delante), guardadas sin comprimir.
    pub fn png(ancho: u32, alto: u32, bits: u8, tipo: u8, entrelazado: bool, extra: &[(&[u8; 4], Vec<u8>)], filas: &[u8]) -> Vec<u8> {
        let mut d = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut cabecera = ancho.to_be_bytes().to_vec();
        cabecera.extend(alto.to_be_bytes());
        cabecera.extend([bits, tipo, 0, 0, entrelazado as u8]);
        d.extend(trozo(b"IHDR", &cabecera));
        for (n, c) in extra {
            d.extend(trozo(n, c));
        }
        let mut z = vec![0x78, 0x01];
        let mut resto = filas;
        loop {
            let n = resto.len().min(65535);
            z.push((n == resto.len()) as u8);
            z.extend((n as u16).to_le_bytes());
            z.extend((!(n as u16)).to_le_bytes());
            z.extend_from_slice(&resto[..n]);
            resto = &resto[n..];
            if resto.is_empty() {
                break;
            }
        }
        z.extend(inflate::adler32(filas).to_be_bytes());
        d.extend(trozo(b"IDAT", &z));
        d.extend(trozo(b"IEND", &[]));
        d
    }

    /// Un PNG de color liso, de los corrientes (8 bits, RGB).
    pub fn liso(ancho: u32, alto: u32, rgb: [u8; 3]) -> Vec<u8> {
        let mut filas = Vec::new();
        for _ in 0..alto {
            filas.push(0);
            for _ in 0..ancho {
                filas.extend(rgb);
            }
        }
        png(ancho, alto, 8, 2, false, &[], &filas)
    }

    #[test]
    fn los_filtros_deshacen_lo_que_hicieron() {
        // 3x3 en RGB, una fila con cada filtro; la imagen es un degradado.
        let original: Vec<[u8; 3]> = (0..9u8).map(|i| [i * 20, 200 - i * 10, i * i]).collect();
        let plano: Vec<u8> = original.iter().flatten().copied().collect();
        let fila = |y: usize| &plano[y * 9..y * 9 + 9];
        let mut filas = Vec::new();
        for (y, filtro) in [1u8, 3, 4].into_iter().enumerate() {
            filas.push(filtro);
            for k in 0..9 {
                let a = if k >= 3 { fila(y)[k - 3] } else { 0 };
                let b = if y > 0 { fila(y - 1)[k] } else { 0 };
                let c = if y > 0 && k >= 3 { fila(y - 1)[k - 3] } else { 0 };
                let quita = match filtro {
                    1 => a,
                    3 => ((a as u16 + b as u16) / 2) as u8,
                    _ => paeth(a, b, c),
                };
                filas.push(fila(y)[k].wrapping_sub(quita));
            }
        }
        let i = leer(&png(3, 3, 8, 2, false, &[], &filas)).unwrap();
        let esperado: Vec<u32> = original.iter().map(|c| 0xFF00_0000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect();
        assert_eq!(i.px, esperado);
    }

    #[test]
    fn paleta_grises_transparencias_y_entrelazado() {
        // Paleta de 2 bits: cuatro puntos por byte; el color 1 es medio
        // transparente.
        let paleta = vec![255, 0, 0, 0, 255, 0, 0, 0, 255];
        let i = leer(&png(4, 1, 2, 3, false, &[(b"PLTE", paleta), (b"tRNS", vec![255, 128])], &[0, 0b00_01_10_01])).unwrap();
        assert_eq!(i.px, [0xFFFF_0000, 0x8000_FF00, 0xFF00_00FF, 0x8000_FF00]);
        // Gris de 1 bit y de 16, y gris con alfa.
        assert_eq!(leer(&png(3, 1, 1, 0, false, &[], &[0, 0b1010_0000])).unwrap().px, [0xFFFF_FFFF, 0xFF00_0000, 0xFFFF_FFFF]);
        assert_eq!(leer(&png(1, 1, 16, 0, false, &[], &[0, 0x80, 0x12])).unwrap().px, [0xFF80_8080]);
        assert_eq!(leer(&png(1, 1, 8, 4, false, &[], &[0, 0x40, 0x20])).unwrap().px, [0x2040_4040]);
        // RGBA, y RGB con un color que hace de transparente.
        assert_eq!(leer(&png(1, 1, 8, 6, false, &[], &[0, 1, 2, 3, 4])).unwrap().px, [0x0401_0203]);
        assert_eq!(leer(&png(2, 1, 8, 2, false, &[(b"tRNS", vec![0, 9, 0, 9, 0, 9])], &[0, 9, 9, 9, 9, 9, 8])).unwrap().px, [0x0009_0909, 0xFF09_0908]);
        // Entrelazado, 3x3 en gris de 8 bits: los puntos llegan en siete
        // pasadas (aqui solo tienen algo la 1, la 4, la 5, la 6 y la 7).
        let filas = [0, 10, /* p4 */ 0, 30, /* p5 */ 0, 70, 90, /* p6 */ 0, 20, 0, 80, /* p7 */ 0, 40, 50, 60];
        let i = leer(&png(3, 3, 8, 0, true, &[], &filas)).unwrap();
        let grises: Vec<u32> = i.px.iter().map(|p| p & 255).collect();
        assert_eq!(grises, [10, 20, 30, 40, 50, 60, 70, 80, 90]);
        // Lo que no es un PNG, o esta cortado, se dice.
        assert!(leer(b"GIF89a").is_err());
        let entero = liso(4, 4, [1, 2, 3]);
        assert!(leer(&entero[..entero.len() - 30]).is_err());
        assert!(leer(&png(0, 4, 8, 2, false, &[], &[])).is_err());
    }

    #[test]
    fn la_miniatura_cabe_en_su_cuadro_sin_deformarse() {
        // 200x100: la mitad izquierda roja y la derecha azul.
        let mut filas = Vec::new();
        for _ in 0..100 {
            filas.push(0);
            for x in 0..200 {
                filas.extend(if x < 100 { [255, 0, 0] } else { [0, 0, 255] });
            }
        }
        let m = leer(&png(200, 100, 8, 2, false, &[], &filas)).unwrap().miniatura(96, 0xFF00_0000);
        assert_eq!((m.ancho, m.alto), (96, 48));
        assert_eq!((m.px[0], m.px[95], m.px[47 * 96 + 10]), (0xFFFF_0000, 0xFF00_00FF, 0xFFFF_0000));
        // Una pequena se agranda; y lo transparente deja ver el fondo.
        let m = leer(&png(1, 1, 8, 6, false, &[], &[0, 255, 255, 255, 0])).unwrap().miniatura(8, 0xFF12_3456);
        assert_eq!((m.ancho, m.alto, m.px[63]), (8, 8, 0xFF12_3456));
    }
}
