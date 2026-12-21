//! El uPD7759 de NEC: el chip que suelta las voces y los golpes de medio
//! arcade de los ochenta (Sega System 16, placas de Irem y de Jaleco...).
//! Lee de su propia ROM, que trae una lista de muestras, y las toca en un
//! ADPCM de cuatro bits con quince escalones.
//!
//! Hecho siguiendo el de MAME tal y como lo lleva libvgm (`upd7759.c`), en
//! el modo en el que el chip se lee su ROM el solo, que es como lo usan los
//! VGM. La ROM empieza asi:
//!
//!   byte 0        el numero de la ultima muestra
//!   bytes 1-4     una marca (5A A5 69 55) que el chip no llega a mirar
//!   byte 5 en adelante   dos bytes por muestra, el alto primero: donde
//!                        va el byte de relleno anterior a la primera orden
//!
//! y cada muestra es una tira de ordenes:
//!
//!   00000000           se acabo
//!   00dddddd           callar 1024 * (d + 1) ciclos
//!   01ffffff           256 medias cifras a la velocidad ffffff + 1
//!   10ffffff nnnnnnnn  n + 1 medias cifras
//!   11---rrr           reproducir r + 1 veces el siguiente bloque
//!
//! El chip va a reloj entre cuatro, y cada media cifra dura (velocidad + 1)
//! de esas muestras.

use crate::HZ;

/// Lo que suma cada media cifra en cada uno de los quince escalones.
const PASOS: [[i16; 16]; 16] = [
    [0, 0, 1, 2, 3, 5, 7, 10, 0, 0, -1, -2, -3, -5, -7, -10],
    [0, 1, 2, 3, 4, 6, 8, 13, 0, -1, -2, -3, -4, -6, -8, -13],
    [0, 1, 2, 4, 5, 7, 10, 15, 0, -1, -2, -4, -5, -7, -10, -15],
    [0, 1, 3, 4, 6, 9, 13, 19, 0, -1, -3, -4, -6, -9, -13, -19],
    [0, 2, 3, 5, 8, 11, 15, 23, 0, -2, -3, -5, -8, -11, -15, -23],
    [0, 2, 4, 7, 10, 14, 19, 29, 0, -2, -4, -7, -10, -14, -19, -29],
    [0, 3, 5, 8, 12, 16, 22, 33, 0, -3, -5, -8, -12, -16, -22, -33],
    [1, 4, 7, 10, 15, 20, 29, 43, -1, -4, -7, -10, -15, -20, -29, -43],
    [1, 4, 8, 13, 18, 25, 35, 53, -1, -4, -8, -13, -18, -25, -35, -53],
    [1, 6, 10, 16, 22, 31, 43, 64, -1, -6, -10, -16, -22, -31, -43, -64],
    [2, 7, 12, 19, 27, 37, 51, 76, -2, -7, -12, -19, -27, -37, -51, -76],
    [2, 9, 16, 24, 34, 46, 64, 96, -2, -9, -16, -24, -34, -46, -64, -96],
    [3, 11, 19, 29, 41, 57, 79, 117, -3, -11, -19, -29, -41, -57, -79, -117],
    [4, 13, 24, 36, 50, 69, 96, 143, -4, -13, -24, -36, -50, -69, -96, -143],
    [4, 16, 29, 44, 62, 85, 118, 175, -4, -16, -29, -44, -62, -85, -118, -175],
    [6, 20, 36, 54, 76, 104, 144, 214, -6, -20, -36, -54, -76, -104, -144, -214],
];

/// A donde va el escalon segun la media cifra.
const ESCALONES: [i32; 16] = [-1, -1, 0, 0, 1, 2, 2, 3, -1, -1, 0, 0, 1, 2, 2, 3];

