//! Musica grabada de Dreamcast y Saturn (y de muchas otras maquinas):
//!
//! - `.adx`: el formato de CRI, el de casi toda la musica grabada de la
//!   Dreamcast y de bastantes juegos de Saturn, PlayStation 2 y GameCube.
//!   ADPCM de 4 bits en tramas de 18 bytes (dos de escala y 32 muestras)
//!   por canal, alternandose los canales; la cabecera dice la frecuencia,
//!   cuanto dura y donde da la vuelta.
//! - `.dvi` (tambien `.pcm`): el de los juegos de Konami de Saturn
//!   (Castlevania: Symphony of the Night). ADPCM IMA de 4 bits, estereo a
//!   44100 Hz, con los canales alternandose cada cuatro bytes.
//!
//! Los dos siguen lo que hace vgmstream (`meta/adx.c`,
//! `coding/adx_decoder.c`, `meta/sat_dvi.c`).

use crate::nintendo::{Fuente, Grabada};
use crate::{Cancion, Fallo, Ficha, HZ};

fn be16(d: &[u8], en: usize) -> u32 {
    d.get(en..en + 2).map(|b| u16::from_be_bytes([b[0], b[1]]) as u32).unwrap_or(0)
}

fn be32(d: &[u8], en: usize) -> u32 {
    d.get(en..en + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0)
}

// ---------------------------------------------------------------------
// ADX
// ---------------------------------------------------------------------

const TRAMA: usize = 18;
const POR_TRAMA: usize = 32;

/// Donde empieza el sonido, si es un ADX: la marca 0x8000 y, justo antes
/// del sonido, el «(c)CRI».
fn inicio_adx(d: &[u8]) -> Option<usize> {
    if d.len() < 0x20 || d[0] != 0x80 || d[1] != 0x00 {
        return None;
    }
    let inicio = be16(d, 2) as usize + 4;
    (inicio >= 0x1A && d.get(inicio - 6..inicio)? == b"(c)CRI").then_some(inicio)
}

pub fn es_adx(d: &[u8]) -> bool {
    inicio_adx(d).is_some()
}

pub struct Adx {
    datos: Vec<u8>,
    inicio: usize,
    /// Canales del fichero (suenan los dos primeros).
    canales: usize,
    coef: (i32, i32),
    /// Los primeros descodifican un pelin distinto.
    antiguo: bool,
    /// Lo que se le suma a la escala de cada trama: uno, como hace CRI.
    mas: i32,
    /// Las dos muestras anteriores de cada canal, y las del principio.
    previas: [(i32, i32); 2],
    previas_de_inicio: [(i32, i32); 2],
    buf: [[i16; POR_TRAMA]; 2],
    /// La muestra que toca, el final y la vuelta.
    pos: u64,
    fin: u64,
    vuelta: Option<u64>,
    /// La trama que hay en `buf`.
    cargada: Option<u64>,
}

