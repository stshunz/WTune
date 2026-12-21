//! AHX (`.ahx`, `.thx`) y HVL (`.hvl`): la musica «SID» del Amiga.
//!
//! AHX lo hizo Dexter/Abyss para sonar como un C64 en un Amiga: en vez de
//! muestras, cuatro osciladores (triangulo, sierra, cuadrada y ruido) con un
//! filtro y una «lista de ejecucion» por instrumento que cambia la onda, el
//! tono y el filtro cuadro a cuadro. HVL es lo mismo ampliado por
//! HivelyTracker: hasta 16 canales, panoramica y modulacion en anillo.
//!
//! El fichero: `THX` (AHX) o `HVL`, la version, el sitio del nombre, cuantas
//! posiciones, el reinicio, el largo de pista, cuantas pistas e instrumentos
//! y cuantas subcanciones; detras, la tabla de subcanciones, la lista de
//! posiciones (una pista y un transporte por canal), las pistas, los
//! instrumentos con su lista de ejecucion, y los nombres.
//!
//! Esto va paso a paso con el reproductor de HivelyTracker (`hvl_replay.c` y
//! `hvl_tables.c`), que es la documentacion del formato: las mismas tablas de
//! periodos y de vibrato, la misma envolvente, los mismos efectos y la misma
//! mezcla. Lo unico que no sale igual byte a byte es el arranque del filtro:
//! el original trae una tabla con el estado inicial del filtro para cada
//! bloque, y aqui ese estado se saca haciendo pasar el bloque por el filtro
//! unas cuantas veces hasta que se asienta, que es lo mismo a lo que llega
//! esa tabla (un filtro estable repitiendo una onda periodica).

use crate::{Cancion, Ficha, Fallo, HZ};
use std::sync::OnceLock;

/// El reloj del Paula de un Amiga PAL.
const RELOJ: f64 = 3_546_895.0;

/// Cuantos canales admite un HVL.
const MAX_CANALES: usize = 16;

/// Lo que mide la onda de una voz: 640 muestras y una copia de la primera
/// para no salirse al dar la vuelta.
const LARGO_VOZ: usize = 0x280;

/// Lo que ocupa un juego de ondas entero: triangulos (252), sierras (252),
/// cuadradas (4096) y ruido (1920).
const TAM_JUEGO: usize = 0xfc + 0xfc + 0x80 * 0x20 + 0x280 * 3;
const O_TRIANGULO: usize = 0;
const O_SIERRA: usize = 0xfc;
const O_CUADRADA: usize = 0xfc * 2;
const O_RUIDO: usize = 0xfc * 2 + 0x80 * 0x20;

/// Cuantos juegos hay: la posicion del filtro va de 1 a 63 y la 32 es el
/// juego sin filtrar.
const JUEGOS: usize = 63;
const SIN_FILTRO: usize = 31;

/// A donde empieza cada largo de onda dentro del bloque de triangulos o de
/// sierras: 4 * (2^n - 1).
const COMIENZOS: [usize; 6] = [0, 4, 12, 28, 60, 124];

/// Los periodos de las cinco octavas, tal cual los del Amiga.
const PERIODOS: [i32; 61] = [
    0x0000, 0x0D60, 0x0CA0, 0x0BE8, 0x0B40, 0x0A98, 0x0A00, 0x0970, 0x08E8, 0x0868, 0x07F0, 0x0780, 0x0714, 0x06B0,
    0x0650, 0x05F4, 0x05A0, 0x054C, 0x0500, 0x04B8, 0x0474, 0x0434, 0x03F8, 0x03C0, 0x038A, 0x0358, 0x0328, 0x02FA,
    0x02D0, 0x02A6, 0x0280, 0x025C, 0x023A, 0x021A, 0x01FC, 0x01E0, 0x01C5, 0x01AC, 0x0194, 0x017D, 0x0168, 0x0153,
    0x0140, 0x012E, 0x011D, 0x010D, 0x00FE, 0x00F0, 0x00E2, 0x00D6, 0x00CA, 0x00BE, 0x00B4, 0x00AA, 0x00A0, 0x0097,
    0x008F, 0x0087, 0x007F, 0x0078, 0x0071,
];

/// Media onda de seno para el vibrato (la otra media es la misma en negativo).
const VIBRATO: [i32; 64] = [
    0, 24, 49, 74, 97, 120, 141, 161, 180, 197, 212, 224, 235, 244, 250, 253, 255, 253, 250, 244, 235, 224, 212, 197,
    180, 161, 141, 120, 97, 74, 49, 24, 0, -24, -49, -74, -97, -120, -141, -161, -180, -197, -212, -224, -235, -244,
    -250, -253, -255, -253, -250, -244, -235, -224, -212, -197, -180, -161, -141, -120, -97, -74, -49, -24,
];

/// La panoramica de salida de un AHX, por ajuste de estereo (0 a 4).
const PAN_IZQ: [i32; 5] = [128, 96, 64, 32, 0];
const PAN_DER: [i32; 5] = [128, 160, 193, 225, 255];
/// Y la ganancia de mezcla que lleva cada uno, en tantos por ciento.
const GANANCIAS: [i32; 5] = [71, 72, 76, 85, 100];

/// Los largos de los 45 bloques de un juego de ondas, para filtrarlos: seis
/// triangulos, seis sierras, treinta y dos cuadradas y el ruido.
fn largos_de_bloque() -> [usize; 45] {
    let mut v = [0usize; 45];
    for i in 0..6 {
        v[i] = 4 << i;
        v[6 + i] = 4 << i;
    }
    for i in 0..32 {
        v[12 + i] = 0x80;
    }
    v[44] = 0x280 * 3;
    v
}

/// Las ondas: el juego sin filtrar y los 62 filtrados (31 pasa-altos y 31
/// pasa-bajos), uno detras de otro.
pub struct Ondas {
    datos: Vec<i8>,
}

impl Ondas {
    /// Un trozo de onda de un juego: `filtro` es la posicion del filtro
    /// (1 a 63) y `donde` el sitio dentro del juego.
    fn trozo(&self, filtro: i32, donde: usize) -> usize {
        let juego = (filtro.clamp(1, 63) - 1) as usize;
        juego * TAM_JUEGO + donde
    }

    fn dato(&self, i: usize) -> i8 {
        self.datos.get(i).copied().unwrap_or(0)
    }
}

/// Las tablas se calculan una vez para todo el programa: son 400 KB.
fn ondas() -> &'static Ondas {
    static TABLAS: OnceLock<Ondas> = OnceLock::new();
    TABLAS.get_or_init(generar_ondas)
}

/// La sierra de `largo` muestras: de -128 a 127 en pasos iguales.
fn sierra(largo: usize, salida: &mut [i8]) {
    let paso = 256 / (largo as i32 - 1);
    let mut val = -128i32;
    for s in salida.iter_mut().take(largo) {
        *s = val as i8;
        val += paso;
    }
}

/// El triangulo de `largo` muestras: sube hasta el pico, baja, y la segunda
/// mitad es la primera cambiada de signo.
fn triangulo(largo: usize, salida: &mut [i8]) {
    let d5 = largo / 4;
    let d1 = 128 / d5 as i32;
    let mut i = 0usize;
    let mut val = 0i32;
    for _ in 0..d5 {
        salida[i] = val as i8;
        i += 1;
        val += d1;
    }
    salida[i] = 0x7f;
    i += 1;
    if d5 != 1 {
        val = 128;
        for _ in 0..d5 - 1 {
            val -= d1;
            salida[i] = val as i8;
            i += 1;
        }
    }
    // Y la otra mitad: lo de antes al reves de signo, con el 0x7f pasado a
    // 0x80 (que es el -128, el otro extremo).
    let desde = i - 2 * d5;
    for k in 0..2 * d5 {
        let c = salida[desde + k];
        salida[i] = if c == 0x7f { -128 } else { -c };
        i += 1;
    }
}

/// Las 32 cuadradas, de la mas estrecha a la mas ancha, de 128 muestras cada
/// una.
fn cuadradas(salida: &mut [i8]) {
    let mut i = 0usize;
    for n in 1..=32usize {
        for _ in 0..(0x40 - n) * 2 {
            salida[i] = -128;
            i += 1;
        }
        for _ in 0..n * 2 {
            salida[i] = 0x7f;
            i += 1;
        }
    }
}

