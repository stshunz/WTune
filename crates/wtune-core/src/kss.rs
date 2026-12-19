//! El formato KSS: la musica de un juego de MSX con el programa que la toca.
//! Se ejecuta en un Z80 y suena en el AY-3-8910 del ordenador y, si el juego
//! lo llevaba, en el SCC de Konami (el chip de sonido de sus cartuchos).
//!
//! La cabecera (16 bytes; con `KSSX`, algunos mas) dice donde se carga el
//! codigo, las rutinas INIT (con el numero de cancion en A) y PLAY (60 veces
//! por segundo; 50 si es PAL), y los bancos de memoria que van detras: de 16
//! KB, que se eligen por el puerto 0xFE, o de 8 KB, que se eligen escribiendo
//! en 0x9000 y 0xB000 como en un cartucho de Konami.
//!
//! Los puertos del MSX: 0xA0 elige el registro del AY, 0xA1 lo escribe y
//! 0xA2 lo lee. El SCC esta en memoria, de 0x9800 a 0x988F: cuatro ondas de
//! 32 muestras con signo (el quinto canal usa la del cuarto), los periodos
//! (f = reloj / (32 x (P + 1))), los volumenes y que canales suenan. En la
//! pagina cero van las dos rutinas de la BIOS que usan estas musicas para
//! escribir y leer el AY.
//!
//! El formato `KSCC` no dice cuantas canciones hay: se cuentan probandolas
//! (las que al cabo de un segundo no han puesto a sonar nada, no cuentan).
//! El FM del MSX-MUSIC todavia no suena.

use crate::ay::Ay;
use crate::ym2413::Ym2413;
use crate::sn76489::Sn76489;
use crate::z80::{BusZ80, Z80};
use crate::{a_i16, Cancion, Fallo, Ficha, Remuestreo, HZ};

const RELOJ: u32 = 3_579_545;
const TRAMPA: u16 = 0x00F0;

/// El SCC de Konami.
#[derive(Clone)]
struct Scc {
    onda: [[i8; 32]; 5],
    periodo: [u32; 5],
    volumen: [u8; 5],
    activos: u8,
    cuenta: [i32; 5],
    pos: [u8; 5],
}

impl Scc {
    fn nuevo() -> Scc {
        Scc { onda: [[0; 32]; 5], periodo: [0; 5], volumen: [0; 5], activos: 0, cuenta: [0; 5], pos: [0; 5] }
    }

    /// Escribe en su trozo de memoria: `dir` de 0 a 0xFF (desde 0x9800).
    fn escribir(&mut self, dir: u8, v: u8) {
        match dir {
            0x00..=0x7F => {
                let canal = (dir >> 5) as usize;
                self.onda[canal][(dir & 31) as usize] = v as i8;
                // El quinto canal toca la onda del cuarto.
                if canal == 3 {
                    self.onda[4][(dir & 31) as usize] = v as i8;
                }
            }
            0x80..=0x9F => match dir & 15 {
                r @ 0..=9 => {
                    let c = (r / 2) as usize;
                    self.periodo[c] = if r & 1 == 0 { (self.periodo[c] & 0xF00) | v as u32 } else { (self.periodo[c] & 0x0FF) | ((v as u32 & 15) << 8) };
                }
                r @ 10..=14 => self.volumen[(r - 10) as usize] = v & 15,
                _ => self.activos = v & 0x1F,
            },
            _ => {}
        }
    }

    fn suena(&self) -> bool {
        (0..5).any(|c| self.activos & (1 << c) != 0 && self.volumen[c] != 0)
    }

