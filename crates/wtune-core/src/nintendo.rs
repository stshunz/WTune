//! La musica grabada de las consolas de Nintendo: no es un programa que
//! toca, es sonido comprimido tal como lo saca la consola.
//!
//! - `.adp` / `.dtk` (GameCube): las pistas que la consola lee del disco y
//!   descomprime ella sola. Sin cabecera: tramas de 32 bytes, con dos de
//!   cabecera (izquierda y derecha) repetidos y 28 bytes de datos, medio
//!   byte por canal y muestra. Siempre estereo, a 48000 Hz y sin vuelta.
//!   La compresion es la del CD-XA.
//! - `.brstm` (Wii): `RSTM`, con su cabecera (`HEAD`) y los datos repartidos
//!   en bloques, un trozo por canal en cada bloque.
//! - `.bcwav` (3DS) y `.bfwav` (Wii U): `CWAV` / `FWAV`, con cada canal
//!   entero y seguido.
//!
//! Los tres ultimos llevan casi siempre el ADPCM de Nintendo («DSP»): tramas
//! de 8 bytes, uno de cabecera (que par de coeficientes usar, de los ocho
//! que trae el fichero para cada canal, y cuanto ampliar) y 14 muestras de
//! medio byte. Tambien pueden venir sin comprimir, a 8 o 16 bits. Dicen su
//! frecuencia, cuanto duran y a donde vuelven al acabar.
//!
//! Los formatos, segun los describe vgmstream.

use crate::{Cancion, Fallo, Ficha, HZ};

/// Algo que da muestras a su propia frecuencia.
pub trait Fuente {
    fn siguiente(&mut self) -> Option<(i16, i16)>;
    fn reiniciar(&mut self);
    /// Vuelve a donde diga el fichero. Devuelve si tiene vuelta.
    fn al_bucle(&mut self) -> bool;
}

/// Una fuente hecha cancion: sus muestras pasadas a la frecuencia de WTune
/// (en linea recta entre una y la siguiente).
pub struct Grabada<F: Fuente> {
    fuente: F,
    hz: u32,
    fase: f64,
    anterior: (i16, i16),
    actual: (i16, i16),
    acabada: bool,
    ficha: Ficha,
    /// Lo que dura el tramo que se repite, en muestras a `HZ`, si se sabe.
    vuelta: Option<u64>,
}

impl<F: Fuente> Grabada<F> {
    fn nueva(fuente: F, hz: u32, ficha: Ficha) -> Grabada<F> {
        Grabada::con_vuelta(fuente, hz, ficha, None)
    }

    pub(crate) fn con_vuelta(fuente: F, hz: u32, ficha: Ficha, vuelta: Option<u64>) -> Grabada<F> {
        Grabada { fuente, hz, fase: 1.0, anterior: (0, 0), actual: (0, 0), acabada: false, ficha, vuelta }
    }

    #[cfg(test)]
    pub(crate) fn fuente_de_prueba(&mut self) -> &mut F {
        &mut self.fuente
    }
}

impl<F: Fuente> Cancion for Grabada<F> {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let paso = self.hz as f64 / HZ as f64;
        let mut hechos = 0;
        while hechos < pares && !self.acabada {
            while self.fase >= 1.0 {
                // La fase solo avanza si hay muestra: asi, al dar la vuelta,
                // se sigue justo donde se quedo, sin repetir ninguna.
                match self.fuente.siguiente() {
                    Some(m) => {
                        self.fase -= 1.0;
                        self.anterior = self.actual;
                        self.actual = m;
                    }
                    None => {
                        self.acabada = true;
                        break;
                    }
                }
            }
            if self.acabada {
                break;
            }
            let entre = |a: i16, b: i16| (a as f64 + (b as f64 - a as f64) * self.fase) as i16;
            salida[hechos * 2] = entre(self.anterior.0, self.actual.0);
            salida[hechos * 2 + 1] = entre(self.anterior.1, self.actual.1);
            hechos += 1;
            self.fase += paso;
        }
        hechos
    }

    fn reiniciar(&mut self) {
        self.fuente.reiniciar();
        self.fase = 1.0;
        self.anterior = (0, 0);
        self.actual = (0, 0);
        self.acabada = false;
    }

    fn vuelta_muestras(&self) -> Option<u64> {
        self.vuelta.filter(|v| *v > 0)
    }

    fn al_bucle(&mut self) -> bool {
        if self.acabada && self.fuente.al_bucle() {
            self.acabada = false;
            true
        } else {
            false
        }
    }
}

fn medio_byte(n: u8) -> i32 {
    ((n as i32) << 28) >> 28
}

// ---------------------------------------------------------------------
// GameCube: .adp / .dtk
// ---------------------------------------------------------------------

/// Los filtros del CD-XA (los cuatro primeros de la PlayStation).
const FILTROS_DTK: [(i32, i32); 4] = [(0, 0), (60, 0), (115, 52), (98, 55)];
const HZ_DTK: u32 = 48000;

pub fn es_dtk(d: &[u8]) -> bool {
    // Sin cabecera: se reconoce porque los dos bytes de cabecera de cada
    // trama van repetidos y dicen filtros y ampliaciones que existen.
    if d.len() < 64 * 32 || d.len() % 32 != 0 {
        return false;
    }
    let tramas = || d.chunks_exact(32).take(1024);
    let bien = tramas().take(256).all(|t| t[0] == t[2] && t[1] == t[3] && t[0] >> 4 <= 3 && t[1] >> 4 <= 3 && t[0] & 15 <= 12 && t[1] & 15 <= 12);
    let a_cero = tramas().take(256).filter(|t| t[0] == 0 && t[1] == 0).count();
    let con_sonido = tramas().filter(|t| t[4..].iter().any(|b| *b != 0)).count();
    bien && a_cero <= 85 && con_sonido >= 8
}

