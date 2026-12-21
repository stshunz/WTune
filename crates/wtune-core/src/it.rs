//! Modulos de Impulse Tracker (`.it`).
//!
//! Es el ultimo de los grandes del PC y el mas completo: instrumentos con
//! envolventes de volumen, paneo y tono, acciones de nota nueva (seguir
//! sonando, desvanecerse o cortar) con voces de fondo, hasta 64 canales con
//! su volumen y su paneo, muestras de 8 y 16 bits que ademas pueden venir
//! comprimidas con el metodo propio de IT (2.14 y 2.15), y los efectos de
//! Impulse Tracker con su memoria por canal.
//!
//! Esta hecho siguiendo ITTECH.TXT (la documentacion del propio Impulse
//! Tracker) y lo que hacen los reproductores de referencia.

use crate::{a_i16, Cancion, Fallo, Ficha, HZ};

/// El reloj con el que se cuentan los periodos al estilo Amiga.
const RELOJ: f64 = 8363.0 * 1712.0;

/// Cuantas voces de fondo se guardan para las notas que siguen sonando.
const VOCES_FONDO: usize = 128;

#[derive(Clone, Copy, Default, PartialEq)]
enum Bucle {
    #[default]
    No,
    Adelante,
    IdaYVuelta,
}

#[derive(Clone, Default)]
struct Muestra {
    datos: Vec<i16>,
    nombre: String,
    volumen_global: u8,
    volumen: u8,
    pan: Option<f64>,
    c5: u32,
    bucle: Bucle,
    bucle_inicio: usize,
    bucle_final: usize,
    sostenido: Bucle,
    sostenido_inicio: usize,
    sostenido_final: usize,
    vib_paso: u8,
    vib_fondo: u8,
    vib_barrido: u8,
    vib_tipo: u8,
}

#[derive(Clone, Default)]
struct Envolvente {
    encendida: bool,
    bucle: Option<(usize, usize)>,
    sostenido: Option<(usize, usize)>,
    /// (tic, valor) de cada nudo.
    nudos: Vec<(u16, i8)>,
    /// Si la envolvente de tono es en realidad un filtro (que no se hace).
    filtro: bool,
}

impl Envolvente {
    fn leer(&self, tic: u16) -> f64 {
        if self.nudos.is_empty() {
            return 0.0;
        }
        if tic <= self.nudos[0].0 {
            return self.nudos[0].1 as f64;
        }
        for par in self.nudos.windows(2) {
            let (a, b) = (par[0], par[1]);
            if tic <= b.0 {
                if b.0 == a.0 {
                    return b.1 as f64;
                }
                let t = (tic - a.0) as f64 / (b.0 - a.0) as f64;
                return a.1 as f64 + (b.1 as f64 - a.1 as f64) * t;
            }
        }
        self.nudos[self.nudos.len() - 1].1 as f64
    }

    /// El tic siguiente, teniendo en cuenta el sostenido y el bucle.
    fn avanza(&self, tic: u16, soltada: bool) -> (u16, bool) {
        let ultimo = self.nudos.len() - 1;
        if let Some((a, b)) = self.sostenido {
            if !soltada && tic >= self.nudos[b.min(ultimo)].0 {
                return (self.nudos[a.min(ultimo)].0, false);
            }
        }
        if let Some((a, b)) = self.bucle {
            if tic >= self.nudos[b.min(ultimo)].0 {
                return (self.nudos[a.min(ultimo)].0, false);
            }
        }
        if tic >= self.nudos[ultimo].0 {
            // Se acabo: el volumen se queda en el ultimo nudo y la nota se
            // apaga con el desvanecido.
            return (tic, true);
        }
        (tic + 1, false)
    }
}

#[derive(Clone, Default)]
struct Instrumento {
    nombre: String,
    /// Que muestra y que nota toca cada una de las 120 notas.
    reparto: Vec<(u8, u8)>,
    desvanecido: u32,
    nna: u8,
    dct: u8,
    dca: u8,
    volumen_global: u8,
    pan: Option<f64>,
    vol_env: Envolvente,
    pan_env: Envolvente,
    tono_env: Envolvente,
}

/// Una voz: una nota sonando, sea del canal o de fondo.
#[derive(Clone, Default)]
struct Voz {
    viva: bool,
    /// De que canal salio, para poder seguirla.
    canal: usize,
    /// Si ya no la manda el canal (nota nueva encima).
    fondo: bool,
    muestra: usize,
    instrumento: usize,
    pos: f64,
    atras: bool,
    /// El tono, en dieciseisavos de tono por debajo del do central.
    periodo: f64,
    nota: u8,
    volumen: i32,
    volumen_canal: i32,
    pan: f64,
    fundido: i32,
    soltada: bool,
    apagandose: bool,
    env_vol: u16,
    env_pan: u16,
    env_tono: u16,
    env_vol_fin: bool,
    env_pan_fin: bool,
    env_tono_fin: bool,
    vib_pos: u8,
    vib_cuenta: u8,
    /// Lo que anaden los efectos de este tic.
    periodo_tic: f64,
    volumen_tic: i32,
}

#[derive(Clone, Default)]
struct Canal {
    voz: Option<usize>,
    nota: u8,
    instrumento: usize,
    muestra: usize,
    volumen: i32,
    volumen_canal: i32,
    pan: f64,
    mudo: bool,
    destino: f64,
    // Memoria de los efectos.
    m_volumen: u8,
    m_porta: u8,
    m_toneporta: u8,
    m_vibrato: (u8, u8),
    m_tremolo: (u8, u8),
    m_panbrello: (u8, u8),
    m_desfase: u8,
    m_retrig: u8,
    m_tremor: u8,
    m_arpegio: u8,
    m_canal_vol: u8,
    m_global_vol: u8,
    m_pan_slide: u8,
    vibrato_pos: u8,
    vibrato_onda: u8,
    tremolo_pos: u8,
    tremolo_onda: u8,
    panbrello_pos: u8,
    panbrello_onda: u8,
    tremor_cuenta: u8,
    // La fila en curso.
    efecto: u8,
    param: u8,
    volumen_col: u8,
    nota_fila: u8,
    bucle_fila: usize,
    bucle_veces: u8,
}

pub struct It {
    muestras: Vec<Muestra>,
    instrumentos: Vec<Instrumento>,
    usa_instrumentos: bool,
    lineal: bool,
    efectos_viejos: bool,
    orden: Vec<u8>,
    patrones: Vec<(usize, Vec<[u8; 5]>)>,
    canales_n: usize,
    pan_inicial: Vec<f64>,
    vol_inicial: Vec<i32>,
    mudo_inicial: Vec<bool>,
    canales: Vec<Canal>,
    voces: Vec<Voz>,
    pos_orden: usize,
    fila: usize,
    tic: u32,
    velocidad: u32,
    tempo: u32,
    velocidad_inicial: u32,
    tempo_inicial: u32,
    volumen_global: i32,
    volumen_global_inicial: i32,
    volumen_mezcla: i32,
    quedan_tic: f64,
    retraso_patron: u32,
    salto: Option<(usize, usize)>,
    visitadas: Vec<bool>,
    acabada: bool,
    ficha: Ficha,
}

/// Si los bytes son de un modulo de Impulse Tracker.
pub fn es_it(d: &[u8]) -> bool {
    d.len() > 192 && &d[..4] == b"IMPM"
}

fn texto(d: &[u8]) -> String {
    String::from_utf8_lossy(d).trim_end_matches(['\0', ' ']).trim_end().to_string()
}

/// La onda de los vibratos, los tremolos y el panbrello, de -255 a 255.
fn onda(tipo: u8, pos: u8) -> f64 {
    let p = pos & 63;
    match tipo & 3 {
        0 => (p as f64 * std::f64::consts::TAU / 64.0).sin() * 255.0,
        // En IT la sierra del vibrato baja, al reves que en el .mod.
        1 => 255.0 - p as f64 * 8.0,
        2 => {
            if p < 32 {
                255.0
            } else {
                -255.0
            }
        }
        _ => {
            if p < 32 {
                -255.0
            } else {
                255.0
            }
        }
    }
}

// ---------------------------------------------------------------- muestras comprimidas

/// Lector de bits por el byte bajo primero, como el de las muestras de IT.
struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
}

impl<'a> Bits<'a> {
    fn lee(&mut self, cuantos: u32) -> u32 {
        let mut v = 0u32;
        for i in 0..cuantos {
            let byte = self.pos >> 3;
            let bit = if byte < self.d.len() { (self.d[byte] >> (self.pos & 7)) & 1 } else { 0 };
            v |= (bit as u32) << i;
            self.pos += 1;
        }
        v
    }

    fn se_acabo(&self) -> bool {
        self.pos >= self.d.len() * 8
    }
}