    /// Avanza `ciclos` de reloj y devuelve la mezcla, de -1 a 1.
    fn paso(&mut self, ciclos: i32) -> f64 {
        let mut suma = 0i32;
        for c in 0..5 {
            if self.activos & (1 << c) == 0 {
                continue;
            }
            // Con un periodo por debajo de 9 el chip de verdad se calla.
            if self.periodo[c] > 8 {
                self.cuenta[c] -= ciclos;
                while self.cuenta[c] < 0 {
                    self.cuenta[c] += self.periodo[c] as i32 + 1;
                    self.pos[c] = (self.pos[c] + 1) & 31;
                }
            }
            suma += self.onda[c][self.pos[c] as usize] as i32 * self.volumen[c] as i32;
        }
        suma as f64 / (128.0 * 15.0 * 5.0)
    }
}

struct Maquina {
    ram: Vec<u8>,
    /// Los bancos que van detras del programa, y de que tamano son.
    bancos: Vec<u8>,
    tam_banco: usize,
    primer_banco: usize,
    /// El banco puesto en 0x8000 y (con los de 8 KB) en 0xA000.
    puesto: [Option<usize>; 2],
    ay: Ay,
    elegido: u8,
    scc: Scc,
    sn: Sn76489,
    con_sn: bool,
    /// El FM: el MSX-MUSIC (puertos 0x7C y 0x7D) o el modulo de FM de la
    /// Master System (0xF0 y 0xF1).
    fm: Option<Ym2413>,
    reg_fm: u8,
}

impl Maquina {
    fn poner_banco(&mut self, hueco: usize, numero: u8) {
        let n = (numero as usize).wrapping_sub(self.primer_banco);
        let hay = self.bancos.len() / self.tam_banco.max(1);
        self.puesto[hueco] = (self.tam_banco > 0 && n < hay).then_some(n);
    }
}

impl BusZ80 for Maquina {
    fn leer(&mut self, d: u16) -> u8 {
        if (0x8000..0xC000).contains(&d) && self.tam_banco > 0 {
            let (hueco, dentro) = if self.tam_banco == 0x4000 { (0, d as usize - 0x8000) } else { ((d as usize - 0x8000) / 0x2000, d as usize & 0x1FFF) };
            if let Some(b) = self.puesto[hueco] {
                return self.bancos[b * self.tam_banco + dentro];
            }
        }
        self.ram[d as usize]
    }
    fn escribir(&mut self, d: u16, v: u8) {
        match d {
            0x9000 if self.tam_banco == 0x2000 => self.poner_banco(0, v),
            0xB000 if self.tam_banco == 0x2000 => self.poner_banco(1, v),
            0x9800..=0x98FF => self.scc.escribir(d as u8, v),
            _ => {}
        }
        self.ram[d as usize] = v;
    }
    fn entrada(&mut self, p: u16) -> u8 {
        match p & 0xFF {
            0xA2 => self.ay.reg[(self.elegido & 15) as usize],
            _ => 0xFF,
        }
    }
    fn salida(&mut self, p: u16, v: u8) {
        match p & 0xFF {
            0xA0 => self.elegido = v & 15,
            0xA1 => self.ay.escribir(self.elegido, v),
            0x7E | 0x7F if self.con_sn => self.sn.escribir(v),
            0x7C | 0xF0 => self.reg_fm = v,
            0x7D | 0xF1 => {
                if let Some(fm) = self.fm.as_mut() {
                    fm.escribir(self.reg_fm, v);
                }
            }
            0xFE if self.tam_banco == 0x4000 => self.poner_banco(0, v),
            _ => {}
        }
    }
}

pub struct Kss {
    imagen: Vec<u8>,
    cpu: Z80,
    maq: Maquina,
    rem_ay: Remuestreo,
    rem_sn: Remuestreo,
    init: u16,
    play: u16,
    canciones: u32,
    primera_de_dentro: u32,
    actual: u32,
    por_cuadro: f64,
    falta: f64,
    debe_scc: f64,
    ficha: Ficha,
}

pub fn es_kss(d: &[u8]) -> bool {
    d.len() > 0x10 && (d.starts_with(b"KSCC") || d.starts_with(b"KSSX"))
}

