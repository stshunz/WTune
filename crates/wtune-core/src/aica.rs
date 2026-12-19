//! El AICA, el chip de sonido de la Dreamcast (y de la placa NAOMI): 64
//! canales que tocan muestras de su memoria (de 16 bits, de 8 o en ADPCM),
//! cada uno con su envolvente, su filtro, su vibrato y su tremolo; un
//! procesador de efectos (DSP) de 128 pasos por el que pasan los canales
//! que se le manden (el eco y la reverberacion de los juegos); tres
//! temporizadores y las interrupciones con las que avisa a su procesador.
//!
//! El mismo codigo hace de SCSP, el chip de la Saturn, que es su hermano
//! mayor: 32 canales en vez de 64, sin ADPCM ni filtro, pero con bucles
//! hacia atras y de ida y vuelta, y con canales que modulan a otros (FM).
//! Sus registros estan puestos de otra manera y su memoria va en el orden
//! del 68000 (el byte alto primero).
//!
//! Sigue paso a paso a Highly Theoretical (el `yam.c` de Neill Corlett),
//! que es con lo que se hacen y se prueban los ficheros DSF.

/// Lo que avanza el vibrato y el tremolo por muestra, segun su velocidad.
const DIVISOR_LFO: [u32; 32] = [
    0x3FC00, 0x37C00, 0x2FC00, 0x27C00, 0x1FC00, 0x1BC00, 0x17C00, 0x13C00, 0x0FC00, 0x0BC00, 0x0DC00, 0x09C00, 0x07C00, 0x06C00, 0x05C00, 0x04C00, 0x03C00, 0x03400, 0x02C00, 0x02400, 0x01C00, 0x01800, 0x01400, 0x01000, 0x00C00, 0x00A00,
    0x00800, 0x00600, 0x00400, 0x00300, 0x00200, 0x00100,
];

/// La envolvente, de la velocidad 0x30 en adelante: cuanto se desplaza al
/// atacar y cuanto se suma al caer, en cada una de cuatro muestras
/// seguidas. Por debajo de 0x30 es siempre lo primero.
const ATAQUE: [[u8; 4]; 13] = [[4, 4, 4, 4], [3, 4, 4, 4], [3, 4, 3, 4], [3, 3, 3, 4], [3, 3, 3, 3], [2, 3, 3, 3], [2, 3, 2, 3], [2, 2, 2, 3], [2, 2, 2, 2], [1, 2, 2, 2], [1, 2, 1, 2], [1, 1, 1, 2], [1, 1, 1, 1]];
const CAIDA: [[u8; 4]; 13] = [[1, 1, 1, 1], [2, 1, 1, 1], [2, 1, 2, 1], [2, 2, 2, 1], [2, 2, 2, 2], [4, 2, 2, 2], [4, 2, 4, 2], [4, 4, 4, 2], [4, 4, 4, 4], [8, 4, 4, 4], [8, 4, 8, 4], [8, 8, 8, 4], [8, 8, 8, 8]];

const ESCALA_ADPCM: [i32; 8] = [0xE6, 0xE6, 0xE6, 0xE6, 0x133, 0x199, 0x200, 0x266];

/// La resonancia del filtro.
const Q: [i32; 32] = [
    0x0E00, 0x0E80, 0x0F00, 0x0F80, 0x1000, 0x1080, 0x1100, 0x1180, 0x1200, 0x1280, 0x1300, 0x1280, 0x1400, 0x1480, 0x1500, 0x1580, 0x1600, 0x1680, 0x1700, 0x1780, 0x1800, 0x1880, 0x1900, 0x1980, 0x1A00, 0x1A80, 0x1B00, 0x1B80, 0x1C00,
    0x1D00, 0x1E00, 0x1F00,
];

/// Cuanto se manda a cada lado: del nivel (0 a 15) y del sitio (0 a 31)
/// salen, para cada lado, un desplazamiento y un multiplicador.
fn reparto(nivel: u8, pan: u8) -> ([u32; 2], [i32; 2]) {
    let nivel = nivel & 0xF;
    if nivel == 0 {
        return ([0, 0], [0, 0]);
    }
    let pan = (pan & 0x1F) as u32;
    let base = (nivel ^ 0xF) as u32;
    // De 0 a 15 se va apagando la izquierda; de 16 a 31, la derecha.
    let quita = |p: u32| if p == 15 { 32 } else { p };
    let lados = [base + if pan < 16 { quita(pan) } else { 0 }, base + if pan >= 16 { quita(pan - 16) } else { 0 }];
    let (mut att, mut lin) = ([0u32; 2], [0i32; 2]);
    for k in 0..2 {
        lin[k] = 4 - (lados[k] & 1) as i32;
        att[k] = (lados[k] >> 1) + 2;
        if att[k] >= 16 {
            att[k] = 0;
            lin[k] = 0;
        }
    }
    (att, lin)
}

#[derive(Clone, Default)]
struct Canal {
    /// Los registros tal como se escribieron (18 de 16 bits).
    reg: [u16; 18],
    kyonb: bool,
    /// De donde sale el sonido: 0 de la muestra; 1 ruido; 2 y 3 silencio.
    ssctl: u8,
    /// 0: sin bucle; 1: hacia delante; 2: hacia atras; 3: ida y vuelta.
    tipo_bucle: u8,
    /// (Saturn) Los bits de la muestra que se dan la vuelta.
    invertir: i32,
    /// (Saturn) Si el ataque se oye ya a tope (lo que se resta al nivel).
    mascara_ataque: u16,
    /// (Saturn) No deja su salida para que otros la usen de moduladora.
    stwinh: bool,
    /// (Saturn) La modulacion: cuanta, y de que dos canales vecinos.
    mdl: u8,
    mdxsl: u8,
    mdysl: u8,
    /// 0: 16 bits; 1: 8 bits; 2 o 3: ADPCM.
    pcms: u8,
    dir: u32,
    bucle: u32,
    fin: u32,
    /// Las velocidades de la envolvente: ataque, caida, sostenido, suelta.
    ar: [u8; 4],
    dl: u8,
    krs: u8,
    link: bool,
    oct: u8,
    fns: u16,
    lfore: bool,
    lfof: u8,
    plfows: u8,
    plfos: u8,
    alfows: u8,
    alfos: u8,
    dspchan: u8,
    dsplevel: u8,
    disdl: u8,
    dipan: u8,
    tl: u8,
    voff: bool,
    lpoff: bool,
    q: u8,
    flv: [u16; 5],
    fr: [u8; 4],
    envlevel: u16,
    lpflevel: u16,
    envstate: u8,
    lpfstate: u8,
    /// Ha llegado al final de su bucle (se lee y se borra).
    lp: bool,
    /// Hacia donde anda por la muestra: 1, -1 o 0 (parado).
    sentido: i32,
    playpos: u32,
    frcphase: u32,
    lfophase: u32,
    actual: i32,
    siguiente: i32,
    lpp1: i32,
    lpp2: i32,
    paso_adpcm: i32,
    paso_adpcm_bucle: i32,
    previa_adpcm: i32,
    previa_adpcm_bucle: i32,
    adpcm_en_bucle: bool,
}

/// Un paso del programa de efectos, ya desmenuzado.
#[derive(Clone, Copy, Default)]
struct Paso {
    crudo: u64,
    tra: u8,
    /// A que temporal escribe, o 0x80 y pico si no escribe.
    twa: u8,
    tabla: bool,
    adreb: bool,
    negb: bool,
    saltar: bool,
    interpolar: bool,
    saturar: bool,
    xsel: bool,
    /// 0: temporal; 1: acumulador; 2 y 3: cero.
    bsel: u8,
    nofl: bool,
    nxadr: bool,
    mwt: bool,
    mrd: bool,
    adrl: bool,
    frcl: bool,
    ysel: u8,
    yrl: bool,
    desplaza: u32,
    ira: u8,
    iwa: u8,
    ewa: u8,
    masa: u8,
    /// (Saturn) Que coeficiente usa.
    cra: u8,
}