pub struct Dtk {
    datos: Vec<u8>,
    pos: usize,
    previas: [(i32, i32); 2],
    buf: [[i16; 28]; 2],
    dadas: usize,
}

impl Dtk {
    pub fn abrir(d: &[u8]) -> Result<Grabada<Dtk>, Fallo> {
        if !es_dtk(d) {
            return Err(Fallo::Desconocido);
        }
        let muestras = (d.len() / 32 * 28) as u64;
        let ficha = Ficha { formato: "ADP (pista de disco de GameCube, 48000 Hz)".into(), sistema: "GameCube".into(), muestras: Some(muestras * HZ as u64 / HZ_DTK as u64), ..Default::default() };
        Ok(Grabada::nueva(Dtk { datos: d.to_vec(), pos: 0, previas: [(0, 0); 2], buf: [[0; 28]; 2], dadas: 28 }, HZ_DTK, ficha))
    }
}

impl Fuente for Dtk {
    fn siguiente(&mut self) -> Option<(i16, i16)> {
        if self.dadas >= 28 {
            let t = self.datos.get(self.pos * 32..self.pos * 32 + 32)?;
            for c in 0..2 {
                let (f1, f2) = FILTROS_DTK[((t[c] >> 4) & 3) as usize];
                let despl = (t[c] & 15) as u32;
                let (mut h1, mut h2) = self.previas[c];
                for i in 0..28 {
                    // La cuenta se lleva con seis bits de mas, y lo
                    // anterior se guarda sin recortar.
                    let antes = ((h1 * f1 - h2 * f2 + 32) >> 6).clamp(-0x20_0000, 0x1F_FFFF);
                    let n = medio_byte(if c == 0 { t[4 + i] & 15 } else { t[4 + i] >> 4 });
                    let v = (((n << 12) >> despl.min(15)) << 6) + antes;
                    h2 = h1;
                    h1 = v;
                    self.buf[c][i] = (v >> 6).clamp(-32768, 32767) as i16;
                }
                self.previas[c] = (h1, h2);
            }
            self.pos += 1;
            self.dadas = 0;
        }
        self.dadas += 1;
        Some((self.buf[0][self.dadas - 1], self.buf[1][self.dadas - 1]))
    }

    fn reiniciar(&mut self) {
        self.pos = 0;
        self.previas = [(0, 0); 2];
        self.dadas = 28;
    }

    fn al_bucle(&mut self) -> bool {
        false
    }
}

// ---------------------------------------------------------------------
// Wii, 3DS, Wii U: .brstm, .bcwav, .bfwav
// ---------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Codigo {
    Pcm8,
    Pcm16,
    Dsp,
}

/// Como estan puestos los datos de cada canal.
#[derive(Clone, Debug)]
enum Reparto {
    /// En bloques: en cada uno, un trozo de cada canal. El ultimo bloque
    /// lleva trozos mas cortos.
    Bloques { base: usize, canales: usize, bytes: usize, muestras: u64, bloques: u64, ultimo: usize },
    /// Cada canal entero, empezando donde se diga.
    Seguido { desde: [usize; 2] },
}

pub struct Nw {
    datos: Vec<u8>,
    codigo: Codigo,
    /// Si los numeros van con el byte alto primero (Wii, Wii U).
    alto_primero: bool,
    /// Uno o dos: de los ficheros con mas canales suenan los dos primeros.
    canales: usize,
    reparto: Reparto,
    total: u64,
    vuelta: Option<u64>,
    coef: [[i16; 16]; 2],
    inicio: [(i32, i32); 2],
    previas: [(i32, i32); 2],
    /// Como estaban las cuentas al llegar a la vuelta, para volver igual.
    en_vuelta: Option<[(i32, i32); 2]>,
    pos: u64,
    buf: [[i16; 14]; 2],
    dadas: usize,
}

/// Un lector de numeros en el orden de bytes del fichero, que da cero fuera
/// de el.
#[derive(Clone, Copy)]
struct Lector<'a> {
    d: &'a [u8],
    alto_primero: bool,
}

impl Lector<'_> {
    fn u8(&self, en: usize) -> u8 {
        self.d.get(en).copied().unwrap_or(0)
    }
    fn u16(&self, en: usize) -> u16 {
        let b = [self.u8(en), self.u8(en.saturating_add(1))];
        if self.alto_primero {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        }
    }
    fn u32(&self, en: usize) -> u32 {
        let (a, b) = (self.u16(en) as u32, self.u16(en.saturating_add(2)) as u32);
        if self.alto_primero {
            (a << 16) | b
        } else {
            (b << 16) | a
        }
    }
    fn usize(&self, en: usize) -> usize {
        self.u32(en) as usize
    }
}

pub fn es_brstm(d: &[u8]) -> bool {
    d.len() > 0x60 && d.starts_with(b"RSTM") && d[4..6] == [0xFE, 0xFF]
}

/// Lo que ocupa la cabecera de un `.dsp`.
pub const CABEZA_DSP: usize = 0x60;

/// De medios bytes a muestras: cada trama son dos de cabecera y 28 de
/// sonido, que dan 14 muestras.
fn muestras_de_medios(medios: u32) -> u64 {
    let (tramas, sobran) = (medios as u64 / 16, medios as u64 % 16);
    if sobran > 0 {
        tramas * 14 + sobran.saturating_sub(2)
    } else {
        tramas * 14
    }
}

