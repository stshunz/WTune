//! El QSound de Capcom (las CPS2 y alguna mas): un procesador de senal
//! (DSP16) con su programa, que toca 16 voces de muestras de 8 bits de su
//! ROM y tres de ADPCM, y que es el que da el sonido «con espacio» de la
//! placa: cada voz se reparte entre una parte seca y otra que pasa por un
//! filtro (el efecto QSound), con sus retardos, y hay un eco comun.
//!
//! Los registros son de 16 bits. Saca 24038 muestras por segundo (su reloj
//! de 60 MHz entre 2496).
//!
//! Sigue paso a paso el de superctr (`qsound_ctr.c`, tal como va en
//! libvgm), que reproduce el programa del chip de verdad: la misma
//! aritmetica, los mismos filtros y las mismas tablas (`qsound_tablas.rs`).
//! Los VGM viejos (los que dicen un reloj de 4 MHz) se grabaron pensando en
//! un chip mas simple, donde escribir el tono o la fase era «pulsar la
//! tecla»: se les hace lo mismo que les hace libvgm para que suenen bien.

use crate::qsound_tablas::*;

/// Los estados del programa del chip (son direcciones suyas).
#[allow(dead_code)]
const INICIO1: u16 = 0x288;
const INICIO2: u16 = 0x61a;
const REFRESCO1: u16 = 0x039;
const REFRESCO2: u16 = 0x04f;
const NORMAL1: u16 = 0x314;
const NORMAL2: u16 = 0x6b2;

#[derive(Clone, Copy, Default)]
struct Voz {
    banco: u16,
    dir: i16,
    fase: u16,
    tono: u16,
    vuelta: i16,
    fin: i16,
    volumen: i16,
    eco: i16,
}

#[derive(Clone, Copy, Default)]
struct Adpcm {
    inicio: u16,
    fin: u16,
    banco: u16,
    volumen: i16,
    marca: u16,
    vol_actual: i16,
    paso: i16,
    dir: u16,
}

/// El filtro que da el efecto de espacio.
#[derive(Clone, Copy)]
struct Filtro {
    cuantos: usize,
    pos: usize,
    tabla: i16,
    coef: [i16; 95],
    linea: [i16; 95],
}

impl Default for Filtro {
    fn default() -> Filtro {
        Filtro { cuantos: 0, pos: 0, tabla: 0, coef: [0; 95], linea: [0; 95] }
    }
}

#[derive(Clone, Copy)]
struct Retardo {
    retardo: i16,
    volumen: i16,
    escribe: usize,
    lee: usize,
    linea: [i16; 51],
}

impl Default for Retardo {
    fn default() -> Retardo {
        Retardo { retardo: 0, volumen: 0, escribe: 0, lee: 0, linea: [0; 51] }
    }
}

struct Eco {
    fin: u16,
    realimentacion: i16,
    largo: i32,
    ultima: i16,
    linea: [i16; 1024],
    pos: i32,
}

pub struct Qsound {
    rom: Vec<u8>,
    mascara: usize,
    salida: [i16; 2],
    /// Niveles del reparto: [lado][seco o mojado][sitio].
    reparto: [[[i16; 98]; 2]; 2],
    voces: [Voz; 16],
    adpcm: [Adpcm; 3],
    sitio: [u16; 19],
    suena: [i16; 19],
    eco: Eco,
    filtro: [Filtro; 2],
    filtro_seco: [Filtro; 2],
    mojado: [Retardo; 2],
    seco: [Retardo; 2],
    estado: u16,
    siguiente: u16,
    poner_retardos: u16,
    cuenta: i32,
    listo: bool,
    /// VGM de los viejos: hay que hacer de «pulsar la tecla».
    viejo: bool,
    inicios: [u16; 16],
    tonos: [u16; 16],
    hz: f64,
    fase: f64,
    anterior: (f64, f64),
    actual: (f64, f64),
}

fn tabla_de_filtro(pos: i16) -> Option<&'static [i16]> {
    let pos = pos as u16 as usize;
    if (0xf2e..0xfff).contains(&pos) {
        // Tablas que se pisan unas a otras.
        return Some(&FILTROS2[pos - 0xf2e..]);
    }
    if pos >= 0xd53 {
        let n = (pos - 0xd53) / 95;
        if n < 5 {
            return Some(&FILTROS[n * 95..n * 95 + 95]);
        }
    }
    None
}

