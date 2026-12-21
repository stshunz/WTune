//! Los `.s98`: volcados de registros de los ordenadores japoneses (PC-88,
//! PC-98, X1, MSX) y de alguna recreativa. Es el primo del VGM: lleva
//! escrito, chip a chip, que registro se escribio y cuando, pero contando
//! el tiempo en «ticks» de la duracion que diga la cabecera (una centesima
//! de segundo, normalmente) en vez de en muestras.
//!
//! Los chips que puede traer son los que ya tiene WTune: YM2149 y
//! AY-3-8910, YM2203 (OPN), YM2612 (OPN2), YM2608 (OPNA, con su percusion),
//! YM2151 (OPM), YM2413 (OPLL), YM3526 (OPL), YM3812 (OPL2), YMF262 (OPL3)
//! y SN76489.
//!
//! Sigue al reproductor de libvgm (`s98player.cpp`): los mismos relojes,
//! los mismos divisores y la misma cuenta del tiempo.

use crate::ay::Ay;
use crate::opl::{self, Opl};
use crate::opn::{self, Opn};
use crate::sn76489::Sn76489;
use crate::ym2151::Ym2151;
use crate::ym2413::Ym2413;
use crate::ym2612::Ym2612;
use crate::{Cancion, Fallo, Ficha, Remuestreo, HZ};

/// El reloj del YM2608 cuando el fichero no dice nada.
const RELOJ_POR_DEFECTO: u32 = 7_987_200;
/// Lo que se deja sonar como mucho si el fichero no dice cuanto dura.
const TOPE_SEGUNDOS: u64 = 60 * 15;

pub fn es_s98(d: &[u8]) -> bool {
    d.len() > 0x20 && d.starts_with(b"S98") && (b'0'..=b'3').contains(&d[3])
}

fn le32(d: &[u8], en: usize) -> u32 {
    d.get(en..en + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0)
}

/// Un chip del fichero, con lo que haga falta para llevarlo a `HZ`.
enum Chip {
    /// El AY y el YM2149, que van a su propio ritmo.
    Ay(Box<Ay>, Remuestreo),
    Opn(Box<Opn>),
    Opn2(Box<Ym2612>),
    Opm(Box<Ym2151>),
    Opll(Box<Ym2413>),
    Opl(Box<Opl>),
    Sn(Box<Sn76489>, Remuestreo),
    /// Un chip que se entiende pero no se sabe tocar: se calla.
    Sin,
}

impl Chip {
    /// Monta el chip numero `tipo` del S98 con su reloj.
    fn nuevo(tipo: u32, reloj: u32) -> Chip {
        match tipo {
            // El YM2149 divide su reloj entre dos por dentro, y al
            // AY-3-8910 se lo divide el reproductor: los dos acaban dando un
            // paso cada dieciseis ciclos del reloj que dice el fichero.
            1 | 15 => Chip::Ay(Box::new(Ay::nuevo()), Remuestreo::nuevo(reloj as f64 / 16.0)),
            2 => Chip::Opn(Box::new(Opn::nuevo(opn::Clase::Ym2203, reloj))),
            3 => Chip::Opn2(Box::new(Ym2612::nuevo(reloj))),
            4 => Chip::Opn(Box::new(Opn::nuevo(opn::Clase::Ym2608, reloj))),
            5 => Chip::Opm(Box::new(Ym2151::nuevo(reloj))),
            6 => Chip::Opll(Box::new(Ym2413::nuevo(reloj))),
            7 => Chip::Opl(Box::new(Opl::nuevo(opl::Clase::Ym3526, reloj))),
            8 => Chip::Opl(Box::new(Opl::nuevo(opl::Clase::Ym3812, reloj))),
            9 => Chip::Opl(Box::new(Opl::nuevo(opl::Clase::Ymf262, reloj))),
            16 => Chip::Sn(Box::new(Sn76489::nuevo()), Remuestreo::nuevo(reloj as f64 / 16.0)),
            _ => Chip::Sin,
        }
    }