/// El ruido blanco, con el generador de siempre.
fn ruido(salida: &mut [i8]) {
    let mut ays: u32 = 0x4159_5321;
    for s in salida.iter_mut() {
        let mut v = (ays & 0xff) as i8;
        if ays & 0x100 != 0 {
            v = 0x7f;
            if ays & 0x8000 != 0 {
                v = -128;
            }
        }
        *s = v;
        ays = ays.rotate_right(5);
        ays = (ays & 0xffff_ff00) | ((ays & 0xff) ^ 0x9a);
        let mut bx = ays as u16;
        ays = ays.rotate_left(2);
        let ax = ays as u16;
        bx = bx.wrapping_add(ax);
        let ax = ax ^ bx;
        ays = (ays & 0xffff_0000) | ax as u32;
        ays = ays.rotate_right(3);
    }
}

/// El filtro de dos polos del AHX: deja el estado como lo deja el original.
fn recorta(v: i32) -> i32 {
    // Se recorta la parte entera (de 16 bits para arriba) a lo que cabe en
    // un byte con signo.
    if v > 127 * 65536 {
        127 * 65536
    } else if v < -128 * 65536 {
        -128 * 65536
    } else {
        v
    }
}

/// Pasa un bloque por el filtro y deja la salida pasa-alto y la pasa-bajo.
///
/// El estado de arranque se saca repasando el bloque varias veces: asi la
/// onda filtrada sale periodica, que es a lo que llega la tabla del original.
fn filtrar(entrada: &[i8], freq: i32, alto: &mut [i8], bajo: &mut [i8]) {
    let (mut mid, mut low) = (0i32, 0i32);
    for vuelta in 0..5 {
        for (n, x) in entrada.iter().enumerate() {
            let dentro = (*x as i32) << 16;
            let high = recorta(dentro - mid - low);
            mid = recorta(mid + (high >> 8) * freq);
            low = recorta(low + (mid >> 8) * freq);
            if vuelta == 4 {
                alto[n] = (high >> 16) as i8;
                bajo[n] = (low >> 16) as i8;
            }
        }
    }
}

fn generar_ondas() -> Ondas {
    let mut datos = vec![0i8; JUEGOS * TAM_JUEGO];
    // El juego sin filtrar.
    let base = SIN_FILTRO * TAM_JUEGO;
    for n in 0..6usize {
        let largo = 4 << n;
        let mut tmp = vec![0i8; largo];
        triangulo(largo, &mut tmp);
        datos[base + O_TRIANGULO + COMIENZOS[n]..base + O_TRIANGULO + COMIENZOS[n] + largo].copy_from_slice(&tmp);
        let mut tmp = vec![0i8; largo];
        sierra(largo, &mut tmp);
        datos[base + O_SIERRA + COMIENZOS[n]..base + O_SIERRA + COMIENZOS[n] + largo].copy_from_slice(&tmp);
    }
    {
        let mut tmp = vec![0i8; 0x80 * 0x20];
        cuadradas(&mut tmp);
        datos[base + O_CUADRADA..base + O_CUADRADA + tmp.len()].copy_from_slice(&tmp);
    }
    {
        let mut tmp = vec![0i8; 0x280 * 3];
        ruido(&mut tmp);
        datos[base + O_RUIDO..base + O_RUIDO + tmp.len()].copy_from_slice(&tmp);
    }
    // Y los filtrados: 31 cortes, cada uno con su pasa-altos y su pasa-bajos.
    let largos = largos_de_bloque();
    let fuente: Vec<i8> = datos[base..base + TAM_JUEGO].to_vec();
    for (t, juego_alto) in (0..31usize).map(|t| (t, t)) {
        let freq = 25 + 9 * t as i32;
        let juego_bajo = 32 + juego_alto;
        let mut donde = 0usize;
        for &largo in largos.iter() {
            let mut alto = vec![0i8; largo];
            let mut bajo = vec![0i8; largo];
            filtrar(&fuente[donde..donde + largo], freq, &mut alto, &mut bajo);
            let a = juego_alto * TAM_JUEGO + donde;
            let b = juego_bajo * TAM_JUEGO + donde;
            datos[a..a + largo].copy_from_slice(&alto);
            datos[b..b + largo].copy_from_slice(&bajo);
            donde += largo;
        }
    }
    Ondas { datos }
}

/// Un paso de una lista de ejecucion de un instrumento.
#[derive(Clone, Copy, Default)]
struct PasoLista {
    fx: [u8; 2],
    param: [u8; 2],
    onda: u8,
    fijo: bool,
    nota: u8,
}

/// Un instrumento: la envolvente, el filtro, la cuadrada, el vibrato y su
/// lista de ejecucion.
#[derive(Clone, Default)]
struct Instrumento {
    volumen: i32,
    largo_onda: i32,
    filtro_velocidad: i32,
    ataque_marcos: i32,
    ataque_vol: i32,
    caida_marcos: i32,
    caida_vol: i32,
    sostenido_marcos: i32,
    suelta_marcos: i32,
    suelta_vol: i32,
    filtro_bajo: i32,
    filtro_alto: i32,
    vibrato_retardo: i32,
    vibrato_prof: i32,
    vibrato_vel: i32,
    corte_duro: i32,
    corte_duro_suelta: i32,
    cuadrada_baja: i32,
    cuadrada_alta: i32,
    cuadrada_vel: i32,
    lista_vel: i32,
    lista: Vec<PasoLista>,
    nombre: String,
}

/// Un paso de una pista: nota, instrumento y dos efectos.
#[derive(Clone, Copy, Default)]
struct Paso {
    nota: u8,
    instrumento: u8,
    fx: [u8; 2],
    param: [u8; 2],
}

/// De donde sale la onda que suena.
#[derive(Clone, Copy, PartialEq)]
enum Fuente {
    Nada,
    /// Un sitio dentro de las tablas de ondas.
    Tabla(usize),
    /// La cuadrada que la voz se arma cada cuadro.
    Cuadrada,
}

#[derive(Clone)]
struct Voz {
    encendida: bool,
    transporte: i32,
    transporte_siguiente: i32,
    instrumento: usize,
    nota_pista: i32,
    // envolvente
    adsr_volumen: i32,
    a_marcos: i32,
    a_volumen: i32,
    d_marcos: i32,
    d_volumen: i32,
    s_marcos: i32,
    r_marcos: i32,
    r_volumen: i32,
    // volumenes
    nota_volumen_max: i32,
    lista_subvolumen: i32,
    pista_volumen: i32,
    audio_volumen: i32,
    // tono
    instr_periodo: i32,
    audio_periodo: i32,
    periodo_desliz_vel: i32,
    periodo_desliz: i32,
    periodo_desliz_tope: i32,
    periodo_desliz_on: bool,
    periodo_desliz_con_tope: bool,
    plantar_periodo: bool,
    nota_fija: bool,
    transporte_forzado: i32,
    // lista de ejecucion
    lista_actual: usize,
    lista_vel: i32,
    lista_espera: i32,
    lista_desliz_vel: i32,
    lista_desliz: i32,
    lista_desliz_on: bool,
    // onda
    onda: i32,
    onda_nueva: bool,
    largo_onda: i32,
    buffer: Vec<i8>,
    fuente: Fuente,
    // cuadrada
    cuadrada_on: bool,
    cuadrada_init: bool,
    cuadrada_espera: i32,
    cuadrada_baja: i32,
    cuadrada_alta: i32,
    cuadrada_pos: i32,
    cuadrada_signo: i32,
    cuadrada_entrando: bool,
    plantar_cuadrada: bool,
    saltar_cuadrada: i32,
    cuadrada_tmp: Vec<i8>,
    // filtro
    filtro_on: bool,
    filtro_init: bool,
    filtro_espera: i32,
    filtro_velocidad: i32,
    filtro_bajo: i32,
    filtro_alto: i32,
    filtro_pos: i32,
    filtro_signo: i32,
    filtro_entrando: bool,
    saltar_filtro: i32,
    // vibrato
    vibrato_actual: i32,
    vibrato_retardo: i32,
    vibrato_prof: i32,
    vibrato_vel: i32,
    vibrato_periodo: i32,
    // corte
    corte_duro: i32,
    corte_duro_suelta: bool,
    corte_duro_marcos: i32,
    corte_on: bool,
    corte_espera: i32,
    retardo_on: bool,
    retardo_espera: i32,
    // volumen que sube y baja
    vol_sube: i32,
    vol_baja: i32,
    // anillo
    anillo_onda: i32,
    anillo_onda_nueva: bool,
    anillo_plantar: bool,
    anillo_fijo: bool,
    anillo_base: i32,
    anillo_periodo: i32,
    anillo_buffer: Vec<i8>,
    anillo_fuente: Fuente,
    anillo_suena: bool,
    anillo_delta: u32,
    anillo_pos: u32,
    // mezcla
    pos: u32,
    delta: u32,
    volumen_voz: i32,
    pan: i32,
    pan_puesto: i32,
    pan_izq: i32,
    pan_der: i32,
}