impl Adx {
    pub fn abrir(d: &[u8]) -> Result<Grabada<Adx>, Fallo> {
        let inicio = inicio_adx(d).ok_or(Fallo::Desconocido)?;
        let (tipo, trama, bits, canales) = (d[4], d[5] as usize, d[6], d[7] as usize);
        let hz = be32(d, 8);
        let total = be32(d, 0x0C) as u64;
        let corte = be16(d, 0x10);
        let mut version = be16(d, 0x12);
        match tipo {
            3 => {}
            0x10 | 0x11 => return Err(Fallo::SinHacer("AHX (voces en MPEG dentro de un ADX)".into())),
            n => return Err(Fallo::SinHacer(format!("ADX del tipo {n}"))),
        }
        if version == 0x0408 || version == 0x0409 {
            return Err(Fallo::SinHacer("ADX cifrado".into()));
        }
        if trama != TRAMA || bits != 4 || canales == 0 || canales > 8 {
            return Err(Fallo::Roto("la cabecera dice una forma de ADX que no existe".into()));
        }
        if !(1000..=96000).contains(&hz) {
            return Err(Fallo::Roto(format!("dice una frecuencia imposible ({hz} Hz)")));
        }
        if !matches!(version, 0x0300 | 0x0400 | 0x0500) {
            crate::warn!("adx", "version de ADX desconocida ({version:#06x}): se trata como la corriente");
            version = 0x0400;
        }
        // La vuelta: detras de la cabecera fija (y, desde la version 4, de
        // las muestras de arranque de cada canal), si cabe antes del sonido.
        let mut previas = [(0i32, 0i32); 2];
        let (mut vuelta, mut fin) = (None, total);
        let de_vuelta = match version {
            0x0300 => Some(0x14),
            0x0400 => {
                let de_arranque = if canales > 1 { 4 * canales } else { 8 };
                for (c, p) in previas.iter_mut().enumerate().take(canales) {
                    *p = (be16(d, 0x18 + c * 4) as i16 as i32, be16(d, 0x1A + c * 4) as i16 as i32);
                }
                let ainf = if d.get(0x18 + de_arranque + 4..0x18 + de_arranque + 8) == Some(b"AINF") { be32(d, 0x18 + de_arranque + 8) as usize } else { 0 };
                Some(0x18 + de_arranque).filter(|v| inicio >= ainf + 6 && inicio - ainf - 6 >= v + 0x18)
            }
            _ => None,
        };
        if let Some(v) = de_vuelta.filter(|v| inicio - 6 >= v + 0x18) {
            if be32(d, v + 4) != 0 {
                let (desde, hasta) = (be32(d, v + 8) as u64, be32(d, v + 0x10) as u64);
                if desde < hasta {
                    vuelta = Some(desde);
                    fin = hasta;
                }
            }
        }
        // Lo que de verdad hay en el fichero.
        let tramas = ((d.len() - inicio.min(d.len())) / (TRAMA * canales)) as u64;
        fin = fin.min(tramas * POR_TRAMA as u64);
        if fin == 0 {
            return Err(Fallo::Roto("no trae sonido".into()));
        }
        if vuelta.is_some_and(|v| v >= fin) {
            vuelta = None;
        }
        // Los coeficientes del filtro salen de la frecuencia de corte.
        let z = (2.0 * std::f32::consts::PI * corte as f32 / hz as f32).cos();
        let a = std::f32::consts::SQRT_2 - z;
        let b = std::f32::consts::SQRT_2 - 1.0;
        let c = (a - ((a + b) * (a - b)).sqrt()) / b;
        let coef = ((c * 8192.0) as i16 as i32, (c * c * -4096.0) as i16 as i32);
        let cuantos = match canales {
            1 => "mono".to_string(),
            2 => "estereo".to_string(),
            n => format!("{n} canales, suenan dos"),
        };
        let ficha = Ficha { formato: format!("ADX (ADPCM de CRI, {cuantos}, {hz} Hz)"), muestras: Some(fin * HZ as u64 / hz as u64), en_bucle: vuelta.is_some(), ..Default::default() };
        crate::debug!("adx", "version {version:#06x}, {canales} canales, {hz} Hz, {fin} muestras, vuelta {vuelta:?}, corte {corte} Hz, coeficientes {coef:?}, sonido desde {inicio:#x}");
        let adx = Adx { datos: d.to_vec(), inicio, canales, coef, antiguo: version == 0x0300, mas: 1, previas, previas_de_inicio: previas, buf: [[0; POR_TRAMA]; 2], pos: 0, fin, vuelta, cargada: None };
        let vuelta_hz = vuelta.map(|v| (fin - v) * HZ as u64 / hz as u64);
        Ok(Grabada::con_vuelta(adx, hz, ficha, vuelta_hz))
    }

    fn descodificar(&mut self, n: u64) {
        for c in 0..self.canales.min(2) {
            let en = self.inicio + (n as usize * self.canales + c) * TRAMA;
            let Some(t) = self.datos.get(en..en + TRAMA) else {
                self.buf[c] = [0; POR_TRAMA];
                continue;
            };
            // La escala 0x8001 es la marca de «aqui se acaba».
            let escala = if t[0] == 0x80 && t[1] == 0x01 { 0 } else { i16::from_be_bytes([t[0], t[1]]) as i32 + self.mas };
            let (mut h1, mut h2) = self.previas[c];
            for i in 0..POR_TRAMA {
                let b = t[2 + i / 2];
                let medio = if i & 1 == 0 { (b as i8) >> 4 } else { ((b << 4) as i8) >> 4 } as i32;
                let previsto = if self.antiguo { ((self.coef.0 * h1) >> 12) + ((self.coef.1 * h2) >> 12) } else { (self.coef.0 * h1 + self.coef.1 * h2) >> 12 };
                let m = (medio * escala + previsto).clamp(-32768, 32767);
                self.buf[c][i] = m as i16;
                h2 = h1;
                h1 = m;
            }
            self.previas[c] = (h1, h2);
        }
        self.cargada = Some(n);
    }

