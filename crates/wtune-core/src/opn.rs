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
//!     muestras en una ROM interna. Esa ROM no se puede repartir con el
//!     programa, asi que la percusion no suena.
//!   * YM2610: cuatro canales de FM (seis el YM2610B), seis canales de
//!     muestras ADPCM de velocidad fija («ADPCM-A», 18,5 kHz) y el
//!     ADPCM-B. Las muestras van en ROM: en un VGM, en bloques de datos.
//!
//! El FM es `ym2612.rs`. Los dos ADPCM siguen, cuenta por cuenta, los de
//! MAME tal como los lleva libvgm (el de ZXTune).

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
    16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408,
    449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552,
];
const MAS_PASO_A: [i32; 8] = [-16, -16, -16, -16, 32, 80, 112, 144];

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

const TABLA_B1: [i32; 16] = [1, 3, 5, 7, 9, 11, 13, 15, -1, -3, -5, -7, -9, -11, -13, -15];
const TABLA_B2: [i32; 16] = [57, 57, 57, 57, 77, 102, 128, 153, 57, 57, 57, 57, 77, 102, 128, 153];

pub(crate) struct DeltaT {
    /// El del YM2610 lee siempre de la ROM y tiene las direcciones en
    /// paginas de 256 bytes; el del YM2608, de 32 (o de 4 con RAM de un bit).
    es_2610: bool,
    desplaza_base: u32,
    desplaza: u32,
    reg: [u8; 16],
    estado: u8,
    control2: u8,
    pub(crate) memoria: Vec<u8>,
    dir: u32,
    paso_ahora: u32,
    paso: u32,
    empieza: u32,
    acaba: u32,
    limite: u32,
    volumen: i32,
    acc: i32,
    acc_previo: i32,
    delta: i32,
    dato: u8,
    lados: u8,
    escribiendo: bool,
}

impl DeltaT {
    pub(crate) fn nuevo(es_2610: bool) -> DeltaT {
        let desplaza_base = if es_2610 { 8 } else { 5 };
        let control2 = if es_2610 { 1 } else { 0 };
        DeltaT {
            es_2610,
            desplaza_base,
            desplaza: desplaza_base - if control2 & 3 == 0 { 3 } else { 0 },
            reg: [0; 16],
            estado: if es_2610 { 0x20 } else { 0 },
            control2,
            memoria: Vec::new(),
            dir: 0,
            paso_ahora: 0,
            paso: 0,
            empieza: 0,
            acaba: 0,
            limite: u32::MAX,
            volumen: 0,
            acc: 0,
            acc_previo: 0,
            delta: 127,
            dato: 0,
            lados: 3,
            escribiendo: false,
        }
    }

    fn mascara_dir(&self) -> u32 {
        (0x10000u32 << (self.desplaza + 1)) - 1
    }

    fn mascara_memoria(&self) -> usize {
        self.memoria.len().next_power_of_two().max(1) - 1
    }

    fn direcciones(&mut self) {
        let de = |alto: u8, bajo: u8| (alto as u32 * 0x100) | bajo as u32;
        self.empieza = de(self.reg[3], self.reg[2]) << self.desplaza;
        self.acaba = (de(self.reg[5], self.reg[4]) << self.desplaza) | ((1 << self.desplaza) - 1);
        self.limite = de(self.reg[0xD], self.reg[0xC]) << self.desplaza;
    }

