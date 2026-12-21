//! La familia OPN de Yamaha, la de los ordenadores japoneses y las placas
//! arcade: YM2203 (PC-88, PC-98 y medio salon recreativo), YM2608 (PC-88VA,
//! PC-98) y YM2610 (Neo Geo y placas de Taito).
//!
//! Todos son el mismo FM que el YM2612 de la Mega Drive (que es el pequeno
//! de la familia) mas un AY-3-8910 dentro (el «SSG») y, segun el chip:
//!
//!   * YM2203: tres canales de FM, sin estereo ni LFO.
//!   * YM2608: seis canales de FM, un canal de muestras ADPCM de
//!     velocidad variable («ADPCM-B» o delta-T) y seis de percusion con las
//!     muestras del usuario o un banco sintético propio.
//!   * YM2610: cuatro canales de FM (seis el YM2610B), seis canales de
//!     muestras ADPCM de velocidad fija («ADPCM-A», 18,5 kHz) y el
//!     ADPCM-B. Las muestras van en ROM: en un VGM, en bloques de datos.
//!
//! FM en ym2612.rs, ADPCM-A según fmopn y ADPCM-B según ymfm.

use crate::ay::Ay;
use crate::ym2612::Ym2612;
use crate::{Remuestreo, HZ};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Clase {
    Ym2203,
    Ym2608,
    Ym2610,
}

// ---------------------------------------------------------------------------
// ADPCM-A
// ---------------------------------------------------------------------------

const PASOS_A: [i32; 49] = [
    16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130,
    143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796,
    876, 963, 1060, 1166, 1282, 1411, 1552,
];
const MAS_PASO_A: [i32; 8] = [-16, -16, -16, -16, 32, 80, 112, 144];

// Posiciones de las seis voces en el banco interno de 8 KiB del OPNA.
const LIMITES: [usize; 7] = [0, 0x1c0, 0x440, 0x1b80, 0x1d00, 0x1f80, 0x2000];

// Banco original generado una vez. Se codifica con el mismo predictor que
// usa el chip para que disparo, velocidad, nivel y panorama sigan sus registros.
fn ritmo() -> Vec<u8> {
    if let Some(data) = crate::arcade::rom_local("ym2608_adpcm_rom.bin") {
        return data;
    }
    static BANK: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    BANK.get_or_init(|| {
        use std::f64::consts::TAU;
        let mut bytes = vec![0u8; 8192];
        let mut seed = 0x482608_u32;
        for voice in 0..6 {
            let mut last = 0.0;
            let mut level = 0i32;
            let mut index = 0i32;
            let count = (LIMITES[voice + 1] - LIMITES[voice]) * 2;
            for k in 0..count {
                let t = k as f64 / if voice < 4 { 18480. } else { 9240. };
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = seed as f64 / 2147483648. - 1.;
                let high = (noise - last) * 0.58;
                last = noise;
                let tone = |hz: f64| (TAU * t * hz).sin();
                let env = |decay: f64| (-t * decay).exp();
                let sample = match voice {
                    0 => {
                        (TAU * (62. * t + 1.25 * (1. - env(155.)))).sin() * env(64.)
                            + high * env(550.) * 0.25
                    }
                    1 => noise * env(42.) * 0.76 + tone(188.) * env(81.) * 0.45,
                    2 => {
                        (high * 0.77 + (tone(4237.) + tone(6181.) + tone(7157.)) * 0.09) * env(6.5)
                    }
                    3 => (high + tone(7529.) * 0.14) * env(87.),
                    4 => {
                        (TAU * (124. * t + 0.9 * (1. - env(60.)))).sin() * env(25.)
                            + 0.2 * tone(241.) * env(46.)
                    }
                    _ => (tone(1680.) * 0.6 + tone(912.) * 0.45 + high * 0.36) * env(155.),
                };
                let target = (sample * 1590. * ((count - k) as f64 / 36.).min(1.)) as i32;
                let step = PASOS_A[index as usize];
                let mut best = (i32::MAX, 0, 0);
                for n in 0..16 {
                    let delta = (2 * (n & 7) + 1) * step / 8;
                    let next = level + if n < 8 { delta } else { -delta };
                    if (-2048..2048).contains(&next) {
                        best = best.min(((target - next).abs(), n, next));
                    }
                }
                let (_, n, next) = best;
                level = next;
                index = (index + MAS_PASO_A[(n & 7) as usize] / 16).clamp(0, 48);
                bytes[LIMITES[voice] + k / 2] |= (n as u8) << if k % 2 == 0 { 4 } else { 0 };
            }
        }
        bytes
    })
    .clone()
}

