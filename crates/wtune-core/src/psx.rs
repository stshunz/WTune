//! La PlayStation alrededor de su CPU, lo justo para que suene la musica de
//! un PSF: los 2 MB de memoria, las interrupciones (el refresco de pantalla
//! y los tres temporizadores), el paso de datos al chip de sonido (DMA) y
//! las llamadas a la BIOS.
//!
//! La BIOS no es la de Sony: cada llamada se atiende aqui directamente,
//! haciendo lo que dice la documentacion de Martin Korth (psx-spx) que
//! hace la de verdad: los eventos, los temporizadores, la entrada y salida
//! de las interrupciones, la memoria a peticion y las funciones de texto y
//! de copia. Lo que un programa de musica no usa (el disco, las tarjetas,
//! los mandos, la pantalla) se contesta con un cero y se apunta en el
//! registro la primera vez.
//!
//! El tiempo se cuenta en ciclos del reloj de la consola (33868800 por
//! segundo, 768 por muestra de sonido), a dos por instruccion.

use crate::psf::Psf;
use crate::r3000::{BusR3000, Evento, R3000};
use crate::spu::Spu;
use crate::{Cancion, Fallo, Ficha, HZ};
use std::collections::BTreeSet;

const RAM: usize = 0x20_0000;
pub const RELOJ: u64 = 33_868_800;
const POR_MUESTRA: u64 = RELOJ / HZ as u64;
const POR_INSTRUCCION: u64 = 2;
/// A donde vuelven las funciones del programa que llama la BIOS (los
/// manejadores de eventos): una direccion donde no hay programa.
const VUELTA: u32 = 0x8000_0F00;

// Los bits de las interrupciones.
const INT_PANTALLA: u32 = 1;
const INT_DMA: u32 = 8;
const INT_CONTADOR: u32 = 0x10;
const INT_SPU: u32 = 0x200;

/// Uno de los tres temporizadores. No se va contando: se sabe en que ciclo
/// valia cero y a que velocidad va, y de ahi sale lo que vale y cuando
/// toca avisar.
#[derive(Clone, Copy)]
struct Contador {
    modo: u32,
    tope: u32,
    base: u64,
    divisor: u64,
    parado: bool,
    congelado: u32,
    /// Ya ha avisado y no esta en modo de repetir.
    agotado: bool,
    /// El ciclo del proximo aviso.
    aviso: u64,
}

impl Contador {
    fn nuevo() -> Contador {
        Contador { modo: 0, tope: 0, base: 0, divisor: 1, parado: false, congelado: 0, agotado: false, aviso: u64::MAX }
    }
    fn periodo(&self) -> u64 {
        if self.modo & 8 != 0 && self.tope != 0 {
            self.tope as u64 + 1
        } else {
            0x10000
        }
    }
    fn valor(&self, ahora: u64) -> u32 {
        if self.parado {
            self.congelado
        } else {
            ((ahora.saturating_sub(self.base) / self.divisor) % self.periodo()) as u32
        }
    }
    /// Calcula cuando toca el proximo aviso.
    fn programar(&mut self, ahora: u64) {
        self.aviso = u64::MAX;
        if self.parado || self.agotado || self.modo & 0x30 == 0 {
            return;
        }
        let periodo = self.periodo();
        let n = ahora.saturating_sub(self.base) / self.divisor;
        let pos = n % periodo;
        let mut pasos = u64::MAX;
        if self.modo & 0x10 != 0 && (self.tope as u64) < periodo {
            let t = self.tope as u64;
            pasos = if pos < t { t - pos } else { periodo - pos + t };
        }
        if self.modo & 0x20 != 0 && periodo == 0x10000 {
            pasos = pasos.min(0x10000 - pos);
        }
        if pasos != u64::MAX {
            self.aviso = self.base + (n + pasos) * self.divisor;
        }
    }
}

/// La memoria y los aparatos: lo que ve la CPU.
pub struct Maquina {
    ram: Vec<u8>,
    /// 1 KB de memoria rapida aparte, que los programas usan de borrador.
    borrador: [u8; 0x400],
    pub spu: Spu,
    int_pedidas: u32,
    int_permitidas: u32,
    dma: [[u32; 3]; 7],
    dma_control: u32,
    dma_int: u32,
    cont: [Contador; 3],
    /// Otros registros que solo se guardan (la memoria, los puertos).
    varios: [u32; 0x20],
    pub ciclos: u64,
    por_pantalla: u64,
    por_linea: u64,
    aviso_pantalla: u64,
    /// El ciclo del proximo aviso de cualquiera.
    aviso: u64,
    gpu_par: bool,
}

impl Maquina {
    fn nueva(hz: u32) -> Maquina {
        let por_pantalla = RELOJ / hz as u64;
        let mut m = Maquina {
            ram: vec![0; RAM],
            borrador: [0; 0x400],
            spu: Spu::nuevo(),
            int_pedidas: 0,
            int_permitidas: 0,
            dma: [[0; 3]; 7],
            dma_control: 0x0765_4321,
            dma_int: 0,
            cont: [Contador::nuevo(); 3],
            varios: [0; 0x20],
            ciclos: 0,
            por_pantalla,
            por_linea: por_pantalla / if hz == 50 { 314 } else { 263 },
            aviso_pantalla: por_pantalla,
            aviso: 0,
            gpu_par: false,
        };
        m.recalcular();
        m
    }

    fn recalcular(&mut self) {
        self.aviso = self.cont.iter().map(|c| c.aviso).min().unwrap_or(u64::MAX).min(self.aviso_pantalla);
    }

    /// Atiende lo que haya vencido: el refresco y los temporizadores.
    fn avisos(&mut self) {
        while self.ciclos >= self.aviso_pantalla {
            self.aviso_pantalla += self.por_pantalla;
            self.int_pedidas |= INT_PANTALLA;
        }
        for n in 0..3 {
            let ahora = self.ciclos;
            let c = &mut self.cont[n];
            if ahora >= c.aviso {
                c.modo |= if c.modo & 0x10 != 0 { 0x800 } else { 0x1000 };
                if c.modo & 0x40 == 0 {
                    c.agotado = true;
                }
                c.programar(ahora);
                self.int_pedidas |= INT_CONTADOR << n;
            }
        }
        self.recalcular();
    }

    fn en_ram(d: u32) -> Option<usize> {
        let f = d & 0x1FFF_FFFF;
        (f < 0x0080_0000).then_some(f as usize & (RAM - 1))
    }

    /// Un registro de aparato, sin que leerlo cambie nada.
    fn mirar(&self, a: u32) -> u32 {
        match a {
            0x1F80_0000..=0x1F80_03FF => {
                let i = (a - 0x1F80_0000) as usize;
                u32::from_le_bytes([self.borrador[i], self.borrador[i + 1], self.borrador[i + 2], self.borrador[i + 3]])
            }
            0x1F80_1070 => self.int_pedidas,
            0x1F80_1074 => self.int_permitidas,
            0x1F80_1080..=0x1F80_10EF => self.dma[((a - 0x1F80_1080) >> 4) as usize][((a & 0xF) >> 2).min(2) as usize],
            0x1F80_10F0 => self.dma_control,
            0x1F80_10F4 => self.dma_int,
            0x1F80_1100..=0x1F80_112F => {
                let c = &self.cont[((a - 0x1F80_1100) >> 4) as usize];
                match a & 0xC {
                    0 => c.valor(self.ciclos),
                    4 => c.modo,
                    _ => c.tope,
                }
            }
            0x1F80_1000..=0x1F80_106F => self.varios[((a - 0x1F80_1000) >> 2) as usize],
            _ => 0,
        }
    }

