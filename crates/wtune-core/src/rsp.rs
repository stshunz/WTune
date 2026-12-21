//! El RSP: el segundo procesador de la Nintendo 64, el que mezcla el
//! sonido. El juego le pasa un programa (su «microcodigo» de audio) y una
//! lista de ordenes, y el las ejecuta con su unidad de vectores: 32
//! registros de ocho numeros de 16 bits, un acumulador de 48 bits por
//! numero y multiplicaciones con recorte, que es con lo que se hacen las
//! mezclas, los filtros y la descompresion de las muestras.
//!
//! Aqui se ejecuta ese programa tal cual, instruccion a instruccion: asi
//! vale para todos los juegos, cada uno con su microcodigo, sin tener que
//! conocer ninguno.
//!
//! Tiene 4 KB de datos y 4 KB de programa; un MIPS recortado (sin
//! multiplicar ni dividir, sin excepciones) y el coprocesador de vectores.
//! La aritmetica de los vectores sigue la del nucleo de Iconoclast (cxd4)
//! que trae lazyusf2, y las cargas, guardados e inversos, la de ares.

/// Lo que el RSP ve de fuera: sus registros de control (los ocho suyos y
/// los ocho del procesador de dibujo).
pub trait IoRsp {
    fn leer(&mut self, n: usize) -> u32;
    /// Escribe un registro. `mem` es la memoria del RSP, por si la orden es
    /// traer o llevar datos de la memoria de la consola.
    fn escribir(&mut self, n: usize, v: u32, mem: &mut [u8]);
    /// El programa ha llegado a su `BREAK`.
    fn parar(&mut self);
    /// Si el RSP esta parado.
    fn parado(&mut self) -> bool;
}

pub struct Rsp {
    /// Datos (0x000..0xFFF) y programa (0x1000..0x1FFF), con los numeros
    /// con el byte alto primero.
    pub mem: Vec<u8>,
    pub r: [u32; 32],
    pub pc: u32,
    v: [[u16; 8]; 32],
    acc: [i64; 8],
    /// Las marcas de las comparaciones y los acarreos, una por numero.
    lleva: [bool; 8],
    distinto: [bool; 8],
    comp: [bool; 8],
    clip: [bool; 8],
    vce: [bool; 8],
    div_entra: i16,
    div_sale: i16,
    div_doble: bool,
    /// Instrucciones que no se conocen, para el registro.
    pub rarezas: u32,
}

impl Default for Rsp {
    fn default() -> Self {
        Rsp::nuevo()
    }
}

/// Las tablas de inversos y de raices inversas de la ROM del chip,
/// calculadas una vez.
fn tablas() -> &'static (Vec<u16>, Vec<u16>) {
    static TABLAS: std::sync::OnceLock<(Vec<u16>, Vec<u16>)> = std::sync::OnceLock::new();
    TABLAS.get_or_init(|| {
        let mut inversos = vec![0xFFFFu16; 512];
        for (i, v) in inversos.iter_mut().enumerate().skip(1) {
            *v = ((((1u64 << 34) / (i as u64 + 512)) + 1) >> 8) as u16;
        }
        let mut raices = vec![0u16; 512];
        for (i, v) in raices.iter_mut().enumerate() {
            // El mayor b con a * b * b por debajo de 2^44.
            let a = (i as u64 + 512) >> (i % 2);
            let mut b = ((((1u64 << 44) / a) as f64).sqrt() as u64).saturating_sub(2).max(1 << 17);
            while a * (b + 1) * (b + 1) < (1u64 << 44) {
                b += 1;
            }
            *v = (b >> 1) as u16;
        }
        (inversos, raices)
    })
}

fn extender48(a: i64) -> i64 {
    (a << 16) >> 16
}

/// El recorte con signo de la parte media del acumulador.
fn recorte_medio(a: i64) -> u16 {
    (a >> 16).clamp(-32768, 32767) as u16
}

/// El recorte de la parte baja: si lo de arriba no cabe en 16 bits con
/// signo, todo ceros o todo unos.
fn recorte_bajo(a: i64) -> u16 {
    let alto = a >> 16;
    if alto < -32768 {
        0
    } else if alto > 32767 {
        0xFFFF
    } else {
        a as u16
    }
}

fn recorte_sin_signo(a: i64) -> u16 {
    let alto = a >> 16;
    if alto < 0 {
        0
    } else if alto > 32767 {
        0xFFFF
    } else {
        alto as u16
    }
}

impl Rsp {
    pub fn nuevo() -> Rsp {
        Rsp { mem: vec![0; 0x2000], ..Rsp::vacio() }
    }

    /// Uno sin memoria, para dejar en el sitio mientras el de verdad
    /// trabaja.
    pub fn vacio() -> Rsp {
        Rsp { mem: Vec::new(), r: [0; 32], pc: 0, v: [[0; 8]; 32], acc: [0; 8], lleva: [false; 8], distinto: [false; 8], comp: [false; 8], clip: [false; 8], vce: [false; 8], div_entra: 0, div_sale: 0, div_doble: false, rarezas: 0 }
    }