/// Si es un `.dsp` suelto: no tiene marca ninguna, asi que se mira que la
/// cabecera cuadre consigo misma y con el sonido que lleva detras, y que no
/// sea uno de los parientes que ponen una cabecera por canal.
pub fn es_dsp(d: &[u8]) -> bool {
    if d.len() < CABEZA_DSP + 16 {
        return false;
    }
    let l = Lector { d, alto_primero: true };
    let (total, medios, hz) = (l.u32(0) as u64, l.u32(4) as u64, l.u32(8));
    // El formato siempre es ADPCM (0), y el sonido empieza en el medio byte 2.
    if l.u16(0x0E) != 0 || l.u32(0x18) != 2 || l.u16(0x3C) != 0 {
        return false;
    }
    if !(1000..=96000).contains(&hz) || total == 0 || medios == 0 {
        return false;
    }
    // Lo que dice que dura y lo que ocupa tienen que ir juntos, y caber.
    if total > muestras_de_medios(medios as u32) || medios > (d.len() - CABEZA_DSP) as u64 * 2 + 16 {
        return false;
    }
    // La primera trama tiene que empezar como dice la cabecera.
    if l.u16(0x3E) as u8 != d[CABEZA_DSP] {
        return false;
    }
    // Y detras de la cabecera no puede haber otra igual (eso seria un
    // fichero de varios canales, que es otro formato).
    let otra = |en: usize| -> bool {
        let o = Lector { d: d.get(en..).unwrap_or(&[]), alto_primero: true };
        d.len() > en + 0x20 && o.u32(0) as u64 == total && o.u32(4) as u64 == medios && o.u32(8) == hz
    };
    !otra(CABEZA_DSP) && !otra(0x1_0000)
}

pub fn es_bxwav(d: &[u8]) -> bool {
    d.len() > 0x60 && (d.starts_with(b"CWAV") || d.starts_with(b"FWAV")) && (d[4..6] == [0xFF, 0xFE] || d[4..6] == [0xFE, 0xFF])
}

impl Nw {
    fn codigo(n: u8) -> Result<Codigo, Fallo> {
        match n {
            0 => Ok(Codigo::Pcm8),
            1 => Ok(Codigo::Pcm16),
            2 => Ok(Codigo::Dsp),
            3 => Err(Fallo::SinHacer("sonido comprimido con IMA ADPCM".into())),
            n => Err(Fallo::Roto(format!("dice una compresion que no existe ({n})"))),
        }
    }

    fn comprobar(canales: usize, hz: u32, total: u64) -> Result<(), Fallo> {
        if canales == 0 || canales > 16 {
            return Err(Fallo::Roto(format!("dice que tiene {canales} canales")));
        }
        if !(1000..=192_000).contains(&hz) {
            return Err(Fallo::Roto(format!("dice una frecuencia imposible ({hz} Hz)")));
        }
        if total == 0 {
            return Err(Fallo::Roto("no trae sonido".into()));
        }
        Ok(())
    }

    fn ficha(formato: &str, sistema: &str, codigo: Codigo, canales: usize, hz: u32, total: u64, vuelta: Option<u64>) -> Ficha {
        let como = match codigo {
            Codigo::Dsp => "ADPCM",
            Codigo::Pcm16 => "16 bits",
            Codigo::Pcm8 => "8 bits",
        };
        let cuantos = match canales {
            1 => "mono".to_string(),
            2 => "estereo".to_string(),
            n => format!("{n} canales"),
        };
        Ficha { formato: format!("{formato} ({como}, {cuantos}, {hz} Hz)"), sistema: sistema.into(), muestras: Some(total * HZ as u64 / hz as u64), en_bucle: vuelta.is_some(), ..Default::default() }
    }

    /// Un `.brstm` de Wii.
    pub fn abrir_brstm(d: &[u8]) -> Result<Grabada<Nw>, Fallo> {
        if !es_brstm(d) {
            return Err(Fallo::Desconocido);
        }
        let l = Lector { d, alto_primero: true };
        let cabeza = l.usize(0x10);
        if d.get(cabeza..cabeza.saturating_add(4)) != Some(b"HEAD") {
            return Err(Fallo::Roto("no se encuentra su cabecera (HEAD)".into()));
        }
        let info = cabeza + 0x20;
        let codigo = Self::codigo(l.u8(info))?;
        let (con_vuelta, canales, hz) = (l.u8(info + 1) != 0, l.u8(info + 2) as usize, l.u16(info + 4) as u32);
        let (vuelta, total) = (l.u32(info + 8) as u64, l.u32(info + 0xC) as u64);
        Self::comprobar(canales, hz, total)?;
        let (base, bloques, bytes, muestras, ultimo) = (l.usize(info + 0x10), l.u32(info + 0x14) as u64, l.usize(info + 0x18), l.u32(info + 0x1C) as u64, l.usize(info + 0x28));
        if bytes == 0 || muestras == 0 || bloques == 0 || base >= d.len() {
            return Err(Fallo::Roto("los bloques de sonido no tienen sentido".into()));
        }
        // Los coeficientes de cada canal, y con que cuentas se empieza.
        let mut coef = [[0i16; 16]; 2];
        let mut inicio = [(0i32, 0i32); 2];
        if codigo == Codigo::Dsp {
            let parte3 = l.usize(cabeza + 0x1C);
            for c in 0..canales.min(2) {
                let canal = cabeza.saturating_add(parte3).saturating_add(16 + c * 8).min(d.len());
                let en = cabeza.saturating_add(l.usize(canal)).saturating_add(16).min(d.len());
                for (i, k) in coef[c].iter_mut().enumerate() {
                    *k = l.u16(en + i * 2) as i16;
                }
                inicio[c] = (l.u16(en + 0x24) as i16 as i32, l.u16(en + 0x26) as i16 as i32);
            }
        }
        let vuelta = (con_vuelta && vuelta < total).then_some(vuelta);
        let ficha = Self::ficha("BRSTM", "Wii", codigo, canales, hz, total, vuelta);
        crate::debug!("nintendo", "brstm: {:?}, {canales} canal(es), {hz} Hz, {total} muestras, vuelta {vuelta:?}, {bloques} bloques de {bytes:#x}", codigo);
        let n = Nw {
            datos: d.to_vec(),
            codigo,
            alto_primero: true,
            canales: canales.min(2),
            reparto: Reparto::Bloques { base, canales, bytes, muestras, bloques, ultimo },
            total,
            vuelta,
            coef,
            inicio,
            previas: inicio,
            en_vuelta: None,
            pos: 0,
            buf: [[0; 14]; 2],
            dadas: 14,
        };
        Ok(Grabada::nueva(n, hz, ficha))
    }

