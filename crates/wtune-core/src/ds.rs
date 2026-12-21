//! La Nintendo DS alrededor de sus dos procesadores, lo justo para que un
//! 2SF suene: la memoria de cada uno, las interrupciones, los
//! temporizadores, la cola de mensajes entre los dos, las lecturas del
//! cartucho, las copias por DMA, el divisor, y su BIOS hecha a mano (no
//! hace falta ningun fichero de BIOS). De la pantalla solo se lleva la
//! cuenta de lineas, que es el reloj de todo lo demas.
//!
//! Sigue a vio2sf en como reparte el tiempo: los procesadores corren media
//! linea de pantalla cada uno, y los temporizadores se miran una vez por
//! linea. Donde vio2sf se aparta de la consola de verdad (los
//! temporizadores pierden el resto al desbordar, la cola de mensajes) se
//! hace como la consola.

use std::collections::VecDeque;

use crate::arm::{Arm, BusArm, Evento, MODO_IRQ, MODO_SVC, MODO_SYS, THUMB};
use crate::ds_spu::Spu;
use crate::nds::Cartucho;
use crate::HZ;

/// Los ciclos de una linea de pantalla (a 67 MHz): la parte que se ve y la
/// que no.
const MEDIA_VISTA: i64 = 256 * 12;
const MEDIA_OCULTA: i64 = 99 * 12;
/// Lo que mide una linea en el reloj del sonido, y ese reloj.
const LINEA_SONIDO: u64 = 6 * (99 + 256);
const RELOJ_SONIDO: u64 = 33_509_300;
/// Lo que cuesta una instruccion de cada procesador, en ciclos de 67 MHz.
/// Es una media: vio2sf cuenta cada instruccion por separado.
const COSTE: [i64; 2] = [3, 6];
const CASCADA: u32 = 0xFFFF;

#[derive(Clone, Copy, Default)]
struct Temporizador {
    recarga: u16,
    contador: u16,
    control: u16,
    /// Cuantos bits de ciclo hacen una cuenta, o CASCADA.
    modo: u32,
    desde: i64,
    desbordo: bool,
}

#[derive(Clone, Copy, Default)]
struct Dma {
    cuando: u32,
    activa: bool,
    fin: i64,
}

/// Lo que cada procesador tiene para si.
struct Nucleo {
    ime: u32,
    ie: u32,
    if_: u32,
    reg: Vec<u8>,
    t: [Temporizador; 4],
    dma: [Dma; 4],
    tarjeta_dir: u32,
    tarjeta_quedan: u32,
    tarjeta_rom: bool,
    /// Lo que pide pararse hasta la proxima interrupcion.
    parar: bool,
}

pub struct Memoria {
    principal: Vec<u8>,
    compartida: Vec<u8>,
    itcm: Vec<u8>,
    dtcm: Vec<u8>,
    dtcm_base: u32,
    bios9: Vec<u8>,
    bios7: Vec<u8>,
    wram7: Vec<u8>,
    wifi7: Vec<u8>,
    vram: Vec<u8>,
    paleta: Vec<u8>,
    oam: Vec<u8>,
    cart_ram: Vec<u8>,
    rom: Vec<u8>,
}

impl Memoria {
    /// El trozo de memoria (que no sea de registros) de una direccion, y
    /// donde cae dentro.
    #[inline]
    fn trozo(&mut self, cual: usize, dir: u32) -> Option<(&mut Vec<u8>, usize)> {
        let d = dir as usize;
        if cual == 0 {
            if dir & !0x3FFF == self.dtcm_base {
                return Some((&mut self.dtcm, d & 0x3FFF));
            }
            match dir >> 24 {
                0x00 | 0x01 => Some((&mut self.itcm, d & 0x7FFF)),
                0x02 => Some((&mut self.principal, d & 0x3F_FFFF)),
                0x03 => Some((&mut self.compartida, d & 0x7FFF)),
                0x05 => Some((&mut self.paleta, d & 0x7FF)),
                0x06 => Some((&mut self.vram, d & 0x1F_FFFF)),
                0x07 => Some((&mut self.oam, d & 0x7FF)),
                0x0A => Some((&mut self.cart_ram, d & 0xFFFF)),
                0xFF => Some((&mut self.bios9, d & 0x7FFF)),
                _ => None,
            }
        } else {
            match dir >> 24 {
                0x00 => Some((&mut self.bios7, d & 0x3FFF)),
                0x02 => Some((&mut self.principal, d & 0x3F_FFFF)),
                0x03 if dir < 0x0380_0000 => Some((&mut self.compartida, d & 0x7FFF)),
                0x03 => Some((&mut self.wram7, d & 0xFFFF)),
                0x04 if dir >= 0x0480_0000 => Some((&mut self.wifi7, d & 0xFFFF)),
                0x06 => Some((&mut self.vram, d & 0x3_FFFF)),
                0x0A => Some((&mut self.cart_ram, d & 0xFFFF)),
                _ => None,
            }
        }
    }

    /// Un byte como lo ve el procesador de sonido, sin tocar nada: de aqui
    /// saca el chip de sonido sus muestras.
    fn ver7(&self, dir: u32) -> u8 {
        let d = dir as usize;
        match dir >> 24 {
            0x02 => self.principal[d & 0x3F_FFFF],
            0x03 if dir < 0x0380_0000 => self.compartida[d & 0x7FFF],
            0x03 => self.wram7[d & 0xFFFF],
            0x00 => self.bios7[d & 0x3FFF],
            0x06 => self.vram[d & 0x3_FFFF],
            _ => 0,
        }
    }
}

pub struct Maquina {
    pub mem: Memoria,
    n: [Nucleo; 2],
    /// Los mensajes que cada procesador tiene por leer.
    colas: [VecDeque<u32>; 2],
    cola_error: [bool; 2],
    pub spu: Spu,
    ciclos: i64,
    linea: u32,
    control_cp15: u32,
    reg_dtcm: u32,
    reg_itcm: u32,
    /// Avisos de cosas que no se saben hacer.
    pub rarezas: u32,
    pub llamadas: [u64; 2],
    /// Para diagnosticar: cuantas veces se pide cada llamada al sistema, y
    /// (si se enciende) cuantas se lee y se escribe cada registro.
    pub por_llamada: [[u64; 32]; 2],
    pub espia: bool,
    pub registros: std::collections::BTreeMap<(usize, bool, u32), (u64, u32)>,
}

