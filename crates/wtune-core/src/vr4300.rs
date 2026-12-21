//! El VR4300: la CPU de la Nintendo 64. Un MIPS de 64 bits (el hermano
//! mayor del de la PlayStation, `r3000.rs`): registros de 64 bits, saltos
//! «probables» (que se saltan la instruccion de detras si no se dan),
//! numeros con coma (coprocesador 1), una tabla de traduccion de
//! direcciones (TLB) y un contador que avanza con las instrucciones y
//! avisa al llegar a un valor.
//!
//! Lo que hace cada instruccion es lo del manual del MIPS; los detalles
//! dudosos (el contador a dos por instruccion, los registros de coma en sus
//! dos modos, que hace una division por cero) siguen al interprete de
//! lazyusf2 (que es el de mupen64plus), para que los USF se comporten como
//! alli.

pub trait Bus64 {
    fn leer8(&mut self, fis: u32) -> u8;
    fn leer16(&mut self, fis: u32) -> u16;
    fn leer32(&mut self, fis: u32) -> u32;
    fn escribir8(&mut self, fis: u32, v: u8);
    fn escribir16(&mut self, fis: u32, v: u16);
    fn escribir32(&mut self, fis: u32, v: u32);
}

// Los registros del coprocesador de sistema que se usan por su nombre.
pub const INDICE: usize = 0;
pub const ENTRADA_BAJA0: usize = 2;
pub const ENTRADA_BAJA1: usize = 3;
pub const CONTEXTO: usize = 4;
pub const MASCARA: usize = 5;
pub const DIR_MALA: usize = 8;
pub const CUENTA: usize = 9;
pub const ENTRADA_ALTA: usize = 10;
pub const COMPARAR: usize = 11;
pub const ESTADO: usize = 12;
pub const CAUSA: usize = 13;
pub const EPC: usize = 14;

#[derive(Clone, Copy, Default, Debug)]
pub struct Traduccion {
    pub mascara: u32,
    pub alta: u32,
    pub baja0: u32,
    pub baja1: u32,
}

pub struct Vr4300 {
    pub r: [u64; 32],
    pub hi: u64,
    pub lo: u64,
    pub pc: u32,
    pub sig: u32,
    /// Los registros de coma, de 64 bits.
    pub f: [u64; 32],
    pub fcr31: u32,
    pub cp0: [u32; 32],
    pub tlb: [Traduccion; 32],
    /// El contador: dos por instruccion.
    pub cuenta: u32,
    ll: bool,
    /// La instruccion en curso y si va detras de un salto.
    actual: u32,
    retardo: bool,
    salto: bool,
    /// Hay que mirar si toca atender una interrupcion.
    pub revisar: bool,
    /// El programa ha tocado el contador o el valor de aviso.
    pub reloj_tocado: bool,
    /// El programa esta dando vueltas en el sitio.
    pub ocioso: bool,
    pub rarezas: u32,
}

fn redondear(x: f64, modo: u32) -> f64 {
    match modo & 3 {
        0 => x.round_ties_even(),
        1 => x.trunc(),
        2 => x.ceil(),
        _ => x.floor(),
    }
}

impl Vr4300 {
    pub fn nuevo(pc: u32) -> Vr4300 {
        Vr4300 { r: [0; 32], hi: 0, lo: 0, pc, sig: pc.wrapping_add(4), f: [0; 32], fcr31: 0, cp0: [0; 32], tlb: [Traduccion::default(); 32], cuenta: 0, ll: false, actual: pc, retardo: false, salto: false, revisar: true, reloj_tocado: true, ocioso: false, rarezas: 0 }
    }

    pub fn saltar_a(&mut self, pc: u32) {
        self.pc = pc;
        self.sig = pc.wrapping_add(4);
        self.salto = false;
    }

    /// Si hay una interrupcion pedida y permitida.
    pub fn interrupcion_lista(&self) -> bool {
        let st = self.cp0[ESTADO];
        st & 7 == 1 && st & self.cp0[CAUSA] & 0xFF00 != 0
    }

    /// Entra en la interrupcion, entre dos instrucciones.
    pub fn interrumpir(&mut self) {
        self.actual = self.pc;
        self.retardo = self.salto;
        self.excepcion(0, 0, 0x8000_0180);
    }

    fn excepcion(&mut self, codigo: u32, coprocesador: u32, vector: u32) {
        let antes = self.cp0[ESTADO];
        self.cp0[CAUSA] = (self.cp0[CAUSA] & 0xFF00) | (codigo << 2) | (coprocesador << 28);
        if antes & 2 == 0 {
            if self.retardo {
                self.cp0[EPC] = self.actual.wrapping_sub(4);
                self.cp0[CAUSA] |= 0x8000_0000;
            } else {
                self.cp0[EPC] = self.actual;
            }
        }
        self.cp0[ESTADO] |= 2;
        self.saltar_a(if antes & 2 == 0 { vector } else { 0x8000_0180 });
    }

    /// La entrada de la tabla que traduce `v`, y si le toca la mitad impar.
    fn entrada(&self, v: u32) -> Option<(usize, bool)> {
        self.tlb.iter().enumerate().find_map(|(n, e)| {
            let m = e.mascara | 0x1FFF;
            ((v & !m) == (e.alta & !m)).then_some((n, v & ((m >> 1) + 1) != 0))
        })
    }

