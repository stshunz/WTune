//! El YM2413 (OPLL): el FM barato de Yamaha. Es el de la Master System
//! japonesa y su modulo de FM, el MSX-MUSIC de los MSX (y por eso el de
//! muchos `.kss`) y varias placas arcade. Nueve canales de dos operadores
//! (o seis mas cinco de percusion), con quince instrumentos grabados en el
//! chip y uno que se programa.
//!
//! Es una traduccion a Rust, cuenta por cuenta, de emu2413 de Mitsutaka
//! Okazaki (Copyright (C) 2001-2019 Mitsutaka Okazaki, licencia MIT), tal
//! como lo llevan libvgm y ZXTune, con sus tablas y con los instrumentos
//! del chip que trae.
//!
//! El chip saca una muestra cada 72 ciclos de su reloj (49716 Hz con el de
//! 3,58 MHz).

use crate::HZ;

const EG_MUTE: u32 = 127;
const EG_MAX: u32 = EG_MUTE - 4;
const DAMPER_RATE: u32 = 12;

#[rustfmt::skip]
const EXP_TABLE: [u16; 256] = [
    0,3,6,8,11,14,17,20,22,25,28,31,34,37,40,42,
    45,48,51,54,57,60,63,66,69,72,75,78,81,84,87,90,
    93,96,99,102,105,108,111,114,117,120,123,126,130,133,136,139,
    142,145,148,152,155,158,161,164,168,171,174,177,181,184,187,190,
    194,197,200,204,207,210,214,217,220,224,227,231,234,237,241,244,
    248,251,255,258,262,265,268,272,276,279,283,286,290,293,297,300,
    304,308,311,315,318,322,326,329,333,337,340,344,348,352,355,359,
    363,367,370,374,378,382,385,389,393,397,401,405,409,412,416,420,
    424,428,432,436,440,444,448,452,456,460,464,468,472,476,480,484,
    488,492,496,501,505,509,513,517,521,526,530,534,538,542,547,551,
    555,560,564,568,572,577,581,585,590,594,599,603,607,612,616,621,
    625,630,634,639,643,648,652,657,661,666,670,675,680,684,689,693,
    698,703,708,712,717,722,726,731,736,741,745,750,755,760,765,770,
    774,779,784,789,794,799,804,809,814,819,824,829,834,839,844,849,
    854,859,864,869,874,880,885,890,895,900,906,911,916,921,927,932,
    937,942,948,953,959,964,969,975,980,986,991,996,1002,1007,1013,1018,
];

/// El primer cuarto del seno, en logaritmo; el resto se saca de este.
#[rustfmt::skip]
const CUARTO_DE_SENO: [u16; 256] = [
    2137,1731,1543,1419,1326,1252,1190,1137,1091,1050,1013,979,949,920,894,869,
    846,825,804,785,767,749,732,717,701,687,672,659,646,633,621,609,
    598,587,576,566,556,546,536,527,518,509,501,492,484,476,468,461,
    453,446,439,432,425,418,411,405,399,392,386,380,375,369,363,358,
    352,347,341,336,331,326,321,316,311,307,302,297,293,289,284,280,
    276,271,267,263,259,255,251,248,244,240,236,233,229,226,222,219,
    215,212,209,205,202,199,196,193,190,187,184,181,178,175,172,169,
    167,164,161,159,156,153,151,148,146,143,141,138,136,134,131,129,
    127,125,122,120,118,116,114,112,110,108,106,104,102,100,98,96,
    94,92,91,89,87,85,83,82,80,78,77,75,74,72,70,69,
    67,66,64,63,62,60,59,57,56,55,53,52,51,49,48,47,
    46,45,43,42,41,40,39,38,37,36,35,34,33,32,31,30,
    29,28,27,26,25,24,23,23,22,21,20,20,19,18,17,17,
    16,15,15,14,13,13,12,12,11,10,10,9,9,8,8,7,
    7,7,6,6,5,5,5,4,4,4,3,3,3,2,2,2,
    2,1,1,1,1,1,1,1,0,0,0,0,0,0,0,0,
];

