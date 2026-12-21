//! El SID de MOS (6581 / 8580), el chip de sonido del Commodore 64, y el
//! formato `.sid` (PSID), que es la musica de un programa de C64 con la
//! rutina que la toca.
//!
//! El chip, segun su hoja de datos y lo que se sabe de el por dentro:
//!
//!   * tres voces, cada una un acumulador de 24 bits al que se suma su
//!     frecuencia a cada ciclo de reloj (f = registro x reloj / 2^24). De el
//!     salen las cuatro ondas: sierra (sus 12 bits altos), triangulo (los
//!     mismos, doblados por el bit alto), pulso (segun pasen del ancho de
//!     pulso) y ruido (un registro de 23 bits que avanza cuando sube el bit
//!     19). Varias ondas a la vez se combinan con un Y logico;
//!   * la sincronizacion (una voz vuelve a empezar cuando lo hace su vecina)
//!     y la modulacion en anillo (el triangulo se dobla con el bit alto de
//!     la vecina);
//!   * una envolvente ADSR por voz, con los tiempos de la hoja de datos y la
//!     caida exponencial por tramos;
//!   * un filtro de estado variable (paso bajo, banda y alto) por el que se
//!     manda la voz que se quiera, y el volumen general.
//!
//! El filtro se calcula a la frecuencia de salida y con la curva lineal del
//! 8580; el de un 6581 de verdad es distinto en cada chip. Las muestras
//! tocadas a golpe de volumen («digis») no suenan.
//!
//! El formato: una cabecera (big-endian) con donde se carga, las rutinas
//! INIT (con el numero de cancion en A) y PLAY, cuantas canciones hay, y si
//! cada una va al ritmo de la pantalla (50 Hz) o del temporizador del C64.
//! Si PLAY es cero, la cancion pone su propia rutina de interrupcion y es
//! esa la que se llama. Los RSID, que piden un C64 entero, no se tocan.

use crate::m6502::{Bus, M6502};
use crate::{a_i16, Cancion, Fallo, Ficha, HZ};

const RELOJ_PAL: u32 = 985_248;
const RELOJ_NTSC: u32 = 1_022_727;
/// Ciclos por paso de la envolvente, segun el valor de ataque, caida o
/// relajacion.
const TASAS: [u32; 16] = [9, 32, 63, 95, 149, 220, 267, 313, 392, 977, 1954, 3126, 3907, 11720, 19532, 31251];

#[derive(Clone, Default)]
struct Voz {
    acumulado: u32,
    frecuencia: u32,
    ancho: u32,
    control: u8,
    ad: u8,
    sr: u8,
    ruido: u32,
    // La envolvente.
    nivel: u8,
    fase: u8, // 0 ataque, 1 caida y sostenido, 2 relajacion
    cuenta: u32,
    cuenta_exp: u8,
    /// Si el acumulador ha dado la vuelta en este ciclo (para sincronizar a
    /// la vecina).
    vuelta: bool,
}

impl Voz {
    fn nueva() -> Voz {
        Voz { ruido: 0x7F_FFF8, fase: 2, ..Default::default() }
    }

    fn reloj_envolvente(&mut self) {
        let tasa = match self.fase {
            0 => self.ad >> 4,
            1 => self.ad & 15,
            _ => self.sr & 15,
        };
        self.cuenta += 1;
        if self.cuenta < TASAS[tasa as usize] {
            return;
        }
        self.cuenta = 0;
        if self.fase == 0 {
            self.nivel = self.nivel.saturating_add(1);
            if self.nivel == 255 {
                self.fase = 1;
            }
            return;
        }
        // La caida es exponencial a tramos: cuanto mas abajo, mas despacio.
        let cada = match self.nivel {
            94..=255 => 1,
            55..=93 => 2,
            27..=54 => 4,
            15..=26 => 8,
            7..=14 => 16,
            1..=6 => 30,
            0 => 1,
        };
        self.cuenta_exp += 1;
        if self.cuenta_exp < cada {
            return;
        }
        self.cuenta_exp = 0;
        let sostenido = (self.sr >> 4) * 17;
        if self.fase == 1 && self.nivel <= sostenido {
            return;
        }
        self.nivel = self.nivel.saturating_sub(1);
    }

