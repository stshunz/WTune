//! El LR35902 de Sharp: la CPU de la Game Boy (un primo del Z80 y del 8080).
//! Hace falta para `.gbs`, que trae el programa que toca la musica.
//!
//! Todas las instrucciones, con sus ciclos de maquina (de 4 ciclos de reloj
//! cada uno). Las interrupciones se atienden si quien la usa le pasa cuales
//! estan pendientes; un reproductor de musica no las necesita.

pub use crate::m6502::Bus;

const FZ: u8 = 0x80;
const FN: u8 = 0x40;
const FH: u8 = 0x20;
const FC: u8 = 0x10;

#[derive(Clone, Debug, Default)]
pub struct Lr35902 {
    pub a: u8,
    pub f: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    pub sp: u16,
    pub pc: u16,
    pub ime: bool,
    /// EI hace efecto despues de la instruccion siguiente.
    ime_pendiente: bool,
    pub parada: bool,
}

impl Lr35902 {
    pub fn nuevo() -> Lr35902 {
        Lr35902::default()
    }

    fn bc(&self) -> u16 {
        (self.b as u16) << 8 | self.c as u16
    }
    fn de(&self) -> u16 {
        (self.d as u16) << 8 | self.e as u16
    }
    pub fn hl(&self) -> u16 {
        (self.h as u16) << 8 | self.l as u16
    }
    fn set_hl(&mut self, v: u16) {
        self.h = (v >> 8) as u8;
        self.l = v as u8;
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
    pub fn meter16<M: Bus>(&mut self, m: &mut M, v: u16) {
        self.sp = self.sp.wrapping_sub(1);
        m.escribir(self.sp, (v >> 8) as u8);
        self.sp = self.sp.wrapping_sub(1);
        m.escribir(self.sp, v as u8);
    }
    fn sacar16<M: Bus>(&mut self, m: &mut M) -> u16 {
        let lo = m.leer(self.sp) as u16;
        self.sp = self.sp.wrapping_add(1);
        let hi = m.leer(self.sp) as u16;
        self.sp = self.sp.wrapping_add(1);
        lo | hi << 8
    }

    /// Los registros por su numero en el codigo de la instruccion:
    /// B C D E H L (HL) A.
    fn r<M: Bus>(&mut self, m: &mut M, i: u8) -> u8 {
        match i & 7 {
            0 => self.b,
            1 => self.c,
            2 => self.d,
            3 => self.e,
            4 => self.h,
            5 => self.l,
            6 => m.leer(self.hl()),
            _ => self.a,
        }
    }
    fn set_r<M: Bus>(&mut self, m: &mut M, i: u8, v: u8) {
        match i & 7 {
            0 => self.b = v,
            1 => self.c = v,
            2 => self.d = v,
            3 => self.e = v,
            4 => self.h = v,
            5 => self.l = v,
            6 => m.escribir(self.hl(), v),
            _ => self.a = v,
        }
    }

    /// Los pares por su numero: BC DE HL SP.
    fn rp(&self, i: u8) -> u16 {
        match i & 3 {
            0 => self.bc(),
            1 => self.de(),
            2 => self.hl(),
            _ => self.sp,
        }
    }
    fn set_rp(&mut self, i: u8, v: u16) {
        match i & 3 {
            0 => {
                self.b = (v >> 8) as u8;
                self.c = v as u8;
            }
            1 => {
                self.d = (v >> 8) as u8;
                self.e = v as u8;
            }
            2 => self.set_hl(v),
            _ => self.sp = v,
        }
    }

    fn flags(&mut self, z: bool, n: bool, h: bool, c: bool) {
        self.f = if z { FZ } else { 0 } | if n { FN } else { 0 } | if h { FH } else { 0 } | if c { FC } else { 0 };
    }

    /// Las ocho operaciones de la ALU sobre A: ADD ADC SUB SBC AND XOR OR CP.
    fn alu(&mut self, cual: u8, v: u8) {
        let a = self.a;
        let c = (self.f & FC != 0) as u8;
        match cual & 7 {
            0 | 1 => {
                let c = if cual & 7 == 1 { c } else { 0 };
                let r = a as u16 + v as u16 + c as u16;
                self.flags(r as u8 == 0, false, (a & 15) + (v & 15) + c > 15, r > 0xFF);
                self.a = r as u8;
            }
            2 | 3 | 7 => {
                let c = if cual & 7 == 3 { c } else { 0 };
                let r = (a as i16) - (v as i16) - (c as i16);
                self.flags(r as u8 == 0, true, (a & 15) < (v & 15) + c, r < 0);
                if cual & 7 != 7 {
                    self.a = r as u8;
                }
            }
            4 => {
                self.a &= v;
                self.flags(self.a == 0, false, true, false);
            }
            5 => {
                self.a ^= v;
                self.flags(self.a == 0, false, false, false);
            }
            _ => {
                self.a |= v;
                self.flags(self.a == 0, false, false, false);
            }
        }
    }

    fn condicion(&self, i: u8) -> bool {
        match i & 3 {
            0 => self.f & FZ == 0,
            1 => self.f & FZ != 0,
            2 => self.f & FC == 0,
            _ => self.f & FC != 0,
        }
    }

    /// SP mas un byte con signo, con las banderas de la suma de 8 bits.
    fn sp_mas(&mut self, e: u8) -> u16 {
        let sp = self.sp;
        let r = sp.wrapping_add(e as i8 as u16);
        self.flags(false, false, (sp & 15) + (e as u16 & 15) > 15, (sp & 0xFF) + e as u16 > 0xFF);
        r
    }

    /// Ejecuta una instruccion (o atiende una interrupcion de las de
    /// `pendientes`, los bits de IE y IF juntos). Devuelve los ciclos de
    /// reloj gastados.
    pub fn paso<M: Bus>(&mut self, m: &mut M, pendientes: u8) -> u32 {
        if pendientes & 0x1F != 0 {
            self.parada = false;
            if self.ime {
                self.ime = false;
                let n = pendientes.trailing_zeros() as u16;
                // Quien llama es quien borra el bit de IF.
                self.meter16(m, self.pc);
                self.pc = 0x40 + n * 8;
                return 20;
            }
        }
        if self.parada {
            return 4;
        }
        if self.ime_pendiente {
            self.ime_pendiente = false;
            self.ime = true;
        }
        let op = self.traer(m);
        let mc: u32 = match op {
            0x00 => 1,
            0x10 => {
                // STOP: se salta su segundo byte.
                self.pc = self.pc.wrapping_add(1);
                1
            }
            0x76 => {
                self.parada = true;
                1
            }
            // LD r,r
            0x40..=0x7F => {
                let v = self.r(m, op);
                self.set_r(m, op >> 3, v);
                if op & 7 == 6 || (op >> 3) & 7 == 6 { 2 } else { 1 }
            }
            // ALU con registro
            0x80..=0xBF => {
                let v = self.r(m, op);
                self.alu(op >> 3, v);
                if op & 7 == 6 { 2 } else { 1 }
            }
            _ => match op & 0xC7 {
                // LD r,n
                0x06 => {
                    let v = self.traer(m);
                    self.set_r(m, op >> 3, v);
                    if (op >> 3) & 7 == 6 { 3 } else { 2 }
                }
                // INC r / DEC r
                0x04 => {
                    let v = self.r(m, op >> 3);
                    let r = v.wrapping_add(1);
                    self.f = (self.f & FC) | if r == 0 { FZ } else { 0 } | if v & 15 == 15 { FH } else { 0 };
                    self.set_r(m, op >> 3, r);
                    if (op >> 3) & 7 == 6 { 3 } else { 1 }
                }
                0x05 => {
                    let v = self.r(m, op >> 3);
                    let r = v.wrapping_sub(1);
                    self.f = (self.f & FC) | FN | if r == 0 { FZ } else { 0 } | if v & 15 == 0 { FH } else { 0 };
                    self.set_r(m, op >> 3, r);
                    if (op >> 3) & 7 == 6 { 3 } else { 1 }
                }
                // ALU con inmediato
                0xC6 => {
                    let v = self.traer(m);
                    self.alu(op >> 3, v);
                    2
                }
                // RST
                0xC7 => {
                    self.meter16(m, self.pc);
                    self.pc = (op & 0x38) as u16;
                    4
                }
                _ => self.resto(m, op),
            },
        };
        mc * 4
    }

    fn resto<M: Bus>(&mut self, m: &mut M, op: u8) -> u32 {
        match op {
            // LD rp,nn
            0x01 | 0x11 | 0x21 | 0x31 => {
                let v = self.traer16(m);
                self.set_rp(op >> 4, v);
                3
            }
            0x02 => {
                m.escribir(self.bc(), self.a);
                2
            }
            0x12 => {
                m.escribir(self.de(), self.a);
                2
            }
            0x0A => {
                self.a = m.leer(self.bc());
                2
            }
            0x1A => {
                self.a = m.leer(self.de());
                2
            }
            0x22 | 0x32 => {
                let hl = self.hl();
                m.escribir(hl, self.a);
                self.set_hl(if op == 0x22 { hl.wrapping_add(1) } else { hl.wrapping_sub(1) });
                2
            }
            0x2A | 0x3A => {
                let hl = self.hl();
                self.a = m.leer(hl);
                self.set_hl(if op == 0x2A { hl.wrapping_add(1) } else { hl.wrapping_sub(1) });
                2
            }
            // INC rp / DEC rp
            0x03 | 0x13 | 0x23 | 0x33 => {
                self.set_rp(op >> 4, self.rp(op >> 4).wrapping_add(1));
                2
            }
            0x0B | 0x1B | 0x2B | 0x3B => {
                self.set_rp(op >> 4, self.rp(op >> 4).wrapping_sub(1));
                2
            }
            // ADD HL,rp
            0x09 | 0x19 | 0x29 | 0x39 => {
                let (hl, v) = (self.hl(), self.rp(op >> 4));
                let r = hl as u32 + v as u32;
                self.f = (self.f & FZ) | if (hl & 0xFFF) + (v & 0xFFF) > 0xFFF { FH } else { 0 } | if r > 0xFFFF { FC } else { 0 };
                self.set_hl(r as u16);
                2
            }
            0x08 => {
                let d = self.traer16(m);
                m.escribir(d, self.sp as u8);
                m.escribir(d.wrapping_add(1), (self.sp >> 8) as u8);
                5
            }
            // Giros de A: como los de CB pero con Z siempre a cero.
            0x07 | 0x0F | 0x17 | 0x1F => {
                let v = self.a;
                self.a = self.girar(op >> 3, v);
                self.f &= FC;
                1
            }
            0x27 => {
                // DAA
                let mut a = self.a;
                let mut c = self.f & FC != 0;
                if self.f & FN == 0 {
                    if c || a > 0x99 {
                        a = a.wrapping_add(0x60);
                        c = true;
                    }
                    if self.f & FH != 0 || a & 0x0F > 9 {
                        a = a.wrapping_add(6);
                    }
                } else {
                    if c {
                        a = a.wrapping_sub(0x60);
                    }
                    if self.f & FH != 0 {
                        a = a.wrapping_sub(6);
                    }
                }
                self.a = a;
                self.f = (self.f & FN) | if a == 0 { FZ } else { 0 } | if c { FC } else { 0 };
                1
            }
            0x2F => {
                self.a = !self.a;
                self.f |= FN | FH;
                1
            }
            0x37 => {
                self.f = (self.f & FZ) | FC;
                1
            }
            0x3F => {
                self.f = (self.f & FZ) | ((self.f ^ FC) & FC);
                1
            }
            // JR
            0x18 => {
                let e = self.traer(m) as i8;
                self.pc = self.pc.wrapping_add(e as u16);
                3
            }
            0x20 | 0x28 | 0x30 | 0x38 => {
                let e = self.traer(m) as i8;
                if self.condicion(op >> 3) {
                    self.pc = self.pc.wrapping_add(e as u16);
                    3
                } else {
                    2
                }
            }
            // RET cc / RET / RETI
            0xC0 | 0xC8 | 0xD0 | 0xD8 => {
                if self.condicion(op >> 3) {
                    self.pc = self.sacar16(m);
                    5
                } else {
                    2
                }
            }
            0xC9 | 0xD9 => {
                self.pc = self.sacar16(m);
                if op == 0xD9 {
                    self.ime = true;
                }
                4
            }
            // POP / PUSH: BC DE HL AF
            0xC1 | 0xD1 | 0xE1 => {
                let v = self.sacar16(m);
                self.set_rp(op >> 4, v);
                3
            }
            0xF1 => {
                let v = self.sacar16(m);
                self.a = (v >> 8) as u8;
                self.f = v as u8 & 0xF0;
                3
            }
            0xC5 | 0xD5 | 0xE5 => {
                let v = self.rp(op >> 4);
                self.meter16(m, v);
                4
            }
            0xF5 => {
                let v = (self.a as u16) << 8 | self.f as u16;
                self.meter16(m, v);
                4
            }
            // JP
            0xC3 => {
                self.pc = self.traer16(m);
                4
            }
            0xC2 | 0xCA | 0xD2 | 0xDA => {
                let d = self.traer16(m);
                if self.condicion(op >> 3) {
                    self.pc = d;
                    4
                } else {
                    3
                }
            }
            0xE9 => {
                self.pc = self.hl();
                1
            }
            // CALL
            0xCD => {
                let d = self.traer16(m);
                self.meter16(m, self.pc);
                self.pc = d;
                6
            }
            0xC4 | 0xCC | 0xD4 | 0xDC => {
                let d = self.traer16(m);
                if self.condicion(op >> 3) {
                    self.meter16(m, self.pc);
                    self.pc = d;
                    6
                } else {
                    3
                }
            }
            // La pagina alta de memoria.
            0xE0 => {
                let n = self.traer(m);
                m.escribir(0xFF00 | n as u16, self.a);
                3
            }
            0xF0 => {
                let n = self.traer(m);
                self.a = m.leer(0xFF00 | n as u16);
                3
            }
            0xE2 => {
                m.escribir(0xFF00 | self.c as u16, self.a);
                2
            }
            0xF2 => {
                self.a = m.leer(0xFF00 | self.c as u16);
                2
            }
            0xEA => {
                let d = self.traer16(m);
                m.escribir(d, self.a);
                4
            }
            0xFA => {
                let d = self.traer16(m);
                self.a = m.leer(d);
                4
            }
            0xE8 => {
                let e = self.traer(m);
                self.sp = self.sp_mas(e);
                4
            }
            0xF8 => {
                let e = self.traer(m);
                let r = self.sp_mas(e);
                self.set_hl(r);
                3
            }
            0xF9 => {
                self.sp = self.hl();
                2
            }
            0xF3 => {
                self.ime = false;
                self.ime_pendiente = false;
                1
            }
            0xFB => {
                self.ime_pendiente = true;
                1
            }
            0xCB => {
                let op = self.traer(m);
                let en_memoria = op & 7 == 6;
                let v = self.r(m, op);
                match op >> 6 {
                    0 => {
                        let r = self.girar(op >> 3, v);
                        self.set_r(m, op, r);
                        if en_memoria { 4 } else { 2 }
                    }
                    1 => {
                        // BIT
                        self.f = (self.f & FC) | FH | if v & (1 << ((op >> 3) & 7)) == 0 { FZ } else { 0 };
                        if en_memoria { 3 } else { 2 }
                    }
                    2 => {
                        self.set_r(m, op, v & !(1 << ((op >> 3) & 7)));
                        if en_memoria { 4 } else { 2 }
                    }
                    _ => {
                        self.set_r(m, op, v | (1 << ((op >> 3) & 7)));
                        if en_memoria { 4 } else { 2 }
                    }
                }
            }
            // Los huecos del juego de instrucciones: no hacen nada.
            _ => 1,
        }
    }

    /// RLC RRC RL RR SLA SRA SWAP SRL, con sus banderas.
    fn girar(&mut self, cual: u8, v: u8) -> u8 {
        let c = (self.f & FC != 0) as u8;
        let (r, sale) = match cual & 7 {
            0 => (v.rotate_left(1), v >> 7),
            1 => (v.rotate_right(1), v & 1),
            2 => (v << 1 | c, v >> 7),
            3 => (v >> 1 | c << 7, v & 1),
            4 => (v << 1, v >> 7),
            5 => (v >> 1 | (v & 0x80), v & 1),
            6 => (v.rotate_left(4), 0),
            _ => (v >> 1, v & 1),
        };
        self.flags(r == 0, false, false, sale != 0);
        r
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Una Game Boy minima: ROM de 32K, RAM, el puerto serie (por donde las
    /// pruebas de Blargg dicen lo que pasa) y el temporizador.
    struct Gb {
        mem: Vec<u8>,
        dicho: String,
        div: u16,
    }
    impl Bus for Gb {
        fn leer(&mut self, d: u16) -> u8 {
            match d {
                0xFF44 => 0x90,
                0xFF04 => (self.div >> 8) as u8,
                _ => self.mem[d as usize],
            }
        }
        fn escribir(&mut self, d: u16, v: u8) {
            if d < 0x8000 {
                return;
            }
            if d == 0xFF02 && v == 0x81 {
                self.dicho.push(self.mem[0xFF01] as char);
            }
            self.mem[d as usize] = v;
        }
    }

    fn correr(rom: &[u8], instrucciones: u64) -> String {
        let mut m = Gb { mem: vec![0; 0x10000], dicho: String::new(), div: 0 };
        m.mem[..rom.len()].copy_from_slice(rom);
        let mut c = Lr35902::nuevo();
        // Como lo deja el arranque de la consola.
        c.a = 0x01;
        c.f = 0xB0;
        c.c = 0x13;
        c.e = 0xD8;
        c.h = 0x01;
        c.l = 0x4D;
        c.sp = 0xFFFE;
        c.pc = 0x100;
        let mut cuenta_tima = 0u32;
        for _ in 0..instrucciones {
            let pend = m.mem[0xFFFF] & m.mem[0xFF0F];
            let ime = c.ime;
            let t = c.paso(&mut m, pend);
            if ime && pend & 0x1F != 0 && t == 20 {
                m.mem[0xFF0F] &= !(1 << pend.trailing_zeros());
            }
            m.div = m.div.wrapping_add(t as u16);
            // El temporizador, para la prueba de interrupciones.
            let tac = m.mem[0xFF07];
            if tac & 4 != 0 {
                cuenta_tima += t;
                let periodo = [1024, 16, 64, 256][(tac & 3) as usize];
                while cuenta_tima >= periodo {
                    cuenta_tima -= periodo;
                    let (v, desborda) = m.mem[0xFF05].overflowing_add(1);
                    m.mem[0xFF05] = if desborda { m.mem[0xFF06] } else { v };
                    if desborda {
                        m.mem[0xFF0F] |= 4;
                    }
                }
            }
            if m.dicho.contains("Passed") || m.dicho.contains("Failed") {
                break;
            }
        }
        m.dicho
    }

    #[test]
    fn sumas_saltos_y_pila() {
        // LD B,5; XOR A; bucle: ADD A,3; DEC B; JR NZ,bucle; CALL 0x0150;
        // LD (0xC000),A; y avisa por el puerto serie con una 'P'.
        let mut rom = vec![0u8; 0x8000];
        let prog = [0x06, 5, 0xAF, 0xC6, 3, 0x05, 0x20, 0xFB, 0xCD, 0x50, 0x01, 0xEA, 0x00, 0xC0, 0x3E, b'P', 0xE0, 0x01, 0x3E, 0x81, 0xE0, 0x02, 0x18, 0xFE];
        rom[0x100..0x100 + prog.len()].copy_from_slice(&prog);
        // 0x0150: SLA A; DAA; RET  (15 x 2 = 30 = 0x1E -> DAA no cambia nada tras SLA: H=0, 0x1E -> 0x24)
        rom[0x150..0x154].copy_from_slice(&[0xCB, 0x27, 0x27, 0xC9]);
        assert_eq!(correr(&rom, 1000), "P");
    }

    /// Las pruebas de instrucciones de Blargg, una por una. No vienen con
    /// WTune: si estan en `tools/tests/externos/gb/`, se pasan.
    #[test]
    fn las_pruebas_de_blargg_si_estan() {
        let carpeta = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/tests/externos/gb");
        let Ok(dir) = std::fs::read_dir(carpeta) else {
            eprintln!("sin {carpeta}: no se pasan");
            return;
        };
        let mut roms: Vec<_> = dir.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().map(|e| e == "gb").unwrap_or(false)).collect();
        roms.sort();
        let mut malas = Vec::new();
        for r in &roms {
            let dicho = correr(&std::fs::read(r).unwrap(), 60_000_000);
            if !dicho.contains("Passed") {
                malas.push(format!("{}: {}", r.file_name().unwrap().to_string_lossy(), dicho.replace('\n', " ")));
            }
        }
        assert!(malas.is_empty(), "{} de {} fallan: {:?}", malas.len(), roms.len(), malas);
    }
}
