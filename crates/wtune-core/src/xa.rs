//! Los `.xa` de PlayStation: musica grabada tal como va en el CD del juego
//! («CD-ROM XA»). El disco guarda el sonido en sectores de 2352 bytes, y
//! cada sector lleva 18 grupos de 128 bytes de ADPCM (el mismo de las
//! muestras de la consola, con otra manera de empaquetarlo): en cada grupo,
//! ocho tiras de 28 muestras de 4 bits, que en estereo se reparten por
//! turnos entre los dos lados.
//!
//! El fichero es una copia de esos sectores, casi siempre con una cabecera
//! `RIFF`/`CDXA` delante. Cada sector dice de que fichero y canal del disco
//! es (en un disco van varias canciones intercaladas), si es estereo y a
//! que frecuencia va: 37800 Hz o la mitad. Si el fichero trae varios
//! canales mezclados, se toca el del primer sector de sonido.

use crate::mib::FILTROS;
use crate::{Cancion, Fallo, Ficha, HZ};

const SINCRONIA: [u8; 12] = [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0];
const SECTOR: usize = 2352;

/// Donde empiezan los sectores, si el fichero es de estos.
fn inicio(d: &[u8]) -> Option<usize> {
    let en = if d.len() > 44 && d.starts_with(b"RIFF") && &d[8..12] == b"CDXA" { 44 } else { 0 };
    (d.len() >= en + SECTOR && d[en..en + 12] == SINCRONIA && d[en + 15] == 2).then_some(en)
}

pub fn es_xa(d: &[u8]) -> bool {
    inicio(d).is_some()
}

pub struct Xa {
    datos: Vec<u8>,
    /// Donde esta cada sector de sonido de la cancion.
    sectores: Vec<usize>,
    estereo: bool,
    hz: u32,
    /// El sector que toca y sus muestras, ya descomprimidas (por pares si
    /// es estereo).
    pos: usize,
    buf: Vec<(i16, i16)>,
    dadas: usize,
    previas: [(i32, i32); 2],
    /// El paso a la frecuencia de salida.
    fase: f64,
    anterior: (i16, i16),
    actual: (i16, i16),
    acabado: bool,
    ficha: Ficha,
}

impl Xa {
    pub fn abrir(d: &[u8]) -> Result<Xa, Fallo> {
        let en = inicio(d).ok_or(Fallo::Desconocido)?;
        // Los sectores de sonido (el bit 2 del submodo) del primer fichero
        // y canal que aparezcan.
        let mut cual: Option<(u8, u8, u8)> = None;
        let mut sectores = Vec::new();
        for (n, s) in d[en..].chunks_exact(SECTOR).enumerate() {
            if s[..12] != SINCRONIA || s[18] & 0x04 == 0 {
                continue;
            }
            let este = (s[16], s[17], s[19]);
            if *cual.get_or_insert(este) == este {
                sectores.push(en + n * SECTOR);
            }
        }
        let (_, _, codigo) = cual.ok_or_else(|| Fallo::Roto("no trae ningun sector de sonido".into()))?;
        if codigo & 0x30 != 0 {
            return Err(Fallo::SinHacer("XA con muestras de 8 bits".into()));
        }
        let (estereo, hz) = (codigo & 1 != 0, if codigo & 0x04 != 0 { 18900 } else { 37800 });
        let por_sector = if estereo { 2016 } else { 4032 };
        let ficha = Ficha {
            formato: format!("XA (ADPCM de CD de PlayStation, {hz} Hz, {})", if estereo { "estereo" } else { "mono" }),
            sistema: "PlayStation".into(),
            muestras: Some(sectores.len() as u64 * por_sector * HZ as u64 / hz as u64),
            ..Default::default()
        };
        Ok(Xa { datos: d.to_vec(), sectores, estereo, hz, pos: 0, buf: Vec::new(), dadas: 0, previas: [(0, 0); 2], fase: 1.0, anterior: (0, 0), actual: (0, 0), acabado: false, ficha })
    }

    /// Descomprime el sector siguiente.
    fn sector(&mut self) -> bool {
        let Some(en) = self.sectores.get(self.pos).copied() else { return false };
        self.pos += 1;
        self.buf.clear();
        self.dadas = 0;
        for g in 0..18 {
            let grupo = &self.datos[en + 24 + g * 128..en + 24 + (g + 1) * 128];
            // Ocho tiras; sus parametros van en los bytes 4 a 7 y 12 a 15.
            let mut tiras = [[0i16; 28]; 8];
            for (u, tira) in tiras.iter_mut().enumerate() {
                let p = grupo[4 + (u & 3) + (u >> 2) * 8];
                let despl = (p & 15) as u32;
                let (f0, f1) = FILTROS[((p >> 4) & 3) as usize];
                let canal = if self.estereo { u & 1 } else { 0 };
                let previas = &mut self.previas[canal];
                for (s, m) in tira.iter_mut().enumerate() {
                    let nibble = (grupo[16 + s * 4 + u / 2] >> ((u & 1) * 4)) & 15;
                    let mut v = if despl <= 12 { (((nibble as i32) << 28) >> 16) >> despl } else { 0 };
                    v += (previas.0 * f0 + previas.1 * f1 + 32) >> 6;
                    v = v.clamp(-32768, 32767);
                    previas.1 = previas.0;
                    previas.0 = v;
                    *m = v as i16;
                }
            }
            if self.estereo {
                for par in 0..4 {
                    for s in 0..28 {
                        self.buf.push((tiras[par * 2][s], tiras[par * 2 + 1][s]));
                    }
                }
            } else {
                for tira in &tiras {
                    self.buf.extend(tira.iter().map(|m| (*m, *m)));
                }
            }
        }
        true
    }