impl Paso {
    fn de(v: u64) -> Paso {
        Paso {
            crudo: v,
            tra: ((v >> 57) & 0x7F) as u8,
            twa: (((v >> 49) as u8) ^ 0x80),
            tabla: (v >> 31) & 1 != 0,
            adreb: (v >> 8) & 1 != 0,
            negb: (v >> 18) & 1 != 0,
            saltar: v == 0,
            interpolar: (v >> 20) & 3 == 3,
            saturar: (v >> 21) & 1 == 0,
            xsel: (v >> 47) & 1 != 0,
            bsel: ((v >> 16) & 3) as u8,
            nofl: (v >> 15) & 1 != 0,
            nxadr: (v >> 7) & 1 != 0,
            mwt: (v >> 30) & 1 != 0,
            mrd: (v >> 29) & 1 != 0,
            adrl: (v >> 23) & 1 != 0,
            frcl: (v >> 22) & 1 != 0,
            ysel: ((v >> 45) & 3) as u8,
            yrl: (v >> 19) & 1 != 0,
            desplaza: (((v >> 20) & 1) ^ ((v >> 21) & 1)) as u32,
            ira: ((v >> 39) & 0x3F) as u8,
            // Sin escribir, van a una casilla de sobra.
            iwa: (((v >> 33) & 0x1F) as u8) | ((((v >> 32) & 0x40) as u8) ^ 0x40),
            ewa: (((v >> 24) & 0x1F) as u8) ^ 0x10,
            masa: ((v >> 9) & 0x3F) as u8,
            cra: 0,
        }
    }

    /// El mismo paso, como lo escribe la Saturn: casi igual, con algunos
    /// campos un bit mas abajo y el numero del coeficiente dentro.
    fn de_scsp(v: u64) -> Paso {
        Paso {
            tra: ((v >> 56) & 0x7F) as u8,
            twa: (((v >> 48) as u8) ^ 0x80),
            adreb: (v >> 1) & 1 != 0,
            nofl: (v >> 7) & 1 != 0,
            nxadr: v & 1 != 0,
            ira: ((v >> 38) & 0x3F) as u8,
            iwa: (((v >> 32) & 0x1F) as u8) | ((((v >> 31) & 0x40) as u8) ^ 0x40),
            masa: ((v >> 2) & 0x1F) as u8,
            cra: ((v >> 9) & 0x3F) as u8,
            ..Paso::de(v)
        }
    }
}

pub struct Aica {
    canales: Vec<Canal>,
    efsdl: [u8; 18],
    efpan: [u8; 18],
    mono: bool,
    mvol: u8,
    rbp: u32,
    rbl: u8,
    afsel: bool,
    mslc: u8,
    mrwinh: u8,
    tctl: [u8; 3],
    tim: [u8; 3],
    mcieb: u16,
    mcipd: u16,
    scieb: u16,
    scipd: u16,
    scilv: [u8; 3],
    /// La interrupcion que se esta pidiendo (0: ninguna).
    pub inton: u8,
    intreq: u8,
    coef: [i16; 128],
    madrs: [u16; 64],
    pasos: Vec<Paso>,
    temp: [i32; 128],
    entradas: [i32; 0x60],
    efreg: [i16; 0x20],
    mdec_ct: u32,
    adrs_reg: u32,
    acc: i32,
    frc_reg: i32,
    y_alto: i32,
    y_bajo: i32,
    mem_in: [i32; 4],
    cuenta: u32,
    semilla: u32,
    /// Para el diagnostico: notas empezadas.
    pub notas: u64,
    /// Si hace de SCSP (Saturn) en vez de AICA (Dreamcast).
    scsp: bool,
    mascara_ram: u32,
    /// (Saturn) Lo ultimo que ha dado cada canal, para los que modulan.
    anillo: Vec<i16>,
    puntero: usize,
}

const ANILLO: usize = 32 * 256;

fn mezcla16(viejo: u16, d: u32, mascara: u32) -> u16 {
    ((viejo as u32 & !mascara) | (d & mascara)) as u16
}

impl Aica {
    /// El AICA de la Dreamcast.
    pub fn nuevo() -> Aica {
        let mut a = Aica::de(false);
        // Como lo deja la consola: las interrupciones de los temporizadores
        // permitidas y repartidas en sus niveles.
        a.escribir(0x289C, 0x0040, 0xFFFF);
        a.escribir(0x28A8, 0x0018, 0xFFFF);
        a.escribir(0x28AC, 0x0050, 0xFFFF);
        a.escribir(0x28B0, 0x0008, 0xFFFF);
        a
    }

    /// El SCSP de la Saturn.
    pub fn scsp() -> Aica {
        Aica::de(true)
    }

    fn de(scsp: bool) -> Aica {
        let mut canal = Canal { envstate: 3, lpfstate: 3, envlevel: 0x1FFF, lpflevel: 0x1FFF, mascara_ataque: 0x1FFF, lpoff: scsp, ..Default::default() };
        canal.paso_adpcm = 0x7F;
        Aica {
            canales: vec![canal; if scsp { 32 } else { 64 }],
            efsdl: [0; 18],
            efpan: [0; 18],
            mono: false,
            mvol: 0,
            rbp: 0,
            rbl: 0,
            afsel: false,
            mslc: 0,
            mrwinh: 0,
            tctl: [0; 3],
            tim: [0; 3],
            mcieb: 0,
            mcipd: 0,
            scieb: 0,
            scipd: 0,
            scilv: [0; 3],
            inton: 0,
            intreq: 0,
            coef: [0; 128],
            madrs: [0; 64],
            pasos: vec![Paso::de(0); 128],
            temp: [0; 128],
            entradas: [0; 0x60],
            efreg: [0; 0x20],
            mdec_ct: 0,
            adrs_reg: 0,
            acc: 0,
            frc_reg: 0,
            y_alto: 0,
            y_bajo: 0,
            mem_in: [0; 4],
            cuenta: 0,
            semilla: 0,
            notas: 0,
            scsp,
            mascara_ram: if scsp { 0x7_FFFF } else { 0x7F_FFFF },
            anillo: vec![0; ANILLO],
            puntero: 0,
        }
    }

    /// Pone en marcha o suelta todos los canales a la vez, cada uno segun
    /// su propio bit.
    fn teclas(&mut self) {
        for c in self.canales.iter_mut() {
            if c.kyonb {
                if c.tecla() {
                    self.notas += 1;
                }
            } else {
                c.envstate = 3;
                c.lpfstate = 3;
            }
        }
    }

    // ---- Los registros de la Saturn ----

    /// Lee un registro del SCSP (`a` de 0 a 0xFFF, par).
    pub fn leer_scsp(&mut self, a: u32) -> u32 {
        let a = a & 0xFFE;
        if a < 0x400 {
            let (ch, r) = ((a >> 5) as usize, ((a & 0x1E) >> 1) as usize);
            let v = self.canales[ch].reg[r] as u32;
            return if r == 0 { v & !0x1000 } else { v };
        }
        match a {
            0x600..=0x6FF => self.anillo[(self.puntero + ANILLO - 64 + (a as usize - 0x600) / 2) & (ANILLO - 1)] as u16 as u32,
            0x700..=0x77F => ((self.coef[(a as usize / 2) & 0x3F] as i32) << 3) as u32 & 0xFFFF,
            0x780..=0x7BF => self.madrs[(a as usize / 2) & 0x1F] as u32,
            0x800..=0xBFF => ((self.pasos[((a as usize - 0x800) / 8) & 0x7F].crudo >> (((a & 6) ^ 6) * 8)) & 0xFFFF) as u32,
            0xEC0..=0xEDF => self.efreg[(a as usize / 2) & 0xF] as u16 as u32,
            0x400 => 0x0010,
            0x402 => ((self.rbl as u32 & 3) << 7) | ((self.rbp >> 13) & 0x7F),
            0x404 => (1 << 11) | (1 << 8),
            0x408 => (self.canales[self.mslc as usize & 31].playpos & 0xF000) >> 5,
            0x418 | 0x41A | 0x41C => {
                let t = (a as usize - 0x418) / 2;
                ((self.tctl[t] as u32 & 7) << 8) | self.tim[t] as u32
            }
            0x41E => self.scieb as u32 & 0x7FF,
            0x420 => self.scipd as u32 & 0x7FF,
            0x424 | 0x426 | 0x428 => self.scilv[(a as usize - 0x424) / 2] as u32,
            0x42A => self.mcieb as u32 & 0x7FF,
            0x42C => self.mcipd as u32 & 0x7FF,
            _ => 0,
        }
    }