impl Default for Voz {
    fn default() -> Voz {
        Voz {
            encendida: true,
            transporte: 0,
            transporte_siguiente: 0,
            instrumento: 0,
            nota_pista: 0,
            adsr_volumen: 0,
            a_marcos: 0,
            a_volumen: 0,
            d_marcos: 0,
            d_volumen: 0,
            s_marcos: 0,
            r_marcos: 0,
            r_volumen: 0,
            nota_volumen_max: 0,
            lista_subvolumen: 0x40,
            pista_volumen: 0x40,
            audio_volumen: 0,
            instr_periodo: 0,
            audio_periodo: 0,
            periodo_desliz_vel: 0,
            periodo_desliz: 0,
            periodo_desliz_tope: 0,
            periodo_desliz_on: false,
            periodo_desliz_con_tope: false,
            plantar_periodo: false,
            nota_fija: false,
            transporte_forzado: 1000,
            lista_actual: 0,
            lista_vel: 0,
            lista_espera: 0,
            lista_desliz_vel: 0,
            lista_desliz: 0,
            lista_desliz_on: false,
            onda: 0,
            onda_nueva: false,
            largo_onda: 0,
            buffer: vec![0; LARGO_VOZ + 1],
            fuente: Fuente::Nada,
            cuadrada_on: false,
            cuadrada_init: false,
            cuadrada_espera: 0,
            cuadrada_baja: 0,
            cuadrada_alta: 0,
            cuadrada_pos: 0,
            cuadrada_signo: 0,
            cuadrada_entrando: false,
            plantar_cuadrada: false,
            saltar_cuadrada: 0,
            cuadrada_tmp: vec![0; 0x80],
            filtro_on: false,
            filtro_init: false,
            filtro_espera: 0,
            filtro_velocidad: 0,
            filtro_bajo: 1,
            filtro_alto: 31,
            filtro_pos: 32,
            filtro_signo: 0,
            filtro_entrando: false,
            saltar_filtro: 0,
            vibrato_actual: 0,
            vibrato_retardo: 0,
            vibrato_prof: 0,
            vibrato_vel: 0,
            vibrato_periodo: 0,
            corte_duro: 0,
            corte_duro_suelta: false,
            corte_duro_marcos: 0,
            corte_on: false,
            corte_espera: 0,
            retardo_on: false,
            retardo_espera: 0,
            vol_sube: 0,
            vol_baja: 0,
            anillo_onda: 0,
            anillo_onda_nueva: false,
            anillo_plantar: false,
            anillo_fijo: false,
            anillo_base: 0,
            anillo_periodo: 0,
            anillo_buffer: vec![0; LARGO_VOZ + 1],
            anillo_fuente: Fuente::Nada,
            anillo_suena: false,
            anillo_delta: 1,
            anillo_pos: 0,
            pos: 0,
            delta: 1,
            volumen_voz: 0,
            pan: 128,
            pan_puesto: 128,
            pan_izq: 128,
            pan_der: 128,
        }
    }
}

/// La panoramica de 0 a 255 pasada a los dos multiplicadores, con un cuarto
/// de seno (la ley de siempre, para que no baje el volumen en el centro).
fn pan_a_lados(pan: i32) -> (i32, i32) {
    let i = pan.clamp(0, 255) as f64;
    let d = (std::f64::consts::PI / 2.0) / 256.0;
    let izq = if pan >= 255 { 0 } else { ((std::f64::consts::PI / 2.0 + i * d).sin() * 255.0) as i32 };
    let der = if pan <= 0 { 0 } else { ((i * d).sin() * 255.0) as i32 };
    (izq.clamp(0, 255), der.clamp(0, 255))
}

pub struct Ahx {
    ficha: Ficha,
    // lo que trae el fichero
    version: u8,
    canales: usize,
    posiciones: Vec<Vec<(u8, i8)>>,
    pistas: Vec<Vec<Paso>>,
    instrumentos: Vec<Instrumento>,
    subcanciones: Vec<u16>,
    largo_pista: usize,
    reinicio: usize,
    multiplicador: i32,
    ganancia: i32,
    estereo: usize,
    // estado
    voces: Vec<Voz>,
    pos_nr: usize,
    nota_nr: usize,
    tempo: i32,
    espera_marcos: i32,
    nueva_posicion: bool,
    salto: usize,
    salto_nota: usize,
    corte_patron: bool,
    fin: bool,
    subcancion: u32,
    // sonido pendiente del cuadro
    pendientes: usize,
    ruido_azar: u32,
    hechas: u64,
    acabada: bool,
}

impl Ahx {
    pub fn es_ahx(d: &[u8]) -> bool {
        d.len() > 16 && ((&d[..3] == b"THX" && d[3] < 3) || (&d[..3] == b"HVL" && d[3] < 2))
    }