#[derive(Clone, Copy, Default)]
struct CanalA {
    sonando: bool,
    dato: u8,
    dir: u32,
    paso_ahora: u32,
    empieza: u32,
    acaba: u32,
    nivel: u8,
    acumulado: i32,
    paso: i32,
    salida: i32,
    vol_mul: i32,
    vol_desplaza: u32,
    /// A que lados va: bit 0 la derecha, bit 1 la izquierda.
    lados: u8,
}

// ---------------------------------------------------------------------------
// ADPCM-B (delta-T)
// ---------------------------------------------------------------------------

// Adaptación del decodificador ADPCM-B de ymfm, Aaron Giles, BSD-3-Clause.
// Véase LICENSES/ymfm.txt. Solo se implementan las operaciones de audio VGM.
pub(crate) struct DeltaT {
    pub(crate) memoria: Vec<u8>,
    lados: u8,
    neo: bool,
    regs: [u8; 17],
    playing: bool,
    addr: u32,
    low: bool,
    phase: u16,
    prev: i32,
    current: i32,
    step: i32,
}

impl DeltaT {
    pub(crate) fn nuevo(neo: bool) -> Self {
        let mut regs = [0; 17];
        regs[12..14].fill(255);
        Self {
            memoria: Vec::new(),
            lados: 3,
            neo,
            regs,
            playing: false,
            addr: 0,
            low: false,
            phase: 0,
            prev: 0,
            current: 0,
            step: 127,
        }
    }
    fn word(&self, n: usize) -> u16 {
        u16::from_le_bytes([self.regs[n], self.regs[n + 1]])
    }
    fn page(&self) -> u32 {
        if self.neo {
            256
        } else if self.regs[1] & 3 == 0 {
            4
        } else {
            32
        }
    }
    fn restart(&mut self) {
        self.addr = u32::from(self.word(2)) * self.page();
        self.low = false;
        self.prev = 0;
        self.current = 0;
        self.phase = 0;
        self.step = 127;
    }
    pub(crate) fn escribir(&mut self, r: usize, v: u8) {
        if r >= self.regs.len() {
            return;
        }
        self.regs[r] = v;
        match r {
            0 => {
                if self.neo {
                    self.regs[0] |= 32;
                }
                self.playing = v & 0xc1 == 0x80;
                self.restart();
            }
            1 => self.lados = v >> 6,
            8 if self.regs[0] & 0xe0 == 0x60 => {
                if let Some(byte) = self.memoria.get_mut(self.addr as usize) {
                    *byte = v;
                }
                self.addr = (self.addr + 1) & 0xffffff;
            }
            _ => {}
        }
    }
    pub(crate) fn muestra(&mut self) -> i32 {
        if !self.playing {
            return 0;
        }
        let (phase, tick) = self.phase.overflowing_add(self.word(9));
        self.phase = phase;
        if tick {
            let external = self.regs[0] & 32 != 0;
            let byte = if external {
                let mask = self.memoria.len().next_power_of_two() - 1;
                self.memoria
                    .get(self.addr as usize & mask)
                    .copied()
                    .unwrap_or(255)
            } else {
                self.regs[8]
            };
            let code = if self.low { byte & 15 } else { byte >> 4 };
            self.low = !self.low;
            if external && !self.low {
                let end = |r| (u32::from(self.word(r)) + 1) * self.page() - 1;
                if self.addr == end(4) {
                    if self.regs[0] & 16 == 0 {
                        self.playing = false;
                        return 0;
                    }
                    self.restart();
                } else if self.addr == end(12) {
                    self.addr = 0;
                } else {
                    self.addr = (self.addr + 1) & 0xffffff;
                }
            }
            self.prev = self.current;
            let n = usize::from(code & 7);
            let d = (2 * n as i32 + 1) * self.step / 8;
            self.current = (self.current + if code < 8 { d } else { -d }).clamp(-32768, 32767);
            self.step = (self.step * [57, 57, 57, 57, 77, 102, 128, 153][n] / 64).clamp(127, 24576);
        }
        let interp = i64::from(self.current - self.prev) * i64::from(self.phase);
        (self.prev + (interp >> 16) as i32) * i32::from(self.regs[11])
    }
}

