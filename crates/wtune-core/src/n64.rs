//! La Nintendo 64 para la musica de los USF. Un USF no es un programa
//! suelto como un PSF: es una foto de la consola en marcha (su memoria y
//! todos sus registros, en el formato de las partidas guardadas del
//! emulador Project64) y los trozos del cartucho que la musica va a leer.
//! Se pone la consola como dice la foto y se la deja seguir.
//!
//! No hay sistema que imitar: el del juego va en la propia memoria. Lo que
//! se hace aqui son los aparatos: la memoria, las interrupciones (MI), el
//! refresco de pantalla (VI), el lector del cartucho (PI), los mandos (SI,
//! sin ninguno enchufado), el segundo procesador (`rsp.rs`, al que el
//! juego le manda mezclar el sonido) y la salida de sonido (AI), que es de
//! donde se recoge la musica: cada vez que el juego le da un trozo de
//! memoria para que suene, ese trozo es lo que se oye.
//!
//! Como se comportan los aparatos y cuanto tarda cada cosa sigue a
//! lazyusf2 (el reproductor de referencia de los USF, hecho sobre
//! mupen64plus): los USF estan recortados probandolos con el.

use crate::psf::Psf;
use crate::rsp::{IoRsp, Rsp};
use crate::vr4300::{Bus64, Traduccion, Vr4300, CAUSA, COMPARAR};
use crate::{Cancion, Fallo, Ficha, HZ};
use std::collections::VecDeque;

const MARCA_FOTO: u32 = 0x23D8_A6C8;
const TOPE_ROM: usize = 64 << 20;

// Las interrupciones (los bits del registro MI).
const INT_SP: u32 = 1;
const INT_SI: u32 = 2;
const INT_AI: u32 = 4;
const INT_VI: u32 = 8;
const INT_PI: u32 = 0x10;
const INT_DP: u32 = 0x20;

const AI_OCUPADA: u32 = 0x4000_0000;
const AI_LLENA: u32 = 0x8000_0000;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Aviso {
    Vi,
    Comparar,
    Ai,
    Pi,
    Si,
    Sp,
    Dp,
}

pub struct Maquina64 {
    /// La memoria, con los numeros con el byte alto primero.
    ram: Vec<u8>,
    rom: Vec<u8>,
    rsp: Rsp,
    sp: [u32; 8],
    dpc: [u32; 8],
    mi: [u32; 4],
    vi: [u32; 16],
    ai: [u32; 8],
    pi: [u32; 16],
    ri: [u32; 8],
    si: [u32; 4],
    rdram: [u32; 16],
    pif: [u8; 64],
    /// El tiempo, en la unidad del contador de la CPU (dos por instruccion).
    ciclos: u64,
    avisos: Vec<(Aviso, u64)>,
    prox: u64,
    vi_retardo: u64,
    vi_prox: u64,
    vi_campo: u32,
    /// Los dos trozos de sonido que caben en cola: direccion, largo y lo
    /// que tardan en sonar.
    ai_cola: [(u32, u32, u64); 2],
    /// El sonido que ha salido y aun no se ha recogido, a `hz`.
    salida: VecDeque<(i16, i16)>,
    hz: u32,
    /// El reloj de video (de el sale la frecuencia del sonido) y las
    /// imagenes por segundo.
    reloj: u32,
    imagenes: u32,
    /// Lo que piden las etiquetas del USF: que el contador avise, que la
    /// cola de sonido se pueda llenar, y que los aparatos tarden.
    con_comparar: bool,
    con_cola_llena: bool,
    con_retardos: bool,
    revisar: bool,
    toca_comparar: bool,
    sp_pide_int: bool,
    pub tareas: u64,
    pub instrucciones_rsp: u64,
    /// Los ciclos que se han saltado con la CPU esperando.
    pub saltados: u64,
}

fn be32(d: &[u8], en: usize) -> u32 {
    match d.get(en..en + 4) {
        Some(b) => u32::from_be_bytes([b[0], b[1], b[2], b[3]]),
        None => 0,
    }
}

fn poner_be32(d: &mut [u8], en: usize, v: u32, mascara: u32) {
    if let Some(b) = d.get_mut(en..en + 4) {
        let antes = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        b.copy_from_slice(&((antes & !mascara) | (v & mascara)).to_be_bytes());
    }
}

/// Un traspaso entre la memoria de la consola y la del RSP.
fn traspaso_sp(sp: &[u32; 8], ram: &mut [u8], mem: &mut [u8], hacia_el_rsp: bool) {
    let orden = sp[if hacia_el_rsp { 2 } else { 3 }];
    let (largo, veces, salto) = (((orden & 0xFFF) | 7) + 1, ((orden >> 12) & 0xFF) + 1, (orden >> 20) & 0xFFF);
    let base = (sp[0] & 0x1000) as usize;
    let (mut en_mem, mut en_ram) = (sp[0] & 0xFFF, sp[1] & 0xFF_FFFF);
    let mascara = ram.len() - 1;
    for _ in 0..veces {
        for _ in 0..largo {
            let (a, b) = (base + (en_mem & 0xFFF) as usize, en_ram as usize & mascara);
            if hacia_el_rsp {
                mem[a] = ram[b];
            } else {
                ram[b] = mem[a];
            }
            en_mem += 1;
            en_ram += 1;
        }
        en_ram += salto;
    }
}

impl Maquina64 {
    fn programar(&mut self, que: Aviso, dentro_de: u64) {
        if !self.avisos.iter().any(|a| a.0 == que) {
            self.avisos.push((que, self.ciclos + dentro_de));
            self.prox = self.avisos.iter().map(|a| a.1).min().unwrap_or(u64::MAX);
        }
    }
    fn quitar(&mut self, que: Aviso) {
        self.avisos.retain(|a| a.0 != que);
        self.prox = self.avisos.iter().map(|a| a.1).min().unwrap_or(u64::MAX);
    }
    fn cuando(&self, que: Aviso) -> Option<u64> {
        self.avisos.iter().find(|a| a.0 == que).map(|a| a.1)
    }

    fn pedir(&mut self, int: u32) {
        self.mi[2] |= int;
        self.revisar = true;
    }
    fn atender(&mut self, int: u32) {
        self.mi[2] &= !int;
        self.revisar = true;
    }

    fn calcular_vi(&mut self) {
        let lineas = self.vi[6] as u64 + 1;
        self.vi_retardo = (lineas * ((self.reloj as u64 / self.imagenes as u64) / lineas)).max(1000);
    }

    // --- La salida de sonido ---

    fn ai_duracion(&self) -> u64 {
        let por_segundo = (self.reloj / (1 + (self.ai[4] & 0x3FFF))).max(1) as u64;
        self.ai[1] as u64 * self.vi_retardo * self.imagenes as u64 / (4 * por_segundo)
    }

    /// El juego da un trozo de memoria para que suene.
    fn ai_empujar(&mut self) {
        let trozo = (self.ai[0], self.ai[1], self.ai_duracion());
        if self.ai[3] & AI_OCUPADA != 0 {
            self.ai_cola[1] = trozo;
            if self.con_cola_llena {
                self.ai[3] |= AI_LLENA;
            } else {
                self.ai_sonar(1);
            }
        } else {
            self.ai_cola[0] = trozo;
            self.ai[3] |= AI_OCUPADA;
            self.ai_sonar(0);
        }
    }

