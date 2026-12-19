//! El sonido de la Nintendo DS: 16 canales. Cada uno toca una muestra de
//! la memoria (de 8 bits, de 16, o comprimida en ADPCM), y los ocho ultimos
//! pueden dar en su lugar una onda cuadrada (del 8 al 13) o ruido (14 y
//! 15). Cada canal tiene su volumen, su sitio entre izquierda y derecha y
//! su temporizador, que dice a que velocidad avanza por la muestra.
//!
//! Se da ya a 44100 Hz, como lo hace vio2sf: cada canal avanza por su
//! muestra lo que toca por cada muestra de salida. Entre dos muestras del
//! canal se interpola en linea recta (la onda cuadrada y el ruido, no).

use crate::HZ;

/// El reloj del procesador de sonido.
const RELOJ: f64 = 33_513_982.0;

/// Cuantas muestras decodificadas se guardan como mucho de un ADPCM.
const TOPE_ADPCM: usize = 8 << 20;

const PASOS_ADPCM: [u16; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282,
    1411, 1552, 1707, 1878, 2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];
const INDICES_ADPCM: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

#[derive(Clone, Default)]
struct Canal {
    volumen: i32,
    /// Cuanto se baja ademas (0, 1, 2 o 4 bits).
    baja: u32,
    pan: i32,
    ciclo: u32,
    /// 1: al acabar vuelve al punto de bucle. Otra cosa: se para.
    repite: u32,
    /// 0: 8 bits; 1: 16 bits; 2: ADPCM; 3: onda cuadrada o ruido.
    formato: u32,
    sonando: bool,
    dir: u32,
    temporizador: u32,
    bucle_reg: u32,
    largo_reg: u32,
    /// En muestras: donde empieza el bucle y donde acaba la muestra.
    bucle: u32,
    limite: u32,
    pos: f64,
    paso: f64,
    adpcm: Vec<i16>,
    /// El ruido: su registro, hasta donde se ha avanzado y lo que da.
    x: u32,
    ruido_pos: u64,
    ruido: i32,
}

pub struct Spu {
    canales: Vec<Canal>,
    /// Los registros tal como se escribieron (0x400 a 0x51F).
    pub reg: [u8; 0x120],
    pub notas: u64,
}

impl Default for Spu {
    fn default() -> Spu {
        Spu::nuevo()
    }
}

impl Spu {
    pub fn nuevo() -> Spu {
        Spu { canales: vec![Canal::default(); 16], reg: [0; 0x120], notas: 0 }
    }

    /// Escribe un byte en un registro (`r` de 0x400 a 0x51F). `mem` lee la
    /// memoria como la ve el procesador de sonido.
    pub fn escribir(&mut self, r: u32, v: u8, mem: &dyn Fn(u32) -> u8) {
        let i = (r as usize).wrapping_sub(0x400);
        if i >= self.reg.len() {
            return;
        }
        self.reg[i] = v;
        if i >= 0x100 {
            return;
        }
        let (n, que) = (i >> 4, i & 15);
        let base = n << 4;
        let reg32 = |reg: &[u8; 0x120], en: usize| u32::from_le_bytes([reg[en], reg[en + 1], reg[en + 2], reg[en + 3]]);
        let c = &mut self.canales[n];
        match que {
            0 => c.volumen = (v & 0x7F) as i32,
            1 => c.baja = [0, 1, 2, 4][(v & 3) as usize],
            2 => c.pan = (v & 0x7F) as i32,
            3 => {
                c.ciclo = (v & 7) as u32;
                c.repite = ((v >> 3) & 3) as u32;
                c.formato = ((v >> 5) & 3) as u32;
                c.sonando = v & 0x80 != 0;
                if c.sonando {
                    self.arrancar(n, mem);
                }
            }
            4..=7 => c.dir = reg32(&self.reg, base + 4) & 0x07FF_FFFF,
            8 | 9 => {
                c.temporizador = reg32(&self.reg, base + 8) & 0xFFFF;
                c.paso = paso(c.temporizador);
            }
            10 | 11 => {
                c.bucle_reg = reg32(&self.reg, base + 8) >> 16;
                c.medir();
            }
            _ => {
                c.largo_reg = reg32(&self.reg, base + 12) & 0x3F_FFFF;
                c.medir();
            }
        }
    }

