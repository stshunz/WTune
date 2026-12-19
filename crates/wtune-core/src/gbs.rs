//! El formato GBS: la musica de un juego de Game Boy tal como va en el
//! cartucho, con el programa que la toca. Se ejecuta en la CPU de la consola
//! y lo que escribe en los registros de sonido suena en su APU.
//!
//! La cabecera (112 bytes) dice cuantas canciones hay, donde se carga el
//! codigo, la rutina que prepara una cancion (INIT, con su numero en A), la
//! que hay que llamar a cada tic (PLAY), la pila, y cada cuanto es el tic:
//! el refresco de la pantalla (59,7 Hz) o el temporizador de la consola, con
//! sus registros TMA y TAC. El codigo va en bancos de 16 KB, que el programa
//! cambia como en un cartucho, escribiendo de 0x2000 a 0x3FFF. Los RST
//! saltan a la direccion de carga mas su numero.

use crate::gb_apu::GbApu;
use crate::lr35902::{Bus, Lr35902};
use crate::{a_i16, Cancion, Fallo, Ficha, HZ};

const RELOJ: u32 = 4_194_304;
/// Adonde vuelve una rutina cuando acaba: una direccion sin usar.
const TRAMPA: u16 = 0xFEFF;

pub fn es_gbs(d: &[u8]) -> bool {
    d.len() > 0x70 && d.starts_with(b"GBS") && d[3] == 1
}

struct Memoria {
    rom: Vec<u8>,
    banco: usize,
    /// De 0xA000 a 0xDFFF: la RAM del cartucho y la de la consola.
    ram: Vec<u8>,
    alta: [u8; 0x80],
    tma: u8,
    tac: u8,
}

struct Enlace<'a> {
    m: &'a mut Memoria,
    apu: &'a mut GbApu,
}

impl Bus for Enlace<'_> {
    fn leer(&mut self, d: u16) -> u8 {
        match d {
            0x0000..=0x3FFF => self.m.rom.get(d as usize).copied().unwrap_or(0xFF),
            0x4000..=0x7FFF => self.m.rom.get(self.m.banco * 0x4000 + (d as usize - 0x4000)).copied().unwrap_or(0xFF),
            0xA000..=0xDFFF => self.m.ram[(d - 0xA000) as usize],
            0xE000..=0xFDFF => self.m.ram[(d - 0xE000 + 0x2000) as usize],
            0xFF06 => self.m.tma,
            0xFF07 => self.m.tac,
            0xFF10..=0xFF3F => self.apu.leer(d),
            // La linea de pantalla: en pleno refresco, por si alguien espera.
            0xFF44 => 0x90,
            0xFF80..=0xFFFE => self.m.alta[(d - 0xFF80) as usize],
            _ => 0xFF,
        }
    }
    fn escribir(&mut self, d: u16, v: u8) {
        match d {
            0x2000..=0x3FFF => self.m.banco = (v as usize).max(1),
            0xA000..=0xDFFF => self.m.ram[(d - 0xA000) as usize] = v,
            0xE000..=0xFDFF => self.m.ram[(d - 0xE000 + 0x2000) as usize] = v,
            0xFF06 => self.m.tma = v,
            0xFF07 => self.m.tac = v,
            0xFF10..=0xFF3F => self.apu.escribir(d, v),
            0xFF80..=0xFFFE => self.m.alta[(d - 0xFF80) as usize] = v,
            _ => {}
        }
    }
}

pub struct Gbs {
    cpu: Lr35902,
    m: Memoria,
    apu: GbApu,
    init: u16,
    play: u16,
    pila: u16,
    tma: u8,
    tac: u8,
    canciones: u32,
    banco_inicial:usize,
    primera: u32,
    actual: u32,
    falta: f64,
    a_medias: bool,
    ficha: Ficha,
}

fn texto(d: &[u8]) -> String {
    let fin = d.iter().position(|b| *b == 0).unwrap_or(d.len());
    let s: String = d[..fin].iter().map(|b| *b as char).collect();
    let s = s.trim().to_string();
    if s == "<?>" {
        String::new()
    } else {
        s
    }
}

