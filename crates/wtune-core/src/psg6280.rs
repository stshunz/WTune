//! El PSG del HuC6280: el sonido de la PC Engine (TurboGrafx-16).
//!
//! Seis canales de tabla de ondas: cada uno tiene 32 muestras de 5 bits que
//! recorre a la velocidad que diga su periodo de 12 bits. Los canales 5 y 6
//! pueden hacer ruido en vez de onda, cualquiera puede soltar muestras
//! sueltas por el puerto (el modo DDA, que es como sacan voces digitales los
//! juegos) y el canal 2 puede modular el tono del 1 a modo de LFO.
//!
//! El volumen no es lineal: hay una tabla de 32 pasos de 1,5 dB cada uno, y
//! el volumen general, el del canal y el de cada lado se suman en atenuacion
//! (que es multiplicar en volumen).
//!
//! Sigue al `c6280.cpp` de MAME: el contador va a un paso por ciclo de reloj,
//! el periodo cero vale 0x1000, la tabla de volumen arranca en 65535/6/32 y
//! baja 48/32 dB por paso, y los lados salen de la tabla `escala` de 16
//! entradas.

use crate::HZ;

/// Los 16 valores a los que se traduce un medio byte de volumen de lado.
const ESCALA: [i32; 16] = [
    0x00, 0x03, 0x05, 0x07, 0x09, 0x0b, 0x0d, 0x0f, 0x10, 0x13, 0x15, 0x17, 0x19, 0x1b, 0x1d, 0x1f,
];

#[derive(Clone)]
struct Canal {
    /// El periodo de 12 bits (el cero vale 0x1000).
    periodo: u32,
    control: u8,
    lado: u8,
    ruido: u8,
    onda: [u8; 32],
    /// Por donde va la onda, y donde toca escribir la siguiente muestra.
    donde: usize,
    escribe: usize,
    cuenta: i32,
    dda: u8,
}

impl Canal {
    fn nuevo() -> Canal {
        Canal {
            periodo: 0,
            control: 0,
            lado: 0,
            ruido: 0,
            onda: [0; 32],
            donde: 0,
            escribe: 0,
            cuenta: 0,
            dda: 0,
        }
    }

    fn paso(&self) -> u32 {
        if self.periodo == 0 {
            0x1000
        } else {
            self.periodo
        }
    }
}

#[derive(Clone)]
pub struct Psg6280 {
    canales: Vec<Canal>,
    /// Cual se esta tocando con los registros de canal.
    elegido: usize,
    /// El volumen general: un medio byte por lado.
    general: u8,
    lfo_periodo: u8,
    lfo_control: u8,
    ruido_semilla: u32,
    ruido_cuenta: i32,
    volumen: [i32; 32],
    por_muestra: f64,
    fase: f64,
    suma: (i64, i64),
    cuantos: u32,
}

impl Psg6280 {
    pub fn nuevo(reloj: u32) -> Psg6280 {
        // La tabla: 31 pasos de 1,5 dB y el ultimo callado.
        let mut volumen = [0i32; 32];
        let mut nivel = 65535.0 / 6.0 / 32.0;
        let paso = 48.0 / 32.0;
        for v in volumen.iter_mut().take(31) {
            *v = nivel as i32;
            nivel /= 10f64.powf(paso / 20.0);
        }
        Psg6280 {
            canales: (0..6).map(|_| Canal::nuevo()).collect(),
            elegido: 0,
            general: 0,
            lfo_periodo: 0,
            lfo_control: 0,
            ruido_semilla: 1,
            ruido_cuenta: 0,
            volumen,
            por_muestra: reloj as f64 / HZ as f64,
            fase: 0.0,
            suma: (0, 0),
            cuantos: 0,
        }
    }

    /// Escribe uno de los diez registros (la direccion sin su parte alta).
    pub fn escribir(&mut self, reg: u8, v: u8) {
        match reg & 0x0F {
            0x00 => self.elegido = (v & 7) as usize,
            0x01 => self.general = v,
            0x08 => self.lfo_periodo = v,
            0x09 => self.lfo_control = v,
            r => {
                let Some(c) = self.canales.get_mut(self.elegido) else { return };
                match r {
                    0x02 => c.periodo = (c.periodo & 0x0F00) | v as u32,
                    0x03 => c.periodo = (c.periodo & 0x00FF) | (((v & 0x0F) as u32) << 8),
                    0x04 => {
                        let antes = c.control;
                        // Al encender el canal se recarga la cuenta.
                        if antes & 0x80 == 0 && v & 0x80 != 0 {
                            c.cuenta = c.paso() as i32;
                        }
                        // Al salir del modo DDA la onda vuelve al principio.
                        if antes & 0x40 != 0 && v & 0x40 == 0 {
                            c.donde = 0;
                        }
                        c.control = v;
                    }
                    0x05 => c.lado = v,
                    0x06 => {
                        if c.control & 0x40 != 0 {
                            c.dda = v & 0x1F;
                        } else {
                            c.onda[c.escribe] = v & 0x1F;
                            // La posicion de escritura solo avanza con el
                            // canal apagado.
                            if c.control & 0x80 == 0 {
                                c.escribe = (c.escribe + 1) & 0x1F;
                            }
                        }
                    }
                    0x07 => c.ruido = v,
                    _ => {}
                }
            }
        }
    }