pub struct Upd7759 {
    rom: Vec<u8>,
    banco: usize,
    pedida: u8,
    arrancado: bool,
    sonando: bool,
    /// Por donde va leyendo las ordenes.
    donde: usize,
    /// Medias cifras que quedan del bloque, y si toca la de arriba.
    quedan: u32,
    arriba: bool,
    velocidad: u32,
    /// Cuentas de la vuelta: ciclos que faltan para la siguiente cifra.
    espera: u32,
    callado: u32,
    /// La vuelta de un bloque repetido: desde donde y cuantas quedan.
    vuelve_a: usize,
    vueltas: u32,
    escalon: usize,
    valor: i32,
    visto_algo: bool,
    por_muestra: f64,
    fase: f64,
    ultima: f64,
}

impl Upd7759 {
    pub fn nuevo(reloj: u32) -> Upd7759 {
        Upd7759 {
            rom: Vec::new(),
            banco: 0,
            pedida: 0,
            arrancado: false,
            sonando: false,
            donde: 0,
            quedan: 0,
            arriba: true,
            velocidad: 1,
            espera: 0,
            callado: 0,
            vuelve_a: 0,
            vueltas: 0,
            escalon: 0,
            valor: 0,
            visto_algo: false,
            por_muestra: (reloj.max(1) as f64 / 4.0) / HZ as f64,
            fase: 0.0,
            ultima: 0.0,
        }
    }

    pub fn cargar_rom(&mut self, largo_total: usize, desde: usize, datos: &[u8]) {
        if self.rom.len() != largo_total {
            self.rom = vec![0u8; largo_total.clamp(1, 16 << 20)];
        }
        if desde < self.rom.len() {
            let cabe = datos.len().min(self.rom.len() - desde);
            self.rom[desde..desde + cabe].copy_from_slice(&datos[..cabe]);
        }
    }

    fn byte(&self, dir: usize) -> u8 {
        if self.rom.is_empty() {
            0
        } else {
            self.rom[(self.banco + dir) % self.rom.len()]
        }
    }

    /// Los cuatro puertos del chip: 0 reiniciar, 1 arrancar, 2 que muestra,
    /// 3 el banco.
    pub fn escribir(&mut self, puerto: u8, v: u8) {
        match puerto & 3 {
            0 => {
                if v & 1 == 0 {
                    self.sonando = false;
                    self.valor = 0;
                    self.escalon = 0;
                }
            }
            1 => {
                let antes = self.arrancado;
                self.arrancado = v & 1 != 0;
                if self.arrancado && !antes {
                    self.empezar();
                }
            }
            2 => self.pedida = v,
            _ => self.banco = (v as usize) << 17,
        }
    }

    fn empezar(&mut self) {
        let ultima = self.byte(0);
        if self.rom.is_empty() || self.pedida > ultima {
            self.sonando = false;
            return;
        }
        let i = self.pedida as usize;
        let alto = self.byte(2 * i + 5) as usize;
        let bajo = self.byte(2 * i + 6) as usize;
        self.donde = ((alto << 9) | (bajo << 1)) + 1;
        self.sonando = true;
        self.quedan = 0;
        self.arriba = true;
        self.espera = 0;
        self.callado = 0;
        self.vueltas = 0;
        self.escalon = 0;
        self.valor = 0;
        self.visto_algo = false;
    }

    /// Lee la orden siguiente. Devuelve false cuando se acabo la muestra.
    fn siguiente_orden(&mut self) -> bool {
        let cabecera = self.byte(self.donde);
        self.donde += 1;
        match cabecera >> 6 {
            0 => {
                if cabecera == 0 {
                    // El final, pero solo si ya habia venido algo: una tira
                    // de ceros por delante no cuenta.
                    if self.visto_algo {
                        return false;
                    }
                    self.callado = 256;
                    return true;
                }
                self.visto_algo = true;
                // Callar: 1024 ciclos por escalon, y el chip va a reloj/4.
                self.callado = 256 * (cabecera as u32 & 0x3F) + 256;
                self.valor = 0;
                self.escalon = 0;
                true
            }
            1 => {
                self.visto_algo = true;
                self.velocidad = (cabecera as u32 & 0x3F) + 1;
                self.quedan = 256;
                self.arriba = true;
                true
            }
            2 => {
                self.visto_algo = true;
                self.velocidad = (cabecera as u32 & 0x3F) + 1;
                self.quedan = self.byte(self.donde) as u32 + 1;
                self.donde += 1;
                self.arriba = true;
                true
            }
            _ => {
                self.visto_algo = true;
                self.vueltas = (cabecera as u32 & 7) + 1;
                self.vuelve_a = self.donde;
                true
            }
        }
    }