    fn siguiente(&mut self) -> Option<(i16, i16)> {
        if self.dadas >= self.buf.len() && !self.sector() {
            return None;
        }
        self.dadas += 1;
        Some(self.buf[self.dadas - 1])
    }
}

impl Cancion for Xa {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let paso = self.hz as f64 / HZ as f64;
        let mut hechos = 0;
        while hechos < pares && !self.acabado {
            while self.fase >= 1.0 {
                self.fase -= 1.0;
                self.anterior = self.actual;
                match self.siguiente() {
                    Some(m) => self.actual = m,
                    None => {
                        self.acabado = true;
                        break;
                    }
                }
            }
            if self.acabado {
                break;
            }
            // Entre muestra y muestra, en linea recta.
            let entre = |a: i16, b: i16| (a as f64 + (b as f64 - a as f64) * self.fase) as i16;
            salida[hechos * 2] = entre(self.anterior.0, self.actual.0);
            salida[hechos * 2 + 1] = entre(self.anterior.1, self.actual.1);
            hechos += 1;
            self.fase += paso;
        }
        hechos
    }

    fn reiniciar(&mut self) {
        self.pos = 0;
        self.buf.clear();
        self.dadas = 0;
        self.previas = [(0, 0); 2];
        self.fase = 1.0;
        self.anterior = (0, 0);
        self.actual = (0, 0);
        self.acabado = false;
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Un `.xa` de 20 sectores en estereo a 37800 Hz: por la izquierda una
    /// onda cuadrada de 28 muestras por ciclo (1350 Hz) y por la derecha de
    /// 14 (2700 Hz). Entre medias, un sector de otro canal del disco, que
    /// no tiene que sonar.
    pub fn xa_de_prueba() -> Vec<u8> {
        let mut d = b"RIFF\0\0\0\0CDXAfmt \x10\0\0\0".to_vec();
        d.resize(36, 0);
        d.extend_from_slice(b"data\0\0\0\0");
        for n in 0..21 {
            let mut s = SINCRONIA.to_vec();
            s.extend_from_slice(&[0, 2, n as u8, 2]);
            let ajeno = n == 5;
            // Fichero, canal, submodo (sonido, forma 2, tiempo real) y
            // codigo (estereo, 37800 Hz, 4 bits), dos veces.
            let sub = [1, if ajeno { 3 } else { 0 }, 0x64, 0x01];
            s.extend_from_slice(&sub);
            s.extend_from_slice(&sub);
            for _ in 0..18 {
                // Sin filtro ni desplazamiento: el 4 vale 16384.
                let mut g = vec![0u8; 16];
                for m in 0..28 {
                    let izq = if ajeno { 7 } else if m < 14 { 4 } else { 0xC };
                    let der = if ajeno { 7 } else if (m / 7) % 2 == 0 { 4 } else { 0xC };
                    g.extend_from_slice(&[izq | (der << 4); 4]);
                }
                s.extend_from_slice(&g);
            }
            s.resize(SECTOR, 0);
            d.extend_from_slice(&s);
        }
        d
    }

    #[test]
    fn un_xa_se_descomprime_sector_a_sector_y_por_sus_dos_lados() {
        let mut c = crate::abrir(&xa_de_prueba()).unwrap();
        let f = c.ficha().clone();
        assert_eq!(f.formato, "XA (ADPCM de CD de PlayStation, 37800 Hz, estereo)");
        // 20 sectores de 2016 pares a 37800 Hz: 1,0667 s.
        assert_eq!(f.muestras, Some(20 * 2016 * 44100 / 37800));
        let mut s = vec![0i16; 44100 * 2 * 2];
        let n = c.tocar(&mut s);
        assert!((n as i64 - 47040).abs() <= 2, "{n}");
        let hz = crate::pruebas_comunes::frecuencia(&s[200..n * 2], 0);
        assert!((hz - 1350.0).abs() < 6.0, "{hz} Hz");
        let hz = crate::pruebas_comunes::frecuencia(&s[200..n * 2], 1);
        assert!((hz - 2700.0).abs() < 12.0, "{hz} Hz");
        // El sector del otro canal (todo a 28672) no ha sonado.
        assert!(s[..n * 2].iter().all(|v| v.abs() <= 16384));
        // Desde el principio suena igual.
        let antes = s[..n * 2].to_vec();
        c.reiniciar();
        assert_eq!(c.tocar(&mut s), n);
        assert!(s[..n * 2] == antes[..]);
    }
}
