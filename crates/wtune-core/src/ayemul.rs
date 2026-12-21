//! El formato `.ay` (ZXAYEMUL): la musica de un juego de ZX Spectrum o de
//! Amstrad CPC con el programa que la toca. Se ejecuta en un Z80 y lo que
//! saca por los puertos suena en el AY-3-8910; en un Spectrum, tambien el
//! altavoz interno (el bit 4 del puerto 0xFE), que es como sonaban los 48K.
//!
//! El fichero es una cabecera con punteros relativos (cada uno cuenta desde
//! su propia posicion, en big-endian): autor, comentario y una tabla de
//! canciones. Cada cancion tiene su nombre, su duracion en cuadros de 1/50 s
//! (cero si no se sabe), el valor con que arrancan los registros, la pila,
//! las direcciones de INIT e INTERRUPT y los bloques de memoria que hay que
//! cargar.
//!
//! La maquina se prepara como lo hace el reproductor de referencia (el de
//! Game Music Emu): de 0x0000 a 0x00FF todo RET, hasta 0x3FFF todo 0xFF, el
//! resto a cero, un EI en 0x38, y en 0x0000 un programita que llama a INIT y
//! luego se queda esperando cada interrupcion: si la cancion da su rutina
//! INTERRUPT, en modo 1 y llamandola el; si no, en modo 2, que es la cancion
//! quien ha puesto su propia rutina.
//!
//! Que maquina es se sabe por los puertos que usa: 0xFFFD y 0xBFFD son los
//! del AY de un Spectrum; 0xF4xx y 0xF6xx, los del Amstrad, y en cuanto se
//! ven el reloj pasa a ser el suyo.

use crate::ay::Ay;
use crate::z80::{BusZ80, Z80};
use crate::{a_i16, Cancion, Fallo, Ficha, Remuestreo, HZ};

pub fn es_ay(d: &[u8]) -> bool {
    d.len() > 20 && d.starts_with(b"ZXAYEMUL")
}

struct Maquina {
    mem: Vec<u8>,
    ay: Ay,
    elegido: u8,
    altavoz: bool,
    /// Amstrad: lo ultimo que se puso en el puerto A.
    dato_cpc: u8,
    cpc: bool,
}

impl BusZ80 for Maquina {
    fn leer(&mut self, d: u16) -> u8 {
        self.mem[d as usize]
    }
    fn escribir(&mut self, d: u16, v: u8) {
        self.mem[d as usize] = v;
    }
    fn entrada(&mut self, p: u16) -> u8 {
        if p & 0xC002 == 0xC000 {
            self.ay.reg[(self.elegido & 15) as usize]
        } else {
            0xFF
        }
    }
    fn salida(&mut self, p: u16, v: u8) {
        match p >> 8 {
            0xF4 => {
                self.dato_cpc = v;
                return;
            }
            0xF6 => {
                match v >> 6 {
                    3 => {
                        self.elegido = self.dato_cpc & 15;
                        self.cpc = true;
                    }
                    2 => {
                        self.ay.escribir(self.elegido, self.dato_cpc);
                        self.cpc = true;
                    }
                    _ => {}
                }
                return;
            }
            _ => {}
        }
        if p & 0xC002 == 0xC000 {
            self.elegido = v & 15;
        } else if p & 0xC002 == 0x8000 {
            self.ay.escribir(self.elegido, v);
        } else if p & 1 == 0 {
            self.altavoz = v & 0x10 != 0;
        }
    }
}

struct Entrada {
    nombre: String,
    /// Donde estan los datos de la cancion dentro del fichero.
    datos: usize,
}

pub struct AyEmul {
    fichero: Vec<u8>,
    canciones: Vec<Entrada>,
    primera: u32,
    actual: u32,
    cpu: Z80,
    maq: Maquina,
    remuestreo: Remuestreo,
    /// Ciclos de CPU que debe a los pasos del chip y al cuadro.
    t_cpu: i64,
    t_cuadro: i64,
    /// Lo que queda por sonar, si la cancion dice cuanto dura.
    quedan: Option<u64>,
    era_cpc: bool,
    autor: String,
    comentario: String,
    ficha: Ficha,
}

