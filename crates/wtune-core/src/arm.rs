//! Los ARM de la Nintendo DS: el ARM946E-S (el principal) y el ARM7TDMI
//! (el que lleva el sonido). Son el mismo procesador de 32 bits con dos
//! juegos de instrucciones —el normal (ARM, de 32 bits cada una) y el
//! corto (Thumb, de 16)— y unos registros que cambian segun el modo en que
//! este (normal, atendiendo una interrupcion, en una llamada al sistema).
//! El ARM9 anade unas pocas instrucciones (contar ceros, sumas con tope,
//! multiplicaciones de 16 bits, saltos que cambian de juego).
//!
//! Aqui se interpreta instruccion a instruccion. Las llamadas al sistema
//! (SWI) no se ejecutan: se devuelven a quien lleva la consola, que hace de
//! BIOS. Lo mismo el coprocesador de control del ARM9.

use std::collections::VecDeque;

pub trait BusArm {
    fn leer8(&mut self, dir: u32) -> u8;
    fn leer16(&mut self, dir: u32) -> u16;
    fn leer32(&mut self, dir: u32) -> u32;
    fn escribir8(&mut self, dir: u32, v: u8);
    fn escribir16(&mut self, dir: u32, v: u16);
    fn escribir32(&mut self, dir: u32, v: u32);
    /// El coprocesador de control (solo lo tiene el ARM9): registro, y los
    /// dos numeros que lo afinan.
    fn cop_leer(&mut self, _cn: u32, _cm: u32, _op2: u32) -> u32 {
        0
    }
    fn cop_escribir(&mut self, _cn: u32, _cm: u32, _op2: u32, _v: u32) {}
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Evento {
    Nada,
    /// Una llamada al sistema, con su numero.
    Swi(u32),
}

// Los bits del registro de estado.
pub const N: u32 = 1 << 31;
pub const Z: u32 = 1 << 30;
pub const C: u32 = 1 << 29;
pub const V: u32 = 1 << 28;
pub const Q: u32 = 1 << 27;
pub const SIN_IRQ: u32 = 0x80;
pub const SIN_FIQ: u32 = 0x40;
pub const MODO_FIQ: u32 = 0x11;
pub const THUMB: u32 = 0x20;

pub const MODO_USR: u32 = 0x10;
pub const MODO_IRQ: u32 = 0x12;
pub const MODO_SVC: u32 = 0x13;
pub const MODO_SYS: u32 = 0x1F;

/// En que juego de registros guarda cada modo su pila y su vuelta.
fn banco(modo: u32) -> usize {
    match modo & 0x1F {
        0x11 => 1,
        0x12 => 2,
        0x13 => 3,
        0x17 => 4,
        0x1B => 5,
        _ => 0,
    }
}

pub struct Arm {
    pub r: [u32; 16],
    pub cpsr: u32,
    /// La pila y la vuelta (r13, r14) de cada modo, y el estado guardado.
    bancos: [[u32; 2]; 6],
    spsr: [u32; 6],
    /// Los r8 a r12 propios del modo de interrupcion rapida, y los de los
    /// demas mientras se esta en el.
    fiq: [u32; 5],
    normales: [u32; 5],
    /// La direccion de la proxima instruccion.
    pub pc: u32,
    /// Si es el ARM9: tiene las instrucciones nuevas, y al cargar el
    /// contador de programa de la memoria puede cambiar de juego.
    pub v5: bool,
    /// Parado hasta la proxima interrupcion.
    pub parado: bool,
    pub rarezas: u32,
    /// Para diagnosticar: los ultimos saltos (de donde, a donde), sin
    /// repetir los de un bucle. Vacio, no se apunta nada.
    pub rastro: Option<Box<VecDeque<(u32, u32)>>>,
}

impl Arm {
    pub fn nuevo(v5: bool) -> Arm {
        Arm { r: [0; 16], cpsr: MODO_SYS, bancos: [[0; 2]; 6], spsr: [0; 6], fiq: [0; 5], normales: [0; 5], pc: 0, v5, parado: false, rarezas: 0, rastro: None }
    }

    pub fn saltar_a(&mut self, dir: u32) {
        if dir & 1 != 0 {
            self.cpsr |= THUMB;
            self.pc = dir & !1;
        } else {
            self.cpsr &= !THUMB;
            self.pc = dir & !3;
        }
    }

    /// Cambia el registro de estado entero: si cambia el modo, cambian con
    /// el la pila y la vuelta.
    pub fn poner_cpsr(&mut self, v: u32) {
        let (antes, ahora) = (banco(self.cpsr), banco(v));
        if antes != ahora {
            self.bancos[antes] = [self.r[13], self.r[14]];
            if antes == 1 {
                self.fiq.copy_from_slice(&self.r[8..13]);
                self.r[8..13].copy_from_slice(&self.normales);
            }
            if ahora == 1 {
                self.normales.copy_from_slice(&self.r[8..13]);
                self.r[8..13].copy_from_slice(&self.fiq);
            }
            self.r[13] = self.bancos[ahora][0];
            self.r[14] = self.bancos[ahora][1];
        }
        self.cpsr = v;
    }

    /// La pila de un modo, este o no en el (para preparar el arranque).
    pub fn poner_pila(&mut self, modo: u32, v: u32) {
        if banco(modo) == banco(self.cpsr) {
            self.r[13] = v;
        } else {
            self.bancos[banco(modo)][0] = v;
        }
    }

    pub fn spsr(&self) -> u32 {
        self.spsr[banco(self.cpsr)]
    }

    /// Entra en una excepcion: guarda el estado, cambia de modo, cierra las
    /// interrupciones y salta al vector. `vuelta` es lo que queda en r14.
    pub fn excepcion(&mut self, modo: u32, vector: u32, vuelta: u32) {
        let antes = self.cpsr;
        self.poner_cpsr((antes & !0x3F) | modo | SIN_IRQ);
        self.spsr[banco(modo)] = antes;
        self.r[14] = vuelta;
        self.pc = vector;
    }

