//! El K054539 de Konami: el chip de muestras de las placas de los noventa
//! (Mystic Warriors, Violent Storm, Metamorphic Force...). Ocho canales que
//! leen de una ROM en PCM de 8 o de 16 bits o en el DPCM de Konami, cada uno
//! con su volumen, su sitio en el estereo y su eco.
//!
//! Hecho siguiendo el de MAME tal y como lo lleva libvgm (`k054539.c`). El
//! chip saca una muestra cada 384 ciclos. Los registros, 0x20 por canal:
//!
//!   00-02   cuanto avanza por muestra (24 bits)
//!   03      el volumen (0 es a tope, 0x40 son 36 dB menos)
//!   04      el volumen del eco       05  el sitio en el estereo
//!   06-07   cuanto tarda el eco      08-0A  donde vuelve
//!   0C-0E   por donde va
//!
//! y detras, los de todos: en 0x200 dos bytes por canal (el tipo de muestra
//! en los bits 2 y 3 del primero, al reves en el 5, y la vuelta en el bit 0
//! del segundo), en 0x214 arrancar, en 0x215 parar, en 0x22C los que estan
//! sonando y en 0x22F el bit 0, que es el que deja salir el sonido.

use crate::HZ;

const CANALES: usize = 8;
/// Lo que suma cada media cifra del DPCM, ya por 0x100.
const DPCM: [i32; 16] = [0, 1, 2, 4, 8, 16, 32, 64, 0, -64, -32, -16, -8, -4, -2, -1];
/// Lo que mide la memoria del eco.
const ECO: usize = 0x2000;

#[derive(Clone, Copy, Default)]
struct Canal {
    resto: u32,
    donde: u32,
    valor: i32,
    sonando: bool,
}

pub struct K054539 {
    reg: [u8; 0x230],
    canales: [Canal; CANALES],
    rom: Vec<u8>,
    volumen: [f32; 256],
    sitio: [f32; 0xF],
    eco: Vec<i32>,
    eco_donde: usize,
    por_muestra: f64,
    fase: f64,
    ultima: (f64, f64),
}

