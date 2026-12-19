//! Modulos de Scream Tracker 3 (`.s3m`).
//!
//! Es el hermano mayor del `.mod`: mismos patrones por filas y canales, pero
//! con hasta 32 canales, muestras de 8 o 16 bits con su propia frecuencia
//! base (C2SPD en vez de la afinacion del Amiga), columna de volumen, paneo
//! por canal y los efectos por letras de Scream Tracker (A de velocidad, T de
//! tempo, S de los especiales...).
//!
//! Esta hecho siguiendo la documentacion del formato de Scream Tracker 3 y el
//! comportamiento de ST3, que es lo que esperan los modulos de la epoca: el
//! periodo sale de la tabla de ST3 y la frecuencia es 14317056 / periodo.

use crate::{a_i16, Cancion, Fallo, Ficha, HZ};

/// La constante de ST3: frecuencia = ESTE / periodo.
const RELOJ: f64 = 14_317_056.0;

/// Los periodos de las doce notas de la octava 0 en ST3.
const PERIODOS: [u32; 12] = [1712, 1616, 1524, 1440, 1356, 1280, 1208, 1140, 1076, 1016, 960, 907];

#[derive(Clone, Default)]
struct Instrumento {
    datos: Vec<i16>,
    volumen: u8,
    c2spd: u32,
    bucle_inicio: usize,
    bucle_largo: usize,
    nombre: String,
}

#[derive(Clone, Default)]
struct Canal {
    instrumento: usize,
    pos: f64,
    sonando: bool,
    periodo: f64,
    destino: f64,
    nota: u8,
    volumen: i32,
    pan: f64,
    // Lo que recuerda cada efecto de una fila a otra (en S3M la memoria es
    // una por letra, como en ST3).
    m_porta: u8,
    m_volumen: u8,
    m_toneporta: u8,
    m_vibrato: (u8, u8),
    m_tremolo: (u8, u8),
    m_arpegio: u8,
    m_desfase: u8,
    m_retrig: u8,
    m_tremor: u8,
    vibrato_pos: u8,
    vibrato_onda: u8,
    tremolo_pos: u8,
    tremolo_onda: u8,
    tremor_cuenta: u8,
    // La fila en curso.
    efecto: u8,
    param: u8,
    nota_fila: u8,
    inst_fila: usize,
    periodo_tic: f64,
    volumen_tic: i32,
    bucle_fila: usize,
    bucle_veces: u8,
}

pub struct S3m {
    instrumentos: Vec<Instrumento>,
    orden: Vec<u8>,
    /// Los patrones ya desempaquetados: 64 filas x canales x (nota, inst, vol, efecto, param).
    patrones: Vec<Vec<[u8; 5]>>,
    canales_n: usize,
    paneo: Vec<f64>,
    activos: Vec<bool>,
    canales: Vec<Canal>,
    pos_orden: usize,
    fila: usize,
    tic: u32,
    velocidad: u32,
    tempo: u32,
    volumen_global: i32,
    volumen_inicial: i32,
    velocidad_inicial: u32,
    tempo_inicial: u32,
    limites_amiga: bool,
    quedan_tic: f64,
    retraso_patron: u32,
    salto: Option<(usize, usize)>,
    visitadas: Vec<bool>,
    acabada: bool,
    ficha: Ficha,
}

/// Si los bytes son de un modulo de Scream Tracker 3.
pub fn es_s3m(d: &[u8]) -> bool {
    d.len() > 0x60 && &d[0x2C..0x30] == b"SCRM" && d[0x1D] == 16
}

/// La onda de los vibratos y los tremolos, de -255 a 255.
fn onda(tipo: u8, pos: u8) -> f64 {
    let p = pos & 63;
    match tipo & 3 {
        // Seno.
        0 => (p as f64 * std::f64::consts::TAU / 64.0).sin() * 255.0,
        // Diente de sierra bajando.
        1 => 255.0 - p as f64 * 8.0,
        // Cuadrada.
        2 => {
            if p < 32 {
                255.0
            } else {
                -255.0
            }
        }
        // Al azar: en ST3 es la cuadrada con el paso cambiado, y para lo que
        // se oye vale la misma.
        _ => {
            if p < 32 {
                255.0
            } else {
                -255.0
            }
        }
    }
}

fn texto(d: &[u8]) -> String {
    String::from_utf8_lossy(d)
        .trim_end_matches(['\0', ' '])
        .trim_end()
        .to_string()
}

