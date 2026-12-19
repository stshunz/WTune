//! El PWM del 32X: el conversor de sonido de la Sega 32X.
//!
//! No es un chip con canales ni con tabla de ondas: es un modulador de ancho
//! de pulso. Se le dice cada cuantos ciclos de reloj dura un pulso (el
//! registro de ciclo) y luego se le van dando anchos de pulso de 12 bits, uno
//! por lado; el altavoz hace la media, asi que el ancho es el valor de la
//! muestra y la mitad del ciclo es el silencio.
//!
//! De ahi salen dos cosas: la frecuencia de muestreo es el reloj entre el
//! ciclo (los juegos suelen poner algo entre 22 y 32 kHz), y el valor de una
//! muestra hay que contarlo desde la mitad del ciclo, no desde cero.
//!
//! En un VGM llega con la orden 0xB2: el medio byte de arriba del primer byte
//! es el registro y los otros doce bits el valor.

use crate::HZ;

/// Los registros: control, ciclo, izquierda, derecha y los dos a la vez.
pub const CONTROL: u8 = 0;
pub const CICLO: u8 = 1;
pub const IZQUIERDA: u8 = 2;
pub const DERECHA: u8 = 3;
pub const MONO: u8 = 4;

#[derive(Clone)]
pub struct Pwm {
    reloj: u32,
    control: u16,
    ciclo: u16,
    ancho: (u16, u16),
    fase: f64,
    ultima: (f64, f64),
}

impl Pwm {
    pub fn nuevo(reloj: u32) -> Pwm {
        Pwm {
            reloj,
            control: 0,
            ciclo: 0,
            ancho: (0, 0),
            fase: 0.0,
            ultima: (0.0, 0.0),
        }
    }

    /// Escribe un registro con su valor de 12 bits.
    pub fn escribir(&mut self, reg: u8, v: u16) {
        let v = v & 0x0FFF;
        match reg & 0x0F {
            CONTROL => self.control = v,
            CICLO => self.ciclo = v,
            IZQUIERDA => self.ancho.0 = v,
            DERECHA => self.ancho.1 = v,
            MONO => self.ancho = (v, v),
            _ => {}
        }
    }

    /// Cuantas muestras por segundo saca con el ciclo que tiene puesto.
    pub fn hz(&self) -> f64 {
        if self.ciclo == 0 {
            0.0
        } else {
            self.reloj as f64 / self.ciclo as f64
        }
    }

    /// Pasa un ancho de pulso a un valor de -1 a 1, contando desde la mitad
    /// del ciclo.
    fn valor(&self, ancho: u16, modo: u16) -> f64 {
        if modo == 0 || self.ciclo == 0 {
            return 0.0;
        }
        let medio = self.ciclo as f64 / 2.0;
        ((ancho as f64 - medio) / medio).clamp(-1.0, 1.0)
    }

    /// La siguiente muestra, de -1 a 1 en cada lado.
    pub fn muestra(&mut self) -> (f64, f64) {
        let hz = self.hz();
        if hz <= 0.0 {
            return (0.0, 0.0);
        }
        self.fase += hz / HZ as f64;
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            // Los dos medios bytes de abajo del control dicen que sale por
            // cada lado; a cero, ese lado esta callado.
            let izq = self.valor(self.ancho.0, self.control & 3);
            let der = self.valor(self.ancho.1, (self.control >> 2) & 3);
            self.ultima = (izq, der);
        }
        self.ultima
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// El reloj del 32X.
    const RELOJ: u32 = 23_011_361;

    fn montar(ciclo: u16) -> Pwm {
        let mut p = Pwm::nuevo(RELOJ);
        p.escribir(CONTROL, 0x0005); // los dos lados sonando
        p.escribir(CICLO, ciclo);
        p
    }

    #[test]
    fn el_ciclo_dice_cuantas_muestras_saca() {
        // 23011361 / 1044 = 22042 Hz, que es lo que suelen poner los juegos.
        let p = montar(1044);
        assert!((p.hz() - 22042.0).abs() < 1.0, "{} Hz", p.hz());
        // Sin ciclo puesto no saca nada.
        let mut p = Pwm::nuevo(RELOJ);
        assert_eq!(p.hz(), 0.0);
        assert_eq!(p.muestra(), (0.0, 0.0));
    }

    #[test]
    fn la_mitad_del_ciclo_es_el_silencio() {
        let mut p = montar(1000);
        p.escribir(MONO, 500);
        let v: Vec<(f64, f64)> = (0..100).map(|_| p.muestra()).collect();
        assert!(v.iter().all(|x| x.0.abs() < 1e-9 && x.1.abs() < 1e-9), "{:?}", v[50]);
        // Y los extremos son los topes.
        p.escribir(MONO, 1000);
        let m = (0..10).map(|_| p.muestra()).last().unwrap();
        assert!((m.0 - 1.0).abs() < 1e-9, "{m:?}");
        p.escribir(MONO, 0);
        let m = (0..10).map(|_| p.muestra()).last().unwrap();
        assert!((m.0 + 1.0).abs() < 1e-9, "{m:?}");
    }

    #[test]
    fn cada_lado_va_por_su_cuenta() {
        let mut p = montar(1000);
        p.escribir(IZQUIERDA, 750);
        p.escribir(DERECHA, 250);
        let m = (0..10).map(|_| p.muestra()).last().unwrap();
        assert!((m.0 - 0.5).abs() < 1e-9 && (m.1 + 0.5).abs() < 1e-9, "{m:?}");
        // Con el control a cero, callado.
        p.escribir(CONTROL, 0);
        let m = (0..10).map(|_| p.muestra()).last().unwrap();
        assert_eq!(m, (0.0, 0.0));
    }

    #[test]
    fn una_onda_cuadrada_suena_a_su_tono() {
        // Se le dan muestras alternas arriba y abajo a 22 kHz: sale una
        // cuadrada de 11 kHz. Como la salida va a 44100, se mira que cambie
        // de signo al menos la mitad de las veces que deberia.
        let mut p = montar(1044);
        let mut arriba = true;
        let mut v: Vec<f64> = Vec::new();
        // El chip va a 22 kHz y la salida a 44100: se le da un ancho nuevo
        // cada dos muestras de salida, que es como llega en un VGM.
        for n in 0..HZ as usize / 4 {
            if n % 2 == 0 {
                p.escribir(MONO, if arriba { 1000 } else { 44 });
                arriba = !arriba;
            }
            v.push(p.muestra().0);
        }
        let cambios = v.windows(2).filter(|w| w[0] * w[1] < 0.0).count();
        assert!(cambios > 1000, "tendria que ir cambiando de signo: {cambios}");
        assert!(v.iter().any(|x| *x > 0.8) && v.iter().any(|x| *x < -0.8));
    }
}