// El chip
// ---------------------------------------------------------------------------

pub struct Opn {
    clase: Clase,
    master: u32,
    divider: u8,
    pub(crate) gains: [f64; 2],
    fm: Ym2612,
    ssg: Ay,
    rem_ssg: Remuestreo,
    ultima_ssg: f64,
    a: [CanalA; 6],
    reg_a: [u8; 0x30],
    nivel_total_a: u8,
    rom_a: Vec<u8>,
    tercio: u8,
    b: DeltaT,
    por_muestra: f64,
    fase: f64,
    ultima: (f64, f64),
}

impl Opn {
    pub fn nuevo(clase: Clase, reloj: u32) -> Opn {
        // El FM del YM2203 saca una muestra cada 72 ciclos; los otros dos,
        // cada 144, como el YM2612. El SSG va a la mitad del reloj en el
        // YM2203 y a la cuarta parte en los otros.
        let (reloj_fm, reloj_ssg) = match clase {
            Clase::Ym2203 => (reloj * 2, reloj / 2),
            _ => (reloj, reloj / 4),
        };
        let mut a = [CanalA::default(); 6];
        for c in a.iter_mut() {
            c.lados = 3;
        }
        let rom_a = if clase == Clase::Ym2608 {
            for (i, c) in a.iter_mut().enumerate() {
                c.empieza = LIMITES[i] as u32;
                c.acaba = LIMITES[i + 1] as u32;
            }
            ritmo()
        } else {
            Vec::new()
        };
        Opn {
            master: reloj,
            divider: 2,
            gains: [1.; 2],
            clase,
            fm: Ym2612::nuevo(reloj_fm),
            ssg: Ay::nuevo(),
            rem_ssg: Remuestreo::nuevo(reloj_ssg as f64 / 8.0),
            ultima_ssg: 0.0,
            a,
            reg_a: [0; 0x30],
            nivel_total_a: 0x3F,
            rom_a,
            tercio: 0,
            b: DeltaT::nuevo(clase == Clase::Ym2610),
            por_muestra: (reloj_fm as f64 / 144.0) / HZ as f64,
            fase: 0.0,
            ultima: (0.0, 0.0),
        }
    }

    /// Un trozo de ROM de muestras (un bloque de datos del VGM): `de_b`
    /// dice si es la del ADPCM-B (o la RAM del YM2608) o la del ADPCM-A.
    pub fn cargar_rom(&mut self, de_b: bool, largo_total: usize, desde: usize, datos: &[u8]) {
        let rom = if de_b {
            &mut self.b.memoria
        } else {
            &mut self.rom_a
        };
        let total = largo_total.clamp(1, 32 << 20);
        if rom.len() != total {
            *rom = vec![0xFF; total];
        }
        if desde < rom.len() {
            let cabe = datos.len().min(rom.len() - desde);
            rom[desde..desde + cabe].copy_from_slice(&datos[..cabe]);
        }
    }