fn le16(v: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([v[i], v[i + 1]])
}
fn le32(v: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([v[i], v[i + 1], v[i + 2], v[i + 3]])
}
fn pon16(v: &mut [u8], i: usize, x: u16) {
    v[i..i + 2].copy_from_slice(&x.to_le_bytes());
}
fn pon32(v: &mut [u8], i: usize, x: u32) {
    v[i..i + 4].copy_from_slice(&x.to_le_bytes());
}

impl Nucleo {
    fn nuevo() -> Nucleo {
        Nucleo { ime: 0, ie: 0, if_: 0, reg: vec![0; 0x2000], t: [Temporizador::default(); 4], dma: [Dma::default(); 4], tarjeta_dir: 0, tarjeta_quedan: 0, tarjeta_rom: false, parar: false }
    }
}

impl Maquina {
    pub fn nueva(rom: Vec<u8>) -> Maquina {
        let mem = Memoria {
            principal: vec![0; 4 << 20],
            compartida: vec![0; 0x8000],
            itcm: vec![0; 0x8000],
            dtcm: vec![0; 0x4000],
            dtcm_base: 0x0080_0000,
            bios9: vec![0; 0x8000],
            bios7: vec![0; 0x4000],
            wram7: vec![0; 0x1_0000],
            wifi7: vec![0; 0x1_0000],
            vram: vec![0; 2 << 20],
            paleta: vec![0; 0x800],
            oam: vec![0; 0x800],
            cart_ram: vec![0; 0x1_0000],
            rom,
        };
        Maquina { mem, n: [Nucleo::nuevo(), Nucleo::nuevo()], colas: [VecDeque::new(), VecDeque::new()], cola_error: [false; 2], spu: Spu::nuevo(), ciclos: 0, linea: 0, control_cp15: 0x2078, reg_dtcm: 0x0080_000A, reg_itcm: 0x0C, rarezas: 0, llamadas: [0; 2], por_llamada: [[0; 32]; 2], espia: false, registros: Default::default() }
    }

    fn pedir(&mut self, cual: usize, bit: u32) {
        self.n[cual].if_ |= 1 << bit;
    }

    // ---- La memoria ----

    pub fn leer8(&mut self, cual: usize, dir: u32) -> u8 {
        match self.mem.trozo(cual, dir) {
            Some((v, i)) => v[i],
            None if dir >> 24 == 4 => {
                // Los registros que al leerlos cambian algo no se leen a trozos.
                if dir & 0x00F0_0000 != 0 {
                    return 0;
                }
                (self.io_leer(cual, dir & !3) >> ((dir & 3) * 8)) as u8
            }
            None => self.nada(dir) as u8,
        }
    }

    pub fn leer16(&mut self, cual: usize, dir: u32) -> u16 {
        let dir = dir & !1;
        match self.mem.trozo(cual, dir) {
            Some((v, i)) => le16(v, i),
            None if dir >> 24 == 4 => (self.io_leer(cual, dir & !3) >> ((dir & 2) * 8)) as u16,
            None => self.nada(dir) as u16,
        }
    }

    pub fn leer32(&mut self, cual: usize, dir: u32) -> u32 {
        let dir = dir & !3;
        match self.mem.trozo(cual, dir) {
            Some((v, i)) => le32(v, i),
            None if dir >> 24 == 4 => self.io_leer(cual, dir),
            None => self.nada(dir),
        }
    }

    /// Lo que se lee donde no hay nada: en la ranura de cartuchos de GBA,
    /// todo unos.
    fn nada(&self, dir: u32) -> u32 {
        if matches!(dir >> 24, 8 | 9) {
            0xFFFF_FFFF
        } else {
            0
        }
    }

    pub fn escribir8(&mut self, cual: usize, dir: u32, v: u8) {
        match self.mem.trozo(cual, dir) {
            Some((m, i)) => m[i] = v,
            None if dir >> 24 == 4 => self.io_escribir(cual, dir, v as u32, 1),
            None => {}
        }
    }

    pub fn escribir16(&mut self, cual: usize, dir: u32, v: u16) {
        let dir = dir & !1;
        match self.mem.trozo(cual, dir) {
            Some((m, i)) => pon16(m, i, v),
            None if dir >> 24 == 4 => self.io_escribir(cual, dir, v as u32, 2),
            None => {}
        }
    }

    pub fn escribir32(&mut self, cual: usize, dir: u32, v: u32) {
        let dir = dir & !3;
        match self.mem.trozo(cual, dir) {
            Some((m, i)) => pon32(m, i, v),
            None if dir >> 24 == 4 => self.io_escribir(cual, dir, v, 4),
            None => {}
        }
    }

    // ---- Los registros ----

    /// El estado de la cola de mensajes, como lo ve un procesador.
    fn cola_estado(&self, cual: usize) -> u32 {
        let otro = cual ^ 1;
        let guardado = le16(&self.n[cual].reg, 0x184) as u32 & 0x8404;
        let (envio, recibo) = (self.colas[otro].len(), self.colas[cual].len());
        guardado | (envio == 0) as u32 | (((envio >= 16) as u32) << 1) | (((recibo == 0) as u32) << 8) | (((recibo >= 16) as u32) << 9) | ((self.cola_error[cual] as u32) << 14)
    }

    /// Lee un registro entero (de 32 bits, direccion alineada).
    fn io_leer(&mut self, cual: usize, dir: u32) -> u32 {
        let v = self.io_leer_de_verdad(cual, dir);
        if self.espia {
            let e = self.registros.entry((cual, false, dir)).or_default();
            *e = (e.0 + 1, v);
        }
        v
    }

    fn io_leer_de_verdad(&mut self, cual: usize, dir: u32) -> u32 {
        let r = (dir & 0x00FF_FFFF) as usize;
        match dir {
            0x0400_0208 => self.n[cual].ime,
            0x0400_0210 => self.n[cual].ie,
            0x0400_0214 => self.n[cual].if_,
            0x0400_0100 | 0x0400_0104 | 0x0400_0108 | 0x0400_010C => {
                let t = &self.n[cual].t[(r >> 2) & 3];
                t.contador as u32 | ((t.control as u32) << 16)
            }
            0x0400_0184 => self.cola_estado(cual),
            0x0410_0000 => {
                // Leer un mensaje.
                if le16(&self.n[cual].reg, 0x184) & 0x8000 == 0 {
                    return 0;
                }
                match self.colas[cual].pop_front() {
                    Some(v) => {
                        let otro = cual ^ 1;
                        if self.colas[cual].is_empty() && le16(&self.n[otro].reg, 0x184) & 4 != 0 {
                            self.pedir(otro, 17);
                        }
                        v
                    }
                    None => {
                        self.cola_error[cual] = true;
                        0
                    }
                }
            }
            0x0410_0010 => self.tarjeta_leer(cual),
            0x0400_0300 => 1 | (le32(&self.n[cual].reg, 0x300) & !0xFF),
            _ if cual == 1 && (0x400..0x520).contains(&r) => le32(&self.spu.reg, r - 0x400),
            _ if r < 0x2000 => le32(&self.n[cual].reg, r),
            _ => 0,
        }
    }