impl Kss {
    pub fn abrir(d: &[u8]) -> Result<Kss, Fallo> {
        if !es_kss(d) {
            return Err(Fallo::Desconocido);
        }
        let le16 = |i: usize| u16::from_le_bytes([d[i], d[i + 1]]);
        let (carga, largo, init, play) = (le16(4) as usize, le16(6) as usize, le16(8), le16(10));
        // La cabecera de mas de los KSSX solo vale si mide lo que tiene que
        // medir (como hace Game Music Emu).
        let extra = if d.starts_with(b"KSSX") && d[0x0E] == 0x10 { 0x10 } else { 0 };
        let inicio = 0x10 + extra;
        if inicio > d.len() || carga + largo > 0x10000 {
            return Err(Fallo::Roto(format!("un programa de {largo} bytes no cabe cargado en {carga:#06x}")));
        }
        let cuerpo = &d[inicio..(inicio + largo).min(d.len())];
        // La memoria: la pagina cero con los RET y las dos rutinas de la
        // BIOS que escriben y leen el AY, y sus saltos en 0x0093 y 0x0096.
        // Como la deja Game Music Emu: la parte de la BIOS llena de RET y el
        // resto a cero, que es con lo que cuentan los programas (los que no
        // inicializan sus variables se quedaban mudos con otra cosa).
        let mut imagen = vec![0u8; 0x10000];
        imagen[..0x4000].fill(0xC9);
        imagen[1..14].copy_from_slice(&[0xD3, 0xA0, 0xF5, 0x7B, 0xD3, 0xA1, 0xF1, 0xC9, 0xD3, 0xA0, 0xDB, 0xA2, 0xC9]);
        imagen[0x93..0x99].copy_from_slice(&[0xC3, 0x01, 0x00, 0xC3, 0x09, 0x00]);
        imagen[carga..carga + cuerpo.len()].copy_from_slice(cuerpo);
        let tam_banco = match d[0x0D] {
            0 => 0,
            n if n & 0x80 != 0 => 0x2000,
            _ => 0x4000,
        };
        let bancos = d.get(inicio + largo..).unwrap_or(&[]).to_vec();
        let chips = d[0x0F];
        let pal = chips & 0x40 != 0;
        // KSSX dice de que cancion a que cancion; KSCC, no.
        let rango = (extra >= 0x10).then(|| (le16(0x18) as u32, le16(0x1A) as u32)).filter(|(a, b)| b >= a);
        let mut k = Kss {
            imagen,
            cpu: Z80::nuevo(),
            maq: Maquina {
                ram: Vec::new(),
                bancos,
                tam_banco,
                primer_banco: d[0x0C] as usize,
                puesto: [None, None],
                ay: Ay::nuevo(),
                elegido: 0,
                scc: Scc::nuevo(),
                sn: Sn76489::nuevo(),
                con_sn: chips & 0x02 != 0,
                fm: (chips & 0x01 != 0).then(|| Ym2413::nuevo(RELOJ)),
                reg_fm: 0,
            },
            rem_ay: Remuestreo::nuevo(RELOJ as f64 / 16.0),
            rem_sn: Remuestreo::nuevo(RELOJ as f64 / 16.0),
            init,
            play,
            canciones: 1,
            primera_de_dentro: rango.map(|r| r.0).unwrap_or(0),
            actual: 0,
            por_cuadro: HZ as f64 / if pal { 50.0 } else { 60.0 },
            falta: 0.0,
            debe_scc: 0.0,
            ficha: Ficha {
                formato: format!("KSS (Z80 + AY-3-8910 + SCC{})", if chips & 0x01 != 0 { " + YM2413" } else { "" }),
                sistema: if chips & 0x02 != 0 { "Sega Master System" } else { "MSX" }.into(),
                ..Default::default()
            },
        };
        k.canciones = match rango {
            Some((a, b)) => (b - a + 1).min(256),
            None => k.contar(),
        };
        k.elegir(0);
        Ok(k)
    }

