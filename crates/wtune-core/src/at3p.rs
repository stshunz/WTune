// Portions adapted from FFmpeg, copyright 2010-2013 Maxim Poliakovski.
// LGPL-2.1-or-later. See LICENSES/LGPL-2.1.
//! El ATRAC3plus de Sony: el sonido comprimido de la musica grabada de la
//! PSP (los `.at3`). Cada trama da 2048 muestras por canal. El sonido va
//! partido en 16 bandas; de cada banda se guarda su espectro (128 lineas,
//! cuantizadas y con codigos de Huffman), unas curvas de ganancia, y aparte
//! unos «tonos» (senos sueltos) y un nivel de ruido de relleno.
//!
//! Para oirlo: se leen los parametros de la trama, se deshace la
//! cuantizacion, se pasa cada banda al tiempo con una transformada (IMDCT)
//! solapada con la trama anterior, se le aplica su curva de ganancia, se le
//! suman los tonos y se juntan las 16 bandas con un banco de filtros.
//!
//! Esta escrito siguiendo paso a paso el descodificador de FFmpeg
//! (`libavcodec/atrac3plus.c`, `atrac3plusdsp.c`, `atrac3plusdec.c` y
//! `atrac.c`, de Maxim Poliakovski, LGPL 2.1 o posterior); las tablas
//! (`at3p_tablas.rs`) estan sacadas de ahi. Las transformadas se hacen por
//! la definicion (una tabla de cosenos), que para tramas tan cortas sobra.

use crate::at3p_tablas::*;
use std::sync::OnceLock;

const BANDAS: usize = 16;
const POR_BANDA: usize = 128;
/// Muestras por canal que da cada trama.
pub const POR_TRAMA: usize = BANDAS * POR_BANDA;
/// El nivel que dice «sin relleno de ruido».
const SIN_RUIDO: u8 = 15;

/// Algo de la trama no cuadra: se da por perdida.
#[derive(Debug)]
pub struct Rota(pub &'static str);

// ---------------------------------------------------------------------
// Bits y codigos de Huffman
// ---------------------------------------------------------------------

/// Lector de bits, del mas alto al mas bajo. Pasado el final da ceros.
struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
}

impl<'a> Bits<'a> {
    fn mira(&self, n: u32) -> u32 {
        let b = self.pos >> 3;
        let mut v = 0u32;
        for k in 0..4 {
            v = (v << 8) | *self.d.get(b + k).unwrap_or(&0) as u32;
        }
        (v << (self.pos & 7)) >> (32 - n)
    }

    /// `n` bits (hasta 16); con `n` cero no lee nada.
    fn lee(&mut self, n: u32) -> i32 {
        if n == 0 {
            return 0;
        }
        let v = self.mira(n);
        self.pos += n as usize;
        v as i32
    }

    fn bit(&mut self) -> bool {
        self.lee(1) != 0
    }

    fn quedan(&self) -> isize {
        self.d.len() as isize * 8 - self.pos as isize
    }

    fn vlc(&mut self, t: &Vlc) -> i32 {
        let e = t.tabla[self.mira(t.bits) as usize];
        self.pos += (e >> 8) as usize;
        (e & 255) as i32
    }
}

/// Un libro de codigos: para cada posible tirada de `bits` bits, el simbolo
/// (byte bajo) y cuantos bits gasta de verdad (byte alto).
#[derive(Clone)]
struct Vlc {
    bits: u32,
    tabla: Vec<u16>,
}

/// Libro canonico: `cb` dice cuantos codigos hay de cada longitud (de 1 a
/// 12 bits) y los simbolos van en orden en `xlat`, que se va consumiendo.
fn libro(cb: &[u8], xlat: &mut &[u8]) -> Vlc {
    let mut largos = Vec::new();
    for (b, n) in cb.iter().enumerate() {
        for _ in 0..*n {
            largos.push(b as u32 + 1);
        }
    }
    let bits = *largos.last().unwrap_or(&1);
    // Los huecos (si los hubiera) gastan todos los bits y dan cero.
    let mut tabla = vec![(bits as u16) << 8; 1 << bits];
    let mut codigo = 0usize;
    for (i, largo) in largos.iter().enumerate() {
        let desde = codigo >> (32 - bits);
        let cuantos = 1usize << (bits - largo);
        for e in tabla.iter_mut().skip(desde).take(cuantos) {
            *e = ((*largo as u16) << 8) | xlat[i] as u16;
        }
        codigo += 1usize << (32 - largo);
    }
    *xlat = &xlat[largos.len()..];
    Vlc { bits, tabla }
}

/// Todo lo que se calcula una vez: los libros de codigos y las tablas de
/// las transformadas.
struct Tablas {
    wl: Vec<Vlc>,
    sf: Vec<Vlc>,
    ct: Vec<Vlc>,
    espectro: Vec<Vlc>,
    ganancia: Vec<Vlc>,
    tono: Vec<Vlc>,
    /// La IMDCT de 128 lineas: 128 salidas (la mitad de en medio; el resto
    /// sale por simetria) por 128 entradas.
    imdct: Vec<f32>,
    /// La de 16 del banco de filtros.
    ipqf: [f32; 256],
    seno64: [f32; 64],
    seno128: [f32; 128],
    /// Un ciclo de seno en 2048 pasos, para los tonos.
    seno: Vec<f32>,
    hann: [f32; 256],
    /// Amplitud de los tonos.
    amp: [f32; 64],
    /// Niveles de ganancia y pasos para ir de uno a otro.
    nivel: [f32; 16],
    paso: [f32; 31],
}

fn tablas() -> &'static Tablas {
    static T: OnceLock<Tablas> = OnceLock::new();
    T.get_or_init(|| {
        let mut wl = Vec::new();
        let mut ct = Vec::new();
        let mut x: &[u8] = &WL_CT_XLATS;
        for i in 0..4 {
            wl.push(libro(&WL_CBS[i * 12..i * 12 + 12], &mut x));
            ct.push(libro(&CT_CBS[i * 12..i * 12 + 12], &mut x));
        }
        let mut x: &[u8] = &SF_XLATS;
        let sf = (0..8).map(|i| libro(&SF_CBS[i * 12..i * 12 + 12], &mut x)).collect();
        let mut x: &[u8] = &SPECTRA_XLATS;
        let mut espectro: Vec<Vlc> = Vec::new();
        for i in 0..112 {
            let cb = &SPECTRA_CBS[i * 12..i * 12 + 12];
            if cb[0] >= 0 {
                let cb: Vec<u8> = cb.iter().map(|v| *v as u8).collect();
                espectro.push(libro(&cb, &mut x));
            } else {
                // La misma tabla que otra anterior.
                let otra = espectro[(-cb[0]) as usize].clone();
                espectro.push(otra);
            }
        }
        let mut x: &[u8] = &GAIN_XLATS;
        let ganancia = (0..11).map(|i| libro(&GAIN_CBS[i * 12..i * 12 + 12], &mut x)).collect();
        let mut x: &[u8] = &TONE_XLATS;
        let tono = (0..7).map(|i| libro(&TONE_CBS[i * 12..i * 12 + 12], &mut x)).collect();

        // La media IMDCT de n lineas, por su definicion, con su escala.
        let media = |n: usize, escala: f64| -> Vec<f32> {
            let fase = std::f64::consts::PI / (4.0 * n as f64);
            let mitad = n / 2;
            let mut m = vec![0f32; n * n];
            for k in 0..n {
                let (angulo, signo) = if k < mitad { (fase * (2 * n - 2 * k - 1) as f64, escala) } else { (fase * (3 * n + 2 * (k - mitad) + 1) as f64, -escala) };
                for j in 0..n {
                    m[k * n + j] = (signo * ((2 * j + 1) as f64 * angulo).cos()) as f32;
                }
            }
            m
        };
        let imdct = media(POR_BANDA, -1.0);
        // La escala 32 deja la salida ya en unidades de 16 bits.
        let mut ipqf = [0f32; 256];
        ipqf.copy_from_slice(&media(BANDAS, 32.0));
        let pi = std::f64::consts::PI;
        let mut seno64 = [0f32; 64];
        for (i, s) in seno64.iter_mut().enumerate() {
            *s = ((i as f64 + 0.5) * (pi / 128.0)).sin() as f32;
        }
        let mut seno128 = [0f32; 128];
        for (i, s) in seno128.iter_mut().enumerate() {
            *s = ((i as f64 + 0.5) * (pi / 256.0)).sin() as f32;
        }
        let seno = (0..2048).map(|i| (2.0 * pi * i as f64 / 2048.0).sin() as f32).collect();
        let mut hann = [0f32; 256];
        for (i, h) in hann.iter_mut().enumerate() {
            *h = ((1.0 - (2.0 * pi * i as f64 / 256.0).cos()) * 0.5) as f32;
        }
        let mut amp = [0f32; 64];
        for (i, a) in amp.iter_mut().enumerate() {
            *a = 2f32.powf((i as f32 - 3.0) / 4.0);
        }
        let mut nivel = [0f32; 16];
        for (i, n) in nivel.iter_mut().enumerate() {
            *n = 2f32.powi(6 - i as i32);
        }
        let mut paso = [0f32; 31];
        for (i, p) in paso.iter_mut().enumerate() {
            *p = 2f32.powf(-(i as f32 - 15.0) / 4.0);
        }
        Tablas { wl, sf, ct, espectro, ganancia, tono, imdct, ipqf, seno64, seno128, seno, hann, amp, nivel, paso }
    })
}

