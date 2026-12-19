//! El formato SPC: la memoria entera del modulo de sonido de una Super
//! Nintendo en el momento de sonar una cancion. Dentro van el programa (que
//! corre en un SPC700), los instrumentos (muestras comprimidas en «BRR») y
//! el estado del DSP, el chip que las toca: ocho voces con su envolvente,
//! interpolacion gaussiana, modulacion de tono entre voces, ruido y un eco
//! con filtro de ocho coeficientes.
//!
//! El fichero: una cabecera de 256 bytes (la marca, los registros de la CPU
//! y los textos, que pueden ir en dos formatos), los 64 KB de memoria y los
//! 128 registros del DSP.
//!
//! El DSP esta hecho siguiendo el de Shay Green (blargg), que es el que
//! llevan Game_Music_Emu y ZXTune: las mismas cuentas con enteros, muestra
//! a muestra (32000 por segundo), y su tabla de interpolacion, que es la
//! del chip. No se lleva la cuenta ciclo a ciclo dentro de cada muestra.
//! La ROM de arranque de la consola no va incluida: las canciones no la
//! usan una vez arrancadas.

use crate::spc700::{BusSpc, Spc700};
use crate::{a_i16, Cancion, Fallo, Ficha, HZ};

/// La tabla de la interpolacion gaussiana del chip.
#[rustfmt::skip]
const GAUSS: [i16; 512] = [
    0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,
    1,1,1,1,1,1,1,1,1,1,1,2,2,2,2,2,
    2,2,3,3,3,3,3,4,4,4,4,4,5,5,5,5,
    6,6,6,6,7,7,7,8,8,8,9,9,9,10,10,10,
    11,11,11,12,12,13,13,14,14,15,15,15,16,16,17,17,
    18,19,19,20,20,21,21,22,23,23,24,24,25,26,27,27,
    28,29,29,30,31,32,32,33,34,35,36,36,37,38,39,40,
    41,42,43,44,45,46,47,48,49,50,51,52,53,54,55,56,
    58,59,60,61,62,64,65,66,67,69,70,71,73,74,76,77,
    78,80,81,83,84,86,87,89,90,92,94,95,97,99,100,102,
    104,106,107,109,111,113,115,117,118,120,122,124,126,128,130,132,
    134,137,139,141,143,145,147,150,152,154,156,159,161,163,166,168,
    171,173,175,178,180,183,186,188,191,193,196,199,201,204,207,210,
    212,215,218,221,224,227,230,233,236,239,242,245,248,251,254,257,
    260,263,267,270,273,276,280,283,286,290,293,297,300,304,307,311,
    314,318,321,325,328,332,336,339,343,347,351,354,358,362,366,370,
    374,378,381,385,389,393,397,401,405,410,414,418,422,426,430,434,
    439,443,447,451,456,460,464,469,473,477,482,486,491,495,499,504,
    508,513,517,522,527,531,536,540,545,550,554,559,563,568,573,577,
    582,587,592,596,601,606,611,615,620,625,630,635,640,644,649,654,
    659,664,669,674,678,683,688,693,698,703,708,713,718,723,728,732,
    737,742,747,752,757,762,767,772,777,782,787,792,797,802,806,811,
    816,821,826,831,836,841,846,851,855,860,865,870,875,880,884,889,
    894,899,904,908,913,918,923,927,932,937,941,946,951,955,960,965,
    969,974,978,983,988,992,997,1001,1005,1010,1014,1019,1023,1027,1032,1036,
    1040,1045,1049,1053,1057,1061,1066,1070,1074,1078,1082,1086,1090,1094,1098,1102,
    1106,1109,1113,1117,1121,1125,1128,1132,1136,1139,1143,1146,1150,1153,1157,1160,
    1164,1167,1170,1174,1177,1180,1183,1186,1190,1193,1196,1199,1202,1205,1207,1210,
    1213,1216,1219,1221,1224,1227,1229,1232,1234,1237,1239,1241,1244,1246,1248,1251,
    1253,1255,1257,1259,1261,1263,1265,1267,1269,1270,1272,1274,1275,1277,1279,1280,
    1282,1283,1284,1286,1287,1288,1290,1291,1292,1293,1294,1295,1296,1297,1297,1298,
    1299,1300,1300,1301,1302,1302,1303,1303,1303,1304,1304,1304,1304,1304,1305,1305,
];

