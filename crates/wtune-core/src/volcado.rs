//! Canciones que son un volcado de los registros del AY-3-8910 / YM2149,
//! cuadro a cuadro: `.ym` (Atari ST, y lo que se ha pasado a ese formato de
//! Amstrad CPC y Spectrum) y `.vtx` (Vortex). Los dos vienen comprimidos con
//! LHA `-lh5-` y guardan los registros «por columnas»: primero el registro 0
//! de todos los cuadros, luego el 1, y asi.
//!
//! `.ym` (formato de Arnaud Carre, el de ST-Sound):
//!   * `YM2!`, `YM3!`: 14 registros por cuadro, 50 Hz, reloj de 2 MHz;
//!     `YM3b` lleva al final el cuadro donde da la vuelta.
//!   * `YM4!`, `YM5!`, `YM6!`: cabecera `LeOnArD!` con el numero de cuadros,
//!     el reloj, los cuadros por segundo, el cuadro de vuelta y titulo,
//!     autor y comentario; 16 registros por cuadro. Los efectos especiales
//!     de estos (muestras «digidrum», SID, que van en los bits altos de
//!     algunos registros) no se tocan: suena la musica sin ellos.
//!
//! `.vtx`: `ay` o `ym`, modo de estereo, cuadro de vuelta, reloj, cuadros por
//! segundo, ano, tamano descomprimido, cinco textos (titulo, autor, de donde
//! sale, programa, comentario) y los datos en `-lh5-` sin cabecera de LHA.
//!
//! `.fym` (el de Fuse y de los conversores de Spectrum): el fichero entero va
//! comprimido con zlib, y dentro trae donde empiezan los datos, cuantos
//! cuadros son, el cuadro de vuelta, el reloj, los cuadros por segundo, el
//! titulo y el autor, y los 14 registros por columnas.
//!
//! En todos, un 0xFF en el registro 13 quiere decir «no tocar la envolvente»
//! (escribirla la volveria a arrancar).

use crate::ay::Ay;
use crate::{a_i16, lha, Cancion, Fallo, Ficha, Remuestreo, HZ};

pub struct Volcado {
    /// Los cuadros, ya puestos por filas: 14 registros cada uno.
    cuadros: Vec<[u8; 14]>,
    reloj: u32,
    /// Pasos del chip por cuadro (no siempre un numero entero) y lo que
    /// sobra de un cuadro para el siguiente.
    pasos_por_cuadro: f64,
    sobra: f64,
    bucle: Option<usize>,
    /// Con los tres canales al centro (mono) o repartidos A-B-C.
    mono: bool,
    pos: usize,
    quedan: u32,
    acabada: bool,
    ay: Ay,
    remuestreo: Remuestreo,
    ficha: Ficha,
}

fn u32be(d: &[u8], i: usize) -> u32 {
    d.get(i..i + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0)
}
fn u16be(d: &[u8], i: usize) -> u32 {
    d.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]) as u32).unwrap_or(0)
}

/// Una cadena acabada en cero a partir de `i`. Devuelve el texto (en
/// Latin-1, que es como vienen) y donde sigue.
fn cadena(d: &[u8], i: usize) -> (String, usize) {
    let fin = d[i.min(d.len())..].iter().position(|b| *b == 0).map(|p| i + p).unwrap_or(d.len());
    let texto: String = d[i.min(d.len())..fin].iter().map(|b| *b as char).collect();
    (texto.trim().to_string(), (fin + 1).min(d.len()))
}

/// El reloj del AY del Amstrad CPC.
const RELOJ_CPC: u32 = 1_000_000;

/// Si es un `.ayc`: catorce flujos, cada uno con un bufer de 256 o de 1024
/// bytes y un sitio que va detras del anterior, y seis bytes a 0xFF.
pub fn es_ayc(d: &[u8]) -> bool {
    if d.len() <= 50 || d[0x2C..0x32] != [0xFF; 6] {
        return false;
    }
    let mut antes = 50usize;
    for r in 0..14 {
        if d[2 + r * 3] != 1 && d[2 + r * 3] != 4 {
            return false;
        }
        let desde = u16::from_le_bytes([d[3 + r * 3], d[4 + r * 3]]) as usize + r * 3 + 4;
        if desde < antes || desde >= d.len() {
            return false;
        }
        antes = desde;
    }
    true
}