    /// Una palabra del cartucho, de la lectura en marcha.
    fn tarjeta_leer(&mut self, cual: usize) -> u32 {
        let n = &mut self.n[cual];
        if n.tarjeta_quedan == 0 {
            return 0;
        }
        let v = if n.tarjeta_rom {
            let en = n.tarjeta_dir as usize;
            if en + 4 <= self.mem.rom.len() {
                le32(&self.mem.rom, en)
            } else {
                0xFFFF_FFFF
            }
        } else {
            n.tarjeta_dir
        };
        if n.tarjeta_rom {
            n.tarjeta_dir = n.tarjeta_dir.wrapping_add(4);
        }
        n.tarjeta_quedan -= 1;
        if n.tarjeta_quedan == 0 {
            // Se acabo: ni datos listos ni ocupada; y se avisa si se pidio.
            let c = le32(&n.reg, 0x1A4) & !0x8080_0000;
            pon32(&mut n.reg, 0x1A4, c);
            if le16(&n.reg, 0x1A0) & 0x4000 != 0 {
                self.pedir(cual, 19);
            }
        }
        v
    }

    /// Escribe en los registros `bytes` bytes (1, 2 o 4) a partir de `dir`.
    fn io_escribir(&mut self, cual: usize, dir: u32, valor: u32, bytes: u32) {
        if self.espia {
            let e = self.registros.entry((cual, true, dir)).or_default();
            *e = (e.0 + 1, valor);
        }
        let r = (dir & 0x00FF_FFFF) as usize;
        let cubre = |a: usize, b: usize| r < b && r + bytes as usize > a;
        // Lo que queda en un registro de 32 bits que empieza en `base`.
        let mezcla = |viejo: u32, base: usize| -> u32 {
            let mut v = viejo;
            for k in 0..bytes as usize {
                let en = (r + k).wrapping_sub(base);
                if en < 4 {
                    v = (v & !(0xFF << (en * 8))) | (((valor >> (k * 8)) & 0xFF) << (en * 8));
                }
            }
            v
        };
        if cual == 1 && cubre(0x400, 0x520) {
            let Maquina { mem, spu, .. } = self;
            for k in 0..bytes {
                spu.escribir(r as u32 + k, (valor >> (k * 8)) as u8, &|d| mem.ver7(d));
            }
            return;
        }
        if r >= 0x2000 {
            return;
        }
        // Los que no se guardan tal cual.
        if cubre(0x214, 0x218) {
            // Las interrupciones se dan por atendidas escribiendo un uno.
            self.n[cual].if_ &= !mezcla(0, 0x214);
            return;
        }
        if cubre(0x180, 0x184) {
            // Las cuatro lineas de aviso al otro procesador.
            let otro = cual ^ 1;
            let mio = mezcla(le32(&self.n[cual].reg, 0x180), 0x180);
            let suyo = le32(&self.n[otro].reg, 0x180);
            pon32(&mut self.n[cual].reg, 0x180, (mio & 0x4F00) | ((suyo >> 8) & 15));
            pon32(&mut self.n[otro].reg, 0x180, (suyo & 0x4F00) | ((mio >> 8) & 15));
            if mio & 0x2000 != 0 && suyo & 0x4000 != 0 {
                self.pedir(otro, 16);
            }
            return;
        }
        if cubre(0x184, 0x188) {
            let antes = le16(&self.n[cual].reg, 0x184) as u32;
            let v = mezcla(antes, 0x184);
            let otro = cual ^ 1;
            if v & 8 != 0 {
                self.colas[otro].clear();
            }
            if v & 0x4000 != 0 {
                self.cola_error[cual] = false;
            }
            pon16(&mut self.n[cual].reg, 0x184, (v & 0x8404) as u16);
            if v & 4 != 0 && antes & 4 == 0 && self.colas[otro].is_empty() {
                self.pedir(cual, 17);
            }
            if v & 0x400 != 0 && antes & 0x400 == 0 && !self.colas[cual].is_empty() {
                self.pedir(cual, 18);
            }
            return;
        }
        if cubre(0x188, 0x18C) {
            // Mandar un mensaje.
            if le16(&self.n[cual].reg, 0x184) & 0x8000 == 0 {
                return;
            }
            let otro = cual ^ 1;
            if self.colas[otro].len() >= 16 {
                self.cola_error[cual] = true;
                return;
            }
            let estaba_vacia = self.colas[otro].is_empty();
            self.colas[otro].push_back(valor);
            if estaba_vacia && le16(&self.n[otro].reg, 0x184) & 0x400 != 0 {
                self.pedir(otro, 18);
            }
            return;
        }
        if cubre(0x004, 0x008) {
            // Del estado de la pantalla solo se escribe lo que se pide; la
            // linea por la que va no se toca.
            let antes = le32(&self.n[cual].reg, 4);
            let v = mezcla(antes, 4);
            pon32(&mut self.n[cual].reg, 4, (antes & 0xFFFF_0007) | (v & 0xFFF8));
            return;
        }
        // Los demas se guardan, y luego se mira si hay algo que hacer.
        for k in 0..bytes as usize {
            self.n[cual].reg[r + k] = (valor >> (k * 8)) as u8;
        }
        if cubre(0x208, 0x209) {
            self.n[cual].ime = self.n[cual].reg[0x208] as u32 & 1;
        }
        if cubre(0x210, 0x214) {
            self.n[cual].ie = le32(&self.n[cual].reg, 0x210);
        }
        if cubre(0x100, 0x110) {
            for t in 0..4 {
                let base = 0x100 + t * 4;
                if cubre(base, base + 2) {
                    self.n[cual].t[t].recarga = le16(&self.n[cual].reg, base);
                }
                if cubre(base + 2, base + 4) {
                    let control = le16(&self.n[cual].reg, base + 2);
                    let ciclos = self.ciclos;
                    let x = &mut self.n[cual].t[t];
                    if control & 0x80 != 0 && x.control & 0x80 == 0 {
                        x.contador = x.recarga;
                        x.desde = ciclos;
                    }
                    x.control = control;
                    // El reloj de los temporizadores va a la mitad.
                    x.modo = if control & 4 != 0 { CASCADA } else { [1, 7, 9, 11][(control & 3) as usize] };
                }
            }
        }
        if cubre(0x0B0, 0x0E0) {
            for canal in 0..4 {
                let base = 0xB0 + canal * 12;
                if cubre(base + 11, base + 12) {
                    let c = le32(&self.n[cual].reg, base + 8);
                    self.n[cual].dma[canal].cuando = if cual == 0 { (c >> 27) & 7 } else { (c >> 28) & 3 };
                    if c & 0x8000_0000 != 0 && self.n[cual].dma[canal].cuando == 0 {
                        self.dma(cual, canal);
                    }
                }
            }
        }
        if cubre(0x1A7, 0x1A8) {
            self.tarjeta_orden(cual);
        }
        if cual == 0 && cubre(0x280, 0x2C0) {
            self.cuentas();
        }
        if cual == 1 && cubre(0x301, 0x302) && self.n[1].reg[0x301] & 0xC0 == 0x80 {
            self.n[1].parar = true;
        }
    }

