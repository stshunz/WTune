//! El Motorola 68000: el procesador de sonido de la Saturn (y de media
//! historia de los ordenadores y las recreativas). Ocho registros de datos,
//! ocho de direcciones (el ultimo es la pila, y hay una para el modo
//! supervisor y otra para el de usuario), instrucciones de 16 bits con sus
//! palabras de mas, y todo en orden «grande primero».
//!
//! Se interpreta instruccion a instruccion. El tiempo se cuenta por los
//! accesos a memoria (cuatro ciclos cada uno), que es como lo gasta el
//! procesador de verdad, con un anadido en las multiplicaciones, las
//! divisiones y los desplazamientos.

pub trait Bus68k {
    fn leer8(&mut self, dir: u32) -> u8;
    fn leer16(&mut self, dir: u32) -> u16;
    fn escribir8(&mut self, dir: u32, v: u8);
    fn escribir16(&mut self, dir: u32, v: u16);
}

const C: u16 = 1;
const V: u16 = 2;
const Z: u16 = 4;
const N: u16 = 8;
const X: u16 = 16;
const SUPERVISOR: u16 = 0x2000;

/// Donde esta un operando.
#[derive(Clone, Copy)]
enum Ea {
    D(usize),
    A(usize),
    Mem(u32),
    Inm(u32),
}

pub struct M68k {
    pub d: [u32; 8],
    pub a: [u32; 8],
    pub pc: u32,
    pub sr: u16,
    /// La pila del otro modo (la de usuario mientras se esta en supervisor).
    otra_pila: u32,
    /// Parado por STOP hasta la proxima interrupcion.
    pub parado: bool,
    /// Los ciclos gastados desde que se pusieron a cero.
    pub ciclos: u64,
    pub rarezas: u32,
    /// La primera instruccion que no se ha sabido hacer: donde y cual.
    pub primera_rara: Option<(u32, u32)>,
}

fn mascara(tam: u32) -> u32 {
    match tam {
        1 => 0xFF,
        2 => 0xFFFF,
        _ => 0xFFFF_FFFF,
    }
}
fn signo(tam: u32) -> u32 {
    1 << (tam * 8 - 1)
}
fn extender(v: u32, tam: u32) -> u32 {
    match tam {
        1 => v as u8 as i8 as i32 as u32,
        2 => v as u16 as i16 as i32 as u32,
        _ => v,
    }
}

impl M68k {
    pub fn nuevo() -> M68k {
        M68k { d: [0; 8], a: [0; 8], pc: 0, sr: 0x2700, otra_pila: 0, parado: false, ciclos: 0, rarezas: 0, primera_rara: None }
    }

    /// Como al encenderse: la pila y el principio salen de las dos primeras
    /// direcciones de la memoria.
    pub fn reiniciar<B: Bus68k>(&mut self, b: &mut B) {
        self.sr = 0x2700;
        self.parado = false;
        self.a[7] = self.leer32(b, 0);
        self.pc = self.leer32(b, 4);
    }

    // ---- La memoria ----

    fn leer16<B: Bus68k>(&mut self, b: &mut B, dir: u32) -> u32 {
        self.ciclos += 4;
        b.leer16(dir & 0xFF_FFFE) as u32
    }
    fn leer32<B: Bus68k>(&mut self, b: &mut B, dir: u32) -> u32 {
        (self.leer16(b, dir) << 16) | self.leer16(b, dir.wrapping_add(2))
    }
    fn leer<B: Bus68k>(&mut self, b: &mut B, dir: u32, tam: u32) -> u32 {
        match tam {
            1 => {
                self.ciclos += 4;
                b.leer8(dir & 0xFF_FFFF) as u32
            }
            2 => self.leer16(b, dir),
            _ => self.leer32(b, dir),
        }
    }
    fn escribir<B: Bus68k>(&mut self, b: &mut B, dir: u32, tam: u32, v: u32) {
        match tam {
            1 => {
                self.ciclos += 4;
                b.escribir8(dir & 0xFF_FFFF, v as u8);
            }
            2 => {
                self.ciclos += 4;
                b.escribir16(dir & 0xFF_FFFE, v as u16);
            }
            _ => {
                self.ciclos += 8;
                b.escribir16(dir & 0xFF_FFFE, (v >> 16) as u16);
                b.escribir16(dir.wrapping_add(2) & 0xFF_FFFE, v as u16);
            }
        }
    }
    /// La palabra siguiente del programa.
    fn palabra<B: Bus68k>(&mut self, b: &mut B) -> u32 {
        let v = self.leer16(b, self.pc);
        self.pc = self.pc.wrapping_add(2);
        v
    }
    fn larga<B: Bus68k>(&mut self, b: &mut B) -> u32 {
        (self.palabra(b) << 16) | self.palabra(b)
    }
    fn apilar<B: Bus68k>(&mut self, b: &mut B, tam: u32, v: u32) {
        self.a[7] = self.a[7].wrapping_sub(tam);
        self.escribir(b, self.a[7], tam, v);
    }
    fn desapilar<B: Bus68k>(&mut self, b: &mut B, tam: u32) -> u32 {
        let v = self.leer(b, self.a[7], tam);
        self.a[7] = self.a[7].wrapping_add(tam);
        v
    }

    // ---- El estado ----

