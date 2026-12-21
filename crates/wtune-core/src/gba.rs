// Portions adapted from mGBA, copyright Jeffrey Pfau.
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// Adaptación basada en mGBA, Jeffrey Pfau. Véase LICENSES/MPL-2.0.
//! Los `.gsf` / `.minigsf`: la musica de un juego de Game Boy Advance. El
//! fichero lleva el cartucho del juego (recortado a lo que hace falta para
//! que suene; un `.minigsf` solo dice que cancion y el cartucho va en su
//! `.gsflib`), asi que para oirlo hace falta la consola:
//!
//! - el procesador ARM7TDMI (`arm.rs`, el mismo de la Nintendo DS);
//! - su memoria (la de trabajo, la rapida, el cartucho) y sus registros;
//! - las interrupciones, los cuatro temporizadores y las copias de memoria
//!   automaticas (DMA);
//! - la pantalla, de la que solo importa el ritmo (228 lineas de 1232
//!   ciclos) y sus interrupciones, que es lo que marca el compas;
//! - una BIOS hecha a mano: las llamadas que usan los programas de musica
//!   (esperar una interrupcion, dividir, copiar, descomprimir, pasar de
//!   nota a frecuencia);
//! - el sonido: dos canales «directos» de muestras de 8 bits, que el juego
//!   va metiendo en una cola y un temporizador va sacando, y los cuatro
//!   canales de la Game Boy de siempre (`gb_apu.rs`).
//!
//! Lo que hace el hardware sigue a mGBA (el que usa ZXTune). No se cuenta
//! lo que tarda cada instruccion: todas cuestan lo mismo.

use crate::arm::{Arm, BusArm, Evento, MODO_IRQ, MODO_SVC, MODO_SYS, THUMB};
use crate::dreamcast::{programa_de, Sonido};
use crate::gb_apu::GbApu;
use crate::{Fallo, HZ};
use std::sync::Arc;

/// Ciclos del procesador por segundo.
const RELOJ: u64 = 16_777_216;
const POR_LINEA: u64 = 1232;
/// Lo que cuesta una instruccion, en ciclos.
const COSTE: u64 = 2;
/// Lo mas que puede ocupar un cartucho.
const ROM_MAXIMA: usize = 32 << 20;
/// Donde guarda la BIOS las interrupciones ya atendidas.
const ATENDIDAS: u32 = 0x0300_7FF8;

pub fn es_gsf(d: &[u8]) -> bool {
    d.len() > 16 && d.starts_with(b"PSF\x22")
}

#[derive(Clone, Copy, Default)]
struct Temporizador {
    recarga: u16,
    cuenta: u32,
    control: u8,
    /// Ciclos que aun no llegan a un paso.
    resto: u64,
}

#[derive(Clone, Copy, Default)]
struct Dma {
    origen: u32,
    destino: u32,
    activa: bool,
}

/// La cola de uno de los canales directos.
#[derive(Clone, Copy)]
struct Cola {
    buf: [i8; 32],
    lee: usize,
    n: usize,
    actual: i8,
}

pub struct Maquina {
    rom: Vec<u8>,
    ewram: Vec<u8>,
    iwram: Vec<u8>,
    bios: Vec<u8>,
    video: Vec<u8>,
    paleta: Vec<u8>,
    io: [u8; 0x400],
    ie: u16,
    if_: u16,
    ime: bool,
    /// El programa ha pedido parar hasta la proxima interrupcion.
    parar: bool,
    /// Esta dentro de una espera de la BIOS.
    esperando: bool,
    t: [Temporizador; 4],
    dma: [Dma; 4],
    cola: [Cola; 2],
    apu: GbApu,
    /// Para quitarle la continua a los canales de la Game Boy.
    continua: (f64, f64),
    linea: u32,
    /// Muestras que no son silencio que han salido de las colas, y notas
    /// de los canales de la Game Boy.
    notas: u64,
    rarezas: u32,
    avisadas: u64,
}

impl Maquina {
    fn nueva(rom: Vec<u8>, ewram: Vec<u8>) -> Maquina {
        let mut bios = vec![0u8; 0x4000];
        // La entrada de las interrupciones, como la de la BIOS de verdad:
        // guarda registros, llama a la rutina del juego (su direccion esta
        // en 0x03007FFC) y vuelve.
        for (dir, v) in [(0x00usize, 0xE25E_F002u32), (0x04, 0xEAFF_FFFE), (0x18, 0xEA00_0000), (0x20, 0xE92D_500F), (0x24, 0xE3A0_0301), (0x28, 0xE28F_E000), (0x2C, 0xE510_F004), (0x30, 0xE8BD_500F), (0x34, 0xE25E_F004)] {
            bios[dir..dir + 4].copy_from_slice(&v.to_le_bytes());
        }
        let mut io = [0u8; 0x400];
        io[0x88] = 0x00;
        io[0x89] = 0x02;
        Maquina {
            rom,
            ewram,
            iwram: vec![0; 0x8000],
            bios,
            video: vec![0; 0x2_0000],
            paleta: vec![0; 0x800],
            io,
            ie: 0,
            if_: 0,
            ime: false,
            parar: false,
            esperando: false,
            t: [Temporizador::default(); 4],
            dma: [Dma::default(); 4],
            cola: [Cola { buf: [0; 32], lee: 0, n: 0, actual: 0 }; 2],
            apu: GbApu::nuevo(4_194_304),
            continua: (0.0, 0.0),
            linea: 0,
            notas: 0,
            rarezas: 0,
            avisadas: 0,
        }
    }

