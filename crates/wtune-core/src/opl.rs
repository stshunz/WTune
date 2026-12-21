//! La familia OPL de Yamaha: el FM de dos operadores de las tarjetas de
//! sonido del PC (AdLib, Sound Blaster), de muchas placas arcade y del
//! MSX-AUDIO.
//!
//!   * YM3526 (OPL): nueve canales de dos operadores, o seis mas cinco de
//!     percusion.
//!   * YM3812 (OPL2): lo mismo con cuatro formas de onda.
//!   * Y8950 (MSX-AUDIO): un YM3526 con un canal de muestras ADPCM.
//!   * YMF262 (OPL3): dieciocho canales, ocho formas de onda, estereo y
//!     voces de cuatro operadores juntando canales de dos en dos. Es el de
//!     las Sound Blaster 16. Saca una muestra cada 288 ciclos de su reloj
//!     (los mismos 49716 Hz con el de 14,32 MHz).
//!
//! Sigue, cuenta por cuenta, el de MAME (de Jarek Burczynski y Tatsuyuki
//! Satoh) tal como lo llevan libvgm y ZXTune. El chip saca una muestra cada
//! 72 ciclos de su reloj (49716 Hz con el de 3,58 MHz).

use crate::opn::DeltaT;
use crate::HZ;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Clase {
    Ym3526,
    Ym3812,
    Y8950,
    Ymf262,
}

const FREQ_MASK: u32 = 0xFFFF;
const MAX_ATT: i32 = 511;
const TL_RES_LEN: usize = 256;
const RATE_STEPS: usize = 8;

const EG_ATT: u8 = 4;
const EG_DEC: u8 = 3;
const EG_SUS: u8 = 2;
const EG_REL: u8 = 1;
const EG_OFF: u8 = 0;

/// Que operador es cada registro (de 0x20 en adelante, sus cinco bits
/// bajos): canal por dos mas el operador.
const SLOT_ARRAY: [i8; 32] = [0, 2, 4, 1, 3, 5, -1, -1, 6, 8, 10, 7, 9, 11, -1, -1, 12, 14, 16, 13, 15, 17, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1];

/// La atenuacion por nota («key scale level»), en pasos de 0,09375 dB.
#[rustfmt::skip]
const KSL_TAB: [u32; 8 * 16] = [
    0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,
    0,0,0,0,0,0,0,0,0,8,12,16,20,24,28,32,
    0,0,0,0,0,12,20,28,32,40,44,48,52,56,60,64,
    0,0,0,20,32,44,52,60,64,72,76,80,84,88,92,96,
    0,0,32,52,64,76,84,92,96,104,108,112,116,120,124,128,
    0,32,64,84,96,108,116,124,128,136,140,144,148,152,156,160,
    0,64,96,116,128,140,148,156,160,168,172,176,180,184,188,192,
    0,96,128,148,160,172,180,188,192,200,204,208,212,216,220,224,
];
const KSL_SHIFT: [u32; 4] = [31, 1, 2, 0];

#[rustfmt::skip]
const EG_INC: [u8; 15 * RATE_STEPS] = [
    0,1, 0,1, 0,1, 0,1,
    0,1, 0,1, 1,1, 0,1,
    0,1, 1,1, 0,1, 1,1,
    0,1, 1,1, 1,1, 1,1,
    1,1, 1,1, 1,1, 1,1,
    1,1, 1,2, 1,1, 1,2,
    1,2, 1,2, 1,2, 1,2,
    1,2, 2,2, 1,2, 2,2,
    2,2, 2,2, 2,2, 2,2,
    2,2, 2,4, 2,2, 2,4,
    2,4, 2,4, 2,4, 2,4,
    2,4, 4,4, 2,4, 4,4,
    4,4, 4,4, 4,4, 4,4,
    8,8, 8,8, 8,8, 8,8,
    0,0, 0,0, 0,0, 0,0,
];

/// Que fila de `EG_INC` toca a cada velocidad (de 0 a 95).
fn eg_fila(v: u32) -> usize {
    RATE_STEPS
        * match v {
            0..=15 => 14,
            16..=67 => (v as usize) & 3,
            68..=71 => 4 + (v as usize - 68),
            72..=75 => 8 + (v as usize - 72),
            _ => 12,
        }
}

fn eg_desplaza(v: u32) -> u32 {
    match v {
        0..=15 => 0,
        16..=67 => 12 - (v - 16) / 4,
        _ => 0,
    }
}

const MUL_TAB: [u32; 16] = [1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 20, 24, 24, 30, 30];

/// El tremolo: un triangulo de 210 pasos que sube hasta 26.
fn lfo_am(i: usize) -> u32 {
    match i {
        0..=6 => 0,
        7..=106 => ((i - 7) / 4 + 1) as u32,
        107..=109 => 26,
        _ => 25 - ((i - 110) / 4) as u32,
    }
}

/// El vibrato: por los tres bits altos de la nota y la profundidad.
#[rustfmt::skip]
const LFO_PM_TABLE: [i8; 8 * 8 * 2] = [
    0,0,0,0,0,0,0,0,
    0,0,0,0,0,0,0,0,
    0,0,0,0,0,0,0,0,
    1,0,0,0,-1,0,0,0,
    1,0,0,0,-1,0,0,0,
    2,1,0,-1,-2,-1,0,1,
    1,0,0,0,-1,0,0,0,
    3,1,0,-1,-3,-1,0,1,
    2,1,0,-1,-2,-1,0,1,
    4,2,0,-2,-4,-2,0,2,
    2,1,0,-1,-2,-1,0,1,
    5,2,0,-2,-5,-2,0,2,
    3,1,0,-1,-3,-1,0,1,
    6,3,0,-3,-6,-3,0,3,
    3,1,0,-1,-3,-1,0,1,
    7,3,0,-3,-7,-3,0,3,
];