/// Los instrumentos del chip: el 0 es el programable, del 1 al 15 los
/// fijos y los tres ultimos los de la percusion. Ocho bytes cada uno, con
/// la misma forma que los registros 0 a 7.
#[rustfmt::skip]
const INSTRUMENTOS: [u8; 19 * 8] = [
    0x00,0x00,0x00,0x00,0x00,0x00,0x00,0x00,
    0x71,0x61,0x1e,0x17,0xd0,0x78,0x00,0x17,
    0x13,0x41,0x1a,0x0d,0xd8,0xf7,0x23,0x13,
    0x13,0x01,0x99,0x00,0xf2,0xd4,0x21,0x23,
    0x11,0x61,0x0e,0x07,0x8d,0x64,0x70,0x27,
    0x32,0x21,0x1e,0x06,0xe1,0x76,0x01,0x28,
    0x31,0x22,0x16,0x05,0xe0,0x71,0x00,0x18,
    0x21,0x61,0x1d,0x07,0x82,0x81,0x11,0x07,
    0x33,0x21,0x2d,0x13,0xb0,0x70,0x00,0x07,
    0x61,0x61,0x1b,0x06,0x64,0x65,0x10,0x17,
    0x41,0x61,0x0b,0x18,0x85,0xf0,0x81,0x07,
    0x33,0x01,0x83,0x11,0xea,0xef,0x10,0x04,
    0x17,0xc1,0x24,0x07,0xf8,0xf8,0x22,0x12,
    0x61,0x50,0x0c,0x05,0xd2,0xf5,0x40,0x42,
    0x01,0x01,0x55,0x03,0xe4,0x90,0x03,0x02,
    0x41,0x41,0x89,0x03,0xf1,0xe4,0xc0,0x13,
    0x01,0x01,0x18,0x0f,0xdf,0xf8,0x6a,0x6d,
    0x01,0x01,0x00,0x00,0xc8,0xd8,0xa7,0x68,
    0x05,0x01,0x00,0x00,0xf8,0xaa,0x59,0x55,
];

const PM_TABLE: [[i8; 8]; 8] = [
    [0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 1, 0, 0, 0, -1, 0],
    [0, 1, 2, 1, 0, -1, -2, -1],
    [0, 1, 3, 1, 0, -1, -3, -1],
    [0, 2, 4, 2, 0, -2, -4, -2],
    [0, 2, 5, 2, 0, -2, -5, -2],
    [0, 3, 6, 3, 0, -3, -6, -3],
    [0, 3, 7, 3, 0, -3, -7, -3],
];

/// El tremolo: un triangulo de 210 pasos que sube hasta 13.
fn am_table(i: usize) -> u8 {
    match i {
        0..=103 => (i / 8) as u8,
        104..=106 => 13,
        107..=209 => 12 - ((i - 107) / 8) as u8,
        _ => 0,
    }
}

const EG_STEP_TABLES: [[u8; 8]; 4] = [[0, 1, 0, 1, 0, 1, 0, 1], [0, 1, 0, 1, 1, 1, 0, 1], [0, 1, 1, 1, 0, 1, 1, 1], [0, 1, 1, 1, 1, 1, 1, 1]];
const ML_TABLE: [u32; 16] = [1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 20, 24, 24, 30, 30];
/// En decibelios por dos.
const KL_TABLE: [f64; 16] = [0.0, 18.0, 24.0, 27.75, 30.0, 32.25, 33.75, 35.25, 36.0, 37.5, 38.25, 39.0, 39.75, 40.5, 41.25, 42.0];

#[derive(Clone, Copy, Default)]
struct Parche {
    tl: u32,
    fb: u32,
    eg: u32,
    ml: u32,
    ar: u32,
    dr: u32,
    sl: u32,
    rr: u32,
    kr: u32,
    kl: u32,
    am: u32,
    pm: u32,
    ws: u32,
}

fn parches_de(d: &[u8]) -> [Parche; 2] {
    let mut p = [Parche::default(); 2];
    for i in 0..2 {
        p[i].am = ((d[i] >> 7) & 1) as u32;
        p[i].pm = ((d[i] >> 6) & 1) as u32;
        p[i].eg = ((d[i] >> 5) & 1) as u32;
        p[i].kr = ((d[i] >> 4) & 1) as u32;
        p[i].ml = (d[i] & 15) as u32;
        p[i].kl = ((d[2 + i] >> 6) & 3) as u32;
        p[i].ar = ((d[4 + i] >> 4) & 15) as u32;
        p[i].dr = (d[4 + i] & 15) as u32;
        p[i].sl = ((d[6 + i] >> 4) & 15) as u32;
        p[i].rr = (d[6 + i] & 15) as u32;
    }
    p[0].tl = (d[2] & 63) as u32;
    p[0].fb = (d[3] & 7) as u32;
    p[0].ws = ((d[3] >> 3) & 1) as u32;
    p[1].ws = ((d[3] >> 4) & 1) as u32;
    p
}

#[derive(Clone, Copy, PartialEq)]
enum Eg {
    Attack,
    Decay,
    Sustain,
    Release,
    Damp,
}

const UPDATE_WS: u8 = 1;
const UPDATE_TLL: u8 = 2;
const UPDATE_RKS: u8 = 4;
const UPDATE_EG: u8 = 8;
const UPDATE_ALL: u8 = 255;

