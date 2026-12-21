//! El formato SAP: la musica de un programa de Atari de 8 bits con la rutina
//! que la toca. Se ejecuta en un 6502 y lo que escribe en el POKEY suena.
//!
//! El fichero empieza con una cabecera de texto (`AUTHOR "..."`, `NAME`,
//! `SONGS`, `DEFSONG`, `TYPE`, `INIT`, `PLAYER`, `MUSIC`, `FASTPLAY`,
//! `STEREO`, `TIME` por cancion...) y sigue con el programa en el formato de
//! los ejecutables de Atari: 0xFFFF y bloques con su direccion de principio
//! y de final.
//!
//! El tipo dice como se llama a la rutina:
//!   * B: `INIT` con el numero de cancion en A, y `PLAYER` a cada cuadro;
//!   * C: `PLAYER + 3` con A = 0x70 y la direccion de `MUSIC` en X e Y,
//!     luego `PLAYER + 3` con A = 0 y la cancion en X, y `PLAYER + 6` a cada
//!     cuadro.
//! Los tipos D y S (programas que necesitan las interrupciones de pantalla
//! o tocan muestras) todavia no se tocan.
//!
//! Un cuadro son 312 lineas de 114 ciclos (un Atari PAL), o las que diga
//! `FASTPLAY`. Con `STEREO` hay un segundo POKEY en 0xD210, a la derecha.

use crate::m6502::{Bus, M6502};
use crate::pokey::Pokey;
use crate::{a_i16, Cancion, Fallo, Ficha, HZ};

const RELOJ: u32 = 1_773_447;
const TRAMPA: u16 = 0xD7FF;

pub fn es_sap(d: &[u8]) -> bool {
    d.starts_with(b"SAP\r\n") || d.starts_with(b"SAP\n")
}

struct Maquina {
    mem: Vec<u8>,
    pokey: [Pokey; 2],
    estereo: bool,
    linea: u8,
}

impl Bus for Maquina {
    fn leer(&mut self, d: u16) -> u8 {
        match d {
            0xD200..=0xD2FF if d & 15 == 10 => self.pokey[0].azar(),
            // La linea de pantalla (entre dos): avanza cada vez que se mira,
            // para quien espere a una.
            0xD40B => {
                self.linea = self.linea.wrapping_add(1) % 156;
                self.linea
            }
            _ => self.mem[d as usize],
        }
    }
    fn escribir(&mut self, d: u16, v: u8) {
        match d {
            0xD200..=0xD2FF => {
                let cual = if self.estereo && d & 0x10 != 0 { 1 } else { 0 };
                self.pokey[cual].escribir(d as u8 & 15, v);
                // Sin estereo, los dos son el mismo chip.
                if !self.estereo {
                    self.pokey[1].escribir(d as u8 & 15, v);
                }
            }
            _ => self.mem[d as usize] = v,
        }
    }
}

pub struct Sap {
    imagen: Vec<u8>,
    cpu: M6502,
    maq: Maquina,
    tipo: u8,
    init: u16,
    player: u16,
    music: u16,
    canciones: u32,
    primera: u32,
    actual: u32,
    tiempos: Vec<Option<u64>>,
    quedan: Option<u64>,
    por_cuadro: f64,
    falta: f64,
    ficha: Ficha,
}