    /// Escribe en un registro del SCSP los bits que diga la mascara.
    pub fn escribir_scsp(&mut self, a: u32, d: u32, mascara: u32) {
        let a = a & 0xFFE;
        let mascara = mascara & 0xFFFF;
        let d = d & mascara;
        if mascara == 0 {
            return;
        }
        if a < 0x400 {
            self.escribir_canal_scsp((a >> 5) as usize, ((a & 0x1E) >> 1) as usize, d, mascara);
            return;
        }
        match a {
            0x600..=0x6FF => {
                let en = (self.puntero + ANILLO - 64 + (a as usize - 0x600) / 2) & (ANILLO - 1);
                self.anillo[en] = mezcla16(self.anillo[en] as u16, d, mascara) as i16;
            }
            0x700..=0x77F => {
                let n = (a as usize / 2) & 0x3F;
                let v = mezcla16((self.coef[n] as u16) << 3, d, mascara);
                self.coef[n] = (v as i16) >> 3;
            }
            0x780..=0x7BF => {
                let n = (a as usize / 2) & 0x1F;
                self.madrs[n] = mezcla16(self.madrs[n], d, mascara);
            }
            0x800..=0xBFF => {
                let de = ((a & 6) ^ 6) * 8;
                let n = ((a as usize - 0x800) / 8) & 0x7F;
                let v = (self.pasos[n].crudo & !((mascara as u64) << de)) | ((d as u64) << de);
                self.pasos[n] = Paso::de_scsp(v);
            }
            0xEC0..=0xEDF => {
                let n = (a as usize / 2) & 0xF;
                self.efreg[n] = mezcla16(self.efreg[n] as u16, d, mascara) as i16;
            }
            0x400 => {
                if mascara & 0x00FF != 0 {
                    self.mvol = (d & 0xF) as u8;
                }
            }
            0x402 => {
                if mascara & 0x00FF != 0 {
                    self.rbp = (d & 0x7F) << 13;
                    self.rbl = (self.rbl & 2) | ((d >> 7) & 1) as u8;
                }
                if mascara & 0xFF00 != 0 {
                    self.rbl = (self.rbl & 1) | ((d >> 7) & 2) as u8;
                }
            }
            0x408 => {
                if mascara & 0xFF00 != 0 {
                    self.mslc = ((d >> 11) & 0x1F) as u8;
                }
            }
            0x418 | 0x41A | 0x41C => {
                let t = (a as usize - 0x418) / 2;
                if mascara & 0x00FF != 0 {
                    self.tim[t] = d as u8;
                }
                if mascara & 0xFF00 != 0 {
                    self.tctl[t] = ((d >> 8) & 7) as u8;
                }
            }
            0x41E => self.scieb = mezcla16(self.scieb, d, mascara) & 0x7FF,
            0x420 => self.scipd = mezcla16(self.scipd, d, mascara) & 0x7FF,
            0x422 => {
                // Dar por atendidas: se mira si queda alguna.
                self.scipd &= !(d as u16);
                self.recalcular_irq();
            }
            0x424 | 0x426 | 0x428 => {
                if mascara & 0x00FF != 0 {
                    self.scilv[(a as usize - 0x424) / 2] = d as u8;
                }
            }
            0x42A => self.mcieb = mezcla16(self.mcieb, d, mascara) & 0x7FF,
            0x42C => self.mcipd = mezcla16(self.mcipd, d, mascara) & 0x7FF,
            0x42E => self.mcipd &= !(d as u16),
            _ => {}
        }
    }

    fn escribir_canal_scsp(&mut self, ch: usize, r: usize, d: u32, mascara: u32) {
        if r >= 12 {
            return;
        }
        let c = &mut self.canales[ch];
        c.reg[r] = mezcla16(c.reg[r], d, mascara);
        let v = c.reg[r] as u32;
        // Los niveles de envio son de tres bits: se llevan a los cuatro
        // del AICA.
        let nivel = |n: u32| if n & 0xE != 0 { ((n & 0xE) | 1) as u8 } else { 0 };
        match r {
            0 => {
                c.dir = (c.dir & 0xFFFF) | ((v & 0xF) << 16);
                c.pcms = ((v >> 4) & 1) as u8;
                c.tipo_bucle = ((v >> 5) & 3) as u8;
                c.ssctl = ((v >> 7) & 3) as u8;
                c.invertir = (if v & (1 << 9) != 0 { 0x7FFF } else { 0 }) | (if v & (1 << 10) != 0 { 0xFFFF_8000u32 as i32 } else { 0 });
                c.kyonb = (v >> 11) & 1 != 0;
                if mascara & 0xFF00 != 0 && d & 0x1000 != 0 {
                    self.teclas();
                }
            }
            1 => c.dir = (c.dir & 0xF_0000) | v,
            2 => c.bucle = v,
            3 => c.fin = v,
            4 => {
                c.ar[0] = (v & 0x1F) as u8;
                c.mascara_ataque = if v & (1 << 5) != 0 { 0 } else { 0x1FFF };
                c.ar[1] = ((v >> 6) & 0x1F) as u8;
                c.ar[2] = ((v >> 11) & 0x1F) as u8;
            }
            5 => {
                c.ar[3] = (v & 0x1F) as u8;
                c.dl = ((v >> 5) & 0x1F) as u8;
                c.krs = ((v >> 10) & 0xF) as u8;
                c.link = (v >> 14) & 1 != 0;
            }
            6 => {
                c.tl = v as u8;
                c.voff = (v >> 8) & 1 != 0;
                c.stwinh = (v >> 9) & 1 != 0;
            }
            7 => {
                c.mdysl = (v & 0x3F) as u8;
                c.mdxsl = ((v >> 6) & 0x3F) as u8;
                c.mdl = ((v >> 12) & 0xF) as u8;
            }
            8 => {
                c.fns = (v & 0x7FF) as u16;
                c.oct = ((v >> 11) & 0xF) as u8;
            }
            9 => {
                c.alfos = (v & 7) as u8;
                c.alfows = ((v >> 3) & 3) as u8;
                c.plfos = ((v >> 5) & 7) as u8;
                c.plfows = ((v >> 8) & 3) as u8;
                c.lfof = ((v >> 10) & 0x1F) as u8;
                c.lfore = (v >> 15) & 1 != 0;
            }
            10 => {
                c.dsplevel = nivel(v << 1);
                c.dspchan = ((v >> 3) & 0xF) as u8;
            }
            _ => {
                c.dipan = ((v >> 8) & 0x1F) as u8;
                c.disdl = nivel(v >> 12);
                // La salida de efectos de este numero se ajusta aqui.
                if ch < 18 {
                    self.efpan[ch] = (v & 0x1F) as u8;
                    self.efsdl[ch] = nivel(v >> 4);
                }
            }
        }
    }

    fn azar(&mut self) -> u32 {
        self.semilla = self.semilla.wrapping_mul(1103515245).wrapping_add(12345);
        self.semilla >> 16
    }