    /// La direccion fisica de una virtual. Si no hay traduccion, entra en
    /// la excepcion y no devuelve nada.
    fn fisica(&mut self, v: u32, escribe: bool) -> Option<u32> {
        if v & 0xC000_0000 == 0x8000_0000 {
            return Some(v & 0x1FFF_FFFF);
        }
        let hallada = self.entrada(v);
        if let Some((n, impar)) = hallada {
            let e = self.tlb[n];
            let baja = if impar { e.baja1 } else { e.baja0 };
            if baja & 2 != 0 {
                let m = (e.mascara | 0x1FFF) >> 1;
                return Some(((((baja >> 6) & 0xF_FFFF) << 12) & !m) | (v & m));
            }
        }
        self.cp0[DIR_MALA] = v;
        self.cp0[CONTEXTO] = (self.cp0[CONTEXTO] & 0xFF80_000F) | ((v >> 9) & 0x007F_FFF0);
        self.cp0[ENTRADA_ALTA] = v & 0xFFFF_E000;
        self.excepcion(if escribe { 3 } else { 2 }, 0, if hallada.is_some() { 0x8000_0180 } else { 0x8000_0000 });
        None
    }

    fn p(&mut self, n: usize, v: u64) {
        if n != 0 {
            self.r[n] = v;
        }
    }
    fn p32(&mut self, n: usize, v: u32) {
        self.p(n, v as i32 as i64 as u64);
    }

    fn l8<B: Bus64>(&mut self, b: &mut B, v: u32) -> Option<u8> {
        let f = self.fisica(v, false)?;
        Some(b.leer8(f))
    }
    fn l16<B: Bus64>(&mut self, b: &mut B, v: u32) -> Option<u16> {
        let f = self.fisica(v, false)?;
        Some(b.leer16(f))
    }
    fn l32<B: Bus64>(&mut self, b: &mut B, v: u32) -> Option<u32> {
        let f = self.fisica(v, false)?;
        Some(b.leer32(f))
    }
    fn l64<B: Bus64>(&mut self, b: &mut B, v: u32) -> Option<u64> {
        let f = self.fisica(v, false)?;
        Some(((b.leer32(f) as u64) << 32) | b.leer32(f.wrapping_add(4)) as u64)
    }
    fn e32<B: Bus64>(&mut self, b: &mut B, v: u32, x: u32) -> Option<()> {
        let f = self.fisica(v, true)?;
        b.escribir32(f, x);
        Some(())
    }
    fn e64<B: Bus64>(&mut self, b: &mut B, v: u32, x: u64) -> Option<()> {
        let f = self.fisica(v, true)?;
        b.escribir32(f, (x >> 32) as u32);
        b.escribir32(f.wrapping_add(4), x as u32);
        Some(())
    }

    // Los registros de coma: con el bit FR del estado, 32 de 64 bits; sin
    // el, los numeros dobles ocupan una pareja y los sencillos, cada mitad.
    fn fr(&self) -> bool {
        self.cp0[ESTADO] & 0x0400_0000 != 0
    }
    fn fs32(&self, n: usize) -> u32 {
        if self.fr() {
            self.f[n] as u32
        } else {
            (self.f[n >> 1] >> ((n & 1) * 32)) as u32
        }
    }
    fn pfs32(&mut self, n: usize, v: u32) {
        let (reg, despl) = if self.fr() { (n, 0) } else { (n >> 1, (n & 1) * 32) };
        self.f[reg] = (self.f[reg] & !(0xFFFF_FFFFu64 << despl)) | ((v as u64) << despl);
    }
    fn fd64(&self, n: usize) -> u64 {
        self.f[if self.fr() { n } else { n >> 1 }]
    }
    fn pfd64(&mut self, n: usize, v: u64) {
        self.f[if self.fr() { n } else { n >> 1 }] = v;
    }

    /// Si se puede usar el coprocesador de coma; si no, entra en la
    /// excepcion (asi sabe el sistema que hilos lo usan).
    fn con_coma(&mut self) -> bool {
        if self.cp0[ESTADO] & 0x2000_0000 == 0 {
            self.excepcion(11, 1, 0x8000_0180);
            false
        } else {
            true
        }
    }

    /// Un salto: se da (o no) despues de la instruccion siguiente.
    fn saltar<B: Bus64>(&mut self, b: &mut B, si: bool, destino: u32, probable: bool) {
        if si {
            self.sig = destino;
            self.salto = true;
            // Un salto a si mismo con nada detras: no hace mas que esperar.
            if destino == self.actual {
                if let Some(f) = self.entrada_rapida(self.actual.wrapping_add(4)) {
                    self.ocioso = b.leer32(f) == 0;
                }
            }
        } else if probable {
            self.pc = self.sig;
            self.sig = self.pc.wrapping_add(4);
        } else {
            self.salto = true;
        }
    }

    fn entrada_rapida(&self, v: u32) -> Option<u32> {
        (v & 0xC000_0000 == 0x8000_0000).then_some(v & 0x1FFF_FFFF)
    }