const RANGO_CONTADOR: i32 = 2048 * 5 * 3;
const RITMOS: [u32; 32] = [
    RANGO_CONTADOR as u32 + 1,
    2048,
    1536,
    1280,
    1024,
    768,
    640,
    512,
    384,
    320,
    256,
    192,
    160,
    128,
    96,
    80,
    64,
    48,
    40,
    32,
    24,
    20,
    16,
    12,
    10,
    8,
    6,
    5,
    4,
    3,
    2,
    1,
];
const DESFASES: [u32; 32] = [1, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 0, 0];

// Los registros generales del DSP.
const MVOLL: usize = 0x0C;
const MVOLR: usize = 0x1C;
const EVOLL: usize = 0x2C;
const EVOLR: usize = 0x3C;
const KON: usize = 0x4C;
const KOFF: usize = 0x5C;
const FLG: usize = 0x6C;
const ENDX: usize = 0x7C;
const EFB: usize = 0x0D;
const PMON: usize = 0x2D;
const NON: usize = 0x3D;
const EON: usize = 0x4D;
const DIR: usize = 0x5D;
const ESA: usize = 0x6D;
const EDL: usize = 0x7D;
const FIR: usize = 0x0F;

#[derive(Clone, Copy, PartialEq)]
enum Modo {
    Suelta,
    Ataque,
    Caida,
    Sosten,
}

#[derive(Clone, Copy)]
struct Voz {
    /// Las doce ultimas muestras descomprimidas.
    buf: [i32; 12],
    buf_pos: usize,
    interp_pos: i32,
    brr_dir: u16,
    brr_pos: u16,
    retardo_kon: u8,
    modo: Modo,
    env: i32,
    env_oculta: i32,
}

#[inline]
fn recorta16(v: i32) -> i32 {
    v.clamp(-32768, 32767)
}

struct Maquina {
    ram: Vec<u8>,
    dsp: [u8; 128],
    dir_dsp: u8,
    /// Lo que la consola tenia puesto en los cuatro puertos.
    puertos: [u8; 4],
    control: u8,
    tope: [u8; 3],
    etapa: [u16; 3],
    salida: [u8; 3],
    voces: [Voz; 8],
    contador: i32,
    par: bool,
    nuevas_kon: u8,
    kon: u8,
    koff: u8,
    ruido: i32,
    eco_pos: usize,
    eco_largo: usize,
    eco_hist: [[i32; 2]; 8],
    eco_hist_pos: usize,
}

impl BusSpc for Maquina {
    fn leer(&mut self, d: u16) -> u8 {
        match d {
            0x00F2 => self.dir_dsp,
            0x00F3 => self.dsp[(self.dir_dsp & 0x7F) as usize],
            0x00F4..=0x00F7 => self.puertos[d as usize - 0xF4],
            0x00FD..=0x00FF => {
                let n = d as usize - 0xFD;
                let v = self.salida[n];
                self.salida[n] = 0;
                v
            }
            0x00F0 | 0x00F1 | 0x00FA..=0x00FC => 0,
            _ => self.ram[d as usize],
        }
    }
    fn escribir(&mut self, d: u16, v: u8) {
        self.ram[d as usize] = v;
        match d {
            0x00F1 => {
                // Encender un temporizador lo pone a cero.
                for n in 0..3 {
                    if v & (1 << n) != 0 && self.control & (1 << n) == 0 {
                        self.etapa[n] = 0;
                        self.salida[n] = 0;
                    }
                }
                if v & 0x10 != 0 {
                    self.puertos[0] = 0;
                    self.puertos[1] = 0;
                }
                if v & 0x20 != 0 {
                    self.puertos[2] = 0;
                    self.puertos[3] = 0;
                }
                self.control = v;
            }
            0x00F2 => self.dir_dsp = v,
            0x00F3 => {
                if self.dir_dsp < 0x80 {
                    let r = self.dir_dsp as usize;
                    self.dsp[r] = v;
                    match r {
                        KON => self.nuevas_kon = v,
                        // Escribir en ENDX lo borra, sea lo que sea.
                        ENDX => self.dsp[ENDX] = 0,
                        _ => {}
                    }
                }
            }
            0x00FA..=0x00FC => self.tope[d as usize - 0xFA] = v,
            _ => {}
        }
    }
}