    /// Cambia el registro de estado entero: si cambia de modo, cambia de pila.
    pub fn poner_sr(&mut self, v: u16) {
        let v = v & 0xA71F;
        if (self.sr ^ v) & SUPERVISOR != 0 {
            std::mem::swap(&mut self.a[7], &mut self.otra_pila);
        }
        self.sr = v;
    }
    fn marca(&mut self, bit: u16, si: bool) {
        if si {
            self.sr |= bit;
        } else {
            self.sr &= !bit;
        }
    }
    fn nz(&mut self, v: u32, tam: u32) {
        self.marca(N, v & signo(tam) != 0);
        self.marca(Z, v & mascara(tam) == 0);
    }
    /// Las marcas de una operacion logica: negativo y cero; sin acarreo.
    fn logica(&mut self, v: u32, tam: u32) {
        self.nz(v, tam);
        self.sr &= !(V | C);
    }

    fn cumple(&self, cond: u32) -> bool {
        let (c, v, z, n) = (self.sr & C != 0, self.sr & V != 0, self.sr & Z != 0, self.sr & N != 0);
        match cond {
            0 => true,
            1 => false,
            2 => !c && !z,
            3 => c || z,
            4 => !c,
            5 => c,
            6 => !z,
            7 => z,
            8 => !v,
            9 => v,
            10 => !n,
            11 => n,
            12 => n == v,
            13 => n != v,
            14 => !z && n == v,
            _ => z || n != v,
        }
    }

    /// Una excepcion: guarda donde iba y el estado, pasa a supervisor y
    /// salta a lo que diga su vector.
    pub fn excepcion<B: Bus68k>(&mut self, b: &mut B, vector: u32) {
        let sr = self.sr;
        self.poner_sr((sr | SUPERVISOR) & !0x8000);
        self.apilar(b, 4, self.pc);
        self.apilar(b, 2, sr as u32);
        self.pc = self.leer32(b, vector * 4);
    }

    /// Pide una interrupcion de un nivel (1 a 7). Devuelve si se atiende:
    /// solo las de nivel mayor que el que este permitido (y la 7 siempre).
    pub fn interrumpir<B: Bus68k>(&mut self, b: &mut B, nivel: u32) -> bool {
        let permitido = ((self.sr >> 8) & 7) as u32;
        if nivel == 0 || (nivel <= permitido && nivel < 7) {
            return false;
        }
        self.parado = false;
        self.excepcion(b, 24 + nivel);
        self.sr = (self.sr & !0x0700) | ((nivel as u16) << 8);
        self.ciclos += 20;
        true
    }

    // ---- Los operandos ----

    /// Donde esta el operando que dicen el modo y el registro. Lee las
    /// palabras de mas que hagan falta y mueve los registros que toque.
    fn ea<B: Bus68k>(&mut self, b: &mut B, modo: u32, reg: usize, tam: u32) -> Ea {
        // La pila va siempre de dos en dos, aunque se pida un byte.
        let paso = if tam == 1 && reg == 7 { 2 } else { tam };
        match modo {
            0 => Ea::D(reg),
            1 => Ea::A(reg),
            2 => Ea::Mem(self.a[reg]),
            3 => {
                let dir = self.a[reg];
                self.a[reg] = dir.wrapping_add(paso);
                Ea::Mem(dir)
            }
            4 => {
                self.a[reg] = self.a[reg].wrapping_sub(paso);
                Ea::Mem(self.a[reg])
            }
            5 => {
                let d = extender(self.palabra(b), 2);
                Ea::Mem(self.a[reg].wrapping_add(d))
            }
            6 => {
                let base = self.a[reg];
                Ea::Mem(self.con_indice(b, base))
            }
            _ => match reg {
                0 => Ea::Mem(extender(self.palabra(b), 2)),
                1 => Ea::Mem(self.larga(b)),
                2 => {
                    let base = self.pc;
                    let d = extender(self.palabra(b), 2);
                    Ea::Mem(base.wrapping_add(d))
                }
                3 => {
                    let base = self.pc;
                    Ea::Mem(self.con_indice(b, base))
                }
                4 => Ea::Inm(if tam == 4 { self.larga(b) } else { self.palabra(b) & mascara(tam) }),
                _ => {
                    self.rarezas += 1;
                    Ea::Inm(0)
                }
            },
        }
    }

    /// Base mas un registro de indice mas un desplazamiento corto.
    fn con_indice<B: Bus68k>(&mut self, b: &mut B, base: u32) -> u32 {
        let e = self.palabra(b);
        let n = ((e >> 12) & 7) as usize;
        let mut indice = if e & 0x8000 != 0 { self.a[n] } else { self.d[n] };
        if e & 0x0800 == 0 {
            indice = extender(indice, 2);
        }
        self.ciclos += 2;
        base.wrapping_add(indice).wrapping_add(extender(e & 0xFF, 1))
    }

    fn valor<B: Bus68k>(&mut self, b: &mut B, ea: Ea, tam: u32) -> u32 {
        match ea {
            Ea::D(n) => self.d[n] & mascara(tam),
            Ea::A(n) => self.a[n] & mascara(tam),
            Ea::Mem(dir) => self.leer(b, dir, tam),
            Ea::Inm(v) => v,
        }
    }

    fn guardar<B: Bus68k>(&mut self, b: &mut B, ea: Ea, tam: u32, v: u32) {
        match ea {
            Ea::D(n) => self.d[n] = (self.d[n] & !mascara(tam)) | (v & mascara(tam)),
            // En un registro de direcciones siempre entran los 32 bits.
            Ea::A(n) => self.a[n] = extender(v, tam),
            Ea::Mem(dir) => self.escribir(b, dir, tam, v),
            Ea::Inm(_) => self.rarezas += 1,
        }
    }

    // ---- Las cuentas ----