    /// Una orden al cartucho: leer datos, o decir que chip es.
    fn tarjeta_orden(&mut self, cual: usize) {
        let control = le32(&self.n[cual].reg, 0x1A4);
        if control & 0x8000_0000 == 0 {
            return;
        }
        let orden = self.n[cual].reg[0x1A8];
        // Cuanto se va a leer, en palabras.
        let palabras = match (control >> 24) & 7 {
            0 => 0,
            7 => 1,
            k => 0x40u32 << k,
        };
        let n = &mut self.n[cual];
        n.tarjeta_quedan = palabras;
        match orden {
            0xB7 => {
                n.tarjeta_rom = true;
                n.tarjeta_dir = u32::from_be_bytes([n.reg[0x1A9], n.reg[0x1AA], n.reg[0x1AB], n.reg[0x1AC]]);
            }
            0xB8 | 0x90 => {
                // Que chip es. Los juegos lo comparan con el que apunto la
                // consola al arrancar (y si no coincide dan el cartucho
                // por sacado y se apagan): aqui, como en vio2sf, los dos
                // son cero.
                n.tarjeta_rom = false;
                n.tarjeta_dir = 0;
            }
            _ => {
                n.tarjeta_rom = false;
                n.tarjeta_dir = 0xFFFF_FFFF;
            }
        }
        if palabras == 0 {
            pon32(&mut n.reg, 0x1A4, control & !0x8080_0000);
            if le16(&n.reg, 0x1A0) & 0x4000 != 0 {
                self.pedir(cual, 19);
            }
            return;
        }
        pon32(&mut n.reg, 0x1A4, control | 0x0080_0000);
        // Las copias que esperaban al cartucho.
        let espera = if cual == 0 { 5 } else { 2 };
        for canal in 0..4 {
            if self.n[cual].dma[canal].cuando == espera && le32(&self.n[cual].reg, 0xB8 + canal * 12) & 0x8000_0000 != 0 {
                self.dma(cual, canal);
                break;
            }
        }
    }

    /// Una copia por DMA, entera y de golpe (como vio2sf). El aviso de que
    /// ha acabado llega despues, lo que tardaria.
    fn dma(&mut self, cual: usize, canal: usize) {
        let base = 0xB0 + canal * 12;
        let (mut src, mut dst, control) = (le32(&self.n[cual].reg, base), le32(&self.n[cual].reg, base + 4), le32(&self.n[cual].reg, base + 8));
        let cuando = self.n[cual].dma[canal].cuando;
        let del_cartucho = cuando == if cual == 0 { 5 } else { 2 };
        let mut cuantas = control & if cual == 0 { 0x1F_FFFF } else { 0xFFFF };
        if cuantas == 0 {
            cuantas = if cual == 0 { 0x20_0000 } else { 0x1_0000 };
        }
        if del_cartucho {
            cuantas = self.n[cual].tarjeta_quedan;
        }
        let ancha = control & (1 << 26) != 0;
        let lado = if ancha { 4u32 } else { 2 };
        let paso = |modo: u32| match modo {
            1 => lado.wrapping_neg(),
            2 => 0,
            _ => lado,
        };
        let (paso_dst, paso_src) = (paso((control >> 21) & 3), paso((control >> 23) & 3));
        for _ in 0..cuantas {
            if ancha {
                let v = self.leer32(cual, src);
                self.escribir32(cual, dst, v);
            } else {
                let v = self.leer16(cual, src);
                self.escribir16(cual, dst, v);
            }
            src = src.wrapping_add(paso_src);
            dst = dst.wrapping_add(paso_dst);
        }
        let d = &mut self.n[cual].dma[canal];
        d.activa = true;
        d.fin = self.ciclos + cuantas as i64;
        if control & (1 << 25) == 0 {
            d.cuando = 0;
        }
    }

    /// El divisor y la raiz cuadrada del procesador principal.
    fn cuentas(&mut self) {
        let reg = &mut self.n[0].reg;
        let le64 = |reg: &[u8], i: usize| le32(reg, i) as u64 | ((le32(reg, i + 4) as u64) << 32);
        let modo = le16(reg, 0x280) & 3;
        let (num, den) = match modo {
            0 => (le32(reg, 0x290) as i32 as i64, le32(reg, 0x298) as i32 as i64),
            1 => (le64(reg, 0x290) as i64, le32(reg, 0x298) as i32 as i64),
            _ => (le64(reg, 0x290) as i64, le64(reg, 0x298) as i64),
        };
        let (cociente, resto) = if den == 0 { (if num < 0 { 1 } else { -1 }, num) } else { (num.wrapping_div(den), num.wrapping_rem(den)) };
        let cero = le64(reg, 0x298) == 0;
        let c = (le16(reg, 0x280) & !0xC000) | ((cero as u16) << 14);
        pon16(reg, 0x280, c);
        pon32(reg, 0x2A0, cociente as u32);
        pon32(reg, 0x2A4, (cociente >> 32) as u32);
        pon32(reg, 0x2A8, resto as u32);
        pon32(reg, 0x2AC, (resto >> 32) as u32);
        let de = if le16(reg, 0x2B0) & 1 != 0 { le64(reg, 0x2B8) } else { le32(reg, 0x2B8) as u64 };
        pon32(reg, 0x2B4, raiz(de) as u32);
    }

    // ---- El tiempo ----

