//! El MultiPCM de Sega (el YMW258-F): las muestras de la Model 1, la Model 2
//! y la System 32 (Virtua Racing, Daytona, Golden Axe: Revenge...). Veinti-
//! ocho voces que leen de una ROM, cada una con su envolvente de cuatro
//! tramos, su vibrato, su tremolo y su sitio en el estereo.
//!
//! Hecho siguiendo el de MAME tal y como lo lleva libvgm (`multipcm.c`). El
//! chip saca una muestra cada 224 ciclos y se le habla por tres puertos:
//! el 1 elige la voz, el 2 el registro y el 0 escribe el valor.
//!
//! Cada muestra de la ROM trae una cabecera de doce bytes:
//!
//!   0-2   donde empieza (y en los bits de arriba, el formato)
//!   3-4   donde vuelve        5-6  donde acaba (0x10000 menos lo que diga)
//!   7     el vibrato          8    ataque y primera caida
//!   9     el escalon de la caida y la segunda caida
//!   10    la escala por tono y la soltada     11  el tremolo
//!
//! Lo unico que se aparta del original a proposito: las tablas de la
//! envolvente alli se arman dando por hecho 44.100 muestras por segundo,
//! aunque el chip vaya a otra velocidad, y aqui se arman con la velocidad
//! que lleva de verdad, que es lo que hace que los tiempos de BASE_TIMES
//! (que estan en milisegundos) salgan donde tienen que salir.

use crate::HZ;

const VOCES: usize = 28;

/// Que voz es cada valor: los acabados en 7 no son ninguna.
const A_VOZ: [i8; 32] = [
    0, 1, 2, 3, 4, 5, 6, -1, 7, 8, 9, 10, 11, 12, 13, -1, 14, 15, 16, 17, 18, 19, 20, -1, 21, 22,
    23, 24, 25, 26, 27, -1,
];

/// Los tiempos de cada escalon de la envolvente, en milisegundos.
const TIEMPOS: [f64; 64] = [
    0.0, 0.0, 0.0, 0.0, 6222.95, 4978.37, 4148.66, 3556.01, 3111.47, 2489.21, 2074.33, 1778.00,
    1555.74, 1244.63, 1037.19, 889.02, 777.87, 622.31, 518.59, 444.54, 388.93, 311.16, 259.32,
    222.27, 194.47, 155.60, 129.66, 111.16, 97.23, 77.82, 64.85, 55.60, 48.62, 38.91, 32.43, 27.80,
    24.31, 19.46, 16.24, 13.92, 12.15, 9.75, 8.12, 6.98, 6.08, 4.90, 4.08, 3.49, 3.04, 2.49, 2.13,
    1.90, 1.72, 1.41, 1.18, 1.04, 0.91, 0.73, 0.59, 0.50, 0.45, 0.45, 0.45, 0.45,
];

/// Lo deprisa que va cada vibrato/tremolo, en hercios.
const LFO_HZ: [f64; 8] = [0.168, 2.019, 3.196, 4.206, 5.215, 5.888, 6.224, 7.066];
/// Hasta donde llega el vibrato, en centesimas de tono.
const VIBRATO_MAX: [f64; 8] = [0.0, 3.378, 5.065, 6.750, 10.114, 20.170, 40.180, 79.307];
/// Hasta donde llega el tremolo, en decibelios.
const TREMOLO_MAX: [f64; 8] = [0.0, 0.4, 0.8, 1.5, 3.0, 6.0, 12.0, 24.0];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tramo {
    Ataque,
    Caida1,
    Caida2,
    Soltada,
    Parado,
}

#[derive(Clone, Copy)]
struct Voz {
    reg: [u8; 12],
    sonando: bool,
    empieza: u32,
    vuelve: u32,
    acaba: u32,
    doce_bits: bool,
    /// Por donde va, en 1/4096 de muestra.
    donde: u32,
    anterior: i32,
    actual: i32,
    /// En que byte de la ROM esta la muestra que lleva en `actual`.
    ultimo_byte: u32,
    tramo: Tramo,
    vol: i32,
    tl: i32,
    tl_destino: i32,
    pan: usize,
    fase_vib: u16,
    fase_tre: u16,
    // Lo que tarda cada tramo, ya calculado al arrancar.
    r_ataque: i32,
    r_caida1: i32,
    r_caida2: i32,
    r_soltada: i32,
    escalon_caida: i32,
}

