//! El C140 de Namco: las muestras de las placas System 2 y System 21 (Final
//! Lap, Assault, Ridge Racer...). Veinticuatro canales que leen de una ROM,
//! en PCM de 8 bits o en mu-law, cada uno con su volumen a cada lado.
//!
//! Hecho siguiendo el de MAME tal y como lo lleva libvgm (`c140.c`). El
//! chip saca una muestra cada 288 ciclos y cada canal tiene dieciseis
//! registros:
//!
//!   +0, +1   volumen a la derecha y a la izquierda
//!   +2, +3   la frecuencia (16 bits, byte alto primero)
//!   +4       el banco
//!   +5       el modo, que tambien arranca el canal (bit 7)
//!   +6, +7   donde empieza        +8, +9   donde acaba
//!   +10, +11 donde vuelve
//!
//! Del modo se miran tres bits: 0x08 dice que las muestras van en mu-law,
//! 0x10 que al acabar vuelve, y 0x80 que arranque. Entre muestra y muestra
//! de la ROM el chip interpola en linea recta, que es lo que le da ese
//! sonido suyo tan suave.

use crate::HZ;

const CANALES: usize = 24;

/// Como estan puestos los bancos, que cambia de placa a placa.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Bancos {
    Sistema2,
    Sistema21,
    Seguido,
}

#[derive(Clone, Copy, Default)]
struct Canal {
    suena: bool,
    donde: i32,
    resto: u32,
    ultima: i32,
    anterior: i32,
    salto: i32,
    empieza: i32,
    acaba: i32,
    vuelve: i32,
}

pub struct C140 {
    reg: [u8; 0x200],
    canales: [Canal; CANALES],
    rom: Vec<u8>,
    mulaw: [i16; 256],
    bancos: Bancos,
    por_muestra: f64,
    fase: f64,
    ultima: (f64, f64),
}

impl C140 {
    pub fn nuevo(reloj: u32, bancos: Bancos) -> C140 {
        // La tabla de mu-law, tal y como la arma el chip: tres bits de
        // exponente y cinco de mantisa, con el signo en el bit alto.
        let mut mulaw = [0i16; 256];
        for (i, m) in mulaw.iter_mut().enumerate() {
            let s1 = (i & 7) as u32;
            let s2 = ((i as i8 >> 3).unsigned_abs() & 0x1F) as i32;
            let v = ((0x80i32 << s1) & 0xFF00) + (s2 << if s1 != 0 { s1 + 3 } else { 4 });
            *m = if i & 0x80 != 0 { -v as i16 } else { v as i16 };
        }
        C140 {
            reg: [0; 0x200],
            canales: [Canal::default(); CANALES],
            rom: Vec::new(),
            mulaw,
            bancos,
            por_muestra: (reloj.max(1) as f64 / 288.0) / HZ as f64,
            fase: 0.0,
            ultima: (0.0, 0.0),
        }
    }

    pub fn cargar_rom(&mut self, largo_total: usize, desde: usize, datos: &[u8]) {
        if self.rom.len() != largo_total {
            self.rom = vec![0u8; largo_total.clamp(1, 32 << 20)];
        }
        if desde < self.rom.len() {
            let cabe = datos.len().min(self.rom.len() - desde);
            self.rom[desde..desde + cabe].copy_from_slice(&datos[..cabe]);
        }
    }

    fn de16(&self, ch: usize, r: usize) -> i32 {
        ((self.reg[ch * 16 + r] as i32) << 8) | self.reg[ch * 16 + r + 1] as i32
    }

    pub fn escribir(&mut self, dir: u16, v: u8) {
        let dir = (dir & 0x1FF) as usize;
        self.reg[dir] = v;
        if dir >= CANALES * 16 || dir % 16 != 5 {
            return;
        }
        let ch = dir / 16;
        if v & 0x80 != 0 {
            let (empieza, acaba, vuelve) = (self.de16(ch, 6), self.de16(ch, 8), self.de16(ch, 10));
            let c = &mut self.canales[ch];
            c.suena = true;
            c.donde = 0;
            c.resto = 0;
            c.ultima = 0;
            c.anterior = 0;
            c.salto = 0;
            c.empieza = empieza;
            c.acaba = acaba;
            c.vuelve = vuelve;
        } else {
            self.canales[ch].suena = false;
        }
    }

