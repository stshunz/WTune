//! El YMZ280B de Yamaha: ocho voces de muestras, sin sintesis. Es el sonido
//! de muchas placas arcade de los noventa (Cave, Kaneko, Data East, Psikyo).
//! Cada voz lee de una ROM muestras comprimidas en ADPCM de 4 bits, o sin
//! comprimir de 8 o de 16, a la velocidad que se le diga, con su volumen,
//! su reparto entre los dos lados y un tramo que se repite.
//!
//! Sigue, cuenta por cuenta, el de MAME (de Aaron Giles) tal como lo
//! llevan libvgm y ZXTune. El chip trabaja a su reloj entre 192 (88200 Hz
//! con el de 16,9344 MHz) y pasa en linea recta de una muestra a otra.

use crate::HZ;

const UNO: i32 = 1 << 14;
const ESCALA_PASO: [i32; 8] = [0x0E6, 0x0E6, 0x0E6, 0x0E6, 0x133, 0x199, 0x200, 0x266];

#[derive(Clone, Copy, Default)]
struct Voz {
    sonando: bool,
    tecla: bool,
    repite: bool,
    modo: u8,
    fnum: u32,
    nivel: i32,
    pan: u8,
    empieza: u32,
    acaba: u32,
    vuelta_desde: u32,
    vuelta_hasta: u32,
    pos: u32,
    senal: i32,
    paso: i32,
    senal_vuelta: i32,
    paso_vuelta: i32,
    vueltas: u32,
    izquierda: i32,
    derecha: i32,
    avance: i32,
    entre: i32,
    previa: i32,
    actual: i32,
}

pub struct Ymz280b {
    v: [Voz; 8],
    registro: u8,
    teclas_permitidas: bool,
    rom: Vec<u8>,
    por_muestra: f64,
    fase: f64,
    ultima: (f64, f64),
}

impl Ymz280b {
    pub fn nuevo(reloj: u32) -> Ymz280b {
        let mut v = [Voz::default(); 8];
        for voz in v.iter_mut() {
            voz.entre = UNO;
            voz.paso = 0x7F;
            voz.avance = UNO / 512;
        }
        Ymz280b { v, registro: 0, teclas_permitidas: false, rom: Vec::new(), por_muestra: (reloj as f64 / 192.0) / HZ as f64, fase: 0.0, ultima: (0.0, 0.0) }
    }

    /// Un trozo de la ROM de muestras (un bloque de datos del VGM).
    pub fn cargar_rom(&mut self, largo_total: usize, desde: usize, datos: &[u8]) {
        let total = largo_total.clamp(1, 32 << 20);
        if self.rom.len() != total {
            self.rom = vec![0; total];
        }
        if desde < self.rom.len() {
            let cabe = datos.len().min(self.rom.len() - desde);
            self.rom[desde..desde + cabe].copy_from_slice(&datos[..cabe]);
        }
    }

    fn volumenes(v: &mut Voz) {
        let (nivel, pan) = (v.nivel, v.pan as i32);
        (v.izquierda, v.derecha) = match pan {
            8 => (nivel, nivel),
            0..=7 => (nivel, if pan == 0 { 0 } else { nivel * (pan - 1) / 7 }),
            _ => (nivel * (15 - pan) / 7, nivel),
        };
    }

