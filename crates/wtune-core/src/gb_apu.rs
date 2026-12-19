//! El sonido de la Game Boy: dos canales de onda cuadrada (el primero con
//! barrido), uno de onda dibujada (32 muestras de 4 bits) y uno de ruido.
//!
//! Sigue lo documentado en Pan Docs: los divisores de frecuencia, el
//! secuenciador de 512 Hz que mueve las duraciones (256 Hz), el barrido
//! (128 Hz) y las envolventes (64 Hz), lo que hace el disparo de cada canal,
//! el reparto a izquierda y derecha (NR51) y el volumen general (NR50).
//!
//! Se avanza en pasos de dos ciclos de reloj (2^21 Hz con el reloj de
//! 4194304 Hz), que es la unidad mas pequena en la que cambia el canal de
//! onda.

use crate::HZ;

const CICLOS: [u8; 4] = [0b0000_0001, 0b1000_0001, 0b1000_0111, 0b0111_1110];

#[derive(Clone, Default)]
struct Envolvente {
    inicial: u8,
    sube: bool,
    periodo: u8,
    cuenta: u8,
    volumen: u8,
}

impl Envolvente {
    fn escribir(&mut self, v: u8) {
        self.inicial = v >> 4;
        self.sube = v & 8 != 0;
        self.periodo = v & 7;
    }
    fn disparo(&mut self) {
        self.volumen = self.inicial;
        self.cuenta = self.periodo;
    }
    fn reloj(&mut self) {
        if self.periodo == 0 {
            return;
        }
        if self.cuenta > 0 {
            self.cuenta -= 1;
        }
        if self.cuenta == 0 {
            self.cuenta = self.periodo;
            if self.sube && self.volumen < 15 {
                self.volumen += 1;
            } else if !self.sube && self.volumen > 0 {
                self.volumen -= 1;
            }
        }
    }
    /// El conversor del canal esta encendido si los cinco bits altos de su
    /// registro no son todos cero.
    fn dac(&self) -> bool {
        self.inicial != 0 || self.sube
    }
}

#[derive(Clone, Default)]
struct Cuadrada {
    env: Envolvente,
    activo: bool,
    ciclo: u8,
    paso: u8,
    frecuencia: u16,
    cuenta: u32,
    duracion: u16,
    con_duracion: bool,
    // Barrido (solo el primer canal).
    barrido_periodo: u8,
    barrido_baja: bool,
    barrido_desplaza: u8,
    barrido_cuenta: u8,
    barrido_on: bool,
    sombra: u16,
}

impl Cuadrada {
    fn periodo(&self) -> u32 {
        (2048 - self.frecuencia as u32) * 2
    }
    fn reloj(&mut self) {
        if self.cuenta > 1 {
            self.cuenta -= 1;
        } else {
            self.cuenta = self.periodo();
            self.paso = (self.paso + 1) & 7;
        }
    }
    fn salida(&self) -> u8 {
        if self.activo && CICLOS[self.ciclo as usize] & (1 << self.paso) != 0 {
            self.env.volumen
        } else {
            0
        }
    }
    fn barrido_calcula(&mut self) -> u16 {
        let cambio = self.sombra >> self.barrido_desplaza;
        let nueva = if self.barrido_baja { self.sombra.wrapping_sub(cambio) } else { self.sombra + cambio };
        if nueva > 2047 {
            self.activo = false;
        }
        nueva
    }
    fn reloj_barrido(&mut self) {
        if self.barrido_cuenta > 0 {
            self.barrido_cuenta -= 1;
        }
        if self.barrido_cuenta == 0 {
            self.barrido_cuenta = if self.barrido_periodo == 0 { 8 } else { self.barrido_periodo };
            if self.barrido_on && self.barrido_periodo != 0 {
                let nueva = self.barrido_calcula();
                if nueva <= 2047 && self.barrido_desplaza != 0 {
                    self.frecuencia = nueva;
                    self.sombra = nueva;
                    self.barrido_calcula();
                }
            }
        }
    }
    fn disparo(&mut self, con_barrido: bool) {
        self.activo = self.env.dac();
        if self.duracion == 0 {
            self.duracion = 64;
        }
        self.cuenta = self.periodo();
        self.env.disparo();
        if con_barrido {
            self.sombra = self.frecuencia;
            self.barrido_cuenta = if self.barrido_periodo == 0 { 8 } else { self.barrido_periodo };
            self.barrido_on = self.barrido_periodo != 0 || self.barrido_desplaza != 0;
            if self.barrido_desplaza != 0 {
                self.barrido_calcula();
            }
        }
    }
}

#[derive(Clone, Default)]
struct Onda {
    dac: bool,
    activo: bool,
    volumen: u8,
    frecuencia: u16,
    cuenta: u32,
    pos: u8,
    duracion: u16,
    con_duracion: bool,
    tabla: [u8; 16],
}

