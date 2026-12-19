//! El YM2612 de Yamaha (OPN2): el chip de sonido FM de la Mega Drive. Seis
//! canales de cuatro operadores, cada operador un seno cuya fase puede
//! moverla la salida de otro: de ahi salen sus timbres.
//!
//! Sigue lo que se sabe del chip por dentro (los articulos de Nemesis y la
//! documentacion de Sega):
//!
//!   * la fase de cada operador avanza segun la frecuencia del canal (un
//!     numero de 11 bits y una octava), su multiplicador y su desafinado;
//!   * la envolvente (ataque, dos caidas, nivel de sostenido y relajacion)
//!     va en atenuacion de 10 bits, con sus velocidades escaladas por la
//!     altura de la nota y sus tablas de incrementos;
//!   * la salida de un operador se calcula como en el chip: con una tabla
//!     de logaritmos del seno y otra de potencias de dos, sin multiplicar;
//!   * los ocho algoritmos (como se enchufan los cuatro operadores entre
//!     si), la realimentacion del primero, el reparto a izquierda y
//!     derecha, el tremolo del LFO, el modo especial del canal 3 (una
//!     frecuencia por operador) y el canal 6 hecho conversor de muestras.
//!
//! El chip saca una muestra cada 144 ciclos de su reloj (53267 Hz en una
//! Mega Drive). No estan el vibrato del LFO, las envolventes SSG-EG ni los
//! temporizadores (que una musica ya volcada no necesita).

use crate::HZ;

/// El desafinado: cuanto se suma a la fase segun la altura de la nota.
const DESAFINADO: [[u8; 32]; 4] = [
    [0; 32],
    [0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8, 8, 8],
    [1, 1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8, 9, 10, 11, 12, 13, 14, 16, 16, 16, 16],
    [2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 20, 22, 22, 22, 22],
];
/// Los incrementos de la envolvente dentro de un ciclo de ocho pasos, para
/// las cuatro velocidades de cada grupo.
const INCREMENTOS: [[u8; 8]; 4] = [[0, 1, 0, 1, 0, 1, 0, 1], [0, 1, 0, 1, 1, 1, 0, 1], [0, 1, 1, 1, 0, 1, 1, 1], [0, 1, 1, 1, 1, 1, 1, 1]];
/// Cada cuantas muestras da un paso el LFO, segun su frecuencia.
const PASOS_LFO: [u32; 8] = [108, 77, 71, 67, 62, 44, 8, 5];

#[derive(Clone, Copy, PartialEq, Default)]
enum Etapa {
    Ataque,
    Caida,
    Sostenido,
    #[default]
    Relajacion,
}

#[derive(Clone, Copy, Default)]
struct Operador {
    // Los registros.
    desafinado: u8,
    multiplicador: u8,
    nivel_total: u8,
    escala: u8,
    ataque: u8,
    caida: u8,
    sostenido: u8,
    nivel_sostenido: u8,
    relajacion: u8,
    tremolo: bool,
    // El estado.
    fase: u32,
    etapa: Etapa,
    /// La atenuacion de la envolvente, de 0 (a tope) a 1023 (callado).
    atenuacion: u32,
    pulsada: bool,
}

#[derive(Clone, Copy, Default)]
struct Canal {
    op: [Operador; 4],
    frecuencia: u32,
    octava: u32,
    algoritmo: u8,
    realimentacion: u8,
    izquierda: bool,
    derecha: bool,
    sensibilidad_tremolo: u8,
    /// Las dos ultimas salidas del primer operador, para su realimentacion.
    previas: [i32; 2],
}

#[derive(Clone)]
pub struct Ym2612 {
    canales: [Canal; 6],
    /// La parte alta de la frecuencia espera a que se escriba la baja.
    alta_pendiente: [u8; 6],
    /// El modo especial del canal 3: una frecuencia por operador.
    especial: bool,
    frec_especial: [(u32, u32); 3],
    alta_especial: [u8; 3],
    dac: u8,
    dac_puesto: bool,
    lfo_activo: bool,
    lfo_frecuencia: u8,
    lfo_cuenta: u32,
    lfo_pos: u8,
    /// El contador de la envolvente: da un paso cada tres muestras.
    eg_cuenta: u32,
    eg_divisor: u8,
    log_seno: [u16; 256],
    potencias: [u16; 256],
    por_muestra: f64,
    fase: f64,
    ultima: (f64, f64),
}

