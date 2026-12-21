//! El Sega PCM: las muestras de las placas de Sega de los ochenta (Out Run,
//! After Burner, Space Harrier...). Dieciseis canales que leen muestras de
//! 8 bits de una ROM, cada uno con su volumen a cada lado, su velocidad y
//! su tramo de vuelta.
//!
//! Hecho siguiendo el de MAME tal como lo lleva libvgm (el de ZXTune). El
//! chip es una memoria de 2 KB con ocho registros por canal en dos mitades:
//!
//!   0x02, 0x03   volumen a la izquierda y a la derecha (7 bits)
//!   0x04, 0x05   donde vuelve (los 16 bits altos de la direccion)
//!   0x06         donde acaba (el byte alto)
//!   0x07         cuanto avanza por muestra
//!   0x84, 0x85   por donde va
//!   0x86         bit 0: parado; bit 1: sin vuelta; el resto, el banco
//!
//! Saca una muestra cada 128 ciclos de su reloj (31250 Hz con 4 MHz).

use crate::HZ;

pub struct SegaPcm {
    ram: Vec<u8>,
    bajo: [u8; 16],
    rom: Vec<u8>,
    desplaza_banco: u32,
    mascara_banco: u32,
    mascara_interfaz: u32,
    por_muestra: f64,
    fase: f64,
    ultima: (f64, f64),
}

impl SegaPcm {
    /// `interfaz` es lo que dice la cabecera del VGM de como estan puestos
    /// los bancos: el desplazamiento en el byte bajo y la mascara en el
    /// tercero.
    pub fn nuevo(reloj: u32, interfaz: u32) -> SegaPcm {
        let desplaza_banco = interfaz & 0xFF;
        let mascara_interfaz = match (interfaz >> 16) & 0xFF {
            0 => 0x70,
            m => m,
        };
        let mut p = SegaPcm {
            ram: vec![0xFF; 0x800],
            bajo: [0; 16],
            rom: Vec::new(),
            desplaza_banco: desplaza_banco.min(31),
            mascara_banco: 0,
            mascara_interfaz,
            por_muestra: (reloj as f64 / 128.0) / HZ as f64,
            fase: 0.0,
            ultima: (0.0, 0.0),
        };
        p.reservar(0x80000);
        p
    }

    fn reservar(&mut self, largo: usize) {
        if self.rom.len() != largo {
            // 0x80 es el silencio de estas muestras.
            self.rom = vec![0x80; largo];
        }
        self.mascara_banco = self.mascara_interfaz & (0x1F_FFFF >> self.desplaza_banco);
    }

    /// Un trozo de la ROM de muestras (un bloque de datos del VGM).
    pub fn cargar_rom(&mut self, largo_total: usize, desde: usize, datos: &[u8]) {
        self.reservar(largo_total.clamp(1, 16 << 20));
        if desde < self.rom.len() {
            let cabe = datos.len().min(self.rom.len() - desde);
            self.rom[desde..desde + cabe].copy_from_slice(&datos[..cabe]);
        }
    }

    pub(crate) fn leer(&self, dir: u16) -> u8 { self.ram[(dir & 0x7ff) as usize] }

    pub fn escribir(&mut self, dir: u16, v: u8) {
        self.ram[(dir & 0x7FF) as usize] = v;
    }

