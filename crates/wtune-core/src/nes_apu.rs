//! El sonido de la NES (el APU del 2A03 de Ricoh): dos canales de pulso, uno
//! de triangulo, uno de ruido y el de muestras (DMC).
//!
//! Sigue lo que tiene documentado NESdev: los divisores de cada canal, las
//! envolventes, el barrido de los pulsos, los contadores de duracion, el
//! contador lineal del triangulo, el secuenciador de cuadro (de 4 y de 5
//! pasos) y la mezcla, que no es lineal. Los tiempos son los de la consola
//! NTSC.
//!
//! Se avanza ciclo a ciclo de CPU. Para no hacer la mezcla (que lleva
//! divisiones) en cada ciclo, de cada muestra de salida se guarda cuanto ha
//! valido cada canal de media y se mezcla una vez.

use crate::HZ;

const DURACIONES: [u8; 32] =
    [10, 254, 20, 2, 40, 4, 80, 6, 160, 8, 60, 10, 14, 12, 26, 14, 12, 16, 24, 18, 48, 20, 96, 22, 192, 24, 72, 26, 16, 28, 32, 30];
const CICLOS: [[u8; 8]; 4] = [[0, 1, 0, 0, 0, 0, 0, 0], [0, 1, 1, 0, 0, 0, 0, 0], [0, 1, 1, 1, 1, 0, 0, 0], [1, 0, 0, 1, 1, 1, 1, 1]];
const PERIODOS_RUIDO: [u16; 16] = [4, 8, 16, 32, 64, 96, 128, 160, 202, 254, 380, 508, 762, 1016, 2034, 4068];
const PERIODOS_DMC: [u16; 16] = [428, 380, 340, 320, 286, 254, 226, 214, 190, 160, 142, 128, 106, 84, 72, 54];

#[derive(Clone, Default)]
struct Envolvente {
    arranca: bool,
    divisor: u8,
    nivel: u8,
    /// Los bits del registro: periodo o volumen fijo, si es fijo, si repite.
    periodo: u8,
    fijo: bool,
    repite: bool,
}

impl Envolvente {
    fn reloj(&mut self) {
        if self.arranca {
            self.arranca = false;
            self.nivel = 15;
            self.divisor = self.periodo;
        } else if self.divisor == 0 {
            self.divisor = self.periodo;
            if self.nivel > 0 {
                self.nivel -= 1;
            } else if self.repite {
                self.nivel = 15;
            }
        } else {
            self.divisor -= 1;
        }
    }
    fn volumen(&self) -> u8 {
        if self.fijo {
            self.periodo
        } else {
            self.nivel
        }
    }
    fn escribir(&mut self, v: u8) {
        self.periodo = v & 15;
        self.fijo = v & 0x10 != 0;
        self.repite = v & 0x20 != 0;
    }
}

#[derive(Clone, Default)]
struct Pulso {
    env: Envolvente,
    ciclo: u8,
    paso: u8,
    periodo: u16,
    cuenta: u16,
    duracion: u8,
    encendido: bool,
    // Barrido.
    barrido_on: bool,
    barrido_periodo: u8,
    barrido_niega: bool,
    barrido_desplaza: u8,
    barrido_divisor: u8,
    barrido_recarga: bool,
    /// El primer pulso resta en complemento a uno; el segundo, a dos.
    primero: bool,
}

impl Pulso {
    fn destino(&self) -> u16 {
        let cambio = self.periodo >> self.barrido_desplaza;
        if self.barrido_niega {
            self.periodo.wrapping_sub(cambio).wrapping_sub(self.primero as u16)
        } else {
            self.periodo + cambio
        }
    }
    fn callado(&self) -> bool {
        self.periodo < 8 || (!self.barrido_niega && self.destino() > 0x7FF)
    }
    fn reloj_barrido(&mut self) {
        if self.barrido_divisor == 0 && self.barrido_on && self.barrido_desplaza > 0 && !self.callado() {
            self.periodo = self.destino() & 0x7FF;
        }
        if self.barrido_divisor == 0 || self.barrido_recarga {
            self.barrido_divisor = self.barrido_periodo;
            self.barrido_recarga = false;
        } else {
            self.barrido_divisor -= 1;
        }
    }
    fn reloj_duracion(&mut self) {
        if !self.env.repite && self.duracion > 0 {
            self.duracion -= 1;
        }
    }
    /// Cada dos ciclos de CPU.
    fn reloj(&mut self) {
        if self.cuenta == 0 {
            self.cuenta = self.periodo;
            self.paso = (self.paso + 1) & 7;
        } else {
            self.cuenta -= 1;
        }
    }
    fn salida(&self) -> u8 {
        if self.duracion == 0 || self.callado() || CICLOS[self.ciclo as usize][self.paso as usize] == 0 {
            0
        } else {
            self.env.volumen()
        }
    }
}