#[derive(Clone, Copy, Default)]
struct Slot {
    ar: u32,
    dr: u32,
    rr: u32,
    ksr_bits: u32,
    ksl: u32,
    ksr: u32,
    mul: u32,
    cnt: u32,
    incr: u32,
    fb: u32,
    con: bool,
    op1_out: [i32; 2],
    eg_type: bool,
    state: u8,
    tl: u32,
    tll: u32,
    volume: i32,
    sl: i32,
    eg_sh_ar: u32,
    eg_sel_ar: usize,
    eg_sh_dr: u32,
    eg_sel_dr: usize,
    eg_sh_rr: u32,
    eg_sel_rr: usize,
    key: u32,
    am: bool,
    vib: bool,
    wavetable: usize,
    de_opl3: bool,
}

#[derive(Clone, Copy, Default)]
struct Canal {
    slot: [Slot; 2],
    block_fnum: u32,
    fc: u32,
    ksl_base: u32,
    kcode: u32,
}

pub struct Opl {
    clase: Clase,
    /// Nueve canales, o dieciocho en el YMF262.
    c: Vec<Canal>,
    /// Del YMF262: si esta en su modo propio, que canales van de cuatro
    /// operadores y a que salidas va cada uno (cuatro bits).
    modo_opl3: bool,
    cuatro_op: [bool; 18],
    pan: [u8; 18],
    /// El largo de la tabla de niveles y el umbral de silencio, que
    /// cambian con el chip.
    env_quiet: u32,
    eg_cnt: u32,
    rhythm: u8,
    lfo_am_cnt: u32,
    lfo_pm_cnt: u32,
    lfo_am_depth: bool,
    lfo_pm_depth_range: u32,
    lfo_am: u32,
    lfo_pm: u32,
    noise_rng: u32,
    wavesel: bool,
    mode: u8,
    tl_tab: Vec<i32>,
    sin_tab: Vec<u32>,
    delta: DeltaT,
    por_muestra: f64,
    fase: f64,
    ultima: f64,
    ultima_estereo: (f64, f64),
}

impl Opl {
    pub fn nuevo(clase: Clase, reloj: u32) -> Opl {
        let es_opl3 = clase == Clase::Ymf262;
        let niveles = if es_opl3 { 13 } else { 12 };
        let tl_len = niveles * 2 * TL_RES_LEN;
        let mut tl_tab = vec![0i32; tl_len];
        for x in 0..TL_RES_LEN {
            let m = (65536.0 / 2f64.powf((x + 1) as f64 * (0.125 / 4.0) / 8.0)).floor();
            let mut n = (m as i32) >> 4;
            n = if n & 1 != 0 { (n >> 1) + 1 } else { n >> 1 };
            n <<= 1;
            for i in 0..niveles {
                tl_tab[x * 2 + i * 2 * TL_RES_LEN] = n >> i;
                tl_tab[x * 2 + 1 + i * 2 * TL_RES_LEN] = -(n >> i);
            }
        }
        // Las cuatro formas de onda: el seno, medio seno, el seno
        // rectificado y cuartos de seno.
        let mut sin_tab = vec![0u32; 1024 * 8];
        let callado = tl_len as u32;
        for i in 0..1024 {
            let m = ((i * 2 + 1) as f64 * std::f64::consts::PI / 1024.0).sin();
            let o = 8.0 * (1.0 / m.abs()).ln() / 2f64.ln() / (0.125 / 4.0);
            let n = (2.0 * o) as i32;
            let n = if n & 1 != 0 { (n >> 1) + 1 } else { n >> 1 };
            sin_tab[i] = (n * 2 + if m >= 0.0 { 0 } else { 1 }) as u32;
        }
        for i in 0..1024 {
            sin_tab[1024 + i] = if i & 512 != 0 { callado } else { sin_tab[i] };
            sin_tab[2048 + i] = sin_tab[i & 511];
            sin_tab[3072 + i] = if i & 256 != 0 { callado } else { sin_tab[i & 255] };
            // Las cuatro del YMF262: el seno y el seno rectificado al doble
            // de frecuencia en media onda, la cuadrada y una exponencial.
            sin_tab[4096 + i] = if i & 512 != 0 { callado } else { sin_tab[i * 2] };
            sin_tab[5120 + i] = if i & 512 != 0 { callado } else { sin_tab[(i * 2) & 511] };
            sin_tab[6144 + i] = if i & 512 != 0 { 1 } else { 0 };
            sin_tab[7168 + i] = (if i & 512 != 0 { (1023 - i as u32) * 16 + 1 } else { i as u32 * 16 }).min(callado);
        }
        let mut o = Opl {
            clase,
            c: vec![Canal::default(); if es_opl3 { 18 } else { 9 }],
            modo_opl3: false,
            cuatro_op: [false; 18],
            pan: [0x0F; 18],
            env_quiet: (tl_len >> 4) as u32,
            eg_cnt: 0,
            rhythm: 0,
            lfo_am_cnt: 0,
            lfo_pm_cnt: 0,
            lfo_am_depth: false,
            lfo_pm_depth_range: 0,
            lfo_am: 0,
            lfo_pm: 0,
            noise_rng: 1,
            wavesel: false,
            mode: 0,
            tl_tab,
            sin_tab,
            delta: DeltaT::nuevo(false),
            por_muestra: (reloj as f64 / if es_opl3 { 288.0 } else { 72.0 }) / HZ as f64,
            fase: 0.0,
            ultima: 0.0,
            ultima_estereo: (0.0, 0.0),
        };
        // El arranque: todos los registros a cero, del ultimo al primero.
        for parte in 0..if es_opl3 { 2 } else { 1 } {
            for r in 1..=4u8 {
                o.escribir_en(parte, r, 0);
            }
            for r in (0x20..=0xFFu8).rev() {
                o.escribir_en(parte, r, 0);
            }
        }
        for c in o.c.iter_mut() {
            for s in c.slot.iter_mut() {
                s.wavetable = 0;
                s.state = EG_OFF;
                s.volume = MAX_ATT;
            }
        }
        o
    }