    fn leer_aparato(&mut self, d: u32) -> u32 {
        let a = d & 0x1FFF_FFFC;
        match a {
            0x1F80_1100..=0x1F80_112F if a & 0xC == 4 => {
                // Leer el modo borra las marcas de «ha llegado».
                let c = &mut self.cont[((a - 0x1F80_1100) >> 4) as usize];
                let v = c.modo;
                c.modo &= !0x1800;
                v
            }
            0x1F80_1814 => {
                // El estado de la pantalla: lista para todo, y alternando
                // de linea par a impar, que es lo que miran los que esperan.
                self.gpu_par = !self.gpu_par;
                0x1C00_0000 | if self.gpu_par { 0x8000_0000 } else { 0 }
            }
            0x1F80_1C00..=0x1F80_1DFF => {
                let r = (a - 0x1F80_1C00) as usize;
                self.spu.leer(r) as u32 | ((self.spu.leer(r + 2) as u32) << 16)
            }
            _ => self.mirar(a),
        }
    }

    fn escribir_aparato(&mut self, d: u32, v: u32) {
        let a = d & 0x1FFF_FFFC;
        match a {
            0x1F80_0000..=0x1F80_03FF => {
                let i = (a - 0x1F80_0000) as usize;
                self.borrador[i..i + 4].copy_from_slice(&v.to_le_bytes());
            }
            0x1F80_1070 => self.int_pedidas &= v,
            0x1F80_1074 => self.int_permitidas = v,
            0x1F80_1080..=0x1F80_10EF => {
                let (canal, reg) = (((a - 0x1F80_1080) >> 4) as usize, ((a & 0xF) >> 2).min(2) as usize);
                self.dma[canal][reg] = v;
                if reg == 2 && v & 0x0100_0000 != 0 {
                    self.traspaso(canal);
                }
            }
            0x1F80_10F0 => self.dma_control = v,
            0x1F80_10F4 => {
                // Las marcas de «ha acabado» se borran escribiendoles un uno.
                let marcas = self.dma_int & 0x7F00_0000 & !v;
                self.dma_int = marcas | (v & 0x00FF_803F);
            }
            0x1F80_1100..=0x1F80_112F => {
                let ahora = self.ciclos;
                let n = ((a - 0x1F80_1100) >> 4) as usize;
                let por_linea = self.por_linea;
                let c = &mut self.cont[n];
                match a & 0xC {
                    0 => c.base = ahora.saturating_sub((v & 0xFFFF) as u64 * c.divisor),
                    4 => {
                        c.modo = v & 0x3FF;
                        c.agotado = false;
                        // De donde cuenta: el reloj de la consola, o los
                        // puntos de pantalla (0), las lineas (1) o el reloj
                        // entre ocho (2).
                        c.divisor = match n {
                            0 if v & 0x100 != 0 => 5,
                            1 if v & 0x100 != 0 => por_linea,
                            2 if v & 0x200 != 0 => 8,
                            _ => 1,
                        };
                        c.parado = n == 2 && v & 1 != 0;
                        c.congelado = 0;
                        c.base = ahora;
                    }
                    8 => c.tope = v & 0xFFFF,
                    _ => {}
                }
                c.programar(ahora);
                self.recalcular();
            }
            0x1F80_1C00..=0x1F80_1DFF => {
                let r = (a - 0x1F80_1C00) as usize;
                self.spu.escribir(r, v as u16);
                self.spu.escribir(r + 2, (v >> 16) as u16);
            }
            0x1F80_1000..=0x1F80_106F => self.varios[((a - 0x1F80_1000) >> 2) as usize] = v,
            _ => {}
        }
    }