    fn muestra_propia(&mut self) -> (i32, i32) {
        let (mut izq, mut der) = (0i32, 0i32);
        for ch in 0..16 {
            let r = 8 * ch;
            if self.ram[r + 0x86] & 1 != 0 {
                continue;
            }
            let banco = ((self.ram[r + 0x86] as u32 & self.mascara_banco) << self.desplaza_banco) as usize;
            let mut dir = (self.ram[r + 0x85] as u32) << 16 | (self.ram[r + 0x84] as u32) << 8 | self.bajo[ch] as u32;
            let vuelta = (self.ram[r + 5] as u32) << 16 | (self.ram[r + 4] as u32) << 8;
            let fin = self.ram[r + 6].wrapping_add(1) as u32;
            let mut parado = false;
            if dir >> 16 == fin {
                if self.ram[r + 0x86] & 2 != 0 {
                    self.ram[r + 0x86] |= 1;
                    parado = true;
                } else {
                    dir = vuelta;
                }
            }
            if !parado {
                let v = self.rom.get(banco | (dir >> 8) as usize).copied().unwrap_or(0x80).wrapping_sub(0x80) as i8 as i32;
                izq += v * (self.ram[r + 2] & 0x7F) as i32;
                der += v * (self.ram[r + 3] & 0x7F) as i32;
                dir = (dir + self.ram[r + 7] as u32) & 0xFF_FFFF;
            }
            self.ram[r + 0x84] = (dir >> 8) as u8;
            self.ram[r + 0x85] = (dir >> 16) as u8;
            self.bajo[ch] = if self.ram[r + 0x86] & 1 != 0 { 0 } else { dir as u8 };
        }
        (izq, der)
    }

    /// La muestra siguiente a la frecuencia de salida, de -1 a 1 por lado.
    /// Entre muestra y muestra del chip se pasa en linea recta.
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
            // La escala de libvgm: el chip sobre 16 bits, por una vez y
            // media.
            let escala = n as f64 * 32768.0 / 1.5;
            self.ultima = (izq as f64 / escala, der as f64 / escala);
        }
        self.ultima
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Una ROM con una onda cuadrada de 64 muestras por ciclo en la pagina
    /// 0x01: a 31250 Hz y avanzando de uno en uno (delta 0x100 no existe: el
    /// avance es de 8 bits sobre 8 de fraccion, asi que 0x80 es media
    /// muestra por paso) son 31250 / 64 / 2 = 244 Hz.
    fn con_onda() -> SegaPcm {
        let mut p = SegaPcm::nuevo(4_000_000, 0);
        let mut rom = vec![0x80u8; 0x1000];
        for (i, b) in rom.iter_mut().enumerate().skip(0x100).take(0x200) {
            *b = if (i / 32) % 2 == 0 { 0xC0 } else { 0x40 };
        }
        p.cargar_rom(0x80000, 0, &rom);
        p
    }

    fn tocar(p: &mut SegaPcm, pares: usize) -> Vec<i16> {
        let mut s = Vec::new();
        for _ in 0..pares {
            let (l, r) = p.muestra();
            s.push(crate::a_i16(l));
            s.push(crate::a_i16(r));
        }
        s
    }

    #[test]
    fn un_canal_lee_su_muestra_a_su_velocidad_y_da_la_vuelta() {
        let mut p = con_onda();
        // Recien encendido, todo parado.
        assert!(tocar(&mut p, 1000).iter().all(|v| *v == 0));
        // Canal 0: de la pagina 1 a la 2 (acaba al llegar a la 3), vuelve a
        // la 1, a media muestra por paso, solo por la izquierda.
        for (r, v) in [(0x02u16, 0x7F), (0x03, 0x00), (0x04, 0x00), (0x05, 0x01), (0x06, 0x02), (0x07, 0x80), (0x84, 0x00), (0x85, 0x01), (0x86, 0x00)] {
            p.escribir(r, v);
        }
        let s = tocar(&mut p, 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s, 0);
        assert!((hz - 244.1).abs() < 2.0, "{hz} Hz");
        assert!(s.chunks_exact(2).all(|p| p[1] == 0));
        // 64 x 127 x 1,5 sobre 32768.
        let pico = s.iter().map(|v| v.abs()).max().unwrap();
        assert!((11000..=12400).contains(&pico), "pico {pico}");
        // Sin vuelta, al llegar al final se para solo.
        p.escribir(0x84, 0x00);
        p.escribir(0x85, 0x01);
        p.escribir(0x86, 0x02);
        let s = tocar(&mut p, 44100);
        assert!(s[..2000].iter().any(|v| *v != 0) && s[8000..].iter().all(|v| *v == 0));
    }
}