impl Sap {
    pub fn abrir(d: &[u8]) -> Result<Sap, Fallo> {
        if !es_sap(d) {
            return Err(Fallo::Desconocido);
        }
        // La cabecera: lineas de texto hasta el primer 0xFF.
        let fin = d.iter().position(|b| *b == 0xFF).ok_or_else(|| Fallo::Roto("no trae programa detras de la cabecera".into()))?;
        let texto: String = d[..fin].iter().map(|b| *b as char).collect();
        let (mut autor, mut nombre) = (String::new(), String::new());
        let (mut canciones, mut primera, mut tipo, mut lineas, mut estereo) = (1u32, 0u32, b'?', 312u32, false);
        let (mut init, mut player, mut music) = (0u16, 0u16, 0u16);
        let mut tiempos = Vec::new();
        for linea in texto.lines() {
            let (clave, valor) = linea.trim().split_once(' ').unwrap_or((linea.trim(), ""));
            let valor = valor.trim();
            let entre_comillas = || valor.trim_matches('"').trim().to_string();
            let hex = || u16::from_str_radix(valor, 16).unwrap_or(0);
            match clave {
                "AUTHOR" => autor = entre_comillas(),
                "NAME" => nombre = entre_comillas(),
                "SONGS" => canciones = valor.parse().unwrap_or(1).clamp(1, 255),
                "DEFSONG" => primera = valor.parse().unwrap_or(0),
                "TYPE" => tipo = valor.bytes().next().unwrap_or(b'?'),
                "FASTPLAY" => lineas = valor.parse().unwrap_or(312).clamp(1, 312),
                "STEREO" => estereo = true,
                "INIT" => init = hex(),
                "PLAYER" => player = hex(),
                "MUSIC" => music = hex(),
                "TIME" => {
                    // mm:ss(.mmm), quiza seguido de LOOP.
                    let t = valor.split_whitespace().next().unwrap_or("");
                    let segundos = t.split_once(':').and_then(|(m, s)| Some(m.parse::<f64>().ok()? * 60.0 + s.parse::<f64>().ok()?));
                    tiempos.push(segundos.filter(|s| *s > 0.0).map(|s| (s * HZ as f64) as u64));
                }
                _ => {}
            }
        }
        match tipo {
            b'B' | b'C' => {}
            b'D' | b'S' | b'R' => return Err(Fallo::SinHacer(format!("SAP del tipo {}", tipo as char))),
            _ => return Err(Fallo::Roto("la cabecera no dice de que tipo es".into())),
        }
        if player == 0 || (tipo == b'B' && init == 0) {
            return Err(Fallo::Roto("la cabecera no dice donde estan sus rutinas".into()));
        }
        // El programa: bloques con principio y final; el 0xFFFF de delante
        // es obligatorio en el primero y puede ir en los demas.
        let mut imagen = vec![0u8; 0x10000];
        let mut pos = fin;
        let mut bloques = 0;
        while pos + 4 <= d.len() {
            if d[pos] == 0xFF && d[pos + 1] == 0xFF {
                pos += 2;
                continue;
            }
            let de = u16::from_le_bytes([d[pos], d[pos + 1]]) as usize;
            let a = u16::from_le_bytes([d[pos + 2], d[pos + 3]]) as usize;
            pos += 4;
            if a < de {
                return Err(Fallo::Roto("un bloque acaba antes de empezar".into()));
            }
            let largo = (a - de + 1).min(d.len() - pos);
            imagen[de..de + largo].copy_from_slice(&d[pos..pos + largo]);
            pos += a - de + 1;
            bloques += 1;
        }
        if bloques == 0 {
            return Err(Fallo::Roto("no trae ni un bloque de programa".into()));
        }
        let ficha = Ficha {
            formato: format!("SAP (6502 + POKEY{}, tipo {})", if estereo { " x2" } else { "" }, tipo as char),
            titulo: String::new(),
            juego: nombre,
            autor,
            sistema: "Atari 8 bits".into(),
            muestras: None,
            en_bucle: false,
        };
        let mut s = Sap {
            imagen,
            cpu: M6502::nuevo(),
            maq: Maquina { mem: Vec::new(), pokey: [Pokey::nuevo(RELOJ), Pokey::nuevo(RELOJ)], estereo, linea: 0 },
            tipo,
            init,
            player,
            music,
            canciones,
            primera: primera.min(canciones - 1),
            actual: 0,
            tiempos,
            quedan: None,
            por_cuadro: lineas as f64 * 114.0 * HZ as f64 / RELOJ as f64,
            falta: 0.0,
            ficha,
        };
        s.elegir(s.primera);
        Ok(s)
    }

    fn llamar(&mut self, dir: u16, a: u8, x: u8, y: u8, ciclos: u64) {
        self.cpu.s = 0xFF;
        self.cpu.meter(&mut self.maq, ((TRAMPA - 1) >> 8) as u8);
        self.cpu.meter(&mut self.maq, (TRAMPA - 1) as u8);
        (self.cpu.a, self.cpu.x, self.cpu.y) = (a, x, y);
        self.cpu.pc = dir;
        let hasta = self.cpu.ciclos + ciclos;
        while self.cpu.pc != TRAMPA && self.cpu.ciclos < hasta {
            self.cpu.paso(&mut self.maq);
        }
    }
}

