//! El formato NSF: la musica de un juego de NES tal como va en el cartucho,
//! es decir, el programa que la toca. Se ejecuta en un 6502 y lo que escribe
//! en los registros de sonido suena en el APU.
//!
//! La cabecera (128 bytes) dice cuantas canciones hay, donde se carga el
//! codigo, la rutina que prepara una cancion (INIT, con su numero en A) y la
//! que hay que llamar a cada cuadro (PLAY), cada cuantos microsegundos, y,
//! si el codigo no cabe en 32 KB, que banco de 4 KB va en cada hueco (que
//! luego el programa cambia escribiendo de 0x5FF8 a 0x5FFF).
//!
//! NSFE es lo mismo guardado por trozos con nombre (`INFO`, `DATA`, `BANK`,
//! `auth`...), y ademas puede traer el titulo de cada cancion (`tlbl`) y lo
//! que dura (`time`, en milisegundos): con eso las canciones acaban donde
//! deben en vez de cortarse por silencio.
//!
//! Suena el sonido de la consola (el 2A03) y, de los chips de sonido que
//! llevaban algunos cartuchos, el VRC6, el MMC5 y el Sunsoft 5B. El VRC7, el
//! del Famicom Disk System y el Namco 163 todavia no: esas canciones suenan
//! sin esos canales, y se dice.

use crate::m6502::{Bus, M6502};
use crate::nes_apu::{Extras, NesApu};
use crate::{a_i16, Cancion, Fallo, Ficha, HZ};

const RELOJ: u32 = 1_789_773;
/// Adonde vuelve una rutina cuando acaba: una direccion en la que no hay
/// nada, para saber que ha terminado.
const TRAMPA: u16 = 0x5FF0;

pub fn es_nsfe(d: &[u8]) -> bool {
    d.len() > 12 && d.starts_with(b"NSFE")
}

pub fn es_nsf(d: &[u8]) -> bool {
    d.len() > 0x80 && d.starts_with(b"NESM\x1a")
}

struct Memoria {
    ram: Vec<u8>,
    sram: Vec<u8>,
    /// El codigo, en bancos de 4 KB (rellenado por delante hasta su sitio).
    rom: Vec<u8>,
    /// Que banco va en cada hueco de 4 KB de 0x8000 a 0xFFFF.
    bancos: [usize; 8],
}

impl Memoria {
    fn rom(&self, dir: u16) -> u8 {
        let banco = self.bancos[((dir - 0x8000) >> 12) as usize];
        self.rom.get(banco * 0x1000 + (dir & 0xFFF) as usize).copied().unwrap_or(0)
    }
}

struct Enlace<'a> {
    m: &'a mut Memoria,
    apu: &'a mut NesApu,
    extras: &'a mut Extras,
}

impl Bus for Enlace<'_> {
    fn leer(&mut self, d: u16) -> u8 {
        match d {
            0x0000..=0x1FFF => self.m.ram[(d & 0x7FF) as usize],
            0x4015 => self.apu.estado(),
            0x6000..=0x7FFF => self.m.sram[(d - 0x6000) as usize],
            0x8000..=0xFFFF => self.m.rom(d),
            _ => 0,
        }
    }
    fn escribir(&mut self, d: u16, v: u8) {
        match d {
            0x0000..=0x1FFF => self.m.ram[(d & 0x7FF) as usize] = v,
            0x4000..=0x4017 => self.apu.escribir(d, v),
            0x5000..=0x5015 | 0x8000..=0xFFFF => self.extras.escribir(d, v),
            0x5FF8..=0x5FFF => self.m.bancos[(d - 0x5FF8) as usize] = v as usize,
            0x6000..=0x7FFF => self.m.sram[(d - 0x6000) as usize] = v,
            _ => {}
        }
    }
}