    fn d8(&self, dir: u32) -> u8 {
        self.mem[(dir & 0xFFF) as usize]
    }
    fn d16(&self, dir: u32) -> u16 {
        ((self.d8(dir) as u16) << 8) | self.d8(dir.wrapping_add(1)) as u16
    }
    fn d32(&self, dir: u32) -> u32 {
        ((self.d16(dir) as u32) << 16) | self.d16(dir.wrapping_add(2)) as u32
    }
    fn p8(&mut self, dir: u32, v: u8) {
        self.mem[(dir & 0xFFF) as usize] = v;
    }
    fn p16(&mut self, dir: u32, v: u16) {
        self.p8(dir, (v >> 8) as u8);
        self.p8(dir.wrapping_add(1), v as u8);
    }
    fn p32(&mut self, dir: u32, v: u32) {
        self.p16(dir, (v >> 16) as u16);
        self.p16(dir.wrapping_add(2), v as u16);
    }

    fn byte(&self, reg: usize, b: usize) -> u8 {
        let e = self.v[reg][(b & 15) >> 1];
        if b & 1 == 0 {
            (e >> 8) as u8
        } else {
            e as u8
        }
    }
    fn poner_byte(&mut self, reg: usize, b: usize, v: u8) {
        let e = &mut self.v[reg][(b & 15) >> 1];
        *e = if b & 1 == 0 { (*e & 0x00FF) | ((v as u16) << 8) } else { (*e & 0xFF00) | v as u16 };
    }

    /// El segundo operando de una operacion de vectores: el registro
    /// entero, o repitiendo algunos de sus numeros segun `e`.
    fn elegir(&self, reg: usize, e: usize) -> [u16; 8] {
        let v = self.v[reg];
        let mut s = [0u16; 8];
        for (i, x) in s.iter_mut().enumerate() {
            *x = match e {
                0 | 1 => v[i],
                2 | 3 => v[(i & !1) + (e & 1)],
                4..=7 => v[(i & !3) + (e & 3)],
                _ => v[e & 7],
            };
        }
        s
    }

    fn vco(&self) -> u16 {
        (0..8).fold(0, |a, i| a | ((self.lleva[i] as u16) << i) | ((self.distinto[i] as u16) << (i + 8)))
    }
    fn vcc(&self) -> u16 {
        (0..8).fold(0, |a, i| a | ((self.comp[i] as u16) << i) | ((self.clip[i] as u16) << (i + 8)))
    }

    /// Un inverso (o una raiz inversa) como los calcula el chip, con sus
    /// tablas.
    fn inverso(&mut self, raiz: bool, largo: bool, entra: u16) -> i32 {
        let x: i32 = if largo && self.div_doble { ((self.div_entra as i32) << 16) | entra as i32 } else { entra as i16 as i32 };
        let mascara = x >> 31;
        let mut dato = x ^ mascara;
        if x > -32768 {
            dato -= mascara;
        }
        let r = if dato == 0 {
            0x7FFF_FFFF
        } else if x == -32768 {
            0xFFFF_0000u32 as i32
        } else {
            let despl = (dato as u32).leading_zeros();
            let indice = ((((dato as u64) << despl) & 0x7FC0_0000) >> 22) as usize;
            if raiz {
                let t = tablas().1[(indice & 0x1FE) | (despl as usize & 1)] as i32;
                (((0x10000 | t) << 14) >> ((31 - despl) >> 1)) ^ mascara
            } else {
                let t = tablas().0[indice] as i32;
                (((0x10000 | t) << 14) >> (31 - despl)) ^ mascara
            }
        };
        self.div_doble = false;
        self.div_sale = (r >> 16) as i16;
        r
    }