    fn media_cifra(&mut self) {
        let b = self.byte(self.donde);
        let cifra = if self.arriba { b >> 4 } else { b & 0xF } as usize;
        self.valor += PASOS[self.escalon][cifra] as i32;
        self.valor = self.valor.clamp(-32768, 32767);
        self.escalon = (self.escalon as i32 + ESCALONES[cifra]).clamp(0, 15) as usize;
        if self.arriba && self.quedan > 1 {
            self.arriba = false;
        } else {
            self.arriba = true;
            self.donde += 1;
        }
        self.quedan -= 1;
    }

    fn muestra_propia(&mut self) -> i32 {
        if !self.sonando {
            return 0;
        }
        if self.callado > 0 {
            self.callado -= 1;
            return 0;
        }
        if self.espera > 0 {
            self.espera -= 1;
            return self.valor << 7;
        }
        // Cada orden de repetición debe ir seguida de un bloque real.
        let mut repeticion = false;
        while self.quedan == 0 {
            if self.vueltas > 0 {
                // Se vuelve al principio del bloque repetido.
                self.vueltas -= 1;
                self.donde = self.vuelve_a;
                if repeticion {
                    self.sonando = false;
                    return 0;
                }
                repeticion = true;
            }
            if !self.siguiente_orden() {
                self.sonando = false;
                return 0;
            }
            if self.callado > 0 {
                self.callado -= 1;
                return 0;
            }
        }
        self.media_cifra();
        self.espera = self.velocidad - 1;
        self.valor << 7
    }

    /// La muestra siguiente a la frecuencia de salida: el chip es mono.
    pub fn muestra(&mut self) -> (f64, f64) {
        self.fase += self.por_muestra;
        let (mut suma, mut n) = (0i64, 0);
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            suma += self.muestra_propia() as i64;
            n += 1;
        }
        if n > 0 {
            let v = (suma as f64 / (n as f64 * 32768.0)).clamp(-1.0, 1.0);
            self.ultima = v;
        }
        (self.ultima, self.ultima)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// El reloj de siempre de este chip.
    const RELOJ: u32 = 640_000;

    /// Una ROM con una sola muestra: un bloque de medias cifras que suben y
    /// bajan, para que salga una onda.
    fn rom_con_una(velocidad: u8, cifras: &[u8]) -> Vec<u8> {
        let mut rom = vec![0u8; 0x2000];
        rom[0] = 0; // la ultima muestra es la 0
        rom[1..5].copy_from_slice(&[0x5A, 0xA5, 0x69, 0x55]);
        // La muestra 0 lleva un byte de relleno en 0x200: (alto << 9) | (bajo << 1).
        rom[5] = 1;
        rom[6] = 0;
        // Las cifras van en bloques de 256, que es lo que cabe en una orden.
        let mut p = 0x201;
        for trozo in cifras.chunks(256) {
            rom[p] = 0x80 | velocidad;
            rom[p + 1] = (trozo.len() - 1) as u8;
            p += 2;
            for par in trozo.chunks(2) {
                let alto = par[0] & 0xF;
                let bajo = par.get(1).copied().unwrap_or(0) & 0xF;
                rom[p] = (alto << 4) | bajo;
                p += 1;
            }
        }
        rom[p] = 0; // se acabo
        rom
    }

    fn tocar(u: &mut Upd7759, pares: usize) -> Vec<i16> {
        let mut s = Vec::new();
        for _ in 0..pares {
            let (l, r) = u.muestra();
            s.push(crate::a_i16(l));
            s.push(crate::a_i16(r));
        }
        s
    }