/// El parche vacio, para los operadores recien encendidos.
const NULO: usize = 38;

#[derive(Clone, Copy)]
struct Slot {
    /// Bit 0: portador; bit 1: operador suelto (percusion).
    tipo: u8,
    ws: u32,
    output: [i32; 2],
    pg_phase: u32,
    pg_out: u32,
    pg_keep: bool,
    blk_fnum: u32,
    fnum: u32,
    blk: u32,
    eg_state: Eg,
    volume: u32,
    key_flag: bool,
    sus_flag: bool,
    tll: u32,
    rks: u32,
    eg_rate_h: u32,
    eg_rate_l: u32,
    eg_shift: u32,
    eg_out: u32,
    update_requests: u8,
    patch: usize,
}

const SLOT_BD1: usize = 12;
const SLOT_HH: usize = 14;
const SLOT_SD: usize = 15;
const SLOT_TOM: usize = 16;
const SLOT_CYM: usize = 17;

pub struct Ym2413 {
    reg: [u8; 0x40],
    test_flag: u8,
    rhythm_mode: bool,
    slot_key_status: u32,
    eg_counter: u32,
    pm_phase: u32,
    am_phase: u32,
    lfo_am: u8,
    noise: u32,
    short_noise: bool,
    patch_number: [usize; 9],
    slot: [Slot; 18],
    patch: [Parche; 39],
    seno: Vec<u16>,
    medio_seno: Vec<u16>,
    por_muestra: f64,
    fase: f64,
    ultima: f64,
}

/// La atenuacion por nota y volumen («key scale level»).
fn tll(blk_fnum: u32, tl: u32, kl: u32) -> u32 {
    let (block, fnum) = ((blk_fnum >> 9) & 7, (blk_fnum >> 5) & 15);
    if kl == 0 {
        return tl << 1;
    }
    let tmp = (KL_TABLE[fnum as usize] - 6.0 * (7 - block) as f64) as i32;
    if tmp <= 0 {
        tl << 1
    } else {
        ((tmp >> (3 - kl)) as f64 / 0.375) as u32 + (tl << 1)
    }
}

impl Ym2413 {
    /// `reloj`: 3579545 Hz en una Master System o un MSX.
    pub fn nuevo(reloj: u32) -> Ym2413 {
        let mut seno = vec![0u16; 1024];
        seno[..256].copy_from_slice(&CUARTO_DE_SENO);
        for x in 0..256 {
            seno[256 + x] = seno[255 - x];
        }
        for x in 0..512 {
            seno[512 + x] = 0x8000 | seno[x];
        }
        let mut medio_seno = seno.clone();
        for v in medio_seno[512..].iter_mut() {
            *v = 0xFFF;
        }
        let mut patch = [Parche::default(); 39];
        for j in 0..19 {
            let p = parches_de(&INSTRUMENTOS[j * 8..j * 8 + 8]);
            patch[j * 2] = p[0];
            patch[j * 2 + 1] = p[1];
        }
        let mut slot = [Slot {
            tipo: 0,
            ws: 0,
            output: [0; 2],
            pg_phase: 0,
            pg_out: 0,
            pg_keep: false,
            blk_fnum: 0,
            fnum: 0,
            blk: 0,
            eg_state: Eg::Release,
            volume: 0,
            key_flag: false,
            sus_flag: false,
            tll: 0,
            rks: 0,
            eg_rate_h: 0,
            eg_rate_l: 0,
            eg_shift: 0,
            eg_out: EG_MUTE,
            update_requests: 0,
            patch: NULO,
        }; 18];
        for (i, s) in slot.iter_mut().enumerate() {
            s.tipo = (i % 2) as u8;
        }
        let mut y = Ym2413 {
            reg: [0; 0x40],
            test_flag: 0,
            rhythm_mode: false,
            slot_key_status: 0,
            eg_counter: 0,
            pm_phase: 0,
            am_phase: 0,
            lfo_am: 0,
            noise: 1,
            short_noise: false,
            patch_number: [0; 9],
            slot,
            patch,
            seno,
            medio_seno,
            por_muestra: (reloj as f64 / 72.0) / HZ as f64,
            fase: 0.0,
            ultima: 0.0,
        };
        for ch in 0..9 {
            y.set_patch(ch, 0);
        }
        for r in 0..0x40u8 {
            y.escribir(r, 0);
        }
        y
    }

    fn pedir(&mut self, slot: usize, que: u8) {
        self.slot[slot].update_requests |= que;
    }

    fn set_patch(&mut self, ch: usize, num: usize) {
        self.patch_number[ch] = num;
        self.slot[ch * 2].patch = num * 2;
        self.slot[ch * 2 + 1].patch = num * 2 + 1;
        self.pedir(ch * 2, UPDATE_ALL);
        self.pedir(ch * 2 + 1, UPDATE_ALL);
    }