    pub(crate) fn escribir(&mut self, r: usize, mut v: u8) {
        if r >= 0x10 {
            return;
        }
        self.reg[r] = v;
        match r {
            0x00 => {
                if self.es_2610 {
                    v |= 0x20;
                }
                self.estado = v & 0xF1;
                if self.estado & 0x80 != 0 {
                    self.paso_ahora = 0;
                    self.acc = 0;
                    self.acc_previo = 0;
                    self.delta = 127;
                    self.dato = 0;
                }
                if self.estado & 0x20 != 0 {
                    self.dir = self.empieza << 1;
                    self.escribiendo = true;
                    if self.memoria.is_empty() {
                        self.estado = 0;
                    } else {
                        let m = self.mascara_memoria() as u32;
                        if (self.acaba & m) as usize >= self.memoria.len() {
                            self.acaba = (self.acaba & !m) | (self.memoria.len() as u32 - 1);
                        }
                        if (self.empieza & m) as usize >= self.memoria.len() {
                            self.estado = 0;
                        }
                    }
                } else {
                    self.dir = 0;
                }
                if self.estado & 0x01 != 0 {
                    self.estado = 0;
                }
            }
            0x01 => {
                if self.es_2610 {
                    v = (v & !3) | (self.control2 & 3);
                }
                self.lados = (v >> 6) & 3;
                if self.control2 & 3 != v & 3 {
                    let nuevo = self.desplaza_base - if v & 3 == 0 { 3 } else { 0 };
                    if nuevo != self.desplaza {
                        self.desplaza = nuevo;
                        self.direcciones();
                    }
                }
                self.control2 = v;
            }
            0x02..=0x05 | 0x0C | 0x0D => self.direcciones(),
            // Escribir en la memoria (la RAM del YM2608).
            0x08 if self.estado & 0xE0 == 0x60 => {
                if self.escribiendo {
                    self.dir = self.empieza << 1;
                    self.escribiendo = false;
                }
                if self.dir != self.acaba << 1 {
                    let m = self.mascara_memoria();
                    if let Some(hueco) = self.memoria.get_mut((self.dir >> 1) as usize & m) {
                        *hueco = v;
                    }
                    self.dir += 2;
                }
            }
            0x09 | 0x0A => self.paso = (self.reg[0xA] as u32 * 0x100) | self.reg[9] as u32,
            0x0B => self.volumen = v as i32,
            _ => {}
        }
    }

    /// Una muestra (al ritmo del FM), ya con su volumen: hasta 255 x 32768.
    pub(crate) fn muestra(&mut self) -> i32 {
        if self.estado & 0xE0 != 0xA0 || self.memoria.is_empty() {
            return 0;
        }
        self.paso_ahora += self.paso;
        if self.paso_ahora >= 1 << 16 {
            let pasos = self.paso_ahora >> 16;
            self.paso_ahora &= 0xFFFF;
            for _ in 0..pasos {
                if self.dir == self.limite.wrapping_shl(1) {
                    self.dir = 0;
                }
                if self.dir == self.acaba << 1 {
                    if self.estado & 0x10 != 0 {
                        // Con la repeticion puesta, vuelve a empezar.
                        self.dir = self.empieza << 1;
                        self.acc = 0;
                        self.delta = 127;
                        self.acc_previo = 0;
                    } else {
                        self.estado = 0;
                        self.acc_previo = 0;
                        return 0;
                    }
                }
                let nibble = if self.dir & 1 != 0 {
                    self.dato & 0x0F
                } else {
                    let m = self.mascara_memoria();
                    self.dato = self.memoria[(self.dir >> 1) as usize & m];
                    self.dato >> 4
                } as usize;
                self.dir = (self.dir + 1) & self.mascara_dir();
                self.acc_previo = self.acc;
                self.acc = (self.acc + TABLA_B1[nibble] * self.delta / 8).clamp(-32768, 32767);
                self.delta = (self.delta * TABLA_B2[nibble] / 64).clamp(127, 24576);
            }
        }
        // Entre una muestra y la siguiente se pasa en linea recta.
        let entre = (self.acc_previo as i64 * (65536 - self.paso_ahora as i64) + self.acc as i64 * self.paso_ahora as i64) >> 16;
        entre as i32 * self.volumen
    }
}

// ---------------------------------------------------------------------------
// El chip
// ---------------------------------------------------------------------------