#[derive(Clone, Default)]
struct Triangulo {
    periodo: u16,
    cuenta: u16,
    paso: u8,
    duracion: u8,
    lineal: u8,
    lineal_recarga_valor: u8,
    lineal_recarga: bool,
    control: bool,
    encendido: bool,
}

impl Triangulo {
    fn reloj(&mut self) {
        if self.cuenta == 0 {
            self.cuenta = self.periodo;
            // Con un periodo de 0 o 1 daria un tono que no se oye y un
            // chasquido: el chip de verdad se queda en un nivel medio.
            if self.duracion > 0 && self.lineal > 0 && self.periodo >= 2 {
                self.paso = (self.paso + 1) & 31;
            }
        } else {
            self.cuenta -= 1;
        }
    }
    fn reloj_lineal(&mut self) {
        if self.lineal_recarga {
            self.lineal = self.lineal_recarga_valor;
        } else if self.lineal > 0 {
            self.lineal -= 1;
        }
        if !self.control {
            self.lineal_recarga = false;
        }
    }
    fn salida(&self) -> u8 {
        if self.paso < 16 {
            15 - self.paso
        } else {
            self.paso - 16
        }
    }
}

#[derive(Clone)]
struct Ruido {
    env: Envolvente,
    corto: bool,
    periodo: u16,
    cuenta: u16,
    lfsr: u16,
    duracion: u8,
    encendido: bool,
}

impl Ruido {
    fn reloj(&mut self) {
        if self.cuenta == 0 {
            self.cuenta = self.periodo;
            let otro = if self.corto { self.lfsr >> 6 } else { self.lfsr >> 1 };
            let entra = (self.lfsr ^ otro) & 1;
            self.lfsr = (self.lfsr >> 1) | (entra << 14);
        } else {
            self.cuenta -= 1;
        }
    }
    fn salida(&self) -> u8 {
        if self.duracion == 0 || self.lfsr & 1 != 0 {
            0
        } else {
            self.env.volumen()
        }
    }
}

#[derive(Clone, Default)]
struct Dmc {
    repite: bool,
    periodo: u16,
    cuenta: u16,
    nivel: u8,
    dir_inicio: u16,
    largo_inicio: u16,
    dir: u16,
    quedan: u16,
    guardado: Option<u8>,
    desplaza: u8,
    bits: u8,
    callado: bool,
}

impl Dmc {
    fn arrancar(&mut self) {
        self.dir = self.dir_inicio;
        self.quedan = self.largo_inicio;
    }
    fn reloj(&mut self, leer: &mut dyn FnMut(u16) -> u8) {
        // El lector trae el byte siguiente en cuanto hay hueco.
        if self.guardado.is_none() && self.quedan > 0 {
            self.guardado = Some(leer(self.dir));
            self.dir = if self.dir == 0xFFFF { 0x8000 } else { self.dir + 1 };
            self.quedan -= 1;
            if self.quedan == 0 && self.repite {
                self.arrancar();
            }
        }
        if self.cuenta > 0 {
            self.cuenta -= 1;
            return;
        }
        self.cuenta = self.periodo.saturating_sub(1);
        if !self.callado {
            if self.desplaza & 1 != 0 {
                if self.nivel <= 125 {
                    self.nivel += 2;
                }
            } else if self.nivel >= 2 {
                self.nivel -= 2;
            }
        }
        self.desplaza >>= 1;
        if self.bits > 0 {
            self.bits -= 1;
        }
        if self.bits == 0 {
            self.bits = 8;
            match self.guardado.take() {
                Some(b) => {
                    self.desplaza = b;
                    self.callado = false;
                }
                None => self.callado = true,
            }
        }
    }
}