    fn rara(&mut self, que: u32, texto: &str) {
        self.rarezas += 1;
        if self.avisadas & (1 << (que & 63)) == 0 {
            self.avisadas |= 1 << (que & 63);
            crate::debug!("gba", "{texto}");
        }
    }

    /// La memoria (que no son registros) donde cae una direccion.
    #[inline]
    fn trozo(&self, d: u32) -> Option<(&[u8], usize)> {
        match d >> 24 {
            0 if d < 0x4000 => Some((&self.bios, d as usize)),
            2 => Some((&self.ewram, d as usize & 0x3_FFFF)),
            3 => Some((&self.iwram, d as usize & 0x7FFF)),
            5 | 7 => Some((&self.paleta, (d as usize & 0x3FF) | if d >> 24 == 7 { 0x400 } else { 0 })),
            6 => Some((&self.video, d as usize & 0x1_FFFF)),
            8..=0xD => {
                let en = d as usize & 0x1FF_FFFF;
                (en < self.rom.len()).then_some((&self.rom, en))
            }
            _ => None,
        }
    }

    #[inline]
    fn trozo_mut(&mut self, d: u32) -> Option<(&mut [u8], usize)> {
        match d >> 24 {
            2 => Some((&mut self.ewram, d as usize & 0x3_FFFF)),
            3 => Some((&mut self.iwram, d as usize & 0x7FFF)),
            5 | 7 => Some((&mut self.paleta, (d as usize & 0x3FF) | if d >> 24 == 7 { 0x400 } else { 0 })),
            6 => Some((&mut self.video, d as usize & 0x1_FFFF)),
            _ => None,
        }
    }

    /// Lo que se lee donde no hay nada: en el hueco del cartucho, la propia
    /// direccion.
    fn nada(&self, d: u32) -> u8 {
        if (8..=0xD).contains(&(d >> 24)) {
            (((d >> 1) & 0xFFFF) >> ((d & 1) * 8)) as u8
        } else {
            0
        }
    }

    fn v8(&mut self, d: u32) -> u8 {
        if d >> 24 == 4 {
            return self.io_leer(d & 0xFF_FFFF);
        }
        match self.trozo(d) {
            Some((m, en)) => m[en],
            None => self.nada(d),
        }
    }

    fn v16(&mut self, d: u32) -> u16 {
        let d = d & !1;
        if d >> 24 != 4 {
            if let Some((m, en)) = self.trozo(d) {
                if en + 1 < m.len() {
                    return u16::from_le_bytes([m[en], m[en + 1]]);
                }
            }
        }
        self.v8(d) as u16 | (self.v8(d + 1) as u16) << 8
    }

    fn v32(&mut self, d: u32) -> u32 {
        let d = d & !3;
        if d >> 24 != 4 {
            if let Some((m, en)) = self.trozo(d) {
                if en + 3 < m.len() {
                    return u32::from_le_bytes([m[en], m[en + 1], m[en + 2], m[en + 3]]);
                }
            }
        }
        self.v16(d) as u32 | (self.v16(d + 2) as u32) << 16
    }

    fn p8(&mut self, d: u32, v: u8) {
        if d >> 24 == 4 {
            self.io_escribir(d & 0xFF_FFFF, v);
        } else if let Some((m, en)) = self.trozo_mut(d) {
            m[en] = v;
        }
    }

    fn p16(&mut self, d: u32, v: u16) {
        let d = d & !1;
        self.p8(d, v as u8);
        self.p8(d + 1, (v >> 8) as u8);
    }