    /// La onda, de 0 a 4095. `vecina` es el bit alto del acumulador de la
    /// voz de la que cuelga la modulacion en anillo.
    fn onda(&self, vecina: bool) -> u32 {
        let alto = self.acumulado >> 12;
        let mut v = 0xFFF;
        let c = self.control;
        if c & 0xF0 == 0 {
            return 0x800;
        }
        if c & 0x10 != 0 {
            let doblar = (self.acumulado & 0x80_0000 != 0) ^ (c & 0x04 != 0 && vecina);
            v &= ((if doblar { !alto } else { alto }) << 1) & 0xFFF;
        }
        if c & 0x20 != 0 {
            v &= alto;
        }
        if c & 0x40 != 0 {
            v &= if c & 0x08 != 0 || alto >= self.ancho { 0xFFF } else { 0 };
        }
        if c & 0x80 != 0 {
            let r = self.ruido;
            let bits = ((r >> 22) & 1) << 11
                | ((r >> 20) & 1) << 10
                | ((r >> 16) & 1) << 9
                | ((r >> 13) & 1) << 8
                | ((r >> 11) & 1) << 7
                | ((r >> 7) & 1) << 6
                | ((r >> 4) & 1) << 5
                | ((r >> 2) & 1) << 4;
            v &= bits;
        }
        v
    }
}

#[derive(Clone)]
pub struct Sid {
    v: [Voz; 3],
    corte: u32,
    resonancia: u8,
    /// Que voces van por el filtro, y que salidas del filtro se oyen.
    por_filtro: u8,
    modo: u8,
    volumen: u8,
    // El estado del filtro.
    bajo: f64,
    banda: f64,
    por_muestra: f64,
    fase: f64,
    suma: (f64, f64),
    cuantos: u32,
}

impl Sid {
    pub fn nuevo(reloj: u32) -> Sid {
        Sid {
            v: [Voz::nueva(), Voz::nueva(), Voz::nueva()],
            corte: 0,
            resonancia: 0,
            por_filtro: 0,
            modo: 0,
            volumen: 0,
            bajo: 0.0,
            banda: 0.0,
            por_muestra: reloj as f64 / HZ as f64,
            fase: 0.0,
            suma: (0.0, 0.0),
            cuantos: 0,
        }
    }

    /// Escribe un registro, de 0 a 24.
    pub fn escribir(&mut self, reg: u8, valor: u8) {
        let reg = reg & 0x1F;
        if reg < 21 {
            let voz = &mut self.v[(reg / 7) as usize];
            match reg % 7 {
                0 => voz.frecuencia = (voz.frecuencia & 0xFF00) | valor as u32,
                1 => voz.frecuencia = (voz.frecuencia & 0x00FF) | (valor as u32) << 8,
                2 => voz.ancho = (voz.ancho & 0xF00) | valor as u32,
                3 => voz.ancho = (voz.ancho & 0x0FF) | ((valor as u32 & 15) << 8),
                4 => {
                    let (antes, ahora) = (voz.control & 1 != 0, valor & 1 != 0);
                    if ahora && !antes {
                        voz.fase = 0;
                        voz.cuenta = 0;
                    } else if !ahora && antes {
                        voz.fase = 2;
                        voz.cuenta = 0;
                    }
                    // El bit de prueba para el oscilador y rearma el ruido.
                    if valor & 0x08 != 0 {
                        voz.acumulado = 0;
                        voz.ruido = 0x7F_FFF8;
                    }
                    voz.control = valor;
                }
                5 => voz.ad = valor,
                _ => voz.sr = valor,
            }
            return;
        }
        match reg {
            21 => self.corte = (self.corte & 0x7F8) | (valor as u32 & 7),
            22 => self.corte = (self.corte & 7) | (valor as u32) << 3,
            23 => {
                self.resonancia = valor >> 4;
                self.por_filtro = valor & 7;
            }
            24 => {
                self.modo = valor >> 4;
                self.volumen = valor & 15;
            }
            _ => {}
        }
    }

