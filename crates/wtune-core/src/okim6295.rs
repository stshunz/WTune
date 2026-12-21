//! El OKI MSM6295: el chip de voces y percusion de muchas recreativas (las
//! CPS1 de Capcom entre ellas). Cuatro voces que tocan muestras de su ROM,
//! comprimidas en ADPCM de 4 bits, cada una con su volumen. Al principio de
//! la ROM va la lista de muestras: donde empieza y donde acaba cada una.
//!
//! Se le manda en dos bytes: el numero de muestra (con el bit alto puesto)
//! y, despues, que voz la toca y a que volumen. Un byte sin el bit alto
//! calla las voces que diga.
//!
//! La frecuencia de muestreo es su reloj entre 132 o entre 165, segun una
//! patilla. Sigue al de MAME tal como va en libvgm.

/// Lo que se multiplica cada muestra segun el volumen pedido.
const VOLUMENES: [i32; 16] = [0x20, 0x16, 0x10, 0x0B, 0x08, 0x06, 0x04, 0x03, 0x02, 0, 0, 0, 0, 0, 0, 0];
const CAMBIO_DE_PASO: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

/// Lo que suma cada trozo de 4 bits segun el paso en curso.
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

#[derive(Clone, Copy, Default)]
struct Voz {
    sonando: bool,
    empieza: usize,
    /// Por que trozo de 4 bits va y cuantos son.
    pos: usize,
    cuantos: usize,
    senal: i32,
    paso: i32,
    volumen: i32,
}

pub struct Okim6295 {
    rom: Vec<u8>,
    voces: [Voz; 4],
    /// La muestra pedida, a la espera del segundo byte.
    pendiente: Option<u8>,
    reloj: u32,
    reloj_a_trozos: [u8; 4],
    patilla7: bool,
    banco: usize,
    /// Para pasar de su frecuencia a la de salida.
    fase: f64,
    anterior: f64,
    actual: f64,
}

impl Okim6295 {
    pub(crate) fn estado(&self) -> u8 { self.voces.iter().enumerate().fold(0xf0, |v,(i,c)| v | ((c.sonando as u8) << i)) }
    /// `reloj` como viene en un VGM: con el bit alto diciendo la patilla 7.
    pub fn nuevo(reloj: u32) -> Okim6295 {
        Okim6295 { rom: Vec::new(), voces: [Voz::default(); 4], pendiente: None, reloj: reloj & 0x7FFF_FFFF, reloj_a_trozos: [0; 4], patilla7: reloj & 0x8000_0000 != 0, banco: 0, fase: 1.0, anterior: 0.0, actual: 0.0 }
    }

    pub fn cargar_rom(&mut self, total: usize, desde: usize, datos: &[u8]) {
        let total = total.min(16 << 20);
        if self.rom.len() < total {
            self.rom.resize(total, 0xFF);
        }
        if let Some(hueco) = self.rom.get_mut(desde..) {
            let n = hueco.len().min(datos.len());
            hueco[..n].copy_from_slice(&datos[..n]);
        }
    }

    /// Calla el chip, sin perder la ROM.
    pub fn reiniciar(&mut self) {
        self.voces = [Voz::default(); 4];
        self.pendiente = None;
        self.banco = 0;
        self.fase = 1.0;
        self.anterior = 0.0;
        self.actual = 0.0;
    }

    fn hz(&self) -> f64 {
        (self.reloj as f64 / if self.patilla7 { 132.0 } else { 165.0 }).max(1000.0)
    }

    fn byte(&self, dir: usize) -> u8 {
        self.rom.get(self.banco | (dir & 0x3_FFFF)).copied().unwrap_or(0)
    }

    pub fn escribir(&mut self, reg: u8, dato: u8) {
        match reg {
            0x00 => self.orden(dato),
            0x08..=0x0B => {
                self.reloj_a_trozos[(reg & 3) as usize] = if reg == 0x0B { dato & 0x7F } else { dato };
                if reg == 0x0B {
                    self.reloj = u32::from_le_bytes(self.reloj_a_trozos);
                }
            }
            0x0C => self.patilla7 = dato != 0,
            0x0F => self.banco = (dato as usize) << 18,
            _ => {}
        }
    }

