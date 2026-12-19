//! El formato GYM: lo que un juego de Mega Drive le fue escribiendo a sus
//! dos chips de sonido, cuadro a cuadro (60 por segundo). Lo sacaban los
//! primeros emuladores de la consola (Genecyst, Gens).
//!
//! Son ordenes de un byte: 0x00 espera un cuadro; 0x01 y 0x02, con un
//! registro y un valor, escriben en cada mitad del YM2612; 0x03, con un
//! valor, escribe en el SN76489. Puede llevar delante una cabecera `GYMX`
//! de 428 bytes con el titulo, el juego, el cuadro donde da la vuelta y, si
//! viene comprimido con zlib, lo que ocupa.

use crate::sn76489::Sn76489;
use crate::ym2612::Ym2612;
use crate::{a_i16, inflate, Cancion, Fallo, Ficha, Remuestreo, HZ};

const RELOJ_YM: u32 = 7_670_453;
const RELOJ_SN: u32 = 3_579_545;
/// Muestras por cuadro.
const CUADRO: u32 = HZ / 60;

/// Cuantos bytes ocupa la orden que empieza en `d[0]`, o nada si no es una
/// orden de GYM.
fn largo_de(d: &[u8]) -> Option<usize> {
    match d.first()? {
        0 => Some(1),
        1 | 2 => Some(3),
        3 => Some(2),
        _ => None,
    }
}

/// Un GYM sin cabecera no tiene marca: se reconoce porque todo el principio
/// son ordenes validas, con esperas y escrituras al YM2612 de verdad.
pub fn es_gym(d: &[u8]) -> bool {
    if d.starts_with(b"GYMX") {
        return d.len() > 428;
    }
    let (mut pos, mut esperas, mut escrituras) = (0, 0, 0);
    for _ in 0..4000 {
        let Some(n) = d.get(pos..).and_then(largo_de) else { break };
        if pos + n > d.len() {
            break;
        }
        match d[pos] {
            0 => esperas += 1,
            // Los registros del YM2612 van de 0x21 a 0xB7.
            1 | 2 if !(0x21..=0xB7).contains(&d[pos + 1]) => return false,
            1 | 2 => escrituras += 1,
            _ => {}
        }
        pos += n;
    }
    // O se ha leido todo el fichero, o un buen trozo sin tropezar.
    (pos >= d.len() || pos > 2000) && esperas >= 4 && escrituras >= 16
}

pub struct Gym {
    datos: Vec<u8>,
    pos: usize,
    bucle: Option<usize>,
    ym: Ym2612,
    sn: Sn76489,
    rem_sn: Remuestreo,
    espera: u32,
    acabada: bool,
    ficha: Ficha,
}

impl Gym {
    pub fn abrir(d: &[u8]) -> Result<Gym, Fallo> {
        if !es_gym(d) {
            return Err(Fallo::Desconocido);
        }
        let mut ficha = Ficha { formato: "GYM (YM2612 + SN76489)".into(), sistema: "Sega Mega Drive".into(), ..Default::default() };
        let mut cuadro_de_vuelta = 0usize;
        let datos = if d.starts_with(b"GYMX") {
            let texto = |i: usize| d[i..i + 32].iter().take_while(|b| **b != 0).map(|b| *b as char).collect::<String>().trim().to_string();
            ficha.titulo = texto(4);
            ficha.juego = texto(36);
            let le32 = |i: usize| u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
            cuadro_de_vuelta = le32(420);
            if le32(424) != 0 {
                inflate::inflate_zlib(&d[428..], 64 << 20).map_err(|e| Fallo::Roto(format!("zlib: {e}")))?
            } else {
                d[428..].to_vec()
            }
        } else {
            d.to_vec()
        };
        // Lo que dura y donde da la vuelta se sacan recorriendolo una vez.
        let (mut pos, mut cuadros, mut bucle) = (0, 0usize, None);
        while let Some(n) = datos.get(pos..).and_then(largo_de) {
            if datos[pos] == 0 {
                cuadros += 1;
                if cuadro_de_vuelta > 0 && cuadros == cuadro_de_vuelta {
                    bucle = Some(pos + 1);
                }
            }
            pos += n;
        }
        if cuadros == 0 {
            return Err(Fallo::Roto("no trae ni un cuadro de musica".into()));
        }
        ficha.muestras = Some(cuadros as u64 * CUADRO as u64);
        ficha.en_bucle = bucle.is_some();
        Ok(Gym {
            datos,
            pos: 0,
            bucle,
            ym: Ym2612::nuevo(RELOJ_YM),
            sn: Sn76489::nuevo(),
            rem_sn: Remuestreo::nuevo(RELOJ_SN as f64 / 16.0),
            espera: 0,
            acabada: false,
            ficha,
        })
    }

