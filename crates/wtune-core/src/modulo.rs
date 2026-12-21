//! Los modulos de Amiga (`.mod`, de ProTracker y sus parientes): la musica
//! no es un chip sino cuatro canales que tocan muestras grabadas, a la
//! altura y con los efectos que dice una partitura por patrones.
//!
//! El fichero: titulo (20 bytes), 31 instrumentos (nombre, largo, afinacion
//! fina, volumen y bucle, en palabras big-endian), el orden de los patrones,
//! una marca que dice cuantos canales hay (`M.K.`, `6CHN`, `8CHN`, `xxCH`,
//! `FLT4`...), los patrones (64 filas; por canal, 4 bytes con el periodo, el
//! instrumento y el efecto) y las muestras, de 8 bits con signo.
//!
//! El tiempo va por «tics»: cada fila dura `velocidad` tics (6 al empezar) y
//! cada tic, 2,5 / `tempo` segundos (125 al empezar). La altura es un
//! periodo del chip de sonido del Amiga: suena a 3546895 / periodo muestras
//! por segundo. Estan todos los efectos de ProTracker menos los dos que
//! tocan el filtro y el «funk repeat».

use crate::{a_i16, Cancion, Fallo, Ficha, HZ};

const RELOJ_PAULA: f64 = 3_546_894.6;

#[derive(Clone, Default)]
struct Instrumento {
    datos: Vec<i8>,
    afinacion: i8,
    volumen: u8,
    bucle_inicio: usize,
    bucle_largo: usize,
}

#[derive(Clone, Default)]
struct Canal {
    instrumento: usize,
    /// Por donde va en la muestra, y cuanto avanza por muestra de salida.
    pos: f64,
    sonando: bool,
    periodo: f64,
    /// El periodo al que va un portamento de nota.
    destino: f64,
    volumen: i32,
    // Lo que recuerdan los efectos de una fila a otra.
    porta: u8,
    vibrato: (u8, u8),
    vibrato_pos: u8,
    tremolo: (u8, u8),
    tremolo_pos: u8,
    desfase: u8,
    // La fila en curso.
    efecto: u8,
    param: u8,
    nota_fila: u16,
    inst_fila: usize,
    /// Lo que los efectos de este tic anaden al periodo y al volumen.
    periodo_tic: f64,
    volumen_tic: i32,
    bucle_fila: usize,
    bucle_veces: u8,
}

pub struct Modulo {
    instrumentos: Vec<Instrumento>,
    orden: Vec<u8>,
    patrones: Vec<u8>,
    canales_n: usize,
    canales: Vec<Canal>,
    // Por donde va la partitura.
    pos_orden: usize,
    fila: usize,
    tic: u32,
    velocidad: u32,
    tempo: u32,
    /// Muestras que quedan del tic en curso.
    quedan_tic: f64,
    retraso_patron: u32,
    salto: Option<(usize, usize)>,
    visitadas: Vec<bool>,
    acabada: bool,
    limites: (f64, f64),
    ficha: Ficha,
}

/// Cuantos canales dice la marca, o nada si no es de un modulo.
fn canales_de(marca: &[u8]) -> Option<usize> {
    match marca {
        b"M.K." | b"M!K!" | b"FLT4" | b"4CHN" | b"M&K!" => Some(4),
        b"6CHN" => Some(6),
        b"8CHN" | b"FLT8" | b"OCTA" | b"CD81" => Some(8),
        [a, b, b'C', b'H'] if a.is_ascii_digit() && b.is_ascii_digit() => Some(((a - b'0') * 10 + (b - b'0')) as usize).filter(|n| (1..=32).contains(n)),
        [a, b'C', b'H', b'N'] if a.is_ascii_digit() => Some((a - b'0') as usize).filter(|n| *n > 0),
        _ => None,
    }
}

pub fn es_mod(d: &[u8]) -> bool {
    d.len() > 1084 && canales_de(&d[1080..1084]).is_some()
}

/// La onda de los vibratos: un seno de 64 pasos, de -255 a 255.
fn seno(pos: u8) -> f64 {
    (pos as f64 * std::f64::consts::TAU / 64.0).sin() * 255.0
}