fn pasar_filtro(f: &mut Filtro, entrada: i16) -> i32 {
    let n = f.cuantos.max(1) - 1;
    let mut salida = 0i32;
    for k in 0..n {
        salida = salida.wrapping_sub((f.coef[k] as i32 * f.linea[f.pos] as i32) << 2);
        f.pos += 1;
        if f.pos >= n {
            f.pos = 0;
        }
    }
    salida = salida.wrapping_sub((f.coef[n] as i32 * entrada as i32) << 2);
    if f.pos < 95 {
        f.linea[f.pos] = entrada;
    }
    f.pos += 1;
    if f.pos >= n {
        f.pos = 0;
    }
    salida
}

fn pasar_retardo(d: &mut Retardo, entrada: i32) -> i32 {
    d.linea[d.escribe] = (entrada >> 16) as i16;
    d.escribe = (d.escribe + 1) % 51;
    let salida = d.linea[d.lee] as i32 * d.volumen as i32;
    d.lee = (d.lee + 1) % 51;
    salida
}

fn poner_retardo(d: &mut Retardo) {
    d.lee = (d.escribe as i32 - d.retardo as i32).rem_euclid(51) as usize;
}

impl Qsound {
    pub fn nuevo(reloj: u32) -> Qsound {
        // Los VGM viejos dicen 4 MHz; el reloj de verdad son 60.
        let viejo = reloj < 5_000_000;
        let reloj = if viejo { reloj.max(1) as u64 * 15 } else { reloj as u64 };
        let mut reparto = [[[0i16; 98]; 2]; 2];
        for i in 0..33 {
            reparto[0][0][i] = SECO[i];
            reparto[1][0][i] = SECO[32 - i];
            reparto[0][1][i] = MOJADO[i];
            reparto[1][1][i] = MOJADO[32 - i];
            // Reparto en linea recta, solo para la parte seca.
            reparto[0][0][i + 0x30] = LINEAL[i];
            reparto[1][0][i + 0x30] = LINEAL[32 - i];
        }
        Qsound {
            rom: Vec::new(),
            mascara: 0,
            salida: [0; 2],
            reparto,
            voces: [Voz::default(); 16],
            adpcm: [Adpcm::default(); 3],
            sitio: [0; 19],
            suena: [0; 19],
            eco: Eco { fin: 0, realimentacion: 0, largo: 0, ultima: 0, linea: [0; 1024], pos: 0 },
            filtro: [Filtro::default(); 2],
            filtro_seco: [Filtro::default(); 2],
            mojado: [Retardo::default(); 2],
            seco: [Retardo::default(); 2],
            estado: 0,
            siguiente: 0,
            poner_retardos: 0,
            cuenta: 0,
            listo: false,
            viejo,
            inicios: [0; 16],
            tonos: [0; 16],
            hz: reloj as f64 / 2496.0,
            fase: 1.0,
            anterior: (0.0, 0.0),
            actual: (0.0, 0.0),
        }
    }

    pub fn cargar_rom(&mut self, total: usize, desde: usize, datos: &[u8]) {
        let total = total.min(16 << 20);
        if self.rom.len() != total {
            self.rom = vec![0xFF; total];
            self.mascara = total.next_power_of_two().max(1) - 1;
        }
        if let Some(hueco) = self.rom.get_mut(desde..) {
            let n = hueco.len().min(datos.len());
            hueco[..n].copy_from_slice(&datos[..n]);
        }
    }

    /// Calla el chip, sin perder la ROM.
    pub fn reiniciar(&mut self) {
        self.listo = false;
        self.salida = [0; 2];
        self.estado = 0;
        self.siguiente = 0;
        self.cuenta = 0;
        self.inicios = [0; 16];
        self.tonos = [0; 16];
        self.fase = 1.0;
        self.anterior = (0.0, 0.0);
        self.actual = (0.0, 0.0);
    }

    /// Lo que escribe el VGM. A los viejos se les anade el «pulsar la
    /// tecla» que daban por hecho.
    pub fn escribir(&mut self, reg: u8, dato: u16) {
        if self.viejo && reg < 0x80 {
            let voz = (reg >> 3) as usize;
            match reg & 7 {
                1 => self.inicios[voz] = dato,
                2 => {
                    // Pasar de tono cero a otro era empezar la nota.
                    if self.tonos[voz] == 0 && dato != 0 {
                        self.al_chip((reg & 0x78) | 1, self.inicios[voz]);
                    }
                    self.tonos[voz] = dato;
                }
                3 => self.al_chip((reg & 0x78) | 1, self.inicios[voz]),
                _ => {}
            }
        }
        self.al_chip(reg, dato);
    }