    // ---- Las interrupciones ----

    /// De las pendientes y permitidas, la mas alta dice que nivel se pide.
    fn recalcular_irq(&mut self) {
        let pendientes = self.scipd & self.scieb;
        self.inton = 0;
        for i in (0..=10).rev() {
            if (pendientes >> i) & 1 != 0 {
                let i = i.min(7);
                self.intreq = ((self.scilv[0] >> i) & 1) | (((self.scilv[1] >> i) & 1) << 1) | (((self.scilv[2] >> i) & 1) << 2);
                self.inton = self.intreq;
                return;
            }
        }
    }

    fn avisar(&mut self, n: u32) {
        self.scipd |= 1 << n;
        if self.inton == 0 {
            self.recalcular_irq();
        }
    }

    // ---- Los registros ----

    /// Lee un registro de 16 bits (`a` de 0 a 0xFFFF, multiplo de cuatro).
    pub fn leer(&mut self, a: u32) -> u32 {
        let a = a & 0xFFFC;
        if a < 0x2000 {
            let (ch, r) = ((a >> 7) as usize & 63, ((a & 0x7C) >> 2) as usize);
            if r >= 18 {
                return 0;
            }
            let v = self.canales[ch].reg[r] as u32;
            return if r == 0 { v & 0x7FFF } else { v };
        }
        if a >= 0x3000 {
            return match a {
                0x3000..=0x31FF => ((self.coef[(a as usize / 4) & 0x7F] as i32) << 3) as u32 & 0xFFFF,
                0x3200..=0x32FF => self.madrs[(a as usize / 4) & 0x3F] as u32,
                0x3400..=0x3BFF => {
                    let de = ((a & 0xC) ^ 0xC) * 4;
                    ((self.pasos[((a as usize - 0x3400) / 16) & 0x7F].crudo >> de) & 0xFFFF) as u32
                }
                0x4580..=0x45BF => self.efreg[(a as usize / 4) & 0xF] as u16 as u32,
                _ => 0,
            };
        }
        if a < 0x2048 {
            let k = (a as usize - 0x2000) / 4;
            return ((self.efsdl[k] as u32 & 0xF) << 8) | (self.efpan[k] as u32 & 0x1F);
        }
        match a {
            // Dice la version del chip.
            0x2800 => 0x0010,
            0x2804 => ((self.rbl as u32 & 3) << 13) | ((self.rbp >> 11) & 0xFFF),
            0x2808 => (1 << 11) | (1 << 8),
            0x2810 => {
                // El estado del canal que se haya pedido mirar.
                let c = &mut self.canales[self.mslc as usize & 63];
                let mut d = (c.lp as u32) << 15;
                if !self.afsel {
                    c.lp = false;
                    d |= ((c.envstate as u32) & 3) << 13 | (c.envlevel as u32 & 0x1FFF);
                } else {
                    d |= ((c.lpfstate as u32) & 3) << 13 | (c.lpflevel as u32 & 0x1FFF);
                }
                d
            }
            0x2814 => self.canales[self.mslc as usize & 63].playpos & 0xFFFF,
            0x2880 => self.mrwinh as u32 & 0xF,
            0x2890 | 0x2894 | 0x2898 => {
                let t = (a as usize - 0x2890) / 4;
                ((self.tctl[t] as u32 & 7) << 8) | self.tim[t] as u32
            }
            0x289C => self.scieb as u32 & 0x7FF,
            0x28A0 => self.scipd as u32 & 0x7FF,
            0x28A8 | 0x28AC | 0x28B0 => self.scilv[(a as usize - 0x28A8) / 4] as u32,
            0x28B4 => self.mcieb as u32 & 0x7FF,
            0x28B8 => self.mcipd as u32 & 0x7FF,
            0x2D00 => self.intreq as u32 & 7,
            _ => 0,
        }
    }

    /// Escribe en un registro de 16 bits los bits que diga la mascara.
    pub fn escribir(&mut self, a: u32, d: u32, mascara: u32) {
        let a = a & 0xFFFC;
        let mascara = mascara & 0xFFFF;
        let d = d & mascara;
        if mascara == 0 {
            return;
        }
        if a < 0x2000 {
            self.escribir_canal((a >> 7) as usize & 63, ((a & 0x7C) >> 2) as usize, d, mascara);
            return;
        }
        if a >= 0x3000 {
            match a {
                0x3000..=0x31FF => {
                    // Los coeficientes son de 13 bits, pegados arriba.
                    let n = (a as usize / 4) & 0x7F;
                    let v = mezcla16((self.coef[n] as u16) << 3, d, mascara);
                    self.coef[n] = (v as i16) >> 3;
                }
                0x3200..=0x32FF => {
                    let n = (a as usize / 4) & 0x3F;
                    self.madrs[n] = mezcla16(self.madrs[n], d, mascara);
                }
                0x3400..=0x3BFF => {
                    let de = ((a & 0xC) ^ 0xC) * 4;
                    let n = ((a as usize - 0x3400) / 16) & 0x7F;
                    let v = (self.pasos[n].crudo & !((mascara as u64) << de)) | ((d as u64) << de);
                    self.pasos[n] = Paso::de(v);
                }
                0x4000..=0x44FF => {
                    // Los temporales y las memorias del DSP: de 24 bits,
                    // en dos registros (los 8 de abajo y los 16 de arriba).
                    let n = a as usize / 4;
                    let (m, v) = if n & 1 == 0 { (mascara & 0xFF, d & 0xFF) } else { (mascara << 8, d << 8) };
                    let donde = if a < 0x4400 { &mut self.temp[((n & 0xFF) / 2) & 0x1F] } else { &mut self.entradas[((n & 0x3F) / 2) & 0x1F] };
                    *donde = ((((*donde as u32) & !m) | (v & m)) << 8) as i32 >> 8;
                }
                0x4580..=0x45BF => {
                    let n = (a as usize / 4) & 0xF;
                    self.efreg[n] = mezcla16(self.efreg[n] as u16, d, mascara) as i16;
                }
                _ => {}
            }
            return;
        }
        if a < 0x2048 {
            let k = (a as usize - 0x2000) / 4;
            if mascara & 0x00FF != 0 {
                self.efpan[k] = (d & 0x1F) as u8;
            }
            if mascara & 0xFF00 != 0 {
                self.efsdl[k] = ((d >> 8) & 0xF) as u8;
            }
            return;
        }
        match a {
            0x2800 => {
                if mascara & 0x00FF != 0 {
                    self.mvol = (d & 0xF) as u8;
                }
                if mascara & 0xFF00 != 0 {
                    self.mono = d & 0x8000 != 0;
                }
            }
            0x2804 => {
                // Donde esta y cuanto mide la memoria del eco.
                let mut v = self.rbp >> 11;
                if mascara & 0x00FF != 0 {
                    v = (v & 0xF00) | (d & 0xFF);
                }
                if mascara & 0xFF00 != 0 {
                    v = (v & 0x0FF) | (d & 0xF00);
                    self.rbl = ((d >> 13) & 3) as u8;
                }
                self.rbp = v << 11;
            }
            0x280C => {
                if mascara & 0xFF00 != 0 {
                    self.mslc = ((d >> 8) & 0x3F) as u8;
                    self.afsel = (d >> 14) & 1 != 0;
                }
            }
            0x2880 => {
                if mascara & 0x00FF != 0 {
                    self.mrwinh = (d & 0xF) as u8;
                }
            }
            0x2890 | 0x2894 | 0x2898 => {
                let t = (a as usize - 0x2890) / 4;
                if mascara & 0x00FF != 0 {
                    self.tim[t] = d as u8;
                }
                if mascara & 0xFF00 != 0 {
                    self.tctl[t] = ((d >> 8) & 7) as u8;
                }
            }
            0x289C => self.scieb = mezcla16(self.scieb, d, mascara) & 0x7FF,
            0x28A0 => self.scipd = mezcla16(self.scipd, d, mascara) & 0x7FF,
            0x28A4 => self.scipd &= !(d as u16),
            0x28A8 | 0x28AC | 0x28B0 => {
                if mascara & 0x00FF != 0 {
                    self.scilv[(a as usize - 0x28A8) / 4] = d as u8;
                }
            }
            0x28B4 => self.mcieb = mezcla16(self.mcieb, d, mascara) & 0x7FF,
            0x28B8 => self.mcipd = mezcla16(self.mcipd, d, mascara) & 0x7FF,
            0x28BC => self.mcipd &= !(d as u16),
            // Dar por atendida la interrupcion: se mira si queda otra.
            0x2D04 => self.recalcular_irq(),
            _ => {}
        }
    }