impl Onda {
    fn reloj(&mut self) {
        if self.cuenta > 1 {
            self.cuenta -= 1;
        } else {
            self.cuenta = 2048 - self.frecuencia as u32;
            self.pos = (self.pos + 1) & 31;
        }
    }
    fn salida(&self) -> u8 {
        if !self.activo || self.volumen == 0 {
            return 0;
        }
        let b = self.tabla[(self.pos >> 1) as usize];
        let m = if self.pos & 1 == 0 { b >> 4 } else { b & 15 };
        m >> (self.volumen - 1)
    }
}

#[derive(Clone, Default)]
struct Ruido {
    env: Envolvente,
    activo: bool,
    desplaza: u8,
    corto: bool,
    divisor: u8,
    cuenta: u32,
    lfsr: u16,
    duracion: u16,
    con_duracion: bool,
}

impl Ruido {
    fn periodo(&self) -> u32 {
        // En ciclos de reloj: 8 o 16 x divisor, por dos elevado al
        // desplazamiento. Aqui, la mitad.
        let base = if self.divisor == 0 { 4 } else { 8 * self.divisor as u32 };
        base << self.desplaza
    }
    fn reloj(&mut self) {
        if self.cuenta > 1 {
            self.cuenta -= 1;
        } else {
            self.cuenta = self.periodo();
            // Con un desplazamiento de 14 o 15 el registro no recibe reloj.
            if self.desplaza < 14 {
                let entra = (self.lfsr ^ (self.lfsr >> 1)) & 1;
                self.lfsr = (self.lfsr >> 1) | (entra << 14);
                if self.corto {
                    self.lfsr = (self.lfsr & !0x40) | (entra << 6);
                }
            }
        }
    }
    fn salida(&self) -> u8 {
        if self.activo && self.lfsr & 1 == 0 {
            self.env.volumen
        } else {
            0
        }
    }
}

#[derive(Clone)]
pub struct GbApu {
    c1: Cuadrada,
    c2: Cuadrada,
    onda: Onda,
    ruido: Ruido,
    encendido: bool,
    nr50: u8,
    nr51: u8,
    /// Los registros tal como se escribieron, para devolverlos al leer.
    reg: [u8; 0x30],
    secuenciador: u32,
    paso_sec: u8,
    por_muestra: f64,
    fase: f64,
    suma: (u32, u32),
    cuantos: u32,
}

impl GbApu {
    /// `reloj` es el de la consola: 4194304 Hz.
    pub fn nuevo(reloj: u32) -> GbApu {
        GbApu {
            c1: Cuadrada::default(),
            c2: Cuadrada::default(),
            onda: Onda::default(),
            ruido: Ruido { lfsr: 0x7FFF, ..Default::default() },
            encendido: true,
            nr50: 0x77,
            nr51: 0xFF,
            reg: [0; 0x30],
            secuenciador: 0,
            paso_sec: 0,
            por_muestra: reloj as f64 / 2.0 / HZ as f64,
            fase: 0.0,
            suma: (0, 0),
            cuantos: 0,
        }
    }

