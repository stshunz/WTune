//! El sonido de la WonderSwan: cuatro canales que repiten una onda de 32
//! pasos de 4 bits guardada en la memoria de la consola (cada canal la
//! suya, una detras de otra), con volumen por lado. El segundo puede sacar
//! en su lugar muestras sueltas (voces), el tercero puede ir cambiando de
//! tono el solo (barrido) y el cuarto puede ser ruido.
//!
//! En un VGM llegan las escrituras a sus puertos (0x80 a 0x94) y a la
//! memoria donde estan las ondas. Saca una muestra cada 128 ciclos de su
//! reloj (24000 Hz). Sigue al de libvgm (que viene de in_wsr).

/// Los bits del registro que se juntan para el ruido, segun el tipo.
const RUIDO_TOMA: [u32; 8] = [0x03, 0x33, 0x1B, 0x53, 0x05, 0x09, 0x11, 0x1D];

#[derive(Clone, Copy, Default)]
struct Canal {
    onda: usize,
    izq: i32,
    der: i32,
    /// La posicion dentro de la onda, con 16 bits de fraccion, y lo que
    /// avanza por muestra.
    fraccion: u32,
    avance: u32,
    pos: u32,
}

pub struct WonderSwan {
    puertos: [u8; 0x100],
    ram: Vec<u8>,
    canales: [Canal; 4],
    barrido_cada: i32,
    barrido_paso: i32,
    barrido_cuenta: i32,
    barrido_tono: u32,
    ruido_tipo: usize,
    ruido: u32,
    voz_izq: i32,
    voz_der: i32,
    /// El barrido va a la mitad de velocidad que las muestras.
    medio: bool,
    hz: f64,
    fase: f64,
    anterior: (f64, f64),
    actual: (f64, f64),
}

impl WonderSwan {
    pub fn nuevo(reloj: u32) -> WonderSwan {
        let mut w = WonderSwan {
            puertos: [0; 0x100],
            ram: vec![0; 0x4000],
            canales: [Canal::default(); 4],
            barrido_cada: 0,
            barrido_paso: 0,
            barrido_cuenta: 0,
            barrido_tono: 0,
            ruido_tipo: 0,
            ruido: 1,
            voz_izq: 0,
            voz_der: 0,
            medio: false,
            hz: (reloj as f64 / 128.0).max(1000.0),
            fase: 1.0,
            anterior: (0.0, 0.0),
            actual: (0.0, 0.0),
        };
        // Como arranca la consola: los cuatro tonos al maximo y el barrido
        // con su tiempo mas largo.
        for c in 0..4u8 {
            w.puerto(0x80 + c * 2, 0xFF);
            w.puerto(0x81 + c * 2, 0x07);
        }
        w.puerto(0x8D, 0x1F);
        w
    }

    fn avance_de(tono: u32) -> u32 {
        // 128 ciclos de reloj por muestra, entre lo que dura cada paso.
        if tono == 0xFFFF {
            0
        } else {
            (128 << 16) / (2048 - (tono & 0x7FF))
        }
    }

    /// Una escritura en la memoria de la consola (donde van las ondas).
    pub fn memoria(&mut self, dir: u16, v: u8) {
        self.ram[dir as usize & 0x3FFF] = v;
    }

    /// Una escritura en un puerto de sonido.
    pub fn puerto(&mut self, puerto: u8, v: u8) {
        self.puertos[puerto as usize] = v;
        match puerto {
            0x80..=0x87 => {
                let c = ((puerto - 0x80) / 2) as usize;
                let tono = ((self.puertos[0x81 + c * 2] as u32) << 8) | self.puertos[0x80 + c * 2] as u32;
                if c == 2 {
                    self.barrido_tono = tono;
                }
                self.canales[c].avance = Self::avance_de(tono);
            }
            0x88..=0x8B => {
                let c = &mut self.canales[(puerto - 0x88) as usize];
                c.izq = (v >> 4) as i32;
                c.der = (v & 15) as i32;
            }
            0x8C => self.barrido_paso = v as i8 as i32,
            0x8D => {
                self.barrido_cada = (v as i32 + 1) << 5;
                self.barrido_cuenta = self.barrido_cada;
            }
            0x8E => {
                self.ruido_tipo = (v & 7) as usize;
                if v & 8 != 0 {
                    self.ruido = 1;
                }
            }
            0x8F => {
                for (n, c) in self.canales.iter_mut().enumerate() {
                    c.onda = ((v as usize) << 6) + n * 0x10;
                }
            }
            0x94 => {
                self.voz_izq = ((v & 0x0C) * 2) as i32;
                self.voz_der = (((v << 2) & 0x0C) * 2) as i32;
            }
            _ => {}
        }
    }