    fn escribir_canal(&mut self, ch: usize, r: usize, d: u32, mascara: u32) {
        if r >= 18 {
            return;
        }
        let c = &mut self.canales[ch];
        c.reg[r] = mezcla16(c.reg[r], d, mascara);
        let v = c.reg[r] as u32;
        match r {
            0 => {
                c.dir = (c.dir & 0xFFFF) | ((v & 0x7F) << 16);
                c.pcms = ((v >> 7) & 3) as u8;
                c.tipo_bucle = ((v >> 9) & 1) as u8;
                c.ssctl = ((v >> 10) & 1) as u8;
                c.kyonb = (v >> 14) & 1 != 0;
                if mascara & 0xFF00 != 0 && d & 0x8000 != 0 {
                    self.teclas();
                }
            }
            1 => c.dir = (c.dir & 0x7F_0000) | v,
            2 => c.bucle = v,
            3 => c.fin = v,
            4 => {
                c.ar[0] = (v & 0x1F) as u8;
                c.ar[1] = ((v >> 6) & 0x1F) as u8;
                c.ar[2] = ((v >> 11) & 0x1F) as u8;
            }
            5 => {
                c.ar[3] = (v & 0x1F) as u8;
                c.dl = ((v >> 5) & 0x1F) as u8;
                c.krs = ((v >> 10) & 0xF) as u8;
                c.link = (v >> 14) & 1 != 0;
            }
            6 => {
                c.fns = (v & 0x7FF) as u16;
                c.oct = ((v >> 11) & 0xF) as u8;
            }
            7 => {
                c.alfos = (v & 7) as u8;
                c.alfows = ((v >> 3) & 3) as u8;
                c.plfos = ((v >> 5) & 7) as u8;
                c.plfows = ((v >> 8) & 3) as u8;
                c.lfof = ((v >> 10) & 0x1F) as u8;
                c.lfore = (v >> 15) & 1 != 0;
            }
            8 => {
                c.dspchan = (v & 0xF) as u8;
                c.dsplevel = ((v >> 4) & 0xF) as u8;
            }
            9 => {
                c.dipan = (v & 0x1F) as u8;
                c.disdl = ((v >> 8) & 0xF) as u8;
            }
            10 => {
                c.q = (v & 0x1F) as u8;
                c.lpoff = (v >> 5) & 1 != 0;
                c.voff = (v >> 6) & 1 != 0;
                c.tl = (v >> 8) as u8;
            }
            11..=15 => c.flv[r - 11] = (v & 0x1FFF) as u16,
            16 => {
                c.fr[1] = (v & 0x1F) as u8;
                c.fr[0] = ((v >> 8) & 0x1F) as u8;
            }
            _ => {
                c.fr[3] = (v & 0x1F) as u8;
                c.fr[2] = ((v >> 8) & 0x1F) as u8;
            }
        }
    }

    // ---- El sonido ----

    /// La muestra siguiente (a 44100 Hz). `ram` es la memoria de sonido:
    /// de ahi salen las muestras de los canales, y ahi guarda el DSP su eco.
    pub fn muestra(&mut self, ram: &mut [u8]) -> (i16, i16) {
        // Los temporizadores cuentan muestras (o grupos de ellas).
        for t in 0..3 {
            let escala = self.tctl[t] as u32;
            let (entera, resto) = (self.tim[t] as u32, self.cuenta & ((1 << escala) - 1));
            if 1 >= ((0x100 - entera) << escala) - resto {
                self.avisar(6 + t as u32);
            }
            self.tim[t] = (((resto + 1 + (entera << escala)) >> escala) & 0xFF) as u8;
        }
        let con_efectos = self.efsdl[..16].iter().any(|n| *n != 0);
        let (mut seco, mut bus) = ([0i32; 2], [0i32; 16]);
        let base = self.puntero;
        for ch in 0..self.canales.len() {
            let (disdl, dsplevel) = (self.canales[ch].disdl, self.canales[ch].dsplevel);
            let hace_falta = disdl != 0 || (dsplevel != 0 && con_efectos) || (self.scsp && !self.canales[ch].stwinh);
            self.puntero = (base + ch) & (ANILLO - 1);
            let Some(s) = self.canal(ch, ram, hace_falta) else { continue };
            if disdl != 0 {
                let c = &self.canales[ch];
                let (att, lin) = reparto(disdl, if self.mono { 0 } else { c.dipan });
                seco[0] += s.wrapping_mul(lin[0]) >> att[0];
                seco[1] += s.wrapping_mul(lin[1]) >> att[1];
            }
            if dsplevel != 0 && con_efectos {
                let att = (dsplevel ^ 0xF) as u32;
                bus[self.canales[ch].dspchan as usize & 15] += s.wrapping_mul(4 - (att & 1) as i32) >> ((att >> 1) + 2);
            }
        }
        self.puntero = (base + 32) & (ANILLO - 1);
        if con_efectos {
            for (j, b) in bus.iter().enumerate() {
                self.entradas[0x20 + j] = (*b).clamp(-0x80000, 0x7FFFF) << 4;
            }
            self.dsp(ram);
            self.mdec_ct = self.mdec_ct.wrapping_sub(1);
            for j in 0..16 {
                if self.efsdl[j] != 0 {
                    let ef = (self.efreg[j] as i32) << 4;
                    let (att, lin) = reparto(self.efsdl[j], if self.mono { 0 } else { self.efpan[j] });
                    seco[0] += (ef * lin[0]) >> att[0];
                    seco[1] += (ef * lin[1]) >> att[1];
                }
            }
        }
        self.cuenta = self.cuenta.wrapping_add(1);
        let att = (self.mvol ^ 0xF) as u32;
        let (lin, att) = (4 - (att & 1) as i32, (att >> 1) + 6);
        let fuera = |v: i32| (v.wrapping_mul(lin) >> att).clamp(-0x8000, 0x7FFF) as i16;
        (fuera(seco[0]), fuera(seco[1]))
    }

