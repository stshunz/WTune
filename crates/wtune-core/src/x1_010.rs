//! El X1-010 de Seta: las recreativas de los noventa de esa casa (Thunder &
//! Lightning, Ultra Toukon Densetsu, Rezon...). Dieciseis canales que o bien
//! leen muestras de 8 bits de una ROM, o bien repiten una de las ondas de
//! 128 bytes que el juego deja en su memoria, con su envolvente.
//!
//! Hecho siguiendo el de MAME tal y como lo lleva libvgm (`x1_010.c`). El
//! chip tiene 8 KiB de memoria repartidos asi:
//!
//!   0x0000-0x007F   los canales, ocho bytes cada uno
//!   0x0080-0x0FFF   las envolventes, 128 bytes cada una
//!   0x1000-0x1FFF   las ondas, 128 bytes cada una
//!
//! y de cada canal:
//!
//!   +0  bit 0 arrancar, bit 1 onda (si no, muestra), bit 2 envolvente de
//!       una sola pasada, bit 7 la frecuencia a la mitad
//!   +1  en muestra, volumen (izquierda arriba, derecha abajo); en onda,
//!       que onda es
//!   +2  la frecuencia (byte bajo)      +3  su byte alto, solo en onda
//!   +4  en muestra, por que pagina empieza; en onda, la velocidad de la
//!       envolvente
//!   +5  en muestra, donde acaba (0x100 - pagina); en onda, que envolvente
//!
//! Saca una muestra cada 512 ciclos.

use crate::HZ;

const CANALES: usize = 16;
/// Lo que vale cada escalon de volumen: 2 * 32 * 256 / 30.
const VOL_BASE: i32 = 546;

#[derive(Clone, Copy, Default)]
struct Canal {
    sonando: bool,
    paso: u32,
    envolvente: u32,
}

pub struct X1_010 {
    ram: Vec<u8>,
    canales: [Canal; CANALES],
    rom: Vec<u8>,
    reloj: u32,
    por_muestra: f64,
    fase: f64,
    ultima: (f64, f64),
}

impl X1_010 {
    pub fn nuevo(reloj: u32) -> X1_010 {
        X1_010 {
            ram: vec![0u8; 0x2000],
            canales: [Canal::default(); CANALES],
            rom: Vec::new(),
            reloj: reloj.max(1),
            por_muestra: (reloj.max(1) as f64 / 512.0) / HZ as f64,
            fase: 0.0,
            ultima: (0.0, 0.0),
        }
    }

    pub fn cargar_rom(&mut self, largo_total: usize, desde: usize, datos: &[u8]) {
        if self.rom.len() != largo_total {
            self.rom = vec![0u8; largo_total.clamp(1, 32 << 20)];
        }
        if desde < self.rom.len() {
            let cabe = datos.len().min(self.rom.len() - desde);
            self.rom[desde..desde + cabe].copy_from_slice(&datos[..cabe]);
        }
    }

    pub fn escribir(&mut self, dir: u16, v: u8) {
        let dir = (dir as usize) & 0x1FFF;
        if dir < CANALES * 8 && dir % 8 == 0 {
            let ch = dir / 8;
            let antes = self.ram[dir] & 1 != 0;
            let ahora = v & 1 != 0;
            if ahora && !antes {
                // Arranca: las cuentas vuelven a cero.
                self.canales[ch] = Canal { sonando: true, paso: 0, envolvente: 0 };
            } else if !ahora {
                self.canales[ch].sonando = false;
            }
        }
        self.ram[dir] = v;
    }

    /// Cuanto avanza por muestra una pista de muestras de la ROM.
    fn paso_pcm(&self, frecuencia: u32) -> u32 {
        // (reloj / 8192) * frecuencia * 2048 / (reloj / 512) = frecuencia * 128.
        frecuencia * 128
    }

    fn paso_onda(&self, frecuencia: u32) -> u32 {
        // (reloj / 131072) * frecuencia * 2048 / (reloj / 512) = frecuencia * 8.
        frecuencia * 8
    }