    fn llamar(&mut self, dir: u16, ciclos: u64) {
        self.cpu.sp = 0xF380;
        self.cpu.meter16(&mut self.maq, TRAMPA);
        self.cpu.pc = dir;
        self.cpu.parada = false;
        let mut gastados = 0;
        while self.cpu.pc != TRAMPA && gastados < ciclos && !self.cpu.parada {
            gastados += self.cpu.paso(&mut self.maq) as u64;
        }
    }

    /// Si algun chip tiene algo sonando.
    fn suena(&self) -> bool {
        let ay = &self.maq.ay.reg;
        (ay[8] | ay[9] | ay[10]) & 0x1F != 0 || self.maq.scc.suena() || (self.maq.con_sn && self.maq.sn.suena()) || self.maq.fm.as_ref().is_some_and(|f| f.suena())
    }

    /// Cuenta las canciones probandolas: se prepara cada una y se la deja
    /// tocar un segundo (solo el programa, sin sacar sonido). La cuenta
    /// llega hasta la ultima que suena, y se deja de buscar tras ocho
    /// seguidas calladas.
    fn contar(&mut self) -> u32 {
        let (mut ultima, mut calladas) = (0u32, 0);
        for n in 0..256u32 {
            self.preparar(n);
            let mut ha_sonado = false;
            for _ in 0..60 {
                self.llamar(self.play, 200_000);
                if self.suena() {
                    ha_sonado = true;
                    break;
                }
            }
            if ha_sonado {
                ultima = n;
                calladas = 0;
            } else {
                calladas += 1;
                if calladas >= 8 {
                    break;
                }
            }
        }
        ultima + 1
    }

    fn preparar(&mut self, n: u32) {
        self.maq.ram = self.imagen.clone();
        self.maq.puesto = [None, None];
        self.maq.ay = Ay::nuevo();
        self.maq.scc = Scc::nuevo();
        self.maq.sn = Sn76489::nuevo();
        if self.maq.fm.is_some() {
            self.maq.fm = Some(Ym2413::nuevo(RELOJ));
        }
        self.cpu = Z80::nuevo();
        self.cpu.a = (self.primera_de_dentro + n) as u8;
        self.llamar(self.init, 60_000_000);
    }
}

