//! El chip de sonido de la PlayStation (SPU): 24 voces que tocan muestras
//! comprimidas (ADPCM, las mismas tramas de 16 bytes de `mib.rs`) guardadas
//! en su propia memoria de 512 KB, cada una con su tono, su envolvente
//! (ataque, caida, sosten, suelta) y su volumen por lado; un ruido, la
//! modulacion del tono de una voz con la anterior y una reverberacion que
//! vive en el final de esa misma memoria. Saca 44100 muestras por segundo.
//!
//! Sigue la descripcion de Martin Korth (psx-spx) y esta comprobado contra
//! el nucleo de Highly Experimental (Neill Corlett, GPL-3), de donde sale
//! la tabla de interpolacion (`spu_gauss.rs`).
//!
//! Lo que no hace: la entrada del CD y la externa, los filtros con que la
//! consola pasa la reverberacion de 22050 a 44100 Hz (aqui va en linea
//! recta) y el silencio general de su registro de control (los PSF suenan
//! igual sin el, y asi lo hacen tambien los reproductores de referencia).

use crate::mib;
use crate::spu_gauss::GAUSS;

const RAM: usize = 0x8_0000;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Fase {
    Apagada,
    Ataque,
    Caida,
    Sosten,
    Suelta,
}

/// Un paso de envolvente: el nivel sube o baja, en linea recta o en curva,
/// a la velocidad que dicen `despl` y `paso`.
fn envolvente(nivel: &mut i32, espera: &mut u32, curva: bool, baja: bool, despl: u32, paso: i32) {
    let mut ciclos = 1u32 << despl.saturating_sub(11);
    let mut suma = (if baja { -8 + paso } else { 7 - paso }) << 11u32.saturating_sub(despl);
    if curva && !baja && *nivel > 0x6000 {
        ciclos *= 4;
    }
    if curva && baja {
        suma = (suma * *nivel) >> 15;
    }
    *espera += 1;
    if *espera >= ciclos {
        *espera = 0;
        *nivel = (*nivel + suma).clamp(0, 0x7FFF);
    }
}

/// Un volumen: fijo, o uno que va subiendo o bajando solo.
#[derive(Clone, Copy, Default)]
struct Volumen {
    reg: u16,
    nivel: i32,
    espera: u32,
}

impl Volumen {
    fn poner(&mut self, v: u16) {
        self.reg = v;
        if v & 0x8000 == 0 {
            self.nivel = ((v << 1) as i16) as i32;
        }
    }
    fn paso(&mut self) {
        if self.reg & 0x8000 != 0 {
            let mut n = self.nivel.clamp(0, 0x7FFF);
            envolvente(&mut n, &mut self.espera, self.reg & 0x4000 != 0, self.reg & 0x2000 != 0, ((self.reg >> 2) & 31) as u32, (self.reg & 3) as i32);
            self.nivel = n;
        }
    }
}

#[derive(Clone)]
struct Voz {
    vol: [Volumen; 2],
    tono: u16,
    empieza: u16,
    adsr: [u16; 2],
    /// Donde esta la trama que toca descomprimir y a donde se vuelve.
    dir: usize,
    repite: usize,
    /// La trama descomprimida y por donde va.
    trama: [i16; 28],
    pos: usize,
    previas: (i32, i32),
    /// Las cuatro ultimas muestras, de la mas vieja a la mas nueva.
    ultimas: [i32; 4],
    /// La posicion entre muestras, en 4096avos.
    cuenta: u32,
    fase: Fase,
    nivel: i32,
    espera: u32,
    /// Lo ultimo que saco (con su envolvente): modula a la voz siguiente.
    salida: i32,
    /// Recien pulsada: aun no ha sacado su primera muestra.
    nueva: bool,
}

