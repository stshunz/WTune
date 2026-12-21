//! El K053260 de Konami: las muestras de las recreativas de finales de los
//! ochenta y principios de los noventa (Simpsons, Sunset Riders, TMNT...).
//! Cuatro canales que leen de una ROM, en PCM de 8 bits o en el ADPCM de
//! Konami, cada uno con su tono, su volumen y uno de ocho sitios en el
//! estereo.
//!
//! Hecho siguiendo el de MAME tal y como lo lleva libvgm (`k053260.c`). Los
//! registros, contando desde el 0x08 y ocho por canal:
//!
//!   +0, +1   el tono, 12 bits
//!   +2, +3   cuanto dura
//!   +4, +5, +6   donde empieza, 21 bits
//!   +7       el volumen, 7 bits
//!
//! y los de todos: 0x28 arrancar (bits 0-3) y al reves (bits 4-7), 0x2A
//! vuelta (bits 0-3) y ADPCM (bits 4-7), 0x2C y 0x2D el sitio en el estereo
//! de cada canal y 0x2F el bit 1, que es el que deja salir el sonido.
//!
//! El chip saca una muestra cada 64 ciclos y el tono se cuenta al reves: la
//! frecuencia de la muestra es reloj / (4096 - tono).

use crate::HZ;

const CANALES: usize = 4;

/// Lo que suma cada media cifra del ADPCM de Konami.
const ADPCM: [i8; 16] = [0, 1, 2, 4, 8, 16, 32, 64, -128, -64, -32, -16, -8, -4, -2, -1];

/// Los ocho sitios del estereo, en coma fija de 16 bits.
const SITIOS: [(i32, i32); 8] = [
    (0, 0),
    (65536, 0),
    (59870, 26656),
    (53684, 37950),
    (46341, 46341),
    (37950, 53684),
    (26656, 59870),
    (0, 65536),
];

#[derive(Clone, Copy, Default)]
struct Canal {
    tono: u32,
    dura: u32,
    empieza: u32,
    volumen: i32,
    sitio: usize,
    vuelta: bool,
    adpcm: bool,
    al_reves: bool,
    suena: bool,
    donde: u32,
    cuenta: u32,
    salida: i32,
}

pub struct K053260 {
    canales: [Canal; CANALES],
    rom: Vec<u8>,
    suelta_sonido: bool,
    arrancados: u8,
    por_muestra: f64,
    fase: f64,
    ultima: (f64, f64),
}