    pub fn abrir(d: &[u8]) -> Result<Ahx, Fallo> {
        if !Self::es_ahx(d) {
            return Err(Fallo::Desconocido);
        }
        let es_hvl = &d[..3] == b"HVL";
        let roto = |que: &str| Fallo::Roto(format!("este {} esta estropeado: {que}", if es_hvl { "HVL" } else { "AHX" }));
        let version = d[3];
        let nombre_en = ((d[4] as usize) << 8) | d[5] as usize;
        let sin_pista_cero = d[6] & 0x80 != 0;
        let multiplicador = ((d[6] >> 5) & 3) as i32 + 1;
        let posn = (((d[6] & 0x0f) as usize) << 8) | d[7] as usize;
        let (reinicio, canales) = if es_hvl {
            ((((d[8] & 3) as usize) << 8) | d[9] as usize, (d[8] >> 2) as usize + 4)
        } else {
            (((d[8] as usize) << 8) | d[9] as usize, 4)
        };
        let largo_pista = d[10] as usize;
        let pistas_n = d[11] as usize + 1;
        let instrumentos_n = d[12] as usize;
        let subcanciones_n = d[13] as usize;
        if posn > 1000 || largo_pista > 64 || instrumentos_n > 64 || canales > MAX_CANALES || largo_pista == 0 {
            return Err(roto("dice unos tamanos que no pueden ser"));
        }
        let ganancia = if es_hvl {
            if d.len() < 16 {
                return Err(roto("le falta la cabecera"));
            }
            (d[14] as i32) * 256 / 100
        } else {
            GANANCIAS[0] * 256 / 100
        };
        let estereo = if es_hvl { (d[15] as usize).min(4) } else { 0 };
        let mut p = if es_hvl { 16 } else { 14 };
        // La tabla de subcanciones.
        let mut subcanciones = Vec::with_capacity(subcanciones_n + 1);
        subcanciones.push(0u16);
        for _ in 0..subcanciones_n {
            if p + 1 >= d.len() {
                return Err(roto("la tabla de subcanciones no cabe"));
            }
            let v = ((d[p] as u16) << 8) | d[p + 1] as u16;
            subcanciones.push(if !es_hvl && v as usize >= posn { 0 } else { v });
            p += 2;
        }
        // La lista de posiciones.
        let mut posiciones = Vec::with_capacity(posn);
        for _ in 0..posn {
            let mut fila = Vec::with_capacity(canales);
            for _ in 0..canales {
                if p + 1 >= d.len() {
                    return Err(roto("la lista de posiciones no cabe"));
                }
                fila.push((d[p], d[p + 1] as i8));
                p += 2;
            }
            posiciones.push(fila);
        }
        // Las pistas.
        let mut pistas = Vec::with_capacity(pistas_n);
        for n in 0..pistas_n {
            let mut pista = vec![Paso::default(); largo_pista];
            if n == 0 && sin_pista_cero {
                pistas.push(pista);
                continue;
            }
            for paso in pista.iter_mut() {
                if es_hvl {
                    if p >= d.len() {
                        return Err(roto("las pistas no caben"));
                    }
                    if d[p] == 0x3f {
                        p += 1;
                        continue;
                    }
                    if p + 4 >= d.len() {
                        return Err(roto("las pistas no caben"));
                    }
                    paso.nota = d[p];
                    paso.instrumento = d[p + 1];
                    paso.fx[0] = d[p + 2] >> 4;
                    paso.fx[1] = d[p + 2] & 0x0f;
                    paso.param[0] = d[p + 3];
                    paso.param[1] = d[p + 4];
                    p += 5;
                } else {
                    if p + 2 >= d.len() {
                        return Err(roto("las pistas no caben"));
                    }
                    paso.nota = (d[p] >> 2) & 0x3f;
                    paso.instrumento = ((d[p] & 0x3) << 4) | (d[p + 1] >> 4);
                    paso.fx[0] = d[p + 1] & 0x0f;
                    paso.param[0] = d[p + 2];
                    p += 3;
                }
            }
            pistas.push(pista);
        }
        // Los instrumentos, con su lista de ejecucion detras de cada uno.
        let mut instrumentos = Vec::with_capacity(instrumentos_n);
        for _ in 0..instrumentos_n {
            if p + 21 >= d.len() {
                return Err(roto("los instrumentos no caben"));
            }
            let b = &d[p..p + 22];
            let mut ins = Instrumento {
                volumen: b[0] as i32,
                // El largo de onda va de 0 a 5 (de 4 a 128 muestras); un
                // fichero estropeado podria decir 6 o 7.
                largo_onda: ((b[1] & 0x07) as i32).min(5),
                filtro_velocidad: ((b[1] >> 3) & 0x1f) as i32,
                ataque_marcos: b[2] as i32,
                ataque_vol: b[3] as i32,
                caida_marcos: b[4] as i32,
                caida_vol: b[5] as i32,
                sostenido_marcos: b[6] as i32,
                suelta_marcos: b[7] as i32,
                suelta_vol: b[8] as i32,
                filtro_bajo: (b[12] & 0x7f) as i32,
                vibrato_retardo: b[13] as i32,
                corte_duro: ((b[14] >> 4) & 7) as i32,
                corte_duro_suelta: (b[14] & 0x80) as i32,
                vibrato_prof: (b[14] & 0x0f) as i32,
                vibrato_vel: b[15] as i32,
                cuadrada_baja: b[16] as i32,
                cuadrada_alta: b[17] as i32,
                cuadrada_vel: b[18] as i32,
                filtro_alto: (b[19] & 0x3f) as i32,
                lista_vel: b[20] as i32,
                ..Instrumento::default()
            };
            if b[12] & 0x80 != 0 {
                ins.filtro_velocidad |= 0x20;
            }
            let cuantos = b[21] as usize;
            p += 22;
            for _ in 0..cuantos {
                let ancho = if es_hvl { 5 } else { 4 };
                if p + ancho - 1 >= d.len() {
                    return Err(roto("la lista de un instrumento no cabe"));
                }
                let e = &d[p..p + ancho];
                let mut paso = PasoLista::default();
                if es_hvl {
                    paso.fx[0] = e[0] & 0x0f;
                    paso.fx[1] = (e[1] >> 3) & 0x0f;
                    paso.onda = e[1] & 0x07;
                    paso.fijo = e[2] & 0x40 != 0;
                    paso.nota = e[2] & 0x3f;
                    paso.param[0] = e[3];
                    paso.param[1] = e[4];
                } else {
                    let arregla = |v: u8| match v {
                        6 => 12,
                        7 => 15,
                        otro => otro,
                    };
                    paso.fx[0] = arregla((e[0] >> 2) & 7);
                    paso.fx[1] = arregla((e[0] >> 5) & 7);
                    paso.onda = ((e[0] << 1) & 6) | (e[1] >> 7);
                    paso.fijo = e[1] & 0x40 != 0;
                    paso.nota = e[1] & 0x3f;
                    paso.param[0] = e[2];
                    paso.param[1] = e[3];
                    // En la version 0 el 4 (cuadrada y filtro) solo usaba el
                    // medio byte de abajo.
                    if version == 0 {
                        for k in 0..2 {
                            if paso.fx[k] == 4 {
                                paso.param[k] &= 0x0f;
                            }
                        }
                    }
                }
                ins.lista.push(paso);
                p += ancho;
            }
            instrumentos.push(ins);
        }
        // Los nombres: el de la cancion esta apuntado desde la cabecera y
        // detras van los de los instrumentos, uno detras de otro.
        let leer_texto = |desde: usize| -> (String, usize) {
            let mut s = String::new();
            let mut i = desde;
            while i < d.len() && d[i] != 0 && s.len() < 128 {
                s.push(d[i] as char);
                i += 1;
            }
            (s.trim().to_string(), i + 1)
        };
        let (titulo, mut sigue) = if nombre_en < d.len() { leer_texto(nombre_en) } else { (String::new(), d.len()) };
        for ins in instrumentos.iter_mut() {
            let (n, s) = leer_texto(sigue);
            ins.nombre = n;
            sigue = s;
        }
        if posiciones.is_empty() || pistas.is_empty() {
            return Err(roto("no trae ni una posicion"));
        }
        let autor = instrumentos
            .iter()
            .map(|i| i.nombre.as_str())
            .find(|n| n.to_ascii_lowercase().contains("by ") || n.to_ascii_lowercase().contains("(c)"))
            .unwrap_or("")
            .to_string();
        let formato = if es_hvl {
            format!("HVL {} de HivelyTracker, {} canales", version, canales)
        } else {
            format!("AHX {} de Abyss' Highest Experience, 4 canales", version)
        };
        let mut c = Ahx {
            ficha: Ficha {
                formato,
                titulo,
                autor,
                sistema: "Amiga".into(),
                en_bucle: true,
                ..Ficha::default()
            },
            version,
            canales,
            posiciones,
            pistas,
            instrumentos,
            subcanciones,
            largo_pista,
            reinicio: reinicio.min(posn.saturating_sub(1)),
            multiplicador,
            ganancia,
            estereo,
            voces: Vec::new(),
            pos_nr: 0,
            nota_nr: 0,
            tempo: 6,
            espera_marcos: 0,
            nueva_posicion: true,
            salto: 0,
            salto_nota: 0,
            corte_patron: false,
            fin: false,
            subcancion: 0,
            pendientes: 0,
            ruido_azar: 0,
            hechas: 0,
            acabada: false,
        };
        c.preparar(0, estereo);
        c.ficha.muestras = Some(c.medir());
        Ok(c)
    }

    /// Deja la cancion lista para empezar por la subcancion que se diga.
    fn preparar(&mut self, cual: u32, estereo: usize) {
        let pos = *self.subcanciones.get(cual as usize).unwrap_or(&0) as usize;
        self.pos_nr = pos.min(self.posiciones.len().saturating_sub(1));
        self.nota_nr = 0;
        self.tempo = 6;
        self.espera_marcos = 0;
        self.nueva_posicion = true;
        self.salto = 0;
        self.salto_nota = 0;
        self.corte_patron = false;
        self.fin = false;
        self.acabada = false;
        self.pendientes = 0;
        self.hechas = 0;
        self.subcancion = cual;
        let estereo = estereo.min(4);
        self.voces = (0..self.canales)
            .map(|n| {
                let mut v = Voz::default();
                // Los canales se reparten como en el original: 0 y 3 a un
                // lado, 1 y 2 al otro.
                let pan = if n % 4 == 0 || n % 4 == 3 { PAN_IZQ[estereo] } else { PAN_DER[estereo] };
                v.pan = pan;
                v.pan_puesto = pan;
                let (i, d) = pan_a_lados(pan);
                v.pan_izq = i;
                v.pan_der = d;
                v
            })
            .collect();
    }

    /// Cuanto dura la cancion: se le da a la secuencia sin mezclar hasta que
    /// dice que ha llegado al final.
    fn medir(&mut self) -> u64 {
        let guardado = (self.pos_nr, self.nota_nr, self.tempo, self.espera_marcos, self.nueva_posicion);
        let voces = self.voces.clone();
        let mut marcos = 0u64;
        let tope = 50 * 60 * 20; // veinte minutos y se deja de contar
        while !self.fin && marcos < tope {
            self.tic();
            marcos += 1;
        }
        let muestras = marcos * HZ as u64 / (50 * self.multiplicador as u64);
        // Y se deja todo como estaba.
        self.voces = voces;
        let (p, n, t, e, g) = guardado;
        self.pos_nr = p;
        self.nota_nr = n;
        self.tempo = t;
        self.espera_marcos = e;
        self.nueva_posicion = g;
        self.salto = 0;
        self.salto_nota = 0;
        self.corte_patron = false;
        self.fin = false;
        self.ruido_azar = 0;
        muestras
    }

    /// El paso de una fila para una voz.
    fn paso_de(&self, canal: usize, nota: usize) -> Paso {
        let pista = self
            .posiciones
            .get(self.pos_nr)
            .and_then(|f| f.get(canal))
            .map(|(p, _)| *p as usize)
            .unwrap_or(0);
        self.pistas.get(pista).and_then(|p| p.get(nota)).copied().unwrap_or_default()
    }