    /// Deja en `buf` la trama `n`. Si no es la siguiente, se descodifican
    /// antes unas cuantas para que el filtro llegue asentado.
    fn cargar(&mut self, n: u64) {
        if self.cargada == Some(n) {
            return;
        }
        let seguida = match self.cargada {
            Some(c) => c + 1 == n,
            None => n == 0,
        };
        if !seguida {
            let desde = n.saturating_sub(64);
            self.previas = if desde == 0 { self.previas_de_inicio } else { [(0, 0); 2] };
            for k in desde..n {
                self.descodificar(k);
            }
        }
        self.descodificar(n);
    }
}

impl Fuente for Adx {
    fn siguiente(&mut self) -> Option<(i16, i16)> {
        if self.pos >= self.fin {
            return None;
        }
        self.cargar(self.pos / POR_TRAMA as u64);
        let i = (self.pos % POR_TRAMA as u64) as usize;
        self.pos += 1;
        Some((self.buf[0][i], if self.canales >= 2 { self.buf[1][i] } else { self.buf[0][i] }))
    }

    fn reiniciar(&mut self) {
        self.pos = 0;
        self.cargada = None;
        self.previas = self.previas_de_inicio;
    }

    fn al_bucle(&mut self) -> bool {
        match self.vuelta {
            Some(v) => {
                self.pos = v;
                true
            }
            None => false,
        }
    }
}

// ---------------------------------------------------------------------
// DVI de Saturn
// ---------------------------------------------------------------------

const INDICES: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];
const PASOS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544,
    598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635, 13899,
    15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

pub fn es_dvi(d: &[u8]) -> bool {
    d.len() > 0x40 && d.starts_with(b"DVI.") && (be32(d, 4) as usize) < d.len()
}

pub struct Dvi {
    datos: Vec<u8>,
    inicio: usize,
    /// Por canal: la ultima muestra y el paso.
    estado: [(i32, i32); 2],
    pos: u64,
    fin: u64,
    vuelta: Option<u64>,
    /// Lo que se guarda al pasar por la vuelta, para volver a ella.
    en_la_vuelta: Option<[(i32, i32); 2]>,
}

impl Dvi {
    pub fn abrir(d: &[u8]) -> Result<Grabada<Dvi>, Fallo> {
        if !es_dvi(d) {
            return Err(Fallo::Desconocido);
        }
        let inicio = be32(d, 4) as usize;
        // Cada byte lleva dos muestras de un canal; los canales se alternan
        // cada cuatro bytes.
        let hay = ((d.len() - inicio) / 8 * 8) as u64;
        let fin = (be32(d, 8) as u64).min(hay);
        if fin == 0 {
            return Err(Fallo::Roto("no trae sonido".into()));
        }
        let vuelta = Some(be32(d, 0x0C)).filter(|v| *v != u32::MAX).map(|v| v as u64).filter(|v| *v < fin);
        let ficha = Ficha { formato: "DVI (ADPCM IMA de Saturn, estereo, 44100 Hz)".into(), sistema: "Saturn".into(), muestras: Some(fin * HZ as u64 / 44100), en_bucle: vuelta.is_some(), ..Default::default() };
        crate::debug!("dvi", "{fin} muestras, vuelta {vuelta:?}, sonido desde {inicio:#x}");
        let dvi = Dvi { datos: d.to_vec(), inicio, estado: [(0, 0); 2], pos: 0, fin, vuelta, en_la_vuelta: None };
        let vuelta_hz = vuelta.map(|v| (fin - v) * HZ as u64 / 44100);
        Ok(Grabada::con_vuelta(dvi, 44100, ficha, vuelta_hz))
    }