/// Descomprime una muestra de 8 bits guardada con el metodo de IT.
fn descomprime8(d: &[u8], cuantas: usize, it215: bool) -> Vec<i16> {
    let mut salida = Vec::with_capacity(cuantas);
    let mut p = 0usize;
    while salida.len() < cuantas && p + 2 <= d.len() {
        let largo = u16::from_le_bytes([d[p], d[p + 1]]) as usize;
        p += 2;
        let hasta = (p + largo).min(d.len());
        let mut bits = Bits { d: &d[p..hasta], pos: 0 };
        p = hasta;
        let bloque = (cuantas - salida.len()).min(0x8000);
        let (mut ancho, mut d1, mut d2) = (9u32, 0i8, 0i8);
        let mut hechas = 0usize;
        while hechas < bloque && !bits.se_acabo() {
            let mut v = bits.lee(ancho) as i32;
            // Los avisos de cambio de ancho, segun por donde vaya.
            if ancho < 7 {
                if v == 1 << (ancho - 1) {
                    let n = bits.lee(3) + 1;
                    ancho = if n >= ancho { n + 1 } else { n };
                    continue;
                }
            } else if ancho < 9 {
                let borde = (0xFFi32 >> (9 - ancho)) - 4;
                if v > borde && v <= borde + 8 {
                    let n = (v - borde) as u32;
                    ancho = if n >= ancho { n + 1 } else { n };
                    continue;
                }
            } else if ancho == 9 {
                if v & 0x100 != 0 {
                    ancho = ((v + 1) & 0xFF) as u32;
                    continue;
                }
            } else {
                break;
            }
            // El valor, con su signo puesto a ocho bits.
            if ancho < 8 {
                let sobra = 8 - ancho;
                v = ((v << sobra) as i8 as i32) >> sobra;
            } else {
                v = v as u8 as i8 as i32;
            }
            d1 = d1.wrapping_add(v as i8);
            d2 = d2.wrapping_add(d1);
            salida.push(((if it215 { d2 } else { d1 }) as i16) << 8);
            hechas += 1;
        }
        if hechas == 0 {
            break;
        }
    }
    salida.resize(cuantas, 0);
    salida
}

/// Lo mismo para las muestras de 16 bits.
fn descomprime16(d: &[u8], cuantas: usize, it215: bool) -> Vec<i16> {
    let mut salida = Vec::with_capacity(cuantas);
    let mut p = 0usize;
    while salida.len() < cuantas && p + 2 <= d.len() {
        let largo = u16::from_le_bytes([d[p], d[p + 1]]) as usize;
        p += 2;
        let hasta = (p + largo).min(d.len());
        let mut bits = Bits { d: &d[p..hasta], pos: 0 };
        p = hasta;
        let bloque = (cuantas - salida.len()).min(0x4000);
        let (mut ancho, mut d1, mut d2) = (17u32, 0i16, 0i16);
        let mut hechas = 0usize;
        while hechas < bloque && !bits.se_acabo() {
            let mut v = bits.lee(ancho) as i64;
            if ancho < 7 {
                if v == 1 << (ancho - 1) {
                    let n = bits.lee(4) + 1;
                    ancho = if n >= ancho { n + 1 } else { n };
                    continue;
                }
            } else if ancho < 17 {
                let borde = (0xFFFFi64 >> (17 - ancho)) - 8;
                if v > borde && v <= borde + 16 {
                    let n = (v - borde) as u32;
                    ancho = if n >= ancho { n + 1 } else { n };
                    continue;
                }
            } else if ancho == 17 {
                if v & 0x10000 != 0 {
                    ancho = ((v + 1) & 0xFF) as u32;
                    continue;
                }
            } else {
                break;
            }
            if ancho < 16 {
                let sobra = 16 - ancho;
                v = ((v << sobra) as i16 as i64) >> sobra;
            } else {
                v = v as u16 as i16 as i64;
            }
            d1 = d1.wrapping_add(v as i16);
            d2 = d2.wrapping_add(d1);
            salida.push(if it215 { d2 } else { d1 });
            hechas += 1;
        }
        if hechas == 0 {
            break;
        }
    }
    salida.resize(cuantas, 0);
    salida
}

// ---------------------------------------------------------------- leer el fichero