impl K054539 {
    pub fn nuevo(reloj: u32) -> K054539 {
        let mut volumen = [0f32; 256];
        for (i, v) in volumen.iter_mut().enumerate() {
            // 36 dB de caida repartidos en 0x40 escalones, y la cuarta parte.
            *v = (10f64.powf(-36.0 * i as f64 / 64.0 / 20.0) / 4.0) as f32;
        }
        let mut sitio = [0f32; 0xF];
        for (i, s) in sitio.iter_mut().enumerate() {
            *s = ((i as f64).sqrt() / (0xE as f64).sqrt()) as f32;
        }
        K054539 {
            reg: [0; 0x230],
            canales: [Canal::default(); CANALES],
            rom: Vec::new(),
            volumen,
            sitio,
            eco: vec![0; ECO],
            eco_donde: 0,
            por_muestra: (reloj.max(1) as f64 / 384.0) / HZ as f64,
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
        let dir = (dir as usize) % 0x230;
        match dir {
            0x214 => {
                for ch in 0..CANALES {
                    if v & (1 << ch) != 0 {
                        let base = ch * 0x20;
                        let donde = self.reg[base + 0x0C] as u32
                            | (self.reg[base + 0x0D] as u32) << 8
                            | (self.reg[base + 0x0E] as u32) << 16;
                        self.canales[ch] = Canal { resto: 0, donde, valor: 0, sonando: true };
                        self.reg[0x22C] |= 1 << ch;
                    }
                }
                return;
            }
            0x215 => {
                for ch in 0..CANALES {
                    if v & (1 << ch) != 0 {
                        self.canales[ch].sonando = false;
                        self.reg[0x22C] &= !(1 << ch);
                    }
                }
                return;
            }
            _ => {}
        }
        self.reg[dir] = v;
    }

    fn byte(&self, dir: u32) -> u8 {
        if self.rom.is_empty() {
            0
        } else {
            self.rom[(dir as usize) % self.rom.len()]
        }
    }

    /// El sitio en el estereo: los valores que el chip entiende son 0x11 a
    /// 0x1F y 0x81 a 0x8F; cualquier otro se queda en el centro.
    fn mano(&self, v: u8) -> usize {
        match v {
            0x11..=0x1F => (v - 0x11) as usize,
            0x81..=0x8F => (v - 0x81) as usize,
            _ => 0xE / 2,
        }
    }

    fn muestra_propia(&mut self) -> (i32, i32) {
        if self.reg[0x22F] & 1 == 0 || self.rom.is_empty() {
            return (0, 0);
        }
        let (mut izq, mut der) = (0f32, 0f32);
        // Lo que dejo el eco en esta posicion, y se vacia.
        let del_eco = self.eco[self.eco_donde];
        self.eco[self.eco_donde] = 0;
        izq += del_eco as f32;
        der += del_eco as f32;

        for ch in 0..CANALES {
            if !self.canales[ch].sonando {
                continue;
            }
            let base = ch * 0x20;
            let delta = self.reg[base] as u32
                | (self.reg[base + 1] as u32) << 8
                | (self.reg[base + 2] as u32) << 16;
            let tipo = self.reg[0x200 + ch * 2] & 0xC;
            let al_reves = self.reg[0x200 + ch * 2] & 0x20 != 0;
            let vuelve = self.reg[0x201 + ch * 2] & 1 != 0;
            let volumen = self.volumen[self.reg[base + 3] as usize];
            let mano = self.mano(self.reg[base + 5]);
            let (l, r) = (self.sitio[mano] * volumen, self.sitio[0xE - mano] * volumen);
            let eco_vol = {
                let b = (self.reg[base + 3] as u32 + self.reg[base + 4] as u32).min(255) as usize;
                self.volumen[b] / 2.0
            };
            let tarda = ((self.reg[base + 6] as usize | (self.reg[base + 7] as usize) << 8) >> 3) % ECO;
            let vuelve_a = self.reg[base + 8] as u32
                | (self.reg[base + 9] as u32) << 8
                | (self.reg[base + 0x0A] as u32) << 16;

            let mut c = self.canales[ch];
            c.resto += delta;
            let pasos = c.resto >> 16;
            c.resto &= 0xFFFF;
            let mut apagar = false;
            for _ in 0..pasos {
                let paso: u32 = if tipo == 0x4 { 2 } else { 1 };
                c.donde = if al_reves { c.donde.wrapping_sub(paso) } else { c.donde.wrapping_add(paso) };
                match tipo {
                    0x4 => {
                        let v = self.byte(c.donde) as u32 | (self.byte(c.donde + 1) as u32) << 8;
                        if v == 0x8000 {
                            if vuelve {
                                c.donde = vuelve_a;
                            } else {
                                apagar = true;
                                break;
                            }
                        } else {
                            c.valor = v as i16 as i32;
                        }
                    }
                    0x8 => {
                        // Media cifra: las de abajo en las posiciones pares.
                        let b = self.byte(c.donde >> 1);
                        if b == 0x88 {
                            if vuelve {
                                c.donde = vuelve_a;
                            } else {
                                apagar = true;
                                break;
                            }
                        } else {
                            let cifra = if c.donde & 1 == 0 { b & 0xF } else { b >> 4 } as usize;
                            c.valor = (c.valor + DPCM[cifra] * 0x100).clamp(-32768, 32767);
                        }
                    }
                    _ => {
                        let b = self.byte(c.donde);
                        if b == 0x80 {
                            if vuelve {
                                c.donde = vuelve_a;
                            } else {
                                apagar = true;
                                break;
                            }
                        } else {
                            c.valor = (b as i8 as i32) << 8;
                        }
                    }
                }
            }
            izq += c.valor as f32 * l;
            der += c.valor as f32 * r;
            let donde_eco = (self.eco_donde + tarda) % ECO;
            self.eco[donde_eco] += (c.valor as f32 * eco_vol) as i32;
            if apagar {
                c.sonando = false;
                self.reg[0x22C] &= !(1 << ch);
            }
            self.canales[ch] = c;
            // El chip deja apuntado por donde va.
            self.reg[base + 0x0C] = c.donde as u8;
            self.reg[base + 0x0D] = (c.donde >> 8) as u8;
            self.reg[base + 0x0E] = (c.donde >> 16) as u8;
        }
        self.eco_donde = (self.eco_donde + 1) % ECO;
        (izq as i32, der as i32)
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

    /// El reloj de las placas de Konami con este chip.
    const RELOJ: u32 = 18_432_000;

    fn tocar(k: &mut K054539, pares: usize) -> Vec<i16> {
        let mut s = Vec::new();
        for _ in 0..pares {
            let (l, r) = k.muestra();
            s.push(crate::a_i16(l));
            s.push(crate::a_i16(r));
        }
        s
    }

    fn pon(k: &mut K054539, ch: u16, delta: u32, donde: u32, vuelve: u32, tipo: u8, con_vuelta: bool) {
        let b = ch * 0x20;
        for (r, v) in [
            (b, delta as u8),
            (b + 1, (delta >> 8) as u8),
            (b + 2, (delta >> 16) as u8),
            (b + 3, 0x00),        // volumen a tope
            (b + 4, 0x00),        // sin eco
            (b + 5, 0x18),        // en medio
            (b + 6, 0x00),
            (b + 7, 0x00),
            (b + 8, vuelve as u8),
            (b + 9, (vuelve >> 8) as u8),
            (b + 0x0A, (vuelve >> 16) as u8),
            (b + 0x0C, donde as u8),
            (b + 0x0D, (donde >> 8) as u8),
            (b + 0x0E, (donde >> 16) as u8),
        ] {
            k.escribir(r, v);
        }
        k.escribir(0x200 + ch * 2, tipo);
        k.escribir(0x201 + ch * 2, con_vuelta as u8);
    }

    fn con_onda() -> K054539 {
        let mut k = K054539::nuevo(RELOJ);
        // Onda cuadrada de 32 bytes por ciclo, sin el 0x80 (que es el final).
        let rom: Vec<u8> = (0..0x8000u32).map(|i| if (i / 16) % 2 == 0 { 0x40 } else { 0xC0 }).collect();
        k.cargar_rom(0x8000, 0, &rom);
        k.escribir(0x22F, 1);
        k
    }

    #[test]
    fn un_canal_de_pcm_suena_a_la_velocidad_que_se_le_pide() {
        let mut k = con_onda();
        pon(&mut k, 0, 0x8000, 0, 0, 0x0, true);
        assert!(tocar(&mut k, 500).iter().all(|v| *v == 0), "sin arrancar tiene que callar");
        k.escribir(0x214, 0x01);
        let s = tocar(&mut k, 44100);
        // 18432000 / 384 = 48000 muestras por segundo; con delta 0x8000
        // avanza media muestra por paso: 24000 bytes por segundo, que con 32
        // bytes por ciclo son 750 Hz.
        let hz = crate::pruebas_comunes::frecuencia(&s, 0);
        assert!((hz - 750.0).abs() < 12.0, "{hz} Hz, se esperaban 750");
    }

    #[test]
    fn el_sitio_del_estereo_manda_a_un_lado_o_a_otro() {
        let mut k = con_onda();
        pon(&mut k, 0, 0x8000, 0, 0, 0x0, true);
        k.escribir(0x05, 0x11); // todo a un lado
        k.escribir(0x214, 0x01);
        let s = tocar(&mut k, 4410);
        let izq: i64 = s.chunks_exact(2).map(|p| p[0].abs() as i64).sum();
        let der: i64 = s.chunks_exact(2).map(|p| p[1].abs() as i64).sum();
        assert!(der > izq * 4, "izq {izq}, der {der}");
    }

    #[test]
    fn el_dpcm_de_konami_suena_y_el_0x88_lo_acaba() {
        let mut k = K054539::nuevo(RELOJ);
        let mut rom = vec![0x91u8; 0x800]; // cifras 1 y 9: +0x100 y -0x4000
        rom[0x400] = 0x88; // el final
        k.cargar_rom(0x800, 0, &rom);
        k.escribir(0x22F, 1);
        pon(&mut k, 0, 0x8000, 0, 0, 0x8, false);
        k.escribir(0x214, 0x01);
        let s = tocar(&mut k, 44100);
        assert!(s[..2000].iter().any(|v| *v != 0), "el DPCM no suena");
        assert!(s[40000..].iter().all(|v| *v == 0), "el 0x88 tendria que haberlo acabado");
    }

    #[test]
    fn el_pcm_de_16_bits_lee_dos_bytes_por_muestra() {
        let mut k = K054539::nuevo(RELOJ);
        // Onda cuadrada de 16 muestras de 16 bits por ciclo.
        let mut rom = vec![0u8; 0x8000];
        for i in 0..0x4000usize {
            let v: i16 = if (i / 8) % 2 == 0 { 8000 } else { -8000 };
            rom[i * 2] = v as u8;
            rom[i * 2 + 1] = (v >> 8) as u8;
        }
        k.cargar_rom(0x8000, 0, &rom);
        k.escribir(0x22F, 1);
        pon(&mut k, 0, 0x1_0000, 0, 0, 0x4, true);
        k.escribir(0x214, 0x01);
        let s = tocar(&mut k, 44100);
        // 48000 muestras por segundo entre 16 por ciclo: 3000 Hz.
        let hz = crate::pruebas_comunes::frecuencia(&s, 0);
        assert!((hz - 3000.0).abs() < 50.0, "{hz} Hz, se esperaban 3000");
    }

    #[test]
    fn el_volumen_baja_como_dice_su_tabla() {
        let mut k = con_onda();
        pon(&mut k, 0, 0x8000, 0, 0, 0x0, true);
        k.escribir(0x214, 0x01);
        let fuerte = tocar(&mut k, 4410).iter().map(|v| v.abs() as i64).max().unwrap();
        let mut k = con_onda();
        pon(&mut k, 0, 0x8000, 0, 0, 0x0, true);
        k.escribir(0x03, 0x40); // 36 dB menos
        k.escribir(0x214, 0x01);
        let flojo = tocar(&mut k, 4410).iter().map(|v| v.abs() as i64).max().unwrap();
        let veces = fuerte as f64 / flojo.max(1) as f64;
        assert!((veces - 63.0).abs() < 8.0, "36 dB tendrian que ser 63 veces, y son {veces:.1}");
    }
}