    /// Recoge las muestras de un trozo: de 16 bits, izquierda y derecha.
    fn ai_sonar(&mut self, n: usize) {
        let (dir, largo, dura) = self.ai_cola[n];
        let hz = if self.ai[4] & 0x3FFF == 0 { 44100 } else { self.reloj / (1 + (self.ai[4] & 0x3FFF)) };
        self.hz = hz.clamp(4000, 96000);
        let mascara = self.ram.len() - 1;
        let (desde, pares) = ((dir & 0xFF_FFF8) as usize, ((largo & 0x3_FFF8) / 4) as usize);
        if self.salida.len() < 1 << 20 {
            for k in 0..pares {
                let p = (desde + k * 4) & mascara & !3;
                self.salida.push_back((i16::from_be_bytes([self.ram[p], self.ram[p + 1]]), i16::from_be_bytes([self.ram[p + 2], self.ram[p + 3]])));
            }
        }
        if self.ai[3] & AI_LLENA == 0 {
            self.quitar(Aviso::Ai);
            self.programar(Aviso::Ai, if self.con_cola_llena { dura } else { 0 });
        }
    }

    fn ai_acabado(&mut self) {
        if self.ai[3] & AI_LLENA != 0 {
            self.ai_cola[0] = self.ai_cola[1];
            self.ai[3] &= !AI_LLENA;
            self.ai_sonar(0);
        } else {
            self.ai[3] &= !AI_OCUPADA;
        }
        self.pedir(INT_AI);
    }

    /// Lo que le queda por sonar al trozo en curso.
    fn ai_queda(&self) -> u32 {
        let (_, largo, dura) = self.ai_cola[0];
        match self.cuando(Aviso::Ai) {
            Some(c) if dura != 0 && c > self.ciclos => (((c - self.ciclos) * largo as u64 / dura) as u32) & !7,
            _ => 0,
        }
    }

    // --- El RSP ---

    /// Una escritura en el registro de estado del RSP: cada bit pone o
    /// quita una marca. Devuelve si hay que arrancarlo.
    fn estado_sp(&mut self, w: u32, desde_el_rsp: bool) -> bool {
        let s = &mut self.sp[4];
        if w & 1 != 0 {
            *s &= !1;
        }
        if w & 2 != 0 {
            *s |= 1;
        }
        if w & 4 != 0 {
            *s &= !2;
        }
        // De dos en dos: quitar y poner cada marca (paso a paso, parar al
        // BREAK y las ocho senales).
        for n in 0..10 {
            if w & (0x20 << (n * 2)) != 0 {
                *s &= !(0x20 << n);
            }
            if w & (0x40 << (n * 2)) != 0 {
                *s |= 0x20 << n;
            }
        }
        if w & 8 != 0 {
            self.atender(INT_SP);
        }
        if w & 0x10 != 0 {
            if desde_el_rsp {
                self.sp_pide_int = true;
            } else {
                self.pedir(INT_SP);
            }
        }
        (w & 5 != 0) && self.sp[4] & 3 == 0
    }

    /// El juego arranca el RSP con una tarea.
    fn tarea(&mut self) {
        let tipo = be32(&self.rsp.mem, 0xFC0);
        self.tareas += 1;
        if tipo == 1 {
            // Una lista de dibujo: no se dibuja nada; se da por hecha.
            self.sp[4] &= !0x303;
            self.programar(Aviso::Sp, 1000);
            // La lista ya esta procesada. Si DP y SP se avisan juntos,
            // el planificador puede intentar suspender una tarea ya terminada.
            self.programar(Aviso::Dp, 0);
            return;
        }
        let mut rsp = std::mem::replace(&mut self.rsp, Rsp::vacio());
        self.sp_pide_int = false;
        let hechas = rsp.correr(self, 8_000_000);
        self.rsp = rsp;
        self.instrucciones_rsp += hechas;
        if hechas >= 8_000_000 {
            crate::warn!("n64", "el programa del RSP no acaba: se corta");
            self.sp[4] |= 3;
        }
        if self.sp_pide_int {
            self.programar(Aviso::Sp, if tipo == 2 { 4000 } else { 0 });
        }
        self.sp[4] &= if tipo == 2 { !0x303 } else { !0x203 };
    }

    fn escribir_dpc(&mut self, reg: usize, v: u32) {
        match reg {
            0 => {
                self.dpc[0] = v;
                self.dpc[2] = v;
            }
            1 => {
                self.dpc[1] = v;
                self.dpc[2] = v;
            }
            3 => {
                for n in 0..3 {
                    if v & (1 << (n * 2)) != 0 {
                        self.dpc[3] &= !(1 << n);
                    }
                    if v & (2 << (n * 2)) != 0 {
                        self.dpc[3] |= 1 << n;
                    }
                }
            }
            _ => {}
        }
    }

    // --- El cartucho y los mandos ---

    /// Trae datos del cartucho a la memoria.
    fn pi_leer_cartucho(&mut self) {
        let (cart, dram) = (self.pi[1], (self.pi[0] & 0xFF_FFFF) as usize);
        let mut largo = ((self.pi[3] & 0xFF_FFFF) + 1) as usize;
        self.pi[4] |= 3;
        if (0x1000_0000..0x1FC0_0000).contains(&cart) {
            let desde = ((cart - 0x1000_0000) & 0x3FF_FFFF) as usize;
            largo = largo.min(self.ram.len().saturating_sub(dram));
            for k in 0..largo {
                self.ram[dram + k] = self.rom.get(desde + k).copied().unwrap_or(0);
            }
        }
        self.programar(Aviso::Pi, if self.con_retardos { (largo / 8) as u64 } else { 0 });
    }

    /// Lo que contestan los mandos: no hay ninguno enchufado.
    fn pif_contestar(&mut self) {
        let mut i = 0;
        while i < 62 {
            match self.pif[i] {
                0 | 0xFF | 0xFD => i += 1,
                0xFE => break,
                tx => {
                    let rx = self.pif[i + 1];
                    self.pif[i + 1] = rx | 0x80;
                    i += 2 + (tx & 0x3F) as usize + (rx & 0x3F) as usize;
                }
            }
        }
        if self.pif[63] == 8 {
            self.pif[63] = 0;
        }
    }

    fn si_hecho(&mut self) {
        if self.con_retardos {
            self.programar(Aviso::Si, 0x900);
        } else {
            self.si[3] |= 0x1000;
            self.pedir(INT_SI);
        }
    }

    // --- Los registros de los aparatos ---

