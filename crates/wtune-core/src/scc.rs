//! El K051649 de Konami, el chip del SCC: el sonido de los cartuchos de MSX
//! (Nemesis, Salamander, Metal Gear 2, King's Valley 2...).
//!
//! Cinco canales de tabla de ondas: cada uno tiene 32 muestras de 8 bits con
//! signo que recorre a la velocidad que diga su periodo de 12 bits, y un
//! volumen lineal de 4 bits. Los canales 4 y 5 comparten su tabla de ondas
//! (en el SCC de verdad; el SCC+ les dio una a cada uno).
//!
//! Sigue al `k051649.cpp` de MAME: el contador va a un paso por ciclo de
//! reloj, un paso de la onda cada `periodo + 1` ciclos (con un periodo de 8 o
//! menos el canal se para), y la salida de cada canal es la muestra por el
//! volumen, partida por 16.

use crate::HZ;

/// Cuantos canales tiene.
pub const CANALES: usize = 5;

#[derive(Clone)]
pub struct Scc {
    onda: [[i8; 32]; CANALES],
    periodo: [u16; CANALES],
    volumen: [u8; CANALES],
    /// Que canales estan sonando (un bit por canal).
    encendidos: u8,
    /// Por donde va la onda de cada canal y cuantos ciclos lleva en ella.
    donde: [usize; CANALES],
    cuenta: [i32; CANALES],
    prueba: u8,
    por_muestra: f64,
    fase: f64,
    suma: i64,
    cuantos: u32,
}

impl Scc {
    pub fn nuevo(reloj: u32) -> Scc {
        Scc {
            onda: [[0; 32]; CANALES],
            periodo: [0; CANALES],
            // Al arrancar, el volumen esta a tope.
            volumen: [15; CANALES],
            encendidos: 0,
            donde: [0; CANALES],
            cuenta: [0; CANALES],
            prueba: 0,
            por_muestra: reloj as f64 / HZ as f64,
            fase: 0.0,
            suma: 0,
            cuantos: 0,
        }
    }

    /// Escribe en el chip tal como llega en un VGM: `puerto` dice que grupo
    /// de registros es y `reg` cual dentro del grupo.
    ///
    /// Los puertos son los que usa el VGMPlay: 0 las ondas de los cuatro
    /// primeros canales, 1 los periodos, 2 los volumenes, 3 que canales
    /// suenan, 4 la onda del quinto canal (la del SCC+) y 5 el registro de
    /// pruebas.
    pub fn escribir(&mut self, puerto: u8, reg: u8, v: u8) {
        match puerto {
            0 => {
                // Las ondas: 32 bytes por canal, y la del cuarto se copia
                // tambien en el quinto, que en el SCC la comparten.
                let canal = (reg >> 5) as usize;
                let n = (reg & 0x1F) as usize;
                if self.prueba & 0x40 != 0 {
                    return;
                }
                if canal < 4 {
                    self.onda[canal][n] = v as i8;
                    if canal == 3 {
                        self.onda[4][n] = v as i8;
                    }
                }
            }
            1 => {
                let canal = (reg >> 1) as usize;
                if canal >= CANALES {
                    return;
                }
                if reg & 1 == 0 {
                    self.periodo[canal] = (self.periodo[canal] & 0x0F00) | v as u16;
                } else {
                    self.periodo[canal] = (self.periodo[canal] & 0x00FF) | (((v & 0x0F) as u16) << 8);
                }
                // Con el bit 5 del registro de pruebas, escribir el periodo
                // pone la onda al principio.
                if self.prueba & 0x20 != 0 {
                    self.donde[canal] = 0;
                }
                self.cuenta[canal] = -1;
            }
            2 => {
                if let Some(x) = self.volumen.get_mut(reg as usize) {
                    *x = v & 0x0F;
                }
            }
            3 => self.encendidos = v & 0x1F,
            4 => {
                // El quinto canal del SCC+, con su propia tabla.
                if self.prueba & 0xC0 != 0xC0 {
                    self.onda[4][(reg & 0x1F) as usize] = v as i8;
                }
            }
            5 => self.prueba = v,
            _ => {}
        }
    }

    fn ciclo(&mut self) {
        let mut salida = 0i32;
        for n in 0..CANALES {
            // Un periodo de 8 o menos para el canal.
            if self.periodo[n] > 8 {
                self.cuenta[n] += 1;
                if self.cuenta[n] > self.periodo[n] as i32 {
                    self.donde[n] = (self.donde[n] + 1) & 0x1F;
                    self.cuenta[n] = 0;
                }
            }
            if self.encendidos & (1 << n) != 0 {
                salida += (self.onda[n][self.donde[n]] as i32 * self.volumen[n] as i32) >> 4;
            }
        }
        self.suma += salida as i64;
        self.cuantos += 1;
    }