impl Default for Voz {
    fn default() -> Self {
        Voz { vol: [Volumen::default(); 2], tono: 0, empieza: 0, adsr: [0; 2], dir: 0, repite: 0, trama: [0; 28], pos: 28, previas: (0, 0), ultimas: [0; 4], cuenta: 0, fase: Fase::Apagada, nivel: 0, espera: 0, salida: 0, nueva: false }
    }
}

pub struct Spu {
    pub ram: Vec<u8>,
    /// Los registros tal como se escribieron (0x1F801C00..0x1F801DFF, de dos
    /// en dos bytes).
    reg: [u16; 0x100],
    voces: Vec<Voz>,
    principal: [Volumen; 2],
    /// Las voces que han llegado al final de su muestra.
    fin: u32,
    /// Por donde va la carga de datos en la memoria.
    cursor: usize,
    ruido: (i32, u16),
    /// La reverberacion: donde empieza su zona, por donde va y la muestra
    /// que le toca (va a la mitad de velocidad).
    rev_base: usize,
    rev_actual: usize,
    rev_par: bool,
    rev_entra: (i32, i32),
    rev_sale: [(i32, i32); 2],
    /// Si ha pedido interrupcion (una voz ha pasado por la direccion
    /// marcada) y nadie la ha recogido aun.
    pub interrupcion: bool,
    irq_vista: bool,
}

impl Default for Spu {
    fn default() -> Self {
        Spu::nuevo()
    }
}

// Los registros, contados desde 0x1F801C00.
const R_VOL: usize = 0x180;
const R_VOL_REV: usize = 0x184;
const R_KON: usize = 0x188;
const R_KOFF: usize = 0x18C;
const R_FM: usize = 0x190;
const R_RUIDO: usize = 0x194;
const R_REV: usize = 0x198;
const R_FIN: usize = 0x19C;
const R_REV_BASE: usize = 0x1A2;
const R_IRQ: usize = 0x1A4;
const R_CURSOR: usize = 0x1A6;
const R_DATO: usize = 0x1A8;
const R_CONTROL: usize = 0x1AA;
const R_ESTADO: usize = 0x1AE;
const R_REVERB: usize = 0x1C0;

impl Spu {
    pub fn nuevo() -> Spu {
        Spu {
            ram: vec![0; RAM],
            reg: [0; 0x100],
            voces: vec![Voz::default(); 24],
            principal: [Volumen::default(); 2],
            fin: 0,
            cursor: 0,
            ruido: (0, 0),
            rev_base: 0,
            rev_actual: 0,
            rev_par: false,
            rev_entra: (0, 0),
            rev_sale: [(0, 0); 2],
            interrupcion: false,
            irq_vista: false,
        }
    }

    fn r(&self, n: usize) -> u16 {
        self.reg[n / 2]
    }
    fn r32(&self, n: usize) -> u32 {
        self.r(n) as u32 | ((self.r(n + 2) as u32) << 16)
    }

    /// Lee un registro (`dir` contado desde 0x1F801C00, par).
    pub fn leer(&mut self, dir: usize) -> u16 {
        let dir = dir & 0x1FE;
        if dir < 0x180 {
            let v = &self.voces[dir >> 4];
            return match dir & 0xE {
                0xC => v.nivel as u16,
                0xE => (v.repite >> 3) as u16,
                _ => self.r(dir),
            };
        }
        match dir {
            R_FIN => self.fin as u16,
            0x19E => (self.fin >> 16) as u16,
            R_CURSOR => (self.cursor >> 3) as u16,
            R_ESTADO => (self.r(R_CONTROL) & 0x3F) | if self.irq_vista { 0x40 } else { 0 },
            0x1B8 => self.principal[0].nivel as u16,
            0x1BA => self.principal[1].nivel as u16,
            _ => self.r(dir),
        }
    }