    fn nombre(tipo: u32) -> &'static str {
        match tipo {
            1 => "YM2149",
            2 => "YM2203",
            3 => "YM2612",
            4 => "YM2608",
            5 => "YM2151",
            6 => "YM2413",
            7 => "YM3526",
            8 => "YM3812",
            9 => "YMF262",
            15 => "AY-3-8910",
            16 => "SN76489",
            _ => "un chip que no se conoce",
        }
    }

    fn escribir(&mut self, puerto: u8, reg: u8, v: u8) {
        match self {
            Chip::Ay(chip, _) => chip.escribir(reg, v),
            Chip::Opn(chip) => chip.escribir(puerto, reg, v),
            Chip::Opn2(chip) => chip.escribir(puerto, reg, v),
            Chip::Opm(chip) => chip.escribir(reg, v),
            Chip::Opll(chip) => chip.escribir(reg, v),
            Chip::Opl(chip) => chip.escribir_en(puerto, reg, v),
            // El SN76489 no tiene registros: el valor va tal cual. El
            // registro 1 es el estereo de la Game Gear.
            Chip::Sn(chip, _) => {
                if reg == 1 {
                    chip.estereo = v;
                } else {
                    chip.escribir(v);
                }
            }
            Chip::Sin => {}
        }
    }

    fn muestra(&mut self) -> (f64, f64) {
        match self {
            Chip::Ay(chip, rem) => loop {
                let [a, b, c] = chip.paso();
                let v = (a + b + c) / 3.0;
                if let Some(m) = rem.paso(v, v) {
                    break m;
                }
            },
            Chip::Opn(chip) => chip.muestra(),
            Chip::Opn2(chip) => chip.muestra(),
            Chip::Opm(chip) => chip.muestra(),
            Chip::Opll(chip) => {
                let m = chip.muestra();
                (m, m)
            }
            Chip::Opl(chip) => chip.muestra_estereo(),
            Chip::Sn(chip, rem) => loop {
                chip.paso();
                let (l, r) = chip.lados();
                if let Some(m) = rem.paso(l, r) {
                    break m;
                }
            },
            Chip::Sin => (0.0, 0.0),
        }
    }
}

pub struct S98 {
    datos: Vec<u8>,
    /// Donde empiezan las ordenes y donde esta la vuelta.
    desde: usize,
    vuelta: Option<usize>,
    pos: usize,
    /// Los chips tal como vienen en la cabecera (tipo y reloj), para poder
    /// montarlos otra vez al volver a empezar.
    como: Vec<(u32, u32)>,
    chips: Vec<Chip>,
    /// Muestras de salida por cada tick, y las que faltan para la siguiente
    /// orden.
    por_tick: f64,
    espera: f64,
    acabada: bool,
    hechas: u64,
    tope: u64,
    muestras_vuelta: Option<u64>,
    ficha: Ficha,
}

/// Un numero de longitud variable: siete bits por byte, el alto dice que
/// sigue.
fn variable(d: &[u8], pos: &mut usize) -> u64 {
    let (mut v, mut desplaza) = (0u64, 0u32);
    loop {
        let b = d.get(*pos).copied().unwrap_or(0);
        *pos += 1;
        v |= ((b & 0x7F) as u64) << desplaza;
        desplaza += 7;
        if b & 0x80 == 0 || desplaza >= 63 || *pos >= d.len() {
            return v;
        }
    }
}

/// Recorre las ordenes sin tocar nada: cuantos ticks dura y en cual da la
/// vuelta.
fn contar(d: &[u8], desde: usize, vuelta: Option<usize>) -> (u64, Option<u64>) {
    let (mut ticks, mut en_la_vuelta) = (0u64, None);
    let mut pos = desde;
    while pos < d.len() {
        if Some(pos) == vuelta {
            en_la_vuelta = Some(ticks);
        }
        let orden = d[pos];
        pos += 1;
        match orden {
            0xFF => ticks += 1,
            0xFE => ticks += 2 + variable(d, &mut pos),
            0xFD => break,
            _ => pos += 2,
        }
    }
    (ticks, en_la_vuelta)
}