    fn sumar(&mut self, a: u32, b: u32, lleva: u32, tam: u32, con_x: bool) -> u32 {
        let m = mascara(tam);
        let r = (a & m) as u64 + (b & m) as u64 + lleva as u64;
        let v = r as u32 & m;
        let acarreo = r > m as u64;
        self.marca(C, acarreo);
        self.marca(X, acarreo);
        self.marca(V, (!(a ^ b) & (a ^ v)) & signo(tam) != 0);
        self.marca(N, v & signo(tam) != 0);
        // Con acarreo de entrada (ADDX), el cero solo se quita, no se pone.
        if con_x {
            if v != 0 {
                self.sr &= !Z;
            }
        } else {
            self.marca(Z, v == 0);
        }
        v
    }

    /// `a - b - lleva`. Con `x` a falso (las comparaciones) no toca la X.
    fn restar(&mut self, a: u32, b: u32, lleva: u32, tam: u32, con_x: bool, toca_x: bool) -> u32 {
        let m = mascara(tam);
        let r = ((a & m) as u64).wrapping_sub((b & m) as u64).wrapping_sub(lleva as u64);
        let v = r as u32 & m;
        let presta = (b & m) as u64 + lleva as u64 > (a & m) as u64;
        self.marca(C, presta);
        if toca_x {
            self.marca(X, presta);
        }
        self.marca(V, ((a ^ b) & (a ^ v)) & signo(tam) != 0);
        self.marca(N, v & signo(tam) != 0);
        if con_x {
            if v != 0 {
                self.sr &= !Z;
            }
        } else {
            self.marca(Z, v == 0);
        }
        v
    }

    /// Un desplazamiento o un giro. `tipo`: 0 aritmetico, 1 logico, 2 giro
    /// pasando por la X, 3 giro.
    fn desplazar(&mut self, tipo: u32, izquierda: bool, v: u32, cuanto: u32, tam: u32) -> u32 {
        let (m, s, bits) = (mascara(tam), signo(tam), tam * 8);
        let mut v = v & m;
        self.sr &= !(V | C);
        if tipo == 2 && self.sr & X != 0 {
            self.sr |= C;
        }
        self.ciclos += 2 * cuanto as u64;
        for _ in 0..cuanto {
            let sale = if izquierda { v & s != 0 } else { v & 1 != 0 };
            let entra = match tipo {
                0 if !izquierda => v & s != 0,
                2 => self.sr & X != 0,
                3 => sale,
                _ => false,
            };
            let antes = v;
            v = if izquierda { ((v << 1) | entra as u32) & m } else { (v >> 1) | if entra { s } else { 0 } };
            self.marca(C, sale);
            if tipo != 3 {
                self.marca(X, sale);
            }
            // En el aritmetico a la izquierda, si el signo cambia alguna vez.
            if tipo == 0 && izquierda && (antes ^ v) & s != 0 {
                self.sr |= V;
            }
            let _ = bits;
        }
        self.nz(v, tam);
        v
    }

    /// Suma (o resta) de dos cifras decimales por byte.
    fn decimal(&mut self, a: u32, b: u32, resta: bool) -> u32 {
        let x = (self.sr & X != 0) as i32;
        let (a, b) = (a as i32 & 0xFF, b as i32 & 0xFF);
        let mut r;
        let acarreo;
        if resta {
            let mut bajo = (a & 15) - (b & 15) - x;
            let mut alto = (a >> 4) - (b >> 4);
            if bajo < 0 {
                bajo += 10;
                alto -= 1;
            }
            acarreo = alto < 0;
            if acarreo {
                alto += 10;
            }
            r = (alto << 4) | bajo;
        } else {
            let mut bajo = (a & 15) + (b & 15) + x;
            let mut alto = (a >> 4) + (b >> 4);
            if bajo > 9 {
                bajo -= 10;
                alto += 1;
            }
            acarreo = alto > 9;
            if acarreo {
                alto -= 10;
            }
            r = (alto << 4) | bajo;
        }
        r &= 0xFF;
        self.marca(C, acarreo);
        self.marca(X, acarreo);
        if r != 0 {
            self.sr &= !Z;
        }
        r as u32
    }

    // ---- Las instrucciones ----

    /// Ejecuta una instruccion.
    pub fn paso<B: Bus68k>(&mut self, b: &mut B) {
        if self.parado {
            self.ciclos += 4;
            return;
        }
        let (aqui, antes) = (self.pc, self.rarezas);
        let op = self.palabra(b);
        self.hacer(b, op);
        if self.rarezas != antes && self.primera_rara.is_none() {
            self.primera_rara = Some((aqui, op));
            crate::warn!("m68k", "instruccion que no se sabe hacer: {op:04X} en {aqui:06X}");
        }
    }