    fn arrancar(&mut self, n: usize, mem: &dyn Fn(u32) -> u8) {
        self.notas += 1;
        let c = &mut self.canales[n];
        c.paso = paso(c.temporizador);
        c.medir();
        c.pos = 0.0;
        match c.formato {
            2 => {
                // La cabecera (cuatro bytes: el valor y el indice de
                // partida) cuenta como ocho muestras; despues, dos por byte.
                let limite = (c.limite as usize).min(TOPE_ADPCM);
                c.limite = limite as u32;
                c.bucle = c.bucle.max(8);
                let mut valor = i16::from_le_bytes([mem(c.dir), mem(c.dir.wrapping_add(1))]) as i32;
                let mut indice = ((mem(c.dir.wrapping_add(2)) & 0x7F) as i32).min(88);
                c.adpcm.clear();
                c.adpcm.resize(limite.min(8), 0);
                let mut d = c.dir.wrapping_add(4);
                while c.adpcm.len() < limite {
                    let byte = mem(d);
                    d = d.wrapping_add(1);
                    for trozo in [byte & 15, byte >> 4] {
                        let mut salto = ((trozo & 7) as i32 * 2 + 1) * PASOS_ADPCM[indice as usize] as i32 / 8;
                        if trozo & 8 != 0 {
                            salto = -salto;
                        }
                        indice = (indice + INDICES_ADPCM[(trozo & 7) as usize]).clamp(0, 88);
                        valor = (valor + salto).clamp(-0x8000, 0x7FFF);
                        c.adpcm.push(valor as i16);
                    }
                }
                c.pos = 8.0;
            }
            3 => {
                c.x = 0x7FFF;
                c.ruido_pos = 0;
                c.ruido = 0;
            }
            _ => {}
        }
        if c.limite == 0 && c.formato != 3 {
            self.parar(n);
        }
    }

    fn parar(&mut self, n: usize) {
        self.canales[n].sonando = false;
        self.reg[(n << 4) + 3] &= 0x7F;
    }

    /// La muestra siguiente, a 44100 Hz.
    pub fn muestra(&mut self, mem: &dyn Fn(u32) -> u8) -> (i16, i16) {
        let (mut l, mut r) = (0i32, 0i32);
        for n in 0..16 {
            if !self.canales[n].sonando {
                continue;
            }
            let c = &mut self.canales[n];
            let dato = if c.formato == 3 {
                let en = c.pos as u64;
                if n < 8 {
                    0
                } else if n < 14 {
                    // Ocho pasos por ciclo: bajos primero y altos despues.
                    if c.ciclo != 7 && (en & 7) as u32 >= 7 - c.ciclo {
                        0x7FFF
                    } else {
                        -0x7FFF
                    }
                } else {
                    while c.ruido_pos < en {
                        c.ruido_pos += 1;
                        if c.x & 1 != 0 {
                            c.x >>= 1;
                            c.ruido = -0x7FFF;
                        } else {
                            c.x = (c.x >> 1) ^ 0x6000;
                            c.ruido = 0x7FFF;
                        }
                    }
                    c.ruido
                }
            } else {
                let en = c.pos as u32;
                let una = |en: u32| -> i32 {
                    match c.formato {
                        0 => ((mem(c.dir.wrapping_add(en)) as i8) as i32) << 8,
                        1 => {
                            let d = c.dir.wrapping_add(en.wrapping_mul(2));
                            i16::from_le_bytes([mem(d), mem(d.wrapping_add(1))]) as i32
                        }
                        _ => c.adpcm.get(en as usize).copied().unwrap_or(0) as i32,
                    }
                };
                let a = una(en);
                // La siguiente, para interpolar: al final, la del bucle (o
                // la misma, si no se repite).
                let despues = if en + 1 < c.limite {
                    en + 1
                } else if c.repite == 1 {
                    c.bucle
                } else {
                    en
                };
                let b = una(despues);
                a + ((b - a) as f64 * (c.pos - en as f64)) as i32
            };
            let mut dato = if c.volumen == 127 { dato } else { (dato * c.volumen) >> 7 };
            dato >>= c.baja;
            match c.pan {
                0 => l += dato,
                127 => r += dato,
                p => {
                    l += (dato * (127 - p)) >> 7;
                    r += (dato * p) >> 7;
                }
            }
            c.pos += c.paso;
            if c.formato != 3 && c.pos >= c.limite as f64 {
                let vuelta = c.limite.saturating_sub(c.bucle);
                if c.repite == 1 && vuelta > 0 {
                    while c.pos >= c.limite as f64 {
                        c.pos -= vuelta as f64;
                    }
                } else {
                    self.parar(n);
                }
            }
        }
        let general = (self.reg[0x100] & 0x7F) as i32;
        if general != 0x7F {
            l = (l * general) >> 7;
            r = (r * general) >> 7;
        }
        (l.clamp(-0x8000, 0x7FFF) as i16, r.clamp(-0x8000, 0x7FFF) as i16)
    }

    /// Cuantos canales suenan.
    pub fn sonando(&self) -> usize {
        self.canales.iter().filter(|c| c.sonando).count()
    }
}

impl Canal {
    /// El bucle y el final, de las palabras de 32 bits de los registros a
    /// muestras, segun el formato.
    fn medir(&mut self) {
        let por = [2, 1, 3, 0][self.formato as usize];
        self.bucle = self.bucle_reg << por;
        self.limite = self.bucle + (self.largo_reg << por);
    }
}

