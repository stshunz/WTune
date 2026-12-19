//! El 6502 de MOS: la CPU de la NES, del Atari y del Commodore 64. Hace
//! falta para los formatos que no traen la musica apuntada sino el programa
//! que la toca (`.nsf`, y mas adelante `.sap` y `.sid`).
//!
//! Todas las instrucciones documentadas, con sus ciclos. El modo decimal se
//! puede apagar, que es como viene en la NES. Las instrucciones sin
//! documentar hacen de NOP de su tamano.

pub trait Bus {
    fn leer(&mut self, dir: u16) -> u8;
    fn escribir(&mut self, dir: u16, valor: u8);
}

pub const C: u8 = 0x01;
pub const Z: u8 = 0x02;
pub const I: u8 = 0x04;
pub const D: u8 = 0x08;
pub const B: u8 = 0x10;
pub const U: u8 = 0x20;
pub const V: u8 = 0x40;
pub const N: u8 = 0x80;

#[derive(Clone, Debug)]
pub struct M6502 {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub s: u8,
    pub p: u8,
    pub pc: u16,
    /// Si ADC y SBC hacen caso de la bandera decimal (en la NES, no).
    pub decimal: bool,
    /// Ciclos gastados desde que se creo.
    pub ciclos: u64,
}

#[derive(Clone, Copy, PartialEq)]
enum Modo {
    Imp,
    Acc,
    Inm,
    Zp,
    Zpx,
    Zpy,
    Abs,
    Abx,
    Aby,
    Ind,
    Izx,
    Izy,
    Rel,
}