    /// Un tic del reproductor: la secuencia y el estado de cada voz.
    fn tic(&mut self) {
        if self.espera_marcos <= 0 {
            if self.nueva_posicion {
                let fila: Vec<(u8, i8)> = self.posiciones.get(self.pos_nr).cloned().unwrap_or_default();
                let siguiente = if self.pos_nr + 1 >= self.posiciones.len() { 0 } else { self.pos_nr + 1 };
                let fila2: Vec<(u8, i8)> = self.posiciones.get(siguiente).cloned().unwrap_or_default();
                for (n, v) in self.voces.iter_mut().enumerate() {
                    v.transporte = fila.get(n).map(|x| x.1 as i32).unwrap_or(0);
                    v.transporte_siguiente = fila2.get(n).map(|x| x.1 as i32).unwrap_or(0);
                }
                self.nueva_posicion = false;
            }
            for n in 0..self.voces.len() {
                self.paso_fila(n);
            }
            self.espera_marcos = self.tempo;
        }
        for n in 0..self.voces.len() {
            self.paso_cuadro(n);
        }
        self.espera_marcos -= 1;
        if self.espera_marcos <= 0 && self.tempo > 0 {
            if !self.corte_patron {
                self.nota_nr += 1;
                if self.nota_nr >= self.largo_pista {
                    self.salto = self.pos_nr + 1;
                    self.salto_nota = 0;
                    self.corte_patron = true;
                }
            }
            if self.corte_patron {
                self.corte_patron = false;
                self.pos_nr = self.salto;
                self.nota_nr = self.salto_nota;
                self.salto = 0;
                self.salto_nota = 0;
                self.nueva_posicion = true;
                if self.pos_nr >= self.posiciones.len() {
                    self.fin = true;
                    self.pos_nr = self.reinicio.min(self.posiciones.len().saturating_sub(1));
                }
            }
        }
        for n in 0..self.voces.len() {
            self.poner_audio(n);
        }
    }

    /// Lo que pasa al empezar una fila.
    fn paso_fila(&mut self, canal: usize) {
        if !self.voces[canal].encendida {
            return;
        }
        self.voces[canal].vol_sube = 0;
        self.voces[canal].vol_baja = 0;
        let mut paso = self.paso_de(canal, self.nota_nr);
        // El retardo de nota (E Dx): la fila se deja para dentro de x tics.
        if !self.voces[canal].retardo_on {
            let mut retardo = None;
            for k in 0..2 {
                if paso.fx[k] == 0xE && (paso.param[k] >> 4) == 0xD {
                    let x = (paso.param[k] & 0x0f) as i32;
                    if x < self.tempo {
                        retardo = Some(x);
                    }
                }
            }
            if let Some(x) = retardo {
                self.voces[canal].retardo_on = true;
                self.voces[canal].retardo_espera = x;
                return;
            }
        } else {
            self.voces[canal].retardo_on = false;
        }
        if paso.nota != 0 {
            self.voces[canal].transporte_forzado = 1000;
        }
        // Primera pasada de efectos.
        for k in 0..2 {
            self.efecto_1(canal, paso.fx[k], paso.param[k]);
        }
        // El instrumento.
        let ins_n = paso.instrumento as usize;
        if ins_n != 0 && ins_n <= self.instrumentos.len() {
            self.arrancar_instrumento(canal, ins_n);
        }
        // Segunda pasada: la cuadrada y el portamento con destino.
        for k in 0..2 {
            let (fx, pr) = (paso.fx[k], paso.param[k]);
            match fx {
                9 => {
                    let v = &mut self.voces[canal];
                    v.cuadrada_pos = (pr as i32) >> (5 - v.largo_onda);
                    v.saltar_cuadrada = 1;
                }
                3 | 5 => {
                    if fx == 3 && pr != 0 {
                        self.voces[canal].periodo_desliz_vel = pr as i32;
                    }
                    if paso.nota != 0 {
                        let v = &mut self.voces[canal];
                        let nueva = PERIODOS[(paso.nota as usize).min(60)];
                        let vieja = PERIODOS[(v.nota_pista as usize).min(60)];
                        let dif = nueva - vieja;
                        if dif + v.periodo_desliz != 0 {
                            v.periodo_desliz_tope = -(dif + v.periodo_desliz);
                        }
                    }
                    let v = &mut self.voces[canal];
                    v.periodo_desliz_on = true;
                    v.periodo_desliz_con_tope = true;
                    paso.nota = 0;
                }
                _ => {}
            }
        }
        // La nota.
        if paso.nota != 0 {
            let v = &mut self.voces[canal];
            v.nota_pista = paso.nota as i32;
            v.plantar_periodo = true;
        }
        // Tercera pasada.
        for k in 0..2 {
            self.efecto_3(canal, paso.fx[k], paso.param[k]);
        }
    }

    fn arrancar_instrumento(&mut self, canal: usize, ins_n: usize) {
        let ins = self.instrumentos[ins_n - 1].clone();
        let v = &mut self.voces[canal];
        v.pan = v.pan_puesto;
        let (i, d) = pan_a_lados(v.pan);
        v.pan_izq = i;
        v.pan_der = d;
        v.periodo_desliz_vel = 0;
        v.periodo_desliz = 0;
        v.periodo_desliz_tope = 0;
        v.lista_subvolumen = 0x40;
        v.adsr_volumen = 0;
        v.instrumento = ins_n;
        v.pos = 0;
        // La envolvente, en pasos por cuadro (8.8).
        v.a_marcos = ins.ataque_marcos;
        v.a_volumen = if v.a_marcos != 0 { ins.ataque_vol * 256 / v.a_marcos } else { ins.ataque_vol * 256 };
        v.d_marcos = ins.caida_marcos;
        v.d_volumen = if v.d_marcos != 0 {
            (ins.caida_vol - ins.ataque_vol) * 256 / v.d_marcos
        } else {
            ins.caida_vol * 256
        };
        v.s_marcos = ins.sostenido_marcos;
        v.r_marcos = ins.suelta_marcos;
        v.r_volumen = if v.r_marcos != 0 {
            (ins.suelta_vol - ins.caida_vol) * 256 / v.r_marcos
        } else {
            ins.suelta_vol * 256
        };
        v.largo_onda = ins.largo_onda;
        v.nota_volumen_max = ins.volumen;
        v.vibrato_actual = 0;
        v.vibrato_retardo = ins.vibrato_retardo;
        v.vibrato_prof = ins.vibrato_prof;
        v.vibrato_vel = ins.vibrato_vel;
        v.vibrato_periodo = 0;
        v.corte_duro = ins.corte_duro;
        v.corte_duro_suelta = ins.corte_duro_suelta != 0;
        v.corte_on = false;
        v.saltar_cuadrada = 0;
        v.saltar_filtro = 0;
        // La cuadrada.
        let (mut baja, mut alta) = (ins.cuadrada_baja >> (5 - v.largo_onda), ins.cuadrada_alta >> (5 - v.largo_onda));
        if baja > alta {
            std::mem::swap(&mut baja, &mut alta);
        }
        v.cuadrada_baja = baja;
        v.cuadrada_alta = alta;
        v.cuadrada_pos = 0;
        v.cuadrada_on = false;
        v.cuadrada_init = false;
        v.cuadrada_wait_reset(ins.cuadrada_vel);
        // El filtro.
        let (mut fb, mut fa) = (ins.filtro_bajo & 0x7f, ins.filtro_alto & 0x3f);
        if fb > fa {
            std::mem::swap(&mut fb, &mut fa);
        }
        v.filtro_bajo = fb.max(1);
        v.filtro_alto = fa.max(1);
        v.filtro_velocidad = ins.filtro_velocidad;
        v.filtro_pos = 32;
        v.filtro_on = false;
        v.filtro_init = false;
        v.filtro_espera = 0;
        // La lista de ejecucion.
        v.lista_actual = 0;
        v.lista_vel = ins.lista_vel;
        v.lista_espera = ins.lista_vel;
        v.lista_desliz_vel = 0;
        v.lista_desliz = 0;
        v.lista_desliz_on = false;
        v.anillo_suena = false;
        v.anillo_fuente = Fuente::Nada;
        v.onda_nueva = true;
        v.plantar_periodo = true;
    }