    fn vector(&mut self, i: u32) {
        let (e, vt, vs, vd) = (((i >> 21) & 15) as usize, ((i >> 16) & 31) as usize, ((i >> 11) & 31) as usize, ((i >> 6) & 31) as usize);
        let s = self.v[vs];
        let t = self.elegir(vt, e);
        let mut d = [0u16; 8];
        let func = i & 63;
        match func {
            // Las multiplicaciones: lo que cambia es que parte de cada
            // numero lleva signo, donde cae el producto en el acumulador y
            // si se suma a lo que habia.
            0x00..=0x0F => {
                for n in 0..8 {
                    let (ss, st) = (s[n] as i16 as i64, t[n] as i16 as i64);
                    let (us, ut) = (s[n] as i64, t[n] as i64);
                    let producto = match func & 7 {
                        0 | 1 => ss * st * 2,
                        4 => (us * ut) >> 16,
                        5 => ss * ut,
                        6 => us * st,
                        7 => (ss * st) << 16,
                        _ => 0,
                    };
                    let a = if func & 8 != 0 {
                        self.acc[n] + producto
                    } else if func < 2 {
                        producto + 0x8000
                    } else {
                        producto
                    };
                    let a = extender48(a);
                    self.acc[n] = a;
                    d[n] = match func & 7 {
                        0 | 5 | 7 => recorte_medio(a),
                        1 => recorte_sin_signo(a),
                        4 | 6 => {
                            if func & 8 != 0 {
                                recorte_bajo(a)
                            } else {
                                a as u16
                            }
                        }
                        _ => 0,
                    };
                }
                if matches!(func & 7, 2 | 3) {
                    // VMULQ, VMACQ, VRNDx: cosa de video (MPEG), no de audio.
                    self.rarezas += 1;
                }
            }
            // Sumas y restas.
            0x10 | 0x11 => {
                for n in 0..8 {
                    let (a, b, c) = (s[n] as i16 as i32, t[n] as i16 as i32, self.lleva[n] as i32);
                    let r = if func == 0x10 { a + b + c } else { a - b - c };
                    self.acc[n] = (self.acc[n] & !0xFFFF) | (r as u16 as i64);
                    d[n] = r.clamp(-32768, 32767) as u16;
                }
                self.lleva = [false; 8];
                self.distinto = [false; 8];
            }
            0x13 => {
                for n in 0..8 {
                    let (a, b) = (s[n] as i16, t[n] as i16);
                    let r = if a < 0 {
                        if b == -32768 {
                            0x7FFF
                        } else {
                            b.wrapping_neg() as u16
                        }
                    } else if a == 0 {
                        0
                    } else {
                        b as u16
                    };
                    // El acumulador se queda con el numero sin recortar.
                    let crudo = if a < 0 { b.wrapping_neg() as u16 } else { r };
                    self.acc[n] = (self.acc[n] & !0xFFFF) | crudo as i64;
                    d[n] = r;
                }
            }
            0x14 | 0x15 => {
                for n in 0..8 {
                    let (a, b) = (s[n] as i32, t[n] as i32);
                    let r = if func == 0x14 { a + b } else { a - b };
                    self.acc[n] = (self.acc[n] & !0xFFFF) | (r as u16 as i64);
                    d[n] = r as u16;
                    self.lleva[n] = if func == 0x14 { r > 0xFFFF } else { r < 0 };
                    self.distinto[n] = func == 0x15 && a != b;
                }
            }
            0x1D => {
                // VSAR: saca un tercio del acumulador.
                for n in 0..8 {
                    d[n] = match e {
                        8 => (self.acc[n] >> 32) as u16,
                        9 => (self.acc[n] >> 16) as u16,
                        10 => self.acc[n] as u16,
                        _ => 0,
                    };
                }
            }
            // Comparaciones: se queda el numero de `vs` o el de `vt`.
            0x20..=0x23 => {
                for n in 0..8 {
                    let (a, b) = (s[n] as i16, t[n] as i16);
                    let ambas = self.distinto[n] && self.lleva[n];
                    let si = match func {
                        0x20 => a < b || (a == b && ambas),
                        0x21 => a == b && !self.distinto[n],
                        0x22 => a != b || self.distinto[n],
                        _ => a > b || (a == b && !ambas),
                    };
                    self.comp[n] = si;
                    self.clip[n] = false;
                    d[n] = if si { s[n] } else { t[n] };
                    self.acc[n] = (self.acc[n] & !0xFFFF) | d[n] as i64;
                }
                self.lleva = [false; 8];
                self.distinto = [false; 8];
            }
            0x24 => {
                // VCL: recorta `vs` entre -vt y vt, con lo que dejo VCH.
                for n in 0..8 {
                    let signo = self.lleva[n];
                    let igual = !self.distinto[n];
                    let vb = s[n];
                    let vc = if signo { t[n].wrapping_neg() } else { t[n] };
                    let cero = vb.wrapping_sub(vc) == 0;
                    let no_tope = !(vb == 0xFFFF && vc == 0);
                    let le_nuevo = if self.vce[n] { cero || no_tope } else { cero && no_tope };
                    let ge_nuevo = vb >= vc;
                    let le = if igual && signo { le_nuevo } else { self.comp[n] };
                    let ge = if igual && !signo { ge_nuevo } else { self.clip[n] };
                    d[n] = if if signo { le } else { ge } { vc } else { vb };
                    self.acc[n] = (self.acc[n] & !0xFFFF) | d[n] as i64;
                    self.clip[n] = ge;
                    self.comp[n] = le;
                }
                self.lleva = [false; 8];
                self.distinto = [false; 8];
                self.vce = [false; 8];
            }
            0x25 => {
                // VCH: lo mismo, para numeros con signo.
                for n in 0..8 {
                    let (a, b) = (s[n] as i16, t[n] as i16);
                    let signo = (a ^ b) < 0;
                    let vc = if signo { b.wrapping_neg() } else { b };
                    let vce = signo && a == !b;
                    let igual = a == vc || vce;
                    let le = if signo { b <= a.wrapping_neg() } else { b < 0 };
                    let ge = if signo { b < 0 } else { a >= b };
                    d[n] = if if signo { le } else { ge } { vc as u16 } else { s[n] };
                    self.acc[n] = (self.acc[n] & !0xFFFF) | d[n] as i64;
                    self.clip[n] = ge;
                    self.comp[n] = le;
                    self.distinto[n] = !igual;
                    self.lleva[n] = signo;
                    self.vce[n] = vce;
                }
            }
            0x26 => {
                // VCR: como VCH, en complemento a uno.
                for n in 0..8 {
                    let (a, b) = (s[n] as i16, t[n] as i16);
                    let signo = (a ^ b) < 0;
                    let le = if signo { b <= !a } else { b < 0 };
                    let ge = if signo { b < 0 } else { a >= b };
                    d[n] = if le { (if signo { !b } else { b }) as u16 } else { s[n] };
                    self.acc[n] = (self.acc[n] & !0xFFFF) | d[n] as i64;
                    self.clip[n] = ge;
                    self.comp[n] = le;
                }
                self.lleva = [false; 8];
                self.distinto = [false; 8];
                self.vce = [false; 8];
            }
            0x27 => {
                for n in 0..8 {
                    d[n] = if self.comp[n] { s[n] } else { t[n] };
                    self.acc[n] = (self.acc[n] & !0xFFFF) | d[n] as i64;
                }
            }
            0x28..=0x2D => {
                for n in 0..8 {
                    let r = match func {
                        0x28 => s[n] & t[n],
                        0x29 => !(s[n] & t[n]),
                        0x2A => s[n] | t[n],
                        0x2B => !(s[n] | t[n]),
                        0x2C => s[n] ^ t[n],
                        _ => !(s[n] ^ t[n]),
                    };
                    d[n] = r;
                    self.acc[n] = (self.acc[n] & !0xFFFF) | r as i64;
                }
            }
            // Inversos, raices y copias: de un solo numero.
            0x30..=0x36 => {
                let entra = self.v[vt][e & 7];
                let r = match func {
                    0x30 | 0x31 => self.inverso(false, func == 0x31, entra) as u16,
                    0x34 | 0x35 => self.inverso(true, func == 0x35, entra) as u16,
                    0x32 | 0x36 => {
                        self.div_doble = true;
                        self.div_entra = entra as i16;
                        self.div_sale as u16
                    }
                    _ => entra,
                };
                for n in 0..8 {
                    self.acc[n] = (self.acc[n] & !0xFFFF) | t[n] as i64;
                }
                d = self.v[vd];
                d[vs & 7] = r;
            }
            0x37 | 0x3F => return,
            _ => {
                self.rarezas += 1;
            }
        }
        self.v[vd] = d;
    }