    fn sistema(&mut self, i: u32) {
        let (rs, rt, rd) = (((i >> 21) & 31) as usize, ((i >> 16) & 31) as usize, ((i >> 11) & 31) as usize);
        match rs {
            0 | 1 => {
                let v = match rd {
                    CUENTA => self.cuenta,
                    1 => 31u32.wrapping_sub((self.cuenta >> 1) % 32).max(self.cp0[6] & 31),
                    _ => self.cp0[rd],
                };
                self.p32(rt, v);
            }
            4 | 5 => {
                let v = self.r[rt] as u32;
                match rd {
                    INDICE => self.cp0[rd] = v & 0x8000_003F,
                    1 | DIR_MALA => {}
                    ENTRADA_BAJA0 | ENTRADA_BAJA1 => self.cp0[rd] = v & 0x3FFF_FFFF,
                    CONTEXTO => self.cp0[rd] = (v & 0xFF80_0000) | (self.cp0[rd] & 0x007F_FFF0),
                    MASCARA => self.cp0[rd] = v & 0x01FF_E000,
                    CUENTA => {
                        self.cuenta = v;
                        self.reloj_tocado = true;
                    }
                    ENTRADA_ALTA => self.cp0[rd] = v & 0xFFFF_E0FF,
                    COMPARAR => {
                        self.cp0[rd] = v;
                        self.cp0[CAUSA] &= !0x8000;
                        self.reloj_tocado = true;
                        self.revisar = true;
                    }
                    ESTADO => {
                        self.cp0[rd] = v;
                        self.revisar = true;
                    }
                    CAUSA => {
                        self.cp0[rd] = (self.cp0[rd] & !0x300) | (v & 0x300);
                        self.revisar = true;
                    }
                    _ => self.cp0[rd] = v,
                }
            }
            16..=31 => match i & 63 {
                1 => {
                    let e = self.tlb[(self.cp0[INDICE] & 31) as usize];
                    self.cp0[MASCARA] = e.mascara;
                    self.cp0[ENTRADA_ALTA] = e.alta;
                    self.cp0[ENTRADA_BAJA0] = e.baja0;
                    self.cp0[ENTRADA_BAJA1] = e.baja1;
                }
                2 | 6 => {
                    let n = if i & 63 == 2 { self.cp0[INDICE] & 31 } else { 31u32.wrapping_sub((self.cuenta >> 1) % 32).max(self.cp0[6] & 31) };
                    // El bit «global» vale si lo llevan las dos mitades.
                    let global = self.cp0[ENTRADA_BAJA0] & self.cp0[ENTRADA_BAJA1] & 1;
                    self.tlb[n as usize] = Traduccion { mascara: self.cp0[MASCARA], alta: self.cp0[ENTRADA_ALTA], baja0: (self.cp0[ENTRADA_BAJA0] & !1) | global, baja1: (self.cp0[ENTRADA_BAJA1] & !1) | global };
                }
                8 => {
                    self.cp0[INDICE] = match self.entrada(self.cp0[ENTRADA_ALTA]) {
                        Some((n, _)) => n as u32,
                        None => 0x8000_0000,
                    };
                }
                24 => {
                    // ERET: vuelve de la excepcion.
                    if self.cp0[ESTADO] & 4 != 0 {
                        self.cp0[ESTADO] &= !4;
                        self.saltar_a(self.cp0[30]);
                    } else {
                        self.cp0[ESTADO] &= !2;
                        self.saltar_a(self.cp0[EPC]);
                    }
                    self.ll = false;
                    self.revisar = true;
                }
                _ => self.rarezas += 1,
            },
            _ => self.rarezas += 1,
        }
    }