    /// `puerto` 0 elige el registro; el 1 lo escribe.
    pub fn escribir(&mut self, puerto: u8, dato: u8) {
        if puerto & 1 == 0 {
            self.registro = dato;
            return;
        }
        let r = self.registro;
        let d = dato as u32;
        if r < 0x80 {
            let permitidas = self.teclas_permitidas;
            let v = &mut self.v[((r >> 2) & 7) as usize];
            match r & 0xE3 {
                0x00 => v.fnum = (v.fnum & 0x100) | d,
                0x01 => {
                    v.fnum = (v.fnum & 0xFF) | ((d & 1) << 8);
                    v.repite = dato & 0x10 != 0;
                    let mut dato = dato;
                    if dato & 0x60 == 0 {
                        dato &= 0x7F;
                    } else {
                        v.modo = (dato & 0x60) >> 5;
                    }
                    if !v.tecla && dato & 0x80 != 0 && permitidas {
                        v.sonando = true;
                        v.pos = v.empieza;
                        v.senal = 0;
                        v.senal_vuelta = 0;
                        v.paso = 0x7F;
                        v.paso_vuelta = 0x7F;
                        v.vueltas = 0;
                    } else if v.tecla && dato & 0x80 == 0 {
                        v.sonando = false;
                    }
                    v.tecla = dato & 0x80 != 0;
                }
                0x02 => {
                    v.nivel = d as i32;
                    Self::volumenes(v);
                }
                0x03 => {
                    v.pan = dato & 0x0F;
                    Self::volumenes(v);
                }
                // Las cuatro direcciones de cada voz, de 24 bits, en tres
                // registros cada una; se guardan en medios bytes.
                _ => {
                    let (mascara, despl) = match r & 0xE0 {
                        0x20 => (0x00FFFFu32 << 1, 17),
                        0x40 => (0xFF00FFu32 << 1, 9),
                        0x60 => (0xFFFF00u32 << 1, 1),
                        _ => return,
                    };
                    let campo = match r & 3 {
                        0 => &mut v.empieza,
                        1 => &mut v.vuelta_desde,
                        2 => &mut v.vuelta_hasta,
                        _ => &mut v.acaba,
                    };
                    *campo = (*campo & mascara) | (d << despl);
                }
            }
            // La velocidad: (fnum + 1) / 512 de muestra por paso del chip.
            let v = &mut self.v[((r >> 2) & 7) as usize];
            let fnum = if v.modo == 1 { v.fnum & 0xFF } else { v.fnum & 0x1FF };
            v.avance = ((fnum + 1) as i32 * UNO) / 512;
        } else if r == 0xFF {
            let permite = dato & 0x80 != 0;
            if self.teclas_permitidas && !permite {
                for v in self.v.iter_mut() {
                    v.sonando = false;
                }
            } else if !self.teclas_permitidas && permite {
                for v in self.v.iter_mut() {
                    if v.tecla && v.repite {
                        v.sonando = true;
                    }
                }
            }
            self.teclas_permitidas = permite;
        }
    }

    fn rom_en(&self, d: u32) -> u8 {
        self.rom.get((d & 0xFF_FFFF) as usize).copied().unwrap_or(0)
    }

    /// La muestra siguiente de una voz. Al acabarse se va apagando.
    fn siguiente(&mut self, n: usize) -> i32 {
        let mut v = self.v[n];
        if !v.sonando {
            return v.actual * 15 / 16;
        }
        let muestra;
        match v.modo {
            1 => {
                let val = (self.rom_en(v.pos / 2) >> ((!v.pos & 1) << 2)) as usize;
                v.senal = v.senal * 254 / 256;
                let valor = (val & 7) as i32 * 2 + 1;
                v.senal = (v.senal + v.paso * if val & 8 != 0 { -valor } else { valor } / 8).clamp(-32768, 32767);
                v.paso = ((v.paso * ESCALA_PASO[val & 7]) >> 8).clamp(0x7F, 0x6000);
                muestra = v.senal;
                v.pos += 1;
                if v.repite && v.pos == v.vuelta_desde && v.vueltas == 0 {
                    v.senal_vuelta = v.senal;
                    v.paso_vuelta = v.paso;
                }
            }
            2 => {
                muestra = self.rom_en(v.pos / 2) as i8 as i32 * 256;
                v.pos += 2;
            }
            3 => {
                muestra = (((self.rom_en(v.pos / 2) as u16) << 8) | self.rom_en(v.pos / 2 + 1) as u16) as i16 as i32;
                v.pos += 4;
            }
            _ => muestra = 0,
        }
        if v.repite && v.pos >= v.vuelta_hasta && v.tecla {
            v.pos = v.vuelta_desde;
            if v.modo == 1 {
                v.senal = v.senal_vuelta;
                v.paso = v.paso_vuelta;
            }
            v.vueltas += 1;
        }
        if v.pos >= v.acaba {
            v.sonando = false;
        }
        self.v[n] = v;
        muestra
    }

    fn muestra_propia(&mut self) -> (i32, i32) {
        let (mut izq, mut der) = (0i32, 0i32);
        for n in 0..8 {
            if !self.v[n].sonando && self.v[n].actual == 0 && self.v[n].previa == 0 {
                self.v[n].entre = UNO;
                continue;
            }
            while self.v[n].entre >= UNO {
                let s = self.siguiente(n);
                let v = &mut self.v[n];
                v.entre -= UNO;
                v.previa = v.actual;
                v.actual = s;
            }
            let v = &mut self.v[n];
            let m = (v.previa * (UNO - v.entre) + v.actual * v.entre) >> 14;
            izq += m * v.izquierda;
            der += m * v.derecha;
            v.entre += v.avance;
        }
        (izq >> 8, der >> 8)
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
            // La escala de libvgm para este chip: 0x98 de 0x100.
            let escala = n as f64 * 32768.0 * 256.0 / 152.0;
            self.ultima = (izq as f64 / escala, der as f64 / escala);
        }
        self.ultima
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    const RELOJ: u32 = 16_934_400;

