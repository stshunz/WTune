//! El SN76489 de Texas Instruments (y el que Sega metio en la Master System
//! y la Game Gear): tres canales de onda cuadrada y uno de ruido.
//!
//! Sigue la hoja de datos y la nota tecnica de SMS Power:
//!
//!   * el reloj se divide entre 16; un tono conmuta cada `N` pasos de esos
//!     (frecuencia = reloj / (32 x N), N de 10 bits);
//!   * un byte con el bit 7 puesto elige canal y tipo (tono o volumen) y trae
//!     los 4 bits bajos; uno con el bit 7 a cero trae los 6 bits altos del
//!     tono que se eligio la ultima vez;
//!   * el volumen son 4 bits de atenuacion, 2 dB por paso, y 15 es silencio;
//!   * el ruido se desplaza a N = 16, 32 o 64, o al ritmo del canal 2; su
//!     registro es de 16 bits en el de Sega, realimentado por los bits 0 y 3
//!     para el ruido blanco, y un solo bit que da vueltas para el periodico.
//!     Escribir el registro de ruido lo vuelve a arrancar.

#[derive(Clone)]
pub struct Sn76489 {
    /// El registro de estereo de la Game Gear (todo a los dos lados si no
    /// se toca).
    pub estereo: u8,
    niveles: [f64; 4],
    tono: [u16; 3],
    atenuacion: [u8; 4],
    ruido: u8,
    cuenta: [u32; 4],
    salida: [bool; 4],
    lfsr: u16,
    /// El ultimo registro elegido: canal (0 a 3) y si es de volumen.
    elegido: (usize, bool),
    /// Como es el ruido de esta variante del chip: que bits del registro
    /// se juntan para hacer el que entra, y cuantos bits tiene.
    realim: u16,
    ancho: u8,
    /// Si un periodo de cero cuenta como 1024 (los chips que no son de
    /// Sega) en vez de como uno.
    cero_largo: bool,
}

impl Default for Sn76489 {
    fn default() -> Self {
        Sn76489::nuevo()
    }
}

impl Sn76489 {
    pub fn nuevo() -> Sn76489 {
        Sn76489 {
            estereo: 0xFF,
            niveles: [0.0; 4],
            tono: [0; 3],
            atenuacion: [15; 4],
            ruido: 0,
            cuenta: [0; 4],
            salida: [false; 4],
            lfsr: 0x8000,
            elegido: (0, false),
            realim: 0x0009,
            ancho: 16,
            cero_largo: false,
        }
    }

    /// Una variante del chip que no es la de Sega: con otro ruido (los bits
    /// de `realim`, sobre un registro de `ancho` bits) y, si se dice, con
    /// el periodo cero contando como 1024.
    pub fn con(realim: u16, ancho: u8, cero_largo: bool) -> Sn76489 {
        let ancho = ancho.clamp(2, 16);
        Sn76489 { realim: if realim == 0 { 0x0009 } else { realim }, ancho, cero_largo, lfsr: 1 << (ancho - 1), ..Sn76489::nuevo() }
    }

    fn periodo(&self, tono: u16) -> u32 {
        match tono {
            0 if self.cero_largo => 0x400,
            0 => 1,
            t => t as u32,
        }
    }

    /// Si la salida de un canal (0 a 2 los tonos, 3 el ruido) esta arriba,
    /// y su volumen: para los chips dobles que mezclan por su cuenta.
    pub fn arriba(&self, canal: usize) -> bool {
        if canal < 3 {
            self.salida[canal]
        } else {
            self.lfsr & 1 != 0
        }
    }
    pub fn volumen(&self, canal: usize) -> f64 {
        Self::nivel(self.atenuacion[canal & 3])
    }

    pub fn escribir(&mut self, valor: u8) {
        if valor & 0x80 != 0 {
            self.elegido = (((valor >> 5) & 3) as usize, valor & 0x10 != 0);
            let (canal, volumen) = self.elegido;
            let bajo = valor & 0x0F;
            if volumen {
                self.atenuacion[canal] = bajo;
            } else if canal < 3 {
                self.tono[canal] = (self.tono[canal] & 0x3F0) | bajo as u16;
            } else {
                self.ruido = bajo & 7;
                self.lfsr = 1 << (self.ancho - 1);
            }
        } else {
            let (canal, volumen) = self.elegido;
            if volumen {
                self.atenuacion[canal] = valor & 0x0F;
            } else if canal < 3 {
                self.tono[canal] = (self.tono[canal] & 0x00F) | (((valor & 0x3F) as u16) << 4);
            } else {
                self.ruido = valor & 7;
                self.lfsr = 1 << (self.ancho - 1);
            }
        }
    }