    fn volumen_a(&mut self, c: usize) {
        let ch = &mut self.a[c];
        let volumen = self.nivel_total_a as i32 + ch.nivel as i32;
        if volumen >= 63 {
            ch.vol_mul = 0;
            ch.vol_desplaza = 0;
        } else {
            ch.vol_mul = 15 - (volumen & 7);
            ch.vol_desplaza = 1 + (volumen >> 3) as u32;
        }
        ch.salida = ((ch.acumulado * ch.vol_mul) >> ch.vol_desplaza) & !3;
    }

    fn escribir_a(&mut self, r: usize, v: u8) {
        self.reg_a[r] = v;
        match r {
            0x00 => {
                for c in 0..6 {
                    if (v >> c) & 1 == 0 {
                        continue;
                    }
                    let ch = &mut self.a[c];
                    if v & 0x80 == 0 {
                        ch.dir = ch.empieza << 1;
                        ch.paso_ahora = 0;
                        ch.acumulado = 0;
                        ch.paso = 0;
                        ch.salida = 0;
                        ch.sonando = (ch.empieza as usize) < self.rom_a.len();
                    } else {
                        ch.sonando = false;
                    }
                }
            }
            0x01 => {
                self.nivel_total_a = (v & 0x3F) ^ 0x3F;
                for c in 0..6 {
                    self.volumen_a(c);
                }
            }
            _ => {
                let c = r & 7;
                if c >= 6 {
                    return;
                }
                match r & 0x38 {
                    0x08 => {
                        self.a[c].nivel = (v & 0x1F) ^ 0x1F;
                        self.a[c].lados = (v >> 6) & 3;
                        self.volumen_a(c);
                    }
                    0x10 | 0x18 => {
                        self.a[c].empieza = ((self.reg_a[0x18 + c] as u32 * 0x100)
                            | self.reg_a[0x10 + c] as u32)
                            << 8
                    }
                    0x20 | 0x28 => {
                        self.a[c].acaba = (((self.reg_a[0x28 + c] as u32 * 0x100)
                            | self.reg_a[0x20 + c] as u32)
                            << 8)
                            + 0xFF
                    }
                    _ => {}
                }
            }
        }
    }

    /// Un paso de los canales ADPCM-A. `lentos` deja fuera los dos ultimos,
    /// que en el YM2608 van a la mitad de velocidad.
    fn paso_a(&mut self, lentos: bool) {
        let cuantos = if lentos { 6 } else { 4 };
        for ch in self.a.iter_mut().take(cuantos).filter(|c| c.sonando) {
            if ch.dir & 0x1F_FFFF == (ch.acaba << 1) & 0x1F_FFFF {
                ch.sonando = false;
                continue;
            }
            let nibble = if ch.dir & 1 != 0 {
                ch.dato & 0x0F
            } else {
                ch.dato = self
                    .rom_a
                    .get((ch.dir >> 1) as usize)
                    .copied()
                    .unwrap_or(0x80);
                ch.dato >> 4
            } as i32;
            ch.dir += 1;
            let valor = (2 * (nibble & 7) + 1) * PASOS_A[(ch.paso / 16) as usize] / 8;
            ch.acumulado = (ch.acumulado + if nibble & 8 != 0 { -valor } else { valor }) & 0xFFF;
            if ch.acumulado & 0x800 != 0 {
                ch.acumulado |= !0xFFF;
            }
            ch.paso = (ch.paso + MAS_PASO_A[(nibble & 7) as usize]).clamp(0, 48 * 16);
            ch.salida = ((ch.acumulado * ch.vol_mul) >> ch.vol_desplaza) & !3;
        }
    }