    fn efecto_1(&mut self, canal: usize, fx: u8, param: u8) {
        let x = (param & 0x0f) as i32;
        let y = ((param >> 4) & 0x0f) as i32;
        match fx {
            0x0 if (1..=9).contains(&x) => self.salto = x as usize,
            0x5 | 0xA => {
                let v = &mut self.voces[canal];
                v.vol_baja = x;
                v.vol_sube = y;
            }
            0x7 => {
                let p = if param > 127 { param as i32 - 256 } else { param as i32 };
                let v = &mut self.voces[canal];
                v.pan = p + 128;
                v.pan_puesto = v.pan;
                let (i, d) = pan_a_lados(v.pan);
                v.pan_izq = i;
                v.pan_der = d;
            }
            0xB => {
                self.salto = self.salto * 100 + (x + 10 * y) as usize;
                self.corte_patron = true;
                if self.salto <= self.pos_nr {
                    self.fin = true;
                }
            }
            0xD => {
                self.salto = self.pos_nr + 1;
                let mut fila = (x + 10 * y) as usize;
                if fila > self.largo_pista {
                    fila = 0;
                }
                self.salto_nota = fila;
                self.corte_patron = true;
            }
            0xE if y == 0xC => {
                if x < self.tempo {
                    self.voces[canal].corte_espera = x;
                    if x != 0 {
                        self.voces[canal].corte_on = true;
                        self.voces[canal].corte_duro_suelta = false;
                    }
                }
            }
            0xF => {
                self.tempo = param as i32;
                if param == 0 {
                    self.fin = true;
                }
            }
            _ => {}
        }
    }