impl Default for Voz {
    fn default() -> Voz {
        Voz {
            reg: [0; 12],
            sonando: false,
            empieza: 0,
            vuelve: 0,
            acaba: 0,
            doce_bits: false,
            donde: 0,
            anterior: 0,
            actual: 0,
            ultimo_byte: u32::MAX,
            tramo: Tramo::Parado,
            vol: 0,
            tl: 0,
            tl_destino: 0,
            pan: 0,
            fase_vib: 0,
            fase_tre: 0,
            r_ataque: 0,
            r_caida1: 0,
            r_caida2: 0,
            r_soltada: 0,
            escalon_caida: 0,
        }
    }
}

pub struct MultiPcm {
    voces: [Voz; VOCES],
    rom: Vec<u8>,
    cual: i8,
    registro: u8,
    banco0: u32,
    banco1: u32,
    con_bancos: bool,
    rate: f64,
    pasos_tono: Vec<u32>,
    ataque: [i32; 64],
    caida: [i32; 64],
    a_lineal: Vec<i32>,
    tl_pan: Vec<i32>,
    onda_vib: [u8; 256],
    onda_tre: [u8; 256],
    escala_vib: Vec<Vec<u32>>,
    escala_tre: Vec<Vec<u32>>,
    paso_lfo: [u32; 8],
    baja_tl: i32,
    sube_tl: i32,
    por_muestra: f64,
    fase: f64,
    ultima: (f64, f64),
}