fn con_signo(v: i32, bits: u32) -> i32 {
    (v << (32 - bits)) >> (32 - bits)
}

/// El logaritmo en base dos, redondeado hacia abajo (cero para el cero).
fn log2(v: i32) -> u32 {
    31 - ((v.max(0) as u32) | 1).leading_zeros()
}

// ---------------------------------------------------------------------
// El estado de una unidad (un canal o una pareja de canales)
// ---------------------------------------------------------------------

/// Curva de ganancia de una banda: hasta siete puntos (nivel y sitio).
#[derive(Clone, Copy, Default)]
struct Ganancia {
    n: i32,
    nivel: [i32; 7],
    sitio: [i32; 7],
}

/// Donde empieza y donde acaba un grupo de tonos, en pasos de 4 muestras.
#[derive(Clone, Copy, Default)]
struct Envolvente {
    con_inicio: bool,
    con_final: bool,
    inicio: i32,
    fin: i32,
}

/// Los tonos de una banda.
#[derive(Clone, Copy, Default)]
struct Ondas {
    pendiente: Envolvente,
    actual: Envolvente,
    cuantas: i32,
    primera: usize,
}

#[derive(Clone, Copy, Default)]
struct Onda {
    frec: i32,
    amp: i32,
    fase: i32,
}

struct Canal {
    codificados: i32,
    relleno: i32,
    corte: i32,
    tipo_tabla: i32,
    /// Por cada unidad de cuantizacion: bits, escala y libro de codigos.
    bits: [i32; 32],
    escala: [i32; 32],
    libro: [i32; 32],
    espectro: [i16; POR_TRAMA],
    ruido: [u8; 5],
    /// Lo que sigue se guarda de dos tramas (la de ahora y la anterior, que
    /// se solapan): se alterna cual es cual.
    ventana: [[u8; BANDAS]; 2],
    ganancia: [[Ganancia; BANDAS]; 2],
    tonos: [[Ondas; BANDAS]; 2],
}

impl Canal {
    fn nuevo() -> Canal {
        Canal { codificados: 0, relleno: 0, corte: 0, tipo_tabla: 0, bits: [0; 32], escala: [0; 32], libro: [0; 32], espectro: [0; POR_TRAMA], ruido: [SIN_RUIDO; 5], ventana: [[0; BANDAS]; 2], ganancia: [[Ganancia::default(); BANDAS]; 2], tonos: [[Ondas::default(); BANDAS]; 2] }
    }
}

/// Los tonos de la unidad entera.
#[derive(Clone, Copy)]
struct Sintesis {
    hay: bool,
    bandas: usize,
    compartida: [u8; BANDAS],
    cambiada: [u8; BANDAS],
    invertida: [u8; BANDAS],
    total: usize,
    ondas: [Onda; 48],
}

/// La memoria del banco de filtros de un canal.
struct Banco {
    buf1: [[f32; 8]; 24],
    buf2: [[f32; 8]; 24],
    pos: usize,
}

struct Unidad {
    estereo: bool,
    unidades: i32,
    bandas: usize,
    usadas: i32,
    bandas_usadas: usize,
    muda: bool,
    tabla_entera: bool,
    cambiar: [u8; BANDAS],
    negar: [u8; BANDAS],
    canales: [Canal; 2],
    sintesis: [Sintesis; 2],
    /// Cual de las dos memorias es la de la trama de ahora.
    ahora: usize,
    banco: [Banco; 2],
    /// La mitad de cada banda que se solapa con la trama siguiente.
    resto: Box<[[f32; POR_TRAMA]; 2]>,
}

/// Rellena `n` marcas, una por banda: ninguna, todas o una a una.
fn marcas(gb: &mut Bits, salida: &mut [u8; BANDAS], n: usize) -> bool {
    salida[..n].fill(0);
    let hay = gb.bit();
    if hay {
        if gb.bit() {
            for m in salida[..n].iter_mut() {
                *m = gb.bit() as u8;
            }
        } else {
            salida[..n].fill(1);
        }
    }
    hay
}

/// Una forma guardada en tabla: los tres primeros valen `inicio` y el resto
/// lo que diga la forma para su tramo.
fn forma(inicio: i32, f: &[i8], dst: &mut [i32; 32], n: i32) {
    if n > 0 {
        dst[0] = inicio;
        dst[1] = inicio;
        dst[2] = inicio;
        for i in 3..n as usize {
            dst[i] = inicio - f[QU_NUM_TO_SEG[i] as usize - 1] as i32;
        }
    }
}

/// Sitio de un punto de ganancia, escrito tal cual: los que van detras de
/// otro gastan solo los bits que hacen falta.
fn sitio_directo(gb: &mut Bits, g: &mut Ganancia, pos: usize) {
    if pos == 0 || g.sitio[pos - 1] < 15 {
        g.sitio[pos] = gb.lee(5);
    } else if g.sitio[pos - 1] >= 30 {
        g.sitio[pos] = 31;
    } else {
        let bits = log2(30 - g.sitio[pos - 1]) + 1;
        g.sitio[pos] = g.sitio[pos - 1] + gb.lee(bits) + 1;
    }
}

/// Sitios como diferencia con el anterior.
fn sitio_delta(gb: &mut Bits, t: &Tablas, g: &mut Ganancia) {
    if g.n > 0 {
        g.sitio[0] = gb.lee(5);
        for i in 1..g.n as usize {
            // El libro depende de si la curva sube o baja.
            let l = if g.nivel[i] <= g.nivel[i - 1] { &t.ganancia[7] } else { &t.ganancia[9] };
            g.sitio[i] = g.sitio[i - 1] + gb.vlc(l);
        }
    }
}

/// Niveles como diferencia con el anterior.
fn nivel_delta(gb: &mut Bits, t: &Tablas, g: &mut Ganancia) {
    if g.n > 0 {
        g.nivel[0] = gb.vlc(&t.ganancia[2]);
    }
    for i in 1..g.n as usize {
        let delta = gb.vlc(&t.ganancia[3]);
        g.nivel[i] = (g.nivel[i - 1] + delta) & 0xF;
    }
}

/// Niveles copiados del otro canal.
fn nivel_copia(g: &mut Ganancia, r: &Ganancia) {
    for i in 0..g.n as usize {
        g.nivel[i] = if i as i32 >= r.n { 7 } else { r.nivel[i] };
    }
}

impl Unidad {
    fn nueva() -> Unidad {
        let sintesis = Sintesis { hay: false, bandas: 0, compartida: [0; BANDAS], cambiada: [0; BANDAS], invertida: [0; BANDAS], total: 0, ondas: [Onda::default(); 48] };
        let banco = || Banco { buf1: [[0.0; 8]; 24], buf2: [[0.0; 8]; 24], pos: 0 };
        Unidad {
            estereo: false,
            unidades: 0,
            bandas: 0,
            usadas: 0,
            bandas_usadas: 0,
            muda: false,
            tabla_entera: false,
            cambiar: [0; BANDAS],
            negar: [0; BANDAS],
            canales: [Canal::nuevo(), Canal::nuevo()],
            sintesis: [sintesis; 2],
            ahora: 0,
            banco: [banco(), banco()],
            resto: Box::new([[0.0; POR_TRAMA]; 2]),
        }
    }

    // ----- Lectura de la trama -----

    fn cuantos_codificados(&mut self, gb: &mut Bits, c: usize) -> Result<(), Rota> {
        let unidades = self.unidades;
        let ch = &mut self.canales[c];
        ch.relleno = gb.lee(2);
        if ch.relleno == 0 {
            ch.codificados = unidades;
        } else {
            ch.codificados = gb.lee(5);
            if ch.codificados > unidades {
                return Err(Rota("mas unidades que las que hay"));
            }
            if ch.relleno == 3 {
                ch.corte = gb.lee(2) + ((c as i32) << 1) + 1;
            }
        }
        Ok(())
    }