    /// La memoria de muestras del Y8950 (un bloque de datos del VGM).
    pub fn cargar_rom(&mut self, largo_total: usize, desde: usize, datos: &[u8]) {
        let rom = &mut self.delta.memoria;
        let total = largo_total.clamp(1, 32 << 20);
        if rom.len() != total {
            *rom = vec![0xFF; total];
        }
        if desde < rom.len() {
            let cabe = datos.len().min(rom.len() - desde);
            rom[desde..desde + cabe].copy_from_slice(&datos[..cabe]);
        }
    }

    fn tecla(s: &mut Slot, pulsar: bool, cual: u32) {
        if pulsar {
            if s.key == 0 {
                s.cnt = 0;
                s.state = EG_ATT;
            }
            s.key |= cual;
        } else if s.key != 0 {
            s.key &= !cual;
            if s.key == 0 && s.state > EG_REL {
                s.state = EG_REL;
            }
        }
    }

    fn velocidades_ataque(s: &mut Slot) {
        if s.ar + s.ksr < 16 + if s.de_opl3 { 60 } else { 62 } {
            s.eg_sh_ar = eg_desplaza(s.ar + s.ksr);
            s.eg_sel_ar = eg_fila(s.ar + s.ksr);
        } else {
            s.eg_sh_ar = 0;
            s.eg_sel_ar = 13 * RATE_STEPS;
        }
    }

    /// El incremento de fase y las velocidades de un operador, por la nota
    /// del canal que manda en el (el suyo o, en las voces de cuatro
    /// operadores, el primero de los dos).
    fn calc_fcslot_de(s: &mut Slot, fc: u32, kcode: u32) {
        s.incr = fc.wrapping_mul(s.mul);
        let ksr = kcode >> s.ksr_bits;
        if s.ksr != ksr {
            s.ksr = ksr;
            Self::velocidades_ataque(s);
            s.eg_sh_dr = eg_desplaza(s.dr + s.ksr);
            s.eg_sel_dr = eg_fila(s.dr + s.ksr);
            s.eg_sh_rr = eg_desplaza(s.rr + s.ksr);
            s.eg_sel_rr = eg_fila(s.rr + s.ksr);
        }
    }

    pub fn escribir(&mut self, r: u8, v: u8) {
        self.escribir_en(0, r, v);
    }

    /// Si un canal es la segunda mitad de una voz de cuatro operadores, el
    /// canal que manda.
    fn manda(&self, canal: usize) -> Option<usize> {
        (matches!(canal, 3..=5 | 12..=14) && self.cuatro_op[canal - 3]).then(|| canal - 3)
    }