    /// Un traspaso de datos (DMA). El que importa es el canal 4: las
    /// muestras de los instrumentos, de la memoria al chip de sonido.
    fn traspaso(&mut self, canal: usize) {
        let [dir, cuanto, control] = self.dma[canal];
        let palabras = match (control >> 9) & 3 {
            0 => ((cuanto & 0xFFFF) as usize).max(1),
            1 => ((cuanto & 0xFFFF) as usize).max(1) * ((cuanto >> 16) as usize).max(1),
            _ => 0,
        };
        let (desde, bytes) = (dir as usize & (RAM - 4), (palabras * 4).min(RAM));
        match canal {
            4 => {
                for i in (0..bytes).step_by(4) {
                    let p = (desde + i) & (RAM - 4);
                    if control & 1 != 0 {
                        self.spu.cargar(&self.ram[p..p + 4]);
                    } else {
                        self.spu.descargar(&mut self.ram[p..p + 4]);
                    }
                }
            }
            6 => {
                // La lista de dibujo vacia: cada entrada apunta a la
                // anterior y la ultima lleva la marca de fin.
                for i in 0..palabras.min(RAM / 4) {
                    let p = desde.wrapping_sub(i * 4) & (RAM - 4);
                    let v = if i + 1 == palabras { 0x00FF_FFFF } else { (p.wrapping_sub(4) & (RAM - 4)) as u32 };
                    self.ram[p..p + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
            _ => {}
        }
        self.dma[canal][2] &= !0x0100_0000;
        if self.dma_int & (1 << (16 + canal)) != 0 {
            self.dma_int |= 1 << (24 + canal);
            if self.dma_int & 0x0080_0000 != 0 {
                self.dma_int |= 0x8000_0000;
                self.int_pedidas |= INT_DMA;
            }
        }
    }

    /// Un texto de la memoria del programa (hasta el cero).
    fn largo_texto(&mut self, d: u32) -> u32 {
        self.ciclos += 64;
        (0..0x1_0000).find(|i| self.leer8(d.wrapping_add(*i)) == 0).unwrap_or(0x1_0000)
    }
}

impl BusR3000 for Maquina {
    fn leer8(&mut self, d: u32) -> u8 {
        match Self::en_ram(d) {
            Some(i) => self.ram[i],
            None => (self.leer_aparato(d) >> ((d & 3) * 8)) as u8,
        }
    }
    fn leer16(&mut self, d: u32) -> u16 {
        match Self::en_ram(d) {
            Some(i) => u16::from_le_bytes([self.ram[i], self.ram[(i + 1) & (RAM - 1)]]),
            None => {
                let a = d & 0x1FFF_FFFE;
                if (0x1F80_1C00..0x1F80_1E00).contains(&a) {
                    self.spu.leer((a - 0x1F80_1C00) as usize)
                } else {
                    (self.leer_aparato(d) >> ((d & 2) * 8)) as u16
                }
            }
        }
    }
    fn leer32(&mut self, d: u32) -> u32 {
        match Self::en_ram(d) {
            Some(i) if i <= RAM - 4 => u32::from_le_bytes([self.ram[i], self.ram[i + 1], self.ram[i + 2], self.ram[i + 3]]),
            Some(_) => 0,
            None => self.leer_aparato(d),
        }
    }
    fn escribir8(&mut self, d: u32, v: u8) {
        match Self::en_ram(d) {
            Some(i) => self.ram[i] = v,
            None => {
                let a = d & 0x1FFF_FFFF;
                if (0x1F80_0000..0x1F80_0400).contains(&a) {
                    self.borrador[(a - 0x1F80_0000) as usize] = v;
                } else if a & !3 != 0x1F80_1070 {
                    let despl = (d & 3) * 8;
                    let junto = (self.mirar(a & !3) & !(0xFF << despl)) | ((v as u32) << despl);
                    self.escribir_aparato(d, junto);
                }
            }
        }
    }
    fn escribir16(&mut self, d: u32, v: u16) {
        match Self::en_ram(d) {
            Some(i) => {
                self.ram[i] = v as u8;
                self.ram[(i + 1) & (RAM - 1)] = (v >> 8) as u8;
            }
            None => {
                let a = d & 0x1FFF_FFFE;
                match a {
                    0x1F80_1C00..=0x1F80_1DFF => self.spu.escribir((a - 0x1F80_1C00) as usize, v),
                    0x1F80_1070 => self.int_pedidas &= v as u32 | 0xFFFF_0000,
                    0x1F80_1072 => {}
                    0x1F80_1100..=0x1F80_112F => self.escribir_aparato(d, v as u32),
                    _ => {
                        let despl = (d & 2) * 8;
                        let junto = (self.mirar(a & !3) & !(0xFFFF << despl)) | ((v as u32) << despl);
                        self.escribir_aparato(d, junto);
                    }
                }
            }
        }
    }
    fn escribir32(&mut self, d: u32, v: u32) {
        match Self::en_ram(d) {
            Some(i) if i <= RAM - 4 => self.ram[i..i + 4].copy_from_slice(&v.to_le_bytes()),
            Some(_) => {}
            None => self.escribir_aparato(d, v),
        }
    }
}

// Los estados de un evento de la BIOS.
const EV_LIBRE: u8 = 0;
const EV_ABIERTO: u8 = 1;
const EV_ATENTO: u8 = 2;
const EV_OCURRIDO: u8 = 3;

#[derive(Clone, Copy, Default)]
struct EventoBios {
    clase: u32,
    que: u32,
    modo: u32,
    funcion: u32,
    estado: u8,
}

/// Lo que la BIOS guarda al entrar en una interrupcion.
#[derive(Clone, Default)]
struct Guardado {
    r: [u32; 32],
    hi: u32,
    lo: u32,
    pc: u32,
}

/// Lo que se ha visto de raro, para el registro.
#[derive(Clone, Default, Debug)]
pub struct Rarezas {
    /// Las llamadas a la BIOS que no se atienden: la tabla y la funcion.
    pub llamadas: BTreeSet<(u8, u8)>,
    pub invalidas: u32,
}

pub struct Consola {
    pub cpu: R3000,
    pub m: Maquina,
    eventos: Vec<EventoBios>,
    /// A donde saltar al acabar de atender una interrupcion, si el
    /// programa lo ha pedido (HookEntryInt): la direccion de sus datos.
    entrada: u32,
    guardado: Guardado,
    /// Las funciones del programa que la BIOS llama en cada interrupcion,
    /// por prioridad.
    cadenas: [Vec<u32>; 4],
    /// Si la BIOS da por atendida cada interrupcion (los tres
    /// temporizadores y el refresco) o se lo deja al programa.
    atiende: [bool; 4],
    atiende_mandos: bool,
    /// La memoria a peticion: donde empieza, y los trozos (direccion,
    /// tamano, libre).
    monton: Vec<(u32, u32, bool)>,
    azar: u32,
    hondura: u32,
    hasta: u64,
    parada: bool,
    pub rarezas: Rarezas,
}

impl Consola {
    pub fn nueva(ram: &[u8], pc: u32, gp: u32, sp: u32, hz: u32) -> Consola {
        let mut m = Maquina::nueva(hz);
        let cabe = ram.len().min(RAM);
        m.ram[..cabe].copy_from_slice(&ram[..cabe]);
        let mut cpu = R3000::nuevo(pc);
        cpu.r[28] = gp;
        cpu.r[29] = if sp != 0 { sp } else { 0x801F_FFF0 };
        cpu.r[30] = cpu.r[29];
        // Como deja la BIOS la consola al arrancar un programa: con las
        // interrupciones permitidas, aunque ninguna pedida.
        cpu.sr = 0x401;
        Consola {
            cpu,
            m,
            eventos: vec![EventoBios::default(); 32],
            entrada: 0,
            guardado: Guardado::default(),
            cadenas: Default::default(),
            atiende: [true; 4],
            atiende_mandos: true,
            monton: Vec::new(),
            azar: 0,
            hondura: 0,
            hasta: 0,
            parada: false,
            rarezas: Rarezas::default(),
        }
    }

    /// Corre la consola `ciclos` ciclos de reloj.
    pub fn correr(&mut self, ciclos: u64) {
        self.hasta = self.m.ciclos + ciclos;
        while self.m.ciclos < self.hasta && !self.parada {
            self.un_paso();
        }
        self.m.ciclos = self.m.ciclos.max(self.hasta);
    }

    fn interrupcion_lista(&self) -> bool {
        self.m.int_pedidas & self.m.int_permitidas != 0 && self.cpu.sr & 0x401 == 0x401
    }

    /// No hay nada que hacer hasta el proximo aviso: el tiempo salta ahi.
    fn esperar(&mut self) {
        if self.hondura == 0 && !self.interrupcion_lista() {
            self.m.ciclos = self.m.ciclos.max(self.m.aviso.min(self.hasta));
        }
    }

    fn un_paso(&mut self) {
        if self.m.ciclos >= self.m.aviso {
            self.m.avisos();
        }
        if self.hondura == 0 && self.interrupcion_lista() && !self.cpu.en_medio_de_salto() {
            self.interrupcion();
            return;
        }
        let pc = self.cpu.pc;
        let bajo = pc & 0x1FFF_FFFF;
        if bajo == 0xA0 || bajo == 0xB0 || bajo == 0xC0 {
            self.m.ciclos += 10 * POR_INSTRUCCION;
            self.bios(bajo as u8);
            return;
        }
        match self.cpu.paso(&mut self.m) {
            Evento::Nada => {}
            Evento::Syscall => {
                // Las llamadas al sistema: cerrar y abrir el paso a las
                // interrupciones.
                match self.cpu.r[4] {
                    1 => {
                        self.cpu.r[2] = (self.cpu.sr & 0x401 == 0x401) as u32;
                        self.cpu.sr &= !0x401;
                    }
                    2 => self.cpu.sr |= 0x401,
                    _ => {}
                }
                self.cpu.saltar_a(pc.wrapping_add(4));
            }
            Evento::Break | Evento::Invalida(_) => {
                self.rarezas.invalidas += 1;
                if self.rarezas.invalidas == 1 {
                    crate::warn!("psx", "el programa ejecuta algo que no es una instruccion en {pc:08X}");
                }
                if self.rarezas.invalidas > 100_000 {
                    crate::warn!("psx", "el programa se ha perdido: se para");
                    self.parada = true;
                }
                self.cpu.saltar_a(pc.wrapping_add(4));
            }
        }
        self.m.ciclos += POR_INSTRUCCION;
        // El programa dando vueltas en el sitio (un salto a si mismo): no
        // va a pasar nada hasta la proxima interrupcion.
        if self.cpu.pc.wrapping_add(4) == pc && self.hondura == 0 && self.m.leer32(pc) == 0 {
            let aqui = self.cpu.pc;
            let i = self.m.leer32(aqui);
            let salta_aqui = (i >> 26 == 2 && ((aqui & 0xF000_0000) | ((i & 0x03FF_FFFF) << 2)) == aqui) || (i >> 26 == 4 && (i >> 21) & 31 == (i >> 16) & 31 && i & 0xFFFF == 0xFFFF);
            if salta_aqui {
                self.esperar();
            }
        }
    }

    /// Llama a una funcion del programa y espera a que vuelva.
    fn llamar(&mut self, funcion: u32, a0: u32) -> u32 {
        if funcion == 0 || self.hondura >= 6 {
            return 0;
        }
        let (ra, sp) = (self.cpu.r[31], self.cpu.r[29]);
        self.cpu.r[31] = VUELTA;
        self.cpu.r[4] = a0;
        self.cpu.r[29] = sp.wrapping_sub(0x40) & !7;
        self.cpu.saltar_a(funcion);
        self.hondura += 1;
        let tope = self.m.ciclos + RELOJ / 4;
        while self.cpu.pc != VUELTA && self.m.ciclos < tope && !self.parada {
            self.un_paso();
        }
        self.hondura -= 1;
        self.cpu.r[31] = ra;
        self.cpu.r[29] = sp;
        self.cpu.r[2]
    }

    /// Da por ocurrido un evento: lo marca, o llama a su funcion.
    fn entregar(&mut self, clase: u32, que: u32) {
        for i in 0..self.eventos.len() {
            let e = self.eventos[i];
            if e.estado == EV_ATENTO && e.clase == clase && e.que == que {
                if e.modo == 0x2000 {
                    self.eventos[i].estado = EV_OCURRIDO;
                } else {
                    self.llamar(e.funcion, 0);
                }
            }
        }
    }

    /// Las funciones que el programa ha colgado de las interrupciones: cada
    /// una es una pareja, la que mira si le toca y la que lo atiende.
    fn cadena(&mut self, prioridad: usize) {
        for i in 0..self.cadenas[prioridad].len() {
            let Some(&e) = self.cadenas[prioridad].get(i) else { break };
            let (atiende, mira) = (self.m.leer32(e.wrapping_add(4)), self.m.leer32(e.wrapping_add(8)));
            if mira != 0 {
                let le_toca = self.llamar(mira, 0);
                if le_toca != 0 {
                    self.llamar(atiende, le_toca);
                }
            }
        }
    }

    /// Lo que hace la BIOS cuando llega una interrupcion: guarda por donde
    /// iba el programa, avisa a quien toque y vuelve (o salta a donde el
    /// programa haya dicho).
    fn interrupcion(&mut self) {
        self.guardado = Guardado { r: self.cpu.r, hi: self.cpu.hi, lo: self.cpu.lo, pc: self.cpu.pc };
        self.cpu.interrumpir();
        self.m.ciclos += 20 * POR_INSTRUCCION;
        let pedidas = self.m.int_pedidas & self.m.int_permitidas;
        self.hondura += 1;
        self.cadena(0);
        for n in 0..3 {
            if pedidas & (INT_CONTADOR << n) != 0 {
                self.entregar(0xF200_0000 | n as u32, 2);
                if self.atiende[n] {
                    self.m.int_pedidas &= !(INT_CONTADOR << n);
                }
            }
        }
        if pedidas & INT_PANTALLA != 0 {
            self.entregar(0xF200_0003, 2);
            if self.atiende[3] && self.atiende_mandos {
                self.m.int_pedidas &= !INT_PANTALLA;
            }
        }
        for p in 1..4 {
            self.cadena(p);
        }
        self.hondura -= 1;
        if self.entrada != 0 {
            // El programa atiende el resto: se salta a donde dijo, con lo
            // que guardo (como un longjmp).
            self.cargar_salto(self.entrada, 1);
        } else {
            self.m.int_pedidas &= !pedidas;
            self.volver_de_excepcion();
        }
    }

    fn volver_de_excepcion(&mut self) {
        self.cpu.r = self.guardado.r;
        self.cpu.hi = self.guardado.hi;
        self.cpu.lo = self.guardado.lo;
        self.cpu.sr = (self.cpu.sr & !0xF) | ((self.cpu.sr >> 2) & 0xF);
        self.cpu.saltar_a(self.guardado.pc);
    }

    /// setjmp: guarda en `donde` por donde va el programa.
    fn guardar_salto(&mut self, donde: u32) {
        let r = self.cpu.r;
        for (i, v) in [r[31], r[29], r[30], r[16], r[17], r[18], r[19], r[20], r[21], r[22], r[23], r[28]].into_iter().enumerate() {
            self.m.escribir32(donde.wrapping_add(i as u32 * 4), v);
        }
    }

    /// longjmp: vuelve a donde se guardo, devolviendo `valor`.
    fn cargar_salto(&mut self, donde: u32, valor: u32) {
        for (i, reg) in [31usize, 29, 30, 16, 17, 18, 19, 20, 21, 22, 23, 28].into_iter().enumerate() {
            self.cpu.r[reg] = self.m.leer32(donde.wrapping_add(i as u32 * 4));
        }
        self.cpu.r[2] = valor;
        self.cpu.saltar_a(self.cpu.r[31]);
    }

    fn pedir_memoria(&mut self, cuanto: u32) -> u32 {
        let cuanto = cuanto.max(1).saturating_add(7) & !7;
        let Some(i) = self.monton.iter().position(|t| t.2 && t.1 >= cuanto) else { return 0 };
        let (dir, tam, _) = self.monton[i];
        self.monton[i] = (dir, cuanto, false);
        if tam > cuanto {
            self.monton.insert(i + 1, (dir + cuanto, tam - cuanto, true));
        }
        dir
    }

    fn soltar_memoria(&mut self, dir: u32) {
        if let Some(i) = self.monton.iter().position(|t| t.0 == dir && !t.2) {
            self.monton[i].2 = true;
            // Se junta con los trozos libres de al lado.
            if i + 1 < self.monton.len() && self.monton[i + 1].2 {
                self.monton[i].1 += self.monton[i + 1].1;
                self.monton.remove(i + 1);
            }
            if i > 0 && self.monton[i - 1].2 {
                self.monton[i - 1].1 += self.monton[i].1;
                self.monton.remove(i);
            }
        }
    }

    fn evento(&mut self, asa: u32) -> Option<&mut EventoBios> {
        self.eventos.get_mut((asa & 0xFFFF) as usize).filter(|e| e.estado != EV_LIBRE)
    }

    fn copiar(&mut self, a: u32, de: u32, n: u32) {
        let n = n.min(RAM as u32);
        // Copiar lleva su tiempo, como en la consola.
        self.m.ciclos += n as u64 * POR_INSTRUCCION;
        if a > de && a.wrapping_sub(de) < n {
            for i in (0..n).rev() {
                let b = self.m.leer8(de.wrapping_add(i));
                self.m.escribir8(a.wrapping_add(i), b);
            }
        } else {
            for i in 0..n {
                let b = self.m.leer8(de.wrapping_add(i));
                self.m.escribir8(a.wrapping_add(i), b);
            }
        }
    }

    fn rellenar(&mut self, a: u32, v: u8, n: u32) {
        let n = n.min(RAM as u32);
        self.m.ciclos += n as u64 * POR_INSTRUCCION;
        for i in 0..n {
            self.m.escribir8(a.wrapping_add(i), v);
        }
    }

    /// Compara dos trozos de memoria, hasta `n` bytes; si `texto`, para en
    /// el cero.
    fn comparar(&mut self, a: u32, b: u32, n: u32, texto: bool) -> u32 {
        for i in 0..n.min(RAM as u32) {
            self.m.ciclos += POR_INSTRUCCION;
            let (x, y) = (self.m.leer8(a.wrapping_add(i)), self.m.leer8(b.wrapping_add(i)));
            if x != y {
                return (x as i32 - y as i32) as u32;
            }
            if texto && x == 0 {
                break;
            }
        }
        0
    }

    /// Una llamada a la BIOS: la tabla es por donde se entra (0xA0, 0xB0 o
    /// 0xC0) y la funcion va en el registro t1.
    fn bios(&mut self, tabla: u8) {
        let n = self.cpu.r[9] as u8;
        let [a0, a1, a2, a3] = [self.cpu.r[4], self.cpu.r[5], self.cpu.r[6], self.cpu.r[7]];
        let mut v0 = 0u32;
        match (tabla, n) {
            // --- Saltos largos, textos y memoria ---
            (0xA0, 0x13) => self.guardar_salto(a0),
            (0xA0, 0x14) => {
                self.cargar_salto(a0, a1);
                return;
            }
            (0xA0, 0x15) => {
                let fin = self.m.largo_texto(a0);
                let n = self.m.largo_texto(a1) + 1;
                self.copiar(a0.wrapping_add(fin), a1, n);
                v0 = a0;
            }
            (0xA0, 0x17) => v0 = self.comparar(a0, a1, u32::MAX, true),
            (0xA0, 0x18) => v0 = self.comparar(a0, a1, a2, true),
            (0xA0, 0x19) => {
                let n = self.m.largo_texto(a1) + 1;
                self.copiar(a0, a1, n);
                v0 = a0;
            }
            (0xA0, 0x1A) => {
                let largo = self.m.largo_texto(a1).min(a2);
                self.copiar(a0, a1, largo);
                self.rellenar(a0.wrapping_add(largo), 0, a2.saturating_sub(largo));
                v0 = a0;
            }
            (0xA0, 0x1B) => v0 = self.m.largo_texto(a0),
            (0xA0, 0x25) => v0 = (a0 as u8).to_ascii_uppercase() as u32,
            (0xA0, 0x26) => v0 = (a0 as u8).to_ascii_lowercase() as u32,
            (0xA0, 0x27) => self.copiar(a1, a0, a2),
            (0xA0, 0x28) => self.rellenar(a0, 0, a1),
            (0xA0, 0x29) | (0xA0, 0x2D) => v0 = self.comparar(a0, a1, a2, false),
            (0xA0, 0x2A) | (0xA0, 0x2C) => {
                self.copiar(a0, a1, a2);
                v0 = a0;
            }
            (0xA0, 0x2B) => {
                self.rellenar(a0, a1 as u8, a2);
                v0 = a0;
            }
            (0xA0, 0x2F) => {
                self.azar = self.azar.wrapping_mul(1_103_515_245).wrapping_add(12345);
                v0 = (self.azar >> 16) & 0x7FFF;
            }
            (0xA0, 0x30) => self.azar = a0,
            (0xA0, 0x33) | (0xB0, 0x00) => v0 = self.pedir_memoria(a0),
            (0xA0, 0x34) => self.soltar_memoria(a0),
            (0xA0, 0x37) => {
                v0 = self.pedir_memoria(a0.saturating_mul(a1));
                if v0 != 0 {
                    self.rellenar(v0, 0, a0.saturating_mul(a1));
                }
            }
            (0xA0, 0x38) => {
                v0 = self.pedir_memoria(a1);
                if v0 != 0 && a0 != 0 {
                    let viejo = self.monton.iter().find(|t| t.0 == a0).map(|t| t.1).unwrap_or(0);
                    self.copiar(v0, a0, viejo.min(a1));
                    self.soltar_memoria(a0);
                }
            }
            (0xA0, 0x39) => self.monton = vec![(a0, a1 & !7, true)],
            // Escribir en pantalla, vaciar la cache, quitar el disco...
            (0xA0, 0x3C) | (0xA0, 0x3E) | (0xA0, 0x3F) | (0xA0, 0x44) | (0xA0, 0x70) | (0xA0, 0x71) | (0xA0, 0x72) => {}
            (0xB0, 0x3D) | (0xB0, 0x3F) => {}
            // --- Temporizadores ---
            (0xB0, 0x02) => {
                // SetRCnt: el tope y el modo, en el idioma de la BIOS.
                let t = a0 & 3;
                if t != 3 {
                    // Siempre vuelve a cero al llegar al tope y avisa una
                    // vez tras otra; lo que se elige es si avisa y de
                    // donde cuenta.
                    let mut modo = 0x48;
                    if a2 & 0x1000 != 0 {
                        modo |= 0x10;
                    }
                    if a2 & 0x0001 != 0 {
                        modo |= if t == 2 { 0x200 } else { 0x100 };
                    }
                    self.m.escribir32(0x1F80_1108 + t * 16, a1);
                    self.m.escribir32(0x1F80_1104 + t * 16, modo);
                }
            }
            (0xB0, 0x03) => {
                if a0 & 3 != 3 {
                    v0 = self.m.mirar(0x1F80_1100 + (a0 & 3) * 16);
                }
            }
            (0xB0, 0x04) => {
                self.m.int_permitidas |= if a0 & 3 == 3 { INT_PANTALLA } else { INT_CONTADOR << (a0 & 3) };
                v0 = 1;
            }
            (0xB0, 0x05) => {
                self.m.int_permitidas &= !if a0 & 3 == 3 { INT_PANTALLA } else { INT_CONTADOR << (a0 & 3) };
                v0 = 1;
            }
            (0xB0, 0x06) => {
                if a0 & 3 != 3 {
                    self.m.escribir32(0x1F80_1100 + (a0 & 3) * 16, 0);
                }
            }
            (0xC0, 0x0A) => {
                v0 = self.atiende[(a0 & 3) as usize] as u32;
                self.atiende[(a0 & 3) as usize] = a1 != 0;
            }
            (0xB0, 0x5B) => self.atiende_mandos = a0 != 0,
            // --- Eventos ---
            (0xB0, 0x07) => self.entregar(a0, a1),
            (0xB0, 0x08) => {
                v0 = u32::MAX;
                if let Some(i) = self.eventos.iter().position(|e| e.estado == EV_LIBRE) {
                    self.eventos[i] = EventoBios { clase: a0, que: a1, modo: a2, funcion: a3, estado: EV_ABIERTO };
                    v0 = 0xF100_0000 | i as u32;
                }
            }
            (0xB0, 0x09) => {
                if let Some(e) = self.evento(a0) {
                    e.estado = EV_LIBRE;
                }
                v0 = 1;
            }
            (0xB0, 0x0A) => match self.evento(a0).map(|e| e.estado) {
                Some(EV_OCURRIDO) => {
                    self.eventos[(a0 & 0xFFFF) as usize].estado = EV_ATENTO;
                    v0 = 1;
                }
                Some(EV_ATENTO) if self.eventos[(a0 & 0xFFFF) as usize].modo == 0x2000 => {
                    // Aun no ha ocurrido: no se vuelve de la llamada, se
                    // queda aqui hasta que ocurra.
                    self.esperar();
                    return;
                }
                _ => {}
            },
            (0xB0, 0x0B) => {
                if let Some(e) = self.evento(a0) {
                    if e.estado == EV_OCURRIDO {
                        e.estado = EV_ATENTO;
                        v0 = 1;
                    }
                }
            }
            (0xB0, 0x0C) => {
                if let Some(e) = self.evento(a0) {
                    e.estado = EV_ATENTO;
                }
                v0 = 1;
            }
            (0xB0, 0x0D) => {
                if let Some(e) = self.evento(a0) {
                    e.estado = EV_ABIERTO;
                }
                v0 = 1;
            }
            (0xB0, 0x20) => {
                for e in self.eventos.iter_mut() {
                    if e.estado == EV_OCURRIDO && e.clase == a0 && e.que == a1 {
                        e.estado = EV_ATENTO;
                    }
                }
            }
            // --- Interrupciones ---
            (0xB0, 0x17) => {
                self.volver_de_excepcion();
                return;
            }
            (0xB0, 0x18) => self.entrada = 0,
            (0xB0, 0x19) => self.entrada = a0,
            (0xC0, 0x02) => {
                let p = (a0 & 3) as usize;
                if !self.cadenas[p].contains(&a1) && self.cadenas[p].len() < 16 {
                    self.cadenas[p].insert(0, a1);
                }
            }
            (0xC0, 0x03) => self.cadenas[(a0 & 3) as usize].retain(|e| *e != a1),
            // Los mandos: en la BIOS de verdad, ponerlos en marcha deja
            // pasar la interrupcion del refresco.
            (0xB0, 0x13) => {
                self.m.int_permitidas |= INT_PANTALLA;
                self.cpu.sr |= 0x401;
                v0 = 1;
            }
            (0xB0, 0x12) | (0xB0, 0x14) | (0xB0, 0x15) | (0xB0, 0x16) => v0 = 1,
            // Poner en marcha lo que aqui ya lo esta.
            (0xC0, 0x00) | (0xC0, 0x01) | (0xC0, 0x07) | (0xC0, 0x08) | (0xC0, 0x0C) => {}
            // Los ficheros: escribir (es su printf) sale bien; lo demas, no
            // hay disco.
            (0xB0, 0x35) => v0 = a2,
            (0xA0, 0x00..=0x12) | (0xB0, 0x32..=0x34) | (0xB0, 0x36..=0x3C) | (0xB0, 0x40..=0x45) => v0 = u32::MAX,
            // Las tablas de funciones de la propia BIOS: una zona vacia.
            (0xB0, 0x56) => v0 = 0x674,
            (0xB0, 0x57) => v0 = 0x874,
            _ => {
                if self.rarezas.llamadas.insert((tabla, n)) {
                    crate::warn!("psx", "llamada a la BIOS sin atender: {tabla:02X}:{n:02X} ({a0:08X}, {a1:08X}, {a2:08X}), desde {:08X}", self.cpu.r[31]);
                }
            }
        }
        self.cpu.r[2] = v0;
        self.cpu.saltar_a(self.cpu.r[31]);
    }
}

/// Una cancion PSF sonando.
pub struct Psx {
    /// La memoria tal como se cargo, y por donde empieza el programa, para
    /// volver al principio.
    imagen: Vec<u8>,
    arranque: (u32, u32, u32),
    hz: u32,
    consola: Consola,
    /// El volumen que pide el fichero, en 4096avos.
    volumen: i64,
    dura: Option<u64>,
    fundido: u64,
    hechas: u64,
    ficha: Ficha,
}

/// Carga en `ram` el programa de un PSF y, antes y despues, los de los
/// ficheros de los que depende. El primero que se carga (el del fondo de la
/// cadena de `_lib`) dice por donde se empieza.
fn cargar(psf: &Psf, hermano: &dyn Fn(&str) -> Option<Vec<u8>>, ram: &mut [u8], arranque: &mut Option<(u32, u32, u32, bool)>, hondura: u32) -> Result<(), Fallo> {
    if hondura > 8 {
        return Err(Fallo::Roto("los ficheros `_lib` se llaman unos a otros sin fin".into()));
    }
    let otro = |nombre: &str, ram: &mut [u8], arranque: &mut Option<(u32, u32, u32, bool)>| -> Result<(), Fallo> {
        let d = hermano(nombre).ok_or_else(|| Fallo::Roto(format!("le falta el fichero «{nombre}», que lleva el programa y tiene que estar en la misma carpeta")))?;
        let p = Psf::leer(&d).map_err(|e| Fallo::Roto(format!("«{nombre}»: {e}")))?;
        cargar(&p, hermano, ram, arranque, hondura + 1)
    };
    let bibliotecas = psf.bibliotecas();
    let propia_antes = psf.etiqueta("_lib").is_some();
    if propia_antes {
        otro(bibliotecas[0], ram, arranque)?;
    }
    if let Some(p) = &psf.programa {
        let en = p.destino as usize & (RAM - 1);
        let cabe = p.cuerpo.len().min(RAM - en);
        ram[en..en + cabe].copy_from_slice(&p.cuerpo[..cabe]);
        if arranque.is_none() {
            *arranque = Some((p.pc, p.gp, p.sp, p.europea));
        }
        crate::debug!("psx", "programa en {:08X}, {} bytes; empieza en {:08X}, pila {:08X}{}", p.destino, p.cuerpo.len(), p.pc, p.sp, if p.europea { ", europeo" } else { "" });
    }
    for b in bibliotecas.iter().skip(propia_antes as usize) {
        otro(b, ram, arranque)?;
    }
    Ok(())
}

impl Psx {
    /// Abre un PSF. `hermano` da el contenido de otro fichero de la misma
    /// carpeta, por su nombre: lo piden los `.minipsf`, que llevan el
    /// programa en un fichero comun.
    pub fn abrir(d: &[u8], hermano: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Psx, Fallo> {
        let psf = Psf::leer(d)?;
        let mut imagen = vec![0u8; RAM];
        let mut arranque = None;
        cargar(&psf, hermano, &mut imagen, &mut arranque, 0)?;
        let (pc, gp, sp, europea) = arranque.ok_or_else(|| Fallo::Roto("no lleva programa".into()))?;
        let hz = match psf.etiqueta("_refresh").and_then(|t| t.trim().parse::<u32>().ok()) {
            Some(50) => 50,
            Some(60) => 60,
            _ if europea => 50,
            _ => 60,
        };
        let e = |n: &str| psf.etiqueta(n).unwrap_or("").to_string();
        let mut ficha = Ficha { formato: "PSF (PlayStation)".into(), titulo: e("title"), juego: e("game"), autor: e("artist"), sistema: "PlayStation".into(), ..Default::default() };
        let (mut dura, mut fundido) = (None, 0u64);
        if let Some(ms) = psf.milisegundos("length").filter(|ms| *ms > 0) {
            fundido = psf.milisegundos("fade").unwrap_or(0).min(60_000) * HZ as u64 / 1000;
            dura = Some(ms * HZ as u64 / 1000 + fundido);
        }
        ficha.muestras = dura;
        let volumen = psf.etiqueta("volume").and_then(|t| t.trim().replace(',', ".").parse::<f64>().ok()).filter(|v| *v > 0.0 && *v <= 16.0).unwrap_or(1.0);
        crate::debug!("psx", "«{}»: {} Hz de pantalla, volumen {volumen}, dura {:?} s", ficha.titulo, hz, dura.map(|d| d / HZ as u64));
        let consola = Consola::nueva(&imagen, pc, gp, sp, hz);
        Ok(Psx { imagen, arranque: (pc, gp, sp), hz, consola, volumen: (volumen * 4096.0) as i64, dura, fundido, hechas: 0, ficha })
    }
}

impl Cancion for Psx {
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
            self.consola.correr(POR_MUESTRA);
            let (l, r) = self.consola.m.spu.muestra();
            if self.consola.m.spu.interrupcion {
                self.consola.m.spu.interrupcion = false;
                self.consola.m.int_pedidas |= INT_SPU;
            }
            // A la mitad: asi suena el reproductor para el que estan hechos
            // los PSF (Highly Experimental), y contando con eso esta puesto
            // el volumen que trae cada fichero.
            let (mut l, mut r) = ((l as i64 * self.volumen) >> 13, (r as i64 * self.volumen) >> 13);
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
        }
        hechos
    }

    fn reiniciar(&mut self) {
        let (pc, gp, sp) = self.arranque;
        self.consola = Consola::nueva(&self.imagen, pc, gp, sp, self.hz);
        self.hechas = 0;
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;
    use crate::r3000::pruebas::i;

    fn consola(programa: &[u32]) -> Consola {
        let mut ram = vec![0u8; 0x2_0000];
        for (n, w) in programa.iter().enumerate() {
            ram[0x1_0000 + n * 4..0x1_0000 + n * 4 + 4].copy_from_slice(&w.to_le_bytes());
        }
        Consola::nueva(&ram, 0x8001_0000, 0, 0, 60)
    }

    // Trozos de programa.
    fn lui(rt: u32, v: u32) -> u32 {
        i(15, 0, rt, v as i32)
    }
    fn ori(rt: u32, rs: u32, v: u32) -> u32 {
        i(13, rs, rt, v as i32)
    }
    fn li(rt: u32, v: u32) -> [u32; 2] {
        [lui(rt, v >> 16), ori(rt, rt, v & 0xFFFF)]
    }
    fn sw(rt: u32, base: u32, d: i32) -> u32 {
        i(43, base, rt, d)
    }
    fn sh(rt: u32, base: u32, d: i32) -> u32 {
        i(41, base, rt, d)
    }
    fn lw(rt: u32, base: u32, d: i32) -> u32 {
        i(35, base, rt, d)
    }
    const JR_RA: u32 = (31 << 21) | 8;
    const AQUI: u32 = 0x1000_FFFF;
    /// Llama a una funcion de la BIOS: `jal` a esto con t1 ya puesto no
    /// hace falta, se hace en linea: guarda ra no, asi que solo vale en el
    /// programa principal.
    fn bios(tabla: u32, n: u32) -> [u32; 4] {
        // t2 = tabla; jalr t2; t1 = n
        [ori(10, 0, tabla), (10 << 21) | (31 << 11) | 9, ori(9, 0, n), 0]
    }

    /// Un programa que cuenta en 0x80017000 las veces que la BIOS llama a
    /// su funcion, que se cuelga de un evento.
    fn con_evento(clase: u32, preparar: &[u32]) -> Vec<u32> {
        let mut p = Vec::new();
        // OpenEvent(clase, 2, 0x1000, manejador)
        p.extend(li(4, clase));
        p.push(ori(5, 0, 2));
        p.push(ori(6, 0, 0x1000));
        let hueco = p.len();
        p.extend(li(7, 0));
        p.extend(bios(0xB0, 0x08));
        // EnableEvent(v0)
        p.push(ori(4, 2, 0));
        p.extend(bios(0xB0, 0x0C));
        p.extend_from_slice(preparar);
        // ExitCriticalSection
        p.push(ori(4, 0, 2));
        p.push(12);
        p.push(AQUI);
        p.push(0);
        // El manejador: suma uno a la cuenta.
        let manejador = 0x8001_0000 + p.len() as u32 * 4;
        p.extend([lui(8, 0x8001), lw(9, 8, 0x7000), 0, i(9, 9, 9, 1), JR_RA, sw(9, 8, 0x7000)]);
        let [a, b] = li(7, manejador);
        p[hueco] = a;
        p[hueco + 1] = b;
        p
    }

    fn cuenta(c: &mut Consola) -> u32 {
        c.m.leer32(0x8001_7000)
    }

    #[test]
    fn el_refresco_llama_al_evento_sesenta_veces_por_segundo() {
        // StartRCnt(3): deja pasar la interrupcion del refresco.
        let mut prep = vec![ori(4, 0, 3)];
        prep.extend(bios(0xB0, 0x04));
        let mut c = consola(&con_evento(0xF200_0003, &prep));
        c.correr(RELOJ);
        let n = cuenta(&mut c);
        assert!((59..=60).contains(&n), "{n}");
        // Y a 50 en una consola europea.
        let prog = con_evento(0xF200_0003, &prep);
        let mut ram = vec![0u8; 0x2_0000];
        for (n, w) in prog.iter().enumerate() {
            ram[0x1_0000 + n * 4..0x1_0000 + n * 4 + 4].copy_from_slice(&w.to_le_bytes());
        }
        let mut c = Consola::nueva(&ram, 0x8001_0000, 0, 0, 50);
        c.correr(RELOJ);
        let n = cuenta(&mut c);
        assert!((49..=50).contains(&n), "{n}");
    }

    #[test]
    fn un_temporizador_llama_al_evento_a_su_ritmo() {
        // SetRCnt(2, 42336, 0x1001): con el reloj entre ocho, 100 veces
        // por segundo. Y StartRCnt(2).
        let mut prep = vec![ori(4, 0, 2), ori(5, 0, 42336 - 1), ori(6, 0, 0x1001)];
        prep.extend(bios(0xB0, 0x02));
        prep.push(ori(4, 0, 2));
        prep.extend(bios(0xB0, 0x04));
        let mut c = consola(&con_evento(0xF200_0002, &prep));
        c.correr(RELOJ);
        let n = cuenta(&mut c);
        assert!((99..=100).contains(&n), "{n}");
        assert!(c.rarezas.llamadas.is_empty() && c.rarezas.invalidas == 0, "{:?}", c.rarezas);
    }

    #[test]
    fn el_temporizador_escrito_a_mano_cuenta_y_avisa() {
        // Sin BIOS: el modo y el tope en los registros, y a mirar la marca
        // de interrupcion pedida. Tope 0x8000 con el reloj directo.
        let mut p = vec![lui(8, 0x1F80), ori(9, 0, 0x8000), sw(9, 8, 0x1118), ori(9, 0, 0x58), sw(9, 8, 0x1114)];
        p.extend([AQUI, 0]);
        let mut c = consola(&p);
        c.correr(0x8000 - 100);
        assert_eq!(c.m.int_pedidas & 0x20, 0);
        let v = c.m.leer32(0x1F80_1110);
        assert!((0x7F00..0x8000).contains(&v), "{v:X}");
        c.correr(200);
        assert_eq!(c.m.int_pedidas & 0x20, 0x20);
        // Ha dado la vuelta.
        assert!(c.m.leer32(0x1F80_1110) < 0x200);
        // La marca de «ha llegado» se lee una vez.
        assert_eq!(c.m.leer32(0x1F80_1114) & 0x800, 0x800);
        assert_eq!(c.m.leer32(0x1F80_1114) & 0x800, 0);
    }

    #[test]
    fn el_programa_que_atiende_el_mismo_sus_interrupciones() {
        // Como hacen los juegos: HookEntryInt con un sitio al que saltar,
        // y ahi se mira que interrupcion es, se da por atendida y se vuelve
        // con ReturnFromException.
        let mut p = Vec::new();
        // El «jmp_buf» en 0x80017100: ra = el manejador, sp = una pila.
        let hueco = p.len();
        p.extend(li(9, 0));
        p.extend([lui(8, 0x8001), sw(9, 8, 0x7100)]);
        p.extend(li(9, 0x8001_F000));
        p.push(sw(9, 8, 0x7104));
        p.extend(li(4, 0x8001_7100));
        p.extend(bios(0xB0, 0x19));
        // Que la BIOS no de por atendido el refresco.
        p.extend([ori(4, 0, 3), ori(5, 0, 0)]);
        p.extend(bios(0xC0, 0x0A));
        p.push(ori(4, 0, 0));
        p.extend(bios(0xB0, 0x5B));
        // Se deja pasar el refresco y se abren las interrupciones.
        p.extend([lui(8, 0x1F80), ori(9, 0, 1), sw(9, 8, 0x1074), ori(4, 0, 2), 12, AQUI, 0]);
        let manejador = 0x8001_0000 + p.len() as u32 * 4;
        p.extend([lui(8, 0x8001), lw(9, 8, 0x7000), lui(10, 0x1F80), i(9, 9, 9, 1), sw(9, 8, 0x7000)]);
        // Atendida: se escribe un cero en su bit.
        p.extend([ori(9, 0, 0xFFFE), sh(9, 10, 0x1070)]);
        p.extend(bios(0xB0, 0x17));
        let [a, b] = li(9, manejador);
        p[hueco] = a;
        p[hueco + 1] = b;
        let mut c = consola(&p);
        c.correr(RELOJ / 2);
        let n = cuenta(&mut c);
        assert!((29..=30).contains(&n), "{n}");
        assert!(c.rarezas.llamadas.is_empty(), "{:?}", c.rarezas);
    }

    #[test]
    fn la_memoria_a_peticion_y_las_copias() {
        let mut p = Vec::new();
        // InitHeap(0x80100000, 0x1000); a = malloc(0x100); b = malloc(0x100)
        p.extend(li(4, 0x8010_0000));
        p.push(ori(5, 0, 0x1000));
        p.extend(bios(0xA0, 0x39));
        p.push(ori(4, 0, 0x100));
        p.extend(bios(0xA0, 0x33));
        p.push(ori(16, 2, 0));
        p.push(ori(4, 0, 0x100));
        p.extend(bios(0xA0, 0x33));
        p.push(ori(17, 2, 0));
        // memset(a, 0x5A, 16); memcpy(b, a, 16); free(a); c = malloc(0x80)
        p.extend([ori(4, 16, 0), ori(5, 0, 0x5A), ori(6, 0, 16)]);
        p.extend(bios(0xA0, 0x2B));
        p.extend([ori(4, 17, 0), ori(5, 16, 0), ori(6, 0, 16)]);
        p.extend(bios(0xA0, 0x2A));
        p.push(ori(4, 16, 0));
        p.extend(bios(0xA0, 0x34));
        p.push(ori(4, 0, 0x80));
        p.extend(bios(0xA0, 0x33));
        p.extend([ori(18, 2, 0), AQUI, 0]);
        let mut c = consola(&p);
        c.correr(10_000);
        let (a, b, d) = (c.cpu.r[16], c.cpu.r[17], c.cpu.r[18]);
        assert_eq!((a, b), (0x8010_0000, 0x8010_0100));
        // El trozo soltado se vuelve a dar.
        assert_eq!(d, a);
        assert_eq!(c.m.leer32(b + 12), 0x5A5A_5A5A);
        assert_eq!(c.m.leer8(b + 16), 0);
    }

    #[test]
    fn los_datos_pasan_al_chip_de_sonido_por_dma() {
        // 8 palabras desde 0x80018000 al chip, en la direccion 0x1000.
        let mut p = vec![lui(8, 0x1F80), ori(9, 0, 0x200), sh(9, 8, 0x1DA6)];
        p.extend(li(9, 0x8001_8000));
        p.push(sw(9, 8, 0x10C0));
        p.extend(li(9, 0x0002_0004));
        p.push(sw(9, 8, 0x10C4));
        p.extend(li(9, 0x0100_0201));
        p.extend([sw(9, 8, 0x10C8), AQUI, 0]);
        let mut c = consola(&p);
        for n in 0..32 {
            c.m.ram[0x1_8000 + n] = n as u8 + 1;
        }
        c.correr(1000);
        assert_eq!(&c.m.spu.ram[0x1000..0x1020], &c.m.ram[0x1_8000..0x1_8020]);
        assert_eq!(c.m.spu.ram[0x1020], 0);
        // Y el canal queda libre.
        assert_eq!(c.m.leer32(0x1F80_10C8) & 0x0100_0000, 0);
    }

    /// Un PSF que suena: carga un instrumento en el chip y toca una nota.
    pub fn psf_que_suena(etiquetas: &str) -> Vec<u8> {
        let mut p = vec![lui(8, 0x1F80), ori(9, 0, 0x200), sh(9, 8, 0x1DA6)];
        // El instrumento va detras del programa, en 0x80010400.
        p.extend(li(9, 0x8001_0400));
        p.push(sw(9, 8, 0x10C0));
        p.extend(li(9, 0x0001_0010));
        p.push(sw(9, 8, 0x10C4));
        p.extend(li(9, 0x0100_0201));
        p.push(sw(9, 8, 0x10C8));
        for (reg, v) in [(0x1D80, 0x3FFF), (0x1D82, 0x3FFF), (0x1C00, 0x3FFF), (0x1C02, 0x3FFF), (0x1C04, 0x1000), (0x1C06, 0x200), (0x1C08, 0x00FF), (0x1C0A, 0x5F00), (0x1D88, 1)] {
            p.extend([ori(9, 0, v), sh(9, 8, reg)]);
        }
        p.extend([AQUI, 0]);
        p.resize(0x100, 0);
        for trozo in crate::spu::pruebas::instrumento(4, 3).chunks(4) {
            p.push(u32::from_le_bytes([trozo[0], trozo[1], trozo[2], trozo[3]]));
        }
        crate::psf::pruebas::psf(&p, etiquetas)
    }

    #[test]
    fn un_psf_suena_y_dura_lo_que_dice() {
        let d = psf_que_suena("title=Prueba\nartist=Nadie\ngame=Juego\nlength=0:02\nfade=1\nvolume=0.5\n");
        let mut c = Psx::abrir(&d, &|_| None).unwrap();
        assert_eq!(c.ficha().titulo, "Prueba");
        assert_eq!(c.ficha().muestras, Some(3 * HZ as u64));
        let mut todo = vec![0i16; HZ as usize * 2 * 4];
        let pares = c.tocar(&mut todo);
        assert_eq!(pares, 3 * HZ as usize);
        let pico = |a: usize, b: usize| todo[a * 2..b * 2].iter().map(|v| v.unsigned_abs()).max().unwrap();
        // Con su volumen de 0.5 (y la mitad de siempre), y bajando en el
        // ultimo segundo.
        let lleno = pico(HZ as usize, HZ as usize * 2);
        assert!((6500..7500).contains(&lleno), "{lleno}");
        assert!(pico(HZ as usize * 3 - 2000, HZ as usize * 3) < lleno / 10);
        // Volver a empezar da lo mismo.
        c.reiniciar();
        let mut otra = vec![0i16; 20000];
        c.tocar(&mut otra);
        assert_eq!(&otra[..], &todo[..20000]);
    }

    #[test]
    fn el_minipsf_pide_su_programa_al_fichero_comun() {
        // El fichero comun lleva el programa; el propio, solo una palabra
        // que cambia el tono (en el hueco de la instruccion del tono).
        let comun = psf_que_suena("");
        let solo = Psx::abrir(&comun, &|_| None).unwrap();
        let _ = solo;
        let mini = crate::psf::pruebas::psf_en(0x8001_0000, &[lui(8, 0x1F80)], "_lib=comun.psflib\ntitle=Mini\n");
        let sin = Psx::abrir(&mini, &|_| None);
        assert!(matches!(sin, Err(Fallo::Roto(ref m)) if m.contains("comun.psflib")), "{:?}", sin.err());
        let mut c = Psx::abrir(&mini, &|n| (n == "comun.psflib").then(|| comun.clone())).unwrap();
        assert_eq!(c.ficha().titulo, "Mini");
        let mut m = vec![0i16; 8000];
        c.tocar(&mut m);
        assert!(m.iter().any(|v| v.unsigned_abs() > 5000), "{:?}", m.iter().map(|v| v.unsigned_abs()).max());
    }

    #[test]
    fn un_programa_de_basura_no_tira_la_consola() {
        // Numeros al azar por programa, con llamadas a la BIOS y escrituras
        // en los aparatos mezcladas: tiene que aguantar sin caerse ni
        // quedarse parada.
        let mut azar = 0x1234_5678u32;
        let mut dado = move || {
            azar = azar.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            azar
        };
        for _ in 0..40 {
            let mut p = Vec::new();
            for _ in 0..600 {
                let v = dado();
                match v >> 28 {
                    0..=2 => p.extend(bios([0xA0, 0xB0, 0xC0][(v % 3) as usize], (v >> 8) & 0x7F)),
                    3..=5 => p.extend([lui(8, 0x1F80), ori(9, 0, v & 0xFFFF), if v & 0x1000 != 0 { sh(9, 8, 0x1000 + ((v >> 16) & 0xFFE) as i32) } else { sw(9, 8, 0x1000 + ((v >> 16) & 0xFFC) as i32) }]),
                    6 => p.extend([ori(4, 0, v & 3), 12]),
                    7..=9 => p.extend(li(4 + (v & 3), dado())),
                    _ => p.push(dado()),
                }
            }
            let mut c = consola(&p);
            for _ in 0..2000 {
                c.correr(POR_MUESTRA);
                c.m.spu.muestra();
            }
            assert!(c.m.ciclos >= 2000 * POR_MUESTRA);
        }
    }

    /// Para mirar un PSF de verdad: `PSF=ruta cargo test --release -p
    /// wtune-core mirar_psf -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn mirar_psf() {
        let ruta = std::path::PathBuf::from(std::env::var("PSF").unwrap());
        let d = std::fs::read(&ruta).unwrap();
        let carpeta = ruta.parent().unwrap().to_path_buf();
        let mut c = Psx::abrir(&d, &|n| std::fs::read(carpeta.join(n)).ok()).unwrap();
        if std::env::var("SIN_VOLUMEN").is_ok() {
            c.volumen = 4096;
        }
        let segundos: usize = std::env::var("SEGUNDOS").ok().and_then(|s| s.parse().ok()).unwrap_or(20);
        let mut todo = vec![0i16; HZ as usize * 2 * segundos];
        let t = std::time::Instant::now();
        let pares = c.tocar(&mut todo);
        let tardo = t.elapsed().as_secs_f64();
        eprintln!("MIRA {:?}", c.ficha());
        eprintln!("MIRA {pares} pares en {tardo:.2} s ({:.1}x); rarezas {:?}", pares as f64 / HZ as f64 / tardo, c.consola.rarezas);
        for s in 0..segundos.min(pares / HZ as usize) {
            let t = &todo[s * HZ as usize * 2..(s + 1) * HZ as usize * 2];
            let pico = t.iter().map(|v| v.unsigned_abs()).max().unwrap();
            let rms = (t.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / t.len() as f64).sqrt();
            let topes = t.iter().filter(|v| v.unsigned_abs() >= 32767).count();
            if std::env::var("CORTO").is_ok() {
                continue;
            }
            eprintln!("MIRA s{s:02}: pico {pico:5} rms {rms:7.1} recortes {topes} voces {}", c.consola.m.spu.sonando());
        }
        eprintln!("MIRA pico total {}", todo[..pares * 2].iter().map(|v| v.unsigned_abs()).max().unwrap_or(0));
        if let Ok(wav) = std::env::var("WAV") {
            let mut f = Vec::new();
            let bytes = pares * 4;
            f.extend(b"RIFF");
            f.extend((36 + bytes as u32).to_le_bytes());
            f.extend(b"WAVEfmt ");
            f.extend(16u32.to_le_bytes());
            f.extend(1u16.to_le_bytes());
            f.extend(2u16.to_le_bytes());
            f.extend(HZ.to_le_bytes());
            f.extend((HZ * 4).to_le_bytes());
            f.extend(4u16.to_le_bytes());
            f.extend(16u16.to_le_bytes());
            f.extend(b"data");
            f.extend((bytes as u32).to_le_bytes());
            for v in &todo[..pares * 2] {
                f.extend(v.to_le_bytes());
            }
            std::fs::write(wav, f).unwrap();
        }
    }
}