    fn parameter_rate(&self, s: &Slot) -> u32 {
        if s.tipo & 1 == 0 && !s.key_flag {
            return 0;
        }
        let p = &self.patch[s.patch];
        match s.eg_state {
            Eg::Attack => p.ar,
            Eg::Decay => p.dr,
            Eg::Sustain => {
                if p.eg != 0 {
                    0
                } else {
                    p.rr
                }
            }
            Eg::Release => {
                if s.sus_flag {
                    5
                } else if p.eg != 0 {
                    p.rr
                } else {
                    7
                }
            }
            Eg::Damp => DAMPER_RATE,
        }
    }

    fn commit(&mut self, i: usize) {
        let mut s = self.slot[i];
        let p = self.patch[s.patch];
        if s.update_requests & UPDATE_WS != 0 {
            s.ws = p.ws;
        }
        if s.update_requests & UPDATE_TLL != 0 {
            s.tll = tll(s.blk_fnum, if s.tipo & 1 == 0 { p.tl } else { s.volume }, p.kl);
        }
        if s.update_requests & UPDATE_RKS != 0 {
            // Con KR, la nota entera; sin el, la octava entre dos.
            let (block, fnum8) = ((s.blk_fnum >> 9) & 7, (s.blk_fnum >> 8) & 1);
            s.rks = if p.kr != 0 { (block << 1) + fnum8 } else { block >> 1 };
        }
        if s.update_requests & (UPDATE_RKS | UPDATE_EG) != 0 {
            let p_rate = self.parameter_rate(&s);
            if p_rate == 0 {
                s.eg_shift = 0;
                s.eg_rate_h = 0;
                s.eg_rate_l = 0;
                // Como el original: las peticiones se quedan sin borrar.
                self.slot[i] = s;
                return;
            }
            s.eg_rate_h = (p_rate + (s.rks >> 2)).min(15);
            s.eg_rate_l = s.rks & 3;
            s.eg_shift = if s.eg_state == Eg::Attack {
                if 0 < s.eg_rate_h && s.eg_rate_h < 12 {
                    13 - s.eg_rate_h
                } else {
                    0
                }
            } else if s.eg_rate_h < 13 {
                13 - s.eg_rate_h
            } else {
                0
            };
        }
        s.update_requests = 0;
        self.slot[i] = s;
    }

    fn update_key_status(&mut self) {
        let r14 = self.reg[0x0E];
        let mut nuevo = 0u32;
        for ch in 0..9 {
            if self.reg[0x20 + ch] & 0x10 != 0 {
                nuevo |= 3 << (ch * 2);
            }
        }
        if r14 & 0x20 != 0 {
            if r14 & 0x10 != 0 {
                nuevo |= 3 << SLOT_BD1;
            }
            if r14 & 0x01 != 0 {
                nuevo |= 1 << SLOT_HH;
            }
            if r14 & 0x08 != 0 {
                nuevo |= 1 << SLOT_SD;
            }
            if r14 & 0x04 != 0 {
                nuevo |= 1 << SLOT_TOM;
            }
            if r14 & 0x02 != 0 {
                nuevo |= 1 << SLOT_CYM;
            }
        }
        let cambiados = self.slot_key_status ^ nuevo;
        for i in 0..18 {
            if (cambiados >> i) & 1 == 0 {
                continue;
            }
            let s = &mut self.slot[i];
            if (nuevo >> i) & 1 != 0 {
                s.key_flag = true;
                s.eg_state = Eg::Damp;
                s.update_requests |= UPDATE_EG;
            } else {
                s.key_flag = false;
                if s.tipo & 1 != 0 {
                    s.eg_state = Eg::Release;
                    s.update_requests |= UPDATE_EG;
                }
            }
        }
        self.slot_key_status = nuevo;
    }

    fn update_rhythm_mode(&mut self) {
        let nuevo = self.reg[0x0E] & 0x20 != 0;
        if self.rhythm_mode != nuevo {
            if nuevo {
                self.slot[SLOT_HH].tipo = 3;
                self.slot[SLOT_HH].pg_keep = true;
                self.slot[SLOT_SD].tipo = 3;
                self.slot[SLOT_TOM].tipo = 3;
                self.slot[SLOT_CYM].tipo = 3;
                self.slot[SLOT_CYM].pg_keep = true;
                self.set_patch(6, 16);
                self.set_patch(7, 17);
                self.set_patch(8, 18);
                self.slot[SLOT_HH].volume = (((self.reg[0x37] >> 4) & 15) as u32) << 2;
                self.pedir(SLOT_HH, UPDATE_TLL);
                self.slot[SLOT_TOM].volume = (((self.reg[0x38] >> 4) & 15) as u32) << 2;
                self.pedir(SLOT_TOM, UPDATE_TLL);
            } else {
                self.slot[SLOT_HH].tipo = 0;
                self.slot[SLOT_HH].pg_keep = false;
                self.slot[SLOT_SD].tipo = 1;
                self.slot[SLOT_TOM].tipo = 0;
                self.slot[SLOT_CYM].tipo = 1;
                self.slot[SLOT_CYM].pg_keep = false;
                self.set_patch(6, (self.reg[0x36] >> 4) as usize);
                self.set_patch(7, (self.reg[0x37] >> 4) as usize);
                self.set_patch(8, (self.reg[0x38] >> 4) as usize);
            }
        }
        self.rhythm_mode = nuevo;
    }