    /// Donde cae de verdad una direccion, segun como esten los bancos.
    fn sitio(&self, banco: i32, dir: i32) -> usize {
        let a = (banco << 16) + dir;
        let a = match self.bancos {
            Bancos::Sistema2 => ((a & 0x20_0000) >> 2) | (a & 0x7_FFFF),
            Bancos::Sistema21 => ((a & 0x30_0000) >> 1) + (a & 0x7_FFFF),
            Bancos::Seguido => a,
        };
        if self.rom.is_empty() {
            0
        } else {
            (a as usize) % self.rom.len()
        }
    }

    fn muestra_propia(&mut self) -> (i32, i32) {
        let (mut izq, mut der) = (0i32, 0i32);
        for ch in 0..CANALES {
            if !self.canales[ch].suena {
                continue;
            }
            let frecuencia = self.de16(ch, 2);
            if frecuencia == 0 {
                continue;
            }
            let modo = self.reg[ch * 16 + 5];
            let banco = self.reg[ch * 16 + 4] as i32;
            let (vol_der, vol_izq) = (self.reg[ch * 16] as i32, self.reg[ch * 16 + 1] as i32);

            // Se trabaja con copias y al final se devuelven: asi el calculo
            // del banco, que mira la ROM entera, no choca con el canal.
            let mut c = self.canales[ch];
            let tam = c.acaba - c.empieza;
            c.resto += frecuencia as u32;
            let pasos = ((c.resto >> 16) & 0x7FFF) as i32;
            c.resto &= 0xFFFF;
            c.donde += pasos;
            if c.donde >= tam {
                if modo & 0x10 != 0 {
                    c.donde = c.vuelve - c.empieza;
                } else {
                    c.suena = false;
                    self.canales[ch] = c;
                    continue;
                }
            }
            if pasos != 0 {
                let dir = self.sitio(banco, c.empieza + c.donde);
                let crudo = self.rom[dir];
                c.anterior = c.ultima;
                c.ultima = if modo & 0x08 != 0 {
                    self.mulaw[crudo as usize] as i32
                } else {
                    (crudo as i8 as i32) << 8
                };
                c.salto = c.ultima - c.anterior;
            }
            // Entre muestra y muestra de la ROM, en linea recta.
            let dt = ((c.salto as i64 * c.resto as i64) >> 16) as i32 + c.anterior;
            izq += (dt * vol_izq) >> 9;
            der += (dt * vol_der) >> 9;
            self.canales[ch] = c;
        }
        (izq, der)
    }

    /// La muestra siguiente a la frecuencia de salida, sin recortar hasta mezclar con la FM.
    pub fn muestra(&mut self) -> (f64, f64) {
        if self.rom.is_empty() { return (0.0, 0.0); }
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
            let escala = n as f64 * 32768.0;
            self.ultima = (izq as f64 / escala, der as f64 / escala);
        }
        self.ultima
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// El reloj de la System 2.
    const RELOJ: u32 = 21_390_000;

    fn con_onda() -> C140 {
        let mut c = C140::nuevo(RELOJ, Bancos::Seguido);
        // Onda cuadrada de 32 bytes por ciclo.
        let rom: Vec<u8> = (0..0x8000u32).map(|i| if (i / 16) % 2 == 0 { 0x40 } else { 0xC0 }).collect();
        c.cargar_rom(0x8000, 0, &rom);
        c
    }

    fn tocar(c: &mut C140, pares: usize) -> Vec<i16> {
        let mut s = Vec::new();
        for _ in 0..pares {
            let (l, r) = c.muestra();
            s.push(crate::a_i16(l));
            s.push(crate::a_i16(r));
        }
        s
    }

    fn pon(c: &mut C140, ch: u16, frecuencia: u16, empieza: u16, acaba: u16, vol: u8, modo: u8) {
        let b = ch * 16;
        for (r, v) in [
            (b, vol),
            (b + 1, vol),
            (b + 2, (frecuencia >> 8) as u8),
            (b + 3, frecuencia as u8),
            (b + 4, 0),
            (b + 6, (empieza >> 8) as u8),
            (b + 7, empieza as u8),
            (b + 8, (acaba >> 8) as u8),
            (b + 9, acaba as u8),
            (b + 10, (empieza >> 8) as u8),
            (b + 11, empieza as u8),
        ] {
            c.escribir(r, v);
        }
        c.escribir(b + 5, modo);
    }