    /// Lo que pasa al acabar la parte visible de una linea: se cuenta, se
    /// avisa del final de la pantalla y se miran los temporizadores.
    fn fin_de_linea(&mut self) {
        self.linea += 1;
        if self.linea == 263 {
            self.linea = 0;
        }
        for cual in 0..2 {
            let mut e = le16(&self.n[cual].reg, 4) & !3;
            if self.linea == 192 {
                e |= 1;
                if e & 8 != 0 {
                    self.pedir(cual, 0);
                }
            } else if self.linea == 0 {
                e &= !1;
            } else {
                e |= le16(&self.n[cual].reg, 4) & 1;
            }
            let espera = ((e >> 8) | ((e << 1) & 0x100)) as u32;
            if self.linea == espera {
                e |= 4;
                if e & 0x20 != 0 {
                    self.pedir(cual, 2);
                }
            } else {
                e &= !4;
            }
            pon16(&mut self.n[cual].reg, 4, e);
            pon16(&mut self.n[cual].reg, 6, self.linea as u16);
            if self.linea == 192 {
                for canal in 0..4 {
                    if self.n[cual].dma[canal].cuando == 1 && le32(&self.n[cual].reg, 0xB8 + canal * 12) & 0x8000_0000 != 0 {
                        self.dma(cual, canal);
                    }
                }
            }
            // Los temporizadores.
            let ciclos = self.ciclos;
            let mut pedidas = 0u32;
            let mut antes = false;
            for (k, t) in self.n[cual].t.iter_mut().enumerate() {
                t.desbordo = false;
                if t.control & 0x80 != 0 {
                    let cuentas = if t.modo == CASCADA {
                        antes as u64
                    } else {
                        let c = ((ciclos >> t.modo) - (t.desde >> t.modo)).max(0) as u64;
                        t.desde += (c as i64) << t.modo;
                        c
                    };
                    let total = t.contador as u64 + cuentas;
                    if total > 0xFFFF {
                        // Al desbordar vuelve a su recarga, sin perder lo
                        // que sobraba.
                        let periodo = 0x10000 - t.recarga as u64;
                        t.contador = (t.recarga as u64 + (total - 0x10000) % periodo) as u16;
                        t.desbordo = true;
                        if t.control & 0x40 != 0 {
                            pedidas |= 1 << (3 + k);
                        }
                    } else {
                        t.contador = total as u16;
                    }
                }
                antes = t.desbordo;
            }
            self.n[cual].if_ |= pedidas;
            // Las copias que ya habrian acabado.
            for canal in 0..4 {
                if self.n[cual].dma[canal].activa && self.n[cual].dma[canal].fin <= ciclos {
                    self.n[cual].dma[canal].activa = false;
                    let en = 0xB8 + canal * 12;
                    let c = le32(&self.n[cual].reg, en);
                    if c & (1 << 25) == 0 {
                        pon32(&mut self.n[cual].reg, en, c & 0x7FFF_FFFF);
                    }
                    if c & (1 << 30) != 0 {
                        self.pedir(cual, 8 + canal as u32);
                    }
                }
            }
        }
    }

    /// El principio de la parte de la linea que no se ve.
    fn parte_oculta(&mut self) {
        for cual in 0..2 {
            let e = le16(&self.n[cual].reg, 4) | 2;
            pon16(&mut self.n[cual].reg, 4, e);
            if e & 0x10 != 0 {
                self.pedir(cual, 1);
            }
        }
    }

    // ---- La BIOS ----

    /// Donde guarda cada procesador las interrupciones que su programa ya
    /// ha atendido.
    fn marcas_de_irq(&self, cual: usize) -> u32 {
        if cual == 1 {
            0x0380_FFF8
        } else {
            (self.reg_dtcm & 0xFFFF_F000) + 0x3FF8
        }
    }

    /// Una llamada al sistema, hecha a mano. Devuelve lo que tarda de mas
    /// (en lo que cuesta un ciclo de ese procesador): los programas usan la
    /// de esperar para darle tiempo al otro procesador.
    fn bios(&mut self, cual: usize, cpu: &mut Arm, numero: u32) -> i64 {
        if numero & 0x1F == 3 {
            self.llamadas[cual] += 1;
            self.por_llamada[cual][3] += 1;
            return cpu.r[0] as i64 * 4;
        }
        self.bios_hacer(cual, cpu, numero);
        0
    }