    pub fn escribir(&mut self, dir: usize, v: u16) {
        let dir = dir & 0x1FE;
        self.reg[dir / 2] = v;
        if dir < 0x180 {
            let voz = &mut self.voces[dir >> 4];
            match dir & 0xE {
                0x0 => voz.vol[0].poner(v),
                0x2 => voz.vol[1].poner(v),
                0x4 => voz.tono = v,
                0x6 => voz.empieza = v,
                0x8 => voz.adsr[0] = v,
                0xA => voz.adsr[1] = v,
                0xC => voz.nivel = (v & 0x7FFF) as i32,
                _ => voz.repite = (v as usize) << 3,
            }
            return;
        }
        match dir {
            R_VOL => self.principal[0].poner(v),
            0x182 => self.principal[1].poner(v),
            R_KON => self.pulsar(v as u32),
            0x18A => self.pulsar((v as u32) << 16),
            R_KOFF => self.soltar(v as u32),
            0x18E => self.soltar((v as u32) << 16),
            R_REV_BASE => {
                self.rev_base = (v as usize) << 3;
                self.rev_actual = self.rev_base;
            }
            R_CURSOR => self.cursor = (v as usize) << 3,
            R_DATO => self.cargar(&v.to_le_bytes()),
            R_CONTROL => {
                if v & 0x40 == 0 {
                    self.irq_vista = false;
                }
            }
            _ => {}
        }
    }

    fn pulsar(&mut self, voces: u32) {
        for n in 0..24 {
            if voces & (1 << n) != 0 {
                let v = &mut self.voces[n];
                v.dir = (v.empieza as usize) << 3;
                v.repite = v.dir;
                v.pos = 28;
                v.previas = (0, 0);
                v.ultimas = [0; 4];
                v.cuenta = 0;
                v.fase = Fase::Ataque;
                v.nivel = 0;
                v.espera = 0;
                v.nueva = true;
                self.fin &= !(1 << n);
            }
        }
    }

    fn soltar(&mut self, voces: u32) {
        for n in 0..24 {
            if voces & (1 << n) != 0 && self.voces[n].fase != Fase::Apagada {
                self.voces[n].fase = Fase::Suelta;
                self.voces[n].espera = 0;
            }
        }
    }

    /// Mete datos en la memoria del chip, donde diga el cursor (asi llegan
    /// las muestras de los instrumentos).
    pub fn cargar(&mut self, datos: &[u8]) {
        for b in datos {
            self.ram[self.cursor & (RAM - 1)] = *b;
            self.cursor = (self.cursor + 1) & (RAM - 1);
        }
    }

    /// Lo contrario: saca datos de la memoria del chip.
    pub fn descargar(&mut self, datos: &mut [u8]) {
        for b in datos {
            *b = self.ram[self.cursor & (RAM - 1)];
            self.cursor = (self.cursor + 1) & (RAM - 1);
        }
    }

    /// La siguiente muestra de la voz `n`, sin interpolar: descomprime otra
    /// trama cuando se acaba la que hay.
    fn avanzar(&mut self, n: usize) {
        let v = &mut self.voces[n];
        if v.pos >= 28 {
            let d = v.dir & (RAM - 16);
            let marcas = self.ram[d + 1];
            if marcas & 4 != 0 {
                v.repite = d;
            }
            mib::trama(&self.ram[d..d + 16], &mut v.previas, &mut v.trama);
            v.pos = 0;
            if self.reg[R_CONTROL / 2] & 0x40 != 0 && d == ((self.reg[R_IRQ / 2] as usize) << 3) & (RAM - 16) {
                self.interrupcion = true;
                self.irq_vista = true;
            }
            if marcas & 1 != 0 {
                // El final: se vuelve a donde diga, y si la muestra no es de
                // las que se repiten, la voz se calla.
                self.fin |= 1 << n;
                v.dir = v.repite;
                if marcas & 2 == 0 {
                    v.fase = Fase::Apagada;
                    v.nivel = 0;
                }
            } else {
                v.dir = d + 16;
            }
        }
        v.ultimas = [v.ultimas[1], v.ultimas[2], v.ultimas[3], v.trama[v.pos] as i32];
        v.pos += 1;
    }