    pub fn escribir(&mut self, reg: u8, data: u8) {
        let mut reg = reg as usize;
        if reg >= 0x40 {
            return;
        }
        if (0x19..=0x1F).contains(&reg) || (0x29..=0x2F).contains(&reg) || (0x39..=0x3F).contains(&reg) {
            reg -= 9;
        }
        self.reg[reg] = data;
        match reg {
            // El instrumento programable: los registros 0 a 7.
            0x00..=0x07 => {
                let p = parches_de(&self.reg[0..8]);
                self.patch[0] = p[0];
                self.patch[1] = p[1];
                let (a_mod, a_car) = match reg {
                    0x00 => (UPDATE_RKS | UPDATE_EG, 0),
                    0x01 => (0, UPDATE_RKS | UPDATE_EG),
                    0x02 => (UPDATE_TLL, 0),
                    0x03 => (UPDATE_WS, UPDATE_WS | UPDATE_TLL),
                    0x04 | 0x06 => (UPDATE_EG, 0),
                    _ => (0, UPDATE_EG),
                };
                for ch in 0..9 {
                    if self.patch_number[ch] == 0 {
                        self.pedir(ch * 2, a_mod);
                        self.pedir(ch * 2 + 1, a_car);
                    }
                }
            }
            0x0E => {
                self.update_rhythm_mode();
                self.update_key_status();
            }
            0x0F => self.test_flag = data,
            0x10..=0x18 | 0x20..=0x28 => {
                let ch = reg & 0x0F;
                let fnum = self.reg[0x10 + ch] as u32 + (((self.reg[0x20 + ch] & 1) as u32) << 8);
                for i in [ch * 2, ch * 2 + 1] {
                    let s = &mut self.slot[i];
                    s.fnum = fnum;
                    s.blk_fnum = (s.blk_fnum & 0xE00) | (fnum & 0x1FF);
                    s.update_requests |= UPDATE_EG | UPDATE_RKS | UPDATE_TLL;
                }
                if reg >= 0x20 {
                    let blk = ((data >> 1) & 7) as u32;
                    for i in [ch * 2, ch * 2 + 1] {
                        let s = &mut self.slot[i];
                        s.blk = blk;
                        s.blk_fnum = (blk << 9) | (s.blk_fnum & 0x1FF);
                    }
                    let sus = data & 0x20 != 0;
                    self.slot[ch * 2 + 1].sus_flag = sus;
                    self.pedir(ch * 2 + 1, UPDATE_EG);
                    if self.slot[ch * 2].tipo & 1 != 0 {
                        self.slot[ch * 2].sus_flag = sus;
                        self.pedir(ch * 2, UPDATE_EG);
                    }
                    self.update_key_status();
                }
            }
            0x30..=0x38 => {
                let ch = reg - 0x30;
                if self.reg[0x0E] & 0x20 != 0 && reg >= 0x36 {
                    if reg >= 0x37 {
                        self.slot[ch * 2].volume = (((data >> 4) & 15) as u32) << 2;
                        self.pedir(ch * 2, UPDATE_TLL);
                    }
                } else {
                    self.set_patch(ch, ((data >> 4) & 15) as usize);
                }
                self.slot[ch * 2 + 1].volume = ((data & 15) as u32) << 2;
                self.pedir(ch * 2 + 1, UPDATE_TLL);
            }
            _ => {}
        }
    }

    fn attack_step(s: &Slot, counter: u32) -> u32 {
        let fila = &EG_STEP_TABLES[s.eg_rate_l as usize];
        match s.eg_rate_h {
            12 => 4 - fila[((counter & 0xC) >> 1) as usize] as u32,
            13 => 3 - fila[((counter & 0xC) >> 1) as usize] as u32,
            14 => 2 - fila[((counter & 0xC) >> 1) as usize] as u32,
            0 | 15 => 0,
            _ => {
                if fila[((counter >> s.eg_shift) & 7) as usize] != 0 {
                    4
                } else {
                    0
                }
            }
        }
    }

