//! Los `.mib` de PlayStation 2: musica grabada (no programada), tal como la
//! guarda el sistema «Multistream» de Sony que usan muchos juegos. Es el
//! ADPCM de la PlayStation sin cabecera ninguna: tramas de 16 bytes (dos de
//! control y 28 muestras de 4 bits), con los dos canales alternandose en
//! trozos iguales.
//!
//! Como no hay cabecera, se reconoce por su forma: cada canal empieza con
//! una trama vacia, y la distancia entre la primera y la segunda dice de
//! que tamano son los trozos. Las marcas de las tramas dicen donde empieza
//! el tramo que se repite y donde acaba la cancion.
//!
//! La frecuencia de muestreo iria en un fichero `.mih` aparte que casi
//! nunca acompana al `.mib`: se toma la habitual, 44100 Hz. Unos pocos
//! juegos usan 48000 Hz, y sus canciones sonarian un poco lentas y graves.

use crate::nintendo::{Fuente, Grabada};
use crate::{Cancion, Fallo, Ficha, HZ};

/// Los filtros del ADPCM de la PlayStation, en sesentaicuatroavos.
pub(crate) const FILTROS: [(i32, i32); 5] = [(0, 0), (60, 0), (115, -52), (98, -55), (122, -60)];
const POR_TRAMA: usize = 28;

/// Descomprime una trama de 16 bytes. `previas` son las dos ultimas
/// muestras del canal, que se actualizan.
pub fn trama(t: &[u8], previas: &mut (i32, i32), salida: &mut [i16; POR_TRAMA]) {
    let despl = (t[0] & 15) as u32;
    let (f0, f1) = FILTROS[((t[0] >> 4) as usize).min(4)];
    for (i, s) in salida.iter_mut().enumerate() {
        let nibble = (t[2 + i / 2] >> ((i & 1) * 4)) & 15;
        // El nibble es la parte alta de un numero de 16 bits.
        let mut v = if despl <= 12 { (((nibble as i32) << 28) >> 16) >> despl } else { 0 };
        v += (previas.0 * f0 + previas.1 * f1 + 32) >> 6;
        v = v.clamp(-32768, 32767);
        previas.1 = previas.0;
        previas.0 = v;
        *s = v as i16;
    }
}

fn vacia(t: &[u8]) -> bool {
    t[0] == 0 && t[2..16].iter().all(|b| *b == 0)
}

/// El tamano de los trozos de cada canal, si el fichero tiene la forma de
/// un `.mib` de dos canales.
fn trozo(d: &[u8]) -> Option<usize> {
    if d.len() < 0x400 || !vacia(&d[..16]) || d[1] > 7 {
        return None;
    }
    let il = (4..=17).map(|b| 1usize << b).find(|il| d.len() >= il * 2 && vacia(&d[*il..*il + 16]))?;
    // Las primeras tramas tienen que parecer ADPCM: filtros que existen y
    // marcas conocidas; y algo de sonido, que un fichero de ceros no es.
    let tramas = d.chunks_exact(16).take(256);
    let bien = tramas.clone().all(|t| t[0] >> 4 <= 4 && t[1] <= 7);
    let con_sonido = tramas.filter(|t| !vacia(t)).count() >= 8;
    (bien && con_sonido).then_some(il)
}

pub fn es_mib(d: &[u8]) -> bool {
    trozo(d).is_some()
}

pub struct Mib {
    datos: Vec<u8>,
    trozo: usize,
    /// La trama (de cada canal) que toca, la del final y la de la vuelta.
    pos: usize,
    fin: usize,
    vuelta: Option<usize>,
    previas: [(i32, i32); 2],
    buf: [[i16; POR_TRAMA]; 2],
    /// Cuantas muestras del bufer se han dado ya.
    dadas: usize,
    ficha: Ficha,
}

impl Mib {
    /// Donde esta en el fichero la trama `n` del canal `c`.
    fn donde(&self, n: usize, c: usize) -> usize {
        let por_trozo = self.trozo / 16;
        ((n / por_trozo) * 2 + c) * self.trozo + (n % por_trozo) * 16
    }