    /// Un `.dsp` suelto: el ADPCM de Nintendo tal como lo saca la
    /// herramienta de su kit de desarrollo (DSPADPCM.exe), con su cabecera
    /// de 96 bytes y un solo canal. Es el formato de las muestras y la
    /// musica de muchisimos juegos de GameCube, Wii, 3DS y Switch.
    ///
    /// Sigue lo que hace vgmstream (`meta/ngc_dsp_std.c`): lo mismo que el
    /// de verdad, incluidas sus comprobaciones para no confundirlo con los
    /// parientes que llevan varias cabeceras seguidas.
    pub fn abrir_dsp(d: &[u8]) -> Result<Grabada<Nw>, Fallo> {
        if !es_dsp(d) {
            return Err(Fallo::Desconocido);
        }
        let l = Lector { d, alto_primero: true };
        let (total, hz) = (l.u32(0) as u64, l.u32(8));
        let con_vuelta = l.u16(0x0C) != 0;
        Self::comprobar(1, hz, total)?;
        // Donde da la vuelta va contado en medios bytes.
        let vuelta = con_vuelta.then(|| muestras_de_medios(l.u32(0x10))).filter(|v| *v < total);
        let mut coef = [[0i16; 16]; 2];
        for (i, k) in coef[0].iter_mut().enumerate() {
            *k = l.u16(0x1C + i * 2) as i16;
        }
        let inicio = [(l.u16(0x40) as i16 as i32, l.u16(0x42) as i16 as i32); 2];
        // Lo que de verdad hay en el fichero.
        let hay = (d.len() - CABEZA_DSP) as u64 / 8 * 14;
        let total = total.min(hay);
        if total == 0 {
            return Err(Fallo::Roto("no trae sonido".into()));
        }
        let ficha = Self::ficha("DSP", "Nintendo", Codigo::Dsp, 1, hz, total, vuelta);
        crate::debug!("nintendo", "dsp: {hz} Hz, {total} muestras, vuelta {vuelta:?}");
        let n = Nw {
            datos: d.to_vec(),
            codigo: Codigo::Dsp,
            alto_primero: true,
            canales: 1,
            reparto: Reparto::Seguido { desde: [CABEZA_DSP, CABEZA_DSP] },
            total,
            vuelta,
            coef,
            inicio,
            previas: inicio,
            en_vuelta: None,
            pos: 0,
            buf: [[0; 14]; 2],
            dadas: 14,
        };
        Ok(Grabada::nueva(n, hz, ficha))
    }

    /// Un `.bcwav` de 3DS o un `.bfwav` de Wii U.
    pub fn abrir_bxwav(d: &[u8]) -> Result<Grabada<Nw>, Fallo> {
        if !es_bxwav(d) {
            return Err(Fallo::Desconocido);
        }
        let de_3ds = d.starts_with(b"CWAV");
        let l = Lector { d, alto_primero: d[4] == 0xFE };
        let (info, zona) = (l.usize(0x18), l.usize(0x24));
        if d.get(info..info.saturating_add(4)) != Some(b"INFO") || d.get(zona..zona.saturating_add(4)) != Some(b"DATA") {
            return Err(Fallo::Roto("no se encuentran su cabecera (INFO) o sus datos (DATA)".into()));
        }
        let codigo = Self::codigo(l.u8(info + 8))?;
        let (con_vuelta, hz) = (l.u8(info + 9) != 0, l.u32(info + 0xC));
        let (vuelta, total) = (l.u32(info + 0x10) as u64, l.u32(info + 0x14) as u64);
        let tabla = info + 0x1C;
        let canales = l.usize(tabla);
        Self::comprobar(canales, hz, total)?;
        let mut coef = [[0i16; 16]; 2];
        let mut desde = [0usize; 2];
        for c in 0..canales.min(2) {
            let canal = tabla.saturating_add(l.usize(tabla + 4 + c * 8 + 4)).min(d.len());
            if l.u16(canal) & 0x1F00 != 0x1F00 {
                return Err(Fallo::Roto("la descripcion de un canal no tiene sentido".into()));
            }
            desde[c] = zona.saturating_add(8).saturating_add(l.usize(canal + 4));
            if desde[c] >= d.len() {
                return Err(Fallo::Roto("los datos de un canal caen fuera del fichero".into()));
            }
            if codigo == Codigo::Dsp {
                let en = canal.saturating_add(l.usize(canal + 0xC)).min(d.len());
                for (i, k) in coef[c].iter_mut().enumerate() {
                    *k = l.u16(en + i * 2) as i16;
                }
            }
        }
        let vuelta = (con_vuelta && vuelta < total).then_some(vuelta);
        let ficha = if de_3ds { Self::ficha("BCWAV", "Nintendo 3DS", codigo, canales, hz, total, vuelta) } else { Self::ficha("BFWAV", "Wii U", codigo, canales, hz, total, vuelta) };
        crate::debug!("nintendo", "bxwav: {:?}, {canales} canal(es), {hz} Hz, {total} muestras, vuelta {vuelta:?}", codigo);
        let n = Nw {
            datos: d.to_vec(),
            codigo,
            alto_primero: l.alto_primero,
            canales: canales.min(2),
            reparto: Reparto::Seguido { desde },
            total,
            vuelta,
            coef,
            inicio: [(0, 0); 2],
            previas: [(0, 0); 2],
            en_vuelta: None,
            pos: 0,
            buf: [[0; 14]; 2],
            dadas: 14,
        };
        Ok(Grabada::nueva(n, hz, ficha))
    }