    #[test]
    fn una_muestra_de_la_rom_suena_al_ritmo_que_dice_su_bloque() {
        // Cifras 7 y 15: el escalon de arriba del todo y el de abajo del
        // todo, una detras de otra: onda cuadrada de dos medias cifras.
        // Hacen falta cifras para los 100 ms que se miden: a 10.000 por
        // segundo, mas de mil.
        let cifras: Vec<u8> = (0..2000).map(|i| if i % 2 == 0 { 7 } else { 15 }).collect();
        let mut u = Upd7759::nuevo(RELOJ);
        u.cargar_rom(0x2000, 0, &rom_con_una(15, &cifras));
        assert!(tocar(&mut u, 500).iter().all(|v| *v == 0), "sin arrancar tiene que callar");
        u.escribir(2, 0); // la muestra 0
        u.escribir(1, 1); // arrancar
        let s = tocar(&mut u, 4410);
        assert!(s.iter().any(|v| *v != 0), "no suena");
        // 640000 / 4 = 160000 muestras por segundo; con velocidad 15 + 1 = 16,
        // una media cifra cada 16: 10000 cifras por segundo, y dos por ciclo,
        // 5000 Hz.
        let hz = crate::pruebas_comunes::frecuencia(&s, 0);
        assert!((hz - 5000.0).abs() < 150.0, "{hz} Hz, se esperaban 5000");
        // Mono.
        assert!(s.chunks_exact(2).all(|p| p[0] == p[1]));
    }

    #[test]
    fn al_acabarse_el_bloque_se_calla() {
        let cifras: Vec<u8> = (0..40).map(|i| if i % 2 == 0 { 7 } else { 15 }).collect();
        let mut u = Upd7759::nuevo(RELOJ);
        u.cargar_rom(0x1000, 0, &rom_con_una(15, &cifras));
        u.escribir(2, 0);
        u.escribir(1, 1);
        let s = tocar(&mut u, 44100);
        assert!(s[..400].iter().any(|v| *v != 0));
        assert!(s[20000..].iter().all(|v| *v == 0), "tendria que haberse callado");
    }

    #[test]
    fn una_muestra_que_no_existe_no_suena() {
        let cifras: Vec<u8> = (0..40).map(|i| if i % 2 == 0 { 7 } else { 15 }).collect();
        let mut u = Upd7759::nuevo(RELOJ);
        u.cargar_rom(0x1000, 0, &rom_con_una(15, &cifras));
        u.escribir(2, 5); // la ROM solo trae la 0
        u.escribir(1, 1);
        assert!(tocar(&mut u, 4410).iter().all(|v| *v == 0));
    }

    #[test]
    fn repite_bloque_impar_sin_leer_el_relleno() {
        let mut rom = rom_con_una(0,&[7,15,7]);
        rom[0x200..0x207].copy_from_slice(&[0x3f,0xc1,0x80,2,0x7f,0x70,0]);
        let mut u = Upd7759::nuevo(RELOJ);
        u.cargar_rom(rom.len(),0,&rom);
        u.escribir(1,1);
        for _ in 0..6 {u.muestra_propia(); assert!(u.sonando);}
        u.muestra_propia();
        assert!(!u.sonando);
    }

    #[test]
    fn el_silencio_de_una_orden_calla_lo_que_dice() {
        let mut rom = vec![0u8; 0x1000];
        rom[0] = 0;
        rom[5] = 1;
        rom[6] = 0;
        // Un silencio de 1024 * 8 ciclos y detras unas cifras.
        rom[0x201] = 0x07;
        rom[0x202] = 0x80 | 15;
        rom[0x203] = 39;
        for i in 0..20 {
            rom[0x204 + i] = 0x7F;
        }
        rom[0x204 + 20] = 0;
        let mut u = Upd7759::nuevo(RELOJ);
        u.cargar_rom(0x1000, 0, &rom);
        u.escribir(2, 0);
        u.escribir(1, 1);
        let s = tocar(&mut u, 4410);
        // 1024 * 8 ciclos son 2048 muestras del chip, 564 de las nuestras.
        assert!(s[..1000].iter().all(|v| *v == 0), "el silencio no se respeta");
        assert!(s[1200..2400].iter().any(|v| *v != 0), "detras del silencio tendria que sonar");
    }
}