impl Ym2612 {
    /// `reloj` es el del chip: 7670453 Hz en una Mega Drive NTSC.
    pub fn nuevo(reloj: u32) -> Ym2612 {
        let mut log_seno = [0u16; 256];
        let mut potencias = [0u16; 256];
        for i in 0..256 {
            // El logaritmo en base dos del seno de un cuarto de onda, con 8
            // bits de fraccion; y dos elevado a menos esa fraccion, en 11.
            let seno = ((2 * i + 1) as f64 * std::f64::consts::PI / 1024.0).sin();
            log_seno[i] = (-seno.log2() * 256.0).round() as u16;
            potencias[i] = (2f64.powf(-((i + 1) as f64) / 256.0) * 2048.0).round() as u16;
        }
        let mut canales = [Canal::default(); 6];
        for c in canales.iter_mut() {
            c.izquierda = true;
            c.derecha = true;
            for o in c.op.iter_mut() {
                o.atenuacion = 1023;
            }
        }
        Ym2612 {
            canales,
            alta_pendiente: [0; 6],
            especial: false,
            frec_especial: [(0, 0); 3],
            alta_especial: [0; 3],
            dac: 0x80,
            dac_puesto: false,
            lfo_activo: false,
            lfo_frecuencia: 0,
            lfo_cuenta: 0,
            lfo_pos: 0,
            eg_cuenta: 1,
            eg_divisor: 0,
            log_seno,
            potencias,
            por_muestra: reloj as f64 / 144.0 / HZ as f64,
            fase: 0.0,
            ultima: (0.0, 0.0),
        }
    }

    /// Escribe un registro. `parte` es 0 (canales 1 a 3 y lo general) o 1
    /// (canales 4 a 6).
    pub fn escribir(&mut self, parte: u8, reg: u8, v: u8) {
        if reg < 0x30 {
            if parte != 0 {
                return;
            }
            match reg {
                0x22 => {
                    self.lfo_activo = v & 8 != 0;
                    self.lfo_frecuencia = v & 7;
                    if !self.lfo_activo {
                        self.lfo_pos = 0;
                    }
                }
                0x27 => self.especial = v & 0xC0 != 0,
                0x28 => {
                    let c = match v & 7 {
                        n @ 0..=2 => n as usize,
                        n @ 4..=6 => n as usize - 1,
                        _ => return,
                    };
                    // Los bits 4 a 7 son los operadores 1 a 4; aqui se
                    // guardan en el orden de los registros (1, 3, 2, 4).
                    for (bit, hueco) in [(0x10, 0), (0x20, 2), (0x40, 1), (0x80, 3)] {
                        let o = &mut self.canales[c].op[hueco];
                        let pulsar = v & bit != 0;
                        if pulsar && !o.pulsada {
                            o.fase = 0;
                            o.etapa = Etapa::Ataque;
                        } else if !pulsar && o.pulsada {
                            o.etapa = Etapa::Relajacion;
                        }
                        o.pulsada = pulsar;
                    }
                }
                0x2A => self.dac = v,
                0x2B => self.dac_puesto = v & 0x80 != 0,
                _ => {}
            }
            return;
        }
        let n = (reg & 3) as usize;
        if n == 3 {
            return;
        }
        let c = n + parte as usize * 3;
        if reg < 0xA0 {
            let o = &mut self.canales[c].op[((reg >> 2) & 3) as usize];
            match reg & 0xF0 {
                0x30 => {
                    o.desafinado = (v >> 4) & 7;
                    o.multiplicador = v & 15;
                }
                0x40 => o.nivel_total = v & 0x7F,
                0x50 => {
                    o.escala = v >> 6;
                    o.ataque = v & 31;
                }
                0x60 => {
                    o.tremolo = v & 0x80 != 0;
                    o.caida = v & 31;
                }
                0x70 => o.sostenido = v & 31,
                0x80 => {
                    o.nivel_sostenido = v >> 4;
                    o.relajacion = v & 15;
                }
                _ => {}
            }
            return;
        }
        match reg & 0xFC {
            0xA0 => {
                let alta = self.alta_pendiente[c];
                self.canales[c].frecuencia = ((alta as u32 & 7) << 8) | v as u32;
                self.canales[c].octava = (alta as u32 >> 3) & 7;
            }
            0xA4 => self.alta_pendiente[c] = v,
            0xA8 if parte == 0 => {
                let alta = self.alta_especial[n];
                self.frec_especial[n] = (((alta as u32 & 7) << 8) | v as u32, (alta as u32 >> 3) & 7);
            }
            0xAC if parte == 0 => self.alta_especial[n] = v,
            0xB0 => {
                self.canales[c].algoritmo = v & 7;
                self.canales[c].realimentacion = (v >> 3) & 7;
            }
            0xB4 => {
                self.canales[c].izquierda = v & 0x80 != 0;
                self.canales[c].derecha = v & 0x40 != 0;
                self.canales[c].sensibilidad_tremolo = (v >> 4) & 3;
            }
            _ => {}
        }
    }