impl Maquina {
    /// Un tic de un temporizador (los dos primeros van a 8 kHz y el
    /// tercero a 64 kHz).
    fn tic(&mut self, n: usize) {
        if self.control & (1 << n) == 0 {
            return;
        }
        self.etapa[n] += 1;
        let tope = if self.tope[n] == 0 { 256 } else { self.tope[n] as u16 };
        if self.etapa[n] >= tope {
            self.etapa[n] = 0;
            self.salida[n] = (self.salida[n] + 1) & 15;
        }
    }

    fn toca(&self, ritmo: usize) -> bool {
        (self.contador as u32 + DESFASES[ritmo]) % RITMOS[ritmo] == 0
    }

    /// Descomprime las cuatro muestras siguientes de una voz.
    fn brr(&mut self, n: usize) {
        let v = &mut self.voces[n];
        let cabecera = self.ram[v.brr_dir as usize] as i32;
        let en = v.brr_dir.wrapping_add(v.brr_pos);
        let mut nibbles = (self.ram[en as usize] as i32) << 8 | self.ram[en.wrapping_add(1) as usize] as i32;
        let (despl, filtro) = (cabecera >> 4, cabecera & 0x0C);
        let mut pos = v.buf_pos;
        v.buf_pos = (v.buf_pos + 4) % 12;
        for _ in 0..4 {
            let mut s = ((nibbles as i16) >> 12) as i32;
            nibbles <<= 4;
            s = (s << despl) >> 1;
            if despl >= 0xD {
                s = (s >> 25) << 11;
            }
            let p1 = v.buf[(pos + 11) % 12];
            let p2 = v.buf[(pos + 10) % 12] >> 1;
            if filtro >= 8 {
                s += p1;
                s -= p2;
                if filtro == 8 {
                    s += p2 >> 4;
                    s += (p1 * -3) >> 6;
                } else {
                    s += (p1 * -13) >> 7;
                    s += (p2 * 3) >> 4;
                }
            } else if filtro != 0 {
                s += p1 >> 1;
                s += (-p1) >> 5;
            }
            v.buf[pos] = (recorta16(s) * 2) as i16 as i32;
            pos = (pos + 1) % 12;
        }
    }

    fn envolvente(&mut self, n: usize) {
        let r = n * 16;
        let v = self.voces[n];
        let mut env = v.env;
        let mut modo = v.modo;
        if modo == Modo::Suelta {
            self.voces[n].env = (env - 8).max(0);
            return;
        }
        let ritmo;
        let adsr0 = self.dsp[r + 5] as i32;
        let mut dato = self.dsp[r + 6] as i32;
        if adsr0 & 0x80 != 0 {
            if modo != Modo::Ataque {
                env -= 1;
                env -= env >> 8;
                ritmo = if modo == Modo::Caida { ((adsr0 >> 3) & 0x0E) + 0x10 } else { dato & 0x1F };
            } else {
                ritmo = (adsr0 & 0x0F) * 2 + 1;
                env += if ritmo < 31 { 0x20 } else { 0x400 };
            }
        } else {
            // El modo GAIN: un nivel fijo o cuatro maneras de moverse.
            dato = self.dsp[r + 7] as i32;
            let manera = dato >> 5;
            if manera < 4 {
                env = dato * 0x10;
                ritmo = 31;
            } else {
                ritmo = dato & 0x1F;
                if manera == 4 {
                    env -= 0x20;
                } else if manera < 6 {
                    env -= 1;
                    env -= env >> 8;
                } else {
                    env += 0x20;
                    if manera > 6 && v.env_oculta as u32 >= 0x600 {
                        env += 0x8 - 0x20;
                    }
                }
            }
        }
        if (env >> 8) == (dato >> 5) && modo == Modo::Caida {
            modo = Modo::Sosten;
        }
        let oculta = env;
        if env as u32 > 0x7FF {
            env = if env < 0 { 0 } else { 0x7FF };
            if modo == Modo::Ataque {
                modo = Modo::Caida;
            }
        }
        let toca = self.toca(ritmo as usize);
        let v = &mut self.voces[n];
        v.modo = modo;
        v.env_oculta = oculta;
        if toca {
            v.env = env;
        }
    }