    fn leer_aparato(&mut self, a: u32) -> u32 {
        let reg = ((a >> 2) & 0xF) as usize;
        match a >> 20 {
            0x03F => self.rdram[reg],
            0x040 => match a & 0xF_FFFF {
                0..=0x1FFF => be32(&self.rsp.mem, (a & 0x1FFC) as usize),
                0x4_0000..=0x4_001F => {
                    let v = self.sp[reg & 7];
                    if reg & 7 == 7 {
                        self.sp[7] = 1;
                    }
                    v
                }
                0x8_0000 => self.rsp.pc,
                _ => 0,
            },
            0x041 => self.dpc[reg & 7],
            0x043 => self.mi[reg & 3],
            0x044 => {
                if reg == 4 {
                    // La linea por la que va el dibujo, sacada del tiempo.
                    let falta = self.vi_prox.saturating_sub(self.ciclos).min(self.vi_retardo);
                    self.vi[4] = ((((self.vi_retardo - falta) / 1500) as u32) & !1) | self.vi_campo;
                }
                self.vi[reg]
            }
            0x045 => match reg {
                1 => self.ai_queda(),
                r => self.ai[r & 7],
            },
            0x046 => self.pi[reg],
            0x047 => self.ri[reg & 7],
            0x048 => match reg {
                0 => self.si[0],
                1 => self.si[1],
                4 => self.si[2],
                6 => self.si[3],
                _ => 0,
            },
            0x100..=0x1FB => be32(&self.rom, (a - 0x1000_0000) as usize),
            0x1FC if (0x1FC0_07C0..0x1FC0_0800).contains(&a) => be32(&self.pif, (a - 0x1FC0_07C0) as usize),
            _ => 0,
        }
    }

    fn escribir_aparato(&mut self, a: u32, v: u32, m: u32) {
        let reg = ((a >> 2) & 0xF) as usize;
        let mezcla = |antes: u32| (antes & !m) | (v & m);
        match a >> 20 {
            0x03F => self.rdram[reg] = mezcla(self.rdram[reg]),
            0x040 => match a & 0xF_FFFF {
                0..=0x1FFF => poner_be32(&mut self.rsp.mem, (a & 0x1FFC) as usize, v, m),
                0x4_0000..=0x4_001F => match reg & 7 {
                    4 => {
                        if self.estado_sp(v & m, false) {
                            self.tarea();
                        }
                    }
                    5 | 6 => {}
                    7 => self.sp[7] = 0,
                    r => {
                        self.sp[r] = mezcla(self.sp[r]);
                        if r == 2 || r == 3 {
                            traspaso_sp(&self.sp, &mut self.ram, &mut self.rsp.mem, r == 2);
                        }
                    }
                },
                0x8_0000 => self.rsp.pc = v & 0xFFC,
                _ => {}
            },
            0x041 => self.escribir_dpc(reg & 7, v & m),
            0x043 => match reg & 3 {
                0 => {
                    let w = v & m;
                    let modo = &mut self.mi[0];
                    for (quita, pone, bit) in [(0x80, 0x100, 0x80), (0x200, 0x400, 0x100), (0x1000, 0x2000, 0x200)] {
                        if w & quita != 0 {
                            *modo &= !bit;
                        }
                        if w & pone != 0 {
                            *modo |= bit;
                        }
                    }
                    if w & 0x800 != 0 {
                        self.atender(INT_DP);
                    }
                }
                3 => {
                    let w = v & m;
                    for n in 0..6 {
                        if w & (1 << (n * 2)) != 0 {
                            self.mi[3] &= !(1 << n);
                        }
                        if w & (2 << (n * 2)) != 0 {
                            self.mi[3] |= 1 << n;
                        }
                    }
                    self.revisar = true;
                }
                _ => {}
            },
            0x044 => match reg {
                4 => self.atender(INT_VI),
                6 => {
                    self.vi[6] = mezcla(self.vi[6]);
                    self.calcular_vi();
                }
                r => self.vi[r] = mezcla(self.vi[r]),
            },
            0x045 => match reg & 7 {
                1 => {
                    self.ai[1] = mezcla(self.ai[1]);
                    self.ai_empujar();
                }
                3 => self.atender(INT_AI),
                r => self.ai[r] = mezcla(self.ai[r]),
            },
            0x046 => match reg {
                2 => {
                    self.pi[2] = mezcla(self.pi[2]);
                    self.pi[4] |= 1;
                    self.programar(Aviso::Pi, if self.con_retardos { 0x1000 } else { 0 });
                }
                3 => {
                    self.pi[3] = mezcla(self.pi[3]);
                    self.pi_leer_cartucho();
                }
                4 => {
                    if v & m & 2 != 0 {
                        self.atender(INT_PI);
                    }
                }
                r => self.pi[r] = mezcla(self.pi[r]),
            },
            0x047 => self.ri[reg & 7] = mezcla(self.ri[reg & 7]),
            0x048 => match reg {
                0 => self.si[0] = mezcla(self.si[0]),
                1 => {
                    // De los mandos a la memoria.
                    self.si[1] = mezcla(self.si[1]);
                    self.pif_contestar();
                    let (dram, mascara) = ((self.si[0] & 0xFF_FFFC) as usize, self.ram.len() - 1);
                    for k in 0..64 {
                        self.ram[(dram + k) & mascara] = self.pif[k];
                    }
                    self.si_hecho();
                }
                4 => {
                    self.si[2] = mezcla(self.si[2]);
                    let (dram, mascara) = ((self.si[0] & 0xFF_FFFC) as usize, self.ram.len() - 1);
                    for k in 0..64 {
                        self.pif[k] = self.ram[(dram + k) & mascara];
                    }
                    self.pif_contestar();
                    self.si_hecho();
                }
                6 => {
                    self.si[3] &= !0x1000;
                    self.atender(INT_SI);
                }
                _ => {}
            },
            0x1FC if (0x1FC0_07C0..0x1FC0_0800).contains(&a) => {
                poner_be32(&mut self.pif, (a - 0x1FC0_07C0) as usize, v, m);
                if self.pif[63] == 8 {
                    self.pif[63] = 0;
                }
            }
            _ => {}
        }
    }

    /// Atiende los avisos vencidos.
    fn vencidos(&mut self) {
        while let Some(n) = self.avisos.iter().position(|a| a.1 <= self.ciclos) {
            let (que, _) = self.avisos.swap_remove(n);
            match que {
                Aviso::Vi => {
                    self.vi_campo ^= (self.vi[0] >> 6) & 1;
                    self.vi_prox = self.ciclos + self.vi_retardo;
                    self.avisos.push((Aviso::Vi, self.vi_prox));
                    self.pedir(INT_VI);
                }
                Aviso::Comparar => self.toca_comparar = true,
                Aviso::Ai => self.ai_acabado(),
                Aviso::Pi => {
                    self.pi[4] &= !3;
                    self.pedir(INT_PI);
                }
                Aviso::Si => {
                    self.si[3] |= 0x1000;
                    self.pedir(INT_SI);
                }
                Aviso::Sp => {
                    self.sp[4] |= 0x203;
                    if self.sp[4] & 0x40 != 0 {
                        self.pedir(INT_SP);
                    }
                }
                Aviso::Dp => self.pedir(INT_DP),
            }
        }
        self.prox = self.avisos.iter().map(|a| a.1).min().unwrap_or(u64::MAX);
    }
}