    pub fn abrir(d: &[u8]) -> Result<Mib, Fallo> {
        let trozo = trozo(d).ok_or(Fallo::Desconocido)?;
        let mut m = Mib { datos: d.to_vec(), trozo, pos: 0, fin: 0, vuelta: None, previas: [(0, 0); 2], buf: [[0; POR_TRAMA]; 2], dadas: POR_TRAMA, ficha: Ficha::default() };
        // Se recorre el primer canal: la marca 4 senala donde empieza la
        // vuelta y la 1 el final. Sin final, hasta donde haya los dos
        // canales enteros.
        let mut n = 0;
        loop {
            let en = m.donde(n, 1);
            if en + 16 > d.len() {
                break;
            }
            let marca = d[m.donde(n, 0) + 1];
            if marca & 4 != 0 && m.vuelta.is_none() {
                m.vuelta = Some(n);
            }
            if marca & 1 != 0 {
                break;
            }
            n += 1;
        }
        if n == 0 {
            return Err(Fallo::Roto("no trae ni una trama de sonido".into()));
        }
        m.fin = n;
        m.ficha = Ficha {
            formato: "MIB (ADPCM de PlayStation 2, 44100 Hz)".into(),
            sistema: "PlayStation 2".into(),
            muestras: Some((n * POR_TRAMA) as u64),
            en_bucle: m.vuelta.is_some(),
            ..Default::default()
        };
        Ok(m)
    }
}