    fn coma<B: Bus64>(&mut self, b: &mut B, i: u32) {
        let (fmt, ft, fs, fd) = ((i >> 21) & 31, ((i >> 16) & 31) as usize, ((i >> 11) & 31) as usize, ((i >> 6) & 31) as usize);
        let func = i & 63;
        match fmt {
            0 => {
                let v = self.fs32(fs);
                self.p32(ft, v);
            }
            1 => {
                let v = self.fd64(fs);
                self.p(ft, v);
            }
            2 => {
                let v = match fs {
                    31 => self.fcr31,
                    0 => 0x511,
                    _ => 0,
                };
                self.p32(ft, v);
            }
            4 => self.pfs32(fs, self.r[ft] as u32),
            5 => self.pfd64(fs, self.r[ft]),
            6 => {
                if fs == 31 {
                    self.fcr31 = self.r[ft] as u32;
                }
            }
            8 => {
                let cumple = (self.fcr31 >> 23) & 1 == (ft as u32 & 1);
                let destino = self.actual.wrapping_add(4).wrapping_add(((i as i16 as i32) << 2) as u32);
                self.saltar(b, cumple, destino, ft & 2 != 0);
            }
            16 | 17 => {
                // Con numeros sencillos (16) o dobles (17): se hace todo en
                // doble y se guarda en lo que toque.
                let doble = fmt == 17;
                let (x, y) = if doble { (f64::from_bits(self.fd64(fs)), f64::from_bits(self.fd64(ft))) } else { (f32::from_bits(self.fs32(fs)) as f64, f32::from_bits(self.fs32(ft)) as f64) };
                let guardar = |c: &mut Vr4300, v: f64| {
                    if doble {
                        c.pfd64(fd, v.to_bits());
                    } else {
                        c.pfs32(fd, (v as f32).to_bits());
                    }
                };
                match func {
                    0 => guardar(self, x + y),
                    1 => guardar(self, x - y),
                    2 => guardar(self, x * y),
                    3 => guardar(self, x / y),
                    4 => guardar(self, x.sqrt()),
                    5 => guardar(self, x.abs()),
                    6 => {
                        if doble {
                            self.pfd64(fd, self.fd64(fs));
                        } else {
                            self.pfs32(fd, self.fs32(fs));
                        }
                    }
                    7 => guardar(self, -x),
                    8..=11 => self.pfd64(fd, redondear(x, func - 8) as i64 as u64),
                    12..=15 => self.pfs32(fd, redondear(x, func - 12) as i32 as u32),
                    32 => self.pfs32(fd, (x as f32).to_bits()),
                    33 => self.pfd64(fd, x.to_bits()),
                    36 => self.pfs32(fd, redondear(x, self.fcr31) as i32 as u32),
                    37 => self.pfd64(fd, redondear(x, self.fcr31) as i64 as u64),
                    48..=63 => {
                        let sin_orden = x.is_nan() || y.is_nan();
                        let si = (func & 4 != 0 && x < y) || (func & 2 != 0 && x == y) || (func & 1 != 0 && sin_orden);
                        self.fcr31 = (self.fcr31 & !0x0080_0000) | ((si as u32) << 23);
                    }
                    _ => self.rarezas += 1,
                }
            }
            20 | 21 => {
                // De entero (de 32 o de 64 bits) a numero con coma.
                let x = if fmt == 20 { self.fs32(fs) as i32 as f64 } else { self.fd64(fs) as i64 as f64 };
                match func {
                    32 => self.pfs32(fd, (x as f32).to_bits()),
                    33 => self.pfd64(fd, x.to_bits()),
                    _ => self.rarezas += 1,
                }
            }
            _ => self.rarezas += 1,
        }
    }

    /// Ejecuta una instruccion.
    pub fn paso<B: Bus64>(&mut self, b: &mut B) {
        self.cuenta = self.cuenta.wrapping_add(2);
        self.actual = self.pc;
        self.retardo = self.salto;
        self.salto = false;
        let Some(f) = self.fisica(self.pc, false) else { return };
        let i = b.leer32(f);
        self.pc = self.sig;
        self.sig = self.sig.wrapping_add(4);
        self.ejecutar(b, i);
    }