    fn efecto_3(&mut self, canal: usize, fx: u8, param: u8) {
        let x = (param & 0x0f) as i32;
        let y = ((param >> 4) & 0x0f) as i32;
        match fx {
            0x1 => {
                let v = &mut self.voces[canal];
                v.periodo_desliz_vel = -(param as i32);
                v.periodo_desliz_on = true;
                v.periodo_desliz_con_tope = false;
            }
            0x2 => {
                let v = &mut self.voces[canal];
                v.periodo_desliz_vel = param as i32;
                v.periodo_desliz_on = true;
                v.periodo_desliz_con_tope = false;
            }
            0x4 => {
                let p = param as i32;
                if p != 0 && p != 0x40 {
                    if p < 0x40 {
                        self.voces[canal].saltar_filtro = p;
                    } else if p < 0x80 {
                        self.voces[canal].filtro_pos = p - 0x40;
                        self.voces[canal].onda_nueva = true;
                    }
                }
            }
            0xC => {
                let p = param as i32;
                if p <= 0x40 {
                    self.voces[canal].nota_volumen_max = p;
                } else if (0x50..=0x90).contains(&p) {
                    for v in self.voces.iter_mut() {
                        v.pista_volumen = p - 0x50;
                    }
                } else if (0xA0..=0xE0).contains(&p) {
                    self.voces[canal].pista_volumen = p - 0xA0;
                }
            }
            0xE => {
                let v = &mut self.voces[canal];
                match y {
                    1 => {
                        v.periodo_desliz -= x;
                        v.plantar_periodo = true;
                    }
                    2 => {
                        v.periodo_desliz += x;
                        v.plantar_periodo = true;
                    }
                    4 => v.vibrato_prof = x,
                    0xA => v.nota_volumen_max = (v.nota_volumen_max + x).min(0x40),
                    0xB => v.nota_volumen_max = (v.nota_volumen_max - x).max(0),
                    0xF if self.version >= 1 => v.transporte_forzado = v.transporte,
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Un cuadro de una voz: envolvente, deslizamientos, lista, cuadrada,
    /// filtro y el periodo que sale.
    fn paso_cuadro(&mut self, canal: usize) {
        // El retardo de nota.
        if self.voces[canal].retardo_on {
            self.voces[canal].retardo_espera -= 1;
            if self.voces[canal].retardo_espera <= 0 {
                self.paso_fila(canal);
            }
        }
        // El corte duro: mira el instrumento de la fila siguiente.
        if self.voces[canal].corte_duro != 0 {
            let siguiente = if self.nota_nr + 1 < self.largo_pista {
                self.paso_de(canal, self.nota_nr + 1).instrumento
            } else {
                // Al final de la pista, la primera fila de la siguiente.
                let pos = if self.pos_nr + 1 >= self.posiciones.len() { 0 } else { self.pos_nr + 1 };
                let pista = self.posiciones.get(pos).and_then(|f| f.get(canal)).map(|(p, _)| *p as usize).unwrap_or(0);
                self.pistas.get(pista).and_then(|p| p.first()).map(|p| p.instrumento).unwrap_or(0)
            };
            if siguiente != 0 {
                let tempo = self.tempo;
                let v = &mut self.voces[canal];
                let d1 = (tempo - v.corte_duro).max(0);
                if !v.corte_on {
                    v.corte_on = true;
                    v.corte_espera = d1;
                    v.corte_duro_marcos = (tempo - d1).max(1);
                } else {
                    v.corte_duro = 0;
                }
            }
        }
        if self.voces[canal].corte_on {
            if self.voces[canal].corte_espera <= 0 {
                let v = &mut self.voces[canal];
                v.corte_on = false;
                if v.corte_duro_suelta {
                    let suelta = self
                        .instrumentos
                        .get(v.instrumento.saturating_sub(1))
                        .map(|i| i.suelta_vol)
                        .unwrap_or(0);
                    let marcos = v.corte_duro_marcos.max(1);
                    v.r_volumen = -(v.adsr_volumen - (suelta << 8)) / marcos;
                    v.r_marcos = marcos;
                    v.a_marcos = 0;
                    v.d_marcos = 0;
                    v.s_marcos = 0;
                } else {
                    v.nota_volumen_max = 0;
                }
            } else {
                self.voces[canal].corte_espera -= 1;
            }
        }
        // La envolvente: una fase por cuadro, en orden.
        {
            let ins_suelta = self
                .instrumentos
                .get(self.voces[canal].instrumento.saturating_sub(1))
                .map(|i| (i.ataque_vol, i.caida_vol, i.suelta_vol))
                .unwrap_or((0, 0, 0));
            let v = &mut self.voces[canal];
            if v.a_marcos > 0 {
                v.adsr_volumen += v.a_volumen;
                v.a_marcos -= 1;
                if v.a_marcos <= 0 {
                    v.adsr_volumen = ins_suelta.0 << 8;
                }
            } else if v.d_marcos > 0 {
                v.adsr_volumen += v.d_volumen;
                v.d_marcos -= 1;
                if v.d_marcos <= 0 {
                    v.adsr_volumen = ins_suelta.1 << 8;
                }
            } else if v.s_marcos > 0 {
                v.s_marcos -= 1;
            } else if v.r_marcos > 0 {
                v.adsr_volumen += v.r_volumen;
                v.r_marcos -= 1;
                if v.r_marcos <= 0 {
                    v.adsr_volumen = ins_suelta.2 << 8;
                }
            }
        }
        // El volumen que sube y baja.
        {
            let v = &mut self.voces[canal];
            v.nota_volumen_max = (v.nota_volumen_max + v.vol_sube - v.vol_baja).clamp(0, 0x40);
        }
        // El deslizamiento de tono.
        if self.voces[canal].periodo_desliz_on {
            let v = &mut self.voces[canal];
            if v.periodo_desliz_con_tope {
                let d0 = v.periodo_desliz - v.periodo_desliz_tope;
                let mut d2 = v.periodo_desliz_vel;
                if d0 > 0 {
                    d2 = -d2;
                }
                if d0 != 0 {
                    let d3 = (d0 + d2) ^ d0;
                    if d3 >= 0 {
                        v.periodo_desliz += d2;
                    } else {
                        v.periodo_desliz = v.periodo_desliz_tope;
                    }
                    v.plantar_periodo = true;
                }
            } else {
                v.periodo_desliz += v.periodo_desliz_vel;
                v.plantar_periodo = true;
            }
        }
        // El vibrato.
        {
            let v = &mut self.voces[canal];
            if v.vibrato_prof != 0 {
                if v.vibrato_retardo <= 0 {
                    v.vibrato_periodo = (VIBRATO[(v.vibrato_actual & 63) as usize] * v.vibrato_prof) >> 7;
                    v.vibrato_actual = (v.vibrato_actual + v.vibrato_vel) & 63;
                    v.plantar_periodo = true;
                } else {
                    v.vibrato_retardo -= 1;
                }
            }
        }
        // La lista de ejecucion.
        self.paso_lista(canal);
        // El deslizamiento de la lista.
        {
            let v = &mut self.voces[canal];
            if v.lista_desliz_on {
                v.lista_desliz -= v.lista_desliz_vel;
                if v.lista_desliz != 0 {
                    v.plantar_periodo = true;
                }
            }
        }
        // La cuadrada que se mueve.
        if self.voces[canal].cuadrada_on && self.voces[canal].onda == 2 {
            let vel = self
                .instrumentos
                .get(self.voces[canal].instrumento.saturating_sub(1))
                .map(|i| i.cuadrada_vel)
                .unwrap_or(1);
            let v = &mut self.voces[canal];
            v.cuadrada_espera -= 1;
            if v.cuadrada_espera <= 0 {
                if v.cuadrada_init {
                    v.cuadrada_init = false;
                    if v.cuadrada_pos <= v.cuadrada_baja {
                        v.cuadrada_entrando = true;
                        v.cuadrada_signo = 1;
                    } else if v.cuadrada_pos >= v.cuadrada_alta {
                        v.cuadrada_entrando = true;
                        v.cuadrada_signo = -1;
                    }
                }
                if v.cuadrada_pos == v.cuadrada_baja || v.cuadrada_pos == v.cuadrada_alta {
                    if v.cuadrada_entrando {
                        v.cuadrada_entrando = false;
                    } else {
                        v.cuadrada_signo = -v.cuadrada_signo;
                    }
                }
                v.cuadrada_pos += v.cuadrada_signo;
                v.plantar_cuadrada = true;
                v.cuadrada_espera = vel.max(1);
            }
        }
        // El filtro que se mueve.
        if self.voces[canal].filtro_on {
            let v = &mut self.voces[canal];
            v.filtro_espera -= 1;
            if v.filtro_espera <= 0 {
                if v.filtro_init {
                    v.filtro_init = false;
                    if v.filtro_pos <= v.filtro_bajo {
                        v.filtro_entrando = true;
                        v.filtro_signo = 1;
                    } else if v.filtro_pos >= v.filtro_alto {
                        v.filtro_entrando = true;
                        v.filtro_signo = -1;
                    }
                }
                let pasos = if v.filtro_velocidad < 3 { 5 - v.filtro_velocidad } else { 1 };
                for _ in 0..pasos {
                    if v.filtro_pos == v.filtro_bajo || v.filtro_pos == v.filtro_alto {
                        if v.filtro_entrando {
                            v.filtro_entrando = false;
                        } else {
                            v.filtro_signo = -v.filtro_signo;
                        }
                    }
                    v.filtro_pos += v.filtro_signo;
                }
                v.filtro_pos = v.filtro_pos.clamp(1, 63);
                v.onda_nueva = true;
                v.filtro_espera = (v.filtro_velocidad - 3).max(1);
            }
        }
        // De donde sale la onda.
        self.escoger_onda(canal);
        // El periodo del anillo.
        if self.voces[canal].anillo_suena {
            let v = &mut self.voces[canal];
            let mut i = v.anillo_base;
            if !v.anillo_fijo {
                let tr = if v.transporte_forzado != 1000 { v.transporte_forzado } else { v.transporte };
                i += tr + v.nota_pista - 1;
            }
            let i = i.clamp(0, 60) as usize;
            let mut per = PERIODOS[i];
            if !v.anillo_fijo {
                per += v.periodo_desliz;
            }
            per += v.lista_desliz + v.vibrato_periodo;
            v.anillo_periodo = per.clamp(0x71, 0xD60);
        }
        // Y el de la voz.
        {
            let v = &mut self.voces[canal];
            let mut i = v.instr_periodo;
            if !v.nota_fija {
                let tr = if v.transporte_forzado != 1000 { v.transporte_forzado } else { v.transporte };
                i += tr + v.nota_pista - 1;
            }
            let i = i.clamp(0, 60) as usize;
            let mut per = PERIODOS[i];
            if !v.nota_fija {
                per += v.periodo_desliz;
            }
            per += v.lista_desliz + v.vibrato_periodo;
            v.audio_periodo = per.clamp(0x71, 0xD60);
            v.audio_volumen =
                ((((((v.adsr_volumen >> 8) * v.nota_volumen_max) >> 6) * v.lista_subvolumen) >> 6) * v.pista_volumen) >> 6;
        }
    }

    fn paso_lista(&mut self, canal: usize) {
        let ins_n = self.voces[canal].instrumento;
        let largo = self.instrumentos.get(ins_n.saturating_sub(1)).map(|i| i.lista.len()).unwrap_or(0);
        if ins_n == 0 || self.voces[canal].lista_actual >= largo {
            let v = &mut self.voces[canal];
            if v.lista_espera > 0 {
                v.lista_espera -= 1;
            } else {
                v.lista_desliz_vel = 0;
            }
            return;
        }
        self.voces[canal].lista_espera -= 1;
        if self.voces[canal].lista_espera > 0 {
            return;
        }
        let cual = self.voces[canal].lista_actual;
        self.voces[canal].lista_actual += 1;
        self.voces[canal].lista_espera = self.voces[canal].lista_vel;
        let paso = self.instrumentos[ins_n - 1].lista[cual];
        if paso.onda != 0 {
            let v = &mut self.voces[canal];
            v.onda = paso.onda as i32 - 1;
            v.onda_nueva = true;
            v.lista_desliz_vel = 0;
            v.lista_desliz = 0;
        }
        self.voces[canal].lista_desliz_on = false;
        for k in 0..2 {
            self.mandato_lista(canal, paso.fx[k], paso.param[k]);
        }
        if paso.nota != 0 {
            let v = &mut self.voces[canal];
            v.instr_periodo = paso.nota as i32;
            v.plantar_periodo = true;
            v.nota_fija = paso.fijo;
        }
    }

    fn mandato_lista(&mut self, canal: usize, fx: u8, param: u8) {
        let p = param as i32;
        match fx {
            0 => {
                if p > 0 && p < 0x40 {
                    let v = &mut self.voces[canal];
                    if v.saltar_filtro != 0 {
                        v.filtro_pos = v.saltar_filtro;
                        v.saltar_filtro = 0;
                    } else {
                        v.filtro_pos = p;
                    }
                    v.onda_nueva = true;
                }
            }
            1 => {
                let v = &mut self.voces[canal];
                v.lista_desliz_vel = p;
                v.lista_desliz_on = true;
            }
            2 => {
                let v = &mut self.voces[canal];
                v.lista_desliz_vel = -p;
                v.lista_desliz_on = true;
            }
            3 => {
                let v = &mut self.voces[canal];
                if v.saltar_cuadrada == 0 {
                    v.cuadrada_pos = p >> (5 - v.largo_onda);
                } else {
                    v.saltar_cuadrada = 0;
                }
            }
            4 => {
                let v = &mut self.voces[canal];
                if p == 0 {
                    v.cuadrada_on = !v.cuadrada_on;
                    v.cuadrada_init = v.cuadrada_on;
                    v.cuadrada_signo = 1;
                } else {
                    let bajo = p & 0x0f;
                    let alto = (p >> 4) & 0x0f;
                    if bajo != 0 {
                        v.cuadrada_on = !v.cuadrada_on;
                        v.cuadrada_init = v.cuadrada_on;
                        v.cuadrada_signo = if bajo == 0x0f { -1 } else { 1 };
                    }
                    if alto != 0 {
                        v.filtro_on = !v.filtro_on;
                        v.filtro_init = v.filtro_on;
                        v.filtro_signo = if alto == 0x0f { -1 } else { 1 };
                    }
                }
            }
            5 => self.voces[canal].lista_actual = p as usize,
            7 | 8 => {
                let v = &mut self.voces[canal];
                if (0x01..=0x3C).contains(&p) {
                    v.anillo_base = p;
                    v.anillo_fijo = true;
                } else if (0x81..=0xBC).contains(&p) {
                    v.anillo_base = p - 0x80;
                    v.anillo_fijo = false;
                } else {
                    v.anillo_base = 0;
                    v.anillo_fijo = false;
                    v.anillo_onda_nueva = false;
                    v.anillo_fuente = Fuente::Nada;
                    v.anillo_suena = false;
                    return;
                }
                v.anillo_onda = if fx == 7 { 0 } else { 1 };
                v.anillo_onda_nueva = true;
                v.anillo_plantar = true;
                v.anillo_suena = true;
            }
            9 => {
                let p = if p > 127 { p - 256 } else { p };
                let v = &mut self.voces[canal];
                v.pan = p + 128;
                let (i, d) = pan_a_lados(v.pan);
                v.pan_izq = i;
                v.pan_der = d;
            }
            12 => {
                if p <= 0x40 {
                    self.voces[canal].nota_volumen_max = p;
                } else if (0x50..=0x90).contains(&p) {
                    self.voces[canal].lista_subvolumen = p - 0x50;
                } else if (0xA0..=0xE0).contains(&p) {
                    self.voces[canal].pista_volumen = p - 0xA0;
                }
            }
            15 => {
                let v = &mut self.voces[canal];
                v.lista_vel = p;
                v.lista_espera = p;
            }
            _ => {}
        }
    }

    /// Deja apuntada la onda que suena, armando antes la cuadrada si toca.
    fn escoger_onda(&mut self, canal: usize) {
        let ondas = ondas();
        let v = &mut self.voces[canal];
        if v.onda == 2 || v.plantar_cuadrada {
            // La cuadrada se arma desde la tabla del filtro que toque.
            let mut x = v.cuadrada_pos << (5 - v.largo_onda);
            if x > 0x20 {
                x = 0x40 - x;
            }
            let base = ondas.trozo(v.filtro_pos, O_CUADRADA) + if x > 0 { ((x - 1) as usize) << 7 } else { 0 };
            let paso = (0x20 >> v.largo_onda).max(1) as usize;
            let cuantos = (4 << v.largo_onda) as usize;
            for i in 0..cuantos.min(v.cuadrada_tmp.len()) {
                v.cuadrada_tmp[i] = ondas.dato(base + i * paso);
            }
            v.fuente = Fuente::Cuadrada;
            v.onda_nueva = true;
            v.onda = 2;
            v.plantar_cuadrada = false;
        } else {
            let donde = match v.onda {
                0 => ondas.trozo(v.filtro_pos, O_TRIANGULO + COMIENZOS[v.largo_onda.clamp(0, 5) as usize]),
                1 => ondas.trozo(v.filtro_pos, O_SIERRA + COMIENZOS[v.largo_onda.clamp(0, 5) as usize]),
                _ => {
                    // El ruido coge un trozo distinto cada cuadro.
                    self.ruido_azar = self.ruido_azar.wrapping_add(2_239_384);
                    self.ruido_azar = ((self.ruido_azar.rotate_right(8)).wrapping_add(782_323) ^ 75).wrapping_sub(6_735);
                    let salto = (self.ruido_azar & 0x4ff) & !1;
                    ondas.trozo(v.filtro_pos, O_RUIDO) + salto as usize
                }
            };
            let v = &mut self.voces[canal];
            if v.onda == 3 {
                v.onda_nueva = true;
            }
            v.fuente = Fuente::Tabla(donde);
        }
        // La onda del anillo.
        let v = &mut self.voces[canal];
        if v.anillo_suena && v.anillo_onda_nueva {
            let donde = match v.anillo_onda {
                0 => ondas.trozo(v.filtro_pos, O_TRIANGULO + COMIENZOS[v.largo_onda.clamp(0, 5) as usize]),
                _ => ondas.trozo(v.filtro_pos, O_SIERRA + COMIENZOS[v.largo_onda.clamp(0, 5) as usize]),
            };
            v.anillo_fuente = Fuente::Tabla(donde);
        }
    }

    /// Pasa el periodo a un salto de lectura y rellena la onda de la voz.
    fn poner_audio(&mut self, canal: usize) {
        let ondas = ondas();
        let v = &mut self.voces[canal];
        if !v.encendida {
            v.volumen_voz = 0;
            return;
        }
        v.volumen_voz = v.audio_volumen;
        if v.plantar_periodo {
            v.plantar_periodo = false;
            let mut delta = (RELOJ * 65536.0 / (v.audio_periodo.max(1) as f64) / HZ as f64) as u32;
            if delta > (LARGO_VOZ as u32) << 16 {
                delta -= (LARGO_VOZ as u32) << 16;
            }
            if delta == 0 {
                delta = 1;
            }
            v.delta = delta;
        }
        if v.onda_nueva {
            v.onda_nueva = false;
            let largo = (4 << v.largo_onda) as usize;
            match v.fuente {
                Fuente::Nada => {}
                Fuente::Cuadrada => {
                    let veces = ((1usize << (5 - v.largo_onda.clamp(0, 5))) * 5).max(1);
                    let mut i = 0usize;
                    for _ in 0..veces {
                        for k in 0..largo {
                            if i < LARGO_VOZ {
                                v.buffer[i] = v.cuadrada_tmp[k.min(v.cuadrada_tmp.len() - 1)];
                                i += 1;
                            }
                        }
                    }
                    v.buffer[LARGO_VOZ] = v.buffer[0];
                }
                Fuente::Tabla(donde) => {
                    if v.onda == 3 {
                        for i in 0..LARGO_VOZ {
                            v.buffer[i] = ondas.dato(donde + i);
                        }
                    } else {
                        let veces = ((1usize << (5 - v.largo_onda.clamp(0, 5))) * 5).max(1);
                        let mut i = 0usize;
                        for _ in 0..veces {
                            for k in 0..largo {
                                if i < LARGO_VOZ {
                                    v.buffer[i] = ondas.dato(donde + k);
                                    i += 1;
                                }
                            }
                        }
                    }
                    v.buffer[LARGO_VOZ] = v.buffer[0];
                }
            }
        }
        if v.anillo_suena {
            if v.anillo_plantar {
                v.anillo_plantar = false;
                let mut delta = (RELOJ * 65536.0 / (v.anillo_periodo.max(1) as f64) / HZ as f64) as u32;
                if delta > (LARGO_VOZ as u32) << 16 {
                    delta -= (LARGO_VOZ as u32) << 16;
                }
                if delta == 0 {
                    delta = 1;
                }
                v.anillo_delta = delta;
            }
            if v.anillo_onda_nueva {
                v.anillo_onda_nueva = false;
                if let Fuente::Tabla(donde) = v.anillo_fuente {
                    let largo = (4 << v.largo_onda) as usize;
                    let veces = ((1usize << (5 - v.largo_onda.clamp(0, 5))) * 5).max(1);
                    let mut i = 0usize;
                    for _ in 0..veces {
                        for k in 0..largo {
                            if i < LARGO_VOZ {
                                v.anillo_buffer[i] = ondas.dato(donde + k);
                                i += 1;
                            }
                        }
                    }
                    v.anillo_buffer[LARGO_VOZ] = v.anillo_buffer[0];
                }
            }
        }
    }

    /// Mezcla `cuantas` muestras en la salida.
    fn mezclar(&mut self, salida: &mut [i16]) {
        let tope = (LARGO_VOZ as u32) << 16;
        for par in salida.chunks_exact_mut(2) {
            let (mut a, mut b) = (0i32, 0i32);
            for v in self.voces.iter_mut() {
                if v.volumen_voz == 0 {
                    v.pos = v.pos.wrapping_add(v.delta) % tope;
                    continue;
                }
                let i = (v.pos >> 16) as usize;
                let mut j = v.buffer[i.min(LARGO_VOZ)] as i32;
                if v.anillo_suena {
                    let k = (v.anillo_pos >> 16) as usize;
                    j = (j * v.anillo_buffer[k.min(LARGO_VOZ)] as i32) >> 7;
                    v.anillo_pos = (v.anillo_pos + v.anillo_delta) % tope;
                }
                j *= v.volumen_voz;
                a += (j * v.pan_izq) >> 7;
                b += (j * v.pan_der) >> 7;
                v.pos = (v.pos + v.delta) % tope;
            }
            a = (a * self.ganancia) >> 8;
            b = (b * self.ganancia) >> 8;
            par[0] = a.clamp(-32768, 32767) as i16;
            par[1] = b.clamp(-32768, 32767) as i16;
        }
    }
}

impl Voz {
    fn cuadrada_wait_reset(&mut self, vel: i32) {
        self.cuadrada_espera = vel.max(1);
    }
}

impl Cancion for Ahx {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let por_tic = (HZ / 50 / self.multiplicador as u32).max(1) as usize;
        let mut hechos = 0usize;
        while hechos < pares {
            if self.pendientes == 0 {
                if self.acabada {
                    break;
                }
                self.tic();
                self.pendientes = por_tic;
                if self.fin {
                    // Se ha llegado al final: suena hasta donde dijo la ficha.
                    self.acabada = true;
                }
            }
            let cuantas = self.pendientes.min(pares - hechos);
            self.mezclar(&mut salida[hechos * 2..(hechos + cuantas) * 2]);
            self.pendientes -= cuantas;
            hechos += cuantas;
            self.hechas += cuantas as u64;
        }
        hechos
    }

    fn reiniciar(&mut self) {
        let (cual, estereo) = (self.subcancion, self.estereo);
        self.preparar(cual, estereo);
    }

    fn al_bucle(&mut self) -> bool {
        self.acabada = false;
        self.fin = false;
        true
    }

    fn subcanciones(&self) -> u32 {
        self.subcanciones.len() as u32
    }

    fn elegir(&mut self, cual: u32) {
        if (cual as usize) < self.subcanciones.len() {
            let estereo = self.estereo;
            self.preparar(cual, estereo);
            self.ficha.muestras = Some(self.medir());
        }
    }
}

#[cfg(test)]
#[path = "ahx_pruebas.rs"]
pub mod pruebas;