    fn paso_envolvente(&self, velocidad: u32) -> u32 {
        // (reloj / 131072) * velocidad * 65536 / (reloj / 512) = velocidad * 256.
        velocidad * 256
    }

    fn muestra_propia(&mut self) -> (i32, i32) {
        let (mut izq, mut der) = (0i32, 0i32);
        for ch in 0..CANALES {
            if !self.canales[ch].sonando {
                continue;
            }
            let r = ch * 8;
            let estado = self.ram[r];
            let mut frecuencia = self.ram[r + 2] as u32;
            let onda = estado & 2 != 0;
            if onda {
                frecuencia |= (self.ram[r + 3] as u32) << 8;
            } else if frecuencia == 0 {
                frecuencia = 4;
            }
            if estado & 0x80 != 0 {
                frecuencia >>= 1;
            }
            if !onda {
                // Muestras de la ROM.
                let empieza = (self.ram[r + 4] as u32) << 12;
                let acaba = (0x100 - self.ram[r + 5] as u32) << 12;
                let delta = self.canales[ch].paso >> 11;
                if empieza + delta >= acaba {
                    self.canales[ch].sonando = false;
                    self.ram[r] &= !1;
                    continue;
                }
                let v = if self.rom.is_empty() {
                    0
                } else {
                    self.rom[((empieza + delta) as usize) % self.rom.len()] as i8 as i32
                };
                let vol = self.ram[r + 1];
                izq += v * ((vol >> 4) as i32 * VOL_BASE) / 256;
                der += v * ((vol & 0xF) as i32 * VOL_BASE) / 256;
                self.canales[ch].paso += self.paso_pcm(frecuencia);
            } else {
                // Una de las ondas de su memoria, con su envolvente.
                let delta = self.canales[ch].envolvente >> 16;
                if estado & 4 != 0 && delta >= 0x80 {
                    self.canales[ch].sonando = false;
                    self.ram[r] &= !1;
                    continue;
                }
                let cual_env = self.ram[r + 5] as usize;
                let env = self.ram[0x80 + (cual_env * 128 + (delta as usize & 0x7F)) % 0xF80];
                let cual_onda = self.ram[r + 1] as usize & 0x7F;
                let donde = (self.canales[ch].paso >> 11) as usize & 0x7F;
                let v = self.ram[0x1000 + cual_onda * 128 + donde] as i8 as i32;
                izq += v * ((env >> 4) as i32 * VOL_BASE) / 256;
                der += v * ((env & 0xF) as i32 * VOL_BASE) / 256;
                self.canales[ch].paso += self.paso_onda(frecuencia);
                self.canales[ch].envolvente += self.paso_envolvente(self.ram[r + 4] as u32);
            }
        }
        (izq, der)
    }

    /// La muestra siguiente a la frecuencia de salida, de -1 a 1 por lado.
    pub fn muestra(&mut self) -> (f64, f64) {
        let _ = self.reloj;
        self.fase += self.por_muestra;
        let (mut izq, mut der, mut n) = (0i64, 0i64, 0);
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            let (l, r) = self.muestra_propia();
            izq += l as i64;
            der += r as i64;
            n += 1;
        }
        if n > 0 {
            let escala = n as f64 * 32768.0;
            self.ultima = ((izq as f64 / escala).clamp(-1.0, 1.0), (der as f64 / escala).clamp(-1.0, 1.0));
        }
        self.ultima
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// El reloj de las placas de Seta.
    const RELOJ: u32 = 16_000_000;

    fn tocar(x: &mut X1_010, pares: usize) -> Vec<i16> {
        let mut s = Vec::new();
        for _ in 0..pares {
            let (l, r) = x.muestra();
            s.push(crate::a_i16(l));
            s.push(crate::a_i16(r));
        }
        s
    }