    /// Escribe un registro: `dir` de 0xFF10 a 0xFF3F.
    pub fn escribir(&mut self, dir: u16, v: u8) {
        if !(0xFF10..=0xFF3F).contains(&dir) {
            return;
        }
        if dir >= 0xFF30 {
            self.onda.tabla[(dir - 0xFF30) as usize] = v;
            return;
        }
        // Apagado, solo se puede encender.
        if !self.encendido && dir != 0xFF26 {
            return;
        }
        self.reg[(dir - 0xFF10) as usize] = v;
        match dir {
            0xFF10 => {
                self.c1.barrido_periodo = (v >> 4) & 7;
                self.c1.barrido_baja = v & 8 != 0;
                self.c1.barrido_desplaza = v & 7;
            }
            0xFF11 | 0xFF16 => {
                let c = if dir == 0xFF11 { &mut self.c1 } else { &mut self.c2 };
                c.ciclo = v >> 6;
                c.duracion = 64 - (v & 63) as u16;
            }
            0xFF12 | 0xFF17 => {
                let c = if dir == 0xFF12 { &mut self.c1 } else { &mut self.c2 };
                c.env.escribir(v);
                if !c.env.dac() {
                    c.activo = false;
                }
            }
            0xFF13 | 0xFF18 => {
                let c = if dir == 0xFF13 { &mut self.c1 } else { &mut self.c2 };
                c.frecuencia = (c.frecuencia & 0x700) | v as u16;
            }
            0xFF14 | 0xFF19 => {
                let primero = dir == 0xFF14;
                let c = if primero { &mut self.c1 } else { &mut self.c2 };
                c.frecuencia = (c.frecuencia & 0xFF) | ((v as u16 & 7) << 8);
                c.con_duracion = v & 0x40 != 0;
                if v & 0x80 != 0 {
                    c.disparo(primero);
                }
            }
            0xFF1A => {
                self.onda.dac = v & 0x80 != 0;
                if !self.onda.dac {
                    self.onda.activo = false;
                }
            }
            0xFF1B => self.onda.duracion = 256 - v as u16,
            0xFF1C => self.onda.volumen = (v >> 5) & 3,
            0xFF1D => self.onda.frecuencia = (self.onda.frecuencia & 0x700) | v as u16,
            0xFF1E => {
                self.onda.frecuencia = (self.onda.frecuencia & 0xFF) | ((v as u16 & 7) << 8);
                self.onda.con_duracion = v & 0x40 != 0;
                if v & 0x80 != 0 {
                    self.onda.activo = self.onda.dac;
                    if self.onda.duracion == 0 {
                        self.onda.duracion = 256;
                    }
                    self.onda.cuenta = 2048 - self.onda.frecuencia as u32;
                    self.onda.pos = 0;
                }
            }
            0xFF20 => self.ruido.duracion = 64 - (v & 63) as u16,
            0xFF21 => {
                self.ruido.env.escribir(v);
                if !self.ruido.env.dac() {
                    self.ruido.activo = false;
                }
            }
            0xFF22 => {
                self.ruido.desplaza = v >> 4;
                self.ruido.corto = v & 8 != 0;
                self.ruido.divisor = v & 7;
            }
            0xFF23 => {
                self.ruido.con_duracion = v & 0x40 != 0;
                if v & 0x80 != 0 {
                    self.ruido.activo = self.ruido.env.dac();
                    if self.ruido.duracion == 0 {
                        self.ruido.duracion = 64;
                    }
                    self.ruido.cuenta = self.ruido.periodo();
                    self.ruido.env.disparo();
                    self.ruido.lfsr = 0x7FFF;
                }
            }
            0xFF24 => self.nr50 = v,
            0xFF25 => self.nr51 = v,
            0xFF26 => {
                let enciende = v & 0x80 != 0;
                if self.encendido && !enciende {
                    // Apagar lo borra todo menos la tabla de la onda.
                    let tabla = self.onda.tabla;
                    let (pm, fase) = (self.por_muestra, self.fase);
                    *self = GbApu::nuevo(0);
                    self.por_muestra = pm;
                    self.fase = fase;
                    self.onda.tabla = tabla;
                    self.nr50 = 0;
                    self.nr51 = 0;
                }
                self.encendido = enciende;
            }
            _ => {}
        }
    }

    /// Lee un registro. Los bits que no se pueden leer salen a uno.
    pub fn leer(&self, dir: u16) -> u8 {
        const MASCARAS: [u8; 0x17] =
            [0x80, 0x3F, 0x00, 0xFF, 0xBF, 0xFF, 0x3F, 0x00, 0xFF, 0xBF, 0x7F, 0xFF, 0x9F, 0xFF, 0xBF, 0xFF, 0xFF, 0x00, 0x00, 0xBF, 0x00, 0x00, 0x70];
        match dir {
            0xFF26 => {
                (self.encendido as u8) << 7
                    | 0x70
                    | self.c1.activo as u8
                    | (self.c2.activo as u8) << 1
                    | (self.onda.activo as u8) << 2
                    | (self.ruido.activo as u8) << 3
            }
            0xFF10..=0xFF25 => self.reg[(dir - 0xFF10) as usize] | MASCARAS[(dir - 0xFF10) as usize],
            0xFF30..=0xFF3F => self.onda.tabla[(dir - 0xFF30) as usize],
            _ => 0xFF,
        }
    }

    fn reloj_secuenciador(&mut self) {
        let paso = self.paso_sec;
        self.paso_sec = (paso + 1) & 7;
        if paso & 1 == 0 {
            macro_rules! duracion {
                ($c:expr) => {
                    if $c.con_duracion && $c.duracion > 0 {
                        $c.duracion -= 1;
                        if $c.duracion == 0 {
                            $c.activo = false;
                        }
                    }
                };
            }
            duracion!(self.c1);
            duracion!(self.c2);
            duracion!(self.onda);
            duracion!(self.ruido);
        }
        if paso == 2 || paso == 6 {
            self.c1.reloj_barrido();
        }
        if paso == 7 {
            self.c1.env.reloj();
            self.c2.env.reloj();
            self.ruido.env.reloj();
        }
    }