pub struct Nsf {
    cpu: M6502,
    m: Memoria,
    apu: NesApu,
    extras: Extras,
    chips: u8,
    bancos_de_inicio: Option<[usize; 8]>,
    init: u16,
    play: u16,
    canciones: u32,
    primera: u32,
    actual: u32,
    /// Muestras entre una llamada a PLAY y la siguiente, y las que faltan.
    por_cuadro: f64,
    falta: f64,
    /// Si la rutina en curso no ha vuelto todavia (se le dio su tiempo y
    /// sigue): se la deja seguir en vez de llamarla otra vez.
    a_medias: bool,
    /// Lo que NSFE dice de cada cancion: su titulo y lo que dura, en
    /// muestras.
    nombres: Vec<String>,
    tiempos: Vec<Option<u64>>,
    quedan: Option<u64>,
    ficha: Ficha,
}

fn texto(d: &[u8]) -> String {
    let fin = d.iter().position(|b| *b == 0).unwrap_or(d.len());
    let s: String = d[..fin].iter().map(|b| *b as char).collect();
    let s = s.trim().to_string();
    // Lo que no se sabe viene como «<?>».
    if s == "<?>" {
        String::new()
    } else {
        s
    }
}

impl Nsf {
    pub fn abrir(d: &[u8]) -> Result<Nsf, Fallo> {
        if !es_nsf(d) {
            return Err(Fallo::Desconocido);
        }
        let le16 = |i: usize| u16::from_le_bytes([d[i], d[i + 1]]);
        let canciones = d[6] as u32;
        let (carga, init, play) = (le16(8), le16(10), le16(12));
        if canciones == 0 || carga < 0x8000 || init < 0x8000 {
            return Err(Fallo::Roto(format!("cabecera sin sentido: {canciones} canciones, carga en {carga:#06x}, INIT en {init:#06x}")));
        }
        let cuerpo = &d[0x80..];
        let con_bancos = d[0x70..0x78].iter().any(|b| *b != 0);
        // El codigo se rellena por delante para que caiga en su sitio dentro
        // de su banco (o dentro de los 32 KB, si no hay bancos).
        let relleno = if con_bancos { (carga & 0xFFF) as usize } else { (carga - 0x8000) as usize };
        let mut rom = vec![0u8; relleno];
        rom.extend_from_slice(cuerpo);
        let bancos_de_inicio = con_bancos.then(|| {
            let mut b = [0usize; 8];
            for (i, v) in d[0x70..0x78].iter().enumerate() {
                b[i] = *v as usize;
            }
            b
        });
        let micros = match le16(0x6E) {
            0 => 16639,
            n => n as u32,
        };
        let chips: Vec<&str> = [(2, "VRC7"), (4, "FDS"), (16, "Namco 163")]
            .iter()
            .filter(|(bit, _)| d[0x7B] & bit != 0)
            .map(|(_, n)| *n)
            .collect();
        let ficha = Ficha {
            formato: {
                let puestos: Vec<&str> = [(0, "2A03"), (1, "VRC6"), (8, "MMC5"), (32, "Sunsoft 5B")]
                    .iter()
                    .filter(|(bit, _)| *bit == 0 || d[0x7B] & bit != 0)
                    .map(|(_, n)| *n)
                    .collect();
                if chips.is_empty() {
                    format!("NSF ({})", puestos.join(" + "))
                } else {
                    format!("NSF ({}; sin los canales de {})", puestos.join(" + "), chips.join(", "))
                }
            },
            titulo: String::new(),
            juego: texto(&d[0x0E..0x2E]),
            autor: texto(&d[0x2E..0x4E]),
            sistema: "NES".into(),
            muestras: None,
            en_bucle: false,
        };
        let mut n = Nsf {
            cpu: M6502::nuevo(),
            m: Memoria { ram: vec![0; 0x800], sram: vec![0; 0x2000], rom, bancos: [0, 1, 2, 3, 4, 5, 6, 7] },
            apu: NesApu::nuevo(RELOJ),
            extras: Extras::nuevo(RELOJ, d[0x7B]),
            chips: d[0x7B],
            bancos_de_inicio,
            init,
            play,
            canciones,
            primera: (d[7] as u32).saturating_sub(1).min(canciones - 1),
            actual: 0,
            por_cuadro: micros as f64 * HZ as f64 / 1e6,
            falta: 0.0,
            a_medias: false,
            nombres: Vec::new(),
            tiempos: Vec::new(),
            quedan: None,
            ficha,
        };
        n.elegir(n.primera);
        Ok(n)
    }