    fn decay_step(s: &Slot, counter: u32) -> u32 {
        let fila = &EG_STEP_TABLES[s.eg_rate_l as usize];
        match s.eg_rate_h {
            0 => 0,
            13 => fila[(((counter & 0xC) >> 1) | (counter & 1)) as usize] as u32,
            14 => fila[((counter & 0xC) >> 1) as usize] as u32 + 1,
            15 => 2,
            _ => fila[((counter >> s.eg_shift) & 7) as usize] as u32,
        }
    }

    fn envolvente(&mut self, i: usize, pareja: Option<usize>) {
        let cnt = self.eg_counter & 0xFFFF;
        let mut s = self.slot[i];
        let p = self.patch[s.patch];
        let mascara = (1u32 << s.eg_shift) - 1;
        if s.eg_state == Eg::Attack {
            if 0 < s.eg_out && 0 < s.eg_rate_h && cnt & mascara & !3 == 0 {
                let paso = Self::attack_step(&s, cnt);
                if paso > 0 {
                    s.eg_out = (s.eg_out as i32 - (s.eg_out >> paso) as i32 - 1).max(0) as u32;
                }
            }
        } else if s.eg_rate_h > 0 && cnt & mascara == 0 {
            s.eg_out = (s.eg_out + Self::decay_step(&s, cnt)).min(EG_MUTE);
        }
        match s.eg_state {
            Eg::Damp => {
                if s.eg_out >= EG_MAX && cnt & mascara == 0 {
                    // Arranca la envolvente de la nota nueva.
                    if (p.ar + (s.rks >> 2)).min(15) == 15 {
                        s.eg_state = Eg::Decay;
                        s.eg_out = 0;
                    } else {
                        s.eg_state = Eg::Attack;
                    }
                    s.update_requests |= UPDATE_EG;
                    if s.tipo & 1 != 0 {
                        if !s.pg_keep {
                            s.pg_phase = 0;
                        }
                        if let Some(b) = pareja {
                            if !self.slot[b].pg_keep {
                                self.slot[b].pg_phase = 0;
                            }
                        }
                    }
                }
            }
            Eg::Attack => {
                if s.eg_out == 0 {
                    s.eg_state = Eg::Decay;
                    s.update_requests |= UPDATE_EG;
                }
            }
            Eg::Decay => {
                if s.eg_out >> 3 == p.sl {
                    s.eg_state = Eg::Sustain;
                    s.update_requests |= UPDATE_EG;
                }
            }
            _ => {}
        }
        if self.test_flag & 1 != 0 {
            s.eg_out = 0;
        }
        self.slot[i] = s;
    }

    fn update_slots(&mut self) {
        self.eg_counter = self.eg_counter.wrapping_add(1);
        for i in 0..18 {
            let pareja = match self.slot[i].tipo {
                0 => Some(i + 1),
                1 => Some(i - 1),
                _ => None,
            };
            if self.slot[i].update_requests != 0 {
                self.commit(i);
            }
            self.envolvente(i, pareja);
            // La fase, con su vibrato.
            let s = &mut self.slot[i];
            let p = &self.patch[s.patch];
            let pm = if p.pm != 0 { PM_TABLE[((s.fnum >> 6) & 7) as usize][((self.pm_phase >> 10) & 7) as usize] as i32 } else { 0 };
            if self.test_flag & 4 != 0 {
                s.pg_phase = 0;
            }
            let inc = ((((s.fnum & 0x1FF) as i32 * 2 + pm) as u32).wrapping_mul(ML_TABLE[p.ml as usize]) << s.blk) >> 2;
            s.pg_phase = s.pg_phase.wrapping_add(inc) & ((1 << 19) - 1);
            s.pg_out = s.pg_phase >> 9;
        }
    }

    fn onda(&self, s: &Slot, fase: u32) -> u16 {
        let t = if s.ws != 0 { &self.medio_seno } else { &self.seno };
        t[(fase & 1023) as usize]
    }

    fn a_lineal(h: u16, s: &Slot, am: u32) -> i32 {
        if s.eg_out > EG_MAX {
            return 0;
        }
        let att = ((s.eg_out + s.tll + am).min(EG_MUTE) << 4) as u16;
        let i = h.wrapping_add(att);
        let t = (EXP_TABLE[((i & 0xFF) ^ 0xFF) as usize] + 1024) as i16;
        let res = t >> ((i & 0x7F00) >> 8).min(15);
        ((if i & 0x8000 != 0 { !res } else { res }) as i32) << 1
    }

