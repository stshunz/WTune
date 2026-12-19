//! El HuC6280 de Hudson: la CPU de la PC Engine (TurboGrafx-16). Es un 65C02
//! (el 6502 con las instrucciones que le anadieron Western Design y
//! Rockwell) con cosas propias: ocho registros que dicen que pagina de 8 KB
//! de la memoria fisica va en cada octavo del mapa (TAM, TMA), copias de
//! bloques (TII, TDD, TIN, TIA, TAI), TST, intercambios entre registros
//! (SAX, SAY, SXY) y dos velocidades de reloj (CSL, CSH).
//!
//! La pagina cero esta en 0x2000 y la pila en 0x2100. El mapa de paginas lo
//! lleva quien implementa `BusHuc`: la CPU le pide direcciones de 16 bits y
//! le avisa de los cambios de los registros de pagina.

pub trait BusHuc {
    fn leer(&mut self, dir: u16) -> u8;
    fn escribir(&mut self, dir: u16, valor: u8);
    /// TAM y TMA: poner y leer un registro de pagina.
    fn poner_pagina(&mut self, registro: usize, pagina: u8);
    fn pagina(&self, registro: usize) -> u8;
}

const C: u8 = 0x01;
const Z: u8 = 0x02;
const I: u8 = 0x04;
const D: u8 = 0x08;
const B: u8 = 0x10;
const T: u8 = 0x20;
const V: u8 = 0x40;
const N: u8 = 0x80;

const ZP: u16 = 0x2000;
const PILA: u16 = 0x2100;

#[derive(Clone, Debug)]
pub struct Huc6280 {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub s: u8,
    pub p: u8,
    pub pc: u16,
    /// Si va con el reloj lento (un cuarto del rapido).
    pub lenta: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum M {
    Inm,
    Zp,
    Zpx,
    Zpy,
    Abs,
    Abx,
    Aby,
    Izx,
    Izy,
    Iz,
}

impl Huc6280 {
    pub fn nuevo() -> Huc6280 {
        Huc6280 { a: 0, x: 0, y: 0, s: 0xFF, p: I, pc: 0, lenta: true }
    }

    pub fn interrupciones_permitidas(&self) -> bool {
        self.p & I == 0
    }