    /// Abre un NSFE: con sus trozos se monta un NSF de los de siempre y se
    /// le anaden los titulos y las duraciones.
    pub fn abrir_nsfe(d: &[u8]) -> Result<Nsf, Fallo> {
        if !es_nsfe(d) {
            return Err(Fallo::Desconocido);
        }
        let mut cabecera = vec![0u8; 0x80];
        cabecera[..6].copy_from_slice(b"NESM\x1a\x01");
        let mut datos: &[u8] = &[];
        let (mut nombres, mut tiempos, mut con_info) = (Vec::new(), Vec::new(), false);
        let cadenas = |t: &[u8]| -> Vec<String> { t.split(|b| *b == 0).map(|c| c.iter().map(|b| *b as char).collect::<String>().trim().to_string()).collect() };
        let mut pos = 4;
        while pos + 8 <= d.len() {
            let largo = u32::from_le_bytes([d[pos], d[pos + 1], d[pos + 2], d[pos + 3]]) as usize;
            let id = &d[pos + 4..pos + 8];
            let Some(t) = d.get(pos + 8..pos + 8 + largo) else {
                return Err(Fallo::Roto("un trozo se sale del fichero".into()));
            };
            match id {
                b"INFO" if largo >= 8 => {
                    cabecera[8..14].copy_from_slice(&t[..6]);
                    cabecera[0x7A] = t[6];
                    cabecera[0x7B] = t[7];
                    cabecera[6] = t.get(8).copied().unwrap_or(1);
                    cabecera[7] = t.get(9).copied().unwrap_or(0) + 1;
                    con_info = true;
                }
                b"DATA" => datos = t,
                b"BANK" => cabecera[0x70..0x70 + largo.min(8)].copy_from_slice(&t[..largo.min(8)]),
                b"auth" => {
                    for (i, c) in cadenas(t).iter().take(3).enumerate() {
                        let b: Vec<u8> = c.chars().map(|ch| ch as u8).take(31).collect();
                        cabecera[0x0E + i * 32..0x0E + i * 32 + b.len()].copy_from_slice(&b);
                    }
                }
                b"tlbl" => nombres = cadenas(t),
                b"time" => {
                    tiempos = t
                        .chunks_exact(4)
                        .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                        .map(|ms| (ms > 0).then(|| ms as u64 * HZ as u64 / 1000))
                        .collect()
                }
                b"NEND" => break,
                _ => {}
            }
            pos += 8 + largo;
        }
        if !con_info || datos.is_empty() {
            return Err(Fallo::Roto("le falta el trozo INFO o el DATA".into()));
        }
        cabecera.extend_from_slice(datos);
        let mut n = Nsf::abrir(&cabecera)?;
        n.ficha.formato = n.ficha.formato.replacen("NSF", "NSFE", 1);
        n.nombres = nombres;
        n.tiempos = tiempos;
        n.elegir(n.primera);
        Ok(n)
    }

    /// Ejecuta hasta que la rutina vuelva o se le acaben los ciclos.
    fn correr(&mut self, ciclos: u64) {
        let hasta = self.cpu.ciclos + ciclos;
        let mut bus = Enlace { m: &mut self.m, apu: &mut self.apu, extras: &mut self.extras };
        while self.cpu.pc != TRAMPA && self.cpu.ciclos < hasta {
            self.cpu.paso(&mut bus);
        }
        self.a_medias = self.cpu.pc != TRAMPA;
    }