    /// Las cargas de vectores desde la memoria.
    fn cargar_vector(&mut self, i: u32) {
        let (base, vt, tipo, e) = (((i >> 21) & 31) as usize, ((i >> 16) & 31) as usize, (i >> 11) & 31, ((i >> 7) & 15) as usize);
        let salto = ((i as i32) << 25) >> 25;
        let tam = [0, 1, 2, 3, 4, 4, 3, 3, 4, 4, 4, 4];
        let Some(&despl) = tam.get(tipo as usize) else {
            self.rarezas += 1;
            return;
        };
        let mut dir = self.r[base].wrapping_add((salto << despl) as u32);
        match tipo {
            0..=3 => {
                let n = 1usize << tipo;
                for b in e..(e + n).min(16) {
                    let v = self.d8(dir);
                    self.poner_byte(vt, b, v);
                    dir = dir.wrapping_add(1);
                }
            }
            4 => {
                let fin = (16 + e).saturating_sub((dir & 15) as usize).min(16);
                for b in e..fin {
                    let v = self.d8(dir);
                    self.poner_byte(vt, b, v);
                    dir = dir.wrapping_add(1);
                }
            }
            5 => {
                let empieza = (16 + e).saturating_sub((dir & 15) as usize);
                dir &= !15;
                for b in empieza..16 {
                    let v = self.d8(dir);
                    self.poner_byte(vt, b, v);
                    dir = dir.wrapping_add(1);
                }
            }
            6 | 7 => {
                let indice = ((dir & 7) as usize).wrapping_sub(e);
                dir &= !7;
                for n in 0..8 {
                    let v = self.d8(dir.wrapping_add((indice.wrapping_add(n) & 15) as u32)) as u16;
                    self.v[vt][n] = v << if tipo == 6 { 8 } else { 7 };
                }
            }
            8 => {
                let indice = ((dir & 7) as usize).wrapping_sub(e);
                dir &= !7;
                for n in 0..8 {
                    self.v[vt][n] = (self.d8(dir.wrapping_add((indice.wrapping_add(n * 2) & 15) as u32)) as u16) << 7;
                }
            }
            _ => self.rarezas += 1,
        }
    }

    /// Y los guardados.
    fn guardar_vector(&mut self, i: u32) {
        let (base, vt, tipo, e) = (((i >> 21) & 31) as usize, ((i >> 16) & 31) as usize, (i >> 11) & 31, ((i >> 7) & 15) as usize);
        let salto = ((i as i32) << 25) >> 25;
        let tam = [0, 1, 2, 3, 4, 4, 3, 3, 4, 4, 4, 4];
        let Some(&despl) = tam.get(tipo as usize) else {
            self.rarezas += 1;
            return;
        };
        let mut dir = self.r[base].wrapping_add((salto << despl) as u32);
        match tipo {
            0..=3 => {
                for b in e..e + (1usize << tipo) {
                    let v = self.byte(vt, b);
                    self.p8(dir, v);
                    dir = dir.wrapping_add(1);
                }
            }
            4 => {
                for b in e..e + 16 - (dir & 15) as usize {
                    let v = self.byte(vt, b);
                    self.p8(dir, v);
                    dir = dir.wrapping_add(1);
                }
            }
            5 => {
                let n = (dir & 15) as usize;
                let base_b = 16 - n;
                dir &= !15;
                for b in e..e + n {
                    let v = self.byte(vt, b + base_b);
                    self.p8(dir, v);
                    dir = dir.wrapping_add(1);
                }
            }
            6 | 7 => {
                for b in e..e + 8 {
                    let entero = ((b & 15) < 8) == (tipo == 6);
                    let v = if entero { self.byte(vt, (b & 7) << 1) } else { (self.v[vt][b & 7] >> 7) as u8 };
                    self.p8(dir, v);
                    dir = dir.wrapping_add(1);
                }
            }
            8 => {
                let indice = (dir & 7) as usize;
                dir &= !7;
                for n in 0..8 {
                    let b = e + n * 2;
                    let v = (self.byte(vt, b) << 1) | (self.byte(vt, b + 1) >> 7);
                    self.p8(dir.wrapping_add(((indice + n * 2) & 15) as u32), v);
                }
            }
            _ => self.rarezas += 1,
        }
    }

