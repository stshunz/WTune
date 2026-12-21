//! El POKEY de Atari: el chip de sonido de los Atari de 8 bits (400/800,
//! XL, XE). Cuatro canales, cada uno un divisor de frecuencia cuya salida
//! se puede pasar por contadores de ruido para darle otro timbre.
//!
//! Sigue la documentacion del chip (el «Altirra Hardware Reference»):
//!
//!   * el reloj de los divisores es de 64 kHz (el de la CPU entre 28) o de
//!     15 kHz (entre 114), segun AUDCTL; los canales 1 y 3 pueden ir con el
//!     de la CPU entero, y los pares 1+2 y 3+4 juntarse en divisores de 16
//!     bits;
//!   * un divisor con N en su registro tarda N + 1 pasos (N + 4 ciclos con
//!     el reloj de la CPU; N + 7 los de 16 bits), y un tono puro cambia de
//!     nivel cada vez que llega a cero: f = reloj / (2 x (N + 1));
//!   * AUDC elige el timbre: tono puro, o lo que marquen los contadores de
//!     4, 5 y 17 bits (9 si lo dice AUDCTL) en ese momento, y el volumen; con
//!     el bit 4, el volumen sale tal cual, sin onda;
//!   * los filtros paso alto: el canal 1 se compara con lo que valia cuando
//!     llego a cero el 3, y el 2 con el 4.

use crate::HZ;

#[derive(Clone)]
pub struct Pokey {
    audf: [u8; 4],
    audc: [u8; 4],
    audctl: u8,
    cuenta: [i32; 4],
    salida: [bool; 4],
    /// Lo que valia el canal filtrado cuando llego a cero su pareja.
    retenido: [bool; 2],
    poly4: u8,
    poly5: u8,
    poly9: u16,
    poly17: u32,
    /// El reloj de 64 o 15 kHz: ciclos que quedan para su proximo paso.
    base: [i32; 2],
    por_muestra: f64,
    fase: f64,
    suma: u32,
    cuantos: u32,
}

impl Pokey {
    /// `reloj` es el de la CPU: 1773447 Hz en un Atari PAL.
    pub fn nuevo(reloj: u32) -> Pokey {
        Pokey {
            audf: [0; 4],
            audc: [0; 4],
            audctl: 0,
            cuenta: [1; 4],
            salida: [false; 4],
            retenido: [false; 2],
            poly4: 0x0F,
            poly5: 0x1F,
            poly9: 0x1FF,
            poly17: 0x1FFFF,
            base: [28, 114],
            por_muestra: reloj as f64 / HZ as f64,
            fase: 0.0,
            suma: 0,
            cuantos: 0,
        }
    }

    /// Escribe un registro: `reg` de 0 a 15 (la direccion sin su parte alta).
    pub fn escribir(&mut self, reg: u8, v: u8) {
        match reg & 15 {
            r @ (0 | 2 | 4 | 6) => self.audf[(r >> 1) as usize] = v,
            r @ (1 | 3 | 5 | 7) => self.audc[(r >> 1) as usize] = v,
            8 => self.audctl = v,
            // STIMER: todos los divisores vuelven a empezar.
            9 => {
                for c in 0..4 {
                    self.cuenta[c] = self.periodo(c);
                }
            }
            _ => {}
        }
    }

    /// Lo que se lee del registro 10: un numero al azar.
    pub fn azar(&self) -> u8 {
        (self.poly17 >> 9) as u8
    }

    /// Si el canal va con el reloj de la CPU en vez del de 64 o 15 kHz.
    fn rapido(&self, c: usize) -> bool {
        match c {
            0 => self.audctl & 0x40 != 0,
            1 => self.audctl & 0x10 != 0 && self.audctl & 0x40 != 0,
            2 => self.audctl & 0x20 != 0,
            _ => self.audctl & 0x08 != 0 && self.audctl & 0x20 != 0,
        }
    }

    /// Si el canal es la parte alta de un divisor de 16 bits.
    fn junto(&self, c: usize) -> bool {
        (c == 1 && self.audctl & 0x10 != 0) || (c == 3 && self.audctl & 0x08 != 0)
    }

    /// Lo que tarda el divisor del canal: en ciclos de CPU si es rapido, en
    /// pasos del reloj base si no.
    fn periodo(&self, c: usize) -> i32 {
        let n = if self.junto(c) { self.audf[c - 1] as i32 + 256 * self.audf[c] as i32 } else { self.audf[c] as i32 };
        match (self.rapido(c), self.junto(c)) {
            (true, true) => n + 7,
            (true, false) => n + 4,
            _ => n + 1,
        }
    }

    fn a_cero(&mut self, c: usize) {
        let audc = self.audc[c];
        // El contador de 5 bits hace de puerta, salvo que se quite.
        if audc & 0x80 != 0 || self.poly5 & 1 != 0 {
            self.salida[c] = if audc & 0x20 != 0 {
                !self.salida[c]
            } else if audc & 0x40 != 0 {
                self.poly4 & 1 != 0
            } else if self.audctl & 0x80 != 0 {
                self.poly9 & 1 != 0
            } else {
                self.poly17 & 1 != 0
            };
        }
        // Los filtros: cuando llega a cero el 3 (o el 4), se retiene lo que
        // vale el 1 (o el 2).
        if c == 2 && self.audctl & 0x04 != 0 {
            self.retenido[0] = self.salida[0];
        }
        if c == 3 && self.audctl & 0x02 != 0 {
            self.retenido[1] = self.salida[1];
        }
    }

