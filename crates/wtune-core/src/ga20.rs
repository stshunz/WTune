//! El GA20 de Irem: las muestras de las placas M72/M92 (R-Type II, In the
//! Hunt, Gunforce...). Cuatro canales que leen muestras de 8 bits de una ROM
//! y las suman en mono.
//!
//! Hecho siguiendo el de MAME (`iremga20.cpp`). Ocho registros por canal:
//!
//!   +0, +1   donde empieza (lo escrito se corre cuatro bits a la izquierda)
//!   +2, +3   donde acaba (igual), que el chip no llega a mirar
//!   +4       la velocidad
//!   +5       el volumen, por una curva: v * 256 / (v + 10)
//!   +6       bit 1: arrancar; a cero, parar
//!   +7       solo de lectura: si el canal esta sonando
//!
//! El final de la muestra no lo marca el registro de fin, sino un byte a
//! cero dentro de la ROM. Un byte avanza cada (256 - velocidad) muestras del
//! chip, que van a reloj entre cuatro.

use crate::HZ;

const CANALES: usize = 4;

#[derive(Clone, Copy, Default)]
struct Canal {
    empieza: u32,
    acaba: u32,
    velocidad: u32,
    volumen: u32,
    suena: bool,
    donde: u32,
    cuenta: u32,
}

pub struct Ga20 {
    canales: [Canal; CANALES],
    registros: [u8; 32],
    rom: Vec<u8>,
    por_muestra: f64,
    fase: f64,
    ultima: f64,
}

impl Ga20 {
    pub fn nuevo(reloj: u32) -> Ga20 {
        Ga20 {
            canales: [Canal::default(); CANALES],
            registros: [0; 32],
            rom: Vec::new(),
            por_muestra: (reloj.max(1) as f64 / 4.0) / HZ as f64,
            fase: 0.0,
            ultima: 0.0,
        }
    }

    /// Un trozo de la ROM de muestras (un bloque de datos del VGM).
    pub fn cargar_rom(&mut self, largo_total: usize, desde: usize, datos: &[u8]) {
        if self.rom.len() != largo_total {
            self.rom = vec![0u8; largo_total.clamp(1, 32 << 20)];
        }
        if desde < self.rom.len() {
            let cabe = datos.len().min(self.rom.len() - desde);
            self.rom[desde..desde + cabe].copy_from_slice(&datos[..cabe]);
        }
    }

    pub fn escribir(&mut self, dir: u8, v: u8) {
        let dir = (dir & 0x1F) as usize;
        self.registros[dir] = v;
        let ch = dir >> 3;
        let r = dir & 7;
        let leer = |a: usize, b: usize| {
            (self.registros[a] as u32 | (self.registros[b] as u32) << 8) << 4
        };
        match r {
            0 | 1 => self.canales[ch].empieza = leer(ch * 8, ch * 8 + 1),
            2 | 3 => self.canales[ch].acaba = leer(ch * 8 + 2, ch * 8 + 3),
            4 => self.canales[ch].velocidad = v as u32,
            // El volumen no es recto: la curva del chip se queda cerca de 246.
            5 => self.canales[ch].volumen = (v as u32 * 256) / (v as u32 + 10),
            6 => {
                if v & 2 != 0 {
                    let c = &mut self.canales[ch];
                    c.suena = true;
                    c.donde = c.empieza;
                    c.cuenta = 0x100;
                } else {
                    self.canales[ch].suena = false;
                }
            }
            _ => {}
        }
    }

    fn muestra_propia(&mut self) -> i32 {
        let mut suma = 0i32;
        for c in self.canales.iter_mut() {
            if !c.suena {
                continue;
            }
            let v = self.rom.get(c.donde as usize).copied().unwrap_or(0);
            if v == 0 {
                // El cero es el final de la muestra: ni se suma ni sigue.
                c.suena = false;
                continue;
            }
            suma += (v as i32 - 0x80) * c.volumen as i32;
            c.cuenta -= 1;
            if c.cuenta <= c.velocidad {
                c.donde += 1;
                c.cuenta = 0x100;
            }
        }
        suma
    }