    /// La altura de la nota en 5 bits, para el desafinado y para escalar la
    /// envolvente: la octava y dos bits sacados de la frecuencia.
    fn codigo(frecuencia: u32, octava: u32) -> u32 {
        let f11 = frecuencia >> 10 & 1;
        let (f10, f9, f8) = (frecuencia >> 9 & 1, frecuencia >> 8 & 1, frecuencia >> 7 & 1);
        let bajo = (f11 & (f10 | f9 | f8)) | ((1 - f11) & f10 & f9 & f8);
        octava << 2 | f11 << 1 | bajo
    }

    /// Un paso de la envolvente de un operador.
    fn paso_envolvente(o: &mut Operador, codigo: u32, cuenta: u32) {
        let r = match o.etapa {
            Etapa::Ataque => o.ataque as u32,
            Etapa::Caida => o.caida as u32,
            Etapa::Sostenido => o.sostenido as u32,
            Etapa::Relajacion => o.relajacion as u32 * 2 + 1,
        };
        let velocidad = if r == 0 { 0 } else { (r * 2 + (codigo >> (3 - o.escala as u32))).min(63) };
        // Un ataque a toda velocidad es instantaneo.
        if o.etapa == Etapa::Ataque && velocidad >= 62 {
            o.atenuacion = 0;
        }
        if o.etapa == Etapa::Ataque && o.atenuacion == 0 {
            o.etapa = Etapa::Caida;
            return;
        }
        if velocidad < 4 {
            return;
        }
        // Las lentas solo se mueven cada tantos pasos del contador.
        let espera = 11u32.saturating_sub(velocidad / 4);
        if cuenta & ((1 << espera) - 1) != 0 {
            return;
        }
        let base = INCREMENTOS[(velocidad & 3) as usize][((cuenta >> espera) & 7) as usize] as u32;
        // Las rapidas dan pasos mas grandes: el patron mas uno, doblado en
        // cada grupo de cuatro velocidades, hasta ocho en las ultimas.
        let inc = match velocidad {
            0..=47 => base,
            48..=59 => (base + 1) << ((velocidad - 48) / 4),
            _ => 8,
        };
        match o.etapa {
            Etapa::Ataque => {
                // Exponencial: cuanto mas arriba, mas despacio.
                // (el chip suma el complemento de la atenuacion por el
                // incremento, entre 16).
                o.atenuacion = o.atenuacion.saturating_sub(((o.atenuacion + 1) * inc + 15) >> 4);
                if o.atenuacion == 0 {
                    o.atenuacion = 0;
                    o.etapa = Etapa::Caida;
                }
            }
            Etapa::Caida => {
                let meta = if o.nivel_sostenido == 15 { 31 << 5 } else { (o.nivel_sostenido as u32) << 5 };
                o.atenuacion = (o.atenuacion + inc).min(1023);
                if o.atenuacion >= meta {
                    o.etapa = Etapa::Sostenido;
                }
            }
            Etapa::Sostenido | Etapa::Relajacion => o.atenuacion = (o.atenuacion + inc).min(1023),
        }
    }

    /// La salida de un operador: su fase (de 10 bits) movida por `mod_`, y
    /// su atenuacion total (de 10 bits). De -8188 a 8188.
    #[inline]
    fn seno(&self, fase: u32, mod_: i32, atenuacion: u32) -> i32 {
        let p = (fase >> 10).wrapping_add(mod_ as u32) & 0x3FF;
        let indice = if p & 0x100 != 0 { !p & 0xFF } else { p & 0xFF };
        let logaritmo = self.log_seno[indice as usize] as u32 + (atenuacion << 2);
        if logaritmo >= 0x1A00 {
            return 0;
        }
        let v = ((self.potencias[(logaritmo & 0xFF) as usize] as i32) << 2) >> (logaritmo >> 8);
        if p & 0x200 != 0 {
            -v
        } else {
            v
        }
    }