impl It {
    pub fn abrir(d: &[u8]) -> Result<It, Fallo> {
        if !es_it(d) {
            return Err(Fallo::Desconocido);
        }
        let w = |i: usize| -> usize {
            if i + 1 < d.len() {
                u16::from_le_bytes([d[i], d[i + 1]]) as usize
            } else {
                0
            }
        };
        let dw = |i: usize| -> usize {
            if i + 3 < d.len() {
                u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize
            } else {
                0
            }
        };
        let ordenes = w(0x20);
        let instrumentos_n = w(0x22);
        let muestras_n = w(0x24);
        let patrones_n = w(0x26);
        let hecho_con = w(0x28);
        let compatible = w(0x2A);
        let banderas = w(0x2C);
        let volumen_global = d[0x30].min(128) as i32;
        let volumen_mezcla = d[0x31].min(128) as i32;
        let velocidad = d[0x32].max(1) as u32;
        let tempo = (d[0x33] as u32).clamp(32, 255);
        let usa_instrumentos = banderas & 4 != 0 && instrumentos_n > 0;
        let lineal = banderas & 8 != 0;
        let efectos_viejos = banderas & 16 != 0;
        if ordenes == 0 || patrones_n == 0 {
            return Err(Fallo::Roto(format!(
                "dice que tiene {ordenes} posiciones y {patrones_n} patrones"
            )));
        }
        let base = 0xC0;
        if base + ordenes + (instrumentos_n + muestras_n + patrones_n) * 4 > d.len() {
            return Err(Fallo::Roto(format!(
                "las tablas de {patrones_n} patrones, {instrumentos_n} instrumentos y {muestras_n} muestras no caben en {} bytes",
                d.len()
            )));
        }
        let orden: Vec<u8> = d[base..base + ordenes]
            .iter()
            .copied()
            .filter(|p| (*p as usize) < patrones_n)
            .collect();
        if orden.is_empty() {
            return Err(Fallo::Roto("la lista de posiciones no lleva ningun patron".into()));
        }
        let tabla_i = base + ordenes;
        let tabla_m = tabla_i + instrumentos_n * 4;
        let tabla_p = tabla_m + muestras_n * 4;

        // --- los canales, con su volumen y su paneo de partida
        let mut pan_inicial = vec![0.5f64; 64];
        let mut vol_inicial = vec![64i32; 64];
        let mut mudo_inicial = vec![false; 64];
        for c in 0..64 {
            let p = d[0x40 + c];
            mudo_inicial[c] = p & 0x80 != 0;
            let v = p & 0x7F;
            // 100 es «envolvente», que aqui se oye en el centro.
            pan_inicial[c] = if v <= 64 { v as f64 / 64.0 } else { 0.5 };
            vol_inicial[c] = d[0x80 + c].min(64) as i32;
        }

        // --- las muestras
        let mut muestras = Vec::with_capacity(muestras_n);
        for i in 0..muestras_n {
            let p = dw(tabla_m + i * 4);
            let mut m = Muestra { c5: 8363, volumen_global: 64, ..Default::default() };
            if p + 80 <= d.len() && &d[p..p + 4] == b"IMPS" {
                let banderas_m = d[p + 0x12];
                let convertir = d[p + 0x2E];
                m.nombre = texto(&d[p + 0x14..p + 0x2E]);
                m.volumen_global = d[p + 0x11].min(64);
                m.volumen = d[p + 0x13].min(64);
                m.c5 = dw(p + 0x3C).max(1) as u32;
                let pan = d[p + 0x2F];
                if pan & 0x80 != 0 {
                    m.pan = Some((pan & 0x7F).min(64) as f64 / 64.0);
                }
                m.vib_paso = d[p + 0x4C];
                m.vib_fondo = d[p + 0x4D];
                m.vib_barrido = d[p + 0x4E];
                m.vib_tipo = d[p + 0x4F];
                let cuantas = dw(p + 0x30);
                let donde = dw(p + 0x48);
                let de_16 = banderas_m & 2 != 0;
                let estereo = banderas_m & 4 != 0;
                let comprimida = banderas_m & 8 != 0;
                if banderas_m & 1 != 0 && cuantas > 0 && cuantas < 1 << 28 {
                    let canales = if estereo { 2 } else { 1 };
                    m.datos = if comprimida {
                        let it215 = hecho_con >= 0x215;
                        let crudo = &d[donde.min(d.len())..];
                        if de_16 {
                            descomprime16(crudo, cuantas * canales, it215)
                        } else {
                            descomprime8(crudo, cuantas * canales, it215)
                        }
                    } else {
                        let bytes = cuantas * canales * if de_16 { 2 } else { 1 };
                        if donde + bytes > d.len() {
                            Vec::new()
                        } else {
                            let crudo = &d[donde..donde + bytes];
                            let con_signo = convertir & 1 != 0;
                            let mut v = Vec::with_capacity(cuantas * canales);
                            for n in 0..cuantas * canales {
                                v.push(if de_16 {
                                    let x = u16::from_le_bytes([crudo[n * 2], crudo[n * 2 + 1]]);
                                    if con_signo {
                                        x as i16
                                    } else {
                                        (x as i32 - 0x8000) as i16
                                    }
                                } else if con_signo {
                                    (crudo[n] as i8 as i16) << 8
                                } else {
                                    ((crudo[n] as i16 - 128) << 8) as i16
                                });
                            }
                            // Las guardadas por diferencias se suman.
                            if convertir & 4 != 0 {
                                let mut acumula = 0i32;
                                for x in v.iter_mut() {
                                    acumula = if de_16 {
                                        (acumula + *x as i32) as i16 as i32
                                    } else {
                                        ((acumula >> 8) + (*x as i32 >> 8)) as i8 as i32 * 256
                                    };
                                    *x = acumula as i16;
                                }
                            }
                            v
                        }
                    };
                    if estereo && m.datos.len() >= cuantas * 2 {
                        // Los dos lados van seguidos: se mezclan en uno.
                        for n in 0..cuantas {
                            m.datos[n] = ((m.datos[n] as i32 + m.datos[cuantas + n] as i32) / 2) as i16;
                        }
                        m.datos.truncate(cuantas);
                    }
                    let (a, b) = (dw(p + 0x34), dw(p + 0x38));
                    if banderas_m & 16 != 0 && b > a && a < m.datos.len() {
                        m.bucle = if banderas_m & 64 != 0 { Bucle::IdaYVuelta } else { Bucle::Adelante };
                        m.bucle_inicio = a;
                        m.bucle_final = b.min(m.datos.len());
                    }
                    let (a, b) = (dw(p + 0x40), dw(p + 0x44));
                    if banderas_m & 32 != 0 && b > a && a < m.datos.len() {
                        m.sostenido = if banderas_m & 128 != 0 { Bucle::IdaYVuelta } else { Bucle::Adelante };
                        m.sostenido_inicio = a;
                        m.sostenido_final = b.min(m.datos.len());
                    }
                }
            }
            muestras.push(m);
        }

        // --- los instrumentos
        let lee_envolvente = |p: usize| -> Envolvente {
            if p + 82 > d.len() {
                return Envolvente::default();
            }
            let f = d[p];
            let cuantos = (d[p + 1] as usize).min(25);
            let nudos: Vec<(u16, i8)> = (0..cuantos)
                .map(|i| {
                    let q = p + 6 + i * 3;
                    (u16::from_le_bytes([d[q + 1], d[q + 2]]), d[q] as i8)
                })
                .collect();
            Envolvente {
                encendida: f & 1 != 0 && !nudos.is_empty(),
                bucle: (f & 2 != 0).then(|| (d[p + 2] as usize, d[p + 3] as usize)),
                sostenido: (f & 4 != 0).then(|| (d[p + 4] as usize, d[p + 5] as usize)),
                nudos,
                filtro: f & 128 != 0,
            }
        };
        let mut instrumentos = Vec::with_capacity(instrumentos_n);
        for i in 0..instrumentos_n {
            let p = dw(tabla_i + i * 4);
            let mut inst = Instrumento { volumen_global: 128, ..Default::default() };
            if p + 554 <= d.len() && &d[p..p + 4] == b"IMPI" {
                inst.nna = d[p + 0x11];
                inst.dct = d[p + 0x12];
                inst.dca = d[p + 0x13];
                inst.desvanecido = w(p + 0x14) as u32;
                inst.volumen_global = d[p + 0x18].min(128);
                let pan = d[p + 0x19];
                if pan & 0x80 == 0 {
                    inst.pan = Some(pan.min(64) as f64 / 64.0);
                }
                inst.nombre = texto(&d[p + 0x20..p + 0x3A]);
                inst.reparto = (0..120).map(|n| (d[p + 0x40 + n * 2], d[p + 0x41 + n * 2])).collect();
                inst.vol_env = lee_envolvente(p + 0x130);
                inst.pan_env = lee_envolvente(p + 0x182);
                inst.tono_env = lee_envolvente(p + 0x1D4);
            } else if p + 0x40 + 240 <= d.len() && &d[p..p + 4] == b"IMPI" {
                // Instrumento del formato viejo (IT 1.x): solo nos sirve el
                // reparto de notas, que esta en el mismo sitio.
                inst.reparto = (0..120).map(|n| (d[p + 0x40 + n * 2], d[p + 0x41 + n * 2])).collect();
            }
            if inst.reparto.is_empty() {
                inst.reparto = (0..120).map(|n| (n as u8, (i + 1) as u8)).collect();
            }
            instrumentos.push(inst);
        }

        // --- los patrones
        let mut sueltos: Vec<(usize, Vec<(usize, usize, [u8; 5])>)> = Vec::with_capacity(patrones_n);
        let mut canales_n = 0usize;
        for i in 0..patrones_n {
            let p = dw(tabla_p + i * 4);
            if p == 0 || p + 8 > d.len() {
                sueltos.push((64, Vec::new()));
                continue;
            }
            let largo = w(p);
            let filas = w(p + 2).clamp(1, 256);
            let cuerpo = &d[(p + 8).min(d.len())..(p + 8 + largo).min(d.len())];
            let mut celdas = Vec::new();
            let mut mascara = [0u8; 64];
            let (mut ult_nota, mut ult_inst, mut ult_vol) = ([253u8; 64], [0u8; 64], [255u8; 64]);
            let mut ult_orden = [[0u8; 2]; 64];
            let mut j = 0usize;
            let mut fila = 0usize;
            while fila < filas && j < cuerpo.len() {
                let cv = cuerpo[j];
                j += 1;
                if cv == 0 {
                    fila += 1;
                    continue;
                }
                let c = ((cv - 1) & 63) as usize;
                if cv & 128 != 0 {
                    if j >= cuerpo.len() {
                        break;
                    }
                    mascara[c] = cuerpo[j];
                    j += 1;
                }
                let m = mascara[c];
                let mut celda = [253u8, 0, 255, 0, 0];
                if m & 1 != 0 {
                    if j >= cuerpo.len() {
                        break;
                    }
                    ult_nota[c] = cuerpo[j];
                    j += 1;
                }
                if m & 2 != 0 {
                    if j >= cuerpo.len() {
                        break;
                    }
                    ult_inst[c] = cuerpo[j];
                    j += 1;
                }
                if m & 4 != 0 {
                    if j >= cuerpo.len() {
                        break;
                    }
                    ult_vol[c] = cuerpo[j];
                    j += 1;
                }
                if m & 8 != 0 {
                    if j + 1 >= cuerpo.len() {
                        break;
                    }
                    ult_orden[c] = [cuerpo[j], cuerpo[j + 1]];
                    j += 2;
                }
                if m & (1 | 16) != 0 {
                    celda[0] = ult_nota[c];
                }
                if m & (2 | 32) != 0 {
                    celda[1] = ult_inst[c];
                }
                if m & (4 | 64) != 0 {
                    celda[2] = ult_vol[c];
                }
                if m & (8 | 128) != 0 {
                    celda[3] = ult_orden[c][0];
                    celda[4] = ult_orden[c][1];
                }
                if celda != [253u8, 0, 255, 0, 0] {
                    canales_n = canales_n.max(c + 1);
                    celdas.push((fila, c, celda));
                }
            }
            sueltos.push((filas, celdas));
        }
        let canales_n = canales_n.max(1);
        let patrones: Vec<(usize, Vec<[u8; 5]>)> = sueltos
            .into_iter()
            .map(|(filas, celdas)| {
                let mut v = vec![[253u8, 0, 255, 0, 0]; filas * canales_n];
                for (f, c, celda) in celdas {
                    if c < canales_n && f < filas {
                        v[f * canales_n + c] = celda;
                    }
                }
                (filas, v)
            })
            .collect();

        let titulo = texto(&d[4..0x1A]);
        let mut m = It {
            muestras,
            instrumentos,
            usa_instrumentos,
            lineal,
            efectos_viejos,
            orden,
            patrones,
            canales_n,
            pan_inicial,
            vol_inicial,
            mudo_inicial,
            canales: Vec::new(),
            voces: Vec::new(),
            pos_orden: 0,
            fila: 0,
            tic: 0,
            velocidad,
            tempo,
            velocidad_inicial: velocidad,
            tempo_inicial: tempo,
            volumen_global,
            volumen_global_inicial: volumen_global,
            volumen_mezcla,
            quedan_tic: 0.0,
            retraso_patron: 0,
            salto: None,
            visitadas: Vec::new(),
            acabada: false,
            ficha: Ficha {
                formato: format!(
                    "IT (Impulse Tracker {}.{:02}, {canales_n} canales, afinacion {}{})",
                    hecho_con >> 8,
                    hecho_con & 0xFF,
                    if lineal { "lineal" } else { "de Amiga" },
                    if usa_instrumentos { ", con instrumentos" } else { "" }
                ),
                titulo,
                sistema: "PC".into(),
                ..Default::default()
            },
        };
        let _ = compatible;
        m.reiniciar();
        let mut total = 0u64;
        while !m.acabada && total < 3600 * HZ as u64 {
            m.tic_siguiente();
            total += m.quedan_tic as u64;
            m.quedan_tic -= m.quedan_tic.floor();
        }
        m.ficha.muestras = Some(total);
        m.reiniciar();
        Ok(m)
    }
}

// ---------------------------------------------------------------- tocar

impl It {
    /// La frecuencia a la que hay que leer la muestra.
    fn frecuencia(&self, periodo: f64, c5: u32) -> f64 {
        c5 as f64 * 2f64.powf(-periodo / 768.0)
    }

    /// Mueve el tono `unidades` dieciseisavos de tono (positivo = mas grave).
    ///
    /// Con afinacion lineal se suma tal cual; en modo Amiga el deslizamiento
    /// es lineal en el periodo de verdad, asi que se pasa a periodo, se mueve
    /// y se vuelve.
    fn desliza(&self, periodo: f64, c5: u32, unidades: f64) -> f64 {
        if self.lineal {
            return periodo + unidades;
        }
        let f = self.frecuencia(periodo, c5).max(1.0);
        let p = (RELOJ / f + unidades).max(1.0);
        -768.0 * (RELOJ / p / c5.max(1) as f64).log2()
    }

    fn c5_de(&self, muestra: usize) -> u32 {
        self.muestras.get(muestra).map(|m| m.c5).unwrap_or(8363).max(1)
    }

    /// Una voz libre, o la mas floja de las de fondo si no queda ninguna.
    fn voz_libre(&mut self) -> usize {
        if let Some(i) = self.voces.iter().position(|v| !v.viva) {
            return i;
        }
        let mut peor = 0usize;
        let mut peor_vol = i32::MAX;
        for (i, v) in self.voces.iter().enumerate() {
            let fuerza = if v.fondo { v.volumen * v.fundido / 65536 } else { i32::MAX };
            if fuerza < peor_vol {
                peor_vol = fuerza;
                peor = i;
            }
        }
        peor
    }