impl Cancion for Mib {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let mut hechos = 0;
        while hechos < pares {
            if self.dadas >= POR_TRAMA {
                if self.pos >= self.fin {
                    break;
                }
                for c in 0..2 {
                    let en = self.donde(self.pos, c);
                    trama(&self.datos[en..en + 16], &mut self.previas[c], &mut self.buf[c]);
                }
                self.pos += 1;
                self.dadas = 0;
            }
            salida[hechos * 2] = self.buf[0][self.dadas];
            salida[hechos * 2 + 1] = self.buf[1][self.dadas];
            self.dadas += 1;
            hechos += 1;
        }
        hechos
    }

    fn reiniciar(&mut self) {
        self.pos = 0;
        self.previas = [(0, 0); 2];
        self.dadas = POR_TRAMA;
    }

    fn vuelta_muestras(&self) -> Option<u64> {
        let v = self.vuelta? as u64 * POR_TRAMA as u64;
        self.ficha.muestras.map(|m| m.saturating_sub(v)).filter(|m| *m > 0)
    }

    fn al_bucle(&mut self) -> bool {
        match self.vuelta {
            Some(v) if self.pos >= self.fin => {
                self.pos = v;
                self.dadas = POR_TRAMA;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Un `.mib` con trozos de 0x400: por la izquierda una onda cuadrada de
    /// 28 muestras por ciclo (1575 Hz) y por la derecha de 14 (3150 Hz).
    /// Dura 512 tramas, con la vuelta en la 128.
    pub fn mib_de_prueba() -> Vec<u8> {
        let il = 0x400;
        let por_trozo = il / 16;
        let tramas = 512;
        let mut d = vec![0u8; (tramas / por_trozo) * 2 * il + il];
        for n in 0..=tramas {
            for c in 0..2 {
                let en = ((n / por_trozo) * 2 + c) * il + (n % por_trozo) * 16;
                if en + 16 > d.len() {
                    continue;
                }
                let t = &mut d[en..en + 16];
                t[1] = if n == tramas { 1 } else if n == 128 { 6 } else { 2 };
                if n == 0 || n == tramas {
                    continue;
                }
                // Sin filtro ni desplazamiento, el 4 vale 16384 y el 0xC,
                // -16384.
                for (i, b) in t[2..].iter_mut().enumerate() {
                    *b = if c == 0 {
                        if i < 7 { 0x44 } else { 0xCC }
                    } else if (i * 2 / 7) % 2 == 0 {
                        0x44
                    } else {
                        0xCC
                    };
                }
            }
        }
        d
    }


    /// Un `.vag` de `tramas` tramas: una onda cuadrada de 28 muestras por
    /// ciclo a 22050 Hz, con la marca de la vuelta a la mitad si se dice.
    pub fn vag_de_prueba(tramas: usize, con_vuelta: bool) -> Vec<u8> {
        let mut d = b"VAGp".to_vec();
        d.extend_from_slice(&0x20u32.to_be_bytes()); // version 2.0
        d.extend_from_slice(&0u32.to_be_bytes());
        d.extend_from_slice(&((tramas * VAG_TROZO) as u32).to_be_bytes());
        d.extend_from_slice(&22050u32.to_be_bytes());
        d.resize(0x20, 0);
        d.extend_from_slice(b"Una prueba\0\0\0\0\0\0");
        d.resize(VAG_INICIO, 0);
        for n in 0..tramas {
            let mut t = [0u8; VAG_TROZO];
            t[1] = if n == tramas - 1 { 1 } else if con_vuelta && n == tramas / 2 { 6 } else { 2 };
            // Sin filtro ni desplazamiento: el 4 vale 16384 y el 0xC, -16384.
            for (i, b) in t[2..].iter_mut().enumerate() {
                *b = if i < 7 { 0x44 } else { 0xCC };
            }
            d.extend_from_slice(&t);
        }
        d
    }

    #[test]
    fn un_vag_suena_y_vuelve_donde_dice_su_marca() {
        let d = vag_de_prueba(200, true);
        assert!(es_vag(&d));
        let mut c = abrir_vag(&d).unwrap();
        assert_eq!(c.ficha().titulo, "Una prueba");
        assert!(c.ficha().formato.contains("22050 Hz"), "{}", c.ficha().formato);
        assert!(c.ficha().en_bucle);
        assert_eq!(c.vuelta_muestras(), Some(100 * 28 * HZ as u64 / 22050));
        let mut m = vec![0i16; HZ as usize * 2];
        let n = c.tocar(&mut m);
        // 200 tramas de 28 muestras a 22050 Hz.
        assert_eq!(n as u64, 200 * 28 * HZ as u64 / 22050);
        let izq: Vec<i16> = m[..n * 2].chunks_exact(2).map(|p| p[0]).collect();
        let cruces = izq.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
        // 28 muestras por ciclo a 22050 Hz: 787 Hz durante 0.254 s.
        assert!((195..=205).contains(&cruces), "{cruces} ciclos");
        assert!(m[..n * 2].chunks_exact(2).all(|p| p[0] == p[1]));
        assert!(c.al_bucle());
        // Sin la marca de vuelta, no vuelve.
        let mut c = abrir_vag(&vag_de_prueba(50, false)).unwrap();
        assert!(!c.ficha().en_bucle);
        assert!(!c.al_bucle());
    }
    #[test]
    fn un_mib_se_reconoce_por_su_forma_y_suena_por_sus_dos_canales() {
        let d = mib_de_prueba();
        assert!(es_mib(&d));
        let mut c = crate::abrir(&d).unwrap();
        let f = c.ficha().clone();
        assert_eq!((f.sistema.as_str(), f.muestras, f.en_bucle), ("PlayStation 2", Some(512 * 28), true));
        let mut s = vec![0i16; 512 * 28 * 2 + 1000];
        assert_eq!(c.tocar(&mut s), 512 * 28);
        let hz = crate::pruebas_comunes::frecuencia(&s[200..28000], 0);
        assert!((hz - 1575.0).abs() < 8.0, "{hz} Hz");
        assert!(s[200..28000].iter().step_by(2).all(|v| v.abs() == 16384));
        // La vuelta: desde la trama 128 hasta el final.
        assert!(c.al_bucle());
        assert_eq!(c.tocar(&mut s), (512 - 128) * 28);
        // Lo que no tiene esa forma no pasa: ni ceros ni ruido.
        assert!(!es_mib(&vec![0u8; 0x4000]) && !es_mib(&vec![0x55u8; 0x4000]));
    }

    #[test]
    fn los_filtros_del_adpcm() {
        // Con el filtro 1 (60/64 de la muestra anterior) y todos los
        // codigos a cero, la senal se va apagando.
        let mut t = [0u8; 16];
        t[0] = 0x10;
        let mut previas = (16000, 0);
        let mut s = [0i16; 28];
        trama(&t, &mut previas, &mut s);
        assert_eq!((s[0], s[1]), (15000, 14063));
        assert!(s[27] < 3000 && s[27] > 0);
        // El desplazamiento reparte el codigo: 7 << 12 >> 4.
        t[0] = 0x04;
        t[2] = 0x97;
        let mut previas = (0, 0);
        trama(&t, &mut previas, &mut s);
        assert_eq!((s[0], s[1]), (0x700, -0x700));
    }
}

// ---------------------------------------------------------------------
// VAG: el formato del kit de desarrollo de Sony
// ---------------------------------------------------------------------

/// Donde empieza el sonido de un `.vag` corriente.
const VAG_INICIO: usize = 0x30;
/// Cada canal va en trozos de este tamano, uno detras de otro.
const VAG_TROZO: usize = 0x10;

fn be32(d: &[u8], en: usize) -> u32 {
    d.get(en..en + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0)
}

pub fn es_vag(d: &[u8]) -> bool {
    d.len() > VAG_INICIO + 16 && d.starts_with(b"VAGp")
}

/// Un `.vag`: el ADPCM de la PlayStation con una cabecera de 48 bytes que
/// dice la frecuencia y cuanto ocupa. Lo usan los juegos de PlayStation,
/// PS2, PSP y Vita. Donde da la vuelta no lo dice la cabecera: va en las
/// marcas de cada trama, como en los `.mib`.
///
/// Sigue lo que hace vgmstream (`meta/vag.c`) con los `.vag` corrientes.
pub struct Vag {
    datos: Vec<u8>,
    canales: usize,
    /// Tramas de cada canal, la del final y la de la vuelta.
    pos: usize,
    fin: usize,
    vuelta: Option<usize>,
    previas: [(i32, i32); 2],
    buf: [[i16; POR_TRAMA]; 2],
    dadas: usize,
}

impl Vag {
    pub fn abrir(d: &[u8]) -> Result<Grabada<Vag>, Fallo> {
        if !es_vag(d) {
            return Err(Fallo::Desconocido);
        }
        let version = be32(d, 4);
        let hz = be32(d, 0x10);
        if !(1000..=96000).contains(&hz) {
            return Err(Fallo::Roto(format!("dice una frecuencia imposible ({hz} Hz)")));
        }
        // Los de PS Vita y PS4 dicen los canales; los demas son de uno.
        let canales = if matches!(version, 0x0002_0001 | 0x0003_0000) { (d[0x1E] as usize).max(1) } else { 1 };
        if canales > 2 {
            return Err(Fallo::SinHacer(format!("un VAG de {canales} canales")));
        }
        // Lo que dice la cabecera que ocupa cada canal, recortado a lo que
        // hay de fichero.
        let por_canal = (be32(d, 0x0C) as usize / canales / VAG_TROZO).min((d.len() - VAG_INICIO) / (VAG_TROZO * canales));
        if por_canal == 0 {
            return Err(Fallo::Roto("no trae sonido".into()));
        }
        // Las marcas: la 4 dice donde empieza la vuelta y la 1 donde acaba.
        let (mut fin, mut vuelta) = (por_canal, None);
        for n in 0..por_canal {
            let marca = d[VAG_INICIO + n * VAG_TROZO * canales + 1];
            if marca & 4 != 0 && vuelta.is_none() {
                vuelta = Some(n);
            }
            if marca & 1 != 0 {
                fin = n + 1;
                break;
            }
        }
        if vuelta.is_some_and(|v| v >= fin) {
            vuelta = None;
        }
        let cuantos = if canales == 1 { "mono" } else { "estereo" };
        let ficha = Ficha {
            formato: format!("VAG (ADPCM de PlayStation, {cuantos}, {hz} Hz)"),
            titulo: String::from_utf8_lossy(&d[0x20..0x30]).trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string(),
            muestras: Some((fin * POR_TRAMA) as u64 * HZ as u64 / hz as u64),
            en_bucle: vuelta.is_some(),
            ..Default::default()
        };
        crate::debug!("vag", "version {version:#010x}, {canales} canal(es), {hz} Hz, {fin} tramas, vuelta {vuelta:?}");
        let vuelta_hz = vuelta.map(|v| ((fin - v) * POR_TRAMA) as u64 * HZ as u64 / hz as u64);
        crate::debug!("vag", "version {version:#010x}, {canales} canal(es), {hz} Hz, {fin} tramas, vuelta {vuelta:?}");
        let vag = Vag { datos: d.to_vec(), canales, pos: 0, fin, vuelta, previas: [(0, 0); 2], buf: [[0; POR_TRAMA]; 2], dadas: POR_TRAMA };
        Ok(Grabada::con_vuelta(vag, hz, ficha, vuelta_hz))
    }

    /// Donde esta en el fichero la trama `n` del canal `c`.
    fn donde(&self, n: usize, c: usize) -> usize {
        VAG_INICIO + (n * self.canales + c) * VAG_TROZO
    }
}

impl Fuente for Vag {
    fn siguiente(&mut self) -> Option<(i16, i16)> {
        if self.dadas >= POR_TRAMA {
            if self.pos >= self.fin {
                return None;
            }
            for c in 0..self.canales {
                let en = self.donde(self.pos, c);
                let mut t = [0u8; VAG_TROZO];
                let hay = self.datos.get(en..en + VAG_TROZO)?;
                t.copy_from_slice(hay);
                let (previas, buf) = (&mut self.previas[c], &mut self.buf[c]);
                trama(&t, previas, buf);
            }
            self.pos += 1;
            self.dadas = 0;
        }
        let i = self.dadas;
        self.dadas += 1;
        Some((self.buf[0][i], self.buf[self.canales - 1][i]))
    }

    fn reiniciar(&mut self) {
        self.pos = 0;
        self.previas = [(0, 0); 2];
        self.dadas = POR_TRAMA;
    }

    fn al_bucle(&mut self) -> bool {
        match self.vuelta {
            Some(v) => {
                self.pos = v;
                self.dadas = POR_TRAMA;
                true
            }
            None => false,
        }
    }
}

/// Abre un `.vag` como cancion.
pub fn abrir_vag(d: &[u8]) -> Result<Box<dyn Cancion>, Fallo> {
    Vag::abrir(d).map(|c| Box::new(c) as Box<dyn Cancion>)
}