/// Deshace la compresion de un flujo del `.ayc`: devuelve sus `cuantos`
/// valores, uno por cuadro.
fn descomprimir_ayc(d: &[u8], desde: usize, tam_hi: usize, cuantos: usize) -> Option<Vec<u8>> {
    let tam = tam_hi << 8;
    let mut buf = vec![0u8; tam];
    let (mut cursor, mut quedan, mut marcas) = (0usize, cuantos, 0x40u32);
    let mut pos = desde;
    let mut salida = Vec::with_capacity(cuantos);
    let leer = |pos: &mut usize| -> Option<u8> {
        let v = d.get(*pos).copied();
        *pos += 1;
        v
    };
    while quedan > 0 {
        marcas <<= 1;
        if marcas & 0xFF == 0 {
            marcas = (leer(&mut pos)? as u32) << 1 | 1;
        }
        if marcas & 0x100 != 0 {
            // Un trozo repetido de mas atras.
            marcas &= 0xFF;
            let b = leer(&mut pos)?;
            let cuenta = if b == 0 { 256 } else { 256 - b as usize };
            let mut origen = leer(&mut pos)? as usize;
            if tam_hi != 1 {
                origen |= 256 * leer(&mut pos)? as usize;
            }
            if cuenta > quedan || origen >= tam {
                return None;
            }
            quedan -= cuenta;
            for _ in 0..cuenta {
                buf[cursor] = buf[origen];
                salida.push(buf[cursor]);
                cursor = if cursor + 1 >= tam { 0 } else { cursor + 1 };
                origen = if origen + 1 >= tam { 0 } else { origen + 1 };
            }
        } else {
            // Un byte tal cual.
            quedan -= 1;
            let v = leer(&mut pos)?;
            buf[cursor] = v;
            salida.push(v);
            cursor = if cursor + 1 >= tam { 0 } else { cursor + 1 };
        }
    }
    Some(salida)
}

/// Pasa `n` cuadros de `por_cuadro` registros a filas de 14.
fn a_filas(d: &[u8], n: usize, por_cuadro: usize, por_columnas: bool) -> Vec<[u8; 14]> {
    (0..n)
        .map(|c| {
            let mut fila = [0u8; 14];
            for (r, v) in fila.iter_mut().enumerate() {
                *v = if por_columnas { d[r * n + c] } else { d[c * por_cuadro + r] };
            }
            fila
        })
        .collect()
}

pub fn es_ym(d: &[u8]) -> bool {
    d.len() > 4 && &d[..2] == b"YM" && matches!(&d[2..4], b"2!" | b"3!" | b"3b" | b"4!" | b"5!" | b"6!")
}

/// Un `.vtx` no tiene una marca clara: `ay` o `ym` (en mayusculas en los de
/// la primera version del formato, que no llevan ano ni mas textos que el
/// titulo y el autor), un modo de
/// estereo valido y un reloj y unos cuadros por segundo con sentido.
pub fn es_vtx(d: &[u8]) -> bool {
    d.len() > 20
        && matches!(&d[..2], b"ay" | b"ym" | b"AY" | b"YM")
        && d[2] <= 6
        && (500_000..=4_000_000).contains(&u32::from_le_bytes([d[5], d[6], d[7], d[8]]))
        && (25..=100).contains(&d[9])
}

impl Volcado {
    fn nuevo(cuadros: Vec<[u8; 14]>, reloj: u32, hz_cuadro: u32, bucle: Option<usize>, mono: bool, mut ficha: Ficha) -> Result<Volcado, Fallo> {
        if cuadros.is_empty() {
            return Err(Fallo::Roto("no trae ni un cuadro de musica".into()));
        }
        if !(100_000..=8_000_000).contains(&reloj) || !(1..=1000).contains(&hz_cuadro) {
            return Err(Fallo::Roto(format!("un reloj de {reloj} Hz a {hz_cuadro} cuadros por segundo no tiene sentido")));
        }
        let bucle = bucle.filter(|b| *b < cuadros.len());
        ficha.muestras = Some(cuadros.len() as u64 * HZ as u64 / hz_cuadro as u64);
        ficha.en_bucle = bucle.is_some();
        Ok(Volcado {
            pasos_por_cuadro: reloj as f64 / 8.0 / hz_cuadro as f64,
            sobra: 0.0,
            cuadros,
            reloj,
            bucle,
            mono,
            pos: 0,
            quedan: 0,
            acabada: false,
            ay: Ay::nuevo(),
            remuestreo: Remuestreo::nuevo(reloj as f64 / 8.0),
            ficha,
        })
    }

