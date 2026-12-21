//! El R3000A: la CPU de la PlayStation. Un MIPS de 32 bits de la primera
//! generacion: 32 registros (el cero vale siempre cero), multiplicacion y
//! division aparte (HI y LO), y saltos que se toman una instruccion
//! despues (la que va detras del salto se ejecuta siempre).
//!
//! No se lleva el retardo de las cargas de memoria (en la consola, el valor
//! leido llega una instruccion tarde): los programas de musica no dependen
//! de el.

pub trait BusR3000 {
    fn leer8(&mut self, dir: u32) -> u8;
    fn leer16(&mut self, dir: u32) -> u16;
    fn leer32(&mut self, dir: u32) -> u32;
    fn escribir8(&mut self, dir: u32, v: u8);
    fn escribir16(&mut self, dir: u32, v: u16);
    fn escribir32(&mut self, dir: u32, v: u32);
}

/// Lo que ha pasado al ejecutar una instruccion y tiene que atender quien
/// lleva la consola.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Evento {
    Nada,
    /// Una llamada al sistema (SYSCALL).
    Syscall,
    Break,
    /// Una instruccion que esta CPU no tiene.
    Invalida(u32),
}

#[derive(Clone, Debug)]
pub struct R3000 {
    pub r: [u32; 32],
    pub hi: u32,
    pub lo: u32,
    /// La instruccion que se va a ejecutar y la siguiente (que puede ser el
    /// destino de un salto ya tomado).
    pub pc: u32,
    pub pc_siguiente: u32,
    /// Del coprocesador de sistema: el estado, la causa de la ultima
    /// excepcion y a donde volver.
    pub sr: u32,
    pub causa: u32,
    pub epc: u32,
    /// Si la instruccion en curso va detras de un salto.
    en_retardo: bool,
    salto_pendiente: bool,
}

impl Default for R3000 {
    fn default() -> Self {
        R3000::nuevo(0)
    }
}

impl R3000 {
    pub fn nuevo(pc: u32) -> R3000 {
        R3000 { r: [0; 32], hi: 0, lo: 0, pc, pc_siguiente: pc.wrapping_add(4), sr: 0, causa: 0, epc: 0, en_retardo: false, salto_pendiente: false }
    }

    /// Pone la CPU a ejecutar en otra direccion.
    pub fn saltar_a(&mut self, pc: u32) {
        self.pc = pc;
        self.pc_siguiente = pc.wrapping_add(4);
        self.salto_pendiente = false;
    }

    /// Entra en una excepcion (una interrupcion, una llamada al sistema):
    /// guarda a donde volver, apila el permiso de interrupciones y salta al
    /// manejador.
    pub fn excepcion(&mut self, codigo: u32, manejador: u32) {
        // Si la instruccion interrumpida va detras de un salto, se vuelve
        // al salto.
        if self.en_retardo {
            self.epc = self.pc.wrapping_sub(4);
            self.causa = (codigo << 2) | 0x8000_0000;
        } else {
            self.epc = self.pc;
            self.causa = codigo << 2;
        }
        self.sr = (self.sr & !0x3F) | ((self.sr & 0x0F) << 2);
        self.saltar_a(manejador);
    }

    /// Si lo proximo que se va a ejecutar va detras de un salto ya tomado:
    /// ahi no se puede cortar al programa.
    pub fn en_medio_de_salto(&self) -> bool {
        self.salto_pendiente
    }

    /// Entra en una interrupcion entre dos instrucciones: guarda a donde
    /// volver y apila el permiso de interrupciones. A donde se salta lo
    /// decide quien lleva la consola.
    pub fn interrumpir(&mut self) {
        self.epc = self.pc;
        self.causa = 0x400;
        self.sr = (self.sr & !0x3F) | ((self.sr & 0x0F) << 2);
    }

    /// Si las interrupciones estan permitidas.
    pub fn interrupciones_permitidas(&self) -> bool {
        self.sr & 1 != 0
    }