    /// Donde empieza el trozo del canal `c` que lleva la muestra `n`, y que
    /// muestra es dentro de ese trozo.
    fn donde(&self, c: usize, n: u64) -> (usize, u64) {
        match &self.reparto {
            Reparto::Seguido { desde } => (desde[c], n),
            Reparto::Bloques { base, canales, bytes, muestras, bloques, ultimo } => {
                let b = (n / muestras).min(bloques - 1);
                let trozo = if b + 1 == *bloques { *ultimo } else { *bytes };
                ((b as usize).saturating_mul(bytes * canales).saturating_add(*base).saturating_add(c * trozo), n - b * muestras)
            }
        }
    }

    /// Descomprime la trama de 14 muestras que empieza en la muestra `pos`.
    fn trama(&mut self) -> Option<()> {
        for c in 0..self.canales {
            let (trozo, dentro) = self.donde(c, self.pos);
            let en = trozo.checked_add((dentro / 14) as usize * 8)?;
            let t = self.datos.get(en..en.checked_add(8)?)?;
            let (par, escala) = (((t[0] >> 4) & 7) as usize, 1i64 << (t[0] & 15));
            let (c1, c2) = (self.coef[c][par * 2] as i64, self.coef[c][par * 2 + 1] as i64);
            let (mut h1, mut h2) = (self.previas[c].0 as i64, self.previas[c].1 as i64);
            for i in 0..14 {
                let b = t[1 + i / 2];
                let n = medio_byte(if i & 1 == 0 { b >> 4 } else { b & 15 }) as i64;
                let v = ((((n * escala) << 11) + 1024 + c1 * h1 + c2 * h2) >> 11).clamp(-32768, 32767);
                h2 = h1;
                h1 = v;
                self.buf[c][i] = v as i16;
            }
            self.previas[c] = (h1 as i32, h2 as i32);
        }
        Some(())
    }

    fn sin_comprimir(&self, c: usize) -> Option<i16> {
        let (trozo, dentro) = self.donde(c, self.pos);
        let dentro = usize::try_from(dentro).ok()?;
        if self.codigo == Codigo::Pcm8 {
            self.datos.get(trozo.checked_add(dentro)?).map(|b| ((*b as i8) as i16) << 8)
        } else {
            let en = trozo.checked_add(dentro.checked_mul(2)?)?;
            let b = self.datos.get(en..en.checked_add(2)?)?;
            Some(if self.alto_primero { i16::from_be_bytes([b[0], b[1]]) } else { i16::from_le_bytes([b[0], b[1]]) })
        }
    }
}

impl Fuente for Nw {
    fn siguiente(&mut self) -> Option<(i16, i16)> {
        if self.pos >= self.total {
            return None;
        }
        let ultimo = self.canales - 1;
        if self.codigo != Codigo::Dsp {
            let m = (self.sin_comprimir(0)?, self.sin_comprimir(ultimo)?);
            self.pos += 1;
            return Some(m);
        }
        if self.dadas >= 14 {
            // Las tramas se cuentan desde el principio de cada trozo, y los
            // trozos llevan un numero entero de tramas.
            if self.en_vuelta.is_none() && self.vuelta.is_some_and(|v| v - v % 14 == self.pos) {
                self.en_vuelta = Some(self.previas);
            }
            self.trama()?;
            self.dadas = 0;
        }
        self.dadas += 1;
        self.pos += 1;
        Some((self.buf[0][self.dadas - 1], self.buf[ultimo][self.dadas - 1]))
    }

    fn reiniciar(&mut self) {
        self.pos = 0;
        self.previas = self.inicio;
        self.dadas = 14;
    }