    fn hacer<B: Bus68k>(&mut self, b: &mut B, op: u32) {
        let (modo, reg) = ((op >> 3) & 7, (op & 7) as usize);
        let arriba = ((op >> 9) & 7) as usize;
        match op >> 12 {
            0 => self.grupo0(b, op),
            1..=3 => {
                // MOVE y MOVEA.
                let tam = [0, 1, 4, 2][(op >> 12) as usize];
                let de = self.ea(b, modo, reg, tam);
                let v = self.valor(b, de, tam);
                let modo_destino = (op >> 6) & 7;
                let a = self.ea(b, modo_destino, arriba, tam);
                self.guardar(b, a, tam, v);
                if modo_destino != 1 {
                    self.logica(v, tam);
                }
            }
            4 => self.grupo4(b, op),
            5 => {
                if (op >> 6) & 3 == 3 {
                    let cond = (op >> 8) & 15;
                    if modo == 1 {
                        // DBcc: cuenta atras y salta mientras no llegue a -1.
                        let base = self.pc;
                        let salto = extender(self.palabra(b), 2);
                        if !self.cumple(cond) {
                            let cuenta = (self.d[reg] as u16).wrapping_sub(1);
                            self.d[reg] = (self.d[reg] & 0xFFFF_0000) | cuenta as u32;
                            if cuenta != 0xFFFF {
                                self.pc = base.wrapping_add(salto);
                            }
                        }
                        self.ciclos += 2;
                    } else {
                        let ea = self.ea(b, modo, reg, 1);
                        let v = if self.cumple(cond) { 0xFF } else { 0 };
                        self.guardar(b, ea, 1, v);
                    }
                } else {
                    // ADDQ y SUBQ: de 1 a 8.
                    let tam = 1 << ((op >> 6) & 3);
                    let n = if arriba == 0 { 8 } else { arriba as u32 };
                    let resta = op & 0x100 != 0;
                    if modo == 1 {
                        // A un registro de direcciones: entero y sin marcas.
                        self.a[reg] = if resta { self.a[reg].wrapping_sub(n) } else { self.a[reg].wrapping_add(n) };
                    } else {
                        let ea = self.ea(b, modo, reg, tam);
                        let v = self.valor(b, ea, tam);
                        let r = if resta { self.restar(v, n, 0, tam, false, true) } else { self.sumar(v, n, 0, tam, false) };
                        self.guardar(b, ea, tam, r);
                    }
                }
            }
            6 => {
                // Los saltos cortos: Bcc, BRA y BSR.
                let base = self.pc;
                let mut salto = extender(op & 0xFF, 1);
                if salto == 0 {
                    salto = extender(self.palabra(b), 2);
                }
                let cond = (op >> 8) & 15;
                if cond == 1 {
                    let vuelta = self.pc;
                    self.apilar(b, 4, vuelta);
                    self.pc = base.wrapping_add(salto);
                } else if self.cumple(cond) {
                    self.pc = base.wrapping_add(salto);
                }
                self.ciclos += 2;
            }
            7 => {
                let v = extender(op & 0xFF, 1);
                self.d[arriba] = v;
                self.logica(v, 4);
            }
            8 | 12 => {
                let y = op >> 12 == 12;
                match (op >> 6) & 7 {
                    3 | 7 => {
                        // Multiplicar (C) o dividir (8), sin y con signo.
                        let con_signo = op & 0x100 != 0;
                        let ea = self.ea(b, modo, reg, 2);
                        let v = self.valor(b, ea, 2);
                        if y {
                            let r = if con_signo { ((self.d[arriba] as i16 as i32) * (v as i16 as i32)) as u32 } else { (self.d[arriba] & 0xFFFF) * v };
                            self.d[arriba] = r;
                            self.logica(r, 4);
                            self.ciclos += 50;
                        } else if v == 0 {
                            self.excepcion(b, 5);
                        } else {
                            self.ciclos += 120;
                            let n = self.d[arriba];
                            let (cociente, resto, desborda) = if con_signo {
                                let (n, d) = (n as i32 as i64, v as i16 as i64);
                                let (c, r) = (n / d, n % d);
                                (c as u32, r as u32, c > 0x7FFF || c < -0x8000)
                            } else {
                                (n / v, n % v, n / v > 0xFFFF)
                            };
                            self.sr &= !C;
                            if desborda {
                                self.sr |= V;
                            } else {
                                self.d[arriba] = ((resto & 0xFFFF) << 16) | (cociente & 0xFFFF);
                                self.logica(cociente, 2);
                            }
                        }
                    }
                    k if op & 0x1F0 == 0x100 => {
                        // ABCD y SBCD: de registro a registro o por la memoria.
                        let _ = k;
                        let (de, a) = if modo == 1 { (self.ea(b, 4, reg, 1), self.ea(b, 4, arriba, 1)) } else { (Ea::D(reg), Ea::D(arriba)) };
                        let (x, z) = (self.valor(b, de, 1), self.valor(b, a, 1));
                        let r = self.decimal(z, x, !y);
                        self.guardar(b, a, 1, r);
                    }
                    k if y && op & 0x130 == 0x100 && k != 4 => {
                        // EXG: cambia dos registros.
                        match (op >> 3) & 0x1F {
                            0x08 => self.d.swap(arriba, reg),
                            0x09 => self.a.swap(arriba, reg),
                            _ => std::mem::swap(&mut self.d[arriba], &mut self.a[reg]),
                        }
                    }
                    k => {
                        let tam = 1 << (k & 3);
                        let ea = self.ea(b, modo, reg, tam);
                        let v = self.valor(b, ea, tam);
                        let r = if y { self.d[arriba] & v } else { self.d[arriba] | v };
                        self.logica(r, tam);
                        if k & 4 != 0 {
                            self.guardar(b, ea, tam, r);
                        } else {
                            self.guardar(b, Ea::D(arriba), tam, r);
                        }
                    }
                }
            }
            9 | 13 => {
                let suma = op >> 12 == 13;
                let k = (op >> 6) & 7;
                if k & 3 == 3 {
                    // A un registro de direcciones: entero y sin marcas.
                    let tam = if k == 3 { 2 } else { 4 };
                    let ea = self.ea(b, modo, reg, tam);
                    let v = extender(self.valor(b, ea, tam), tam);
                    self.a[arriba] = if suma { self.a[arriba].wrapping_add(v) } else { self.a[arriba].wrapping_sub(v) };
                } else if k & 4 != 0 && modo < 2 {
                    // ADDX y SUBX.
                    let tam = 1 << (k & 3);
                    let (de, a) = if modo == 1 { (self.ea(b, 4, reg, tam), self.ea(b, 4, arriba, tam)) } else { (Ea::D(reg), Ea::D(arriba)) };
                    let (x, z) = (self.valor(b, de, tam), self.valor(b, a, tam));
                    let lleva = (self.sr & X != 0) as u32;
                    let r = if suma { self.sumar(z, x, lleva, tam, true) } else { self.restar(z, x, lleva, tam, true, true) };
                    self.guardar(b, a, tam, r);
                } else {
                    let tam = 1 << (k & 3);
                    let ea = self.ea(b, modo, reg, tam);
                    let v = self.valor(b, ea, tam);
                    let registro = self.d[arriba] & mascara(tam);
                    if k & 4 != 0 {
                        let r = if suma { self.sumar(v, registro, 0, tam, false) } else { self.restar(v, registro, 0, tam, false, true) };
                        self.guardar(b, ea, tam, r);
                    } else {
                        let r = if suma { self.sumar(registro, v, 0, tam, false) } else { self.restar(registro, v, 0, tam, false, true) };
                        self.guardar(b, Ea::D(arriba), tam, r);
                    }
                }
            }
            11 => {
                let k = (op >> 6) & 7;
                if k & 3 == 3 {
                    let tam = if k == 3 { 2 } else { 4 };
                    let ea = self.ea(b, modo, reg, tam);
                    let v = extender(self.valor(b, ea, tam), tam);
                    self.restar(self.a[arriba], v, 0, 4, false, false);
                } else if k & 4 == 0 {
                    let tam = 1 << k;
                    let ea = self.ea(b, modo, reg, tam);
                    let v = self.valor(b, ea, tam);
                    self.restar(self.d[arriba], v, 0, tam, false, false);
                } else if modo == 1 {
                    // CMPM: compara dos zonas de memoria, avanzando.
                    let tam = 1 << (k & 3);
                    let de = self.ea(b, 3, reg, tam);
                    let x = self.valor(b, de, tam);
                    let a = self.ea(b, 3, arriba, tam);
                    let z = self.valor(b, a, tam);
                    self.restar(z, x, 0, tam, false, false);
                } else {
                    let tam = 1 << (k & 3);
                    let ea = self.ea(b, modo, reg, tam);
                    let r = self.valor(b, ea, tam) ^ self.d[arriba];
                    self.logica(r, tam);
                    self.guardar(b, ea, tam, r);
                }
            }
            14 => {
                let izquierda = op & 0x100 != 0;
                if (op >> 6) & 3 == 3 {
                    // En memoria: una palabra, de uno en uno.
                    let ea = self.ea(b, modo, reg, 2);
                    let v = self.valor(b, ea, 2);
                    let r = self.desplazar((op >> 9) & 3, izquierda, v, 1, 2);
                    self.guardar(b, ea, 2, r);
                } else {
                    let tam = 1 << ((op >> 6) & 3);
                    let cuanto = if op & 0x20 != 0 { self.d[arriba] & 63 } else if arriba == 0 { 8 } else { arriba as u32 };
                    let r = self.desplazar((op >> 3) & 3, izquierda, self.d[reg], cuanto, tam);
                    self.guardar(b, Ea::D(reg), tam, r);
                }
            }
            // Las lineas A y F no son instrucciones: van a su excepcion.
            10 => {
                self.pc = self.pc.wrapping_sub(2);
                self.excepcion(b, 10);
            }
            _ => {
                self.pc = self.pc.wrapping_sub(2);
                self.excepcion(b, 11);
            }
        }
    }