    fn tocar(y: &mut Ymz280b, pares: usize) -> Vec<i16> {
        let mut s = Vec::new();
        for _ in 0..pares {
            let (l, r) = y.muestra();
            s.push(crate::a_i16(l));
            s.push(crate::a_i16(r));
        }
        s
    }

    fn reg(y: &mut Ymz280b, r: u8, v: u8) {
        y.escribir(0, r);
        y.escribir(1, v);
    }

    /// Los registros para tocar, en la voz 0, lo que hay desde 0x100 hasta
    /// `fin` de la ROM, repitiendolo.
    pub fn voz(modo: u8, fnum: u16, fin: u32, pan: u8) -> Vec<(u8, u8)> {
        vec![
            (0xFF, 0x80),
            (0x00, fnum as u8),
            (0x02, 0xFF),
            (0x03, pan),
            (0x20, 0x00),
            (0x40, 0x01),
            (0x60, 0x00),
            (0x21, 0x00),
            (0x41, 0x01),
            (0x61, 0x00),
            (0x22, (fin >> 16) as u8),
            (0x42, (fin >> 8) as u8),
            (0x62, fin as u8),
            (0x23, 0x7F),
            (0x43, 0xFF),
            (0x63, 0xFF),
            (0x01, 0x80 | 0x10 | (modo << 5) | (fnum >> 8) as u8),
        ]
    }

    #[test]
    fn las_muestras_sin_comprimir_suenan_a_su_velocidad_y_por_su_lado() {
        // 8 bits: una onda cuadrada de 32 muestras por ciclo. Con fnum 255
        // va a la mitad del ritmo del chip (44100 Hz): 1378 Hz.
        let mut y = Ymz280b::nuevo(RELOJ);
        let mut rom = vec![0u8; 0x100];
        rom.extend((0..0x100).map(|i| if (i / 16) % 2 == 0 { 0x60u8 } else { 0xA0 }));
        y.cargar_rom(0x1000, 0, &rom);
        assert!(tocar(&mut y, 1000).iter().all(|v| *v == 0));
        for (r, v) in voz(2, 255, 0x200, 0) {
            reg(&mut y, r, v);
        }
        let s = tocar(&mut y, 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[2000..], 0);
        assert!((hz - 1378.1).abs() < 6.0, "{hz} Hz");
        // Con el reparto a cero, solo por la izquierda.
        assert!(s.chunks_exact(2).all(|p| p[1] == 0) && s.iter().any(|v| *v > 8000));
        // Al doble de velocidad, una octava arriba.
        reg(&mut y, 0x00, 0xFF);
        reg(&mut y, 0x01, 0x80 | 0x10 | 0x40 | 0x01);
        let s = tocar(&mut y, 22050);
        let hz = crate::pruebas_comunes::frecuencia(&s[2000..], 0);
        assert!((hz - 2756.2).abs() < 12.0, "{hz} Hz");
        // Al soltar la tecla se apaga enseguida.
        reg(&mut y, 0x01, 0x10 | 0x40 | 0x01);
        assert!(tocar(&mut y, 4000)[4000..].iter().all(|v| *v == 0));
    }

    #[test]
    fn el_adpcm_se_descomprime_y_se_repite() {
        // Un tren de codigos que sube y baja: una onda de 16 muestras por
        // ciclo. Con fnum 255, 44100 / 16 = 2756 Hz.
        let mut y = Ymz280b::nuevo(RELOJ);
        let mut rom = vec![0u8; 0x100];
        for _ in 0..32 {
            rom.extend_from_slice(&[0x77, 0x77, 0xFF, 0xFF, 0xFF, 0xFF, 0x77, 0x77]);
        }
        y.cargar_rom(0x1000, 0, &rom);
        for (r, v) in voz(1, 255, 0x200, 8) {
            reg(&mut y, r, v);
        }
        let s = tocar(&mut y, 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[2000..], 0);
        assert!((hz - 2756.2).abs() < 14.0, "{hz} Hz");
        // Por los dos lados igual, y al cabo de un segundo sigue sonando.
        assert!(s.chunks_exact(2).all(|p| p[0] == p[1]) && s[80000..].iter().any(|v| v.abs() > 1000));
    }
}