    /// `parte` es la mitad de los registros (0 o 1).
    pub fn escribir(&mut self, parte: u8, reg: u8, v: u8) {
        match (self.clase, parte, reg) {
            (Clase::Ym2203 | Clase::Ym2608, 0, 0x2d..=0x2f) => {
                // Las dos líneas del predivisor se enclavan al seleccionar
                // el registro. Se conservan fase, envolventes y temporizadores.
                let next = match reg {
                    0x2d => self.divider | 2,
                    0x2e => self.divider | 1,
                    _ => 0,
                };
                if next != self.divider {
                    self.divider = next;
                    let clk =
                        self.master as f64 / if self.clase == Clase::Ym2608 { 2. } else { 1. };
                    let (fm, ssg) = match next {
                        2 => (72., 4.),
                        3 => (36., 2.),
                        _ => (24., 1.),
                    };
                    self.por_muestra = clk / fm / HZ as f64;
                    self.rem_ssg = Remuestreo::nuevo(clk / (4. * ssg));
                }
            }
            (_, 0, 0x00..=0x0F) => self.ssg.escribir(reg, v),
            // El YM2203 no tiene LFO, ni estereo, ni mas de tres canales.
            (Clase::Ym2203, 0, 0x22 | 0x29..=0x2C | 0xB4..=0xB7) => {}
            (Clase::Ym2203, 0, 0x28) => {
                if v & 7 < 3 {
                    self.fm.escribir(0, reg, v);
                }
            }
            (Clase::Ym2203, 1, _) => {}
            // La percusion del YM2608: sus registros son los del ADPCM-A
            // corridos 0x10 (no lleva los de donde esta cada sonido, que
            // son fijos).
            (Clase::Ym2608, 0, 0x10..=0x1F) => self.escribir_a(reg as usize - 0x10, v),
            (Clase::Ym2608, 0, 0x29..=0x2C) => {}
            (Clase::Ym2608, 1, 0x00..=0x10) => self.b.escribir(reg as usize, v),
            (Clase::Ym2608, 1, 0x11..=0x2F) => {}
            (Clase::Ym2610, 0, 0x10..=0x1B) => self.b.escribir(reg as usize - 0x10, v),
            (Clase::Ym2610, 0, 0x1C..=0x1F | 0x29..=0x2C) => {}
            (Clase::Ym2610, 1, 0x00..=0x2F) => self.escribir_a(reg as usize, v),
            _ => self.fm.escribir(parte, reg, v),
        }
    }

    /// La muestra siguiente a la frecuencia de salida, de -1 a 1 por lado.
    pub fn muestra(&mut self) -> (f64, f64) {
        self.fase += self.por_muestra;
        let (mut izq, mut der, mut n) = (0i64, 0i64, 0);
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            let (l, r) = self.fm.muestra_propia();
            let (mut l, mut r) = (l as i64, r as i64);
            if self.clase != Clase::Ym2203 {
                // Un paso cada tres muestras del FM; en el YM2608, los dos
                // ultimos canales cada seis.
                self.tercio += 1;
                if self.tercio % 3 == 0 {
                    self.paso_a(self.clase != Clase::Ym2608 || self.tercio >= 6);
                }
                if self.tercio >= 6 {
                    self.tercio = 0;
                }
                for ch in self.a.iter().filter(|c| c.sonando) {
                    if ch.lados & 2 != 0 {
                        l += (ch.salida as i64) << 1;
                    }
                    if ch.lados & 1 != 0 {
                        r += (ch.salida as i64) << 1;
                    }
                }
            }
            if self.clase != Clase::Ym2203 {
                let m = (self.b.muestra() >> 8) as i64;
                if self.b.lados & 2 != 0 {
                    l += m;
                }
                if self.b.lados & 1 != 0 {
                    r += m;
                }
            }
            izq += l;
            der += r;
            n += 1;
        }
        if n > 0 {
            // Como en libvgm: el YM2203 a escala entera y los otros dos, que
            // suman las muestras, a la mitad.
            let escala = n as f64
                * if self.clase == Clase::Ym2203 {
                    32768.0
                } else {
                    65536.0
                };
            self.ultima = (izq as f64 / escala, der as f64 / escala);
        }
        // El SSG, a su ritmo.
        let ssg = loop {
            let [a, b, c] = self.ssg.paso();
            if let Some((m, _)) = self.rem_ssg.paso((a + b + c) / 3.0, 0.0) {
                break m;
            }
        };
        self.ultima_ssg = ssg * 0.4 * self.gains[1];
        (
            self.ultima.0 * self.gains[0] + self.ultima_ssg,
            self.ultima.1 * self.gains[0] + self.ultima_ssg,
        )
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn tocar(o: &mut Opn, pares: usize) -> Vec<i16> {
        let mut s = Vec::new();
        for _ in 0..pares {
            let (l, r) = o.muestra();
            s.push(crate::a_i16(l));
            s.push(crate::a_i16(r));
        }
        s
    }