    /// Cuantos bits lleva cada unidad de cuantizacion.
    fn leer_bits(&mut self, gb: &mut Bits, t: &Tablas, c: usize) -> Result<(), Rota> {
        let mut peso = 0;
        let otro = self.canales[0].bits;
        self.canales[c].relleno = 0;
        match gb.lee(2) {
            0 => {
                for i in 0..self.unidades as usize {
                    self.canales[c].bits[i] = gb.lee(3);
                }
            }
            1 => {
                if c != 0 {
                    self.cuantos_codificados(gb, c)?;
                    let ch = &mut self.canales[c];
                    if ch.codificados > 0 {
                        let l = &t.wl[gb.lee(2) as usize];
                        for i in 0..ch.codificados as usize {
                            let delta = gb.vlc(l);
                            ch.bits[i] = (otro[i] + delta) & 7;
                        }
                    }
                } else {
                    peso = gb.lee(2);
                    self.cuantos_codificados(gb, c)?;
                    let ch = &mut self.canales[c];
                    if ch.codificados > 0 {
                        let pos = gb.lee(5);
                        if pos > ch.codificados {
                            return Err(Rota("bits: posicion fuera"));
                        }
                        let bits_delta = gb.lee(2) as u32;
                        let minimo = gb.lee(3);
                        for i in 0..pos as usize {
                            ch.bits[i] = gb.lee(3);
                        }
                        for i in pos as usize..ch.codificados as usize {
                            ch.bits[i] = (minimo + gb.lee(bits_delta)) & 7;
                        }
                    }
                }
            }
            2 => {
                self.cuantos_codificados(gb, c)?;
                let ch = &mut self.canales[c];
                let n = ch.codificados as usize;
                if c != 0 && n > 0 {
                    let l = &t.wl[gb.lee(2) as usize];
                    let delta = gb.vlc(l);
                    ch.bits[0] = (otro[0] + delta) & 7;
                    for i in 1..n {
                        let dif = otro[i] - otro[i - 1];
                        let delta = gb.vlc(l);
                        ch.bits[i] = (ch.bits[i - 1] + dif + delta) & 7;
                    }
                } else if n > 0 {
                    let a_pares = gb.bit();
                    let l = &t.wl[gb.lee(1) as usize];
                    let inicio = gb.lee(3);
                    let cual = gb.lee(4);
                    let f = ((inicio * 16 + cual) * 9) as usize;
                    forma(inicio, &WL_SHAPES[f..f + 9], &mut ch.bits, n as i32);
                    if !a_pares {
                        for i in 0..n {
                            let delta = gb.vlc(l);
                            ch.bits[i] = (ch.bits[i] + delta) & 7;
                        }
                    } else {
                        let pares = n & !1;
                        let mut i = 0;
                        while i < pares {
                            if !gb.bit() {
                                ch.bits[i] = (ch.bits[i] + gb.vlc(l)) & 7;
                                ch.bits[i + 1] = (ch.bits[i + 1] + gb.vlc(l)) & 7;
                            }
                            i += 2;
                        }
                        if n & 1 != 0 {
                            ch.bits[i] = (ch.bits[i] + gb.vlc(l)) & 7;
                        }
                    }
                }
            }
            _ => {
                peso = gb.lee(2);
                self.cuantos_codificados(gb, c)?;
                let ch = &mut self.canales[c];
                if ch.codificados > 0 {
                    let l = &t.wl[gb.lee(2) as usize];
                    ch.bits[0] = gb.lee(3);
                    for i in 1..ch.codificados as usize {
                        let delta = gb.vlc(l);
                        ch.bits[i] = (ch.bits[i - 1] + delta) & 7;
                    }
                }
            }
        }
        let unidades = self.unidades;
        let ch = &mut self.canales[c];
        if ch.relleno == 2 {
            for i in ch.codificados as usize..unidades as usize {
                ch.bits[i] = if c != 0 { gb.bit() as i32 } else { 1 };
            }
        } else if ch.relleno == 3 {
            let pos = if c != 0 { ch.codificados + ch.corte } else { unidades - ch.corte };
            for i in ch.codificados..pos.min(32) {
                ch.bits[i as usize] = 1;
            }
        }
        if peso != 0 {
            let pesos = &WL_WEIGHTS[(c * 3 + peso as usize - 1) * 32..];
            for i in 0..unidades as usize {
                ch.bits[i] += pesos[i] as i32;
                if !(0..=7).contains(&ch.bits[i]) {
                    return Err(Rota("bits fuera de rango"));
                }
            }
        }
        Ok(())
    }

    /// La escala de cada unidad de cuantizacion.
    fn leer_escalas(&mut self, gb: &mut Bits, t: &Tablas, c: usize) -> Result<(), Rota> {
        let mut peso = 0;
        let otro = self.canales[0].escala;
        let n = self.usadas as usize;
        let ch = &mut self.canales[c];
        // Valor inicial y forma de tabla.
        let con_forma = |gb: &mut Bits, dst: &mut [i32; 32]| {
            let inicio = gb.lee(6);
            let f = gb.lee(6) as usize * 9;
            forma(inicio, &SF_SHAPES[f..f + 9], dst, n as i32);
        };
        match gb.lee(2) {
            0 => {
                for i in 0..n {
                    ch.escala[i] = gb.lee(6);
                }
            }
            1 => {
                if c != 0 {
                    let l = &t.sf[gb.lee(2) as usize];
                    for i in 0..n {
                        let delta = gb.vlc(l);
                        ch.escala[i] = (otro[i] + delta) & 0x3F;
                    }
                } else {
                    peso = gb.lee(2);
                    if peso == 3 {
                        con_forma(gb, &mut ch.escala);
                        let largos = gb.lee(5) as usize;
                        let bits_delta = gb.lee(2) as u32;
                        let minimo = gb.lee(4) - 7;
                        for i in 0..largos.min(32) {
                            ch.escala[i] = (ch.escala[i] + gb.lee(4) - 7) & 0x3F;
                        }
                        for i in largos..n {
                            ch.escala[i] = (ch.escala[i] + minimo + gb.lee(bits_delta)) & 0x3F;
                        }
                    } else {
                        let largos = gb.lee(5) as usize;
                        let bits_delta = gb.lee(3) as u32;
                        let minimo = gb.lee(6);
                        if largos > n || bits_delta == 7 {
                            return Err(Rota("escalas: parametros fuera"));
                        }
                        for i in 0..largos {
                            ch.escala[i] = gb.lee(6);
                        }
                        for i in largos..n {
                            ch.escala[i] = (minimo + gb.lee(bits_delta)) & 0x3F;
                        }
                    }
                }
            }
            2 => {
                if c != 0 {
                    let l = &t.sf[gb.lee(2) as usize];
                    let delta = gb.vlc(l);
                    ch.escala[0] = (otro[0] + delta) & 0x3F;
                    for i in 1..n {
                        let dif = otro[i] - otro[i - 1];
                        let delta = gb.vlc(l);
                        ch.escala[i] = (ch.escala[i - 1] + dif + delta) & 0x3F;
                    }
                } else {
                    let l = &t.sf[gb.lee(2) as usize + 4];
                    con_forma(gb, &mut ch.escala);
                    for i in 0..n {
                        let delta = gb.vlc(l);
                        ch.escala[i] = (ch.escala[i] + con_signo(delta, 4)) & 0x3F;
                    }
                }
            }
            _ => {
                if c != 0 {
                    ch.escala[..n].copy_from_slice(&otro[..n]);
                } else {
                    peso = gb.lee(2);
                    let cual = gb.lee(2) as usize;
                    if peso == 3 {
                        let l = &t.sf[cual + 4];
                        con_forma(gb, &mut ch.escala);
                        let mut dif = (gb.lee(4) + 56) & 0x3F;
                        ch.escala[0] = (ch.escala[0] + dif) & 0x3F;
                        for i in 1..n {
                            let delta = gb.vlc(l);
                            dif = (dif + con_signo(delta, 4)) & 0x3F;
                            ch.escala[i] = (dif + ch.escala[i]) & 0x3F;
                        }
                    } else {
                        let l = &t.sf[cual];
                        ch.escala[0] = gb.lee(6);
                        for i in 1..n {
                            let delta = gb.vlc(l);
                            ch.escala[i] = (ch.escala[i - 1] + delta) & 0x3F;
                        }
                    }
                }
            }
        }
        if peso != 0 && peso < 3 {
            let pesos = &SF_WEIGHTS[(peso as usize - 1) * 32..];
            for i in 0..n {
                ch.escala[i] -= pesos[i] as i32;
                if !(0..=63).contains(&ch.escala[i]) {
                    return Err(Rota("escala fuera de rango"));
                }
            }
        }
        Ok(())
    }

