//! El Z80 de Zilog: la CPU del ZX Spectrum, del Amstrad CPC, del MSX y de la
//! Master System. Hace falta para los formatos que traen el programa que
//! toca la musica (`.ay`, `.sgc`).
//!
//! Todas las instrucciones documentadas y las que no lo estan y se usan
//! (las mitades de IX e IY, SLL, las copias de DDCB), con sus banderas
//! (tambien las dos sin documentar, que salen del resultado) y sus ciclos.
//! Interrupciones en los modos 0/1 (RST 38h) y 2 (por la tabla de I).

pub trait BusZ80 {
    fn leer(&mut self, dir: u16) -> u8;
    /// Lo que se lee por donde apunta el PC: la instruccion y lo que lleva
    /// pegado detras. En casi todas las maquinas es lo mismo que `leer`,
    /// pero las placas con el Z80 cifrado (el Kabuki de las CPS1.5) tienen
    /// dos memorias: una da las instrucciones y otra los datos.
    fn leer_op(&mut self, dir: u16) -> u8 {
        self.leer(dir)
    }
    fn escribir(&mut self, dir: u16, valor: u8);
    fn entrada(&mut self, puerto: u16) -> u8;
    fn salida(&mut self, puerto: u16, valor: u8);
}

const FC: u8 = 0x01;
const FN: u8 = 0x02;
const FP: u8 = 0x04;
const FX: u8 = 0x08;
const FH: u8 = 0x10;
const FY: u8 = 0x20;
const FZ: u8 = 0x40;
const FS: u8 = 0x80;

#[derive(Clone, Copy, PartialEq)]
enum Idx {
    Hl,
    Ix,
    Iy,
}

#[derive(Clone, Debug, Default)]
pub struct Z80 {
    pub a: u8,
    pub f: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    /// El otro juego de registros: AF' BC' DE' HL'.
    pub alt: [u8; 8],
    pub ix: u16,
    pub iy: u16,
    pub sp: u16,
    pub pc: u16,
    pub i: u8,
    pub r: u8,
    pub iff1: bool,
    pub iff2: bool,
    pub im: u8,
    pub parada: bool,
    /// EI hace efecto despues de la instruccion siguiente.
    tras_ei: bool,
}

/// S, Z, las dos sin documentar y la paridad de un valor.
fn szp(v: u8) -> u8 {
    (v & (FS | FX | FY)) | if v == 0 { FZ } else { 0 } | if v.count_ones() & 1 == 0 { FP } else { 0 }
}

const CICLOS: [u8; 256] = [
    4, 10, 7, 6, 4, 4, 7, 4, 4, 11, 7, 6, 4, 4, 7, 4, 8, 10, 7, 6, 4, 4, 7, 4, 12, 11, 7, 6, 4, 4, 7, 4, 7, 10, 16, 6, 4, 4, 7, 4, 7, 11, 16, 6, 4, 4, 7,
    4, 7, 10, 13, 6, 11, 11, 10, 4, 7, 11, 13, 6, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7,
    4, 4, 4, 4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, 7, 7, 7, 7, 7, 7, 4, 7, 4, 4, 4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, 4, 4,
    4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, 5, 10, 10, 10,
    10, 11, 7, 11, 5, 10, 10, 0, 10, 17, 7, 11, 5, 10, 10, 11, 10, 11, 7, 11, 5, 4, 10, 11, 10, 0, 7, 11, 5, 10, 10, 19, 10, 11, 7, 11, 5, 4, 10, 4, 10, 0,
    7, 11, 5, 10, 10, 4, 10, 11, 7, 11, 5, 6, 10, 4, 10, 0, 7, 11,
];

impl Z80 {
    pub fn nuevo() -> Z80 {
        Z80 { sp: 0xFFFF, a: 0xFF, f: 0xFF, ..Default::default() }
    }

    pub fn bc(&self) -> u16 {
        (self.b as u16) << 8 | self.c as u16
    }
    pub fn de(&self) -> u16 {
        (self.d as u16) << 8 | self.e as u16
    }
    pub fn hl(&self) -> u16 {
        (self.h as u16) << 8 | self.l as u16
    }
    fn set_bc(&mut self, v: u16) {
        self.b = (v >> 8) as u8;
        self.c = v as u8;
    }
    fn set_de(&mut self, v: u16) {
        self.d = (v >> 8) as u8;
        self.e = v as u8;
    }
    fn set_hl(&mut self, v: u16) {
        self.h = (v >> 8) as u8;
        self.l = v as u8;
    }