    fn car(&mut self, ch: usize, fm: i32) -> i32 {
        let s = self.slot[ch * 2 + 1];
        let am = if self.patch[s.patch].am != 0 { self.lfo_am as u32 } else { 0 };
        let v = Self::a_lineal(self.onda(&s, (s.pg_out as i32 + 2 * (fm >> 1)) as u32), &s, am);
        let s = &mut self.slot[ch * 2 + 1];
        s.output[1] = s.output[0];
        s.output[0] = v;
        v
    }

    fn modu(&mut self, ch: usize) -> i32 {
        let s = self.slot[ch * 2];
        let p = self.patch[s.patch];
        let fm = if p.fb > 0 { (s.output[1] + s.output[0]) >> (9 - p.fb) } else { 0 };
        let am = if p.am != 0 { self.lfo_am as u32 } else { 0 };
        let v = Self::a_lineal(self.onda(&s, (s.pg_out as i32 + fm) as u32), &s, am);
        let s = &mut self.slot[ch * 2];
        s.output[1] = s.output[0];
        s.output[0] = v;
        v
    }

    fn mover_ruido(&mut self, veces: u32) {
        for _ in 0..veces {
            if self.noise & 1 != 0 {
                self.noise ^= 0x800200;
            }
            self.noise >>= 1;
        }
    }

    /// Una muestra al ritmo del chip: la suma de los canales.
    fn muestra_propia(&mut self) -> i32 {
        // El tremolo y el vibrato.
        if self.test_flag & 2 != 0 {
            self.pm_phase = 0;
            self.am_phase = 0;
        } else {
            self.pm_phase = self.pm_phase.wrapping_add(if self.test_flag & 8 != 0 { 1024 } else { 1 });
            self.am_phase = self.am_phase.wrapping_add(if self.test_flag & 8 != 0 { 64 } else { 1 });
        }
        self.lfo_am = am_table((self.am_phase >> 6) as usize % 210);
        // El ruido corto de los platos, de las fases de dos operadores.
        let (hh, cym) = (self.slot[SLOT_HH].pg_out, self.slot[SLOT_CYM].pg_out);
        let bit = |v: u32, b: u32| (v >> b) & 1;
        self.short_noise = ((bit(hh, 2) ^ bit(hh, 7)) | (bit(hh, 3) ^ bit(cym, 5)) | (bit(cym, 3) ^ bit(cym, 5))) != 0;
        self.update_slots();
        let mut suma = 0i32;
        let melodia = |v: i32| (-v) >> 1;
        for ch in 0..6 {
            let m = self.modu(ch);
            suma += melodia(self.car(ch, m));
        }
        let m = self.modu(6);
        let v = self.car(6, m);
        suma += if self.rhythm_mode { v } else { melodia(v) };
        self.mover_ruido(14);
        if !self.rhythm_mode {
            let m = self.modu(7);
            suma += melodia(self.car(7, m));
        } else {
            let ruido = self.noise & 1 != 0;
            // El charles.
            let s = self.slot[SLOT_HH];
            let fase = match (self.short_noise, ruido) {
                (true, true) => 0x2D0,
                (true, false) => 0x234,
                (false, true) => 0x34,
                (false, false) => 0xD0,
            };
            suma += Self::a_lineal(self.onda(&s, fase), &s, 0);
            // La caja.
            let s = self.slot[SLOT_SD];
            let fase = match (bit(s.pg_out, 8) != 0, ruido) {
                (true, true) => 0x300,
                (true, false) => 0x200,
                (false, true) => 0x0,
                (false, false) => 0x100,
            };
            suma += Self::a_lineal(self.onda(&s, fase), &s, 0);
        }
        self.mover_ruido(2);
        if !self.rhythm_mode {
            let m = self.modu(8);
            suma += melodia(self.car(8, m));
        } else {
            // El timbal y el plato.
            let s = self.slot[SLOT_TOM];
            suma += Self::a_lineal(self.onda(&s, s.pg_out), &s, 0);
            let s = self.slot[SLOT_CYM];
            suma += Self::a_lineal(self.onda(&s, if self.short_noise { 0x300 } else { 0x100 }), &s, 0);
        }
        self.mover_ruido(2);
        suma
    }

    /// Si hay alguna tecla pulsada (de melodia o de percusion).
    pub fn suena(&self) -> bool {
        self.slot_key_status != 0
    }

    /// La muestra siguiente a la frecuencia de salida, de -1 a 1 (la escala
    /// de libvgm: el chip sobre 16 bits, por dos).
    pub fn muestra(&mut self) -> f64 {
        self.fase += self.por_muestra;
        let (mut suma, mut n) = (0i64, 0);
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            suma += self.muestra_propia() as i64;
            n += 1;
        }
        if n > 0 {
            self.ultima = suma as f64 / (n as f64 * 16384.0);
        }
        self.ultima
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const RELOJ: u32 = 3_579_545;