impl S3m {
    pub fn abrir(d: &[u8]) -> Result<S3m, Fallo> {
        if !es_s3m(d) {
            return Err(Fallo::Desconocido);
        }
        let w = |i: usize| -> usize {
            if i + 1 < d.len() {
                u16::from_le_bytes([d[i], d[i + 1]]) as usize
            } else {
                0
            }
        };
        let ordenes = w(0x20);
        let instrumentos_n = w(0x22);
        let patrones_n = w(0x24);
        let banderas = w(0x26);
        let ffv = w(0x2A);
        let volumen_global = d[0x30] as i32;
        let velocidad = d[0x31] as u32;
        let tempo = d[0x32] as u32;
        let paneo_propio = d[0x35] == 252;
        if ordenes == 0 || patrones_n == 0 || instrumentos_n == 0 {
            return Err(Fallo::Roto(format!(
                "dice que tiene {ordenes} posiciones, {patrones_n} patrones y {instrumentos_n} instrumentos"
            )));
        }
        let base = 0x60;
        if base + ordenes + instrumentos_n * 2 + patrones_n * 2 > d.len() {
            return Err(Fallo::Roto(format!(
                "las tablas de {patrones_n} patrones y {instrumentos_n} instrumentos no caben en {} bytes",
                d.len()
            )));
        }
        // Las posiciones que no son patron (254 separador, 255 fin) se quitan.
        let orden: Vec<u8> = d[base..base + ordenes].iter().copied().filter(|p| (*p as usize) < patrones_n).collect();
        if orden.is_empty() {
            return Err(Fallo::Roto("la lista de posiciones no lleva ningun patron".into()));
        }
        let pi = base + ordenes;
        let pp = pi + instrumentos_n * 2;

        // --- cuantos canales hay y como estan colocados
        let mut activos = vec![false; 32];
        let mut paneo = vec![0.5f64; 32];
        let mut canales_n = 0;
        for c in 0..32 {
            let v = d[0x40 + c];
            if v < 16 {
                activos[c] = v < 16;
                canales_n = c + 1;
                // 0-7 es la izquierda y 8-15 la derecha en la cabecera de ST3.
                paneo[c] = if v < 8 { 0.25 } else { 0.75 };
            }
        }
        if canales_n == 0 {
            return Err(Fallo::Roto("no tiene ningun canal de muestras encendido".into()));
        }
        if paneo_propio {
            let donde = pp + patrones_n * 2;
            for c in 0..canales_n.min(32) {
                if let Some(v) = d.get(donde + c) {
                    if v & 0x20 != 0 {
                        paneo[c] = (v & 15) as f64 / 15.0;
                    }
                }
            }
        }

        // --- los instrumentos
        let mut instrumentos = Vec::with_capacity(instrumentos_n);
        for i in 0..instrumentos_n {
            let p = w(pi + i * 2) * 16;
            let mut inst = Instrumento { c2spd: 8363, ..Default::default() };
            if p + 0x50 <= d.len() && d[p] == 1 {
                let u32le = |i: usize| u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
                let donde = ((d[p + 0x0D] as usize) << 16 | (d[p + 0x0F] as usize) << 8 | d[p + 0x0E] as usize) * 16;
                let largo = u32le(p + 0x10);
                let bucle_a = u32le(p + 0x14);
                let bucle_b = u32le(p + 0x18);
                let banderas_i = d[p + 0x1F];
                inst.volumen = d[p + 0x1C].min(64);
                inst.c2spd = u32le(p + 0x20).max(1) as u32;
                inst.nombre = texto(&d[p + 0x30..p + 0x4C]);
                let de_16 = banderas_i & 4 != 0;
                let estereo = banderas_i & 2 != 0;
                let bytes = largo * if de_16 { 2 } else { 1 };
                if donde > 0 && largo > 0 && donde + bytes <= d.len() {
                    inst.datos = Vec::with_capacity(largo);
                    for n in 0..largo {
                        let v = if de_16 {
                            let b = &d[donde + n * 2..donde + n * 2 + 2];
                            let x = u16::from_le_bytes([b[0], b[1]]);
                            // La version 1 del formato guarda las muestras
                            // con signo; de la 2 en adelante, sin el.
                            if ffv == 1 {
                                x as i16
                            } else {
                                (x as i32 - 0x8000) as i16
                            }
                        } else {
                            let x = d[donde + n];
                            if ffv == 1 {
                                (x as i8 as i16) << 8
                            } else {
                                ((x as i16 - 128) << 8) as i16
                            }
                        };
                        inst.datos.push(v);
                    }
                    if estereo {
                        // El segundo canal va detras; lo mezclamos con el primero.
                        let segundo = donde + bytes;
                        if segundo + bytes <= d.len() {
                            for n in 0..largo {
                                let v = if de_16 {
                                    let b = &d[segundo + n * 2..segundo + n * 2 + 2];
                                    let x = u16::from_le_bytes([b[0], b[1]]);
                                    if ffv == 1 { x as i16 } else { (x as i32 - 0x8000) as i16 }
                                } else {
                                    let x = d[segundo + n];
                                    if ffv == 1 { (x as i8 as i16) << 8 } else { ((x as i16 - 128) << 8) as i16 }
                                };
                                inst.datos[n] = ((inst.datos[n] as i32 + v as i32) / 2) as i16;
                            }
                        }
                    }
                    if banderas_i & 1 != 0 && bucle_b > bucle_a && bucle_a < inst.datos.len() {
                        inst.bucle_inicio = bucle_a;
                        inst.bucle_largo = bucle_b.min(inst.datos.len()) - bucle_a;
                    }
                }
            }
            instrumentos.push(inst);
        }

        // --- los patrones, que vienen empaquetados por filas
        let mut patrones = Vec::with_capacity(patrones_n);
        for i in 0..patrones_n {
            let p = w(pp + i * 2) * 16;
            let mut celdas = vec![[0xFFu8, 0, 0xFF, 0, 0]; 64 * canales_n];
            if p + 2 <= d.len() {
                let largo = w(p);
                let cuerpo = &d[(p + 2).min(d.len())..(p + 2 + largo).min(d.len())];
                let mut j = 0usize;
                let mut fila = 0usize;
                while fila < 64 && j < cuerpo.len() {
                    let b = cuerpo[j];
                    j += 1;
                    if b == 0 {
                        fila += 1;
                        continue;
                    }
                    let c = (b & 31) as usize;
                    let mut celda = [0xFFu8, 0, 0xFF, 0, 0];
                    if b & 32 != 0 {
                        if j + 1 >= cuerpo.len() {
                            break;
                        }
                        celda[0] = cuerpo[j];
                        celda[1] = cuerpo[j + 1];
                        j += 2;
                    }
                    if b & 64 != 0 {
                        if j >= cuerpo.len() {
                            break;
                        }
                        celda[2] = cuerpo[j];
                        j += 1;
                    }
                    if b & 128 != 0 {
                        if j + 1 >= cuerpo.len() {
                            break;
                        }
                        celda[3] = cuerpo[j];
                        celda[4] = cuerpo[j + 1];
                        j += 2;
                    }
                    if c < canales_n {
                        celdas[fila * canales_n + c] = celda;
                    }
                }
            }
            patrones.push(celdas);
        }

        let titulo = texto(&d[0..28]);
        let mut m = S3m {
            instrumentos,
            orden,
            patrones,
            canales_n,
            paneo,
            activos,
            canales: Vec::new(),
            pos_orden: 0,
            fila: 0,
            tic: 0,
            velocidad: velocidad.clamp(1, 255),
            tempo: tempo.max(32),
            volumen_global: volumen_global.min(64),
            volumen_inicial: volumen_global.min(64),
            velocidad_inicial: velocidad.clamp(1, 255),
            tempo_inicial: tempo.max(32),
            limites_amiga: banderas & 0x10 != 0,
            quedan_tic: 0.0,
            retraso_patron: 0,
            salto: None,
            visitadas: Vec::new(),
            acabada: false,
            ficha: Ficha {
                formato: format!("S3M (Scream Tracker 3, {canales_n} canales)"),
                titulo,
                sistema: "PC".into(),
                ..Default::default()
            },
        };
        m.reiniciar();
        // Lo que dura sale de recorrer la partitura una vez sin sonido.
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

    /// El periodo de una nota con la frecuencia base de su instrumento.
    fn periodo_de(&self, nota: u8, inst: usize) -> f64 {
        let c2spd = self.instrumentos.get(inst.wrapping_sub(1)).map(|i| i.c2spd).unwrap_or(8363).max(1);
        let (octava, n) = ((nota >> 4) as u32, (nota & 15) as usize);
        if n > 11 {
            return 0.0;
        }
        8363.0 * 16.0 * (PERIODOS[n] >> octava.min(15)) as f64 / c2spd as f64
    }

    fn disparar(&mut self, c: usize) {
        let canal = &mut self.canales[c];
        canal.periodo = canal.destino;
        canal.pos = 0.0;
        canal.sonando = canal.instrumento > 0 && canal.periodo > 0.0;
        canal.vibrato_pos = 0;
        canal.tremolo_pos = 0;
        canal.tremor_cuenta = 0;
    }

    /// Lee la fila y hace lo que toca en su primer tic.
    fn fila_nueva(&mut self) {
        let patron = self.orden[self.pos_orden] as usize;
        for c in 0..self.canales_n {
            let celda = self.patrones[patron]
                .get(self.fila * self.canales_n + c)
                .copied()
                .unwrap_or([0xFF, 0, 0xFF, 0, 0]);
            let (nota, inst, vol, efecto, param) = (celda[0], celda[1] as usize, celda[2], celda[3], celda[4]);
            let (x, y) = (param >> 4, param & 15);
            {
                let canal = &mut self.canales[c];
                canal.efecto = efecto;
                canal.param = param;
                canal.nota_fila = nota;
                canal.inst_fila = inst;
                canal.periodo_tic = 0.0;
                canal.volumen_tic = 0;
                if inst > 0 {
                    canal.instrumento = inst;
                }
            }
            if inst > 0 {
                if let Some(i) = self.instrumentos.get(inst - 1) {
                    let v = i.volumen as i32;
                    self.canales[c].volumen = v;
                }
            }
            if vol != 0xFF {
                self.canales[c].volumen = (vol as i32).min(64);
            }
            if nota == 0xFE {
                // Nota cortada: calla y se queda donde esta.
                self.canales[c].sonando = false;
            } else if nota != 0xFF && nota & 15 <= 11 {
                let instrumento = self.canales[c].instrumento;
                let p = self.periodo_de(nota, instrumento);
                {
                    let canal = &mut self.canales[c];
                    canal.nota = nota;
                    canal.destino = p;
                }
                // El portamento de nota (G y L) no vuelve a empezar la
                // muestra, y SDy la retrasa unos tics.
                let porta = efecto == 7 || efecto == 12;
                let retrasada = efecto == 19 && x == 0xD && y != 0;
                if !porta && !retrasada {
                    self.disparar(c);
                }
            }

            // --- los efectos que son de toda la cancion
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
                3 => {
                    let fila = (x * 10 + y) as usize;
                    self.salto = Some((self.pos_orden + 1, fila.min(63)));
                }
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
                20 if param >= 0x20 => self.tempo = param as u32,
                22 if param <= 64 => self.volumen_global = param as i32,
                _ => {}
            }

            // --- y los que son solo de este canal
            let canal = &mut self.canales[c];
            match efecto {
                4 | 11 | 12 => {
                    // D, K y L: el deslizamiento de volumen, con su memoria.
                    if param != 0 {
                        canal.m_volumen = param;
                    }
                    let (a, b) = (canal.m_volumen >> 4, canal.m_volumen & 15);
                    // DxF sube fino y DFy baja fino: eso se hace ya en el tic 0.
                    if b == 15 && a > 0 {
                        canal.volumen = (canal.volumen + a as i32).min(64);
                    } else if a == 15 && b > 0 {
                        canal.volumen = (canal.volumen - b as i32).max(0);
                    }
                }
                5 | 6 => {
                    if param != 0 {
                        canal.m_porta = param;
                    }
                    let (a, b) = (canal.m_porta >> 4, canal.m_porta & 15);
                    // EFy es fino y EEy extrafino; los dos van en el tic 0.
                    let signo = if efecto == 5 { 1.0 } else { -1.0 };
                    if a == 15 {
                        canal.periodo = (canal.periodo + signo * b as f64 * 4.0).max(1.0);
                    } else if a == 14 {
                        canal.periodo = (canal.periodo + signo * b as f64).max(1.0);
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
                15 => {
                    // O: empezar la muestra mas adelante.
                    if param != 0 {
                        canal.m_desfase = param;
                    }
                    if nota != 0xFF && nota != 0xFE {
                        canal.pos = canal.m_desfase as f64 * 256.0;
                    }
                }
                17 if param != 0 => canal.m_retrig = param,
                18 => {
                    if x != 0 {
                        canal.m_tremolo.0 = x;
                    }
                    if y != 0 {
                        canal.m_tremolo.1 = y;
                    }
                }
                19 => match x {
                    // S3y y S4y: la onda del vibrato y la del tremolo.
                    3 => canal.vibrato_onda = y,
                    4 => canal.tremolo_onda = y,
                    8 => canal.pan = y as f64 / 15.0,
                    _ => {}
                },
                24 => canal.pan = (param.min(0x80) as f64 / 128.0).min(1.0),
                _ => {}
            }
        }
    }

    /// Los efectos que trabajan en los tics que no son el primero.
    fn efectos_de_tic(&mut self) {
        let tic = self.tic;
        for c in 0..self.canales_n {
            let canal = &mut self.canales[c];
            canal.periodo_tic = 0.0;
            canal.volumen_tic = 0;
            let param = canal.param;
            let (x, y) = (param >> 4, param & 15);
            match canal.efecto {
                4 | 11 | 12 => {
                    // D, K y L llevan deslizamiento de volumen.
                    let p = canal.m_volumen;
                    let (a, b) = (p >> 4, p & 15);
                    if b == 15 && a > 0 {
                    } else if a == 15 && b > 0 {
                    } else if a > 0 {
                        canal.volumen = (canal.volumen + a as i32).min(64);
                    } else {
                        canal.volumen = (canal.volumen - b as i32).max(0);
                    }
                }
                _ => {}
            }
            let canal = &mut self.canales[c];
            match canal.efecto {
                5 | 6 => {
                    let p = canal.m_porta;
                    if p >> 4 < 14 {
                        let signo = if canal.efecto == 5 { 1.0 } else { -1.0 };
                        canal.periodo = (canal.periodo + signo * p as f64 * 4.0).max(1.0);
                    }
                }
                9 => {
                    // I: tremor, suena y calla.
                    let (encendido, apagado) = ((canal.m_tremor >> 4) + 1, (canal.m_tremor & 15) + 1);
                    canal.tremor_cuenta = canal.tremor_cuenta.wrapping_add(1);
                    if canal.tremor_cuenta % (encendido + apagado) >= encendido {
                        canal.volumen_tic = -canal.volumen;
                    }
                }
                10 => {
                    // J: arpegio.
                    let salto = match tic % 3 {
                        0 => 0,
                        1 => canal.m_arpegio >> 4,
                        _ => canal.m_arpegio & 15,
                    };
                    if salto > 0 && canal.periodo > 0.0 {
                        let nuevo = canal.periodo * 2f64.powf(-(salto as f64) / 12.0);
                        canal.periodo_tic = nuevo - canal.periodo;
                    }
                }
                17 => {
                    // Q: volver a disparar, con cambio de volumen.
                    let cada = (canal.m_retrig & 15).max(1) as u32;
                    if tic % cada == 0 {
                        let modo = canal.m_retrig >> 4;
                        let v = canal.volumen;
                        canal.volumen = match modo {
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
                19 => match x {
                    0xC if tic == y as u32 => canal.volumen = 0,
                    0xD if tic == y as u32 => self.disparar(c),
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
            // Los que tocan el periodo o el volumen de cada tic.
            let canal = &mut self.canales[c];
            match canal.efecto {
                7 | 12 => {
                    // G y L: portamento de nota.
                    let paso = canal.m_toneporta as f64 * 4.0;
                    if canal.destino > 0.0 {
                        if canal.periodo < canal.destino {
                            canal.periodo = (canal.periodo + paso).min(canal.destino);
                        } else {
                            canal.periodo = (canal.periodo - paso).max(canal.destino);
                        }
                    }
                }
                8 | 11 | 21 => {
                    // H, K y U: vibrato (la U, con pasos de un cuarto).
                    let fino = if canal.efecto == 21 { 4.0 } else { 1.0 };
                    canal.periodo_tic = onda(canal.vibrato_onda, canal.vibrato_pos) * canal.m_vibrato.1 as f64 / 64.0 / fino;
                    canal.vibrato_pos = canal.vibrato_pos.wrapping_add(canal.m_vibrato.0 * 4);
                }
                18 => {
                    // R: tremolo.
                    canal.volumen_tic = (onda(canal.tremolo_onda, canal.tremolo_pos) * canal.m_tremolo.1 as f64 / 64.0 / 4.0) as i32;
                    canal.tremolo_pos = canal.tremolo_pos.wrapping_add(canal.m_tremolo.0 * 4);
                }
                _ => {}
            }
        }
    }

    /// Avanza un tic de la partitura y deja en `quedan_tic` lo que dura.
    fn tic_siguiente(&mut self) {
        if self.tic == 0 {
            let marca = self.pos_orden * 64 + self.fila;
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
        self.quedan_tic += HZ as f64 * 2.5 / self.tempo.max(32) as f64;
        self.tic += 1;
        if self.tic >= self.velocidad * (1 + self.retraso_patron) {
            self.tic = 0;
            self.retraso_patron = 0;
            match self.salto.take() {
                Some((orden, fila)) => {
                    self.pos_orden = orden;
                    self.fila = fila;
                }
                None => {
                    self.fila += 1;
                    if self.fila >= 64 {
                        self.fila = 0;
                        self.pos_orden += 1;
                    }
                }
            }
            if self.pos_orden >= self.orden.len() {
                self.acabada = true;
                self.pos_orden = 0;
            }
        }
    }
}

impl Cancion for S3m {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let mut hechos = 0;
        let escala = 1.2 / (self.canales_n as f64).sqrt() / 32768.0 / 64.0 / 64.0;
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
            for (n, canal) in self.canales.iter_mut().enumerate() {
                if !canal.sonando || canal.periodo <= 0.0 || !self.activos[n] || canal.instrumento == 0 {
                    continue;
                }
                let Some(inst) = self.instrumentos.get(canal.instrumento - 1) else {
                    continue;
                };
                if inst.datos.is_empty() {
                    canal.sonando = false;
                    continue;
                }
                let fin = if inst.bucle_largo > 0 { inst.bucle_inicio + inst.bucle_largo } else { inst.datos.len() };
                if canal.pos >= fin as f64 {
                    if inst.bucle_largo > 0 {
                        canal.pos = inst.bucle_inicio as f64 + (canal.pos - fin as f64) % inst.bucle_largo as f64;
                    } else {
                        canal.sonando = false;
                        continue;
                    }
                }
                let i = canal.pos as usize;
                let a = inst.datos[i] as f64;
                let b = inst.datos.get(i + 1).copied().map(|v| v as f64).unwrap_or(a);
                let frac = canal.pos - i as f64;
                let volumen = (canal.volumen + canal.volumen_tic).clamp(0, 64) as f64;
                let v = (a + (b - a) * frac) * volumen * global * escala;
                izq += v * (1.0 - canal.pan);
                der += v * canal.pan;
                let mut periodo = canal.periodo + canal.periodo_tic;
                if self.limites_amiga {
                    periodo = periodo.clamp(57.0, 3424.0);
                }
                canal.pos += RELOJ / periodo.max(1.0) / HZ as f64;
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
            .map(|c| Canal { pan: self.paneo[c], ..Default::default() })
            .collect();
        self.pos_orden = 0;
        self.fila = 0;
        self.tic = 0;
        self.velocidad = self.velocidad_inicial;
        self.tempo = self.tempo_inicial;
        self.volumen_global = self.volumen_inicial;
        self.quedan_tic = 0.0;
        self.retraso_patron = 0;
        self.salto = None;
        self.visitadas = vec![false; self.orden.len() * 64];
        self.acabada = false;
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Un S3M de un patron con un instrumento que es una onda cuadrada de 32
    /// muestras en bucle: a C-4 con C2SPD 8363 suena a 8363/32 = 261 Hz.
    /// `celdas` son (fila, canal, nota, instrumento, volumen, efecto, param),
    /// con la nota en el formato del S3M (octava en el nibble de arriba).
    pub fn s3m(celdas: &[(usize, usize, u8, u8, u8, u8, u8)], canales: usize) -> Vec<u8> {
        let onda: Vec<u8> = (0..32).map(|i| if i < 16 { 0xC0 } else { 0x40 }).collect();
        // Cabecera de 0x60 + 1 posicion + 1 instrumento + 1 patron.
        let mut d = vec![0u8; 0x60];
        d[..16].copy_from_slice(b"Cancion S3M\0\0\0\0\0");
        d[0x1C] = 0x1A;
        d[0x1D] = 16;
        d[0x20..0x22].copy_from_slice(&2u16.to_le_bytes()); // posiciones
        d[0x22..0x24].copy_from_slice(&1u16.to_le_bytes()); // instrumentos
        d[0x24..0x26].copy_from_slice(&1u16.to_le_bytes()); // patrones
        d[0x28..0x2A].copy_from_slice(&0x1320u16.to_le_bytes()); // hecho con ST3.20
        d[0x2A..0x2C].copy_from_slice(&2u16.to_le_bytes()); // muestras sin signo
        d[0x2C..0x30].copy_from_slice(b"SCRM");
        d[0x30] = 64; // volumen general
        d[0x31] = 6; // velocidad
        d[0x32] = 125; // tempo
        d[0x33] = 48;
        for c in 0..32 {
            // Los canales que se piden, alternando lados como hace ST3.
            d[0x40 + c] = if c < canales { (c % 2 * 8) as u8 } else { 255 };
        }
        // Las posiciones: el patron 0 y el fin.
        d.extend_from_slice(&[0, 255]);
        let donde_inst = d.len();
        d.extend_from_slice(&[0, 0]); // hueco para el puntero del instrumento
        let donde_pat = d.len();
        d.extend_from_slice(&[0, 0]); // y para el del patron
        while d.len() % 16 != 0 {
            d.push(0);
        }

        // El instrumento.
        let p_inst = d.len() / 16;
        let mut inst = vec![0u8; 0x50];
        inst[0] = 1;
        inst[1..6].copy_from_slice(b"onda\0");
        inst[0x10..0x14].copy_from_slice(&(onda.len() as u32).to_le_bytes());
        inst[0x14..0x18].copy_from_slice(&0u32.to_le_bytes());
        inst[0x18..0x1C].copy_from_slice(&(onda.len() as u32).to_le_bytes());
        inst[0x1C] = 64;
        inst[0x1F] = 1; // en bucle
        inst[0x20..0x24].copy_from_slice(&8363u32.to_le_bytes());
        inst[0x30..0x34].copy_from_slice(b"onda");
        inst[0x4C..0x50].copy_from_slice(b"SCRS");
        d.extend_from_slice(&inst);
        while d.len() % 16 != 0 {
            d.push(0);
        }

        // El patron, empaquetado por filas.
        let p_pat = d.len() / 16;
        let mut cuerpo = Vec::new();
        for fila in 0..64 {
            for (f, c, nota, i, vol, efecto, param) in celdas.iter().copied() {
                if f != fila {
                    continue;
                }
                let mut banderas = c as u8 & 31;
                if nota != 0xFF {
                    banderas |= 32;
                }
                if vol != 0xFF {
                    banderas |= 64;
                }
                if efecto != 0 {
                    banderas |= 128;
                }
                cuerpo.push(banderas);
                if nota != 0xFF {
                    cuerpo.extend_from_slice(&[nota, i]);
                }
                if vol != 0xFF {
                    cuerpo.push(vol);
                }
                if efecto != 0 {
                    cuerpo.extend_from_slice(&[efecto, param]);
                }
            }
            cuerpo.push(0);
        }
        d.extend_from_slice(&(cuerpo.len() as u16 + 2).to_le_bytes());
        d.extend_from_slice(&cuerpo);
        while d.len() % 16 != 0 {
            d.push(0);
        }

        // Y las muestras, al final.
        let p_onda = d.len() / 16;
        d.extend_from_slice(&onda);
        d[donde_inst..donde_inst + 2].copy_from_slice(&(p_inst as u16).to_le_bytes());
        d[donde_pat..donde_pat + 2].copy_from_slice(&(p_pat as u16).to_le_bytes());
        let pi = p_inst * 16;
        d[pi + 0x0D] = (p_onda >> 16) as u8;
        d[pi + 0x0E] = (p_onda & 0xFF) as u8;
        d[pi + 0x0F] = ((p_onda >> 8) & 0xFF) as u8;
        d
    }

    /// Un S3M de prueba con notas, volumen y un par de efectos.
    pub fn s3m_de_prueba() -> Vec<u8> {
        s3m(
            &[
                (0, 0, 0x40, 1, 0xFF, 0, 0),
                (8, 1, 0x4C, 1, 32, 0, 0),
                (16, 0, 0x50, 1, 0xFF, 8, 0x42),
                (32, 0, 0xFE, 0, 0xFF, 0, 0),
                (48, 1, 0x40, 1, 64, 4, 0x08),
            ],
            4,
        )
    }

    fn toca(d: &[u8], segundos: f64) -> Vec<i16> {
        let mut c = S3m::abrir(d).unwrap();
        let mut salida = vec![0i16; (HZ as f64 * segundos) as usize * 2];
        let hechos = c.tocar(&mut salida);
        salida.truncate(hechos * 2);
        salida
    }

    #[test]
    fn una_nota_suena_a_su_frecuencia() {
        // C-4 (octava 4, nota 0) con C2SPD 8363 y una onda de 32 muestras.
        let d = s3m(&[(0, 0, 0x40, 1, 64, 0, 0)], 1);
        let v = toca(&d, 0.5);
        let f = crate::pruebas_comunes::frecuencia(&v[..HZ as usize], 0);
        assert!((f - 261.3).abs() < 6.0, "C-4 deberia sonar a 261 Hz y suena a {f}");
        // Una octava mas arriba, el doble.
        let d = s3m(&[(0, 0, 0x50, 1, 64, 0, 0)], 1);
        let v = toca(&d, 0.5);
        let f = crate::pruebas_comunes::frecuencia(&v[..HZ as usize], 0);
        assert!((f - 522.7).abs() < 12.0, "C-5 deberia sonar a 523 Hz y suena a {f}");
    }

    #[test]
    fn el_volumen_y_el_paneo_llegan_a_la_salida() {
        // El canal 0 va a la izquierda y el 1 a la derecha (asi lo pone el
        // generador), y la columna de volumen baja lo que suena.
        let d = s3m(&[(0, 0, 0x40, 1, 64, 0, 0)], 2);
        let v = toca(&d, 0.2);
        let izq: i64 = v.chunks_exact(2).map(|p| p[0].unsigned_abs() as i64).sum();
        let der: i64 = v.chunks_exact(2).map(|p| p[1].unsigned_abs() as i64).sum();
        assert!(izq > der * 2, "el canal 0 deberia ir a la izquierda ({izq} contra {der})");
        let flojo = s3m(&[(0, 0, 0x40, 1, 16, 0, 0)], 2);
        let v2 = toca(&flojo, 0.2);
        let izq2: i64 = v2.chunks_exact(2).map(|p| p[0].unsigned_abs() as i64).sum();
        assert!(izq2 * 2 < izq, "con volumen 16 deberia sonar mucho mas flojo ({izq2} contra {izq})");
    }

    #[test]
    fn la_velocidad_y_el_tempo_cambian_lo_que_dura() {
        // Con velocidad 6 y tempo 125, una fila dura 6 * 2,5 * 44100 / 125
        // muestras: 64 filas son 6,4 segundos... pero la cancion se acaba
        // cuando vuelve a pasar por una fila que ya toco.
        let normal = S3m::abrir(&s3m(&[(0, 0, 0x40, 1, 64, 0, 0)], 1)).unwrap();
        let largo = normal.ficha().muestras.unwrap();
        assert_eq!(largo, 64 * 6 * HZ as u64 * 25 / 10 / 125);
        // La A (velocidad) a 3 lo deja en la mitad.
        let rapido = S3m::abrir(&s3m(&[(0, 0, 0x40, 1, 64, 1, 3)], 1)).unwrap();
        assert_eq!(rapido.ficha().muestras.unwrap(), largo / 2);
        // Y la T (tempo) al doble, tambien.
        let veloz = S3m::abrir(&s3m(&[(0, 0, 0x40, 1, 64, 20, 250)], 1)).unwrap();
        assert_eq!(veloz.ficha().muestras.unwrap(), largo / 2);
    }

    #[test]
    fn el_salto_de_patron_acaba_la_cancion() {
        // C00 (romper patron) en la fila 4 manda a la posicion siguiente, que
        // es el fin de la lista: la cancion dura cinco filas.
        let c = S3m::abrir(&s3m(&[(0, 0, 0x40, 1, 64, 0, 0), (4, 0, 0xFF, 0, 0xFF, 3, 0)], 1)).unwrap();
        assert_eq!(c.ficha().muestras.unwrap(), 5 * 6 * HZ as u64 * 25 / 10 / 125);
    }

    #[test]
    fn la_ficha_dice_el_formato_el_titulo_y_los_canales() {
        let c = S3m::abrir(&s3m_de_prueba()).unwrap();
        assert_eq!(c.ficha().titulo, "Cancion S3M");
        assert!(c.ficha().formato.contains("4 canales"), "{}", c.ficha().formato);
        assert_eq!(c.ficha().sistema, "PC");
    }

    #[test]
    fn lo_que_no_es_s3m_no_se_abre() {
        assert!(matches!(S3m::abrir(b"no soy un modulo"), Err(Fallo::Desconocido)));
        let mut d = s3m_de_prueba();
        d[0x20] = 0;
        d[0x21] = 0;
        assert!(matches!(S3m::abrir(&d), Err(Fallo::Roto(_))));
    }
}