#[derive(Clone)]
pub struct NesApu {
    p: [Pulso; 2],
    t: Triangulo,
    r: Ruido,
    d: Dmc,
    /// Ciclos de CPU dentro del secuenciador de cuadro.
    cuadro: u32,
    cinco_pasos: bool,
    impar: bool,
    /// Ciclos de CPU por muestra de salida, y por donde va la cuenta.
    por_muestra: f64,
    fase: f64,
    /// Lo que ha valido cada canal en la muestra en curso, sumado.
    suma: [u32; 4],
    cuantos: u32,
}

impl NesApu {
    /// `reloj` es el de la CPU: 1789773 Hz en una NES NTSC.
    pub fn nuevo(reloj: u32) -> NesApu {
        let mut a = NesApu {
            p: [Pulso::default(), Pulso::default()],
            t: Triangulo::default(),
            r: Ruido { env: Envolvente::default(), corto: false, periodo: PERIODOS_RUIDO[0], cuenta: 0, lfsr: 1, duracion: 0, encendido: false },
            d: Dmc { periodo: PERIODOS_DMC[0], bits: 8, callado: true, ..Default::default() },
            cuadro: 0,
            cinco_pasos: false,
            impar: false,
            por_muestra: reloj as f64 / HZ as f64,
            fase: 0.0,
            suma: [0; 4],
            cuantos: 0,
        };
        a.p[0].primero = true;
        a
    }

    fn cuarto(&mut self) {
        self.p[0].env.reloj();
        self.p[1].env.reloj();
        self.r.env.reloj();
        self.t.reloj_lineal();
    }

    fn medio(&mut self) {
        for p in self.p.iter_mut() {
            p.reloj_duracion();
            p.reloj_barrido();
        }
        if !self.t.control && self.t.duracion > 0 {
            self.t.duracion -= 1;
        }
        if !self.r.env.repite && self.r.duracion > 0 {
            self.r.duracion -= 1;
        }
    }

    /// Escribe un registro: `dir` de 0x4000 a 0x4017.
    pub fn escribir(&mut self, dir: u16, v: u8) {
        match dir {
            0x4000 | 0x4004 => {
                let p = &mut self.p[(dir >> 2 & 1) as usize];
                p.ciclo = v >> 6;
                p.env.escribir(v);
            }
            0x4001 | 0x4005 => {
                let p = &mut self.p[(dir >> 2 & 1) as usize];
                p.barrido_on = v & 0x80 != 0;
                p.barrido_periodo = (v >> 4) & 7;
                p.barrido_niega = v & 8 != 0;
                p.barrido_desplaza = v & 7;
                p.barrido_recarga = true;
            }
            0x4002 | 0x4006 => {
                let p = &mut self.p[(dir >> 2 & 1) as usize];
                p.periodo = (p.periodo & 0x700) | v as u16;
            }
            0x4003 | 0x4007 => {
                let p = &mut self.p[(dir >> 2 & 1) as usize];
                p.periodo = (p.periodo & 0xFF) | ((v as u16 & 7) << 8);
                if p.encendido {
                    p.duracion = DURACIONES[(v >> 3) as usize];
                }
                p.paso = 0;
                p.env.arranca = true;
            }
            0x4008 => {
                self.t.control = v & 0x80 != 0;
                self.t.lineal_recarga_valor = v & 0x7F;
            }
            0x400A => self.t.periodo = (self.t.periodo & 0x700) | v as u16,
            0x400B => {
                self.t.periodo = (self.t.periodo & 0xFF) | ((v as u16 & 7) << 8);
                if self.t.encendido {
                    self.t.duracion = DURACIONES[(v >> 3) as usize];
                }
                self.t.lineal_recarga = true;
            }
            0x400C => self.r.env.escribir(v),
            0x400E => {
                self.r.corto = v & 0x80 != 0;
                self.r.periodo = PERIODOS_RUIDO[(v & 15) as usize];
            }
            0x400F => {
                if self.r.encendido {
                    self.r.duracion = DURACIONES[(v >> 3) as usize];
                }
                self.r.env.arranca = true;
            }
            0x4010 => {
                self.d.repite = v & 0x40 != 0;
                self.d.periodo = PERIODOS_DMC[(v & 15) as usize];
            }
            0x4011 => self.d.nivel = v & 0x7F,
            0x4012 => self.d.dir_inicio = 0xC000 | (v as u16) << 6,
            0x4013 => self.d.largo_inicio = (v as u16) << 4 | 1,
            0x4015 => {
                for (i, p) in self.p.iter_mut().enumerate() {
                    p.encendido = v & (1 << i) != 0;
                    if !p.encendido {
                        p.duracion = 0;
                    }
                }
                self.t.encendido = v & 4 != 0;
                if !self.t.encendido {
                    self.t.duracion = 0;
                }
                self.r.encendido = v & 8 != 0;
                if !self.r.encendido {
                    self.r.duracion = 0;
                }
                if v & 0x10 == 0 {
                    self.d.quedan = 0;
                } else if self.d.quedan == 0 {
                    self.d.arrancar();
                }
            }
            0x4017 => {
                self.cinco_pasos = v & 0x80 != 0;
                self.cuadro = 0;
                if self.cinco_pasos {
                    self.cuarto();
                    self.medio();
                }
            }
            _ => {}
        }
    }