impl K053260 {
    pub fn nuevo(reloj: u32) -> K053260 {
        K053260 {
            canales: [Canal::default(); CANALES],
            rom: Vec::new(),
            suelta_sonido: false,
            arrancados: 0,
            por_muestra: (reloj.max(1) as f64 / 64.0) / HZ as f64,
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

    pub fn escribir(&mut self, dir: u8, v: u8) {
        let dir = (dir & 0x3F) as usize;
        if (0x08..0x28).contains(&dir) {
            let ch = (dir - 8) / 8;
            let c = &mut self.canales[ch];
            match dir & 7 {
                0 => c.tono = (c.tono & 0xF00) | v as u32,
                1 => c.tono = (c.tono & 0x0FF) | ((v as u32 & 0xF) << 8),
                2 => c.dura = (c.dura & 0xFF00) | v as u32,
                3 => c.dura = (c.dura & 0x00FF) | ((v as u32) << 8),
                4 => c.empieza = (c.empieza & 0x1F_FF00) | v as u32,
                5 => c.empieza = (c.empieza & 0x1F_00FF) | ((v as u32) << 8),
                6 => c.empieza = (c.empieza & 0x00_FFFF) | ((v as u32 & 0x1F) << 16),
                _ => c.volumen = (v & 0x7F) as i32,
            }
            return;
        }
        match dir {
            0x28 => {
                for ch in 0..CANALES {
                    let bit = 1 << ch;
                    let antes = self.arrancados & bit != 0;
                    let ahora = v & bit != 0;
                    self.canales[ch].al_reves = v & (bit << 4) != 0;
                    if ahora && !antes {
                        // Arranca: el chip empieza un paso mas alla de donde
                        // dice el registro, que es como quita el salto de
                        // continua del ADPCM.
                        let c = &mut self.canales[ch];
                        c.suena = true;
                        c.donde = 0;
                        c.cuenta = 0x1000;
                        c.salida = 0;
                    } else if !ahora {
                        self.canales[ch].suena = false;
                    }
                }
                self.arrancados = v;
            }
            0x2A => {
                for ch in 0..CANALES {
                    self.canales[ch].vuelta = v & (1 << ch) != 0;
                    self.canales[ch].adpcm = v & (0x10 << ch) != 0;
                }
            }
            0x2C => {
                self.canales[0].sitio = (v & 7) as usize;
                self.canales[1].sitio = ((v >> 3) & 7) as usize;
            }
            0x2D => {
                self.canales[2].sitio = (v & 7) as usize;
                self.canales[3].sitio = ((v >> 3) & 7) as usize;
            }
            0x2F => self.suelta_sonido = v & 2 != 0,
            _ => {}
        }
    }

    fn muestra_propia(&mut self) -> (i32, i32) {
        if !self.suelta_sonido {
            return (0, 0);
        }
        let (mut izq, mut der) = (0i32, 0i32);
        for c in self.canales.iter_mut() {
            if !c.suena {
                continue;
            }
            c.cuenta += 64;
            while c.cuenta >= 0x1000 {
                c.cuenta = c.cuenta - 0x1000 + c.tono;
                c.donde += 1;
                let bytes = c.donde >> u32::from(c.adpcm);
                if bytes > c.dura {
                    if c.vuelta {
                        c.donde = 0;
                        c.salida = 0;
                        continue;
                    }
                    c.suena = false;
                    break;
                }
                let dir = if c.al_reves {
                    c.empieza.wrapping_sub(bytes)
                } else {
                    c.empieza.wrapping_add(bytes)
                };
                let v = if self.rom.is_empty() {
                    0
                } else {
                    self.rom[dir as usize % self.rom.len()]
                };
                if c.adpcm {
                    let media = if c.donde & 1 != 0 { v >> 4 } else { v };
                    c.salida = (c.salida as i8).wrapping_add(ADPCM[(media & 0xF) as usize]) as i32;
                } else {
                    c.salida = v as i8 as i32;
                }
            }
            let (l, r) = SITIOS[c.sitio];
            izq += (c.salida * c.volumen * l) >> 15;
            der += (c.salida * c.volumen * r) >> 15;
        }
        (izq.clamp(-32768, 32767), der.clamp(-32768, 32767))
    }

    /// La muestra siguiente a la frecuencia de salida, de -1 a 1 por lado.
    pub fn muestra(&mut self) -> (f64, f64) {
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

    const RELOJ: u32 = 3_579_545;

    fn con_onda() -> K053260 {
        let mut k = K053260::nuevo(RELOJ);
        // Una onda cuadrada de 32 bytes por ciclo desde el byte 0.
        let rom: Vec<u8> = (0..0x8000u32).map(|i| if (i / 16) % 2 == 0 { 0x60 } else { 0xA0 }).collect();
        k.cargar_rom(0x8000, 0, &rom);
        k
    }

    fn tocar(k: &mut K053260, pares: usize) -> Vec<i16> {
        let mut s = Vec::new();
        for _ in 0..pares {
            let (l, r) = k.muestra();
            s.push(crate::a_i16(l));
            s.push(crate::a_i16(r));
        }
        s
    }

    fn pon(k: &mut K053260, ch: u8, tono: u32, dura: u32, empieza: u32, vol: u8) {
        let b = 8 + ch * 8;
        for (r, v) in [
            (b, (tono & 0xFF) as u8),
            (b + 1, (tono >> 8) as u8),
            (b + 2, (dura & 0xFF) as u8),
            (b + 3, (dura >> 8) as u8),
            (b + 4, (empieza & 0xFF) as u8),
            (b + 5, ((empieza >> 8) & 0xFF) as u8),
            (b + 6, ((empieza >> 16) & 0x1F) as u8),
            (b + 7, vol),
        ] {
            k.escribir(r, v);
        }
    }

    #[test]
    fn un_canal_de_pcm_suena_al_tono_que_se_le_pide() {
        let mut k = con_onda();
        // Sin el bit que suelta el sonido, no sale nada.
        pon(&mut k, 0, 0x0F00, 0x7000, 0, 0x7F);
        k.escribir(0x2C, 1); // todo a la izquierda
        k.escribir(0x28, 0x01);
        assert!(tocar(&mut k, 500).iter().all(|v| *v == 0), "sin soltar el sonido tiene que callar");
        k.escribir(0x2F, 0x02);
        let s = tocar(&mut k, 44100);
        // reloj / (4096 - 0x0F00) = 3579545 / 256 = 13982 muestras por
        // segundo; con 32 bytes por ciclo, 437 Hz.
        let hz = crate::pruebas_comunes::frecuencia(&s, 0);
        assert!((hz - 437.0).abs() < 8.0, "{hz} Hz, se esperaban 437");
        // Y todo por la izquierda.
        assert!(s.chunks_exact(2).all(|p| p[1] == 0), "el sitio del estereo no se respeta");
    }

    #[test]
    fn el_sitio_del_estereo_reparte_los_dos_lados() {
        let mut k = con_onda();
        k.escribir(0x2F, 0x02);
        pon(&mut k, 0, 0x0F00, 0x7000, 0, 0x7F);
        k.escribir(0x2C, 4); // en medio
        k.escribir(0x28, 0x01);
        let s = tocar(&mut k, 4410);
        let izq: i64 = s.chunks_exact(2).map(|p| p[0].abs() as i64).sum();
        let der: i64 = s.chunks_exact(2).map(|p| p[1].abs() as i64).sum();
        assert!(izq > 0 && (izq - der).abs() < izq / 20, "izq {izq}, der {der}");
    }

    #[test]
    fn el_adpcm_de_konami_sube_y_baja_como_su_tabla() {
        let mut k = K053260::nuevo(RELOJ);
        // Medias cifras 1 y 9: +1 y -64 una detras de otra, que es una onda
        // cuadrada de dos pasos por byte.
        let rom = vec![0x91u8; 0x1000];
        k.cargar_rom(0x1000, 0, &rom);
        k.escribir(0x2F, 0x02);
        pon(&mut k, 0, 0x0F00, 0x0800, 0, 0x7F);
        k.escribir(0x2C, 1);
        k.escribir(0x2A, 0x10); // canal 0 en ADPCM
        k.escribir(0x28, 0x01);
        let s = tocar(&mut k, 4410);
        assert!(s.iter().any(|v| *v != 0), "el ADPCM no suena");
        // Con +1 y -64 la onda se queda por debajo de cero.
        let menores = s.chunks_exact(2).filter(|p| p[0] < 0).count();
        assert!(menores > 1000, "solo {menores} muestras por debajo de cero");
    }

    #[test]
    fn sin_vuelta_se_calla_al_acabar_y_con_vuelta_sigue() {
        let mut k = con_onda();
        k.escribir(0x2F, 0x02);
        // Una muestra corta: 200 bytes.
        pon(&mut k, 0, 0x0F00, 200, 0, 0x7F);
        k.escribir(0x2C, 1);
        k.escribir(0x28, 0x01);
        let s = tocar(&mut k, 4410);
        assert!(s[..200].iter().any(|v| *v != 0));
        assert!(s[3000..].iter().all(|v| *v == 0), "sin vuelta tendria que haberse callado");
        // Y ahora con vuelta.
        k.escribir(0x28, 0x00);
        k.escribir(0x2A, 0x01);
        k.escribir(0x28, 0x01);
        let s = tocar(&mut k, 44100);
        assert!(s[80000..].iter().any(|v| *v != 0), "con vuelta tendria que seguir sonando");
    }
}