impl S98 {
    pub fn abrir(d: &[u8]) -> Result<S98, Fallo> {
        if !es_s98(d) {
            return Err(Fallo::Desconocido);
        }
        let version = d[3] - b'0';
        let (mut mult, mut div) = (le32(d, 4), le32(d, 8));
        if le32(d, 0x0C) != 0 {
            return Err(Fallo::SinHacer("un S98 comprimido".into()));
        }
        let etiquetas = le32(d, 0x10) as usize;
        let desde = le32(d, 0x14) as usize;
        let vuelta = le32(d, 0x18) as usize;
        if version < 2 {
            // Las versiones viejas no dicen el ritmo: es el de siempre.
            mult = 0;
            div = 0;
        }
        if mult == 0 {
            mult = 10;
        }
        if div == 0 {
            div = 1000;
        }
        // Los chips: una ficha de 16 bytes por cada uno. La version 2 los
        // lista hasta que uno dice «ninguno»; la 3 dice cuantos hay.
        let mut como: Vec<(u32, u32)> = Vec::new();
        if version >= 2 {
            let cuantos = if version >= 3 { le32(d, 0x1C) as usize } else { usize::MAX };
            for n in 0..cuantos.min(64) {
                let en = 0x20 + n * 0x10;
                if en + 0x10 > d.len() || en + 0x10 > desde.max(0x20) {
                    break;
                }
                let tipo = le32(d, en);
                if tipo == 0 {
                    break;
                }
                como.push((tipo, le32(d, en + 4)));
            }
        }
        if como.is_empty() {
            como.push((4, RELOJ_POR_DEFECTO));
        }
        for (_tipo, reloj) in como.iter_mut() {
            if *reloj == 0 {
                *reloj = RELOJ_POR_DEFECTO;
            }
        }
        if desde >= d.len() {
            return Err(Fallo::Roto("las ordenes empiezan fuera del fichero".into()));
        }
        let vuelta = (vuelta >= desde && vuelta < d.len()).then_some(vuelta);
        let (ticks, en_la_vuelta) = contar(d, desde, vuelta);
        let por_tick = HZ as f64 * mult as f64 / div as f64;
        let muestras = (ticks as f64 * por_tick) as u64;
        // La vuelta de un S98 no dice cuantas veces se repite: se toca una
        // vez entera y se deja que el reproductor la repita.
        let muestras_vuelta = en_la_vuelta.filter(|v| ticks > *v).map(|v| ((ticks - v) as f64 * por_tick) as u64);
        let (titulo, juego, autor, sistema) = etiquetas_de(d, etiquetas, version);
        let lista: Vec<String> = como.iter().map(|(t, r)| format!("{} a {:.3} MHz", Chip::nombre(*t), *r as f64 / 1e6)).collect();
        crate::debug!("s98", "version {version}, tick de {mult}/{div} s ({por_tick:.1} muestras), {ticks} ticks, vuelta en {en_la_vuelta:?}, chips: {}", lista.join(", "));
        let desconocidos: Vec<String> = como.iter().filter(|(t, _)| !matches!(t, 1..=9 | 15 | 16)).map(|(t, _)| format!("{t}")).collect();
        if !desconocidos.is_empty() {
            crate::warn!("s98", "trae chips que no se conocen (numeros {}): se quedan callados", desconocidos.join(", "));
        }
        let chips = como.iter().map(|(t, r)| Chip::nuevo(*t, *r)).collect();
        let ficha = Ficha {
            formato: format!("S98 v{version} ({})", lista.iter().map(|l| l.split(' ').next().unwrap_or("")).collect::<Vec<_>>().join(" + ")),
            titulo,
            juego,
            autor,
            sistema,
            muestras: (muestras > 0).then_some(muestras),
            en_bucle: muestras_vuelta.is_some(),
        };
        Ok(S98 {
            datos: d.to_vec(),
            desde,
            vuelta,
            pos: desde,
            como,
            chips,
            por_tick,
            espera: 0.0,
            acabada: false,
            hechas: 0,
            tope: muestras.max(1).min(TOPE_SEGUNDOS * HZ as u64).max(if muestras > 0 { muestras } else { TOPE_SEGUNDOS * HZ as u64 }),
            muestras_vuelta,
            ficha,
        })
    }

    /// Hace ordenes hasta que toque esperar.
    fn hasta_la_espera(&mut self) {
        while self.espera < 1.0 && !self.acabada {
            let Some(orden) = self.datos.get(self.pos).copied() else {
                self.acabada = true;
                return;
            };
            self.pos += 1;
            match orden {
                0xFF => self.espera += self.por_tick,
                0xFE => {
                    let mut pos = self.pos;
                    let ticks = 2 + variable(&self.datos, &mut pos);
                    self.pos = pos;
                    self.espera += ticks as f64 * self.por_tick;
                }
                0xFD => self.acabada = true,
                _ => {
                    let (cual, puerto) = ((orden >> 1) as usize, orden & 1);
                    let reg = self.datos.get(self.pos).copied().unwrap_or(0);
                    let v = self.datos.get(self.pos + 1).copied().unwrap_or(0);
                    self.pos += 2;
                    if let Some(chip) = self.chips.get_mut(cual) {
                        chip.escribir(puerto, reg, v);
                    }
                }
            }
        }
    }
}