    fn ejecutar<B: Bus64>(&mut self, b: &mut B, i: u32) -> Option<()> {
        let (rs, rt, rd, sa) = (((i >> 21) & 31) as usize, ((i >> 16) & 31) as usize, ((i >> 11) & 31) as usize, (i >> 6) & 31);
        let (a, c) = (self.r[rs], self.r[rt]);
        let inm = i as i16 as i64 as u64;
        let dir = (a as u32).wrapping_add(inm as u32);
        let destino = self.actual.wrapping_add(4).wrapping_add((inm as u32) << 2);
        let enlace = self.actual.wrapping_add(8) as i32 as i64 as u64;
        match i >> 26 {
            0 => match i & 63 {
                0 => self.p32(rd, (c as u32) << sa),
                2 => self.p32(rd, (c as u32) >> sa),
                3 => self.p32(rd, ((c as i64) >> sa) as u32),
                4 => self.p32(rd, (c as u32) << (a & 31)),
                6 => self.p32(rd, (c as u32) >> (a & 31)),
                7 => self.p32(rd, ((c as i64) >> (a & 31)) as u32),
                8 => self.saltar(b, true, a as u32, false),
                9 => {
                    self.p(rd, enlace);
                    self.saltar(b, true, a as u32, false);
                }
                12 => self.excepcion(8, 0, 0x8000_0180),
                // BREAK: en los USF, «esperar a la proxima interrupcion»
                // (asi lo toma el reproductor de referencia, y con eso
                // cuentan los que recortan los juegos).
                13 => self.ocioso = true,
                15 => {}
                16 => self.p(rd, self.hi),
                17 => self.hi = a,
                18 => self.p(rd, self.lo),
                19 => self.lo = a,
                20 => self.p(rd, c << (a & 63)),
                22 => self.p(rd, c >> (a & 63)),
                23 => self.p(rd, ((c as i64) >> (a & 63)) as u64),
                24 => {
                    let m = (a as i32 as i64) * (c as i32 as i64);
                    self.lo = m as i32 as i64 as u64;
                    self.hi = (m >> 32) as i32 as i64 as u64;
                }
                25 => {
                    let m = (a as u32 as u64) * (c as u32 as u64);
                    self.lo = m as i32 as i64 as u64;
                    self.hi = (m >> 32) as i32 as i64 as u64;
                }
                26 => {
                    let (x, y) = (a as i32, c as i32);
                    if y != 0 {
                        self.lo = x.wrapping_div(y) as i64 as u64;
                        self.hi = x.wrapping_rem(y) as i64 as u64;
                    }
                }
                27 => {
                    let (x, y) = (a as u32, c as u32);
                    if y != 0 {
                        self.lo = (x / y) as i32 as i64 as u64;
                        self.hi = (x % y) as i32 as i64 as u64;
                    }
                }
                28 => {
                    let m = (a as i64 as i128) * (c as i64 as i128);
                    self.lo = m as u64;
                    self.hi = (m >> 64) as u64;
                }
                29 => {
                    let m = (a as u128) * (c as u128);
                    self.lo = m as u64;
                    self.hi = (m >> 64) as u64;
                }
                30 => {
                    let (x, y) = (a as i64, c as i64);
                    if y != 0 {
                        self.lo = x.wrapping_div(y) as u64;
                        self.hi = x.wrapping_rem(y) as u64;
                    }
                }
                31 => {
                    if c != 0 {
                        self.lo = a / c;
                        self.hi = a % c;
                    }
                }
                32 | 33 => self.p32(rd, (a as u32).wrapping_add(c as u32)),
                34 | 35 => self.p32(rd, (a as u32).wrapping_sub(c as u32)),
                36 => self.p(rd, a & c),
                37 => self.p(rd, a | c),
                38 => self.p(rd, a ^ c),
                39 => self.p(rd, !(a | c)),
                42 => self.p(rd, ((a as i64) < (c as i64)) as u64),
                43 => self.p(rd, (a < c) as u64),
                44 | 45 => self.p(rd, a.wrapping_add(c)),
                46 | 47 => self.p(rd, a.wrapping_sub(c)),
                48..=54 => {}
                56 => self.p(rd, c << sa),
                58 => self.p(rd, c >> sa),
                59 => self.p(rd, ((c as i64) >> sa) as u64),
                60 => self.p(rd, c << (sa + 32)),
                62 => self.p(rd, c >> (sa + 32)),
                63 => self.p(rd, ((c as i64) >> (sa + 32)) as u64),
                _ => self.rarezas += 1,
            },
            1 => {
                let si = if rt & 1 == 0 { (a as i64) < 0 } else { (a as i64) >= 0 };
                if rt & 16 != 0 {
                    self.r[31] = enlace;
                }
                self.saltar(b, si, destino, rt & 2 != 0);
            }
            2 | 3 => {
                if i >> 26 == 3 {
                    self.r[31] = enlace;
                }
                self.saltar(b, true, (self.actual.wrapping_add(4) & 0xF000_0000) | ((i & 0x03FF_FFFF) << 2), false);
            }
            4 | 20 => self.saltar(b, a == c, destino, i >> 26 == 20),
            5 | 21 => self.saltar(b, a != c, destino, i >> 26 == 21),
            6 | 22 => self.saltar(b, (a as i64) <= 0, destino, i >> 26 == 22),
            7 | 23 => self.saltar(b, (a as i64) > 0, destino, i >> 26 == 23),
            8 | 9 => self.p32(rt, (a as u32).wrapping_add(inm as u32)),
            10 => self.p(rt, ((a as i64) < (inm as i64)) as u64),
            11 => self.p(rt, (a < inm) as u64),
            12 => self.p(rt, a & (i & 0xFFFF) as u64),
            13 => self.p(rt, a | (i & 0xFFFF) as u64),
            14 => self.p(rt, a ^ (i & 0xFFFF) as u64),
            15 => self.p32(rt, i << 16),
            16 => self.sistema(i),
            17 => {
                if self.con_coma() {
                    self.coma(b, i);
                }
            }
            24 | 25 => self.p(rt, a.wrapping_add(inm)),
            26 => {
                // LDL: los bytes de la izquierda de un numero de 64 bits
                // que no esta alineado.
                let despl = (dir & 7) * 8;
                let m = self.l64(b, dir & !7)?;
                self.p(rt, if despl == 0 { m } else { (c & ((1u64 << despl) - 1)) | (m << despl) });
            }
            27 => {
                let despl = (7 - (dir & 7)) * 8;
                let m = self.l64(b, dir & !7)?;
                self.p(rt, if despl == 0 { m } else { (c & !(u64::MAX >> despl)) | (m >> despl) });
            }
            32 => {
                let v = self.l8(b, dir)?;
                self.p(rt, v as i8 as i64 as u64);
            }
            33 => {
                let v = self.l16(b, dir)?;
                self.p(rt, v as i16 as i64 as u64);
            }
            34 => {
                let despl = (dir & 3) * 8;
                let m = self.l32(b, dir & !3)?;
                self.p32(rt, if despl == 0 { m } else { (c as u32 & ((1u32 << despl) - 1)) | (m << despl) });
            }
            35 | 48 => {
                let v = self.l32(b, dir)?;
                self.p32(rt, v);
                self.ll = i >> 26 == 48;
            }
            36 => {
                let v = self.l8(b, dir)?;
                self.p(rt, v as u64);
            }
            37 => {
                let v = self.l16(b, dir)?;
                self.p(rt, v as u64);
            }
            38 => {
                let despl = (3 - (dir & 3)) * 8;
                let m = self.l32(b, dir & !3)?;
                self.p32(rt, if despl == 0 { m } else { (c as u32 & !(u32::MAX >> despl)) | (m >> despl) });
            }
            39 => {
                let v = self.l32(b, dir)?;
                self.p(rt, v as u64);
            }
            40 => {
                let f = self.fisica(dir, true)?;
                b.escribir8(f, c as u8);
            }
            41 => {
                let f = self.fisica(dir, true)?;
                b.escribir16(f, c as u16);
            }
            42 => {
                let despl = (dir & 3) * 8;
                let m = self.l32(b, dir & !3)?;
                self.e32(b, dir & !3, if despl == 0 { c as u32 } else { (m & !(u32::MAX >> despl)) | ((c as u32) >> despl) })?;
            }
            43 => self.e32(b, dir, c as u32)?,
            44 => {
                let despl = (dir & 7) * 8;
                let m = self.l64(b, dir & !7)?;
                self.e64(b, dir & !7, if despl == 0 { c } else { (m & !(u64::MAX >> despl)) | (c >> despl) })?;
            }
            45 => {
                let despl = (7 - (dir & 7)) * 8;
                let m = self.l64(b, dir & !7)?;
                self.e64(b, dir & !7, if despl == 0 { c } else { (m & ((1u64 << despl) - 1)) | (c << despl) })?;
            }
            46 => {
                let despl = (3 - (dir & 3)) * 8;
                let m = self.l32(b, dir & !3)?;
                self.e32(b, dir & !3, if despl == 0 { c as u32 } else { (m & ((1u32 << despl) - 1)) | ((c as u32) << despl) })?;
            }
            47 => {}
            49 => {
                if self.con_coma() {
                    let v = self.l32(b, dir)?;
                    self.pfs32(rt, v);
                }
            }
            53 => {
                if self.con_coma() {
                    let v = self.l64(b, dir)?;
                    self.pfd64(rt, v);
                }
            }
            55 => {
                let v = self.l64(b, dir)?;
                self.p(rt, v);
            }
            56 => {
                if self.ll {
                    self.e32(b, dir, c as u32)?;
                }
                self.p(rt, self.ll as u64);
                self.ll = false;
            }
            57 => {
                if self.con_coma() {
                    self.e32(b, dir, self.fs32(rt))?;
                }
            }
            61 => {
                if self.con_coma() {
                    self.e64(b, dir, self.fd64(rt))?;
                }
            }
            63 => self.e64(b, dir, c)?,
            _ => self.rarezas += 1,
        }
        Some(())
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    pub struct Ram(pub Vec<u8>);
    impl Bus64 for Ram {
        fn leer8(&mut self, f: u32) -> u8 {
            self.0[f as usize % self.0.len()]
        }
        fn leer16(&mut self, f: u32) -> u16 {
            ((self.leer8(f) as u16) << 8) | self.leer8(f + 1) as u16
        }
        fn leer32(&mut self, f: u32) -> u32 {
            ((self.leer16(f) as u32) << 16) | self.leer16(f + 2) as u32
        }
        fn escribir8(&mut self, f: u32, v: u8) {
            let n = self.0.len();
            self.0[f as usize % n] = v;
        }
        fn escribir16(&mut self, f: u32, v: u16) {
            self.escribir8(f, (v >> 8) as u8);
            self.escribir8(f + 1, v as u8);
        }
        fn escribir32(&mut self, f: u32, v: u32) {
            self.escribir16(f, (v >> 16) as u16);
            self.escribir16(f + 2, v as u16);
        }
    }

    pub fn r(func: u32, rs: u32, rt: u32, rd: u32, sa: u32) -> u32 {
        (rs << 21) | (rt << 16) | (rd << 11) | (sa << 6) | func
    }
    pub fn i(op: u32, rs: u32, rt: u32, inm: i32) -> u32 {
        (op << 26) | (rs << 21) | (rt << 16) | (inm as u32 & 0xFFFF)
    }

    /// Corre un programa puesto en 0x80001000 hasta `n` instrucciones.
    pub fn correr(programa: &[u32], n: usize) -> (Vr4300, Ram) {
        let mut m = Ram(vec![0; 0x10000]);
        for (k, w) in programa.iter().enumerate() {
            m.escribir32(0x1000 + k as u32 * 4, *w);
        }
        let mut c = Vr4300::nuevo(0x8000_1000);
        c.cp0[ESTADO] = 0x2000_0000;
        for _ in 0..n {
            c.paso(&mut m);
        }
        (c, m)
    }

    #[test]
    fn cuentas_de_32_y_de_64_bits() {
        let p = [
            i(15, 0, 1, 0x7FFF),      // lui r1, 0x7FFF
            i(13, 1, 1, 0xFFFF),      // ori r1: 0x7FFFFFFF
            i(9, 1, 2, 1),            // addiu r2 = r1 + 1: da la vuelta, con signo
            i(25, 1, 3, 1),           // daddiu r3 = r1 + 1: 0x80000000 sin signo
            r(56, 0, 1, 4, 31),       // dsll r4 = r1 << 31
            r(60, 0, 1, 5, 1),        // dsll32 r5 = r1 << 33
            r(24, 1, 1, 0, 0),        // mult r1 * r1
            r(18, 0, 0, 6, 0),        // mflo r6
            r(16, 0, 0, 7, 0),        // mfhi r7
            r(28, 1, 1, 0, 0),        // dmult
            r(18, 0, 0, 8, 0),        // mflo r8
            i(9, 0, 9, -7),           // r9 = -7
            i(9, 0, 10, 2),
            r(26, 9, 10, 0, 0),       // div -7 / 2
            r(18, 0, 0, 11, 0),
            r(16, 0, 0, 12, 0),
            r(3, 0, 9, 13, 1),        // sra r13 = -7 >> 1
            r(43, 9, 10, 14, 0),      // sltu: -7 sin signo no es menor que 2
            r(42, 9, 10, 15, 0),      // slt: si
        ];
        let (c, _) = correr(&p, p.len());
        assert_eq!(c.r[2], 0xFFFF_FFFF_8000_0000);
        assert_eq!(c.r[3], 0x8000_0000);
        assert_eq!(c.r[4], 0x3FFF_FFFF_8000_0000);
        assert_eq!(c.r[5], 0xFFFF_FFFE_0000_0000);
        assert_eq!(c.r[6], 1);
        assert_eq!(c.r[7], 0x3FFF_FFFF);
        assert_eq!(c.r[8], 0x3FFF_FFFF_0000_0001);
        assert_eq!((c.r[11] as i64, c.r[12] as i64, c.r[13] as i64), (-3, -1, -4));
        assert_eq!((c.r[14], c.r[15]), (0, 1));
        assert_eq!(c.cuenta, p.len() as u32 * 2);
    }

    #[test]
    fn saltos_normales_y_probables() {
        let p = [
            i(9, 0, 1, 3),       // r1 = 3
            i(9, 2, 2, 10),      // bucle: r2 += 10
            i(9, 1, 1, -1),      // r1 -= 1
            i(21, 1, 0, -3),     // bnel r1, r0, bucle
            i(9, 3, 3, 1),       // (detras: solo si salta) r3 += 1
            i(5, 0, 0, 1),       // bne r0, r0 (no salta)
            i(9, 4, 4, 1),       // (detras: siempre) r4 += 1
            (3 << 26) | 0x40A,   // jal 0x80001028
            i(9, 5, 5, 1),       // (detras) r5 += 1
            i(9, 6, 6, 1),       // r6 += 1 (se lo salta la primera vez)
            r(8, 31, 0, 0, 0),   // 0x1028: jr ra
            0,
            0,
        ];
        let (c, _) = correr(&p, 21);
        assert_eq!((c.r[1], c.r[2], c.r[3], c.r[4], c.r[5]), (0, 30, 2, 1, 1));
        assert_eq!(c.r[31], 0xFFFF_FFFF_8000_1024);
        assert_eq!(c.r[6], 1);
    }

    #[test]
    fn la_memoria_alineada_y_a_trozos() {
        let p = [
            i(15, 0, 1, 0x8000u32 as i32),  // r1 = 0x80000000
            i(13, 1, 1, 0x2000),
            i(15, 0, 2, 0x1122),
            i(13, 2, 2, 0x3344),
            i(43, 1, 2, 0),        // sw
            i(15, 0, 3, 0x5566),
            i(13, 3, 3, 0x7788),
            i(43, 1, 3, 4),
            i(55, 1, 4, 0),        // ld r4
            i(34, 1, 5, 1),        // lwl r5 <- desde el byte 1
            i(38, 1, 5, 4),        // lwr r5 <- hasta el byte 4
            i(32, 1, 6, 4),        // lb
            i(37, 1, 7, 6),        // lhu
            i(40, 1, 2, 9),        // sb en 0x2009
            i(41, 1, 2, 10),       // sh en 0x200A
            i(63, 1, 4, 16),       // sd
            i(42, 1, 2, 0x21),     // swl en 0x2021
            i(46, 1, 2, 0x24),     // swr en 0x2024
        ];
        let (c, mut m) = correr(&p, p.len());
        assert_eq!(c.r[4], 0x1122_3344_5566_7788);
        assert_eq!(c.r[5], 0x2233_4455);
        assert_eq!((c.r[6], c.r[7]), (0x55, 0x7788));
        assert_eq!(m.leer32(0x2008), 0x0044_3344);
        assert_eq!((m.leer32(0x2010), m.leer32(0x2014)), (0x1122_3344, 0x5566_7788));
        assert_eq!((m.leer32(0x2020), m.leer32(0x2024)), (0x0011_2233, 0x4400_0000));
    }

    #[test]
    fn los_numeros_con_coma() {
        let f = |func: u32, fmt: u32, ft: u32, fs: u32, fd: u32| (17 << 26) | (fmt << 21) | (ft << 16) | (fs << 11) | (fd << 6) | func;
        let p = [
            i(9, 0, 1, 7),
            i(9, 0, 2, 2),
            (17 << 26) | (4 << 21) | (1 << 16) | (0 << 11), // mtc1 r1 -> f0
            (17 << 26) | (4 << 21) | (2 << 16) | (2 << 11), // mtc1 r2 -> f2
            f(32, 20, 0, 0, 0),   // cvt.s.w f0
            f(32, 20, 0, 2, 2),   // cvt.s.w f2
            f(3, 16, 2, 0, 4),    // div.s f4 = 7 / 2
            f(13, 16, 0, 4, 6),   // trunc.w.s f6 = 3
            f(36, 16, 0, 4, 8),   // cvt.w.s f8 = 4 (3.5 al par)
            f(33, 16, 0, 4, 10),  // cvt.d.s f10
            f(2, 17, 10, 10, 12), // mul.d f12 = 12.25
            f(0x3C, 16, 0, 2, 0), // c.lt.s f2 < f0
            (17 << 26) | (8 << 21) | (1 << 16) | 2, // bc1t +2
            0,
            i(9, 0, 9, 99),       // (se lo salta)
            (17 << 26) | (0 << 21) | (3 << 16) | (6 << 11), // mfc1 r3 <- f6
            (17 << 26) | (0 << 21) | (4 << 16) | (8 << 11), // mfc1 r4 <- f8
            (17 << 26) | (1 << 21) | (5 << 16) | (12 << 11), // dmfc1 r5 <- f12
        ];
        for fr in [0u32, 0x0400_0000] {
            let mut m = Ram(vec![0; 0x10000]);
            for (k, w) in p.iter().enumerate() {
                m.escribir32(0x1000 + k as u32 * 4, *w);
            }
            let mut c = Vr4300::nuevo(0x8000_1000);
            c.cp0[ESTADO] = 0x2000_0000 | fr;
            for _ in 0..p.len() - 1 {
                c.paso(&mut m);
            }
            assert_eq!((c.r[3], c.r[4], c.r[9]), (3, 4, 0), "FR={fr:x}");
            assert_eq!(f64::from_bits(c.r[5]), 12.25);
        }
        // Sin permiso para el coprocesador, la excepcion que lo dice.
        let (c, _) = {
            let mut m = Ram(vec![0; 0x10000]);
            m.escribir32(0x1000, p[2]);
            let mut c = Vr4300::nuevo(0x8000_1000);
            c.paso(&mut m);
            (c, m)
        };
        assert_eq!(c.pc, 0x8000_0180);
        assert_eq!(c.cp0[CAUSA], (11 << 2) | (1 << 28));
        assert_eq!(c.cp0[EPC], 0x8000_1000);
    }

    #[test]
    fn interrupciones_y_vuelta() {
        // En 0x80000180: r5 += 1; quita la peticion (mtc0 causa) y eret.
        let mut m = Ram(vec![0; 0x10000]);
        let manejador = [i(9, 5, 5, 1), (16 << 26) | (4 << 21) | (0 << 16) | (13 << 11), (16 << 26) | (16 << 21) | 24];
        for (k, w) in manejador.iter().enumerate() {
            m.escribir32(0x180 + k as u32 * 4, *w);
        }
        // El programa: un salto a si mismo.
        m.escribir32(0x1000, i(4, 0, 0, -1));
        let mut c = Vr4300::nuevo(0x8000_1000);
        c.cp0[ESTADO] = 0x0000_0101;
        c.paso(&mut m);
        assert!(c.ocioso);
        c.paso(&mut m);
        // Una interrupcion por programa (el bit 8 de la causa), justo
        // despues del salto: se vuelve al salto.
        c.paso(&mut m);
        c.cp0[CAUSA] |= 0x100;
        assert!(c.interrupcion_lista());
        c.interrumpir();
        assert_eq!(c.cp0[EPC], 0x8000_1000);
        assert_eq!(c.cp0[CAUSA] & 0x8000_0000, 0x8000_0000);
        assert!(!c.interrupcion_lista());
        for _ in 0..3 {
            c.paso(&mut m);
        }
        assert_eq!((c.r[5], c.pc), (1, 0x8000_1000));
        assert!(!c.interrupcion_lista());
    }

    #[test]
    fn la_tabla_de_traduccion() {
        // Una pagina de 4 KB: la virtual 0x00002000 en la fisica 0x00005000.
        let mut m = Ram(vec![0; 0x10000]);
        let p = [
            i(15, 0, 1, 0),
            i(13, 1, 1, 0x2000),
            i(35, 1, 2, 0x10),   // lw r2 <- 0x00002010
            i(35, 1, 3, 0x1010), // lw r3 <- 0x00003010: no tiene traduccion
        ];
        for (k, w) in p.iter().enumerate() {
            m.escribir32(0x1000 + k as u32 * 4, *w);
        }
        m.escribir32(0x5010, 0xCAFE_F00D);
        let mut c = Vr4300::nuevo(0x8000_1000);
        c.tlb[3] = Traduccion { mascara: 0, alta: 0x2000, baja0: (5 << 6) | 2, baja1: 0 };
        for _ in 0..4 {
            c.paso(&mut m);
        }
        assert_eq!(c.r[2], 0xFFFF_FFFF_CAFE_F00D);
        // La pagina impar esta en la tabla pero no vale: excepcion por el
        // vector general, con la direccion apuntada.
        assert_eq!(c.pc, 0x8000_0180);
        assert_eq!(c.cp0[DIR_MALA], 0x3010);
        assert_eq!(c.cp0[CAUSA] >> 2 & 31, 2);
        assert_eq!(c.cp0[EPC], 0x8000_100C);
        // Y una que no esta en la tabla, por el vector de relleno.
        let mut c = Vr4300::nuevo(0x8000_1000);
        for _ in 0..3 {
            c.paso(&mut m);
        }
        assert_eq!(c.pc, 0x8000_0000);
    }
}