    /// Una muestra del chip, a su ritmo (reloj / 144).
    pub(crate) fn muestra_propia(&mut self) -> (i32, i32) {
        // El LFO: un triangulo de 128 pasos.
        if self.lfo_activo {
            self.lfo_cuenta += 1;
            if self.lfo_cuenta >= PASOS_LFO[self.lfo_frecuencia as usize] {
                self.lfo_cuenta = 0;
                self.lfo_pos = (self.lfo_pos + 1) & 127;
            }
        }
        let tremolo = if self.lfo_pos < 64 { self.lfo_pos as u32 * 2 } else { (127 - self.lfo_pos as u32) * 2 };
        // La envolvente da un paso cada tres muestras.
        self.eg_divisor += 1;
        let paso_eg = self.eg_divisor >= 3;
        if paso_eg {
            self.eg_divisor = 0;
            self.eg_cuenta = if self.eg_cuenta >= 4095 { 1 } else { self.eg_cuenta + 1 };
        }
        let (mut izq, mut der) = (0i32, 0i32);
        for c in 0..6 {
            let especial = c == 2 && self.especial;
            let (frecuencia, octava) = (self.canales[c].frecuencia, self.canales[c].octava);
            let mut atenuaciones = [0u32; 4];
            for h in 0..4 {
                // En el modo especial del canal 3, los operadores 1, 2 y 3
                // (huecos 0, 2 y 1) llevan cada uno su frecuencia.
                let (f, oct) = match (especial, h) {
                    (true, 0) => self.frec_especial[1],
                    (true, 1) => self.frec_especial[0],
                    (true, 2) => self.frec_especial[2],
                    _ => (frecuencia, octava),
                };
                let codigo = Self::codigo(f, oct);
                let quita_tremolo = [8, 3, 1, 0][self.canales[c].sensibilidad_tremolo as usize];
                let o = &mut self.canales[c].op[h];
                // La fase.
                let mut base = (f << oct) >> 1;
                let d = DESAFINADO[(o.desafinado & 3) as usize][codigo as usize] as u32;
                base = if o.desafinado & 4 != 0 { base.wrapping_sub(d) } else { base + d } & 0x1FFFF;
                let inc = if o.multiplicador == 0 { base >> 1 } else { base * o.multiplicador as u32 };
                o.fase = (o.fase + inc) & 0xFFFFF;
                if paso_eg {
                    Self::paso_envolvente(o, codigo, self.eg_cuenta);
                }
                let mut a = o.atenuacion + ((o.nivel_total as u32) << 3);
                if o.tremolo {
                    a += tremolo >> quita_tremolo;
                }
                atenuaciones[h] = a.min(1023);
            }
            let canal = self.canales[c];
            // Los cuatro operadores, por su numero (1, 2, 3 y 4).
            let (f1, f2, f3, f4) = (canal.op[0].fase, canal.op[2].fase, canal.op[1].fase, canal.op[3].fase);
            let (a1, a2, a3, a4) = (atenuaciones[0], atenuaciones[2], atenuaciones[1], atenuaciones[3]);
            let realimenta = if canal.realimentacion == 0 { 0 } else { (canal.previas[0] + canal.previas[1]) >> (10 - canal.realimentacion) };
            let o1 = self.seno(f1, realimenta, a1);
            // La salida de un operador mueve la fase del siguiente a razon
            // de la mitad de su valor.
            let m = |v: i32| v >> 1;
            let salida = match canal.algoritmo {
                0 => {
                    let o2 = self.seno(f2, m(o1), a2);
                    let o3 = self.seno(f3, m(o2), a3);
                    self.seno(f4, m(o3), a4)
                }
                1 => {
                    let o2 = self.seno(f2, 0, a2);
                    let o3 = self.seno(f3, m(o1 + o2), a3);
                    self.seno(f4, m(o3), a4)
                }
                2 => {
                    let o2 = self.seno(f2, 0, a2);
                    let o3 = self.seno(f3, m(o2), a3);
                    self.seno(f4, m(o1 + o3), a4)
                }
                3 => {
                    let o2 = self.seno(f2, m(o1), a2);
                    let o3 = self.seno(f3, 0, a3);
                    self.seno(f4, m(o2 + o3), a4)
                }
                4 => {
                    let o2 = self.seno(f2, m(o1), a2);
                    let o3 = self.seno(f3, 0, a3);
                    o2 + self.seno(f4, m(o3), a4)
                }
                5 => self.seno(f2, m(o1), a2) + self.seno(f3, m(o1), a3) + self.seno(f4, m(o1), a4),
                6 => self.seno(f2, m(o1), a2) + self.seno(f3, 0, a3) + self.seno(f4, 0, a4),
                _ => o1 + self.seno(f2, 0, a2) + self.seno(f3, 0, a3) + self.seno(f4, 0, a4),
            };
            self.canales[c].previas = [o1, canal.previas[0]];
            // El canal 6, si se ha hecho conversor, saca la muestra puesta.
            let salida = if c == 5 && self.dac_puesto { (self.dac as i32 - 0x80) << 6 } else { salida.clamp(-8191, 8191) };
            if canal.izquierda {
                izq += salida;
            }
            if canal.derecha {
                der += salida;
            }
        }
        (izq, der)
    }