    /// Lo que dice el instrumento que hay que hacer con la nota que sonaba.
    fn apartar_voz(&mut self, voz: usize, accion: u8) {
        match accion {
            // Cortar.
            0 => self.voces[voz].viva = false,
            // Seguir sonando.
            1 => self.voces[voz].fondo = true,
            // Soltar la nota (que siga la envolvente desde el sostenido).
            2 => {
                self.voces[voz].fondo = true;
                self.voces[voz].soltada = true;
            }
            // Desvanecerse.
            _ => {
                self.voces[voz].fondo = true;
                self.voces[voz].soltada = true;
                self.voces[voz].apagandose = true;
            }
        }
    }

    /// Arranca una nota en el canal, con su voz nueva.
    fn disparar(&mut self, c: usize, nota: u8, desde: Option<f64>) {
        let (instrumento, mut muestra, mut nota_real) = (self.canales[c].instrumento, 0usize, nota);
        if self.usa_instrumentos {
            let Some(inst) = self.instrumentos.get(instrumento.wrapping_sub(1)) else { return };
            let (n, m) = inst.reparto.get(nota.min(119) as usize).copied().unwrap_or((nota, 0));
            if m == 0 {
                return;
            }
            nota_real = n;
            muestra = m as usize - 1;
        } else if instrumento > 0 {
            muestra = instrumento - 1;
        }
        if self.muestras.get(muestra).map(|m| m.datos.is_empty()).unwrap_or(true) {
            return;
        }
        // La voz que estaba sonando, segun diga el instrumento.
        let nna = if self.usa_instrumentos {
            self.instrumentos.get(instrumento.wrapping_sub(1)).map(|i| i.nna).unwrap_or(0)
        } else {
            0
        };
        if let Some(v) = self.canales[c].voz.take() {
            if self.voces[v].viva {
                self.apartar_voz(v, nna);
            }
        }
        // Y las de fondo que repitan nota, muestra o instrumento, si el
        // instrumento dice que hay que quitarlas.
        if self.usa_instrumentos {
            let (dct, dca) = self
                .instrumentos
                .get(instrumento.wrapping_sub(1))
                .map(|i| (i.dct, i.dca))
                .unwrap_or((0, 0));
            if dct != 0 {
                for v in 0..self.voces.len() {
                    if !self.voces[v].viva || self.voces[v].canal != c || !self.voces[v].fondo {
                        continue;
                    }
                    let repite = match dct {
                        1 => self.voces[v].nota == nota_real,
                        2 => self.voces[v].muestra == muestra,
                        _ => self.voces[v].instrumento == instrumento,
                    };
                    if repite {
                        self.apartar_voz(v, if dca == 0 { 0 } else { dca + 1 });
                    }
                }
            }
        }
        let i = self.voz_libre();
        let (volumen, pan) = {
            let m = &self.muestras[muestra];
            let pan_inst = self.instrumentos.get(instrumento.wrapping_sub(1)).and_then(|x| x.pan);
            (m.volumen as i32, m.pan.or(pan_inst).unwrap_or(self.canales[c].pan))
        };
        let periodo = desde.unwrap_or((60.0 - nota_real as f64) * 64.0);
        self.voces[i] = Voz {
            viva: true,
            canal: c,
            fondo: false,
            muestra,
            instrumento,
            pos: 0.0,
            atras: false,
            periodo,
            nota: nota_real,
            volumen,
            volumen_canal: self.canales[c].volumen_canal,
            pan,
            fundido: 65536,
            ..Default::default()
        };
        self.canales[c].voz = Some(i);
        self.canales[c].muestra = muestra;
        self.canales[c].volumen = volumen;
        self.canales[c].destino = periodo;
    }

    /// Lee la fila y hace lo que toca en su primer tic.
    fn fila_nueva(&mut self) {
        let patron = self.orden[self.pos_orden] as usize;
        let (filas, _) = self.patrones[patron];
        for c in 0..self.canales_n {
            let celda = self.patrones[patron]
                .1
                .get((self.fila % filas) * self.canales_n + c)
                .copied()
                .unwrap_or([253, 0, 255, 0, 0]);
            let (nota, inst, vol, efecto, param) = (celda[0], celda[1] as usize, celda[2], celda[3], celda[4]);
            let (x, y) = (param >> 4, param & 15);
            {
                let canal = &mut self.canales[c];
                canal.efecto = efecto;
                canal.param = param;
                canal.volumen_col = vol;
                canal.nota_fila = nota;
            }
            if inst > 0 {
                self.canales[c].instrumento = inst;
            }
            // G y L (y el portamento de la columna de volumen) no vuelven a
            // disparar la muestra: solo mueven el tono.
            let porta = efecto == 7 || efecto == 12 || (193..=202).contains(&vol);
            let retrasada = efecto == 19 && x == 0xD && y != 0;
            if nota == 255 {
                // Nota suelta: a partir de aqui manda el desvanecido.
                if let Some(v) = self.canales[c].voz {
                    self.voces[v].soltada = true;
                    if !self.usa_instrumentos {
                        self.voces[v].apagandose = true;
                    }
                }
            } else if nota == 254 {
                // Nota cortada.
                if let Some(v) = self.canales[c].voz.take() {
                    self.voces[v].viva = false;
                }
            } else if nota < 120 {
                self.canales[c].nota = nota;
                if porta {
                    // El destino, con la nota que diga el instrumento.
                    let nota_real = if self.usa_instrumentos {
                        self.instrumentos
                            .get(self.canales[c].instrumento.wrapping_sub(1))
                            .and_then(|i| i.reparto.get(nota as usize).map(|r| r.0))
                            .unwrap_or(nota)
                    } else {
                        nota
                    };
                    self.canales[c].destino = (60.0 - nota_real as f64) * 64.0;
                    if self.canales[c].voz.is_none() {
                        self.disparar(c, nota, None);
                    }
                } else if !retrasada {
                    self.disparar(c, nota, None);
                }
            } else if inst > 0 {
                // Instrumento sin nota: se vuelve a coger el volumen.
                if let Some(v) = self.canales[c].voz {
                    let m = self.voces[v].muestra;
                    let vol = self.muestras.get(m).map(|x| x.volumen as i32).unwrap_or(64);
                    self.voces[v].volumen = vol;
                    self.canales[c].volumen = vol;
                }
            }

            // --- la columna de volumen
            match vol {
                0..=64 => {
                    self.canales[c].volumen = vol as i32;
                    if let Some(v) = self.canales[c].voz {
                        self.voces[v].volumen = vol as i32;
                    }
                }
                65..=74 => {
                    // Subida fina: va en el tic 0.
                    let v = (self.canales[c].volumen + (vol - 65) as i32).min(64);
                    self.canales[c].volumen = v;
                    if let Some(i) = self.canales[c].voz {
                        self.voces[i].volumen = v;
                    }
                }
                75..=84 => {
                    let v = (self.canales[c].volumen - (vol - 75) as i32).max(0);
                    self.canales[c].volumen = v;
                    if let Some(i) = self.canales[c].voz {
                        self.voces[i].volumen = v;
                    }
                }
                128..=192 => {
                    let p = (vol - 128).min(64) as f64 / 64.0;
                    self.canales[c].pan = p;
                    if let Some(i) = self.canales[c].voz {
                        self.voces[i].pan = p;
                    }
                }
                193..=202 => {
                    // Portamento de nota con la tabla de IT.
                    const PASOS: [u8; 10] = [0, 1, 4, 8, 16, 32, 64, 96, 128, 255];
                    let p = PASOS[(vol - 193) as usize];
                    if p != 0 {
                        self.canales[c].m_toneporta = p;
                    }
                }
                203..=212 => self.canales[c].m_vibrato.1 = vol - 203,
                _ => {}
            }

            // --- los efectos de toda la cancion
            match efecto {
                1 if param != 0 => self.velocidad = param as u32,
                2 => {
                    let destino = param as usize;
                    if destino < self.orden.len() {
                        self.salto = Some((destino, 0));
                    } else {
                        self.acabada = true;
                    }
                }
                3 => self.salto = Some((self.pos_orden + 1, param as usize)),
                20 => {
                    if param >= 0x20 {
                        self.tempo = param as u32;
                    }
                }
                22 => self.volumen_global = (param as i32).min(128),
                19 if x == 0xB => {
                    // SBy: el bucle de patron, que se cuenta por canal.
                    if y == 0 {
                        self.canales[c].bucle_fila = self.fila;
                    } else {
                        let canal = &mut self.canales[c];
                        if canal.bucle_veces == 0 {
                            canal.bucle_veces = y;
                        } else {
                            canal.bucle_veces -= 1;
                        }
                        if canal.bucle_veces > 0 {
                            let fila = canal.bucle_fila;
                            self.salto = Some((self.pos_orden, fila));
                        }
                    }
                }
                19 if x == 0xE => self.retraso_patron = y as u32,
                _ => {}
            }

            // --- y los de este canal
            {
                let canal = &mut self.canales[c];
                match efecto {
                    4 | 11 | 12 => {
                        if param != 0 {
                            canal.m_volumen = param;
                        }
                    }
                    5 | 6 => {
                        if param != 0 {
                            canal.m_porta = param;
                        }
                    }
                    7 if param != 0 => canal.m_toneporta = param,
                    8 | 21 => {
                        if x != 0 {
                            canal.m_vibrato.0 = x;
                        }
                        if y != 0 {
                            canal.m_vibrato.1 = y;
                        }
                    }
                    9 if param != 0 => canal.m_tremor = param,
                    10 if param != 0 => canal.m_arpegio = param,
                    13 => canal.m_canal_vol = param,
                    14 if param != 0 => canal.m_canal_vol = param,
                    15 => {
                        if param != 0 {
                            canal.m_desfase = param;
                        }
                    }
                    16 if param != 0 => canal.m_pan_slide = param,
                    17 if param != 0 => canal.m_retrig = param,
                    18 => {
                        if x != 0 {
                            canal.m_tremolo.0 = x;
                        }
                        if y != 0 {
                            canal.m_tremolo.1 = y;
                        }
                    }
                    23 if param != 0 => canal.m_global_vol = param,
                    25 => {
                        canal.pan = (param as f64 / 255.0).min(1.0);
                    }
                    26 => {
                        if x != 0 {
                            canal.m_panbrello.0 = x;
                        }
                        if y != 0 {
                            canal.m_panbrello.1 = y;
                        }
                    }
                    _ => {}
                }
                if efecto == 19 {
                    match x {
                        3 => canal.vibrato_onda = y,
                        4 => canal.tremolo_onda = y,
                        5 => canal.panbrello_onda = y,
                        8 => canal.pan = y as f64 / 15.0,
                        _ => {}
                    }
                }
            }
            // Lo que toca a la voz: volumen de canal, paneo y desfase.
            let (pan, vol_canal) = (self.canales[c].pan, self.canales[c].volumen_canal);
            if efecto == 13 {
                self.canales[c].volumen_canal = (param as i32).min(64);
            }
            if let Some(v) = self.canales[c].voz {
                if matches!(efecto, 8 | 21 | 25 | 26) || (128..=192).contains(&vol) {
                    self.voces[v].pan = pan;
                }
                if efecto == 13 {
                    self.voces[v].volumen_canal = (param as i32).min(64);
                } else {
                    self.voces[v].volumen_canal = vol_canal;
                }
                if efecto == 15 && nota < 120 {
                    let salto = self.canales[c].m_desfase as f64 * 256.0;
                    self.voces[v].pos = salto;
                }
            }
        }
    }

