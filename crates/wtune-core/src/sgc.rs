//! El formato SGC: la musica de un juego de Master System o Game Gear con el
//! programa que la toca. Se ejecuta en un Z80 y lo que saca por el puerto
//! del sonido suena en el SN76489.
//!
//! La cabecera (160 bytes) dice donde se carga el codigo, las rutinas INIT
//! (con el numero de cancion en A) y PLAY (60 veces por segundo; 50 si es
//! PAL), la pila, adonde saltan los RST, como arranca el paginador de Sega
//! (los registros de 0xFFFC a 0xFFFF, que eligen que banco de 16 KB va en
//! cada tercio de la ROM) y cuantas canciones hay.
//!
//! Los de ColecoVision usan coleco.rom de 8192 bytes junto a la pista.

use crate::sn76489::Sn76489;
use crate::z80::{BusZ80, Z80};
use crate::{a_i16, Cancion, Fallo, Ficha, Remuestreo};

const RELOJ: u32 = 3_579_545;
/// Adonde vuelve PLAY: un hueco de la pagina cero donde no hay nada.
const TRAMPA: u16 = 0x0004;

pub fn es_sgc(d: &[u8]) -> bool {
    d.len() > 0xA0 && d.starts_with(b"SGC\x1a")
}

struct Maquina {
    rom: Vec<u8>,
    ram: Vec<u8>,
    bancos: [usize; 3],
    sn: Sn76489,
    gg: bool,
    coleco: bool,
}

impl BusZ80 for Maquina {
    fn leer(&mut self, d: u16) -> u8 {
        if self.coleco {
            return match d {
                0x6000..=0x7fff => self.ram[d as usize & 1023],
                _ => self.rom[d as usize],
            };
        }
        match d {
            // El primer KB no se pagina nunca.
            0x0000..=0x03FF => self.rom[d as usize],
            0x0000..=0xBFFF => {
                let total = self.rom.len() / 0x4000;
                self.rom[(self.bancos[(d >> 14) as usize] % total) * 0x4000 + (d & 0x3FFF) as usize]
            }
            _ => self.ram[(d & 0x1FFF) as usize],
        }
    }
    fn escribir(&mut self, d: u16, v: u8) {
        if self.coleco {
            if (0x6000..=0x7fff).contains(&d){self.ram[d as usize & 1023]=v;}
            return;
        }
        if d >= 0xC000 {
            self.ram[(d & 0x1FFF) as usize] = v;
            if d >= 0xFFFD {
                self.bancos[(d - 0xFFFD) as usize] = v as usize;
            }
        }
    }
    fn entrada(&mut self, _p: u16) -> u8 {
        0xFF
    }
    fn salida(&mut self, p: u16, v: u8) {
        if (self.coleco && p & 0xe0 == 0xe0) || (!self.coleco && p & 0xC0 == 0x40) {
            self.sn.escribir(v);
        } else if self.gg && p & 0xFF == 0x06 {
            // El registro de estereo de la Game Gear.
            self.sn.estereo = v;
        }
    }
}

pub struct Sgc {
    cabecera: Vec<u8>,
    cpu: Z80,
    maq: Maquina,
    remuestreo: Remuestreo,
    canciones: u32,
    primera: u32,
    actual: u32,
    t_cpu: i64,
    t_cuadro: i64,
    por_cuadro: i64,
    ficha: Ficha,
}

fn texto(d: &[u8]) -> String {
    let fin = d.iter().position(|b| *b == 0).unwrap_or(d.len());
    d[..fin].iter().map(|b| *b as char).collect::<String>().trim().to_string()
}

