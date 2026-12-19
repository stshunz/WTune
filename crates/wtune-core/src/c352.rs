//! El C352 de Namco: el chip de muestras de sus placas de los noventa
//! (System 11, 12, 22, 23...: Tekken, Ridge Racer, Soul Edge). 32 voces de
//! muestras de 8 bits (lineales o comprimidas con ley mu) sacadas de una
//! ROM, con vuelta hacia delante, hacia atras o de ida y vuelta, ruido,
//! volumen por cada uno de sus cuatro altavoces (dos delante y dos detras)
//! con inversion de fase, e interpolacion entre muestras.
//!
//! Sigue el de MAME (R. Belmont, reescrito por superctr), tal como va en
//! libvgm: la misma aritmetica.

use crate::HZ;

const BUSY: u16 = 0x8000;
const KEYON: u16 = 0x4000;
const KEYOFF: u16 = 0x2000;
const LOOPHIST: u16 = 0x0800;
const PHASERL: u16 = 0x0200;
const PHASEFL: u16 = 0x0100;
const PHASEFR: u16 = 0x0080;
const LDIR: u16 = 0x0040;
const LINK: u16 = 0x0020;
const NOISE: u16 = 0x0010;
const MULAW: u16 = 0x0008;
const FILTER: u16 = 0x0004;
const LOOP: u16 = 0x0002;
const REVERSE: u16 = 0x0001;

#[derive(Clone, Copy, Default)]
struct Voz {
    pos: u32,
    contador: u32,
    muestra: i16,
    anterior: i16,
    /// Los ocho registros: volumen delante y detras, frecuencia, marcas,
    /// banco, principio, final y vuelta.
    reg: [u16; 8],
    vol: [u8; 4],
}

pub struct C352 {
    v: [Voz; 32],
    azar: u16,
    rom: Vec<u8>,
    mascara: usize,
    /// El fichero dice que la placa no tiene altavoces traseros.
    sin_traseros: bool,
    ley_mu: [i16; 256],
    por_muestra: f64,
    fase: f64,
    ultima: (f64, f64),
}

impl C352 {
    /// `reloj` es el del chip ya corregido con el divisor de la cabecera
    /// del VGM; el chip saca una muestra cada 288 ciclos.
    pub fn nuevo(reloj: u32, sin_traseros: bool) -> C352 {
        let mut ley_mu = [0i16; 256];
        let mut j = 0i16;
        for i in 0..128 {
            ley_mu[i] = j << 5;
            j += match i {
                0..=15 => 1,
                16..=23 => 2,
                24..=47 => 4,
                48..=99 => 8,
                _ => 16,
            };
        }
        for i in 128..256 {
            ley_mu[i] = !ley_mu[i - 128] & !0x1f;
        }
        C352 { v: [Voz::default(); 32], azar: 0x1234, rom: Vec::new(), mascara: 0, sin_traseros, ley_mu, por_muestra: (reloj as f64 / 288.0) / HZ as f64, fase: 0.0, ultima: (0.0, 0.0) }
    }

    /// Un trozo de la ROM de muestras (un bloque de datos del VGM).
    pub fn cargar_rom(&mut self, total: usize, desde: usize, datos: &[u8]) {
        let total = total.min(1 << 24);
        if self.rom.len() != total {
            self.rom = vec![0xFF; total];
            self.mascara = total.next_power_of_two().max(1) - 1;
        }
        if desde < total {
            let n = datos.len().min(total - desde);
            self.rom[desde..desde + n].copy_from_slice(&datos[..n]);
        }
    }

    pub fn escribir(&mut self, dir: u16, dato: u16) {
        if dir < 0x100 {
            self.v[(dir / 8) as usize].reg[(dir % 8) as usize] = dato;
        } else if dir == 0x202 {
            // Se ejecutan las pulsaciones y las sueltas pendientes.
            for v in self.v.iter_mut() {
                if v.reg[3] & KEYON != 0 {
                    v.pos = ((v.reg[4] as u32) << 16) | v.reg[5] as u32;
                    v.muestra = 0;
                    v.anterior = 0;
                    v.contador = 0xffff;
                    v.reg[3] |= BUSY;
                    v.reg[3] &= !(KEYON | LOOPHIST);
                    v.vol = [0; 4];
                } else if v.reg[3] & KEYOFF != 0 {
                    v.reg[3] &= !(BUSY | KEYOFF);
                    v.contador = 0xffff;
                }
            }
        }
    }