    /// Los efectos que trabajan en los tics que no son el primero.
    fn efectos_de_tic(&mut self) {
        let tic = self.tic;
        for c in 0..self.canales_n {
            let (efecto, param) = (self.canales[c].efecto, self.canales[c].param);
            let (x, y) = (param >> 4, param & 15);
            let vol = self.canales[c].volumen_col;
            // La columna de volumen tambien trabaja por tics.
            match vol {
                85..=94 => {
                    let v = (self.canales[c].volumen + (vol - 85) as i32).min(64);
                    self.canales[c].volumen = v;
                }
                95..=104 => {
                    let v = (self.canales[c].volumen - (vol - 95) as i32).max(0);
                    self.canales[c].volumen = v;
                }
                _ => {}
            }
            let Some(v) = self.canales[c].voz else {
                continue;
            };
            if !self.voces[v].viva {
                self.canales[c].voz = None;
                continue;
            }
            let c5 = self.c5_de(self.voces[v].muestra);
            self.voces[v].periodo_tic = 0.0;
            self.voces[v].volumen_tic = 0;
            // Los deslizamientos de tono de la columna de volumen.
            match vol {
                105..=114 => {
                    let p = self.desliza(self.voces[v].periodo, c5, (vol - 105) as f64 * 16.0);
                    self.voces[v].periodo = p;
                }
                115..=124 => {
                    let p = self.desliza(self.voces[v].periodo, c5, -((vol - 115) as f64 * 16.0));
                    self.voces[v].periodo = p;
                }
                _ => {}
            }
            if (193..=202).contains(&vol) && efecto != 7 {
                let paso = self.canales[c].m_toneporta as f64 * 4.0;
                let destino = self.canales[c].destino;
                let p = self.voces[v].periodo;
                self.voces[v].periodo = if p < destino {
                    self.desliza(p, c5, paso).min(destino)
                } else {
                    self.desliza(p, c5, -paso).max(destino)
                };
            }
            match efecto {
                // D, K y L: deslizamiento de volumen (DxF y DFy son los finos
                // y ya se hicieron en el tic 0).
                4 | 11 | 12 => {
                    let p = self.canales[c].m_volumen;
                    let (a, b) = (p >> 4, p & 15);
                    let actual = self.canales[c].volumen;
                    let nuevo = if b == 15 && a > 0 {
                        actual
                    } else if a == 15 && b > 0 {
                        actual
                    } else if a > 0 {
                        (actual + a as i32).min(64)
                    } else {
                        (actual - b as i32).max(0)
                    };
                    self.canales[c].volumen = nuevo;
                    self.voces[v].volumen = nuevo;
                }
                5 | 6 => {
                    let p = self.canales[c].m_porta;
                    if p >> 4 < 14 {
                        let signo = if efecto == 5 { 1.0 } else { -1.0 };
                        let nuevo = self.desliza(self.voces[v].periodo, c5, signo * p as f64 * 4.0);
                        self.voces[v].periodo = nuevo;
                    }
                }
                9 => {
                    // I: tremor, suena y calla.
                    let p = self.canales[c].m_tremor;
                    let (encendido, apagado) = ((p >> 4) + 1, (p & 15) + 1);
                    self.canales[c].tremor_cuenta = self.canales[c].tremor_cuenta.wrapping_add(1);
                    if self.canales[c].tremor_cuenta % (encendido + apagado) >= encendido {
                        self.voces[v].volumen_tic = -self.canales[c].volumen;
                    }
                }
                10 => {
                    // J: arpegio.
                    let p = self.canales[c].m_arpegio;
                    let salto = match tic % 3 {
                        0 => 0,
                        1 => p >> 4,
                        _ => p & 15,
                    };
                    if salto > 0 {
                        let base = self.voces[v].periodo;
                        let nuevo = self.desliza(base, c5, -(salto as f64) * 64.0);
                        self.voces[v].periodo_tic = nuevo - base;
                    }
                }
                14 => {
                    // N: el volumen del canal poco a poco.
                    let p = self.canales[c].m_canal_vol;
                    let (a, b) = (p >> 4, p & 15);
                    let nuevo = if a > 0 {
                        (self.canales[c].volumen_canal + a as i32).min(64)
                    } else {
                        (self.canales[c].volumen_canal - b as i32).max(0)
                    };
                    self.canales[c].volumen_canal = nuevo;
                    self.voces[v].volumen_canal = nuevo;
                }
                16 => {
                    // P: el paneo poco a poco.
                    let p = self.canales[c].m_pan_slide;
                    let (a, b) = (p >> 4, p & 15);
                    let nuevo = if a > 0 {
                        (self.canales[c].pan - a as f64 / 64.0).max(0.0)
                    } else {
                        (self.canales[c].pan + b as f64 / 64.0).min(1.0)
                    };
                    self.canales[c].pan = nuevo;
                    self.voces[v].pan = nuevo;
                }
                17 => {
                    // Q: volver a disparar con cambio de volumen.
                    let p = self.canales[c].m_retrig;
                    let cada = (p & 15).max(1) as u32;
                    if tic % cada == 0 {
                        let modo = p >> 4;
                        let actual = self.canales[c].volumen;
                        let nuevo = match modo {
                            1..=5 => actual - (1 << (modo - 1)),
                            6 => actual * 2 / 3,
                            7 => actual / 2,
                            9..=0xD => actual + (1 << (modo - 9)),
                            0xE => actual * 3 / 2,
                            0xF => actual * 2,
                            _ => actual,
                        }
                        .clamp(0, 64);
                        self.canales[c].volumen = nuevo;
                        self.voces[v].volumen = nuevo;
                        self.voces[v].pos = 0.0;
                        self.voces[v].atras = false;
                    }
                }
                23 => {
                    // W: el volumen general poco a poco.
                    let p = self.canales[c].m_global_vol;
                    let (a, b) = (p >> 4, p & 15);
                    self.volumen_global = if a > 0 {
                        (self.volumen_global + a as i32).min(128)
                    } else {
                        (self.volumen_global - b as i32).max(0)
                    };
                }
                19 => match x {
                    0xC if tic == y as u32 => {
                        self.canales[c].volumen = 0;
                        self.voces[v].volumen = 0;
                    }
                    0xD if tic == y as u32 => {
                        let nota = self.canales[c].nota_fila;
                        if nota < 120 {
                            self.disparar(c, nota, None);
                        }
                    }
                    _ => {}
                },
                20 if param < 0x20 => {
                    // T0y y T1y mueven el tempo poco a poco.
                    if x == 0 {
                        self.tempo = self.tempo.saturating_sub(y as u32).max(32);
                    } else if x == 1 {
                        self.tempo = (self.tempo + y as u32).min(255);
                    }
                }
                _ => {}
            }
            // Y los que mueven el tono o el volumen en cada tic.
            let v = match self.canales[c].voz {
                Some(v) if self.voces[v].viva => v,
                _ => continue,
            };
            match efecto {
                7 | 12 => {
                    // G y L: portamento de nota.
                    let paso = self.canales[c].m_toneporta as f64 * 4.0;
                    let destino = self.canales[c].destino;
                    let p = self.voces[v].periodo;
                    self.voces[v].periodo = if p < destino {
                        self.desliza(p, c5, paso).min(destino)
                    } else {
                        self.desliza(p, c5, -paso).max(destino)
                    };
                }
                8 | 11 | 21 => {
                    // H, K y U: vibrato (la U, con pasos de un cuarto).
                    let (paso, fondo) = self.canales[c].m_vibrato;
                    let fino = if efecto == 21 { 4.0 } else { 1.0 };
                    // Con la bandera de efectos viejos el vibrato es el doble
                    // de hondo, que es como sonaba en las primeras versiones.
                    let hondo = if self.efectos_viejos { 2.0 } else { 1.0 };
                    let onda_v = onda(self.canales[c].vibrato_onda, self.canales[c].vibrato_pos);
                    let delta = onda_v / 255.0 * fondo as f64 * 4.0 * hondo / fino;
                    let base = self.voces[v].periodo;
                    self.voces[v].periodo_tic = self.desliza(base, c5, delta) - base;
                    self.canales[c].vibrato_pos = self.canales[c].vibrato_pos.wrapping_add(paso * 4);
                }
                18 => {
                    // R: tremolo.
                    let (paso, fondo) = self.canales[c].m_tremolo;
                    let onda_v = onda(self.canales[c].tremolo_onda, self.canales[c].tremolo_pos);
                    self.voces[v].volumen_tic = (onda_v * fondo as f64 / 64.0 / 4.0) as i32;
                    self.canales[c].tremolo_pos = self.canales[c].tremolo_pos.wrapping_add(paso * 4);
                }
                26 => {
                    // Y: panbrello, el vibrato del paneo.
                    let (paso, fondo) = self.canales[c].m_panbrello;
                    let onda_v = onda(self.canales[c].panbrello_onda, self.canales[c].panbrello_pos);
                    let p = (self.canales[c].pan + onda_v / 255.0 * fondo as f64 / 32.0).clamp(0.0, 1.0);
                    self.voces[v].pan = p;
                    self.canales[c].panbrello_pos = self.canales[c].panbrello_pos.wrapping_add(paso);
                }
                _ => {}
            }
        }
    }