    /// Abre un `.ym` ya descomprimido.
    pub fn abrir_ym(d: &[u8]) -> Result<Volcado, Fallo> {
        if !es_ym(d) {
            return Err(Fallo::Desconocido);
        }
        let version = d[2];
        if matches!(version, b'2' | b'3') {
            let con_vuelta = &d[2..4] == b"3b";
            let cuerpo = &d[4..d.len() - if con_vuelta { 4 } else { 0 }];
            let n = cuerpo.len() / 14;
            let bucle = con_vuelta.then(|| u32be(d, d.len() - 4) as usize);
            let ficha = Ficha { formato: format!("YM{} (YM2149)", version as char), sistema: "Atari ST".into(), ..Default::default() };
            return Volcado::nuevo(a_filas(cuerpo, n, 14, true), 2_000_000, 50, bucle, true, ficha);
        }
        if d.get(4..12) != Some(b"LeOnArD!") {
            return Err(Fallo::Roto("le falta la marca de la cabecera".into()));
        }
        let n = u32be(d, 12) as usize;
        let por_columnas = u32be(d, 16) & 1 != 0;
        let muestras = u16be(d, 20);
        let (reloj, hz, vuelta, mut pos) = if version == b'4' {
            (2_000_000, 50, u32be(d, 22), 26)
        } else {
            (u32be(d, 22), u16be(d, 26), u32be(d, 28), 34 + u16be(d, 32) as usize)
        };
        // Las muestras de los «digidrums»: se saltan.
        for _ in 0..muestras {
            pos = pos.saturating_add(4 + u32be(d, pos) as usize);
        }
        if pos >= d.len() {
            return Err(Fallo::Roto("la cabecera se sale del fichero".into()));
        }
        let (titulo, pos) = cadena(d, pos);
        let (autor, pos) = cadena(d, pos);
        let (_comentario, pos) = cadena(d, pos);
        let cuerpo = d.get(pos..).unwrap_or(&[]);
        if n == 0 || n > cuerpo.len() / 16 {
            return Err(Fallo::Roto(format!("dice que trae {n} cuadros y no caben en el fichero")));
        }
        let ficha = Ficha { formato: format!("YM{} (YM2149)", version as char), titulo, autor, sistema: "Atari ST".into(), ..Default::default() };
        Volcado::nuevo(a_filas(cuerpo, n, 16, por_columnas), reloj, hz, Some(vuelta as usize).filter(|v| *v > 0), true, ficha)
    }

    /// Abre un `.fym` ya descomprimido. Como no tiene marca, se comprueba
    /// que sus numeros cuadren con el tamano del fichero.
    /// Un `.ayc`: el volcado de registros del Amstrad CPC. Trae un flujo
    /// por registro, cada uno comprimido por su cuenta (bytes sueltos y
    /// trozos repetidos de mas atras, con un bufer que da la vuelta).
    ///
    /// Sigue lo que hace ZXTune (`formats/chiptune/aym/ayc.cpp`).
    pub fn abrir_ayc(d: &[u8]) -> Result<Volcado, Fallo> {
        if !es_ayc(d) {
            return Err(Fallo::Desconocido);
        }
        let cuantos = u16::from_le_bytes([d[0], d[1]]) as usize;
        if cuantos == 0 {
            return Err(Fallo::Roto("dice que no dura nada".into()));
        }
        let mut filas = vec![[0u8; 14]; cuantos];
        for r in 0..14 {
            let tam_hi = d[2 + r * 3] as usize;
            let desde = u16::from_le_bytes([d[3 + r * 3], d[4 + r * 3]]) as usize + r * 3 + 4;
            let columna = descomprimir_ayc(d, desde, tam_hi, cuantos).ok_or_else(|| Fallo::Roto(format!("el flujo del registro {r} esta roto")))?;
            for (f, v) in columna.iter().enumerate().take(cuantos) {
                filas[f][r] = *v;
            }
        }
        let ficha = Ficha { formato: "AYC (volcado de registros de Amstrad CPC)".into(), sistema: "Amstrad CPC / AY-3-8910".into(), ..Default::default() };
        crate::debug!("ayc", "{cuantos} cuadros");
        Volcado::nuevo(filas, RELOJ_CPC, 50, None, true, ficha)
    }