    fn muestra(&mut self, canal: usize) -> i16 {
        // En el fichero va primero el canal derecho.
        let bloque = (self.pos / 8) as usize;
        let en = self.inicio + bloque * 8 + (1 - canal) * 4 + (self.pos % 8) as usize / 2;
        let b = self.datos.get(en).copied().unwrap_or(0);
        let medio = if self.pos & 1 == 0 { b >> 4 } else { b & 15 } as i32;
        let (mut m, mut indice) = self.estado[canal];
        let paso = PASOS[indice as usize];
        let mut delta = paso >> 3;
        if medio & 1 != 0 {
            delta += paso >> 2;
        }
        if medio & 2 != 0 {
            delta += paso >> 1;
        }
        if medio & 4 != 0 {
            delta += paso;
        }
        m = (if medio & 8 != 0 { m - delta } else { m + delta }).clamp(-32768, 32767);
        indice = (indice + INDICES[(medio & 7) as usize]).clamp(0, 88);
        self.estado[canal] = (m, indice);
        m as i16
    }
}

impl Fuente for Dvi {
    fn siguiente(&mut self) -> Option<(i16, i16)> {
        if self.pos >= self.fin {
            return None;
        }
        if Some(self.pos) == self.vuelta && self.en_la_vuelta.is_none() {
            self.en_la_vuelta = Some(self.estado);
        }
        let par = (self.muestra(0), self.muestra(1));
        self.pos += 1;
        Some(par)
    }

    fn reiniciar(&mut self) {
        self.pos = 0;
        self.estado = [(0, 0); 2];
    }

    fn al_bucle(&mut self) -> bool {
        match (self.vuelta, self.en_la_vuelta) {
            (Some(v), Some(e)) => {
                self.pos = v;
                self.estado = e;
                true
            }
            _ => false,
        }
    }
}

pub fn abrir_adx(d: &[u8]) -> Result<Box<dyn Cancion>, Fallo> {
    Adx::abrir(d).map(|c| Box::new(c) as Box<dyn Cancion>)
}