    /// Un canal: lo que da en esta muestra (nada si esta apagado) y su
    /// avance. Con `calcular` a falso solo avanza.
    fn canal(&mut self, ch: usize, ram: &[u8], calcular: bool) -> Option<i32> {
        let cuenta = self.cuenta;
        if self.canales[ch].envlevel == 0x1FFF {
            return None;
        }
        if self.canales[ch].envlevel >= 0x3C0 {
            self.canales[ch].envlevel = 0x1FFF;
            self.canales[ch].lp = true;
            return None;
        }
        // Los numeros al azar que haran falta (tremolo y vibrato de ruido).
        let (azar_a, azar_p) = {
            let c = &self.canales[ch];
            let a = if calcular && !c.voff && c.alfos != 0 && c.alfows == 3 { Some(()) } else { None };
            let p = if c.plfos != 0 && c.plfows == 3 { Some(()) } else { None };
            (a.map(|_| self.azar()), p.map(|_| self.azar()))
        };
        let c = &mut self.canales[ch];
        let (oct, fns) = ((c.oct ^ 8) as u32, (c.fns ^ 0x400) as u32);
        let mut avance = fns << oct;
        if !self.scsp && c.pcms >= 2 && oct >= 0xA {
            avance <<= 1;
        }
        let mut salida = None;
        let (grande, mascara_ram) = (self.scsp, self.mascara_ram);
        if calcular {
            if self.scsp && (c.mdl != 0 || c.mdxsl != 0 || c.mdysl != 0) {
                // Modulado por otros canales: lo que dieron mueve el sitio
                // de la muestra que se lee.
                let de = |k: u8| self.anillo[(self.puntero + ANILLO - 64 + k as usize) & (ANILLO - 1)] as i32;
                let mut m = (de(c.mdxsl) + de(c.mdysl)) / 2;
                m <<= 0xA;
                m >>= 0x1A - c.mdl as i32;
                c.leer_siguiente(ram, m, false, grande, mascara_ram);
                c.leer_siguiente(ram, m + 1, false, grande, mascara_ram);
            }
            let f = ((c.frcphase >> 4) & 0x3FFF) as i32;
            let mut s = (c.siguiente * f + c.actual * (0x4000 - f)) >> 14;
            if !c.voff {
                let mut atenua = ((c.tl as u32) << 2) + (c.envlevel & if c.envstate == 0 { c.mascara_ataque } else { 0x1FFF }) as u32;
                if c.alfos != 0 {
                    let onda = match c.alfows {
                        0 => c.lfophase >> 24,
                        1 => (((c.lfophase as i32) >> 31) as u32) & 0xFF,
                        2 => {
                            let v = (c.lfophase >> 23) & 0xFF;
                            if c.lfophase & 0x8000_0000 != 0 {
                                v ^ 0xFF
                            } else {
                                v
                            }
                        }
                        _ => azar_a.unwrap_or(0) & 0xFF,
                    };
                    atenua += onda >> (7 - c.alfos);
                }
                if atenua >= 0x3C0 {
                    s = 0;
                } else {
                    s = (s * (((atenua & 0x3F) ^ 0x7F) as i32 + 1)) >> (7 + (atenua >> 6));
                }
            }
            if self.scsp && !c.stwinh {
                self.anillo[self.puntero] = s as i16;
            }
            if !c.lpoff {
                let fv = c.lpflevel as u32;
                let f = ((((fv & 0xFF) | 0x100) << 4) >> ((fv >> 8) ^ 0x1F)) as i32;
                let q = Q[c.q as usize & 0x1F];
                s = f.wrapping_mul(s).wrapping_add((0x2000 - f + q).wrapping_mul(c.lpp1)).wrapping_sub(q.wrapping_mul(c.lpp2)) >> 13;
                c.lpp2 = c.lpp1;
                c.lpp1 = s;
            }
            salida = Some(s << 4);
        }
        c.lfophase = c.lfophase.wrapping_add((0x1_0000_0000u64 / DIVISOR_LFO[c.lfof as usize & 31] as u64) as u32);
        // La envolvente del volumen.
        let v = c.velocidad(c.ar[c.envstate as usize]);
        if toca_paso(v, cuenta) {
            let fila = (v as usize).saturating_sub(0x30);
            match c.envstate {
                0 => {
                    c.envlevel -= (c.envlevel >> ATAQUE[fila][cuenta as usize & 3]) + 1;
                    if c.envlevel == 0 {
                        c.envstate = 1;
                    }
                }
                1 => {
                    c.envlevel += CAIDA[fila][cuenta as usize & 3] as u16;
                    if (c.envlevel >> 5) >= c.dl as u16 {
                        c.envstate = 2;
                    }
                }
                _ => c.envlevel += CAIDA[fila][cuenta as usize & 3] as u16,
            }
        }
        // La del filtro: va hacia su nivel siguiente.
        let v = c.velocidad(c.fr[c.lpfstate as usize]);
        if toca_paso(v, cuenta) {
            let d = CAIDA[(v as usize).saturating_sub(0x30)][cuenta as usize & 3] as u16;
            let destino = c.flv[c.lpfstate as usize + 1];
            if c.lpflevel < destino {
                c.lpflevel += d.min(destino - c.lpflevel);
            } else if c.lpflevel > destino {
                c.lpflevel -= d.min(c.lpflevel - destino);
            } else if c.lpfstate < 3 {
                c.lpfstate += 1;
            }
        }
        // El avance por la muestra, con su vibrato.
        if c.plfos != 0 {
            let onda = match c.plfows {
                0 => c.lfophase ^ 0x8000_0000,
                1 => {
                    if c.lfophase & 0x8000_0000 != 0 {
                        0
                    } else {
                        0xFFFF_FFFF
                    }
                }
                2 => {
                    let v = (c.lfophase << 1).wrapping_add(0x8000_0000);
                    if (0x4000_0000..0xC000_0000).contains(&c.lfophase) {
                        !v
                    } else {
                        v
                    }
                }
                _ => azar_p.unwrap_or(0) << 16,
            };
            let tope = avance >> (10 - c.plfos);
            avance = avance.wrapping_add(((tope as u64 * 2 * onda as u64) >> 32) as u32).wrapping_sub(tope);
        }
        c.frcphase = c.frcphase.wrapping_add(avance);
        let mut de_ruido = false;
        while c.frcphase >= 0x40000 {
            c.frcphase -= 0x40000;
            de_ruido |= c.ssctl == 1;
            c.leer_siguiente(ram, 0, true, grande, mascara_ram);
        }
        // Con el canal en ruido, la muestra leida se cambia por una al azar.
        if de_ruido {
            let r = self.azar() as u16 as i16 as i32;
            self.canales[ch].siguiente = r;
        }
        salida
    }

    /// Un paso de muestra del procesador de efectos: sus 128 instrucciones.
    fn dsp(&mut self, ram: &mut [u8]) {
        let mascara_eco = (1u32 << (self.rbl as u32 + 13)) - 1;
        for i in 0..128 {
            let p = self.pasos[i];
            if p.saltar {
                let x = self.temp[self.mdec_ct as usize & 0x7F];
                self.acc = (((x as i64) * (self.frc_reg as i64)) >> 12) as i32 + x;
                continue;
            }
            let temporal = self.temp[(p.tra as u32).wrapping_add(self.mdec_ct) as usize & 0x7F];
            // En el AICA el coeficiente de cada paso es el de su numero; en
            // el SCSP lo dice el paso.
            let coef = self.coef[if self.scsp { p.cra as usize } else { i }] as i32;
            let entrada = self.entradas[p.ira as usize];
            self.entradas[p.iwa as usize] = self.mem_in[i & 3];
            let mut b = match p.bsel {
                0 => temporal,
                1 => self.acc,
                _ => 0,
            };
            if p.negb {
                b = b.wrapping_neg();
            }
            let x = if p.xsel { entrada } else { temporal };
            let y = match p.ysel {
                0 => self.frc_reg,
                1 => coef,
                2 => self.y_alto,
                _ => self.y_bajo,
            };
            if p.yrl {
                self.y_alto = entrada >> 11;
                self.y_bajo = (entrada >> 4) & 0xFFF;
            }
            let mut salida = self.acc.wrapping_shl(p.desplaza);
            if p.saturar {
                salida = salida.clamp(-0x80_0000, 0x7F_FFFF);
            }
            self.acc = ((((x as i64) * (y as i64)) >> 12) as i32).wrapping_add(b);
            if p.twa < 0x80 {
                self.temp[(p.twa as u32).wrapping_add(self.mdec_ct) as usize & 0x7F] = salida;
            }
            if p.frcl {
                self.frc_reg = if p.interpolar { salida & 0xFFF } else { salida >> 11 };
            }
            if p.mwt || p.mrd {
                // La memoria del eco, dentro de la de sonido.
                let mut a = self.madrs[p.masa as usize] as u32;
                if p.adreb {
                    a = a.wrapping_add(self.adrs_reg);
                }
                a = a.wrapping_add(p.nxadr as u32);
                if !p.tabla {
                    a = a.wrapping_add(self.mdec_ct);
                    a &= mascara_eco;
                }
                a &= 0xFFFF;
                let a = ((a << 1).wrapping_add(self.rbp) & self.mascara_ram & !1) as usize;
                if p.mrd {
                    let dato = if self.scsp { i16::from_be_bytes([ram[a], ram[a + 1]]) } else { i16::from_le_bytes([ram[a], ram[a + 1]]) } as i32;
                    self.mem_in[(i + 2) & 3] = if p.nofl { dato << 8 } else { de_coma16(dato as u32) };
                }
                if p.mwt {
                    let dato = if p.nofl { (salida >> 8) as u16 } else { a_coma16(salida as u32) as u16 };
                    ram[a..a + 2].copy_from_slice(&if self.scsp { dato.to_be_bytes() } else { dato.to_le_bytes() });
                }
            }
            if p.adrl {
                self.adrs_reg = (if p.interpolar { salida >> 12 } else { entrada >> 16 }) as u32 & 0xFFF;
            }
            self.efreg[p.ewa as usize & 0x1F] = (salida >> 8) as i16;
        }
    }