    #[test]
    fn un_canal_suena_a_la_frecuencia_que_se_le_pide() {
        let mut c = con_onda();
        assert!(tocar(&mut c, 500).iter().all(|v| *v == 0));
        // El chip va a 21390000/288 = 74270 muestras por segundo. Con la
        // frecuencia a 0x8000 avanza media muestra por paso: 37135 bytes por
        // segundo, que con 32 bytes por ciclo son 1160 Hz.
        pon(&mut c, 0, 0x8000, 0, 0x7000, 0xFF, 0x80 | 0x10);
        let s = tocar(&mut c, 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s, 0);
        assert!((hz - 1160.0).abs() < 20.0, "{hz} Hz, se esperaban 1160");
        assert!(s.chunks_exact(2).all(|p| p[0] == p[1]), "los dos lados tienen el mismo volumen");
    }

    #[test]
    fn el_volumen_de_cada_lado_va_por_su_cuenta() {
        let mut c = con_onda();
        pon(&mut c, 1, 0x8000, 0, 0x7000, 0xFF, 0x80 | 0x10);
        c.escribir(1 * 16, 0x00); // sin derecha
        let s = tocar(&mut c, 4410);
        assert!(s.chunks_exact(2).any(|p| p[0] != 0), "la izquierda tiene que sonar");
        assert!(s.chunks_exact(2).all(|p| p[1] == 0), "la derecha tiene que callar");
    }

    #[test]
    fn la_tabla_de_mulaw_sale_como_la_del_chip() {
        let c = C140::nuevo(RELOJ, Bancos::Seguido);
        // Unos cuantos valores, de la formula del chip: tres bits de
        // exponente abajo y cinco de mantisa encima, con el signo aparte.
        for (byte, espera) in [(0x00usize, 0i16), (0x40, 128), (0x47, 24576), (0x7F, 31744), (0xC7, -24576)] {
            assert_eq!(c.mulaw[byte], espera, "mu-law de {byte:#04x}");
        }
        // Ojo: la tabla NO es simetrica. La mantisa sale de correr el byte
        // con signo tres bits a la derecha, y en los negativos eso redondea
        // hacia abajo, asi que el lado de abajo queda un escalon mas lejos.
        assert_eq!((c.mulaw[0x01], c.mulaw[0x81]), (256, -512));
        assert!(c.mulaw[0x80..].iter().all(|v| *v <= 0), "la mitad alta es la negativa");
    }

    #[test]
    fn el_mulaw_de_los_valores_altos_llega_mas_alto_que_el_pcm() {
        // Con bytes de exponente alto, el mu-law saca mas recorrido que
        // tomarlos como PCM de 8 bits.
        let onda = |b1: u8, b2: u8| -> Vec<u8> {
            (0..0x8000u32).map(|i| if (i / 16) % 2 == 0 { b1 } else { b2 }).collect()
        };
        let mut pico = |mulaw: bool| -> i64 {
            let mut c = C140::nuevo(RELOJ, Bancos::Seguido);
            c.cargar_rom(0x8000, 0, &onda(0x47, 0xC7));
            pon(&mut c, 0, 0x8000, 0, 0x7000, 0xFF, 0x80 | 0x10 | if mulaw { 0x08 } else { 0 });
            tocar(&mut c, 4410).iter().map(|v| v.abs() as i64).max().unwrap()
        };
        let (a, b) = (pico(false), pico(true));
        assert!(a > 0 && b > a, "pcm {a}, mu-law {b}");
    }

    #[test]
    fn sin_vuelta_se_calla_al_llegar_al_final() {
        let mut c = con_onda();
        pon(&mut c, 0, 0x8000, 0, 300, 0xFF, 0x80);
        let s = tocar(&mut c, 4410);
        assert!(s[..200].iter().any(|v| *v != 0));
        assert!(s[2000..].iter().all(|v| *v == 0), "tendria que haberse callado");
    }
}