    /// Ejecuta el programa hasta que se pare (su `BREAK`, o una orden de
    /// parar) o hasta `tope` instrucciones. Devuelve las que ha hecho.
    pub fn correr(&mut self, io: &mut dyn IoRsp, tope: u64) -> u64 {
        let mut pc = self.pc & 0xFFC;
        let mut sig = (pc + 4) & 0xFFC;
        let mut hechas = 0;
        while hechas < tope {
            hechas += 1;
            let en = 0x1000 + pc as usize;
            let i = u32::from_be_bytes([self.mem[en], self.mem[en + 1], self.mem[en + 2], self.mem[en + 3]]);
            let aqui = pc;
            pc = sig;
            sig = (sig + 4) & 0xFFC;
            let (rs, rt, rd, sa) = (((i >> 21) & 31) as usize, ((i >> 16) & 31) as usize, ((i >> 11) & 31) as usize, (i >> 6) & 31);
            let inm = i as i16 as i32 as u32;
            let a_donde = aqui.wrapping_add(4).wrapping_add(inm << 2) & 0xFFC;
            let (a, b) = (self.r[rs], self.r[rt]);
            let dir = a.wrapping_add(inm);
            fn poner(r: &mut [u32; 32], n: usize, v: u32) {
                if n != 0 {
                    r[n] = v;
                }
            }
            match i >> 26 {
                0 => match i & 63 {
                    0 => poner(&mut self.r, rd, b << sa),
                    2 => poner(&mut self.r, rd, b >> sa),
                    3 => poner(&mut self.r, rd, ((b as i32) >> sa) as u32),
                    4 => poner(&mut self.r, rd, b << (a & 31)),
                    6 => poner(&mut self.r, rd, b >> (a & 31)),
                    7 => poner(&mut self.r, rd, ((b as i32) >> (a & 31)) as u32),
                    8 => sig = a & 0xFFC,
                    9 => {
                        sig = a & 0xFFC;
                        poner(&mut self.r, rd, (aqui + 8) & 0xFFC);
                    }
                    13 => {
                        io.parar();
                        break;
                    }
                    32 | 33 => poner(&mut self.r, rd, a.wrapping_add(b)),
                    34 | 35 => poner(&mut self.r, rd, a.wrapping_sub(b)),
                    36 => poner(&mut self.r, rd, a & b),
                    37 => poner(&mut self.r, rd, a | b),
                    38 => poner(&mut self.r, rd, a ^ b),
                    39 => poner(&mut self.r, rd, !(a | b)),
                    42 => poner(&mut self.r, rd, ((a as i32) < (b as i32)) as u32),
                    43 => poner(&mut self.r, rd, (a < b) as u32),
                    _ => {}
                },
                1 => {
                    let si = if rt & 1 == 0 { (a as i32) < 0 } else { (a as i32) >= 0 };
                    if rt & 16 != 0 {
                        self.r[31] = (aqui + 8) & 0xFFC;
                    }
                    if si {
                        sig = a_donde;
                    }
                }
                2 => sig = (i << 2) & 0xFFC,
                3 => {
                    sig = (i << 2) & 0xFFC;
                    self.r[31] = (aqui + 8) & 0xFFC;
                }
                4 if a == b => sig = a_donde,
                5 if a != b => sig = a_donde,
                6 if (a as i32) <= 0 => sig = a_donde,
                7 if (a as i32) > 0 => sig = a_donde,
                4..=7 => {}
                8 | 9 => poner(&mut self.r, rt, a.wrapping_add(inm)),
                10 => poner(&mut self.r, rt, ((a as i32) < (inm as i32)) as u32),
                11 => poner(&mut self.r, rt, (a < inm) as u32),
                12 => poner(&mut self.r, rt, a & (i & 0xFFFF)),
                13 => poner(&mut self.r, rt, a | (i & 0xFFFF)),
                14 => poner(&mut self.r, rt, a ^ (i & 0xFFFF)),
                15 => poner(&mut self.r, rt, i << 16),
                16 => match rs {
                    0 => {
                        let v = io.leer(rd & 15);
                        poner(&mut self.r, rt, v);
                    }
                    4 => {
                        io.escribir(rd & 15, b, &mut self.mem);
                        if io.parado() {
                            break;
                        }
                    }
                    _ => {}
                },
                18 => match rs {
                    0 => {
                        let e = ((i >> 7) & 15) as usize;
                        let v = ((self.byte(rd, e) as u16) << 8) | self.byte(rd, e + 1) as u16;
                        poner(&mut self.r, rt, v as i16 as i32 as u32);
                    }
                    2 => {
                        let v = match rd & 3 {
                            0 => self.vco() as i16 as i32 as u32,
                            1 => self.vcc() as i16 as i32 as u32,
                            _ => (0..8).fold(0u32, |x, n| x | ((self.vce[n] as u32) << n)),
                        };
                        poner(&mut self.r, rt, v);
                    }
                    4 => {
                        let e = ((i >> 7) & 15) as usize;
                        self.poner_byte(rd, e, (b >> 8) as u8);
                        if e != 15 {
                            self.poner_byte(rd, e + 1, b as u8);
                        }
                    }
                    6 => {
                        for n in 0..8 {
                            match rd & 3 {
                                0 => {
                                    self.lleva[n] = b & (1 << n) != 0;
                                    self.distinto[n] = b & (1 << (n + 8)) != 0;
                                }
                                1 => {
                                    self.comp[n] = b & (1 << n) != 0;
                                    self.clip[n] = b & (1 << (n + 8)) != 0;
                                }
                                _ => self.vce[n] = b & (1 << n) != 0,
                            }
                        }
                    }
                    16..=31 => self.vector(i),
                    _ => self.rarezas += 1,
                },
                32 => {
                    let v = self.d8(dir) as i8 as i32 as u32;
                    poner(&mut self.r, rt, v);
                }
                33 => {
                    let v = self.d16(dir) as i16 as i32 as u32;
                    poner(&mut self.r, rt, v);
                }
                35 | 39 => {
                    let v = self.d32(dir);
                    poner(&mut self.r, rt, v);
                }
                36 => {
                    let v = self.d8(dir) as u32;
                    poner(&mut self.r, rt, v);
                }
                37 => {
                    let v = self.d16(dir) as u32;
                    poner(&mut self.r, rt, v);
                }
                40 => self.p8(dir, b as u8),
                41 => self.p16(dir, b as u16),
                43 => self.p32(dir, b),
                50 => self.cargar_vector(i),
                58 => self.guardar_vector(i),
                _ => self.rarezas += 1,
            }
        }
        self.pc = pc;
        // Si se ha parado en medio de un salto, se pierde: los programas
        // paran con el salto ya dado.
        let _ = sig;
        hechas
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    pub struct Suelto {
        pub parado: bool,
        pub escritos: Vec<(usize, u32)>,
    }
    impl IoRsp for Suelto {
        fn leer(&mut self, n: usize) -> u32 {
            0x1000 + n as u32
        }
        fn escribir(&mut self, n: usize, v: u32, _mem: &mut [u8]) {
            self.escritos.push((n, v));
        }
        fn parar(&mut self) {
            self.parado = true;
        }
        fn parado(&mut self) -> bool {
            self.parado
        }
    }

    fn con_programa(p: &[u32]) -> (Rsp, Suelto) {
        let mut r = Rsp::nuevo();
        for (n, w) in p.iter().enumerate() {
            r.mem[0x1000 + n * 4..0x1004 + n * 4].copy_from_slice(&w.to_be_bytes());
        }
        (r, Suelto { parado: false, escritos: Vec::new() })
    }

    fn vec_op(func: u32, vd: u32, vs: u32, vt: u32, e: u32) -> u32 {
        (18 << 26) | (1 << 25) | (e << 21) | (vt << 16) | (vs << 11) | (vd << 6) | func
    }
    fn lqv(vt: u32, base: u32, salto: u32) -> u32 {
        (50 << 26) | (base << 21) | (vt << 16) | (4 << 11) | (salto & 0x7F)
    }
    fn sqv(vt: u32, base: u32, salto: u32) -> u32 {
        (58 << 26) | (base << 21) | (vt << 16) | (4 << 11) | (salto & 0x7F)
    }
    const BREAK: u32 = 13;

    fn poner16(r: &mut Rsp, dir: usize, v: &[i32]) {
        for (n, x) in v.iter().enumerate() {
            r.mem[dir + n * 2..dir + n * 2 + 2].copy_from_slice(&(*x as u16).to_be_bytes());
        }
    }
    fn leer16(r: &Rsp, dir: usize) -> Vec<i32> {
        (0..8).map(|n| i16::from_be_bytes([r.mem[dir + n * 2], r.mem[dir + n * 2 + 1]]) as i32).collect()
    }

    /// Carga dos vectores de 0x000 y 0x010, hace la operacion y deja el
    /// resultado en 0x020 (y lo que pidan las siguientes, en 0x030...).
    fn operar(a: &[i32], b: &[i32], ops: &[u32]) -> Rsp {
        let mut p = vec![lqv(1, 0, 0), lqv(2, 0, 1)];
        for (n, op) in ops.iter().enumerate() {
            p.push(*op);
            p.push(sqv(3, 0, 2 + n as u32));
        }
        p.push(BREAK);
        let (mut r, mut io) = con_programa(&p);
        poner16(&mut r, 0, a);
        poner16(&mut r, 16, b);
        r.correr(&mut io, 1000);
        assert!(io.parado);
        r
    }

    #[test]
    fn el_mips_recortado_salta_carga_y_para() {
        // r1 = 5; bucle: r2 += r1; r1 -= 1; bne r1, 0; guarda r2 en 0x40.
        let p = [
            (9 << 26) | (1 << 16) | 5,
            (33) | (2 << 21) | (1 << 16) | (2 << 11),
            (9 << 26) | (1 << 21) | (1 << 16) | 0xFFFF,
            (5 << 26) | (1 << 21) | 0xFFFD,
            0,
            (43 << 26) | (2 << 16) | 0x40,
            // mtc0 r2 al registro 4, y un jal para ver r31.
            (16 << 26) | (4 << 21) | (2 << 16) | (4 << 11),
            (3 << 26) | 9,
            0,
            BREAK,
        ];
        let (mut r, mut io) = con_programa(&p);
        let n = r.correr(&mut io, 1000);
        assert!(io.parado && n < 40);
        assert_eq!(r.d32(0x40), 15);
        assert_eq!(io.escritos, vec![(4, 15)]);
        assert_eq!(r.r[31], 0x24);
        assert_eq!(r.pc, 0x28);
    }

    #[test]
    fn las_multiplicaciones_con_su_acumulador() {
        let a = [0x4000, -0x4000, 0x7FFF, -0x8000, 100, -100, 0x1234, 0];
        let b = [0x4000, 0x4000, 0x7FFF, -0x8000, 200, 300, 0x0002, 5];
        // VMULF: a*b*2 con redondeo, la parte media.
        let r = operar(&a, &b, &[vec_op(0, 3, 1, 2, 0)]);
        assert_eq!(leer16(&r, 0x20), vec![0x2000, -0x2000, 0x7FFE, 0x7FFF, 1, -1, 0, 0]);
        // VMUDH y VMADH: enteros; lo que no cabe se recorta.
        let r = operar(&a, &b, &[vec_op(7, 3, 1, 2, 0), vec_op(15, 3, 1, 2, 0)]);
        assert_eq!(leer16(&r, 0x20), vec![0x7FFF, -0x8000, 0x7FFF, 0x7FFF, 20000, -30000, 0x2468, 0]);
        // (-32768 al cuadrado, dos veces, da la vuelta a los 48 bits.)
        assert_eq!(leer16(&r, 0x30), vec![0x7FFF, -0x8000, 0x7FFF, -0x8000, 0x7FFF, -0x8000, 0x48D0, 0]);
        // VMUDL: sin signo, la parte alta del producto.
        let r = operar(&[0x8000u16 as i16 as i32, 0xFFFFu16 as i16 as i32, 1, 0, 0, 0, 0, 0], &[0x8000u16 as i16 as i32, 0xFFFFu16 as i16 as i32, 1, 0, 0, 0, 0, 0], &[vec_op(4, 3, 1, 2, 0)]);
        assert_eq!(leer16(&r, 0x20)[..3], [0x4000, -2, 0]);
        // VMUDM (con signo por sin signo, parte media) y VMUDN (al reves,
        // parte baja): las dos mitades de una multiplicacion de 32 bits.
        let r = operar(&[-2, 3, 0, 0, 0, 0, 0, 0], &[0x8000u16 as i16 as i32, 0x4000, 0, 0, 0, 0, 0, 0], &[vec_op(5, 3, 1, 2, 0), vec_op(6, 3, 1, 2, 0)]);
        assert_eq!(leer16(&r, 0x20)[..2], [-1, 0]);
        assert_eq!(leer16(&r, 0x30)[..2], [0, -0x4000]);
    }

    #[test]
    fn sumas_comparaciones_y_recortes() {
        let a = [30000, -30000, 5, -5, 7, 0, 100, -100];
        let b = [10000, -10000, 5, 6, -7, 0, 50, -50];
        // VADD y VSUB recortan.
        let r = operar(&a, &b, &[vec_op(0x10, 3, 1, 2, 0), vec_op(0x11, 3, 1, 2, 0)]);
        assert_eq!(leer16(&r, 0x20), vec![32767, -32768, 10, 1, 0, 0, 150, -150]);
        assert_eq!(leer16(&r, 0x30), vec![20000, -20000, 0, -11, 14, 0, 50, -50]);
        // VLT, VGE: el menor y el mayor.
        let r = operar(&a, &b, &[vec_op(0x20, 3, 1, 2, 0), vec_op(0x23, 3, 1, 2, 0)]);
        assert_eq!(leer16(&r, 0x20), vec![10000, -30000, 5, -5, -7, 0, 50, -100]);
        assert_eq!(leer16(&r, 0x30), vec![30000, -10000, 5, 6, 7, 0, 100, -50]);
        // VCH: recorta `a` entre -b y b (b positivo).
        let r = operar(&[500, -500, 20, -20, 0, 99, -99, 100], &[100, 100, 100, 100, 100, 100, 100, 100], &[vec_op(0x25, 3, 1, 2, 0)]);
        assert_eq!(leer16(&r, 0x20), vec![100, -100, 20, -20, 0, 99, -99, 100]);
        // VAND, VOR, VXOR.
        let r = operar(&[0x0F0F; 8], &[0x00FF; 8], &[vec_op(0x28, 3, 1, 2, 0), vec_op(0x2A, 3, 1, 2, 0), vec_op(0x2C, 3, 1, 2, 0)]);
        assert_eq!(leer16(&r, 0x20)[0], 0x000F);
        assert_eq!(leer16(&r, 0x30)[0], 0x0FFF);
        assert_eq!(leer16(&r, 0x40)[0], 0x0FF0);
        // El segundo operando repitiendo un solo numero (e = 8 + 3).
        let r = operar(&[1, 2, 3, 4, 5, 6, 7, 8], &[10, 20, 30, 40, 50, 60, 70, 80], &[vec_op(0x10, 3, 1, 2, 11), vec_op(0x10, 3, 1, 2, 2)]);
        assert_eq!(leer16(&r, 0x20), vec![41, 42, 43, 44, 45, 46, 47, 48]);
        assert_eq!(leer16(&r, 0x30), vec![11, 12, 33, 34, 55, 56, 77, 78]);
    }

    #[test]
    fn el_acumulador_se_saca_por_tercios() {
        // 0x4000 * 0x4000 * 4 veces por VMADH: 0x1000_0000 * 4 en la parte
        // media y alta.
        let ops = [vec_op(7, 3, 1, 2, 0), vec_op(15, 3, 1, 2, 0), vec_op(15, 3, 1, 2, 0), vec_op(15, 3, 1, 2, 0), vec_op(0x1D, 3, 0, 0, 8), vec_op(0x1D, 3, 0, 0, 9), vec_op(0x1D, 3, 0, 0, 10)];
        let r = operar(&[0x4000; 8], &[0x4000; 8], &ops);
        assert_eq!(leer16(&r, 0x60)[0], 0x4000);
        assert_eq!(leer16(&r, 0x70)[0], 0);
        assert_eq!(leer16(&r, 0x80)[0], 0);
    }

    #[test]
    fn las_cargas_y_guardados_a_trozos() {
        // LSV, LDV, SSV, SDV, LRV/SRV con una direccion que no es multiplo
        // de 16, y MFC2 / MTC2.
        let op = |cod: u32, vt: u32, tipo: u32, e: u32, salto: u32| (cod << 26) | (vt << 16) | (tipo << 11) | (e << 7) | (salto & 0x7F);
        let p = [
            op(50, 1, 3, 0, 0),          // LDV v1[0] <- 0x000 (8 bytes)
            op(50, 1, 1, 8, 4),          // LSV v1[8] <- 0x008 (2 bytes)
            op(58, 1, 3, 0, 4),          // SDV v1[0] -> 0x020
            op(58, 1, 1, 8, 20),         // SSV v1[8] -> 0x028
            (9 << 26) | (5 << 16) | 0x45, // r5 = 0x45
            (58 << 26) | (5 << 21) | (1 << 16) | (4 << 11), // SQV v1 -> 0x45 (11 bytes, hasta 0x4F)
            (58 << 26) | (5 << 21) | (1 << 16) | (5 << 11) | 1, // SRV v1 -> 0x50.. (lo que falta: 5 bytes)
            (18 << 26) | (5 << 16) | (1 << 11) | (2 << 7), // MFC2 r5 <- v1[2]
            (18 << 26) | (4 << 21) | (5 << 16) | (2 << 11) | (0 << 7), // MTC2 v2[0] <- r5
            op(58, 2, 1, 0, 0x30),       // SSV v2[0] -> 0x060
            BREAK,
        ];
        let (mut r, mut io) = con_programa(&p);
        for n in 0..16 {
            r.mem[n] = 0x11u8.wrapping_mul(n as u8 + 1);
        }
        r.correr(&mut io, 100);
        assert!(io.parado);
        assert_eq!(&r.mem[0x20..0x2A], &[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA]);
        // SQV desde 0x45: los 11 primeros bytes del registro; SRV en 0x55
        // (0x45 + 16): los 5 ultimos, en 0x50..0x54.
        assert_eq!(&r.mem[0x45..0x50], &[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0]);
        assert_eq!(&r.mem[0x50..0x55], &[0, 0, 0, 0, 0]);
        assert_eq!(r.r[5], 0x3344);
        assert_eq!(&r.mem[0x60..0x62], &[0x33, 0x44]);
        assert_eq!(r.rarezas, 0);
    }

    #[test]
    fn los_inversos_salen_de_la_tabla() {
        // 1/2 en coma fija: VRCP de 2 da 0x7FFF... la parte baja; y con
        // VRCPH antes, la alta.
        let p = [
            lqv(1, 0, 0),
            vec_op(0x30, 3, 0, 1, 8), // VRCP v3[0] <- 1 / v1[0]
            vec_op(0x32, 3, 1, 1, 8), // VRCPH v3[1] <- la parte alta
            sqv(3, 0, 2),
            BREAK,
        ];
        let (mut r, mut io) = con_programa(&p);
        poner16(&mut r, 0, &[2, 0, 0, 0, 0, 0, 0, 0]);
        r.correr(&mut io, 100);
        let v = leer16(&r, 0x20);
        let entero = ((v[1] as u32) << 16) | (v[0] as u16 as u32);
        // 1/2 con 31 bits de fraccion... en la escala del chip: 0x7FFFFFFF
        // para 1/1 y cerca de 0x40000000 para 1/2.
        assert!((0x3FFF_0000..=0x4000_FFFF).contains(&entero), "{entero:08X}");
    }
}
