//! El SPC700 de Sony: la CPU de sonido de la Super Nintendo. Se parece a un
//! 6502 con mas registros de 16 bits a ratos (YA), multiplicacion, division
//! y operaciones con bits sueltos. Su reloj es de 1,024 MHz.

pub trait BusSpc {
    fn leer(&mut self, dir: u16) -> u8;
    fn escribir(&mut self, dir: u16, v: u8);
}

const C: u8 = 0x01;
const Z: u8 = 0x02;
const I: u8 = 0x04;
const H: u8 = 0x08;
const B: u8 = 0x10;
const P: u8 = 0x20;
const V: u8 = 0x40;
const N: u8 = 0x80;

/// Lo que tarda cada instruccion (los saltos que se toman, dos mas).
#[rustfmt::skip]
const CICLOS: [u8; 256] = [
    2,8,4,7,3,4,3,6,2,6,5,4,5,4,6,8,
    4,8,4,7,4,5,5,6,5,5,6,5,2,2,4,6,
    2,8,4,7,3,4,3,6,2,6,5,4,5,4,7,4,
    4,8,4,7,4,5,5,6,5,5,6,5,2,2,3,8,
    2,8,4,7,3,4,3,6,2,6,4,4,5,4,6,6,
    4,8,4,7,4,5,5,6,5,5,4,5,2,2,4,3,
    2,8,4,7,3,4,3,6,2,6,4,4,5,4,7,5,
    4,8,4,7,4,5,5,6,5,5,5,5,2,2,3,6,
    2,8,4,7,3,4,3,6,2,6,5,4,5,2,4,5,
    4,8,4,7,4,5,5,6,5,5,5,5,2,2,12,5,
    3,8,4,7,3,4,3,6,2,6,4,4,5,2,4,4,
    4,8,4,7,4,5,5,6,5,5,5,5,2,2,3,4,
    3,8,4,7,4,5,4,7,2,5,6,4,5,2,4,9,
    4,8,4,7,5,6,6,7,4,5,5,5,2,2,8,3,
    2,8,4,7,3,4,3,6,2,4,5,3,4,3,4,1,
    4,8,4,7,4,5,5,6,3,4,5,4,2,2,6,1,
];

#[derive(Clone, Debug, Default)]
pub struct Spc700 {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub psw: u8,
    pub pc: u16,
}

impl Spc700 {
    fn nz(&mut self, v: u8) {
        self.psw = (self.psw & !(N | Z)) | (v & N) | if v == 0 { Z } else { 0 };
    }
    fn nz16(&mut self, v: u16) {
        self.psw = (self.psw & !(N | Z)) | ((v >> 8) as u8 & N) | if v == 0 { Z } else { 0 };
    }
    fn bandera(&mut self, cual: u8, puesta: bool) {
        if puesta {
            self.psw |= cual;
        } else {
            self.psw &= !cual;
        }
    }
    fn traer<M: BusSpc>(&mut self, m: &mut M) -> u8 {
        let v = m.leer(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }
    fn traer16<M: BusSpc>(&mut self, m: &mut M) -> u16 {
        let lo = self.traer(m) as u16;
        lo | (self.traer(m) as u16) << 8
    }
    fn pagina(&self) -> u16 {
        if self.psw & P != 0 {
            0x100
        } else {
            0
        }
    }
    fn leer16<M: BusSpc>(m: &mut M, d: u16) -> u16 {
        m.leer(d) as u16 | (m.leer(d.wrapping_add(1)) as u16) << 8
    }
    /// Una palabra de la pagina directa (no sale de la pagina).
    fn leer16_dp<M: BusSpc>(&self, m: &mut M, d: u8) -> u16 {
        m.leer(self.pagina() | d as u16) as u16 | (m.leer(self.pagina() | d.wrapping_add(1) as u16) as u16) << 8
    }
    fn meter<M: BusSpc>(&mut self, m: &mut M, v: u8) {
        m.escribir(0x100 | self.sp as u16, v);
        self.sp = self.sp.wrapping_sub(1);
    }
    fn sacar<M: BusSpc>(&mut self, m: &mut M) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        m.leer(0x100 | self.sp as u16)
    }
    fn meter16<M: BusSpc>(&mut self, m: &mut M, v: u16) {
        self.meter(m, (v >> 8) as u8);
        self.meter(m, v as u8);
    }
    fn sacar16<M: BusSpc>(&mut self, m: &mut M) -> u16 {
        let lo = self.sacar(m) as u16;
        lo | (self.sacar(m) as u16) << 8
    }