    /// Las de bits y las que llevan un numero escrito detras.
    fn grupo0<B: Bus68k>(&mut self, b: &mut B, op: u32) {
        let (modo, reg) = ((op >> 3) & 7, (op & 7) as usize);
        let arriba = ((op >> 9) & 7) as usize;
        if op & 0x100 != 0 || arriba == 4 {
            if op & 0x138 == 0x108 {
                // MOVEP: bytes alternos, para los chips de 8 bits.
                let largo = if op & 0x40 != 0 { 4 } else { 2 };
                let mut dir = self.a[reg].wrapping_add(extender(self.palabra(b), 2));
                if op & 0x80 != 0 {
                    for k in (0..largo).rev() {
                        self.escribir(b, dir, 1, self.d[arriba] >> (k * 8));
                        dir = dir.wrapping_add(2);
                    }
                } else {
                    let mut v = 0;
                    for _ in 0..largo {
                        v = (v << 8) | self.leer(b, dir, 1);
                        dir = dir.wrapping_add(2);
                    }
                    self.guardar(b, Ea::D(arriba), largo, v);
                }
                return;
            }
            // BTST, BCHG, BCLR y BSET, con el bit en un registro o escrito.
            let bit = if op & 0x100 != 0 { self.d[arriba] } else { self.palabra(b) };
            let tam = if modo == 0 { 4 } else { 1 };
            let ea = self.ea(b, modo, reg, tam);
            let v = self.valor(b, ea, tam);
            let m = 1u32 << (bit & (tam * 8 - 1));
            self.marca(Z, v & m == 0);
            match (op >> 6) & 3 {
                0 => {}
                1 => self.guardar(b, ea, tam, v ^ m),
                2 => self.guardar(b, ea, tam, v & !m),
                _ => self.guardar(b, ea, tam, v | m),
            }
            return;
        }
        let tam = 1 << ((op >> 6) & 3);
        if tam == 8 {
            self.rarezas += 1;
            return;
        }
        let n = if tam == 4 { self.larga(b) } else { self.palabra(b) & mascara(tam) };
        if modo == 7 && reg == 4 {
            // Al registro de estado (o solo a sus marcas).
            let ancho = if tam == 1 { 0x00FF } else { 0xFFFF };
            let nuevo = match arriba {
                0 => self.sr | n as u16,
                1 => self.sr & (n as u16 | !ancho),
                _ => self.sr ^ n as u16,
            };
            self.poner_sr(nuevo);
            return;
        }
        let ea = self.ea(b, modo, reg, tam);
        let v = self.valor(b, ea, tam);
        let r = match arriba {
            0 => v | n,
            1 => v & n,
            2 => self.restar(v, n, 0, tam, false, true),
            3 => self.sumar(v, n, 0, tam, false),
            5 => v ^ n,
            6 => {
                self.restar(v, n, 0, tam, false, false);
                return;
            }
            _ => {
                self.rarezas += 1;
                return;
            }
        };
        if matches!(arriba, 0 | 1 | 5) {
            self.logica(r, tam);
        }
        self.guardar(b, ea, tam, r);
    }

