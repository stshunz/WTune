//! Modulos de FastTracker II (`.xm`).
//!
//! Es el formato de PC con mas musica de los noventa: patrones de hasta 256
//! filas y 32 canales, instrumentos con varias muestras repartidas por notas,
//! envolventes de volumen y de paneo, apagado de nota con desvanecido, vibrato
//! propio del instrumento y muestras de 8 o 16 bits guardadas por diferencias.
//!
//! Esta hecho siguiendo la documentacion del formato (la de Triton, la de
//! FT2) y lo que hacen los reproductores de referencia: la afinacion lineal
//! con 8363 Hz en el do central, las envolventes con punto de sostenido y
//! bucle, y los efectos de FT2 con su memoria por canal.

use crate::{a_i16, Cancion, Fallo, Ficha, HZ};

/// El periodo de la nota mas grave en afinacion lineal.
const PERIODO_ALTO: f64 = 10.0 * 12.0 * 16.0 * 4.0;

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
    bucle_inicio: usize,
    bucle_largo: usize,
    bucle: Bucle,
    volumen: u8,
    afinacion: i8,
    nota_relativa: i8,
    pan: f64,
}

#[derive(Clone, Default)]
struct Envolvente {
    puntos: Vec<(u16, u16)>,
    encendida: bool,
    sostenido: Option<usize>,
    bucle: Option<(usize, usize)>,
}

impl Envolvente {
    fn leer(&self, pos: u16) -> f64 {
        if self.puntos.is_empty() {
            return 64.0;
        }
        if pos <= self.puntos[0].0 {
            return self.puntos[0].1 as f64;
        }
        for par in self.puntos.windows(2) {
            let (a, b) = (par[0], par[1]);
            if pos <= b.0 {
                if b.0 == a.0 {
                    return b.1 as f64;
                }
                let t = (pos - a.0) as f64 / (b.0 - a.0) as f64;
                return a.1 as f64 + (b.1 as f64 - a.1 as f64) * t;
            }
        }
        self.puntos[self.puntos.len() - 1].1 as f64
    }

    /// Avanza la posicion teniendo en cuenta el bucle y el sostenido.
    fn avanza(&self, pos: u16, soltada: bool) -> u16 {
        let mut p = pos;
        if let Some(s) = self.sostenido {
            if !soltada && p == self.puntos[s.min(self.puntos.len() - 1)].0 {
                return p;
            }
        }
        if let Some((a, b)) = self.bucle {
            let (a, b) = (a.min(self.puntos.len() - 1), b.min(self.puntos.len() - 1));
            if p >= self.puntos[b].0 {
                return self.puntos[a].0;
            }
        }
        p = p.saturating_add(1);
        p
    }
}

#[derive(Clone)]
struct Instrumento {
    muestras: Vec<Muestra>,
    /// Que muestra toca cada una de las 96 notas.
    reparto: [u8; 96],
    volumen_env: Envolvente,
    pan_env: Envolvente,
    desvanecido: u32,
    vib_tipo: u8,
    vib_barrido: u8,
    vib_fondo: u8,
    vib_paso: u8,
}

impl Default for Instrumento {
    fn default() -> Self {
        Instrumento {
            muestras: Vec::new(),
            reparto: [0; 96],
            volumen_env: Envolvente::default(),
            pan_env: Envolvente::default(),
            desvanecido: 0,
            vib_tipo: 0,
            vib_barrido: 0,
            vib_fondo: 0,
            vib_paso: 0,
        }
    }
}

#[derive(Clone, Default)]
struct Canal {
    instrumento: usize,
    muestra: usize,
    pos: f64,
    atras: bool,
    sonando: bool,
    periodo: f64,
    destino: f64,
    nota: u8,
    volumen: i32,
    pan: f64,
    // Envolventes y desvanecido.
    env_vol: u16,
    env_pan: u16,
    soltada: bool,
    fundido: i32,
    vib_pos: u8,
    vib_cuenta: u8,
    // Memoria de los efectos.
    m_porta: u8,
    m_toneporta: u8,
    m_volumen: u8,
    m_volumen_fino: (u8, u8),
    m_porta_fino: (u8, u8),
    m_porta_extra: (u8, u8),
    m_vibrato: (u8, u8),
    m_tremolo: (u8, u8),
    m_desfase: u8,
    m_retrig: u8,
    m_tremor: u8,
    m_arpegio: u8,
    vibrato_pos: u8,
    vibrato_onda: u8,
    tremolo_pos: u8,
    tremolo_onda: u8,
    tremor_cuenta: u8,
    // La fila en curso.
    efecto: u8,
    param: u8,
    volumen_col: u8,
    nota_fila: u8,
    periodo_tic: f64,
    volumen_tic: i32,
    bucle_fila: usize,
    bucle_veces: u8,
}

pub struct Xm {
    instrumentos: Vec<Instrumento>,
    orden: Vec<u8>,
    /// Cada patron: filas x canales x (nota, instrumento, volumen, efecto, param).
    patrones: Vec<(usize, Vec<[u8; 5]>)>,
    canales_n: usize,
    canales: Vec<Canal>,
    lineal: bool,
    pos_orden: usize,
    fila: usize,
    tic: u32,
    velocidad: u32,
    tempo: u32,
    velocidad_inicial: u32,
    tempo_inicial: u32,
    volumen_global: i32,
    quedan_tic: f64,
    retraso_patron: u32,
    salto: Option<(usize, usize)>,
    visitadas: Vec<bool>,
    acabada: bool,
    ficha: Ficha,
}

/// Si los bytes son de un modulo de FastTracker II.
pub fn es_xm(d: &[u8]) -> bool {
    d.len() > 80 && &d[..17] == b"Extended Module: " && d[37] == 0x1A
}