    /// El volumen de un canal para cada lado, ya como numero.
    fn volumenes(&self, c: &Canal) -> (i32, i32) {
        let al = (c.control & 0x1F) as i32;
        let (li, ld) = (ESCALA[((c.lado >> 4) & 0x0F) as usize], ESCALA[(c.lado & 0x0F) as usize]);
        let (gi, gd) = (ESCALA[((self.general >> 4) & 0x0F) as usize], ESCALA[(self.general & 0x0F) as usize]);
        let izq = ((31 - li) + (31 - al) + (31 - gi)).clamp(0, 31) as usize;
        let der = ((31 - ld) + (31 - al) + (31 - gd)).clamp(0, 31) as usize;
        (self.volumen[izq], self.volumen[der])
    }

    /// Un ciclo del chip.
    fn ciclo(&mut self) {
        // El LFO: el canal 2 modula el tono del 1.
        let modo = self.lfo_control & 3;
        let mut paso_lfo = None;
        if modo != 0 {
            if self.lfo_control & 0x80 != 0 {
                self.canales[1].donde = 0;
                self.canales[1].cuenta = 0;
            } else {
                // El canal 2 va a su paso por el periodo del LFO.
                let c1 = &mut self.canales[1];
                c1.cuenta -= 1;
                if c1.cuenta <= 0 {
                    c1.cuenta = (c1.paso() * self.lfo_periodo.max(1) as u32) as i32;
                    c1.donde = (c1.donde + 1) & 0x1F;
                }
                let muestra = self.canales[1].onda[self.canales[1].donde] as i32 - 16;
                let corrimiento = match modo {
                    1 => 0,
                    2 => 2,
                    _ => 4,
                };
                paso_lfo = Some((self.canales[0].paso() as i32 + (muestra << corrimiento)).max(1) as u32);
            }
        }
        let (mut izq, mut der) = (0i64, 0i64);
        for n in 0..6usize {
            let c = &self.canales[n];
            let encendido = c.control & 0x80 != 0;
            let (vi, vd) = self.volumenes(c);
            // El canal 2, cuando hace de LFO, no se oye apagado ni se calla.
            let hace_de_lfo = modo != 0 && n == 1;
            let muestra: i32 = if (c.ruido & 0x80 != 0) && (n == 4 || n == 5) {
                // El ruido: un registro de 18 bits que se mueve a su paso.
                if self.ruido_cuenta <= 0 {
                    self.ruido_cuenta = (((c.ruido & 0x1F) ^ 0x1F) as i32) << 6;
                    let s = self.ruido_semilla;
                    let bit = ((s ^ (s >> 1) ^ (s >> 11) ^ (s >> 12) ^ (s >> 17)) & 1) << 17;
                    self.ruido_semilla = (s >> 1) | bit;
                }
                self.ruido_cuenta -= 1;
                if self.ruido_semilla & 1 != 0 {
                    0x1F - 16
                } else {
                    -16
                }
            } else if c.control & 0x40 != 0 {
                c.dda as i32 - 16
            } else {
                let c = &mut self.canales[n];
                if encendido || hace_de_lfo {
                    if !hace_de_lfo {
                        c.cuenta -= 1;
                        if c.cuenta <= 0 {
                            c.cuenta = if n == 0 {
                                paso_lfo.unwrap_or_else(|| c.paso()) as i32
                            } else {
                                c.paso() as i32
                            };
                            c.donde = (c.donde + 1) & 0x1F;
                        }
                    }
                    c.onda[c.donde] as i32 - 16
                } else {
                    0
                }
            };
            if encendido || hace_de_lfo {
                izq += (muestra * vi) as i64;
                der += (muestra * vd) as i64;
            }
        }
        self.suma.0 += izq;
        self.suma.1 += der;
        self.cuantos += 1;
    }

    /// La siguiente muestra, de -1 a 1 en cada lado.
    pub fn muestra(&mut self) -> (f64, f64) {
        self.fase += self.por_muestra;
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            self.ciclo();
        }
        let n = self.cuantos.max(1) as f64;
        let m = (self.suma.0 as f64 / n / 32768.0, self.suma.1 as f64 / n / 32768.0);
        self.suma = (0, 0);
        self.cuantos = 0;
        (m.0.clamp(-1.0, 1.0), m.1.clamp(-1.0, 1.0))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Deja un canal tocando una onda cuadrada de 32 muestras.
    fn cuadrada(h: &mut Psg6280, canal: u8, periodo: u16) {
        h.escribir(0x01, 0xFF); // volumen general a tope
        h.escribir(0x00, canal);
        h.escribir(0x04, 0x00); // apagado, para poder escribir la onda
        for n in 0..32u8 {
            h.escribir(0x06, if n < 16 { 0x1F } else { 0x00 });
        }
        h.escribir(0x02, (periodo & 0xFF) as u8);
        h.escribir(0x03, (periodo >> 8) as u8);
        h.escribir(0x05, 0xFF); // los dos lados a tope
        h.escribir(0x04, 0x80 | 0x1F); // encendido y a todo volumen
    }