impl Sgc {
    pub fn abrir(d: &[u8]) -> Result<Sgc, Fallo> {Self::con_bios(d,&|_|None)}
    pub fn con_bios(d:&[u8],get:&dyn Fn(&str)->Option<Vec<u8>>)->Result<Sgc,Fallo>{
        if !es_sgc(d) {
            return Err(Fallo::Desconocido);
        }
        let le16 = |i: usize| u16::from_le_bytes([d[i], d[i + 1]]);
        let coleco=d[0x28]==2;
        if d[0x28]>2{return Err(Fallo::SinHacer("sistema SGC".into()));}
        let bios=if coleco {Some(get("coleco.rom").filter(|b|b.len()==8192).ok_or_else(||Fallo::SinHacer("ColecoVision necesita coleco.rom (8192 bytes)".into()))?)}else{None};
        let carga = le16(0x08) as usize;
        let canciones = d[0x25] as u32;
        if canciones == 0 || carga < 0x400 {
            return Err(Fallo::Roto(format!("cabecera sin sentido: {canciones} canciones, carga en {carga:#06x}")));
        }
        // La ROM: el codigo en su direccion y, por debajo, los saltos de los
        // RST.
        let mut rom = vec![0xFFu8; carga];
        rom.extend_from_slice(&d[0xA0..]);
        rom.resize(rom.len().div_ceil(0x4000).max(3) * 0x4000, 0xFF);
        if let Some(b)=bios {
            if carga<0x8000 || rom.len()>65536{return Err(Fallo::Roto("dirección ColecoVision".into()));}
            rom.resize(65536,255);rom[..8192].copy_from_slice(&b);
        }
        for n in 1..if coleco {1}else{8usize} {
            let destino = le16(0x10 + n * 2);
            rom[n * 8..n * 8 + 3].copy_from_slice(&[0xC3, destino as u8, (destino >> 8) as u8]);
        }
        let ficha = Ficha {
            formato: "SGC (Z80 + SN76489)".into(),
            titulo: String::new(),
            juego: texto(&d[0x40..0x60]),
            autor: texto(&d[0x60..0x80]),
            sistema: if coleco {"ColecoVision"}else if d[0x28] == 1 { "Game Gear" } else { "Sega Master System" }.into(),
            muestras: None,
            en_bucle: false,
        };
        let mut s = Sgc {
            cabecera: d[..0xA0].to_vec(),
            cpu: Z80::nuevo(),
            maq: Maquina { coleco, rom, ram: vec![0; 0x2000], bancos: [0, 1, 2], sn: Sn76489::nuevo(), gg: d[0x28] == 1 },
            remuestreo: Remuestreo::nuevo(RELOJ as f64 / 16.0),
            canciones,
            primera: (d[0x24] as u32).min(canciones - 1),
            actual: 0,
            t_cpu: 0,
            t_cuadro: 0,
            por_cuadro: if d[0x05] == 1 { RELOJ as i64 / 50 } else { RELOJ as i64 / 60 },
            ficha,
        };
        s.elegir(s.primera);
        Ok(s)
    }

    fn llamar(&mut self, dir: u16) {
        self.cpu.sp = u16::from_le_bytes([self.cabecera[0x0E], self.cabecera[0x0F]]);
        self.cpu.meter16(&mut self.maq, TRAMPA);
        self.cpu.pc = dir;
        self.cpu.parada = false;
    }
}

impl Cancion for Sgc {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let play = u16::from_le_bytes([self.cabecera[0x0C], self.cabecera[0x0D]]);
        let mut hechos = 0;
        while hechos < pares {
            // 16 ciclos de CPU por paso del chip.
            self.t_cpu += 16;
            self.t_cuadro -= 16;
            if self.t_cuadro <= 0 {
                self.t_cuadro += self.por_cuadro;
                // Si la rutina anterior no ha vuelto, se la deja seguir.
                if self.cpu.pc == TRAMPA {
                    self.llamar(play);
                }
            }
            while self.t_cpu > 0 {
                if self.cpu.pc == TRAMPA {
                    // Sin nada que hacer hasta el cuadro siguiente.
                    self.t_cpu = 0;
                    break;
                }
                self.t_cpu -= self.cpu.paso(&mut self.maq) as i64;
            }
            self.maq.sn.paso();
            let (izq, der) = self.maq.sn.lados();
            if let Some((l, r)) = self.remuestreo.paso(izq, der) {
                salida[hechos * 2] = a_i16(l);
                salida[hechos * 2 + 1] = a_i16(r);
                hechos += 1;
            }
        }
        hechos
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
        self.maq.ram.fill(0);
        self.maq.sn = Sn76489::nuevo();
        // El paginador, como dice la cabecera (y en la RAM, donde se lee).
        for i in 0..4 {
            let v = self.cabecera[0x20 + i];
            self.maq.ram[0x1FFC + i] = v;
            if i > 0 {
                self.maq.bancos[i - 1] = v as usize;
            }
        }
        self.remuestreo = Remuestreo::nuevo(RELOJ as f64 / 16.0);
        self.cpu = Z80::nuevo();
        self.cpu.a = self.actual as u8;
        let init = u16::from_le_bytes([self.cabecera[0x0A], self.cabecera[0x0B]]);
        self.llamar(init);
        // INIT corre de un tiron (con un tope, por si no vuelve).
        let mut gastados = 0u64;
        while self.cpu.pc != TRAMPA && gastados < 60_000_000 && !self.cpu.parada {
            gastados += self.cpu.paso(&mut self.maq) as u64;
        }
        self.t_cpu = 0;
        self.t_cuadro = 0;
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    #[allow(unused_imports)]
    use super::*;