    fn nivel(atenuacion: u8) -> f64 {
        if atenuacion >= 15 {
            0.0
        } else {
            // 2 dB por paso.
            10f64.powf(-0.1 * atenuacion as f64)
        }
    }

    /// Avanza un paso de reloj / 16 y devuelve la mezcla de los cuatro
    /// canales, de 0 a 1.
    #[inline]
    pub fn paso(&mut self) -> f64 {
        for c in 0..3 {
            self.cuenta[c] += 1;
            if self.cuenta[c] >= self.periodo(self.tono[c]) {
                self.cuenta[c] = 0;
                self.salida[c] = !self.salida[c];
            }
        }
        let periodo_ruido = match self.ruido & 3 {
            0 => 0x10,
            1 => 0x20,
            2 => 0x40,
            _ => self.periodo(self.tono[2]),
        };
        self.cuenta[3] += 1;
        if self.cuenta[3] >= periodo_ruido {
            self.cuenta[3] = 0;
            self.salida[3] = !self.salida[3];
            // El registro se desplaza en el flanco de subida.
            if self.salida[3] {
                let entra = if self.ruido & 4 != 0 {
                    ((self.lfsr & self.realim).count_ones() & 1) as u16
                } else {
                    self.lfsr & 1
                };
                self.lfsr = (self.lfsr >> 1) | (entra << (self.ancho - 1));
            }
        }
        for c in 0..3 {
            self.niveles[c] = if self.salida[c] { Self::nivel(self.atenuacion[c]) } else { 0.0 };
        }
        self.niveles[3] = if self.lfsr & 1 != 0 { Self::nivel(self.atenuacion[3]) } else { 0.0 };
        self.niveles.iter().sum::<f64>() / 4.0
    }

    /// Si algun canal tiene volumen.
    pub fn suena(&self) -> bool {
        self.atenuacion.iter().any(|a| *a < 15)
    }

    /// Lo del ultimo paso repartido a izquierda y derecha segun el registro
    /// de estereo de la Game Gear: los bits 4 a 7 mandan cada canal a la
    /// izquierda y los bits 0 a 3, a la derecha.
    #[inline]
    pub fn lados(&self) -> (f64, f64) {
        let (mut izq, mut der) = (0.0, 0.0);
        for (c, nivel) in self.niveles.iter().enumerate() {
            if self.estereo & (0x10 << c) != 0 {
                izq += nivel;
            }
            if self.estereo & (1 << c) != 0 {
                der += nivel;
            }
        }
        (izq / 4.0, der / 4.0)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_tono_suena_a_la_frecuencia_de_la_hoja_de_datos() {
        // N = 254 con el reloj de la Master System: 3579545 / (32 x 254) = 440,4 Hz.
        let mut s = Sn76489::nuevo();
        s.escribir(0x80 | (254 & 0x0F));
        s.escribir((254 >> 4) & 0x3F);
        s.escribir(0x90);
        assert_eq!(s.tono[0], 254);
        let mut subidas = 0;
        let mut antes = 0.0;
        for _ in 0..(3_579_545 / 16) {
            let v = s.paso();
            if antes == 0.0 && v > 0.0 {
                subidas += 1;
            }
            antes = v;
        }
        assert!((subidas as i32 - 440).abs() <= 1, "{subidas} Hz");
    }

    #[test]
    fn el_volumen_baja_dos_decibelios_por_paso_y_el_quince_calla() {
        assert_eq!(Sn76489::nivel(0), 1.0);
        assert_eq!(Sn76489::nivel(15), 0.0);
        let razon = Sn76489::nivel(5) / Sn76489::nivel(4);
        assert!((20.0 * razon.log10() + 2.0).abs() < 1e-9);
        // Recien encendido no suena nada.
        let mut s = Sn76489::nuevo();
        assert!((0..1000).all(|_| s.paso() == 0.0));
        // Un byte de datos despues de elegir el volumen cambia el volumen.
        s.escribir(0xB0 | 7);
        s.escribir(0x03);
        assert_eq!(s.atenuacion[1], 3);
        // El ruido blanco no se queda clavado: saca unos y ceros.
        s.escribir(0xE4);
        s.escribir(0xF0);
        let altos = (0..20000).filter(|_| s.paso() > 0.2).count();
        assert!(altos > 3000 && altos < 17000, "{altos}");
    }
}