    /// Lo que se lee de 0x4015: que canales siguen sonando.
    pub fn estado(&self) -> u8 {
        (self.p[0].duracion > 0) as u8
            | ((self.p[1].duracion > 0) as u8) << 1
            | ((self.t.duracion > 0) as u8) << 2
            | ((self.r.duracion > 0) as u8) << 3
            | ((self.d.quedan > 0) as u8) << 4
    }

    #[inline]
    fn ciclo(&mut self, leer: &mut dyn FnMut(u16) -> u8) {
        self.impar = !self.impar;
        if self.impar {
            self.p[0].reloj();
            self.p[1].reloj();
        }
        self.t.reloj();
        self.r.reloj();
        self.d.reloj(leer);
        self.cuadro += 1;
        match self.cuadro {
            7457 | 22371 => self.cuarto(),
            14913 => {
                self.cuarto();
                self.medio();
            }
            29829 if !self.cinco_pasos => {
                self.cuarto();
                self.medio();
                self.cuadro = 0;
            }
            37281 if self.cinco_pasos => {
                self.cuarto();
                self.medio();
                self.cuadro = 0;
            }
            _ => {}
        }
        self.suma[0] += (self.p[0].salida() + self.p[1].salida()) as u32;
        self.suma[1] += self.t.salida() as u32;
        self.suma[2] += self.r.salida() as u32;
        self.suma[3] += self.d.nivel as u32;
        self.cuantos += 1;
    }

    /// La muestra siguiente, de 0 a 1. `leer` es la memoria de la que el
    /// canal de muestras saca sus datos.
    pub fn muestra(&mut self, leer: &mut dyn FnMut(u16) -> u8) -> f64 {
        self.fase += self.por_muestra;
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            self.ciclo(leer);
        }
        let n = self.cuantos.max(1) as f64;
        let [pulsos, tri, ruido, dmc] = self.suma.map(|s| s as f64 / n);
        self.suma = [0; 4];
        self.cuantos = 0;
        // La mezcla de NESdev.
        let a = if pulsos > 0.0 { 95.88 / (8128.0 / pulsos + 100.0) } else { 0.0 };
        let tnd = tri / 8227.0 + ruido / 12241.0 + dmc / 22638.0;
        let b = if tnd > 0.0 { 159.79 / (1.0 / tnd + 100.0) } else { 0.0 };
        a + b
    }
}