    fn frecuencia(v: &[(f64, f64)]) -> f64 {
        let media = v.iter().map(|x| x.0).sum::<f64>() / v.len() as f64;
        let cruces = v.windows(2).filter(|w| w[0].0 <= media && w[1].0 > media).count();
        cruces as f64 * HZ as f64 / v.len() as f64
    }

    #[test]
    fn una_onda_suena_al_tono_que_dice_su_periodo() {
        // 3579545 / (32 x 256) = 437 Hz.
        let mut h = Psg6280::nuevo(3_579_545);
        cuadrada(&mut h, 0, 256);
        let v: Vec<(f64, f64)> = (0..HZ as usize / 2).map(|_| h.muestra()).collect();
        let f = frecuencia(&v);
        assert!((f - 437.0).abs() < 5.0, "{f} Hz");
        // Y al doble de periodo, la mitad de tono.
        let mut h = Psg6280::nuevo(3_579_545);
        cuadrada(&mut h, 0, 512);
        let v: Vec<(f64, f64)> = (0..HZ as usize / 2).map(|_| h.muestra()).collect();
        let f = frecuencia(&v);
        assert!((f - 218.5).abs() < 4.0, "{f} Hz");
    }

    #[test]
    fn el_volumen_y_los_lados_atenuan() {
        let pico = |lado: u8, vol: u8| {
            let mut h = Psg6280::nuevo(3_579_545);
            cuadrada(&mut h, 0, 256);
            h.escribir(0x05, lado);
            h.escribir(0x04, 0x80 | vol);
            let v: Vec<(f64, f64)> = (0..HZ as usize / 4).map(|_| h.muestra()).collect();
            (
                v.iter().map(|x| x.0.abs()).fold(0.0, f64::max),
                v.iter().map(|x| x.1.abs()).fold(0.0, f64::max),
            )
        };
        let (i, d) = pico(0xFF, 0x1F);
        assert!(i > 0.05 && (i - d).abs() < 0.01, "en el centro los dos lados igual: {i} y {d}");
        // Todo a la izquierda: el lado derecho se calla.
        let (i2, d2) = pico(0xF0, 0x1F);
        assert!(i2 > 0.05 && d2 < i2 / 8.0, "a la izquierda: {i2} y {d2}");
        // A menos volumen de canal, menos nivel.
        let (i3, _) = pico(0xFF, 0x10);
        assert!(i3 < i / 2.0, "con menos volumen tendria que bajar: {i} y {i3}");
    }

    #[test]
    fn el_modo_dda_saca_la_muestra_tal_cual() {
        let mut h = Psg6280::nuevo(3_579_545);
        h.escribir(0x01, 0xFF);
        h.escribir(0x00, 0);
        h.escribir(0x04, 0x80 | 0x40 | 0x1F); // encendido, DDA
        h.escribir(0x05, 0xFF);
        h.escribir(0x06, 0x1F); // la muestra mas alta
        let v: Vec<(f64, f64)> = (0..100).map(|_| h.muestra()).collect();
        assert!(v.iter().all(|x| x.0 > 0.0), "con el DDA arriba tiene que salir siempre positivo");
        h.escribir(0x06, 0x00); // y la mas baja
        let v: Vec<(f64, f64)> = (0..100).map(|_| h.muestra()).collect();
        assert!(v.iter().all(|x| x.0 < 0.0));
    }

    #[test]
    fn el_ruido_suena_en_los_canales_5_y_6() {
        let mut h = Psg6280::nuevo(3_579_545);
        h.escribir(0x01, 0xFF);
        h.escribir(0x00, 4); // el canal 5
        h.escribir(0x05, 0xFF);
        h.escribir(0x07, 0x80 | 0x10); // ruido encendido
        h.escribir(0x04, 0x80 | 0x1F);
        let v: Vec<(f64, f64)> = (0..HZ as usize / 4).map(|_| h.muestra()).collect();
        let distintos = v.windows(2).filter(|w| (w[0].0 - w[1].0).abs() > 1e-9).count();
        assert!(distintos > 100, "el ruido tendria que moverse: {distintos}");
        // En el canal 1 ese mismo bit no hace ruido.
        let mut h = Psg6280::nuevo(3_579_545);
        cuadrada(&mut h, 0, 256);
        h.escribir(0x07, 0x80 | 0x10);
        let v: Vec<(f64, f64)> = (0..HZ as usize / 4).map(|_| h.muestra()).collect();
        let f = frecuencia(&v);
        assert!((f - 437.0).abs() < 5.0, "tendria que seguir siendo una onda: {f} Hz");
    }

    #[test]
    fn un_canal_apagado_no_suena() {
        let mut h = Psg6280::nuevo(3_579_545);
        cuadrada(&mut h, 0, 256);
        h.escribir(0x04, 0x1F); // sin el bit de encendido
        let v: Vec<(f64, f64)> = (0..1000).map(|_| h.muestra()).collect();
        assert!(v.iter().all(|x| x.0 == 0.0 && x.1 == 0.0));
    }
}