/// El puntero relativo que hay en `pos`: adonde apunta, o nada si es cero.
fn puntero(d: &[u8], pos: usize) -> Option<usize> {
    let rel = i16::from_be_bytes([*d.get(pos)?, *d.get(pos + 1)?]);
    if rel == 0 {
        return None;
    }
    let destino = pos as i64 + rel as i64;
    (destino >= 0 && (destino as usize) < d.len()).then_some(destino as usize)
}

fn cadena(d: &[u8], pos: Option<usize>) -> String {
    let Some(pos) = pos else { return String::new() };
    let fin = d[pos..].iter().position(|b| *b == 0).map(|p| pos + p).unwrap_or(d.len());
    d[pos..fin].iter().map(|b| *b as char).collect::<String>().trim().to_string()
}

fn be16(d: &[u8], pos: usize) -> u16 {
    d.get(pos..pos + 2).map(|b| u16::from_be_bytes([b[0], b[1]])).unwrap_or(0)
}

impl AyEmul {
    pub fn abrir(d: &[u8]) -> Result<AyEmul, Fallo> {
        if !es_ay(d) {
            return Err(Fallo::Desconocido);
        }
        let cuantas = d[16] as usize + 1;
        let tabla = puntero(d, 18).ok_or_else(|| Fallo::Roto("no trae la tabla de canciones".into()))?;
        let mut canciones = Vec::new();
        for i in 0..cuantas {
            let pos = tabla + i * 4;
            if let Some(datos) = puntero(d, pos + 2) {
                canciones.push(Entrada { nombre: cadena(d, puntero(d, pos)), datos });
            }
        }
        if canciones.is_empty() {
            return Err(Fallo::Roto("ninguna de sus canciones tiene datos".into()));
        }
        let mut a = AyEmul {
            fichero: d.to_vec(),
            primera: (d[17] as u32).min(canciones.len() as u32 - 1),
            canciones,
            actual: 0,
            cpu: Z80::nuevo(),
            maq: Maquina { mem: vec![0; 0x10000], ay: Ay::nuevo(), elegido: 0, altavoz: false, dato_cpc: 0, cpc: false },
            remuestreo: Remuestreo::nuevo(1.0),
            t_cpu: 0,
            t_cuadro: 0,
            quedan: None,
            era_cpc: false,
            autor: cadena(d, puntero(d, 12)),
            comentario: cadena(d, puntero(d, 14)),
            ficha: Ficha::default(),
        };
        a.elegir(a.primera);
        Ok(a)
    }

    /// Los relojes de la maquina: el del chip entre 8 (sus pasos por
    /// segundo), los ciclos de CPU por paso y por cuadro.
    fn relojes(cpc: bool) -> (f64, i64, i64) {
        if cpc {
            (1_000_000.0 / 8.0, 32, 80_000)
        } else {
            (1_773_400.0 / 8.0, 16, 70_908)
        }
    }
}