    fn llamar(&mut self, dir: u16, ciclos: u64) {
        // La vuelta de un RTS es la direccion de la pila mas uno.
        self.cpu.s = 0xFF;
        let mut bus = Enlace { m: &mut self.m, apu: &mut self.apu, extras: &mut self.extras };
        self.cpu.meter(&mut bus, ((TRAMPA - 1) >> 8) as u8);
        self.cpu.meter(&mut bus, (TRAMPA - 1) as u8);
        self.cpu.pc = dir;
        self.correr(ciclos);
    }
}

impl Cancion for Nsf {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let mut pares = salida.len() / 2;
        if let Some(q) = self.quedan.as_mut() {
            pares = pares.min(*q as usize);
            *q -= pares as u64;
        }
        for par in salida.chunks_exact_mut(2).take(pares) {
            if self.falta <= 0.0 {
                self.falta += self.por_cuadro;
                // Lo que da de si un cuadro, con holgura.
                let ciclos = (RELOJ as f64 * self.por_cuadro / HZ as f64) as u64;
                if self.a_medias {
                    self.correr(ciclos);
                } else {
                    self.llamar(self.play, ciclos * 2);
                }
            }
            self.falta -= 1.0;
            let m = &self.m;
            let mut nivel = self.apu.muestra(&mut |dir| if dir >= 0x8000 { m.rom(dir) } else { 0 });
            if self.extras.hay() {
                nivel += self.extras.muestra();
            }
            let v = a_i16(nivel);
            par[0] = v;
            par[1] = v;
        }
        // Un programa no se acaba: quien toca decide cuando parar.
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
        self.ficha.titulo = self.nombres.get(self.actual as usize).cloned().unwrap_or_default();
        self.quedan = self.tiempos.get(self.actual as usize).copied().flatten();
        self.ficha.muestras = self.quedan;
        self.m.ram.fill(0);
        self.m.sram.fill(0);
        self.m.bancos = self.bancos_de_inicio.unwrap_or([0, 1, 2, 3, 4, 5, 6, 7]);
        self.apu = NesApu::nuevo(RELOJ);
        self.extras = Extras::nuevo(RELOJ, self.chips);
        // Como lo deja preparado un reproductor de NSF: los canales
        // encendidos y el secuenciador en su modo de 4 pasos.
        for dir in 0x4000..=0x4013 {
            self.apu.escribir(dir, 0);
        }
        self.apu.escribir(0x4015, 0x0F);
        self.apu.escribir(0x4017, 0x40);
        self.cpu = M6502::nuevo();
        self.cpu.decimal = false;
        self.cpu.a = self.actual as u8;
        self.cpu.x = 0; // NTSC
        self.falta = 0.0;
        // INIT puede tardar (hay quien descomprime la musica ahi).
        self.llamar(self.init, 30_000_000);
        if self.a_medias {
            // No ha vuelto: hay canciones que tocan desde dentro de INIT.
            // Se la deja seguir a su ritmo, cuadro a cuadro.
        }
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    #[allow(unused_imports)]
    use super::*;