    /// Las sueltas: limpiar, negar, la pila, los saltos largos, las llamadas.
    fn grupo4<B: Bus68k>(&mut self, b: &mut B, op: u32) {
        let (modo, reg) = ((op >> 3) & 7, (op & 7) as usize);
        let arriba = ((op >> 9) & 7) as usize;
        let tam = 1u32 << ((op >> 6) & 3);
        if op & 0x100 != 0 {
            let ea = self.ea(b, modo, reg, if op & 0x40 != 0 { 4 } else { 2 });
            if op & 0x40 != 0 {
                // LEA: la direccion, no lo que hay en ella.
                if let Ea::Mem(dir) = ea {
                    self.a[arriba] = dir;
                }
            } else {
                // CHK: si el registro se sale de 0..limite, excepcion.
                let limite = self.valor(b, ea, 2) as i16;
                let v = self.d[arriba] as i16;
                if v < 0 || v > limite {
                    self.marca(N, v < 0);
                    self.excepcion(b, 6);
                }
            }
            return;
        }
        match arriba {
            0 if tam == 8 => {
                let ea = self.ea(b, modo, reg, 2);
                self.guardar(b, ea, 2, self.sr as u32);
            }
            0 | 2 | 3 if tam != 8 => {
                // NEGX, NEG y NOT.
                let ea = self.ea(b, modo, reg, tam);
                let v = self.valor(b, ea, tam);
                let r = match arriba {
                    0 => {
                        let lleva = (self.sr & X != 0) as u32;
                        self.restar(0, v, lleva, tam, true, true)
                    }
                    2 => self.restar(0, v, 0, tam, false, true),
                    _ => {
                        self.logica(!v, tam);
                        !v
                    }
                };
                self.guardar(b, ea, tam, r);
            }
            1 if tam != 8 => {
                let ea = self.ea(b, modo, reg, tam);
                self.guardar(b, ea, tam, 0);
                self.logica(0, tam);
            }
            2 | 3 => {
                // MOVE a las marcas o al registro de estado entero.
                let ea = self.ea(b, modo, reg, 2);
                let v = self.valor(b, ea, 2) as u16;
                self.poner_sr(if arriba == 2 { (self.sr & 0xFF00) | (v & 0xFF) } else { v });
            }
            4 => match (op >> 6) & 3 {
                0 => {
                    let ea = self.ea(b, modo, reg, 1);
                    let v = self.valor(b, ea, 1);
                    let r = self.decimal(0, v, true);
                    self.guardar(b, ea, 1, r);
                }
                1 if modo == 0 => {
                    let v = self.d[reg].rotate_left(16);
                    self.d[reg] = v;
                    self.logica(v, 4);
                }
                1 => {
                    // PEA: apila la direccion.
                    if let Ea::Mem(dir) = self.ea(b, modo, reg, 4) {
                        self.apilar(b, 4, dir);
                    }
                }
                k if modo == 0 => {
                    // EXT: alarga el signo.
                    let (de, a) = if k == 2 { (1, 2) } else { (2, 4) };
                    let v = extender(self.d[reg], de);
                    self.guardar(b, Ea::D(reg), a, v);
                    self.logica(v, a);
                }
                k => self.movem(b, op, if k == 2 { 2 } else { 4 }, false),
            },
            5 => {
                if tam == 8 {
                    // TAS: mira un byte y le pone el bit alto.
                    let ea = self.ea(b, modo, reg, 1);
                    let v = self.valor(b, ea, 1);
                    self.logica(v, 1);
                    self.guardar(b, ea, 1, v | 0x80);
                } else {
                    let ea = self.ea(b, modo, reg, tam);
                    let v = self.valor(b, ea, tam);
                    self.logica(v, tam);
                }
            }
            6 => self.movem(b, op, if op & 0x40 != 0 { 4 } else { 2 }, true),
            _ => match (op >> 6) & 3 {
                1 => match modo {
                    0 | 1 => self.excepcion(b, 32 + (op & 15)),
                    2 => {
                        // LINK: guarda el registro, lo apunta a la pila y
                        // deja sitio en ella.
                        let v = self.a[reg];
                        self.apilar(b, 4, v);
                        self.a[reg] = self.a[7];
                        self.a[7] = self.a[7].wrapping_add(extender(self.palabra(b), 2));
                    }
                    3 => {
                        self.a[7] = self.a[reg];
                        self.a[reg] = self.desapilar(b, 4);
                    }
                    4 => self.otra_pila = self.a[reg],
                    5 => self.a[reg] = self.otra_pila,
                    _ => match op & 15 {
                        0 | 1 => {}
                        2 => {
                            let v = self.palabra(b) as u16;
                            self.poner_sr(v);
                            self.parado = true;
                        }
                        3 => {
                            let sr = self.desapilar(b, 2) as u16;
                            self.pc = self.desapilar(b, 4);
                            self.poner_sr(sr);
                        }
                        5 => self.pc = self.desapilar(b, 4),
                        6 => {
                            if self.sr & V != 0 {
                                self.excepcion(b, 7);
                            }
                        }
                        7 => {
                            let marcas = self.desapilar(b, 2) as u16;
                            self.sr = (self.sr & 0xFF00) | (marcas & 0x1F);
                            self.pc = self.desapilar(b, 4);
                        }
                        _ => {
                            self.pc = self.pc.wrapping_sub(2);
                            self.excepcion(b, 4);
                        }
                    },
                },
                k @ (2 | 3) => {
                    // JSR y JMP.
                    if let Ea::Mem(dir) = self.ea(b, modo, reg, 4) {
                        if k == 2 {
                            let vuelta = self.pc;
                            self.apilar(b, 4, vuelta);
                        }
                        self.pc = dir;
                    }
                }
                _ => {
                    self.pc = self.pc.wrapping_sub(2);
                    self.excepcion(b, 4);
                }
            },
        }
    }