    /// Lo que se lee de los registros 27 y 28: la onda y la envolvente de
    /// la tercera voz (hay musicas que lo usan para sacar numeros al azar).
    pub fn leer(&self, reg: u8) -> u8 {
        match reg & 0x1F {
            27 => (self.v[2].onda(self.v[1].acumulado & 0x80_0000 != 0) >> 4) as u8,
            28 => self.v[2].nivel,
            _ => 0,
        }
    }

    #[inline]
    fn ciclo(&mut self) {
        for i in 0..3 {
            let voz = &mut self.v[i];
            voz.vuelta = false;
            if voz.control & 0x08 == 0 {
                let antes = voz.acumulado;
                voz.acumulado = (antes + voz.frecuencia) & 0xFF_FFFF;
                voz.vuelta = voz.acumulado < antes;
                // El ruido avanza cuando sube el bit 19.
                if antes & 0x08_0000 == 0 && voz.acumulado & 0x08_0000 != 0 {
                    let entra = ((voz.ruido >> 22) ^ (voz.ruido >> 17)) & 1;
                    voz.ruido = ((voz.ruido << 1) | entra) & 0x7F_FFFF;
                }
            }
            voz.reloj_envolvente();
        }
        // La sincronizacion: cada voz se rearma cuando da la vuelta la
        // anterior (la 1 cuelga de la 3).
        for i in 0..3 {
            let fuente = (i + 2) % 3;
            if self.v[i].control & 0x02 != 0 && self.v[fuente].vuelta {
                self.v[i].acumulado = 0;
            }
        }
        let (mut directo, mut filtrado) = (0.0, 0.0);
        for i in 0..3 {
            let vecina = self.v[(i + 2) % 3].acumulado & 0x80_0000 != 0;
            let voz = &self.v[i];
            let salida = (voz.onda(vecina) as i32 - 0x800) as f64 * voz.nivel as f64;
            if self.por_filtro & (1 << i) != 0 {
                filtrado += salida;
            } else if !(i == 2 && self.modo & 0x08 != 0) {
                // El bit 3 del modo quita la tercera voz de la salida.
                directo += salida;
            }
        }
        self.suma.0 += directo;
        self.suma.1 += filtrado;
        self.cuantos += 1;
    }

    /// La muestra siguiente, de -1 a 1.
    pub fn muestra(&mut self) -> f64 {
        self.fase += self.por_muestra;
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            self.ciclo();
        }
        // Tres voces de +-2048 por 255 de envolvente.
        let n = self.cuantos.max(1) as f64 * (2048.0 * 255.0 * 3.0);
        let (directo, entrada) = (self.suma.0 / n, self.suma.1 / n);
        self.suma = (0.0, 0.0);
        self.cuantos = 0;
        // El filtro, dos veces por muestra para que aguante cortes altos.
        let hz = 30.0 + self.corte as f64 * 5.8;
        let f = 2.0 * (std::f64::consts::PI * hz / (HZ as f64 * 2.0)).sin();
        let q = 1.41 - self.resonancia as f64 / 15.0 * 1.2;
        let mut alto = 0.0;
        for _ in 0..2 {
            self.bajo += f * self.banda;
            alto = entrada - self.bajo - q * self.banda;
            self.banda += f * alto;
        }
        let mut salida = directo;
        if self.modo & 1 != 0 {
            salida += self.bajo;
        }
        if self.modo & 2 != 0 {
            salida += self.banda;
        }
        if self.modo & 4 != 0 {
            salida += alto;
        }
        // Tres voces a tope no llegan a llenar la escala: queda holgura
        // para lo que anade la resonancia del filtro. Con mas ganancia las
        // canciones que usan las tres a todo volumen recortaban.
        salida * self.volumen as f64 / 15.0 * 0.85
    }
}

// --- el formato -------------------------------------------------------------