    fn bios_hacer(&mut self, cual: usize, cpu: &mut Arm, numero: u32) {
        self.llamadas[cual] += 1;
        self.por_llamada[cual][(numero & 0x1F) as usize] += 1;
        match numero & 0x1F {
            // Esperar a una interrupcion de las que se digan (o al final
            // de la pantalla): si ya ha llegado, se sigue; si no, se para
            // y se vuelve a preguntar al despertar.
            4 | 5 => {
                let cuales = if numero & 0x1F == 5 { 1 } else { cpu.r[1] };
                let en = self.marcas_de_irq(cual);
                let hay = self.leer32(cual, en);
                if hay & cuales != 0 {
                    self.escribir32(cual, en, hay & !cuales);
                } else {
                    self.n[cual].ime = 1;
                    cpu.pc = cpu.pc.wrapping_sub(if cpu.cpsr & THUMB != 0 { 2 } else { 4 });
                    cpu.parado = true;
                }
            }
            6 => cpu.parado = true,
            7 if cual == 1 => cpu.parado = true,
            8 if cual == 1 => {
                let v = if cpu.r[0] != 0 { 0x200 } else { 0 };
                self.escribir32(1, 0x0400_0504, v);
            }
            9 => {
                let (num, den) = (cpu.r[0] as i32, cpu.r[1] as i32);
                if den != 0 {
                    let c = num.wrapping_div(den);
                    cpu.r[0] = c as u32;
                    cpu.r[1] = num.wrapping_rem(den) as u32;
                    cpu.r[3] = c.unsigned_abs();
                }
            }
            0x0B | 0x0C => {
                // Copiar o rellenar memoria.
                let ancha = numero & 0x1F == 0x0C || cpu.r[2] & (1 << 26) != 0;
                let rellena = cpu.r[2] & (1 << 24) != 0;
                let lado = if ancha { 4 } else { 2 };
                let (mut src, mut dst) = (cpu.r[0] & !(lado - 1), cpu.r[1] & !(lado - 1));
                for _ in 0..cpu.r[2] & 0x1F_FFFF {
                    if ancha {
                        let v = self.leer32(cual, src);
                        self.escribir32(cual, dst, v);
                    } else {
                        let v = self.leer16(cual, src);
                        self.escribir16(cual, dst, v);
                    }
                    if !rellena {
                        src = src.wrapping_add(lado);
                    }
                    dst = dst.wrapping_add(lado);
                }
            }
            0x0D => cpu.r[0] = raiz(cpu.r[0] as u64) as u32,
            0x0E => {
                let mut crc = cpu.r[0];
                for k in 0..cpu.r[2] {
                    crc ^= self.leer8(cual, cpu.r[1].wrapping_add(k)) as u32;
                    for j in 0..8 {
                        let sale = crc & 1 != 0;
                        crc >>= 1;
                        if sale {
                            crc ^= ([0xC0C1u32, 0xC181, 0xC301, 0xC601, 0xCC01, 0xD801, 0xF001, 0xA001][j]) << (7 - j);
                        }
                    }
                }
                cpu.r[0] = crc;
            }
            0x11 | 0x12 => {
                // Descomprimir LZ77.
                let (mut src, mut dst) = (cpu.r[0], cpu.r[1]);
                let mut quedan = self.leer32(cual, src) >> 8;
                src = src.wrapping_add(4);
                while quedan > 0 {
                    let marcas = self.leer8(cual, src);
                    src = src.wrapping_add(1);
                    for bit in (0..8).rev() {
                        if quedan == 0 {
                            break;
                        }
                        if marcas & (1 << bit) != 0 {
                            let (a, b) = (self.leer8(cual, src) as u32, self.leer8(cual, src.wrapping_add(1)) as u32);
                            src = src.wrapping_add(2);
                            let atras = (((a & 15) << 8) | b) + 1;
                            for _ in 0..((a >> 4) + 3).min(quedan) {
                                let v = self.leer8(cual, dst.wrapping_sub(atras));
                                self.escribir8(cual, dst, v);
                                dst = dst.wrapping_add(1);
                                quedan -= 1;
                            }
                        } else {
                            let v = self.leer8(cual, src);
                            src = src.wrapping_add(1);
                            self.escribir8(cual, dst, v);
                            dst = dst.wrapping_add(1);
                            quedan -= 1;
                        }
                    }
                }
            }
            0x14 | 0x15 => {
                // Descomprimir repeticiones.
                let (mut src, mut dst) = (cpu.r[0], cpu.r[1]);
                let mut quedan = self.leer32(cual, src) >> 8;
                src = src.wrapping_add(4);
                while quedan > 0 {
                    let marca = self.leer8(cual, src) as u32;
                    src = src.wrapping_add(1);
                    let repite = marca & 0x80 != 0;
                    let cuantos = ((marca & 0x7F) + if repite { 3 } else { 1 }).min(quedan);
                    for _ in 0..cuantos {
                        let v = self.leer8(cual, src);
                        if !repite {
                            src = src.wrapping_add(1);
                        }
                        self.escribir8(cual, dst, v);
                        dst = dst.wrapping_add(1);
                    }
                    if repite {
                        src = src.wrapping_add(1);
                    }
                    quedan -= cuantos;
                }
            }
            0x1A if cual == 1 => cpu.r[0] = tabla_seno(cpu.r[0]),
            0x1B if cual == 1 => cpu.r[0] = tabla_tono(cpu.r[0]),
            0x1C if cual == 1 => cpu.r[0] = tabla_volumen(cpu.r[0]),
            0x1F => {
                if cual == 1 && (cpu.r[2] == 0x80 || cpu.r[0] == 0x80) {
                    cpu.parado = true;
                }
            }
            0x10 | 0x13 | 0x16 | 0x18 => {
                self.rarezas += 1;
                crate::debug!("nds", "llamada al sistema {numero:#04X} del procesador {}: no se sabe hacer", if cual == 0 { "principal" } else { "de sonido" });
            }
            _ => {}
        }
    }
}

/// La raiz cuadrada entera.
fn raiz(v: u64) -> u64 {
    let mut r = ((v as f64).sqrt() as u64).min(0xFFFF_FFFF);
    while r * r > v {
        r -= 1;
    }
    while (r + 1).checked_mul(r + 1).is_some_and(|c| c <= v) {
        r += 1;
    }
    r
}

// Las tres tablas que la BIOS del procesador de sonido da a los programas.
// Son cuentas, asi que se calculan (salen iguales que las de la consola).

fn tabla_seno(i: u32) -> u32 {
    ((std::f64::consts::FRAC_PI_2 * (i & 63) as f64 / 64.0).sin() * 32767.0).round() as u32
}

fn tabla_tono(i: u32) -> u32 {
    ((2f64.powf((i % 768) as f64 / 768.0) - 1.0) * 65536.0).round() as u32
}

fn tabla_volumen(i: u32) -> u32 {
    let i = i.min(723);
    // Cuatro tramos, cada uno con su divisor aparte.
    let por = match i {
        0..=482 => 16.0,
        483..=602 => 4.0,
        603..=662 => 2.0,
        _ => 1.0,
    };
    if matches!(i, 602 | 662 | 722) {
        return 126;
    }
    ((128.0 * por * 10f64.powf((i as f64 - 723.0) / 200.0)).round() as u32).min(127)
}

/// Un procesador visto desde su lado de la memoria.
struct Vista<'a>(&'a mut Maquina, usize);

impl BusArm for Vista<'_> {
    #[inline]
    fn leer8(&mut self, d: u32) -> u8 {
        self.0.leer8(self.1, d)
    }
    #[inline]
    fn leer16(&mut self, d: u32) -> u16 {
        self.0.leer16(self.1, d)
    }
    #[inline]
    fn leer32(&mut self, d: u32) -> u32 {
        self.0.leer32(self.1, d)
    }
    #[inline]
    fn escribir8(&mut self, d: u32, v: u8) {
        self.0.escribir8(self.1, d, v)
    }
    #[inline]
    fn escribir16(&mut self, d: u32, v: u16) {
        self.0.escribir16(self.1, d, v)
    }
    #[inline]
    fn escribir32(&mut self, d: u32, v: u32) {
        self.0.escribir32(self.1, d, v)
    }
    fn cop_leer(&mut self, cn: u32, cm: u32, op2: u32) -> u32 {
        let m = &self.0;
        match (cn, cm, op2) {
            (0, 0, 1) => 0x0F0D_2112,
            (0, _, _) => 0x4105_9461,
            (1, 0, 0) => m.control_cp15,
            (9, 1, 0) => m.reg_dtcm,
            (9, 1, 1) => m.reg_itcm,
            _ => 0,
        }
    }
    fn cop_escribir(&mut self, cn: u32, cm: u32, op2: u32, v: u32) {
        let m = &mut *self.0;
        match (cn, cm, op2) {
            (1, 0, 0) => m.control_cp15 = v,
            (9, 1, 0) => {
                m.reg_dtcm = v;
                m.mem.dtcm_base = v & !0x3FFF;
            }
            (9, 1, 1) => m.reg_itcm = v,
            // Esperar a una interrupcion.
            (7, 0, 4) | (7, 8, 2) => m.n[0].parar = true,
            _ => {}
        }
    }
}

