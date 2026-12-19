//! El formato PSG: un volcado de lo que un programa le fue escribiendo al
//! AY-3-8910, cuadro a cuadro. Lo sacan los emuladores de Spectrum (es el
//! formato de grabacion de sonido de varios) y es el mas sencillo que hay.
//!
//! La cabecera son 16 bytes: `PSG`, 0x1A, la version y la frecuencia de
//! cuadro (0 quiere decir 50 Hz). Detras, las ordenes:
//!
//!   * 0x00 a 0x0F, valor: escribir ese registro;
//!   * 0xFF: fin del cuadro (esperar a la siguiente interrupcion);
//!   * 0xFE, n: esperar n x 4 cuadros;
//!   * 0xFD: fin de la musica.
//!
//! Los registros de mas alla del 15 (puertos de otros aparatos que algunos
//! volcados traen) se leen con su valor y se ignoran.

use crate::ay::{Ay, RELOJ_SPECTRUM};
use crate::{a_i16, Cancion, Fallo, Ficha, Remuestreo, HZ};

pub fn es_psg(datos: &[u8]) -> bool {
    datos.len() >= 16 && datos.starts_with(b"PSG\x1a")
}

pub struct Psg {
    datos: Vec<u8>,
    pos: usize,
    ay: Ay,
    remuestreo: Remuestreo,
    /// Pasos del chip por cuadro, y los que quedan del cuadro en curso.
    pasos_por_cuadro: u32,
    quedan: u64,
    acabada: bool,
    ficha: Ficha,
}

impl Psg {
    pub fn abrir(datos: &[u8]) -> Result<Psg, Fallo> {
        if !es_psg(datos) {
            return Err(Fallo::Desconocido);
        }
        let cuadros_hz = if datos[5] == 0 { 50 } else { datos[5] as u32 };
        let pasos_hz = RELOJ_SPECTRUM / 8;
        let pasos_por_cuadro = pasos_hz / cuadros_hz;
        // La duracion se saca recorriendo las ordenes una vez.
        let mut cuadros: u64 = 0;
        let mut i = 16;
        while i < datos.len() {
            match datos[i] {
                0xFF => {
                    cuadros += 1;
                    i += 1;
                }
                0xFE => {
                    let n = *datos.get(i + 1).ok_or_else(|| Fallo::Roto("una espera sin su cuenta".into()))?;
                    cuadros += n as u64 * 4;
                    i += 2;
                }
                0xFD => break,
                _ => {
                    if i + 1 >= datos.len() {
                        return Err(Fallo::Roto("un registro sin su valor al final".into()));
                    }
                    i += 2;
                }
            }
        }
        if cuadros == 0 {
            return Err(Fallo::Roto("no trae ni un cuadro de musica".into()));
        }
        Ok(Psg {
            datos: datos.to_vec(),
            pos: 16,
            ay: Ay::nuevo(),
            remuestreo: Remuestreo::nuevo(pasos_hz as f64),
            pasos_por_cuadro,
            quedan: 0,
            acabada: false,
            ficha: Ficha {
                formato: format!("PSG (AY-3-8910, {cuadros_hz} Hz)"),
                sistema: "ZX Spectrum / AY-3-8910".into(),
                muestras: Some(cuadros * HZ as u64 / cuadros_hz as u64),
                ..Default::default()
            },
        })
    }

    /// Ejecuta ordenes hasta el siguiente fin de cuadro.
    fn siguiente_cuadro(&mut self) {
        while self.pos < self.datos.len() {
            let orden = self.datos[self.pos];
            match orden {
                0xFF => {
                    self.pos += 1;
                    self.quedan = self.pasos_por_cuadro as u64;
                    return;
                }
                0xFE => {
                    let n = self.datos.get(self.pos + 1).copied().unwrap_or(0) as u64;
                    self.pos += 2;
                    if n > 0 {
                        self.quedan = self.pasos_por_cuadro as u64 * n * 4;
                        return;
                    }
                }
                0xFD => break,
                r => {
                    let v = self.datos.get(self.pos + 1).copied().unwrap_or(0);
                    self.pos += 2;
                    if r < 16 {
                        self.ay.escribir(r, v);
                    }
                }
            }
        }
        self.acabada = true;
    }
}