    fn paso_envolvente(v: &mut Voz) {
        let (a1, a2) = (v.adsr[0] as u32, v.adsr[1] as u32);
        match v.fase {
            Fase::Apagada => {}
            Fase::Ataque => {
                envolvente(&mut v.nivel, &mut v.espera, a1 & 0x8000 != 0, false, (a1 >> 10) & 31, ((a1 >> 8) & 3) as i32);
                if v.nivel >= 0x7FFF {
                    v.fase = Fase::Caida;
                    v.espera = 0;
                }
            }
            Fase::Caida => {
                envolvente(&mut v.nivel, &mut v.espera, true, true, (a1 >> 4) & 15, 0);
                if v.nivel <= (((a1 & 15) + 1) * 0x800) as i32 {
                    v.fase = Fase::Sosten;
                    v.espera = 0;
                }
            }
            Fase::Sosten => envolvente(&mut v.nivel, &mut v.espera, a2 & 0x8000 != 0, a2 & 0x4000 != 0, (a2 >> 8) & 31, ((a2 >> 6) & 3) as i32),
            Fase::Suelta => {
                envolvente(&mut v.nivel, &mut v.espera, a2 & 0x20 != 0, true, a2 & 31, 0);
                if v.nivel == 0 {
                    v.fase = Fase::Apagada;
                }
            }
        }
    }

    fn paso_ruido(&mut self) {
        let control = self.reg[R_CONTROL / 2] as i32;
        let (paso, despl) = (4 + ((control >> 8) & 3), (control >> 10) & 15);
        self.ruido.0 -= paso;
        if self.ruido.0 < 0 {
            let n = self.ruido.1;
            let bit = ((n >> 15) ^ (n >> 12) ^ (n >> 11) ^ (n >> 10) ^ 1) & 1;
            self.ruido.1 = (n << 1) | bit;
            self.ruido.0 += 0x20000 >> despl;
            if self.ruido.0 < 0 {
                self.ruido.0 += 0x20000 >> despl;
            }
        }
    }