    /// Un NSF con dos canciones: INIT guarda la nota de la cancion pedida
    /// (440 Hz la primera, 880 Hz la segunda) y PLAY la pone en el pulso 1
    /// la primera vez que se la llama.
    pub fn nsf_de_prueba() -> Vec<u8> {
        let mut d = b"NESM\x1a\x01".to_vec();
        d.extend_from_slice(&[2, 1]);
        d.extend_from_slice(&0x8000u16.to_le_bytes());
        d.extend_from_slice(&0x8000u16.to_le_bytes());
        d.extend_from_slice(&0x8010u16.to_le_bytes());
        let campo = |t: &str| {
            let mut c = t.as_bytes().to_vec();
            c.resize(32, 0);
            c
        };
        d.extend(campo("Juego de Prueba"));
        d.extend(campo("Alguien"));
        d.extend(campo("<?>"));
        d.extend_from_slice(&16639u16.to_le_bytes());
        d.extend_from_slice(&[0; 8]);
        d.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
        d.resize(0x80, 0);
        let mut codigo = vec![0u8; 0x40];
        // INIT (0x8000): TAX; LDA tabla,X; STA $00; LDA #0; STA $01; RTS
        codigo[..11].copy_from_slice(&[0xAA, 0xBD, 0x30, 0x80, 0x85, 0x00, 0xA9, 0x00, 0x85, 0x01, 0x60]);
        // PLAY (0x8010): LDA $01; BNE fin; INC $01; LDA #$BF; STA $4000;
        //   LDA $00; STA $4002; LDA #0; STA $4003; fin: RTS
        codigo[0x10..0x27].copy_from_slice(&[
            0xA5, 0x01, 0xD0, 0x12, 0xE6, 0x01, 0xA9, 0xBF, 0x8D, 0x00, 0x40, 0xA5, 0x00, 0x8D, 0x02, 0x40, 0xA9, 0x00, 0x8D, 0x03, 0x40, 0x60, 0x60,
        ]);
        // La tabla de periodos: 253 (440 Hz) y 126 (880 Hz).
        codigo[0x30] = 253;
        codigo[0x31] = 126;
        d.extend(codigo);
        d
    }

    #[test]
    fn el_programa_corre_y_cada_cancion_suena_a_lo_suyo() {
        let mut c = crate::abrir(&nsf_de_prueba()).unwrap();
        let f = c.ficha().clone();
        assert_eq!((f.formato.as_str(), f.juego.as_str(), f.autor.as_str(), f.sistema.as_str()), ("NSF (2A03)", "Juego de Prueba", "Alguien", "NES"));
        assert_eq!(f.muestras, None);
        assert_eq!((c.subcanciones(), c.primera()), (2, 0));
        let mut s = vec![0i16; 44100 * 2];
        assert_eq!(c.tocar(&mut s), 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s, 0);
        assert!((hz - 440.0).abs() < 3.0, "{hz} Hz");
        c.elegir(1);
        c.tocar(&mut s);
        let hz = crate::pruebas_comunes::frecuencia(&s, 0);
        assert!((hz - 880.0).abs() < 6.0, "{hz} Hz");
        // El mismo, pasado a NSFE con titulos y duraciones.
        let nsf = nsf_de_prueba();
        let mut e = b"NSFE".to_vec();
        let mut trozo = |id: &[u8], t: &[u8]| {
            e.extend_from_slice(&(t.len() as u32).to_le_bytes());
            e.extend_from_slice(id);
            e.extend_from_slice(t);
        };
        trozo(b"INFO", &[0x00, 0x80, 0x00, 0x80, 0x10, 0x80, 0, 0, 2, 0]);
        trozo(b"auth", b"Juego de Prueba\0Alguien\0nadie\0yo\0");
        trozo(b"tlbl", b"La\0La agudo\0");
        let mut tiempos = 500i32.to_le_bytes().to_vec();
        tiempos.extend_from_slice(&(-1i32).to_le_bytes());
        trozo(b"time", &tiempos);
        trozo(b"DATA", &nsf[0x80..]);
        trozo(b"NEND", &[]);
        let mut c = crate::abrir(&e).unwrap();
        let f = c.ficha().clone();
        assert_eq!((f.formato.as_str(), f.titulo.as_str(), f.juego.as_str(), f.muestras), ("NSFE (2A03)", "La", "Juego de Prueba", Some(22050)));
        assert_eq!(c.tocar(&mut s), 22050);
        assert_eq!(c.tocar(&mut s), 0);
        c.elegir(1);
        assert_eq!((c.ficha().titulo.as_str(), c.ficha().muestras), ("La agudo", None));
        assert_eq!(c.tocar(&mut s), 44100);
        // Un NSF con un chip de cartucho lo dice en su ficha.
        let mut d = nsf_de_prueba();
        d[0x7B] = 1 | 2;
        assert_eq!(crate::abrir(&d).unwrap().ficha().formato, "NSF (2A03 + VRC6; sin los canales de VRC7)");
    }
}