    fn al_chip(&mut self, reg: u8, dato: u16) {
        // Si el chip esta arrancando o cambiando de filtros, se le deja
        // acabar antes de escribirle (si no, lo borraria).
        if !self.listo {
            let normal = |e: u16| e == NORMAL1 || e == NORMAL2;
            let mut tope = 64;
            while !normal(self.siguiente) && tope > 0 {
                self.paso();
                tope -= 1;
            }
            while !normal(self.estado) && tope > 0 {
                self.paso();
                tope -= 1;
            }
        }
        let s = dato as i16;
        match reg {
            0x00..=0x7F => {
                let n = (reg >> 3) as usize;
                match reg & 7 {
                    // El banco se escribe en los registros de la voz
                    // anterior.
                    0 => self.voces[(n + 1) & 15].banco = dato,
                    1 => self.voces[n].dir = s,
                    2 => self.voces[n].tono = dato,
                    3 => self.voces[n].fase = dato,
                    4 => self.voces[n].vuelta = s,
                    5 => self.voces[n].fin = s,
                    6 => self.voces[n].volumen = s,
                    _ => {}
                }
            }
            0x80..=0x8F => self.sitio[(reg - 0x80) as usize] = dato,
            0x90..=0x92 => self.sitio[16 + (reg - 0x90) as usize] = dato,
            0x93 => self.eco.realimentacion = s,
            0xBA..=0xC9 => self.voces[(reg - 0xBA) as usize].eco = s,
            0xCA..=0xD5 => {
                let a = &mut self.adpcm[((reg - 0xCA) >> 2) as usize];
                match (reg - 0xCA) & 3 {
                    0 => a.inicio = dato,
                    1 => a.fin = dato,
                    2 => a.banco = dato,
                    _ => a.volumen = s,
                }
            }
            0xD6..=0xD8 => self.adpcm[(reg - 0xD6) as usize].marca = dato,
            0xD9 => self.eco.fin = dato,
            0xDA | 0xDC => self.filtro[((reg - 0xDA) >> 1) as usize].tabla = s,
            0xDB | 0xDD => self.filtro_seco[((reg - 0xDB) >> 1) as usize].tabla = s,
            0xDE | 0xE0 => self.mojado[((reg - 0xDE) >> 1) as usize].retardo = s,
            0xDF | 0xE1 => self.seco[((reg - 0xDF) >> 1) as usize].retardo = s,
            0xE2 => self.poner_retardos = dato,
            0xE3 => self.siguiente = dato,
            0xE4 | 0xE6 => self.mojado[((reg - 0xE4) >> 1) as usize].volumen = s,
            0xE5 | 0xE7 => self.seco[((reg - 0xE5) >> 1) as usize].volumen = s,
            _ => {}
        }
        self.listo = false;
    }

    fn de_la_rom(&self, banco: u16, dir: u16) -> i16 {
        // Sin el bit alto se leeria el programa del chip, no las muestras.
        if self.mascara == 0 || banco & 0x8000 == 0 {
            return 0;
        }
        let en = ((((banco & 0x7FFF) as usize) << 16) | dir as usize) & self.mascara;
        self.rom.get(en).map(|b| ((*b as u16) << 8) as i16).unwrap_or(0)
    }

    /// Un paso del programa del chip: una muestra, o un trozo del arranque.
    fn paso(&mut self) {
        match self.estado {
            REFRESCO1 => {
                for f in self.filtro.iter_mut() {
                    f.pos = 0;
                    f.cuantos = 95;
                    if let Some(t) = tabla_de_filtro(f.tabla) {
                        let n = t.len().min(95);
                        f.coef[..n].copy_from_slice(&t[..n]);
                    }
                }
                self.estado = NORMAL1;
                self.siguiente = NORMAL1;
            }
            REFRESCO2 => {
                for c in 0..2 {
                    for (f, cuantos) in [(&mut self.filtro[c], 45usize), (&mut self.filtro_seco[c], 44)] {
                        f.pos = 0;
                        f.cuantos = cuantos;
                        if let Some(t) = tabla_de_filtro(f.tabla) {
                            let n = t.len().min(cuantos);
                            f.coef[..n].copy_from_slice(&t[..n]);
                        }
                    }
                }
                self.estado = NORMAL2;
                self.siguiente = NORMAL2;
            }
            NORMAL1 | NORMAL2 => self.muestra_del_chip(),
            _ => self.arrancar(),
        }
    }