    fn al_bucle(&mut self) -> bool {
        let Some(v) = self.vuelta else { return false };
        // Se vuelve al principio de la trama que lleva la vuelta, con las
        // cuentas como estaban alli, y se saltan las muestras de antes.
        self.pos = v - v % 14;
        if self.codigo == Codigo::Dsp {
            self.previas = self.en_vuelta.unwrap_or(self.inicio);
            self.dadas = 14;
            for _ in 0..v % 14 {
                self.siguiente();
            }
        } else {
            self.pos = v;
        }
        true
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Cuantas veces sube de negativo a positivo cada lado.
    fn ciclos(m: &[i16]) -> (usize, usize) {
        let lado = |d: usize| m.chunks(2).map(|p| p[d]).collect::<Vec<_>>().windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
        (lado(0), lado(1))
    }

    /// Un `.adp` de un segundo: por la izquierda una onda cuadrada de 28
    /// muestras por ciclo (1714 Hz) y por la derecha de 14 (3429 Hz).
    pub fn adp_de_prueba() -> Vec<u8> {
        let mut d = Vec::new();
        for _ in 0..48000 / 28 {
            // Sin filtro; la izquierda sin reducir (cada medio byte vale
            // x4096) y la derecha a la mitad.
            d.extend_from_slice(&[0, 1, 0, 1]);
            for i in 0..28 {
                let izq = if i < 14 { 0x7 } else { 0x9 };
                let der = if (i / 7) % 2 == 0 { 0x7 } else { 0x9 };
                d.push(izq | (der << 4));
            }
        }
        d
    }

    /// Una trama de ADPCM de Nintendo con una onda cuadrada de `medio`
    /// muestras arriba y otras tantas abajo (con coeficientes a cero y
    /// ampliando x4096).
    fn trama_dsp(medio: usize) -> [u8; 8] {
        let mut t = [0u8; 8];
        t[0] = 0x0C;
        for i in 0..14 {
            let n = if (i / medio) % 2 == 0 { 0x7 } else { 0x9 };
            t[1 + i / 2] |= if i & 1 == 0 { n << 4 } else { n };
        }
        t
    }

    /// Un `.brstm` de dos canales a 32000 Hz, con 40 bloques de 0x400 bytes
    /// (el ultimo, de la mitad): por la izquierda una onda de 14 muestras
    /// por ciclo (2286 Hz); por la derecha lo mismo, pero callada en los
    /// diez primeros bloques. La vuelta, si la lleva, es al bloque diez.
    /// Un `.dsp` suelto de `tramas` tramas: una onda cuadrada de catorce
    /// muestras por ciclo a 32000 Hz, con la vuelta a la mitad si se dice.
    pub fn dsp_de_prueba(tramas: usize, con_vuelta: bool) -> Vec<u8> {
        let total = (tramas * 14) as u32;
        let medios = (tramas * 16) as u32;
        let mut d = total.to_be_bytes().to_vec();
        d.extend_from_slice(&medios.to_be_bytes());
        d.extend_from_slice(&32000u32.to_be_bytes());
        d.extend_from_slice(&(con_vuelta as u16).to_be_bytes());
        d.extend_from_slice(&0u16.to_be_bytes()); // ADPCM
        // La vuelta, en medios bytes, a la mitad justa.
        d.extend_from_slice(&((tramas / 2 * 16) as u32 + 2).to_be_bytes());
        d.extend_from_slice(&(medios + 1).to_be_bytes());
        d.extend_from_slice(&2u32.to_be_bytes()); // el sonido empieza aqui
        d.resize(CABEZA_DSP, 0);
        // Sin coeficientes: la cuenta se queda en el medio byte por su
        // escala.
        d[0x3F] = 0x0C;
        for n in 0..tramas {
            let _ = n;
            d.extend_from_slice(&trama_dsp(7));
        }
        d
    }

    #[test]
    fn un_dsp_suelto_suena_y_vuelve() {
        let d = dsp_de_prueba(200, true);
        assert!(es_dsp(&d));
        let mut c = Nw::abrir_dsp(&d).unwrap();
        assert!(c.ficha().formato.contains("DSP"), "{}", c.ficha().formato);
        assert!(c.ficha().en_bucle);
        let m = entera(&mut c);
        // 200 tramas de 14 muestras a 32000 Hz, remuestreadas a 44100.
        let dura = m.len() as f64 / 2.0 / HZ as f64;
        assert!((dura - 2800.0 / 32000.0).abs() < 0.01, "{dura} s");
        let izq: Vec<i16> = m.chunks_exact(2).map(|p| p[0]).collect();
        let cruces = izq.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
        // Catorce muestras por ciclo a 32000 Hz: 2285 Hz durante 0.0875 s.
        assert!((195..=205).contains(&cruces), "{cruces} ciclos");
        assert!(c.al_bucle());
        // Y una cabecera de las que llevan un canal detras de otro no es un
        // `.dsp` suelto.
        let mut doble = d.clone();
        doble.splice(CABEZA_DSP..CABEZA_DSP, d[..CABEZA_DSP].iter().copied());
        assert!(!es_dsp(&doble));
    }

    pub fn brstm_de_prueba(con_vuelta: bool) -> Vec<u8> {
        let (bytes, por_bloque) = (0x400usize, 0x400u32 / 8 * 14);
        let (bloques, ultimo) = (40u32, 0x200usize);
        let total = (bloques - 1) * por_bloque + ultimo as u32 / 8 * 14;
        let mut d = b"RSTM\xFE\xFF\x01\x00".to_vec();
        d.extend_from_slice(&0u32.to_be_bytes());
        d.extend_from_slice(&[0, 0x40, 0, 2]);
        // La tabla de trozos: HEAD en 0x40, y los datos detras.
        d.extend_from_slice(&0x40u32.to_be_bytes());
        d.resize(0x40, 0);
        let mut cabeza = b"HEAD".to_vec();
        cabeza.extend_from_slice(&0u32.to_be_bytes());
        // Las tres partes: la primera en 0x18, la tercera en 0x60.
        for donde in [0x18u32, 0x58, 0x60] {
            cabeza.extend_from_slice(&0x0100_0000u32.to_be_bytes());
            cabeza.extend_from_slice(&donde.to_be_bytes());
        }
        // Parte 1.
        cabeza.extend_from_slice(&[2, con_vuelta as u8, 2, 0]);
        cabeza.extend_from_slice(&32000u16.to_be_bytes());
        cabeza.extend_from_slice(&[0, 0]);
        cabeza.extend_from_slice(&(por_bloque * 10).to_be_bytes());
        cabeza.extend_from_slice(&total.to_be_bytes());
        cabeza.extend_from_slice(&0x200u32.to_be_bytes());
        cabeza.extend_from_slice(&bloques.to_be_bytes());
        cabeza.extend_from_slice(&(bytes as u32).to_be_bytes());
        cabeza.extend_from_slice(&por_bloque.to_be_bytes());
        cabeza.extend_from_slice(&(ultimo as u32).to_be_bytes());
        cabeza.extend_from_slice(&(ultimo as u32 / 8 * 14).to_be_bytes());
        cabeza.extend_from_slice(&(ultimo as u32).to_be_bytes());
        cabeza.resize(8 + 0x60, 0);
        // Parte 3: cuantos canales y donde esta lo de cada uno.
        cabeza.extend_from_slice(&[2, 0, 0, 0]);
        for c in 0..2u32 {
            cabeza.extend_from_slice(&0x0100_0000u32.to_be_bytes());
            cabeza.extend_from_slice(&(0x80 + c * 0x40).to_be_bytes());
        }
        cabeza.resize(8 + 0x80, 0);
        for _ in 0..2 {
            // Un salto a los coeficientes (aqui mismo, 8 mas alla) y los
            // coeficientes, todos a cero.
            let mut canal = 0x0100_0000u32.to_be_bytes().to_vec();
            canal.extend_from_slice(&0u32.to_be_bytes());
            canal.resize(0x40, 0);
            cabeza.extend_from_slice(&canal);
        }
        d.extend_from_slice(&cabeza);
        d.resize(0x200, 0);
        // Los datos: la izquierda, 14 muestras por ciclo; la derecha, la
        // mitad de las tramas calladas (suena mas flojo, no mas agudo) en
        // los bloques de antes de la vuelta y como la izquierda despues.
        for b in 0..bloques {
            let n = if b + 1 == bloques { ultimo } else { bytes };
            for c in 0..2 {
                for _ in 0..n / 8 {
                    d.extend_from_slice(&if c == 1 && b < 10 { [0x0C, 0, 0, 0, 0, 0, 0, 0] } else { trama_dsp(7) });
                }
            }
        }
        let largo = (d.len() as u32).to_be_bytes();
        d[8..12].copy_from_slice(&largo);
        d
    }

    /// Un `.bcwav` de dos canales a 22050 Hz y un segundo: por la izquierda
    /// 14 muestras por ciclo (1575 Hz) y por la derecha 7 (3150 Hz, casi).
    pub fn bcwav_de_prueba(con_vuelta: bool) -> Vec<u8> {
        let tramas = 22050 / 14;
        let por_canal = tramas * 8;
        let mut d = b"CWAV\xFF\xFE\x40\x00".to_vec();
        d.extend_from_slice(&0x0001_0200u32.to_le_bytes());
        d.extend_from_slice(&0u32.to_le_bytes());
        d.extend_from_slice(&[2, 0, 0, 0]);
        for (marca, donde, cuanto) in [(0x7000u32, 0x40u32, 0xC0u32), (0x7001, 0x100, 8 + por_canal as u32 * 2)] {
            d.extend_from_slice(&marca.to_le_bytes());
            d.extend_from_slice(&donde.to_le_bytes());
            d.extend_from_slice(&cuanto.to_le_bytes());
        }
        d.resize(0x40, 0);
        d.extend_from_slice(b"INFO");
        d.extend_from_slice(&0xC0u32.to_le_bytes());
        d.extend_from_slice(&[2, con_vuelta as u8, 0, 0]);
        d.extend_from_slice(&22050u32.to_le_bytes());
        // La vuelta, a media trama: en la muestra 7003.
        d.extend_from_slice(&7003u32.to_le_bytes());
        d.extend_from_slice(&(tramas as u32 * 14).to_le_bytes());
        d.extend_from_slice(&0u32.to_le_bytes());
        // La tabla de canales (en 0x5C): dos, con lo suyo en 0x14 y 0x28.
        d.extend_from_slice(&2u32.to_le_bytes());
        for donde in [0x14u32, 0x28] {
            d.extend_from_slice(&0x7100u32.to_le_bytes());
            d.extend_from_slice(&donde.to_le_bytes());
        }
        for c in 0..2u32 {
            // Donde estan sus datos y sus coeficientes (a cero, detras).
            d.extend_from_slice(&0x1F00u32.to_le_bytes());
            d.extend_from_slice(&(c * por_canal as u32).to_le_bytes());
            d.extend_from_slice(&0x0300u32.to_le_bytes());
            d.extend_from_slice(&0x40u32.to_le_bytes());
            d.extend_from_slice(&0u32.to_le_bytes());
        }
        d.resize(0x100, 0);
        d.extend_from_slice(b"DATA");
        d.extend_from_slice(&(8 + por_canal as u32 * 2).to_le_bytes());
        for c in 0..2 {
            for _ in 0..tramas {
                d.extend_from_slice(&trama_dsp(if c == 0 { 7 } else { 4 }));
            }
        }
        let largo = (d.len() as u32).to_le_bytes();
        d[0xC..0x10].copy_from_slice(&largo);
        d
    }

    fn entera(c: &mut dyn Cancion) -> Vec<i16> {
        let mut todo = vec![0i16; HZ as usize * 2 * 4];
        let pares = c.tocar(&mut todo);
        todo.truncate(pares * 2);
        todo
    }

    #[test]
    fn el_adp_de_gamecube_suena_a_48000() {
        let d = adp_de_prueba();
        assert!(es_dtk(&d));
        let mut c = Dtk::abrir(&d).unwrap();
        assert_eq!(c.ficha().sistema, "GameCube");
        let m = entera(&mut c);
        // Un segundo menos lo que no llena una trama.
        let pares = m.len() / 2;
        assert!((44050..=44100).contains(&pares), "{pares}");
        let (izq, der) = ciclos(&m);
        assert!((1700..=1720).contains(&izq) && (3410..=3440).contains(&der), "{izq} {der}");
        assert!(m.iter().map(|v| v.unsigned_abs()).max().unwrap() > 28000);
        assert!(!c.al_bucle());
        // No se confunde con lo que no es: ceros, o un fichero cualquiera.
        assert!(!es_dtk(&vec![0u8; 8192]));
        assert!(!es_dtk(&(0..8192u32).map(|i| (i * 7) as u8).collect::<Vec<_>>()));
    }

    #[test]
    fn el_brstm_de_wii_suena_y_vuelve() {
        let d = brstm_de_prueba(true);
        let mut c = Nw::abrir_brstm(&d).unwrap();
        assert!(c.ficha().formato.starts_with("BRSTM (ADPCM, estereo, 32000 Hz)"), "{}", c.ficha().formato);
        assert!(c.ficha().en_bucle);
        let m = entera(&mut c);
        let total = (39 * 1792 + 896) as f64 / 32000.0;
        assert!(((m.len() / 2) as f64 / HZ as f64 - total).abs() < 0.001);
        assert_eq!(c.ficha().segundos().map(|s| (s * 100.0).round()), Some((total * 100.0).round()));
        // 14 muestras por ciclo a 32000 Hz: 2286 Hz.
        let (izq, der) = ciclos(&m);
        let espera = (2285.7 * total) as usize;
        assert!(izq.abs_diff(espera) <= 3, "{izq} {espera}");
        // La derecha, callada en los diez primeros bloques.
        let corte = (10.0 * 1792.0 / 32000.0 * HZ as f64) as usize;
        assert!(m[..(corte - 10) * 2].chunks(2).all(|p| p[1] == 0));
        assert!(der.abs_diff(espera * 30 / 40) <= 40, "{der}");
        // La vuelta es al bloque diez: ya suenan los dos lados.
        assert!(c.al_bucle());
        let mut mas = vec![0i16; 2000];
        assert_eq!(c.tocar(&mut mas), 1000);
        assert!(mas[100..].chunks(2).any(|p| p[1].unsigned_abs() > 20000));
        // Sin vuelta, no vuelve.
        let mut c = Nw::abrir_brstm(&brstm_de_prueba(false)).unwrap();
        entera(&mut c);
        assert!(!c.al_bucle());
    }

    #[test]
    fn el_bcwav_de_3ds_suena_y_vuelve_a_media_trama() {
        let d = bcwav_de_prueba(true);
        assert!(es_bxwav(&d));
        let mut c = Nw::abrir_bxwav(&d).unwrap();
        assert!(c.ficha().formato.starts_with("BCWAV (ADPCM, estereo, 22050 Hz)"), "{}", c.ficha().formato);
        assert_eq!(c.ficha().sistema, "Nintendo 3DS");
        let m = entera(&mut c);
        let pares = m.len() / 2;
        assert!((44050..=44100).contains(&pares), "{pares}");
        let (izq, der) = ciclos(&m);
        assert!((1570..=1580).contains(&izq), "{izq}");
        // La derecha: 4 arriba, 4 abajo, 4 arriba, 2 abajo: dos ciclos por
        // trama.
        assert!((3140..=3160).contains(&der), "{der}");
        // La vuelta cae en la muestra 7003: lo que suena despues es lo
        // mismo que sono alli la primera vez.
        assert!(c.al_bucle());
        let mut mas = vec![0i16; 4000];
        c.tocar(&mut mas);
        let mut otra = Nw::abrir_bxwav(&d).unwrap();
        let f = otra.fuente_de_prueba();
        for _ in 0..7003 {
            f.siguiente();
        }
        let mut segunda = Nw::abrir_bxwav(&d).unwrap();
        let g = segunda.fuente_de_prueba();
        while g.siguiente().is_some() {}
        assert!(g.al_bucle());
        for _ in 0..500 {
            assert_eq!(f.siguiente(), g.siguiente());
        }
    }

    #[test]
    fn sin_comprimir_tambien() {
        // Un bcwav de 16 bits, mono: una rampa.
        let mut d = bcwav_de_prueba(false);
        d[0x48] = 1;
        d[0x5C] = 1;
        let muestras = 22050 / 14 * 8 / 2;
        d[0x54..0x58].copy_from_slice(&(muestras as u32).to_le_bytes());
        for i in 0..muestras {
            d[0x108 + i * 2..0x108 + i * 2 + 2].copy_from_slice(&((i as i16) * 5).to_le_bytes());
        }
        let mut c = Nw::abrir_bxwav(&d).unwrap();
        assert!(c.ficha().formato.starts_with("BCWAV (16 bits, mono, 22050 Hz)"), "{}", c.ficha().formato);
        let m = entera(&mut c);
        assert!(m.chunks(2).all(|p| p[0] == p[1]));
        assert!(m.chunks(2).collect::<Vec<_>>().windows(2).all(|w| w[1][0] >= w[0][0]));
        assert!(*m.last().unwrap() > 30000);
        // Y lo que no se sabe, se dice.
        d[0x48] = 3;
        assert!(matches!(Nw::abrir_bxwav(&d), Err(Fallo::SinHacer(_))));
    }
}