    /// MOVEM: varios registros de una vez, a la memoria o desde ella.
    fn movem<B: Bus68k>(&mut self, b: &mut B, op: u32, tam: u32, a_registros: bool) {
        let (modo, reg) = ((op >> 3) & 7, (op & 7) as usize);
        let lista = self.palabra(b);
        if !a_registros && modo == 4 {
            // Hacia abajo: la lista va al reves (el primer bit es A7).
            let mut dir = self.a[reg];
            for k in 0..16 {
                if lista & (1 << k) != 0 {
                    let n = 15 - k;
                    let v = if n < 8 { self.d[n] } else { self.a[n - 8] };
                    dir = dir.wrapping_sub(tam);
                    self.escribir(b, dir, tam, v);
                }
            }
            self.a[reg] = dir;
            return;
        }
        let mut dir = if modo == 3 {
            self.a[reg]
        } else {
            match self.ea(b, modo, reg, tam) {
                Ea::Mem(d) => d,
                _ => {
                    self.rarezas += 1;
                    return;
                }
            }
        };
        for n in 0..16 {
            if lista & (1 << n) != 0 {
                if a_registros {
                    // Las palabras entran con su signo alargado.
                    let v = extender(self.leer(b, dir, tam), tam);
                    if n < 8 {
                        self.d[n] = v;
                    } else {
                        self.a[n - 8] = v;
                    }
                } else {
                    let v = if n < 8 { self.d[n] } else { self.a[n - 8] };
                    self.escribir(b, dir, tam, v);
                }
                dir = dir.wrapping_add(tam);
            }
        }
        if modo == 3 {
            self.a[reg] = dir;
        }
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    pub struct Ram(pub Vec<u8>);
    impl Bus68k for Ram {
        fn leer8(&mut self, d: u32) -> u8 {
            self.0[d as usize % self.0.len()]
        }
        fn leer16(&mut self, d: u32) -> u16 {
            ((self.leer8(d) as u16) << 8) | self.leer8(d + 1) as u16
        }
        fn escribir8(&mut self, d: u32, v: u8) {
            let n = self.0.len();
            self.0[d as usize % n] = v;
        }
        fn escribir16(&mut self, d: u32, v: u16) {
            self.escribir8(d, (v >> 8) as u8);
            self.escribir8(d + 1, v as u8);
        }
    }

    /// Corre un programa puesto en 0x400, con la pila en 0x2000.
    fn correr(programa: &[u16], pasos: usize) -> (M68k, Ram) {
        let mut m = Ram(vec![0; 0x4000]);
        m.escribir16(2, 0x2000);
        m.escribir16(6, 0x0400);
        for (k, w) in programa.iter().enumerate() {
            m.escribir16(0x400 + k as u32 * 2, *w);
        }
        let mut c = M68k::nuevo();
        c.reiniciar(&mut m);
        for _ in 0..pasos {
            c.paso(&mut m);
        }
        (c, m)
    }

    #[test]
    fn mover_sumar_restar_y_sus_marcas() {
        let p = [
            0x7005, // moveq #5, d0
            0x72FD, // moveq #-3, d1
            0xD041, // add.w d1, d0            -> 2, con acarreo
            0x3400, // move.w d0, d2
            0x0642, 0x7FFF, // addi.w #$7FFF, d2 -> desborda
            0x40C3, // move sr, d3
            0x9081, // sub.l d1, d0            -> 0x00010002 - 0xFFFFFFFD (d0 era 0x00010002)
            0x4A01, // tst.b d1
            0x5B44, // subq.w #5, d4           -> 0xFFFB
            0x4884, // ext.w d4 (ya lo es)
            0x48C4, // ext.l d4                -> 0xFFFFFFFB
            0x4845, // swap d5
            0xB23C, 0x00FD, // cmp.b #$FD, d1  -> iguales
        ];
        let (c, _) = correr(&p, 13);
        // 5 + 0xFFFD en palabra = 2 con acarreo; d0 arriba no se toca.
        assert_eq!(c.d[2], 0x8001);
        assert_eq!(c.d[3] & 0x1F, (V | N) as u32);
        assert_eq!(c.d[0], 2u32.wrapping_sub(0xFFFF_FFFD));
        assert_eq!(c.d[4], 0xFFFF_FFFB);
        assert!(c.sr & Z != 0 && c.sr & C == 0);
    }

    #[test]
    fn memoria_modos_de_direccion_y_pila() {
        let p = [
            0x41F8, 0x1000, // lea $1000.w, a0
            0x30FC, 0x1234, // move.w #$1234, (a0)+
            0x10FC, 0x0056, // move.b #$56, (a0)+
            0x1160, 0x0010, // move.b -(a0), $10(a0)    (a0 baja de 0x1003 a 0x1002: lee 0x56)
            0x7002, // moveq #2, d0
            0x11BC, 0x0099, 0x0004, // move.b #$99, 4(a0, d0.w)   -> 0x1008
            0x48E7, 0xC080, // movem.l d0-d1/a0, -(sp)
            0x7000, // moveq #0, d0
            0x4CDF, 0x0103, // movem.l (sp)+, d0-d1/a0
            0x2F08, // move.l a0, -(sp)
            0x205F, // movea.l (sp)+, a0
            0x4E50, 0xFFF8, // link a0, #-8
            0x4E58, // unlk a0
            0x487A, 0x0004, // pea 4(pc)
            0x4E75, // rts (a lo recien apilado: la instruccion siguiente)
            0x7E07, // moveq #7, d7
        ];
        let (c, mut m) = correr(&p, 16);
        assert_eq!((m.leer16(0x1000), m.leer8(0x1002)), (0x1234, 0x56));
        assert_eq!((m.leer8(0x1012), m.leer8(0x1008)), (0x56, 0x99));
        assert_eq!((c.d[0], c.a[0], c.a[7], c.d[7]), (2, 0x1002, 0x2000, 7));
    }

    #[test]
    fn saltos_bucles_llamadas_y_desplazamientos() {
        let p = [
            0x7003, // moveq #3, d0
            0x7200, // moveq #0, d1
            0x5241, // bucle: addq.w #1, d1
            0x51C8, 0xFFFC, // dbra d0, bucle      -> cuatro vueltas
            0x6100, 0x0014, // bsr funcion (a 0x420)
            0xE349, // lsl.w #1, d1             -> 8... (d1 = 4 -> 8)
            0xE241, // asr.w #1, d1             -> 4
            0x74FF, // moveq #-1, d2
            0xE20A, // lsr.b #1, d2             -> 0x7F, acarreo
            0x6502, // bcs +2
            0x7C01, // moveq #1, d6 (se salta)
            0xE19B, // rol.l #8, d3
            0x60FE, // bra .
            0x0000,
            0x7655, // funcion (0x420): moveq #$55, d3
            0x4E75, // rts
        ];
        let (c, _) = correr(&p, 40);
        assert_eq!((c.d[1], c.d[2] & 0xFF, c.d[3], c.d[6]), (4, 0x7F, 0x5500, 0));
        assert_eq!(c.d[0] & 0xFFFF, 0xFFFF);
        assert_eq!(c.pc, 0x41C);
    }

    #[test]
    fn multiplicar_dividir_bits_y_logica() {
        let p = [
            0x303C, 0x00C8, // move.w #200, d0
            0xC0FC, 0x012C, // mulu #300, d0        -> 60000
            0x80FC, 0x0007, // divu #7, d0          -> 8571, resto 3
            0x72F9, // moveq #-7, d1
            0xC3FC, 0x0003, // muls #3, d1          -> -21
            0x83FC, 0xFFFC, // divs #-4, d1         -> 5, resto -1
            0x7400, // moveq #0, d2
            0x08C2, 0x0005, // bset #5, d2
            0x0802, 0x0005, // btst #5, d2          -> Z apagada
            0x56C3, // sne d3
            0x0A42, 0x00FF, // eori.w #$FF, d2      -> 0xDF
            0x4602, // not.b d2                    -> 0x20
            0x4402, // neg.b d2                    -> 0xE0
            0xC142, // exg d0, d2
        ];
        let (c, _) = correr(&p, 14);
        assert_eq!(c.d[2], (3 << 16) | 8571);
        assert_eq!(c.d[1], 0xFFFF_0005);
        assert_eq!((c.d[3] & 0xFF, c.d[0]), (0xFF, 0xE0));
    }

    #[test]
    fn las_interrupciones_entran_por_su_nivel_y_vuelven() {
        let mut m = Ram(vec![0; 0x4000]);
        m.escribir16(2, 0x2000);
        m.escribir16(6, 0x0400);
        // El vector de la interrupcion de nivel 2 (el 26) a 0x500.
        m.escribir16(26 * 4 + 2, 0x0500);
        for (k, w) in [0x46FC, 0x2000, 0x4E72, 0x2000, 0x5240, 0x60FA].iter().enumerate() {
            // move #$2000, sr ; otra: stop #$2000 ; addq.w #1, d0 ; bra otra
            m.escribir16(0x400 + k as u32 * 2, *w);
        }
        m.escribir16(0x500, 0x5241); // addq.w #1, d1
        m.escribir16(0x502, 0x4E73); // rte
        let mut c = M68k::nuevo();
        c.reiniciar(&mut m);
        // Con las interrupciones cerradas (nivel 7 al arrancar) no entra.
        assert!(!c.interrumpir(&mut m, 2));
        c.paso(&mut m);
        c.paso(&mut m);
        assert!(c.parado);
        assert!(c.interrumpir(&mut m, 2));
        assert_eq!((c.pc, (c.sr >> 8) & 7, c.parado), (0x500, 2, false));
        // Dentro, otra del mismo nivel no entra.
        assert!(!c.interrumpir(&mut m, 2));
        c.paso(&mut m);
        c.paso(&mut m);
        c.paso(&mut m);
        assert_eq!((c.d[1], c.d[0], c.a[7], (c.sr >> 8) & 7), (1, 1, 0x2000, 0));
    }
}