    /// `parte` es la mitad de los registros: solo el YMF262 tiene dos.
    pub fn escribir_en(&mut self, parte: u8, r: u8, v: u8) {
        let es_opl3 = self.clase == Clase::Ymf262;
        let desde = if es_opl3 && parte != 0 { 9 } else { 0 };
        if es_opl3 && parte != 0 && r < 0x20 {
            match r {
                // Que voces van de cuatro operadores.
                0x04 => {
                    for (bit, canal) in [0usize, 1, 2, 9, 10, 11].into_iter().enumerate() {
                        self.cuatro_op[canal] = (v >> bit) & 1 != 0;
                    }
                }
                0x05 => self.modo_opl3 = v & 1 != 0,
                _ => {}
            }
            return;
        }
        if es_opl3 && r < 0x20 && !matches!(r, 0x08) {
            // Del primer banco del YMF262 solo importa aqui el registro 8.
            if r == 0x01 {
                return;
            }
        }
        let hueco = match SLOT_ARRAY[(r & 0x1F) as usize] {
            h if h >= 0 => h + desde as i8 * 2,
            h => h,
        };
        for s in self.c.iter_mut().flat_map(|c| c.slot.iter_mut()) {
            s.de_opl3 = es_opl3;
        }
        match r & 0xE0 {
            0x00 => match r {
                0x01 => {
                    if self.clase == Clase::Ym3812 {
                        self.wavesel = v & 0x20 != 0;
                    }
                }
                0x08 => {
                    self.mode = v;
                    if self.clase == Clase::Y8950 {
                        self.delta.escribir(1, v & 0x0F);
                    }
                }
                0x07 | 0x09..=0x12 => {
                    if self.clase == Clase::Y8950 {
                        self.delta.escribir(r as usize - 7, v);
                    }
                }
                _ => {}
            },
            0x20 | 0x40 | 0x60 | 0x80 => {
                if hueco < 0 {
                    return;
                }
                let canal = hueco as usize / 2;
                let jefe = self.manda(canal).unwrap_or(canal);
                let (fc_jefe, kcode_jefe, ksl_jefe) = (self.c[jefe].fc, self.c[jefe].kcode, self.c[jefe].ksl_base);
                let c = &mut self.c[canal];
                let n = hueco as usize & 1;
                match r & 0xE0 {
                    0x20 => {
                        let s = &mut c.slot[n];
                        s.mul = MUL_TAB[(v & 0x0F) as usize];
                        s.ksr_bits = if v & 0x10 != 0 { 0 } else { 2 };
                        s.eg_type = v & 0x20 != 0;
                        s.vib = v & 0x40 != 0;
                        s.am = v & 0x80 != 0;
                        Self::calc_fcslot_de(s, fc_jefe, kcode_jefe);
                    }
                    0x40 => {
                        let base = ksl_jefe;
                        let s = &mut c.slot[n];
                        s.ksl = KSL_SHIFT[(v >> 6) as usize];
                        s.tl = ((v & 0x3F) as u32) << 2;
                        s.tll = s.tl + (base >> s.ksl);
                    }
                    0x60 => {
                        let s = &mut c.slot[n];
                        s.ar = if v >> 4 != 0 { 16 + (((v >> 4) as u32) << 2) } else { 0 };
                        Self::velocidades_ataque(s);
                        s.dr = if v & 0x0F != 0 { 16 + (((v & 0x0F) as u32) << 2) } else { 0 };
                        s.eg_sh_dr = eg_desplaza(s.dr + s.ksr);
                        s.eg_sel_dr = eg_fila(s.dr + s.ksr);
                    }
                    _ => {
                        let s = &mut c.slot[n];
                        let sl = (v >> 4) as i32;
                        s.sl = (if sl == 15 { 31 } else { sl }) * 16;
                        s.rr = if v & 0x0F != 0 { 16 + (((v & 0x0F) as u32) << 2) } else { 0 };
                        s.eg_sh_rr = eg_desplaza(s.rr + s.ksr);
                        s.eg_sel_rr = eg_fila(s.rr + s.ksr);
                    }
                }
            }
            0xA0 => {
                if r == 0xBD {
                    if desde != 0 {
                        return;
                    }
                    self.lfo_am_depth = v & 0x80 != 0;
                    self.lfo_pm_depth_range = if v & 0x40 != 0 { 8 } else { 0 };
                    self.rhythm = v & 0x3F;
                    let con = v & 0x20 != 0;
                    // El bombo usa los dos operadores del canal 7; los
                    // otros cuatro, uno cada uno de los canales 8 y 9.
                    for (canal, n, bit) in [(6, 0, 0x10u8), (6, 1, 0x10), (7, 0, 0x01), (7, 1, 0x08), (8, 0, 0x04), (8, 1, 0x02)] {
                        Self::tecla(&mut self.c[canal].slot[n], con && v & bit != 0, 2);
                    }
                    return;
                }
                if (r & 0x0F) > 8 {
                    return;
                }
                let n = (r & 0x0F) as usize + desde;
                let modo = self.mode;
                // La segunda mitad de una voz de cuatro operadores no tiene
                // tecla ni nota propias; la primera pulsa las dos.
                let es_segunda = self.manda(n).is_some();
                let con_pareja = matches!(n, 0..=2 | 9..=11) && self.cuatro_op[n];
                if r & 0x10 != 0 && !es_segunda {
                    let hasta = if con_pareja { n + 3 } else { n };
                    for canal in [n, hasta] {
                        for s in self.c[canal].slot.iter_mut() {
                            Self::tecla(s, v & 0x20 != 0, 1);
                        }
                        if hasta == n {
                            break;
                        }
                    }
                }
                let c = &mut self.c[n];
                let block_fnum = if r & 0x10 == 0 { (c.block_fnum & 0x1F00) | v as u32 } else { (((v & 0x1F) as u32) << 8) | (c.block_fnum & 0xFF) };
                if c.block_fnum != block_fnum {
                    let block = block_fnum >> 10;
                    c.block_fnum = block_fnum;
                    c.ksl_base = KSL_TAB[(block_fnum >> 6) as usize];
                    c.fc = ((block_fnum & 0x3FF) * 4096) >> (7 - block);
                    c.kcode = (block_fnum & 0x1C00) >> 9;
                    c.kcode |= if modo & 0x40 != 0 { (block_fnum & 0x100) >> 8 } else { (block_fnum & 0x200) >> 9 };
                    let (fc, kcode, ksl_base) = (c.fc, c.kcode, c.ksl_base);
                    if !es_segunda {
                        let hasta = if con_pareja { n + 3 } else { n };
                        for canal in [n, hasta] {
                            for s in self.c[canal].slot.iter_mut() {
                                s.tll = s.tl + (ksl_base >> s.ksl);
                                Self::calc_fcslot_de(s, fc, kcode);
                            }
                            if hasta == n {
                                break;
                            }
                        }
                    }
                }
            }
            0xC0 => {
                if (r & 0x0F) > 8 {
                    return;
                }
                let n = (r & 0x0F) as usize + desde;
                // Las salidas: en su modo propio, un bit por salida; si no,
                // todas.
                self.pan[n] = if self.modo_opl3 { v >> 4 } else { 0x0F };
                let s = &mut self.c[n].slot[0];
                s.fb = match (v >> 1) & 7 {
                    0 => 0,
                    f => f as u32 + 7,
                };
                s.con = v & 1 != 0;
            }
            _ => {
                if hueco >= 0 && (self.wavesel || es_opl3) {
                    let onda = if es_opl3 && self.modo_opl3 { v & 7 } else { v & 3 };
                    self.c[hueco as usize / 2].slot[hueco as usize & 1].wavetable = onda as usize * 1024;
                }
            }
        }
    }

    #[inline]
    fn op_calc(&self, phase: u32, env: u32, pm: i32, onda: usize) -> i32 {
        let i = ((phase & !FREQ_MASK) as i32).wrapping_add(pm.wrapping_shl(16)) >> 16;
        let p = (env << 4) + self.sin_tab[onda + (i & 1023) as usize];
        self.tl_tab.get(p as usize).copied().unwrap_or(0)
    }