    /// La direccion del operando, por la columna de la instruccion: las
    /// doce maneras de las operaciones con A.
    fn dir_columna<M: BusSpc>(&mut self, m: &mut M, col: u8) -> u16 {
        match col {
            0x04 => self.pagina() | self.traer(m) as u16,
            0x05 => self.traer16(m),
            0x06 => self.pagina() | self.x as u16,
            0x07 => {
                let d = self.traer(m).wrapping_add(self.x);
                self.leer16_dp(m, d)
            }
            0x08 => {
                let d = self.pc;
                self.pc = self.pc.wrapping_add(1);
                d
            }
            0x14 => self.pagina() | self.traer(m).wrapping_add(self.x) as u16,
            0x15 => self.traer16(m).wrapping_add(self.x as u16),
            0x16 => self.traer16(m).wrapping_add(self.y as u16),
            _ => {
                let d = self.traer(m);
                self.leer16_dp(m, d).wrapping_add(self.y as u16)
            }
        }
    }

    fn adc(&mut self, a: u8, b: u8) -> u8 {
        let r = a as u16 + b as u16 + (self.psw & C) as u16;
        self.bandera(C, r > 0xFF);
        self.bandera(H, (a ^ b ^ r as u8) & 0x10 != 0);
        self.bandera(V, !(a ^ b) & (a ^ r as u8) & 0x80 != 0);
        self.nz(r as u8);
        r as u8
    }
    fn cmp(&mut self, a: u8, b: u8) {
        self.bandera(C, a >= b);
        self.nz(a.wrapping_sub(b));
    }
    /// Las seis operaciones de dos operandos, por el trio alto del codigo.
    /// Devuelve el resultado y si hay que guardarlo.
    fn alu(&mut self, cual: u8, a: u8, b: u8) -> (u8, bool) {
        match cual {
            0 => {
                let r = a | b;
                self.nz(r);
                (r, true)
            }
            1 => {
                let r = a & b;
                self.nz(r);
                (r, true)
            }
            2 => {
                let r = a ^ b;
                self.nz(r);
                (r, true)
            }
            3 => {
                self.cmp(a, b);
                (a, false)
            }
            4 => (self.adc(a, b), true),
            _ => (self.adc(a, !b), true),
        }
    }

    fn desplazar(&mut self, cual: u8, v: u8) -> u8 {
        let c = self.psw & C;
        let r = match cual {
            0 => {
                self.bandera(C, v & 0x80 != 0);
                v << 1
            }
            1 => {
                self.bandera(C, v & 0x80 != 0);
                (v << 1) | c
            }
            2 => {
                self.bandera(C, v & 1 != 0);
                v >> 1
            }
            _ => {
                self.bandera(C, v & 1 != 0);
                (v >> 1) | (c << 7)
            }
        };
        self.nz(r);
        r
    }

    fn rama<M: BusSpc>(&mut self, m: &mut M, si: bool) -> u32 {
        let salto = self.traer(m) as i8;
        if si {
            self.pc = self.pc.wrapping_add(salto as u16);
            2
        } else {
            0
        }
    }