impl Cancion for Kss {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        // Ciclos de reloj por cada cuarto de muestra, para el SCC (no es
        // un numero entero: lo que sobra se guarda para el siguiente).
        let por_cuarto = RELOJ as f64 / HZ as f64 / 4.0;
        for par in salida.chunks_exact_mut(2).take(pares) {
            if self.falta <= 0.0 {
                self.falta += self.por_cuadro;
                self.llamar(self.play, (RELOJ as f64 * self.por_cuadro / HZ as f64) as u64 * 2);
            }
            self.falta -= 1.0;
            // El AY del MSX va a la mitad del reloj: un paso suyo cada 16
            // ciclos.
            let ay = loop {
                let [a, b, c] = self.maq.ay.paso();
                if let Some((m, _)) = self.rem_ay.paso((a + b + c) / 3.0, 0.0) {
                    break m;
                }
            };
            let mut scc = 0.0;
            for _ in 0..4 {
                self.debe_scc += por_cuarto;
                let ciclos = self.debe_scc as i32;
                self.debe_scc -= ciclos as f64;
                scc += self.maq.scc.paso(ciclos) / 4.0;
            }
            let mut nivel = ay * 0.6 + scc * 0.9;
            if self.maq.con_sn {
                nivel += loop {
                    let v = self.maq.sn.paso();
                    if let Some((m, _)) = self.rem_sn.paso(v, 0.0) {
                        break m;
                    }
                };
            }
            if let Some(fm) = self.maq.fm.as_mut() {
                nivel += fm.muestra();
            }
            let v = a_i16(nivel);
            par[0] = v;
            par[1] = v;
        }
        pares
    }

    fn reiniciar(&mut self) {
        self.elegir(self.actual);
    }

    fn subcanciones(&self) -> u32 {
        self.canciones
    }

    fn elegir(&mut self, n: u32) {
        self.actual = n.min(self.canciones - 1);
        self.preparar(self.actual);
        self.rem_ay = Remuestreo::nuevo(RELOJ as f64 / 16.0);
        self.rem_sn = Remuestreo::nuevo(RELOJ as f64 / 16.0);
        self.falta = 0.0;
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    #[allow(unused_imports)]
    use super::*;

    /// Un KSS con dos canciones (y nada mas alla): la primera pone un tono
    /// de 440 Hz en el AY por sus puertos; la segunda, una onda cuadrada de
    /// 440 Hz en el primer canal del SCC.
    pub fn kss_de_prueba() -> Vec<u8> {
        let mut c = vec![0u8; 0xA0];
        // INIT (0x4000): LD (0xC000),A; XOR A; LD (0xC001),A; RET
        c[..8].copy_from_slice(&[0x32, 0x00, 0xC0, 0xAF, 0x32, 0x01, 0xC0, 0xC9]);
        // PLAY (0x4010): LD A,(0xC001); OR A; RET NZ; INC A; LD (0xC001),A;
        //   LD A,(0xC000); OR A; JP NZ,0x4060; y los cuatro registros del AY.
        let mut p = vec![0x3A, 0x01, 0xC0, 0xB7, 0xC0, 0x3C, 0x32, 0x01, 0xC0, 0x3A, 0x00, 0xC0, 0xB7, 0xC2, 0x60, 0x40];
        for (reg, valor) in [(0u8, 254u8), (1, 0), (7, 0xFE), (8, 15)] {
            p.extend_from_slice(&[0x3E, reg, 0xD3, 0xA0, 0x3E, valor, 0xD3, 0xA1]);
        }
        p.push(0xC9);
        c[0x10..0x10 + p.len()].copy_from_slice(&p);
        // 0x4060: CP 1; RET NZ; la onda (16 arriba y 16 abajo), el periodo
        // 253, el volumen y el canal.
        let s: Vec<u8> = vec![
            0xFE, 0x01, 0xC0, 0x21, 0x00, 0x98, 0x06, 0x10, 0x3E, 0x7F, 0x77, 0x23, 0x10, 0xFC, 0x06, 0x10, 0x3E, 0x80, 0x77, 0x23, 0x10, 0xFC, 0x3E, 253, 0x32,
            0x80, 0x98, 0xAF, 0x32, 0x81, 0x98, 0x3E, 0x0F, 0x32, 0x8A, 0x98, 0x3E, 0x01, 0x32, 0x8F, 0x98, 0xC9,
        ];
        c[0x60..0x60 + s.len()].copy_from_slice(&s);
        let mut d = b"KSCC".to_vec();
        d.extend_from_slice(&0x4000u16.to_le_bytes());
        d.extend_from_slice(&(c.len() as u16).to_le_bytes());
        d.extend_from_slice(&0x4000u16.to_le_bytes());
        d.extend_from_slice(&0x4010u16.to_le_bytes());
        d.extend_from_slice(&[0, 0, 0, 0]);
        d.extend(c);
        d
    }

    #[test]
    fn el_ay_por_sus_puertos_y_el_scc_en_memoria() {
        let mut c = crate::abrir(&kss_de_prueba()).unwrap();
        assert_eq!(c.ficha().sistema, "MSX");
        // No dice cuantas son: se han contado dos.
        assert_eq!(c.subcanciones(), 2);
        let mut s = vec![0i16; 88200];
        assert_eq!(c.tocar(&mut s), 44100);
        // 1789772 / (16 x 254) = 440,4 Hz.
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..], 0);
        assert!((hz - 440.4).abs() < 2.0, "{hz} Hz");
        c.elegir(1);
        c.tocar(&mut s);
        // 3579545 / (32 x 254) = 440,4 Hz.
        let hz = crate::pruebas_comunes::frecuencia(&s[4000..], 0);
        assert!((hz - 440.4).abs() < 2.0, "{hz} Hz");
        assert!(s.iter().any(|v| *v > 3000) && s.iter().any(|v| *v < -3000));
    }
}