    #[inline]
    fn op_calc1(&self, phase: u32, env: u32, pm: i32, onda: usize) -> i32 {
        let i = ((phase & !FREQ_MASK) as i32).wrapping_add(pm) >> 16;
        let p = (env << 4) + self.sin_tab[onda + (i & 1023) as usize];
        self.tl_tab.get(p as usize).copied().unwrap_or(0)
    }

    fn env(&self, s: &Slot) -> u32 {
        s.tll.wrapping_add(s.volume as u32).wrapping_add(if s.am { self.lfo_am } else { 0 })
    }

    /// El primer operador de un canal, con su realimentacion: devuelve lo
    /// que saca en esta muestra (lo calculado en la anterior).
    fn primero(&mut self, n: usize) -> i32 {
        let mut s = self.c[n].slot[0];
        let env = self.env(&s);
        let mut out = s.op1_out[0] + s.op1_out[1];
        s.op1_out[0] = s.op1_out[1];
        s.op1_out[1] = 0;
        if env < self.env_quiet {
            if s.fb == 0 {
                out = 0;
            }
            s.op1_out[1] = self.op_calc1(s.cnt, env, out.wrapping_shl(s.fb), s.wavetable);
        }
        self.c[n].slot[0] = s;
        s.op1_out[0]
    }

    fn canal(&mut self, n: usize) -> i32 {
        let uno = self.primero(n);
        // En serie, el primero modula al segundo; en paralelo, se suman.
        let (modulacion, mut salida) = if self.c[n].slot[0].con { (0, uno) } else { (uno, 0) };
        let s = self.c[n].slot[1];
        let env = self.env(&s);
        if env < self.env_quiet {
            salida += self.op_calc(s.cnt, env, modulacion, s.wavetable);
        }
        salida
    }

    /// Los canales 7, 8 y 9 haciendo de percusion.
    fn percusion(&mut self) -> i32 {
        self.percusion_por_canal().iter().sum()
    }

    /// Lo que sacan los canales 7, 8 y 9 haciendo de percusion.
    fn percusion_por_canal(&mut self) -> [i32; 3] {
        let ruido = self.noise_rng & 1 != 0;
        let mut salida = 0;
        let mut canales = [0i32; 3];
        // El bombo: el canal 7 entero.
        let uno = self.primero(6);
        let modulacion = if self.c[6].slot[0].con { 0 } else { uno };
        let s = self.c[6].slot[1];
        let env = self.env(&s);
        if env < self.env_quiet {
            salida += self.op_calc(s.cnt, env, modulacion, s.wavetable) * 2;
        }
        canales[0] = std::mem::take(&mut salida);
        // Las fases de dos operadores hacen de ruido «corto».
        let f7 = self.c[7].slot[0].cnt >> 16;
        let f8 = self.c[8].slot[1].cnt >> 16;
        let bit = |v: u32, b: u32| (v >> b) & 1 != 0;
        let res1 = (bit(f7, 2) ^ bit(f7, 7)) | bit(f7, 3);
        let res2 = bit(f8, 3) ^ bit(f8, 5);
        // El charles.
        let s = self.c[7].slot[0];
        let env = self.env(&s);
        if env < self.env_quiet {
            let mut fase: u32 = if res1 || res2 { 0x200 | (0xD0 >> 2) } else { 0xD0 };
            if ruido {
                fase = if fase & 0x200 != 0 { 0x200 | 0xD0 } else { 0xD0 >> 2 };
            }
            salida += self.op_calc(fase << 16, env, 0, s.wavetable) * 2;
        }
        // La caja.
        let s = self.c[7].slot[1];
        let env = self.env(&s);
        if env < self.env_quiet {
            let mut fase: u32 = if bit(f7, 8) { 0x200 } else { 0x100 };
            if ruido {
                fase ^= 0x100;
            }
            salida += self.op_calc(fase << 16, env, 0, s.wavetable) * 2;
        }
        canales[1] = std::mem::take(&mut salida);
        // El timbal.
        let s = self.c[8].slot[0];
        let env = self.env(&s);
        if env < self.env_quiet {
            salida += self.op_calc(s.cnt, env, 0, s.wavetable) * 2;
        }
        // El plato.
        let s = self.c[8].slot[1];
        let env = self.env(&s);
        if env < self.env_quiet {
            let fase: u32 = if res1 || res2 { 0x300 } else { 0x100 };
            salida += self.op_calc(fase << 16, env, 0, s.wavetable) * 2;
        }
        canales[2] = salida;
        canales
    }