/// Adonde vuelven las rutinas: una direccion en la que no se ejecuta nada.
const TRAMPA: u16 = 0xD7F0;

pub fn es_sid(d: &[u8]) -> bool {
    d.len() > 0x7C && (d.starts_with(b"PSID") || d.starts_with(b"RSID"))
}

struct C64 {
    mem: Vec<u8>,
    sid: Sid,
    linea: u16,
}

impl Bus for C64 {
    fn leer(&mut self, d: u16) -> u8 {
        match d {
            0xD400..=0xD7FF if d & 0x1F >= 27 => self.sid.leer(d as u8),
            // La linea de pantalla: avanza cada vez que se mira.
            0xD012 => {
                self.linea = (self.linea + 1) % 312;
                self.linea as u8
            }
            0xD011 => ((self.linea >> 1) & 0x80) as u8 | 0x1B,
            _ => self.mem[d as usize],
        }
    }
    fn escribir(&mut self, d: u16, v: u8) {
        if (0xD400..=0xD7FF).contains(&d) {
            self.sid.escribir(d as u8, v);
        }
        self.mem[d as usize] = v;
    }
}

pub struct SidFichero {
    imagen: Vec<u8>,
    cpu: M6502,
    c64: C64,
    reloj: u32,
    init: u16,
    play: u16,
    canciones: u32,
    primera: u32,
    actual: u32,
    /// Un bit por cancion: si va con el temporizador en vez de la pantalla.
    velocidad: u32,
    falta: f64,
    a_medias: bool,
    ficha: Ficha,
}

fn texto(d: &[u8]) -> String {
    let fin = d.iter().position(|b| *b == 0).unwrap_or(d.len());
    d[..fin].iter().map(|b| *b as char).collect::<String>().trim().to_string()
}

impl SidFichero {
    pub fn abrir(d: &[u8]) -> Result<SidFichero, Fallo> {
        if !es_sid(d) {
            return Err(Fallo::Desconocido);
        }
        if d.starts_with(b"RSID") {
            return Err(Fallo::SinHacer("SID del tipo RSID (piden un Commodore 64 entero)".into()));
        }
        let be16 = |i: usize| u16::from_be_bytes([d[i], d[i + 1]]);
        let version = be16(4);
        let inicio = be16(6) as usize;
        let (mut carga, mut init, play) = (be16(8), be16(10), be16(12));
        let canciones = be16(14).max(1) as u32;
        let velocidad = u32::from_be_bytes([d[18], d[19], d[20], d[21]]);
        let mut cuerpo = d.get(inicio..).ok_or_else(|| Fallo::Roto("la cabecera dice que los datos empiezan fuera del fichero".into()))?;
        if carga == 0 {
            // La direccion de carga va delante de los datos.
            if cuerpo.len() < 3 {
                return Err(Fallo::Roto("no trae programa".into()));
            }
            carga = u16::from_le_bytes([cuerpo[0], cuerpo[1]]);
            cuerpo = &cuerpo[2..];
        }
        if init == 0 {
            init = carga;
        }
        if cuerpo.is_empty() || carga as usize + cuerpo.len() > 0x10000 {
            return Err(Fallo::Roto(format!("un programa de {} bytes no cabe cargado en {carga:#06x}", cuerpo.len())));
        }
        // La memoria: donde iria el sistema del C64, todo RTS, y lo justo
        // de su atencion a las interrupciones para las canciones que ponen
        // la suya.
        let mut imagen = vec![0u8; 0x10000];
        imagen[0xE000..].fill(0x60);
        imagen[0xA000..0xC000].fill(0x60);
        // 0xFF48: PHA; TXA; PHA; TYA; PHA; JMP ($0314)
        imagen[0xFF48..0xFF50].copy_from_slice(&[0x48, 0x8A, 0x48, 0x98, 0x48, 0x6C, 0x14, 0x03]);
        // 0xEA31: JMP $EA81.  0xEA81: PLA; TAY; PLA; TAX; PLA; RTI
        imagen[0xEA31..0xEA34].copy_from_slice(&[0x4C, 0x81, 0xEA]);
        imagen[0xEA81..0xEA87].copy_from_slice(&[0x68, 0xA8, 0x68, 0xAA, 0x68, 0x40]);
        imagen[0x0314..0x0316].copy_from_slice(&[0x31, 0xEA]);
        imagen[0xFFFE..].copy_from_slice(&[0x48, 0xFF]);
        imagen[0x01] = 0x37;
        imagen[carga as usize..carga as usize + cuerpo.len()].copy_from_slice(cuerpo);
        // El reloj: el de un C64 PAL, salvo que la cancion diga que es NTSC.
        let ntsc = version >= 2 && (be16(0x76) >> 2) & 3 == 2;
        let reloj = if ntsc { RELOJ_NTSC } else { RELOJ_PAL };
        let ficha = Ficha {
            formato: format!("SID (6502 + SID{})", if ntsc { ", NTSC" } else { "" }),
            titulo: texto(&d[0x16..0x36]),
            juego: texto(&d[0x56..0x76]),
            autor: texto(&d[0x36..0x56]),
            sistema: "Commodore 64".into(),
            muestras: None,
            en_bucle: false,
        };
        let mut s = SidFichero {
            imagen,
            cpu: M6502::nuevo(),
            c64: C64 { mem: Vec::new(), sid: Sid::nuevo(reloj), linea: 0 },
            reloj,
            init,
            play,
            canciones,
            primera: (be16(16) as u32).saturating_sub(1).min(canciones - 1),
            actual: 0,
            velocidad,
            falta: 0.0,
            a_medias: false,
            ficha,
        };
        s.elegir(s.primera);
        Ok(s)
    }