    /// Si se puede atender una interrupcion.
    pub fn admite_irq(&self) -> bool {
        self.cpsr & SIN_IRQ == 0
    }

    /// Entra en la interrupcion: se vuelve con `subs pc, lr, #4`.
    pub fn irq(&mut self, vector: u32) {
        self.parado = false;
        self.excepcion(MODO_IRQ, vector, self.pc.wrapping_add(4));
    }

    /// Si se puede atender una interrupcion rapida.
    pub fn admite_fiq(&self) -> bool {
        self.cpsr & SIN_FIQ == 0
    }

    /// Entra en la interrupcion rapida (la del chip de sonido de la
    /// Dreamcast): se vuelve con `subs pc, lr, #4`.
    pub fn fiq(&mut self) {
        self.parado = false;
        self.excepcion(MODO_FIQ, 0x1C, self.pc.wrapping_add(4));
        self.cpsr |= SIN_FIQ;
    }

    fn nz(&mut self, v: u32) {
        self.cpsr = (self.cpsr & !(N | Z)) | (v & N) | if v == 0 { Z } else { 0 };
    }
    fn marca(&mut self, bit: u32, si: bool) {
        if si {
            self.cpsr |= bit;
        } else {
            self.cpsr &= !bit;
        }
    }
    fn c(&self) -> u32 {
        (self.cpsr >> 29) & 1
    }

    fn sumar(&mut self, a: u32, b: u32, lleva: u32, marcas: bool) -> u32 {
        let r = a as u64 + b as u64 + lleva as u64;
        let v = r as u32;
        if marcas {
            self.nz(v);
            self.marca(C, r > 0xFFFF_FFFF);
            self.marca(V, (!(a ^ b) & (a ^ v)) & 0x8000_0000 != 0);
        }
        v
    }
    fn restar(&mut self, a: u32, b: u32, lleva: u32, marcas: bool) -> u32 {
        self.sumar(a, !b, lleva, marcas)
    }

    fn cumple(&self, cond: u32) -> bool {
        let f = self.cpsr;
        let (n, z, c, v) = (f & N != 0, f & Z != 0, f & C != 0, f & V != 0);
        match cond {
            0 => z,
            1 => !z,
            2 => c,
            3 => !c,
            4 => n,
            5 => !n,
            6 => v,
            7 => !v,
            8 => c && !z,
            9 => !c || z,
            10 => n == v,
            11 => n != v,
            12 => !z && n == v,
            13 => z || n != v,
            _ => true,
        }
    }

    /// Un desplazamiento: tipo (0 a 3), cuanto, y si el cuanto viene escrito
    /// en la instruccion (con sus casos especiales del cero). Devuelve el
    /// resultado y el acarreo.
    fn desplazar(&self, tipo: u32, v: u32, n: u32, escrito: bool) -> (u32, bool) {
        let c = self.cpsr & C != 0;
        if n == 0 {
            if !escrito {
                return (v, c);
            }
            return match tipo {
                0 => (v, c),
                1 => (0, v >> 31 != 0),
                2 => (((v as i32) >> 31) as u32, v >> 31 != 0),
                _ => (((c as u32) << 31) | (v >> 1), v & 1 != 0),
            };
        }
        match tipo {
            0 => match n {
                1..=31 => (v << n, (v >> (32 - n)) & 1 != 0),
                32 => (0, v & 1 != 0),
                _ => (0, false),
            },
            1 => match n {
                1..=31 => (v >> n, (v >> (n - 1)) & 1 != 0),
                32 => (0, v >> 31 != 0),
                _ => (0, false),
            },
            2 => match n {
                1..=31 => (((v as i32) >> n) as u32, (v >> (n - 1)) & 1 != 0),
                _ => (((v as i32) >> 31) as u32, v >> 31 != 0),
            },
            _ => {
                let g = n & 31;
                if g == 0 {
                    (v, v >> 31 != 0)
                } else {
                    (v.rotate_right(g), (v >> (g - 1)) & 1 != 0)
                }
            }
        }
    }

    /// Pone un registro; si es el contador de programa, salta.
    fn p(&mut self, n: usize, v: u32) {
        if n == 15 {
            self.pc = if self.cpsr & THUMB != 0 { v & !1 } else { v & !3 };
        } else {
            self.r[n] = v;
        }
    }

    /// Vuelve de una excepcion: recupera el estado guardado.
    fn recuperar_estado(&mut self) {
        let s = self.spsr();
        self.poner_cpsr(s);
    }

    /// Ejecuta una instruccion.
    pub fn paso<B: BusArm>(&mut self, b: &mut B) -> Evento {
        if self.rastro.is_none() {
            return self.paso_solo(b);
        }
        let aqui = self.pc;
        let e = self.paso_solo(b);
        let lado = if self.cpsr & THUMB != 0 { 2 } else { 4 };
        if self.pc != aqui.wrapping_add(lado) && self.pc != aqui.wrapping_add(lado ^ 6) {
            if let Some(r) = self.rastro.as_mut() {
                if !r.iter().rev().take(24).any(|s| *s == (aqui, self.pc)) {
                    if r.len() >= 400 {
                        r.pop_front();
                    }
                    r.push_back((aqui, self.pc));
                }
            }
        }
        e
    }

    fn paso_solo<B: BusArm>(&mut self, b: &mut B) -> Evento {
        if self.cpsr & THUMB != 0 {
            let aqui = self.pc;
            let i = b.leer16(aqui) as u32;
            self.pc = aqui.wrapping_add(2);
            self.r[15] = aqui.wrapping_add(4);
            self.corta(b, i)
        } else {
            let aqui = self.pc;
            let i = b.leer32(aqui);
            self.pc = aqui.wrapping_add(4);
            self.r[15] = aqui.wrapping_add(8);
            if i >> 28 != 14 && (i >> 28 == 15 || !self.cumple(i >> 28)) {
                if i >> 28 == 15 && self.v5 && (i >> 25) & 7 == 5 {
                    // BLX a una direccion: salta y pasa al juego corto.
                    let salto = (((i as i32) << 8) >> 6) as u32;
                    self.r[14] = self.pc;
                    self.cpsr |= THUMB;
                    self.pc = self.r[15].wrapping_add(salto).wrapping_add((i >> 23) & 2);
                }
                return Evento::Nada;
            }
            self.larga(b, i)
        }
    }