    /// Una muestra del YMF262, por sus cuatro salidas juntadas en dos.
    fn muestra_opl3(&mut self) -> (i32, i32) {
        self.lfo_am_cnt = (self.lfo_am_cnt + 1) % (210 * 64);
        let am = lfo_am((self.lfo_am_cnt / 64) as usize);
        self.lfo_am = if self.lfo_am_depth { am } else { am >> 2 };
        self.lfo_pm_cnt = self.lfo_pm_cnt.wrapping_add(1);
        self.lfo_pm = ((self.lfo_pm_cnt >> 10) & 7) | self.lfo_pm_depth_range;
        let mut sale = [0i32; 18];
        let con_ritmo = self.rhythm & 0x20 != 0;
        let mut n = 0;
        while n < 18 {
            if con_ritmo && n == 6 {
                let p = self.percusion_por_canal();
                sale[6] += p[0];
                sale[7] += p[1];
                sale[8] += p[2];
                n = 9;
                continue;
            }
            // Los canales que hacen de segunda mitad se calculan con su
            // primera.
            if matches!(n, 3..=5 | 12..=14) {
                n += 1;
                continue;
            }
            let pareja = matches!(n, 0..=2 | 9..=11).then_some(n + 3);
            let cuatro = pareja.is_some() && self.cuatro_op[n];
            let conexion = if cuatro { (self.c[n].slot[0].con as u8) << 1 | self.c[n + 3].slot[0].con as u8 } else { 0 };
            // La primera mitad (o el canal entero de dos operadores).
            let (mut pm, mut pm2) = (0i32, 0i32);
            {
                let mut s = self.c[n].slot[0];
                let env = self.env(&s);
                let mut out = s.op1_out[0] + s.op1_out[1];
                s.op1_out[0] = s.op1_out[1];
                s.op1_out[1] = 0;
                if env < self.env_quiet {
                    if s.fb == 0 {
                        out = 0;
                    }
                    s.op1_out[1] = self.op_calc1(s.cnt, env, out.wrapping_shl(s.fb), s.wavetable);
                }
                self.c[n].slot[0] = s;
                let a_la_salida = if cuatro { conexion >= 2 } else { s.con };
                if a_la_salida {
                    sale[n] += s.op1_out[1];
                } else {
                    pm += s.op1_out[1];
                }
                let s = self.c[n].slot[1];
                let env = self.env(&s);
                if env < self.env_quiet {
                    let v = self.op_calc(s.cnt, env, pm, s.wavetable);
                    if cuatro && conexion != 1 {
                        pm2 += v;
                    } else {
                        sale[n] += v;
                    }
                }
            }
            // La segunda mitad.
            if let Some(m) = pareja {
                if cuatro {
                    let mut pm = 0i32;
                    let s = self.c[m].slot[0];
                    let env = self.env(&s);
                    if env < self.env_quiet {
                        let v = self.op_calc(s.cnt, env, pm2, s.wavetable);
                        if conexion == 3 {
                            sale[m] += v;
                        } else {
                            pm += v;
                        }
                    }
                    let s = self.c[m].slot[1];
                    let env = self.env(&s);
                    if env < self.env_quiet {
                        sale[m] += self.op_calc(s.cnt, env, pm, s.wavetable);
                    }
                } else {
                    // Un canal normal: como la primera mitad, a su salida.
                    let mut s = self.c[m].slot[0];
                    let env = self.env(&s);
                    let mut out = s.op1_out[0] + s.op1_out[1];
                    s.op1_out[0] = s.op1_out[1];
                    s.op1_out[1] = 0;
                    if env < self.env_quiet {
                        if s.fb == 0 {
                            out = 0;
                        }
                        s.op1_out[1] = self.op_calc1(s.cnt, env, out.wrapping_shl(s.fb), s.wavetable);
                    }
                    self.c[m].slot[0] = s;
                    let mut pm = 0;
                    if s.con {
                        sale[m] += s.op1_out[1];
                    } else {
                        pm = s.op1_out[1];
                    }
                    let s = self.c[m].slot[1];
                    let env = self.env(&s);
                    if env < self.env_quiet {
                        sale[m] += self.op_calc(s.cnt, env, pm, s.wavetable);
                    }
                }
            }
            n += 1;
        }
        // Las salidas A y C van a la izquierda; B y D, a la derecha.
        let (mut izq, mut der) = (0i32, 0i32);
        for (v, pan) in sale.iter().zip(self.pan.iter()) {
            izq += v * ((pan & 1) + ((pan >> 2) & 1)) as i32;
            der += v * (((pan >> 1) & 1) + ((pan >> 3) & 1)) as i32;
        }
        self.avanzar();
        (izq, der)
    }