    fn propia(&mut self) -> (f64, f64) {
        let modo = self.puertos[0x90];
        // El barrido del tercer canal.
        self.medio = !self.medio;
        if self.medio && self.barrido_paso != 0 && modo & 0x40 != 0 {
            if self.barrido_cuenta < 0 {
                self.barrido_cuenta = self.barrido_cada;
                self.barrido_tono = (self.barrido_tono as i32 + self.barrido_paso) as u32 & 0x7FF;
                self.canales[2].avance = Self::avance_de(self.barrido_tono);
            }
            self.barrido_cuenta -= 1;
        }
        let (mut l, mut r) = (0i32, 0i32);
        for n in 0..4 {
            if n == 1 && modo & 0x20 != 0 {
                // Una muestra suelta en vez de la onda.
                let m = self.puertos[0x89] as i32 - 0x80;
                l += self.voz_izq * m;
                r += self.voz_der * m;
                continue;
            }
            if modo & (1 << n) == 0 {
                continue;
            }
            let c = &mut self.canales[n];
            c.fraccion += c.avance;
            let pasos = c.fraccion >> 16;
            c.fraccion &= 0xFFFF;
            let m = if n == 3 && modo & 0x80 != 0 {
                let bit = 0x8000u32 >> self.ruido_tipo;
                for _ in 0..pasos.min(256) {
                    self.ruido &= bit - 1;
                    if self.ruido == 0 {
                        self.ruido = bit - 1;
                    }
                    if (self.ruido & RUIDO_TOMA[self.ruido_tipo]).count_ones() & 1 != 0 {
                        self.ruido |= bit;
                    }
                    self.ruido >>= 1;
                }
                if self.ruido & 1 != 0 {
                    0x7F
                } else {
                    -0x80
                }
            } else {
                c.pos = (c.pos + pasos) & 0x1F;
                let b = self.ram[((c.onda & 0xFFF0) + (c.pos as usize >> 1)) & 0x3FFF] as i32;
                (if c.pos & 1 == 0 { (b << 4) & 0xF0 } else { b & 0xF0 }) - 0x80
            };
            l += c.izq * m;
            r += c.der * m;
        }
        (l as f64 * 2.0 / 32768.0, r as f64 * 2.0 / 32768.0)
    }

    /// Una muestra a la frecuencia de salida (`hz`).
    pub fn muestra(&mut self, hz: f64) -> (f64, f64) {
        let paso = self.hz / hz;
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            self.anterior = self.actual;
            self.actual = self.propia();
        }
        let f = self.fase;
        let m = (self.anterior.0 + (self.actual.0 - self.anterior.0) * f, self.anterior.1 + (self.actual.1 - self.anterior.1) * f);
        self.fase += paso;
        m
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Lo que hay que escribir para que el canal `n` toque una onda
    /// cuadrada con el tono y los volumenes que se digan: (es memoria,
    /// direccion o puerto, valor).
    pub fn canal(n: u8, tono: u16, izq: u8, der: u8) -> Vec<(bool, u16, u8)> {
        let mut v: Vec<(bool, u16, u8)> = (0..16).map(|k| (true, 0x100 + n as u16 * 16 + k, if k < 8 { 0xFF } else { 0x00 })).collect();
        v.extend([(false, 0x8F, 4), (false, 0x80 + n as u16 * 2, tono as u8), (false, 0x81 + n as u16 * 2, (tono >> 8) as u8), (false, 0x88 + n as u16, (izq << 4) | der)]);
        v
    }

    fn con(ordenes: &[(bool, u16, u8)], modo: u8) -> WonderSwan {
        let mut w = WonderSwan::nuevo(3_072_000);
        for (mem, dir, v) in ordenes {
            if *mem {
                w.memoria(*dir, *v);
            } else {
                w.puerto(*dir as u8, *v);
            }
        }
        w.puerto(0x90, modo);
        w
    }

    fn ciclos(m: &[(f64, f64)], lado: usize) -> usize {
        m.windows(2).filter(|w| if lado == 0 { w[0].0 < 0.0 && w[1].0 >= 0.0 } else { w[0].1 < 0.0 && w[1].1 >= 0.0 }).count()
    }

    #[test]
    fn un_canal_suena_a_su_tono_y_por_sus_lados() {
        // Tono 2048 - 218: 3072000 / 218 / 32 = 440 Hz.
        let mut w = con(&canal(0, 2048 - 218, 15, 7), 0x01);
        assert_eq!(w.hz, 24000.0);
        let m: Vec<(f64, f64)> = (0..44100).map(|_| w.muestra(44100.0)).collect();
        let c = ciclos(&m, 0);
        assert!((438..=442).contains(&c), "{c}");
        let pico = |lado: usize| m.iter().fold(0.0f64, |a, x| a.max(if lado == 0 { x.0.abs() } else { x.1.abs() }));
        assert!((0.10..0.13).contains(&pico(0)), "{}", pico(0));
        assert!((pico(1) / pico(0) - 7.0 / 15.0).abs() < 0.02);
        // Apagado en el registro de modo, calla.
        w.puerto(0x90, 0);
        assert!((0..2000).map(|_| w.muestra(44100.0)).skip(10).all(|x| x.0 == 0.0));
    }

    #[test]
    fn el_ruido_el_barrido_y_la_voz() {
        // El cuarto canal como ruido: no es una nota.
        let mut w = con(&canal(3, 2048 - 20, 15, 15), 0x88);
        let m: Vec<(f64, f64)> = (0..44100).map(|_| w.muestra(44100.0)).collect();
        let c = ciclos(&m, 0);
        assert!(c > 3000, "{c}");
        // El tercero con barrido hacia arriba: acaba mas agudo que empieza.
        let mut ord = canal(2, 2048 - 400, 15, 15);
        ord.extend([(false, 0x8C, 20), (false, 0x8D, 0x1F)]);
        let mut w = con(&ord, 0x44);
        let m: Vec<(f64, f64)> = (0..44100).map(|_| w.muestra(44100.0)).collect();
        let (antes, despues) = (ciclos(&m[..8000], 0), ciclos(&m[36000..], 0));
        assert!(despues > antes * 2, "{antes} {despues}");
        // El segundo como voz: saca lo que se le escriba, por los lados que
        // diga el puerto 0x94.
        let mut w = con(&[(false, 0x94, 0x0C), (false, 0x89, 0xFF)], 0x22);
        let m: Vec<(f64, f64)> = (0..200).map(|_| w.muestra(44100.0)).collect();
        assert!(m[100].0 > 0.15 && m[100].1 == 0.0, "{:?}", m[100]);
    }
}