/// La consola: la maquina y sus dos procesadores.
pub struct Consola {
    pub m: Maquina,
    pub cpu: [Arm; 2],
    ciclo: [i64; 2],
    coste: [i64; 2],
    /// La cuenta que reparte las muestras entre las lineas.
    resto: u64,
    pub salida: VecDeque<(i16, i16)>,
}

impl Consola {
    /// Arranca un cartucho como lo deja la consola al encenderse: los dos
    /// programas copiados a su sitio y cada procesador en su entrada.
    /// `freno` es cuantas veces mas lento va cada uno (las etiquetas
    /// `_clockdown` de vio2sf), en potencias de dos.
    pub fn arrancar(c: &Cartucho, freno: [u32; 2]) -> Consola {
        let mut m = Maquina::nueva(c.rom.clone());
        for (cual, p) in [(0, c.arm9), (1, c.arm7)] {
            for k in (0..p.largo & !3).step_by(4) {
                let v = le32(&m.mem.rom, (p.en_rom + k) as usize);
                m.escribir32(cual, p.carga.wrapping_add(k), v);
            }
        }
        // Las teclas, sin pulsar; y la cabecera del cartucho, donde la deja
        // la consola.
        m.escribir16(0, 0x0400_0130, 0x3FF);
        m.escribir16(1, 0x0400_0130, 0x3FF);
        m.escribir8(1, 0x0400_0136, 0x43);
        for k in (0..0x200usize.min(m.mem.rom.len() & !3)).step_by(4) {
            let v = le32(&m.mem.rom, k);
            m.escribir32(0, 0x027F_FE00 + k as u32, v);
        }
        // Lo que hace la BIOS al llegar una interrupcion: llamar a la
        // rutina que el programa haya apuntado, y volver.
        for (dir, v) in [(0x00u32, 0xE25E_F002u32), (0x04, 0xEAFF_FFFE), (0x18, 0xEA00_0000), (0x20, 0xE92D_500F), (0x24, 0xE3A0_0301), (0x28, 0xE28F_E000), (0x2C, 0xE510_F004), (0x30, 0xE8BD_500F), (0x34, 0xE25E_F004)] {
            m.escribir32(1, dir, v);
        }
        for (dir, v) in [(0x18u32, 0xEA00_0000u32), (0x20, 0xE92D_500F), (0x24, 0xEE19_0F11), (0x28, 0xE1A0_0620), (0x2C, 0xE1A0_0600), (0x30, 0xE280_0C40), (0x34, 0xE28F_E000), (0x38, 0xE510_F004), (0x3C, 0xE8BD_500F), (0x40, 0xE25E_F004)] {
            m.escribir32(0, 0xFFFF_0000 + dir, v);
        }
        let mut cpu = [Arm::nuevo(true), Arm::nuevo(false)];
        for (k, (p, pilas)) in [(c.arm9, [0x0300_2F7Cu32, 0x0300_3F80, 0x0300_3FC0]), (c.arm7, [0x0380_FD80, 0x0380_FF80, 0x0380_FFC0])].into_iter().enumerate() {
            cpu[k].poner_pila(MODO_SYS, pilas[0]);
            cpu[k].poner_pila(MODO_IRQ, pilas[1]);
            cpu[k].poner_pila(MODO_SVC, pilas[2]);
            cpu[k].saltar_a(p.entrada);
            // Los programas esperan en r12 y en lr su propia entrada.
            cpu[k].r[12] = p.entrada;
            cpu[k].r[14] = p.entrada;
        }
        Consola { m, cpu, ciclo: [0; 2], coste: [COSTE[0] << freno[0].min(8), COSTE[1] << freno[1].min(8)], resto: 0, salida: VecDeque::new() }
    }

    /// Corre un procesador hasta un ciclo.
    fn correr(&mut self, cual: usize, hasta: i64) {
        let Consola { m, cpu, ciclo, coste, .. } = self;
        let (cpu, coste) = (&mut cpu[cual], coste[cual]);
        while ciclo[cual] < hasta {
            let n = &mut m.n[cual];
            if n.ie & n.if_ != 0 {
                cpu.parado = false;
                if n.ime != 0 && cpu.admite_irq() {
                    let vector = if cual == 0 && m.control_cp15 & 0x2000 != 0 { 0xFFFF_0018 } else { 0x18 };
                    cpu.irq(vector);
                }
            }
            if cpu.parado {
                ciclo[cual] = hasta;
                break;
            }
            if let Evento::Swi(numero) = cpu.paso(&mut Vista(&mut *m, cual)) {
                // Lo que tarda de mas, en la unidad de vio2sf (un tercio de
                // lo que aqui cuesta una instruccion).
                ciclo[cual] += m.bios(cual, cpu, numero) * coste / 3;
            }
            if m.n[cual].parar {
                m.n[cual].parar = false;
                cpu.parado = true;
            }
            ciclo[cual] += coste;
        }
    }

    /// Una linea de pantalla, y las muestras de sonido que le tocan.
    pub fn linea(&mut self) {
        for oculta in [false, true] {
            let hasta = self.m.ciclos + if oculta { MEDIA_OCULTA } else { MEDIA_VISTA };
            self.correr(0, hasta);
            self.correr(1, hasta);
            self.m.ciclos = self.ciclo[0].min(self.ciclo[1]);
            if oculta {
                self.m.parte_oculta();
            } else {
                self.m.fin_de_linea();
            }
        }
        self.resto += HZ as u64 * LINEA_SONIDO;
        let Maquina { mem, spu, .. } = &mut self.m;
        while self.resto >= RELOJ_SONIDO {
            self.resto -= RELOJ_SONIDO;
            self.salida.push_back(spu.muestra(&|d| mem.ver7(d)));
        }
    }