    fn orden(&mut self, dato: u8) {
        if let Some(muestra) = self.pendiente.take() {
            for n in 0..4 {
                if dato & (0x10 << n) == 0 || self.voces[n].sonando {
                    continue;
                }
                let lista = muestra as usize * 8;
                let de = |c: &Okim6295, en: usize| (((c.byte(en) as usize) << 16) | ((c.byte(en + 1) as usize) << 8) | c.byte(en + 2) as usize) & 0x3_FFFF;
                let (empieza, acaba) = (de(self, lista), de(self, lista + 3));
                if empieza < acaba {
                    self.voces[n] = Voz { sonando: true, empieza, pos: 0, cuantos: 2 * (acaba - empieza + 1), senal: -2, paso: 0, volumen: VOLUMENES[(dato & 15) as usize] };
                }
            }
        } else if dato & 0x80 != 0 {
            self.pendiente = Some(dato & 0x7F);
        } else {
            for n in 0..4 {
                if dato & (8 << n) != 0 {
                    self.voces[n].sonando = false;
                }
            }
        }
    }

    /// Una muestra a la frecuencia del chip.
    fn propia(&mut self) -> f64 {
        let tabla = diferencias();
        let mut suma = 0i32;
        for n in 0..4 {
            let mut v = self.voces[n];
            if !v.sonando {
                continue;
            }
            let trozo = (self.byte(v.empieza + v.pos / 2) >> if v.pos & 1 == 0 { 4 } else { 0 }) & 15;
            v.senal = (v.senal + tabla[v.paso as usize * 16 + trozo as usize]).clamp(-2048, 2047);
            v.paso = (v.paso + CAMBIO_DE_PASO[(trozo & 7) as usize]).clamp(0, 48);
            suma += v.senal * v.volumen / 2;
            v.pos += 1;
            if v.pos >= v.cuantos {
                v.sonando = false;
            }
            self.voces[n] = v;
        }
        suma as f64 / 32768.0
    }

    /// Una muestra a la frecuencia de salida (`hz`).
    pub fn muestra(&mut self, hz: f64) -> f64 {
        let paso = self.hz() / hz;
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            self.anterior = self.actual;
            self.actual = self.propia();
        }
        let m = self.anterior + (self.actual - self.anterior) * self.fase;
        self.fase += paso;
        m
    }

    pub fn sonando(&self) -> usize {
        self.voces.iter().filter(|v| v.sonando).count()
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Una ROM con una muestra (la numero 1): una onda cuadrada de 16
    /// trozos por ciclo, hecha subiendo y bajando a paso fijo.
    pub fn rom() -> Vec<u8> {
        let mut r = vec![0u8; 0x400];
        // La lista: la muestra 1, de 0x100 a 0x2FF.
        r[8..14].copy_from_slice(&[0, 0x01, 0x00, 0, 0x02, 0xFF]);
        for n in 0..0x200 {
            // Ocho trozos subiendo y ocho bajando.
            r[0x100 + n] = if (n / 4) % 2 == 0 { 0x77 } else { 0xFF };
        }
        r
    }

    #[test]
    fn una_voz_toca_su_muestra_y_se_calla() {
        let mut c = Okim6295::nuevo(1_056_000 | 0x8000_0000);
        c.cargar_rom(0x400, 0, &rom());
        assert_eq!(c.hz(), 8000.0);
        // La muestra 1 por la voz 0, a todo volumen.
        c.escribir(0, 0x81);
        c.escribir(0, 0x10);
        assert_eq!(c.sonando(), 1);
        let m: Vec<f64> = (0..8000).map(|_| c.muestra(8000.0)).collect();
        // 1024 trozos: 1024 muestras a 8000 Hz, y luego nada.
        assert!(m[100..1000].iter().any(|v| v.abs() > 0.2));
        assert!(m[1100..].iter().all(|v| *v == 0.0));
        assert_eq!(c.sonando(), 0);
        // 16 trozos por ciclo: unos 64 ciclos.
        let ciclos = m[..1024].windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!((55..=70).contains(&ciclos), "{ciclos}");
        // A menos volumen suena mas flojo; y se puede callar a mano.
        c.escribir(0, 0x81);
        c.escribir(0, 0x24);
        let flojo: Vec<f64> = (0..500).map(|_| c.muestra(8000.0)).collect();
        let pico = |v: &[f64]| v.iter().fold(0.0f64, |a, b| a.max(b.abs()));
        assert!(pico(&flojo[100..]) < pico(&m[100..1000]) / 3.0);
        assert_eq!(c.sonando(), 1);
        c.escribir(0, 0x10);
        assert_eq!(c.sonando(), 0);
        // Con la otra patilla, el reloj entre 165.
        c.escribir(0x0C, 0);
        assert_eq!(c.hz(), 6400.0);
    }
}