/// Los chips de sonido que llevaban algunos cartuchos, y que un NSF puede
/// pedir: VRC6 de Konami (dos pulsos y un diente de sierra), MMC5 de
/// Nintendo (dos pulsos mas, como los de la consola pero sin barrido, y un
/// canal de muestras directas) y Sunsoft 5B (un YM2149).
///
/// VRC6: de 0x9000 a 0x9002 y de 0xA000 a 0xA002 los pulsos (volumen y
/// ciclo de 1 a 8 dieciseisavos, o nivel fijo; periodo de 12 bits; f = reloj
/// / (16 x (t + 1))), y de 0xB000 a 0xB002 la sierra (un acumulador que suma
/// su tasa seis veces por ciclo y saca sus cinco bits altos; f = reloj /
/// (14 x (t + 1))).
#[derive(Clone)]
pub struct Extras {
    pub vrc6: bool,
    pub mmc5: bool,
    pub s5b: bool,
    // VRC6.
    v_reg: [[u8; 3]; 3],
    v_cuenta: [u16; 3],
    v_paso: [u8; 3],
    v_acumulado: u8,
    // MMC5.
    m: [Pulso; 2],
    m_pcm: u8,
    m_cuadro: u32,
    // Sunsoft 5B.
    ay: crate::ay::Ay,
    ay_elegido: u8,
    ay_divisor: u8,
    ay_nivel: f64,
    impar: bool,
    por_muestra: f64,
    fase: f64,
    suma: f64,
    cuantos: u32,
}

impl Extras {
    /// `chips` son los bits del byte de chips de la cabecera del NSF.
    pub fn nuevo(reloj: u32, chips: u8) -> Extras {
        Extras {
            vrc6: chips & 1 != 0,
            mmc5: chips & 8 != 0,
            s5b: chips & 32 != 0,
            v_reg: [[0; 3]; 3],
            v_cuenta: [0; 3],
            v_paso: [0; 3],
            v_acumulado: 0,
            m: [Pulso::default(), Pulso::default()],
            m_pcm: 0,
            m_cuadro: 0,
            ay: crate::ay::Ay::nuevo(),
            ay_elegido: 0,
            ay_divisor: 0,
            ay_nivel: 0.0,
            impar: false,
            por_muestra: reloj as f64 / HZ as f64,
            fase: 0.0,
            suma: 0.0,
            cuantos: 0,
        }
    }

    pub fn hay(&self) -> bool {
        self.vrc6 || self.mmc5 || self.s5b
    }

    pub fn escribir(&mut self, dir: u16, v: u8) {
        match dir {
            0x9000..=0x9002 | 0xA000..=0xA002 | 0xB000..=0xB002 if self.vrc6 => {
                self.v_reg[((dir >> 12) - 9) as usize][(dir & 3) as usize] = v;
            }
            0x5000 | 0x5004 if self.mmc5 => {
                let p = &mut self.m[(dir >> 2 & 1) as usize];
                p.ciclo = v >> 6;
                p.env.escribir(v);
            }
            0x5002 | 0x5006 if self.mmc5 => {
                let p = &mut self.m[(dir >> 2 & 1) as usize];
                p.periodo = (p.periodo & 0x700) | v as u16;
            }
            0x5003 | 0x5007 if self.mmc5 => {
                let p = &mut self.m[(dir >> 2 & 1) as usize];
                p.periodo = (p.periodo & 0xFF) | ((v as u16 & 7) << 8);
                if p.encendido {
                    p.duracion = DURACIONES[(v >> 3) as usize];
                }
                p.paso = 0;
                p.env.arranca = true;
            }
            0x5011 if self.mmc5 => self.m_pcm = v,
            0x5015 if self.mmc5 => {
                for (i, p) in self.m.iter_mut().enumerate() {
                    p.encendido = v & (1 << i) != 0;
                    if !p.encendido {
                        p.duracion = 0;
                    }
                }
            }
            0xC000..=0xDFFF if self.s5b => self.ay_elegido = v & 15,
            0xE000..=0xFFFF if self.s5b => self.ay.escribir(self.ay_elegido, v),
            _ => {}
        }
    }