    /// Ejecuta una instruccion y devuelve sus ciclos.
    pub fn paso<M: BusSpc>(&mut self, m: &mut M) -> u32 {
        let op = self.traer(m);
        let mut ciclos = CICLOS[op as usize] as u32;
        let (alto, bajo) = (op >> 4, op & 0x0F);
        match op {
            // --- lo que va por columnas ---
            _ if bajo == 0x01 => {
                // TCALL n
                self.meter16(m, self.pc);
                self.pc = Self::leer16(m, 0xFFDE - 2 * alto as u16);
            }
            _ if bajo == 0x02 => {
                // SET1 y CLR1
                let d = self.pagina() | self.traer(m) as u16;
                let bit = 1u8 << (alto >> 1);
                let v = m.leer(d);
                m.escribir(d, if alto & 1 == 0 { v | bit } else { v & !bit });
            }
            _ if bajo == 0x03 => {
                // BBS y BBC
                let d = self.pagina() | self.traer(m) as u16;
                let puesto = m.leer(d) & (1u8 << (alto >> 1)) != 0;
                ciclos += self.rama(m, puesto == (alto & 1 == 0));
            }
            // OR, AND, EOR, CMP, ADC y SBC con A.
            _ if op < 0xC0 && matches!(op & 0x1F, 0x04..=0x08 | 0x14..=0x17) => {
                let d = self.dir_columna(m, op & 0x1F);
                let b = m.leer(d);
                let (r, guardar) = self.alu(op >> 5, self.a, b);
                if guardar {
                    self.a = r;
                }
            }
            // Las mismas entre dos direcciones de la pagina directa (x9),
            // con un valor inmediato (x8 impar) y entre (X) e (Y).
            _ if op < 0xC0 && matches!(op & 0x1F, 0x09 | 0x18 | 0x19) => {
                let (b, d) = match op & 0x1F {
                    0x09 => {
                        let origen = self.pagina() | self.traer(m) as u16;
                        let b = m.leer(origen);
                        (b, self.pagina() | self.traer(m) as u16)
                    }
                    0x18 => {
                        let b = self.traer(m);
                        (b, self.pagina() | self.traer(m) as u16)
                    }
                    _ => (m.leer(self.pagina() | self.y as u16), self.pagina() | self.x as u16),
                };
                let a = m.leer(d);
                let (r, guardar) = self.alu(op >> 5, a, b);
                if guardar {
                    m.escribir(d, r);
                }
            }
            // ASL, ROL, LSR y ROR: de memoria (xB, xC) y de A (xC impar).
            0x0B | 0x2B | 0x4B | 0x6B | 0x0C | 0x2C | 0x4C | 0x6C | 0x1B | 0x3B | 0x5B | 0x7B => {
                let d = match op & 0x1F {
                    0x0B => self.pagina() | self.traer(m) as u16,
                    0x0C => self.traer16(m),
                    _ => self.pagina() | self.traer(m).wrapping_add(self.x) as u16,
                };
                let v = m.leer(d);
                let r = self.desplazar(op >> 5, v);
                m.escribir(d, r);
            }
            0x1C | 0x3C | 0x5C | 0x7C => self.a = self.desplazar(op >> 5, self.a),
            // INC y DEC.
            0x8B | 0x8C | 0x9B | 0xAB | 0xAC | 0xBB => {
                let d = match op & 0x1F {
                    0x0B => self.pagina() | self.traer(m) as u16,
                    0x0C => self.traer16(m),
                    _ => self.pagina() | self.traer(m).wrapping_add(self.x) as u16,
                };
                let v = if op >= 0xA0 { m.leer(d).wrapping_add(1) } else { m.leer(d).wrapping_sub(1) };
                self.nz(v);
                m.escribir(d, v);
            }
            0x9C => {
                self.a = self.a.wrapping_sub(1);
                self.nz(self.a);
            }
            0xBC => {
                self.a = self.a.wrapping_add(1);
                self.nz(self.a);
            }
            0x1D => {
                self.x = self.x.wrapping_sub(1);
                self.nz(self.x);
            }
            0x3D => {
                self.x = self.x.wrapping_add(1);
                self.nz(self.x);
            }
            0xDC => {
                self.y = self.y.wrapping_sub(1);
                self.nz(self.y);
            }
            0xFC => {
                self.y = self.y.wrapping_add(1);
                self.nz(self.y);
            }
            // --- los bits sueltos de cualquier direccion ---
            0x0A | 0x2A | 0x4A | 0x6A | 0x8A | 0xAA | 0xCA | 0xEA => {
                let w = self.traer16(m);
                let (d, bit) = (w & 0x1FFF, w >> 13);
                let v = m.leer(d);
                let b = (v >> bit) & 1 != 0;
                let c = self.psw & C != 0;
                match op {
                    0x0A => self.bandera(C, c | b),
                    0x2A => self.bandera(C, c | !b),
                    0x4A => self.bandera(C, c & b),
                    0x6A => self.bandera(C, c & !b),
                    0x8A => self.bandera(C, c ^ b),
                    0xAA => self.bandera(C, b),
                    0xCA => m.escribir(d, (v & !(1 << bit)) | ((c as u8) << bit)),
                    _ => m.escribir(d, v ^ (1 << bit)),
                }
            }
            0x0E | 0x4E => {
                // TSET1 y TCLR1
                let d = self.traer16(m);
                let v = m.leer(d);
                self.nz(self.a.wrapping_sub(v));
                m.escribir(d, if op == 0x0E { v | self.a } else { v & !self.a });
            }
            // --- comparar X e Y ---
            0xC8 | 0x3E | 0x1E | 0xAD | 0x7E | 0x5E => {
                let v = match op {
                    0xC8 | 0xAD => self.traer(m),
                    0x3E | 0x7E => {
                        let d = self.pagina() | self.traer(m) as u16;
                        m.leer(d)
                    }
                    _ => {
                        let d = self.traer16(m);
                        m.leer(d)
                    }
                };
                self.cmp(if matches!(op, 0xC8 | 0x3E | 0x1E) { self.x } else { self.y }, v);
            }
            // --- MOV a memoria ---
            0xC4 | 0xC5 | 0xC6 | 0xC7 | 0xD4 | 0xD5 | 0xD6 | 0xD7 => {
                let d = self.dir_columna(m, op & 0x1F);
                m.escribir(d, self.a);
            }
            0xC9 | 0xCC => {
                let d = self.traer16(m);
                m.escribir(d, if op == 0xC9 { self.x } else { self.y });
            }
            0xD8 | 0xCB => {
                let d = self.pagina() | self.traer(m) as u16;
                m.escribir(d, if op == 0xD8 { self.x } else { self.y });
            }
            0xD9 => {
                let d = self.pagina() | self.traer(m).wrapping_add(self.y) as u16;
                m.escribir(d, self.x);
            }
            0xDB => {
                let d = self.pagina() | self.traer(m).wrapping_add(self.x) as u16;
                m.escribir(d, self.y);
            }
            0xAF => {
                m.escribir(self.pagina() | self.x as u16, self.a);
                self.x = self.x.wrapping_add(1);
            }
            0x8F => {
                let v = self.traer(m);
                let d = self.pagina() | self.traer(m) as u16;
                m.escribir(d, v);
            }
            0xFA => {
                let origen = self.pagina() | self.traer(m) as u16;
                let v = m.leer(origen);
                let d = self.pagina() | self.traer(m) as u16;
                m.escribir(d, v);
            }
            // --- MOV a registros ---
            0xE4 | 0xE5 | 0xE6 | 0xE7 | 0xE8 | 0xF4 | 0xF5 | 0xF6 | 0xF7 => {
                let d = self.dir_columna(m, op & 0x1F);
                self.a = m.leer(d);
                self.nz(self.a);
            }
            0xBF => {
                self.a = m.leer(self.pagina() | self.x as u16);
                self.x = self.x.wrapping_add(1);
                self.nz(self.a);
            }
            0xCD | 0xF8 | 0xE9 | 0xF9 => {
                self.x = match op {
                    0xCD => self.traer(m),
                    0xF8 => {
                        let d = self.pagina() | self.traer(m) as u16;
                        m.leer(d)
                    }
                    0xE9 => {
                        let d = self.traer16(m);
                        m.leer(d)
                    }
                    _ => {
                        let d = self.pagina() | self.traer(m).wrapping_add(self.y) as u16;
                        m.leer(d)
                    }
                };
                self.nz(self.x);
            }
            0x8D | 0xEB | 0xEC | 0xFB => {
                self.y = match op {
                    0x8D => self.traer(m),
                    0xEB => {
                        let d = self.pagina() | self.traer(m) as u16;
                        m.leer(d)
                    }
                    0xEC => {
                        let d = self.traer16(m);
                        m.leer(d)
                    }
                    _ => {
                        let d = self.pagina() | self.traer(m).wrapping_add(self.x) as u16;
                        m.leer(d)
                    }
                };
                self.nz(self.y);
            }
            0x7D => {
                self.a = self.x;
                self.nz(self.a);
            }
            0xDD => {
                self.a = self.y;
                self.nz(self.a);
            }
            0x5D => {
                self.x = self.a;
                self.nz(self.x);
            }
            0xFD => {
                self.y = self.a;
                self.nz(self.y);
            }
            0x9D => {
                self.x = self.sp;
                self.nz(self.x);
            }
            0xBD => self.sp = self.x,
            // --- 16 bits: YA con la pagina directa ---
            0xBA => {
                let d = self.traer(m);
                let w = self.leer16_dp(m, d);
                self.a = w as u8;
                self.y = (w >> 8) as u8;
                self.nz16(w);
            }
            0xDA => {
                let d = self.traer(m);
                m.escribir(self.pagina() | d as u16, self.a);
                m.escribir(self.pagina() | d.wrapping_add(1) as u16, self.y);
            }
            0x1A | 0x3A => {
                let d = self.traer(m);
                let w = self.leer16_dp(m, d);
                let w = if op == 0x3A { w.wrapping_add(1) } else { w.wrapping_sub(1) };
                m.escribir(self.pagina() | d as u16, w as u8);
                m.escribir(self.pagina() | d.wrapping_add(1) as u16, (w >> 8) as u8);
                self.nz16(w);
            }
            0x5A | 0x7A | 0x9A => {
                let d = self.traer(m);
                let w = self.leer16_dp(m, d) as u32;
                let ya = (self.y as u32) << 8 | self.a as u32;
                match op {
                    0x5A => {
                        let r = ya.wrapping_sub(w);
                        self.bandera(C, ya >= w);
                        self.nz16(r as u16);
                    }
                    0x7A => {
                        let r = ya + w;
                        self.bandera(C, r > 0xFFFF);
                        self.bandera(V, !(ya ^ w) & (ya ^ r) & 0x8000 != 0);
                        self.bandera(H, (ya ^ w ^ r) & 0x1000 != 0);
                        self.a = r as u8;
                        self.y = (r >> 8) as u8;
                        self.nz16(r as u16);
                    }
                    _ => {
                        let r = ya.wrapping_sub(w);
                        self.bandera(C, ya >= w);
                        self.bandera(V, (ya ^ w) & (ya ^ r) & 0x8000 != 0);
                        self.bandera(H, (ya ^ w ^ r) & 0x1000 == 0);
                        self.a = r as u8;
                        self.y = (r >> 8) as u8;
                        self.nz16(r as u16);
                    }
                }
            }
            0xCF => {
                let r = self.y as u16 * self.a as u16;
                self.a = r as u8;
                self.y = (r >> 8) as u8;
                self.nz(self.y);
            }
            0x9E => {
                // DIV YA,X, con sus rarezas cuando el cociente no cabe.
                let ya = (self.y as u32) << 8 | self.a as u32;
                let x = self.x as u32;
                self.bandera(V, self.y >= self.x);
                self.bandera(H, self.y & 15 >= self.x & 15);
                if (self.y as u32) < x * 2 {
                    self.a = (ya / x) as u8;
                    self.y = (ya % x) as u8;
                } else {
                    let resto = ya - x * 0x200;
                    self.a = (255 - resto / (256 - x)) as u8;
                    self.y = (x + resto % (256 - x)) as u8;
                }
                self.nz(self.a);
            }
            0xDF => {
                if self.psw & C != 0 || self.a > 0x99 {
                    self.a = self.a.wrapping_add(0x60);
                    self.psw |= C;
                }
                if self.psw & H != 0 || self.a & 15 > 9 {
                    self.a = self.a.wrapping_add(6);
                }
                self.nz(self.a);
            }
            0xBE => {
                if self.psw & C == 0 || self.a > 0x99 {
                    self.a = self.a.wrapping_sub(0x60);
                    self.psw &= !C;
                }
                if self.psw & H == 0 || self.a & 15 > 9 {
                    self.a = self.a.wrapping_sub(6);
                }
                self.nz(self.a);
            }
            0x9F => {
                self.a = self.a.rotate_left(4);
                self.nz(self.a);
            }
            // --- saltos ---
            0x2F => ciclos += self.rama(m, true),
            0x10 => ciclos += self.rama(m, self.psw & N == 0),
            0x30 => ciclos += self.rama(m, self.psw & N != 0),
            0x50 => ciclos += self.rama(m, self.psw & V == 0),
            0x70 => ciclos += self.rama(m, self.psw & V != 0),
            0x90 => ciclos += self.rama(m, self.psw & C == 0),
            0xB0 => ciclos += self.rama(m, self.psw & C != 0),
            0xD0 => ciclos += self.rama(m, self.psw & Z == 0),
            0xF0 => ciclos += self.rama(m, self.psw & Z != 0),
            0x2E | 0xDE => {
                // CBNE: salta si A no es igual.
                let d = self.traer(m);
                let d = if op == 0xDE { d.wrapping_add(self.x) } else { d };
                let v = m.leer(self.pagina() | d as u16);
                ciclos += self.rama(m, self.a != v);
            }
            0x6E => {
                let d = self.pagina() | self.traer(m) as u16;
                let v = m.leer(d).wrapping_sub(1);
                m.escribir(d, v);
                ciclos += self.rama(m, v != 0);
            }
            0xFE => {
                self.y = self.y.wrapping_sub(1);
                ciclos += self.rama(m, self.y != 0);
            }
            0x5F => self.pc = self.traer16(m),
            0x1F => {
                let d = self.traer16(m).wrapping_add(self.x as u16);
                self.pc = Self::leer16(m, d);
            }
            0x3F => {
                let d = self.traer16(m);
                self.meter16(m, self.pc);
                self.pc = d;
            }
            0x4F => {
                let d = self.traer(m);
                self.meter16(m, self.pc);
                self.pc = 0xFF00 | d as u16;
            }
            0x0F => {
                self.meter16(m, self.pc);
                self.meter(m, self.psw);
                self.psw = (self.psw | B) & !I;
                self.pc = Self::leer16(m, 0xFFDE);
            }
            0x6F => self.pc = self.sacar16(m),
            0x7F => {
                self.psw = self.sacar(m);
                self.pc = self.sacar16(m);
            }
            // --- pila y banderas ---
            0x0D => self.meter(m, self.psw),
            0x2D => self.meter(m, self.a),
            0x4D => self.meter(m, self.x),
            0x6D => self.meter(m, self.y),
            0x8E => self.psw = self.sacar(m),
            0xAE => self.a = self.sacar(m),
            0xCE => self.x = self.sacar(m),
            0xEE => self.y = self.sacar(m),
            0x20 => self.psw &= !P,
            0x40 => self.psw |= P,
            0x60 => self.psw &= !C,
            0x80 => self.psw |= C,
            0xED => self.psw ^= C,
            0xE0 => self.psw &= !(V | H),
            0xA0 => self.psw |= I,
            0xC0 => self.psw &= !I,
            // SLEEP y STOP: la CPU se queda donde esta.
            0xEF | 0xFF => self.pc = self.pc.wrapping_sub(1),
            // NOP.
            _ => {}
        }
        ciclos
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    struct Ram(Vec<u8>);
    impl BusSpc for Ram {
        fn leer(&mut self, d: u16) -> u8 {
            self.0[d as usize]
        }
        fn escribir(&mut self, d: u16, v: u8) {
            self.0[d as usize] = v;
        }
    }

    fn correr(prog: &[u8]) -> (Spc700, Ram) {
        let mut m = Ram(vec![0; 0x10000]);
        m.0[0x200..0x200 + prog.len()].copy_from_slice(prog);
        let mut c = Spc700 { pc: 0x200, sp: 0xEF, ..Default::default() };
        for _ in 0..10_000 {
            if m.0[c.pc as usize] == 0xFF {
                break;
            }
            c.paso(&mut m);
        }
        (c, m)
    }

    #[test]
    fn cuentas_saltos_y_pila() {
        // MOV X,#5; MOV A,#0; bucle: CLRC; ADC A,#3; DEC X; BNE bucle;
        // MOV $10,A; CALL $0300; STOP   y en $0300: ASL A; MOV $11,A; RET
        let mut prog = vec![0xCD, 5, 0xE8, 0, 0x60, 0x88, 3, 0x1D, 0xD0, 0xFA, 0xC4, 0x10, 0x3F, 0x00, 0x03, 0xFF];
        prog.resize(0x100, 0x00);
        prog.extend_from_slice(&[0x1C, 0xC4, 0x11, 0x6F]);
        let (c, m) = correr(&prog);
        assert_eq!((m.0[0x10], m.0[0x11], c.sp), (15, 30, 0xEF));
    }

    #[test]
    fn lo_de_16_bits_los_bits_y_la_division() {
        let prog = [
            0x8F, 0x34, 0x20, 0x8F, 0x12, 0x21, // $20/$21 = 0x1234
            0xBA, 0x20, // MOVW YA,$20
            0x7A, 0x20, // ADDW YA,$20 -> 0x2468
            0xDA, 0x22, // MOVW $22,YA
            0x3A, 0x22, // INCW $22 -> 0x2469
            0x02, 0x30, // SET1 $30.0
            0xE2, 0x30, // SET1 $30.7
            0x32, 0x30, // CLR1 $30.1 (ya estaba a cero)
            0x03, 0x30, 0x01, 0xFF, // BBS $30.0 sobre un STOP
            0xE8, 0x07, 0xC5, 0x00, 0x04, // MOV A,#7; MOV $0400,A
            0xAA, 0x00, 0x44, // MOV1 C,$0400.2 -> C = 1
            0xCA, 0x31, 0x00, // MOV1 $31.0,C
            0x8D, 0x01, 0xE8, 0x00, 0xCD, 0x10, 0x9E, // Y=1, A=0, X=16: 256 / 16 = 16
            0xC4, 0x32, // MOV $32,A
            0x8D, 0x0C, 0xE8, 0x0B, 0xCF, 0xDA, 0x34, // 12 x 11 = 132
            0xE8, 0x5A, 0x9F, 0xC4, 0x36, // XCN: 0xA5
            0xFF,
        ];
        let (_, m) = correr(&prog);
        assert_eq!((m.0[0x22], m.0[0x23]), (0x69, 0x24));
        assert_eq!((m.0[0x30], m.0[0x31], m.0[0x32], m.0[0x34], m.0[0x35], m.0[0x36]), (0x81, 1, 16, 132, 0, 0xA5));
    }

    #[test]
    fn las_maneras_de_llegar_a_la_memoria() {
        // Los punteros de la pagina directa, con X y con Y.
        let prog = [
            0x8F, 0x00, 0x40, 0x8F, 0x05, 0x41, // $40/$41 = 0x0500
            0xCD, 0x02, 0x8D, 0x03, // X = 2, Y = 3
            0xE8, 0x11, 0xC7, 0x3E, // MOV [$3E+X],A -> $0500
            0xE8, 0x22, 0xD7, 0x40, // MOV [$40]+Y,A -> $0503
            0xE8, 0x33, 0xD5, 0x00, 0x06, // MOV $0600+X,A -> $0602
            0xE8, 0x44, 0xD6, 0x00, 0x06, // MOV $0600+Y,A -> $0603
            0xE8, 0x55, 0xD4, 0x50, // MOV $50+X,A -> $52
            0xE8, 0x66, 0xC6, // MOV (X),A -> $02
            0xE8, 0x77, 0xAF, // MOV (X)+,A -> $02, X = 3
            0xE8, 0x00, 0x17, 0x40, // OR A,[$40]+Y -> 0x22
            0xC4, 0x60, // MOV $60,A
            0xFA, 0x52, 0x61, // MOV $61,$52
            0x78, 0x55, 0x61, // CMP $61,#$55 -> Z
            0xD0, 0x02, 0xAB, 0x62, // BNE +2; INC $62
            0x40, 0xE8, 0x99, 0xC4, 0x10, 0x20, // SETP; MOV $10,A -> $0110; CLRP
            0xFF,
        ];
        let (c, m) = correr(&prog);
        assert_eq!((m.0[0x500], m.0[0x503], m.0[0x602], m.0[0x603], m.0[0x52], m.0[0x02]), (0x11, 0x22, 0x33, 0x44, 0x55, 0x77));
        assert_eq!((c.x, m.0[0x60], m.0[0x61], m.0[0x62], m.0[0x110]), (3, 0x22, 0x55, 1, 0x99));
    }
}