impl Cancion for S98 {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let mut hechos = 0;
        while hechos < pares && self.hechas < self.tope {
            if self.espera < 1.0 {
                if self.acabada {
                    break;
                }
                self.hasta_la_espera();
                continue;
            }
            let (mut izq, mut der) = (0.0, 0.0);
            for chip in self.chips.iter_mut() {
                let (l, r) = chip.muestra();
                izq += l;
                der += r;
            }
            salida[hechos * 2] = crate::a_i16(izq);
            salida[hechos * 2 + 1] = crate::a_i16(der);
            hechos += 1;
            self.hechas += 1;
            self.espera -= 1.0;
        }
        hechos
    }

    fn reiniciar(&mut self) {
        self.pos = self.desde;
        self.espera = 0.0;
        self.acabada = false;
        self.hechas = 0;
        self.chips = self.como.iter().map(|(t, r)| Chip::nuevo(*t, *r)).collect();
    }

    fn vuelta_muestras(&self) -> Option<u64> {
        self.muestras_vuelta
    }

    fn al_bucle(&mut self) -> bool {
        match self.vuelta {
            Some(v) if self.acabada || self.hechas >= self.tope => {
                self.pos = v;
                self.acabada = false;
                self.hechas = 0;
                true
            }
            _ => false,
        }
    }
}