    /// Una muestra del DSP (a 32 kHz).
    fn muestra(&mut self) -> (i32, i32) {
        self.contador -= 1;
        if self.contador < 0 {
            self.contador = RANGO_CONTADOR - 1;
        }
        // Las teclas se miran una muestra si y otra no.
        self.par = !self.par;
        if self.par {
            self.nuevas_kon &= !self.kon;
            self.kon = self.nuevas_kon;
            self.koff = self.dsp[KOFF];
        }
        let flg = self.dsp[FLG];
        if self.toca((flg & 0x1F) as usize) {
            let realim = (self.ruido << 13) ^ (self.ruido << 14);
            self.ruido = (realim & 0x4000) ^ (self.ruido >> 1);
        }
        let pmon = self.dsp[PMON] & 0xFE;
        let (non, eon) = (self.dsp[NON], self.dsp[EON]);
        let tabla = (self.dsp[DIR] as usize) << 8;
        let (mut izq, mut der, mut eco_izq, mut eco_der) = (0i32, 0i32, 0i32, 0i32);
        let mut anterior = 0i32;
        for n in 0..8 {
            let bit = 1u8 << n;
            let r = n * 16;
            let entrada = (tabla + self.dsp[r + 4] as usize * 4) & 0xFFFF;
            let mut tono = self.dsp[r + 2] as i32 | ((self.dsp[r + 3] as i32 & 0x3F) << 8);
            if pmon & bit != 0 {
                tono += ((anterior >> 5) * tono) >> 10;
            }
            // El arranque de una nota tarda cinco muestras.
            if self.voces[n].retardo_kon > 0 {
                let v = &mut self.voces[n];
                if v.retardo_kon == 5 {
                    v.brr_dir = u16::from_le_bytes([self.ram[entrada], self.ram[(entrada + 1) & 0xFFFF]]);
                    v.brr_pos = 1;
                    v.buf_pos = 0;
                }
                v.env = 0;
                v.env_oculta = 0;
                v.retardo_kon -= 1;
                v.interp_pos = if v.retardo_kon & 3 != 0 { 0x4000 } else { 0 };
                tono = 0;
            }
            // La interpolacion gaussiana entre cuatro muestras.
            let v = self.voces[n];
            let cabecera = self.ram[v.brr_dir as usize];
            let mut salida = {
                let desvio = ((v.interp_pos >> 4) & 0xFF) as usize;
                let base = (v.interp_pos >> 12) as usize + v.buf_pos;
                let m = |i: usize| v.buf[(base + i) % 12];
                let mut o = (GAUSS[255 - desvio] as i32 * m(0)) >> 11;
                o += (GAUSS[511 - desvio] as i32 * m(1)) >> 11;
                o += (GAUSS[256 + desvio] as i32 * m(2)) >> 11;
                o = o as i16 as i32;
                o += (GAUSS[desvio] as i32 * m(3)) >> 11;
                recorta16(o) & !1
            };
            if non & bit != 0 {
                salida = (self.ruido * 2) as i16 as i32;
            }
            salida = ((salida * v.env) >> 11) & !1;
            self.dsp[r + 8] = (v.env >> 4) as u8;
            self.dsp[r + 9] = (salida >> 8) as u8;
            // El apagado general, y las muestras que acaban sin vuelta.
            if flg & 0x80 != 0 || cabecera & 3 == 1 {
                self.voces[n].modo = Modo::Suelta;
                self.voces[n].env = 0;
            }
            if self.par {
                if self.koff & bit != 0 {
                    self.voces[n].modo = Modo::Suelta;
                }
                if self.kon & bit != 0 {
                    self.voces[n].retardo_kon = 5;
                    self.voces[n].modo = Modo::Ataque;
                }
            }
            if self.voces[n].retardo_kon == 0 {
                self.envolvente(n);
            }
            // Avanzar por la muestra.
            if self.voces[n].interp_pos >= 0x4000 {
                self.brr(n);
                let v = &mut self.voces[n];
                v.brr_pos += 2;
                if v.brr_pos >= 9 {
                    v.brr_dir = v.brr_dir.wrapping_add(9);
                    if cabecera & 1 != 0 {
                        v.brr_dir = u16::from_le_bytes([self.ram[(entrada + 2) & 0xFFFF], self.ram[(entrada + 3) & 0xFFFF]]);
                        self.dsp[ENDX] |= bit;
                    }
                    v.brr_pos = 1;
                }
            }
            let v = &mut self.voces[n];
            v.interp_pos = ((v.interp_pos & 0x3FFF) + tono).min(0x7FFF);
            if self.par && self.kon & bit != 0 {
                self.dsp[ENDX] &= !bit;
            }
            // A la mezcla, y al eco si la voz lo tiene puesto.
            let l = (salida * self.dsp[r] as i8 as i32) >> 7;
            let d = (salida * self.dsp[r + 1] as i8 as i32) >> 7;
            izq = recorta16(izq + l);
            der = recorta16(der + d);
            if eon & bit != 0 {
                eco_izq = recorta16(eco_izq + l);
                eco_der = recorta16(eco_der + d);
            }
            anterior = salida;
        }
        // El eco: lo que se guardo hace un rato, pasado por el filtro.
        let en = ((self.dsp[ESA] as usize) << 8).wrapping_add(self.eco_pos) & 0xFFFF;
        let de_ram = |ram: &[u8], d: usize| i16::from_le_bytes([ram[d & 0xFFFF], ram[(d + 1) & 0xFFFF]]) as i32;
        self.eco_hist_pos = (self.eco_hist_pos + 1) & 7;
        self.eco_hist[self.eco_hist_pos] = [de_ram(&self.ram, en) >> 1, de_ram(&self.ram, en + 2) >> 1];
        let mut filtrado = [0i32; 2];
        for (lado, f) in filtrado.iter_mut().enumerate() {
            let mut suma = 0i32;
            for i in 0..7 {
                suma += (self.eco_hist[(self.eco_hist_pos + 1 + i) & 7][lado] * self.dsp[FIR + i * 16] as i8 as i32) >> 6;
            }
            suma = suma as i16 as i32;
            suma += (self.eco_hist[self.eco_hist_pos][lado] * self.dsp[FIR + 7 * 16] as i8 as i32) >> 6;
            *f = recorta16(suma) & !1;
        }
        let mut sale_izq = recorta16(((izq * self.dsp[MVOLL] as i8 as i32) >> 7) + ((filtrado[0] * self.dsp[EVOLL] as i8 as i32) >> 7));
        let mut sale_der = recorta16(((der * self.dsp[MVOLR] as i8 as i32) >> 7) + ((filtrado[1] * self.dsp[EVOLR] as i8 as i32) >> 7));
        if flg & 0x40 != 0 {
            sale_izq = 0;
            sale_der = 0;
        }
        if flg & 0x20 == 0 {
            let realim = self.dsp[EFB] as i8 as i32;
            let a_guardar = [recorta16(eco_izq + ((filtrado[0] * realim) >> 7)) & !1, recorta16(eco_der + ((filtrado[1] * realim) >> 7)) & !1];
            for (i, v) in a_guardar.iter().enumerate() {
                let b = (*v as i16).to_le_bytes();
                self.ram[(en + i * 2) & 0xFFFF] = b[0];
                self.ram[(en + i * 2 + 1) & 0xFFFF] = b[1];
            }
        }
        if self.eco_pos == 0 {
            self.eco_largo = (self.dsp[EDL] as usize & 0x0F) * 0x800;
        }
        self.eco_pos += 4;
        if self.eco_pos >= self.eco_largo {
            self.eco_pos = 0;
        }
        (sale_izq, sale_der)
    }
}