    pub fn abrir_fym(d: &[u8]) -> Result<Volcado, Fallo> {
        let le32 = |i: usize| d.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0);
        let (inicio, n, vuelta, reloj, hz) = (le32(0) as usize, le32(4) as usize, le32(8) as usize, le32(12), le32(16));
        if d.len() < 22 || inicio < 22 || inicio > d.len() || n == 0 || n.checked_mul(14) != Some(d.len() - inicio) {
            return Err(Fallo::Desconocido);
        }
        let (titulo, pos) = cadena(d, 20);
        let (autor, _) = cadena(d, pos);
        let ficha = Ficha { formato: "FYM (AY-3-8910)".into(), titulo, autor, sistema: "ZX Spectrum".into(), ..Default::default() };
        Volcado::nuevo(a_filas(&d[inicio..], n, 14, true), reloj, hz, Some(vuelta).filter(|v| *v > 0), false, ficha)
    }

    pub fn abrir_vtx(d: &[u8]) -> Result<Volcado, Fallo> {
        if !es_vtx(d) {
            return Err(Fallo::Desconocido);
        }
        let le32 = |i: usize| u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]);
        let chip = if d[0].eq_ignore_ascii_case(&b'y') { "YM2149" } else { "AY-3-8910" };
        let vuelta = u16::from_le_bytes([d[3], d[4]]) as usize;
        // El formato viejo (la marca en mayusculas) no lleva el ano ni los
        // tres ultimos textos.
        let viejo = d[0].is_ascii_uppercase();
        let (largo, textos) = if viejo { (le32(10) as usize, 14) } else { (le32(12) as usize, 16) };
        let (titulo, pos) = cadena(d, textos);
        let (autor, mut pos) = cadena(d, pos);
        let mut de_donde = String::new();
        if !viejo {
            let (donde, p) = cadena(d, pos);
            let (_programa, p) = cadena(d, p);
            let (_comentario, p) = cadena(d, p);
            de_donde = donde;
            pos = p;
        }
        if largo == 0 || largo % 14 != 0 || largo > 64 << 20 {
            return Err(Fallo::Roto(format!("un tamano de {largo} bytes no son cuadros de 14 registros")));
        }
        let cuerpo = lha::lh5(d.get(pos..).unwrap_or(&[]), largo)?;
        let ficha = Ficha { formato: format!("VTX ({chip})"), titulo, autor, juego: de_donde, sistema: chip.into(), ..Default::default() };
        Volcado::nuevo(a_filas(&cuerpo, largo / 14, 14, true), le32(5), d[9] as u32, Some(vuelta).filter(|v| *v > 0), d[2] == 0, ficha)
    }
}