    #[inline]
    fn ciclo(&mut self) {
        // Los contadores de ruido corren siempre, con el reloj de la CPU.
        self.poly4 = (self.poly4 >> 1) | (((self.poly4 ^ (self.poly4 >> 1)) & 1) << 3);
        self.poly5 = (self.poly5 >> 1) | (((self.poly5 ^ (self.poly5 >> 2)) & 1) << 4);
        self.poly9 = (self.poly9 >> 1) | (((self.poly9 ^ (self.poly9 >> 5)) & 1) << 8);
        self.poly17 = (self.poly17 >> 1) | (((self.poly17 ^ (self.poly17 >> 5)) & 1) << 16);
        // El reloj base: da un paso cada 28 o cada 114 ciclos.
        let cual = (self.audctl & 1) as usize;
        let mut paso_base = false;
        for (i, divisor) in [28, 114].into_iter().enumerate() {
            self.base[i] -= 1;
            if self.base[i] <= 0 {
                self.base[i] = divisor;
                paso_base |= i == cual;
            }
        }
        for c in 0..4 {
            if !(self.rapido(c) || paso_base) {
                continue;
            }
            self.cuenta[c] -= 1;
            if self.cuenta[c] <= 0 {
                self.cuenta[c] = self.periodo(c);
                self.a_cero(c);
            }
        }
        let mut nivel = 0u32;
        for c in 0..4 {
            let audc = self.audc[c];
            let mut alto = self.salida[c];
            if c == 0 && self.audctl & 0x04 != 0 {
                alto ^= self.retenido[0];
            }
            if c == 1 && self.audctl & 0x02 != 0 {
                alto ^= self.retenido[1];
            }
            if audc & 0x10 != 0 || alto {
                nivel += (audc & 15) as u32;
            }
        }
        self.suma += nivel;
        self.cuantos += 1;
    }

    /// La muestra siguiente, de 0 a 1.
    pub fn muestra(&mut self) -> f64 {
        self.fase += self.por_muestra;
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            self.ciclo();
        }
        let m = self.suma as f64 / (self.cuantos.max(1) as f64 * 60.0);
        self.suma = 0;
        self.cuantos = 0;
        m
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn hz(p: &mut Pokey, muestras: usize) -> (f64, f64) {
        let v: Vec<f64> = (0..muestras).map(|_| p.muestra()).collect();
        let media = v.iter().sum::<f64>() / v.len() as f64;
        let n = v.windows(2).filter(|w| w[0] < media && w[1] >= media).count();
        (n as f64 * HZ as f64 / muestras as f64, v.iter().cloned().fold(0.0, f64::max))
    }

    #[test]
    fn tonos_puros_con_cada_reloj() {
        // 64 kHz: 1773447 / 28 / (2 x 72) = 439,8 Hz.
        let mut p = Pokey::nuevo(1_773_447);
        p.escribir(0, 71);
        p.escribir(1, 0xAF);
        let (f, tope) = hz(&mut p, 44100);
        assert!((f - 439.8).abs() < 2.0, "{f} Hz");
        assert!((tope - 0.25).abs() < 0.01, "{tope}");
        // 15 kHz: 1773447 / 114 / (2 x 18) = 432,1 Hz.
        p.escribir(8, 0x01);
        p.escribir(0, 17);
        let (f, _) = hz(&mut p, 44100);
        assert!((f - 432.1).abs() < 2.0, "{f} Hz");
        // El canal 1 con el reloj de la CPU: 1773447 / (2 x (200 + 4)) = 4346,7 Hz.
        p.escribir(8, 0x40);
        p.escribir(0, 200);
        let (f, _) = hz(&mut p, 44100);
        assert!((f - 4346.7).abs() < 15.0, "{f} Hz");
        // 1+2 juntos a 16 bits con el reloj de la CPU: N = 2008 ->
        // 1773447 / (2 x 2015) = 440,06 Hz. Suena por el canal 2.
        p.escribir(8, 0x50);
        p.escribir(1, 0);
        p.escribir(0, (2008 & 0xFF) as u8);
        p.escribir(2, (2008 >> 8) as u8);
        p.escribir(3, 0xAF);
        let (f, _) = hz(&mut p, 44100);
        assert!((f - 440.06).abs() < 1.5, "{f} Hz");
    }

    #[test]
    fn ruido_y_volumen_fijo() {
        let mut p = Pokey::nuevo(1_773_447);
        // Volumen fijo: el nivel, sin onda.
        p.escribir(1, 0x1F);
        let v: Vec<f64> = (0..100).map(|_| p.muestra()).collect();
        assert!(v.iter().all(|x| (*x - 0.25).abs() < 1e-9));
        // Ruido blanco (17 bits): ni callado ni clavado, y sin periodo corto.
        p.escribir(0, 3);
        p.escribir(1, 0x8F);
        let v: Vec<f64> = (0..20000).map(|_| p.muestra()).collect();
        let altos = v.iter().filter(|x| **x > 0.125).count();
        assert!(altos > 6000 && altos < 14000, "{altos}");
        assert_ne!(p.azar(), { p.muestra(); p.azar() });
    }
}