    fn larga<B: BusArm>(&mut self, b: &mut B, i: u32) -> Evento {
        let (rn, rd, rs, rm) = (((i >> 16) & 15) as usize, ((i >> 12) & 15) as usize, ((i >> 8) & 15) as usize, (i & 15) as usize);
        match (i >> 25) & 7 {
            0 | 1 => {
                if i & 0x0FFF_FFD0 == 0x012F_FF10 {
                    // BX y BLX con registro.
                    let dir = self.r[rm];
                    if i & 0x20 != 0 {
                        self.r[14] = self.pc;
                    }
                    self.saltar_a(dir);
                    return Evento::Nada;
                }
                if i & 0x0E00_0000 == 0 {
                    if i & 0x0FFF_0FF0 == 0x016F_0F10 {
                        self.p(rd, self.r[rm].leading_zeros());
                        return Evento::Nada;
                    }
                    if i & 0x0F90_0FF0 == 0x0100_0050 {
                        // Sumas y restas con tope (QADD, QSUB, QDADD, QDSUB).
                        let (x, mut y) = (self.r[rm] as i32 as i64, self.r[rn] as i32 as i64);
                        let op = (i >> 21) & 3;
                        if op & 2 != 0 {
                            let doble = y * 2;
                            if doble != doble.clamp(i32::MIN as i64, i32::MAX as i64) {
                                self.cpsr |= Q;
                            }
                            y = doble.clamp(i32::MIN as i64, i32::MAX as i64);
                        }
                        let r = if op & 1 != 0 { x - y } else { x + y };
                        let tope = r.clamp(i32::MIN as i64, i32::MAX as i64);
                        if tope != r {
                            self.cpsr |= Q;
                        }
                        self.p(rd, tope as u32);
                        return Evento::Nada;
                    }
                    if i & 0x0F90_0090 == 0x0100_0080 {
                        // Las multiplicaciones de mitades de 16 bits.
                        let mitad = |v: u32, alta: bool| (if alta { v >> 16 } else { v & 0xFFFF }) as i16 as i64;
                        let (x, y) = (i & 0x20 != 0, i & 0x40 != 0);
                        let (hi, lo) = (rn, rd);
                        match (i >> 21) & 3 {
                            0 => {
                                let m = (mitad(self.r[rm], x) * mitad(self.r[rs], y)) as u32;
                                let s = m.wrapping_add(self.r[lo]);
                                if (!(m ^ self.r[lo]) & (m ^ s)) & 0x8000_0000 != 0 {
                                    self.cpsr |= Q;
                                }
                                self.p(hi, s);
                            }
                            1 => {
                                let m = (((self.r[rm] as i32 as i64) * mitad(self.r[rs], y)) >> 16) as u32;
                                if x {
                                    self.p(hi, m);
                                } else {
                                    let s = m.wrapping_add(self.r[lo]);
                                    if (!(m ^ self.r[lo]) & (m ^ s)) & 0x8000_0000 != 0 {
                                        self.cpsr |= Q;
                                    }
                                    self.p(hi, s);
                                }
                            }
                            2 => {
                                let m = mitad(self.r[rm], x) * mitad(self.r[rs], y);
                                let s = (((self.r[hi] as u64) << 32) | self.r[lo] as u64).wrapping_add(m as u64);
                                self.p(lo, s as u32);
                                self.p(hi, (s >> 32) as u32);
                            }
                            _ => self.p(hi, (mitad(self.r[rm], x) * mitad(self.r[rs], y)) as u32),
                        }
                        return Evento::Nada;
                    }
                    if i & 0x0FC0_00F0 == 0x0000_0090 {
                        // MUL y MLA.
                        let mut m = self.r[rm].wrapping_mul(self.r[rs]);
                        if i & 0x0020_0000 != 0 {
                            m = m.wrapping_add(self.r[rd]);
                        }
                        if i & 0x0010_0000 != 0 {
                            self.nz(m);
                        }
                        self.p(rn, m);
                        return Evento::Nada;
                    }
                    if i & 0x0F80_00F0 == 0x0080_0090 {
                        // Las multiplicaciones de 64 bits.
                        let con_signo = i & 0x0040_0000 != 0;
                        let mut m = if con_signo { ((self.r[rm] as i32 as i64) * (self.r[rs] as i32 as i64)) as u64 } else { self.r[rm] as u64 * self.r[rs] as u64 };
                        if i & 0x0020_0000 != 0 {
                            m = m.wrapping_add(((self.r[rn] as u64) << 32) | self.r[rd] as u64);
                        }
                        if i & 0x0010_0000 != 0 {
                            self.marca(N, m >> 63 != 0);
                            self.marca(Z, m == 0);
                        }
                        self.p(rd, m as u32);
                        self.p(rn, (m >> 32) as u32);
                        return Evento::Nada;
                    }
                    if i & 0x0FB0_0FF0 == 0x0100_0090 {
                        // SWP: cambia un registro por una posicion de memoria.
                        let dir = self.r[rn];
                        if i & 0x0040_0000 != 0 {
                            let v = b.leer8(dir) as u32;
                            b.escribir8(dir, self.r[rm] as u8);
                            self.p(rd, v);
                        } else {
                            let v = b.leer32(dir & !3).rotate_right((dir & 3) * 8);
                            b.escribir32(dir & !3, self.r[rm]);
                            self.p(rd, v);
                        }
                        return Evento::Nada;
                    }
                    if i & 0x90 == 0x90 && i & 0x60 != 0 {
                        return self.medias(b, i);
                    }
                }
                if i & 0x0FBF_0FFF == 0x010F_0000 {
                    // MRS: lee el registro de estado.
                    let v = if i & 0x0040_0000 != 0 { self.spsr() } else { self.cpsr };
                    self.p(rd, v);
                    return Evento::Nada;
                }
                if i & 0x0DB0_F000 == 0x0120_F000 && (i & 0x0200_0000 != 0 || i & 0x0FF0 == 0) {
                    // MSR: escribe en el (los trozos que diga la mascara).
                    let v = if i & 0x0200_0000 != 0 { (i & 0xFF).rotate_right(((i >> 8) & 15) * 2) } else { self.r[rm] };
                    let mut mascara = 0u32;
                    for k in 0..4 {
                        if i & (0x10000 << k) != 0 {
                            mascara |= 0xFF << (k * 8);
                        }
                    }
                    if i & 0x0040_0000 != 0 {
                        let n = banco(self.cpsr);
                        self.spsr[n] = (self.spsr[n] & !mascara) | (v & mascara);
                    } else {
                        // En modo de usuario solo se tocan las marcas.
                        if self.cpsr & 0x1F == MODO_USR {
                            mascara &= 0xFF00_0000;
                        }
                        self.poner_cpsr((self.cpsr & !mascara) | (v & mascara));
                    }
                    return Evento::Nada;
                }
                // Las operaciones de cuentas y logica.
                let marcas = i & 0x0010_0000 != 0;
                let (op2, acarreo) = if i & 0x0200_0000 != 0 {
                    let giro = ((i >> 8) & 15) * 2;
                    let v = (i & 0xFF).rotate_right(giro);
                    (v, if giro == 0 { self.cpsr & C != 0 } else { v >> 31 != 0 })
                } else if i & 0x10 != 0 {
                    // Con el desplazamiento en un registro, el contador de
                    // programa se lee una instruccion mas alla.
                    let v = if rm == 15 { self.r[15].wrapping_add(4) } else { self.r[rm] };
                    self.desplazar((i >> 5) & 3, v, self.r[rs] & 0xFF, false)
                } else {
                    self.desplazar((i >> 5) & 3, self.r[rm], (i >> 7) & 31, true)
                };
                let a = if rn == 15 && i & 0x0200_0010 == 0x10 { self.r[15].wrapping_add(4) } else { self.r[rn] };
                let op = (i >> 21) & 15;
                let c = self.c();
                let logica = |s: &mut Arm, v: u32| {
                    if marcas {
                        s.nz(v);
                        s.marca(C, acarreo);
                    }
                    v
                };
                let (v, guarda) = match op {
                    0 => (logica(self, a & op2), true),
                    1 => (logica(self, a ^ op2), true),
                    2 => (self.restar(a, op2, 1, marcas), true),
                    3 => (self.restar(op2, a, 1, marcas), true),
                    4 => (self.sumar(a, op2, 0, marcas), true),
                    5 => (self.sumar(a, op2, c, marcas), true),
                    6 => (self.restar(a, op2, c, marcas), true),
                    7 => (self.restar(op2, a, c, marcas), true),
                    8 => (logica(self, a & op2), false),
                    9 => (logica(self, a ^ op2), false),
                    10 => (self.restar(a, op2, 1, true), false),
                    11 => (self.sumar(a, op2, 0, true), false),
                    12 => (logica(self, a | op2), true),
                    13 => (logica(self, op2), true),
                    14 => (logica(self, a & !op2), true),
                    _ => (logica(self, !op2), true),
                };
                if guarda {
                    if rd == 15 {
                        if marcas {
                            // Con las marcas y el contador de programa:
                            // es la vuelta de una excepcion.
                            self.recuperar_estado();
                        }
                        self.p(15, v);
                    } else {
                        self.r[rd] = v;
                    }
                }
                Evento::Nada
            }
            2 | 3 => {
                // LDR y STR.
                if i & 0x0200_0010 == 0x0200_0010 {
                    self.rarezas += 1;
                    return Evento::Nada;
                }
                let (antes, sube, byte, escribe_base, carga) = (i & 0x0100_0000 != 0, i & 0x0080_0000 != 0, i & 0x0040_0000 != 0, i & 0x0020_0000 != 0, i & 0x0010_0000 != 0);
                let salto = if i & 0x0200_0000 != 0 { self.desplazar((i >> 5) & 3, self.r[rm], (i >> 7) & 31, true).0 } else { i & 0xFFF };
                let base = self.r[rn];
                let con = if sube { base.wrapping_add(salto) } else { base.wrapping_sub(salto) };
                let dir = if antes { con } else { base };
                if carga {
                    let v = if byte { b.leer8(dir) as u32 } else { b.leer32(dir & !3).rotate_right((dir & 3) * 8) };
                    if (!antes || escribe_base) && rn != 15 {
                        self.r[rn] = con;
                    }
                    if rd == 15 {
                        if self.v5 {
                            self.saltar_a(v);
                        } else {
                            self.pc = v & !3;
                        }
                    } else {
                        self.r[rd] = v;
                    }
                } else {
                    let v = if rd == 15 { self.r[15].wrapping_add(4) } else { self.r[rd] };
                    if byte {
                        b.escribir8(dir, v as u8);
                    } else {
                        b.escribir32(dir & !3, v);
                    }
                    if (!antes || escribe_base) && rn != 15 {
                        self.r[rn] = con;
                    }
                }
                Evento::Nada
            }
            4 => {
                // LDM y STM: varios registros de una vez.
                let (antes, sube, especial, escribe_base, carga) = (i & 0x0100_0000 != 0, i & 0x0080_0000 != 0, i & 0x0040_0000 != 0, i & 0x0020_0000 != 0, i & 0x0010_0000 != 0);
                let lista = i & 0xFFFF;
                let cuantos = lista.count_ones();
                let base = self.r[rn];
                let fin = if sube { base.wrapping_add(cuantos * 4) } else { base.wrapping_sub(cuantos * 4) };
                // Siempre de la direccion mas baja a la mas alta.
                let mut dir = if sube { base } else { fin };
                if antes == sube {
                    dir = dir.wrapping_add(4);
                }
                // Con el bit especial y sin el contador de programa, se
                // usan los registros del modo normal.
                let de_usuario = especial && !(carga && lista & 0x8000 != 0);
                // La base se actualiza antes de nada: si al cargar se
                // vuelve de una excepcion, es la de este modo la que cambia.
                if escribe_base && !(carga && lista & (1 << rn) != 0) {
                    self.r[rn] = fin;
                }
                let modo = self.cpsr;
                if de_usuario {
                    self.poner_cpsr((modo & !0x1F) | MODO_SYS);
                }
                let mut primero = true;
                for n in 0..16 {
                    if lista & (1 << n) == 0 {
                        continue;
                    }
                    if carga {
                        let v = b.leer32(dir & !3);
                        if n == 15 {
                            if especial {
                                self.recuperar_estado();
                            }
                            if self.v5 && !especial {
                                self.saltar_a(v);
                            } else {
                                self.p(15, v);
                            }
                        } else {
                            self.r[n] = v;
                        }
                    } else {
                        let v = match n {
                            15 => self.r[15].wrapping_add(4),
                            _ if n == rn && !de_usuario => {
                                if primero {
                                    base
                                } else {
                                    fin
                                }
                            }
                            _ => self.r[n],
                        };
                        b.escribir32(dir & !3, v);
                    }
                    primero = false;
                    dir = dir.wrapping_add(4);
                }
                if de_usuario {
                    self.poner_cpsr(modo);
                }
                Evento::Nada
            }
            5 => {
                let salto = (((i as i32) << 8) >> 6) as u32;
                if i & 0x0100_0000 != 0 {
                    self.r[14] = self.pc;
                }
                self.pc = self.r[15].wrapping_add(salto);
                Evento::Nada
            }
            7 if i & 0x0100_0000 != 0 => Evento::Swi((i >> 16) & 0xFF),
            7 if i & 0x10 != 0 => {
                // MRC y MCR: el coprocesador de control.
                let (cn, cm, op2) = ((i >> 16) & 15, i & 15, (i >> 5) & 7);
                if (i >> 8) & 15 == 15 {
                    if i & 0x0010_0000 != 0 {
                        let v = b.cop_leer(cn, cm, op2);
                        if rd != 15 {
                            self.r[rd] = v;
                        }
                    } else {
                        b.cop_escribir(cn, cm, op2, self.r[rd]);
                    }
                }
                Evento::Nada
            }
            _ => {
                self.rarezas += 1;
                Evento::Nada
            }
        }
    }