impl Gbs {
    pub fn gbr(d:&[u8])->Result<Self,Fallo>{
        if d.len()<0x4020 || !d.starts_with(b"GBRF") || !matches!(d[7],1|2) {
            return Err(Fallo::SinHacer("GBR requiere VBlank o temporizador individual".into()));
        }
        let bank=|b:u8|32+b as usize*16384;
        let fixed=d.get(bank(d[5])..bank(d[5])+16384).ok_or_else(||Fallo::Roto("banco GBR".into()))?;
        if bank(d[6])>=d.len(){return Err(Fallo::Roto("banco inicial GBR".into()))}
        let mut h=vec![0;113]; h[..6].copy_from_slice(b"GBS\x01\xff\x01");
        h[6]=0x70;h[8]=0x70;h[12..14].copy_from_slice(&0xfffeu16.to_le_bytes());
        if d[7]==2{h[14..16].copy_from_slice(&d[14..16]);}
        h[112]=0xc9;
        let mut g=Self::abrir(&h)?;
        g.init=u16::from_le_bytes([d[8],d[9]]);
        let off=if d[7]==1{10}else{12};
        g.play=u16::from_le_bytes([d[off],d[off+1]]);
        g.m.rom=d[32..].to_vec();g.m.rom[..16384].copy_from_slice(fixed);
        g.banco_inicial=d[6] as usize;
        g.ficha.formato="GBR (Game Boy)".into();
        g.elegir(0);Ok(g)
    }
    pub fn abrir(d: &[u8]) -> Result<Gbs, Fallo> {
        if !es_gbs(d) {
            return Err(Fallo::Desconocido);
        }
        let le16 = |i: usize| u16::from_le_bytes([d[i], d[i + 1]]);
        let canciones = d[4] as u32;
        let (carga, init, play, pila) = (le16(6), le16(8), le16(10), le16(12));
        if canciones == 0 || !(0x70..0x8000).contains(&carga) || init < carga || init >= 0x8000 {
            return Err(Fallo::Roto(format!("cabecera sin sentido: {canciones} canciones, carga en {carga:#06x}, INIT en {init:#06x}")));
        }
        // La imagen del cartucho: el codigo en su direccion de carga y, por
        // debajo, los saltos de los RST.
        let mut rom = vec![0xFFu8; carga as usize];
        rom.extend_from_slice(&d[0x70..]);
        let bancos = rom.len().div_ceil(0x4000).max(2);
        rom.resize(bancos * 0x4000, 0xFF);
        for n in (0..0x40u16).step_by(8) {
            let destino = carga + n;
            rom[n as usize..n as usize + 3].copy_from_slice(&[0xC3, destino as u8, (destino >> 8) as u8]);
        }
        let ficha = Ficha {
            formato: "GBS (Game Boy)".into(),
            titulo: String::new(),
            juego: texto(&d[0x10..0x30]),
            autor: texto(&d[0x30..0x50]),
            sistema: "Game Boy".into(),
            muestras: None,
            en_bucle: false,
        };
        let mut g = Gbs {
            cpu: Lr35902::nuevo(),
            m: Memoria { rom, banco: 1, ram: vec![0; 0x4000], alta: [0; 0x80], tma: 0, tac: 0 },
            apu: GbApu::nuevo(RELOJ),
            init,
            play,
            pila,
            tma: d[0x0E],
            tac: d[0x0F],
            canciones,
            banco_inicial:1,
            primera: (d[5] as u32).saturating_sub(1).min(canciones - 1),
            actual: 0,
            falta: 0.0,
            a_medias: false,
            ficha,
        };
        g.elegir(g.primera);
        Ok(g)
    }

    /// Los tics por segundo: el temporizador, si la cabecera dice que se
    /// usa, con lo que haya ahora en sus registros; si no, la pantalla.
    fn tics_hz(&self) -> f64 {
        if self.tac & 0x04 != 0 {
            let base = [4096.0, 262144.0, 65536.0, 16384.0][(self.m.tac & 3) as usize];
            let hz = base / (256.0 - self.m.tma as f64);
            if self.tac & 0x80 != 0 {
                hz * 2.0
            } else {
                hz
            }
        } else {
            59.7275
        }
    }

    fn correr(&mut self, ciclos: u64) {
        let mut gastados = 0u64;
        let mut bus = Enlace { m: &mut self.m, apu: &mut self.apu };
        while self.cpu.pc != TRAMPA && gastados < ciclos && !self.cpu.parada {
            gastados += self.cpu.paso(&mut bus, 0) as u64;
        }
        // Un HALT es esperar al tic siguiente: la rutina sigue despues.
        self.a_medias = self.cpu.pc != TRAMPA;
        self.cpu.parada = false;
    }

    fn llamar(&mut self, dir: u16, ciclos: u64) {
        self.cpu.sp = self.pila;
        let mut bus = Enlace { m: &mut self.m, apu: &mut self.apu };
        self.cpu.meter16(&mut bus, TRAMPA);
        self.cpu.pc = dir;
        self.correr(ciclos);
    }
}

impl Cancion for Gbs {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        for par in salida.chunks_exact_mut(2).take(pares) {
            if self.falta <= 0.0 {
                let hz = self.tics_hz().clamp(1.0, 4000.0);
                self.falta += HZ as f64 / hz;
                let ciclos = (RELOJ as f64 / hz) as u64;
                if self.a_medias {
                    self.correr(ciclos);
                } else {
                    self.llamar(self.play, ciclos * 2);
                }
            }
            self.falta -= 1.0;
            let (l, r) = self.apu.muestra();
            par[0] = a_i16(l);
            par[1] = a_i16(r);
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
        self.m.ram.fill(0);
        self.m.alta.fill(0);
        self.m.banco = self.banco_inicial;
        self.m.tma = self.tma;
        self.m.tac = self.tac;
        self.apu = GbApu::nuevo(RELOJ);
        // Como deja el sonido el arranque de la consola.
        self.apu.escribir(0xFF26, 0x80);
        self.apu.escribir(0xFF24, 0x77);
        self.apu.escribir(0xFF25, 0xFF);
        self.cpu = Lr35902::nuevo();
        self.cpu.a = self.actual as u8;
        self.falta = 0.0;
        self.llamar(self.init, 60_000_000);
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    #[allow(unused_imports)]
    use super::*;