impl IoRsp for Maquina64 {
    fn leer(&mut self, n: usize) -> u32 {
        match n {
            7 => {
                let v = self.sp[7];
                self.sp[7] = 1;
                v
            }
            0..=6 => self.sp[n],
            _ => self.dpc[n & 7],
        }
    }
    fn escribir(&mut self, n: usize, v: u32, mem: &mut [u8]) {
        match n {
            0 | 1 => self.sp[n] = v,
            2 | 3 => {
                self.sp[n] = v;
                traspaso_sp(&self.sp, &mut self.ram, mem, n == 2);
            }
            4 => {
                self.estado_sp(v, true);
            }
            7 => self.sp[7] = 0,
            8..=15 => self.escribir_dpc(n & 7, v),
            _ => {}
        }
    }
    fn parar(&mut self) {
        self.sp[4] |= 3;
        if self.sp[4] & 0x40 != 0 {
            self.sp_pide_int = true;
        }
    }
    fn parado(&mut self) -> bool {
        self.sp[4] & 1 != 0
    }
}

impl Bus64 for Maquina64 {
    fn leer8(&mut self, f: u32) -> u8 {
        match self.ram.get(f as usize) {
            Some(b) => *b,
            None => (self.leer_aparato(f & !3) >> ((3 - (f & 3)) * 8)) as u8,
        }
    }
    fn leer16(&mut self, f: u32) -> u16 {
        match self.ram.get(f as usize..f as usize + 2) {
            Some(b) => u16::from_be_bytes([b[0], b[1]]),
            None => (self.leer_aparato(f & !3) >> ((2 - (f & 2)) * 8)) as u16,
        }
    }
    fn leer32(&mut self, f: u32) -> u32 {
        match self.ram.get(f as usize..f as usize + 4) {
            Some(b) => u32::from_be_bytes([b[0], b[1], b[2], b[3]]),
            None => self.leer_aparato(f & !3),
        }
    }
    fn escribir8(&mut self, f: u32, v: u8) {
        match self.ram.get_mut(f as usize) {
            Some(b) => *b = v,
            None => {
                let despl = (3 - (f & 3)) * 8;
                self.escribir_aparato(f & !3, (v as u32) << despl, 0xFF << despl);
            }
        }
    }
    fn escribir16(&mut self, f: u32, v: u16) {
        match self.ram.get_mut(f as usize..f as usize + 2) {
            Some(b) => b.copy_from_slice(&v.to_be_bytes()),
            None => {
                let despl = (2 - (f & 2)) * 8;
                self.escribir_aparato(f & !3, (v as u32) << despl, 0xFFFF << despl);
            }
        }
    }
    fn escribir32(&mut self, f: u32, v: u32) {
        match self.ram.get_mut(f as usize..f as usize + 4) {
            Some(b) => b.copy_from_slice(&v.to_be_bytes()),
            None => self.escribir_aparato(f & !3, v, u32::MAX),
        }
    }
}

pub struct Consola64 {
    pub cpu: Vr4300,
    pub m: Maquina64,
}

/// Da la vuelta a cada grupo de cuatro bytes: las fotos y los trozos de
/// cartucho de los USF van con los numeros al reves que en la consola.
fn del_reves(d: &[u8]) -> Vec<u8> {
    let mut s = d.to_vec();
    for g in s.chunks_exact_mut(4) {
        g.reverse();
    }
    s
}

impl Consola64 {
    /// Pone la consola como dice la foto.
    pub fn de_foto(foto: &[u8], rom: &[u8], con_comparar: bool, con_cola_llena: bool) -> Result<Consola64, Fallo> {
        let le32 = |en: usize| u32::from_le_bytes([foto[en], foto[en + 1], foto[en + 2], foto[en + 3]]);
        let le64 = |en: usize| ((le32(en + 4) as u64) << 32) | le32(en) as u64;
        if foto.len() < 0x75C || le32(0) != MARCA_FOTO {
            return Err(Fallo::Roto("no trae la foto de la consola (o no es del formato de Project64)".into()));
        }
        let tam_ram = le32(4) as usize;
        if (tam_ram != 0x40_0000 && tam_ram != 0x80_0000) || foto.len() < 0x75C + tam_ram + 0x2000 {
            return Err(Fallo::Roto(format!("la foto dice una memoria de {tam_ram:#x} bytes, o esta cortada")));
        }
        // La cabecera del cartucho dice de que zona es: de ahi, las
        // imagenes por segundo y el reloj.
        let cabecera = if foto[8] == 0x80 { foto[8..0x48].to_vec() } else { del_reves(&foto[8..0x48]) };
        let europea = matches!(cabecera[0x3E], 0x44 | 0x46 | 0x49 | 0x50 | 0x53 | 0x55 | 0x58 | 0x59);
        let (reloj, imagenes) = if europea { (49_656_530, 50) } else { (48_681_812, 60) };

        let mut cpu = Vr4300::nuevo(le32(0x4C));
        for n in 0..32 {
            cpu.r[n] = le64(0x50 + n * 8);
            cpu.f[n] = le64(0x150 + n * 8);
            cpu.cp0[n] = le32(0x250 + n * 4);
            let t = 0x49C + n * 20;
            cpu.tlb[n] = Traduccion { mascara: le32(t + 4) & 0x01FF_E000, alta: le32(t + 8), baja0: le32(t + 12), baja1: le32(t + 16) };
            if le32(t) == 0 {
                // Sin definir: que no traduzca nada.
                cpu.tlb[n] = Traduccion { mascara: 0, alta: 0x8000_0000, baja0: 0, baja1: 0 };
            }
        }
        cpu.r[0] = 0;
        cpu.cuenta = cpu.cp0[9];
        cpu.fcr31 = le32(0x2D0 + 31 * 4);
        cpu.hi = le64(0x350);
        cpu.lo = le64(0x358);

        let varios = |en: usize, n: usize| -> Vec<u32> { (0..n).map(|k| le32(en + k * 4)).collect() };
        let mut m = Maquina64 {
            ram: del_reves(&foto[0x75C..0x75C + tam_ram]),
            rom: del_reves(rom),
            rsp: Rsp::nuevo(),
            sp: [0; 8],
            dpc: [0; 8],
            mi: [0; 4],
            vi: [0; 16],
            ai: [0; 8],
            pi: [0; 16],
            ri: [0; 8],
            si: [0; 4],
            rdram: [0; 16],
            pif: [0; 64],
            ciclos: 0,
            avisos: Vec::new(),
            prox: 0,
            vi_retardo: 0,
            vi_prox: 0,
            vi_campo: 0,
            ai_cola: [(0, 0, 0); 2],
            salida: VecDeque::new(),
            hz: 44100,
            reloj,
            imagenes,
            con_comparar,
            con_cola_llena,
            con_retardos: con_comparar && con_cola_llena,
            revisar: true,
            toca_comparar: false,
            sp_pide_int: false,
            tareas: 0,
            instrucciones_rsp: 0,
            saltados: 0,
        };
        m.rsp.mem = del_reves(&foto[0x75C + tam_ram..0x75C + tam_ram + 0x2000]);
        m.rdram[..10].copy_from_slice(&varios(0x360, 10));
        m.sp.copy_from_slice(&varios(0x388, 8));
        m.rsp.pc = le32(0x388 + 32) & 0xFFC;
        m.dpc.copy_from_slice(&varios(0x3B0, 8));
        m.mi.copy_from_slice(&varios(0x3D8, 4));
        m.vi[..14].copy_from_slice(&varios(0x3E8, 14));
        m.ai[..6].copy_from_slice(&varios(0x420, 6));
        m.ai[3] = 0;
        m.pi[..13].copy_from_slice(&varios(0x438, 13));
        m.ri.copy_from_slice(&varios(0x46C, 8));
        m.si.copy_from_slice(&varios(0x48C, 4));
        m.pif.copy_from_slice(&foto[0x71C..0x75C]);
        m.calcular_vi();
        // Lo que faltaba para el proximo refresco cuando se hizo la foto.
        let falta = le32(0x48) as u64;
        m.vi_prox = if falta == 0 || falta > m.vi_retardo * 2 { m.vi_retardo } else { falta };
        m.avisos.push((Aviso::Vi, m.vi_prox));
        if con_cola_llena {
            let dura = m.ai_duracion();
            m.ai_cola[0] = (m.ai[0], m.ai[1], dura);
            m.programar(Aviso::Ai, dura);
            m.ai[3] |= AI_OCUPADA;
        }
        m.prox = 0;
        crate::debug!("n64", "foto: memoria de {} MB, cartucho de {} KB, empieza en {:08X}, {} imagenes por segundo{}{}", tam_ram >> 20, m.rom.len() >> 10, cpu.pc, imagenes, if con_comparar { ", con aviso del contador" } else { "" }, if con_cola_llena { ", con cola de sonido" } else { "" });
        Ok(Consola64 { cpu, m })
    }