    pub fn rarezas(&self) -> u32 {
        self.cpu[0].rarezas + self.cpu[1].rarezas + self.m.rarezas
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::nds::{Cartucho, Programa};

    #[test]
    fn las_tablas_de_la_bios_son_las_de_la_consola() {
        // La suma y un resumen de cada tabla, sacados de las de vio2sf.
        let resumen = |f: &dyn Fn(u32) -> u32, n: u32| (0..n).fold((0u64, 0u32), |(s, h), i| (s + f(i) as u64, h.wrapping_mul(31).wrapping_add(f(i))));
        assert_eq!(resumen(&tabla_seno, 64), (1_318_597, 969_845_381));
        assert_eq!(resumen(&tabla_tono, 768), (22_248_808, 1_082_618_552));
        assert_eq!(resumen(&tabla_volumen, 724), (30_610, 3_849_307_994));
        assert_eq!((raiz(0), raiz(15), raiz(16), raiz(u64::MAX)), (0, 3, 4, 0xFFFF_FFFF));
    }

    /// Un cartucho con estos dos programas (instrucciones largas).
    pub fn cartucho(principal: &[u32], sonido: &[u32]) -> Cartucho {
        let mut rom = vec![0u8; 0x4000];
        for (k, w) in principal.iter().enumerate() {
            pon32(&mut rom, 0x1000 + k * 4, *w);
        }
        for (k, w) in sonido.iter().enumerate() {
            pon32(&mut rom, 0x2000 + k * 4, *w);
        }
        let largo = |p: &[u32]| (p.len() as u32 * 4).max(4);
        Cartucho {
            rom,
            titulo: "PRUEBA".into(),
            arm9: Programa { en_rom: 0x1000, entrada: 0x0200_0000, carga: 0x0200_0000, largo: largo(principal) },
            arm7: Programa { en_rom: 0x2000, entrada: 0x0238_0000, carga: 0x0238_0000, largo: largo(sonido) },
        }
    }

    const QUIETO: u32 = 0xEAFF_FFFE; // b .

    #[test]
    fn un_temporizador_interrumpe_y_la_bios_espera() {
        // El de sonido: apunta su rutina, enciende un temporizador con
        // aviso y espera interrupciones en bucle, contando en r5.
        let sonido = [
            0xE3A0_0301, // mov r0, #0x04000000
            0xE28F_1030, // add r1, pc, #0x30      -> la rutina (en 0x38+8... abajo)
            0xE500_1004, // str r1, [r0, #-4]      -> 0x03FFFFFC
            0xE3A0_1008, // mov r1, #8             (interrupcion del temporizador 0)
            0xE580_1210, // str r1, [r0, #0x210]
            0xE3A0_1001, // mov r1, #1
            0xE580_1208, // str r1, [r0, #0x208]
            0xE3A0_18C3, // mov r1, #0x00C30000    (encendido, con aviso, a 1/1024)
            0xE580_1100, // str r1, [r0, #0x100]
            0xE3A0_1008, // bucle: mov r1, #8
            0xEF04_0000, // swi 4 (esperar a esa interrupcion)
            0xE285_5001, // add r5, r5, #1
            0xEAFF_FFFB, // b bucle
            0,
            0,
            // La rutina: da por atendida la interrupcion y lo apunta donde
            // mira la BIOS.
            0xE3A0_0301, // mov r0, #0x04000000
            0xE3A0_1008, // mov r1, #8
            0xE580_1214, // str r1, [r0, #0x214]
            0xE510_2008, // ldr r2, [r0, #-8]
            0xE182_2001, // orr r2, r2, r1
            0xE500_2008, // str r2, [r0, #-8]
            0xE12F_FF1E, // bx lr
        ];
        let mut c = Consola::arrancar(&cartucho(&[QUIETO], &sonido), [0, 0]);
        // Un segundo: el temporizador (33,5 MHz / 1024 / 65536) da la
        // vuelta cada casi dos segundos.
        for _ in 0..263 * 60 {
            c.linea();
        }
        assert_eq!((c.cpu[1].r[5], c.rarezas()), (0, 0));
        for _ in 0..263 * 240 {
            c.linea();
        }
        // En cinco segundos, dos vueltas y media.
        assert_eq!(c.cpu[1].r[5], 2);
        assert!(c.cpu[1].parado);
        // Y han salido las muestras de cinco segundos (en silencio).
        let n = c.salida.len() as f64;
        assert!((n / HZ as f64 - 300.0 * 263.0 * 2130.0 / 33_509_300.0).abs() < 0.001, "{n}");
    }

    #[test]
    fn los_dos_procesadores_se_mandan_mensajes_y_leen_el_cartucho() {
        // El principal: enciende la cola, manda 0x1234 y luego lee del
        // cartucho la palabra de 0x3000 y la deja en r7.
        let principal = [
            0xE3A0_0301, // mov r0, #0x04000000
            0xE3A0_1902, // mov r1, #0x8000
            0xE580_1184, // str r1, [r0, #0x184]
            0xE59F_1024, // ldr r1, [pc, #0x24]    -> 0x1234
            0xE580_1188, // str r1, [r0, #0x188]
            0xE59F_1020, // ldr r1, [pc, #0x20]    -> la orden B7 00 00 30
            0xE580_11A8, // str r1, [r0, #0x1A8]
            0xE3A0_1000, // mov r1, #0
            0xE580_11AC, // str r1, [r0, #0x1AC]
            0xE59F_1014, // ldr r1, [pc, #0x14]    -> el control: un bloque de 4 bytes
            0xE580_11A4, // str r1, [r0, #0x1A4]
            0xE280_0601, // add r0, r0, #0x00100000
            0xE590_7010, // ldr r7, [r0, #0x10]
            QUIETO,
            0x0000_1234,
            0x3000_00B7,
            0x8700_0000,
        ];
        // El de sonido: enciende la cola y espera (mirando el estado) a
        // que llegue algo; lo deja en r6.
        let sonido = [
            0xE3A0_0301, // mov r0, #0x04000000
            0xE3A0_1902, // mov r1, #0x8000
            0xE580_1184, // str r1, [r0, #0x184]
            0xE590_1184, // espera: ldr r1, [r0, #0x184]
            0xE311_0C01, // tst r1, #0x100         (nada por leer)
            0x1AFF_FFFC, // bne espera
            0xE280_0601, // add r0, r0, #0x00100000
            0xE590_6000, // ldr r6, [r0]
            QUIETO,
        ];
        let mut cart = cartucho(&principal, &sonido);
        pon32(&mut cart.rom, 0x3000, 0xCAFE_F00D);
        let mut c = Consola::arrancar(&cart, [0, 0]);
        for _ in 0..4 {
            c.linea();
        }
        assert_eq!((c.cpu[1].r[6], c.cpu[0].r[7], c.rarezas()), (0x1234, 0xCAFE_F00D, 0));
        // Leido el bloque, el cartucho deja de estar ocupado.
        assert_eq!(c.m.leer32(0, 0x0400_01A4) & 0x8080_0000, 0);
    }
}