    /// Mueve las envolventes, el desvanecido y el vibrato de las muestras.
    fn envolventes(&mut self) {
        for i in 0..self.voces.len() {
            if !self.voces[i].viva {
                continue;
            }
            let instrumento = self.voces[i].instrumento;
            if self.usa_instrumentos {
                let Some(inst) = self.instrumentos.get(instrumento.wrapping_sub(1)) else { continue };
                let (vol_env, pan_env, tono_env) = (inst.vol_env.clone(), inst.pan_env.clone(), inst.tono_env.clone());
                let desvanecido = inst.desvanecido;
                let soltada = self.voces[i].soltada;
                if vol_env.encendida {
                    let (t, fin) = vol_env.avanza(self.voces[i].env_vol, soltada);
                    self.voces[i].env_vol = t;
                    if fin {
                        self.voces[i].env_vol_fin = true;
                        // Al acabarse la envolvente la nota se desvanece.
                        if vol_env.leer(t) <= 0.0 {
                            self.voces[i].viva = false;
                        } else if soltada {
                            self.voces[i].apagandose = true;
                        }
                    }
                }
                if pan_env.encendida {
                    let (t, fin) = pan_env.avanza(self.voces[i].env_pan, soltada);
                    self.voces[i].env_pan = t;
                    self.voces[i].env_pan_fin = fin;
                }
                if tono_env.encendida && !tono_env.filtro {
                    let (t, fin) = tono_env.avanza(self.voces[i].env_tono, soltada);
                    self.voces[i].env_tono = t;
                    self.voces[i].env_tono_fin = fin;
                }
                if self.voces[i].apagandose || (soltada && !vol_env.encendida) {
                    self.voces[i].fundido -= (desvanecido as i32 * 2).max(1);
                    if self.voces[i].fundido <= 0 {
                        self.voces[i].fundido = 0;
                        self.voces[i].viva = false;
                    }
                }
            } else if self.voces[i].soltada {
                // Sin instrumentos no hay envolvente: soltar es cortar.
                self.voces[i].viva = false;
            }
            // El vibrato que trae la propia muestra.
            let m = self.voces[i].muestra;
            if let Some(mu) = self.muestras.get(m) {
                if mu.vib_fondo > 0 && mu.vib_paso > 0 {
                    let barrido = if mu.vib_barrido == 0 {
                        1.0
                    } else {
                        (self.voces[i].vib_cuenta as f64 / mu.vib_barrido as f64).min(1.0)
                    };
                    let v = onda(mu.vib_tipo, self.voces[i].vib_pos) / 255.0 * mu.vib_fondo as f64 * barrido;
                    self.voces[i].periodo_tic += v;
                    let paso = mu.vib_paso;
                    self.voces[i].vib_pos = self.voces[i].vib_pos.wrapping_add(paso);
                    self.voces[i].vib_cuenta = self.voces[i].vib_cuenta.saturating_add(1);
                }
            }
        }
    }

    /// Avanza un tic de la partitura y deja en `quedan_tic` lo que dura.
    fn tic_siguiente(&mut self) {
        if self.tic == 0 {
            let patron = self.orden[self.pos_orden] as usize;
            let marca = self.pos_orden * 256 + self.fila.min(self.patrones[patron].0 - 1);
            if self.visitadas[marca] && self.canales.iter().all(|c| c.bucle_veces == 0) {
                self.acabada = true;
            }
            self.visitadas[marca] = true;
            if !self.acabada {
                self.fila_nueva();
            }
        } else {
            self.efectos_de_tic();
        }
        if !self.acabada {
            self.envolventes();
        }
        self.quedan_tic += HZ as f64 * 2.5 / self.tempo.max(32) as f64;
        self.tic += 1;
        if self.tic >= self.velocidad.max(1) * (1 + self.retraso_patron) {
            self.tic = 0;
            self.retraso_patron = 0;
            let filas = self.patrones[self.orden[self.pos_orden] as usize].0;
            match self.salto.take() {
                Some((orden, fila)) => {
                    self.pos_orden = orden;
                    self.fila = fila;
                }
                None => {
                    self.fila += 1;
                    if self.fila >= filas {
                        self.fila = 0;
                        self.pos_orden += 1;
                    }
                }
            }
            if self.pos_orden >= self.orden.len() {
                self.acabada = true;
                self.pos_orden = 0;
            } else {
                let filas = self.patrones[self.orden[self.pos_orden] as usize].0;
                if self.fila >= filas {
                    self.fila = 0;
                }
            }
        }
    }
}