/// Cuanto avanza un canal por su muestra en cada muestra de salida.
fn paso(temporizador: u32) -> f64 {
    RELOJ / (HZ as f64 * 2.0) / (0x10000 - temporizador) as f64
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn escribir32(s: &mut Spu, r: u32, v: u32, mem: &dyn Fn(u32) -> u8) {
        for (k, b) in v.to_le_bytes().iter().enumerate() {
            s.escribir(r + k as u32, *b, mem);
        }
    }

    /// El temporizador para que la muestra avance a `hz` muestras por segundo.
    fn temporizador(hz: f64) -> u32 {
        0x10000 - (RELOJ / 2.0 / hz).round() as u32
    }

    #[test]
    fn la_onda_cuadrada_da_su_nota() {
        let nada = |_: u32| 0u8;
        let mut s = Spu::nuevo();
        s.escribir(0x500, 0x7F, &nada);
        // Canal 8, 440 Hz: ocho pasos por ciclo.
        escribir32(&mut s, 0x488, temporizador(440.0 * 8.0), &nada);
        escribir32(&mut s, 0x480, 0x8000_0000 | (3 << 29) | (3 << 24) | (64 << 16) | 127, &nada);
        let mut v = Vec::new();
        for _ in 0..HZ {
            let (l, r) = s.muestra(&nada);
            v.extend([l, r]);
        }
        let f = crate::pruebas_comunes::frecuencia(&v, 0);
        assert!((f - 440.0).abs() < 1.0, "{f}");
        // En el centro, la mitad a cada lado.
        assert!(v.iter().any(|x| *x > 16000) && v.iter().all(|x| x.abs() < 16400));
        // En los canales que no tienen onda cuadrada, silencio.
        let mut s = Spu::nuevo();
        s.escribir(0x500, 0x7F, &nada);
        escribir32(&mut s, 0x400, 0x8000_0000 | (3 << 29) | 127, &nada);
        assert!((0..100).all(|_| s.muestra(&nada) == (0, 0)));
    }

    #[test]
    fn las_muestras_se_repiten_o_se_acaban_y_van_a_su_lado() {
        // 16 muestras de 8 bits en 0x1000: una rampa.
        let mem = |d: u32| if (0x1000..0x1010).contains(&d) { ((d - 0x1000) * 8) as u8 } else { 0 };
        let mut s = Spu::nuevo();
        s.escribir(0x500, 0x7F, &mem);
        escribir32(&mut s, 0x404, 0x1000, &mem);
        escribir32(&mut s, 0x408, temporizador(HZ as f64), &mem);
        escribir32(&mut s, 0x40C, 4, &mem);
        // Una sola vez, todo a la izquierda.
        escribir32(&mut s, 0x400, 0x8000_0000 | (2 << 27) | 127, &mem);
        let v: Vec<_> = (0..40).map(|_| s.muestra(&mem)).collect();
        assert!(v.iter().all(|m| m.1 == 0));
        assert!(v[0].0 == 0 && (v[4].0 as i32 - (32 << 8)).abs() < 8, "{:?}", &v[..6]);
        assert!(v[20..].iter().all(|m| *m == (0, 0)));
        assert_eq!((s.sonando(), s.reg[3] & 0x80), (0, 0));
        // Con bucle (la segunda mitad), a la derecha: no se acaba.
        escribir32(&mut s, 0x408, temporizador(HZ as f64) | (2 << 16), &mem);
        escribir32(&mut s, 0x40C, 2, &mem);
        escribir32(&mut s, 0x400, 0x8000_0000 | (1 << 27) | (127 << 16) | 127, &mem);
        let v: Vec<_> = (0..200).map(|_| s.muestra(&mem)).collect();
        assert!(v.iter().all(|m| m.0 == 0));
        assert!(v[100..].iter().all(|m| m.1 >= 64 << 8));
        assert_eq!(s.sonando(), 1);
    }

    #[test]
    fn el_adpcm_se_decodifica() {
        // Cabecera: valor 100, indice 0. Luego trozos 7 (sube) y F (baja).
        let datos = [100u8, 0, 0, 0, 0x77, 0xFF, 0x00, 0x00];
        let mem = move |d: u32| datos.get(d.wrapping_sub(0x2000) as usize).copied().unwrap_or(0);
        let mut s = Spu::nuevo();
        s.escribir(0x500, 0x7F, &mem);
        escribir32(&mut s, 0x404, 0x2000, &mem);
        escribir32(&mut s, 0x408, temporizador(HZ as f64), &mem);
        escribir32(&mut s, 0x40C, 2, &mem);
        escribir32(&mut s, 0x400, 0x8000_0000 | (2 << 29) | (2 << 27) | 127, &mem);
        let v: Vec<_> = (0..8).map(|_| s.muestra(&mem).0).collect();
        // 7 con paso 7: +13 (15*7/8); indice a 8 (paso 16): +30.
        let cerca = |a: i16, b: i32| (a as i32 - b).abs() <= 1;
        assert!(cerca(v[0], 113) && cerca(v[1], 143), "{v:?}");
        // F con paso 34 (indice 16): -63; y otra vez con paso 73: -136.
        assert!(cerca(v[2], 143 - 63) && cerca(v[3], 143 - 63 - 136), "{v:?}");
    }
}