    /// Las cargas y guardados de medias palabras y con signo (y, en el
    /// ARM9, de dos palabras).
    fn medias<B: BusArm>(&mut self, b: &mut B, i: u32) -> Evento {
        let (rn, rd, rm) = (((i >> 16) & 15) as usize, ((i >> 12) & 15) as usize, (i & 15) as usize);
        let (antes, sube, escribe_base, carga) = (i & 0x0100_0000 != 0, i & 0x0080_0000 != 0, i & 0x0020_0000 != 0, i & 0x0010_0000 != 0);
        let salto = if i & 0x0040_0000 != 0 { ((i >> 4) & 0xF0) | (i & 15) } else { self.r[rm] };
        let base = self.r[rn];
        let con = if sube { base.wrapping_add(salto) } else { base.wrapping_sub(salto) };
        let dir = if antes { con } else { base };
        let escribir_base = (!antes || escribe_base) && rn != 15;
        match ((i >> 5) & 3, carga) {
            (1, true) => {
                let v = b.leer16(dir & !1) as u32;
                if escribir_base {
                    self.r[rn] = con;
                }
                self.p(rd, v);
            }
            (2, true) => {
                let v = b.leer8(dir) as i8 as i32 as u32;
                if escribir_base {
                    self.r[rn] = con;
                }
                self.p(rd, v);
            }
            (3, true) => {
                let v = b.leer16(dir & !1) as i16 as i32 as u32;
                if escribir_base {
                    self.r[rn] = con;
                }
                self.p(rd, v);
            }
            (1, false) => {
                b.escribir16(dir & !1, self.r[rd] as u16);
                if escribir_base {
                    self.r[rn] = con;
                }
            }
            (2, false) => {
                // LDRD: dos registros seguidos.
                let (x, y) = (b.leer32(dir & !3), b.leer32((dir & !3).wrapping_add(4)));
                if escribir_base {
                    self.r[rn] = con;
                }
                self.r[rd & 14] = x;
                self.p((rd & 14) + 1, y);
            }
            _ => {
                b.escribir32(dir & !3, self.r[rd & 14]);
                b.escribir32((dir & !3).wrapping_add(4), self.r[(rd & 14) + 1]);
                if escribir_base {
                    self.r[rn] = con;
                }
            }
        }
        Evento::Nada
    }