    /// Corre la consola hasta que haya sonido que recoger o pasen `tope`
    /// ciclos. Devuelve si lo hay.
    pub fn producir(&mut self, tope: u64) -> bool {
        let fin = self.m.ciclos + tope;
        let (cpu, m) = (&mut self.cpu, &mut self.m);
        while m.salida.is_empty() && m.ciclos < fin {
            if m.ciclos >= m.prox {
                m.vencidos();
                if m.toca_comparar {
                    m.toca_comparar = false;
                    cpu.reloj_tocado = true;
                    if m.con_comparar {
                        cpu.cp0[CAUSA] |= 0x8000;
                        cpu.revisar = true;
                    }
                }
            }
            if m.revisar {
                m.revisar = false;
                if m.mi[2] & m.mi[3] != 0 {
                    cpu.cp0[CAUSA] |= 0x400;
                } else {
                    cpu.cp0[CAUSA] &= !0x400;
                }
                cpu.revisar = true;
            }
            if cpu.reloj_tocado {
                // Cuando llegara el contador al valor de aviso.
                cpu.reloj_tocado = false;
                let falta = cpu.cp0[COMPARAR].wrapping_sub(cpu.cuenta) as u64;
                m.quitar(Aviso::Comparar);
                m.programar(Aviso::Comparar, if falta == 0 { 1 << 32 } else { falta });
            }
            if cpu.revisar {
                cpu.revisar = false;
                if cpu.interrupcion_lista() {
                    cpu.interrumpir();
                }
            }
            cpu.paso(m);
            m.ciclos += 2;
            if cpu.ocioso {
                // Dando vueltas en el sitio: hasta el proximo aviso no va
                // a pasar nada.
                cpu.ocioso = false;
                if m.prox > m.ciclos && !m.revisar && !(cpu.revisar && cpu.interrupcion_lista()) {
                    let salto = (m.prox - m.ciclos).min(fin.saturating_sub(m.ciclos));
                    m.ciclos += salto;
                    m.saltados += salto;
                    cpu.cuenta = cpu.cuenta.wrapping_add(salto as u32);
                }
            }
        }
        !self.m.salida.is_empty()
    }
}

pub fn es_usf(d: &[u8]) -> bool {
    d.len() > 16 && d.starts_with(b"PSF\x21")
}