    /// Cuantos canales suenan.
    pub fn sonando(&self) -> usize {
        self.canales.iter().filter(|c| c.envlevel < 0x3C0).count()
    }
}

/// El formato de 16 bits con exponente en que el DSP guarda su eco.
fn de_coma16(f: u32) -> i32 {
    let mut exponente = (f >> 11) & 0xF;
    let mut r = (((f & 0x8000) << 16) as i32) >> 1;
    if exponente >= 12 {
        exponente = 11;
    } else {
        r ^= 0x4000_0000;
    }
    r |= ((f & 0x7FF) << 19) as i32;
    r >> (exponente + 8)
}

fn a_coma16(i: u32) -> u32 {
    let signo = i & 0x0080_0000;
    let mut i = if signo != 0 { !i } else { i } & 0x7F_FFFF;
    let mut exponente = 0;
    if i < 0x02_0000 {
        exponente += 6 << 11;
        i <<= 6;
    }
    if i < 0x10_0000 {
        exponente += 3 << 11;
        i <<= 3;
    }
    if i < 0x40_0000 {
        exponente += 1 << 11;
        i <<= 1;
    }
    if i < 0x40_0000 {
        exponente += 1 << 11;
        i <<= 1;
    }
    if i < 0x40_0000 {
        exponente += 1 << 11;
    }
    let mut r = ((i >> 11) & 0x7FF) | exponente;
    if signo != 0 {
        r ^= 0x87FF;
    }
    r
}

/// Si en esta muestra le toca moverse a una envolvente de esa velocidad:
/// las lentas se mueven de tarde en tarde, con un dibujo de ocho pasos.
fn toca_paso(velocidad: u32, cuenta: u32) -> bool {
    if velocidad <= 1 {
        return false;
    }
    if velocidad >= 0x30 {
        return cuenta & 1 == 0;
    }
    let desplaza = 12 - ((velocidad - 1) >> 2);
    if cuenta & ((1 << desplaza) - 1) != 0 {
        return false;
    }
    (0xFFFD_DDD5u32 >> (((velocidad - 1) & 3) * 8 + ((cuenta >> desplaza) & 7))) & 1 != 0
}

impl Canal {
    /// Pone el canal en marcha, si estaba suelto. Devuelve si lo ha hecho.
    fn tecla(&mut self) -> bool {
        if self.envstate != 3 {
            return false;
        }
        self.sentido = 1;
        self.playpos = 0;
        self.envlevel = 0x280;
        self.lpflevel = self.flv[0];
        self.envstate = 0;
        self.lpfstate = 0;
        self.paso_adpcm = 0x7F;
        self.paso_adpcm_bucle = 0;
        self.previa_adpcm = 0;
        self.previa_adpcm_bucle = 0;
        self.adpcm_en_bucle = false;
        self.actual = 0;
        self.siguiente = 0;
        self.lp = false;
        true
    }

    /// La velocidad de verdad de una envolvente: la suya, mas lo que le
    /// suma la altura de la nota.
    fn velocidad(&self, v: u8) -> u32 {
        let mut r = v as i32 * 2;
        if self.krs < 0xF {
            r += ((self.fns >> 9) & 1) as i32 + self.krs as i32 * 2;
            r = (r - 8) + (self.oct ^ 8) as i32;
        }
        r.clamp(0, 0x3C) as u32
    }

    /// Lee de la memoria la muestra que toca (movida `desfase` muestras,
    /// para la modulacion) y, con `avanzar`, pasa a la siguiente. `grande`:
    /// la memoria va con el byte alto primero (Saturn).
    fn leer_siguiente(&mut self, ram: &[u8], desfase: i32, avanzar: bool, grande: bool, mascara_ram: u32) {
        let mut s = 0i32;
        'leer: {
            if self.sentido == 0 {
                break 'leer;
            }
            if avanzar && self.playpos == self.bucle {
                if self.link && self.envstate == 0 {
                    self.envstate = 1;
                }
                if self.lfore {
                    self.lfophase = 0;
                }
                if !self.adpcm_en_bucle {
                    self.paso_adpcm_bucle = self.paso_adpcm;
                    self.previa_adpcm_bucle = self.previa_adpcm;
                    self.adpcm_en_bucle = true;
                }
                match self.tipo_bucle {
                    2 => {
                        self.playpos = self.fin.wrapping_sub(1) & 0xFFFF;
                        self.sentido = -1;
                    }
                    3 => self.sentido = 1,
                    _ => {}
                }
            }
            let de = |a: u32| ram[(a & mascara_ram) as usize];
            let pos = self.playpos.wrapping_add(desfase as u32);
            s = match self.pcms {
                0 => {
                    let a = self.dir.wrapping_add(pos.wrapping_mul(2));
                    let v = if grande { i16::from_be_bytes([de(a), de(a.wrapping_add(1))]) } else { i16::from_le_bytes([de(a), de(a.wrapping_add(1))]) };
                    v as i32 ^ self.invertir
                }
                1 => (((de(self.dir.wrapping_add(pos)) as i8) as i32) ^ (self.invertir >> 8)) << 8,
                _ => {
                    let trozo = ((de(self.dir.wrapping_add(self.playpos >> 1)) >> (4 * (self.playpos & 1))) & 0xF) as i32;
                    let mut fuera = ((self.paso_adpcm * ((trozo & 7) * 2 + 1)) / 8).min(0x7FFF);
                    if trozo & 8 != 0 {
                        fuera = -fuera;
                    }
                    fuera = (fuera + self.previa_adpcm).clamp(-0x8000, 0x7FFF);
                    self.paso_adpcm = ((self.paso_adpcm * ESCALA_ADPCM[(trozo & 7) as usize]) >> 8).clamp(0x7F, 0x6000);
                    self.previa_adpcm = fuera;
                    fuera
                }
            };
            if self.ssctl >= 2 {
                s = 0;
            }
            if avanzar {
                self.playpos = self.playpos.wrapping_add(self.sentido as u32) & 0xFFFF;
                if self.playpos == self.fin {
                    match self.tipo_bucle {
                        0 => {
                            // Sin bucle: se acaba aqui, y esta ultima no cuenta.
                            self.sentido = 0;
                            self.playpos = 0;
                            self.lp = true;
                        }
                        1 => {
                            self.playpos = self.bucle;
                            self.paso_adpcm = self.paso_adpcm_bucle;
                            self.previa_adpcm = self.previa_adpcm_bucle;
                            self.lp = true;
                        }
                        2 => {}
                        _ => {
                            self.sentido = -1;
                            self.playpos = self.playpos.wrapping_sub(2) & 0xFFFF;
                        }
                    }
                }
            }
        }
        self.actual = self.siguiente;
        self.siguiente = s;
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Pone un canal a tocar una muestra de 16 bits que hay en `dir`.
    fn tocar(a: &mut Aica, ch: u32, dir: u32, largo: u32, hz_nota: (u32, u32), bucle: bool) {
        let base = ch * 0x80;
        a.escribir(base + 0x04, dir & 0xFFFF, 0xFFFF);
        a.escribir(base + 0x08, 0, 0xFFFF);
        a.escribir(base + 0x0C, largo, 0xFFFF);
        // Ataque al instante, sin caida.
        a.escribir(base + 0x10, 0x001F, 0xFFFF);
        a.escribir(base + 0x14, 0x001F, 0xFFFF);
        a.escribir(base + 0x18, (hz_nota.0 << 11) | hz_nota.1, 0xFFFF);
        // Directo, a tope, en el centro; sin filtro.
        a.escribir(base + 0x24, 0x0F00, 0xFFFF);
        a.escribir(base + 0x28, 0x0020, 0xFFFF);
        a.escribir(base, 0xC000 | ((bucle as u32) << 9) | (dir >> 16), 0xFFFF);
    }

