//! El AY-3-8910 de General Instrument (y su primo, el YM2149 de Yamaha): el
//! chip de sonido del ZX Spectrum 128, del Amstrad CPC, del MSX y del Atari
//! ST. Tres canales de onda cuadrada, un generador de ruido y una envolvente.
//!
//! Sigue la hoja de datos del chip:
//!
//!   * tono: frecuencia = reloj / (16 x periodo), periodo de 12 bits;
//!   * ruido: se desplaza a reloj / (16 x periodo), periodo de 5 bits, con un
//!     registro de 17 bits realimentado por los bits 0 y 3;
//!   * envolvente: un ciclo de 16 pasos dura 256 x periodo / reloj;
//!   * mezclador (registro 7): un bit a cero ENCIENDE el tono o el ruido del
//!     canal; lo que esta apagado cuenta como un uno, y tono y ruido se
//!     multiplican (AND);
//!   * volumen (registros 8 a 10): cuatro bits, o la envolvente si el bit 4
//!     esta puesto. La escala es logaritmica.
//!
//! Se avanza a reloj / 8, que es la unidad mas pequena en la que cambia algo:
//! un tono conmuta cada `periodo` pasos; el ruido y la envolvente, cada
//! `2 x periodo`.

/// Los niveles de salida del AY, medidos (los que usan todos los emuladores:
/// unos 3 dB por paso, con el cero en silencio).
const NIVELES: [f64; 16] = [
    0.0, 0.0100, 0.0145, 0.0211, 0.0307, 0.0455, 0.0645, 0.1074, 0.1266, 0.2050, 0.2922, 0.3728,
    0.4925, 0.6353, 0.8056, 1.0,
];

/// El reloj del AY en un ZX Spectrum 128, en Hz. Es el que suponen los
/// ficheros que no dicen otro.
pub const RELOJ_SPECTRUM: u32 = 1_773_400;

#[derive(Clone)]
pub struct Ay {
    pub reg: [u8; 16],
    cuenta_tono: [u32; 3],
    salida_tono: [bool; 3],
    cuenta_ruido: u32,
    lfsr: u32,
    cuenta_env: u32,
    /// Por donde va la envolvente, de 0 a 15 dentro de su tramo.
    paso_env: u8,
    /// Si la envolvente se ha parado (formas que no se repiten).
    env_parada: bool,
    /// Si el tramo en curso sube.
    env_sube: bool,
}

impl Default for Ay {
    fn default() -> Self {
        Ay::nuevo()
    }
}

impl Ay {
    pub fn nuevo() -> Ay {
        let mut a = Ay {
            reg: [0; 16],
            cuenta_tono: [0; 3],
            salida_tono: [false; 3],
            cuenta_ruido: 0,
            lfsr: 1,
            cuenta_env: 0,
            paso_env: 0,
            env_parada: false,
            env_sube: false,
        };
        // Recien encendido, todo apagado en el mezclador.
        a.reg[7] = 0xFF;
        a
    }

    /// Escribe un registro. Los bits que el chip no tiene se quitan, como en
    /// el de verdad.
    pub fn escribir(&mut self, registro: u8, valor: u8) {
        let r = (registro & 15) as usize;
        const MASCARA: [u8; 16] =
            [0xFF, 0x0F, 0xFF, 0x0F, 0xFF, 0x0F, 0x1F, 0xFF, 0x1F, 0x1F, 0x1F, 0xFF, 0xFF, 0x0F, 0xFF, 0xFF];
        self.reg[r] = valor & MASCARA[r];
        // Escribir la forma de la envolvente la vuelve a arrancar.
        if r == 13 {
            self.cuenta_env = 0;
            self.paso_env = 0;
            self.env_parada = false;
            self.env_sube = self.reg[13] & 0x04 != 0;
        }
    }

    fn periodo_tono(&self, canal: usize) -> u32 {
        let p = self.reg[canal * 2] as u32 | ((self.reg[canal * 2 + 1] as u32) << 8);
        // Un periodo de cero suena como uno de uno.
        p.max(1)
    }

    /// El nivel de la envolvente ahora mismo, de 0 a 15.
    fn nivel_env(&self) -> u8 {
        if self.env_sube {
            self.paso_env
        } else {
            15 - self.paso_env
        }
    }