    #[inline]
    fn ciclo(&mut self) -> f64 {
        let mut nivel = 0.0;
        if self.vrc6 {
            let mut suma = 0u32;
            for c in 0..3 {
                let r = self.v_reg[c];
                let encendido = r[2] & 0x80 != 0;
                let periodo = r[1] as u16 | ((r[2] as u16 & 0x0F) << 8);
                if !encendido {
                    // Apagado, el canal se queda en su principio.
                    self.v_paso[c] = 0;
                    if c == 2 {
                        self.v_acumulado = 0;
                    }
                    continue;
                }
                if self.v_cuenta[c] == 0 {
                    self.v_cuenta[c] = periodo;
                    if c < 2 {
                        self.v_paso[c] = (self.v_paso[c] + 1) & 15;
                    } else {
                        self.v_paso[2] += 1;
                        if self.v_paso[2] >= 14 {
                            self.v_paso[2] = 0;
                            self.v_acumulado = 0;
                        } else if self.v_paso[2] & 1 == 0 {
                            self.v_acumulado = self.v_acumulado.wrapping_add(r[0] & 0x3F);
                        }
                    }
                } else {
                    self.v_cuenta[c] -= 1;
                }
                if c < 2 {
                    let ciclo = (r[0] >> 4) & 7;
                    if r[0] & 0x80 != 0 || self.v_paso[c] <= ciclo {
                        suma += (r[0] & 15) as u32;
                    }
                } else {
                    suma += (self.v_acumulado >> 3) as u32;
                }
            }
            // Un pulso del VRC6 a tope suena como uno de la consola.
            nivel += suma as f64 * 0.0098;
        }
        if self.mmc5 {
            self.impar = !self.impar;
            if self.impar {
                self.m[0].reloj();
                self.m[1].reloj();
            }
            // Sus envolventes y duraciones van a 240 Hz, todas a la vez.
            self.m_cuadro += 1;
            if self.m_cuadro >= 7457 {
                self.m_cuadro = 0;
                for p in self.m.iter_mut() {
                    p.env.reloj();
                    p.reloj_duracion();
                }
            }
            let pulso = |p: &Pulso| if p.duracion == 0 || p.periodo < 8 || CICLOS[p.ciclo as usize][p.paso as usize] == 0 { 0 } else { p.env.volumen() };
            nivel += (pulso(&self.m[0]) + pulso(&self.m[1])) as f64 * 0.0098 + self.m_pcm as f64 * 0.002;
        }
        if self.s5b {
            // El YM2149 del cartucho va a la mitad del reloj de la CPU: un
            // paso suyo (reloj / 8) cada 16 ciclos.
            self.ay_divisor += 1;
            if self.ay_divisor >= 16 {
                self.ay_divisor = 0;
                let [a, b, c] = self.ay.paso();
                self.ay_nivel = (a + b + c) * 0.1;
            }
            nivel += self.ay_nivel;
        }
        nivel
    }

    /// La muestra siguiente de todos los chips de cartucho juntos.
    pub fn muestra(&mut self) -> f64 {
        self.fase += self.por_muestra;
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            self.suma += self.ciclo();
            self.cuantos += 1;
        }
        let m = self.suma / self.cuantos.max(1) as f64;
        self.suma = 0.0;
        self.cuantos = 0;
        m
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn subidas(a: &mut NesApu, muestras: usize) -> (usize, f64) {
        let mut sin_memoria = |_d: u16| 0u8;
        let v: Vec<f64> = (0..muestras).map(|_| a.muestra(&mut sin_memoria)).collect();
        let media = v.iter().sum::<f64>() / v.len() as f64;
        (v.windows(2).filter(|w| w[0] < media && w[1] >= media).count(), v.iter().cloned().fold(0.0, f64::max))
    }

    #[test]
    fn pulso_triangulo_y_duracion() {
        // Pulso 1 a 440 Hz: f = reloj / (16 x (t + 1)), t = 253.
        let mut a = NesApu::nuevo(1_789_773);
        a.escribir(0x4015, 0x0F);
        a.escribir(0x4000, 0xBF); // ciclo del 50 %, volumen fijo 15, sin duracion
        a.escribir(0x4002, 253);
        a.escribir(0x4003, 0);
        let (n, maximo) = subidas(&mut a, 44100);
        assert!((n as i32 - 440).abs() <= 2, "{n} Hz");
        // El pulso a tope (0,149) mas el triangulo, que en reposo esta arriba.
        assert!(maximo > 0.35 && maximo < 0.45, "{maximo}");
        assert_eq!(a.estado() & 1, 1);
        // Con duracion (indice 3 = 2 cuadros de 120 Hz... medio cuadro) se
        // calla sola enseguida.
        a.escribir(0x4000, 0x9F);
        a.escribir(0x4003, 3 << 3);
        subidas(&mut a, 4410);
        assert_eq!(a.estado() & 1, 0);
        // Triangulo: f = reloj / (32 x (t + 1)), t = 126 -> 440,4 Hz.
        let mut a = NesApu::nuevo(1_789_773);
        a.escribir(0x4015, 0x04);
        a.escribir(0x4008, 0xFF);
        a.escribir(0x400A, 126);
        a.escribir(0x400B, 0);
        subidas(&mut a, 2000);
        let (n, _) = subidas(&mut a, 44100);
        assert!((n as i32 - 440).abs() <= 2, "{n} Hz");
        // Apagar el canal en 0x4015 lo calla.
        a.escribir(0x4015, 0);
        assert_eq!(a.estado(), 0);
    }