/// El titulo y lo demas: en las versiones viejas, el titulo a secas; en la
/// 3, lineas «clave=valor» como las de un PSF.
fn etiquetas_de(d: &[u8], en: usize, version: u8) -> (String, String, String, String) {
    if en == 0 || en >= d.len() {
        return Default::default();
    }
    let trozo = &d[en..];
    let hasta = trozo.iter().position(|b| *b == 0).unwrap_or(trozo.len());
    let texto = &trozo[..hasta];
    let limpio = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    if version < 3 {
        return (limpio(texto), String::new(), String::new(), String::new());
    }
    let Some(cuerpo) = texto.strip_prefix(b"[S98]") else {
        crate::debug!("s98", "las etiquetas no empiezan por «[S98]»: se dejan");
        return Default::default();
    };
    // Si no trae la marca de UTF-8 estara en Shift-JIS, que no se sabe
    // leer: lo que no sea ASCII se queda como esta.
    let cuerpo = cuerpo.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(cuerpo);
    let (mut titulo, mut juego, mut autor, mut sistema) = Default::default();
    for linea in cuerpo.split(|b| *b == b'\n' || *b == b'\r') {
        let Some(igual) = linea.iter().position(|b| *b == b'=') else { continue };
        let clave = limpio(&linea[..igual]).to_uppercase();
        let valor = limpio(&linea[igual + 1..]);
        match clave.as_str() {
            "TITLE" => titulo = valor,
            "GAME" => juego = valor,
            "ARTIST" => autor = valor,
            "SYSTEM" => sistema = valor,
            _ => {}
        }
    }
    (titulo, juego, autor, sistema)
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Un S98 de la version 3 con un chip y estas ordenes.
    pub fn s98(tipo: u32, reloj: u32, ordenes: &[u8], etiquetas: &str) -> Vec<u8> {
        let desde = 0x30 + etiquetas.len() + if etiquetas.is_empty() { 0 } else { 6 };
        let mut d = b"S983".to_vec();
        d.extend(10u32.to_le_bytes()); // un tick, una centesima de segundo
        d.extend(1000u32.to_le_bytes());
        d.extend(0u32.to_le_bytes()); // sin comprimir
        d.extend((if etiquetas.is_empty() { 0 } else { 0x30u32 }).to_le_bytes());
        d.extend((desde as u32).to_le_bytes());
        d.extend(0u32.to_le_bytes()); // sin vuelta
        d.extend(1u32.to_le_bytes()); // un chip
        d.extend(tipo.to_le_bytes());
        d.extend(reloj.to_le_bytes());
        d.extend([0u8; 8]);
        if !etiquetas.is_empty() {
            d.extend(b"[S98]");
            d.extend(etiquetas.as_bytes());
            d.push(0);
        }
        d.extend(ordenes);
        d
    }

    /// Las ordenes para esperar `ticks` ticks.
    pub fn esperar(ticks: u64) -> Vec<u8> {
        let mut o = Vec::new();
        for _ in 0..ticks {
            o.push(0xFF);
        }
        o
    }

    fn tocar(c: &mut dyn Cancion, pares: usize) -> Vec<i16> {
        let mut m = vec![0i16; pares * 2];
        let n = c.tocar(&mut m);
        m.truncate(n * 2);
        m
    }

    /// Cuantas veces cruza la onda su propia media hacia arriba: el AY saca
    /// una onda que no baja de cero, asi que no vale mirar el cero.
    fn cruces(m: &[i16], lado: usize) -> usize {
        let v: Vec<i32> = m.chunks_exact(2).map(|p| p[lado] as i32).collect();
        let media = v.iter().sum::<i32>() / v.len().max(1) as i32;
        v.windows(2).filter(|w| w[0] < media && w[1] >= media).count()
    }

    #[test]
    fn un_s98_de_ay_suena_a_su_nota() {
        // El AY del MSX: 1789772 Hz. Periodo 254 -> 440 Hz.
        let mut o = Vec::new();
        for (r, v) in [(0u8, 254u8), (1, 0), (7, 0xFE), (8, 15)] {
            o.extend_from_slice(&[0x00, r, v]);
        }
        o.extend(esperar(200));
        o.push(0xFD);
        let d = s98(15, 1789772 * 2, &o, "TITLE=Una prueba\nARTIST=Nadie\n");
        assert!(es_s98(&d));
        let mut c = crate::abrir(&d).unwrap();
        assert_eq!(c.ficha().titulo, "Una prueba");
        assert_eq!(c.ficha().autor, "Nadie");
        assert!(c.ficha().formato.contains("AY-3-8910"), "{}", c.ficha().formato);
        // 200 ticks de una centesima: dos segundos.
        assert_eq!(c.ficha().muestras, Some(HZ as u64 * 2));
        let m = tocar(c.as_mut(), HZ as usize);
        assert_eq!(m.len(), HZ as usize * 2);
        let n = cruces(&m, 0);
        assert!((435..=445).contains(&n), "{n} Hz");
        assert!(m.chunks_exact(2).all(|p| p[0] == p[1]));
    }

    #[test]
    fn un_s98_de_opna_toca_su_percusion() {
        // El bombo del YM2608, que esta en la ROM que lleva el chip dentro.
        let mut o = Vec::new();
        for (r, v) in [(0x11u8, 0x3Fu8), (0x18, 0xDF), (0x10, 0x01)] {
            o.extend_from_slice(&[0x00, r, v]);
        }
        o.extend(esperar(50));
        o.push(0xFD);
        let d = s98(4, RELOJ_POR_DEFECTO, &o, "");
        let mut c = crate::abrir(&d).unwrap();
        assert!(c.ficha().formato.contains("YM2608"));
        let m = tocar(c.as_mut(), HZ as usize / 2);
        let pico = m.iter().map(|v| v.unsigned_abs()).max().unwrap();
        assert!(pico > 1000, "la percusion no suena (pico {pico})");
        // Y suena solo al principio: el bombo dura poco.
        let cola = m[m.len() / 2..].iter().map(|v| v.unsigned_abs()).max().unwrap();
        assert!(cola < pico / 4, "el bombo no se acaba (pico {pico}, cola {cola})");
    }

    #[test]
    fn el_tiempo_y_la_vuelta_salen_de_la_cabecera() {
        // Ciento cincuenta ticks, con la vuelta a la mitad.
        let mut o = esperar(100);
        o.push(0xFE); // y cuarenta y ocho mas: 2 + 46
        o.push(46);
        o.extend(esperar(2));
        o.push(0xFD);
        let mut d = s98(2, 3_993_600, &o, "");
        let desde = le32(&d, 0x14) as usize;
        let vuelta = (desde + 50) as u32;
        d[0x18..0x1C].copy_from_slice(&vuelta.to_le_bytes());
        let mut c = crate::abrir(&d).unwrap();
        assert_eq!(c.ficha().muestras, Some(HZ as u64 * 150 / 100));
        assert!(c.ficha().en_bucle);
        assert_eq!(c.vuelta_muestras(), Some(HZ as u64 * 100 / 100));
        // Se toca entera y se vuelve.
        let m = tocar(c.as_mut(), HZ as usize * 3);
        assert_eq!(m.len() / 2, HZ as usize * 150 / 100);
        assert!(c.al_bucle());
        assert_eq!(tocar(c.as_mut(), 100).len(), 200);
        // Un fichero comprimido se dice que no esta hecho.
        let mut roto = s98(2, 3_993_600, &o, "");
        roto[0x0C] = 1;
        assert!(matches!(crate::abrir(&roto), Err(Fallo::SinHacer(_))));
    }
}