    fn correr(&mut self, ciclos: u64) {
        let hasta = self.cpu.ciclos + ciclos;
        while self.cpu.pc != TRAMPA && self.cpu.ciclos < hasta {
            self.cpu.paso(&mut self.c64);
        }
        self.a_medias = self.cpu.pc != TRAMPA;
    }

    /// Los tics por segundo de la cancion en curso.
    fn tics_hz(&self) -> f64 {
        let con_temporizador = self.velocidad & (1 << self.actual.min(31)) != 0;
        let pantalla = if self.reloj == RELOJ_NTSC { 60.0 } else { 50.0 };
        if !con_temporizador {
            return pantalla;
        }
        // El temporizador A del primer CIA, si la cancion lo ha puesto; si
        // no, los 60 Hz con los que arranca el sistema.
        let cuenta = self.c64.mem[0xDC04] as u32 | (self.c64.mem[0xDC05] as u32) << 8;
        if cuenta < 100 {
            60.0
        } else {
            self.reloj as f64 / (cuenta as f64 + 1.0)
        }
    }

    fn tic(&mut self, ciclos: u64) {
        if self.a_medias {
            self.correr(ciclos);
            return;
        }
        self.cpu.s = 0xFF;
        if self.play != 0 {
            self.cpu.meter(&mut self.c64, ((TRAMPA - 1) >> 8) as u8);
            self.cpu.meter(&mut self.c64, (TRAMPA - 1) as u8);
            self.cpu.pc = self.play;
        } else {
            // La cancion ha puesto su rutina de interrupcion: se entra como
            // lo haria una interrupcion, para volver con su RTI.
            self.cpu.meter(&mut self.c64, (TRAMPA >> 8) as u8);
            self.cpu.meter(&mut self.c64, TRAMPA as u8);
            self.cpu.meter(&mut self.c64, self.cpu.p | 0x20);
            self.cpu.pc = self.c64.mem[0xFFFE] as u16 | (self.c64.mem[0xFFFF] as u16) << 8;
        }
        self.correr(ciclos * 2);
    }
}

impl Cancion for SidFichero {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        for par in salida.chunks_exact_mut(2).take(pares) {
            if self.falta <= 0.0 {
                let hz = self.tics_hz().clamp(10.0, 2000.0);
                self.falta += HZ as f64 / hz;
                self.tic((self.reloj as f64 / hz) as u64);
            }
            self.falta -= 1.0;
            let v = a_i16(self.c64.sid.muestra());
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