    /// Un seno puro en el canal 1 del FM: algoritmo 7, solo el operador 4.
    fn seno(o: &mut Opn, numero: u16, octava: u8) {
        for (r, v) in [
            (0xB0u8, 0x07u8),
            (0x40, 0x7F),
            (0x44, 0x7F),
            (0x48, 0x7F),
            (0x3C, 0x01),
            (0x4C, 0x00),
            (0x5C, 0x1F),
            (0x8C, 0x0F),
        ] {
            o.escribir(0, r, v);
        }
        o.escribir(0, 0xA4, (octava << 3) | (numero >> 8) as u8);
        o.escribir(0, 0xA0, numero as u8);
        o.escribir(0, 0x28, 0xF0);
    }

    #[test]
    fn el_ym2203_tiene_su_fm_y_su_ssg_cada_uno_a_su_reloj() {
        // Con el reloj de 4 MHz, el FM da una muestra cada 72 ciclos: la
        // nota es numero x 2^octava x 55556 / 2^21. Con 1038 y octava 4,
        // 440 Hz.
        let mut o = Opn::nuevo(Clase::Ym2203, 4_000_000);
        seno(&mut o, 1038, 4);
        let s = tocar(&mut o, 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..], 0);
        assert!((hz - 440.0).abs() < 1.5, "{hz} Hz");
        // El SSG: un tono en el canal A. Su reloj es la mitad: 2 MHz / 16 /
        // 284 = 440,1 Hz.
        let mut o = Opn::nuevo(Clase::Ym2203, 4_000_000);
        for (r, v) in [(0u8, 28u8), (1, 1), (7, 0x3E), (8, 15)] {
            o.escribir(0, r, v);
        }
        let s = tocar(&mut o, 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..], 0);
        assert!((hz - 440.1).abs() < 1.5, "{hz} Hz");
        // No tiene mas que tres canales: la tecla del cuarto no hace nada.
        let mut o = Opn::nuevo(Clase::Ym2203, 4_000_000);
        o.escribir(0, 0x28, 0xF4);
        assert!(tocar(&mut o, 4000).iter().all(|v| *v == 0));
    }

    #[test]
    fn el_ym2608_va_al_ritmo_del_ym2612_con_el_ssg_a_un_cuarto() {
        // 8 MHz: una muestra de FM cada 144 ciclos, como el YM2203 a 4 MHz.
        let mut o = Opn::nuevo(Clase::Ym2608, 8_000_000);
        seno(&mut o, 1038, 4);
        let s = tocar(&mut o, 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..], 0);
        assert!((hz - 440.0).abs() < 1.5, "{hz} Hz");
        let mut o = Opn::nuevo(Clase::Ym2608, 8_000_000);
        for (r, v) in [(0u8, 28u8), (1, 1), (7, 0x3E), (8, 15)] {
            o.escribir(0, r, v);
        }
        let s = tocar(&mut o, 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..], 0);
        assert!((hz - 440.1).abs() < 1.5, "{hz} Hz");
    }

    /// Codifica una onda en el ADPCM-A, con su mismo descodificador: a cada
    /// muestra, el codigo que mas la acerca.
    fn a_adpcm_a(onda: &[i32]) -> Vec<u8> {
        let (mut acc, mut paso) = (0i32, 0i32);
        let mut nibbles = Vec::new();
        for objetivo in onda {
            let mejor = (0..16)
                .min_by_key(|n| {
                    let valor = (2 * (n & 7) + 1) * PASOS_A[(paso / 16) as usize] / 8;
                    (acc + if n & 8 != 0 { -valor } else { valor } - objetivo).abs()
                })
                .unwrap();
            let valor = (2 * (mejor & 7) + 1) * PASOS_A[(paso / 16) as usize] / 8;
            acc += if mejor & 8 != 0 { -valor } else { valor };
            paso = (paso + MAS_PASO_A[(mejor & 7) as usize]).clamp(0, 48 * 16);
            nibbles.push(mejor as u8);
        }
        nibbles
            .chunks(2)
            .map(|p| (p[0] << 4) | p.get(1).copied().unwrap_or(0))
            .collect()
    }

    #[test]
    fn el_ym2610_toca_sus_muestras_adpcm_a_y_b() {
        // ADPCM-A: una onda de 32 muestras por ciclo, a 18518 Hz (8 MHz /
        // 144 / 3): 578,7 Hz. Va en la pagina 1 de la ROM, por la izquierda.
        let onda: Vec<i32> = (0..8192)
            .map(|i| ((i as f64 * std::f64::consts::TAU / 32.0).sin() * 1500.0) as i32)
            .collect();
        let mut rom = vec![0x80u8; 0x100];
        rom.extend(a_adpcm_a(&onda));
        let mut o = Opn::nuevo(Clase::Ym2610, 8_000_000);
        o.cargar_rom(false, 0x4000, 0, &rom);
        for (r, v) in [
            (0x01u8, 0x3Fu8),
            (0x08, 0x9F),
            (0x10, 0x01),
            (0x18, 0x00),
            (0x20, 0x10),
            (0x28, 0x00),
            (0x00, 0x01),
        ] {
            o.escribir(1, r, v);
        }
        let s = tocar(&mut o, 8000);
        let hz = crate::pruebas_comunes::frecuencia(&s[400..], 0);
        assert!((hz - 578.7).abs() < 3.0, "{hz} Hz");
        assert!(s.chunks_exact(2).all(|p| p[1] == 0) && s.iter().any(|v| v.abs() > 8000));
        // Al llegar al final (la pagina 0x10) se calla solo.
        let s = tocar(&mut o, 44100);
        assert!(s[30000..].iter().all(|v| *v == 0));
        // ADPCM-B: la misma idea con su codificacion (aqui basta un tren de
        // codigos que sube y baja: una onda triangular) y velocidad
        // variable. Con delta 0x8000 va a la mitad del ritmo del FM.
        let mut rom = Vec::new();
        for _ in 0..256 {
            rom.extend_from_slice(&[0x77, 0x77, 0xFF, 0xFF, 0xFF, 0xFF, 0x77, 0x77]);
        }
        let mut o = Opn::nuevo(Clase::Ym2610, 8_000_000);
        o.cargar_rom(true, 0x1000, 0, &rom);
        for (r, v) in [
            (0x11u8, 0xC0u8),
            (0x12, 0x00),
            (0x13, 0x00),
            (0x14, 0x07),
            (0x15, 0x00),
            (0x19, 0x00),
            (0x1A, 0x80),
            (0x1B, 0xFF),
            (0x10, 0x90),
        ] {
            o.escribir(0, r, v);
        }
        let s = tocar(&mut o, 44100);
        // 16 muestras por ciclo a 27778 Hz: 1736 Hz. Y con la repeticion
        // puesta no se acaba.
        let hz = crate::pruebas_comunes::frecuencia(&s[400..], 0);
        assert!((hz - 1736.1).abs() < 9.0, "{hz} Hz");
        assert!(s[80000..].iter().any(|v| v.abs() > 2000));
    }
}