    /// La muestra siguiente a la frecuencia de salida, igual por los dos
    /// lados: el chip es mono.
    pub fn muestra(&mut self) -> (f64, f64) {
        self.fase += self.por_muestra;
        let (mut suma, mut n) = (0i64, 0);
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            suma += self.muestra_propia() as i64;
            n += 1;
        }
        if n > 0 {
            // Como MAME: sobre 32768 por cuatro, que son los cuatro canales.
            let v = suma as f64 / (n as f64 * 32768.0 * 4.0);
            self.ultima = v.clamp(-1.0, 1.0);
        }
        (self.ultima, self.ultima)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Una ROM con una onda cuadrada de 32 bytes por ciclo desde el 0x100.
    /// Ojo: el cero marca el final, asi que la onda no lo usa.
    fn con_onda(reloj: u32) -> Ga20 {
        let mut g = Ga20::nuevo(reloj);
        // Un segundo de sonido son casi 56.000 bytes, asi que la onda tiene
        // que llegar hasta el final de la ROM: si se acaba antes, el chip se
        // calla al encontrar el primer cero y la cuenta sale mal.
        let mut rom = vec![0u8; 0x20000];
        for (i, b) in rom.iter_mut().enumerate().skip(0x100) {
            *b = if (i / 16) % 2 == 0 { 0xE0 } else { 0x20 };
        }
        g.cargar_rom(0x20000, 0, &rom);
        g
    }

    fn tocar(g: &mut Ga20, pares: usize) -> Vec<i16> {
        let mut s = Vec::new();
        for _ in 0..pares {
            let (l, r) = g.muestra();
            s.push(crate::a_i16(l));
            s.push(crate::a_i16(r));
        }
        s
    }

    #[test]
    fn un_canal_suena_a_la_velocidad_que_se_le_pide() {
        // Reloj de M92: 3,58 MHz. El chip va a reloj/4 = 894886 Hz, y con
        // velocidad 0xF0 avanza un byte cada 16 muestras: 55930 bytes por
        // segundo, que con 32 bytes por ciclo son 1748 Hz.
        let mut g = con_onda(3_579_545);
        assert!(tocar(&mut g, 500).iter().all(|v| *v == 0), "recien encendido tiene que callar");
        for (r, v) in [(0u8, 0x10u8), (1, 0x00), (2, 0xFF), (3, 0x0F), (4, 0xF0), (5, 0xFF), (6, 0x02)] {
            g.escribir(r, v);
        }
        let s = tocar(&mut g, 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s, 0);
        assert!((hz - 1748.0).abs() < 25.0, "{hz} Hz, se esperaban 1748");
        // Mono: los dos lados iguales.
        assert!(s.chunks_exact(2).all(|p| p[0] == p[1]));
    }

    #[test]
    fn el_byte_a_cero_acaba_la_muestra() {
        let mut g = con_onda(3_579_545);
        // Una muestra corta: detras del 0x108 se deja un cero.
        g.cargar_rom(0x20000, 0x108, &[0]);
        for (r, v) in [(0u8, 0x10u8), (1, 0x00), (4, 0xFF), (5, 0xFF), (6, 0x02)] {
            g.escribir(r, v);
        }
        let s = tocar(&mut g, 2000);
        assert!(s[..200].iter().any(|v| *v != 0), "tendria que empezar sonando");
        assert!(s[1000..].iter().all(|v| *v == 0), "tendria que haberse callado");
    }

    #[test]
    fn sin_arrancar_no_suena_y_al_parar_se_calla() {
        let mut g = con_onda(3_579_545);
        for (r, v) in [(0u8, 0x10u8), (1, 0x00), (4, 0xF0), (5, 0xFF)] {
            g.escribir(r, v);
        }
        assert!(tocar(&mut g, 1000).iter().all(|v| *v == 0));
        g.escribir(6, 0x02);
        assert!(tocar(&mut g, 1000).iter().any(|v| *v != 0));
        g.escribir(6, 0x00);
        assert!(tocar(&mut g, 1000).iter().all(|v| *v == 0));
    }
}