    fn traer(&mut self, n: usize) {
        let v = &mut self.v[n];
        v.anterior = v.muestra;
        let marcas = v.reg[3];
        if marcas & NOISE != 0 {
            self.azar = (self.azar >> 1) ^ ((self.azar & 1).wrapping_neg() & 0xfff6);
            v.muestra = self.azar as i16;
            return;
        }
        let s = self.rom.get(v.pos as usize & self.mascara).copied().unwrap_or(0xFF);
        v.muestra = if marcas & MULAW != 0 { self.ley_mu[s as usize] } else { ((s as i8) as i16) << 8 };
        let pos = (v.pos & 0xffff) as u16;
        let (fin, vuelta) = (v.reg[6], v.reg[7]);
        if marcas & LOOP != 0 && marcas & REVERSE != 0 {
            // De ida y vuelta.
            if marcas & LDIR != 0 && pos == vuelta {
                v.reg[3] &= !LDIR;
            } else if marcas & LDIR == 0 && pos == fin {
                v.reg[3] |= LDIR;
            }
            v.pos = if v.reg[3] & LDIR != 0 { v.pos.wrapping_sub(1) } else { v.pos.wrapping_add(1) };
        } else if pos == fin {
            if marcas & LINK != 0 && marcas & LOOP != 0 {
                v.pos = ((v.reg[5] as u32) << 16) | vuelta as u32;
                v.reg[3] |= LOOPHIST;
            } else if marcas & LOOP != 0 {
                v.pos = (v.pos & 0xff0000) | vuelta as u32;
                v.reg[3] |= LOOPHIST;
            } else {
                v.reg[3] |= KEYOFF;
                v.reg[3] &= !BUSY;
                v.muestra = 0;
            }
        } else {
            v.pos = if marcas & REVERSE != 0 { v.pos.wrapping_sub(1) } else { v.pos.wrapping_add(1) };
        }
    }

    /// Una muestra a la frecuencia del chip: izquierda y derecha, ya con
    /// los altavoces traseros sumados si los hay.
    fn muestra_propia(&mut self) -> (i32, i32) {
        let mut o = [0i32; 4];
        if self.rom.is_empty() {
            return (0, 0);
        }
        for n in 0..32 {
            let mut s = 0i32;
            if self.v[n].reg[3] & BUSY != 0 {
                let siguiente = self.v[n].contador + self.v[n].reg[2] as u32;
                if siguiente & 0x10000 != 0 {
                    self.traer(n);
                }
                let v = &mut self.v[n];
                if (siguiente ^ v.contador) & 0x18000 != 0 {
                    // El volumen se acerca de uno en uno al que se pide.
                    let pedido = [(v.reg[0] >> 8) as u8, v.reg[0] as u8, (v.reg[1] >> 8) as u8, v.reg[1] as u8];
                    for (a, p) in v.vol.iter_mut().zip(pedido) {
                        if *a > p {
                            *a -= 1;
                        } else if *a < p {
                            *a += 1;
                        }
                    }
                }
                v.contador = siguiente & 0xffff;
                s = if v.reg[3] & FILTER == 0 { v.anterior as i32 + ((v.contador as i64 * (v.muestra as i64 - v.anterior as i64)) >> 16) as i32 } else { v.muestra as i32 };
            }
            let v = &self.v[n];
            let con = |marca: u16, vol: u8| ((if v.reg[3] & marca != 0 { -s } else { s }) * vol as i32) >> 8;
            o[0] += con(PHASEFL, v.vol[0]);
            o[2] += con(PHASERL, v.vol[2]);
            o[1] += con(PHASEFR, v.vol[1]);
            o[3] += con(PHASEFR, v.vol[3]);
        }
        if self.sin_traseros {
            (o[0], o[1])
        } else {
            (o[0] + o[2], o[1] + o[3])
        }
    }

    /// La muestra siguiente a la frecuencia de salida, de -1 a 1 por lado.
    pub fn muestra(&mut self) -> (f64, f64) {
        self.fase += self.por_muestra;
        let (mut izq, mut der, mut n) = (0i64, 0i64, 0);
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            let (l, r) = self.muestra_propia();
            izq += l as i64;
            der += r as i64;
            n += 1;
        }
        if n > 0 {
            // La escala de libvgm para este chip: 0x40 de 0x100.
            let escala = n as f64 * 32768.0 * 4.0;
            self.ultima = (izq as f64 / escala, der as f64 / escala);
        }
        self.ultima
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    pub const RELOJ: u32 = 25_401_600;

