//! El OKI MSM6258: el chip de voces y percusion del Sharp X68000. Una sola
//! voz de ADPCM de 4 bits, sin memoria propia: el programa le va dando los
//! datos byte a byte mientras suena (en un VGM, una orden por byte), y el
//! los descomprime a la frecuencia que le marca su reloj (8 o 4 MHz entre
//! 1024, 768 o 512). El X68000 le anade un registro para mandarlo a la
//! izquierda, a la derecha o a los dos lados.
//!
//! Sigue al de MAME tal como va en libvgm, con su pequena cola de datos
//! para que un byte que llega un poco antes o despues no se pierda.

const DIVISORES: [u32; 4] = [1024, 768, 512, 512];
const CAMBIO_DE_PASO: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

fn diferencias() -> &'static [i32; 49 * 16] {
    static TABLA: std::sync::OnceLock<[i32; 49 * 16]> = std::sync::OnceLock::new();
    TABLA.get_or_init(|| {
        let mut t = [0i32; 49 * 16];
        for paso in 0..49 {
            let v = (16.0 * 1.1f64.powi(paso as i32)).floor() as i32;
            for n in 0..16 {
                let d = v / 8 + if n & 1 != 0 { v / 4 } else { 0 } + if n & 2 != 0 { v / 2 } else { 0 } + if n & 4 != 0 { v } else { 0 };
                t[paso * 16 + n] = if n & 8 != 0 { -d } else { d };
            }
        }
        t
    })
}

pub struct Okim6258 {
    reloj: u32,
    reloj_a_trozos: [u8; 4],
    divisor: u32,
    /// La precision de su salida: 10 o 12 bits.
    mascara: i32,
    sonando: bool,
    senal: i32,
    paso: i32,
    dato: u8,
    mitad: u32,
    /// La cola: ocho bytes, por donde se escribe (bits bajos) y por donde
    /// se lee (bits altos), y cuanto lleva sin datos.
    cola: [u8; 8],
    cola_pos: u8,
    vacia: u8,
    lados: u8,
    ultima: i32,
    fase: f64,
    anterior: (f64, f64),
    actual: (f64, f64),
}

impl Okim6258 {
    /// `opciones` es el byte de la cabecera del VGM: el divisor del reloj
    /// (bits 0 y 1) y si saca 12 bits en vez de 10 (bit 3).
    pub fn nuevo(reloj: u32, opciones: u8) -> Okim6258 {
        let bits = if opciones & 8 != 0 { 12 } else { 10 };
        Okim6258 { reloj, reloj_a_trozos: reloj.to_le_bytes(), divisor: DIVISORES[(opciones & 3) as usize], mascara: !((1 << (12 - bits)) - 1), sonando: false, senal: -2, paso: 0, dato: 0, mitad: 0, cola: [0; 8], cola_pos: 0, vacia: 0xFF, lados: 0, ultima: 0, fase: 1.0, anterior: (0.0, 0.0), actual: (0.0, 0.0) }
    }

    fn hz(&self) -> f64 {
        (((self.reloj + self.divisor / 2) / self.divisor) as f64).max(1000.0)
    }

    pub fn escribir(&mut self, reg: u8, v: u8) {
        match reg {
            0x00 => {
                if v & 1 != 0 {
                    self.sonando = false;
                } else if v & 2 != 0 {
                    if !self.sonando {
                        self.sonando = true;
                        self.senal = -2;
                        self.cola[0] = v;
                        self.cola_pos = 0x01;
                        self.vacia = 0;
                    }
                    self.paso = 0;
                    self.mitad = 0;
                } else {
                    self.sonando = false;
                }
            }
            0x01 => {
                if self.vacia >= 4 {
                    self.cola_pos = 0;
                }
                self.cola[(self.cola_pos & 7) as usize] = v;
                self.cola_pos = (self.cola_pos + 1) & 0xF7;
                if self.cola_pos >> 4 == self.cola_pos & 0x0F {
                    // La escritura ha alcanzado a la lectura: se pisa el
                    // ultimo en vez de dar la vuelta.
                    self.cola_pos = (self.cola_pos & 0xF0) | (self.cola_pos.wrapping_sub(1) & 7);
                }
                self.vacia = 0;
            }
            0x02 => self.lados = v,
            0x08..=0x0B => {
                self.reloj_a_trozos[(reg & 3) as usize] = v;
                if reg == 0x0B {
                    self.reloj = u32::from_le_bytes(self.reloj_a_trozos);
                }
            }
            0x0C => self.divisor = DIVISORES[(v & 3) as usize],
            _ => {}
        }
    }