pub struct Opn {
    clase: Clase,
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
        // El YM2608 lleva dentro la ROM de su percusion, con un sitio fijo
        // para cada sonido: no la trae el fichero.
        let rom_a = if clase == Clase::Ym2608 {
            for (c, (desde, hasta)) in a.iter_mut().zip(crate::opna_ritmo::SITIOS) {
                c.empieza = desde;
                c.acaba = hasta;
            }
            crate::opna_ritmo::ROM.to_vec()
        } else {
            Vec::new()
        };
        Opn {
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
        let rom = if de_b { &mut self.b.memoria } else { &mut self.rom_a };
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
                    0x10 | 0x18 => self.a[c].empieza = ((self.reg_a[0x18 + c] as u32 * 0x100) | self.reg_a[0x10 + c] as u32) << 8,
                    0x20 | 0x28 => self.a[c].acaba = (((self.reg_a[0x28 + c] as u32 * 0x100) | self.reg_a[0x20 + c] as u32) << 8) + 0xFF,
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
                ch.dato = self.rom_a.get((ch.dir >> 1) as usize).copied().unwrap_or(0x80);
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
            (_, 0, 0x00..=0x0F) => self.ssg.escribir(reg, v),
            // El YM2203 no tiene LFO, ni estereo, ni mas de tres canales.
            (Clase::Ym2203, 0, 0x22 | 0x29..=0x2F | 0xB4..=0xB7) => {}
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
            (Clase::Ym2608, 0, 0x29..=0x2F) => {}
            (Clase::Ym2608, 1, 0x00..=0x10) => self.b.escribir(reg as usize, v),
            (Clase::Ym2608, 1, 0x11..=0x2F) => {}
            (Clase::Ym2610, 0, 0x10..=0x1B) => self.b.escribir(reg as usize - 0x10, v),
            (Clase::Ym2610, 0, 0x1C..=0x1F | 0x29..=0x2F) => {}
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
            let escala = n as f64 * if self.clase == Clase::Ym2203 { 32768.0 } else { 65536.0 };
            self.ultima = (izq as f64 / escala, der as f64 / escala);
        }
        // El SSG, a su ritmo.
        let ssg = loop {
            let [a, b, c] = self.ssg.paso();
            if let Some((m, _)) = self.rem_ssg.paso((a + b + c) / 3.0, 0.0) {
                break m;
            }
        };
        self.ultima_ssg = ssg * 0.4;
        (self.ultima.0 + self.ultima_ssg, self.ultima.1 + self.ultima_ssg)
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
        for (r, v) in [(0xB0u8, 0x07u8), (0x40, 0x7F), (0x44, 0x7F), (0x48, 0x7F), (0x3C, 0x01), (0x4C, 0x00), (0x5C, 0x1F), (0x8C, 0x0F)] {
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
        nibbles.chunks(2).map(|p| (p[0] << 4) | p.get(1).copied().unwrap_or(0)).collect()
    }

    #[test]
    fn el_ym2610_toca_sus_muestras_adpcm_a_y_b() {
        // ADPCM-A: una onda de 32 muestras por ciclo, a 18518 Hz (8 MHz /
        // 144 / 3): 578,7 Hz. Va en la pagina 1 de la ROM, por la izquierda.
        let onda: Vec<i32> = (0..8192).map(|i| ((i as f64 * std::f64::consts::TAU / 32.0).sin() * 1500.0) as i32).collect();
        let mut rom = vec![0x80u8; 0x100];
        rom.extend(a_adpcm_a(&onda));
        let mut o = Opn::nuevo(Clase::Ym2610, 8_000_000);
        o.cargar_rom(false, 0x4000, 0, &rom);
        for (r, v) in [(0x01u8, 0x3Fu8), (0x08, 0x9F), (0x10, 0x01), (0x18, 0x00), (0x20, 0x10), (0x28, 0x00), (0x00, 0x01)] {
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
        for (r, v) in [(0x11u8, 0xC0u8), (0x12, 0x00), (0x13, 0x00), (0x14, 0x07), (0x15, 0x00), (0x19, 0x00), (0x1A, 0x80), (0x1B, 0xFF), (0x10, 0x90)] {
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