pub struct Spc {
    datos: Vec<u8>,
    cpu: Spc700,
    maq: Maquina,
    /// Ciclos de la CPU que faltan para cada temporizador y los que debe.
    hasta_tic: [i32; 3],
    debe: i32,
    /// El paso de 32000 Hz a la frecuencia de salida.
    fase: f64,
    previa: (i32, i32),
    actual: (i32, i32),
    hechas: u64,
    /// Lo que dura y cuanto de eso es el fundido final, en muestras.
    dura: Option<u64>,
    fundido: u64,
    ficha: Ficha,
}

pub fn es_spc(d: &[u8]) -> bool {
    d.len() >= 0x10180 && d.starts_with(b"SNES-SPC700 Sound File Data")
}

fn texto(d: &[u8]) -> String {
    let fin = d.iter().position(|b| *b == 0).unwrap_or(d.len());
    String::from_utf8_lossy(&d[..fin]).trim().to_string()
}

impl Spc {
    pub fn abrir(d: &[u8]) -> Result<Spc, Fallo> {
        if !es_spc(d) {
            return Err(Fallo::Desconocido);
        }
        let mut ficha = Ficha { formato: "SPC (SPC700 + DSP)".into(), sistema: "Super Nintendo".into(), ..Default::default() };
        let (mut dura, mut fundido) = (None, 0u64);
        if d[0x23] == 26 {
            ficha.titulo = texto(&d[0x2E..0x4E]);
            ficha.juego = texto(&d[0x4E..0x6E]);
            // Los textos van en dos formatos y nada dice cual: si la
            // duracion son cifras escritas, es el de texto.
            let cifras = &d[0xA9..0xAC];
            let es_texto = cifras.iter().all(|b| b.is_ascii_digit() || *b == 0) && cifras.iter().any(|b| b.is_ascii_digit());
            let numero = |t: &[u8]| texto(t).parse::<u64>().unwrap_or(0);
            let (segundos, ms) = if es_texto {
                ficha.autor = texto(&d[0xB1..0xD1]);
                (numero(cifras), numero(&d[0xAC..0xB1]))
            } else {
                ficha.autor = texto(&d[0xB0..0xD0]);
                (u32::from_le_bytes([d[0xA9], d[0xAA], d[0xAB], 0]) as u64, u32::from_le_bytes([d[0xAC], d[0xAD], d[0xAE], d[0xAF]]) as u64)
            };
            if (1..=3600).contains(&segundos) {
                fundido = ms.min(60_000) * HZ as u64 / 1000;
                dura = Some(segundos * HZ as u64 + fundido);
            }
        }
        ficha.muestras = dura;
        let mut s = Spc {
            datos: d[..0x10180].to_vec(),
            cpu: Spc700::default(),
            maq: Maquina {
                ram: vec![0; 0x10000],
                dsp: [0; 128],
                dir_dsp: 0,
                puertos: [0; 4],
                control: 0,
                tope: [0; 3],
                etapa: [0; 3],
                salida: [0; 3],
                voces: [Voz { buf: [0; 12], buf_pos: 0, interp_pos: 0, brr_dir: 0, brr_pos: 1, retardo_kon: 0, modo: Modo::Suelta, env: 0, env_oculta: 0 }; 8],
                contador: 0,
                par: true,
                nuevas_kon: 0,
                kon: 0,
                koff: 0,
                ruido: 0x4000,
                eco_pos: 0,
                eco_largo: 0,
                eco_hist: [[0; 2]; 8],
                eco_hist_pos: 0,
            },
            hasta_tic: [128, 128, 16],
            debe: 0,
            fase: 1.0,
            previa: (0, 0),
            actual: (0, 0),
            hechas: 0,
            dura,
            fundido,
            ficha,
        };
        s.reiniciar();
        Ok(s)
    }