    /// El arranque: lo borra todo y pone los valores de fabrica. Tarda
    /// cuatro muestras, con el cambio de filtros.
    fn arrancar(&mut self) {
        if self.cuenta >= 2 {
            self.cuenta = 0;
            self.estado = self.siguiente;
            return;
        } else if self.cuenta == 1 {
            self.cuenta += 1;
            return;
        }
        let modo2 = self.estado == INICIO2;
        self.voces = [Voz { banco: 0x8000, ..Default::default() }; 16];
        self.adpcm = [Adpcm { banco: 0x8000, ..Default::default() }; 3];
        self.filtro = [Filtro::default(); 2];
        self.filtro_seco = [Filtro::default(); 2];
        self.mojado = [Retardo::default(); 2];
        self.seco = [Retardo::default(); 2];
        self.eco = Eco { fin: 0, realimentacion: 0, largo: 0, ultima: 0, linea: [0; 1024], pos: 0 };
        self.sitio = [0x120; 19];
        self.suena = [0; 19];
        if !modo2 {
            self.mojado[0].retardo = 0;
            self.seco[0].retardo = 46;
            self.mojado[1].retardo = 0;
            self.seco[1].retardo = 48;
            self.filtro[0].tabla = 0xdb2;
            self.filtro[1].tabla = 0xe11;
            self.eco.fin = 0x554 + 6;
            self.siguiente = REFRESCO1;
        } else {
            self.mojado[0].retardo = 1;
            self.filtro[0].tabla = 0xf73;
            self.filtro[1].tabla = 0xfa4;
            self.filtro_seco[0].tabla = 0xf73;
            self.filtro_seco[1].tabla = 0xfa4;
            self.eco.fin = 0x53c + 6;
            self.siguiente = REFRESCO2;
        }
        for d in self.mojado.iter_mut().chain(self.seco.iter_mut()) {
            d.volumen = 0x3fff;
        }
        self.poner_retardos = 1;
        self.listo = false;
        self.cuenta = 1;
    }

    fn muestra_del_chip(&mut self) {
        self.listo = true;
        let modo2 = self.estado == NORMAL2;
        self.eco.largo = (self.eco.fin as i32 - if modo2 { 0x53c } else { 0x554 }).clamp(0, 1024);
        // Las 16 voces de muestras.
        let mut al_eco = 0i32;
        for n in 0..16 {
            let v = self.voces[n];
            let salida = ((v.volumen as i32 * self.de_la_rom(v.banco, v.dir as u16) as i32) >> 14) as i16;
            al_eco = al_eco.wrapping_add((salida as i32 * v.eco as i32) << 2);
            // Avanza, y vuelve atras si ha llegado al final.
            let mut fase = v.tono as i32 + (((v.dir as i32) << 12) | (v.fase >> 4) as i32);
            if (fase >> 12) >= v.fin as i32 {
                fase -= (v.vuelta as i32) << 12;
            }
            fase = fase.clamp(-0x8000000, 0x7FFFFFF);
            self.voces[n].dir = (fase >> 12) as i16;
            self.voces[n].fase = ((fase << 4) & 0xffff) as u16;
            self.suena[n] = salida;
        }
        // Las tres de ADPCM: una cada vez, medio byte cada vez.
        self.paso_adpcm((self.cuenta % 3) as usize, self.cuenta / 3 != 0);
        // El eco: lo que sale de su linea, suavizado con lo anterior.
        let del_eco = {
            let e = &mut self.eco;
            let pos = (e.pos.max(0) as usize).min(1023);
            let viejo = e.linea[pos] as i32;
            let media = (viejo + e.ultima as i32) >> 1;
            e.ultima = viejo as i16;
            let nuevo = al_eco.wrapping_add((media * e.realimentacion as i32) << 2);
            e.linea[pos] = (nuevo >> 16) as i16;
            e.pos = pos as i32 + 1;
            if e.pos >= e.largo {
                e.pos = 0;
            }
            media as i16
        };
        for c in 0..2 {
            // El eco sale por la parte seca de la izquierda y por la
            // filtrada de la derecha.
            let mut mojado = if c == 1 { (del_eco as i32) << 14 } else { 0 };
            let mut seco = if c == 0 { (del_eco as i32) << 14 } else { 0 };
            for n in 0..19 {
                let sitio = (self.sitio[n].wrapping_sub(0x110) as usize).min(97);
                seco = seco.wrapping_sub(self.suena[n] as i32 * self.reparto[c][0][sitio] as i32);
                mojado = mojado.wrapping_sub(self.suena[n] as i32 * self.reparto[c][1][sitio] as i32);
            }
            seco = seco.clamp(-0x1fffffff, 0x1fffffff) << 2;
            mojado = mojado.clamp(-0x1fffffff, 0x1fffffff) << 2;
            mojado = pasar_filtro(&mut self.filtro[c], (mojado >> 16) as i16);
            if modo2 {
                seco = pasar_filtro(&mut self.filtro_seco[c], (seco >> 16) as i16);
            }
            let suma = pasar_retardo(&mut self.mojado[c], mojado).wrapping_add(pasar_retardo(&mut self.seco[c], seco));
            self.salida[c] = (suma.wrapping_add(0x2000) >> 14).clamp(-0x7fff, 0x7fff) as i16;
            if self.poner_retardos != 0 {
                poner_retardo(&mut self.mojado[c]);
                poner_retardo(&mut self.seco[c]);
            }
        }
        self.poner_retardos = 0;
        // Cada seis muestras se mira si hay que cambiar de estado.
        self.cuenta += 1;
        if self.cuenta > 5 {
            self.cuenta = 0;
            self.estado = self.siguiente;
        }
    }