    /// La muestra siguiente a la frecuencia de salida, de -1 a 1 por lado.
    pub fn muestra(&mut self) -> (f64, f64) {
        self.fase += self.por_muestra;
        let (mut izq, mut der, mut n) = (0i32, 0i32, 0);
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            let (l, r) = self.muestra_propia();
            izq += l;
            der += r;
            n += 1;
        }
        if n > 0 {
            // Seis canales de 14 bits; se deja holgura para que tres o
            // cuatro a tope no recorten.
            let escala = n as f64 * 8192.0 * 3.0;
            self.ultima = (izq as f64 / escala, der as f64 / escala);
        }
        self.ultima
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const RELOJ: u32 = 7_670_453;

    /// Pone en el canal 1 un seno puro: algoritmo 7 con solo el operador 4
    /// sonando, a 440 Hz (octava 4, numero 1083: 53267 x 1083 x 8 / 2^20).
    fn seno_puro(y: &mut Ym2612) {
        y.escribir(0, 0xB0, 0x07);
        y.escribir(0, 0xB4, 0xC0);
        for hueco in [0x0, 0x4, 0x8] {
            y.escribir(0, 0x40 + hueco, 0x7F);
        }
        y.escribir(0, 0x3C, 0x01);
        y.escribir(0, 0x4C, 0x00);
        y.escribir(0, 0x5C, 0x1F);
        y.escribir(0, 0x6C, 0x00);
        y.escribir(0, 0x7C, 0x00);
        y.escribir(0, 0x8C, 0x0F);
        y.escribir(0, 0xA4, (4 << 3) | (1083 >> 8) as u8);
        y.escribir(0, 0xA0, (1083 & 0xFF) as u8);
    }

    fn medir(y: &mut Ym2612, muestras: usize) -> (f64, f64, f64) {
        let v: Vec<(f64, f64)> = (0..muestras).map(|_| y.muestra()).collect();
        let cruces = v.windows(2).filter(|w| w[0].0 < 0.0 && w[1].0 >= 0.0).count();
        let tope = |f: fn(&(f64, f64)) -> f64| v.iter().map(f).fold(0.0, |a: f64, b| a.max(b.abs()));
        (cruces as f64 * HZ as f64 / muestras as f64, tope(|p| p.0), tope(|p| p.1))
    }