    fn propia(&mut self) -> (f64, f64) {
        if !self.sonando {
            return (0.0, 0.0);
        }
        if self.mitad == 0 {
            if self.vacia == 0 {
                self.dato = self.cola[(self.cola_pos >> 4) as usize & 7];
                self.cola_pos = (self.cola_pos + 0x10) & 0x7F;
                if self.cola_pos >> 4 == self.cola_pos & 0x0F {
                    self.vacia += 1;
                }
            } else if self.vacia < 0x80 {
                self.vacia += 1;
            }
        }
        let trozo = ((self.dato >> self.mitad) & 15) as usize;
        if self.vacia < 2 {
            self.senal = ((diferencias()[self.paso as usize * 16 + trozo] << 8) + self.senal * 245) >> 8;
            self.senal = self.senal.clamp(-2048, 2047);
            self.paso = (self.paso + CAMBIO_DE_PASO[trozo & 7]).clamp(0, 48);
            self.ultima = self.senal;
        } else if self.vacia & 1 != 0 {
            // Sin datos: la senal se va apagando.
            self.senal = self.senal * 15 / 16;
            self.ultima = self.senal;
        }
        self.mitad ^= 4;
        let m = ((self.ultima & self.mascara) << 4) as f64 / 32768.0;
        (if self.lados & 2 != 0 { 0.0 } else { m }, if self.lados & 1 != 0 { 0.0 } else { m })
    }

    /// Una muestra a la frecuencia de salida (`hz`).
    pub fn muestra(&mut self, hz: f64) -> (f64, f64) {
        let paso = self.hz() / hz;
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            self.anterior = self.actual;
            self.actual = self.propia();
        }
        let f = self.fase;
        let m = (self.anterior.0 + (self.actual.0 - self.anterior.0) * f, self.anterior.1 + (self.actual.1 - self.anterior.1) * f);
        self.fase += paso;
        m
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn descomprime_lo_que_le_van_dando_y_reparte_por_lados() {
        // 8 MHz entre 512: 15625 Hz. Un byte cada dos muestras.
        let mut c = Okim6258::nuevo(8_000_000, 2);
        assert_eq!(c.hz(), 15625.0);
        c.escribir(0, 2);
        let mut m = Vec::new();
        for n in 0..4000 {
            // Cuatro trozos subiendo y cuatro bajando: una onda de 8.
            c.escribir(1, if (n / 2) % 2 == 0 { 0x77 } else { 0xFF });
            m.push(c.muestra(15625.0));
            m.push(c.muestra(15625.0));
        }
        let ciclos = m.windows(2).filter(|w| w[0].0 < 0.0 && w[1].0 >= 0.0).count();
        assert!((900..=1100).contains(&ciclos), "{ciclos}");
        assert!(m[100..].iter().any(|x| x.0.abs() > 0.3));
        assert!(m.iter().all(|x| x.0 == x.1));
        // Solo por la derecha.
        c.escribir(2, 2);
        c.escribir(1, 0x77);
        c.muestra(15625.0);
        c.muestra(15625.0);
        let x = c.muestra(15625.0);
        assert!(x.0 == 0.0 && x.1 != 0.0, "{x:?}");
        // Sin mas datos se va apagando, y parado calla.
        let cola: Vec<(f64, f64)> = (0..4000).map(|_| c.muestra(15625.0)).collect();
        assert!(cola[3900].1.abs() < 0.01);
        c.escribir(0, 1);
        assert!((0..100).map(|_| c.muestra(15625.0)).skip(5).all(|x| x.1 == 0.0));
        // El divisor y el reloj se pueden cambiar en marcha.
        c.escribir(0x0C, 0);
        assert_eq!(c.hz(), 7813.0);
    }
}