    /// La siguiente muestra, de -1 a 1. El chip es de un solo canal.
    pub fn muestra(&mut self) -> f64 {
        self.fase += self.por_muestra;
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            self.ciclo();
        }
        // Cinco canales de 8 bits con signo: el tope de todos juntos es 640.
        let m = self.suma as f64 / self.cuantos.max(1) as f64 / 640.0;
        self.suma = 0;
        self.cuantos = 0;
        m.clamp(-1.0, 1.0)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Deja un canal con una onda cuadrada y su periodo.
    fn cuadrada(s: &mut Scc, canal: u8, periodo: u16) {
        for n in 0..32u8 {
            s.escribir(0, canal * 32 + n, if n < 16 { 100 } else { 0x9C });
        }
        s.escribir(1, canal * 2, (periodo & 0xFF) as u8);
        s.escribir(1, canal * 2 + 1, (periodo >> 8) as u8);
        s.escribir(2, canal, 15);
        s.escribir(3, 0, 1 << canal);
    }

    fn frecuencia(v: &[f64]) -> f64 {
        let media = v.iter().sum::<f64>() / v.len() as f64;
        let cruces = v.windows(2).filter(|w| w[0] <= media && w[1] > media).count();
        cruces as f64 * HZ as f64 / v.len() as f64
    }

    #[test]
    fn una_onda_suena_al_tono_que_dice_su_periodo() {
        // 3579545 / (32 x (255 + 1)) = 437 Hz.
        let mut s = Scc::nuevo(3_579_545);
        cuadrada(&mut s, 0, 255);
        let v: Vec<f64> = (0..HZ as usize / 2).map(|_| s.muestra()).collect();
        let f = frecuencia(&v);
        assert!((f - 437.0).abs() < 5.0, "{f} Hz");
        // Al doble de periodo, la mitad de tono.
        let mut s = Scc::nuevo(3_579_545);
        cuadrada(&mut s, 0, 511);
        let v: Vec<f64> = (0..HZ as usize / 2).map(|_| s.muestra()).collect();
        let f = frecuencia(&v);
        assert!((f - 218.5).abs() < 4.0, "{f} Hz");
    }

    #[test]
    fn el_volumen_es_lineal() {
        let pico = |vol: u8| {
            let mut s = Scc::nuevo(3_579_545);
            cuadrada(&mut s, 0, 255);
            s.escribir(2, 0, vol);
            let v: Vec<f64> = (0..HZ as usize / 4).map(|_| s.muestra()).collect();
            v.iter().map(|x| x.abs()).fold(0.0, f64::max)
        };
        let entero = pico(15);
        let medio = pico(7);
        assert!(entero > 0.05, "{entero}");
        // Siete de quince es casi la mitad.
        assert!((medio / entero - 7.0 / 15.0).abs() < 0.1, "{entero} y {medio}");
        assert_eq!(pico(0), 0.0, "sin volumen no suena");
    }

    #[test]
    fn un_canal_apagado_no_suena() {
        let mut s = Scc::nuevo(3_579_545);
        cuadrada(&mut s, 0, 255);
        s.escribir(3, 0, 0);
        let v: Vec<f64> = (0..1000).map(|_| s.muestra()).collect();
        assert!(v.iter().all(|x| *x == 0.0));
    }

    #[test]
    fn un_periodo_de_ocho_o_menos_para_el_canal() {
        let mut s = Scc::nuevo(3_579_545);
        cuadrada(&mut s, 0, 8);
        let v: Vec<f64> = (0..2000).map(|_| s.muestra()).collect();
        // Se queda clavado en la primera muestra de la onda.
        assert!(v.windows(2).all(|w| (w[0] - w[1]).abs() < 1e-12), "no tendria que moverse");
    }

    #[test]
    fn el_cuarto_y_el_quinto_canal_comparten_la_onda() {
        let mut s = Scc::nuevo(3_579_545);
        for n in 0..32u8 {
            s.escribir(0, 3 * 32 + n, (n as i8 - 16) as u8);
        }
        assert_eq!(s.onda[3], s.onda[4], "la onda del cuarto vale tambien para el quinto");
        // Pero el SCC+ puede darle otra al quinto.
        s.escribir(4, 0, 100);
        assert_eq!(s.onda[4][0], 100);
        assert_eq!(s.onda[3][0], (0i8 - 16) as i8);
    }

    #[test]
    fn el_registro_de_pruebas_tapa_las_escrituras() {
        let mut s = Scc::nuevo(3_579_545);
        s.escribir(5, 0, 0x40); // con el bit 6 no se escriben las ondas
        s.escribir(0, 0, 77);
        assert_eq!(s.onda[0][0], 0);
        s.escribir(5, 0, 0);
        s.escribir(0, 0, 77);
        assert_eq!(s.onda[0][0], 77);
    }

    #[test]
    fn los_cinco_canales_se_suman() {
        let mut s = Scc::nuevo(3_579_545);
        for c in 0..5u8 {
            cuadrada(&mut s, c, 255);
        }
        s.escribir(3, 0, 0x1F);
        let v: Vec<f64> = (0..HZ as usize / 4).map(|_| s.muestra()).collect();
        let pico = v.iter().map(|x| x.abs()).fold(0.0, f64::max);
        let mut uno = Scc::nuevo(3_579_545);
        cuadrada(&mut uno, 0, 255);
        let v1: Vec<f64> = (0..HZ as usize / 4).map(|_| uno.muestra()).collect();
        let pico1 = v1.iter().map(|x| x.abs()).fold(0.0, f64::max);
        assert!(pico > pico1 * 4.0, "cinco canales tienen que sonar mas: {pico1} y {pico}");
    }
}