    /// Una onda cuadrada de 100 muestras por ciclo en la memoria.
    fn memoria() -> Vec<u8> {
        let mut ram = vec![0u8; 0x80_0000];
        for i in 0..100usize {
            let v: i16 = if i < 50 { 12000 } else { -12000 };
            ram[0x1000 + i * 2..0x1002 + i * 2].copy_from_slice(&v.to_le_bytes());
        }
        ram
    }

    #[test]
    fn un_canal_toca_su_muestra_a_su_altura_y_se_suelta() {
        let mut ram = memoria();
        let mut a = Aica::nuevo();
        a.escribir(0x2800, 0x000F, 0xFFFF);
        // A su velocidad (octava 0, sin afinar): 44100 / 100 = 441 Hz.
        tocar(&mut a, 3, 0x1000, 100, (0, 0), true);
        assert_eq!((a.notas, a.sonando()), (1, 1));
        let v: Vec<i16> = (0..crate::HZ).flat_map(|_| <[i16; 2]>::from(a.muestra(&mut ram))).collect();
        let f = crate::pruebas_comunes::frecuencia(&v, 0);
        assert!((f - 441.0).abs() < 1.6, "{f}");
        // En el centro, igual por los dos lados; y con cuerpo.
        assert!(v.chunks(2).all(|p| p[0] == p[1]) && v.iter().any(|x| *x > 8000), "{:?}", v.iter().max());
        // Una octava arriba: el doble.
        a.escribir(3 * 0x80 + 0x18, 1 << 11, 0xFFFF);
        let v: Vec<i16> = (0..crate::HZ).flat_map(|_| <[i16; 2]>::from(a.muestra(&mut ram))).collect();
        assert!((crate::pruebas_comunes::frecuencia(&v, 0) - 882.0).abs() < 2.0);
        // Todo a la izquierda.
        a.escribir(3 * 0x80 + 0x24, 0x0F1F, 0xFFFF);
        let v: Vec<(i16, i16)> = (0..2000).map(|_| a.muestra(&mut ram)).collect();
        assert!(v.iter().all(|p| p.1 == 0) && v.iter().any(|p| p.0.abs() > 8000));
        // Al soltarlo (con la suelta al maximo) se apaga enseguida.
        a.escribir(3 * 0x80, 0x8200, 0xFFFF);
        for _ in 0..4000 {
            a.muestra(&mut ram);
        }
        assert_eq!(a.sonando(), 0);
        assert!((0..100).all(|_| a.muestra(&mut ram) == (0, 0)));
    }

    #[test]
    fn sin_bucle_se_acaba_y_lo_dice() {
        let mut ram = memoria();
        let mut a = Aica::nuevo();
        a.escribir(0x2800, 0x000F, 0xFFFF);
        tocar(&mut a, 0, 0x1000, 100, (0, 0), false);
        let v: Vec<i16> = (0..400).map(|_| a.muestra(&mut ram).0).collect();
        assert!(v[..90].iter().any(|x| x.abs() > 8000) && v[110..].iter().all(|x| *x == 0), "{:?}", &v[95..115]);
        // Mirando el canal 0: el bit de «ha llegado al final», una vez.
        a.escribir(0x280C, 0x0000, 0xFFFF);
        assert!(a.leer(0x2810) & 0x8000 != 0 && a.leer(0x2810) & 0x8000 == 0);
    }

    #[test]
    fn los_temporizadores_piden_su_interrupcion() {
        let mut ram = vec![0u8; 0x80_0000];
        let mut a = Aica::nuevo();
        // El temporizador A, cada muestra, desde 0xF0: desborda a las 16.
        a.escribir(0x2890, 0x00F0, 0xFFFF);
        for _ in 0..15 {
            a.muestra(&mut ram);
            assert_eq!(a.inton, 0);
        }
        a.muestra(&mut ram);
        // Pide el nivel que le toca al bit 6 (1 en el registro 1: nivel 2).
        assert_eq!((a.inton, a.leer(0x2D00), a.leer(0x28A0) & 0x40), (2, 2, 0x40));
        // Atendida y borrada, deja de pedirla.
        a.escribir(0x28A4, 0x0040, 0xFFFF);
        a.escribir(0x2D04, 1, 0xFFFF);
        assert_eq!(a.inton, 0);
        // El formato con exponente del eco va y vuelve.
        for v in [0i32, 1 << 10, -(1 << 10), 0x12_3400, -0x40_0000, 0x7F_F000] {
            let vuelta = de_coma16(a_coma16(v as u32));
            assert!((vuelta - v).abs() <= (v.abs() >> 10).max(64), "{v:#x} -> {vuelta:#x}");
        }
    }

    #[test]
    fn lo_que_se_manda_al_dsp_sale_por_donde_dice_su_programa() {
        let mut ram = memoria();
        let mut a = Aica::nuevo();
        a.escribir(0x2800, 0x000F, 0xFFFF);
        tocar(&mut a, 0, 0x1000, 100, (0, 0), true);
        // Nada directo: todo al canal 2 del DSP.
        a.escribir(0x24, 0x0000, 0xFFFF);
        a.escribir(0x20, 0x00F2, 0xFFFF);
        // La salida de efectos 0, a tope y en el centro.
        a.escribir(0x2000, 0x0F00, 0xFFFF);
        // Sin programa no sale nada.
        assert!((0..500).all(|_| a.muestra(&mut ram) == (0, 0)));
        // Paso 0: acumulador = entrada 0x22 por el coeficiente 0 (un uno:
        // 0x1000 de 13 bits). Paso 1: lo que habia en el acumulador va a la
        // salida de efectos 0.
        a.escribir(0x3000, 0x0FFF << 3, 0xFFFF);
        let paso0: u64 = (0x22u64 << 39) | (1 << 47) | (1 << 45) | (2 << 16);
        let paso1: u64 = (0x10u64 << 24) | (2 << 16);
        for (n, p) in [paso0, paso1].into_iter().enumerate() {
            for k in 0..4u32 {
                a.escribir(0x3400 + n as u32 * 16 + k * 4, ((p >> ((3 - k) * 16)) & 0xFFFF) as u32, 0xFFFF);
            }
        }
        assert_eq!(a.leer(0x3404), ((paso0 >> 32) & 0xFFFF) as u32);
        let v: Vec<i16> = (0..crate::HZ).flat_map(|_| <[i16; 2]>::from(a.muestra(&mut ram))).collect();
        assert!(v.iter().any(|x| x.abs() > 2000), "{:?}", v.iter().max());
        assert!((crate::pruebas_comunes::frecuencia(&v, 0) - 441.0).abs() < 1.0);
    }
}