    #[test]
    fn el_canal_de_muestras_lee_de_memoria() {
        let mut a = NesApu::nuevo(1_789_773);
        a.escribir(0x4010, 0x0F);
        a.escribir(0x4012, 0);
        a.escribir(0x4013, 1); // 17 bytes
        a.escribir(0x4015, 0x10);
        let mut leidas = Vec::new();
        let mut memoria = |d: u16| {
            leidas.push(d);
            0xFF
        };
        for _ in 0..2000 {
            a.muestra(&mut memoria);
        }
        // Todo unos: el nivel sube de dos en dos hasta el tope.
        assert_eq!(leidas.len(), 17);
        assert_eq!(leidas[0], 0xC000);
        assert_eq!(a.d.nivel, 126);
        assert_eq!(a.estado() & 0x10, 0);
    }

    fn hz(e: &mut Extras, muestras: usize) -> (usize, f64) {
        let v: Vec<f64> = (0..muestras).map(|_| e.muestra()).collect();
        let media = v.iter().sum::<f64>() / v.len() as f64;
        (v.windows(2).filter(|w| w[0] < media && w[1] >= media).count(), v.iter().cloned().fold(0.0, f64::max))
    }

    #[test]
    fn los_chips_de_cartucho() {
        // VRC6, pulso 1: t = 253 -> 1789773 / (16 x 254) = 440,4 Hz.
        let mut e = Extras::nuevo(1_789_773, 1);
        e.escribir(0x9000, 0x7F);
        e.escribir(0x9001, 253);
        e.escribir(0x9002, 0x80);
        let (n, tope) = hz(&mut e, 44100);
        assert!((n as i32 - 440).abs() <= 2, "{n} Hz");
        assert!((tope - 0.147).abs() < 0.01, "{tope}");
        // La sierra: t = 289 -> 1789773 / (14 x 290) = 440,8 Hz; con tasa 8
        // llega a 6 x 8 = 48 -> 6 de 31.
        let mut e = Extras::nuevo(1_789_773, 1);
        e.escribir(0xB000, 8);
        e.escribir(0xB001, (289 & 0xFF) as u8);
        e.escribir(0xB002, 0x80 | (289 >> 8) as u8);
        let (n, tope) = hz(&mut e, 44100);
        assert!((n as i32 - 441).abs() <= 2, "{n} Hz");
        assert!((tope - 6.0 * 0.0098).abs() < 0.005, "{tope}");
        // Sin el chip, sus registros no hacen nada.
        let mut e = Extras::nuevo(1_789_773, 0);
        e.escribir(0x9000, 0x7F);
        e.escribir(0x9002, 0x80);
        assert!(!e.hay());
        assert_eq!(hz(&mut e, 1000).1, 0.0);
        // MMC5: su pulso 1 como el de la consola, t = 253 -> 440 Hz.
        let mut e = Extras::nuevo(1_789_773, 8);
        e.escribir(0x5015, 1);
        e.escribir(0x5000, 0xBF);
        e.escribir(0x5002, 253);
        e.escribir(0x5003, 0);
        let (n, _) = hz(&mut e, 44100);
        assert!((n as i32 - 440).abs() <= 2, "{n} Hz");
        // Sunsoft 5B: periodo 127 con el reloj a la mitad -> 894886 /
        // (16 x 127) = 440,4 Hz.
        let mut e = Extras::nuevo(1_789_773, 32);
        for (r, v) in [(0u8, 127u8), (1, 0), (7, 0xFE), (8, 15)] {
            e.escribir(0xC000, r);
            e.escribir(0xE000, v);
        }
        let (n, _) = hz(&mut e, 44100);
        assert!((n as i32 - 440).abs() <= 2, "{n} Hz");
    }
}