    #[test]
    fn un_seno_con_su_envolvente_y_su_lado() {
        let mut y = Ym2612::nuevo(RELOJ);
        seno_puro(&mut y);
        // Sin pulsar la nota no suena nada.
        assert_eq!(medir(&mut y, 2000).1, 0.0);
        y.escribir(0, 0x28, 0xF0);
        let (hz, izq, der) = medir(&mut y, 44100);
        assert!((hz - 440.1).abs() < 2.0, "{hz} Hz");
        // Un operador a tope: un tercio de la escala.
        assert!((izq - 0.333).abs() < 0.02 && (der - izq).abs() < 1e-9, "{izq} {der}");
        // Solo a la derecha.
        y.escribir(0, 0xB4, 0x40);
        let (_, izq, der) = medir(&mut y, 4410);
        assert!(izq == 0.0 && der > 0.3);
        y.escribir(0, 0xB4, 0xC0);
        // El nivel total baja 0,75 dB por paso: con 8, 6 dB (la mitad).
        y.escribir(0, 0x4C, 8);
        let (_, mitad, _) = medir(&mut y, 4410);
        assert!((mitad - 0.1667).abs() < 0.012, "{mitad}");
        y.escribir(0, 0x4C, 0);
        // Al soltar con la relajacion mas rapida, se calla enseguida.
        y.escribir(0, 0x28, 0x00);
        medir(&mut y, 2205);
        assert!(medir(&mut y, 2205).1 < 0.001);
        // Con un ataque lento (10) va subiendo poco a poco.
        y.escribir(0, 0x5C, 10);
        y.escribir(0, 0x28, 0xF0);
        let pronto = medir(&mut y, 441).1;
        let luego = medir(&mut y, 44100).1;
        assert!(pronto < 0.15 && luego > 0.3, "{pronto} {luego}");
        // Y la caida hasta el nivel de sostenido: con D1R a tope y SL = 4
        // (12 dB), se queda en la cuarta parte.
        y.escribir(0, 0x5C, 0x1F);
        y.escribir(0, 0x6C, 0x1F);
        y.escribir(0, 0x8C, 0x4F);
        y.escribir(0, 0x28, 0x00);
        medir(&mut y, 4410);
        y.escribir(0, 0x28, 0xF0);
        medir(&mut y, 8820);
        let sostenido = medir(&mut y, 4410).1;
        assert!((sostenido - 0.0833).abs() < 0.012, "{sostenido}");
    }

    #[test]
    fn modulacion_multiplicador_y_muestras() {
        // Algoritmo 4 (1 mueve a 2, 3 mueve a 4): con el operador 3 sonando
        // fuerte, la salida del 4 deja de ser un seno y cruza mas veces por
        // cero que la nota sola.
        let mut y = Ym2612::nuevo(RELOJ);
        seno_puro(&mut y);
        y.escribir(0, 0xB0, 0x04);
        y.escribir(0, 0x34, 0x03); // el operador 3 (hueco 1), al triple
        y.escribir(0, 0x44, 0x10);
        y.escribir(0, 0x54, 0x1F);
        y.escribir(0, 0x84, 0x0F);
        y.escribir(0, 0x28, 0xF0);
        let (hz, tope, _) = medir(&mut y, 44100);
        assert!(hz > 600.0 && tope > 0.25, "{hz} Hz, {tope}");
        // El multiplicador: con 2, el doble de frecuencia.
        let mut y = Ym2612::nuevo(RELOJ);
        seno_puro(&mut y);
        y.escribir(0, 0x3C, 0x02);
        y.escribir(0, 0x28, 0xF0);
        let (hz, _, _) = medir(&mut y, 44100);
        assert!((hz - 880.2).abs() < 4.0, "{hz} Hz");
        // El canal 6 como conversor: saca la muestra que se le ponga.
        let mut y = Ym2612::nuevo(RELOJ);
        y.escribir(0, 0x2B, 0x80);
        y.escribir(0, 0x2A, 0xFF);
        let (_, tope, _) = medir(&mut y, 100);
        assert!((tope - 127.0 * 64.0 / (8192.0 * 3.0)).abs() < 0.001, "{tope}");
        // Los canales 4 a 6 van por la otra parte de los registros.
        let mut y = Ym2612::nuevo(RELOJ);
        for (r, v) in [(0xB0, 0x07), (0xB4, 0xC0), (0x3C, 0x01), (0x4C, 0x00), (0x5C, 0x1F), (0x8C, 0x0F), (0xA4, (4 << 3) | 4), (0xA0, 0x3B)] {
            y.escribir(1, r, v);
        }
        for hueco in [0x0, 0x4, 0x8] {
            y.escribir(1, 0x40 + hueco, 0x7F);
        }
        y.escribir(0, 0x28, 0xF4);
        let (hz, tope, _) = medir(&mut y, 44100);
        assert!((hz - 440.1).abs() < 2.0 && tope > 0.3, "{hz} Hz, {tope}");
    }
}