    fn primera(&self) -> u32 {
        self.primera
    }

    fn elegir(&mut self, n: u32) {
        self.actual = n.min(self.canciones - 1);
        self.c64.mem = self.imagen.clone();
        self.c64.sid = Sid::nuevo(self.reloj);
        self.c64.linea = 0;
        self.cpu = M6502::nuevo();
        self.cpu.a = self.actual as u8;
        self.falta = 0.0;
        self.cpu.s = 0xFF;
        self.cpu.meter(&mut self.c64, ((TRAMPA - 1) >> 8) as u8);
        self.cpu.meter(&mut self.c64, (TRAMPA - 1) as u8);
        self.cpu.pc = self.init;
        self.correr(20_000_000);
        // Un INIT que no vuelve (hay musicas que tocan desde ahi dentro) se
        // deja seguir a su ritmo.
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    fn hz(s: &mut Sid, muestras: usize) -> (f64, f64) {
        let v: Vec<f64> = (0..muestras).map(|_| s.muestra()).collect();
        let n = v.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        (n as f64 * HZ as f64 / muestras as f64, v.iter().cloned().fold(0.0, |a, b| a.max(b.abs())))
    }

    #[test]
    fn ondas_envolvente_y_filtro() {
        // Pulso al 50 % a 440 Hz: registro = 440 x 2^24 / 985248 = 7493.
        let mut s = Sid::nuevo(RELOJ_PAL);
        s.escribir(24, 15);
        s.escribir(0, (7493 & 0xFF) as u8);
        s.escribir(1, (7493 >> 8) as u8);
        s.escribir(3, 0x08);
        s.escribir(5, 0x00);
        s.escribir(6, 0xF0);
        s.escribir(4, 0x41);
        let (f, tope) = hz(&mut s, 44100);
        assert!((f - 440.0).abs() < 2.0, "{f} Hz");
        // Una voz de tres a tope: un tercio de la escala, por 0,85.
        assert!((tope - 0.85 / 3.0).abs() < 0.02, "{tope}");
        // Soltar la nota con relajacion corta (R = 0: 6 ms): se calla.
        s.escribir(4, 0x40);
        hz(&mut s, 4410);
        assert!(hz(&mut s, 2000).1 < 0.001);
        // La sierra, y el ataque lento (A = 10: medio segundo): va subiendo.
        s.escribir(5, 0xA0);
        s.escribir(4, 0x21);
        let pronto = hz(&mut s, 2205).1;
        let luego = hz(&mut s, 22050).1;
        assert!(pronto < 0.1 && luego > 0.22, "{pronto} {luego}");
        // Por el filtro en paso bajo con el corte abajo del todo, la sierra
        // de 440 Hz casi desaparece; con el corte arriba, pasa.
        s.escribir(23, 0x01);
        s.escribir(24, 0x1F);
        s.escribir(22, 0);
        hz(&mut s, 4410);
        let cerrado = hz(&mut s, 8820).1;
        s.escribir(22, 0xFF);
        hz(&mut s, 4410);
        let abierto = hz(&mut s, 8820).1;
        assert!(cerrado < 0.08 && abierto > 0.24, "{cerrado} {abierto}");
        // El ruido no se queda clavado.
        let mut s = Sid::nuevo(RELOJ_PAL);
        s.escribir(24, 15);
        s.escribir(1, 0x40);
        s.escribir(6, 0xF0);
        s.escribir(4, 0x81);
        let v: Vec<f64> = (0..8000).map(|_| s.muestra()).collect();
        let cambios = v.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
        assert!(cambios > 500, "{cambios}");
    }

    /// Un PSID con dos canciones. La primera se toca con PLAY (pone un pulso
    /// a 440 Hz); la segunda no usa PLAY: INIT cambia el vector de
    /// interrupcion y es su rutina la que pone la nota (880 Hz).
    pub fn sid_de_prueba(play: bool) -> Vec<u8> {
        let mut d = b"PSID".to_vec();
        d.extend_from_slice(&[0, 2, 0, 0x7C]);
        d.extend_from_slice(&0u16.to_be_bytes());
        d.extend_from_slice(&0x1000u16.to_be_bytes());
        d.extend_from_slice(&(if play { 0x1040u16 } else { 0 }).to_be_bytes());
        d.extend_from_slice(&[0, 2, 0, 1, 0, 0, 0, 0]);
        let campo = |t: &str| {
            let mut c = t.as_bytes().to_vec();
            c.resize(32, 0);
            c
        };
        d.extend(campo("Una cancion de C64"));
        d.extend(campo("Alguien"));
        d.extend(campo("1987 Nadie"));
        d.resize(0x7C, 0);
        d.extend_from_slice(&[0x00, 0x10]); // se carga en 0x1000
        let mut c = vec![0u8; 0x80];
        // INIT (0x1000): TAX; LDA tabla,X; STA $FB; LDA tabla+2,X; STA $FC;
        //   LDA #<rutina; STA $0314; LDA #>rutina; STA $0315; RTS
        c[..21].copy_from_slice(&[
            0xAA, 0xBD, 0x78, 0x10, 0x85, 0xFB, 0xBD, 0x7A, 0x10, 0x85, 0xFC, 0xA9, 0x50, 0x8D, 0x14, 0x03, 0xA9, 0x10, 0x8D, 0x15, 0x03,
        ]);
        c[21] = 0x60;
        // PLAY (0x1040): JSR nota; RTS
        c[0x40..0x44].copy_from_slice(&[0x20, 0x58, 0x10, 0x60]);
        // La rutina de interrupcion (0x1050): JSR nota; JMP $EA31
        c[0x50..0x56].copy_from_slice(&[0x20, 0x58, 0x10, 0x4C, 0x31, 0xEA]);
        // nota (0x1058): frecuencia de $FB/$FC, pulso al 50 %, a tope.
        c[0x58..0x58 + 23].copy_from_slice(&[
            0xA5, 0xFB, 0x8D, 0x00, 0xD4, 0xA5, 0xFC, 0x8D, 0x01, 0xD4, 0xA9, 0x08, 0x8D, 0x03, 0xD4, 0xA9, 0xF0, 0x8D, 0x06, 0xD4, 0xA9, 0x41, 0x8D,
        ]);
        c[0x58 + 23..0x58 + 23 + 8].copy_from_slice(&[0x04, 0xD4, 0xA9, 0x0F, 0x8D, 0x18, 0xD4, 0x60]);
        // La tabla (0x1078): los bytes bajos y los altos de 7493 y 14986.
        c[0x78..0x7C].copy_from_slice(&[(7493 & 0xFF) as u8, (14986 & 0xFF) as u8, (7493 >> 8) as u8, (14986 >> 8) as u8]);
        d.extend(c);
        d
    }

    #[test]
    fn el_programa_corre_con_su_play_y_con_su_interrupcion() {
        for con_play in [true, false] {
            let mut c = crate::abrir(&sid_de_prueba(con_play)).unwrap();
            let f = c.ficha().clone();
            assert_eq!((f.titulo.as_str(), f.autor.as_str(), f.juego.as_str(), f.sistema.as_str()), ("Una cancion de C64", "Alguien", "1987 Nadie", "Commodore 64"));
            assert_eq!(c.subcanciones(), 2);
            let mut s = vec![0i16; 88200];
            c.tocar(&mut s);
            let hz = crate::pruebas_comunes::frecuencia(&s[8000..], 0);
            assert!((hz - 440.0).abs() < 2.5, "{hz} Hz (play: {con_play})");
            c.elegir(1);
            c.tocar(&mut s);
            let hz = crate::pruebas_comunes::frecuencia(&s[8000..], 0);
            assert!((hz - 880.0).abs() < 5.0, "{hz} Hz (play: {con_play})");
        }
        let mut r = sid_de_prueba(true);
        r[0] = b'R';
        assert!(matches!(crate::abrir(&r), Err(Fallo::SinHacer(_))));
    }
}