pub fn abrir_dvi(d: &[u8]) -> Result<Box<dyn Cancion>, Fallo> {
    Dvi::abrir(d).map(|c| Box::new(c) as Box<dyn Cancion>)
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Un ADX de la version 4 con un tono de 441 Hz a 22050 Hz, hecho con un
    /// codificador de andar por casa (escala fija, el medio byte que mas se
    /// acerque). Dura `tramas` tramas y da la vuelta a la mitad.
    pub fn adx_de_prueba(tramas: usize, canales: usize, con_vuelta: bool) -> Vec<u8> {
        let hz = 22050u32;
        let inicio = 0x100usize;
        let mut d = vec![0u8; inicio];
        d[0] = 0x80;
        d[2..4].copy_from_slice(&((inicio - 4) as u16).to_be_bytes());
        d[4] = 3;
        d[5] = 18;
        d[6] = 4;
        d[7] = canales as u8;
        d[8..12].copy_from_slice(&hz.to_be_bytes());
        let total = (tramas * POR_TRAMA) as u32;
        d[0x0C..0x10].copy_from_slice(&total.to_be_bytes());
        d[0x10..0x12].copy_from_slice(&500u16.to_be_bytes());
        d[0x12..0x14].copy_from_slice(&0x0400u16.to_be_bytes());
        if con_vuelta {
            let v = 0x18 + if canales > 1 { 4 * canales } else { 8 };
            d[v + 4..v + 8].copy_from_slice(&1u32.to_be_bytes());
            d[v + 8..v + 12].copy_from_slice(&(total / 2).to_be_bytes());
            d[v + 0x10..v + 0x14].copy_from_slice(&total.to_be_bytes());
        }
        d[inicio - 6..inicio].copy_from_slice(b"(c)CRI");
        let z = (2.0 * std::f32::consts::PI * 500.0 / hz as f32).cos();
        let a = std::f32::consts::SQRT_2 - z;
        let b = std::f32::consts::SQRT_2 - 1.0;
        let c = (a - ((a + b) * (a - b)).sqrt()) / b;
        let coef = ((c * 8192.0) as i16 as i32, (c * c * -4096.0) as i16 as i32);
        let escala = 600i32;
        let mut previas = vec![(0i32, 0i32); canales];
        for t in 0..tramas {
            for (canal, p) in previas.iter_mut().enumerate() {
                let mut trama = [0u8; TRAMA];
                trama[..2].copy_from_slice(&((escala - 1) as i16).to_be_bytes());
                for i in 0..POR_TRAMA {
                    let n = t * POR_TRAMA + i;
                    // El segundo canal, una octava arriba.
                    let quiero = (8000.0 * (n as f64 * 2.0 * std::f64::consts::PI * 441.0 * (canal + 1) as f64 / hz as f64).sin()) as i32;
                    let previsto = (coef.0 * p.0 + coef.1 * p.1) >> 12;
                    let medio = (((quiero - previsto) as f64 / escala as f64).round() as i32).clamp(-8, 7);
                    let m = (medio * escala + previsto).clamp(-32768, 32767);
                    *p = (m, p.0);
                    trama[2 + i / 2] |= ((medio & 15) as u8) << if i & 1 == 0 { 4 } else { 0 };
                }
                d.extend_from_slice(&trama);
            }
        }
        d
    }

    /// Un DVI con una onda de 441 Hz por la izquierda y de 882 por la
    /// derecha, de `bloques` bloques de ocho muestras, con vuelta.
    pub fn dvi_de_prueba(bloques: usize) -> Vec<u8> {
        let inicio = 0x40usize;
        let mut d = vec![0u8; inicio];
        d[..4].copy_from_slice(b"DVI.");
        d[4..8].copy_from_slice(&(inicio as u32).to_be_bytes());
        let total = (bloques * 8) as u32;
        d[8..12].copy_from_slice(&total.to_be_bytes());
        d[12..16].copy_from_slice(&(total / 2).to_be_bytes());
        let mut estado = [(0i32, 0i32); 2];
        for b in 0..bloques {
            // Primero el derecho.
            for canal in [1usize, 0] {
                let mut cuatro = [0u8; 4];
                for i in 0..8 {
                    let n = b * 8 + i;
                    let quiero = (8000.0 * (n as f64 * 2.0 * std::f64::consts::PI * 441.0 * (canal + 1) as f64 / 44100.0).sin()) as i32;
                    let (m, indice) = estado[canal];
                    let paso = PASOS[indice as usize];
                    let dif = quiero - m;
                    let mut medio = ((dif.abs() * 4 / paso).min(7)) as i32;
                    if dif < 0 {
                        medio |= 8;
                    }
                    let mut delta = paso >> 3;
                    if medio & 1 != 0 {
                        delta += paso >> 2;
                    }
                    if medio & 2 != 0 {
                        delta += paso >> 1;
                    }
                    if medio & 4 != 0 {
                        delta += paso;
                    }
                    let m = (if medio & 8 != 0 { m - delta } else { m + delta }).clamp(-32768, 32767);
                    estado[canal] = (m, (indice + INDICES[(medio & 7) as usize]).clamp(0, 88));
                    cuatro[i / 2] |= (medio as u8) << if i & 1 == 0 { 4 } else { 0 };
                }
                d.extend_from_slice(&cuatro);
            }
        }
        d
    }

    fn cruces(m: &[i16], lado: usize) -> usize {
        let v: Vec<i16> = m.chunks_exact(2).map(|p| p[lado]).collect();
        v.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count()
    }

    #[test]
    fn un_adx_suena_a_su_nota_y_da_la_vuelta() {
        // Un segundo: 22050 / 32 tramas.
        let d = adx_de_prueba(689, 2, true);
        assert!(es_adx(&d));
        let mut c = abrir_adx(&d).unwrap();
        let total = 689 * 32 * 2;
        assert_eq!(c.ficha().muestras, Some(total as u64));
        assert!(c.ficha().en_bucle);
        assert_eq!(c.vuelta_muestras(), Some(total as u64 / 2));
        let mut m = vec![0i16; (total + 50) * 2];
        assert_eq!(c.tocar(&mut m), total);
        let (izq, der) = (cruces(&m[..total * 2], 0), cruces(&m[..total * 2], 1));
        assert!((438..=444).contains(&izq) && (878..=886).contains(&der), "{izq} {der}");
        let pico = m.iter().map(|v| v.unsigned_abs()).max().unwrap();
        assert!((7000..9500).contains(&pico), "{pico}");
        // Vuelve a la mitad, y de alli sale lo mismo que la primera vez
        // (casi: el filtro arranca unas tramas antes).
        assert!(c.al_bucle());
        let mut otra = vec![0i16; 4000];
        assert_eq!(c.tocar(&mut otra), 2000);
        let en = total / 2;
        let dif = (2..2000).map(|i| (otra[i * 2] as i32 - m[(en + i) * 2] as i32).abs()).max().unwrap();
        assert!(dif <= 64, "al dar la vuelta se va {dif}");
        // En mono, lo mismo por los dos lados.
        let mut c = abrir_adx(&adx_de_prueba(100, 1, false)).unwrap();
        assert!(!c.ficha().en_bucle);
        let mut m = vec![0i16; 2000];
        c.tocar(&mut m);
        assert!(m.chunks_exact(2).all(|p| p[0] == p[1]) && m.iter().any(|v| *v != 0));
    }

    #[test]
    fn lo_que_no_se_sabe_de_un_adx_se_dice() {
        let mut d = adx_de_prueba(10, 2, false);
        d[0x13] = 0x08;
        assert!(matches!(abrir_adx(&d), Err(Fallo::SinHacer(_))));
        d[0x13] = 0;
        d[4] = 0x11;
        assert!(matches!(abrir_adx(&d), Err(Fallo::SinHacer(_))));
        // Sin el «(c)CRI» no es un ADX.
        d[0xFA] = b'x';
        assert!(!es_adx(&d));
    }

    #[test]
    fn un_dvi_suena_con_el_derecho_primero() {
        let d = dvi_de_prueba(44100 / 8);
        assert!(es_dvi(&d));
        let mut c = abrir_dvi(&d).unwrap();
        let total = 44100 / 8 * 8;
        assert_eq!(c.ficha().muestras, Some(total as u64));
        let mut m = vec![0i16; (total + 10) * 2];
        assert_eq!(c.tocar(&mut m), total);
        let (izq, der) = (cruces(&m[..total * 2], 0), cruces(&m[..total * 2], 1));
        assert!((438..=444).contains(&izq) && (878..=886).contains(&der), "{izq} {der}");
        // Al dar la vuelta sigue igual que la primera vez que paso por alli.
        assert!(c.al_bucle());
        let mut otra = vec![0i16; 2000];
        c.tocar(&mut otra);
        let en = total / 2;
        assert!((2..1000).all(|i| otra[i * 2] == m[(en + i) * 2] && otra[i * 2 + 1] == m[(en + i) * 2 + 1]));
    }

    /// Para mirar un fichero de verdad: `ADX=fichero [CRUDO=salida]` saca
    /// todo lo que da, en 16 bits y a su frecuencia.
    #[test]
    #[ignore]
    fn mirar_adx() {
        let Ok(ruta) = std::env::var("ADX") else { return };
        let d = std::fs::read(&ruta).unwrap();
        let mut g = Adx::abrir(&d).unwrap();
        println!("{ruta}: {}", g.ficha().formato);
        let f = g.fuente_de_prueba();
        // `COMO_V4=1`: con la cuenta de las versiones nuevas, que es la que
        // hace ffmpeg con todas.
        if std::env::var("COMO_V4").is_ok() {
            f.antiguo = false;
            // (ffmpeg tampoco le suma uno a la escala.)
            f.mas = 0;
            // Y con sus coeficientes, que redondea en vez de truncar.
            let (hz, corte) = (be32(&d, 8) as f64, be16(&d, 0x10) as f64);
            let a = std::f64::consts::SQRT_2 - (2.0 * std::f64::consts::PI * corte / hz).cos();
            let b = std::f64::consts::SQRT_2 - 1.0;
            let c = (a - ((a + b) * (a - b)).sqrt()) / b;
            f.coef = ((c * 8192.0).round() as i32, -((c * c * 4096.0).round() as i32));
        }
        let mut crudo = Vec::new();
        while let Some((l, r)) = f.siguiente() {
            crudo.extend_from_slice(&l.to_le_bytes());
            if f.canales >= 2 {
                crudo.extend_from_slice(&r.to_le_bytes());
            }
        }
        if let Ok(salida) = std::env::var("CRUDO") {
            std::fs::write(salida, crudo).unwrap();
        }
    }
}