    /// Que libro de codigos usa cada unidad de cuantizacion.
    fn leer_libros(&mut self, gb: &mut Bits, t: &Tablas, c: usize) -> Result<(), Rota> {
        let entera = self.tabla_entera;
        let mascara = if entera { 7 } else { 3 };
        let usadas = self.usadas;
        let otro_bits = self.canales[0].bits;
        let otro_libro = self.canales[0].libro;
        let ch = &mut self.canales[c];
        ch.tipo_tabla = gb.lee(1);
        let modo = gb.lee(2);
        if modo == 3 && c == 0 {
            return Ok(());
        }
        let (l, l_delta) = match (modo, entera) {
            (2, true) => (&t.ct[1], &t.ct[2]),
            (3, true) => (&t.ct[3], &t.ct[3]),
            (_, true) => (&t.ct[1], &t.ct[1]),
            (_, false) => (&t.ct[0], &t.ct[0]),
        };
        let n = if gb.bit() {
            let n = gb.lee(5);
            if n > usadas {
                return Err(Rota("mas libros que unidades"));
            }
            n
        } else {
            usadas
        };
        let mut previo = 0;
        for i in 0..n as usize {
            if ch.bits[i] != 0 {
                ch.libro[i] = match modo {
                    0 => gb.lee(entera as u32 + 2),
                    1 => gb.vlc(l),
                    2 => {
                        let v = if i == 0 { gb.vlc(l) } else { (previo + gb.vlc(l_delta)) & mascara };
                        previo = v;
                        v
                    }
                    _ => (otro_libro[i] + gb.vlc(l)) & mascara,
                };
            } else if c != 0 && otro_bits[i] != 0 {
                // Si copia o no el espectro del otro canal.
                ch.libro[i] = gb.bit() as i32;
            }
        }
        Ok(())
    }

    /// Las lineas del espectro, y el nivel de ruido de relleno.
    fn leer_espectro(&mut self, gb: &mut Bits, t: &Tablas, canales: usize) {
        for c in 0..canales {
            let (a, b) = self.canales.split_at_mut(1);
            let (ch, maestro): (&mut Canal, Option<&Canal>) = if c == 0 { (&mut a[0], None) } else { (&mut b[0], Some(&a[0])) };
            ch.espectro.fill(0);
            ch.ruido = [SIN_RUIDO; 5];
            for qu in 0..self.usadas as usize {
                let desde = QU_TO_SPEC_POS[qu] as usize;
                let hasta = QU_TO_SPEC_POS[qu + 1] as usize;
                let bits = ch.bits[qu];
                let mut libro = ch.libro[qu] & 7;
                if bits != 0 {
                    if !self.tabla_entera {
                        libro = CT_RESTRICTED_TO_FULL[(ch.tipo_tabla as usize * 7 + bits as usize - 1) * 4 + (libro & 3) as usize] as i32;
                    }
                    let cual = ((ch.tipo_tabla * 8 + libro) * 7 + bits - 1) as usize;
                    lineas(gb, &SPECTRA_TABS[cual * 4..cual * 4 + 4], &t.espectro[cual], &mut ch.espectro[desde..hasta]);
                } else if let Some(m) = maestro {
                    if m.bits[qu] != 0 && libro == 0 {
                        // Copia las lineas del otro canal.
                        ch.espectro[desde..hasta].copy_from_slice(&m.espectro[desde..hasta]);
                        ch.bits[qu] = m.bits[qu];
                    }
                }
            }
            // El nivel de ruido solo viene si hay mas de dos unidades.
            if self.usadas > 2 {
                let n = SUBBAND_TO_NUM_POWGRPS[self.bandas_usadas - 1] as usize;
                for r in ch.ruido[..n].iter_mut() {
                    *r = gb.lee(4) as u8;
                }
            }
        }
    }