impl Cancion for Psg {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let mut hechos = 0;
        while hechos < pares {
            if self.quedan == 0 {
                if self.acabada {
                    break;
                }
                self.siguiente_cuadro();
                if self.quedan == 0 {
                    continue;
                }
            }
            self.quedan -= 1;
            let [a, b, c] = self.ay.paso();
            // Estereo ABC, el de los Spectrum con la salida separada: A a la
            // izquierda, C a la derecha y B en el centro. La cuenta deja el
            // maximo de los tres canales juntos por debajo de uno.
            let izq = (a + b * 0.7) / 2.4;
            let der = (c + b * 0.7) / 2.4;
            if let Some((l, r)) = self.remuestreo.paso(izq, der) {
                salida[hechos * 2] = a_i16(l);
                salida[hechos * 2 + 1] = a_i16(r);
                hechos += 1;
            }
        }
        hechos
    }

    fn reiniciar(&mut self) {
        self.pos = 16;
        self.ay = Ay::nuevo();
        self.remuestreo = Remuestreo::nuevo((RELOJ_SPECTRUM / 8) as f64);
        self.quedan = 0;
        self.acabada = false;
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::pruebas_comunes::frecuencia;

    fn psg(ordenes: &[u8]) -> Vec<u8> {
        let mut d = b"PSG\x1a".to_vec();
        d.extend_from_slice(&[0; 12]);
        d.extend_from_slice(ordenes);
        d
    }

    #[test]
    fn un_la_de_un_segundo() {
        // Tono de 440 Hz en el canal A durante 50 cuadros (un segundo), con
        // una espera larga (0xFE 12 = 48 cuadros) y dos sueltas.
        let d = psg(&[0, 252, 1, 0, 7, 0xFE, 8, 15, 0xFF, 0xFE, 12, 0xFF, 0xFD]);
        let mut c = Psg::abrir(&d).unwrap();
        assert_eq!(c.ficha().muestras, Some(HZ as u64));
        assert_eq!(c.ficha().segundos(), Some(1.0));
        let mut s = vec![0i16; HZ as usize * 2 + 2000];
        let n = c.tocar(&mut s);
        // Acaba sola al segundo (con el redondeo de un cuadro como mucho).
        assert!((n as i64 - HZ as i64).abs() < 900, "{n} muestras");
        let f = frecuencia(&s[..n * 2], 0);
        assert!((f - 439.8).abs() < 1.5, "{f} Hz");
        // El canal A va a la izquierda: por la derecha, silencio.
        assert!(s[..n * 2].chunks_exact(2).all(|p| p[1] == 0));
        // Y empezando otra vez suena lo mismo.
        c.reiniciar();
        let mut otra = vec![0i16; s.len()];
        assert_eq!(c.tocar(&mut otra), n);
        assert!(otra == s, "la segunda vez no suena igual");
    }

    #[test]
    fn lo_que_no_vale_se_dice() {
        assert!(matches!(Psg::abrir(b"otra cosa, no un psg"), Err(Fallo::Desconocido)));
        assert!(matches!(Psg::abrir(&psg(&[0xFD])), Err(Fallo::Roto(_))));
        assert!(matches!(Psg::abrir(&psg(&[0xFF, 0])), Err(Fallo::Roto(_))));
        // Un registro de mas alla del 15 se salta con su valor.
        let mut c = Psg::abrir(&psg(&[0x20, 0x99, 0, 100, 0xFF])).unwrap();
        let mut s = vec![0i16; 4000];
        assert!(c.tocar(&mut s) > 0);
        assert_eq!(c.ay.reg[0], 100);
    }
}