    /// Una instruccion del juego corto (Thumb).
    fn corta<B: BusArm>(&mut self, b: &mut B, i: u32) -> Evento {
        let (rd, rs) = ((i & 7) as usize, ((i >> 3) & 7) as usize);
        match i >> 11 {
            0..=2 => {
                // Desplazamientos con el cuanto escrito.
                let (v, c) = self.desplazar(i >> 11, self.r[rs], (i >> 6) & 31, true);
                self.r[rd] = v;
                self.nz(v);
                self.marca(C, c);
            }
            3 => {
                let x = if i & 0x400 != 0 { (i >> 6) & 7 } else { self.r[((i >> 6) & 7) as usize] };
                self.r[rd] = if i & 0x200 != 0 { self.restar(self.r[rs], x, 1, true) } else { self.sumar(self.r[rs], x, 0, true) };
            }
            4..=7 => {
                let (reg, inm) = (((i >> 8) & 7) as usize, i & 0xFF);
                match (i >> 11) & 3 {
                    0 => {
                        self.r[reg] = inm;
                        self.nz(inm);
                    }
                    1 => {
                        self.restar(self.r[reg], inm, 1, true);
                    }
                    2 => self.r[reg] = self.sumar(self.r[reg], inm, 0, true),
                    _ => self.r[reg] = self.restar(self.r[reg], inm, 1, true),
                }
            }
            8 => {
                if i & 0x400 == 0 {
                    // Las dieciseis operaciones entre registros bajos.
                    let (a, x) = (self.r[rd], self.r[rs]);
                    let c = self.c();
                    let con_despl = |s: &mut Arm, tipo: u32| {
                        let (v, c) = s.desplazar(tipo, a, x & 0xFF, false);
                        s.nz(v);
                        s.marca(C, c);
                        v
                    };
                    match (i >> 6) & 15 {
                        0 => {
                            self.r[rd] = a & x;
                            self.nz(a & x);
                        }
                        1 => {
                            self.r[rd] = a ^ x;
                            self.nz(a ^ x);
                        }
                        2 => self.r[rd] = con_despl(self, 0),
                        3 => self.r[rd] = con_despl(self, 1),
                        4 => self.r[rd] = con_despl(self, 2),
                        5 => self.r[rd] = self.sumar(a, x, c, true),
                        6 => self.r[rd] = self.restar(a, x, c, true),
                        7 => self.r[rd] = con_despl(self, 3),
                        8 => self.nz(a & x),
                        9 => self.r[rd] = self.restar(0, x, 1, true),
                        10 => {
                            self.restar(a, x, 1, true);
                        }
                        11 => {
                            self.sumar(a, x, 0, true);
                        }
                        12 => {
                            self.r[rd] = a | x;
                            self.nz(a | x);
                        }
                        13 => {
                            self.r[rd] = a.wrapping_mul(x);
                            self.nz(self.r[rd]);
                        }
                        14 => {
                            self.r[rd] = a & !x;
                            self.nz(a & !x);
                        }
                        _ => {
                            self.r[rd] = !x;
                            self.nz(!x);
                        }
                    }
                } else {
                    // Con los registros altos, y los saltos por registro.
                    let (d, s) = (rd | ((i >> 4) & 8) as usize, ((i >> 3) & 15) as usize);
                    let x = self.r[s];
                    match (i >> 8) & 3 {
                        0 => self.p(d, self.r[d].wrapping_add(x)),
                        1 => {
                            self.restar(self.r[d], x, 1, true);
                        }
                        2 => self.p(d, x),
                        _ => {
                            if i & 0x80 != 0 {
                                self.r[14] = self.pc | 1;
                            }
                            self.saltar_a(x);
                        }
                    }
                }
            }
            9 => {
                // Una constante que va cerca del programa.
                let dir = (self.r[15] & !2).wrapping_add((i & 0xFF) << 2);
                self.r[((i >> 8) & 7) as usize] = b.leer32(dir);
            }
            10 | 11 => {
                let dir = self.r[rs].wrapping_add(self.r[((i >> 6) & 7) as usize]);
                match (i >> 9) & 7 {
                    0 => b.escribir32(dir & !3, self.r[rd]),
                    1 => b.escribir16(dir & !1, self.r[rd] as u16),
                    2 => b.escribir8(dir, self.r[rd] as u8),
                    3 => self.r[rd] = b.leer8(dir) as i8 as i32 as u32,
                    4 => self.r[rd] = b.leer32(dir & !3).rotate_right((dir & 3) * 8),
                    5 => self.r[rd] = b.leer16(dir & !1) as u32,
                    6 => self.r[rd] = b.leer8(dir) as u32,
                    _ => self.r[rd] = b.leer16(dir & !1) as i16 as i32 as u32,
                }
            }
            12..=15 => {
                let byte = i & 0x1000 != 0;
                let dir = self.r[rs].wrapping_add(((i >> 6) & 31) << if byte { 0 } else { 2 });
                match (i & 0x800 != 0, byte) {
                    (false, false) => b.escribir32(dir & !3, self.r[rd]),
                    (true, false) => self.r[rd] = b.leer32(dir & !3).rotate_right((dir & 3) * 8),
                    (false, true) => b.escribir8(dir, self.r[rd] as u8),
                    (true, true) => self.r[rd] = b.leer8(dir) as u32,
                }
            }
            16 | 17 => {
                let dir = self.r[rs].wrapping_add(((i >> 6) & 31) << 1);
                if i & 0x800 != 0 {
                    self.r[rd] = b.leer16(dir & !1) as u32;
                } else {
                    b.escribir16(dir & !1, self.r[rd] as u16);
                }
            }
            18 | 19 => {
                let (reg, dir) = (((i >> 8) & 7) as usize, self.r[13].wrapping_add((i & 0xFF) << 2));
                if i & 0x800 != 0 {
                    self.r[reg] = b.leer32(dir & !3);
                } else {
                    b.escribir32(dir & !3, self.r[reg]);
                }
            }
            20 | 21 => {
                let base = if i & 0x800 != 0 { self.r[13] } else { self.r[15] & !2 };
                self.r[((i >> 8) & 7) as usize] = base.wrapping_add((i & 0xFF) << 2);
            }
            22 | 23 => {
                if i & 0x0F00 == 0 {
                    let n = (i & 0x7F) << 2;
                    self.r[13] = if i & 0x80 != 0 { self.r[13].wrapping_sub(n) } else { self.r[13].wrapping_add(n) };
                } else if i & 0x0600 == 0x0400 {
                    // PUSH y POP, con la vuelta si se pide.
                    let (lista, extra) = (i & 0xFF, i & 0x100 != 0);
                    if i & 0x800 != 0 {
                        let mut dir = self.r[13];
                        for n in 0..8 {
                            if lista & (1 << n) != 0 {
                                self.r[n] = b.leer32(dir & !3);
                                dir = dir.wrapping_add(4);
                            }
                        }
                        if extra {
                            let v = b.leer32(dir & !3);
                            dir = dir.wrapping_add(4);
                            if self.v5 {
                                self.saltar_a(v);
                            } else {
                                self.pc = v & !1;
                            }
                        }
                        self.r[13] = dir;
                    } else {
                        let mut dir = self.r[13].wrapping_sub((lista.count_ones() + extra as u32) * 4);
                        self.r[13] = dir;
                        for n in 0..8 {
                            if lista & (1 << n) != 0 {
                                b.escribir32(dir & !3, self.r[n]);
                                dir = dir.wrapping_add(4);
                            }
                        }
                        if extra {
                            b.escribir32(dir & !3, self.r[14]);
                        }
                    }
                } else {
                    self.rarezas += 1;
                }
            }
            24 | 25 => {
                let (base, lista) = (((i >> 8) & 7) as usize, i & 0xFF);
                let mut dir = self.r[base];
                for n in 0..8 {
                    if lista & (1 << n) != 0 {
                        if i & 0x800 != 0 {
                            self.r[n] = b.leer32(dir & !3);
                        } else {
                            b.escribir32(dir & !3, self.r[n]);
                        }
                        dir = dir.wrapping_add(4);
                    }
                }
                if i & 0x800 == 0 || lista & (1 << base) == 0 {
                    self.r[base] = dir;
                }
            }
            26 | 27 => {
                let cond = (i >> 8) & 15;
                if cond == 15 {
                    return Evento::Swi(i & 0xFF);
                }
                if cond < 14 && self.cumple(cond) {
                    self.pc = self.r[15].wrapping_add(((i as i8) as i32 as u32) << 1);
                }
            }
            28 => self.pc = self.r[15].wrapping_add((((i as i32) << 21) >> 20) as u32),
            30 => self.r[14] = self.r[15].wrapping_add((((i as i32) << 21) >> 9) as u32),
            29 | 31 => {
                // La segunda mitad de una llamada: salta y deja la vuelta.
                let destino = self.r[14].wrapping_add((i & 0x7FF) << 1);
                self.r[14] = self.pc | 1;
                if i >> 11 == 29 {
                    self.cpsr &= !THUMB;
                    self.pc = destino & !3;
                } else {
                    self.pc = destino & !1;
                }
            }
            _ => self.rarezas += 1,
        }
        Evento::Nada
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    pub struct Ram(pub Vec<u8>);
    impl BusArm for Ram {
        fn leer8(&mut self, d: u32) -> u8 {
            self.0[d as usize % self.0.len()]
        }
        fn leer16(&mut self, d: u32) -> u16 {
            self.leer8(d) as u16 | ((self.leer8(d + 1) as u16) << 8)
        }
        fn leer32(&mut self, d: u32) -> u32 {
            self.leer16(d) as u32 | ((self.leer16(d + 2) as u32) << 16)
        }
        fn escribir8(&mut self, d: u32, v: u8) {
            let n = self.0.len();
            self.0[d as usize % n] = v;
        }
        fn escribir16(&mut self, d: u32, v: u16) {
            self.escribir8(d, v as u8);
            self.escribir8(d + 1, (v >> 8) as u8);
        }
        fn escribir32(&mut self, d: u32, v: u32) {
            self.escribir16(d, v as u16);
            self.escribir16(d + 2, (v >> 16) as u16);
        }
    }

    /// Corre un programa de instrucciones largas puesto en 0x100.
    fn correr(programa: &[u32], pasos: usize) -> (Arm, Ram) {
        let mut m = Ram(vec![0; 0x4000]);
        for (k, w) in programa.iter().enumerate() {
            m.escribir32(0x100 + k as u32 * 4, *w);
        }
        let mut c = Arm::nuevo(true);
        c.pc = 0x100;
        c.r[13] = 0x3000;
        for _ in 0..pasos {
            c.paso(&mut m);
        }
        (c, m)
    }

    #[test]
    fn cuentas_marcas_y_desplazamientos() {
        let p = [
            0xE3A0_0005, // mov r0, #5
            0xE3A0_1003, // mov r1, #3
            0xE050_2001, // subs r2, r0, r1     -> 2, acarreo
            0xE051_3000, // subs r3, r1, r0     -> -2, negativo, sin acarreo
            0xE0A0_4001, // adc r4, r0, r1      -> 8 (sin acarreo)
            0xE1A0_5200, // mov r5, r0, lsl #4  -> 0x50
            0xE1A0_61C3, // mov r6, r3, asr #3  -> -1
            0xE3E0_7000, // mvn r7, #0
            0xE097_8007, // adds r8, r7, r7     -> -2, con acarreo
            0xE0A0_9000, // adc r9, r0, r0      -> 11
            0xE1B0_A0A0, // movs r10, r0, lsr #1 -> 2, acarreo
            0xE1A0_B06A, // mov r11, r10, rrx   -> 0x80000001
            0xE3A0_C4FF, // mov r12, #0xFF000000
            0xE16F_CF1C, // clz r12, r12 -> 0
        ];
        let (c, _) = correr(&p, p.len());
        assert_eq!((c.r[2], c.r[3], c.r[4], c.r[5], c.r[6]), (2, 0xFFFF_FFFE, 8, 0x50, 0xFFFF_FFFF));
        assert_eq!((c.r[8], c.r[9], c.r[10], c.r[11], c.r[12]), (0xFFFF_FFFE, 11, 2, 0x8000_0001, 0));
    }

    #[test]
    fn saltos_condiciones_y_pila() {
        let p = [
            0xE3A0_0000, // mov r0, #0
            0xE3A0_1004, // mov r1, #4
            0xE080_0001, // bucle: add r0, r0, r1
            0xE251_1001, // subs r1, r1, #1
            0x1AFF_FFFC, // bne bucle
            0xEB00_0002, // bl funcion (dos instrucciones mas alla de la siguiente)
            0xE3A0_7001, // mov r7, #1
            0xEAFF_FFFE, // b . (se queda)
            0,
            0xE92D_4003, // funcion: push {r0, r1, lr}
            0xE3A0_0063, // mov r0, #99
            0xE58D_0000, // str r0, [sp]
            0xE8BD_8003, // pop {r0, r1, pc}
        ];
        let (c, mut m) = correr(&p, 40);
        assert_eq!((c.r[0], c.r[1], c.r[7], c.r[13]), (99, 0, 1, 0x3000));
        assert_eq!(m.leer32(0x2FFC), 0x118);
        assert_eq!(c.pc, 0x11C);
    }

    #[test]
    fn memoria_multiplicaciones_y_estado() {
        let p = [
            0xE3A0_0A02, // mov r0, #0x2000
            0xE3E0_1000, // mvn r1, #0
            0xE5C0_1001, // strb r1, [r0, #1]
            0xE1C0_10B4, // strh r1, [r0, #4]
            0xE5B0_2000, // ldr r2, [r0, #0]!     -> 0x0000FF00
            0xE1D0_30F4, // ldrsh r3, [r0, #4]    -> -1
            0xE1D0_40D1, // ldrsb r4, [r0, #1]    -> -1
            0xE490_5008, // ldr r5, [r0], #8      -> 0xFF00, r0 = 0x2008
            0xE3A0_6007, // mov r6, #7
            0xE006_0696, // mul r6, r6, r6        -> 49
            0xE0C9_8691, // smull r8, r9, r1, r6  -> -49
            0xE10F_A000, // mrs r10, cpsr
            0xE3CA_A01F, // bic r10, r10, #0x1F
            0xE38A_A012, // orr r10, r10, #0x12 (modo de interrupcion)
            0xE129_F00A, // msr cpsr_fc, r10
            0xE3A0_DA01, // mov sp, #0x1000 (la pila de ese modo)
        ];
        let (mut c, _) = correr(&p, p.len());
        assert_eq!((c.r[2], c.r[3], c.r[4], c.r[5], c.r[0]), (0xFF00, 0xFFFF_FFFF, 0xFFFF_FFFF, 0xFF00, 0x2008));
        assert_eq!((c.r[6], c.r[8], c.r[9]), (49, (-49i32) as u32, 0xFFFF_FFFF));
        // Cada modo, su pila.
        assert_eq!((c.cpsr & 0x1F, c.r[13]), (MODO_IRQ, 0x1000));
        c.poner_cpsr((c.cpsr & !0x1F) | MODO_SYS);
        assert_eq!(c.r[13], 0x3000);
    }

    #[test]
    fn el_juego_corto_y_el_cambio_entre_los_dos() {
        let mut m = Ram(vec![0; 0x4000]);
        // En largo: carga la direccion (con el bit bajo puesto) y salta.
        for (k, w) in [0xE3A0_0C02u32, 0xE380_0001, 0xE12F_FF10].iter().enumerate() {
            m.escribir32(0x100 + k as u32 * 4, *w);
        }
        // En corto, en 0x200.
        let corto: [u16; 12] = [
            0x2005, // mov r0, #5
            0x2103, // mov r1, #3
            0x1A42, // sub r2, r0, r1
            0x0093, // lsl r3, r2, #2      -> 8
            0x4348, // mul r0, r1          -> 15
            0xB403, // push {r0, r1}
            0xBC0C, // pop {r2, r3}        -> 15, 3
            0xF000, // bl +4 (primera mitad)
            0xF802, // (segunda): a 0x216
            0x2707, // mov r7, #7 (a la vuelta)
            0xE7FE, // b .
            0x4770, // 0x216: bx lr
        ];
        for (k, w) in corto.iter().enumerate() {
            m.escribir16(0x200 + k as u32 * 2, *w);
        }
        let mut c = Arm::nuevo(false);
        c.pc = 0x100;
        c.r[13] = 0x3000;
        for _ in 0..16 {
            c.paso(&mut m);
        }
        assert!(c.cpsr & THUMB != 0);
        assert_eq!((c.r[0], c.r[2], c.r[3], c.r[7]), (15, 15, 3, 7));
        assert_eq!(c.r[14], 0x213);
        assert_eq!(c.r[13], 0x3000);
        // Una llamada al sistema se devuelve, no se ejecuta.
        m.escribir16(0x300, 0xDF06);
        c.pc = 0x300;
        assert_eq!(c.paso(&mut m), Evento::Swi(6));
    }

    #[test]
    fn la_interrupcion_entra_y_vuelve() {
        // El programa: un bucle. El manejador (en 0x18): r5 += 1 y vuelve.
        let mut m = Ram(vec![0; 0x4000]);
        m.escribir32(0x100, 0xEAFF_FFFE);
        m.escribir32(0x18, 0xE285_5001);
        m.escribir32(0x1C, 0xE25E_F004); // subs pc, lr, #4
        let mut c = Arm::nuevo(false);
        c.pc = 0x100;
        c.poner_pila(MODO_IRQ, 0x2000);
        c.paso(&mut m);
        assert!(c.admite_irq());
        c.irq(0x18);
        assert_eq!((c.cpsr & 0x1F, c.r[13]), (MODO_IRQ, 0x2000));
        assert!(!c.admite_irq());
        c.paso(&mut m);
        c.paso(&mut m);
        assert_eq!((c.r[5], c.pc, c.cpsr & 0x1F), (1, 0x100, MODO_SYS));
        assert!(c.admite_irq());
        // Volviendo con `ldmfd sp!, {r0, pc}^`, la pila que se mueve es la
        // del modo de interrupcion, no la del modo al que se vuelve.
        m.escribir32(0x18, 0xE8FD_8001);
        m.escribir32(0x1FF8, 0x77);
        m.escribir32(0x1FFC, 0x100);
        c.r[13] = 0x3000;
        c.irq(0x18);
        c.r[13] = 0x1FF8;
        c.paso(&mut m);
        assert_eq!((c.r[0], c.pc, c.cpsr & 0x1F, c.r[13]), (0x77, 0x100, MODO_SYS, 0x3000));
        c.poner_cpsr((c.cpsr & !0x1F) | MODO_IRQ);
        assert_eq!(c.r[13], 0x2000);
    }
}