    #[inline]
    fn paso(&mut self) {
        self.c1.reloj();
        self.c2.reloj();
        self.onda.reloj();
        self.ruido.reloj();
        self.secuenciador += 1;
        // 512 Hz: cada 4096 pasos de 2^21 Hz.
        if self.secuenciador >= 4096 {
            self.secuenciador = 0;
            self.reloj_secuenciador();
        }
        let canales = [self.c1.salida(), self.c2.salida(), self.onda.salida(), self.ruido.salida()];
        let (mut izq, mut der) = (0u32, 0u32);
        for (i, c) in canales.iter().enumerate() {
            if self.nr51 & (0x10 << i) != 0 {
                izq += *c as u32;
            }
            if self.nr51 & (1 << i) != 0 {
                der += *c as u32;
            }
        }
        self.suma.0 += izq * (((self.nr50 >> 4) & 7) as u32 + 1);
        self.suma.1 += der * ((self.nr50 & 7) as u32 + 1);
        self.cuantos += 1;
    }

    /// La muestra siguiente (izquierda, derecha), de 0 a 1.
    pub fn muestra(&mut self) -> (f64, f64) {
        self.fase += self.por_muestra;
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            self.paso();
        }
        // Cuatro canales de 0 a 15 por un volumen de 1 a 8.
        let n = self.cuantos.max(1) as f64 * (4.0 * 15.0 * 8.0);
        let m = (self.suma.0 as f64 / n, self.suma.1 as f64 / n);
        self.suma = (0, 0);
        self.cuantos = 0;
        m
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn subidas(a: &mut GbApu, muestras: usize, canal_dcho: bool) -> (usize, f64) {
        let v: Vec<f64> = (0..muestras).map(|_| if canal_dcho { a.muestra().1 } else { a.muestra().0 }).collect();
        let media = v.iter().sum::<f64>() / v.len() as f64;
        (v.windows(2).filter(|w| w[0] < media && w[1] >= media).count(), v.iter().cloned().fold(0.0, f64::max))
    }

    #[test]
    fn cuadrada_con_su_reparto_y_su_duracion() {
        // f = 131072 / (2048 - x): x = 1750 -> 439,8 Hz.
        let mut a = GbApu::nuevo(4_194_304);
        a.escribir(0xFF26, 0x80);
        a.escribir(0xFF24, 0x77);
        a.escribir(0xFF25, 0x10); // el canal 1, solo a la izquierda
        a.escribir(0xFF11, 0x80);
        a.escribir(0xFF12, 0xF0);
        a.escribir(0xFF13, (1750 & 0xFF) as u8);
        a.escribir(0xFF14, 0x80 | (1750 >> 8) as u8);
        assert_eq!(a.leer(0xFF26) & 0x8F, 0x81);
        let (n, maximo) = subidas(&mut a, 44100, false);
        assert!((n as i32 - 440).abs() <= 2, "{n} Hz");
        assert!((maximo - 0.25).abs() < 0.01, "{maximo}");
        assert_eq!(subidas(&mut a, 4410, true).1, 0.0);
        // Con duracion: 64 - 60 = 4 pasos de 256 Hz y se calla.
        a.escribir(0xFF11, 0x80 | 60);
        a.escribir(0xFF14, 0xC0 | (1750 >> 8) as u8);
        subidas(&mut a, 2205, false);
        assert_eq!(a.leer(0xFF26) & 1, 0);
        // Con el conversor apagado (NR12 = 0) el disparo no enciende nada.
        a.escribir(0xFF12, 0x00);
        a.escribir(0xFF14, 0x80);
        assert_eq!(a.leer(0xFF26) & 1, 0);
    }

    #[test]
    fn onda_dibujada_y_apagado() {
        // f = 65536 / (2048 - x): x = 1899 -> 439,8 Hz. Media onda arriba.
        let mut a = GbApu::nuevo(4_194_304);
        a.escribir(0xFF26, 0x80);
        a.escribir(0xFF25, 0x44);
        for i in 0..16 {
            a.escribir(0xFF30 + i, if i < 8 { 0xFF } else { 0x00 });
        }
        a.escribir(0xFF1A, 0x80);
        a.escribir(0xFF1C, 0x20);
        a.escribir(0xFF1D, (1899 & 0xFF) as u8);
        a.escribir(0xFF1E, 0x80 | (1899 >> 8) as u8);
        let (n, _) = subidas(&mut a, 44100, true);
        assert!((n as i32 - 440).abs() <= 2, "{n} Hz");
        // Apagar el sonido lo borra todo menos la onda, y no deja escribir.
        a.escribir(0xFF26, 0x00);
        a.escribir(0xFF25, 0xFF);
        assert_eq!(a.leer(0xFF26) & 0x8F, 0);
        assert_eq!(a.leer(0xFF25), 0);
        assert_eq!(a.leer(0xFF30), 0xFF);
        assert_eq!(subidas(&mut a, 4410, true).1, 0.0);
    }
}