/// Aplica la zona reservada de un USF: trozos de cartucho y trozos de foto,
/// cada uno con su tamano y su sitio.
fn aplicar(zona: &[u8], rom: &mut Vec<u8>, foto: &mut [u8]) -> Result<(), Fallo> {
    let corto = || Fallo::Roto("la zona de datos del USF esta cortada".into());
    let mut p = 0usize;
    let le32 = |p: &mut usize| -> Result<usize, Fallo> {
        let b = zona.get(*p..*p + 4).ok_or_else(corto)?;
        *p += 4;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    for parte in 0..2 {
        if p >= zona.len() {
            break;
        }
        if le32(&mut p)? != 0x3436_5253 {
            continue;
        }
        loop {
            let largo = le32(&mut p)?;
            if largo == 0 {
                break;
            }
            let sitio = le32(&mut p)?;
            let datos = zona.get(p..p.checked_add(largo).ok_or_else(corto)?).ok_or_else(corto)?;
            p += largo;
            let fin = sitio.checked_add(largo).ok_or_else(corto)?;
            if parte == 0 {
                if fin > TOPE_ROM {
                    return Err(Fallo::Roto("un trozo de cartucho cae fuera de lo que puede medir un cartucho".into()));
                }
                if rom.len() < fin {
                    rom.resize((fin + 3) & !3, 0);
                }
                rom[sitio..fin].copy_from_slice(datos);
            } else if fin <= foto.len() {
                foto[sitio..fin].copy_from_slice(datos);
            } else {
                return Err(Fallo::Roto("un trozo de la foto cae fuera de ella".into()));
            }
        }
    }
    Ok(())
}

/// Una cancion USF.
pub struct Usf {
    /// Las zonas de datos de los ficheros que la forman, en el orden en
    /// que se aplican. La consola no se monta hasta que hace falta: hacer
    /// la lista de una carpeta con cientos de canciones no puede costar
    /// montar cientos de consolas.
    zonas: Vec<Vec<u8>>,
    con_comparar: bool,
    con_cola_llena: bool,
    consola: Option<Box<Consola64>>,
    rota: bool,
    fase: f64,
    anterior: (i16, i16),
    actual: (i16, i16),
    volumen: i64,
    dura: Option<u64>,
    fundido: u64,
    hechas: u64,
    ficha: Ficha,
}

fn juntar(psf: &Psf, hermano: &dyn Fn(&str) -> Option<Vec<u8>>, zonas: &mut Vec<Vec<u8>>, opciones: &mut (bool, bool), hondura: u32) -> Result<(), Fallo> {
    if hondura > 8 {
        return Err(Fallo::Roto("los ficheros `_lib` se llaman unos a otros sin fin".into()));
    }
    let otro = |nombre: &str, zonas: &mut Vec<Vec<u8>>, opciones: &mut (bool, bool)| -> Result<(), Fallo> {
        let d = hermano(nombre).ok_or_else(|| Fallo::Roto(format!("le falta el fichero «{nombre}», que lleva el juego y tiene que estar en la misma carpeta")))?;
        let p = Psf::leer_version(&d, 0x21).map_err(|e| Fallo::Roto(format!("«{nombre}»: {e}")))?;
        juntar(&p, hermano, zonas, opciones, hondura + 1)
    };
    let bibliotecas = psf.bibliotecas();
    let antes = psf.etiqueta("_lib").is_some();
    if antes {
        otro(bibliotecas[0], zonas, opciones)?;
    }
    if !psf.reservado.is_empty() {
        zonas.push(psf.reservado.clone());
    }
    let puesta = |n: &str| psf.etiqueta(n).is_some_and(|v| !v.trim().is_empty());
    opciones.0 |= puesta("_enablecompare");
    opciones.1 |= puesta("_enablefifofull");
    for b in bibliotecas.iter().skip(antes as usize) {
        otro(b, zonas, opciones)?;
    }
    Ok(())
}

impl Usf {
    pub fn abrir(d: &[u8], hermano: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Usf, Fallo> {
        let psf = Psf::leer_version(d, 0x21)?;
        let mut zonas = Vec::new();
        let mut opciones = (false, false);
        juntar(&psf, hermano, &mut zonas, &mut opciones, 0)?;
        if zonas.is_empty() {
            return Err(Fallo::Roto("no trae datos".into()));
        }
        let e = |n: &str| psf.etiqueta(n).unwrap_or("").to_string();
        let mut ficha = Ficha { formato: "USF (Nintendo 64)".into(), titulo: e("title"), juego: e("game"), autor: e("artist"), sistema: "Nintendo 64".into(), ..Default::default() };
        let (mut dura, mut fundido) = (None, 0u64);
        if let Some(ms) = psf.milisegundos("length").filter(|ms| *ms > 0) {
            fundido = psf.milisegundos("fade").unwrap_or(0).min(60_000) * HZ as u64 / 1000;
            dura = Some(ms * HZ as u64 / 1000 + fundido);
        }
        ficha.muestras = dura;
        let volumen = psf.etiqueta("volume").and_then(|t| t.trim().replace(',', ".").parse::<f64>().ok()).filter(|v| *v > 0.0 && *v <= 16.0).unwrap_or(1.0);
        Ok(Usf { zonas, con_comparar: opciones.0, con_cola_llena: opciones.1, consola: None, rota: false, fase: 1.0, anterior: (0, 0), actual: (0, 0), volumen: (volumen * 4096.0) as i64, dura, fundido, hechas: 0, ficha })
    }

    fn montar(&mut self) -> Result<Box<Consola64>, Fallo> {
        let mut rom = Vec::new();
        let mut foto = vec![0u8; 0x80_275C];
        for z in &self.zonas {
            aplicar(z, &mut rom, &mut foto)?;
        }
        Consola64::de_foto(&foto, &rom, self.con_comparar, self.con_cola_llena).map(Box::new)
    }

    /// La muestra siguiente de la consola, a su frecuencia.
    fn siguiente(&mut self) -> Option<(i16, i16)> {
        if self.rota {
            return None;
        }
        if self.consola.is_none() {
            match self.montar() {
                Ok(c) => self.consola = Some(c),
                Err(e) => {
                    crate::warn!("n64", "«{}» no se puede montar: {e}", self.ficha.titulo);
                    self.rota = true;
                    return None;
                }
            }
        }
        let c = self.consola.as_mut()?;
        // Si en diez segundos de consola no sale sonido, no va a salir.
        if c.m.salida.is_empty() && !c.producir(10 * c.m.reloj as u64) {
            crate::warn!("n64", "«{}»: la consola no da sonido (rarezas: CPU {}, RSP {}; {} tareas)", self.ficha.titulo, c.cpu.rarezas, c.m.rsp.rarezas, c.m.tareas);
            self.rota = true;
            return None;
        }
        c.m.salida.pop_front()
    }

    #[cfg(test)]
    pub(crate) fn consola(&mut self) -> Option<&mut Consola64> {
        self.consola.as_deref_mut()
    }
}

impl Cancion for Usf {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let mut hechos = 0;
        while hechos < pares {
            if self.dura.is_some_and(|d| self.hechas >= d) {
                break;
            }
            let mut cortada = false;
            while self.fase >= 1.0 {
                self.fase -= 1.0;
                self.anterior = self.actual;
                match self.siguiente() {
                    Some(m) => self.actual = m,
                    None => {
                        cortada = true;
                        break;
                    }
                }
            }
            if cortada {
                break;
            }
            let entre = |a: i16, b: i16| (a as f64 + (b as f64 - a as f64) * self.fase) as i64;
            let (mut l, mut r) = ((entre(self.anterior.0, self.actual.0) * self.volumen) >> 12, (entre(self.anterior.1, self.actual.1) * self.volumen) >> 12);
            if let Some(d) = self.dura {
                let quedan = d - self.hechas;
                if quedan < self.fundido {
                    l = l * quedan as i64 / self.fundido as i64;
                    r = r * quedan as i64 / self.fundido as i64;
                }
            }
            salida[hechos * 2] = l.clamp(-32768, 32767) as i16;
            salida[hechos * 2 + 1] = r.clamp(-32768, 32767) as i16;
            hechos += 1;
            self.hechas += 1;
            let hz = self.consola.as_ref().map(|c| c.m.hz).unwrap_or(HZ);
            self.fase += hz as f64 / HZ as f64;
        }
        hechos
    }

    fn reiniciar(&mut self) {
        self.consola = None;
        self.rota = false;
        self.fase = 1.0;
        self.anterior = (0, 0);
        self.actual = (0, 0);
        self.hechas = 0;
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;
    use crate::vr4300::pruebas::i;

    fn poner32(d: &mut [u8], en: usize, v: u32) {
        d[en..en + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// Una foto de consola con un programa en 0x80001000 (y lo que se diga
    /// en otras direcciones de la memoria), parada al principio de el.
    pub fn foto(programa: &[u32], mas: &[(usize, &[u32])]) -> Vec<u8> {
        let mut f = vec![0u8; 0x75C + 0x40_0000 + 0x2000];
        poner32(&mut f, 0, MARCA_FOTO);
        poner32(&mut f, 4, 0x40_0000);
        // La cabecera del cartucho, del reves como todo: americano.
        poner32(&mut f, 8, 0x8037_1240);
        poner32(&mut f, 8 + 0x3C, 0x0000_4500);
        poner32(&mut f, 0x4C, 0x8000_1000);
        // El estado: coprocesador de coma permitido, interrupciones de los
        // aparatos permitidas.
        poner32(&mut f, 0x250 + 12 * 4, 0x2000_0401);
        // Pantalla de 525 lineas.
        poner32(&mut f, 0x3E8 + 6 * 4, 0x20D);
        // El RSP, parado.
        poner32(&mut f, 0x388 + 4 * 4, 1);
        for (dir, palabras) in std::iter::once((0x1000usize, programa)).chain(mas.iter().copied()) {
            for (k, w) in palabras.iter().enumerate() {
                poner32(&mut f, 0x75C + dir + k * 4, *w);
            }
        }
        f
    }

    fn lui(rt: u32, v: u32) -> u32 {
        i(15, 0, rt, v as i32)
    }
    fn ori(rt: u32, rs: u32, v: u32) -> u32 {
        i(13, rs, rt, v as i32)
    }
    fn sw(rt: u32, base: u32, d: i32) -> u32 {
        i(43, base, rt, d)
    }
    const AQUI: u32 = 0x1000_FFFF;

    /// Un USF con una foto y, si se quiere, un trozo de cartucho.
    pub fn usf(foto: &[u8], cartucho: Option<(u32, &[u8])>, etiquetas: &str) -> Vec<u8> {
        let mut zona = Vec::new();
        match cartucho {
            Some((sitio, datos)) => {
                zona.extend(b"SR64");
                zona.extend((datos.len() as u32).to_le_bytes());
                zona.extend(sitio.to_le_bytes());
                zona.extend(datos);
                zona.extend(0u32.to_le_bytes());
            }
            None => zona.extend(0u32.to_le_bytes()),
        }
        // La foto, a trozos, saltandose lo que va a cero.
        zona.extend(b"SR64");
        for (n, trozo) in foto.chunks(0x1000).enumerate() {
            if trozo.iter().any(|b| *b != 0) {
                zona.extend((trozo.len() as u32).to_le_bytes());
                zona.extend((n as u32 * 0x1000).to_le_bytes());
                zona.extend(trozo);
            }
        }
        zona.extend(0u32.to_le_bytes());
        let mut d = b"PSF\x21".to_vec();
        d.extend((zona.len() as u32).to_le_bytes());
        d.extend(0u32.to_le_bytes());
        d.extend(0u32.to_le_bytes());
        d.extend(zona);
        if !etiquetas.is_empty() {
            d.extend(b"[TAG]");
            d.extend(etiquetas.as_bytes());
        }
        d
    }

    /// Un programa que da sonido como lo dan los juegos: en cada refresco
    /// de pantalla (la interrupcion salta a 0x80000180) le pasa a la salida
    /// un trozo de memoria con una onda cuadrada, a 22050 Hz mas o menos.
    pub fn usf_que_suena(etiquetas: &str) -> Vec<u8> {
        let programa = [
            // La frecuencia: 48681812 / 2208 = 22048 Hz. Y se deja pasar
            // la interrupcion del refresco.
            lui(8, 0xA450),
            ori(9, 0, 2207),
            sw(9, 8, 0x10),
            lui(8, 0xA430),
            ori(9, 0, 0x80),
            sw(9, 8, 0xC),
            AQUI,
            0,
        ];
        let manejador = [
            // Atiende el refresco (escribe en VI_CURRENT) y da el trozo:
            // 368 pares de muestras desde 0x80002000.
            lui(8, 0xA440),
            sw(0, 8, 0x10),
            lui(8, 0xA450),
            ori(9, 0, 0x2000),
            sw(9, 8, 0),
            ori(9, 0, 368 * 4),
            sw(9, 8, 4),
            (16 << 26) | (16 << 21) | 24,
        ];
        // La onda: 23 pares arriba y 23 abajo (479 Hz), la derecha a la
        // mitad de volumen. En la foto los numeros van del reves, asi que
        // cada par (izquierda, derecha) es una palabra.
        let onda: Vec<u32> = (0..368).map(|n| if (n / 23) % 2 == 0 { (16000u32 << 16) | 8000 } else { ((-16000i16 as u16 as u32) << 16) | (-8000i16 as u16 as u32) }).collect();
        let f = foto(&programa, &[(0x180, &manejador), (0x2000, &onda)]);
        usf(&f, None, etiquetas)
    }

    #[test]
    fn la_consola_arranca_de_la_foto_y_da_sonido() {
        let d = usf_que_suena("title=Prueba\ngame=Juego\nartist=Nadie\nlength=0:02\nfade=1\n");
        assert!(es_usf(&d));
        let mut c = Usf::abrir(&d, &|_| None).unwrap();
        assert_eq!((c.ficha().titulo.as_str(), c.ficha().sistema.as_str()), ("Prueba", "Nintendo 64"));
        assert_eq!(c.ficha().muestras, Some(3 * HZ as u64));
        let mut todo = vec![0i16; HZ as usize * 2 * 4];
        let pares = c.tocar(&mut todo);
        assert_eq!(pares, 3 * HZ as usize);
        // Un segundo de en medio: 479 Hz por los dos lados, la derecha a
        // la mitad.
        let s = &todo[HZ as usize * 2..HZ as usize * 4];
        let ciclos = s.chunks(2).map(|p| p[0]).collect::<Vec<_>>().windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
        assert!((470..=490).contains(&ciclos), "{ciclos}");
        let pico = |lado: usize| s.chunks(2).map(|p| p[lado].unsigned_abs()).max().unwrap();
        assert_eq!((pico(0), pico(1)), (16000, 8000));
        assert_eq!(c.consola().unwrap().m.hz, 22047);
        // El fundido del final.
        assert!(todo[(pares - 500) * 2..pares * 2].iter().all(|v| v.unsigned_abs() < 400));
        // Volver a empezar da lo mismo.
        c.reiniciar();
        let mut otra = vec![0i16; 20000];
        c.tocar(&mut otra);
        assert_eq!(&otra[..], &todo[..20000]);
    }

    #[test]
    fn el_cartucho_se_lee_y_el_miniusf_pide_el_juego() {
        // El programa trae 16 bytes del cartucho (de 0x10001000) a
        // 0x80003000 y espera.
        let programa = [lui(8, 0xA460), ori(9, 0, 0x3000), sw(9, 8, 0), lui(9, 0x1000), ori(9, 9, 0x1000), sw(9, 8, 4), ori(9, 0, 15), sw(9, 8, 0xC), AQUI, 0];
        let f = foto(&programa, &[]);
        // En el fichero, el cartucho va con cada cuatro bytes del reves.
        let cartucho = [4u8, 3, 2, 1, 8, 7, 6, 5, 12, 11, 10, 9, 16, 15, 14, 13];
        let comun = usf(&f, Some((0x1000, &cartucho)), "");
        // El mini cambia una palabra de la memoria (en la foto).
        let mut mini = b"PSF\x21".to_vec();
        let mut zona = 0u32.to_le_bytes().to_vec();
        zona.extend(b"SR64");
        zona.extend(4u32.to_le_bytes());
        zona.extend((0x75Cu32 + 0x4000).to_le_bytes());
        zona.extend(0x1234_5678u32.to_le_bytes());
        zona.extend(0u32.to_le_bytes());
        mini.extend((zona.len() as u32).to_le_bytes());
        mini.extend([0u8; 8]);
        mini.extend(zona);
        mini.extend(b"[TAG]_lib=juego.usflib\ntitle=Mini\n");
        let sin = Usf::abrir(&mini, &|_| None);
        assert!(matches!(sin, Err(Fallo::Roto(ref m)) if m.contains("juego.usflib")));
        let mut c = Usf::abrir(&mini, &|n| (n == "juego.usflib").then(|| comun.clone())).unwrap();
        assert_eq!(c.ficha().titulo, "Mini");
        let mut consola = c.montar().unwrap();
        consola.producir(100_000);
        assert_eq!(&consola.m.ram[0x3000..0x3010], &(1..=16).collect::<Vec<u8>>()[..]);
        assert_eq!(consola.m.leer32(0x4000), 0x1234_5678);
        // Y avisa cuando acaba de leer.
        assert_eq!(consola.m.mi[2] & INT_PI, INT_PI);
    }

    #[test]
    fn aviso_dp_antes_del_sp() {
        let mut f = foto(&[AQUI, 0], &[]);
        poner32(&mut f, 0x75C + 0x40_0000 + 0xFC0, 1);
        let mut c = Consola64::de_foto(&f, &[], false, false).unwrap();
        c.m.sp[4] = 0x40;
        c.m.tarea();
        c.m.vencidos();
        assert_eq!(c.m.mi[2] & (INT_DP | INT_SP), INT_DP);
        c.m.ciclos += 1000;
        c.m.vencidos();
        assert_ne!(c.m.mi[2] & INT_SP, 0);
    }

    #[test]
    fn el_rsp_corre_la_tarea_y_avisa() {
        // El programa del RSP (en su memoria de programa): escribe un
        // numero en sus datos y para. La CPU lo arranca y espera.
        let programa = [
            lui(8, 0xA404),
            // Quita el paro y pide interrupcion al parar: bits 0 y 8.
            ori(9, 0, 0x101),
            sw(9, 8, 0x10),
            AQUI,
            0,
        ];
        let mut f = foto(&programa, &[]);
        let sp_mem = 0x75C + 0x40_0000;
        // El tipo de tarea (2, sonido) en 0xFC0 de los datos.
        poner32(&mut f, sp_mem + 0xFC0, 2);
        // ori r1 = 0x77; sw r1 en 0x20; break.
        for (k, w) in [(13u32 << 26) | (1 << 16) | 0x77, (43 << 26) | (1 << 16) | 0x20, 13].iter().enumerate() {
            poner32(&mut f, sp_mem + 0x1000 + k * 4, *w);
        }
        let mut c = Consola64::de_foto(&f, &[], false, false).unwrap();
        c.producir(3000);
        assert_eq!(be32(&c.m.rsp.mem, 0x20), 0x77);
        assert_eq!(c.m.tareas, 1);
        // El aviso llega un poco despues, y el RSP queda parado y con la
        // marca de tarea hecha.
        assert_eq!(c.m.mi[2] & INT_SP, 0);
        c.producir(3000);
        assert_eq!(c.m.mi[2] & INT_SP, INT_SP);
        assert_eq!(c.m.sp[4] & 0x203, 0x203);
    }

    /// Para mirar un USF de verdad: `USF=ruta cargo test --release -p
    /// wtune-core mirar_usf -- --ignored --nocapture` (con `SEGUNDOS` y
    /// `WAV` si se quiere).
    #[test]
    #[ignore]
    fn mirar_usf() {
        let ruta = std::path::PathBuf::from(std::env::var("USF").unwrap());
        let d = std::fs::read(&ruta).unwrap();
        let carpeta = ruta.parent().unwrap().to_path_buf();
        let mut c = Usf::abrir(&d, &|n| std::fs::read(carpeta.join(n)).ok()).unwrap();
        let segundos: usize = std::env::var("SEGUNDOS").ok().and_then(|s| s.parse().ok()).unwrap_or(20);
        let mut todo = vec![0i16; HZ as usize * 2 * segundos];
        let t = std::time::Instant::now();
        let pares = c.tocar(&mut todo);
        let tardo = t.elapsed().as_secs_f64();
        eprintln!("MIRA {:?}", c.ficha());
        if let Some(k) = c.consola() {
            eprintln!("MIRA {} Hz; pc {:08X}; rarezas CPU {} RSP {}; {} tareas, {} instrucciones del RSP; {} ciclos ({} saltados)", k.m.hz, k.cpu.pc, k.cpu.rarezas, k.m.rsp.rarezas, k.m.tareas, k.m.instrucciones_rsp, k.m.ciclos, k.m.saltados);
            eprintln!("MIRA MI {:x}/{:x} estado {:08x} causa {:08x} SP {:x} AI {:x?}", k.m.mi[2], k.m.mi[3], k.cpu.cp0[12], k.cpu.cp0[13], k.m.sp[4], &k.m.ai[..6]);
        }
        if std::env::var("TRAZA").is_ok() {
            if let Some(k) = c.consola() {
                let mut vistos = std::collections::BTreeMap::new();
                for _ in 0..200_000 {
                    *vistos.entry(k.cpu.pc).or_insert(0u32) += 1;
                    k.cpu.paso(&mut k.m);
                }
                for (pc, n) in vistos.iter().filter(|(_, n)| **n > 300) {
                    eprintln!("MIRA   {pc:08X} x{n}: {:08X}", k.m.leer32(pc & 0x1FFF_FFFF));
                }
            }
        }
        eprintln!("MIRA {pares} pares en {tardo:.2} s ({:.1}x)", pares as f64 / HZ as f64 / tardo);
        for s in 0..segundos.min(pares / HZ as usize) {
            if std::env::var("CORTO").is_ok() {
                continue;
            }
            let t = &todo[s * HZ as usize * 2..(s + 1) * HZ as usize * 2];
            let pico = t.iter().map(|v| v.unsigned_abs()).max().unwrap();
            let rms = (t.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / t.len() as f64).sqrt();
            eprintln!("MIRA s{s:02}: pico {pico:5} rms {rms:7.1}");
        }
        eprintln!("MIRA pico total {}", todo[..pares * 2].iter().map(|v| v.unsigned_abs()).max().unwrap_or(0));
        if let Ok(wav) = std::env::var("WAV") {
            let mut f = Vec::new();
            let bytes = (pares * 4) as u32;
            f.extend(b"RIFF");
            f.extend((36 + bytes).to_le_bytes());
            f.extend(b"WAVEfmt ");
            f.extend(16u32.to_le_bytes());
            f.extend(1u16.to_le_bytes());
            f.extend(2u16.to_le_bytes());
            f.extend(HZ.to_le_bytes());
            f.extend((HZ * 4).to_le_bytes());
            f.extend(4u16.to_le_bytes());
            f.extend(16u16.to_le_bytes());
            f.extend(b"data");
            f.extend(bytes.to_le_bytes());
            for v in &todo[..pares * 2] {
                f.extend(v.to_le_bytes());
            }
            std::fs::write(wav, f).unwrap();
        }
    }

    #[test]
    fn una_foto_rota_se_dice() {
        let f = foto(&[AQUI, 0], &[]);
        let mut mala = f.clone();
        mala[0] = 0;
        let d = usf(&mala, None, "");
        // La marca va en el primer trozo: sin ella no hay foto.
        let mut c = Usf::abrir(&d, &|_| None).unwrap();
        let mut m = vec![0i16; 100];
        assert_eq!(c.tocar(&mut m), 0);
        // Un programa que no da sonido nunca: se corta.
        let d = usf(&f, None, "");
        let mut c = Usf::abrir(&d, &|_| None).unwrap();
        assert_eq!(c.tocar(&mut m), 0);
        // Y los ficheros cortados no tiran nada.
        for corte in [20, 40, 100, 5000] {
            let mut cortado = d[..corte.min(d.len())].to_vec();
            let largo = (cortado.len() as u32 - 16).to_le_bytes();
            cortado[4..8].copy_from_slice(&largo);
            if let Ok(mut c) = Usf::abrir(&cortado, &|_| None) {
                c.tocar(&mut m);
            }
        }
    }
}