    fn traer<M: BusZ80>(&mut self, m: &mut M) -> u8 {
        let v = m.leer_op(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }
    fn traer16<M: BusZ80>(&mut self, m: &mut M) -> u16 {
        let lo = self.traer(m) as u16;
        lo | (self.traer(m) as u16) << 8
    }
    fn leer16<M: BusZ80>(m: &mut M, d: u16) -> u16 {
        m.leer(d) as u16 | (m.leer(d.wrapping_add(1)) as u16) << 8
    }
    fn escribir16<M: BusZ80>(m: &mut M, d: u16, v: u16) {
        m.escribir(d, v as u8);
        m.escribir(d.wrapping_add(1), (v >> 8) as u8);
    }
    pub fn meter16<M: BusZ80>(&mut self, m: &mut M, v: u16) {
        self.sp = self.sp.wrapping_sub(2);
        Self::escribir16(m, self.sp, v);
    }
    fn sacar16<M: BusZ80>(&mut self, m: &mut M) -> u16 {
        let v = Self::leer16(m, self.sp);
        self.sp = self.sp.wrapping_add(2);
        v
    }

    /// HL, IX o IY, segun el prefijo.
    fn par(&self, x: Idx) -> u16 {
        match x {
            Idx::Hl => self.hl(),
            Idx::Ix => self.ix,
            Idx::Iy => self.iy,
        }
    }
    fn set_par(&mut self, x: Idx, v: u16) {
        match x {
            Idx::Hl => self.set_hl(v),
            Idx::Ix => self.ix = v,
            Idx::Iy => self.iy = v,
        }
    }

    /// La direccion de (HL), o de (IX+d) trayendo el desplazamiento.
    fn dir<M: BusZ80>(&mut self, m: &mut M, x: Idx) -> u16 {
        if x == Idx::Hl {
            self.hl()
        } else {
            let d = self.traer(m) as i8;
            self.par(x).wrapping_add(d as u16)
        }
    }

    /// Un registro por su numero (B C D E H L - A). Con prefijo, H y L son
    /// las mitades de IX o IY.
    fn reg(&self, i: u8, x: Idx) -> u8 {
        match i & 7 {
            0 => self.b,
            1 => self.c,
            2 => self.d,
            3 => self.e,
            4 => (self.par(x) >> 8) as u8,
            5 => self.par(x) as u8,
            _ => self.a,
        }
    }
    fn set_reg(&mut self, i: u8, x: Idx, v: u8) {
        match i & 7 {
            0 => self.b = v,
            1 => self.c = v,
            2 => self.d = v,
            3 => self.e = v,
            4 => self.set_par(x, (self.par(x) & 0x00FF) | (v as u16) << 8),
            5 => self.set_par(x, (self.par(x) & 0xFF00) | v as u16),
            _ => self.a = v,
        }
    }

    /// Los pares por su numero: BC DE HL(o IX/IY) SP.
    fn rp(&self, i: u8, x: Idx) -> u16 {
        match i & 3 {
            0 => self.bc(),
            1 => self.de(),
            2 => self.par(x),
            _ => self.sp,
        }
    }
    fn set_rp(&mut self, i: u8, x: Idx, v: u16) {
        match i & 3 {
            0 => self.set_bc(v),
            1 => self.set_de(v),
            2 => self.set_par(x, v),
            _ => self.sp = v,
        }
    }

    fn sumar(&mut self, v: u8, c: u8) {
        let a = self.a;
        let r = a as u16 + v as u16 + c as u16;
        let r8 = r as u8;
        self.f = (r8 & (FS | FX | FY))
            | if r8 == 0 { FZ } else { 0 }
            | if (a ^ v ^ r8) & 0x10 != 0 { FH } else { 0 }
            | if (!(a ^ v) & (a ^ r8)) & 0x80 != 0 { FP } else { 0 }
            | if r > 0xFF { FC } else { 0 };
        self.a = r8;
    }

    /// Resta (y compara): devuelve el resultado sin guardarlo.
    fn restar(&mut self, v: u8, c: u8) -> u8 {
        let a = self.a;
        let r = (a as i16) - (v as i16) - (c as i16);
        let r8 = r as u8;
        self.f = (r8 & (FS | FX | FY))
            | if r8 == 0 { FZ } else { 0 }
            | if (a ^ v ^ r8) & 0x10 != 0 { FH } else { 0 }
            | if ((a ^ v) & (a ^ r8)) & 0x80 != 0 { FP } else { 0 }
            | FN
            | if r < 0 { FC } else { 0 };
        r8
    }

    /// ADD ADC SUB SBC AND XOR OR CP sobre A.
    fn alu(&mut self, cual: u8, v: u8) {
        let c = self.f & FC;
        match cual & 7 {
            0 => self.sumar(v, 0),
            1 => self.sumar(v, c),
            2 => self.a = self.restar(v, 0),
            3 => self.a = self.restar(v, c),
            4 => {
                self.a &= v;
                self.f = szp(self.a) | FH;
            }
            5 => {
                self.a ^= v;
                self.f = szp(self.a);
            }
            6 => {
                self.a |= v;
                self.f = szp(self.a);
            }
            _ => {
                self.restar(v, 0);
                // En CP las dos sin documentar salen del operando.
                self.f = (self.f & !(FX | FY)) | (v & (FX | FY));
            }
        }
    }

    fn inc8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_add(1);
        self.f = (self.f & FC) | (r & (FS | FX | FY)) | if r == 0 { FZ } else { 0 } | if v & 15 == 15 { FH } else { 0 } | if v == 0x7F { FP } else { 0 };
        r
    }
    fn dec8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_sub(1);
        self.f = (self.f & FC) | FN | (r & (FS | FX | FY)) | if r == 0 { FZ } else { 0 } | if v & 15 == 0 { FH } else { 0 } | if v == 0x80 { FP } else { 0 };
        r
    }

    /// RLC RRC RL RR SLA SRA SLL SRL.
    fn girar(&mut self, cual: u8, v: u8) -> u8 {
        let c = self.f & FC;
        let (r, sale) = match cual & 7 {
            0 => (v.rotate_left(1), v >> 7),
            1 => (v.rotate_right(1), v & 1),
            2 => (v << 1 | c, v >> 7),
            3 => (v >> 1 | c << 7, v & 1),
            4 => (v << 1, v >> 7),
            5 => (v >> 1 | (v & 0x80), v & 1),
            6 => (v << 1 | 1, v >> 7),
            _ => (v >> 1, v & 1),
        };
        self.f = szp(r) | sale;
        r
    }

    fn condicion(&self, i: u8) -> bool {
        match i & 7 {
            0 => self.f & FZ == 0,
            1 => self.f & FZ != 0,
            2 => self.f & FC == 0,
            3 => self.f & FC != 0,
            4 => self.f & FP == 0,
            5 => self.f & FP != 0,
            6 => self.f & FS == 0,
            _ => self.f & FS != 0,
        }
    }

    fn cambiar_alt(&mut self, desde: usize) {
        // AF' esta en alt[0..2]; BC' DE' HL' en alt[2..8].
        if desde == 0 {
            std::mem::swap(&mut self.a, &mut self.alt[0]);
            std::mem::swap(&mut self.f, &mut self.alt[1]);
        } else {
            std::mem::swap(&mut self.b, &mut self.alt[2]);
            std::mem::swap(&mut self.c, &mut self.alt[3]);
            std::mem::swap(&mut self.d, &mut self.alt[4]);
            std::mem::swap(&mut self.e, &mut self.alt[5]);
            std::mem::swap(&mut self.h, &mut self.alt[6]);
            std::mem::swap(&mut self.l, &mut self.alt[7]);
        }
    }

    /// Pide una interrupcion. Si estan permitidas, la atiende y devuelve
    /// los ciclos gastados; si no, cero.
    pub fn interrumpir<M: BusZ80>(&mut self, m: &mut M) -> u32 {
        if !self.iff1 || self.tras_ei {
            return 0;
        }
        self.parada = false;
        self.iff1 = false;
        self.iff2 = false;
        self.meter16(m, self.pc);
        if self.im == 2 {
            // El bus de datos, sin nadie que lo mueva, da 0xFF.
            self.pc = Self::leer16(m, (self.i as u16) << 8 | 0xFF);
            19
        } else {
            self.pc = 0x38;
            13
        }
    }

    /// Ejecuta una instruccion. Devuelve los ciclos de reloj gastados.
    pub fn paso<M: BusZ80>(&mut self, m: &mut M) -> u32 {
        self.tras_ei = false;
        if self.parada {
            return 4;
        }
        let mut x = Idx::Hl;
        let mut extra = 0u32;
        let mut op = self.traer(m);
        self.r = self.r.wrapping_add(1);
        // Los prefijos de IX e IY: el ultimo es el que vale.
        while op == 0xDD || op == 0xFD {
            x = if op == 0xDD { Idx::Ix } else { Idx::Iy };
            extra += 4;
            op = self.traer(m);
            self.r = self.r.wrapping_add(1);
        }
        let ciclos = CICLOS[op as usize] as u32 + extra;
        let con_d = x != Idx::Hl;
        let (y, z) = ((op >> 3) & 7, op & 7);
        match op >> 6 {
            1 => {
                if op == 0x76 {
                    self.parada = true;
                    return ciclos;
                }
                // LD r,r'. Con (IX+d) por medio, H y L son los de verdad.
                if z == 6 {
                    let d = self.dir(m, x);
                    let v = m.leer(d);
                    self.set_reg(y, Idx::Hl, v);
                    return ciclos + if con_d { 8 } else { 0 };
                }
                if y == 6 {
                    let d = self.dir(m, x);
                    m.escribir(d, self.reg(z, Idx::Hl));
                    return ciclos + if con_d { 8 } else { 0 };
                }
                let v = self.reg(z, x);
                self.set_reg(y, x, v);
                ciclos
            }
            2 => {
                if z == 6 {
                    let d = self.dir(m, x);
                    let v = m.leer(d);
                    self.alu(y, v);
                    return ciclos + if con_d { 8 } else { 0 };
                }
                self.alu(y, self.reg(z, x));
                ciclos
            }
            0 => self.cuadrante0(m, op, x, ciclos),
            _ => self.cuadrante3(m, op, x, ciclos),
        }
    }

    fn cuadrante0<M: BusZ80>(&mut self, m: &mut M, op: u8, x: Idx, ciclos: u32) -> u32 {
        let con_d = x != Idx::Hl;
        let (y, z) = ((op >> 3) & 7, op & 7);
        let p = y >> 1;
        match (z, y) {
            (0, 0) => ciclos,
            (0, 1) => {
                self.cambiar_alt(0);
                ciclos
            }
            (0, 2) => {
                let e = self.traer(m) as i8;
                self.b = self.b.wrapping_sub(1);
                if self.b != 0 {
                    self.pc = self.pc.wrapping_add(e as u16);
                    ciclos + 5
                } else {
                    ciclos
                }
            }
            (0, 3) => {
                let e = self.traer(m) as i8;
                self.pc = self.pc.wrapping_add(e as u16);
                ciclos
            }
            (0, _) => {
                let e = self.traer(m) as i8;
                if self.condicion(y - 4) {
                    self.pc = self.pc.wrapping_add(e as u16);
                    ciclos + 5
                } else {
                    ciclos
                }
            }
            (1, _) if y & 1 == 0 => {
                let v = self.traer16(m);
                self.set_rp(p, x, v);
                ciclos
            }
            (1, _) => {
                // ADD HL,rp
                let (a, b) = (self.par(x), self.rp(p, x));
                let r = a as u32 + b as u32;
                self.f = (self.f & (FS | FZ | FP))
                    | ((r >> 8) as u8 & (FX | FY))
                    | if (a ^ b ^ r as u16) & 0x1000 != 0 { FH } else { 0 }
                    | if r > 0xFFFF { FC } else { 0 };
                self.set_par(x, r as u16);
                ciclos
            }
            (2, 0) => {
                m.escribir(self.bc(), self.a);
                ciclos
            }
            (2, 1) => {
                self.a = m.leer(self.bc());
                ciclos
            }
            (2, 2) => {
                m.escribir(self.de(), self.a);
                ciclos
            }
            (2, 3) => {
                self.a = m.leer(self.de());
                ciclos
            }
            (2, 4) => {
                let d = self.traer16(m);
                Self::escribir16(m, d, self.par(x));
                ciclos
            }
            (2, 5) => {
                let d = self.traer16(m);
                let v = Self::leer16(m, d);
                self.set_par(x, v);
                ciclos
            }
            (2, 6) => {
                let d = self.traer16(m);
                m.escribir(d, self.a);
                ciclos
            }
            (2, _) => {
                let d = self.traer16(m);
                self.a = m.leer(d);
                ciclos
            }
            (3, _) => {
                let v = self.rp(p, x);
                self.set_rp(p, x, if y & 1 == 0 { v.wrapping_add(1) } else { v.wrapping_sub(1) });
                ciclos
            }
            (4, 6) | (5, 6) => {
                let d = self.dir(m, x);
                let v = m.leer(d);
                let r = if z == 4 { self.inc8(v) } else { self.dec8(v) };
                m.escribir(d, r);
                ciclos + if con_d { 8 } else { 0 }
            }
            (4, _) | (5, _) => {
                let v = self.reg(y, x);
                let r = if z == 4 { self.inc8(v) } else { self.dec8(v) };
                self.set_reg(y, x, r);
                ciclos
            }
            (6, 6) => {
                let d = self.dir(m, x);
                let v = self.traer(m);
                m.escribir(d, v);
                ciclos + if con_d { 5 } else { 0 }
            }
            (6, _) => {
                let v = self.traer(m);
                self.set_reg(y, x, v);
                ciclos
            }
            (_, 0..=3) => {
                // RLCA RRCA RLA RRA
                let a = self.a;
                let c = self.f & FC;
                let (r, sale) = match y {
                    0 => (a.rotate_left(1), a >> 7),
                    1 => (a.rotate_right(1), a & 1),
                    2 => (a << 1 | c, a >> 7),
                    _ => (a >> 1 | c << 7, a & 1),
                };
                self.a = r;
                self.f = (self.f & (FS | FZ | FP)) | (r & (FX | FY)) | sale;
                ciclos
            }
            (_, 4) => {
                // DAA
                let a = self.a;
                let mut ajuste = 0u8;
                let mut c = self.f & FC;
                if self.f & FH != 0 || a & 0x0F > 9 {
                    ajuste |= 0x06;
                }
                if c != 0 || a > 0x99 {
                    ajuste |= 0x60;
                    c = FC;
                }
                let r = if self.f & FN != 0 { a.wrapping_sub(ajuste) } else { a.wrapping_add(ajuste) };
                self.f = szp(r) | c | (self.f & FN) | ((a ^ r) & FH);
                self.a = r;
                ciclos
            }
            (_, 5) => {
                self.a = !self.a;
                self.f = (self.f & (FS | FZ | FP | FC)) | FH | FN | (self.a & (FX | FY));
                ciclos
            }
            (_, 6) => {
                self.f = (self.f & (FS | FZ | FP)) | FC | (self.a & (FX | FY));
                ciclos
            }
            _ => {
                let c = self.f & FC;
                self.f = (self.f & (FS | FZ | FP)) | if c != 0 { FH } else { FC } | (self.a & (FX | FY));
                ciclos
            }
        }
    }

    fn cuadrante3<M: BusZ80>(&mut self, m: &mut M, op: u8, x: Idx, ciclos: u32) -> u32 {
        let (y, z) = ((op >> 3) & 7, op & 7);
        let p = y >> 1;
        match (z, y) {
            (0, _) => {
                if self.condicion(y) {
                    self.pc = self.sacar16(m);
                    ciclos + 6
                } else {
                    ciclos
                }
            }
            (1, _) if y & 1 == 0 => {
                let v = self.sacar16(m);
                if p == 3 {
                    self.a = (v >> 8) as u8;
                    self.f = v as u8;
                } else {
                    self.set_rp(p, x, v);
                }
                ciclos
            }
            (1, 1) => {
                self.pc = self.sacar16(m);
                ciclos
            }
            (1, 3) => {
                self.cambiar_alt(2);
                ciclos
            }
            (1, 5) => {
                self.pc = self.par(x);
                ciclos
            }
            (1, _) => {
                self.sp = self.par(x);
                ciclos
            }
            (2, _) => {
                let d = self.traer16(m);
                if self.condicion(y) {
                    self.pc = d;
                }
                ciclos
            }
            (3, 0) => {
                self.pc = self.traer16(m);
                ciclos
            }
            (3, 1) => self.cb(m, x, ciclos),
            (3, 2) => {
                let n = self.traer(m);
                m.salida((self.a as u16) << 8 | n as u16, self.a);
                ciclos
            }
            (3, 3) => {
                let n = self.traer(m);
                self.a = m.entrada((self.a as u16) << 8 | n as u16);
                ciclos
            }
            (3, 4) => {
                let v = Self::leer16(m, self.sp);
                Self::escribir16(m, self.sp, self.par(x));
                self.set_par(x, v);
                ciclos
            }
            (3, 5) => {
                // EX DE,HL no hace caso de los prefijos.
                let (de, hl) = (self.de(), self.hl());
                self.set_de(hl);
                self.set_hl(de);
                ciclos
            }
            (3, 6) => {
                self.iff1 = false;
                self.iff2 = false;
                ciclos
            }
            (3, _) => {
                self.iff1 = true;
                self.iff2 = true;
                self.tras_ei = true;
                ciclos
            }
            (4, _) => {
                let d = self.traer16(m);
                if self.condicion(y) {
                    self.meter16(m, self.pc);
                    self.pc = d;
                    ciclos + 7
                } else {
                    ciclos
                }
            }
            (5, _) if y & 1 == 0 => {
                let v = if p == 3 { (self.a as u16) << 8 | self.f as u16 } else { self.rp(p, x) };
                self.meter16(m, v);
                ciclos
            }
            (5, 1) => {
                let d = self.traer16(m);
                self.meter16(m, self.pc);
                self.pc = d;
                ciclos
            }
            (5, 5) => self.ed(m),
            (5, _) => ciclos,
            (6, _) => {
                let v = self.traer(m);
                self.alu(y, v);
                ciclos
            }
            _ => {
                self.meter16(m, self.pc);
                self.pc = (y as u16) * 8;
                ciclos
            }
        }
    }

    fn cb<M: BusZ80>(&mut self, m: &mut M, x: Idx, ciclos: u32) -> u32 {
        // Con prefijo, el desplazamiento va ANTES del codigo y todo se hace
        // sobre (IX+d).
        let en_indice = x != Idx::Hl;
        let dir = if en_indice { self.dir(m, x) } else { 0 };
        let op = self.traer(m);
        if !en_indice {
            self.r = self.r.wrapping_add(1);
        }
        let (y, z) = ((op >> 3) & 7, op & 7);
        let en_memoria = en_indice || z == 6;
        let dir = if en_indice { dir } else { self.hl() };
        let v = if en_memoria { m.leer(dir) } else { self.reg(z, Idx::Hl) };
        let r = match op >> 6 {
            0 => self.girar(y, v),
            1 => {
                let bit = v & (1 << y);
                // Las dos sin documentar: del valor, o de la parte alta de
                // la direccion si se mira en memoria.
                let xy = if en_memoria { (dir >> 8) as u8 } else { v };
                self.f = (self.f & FC) | FH | (bit & FS) | if bit == 0 { FZ | FP } else { 0 } | (xy & (FX | FY));
                return ciclos + if en_indice { 12 } else if en_memoria { 8 } else { 4 };
            }
            2 => v & !(1 << y),
            _ => v | (1 << y),
        };
        if en_memoria {
            m.escribir(dir, r);
            // Con prefijo, el resultado se copia ademas al registro.
            if en_indice && z != 6 {
                self.set_reg(z, Idx::Hl, r);
            }
        } else {
            self.set_reg(z, Idx::Hl, r);
        }
        ciclos + if en_indice { 15 } else if en_memoria { 11 } else { 4 }
    }

    fn ed<M: BusZ80>(&mut self, m: &mut M) -> u32 {
        let op = self.traer(m);
        self.r = self.r.wrapping_add(1);
        let (y, z) = ((op >> 3) & 7, op & 7);
        let p = y >> 1;
        match op {
            0x40..=0x7F => match z {
                0 => {
                    let v = m.entrada(self.bc());
                    if y != 6 {
                        self.set_reg(y, Idx::Hl, v);
                    }
                    self.f = (self.f & FC) | szp(v);
                    12
                }
                1 => {
                    let v = if y == 6 { 0 } else { self.reg(y, Idx::Hl) };
                    m.salida(self.bc(), v);
                    12
                }
                2 => {
                    // SBC HL,rp / ADC HL,rp
                    let (a, b, c) = (self.hl() as u32, self.rp(p, Idx::Hl) as u32, (self.f & FC) as u32);
                    let r = if y & 1 == 0 { a.wrapping_sub(b).wrapping_sub(c) } else { a + b + c };
                    let r16 = r as u16;
                    let desborda = if y & 1 == 0 { (a ^ b) & (a ^ r) & 0x8000 != 0 } else { !(a ^ b) & (a ^ r) & 0x8000 != 0 };
                    self.f = ((r16 >> 8) as u8 & (FS | FX | FY))
                        | if r16 == 0 { FZ } else { 0 }
                        | if (a ^ b ^ r) & 0x1000 != 0 { FH } else { 0 }
                        | if desborda { FP } else { 0 }
                        | if y & 1 == 0 { FN } else { 0 }
                        | if r & 0x10000 != 0 { FC } else { 0 };
                    self.set_hl(r16);
                    15
                }
                3 => {
                    let d = self.traer16(m);
                    if y & 1 == 0 {
                        Self::escribir16(m, d, self.rp(p, Idx::Hl));
                    } else {
                        let v = Self::leer16(m, d);
                        self.set_rp(p, Idx::Hl, v);
                    }
                    20
                }
                4 => {
                    let a = self.a;
                    self.a = 0;
                    self.a = self.restar(a, 0);
                    8
                }
                5 => {
                    self.pc = self.sacar16(m);
                    self.iff1 = self.iff2;
                    14
                }
                6 => {
                    self.im = [0, 0, 1, 2][(y & 3) as usize];
                    8
                }
                _ => match y {
                    0 => {
                        self.i = self.a;
                        9
                    }
                    1 => {
                        self.r = self.a;
                        9
                    }
                    2 | 3 => {
                        self.a = if y == 2 { self.i } else { self.r };
                        self.f = (self.f & FC) | (self.a & (FS | FX | FY)) | if self.a == 0 { FZ } else { 0 } | if self.iff2 { FP } else { 0 };
                        9
                    }
                    4 | 5 => {
                        // RRD / RLD
                        let hl = self.hl();
                        let v = m.leer(hl);
                        let (nuevo, a) = if y == 4 {
                            (self.a << 4 | v >> 4, (self.a & 0xF0) | (v & 0x0F))
                        } else {
                            (v << 4 | (self.a & 0x0F), (self.a & 0xF0) | v >> 4)
                        };
                        m.escribir(hl, nuevo);
                        self.a = a;
                        self.f = (self.f & FC) | szp(a);
                        18
                    }
                    _ => 8,
                },
            },
            0xA0..=0xBF if z < 4 && y >= 4 => self.bloque(m, y, z),
            _ => 8,
        }
    }

    /// Las instrucciones de bloque: LDI CPI INI OUTI y sus variantes hacia
    /// atras y repetidas.
    fn bloque<M: BusZ80>(&mut self, m: &mut M, y: u8, z: u8) -> u32 {
        let hacia: u16 = if y & 1 == 0 { 1 } else { 0xFFFF };
        let repite = y >= 6;
        let hl = self.hl();
        let otra_vez;
        match z {
            0 => {
                let v = m.leer(hl);
                m.escribir(self.de(), v);
                self.set_de(self.de().wrapping_add(hacia));
                self.set_hl(hl.wrapping_add(hacia));
                self.set_bc(self.bc().wrapping_sub(1));
                let n = v.wrapping_add(self.a);
                self.f = (self.f & (FS | FZ | FC)) | if self.bc() != 0 { FP } else { 0 } | (n & FX) | if n & 2 != 0 { FY } else { 0 };
                otra_vez = repite && self.bc() != 0;
            }
            1 => {
                let v = m.leer(hl);
                let c = self.f & FC;
                let r = self.restar(v, 0);
                self.set_hl(hl.wrapping_add(hacia));
                self.set_bc(self.bc().wrapping_sub(1));
                let n = r.wrapping_sub((self.f & FH != 0) as u8);
                self.f = (self.f & (FS | FZ | FH)) | FN | c | if self.bc() != 0 { FP } else { 0 } | (n & FX) | if n & 2 != 0 { FY } else { 0 };
                otra_vez = repite && self.bc() != 0 && self.f & FZ == 0;
            }
            2 => {
                let v = m.entrada(self.bc());
                m.escribir(hl, v);
                self.set_hl(hl.wrapping_add(hacia));
                self.b = self.b.wrapping_sub(1);
                self.f = (self.b & (FS | FX | FY)) | if self.b == 0 { FZ } else { 0 } | FN;
                otra_vez = repite && self.b != 0;
            }
            _ => {
                let v = m.leer(hl);
                self.b = self.b.wrapping_sub(1);
                m.salida(self.bc(), v);
                self.set_hl(hl.wrapping_add(hacia));
                self.f = (self.b & (FS | FX | FY)) | if self.b == 0 { FZ } else { 0 } | FN;
                otra_vez = repite && self.b != 0;
            }
        }
        if otra_vez {
            self.pc = self.pc.wrapping_sub(2);
            21
        } else {
            16
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    struct Cpm {
        mem: Vec<u8>,
        dicho: String,
    }
    impl BusZ80 for Cpm {
        fn leer(&mut self, d: u16) -> u8 {
            self.mem[d as usize]
        }
        fn escribir(&mut self, d: u16, v: u8) {
            self.mem[d as usize] = v;
        }
        fn entrada(&mut self, _p: u16) -> u8 {
            0xFF
        }
        fn salida(&mut self, _p: u16, _v: u8) {}
    }

    /// Corre un programa de CP/M (cargado en 0x100) atendiendo las dos
    /// llamadas al sistema que escriben en pantalla.
    fn correr(com: &[u8], instrucciones: u64) -> String {
        let mut m = Cpm { mem: vec![0; 0x10000], dicho: String::new() };
        m.mem[0x100..0x100 + com.len()].copy_from_slice(com);
        m.mem[5] = 0xC9;
        // La cima de la memoria libre, que el programa lee de 6-7.
        m.mem[6] = 0x00;
        m.mem[7] = 0xF0;
        let mut c = Z80::nuevo();
        c.pc = 0x100;
        c.sp = 0xF000;
        for _ in 0..instrucciones {
            if c.pc == 0 {
                break;
            }
            if c.pc == 5 {
                match c.c {
                    2 => m.dicho.push(c.e as char),
                    9 => {
                        let mut d = c.de();
                        while m.mem[d as usize] != b'$' {
                            m.dicho.push(m.mem[d as usize] as char);
                            d = d.wrapping_add(1);
                        }
                    }
                    _ => {}
                }
            }
            c.paso(&mut m);
        }
        m.dicho
    }

    #[test]
    fn sumas_saltos_pila_e_indices() {
        // LD B,5; XOR A; bucle: ADD A,3; DJNZ bucle; LD IX,0x2000;
        // LD (IX+2),A; INC (IX+2); LD E,(IX+2); LD C,2; CALL 5; JP 0
        let prog = [
            0x06, 5, 0xAF, 0xC6, 3, 0x10, 0xFC, 0xDD, 0x21, 0x00, 0x20, 0xDD, 0x77, 0x02, 0xDD, 0x34, 0x02, 0xDD, 0x5E, 0x02, 0x0E, 0x02, 0xCD, 0x05, 0x00,
            0xC3, 0x00, 0x00,
        ];
        assert_eq!(correr(&prog, 1000), "\u{10}");
    }

    #[test]
    fn las_interrupciones() {
        let mut m = Cpm { mem: vec![0; 0x10000], dicho: String::new() };
        // IM 2; LD A,0x80; LD I,A; EI; HALT; y la tabla en 0x80FF -> 0x1234.
        m.mem[..8].copy_from_slice(&[0xED, 0x5E, 0x3E, 0x80, 0xED, 0x47, 0xFB, 0x76]);
        m.mem[0x80FF] = 0x34;
        m.mem[0x8100] = 0x12;
        let mut c = Z80::nuevo();
        c.sp = 0xF000;
        for _ in 0..4 {
            c.paso(&mut m);
        }
        // Justo detras de EI no entra; despues de la instruccion siguiente, si.
        assert_eq!(c.interrumpir(&mut m), 0);
        c.paso(&mut m);
        assert!(c.parada);
        assert_eq!(c.interrumpir(&mut m), 19);
        assert_eq!((c.pc, c.parada, c.iff1), (0x1234, false, false));
        assert_eq!(m.mem[0xEFFE], 8);
        // Con las interrupciones quitadas no entra.
        assert_eq!(c.interrumpir(&mut m), 0);
        c.im = 1;
        c.iff1 = true;
        assert_eq!(c.interrumpir(&mut m), 13);
        assert_eq!(c.pc, 0x38);
    }

    /// El ejercitador de instrucciones de Frank Cringle (zexdoc), que
    /// compara cada grupo de instrucciones con lo que hace un Z80 de verdad.
    /// No viene con WTune: si esta en `tools/tests/externos/zexdoc.com`, se
    /// pasa. Tarda: son miles de millones de instrucciones.
    #[test]
    fn el_ejercitador_zexdoc_si_esta() {
        let ruta = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/tests/externos/zexdoc.com");
        let Ok(com) = std::fs::read(ruta) else {
            eprintln!("sin {ruta}: no se pasa");
            return;
        };
        let dicho = correr(&com, u64::MAX);
        let bien = dicho.matches("OK").count();
        eprintln!("zexdoc: {bien} grupos bien");
        assert!(!dicho.contains("ERROR") && bien >= 60, "{dicho}");
    }
}