impl Cancion for Sap {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let mut pares = salida.len() / 2;
        if let Some(q) = self.quedan.as_mut() {
            pares = pares.min(*q as usize);
            *q -= pares as u64;
        }
        let play = if self.tipo == b'C' { self.player.wrapping_add(6) } else { self.player };
        for par in salida.chunks_exact_mut(2).take(pares) {
            if self.falta <= 0.0 {
                self.falta += self.por_cuadro;
                let ciclos = (RELOJ as f64 * self.por_cuadro / HZ as f64) as u64;
                self.llamar(play, 0, 0, 0, ciclos * 2);
            }
            self.falta -= 1.0;
            par[0] = a_i16(self.maq.pokey[0].muestra());
            par[1] = a_i16(self.maq.pokey[1].muestra());
        }
        pares
    }

    fn reiniciar(&mut self) {
        self.elegir(self.actual);
    }

    fn subcanciones(&self) -> u32 {
        self.canciones
    }

    fn primera(&self) -> u32 {
        self.primera
    }

    fn elegir(&mut self, n: u32) {
        self.actual = n.min(self.canciones - 1);
        self.quedan = self.tiempos.get(self.actual as usize).copied().flatten();
        self.ficha.muestras = self.quedan;
        self.maq.mem = self.imagen.clone();
        self.maq.pokey = [Pokey::nuevo(RELOJ), Pokey::nuevo(RELOJ)];
        self.cpu = M6502::nuevo();
        self.falta = 0.0;
        let cancion = self.actual as u8;
        if self.tipo == b'C' {
            let entrada = self.player.wrapping_add(3);
            self.llamar(entrada, 0x70, self.music as u8, (self.music >> 8) as u8, 20_000_000);
            self.llamar(entrada, 0x00, cancion, 0, 20_000_000);
        } else {
            self.llamar(self.init, cancion, 0, 0, 20_000_000);
        }
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    #[allow(unused_imports)]
    use super::*;

    /// Un SAP del tipo B con dos canciones: INIT guarda la nota de la
    /// cancion (440 u 880 Hz) y PLAYER la pone en el canal 1.
    pub fn sap_de_prueba() -> Vec<u8> {
        let mut d = b"SAP\r\nAUTHOR \"Alguien\"\r\nNAME \"Un programa de Atari\"\r\nSONGS 2\r\nTYPE B\r\nINIT 2000\r\nPLAYER 2010\r\nTIME 00:01.500\r\nTIME 00:02 LOOP\r\n".to_vec();
        let mut c = vec![0u8; 0x30];
        // INIT: TAX; LDA tabla,X; STA $80; RTS
        c[..7].copy_from_slice(&[0xAA, 0xBD, 0x20, 0x20, 0x85, 0x80, 0x60]);
        // PLAYER: LDA $80; STA $D200; LDA #$AF; STA $D201; RTS
        c[0x10..0x1B].copy_from_slice(&[0xA5, 0x80, 0x8D, 0x00, 0xD2, 0xA9, 0xAF, 0x8D, 0x01, 0xD2, 0x60]);
        c[0x20] = 71;
        c[0x21] = 35;
        d.extend_from_slice(&[0xFF, 0xFF, 0x00, 0x20, 0x2F, 0x20]);
        d.extend(c);
        d
    }

    #[test]
    fn el_programa_corre_y_cada_cancion_dura_lo_que_dice() {
        let mut c = crate::abrir(&sap_de_prueba()).unwrap();
        let f = c.ficha().clone();
        assert_eq!((f.formato.as_str(), f.juego.as_str(), f.autor.as_str()), ("SAP (6502 + POKEY, tipo B)", "Un programa de Atari", "Alguien"));
        assert_eq!((c.subcanciones(), f.muestras), (2, Some(66150)));
        let mut s = vec![0i16; 200_000];
        assert_eq!(c.tocar(&mut s), 66150);
        let hz = crate::pruebas_comunes::frecuencia(&s[..88200], 0);
        assert!((hz - 439.8).abs() < 2.0, "{hz} Hz");
        c.elegir(1);
        assert_eq!(c.ficha().muestras, Some(88200));
        assert_eq!(c.tocar(&mut s), 88200);
        let hz = crate::pruebas_comunes::frecuencia(&s[..88200], 1);
        assert!((hz - 879.7).abs() < 4.0, "{hz} Hz");
        // Los tipos que todavia no, se dicen.
        let mut d2 = sap_de_prueba();
        let p = d2.windows(6).position(|w| w == b"TYPE B").unwrap();
        d2[p + 5] = b'D';
        assert!(matches!(crate::abrir(&d2), Err(Fallo::SinHacer(_))));
    }
}