impl Cancion for AyEmul {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let mut pares = salida.len() / 2;
        if let Some(q) = self.quedan {
            pares = pares.min(q as usize);
        }
        let mut hechos = 0;
        while hechos < pares {
            if self.maq.cpc != self.era_cpc {
                // Ha resultado ser un Amstrad: sus relojes.
                self.era_cpc = self.maq.cpc;
                self.remuestreo = Remuestreo::nuevo(Self::relojes(true).0);
                self.ficha.sistema = "Amstrad CPC".into();
            }
            let (_, t_paso, t_cuadro) = Self::relojes(self.era_cpc);
            // La CPU corre lo que dura un paso del chip.
            self.t_cpu += t_paso;
            while self.t_cpu > 0 {
                if self.t_cuadro <= 0 {
                    self.t_cuadro += t_cuadro;
                    let gastados = self.cpu.interrumpir(&mut self.maq) as i64;
                    self.t_cpu -= gastados;
                    self.t_cuadro -= gastados;
                }
                let gastados = self.cpu.paso(&mut self.maq) as i64;
                self.t_cpu -= gastados;
                self.t_cuadro -= gastados;
            }
            let [a, b, c] = self.maq.ay.paso();
            let altavoz = if self.maq.altavoz { 0.25 } else { 0.0 };
            let izq = (a + b * 0.7) / 2.4 * 0.75 + altavoz;
            let der = (c + b * 0.7) / 2.4 * 0.75 + altavoz;
            if let Some((l, r)) = self.remuestreo.paso(izq, der) {
                salida[hechos * 2] = a_i16(l);
                salida[hechos * 2 + 1] = a_i16(r);
                hechos += 1;
            }
        }
        if let Some(q) = self.quedan.as_mut() {
            *q -= hechos as u64;
        }
        hechos
    }

    fn reiniciar(&mut self) {
        self.elegir(self.actual);
    }

    fn subcanciones(&self) -> u32 {
        self.canciones.len() as u32
    }

    fn primera(&self) -> u32 {
        self.primera
    }

    fn elegir(&mut self, n: u32) {
        self.actual = n.min(self.canciones.len() as u32 - 1);
        let d = &self.fichero;
        let e = &self.canciones[self.actual as usize];
        let datos = e.datos;
        let cuadros = be16(d, datos + 4) as u64;
        let (alto, bajo) = (d.get(datos + 8).copied().unwrap_or(0), d.get(datos + 9).copied().unwrap_or(0));
        let puntos = puntero(d, datos + 10);
        let (pila, mut init, interrupcion) = match puntos {
            Some(p) => (be16(d, p), be16(d, p + 2), be16(d, p + 4)),
            None => (0, 0, 0),
        };
        let mem = &mut self.maq.mem;
        mem[..0x100].fill(0xC9);
        mem[0x100..0x4000].fill(0xFF);
        mem[0x4000..].fill(0x00);
        mem[0x38] = 0xFB;
        // Los bloques: direccion, largo y donde estan, hasta una direccion 0.
        if let Some(mut b) = puntero(d, datos + 12) {
            while be16(d, b) != 0 {
                let dir = be16(d, b) as usize;
                let largo = be16(d, b + 2) as usize;
                if init == 0 {
                    init = dir as u16;
                }
                if let Some(origen) = puntero(d, b + 4) {
                    let largo = largo.min(0x10000 - dir).min(d.len() - origen);
                    mem[dir..dir + largo].copy_from_slice(&d[origen..origen + largo]);
                }
                b += 6;
            }
        }
        let programa: Vec<u8> = if interrupcion != 0 {
            // DI; CALL init; IM 1; EI; HALT; CALL interrupcion; JR al IM
            vec![0xF3, 0xCD, init as u8, (init >> 8) as u8, 0xED, 0x56, 0xFB, 0x76, 0xCD, interrupcion as u8, (interrupcion >> 8) as u8, 0x18, 0xF7]
        } else {
            // DI; CALL init; IM 2; EI; HALT; JR al IM
            vec![0xF3, 0xCD, init as u8, (init >> 8) as u8, 0xED, 0x5E, 0xFB, 0x76, 0x18, 0xFA]
        };
        mem[..programa.len()].copy_from_slice(&programa);
        self.cpu = Z80::nuevo();
        let c = &mut self.cpu;
        (c.a, c.b, c.d, c.h) = (alto, alto, alto, alto);
        (c.f, c.c, c.e, c.l) = (bajo, bajo, bajo, bajo);
        c.alt = [alto, bajo, alto, bajo, alto, bajo, alto, bajo];
        c.ix = (alto as u16) << 8 | bajo as u16;
        c.iy = c.ix;
        c.i = 3;
        c.sp = pila;
        c.pc = 0;
        self.maq.ay = Ay::nuevo();
        self.maq.elegido = 0;
        self.maq.altavoz = false;
        self.maq.cpc = false;
        self.era_cpc = false;
        self.remuestreo = Remuestreo::nuevo(Self::relojes(false).0);
        self.t_cpu = 0;
        // El primer cuadro entero es para INIT.
        self.t_cuadro = Self::relojes(false).2;
        self.quedan = (cuadros > 0).then(|| cuadros * HZ as u64 / 50);
        self.ficha = Ficha {
            formato: "AY (Z80 + AY-3-8910)".into(),
            titulo: e.nombre.clone(),
            juego: self.comentario.clone(),
            autor: self.autor.clone(),
            sistema: "ZX Spectrum".into(),
            muestras: self.quedan,
            en_bucle: false,
        };
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Un `.ay` con dos canciones. La primera es de Spectrum 128: INIT pone
    /// un tono de 440 Hz en el canal A y dura un segundo. La segunda es de
    /// 48K, sin rutina de interrupcion: INIT se queda dando palmas al
    /// altavoz a 1000 Hz, y no dice cuanto dura.
    pub fn ay_de_prueba() -> Vec<u8> {
        // El codigo, cargado en 0x8000.
        let mut codigo = Vec::new();
        // INIT 1 (0x8000): escribe los registros 0, 1, 7 y 8 del AY.
        for (reg, valor) in [(0u8, 252u8), (1, 0), (7, 0xFE), (8, 15)] {
            // LD BC,0xFFFD; LD A,reg; OUT (C),A; LD B,0xBF; LD A,valor; OUT (C),A
            codigo.extend_from_slice(&[0x01, 0xFD, 0xFF, 0x3E, reg, 0xED, 0x79, 0x06, 0xBF, 0x3E, valor, 0xED, 0x79]);
        }
        codigo.push(0xC9);
        let interrupcion = 0x8000 + codigo.len() as u16;
        codigo.push(0xC9);
        let init2 = 0x8000 + codigo.len() as u16;
        // INIT 2: XOR A; bucle: XOR 0x10; OUT (0xFE),A; LD B,131; DJNZ $;
        // JP bucle.  Medio periodo: 7 + 11 + 7 + 130x13 + 8 + 10 = 1733 T
        // -> 3546900 / (2 x 1733) = 1023 Hz.
        codigo.extend_from_slice(&[0xAF, 0xEE, 0x10, 0xD3, 0xFE, 0x06, 131, 0x10, 0xFE, 0xC3]);
        codigo.extend_from_slice(&(init2 + 1).to_le_bytes());

        let mut d = b"ZXAYEMUL".to_vec();
        d.extend_from_slice(&[0, 0, 0, 0]); // version, reproductor, especial
        d.extend_from_slice(&[0, 0, 0, 0]); // autor y comentario: se ponen luego
        d.extend_from_slice(&[1, 0]); // dos canciones, empieza la primera
        d.extend_from_slice(&[0, 2]); // la tabla, justo detras
        // La tabla: nombre y datos de cada una.
        let tabla = d.len();
        d.extend_from_slice(&[0; 8]);
        let apuntar = |d: &mut Vec<u8>, donde: usize| {
            let rel = (d.len() as i64 - donde as i64) as i16;
            d[donde..donde + 2].copy_from_slice(&rel.to_be_bytes());
        };
        apuntar(&mut d, 12);
        d.extend_from_slice(b"Alguien\0");
        apuntar(&mut d, 14);
        d.extend_from_slice(b"Juego de Spectrum\0");
        let bloque_de_codigo = |d: &mut Vec<u8>| {
            // Direccion, largo, puntero al codigo (se rellena despues) y fin.
            let aqui = d.len();
            d.extend_from_slice(&0x8000u16.to_be_bytes());
            d.extend_from_slice(&(codigo.len() as u16).to_be_bytes());
            d.extend_from_slice(&[0, 0, 0, 0]);
            aqui + 4
        };
        let mut pendientes = Vec::new();
        for (i, (nombre, cuadros, init, int)) in [("Con AY", 50u16, 0x8000u16, interrupcion), ("Con altavoz", 0, init2, 0)].into_iter().enumerate() {
            apuntar(&mut d, tabla + i * 4);
            d.extend_from_slice(nombre.as_bytes());
            d.push(0);
            apuntar(&mut d, tabla + i * 4 + 2);
            let datos = d.len();
            d.extend_from_slice(&[0, 1, 2, 3]);
            d.extend_from_slice(&cuadros.to_be_bytes());
            d.extend_from_slice(&[0, 0, 0, 0]); // fundido, registros
            d.extend_from_slice(&[0, 0, 0, 0]); // punteros a puntos y bloques
            apuntar(&mut d, datos + 10);
            d.extend_from_slice(&0xF000u16.to_be_bytes());
            d.extend_from_slice(&init.to_be_bytes());
            d.extend_from_slice(&int.to_be_bytes());
            apuntar(&mut d, datos + 12);
            pendientes.push(bloque_de_codigo(&mut d));
        }
        for p in pendientes {
            apuntar(&mut d, p);
        }
        d.extend_from_slice(&codigo);
        d
    }

    #[test]
    fn spectrum_con_ay_y_con_altavoz() {
        let mut c = crate::abrir(&ay_de_prueba()).unwrap();
        let f = c.ficha().clone();
        assert_eq!((f.titulo.as_str(), f.autor.as_str(), f.juego.as_str(), f.sistema.as_str()), ("Con AY", "Alguien", "Juego de Spectrum", "ZX Spectrum"));
        assert_eq!(f.muestras, Some(44100));
        assert_eq!(c.subcanciones(), 2);
        let mut s = vec![0i16; 100_000];
        // Dura lo que dice: un segundo justo, y luego nada.
        assert_eq!(c.tocar(&mut s), 44100);
        assert_eq!(c.tocar(&mut s), 0);
        // El primer cuadro es de INIT: se mide lo de despues.
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..88200], 0);
        assert!((hz - 439.8).abs() < 2.0, "{hz} Hz");
        c.elegir(1);
        assert_eq!(c.ficha().titulo, "Con altavoz");
        assert_eq!(c.ficha().muestras, None);
        assert_eq!(c.tocar(&mut s), 50_000);
        let hz = crate::pruebas_comunes::frecuencia(&s, 1);
        assert!((hz - 1023.3).abs() < 3.0, "{hz} Hz");
    }

    #[test]
    fn un_amstrad_se_reconoce_por_sus_puertos() {
        // INIT: registro 0 = 142, 1 = 0, 7 = 0xFE, 8 = 15 por los puertos
        // del CPC. Con su reloj de 1 MHz: 1000000 / (16 x 142) = 440,1 Hz.
        let mut codigo = Vec::new();
        for (reg, valor) in [(0u8, 142u8), (1, 0), (7, 0xFE), (8, 15)] {
            // LD B,0xF4; LD A,reg; OUT (C),A; LD B,0xF6; LD A,0xC0; OUT (C),A;
            // XOR A; OUT (C),A; LD B,0xF4; LD A,valor; OUT (C),A; LD B,0xF6;
            // LD A,0x80; OUT (C),A; XOR A; OUT (C),A
            codigo.extend_from_slice(&[0x06, 0xF4, 0x3E, reg, 0xED, 0x79, 0x06, 0xF6, 0x3E, 0xC0, 0xED, 0x79, 0xAF, 0xED, 0x79]);
            codigo.extend_from_slice(&[0x06, 0xF4, 0x3E, valor, 0xED, 0x79, 0x06, 0xF6, 0x3E, 0x80, 0xED, 0x79, 0xAF, 0xED, 0x79]);
        }
        codigo.push(0xC9);
        let mut d = ay_de_prueba();
        let l = d.len();
        // El codigo de prueba ocupa el final del fichero: se cambia por este.
        let viejo = l - (4 * 13 + 2 + 12);
        d.truncate(viejo);
        d.extend_from_slice(&codigo);
        d.resize(viejo + 4 * 13 + 2 + 12, 0);
        d.extend_from_slice(&codigo[4 * 13 + 2 + 12..]);
        // El largo del bloque de la primera cancion ya no vale: se alarga.
        let mut c = AyEmul::abrir(&d).unwrap();
        // Se carga a mano entero, que el bloque decia otro largo.
        c.maq.mem[0x8000..0x8000 + codigo.len()].copy_from_slice(&codigo);
        let mut s = vec![0i16; 88200];
        assert_eq!(c.tocar(&mut s), 44100);
        assert_eq!(c.ficha().sistema, "Amstrad CPC");
        let hz = crate::pruebas_comunes::frecuencia(&s[8000..], 0);
        assert!((hz - 440.1).abs() < 2.0, "{hz} Hz");
    }
}