    fn nz(&mut self, v: u8) {
        self.p = (self.p & !(N | Z)) | (v & N) | if v == 0 { Z } else { 0 };
    }
    fn bandera(&mut self, cual: u8, puesta: bool) {
        if puesta {
            self.p |= cual;
        } else {
            self.p &= !cual;
        }
    }
    fn meter<Bu: BusHuc>(&mut self, m: &mut Bu, v: u8) {
        m.escribir(PILA | self.s as u16, v);
        self.s = self.s.wrapping_sub(1);
    }
    fn sacar<Bu: BusHuc>(&mut self, m: &mut Bu) -> u8 {
        self.s = self.s.wrapping_add(1);
        m.leer(PILA | self.s as u16)
    }
    fn traer<Bu: BusHuc>(&mut self, m: &mut Bu) -> u8 {
        let v = m.leer(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }
    fn traer16<Bu: BusHuc>(&mut self, m: &mut Bu) -> u16 {
        let lo = self.traer(m) as u16;
        lo | (self.traer(m) as u16) << 8
    }
    fn zp16<Bu: BusHuc>(m: &mut Bu, z: u8) -> u16 {
        m.leer(ZP | z as u16) as u16 | (m.leer(ZP | z.wrapping_add(1) as u16) as u16) << 8
    }

    fn dir<Bu: BusHuc>(&mut self, m: &mut Bu, modo: M) -> u16 {
        match modo {
            M::Inm => {
                let d = self.pc;
                self.pc = self.pc.wrapping_add(1);
                d
            }
            M::Zp => ZP | self.traer(m) as u16,
            M::Zpx => ZP | self.traer(m).wrapping_add(self.x) as u16,
            M::Zpy => ZP | self.traer(m).wrapping_add(self.y) as u16,
            M::Abs => self.traer16(m),
            M::Abx => self.traer16(m).wrapping_add(self.x as u16),
            M::Aby => self.traer16(m).wrapping_add(self.y as u16),
            M::Izx => {
                let z = self.traer(m).wrapping_add(self.x);
                Self::zp16(m, z)
            }
            M::Izy => {
                let z = self.traer(m);
                Self::zp16(m, z).wrapping_add(self.y as u16)
            }
            M::Iz => {
                let z = self.traer(m);
                Self::zp16(m, z)
            }
        }
    }

    fn adc(&mut self, v: u8) {
        let c = (self.p & C) as u16;
        if self.p & D != 0 {
            let mut lo = (self.a & 0x0F) as u16 + (v & 0x0F) as u16 + c;
            let mut hi = (self.a >> 4) as u16 + (v >> 4) as u16;
            if lo > 9 {
                lo += 6;
                hi += 1;
            }
            if hi > 9 {
                hi += 6;
            }
            self.bandera(C, hi > 15);
            self.a = ((hi << 4) | (lo & 0x0F)) as u8;
            self.nz(self.a);
        } else {
            let r = self.a as u16 + v as u16 + c;
            self.bandera(C, r > 0xFF);
            self.bandera(V, (!(self.a ^ v) & (self.a ^ r as u8)) & 0x80 != 0);
            self.a = r as u8;
            self.nz(self.a);
        }
    }

    fn sbc(&mut self, v: u8) {
        if self.p & D != 0 {
            let c = 1 - (self.p & C) as i16;
            let bin = self.a as i16 - v as i16 - c;
            let mut lo = (self.a & 0x0F) as i16 - (v & 0x0F) as i16 - c;
            let mut hi = (self.a >> 4) as i16 - (v >> 4) as i16;
            if lo < 0 {
                lo += 10;
                hi -= 1;
            }
            if hi < 0 {
                hi += 10;
            }
            self.bandera(C, bin >= 0);
            self.a = (((hi << 4) | (lo & 0x0F)) & 0xFF) as u8;
            self.nz(self.a);
        } else {
            self.adc(!v);
        }
    }

    fn comparar(&mut self, r: u8, v: u8) {
        self.bandera(C, r >= v);
        self.nz(r.wrapping_sub(v));
    }

    /// Atiende una interrupcion por el vector que se le diga.
    pub fn interrumpir<Bu: BusHuc>(&mut self, m: &mut Bu, vector: u16) -> u32 {
        self.meter(m, (self.pc >> 8) as u8);
        self.meter(m, self.pc as u8);
        self.meter(m, self.p & !B);
        self.p = (self.p | I) & !(D | T);
        self.pc = m.leer(vector) as u16 | (m.leer(vector.wrapping_add(1)) as u16) << 8;
        8
    }

    /// Una copia de bloque: origen, destino y largo, y cuanto se mueve cada
    /// uno a cada byte (el alternado de TIA y TAI va por `alterna`).
    fn bloque<Bu: BusHuc>(&mut self, m: &mut Bu, paso_origen: i32, paso_destino: i32, alterna: u8) -> u32 {
        let mut origen = self.traer16(m);
        let mut destino = self.traer16(m);
        let largo = self.traer16(m);
        let n = if largo == 0 { 0x10000u32 } else { largo as u32 };
        for i in 0..n {
            let v = m.leer(origen);
            m.escribir(destino, v);
            let par = i & 1 == 0;
            match alterna {
                // TIA: el destino va y vuelve entre dos direcciones.
                1 => {
                    origen = origen.wrapping_add(1);
                    destino = if par { destino.wrapping_add(1) } else { destino.wrapping_sub(1) };
                }
                // TAI: lo mismo con el origen.
                2 => {
                    destino = destino.wrapping_add(1);
                    origen = if par { origen.wrapping_add(1) } else { origen.wrapping_sub(1) };
                }
                _ => {
                    origen = origen.wrapping_add(paso_origen as u16);
                    destino = destino.wrapping_add(paso_destino as u16);
                }
            }
        }
        17 + 6 * n
    }

    /// Ejecuta una instruccion. Devuelve los ciclos del reloj rapido que ha
    /// gastado (con el lento, cada ciclo vale por cuatro).
    pub fn paso<Bu: BusHuc>(&mut self, m: &mut Bu) -> u32 {
        let op = self.traer(m);
        let ciclos = self.ejecutar(m, op);
        if self.lenta {
            ciclos * 4
        } else {
            ciclos
        }
    }

    fn ejecutar<Bu: BusHuc>(&mut self, m: &mut Bu, op: u8) -> u32 {
        use M::*;
        // El modo de las instrucciones de la ALU y de carga, por su columna.
        let modo_alu = |op: u8| match op & 0x1F {
            0x01 => Izx,
            0x05 => Zp,
            0x09 => Inm,
            0x0D => Abs,
            0x11 => Izy,
            0x12 => Iz,
            0x15 => Zpx,
            0x19 => Aby,
            _ => Abx,
        };
        let coste = |modo: M| match modo {
            Inm => 2,
            Zp | Zpx | Zpy => 4,
            Abs | Abx | Aby => 5,
            _ => 7,
        };
        macro_rules! rama {
            ($cond:expr) => {{
                let salto = self.traer(m) as i8;
                if $cond {
                    self.pc = self.pc.wrapping_add(salto as u16);
                    4
                } else {
                    2
                }
            }};
        }
        macro_rules! cambiar {
            ($modo:expr, $f:expr) => {{
                let d = self.dir(m, $modo);
                let v = m.leer(d);
                let r = $f(self, v);
                m.escribir(d, r);
                coste($modo) + 2
            }};
        }
        let asl = |c: &mut Huc6280, v: u8| {
            c.bandera(C, v & 0x80 != 0);
            let r = v << 1;
            c.nz(r);
            r
        };
        let lsr = |c: &mut Huc6280, v: u8| {
            c.bandera(C, v & 1 != 0);
            let r = v >> 1;
            c.nz(r);
            r
        };
        let rol = |c: &mut Huc6280, v: u8| {
            let r = (v << 1) | (c.p & C);
            c.bandera(C, v & 0x80 != 0);
            c.nz(r);
            r
        };
        let ror = |c: &mut Huc6280, v: u8| {
            let r = (v >> 1) | ((c.p & C) << 7);
            c.bandera(C, v & 1 != 0);
            c.nz(r);
            r
        };
        let inc = |c: &mut Huc6280, v: u8| {
            let r = v.wrapping_add(1);
            c.nz(r);
            r
        };
        let dec = |c: &mut Huc6280, v: u8| {
            let r = v.wrapping_sub(1);
            c.nz(r);
            r
        };
        match op {
            // --- la ALU: ORA AND EOR ADC (STA) LDA CMP SBC ---
            0x01 | 0x05 | 0x09 | 0x0D | 0x11 | 0x12 | 0x15 | 0x19 | 0x1D => {
                let modo = modo_alu(op);
                let d = self.dir(m, modo);
                self.a |= m.leer(d);
                self.nz(self.a);
                coste(modo)
            }
            0x21 | 0x25 | 0x29 | 0x2D | 0x31 | 0x32 | 0x35 | 0x39 | 0x3D => {
                let modo = modo_alu(op);
                let d = self.dir(m, modo);
                self.a &= m.leer(d);
                self.nz(self.a);
                coste(modo)
            }
            0x41 | 0x45 | 0x49 | 0x4D | 0x51 | 0x52 | 0x55 | 0x59 | 0x5D => {
                let modo = modo_alu(op);
                let d = self.dir(m, modo);
                self.a ^= m.leer(d);
                self.nz(self.a);
                coste(modo)
            }
            0x61 | 0x65 | 0x69 | 0x6D | 0x71 | 0x72 | 0x75 | 0x79 | 0x7D => {
                let modo = modo_alu(op);
                let d = self.dir(m, modo);
                let v = m.leer(d);
                self.adc(v);
                coste(modo)
            }
            0x81 | 0x85 | 0x8D | 0x91 | 0x92 | 0x95 | 0x99 | 0x9D => {
                let modo = modo_alu(op);
                let d = self.dir(m, modo);
                m.escribir(d, self.a);
                coste(modo)
            }
            0xA1 | 0xA5 | 0xA9 | 0xAD | 0xB1 | 0xB2 | 0xB5 | 0xB9 | 0xBD => {
                let modo = modo_alu(op);
                let d = self.dir(m, modo);
                self.a = m.leer(d);
                self.nz(self.a);
                coste(modo)
            }
            0xC1 | 0xC5 | 0xC9 | 0xCD | 0xD1 | 0xD2 | 0xD5 | 0xD9 | 0xDD => {
                let modo = modo_alu(op);
                let d = self.dir(m, modo);
                let v = m.leer(d);
                self.comparar(self.a, v);
                coste(modo)
            }
            0xE1 | 0xE5 | 0xE9 | 0xED | 0xF1 | 0xF2 | 0xF5 | 0xF9 | 0xFD => {
                let modo = modo_alu(op);
                let d = self.dir(m, modo);
                let v = m.leer(d);
                self.sbc(v);
                coste(modo)
            }
            // --- cargar y guardar X e Y, y STZ ---
            0xA2 | 0xA6 | 0xB6 | 0xAE | 0xBE => {
                let modo = [Inm, Zp, Zpy, Abs, Aby][match op { 0xA2 => 0, 0xA6 => 1, 0xB6 => 2, 0xAE => 3, _ => 4 }];
                let d = self.dir(m, modo);
                self.x = m.leer(d);
                self.nz(self.x);
                coste(modo)
            }
            0xA0 | 0xA4 | 0xB4 | 0xAC | 0xBC => {
                let modo = [Inm, Zp, Zpx, Abs, Abx][match op { 0xA0 => 0, 0xA4 => 1, 0xB4 => 2, 0xAC => 3, _ => 4 }];
                let d = self.dir(m, modo);
                self.y = m.leer(d);
                self.nz(self.y);
                coste(modo)
            }
            0x86 | 0x96 | 0x8E => {
                let modo = match op { 0x86 => Zp, 0x96 => Zpy, _ => Abs };
                let d = self.dir(m, modo);
                m.escribir(d, self.x);
                coste(modo)
            }
            0x84 | 0x94 | 0x8C => {
                let modo = match op { 0x84 => Zp, 0x94 => Zpx, _ => Abs };
                let d = self.dir(m, modo);
                m.escribir(d, self.y);
                coste(modo)
            }
            0x64 | 0x74 | 0x9C | 0x9E => {
                let modo = match op { 0x64 => Zp, 0x74 => Zpx, 0x9C => Abs, _ => Abx };
                let d = self.dir(m, modo);
                m.escribir(d, 0);
                coste(modo)
            }
            // --- comparar X e Y, BIT, TSB, TRB, TST ---
            0xE0 | 0xE4 | 0xEC => {
                let modo = match op { 0xE0 => Inm, 0xE4 => Zp, _ => Abs };
                let d = self.dir(m, modo);
                let v = m.leer(d);
                self.comparar(self.x, v);
                coste(modo)
            }
            0xC0 | 0xC4 | 0xCC => {
                let modo = match op { 0xC0 => Inm, 0xC4 => Zp, _ => Abs };
                let d = self.dir(m, modo);
                let v = m.leer(d);
                self.comparar(self.y, v);
                coste(modo)
            }
            0x24 | 0x2C | 0x34 | 0x3C | 0x89 => {
                let modo = match op { 0x24 => Zp, 0x2C => Abs, 0x34 => Zpx, 0x3C => Abx, _ => Inm };
                let d = self.dir(m, modo);
                let v = m.leer(d);
                self.bandera(Z, self.a & v == 0);
                self.p = (self.p & !(N | V)) | (v & (N | V));
                coste(modo)
            }
            0x04 | 0x0C | 0x14 | 0x1C => {
                let modo = if op & 0x08 != 0 { Abs } else { Zp };
                let d = self.dir(m, modo);
                let v = m.leer(d);
                let r = if op & 0x10 != 0 { v & !self.a } else { v | self.a };
                self.bandera(Z, r == 0);
                self.p = (self.p & !(N | V)) | (r & (N | V));
                m.escribir(d, r);
                coste(modo) + 2
            }
            0x83 | 0xA3 | 0x93 | 0xB3 => {
                let mascara = self.traer(m);
                let modo = match op { 0x83 => Zp, 0xA3 => Zpx, 0x93 => Abs, _ => Abx };
                let d = self.dir(m, modo);
                let v = m.leer(d);
                self.bandera(Z, v & mascara == 0);
                self.p = (self.p & !(N | V)) | (v & (N | V));
                coste(modo) + 3
            }
            // --- desplazamientos, INC y DEC ---
            0x0A => { self.a = asl(self, self.a); 2 }
            0x4A => { self.a = lsr(self, self.a); 2 }
            0x2A => { self.a = rol(self, self.a); 2 }
            0x6A => { self.a = ror(self, self.a); 2 }
            0x1A => { self.a = inc(self, self.a); 2 }
            0x3A => { self.a = dec(self, self.a); 2 }
            0x06 | 0x16 | 0x0E | 0x1E => cambiar!([Zp, Abs, Zpx, Abx][((op >> 3) & 3) as usize], asl),
            0x46 | 0x56 | 0x4E | 0x5E => cambiar!([Zp, Abs, Zpx, Abx][((op >> 3) & 3) as usize], lsr),
            0x26 | 0x36 | 0x2E | 0x3E => cambiar!([Zp, Abs, Zpx, Abx][((op >> 3) & 3) as usize], rol),
            0x66 | 0x76 | 0x6E | 0x7E => cambiar!([Zp, Abs, Zpx, Abx][((op >> 3) & 3) as usize], ror),
            0xE6 | 0xF6 | 0xEE | 0xFE => cambiar!([Zp, Abs, Zpx, Abx][((op >> 3) & 3) as usize], inc),
            0xC6 | 0xD6 | 0xCE | 0xDE => cambiar!([Zp, Abs, Zpx, Abx][((op >> 3) & 3) as usize], dec),
            // --- registros ---
            0xE8 => { self.x = inc(self, self.x); 2 }
            0xC8 => { self.y = inc(self, self.y); 2 }
            0xCA => { self.x = dec(self, self.x); 2 }
            0x88 => { self.y = dec(self, self.y); 2 }
            0xAA => { self.x = self.a; self.nz(self.x); 2 }
            0xA8 => { self.y = self.a; self.nz(self.y); 2 }
            0x8A => { self.a = self.x; self.nz(self.a); 2 }
            0x98 => { self.a = self.y; self.nz(self.a); 2 }
            0xBA => { self.x = self.s; self.nz(self.x); 2 }
            0x9A => { self.s = self.x; 2 }
            0x02 => { std::mem::swap(&mut self.x, &mut self.y); 3 }
            0x22 => { std::mem::swap(&mut self.a, &mut self.x); 3 }
            0x42 => { std::mem::swap(&mut self.a, &mut self.y); 3 }
            0x62 => { self.a = 0; 2 }
            0x82 => { self.x = 0; 2 }
            0xC2 => { self.y = 0; 2 }
            // --- pila ---
            0x48 => { self.meter(m, self.a); 3 }
            0xDA => { self.meter(m, self.x); 3 }
            0x5A => { self.meter(m, self.y); 3 }
            0x08 => { self.meter(m, self.p | B); 3 }
            0x68 => { self.a = self.sacar(m); self.nz(self.a); 4 }
            0xFA => { self.x = self.sacar(m); self.nz(self.x); 4 }
            0x7A => { self.y = self.sacar(m); self.nz(self.y); 4 }
            0x28 => { self.p = self.sacar(m) & !B; 4 }
            // --- banderas y reloj ---
            0x18 => { self.p &= !C; 2 }
            0x38 => { self.p |= C; 2 }
            0x58 => { self.p &= !I; 2 }
            0x78 => { self.p |= I; 2 }
            0xB8 => { self.p &= !V; 2 }
            0xD8 => { self.p &= !D; 2 }
            0xF8 => { self.p |= D; 2 }
            0xF4 => 2, // SET: no se usa en las musicas
            0x54 => { self.lenta = true; 3 }
            0xD4 => { self.lenta = false; 3 }
            // --- saltos ---
            0x4C => { self.pc = self.traer16(m); 4 }
            0x6C => {
                let p = self.traer16(m);
                self.pc = m.leer(p) as u16 | (m.leer(p.wrapping_add(1)) as u16) << 8;
                7
            }
            0x7C => {
                let p = self.traer16(m).wrapping_add(self.x as u16);
                self.pc = m.leer(p) as u16 | (m.leer(p.wrapping_add(1)) as u16) << 8;
                7
            }
            0x20 => {
                let destino = self.traer16(m);
                let vuelta = self.pc.wrapping_sub(1);
                self.meter(m, (vuelta >> 8) as u8);
                self.meter(m, vuelta as u8);
                self.pc = destino;
                7
            }
            0x44 => {
                // BSR: una llamada con salto relativo.
                let salto = self.traer(m) as i8;
                let vuelta = self.pc.wrapping_sub(1);
                self.meter(m, (vuelta >> 8) as u8);
                self.meter(m, vuelta as u8);
                self.pc = self.pc.wrapping_add(salto as u16);
                8
            }
            0x60 => {
                let lo = self.sacar(m) as u16;
                self.pc = (lo | (self.sacar(m) as u16) << 8).wrapping_add(1);
                7
            }
            0x40 => {
                self.p = self.sacar(m) & !B;
                let lo = self.sacar(m) as u16;
                self.pc = lo | (self.sacar(m) as u16) << 8;
                7
            }
            0x00 => {
                self.pc = self.pc.wrapping_add(1);
                self.meter(m, (self.pc >> 8) as u8);
                self.meter(m, self.pc as u8);
                self.meter(m, self.p | B);
                self.p = (self.p | I) & !(D | T);
                self.pc = m.leer(0xFFF6) as u16 | (m.leer(0xFFF7) as u16) << 8;
                8
            }
            0x80 => rama!(true),
            0x10 => rama!(self.p & N == 0),
            0x30 => rama!(self.p & N != 0),
            0x50 => rama!(self.p & V == 0),
            0x70 => rama!(self.p & V != 0),
            0x90 => rama!(self.p & C == 0),
            0xB0 => rama!(self.p & C != 0),
            0xD0 => rama!(self.p & Z == 0),
            0xF0 => rama!(self.p & Z != 0),
            // --- los bits de la pagina cero: RMB, SMB, BBR, BBS ---
            _ if op & 0x0F == 0x07 => {
                let d = ZP | self.traer(m) as u16;
                let bit = 1u8 << ((op >> 4) & 7);
                let v = m.leer(d);
                m.escribir(d, if op & 0x80 != 0 { v | bit } else { v & !bit });
                7
            }
            _ if op & 0x0F == 0x0F => {
                let z = self.traer(m);
                let v = m.leer(ZP | z as u16);
                let puesto = v & (1u8 << ((op >> 4) & 7)) != 0;
                rama!(puesto == (op & 0x80 != 0)) + 4
            }
            // --- lo propio del HuC6280 ---
            0x03 | 0x13 | 0x23 => {
                // ST0, ST1, ST2: escriben en el chip de video.
                let v = self.traer(m);
                m.escribir([0x0000, 0x0002, 0x0003][(op >> 4) as usize], v);
                5
            }
            0x43 => {
                // TMA: lee el registro de pagina que diga el bit puesto.
                let bits = self.traer(m);
                if bits != 0 {
                    self.a = m.pagina(bits.trailing_zeros() as usize);
                }
                4
            }
            0x53 => {
                // TAM: pone A en los registros de pagina de los bits puestos.
                let bits = self.traer(m);
                for r in 0..8 {
                    if bits & (1 << r) != 0 {
                        m.poner_pagina(r, self.a);
                    }
                }
                5
            }
            0x73 => self.bloque(m, 1, 1, 0),
            0xC3 => self.bloque(m, -1, -1, 0),
            0xD3 => self.bloque(m, 1, 0, 0),
            0xE3 => self.bloque(m, 0, 0, 1),
            0xF3 => self.bloque(m, 0, 0, 2),
            // NOP y lo que no existe.
            _ => 2,
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    struct Ram(Vec<u8>, [u8; 8]);
    impl BusHuc for Ram {
        fn leer(&mut self, d: u16) -> u8 {
            self.0[d as usize]
        }
        fn escribir(&mut self, d: u16, v: u8) {
            self.0[d as usize] = v;
        }
        fn poner_pagina(&mut self, r: usize, p: u8) {
            self.1[r] = p;
        }
        fn pagina(&self, r: usize) -> u8 {
            self.1[r]
        }
    }

    fn correr(prog: &[u8]) -> (Huc6280, Ram) {
        let mut m = Ram(vec![0; 0x10000], [0; 8]);
        m.0[0x8000..0x8000 + prog.len()].copy_from_slice(prog);
        let mut c = Huc6280::nuevo();
        c.pc = 0x8000;
        for _ in 0..10_000 {
            if m.0[c.pc as usize] == 0x00 {
                break;
            }
            c.paso(&mut m);
        }
        (c, m)
    }

    #[test]
    fn lo_del_6502_con_la_pagina_cero_en_su_sitio() {
        // LDX #5; LDA #0; CLC; bucle: ADC #3; DEX; BNE bucle; STA $10;
        // JSR $8100; BRK   y en $8100: ASL A; STA $11; RTS
        let mut prog = vec![0xA2, 5, 0xA9, 0, 0x18, 0x69, 3, 0xCA, 0xD0, 0xFB, 0x85, 0x10, 0x20, 0x00, 0x81, 0x00];
        prog.resize(0x100, 0xEA);
        prog.extend_from_slice(&[0x0A, 0x85, 0x11, 0x60]);
        let (c, m) = correr(&prog);
        assert_eq!((m.0[0x2010], m.0[0x2011], c.s), (15, 30, 0xFF));
        // La pila esta en 0x2100: ahi quedo la vuelta del JSR.
        assert_eq!(m.0[0x21FF], 0x80);
    }

    #[test]
    fn lo_del_65c02_y_lo_de_hudson() {
        // STZ, (zp), BRA, PHX/PLY, INC A, TSB/TRB, SMB/RMB, BBS.
        let prog = [
            0xA9, 0x34, 0x85, 0x20, 0xA9, 0x12, 0x85, 0x21, // $20/$21 = 0x1234
            0xA9, 0x77, 0x92, 0x20, // STA ($20)
            0x64, 0x30, // STZ $30
            0x80, 0x01, 0x00, // BRA sobre un BRK
            0xA2, 0x42, 0xDA, 0x7A, // LDX #$42; PHX; PLY
            0x1A, // INC A  (0x78)
            0xA9, 0x0F, 0x04, 0x31, // LDA #$0F; TSB $31
            0xA9, 0x05, 0x14, 0x31, // LDA #$05; TRB $31  -> 0x0A
            0xF7, 0x32, // SMB7 $32
            0x17, 0x31, // RMB1 $31  -> 0x08
            0xFF, 0x32, 0x01, 0x00, // BBS7 $32 sobre un BRK
            0xA9, 0x55, 0x22, 0x02, // LDA #$55; SAX; SXY -> A=0x42, X=0x42(Y), Y=0x55
            0x00,
        ];
        let (c, m) = correr(&prog);
        assert_eq!(m.0[0x1234], 0x77);
        assert_eq!((m.0[0x2031], m.0[0x2032]), (0x08, 0x80));
        assert_eq!((c.a, c.x, c.y), (0x42, 0x42, 0x55));
        // Los desplazamientos y los INC/DEC de memoria, en sus cuatro modos:
        // pagina cero, pagina cero con X, absoluto y absoluto con X.
        let prog = [
            0xA2, 0x02, // LDX #2
            0xA9, 0x01, 0x85, 0x50, 0x85, 0x53, 0x8D, 0x00, 0x30, 0x8D, 0x12, 0x30, // un 1 en cada sitio
            0x06, 0x50, // ASL $50        -> 2
            0x16, 0x51, // ASL $51,X      -> $53 = 2
            0x0E, 0x00, 0x30, // ASL $3000 -> 2
            0x1E, 0x10, 0x30, // ASL $3010,X -> $3012 = 2
            0xE6, 0x50, 0xF6, 0x51, 0xEE, 0x00, 0x30, 0xFE, 0x10, 0x30, // INC a los cuatro -> 3
            0x46, 0x50, 0x56, 0x51, 0x4E, 0x00, 0x30, 0x5E, 0x10, 0x30, // LSR a los cuatro -> 1
            0x00,
        ];
        let (_, m) = correr(&prog);
        assert_eq!((m.0[0x2050], m.0[0x2053], m.0[0x3000], m.0[0x3012]), (1, 1, 1, 1));
        assert_eq!((m.0[0x2051], m.0[0x2052], m.0[0x3010]), (0, 0, 0));
        // Los registros de pagina y una copia de bloque.
        let prog = [
            0xA9, 0xF8, 0x53, 0x06, // LDA #$F8; TAM #%110
            0xA9, 0x00, 0x43, 0x04, // LDA #0; TMA #%100 -> A = 0xF8
            0x85, 0x40, // STA $40
            0x73, 0x00, 0x80, 0x00, 0x30, 0x04, 0x00, // TII $8000,$3000,4
            0xD4, // CSH
            0x00,
        ];
        let (c, m) = correr(&prog);
        assert_eq!((m.1[1], m.1[2], m.0[0x2040]), (0xF8, 0xF8, 0xF8));
        assert_eq!(&m.0[0x3000..0x3004], &[0xA9, 0xF8, 0x53, 0x06]);
        assert!(!c.lenta);
    }
}