    fn paso_adpcm(&mut self, n: usize, bajo: bool) {
        const PASOS: [i32; 16] = [154, 154, 128, 102, 77, 58, 58, 58, 58, 58, 58, 58, 77, 102, 128, 154];
        let mut v = self.adpcm[n];
        let mut paso: i8;
        if !bajo {
            if v.dir == v.fin {
                v.vol_actual = 0;
            }
            if v.marca != 0 {
                self.suena[16 + n] = 0;
                v.marca = 0;
                v.paso = 10;
                v.vol_actual = v.volumen;
                v.dir = v.inicio;
            }
            paso = (self.de_la_rom(v.banco, v.dir) >> 8) as i8;
        } else {
            paso = (self.de_la_rom(v.banco, v.dir) >> 4) as i8;
            v.dir = v.dir.wrapping_add(1);
        }
        paso >>= 4;
        let paso = paso as i32;
        let mut delta = ((1 + (paso << 1).abs()) * v.paso as i32) >> 1;
        if paso <= 0 {
            delta = -delta;
        }
        delta = (delta + self.suena[16 + n] as i32).clamp(-32768, 32767);
        self.suena[16 + n] = ((delta * v.vol_actual as i32) >> 16) as i16;
        v.paso = ((PASOS[(8 + paso) as usize & 15] * v.paso as i32) >> 6).clamp(1, 2000) as i16;
        self.adpcm[n] = v;
    }

    fn propia(&mut self) -> (f64, f64) {
        if self.rom.is_empty() {
            return (0.0, 0.0);
        }
        self.paso();
        (self.salida[0] as f64 / 32768.0, self.salida[1] as f64 / 32768.0)
    }