impl MultiPcm {
    pub fn nuevo(reloj: u32) -> MultiPcm {
        let rate = reloj.max(1) as f64 / 224.0;
        // Lo que avanza por muestra cada nota, en coma fija de 12 bits.
        let pasos_tono: Vec<u32> = (0..1024)
            .map(|i| (rate * (1024.0 + i as f64) / 1024.0 * 4096.0) as u32)
            .collect();
        // Las tablas de la envolvente: los tiempos van en milisegundos.
        let por_ms = rate / 1000.0;
        let mut ataque = [0i32; 64];
        let mut caida = [0i32; 64];
        for i in 4..64 {
            ataque[i] = ((0x400i64 << 16) as f64 / (TIEMPOS[i] * por_ms)) as i32;
            caida[i] = ((0x400i64 << 16) as f64 / (TIEMPOS[i] * 14.328_33 * por_ms)) as i32;
        }
        ataque[63] = 0x400 << 16;
        // De la cuenta de la envolvente al volumen de verdad.
        let a_lineal: Vec<i32> = (0..1024)
            .map(|i| (10f64.powf(-(96.0 - 96.0 * i as f64 / 1024.0) / 20.0) * 4096.0) as i32)
            .collect();
        // El volumen y el sitio en el estereo, en una sola tabla.
        let mut tl_pan = vec![0i32; 0x1000];
        for pan in 0..16usize {
            for nivel in 0..0x80usize {
                let base = 10f64.powf((nivel as f64 * -24.0 / 64.0) / 20.0) / 4.0;
                let (izq, der) = if pan == 8 {
                    (0.0, 0.0)
                } else if pan > 8 {
                    let n = 16 - pan;
                    let db = n as f64 * -3.0;
                    (base, if n & 7 == 7 { 0.0 } else { base * 10f64.powf(db / 20.0) })
                } else {
                    let db = pan as f64 * -3.0;
                    (if pan & 7 == 7 { 0.0 } else { base * 10f64.powf(db / 20.0) }, base)
                };
                tl_pan[(pan << 7) | nivel] = (izq * 4096.0) as i32;
                tl_pan[0x800 + ((pan << 7) | nivel)] = (der * 4096.0) as i32;
            }
        }
        // Las dos ondas de los LFO y sus escalas.
        let mut onda_vib = [0u8; 256];
        let mut onda_tre = [0u8; 256];
        for i in 0..256usize {
            onda_vib[i] = if i < 64 {
                (2 * i + 128) as u8
            } else if i < 128 {
                (383 - 2 * i) as u8
            } else if i < 192 {
                (384 - 2 * i) as u8
            } else {
                (2 * i - 383) as u8
            };
            onda_tre[i] = if i < 128 { (255 - 2 * i) as u8 } else { (2 * i - 256) as u8 };
        }
        let escala_vib: Vec<Vec<u32>> = (0..8)
            .map(|t| {
                (-128..128i32)
                    .map(|i| {
                        let centesimas = VIBRATO_MAX[t] * i as f64 / 128.0;
                        (256.0 * 2f64.powf(centesimas / 1200.0)) as u32
                    })
                    .collect()
            })
            .collect();
        let escala_tre: Vec<Vec<u32>> = (0..8)
            .map(|t| {
                (0..256i32)
                    .map(|i| {
                        let db = -TREMOLO_MAX[t] * i as f64 / 256.0;
                        (256.0 * 10f64.powf(db / 20.0)) as u32
                    })
                    .collect()
            })
            .collect();
        let mut paso_lfo = [0u32; 8];
        for (t, p) in paso_lfo.iter_mut().enumerate() {
            *p = ((1 << 8) as f64 * (LFO_HZ[t] * 256.0 / rate)) as u32;
        }
        MultiPcm {
            voces: [Voz::default(); VOCES],
            rom: Vec::new(),
            cual: -1,
            registro: 0,
            banco0: 0,
            banco1: 0,
            con_bancos: false,
            rate,
            pasos_tono,
            ataque,
            caida,
            a_lineal,
            tl_pan,
            onda_vib,
            onda_tre,
            escala_vib,
            escala_tre,
            paso_lfo,
            baja_tl: -((0x80i64 << 12) as f64 / (78.2 * por_ms)) as i32,
            sube_tl: ((0x80i64 << 12) as f64 / (78.2 * 2.0 * por_ms)) as i32,
            por_muestra: rate / HZ as f64,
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

    fn byte(&self, dir: u32) -> u8 {
        if self.rom.is_empty() {
            0
        } else {
            self.rom[(dir as usize) % self.rom.len()]
        }
    }

    /// Los bancos, que en los VGM llegan por su propia orden.
    pub fn banco(&mut self, cual: u8, dato: u8) {
        self.con_bancos = true;
        match cual {
            0 => {
                self.banco0 = (dato as u32) << 20;
                self.banco1 = ((dato as u32) << 20) | 0x80000;
            }
            1 => self.banco0 = (dato as u32) << 19,
            _ => self.banco1 = (dato as u32) << 19,
        }
    }

    pub fn escribir(&mut self, puerto: u8, v: u8) {
        match puerto {
            1 => self.cual = A_VOZ[(v & 0x1F) as usize],
            2 => self.registro = v,
            _ => {
                if self.cual < 0 || self.registro >= 11 {
                    return;
                }
                let ch = self.cual as usize;
                let r = self.registro as usize;
                self.voces[ch].reg[r] = v;
                self.al_registro(ch, r, v);
            }
        }
    }

    fn al_registro(&mut self, ch: usize, r: usize, v: u8) {
        match r {
            0 => self.voces[ch].pan = (v >> 4) as usize,
            1 => self.cargar_cabecera(ch),
            4 => {
                if v & 0x80 != 0 {
                    self.arrancar(ch);
                } else if self.voces[ch].sonando {
                    if self.voces[ch].reg[9] & 0xF != 0xF {
                        self.voces[ch].tramo = Tramo::Soltada;
                    } else {
                        self.voces[ch].sonando = false;
                        self.voces[ch].tramo = Tramo::Parado;
                    }
                }
            }
            5 => {
                let destino = ((v >> 1) & 0x7F) as i32;
                self.voces[ch].tl_destino = destino;
                if v & 1 != 0 {
                    self.voces[ch].tl = destino << 12;
                }
            }
            _ => {}
        }
    }

    /// Lee los doce bytes de la muestra elegida y se queda con lo suyo.
    fn cargar_cabecera(&mut self, ch: usize) {
        let indice = self.voces[ch].reg[1] as u32 | ((self.voces[ch].reg[2] as u32 & 1) << 8);
        let base = indice * 12;
        let crudo = (self.byte(base) as u32) << 16
            | (self.byte(base + 1) as u32) << 8
            | self.byte(base + 2) as u32;
        let formato = (crudo >> 20) & 0xFE;
        let mut empieza = crudo & 0x3F_FFFF;
        if self.con_bancos {
            let b = empieza & 0x1F_FFFF;
            if b & 0x10_0000 != 0 {
                let banco = if b & 0x8_0000 != 0 { self.banco1 } else { self.banco0 };
                empieza = (b & 0x7_FFFF) | banco;
            } else {
                empieza = b;
            }
        }
        let vuelve = (self.byte(base + 3) as u32) << 8 | self.byte(base + 4) as u32;
        let acaba = 0x10000 - ((self.byte(base + 5) as u32) << 8 | self.byte(base + 6) as u32);
        // Lo que dice la cabecera de la envolvente y de los LFO manda sobre
        // lo que hubiera en los registros.
        let de_cabecera = [
            self.byte(base + 7),
            self.byte(base + 8),
            self.byte(base + 9),
            self.byte(base + 10),
            self.byte(base + 11) & 0xF,
        ];
        let v = &mut self.voces[ch];
        v.empieza = empieza;
        v.vuelve = vuelve;
        v.acaba = acaba;
        v.doce_bits = formato & 4 != 0;
        v.reg[6..11].copy_from_slice(&de_cabecera);
        if v.sonando {
            self.arrancar(ch);
        }
    }

    /// Lo deprisa que va un tramo de la envolvente, segun la nota.
    fn ritmo(&self, tabla: &[i32; 64], valor: u8, octava: i32, tono: u32, krs: u8) -> i32 {
        let base = if krs != 0xF { (octava + krs as i32) * 2 + ((tono >> 9) & 1) as i32 } else { 0 };
        match valor {
            0 => tabla[0],
            0xF => tabla[63],
            v => tabla[(4 * v as i32 + base).clamp(0, 63) as usize],
        }
    }

    fn arrancar(&mut self, ch: usize) {
        let reg = self.voces[ch].reg;
        let octava = ((reg[3] >> 4) as i8) << 4 >> 4; // cuatro bits con signo
        let tono = ((reg[3] as u32 & 0xF) << 6) | (reg[2] as u32 >> 2);
        let krs = reg[9] >> 4;
        let ritmos = (
            self.ritmo(&self.ataque, reg[7] >> 4, octava as i32, tono, krs),
            self.ritmo(&self.caida, reg[7] & 0xF, octava as i32, tono, krs),
            self.ritmo(&self.caida, reg[8] & 0xF, octava as i32, tono, krs),
            self.ritmo(&self.caida, reg[9] & 0xF, octava as i32, tono, krs),
        );
        let v = &mut self.voces[ch];
        v.sonando = true;
        v.tramo = Tramo::Ataque;
        v.donde = 0;
        v.anterior = 0;
        v.actual = 0;
        v.ultimo_byte = u32::MAX;
        v.fase_vib = 0;
        v.fase_tre = 0;
        v.vol = (0x3FF - 0x2A0) << 16;
        v.r_ataque = ritmos.0;
        v.r_caida1 = ritmos.1;
        v.r_caida2 = ritmos.2;
        v.r_soltada = ritmos.3;
        v.escalon_caida = (15 - (reg[8] >> 4)) as i32;
    }

    /// Lo que avanza por muestra esta voz, en 1/4096.
    fn paso(&self, ch: usize) -> u32 {
        let reg = self.voces[ch].reg;
        let tono = (((reg[3] as u32) & 0xF) << 6) | (reg[2] as u32 >> 2);
        let octava = (reg[3] >> 4) as i8;
        let octava = (octava << 4) >> 4; // con signo
        let oct = ((octava as i32 - 1) & 0xF) as u32;
        let base = self.pasos_tono[tono as usize % 1024] as u64;
        let crudo = if oct & 8 != 0 { base >> (16 - oct) } else { base << oct };
        (crudo as f64 / self.rate) as u32
    }

    fn envolvente(&mut self, ch: usize) -> i32 {
        let v = &mut self.voces[ch];
        match v.tramo {
            Tramo::Ataque => {
                v.vol += (((0x817i64 << 15) - v.vol as i64) * v.r_ataque as i64 >> 24) as i32;
                if v.vol >= 0x3FF << 16 {
                    v.vol = 0x3FF << 16;
                    v.tramo = if v.r_caida1 >= 0x400 << 16 { Tramo::Caida2 } else { Tramo::Caida1 };
                }
            }
            Tramo::Caida1 => {
                v.vol -= v.r_caida1;
                if v.vol <= 0 {
                    v.vol = 0;
                }
                if (v.vol >> 22) <= v.escalon_caida {
                    v.tramo = Tramo::Caida2;
                }
            }
            Tramo::Caida2 => {
                v.vol -= v.r_caida2;
                if v.vol <= 0 {
                    v.vol = 0;
                }
            }
            Tramo::Soltada => {
                v.vol -= v.r_soltada;
                if v.vol <= 0 {
                    v.vol = 0;
                    v.sonando = false;
                    v.tramo = Tramo::Parado;
                }
            }
            Tramo::Parado => return 0,
        }
        let i = ((v.vol >> 16).clamp(0, 1023)) as usize;
        self.a_lineal[i]
    }

    fn muestra_propia(&mut self) -> (i32, i32) {
        let (mut izq, mut der) = (0i64, 0i64);
        for ch in 0..VOCES {
            if !self.voces[ch].sonando {
                continue;
            }
            let reg = self.voces[ch].reg;
            let vel_lfo = ((reg[6] >> 3) & 7) as usize;
            let hondo_vib = (reg[6] & 7) as usize;
            let hondo_tre = (reg[10] & 7) as usize;

            // La muestra de la ROM, interpolando entre dos.
            let donde = self.voces[ch].donde;
            let pos = (donde >> 12) + self.voces[ch].empieza;
            // Ojo: lo que manda es el byte en el que se esta, no su valor.
            // Si se mira el valor, dos bytes iguales seguidos dejan clavada
            // la muestra anterior y lo que sale es una rampa que no existe.
            if pos != self.voces[ch].ultimo_byte {
                let crudo = (((self.byte(pos) as u16) << 8) as i16) as i32;
                self.voces[ch].anterior = self.voces[ch].actual;
                self.voces[ch].actual = crudo;
                self.voces[ch].ultimo_byte = pos;
            }
            let frac = (donde & 0xFFF) as i32;
            let s = (self.voces[ch].actual * frac + self.voces[ch].anterior * (4096 - frac)) >> 12;

            // Vibrato sobre el paso.
            let mut paso = self.paso(ch) as u64;
            if hondo_vib != 0 {
                let onda = self.onda_vib[(self.voces[ch].fase_vib >> 8) as usize & 0xFF] as usize;
                let m = self.escala_vib[hondo_vib][onda] as u64;
                paso = (paso * m) >> 8;
            }
            self.voces[ch].fase_vib = self.voces[ch].fase_vib.wrapping_add(self.paso_lfo[vel_lfo] as u16);
            self.voces[ch].fase_tre = self.voces[ch].fase_tre.wrapping_add(self.paso_lfo[vel_lfo] as u16);
            self.voces[ch].donde = self.voces[ch].donde.wrapping_add(paso as u32);
            // La vuelta.
            let v = &mut self.voces[ch];
            if v.donde >= v.acaba << 12 {
                v.donde -= (v.acaba - v.vuelve) << 12;
            }

            // Tremolo y envolvente.
            let mut s = s;
            if hondo_tre != 0 {
                let onda = self.onda_tre[(self.voces[ch].fase_tre >> 8) as usize & 0xFF] as usize;
                s = ((s as i64 * self.escala_tre[hondo_tre][onda] as i64) >> 8) as i32;
            }
            let gan = self.envolvente(ch);
            s = ((s as i64 * gan as i64) >> 10) as i32;

            // El volumen de salida, que va subiendo o bajando hacia donde se
            // le ha dicho.
            let v = &mut self.voces[ch];
            let destino = v.tl_destino << 12;
            if v.tl < destino {
                v.tl = (v.tl + self.sube_tl).min(destino);
            } else if v.tl > destino {
                v.tl = (v.tl + self.baja_tl).max(destino);
            }
            let nivel = ((v.tl >> 12).clamp(0, 0x7F)) as usize;
            let pan = v.pan;
            let l = self.tl_pan[(pan << 7) | nivel] as i64;
            let r = self.tl_pan[0x800 + ((pan << 7) | nivel)] as i64;
            izq += (s as i64 * l) >> 12;
            der += (s as i64 * r) >> 12;
        }
        (izq.clamp(-32768, 32767) as i32, der.clamp(-32768, 32767) as i32)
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
            let escala = n as f64 * 32768.0;
            self.ultima = ((izq as f64 / escala).clamp(-1.0, 1.0), (der as f64 / escala).clamp(-1.0, 1.0));
        }
        self.ultima
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// El reloj del MultiPCM en las placas de Sega.
    const RELOJ: u32 = 9_400_000;

    /// Una ROM con una muestra: la cabecera de doce bytes y detras una onda
    /// cuadrada de 32 bytes que da vueltas.
    fn rom_con_onda(ataque: u8, caida1: u8, nivel_caida: u8, caida2: u8, soltada: u8) -> Vec<u8> {
        let mut rom = vec![0u8; 0x1000];
        let empieza = 0x100u32;
        rom[0] = (empieza >> 16) as u8;
        rom[1] = (empieza >> 8) as u8;
        rom[2] = empieza as u8;
        rom[3] = 0; // vuelve al 0
        rom[4] = 0;
        let acaba = 0x10000u32 - 32;
        rom[5] = (acaba >> 8) as u8;
        rom[6] = acaba as u8;
        rom[7] = 0; // sin vibrato
        rom[8] = (ataque << 4) | caida1;
        rom[9] = (nivel_caida << 4) | caida2;
        rom[10] = 0xF0 | soltada; // sin escala por tono
        rom[11] = 0; // sin tremolo
        for i in 0..32usize {
            rom[0x100 + i] = if i < 16 { 0x40 } else { 0xC0 };
        }
        rom
    }

    fn tocar(m: &mut MultiPcm, pares: usize) -> Vec<i16> {
        let mut s = Vec::new();
        for _ in 0..pares {
            let (l, r) = m.muestra();
            s.push(crate::a_i16(l));
            s.push(crate::a_i16(r));
        }
        s
    }

    /// Escribe un registro de una voz por donde se le habla al chip.
    fn reg(m: &mut MultiPcm, voz: u8, registro: u8, v: u8) {
        m.escribir(1, voz);
        m.escribir(2, registro);
        m.escribir(0, v);
    }

    fn una_voz(m: &mut MultiPcm, voz: u8, octava: u8, tono: u16, pan: u8) {
        reg(m, voz, 0, pan << 4);
        reg(m, voz, 5, 0x01); // volumen a tope, de golpe
        reg(m, voz, 2, ((tono & 0x3F) << 2) as u8);
        reg(m, voz, 3, (octava << 4) | ((tono >> 6) & 0xF) as u8);
        reg(m, voz, 1, 0); // la muestra 0, que carga su cabecera
        reg(m, voz, 4, 0x80); // arrancar
    }

    #[test]
    fn una_voz_suena_a_la_nota_que_se_le_pide() {
        let mut m = MultiPcm::nuevo(RELOJ);
        m.cargar_rom(0x1000, 0, &rom_con_onda(0xF, 0, 0, 0, 0xF));
        assert!(tocar(&mut m, 500).iter().all(|v| *v == 0), "sin arrancar tiene que callar");
        // Octava 1 y tono 0: una muestra de la ROM por muestra del chip.
        // 9400000 / 224 = 41964 muestras por segundo entre 32 por vuelta:
        // 1311 Hz.
        una_voz(&mut m, 0, 1, 0, 0);
        let s = tocar(&mut m, 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s, 0);
        assert!((hz - 1311.0).abs() < 25.0, "{hz} Hz, se esperaban 1311");
    }

    #[test]
    fn una_octava_mas_arriba_es_el_doble_de_rapido() {
        let medir = |octava: u8| -> f64 {
            let mut m = MultiPcm::nuevo(RELOJ);
            m.cargar_rom(0x1000, 0, &rom_con_onda(0xF, 0, 0, 0, 0xF));
            una_voz(&mut m, 0, octava, 0, 0);
            let s = tocar(&mut m, 44100);
            crate::pruebas_comunes::frecuencia(&s, 0)
        };
        let (a, b) = (medir(1), medir(2));
        assert!((b / a - 2.0).abs() < 0.08, "{a} Hz y {b} Hz no son una octava");
    }

    #[test]
    fn el_tono_fino_sube_la_nota() {
        let medir = |tono: u16| -> f64 {
            let mut m = MultiPcm::nuevo(RELOJ);
            m.cargar_rom(0x1000, 0, &rom_con_onda(0xF, 0, 0, 0, 0xF));
            una_voz(&mut m, 0, 1, tono, 0);
            let s = tocar(&mut m, 44100);
            crate::pruebas_comunes::frecuencia(&s, 0)
        };
        // El tono va de 1024 a 2048 a lo largo de una octava, asi que 512
        // es una vez y media, y 256 una y cuarto.
        let (a, b, c) = (medir(0), medir(256), medir(512));
        assert!((b / a - 1.25).abs() < 0.04, "{a} Hz y {b} Hz no son 1,25 veces");
        assert!((c / a - 1.5).abs() < 0.04, "{a} Hz y {c} Hz no son 1,5 veces");
    }

    #[test]
    fn la_envolvente_sube_y_luego_se_suelta() {
        let mut m = MultiPcm::nuevo(RELOJ);
        // Ataque rapido, sin caida, soltada lenta.
        m.cargar_rom(0x1000, 0, &rom_con_onda(0xF, 0x0, 0x0, 0x0, 0x8));
        una_voz(&mut m, 0, 1, 0, 0);
        let s = tocar(&mut m, 4410);
        let arranque = s[..400].iter().map(|v| v.abs() as i64).max().unwrap();
        let luego = s[4000..].iter().map(|v| v.abs() as i64).max().unwrap();
        assert!(luego > 0 && arranque > 0, "no suena");
        // Al soltar la tecla, el sonido se va apagando hasta callarse.
        reg(&mut m, 0, 4, 0x00);
        let s = tocar(&mut m, 44100 * 2);
        let justo_despues = s[..2000].iter().map(|v| v.abs() as i64).max().unwrap();
        let al_final = s[s.len() - 2000..].iter().map(|v| v.abs() as i64).max().unwrap();
        assert!(justo_despues > 0, "al soltar tendria que seguir sonando un poco");
        assert!(al_final * 4 < justo_despues, "no se ha apagado: {justo_despues} -> {al_final}");
    }

    #[test]
    fn el_sitio_en_el_estereo_manda_a_un_lado() {
        let mut m = MultiPcm::nuevo(RELOJ);
        m.cargar_rom(0x1000, 0, &rom_con_onda(0xF, 0, 0, 0, 0xF));
        // Por encima de 8, el chip le quita 3 dB a la derecha por cada
        // escalon: con 14 son 6 dB, o sea la mitad.
        una_voz(&mut m, 0, 1, 0, 14);
        let s = tocar(&mut m, 4410);
        let izq: i64 = s.chunks_exact(2).map(|p| p[0].abs() as i64).sum();
        let der: i64 = s.chunks_exact(2).map(|p| p[1].abs() as i64).sum();
        let veces = izq as f64 / der.max(1) as f64;
        assert!((veces - 2.0).abs() < 0.2, "izq {izq}, der {der} ({veces:.2} veces)");

        // Y en el 9, la derecha se calla del todo.
        let mut m = MultiPcm::nuevo(RELOJ);
        m.cargar_rom(0x1000, 0, &rom_con_onda(0xF, 0, 0, 0, 0xF));
        una_voz(&mut m, 0, 1, 0, 9);
        let s = tocar(&mut m, 4410);
        assert!(s.chunks_exact(2).all(|p| p[1] == 0), "la derecha tendria que callar");
        assert!(s.chunks_exact(2).any(|p| p[0] != 0), "la izquierda tiene que sonar");
    }

    #[test]
    fn el_volumen_del_registro_5_baja_el_sonido() {
        let pico = |nivel: u8| -> i64 {
            let mut m = MultiPcm::nuevo(RELOJ);
            m.cargar_rom(0x1000, 0, &rom_con_onda(0xF, 0, 0, 0, 0xF));
            una_voz(&mut m, 0, 1, 0, 0);
            reg(&mut m, 0, 5, (nivel << 1) | 1);
            tocar(&mut m, 4410).iter().map(|v| v.abs() as i64).max().unwrap()
        };
        let (fuerte, flojo) = (pico(0), pico(0x40));
        // 0x40 escalones de -24/64 dB cada uno son 24 dB: unas 16 veces.
        let veces = fuerte as f64 / flojo.max(1) as f64;
        assert!((veces - 15.8).abs() < 3.0, "24 dB tendrian que ser 16 veces, y son {veces:.1}");
    }
}