    fn hasta_la_espera(&mut self) {
        while let Some(n) = self.datos.get(self.pos..).and_then(largo_de) {
            let d = &self.datos[self.pos..];
            if d.len() < n {
                break;
            }
            self.pos += n;
            match d[0] {
                0 => {
                    self.espera = CUADRO;
                    return;
                }
                1 => self.ym.escribir(0, d[1], d[2]),
                2 => self.ym.escribir(1, d[1], d[2]),
                _ => self.sn.escribir(d[1]),
            }
        }
        self.acabada = true;
    }
}

impl Cancion for Gym {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let mut hechos = 0;
        while hechos < pares {
            if self.espera == 0 {
                if self.acabada {
                    break;
                }
                self.hasta_la_espera();
                if self.espera == 0 {
                    continue;
                }
            }
            let (l, r) = self.ym.muestra();
            let sn = loop {
                let v = self.sn.paso();
                if let Some((m, _)) = self.rem_sn.paso(v, v) {
                    break m;
                }
            };
            salida[hechos * 2] = a_i16(l + sn * 0.5);
            salida[hechos * 2 + 1] = a_i16(r + sn * 0.5);
            hechos += 1;
            self.espera -= 1;
        }
        hechos
    }

    fn reiniciar(&mut self) {
        self.pos = 0;
        self.espera = 0;
        self.acabada = false;
        self.ym = Ym2612::nuevo(RELOJ_YM);
        self.sn = Sn76489::nuevo();
        self.rem_sn = Remuestreo::nuevo(RELOJ_SN as f64 / 16.0);
    }

    fn al_bucle(&mut self) -> bool {
        match self.bucle {
            Some(p) => {
                self.pos = p;
                self.acabada = false;
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Un GYM sin cabecera: un seno de 440 Hz en el canal 1 del YM2612
    /// durante 60 cuadros (un segundo).
    pub fn gym_de_prueba() -> Vec<u8> {
        let mut d = Vec::new();
        for (r, v) in [
            (0xB0u8, 0x07u8),
            (0xB4, 0xC0),
            (0x40, 0x7F),
            (0x44, 0x7F),
            (0x48, 0x7F),
            (0x3C, 0x01),
            (0x4C, 0x00),
            (0x5C, 0x1F),
            (0x6C, 0x00),
            (0x7C, 0x00),
            (0x8C, 0x0F),
            (0xA4, (4 << 3) | 4),
            (0xA0, 0x3B),
            (0x28, 0x00),
            (0x28, 0xF0),
            (0x30, 0x00),
        ] {
            d.extend_from_slice(&[1, r, v]);
        }
        d.extend_from_slice(&[3, 0x9F]);
        d.extend(std::iter::repeat(0).take(60));
        d
    }

    #[test]
    fn un_gym_pelado_y_uno_con_cabecera() {
        let pelado = gym_de_prueba();
        let mut c = crate::abrir(&pelado).unwrap();
        assert_eq!((c.ficha().formato.as_str(), c.ficha().muestras), ("GYM (YM2612 + SN76489)", Some(44100)));
        let mut s = vec![0i16; 100_000];
        assert_eq!(c.tocar(&mut s), 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[..88200], 0);
        assert!((hz - 440.1).abs() < 2.0, "{hz} Hz");
        // Con su cabecera GYMX: titulo, juego y vuelta en el cuadro 30.
        let mut d = b"GYMX".to_vec();
        d.resize(428, 0);
        d[4..11].copy_from_slice(b"Un tema");
        d[36..44].copy_from_slice(b"Un juego");
        d[420..424].copy_from_slice(&30u32.to_le_bytes());
        d.extend_from_slice(&pelado);
        let mut c = crate::abrir(&d).unwrap();
        let f = c.ficha().clone();
        assert_eq!((f.titulo.as_str(), f.juego.as_str(), f.en_bucle), ("Un tema", "Un juego", true));
        assert_eq!(c.tocar(&mut s), 44100);
        assert!(c.al_bucle());
        assert_eq!(c.tocar(&mut s), 22050);
        // Otra cosa que empiece por ceros no es un GYM.
        assert!(!es_gym(&[0u8; 5000]));
        assert!(!es_gym(b"texto que no tiene nada que ver con la musica"));
    }
}