    /// Avanza un paso de reloj / 8 y devuelve lo que sale por cada canal, de
    /// 0 a 1.
    #[inline]
    pub fn paso(&mut self) -> [f64; 3] {
        for c in 0..3 {
            self.cuenta_tono[c] += 1;
            if self.cuenta_tono[c] >= self.periodo_tono(c) {
                self.cuenta_tono[c] = 0;
                self.salida_tono[c] = !self.salida_tono[c];
            }
        }
        self.cuenta_ruido += 1;
        if self.cuenta_ruido >= ((self.reg[6] as u32).max(1)) * 2 {
            self.cuenta_ruido = 0;
            let bit = (self.lfsr ^ (self.lfsr >> 3)) & 1;
            self.lfsr = (self.lfsr >> 1) | (bit << 16);
        }
        if !self.env_parada {
            self.cuenta_env += 1;
            let periodo = (self.reg[11] as u32 | ((self.reg[12] as u32) << 8)).max(1) * 2;
            if self.cuenta_env >= periodo {
                self.cuenta_env = 0;
                if self.paso_env < 15 {
                    self.paso_env += 1;
                } else {
                    // Fin de un tramo: lo que pasa ahora lo dice la forma.
                    let forma = self.reg[13];
                    let sigue = forma & 0x08 != 0;
                    let alterna = forma & 0x02 != 0;
                    let mantiene = forma & 0x01 != 0;
                    if !sigue {
                        // Las formas 0 a 7 acaban en silencio y ahi se quedan.
                        self.env_parada = true;
                        self.env_sube = false;
                        self.paso_env = 15;
                    } else if mantiene {
                        // Se queda donde acabo, o en lo contrario si alterna.
                        self.env_parada = true;
                        if alterna {
                            self.env_sube = !self.env_sube;
                        }
                        self.paso_env = 15;
                    } else {
                        if alterna {
                            self.env_sube = !self.env_sube;
                        }
                        self.paso_env = 0;
                    }
                }
            }
        }
        let ruido = self.lfsr & 1 != 0;
        let mezcla = self.reg[7];
        let mut salida = [0.0; 3];
        for c in 0..3 {
            let tono_apagado = mezcla & (1 << c) != 0;
            let ruido_apagado = mezcla & (8 << c) != 0;
            let alto = (self.salida_tono[c] || tono_apagado) && (ruido || ruido_apagado);
            if alto {
                let v = self.reg[8 + c];
                let nivel = if v & 0x10 != 0 { self.nivel_env() } else { v & 0x0F };
                salida[c] = NIVELES[nivel as usize];
            }
        }
        salida
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_tono_suena_a_la_frecuencia_de_la_hoja_de_datos() {
        // Periodo 252 con el reloj del Spectrum: 1773400 / (16 x 252) = 439,8 Hz.
        let mut a = Ay::nuevo();
        a.escribir(0, 252);
        a.escribir(1, 0);
        a.escribir(7, 0b1111_1110);
        a.escribir(8, 15);
        let pasos = RELOJ_SPECTRUM / 8;
        let mut subidas = 0;
        let mut antes = 0.0;
        for _ in 0..pasos {
            let s = a.paso()[0];
            if antes == 0.0 && s > 0.0 {
                subidas += 1;
            }
            antes = s;
        }
        assert!((subidas as i32 - 440).abs() <= 1, "{subidas} Hz");
    }

    #[test]
    fn mezclador_volumen_y_envolvente() {
        let mut a = Ay::nuevo();
        // Con todo apagado en el mezclador, el canal es un nivel fijo: asi
        // tocaban muestras los programas de la epoca.
        a.escribir(8, 15);
        assert_eq!(a.paso()[0], 1.0);
        a.escribir(8, 0);
        assert_eq!(a.paso()[0], 0.0);
        // Los bits que no existen no se guardan.
        a.escribir(1, 0xFF);
        assert_eq!(a.reg[1], 0x0F);
        // Envolvente en diente de sierra que sube y se repite (forma 12),
        // periodo 1: sube un paso cada dos pasos de reloj y vuelve a cero.
        a.escribir(8, 0x10);
        a.escribir(11, 1);
        a.escribir(12, 0);
        a.escribir(13, 12);
        let niveles: Vec<f64> = (0..34).map(|_| a.paso()[0]).collect();
        assert_eq!(niveles[0], NIVELES[0]);
        assert_eq!(niveles[1], NIVELES[1]);
        assert_eq!(niveles[29], NIVELES[15]);
        assert_eq!(niveles[31], NIVELES[0], "vuelve a empezar");
        // Forma 0 (baja y se queda en silencio).
        a.escribir(13, 0);
        let niveles: Vec<f64> = (0..40).map(|_| a.paso()[0]).collect();
        assert_eq!(niveles[0], NIVELES[15]);
        assert_eq!(niveles[39], 0.0);
        // Forma 13 (sube y se queda arriba).
        a.escribir(13, 13);
        let niveles: Vec<f64> = (0..60).map(|_| a.paso()[0]).collect();
        assert_eq!(niveles[59], NIVELES[15]);
    }
}