    /// Una muestra a la frecuencia de salida (`hz`).
    pub fn muestra(&mut self, hz: f64) -> (f64, f64) {
        let paso = self.hz / hz;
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
pub(crate) mod pruebas {
    use super::*;

    /// Lo que hay que escribirle para que la voz `n` toque en bucle una
    /// onda de 32 muestras que esta en 0x100 del banco 1: registro y dato.
    pub fn voz(n: u8, tono: u16, volumen: u16, lado: u16) -> Vec<(u8, u16)> {
        let b = n * 8;
        vec![(((n + 15) & 15) * 8, 0x8001), (b + 1, 0x100), (b + 4, 32), (b + 5, 0x120), (b + 6, volumen), (0x80 + n, lado), (b + 2, tono), (b + 3, 0x8000)]
    }

    pub fn rom() -> Vec<u8> {
        let mut r = vec![0u8; 0x2_0000];
        for n in 0..32 {
            r[0x1_0100 + n] = if n < 16 { 100 } else { 0x9C };
        }
        r
    }

    fn tocar(q: &mut Qsound, n: usize) -> Vec<(f64, f64)> {
        (0..n).map(|_| q.muestra(44100.0)).collect()
    }

    fn ciclos(m: &[(f64, f64)], derecha: bool) -> usize {
        let de = |x: &(f64, f64)| if derecha { x.1 } else { x.0 };
        m.windows(2).filter(|w| de(&w[0]) < 0.0 && de(&w[1]) >= 0.0).count()
    }

    fn pico(m: &[(f64, f64)]) -> (f64, f64) {
        m.iter().fold((0.0f64, 0.0f64), |a, b| (a.0.max(b.0.abs()), a.1.max(b.1.abs())))
    }

    #[test]
    fn una_voz_suena_a_su_tono_y_en_su_lado() {
        let mut q = Qsound::nuevo(4_000_000);
        assert!((q.hz - 24038.46).abs() < 0.1);
        q.cargar_rom(0x2_0000, 0, &rom());
        // En el centro, a un paso por muestra: 24038 / 32 = 751 Hz.
        for (r, d) in voz(0, 0x1000, 0x1000, 0x120) {
            q.escribir(r, d);
        }
        let m = tocar(&mut q, 44100);
        let c = ciclos(&m[4410..], false);
        assert!((670..=682).contains(&c), "{c}");
        let p = pico(&m[4410..]);
        assert!(p.0 > 0.02 && p.0 < 0.5 && p.1 > 0.02 && p.1 < 0.5, "{p:?}");
        // Todo a un lado y una octava arriba, por otra voz: el otro lado
        // queda mucho mas flojo.
        let mut q = Qsound::nuevo(60_000_000);
        q.cargar_rom(0x2_0000, 0, &rom());
        for (r, d) in voz(7, 0x2000, 0x1000, 0x130) {
            q.escribir(r, d);
        }
        let m = tocar(&mut q, 44100);
        let p = pico(&m[4410..]);
        let (fuerte, flojo, derecha) = if p.1 > p.0 { (p.1, p.0, true) } else { (p.0, p.1, false) };
        assert!(fuerte > 0.02 && flojo < fuerte * 0.75, "{p:?}");
        let c = ciclos(&m[4410..], derecha);
        assert!((1340..=1365).contains(&c), "{c}");
        // Con el volumen a cero calla; y al reiniciar no pierde la ROM.
        q.escribir(7 * 8 + 6, 0);
        assert!(tocar(&mut q, 4000).iter().skip(2000).all(|x| x.0 == 0.0 && x.1 == 0.0));
        q.reiniciar();
        assert_eq!(q.rom.len(), 0x2_0000);
    }

    /// Un VGM de los viejos no escribe la direccion al empezar cada nota:
    /// escribir la fase (o subir el tono desde cero) la vuelve a poner.
    #[test]
    fn en_los_vgm_viejos_la_fase_pulsa_la_tecla() {
        let mut q = Qsound::nuevo(4_000_000);
        q.cargar_rom(0x2_0000, 0, &rom());
        // Sin vuelta: la nota se acaba al salirse de la onda.
        for (r, d) in voz(0, 0x1000, 0x1000, 0x120) {
            q.escribir(r, if r == 4 { 0 } else { d });
        }
        tocar(&mut q, 2000);
        let antes = q.voces[0].dir;
        q.escribir(3, 0x8000);
        assert_eq!(q.voces[0].dir, 0x100);
        assert_ne!(antes, 0x100);
        // Y en uno nuevo no.
        let mut q = Qsound::nuevo(60_000_000);
        q.cargar_rom(0x2_0000, 0, &rom());
        for (r, d) in voz(0, 0x1000, 0x1000, 0x120) {
            q.escribir(r, if r == 4 { 0 } else { d });
        }
        tocar(&mut q, 2000);
        let antes = q.voces[0].dir;
        q.escribir(3, 0x8000);
        assert_eq!(q.voces[0].dir, antes);
    }

    /// El eco: con la voz callada sigue saliendo lo que quedo en su linea.
    #[test]
    fn el_eco_sigue_sonando_despues_de_la_nota() {
        let con_eco = |eco: u16| {
            let mut q = Qsound::nuevo(60_000_000);
            q.cargar_rom(0x2_0000, 0, &rom());
            for (r, d) in voz(0, 0x1000, 0x1000, 0x120) {
                q.escribir(r, d);
            }
            q.escribir(0xBA, eco);
            q.escribir(0x93, 0x3000);
            // Una linea de eco de mil muestras del chip (42 ms).
            q.escribir(0xD9, 0x554 + 1000);
            tocar(&mut q, 8000);
            q.escribir(6, 0);
            let m = tocar(&mut q, 6000);
            pico(&m[400..])
        };
        let (seco, mojado) = (con_eco(0), con_eco(0x3000));
        assert!(seco.0 == 0.0 && seco.1 == 0.0, "{seco:?}");
        assert!(mojado.0 > 0.001 || mojado.1 > 0.001, "{mojado:?}");
    }
}