impl Cancion for It {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let mut hechos = 0;
        // El volumen: muestra x canal x envolvente x desvanecido x general.
        // El volumen pasa por: la muestra (32768), el de la nota, el del
        // canal y el global de la muestra (64 cada uno), el global del
        // instrumento, el general y el de mezcla (128 cada uno) y el
        // desvanecido (65536).
        let escala = 1.6 / (self.canales_n as f64).sqrt() / 32768.0 / 64.0 / 64.0 / 64.0 / 128.0 / 128.0 / 128.0 / 65536.0;
        while hechos < pares {
            if self.quedan_tic < 1.0 {
                if self.acabada {
                    break;
                }
                self.tic_siguiente();
                if self.acabada {
                    break;
                }
            }
            let (mut izq, mut der) = (0.0, 0.0);
            let global = (self.volumen_global * self.volumen_mezcla) as f64;
            for i in 0..self.voces.len() {
                if !self.voces[i].viva {
                    continue;
                }
                let canal = self.voces[i].canal;
                if self.canales.get(canal).map(|x| x.mudo).unwrap_or(false) {
                    continue;
                }
                let m = self.voces[i].muestra;
                let Some(mu) = self.muestras.get(m) else {
                    self.voces[i].viva = false;
                    continue;
                };
                if mu.datos.is_empty() {
                    self.voces[i].viva = false;
                    continue;
                }
                // El bucle: primero el de sostenido, si lo hay y la nota sigue.
                let suelta = self.voces[i].soltada;
                let (bucle, a, b) = if mu.sostenido != Bucle::No && !suelta {
                    (mu.sostenido, mu.sostenido_inicio, mu.sostenido_final)
                } else {
                    (mu.bucle, mu.bucle_inicio, mu.bucle_final)
                };
                let pos = self.voces[i].pos;
                match bucle {
                    Bucle::No => {
                        if pos >= mu.datos.len() as f64 {
                            self.voces[i].viva = false;
                            continue;
                        }
                    }
                    Bucle::Adelante => {
                        if pos >= b as f64 {
                            let largo = (b - a).max(1) as f64;
                            self.voces[i].pos = a as f64 + (pos - b as f64) % largo;
                        }
                    }
                    Bucle::IdaYVuelta => {
                        if pos >= b as f64 {
                            self.voces[i].pos = (b as f64 - (pos - b as f64) - 1.0).max(a as f64);
                            self.voces[i].atras = true;
                        } else if pos < a as f64 {
                            self.voces[i].pos = a as f64 + (a as f64 - pos);
                            self.voces[i].atras = false;
                        }
                    }
                }
                let pos = self.voces[i].pos;
                let n = (pos as usize).min(mu.datos.len() - 1);
                let v0 = mu.datos[n] as f64;
                let v1 = mu.datos.get(n + 1).copied().map(|x| x as f64).unwrap_or(v0);
                let frac = pos - pos.floor();
                // Volumen: el de la nota, el del canal, los globales de la
                // muestra y del instrumento, la envolvente y el desvanecido.
                let (env_vol, env_pan, env_tono, vol_inst) = if self.usa_instrumentos {
                    match self.instrumentos.get(self.voces[i].instrumento.wrapping_sub(1)) {
                        Some(inst) => (
                            if inst.vol_env.encendida { inst.vol_env.leer(self.voces[i].env_vol) / 64.0 } else { 1.0 },
                            if inst.pan_env.encendida { inst.pan_env.leer(self.voces[i].env_pan) } else { 0.0 },
                            if inst.tono_env.encendida && !inst.tono_env.filtro {
                                inst.tono_env.leer(self.voces[i].env_tono)
                            } else {
                                0.0
                            },
                            inst.volumen_global as f64,
                        ),
                        None => (1.0, 0.0, 0.0, 128.0),
                    }
                } else {
                    (1.0, 0.0, 0.0, 128.0)
                };
                let volumen = (self.voces[i].volumen + self.voces[i].volumen_tic).clamp(0, 64) as f64
                    * self.voces[i].volumen_canal.clamp(0, 64) as f64
                    * mu.volumen_global as f64
                    * vol_inst
                    * env_vol
                    * self.voces[i].fundido as f64;
                let v = (v0 + (v1 - v0) * frac) * volumen * global * escala;
                let pan = (self.voces[i].pan + env_pan / 64.0).clamp(0.0, 1.0);
                izq += v * (1.0 - pan);
                der += v * pan;
                // Y el tono: el periodo con lo que le anadan los efectos y la
                // envolvente de tono (que va en tonos enteros).
                let c5 = mu.c5.max(1);
                let periodo = self.voces[i].periodo + self.voces[i].periodo_tic - env_tono * 4.0;
                let paso = self.frecuencia(periodo, c5) / HZ as f64;
                if self.voces[i].atras && bucle == Bucle::IdaYVuelta {
                    self.voces[i].pos -= paso;
                } else {
                    self.voces[i].pos += paso;
                }
            }
            salida[hechos * 2] = a_i16(izq);
            salida[hechos * 2 + 1] = a_i16(der);
            hechos += 1;
            self.quedan_tic -= 1.0;
        }
        hechos
    }

    fn reiniciar(&mut self) {
        self.canales = (0..self.canales_n)
            .map(|c| Canal {
                pan: self.pan_inicial.get(c).copied().unwrap_or(0.5),
                volumen_canal: self.vol_inicial.get(c).copied().unwrap_or(64),
                mudo: self.mudo_inicial.get(c).copied().unwrap_or(false),
                ..Default::default()
            })
            .collect();
        self.voces = vec![Voz::default(); self.canales_n + VOCES_FONDO];
        self.pos_orden = 0;
        self.fila = 0;
        self.tic = 0;
        self.velocidad = self.velocidad_inicial;
        self.tempo = self.tempo_inicial;
        self.volumen_global = self.volumen_global_inicial;
        self.quedan_tic = 0.0;
        self.retraso_patron = 0;
        self.salto = None;
        self.visitadas = vec![false; self.orden.len() * 256];
        self.acabada = false;
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Mete bits por el byte bajo primero, como los quiere IT.
    struct MeteBits {
        d: Vec<u8>,
        pos: usize,
    }

    impl MeteBits {
        fn nuevo() -> MeteBits {
            MeteBits { d: Vec::new(), pos: 0 }
        }

        fn mete(&mut self, v: u32, cuantos: u32) {
            for i in 0..cuantos {
                if self.pos % 8 == 0 {
                    self.d.push(0);
                }
                if v >> i & 1 != 0 {
                    let byte = self.pos / 8;
                    self.d[byte] |= 1 << (self.pos % 8);
                }
                self.pos += 1;
            }
        }
    }

    /// Comprime una muestra de 8 bits con el metodo de IT, a lo bruto: todo
    /// en palabras de nueve bits (que es valido y lo entiende cualquier
    /// reproductor), con un cambio de ancho por el medio si se pide.
    pub fn comprime8(datos: &[i8], cambiar_ancho: bool) -> Vec<u8> {
        let mut bits = MeteBits::nuevo();
        let mut anterior = 0i8;
        let mut ancho = 9u32;
        for (n, v) in datos.iter().enumerate() {
            let delta = v.wrapping_sub(anterior);
            anterior = *v;
            if cambiar_ancho && n == datos.len() / 2 {
                // Aviso de cambio a ocho bits: en ancho 9 se pone el bit 8
                // y el valor es el ancho nuevo menos uno.
                bits.mete(0x100 | 7, 9);
                ancho = 8;
            }
            if ancho == 9 {
                bits.mete(delta as u8 as u32, 9);
            } else {
                // En ancho 8 los valores de 124 a 131 son avisos: la prueba
                // usa deltas pequenos para no caer ahi.
                bits.mete(delta as u8 as u32 & 0xFF, 8);
            }
        }
        let mut salida = (bits.d.len() as u16).to_le_bytes().to_vec();
        salida.extend_from_slice(&bits.d);
        salida
    }

    /// Un `.it` de un patron con una muestra que es una onda cuadrada de 32
    /// muestras en bucle: a C-5 (la nota 60) con C5Speed 8363 suena a
    /// 8363/32 = 261 Hz. `celdas` son (fila, canal, nota, instrumento,
    /// volumen, efecto, param).
    pub fn it(
        celdas: &[(usize, usize, u8, u8, u8, u8, u8)],
        canales: usize,
        filas: usize,
        con_instrumento: bool,
        comprimida: bool,
    ) -> Vec<u8> {
        it_con_nna(celdas, canales, filas, con_instrumento, comprimida, 1)
    }

    /// Lo mismo, eligiendo que hace el instrumento con la nota de antes.
    #[allow(clippy::too_many_arguments)]
    pub fn it_con_nna(
        celdas: &[(usize, usize, u8, u8, u8, u8, u8)],
        canales: usize,
        filas: usize,
        con_instrumento: bool,
        comprimida: bool,
        nna: u8,
    ) -> Vec<u8> {
        let onda: Vec<i8> = (0..32).map(|i| if i < 16 { 100 } else { -100 }).collect();
        let instrumentos = usize::from(con_instrumento);
        let mut d = vec![0u8; 0xC0];
        d[..4].copy_from_slice(b"IMPM");
        d[4..15].copy_from_slice(b"Cancion IT\0");
        d[0x20..0x22].copy_from_slice(&2u16.to_le_bytes()); // posiciones
        d[0x22..0x24].copy_from_slice(&(instrumentos as u16).to_le_bytes());
        d[0x24..0x26].copy_from_slice(&1u16.to_le_bytes()); // muestras
        d[0x26..0x28].copy_from_slice(&1u16.to_le_bytes()); // patrones
        d[0x28..0x2A].copy_from_slice(&0x0214u16.to_le_bytes());
        d[0x2A..0x2C].copy_from_slice(&0x0214u16.to_le_bytes());
        let banderas: u16 = 8 | if con_instrumento { 4 } else { 0 }; // lineal (+ instrumentos)
        d[0x2C..0x2E].copy_from_slice(&banderas.to_le_bytes());
        d[0x30] = 128; // volumen general
        d[0x31] = 48; // volumen de mezcla, el de siempre en IT
        d[0x32] = 6; // velocidad
        d[0x33] = 125; // tempo
        d[0x34] = 128; // separacion de canales
        for c in 0..64 {
            // Los canales que se piden, repartidos a los lados.
            d[0x40 + c] = if c % 2 == 0 { 16 } else { 48 };
            d[0x80 + c] = 64;
        }
        d.extend_from_slice(&[0, 255]); // la lista de posiciones
        let donde_inst = d.len();
        d.extend_from_slice(&[0u8; 4][..4 * instrumentos]);
        let donde_m = d.len();
        d.extend_from_slice(&[0u8; 4]);
        let donde_p = d.len();
        d.extend_from_slice(&[0u8; 4]);

        // El instrumento, con su envolvente de volumen.
        let p_inst = d.len();
        if con_instrumento {
            let mut inst = vec![0u8; 554];
            inst[..4].copy_from_slice(b"IMPI");
            inst[0x11] = nna; // que hacer con la nota de antes
            inst[0x14..0x16].copy_from_slice(&256u16.to_le_bytes()); // desvanecido
            inst[0x18] = 128; // volumen global
            inst[0x19] = 0x80; // sin paneo propio
            inst[0x20..0x2A].copy_from_slice(b"instrumen\0");
            for n in 0..120 {
                inst[0x40 + n * 2] = n as u8;
                inst[0x41 + n * 2] = 1; // todas las notas, la muestra 1
            }
            // Envolvente de volumen: sube a tope en diez tics y baja en cien.
            inst[0x130] = 1 | 4; // encendida, con sostenido
            inst[0x131] = 3; // tres nudos
            inst[0x134] = 1; // sostenido del nudo 1 al 1
            inst[0x135] = 1;
            let nudos: [(i8, u16); 3] = [(0, 0), (64, 10), (0, 110)];
            for (i, (v, t)) in nudos.iter().enumerate() {
                inst[0x136 + i * 3] = *v as u8;
                inst[0x137 + i * 3..0x139 + i * 3].copy_from_slice(&t.to_le_bytes());
            }
            d.extend_from_slice(&inst);
        }

        // La cabecera de la muestra.
        let p_m = d.len();
        let mut m = vec![0u8; 80];
        m[..4].copy_from_slice(b"IMPS");
        m[0x11] = 64; // volumen global
        m[0x12] = 1 | 16 | if comprimida { 8 } else { 0 }; // hay muestra, en bucle
        m[0x13] = 64; // volumen
        m[0x14..0x18].copy_from_slice(b"onda");
        m[0x2E] = 1; // con signo
        m[0x30..0x34].copy_from_slice(&(onda.len() as u32).to_le_bytes());
        m[0x34..0x38].copy_from_slice(&0u32.to_le_bytes());
        m[0x38..0x3C].copy_from_slice(&(onda.len() as u32).to_le_bytes());
        m[0x3C..0x40].copy_from_slice(&8363u32.to_le_bytes());
        d.extend_from_slice(&m);

        // El patron.
        let p_p = d.len();
        let mut cuerpo = Vec::new();
        for f in 0..filas {
            for (ff, c, nota, inst, vol, efecto, param) in celdas.iter().copied() {
                if ff != f {
                    continue;
                }
                let mut mascara = 0u8;
                if nota != 253 {
                    mascara |= 1;
                }
                if inst != 0 {
                    mascara |= 2;
                }
                if vol != 255 {
                    mascara |= 4;
                }
                if efecto != 0 {
                    mascara |= 8;
                }
                cuerpo.push((c as u8 + 1) | 128);
                cuerpo.push(mascara);
                if mascara & 1 != 0 {
                    cuerpo.push(nota);
                }
                if mascara & 2 != 0 {
                    cuerpo.push(inst);
                }
                if mascara & 4 != 0 {
                    cuerpo.push(vol);
                }
                if mascara & 8 != 0 {
                    cuerpo.push(efecto);
                    cuerpo.push(param);
                }
            }
            cuerpo.push(0);
        }
        let mut patron = (cuerpo.len() as u16).to_le_bytes().to_vec();
        patron.extend_from_slice(&(filas as u16).to_le_bytes());
        patron.extend_from_slice(&[0u8; 4]);
        patron.extend_from_slice(&cuerpo);
        d.extend_from_slice(&patron);

        // Y los datos de la muestra, al final.
        let p_datos = d.len();
        if comprimida {
            d.extend_from_slice(&comprime8(&onda, true));
        } else {
            d.extend(onda.iter().map(|v| *v as u8));
        }
        if con_instrumento {
            d[donde_inst..donde_inst + 4].copy_from_slice(&(p_inst as u32).to_le_bytes());
        }
        d[donde_m..donde_m + 4].copy_from_slice(&(p_m as u32).to_le_bytes());
        d[donde_p..donde_p + 4].copy_from_slice(&(p_p as u32).to_le_bytes());
        d[p_m + 0x48..p_m + 0x4C].copy_from_slice(&(p_datos as u32).to_le_bytes());
        // Y el canal 0 siempre existe aunque la prueba no lo use.
        let _ = canales;
        d
    }

    pub fn it_de_prueba() -> Vec<u8> {
        it(
            &[
                (0, 0, 60, 1, 255, 0, 0),
                (4, 1, 72, 1, 32, 0, 0),
                (8, 0, 64, 1, 255, 8, 0x42),
                (16, 0, 255, 0, 255, 0, 0),
                (24, 1, 60, 1, 64, 4, 0x08),
            ],
            4,
            32,
            true,
            false,
        )
    }

    fn toca(d: &[u8], segundos: f64) -> Vec<i16> {
        let mut c = It::abrir(d).unwrap();
        let mut salida = vec![0i16; (HZ as f64 * segundos) as usize * 2];
        let hechos = c.tocar(&mut salida);
        salida.truncate(hechos * 2);
        salida
    }

    fn fuerza(v: &[i16]) -> i64 {
        v.chunks_exact(2).map(|p| p[0].unsigned_abs() as i64 + p[1].unsigned_abs() as i64).sum()
    }

    #[test]
    fn una_nota_suena_a_su_frecuencia() {
        // C-5 es la nota 60 en IT: 8363 Hz leyendo una onda de 32 muestras.
        let d = it(&[(0, 0, 60, 1, 64, 0, 0)], 1, 64, false, false);
        let v = toca(&d, 0.5);
        let f = crate::pruebas_comunes::frecuencia(&v[..HZ as usize], 0);
        assert!((f - 261.3).abs() < 6.0, "C-5 deberia sonar a 261 Hz y suena a {f}");
        // Una octava mas arriba (la nota 72), el doble.
        let d = it(&[(0, 0, 72, 1, 64, 0, 0)], 1, 64, false, false);
        let v = toca(&d, 0.5);
        let f = crate::pruebas_comunes::frecuencia(&v[..HZ as usize], 0);
        assert!((f - 522.7).abs() < 12.0, "C-6 deberia sonar a 523 Hz y suena a {f}");
    }

    #[test]
    fn una_muestra_comprimida_se_descomprime_tal_cual() {
        // Una onda cualquiera, comprimida y vuelta a sacar: tiene que salir
        // igual, con y sin cambio de ancho por el medio.
        let onda: Vec<i8> = (0..200).map(|i| ((i * 37 % 97) as i32 - 48) as i8).collect();
        for cambiar in [false, true] {
            let apretada = comprime8(&onda, cambiar);
            let salida = descomprime8(&apretada, onda.len(), false);
            let esperado: Vec<i16> = onda.iter().map(|v| (*v as i16) << 8).collect();
            assert_eq!(salida, esperado, "con cambio de ancho = {cambiar}");
        }
    }

    #[test]
    fn una_muestra_comprimida_suena_igual_que_la_cruda() {
        let cruda = toca(&it(&[(0, 0, 60, 1, 64, 0, 0)], 1, 16, false, false), 0.2);
        let apretada = toca(&it(&[(0, 0, 60, 1, 64, 0, 0)], 1, 16, false, true), 0.2);
        assert_eq!(cruda.len(), apretada.len());
        assert!(cruda == apretada, "la muestra comprimida tiene que sonar igual que la cruda");
    }

    #[test]
    fn la_envolvente_y_el_desvanecido_apagan_la_nota() {
        // Con instrumento: la envolvente sube diez tics y la nota suelta se
        // desvanece hasta callarse.
        let d = it(&[(0, 0, 60, 1, 64, 0, 0), (8, 0, 255, 0, 255, 0, 0)], 1, 64, true, false);
        let v = toca(&d, 5.0);
        let tic = (HZ as f64 * 2.5 / 125.0) as usize;
        let trozo = |desde: usize, cuantos: usize| -> i64 {
            fuerza(&v[(desde * tic * 2).min(v.len())..((desde + cuantos) * tic * 2).min(v.len())])
        };
        // La nota se suelta en el tic 48; la envolvente tarda cien tics en
        // bajar del todo y luego la apaga el desvanecido.
        let (principio, medio, despues) = (trozo(0, 3), trozo(12, 3), trozo(170, 3));
        assert!(principio * 3 < medio, "al principio deberia sonar flojo ({principio} contra {medio})");
        assert!(despues * 3 < medio, "la nota suelta deberia apagarse ({despues} contra {medio})");
    }

    #[test]
    fn con_nna_de_seguir_la_nota_de_antes_no_se_corta() {
        // Dos notas seguidas en el mismo canal: con NNA de cortar queda una
        // voz sonando, y con NNA de seguir quedan las dos.
        let celdas = [(0, 0, 60, 1, 64, 0, 0), (6, 0, 67, 1, 64, 0, 0)];
        let vivas = |nna: u8| -> usize {
            let mut c = It::abrir(&it_con_nna(&celdas, 1, 64, true, false, nna)).unwrap();
            let tic = (HZ as f64 * 2.5 / 125.0) as usize;
            let mut buf = vec![0i16; tic * 2];
            // Hasta pasada la segunda nota (la fila 6 son 36 tics).
            for _ in 0..40 {
                c.tocar(&mut buf);
            }
            c.voces.iter().filter(|v| v.viva).count()
        };
        assert_eq!(vivas(0), 1, "con NNA de cortar solo deberia quedar la nota nueva");
        assert_eq!(vivas(1), 2, "con NNA de seguir deberian quedar las dos");
        assert_eq!(vivas(3), 2, "con NNA de desvanecerse la vieja sigue mientras se apaga");
    }

    #[test]
    fn la_velocidad_y_el_tempo_mandan_en_la_duracion() {
        let normal = It::abrir(&it(&[(0, 0, 60, 1, 64, 0, 0)], 1, 32, false, false)).unwrap();
        let largo = normal.ficha().muestras.unwrap();
        assert_eq!(largo, 32 * 6 * HZ as u64 * 25 / 10 / 125);
        // La A (velocidad) a 3 lo deja en la mitad.
        let rapido = It::abrir(&it(&[(0, 0, 60, 1, 64, 1, 3)], 1, 32, false, false)).unwrap();
        assert_eq!(rapido.ficha().muestras.unwrap(), largo / 2);
        // Y la T (tempo) al doble, tambien.
        let veloz = It::abrir(&it(&[(0, 0, 60, 1, 64, 20, 250)], 1, 32, false, false)).unwrap();
        assert_eq!(veloz.ficha().muestras.unwrap(), largo / 2);
    }

    #[test]
    fn el_patron_puede_tener_las_filas_que_quiera() {
        let c = It::abrir(&it(&[(0, 0, 60, 1, 64, 0, 0)], 1, 200, false, false)).unwrap();
        assert_eq!(c.ficha().muestras.unwrap(), 200 * 6 * HZ as u64 * 25 / 10 / 125);
    }

    #[test]
    fn la_ficha_dice_el_formato_y_el_titulo() {
        let c = It::abrir(&it_de_prueba()).unwrap();
        assert_eq!(c.ficha().titulo, "Cancion IT");
        assert!(c.ficha().formato.contains("2.20"), "{}", c.ficha().formato);
        assert!(c.ficha().formato.contains("lineal"), "{}", c.ficha().formato);
        assert!(c.ficha().formato.contains("instrumentos"), "{}", c.ficha().formato);
    }

    #[test]
    fn lo_que_no_es_it_no_se_abre() {
        assert!(matches!(It::abrir(b"no soy un modulo de nada"), Err(Fallo::Desconocido)));
        let mut d = it_de_prueba();
        d[0x26] = 0;
        d[0x27] = 0;
        assert!(matches!(It::abrir(&d), Err(Fallo::Roto(_))));
    }
}