    /// Cuantos puntos tiene la curva de ganancia de cada banda.
    fn leer_puntos(gb: &mut Bits, t: &Tablas, g: &mut [Ganancia; BANDAS], otro: &[Ganancia; BANDAS], c: usize, n: usize) -> Result<(), Rota> {
        match gb.lee(2) {
            0 => {
                for b in g[..n].iter_mut() {
                    b.n = gb.lee(3);
                }
            }
            1 => {
                for b in g[..n].iter_mut() {
                    b.n = gb.vlc(&t.ganancia[0]);
                }
            }
            2 => {
                if c != 0 {
                    for i in 0..n {
                        let delta = gb.vlc(&t.ganancia[1]);
                        g[i].n = (otro[i].n + delta) & 7;
                    }
                } else {
                    g[0].n = gb.vlc(&t.ganancia[0]);
                    for i in 1..n {
                        let delta = gb.vlc(&t.ganancia[1]);
                        g[i].n = (g[i - 1].n + delta) & 7;
                    }
                }
            }
            _ => {
                if c != 0 {
                    for i in 0..n {
                        g[i].n = otro[i].n;
                    }
                } else {
                    let bits_delta = gb.lee(2) as u32;
                    let minimo = gb.lee(3);
                    for b in g[..n].iter_mut() {
                        b.n = minimo + gb.lee(bits_delta);
                        if b.n > 7 {
                            return Err(Rota("demasiados puntos de ganancia"));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// El nivel de cada punto de ganancia.
    fn leer_niveles(gb: &mut Bits, t: &Tablas, g: &mut [Ganancia; BANDAS], otro: &[Ganancia; BANDAS], c: usize, n: usize) -> Result<(), Rota> {
        match gb.lee(2) {
            0 => {
                for b in g[..n].iter_mut() {
                    for i in 0..b.n as usize {
                        b.nivel[i] = gb.lee(4);
                    }
                }
            }
            1 => {
                if c != 0 {
                    for sb in 0..n {
                        for i in 0..g[sb].n as usize {
                            let delta = gb.vlc(&t.ganancia[5]);
                            let previsto = if i as i32 >= otro[sb].n { 7 } else { otro[sb].nivel[i] };
                            g[sb].nivel[i] = (previsto + delta) & 0xF;
                        }
                    }
                } else {
                    for b in g[..n].iter_mut() {
                        nivel_delta(gb, t, b);
                    }
                }
            }
            2 => {
                if c != 0 {
                    for sb in 0..n {
                        if g[sb].n > 0 {
                            if gb.bit() {
                                nivel_delta(gb, t, &mut g[sb]);
                            } else {
                                nivel_copia(&mut g[sb], &otro[sb]);
                            }
                        }
                    }
                } else {
                    if g[0].n > 0 {
                        nivel_delta(gb, t, &mut g[0]);
                    }
                    for sb in 1..n {
                        let ant = g[sb - 1];
                        for i in 0..g[sb].n as usize {
                            let delta = gb.vlc(&t.ganancia[4]);
                            let previsto = if i as i32 >= ant.n { 7 } else { ant.nivel[i] };
                            g[sb].nivel[i] = (previsto + delta) & 0xF;
                        }
                    }
                }
            }
            _ => {
                if c != 0 {
                    for sb in 0..n {
                        nivel_copia(&mut g[sb], &otro[sb]);
                    }
                } else {
                    let bits_delta = gb.lee(2) as u32;
                    let minimo = gb.lee(4);
                    for b in g[..n].iter_mut() {
                        for i in 0..b.n as usize {
                            b.nivel[i] = minimo + gb.lee(bits_delta);
                            if b.nivel[i] > 15 {
                                return Err(Rota("nivel de ganancia fuera"));
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// El sitio de cada punto de ganancia.
    fn leer_sitios(gb: &mut Bits, t: &Tablas, g: &mut [Ganancia; BANDAS], otro: &[Ganancia; BANDAS], c: usize, n: usize) -> Result<(), Rota> {
        match gb.lee(2) {
            0 => {
                for b in g[..n].iter_mut() {
                    for i in 0..b.n as usize {
                        sitio_directo(gb, b, i);
                    }
                }
            }
            1 => {
                if c != 0 {
                    for sb in 0..n {
                        if g[sb].n <= 0 {
                            continue;
                        }
                        let d = &mut g[sb];
                        let r = &otro[sb];
                        // El primero, como diferencia con el del otro canal.
                        let delta = gb.vlc(&t.ganancia[10]);
                        let previsto = if r.n > 0 { r.sitio[0] } else { 0 };
                        d.sitio[0] = (previsto + delta) & 0x1F;
                        for i in 1..d.n as usize {
                            let de_mas = i as i32 >= r.n;
                            if d.nivel[i] > d.nivel[i - 1] {
                                // La curva sube.
                                if de_mas {
                                    let delta = gb.vlc(&t.ganancia[9]);
                                    d.sitio[i] = d.sitio[i - 1] + delta;
                                } else if gb.bit() {
                                    sitio_directo(gb, d, i);
                                } else {
                                    d.sitio[i] = r.sitio[i];
                                }
                            } else {
                                // La curva baja.
                                let l = if de_mas { &t.ganancia[7] } else { &t.ganancia[10] };
                                let delta = gb.vlc(l);
                                if de_mas {
                                    d.sitio[i] = d.sitio[i - 1] + delta;
                                } else {
                                    d.sitio[i] = (r.sitio[i] + delta) & 0x1F;
                                }
                            }
                        }
                    }
                } else {
                    for b in g[..n].iter_mut() {
                        sitio_delta(gb, t, b);
                    }
                }
            }
            2 => {
                if c != 0 {
                    for sb in 0..n {
                        if g[sb].n <= 0 {
                            continue;
                        }
                        let d = &mut g[sb];
                        let r = &otro[sb];
                        if d.n > r.n || gb.bit() {
                            sitio_delta(gb, t, d);
                        } else {
                            for i in 0..d.n as usize {
                                d.sitio[i] = r.sitio[i];
                            }
                        }
                    }
                } else {
                    for i in 0..g[0].n as usize {
                        sitio_directo(gb, &mut g[0], i);
                    }
                    for sb in 1..n {
                        if g[sb].n <= 0 {
                            continue;
                        }
                        let ant = g[sb - 1];
                        let d = &mut g[sb];
                        // El primero, como diferencia con el de la banda
                        // anterior.
                        let delta = gb.vlc(&t.ganancia[6]);
                        let previsto = if ant.n > 0 { ant.sitio[0] } else { 0 };
                        d.sitio[0] = (previsto + delta) & 0x1F;
                        for i in 1..d.n as usize {
                            let de_mas = i as i32 >= ant.n;
                            // El libro depende de si sube o baja y de si la
                            // banda anterior tiene ese punto.
                            let cual = (d.nivel[i] > d.nivel[i - 1]) as usize * 2 + de_mas as usize + 6;
                            let delta = gb.vlc(&t.ganancia[cual]);
                            if de_mas {
                                d.sitio[i] = d.sitio[i - 1] + delta;
                            } else {
                                d.sitio[i] = (ant.sitio[i] + delta) & 0x1F;
                            }
                        }
                    }
                }
            }
            _ => {
                if c != 0 {
                    for sb in 0..n {
                        for i in 0..g[sb].n as usize {
                            if i as i32 >= otro[sb].n {
                                sitio_directo(gb, &mut g[sb], i);
                            } else {
                                g[sb].sitio[i] = otro[sb].sitio[i];
                            }
                        }
                    }
                } else {
                    let bits_delta = gb.lee(2) as u32 + 1;
                    let minimo = gb.lee(5);
                    for b in g[..n].iter_mut() {
                        for i in 0..b.n as usize {
                            b.sitio[i] = minimo + i as i32 + gb.lee(bits_delta);
                        }
                    }
                }
            }
        }
        // Tienen que ir en orden y caber en la banda.
        for b in g[..n].iter() {
            for i in 0..b.n as usize {
                if !(0..=31).contains(&b.sitio[i]) || (i > 0 && b.sitio[i] <= b.sitio[i - 1]) {
                    return Err(Rota("sitio de ganancia fuera"));
                }
            }
        }
        Ok(())
    }

    fn leer_ganancias(&mut self, gb: &mut Bits, t: &Tablas, canales: usize) -> Result<(), Rota> {
        let ahora = self.ahora;
        for c in 0..canales {
            self.canales[c].ganancia[ahora] = [Ganancia::default(); BANDAS];
            if gb.bit() {
                let n = gb.lee(4) as usize + 1;
                // Las bandas altas pueden repetir la curva de la ultima.
                let total = if gb.bit() { gb.lee(4) as usize + 1 } else { n };
                let otro = self.canales[0].ganancia[ahora];
                let g = &mut self.canales[c].ganancia[ahora];
                Self::leer_puntos(gb, t, g, &otro, c, n)?;
                Self::leer_niveles(gb, t, g, &otro, c, n)?;
                Self::leer_sitios(gb, t, g, &otro, c, n)?;
                for sb in n..total {
                    g[sb] = g[sb - 1];
                }
            }
        }
        Ok(())
    }

    /// Los tonos: senos sueltos que se suman a cada banda.
    fn leer_tonos(&mut self, gb: &mut Bits, t: &Tablas, canales: usize) -> Result<(), Rota> {
        let ahora = self.ahora;
        for c in 0..canales {
            self.canales[c].tonos[ahora] = [Ondas::default(); BANDAS];
        }
        let w = &mut self.sintesis[ahora];
        w.hay = gb.bit();
        if !w.hay {
            return Ok(());
        }
        w.ondas = [Onda::default(); 48];
        if !gb.bit() {
            return Err(Rota("tonos con amplitud de la otra manera (sin hacer)"));
        }
        w.bandas = gb.vlc(&t.tono[0]) as usize + 1;
        let bandas = w.bandas.min(BANDAS);
        if canales == 2 {
            marcas(gb, &mut w.compartida, bandas);
            marcas(gb, &mut w.cambiada, bandas);
            marcas(gb, &mut w.invertida, bandas);
        }
        w.total = 0;
        for c in 0..canales {
            let rf = self.canales[0].tonos[ahora];
            let mut dst = self.canales[c].tonos[ahora];
            let mut con = [false; BANDAS];
            for (i, b) in con[..bandas].iter_mut().enumerate() {
                *b = c == 0 || w.compartida[i] == 0;
            }
            // Las envolventes.
            if c == 0 || !gb.bit() {
                for sb in 0..bandas {
                    if !con[sb] {
                        continue;
                    }
                    let e = &mut dst[sb].pendiente;
                    e.con_inicio = gb.bit();
                    e.inicio = if e.con_inicio { gb.lee(5) } else { -1 };
                    e.con_final = gb.bit();
                    e.fin = if e.con_final { gb.lee(5) } else { 32 };
                }
            } else {
                for sb in 0..bandas {
                    if con[sb] {
                        dst[sb].pendiente = rf[sb].pendiente;
                    }
                }
            }
            // Cuantos tonos hay en cada banda.
            let modo = gb.lee(c as u32 + 1);
            for sb in 0..bandas {
                if !con[sb] {
                    continue;
                }
                dst[sb].cuantas = match modo {
                    0 => gb.lee(4),
                    1 => gb.vlc(&t.tono[1]),
                    2 => {
                        let delta = con_signo(gb.vlc(&t.tono[2]), 3);
                        (rf[sb].cuantas + delta) & 0xF
                    }
                    _ => rf[sb].cuantas,
                };
            }
            for sb in 0..bandas {
                if con[sb] {
                    if w.total + dst[sb].cuantas as usize > 48 {
                        return Err(Rota("demasiados tonos"));
                    }
                    dst[sb].primera = w.total;
                    w.total += dst[sb].cuantas as usize;
                }
            }
            // Las frecuencias.
            if c == 0 || !gb.bit() {
                for sb in 0..bandas {
                    let n = dst[sb].cuantas as usize;
                    if !con[sb] || n == 0 {
                        continue;
                    }
                    let o = &mut w.ondas[dst[sb].primera..dst[sb].primera + n];
                    let bajando = n > 1 && gb.bit();
                    if bajando {
                        o[n - 1].frec = gb.lee(10);
                        for i in (0..n - 1).rev() {
                            let bits = log2(o[i + 1].frec) + 1;
                            o[i].frec = gb.lee(bits);
                        }
                    } else {
                        for i in 0..n {
                            if i == 0 || o[i - 1].frec < 512 {
                                o[i].frec = gb.lee(10);
                            } else {
                                let bits = log2(1023 - o[i - 1].frec) + 1;
                                o[i].frec = gb.lee(bits) + 1024 - (1 << bits);
                            }
                        }
                    }
                }
            } else {
                for sb in 0..bandas {
                    let n = dst[sb].cuantas as usize;
                    if !con[sb] || n == 0 {
                        continue;
                    }
                    for i in 0..n {
                        let delta = con_signo(gb.vlc(&t.tono[6]), 8);
                        let nr = rf[sb].cuantas as usize;
                        let previsto = if i < nr {
                            w.ondas[rf[sb].primera + i].frec
                        } else if nr > 0 {
                            w.ondas[rf[sb].primera + nr - 1].frec
                        } else {
                            0
                        };
                        w.ondas[dst[sb].primera + i].frec = (previsto + delta) & 0x3FF;
                    }
                }
            }
            // Las amplitudes. Para el segundo canal, primero se busca que
            // tono del primero se parece a cada uno.
            let mut parecido = [0i32; 48];
            if c != 0 {
                for sb in 0..bandas {
                    let n = dst[sb].cuantas as usize;
                    if !con[sb] || n == 0 {
                        continue;
                    }
                    let nr = rf[sb].cuantas as usize;
                    for j in 0..n {
                        let mut mejor = 0;
                        let mut menor = 1024;
                        for i in 0..nr {
                            let dif = (w.ondas[dst[sb].primera + j].frec - w.ondas[rf[sb].primera + i].frec).abs();
                            if dif < menor {
                                menor = dif;
                                mejor = i;
                            }
                        }
                        parecido[dst[sb].primera + j] = if menor < 8 {
                            (mejor + rf[sb].primera) as i32
                        } else if j < nr {
                            (j + rf[sb].primera) as i32
                        } else {
                            -1
                        };
                    }
                }
            }
            let modo = gb.lee(c as u32 + 1);
            for sb in 0..bandas {
                let n = dst[sb].cuantas as usize;
                if !con[sb] || n == 0 {
                    continue;
                }
                for i in 0..n {
                    let k = dst[sb].primera + i;
                    w.ondas[k].amp = match modo {
                        0 => gb.lee(6),
                        1 => gb.vlc(&t.tono[3]) + 20,
                        2 => {
                            let delta = con_signo(gb.vlc(&t.tono[5]), 5);
                            let previsto = if parecido[k] >= 0 { w.ondas[parecido[k] as usize].amp } else { 34 };
                            (previsto + delta) & 0x3F
                        }
                        _ => {
                            if parecido[k] >= 0 {
                                w.ondas[parecido[k] as usize].amp
                            } else {
                                32
                            }
                        }
                    };
                }
            }
            // Las fases.
            for sb in 0..bandas {
                if !con[sb] {
                    continue;
                }
                for i in 0..dst[sb].cuantas as usize {
                    w.ondas[dst[sb].primera + i].fase = gb.lee(5);
                }
            }
            self.canales[c].tonos[ahora] = dst;
        }
        if canales == 2 {
            for i in 0..bandas {
                if w.compartida[i] != 0 {
                    self.canales[1].tonos[ahora][i] = self.canales[0].tonos[ahora][i];
                }
                if w.cambiada[i] != 0 {
                    let a = self.canales[0].tonos[ahora][i];
                    self.canales[0].tonos[ahora][i] = self.canales[1].tonos[ahora][i];
                    self.canales[1].tonos[ahora][i] = a;
                }
            }
        }
        Ok(())
    }

    /// Lee todos los parametros de la unidad.
    fn leer(&mut self, gb: &mut Bits, t: &Tablas, canales: usize) -> Result<(), Rota> {
        self.unidades = gb.lee(5) + 1;
        if self.unidades > 28 && self.unidades < 32 {
            return Err(Rota("numero de unidades de cuantizacion fuera"));
        }
        self.muda = gb.bit();
        for c in 0..canales {
            self.canales[c].bits = [0; 32];
            self.leer_bits(gb, t, c)?;
        }
        // Hasta donde llega lo que lleva espectro, mirando los dos canales.
        let mut usadas = self.unidades;
        while usadas > 0 && self.canales[0].bits[usadas as usize - 1] == 0 && !(canales == 2 && self.canales[1].bits[usadas as usize - 1] != 0) {
            usadas -= 1;
        }
        self.usadas = usadas;
        self.bandas = QU_TO_SUBBAND[self.unidades as usize - 1] as usize + 1;
        self.bandas_usadas = if usadas > 0 { QU_TO_SUBBAND[usadas as usize - 1] as usize + 1 } else { 0 };
        if usadas > 0 {
            for c in 0..canales {
                self.canales[c].escala = [0; 32];
                self.leer_escalas(gb, t, c)?;
            }
            self.tabla_entera = gb.bit();
            for c in 0..canales {
                self.canales[c].libro = [0; 32];
                self.leer_libros(gb, t, c)?;
            }
        }
        self.leer_espectro(gb, t, canales);
        if canales == 2 {
            marcas(gb, &mut self.cambiar, self.bandas_usadas);
            marcas(gb, &mut self.negar, self.bandas_usadas);
        }
        let ahora = self.ahora;
        for c in 0..canales {
            marcas(gb, &mut self.canales[c].ventana[ahora], self.bandas);
        }
        self.leer_ganancias(gb, t, canales)?;
        self.leer_tonos(gb, t, canales)?;
        // Un nivel de ruido general, que no se usa para nada.
        if gb.bit() {
            gb.lee(8);
        }
        Ok(())
    }

    // ----- Del espectro al sonido -----

    /// Relleno de ruido de una banda: tapa los huecos que deja la
    /// cuantizacion gorda.
    fn ruido(&self, c: usize, sp: &mut [f32; POR_TRAMA], azar: usize, sb: usize) {
        let cambiado = (self.estereo && self.cambiar[sb] != 0) as usize;
        let de = &self.canales[c ^ cambiado];
        let nivel = de.ruido[SUBBAND_TO_POWGRP[sb] as usize];
        if nivel == SIN_RUIDO {
            return;
        }
        // Cuanto mas sube la ganancia, menos ruido.
        let g1 = &de.ganancia[self.ahora][sb];
        let g2 = &de.ganancia[self.ahora ^ 1][sb];
        let base = if g1.n > 0 { 6 - g1.nivel[0] } else { 0 };
        let mut gcv = 0;
        for i in 0..g2.n as usize {
            gcv = gcv.max(base - (g2.nivel[i] - 6));
        }
        for i in 0..g1.n as usize {
            gcv = gcv.max(6 - g1.nivel[i]);
        }
        let grupo = PWC_LEVS[nivel as usize & 15] / (1u32 << gcv.clamp(0, 30)) as f32;
        let ch = &self.canales[c];
        let desde = SUBBAND_TO_QU[sb] as usize + if sb == 0 { 2 } else { 0 };
        for qu in desde..SUBBAND_TO_QU[sb + 1] as usize {
            if ch.bits[qu] <= 0 {
                continue;
            }
            let q = SF_TAB[ch.escala[qu] as usize & 63] * MANT_TAB[ch.bits[qu] as usize & 7] / (1u32 << ch.bits[qu]) as f32 * grupo;
            let a = QU_TO_SPEC_POS[qu] as usize;
            let b = QU_TO_SPEC_POS[qu + 1] as usize;
            for (i, d) in sp[a..b].iter_mut().enumerate() {
                *d += NOISE_TAB[(azar + i) & 0x3FF] * q;
            }
        }
    }

    /// Deshace la cuantizacion: de numeros enteros a lineas de espectro.
    fn espectro(&self, salida: &mut [[f32; POR_TRAMA]; 2], canales: usize) {
        for s in salida.iter_mut().take(canales) {
            s.fill(0.0);
        }
        if self.muda {
            return;
        }
        let mut azar = 0usize;
        for qu in 0..self.usadas as usize {
            azar += (self.canales[0].escala[qu] + self.canales[1].escala[qu]) as usize;
        }
        let mut azar_de = [0usize; BANDAS];
        for a in azar_de[..self.bandas_usadas].iter_mut() {
            *a = azar & 0x3FC;
            azar += 128;
        }
        for c in 0..canales {
            let ch = &self.canales[c];
            for qu in 0..self.usadas as usize {
                if ch.bits[qu] > 0 {
                    let q = SF_TAB[ch.escala[qu] as usize & 63] * MANT_TAB[ch.bits[qu] as usize & 7];
                    for i in QU_TO_SPEC_POS[qu] as usize..QU_TO_SPEC_POS[qu + 1] as usize {
                        salida[c][i] = ch.espectro[i] as f32 * q;
                    }
                }
            }
            for sb in 0..self.bandas_usadas {
                self.ruido(c, &mut salida[c], azar_de[sb], sb);
            }
        }
        if self.estereo {
            let (izq, der) = salida.split_at_mut(1);
            for sb in 0..self.bandas_usadas {
                let r = sb * POR_BANDA..(sb + 1) * POR_BANDA;
                if self.cambiar[sb] != 0 {
                    izq[0][r.clone()].swap_with_slice(&mut der[0][r.clone()]);
                }
                if self.negar[sb] != 0 {
                    for v in der[0][r].iter_mut() {
                        *v = -*v;
                    }
                }
            }
        }
    }

    /// Los tonos de una banda, que se suman a su sonido.
    fn tonos(&mut self, t: &Tablas, c: usize, sb: usize, salida: &mut [f32]) {
        let ahora = self.ahora;
        let antes = self.canales[c].tonos[ahora ^ 1][sb];
        let mut despues = self.canales[c].tonos[ahora][sb];
        // Las envolventes vienen a trozos: se completan con lo pendiente de
        // la trama anterior.
        if despues.pendiente.con_inicio && despues.pendiente.inicio < despues.pendiente.fin {
            despues.actual.con_inicio = true;
            despues.actual.inicio = despues.pendiente.inicio + 32;
        } else if antes.pendiente.con_inicio {
            despues.actual.con_inicio = true;
            despues.actual.inicio = antes.pendiente.inicio;
        } else {
            despues.actual.con_inicio = false;
            despues.actual.inicio = 0;
        }
        if antes.pendiente.con_final && antes.pendiente.fin >= despues.actual.inicio {
            despues.actual.con_final = true;
            despues.actual.fin = antes.pendiente.fin;
        } else if despues.pendiente.con_final {
            despues.actual.con_final = true;
            despues.actual.fin = despues.pendiente.fin + 32;
        } else {
            despues.actual.con_final = false;
            despues.actual.fin = 64;
        }
        self.canales[c].tonos[ahora][sb] = despues;
        // Si lo que se oye de cada mitad no es todo silencio.
        let oye1 = antes.actual.fin >= 32;
        let oye2 = despues.actual.inicio < 32;
        let mut r1 = [0f32; POR_BANDA];
        let mut r2 = [0f32; POR_BANDA];
        if antes.cuantas > 0 && oye1 {
            let s = &self.sintesis[ahora ^ 1];
            ondas(t, s, &antes, &antes.actual, s.invertida[sb] != 0 && c == 1, 128, &mut r1);
        }
        if despues.cuantas > 0 && oye2 {
            let s = &self.sintesis[ahora];
            ondas(t, s, &despues, &despues.actual, s.invertida[sb] != 0 && c == 1, 0, &mut r2);
        }
        // Lo que no trae su propia entrada o salida se funde con una
        // ventana.
        if antes.cuantas > 0 && despues.cuantas > 0 && oye1 && oye2 {
            for i in 0..POR_BANDA {
                r1[i] *= t.hann[128 + i];
                r2[i] *= t.hann[i];
            }
        } else {
            if antes.cuantas > 0 && !antes.actual.con_final {
                for i in 0..POR_BANDA {
                    r1[i] *= t.hann[128 + i];
                }
            }
            if despues.cuantas > 0 && !despues.actual.con_inicio {
                for i in 0..POR_BANDA {
                    r2[i] *= t.hann[i];
                }
            }
        }
        for i in 0..POR_BANDA {
            salida[i] += r1[i] + r2[i];
        }
    }

    /// Del espectro (que se estropea por el camino) a las muestras.
    fn sonido(&mut self, t: &Tablas, canales: usize, espectro: &mut [[f32; POR_TRAMA]; 2], tiempo: &mut [f32; POR_TRAMA], salida: &mut [[f32; POR_TRAMA]; 2]) {
        let ahora = self.ahora;
        for c in 0..canales {
            let mut banda = [0f32; POR_BANDA * 2];
            for sb in 0..self.bandas {
                let r = sb * POR_BANDA..(sb + 1) * POR_BANDA;
                let ch = &self.canales[c];
                let ventana = ((ch.ventana[ahora ^ 1][sb] << 1) + ch.ventana[ahora][sb]) as usize;
                imdct(t, &mut espectro[c][r.clone()], &mut banda, ventana, sb);
                ganancia(t, &banda, &mut self.resto[c][r.clone()], &ch.ganancia[ahora ^ 1][sb], &ch.ganancia[ahora][sb], &mut tiempo[r]);
            }
            // Las bandas que no se usan, a cero (y su solape tambien).
            self.resto[c][self.bandas * POR_BANDA..].fill(0.0);
            tiempo[self.bandas * POR_BANDA..].fill(0.0);
            if self.sintesis[ahora].hay || self.sintesis[ahora ^ 1].hay {
                for sb in 0..self.bandas {
                    if self.canales[c].tonos[ahora][sb].cuantas != 0 || self.canales[c].tonos[ahora ^ 1][sb].cuantas != 0 {
                        self.tonos(t, c, sb, &mut tiempo[sb * POR_BANDA..(sb + 1) * POR_BANDA]);
                    }
                }
            }
            juntar(t, &mut self.banco[c], tiempo, &mut salida[c]);
        }
        // Lo de esta trama pasa a ser «lo de antes».
        self.ahora ^= 1;
    }
}

/// Las lineas de una unidad de cuantizacion: sueltas o en grupos, con signo
/// dentro del codigo o en un bit aparte.
fn lineas(gb: &mut Bits, tab: &[u8], l: &Vlc, salida: &mut [i16]) {
    let (grupo, coefs, bits, con_su_signo) = (tab[0] as usize, tab[1] as usize, tab[2] as u32, tab[3] != 0);
    let n = salida.len();
    let mut pos = 0;
    while pos < n {
        if grupo == 1 || gb.bit() {
            for _ in 0..grupo {
                let mut val = gb.vlc(l) as u32;
                for _ in 0..coefs {
                    let mut cf = (val & ((1 << bits) - 1)) as i32;
                    if con_su_signo {
                        cf = con_signo(cf, bits);
                    } else if cf != 0 && gb.bit() {
                        cf = -cf;
                    }
                    if pos < n {
                        salida[pos] = cf as i16;
                    }
                    pos += 1;
                    val >>= bits;
                }
            }
        } else {
            // Grupo entero a cero.
            pos += grupo * coefs;
        }
    }
}

/// Un grupo de senos de una banda, sobre 128 muestras.
fn ondas(t: &Tablas, s: &Sintesis, w: &Ondas, env: &Envolvente, invertir: bool, zona: i32, salida: &mut [f32; POR_BANDA]) {
    for k in 0..w.cuantas as usize {
        let o = &s.ondas[(w.primera + k).min(47)];
        let amp = t.amp[o.amp as usize & 63];
        let paso = o.frec;
        let mut pos = ((((o.fase & 0x1F) << 6) - (zona ^ 128) * paso) & 2047) as usize;
        for v in salida.iter_mut() {
            *v += t.seno[pos] * amp;
            pos = (pos + paso as usize) & 2047;
        }
    }
    if invertir {
        for v in salida.iter_mut() {
            *v = -*v;
        }
    }
    // Entrada brusca, si la hay.
    if env.con_inicio {
        let pos = (env.inicio << 2) - zona;
        if pos > 0 && pos <= 128 {
            let pos = pos as usize;
            salida[..pos].fill(0.0);
            if !env.con_final || env.inicio != env.fin {
                for k in 0..4 {
                    if pos + k < POR_BANDA {
                        salida[pos + k] *= t.hann[k * 32];
                    }
                }
            }
        }
    }
    // Y salida brusca.
    if env.con_final {
        let pos = ((env.fin + 1) << 2) - zona;
        if pos > 0 && pos <= 128 {
            let pos = pos as usize;
            for k in 0..4 {
                salida[pos - 4 + k] *= t.hann[96 - k * 32];
            }
            salida[pos..].fill(0.0);
        }
    }
}

/// De 128 lineas de espectro a 256 muestras, ya con su ventana. Las bandas
/// impares llevan el espectro del reves.
fn imdct(t: &Tablas, entrada: &mut [f32], salida: &mut [f32; POR_BANDA * 2], ventana: usize, sb: usize) {
    if sb & 1 != 0 {
        entrada.reverse();
    }
    let mut media = [0f32; POR_BANDA];
    for (k, m) in media.iter_mut().enumerate() {
        let fila = &t.imdct[k * POR_BANDA..(k + 1) * POR_BANDA];
        let mut suma = 0f32;
        for j in 0..POR_BANDA {
            suma += fila[j] * entrada[j];
        }
        *m = suma;
    }
    // Lo que falta sale por simetria.
    for i in 0..64 {
        salida[i] = -media[63 - i];
        salida[255 - i] = media[64 + i];
    }
    salida[64..192].copy_from_slice(&media);
    // Primera mitad: ventana corta (de la trama anterior) o larga.
    if ventana & 2 != 0 {
        salida[..32].fill(0.0);
        for i in 0..64 {
            salida[32 + i] *= t.seno64[i];
        }
    } else {
        for i in 0..128 {
            salida[i] *= t.seno128[i];
        }
    }
    // Segunda mitad.
    if ventana & 1 != 0 {
        for i in 0..64 {
            salida[160 + i] *= t.seno64[63 - i];
        }
        salida[224..].fill(0.0);
    } else {
        for i in 0..128 {
            salida[128 + i] *= t.seno128[127 - i];
        }
    }
}

/// Suma la primera mitad de la banda con lo que quedo de la trama anterior
/// y le aplica la curva de ganancia. La segunda mitad se guarda.
fn ganancia(t: &Tablas, entrada: &[f32; POR_BANDA * 2], resto: &mut [f32], ahora: &Ganancia, luego: &Ganancia, salida: &mut [f32]) {
    let escala = if luego.n > 0 { t.nivel[luego.nivel[0] as usize & 15] } else { 1.0 };
    let mut pos = 0usize;
    for i in 0..ahora.n as usize {
        let hasta = ((ahora.sitio[i] as usize) << 2).min(POR_BANDA);
        let mut nivel = t.nivel[ahora.nivel[i] as usize & 15];
        let siguiente = if i + 1 < ahora.n as usize { ahora.nivel[i + 1] } else { 6 };
        let paso = t.paso[(siguiente - ahora.nivel[i] + 15).clamp(0, 30) as usize];
        // Nivel fijo hasta el punto...
        while pos < hasta {
            salida[pos] = (entrada[pos] * escala + resto[pos]) * nivel;
            pos += 1;
        }
        // ...y cuatro muestras para pasar al siguiente.
        while pos < (hasta + 4).min(POR_BANDA) {
            salida[pos] = (entrada[pos] * escala + resto[pos]) * nivel;
            nivel *= paso;
            pos += 1;
        }
    }
    while pos < POR_BANDA {
        salida[pos] = entrada[pos] * escala + resto[pos];
        pos += 1;
    }
    resto.copy_from_slice(&entrada[POR_BANDA..]);
}

/// El banco de filtros: de 16 bandas de 128 muestras a 2048 muestras.
fn juntar(t: &Tablas, b: &mut Banco, entrada: &[f32; POR_TRAMA], salida: &mut [f32; POR_TRAMA]) {
    salida.fill(0.0);
    for s in 0..POR_BANDA {
        // Una muestra de cada banda, pasadas por una transformada de 16.
        let mut una = [0f32; BANDAS];
        for (sb, u) in una.iter_mut().enumerate() {
            *u = entrada[sb * POR_BANDA + s];
        }
        let mut tr = [0f32; BANDAS];
        for (k, v) in tr.iter_mut().enumerate() {
            let fila = &t.ipqf[k * BANDAS..(k + 1) * BANDAS];
            let mut suma = 0f32;
            for j in 0..BANDAS {
                suma += fila[j] * una[j];
            }
            *v = suma;
        }
        for i in 0..8 {
            b.buf1[b.pos][i] = tr[i + 8];
            b.buf2[b.pos][i] = tr[7 - i];
        }
        // Y el filtro, sobre las 24 ultimas.
        let mut ahora = b.pos;
        let mut luego = (ahora + 1) % 24;
        let o = &mut salida[s * 16..s * 16 + 16];
        for k in 0..12 {
            let c1 = &IPQF_COEFFS1[k * 16..k * 16 + 16];
            let c2 = &IPQF_COEFFS2[k * 16..k * 16 + 16];
            for i in 0..8 {
                o[i] += b.buf1[ahora][i] * c1[i] + b.buf2[luego][i] * c2[i];
                o[i + 8] += b.buf1[ahora][7 - i] * c1[i + 8] + b.buf2[luego][7 - i] * c2[i + 8];
            }
            ahora = (luego + 1) % 24;
            luego = (ahora + 1) % 24;
        }
        b.pos = (b.pos + 23) % 24;
    }
}

// ---------------------------------------------------------------------
// El descodificador
// ---------------------------------------------------------------------

/// Descodificador de un flujo ATRAC3plus de uno o dos canales.
pub struct At3p {
    canales: usize,
    unidad: Box<Unidad>,
    espectro: Box<[[f32; POR_TRAMA]; 2]>,
    tiempo: Box<[f32; POR_TRAMA]>,
}

impl At3p {
    /// `canales` es 1 o 2.
    pub fn nuevo(canales: usize) -> At3p {
        At3p { canales: canales.clamp(1, 2), unidad: Box::new(Unidad::nueva()), espectro: Box::new([[0.0; POR_TRAMA]; 2]), tiempo: Box::new([0.0; POR_TRAMA]) }
    }

    /// Olvida lo anterior: para empezar por otra trama que no es la
    /// siguiente.
    pub fn reiniciar(&mut self) {
        self.unidad = Box::new(Unidad::nueva());
    }

    /// Descodifica una trama: 2048 muestras por canal, en unidades de 16
    /// bits (sin recortar). Si la trama esta rota no escribe nada.
    pub fn trama(&mut self, datos: &[u8], salida: &mut [[f32; POR_TRAMA]; 2]) -> Result<(), Rota> {
        let t = tablas();
        let mut gb = Bits { d: datos, pos: 0 };
        if gb.bit() {
            return Err(Rota("no empieza por cero"));
        }
        let mut hechas = 0;
        while gb.quedan() >= 2 {
            let tipo = gb.lee(2);
            if tipo == 3 {
                break;
            }
            if tipo == 2 {
                return Err(Rota("unidad de extension (sin hacer)"));
            }
            if hechas > 0 || tipo as usize != self.canales - 1 {
                return Err(Rota("la trama no es de los canales que dice el fichero"));
            }
            self.unidad.estereo = tipo == 1;
            self.unidad.leer(&mut gb, t, self.canales)?;
            self.unidad.espectro(&mut self.espectro, self.canales);
            self.unidad.sonido(t, self.canales, &mut self.espectro, &mut self.tiempo, salida);
            hechas += 1;
        }
        if hechas == 0 {
            return Err(Rota("trama vacia"));
        }
        Ok(())
    }
}

/// Para las pruebas: el codigo (y su largo) con el que se escribe `simbolo`
/// en el libro de espectro numero `tabla`.
#[cfg(test)]
pub(crate) fn codigo_de_espectro(tabla: usize, simbolo: u8) -> (u32, u32) {
    let l = &tablas().espectro[tabla];
    let i = l.tabla.iter().position(|e| (*e & 255) as u8 == simbolo).expect("el simbolo esta en el libro");
    let largo = (l.tabla[i] >> 8) as u32;
    ((i >> (l.bits - largo)) as u32, largo)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn los_libros_de_codigos_salen_enteros() {
        let t = tablas();
        assert_eq!((t.wl.len(), t.sf.len(), t.ct.len(), t.espectro.len(), t.ganancia.len(), t.tono.len()), (4, 8, 4, 112, 11, 7));
        // Las mismas casillas que reserva FFmpeg para todos los libros
        // (contando las tablas de espectro repetidas una sola vez).
        let mut total = 0;
        for l in t.wl.iter().chain(&t.sf).chain(&t.ct).chain(&t.ganancia).chain(&t.tono) {
            total += l.tabla.len();
        }
        for (i, l) in t.espectro.iter().enumerate() {
            if SPECTRA_CBS[i * 12] >= 0 {
                total += l.tabla.len();
            }
        }
        assert_eq!(total, 154276);
        // Ningun libro tiene huecos: toda tirada de bits es un codigo.
        for l in t.wl.iter().chain(&t.sf).chain(&t.ct).chain(&t.espectro).chain(&t.ganancia).chain(&t.tono) {
            assert!(l.tabla.iter().all(|e| (*e >> 8) as u32 >= 1 && (*e >> 8) as u32 <= l.bits));
        }
    }

    #[test]
    fn los_bits_se_leen_del_mas_alto_al_mas_bajo() {
        let mut gb = Bits { d: &[0b1011_0010, 0xFF], pos: 0 };
        assert_eq!((gb.lee(1), gb.lee(3), gb.lee(0), gb.lee(6)), (1, 3, 0, 0b001011));
        assert_eq!(gb.quedan(), 6);
        // Pasado el final, ceros.
        assert_eq!(gb.lee(10), 0b1111110000);
        assert_eq!(con_signo(0b1111, 4), -1);
        assert_eq!((log2(0), log2(1), log2(15), log2(16)), (0, 0, 3, 4));
    }

    /// Una linea sola en una banda da, en el tiempo, la onda de esa linea:
    /// la transformada y su ventana estan bien puestas si dos tramas
    /// seguidas con la misma linea se suman a amplitud constante.
    #[test]
    fn la_imdct_solapada_reconstruye() {
        let t = tablas();
        let mut resto = [0f32; POR_BANDA];
        let mut salida = [0f32; POR_BANDA];
        let nada = Ganancia::default();
        let mut picos = Vec::new();
        for _ in 0..3 {
            let mut esp = [0f32; POR_BANDA];
            esp[10] = 1000.0;
            let mut banda = [0f32; POR_BANDA * 2];
            imdct(t, &mut esp, &mut banda, 0, 0);
            ganancia(t, &banda, &mut resto, &nada, &nada, &mut salida);
            picos.push(salida.iter().fold(0f32, |a, v| a.max(v.abs())));
        }
        // La primera trama no tiene con que solaparse; las demas, si.
        assert!(picos[1] > 900.0 && picos[1] < 1100.0, "{picos:?}");
        assert!((picos[1] - picos[2]).abs() < 150.0, "{picos:?}");
    }
}