    fn poner(&mut self, n: u32, v: u32) {
        if n != 0 {
            self.r[n as usize] = v;
        }
    }

    /// Ejecuta una instruccion.
    pub fn paso<M: BusR3000>(&mut self, m: &mut M) -> Evento {
        let i = m.leer32(self.pc);
        let aqui = self.pc;
        self.en_retardo = self.salto_pendiente;
        self.salto_pendiente = false;
        self.pc = self.pc_siguiente;
        self.pc_siguiente = self.pc.wrapping_add(4);
        let (op, rs, rt, rd) = (i >> 26, (i >> 21) & 31, (i >> 16) & 31, (i >> 11) & 31);
        let (sh, func) = ((i >> 6) & 31, i & 63);
        let imm = i & 0xFFFF;
        let simm = imm as i16 as i32 as u32;
        let (vs, vt) = (self.r[rs as usize], self.r[rt as usize]);
        // El destino de un salto relativo se cuenta desde la instruccion
        // siguiente al salto.
        let rama = aqui.wrapping_add(4).wrapping_add(simm << 2);
        let saltar = |cpu: &mut R3000, a: u32| {
            cpu.pc_siguiente = a;
            cpu.salto_pendiente = true;
        };
        match op {
            0 => match func {
                0 => self.poner(rd, vt << sh),
                2 => self.poner(rd, vt >> sh),
                3 => self.poner(rd, ((vt as i32) >> sh) as u32),
                4 => self.poner(rd, vt << (vs & 31)),
                6 => self.poner(rd, vt >> (vs & 31)),
                7 => self.poner(rd, ((vt as i32) >> (vs & 31)) as u32),
                8 => saltar(self, vs),
                9 => {
                    self.poner(rd, aqui.wrapping_add(8));
                    saltar(self, vs);
                }
                12 => {
                    // Se deja el contador en la propia instruccion, para
                    // que quien atienda sepa donde estaba.
                    self.pc = aqui;
                    self.pc_siguiente = aqui.wrapping_add(4);
                    return Evento::Syscall;
                }
                13 => {
                    self.pc = aqui;
                    self.pc_siguiente = aqui.wrapping_add(4);
                    return Evento::Break;
                }
                16 => self.poner(rd, self.hi),
                17 => self.hi = vs,
                18 => self.poner(rd, self.lo),
                19 => self.lo = vs,
                24 => {
                    let p = (vs as i32 as i64) * (vt as i32 as i64);
                    self.lo = p as u32;
                    self.hi = (p >> 32) as u32;
                }
                25 => {
                    let p = (vs as u64) * (vt as u64);
                    self.lo = p as u32;
                    self.hi = (p >> 32) as u32;
                }
                26 => {
                    // La division entre cero no falla: da lo que da el chip.
                    let (a, b) = (vs as i32, vt as i32);
                    if b == 0 {
                        self.lo = if a >= 0 { 0xFFFF_FFFF } else { 1 };
                        self.hi = a as u32;
                    } else if a == i32::MIN && b == -1 {
                        self.lo = 0x8000_0000;
                        self.hi = 0;
                    } else {
                        self.lo = (a / b) as u32;
                        self.hi = (a % b) as u32;
                    }
                }
                27 => {
                    if vt == 0 {
                        self.lo = 0xFFFF_FFFF;
                        self.hi = vs;
                    } else {
                        self.lo = vs / vt;
                        self.hi = vs % vt;
                    }
                }
                // ADD y SUB avisarian del desbordamiento; aqui no se mira.
                32 | 33 => self.poner(rd, vs.wrapping_add(vt)),
                34 | 35 => self.poner(rd, vs.wrapping_sub(vt)),
                36 => self.poner(rd, vs & vt),
                37 => self.poner(rd, vs | vt),
                38 => self.poner(rd, vs ^ vt),
                39 => self.poner(rd, !(vs | vt)),
                42 => self.poner(rd, ((vs as i32) < (vt as i32)) as u32),
                43 => self.poner(rd, (vs < vt) as u32),
                _ => return Evento::Invalida(i),
            },
            1 => {
                // BLTZ, BGEZ y los que ademas guardan la vuelta.
                let si = if rt & 1 == 0 { (vs as i32) < 0 } else { (vs as i32) >= 0 };
                if rt & 0x1E == 0x10 {
                    self.r[31] = aqui.wrapping_add(8);
                }
                if si {
                    saltar(self, rama);
                }
            }
            2 | 3 => {
                if op == 3 {
                    self.r[31] = aqui.wrapping_add(8);
                }
                saltar(self, (aqui.wrapping_add(4) & 0xF000_0000) | ((i & 0x03FF_FFFF) << 2));
            }
            4 => {
                if vs == vt {
                    saltar(self, rama);
                }
            }
            5 => {
                if vs != vt {
                    saltar(self, rama);
                }
            }
            6 => {
                if (vs as i32) <= 0 {
                    saltar(self, rama);
                }
            }
            7 => {
                if (vs as i32) > 0 {
                    saltar(self, rama);
                }
            }
            8 | 9 => self.poner(rt, vs.wrapping_add(simm)),
            10 => self.poner(rt, ((vs as i32) < (simm as i32)) as u32),
            11 => self.poner(rt, (vs < simm) as u32),
            12 => self.poner(rt, vs & imm),
            13 => self.poner(rt, vs | imm),
            14 => self.poner(rt, vs ^ imm),
            15 => self.poner(rt, imm << 16),
            16 => match rs {
                // El coprocesador de sistema: leer y poner sus registros, y
                // volver de una excepcion.
                0 => {
                    let v = match rd {
                        12 => self.sr,
                        13 => self.causa,
                        14 => self.epc,
                        // El modelo de la CPU.
                        15 => 2,
                        _ => 0,
                    };
                    self.poner(rt, v);
                }
                4 => match rd {
                    12 => self.sr = vt,
                    13 => self.causa = (self.causa & !0x300) | (vt & 0x300),
                    14 => self.epc = vt,
                    _ => {}
                },
                16..=31 if func == 16 => self.sr = (self.sr & !0x0F) | ((self.sr >> 2) & 0x0F),
                _ => return Evento::Invalida(i),
            },
            32 => {
                let v = m.leer8(vs.wrapping_add(simm)) as i8 as i32 as u32;
                self.poner(rt, v);
            }
            33 => {
                let v = m.leer16(vs.wrapping_add(simm)) as i16 as i32 as u32;
                self.poner(rt, v);
            }
            35 => {
                let v = m.leer32(vs.wrapping_add(simm));
                self.poner(rt, v);
            }
            36 => {
                let v = m.leer8(vs.wrapping_add(simm)) as u32;
                self.poner(rt, v);
            }
            37 => {
                let v = m.leer16(vs.wrapping_add(simm)) as u32;
                self.poner(rt, v);
            }
            // Las cargas y guardados de palabras que no estan alineadas, en
            // dos mitades: la izquierda (la parte alta) y la derecha.
            34 => {
                let d = vs.wrapping_add(simm);
                let w = m.leer32(d & !3);
                let b = (d & 3) * 8;
                self.poner(rt, (vt & (0x00FF_FFFFu32 >> b)) | (w << (24 - b)));
            }
            38 => {
                let d = vs.wrapping_add(simm);
                let w = m.leer32(d & !3);
                let b = (d & 3) * 8;
                self.poner(rt, (vt & !(0xFFFF_FFFFu32 >> b)) | (w >> b));
            }
            40 => m.escribir8(vs.wrapping_add(simm), vt as u8),
            41 => m.escribir16(vs.wrapping_add(simm), vt as u16),
            43 => m.escribir32(vs.wrapping_add(simm), vt),
            42 => {
                let d = vs.wrapping_add(simm);
                let w = m.leer32(d & !3);
                let b = (d & 3) * 8;
                m.escribir32(d & !3, (w & !(0xFFFF_FFFFu32 >> (24 - b))) | (vt >> (24 - b)));
            }
            46 => {
                let d = vs.wrapping_add(simm);
                let w = m.leer32(d & !3);
                let b = (d & 3) * 8;
                m.escribir32(d & !3, (w & !(0xFFFF_FFFFu32 << b)) | (vt << b));
            }
            _ => return Evento::Invalida(i),
        }
        Evento::Nada
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    pub struct Ram(pub Vec<u8>);
    impl BusR3000 for Ram {
        fn leer8(&mut self, d: u32) -> u8 {
            self.0[(d & 0xFFFF) as usize]
        }
        fn leer16(&mut self, d: u32) -> u16 {
            u16::from_le_bytes([self.leer8(d), self.leer8(d + 1)])
        }
        fn leer32(&mut self, d: u32) -> u32 {
            self.leer16(d) as u32 | (self.leer16(d + 2) as u32) << 16
        }
        fn escribir8(&mut self, d: u32, v: u8) {
            self.0[(d & 0xFFFF) as usize] = v;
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

    // Un ensamblador de bolsillo.
    pub fn r(func: u32, rs: u32, rt: u32, rd: u32, sh: u32) -> u32 {
        (rs << 21) | (rt << 16) | (rd << 11) | (sh << 6) | func
    }
    pub fn i(op: u32, rs: u32, rt: u32, imm: i32) -> u32 {
        (op << 26) | (rs << 21) | (rt << 16) | (imm as u32 & 0xFFFF)
    }
    pub const BREAK: u32 = 13;

    fn correr(prog: &[u32]) -> (R3000, Ram) {
        let mut m = Ram(vec![0; 0x10000]);
        for (n, w) in prog.iter().enumerate() {
            m.escribir32(0x1000 + n as u32 * 4, *w);
        }
        let mut c = R3000::nuevo(0x1000);
        for _ in 0..100_000 {
            match c.paso(&mut m) {
                Evento::Nada => {}
                Evento::Break => break,
                otro => panic!("{otro:?} en {:08x}", c.pc),
            }
        }
        (c, m)
    }

    #[test]
    fn cuentas_y_saltos_con_su_instruccion_de_retardo() {
        // t0 = 5; t1 = 0; bucle: t1 += 3; t0 -= 1; BNE t0,0,bucle; (retardo)
        // t2 += 1; y al salir guarda t1 y t2.
        let (c, m) = correr(&[
            i(9, 0, 8, 5),
            i(9, 0, 9, 0),
            i(9, 9, 9, 3),
            i(9, 8, 8, -1),
            i(5, 8, 0, -3),
            i(9, 10, 10, 1),
            i(43, 0, 9, 0x100),
            i(43, 0, 10, 0x104),
            BREAK,
        ]);
        // La instruccion de detras del salto se ejecuta las cinco veces.
        assert_eq!((m.0[0x100], m.0[0x104], c.r[8], c.r[0]), (15, 5, 0, 0));
        // Una llamada y su vuelta: JAL deja en ra la direccion de dos
        // instrucciones mas alla.
        let (c, _) = correr(&[
            (3 << 26) | (0x1010 >> 2), // JAL 0x1010
            i(9, 0, 8, 1),             // (retardo) t0 = 1
            i(9, 8, 8, 100),           // a la vuelta: t0 += 100
            BREAK,
            i(9, 8, 8, 10),   // la subrutina: t0 += 10
            r(8, 31, 0, 0, 0), // JR ra
            i(9, 8, 8, 20),   // (retardo) t0 += 20
        ]);
        assert_eq!((c.r[8], c.r[31]), (131, 0x1008));
    }

    #[test]
    fn multiplicar_dividir_desplazar_y_comparar() {
        let (c, _) = correr(&[
            i(9, 0, 8, -7),
            i(9, 0, 9, 3),
            r(24, 8, 9, 0, 0), // MULT
            r(18, 0, 0, 10, 0), // MFLO t2 = -21
            r(26, 8, 9, 0, 0), // DIV
            r(18, 0, 0, 11, 0), // t3 = -2
            r(16, 0, 0, 12, 0), // MFHI t4 = -1
            r(3, 0, 8, 13, 1),  // SRA t5 = -4
            r(2, 0, 8, 14, 28), // SRL t6 = 15
            r(42, 8, 9, 15, 0), // SLT t7 = 1
            r(43, 8, 9, 16, 0), // SLTU s0 = 0
            i(15, 0, 17, 0x1234),
            i(13, 17, 17, 0x5678), // s1 = 0x12345678
            r(27, 17, 0, 0, 0),    // DIVU entre cero
            r(18, 0, 0, 18, 0),    // s2 = 0xFFFFFFFF
            BREAK,
        ]);
        assert_eq!((c.r[10] as i32, c.r[11] as i32, c.r[12] as i32, c.r[13] as i32), (-21, -2, -1, -4));
        assert_eq!((c.r[14], c.r[15], c.r[16], c.r[17], c.r[18]), (15, 1, 0, 0x1234_5678, 0xFFFF_FFFF));
    }

    #[test]
    fn la_memoria_de_todos_los_tamanos_y_sin_alinear() {
        let (c, m) = correr(&[
            i(15, 0, 8, 0x1122),
            i(13, 8, 8, 0x3344), // t0 = 0x11223344
            i(43, 0, 8, 0x200),
            i(32, 0, 9, 0x203),  // LB  = 0x11
            i(33, 0, 10, 0x200), // LH  = 0x3344
            i(15, 0, 11, 0x8899),
            i(13, 11, 11, 0xAABB), // t3 = 0x8899AABB
            i(43, 0, 11, 0x204),
            i(32, 0, 12, 0x207), // LB con signo = 0xFFFFFF88
            i(36, 0, 13, 0x207), // LBU = 0x88
            // Una palabra sin alinear en 0x201: LWR + LWL.
            i(38, 0, 14, 0x201),
            i(34, 0, 14, 0x204),
            // Y guardar otra en 0x211: SWR + SWL.
            i(46, 0, 8, 0x211),
            i(42, 0, 8, 0x214),
            i(41, 0, 8, 0x220), // SH
            i(40, 0, 8, 0x224), // SB
            BREAK,
        ]);
        assert_eq!((c.r[9], c.r[10], c.r[12], c.r[13]), (0x11, 0x3344, 0xFFFF_FF88, 0x88));
        assert_eq!(c.r[14], 0xBB11_2233);
        assert_eq!(&m.0[0x210..0x216], &[0, 0x44, 0x33, 0x22, 0x11, 0]);
        assert_eq!((&m.0[0x220..0x222], m.0[0x224]), (&[0x44u8, 0x33][..], 0x44));
    }

    #[test]
    fn las_excepciones_guardan_a_donde_volver() {
        let mut m = Ram(vec![0; 0x10000]);
        m.escribir32(0x1000, 12); // SYSCALL
        let mut c = R3000::nuevo(0x1000);
        c.sr = 1;
        assert_eq!(c.paso(&mut m), Evento::Syscall);
        assert_eq!(c.pc, 0x1000);
        c.excepcion(8, 0x80);
        assert_eq!((c.epc, c.causa, c.sr, c.pc), (0x1000, 8 << 2, 4, 0x80));
        assert!(!c.interrupciones_permitidas());
        // RFE devuelve el permiso.
        m.escribir32(0x80, (16 << 26) | (16 << 21) | 16);
        assert_eq!(c.paso(&mut m), Evento::Nada);
        assert!(c.interrupciones_permitidas());
    }
}