    /// Una ROM con una onda cuadrada de 32 muestras por ciclo desde 0x100.
    pub fn rom() -> Vec<u8> {
        let mut r = vec![0u8; 0x1000];
        for (i, b) in r.iter_mut().enumerate().skip(0x100) {
            *b = if (i / 16) % 2 == 0 { 0x60 } else { 0xA0 };
        }
        r
    }

    /// Las escrituras para tocar esa onda en la voz 0, repitiendola: con
    /// frecuencia 0x8000 avanza una muestra de ROM cada dos del chip.
    pub fn voz(frec: u16, delante: u16, marcas: u16) -> Vec<(u16, u16)> {
        vec![(0, delante), (1, 0), (2, frec), (4, 0), (5, 0x100), (6, 0x4FF), (7, 0x100), (3, KEYON | LOOP | marcas), (0x202, 0)]
    }

    fn tocar(c: &mut C352, pares: usize) -> Vec<i16> {
        (0..pares).flat_map(|_| { let (l, r) = c.muestra(); [crate::a_i16(l), crate::a_i16(r)] }).collect()
    }

    #[test]
    fn una_voz_suena_a_su_nota_y_por_su_lado() {
        let mut c = C352::nuevo(RELOJ, false);
        let r = rom();
        c.cargar_rom(r.len(), 0, &r);
        // Solo por la izquierda de delante.
        for (d, v) in voz(0x8000, 0xFF00, 0) {
            c.escribir(d, v);
        }
        let m = tocar(&mut c, HZ as usize);
        assert!(m.chunks_exact(2).all(|p| p[1] == 0));
        let izq: Vec<i16> = m.chunks_exact(2).map(|p| p[0]).collect();
        // 88200 Hz del chip, media muestra de ROM por cada una, 32 por
        // ciclo: 1378 Hz.
        let cruces = izq.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
        assert!((1370..=1386).contains(&cruces), "{cruces}");
        // El volumen sube poco a poco hasta arriba: 0x60 << 8, por 255/256,
        // a un cuarto.
        let pico = izq[HZ as usize / 2..].iter().map(|v| v.unsigned_abs()).max().unwrap();
        assert!((5900..=6200).contains(&pico), "{pico}");
        assert!(izq[..8].iter().all(|v| v.unsigned_abs() < 600));
    }

    #[test]
    fn sin_vuelta_se_calla_y_la_fase_se_invierte() {
        let r = rom();
        let mut a = C352::nuevo(RELOJ, false);
        let mut b = C352::nuevo(RELOJ, false);
        a.cargar_rom(r.len(), 0, &r);
        b.cargar_rom(r.len(), 0, &r);
        for (d, v) in voz(0x8000, 0xFFFF, 0) {
            a.escribir(d, v);
        }
        for (d, v) in voz(0x8000, 0xFFFF, PHASEFL) {
            b.escribir(d, v);
        }
        let (ma, mb) = (tocar(&mut a, 4000), tocar(&mut b, 4000));
        assert!(ma.chunks_exact(2).zip(mb.chunks_exact(2)).all(|(x, y)| (x[0] as i32 + y[0] as i32).abs() <= 1 && x[1] == y[1]));
        // Sin la marca de vuelta, al llegar al final se acaba.
        let mut c = C352::nuevo(RELOJ, false);
        c.cargar_rom(r.len(), 0, &r);
        for (d, v) in voz(0x8000, 0xFFFF, 0) {
            c.escribir(d, if d == 3 { KEYON } else { v });
        }
        let m = tocar(&mut c, 4000);
        assert!(m[..1000].iter().any(|v| *v != 0));
        assert!(m[3000 * 2..].iter().all(|v| *v == 0));
        // Los altavoces traseros se suman, salvo que la placa no los tenga.
        let mut con = C352::nuevo(RELOJ, false);
        let mut sin = C352::nuevo(RELOJ, true);
        for c in [&mut con, &mut sin] {
            c.cargar_rom(r.len(), 0, &r);
            for (d, v) in voz(0x8000, 0, 0) {
                c.escribir(d, if d == 1 { 0xFFFF } else { v });
            }
        }
        assert!(tocar(&mut con, 2000).iter().any(|v| *v != 0));
        assert!(tocar(&mut sin, 2000).iter().all(|v| *v == 0));
    }
}