    /// La muestra siguiente del YMF262 a la frecuencia de salida, de -1 a 1
    /// por lado.
    pub fn muestra_estereo(&mut self) -> (f64, f64) {
        if self.clase != Clase::Ymf262 {
            let m = self.muestra();
            return (m, m);
        }
        self.fase += self.por_muestra;
        let (mut izq, mut der, mut n) = (0i64, 0i64, 0);
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            let (l, r) = self.muestra_opl3();
            izq += l as i64;
            der += r as i64;
            n += 1;
        }
        if n > 0 {
            self.ultima_estereo = (izq as f64 / (n as f64 * 32768.0), der as f64 / (n as f64 * 32768.0));
        }
        self.ultima_estereo
    }

    /// Las envolventes, las fases y el ruido: un paso por muestra.
    fn avanzar(&mut self) {
        self.eg_cnt = self.eg_cnt.wrapping_add(1);
        let cnt = self.eg_cnt;
        let lfo_pm = self.lfo_pm;
        for c in self.c.iter_mut() {
            let block_fnum = c.block_fnum;
            for s in c.slot.iter_mut() {
                match s.state {
                    EG_ATT => {
                        if cnt & ((1 << s.eg_sh_ar) - 1) == 0 {
                            s.volume += (!s.volume * EG_INC[s.eg_sel_ar + ((cnt >> s.eg_sh_ar) & 7) as usize] as i32) >> 3;
                            if s.volume <= 0 {
                                s.volume = 0;
                                s.state = EG_DEC;
                            }
                        }
                    }
                    EG_DEC => {
                        if cnt & ((1 << s.eg_sh_dr) - 1) == 0 {
                            s.volume += EG_INC[s.eg_sel_dr + ((cnt >> s.eg_sh_dr) & 7) as usize] as i32;
                            if s.volume >= s.sl {
                                s.state = EG_SUS;
                            }
                        }
                    }
                    EG_SUS => {
                        // Los sonidos percusivos siguen bajando.
                        if !s.eg_type && cnt & ((1 << s.eg_sh_rr) - 1) == 0 {
                            s.volume = (s.volume + EG_INC[s.eg_sel_rr + ((cnt >> s.eg_sh_rr) & 7) as usize] as i32).min(MAX_ATT);
                        }
                    }
                    EG_REL => {
                        if cnt & ((1 << s.eg_sh_rr) - 1) == 0 {
                            s.volume += EG_INC[s.eg_sel_rr + ((cnt >> s.eg_sh_rr) & 7) as usize] as i32;
                            if s.volume >= MAX_ATT {
                                s.volume = MAX_ATT;
                                s.state = EG_OFF;
                            }
                        }
                    }
                    _ => {}
                }
                // La fase, con el vibrato.
                let desvio = if s.vib { LFO_PM_TABLE[(lfo_pm + 16 * ((block_fnum & 0x380) >> 7)) as usize] as i32 } else { 0 };
                if desvio != 0 {
                    let bf = (block_fnum as i32 + desvio) as u32;
                    let block = (bf & 0x1C00) >> 10;
                    s.cnt = s.cnt.wrapping_add((((bf & 0x3FF) * 4096) >> (7 - block)).wrapping_mul(s.mul));
                } else {
                    s.cnt = s.cnt.wrapping_add(s.incr);
                }
            }
        }
        if self.noise_rng & 1 != 0 {
            self.noise_rng ^= 0x800302;
        }
        self.noise_rng >>= 1;
    }

    fn muestra_propia(&mut self) -> i32 {
        // El tremolo (un paso cada 64 muestras) y el vibrato (cada 1024).
        self.lfo_am_cnt = (self.lfo_am_cnt + 1) % (210 * 64);
        let am = lfo_am((self.lfo_am_cnt / 64) as usize);
        self.lfo_am = if self.lfo_am_depth { am } else { am >> 2 };
        self.lfo_pm_cnt = self.lfo_pm_cnt.wrapping_add(1);
        self.lfo_pm = ((self.lfo_pm_cnt >> 10) & 7) | self.lfo_pm_depth_range;
        let mut salida = 0;
        for n in 0..6 {
            salida += self.canal(n);
        }
        if self.rhythm & 0x20 == 0 {
            for n in 6..9 {
                salida += self.canal(n);
            }
        } else {
            salida += self.percusion();
        }
        if self.clase == Clase::Y8950 {
            salida += self.delta.muestra() >> 11;
        }
        self.avanzar();
        salida
    }

    /// La muestra siguiente a la frecuencia de salida, de -1 a 1.
    pub fn muestra(&mut self) -> f64 {
        self.fase += self.por_muestra;
        let (mut suma, mut n) = (0i64, 0);
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            suma += self.muestra_propia() as i64;
            n += 1;
        }
        if n > 0 {
            self.ultima = suma as f64 / (n as f64 * 32768.0);
        }
        self.ultima
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const RELOJ: u32 = 3_579_545;

    fn tocar(o: &mut Opl, n: usize) -> Vec<i16> {
        (0..n).flat_map(|_| [crate::a_i16(o.muestra()); 2]).collect()
    }

    /// Un seno puro en el canal 1: los dos operadores en paralelo y el
    /// primero callado. La nota: fnum x 2^(bloque - 1) x 49716 / 2^19... con
    /// 580 y el bloque 4, 440 Hz.
    fn seno(o: &mut Opl) {
        for (r, v) in [(0x20u8, 0x21u8), (0x23, 0x21), (0x40, 0x3F), (0x43, 0x00), (0x60, 0xF0), (0x63, 0xF0), (0x80, 0x0F), (0x83, 0x0F), (0xC0, 0x01)] {
            o.escribir(r, v);
        }
        o.escribir(0xA0, (580u16 & 0xFF) as u8);
        o.escribir(0xB0, 0x20 | (4 << 2) | (580u16 >> 8) as u8);
    }

    #[test]
    fn las_tablas_salen_como_las_del_original() {
        let t: Vec<u32> = (0..210).map(lfo_am).collect();
        assert_eq!((t[6], t[7], t[10], t[11], t[106], t[107], t[109], t[110], t[113], t[114], t[206], t[209]), (0, 1, 1, 2, 25, 26, 26, 25, 25, 24, 1, 1));
        assert_eq!((eg_fila(15), eg_fila(16), eg_fila(19), eg_fila(67), eg_fila(68), eg_fila(75), eg_fila(76)), (112, 0, 24, 24, 32, 88, 96));
        assert_eq!((eg_desplaza(16), eg_desplaza(19), eg_desplaza(20), eg_desplaza(64), eg_desplaza(68)), (12, 12, 11, 0, 0));
        assert_eq!((KSL_TAB[0x19], KSL_TAB[0x7F]), (8, 224));
    }

    #[test]
    fn una_nota_suena_a_su_frecuencia_con_su_onda_y_se_apaga() {
        let mut o = Opl::nuevo(Clase::Ym3812, RELOJ);
        assert!(tocar(&mut o, 2000).iter().all(|v| *v == 0));
        seno(&mut o);
        let s = tocar(&mut o, 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..], 0);
        assert!((hz - 440.0).abs() < 2.0, "{hz} Hz");
        // Un operador a tope: 4084 de 32768.
        let pico = s[4000..].iter().map(|v| v.abs()).max().unwrap();
        assert!((3950..=4150).contains(&pico), "pico {pico}");
        // Con el medio seno (onda 1, solo en el YM3812 y con su permiso) la
        // mitad de abajo desaparece.
        o.escribir(0x01, 0x20);
        o.escribir(0xE3, 0x01);
        let s = tocar(&mut o, 8000);
        assert!(s[4000..].iter().all(|v| *v >= -20) && s.iter().any(|v| *v > 3500), "{:?} {:?}", s.iter().min(), s.iter().max());
        // En el YM3526 no hay mas onda que el seno.
        let mut viejo = Opl::nuevo(Clase::Ym3526, RELOJ);
        seno(&mut viejo);
        viejo.escribir(0x01, 0x20);
        viejo.escribir(0xE3, 0x01);
        assert!(tocar(&mut viejo, 8000)[4000..].iter().any(|v| *v < -3500));
        // Al soltar, se apaga.
        o.escribir(0xB0, (4 << 2) | 2);
        assert!(tocar(&mut o, 8000)[8000..].iter().all(|v| v.abs() < 3));
    }

    #[test]
    fn el_ymf262_tiene_estereo_mas_ondas_y_voces_de_cuatro_operadores() {
        // 14,32 MHz entre 288: el mismo ritmo que el YM3812.
        let reloj = 14_318_180;
        let tocar2 = |o: &mut Opl, n: usize| -> Vec<i16> {
            (0..n)
                .flat_map(|_| {
                    let (l, r) = o.muestra_estereo();
                    [crate::a_i16(l), crate::a_i16(r)]
                })
                .collect()
        };
        let mut o = Opl::nuevo(Clase::Ymf262, reloj);
        assert!(tocar2(&mut o, 2000).iter().all(|v| *v == 0));
        // En su modo propio, el canal 1 solo por la izquierda.
        o.escribir_en(1, 0x05, 0x01);
        seno(&mut o);
        o.escribir(0xC0, 0x11);
        let s = tocar2(&mut o, 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..], 0);
        assert!((hz - 440.0).abs() < 2.0, "{hz} Hz");
        assert!(s.chunks_exact(2).all(|p| p[1] == 0) && s.iter().step_by(2).any(|v| *v > 3500));
        // La onda cuadrada (la 6, que el YM3812 no tiene).
        o.escribir(0xE3, 0x06);
        let s = tocar2(&mut o, 8000);
        let altos = s[4000..].iter().step_by(2).filter(|v| v.abs() > 3900).count();
        assert!(altos > 1900, "{altos}");
        // El segundo banco: el canal 10, solo por la derecha.
        let mut o = Opl::nuevo(Clase::Ymf262, reloj);
        o.escribir_en(1, 0x05, 0x01);
        for (r, v) in [(0x20u8, 0x21u8), (0x23, 0x21), (0x40, 0x3F), (0x43, 0x00), (0x60, 0xF0), (0x63, 0xF0), (0x80, 0x0F), (0x83, 0x0F), (0xC0, 0x21), (0xA0, 0x44), (0xB0, 0x32)] {
            o.escribir_en(1, r, v);
        }
        let s = tocar2(&mut o, 22050);
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..], 1);
        assert!((hz - 440.0).abs() < 2.0, "{hz} Hz");
        assert!(s.chunks_exact(2).all(|p| p[0] == 0));
        // Cuatro operadores en los canales 1 y 4, todos en paralelo a pares
        // (conexion 3): suenan el primero, el tercero y el cuarto. Con la
        // tecla del canal 1 basta; la del 4 no hace nada.
        let mut o = Opl::nuevo(Clase::Ymf262, reloj);
        o.escribir_en(1, 0x05, 0x01);
        o.escribir_en(1, 0x04, 0x01);
        for r in [0x20u8, 0x23, 0x28, 0x2B] {
            o.escribir(r, 0x21);
            o.escribir(r + 0x20, 0x00);
            o.escribir(r + 0x40, 0xF0);
            o.escribir(r + 0x60, 0x0F);
        }
        // El segundo operador modula al tercero: se calla para que queden
        // tres senos limpios.
        o.escribir(0x43, 0x3F);
        o.escribir(0xC0, 0x31);
        o.escribir(0xC3, 0x31);
        o.escribir(0xB3, 0x32);
        assert!(tocar2(&mut o, 4000).iter().all(|v| *v == 0));
        o.escribir(0xA0, 0x44);
        o.escribir(0xB0, 0x32);
        let s = tocar2(&mut o, 22050);
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..], 0);
        assert!((hz - 440.0).abs() < 2.0, "{hz} Hz");
        // Tres operadores a tope sumados: el triple que uno.
        let pico = s[4000..].iter().map(|v| v.abs()).max().unwrap();
        assert!((11500..=12600).contains(&pico), "pico {pico}");
    }

    #[test]
    fn la_modulacion_y_la_percusion() {
        // En serie, el primer operador modula al segundo: mas armonicos.
        let vueltas = |s: &[i16]| {
            let izq: Vec<i32> = s.iter().step_by(2).map(|v| *v as i32).collect();
            izq.windows(3).filter(|w| (w[1] - w[0]).signum() * (w[2] - w[1]).signum() < 0).count()
        };
        let mut o = Opl::nuevo(Clase::Ym3812, RELOJ);
        seno(&mut o);
        let limpio = vueltas(&tocar(&mut o, 22050));
        o.escribir(0xC0, 0x00);
        o.escribir(0x40, 0x08);
        o.escribir(0x20, 0x23);
        let modulado = vueltas(&tocar(&mut o, 22050));
        assert!(modulado > limpio * 2, "{modulado} y {limpio}");
        // El bombo y la caja.
        let mut o = Opl::nuevo(Clase::Ym3812, RELOJ);
        for r in [0x30u8, 0x33, 0x31, 0x34] {
            o.escribir(r, 0x01);
            o.escribir(r + 0x20, 0x00);
            o.escribir(r + 0x40, 0xF6);
            o.escribir(r + 0x60, 0x08);
        }
        o.escribir(0xA6, 0x80);
        o.escribir(0xB6, 0x09);
        o.escribir(0xA7, 0x80);
        o.escribir(0xB7, 0x09);
        o.escribir(0xBD, 0x20);
        o.escribir(0xBD, 0x38);
        let s = tocar(&mut o, 44100);
        assert!(s[..8000].iter().any(|v| v.abs() > 1000), "{}", s.iter().map(|v| v.abs()).max().unwrap());
        assert!(s[70000..].iter().all(|v| v.abs() < 40));
    }
}