    /// Un GBS con dos canciones: INIT guarda la nota de la cancion pedida y
    /// PLAY la pone en el canal 1 (a la izquierda) la primera vez. Usa un
    /// RST y un cambio de banco, para probar las dos cosas.
    pub fn gbs_de_prueba() -> Vec<u8> {
        let mut d = b"GBS\x01".to_vec();
        d.extend_from_slice(&[2, 1]);
        d.extend_from_slice(&0x0400u16.to_le_bytes());
        d.extend_from_slice(&0x0440u16.to_le_bytes());
        d.extend_from_slice(&0x0460u16.to_le_bytes());
        d.extend_from_slice(&0xDFFFu16.to_le_bytes());
        d.extend_from_slice(&[0, 0]);
        let campo = |t: &str| {
            let mut c = t.as_bytes().to_vec();
            c.resize(32, 0);
            c
        };
        d.extend(campo("Juego de Bolsillo"));
        d.extend(campo("Alguien"));
        d.extend(campo("<?>"));
        // El codigo, cargado en 0x0400, llega hasta el banco 2 (0x8000 de la
        // imagen): la tabla de notas esta ahi, en 0x4000 con el banco 2.
        let mut c = vec![0u8; 0x8000 - 0x400 + 0x10];
        // 0x0408 (RST 08): LD A,2; LD (0x2000),A; RET   -> pone el banco 2
        c[0x08..0x0E].copy_from_slice(&[0x3E, 0x02, 0xEA, 0x00, 0x20, 0xC9]);
        // INIT (0x0440): LD E,A; RST 08; LD D,0; LD HL,0x4000; ADD HL,DE;
        //   ADD HL,DE; LD A,(HL+); LD (0xC000),A; LD A,(HL); LD (0xC001),A;
        //   XOR A; LD (0xC002),A; RET
        c[0x40..0x56].copy_from_slice(&[
            0x5F, 0xCF, 0x16, 0x00, 0x21, 0x00, 0x40, 0x19, 0x19, 0x2A, 0xEA, 0x00, 0xC0, 0x7E, 0xEA, 0x01, 0xC0, 0xAF, 0xEA, 0x02, 0xC0, 0xC9,
        ]);
        // PLAY (0x0460): LD A,(0xC002); OR A; RET NZ; INC A; LD (0xC002),A;
        //   LD A,0x10; LDH (0x25),A; LD A,0x80; LDH (0x11),A; LD A,0xF0;
        //   LDH (0x12),A; LD A,(0xC000); LDH (0x13),A; LD A,(0xC001);
        //   OR 0x80; LDH (0x14),A; RET
        c[0x60..0x83].copy_from_slice(&[
            0xFA, 0x02, 0xC0, 0xB7, 0xC0, 0x3C, 0xEA, 0x02, 0xC0, 0x3E, 0x10, 0xE0, 0x25, 0x3E, 0x80, 0xE0, 0x11, 0x3E, 0xF0, 0xE0, 0x12, 0xFA, 0x00,
            0xC0, 0xE0, 0x13, 0xFA, 0x01, 0xC0, 0xF6, 0x80, 0xE0, 0x14, 0xC9, 0x00,
        ]);
        // La tabla, en el banco 2: 1750 (440 Hz) y 1899 (880 Hz).
        let t = 0x8000 - 0x400;
        c[t..t + 4].copy_from_slice(&[(1750 & 0xFF) as u8, (1750 >> 8) as u8, (1899 & 0xFF) as u8, (1899 >> 8) as u8]);
        d.extend(c);
        d
    }

    #[test]
    fn el_programa_corre_y_cada_cancion_suena_a_lo_suyo() {
        let mut c = crate::abrir(&gbs_de_prueba()).unwrap();
        let f = c.ficha().clone();
        assert_eq!((f.formato.as_str(), f.juego.as_str(), f.autor.as_str()), ("GBS (Game Boy)", "Juego de Bolsillo", "Alguien"));
        assert_eq!(c.subcanciones(), 2);
        let mut s = vec![0i16; 44100 * 2];
        assert_eq!(c.tocar(&mut s), 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s, 0);
        assert!((hz - 439.8).abs() < 3.0, "{hz} Hz");
        // Solo a la izquierda.
        assert!(s.chunks_exact(2).all(|p| p[1] == 0));
        c.elegir(1);
        c.tocar(&mut s);
        let hz = crate::pruebas_comunes::frecuencia(&s, 0);
        assert!((hz - 879.7).abs() < 6.0, "{hz} Hz");
    }
}