    /// Una direccion de la zona de reverberacion: `reg` es el registro que
    /// dice a que distancia (en grupos de 8 bytes) y `mas` un ajuste en
    /// bytes.
    fn rev_dir(&self, reg: usize, mas: isize) -> usize {
        let largo = (RAM - self.rev_base) as isize;
        let d = (self.rev_actual - self.rev_base) as isize + ((self.reg[(R_REVERB + reg * 2) / 2] as isize) << 3) + mas;
        self.rev_base + d.rem_euclid(largo) as usize
    }
    fn rev_leer(&self, reg: usize, mas: isize) -> i32 {
        let d = self.rev_dir(reg, mas) & (RAM - 2);
        i16::from_le_bytes([self.ram[d], self.ram[d + 1]]) as i32
    }
    fn rev_poner(&mut self, reg: usize, v: i32) {
        if self.reg[R_CONTROL / 2] & 0x80 == 0 {
            return;
        }
        let d = self.rev_dir(reg, 0) & (RAM - 2);
        let v = v.clamp(-32768, 32767) as i16;
        self.ram[d..d + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn rev_coef(&self, reg: usize) -> i32 {
        self.reg[(R_REVERB + reg * 2) / 2] as i16 as i32
    }

    /// Un paso de la reverberacion (a 22050 Hz): reflejos en el mismo lado
    /// y en el contrario, cuatro ecos y dos filtros que los difuminan.
    fn reverberar(&mut self, entra: (i32, i32)) -> (i32, i32) {
        // Los registros, por orden: 0 dAPF1, 1 dAPF2, 2 vIIR, 3..6 vCOMB1-4,
        // 7 vWALL, 8 vAPF1, 9 vAPF2, 10 mLSAME, 11 mRSAME, 12 mLCOMB1,
        // 13 mRCOMB1, 14 mLCOMB2, 15 mRCOMB2, 16 dLSAME, 17 dRSAME,
        // 18 mLDIFF, 19 mRDIFF, 20 mLCOMB3, 21 mRCOMB3, 22 mLCOMB4,
        // 23 mRCOMB4, 24 dLDIFF, 25 dRDIFF, 26 mLAPF1, 27 mRAPF1,
        // 28 mLAPF2, 29 mRAPF2, 30 vLIN, 31 vRIN.
        let m = |a: i32, b: i32| (a * b) >> 15;
        let (iir, pared) = (self.rev_coef(2), self.rev_coef(7));
        let lin = m(entra.0.clamp(-32768, 32767), self.rev_coef(30));
        let rin = m(entra.1.clamp(-32768, 32767), self.rev_coef(31));
        // (destino, de donde viene el reflejo, entrada)
        for (dest, origen, e) in [(10, 16, lin), (11, 17, rin), (18, 25, lin), (19, 24, rin)] {
            let antes = self.rev_leer(dest, -2);
            let v = m(e + m(self.rev_leer(origen, 0), pared) - antes, iir) + antes;
            self.rev_poner(dest, v);
        }
        let mut sale = [0i32; 2];
        for (lado, s) in sale.iter_mut().enumerate() {
            let mut v = 0;
            for (coef, dir) in [(3, 12), (4, 14), (5, 20), (6, 22)] {
                v += m(self.rev_coef(coef), self.rev_leer(dir + lado, 0));
            }
            for (coef, dist, dir) in [(8, 0, 26), (9, 1, 28)] {
                let atras = -((self.reg[(R_REVERB + dist * 2) / 2] as isize) << 3);
                let viejo = self.rev_leer(dir + lado, atras);
                v = (v - m(self.rev_coef(coef), viejo)).clamp(-32768, 32767);
                self.rev_poner(dir + lado, v);
                v = m(v, self.rev_coef(coef)) + viejo;
            }
            *s = v.clamp(-32768, 32767);
        }
        self.rev_actual += 2;
        if self.rev_actual >= RAM {
            self.rev_actual = self.rev_base;
        }
        (sale[0], sale[1])
    }

    /// La siguiente muestra del chip (a 44100 Hz), izquierda y derecha.
    pub fn muestra(&mut self) -> (i32, i32) {
        let (fm, con_ruido, con_rev) = (self.r32(R_FM), self.r32(R_RUIDO), self.r32(R_REV));
        self.paso_ruido();
        let ruido = self.ruido.1 as i16 as i32;
        let (mut l, mut r, mut rl, mut rr) = (0i32, 0i32, 0i32, 0i32);
        let mut anterior = 0i32;
        for n in 0..24 {
            if self.voces[n].fase == Fase::Apagada {
                self.voces[n].salida = 0;
                anterior = 0;
                continue;
            }
            // El tono, modulado por la voz anterior si asi se ha pedido.
            let mut paso = self.voces[n].tono as u32;
            if n > 0 && fm & (1 << n) != 0 {
                paso = (((paso as i16 as i32) * (anterior + 0x8000)) >> 15) as u32 & 0xFFFF;
            }
            let paso = paso.min(0x4000);
            if self.voces[n].nueva {
                self.voces[n].nueva = false;
                self.avanzar(n);
            }
            let v = &mut self.voces[n];
            let g = &GAUSS[((v.cuenta >> 4) & 0xFF) as usize];
            let mut s = if con_ruido & (1 << n) != 0 { ruido } else { (g[0] as i32 * v.ultimas[0] + g[1] as i32 * v.ultimas[1] + g[2] as i32 * v.ultimas[2] + g[3] as i32 * v.ultimas[3]) >> 15 };
            s = (s * v.nivel) >> 15;
            v.salida = s;
            anterior = s;
            v.vol[0].paso();
            v.vol[1].paso();
            let (sl, sr) = ((s * v.vol[0].nivel) >> 15, (s * v.vol[1].nivel) >> 15);
            l += sl;
            r += sr;
            if con_rev & (1 << n) != 0 {
                rl += sl;
                rr += sr;
            }
            Self::paso_envolvente(v);
            v.cuenta += paso;
            while self.voces[n].cuenta >= 0x1000 && self.voces[n].fase != Fase::Apagada {
                self.voces[n].cuenta -= 0x1000;
                self.avanzar(n);
            }
        }
        // La reverberacion va a la mitad de velocidad: entra la media de
        // dos muestras y lo que sale se reparte en linea recta.
        if self.rev_par {
            let entra = ((self.rev_entra.0 + rl) / 2, (self.rev_entra.1 + rr) / 2);
            self.rev_sale[0] = self.rev_sale[1];
            self.rev_sale[1] = self.reverberar(entra);
        } else {
            self.rev_entra = (rl, rr);
        }
        let (a, b) = (self.rev_sale[0], self.rev_sale[1]);
        let eco = if self.rev_par { ((a.0 + b.0) / 2, (a.1 + b.1) / 2) } else { b };
        self.rev_par = !self.rev_par;
        let (vl, vr) = (self.r(R_VOL_REV) as i16 as i32, self.r(R_VOL_REV + 2) as i16 as i32);
        self.principal[0].paso();
        self.principal[1].paso();
        let l = ((l.clamp(-0x10000, 0xFFFF) * self.principal[0].nivel) >> 15) + ((eco.0 * vl) >> 15);
        let r = ((r.clamp(-0x10000, 0xFFFF) * self.principal[1].nivel) >> 15) + ((eco.1 * vr) >> 15);
        (l.clamp(-32768, 32767), r.clamp(-32768, 32767))
    }

    /// Cuantas voces estan sonando.
    pub fn sonando(&self) -> usize {
        self.voces.iter().filter(|v| v.fase != Fase::Apagada).count()
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Una muestra de instrumento: `tramas` tramas con una onda cuadrada,
    /// la ultima con la marca de final (`marcas`).
    pub fn instrumento(tramas: usize, marcas: u8) -> Vec<u8> {
        let mut d = Vec::new();
        for t in 0..tramas {
            // Sin filtro ni desplazamiento: cada nibble vale x4096.
            d.push(0x00);
            d.push(if t == 0 { 4 } else if t + 1 == tramas { marcas } else { 0 });
            // 14 muestras arriba y 14 abajo.
            d.extend_from_slice(&[0x77; 7]);
            d.extend_from_slice(&[0x99; 7]);
        }
        d
    }

    /// Un chip con un instrumento cargado en 0x1000 y los volumenes puestos.
    pub fn chip(marcas: u8) -> Spu {
        let mut s = Spu::nuevo();
        s.escribir(R_CURSOR, 0x200);
        s.cargar(&instrumento(4, marcas));
        s.escribir(R_VOL, 0x3FFF);
        s.escribir(R_VOL + 2, 0x3FFF);
        s
    }

    fn voz(s: &mut Spu, n: usize, tono: u16, vl: u16, vr: u16) {
        s.escribir(n * 16, vl);
        s.escribir(n * 16 + 2, vr);
        s.escribir(n * 16 + 4, tono);
        s.escribir(n * 16 + 6, 0x200);
        // Ataque inmediato, sosten al maximo sin bajar, suelta rapida.
        s.escribir(n * 16 + 8, 0x00FF);
        s.escribir(n * 16 + 10, 0x0000 | 0x1F << 8 | 0x4000 | 3);
    }

    fn correr(s: &mut Spu, n: usize) -> Vec<(i32, i32)> {
        (0..n).map(|_| s.muestra()).collect()
    }

    fn cruces(m: &[(i32, i32)]) -> usize {
        m.windows(2).filter(|w| w[0].0 < 0 && w[1].0 >= 0).count()
    }

    #[test]
    fn una_voz_suena_a_su_tono_y_por_su_lado() {
        let mut s = chip(3);
        voz(&mut s, 0, 0x1000, 0x3FFF, 0);
        s.escribir(R_KON, 1);
        let m = correr(&mut s, 44100);
        // Una onda de 28 muestras a 44100 Hz: 1575 Hz.
        let c = cruces(&m[1000..]);
        assert!((1530..=1545).contains(&c), "{c}");
        assert!(m.iter().map(|x| x.0.abs()).max().unwrap() > 10000);
        assert!(m.iter().all(|x| x.1 == 0));
        // Una octava arriba.
        let mut s = chip(3);
        voz(&mut s, 5, 0x2000, 0x3FFF, 0x3FFF);
        s.escribir(R_KON, 1 << 5);
        let m = correr(&mut s, 44100);
        let c = cruces(&m[1000..]);
        assert!((3060..=3090).contains(&c), "{c}");
        assert!(m.iter().all(|x| x.0 == x.1));
    }

    #[test]
    fn la_muestra_sin_vuelta_se_calla_y_lo_dice() {
        let mut s = chip(1);
        voz(&mut s, 2, 0x1000, 0x3FFF, 0x3FFF);
        s.escribir(R_KON, 4);
        assert_eq!(s.leer(R_FIN), 0);
        let m = correr(&mut s, 2000);
        assert!(m[..80].iter().any(|x| x.0 != 0));
        assert!(m[400..].iter().all(|x| x.0 == 0));
        assert_eq!(s.leer(R_FIN), 4);
        assert_eq!(s.sonando(), 0);
    }

    #[test]
    fn al_soltar_la_voz_se_apaga_poco_a_poco() {
        let mut s = chip(3);
        voz(&mut s, 0, 0x1000, 0x3FFF, 0x3FFF);
        // Una suelta lenta.
        s.escribir(10, 0x5F00 | 12);
        s.escribir(R_KON, 1);
        correr(&mut s, 2000);
        assert!(s.leer(0xC) > 0x7F00);
        s.escribir(R_KOFF, 1);
        let antes = s.leer(0xC);
        correr(&mut s, 200);
        let medio = s.leer(0xC);
        assert!(medio < antes && medio > 0, "{medio}");
        correr(&mut s, 44100);
        assert_eq!(s.leer(0xC), 0);
        assert_eq!(s.sonando(), 0);
    }

    #[test]
    fn el_ataque_lento_sube_poco_a_poco() {
        let mut s = chip(3);
        voz(&mut s, 0, 0x1000, 0x3FFF, 0x3FFF);
        s.escribir(8, (16 << 10) | 0xFF);
        s.escribir(R_KON, 1);
        correr(&mut s, 500);
        let a = s.leer(0xC);
        correr(&mut s, 500);
        let b = s.leer(0xC);
        assert!(a > 0 && b > a && b < 0x7FFF, "{a} {b}");
    }

    #[test]
    fn el_ruido_no_es_una_nota() {
        let mut s = chip(3);
        voz(&mut s, 0, 0x1000, 0x3FFF, 0x3FFF);
        s.escribir(R_RUIDO, 1);
        s.escribir(R_CONTROL, 0xC000 | (15 << 10));
        s.escribir(R_KON, 1);
        let m = correr(&mut s, 44100);
        let distintos: std::collections::BTreeSet<i32> = m.iter().map(|x| x.0).collect();
        assert!(distintos.len() > 500, "{}", distintos.len());
    }

    #[test]
    fn una_voz_modula_el_tono_de_la_siguiente() {
        let mut s = chip(3);
        voz(&mut s, 0, 0x0100, 0, 0);
        voz(&mut s, 1, 0x1000, 0x3FFF, 0x3FFF);
        s.escribir(R_KON, 3);
        let recto = cruces(&correr(&mut s, 44100));
        let mut s = chip(3);
        voz(&mut s, 0, 0x0100, 0, 0);
        voz(&mut s, 1, 0x1000, 0x3FFF, 0x3FFF);
        s.escribir(R_FM, 2);
        s.escribir(R_KON, 3);
        let m = correr(&mut s, 44100);
        // El tono va y viene: los ciclos ya no duran todos lo mismo.
        let mut largos = std::collections::BTreeSet::new();
        let mut ultimo = 0;
        for (i, w) in m.windows(2).enumerate() {
            if w[0].0 < 0 && w[1].0 >= 0 {
                largos.insert(i - ultimo);
                ultimo = i;
            }
        }
        assert!(largos.len() > 4, "{largos:?} (sin modular, {recto} ciclos)");
    }

    #[test]
    fn la_reverberacion_deja_cola() {
        let seco = |rev: bool| {
            let mut s = chip(1);
            voz(&mut s, 0, 0x1000, 0x3FFF, 0x3FFF);
            if rev {
                // Una zona de 32 KB al final y un eco sencillo: lo que
                // entra se guarda y vuelve a salir 0x400 muestras despues.
                s.escribir(R_REV_BASE, 0xF000);
                s.escribir(R_REVERB + 30 * 2, 0x7FFF);
                s.escribir(R_REVERB + 31 * 2, 0x7FFF);
                s.escribir(R_REVERB + 2 * 2, 0x7FFF);
                s.escribir(R_REVERB + 10 * 2, 0x100);
                s.escribir(R_REVERB + 11 * 2, 0x300);
                s.escribir(R_REVERB + 3 * 2, 0x4000);
                s.escribir(R_REVERB + 12 * 2, 0x000);
                s.escribir(R_REVERB + 13 * 2, 0x200);
                // Lo demas, apartado para que no pise al eco.
                for (reg, donde) in [(0, 0x10), (1, 0x10), (18, 0x400), (19, 0x480), (26, 0x500), (27, 0x540), (28, 0x580), (29, 0x5C0)] {
                    s.escribir(R_REVERB + reg * 2, donde);
                }
                s.escribir(R_VOL_REV, 0x7FFF);
                s.escribir(R_VOL_REV + 2, 0x7FFF);
                s.escribir(R_REV, 1);
                s.escribir(R_CONTROL, 0xC080);
            }
            s.escribir(R_KON, 1);
            correr(&mut s, 8000)
        };
        let (sin, con) = (seco(false), seco(true));
        assert!(sin[1000..].iter().all(|x| x.0 == 0));
        assert!(con[1000..].iter().any(|x| x.0.abs() > 500 && x.1.abs() > 500));
    }

    #[test]
    fn la_memoria_se_carga_y_se_lee_por_el_cursor() {
        let mut s = Spu::nuevo();
        s.escribir(R_CURSOR, 0x1000);
        s.escribir(R_DATO, 0x1234);
        s.escribir(R_DATO, 0xABCD);
        assert_eq!(&s.ram[0x8000..0x8004], &[0x34, 0x12, 0xCD, 0xAB]);
        s.escribir(R_CURSOR, 0x1000);
        let mut b = [0u8; 4];
        s.descargar(&mut b);
        assert_eq!(b, [0x34, 0x12, 0xCD, 0xAB]);
        // El aviso al pasar por una direccion.
        let mut s = chip(3);
        voz(&mut s, 0, 0x1000, 0x3FFF, 0x3FFF);
        s.escribir(R_IRQ, 0x204);
        s.escribir(R_CONTROL, 0xC040);
        s.escribir(R_KON, 1);
        correr(&mut s, 20);
        assert!(!s.interrupcion);
        correr(&mut s, 100);
        assert!(s.interrupcion);
        assert_eq!(s.leer(R_ESTADO) & 0x40, 0x40);
    }
}