    fn p32(&mut self, d: u32, v: u32) {
        let d = d & !3;
        if d >> 24 != 4 {
            if let Some((m, en)) = self.trozo_mut(d) {
                if en + 3 < m.len() {
                    m[en..en + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
            return;
        }
        for k in 0..4 {
            self.io_escribir((d & 0xFF_FFFF) + k, (v >> (k * 8)) as u8);
        }
    }

    // ----- Los registros -----

    fn io_leer(&mut self, r: u32) -> u8 {
        if r >= 0x400 {
            return 0;
        }
        let r = r as usize;
        match r {
            // El estado de la pantalla y la linea por la que va.
            0x04 => (self.io[4] & 0xF8) | ((160..227).contains(&self.linea) as u8) | (((self.linea == self.io[5] as u32) as u8) << 2),
            0x06 => self.linea as u8,
            0x07 => 0,
            0x84 => (self.io[0x84] & 0x80) | (self.apu.leer(0xFF26) & 0x0F),
            // Las colas no se leen.
            0xA0..=0xA7 => 0,
            0x100..=0x10F if r & 3 < 2 => (self.t[(r - 0x100) / 4].cuenta >> ((r & 1) * 8)) as u8,
            // Los botones: ninguno apretado.
            0x130 => 0xFF,
            0x131 => 0x03,
            0x200 => self.ie as u8,
            0x201 => (self.ie >> 8) as u8,
            0x202 => self.if_ as u8,
            0x203 => (self.if_ >> 8) as u8,
            0x208 => self.ime as u8,
            0x300 => 1,
            _ => self.io[r],
        }
    }

    fn io_escribir(&mut self, r: u32, v: u8) {
        if r >= 0x400 {
            return;
        }
        let r = r as usize;
        let antes = self.io[r];
        self.io[r] = v;
        match r {
            // Los canales de la Game Boy, que aqui tienen los registros en
            // otro orden.
            0x60..=0x81 | 0x84 => {
                const DONDE: [(usize, u16); 20] = [
                    (0x60, 0xFF10), (0x62, 0xFF11), (0x63, 0xFF12), (0x64, 0xFF13), (0x65, 0xFF14), (0x68, 0xFF16), (0x69, 0xFF17), (0x6C, 0xFF18), (0x6D, 0xFF19), (0x70, 0xFF1A),
                    (0x72, 0xFF1B), (0x73, 0xFF1C), (0x74, 0xFF1D), (0x75, 0xFF1E), (0x78, 0xFF20), (0x79, 0xFF21), (0x7C, 0xFF22), (0x7D, 0xFF23), (0x80, 0xFF24), (0x81, 0xFF25),
                ];
                if r == 0x84 {
                    self.apu.escribir(0xFF26, v & 0x80);
                } else if let Some((_, gb)) = DONDE.iter().find(|(gba, _)| *gba == r) {
                    // Empezar una nota (el bit alto del ultimo registro de
                    // cada canal).
                    if matches!(*gb, 0xFF14 | 0xFF19 | 0xFF1E | 0xFF23) && v & 0x80 != 0 {
                        self.notas += 1;
                    }
                    self.apu.escribir(*gb, v);
                }
            }
            0x90..=0x9F => self.apu.escribir(0xFF30 + (r as u16 - 0x90), v),
            // Vaciar las colas.
            0x83 => {
                for (c, bit) in [(0usize, 0x08u8), (1, 0x80)] {
                    if v & bit != 0 {
                        self.cola[c].lee = 0;
                        self.cola[c].n = 0;
                    }
                }
                self.io[r] = v & 0x77;
            }
            0xA0..=0xA7 => {
                let c = &mut self.cola[(r - 0xA0) / 4];
                if c.n < 32 {
                    c.buf[(c.lee + c.n) % 32] = v as i8;
                    c.n += 1;
                }
            }
            // Las copias automaticas: al encenderlas.
            0xBB | 0xC7 | 0xD3 | 0xDF => {
                let n = (r - 0xBB) / 12;
                let base = 0xB0 + n * 12;
                let le = |io: &[u8; 0x400], en: usize| u32::from_le_bytes([io[en], io[en + 1], io[en + 2], io[en + 3]]);
                if v & 0x80 != 0 && antes & 0x80 == 0 {
                    self.dma[n].origen = le(&self.io, base) & if n == 0 { 0x07FF_FFFF } else { 0x0FFF_FFFF };
                    self.dma[n].destino = le(&self.io, base + 4) & if n == 3 { 0x0FFF_FFFF } else { 0x07FF_FFFF };
                    self.dma[n].activa = true;
                    if (v >> 4) & 3 == 0 {
                        self.copiar(n);
                    }
                } else if v & 0x80 == 0 {
                    self.dma[n].activa = false;
                }
            }
            // Los temporizadores: al encenderlos cogen su valor de partida.
            0x100..=0x10F => {
                let n = (r - 0x100) / 4;
                let t = &mut self.t[n];
                match r & 3 {
                    0 => t.recarga = (t.recarga & 0xFF00) | v as u16,
                    1 => t.recarga = (t.recarga & 0x00FF) | (v as u16) << 8,
                    2 => {
                        if v & 0x80 != 0 && t.control & 0x80 == 0 {
                            t.cuenta = t.recarga as u32;
                            t.resto = 0;
                        }
                        t.control = v;
                    }
                    _ => {}
                }
            }
            0x200 => self.ie = (self.ie & 0xFF00) | v as u16,
            0x201 => self.ie = (self.ie & 0x00FF) | (v as u16) << 8,
            // Escribir un uno da por atendida esa interrupcion.
            0x202 => self.if_ &= !(v as u16),
            0x203 => self.if_ &= !((v as u16) << 8),
            0x208 => self.ime = v & 1 != 0,
            0x301 => self.parar = true,
            _ => {}
        }
    }

    /// Hace una copia automatica de las que se hacen de golpe.
    fn copiar(&mut self, n: usize) {
        let base = 0xB0 + n * 12;
        let control = u16::from_le_bytes([self.io[base + 10], self.io[base + 11]]);
        let mut cuantos = u16::from_le_bytes([self.io[base + 8], self.io[base + 9]]) as u32;
        if n < 3 {
            cuantos &= 0x3FFF;
        }
        if cuantos == 0 {
            cuantos = if n == 3 { 0x1_0000 } else { 0x4000 };
        }
        let ancha = control & 0x0400 != 0;
        let lado = if ancha { 4u32 } else { 2 };
        let paso = |como: u16| match como {
            0 | 3 => lado as i32,
            1 => -(lado as i32),
            _ => 0,
        };
        let (pd, po) = (paso((control >> 5) & 3), paso((control >> 7) & 3));
        let (mut o, mut d) = (self.dma[n].origen & !(lado - 1), self.dma[n].destino & !(lado - 1));
        for _ in 0..cuantos {
            if ancha {
                let v = self.v32(o);
                self.p32(d, v);
            } else {
                let v = self.v16(o);
                self.p16(d, v);
            }
            o = o.wrapping_add(po as u32);
            d = d.wrapping_add(pd as u32);
        }
        self.dma[n].origen = o;
        if (control >> 5) & 3 != 3 {
            self.dma[n].destino = d;
        }
        if control & 0x4000 != 0 {
            self.if_ |= 0x100 << n;
        }
        // Las que no se repiten se apagan solas.
        if control & 0x0200 == 0 || (control >> 12) & 3 == 0 {
            self.io[base + 11] &= 0x7F;
            self.dma[n].activa = false;
        }
    }

    /// Un temporizador ha dado la vuelta: saca una muestra de las colas que
    /// lleve, y si alguna se queda corta, la copia automatica que la
    /// alimenta le trae 16 bytes mas.
    fn desborde(&mut self, n: usize) {
        if self.t[n].control & 0x40 != 0 {
            self.if_ |= 0x08 << n;
        }
        if n > 1 {
            return;
        }
        let como = self.io[0x83];
        for c in 0..2 {
            if ((como >> (2 + c * 4)) & 1) as usize != n {
                continue;
            }
            let cola = &mut self.cola[c];
            if cola.n > 0 {
                cola.actual = cola.buf[cola.lee];
                cola.lee = (cola.lee + 1) % 32;
                cola.n -= 1;
                if cola.actual != 0 {
                    self.notas += 1;
                }
            }
            if self.cola[c].n <= 16 {
                let destino = 0x0400_00A0 + c as u32 * 4;
                for d in 1..3 {
                    let base = 0xB0 + d * 12;
                    let control = u16::from_le_bytes([self.io[base + 10], self.io[base + 11]]);
                    if !self.dma[d].activa || (control >> 12) & 3 != 3 || self.dma[d].destino != destino {
                        continue;
                    }
                    let po = match (control >> 7) & 3 {
                        0 => 4u32,
                        1 => 4u32.wrapping_neg(),
                        _ => 0,
                    };
                    for _ in 0..4 {
                        let v = self.v32(self.dma[d].origen);
                        self.p32(destino, v);
                        self.dma[d].origen = self.dma[d].origen.wrapping_add(po);
                    }
                    if control & 0x4000 != 0 {
                        self.if_ |= 0x100 << d;
                    }
                }
            }
        }
    }

    /// Los ciclos que faltan para que algun temporizador de la vuelta.
    fn proximo_desborde(&self) -> u64 {
        let mut falta = u64::MAX;
        for t in self.t.iter() {
            if t.control & 0x84 == 0x80 {
                let pasos = 0x1_0000 - t.cuenta as u64;
                falta = falta.min((pasos << DESPLAZA[(t.control & 3) as usize]).saturating_sub(t.resto));
            }
        }
        falta.max(1)
    }

    /// Pasan `ciclos` para los temporizadores.
    fn avanzar(&mut self, ciclos: u64) {
        let mut vueltas = [0u32; 4];
        for n in 0..4 {
            let t = &mut self.t[n];
            if t.control & 0x80 == 0 {
                continue;
            }
            let pasos = if t.control & 4 != 0 && n > 0 {
                // En cascada: cuenta las vueltas del anterior.
                vueltas[n - 1] as u64
            } else {
                let d = DESPLAZA[(t.control & 3) as usize];
                t.resto += ciclos;
                let p = t.resto >> d;
                t.resto &= (1 << d) - 1;
                p
            };
            let mut cuenta = t.cuenta as u64 + pasos;
            while cuenta >= 0x1_0000 {
                cuenta = cuenta - 0x1_0000 + t.recarga as u64;
                vueltas[n] += 1;
                if t.recarga == 0xFFFF && vueltas[n] > 64 {
                    cuenta &= 0xFFFF;
                    break;
                }
            }
            t.cuenta = cuenta as u32;
        }
        for (n, v) in vueltas.iter().enumerate() {
            for _ in 0..*v {
                self.desborde(n);
            }
        }
    }

    /// Se acaba una linea de pantalla.
    fn fin_de_linea(&mut self) {
        let estado = self.io[4];
        if estado & 0x10 != 0 && self.linea < 160 {
            self.if_ |= 2;
        }
        self.linea = (self.linea + 1) % 228;
        if self.linea == 160 {
            if estado & 0x08 != 0 {
                self.if_ |= 1;
            }
            // Las copias que esperan al final de la pantalla.
            for n in 0..4 {
                if self.dma[n].activa && (self.io[0xB0 + n * 12 + 11] >> 4) & 3 == 1 {
                    self.copiar(n);
                }
            }
        }
        if estado & 0x20 != 0 && self.linea == self.io[5] as u32 {
            self.if_ |= 4;
        }
    }

    /// La muestra que sale ahora por los altavoces.
    fn sonido(&mut self) -> (i16, i16) {
        let (gl, gr) = self.apu.muestra();
        if self.io[0x84] & 0x80 == 0 {
            return (0, 0);
        }
        // Los de la Game Boy, sin su continua y a su volumen (un cuarto, la
        // mitad o entero).
        self.continua.0 += (gl - self.continua.0) * 0.002;
        self.continua.1 += (gr - self.continua.1) * 0.002;
        let vol = [0.25, 0.5, 1.0, 0.0][(self.io[0x82] & 3) as usize] * 512.0;
        let (mut l, mut r) = (((gl - self.continua.0) * vol) as i32, ((gr - self.continua.1) * vol) as i32);
        let como = self.io[0x82] as u32 | (self.io[0x83] as u32) << 8;
        for c in 0..2 {
            let v = self.cola[c].actual as i32 * if como & (4 << c) != 0 { 4 } else { 2 };
            if como & (0x200 << (c * 4)) != 0 {
                l += v;
            }
            if como & (0x100 << (c * 4)) != 0 {
                r += v;
            }
        }
        // La salida de la consola es de diez bits.
        ((l.clamp(-512, 511) * 64) as i16, (r.clamp(-512, 511) * 64) as i16)
    }

    // ----- La BIOS -----

    fn bios(&mut self, cpu: &mut Arm, numero: u32) {
        match numero {
            1 | 0x19 => {}
            2 | 3 => cpu.parado = true,
            // Esperar a una interrupcion de las que se digan (o al final de
            // la pantalla): se para y se vuelve a preguntar al despertar.
            4 | 5 => {
                let (tirar, cuales) = if numero == 5 { (true, 1) } else { (cpu.r[0] != 0, cpu.r[1] as u16) };
                let hay = self.v16(ATENDIDAS);
                let seguir = if !self.esperando {
                    if tirar {
                        self.p16(ATENDIDAS, hay & !cuales);
                        false
                    } else {
                        hay & cuales != 0
                    }
                } else {
                    hay & cuales != 0
                };
                if seguir {
                    self.p16(ATENDIDAS, hay & !cuales);
                    self.esperando = false;
                } else {
                    self.esperando = true;
                    self.ime = true;
                    cpu.pc = cpu.pc.wrapping_sub(if cpu.cpsr & THUMB != 0 { 2 } else { 4 });
                    cpu.parado = true;
                }
            }
            6 | 7 => {
                let (num, den) = if numero == 6 { (cpu.r[0] as i32, cpu.r[1] as i32) } else { (cpu.r[1] as i32, cpu.r[0] as i32) };
                if den != 0 {
                    let c = num.wrapping_div(den);
                    cpu.r[0] = c as u32;
                    cpu.r[1] = num.wrapping_rem(den) as u32;
                    cpu.r[3] = c.unsigned_abs();
                }
            }
            8 => cpu.r[0] = (cpu.r[0] as f64).sqrt() as u32,
            9 => {
                let t = (cpu.r[0] as i16) as f64 / 16384.0;
                cpu.r[0] = ((t.atan() / std::f64::consts::PI * 32768.0) as i32) as u32 & 0xFFFF;
            }
            0x0A => {
                let (x, y) = ((cpu.r[0] as i16) as f64, (cpu.r[1] as i16) as f64);
                let a = y.atan2(x) / (2.0 * std::f64::consts::PI);
                cpu.r[0] = ((a.rem_euclid(1.0) * 65536.0) as u32) & 0xFFFF;
            }
            0x0B | 0x0C => {
                // Copiar o rellenar memoria.
                let rapida = numero == 0x0C;
                let ancha = rapida || cpu.r[2] & (1 << 26) != 0;
                let rellena = cpu.r[2] & (1 << 24) != 0;
                let lado = if ancha { 4 } else { 2 };
                let mut cuantos = cpu.r[2] & 0x1F_FFFF;
                if rapida {
                    cuantos = (cuantos + 7) & !7;
                }
                let (mut src, mut dst) = (cpu.r[0] & !(lado - 1), cpu.r[1] & !(lado - 1));
                for _ in 0..cuantos {
                    if ancha {
                        let v = self.v32(src);
                        self.p32(dst, v);
                    } else {
                        let v = self.v16(src);
                        self.p16(dst, v);
                    }
                    if !rellena {
                        src = src.wrapping_add(lado);
                    }
                    dst = dst.wrapping_add(lado);
                }
            }
            0x0D => cpu.r[0] = 0xBAAE_187F,
            0x11 | 0x12 => {
                // Descomprimir LZ77.
                let (mut src, mut dst) = (cpu.r[0], cpu.r[1]);
                let mut quedan = self.v32(src) >> 8;
                src = src.wrapping_add(4);
                while quedan > 0 {
                    let marcas = self.v8(src);
                    src = src.wrapping_add(1);
                    for bit in (0..8).rev() {
                        if quedan == 0 {
                            break;
                        }
                        if marcas & (1 << bit) != 0 {
                            let (a, b) = (self.v8(src) as u32, self.v8(src.wrapping_add(1)) as u32);
                            src = src.wrapping_add(2);
                            let atras = (((a & 15) << 8) | b) + 1;
                            for _ in 0..((a >> 4) + 3).min(quedan) {
                                let v = self.v8(dst.wrapping_sub(atras));
                                self.p8(dst, v);
                                dst = dst.wrapping_add(1);
                                quedan -= 1;
                            }
                        } else {
                            let v = self.v8(src);
                            src = src.wrapping_add(1);
                            self.p8(dst, v);
                            dst = dst.wrapping_add(1);
                            quedan -= 1;
                        }
                    }
                }
            }
            0x14 | 0x15 => {
                // Descomprimir repeticiones.
                let (mut src, mut dst) = (cpu.r[0], cpu.r[1]);
                let mut quedan = self.v32(src) >> 8;
                src = src.wrapping_add(4);
                while quedan > 0 {
                    let marca = self.v8(src) as u32;
                    src = src.wrapping_add(1);
                    let repite = marca & 0x80 != 0;
                    let cuantos = ((marca & 0x7F) + if repite { 3 } else { 1 }).min(quedan);
                    for _ in 0..cuantos {
                        let v = self.v8(src);
                        if !repite {
                            src = src.wrapping_add(1);
                        }
                        self.p8(dst, v);
                        dst = dst.wrapping_add(1);
                    }
                    if repite {
                        src = src.wrapping_add(1);
                    }
                    quedan -= cuantos;
                }
            }
            // De nota a frecuencia: la de la muestra (en su cabecera),
            // subida o bajada los semitonos que la separan de la nota 180.
            0x1F => {
                let base = self.v32(cpu.r[0].wrapping_add(4));
                let semitonos = (180.0 - cpu.r[1] as f64 - cpu.r[2] as f64 / 256.0) / 12.0;
                cpu.r[0] = (base as f64 / 2f64.powf(semitonos)) as u32;
            }
            n => self.rara(n, &format!("llamada a la BIOS {n:#04X}: no se sabe hacer")),
        }
    }
}

/// Cada cuantos ciclos cuenta un temporizador, como potencia de dos.
const DESPLAZA: [u32; 4] = [0, 6, 8, 10];

impl BusArm for Maquina {
    #[inline]
    fn leer8(&mut self, d: u32) -> u8 {
        self.v8(d)
    }
    #[inline]
    fn leer16(&mut self, d: u32) -> u16 {
        self.v16(d)
    }
    #[inline]
    fn leer32(&mut self, d: u32) -> u32 {
        self.v32(d)
    }
    #[inline]
    fn escribir8(&mut self, d: u32, v: u8) {
        self.p8(d, v)
    }
    #[inline]
    fn escribir16(&mut self, d: u32, v: u16) {
        self.p16(d, v)
    }
    #[inline]
    fn escribir32(&mut self, d: u32, v: u32) {
        self.p32(d, v)
    }
}

pub struct Consola {
    m: Maquina,
    cpu: Arm,
    /// Ciclos corridos, hasta donde llega la linea de pantalla, y los que
    /// tocan a las muestras ya dadas (por `HZ`).
    ciclo: u64,
    fin_linea: u64,
    debidos: u64,
}

/// El cartucho (o el programa que se carga en la memoria de trabajo) de
/// las piezas de una cancion: cada una dice donde empieza a ejecutarse,
/// donde va y cuanto ocupa.
fn montar(piezas: &[Arc<Vec<u8>>]) -> Result<(Vec<u8>, Vec<u8>, u32), Fallo> {
    let mut rom: Vec<u8> = Vec::new();
    let mut ewram = vec![0u8; 0x4_0000];
    let mut entrada = None;
    for p in piezas {
        let t = programa_de(p, ROM_MAXIMA + 12)?;
        if t.len() < 12 {
            continue;
        }
        let le = |i: usize| u32::from_le_bytes([t[i], t[i + 1], t[i + 2], t[i + 3]]);
        let (e, donde, largo) = (le(0), le(4), (le(8) as usize).min(t.len() - 12));
        entrada.get_or_insert(e);
        let datos = &t[12..12 + largo];
        if donde >> 24 == 2 {
            let en = donde as usize & 0x3_FFFF;
            let n = datos.len().min(0x4_0000 - en);
            ewram[en..en + n].copy_from_slice(&datos[..n]);
        } else {
            let en = donde as usize & 0x1FF_FFFF;
            let n = datos.len().min(ROM_MAXIMA - en);
            if rom.len() < en + n {
                rom.resize(en + n, 0);
            }
            rom[en..en + n].copy_from_slice(&datos[..n]);
        }
    }
    let entrada = entrada.ok_or_else(|| Fallo::Roto("no trae programa".into()))?;
    Ok((rom, ewram, entrada))
}

impl Consola {
    pub fn arrancar(piezas: &[Arc<Vec<u8>>]) -> Result<Consola, Fallo> {
        let (rom, ewram, entrada) = montar(piezas)?;
        crate::debug!("gba", "cartucho de {} bytes, entrada en {entrada:#010x}", rom.len());
        let m = Maquina::nueva(rom, ewram);
        let mut cpu = Arm::nuevo(false);
        cpu.poner_pila(MODO_SYS, 0x0300_7F00);
        cpu.poner_pila(MODO_IRQ, 0x0300_7FA0);
        cpu.poner_pila(MODO_SVC, 0x0300_7FE0);
        cpu.saltar_a(if entrada >> 24 == 2 { 0x0200_0000 } else { 0x0800_0000 });
        Ok(Consola { m, cpu, ciclo: 0, fin_linea: POR_LINEA, debidos: 0 })
    }

    fn correr(&mut self, hasta: u64) {
        while self.ciclo < hasta {
            let tope = hasta.min(self.fin_linea).min(self.ciclo.saturating_add(self.m.proximo_desborde()));
            let desde = self.ciclo;
            while self.ciclo < tope {
                if self.m.ie & self.m.if_ != 0 {
                    self.cpu.parado = false;
                    if self.m.ime && self.cpu.admite_irq() {
                        self.cpu.irq(0x18);
                    }
                }
                if self.cpu.parado {
                    self.ciclo = tope;
                    break;
                }
                if let Evento::Swi(numero) = self.cpu.paso(&mut self.m) {
                    self.m.bios(&mut self.cpu, numero);
                }
                if self.m.parar {
                    self.m.parar = false;
                    self.cpu.parado = true;
                }
                self.ciclo += COSTE;
            }
            self.m.avanzar(self.ciclo - desde);
            if self.ciclo >= self.fin_linea {
                self.fin_linea += POR_LINEA;
                self.m.fin_de_linea();
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn rarezas(&self) -> u32 {
        self.m.rarezas + self.cpu.rarezas
    }
}

impl Sonido for Consola {
    fn muestra(&mut self) -> (i16, i16) {
        // Los ciclos que tocan a cada muestra, sin perder los picos.
        self.debidos += RELOJ;
        let ciclos = self.debidos / HZ as u64;
        self.debidos %= HZ as u64;
        self.correr(self.ciclo + ciclos);
        self.m.sonido()
    }

    fn notas(&self) -> u64 {
        self.m.notas
    }

    fn estado(&self) -> String {
        format!("pc {:#010x}{}, {} cosas que no conoce (procesador {}), linea {}, interrupciones permitidas {:#06x} y pendientes {:#06x}", self.cpu.pc, if self.cpu.parado { " (parado)" } else { "" }, self.m.rarezas, self.cpu.rarezas, self.m.linea, self.m.ie, self.m.if_)
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Un GSF cuyo programa pone a sonar, por el canal directo A, una onda
    /// cuadrada de ocho muestras que lleva detras: enciende el sonido, deja
    /// que una copia automatica alimente la cola y pone el temporizador a
    /// 14110 Hz. Suena a 1764 Hz.
    pub fn gsf_que_suena(etiquetas: &str) -> Vec<u8> {
        let programa: [u32; 18] = [
            0xE3A0_0301, // mov r0, #0x04000000
            0xE3A0_1080, // mov r1, #0x80
            0xE1C0_18B4, // strh r1, [r0, #0x84]   el sonido, encendido
            0xE59F_1024, // ldr r1, =0x0B04
            0xE1C0_18B2, // strh r1, [r0, #0x82]   el canal A entero, por los dos lados
            0xE59F_1020, // ldr r1, =onda
            0xE580_10BC, // str r1, [r0, #0xBC]    de donde copia
            0xE280_10A0, // add r1, r0, #0xA0
            0xE580_10C0, // str r1, [r0, #0xC0]    a la cola A
            0xE59F_1014, // ldr r1, =0xB6400004
            0xE580_10C4, // str r1, [r0, #0xC4]    cada vez que la cola lo pida
            0xE59F_1010, // ldr r1, =0x0080FB5B
            0xE580_1100, // str r1, [r0, #0x100]   el temporizador 0
            0xEAFF_FFFE, // b .
            0x0000_0B04,
            0x0800_0100,
            0xB640_0004,
            0x0080_FB5B,
        ];
        let mut rom = vec![0u8; 0x8100];
        for (i, p) in programa.iter().enumerate() {
            rom[i * 4..i * 4 + 4].copy_from_slice(&p.to_le_bytes());
        }
        for (i, b) in rom.iter_mut().enumerate().skip(0x100) {
            *b = if (i / 4) % 2 == 0 { 0x40 } else { 0xC0 };
        }
        let mut t = 0x0800_0000u32.to_le_bytes().to_vec();
        t.extend((rom.len() as u32).to_le_bytes());
        t.extend(rom);
        crate::dreamcast::pruebas::fichero(0x22, 0x0800_0000, &t, etiquetas)
    }

    #[test]
    fn un_gsf_suena_por_su_canal_directo() {
        let d = gsf_que_suena("title=Prueba\nlength=0:02\n");
        assert!(es_gsf(&d));
        let mut c = crate::abrir(&d).unwrap();
        assert_eq!(c.ficha().sistema, "Game Boy Advance");
        assert_eq!(c.ficha().titulo, "Prueba");
        let mut m = vec![0i16; HZ as usize * 2];
        assert_eq!(c.tocar(&mut m), HZ as usize);
        let izq: Vec<i16> = m.chunks_exact(2).map(|p| p[0]).collect();
        let cruces = izq.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
        assert!((1755..=1772).contains(&cruces), "{cruces}");
        // 0x40 por cuatro (el canal entero), en los diez bits de la consola.
        let pico = m[2000..].iter().map(|v| v.unsigned_abs()).max().unwrap();
        assert_eq!(pico, 16384);
        assert!(m.chunks_exact(2).all(|p| p[0] == p[1]));
    }

    #[test]
    fn los_temporizadores_cuentan_y_van_en_cascada() {
        let mut m = Maquina::nueva(vec![0; 16], vec![0; 0x4_0000]);
        // El 0 da la vuelta cada 16 ciclos; el 1 cuenta sus vueltas y pide
        // interrupcion a la cuarta.
        for (r, v) in [(0x100u32, 0xF0u8), (0x101, 0xFF), (0x102, 0x80), (0x104, 0xFC), (0x105, 0xFF), (0x106, 0xC4)] {
            m.io_escribir(r, v);
        }
        assert_eq!(m.proximo_desborde(), 16);
        m.avanzar(16 * 3);
        assert_eq!(m.if_, 0);
        m.avanzar(16);
        assert_eq!(m.if_, 0x10);
        // Y la interrupcion se da por atendida escribiendo un uno.
        m.io_escribir(0x202, 0x10);
        assert_eq!(m.if_, 0);
        // Con el divisor de 64, cuenta cada 64 ciclos.
        m.io_escribir(0x108, 0);
        m.io_escribir(0x10A, 0x81);
        m.avanzar(640);
        assert_eq!(m.io_leer(0x108), 10);
    }

    /// Para mirar un fichero de verdad paso a paso: `GSF=fichero`.
    #[test]
    #[ignore]
    fn mirar_gsf() {
        let Ok(ruta) = std::env::var("GSF") else { return };
        let ruta = std::path::PathBuf::from(ruta);
        let carpeta = ruta.parent().unwrap().to_path_buf();
        let mut piezas = Vec::new();
        crate::dreamcast::juntar(Arc::new(std::fs::read(&ruta).unwrap()), 0x22, &|n| std::fs::read(carpeta.join(n)).ok(), &mut piezas, 0).unwrap();
        let mut c = Consola::arrancar(&piezas).unwrap();
        let antes = std::time::Instant::now();
        for decima in 0..50 {
            for _ in 0..HZ / 10 {
                c.muestra();
                if antes.elapsed().as_secs() > 20 {
                    println!("ATASCADO a las {decima} decimas: {} | ciclo {} temporizadores {:?}", c.estado(), c.ciclo, c.m.t.iter().map(|t| (t.control, t.recarga, t.cuenta)).collect::<Vec<_>>());
                    return;
                }
            }
            if decima % 10 == 0 {
                println!("{decima}: {} notas {}", c.estado(), c.m.notas);
            }
        }
    }
}