    /// Un SGC de Master System con dos canciones: INIT guarda cual es y
    /// PLAY, la primera vez, pone su nota en el canal 0 (440 u 880 Hz).
    /// El codigo va en el banco 2, para probar el paginador, y la tabla de
    /// notas se lee con un RST.
    pub fn sgc_de_prueba() -> Vec<u8> {
        let mut d = b"SGC\x1a\x01".to_vec();
        d.resize(0xA0, 0);
        d[0x08..0x0A].copy_from_slice(&0x0400u16.to_le_bytes());
        d[0x0A..0x0C].copy_from_slice(&0x8000u16.to_le_bytes());
        d[0x0C..0x0E].copy_from_slice(&0x8010u16.to_le_bytes());
        d[0x0E..0x10].copy_from_slice(&0xDFF0u16.to_le_bytes());
        d[0x12..0x14].copy_from_slice(&0x0400u16.to_le_bytes()); // RST 08
        d[0x20..0x24].copy_from_slice(&[0, 0, 1, 2]);
        d[0x24] = 0;
        d[0x25] = 2;
        d[0x40..0x4F].copy_from_slice(b"Juego de Master");
        d[0x60..0x67].copy_from_slice(b"Alguien");
        let mut c = vec![0u8; 0x8000 - 0x400 + 0x80];
        // 0x0400 (RST 08): LD HL,0x8040; ADD A,A; LD E,A; LD D,0; ADD HL,DE; RET
        c[..10].copy_from_slice(&[0x21, 0x40, 0x80, 0x87, 0x5F, 0x16, 0x00, 0x19, 0xC9, 0x00]);
        let b = 0x8000 - 0x400;
        // INIT (0x8000): LD (0xC000),A; XOR A; LD (0xC001),A; RET
        c[b..b + 8].copy_from_slice(&[0x32, 0x00, 0xC0, 0xAF, 0x32, 0x01, 0xC0, 0xC9]);
        // PLAY (0x8010): LD A,(0xC001); OR A; RET NZ; INC A; LD (0xC001),A;
        //   LD A,(0xC000); RST 08; LD A,(HL); OUT (0x7F),A; INC HL; LD A,(HL);
        //   OUT (0x7F),A; LD A,0x90; OUT (0x7F),A; RET
        c[b + 0x10..b + 0x10 + 26].copy_from_slice(&[
            0x3A, 0x01, 0xC0, 0xB7, 0xC0, 0x3C, 0x32, 0x01, 0xC0, 0x3A, 0x00, 0xC0, 0xCF, 0x7E, 0xD3, 0x7F, 0x23, 0x7E, 0xD3, 0x7F, 0x3E, 0x90, 0xD3, 0x7F,
            0xC9, 0x00,
        ]);
        // La tabla (0x8040): los dos bytes del tono de cada cancion.
        // 254 -> 440,4 Hz; 127 -> 880,8 Hz.
        c[b + 0x40..b + 0x44].copy_from_slice(&[0x80 | (254 & 15), 254 >> 4, 0x80 | (127 & 15), 127 >> 4]);
        d.extend(c);
        d
    }

    #[test]
    fn el_programa_corre_y_cada_cancion_suena_a_lo_suyo() {
        let mut c = crate::abrir(&sgc_de_prueba()).unwrap();
        let f = c.ficha().clone();
        assert_eq!((f.juego.as_str(), f.autor.as_str(), f.sistema.as_str()), ("Juego de Master", "Alguien", "Sega Master System"));
        assert_eq!(c.subcanciones(), 2);
        let mut s = vec![0i16; 88200];
        assert_eq!(c.tocar(&mut s), 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[2000..], 0);
        assert!((hz - 440.4).abs() < 2.0, "{hz} Hz");
        c.elegir(1);
        c.tocar(&mut s);
        let hz = crate::pruebas_comunes::frecuencia(&s[2000..], 0);
        assert!((hz - 880.8).abs() < 4.0, "{hz} Hz");
        // Uno de ColecoVision se dice que todavia no.
        let mut d = sgc_de_prueba();
        d[0x28] = 2;
        assert!(matches!(crate::abrir(&d), Err(Fallo::SinHacer(_))));
    }
}