    #[test]
    fn un_canal_de_muestras_suena_a_su_frecuencia() {
        let mut x = X1_010::nuevo(RELOJ);
        // Onda cuadrada de 32 bytes por ciclo desde la pagina 1.
        let rom: Vec<u8> = (0..0x20000u32).map(|i| if (i / 16) % 2 == 0 { 0x40 } else { 0xC0 }).collect();
        x.cargar_rom(0x20000, 0, &rom);
        // Canal 0: de la pagina 1 a la 0x10, volumen entero, frecuencia 16.
        x.escribir(0x01, 0xFF);
        x.escribir(0x02, 16);
        x.escribir(0x04, 0x01);
        x.escribir(0x05, (0x100u32 - 0x10) as u8);
        assert!(tocar(&mut x, 500).iter().all(|v| *v == 0), "sin arrancar tiene que callar");
        x.escribir(0x00, 0x01);
        let s = tocar(&mut x, 44100);
        // reloj * frecuencia / 8192 = 16000000 * 16 / 8192 = 31250 bytes por
        // segundo; con 32 bytes por ciclo, 977 Hz.
        let hz = crate::pruebas_comunes::frecuencia(&s, 0);
        assert!((hz - 977.0).abs() < 15.0, "{hz} Hz, se esperaban 977");
    }

    #[test]
    fn una_onda_de_su_memoria_suena_con_su_envolvente() {
        let mut x = X1_010::nuevo(RELOJ);
        // Onda 0: una cuadrada de 128 bytes.
        for i in 0..128u16 {
            x.escribir(0x1000 + i, if i < 64 { 0x40 } else { 0xC0 });
        }
        // Envolvente 0: todo a tope.
        for i in 0..128u16 {
            x.escribir(0x80 + i, 0xFF);
        }
        // Canal 1 en modo onda, frecuencia 0x1000.
        x.escribir(0x0A, 0x00); // frecuencia baja
        x.escribir(0x0B, 0x10); // frecuencia alta
        x.escribir(0x09, 0x00); // onda numero 0
        x.escribir(0x0C, 0x00); // envolvente parada
        x.escribir(0x0D, 0x00); // envolvente numero 0
        x.escribir(0x08, 0x03); // arrancar, modo onda
        let s = tocar(&mut x, 44100);
        // reloj * frecuencia / 131072 / 128 muestras por vuelta:
        // 16000000 * 4096 / 131072 = 500000 muestras por segundo entre 128 =
        // 3906 Hz.
        let hz = crate::pruebas_comunes::frecuencia(&s, 0);
        assert!((hz - 3906.0).abs() < 60.0, "{hz} Hz, se esperaban 3906");
    }

    #[test]
    fn la_envolvente_de_una_pasada_para_el_canal() {
        let mut x = X1_010::nuevo(RELOJ);
        for i in 0..128u16 {
            x.escribir(0x1000 + i, if i < 64 { 0x40 } else { 0xC0 });
            x.escribir(0x80 + i, 0xFF);
        }
        x.escribir(0x02, 0x00);
        x.escribir(0x03, 0x10);
        x.escribir(0x01, 0x00);
        x.escribir(0x04, 0x40); // envolvente corriendo
        x.escribir(0x05, 0x00);
        x.escribir(0x00, 0x07); // arrancar, onda, una sola pasada
        let s = tocar(&mut x, 44100);
        assert!(s[..2000].iter().any(|v| *v != 0), "tendria que empezar sonando");
        assert!(s[40000..].iter().all(|v| *v == 0), "la envolvente tendria que haberlo parado");
    }

    #[test]
    fn al_llegar_al_final_de_la_muestra_se_calla() {
        let mut x = X1_010::nuevo(RELOJ);
        let rom: Vec<u8> = (0..0x20000u32).map(|i| if (i / 16) % 2 == 0 { 0x40 } else { 0xC0 }).collect();
        x.cargar_rom(0x20000, 0, &rom);
        x.escribir(0x01, 0xFF);
        x.escribir(0x02, 64);
        x.escribir(0x04, 0x01);
        x.escribir(0x05, (0x100u32 - 0x02) as u8); // solo una pagina
        x.escribir(0x00, 0x01);
        let s = tocar(&mut x, 44100);
        assert!(s[..2000].iter().any(|v| *v != 0));
        assert!(s[40000..].iter().all(|v| *v == 0), "tendria que haberse callado");
    }
}