    /// Corre la consola una muestra del DSP: 32 ciclos de la CPU con sus
    /// temporizadores, y la muestra.
    fn una_muestra(&mut self) -> (i32, i32) {
        self.debe += 32;
        while self.debe > 0 {
            let c = self.cpu.paso(&mut self.maq) as i32;
            self.debe -= c;
            for n in 0..3 {
                self.hasta_tic[n] -= c;
                while self.hasta_tic[n] <= 0 {
                    self.hasta_tic[n] += if n == 2 { 16 } else { 128 };
                    self.maq.tic(n);
                }
            }
        }
        self.maq.muestra()
    }
}

impl Cancion for Spc {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let paso = 32000.0 / HZ as f64;
        let mut hechos = 0;
        while hechos < pares {
            if self.dura.is_some_and(|d| self.hechas >= d) {
                break;
            }
            while self.fase >= 1.0 {
                self.fase -= 1.0;
                self.previa = self.actual;
                self.actual = self.una_muestra();
            }
            // Entre muestra y muestra del chip, en linea recta.
            let entre = |a: i32, b: i32| (a as f64 + (b - a) as f64 * self.fase) / 32768.0;
            let (mut l, mut r) = (entre(self.previa.0, self.actual.0), entre(self.previa.1, self.actual.1));
            // El fundido del final, si la cancion dice cuanto dura.
            if let Some(d) = self.dura {
                let quedan = d - self.hechas;
                if quedan < self.fundido {
                    let f = quedan as f64 / self.fundido as f64;
                    l *= f;
                    r *= f;
                }
            }
            salida[hechos * 2] = a_i16(l);
            salida[hechos * 2 + 1] = a_i16(r);
            hechos += 1;
            self.hechas += 1;
            self.fase += paso;
        }
        hechos
    }

    fn reiniciar(&mut self) {
        let d = &self.datos;
        self.cpu = Spc700 { pc: u16::from_le_bytes([d[0x25], d[0x26]]), a: d[0x27], x: d[0x28], y: d[0x29], psw: d[0x2A], sp: d[0x2B] };
        let m = &mut self.maq;
        m.ram.copy_from_slice(&d[0x100..0x10100]);
        m.dsp.copy_from_slice(&d[0x10100..0x10180]);
        m.dir_dsp = m.ram[0xF2];
        m.puertos.copy_from_slice(&d[0x100 + 0xF4..0x100 + 0xF8]);
        m.control = m.ram[0xF1];
        for n in 0..3 {
            m.tope[n] = m.ram[0xFA + n];
            m.salida[n] = m.ram[0xFD + n] & 15;
            m.etapa[n] = 0;
        }
        for v in m.voces.iter_mut() {
            *v = Voz { buf: [0; 12], buf_pos: 0, interp_pos: 0, brr_dir: 0, brr_pos: 1, retardo_kon: 0, modo: Modo::Suelta, env: 0, env_oculta: 0 };
        }
        // Las teclas que estaban pulsadas en el volcado arrancan ahora.
        m.nuevas_kon = m.dsp[KON];
        m.kon = 0;
        m.koff = 0;
        m.contador = 0;
        m.par = true;
        m.ruido = 0x4000;
        m.eco_pos = 0;
        m.eco_largo = 0;
        m.eco_hist = [[0; 2]; 8];
        m.eco_hist_pos = 0;
        self.hasta_tic = [128, 128, 16];
        self.debe = 0;
        self.fase = 1.0;
        self.previa = (0, 0);
        self.actual = (0, 0);
        self.hechas = 0;
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Un SPC hecho a mano: un instrumento que es una onda cuadrada de 16
    /// muestras por ciclo (un bloque BRR que se repite) y un programa que
    /// lo pone a sonar por la izquierda en la voz 0, al tono normal: 32000
    /// / 16 = 2000 Hz. Dura 2 segundos, con medio de fundido.
    pub fn spc_de_prueba() -> Vec<u8> {
        let mut d = b"SNES-SPC700 Sound File Data v0.30".to_vec();
        d.extend_from_slice(&[26, 26, 26, 30]);
        d.resize(0x10200, 0);
        d[0x25] = 0x00;
        d[0x26] = 0x02; // PC = 0x0200
        d[0x2B] = 0xEF; // SP
        d[0x2E..0x2E + 9].copy_from_slice(b"Una onda ");
        d[0x4E..0x4E + 8].copy_from_slice(b"Un juego");
        d[0xA9..0xAC].copy_from_slice(b"2\0\0");
        d[0xAC..0xAF].copy_from_slice(b"500");
        d[0xB1..0xB1 + 5].copy_from_slice(b"WTune");
        let ram = 0x100;
        // La tabla de instrumentos en 0x0300: el 0 empieza y vuelve a 0x0400.
        d[ram + 0x300..ram + 0x304].copy_from_slice(&[0x00, 0x04, 0x00, 0x04]);
        // El bloque BRR: desplazamiento 12, sin filtro, final con vuelta;
        // ocho muestras arriba (7) y ocho abajo (-7).
        d[ram + 0x400..ram + 0x409].copy_from_slice(&[0xC3, 0x77, 0x77, 0x77, 0x77, 0x99, 0x99, 0x99, 0x99]);
        // El programa: escribir los registros del DSP y quedarse quieto.
        let mut p = Vec::new();
        for (reg, v) in [(0x5Du8, 0x03u8), (0x00, 0x7F), (0x01, 0x00), (0x02, 0x00), (0x03, 0x10), (0x04, 0x00), (0x05, 0x00), (0x07, 0x7F), (0x0C, 0x7F), (0x1C, 0x7F), (0x6C, 0x20), (0x4C, 0x01)] {
            p.extend_from_slice(&[0x8F, reg, 0xF2, 0x8F, v, 0xF3]);
        }
        p.extend_from_slice(&[0x2F, 0xFE]); // BRA a si mismo
        d[ram + 0x200..ram + 0x200 + p.len()].copy_from_slice(&p);
        // El DSP del volcado: todo callado y el eco sin escribir.
        d[0x10100 + FLG] = 0x60;
        d
    }

    #[test]
    fn un_spc_corre_su_programa_y_toca_su_instrumento() {
        let mut c = crate::abrir(&spc_de_prueba()).unwrap();
        let f = c.ficha().clone();
        assert_eq!((f.formato.as_str(), f.titulo.as_str(), f.juego.as_str(), f.autor.as_str()), ("SPC (SPC700 + DSP)", "Una onda", "Un juego", "WTune"));
        assert_eq!(f.muestras, Some(44100 * 2 + 22050));
        let mut s = vec![0i16; 44100 * 2 * 3];
        assert_eq!(c.tocar(&mut s), 44100 * 2 + 22050);
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..80000], 0);
        assert!((hz - 2000.0).abs() < 10.0, "{hz} Hz");
        // Solo por la izquierda, y a buen volumen; al final, el fundido.
        assert!(s.chunks_exact(2).all(|p| p[1] == 0));
        let pico = |t: &[i16]| t.iter().map(|v| v.abs() as i32).max().unwrap();
        assert!(pico(&s[4000..80000]) > 8000, "{}", pico(&s[4000..80000]));
        assert!(pico(&s[216000..220000]) * 4 < pico(&s[4000..80000]));
        // Desde el principio suena igual.
        let antes = s.clone();
        c.reiniciar();
        c.tocar(&mut s);
        assert!(s == antes);
    }

    #[test]
    fn la_envolvente_el_tono_y_los_temporizadores() {
        // Con el tono a la mitad (0x0800), una octava abajo.
        let mut d = spc_de_prueba();
        let p = d[0x300..0x400].windows(6).position(|w| w == [0x8F, 0x03, 0xF2, 0x8F, 0x10, 0xF3]).unwrap();
        d[0x300 + p + 4] = 0x08;
        let mut c = Spc::abrir(&d).unwrap();
        let mut s = vec![0i16; 44100 * 2];
        c.tocar(&mut s);
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..80000], 0);
        assert!((hz - 1000.0).abs() < 6.0, "{hz} Hz");
        // Al soltar la tecla (KOFF), la voz se apaga en unos milisegundos.
        c.maq.escribir(0xF2, 0x5C);
        c.maq.escribir(0xF3, 0x01);
        c.tocar(&mut s);
        assert!(s[4000..].iter().all(|v| *v == 0));
        // Los temporizadores: el primero, con tope 80, da 100 vueltas por
        // segundo (8000 / 80).
        let mut c = Spc::abrir(&spc_de_prueba()).unwrap();
        c.maq.escribir(0xFA, 80);
        c.maq.escribir(0xF1, 0x01);
        let mut vueltas = 0u32;
        for _ in 0..32000 {
            c.una_muestra();
            vueltas += c.maq.leer(0xFD) as u32;
        }
        assert!((99..=101).contains(&vueltas), "{vueltas}");
    }
}