impl Modulo {
    pub fn abrir(d: &[u8]) -> Result<Modulo, Fallo> {
        if !es_mod(d) {
            return Err(Fallo::Desconocido);
        }
        let canales_n = canales_de(&d[1080..1084]).unwrap_or(4);
        let be = |i: usize| u16::from_be_bytes([d[i], d[i + 1]]) as usize;
        let largo_cancion = (d[950] as usize).clamp(1, 128);
        let orden = d[952..952 + largo_cancion].to_vec();
        // Los patrones que hay son los que nombra la tabla entera.
        let patrones_n = d[952..1080].iter().map(|p| *p as usize).max().unwrap_or(0) + 1;
        let bytes_patron = 64 * canales_n * 4;
        let fin_patrones = 1084 + patrones_n * bytes_patron;
        if fin_patrones > d.len() {
            return Err(Fallo::Roto(format!("dice que trae {patrones_n} patrones y no caben en el fichero")));
        }
        let mut instrumentos = Vec::new();
        let mut pos = fin_patrones;
        for i in 0..31 {
            let c = 20 + i * 30;
            let largo = be(c + 22) * 2;
            let fin = (pos + largo).min(d.len());
            let datos: Vec<i8> = d[pos.min(d.len())..fin].iter().map(|b| *b as i8).collect();
            pos += largo;
            let afinacion = ((d[c + 24] & 0x0F) as i8) << 4 >> 4;
            let (bi, bl) = (be(c + 26) * 2, be(c + 28) * 2);
            instrumentos.push(Instrumento {
                afinacion,
                volumen: d[c + 25].min(64),
                // Un bucle de una palabra es que no hay bucle.
                bucle_inicio: bi.min(datos.len()),
                bucle_largo: if bl > 2 { bl.min(datos.len().saturating_sub(bi)) } else { 0 },
                datos,
            });
        }
        let titulo: String = d[..20].iter().take_while(|b| **b != 0).map(|b| *b as char).collect();
        let marca: String = d[1080..1084].iter().map(|b| *b as char).collect();
        let mut m = Modulo {
            instrumentos,
            orden,
            patrones: d[1084..fin_patrones].to_vec(),
            canales_n,
            canales: Vec::new(),
            pos_orden: 0,
            fila: 0,
            tic: 0,
            velocidad: 6,
            tempo: 125,
            quedan_tic: 0.0,
            retraso_patron: 0,
            salto: None,
            visitadas: Vec::new(),
            acabada: false,
            // ProTracker no deja salir de sus tres octavas; los de mas
            // canales, si.
            limites: if canales_n == 4 { (113.0, 856.0) } else { (28.0, 3424.0) },
            ficha: Ficha {
                formato: format!("MOD ({marca}, {canales_n} canales)"),
                titulo: titulo.trim().to_string(),
                sistema: "Amiga".into(),
                ..Default::default()
            },
        };
        m.reiniciar();
        // Lo que dura se sabe recorriendo la partitura una vez, sin sonido.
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

    fn celda(&self, canal: usize) -> (u16, usize, u8, u8) {
        let patron = self.orden[self.pos_orden] as usize;
        let i = (patron * 64 + self.fila) * self.canales_n * 4 + canal * 4;
        let b = &self.patrones[i..i + 4];
        (((b[0] as u16 & 0x0F) << 8) | b[1] as u16, ((b[0] & 0xF0) | (b[2] >> 4)) as usize, b[2] & 0x0F, b[3])
    }

    fn afinado(&self, periodo: u16, inst: usize) -> f64 {
        let af = self.instrumentos.get(inst.wrapping_sub(1)).map(|i| i.afinacion).unwrap_or(0);
        // Ocho pasos de afinacion fina por semitono.
        periodo as f64 * 2f64.powf(-(af as f64) / 96.0)
    }

    fn disparar(&mut self, c: usize) {
        let canal = &mut self.canales[c];
        canal.periodo = canal.destino;
        canal.pos = 0.0;
        canal.sonando = canal.instrumento > 0;
        canal.vibrato_pos = 0;
        canal.tremolo_pos = 0;
    }

    /// Lee la fila y hace lo que toca en su primer tic.
    fn fila_nueva(&mut self) {
        for c in 0..self.canales_n {
            let (periodo, inst, efecto, param) = self.celda(c);
            let canal = &mut self.canales[c];
            canal.efecto = efecto;
            canal.param = param;
            canal.nota_fila = periodo;
            canal.inst_fila = inst;
            canal.periodo_tic = 0.0;
            canal.volumen_tic = 0;
            if inst > 0 && inst <= 31 {
                canal.instrumento = inst;
                canal.volumen = self.instrumentos[inst - 1].volumen as i32;
            }
            let retrasada = efecto == 0xE && param >> 4 == 0xD && param & 15 != 0;
            if periodo > 0 {
                let inst_de = self.canales[c].instrumento;
                let afinado = self.afinado(periodo, inst_de);
                self.canales[c].destino = afinado;
                // Con un portamento de nota, la nota no se dispara: se va
                // hacia ella.
                if efecto != 3 && efecto != 5 && !retrasada {
                    self.disparar(c);
                }
            }
            let (x, y) = (param >> 4, param & 15);
            let canal = &mut self.canales[c];
            match efecto {
                0x3 if param != 0 => canal.porta = param,
                0x4 => {
                    if x != 0 {
                        canal.vibrato.0 = x;
                    }
                    if y != 0 {
                        canal.vibrato.1 = y;
                    }
                }
                0x7 => {
                    if x != 0 {
                        canal.tremolo.0 = x;
                    }
                    if y != 0 {
                        canal.tremolo.1 = y;
                    }
                }
                0x9 => {
                    if param != 0 {
                        canal.desfase = param;
                    }
                    if periodo > 0 {
                        canal.pos = canal.desfase as f64 * 256.0;
                    }
                }
                0xB => self.salto = Some((param as usize, 0)),
                0xC => canal.volumen = (param as i32).min(64),
                0xD => {
                    let fila = (x * 10 + y) as usize;
                    let orden = self.salto.map(|s| s.0).unwrap_or(self.pos_orden + 1);
                    self.salto = Some((orden, fila.min(63)));
                }
                0xE => match x {
                    0x1 => canal.periodo -= y as f64,
                    0x2 => canal.periodo += y as f64,
                    0x6 => {
                        if y == 0 {
                            canal.bucle_fila = self.fila;
                        } else if canal.bucle_veces == 0 {
                            canal.bucle_veces = y;
                            self.salto = Some((self.pos_orden, canal.bucle_fila));
                        } else {
                            canal.bucle_veces -= 1;
                            if canal.bucle_veces > 0 {
                                self.salto = Some((self.pos_orden, canal.bucle_fila));
                            }
                        }
                    }
                    0xA => canal.volumen = (canal.volumen + y as i32).min(64),
                    0xB => canal.volumen = (canal.volumen - y as i32).max(0),
                    0xE => self.retraso_patron = y as u32,
                    _ => {}
                },
                0xF => {
                    if param == 0 {
                        // Velocidad cero: la cancion se para ahi.
                        self.acabada = true;
                    } else if param < 32 {
                        self.velocidad = param as u32;
                    } else {
                        self.tempo = param as u32;
                    }
                }
                _ => {}
            }
        }
    }

    /// Los efectos que trabajan en los tics que no son el primero.
    fn efectos_de_tic(&mut self) {
        let (bajo, alto) = self.limites;
        let tic = self.tic;
        for c in 0..self.canales_n {
            let canal = &mut self.canales[c];
            let (x, y) = (canal.param >> 4, canal.param & 15);
            canal.periodo_tic = 0.0;
            canal.volumen_tic = 0;
            let deslizar_volumen = |canal: &mut Canal, x: u8, y: u8| {
                canal.volumen = if x != 0 { (canal.volumen + x as i32).min(64) } else { (canal.volumen - y as i32).max(0) };
            };
            let portamento = |canal: &mut Canal| {
                if canal.destino > 0.0 && canal.periodo > 0.0 {
                    let paso = canal.porta as f64;
                    canal.periodo = if canal.periodo < canal.destino { (canal.periodo + paso).min(canal.destino) } else { (canal.periodo - paso).max(canal.destino) };
                }
            };
            let vibrato = |canal: &mut Canal| {
                canal.periodo_tic = seno(canal.vibrato_pos & 63) * canal.vibrato.1 as f64 / 128.0;
                canal.vibrato_pos = canal.vibrato_pos.wrapping_add(canal.vibrato.0);
            };
            match canal.efecto {
                0x0 if canal.param != 0 => {
                    // Arpegio: la nota, y x e y semitonos por encima.
                    let semitonos = [0, x, y][(tic % 3) as usize];
                    canal.periodo_tic = canal.periodo / 2f64.powf(semitonos as f64 / 12.0) - canal.periodo;
                }
                0x1 => canal.periodo = (canal.periodo - canal.param as f64).max(bajo),
                0x2 => canal.periodo = (canal.periodo + canal.param as f64).min(alto),
                0x3 => portamento(canal),
                0x4 => vibrato(canal),
                0x5 => {
                    portamento(canal);
                    deslizar_volumen(canal, x, y);
                }
                0x6 => {
                    vibrato(canal);
                    deslizar_volumen(canal, x, y);
                }
                0x7 => {
                    canal.volumen_tic = (seno(canal.tremolo_pos & 63) * canal.tremolo.1 as f64 / 64.0) as i32;
                    canal.tremolo_pos = canal.tremolo_pos.wrapping_add(canal.tremolo.0);
                }
                0xA => deslizar_volumen(canal, x, y),
                0xE => match x {
                    0x9 if y != 0 && tic % y as u32 == 0 => canal.pos = 0.0,
                    0xC if tic == y as u32 => canal.volumen = 0,
                    0xD if tic == y as u32 && canal.nota_fila > 0 => self.disparar(c),
                    _ => {}
                },
                _ => {}
            }
        }
    }

    /// Avanza un tic de la partitura y deja en `quedan_tic` lo que dura.
    fn tic_siguiente(&mut self) {
        if self.tic == 0 {
            // Una fila que ya se toco por aqui es que la cancion da la
            // vuelta: se acaba.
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

impl Cancion for Modulo {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let mut hechos = 0;
        // Cada canal va a un lado, como en el Amiga (izquierda, derecha,
        // derecha, izquierda), con un cuarto en el otro para que no canse.
        let escala = 2.0 / self.canales_n as f64 / 128.0 / 64.0;
        while hechos < pares {
            if self.quedan_tic < 1.0 {
                if self.acabada {
                    break;
                }
                self.tic_siguiente();
                if self.acabada && self.tic != 1 {
                    continue;
                }
                if self.acabada {
                    break;
                }
            }
            let (mut izq, mut der) = (0.0, 0.0);
            for (n, canal) in self.canales.iter_mut().enumerate() {
                if !canal.sonando || canal.periodo <= 0.0 {
                    continue;
                }
                let inst = &self.instrumentos[canal.instrumento - 1];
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
                let v = (a + (b - a) * frac) * volumen * escala;
                if matches!(n & 3, 0 | 3) {
                    izq += v;
                } else {
                    der += v;
                }
                let periodo = (canal.periodo + canal.periodo_tic).max(1.0);
                canal.pos += RELOJ_PAULA / periodo / HZ as f64;
            }
            salida[hechos * 2] = a_i16(izq * 0.75 + der * 0.25);
            salida[hechos * 2 + 1] = a_i16(der * 0.75 + izq * 0.25);
            hechos += 1;
            self.quedan_tic -= 1.0;
        }
        hechos
    }

    fn reiniciar(&mut self) {
        self.canales = vec![Canal::default(); self.canales_n];
        self.pos_orden = 0;
        self.fila = 0;
        self.tic = 0;
        self.velocidad = 6;
        self.tempo = 125;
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

    /// Un modulo de un patron: una onda cuadrada de 32 muestras en bucle,
    /// tocada en el canal 0 (izquierda) con periodo 254: 3546895 / 254 / 32
    /// = 436,4 Hz. `celdas` son (fila, canal, periodo, instrumento, efecto,
    /// parametro).
    pub fn modulo(celdas: &[(usize, usize, u16, u8, u8, u8)]) -> Vec<u8> {
        let mut d = b"Cancion de prueba\0\0\0".to_vec();
        let mut inst = vec![0u8; 30];
        inst[..5].copy_from_slice(b"onda\0");
        inst[22..24].copy_from_slice(&16u16.to_be_bytes());
        inst[25] = 64;
        inst[28..30].copy_from_slice(&16u16.to_be_bytes());
        d.extend(inst);
        d.extend(vec![0u8; 30 * 30]);
        d.push(1);
        d.push(127);
        d.extend(vec![0u8; 128]);
        d.extend_from_slice(b"M.K.");
        let mut patron = vec![0u8; 64 * 4 * 4];
        for (fila, canal, periodo, instrumento, efecto, param) in celdas {
            let i = (fila * 4 + canal) * 4;
            patron[i] = (instrumento & 0xF0) | (periodo >> 8) as u8;
            patron[i + 1] = *periodo as u8;
            patron[i + 2] = (instrumento << 4) | efecto;
            patron[i + 3] = *param;
        }
        d.extend(patron);
        d.extend((0..32).map(|i| if i < 16 { 100u8 } else { (-100i8) as u8 }));
        d
    }

    #[test]
    fn nota_duracion_y_lados() {
        let d = modulo(&[(0, 0, 254, 1, 0, 0)]);
        let mut c = crate::abrir(&d).unwrap();
        let f = c.ficha().clone();
        assert_eq!((f.formato.as_str(), f.titulo.as_str()), ("MOD (M.K., 4 canales)", "Cancion de prueba"));
        // 64 filas de 6 tics de 20 ms: 7,68 s.
        assert_eq!(f.muestras, Some(338_688));
        let mut s = vec![0i16; 800_000];
        assert_eq!(c.tocar(&mut s), 338_688);
        let hz = crate::pruebas_comunes::frecuencia(&s[..88200], 0);
        assert!((hz - 436.4).abs() < 2.0, "{hz} Hz");
        // El canal 0 va a la izquierda: por la derecha llega un tercio.
        let (l, r) = (s[100] as i32, s[101] as i32);
        assert!((l - r * 3).abs() < 8, "{l} {r}");
        // A todo volumen: 100/128 de la escala, la mitad por ser cuatro
        // canales, y tres cuartos a su lado.
        let tope = s[..2000].iter().step_by(2).map(|v| (*v as i32).abs()).max().unwrap();
        assert!((tope - 9598).abs() < 40, "{tope}");
        c.reiniciar();
        assert_eq!(c.tocar(&mut s), 338_688);
    }

    #[test]
    fn los_efectos_que_cambian_el_tiempo_y_la_nota() {
        // F03 en la fila 0 (3 tics por fila), D00 en la fila 15 (corta el
        // patron) y, como solo hay un patron en el orden, ahi se acaba:
        // 16 filas x 3 tics x 20 ms = 0,96 s.
        let d = modulo(&[(0, 0, 254, 1, 0xF, 3), (15, 1, 0, 0, 0xD, 0)]);
        let c = crate::abrir(&d).unwrap();
        assert_eq!(c.ficha().muestras, Some(42_336));
        // Volumen a la mitad (C20) y un portamento hacia abajo de una
        // octava en la fila siguiente (2xx sube el periodo): la nota baja.
        let d = modulo(&[(0, 0, 254, 1, 0xC, 32), (1, 0, 0, 0, 0x2, 51)]);
        let mut c = crate::abrir(&d).unwrap();
        let mut s = vec![0i16; 60_000];
        c.tocar(&mut s);
        let tope = s[..2000].iter().step_by(2).map(|v| (*v as i32).abs()).max().unwrap();
        assert!((tope - 4799).abs() < 40, "{tope}");
        // Fila 1: cinco tics sumando 51 al periodo -> 509: 217,8 Hz.
        let hz = crate::pruebas_comunes::frecuencia(&s[2 * 2 * 5292..2 * 5 * 5292], 0);
        assert!((hz - 217.8).abs() < 3.0, "{hz} Hz");
        // Lo que no es un modulo no lo parece.
        assert!(!es_mod(&vec![0u8; 2000]));
    }
}