impl M6502 {
    pub fn nuevo() -> M6502 {
        M6502 { a: 0, x: 0, y: 0, s: 0xFD, p: I | U, pc: 0, decimal: true, ciclos: 0 }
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

    pub fn meter<M: Bus>(&mut self, m: &mut M, v: u8) {
        m.escribir(0x100 | self.s as u16, v);
        self.s = self.s.wrapping_sub(1);
    }

    fn sacar<M: Bus>(&mut self, m: &mut M) -> u8 {
        self.s = self.s.wrapping_add(1);
        m.leer(0x100 | self.s as u16)
    }

    fn traer<M: Bus>(&mut self, m: &mut M) -> u8 {
        let v = m.leer(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    fn traer16<M: Bus>(&mut self, m: &mut M) -> u16 {
        let lo = self.traer(m) as u16;
        lo | (self.traer(m) as u16) << 8
    }

    /// La direccion del operando. Devuelve tambien si se ha cruzado de pagina.
    fn direccion<M: Bus>(&mut self, m: &mut M, modo: Modo) -> (u16, bool) {
        match modo {
            Modo::Inm => {
                let d = self.pc;
                self.pc = self.pc.wrapping_add(1);
                (d, false)
            }
            Modo::Zp => (self.traer(m) as u16, false),
            Modo::Zpx => (self.traer(m).wrapping_add(self.x) as u16, false),
            Modo::Zpy => (self.traer(m).wrapping_add(self.y) as u16, false),
            Modo::Abs => (self.traer16(m), false),
            Modo::Abx => {
                let b = self.traer16(m);
                let d = b.wrapping_add(self.x as u16);
                (d, (b ^ d) & 0xFF00 != 0)
            }
            Modo::Aby => {
                let b = self.traer16(m);
                let d = b.wrapping_add(self.y as u16);
                (d, (b ^ d) & 0xFF00 != 0)
            }
            Modo::Izx => {
                let z = self.traer(m).wrapping_add(self.x);
                let lo = m.leer(z as u16) as u16;
                (lo | (m.leer(z.wrapping_add(1) as u16) as u16) << 8, false)
            }
            Modo::Izy => {
                let z = self.traer(m);
                let lo = m.leer(z as u16) as u16;
                let b = lo | (m.leer(z.wrapping_add(1) as u16) as u16) << 8;
                let d = b.wrapping_add(self.y as u16);
                (d, (b ^ d) & 0xFF00 != 0)
            }
            _ => (0, false),
        }
    }

    fn adc(&mut self, v: u8) {
        let c = (self.p & C) as u16;
        if self.decimal && self.p & D != 0 {
            let mut lo = (self.a & 0x0F) as u16 + (v & 0x0F) as u16 + c;
            let mut hi = (self.a >> 4) as u16 + (v >> 4) as u16;
            let bin = self.a as u16 + v as u16 + c;
            self.bandera(Z, bin & 0xFF == 0);
            if lo > 9 {
                lo += 6;
                hi += 1;
            }
            self.bandera(N, hi & 8 != 0);
            self.bandera(V, (!(self.a ^ v) & (self.a ^ (hi << 4) as u8)) & 0x80 != 0);
            if hi > 9 {
                hi += 6;
            }
            self.bandera(C, hi > 15);
            self.a = ((hi << 4) | (lo & 0x0F)) as u8;
        } else {
            let r = self.a as u16 + v as u16 + c;
            self.bandera(C, r > 0xFF);
            self.bandera(V, (!(self.a ^ v) & (self.a ^ r as u8)) & 0x80 != 0);
            self.a = r as u8;
            self.nz(self.a);
        }
    }

    fn sbc(&mut self, v: u8) {
        if self.decimal && self.p & D != 0 {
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
            self.bandera(V, ((self.a ^ v) & (self.a ^ bin as u8)) & 0x80 != 0);
            self.nz(bin as u8);
            self.a = (((hi << 4) | (lo & 0x0F)) & 0xFF) as u8;
        } else {
            self.adc(!v);
        }
    }

    fn comparar(&mut self, r: u8, v: u8) {
        self.bandera(C, r >= v);
        self.nz(r.wrapping_sub(v));
    }

    /// Atiende una interrupcion (o un BRK): mete PC y P y salta por el vector.
    fn interrumpir<M: Bus>(&mut self, m: &mut M, vector: u16, brk: bool) {
        self.meter(m, (self.pc >> 8) as u8);
        self.meter(m, self.pc as u8);
        let p = (self.p | U) & !B | if brk { B } else { 0 };
        self.meter(m, p);
        self.p |= I;
        self.pc = m.leer(vector) as u16 | (m.leer(vector.wrapping_add(1)) as u16) << 8;
    }

    /// Ejecuta una instruccion. Devuelve los ciclos que ha gastado.
    pub fn paso<M: Bus>(&mut self, m: &mut M) -> u32 {
        use Modo::*;
        let op = self.traer(m);
        // Los modos van por columnas: casi todo el juego de instrucciones
        // sale de los cinco bits bajos.
        let modo = match op {
            0x00 | 0x40 | 0x60 => Imp,
            0x20 => Abs,
            0x6C => Ind,
            _ => match op & 0x1F {
                0x00 | 0x02 => if op & 0x80 != 0 { Inm } else { Imp },
                0x01 | 0x03 => Izx,
                0x04..=0x07 => Zp,
                0x08 | 0x0A | 0x18 | 0x1A => if op & 0x1F == 0x0A && op < 0x80 { Acc } else { Imp },
                0x09 | 0x0B => Inm,
                0x0C..=0x0F => Abs,
                0x10 => Rel,
                0x11 | 0x13 => Izy,
                0x14 | 0x15 => Zpx,
                0x16 | 0x17 => if op & 0xC0 == 0x80 { Zpy } else { Zpx },
                0x19 | 0x1B => Aby,
                0x1C | 0x1D => Abx,
                0x1E | 0x1F => if op & 0xC0 == 0x80 { Aby } else { Abx },
                _ => Imp,
            },
        };
        let mut ciclos: u32 = match modo {
            Imp | Acc | Inm | Rel => 2,
            Zp => 3,
            Zpx | Zpy | Abs | Abx | Aby => 4,
            Izx => 6,
            Izy => 5,
            Ind => 5,
        };
        // Lee el operando y suma el ciclo del cruce de pagina.
        macro_rules! leer {
            () => {{
                let (d, cruce) = self.direccion(m, modo);
                if cruce {
                    ciclos += 1;
                }
                m.leer(d)
            }};
        }
        // Lee, cambia y escribe en memoria (o en A).
        macro_rules! cambiar {
            ($f:expr) => {{
                if modo == Acc {
                    let v = self.a;
                    self.a = $f(self, v);
                } else {
                    let (d, _) = self.direccion(m, modo);
                    let v = m.leer(d);
                    let r = $f(self, v);
                    m.escribir(d, r);
                    ciclos += if modo == Abx { 3 } else { 2 };
                }
            }};
        }
        macro_rules! guardar {
            ($v:expr) => {{
                let (d, _) = self.direccion(m, modo);
                m.escribir(d, $v);
                if matches!(modo, Abx | Aby | Izy) {
                    ciclos += 1;
                }
            }};
        }
        macro_rules! rama {
            ($cond:expr) => {{
                let salto = self.traer(m) as i8;
                if $cond {
                    let destino = self.pc.wrapping_add(salto as u16);
                    ciclos += if (destino ^ self.pc) & 0xFF00 != 0 { 2 } else { 1 };
                    self.pc = destino;
                }
            }};
        }
        match op {
            // Carga y guarda.
            0xA9 | 0xA5 | 0xB5 | 0xAD | 0xBD | 0xB9 | 0xA1 | 0xB1 => {
                self.a = leer!();
                self.nz(self.a);
            }
            0xA2 | 0xA6 | 0xB6 | 0xAE | 0xBE => {
                self.x = leer!();
                self.nz(self.x);
            }
            0xA0 | 0xA4 | 0xB4 | 0xAC | 0xBC => {
                self.y = leer!();
                self.nz(self.y);
            }
            0x85 | 0x95 | 0x8D | 0x9D | 0x99 | 0x81 | 0x91 => guardar!(self.a),
            0x86 | 0x96 | 0x8E => guardar!(self.x),
            0x84 | 0x94 | 0x8C => guardar!(self.y),
            // Aritmetica y logica.
            0x69 | 0x65 | 0x75 | 0x6D | 0x7D | 0x79 | 0x61 | 0x71 => {
                let v = leer!();
                self.adc(v);
            }
            0xE9 | 0xE5 | 0xF5 | 0xED | 0xFD | 0xF9 | 0xE1 | 0xF1 => {
                let v = leer!();
                self.sbc(v);
            }
            0x29 | 0x25 | 0x35 | 0x2D | 0x3D | 0x39 | 0x21 | 0x31 => {
                self.a &= leer!();
                self.nz(self.a);
            }
            0x09 | 0x05 | 0x15 | 0x0D | 0x1D | 0x19 | 0x01 | 0x11 => {
                self.a |= leer!();
                self.nz(self.a);
            }
            0x49 | 0x45 | 0x55 | 0x4D | 0x5D | 0x59 | 0x41 | 0x51 => {
                self.a ^= leer!();
                self.nz(self.a);
            }
            0xC9 | 0xC5 | 0xD5 | 0xCD | 0xDD | 0xD9 | 0xC1 | 0xD1 => {
                let v = leer!();
                self.comparar(self.a, v);
            }
            0xE0 | 0xE4 | 0xEC => {
                let v = leer!();
                self.comparar(self.x, v);
            }
            0xC0 | 0xC4 | 0xCC => {
                let v = leer!();
                self.comparar(self.y, v);
            }
            0x24 | 0x2C => {
                let v = leer!();
                self.bandera(Z, self.a & v == 0);
                self.p = (self.p & !(N | V)) | (v & (N | V));
            }
            // Desplazamientos.
            0x0A | 0x06 | 0x16 | 0x0E | 0x1E => cambiar!(|c: &mut M6502, v: u8| {
                c.bandera(C, v & 0x80 != 0);
                let r = v << 1;
                c.nz(r);
                r
            }),
            0x4A | 0x46 | 0x56 | 0x4E | 0x5E => cambiar!(|c: &mut M6502, v: u8| {
                c.bandera(C, v & 1 != 0);
                let r = v >> 1;
                c.nz(r);
                r
            }),
            0x2A | 0x26 | 0x36 | 0x2E | 0x3E => cambiar!(|c: &mut M6502, v: u8| {
                let r = (v << 1) | (c.p & C);
                c.bandera(C, v & 0x80 != 0);
                c.nz(r);
                r
            }),
            0x6A | 0x66 | 0x76 | 0x6E | 0x7E => cambiar!(|c: &mut M6502, v: u8| {
                let r = (v >> 1) | ((c.p & C) << 7);
                c.bandera(C, v & 1 != 0);
                c.nz(r);
                r
            }),
            0xE6 | 0xF6 | 0xEE | 0xFE => cambiar!(|c: &mut M6502, v: u8| {
                let r = v.wrapping_add(1);
                c.nz(r);
                r
            }),
            0xC6 | 0xD6 | 0xCE | 0xDE => cambiar!(|c: &mut M6502, v: u8| {
                let r = v.wrapping_sub(1);
                c.nz(r);
                r
            }),
            // Registros.
            0xE8 => {
                self.x = self.x.wrapping_add(1);
                self.nz(self.x);
            }
            0xC8 => {
                self.y = self.y.wrapping_add(1);
                self.nz(self.y);
            }
            0xCA => {
                self.x = self.x.wrapping_sub(1);
                self.nz(self.x);
            }
            0x88 => {
                self.y = self.y.wrapping_sub(1);
                self.nz(self.y);
            }
            0xAA => {
                self.x = self.a;
                self.nz(self.x);
            }
            0xA8 => {
                self.y = self.a;
                self.nz(self.y);
            }
            0x8A => {
                self.a = self.x;
                self.nz(self.a);
            }
            0x98 => {
                self.a = self.y;
                self.nz(self.a);
            }
            0xBA => {
                self.x = self.s;
                self.nz(self.x);
            }
            0x9A => self.s = self.x,
            // Pila.
            0x48 => {
                self.meter(m, self.a);
                ciclos = 3;
            }
            0x08 => {
                self.meter(m, self.p | B | U);
                ciclos = 3;
            }
            0x68 => {
                self.a = self.sacar(m);
                self.nz(self.a);
                ciclos = 4;
            }
            0x28 => {
                self.p = (self.sacar(m) | U) & !B;
                ciclos = 4;
            }
            // Banderas.
            0x18 => self.p &= !C,
            0x38 => self.p |= C,
            0x58 => self.p &= !I,
            0x78 => self.p |= I,
            0xB8 => self.p &= !V,
            0xD8 => self.p &= !D,
            0xF8 => self.p |= D,
            // Saltos.
            0x4C => {
                self.pc = self.traer16(m);
                ciclos = 3;
            }
            0x6C => {
                let p = self.traer16(m);
                // El fallo de siempre: el byte alto no cruza de pagina.
                let alto = (p & 0xFF00) | (p.wrapping_add(1) & 0x00FF);
                self.pc = m.leer(p) as u16 | (m.leer(alto) as u16) << 8;
            }
            0x20 => {
                let destino = self.traer16(m);
                let vuelta = self.pc.wrapping_sub(1);
                self.meter(m, (vuelta >> 8) as u8);
                self.meter(m, vuelta as u8);
                self.pc = destino;
                ciclos = 6;
            }
            0x60 => {
                let lo = self.sacar(m) as u16;
                self.pc = (lo | (self.sacar(m) as u16) << 8).wrapping_add(1);
                ciclos = 6;
            }
            0x40 => {
                self.p = (self.sacar(m) | U) & !B;
                let lo = self.sacar(m) as u16;
                self.pc = lo | (self.sacar(m) as u16) << 8;
                ciclos = 6;
            }
            0x00 => {
                self.pc = self.pc.wrapping_add(1);
                self.interrumpir(m, 0xFFFE, true);
                ciclos = 7;
            }
            0x10 => rama!(self.p & N == 0),
            0x30 => rama!(self.p & N != 0),
            0x50 => rama!(self.p & V == 0),
            0x70 => rama!(self.p & V != 0),
            0x90 => rama!(self.p & C == 0),
            0xB0 => rama!(self.p & C != 0),
            0xD0 => rama!(self.p & Z == 0),
            0xF0 => rama!(self.p & Z != 0),
            0xEA => {}
            // Sin documentar: se salta su operando.
            _ => {
                if !matches!(modo, Imp | Acc) {
                    let _ = self.direccion(m, if modo == Rel || modo == Ind { Inm } else { modo });
                    if modo == Ind {
                        self.pc = self.pc.wrapping_add(1);
                    }
                }
            }
        }
        self.ciclos += ciclos as u64;
        ciclos
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    struct Ram(Vec<u8>);
    impl Bus for Ram {
        fn leer(&mut self, d: u16) -> u8 {
            self.0[d as usize]
        }
        fn escribir(&mut self, d: u16, v: u8) {
            self.0[d as usize] = v;
        }
    }

    #[test]
    fn sumas_saltos_y_pila() {
        let mut m = Ram(vec![0; 0x10000]);
        // LDX #5; LDA #0; CLC; bucle: ADC #3; DEX; BNE bucle; JSR $0300; STA $10; BRK
        let prog = [0xA2, 5, 0xA9, 0, 0x18, 0x69, 3, 0xCA, 0xD0, 0xFB, 0x20, 0x00, 0x03, 0x85, 0x10, 0x00];
        m.0[0x200..0x200 + prog.len()].copy_from_slice(&prog);
        // $0300: ASL A; RTS
        m.0[0x300..0x302].copy_from_slice(&[0x0A, 0x60]);
        let mut c = M6502::nuevo();
        c.pc = 0x200;
        let mut ciclos = 0;
        while m.0[c.pc as usize] != 0x00 {
            ciclos += c.paso(&mut m);
        }
        assert_eq!(m.0[0x10], 30);
        assert_eq!(c.x, 0);
        assert_eq!(c.s, 0xFD);
        // 2+2+2 + 5x(2+2+3) - 1 (la ultima rama no salta) + 6+2+6 + 3
        assert_eq!(ciclos, 6 + 35 - 1 + 14 + 3);
    }

    /// La prueba de Klaus Dormann, que pasa por todas las instrucciones
    /// documentadas y el modo decimal. No viene con WTune: si el binario
    /// esta en `tools/tests/externos/`, se pasa; si no, no se prueba.
    #[test]
    fn la_prueba_funcional_de_klaus_si_esta() {
        let ruta = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/tests/externos/6502_functional_test.bin");
        let Ok(bin) = std::fs::read(ruta) else {
            eprintln!("sin {ruta}: no se pasa");
            return;
        };
        let mut m = Ram(bin);
        m.0.resize(0x10000, 0);
        let mut c = M6502::nuevo();
        c.pc = 0x400;
        let mut antes = 0xFFFF;
        for _ in 0..200_000_000u64 {
            if c.pc == antes {
                break;
            }
            antes = c.pc;
            c.paso(&mut m);
        }
        // Se queda dando vueltas en 0x3469 cuando todo ha ido bien; en
        // cualquier otro sitio, es la prueba que ha fallado.
        assert_eq!(c.pc, 0x3469, "atrapado en {:#06x}", c.pc);
    }
}