fn texto(d: &[u8]) -> String {
    String::from_utf8_lossy(d).trim_end_matches(['\0', ' ']).trim_end().to_string()
}

/// La onda de los vibratos y los tremolos de FT2, de -255 a 255.
fn onda(tipo: u8, pos: u8) -> f64 {
    let p = pos & 63;
    match tipo & 3 {
        0 => (p as f64 * std::f64::consts::TAU / 64.0).sin() * 255.0,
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

impl Xm {
    pub fn abrir(d: &[u8]) -> Result<Xm, Fallo> {
        if !es_xm(d) {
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
        let version = w(58);
        let cabeza = dw(60);
        let largo = w(64);
        let canales_n = w(68);
        let patrones_n = w(70);
        let instrumentos_n = w(72);
        let lineal = w(74) & 1 != 0;
        let velocidad = w(76).max(1);
        let tempo = w(78).clamp(32, 255);
        if canales_n == 0 || canales_n > 64 || largo == 0 {
            return Err(Fallo::Roto(format!("dice que tiene {canales_n} canales y {largo} posiciones")));
        }
        if version < 0x0102 {
            return Err(Fallo::SinHacer(format!(
                "es un XM de la version {}.{:02} y solo se leen los de la 1.02 en adelante",
                version >> 8,
                version & 0xFF
            )));
        }
        let orden: Vec<u8> = d[80.min(d.len())..(80 + largo).min(d.len())]
            .iter()
            .copied()
            .filter(|p| (*p as usize) < patrones_n)
            .collect();
        if orden.is_empty() {
            return Err(Fallo::Roto("la lista de posiciones no lleva ningun patron".into()));
        }

        // --- los patrones
        let mut p = 60 + cabeza;
        let mut patrones = Vec::with_capacity(patrones_n);
        for _ in 0..patrones_n {
            if p + 9 > d.len() {
                patrones.push((64, vec![[0u8; 5]; 64 * canales_n]));
                continue;
            }
            let cabeza_p = dw(p);
            let filas = if version == 0x0102 { d[p + 5] as usize + 1 } else { w(p + 5) };
            let empaquetado = if version == 0x0102 { w(p + 6) } else { w(p + 7) };
            let filas = filas.clamp(1, 256);
            let mut celdas = vec![[0u8; 5]; filas * canales_n];
            let cuerpo_en = p + cabeza_p.max(if version == 0x0102 { 8 } else { 9 });
            let cuerpo = &d[cuerpo_en.min(d.len())..(cuerpo_en + empaquetado).min(d.len())];
            let mut j = 0usize;
            'filas: for f in 0..filas {
                for c in 0..canales_n {
                    if j >= cuerpo.len() {
                        break 'filas;
                    }
                    let b = cuerpo[j];
                    j += 1;
                    let mut celda = [0u8; 5];
                    if b & 0x80 != 0 {
                        for (k, bit) in [0x01u8, 0x02, 0x04, 0x08, 0x10].iter().enumerate() {
                            if b & bit != 0 {
                                if j >= cuerpo.len() {
                                    break 'filas;
                                }
                                celda[k] = cuerpo[j];
                                j += 1;
                            }
                        }
                    } else {
                        if j + 3 >= cuerpo.len() {
                            break 'filas;
                        }
                        celda = [b, cuerpo[j], cuerpo[j + 1], cuerpo[j + 2], cuerpo[j + 3]];
                        j += 4;
                    }
                    celdas[f * canales_n + c] = celda;
                }
            }
            patrones.push((filas, celdas));
            p = cuerpo_en + empaquetado;
        }

        // --- los instrumentos, cada uno con sus muestras
        let mut instrumentos = Vec::with_capacity(instrumentos_n);
        for _ in 0..instrumentos_n {
            if p + 29 > d.len() {
                instrumentos.push(Instrumento::default());
                continue;
            }
            let tam = dw(p).max(29);
            let cuantas = w(p + 27);
            let mut inst = Instrumento::default();
            let mut siguiente = p + tam;
            if cuantas > 0 && p + 0xF1 <= d.len() {
                let tam_m = dw(p + 29).max(40);
                for (n, v) in inst.reparto.iter_mut().enumerate() {
                    *v = d[p + 33 + n];
                }
                let lee_env = |donde: usize, cuantos: usize| -> Vec<(u16, u16)> {
                    (0..cuantos.min(12))
                        .map(|i| (w(donde + i * 4) as u16, w(donde + i * 4 + 2) as u16))
                        .collect()
                };
                let puntos_v = d[p + 225] as usize;
                let puntos_p = d[p + 226] as usize;
                let tipo_v = d[p + 233];
                let tipo_p = d[p + 234];
                inst.volumen_env = Envolvente {
                    puntos: lee_env(p + 129, puntos_v),
                    encendida: tipo_v & 1 != 0,
                    sostenido: (tipo_v & 2 != 0).then(|| d[p + 227] as usize),
                    bucle: (tipo_v & 4 != 0).then(|| (d[p + 228] as usize, d[p + 229] as usize)),
                };
                inst.pan_env = Envolvente {
                    puntos: lee_env(p + 177, puntos_p),
                    encendida: tipo_p & 1 != 0,
                    sostenido: (tipo_p & 2 != 0).then(|| d[p + 230] as usize),
                    bucle: (tipo_p & 4 != 0).then(|| (d[p + 231] as usize, d[p + 232] as usize)),
                };
                inst.vib_tipo = d[p + 235];
                inst.vib_barrido = d[p + 236];
                inst.vib_fondo = d[p + 237];
                inst.vib_paso = d[p + 238];
                inst.desvanecido = w(p + 239) as u32;
                // Las cabeceras de las muestras van seguidas, y detras los datos.
                let mut cabeceras = Vec::with_capacity(cuantas);
                let mut q = p + tam;
                for _ in 0..cuantas {
                    if q + 40 > d.len() {
                        break;
                    }
                    let largo = dw(q);
                    let bucle_a = dw(q + 4);
                    let bucle_n = dw(q + 8);
                    let tipo = d[q + 14];
                    let m = Muestra {
                        volumen: d[q + 12].min(64),
                        afinacion: d[q + 13] as i8,
                        pan: d[q + 15] as f64 / 255.0,
                        nota_relativa: d[q + 16] as i8,
                        bucle: match tipo & 3 {
                            1 => Bucle::Adelante,
                            2 | 3 => Bucle::IdaYVuelta,
                            _ => Bucle::No,
                        },
                        bucle_inicio: bucle_a,
                        bucle_largo: bucle_n,
                        ..Default::default()
                    };
                    cabeceras.push((m, largo, tipo & 16 != 0));
                    q += tam_m;
                }
                for (mut m, largo, de_16) in cabeceras {
                    let cuantos = if de_16 { largo / 2 } else { largo };
                    if q + largo <= d.len() && cuantos > 0 {
                        // Las muestras van guardadas por diferencias.
                        m.datos = Vec::with_capacity(cuantos);
                        let mut v: i32 = 0;
                        for n in 0..cuantos {
                            if de_16 {
                                let b = &d[q + n * 2..q + n * 2 + 2];
                                v = (v + i16::from_le_bytes([b[0], b[1]]) as i32) as i16 as i32;
                                m.datos.push(v as i16);
                            } else {
                                v = (v + d[q + n] as i8 as i32) as i8 as i32;
                                m.datos.push((v as i16) << 8);
                            }
                        }
                        if de_16 {
                            m.bucle_inicio /= 2;
                            m.bucle_largo /= 2;
                        }
                        if m.bucle_inicio >= m.datos.len() || m.bucle_largo == 0 {
                            m.bucle = Bucle::No;
                        } else {
                            m.bucle_largo = m.bucle_largo.min(m.datos.len() - m.bucle_inicio);
                        }
                    }
                    q += largo;
                    inst.muestras.push(m);
                }
                siguiente = q;
            }
            instrumentos.push(inst);
            p = siguiente;
        }

        let titulo = texto(&d[17..37]);
        let hecho_con = texto(&d[38..58]);
        let mut m = Xm {
            instrumentos,
            orden,
            patrones,
            canales_n,
            canales: Vec::new(),
            lineal,
            pos_orden: 0,
            fila: 0,
            tic: 0,
            velocidad: velocidad as u32,
            tempo: tempo as u32,
            velocidad_inicial: velocidad as u32,
            tempo_inicial: tempo as u32,
            volumen_global: 64,
            quedan_tic: 0.0,
            retraso_patron: 0,
            salto: None,
            visitadas: Vec::new(),
            acabada: false,
            ficha: Ficha {
                formato: format!(
                    "XM (FastTracker II {}.{:02}, {canales_n} canales, afinacion {}{})",
                    version >> 8,
                    version & 0xFF,
                    if lineal { "lineal" } else { "de Amiga" },
                    if hecho_con.is_empty() { String::new() } else { format!(", hecho con {hecho_con}") }
                ),
                titulo,
                autor: String::new(),
                sistema: "PC".into(),
                ..Default::default()
            },
        };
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

    /// El periodo de una nota (1..96) con la muestra que le toca.
    fn periodo_de(&self, nota: u8, inst: usize, muestra: usize) -> f64 {
        let m = self.instrumentos.get(inst.wrapping_sub(1)).and_then(|i| i.muestras.get(muestra));
        let (afinacion, relativa) = m.map(|m| (m.afinacion as f64, m.nota_relativa as f64)).unwrap_or((0.0, 0.0));
        let real = nota as f64 - 1.0 + relativa;
        if self.lineal {
            PERIODO_ALTO - real * 64.0 - afinacion / 2.0
        } else {
            // La misma curva que la tabla del Amiga, pero sin saltos.
            1712.0 * 2f64.powf(-(real - 48.0) / 12.0 - afinacion / (12.0 * 128.0))
        }
    }

    fn disparar(&mut self, c: usize) {
        let canal = &mut self.canales[c];
        canal.periodo = canal.destino;
        canal.pos = 0.0;
        canal.atras = false;
        canal.sonando = canal.periodo > 0.0;
        canal.vibrato_pos = 0;
        canal.tremolo_pos = 0;
        canal.tremor_cuenta = 0;
        canal.vib_pos = 0;
        canal.vib_cuenta = 0;
        canal.env_vol = 0;
        canal.env_pan = 0;
        canal.soltada = false;
        canal.fundido = 65536;
    }

    /// Apaga la nota: a partir de aqui manda el desvanecido.
    fn soltar(&mut self, c: usize) {
        let canal = &mut self.canales[c];
        canal.soltada = true;
        let inst = self.instrumentos.get(canal.instrumento.wrapping_sub(1));
        // Sin envolvente de volumen, soltar calla del todo.
        if !inst.map(|i| i.volumen_env.encendida).unwrap_or(false) {
            canal.volumen = 0;
        }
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
                .unwrap_or([0u8; 5]);
            let (nota, inst, vol, efecto, param) = (celda[0], celda[1] as usize, celda[2], celda[3], celda[4]);
            let (x, y) = (param >> 4, param & 15);
            {
                let canal = &mut self.canales[c];
                canal.efecto = efecto;
                canal.param = param;
                canal.volumen_col = vol;
                canal.nota_fila = nota;
                canal.periodo_tic = 0.0;
                canal.volumen_tic = 0;
            }
            // El instrumento se coge aunque no venga nota.
            if inst > 0 && inst <= self.instrumentos.len() {
                let muestra = {
                    let n = self.canales[c].nota;
                    let i = &self.instrumentos[inst - 1];
                    i.reparto[(n.max(1) as usize - 1).min(95)] as usize
                };
                let (v, pan) = self.instrumentos[inst - 1]
                    .muestras
                    .get(muestra)
                    .map(|m| (m.volumen as i32, m.pan))
                    .unwrap_or((64, 0.5));
                let canal = &mut self.canales[c];
                canal.instrumento = inst;
                canal.volumen = v;
                canal.pan = pan;
                canal.fundido = 65536;
                canal.soltada = false;
                canal.env_vol = 0;
                canal.env_pan = 0;
            }
            if nota == 97 {
                self.soltar(c);
            } else if nota > 0 && nota <= 96 {
                let instrumento = self.canales[c].instrumento;
                let muestra = self
                    .instrumentos
                    .get(instrumento.wrapping_sub(1))
                    .map(|i| i.reparto[(nota as usize - 1).min(95)] as usize)
                    .unwrap_or(0);
                let p = self.periodo_de(nota, instrumento, muestra);
                {
                    let canal = &mut self.canales[c];
                    canal.nota = nota;
                    canal.muestra = muestra;
                    canal.destino = p;
                }
                // El portamento de nota no reempieza la muestra, y ED la retrasa.
                let porta = efecto == 3 || efecto == 5 || (vol & 0xF0) == 0xF0;
                let retrasada = efecto == 0xE && x == 0xD && y != 0;
                if !porta && !retrasada {
                    self.disparar(c);
                } else if porta {
                    self.canales[c].sonando = self.canales[c].sonando || p > 0.0;
                }
            }

            // --- la columna de volumen
            let canal = &mut self.canales[c];
            match vol >> 4 {
                0 => {}
                1..=4 => canal.volumen = (vol as i32 - 0x10).min(64),
                5 if vol == 0x50 => canal.volumen = 64,
                0xA => canal.m_vibrato.0 = vol & 15,
                0xB => canal.m_vibrato.1 = vol & 15,
                0xC => canal.pan = (vol & 15) as f64 / 15.0,
                0xF => {
                    if vol & 15 != 0 {
                        canal.m_toneporta = (vol & 15) * 16;
                    }
                }
                _ => {}
            }
            // Los finos de la columna de volumen van en el tic 0.
            match vol >> 4 {
                8 => canal.volumen = (canal.volumen - (vol & 15) as i32).max(0),
                9 => canal.volumen = (canal.volumen + (vol & 15) as i32).min(64),
                _ => {}
            }

            // --- los efectos de toda la cancion
            match efecto {
                0xB => {
                    let destino = param as usize;
                    if destino < self.orden.len() {
                        self.salto = Some((destino, 0));
                    } else {
                        self.acabada = true;
                    }
                }
                0xD => {
                    let fila = (x * 10 + y) as usize;
                    self.salto = Some((self.pos_orden + 1, fila));
                }
                0xF => {
                    if param == 0 {
                        self.acabada = true;
                    } else if param < 32 {
                        self.velocidad = param as u32;
                    } else {
                        self.tempo = param as u32;
                    }
                }
                0x10 => self.volumen_global = (param as i32).min(64),
                0xE if x == 0x6 => {
                    // E6y: el bucle de patron.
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
                0xE if x == 0xE => self.retraso_patron = y as u32,
                _ => {}
            }

            // --- y los de este canal
            let canal = &mut self.canales[c];
            match efecto {
                0x0 if param != 0 => canal.m_arpegio = param,
                0x1 | 0x2 => {
                    if param != 0 {
                        canal.m_porta = param;
                    }
                }
                0x3 => {
                    if param != 0 {
                        canal.m_toneporta = param;
                    }
                }
                0x4 | 0x6 => {
                    if efecto == 4 {
                        if x != 0 {
                            canal.m_vibrato.0 = x;
                        }
                        if y != 0 {
                            canal.m_vibrato.1 = y;
                        }
                    }
                }
                0x5 | 0xA => {
                    if param != 0 {
                        canal.m_volumen = param;
                    }
                }
                0x7 => {
                    if x != 0 {
                        canal.m_tremolo.0 = x;
                    }
                    if y != 0 {
                        canal.m_tremolo.1 = y;
                    }
                }
                0x8 => canal.pan = param as f64 / 255.0,
                0x9 => {
                    if param != 0 {
                        canal.m_desfase = param;
                    }
                    if nota > 0 && nota <= 96 {
                        canal.pos = canal.m_desfase as f64 * 256.0;
                    }
                }
                0xC => canal.volumen = (param as i32).min(64),
                0x11 if param != 0 => canal.m_volumen = param,
                0x14 => {
                    if param == 0 {
                        // K sin nada: apagar la nota ya.
                        self.soltar(c);
                    }
                }
                0x15 => {
                    canal.env_vol = param as u16;
                    canal.env_pan = param as u16;
                }
                0x19 if param != 0 => canal.m_volumen = param,
                0x1B if param != 0 => canal.m_retrig = param,
                0x1D if param != 0 => canal.m_tremor = param,
                0x21 => match x {
                    1 => {
                        if y != 0 {
                            canal.m_porta_extra.0 = y;
                        }
                        canal.periodo -= canal.m_porta_extra.0 as f64;
                    }
                    2 => {
                        if y != 0 {
                            canal.m_porta_extra.1 = y;
                        }
                        canal.periodo += canal.m_porta_extra.1 as f64;
                    }
                    _ => {}
                },
                0xE => match x {
                    0x1 => {
                        if y != 0 {
                            canal.m_porta_fino.0 = y;
                        }
                        canal.periodo -= canal.m_porta_fino.0 as f64 * 4.0;
                    }
                    0x2 => {
                        if y != 0 {
                            canal.m_porta_fino.1 = y;
                        }
                        canal.periodo += canal.m_porta_fino.1 as f64 * 4.0;
                    }
                    0x4 => canal.vibrato_onda = y,
                    0x5 => {} // la afinacion fina de la nota, poco usada
                    0x7 => canal.tremolo_onda = y,
                    0x8 => canal.pan = y as f64 / 15.0,
                    0xA => {
                        if y != 0 {
                            canal.m_volumen_fino.0 = y;
                        }
                        canal.volumen = (canal.volumen + canal.m_volumen_fino.0 as i32).min(64);
                    }
                    0xB => {
                        if y != 0 {
                            canal.m_volumen_fino.1 = y;
                        }
                        canal.volumen = (canal.volumen - canal.m_volumen_fino.1 as i32).max(0);
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }

    /// Los efectos que trabajan en los tics que no son el primero.
    fn efectos_de_tic(&mut self) {
        let tic = self.tic;
        for c in 0..self.canales_n {
            {
                let canal = &mut self.canales[c];
                canal.periodo_tic = 0.0;
                canal.volumen_tic = 0;
                let vol = canal.volumen_col;
                // La columna de volumen tambien trabaja por tics.
                match vol >> 4 {
                    6 => canal.volumen = (canal.volumen - (vol & 15) as i32).max(0),
                    7 => canal.volumen = (canal.volumen + (vol & 15) as i32).min(64),
                    0xD => canal.pan = (canal.pan - (vol & 15) as f64 / 64.0).max(0.0),
                    0xE => canal.pan = (canal.pan + (vol & 15) as f64 / 64.0).min(1.0),
                    _ => {}
                }
                if vol >> 4 == 0xA || vol >> 4 == 0xB || (vol >> 4 == 0xF && canal.efecto != 3) {
                    // Vibrato y portamento de la columna de volumen.
                    if vol >> 4 == 0xF {
                        let paso = canal.m_toneporta as f64;
                        if canal.destino > 0.0 {
                            if canal.periodo < canal.destino {
                                canal.periodo = (canal.periodo + paso).min(canal.destino);
                            } else {
                                canal.periodo = (canal.periodo - paso).max(canal.destino);
                            }
                        }
                    } else {
                        canal.periodo_tic = onda(canal.vibrato_onda, canal.vibrato_pos) * canal.m_vibrato.1 as f64 / 32.0;
                        canal.vibrato_pos = canal.vibrato_pos.wrapping_add(canal.m_vibrato.0 * 4);
                    }
                }
            }
            let param = self.canales[c].param;
            let (x, y) = (param >> 4, param & 15);
            let efecto = self.canales[c].efecto;
            let canal = &mut self.canales[c];
            match efecto {
                0x0 => {
                    let salto = match tic % 3 {
                        0 => 0,
                        1 => canal.m_arpegio >> 4,
                        _ => canal.m_arpegio & 15,
                    };
                    if salto > 0 {
                        // En lineal cada semitono son 64 unidades de periodo.
                        canal.periodo_tic = if self.lineal {
                            -(salto as f64) * 64.0
                        } else {
                            canal.periodo * (2f64.powf(-(salto as f64) / 12.0) - 1.0)
                        };
                    }
                }
                0x1 => canal.periodo = (canal.periodo - canal.m_porta as f64 * 4.0).max(1.0),
                0x2 => canal.periodo += canal.m_porta as f64 * 4.0,
                0x3 | 0x5 => {
                    let paso = canal.m_toneporta as f64 * 4.0;
                    if canal.destino > 0.0 {
                        if canal.periodo < canal.destino {
                            canal.periodo = (canal.periodo + paso).min(canal.destino);
                        } else {
                            canal.periodo = (canal.periodo - paso).max(canal.destino);
                        }
                    }
                }
                0x4 | 0x6 => {
                    canal.periodo_tic = onda(canal.vibrato_onda, canal.vibrato_pos) * canal.m_vibrato.1 as f64 / 32.0;
                    canal.vibrato_pos = canal.vibrato_pos.wrapping_add(canal.m_vibrato.0 * 4);
                }
                0x7 => {
                    canal.volumen_tic = (onda(canal.tremolo_onda, canal.tremolo_pos) * canal.m_tremolo.1 as f64 / 64.0 / 4.0) as i32;
                    canal.tremolo_pos = canal.tremolo_pos.wrapping_add(canal.m_tremolo.0 * 4);
                }
                0x1D => {
                    let (encendido, apagado) = ((canal.m_tremor >> 4) + 1, (canal.m_tremor & 15) + 1);
                    canal.tremor_cuenta = canal.tremor_cuenta.wrapping_add(1);
                    if canal.tremor_cuenta % (encendido + apagado) >= encendido {
                        canal.volumen_tic = -canal.volumen;
                    }
                }
                0xE if x == 0x9 => {
                    if y != 0 && tic % y as u32 == 0 {
                        canal.pos = 0.0;
                        canal.atras = false;
                    }
                }
                0xE if x == 0xC && tic == y as u32 => canal.volumen = 0,
                _ => {}
            }
            // Los deslizamientos de volumen (A, 5 y 6 los comparten).
            let canal = &mut self.canales[c];
            if matches!(efecto, 0x5 | 0x6 | 0xA) {
                let (a, b) = (canal.m_volumen >> 4, canal.m_volumen & 15);
                if a > 0 {
                    canal.volumen = (canal.volumen + a as i32).min(64);
                } else {
                    canal.volumen = (canal.volumen - b as i32).max(0);
                }
            }
            if efecto == 0x11 {
                // H: el volumen general poco a poco.
                let (a, b) = (self.canales[c].m_volumen >> 4, self.canales[c].m_volumen & 15);
                self.volumen_global = if a > 0 {
                    (self.volumen_global + a as i32).min(64)
                } else {
                    (self.volumen_global - b as i32).max(0)
                };
            }
            if efecto == 0x19 {
                // P: el paneo poco a poco.
                let (a, b) = (self.canales[c].m_volumen >> 4, self.canales[c].m_volumen & 15);
                let canal = &mut self.canales[c];
                canal.pan = if a > 0 { (canal.pan + a as f64 / 64.0).min(1.0) } else { (canal.pan - b as f64 / 64.0).max(0.0) };
            }
            if efecto == 0x1B {
                // R: volver a disparar con cambio de volumen.
                let cada = (self.canales[c].m_retrig & 15).max(1) as u32;
                if tic % cada == 0 {
                    let modo = self.canales[c].m_retrig >> 4;
                    let v = self.canales[c].volumen;
                    self.canales[c].volumen = match modo {
                        1..=5 => v - (1 << (modo - 1)),
                        6 => v * 2 / 3,
                        7 => v / 2,
                        9..=0xD => v + (1 << (modo - 9)),
                        0xE => v * 3 / 2,
                        0xF => v * 2,
                        _ => v,
                    }
                    .clamp(0, 64);
                    self.disparar(c);
                }
            }
            if efecto == 0xE && x == 0xD && tic == y as u32 {
                self.disparar(c);
            }
        }
    }

    /// Mueve las envolventes y el desvanecido un tic.
    fn envolventes(&mut self) {
        for c in 0..self.canales_n {
            let Some(inst) = self.instrumentos.get(self.canales[c].instrumento.wrapping_sub(1)) else {
                continue;
            };
            let (vol_env, pan_env, desvanecido) = (&inst.volumen_env, &inst.pan_env, inst.desvanecido);
            let canal = &mut self.canales[c];
            if vol_env.encendida && !vol_env.puntos.is_empty() {
                canal.env_vol = vol_env.avanza(canal.env_vol, canal.soltada);
            }
            if pan_env.encendida && !pan_env.puntos.is_empty() {
                canal.env_pan = pan_env.avanza(canal.env_pan, canal.soltada);
            }
            if canal.soltada && vol_env.encendida {
                canal.fundido -= desvanecido as i32 * 2;
                if canal.fundido <= 0 {
                    canal.fundido = 0;
                    canal.sonando = false;
                }
            }
            // El vibrato del propio instrumento.
            if inst.vib_fondo > 0 {
                let barrido = if inst.vib_barrido == 0 {
                    1.0
                } else {
                    (canal.vib_cuenta as f64 / inst.vib_barrido as f64).min(1.0)
                };
                let v = onda(inst.vib_tipo, canal.vib_pos) * inst.vib_fondo as f64 / 128.0 * barrido;
                canal.periodo_tic += v;
                canal.vib_pos = canal.vib_pos.wrapping_add(inst.vib_paso / 4);
                canal.vib_cuenta = canal.vib_cuenta.saturating_add(1);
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

impl Cancion for Xm {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let mut hechos = 0;
        let escala = 1.2 / (self.canales_n as f64).sqrt() / 32768.0 / 64.0 / 64.0 / 65536.0;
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
            let global = self.volumen_global as f64;
            let lineal = self.lineal;
            for canal in self.canales.iter_mut() {
                if !canal.sonando || canal.periodo <= 0.0 || canal.instrumento == 0 {
                    continue;
                }
                let Some(inst) = self.instrumentos.get(canal.instrumento - 1) else { continue };
                let Some(m) = inst.muestras.get(canal.muestra) else {
                    canal.sonando = false;
                    continue;
                };
                if m.datos.is_empty() {
                    canal.sonando = false;
                    continue;
                }
                // El bucle, que puede ser de ida y vuelta.
                let (a, n) = (m.bucle_inicio, m.bucle_largo);
                match m.bucle {
                    Bucle::No => {
                        if canal.pos >= m.datos.len() as f64 {
                            canal.sonando = false;
                            continue;
                        }
                    }
                    Bucle::Adelante => {
                        if canal.pos >= (a + n) as f64 {
                            canal.pos = a as f64 + (canal.pos - (a + n) as f64) % n as f64;
                        }
                    }
                    Bucle::IdaYVuelta => {
                        if canal.pos >= (a + n) as f64 {
                            canal.pos = (a + n) as f64 - (canal.pos - (a + n) as f64) - 1.0;
                            canal.atras = true;
                        } else if canal.pos < a as f64 {
                            canal.pos = a as f64 + (a as f64 - canal.pos);
                            canal.atras = false;
                        }
                    }
                }
                let i = (canal.pos as usize).min(m.datos.len() - 1);
                let v0 = m.datos[i] as f64;
                let v1 = m.datos.get(i + 1).copied().map(|v| v as f64).unwrap_or(v0);
                let frac = canal.pos - canal.pos.floor();
                // Volumen: el del canal, la envolvente, el desvanecido y el general.
                let env = if inst.volumen_env.encendida && !inst.volumen_env.puntos.is_empty() {
                    inst.volumen_env.leer(canal.env_vol) / 64.0
                } else {
                    1.0
                };
                let volumen = (canal.volumen + canal.volumen_tic).clamp(0, 64) as f64 * env * canal.fundido as f64;
                let v = (v0 + (v1 - v0) * frac) * volumen * global * escala;
                // Paneo: el del canal movido por su envolvente.
                let pan = if inst.pan_env.encendida && !inst.pan_env.puntos.is_empty() {
                    (canal.pan + (inst.pan_env.leer(canal.env_pan) - 32.0) / 64.0).clamp(0.0, 1.0)
                } else {
                    canal.pan
                };
                izq += v * (1.0 - pan);
                der += v * pan;
                let periodo = canal.periodo + canal.periodo_tic;
                let frecuencia = if lineal {
                    8363.0 * 2f64.powf((6.0 * 12.0 * 16.0 * 4.0 - periodo) / (12.0 * 16.0 * 4.0))
                } else {
                    8363.0 * 1712.0 / periodo.max(1.0)
                };
                let paso = frecuencia / HZ as f64;
                if canal.atras && m.bucle == Bucle::IdaYVuelta {
                    canal.pos -= paso;
                } else {
                    canal.pos += paso;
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
        self.canales = vec![
            Canal {
                pan: 0.5,
                fundido: 65536,
                ..Default::default()
            };
            self.canales_n
        ];
        self.pos_orden = 0;
        self.fila = 0;
        self.tic = 0;
        self.velocidad = self.velocidad_inicial;
        self.tempo = self.tempo_inicial;
        self.volumen_global = 64;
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

    /// Un XM de un patron con un instrumento de una muestra: una onda
    /// cuadrada de 32 muestras en bucle, que a C-4 (la nota 49) suena a
    /// 8363/32 = 261 Hz. `celdas` son (fila, canal, nota, instrumento,
    /// volumen, efecto, param).
    pub fn xm(celdas: &[(usize, usize, u8, u8, u8, u8, u8)], canales: usize, filas: usize, envolvente: bool) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(b"Extended Module: ");
        let mut nombre = vec![b' '; 20];
        nombre[..11].copy_from_slice(b"Cancion XM\0");
        d.extend_from_slice(&nombre);
        d.push(0x1A);
        let mut hecho = vec![0u8; 20];
        hecho[..6].copy_from_slice(b"WTune\0");
        d.extend_from_slice(&hecho);
        d.extend_from_slice(&0x0104u16.to_le_bytes());
        d.extend_from_slice(&276u32.to_le_bytes()); // lo que mide la cabecera
        d.extend_from_slice(&1u16.to_le_bytes()); // posiciones
        d.extend_from_slice(&0u16.to_le_bytes()); // por donde vuelve a empezar
        d.extend_from_slice(&(canales as u16).to_le_bytes());
        d.extend_from_slice(&1u16.to_le_bytes()); // patrones
        d.extend_from_slice(&1u16.to_le_bytes()); // instrumentos
        d.extend_from_slice(&1u16.to_le_bytes()); // afinacion lineal
        d.extend_from_slice(&6u16.to_le_bytes()); // velocidad
        d.extend_from_slice(&125u16.to_le_bytes()); // tempo
        d.extend_from_slice(&[0u8; 256]); // la lista de posiciones: el patron 0

        // --- el patron
        let mut cuerpo = Vec::new();
        for f in 0..filas {
            for c in 0..canales {
                let cel = celdas.iter().copied().find(|(ff, cc, ..)| *ff == f && *cc == c);
                match cel {
                    None => cuerpo.push(0x80), // celda vacia
                    Some((_, _, nota, inst, vol, efecto, param)) => {
                        let mut banderas = 0x80u8;
                        if nota != 0 {
                            banderas |= 1;
                        }
                        if inst != 0 {
                            banderas |= 2;
                        }
                        if vol != 0 {
                            banderas |= 4;
                        }
                        if efecto != 0 || param != 0 {
                            banderas |= 8 | 16;
                        }
                        cuerpo.push(banderas);
                        for (bit, v) in [(1u8, nota), (2, inst), (4, vol), (8, efecto), (16, param)] {
                            if banderas & bit != 0 {
                                cuerpo.push(v);
                            }
                        }
                    }
                }
            }
        }
        d.extend_from_slice(&9u32.to_le_bytes());
        d.push(0);
        d.extend_from_slice(&(filas as u16).to_le_bytes());
        d.extend_from_slice(&(cuerpo.len() as u16).to_le_bytes());
        d.extend_from_slice(&cuerpo);

        // --- el instrumento
        let onda: Vec<i8> = (0..32).map(|i| if i < 16 { 100 } else { -100 }).collect();
        let mut inst = vec![0u8; 263];
        inst[..4].copy_from_slice(&263u32.to_le_bytes());
        inst[4..8].copy_from_slice(b"onda");
        inst[26] = 0;
        inst[27..29].copy_from_slice(&1u16.to_le_bytes()); // una muestra
        inst[29..33].copy_from_slice(&40u32.to_le_bytes());
        if envolvente {
            // Tres puntos: sube a tope en 10 tics y baja a cero en 50.
            let puntos: [(u16, u16); 3] = [(0, 0), (10, 64), (50, 0)];
            for (i, (x, y)) in puntos.iter().enumerate() {
                inst[129 + i * 4..131 + i * 4].copy_from_slice(&x.to_le_bytes());
                inst[131 + i * 4..133 + i * 4].copy_from_slice(&y.to_le_bytes());
            }
            inst[225] = 3; // tres puntos
            inst[233] = 1; // envolvente encendida
            inst[239..241].copy_from_slice(&1024u16.to_le_bytes()); // desvanecido
        }
        d.extend_from_slice(&inst);
        let mut cab = vec![0u8; 40];
        cab[..4].copy_from_slice(&(onda.len() as u32).to_le_bytes());
        cab[4..8].copy_from_slice(&0u32.to_le_bytes());
        cab[8..12].copy_from_slice(&(onda.len() as u32).to_le_bytes());
        cab[12] = 64; // volumen
        cab[14] = 1; // en bucle hacia delante
        cab[15] = 128; // centrada
        cab[18..22].copy_from_slice(b"onda");
        d.extend_from_slice(&cab);
        // Los datos, guardados por diferencias.
        let mut anterior = 0i8;
        for v in &onda {
            d.push(v.wrapping_sub(anterior) as u8);
            anterior = *v;
        }
        d
    }

    pub fn xm_de_prueba() -> Vec<u8> {
        xm(
            &[
                (0, 0, 49, 1, 0, 0, 0),
                (4, 1, 61, 1, 0x30, 0, 0),
                (8, 0, 49, 1, 0, 4, 0x42),
                (16, 0, 97, 0, 0, 0, 0),
                (24, 1, 49, 1, 0, 0xA, 0x08),
            ],
            4,
            32,
            true,
        )
    }

    fn toca(d: &[u8], segundos: f64) -> Vec<i16> {
        let mut c = Xm::abrir(d).unwrap();
        let mut salida = vec![0i16; (HZ as f64 * segundos) as usize * 2];
        let hechos = c.tocar(&mut salida);
        salida.truncate(hechos * 2);
        salida
    }

    #[test]
    fn una_nota_suena_a_su_frecuencia() {
        // C-4 es la nota 49 en el XM: 8363 Hz leyendo una onda de 32 muestras.
        let d = xm(&[(0, 0, 49, 1, 0, 0, 0)], 1, 64, false);
        let v = toca(&d, 0.5);
        let f = crate::pruebas_comunes::frecuencia(&v[..HZ as usize], 0);
        assert!((f - 261.3).abs() < 6.0, "C-4 deberia sonar a 261 Hz y suena a {f}");
        // Una octava mas arriba (la nota 61), el doble.
        let d = xm(&[(0, 0, 61, 1, 0, 0, 0)], 1, 64, false);
        let v = toca(&d, 0.5);
        let f = crate::pruebas_comunes::frecuencia(&v[..HZ as usize], 0);
        assert!((f - 522.7).abs() < 12.0, "C-5 deberia sonar a 523 Hz y suena a {f}");
    }

    #[test]
    fn la_envolvente_de_volumen_sube_y_baja() {
        // La envolvente de la prueba sube de 0 a 64 en diez tics y luego baja.
        let d = xm(&[(0, 0, 49, 1, 0, 0, 0)], 1, 64, true);
        let v = toca(&d, 1.0);
        let tic = (HZ as f64 * 2.5 / 125.0) as usize;
        let fuerza = |desde: usize, cuantos: usize| -> i64 {
            v.chunks_exact(2)
                .skip(desde * tic)
                .take(cuantos * tic)
                .map(|p| p[0].unsigned_abs() as i64)
                .sum()
        };
        let (principio, medio, final_) = (fuerza(0, 3), fuerza(10, 3), fuerza(45, 3));
        assert!(principio * 3 < medio, "al principio deberia sonar flojo ({principio} contra {medio})");
        assert!(final_ * 3 < medio, "al final deberia apagarse ({final_} contra {medio})");
    }

    #[test]
    fn la_velocidad_y_el_tempo_mandan_en_la_duracion() {
        let normal = Xm::abrir(&xm(&[(0, 0, 49, 1, 0, 0, 0)], 1, 32, false)).unwrap();
        let largo = normal.ficha().muestras.unwrap();
        assert_eq!(largo, 32 * 6 * HZ as u64 * 25 / 10 / 125);
        // La F con parametro por debajo de 32 es la velocidad.
        let rapido = Xm::abrir(&xm(&[(0, 0, 49, 1, 0, 0xF, 3)], 1, 32, false)).unwrap();
        assert_eq!(rapido.ficha().muestras.unwrap(), largo / 2);
        // Y por encima, el tempo.
        let veloz = Xm::abrir(&xm(&[(0, 0, 49, 1, 0, 0xF, 250)], 1, 32, false)).unwrap();
        assert_eq!(veloz.ficha().muestras.unwrap(), largo / 2);
    }

    #[test]
    fn el_patron_puede_tener_las_filas_que_quiera() {
        // El XM no se queda en 64 filas como el MOD.
        let c = Xm::abrir(&xm(&[(0, 0, 49, 1, 0, 0, 0)], 1, 128, false)).unwrap();
        assert_eq!(c.ficha().muestras.unwrap(), 128 * 6 * HZ as u64 * 25 / 10 / 125);
    }

    #[test]
    fn el_volumen_de_la_columna_se_oye() {
        let fuerte = toca(&xm(&[(0, 0, 49, 1, 0x50, 0, 0)], 1, 64, false), 0.2);
        let flojo = toca(&xm(&[(0, 0, 49, 1, 0x20, 0, 0)], 1, 64, false), 0.2);
        let suma = |v: &[i16]| -> i64 { v.chunks_exact(2).map(|p| p[0].unsigned_abs() as i64).sum() };
        assert!(suma(&flojo) * 2 < suma(&fuerte), "0x20 deberia sonar mas flojo que 0x50");
    }

    #[test]
    fn la_ficha_dice_el_formato_y_el_titulo() {
        let c = Xm::abrir(&xm_de_prueba()).unwrap();
        assert_eq!(c.ficha().titulo, "Cancion XM");
        assert!(c.ficha().formato.contains("1.04"), "{}", c.ficha().formato);
        assert!(c.ficha().formato.contains("lineal"), "{}", c.ficha().formato);
        assert_eq!(c.ficha().sistema, "PC");
        assert!(c.ficha().formato.contains("hecho con WTune"), "{}", c.ficha().formato);
    }

    #[test]
    fn lo_que_no_es_xm_no_se_abre() {
        assert!(matches!(Xm::abrir(b"no soy un modulo de nada"), Err(Fallo::Desconocido)));
        let mut d = xm_de_prueba();
        d[68] = 0;
        d[69] = 0;
        assert!(matches!(Xm::abrir(&d), Err(Fallo::Roto(_))));
    }
}