impl Cancion for Volcado {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let mut hechos = 0;
        while hechos < pares {
            if self.quedan == 0 {
                let Some(cuadro) = self.cuadros.get(self.pos) else {
                    self.acabada = true;
                    break;
                };
                for (r, v) in cuadro.iter().enumerate() {
                    if r != 13 || *v != 0xFF {
                        self.ay.escribir(r as u8, *v);
                    }
                }
                self.pos += 1;
                let justo = self.pasos_por_cuadro + self.sobra;
                self.quedan = (justo.floor() as u32).max(1);
                self.sobra = justo - justo.floor();
            }
            self.quedan -= 1;
            let [a, b, c] = self.ay.paso();
            let (izq, der) = if self.mono {
                let m = (a + b + c) / 3.0;
                (m, m)
            } else {
                ((a + b * 0.7) / 2.4, (c + b * 0.7) / 2.4)
            };
            if let Some((l, r)) = self.remuestreo.paso(izq, der) {
                salida[hechos * 2] = a_i16(l);
                salida[hechos * 2 + 1] = a_i16(r);
                hechos += 1;
            }
        }
        hechos
    }

    fn reiniciar(&mut self) {
        self.pos = 0;
        self.quedan = 0;
        self.sobra = 0.0;
        self.acabada = false;
        self.ay = Ay::nuevo();
        self.remuestreo = Remuestreo::nuevo(self.reloj as f64 / 8.0);
    }

    fn vuelta_muestras(&self) -> Option<u64> {
        let (b, n) = (self.bucle? as u64, self.cuadros.len() as u64);
        self.ficha.muestras.map(|m| m * (n - b.min(n)) / n.max(1)).filter(|m| *m > 0)
    }

    fn al_bucle(&mut self) -> bool {
        match self.bucle {
            Some(b) => {
                self.pos = b;
                self.acabada = false;
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::pruebas_comunes::frecuencia;

    /// 50 cuadros con un tono de periodo `p` en el canal A, por columnas.
    fn columnas(p: u16, registros: usize) -> Vec<u8> {
        let mut d = Vec::new();
        for r in 0..registros {
            let v = match r {
                0 => p as u8,
                1 => (p >> 8) as u8 | 0xF0, // los bits altos son de los efectos: se quitan
                7 => 0xFE,
                8 => 15,
                13 => 0xFF,
                _ => 0,
            };
            d.extend(std::iter::repeat(v).take(50));
        }
        d
    }

    /// Un `.ayc` sin comprimir de verdad: todos los valores van sueltos,
    /// con un byte de marcas a cero cada ocho.
    pub fn ayc_de_prueba(cuadros: usize, por_registro: &dyn Fn(usize, usize) -> u8) -> Vec<u8> {
        let mut d = (cuadros as u16).to_le_bytes().to_vec();
        let mut cuerpo = Vec::new();
        for r in 0..14 {
            // El sitio se guarda sin contar la cabecera ni el propio indice.
            let desde = 50 + cuerpo.len();
            d.push(1);
            d.extend_from_slice(&((desde - r * 3 - 4) as u16).to_le_bytes());
            for n in 0..cuadros {
                // El primer valor va solo; los demas, de ocho en ocho
                // detras de un byte de marcas.
                if n > 0 && (n - 1) % 8 == 0 {
                    cuerpo.push(0x00);
                }
                cuerpo.push(por_registro(r, n));
            }
        }
        d.extend_from_slice(&[0xFF; 6]);
        d.extend_from_slice(&cuerpo);
        d
    }

    #[test]
    fn un_ayc_se_descomprime_y_suena_a_su_nota() {
        // El AY del CPC va a 1 MHz: el periodo 142 da 440 Hz.
        let d = ayc_de_prueba(100, &|r, _| match r {
            0 => 142,
            7 => 0xFE,
            8 => 15,
            13 => 0xFF,
            _ => 0,
        });
        assert!(es_ayc(&d));
        let mut c = crate::abrir(&d).unwrap();
        assert!(c.ficha().formato.contains("AYC"), "{}", c.ficha().formato);
        assert_eq!(c.ficha().muestras, Some(HZ as u64 * 2));
        let mut s = vec![0i16; HZ as usize * 2 * 3];
        let n = c.tocar(&mut s);
        assert!((n as i64 - HZ as i64 * 2).abs() <= 2, "{n} muestras");
        let hz = frecuencia(&s[2000..80000], 0);
        assert!((hz - 440.0).abs() < 3.0, "{hz} Hz");
        // Un fichero con un flujo cortado se dice que esta roto.
        let corto = d[..d.len() - 20].to_vec();
        assert!(matches!(crate::abrir(&corto), Err(Fallo::Roto(_)) | Err(Fallo::Desconocido)));
    }

    #[test]
    fn un_ym5_dentro_de_su_lha() {
        // Reloj de 2 MHz (Atari ST): periodo 284 = 440,1 Hz.
        let mut d = b"YM5!LeOnArD!".to_vec();
        d.extend_from_slice(&50u32.to_be_bytes());
        d.extend_from_slice(&1u32.to_be_bytes());
        d.extend_from_slice(&0u16.to_be_bytes());
        d.extend_from_slice(&2_000_000u32.to_be_bytes());
        d.extend_from_slice(&50u16.to_be_bytes());
        d.extend_from_slice(&10u32.to_be_bytes());
        d.extend_from_slice(&0u16.to_be_bytes());
        d.extend_from_slice(b"Un La\0Alguien\0hecho a mano\0");
        d.extend_from_slice(&columnas(284, 16));
        d.extend_from_slice(b"End!");
        let archivo = lha::pruebas::archivo("la.ym", &d);
        let mut c = crate::abrir(&archivo).unwrap();
        let f = c.ficha().clone();
        assert_eq!((f.formato.as_str(), f.titulo.as_str(), f.autor.as_str()), ("YM5 (YM2149)", "Un La", "Alguien"));
        assert_eq!(f.muestras, Some(44100));
        assert!(f.en_bucle);
        let mut s = vec![0i16; 100_000];
        let n = c.tocar(&mut s);
        assert_eq!(n, 44100);
        let hz = frecuencia(&s[..n * 2], 0);
        assert!((hz - 440.1).abs() < 2.0, "{hz} Hz");
        // Da la vuelta al cuadro 10: quedan 40 cuadros.
        assert!(c.al_bucle());
        assert_eq!(c.tocar(&mut s), 44100 * 40 / 50);
        // Un YM3 pelado, sin comprimir, tambien.
        let mut ym3 = b"YM3!".to_vec();
        ym3.extend_from_slice(&columnas(284, 14));
        let mut c = crate::abrir(&ym3).unwrap();
        assert_eq!(c.ficha().formato, "YM3 (YM2149)");
        assert_eq!(c.tocar(&mut s), 44100);
    }

    #[test]
    fn un_fym() {
        let datos = columnas(252, 14);
        let mut d = Vec::new();
        let cabecera = 20 + 7 + 7;
        for v in [cabecera as u32, 50, 5, 1_773_400, 50] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        d.extend_from_slice(b"Titulo\0Autora\0");
        d.extend_from_slice(&datos);
        // Dentro de un zlib sin comprimir (un bloque almacenado).
        let mut z = vec![0x78, 0x01, 0x01];
        z.extend_from_slice(&(d.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(d.len() as u16)).to_le_bytes());
        z.extend_from_slice(&d);
        z.extend_from_slice(&crate::inflate::adler32(&d).to_be_bytes());
        let mut c = crate::abrir(&z).unwrap();
        let f = c.ficha().clone();
        assert_eq!((f.formato.as_str(), f.titulo.as_str(), f.autor.as_str(), f.muestras, f.en_bucle), ("FYM (AY-3-8910)", "Titulo", "Autora", Some(44100), true));
        let mut s = vec![0i16; 100_000];
        let n = c.tocar(&mut s);
        let hz = frecuencia(&s[..n * 2], 0);
        assert!((hz - 439.8).abs() < 2.0, "{hz} Hz");
        // Un zlib con otra cosa dentro no es un FYM.
        let otra = b"esto no es musica, es un texto cualquiera de mas de veintidos bytes";
        let mut z = vec![0x78, 0x01, 0x01];
        z.extend_from_slice(&(otra.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(otra.len() as u16)).to_le_bytes());
        z.extend_from_slice(otra);
        z.extend_from_slice(&crate::inflate::adler32(otra).to_be_bytes());
        assert!(matches!(crate::abrir(&z), Err(Fallo::Desconocido)));
    }

    #[test]
    fn un_vtx() {
        // Reloj de Spectrum: periodo 252 = 439,8 Hz. Estereo ABC.
        let datos = columnas(252, 14);
        let mut d = b"ay".to_vec();
        d.push(1);
        d.extend_from_slice(&0u16.to_le_bytes());
        d.extend_from_slice(&1_773_400u32.to_le_bytes());
        d.push(50);
        d.extend_from_slice(&1990u16.to_le_bytes());
        d.extend_from_slice(&(datos.len() as u32).to_le_bytes());
        d.extend_from_slice(b"Titulo\0Autora\0Un juego\0Vortex\0\0");
        d.extend_from_slice(&lha::pruebas::comprimir(&datos));
        let mut c = crate::abrir(&d).unwrap();
        let f = c.ficha().clone();
        assert_eq!((f.formato.as_str(), f.titulo.as_str(), f.autor.as_str(), f.juego.as_str()), ("VTX (AY-3-8910)", "Titulo", "Autora", "Un juego"));
        assert!(!f.en_bucle);
        let mut s = vec![0i16; 100_000];
        let n = c.tocar(&mut s);
        assert_eq!(n, 44100);
        let hz = frecuencia(&s[..n * 2], 0);
        assert!((hz - 439.8).abs() < 2.0, "{hz} Hz");
        // El canal A va a la izquierda: por la derecha, nada.
        assert!(s[..n * 2].chunks_exact(2).all(|p| p[1] == 0));
    }
}