    fn tocar(y: &mut Ym2413, n: usize) -> Vec<i16> {
        (0..n).flat_map(|_| [crate::a_i16(y.muestra()); 2]).collect()
    }

    #[test]
    fn las_tablas_salen_como_las_del_original() {
        // El tremolo: sube de ocho en ocho pasos hasta 13 y baja.
        let t: Vec<u8> = (0..210).map(am_table).collect();
        assert_eq!((t[0], t[7], t[8], t[103], t[104], t[106], t[107], t[114], t[115], t[202], t[203], t[209]), (0, 0, 1, 12, 13, 13, 12, 12, 11, 1, 0, 0));
        // El seno entero: baja, sube, y la segunda mitad con el signo.
        let y = Ym2413::nuevo(RELOJ);
        assert_eq!((y.seno[0], y.seno[255], y.seno[256], y.seno[511], y.seno[512]), (2137, 0, 0, 2137, 0x8000 | 2137));
        // Los instrumentos: el 1 (violin) modula con multiplo 1 y vibrato.
        assert_eq!((y.patch[2].ml, y.patch[2].pm, y.patch[2].tl, y.patch[2].fb), (1, 1, 0x1E, 7));
    }

    #[test]
    fn una_nota_suena_a_su_frecuencia_y_se_apaga_al_soltarla() {
        // fnum x 2^(bloque - 1) x 49716 / 2^18: con 290 y el bloque 4, 440 Hz.
        let mut y = Ym2413::nuevo(RELOJ);
        assert!(tocar(&mut y, 2000).iter().all(|v| *v == 0));
        y.escribir(0x30, 0x40); // la flauta, a todo volumen
        y.escribir(0x10, (290u16 & 0xFF) as u8);
        y.escribir(0x20, 0x10 | (4 << 1) | (290 >> 8) as u8);
        let s = tocar(&mut y, 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[8000..], 0);
        assert!((hz - 440.0).abs() < 2.0, "{hz} Hz");
        assert!(s[8000..].iter().any(|v| v.abs() > 2000));
        // Una octava arriba.
        y.escribir(0x20, 0x10 | (5 << 1) | (290 >> 8) as u8);
        let s = tocar(&mut y, 22050);
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..], 0);
        assert!((hz - 880.0).abs() < 4.0, "{hz} Hz");
        // Al soltar, se apaga.
        y.escribir(0x20, (5 << 1) | (290 >> 8) as u8);
        let s = tocar(&mut y, 44100);
        assert!(s[80000..].iter().all(|v| v.abs() < 8));
        // Con menos volumen suena mas flojo.
        let pico = |y: &mut Ym2413, vol: u8| {
            y.escribir(0x30, 0x40 | vol);
            y.escribir(0x20, 0);
            tocar(y, 20000);
            y.escribir(0x20, 0x10 | (4 << 1) | 1);
            tocar(y, 22050)[8000..].iter().map(|v| v.abs()).max().unwrap()
        };
        let (fuerte, flojo) = (pico(&mut y, 0), pico(&mut y, 8));
        assert!(flojo * 3 < fuerte && flojo > 0, "{fuerte} y {flojo}");
    }

    #[test]
    fn el_instrumento_programable_y_la_percusion() {
        // Un instrumento propio: portador solo (el modulador callado), seno.
        let mut y = Ym2413::nuevo(RELOJ);
        for (r, v) in [(0u8, 0x21u8), (1, 0x21), (2, 0x3F), (3, 0x00), (4, 0xF0), (5, 0xF0), (6, 0x0F), (7, 0x0F)] {
            y.escribir(r, v);
        }
        y.escribir(0x30, 0x00);
        y.escribir(0x10, (290u16 & 0xFF) as u8);
        y.escribir(0x20, 0x10 | (4 << 1) | 1);
        let s = tocar(&mut y, 22050);
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..], 0);
        assert!((hz - 440.0).abs() < 2.0, "{hz} Hz");
        // La percusion: el bombo suena y se apaga solo.
        let mut y = Ym2413::nuevo(RELOJ);
        y.escribir(0x16, 0x20);
        y.escribir(0x26, 0x05);
        y.escribir(0x36, 0x00);
        y.escribir(0x0E, 0x20);
        y.escribir(0x0E, 0x30);
        let s = tocar(&mut y, 44100);
        assert!(s[..8000].iter().any(|v| v.abs() > 1500), "{}", s.iter().map(|v| v.abs()).max().unwrap());
        assert!(s[60000..].iter().all(|v| v.abs() < 30));
        // Y la caja y el charles, que son ruido.
        y.escribir(0x37, 0x00);
        y.escribir(0x0E, 0x29);
        let s = tocar(&mut y, 8000);
        assert!(s.iter().any(|v| v.abs() > 500));
    }
}
