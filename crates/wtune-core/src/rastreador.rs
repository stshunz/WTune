//! Los trackers del AY del Spectrum: Pro Tracker 3 (`.pt3`, que es tambien
//! lo que guarda Vortex Tracker II) y Sound Tracker compilado (`.stc`).
//!
//! A diferencia de un `.ay`, aqui no hay programa: el fichero trae las
//! notas, los instrumentos («samples»: como cambian el volumen, el tono, el
//! ruido y la mezcla de cuadro en cuadro) y los ornamentos (arpegios), y el
//! que toca es este modulo, que hace lo que hacia la rutina de cada tracker
//! 50 veces por segundo: calcular los catorce registros del chip.
//!
//! Las dos rutinas siguen, paso por paso, las de sus trackers tal como las
//! documenta el codigo de Ay_Emul de Sergey Bulba, que es la referencia de
//! estos formatos. Las tablas de notas y de volumenes estan comparadas,
//! numero a numero, con las de ZXTune.

use crate::ay::{Ay, RELOJ_SPECTRUM};
use crate::{a_i16, Cancion, Fallo, Ficha, Remuestreo, HZ};

const CUADROS_HZ: u32 = 50;
/// Lo mas que se cuenta buscando el final: media hora.
const TOPE_CUADROS: u64 = 50 * 60 * 30;

/// Lo que sale de un cuadro: los registros 0 a 12 y, si toca volver a
/// disparar la envolvente, su forma.
#[derive(Clone, Copy, Default)]
struct Cuadro {
    reg: [u8; 13],
    forma: Option<u8>,
    /// Si en este cuadro la cancion ha dado la vuelta.
    vuelta: bool,
}

/// El fichero, con lecturas que no se salen: lo de fuera vale cero.
#[derive(Clone)]
struct Datos(Vec<u8>);
impl Datos {
    fn b(&self, i: usize) -> u8 {
        self.0.get(i).copied().unwrap_or(0)
    }
    fn w(&self, i: usize) -> u16 {
        self.b(i) as u16 | (self.b(i + 1) as u16) << 8
    }
}

// ---------------------------------------------------------------------------
// Las tablas de notas (periodos del chip para 96 notas).
// ---------------------------------------------------------------------------

#[rustfmt::skip]
const NOTAS_PT_VIEJA: [u16; 96] = [
    0x0C21,0x0B73,0x0ACE,0x0A33,0x09A0,0x0916,0x0893,0x0818,0x07A4,0x0736,0x06CE,0x066D,
    0x0610,0x05B9,0x0567,0x0519,0x04D0,0x048B,0x0449,0x040C,0x03D2,0x039B,0x0367,0x0336,
    0x0308,0x02DC,0x02B3,0x028C,0x0268,0x0245,0x0224,0x0206,0x01E9,0x01CD,0x01B3,0x019B,
    0x0184,0x016E,0x0159,0x0146,0x0134,0x0122,0x0112,0x0103,0x00F4,0x00E6,0x00D9,0x00CD,
    0x00C2,0x00B7,0x00AC,0x00A3,0x009A,0x0091,0x0089,0x0081,0x007A,0x0073,0x006C,0x0066,
    0x0061,0x005B,0x0056,0x0051,0x004D,0x0048,0x0044,0x0040,0x003D,0x0039,0x0036,0x0033,
    0x0030,0x002D,0x002B,0x0028,0x0026,0x0024,0x0022,0x0020,0x001E,0x001C,0x001B,0x0019,
    0x0018,0x0016,0x0015,0x0014,0x0013,0x0012,0x0011,0x0010,0x000F,0x000E,0x000D,0x000C,
];
#[rustfmt::skip]
const NOTAS_PT: [u16; 96] = [
    0x0C22,0x0B73,0x0ACF,0x0A33,0x09A1,0x0917,0x0894,0x0819,0x07A4,0x0737,0x06CF,0x066D,
    0x0611,0x05BA,0x0567,0x051A,0x04D0,0x048B,0x044A,0x040C,0x03D2,0x039B,0x0367,0x0337,
    0x0308,0x02DD,0x02B4,0x028D,0x0268,0x0246,0x0225,0x0206,0x01E9,0x01CE,0x01B4,0x019B,
    0x0184,0x016E,0x015A,0x0146,0x0134,0x0123,0x0112,0x0103,0x00F5,0x00E7,0x00DA,0x00CE,
    0x00C2,0x00B7,0x00AD,0x00A3,0x009A,0x0091,0x0089,0x0082,0x007A,0x0073,0x006D,0x0067,
    0x0061,0x005C,0x0056,0x0052,0x004D,0x0049,0x0045,0x0041,0x003D,0x003A,0x0036,0x0033,
    0x0031,0x002E,0x002B,0x0029,0x0027,0x0024,0x0022,0x0020,0x001F,0x001D,0x001B,0x001A,
    0x0018,0x0017,0x0016,0x0014,0x0013,0x0012,0x0011,0x0010,0x000F,0x000E,0x000D,0x000C,
];
/// La tabla 1 del PT3, la «de Sound Tracker» (el `.stc` usa casi la misma:
/// cambian dos notas).
#[rustfmt::skip]
const NOTAS_ST: [u16; 96] = [
    0x0EF8,0x0E10,0x0D60,0x0C80,0x0BD8,0x0B28,0x0A88,0x09F0,0x0960,0x08E0,0x0858,0x07E0,
    0x077C,0x0708,0x06B0,0x0640,0x05EC,0x0594,0x0544,0x04F8,0x04B0,0x0470,0x042C,0x03FD,
    0x03BE,0x0384,0x0358,0x0320,0x02F6,0x02CA,0x02A2,0x027C,0x0258,0x0238,0x0216,0x01F8,
    0x01DF,0x01C2,0x01AC,0x0190,0x017B,0x0165,0x0151,0x013E,0x012C,0x011C,0x010A,0x00FC,
    0x00EF,0x00E1,0x00D6,0x00C8,0x00BD,0x00B2,0x00A8,0x009F,0x0096,0x008E,0x0085,0x007E,
    0x0077,0x0070,0x006B,0x0064,0x005E,0x0059,0x0054,0x004F,0x004B,0x0047,0x0042,0x003F,
    0x003B,0x0038,0x0035,0x0032,0x002F,0x002C,0x002A,0x0027,0x0025,0x0023,0x0021,0x001F,
    0x001D,0x001C,0x001A,0x0019,0x0017,0x0016,0x0015,0x0013,0x0012,0x0011,0x0010,0x000F,
];
/// La del SQ-Tracker.
#[rustfmt::skip]
const NOTAS_SQT: [u16; 96] = [
    0x0D5D,0x0C9C,0x0BE7,0x0B3C,0x0A9B,0x0A02,0x0973,0x08EB,0x086B,0x07F2,0x0780,0x0714,
    0x06AE,0x064E,0x05F4,0x059E,0x054F,0x0501,0x04B9,0x0475,0x0435,0x03F9,0x03C0,0x038A,
    0x0357,0x0327,0x02FA,0x02CF,0x02A7,0x0281,0x025D,0x023B,0x021B,0x01FC,0x01E0,0x01C5,
    0x01AC,0x0194,0x017D,0x0168,0x0153,0x0140,0x012E,0x011D,0x010D,0x00FE,0x00F0,0x00E2,
    0x00D6,0x00CA,0x00BE,0x00B4,0x00AA,0x00A0,0x0097,0x008F,0x0087,0x007F,0x0078,0x0071,
    0x006B,0x0065,0x005F,0x005A,0x0055,0x0050,0x004C,0x0047,0x0043,0x0040,0x003C,0x0039,
    0x0035,0x0032,0x0030,0x002D,0x002A,0x0028,0x0026,0x0024,0x0022,0x0020,0x001E,0x001C,
    0x001B,0x0019,0x0018,0x0016,0x0015,0x0014,0x0013,0x0012,0x0011,0x0010,0x000F,0x000E,
];

/// La del Pro Sound Maker.
#[rustfmt::skip]
const NOTAS_PSM: [u16; 96] = [
    0x0D3D,0x0C7F,0x0BCB,0x0B22,0x0A82,0x09EB,0x095D,0x08D6,0x0857,0x07DF,0x076E,0x0703,
    0x069F,0x063F,0x05E6,0x0591,0x0541,0x04F6,0x04AE,0x046B,0x042C,0x03F0,0x03B7,0x0382,
    0x034F,0x0320,0x02F3,0x02C8,0x02A1,0x027B,0x0257,0x0236,0x0216,0x01F8,0x01DC,0x01C1,
    0x01A8,0x0190,0x0179,0x0164,0x0150,0x013D,0x012C,0x011B,0x010B,0x00FC,0x00EE,0x00E0,
    0x00D4,0x00C8,0x00BD,0x00B2,0x00A8,0x009F,0x0096,0x008D,0x0085,0x007E,0x0077,0x0070,
    0x006A,0x0064,0x005E,0x0059,0x0054,0x004F,0x004B,0x0047,0x0043,0x003F,0x003B,0x0038,
    0x0035,0x0032,0x002F,0x002D,0x002A,0x0028,0x0025,0x0023,0x0021,0x001F,0x001E,0x001C,
    0x001A,0x0019,0x0018,0x0016,0x0015,0x0014,0x0013,0x0012,0x0011,0x0010,0x000F,0x000E,
];

/// La del Fast Tracker, para los modulos de la 1.7 en adelante que la piden.
#[rustfmt::skip]
const NOTAS_FTC: [u16; 96] = [
    0x0D10,0x0C58,0x0BA0,0x0B00,0x0A60,0x09C8,0x0940,0x08B8,0x0840,0x07C0,0x0750,0x06F0,
    0x0688,0x062C,0x05D0,0x0580,0x0530,0x04E4,0x04A0,0x045C,0x0420,0x03E0,0x03A8,0x0378,
    0x0344,0x0316,0x02E8,0x02C0,0x0298,0x0272,0x0250,0x022E,0x0210,0x01F0,0x01D4,0x01BC,
    0x01A2,0x018B,0x0174,0x0160,0x014C,0x0139,0x0128,0x0117,0x0108,0x00F8,0x00EA,0x00DE,
    0x00D1,0x00C5,0x00BA,0x00B0,0x00A6,0x009C,0x0094,0x008B,0x0084,0x007C,0x0075,0x006F,
    0x0068,0x0062,0x005D,0x0058,0x0053,0x004E,0x004A,0x0045,0x0042,0x003E,0x003A,0x0037,
    0x0034,0x0031,0x002E,0x002C,0x0029,0x0027,0x0025,0x0022,0x0021,0x001F,0x001D,0x001B,
    0x001A,0x0018,0x0017,0x0016,0x0014,0x0013,0x0012,0x0011,0x0010,0x000F,0x000E,0x000D,
];

/// La de Sound Tracker (y la de Sound Tracker Pro, que es la misma): es la
/// de arriba salvo dos notas.
#[rustfmt::skip]
const NOTAS_STK: [u16; 96] = [
    0x0EF8,0x0E10,0x0D60,0x0C80,0x0BD8,0x0B28,0x0A88,0x09F0,0x0960,0x08E0,0x0858,0x07E0,
    0x077C,0x0708,0x06B0,0x0640,0x05EC,0x0594,0x0544,0x04F8,0x04B0,0x0470,0x042C,0x03F0,
    0x03BE,0x0384,0x0358,0x0320,0x02F6,0x02CA,0x02A2,0x027C,0x0258,0x0238,0x0216,0x01F8,
    0x01DF,0x01C2,0x01AC,0x0190,0x017B,0x0165,0x0151,0x013E,0x012C,0x011C,0x010B,0x00FC,
    0x00EF,0x00E1,0x00D6,0x00C8,0x00BD,0x00B2,0x00A8,0x009F,0x0096,0x008E,0x0085,0x007E,
    0x0077,0x0070,0x006B,0x0064,0x005E,0x0059,0x0054,0x004F,0x004B,0x0047,0x0042,0x003F,
    0x003B,0x0038,0x0035,0x0032,0x002F,0x002C,0x002A,0x0027,0x0025,0x0023,0x0021,0x001F,
    0x001D,0x001C,0x001A,0x0019,0x0017,0x0016,0x0015,0x0013,0x0012,0x0011,0x0010,0x000F,
];

#[rustfmt::skip]
const NOTAS_ASM_VIEJA: [u16; 96] = [
    0x0D3E,0x0C80,0x0BCC,0x0B22,0x0A82,0x09EC,0x095C,0x08D6,0x0858,0x07E0,0x076E,0x0704,
    0x069F,0x0640,0x05E6,0x0591,0x0541,0x04F6,0x04AE,0x046B,0x042C,0x03F0,0x03B7,0x0382,
    0x034F,0x0320,0x02F3,0x02C8,0x02A1,0x027B,0x0257,0x0236,0x0216,0x01F8,0x01DC,0x01C1,
    0x01A8,0x0190,0x0179,0x0164,0x0150,0x013D,0x012C,0x011B,0x010B,0x00FC,0x00EE,0x00E0,
    0x00D4,0x00C8,0x00BD,0x00B2,0x00A8,0x009F,0x0096,0x008D,0x0085,0x007E,0x0077,0x0070,
    0x006A,0x0064,0x005E,0x0059,0x0054,0x0050,0x004B,0x0047,0x0043,0x003F,0x003C,0x0038,
    0x0035,0x0032,0x002F,0x002D,0x002A,0x0028,0x0026,0x0024,0x0022,0x0020,0x001E,0x001D,
    0x001B,0x001A,0x0019,0x0018,0x0015,0x0014,0x0013,0x0012,0x0011,0x0010,0x000F,0x000E,
];
#[rustfmt::skip]
const NOTAS_ASM: [u16; 96] = [
    0x0D10,0x0C55,0x0BA4,0x0AFC,0x0A5F,0x09CA,0x093D,0x08B8,0x083B,0x07C5,0x0755,0x06EC,
    0x0688,0x062A,0x05D2,0x057E,0x052F,0x04E5,0x049E,0x045C,0x041D,0x03E2,0x03AB,0x0376,
    0x0344,0x0315,0x02E9,0x02BF,0x0298,0x0272,0x024F,0x022E,0x020F,0x01F1,0x01D5,0x01BB,
    0x01A2,0x018B,0x0174,0x0160,0x014C,0x0139,0x0128,0x0117,0x0107,0x00F9,0x00EB,0x00DD,
    0x00D1,0x00C5,0x00BA,0x00B0,0x00A6,0x009D,0x0094,0x008C,0x0084,0x007C,0x0075,0x006F,
    0x0069,0x0063,0x005D,0x0058,0x0053,0x004E,0x004A,0x0046,0x0042,0x003E,0x003B,0x0037,
    0x0034,0x0031,0x002F,0x002C,0x0029,0x0027,0x0025,0x0023,0x0021,0x001F,0x001D,0x001C,
    0x001A,0x0019,0x0017,0x0016,0x0015,0x0014,0x0012,0x0011,0x0010,0x000F,0x000E,0x000D,
];
#[rustfmt::skip]
const NOTAS_ASC: [u16; 96] = [
    0x0EDC,0x0E07,0x0D3E,0x0C80,0x0BCC,0x0B22,0x0A82,0x09EC,0x095C,0x08D6,0x0858,0x07E0,
    0x076E,0x0704,0x069F,0x0640,0x05E6,0x0591,0x0541,0x04F6,0x04AE,0x046B,0x042C,0x03F0,
    0x03B7,0x0382,0x034F,0x0320,0x02F3,0x02C8,0x02A1,0x027B,0x0257,0x0236,0x0216,0x01F8,
    0x01DC,0x01C1,0x01A8,0x0190,0x0179,0x0164,0x0150,0x013D,0x012C,0x011B,0x010B,0x00FC,
    0x00EE,0x00E0,0x00D4,0x00C8,0x00BD,0x00B2,0x00A8,0x009F,0x0096,0x008D,0x0085,0x007E,
    0x0077,0x0070,0x006A,0x0064,0x005E,0x0059,0x0054,0x0050,0x004B,0x0047,0x0043,0x003F,
    0x003C,0x0038,0x0035,0x0032,0x002F,0x002D,0x002A,0x0028,0x0026,0x0024,0x0022,0x0020,
    0x001E,0x001C,0x001A,0x0019,0x0017,0x0016,0x0015,0x0014,0x0013,0x0012,0x0011,0x0010,
];

/// La «real» (afinada de verdad). La vieja solo se diferencia en una nota.
#[rustfmt::skip]
const NOTAS_REAL: [u16; 96] = [
    0x0CDA,0x0C22,0x0B73,0x0ACF,0x0A33,0x09A1,0x0917,0x0894,0x0819,0x07A4,0x0737,0x06CF,
    0x066D,0x0611,0x05BA,0x0567,0x051A,0x04D0,0x048B,0x044A,0x040C,0x03D2,0x039B,0x0367,
    0x0337,0x0308,0x02DD,0x02B4,0x028D,0x0268,0x0246,0x0225,0x0206,0x01E9,0x01CE,0x01B4,
    0x019B,0x0184,0x016E,0x015A,0x0146,0x0134,0x0123,0x0112,0x0103,0x00F5,0x00E7,0x00DA,
    0x00CE,0x00C2,0x00B7,0x00AD,0x00A3,0x009A,0x0091,0x0089,0x0082,0x007A,0x0073,0x006D,
    0x0067,0x0061,0x005C,0x0056,0x0052,0x004D,0x0049,0x0045,0x0041,0x003D,0x003A,0x0036,
    0x0033,0x0031,0x002E,0x002B,0x0029,0x0027,0x0024,0x0022,0x0020,0x001F,0x001D,0x001B,
    0x001A,0x0018,0x0017,0x0016,0x0014,0x0013,0x0012,0x0011,0x0010,0x000F,0x000E,0x000D,
];

/// La tabla de volumenes de las versiones 3.3 y 3.4 (la de las siguientes
/// es un redondeo y se calcula).
#[rustfmt::skip]
const VOLUMEN_VIEJO: [[u8; 16]; 16] = [
    [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
    [0,0,0,0,0,0,0,0,1,1,1,1,1,1,1,1],
    [0,0,0,0,0,0,1,1,1,1,1,2,2,2,2,2],
    [0,0,0,0,1,1,1,1,2,2,2,2,3,3,3,3],
    [0,0,0,0,1,1,1,2,2,2,3,3,3,4,4,4],
    [0,0,0,1,1,1,2,2,3,3,3,4,4,4,5,5],
    [0,0,0,1,1,2,2,3,3,3,4,4,5,5,6,6],
    [0,0,1,1,2,2,3,3,4,4,5,5,6,6,7,7],
    [0,0,1,1,2,2,3,3,4,5,5,6,6,7,7,8],
    [0,0,1,1,2,3,3,4,5,5,6,6,7,8,8,9],
    [0,0,1,2,2,3,4,4,5,6,6,7,8,8,9,10],
    [0,0,1,2,3,3,4,5,6,6,7,8,9,9,10,11],
    [0,0,1,2,3,4,4,5,6,7,8,8,9,10,11,12],
    [0,0,1,2,3,4,5,6,7,7,8,9,10,11,12,13],
    [0,0,1,2,3,4,5,6,7,8,9,10,11,12,13,14],
    [0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15],
];

/// La tabla de volumenes desde la 3.5, tal como la genera la rutina
/// original: pasos de 17/256 por nivel (uno mas desde el nivel 8) y
/// redondeo.
fn volumen_nuevo(volumen: u8, amplitud: u8) -> u8 {
    let paso = 17 * volumen as u32 + if volumen >= 8 { 1 } else { 0 };
    ((paso * amplitud as u32 + 128) >> 8) as u8
}

// ---------------------------------------------------------------------------
// Pro Tracker 3
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct CanalPt3 {
    dir: usize,
    ornamento: usize,
    sample: usize,
    tono: u16,
    bucle_ornamento: u8,
    largo_ornamento: u8,
    pos_ornamento: u8,
    bucle_sample: u8,
    largo_sample: u8,
    pos_sample: u8,
    volumen: u8,
    saltar: u8,
    nota: u8,
    desliza_a_nota: u8,
    amplitud: u8,
    con_envolvente: bool,
    activo: bool,
    gliss_simple: bool,
    desliz_amplitud: i8,
    desliz_ruido: u8,
    desliz_envolvente: i8,
    cuenta_desliz: u8,
    onoff: u8,
    retardo_on: u8,
    retardo_off: u8,
    retardo_desliz: u8,
    desliz_tono: i16,
    acumulado: u16,
    paso_desliz: i16,
    delta: i16,
    cuenta_salto: u8,
}

#[derive(Clone)]
struct Pt3 {
    d: Datos,
    version: u8,
    tabla: u8,
    c: [CanalPt3; 3],
    retardo: u8,
    cuenta: u8,
    posicion: u8,
    ruido_base: u8,
    ruido_mas: u8,
    env_base: u16,
    env_desliz: i16,
    env_paso: i16,
    env_retardo: u8,
    env_cuenta: u8,
    forma: Option<u8>,
    /// Para el segundo chip de un modulo TurboSound de la 3.7: toca el
    /// patron «en espejo» (este numero menos uno menos el del primero).
    espejo: Option<u8>,
}

impl Pt3 {
    fn nota(&self, n: u8) -> u16 {
        let n = n.min(95) as usize;
        match self.tabla {
            0 if self.version <= 3 => NOTAS_PT_VIEJA[n],
            0 => NOTAS_PT[n],
            1 => NOTAS_ST[n],
            2 if self.version <= 3 => NOTAS_ASM_VIEJA[n],
            2 => NOTAS_ASM[n],
            // La real vieja solo cambia la nota 43.
            _ if self.version <= 3 && n == 43 => 0x0113,
            _ => NOTAS_REAL[n],
        }
    }

    fn poner_ornamento(&mut self, canal: usize, n: u8) {
        let p = self.d.w(0xA9 + (n as usize & 15) * 2) as usize;
        let c = &mut self.c[canal];
        c.bucle_ornamento = self.d.b(p);
        c.largo_ornamento = self.d.b(p + 1);
        c.ornamento = p + 2;
    }

    fn poner_sample(&mut self, canal: usize, n: u8) {
        let p = self.d.w(0x69 + (n as usize & 31) * 2) as usize;
        let c = &mut self.c[canal];
        c.bucle_sample = self.d.b(p);
        c.largo_sample = self.d.b(p + 1);
        c.sample = p + 2;
    }

    fn poner_posicion(&mut self) {
        // La lista de posiciones guarda el numero de patron por tres.
        let mut patron = self.d.b(0xC9 + self.posicion as usize) as usize;
        if let Some(m) = self.espejo {
            patron = (m as usize).saturating_sub(1 + patron / 3) * 3;
        }
        let tabla = self.d.w(0x67) as usize + patron * 2;
        for (i, c) in self.c.iter_mut().enumerate() {
            c.dir = self.d.w(tabla + i * 2) as usize;
        }
    }

    fn empezar(&mut self) {
        self.c = Default::default();
        self.retardo = self.d.b(0x64);
        self.cuenta = 1;
        self.posicion = 0;
        self.ruido_base = 0;
        self.ruido_mas = 0;
        self.env_base = 0;
        self.env_desliz = 0;
        self.env_paso = 0;
        self.env_retardo = 0;
        self.env_cuenta = 0;
        self.forma = None;
        self.poner_posicion();
        for i in 0..3 {
            self.poner_ornamento(i, 0);
            self.poner_sample(i, 1);
            self.c[i].volumen = 15;
            self.c[i].cuenta_salto = 1;
        }
    }

    /// Lee las ordenes de un canal hasta su siguiente nota.
    fn interpretar(&mut self, i: usize) {
        let nota_previa = self.c[i].nota;
        let desliz_previo = self.c[i].desliz_tono;
        // El orden en que han salido los efectos 1 a 9: sus parametros van
        // detras de la nota, en orden inverso.
        let mut bandera = [0u8; 10];
        let mut cuantos = 0u8;
        // Un tope de ordenes, por si el fichero esta roto y no acaba.
        for _ in 0..512 {
            let dir = self.c[i].dir;
            let b = self.d.b(dir);
            let mut fin = false;
            match b {
                0xF0..=0xFF => {
                    self.poner_ornamento(i, b - 0xF0);
                    self.c[i].dir += 1;
                    let s = self.d.b(self.c[i].dir) / 2;
                    self.poner_sample(i, s);
                    self.c[i].con_envolvente = false;
                    self.c[i].pos_ornamento = 0;
                }
                0xD1..=0xEF => self.poner_sample(i, b - 0xD0),
                0xD0 => fin = true,
                0xC1..=0xCF => self.c[i].volumen = b - 0xC0,
                0xC0 | 0x50..=0xAF => {
                    let c = &mut self.c[i];
                    c.pos_sample = 0;
                    c.desliz_amplitud = 0;
                    c.desliz_ruido = 0;
                    c.desliz_envolvente = 0;
                    c.pos_ornamento = 0;
                    c.cuenta_desliz = 0;
                    c.desliz_tono = 0;
                    c.acumulado = 0;
                    c.onoff = 0;
                    c.activo = b != 0xC0;
                    if b != 0xC0 {
                        c.nota = b - 0x50;
                    }
                    fin = true;
                }
                0xB2..=0xBF | 0x11..=0x1F => {
                    self.forma = Some(if b >= 0xB2 { b - 0xB1 } else { b - 0x10 });
                    let dir = self.c[i].dir;
                    self.env_base = (self.d.b(dir + 1) as u16) << 8 | self.d.b(dir + 2) as u16;
                    self.c[i].dir += 2;
                    self.c[i].con_envolvente = true;
                    self.env_desliz = 0;
                    self.env_cuenta = 0;
                    if b < 0x20 {
                        self.c[i].dir += 1;
                        let s = self.d.b(self.c[i].dir) / 2;
                        self.poner_sample(i, s);
                    }
                    self.c[i].pos_ornamento = 0;
                }
                0xB1 => {
                    self.c[i].dir += 1;
                    self.c[i].saltar = self.d.b(self.c[i].dir);
                }
                0xB0 => {
                    self.c[i].con_envolvente = false;
                    self.c[i].pos_ornamento = 0;
                }
                0x40..=0x4F => {
                    self.poner_ornamento(i, b - 0x40);
                    self.c[i].pos_ornamento = 0;
                }
                0x20..=0x3F => self.ruido_base = b - 0x20,
                0x10 => {
                    self.c[i].con_envolvente = false;
                    self.c[i].dir += 1;
                    let s = self.d.b(self.c[i].dir) / 2;
                    self.poner_sample(i, s);
                    self.c[i].pos_ornamento = 0;
                }
                1..=5 | 8 | 9 => {
                    cuantos += 1;
                    bandera[b as usize] = cuantos;
                }
                _ => {}
            }
            self.c[i].dir += 1;
            if fin {
                break;
            }
        }
        while cuantos > 0 {
            let dir = self.c[i].dir;
            if cuantos == bandera[1] {
                // Deslizamiento de tono.
                let c = &mut self.c[i];
                c.retardo_desliz = self.d.b(dir);
                c.cuenta_desliz = c.retardo_desliz;
                c.paso_desliz = self.d.w(dir + 1) as i16;
                c.dir += 3;
                c.gliss_simple = true;
                c.onoff = 0;
                if c.cuenta_desliz == 0 && self.version >= 7 {
                    c.cuenta_desliz = 1;
                }
            } else if cuantos == bandera[2] {
                // Portamento: de la nota anterior a la nueva.
                let nueva = self.c[i].nota;
                let delta = self.nota(nueva) as i16 - self.nota(nota_previa) as i16;
                let c = &mut self.c[i];
                c.gliss_simple = false;
                c.onoff = 0;
                c.retardo_desliz = self.d.b(dir);
                c.cuenta_desliz = c.retardo_desliz;
                c.paso_desliz = (self.d.w(dir + 3) as i16).wrapping_abs();
                c.dir += 5;
                c.delta = delta;
                c.desliza_a_nota = nueva;
                c.nota = nota_previa;
                if self.version >= 6 {
                    c.desliz_tono = desliz_previo;
                }
                if c.delta.wrapping_sub(c.desliz_tono) < 0 {
                    c.paso_desliz = c.paso_desliz.wrapping_neg();
                }
            } else if cuantos == bandera[3] {
                self.c[i].pos_sample = self.d.b(dir);
                self.c[i].dir += 1;
            } else if cuantos == bandera[4] {
                self.c[i].pos_ornamento = self.d.b(dir);
                self.c[i].dir += 1;
            } else if cuantos == bandera[5] {
                // Vibrato: el canal se enciende y se apaga.
                let c = &mut self.c[i];
                c.retardo_on = self.d.b(dir);
                c.retardo_off = self.d.b(dir + 1);
                c.dir += 2;
                c.onoff = c.retardo_on;
                c.cuenta_desliz = 0;
                c.desliz_tono = 0;
            } else if cuantos == bandera[8] {
                // Deslizamiento de la envolvente.
                self.env_retardo = self.d.b(dir);
                self.env_cuenta = self.env_retardo;
                self.env_paso = self.d.w(dir + 1) as i16;
                self.c[i].dir += 3;
            } else if cuantos == bandera[9] {
                self.retardo = self.d.b(dir);
                self.c[i].dir += 1;
            }
            cuantos -= 1;
        }
        self.c[i].cuenta_salto = self.c[i].saltar;
    }

    /// Lo que hace un canal en un cuadro. Devuelve lo que suma a la
    /// envolvente.
    fn canal(&mut self, i: usize, mezcla: &mut u8) -> i16 {
        let mut a_la_envolvente = 0i16;
        if self.c[i].activo {
            let c = &self.c[i];
            let p = c.sample + c.pos_sample as usize * 4;
            let (b0, b1) = (self.d.b(p), self.d.b(p + 1));
            let mut tono = self.d.w(p + 2).wrapping_add(c.acumulado);
            let orn = self.d.b(c.ornamento + c.pos_ornamento as usize) as i8;
            let nota = (c.nota as i16 + orn as i16).clamp(0, 95) as u8;
            let base = self.nota(nota);
            let c = &mut self.c[i];
            if b1 & 0x40 != 0 {
                c.acumulado = tono;
            }
            tono = tono.wrapping_add(c.desliz_tono as u16).wrapping_add(base) & 0x0FFF;
            c.tono = tono;
            if c.cuenta_desliz > 0 {
                c.cuenta_desliz -= 1;
                if c.cuenta_desliz == 0 {
                    c.desliz_tono = c.desliz_tono.wrapping_add(c.paso_desliz);
                    c.cuenta_desliz = c.retardo_desliz;
                    if !c.gliss_simple
                        && ((c.paso_desliz < 0 && c.desliz_tono <= c.delta) || (c.paso_desliz >= 0 && c.desliz_tono >= c.delta))
                    {
                        c.nota = c.desliza_a_nota;
                        c.cuenta_desliz = 0;
                        c.desliz_tono = 0;
                    }
                }
            }
            let mut amplitud = (b1 & 15) as i16;
            if b0 & 0x80 != 0 {
                if b0 & 0x40 != 0 {
                    if c.desliz_amplitud < 15 {
                        c.desliz_amplitud += 1;
                    }
                } else if c.desliz_amplitud > -15 {
                    c.desliz_amplitud -= 1;
                }
            }
            amplitud = (amplitud + c.desliz_amplitud as i16).clamp(0, 15);
            let mut amplitud =
                if self.version <= 4 { VOLUMEN_VIEJO[c.volumen as usize & 15][amplitud as usize] } else { volumen_nuevo(c.volumen & 15, amplitud as u8) };
            if b0 & 1 == 0 && c.con_envolvente {
                amplitud |= 16;
            }
            c.amplitud = amplitud;
            if b1 & 0x80 != 0 {
                let j = if b0 & 0x20 != 0 { ((b0 >> 1) | 0xF0) as i8 } else { ((b0 >> 1) & 15) as i8 }.wrapping_add(c.desliz_envolvente);
                if b1 & 0x20 != 0 {
                    c.desliz_envolvente = j;
                }
                a_la_envolvente = j as i16;
            } else {
                self.ruido_mas = (b0 >> 1).wrapping_add(c.desliz_ruido);
                if b1 & 0x20 != 0 {
                    c.desliz_ruido = self.ruido_mas;
                }
            }
            *mezcla |= (b1 >> 1) & 0x48;
            c.pos_sample = c.pos_sample.wrapping_add(1);
            if c.pos_sample >= c.largo_sample {
                c.pos_sample = c.bucle_sample;
            }
            c.pos_ornamento = c.pos_ornamento.wrapping_add(1);
            if c.pos_ornamento >= c.largo_ornamento {
                c.pos_ornamento = c.bucle_ornamento;
            }
        } else {
            self.c[i].amplitud = 0;
        }
        *mezcla >>= 1;
        let c = &mut self.c[i];
        if c.onoff > 0 {
            c.onoff -= 1;
            if c.onoff == 0 {
                c.activo = !c.activo;
                c.onoff = if c.activo { c.retardo_on } else { c.retardo_off };
            }
        }
        a_la_envolvente
    }

    fn cuadro(&mut self) -> Cuadro {
        let mut q = Cuadro::default();
        self.cuenta = self.cuenta.wrapping_sub(1);
        if self.cuenta == 0 {
            for i in 0..3 {
                self.c[i].cuenta_salto = self.c[i].cuenta_salto.wrapping_sub(1);
                if self.c[i].cuenta_salto != 0 {
                    continue;
                }
                // El canal A manda: un cero en su patron es el final.
                if i == 0 && self.d.b(self.c[0].dir) == 0 {
                    self.posicion = self.posicion.wrapping_add(1);
                    if self.posicion >= self.d.b(0x65) || self.d.b(0xC9 + self.posicion as usize) == 0xFF {
                        self.posicion = self.d.b(0x66);
                        if self.posicion >= self.d.b(0x65) {
                            self.posicion = 0;
                        }
                        q.vuelta = true;
                    }
                    self.poner_posicion();
                    self.ruido_base = 0;
                }
                self.interpretar(i);
            }
            self.cuenta = self.retardo;
        }
        let mut mezcla = 0u8;
        let mut suma_env = 0i16;
        for i in 0..3 {
            suma_env = suma_env.wrapping_add(self.canal(i, &mut mezcla));
        }
        for i in 0..3 {
            q.reg[i * 2] = self.c[i].tono as u8;
            q.reg[i * 2 + 1] = (self.c[i].tono >> 8) as u8;
            q.reg[8 + i] = self.c[i].amplitud;
        }
        q.reg[6] = self.ruido_base.wrapping_add(self.ruido_mas) & 31;
        q.reg[7] = mezcla;
        let env = self.env_base.wrapping_add(suma_env as u16).wrapping_add(self.env_desliz as u16);
        q.reg[11] = env as u8;
        q.reg[12] = (env >> 8) as u8;
        q.forma = self.forma.take();
        if self.env_cuenta > 0 {
            self.env_cuenta -= 1;
            if self.env_cuenta == 0 {
                self.env_cuenta = self.env_retardo;
                self.env_desliz = self.env_desliz.wrapping_add(self.env_paso);
            }
        }
        q
    }
}

/// Un `.ts`: dos modulos seguidos, uno por chip, y al final un pie de 16
/// bytes con la marca y el largo de cada uno y `02TS`. Devuelve los dos.
pub fn partes_ts(d: &[u8]) -> Option<(&[u8], &[u8])> {
    let pie = d.len().checked_sub(16)?;
    let p = &d[pie..];
    if &p[12..16] != b"02TS" || p[3] != b'!' || p[9] != b'!' {
        return None;
    }
    let (uno, dos) = (u16::from_le_bytes([p[4], p[5]]) as usize, u16::from_le_bytes([p[10], p[11]]) as usize);
    (uno + dos == pie && uno > 0 && dos > 0).then(|| (&d[..uno], &d[uno..pie]))
}

pub fn es_pt3(d: &[u8]) -> bool {
    d.len() > 0xCA && (d.starts_with(b"ProTracker 3.") || d.starts_with(b"Vortex Tracker II"))
}

// ---------------------------------------------------------------------------
// Pro Tracker 1
// ---------------------------------------------------------------------------

/// Lo que ocupa la cabecera de un PT1 sin la lista de posiciones.
const PT1_CABEZA: usize = 0x63;
/// Los ornamentos del PT1 no dicen su largo: son 64 lineas siempre.
const PT1_ORNAMENTO: usize = 64;

#[derive(Clone, Default)]
struct CanalPt1 {
    dir: usize,
    cuenta: u8,
    periodo: u8,
    activo: bool,
    con_envolvente: bool,
    nota: u8,
    sample: u8,
    /// La misma posicion vale para el sample y para el ornamento.
    pos_sample: u8,
    ornamento: u8,
    volumen: u8,
}

#[derive(Clone)]
struct Pt1 {
    d: Datos,
    c: [CanalPt1; 3],
    retardo: u8,
    cuenta: u8,
    posicion: u8,
    posiciones: u8,
    bucle: u8,
    ruido: u8,
    env_tono: u16,
    forma: Option<u8>,
}

impl Pt1 {
    fn sample(&self, n: u8) -> usize {
        self.d.w(3 + (n as usize & 15) * 2) as usize
    }

    fn ornamento(&self, n: u8) -> usize {
        self.d.w(0x23 + (n as usize & 15) * 2) as usize
    }

    /// Una linea de un sample: nivel, ruido, mascaras y vibrato. Los
    /// indices van en un byte, como en el tracker.
    fn linea_sample(&self, n: u8, pos: u8) -> LineaPt2 {
        let p = self.sample(n);
        if p == 0 {
            return LineaPt2::default();
        }
        let en = p + 2 + (pos.wrapping_mul(3)) as usize;
        let (a, b, c) = (self.d.b(en), self.d.b(en + 1), self.d.b(en + 2));
        let v = (((a & 0xF0) as i16) << 4) | c as i16;
        LineaPt2 { sin_ruido: b & 0x80 != 0, sin_tono: b & 0x40 != 0, ruido: b & 31, nivel: a & 15, vibrato: if b & 0x20 != 0 { v } else { -v } }
    }

    fn largo_y_vuelta(&self, p: usize) -> (u8, u8) {
        if p == 0 {
            return (1, 0);
        }
        let largo = self.d.b(p);
        (largo.max(1), self.d.b(p + 1).min(largo))
    }

    fn poner_posicion(&mut self) {
        let patron = self.d.b(PT1_CABEZA + self.posicion as usize) as usize;
        let tabla = self.d.w(0x43) as usize + patron * 6;
        for (i, c) in self.c.iter_mut().enumerate() {
            c.dir = self.d.w(tabla + i * 2) as usize;
            c.cuenta = 0;
            c.periodo = 0;
        }
    }

    fn empezar(&mut self) {
        self.c = Default::default();
        self.retardo = self.d.b(0).max(1);
        self.cuenta = 1;
        self.posicion = 0;
        self.ruido = 0;
        self.env_tono = 0;
        self.forma = None;
        for c in self.c.iter_mut() {
            c.volumen = 15;
        }
        self.poner_posicion();
    }

    /// El canal A manda: un 0xFF en su flujo es el final del patron.
    fn hay_linea(&self) -> bool {
        for (i, c) in self.c.iter().enumerate() {
            if c.cuenta != 0 {
                continue;
            }
            if c.dir >= self.d.0.len() || (i == 0 && self.d.b(c.dir) == 0xFF) {
                return false;
            }
        }
        true
    }

    fn interpretar(&mut self, i: usize) {
        let mut dir = self.c[i].dir;
        while dir < self.d.0.len() {
            let orden = self.d.b(dir);
            dir += 1;
            match orden {
                0x00..=0x5F => {
                    let c = &mut self.c[i];
                    c.activo = true;
                    c.nota = orden;
                    c.pos_sample = 0;
                    break;
                }
                0x60..=0x6F => self.c[i].sample = orden - 0x60,
                0x70..=0x7F => self.c[i].ornamento = orden - 0x70,
                0x80 => {
                    self.c[i].activo = false;
                    break;
                }
                0x81 => self.c[i].con_envolvente = false,
                0x82..=0x8F => {
                    self.forma = Some(orden - 0x81);
                    self.env_tono = self.d.w(dir);
                    dir += 2;
                    self.c[i].con_envolvente = true;
                }
                0x90 => break,
                0x91..=0xA0 => self.retardo = (orden - 0x91).max(1),
                0xA1..=0xB0 => self.c[i].volumen = orden - 0xA1,
                _ => self.c[i].periodo = orden - 0xB1,
            }
        }
        self.c[i].dir = dir;
    }

    fn canal(&mut self, i: usize, mezcla: &mut u8) -> (u16, u8) {
        let c = self.c[i].clone();
        if !c.activo {
            return (0, 0);
        }
        let (largo_s, vuelta_s) = self.largo_y_vuelta(self.sample(c.sample));
        let linea = self.linea_sample(c.sample, c.pos_sample);
        // El ornamento no lleva largo: son 64 lineas, y va con la misma
        // posicion que el sample.
        let p_orn = self.ornamento(c.ornamento);
        let orn = if p_orn == 0 { 0 } else { self.d.b(p_orn + (c.pos_sample as usize % PT1_ORNAMENTO)) as i8 };
        let nota = (c.nota as i32 + orn as i32).clamp(0, 95) as usize;
        // La nota 46 lleva un ciclo de mas: es como lo hacia el tracker.
        let mas = if nota == 46 { 1 } else { 0 };
        let tono = (NOTAS_ST[nota] as i32 + linea.vibrato as i32 + mas) as u16 & 0x0FFF;
        if linea.sin_tono {
            *mezcla |= 1 << i;
        }
        let mut amplitud = volumen_nuevo(c.volumen, linea.nivel).min(15);
        if c.con_envolvente {
            amplitud |= 0x10;
        }
        if linea.sin_ruido {
            *mezcla |= 8 << i;
        } else {
            self.ruido = linea.ruido & 31;
        }
        let c = &mut self.c[i];
        c.pos_sample = c.pos_sample.wrapping_add(1);
        if c.pos_sample >= largo_s {
            c.pos_sample = vuelta_s;
        }
        (tono, amplitud)
    }

    fn cuadro(&mut self) -> Cuadro {
        let mut q = Cuadro::default();
        self.cuenta = self.cuenta.wrapping_sub(1);
        if self.cuenta == 0 {
            if !self.hay_linea() {
                self.posicion = self.posicion.wrapping_add(1);
                if self.posicion >= self.posiciones {
                    self.posicion = if self.bucle < self.posiciones { self.bucle } else { 0 };
                    q.vuelta = true;
                }
                self.poner_posicion();
            }
            for i in 0..3 {
                if self.c[i].cuenta != 0 {
                    self.c[i].cuenta -= 1;
                    continue;
                }
                self.interpretar(i);
                self.c[i].cuenta = self.c[i].periodo;
            }
            self.cuenta = self.retardo;
        }
        let mut mezcla = 0u8;
        for i in 0..3 {
            let (tono, amplitud) = self.canal(i, &mut mezcla);
            q.reg[i * 2] = tono as u8;
            q.reg[i * 2 + 1] = (tono >> 8) as u8;
            q.reg[8 + i] = amplitud;
        }
        q.reg[6] = self.ruido;
        q.reg[7] = mezcla;
        q.reg[11] = self.env_tono as u8;
        q.reg[12] = (self.env_tono >> 8) as u8;
        q.forma = self.forma.take();
        q
    }
}

/// Si es un Pro Tracker 1: como el 2, pero con la cabecera mas corta.
pub fn es_pt1(d: &[u8]) -> bool {
    if d.len() < 256 {
        return false;
    }
    if !(2..=15).contains(&d[0]) || d[1] == 0 || d[2] == 0xFF {
        return false;
    }
    for n in 0..32 {
        if d[3 + n * 2 + 1] > 0x28 {
            return false;
        }
    }
    let patrones = u16::from_le_bytes([d[0x43], d[0x44]]) as usize;
    if patrones > 0x1FF {
        return false;
    }
    let Some(fin) = d[PT1_CABEZA..].iter().position(|b| *b == 0xFF) else {
        return false;
    };
    if fin == 0 || fin > 255 || d[PT1_CABEZA..PT1_CABEZA + fin].iter().any(|b| *b >= 32) {
        return false;
    }
    patrones == PT1_CABEZA + fin + 1
}

// ---------------------------------------------------------------------------
// Pro Tracker 2
// ---------------------------------------------------------------------------

/// Lo que ocupa la cabecera de un PT2 sin contar la lista de posiciones.
const PT2_CABEZA: usize = 0x83;
/// El sample y el ornamento con los que empieza cada canal.
const PT2_SAMPLE: u8 = 1;
const PT2_ORNAMENTO: u8 = 0;

#[derive(Clone, Default)]
struct CanalPt2 {
    /// Por donde va su trozo del patron, y cuantas lineas le quedan
    /// saltadas.
    dir: usize,
    cuenta: u8,
    periodo: u8,
    activo: bool,
    con_envolvente: bool,
    nota: u8,
    /// Mientras se desliza hacia una nota, la de salida sigue siendo esta.
    nota_previa: u8,
    sample: u8,
    pos_sample: u8,
    ornamento: u8,
    pos_ornamento: u8,
    volumen: u8,
    mas_ruido: i8,
    desliz: i16,
    desliza_a: Option<u8>,
    paso_desliz: i8,
}

#[derive(Clone)]
struct Pt2 {
    d: Datos,
    c: [CanalPt2; 3],
    retardo: u8,
    cuenta: u8,
    posicion: u8,
    /// Cuantas posiciones hay y a cual se vuelve.
    posiciones: u8,
    bucle: u8,
    /// Lo ultimo que se escribio en los registros que no se tocan cada
    /// cuadro.
    ruido: u8,
    env_tono: u16,
    forma: Option<u8>,
}

/// Una linea de un sample del PT2: tres bytes.
#[derive(Clone, Copy, Default)]
struct LineaPt2 {
    sin_ruido: bool,
    sin_tono: bool,
    ruido: u8,
    nivel: u8,
    vibrato: i16,
}

impl Pt2 {
    /// Donde empieza el sample `n` (su largo, su vuelta y sus lineas).
    fn sample(&self, n: u8) -> usize {
        self.d.w(3 + (n as usize & 31) * 2) as usize
    }

    fn ornamento(&self, n: u8) -> usize {
        self.d.w(0x43 + (n as usize & 15) * 2) as usize
    }

    /// Una linea del sample `n`. Los indices van en un byte: pasado el 85
    /// dan la vuelta, como en el tracker.
    fn linea_sample(&self, n: u8, pos: u8) -> LineaPt2 {
        let p = self.sample(n);
        if p == 0 {
            return LineaPt2::default();
        }
        let en = p + 2 + (pos.wrapping_mul(3)) as usize;
        let (a, b, c) = (self.d.b(en), self.d.b(en + 1), self.d.b(en + 2));
        let v = (((b & 0x0F) as i16) << 8) | c as i16;
        LineaPt2 { sin_ruido: a & 1 != 0, sin_tono: a & 2 != 0, ruido: a >> 3, nivel: b >> 4, vibrato: if a & 4 != 0 { v } else { -v } }
    }

    fn linea_ornamento(&self, n: u8, pos: u8) -> i8 {
        let p = self.ornamento(n);
        if p == 0 {
            return 0;
        }
        self.d.b(p + 2 + pos as usize) as i8
    }

    /// El largo y la vuelta de un sample o un ornamento.
    fn largo_y_vuelta(&self, p: usize) -> (u8, u8) {
        if p == 0 {
            return (1, 0);
        }
        let largo = self.d.b(p);
        (largo.max(1), self.d.b(p + 1).min(largo))
    }

    fn poner_posicion(&mut self) {
        let patron = self.d.b(PT2_CABEZA + self.posicion as usize) as usize;
        let tabla = self.d.w(0x63) as usize + patron * 6;
        for (i, c) in self.c.iter_mut().enumerate() {
            c.dir = self.d.w(tabla + i * 2) as usize;
            c.cuenta = 0;
            c.periodo = 0;
        }
    }

    fn empezar(&mut self) {
        self.c = Default::default();
        self.retardo = self.d.b(0).max(1);
        self.cuenta = 1;
        self.posicion = 0;
        self.ruido = 0;
        self.env_tono = 0;
        self.forma = None;
        for c in self.c.iter_mut() {
            c.volumen = 15;
            c.sample = PT2_SAMPLE;
            c.ornamento = PT2_ORNAMENTO;
        }
        self.poner_posicion();
    }

    /// Si en esta linea hay algo que tocar: el canal A manda, y un cero en
    /// su flujo es el final del patron.
    fn hay_linea(&self) -> bool {
        for (i, c) in self.c.iter().enumerate() {
            if c.cuenta != 0 {
                continue;
            }
            if c.dir >= self.d.0.len() || (i == 0 && self.d.b(c.dir) == 0) {
                return false;
            }
        }
        true
    }

    /// Lee las ordenes de un canal hasta su siguiente nota.
    fn interpretar(&mut self, i: usize) {
        // Si en la linea hay un deslizamiento hacia una nota, la nota que
        // suena sigue siendo la de antes.
        let mut hacia_nota = false;
        let mut dir = self.c[i].dir;
        let mut nueva_nota = None;
        let mut ordenes: Vec<(u8, i32, i32)> = Vec::new();
        while dir < self.d.0.len() {
            let orden = self.d.b(dir);
            dir += 1;
            match orden {
                0 => continue,
                0xE1..=0xFF => {
                    self.c[i].sample = orden - 0xE0;
                    self.c[i].pos_sample = 0;
                }
                0xE0 => {
                    // Callar: como una nota, pero sin nota.
                    self.c[i].activo = false;
                    self.c[i].desliz = 0;
                    self.c[i].paso_desliz = 0;
                    self.c[i].desliza_a = None;
                    self.c[i].pos_sample = 0;
                    self.c[i].pos_ornamento = 0;
                    break;
                }
                0x80..=0xDF => {
                    nueva_nota = Some(orden - 0x80);
                    break;
                }
                0x7F => ordenes.push((1, 0, 0)),
                0x71..=0x7E => {
                    let tono = self.d.w(dir);
                    dir += 2;
                    ordenes.push((0, (orden - 0x70) as i32, tono as i32));
                }
                0x70 => break,
                0x60..=0x6F => {
                    self.c[i].ornamento = orden - 0x60;
                    self.c[i].pos_ornamento = 0;
                }
                0x20..=0x5F => self.c[i].periodo = orden - 0x20,
                0x10..=0x1F => self.c[i].volumen = orden - 0x10,
                0x0F => {
                    self.retardo = self.d.b(dir).max(1);
                    dir += 1;
                }
                0x0E => {
                    let v = self.d.b(dir) as i8;
                    dir += 1;
                    ordenes.push((2, 0, v as i32));
                }
                0x0D => {
                    let paso = self.d.b(dir) as i8;
                    dir += 1;
                    // El limite (la nota a la que va) se guarda en la
                    // propia celda: aqui no hace falta.
                    dir += 2;
                    hacia_nota = true;
                    ordenes.push((3, 0, paso as i32));
                }
                0x0C => ordenes.push((4, 0, 0)),
                _ => {
                    let v = self.d.b(dir) as i8;
                    dir += 1;
                    ordenes.push((5, 0, v as i32));
                }
            }
        }
        self.c[i].dir = dir;
        // La nota se pone despues de saber si habia deslizamiento hacia nota.
        if let Some(n) = nueva_nota {
            let c = &mut self.c[i];
            c.activo = true;
            c.pos_sample = 0;
            c.pos_ornamento = 0;
            if !hacia_nota {
                c.nota_previa = n;
            }
            c.nota = n;
            c.desliz = 0;
            c.paso_desliz = 0;
            c.desliza_a = None;
        }
        for (clase, p1, p2) in ordenes {
            let c = &mut self.c[i];
            match clase {
                0 => {
                    self.forma = Some(p1 as u8);
                    self.env_tono = p2 as u16;
                    c.con_envolvente = true;
                }
                1 => c.con_envolvente = false,
                2 => {
                    c.paso_desliz = p2 as i8;
                    c.desliza_a = None;
                }
                3 => {
                    c.desliz = 0;
                    c.paso_desliz = p2 as i8;
                    c.desliza_a = Some(c.nota);
                }
                4 => c.paso_desliz = 0,
                _ => c.mas_ruido = p2 as i8,
            }
        }
    }

    /// Lo que suena un canal este cuadro.
    fn canal(&mut self, i: usize, mezcla: &mut u8) -> (u16, u8) {
        let c = self.c[i].clone();
        if !c.activo {
            return (0, 0);
        }
        let (largo_s, vuelta_s) = self.largo_y_vuelta(self.sample(c.sample));
        let (largo_o, vuelta_o) = self.largo_y_vuelta(self.ornamento(c.ornamento));
        let linea = self.linea_sample(c.sample, c.pos_sample);
        let orn = self.linea_ornamento(c.ornamento, c.pos_ornamento);
        // El tono: la nota mas el ornamento, y encima el deslizamiento y el
        // vibrato del sample.
        let nota = (c.nota_previa as i32 + orn as i32).clamp(0, 95) as usize;
        let tono = (NOTAS_ST[nota] as i32 + c.desliz as i32 + linea.vibrato as i32) as u16 & 0x0FFF;
        if linea.sin_tono {
            *mezcla |= 1 << i;
        }
        let paso = 17 * c.volumen as u32 + if c.volumen > 7 { 1 } else { 0 };
        let mut amplitud = ((paso * linea.nivel as u32) / 256).min(15) as u8;
        if c.con_envolvente {
            amplitud |= 0x10;
        }
        if linea.sin_ruido {
            *mezcla |= 8 << i;
        } else {
            self.ruido = (linea.ruido as i32 + c.mas_ruido as i32) as u8 & 31;
        }
        let c = &mut self.c[i];
        // Si ya ha llegado a la nota a la que iba, se queda en ella.
        if let Some(destino) = c.desliza_a {
            let desde = NOTAS_ST[(c.nota_previa as usize).min(95)] as i32;
            let hasta = NOTAS_ST[(destino as usize).min(95)] as i32;
            let queda = (hasta - desde) - (c.desliz as i32 + c.paso_desliz as i32);
            if (c.paso_desliz > 0 && queda <= 0) || (c.paso_desliz < 0 && queda >= 0) {
                c.nota = destino;
                c.nota_previa = destino;
                c.desliza_a = None;
                c.desliz = 0;
                c.paso_desliz = 0;
            }
        }
        c.desliz = c.desliz.wrapping_add(c.paso_desliz as i16);
        c.pos_sample = c.pos_sample.wrapping_add(1);
        if c.pos_sample >= largo_s {
            c.pos_sample = vuelta_s;
        }
        c.pos_ornamento = c.pos_ornamento.wrapping_add(1);
        if c.pos_ornamento >= largo_o {
            c.pos_ornamento = vuelta_o;
        }
        (tono, amplitud)
    }

    fn cuadro(&mut self) -> Cuadro {
        let mut q = Cuadro::default();
        self.cuenta = self.cuenta.wrapping_sub(1);
        if self.cuenta == 0 {
            if !self.hay_linea() {
                // Se acabo el patron: a la posicion siguiente.
                self.posicion = self.posicion.wrapping_add(1);
                if self.posicion >= self.posiciones {
                    self.posicion = if self.bucle < self.posiciones { self.bucle } else { 0 };
                    q.vuelta = true;
                }
                self.poner_posicion();
            }
            for i in 0..3 {
                if self.c[i].cuenta != 0 {
                    self.c[i].cuenta -= 1;
                    continue;
                }
                self.interpretar(i);
                self.c[i].cuenta = self.c[i].periodo;
            }
            self.cuenta = self.retardo;
        }
        let mut mezcla = 0u8;
        for i in 0..3 {
            let (tono, amplitud) = self.canal(i, &mut mezcla);
            q.reg[i * 2] = tono as u8;
            q.reg[i * 2 + 1] = (tono >> 8) as u8;
            q.reg[8 + i] = amplitud;
        }
        q.reg[6] = self.ruido;
        q.reg[7] = mezcla;
        q.reg[11] = self.env_tono as u8;
        q.reg[12] = (self.env_tono >> 8) as u8;
        q.forma = self.forma.take();
        q
    }
}

/// Si es un Pro Tracker 2: no lleva marca, asi que se mira que la cabecera
/// cuadre consigo misma (como hace ZXTune).
pub fn es_pt2(d: &[u8]) -> bool {
    if d.len() < PT2_CABEZA + 2 || d.len() < 100 {
        return false;
    }
    // El compas, el largo y la vuelta.
    if d[0] < 2 || d[1] == 0 || d[2] == 0xFF {
        return false;
    }
    // Los sitios de los samples y de los ornamentos caen dentro de lo que
    // puede ocupar un modulo.
    for n in 0..48 {
        if d[3 + n * 2 + 1] > 0x36 {
            return false;
        }
    }
    let patrones = u16::from_le_bytes([d[0x63], d[0x64]]) as usize;
    if patrones > 0x1FF {
        return false;
    }
    // La lista de posiciones acaba en 0xFF, todas son patrones que existen,
    // y los patrones empiezan justo detras.
    let Some(fin) = d[PT2_CABEZA..].iter().position(|b| *b == 0xFF) else {
        return false;
    };
    if fin == 0 || fin > 255 || d[PT2_CABEZA..PT2_CABEZA + fin].iter().any(|b| *b >= 32) {
        return false;
    }
    patrones == PT2_CABEZA + fin + 1
}

// ---------------------------------------------------------------------------
// Sound Tracker (compilado)
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct CanalStc {
    dir: usize,
    ornamento: usize,
    sample: usize,
    tono: u16,
    amplitud: u8,
    nota: u8,
    pos_sample: u8,
    saltar: u8,
    cuenta_salto: i16,
    /// Lo que le queda al sample por sonar: negativo, callado.
    cuenta_sample: i16,
    con_envolvente: bool,
}

#[derive(Clone)]
struct Stc {
    d: Datos,
    c: [CanalStc; 3],
    cuenta: u8,
    posicion: u8,
    transposicion: u8,
    ruido: u8,
    env: u8,
    forma: Option<u8>,
}

impl Stc {
    fn posiciones(&self) -> usize {
        self.d.w(1) as usize
    }

    /// Los ornamentos y los patrones llevan su numero delante y hay que
    /// buscarlos; los samples tambien.
    fn buscar(&self, desde: usize, largo: usize, numero: u8) -> usize {
        let mut p = desde;
        for _ in 0..256 {
            if self.d.b(p) == numero || p >= self.d.0.len() {
                break;
            }
            p += largo;
        }
        p
    }

    fn poner_ornamento(&mut self, i: usize, n: u8) {
        self.c[i].ornamento = self.buscar(self.d.w(3) as usize, 0x21, n) + 1;
    }

    fn poner_posicion(&mut self) {
        let p = self.posiciones() + 1 + self.posicion as usize * 2;
        self.transposicion = self.d.b(p + 1);
        let patron = self.buscar(self.d.w(5) as usize, 7, self.d.b(p));
        for (i, c) in self.c.iter_mut().enumerate() {
            c.dir = self.d.w(patron + 1 + i * 2) as usize;
        }
    }

    fn empezar(&mut self) {
        self.c = Default::default();
        self.cuenta = 1;
        self.posicion = 0;
        self.ruido = 0;
        self.env = 0;
        self.forma = None;
        self.poner_posicion();
        for i in 0..3 {
            self.c[i].cuenta_sample = -1;
            self.c[i].sample = 0x1C;
            self.poner_ornamento(i, 0);
        }
    }

    fn interpretar(&mut self, i: usize) {
        for _ in 0..512 {
            let b = self.d.b(self.c[i].dir);
            self.c[i].dir += 1;
            match b {
                0..=0x5F => {
                    let c = &mut self.c[i];
                    c.nota = b;
                    c.cuenta_sample = 32;
                    c.pos_sample = 0;
                    break;
                }
                0x60..=0x6F => self.c[i].sample = self.buscar(0x1B, 0x63, b - 0x60) + 1,
                0x70..=0x7F => {
                    self.poner_ornamento(i, b - 0x70);
                    self.c[i].con_envolvente = false;
                }
                0x80 => {
                    self.c[i].cuenta_sample = -1;
                    break;
                }
                0x81 => break,
                0x82 => {
                    self.poner_ornamento(i, 0);
                    self.c[i].con_envolvente = false;
                }
                0x83..=0x8E => {
                    self.forma = Some(b - 0x80);
                    self.env = self.d.b(self.c[i].dir);
                    self.c[i].dir += 1;
                    self.c[i].con_envolvente = true;
                    self.poner_ornamento(i, 0);
                }
                // 0xFF aqui solo sale si el fichero esta roto: se para.
                0xFF => {
                    self.c[i].dir -= 1;
                    break;
                }
                _ => self.c[i].saltar = b.wrapping_sub(0xA1),
            }
        }
        self.c[i].cuenta_salto = self.c[i].saltar as i16;
    }

    fn canal(&mut self, i: usize, mezcla: &mut u8) {
        let c = &mut self.c[i];
        if c.cuenta_sample >= 0 {
            c.cuenta_sample -= 1;
            c.pos_sample = (c.pos_sample + 1) & 31;
            if c.cuenta_sample == 0 {
                let vuelve = self.d.b(c.sample + 0x60);
                if vuelve != 0 {
                    // Como en ZXTune: vuelve al paso que dice, y el tramo que
                    // repite no pasa del final del sample.
                    c.pos_sample = vuelve & 31;
                    let hasta = (vuelve as i16 + self.d.b(c.sample + 0x61) as i16).min(32);
                    c.cuenta_sample = hasta - vuelve.min(32) as i16 + 1;
                } else {
                    c.cuenta_sample = -1;
                }
            }
        }
        if c.cuenta_sample >= 0 {
            let paso = (c.pos_sample.wrapping_sub(1) & 31) as usize;
            let p = c.sample + paso * 3;
            let (b0, b1, b2) = (self.d.b(p), self.d.b(p + 1), self.d.b(p + 2));
            if b1 & 0x80 != 0 {
                *mezcla |= 64;
            } else {
                self.ruido = b1 & 31;
            }
            if b1 & 0x40 != 0 {
                *mezcla |= 8;
            }
            // La transposicion y el ornamento pueden ser negativos.
            let nota = (c.nota as i16 + self.transposicion as i8 as i16 + self.d.b(c.ornamento + paso) as i8 as i16).clamp(0, 95) as usize;
            let base = NOTAS_STK[nota];
            let mas = b2 as u16 | ((b0 as u16 & 0xF0) << 4);
            c.tono = if b1 & 0x20 != 0 { base.wrapping_add(mas) } else { base.wrapping_sub(mas) } & 0x0FFF;
            c.amplitud = (b0 & 15) | if c.con_envolvente { 16 } else { 0 };
        } else {
            c.amplitud = 0;
        }
        *mezcla >>= 1;
    }

    fn cuadro(&mut self) -> Cuadro {
        let mut q = Cuadro::default();
        self.cuenta = self.cuenta.wrapping_sub(1);
        if self.cuenta == 0 {
            self.cuenta = self.d.b(0);
            for i in 0..3 {
                self.c[i].cuenta_salto -= 1;
                if self.c[i].cuenta_salto >= 0 {
                    continue;
                }
                if i == 0 && self.d.b(self.c[0].dir) == 0xFF {
                    if self.posicion >= self.d.b(self.posiciones()) {
                        self.posicion = 0;
                        q.vuelta = true;
                    } else {
                        self.posicion += 1;
                    }
                    self.poner_posicion();
                }
                self.interpretar(i);
            }
        }
        let mut mezcla = 0u8;
        for i in 0..3 {
            self.canal(i, &mut mezcla);
        }
        for i in 0..3 {
            q.reg[i * 2] = self.c[i].tono as u8;
            q.reg[i * 2 + 1] = (self.c[i].tono >> 8) as u8;
            q.reg[8 + i] = self.c[i].amplitud;
        }
        q.reg[6] = self.ruido;
        q.reg[7] = mezcla;
        q.reg[11] = self.env;
        q.forma = self.forma.take();
        q
    }
}

/// El `.stc` no tiene marca: se reconoce por como encajan sus tablas. Tras
/// la cabecera (27 bytes) van los samples (99 cada uno), la lista de
/// posiciones (su cuenta y dos bytes por posicion), los ornamentos (33 cada
/// uno) y la tabla de patrones.
pub fn es_stc(d: &[u8]) -> bool {
    if d.len() < 0x1B + 0x63 + 3 + 0x21 + 8 {
        return false;
    }
    let w = |i: usize| d[i] as usize | (d[i + 1] as usize) << 8;
    let (pos, orn, pat) = (w(1), w(3), w(5));
    d[0] != 0
        && pos > 0x1B
        && pos < orn
        && orn < pat
        && pat + 7 < d.len()
        && (pos - 0x1B) % 0x63 == 0
        && (pat - orn) % 0x21 == 0
        && orn - pos == 1 + 2 * (d[pos] as usize + 1)
        // El primer ornamento es el cero, y la primera posicion nombra un
        // patron que existe.
        && d[orn] == 0
        && (0..64).map(|i| pat + i * 7).take_while(|p| *p < d.len() && d[*p] != 0xFF).any(|p| d[p] == d[pos + 1])
}

// ---------------------------------------------------------------------------
// ASC Sound Master (`.asc` de la 1.x y `.as0` de la 0.x)
//
// Portado de ZXTune: `module/players/aym/ascsoundmaster.cpp` y
// `formats/chiptune/aym/ascsoundmaster.cpp`.
// ---------------------------------------------------------------------------

/// Cuantos samples y ornamentos trae, y lo mas largo que pueden ser.
const ASC_SAMPLES: usize = 32;
const ASC_SAMPLE_LARGO: usize = 150;
const ASC_ORNAMENTOS: usize = 32;
const ASC_ORNAMENTO_LARGO: usize = 30;
/// Un patron no pasa de 64 filas ni baja de una.
const ASC_FILAS: usize = 64;
/// La marca que llevan los ficheros con titulo y autor.
const ASC_FIRMA: &[u8; 19] = b"ASM COMPILATION OF ";

/// Una linea de un sample: nivel, desviacion del tono, mascaras y lo que
/// le suma al ruido o a la envolvente.
#[derive(Clone, Copy)]
struct LineaSampleAsc {
    nivel: u8,
    desviacion: i32,
    mascara_tono: bool,
    mascara_ruido: bool,
    suma: i32,
    con_envolvente: bool,
    desliz_vol: i32,
}

impl Default for LineaSampleAsc {
    /// Lo que se usa cuando se pide una linea que no existe: callada.
    fn default() -> Self {
        LineaSampleAsc { nivel: 0, desviacion: 0, mascara_tono: true, mascara_ruido: true, suma: 0, con_envolvente: false, desliz_vol: 0 }
    }
}

/// Una linea de un ornamento: lo que le suma a la nota y al ruido.
#[derive(Clone, Copy, Default)]
struct LineaOrnamentoAsc {
    suma_nota: i32,
    suma_ruido: i32,
}

/// Un sample o un ornamento: sus lineas, por donde vuelve y hasta donde.
#[derive(Clone, Default)]
struct ListaAsc<T: Copy + Default> {
    lineas: Vec<T>,
    bucle: usize,
    tope: usize,
}

impl<T: Copy + Default> ListaAsc<T> {
    fn linea(&self, p: usize) -> T {
        self.lineas.get(p).copied().unwrap_or_default()
    }
}

/// El deslizador del tono: lleva el desvio y cuantos pasos le quedan
/// (negativo, para siempre).
#[derive(Clone, Copy, Default)]
struct DeslizAsc {
    desvio: i32,
    paso: i32,
    pasos: i32,
}

impl DeslizAsc {
    fn glissando(&mut self, paso: i32) {
        self.paso = paso;
        self.pasos = -1;
    }

    fn hasta(&mut self, pasos: i32, rango: i32) {
        self.pasos = pasos;
        self.paso = -rango / if pasos != 0 { pasos } else { 1 };
        self.desvio = if pasos != 0 { -self.paso * pasos } else { 0 };
    }

    fn parar(&mut self) {
        self.pasos = 0;
    }

    /// Un glissando sin fin se olvida al llegar una nota nueva.
    fn olvidar_sin_fin(&mut self) {
        if self.pasos <= 0 {
            self.desvio = 0;
        }
    }

    fn andar(&mut self) {
        if self.pasos != 0 {
            if self.pasos > 0 {
                self.pasos -= 1;
                if self.pasos == 0 {
                    self.desvio = 0;
                    self.paso = 0;
                }
            }
            self.desvio += self.paso;
        }
    }
}

/// Un canal del ASC: por un lado donde va leyendo el patron, por otro lo
/// que esta sonando.
#[derive(Clone, Copy)]
struct CanalAsc {
    dir: usize,
    periodo: u32,
    cuenta: u32,
    /// Si las notas de este canal traen detras el tono de la envolvente.
    nota_con_envolvente: bool,
    suena: bool,
    envolvente: bool,
    corta_sample: bool,
    volumen: i32,
    suma_vol: i32,
    espera_vol: u32,
    paso_vol: i32,
    cuenta_vol: u32,
    ruido_base: i32,
    ruido: i32,
    nota: u8,
    suma_nota: i8,
    sample: usize,
    sample_actual: usize,
    pos_sample: usize,
    ornamento: usize,
    ornamento_actual: usize,
    pos_ornamento: usize,
    desviacion: i32,
    desliz: DeslizAsc,
}

impl Default for CanalAsc {
    fn default() -> Self {
        CanalAsc {
            dir: 0,
            periodo: 0,
            cuenta: 0,
            nota_con_envolvente: false,
            suena: false,
            envolvente: false,
            corta_sample: false,
            volumen: 15,
            suma_vol: 0,
            espera_vol: 0,
            paso_vol: 0,
            cuenta_vol: 0,
            ruido_base: 0,
            ruido: 0,
            nota: 0,
            suma_nota: 0,
            sample: 0,
            sample_actual: 0,
            pos_sample: 0,
            ornamento: 0,
            ornamento_actual: 0,
            pos_ornamento: 0,
            desviacion: 0,
            desliz: DeslizAsc { desvio: 0, paso: 0, pasos: 0 },
        }
    }
}

/// Lo que sale de leer una celda del patron.
#[derive(Default)]
struct CeldaAsc {
    suena: Option<bool>,
    nota: Option<u8>,
    sample: Option<usize>,
    ornamento: Option<usize>,
    volumen: Option<i32>,
    env_tipo: Option<u8>,
    env_tono: Option<i32>,
    env_si: Option<bool>,
    ruido: Option<i32>,
    sigue_sample: bool,
    sigue_ornamento: bool,
    corta_sample: bool,
    /// Los deslizamientos, en el orden en que vinieron: (que, a, b).
    deslices: Vec<(u8, i32, i32)>,
    espera_vol: Option<(u32, i32)>,
}

#[derive(Clone)]
struct Asc {
    d: Datos,
    /// Donde empieza la tabla de patrones.
    patrones: usize,
    posiciones: Vec<u8>,
    bucle: usize,
    samples: Vec<ListaAsc<LineaSampleAsc>>,
    ornamentos: Vec<ListaAsc<LineaOrnamentoAsc>>,
    c: [CanalAsc; 3],
    posicion: usize,
    fila: usize,
    cuenta: u32,
    tempo: u32,
    /// El tono de la envolvente lo comparten los tres canales.
    env_tono: i32,
    forma: Option<u8>,
    ruido: u8,
    /// Para que un patron vacio dure una fila, como hace ZXTune.
    vacio: bool,
}

impl Asc {
    /// Coloca los tres canales al principio del patron de la posicion.
    fn poner_posicion(&mut self) {
        let patron = self.posiciones.get(self.posicion).copied().unwrap_or(0) as usize;
        for i in 0..3 {
            self.c[i].dir = self.patrones + self.d.w(self.patrones + patron * 6 + i * 2) as usize;
            self.c[i].periodo = 0;
            self.c[i].cuenta = 0;
            self.c[i].nota_con_envolvente = false;
        }
        self.fila = 0;
        self.vacio = false;
    }

    fn empezar(&mut self) {
        self.posicion = 0;
        self.cuenta = 0;
        self.poner_posicion();
    }

    /// Lee una celda del canal: va tragando ordenes hasta que llega una que
    /// corta (nota, silencio, parada o corte de sample).
    fn celda(&mut self, i: usize) -> CeldaAsc {
        let mut z = CeldaAsc::default();
        while self.c[i].dir < self.d.0.len() {
            let cmd = self.d.b(self.c[i].dir);
            self.c[i].dir += 1;
            match cmd {
                0x00..=0x55 => {
                    // Una nota. Si el canal va con envolvente, detras viene
                    // su tono.
                    z.nota = Some(cmd);
                    if !z.corta_sample {
                        z.suena = Some(true);
                    }
                    if self.c[i].nota_con_envolvente {
                        z.env_tono = Some(self.d.b(self.c[i].dir) as i32);
                        if z.env_tipo.is_none() {
                            z.env_tipo = Some(0xFF);
                        }
                        self.c[i].dir += 1;
                    }
                    break;
                }
                0x56..=0x5D => break,
                0x5E => {
                    z.corta_sample = true;
                    break;
                }
                0x5F => {
                    z.suena = Some(false);
                    break;
                }
                0x60..=0x9F => self.c[i].periodo = (cmd - 0x60) as u32,
                0xA0..=0xBF => z.sample = Some((cmd - 0xA0) as usize),
                0xC0..=0xDF => z.ornamento = Some((cmd - 0xC0) as usize),
                0xE0 => {
                    z.volumen = Some(15);
                    z.env_si = Some(true);
                    self.c[i].nota_con_envolvente = true;
                }
                0xE1..=0xEF => {
                    z.volumen = Some((cmd - 0xE0) as i32);
                    z.env_si = Some(false);
                    self.c[i].nota_con_envolvente = false;
                }
                0xF0 => {
                    z.ruido = Some(self.d.b(self.c[i].dir) as i32);
                    self.c[i].dir += 1;
                }
                0xF1..=0xF3 => {
                    if cmd & 1 != 0 {
                        z.sigue_sample = true;
                    }
                    if cmd & 2 != 0 {
                        z.sigue_ornamento = true;
                    }
                }
                0xF4 => {
                    self.tempo = self.d.b(self.c[i].dir).max(1) as u32;
                    self.c[i].dir += 1;
                }
                0xF5 | 0xF6 => {
                    let paso = if cmd == 0xF5 { -16 } else { 16 } * self.d.b(self.c[i].dir) as i32;
                    self.c[i].dir += 1;
                    z.deslices.push((0, paso, 0));
                }
                0xF7 | 0xF9 => {
                    let con_tono = cmd == 0xF7;
                    let pasos = self.d.b(self.c[i].dir) as i8 as i32;
                    self.c[i].dir += 1;
                    if self.d.b(self.c[i].dir) <= 0x55 {
                        z.deslices.push((2, if con_tono { 1 } else { 0 }, pasos));
                    } else {
                        z.deslices.push((1, 0, pasos));
                    }
                    if con_tono {
                        z.sigue_sample = true;
                    }
                }
                0xFB => {
                    let paso = self.d.b(self.c[i].dir);
                    self.c[i].dir += 1;
                    z.espera_vol = Some(((paso & 31) as u32, if paso & 32 != 0 { -1 } else { 1 }));
                }
                _ if cmd & 0xF9 == 0xF8 => z.env_tipo = Some(cmd & 0x0F),
                _ => {}
            }
        }
        z
    }

    /// Mete en el canal lo que dice la celda, en el mismo orden que ZXTune.
    fn aplicar(&mut self, i: usize, z: &CeldaAsc) {
        if let Some(v) = z.suena {
            self.c[i].suena = v;
        }
        self.c[i].cuenta_vol = 0;
        self.c[i].desliz.parar();
        if let Some(t) = z.env_tipo {
            if t != 0xFF {
                self.forma = Some(t);
            }
        }
        if let Some(v) = z.env_tono {
            self.env_tono = v;
        }
        if let Some(v) = z.env_si {
            self.c[i].envolvente = v;
        }
        if let Some(v) = z.ruido {
            self.c[i].ruido_base = v;
        }
        for (que, a, b) in z.deslices.iter() {
            match que {
                0 => self.c[i].desliz.glissando(*a),
                1 => {
                    let desvio = self.c[i].desliz.desvio / 16 * 16;
                    self.c[i].desliz.hasta(*b, desvio);
                }
                _ => {
                    let desvio = self.c[i].desliz.desvio / 16 * 16;
                    let con_tono = if *a != 0 { desvio } else { 0 };
                    let rango = match z.nota {
                        Some(n) => -16 * (NOTAS_ASC[(n as usize).min(95)] as i32 - NOTAS_ASC[(self.c[i].nota as usize).min(95)] as i32) + con_tono,
                        None => desvio,
                    };
                    self.c[i].desliz.hasta(*b, rango);
                }
            }
        }
        if let Some((espera, paso)) = z.espera_vol {
            self.c[i].cuenta_vol = espera;
            self.c[i].espera_vol = espera;
            self.c[i].paso_vol = paso;
        }
        if z.corta_sample {
            self.c[i].corta_sample = true;
        }
        if let Some(v) = z.ornamento {
            self.c[i].ornamento = v;
        }
        if let Some(v) = z.sample {
            self.c[i].sample = v;
        }
        if let Some(n) = z.nota {
            self.c[i].nota = n;
            self.c[i].ruido = self.c[i].ruido_base;
            self.c[i].desliz.olvidar_sin_fin();
            if !z.sigue_sample {
                self.c[i].sample_actual = self.c[i].sample;
                self.c[i].pos_sample = 0;
                self.c[i].suma_vol = 0;
                self.c[i].desviacion = 0;
                self.c[i].corta_sample = false;
            }
            if !z.sigue_ornamento {
                self.c[i].ornamento_actual = self.c[i].ornamento;
                self.c[i].pos_ornamento = 0;
                self.c[i].suma_nota = 0;
            }
        }
        if let Some(v) = z.volumen {
            self.c[i].volumen = v;
        }
    }

    /// Empieza una fila: mira si el patron se ha acabado y lee las celdas
    /// que tocan.
    fn nueva_fila(&mut self, q: &mut Cuadro) {
        // El patron acaba cuando el primer canal, sin saltos pendientes,
        // se encuentra un 0xFF; o al pasar de 64 filas.
        let acaba = self.fila >= ASC_FILAS || (self.c[0].cuenta == 0 && self.d.b(self.c[0].dir) == 0xFF);
        if acaba {
            if self.fila == 0 && !self.vacio {
                // Un patron vacio todavia ocupa una fila.
                self.vacio = true;
            } else {
                if self.posicion + 1 >= self.posiciones.len() {
                    self.posicion = self.bucle.min(self.posiciones.len().saturating_sub(1));
                    q.vuelta = true;
                } else {
                    self.posicion += 1;
                }
                self.poner_posicion();
            }
        }
        if self.fila == 0 {
            for i in 0..3 {
                self.c[i].ruido_base = 0;
            }
        }
        for i in 0..3 {
            if self.c[i].cuenta != 0 {
                self.c[i].cuenta -= 1;
                continue;
            }
            let z = self.celda(i);
            self.aplicar(i, &z);
            self.c[i].cuenta = self.c[i].periodo;
        }
    }

    /// Lo que suena este cuadro en un canal.
    fn canal(&mut self, i: usize, q: &mut Cuadro, mezcla: &mut u8) {
        if !self.c[i].suena {
            q.reg[8 + i] = 0;
            return;
        }
        let sample = self.samples[self.c[i].sample_actual.min(ASC_SAMPLES - 1)].clone();
        let ls = sample.linea(self.c[i].pos_sample);
        let orn = &self.ornamentos[self.c[i].ornamento_actual.min(ASC_ORNAMENTOS - 1)];
        let lo = orn.linea(self.c[i].pos_ornamento);
        let (orn_bucle, orn_tope, _) = (orn.bucle, orn.tope, 0);

        // El volumen: lo que le suma el retardo mas lo que trae el sample.
        if self.c[i].cuenta_vol >= 2 {
            self.c[i].cuenta_vol -= 1;
        } else if self.c[i].cuenta_vol != 0 {
            self.c[i].suma_vol += self.c[i].paso_vol;
            self.c[i].cuenta_vol = self.c[i].espera_vol;
        }
        self.c[i].suma_vol = (self.c[i].suma_vol + ls.desliz_vol).clamp(-15, 15);

        // El tono.
        self.c[i].desviacion += ls.desviacion;
        self.c[i].suma_nota = self.c[i].suma_nota.wrapping_add(lo.suma_nota as i8);
        let nota = (self.c[i].nota as i8).wrapping_add(self.c[i].suma_nota).clamp(0, 0x55) as usize;
        let desvio = self.c[i].desliz.desvio;
        let tono = (NOTAS_ASC[nota] as i32 + self.c[i].desviacion + desvio / 16) & 0xFFF;
        q.reg[i * 2] = tono as u8;
        q.reg[i * 2 + 1] = (tono >> 8) as u8;

        // El nivel y la envolvente.
        let nivel = (self.c[i].volumen + 1) * (self.c[i].suma_vol + ls.nivel as i32).clamp(0, 15) / 16;
        q.reg[8 + i] = nivel.clamp(0, 15) as u8;
        if self.c[i].envolvente && ls.con_envolvente {
            q.reg[8 + i] |= 0x10;
        }

        // El ruido y la mezcla.
        self.c[i].ruido += lo.suma_ruido;
        if ls.mascara_tono {
            *mezcla |= 1 << i;
        }
        if ls.mascara_ruido && ls.con_envolvente {
            self.env_tono += ls.suma;
        } else {
            self.c[i].ruido += ls.suma;
        }
        if !ls.mascara_ruido {
            self.ruido = ((self.c[i].ruido + desvio / 256) & 0x1F) as u8;
        } else {
            *mezcla |= 8 << i;
        }

        // Y a andar: el deslizador, el sample y el ornamento.
        self.c[i].desliz.andar();
        let pos = self.c[i].pos_sample;
        self.c[i].pos_sample += 1;
        if pos >= sample.tope {
            if !self.c[i].corta_sample {
                self.c[i].pos_sample = sample.bucle;
            } else if self.c[i].pos_sample >= sample.lineas.len() {
                self.c[i].suena = false;
            }
        }
        let pos = self.c[i].pos_ornamento;
        self.c[i].pos_ornamento += 1;
        if pos >= orn_tope {
            self.c[i].pos_ornamento = orn_bucle;
        }
    }

    fn cuadro(&mut self) -> Cuadro {
        let mut q = Cuadro::default();
        if self.cuenta == 0 {
            self.nueva_fila(&mut q);
        }
        let mut mezcla = 0u8;
        for i in 0..3 {
            self.canal(i, &mut q, &mut mezcla);
        }
        q.reg[6] = self.ruido;
        q.reg[7] = mezcla;
        q.reg[11] = self.env_tono as u8;
        q.reg[12] = (self.env_tono >> 8) as u8;
        q.forma = self.forma.take();
        self.cuenta += 1;
        if self.cuenta >= self.tempo.max(1) {
            self.cuenta = 0;
            self.fila += 1;
        }
        q
    }
}

/// Lee un sample del `.asc`: tres bytes por linea, con las marcas de vuelta
/// y de final en el primero.
fn sample_asc(d: &Datos, desde: usize) -> ListaAsc<LineaSampleAsc> {
    let mut r = ListaAsc::default();
    let cabe = d.0.len().saturating_sub(desde) / 3;
    for i in 0..cabe.min(ASC_SAMPLE_LARGO) {
        let (a, b, c) = (d.b(desde + i * 3), d.b(desde + i * 3 + 1), d.b(desde + i * 3 + 2));
        let mut l = LineaSampleAsc {
            nivel: c >> 4,
            desviacion: b as i8 as i32,
            mascara_tono: c & 1 != 0,
            mascara_ruido: c & 8 != 0,
            // Los cinco bits de abajo, con signo.
            suma: ((a << 3) as i8 / 8) as i32,
            con_envolvente: false,
            desliz_vol: 0,
        };
        match (c & 6) >> 1 {
            1 => l.con_envolvente = true,
            2 => l.desliz_vol = -1,
            3 => l.desliz_vol = 1,
            _ => {}
        }
        r.lineas.push(l);
        if a & 128 != 0 {
            r.bucle = i;
        }
        if a & 64 != 0 {
            r.tope = i;
        }
        if a & 32 != 0 {
            break;
        }
    }
    r
}

/// Lee un ornamento del `.asc`: dos bytes por linea.
fn ornamento_asc(d: &Datos, desde: usize) -> ListaAsc<LineaOrnamentoAsc> {
    let mut r = ListaAsc::default();
    let cabe = d.0.len().saturating_sub(desde) / 2;
    for i in 0..cabe.min(ASC_ORNAMENTO_LARGO) {
        let a = d.b(desde + i * 2);
        r.lineas.push(LineaOrnamentoAsc { suma_nota: d.b(desde + i * 2 + 1) as i8 as i32, suma_ruido: ((a << 3) as i8 / 8) as i32 });
        if a & 128 != 0 {
            r.bucle = i;
        }
        if a & 64 != 0 {
            r.tope = i;
        }
        if a & 32 != 0 {
            break;
        }
    }
    r
}

/// Mira si es un ASC Sound Master de la version que se le diga (`v0` para
/// los `.as0`). Devuelve donde acaba la cabecera.
fn mira_asc(d: &[u8], v0: bool) -> Option<usize> {
    let cabeza = if v0 { 8 } else { 9 };
    if d.len() < cabeza + 64 + 63 {
        return None;
    }
    let tempo = d[0] as usize;
    let bucle = if v0 { 0 } else { d[1] as usize };
    let largo = d[cabeza - 1] as usize;
    if !(3..=0x32).contains(&tempo) || bucle > 0x63 || !(1..=0x64).contains(&largo) {
        return None;
    }
    let fin = cabeza + largo;
    if fin + 63 > d.len() || d[cabeza..fin].iter().any(|p| *p >= 32) {
        return None;
    }
    // Los sitios de patrones, samples y ornamentos; el de patrones tiene
    // que caer justo detras de la cabecera (y de la firma, si la lleva).
    let w = |i: usize| d[i] as usize | (d[i + 1] as usize) << 8;
    let (pat, sam, orn) = (w(cabeza - 7), w(cabeza - 5), w(cabeza - 3));
    let con_firma = &d[fin..fin + 19] == ASC_FIRMA;
    if pat != fin + if con_firma { 63 } else { 0 } {
        return None;
    }
    if sam + ASC_SAMPLES * 2 > d.len() || orn + ASC_ORNAMENTOS * 2 > d.len() || pat + 6 > d.len() {
        return None;
    }
    // Y las tres tablas tienen que apuntar dentro del fichero.
    if sam + w(sam) >= d.len() || orn + w(orn) >= d.len() || pat + w(pat) >= d.len() {
        return None;
    }
    Some(fin)
}

/// Si es un ASC Sound Master de la 1.x.
pub fn es_asc(d: &[u8]) -> bool {
    mira_asc(d, false).is_some()
}

/// Si es un ASC Sound Master de la 0.x (los `.as0`).
pub fn es_as0(d: &[u8]) -> bool {
    mira_asc(d, true).is_some()
}

// ---------------------------------------------------------------------------
// Sound Tracker sin compilar (`.st1`) y Sound Tracker 3 (`.st3`)
//
// Portado de ZXTune: `module/players/aym/soundtracker.cpp` (la rutina, que
// comparten los dos) y `formats/chiptune/aym/soundtracker.cpp` /
// `soundtracker3.cpp` (los dos formatos).
// ---------------------------------------------------------------------------

/// Los samples y los ornamentos del Sound Tracker son de 32 lineas.
const ST_LINEAS: usize = 32;
/// Un patron no pasa de 64 filas.
const ST_FILAS: usize = 64;
/// Cuantos samples y ornamentos puede haber (el 0 suele estar vacio).
const ST_SAMPLES: usize = 16;
const ST_ORNAMENTOS: usize = 17;

/// Una linea de un sample: nivel, ruido, las dos mascaras y lo que le suma
/// al tono.
#[derive(Clone, Copy, Default)]
struct LineaSampleSt {
    nivel: u8,
    ruido: u8,
    mascara_ruido: bool,
    mascara_envolvente: bool,
    efecto: i32,
}

/// Un sample: sus lineas, por donde vuelve y hasta donde.
#[derive(Clone, Default)]
struct SampleSt {
    lineas: Vec<LineaSampleSt>,
    bucle: u32,
    tope: u32,
}

impl SampleSt {
    fn linea(&self, p: usize) -> LineaSampleSt {
        self.lineas.get(p).copied().unwrap_or_default()
    }
}

/// Un ornamento: lo que le suma a la nota en cada linea.
#[derive(Clone, Default)]
struct OrnamentoSt {
    lineas: Vec<i8>,
}

impl OrnamentoSt {
    fn linea(&self, p: usize) -> i32 {
        self.lineas.get(p).copied().unwrap_or(0) as i32
    }
}

/// Una celda del patron. `hay` dice si la celda trae algo: las vacias ni se
/// miran, como en ZXTune.
#[derive(Clone, Copy, Default)]
struct CeldaSt {
    hay: bool,
    suena: Option<bool>,
    nota: Option<i32>,
    sample: Option<usize>,
    ornamento: Option<usize>,
    /// La envolvente: tipo y tono.
    env: Option<(u8, u8)>,
    env_no: bool,
}

/// Por donde va el sample de un canal. La cuenta negativa es «callado».
#[derive(Clone, Copy)]
struct CursorSt {
    cuenta: i32,
    pos: u32,
}

impl Default for CursorSt {
    fn default() -> Self {
        CursorSt { cuenta: -1, pos: 0 }
    }
}

impl CursorSt {
    fn andar(&mut self, bucle: u32, tope: u32) {
        if self.cuenta < 0 {
            return;
        }
        self.cuenta -= 1;
        self.pos = (self.pos + 1) & 0x1F;
        if self.cuenta == 0 {
            if bucle != 0 {
                self.pos = bucle & 0x1F;
                self.cuenta = tope as i32 - bucle as i32 + 1;
            } else {
                self.cuenta = -1;
            }
        }
    }

    fn vale(&self) -> bool {
        self.cuenta >= 0
    }
}

/// Un canal del Sound Tracker.
#[derive(Clone, Copy)]
struct CanalSt2 {
    nota: i32,
    cursor: CursorSt,
    sample: usize,
    ornamento: usize,
    /// 0 apagada, 1 recien puesta, 2 ya sonando.
    envolvente: u8,
}

impl Default for CanalSt2 {
    /// Al empezar, los dos apuntan a la entrada vacia del final.
    fn default() -> Self {
        CanalSt2 { nota: 0, cursor: CursorSt::default(), sample: ST_SAMPLES, ornamento: ST_ORNAMENTOS, envolvente: 0 }
    }
}

/// La rutina del Sound Tracker. Los samples y los ornamentos llevan una
/// entrada vacia de mas al final, que es la que se usa mientras no se ha
/// elegido ninguno.
#[derive(Clone)]
struct St {
    samples: Vec<SampleSt>,
    ornamentos: Vec<OrnamentoSt>,
    /// Cada posicion: que patron y cuanto transporta.
    posiciones: Vec<(usize, i32)>,
    bucle: usize,
    patrones: Vec<Vec<[CeldaSt; 3]>>,
    tempo: u32,
    c: [CanalSt2; 3],
    posicion: usize,
    fila: usize,
    cuenta: u32,
    env_tipo: u8,
    env_tono: u8,
    ruido: u8,
    /// Si en el cuadro que viene hay que avisar de la vuelta.
    aviso: bool,
}

impl St {
    fn empezar(&mut self) {
        self.posicion = 0;
        self.fila = 0;
        self.cuenta = 0;
        self.c = Default::default();
        self.env_tipo = 0;
        self.env_tono = 0;
    }

    /// Mete en el canal lo que trae la celda.
    fn aplicar(&mut self, i: usize, z: &CeldaSt) {
        if let Some(v) = z.suena {
            self.c[i].cursor.cuenta = if v { ST_LINEAS as i32 } else { -1 };
        }
        if let Some(n) = z.nota {
            self.c[i].nota = n;
            self.c[i].cursor.pos = 0;
        }
        if let Some(v) = z.sample {
            self.c[i].sample = v.min(ST_SAMPLES);
        }
        if let Some(v) = z.ornamento {
            self.c[i].ornamento = v.min(ST_ORNAMENTOS);
        }
        if z.env_no {
            self.c[i].envolvente = 0;
        }
        if let Some((t, v)) = z.env {
            self.env_tipo = t;
            self.env_tono = v;
            self.c[i].envolvente = 1;
        }
    }

    /// Lo que suena este cuadro en un canal.
    fn canal(&mut self, i: usize, q: &mut Cuadro, mezcla: &mut u8, transporte: i32) {
        let (bucle, tope) = {
            let s = &self.samples[self.c[i].sample];
            (s.bucle, s.tope)
        };
        // Se mira la linea que viene: si el sample se acaba ahi, calla.
        let mut futuro = self.c[i].cursor;
        futuro.andar(bucle, tope);
        if !futuro.vale() {
            q.reg[8 + i] = 0;
            return;
        }
        let pos = ((futuro.pos + 31) & 0x1F) as usize;
        let ls = self.samples[self.c[i].sample].linea(pos);
        let suma = self.ornamentos[self.c[i].ornamento].linea(pos);
        q.reg[8 + i] = ls.nivel.min(15);
        let nota = (self.c[i].nota + suma + transporte).clamp(0, 95) as usize;
        let tono = (NOTAS_STK[nota] as i32 + ls.efecto) & 0xFFF;
        q.reg[i * 2] = tono as u8;
        q.reg[i * 2 + 1] = (tono >> 8) as u8;
        if ls.mascara_envolvente {
            *mezcla |= 1 << i;
        }
        if !ls.mascara_ruido {
            self.ruido = (ls.ruido & 0x1F) as u8;
        } else {
            *mezcla |= 8 << i;
        }
        if self.c[i].envolvente != 0 {
            q.reg[8 + i] |= 0x10;
        }
    }

    fn cuadro(&mut self) -> Cuadro {
        let mut q = Cuadro { vuelta: core::mem::take(&mut self.aviso), ..Default::default() };
        if self.cuenta == 0 {
            // Una fila nueva: las celdas que traigan algo.
            let celdas = self
                .patrones
                .get(self.posiciones.get(self.posicion).map(|p| p.0).unwrap_or(usize::MAX))
                .and_then(|p| p.get(self.fila))
                .copied();
            if let Some(celdas) = celdas {
                for i in 0..3 {
                    if celdas[i].hay {
                        let z = celdas[i];
                        self.aplicar(i, &z);
                    }
                }
            }
        }
        let transporte = self.posiciones.get(self.posicion).map(|p| p.1).unwrap_or(0);
        let mut mezcla = 0u8;
        for i in 0..3 {
            self.canal(i, &mut q, &mut mezcla, transporte);
        }
        if self.env_tipo != 0 {
            q.forma = Some(self.env_tipo);
            q.reg[11] = self.env_tono;
            q.reg[12] = 0;
        }
        q.reg[6] = self.ruido;
        q.reg[7] = mezcla;
        // Y a andar: el sample de cada canal y la envolvente.
        for i in 0..3 {
            let (bucle, tope) = {
                let s = &self.samples[self.c[i].sample];
                (s.bucle, s.tope)
            };
            self.c[i].cursor.andar(bucle, tope);
            if self.c[i].cursor.vale() {
                if self.c[i].envolvente == 2 {
                    self.env_tipo = 0;
                } else if self.c[i].envolvente == 1 {
                    self.c[i].envolvente = 2;
                    self.env_tipo = 0;
                }
            }
        }
        self.cuenta += 1;
        if self.cuenta >= self.tempo.max(1) {
            self.cuenta = 0;
            self.fila += 1;
            let largo = self
                .patrones
                .get(self.posiciones.get(self.posicion).map(|p| p.0).unwrap_or(usize::MAX))
                .map(|p| p.len())
                .unwrap_or(0);
            if self.fila >= largo {
                self.fila = 0;
                if self.posicion + 1 >= self.posiciones.len() {
                    self.posicion = self.bucle.min(self.posiciones.len().saturating_sub(1));
                    // El aviso de la vuelta se da en el cuadro siguiente, que es ya
                    // el primero de la repeticion.
                    self.aviso = true;
                } else {
                    self.posicion += 1;
                }
            }
        }
        q
    }
}

/// Pasa la nota del `.st1` (RNNN#OOO) al numero de semitono.
fn nota_st(nota: u8) -> i32 {
    // Los tres de arriba del grupo de cuatro dan la letra; los de abajo, la
    // octava. Las letras que no existen (si#, mi#) no se usan.
    const LETRAS: [i32; 16] = [-1, -1, 9, 10, 11, -1, 0, 1, 2, 3, 4, -1, 5, 6, 7, 8];
    let letra = LETRAS[((nota & 0x78) >> 3) as usize];
    if letra < 0 {
        return 0xFFFF;
    }
    letra + 12 * (nota & 7) as i32
}

/// Mira si es un Sound Tracker sin compilar (`.st1`): todo esta en sitios
/// fijos, asi que se comprueba que cada trozo tenga pinta de lo que es.
pub fn es_st1(d: &[u8]) -> bool {
    if d.len() < 3009 + 576 {
        return false;
    }
    for n in 0..15 {
        let s = n * 130;
        if d[s..s + 32].iter().any(|v| *v > 0x0F) {
            return false;
        }
        if d[s + 32..s + 64].iter().any(|v| *v & 0x20 != 0) {
            return false;
        }
        if (0..32).any(|i| d[s + 64 + i * 2 + 1] > 0x1F) {
            return false;
        }
        if d[s + 128] > 0x1F || d[s + 129] > 0x1F {
            return false;
        }
    }
    if (0..256).any(|i| !(1..=0x20).contains(&d[1950 + i * 2])) {
        return false;
    }
    if d[2462] > 0x7F || !(0x02..=0x0F).contains(&d[3007]) || !(0x20..=0x40).contains(&d[3008]) {
        return false;
    }
    true
}

/// La marca que llevan los `.st3` con titulo.
const ST3_FIRMA: &[u8; 28] = b"KSA SOFTWARE COMPILATION OF ";

/// Mira si es un Sound Tracker 3: compas y cuatro sitios, y que todo lo que
/// apuntan quepa en el fichero.
pub fn es_st3(d: &[u8]) -> bool {
    mira_st3(d).is_some()
}

/// Devuelve (posiciones, samples, ornamentos, patrones) si cuadra.
fn mira_st3(d: &[u8]) -> Option<(usize, usize, usize, usize)> {
    if !(0x180..=0x1800).contains(&d.len()) || !(0x03..=0x0F).contains(&d[0]) {
        return None;
    }
    let w = |i: usize| d[i] as usize | (d[i + 1] as usize) << 8;
    let (pos, sam, orn, pat) = (w(1), w(3), w(5), w(7));
    // Los rangos que pide ZXTune para el byte de arriba de cada sitio.
    if !(0x01..=0x08).contains(&d[2]) || !(0x01..=0x08).contains(&d[4]) || !(0x01..=0x0A).contains(&d[6]) || !(0x02..=0x16).contains(&d[8]) {
        return None;
    }
    let cuantas = *d.get(pos)? as usize;
    if cuantas == 0 || pos + 1 + cuantas * 2 > d.len() {
        return None;
    }
    // Cada posicion apunta a un patron de seis bytes.
    let mut patrones = 0usize;
    for i in 0..cuantas {
        let o = d[pos + 2 + i * 2] as usize;
        if o % 6 != 0 {
            return None;
        }
        patrones = patrones.max(o / 6 + 1);
    }
    let (ns, no) = (*d.get(sam)? as usize, *d.get(orn)? as usize);
    if !(1..=ST_SAMPLES).contains(&ns) || !(1..=ST_ORNAMENTOS).contains(&no) {
        return None;
    }
    if sam + 1 + ns * 2 > d.len() || orn + 1 + no * 2 > d.len() || pat + patrones * 6 > d.len() {
        return None;
    }
    // Y que los samples y los ornamentos quepan donde dicen.
    for i in 0..ns {
        if w(sam + 1 + i * 2) + 130 > d.len() {
            return None;
        }
    }
    for i in 0..no {
        if w(orn + 1 + i * 2) + ST_LINEAS > d.len() {
            return None;
        }
    }
    Some((pos, sam, orn, pat))
}

// ---------------------------------------------------------------------------
// Sound Tracker Pro (`.stp`)
//
// Portado de ZXTune: `module/players/aym/soundtrackerpro.cpp` y
// `formats/chiptune/aym/soundtrackerpro_compiled.cpp`.
// ---------------------------------------------------------------------------

/// Cuantos samples y ornamentos trae la tabla.
const STP_SAMPLES: usize = 15;
const STP_ORNAMENTOS: usize = 16;

/// Una linea de un sample del Sound Tracker Pro.
#[derive(Clone, Copy)]
struct LineaSampleStp {
    nivel: u8,
    ruido: u8,
    mascara_tono: bool,
    mascara_ruido: bool,
    mascara_envolvente: bool,
    vibrato: i32,
}

impl Default for LineaSampleStp {
    /// La linea que no existe lo tiene todo tapado.
    fn default() -> Self {
        LineaSampleStp { nivel: 0, ruido: 0, mascara_tono: true, mascara_ruido: true, mascara_envolvente: true, vibrato: 0 }
    }
}

/// Un sample o un ornamento del Sound Tracker Pro: sus lineas y por donde
/// vuelve.
#[derive(Clone, Default)]
struct SampleStp {
    lineas: Vec<LineaSampleStp>,
    bucle: usize,
}

#[derive(Clone, Default)]
struct OrnamentoStp {
    lineas: Vec<i8>,
    bucle: usize,
}

/// Una celda del patron del Sound Tracker Pro. Las ordenes van en el orden
/// en que vinieron, que es el que manda.
#[derive(Clone, Copy, Default)]
struct CeldaStp {
    hay: bool,
    suena: Option<bool>,
    nota: Option<i32>,
    sample: Option<usize>,
    volumen: Option<u8>,
    /// Hasta tres ordenes: (que, a, b), con «que» 1 envolvente, 2 ornamento
    /// y 3 glissando.
    ordenes: [(u8, i32, i32); 3],
}

/// Un canal del Sound Tracker Pro.
#[derive(Clone, Copy, Default)]
struct CanalStp {
    suena: bool,
    envolvente: bool,
    volumen: u8,
    nota: i32,
    sample: usize,
    pos_sample: usize,
    ornamento: usize,
    pos_ornamento: usize,
    desliz: i32,
    glissando: i32,
}

#[derive(Clone)]
struct Stp {
    samples: Vec<SampleStp>,
    ornamentos: Vec<OrnamentoStp>,
    posiciones: Vec<(usize, i32)>,
    bucle: usize,
    patrones: Vec<Vec<[CeldaStp; 3]>>,
    tempo: u32,
    c: [CanalStp; 3],
    posicion: usize,
    fila: usize,
    cuenta: u32,
    ruido: u8,
    /// Si en el cuadro que viene hay que avisar de la vuelta.
    aviso: bool,
}

impl Stp {
    fn empezar(&mut self) {
        self.posicion = 0;
        self.fila = 0;
        self.cuenta = 0;
        self.c = Default::default();
    }

    /// Mete en el canal lo que trae la celda.
    fn aplicar(&mut self, i: usize, z: &CeldaStp, q: &mut Cuadro) {
        if let Some(v) = z.suena {
            self.c[i].suena = v;
        }
        if let Some(n) = z.nota {
            self.c[i].nota = n;
            self.c[i].pos_sample = 0;
            self.c[i].pos_ornamento = 0;
            self.c[i].desliz = 0;
        }
        if let Some(v) = z.sample {
            self.c[i].sample = v.min(STP_SAMPLES - 1);
        }
        if let Some(v) = z.volumen {
            self.c[i].volumen = v;
        }
        for (que, a, b) in z.ordenes.iter() {
            match que {
                1 => {
                    // La envolvente: el tipo 0 no se escribe, pero enciende
                    // la envolvente igual.
                    if *a != 0 {
                        q.forma = Some(*a as u8);
                        q.reg[11] = *b as u8;
                        q.reg[12] = 0;
                    }
                    self.c[i].envolvente = true;
                    self.c[i].glissando = 0;
                    self.c[i].pos_ornamento = 0;
                }
                2 => {
                    self.c[i].envolvente = false;
                    self.c[i].glissando = 0;
                    self.c[i].ornamento = (*a as usize).min(STP_ORNAMENTOS - 1);
                }
                3 => self.c[i].glissando = *b,
                _ => {}
            }
        }
    }

    /// Lo que suena este cuadro en un canal.
    fn canal(&mut self, i: usize, q: &mut Cuadro, mezcla: &mut u8, transporte: i32) {
        if !self.c[i].suena {
            q.reg[8 + i] = 0;
            *mezcla |= (1 << i) | (8 << i);
            return;
        }
        let ls = self.samples[self.c[i].sample].lineas.get(self.c[i].pos_sample).copied().unwrap_or_default();
        let (tam_s, bucle_s) = {
            let s = &self.samples[self.c[i].sample];
            (s.lineas.len(), s.bucle)
        };
        let orn = &self.ornamentos[self.c[i].ornamento];
        let (tam_o, bucle_o) = (orn.lineas.len(), orn.bucle);
        let suma_o = orn.lineas.get(self.c[i].pos_ornamento).copied().unwrap_or(0) as i32;
        self.c[i].desliz += self.c[i].glissando;
        q.reg[8 + i] = (ls.nivel as i32 - self.c[i].volumen as i32).clamp(0, 15) as u8;
        if ls.mascara_envolvente && self.c[i].envolvente {
            q.reg[8 + i] |= 0x10;
        }
        let nota = (self.c[i].nota + transporte + if self.c[i].envolvente { 0 } else { suma_o }).clamp(0, 95) as usize;
        let tono = (NOTAS_STK[nota] as i32 + self.c[i].desliz + ls.vibrato) & 0xFFF;
        q.reg[i * 2] = tono as u8;
        q.reg[i * 2 + 1] = (tono >> 8) as u8;
        if ls.mascara_tono {
            *mezcla |= 1 << i;
        }
        if !ls.mascara_ruido {
            self.ruido = ls.ruido & 0x1F;
        } else {
            *mezcla |= 8 << i;
        }
        // El ornamento se queda quieto mientras hay envolvente.
        if !self.c[i].envolvente {
            self.c[i].pos_ornamento += 1;
            if self.c[i].pos_ornamento >= tam_o {
                self.c[i].pos_ornamento = bucle_o;
            }
        }
        self.c[i].pos_sample += 1;
        if self.c[i].pos_sample >= tam_s {
            if bucle_s < self.c[i].pos_sample {
                self.c[i].pos_sample = bucle_s;
            } else {
                self.c[i].suena = false;
            }
        }
    }

    fn cuadro(&mut self) -> Cuadro {
        let mut q = Cuadro { vuelta: core::mem::take(&mut self.aviso), ..Default::default() };
        let patron = self.posiciones.get(self.posicion).map(|p| p.0).unwrap_or(usize::MAX);
        if self.cuenta == 0 {
            let celdas = self.patrones.get(patron).and_then(|p| p.get(self.fila)).copied();
            if let Some(celdas) = celdas {
                for i in 0..3 {
                    if celdas[i].hay {
                        let z = celdas[i];
                        self.aplicar(i, &z, &mut q);
                    }
                }
            }
        }
        let transporte = self.posiciones.get(self.posicion).map(|p| p.1).unwrap_or(0);
        let mut mezcla = 0u8;
        for i in 0..3 {
            self.canal(i, &mut q, &mut mezcla, transporte);
        }
        q.reg[6] = self.ruido;
        q.reg[7] = mezcla;
        self.cuenta += 1;
        if self.cuenta >= self.tempo.max(1) {
            self.cuenta = 0;
            self.fila += 1;
            if self.fila >= self.patrones.get(patron).map(|p| p.len()).unwrap_or(0) {
                self.fila = 0;
                if self.posicion + 1 >= self.posiciones.len() {
                    self.posicion = self.bucle.min(self.posiciones.len().saturating_sub(1));
                    // El aviso de la vuelta se da en el cuadro siguiente, que es ya
                    // el primero de la repeticion.
                    self.aviso = true;
                } else {
                    self.posicion += 1;
                }
            }
        }
        q
    }
}

/// Mira si es un Sound Tracker Pro compilado. Devuelve los cuatro sitios y
/// el desfase que hay que quitarle a lo que apuntan.
fn mira_stp(d: &[u8]) -> Option<(usize, usize, usize, usize, usize)> {
    if d.len() < 200 || !(0x03..=0x0F).contains(&d[0]) {
        return None;
    }
    let w = |i: usize| d[i] as usize | (d[i + 1] as usize) << 8;
    let (pos, pat, orn, sam) = (w(1), w(3), w(5), w(7));
    if d[2] > 0x26 || d[4] > 0x27 || d[6] > 0x27 || d[8] > 0x27 {
        return None;
    }
    if pos + 4 > d.len() || pat + 6 > d.len() || orn + STP_ORNAMENTOS * 2 > d.len() || sam + STP_SAMPLES * 2 > d.len() {
        return None;
    }
    // El primer patron va justo detras de la cabecera (y de la firma, si la
    // lleva); la diferencia es el desfase.
    let cabeza = 10 + if d.len() > 63 && &d[10..38] == ST3_FIRMA { 53 } else { 0 };
    let primero = w(pat);
    if primero < cabeza || (d[9] != 0 && primero != cabeza) {
        return None;
    }
    let desfase = primero - cabeza;
    // Las posiciones: cuantas, por donde vuelve y a que patron van.
    let cuantas = d[pos] as usize;
    if cuantas == 0 || pos + 2 + cuantas * 2 > d.len() {
        return None;
    }
    for i in 0..cuantas {
        if d[pos + 2 + i * 2] % 6 != 0 {
            return None;
        }
    }
    // Y que los samples y los ornamentos caigan dentro.
    for i in 0..STP_SAMPLES {
        if w(sam + i * 2).checked_sub(desfase)? + 2 > d.len() {
            return None;
        }
    }
    for i in 0..STP_ORNAMENTOS {
        if w(orn + i * 2).checked_sub(desfase)? + 2 > d.len() {
            return None;
        }
    }
    Some((pos, pat, orn, sam, desfase))
}

/// Si es un Sound Tracker Pro compilado.
pub fn es_stp(d: &[u8]) -> bool {
    mira_stp(d).is_some()
}

// ---------------------------------------------------------------------------
// Fast Tracker (`.ftc`)
//
// Portado de ZXTune: `module/players/aym/fasttracker.cpp` y
// `formats/chiptune/aym/fasttracker.cpp`.
// ---------------------------------------------------------------------------

/// Cuantos samples y ornamentos trae la cabecera, y lo mas largo que pueden
/// ser.
const FTC_SAMPLES: usize = 32;
const FTC_ORNAMENTOS: usize = 33;
const FTC_LARGO: usize = 80;
/// La marca de los modulos con titulo.
const FTC_FIRMA: &[u8; 8] = b"Module: ";

/// Una linea de un sample del Fast Tracker.
#[derive(Clone, Copy, Default)]
struct LineaSampleFtc {
    nivel: i32,
    desliz_vol: i32,
    ruido: i32,
    acumula_ruido: bool,
    mascara_ruido: bool,
    tono: i32,
    acumula_tono: bool,
    mascara_tono: bool,
    suma_env: i32,
    acumula_env: bool,
    con_envolvente: bool,
}

/// Una linea de un ornamento del Fast Tracker: lo que suma a la nota y al
/// ruido, y si esas sumas se guardan.
#[derive(Clone, Copy, Default)]
struct LineaOrnFtc {
    suma_nota: i32,
    mantiene_nota: bool,
    suma_ruido: i32,
    mantiene_ruido: bool,
}

/// Un sample o un ornamento: sus lineas y por donde vuelve.
#[derive(Clone, Default)]
struct ObjetoFtc<T: Copy + Default> {
    lineas: Vec<T>,
    bucle: usize,
}

impl<T: Copy + Default> ObjetoFtc<T> {
    fn linea(&self, p: usize) -> T {
        self.lineas.get(p).copied().unwrap_or_default()
    }
}

/// Una celda del patron del Fast Tracker.
#[derive(Clone, Copy, Default)]
struct CeldaFtc {
    hay: bool,
    suena: Option<bool>,
    nota: Option<i32>,
    sample: Option<usize>,
    ornamento: Option<usize>,
    volumen: Option<u8>,
    /// Hasta cuatro ordenes: (que, a, b), con «que» 1 envolvente, 2 sin
    /// envolvente, 3 ruido, 4 reenganche, 5 deslizar, 6 deslizar a nota.
    ordenes: [(u8, i32, i32); 4],
    tempo: Option<u32>,
}

/// Un canal del Fast Tracker.
#[derive(Clone, Copy)]
struct CanalFtc {
    nota: i32,
    nota_previa: i32,
    envolvente: i32,
    env_si: bool,
    volumen: i32,
    desliz_vol: i32,
    ruido: i32,
    sample: usize,
    pos_sample: usize,
    ornamento: usize,
    pos_ornamento: usize,
    /// Los acumuladores: nota, tono, ruido, ruido del sample y envolvente.
    ac_nota: i32,
    ac_tono: i32,
    ac_ruido: i32,
    ac_ruido_s: i32,
    ac_env: i32,
    suma_tono: i32,
    desliz: i32,
    glissando: i32,
    direccion: i32,
}

impl Default for CanalFtc {
    fn default() -> Self {
        CanalFtc {
            nota: 0,
            nota_previa: 0,
            envolvente: 0,
            env_si: false,
            volumen: 15,
            desliz_vol: 0,
            ruido: 0,
            sample: 0,
            pos_sample: usize::MAX,
            ornamento: 0,
            pos_ornamento: 0,
            ac_nota: 0,
            ac_tono: 0,
            ac_ruido: 0,
            ac_ruido_s: 0,
            ac_env: 0,
            suma_tono: 0,
            desliz: 0,
            glissando: 0,
            direccion: 0,
        }
    }
}

#[derive(Clone)]
struct Ftc {
    samples: Vec<ObjetoFtc<LineaSampleFtc>>,
    ornamentos: Vec<ObjetoFtc<LineaOrnFtc>>,
    posiciones: Vec<(usize, i32)>,
    bucle: usize,
    patrones: Vec<Vec<[CeldaFtc; 3]>>,
    /// Cual de las tres tablas de notas usa.
    tabla: u8,
    tempo: u32,
    tempo_inicial: u32,
    c: [CanalFtc; 3],
    posicion: usize,
    fila: usize,
    cuenta: u32,
    transporte: i32,
    env_tipo: u8,
    env_sucia: bool,
    ruido: u8,
    /// Si en el cuadro que viene hay que avisar de la vuelta.
    aviso: bool,
}

impl Ftc {
    fn nota(&self, n: i32) -> i32 {
        let n = n.clamp(0, 95) as usize;
        match self.tabla {
            1 => NOTAS_STK[n] as i32,
            2 => NOTAS_FTC[n] as i32,
            _ => NOTAS_ST[n] as i32,
        }
    }

    fn empezar(&mut self) {
        self.posicion = 0;
        self.fila = 0;
        self.cuenta = 0;
        self.tempo = self.tempo_inicial;
        self.c = Default::default();
        self.transporte = 0;
        self.env_tipo = 0;
        self.env_sucia = true;
        for i in 0..3 {
            // El sample empieza apagado y el ornamento, en su primera linea.
            self.c[i].pos_sample = self.samples[0].lineas.len();
        }
    }

    /// Mete en el canal lo que trae la celda.
    fn aplicar(&mut self, i: usize, z: &CeldaFtc) {
        if let Some(v) = z.suena {
            self.c[i].pos_sample = if v { 0 } else { self.samples[self.c[i].sample].lineas.len() };
            self.c[i].ac_ruido_s = 0;
            self.c[i].desliz_vol = 0;
            self.c[i].ac_ruido = 0;
            self.c[i].ac_nota = 0;
            self.c[i].pos_ornamento = 0;
            self.c[i].ac_tono = 0;
            self.c[i].ac_env = 0;
            self.c[i].desliz = 0;
            self.c[i].glissando = 0;
            self.c[i].direccion = 0;
        }
        if let Some(n) = z.nota {
            self.c[i].nota_previa = self.c[i].nota;
            self.c[i].nota = n + self.transporte;
        }
        if let Some(v) = z.sample {
            self.c[i].sample = v.min(FTC_SAMPLES - 1);
        }
        if let Some(v) = z.ornamento {
            self.c[i].ornamento = v.min(FTC_ORNAMENTOS - 1);
            self.c[i].pos_ornamento = 0;
            self.c[i].ac_ruido = 0;
            self.c[i].ac_nota = 0;
        }
        if let Some(v) = z.volumen {
            self.c[i].volumen = v as i32;
        }
        for (que, a, b) in z.ordenes.iter() {
            match que {
                1 => {
                    self.env_tipo = *a as u8;
                    self.env_sucia = true;
                    self.c[i].envolvente = *b & 0xFFFF;
                    self.c[i].env_si = true;
                }
                2 => self.c[i].env_si = false,
                3 => self.c[i].ruido = *a,
                4 => self.env_sucia = true,
                5 => self.c[i].glissando = *b,
                6 => {
                    // Deslizar hasta la nota de antes.
                    let desde = self.nota(self.c[i].nota);
                    let hasta = self.nota(self.c[i].nota_previa);
                    let desliz = hasta - desde;
                    self.c[i].desliz = desliz;
                    self.c[i].glissando = if desliz >= 0 { -*a } else { *a };
                    self.c[i].direccion = if desliz >= 0 { -1 } else { 1 };
                }
                _ => {}
            }
        }
    }

    /// Lo que suena este cuadro en un canal.
    fn canal(&mut self, i: usize, q: &mut Cuadro, mezcla: &mut u8) {
        let lo = self.ornamentos[self.c[i].ornamento].linea(self.c[i].pos_ornamento);
        // Los acumuladores devuelven la suma, y solo se guardan si lo dice
        // la propia linea.
        let suma_nota = self.c[i].ac_nota + lo.suma_nota;
        if lo.mantiene_nota {
            self.c[i].ac_nota = suma_nota;
        }
        let suma_ruido = self.c[i].ac_ruido + lo.suma_ruido;
        if lo.mantiene_ruido {
            self.c[i].ac_ruido = suma_ruido;
        }
        let (tam_o, bucle_o) = {
            let o = &self.ornamentos[self.c[i].ornamento];
            (o.lineas.len(), o.bucle)
        };
        self.c[i].pos_ornamento += 1;
        if self.c[i].pos_ornamento == tam_o {
            self.c[i].pos_ornamento = bucle_o;
        }
        let (tam_s, bucle_s) = {
            let sa = &self.samples[self.c[i].sample];
            (sa.lineas.len(), sa.bucle)
        };
        if self.c[i].pos_sample < tam_s {
            let ls = self.samples[self.c[i].sample].linea(self.c[i].pos_sample);
            let suma_ruido_s = self.c[i].ac_ruido_s + ls.ruido;
            if ls.acumula_ruido {
                self.c[i].ac_ruido_s = suma_ruido_s;
            }
            if ls.mascara_ruido {
                *mezcla |= 8 << i;
            } else {
                self.ruido = ((self.c[i].ruido + suma_ruido + suma_ruido_s) & 0x1F) as u8;
            }
            let suma_tono = self.c[i].ac_tono + ls.tono;
            if ls.acumula_tono {
                self.c[i].ac_tono = suma_tono;
            }
            self.c[i].suma_tono = suma_tono;
            if ls.mascara_tono {
                *mezcla |= 1 << i;
            }
            self.c[i].desliz_vol += ls.desliz_vol;
            let v = (ls.nivel + self.c[i].desliz_vol).clamp(0, 15);
            let nivel = ((self.c[i].volumen * 17 + i32::from(self.c[i].volumen > 7)) * v + 128) / 256;
            q.reg[8 + i] = nivel.clamp(0, 15) as u8;
            let suma_env = self.c[i].ac_env + ls.suma_env;
            if ls.acumula_env {
                self.c[i].ac_env = suma_env;
            }
            if ls.con_envolvente && self.c[i].env_si {
                q.reg[8 + i] |= 0x10;
                let tono = (self.c[i].envolvente - suma_env) as u16;
                q.reg[11] = tono as u8;
                q.reg[12] = (tono >> 8) as u8;
            }
            self.c[i].pos_sample += 1;
            if self.c[i].pos_sample == tam_s {
                self.c[i].pos_sample = bucle_s;
            }
        } else {
            q.reg[8 + i] = 0;
            *mezcla |= (1 << i) | (8 << i);
        }
        // El tono se escribe siempre, suene o no el sample.
        self.c[i].desliz += self.c[i].glissando;
        if (self.c[i].direccion > 0 && self.c[i].desliz >= 0) || (self.c[i].direccion < 0 && self.c[i].desliz < 0) {
            self.c[i].desliz = 0;
            self.c[i].glissando = 0;
        }
        let tono = (self.nota(self.c[i].nota + suma_nota) + self.c[i].suma_tono + self.c[i].desliz) & 0xFFF;
        q.reg[i * 2] = tono as u8;
        q.reg[i * 2 + 1] = (tono >> 8) as u8;
    }

    fn cuadro(&mut self) -> Cuadro {
        let mut q = Cuadro { vuelta: core::mem::take(&mut self.aviso), ..Default::default() };
        let patron = self.posiciones.get(self.posicion).map(|p| p.0).unwrap_or(usize::MAX);
        if self.cuenta == 0 {
            if self.fila == 0 {
                self.transporte = self.posiciones.get(self.posicion).map(|p| p.1).unwrap_or(0);
            }
            let celdas = self.patrones.get(patron).and_then(|p| p.get(self.fila)).copied();
            if let Some(celdas) = celdas {
                for i in 0..3 {
                    if let Some(t) = celdas[i].tempo {
                        self.tempo = t;
                    }
                    if celdas[i].hay {
                        let z = celdas[i];
                        self.aplicar(i, &z);
                    }
                }
            }
        }
        if self.env_sucia {
            q.forma = Some(self.env_tipo);
            self.env_sucia = false;
        }
        let mut mezcla = 0u8;
        for i in 0..3 {
            self.canal(i, &mut q, &mut mezcla);
        }
        q.reg[6] = self.ruido;
        q.reg[7] = mezcla;
        self.cuenta += 1;
        if self.cuenta >= self.tempo.max(1) {
            self.cuenta = 0;
            self.fila += 1;
            if self.fila >= self.patrones.get(patron).map(|p| p.len()).unwrap_or(0) {
                self.fila = 0;
                if self.posicion + 1 >= self.posiciones.len() {
                    self.posicion = self.bucle.min(self.posiciones.len().saturating_sub(1));
                    // El aviso de la vuelta se da en el cuadro siguiente, que es ya
                    // el primero de la repeticion.
                    self.aviso = true;
                } else {
                    self.posicion += 1;
                }
            }
        }
        q
    }
}

/// Mira si es un Fast Tracker. Devuelve (cuantas posiciones, donde empieza
/// la tabla de patrones, cuantos patrones, el desfase de las direcciones).
fn mira_ftc(d: &[u8]) -> Option<(usize, usize, usize, usize)> {
    if d.len() < 212 + 4 || !(0x03..=0xFF).contains(&d[69]) || d[70] == 0xFF {
        return None;
    }
    let w = |i: usize| d[i] as usize | (d[i + 1] as usize) << 8;
    if d[76] > 0x02 {
        return None;
    }
    // Las posiciones van detras de la cabecera y acaban en 0xFF.
    if d[212] > 0x1F || (d[214] != 0xFF && d[214] > 0x1F) {
        return None;
    }
    let mut cuantas = 0usize;
    while 212 + cuantas * 2 + 1 < d.len() && d[212 + cuantas * 2] != 0xFF {
        if d[212 + cuantas * 2] > 0x1F {
            return None;
        }
        cuantas += 1;
    }
    if cuantas == 0 {
        return None;
    }
    // La tabla de patrones acaba en 0xFFFF; la primera direccion que trae
    // dice donde se cargaba.
    let tabla = w(75);
    if tabla + 6 > d.len() {
        return None;
    }
    let (mut donde, mut primera, mut cuantos) = (tabla, 0usize, 0usize);
    loop {
        if donde + 6 > d.len() {
            return None;
        }
        let o = w(donde);
        if o == 0xFFFF {
            let detras = donde + 2;
            if primera < detras {
                return None;
            }
            return Some((cuantas, tabla, cuantos, primera - detras));
        }
        if primera == 0 && o != 0 {
            primera = o;
        }
        donde += 6;
        cuantos += 1;
        if cuantos > 32 {
            return None;
        }
    }
}

/// Si es un Fast Tracker.
pub fn es_ftc(d: &[u8]) -> bool {
    match mira_ftc(d) {
        // Y que los samples y los ornamentos caigan dentro del fichero.
        Some((_, _, _, desfase)) => {
            let w = |i: usize| d[i] as usize | (d[i + 1] as usize) << 8;
            (0..FTC_SAMPLES).all(|i| w(82 + i * 2).checked_sub(desfase).map(|o| o + 3 <= d.len()).unwrap_or(false))
                && (0..FTC_ORNAMENTOS).all(|i| w(146 + i * 2).checked_sub(desfase).map(|o| o + 3 <= d.len()).unwrap_or(false))
        }
        None => false,
    }
}

// ---------------------------------------------------------------------------
// Global Tracker (`.gtr`)
//
// Portado de ZXTune: `module/players/aym/globaltracker.cpp` y
// `formats/chiptune/aym/globaltracker.cpp`.
// ---------------------------------------------------------------------------

/// Cuantos samples, ornamentos y patrones caben en la cabecera.
const GTR_SAMPLES: usize = 15;
const GTR_ORNAMENTOS: usize = 16;
const GTR_PATRONES: usize = 32;
/// Lo que ocupa la cabecera con una sola posicion.
const GTR_CABEZA: usize = 296;

/// Una linea de un sample del Global Tracker.
#[derive(Clone, Copy, Default)]
struct LineaSampleGtr {
    nivel: i32,
    ruido: u8,
    mascara_tono: bool,
    mascara_ruido: bool,
    mascara_envolvente: bool,
    vibrato: i32,
}

/// Una celda del patron del Global Tracker.
#[derive(Clone, Copy, Default)]
struct CeldaGtr {
    hay: bool,
    suena: Option<bool>,
    nota: Option<i32>,
    sample: Option<usize>,
    ornamento: Option<usize>,
    volumen: Option<i32>,
    env: Option<(u8, u8)>,
    env_no: bool,
}

/// Un canal del Global Tracker.
#[derive(Clone, Copy, Default)]
struct CanalGtr {
    suena: bool,
    envolvente: bool,
    nota: i32,
    sample: usize,
    pos_sample: usize,
    ornamento: usize,
    pos_ornamento: usize,
    volumen: i32,
}

#[derive(Clone)]
struct Gtr {
    samples: Vec<ObjetoFtc<LineaSampleGtr>>,
    ornamentos: Vec<ObjetoFtc<i8>>,
    posiciones: Vec<usize>,
    bucle: usize,
    patrones: Vec<Vec<[CeldaGtr; 3]>>,
    tempo: u32,
    c: [CanalGtr; 3],
    posicion: usize,
    fila: usize,
    cuenta: u32,
    aviso: bool,
}

impl Gtr {
    fn empezar(&mut self) {
        self.posicion = 0;
        self.fila = 0;
        self.cuenta = 0;
        self.c = Default::default();
    }

    /// Mete en el canal lo que trae la celda.
    fn aplicar(&mut self, i: usize, z: &CeldaGtr, q: &mut Cuadro) {
        if let Some(v) = z.suena {
            self.c[i].suena = v;
        }
        if let Some(n) = z.nota {
            self.c[i].nota = n;
            self.c[i].pos_sample = 0;
            self.c[i].pos_ornamento = 0;
        }
        if let Some(v) = z.sample {
            self.c[i].sample = v.min(GTR_SAMPLES - 1);
        }
        if let Some(v) = z.ornamento {
            self.c[i].ornamento = v.min(GTR_ORNAMENTOS - 1);
            self.c[i].pos_ornamento = 0;
        }
        if let Some(v) = z.volumen {
            self.c[i].volumen = v;
        }
        if z.env_no {
            self.c[i].envolvente = false;
        }
        if let Some((t, v)) = z.env {
            q.forma = Some(t);
            q.reg[11] = v;
            q.reg[12] = 0;
            self.c[i].envolvente = true;
        }
    }

    /// Lo que suena este cuadro en un canal. El ruido es uno solo para los
    /// tres: se juntan con un «o».
    fn canal(&mut self, i: usize, q: &mut Cuadro, mezcla: &mut u8, ruido: &mut u8) {
        if !self.c[i].suena {
            q.reg[8 + i] = 0;
            *mezcla |= (1 << i) | (8 << i);
            return;
        }
        let ls = self.samples[self.c[i].sample].linea(self.c[i].pos_sample);
        let (tam_s, bucle_s) = {
            let sa = &self.samples[self.c[i].sample];
            (sa.lineas.len(), sa.bucle)
        };
        let o = &self.ornamentos[self.c[i].ornamento];
        let (tam_o, bucle_o, suma) = (o.lineas.len(), o.bucle, o.linea(self.c[i].pos_ornamento) as i32);
        let nota = (self.c[i].nota + suma).clamp(0, 95) as usize;
        let tono = (NOTAS_ST[nota] as i32 + ls.vibrato) & 0xFFF;
        q.reg[i * 2] = tono as u8;
        q.reg[i * 2 + 1] = (tono >> 8) as u8;
        if ls.mascara_tono {
            *mezcla |= 1 << i;
        }
        q.reg[8 + i] = ((ls.nivel - self.c[i].volumen).clamp(0, 255) & 15) as u8;
        if self.c[i].envolvente && ls.mascara_envolvente {
            q.reg[8 + i] |= 0x10;
        }
        *ruido |= ls.ruido;
        if ls.mascara_ruido {
            *mezcla |= 8 << i;
        }
        self.c[i].pos_sample += 1;
        if self.c[i].pos_sample >= tam_s {
            self.c[i].pos_sample = bucle_s;
        }
        self.c[i].pos_ornamento += 1;
        if self.c[i].pos_ornamento >= tam_o {
            self.c[i].pos_ornamento = bucle_o;
        }
    }

    fn cuadro(&mut self) -> Cuadro {
        let mut q = Cuadro { vuelta: core::mem::take(&mut self.aviso), ..Default::default() };
        let patron = self.posiciones.get(self.posicion).copied().unwrap_or(usize::MAX);
        if self.cuenta == 0 {
            let celdas = self.patrones.get(patron).and_then(|p| p.get(self.fila)).copied();
            if let Some(celdas) = celdas {
                for i in 0..3 {
                    if celdas[i].hay {
                        let z = celdas[i];
                        self.aplicar(i, &z, &mut q);
                    }
                }
            }
        }
        let (mut mezcla, mut ruido) = (0u8, 0u8);
        for i in 0..3 {
            self.canal(i, &mut q, &mut mezcla, &mut ruido);
        }
        q.reg[6] = ruido & 0x1F;
        q.reg[7] = mezcla;
        self.cuenta += 1;
        if self.cuenta >= self.tempo.max(1) {
            self.cuenta = 0;
            self.fila += 1;
            if self.fila >= self.patrones.get(patron).map(|p| p.len()).unwrap_or(0) {
                self.fila = 0;
                if self.posicion + 1 >= self.posiciones.len() {
                    self.posicion = self.bucle.min(self.posiciones.len().saturating_sub(1));
                    self.aviso = true;
                } else {
                    self.posicion += 1;
                }
            }
        }
        q
    }
}

/// Mira si es un Global Tracker: la version, los sitios y las posiciones.
/// Devuelve (cuantas posiciones, el desfase de las direcciones).
fn mira_gtr(d: &[u8]) -> Option<(usize, usize)> {
    if !(1500..=0x2800).contains(&d.len()) || !(0x03..=0x0F).contains(&d[0]) || !(0x10..=0x12).contains(&d[4]) {
        return None;
    }
    let cuantas = d[293] as usize;
    if cuantas == 0 || d[294] == 0xFF || GTR_CABEZA - 1 + cuantas > d.len() {
        return None;
    }
    // Cada posicion apunta a un patron de seis bytes, y no hay mas de 32.
    for i in 0..cuantas {
        let o = d[295 + i] as usize;
        if o % 6 != 0 || o / 6 + 1 > GTR_PATRONES {
            return None;
        }
    }
    let desfase = d[5] as usize | (d[6] as usize) << 8;
    let cabeza = GTR_CABEZA - 1 + cuantas;
    // Los samples y los ornamentos que se usen tienen que caer detras de la
    // cabecera y dentro del fichero.
    let w = |i: usize| d[i] as usize | (d[i + 1] as usize) << 8;
    for i in 0..GTR_SAMPLES {
        let o = w(39 + i * 2);
        if o != 0 && (o < desfase || o - desfase < cabeza || o - desfase + 2 > d.len()) {
            return None;
        }
    }
    for i in 0..GTR_ORNAMENTOS {
        let o = w(69 + i * 2);
        if o != 0 && (o < desfase || o - desfase < cabeza || o - desfase + 2 > d.len()) {
            return None;
        }
    }
    Some((cuantas, desfase))
}

/// Si es un Global Tracker.
pub fn es_gtr(d: &[u8]) -> bool {
    mira_gtr(d).is_some()
}

// ---------------------------------------------------------------------------
// Pro Sound Maker (`.psm`)
//
// Portado de ZXTune: `module/players/aym/prosoundmaker.cpp` y
// `formats/chiptune/aym/prosoundmaker_compiled.cpp`.
// ---------------------------------------------------------------------------

/// Cuantos samples y ornamentos puede nombrar un patron.
const PSM_SAMPLES: usize = 15;
const PSM_ORNAMENTOS: usize = 32;

/// Una linea de un sample del Pro Sound Maker.
#[derive(Clone, Copy, Default)]
struct LineaSamplePsm {
    nivel: i32,
    ruido: u8,
    mascara_tono: bool,
    mascara_ruido: bool,
    /// Lo que le suma al tono en cada vuelta.
    desliz: i32,
}

/// Un sample: sus lineas, por donde vuelve y como va cambiando el volumen
/// cada tantas vueltas.
#[derive(Clone, Default)]
struct SamplePsm {
    lineas: Vec<LineaSamplePsm>,
    bucle: usize,
    vueltas: u32,
    delta_vol: i32,
}

/// Lo que lleva la envolvente de un canal: el tipo, y o bien una nota o bien
/// un tono (nunca las dos).
#[derive(Clone, Copy, Default)]
struct EnvPsm {
    reinicia: bool,
    tipo: u8,
    nota: Option<i32>,
    tono: Option<i32>,
}

impl EnvPsm {
    fn puesta(&self) -> bool {
        self.nota.is_some() || self.tono.is_some()
    }
}

/// Una celda del patron del Pro Sound Maker.
#[derive(Clone, Copy, Default)]
struct CeldaPsm {
    hay: bool,
    suena: Option<bool>,
    nota: Option<i32>,
    sample: Option<usize>,
    ornamento: Option<usize>,
    volumen: Option<i32>,
    /// Las ordenes, en orden: 1 envolvente con tono, 2 con nota, 3 sin
    /// ornamento, 4 reiniciar la envolvente.
    ordenes: [(u8, i32, i32); 4],
}

/// Un canal del Pro Sound Maker.
#[derive(Clone, Copy, Default)]
struct CanalPsm {
    suena: bool,
    env: EnvPsm,
    nota: i32,
    sample: usize,
    pos_sample: usize,
    vueltas: u32,
    sample_acabado: bool,
    ornamento: usize,
    pos_ornamento: usize,
    orn_acabado: bool,
    orn_sigue_acabado: bool,
    delta_vol: i32,
    delta_vol_base: i32,
    desliz: i32,
}

#[derive(Clone)]
struct Psm {
    samples: Vec<SamplePsm>,
    ornamentos: Vec<ObjetoFtc<i8>>,
    posiciones: Vec<(usize, i32)>,
    bucle: usize,
    patrones: Vec<Vec<[CeldaPsm; 3]>>,
    /// El compas lo trae cada patron.
    tempos: Vec<u32>,
    tempo: u32,
    c: [CanalPsm; 3],
    posicion: usize,
    fila: usize,
    cuenta: u32,
    ruido: u8,
    aviso: bool,
}

impl Psm {
    fn empezar(&mut self) {
        self.posicion = 0;
        self.fila = 0;
        self.cuenta = 0;
        self.c = Default::default();
        for i in 0..3 {
            // Sin elegir nada, los dos apuntan a la entrada vacia del final.
            self.c[i].sample = 0;
            self.c[i].ornamento = 0;
        }
        self.tempo = self.tempos.first().copied().unwrap_or(6);
    }

    fn nota(&self, n: i32) -> i32 {
        NOTAS_PSM[n.clamp(0, 95) as usize] as i32
    }

    /// Mete en el canal lo que trae la celda.
    fn aplicar(&mut self, i: usize, z: &CeldaPsm, q: &mut Cuadro, transporte: i32) {
        if let Some(v) = z.suena {
            self.c[i].suena = v;
        }
        if let Some(v) = z.sample {
            self.c[i].sample = v.min(PSM_SAMPLES);
        }
        if let Some(v) = z.ornamento {
            self.c[i].ornamento = v.min(PSM_ORNAMENTOS);
            self.c[i].pos_ornamento = 0;
            self.c[i].orn_acabado = false;
            self.c[i].orn_sigue_acabado = false;
            self.c[i].env.nota = None;
            self.c[i].env.tono = None;
            self.c[i].env.reinicia = false;
        }
        if let Some(v) = z.volumen {
            self.c[i].delta_vol_base = v;
        }
        for (que, a, b) in z.ordenes.iter() {
            match que {
                1 => {
                    self.c[i].env.tipo = *a as u8;
                    q.forma = Some(*a as u8);
                    q.reg[11] = *b as u8;
                    q.reg[12] = (*b >> 8) as u8;
                    self.c[i].env.nota = None;
                    self.c[i].env.tono = Some(*b);
                }
                2 => {
                    self.c[i].env.tipo = *a as u8;
                    self.c[i].env.nota = Some(*b);
                    self.c[i].env.tono = None;
                    self.c[i].env.reinicia = true;
                }
                3 => {
                    self.c[i].orn_acabado = true;
                    self.c[i].orn_sigue_acabado = true;
                    self.c[i].pos_ornamento = 0;
                    self.c[i].env.nota = None;
                    self.c[i].env.tono = None;
                }
                4 => {
                    self.c[i].env.reinicia = *a != 0;
                    // El ornamento pasa a ser el vacio.
                    self.c[i].ornamento = self.ornamentos.len() - 1;
                }
                _ => {}
            }
        }
        if let Some(n) = z.nota {
            self.c[i].nota = n + transporte;
            self.c[i].delta_vol = self.c[i].delta_vol_base;
            self.c[i].pos_sample = 0;
            self.c[i].sample_acabado = false;
            self.c[i].desliz = 0;
            self.c[i].vueltas = 1;
            self.c[i].pos_ornamento = 0;
            self.c[i].orn_acabado = self.c[i].orn_sigue_acabado;
            if self.c[i].env.reinicia && self.c[i].env.puesta() {
                q.forma = Some(self.c[i].env.tipo);
                if let Some(nota) = self.c[i].env.nota {
                    // La nota de la envolvente se baja a su octava.
                    let mut n = self.c[i].nota + nota;
                    if n >= 0x60 {
                        n -= 0x60;
                    } else if n >= 0x30 {
                        n -= 0x30;
                    }
                    let f = self.nota((n & 0x7F) + 0x30);
                    q.reg[11] = (f & 0xFF) as u8;
                    q.reg[12] = 0;
                } else if let Some(tono) = self.c[i].env.tono {
                    q.reg[11] = tono as u8;
                    q.reg[12] = (tono >> 8) as u8;
                }
            }
        }
    }

    /// Lo que suena este cuadro en un canal.
    fn canal(&mut self, i: usize, q: &mut Cuadro, mezcla: &mut u8) {
        let con_env = self.c[i].env.puesta();
        let suma = if con_env || self.c[i].orn_acabado { 0 } else { self.ornamentos[self.c[i].ornamento].linea(self.c[i].pos_ornamento) as i32 };
        let ls = self.samples[self.c[i].sample].lineas.get(self.c[i].pos_sample).copied().unwrap_or_default();
        self.c[i].desliz += ls.desliz;
        let tono = (self.nota(self.c[i].nota + suma) + self.c[i].desliz).clamp(0, 4095);
        q.reg[i * 2] = tono as u8;
        q.reg[i * 2 + 1] = (tono >> 8) as u8;
        // El nivel se arma como en la maquina: el bit de la envolvente puede
        // caerse al sumar.
        let mut nivel = (ls.nivel | if con_env { 16 } else { 0 }) + self.c[i].delta_vol - 15;
        if !self.c[i].suena || nivel < 0 {
            nivel = 0;
        }
        q.reg[8 + i] = (nivel & 15) as u8;
        if nivel & 16 != 0 {
            q.reg[8 + i] |= 0x10;
        }
        if ls.mascara_tono {
            *mezcla |= 1 << i;
        }
        if !ls.mascara_ruido && self.c[i].suena {
            if nivel != 0 {
                self.ruido = ls.ruido & 0x1F;
            }
        } else {
            *mezcla |= 8 << i;
        }
        // Y a andar: el sample (con su cuenta de vueltas y su cambio de
        // volumen) y el ornamento.
        let (tam_s, bucle_s, vueltas_s, delta_s) = {
            let sa = &self.samples[self.c[i].sample];
            (sa.lineas.len(), sa.bucle, sa.vueltas, sa.delta_vol)
        };
        if !self.c[i].sample_acabado {
            self.c[i].pos_sample += 1;
            if self.c[i].pos_sample >= tam_s {
                if bucle_s < tam_s {
                    self.c[i].pos_sample = bucle_s;
                    self.c[i].vueltas = self.c[i].vueltas.saturating_sub(1);
                    if self.c[i].vueltas == 0 {
                        self.c[i].vueltas = vueltas_s;
                        self.c[i].delta_vol = (self.c[i].delta_vol + delta_s).clamp(0, 15);
                    }
                } else {
                    self.c[i].suena = false;
                    self.c[i].sample_acabado = true;
                }
            }
        }
        let (tam_o, bucle_o) = {
            let o = &self.ornamentos[self.c[i].ornamento];
            (o.lineas.len(), o.bucle)
        };
        if !self.c[i].orn_acabado {
            self.c[i].pos_ornamento += 1;
            if self.c[i].pos_ornamento >= tam_o {
                if bucle_o < tam_o {
                    self.c[i].pos_ornamento = bucle_o;
                } else {
                    self.c[i].orn_acabado = true;
                }
            }
        }
    }

    fn cuadro(&mut self) -> Cuadro {
        let mut q = Cuadro { vuelta: core::mem::take(&mut self.aviso), ..Default::default() };
        let patron = self.posiciones.get(self.posicion).map(|p| p.0).unwrap_or(usize::MAX);
        if self.cuenta == 0 {
            if self.fila == 0 {
                // El compas lo trae el patron, en su primera fila.
                if let Some(t) = self.tempos.get(patron) {
                    self.tempo = *t;
                }
                for i in 0..3 {
                    self.c[i].env.reinicia = false;
                }
            }
            let transporte = self.posiciones.get(self.posicion).map(|p| p.1).unwrap_or(0);
            let celdas = self.patrones.get(patron).and_then(|p| p.get(self.fila)).copied();
            if let Some(celdas) = celdas {
                for i in 0..3 {
                    if celdas[i].hay {
                        let z = celdas[i];
                        self.aplicar(i, &z, &mut q, transporte);
                    }
                }
            }
        }
        let mut mezcla = 0u8;
        for i in 0..3 {
            self.canal(i, &mut q, &mut mezcla);
        }
        q.reg[6] = self.ruido;
        q.reg[7] = mezcla;
        self.cuenta += 1;
        if self.cuenta >= self.tempo.max(1) {
            self.cuenta = 0;
            self.fila += 1;
            if self.fila >= self.patrones.get(patron).map(|p| p.len()).unwrap_or(0) {
                self.fila = 0;
                if self.posicion + 1 >= self.posiciones.len() {
                    self.posicion = self.bucle.min(self.posiciones.len().saturating_sub(1));
                    self.aviso = true;
                } else {
                    self.posicion += 1;
                }
            }
        }
        q
    }
}

/// Mira si es un Pro Sound Maker compilado. Devuelve los cuatro sitios y
/// cuantas posiciones trae.
fn mira_psm(d: &[u8]) -> Option<(usize, usize, usize, usize, usize)> {
    if d.len() < 0x80 {
        return None;
    }
    let w = |i: usize| d[i] as usize | (d[i + 1] as usize) << 8;
    let (pos, sam, orn, pat) = (w(0), w(2), w(4), w(6));
    // El orden de las tablas es el que dice la documentacion del formato.
    if !(8 <= pos && pos < sam && sam < orn && orn < pat && pat + 7 <= d.len()) {
        return None;
    }
    // Las posiciones acaban en 0xFF; la segunda mitad de esa pareja dice
    // por donde se vuelve.
    let mut cuantas = 0usize;
    loop {
        let e = pos + cuantas * 2;
        if e + 2 > d.len() || cuantas > 256 {
            return None;
        }
        if d[e] == 0xFF {
            break;
        }
        if !(-36..=36).contains(&(d[e + 1] as i8 as i32)) {
            return None;
        }
        cuantas += 1;
    }
    if cuantas == 0 {
        return None;
    }
    Some((pos, sam, orn, pat, cuantas))
}

/// Si es un Pro Sound Maker compilado.
pub fn es_psm(d: &[u8]) -> bool {
    match mira_psm(d) {
        Some((pos, _, _, pat, cuantas)) => {
            // Que los patrones que se nombran existan y traigan un compas
            // con sentido.
            (0..cuantas).all(|i| {
                let n = d[pos + i * 2] as usize;
                let p = pat + n * 7;
                p + 7 <= d.len() && (2..=50).contains(&d[p])
            })
        }
        None => false,
    }
}

// ---------------------------------------------------------------------------
// Pro Sound Creator (`.psc`)
//
// Portado de ZXTune: `module/players/aym/prosoundcreator.cpp` y
// `formats/chiptune/aym/prosoundcreator.cpp`.
// ---------------------------------------------------------------------------

/// Cuantos samples y ornamentos nombra un patron, y lo mas largo que pueden
/// ser.
const PSC_SAMPLES: usize = 32;
const PSC_ORNAMENTOS: usize = 32;
const PSC_LARGO: usize = 32;
/// Lo que ocupa la cabecera: la firma y los cuatro datos del final.
const PSC_CABEZA: usize = 76;

/// Una linea de un sample del Pro Sound Creator.
#[derive(Clone, Copy, Default)]
struct LineaSamplePsc {
    nivel: i32,
    tono: i32,
    suma: i32,
    delta_vol: i32,
    mascara_tono: bool,
    mascara_ruido: bool,
    con_envolvente: bool,
    empieza_bucle: bool,
    acaba_bucle: bool,
}

/// Una linea de un ornamento.
#[derive(Clone, Copy, Default)]
struct LineaOrnPsc {
    suma_nota: i32,
    suma_ruido: i32,
    empieza_bucle: bool,
    acaba_bucle: bool,
}

/// Por donde va un sample o un ornamento.
///
/// Aqui el bucle no es un numero: cada linea dice si empieza o acaba el
/// bucle, y una orden puede pedir que la proxima vuelta se salte.
#[derive(Clone, Copy, Default)]
struct PasoPsc {
    pos: usize,
    bucle: usize,
    saltar: bool,
}

impl PasoPsc {
    fn reiniciar(&mut self) {
        self.pos = 0;
        self.saltar = false;
    }

    /// Avanza segun lo que diga la linea en la que esta.
    fn andar(&mut self, empieza: bool, acaba: bool) {
        if empieza {
            self.bucle = self.pos;
        }
        if acaba {
            if !self.saltar {
                self.pos = self.bucle;
            } else {
                self.saltar = false;
                self.pos += 1;
            }
        } else {
            self.pos += 1;
        }
    }
}

/// El deslizador de tono del Pro Sound Creator.
#[derive(Clone, Copy, Default)]
struct DeslizPsc {
    desvio: i32,
    paso: i32,
    pasos: u32,
}

impl DeslizPsc {
    fn andar(&mut self) -> i32 {
        if self.paso != 0 {
            self.desvio += self.paso;
            if self.pasos != 0 {
                self.pasos -= 1;
                if self.pasos == 0 {
                    self.paso = 0;
                }
            }
            self.desvio
        } else {
            0
        }
    }
}

/// Una celda del patron del Pro Sound Creator.
#[derive(Clone, Copy, Default)]
struct CeldaPsc {
    hay: bool,
    suena: Option<bool>,
    nota: Option<i32>,
    sample: Option<usize>,
    ornamento: Option<usize>,
    volumen: Option<i32>,
    tempo: Option<u32>,
    /// Las ordenes: 1 cortar sample, 2 cortar ornamento, 3 sin ornamento,
    /// 4 envolvente con tipo y tono, 5 envolvente si, 6 envolvente no,
    /// 7 ruido de fondo, 8 glissando, 9 deslizar, 10 deslizar el volumen.
    ordenes: [(u8, i32, i32); 6],
}

/// Un canal del Pro Sound Creator.
#[derive(Clone, Copy, Default)]
struct CanalPsc {
    sample: usize,
    paso_sample: PasoPsc,
    apagado_s: bool,
    ornamento: usize,
    paso_orn: PasoPsc,
    apagado_o: bool,
    desliz: DeslizPsc,
    /// El deslizador de volumen: cada cuantos cuadros y cuanto.
    vol_cada: u32,
    vol_cuenta: u32,
    vol_paso: i32,
    nota: i32,
    suma_tono: i32,
    volumen: i32,
    atenuacion: i32,
    suma_ruido: i32,
    con_envolvente: bool,
}

#[derive(Clone)]
struct Psc {
    samples: Vec<Vec<LineaSamplePsc>>,
    ornamentos: Vec<Vec<LineaOrnPsc>>,
    /// Cada posicion: el patron al que va.
    posiciones: Vec<usize>,
    bucle: usize,
    /// Cada patron: sus filas.
    patrones: Vec<Vec<[CeldaPsc; 3]>>,
    tempo: u32,
    tempo_inicial: u32,
    c: [CanalPsc; 3],
    posicion: usize,
    fila: usize,
    cuenta: u32,
    env_tono: i32,
    ruido_fondo: i32,
    ruido: u8,
    aviso: bool,
}

impl Psc {
    fn empezar(&mut self) {
        self.posicion = 0;
        self.fila = 0;
        self.cuenta = 0;
        self.tempo = self.tempo_inicial;
        self.c = Default::default();
        self.env_tono = 0;
        self.ruido_fondo = 0;
        for i in 0..3 {
            // Hasta que llegue una nota, los dos estan apagados.
            self.c[i].apagado_s = true;
            self.c[i].apagado_o = true;
        }
    }

    fn nota(&self, n: i32) -> i32 {
        NOTAS_ASM[n.clamp(0, 95) as usize] as i32
    }

    /// Mete en el canal lo que trae la celda.
    fn aplicar(&mut self, i: usize, z: &CeldaPsc, q: &mut Cuadro) {
        // El tono que sonaba, que es de donde arranca un glissando.
        let antes = (self.nota(self.c[i].nota) + self.c[i].suma_tono + self.c[i].desliz.desvio) as u16 as i32;
        if let Some(v) = z.suena {
            if v {
                self.c[i].paso_sample.reiniciar();
                self.c[i].paso_orn.reiniciar();
                self.c[i].apagado_s = false;
                self.c[i].apagado_o = false;
                self.c[i].vol_cuenta = 0;
                self.c[i].vol_cada = 0;
                self.c[i].desliz.desvio = 0;
                self.c[i].suma_tono = 0;
                self.c[i].suma_ruido = 0;
                self.c[i].atenuacion = 0;
            } else {
                self.c[i].paso_sample.saltar = false;
                self.c[i].apagado_s = true;
                self.c[i].paso_orn.saltar = false;
                self.c[i].apagado_o = true;
            }
            self.c[i].desliz.paso = 0;
        }
        if let Some(n) = z.nota {
            self.c[i].nota = n;
        }
        if let Some(v) = z.sample {
            self.c[i].sample = v.min(PSC_SAMPLES - 1);
        }
        if let Some(v) = z.ornamento {
            self.c[i].ornamento = v.min(self.ornamentos.len() - 1);
        }
        if let Some(v) = z.volumen {
            self.c[i].volumen = v;
            self.c[i].atenuacion = 0;
        }
        for (que, a, b) in z.ordenes.iter() {
            match que {
                1 => self.c[i].paso_sample.saltar = true,
                2 => self.c[i].paso_orn.saltar = true,
                3 => self.c[i].apagado_o = true,
                4 => {
                    q.forma = Some(*a as u8);
                    self.env_tono = *b & 0xFFFF;
                    q.reg[11] = self.env_tono as u8;
                    q.reg[12] = (self.env_tono >> 8) as u8;
                }
                5 => self.c[i].con_envolvente = true,
                6 => self.c[i].con_envolvente = false,
                7 => self.ruido_fondo = *a,
                8 => {
                    // El glissando va desde donde estaba el tono hasta la
                    // nota, en pasos de lo que diga.
                    let desvio = antes - self.nota(self.c[i].nota);
                    let paso = *a;
                    self.c[i].desliz.desvio = desvio;
                    self.c[i].desliz.paso = if desvio >= 0 { -paso } else { paso };
                    self.c[i].desliz.pasos = if paso != 0 { 1 + (desvio.abs() / paso) as u32 } else { 0 };
                }
                9 => {
                    self.c[i].desliz.paso = *b;
                    self.c[i].desliz.pasos = 0;
                }
                10 => {
                    self.c[i].vol_cada = *a as u32;
                    self.c[i].vol_cuenta = *a as u32;
                    self.c[i].vol_paso = *b;
                }
                _ => {}
            }
        }
    }

    /// Lo que suena este cuadro en un canal.
    fn canal(&mut self, i: usize, q: &mut Cuadro, mezcla: &mut u8) {
        let sam = &self.samples[self.c[i].sample];
        if self.c[i].apagado_s || self.c[i].paso_sample.pos >= sam.len() {
            q.reg[8 + i] = 0;
            return;
        }
        let ls = sam[self.c[i].paso_sample.pos];
        self.c[i].paso_sample.andar(ls.empieza_bucle, ls.acaba_bucle);
        // El ornamento, si sigue vivo, mueve la nota y el ruido.
        let orn = &self.ornamentos[self.c[i].ornamento];
        if !self.c[i].apagado_o && self.c[i].paso_orn.pos < orn.len() {
            let lo = orn[self.c[i].paso_orn.pos];
            self.c[i].suma_ruido += lo.suma_ruido;
            self.c[i].nota += lo.suma_nota;
            // La nota da la vuelta en 0x56, como en la maquina.
            if self.c[i].nota < 0 {
                self.c[i].nota += 0x56;
            } else if self.c[i].nota > 0x55 {
                self.c[i].nota -= 0x56;
            }
            if self.c[i].nota > 0x55 {
                self.c[i].nota = 0x55;
            }
            self.c[i].paso_orn.andar(lo.empieza_bucle, lo.acaba_bucle);
        }
        self.c[i].suma_tono += ls.tono;
        let desvio = self.c[i].desliz.andar();
        let tono = (self.nota(self.c[i].nota) + self.c[i].suma_tono + desvio) & 0xFFF;
        q.reg[i * 2] = tono as u8;
        q.reg[i * 2 + 1] = (tono >> 8) as u8;
        if ls.mascara_tono {
            *mezcla |= 1 << i;
        }
        // El volumen: la atenuacion se guarda ya recortada.
        let paso = if self.c[i].vol_cuenta != 0 {
            self.c[i].vol_cuenta -= 1;
            if self.c[i].vol_cuenta == 0 {
                self.c[i].vol_cuenta = self.c[i].vol_cada;
                self.c[i].vol_paso
            } else {
                0
            }
        } else {
            0
        };
        self.c[i].atenuacion += ls.delta_vol + paso;
        let nivel = (self.c[i].atenuacion + self.c[i].volumen).clamp(0, 15);
        self.c[i].atenuacion = nivel - self.c[i].volumen;
        q.reg[8 + i] = (((1 + nivel) * ls.nivel) >> 4).clamp(0, 15) as u8;
        // La envolvente y el ruido.
        let envolvente = self.c[i].con_envolvente && ls.con_envolvente;
        if envolvente {
            q.reg[8 + i] |= 0x10;
        }
        if envolvente && ls.mascara_ruido {
            self.env_tono = (self.env_tono + ls.suma) & 0xFFFF;
            q.reg[11] = self.env_tono as u8;
            q.reg[12] = (self.env_tono >> 8) as u8;
        } else {
            self.c[i].suma_ruido += ls.suma;
            if !ls.mascara_ruido {
                self.ruido = (self.c[i].suma_ruido & 0x1F) as u8;
            }
        }
        if ls.mascara_ruido {
            *mezcla |= 8 << i;
        }
    }

    fn cuadro(&mut self) -> Cuadro {
        let mut q = Cuadro { vuelta: core::mem::take(&mut self.aviso), ..Default::default() };
        let patron = self.posiciones.get(self.posicion).copied().unwrap_or(usize::MAX);
        if self.cuenta == 0 {
            let celdas = self.patrones.get(patron).and_then(|p| p.get(self.fila)).copied();
            if let Some(celdas) = celdas {
                for i in 0..3 {
                    if let Some(t) = celdas[i].tempo {
                        self.tempo = t;
                    }
                    if celdas[i].hay {
                        let z = celdas[i];
                        self.aplicar(i, &z, &mut q);
                    }
                }
            }
            // El ruido de fondo se suma a los tres en cada fila.
            for i in 0..3 {
                self.c[i].suma_ruido += self.ruido_fondo;
            }
        }
        let mut mezcla = 0u8;
        for i in 0..3 {
            self.canal(i, &mut q, &mut mezcla);
        }
        q.reg[6] = self.ruido;
        q.reg[7] = mezcla;
        self.cuenta += 1;
        if self.cuenta >= self.tempo.max(1) {
            self.cuenta = 0;
            self.fila += 1;
            if self.fila >= self.patrones.get(patron).map(|p| p.len()).unwrap_or(0) {
                self.fila = 0;
                if self.posicion + 1 >= self.posiciones.len() {
                    self.posicion = self.bucle.min(self.posiciones.len().saturating_sub(1));
                    self.aviso = true;
                } else {
                    self.posicion += 1;
                }
            }
        }
        q
    }
}

/// Mira si es un Pro Sound Creator. Devuelve (sitio de las posiciones, de la
/// tabla de ornamentos, donde empiezan los samples, base de los samples,
/// base de los ornamentos, cuantas posiciones).
fn mira_psc(d: &[u8]) -> Option<(usize, usize, usize, usize, usize, usize)> {
    if !(256..=0x4200).contains(&d.len()) {
        return None;
    }
    let w = |i: usize| d[i] as usize | (d[i + 1] as usize) << 8;
    let (samples_ini, posiciones, orn_tabla) = (w(69), w(71), w(74));
    let tempo = d[73];
    if !(2..=50).contains(&tempo) {
        return None;
    }
    if orn_tabla < PSC_CABEZA || samples_ini <= orn_tabla || samples_ini > d.len() || posiciones + 8 > d.len() {
        return None;
    }
    // La version sale de la firma; las viejas guardan los sitios enteros.
    let version = if &d[..5] == b"PSC V" && d[6] == b'.' && d[5].is_ascii_digit() && d[7].is_ascii_digit() && d[8].is_ascii_digit() {
        100 * (d[5] - b'0') as u32 + 10 * (d[7] - b'0') as u32 + (d[8] - b'0') as u32
    } else {
        0
    };
    let (base_s, base_o) = if version == 0 || version >= 103 { (PSC_CABEZA, orn_tabla) } else { (0, 0) };
    // Las posiciones acaban con un 0xFF en el segundo byte.
    let mut cuantas = 0usize;
    loop {
        let e = posiciones + cuantas * 8;
        if e + 4 > d.len() || cuantas > 256 {
            return None;
        }
        if d[e + 1] == 0xFF {
            break;
        }
        cuantas += 1;
    }
    if cuantas == 0 {
        return None;
    }
    // Y los tres flujos de cada posicion tienen que caer dentro.
    for i in 0..cuantas {
        let e = posiciones + i * 8;
        if d[e + 1] == 0 {
            return None;
        }
        for c in 0..3 {
            if w(e + 2 + c * 2) >= d.len() {
                return None;
            }
        }
    }
    // La tabla de samples va justo detras de la cabecera.
    if PSC_CABEZA + PSC_SAMPLES * 2 > d.len() {
        return None;
    }
    Some((posiciones, orn_tabla, samples_ini, base_s, base_o, cuantas))
}

/// Si es un Pro Sound Creator.
pub fn es_psc(d: &[u8]) -> bool {
    mira_psc(d).is_some()
}

// ---------------------------------------------------------------------------
// SQ-Tracker (`.sqt`)
//
// Portado de ZXTune: `module/players/aym/sqtracker.cpp` y
// `formats/chiptune/aym/sqtracker_compiled.cpp`.
//
// Este es distinto a los demas: cada canal tiene su propio patron, y la
// posicion dice cual le toca a cada uno, cuanto transporta y cuanto baja el
// volumen. El largo de la posicion lo manda el patron del canal C.
// ---------------------------------------------------------------------------

/// Los samples y los ornamentos son siempre de 32 lineas.
const SQT_LINEAS: usize = 32;
const SQT_SAMPLES: usize = 26;
const SQT_ORNAMENTOS: usize = 26;
const SQT_PATRONES: usize = 99;

/// Una linea de un sample del SQ-Tracker.
#[derive(Clone, Copy, Default)]
struct LineaSampleSqt {
    nivel: i32,
    ruido: u8,
    con_ruido: bool,
    con_tono: bool,
    desviacion: i32,
}

/// Un sample: 32 lineas, por donde vuelve y hasta donde.
#[derive(Clone, Default)]
struct SampleSqt {
    lineas: Vec<LineaSampleSqt>,
    bucle: u32,
    tope: u32,
}

/// Un ornamento: 32 sumas de nota, con su vuelta.
#[derive(Clone, Default)]
struct OrnSqt {
    lineas: Vec<i8>,
    bucle: u32,
    tope: u32,
}

/// Una celda de un patron del SQ-Tracker.
#[derive(Clone, Copy, Default)]
struct CeldaSqt {
    hay: bool,
    suena: Option<bool>,
    nota: Option<i32>,
    sample: Option<usize>,
    ornamento: Option<usize>,
    /// Las ordenes: 1 atenuacion, 2 sumar a la atenuacion, 3 atenuacion de
    /// todos, 4 sumar a la de todos, 5 glissando, 6 envolvente.
    ordenes: [(u8, i32, i32); 4],
    /// El compas que pone esta linea y lo que le suma.
    tempo: Option<u32>,
    tempo_suma: u32,
}

/// Lo que la posicion le dice a un canal.
#[derive(Clone, Copy, Default)]
struct CanalDePosicion {
    patron: usize,
    transporte: i32,
    atenuacion: i32,
    con_efectos: bool,
}

/// Un canal del SQ-Tracker.
#[derive(Clone, Copy, Default)]
struct CanalSqt {
    nota: i32,
    atenuacion: i32,
    transporte: i32,
    sample: Option<usize>,
    tick_sample: i32,
    pos_sample: usize,
    ornamento: Option<usize>,
    tick_orn: i32,
    pos_orn: usize,
    envolvente: bool,
    desliz: i32,
    glissando: i32,
}

#[derive(Clone)]
struct Sqt {
    samples: Vec<SampleSqt>,
    ornamentos: Vec<OrnSqt>,
    patrones: Vec<Vec<CeldaSqt>>,
    posiciones: Vec<([CanalDePosicion; 3], u32)>,
    bucle: usize,
    c: [CanalSqt; 3],
    posicion: usize,
    fila: usize,
    cuenta: u32,
    tempo: u32,
    ruido: u8,
    aviso: bool,
}

impl Sqt {
    fn empezar(&mut self) {
        self.posicion = 0;
        self.fila = 0;
        self.cuenta = 0;
        self.c = Default::default();
        self.tempo = self.posiciones.first().map(|p| p.1).unwrap_or(6).max(1);
    }

    /// Cuantas filas tiene la posicion: las del patron del canal C.
    fn filas_de(&self, pos: usize) -> usize {
        self.posiciones
            .get(pos)
            .and_then(|p| self.patrones.get(p.0[2].patron))
            .map(|p| p.len())
            .unwrap_or(0)
    }

    /// Mete en el canal lo que trae la celda.
    fn aplicar(&mut self, i: usize, z: &CeldaSqt, q: &mut Cuadro, con_efectos: bool) {
        if let Some(v) = z.suena {
            if !v {
                self.c[i].sample = None;
                self.c[i].ornamento = None;
            }
        }
        if let Some(n) = z.nota {
            self.c[i].nota = n;
        }
        if let Some(v) = z.sample {
            self.c[i].sample = Some(v.min(SQT_SAMPLES));
            self.c[i].tick_sample = 32;
            self.c[i].pos_sample = 0;
            self.c[i].ornamento = None;
            self.c[i].envolvente = false;
            self.c[i].glissando = 0;
        }
        if let Some(v) = z.ornamento {
            self.c[i].ornamento = Some(v.min(SQT_ORNAMENTOS));
            self.c[i].tick_orn = 32;
            self.c[i].pos_orn = 0;
        }
        for (que, a, b) in z.ordenes.iter() {
            // Sin efectos, las atenuaciones no se hacen caso; la envolvente
            // y el glissando si.
            match que {
                1 if con_efectos => self.c[i].atenuacion = *a,
                2 if con_efectos => self.c[i].atenuacion = (self.c[i].atenuacion + *b) & 15,
                3 if con_efectos => {
                    for k in 0..3 {
                        self.c[k].atenuacion = *a;
                    }
                }
                4 if con_efectos => {
                    for k in 0..3 {
                        self.c[k].atenuacion = (self.c[k].atenuacion + *b) & 15;
                    }
                }
                5 => {
                    self.c[i].glissando = *b;
                    self.c[i].desliz = 0;
                }
                6 => {
                    q.forma = Some(*a as u8);
                    q.reg[11] = *b as u8;
                    q.reg[12] = (*b >> 8) as u8;
                    self.c[i].envolvente = true;
                }
                _ => {}
            }
        }
    }

    /// Lo que suena este cuadro en un canal.
    fn canal(&mut self, i: usize, q: &mut Cuadro, mezcla: &mut u8) {
        let Some(ns) = self.c[i].sample else {
            q.reg[8 + i] = 0;
            *mezcla |= (1 << i) | (8 << i);
            return;
        };
        let (ls, bucle_s, tope_s) = {
            let sa = &self.samples[ns.min(self.samples.len() - 1)];
            (sa.lineas.get(self.c[i].pos_sample).copied().unwrap_or_default(), sa.bucle, sa.tope)
        };
        self.c[i].pos_sample += 1;
        q.reg[8 + i] = (ls.nivel - self.c[i].atenuacion).clamp(0, 15) as u8;
        if ls.nivel == 0 && self.c[i].envolvente {
            q.reg[8 + i] |= 0x10;
        }
        if ls.con_ruido {
            self.ruido = ls.ruido & 0x1F;
        } else {
            *mezcla |= 8 << i;
        }
        if !ls.con_tono {
            *mezcla |= 1 << i;
        }
        // El ornamento mueve la nota y, al acabarse, vuelve por donde diga
        // el propio ornamento o, si no, por donde diga el sample.
        let mut nota = self.c[i].nota;
        if let Some(no) = self.c[i].ornamento {
            let o = &self.ornamentos[no.min(self.ornamentos.len() - 1)];
            let (bucle_o, tope_o) = (o.bucle, o.tope);
            nota += o.lineas.get(self.c[i].pos_orn).copied().unwrap_or(0) as i32;
            self.c[i].pos_orn += 1;
            self.c[i].tick_orn -= 1;
            if self.c[i].tick_orn == 0 {
                if bucle_o != SQT_LINEAS as u32 {
                    self.c[i].pos_orn = bucle_o as usize;
                    self.c[i].tick_orn = tope_o as i32 - bucle_o as i32;
                } else {
                    self.c[i].pos_orn = bucle_s as usize;
                    self.c[i].tick_orn = tope_s as i32 - bucle_s as i32;
                }
            }
        }
        nota += self.c[i].transporte;
        let desvio = ls.desviacion + if self.c[i].glissando != 0 { self.c[i].desliz } else { 0 };
        let tono = (NOTAS_SQT[nota.clamp(0, 95) as usize] as i32 + desvio) & 0xFFF;
        q.reg[i * 2] = tono as u8;
        q.reg[i * 2 + 1] = (tono >> 8) as u8;
        self.c[i].tick_sample -= 1;
        if self.c[i].tick_sample == 0 {
            self.c[i].pos_sample = bucle_s as usize;
            self.c[i].tick_sample = tope_s as i32 - bucle_s as i32;
            if bucle_s == SQT_LINEAS as u32 {
                self.c[i].sample = None;
                self.c[i].ornamento = None;
            }
        }
        self.c[i].desliz += self.c[i].glissando;
    }

    fn cuadro(&mut self) -> Cuadro {
        let mut q = Cuadro { vuelta: core::mem::take(&mut self.aviso), ..Default::default() };
        if self.cuenta == 0 {
            let pos = self.posiciones.get(self.posicion).copied().unwrap_or_default();
            if self.fila == 0 {
                // Al empezar la posicion, cada canal coge su atenuacion y su
                // transporte.
                for i in 0..3 {
                    self.c[i].atenuacion = pos.0[i].atenuacion;
                    self.c[i].transporte = pos.0[i].transporte;
                }
                self.tempo = if pos.1 != 0 { pos.1 } else { 32 };
            }
            // Los canales se miran de C a A, que es como manda el orden en
            // las atenuaciones de todos.
            for idx in 0..3 {
                let i = 2 - idx;
                let p = pos.0[i];
                let celda = self.patrones.get(p.patron).and_then(|x| x.get(self.fila)).copied();
                let Some(z) = celda else { continue };
                if !z.hay {
                    continue;
                }
                if p.con_efectos {
                    if let Some(t) = z.tempo {
                        self.tempo = t;
                    }
                }
                self.aplicar(i, &z, &mut q, p.con_efectos);
                if p.con_efectos && z.tempo_suma != 0 {
                    self.tempo = (self.tempo + z.tempo_suma) & 31;
                }
            }
        }
        let mut mezcla = 0u8;
        for idx in 0..3 {
            self.canal(2 - idx, &mut q, &mut mezcla);
        }
        q.reg[6] = self.ruido;
        q.reg[7] = mezcla;
        self.cuenta += 1;
        if self.cuenta >= self.tempo.max(1) {
            self.cuenta = 0;
            self.fila += 1;
            if self.fila >= self.filas_de(self.posicion) {
                self.fila = 0;
                if self.posicion + 1 >= self.posiciones.len() {
                    self.posicion = self.bucle.min(self.posiciones.len().saturating_sub(1));
                    self.aviso = true;
                } else {
                    self.posicion += 1;
                }
            }
        }
        q
    }
}

/// Mira si es un SQ-Tracker. Devuelve el desfase que hay que quitarle a lo
/// que apuntan las tablas.
fn mira_sqt(d: &[u8]) -> Option<usize> {
    if !(256..=0x3600).contains(&d.len()) {
        return None;
    }
    let w = |i: usize| d[i] as usize | (d[i + 1] as usize) << 8;
    let (samples, ornamentos, patrones, posiciones, bucle) = (w(2), w(4), w(6), w(8), w(10));
    // Las tablas se cuentan desde el 1, asi que el desfase son dos bytes
    // menos que donde empieza la de samples.
    let desfase = samples.checked_sub(10)?;
    for t in [samples, ornamentos, patrones, posiciones, bucle] {
        let o = t.checked_sub(desfase)?;
        if o + 2 > d.len() {
            return None;
        }
    }
    // La primera posicion tiene que nombrar tres patrones que existan.
    let p = posiciones - desfase;
    if p + 7 > d.len() {
        return None;
    }
    for c in 0..3 {
        let n = (d[p + c * 2] & 127) as usize;
        if n == 0 || n > SQT_PATRONES {
            return None;
        }
        let e = (patrones + n * 2).checked_sub(desfase)?;
        if e + 2 > d.len() {
            return None;
        }
        let dir = w(e).checked_sub(desfase)?;
        if dir >= d.len() || !(11..=64).contains(&d[dir]) {
            return None;
        }
    }
    Some(desfase)
}

/// Si es un SQ-Tracker.
pub fn es_sqt(d: &[u8]) -> bool {
    mira_sqt(d).is_some()
}

/// Vuelve a leer los datos de una nota ya leida, para repetirla.
fn lee_nota_sqt(d: &Datos, donde: usize, z: &mut CeldaSqt) {
    let cmd = d.b(donde);
    if cmd < 0x80 {
        parametros_sqt(d, donde + 1, z);
    } else {
        z.sample = Some((cmd & 31) as usize);
    }
}

/// Lee lo que viene detras de una nota: sample, ornamento y efecto.
fn parametros_sqt(d: &Datos, desde: usize, z: &mut CeldaSqt) -> usize {
    let mut cur = desde;
    let cmd = d.b(cur);
    cur += 1;
    if cmd & 128 != 0 {
        let sample = ((cmd >> 1) & 31) as usize;
        if sample != 0 {
            z.sample = Some(sample);
        }
        if cmd & 64 != 0 {
            let par = d.b(cur);
            cur += 1;
            let ornamento = (par >> 4) as usize | ((cmd & 1) as usize) << 4;
            if ornamento != 0 {
                z.ornamento = Some(ornamento);
            }
            let efecto = par & 15;
            if efecto != 0 {
                let v = d.b(cur);
                cur += 1;
                efecto_sqt(efecto, v, z);
            }
        }
    } else {
        let v = d.b(cur);
        cur += 1;
        efecto_sqt(cmd, v, z);
    }
    cur
}

/// Apunta en la celda el efecto que toque.
fn efecto_sqt(codigo: u8, par: u8, z: &mut CeldaSqt) {
    let mut poner = |que: u8, a: i32, b: i32| {
        if let Some(sitio) = z.ordenes.iter_mut().find(|o| o.0 == que || o.0 == 0) {
            *sitio = (que, a, b);
        }
    };
    match codigo.wrapping_sub(1) {
        0 => poner(1, (par & 15) as i32, 0),
        1 => poner(2, 0, par as i8 as i32),
        2 => poner(3, par as i32, 0),
        3 => poner(4, 0, par as i8 as i32),
        4 => z.tempo = Some(if par & 31 != 0 { (par & 31) as u32 } else { 32 }),
        5 => z.tempo_suma = z.tempo_suma.wrapping_add(par as u32),
        6 => poner(5, 0, -(par as i32)),
        7 => poner(5, 0, par as i32),
        otro => poner(6, (otro & 15) as i32, par as i32),
    }
}

// ---------------------------------------------------------------------------
// La cancion
// ---------------------------------------------------------------------------

#[derive(Clone)]
enum Rutina {
    Asc(Box<Asc>),
    Sqt(Box<Sqt>),
    Psc(Box<Psc>),
    Psm(Box<Psm>),
    Gtr(Box<Gtr>),
    Ftc(Box<Ftc>),
    Stp(Box<Stp>),
    St(Box<St>),
    Pt1(Box<Pt1>),
    Pt2(Box<Pt2>),
    Pt3(Box<Pt3>),
    Stc(Box<Stc>),
}

impl Rutina {
    fn empezar(&mut self) {
        match self {
            Rutina::Asc(p) => p.empezar(),
            Rutina::Sqt(p) => p.empezar(),
            Rutina::Psc(p) => p.empezar(),
            Rutina::Psm(p) => p.empezar(),
            Rutina::Gtr(p) => p.empezar(),
            Rutina::Ftc(p) => p.empezar(),
            Rutina::Stp(p) => p.empezar(),
            Rutina::St(p) => p.empezar(),
            Rutina::Pt1(p) => p.empezar(),
            Rutina::Pt2(p) => p.empezar(),
            Rutina::Pt3(p) => p.empezar(),
            Rutina::Stc(s) => s.empezar(),
        }
    }
    fn cuadro(&mut self) -> Cuadro {
        match self {
            Rutina::Asc(p) => p.cuadro(),
            Rutina::Sqt(p) => p.cuadro(),
            Rutina::Psc(p) => p.cuadro(),
            Rutina::Psm(p) => p.cuadro(),
            Rutina::Gtr(p) => p.cuadro(),
            Rutina::Ftc(p) => p.cuadro(),
            Rutina::Stp(p) => p.cuadro(),
            Rutina::St(p) => p.cuadro(),
            Rutina::Pt1(p) => p.cuadro(),
            Rutina::Pt2(p) => p.cuadro(),
            Rutina::Pt3(p) => p.cuadro(),
            Rutina::Stc(s) => s.cuadro(),
        }
    }
}

pub struct Rastreador {
    /// Una rutina por chip: dos en los modulos TurboSound.
    rutinas: Vec<Rutina>,
    ay: Vec<Ay>,
    remuestreo: Remuestreo,
    /// Los pasos del chip por cuadro no son un numero entero: lo que sobra
    /// de cada cuadro se guarda para el siguiente.
    resto: u32,
    quedan: u32,
    acabada: bool,
    ficha: Ficha,
}

fn texto(d: &[u8]) -> String {
    d.iter().map(|b| if (0x20..0x7F).contains(b) { *b as char } else { ' ' }).collect::<String>().trim().to_string()
}

impl Rastreador {
    pub fn abrir_sqt(d: &[u8]) -> Result<Rastreador, Fallo> {
        let desfase = mira_sqt(d).ok_or(Fallo::Desconocido)?;
        let datos = Datos(d.to_vec());
        let w = |i: usize| datos.w(i) as usize;
        let (t_samples, t_ornamentos, t_patrones, t_posiciones, t_bucle) = (w(2), w(4), w(6), w(8), w(10));
        // Donde esta el objeto numero `n` de una tabla (que empieza en el 1).
        let sitio = |tabla: usize, n: usize| -> Option<usize> {
            let e = (tabla + n * 2).checked_sub(desfase)?;
            if e + 2 > d.len() {
                return None;
            }
            w(e).checked_sub(desfase).filter(|o| *o < d.len())
        };
        // Los samples: dos bytes de vuelta y 32 lineas de tres.
        let samples: Vec<SampleSqt> = (0..=SQT_SAMPLES)
            .map(|n| {
                let mut sa = SampleSqt { lineas: vec![LineaSampleSqt::default(); SQT_LINEAS], bucle: SQT_LINEAS as u32, tope: SQT_LINEAS as u32 };
                let Some(p) = sitio(t_samples, n) else { return sa };
                if p + 2 + SQT_LINEAS * 3 > d.len() {
                    return sa;
                }
                for i in 0..SQT_LINEAS {
                    let l = p + 2 + i * 3;
                    let (vol, banderas, bajo) = (d[l], d[l + 1], d[l + 2]);
                    // El desvio del tono viene en doce bits con su signo en
                    // el bit 4 de las banderas.
                    let crudo = bajo as i32 | ((banderas & 15) as i32) << 8;
                    sa.lineas[i] = LineaSampleSqt {
                        nivel: (vol & 15) as i32,
                        ruido: ((vol & 240) >> 3) | ((banderas & 128) >> 7),
                        con_ruido: banderas & 32 != 0,
                        con_tono: banderas & 64 != 0,
                        desviacion: if banderas & 16 != 0 { crudo } else { -crudo },
                    };
                }
                sa.bucle = (d[p] as u32).min(SQT_LINEAS as u32);
                sa.tope = (sa.bucle + d[p + 1] as u32).min(SQT_LINEAS as u32);
                sa
            })
            .collect();
        let ornamentos: Vec<OrnSqt> = (0..=SQT_ORNAMENTOS)
            .map(|n| {
                let mut o = OrnSqt { lineas: vec![0i8; SQT_LINEAS], bucle: SQT_LINEAS as u32, tope: SQT_LINEAS as u32 };
                let Some(p) = sitio(t_ornamentos, n) else { return o };
                if p + 2 + SQT_LINEAS > d.len() {
                    return o;
                }
                for i in 0..SQT_LINEAS {
                    o.lineas[i] = d[p + 2 + i] as i8;
                }
                o.bucle = (d[p] as u32).min(SQT_LINEAS as u32);
                o.tope = (o.bucle + d[p + 1] as u32).min(SQT_LINEAS as u32);
                o
            })
            .collect();
        // Las posiciones: siete bytes, tres canales y el compas. Se acaban
        // cuando alguno de los tres no nombra patron.
        let mut posiciones = Vec::new();
        let mut bucle = 0usize;
        let mut p = t_posiciones.checked_sub(desfase).ok_or(Fallo::Desconocido)?;
        let fin_bucle = t_bucle.checked_sub(desfase).ok_or(Fallo::Desconocido)?;
        loop {
            if p == fin_bucle {
                bucle = posiciones.len();
            }
            if p + 7 > d.len() || posiciones.len() > 200 {
                break;
            }
            if (0..3).any(|c| d[p + c * 2] & 127 == 0) {
                break;
            }
            let mut canales = [CanalDePosicion::default(); 3];
            for c in 0..3 {
                // En el fichero van al reves: primero el C.
                let b = p + (2 - c) * 2;
                let t = (d[b + 1] >> 4) as i32;
                canales[c] = CanalDePosicion {
                    patron: (d[b] & 127) as usize,
                    // El transporte de 9 para arriba es negativo.
                    transporte: if t < 9 { t } else { -(t - 9) - 1 },
                    atenuacion: (d[b + 1] & 15) as i32,
                    con_efectos: d[b] & 128 != 0,
                };
            }
            posiciones.push((canales, d[p + 6] as u32));
            p += 7;
        }
        if posiciones.is_empty() {
            return Err(Fallo::Desconocido);
        }
        // Los patrones: cada uno es el flujo de un solo canal.
        let mut patrones: Vec<Vec<CeldaSqt>> = vec![Vec::new(); SQT_PATRONES + 1];
        let mut hay = false;
        for n in 1..=SQT_PATRONES {
            let Some(base) = sitio(t_patrones, n) else { continue };
            let tam = d[base] as usize;
            if !(11..=64).contains(&tam) {
                continue;
            }
            // Si ninguna posicion lo nombra, no se lee.
            if !posiciones.iter().any(|(cs, _)| cs.iter().any(|c| c.patron == n)) {
                continue;
            }
            let mut filas: Vec<CeldaSqt> = vec![CeldaSqt::default(); tam];
            let mut cur = base + 1;
            let (mut cuenta, mut repetir, mut ultima_nota, mut donde_nota) = (0u32, false, 0i32, 0usize);
            for fila in 0..tam {
                if cuenta != 0 {
                    cuenta -= 1;
                    if repetir {
                        let z = &mut filas[fila];
                        z.hay = true;
                        lee_nota_sqt(&datos, donde_nota, z);
                    }
                    continue;
                }
                let z = &mut filas[fila];
                z.hay = true;
                repetir = false;
                let cmd = datos.b(cur);
                cur += 1;
                match cmd {
                    0x00..=0x5F => {
                        ultima_nota = cmd as i32;
                        donde_nota = cur - 1;
                        z.nota = Some(cmd as i32);
                        cur = parametros_sqt(&datos, cur, z);
                    }
                    0x60..=0x6E => {
                        let par = datos.b(cur);
                        cur += 1;
                        efecto_sqt(cmd - 0x60, par, z);
                    }
                    0x6F => z.suena = Some(false),
                    0x70..=0x7F => {
                        z.suena = Some(false);
                        let par = datos.b(cur);
                        cur += 1;
                        efecto_sqt(cmd - 0x6F, par, z);
                    }
                    0x80..=0x9F => {
                        // La nota de antes, subida o bajada.
                        let suma = (cmd & 15) as i32;
                        ultima_nota += if cmd & 16 != 0 { -suma } else { suma };
                        z.nota = Some(ultima_nota);
                        lee_nota_sqt(&datos, donde_nota, z);
                    }
                    0xA0..=0xBF => {
                        cuenta = (cmd & 15) as u32;
                        if cmd & 16 != 0 {
                            repetir = cuenta != 0;
                            lee_nota_sqt(&datos, donde_nota, z);
                        }
                    }
                    _ => {
                        donde_nota = cur - 1;
                        z.sample = Some((cmd & 31) as usize);
                    }
                }
            }
            patrones[n] = filas;
            hay = true;
        }
        if !hay {
            return Err(Fallo::Desconocido);
        }
        let sqt = Sqt {
            samples,
            ornamentos,
            patrones,
            posiciones,
            bucle,
            c: Default::default(),
            posicion: 0,
            fila: 0,
            cuenta: 0,
            tempo: 6,
            ruido: 0,
            aviso: false,
        };
        let ficha = Ficha { formato: "SQT (SQ-Tracker)".into(), sistema: "ZX Spectrum / AY-3-8910".into(), ..Default::default() };
        crate::debug!(
            "sqt",
            "{} posiciones, vuelta a la {}, {} patrones, desfase {desfase:#x}",
            sqt.posiciones.len(),
            sqt.bucle,
            sqt.patrones.iter().filter(|p| !p.is_empty()).count()
        );
        Ok(Self::con(vec![Rutina::Sqt(Box::new(sqt))], ficha))
    }

    pub fn abrir_psc(d: &[u8]) -> Result<Rastreador, Fallo> {
        let (posiciones, orn_tabla, samples_ini, base_s, base_o, cuantas) = mira_psc(d).ok_or(Fallo::Desconocido)?;
        let datos = Datos(d.to_vec());
        let w = |i: usize| datos.w(i) as usize;
        // Los samples: seis bytes por linea, hasta la que dice que se acabo.
        let samples: Vec<Vec<LineaSamplePsc>> = (0..PSC_SAMPLES)
            .map(|n| {
                let p = base_s + w(PSC_CABEZA + n * 2);
                let mut v = Vec::new();
                for i in 0..PSC_LARGO {
                    let l = p + i * 6;
                    if l + 6 > d.len() {
                        break;
                    }
                    let banderas = d[l + 4];
                    v.push(LineaSamplePsc {
                        nivel: (d[l + 3] & 15) as i32,
                        tono: u16::from_le_bytes([d[l], d[l + 1]]) as i32,
                        suma: d[l + 2] as i8 as i32,
                        delta_vol: i32::from(banderas & 2 != 0) - i32::from(banderas & 4 != 0),
                        mascara_tono: banderas & 1 != 0,
                        mascara_ruido: banderas & 8 != 0,
                        con_envolvente: banderas & 16 == 0,
                        empieza_bucle: banderas & 128 == 0,
                        acaba_bucle: banderas & 64 == 0,
                    });
                    // El bit 5 a cero dice que esta es la ultima.
                    if banderas & 32 == 0 {
                        break;
                    }
                }
                v
            })
            .collect();
        // Los ornamentos: dos bytes por linea. Algunos modulos nombran mas
        // de los que guardan, asi que se mira cuantos caben en la tabla.
        let caben = (samples_ini - orn_tabla) / 2;
        let mut ornamentos: Vec<Vec<LineaOrnPsc>> = (0..caben.min(PSC_ORNAMENTOS))
            .map(|n| {
                let p = base_o + w(orn_tabla + n * 2);
                let mut v = Vec::new();
                for i in 0..PSC_LARGO {
                    let l = p + i * 2;
                    if l + 2 > d.len() {
                        break;
                    }
                    let b = d[l];
                    v.push(LineaOrnPsc {
                        suma_nota: d[l + 1] as i8 as i32,
                        suma_ruido: (b & 31) as i32,
                        empieza_bucle: b & 128 == 0,
                        acaba_bucle: b & 64 == 0,
                    });
                    if b & 32 == 0 {
                        break;
                    }
                }
                v
            })
            .collect();
        ornamentos.resize(PSC_ORNAMENTOS + 1, Vec::new());
        // Las posiciones son la propia lista de patrones: las que repiten
        // tamano y sitios son el mismo patron.
        let mut lista: Vec<(u8, [usize; 3])> = Vec::new();
        let mut orden = Vec::new();
        for i in 0..cuantas {
            let e = posiciones + i * 8;
            let mut dir = [0usize; 3];
            for (c, dr) in dir.iter_mut().enumerate() {
                *dr = w(e + 2 + c * 2);
            }
            let clave = (d[e + 1], dir);
            match lista.iter().position(|x| *x == clave) {
                Some(n) => orden.push(n),
                None => {
                    orden.push(lista.len());
                    lista.push(clave);
                }
            }
        }
        let fin = posiciones + cuantas * 8;
        let bucle = (d[fin] as usize).min(cuantas - 1);
        // Los patrones: tres flujos de ordenes, y el tamano lo dice la
        // propia posicion.
        let mut patrones = Vec::new();
        for (tam, dirs) in lista.iter() {
            let tam = *tam as usize;
            let mut dir = *dirs;
            let (mut periodo, mut cuenta) = ([0u32; 3], [0u32; 3]);
            let mut filas: Vec<[CeldaPsc; 3]> = vec![[CeldaPsc::default(); 3]; tam];
            let mut fila = 0usize;
            while fila < tam {
                let salto = cuenta.iter().copied().min().unwrap_or(0);
                if salto > 0 {
                    // Las filas en espera se saltan enteras.
                    for c in cuenta.iter_mut() {
                        *c -= salto;
                    }
                    fila += salto as usize;
                    continue;
                }
                for i in 0..3 {
                    if cuenta[i] != 0 {
                        cuenta[i] -= 1;
                        continue;
                    }
                    let z = &mut filas[fila][i];
                    z.hay = true;
                    let mut cuantas_ordenes = 0usize;
                    let orden = |z: &mut CeldaPsc, c: &mut usize, que: u8, a: i32, b: i32| {
                        if let Some(sitio) = z.ordenes.iter_mut().find(|o| o.0 == que) {
                            *sitio = (que, a, b);
                        } else if *c < 6 {
                            z.ordenes[*c] = (que, a, b);
                            *c += 1;
                        }
                    };
                    let lee = |dir: &mut usize| {
                        let v = d.get(*dir).copied().unwrap_or(0);
                        *dir += 1;
                        v
                    };
                    while dir[i] < d.len() {
                        let cmd = lee(&mut dir[i]);
                        match cmd {
                            0xC0..=0xFF => {
                                periodo[i] = (cmd - 0xC0) as u32;
                                break;
                            }
                            0xA0..=0xBF => z.ornamento = Some((cmd - 0xA0) as usize),
                            0x80..=0x9F => z.sample = Some((cmd - 0x80) as usize),
                            0x7D => orden(z, &mut cuantas_ordenes, 1, 0, 0),
                            0x7C => z.suena = Some(false),
                            0x7B => {
                                // El ruido de fondo y la envolvente solo los
                                // pone el canal B.
                                let v = lee(&mut dir[i]) as i32;
                                if i == 1 {
                                    orden(z, &mut cuantas_ordenes, 7, v, 0);
                                }
                            }
                            0x7A => {
                                let tipo = (lee(&mut dir[i]) & 15) as i32;
                                let bajo = lee(&mut dir[i]) as i32;
                                let alto = lee(&mut dir[i]) as i32;
                                if i == 1 {
                                    orden(z, &mut cuantas_ordenes, 4, tipo, (alto << 8) | bajo);
                                }
                            }
                            0x71 => {
                                orden(z, &mut cuantas_ordenes, 2, 0, 0);
                                dir[i] += 1;
                            }
                            0x70 => {
                                // El periodo viene con su signo metido en el
                                // bit 6.
                                let v = lee(&mut dir[i]);
                                let periodo = if v & 64 != 0 { -((v | 128) as i8) as i32 } else { v as i32 };
                                let paso = if v & 64 != 0 { -1 } else { 1 };
                                orden(z, &mut cuantas_ordenes, 10, periodo, paso);
                            }
                            0x6F => {
                                orden(z, &mut cuantas_ordenes, 3, 0, 0);
                                dir[i] += 1;
                            }
                            0x6E => z.tempo = Some(lee(&mut dir[i]) as u32),
                            0x6D => {
                                let v = lee(&mut dir[i]) as i32;
                                orden(z, &mut cuantas_ordenes, 8, v, 0);
                            }
                            0x6C => {
                                let v = -(lee(&mut dir[i]) as i8 as i32);
                                orden(z, &mut cuantas_ordenes, 9, 0, v);
                            }
                            0x6B => {
                                let v = lee(&mut dir[i]) as i32;
                                orden(z, &mut cuantas_ordenes, 9, 0, v);
                            }
                            0x58..=0x66 => {
                                z.volumen = Some((cmd - 0x57) as i32);
                                orden(z, &mut cuantas_ordenes, 6, 0, 0);
                            }
                            0x57 => {
                                z.volumen = Some(15);
                                orden(z, &mut cuantas_ordenes, 5, 0, 0);
                            }
                            0x00..=0x56 => {
                                z.nota = Some(cmd as i32);
                                z.suena = Some(true);
                            }
                            _ => {}
                        }
                    }
                    cuenta[i] = periodo[i];
                }
                fila += 1;
            }
            patrones.push(filas);
        }
        let psc = Psc {
            samples,
            ornamentos,
            posiciones: orden,
            bucle,
            patrones,
            tempo: d[73] as u32,
            tempo_inicial: d[73] as u32,
            c: Default::default(),
            posicion: 0,
            fila: 0,
            cuenta: 0,
            env_tono: 0,
            ruido_fondo: 0,
            ruido: 0,
            aviso: false,
        };
        // El titulo y el autor, si lleva la firma.
        let (mut titulo, mut autor) = (String::new(), String::new());
        if &d[..5] == b"PSC V" && &d[9..25] == b" COMPILATION OF " {
            titulo = texto(&d[25..45]);
            if texto(&d[45..49]).eq_ignore_ascii_case("BY") {
                autor = texto(&d[49..69]);
            }
        }
        let ficha = Ficha { formato: "PSC (Pro Sound Creator)".into(), titulo, autor, sistema: "ZX Spectrum / AY-3-8910".into(), ..Default::default() };
        crate::debug!(
            "psc",
            "«{}» de «{}»: {cuantas} posiciones, vuelta a la {bucle}, {} patrones, compas {}, samples en {base_s:#x}, ornamentos en {base_o:#x}",
            ficha.titulo,
            ficha.autor,
            psc.patrones.len(),
            psc.tempo
        );
        Ok(Self::con(vec![Rutina::Psc(Box::new(psc))], ficha))
    }

    pub fn abrir_psm(d: &[u8]) -> Result<Rastreador, Fallo> {
        let (pos, sam, orn, pat, cuantas) = mira_psm(d).filter(|_| es_psm(d)).ok_or(Fallo::Desconocido)?;
        let datos = Datos(d.to_vec());
        let w = |i: usize| datos.w(i) as usize;
        // Los samples: tamano y vuelta en un byte cada uno, y tres bytes por
        // linea. La cuenta de vueltas lleva ademas el cambio de volumen.
        let cuantos_s = ((orn - sam) / 2).min(PSM_SAMPLES);
        let mut samples: Vec<SamplePsm> = (0..cuantos_s)
            .map(|n| {
                let mut o = SamplePsm::default();
                let p = w(sam + n * 2);
                if p + 2 > d.len() {
                    return o;
                }
                let tam = 1 + (d[p] & 0x1F) as usize;
                for i in 0..tam {
                    let l = p + 2 + i * 3;
                    if l + 3 > d.len() {
                        break;
                    }
                    let crudo = ((d[l + 1] as u32 & 0x07) << 8) | d[l + 2] as u32;
                    o.lineas.push(LineaSamplePsm {
                        nivel: (d[l] & 15) as i32,
                        ruido: d[l + 1] >> 3,
                        mascara_tono: d[l] & 16 != 0,
                        mascara_ruido: d[l] & 128 != 0,
                        // El bit 2 del byte de en medio es el signo.
                        desliz: if d[l + 1] & 4 != 0 { (crudo | 0xF800) as u16 as i16 as i32 } else { crudo as i32 },
                    });
                }
                let vueltas = (d[p + 1] & 0xE0) >> 5;
                if vueltas != 0 {
                    o.vueltas = vueltas as u32;
                    let v = ((d[p] & 0xC0) >> 6) as i32;
                    o.delta_vol = if d[p] & 0x20 != 0 { -v - 1 } else { v };
                    o.bucle = (d[p + 1] & 0x1F) as usize;
                }
                if vueltas == 0 || o.bucle > o.lineas.len() {
                    o.bucle = o.lineas.len();
                }
                o
            })
            .collect();
        samples.resize(PSM_SAMPLES + 1, SamplePsm::default());
        let cuantos_o = ((pat - orn) / 2).min(PSM_ORNAMENTOS);
        let mut ornamentos: Vec<ObjetoFtc<i8>> = (0..cuantos_o)
            .map(|n| {
                let mut o = ObjetoFtc::default();
                let p = w(orn + n * 2);
                if p + 2 > d.len() {
                    return o;
                }
                let tam = d[p] as usize + 1;
                for i in 0..tam {
                    if p + 2 + i >= d.len() {
                        break;
                    }
                    o.lineas.push(d[p + 2 + i] as i8);
                }
                o.bucle = if d[p + 1] & 128 != 0 { ((d[p + 1] & 31) as usize).min(o.lineas.len()) } else { o.lineas.len() };
                o
            })
            .collect();
        ornamentos.resize(PSM_ORNAMENTOS + 1, ObjetoFtc::default());
        // Las posiciones: patron y transporte; detras del 0xFF puede venir
        // por donde se vuelve.
        let posiciones: Vec<(usize, i32)> = (0..cuantas).map(|i| (d[pos + i * 2] as usize, d[pos + i * 2 + 1] as i8 as i32)).collect();
        let fin = pos + cuantas * 2;
        let bucle = if d[fin + 1] != 0xFF { (d[fin + 1] as usize).min(cuantas - 1) } else { 0 };
        let cuantos = posiciones.iter().map(|p| p.0 + 1).max().unwrap_or(0);
        // Los patrones: un compas y tres flujos de ordenes.
        let (mut patrones, mut tempos) = (Vec::new(), Vec::new());
        for n in 0..cuantos {
            let base = pat + n * 7;
            tempos.push(if base < d.len() { d[base] as u32 } else { 6 });
            let mut dir = [0usize; 3];
            for (i, dr) in dir.iter_mut().enumerate() {
                *dr = w(base + 1 + i * 2);
            }
            // La nota es relativa: cada canal empieza en la 48.
            let mut nota = [48i32; 3];
            let (mut periodo, mut cuenta) = ([0u32; 3], [0u32; 3]);
            let mut filas: Vec<[CeldaPsm; 3]> = vec![[CeldaPsm::default(); 3]; ST_FILAS];
            let (mut fila, mut tam) = (0usize, ST_FILAS);
            while fila < ST_FILAS {
                let salto = cuenta.iter().copied().min().unwrap_or(0);
                if salto > 0 {
                    for c in cuenta.iter_mut() {
                        *c -= salto;
                    }
                    fila += salto as usize;
                    if fila >= ST_FILAS {
                        break;
                    }
                }
                // Aqui el patron acaba cuando a un canal le toca leer y se
                // encuentra un 0xFC o mas.
                let acaba = (0..3).any(|i| cuenta[i] == 0 && (dir[i] >= d.len() || d[dir[i]] >= 0xFC));
                if acaba {
                    tam = fila.max(1);
                    break;
                }
                for i in 0..3 {
                    if cuenta[i] != 0 {
                        cuenta[i] -= 1;
                        continue;
                    }
                    let z = &mut filas[fila][i];
                    z.hay = true;
                    let mut cuantas_ordenes = 0usize;
                    let orden = |z: &mut CeldaPsm, c: &mut usize, que: u8, a: i32, b: i32| {
                        if let Some(sitio) = z.ordenes.iter_mut().find(|o| o.0 == que) {
                            *sitio = (que, a, b);
                        } else if *c < 4 {
                            z.ordenes[*c] = (que, a, b);
                            *c += 1;
                        }
                    };
                    while dir[i] < d.len() {
                        let cmd = d[dir[i]];
                        dir[i] += 1;
                        match cmd {
                            0x00..=0x5F => {
                                // La nota baja lo que diga la orden, dando
                                // la vuelta cada 0x60.
                                let delta = cmd as i32;
                                nota[i] = if nota[i] >= delta { nota[i] - delta } else { (nota[i] + 0x60 - delta) & 0xFF };
                                z.nota = Some(nota[i] & 0x7F);
                                z.suena = Some(nota[i] & 0x80 == 0);
                                break;
                            }
                            0x60 => {
                                z.suena = Some(false);
                                break;
                            }
                            0x61..=0x6F => z.sample = Some((cmd - 0x61) as usize),
                            0x70..=0x8F => z.ornamento = Some((cmd - 0x70) as usize),
                            0x90 => break,
                            0x91..=0x9F => z.volumen = Some((cmd - 0x90) as i32),
                            0xA0 => orden(z, &mut cuantas_ordenes, 3, 0, 0),
                            0xA1..=0xB0 => {
                                // El tipo y la nota de la envolvente vienen
                                // apretados en la propia orden.
                                let apretado = (cmd - 0xA1) as i32;
                                orden(z, &mut cuantas_ordenes, 2, 8 + ((apretado & 3) << 1), 3 * (apretado & 12));
                            }
                            0xB1..=0xB7 => {
                                let apretado = d.get(dir[i]).copied().unwrap_or(0) as i32;
                                dir[i] += 1;
                                let tono = if apretado >= 0xF1 { 256 * (apretado & 15) } else { apretado };
                                orden(z, &mut cuantas_ordenes, 1, (cmd - 0xA9) as i32, tono);
                            }
                            0xB8..=0xF8 => periodo[i] = (cmd - 0xB7 - 1) as u32,
                            0xF9 => continue,
                            0xFA | 0xFB => orden(z, &mut cuantas_ordenes, 4, i32::from(cmd == 0xFB), 0),
                            _ => break,
                        }
                    }
                    cuenta[i] = periodo[i];
                }
                fila += 1;
            }
            filas.truncate(tam.min(ST_FILAS).max(1));
            patrones.push(filas);
        }
        let psm = Psm {
            samples,
            ornamentos,
            posiciones,
            bucle,
            patrones,
            tempos,
            tempo: 6,
            c: Default::default(),
            posicion: 0,
            fila: 0,
            cuenta: 0,
            ruido: 0,
            aviso: false,
        };
        // El titulo, si lo hay, va en el hueco entre la cabecera y la
        // primera tabla, detras de la marca «psm1».
        let mut titulo = String::new();
        if pos > 8 {
            let hueco = &d[8..pos];
            titulo = texto(if hueco.len() > 5 && &hueco[..5] == b"psm1\0" { &hueco[5..] } else { hueco });
        }
        let ficha = Ficha { formato: "PSM (Pro Sound Maker)".into(), titulo, sistema: "ZX Spectrum / AY-3-8910".into(), ..Default::default() };
        crate::debug!("psm", "«{}»: {cuantas} posiciones, vuelta a la {}, {cuantos} patrones, {cuantos_s} samples, {cuantos_o} ornamentos", ficha.titulo, psm.bucle);
        Ok(Self::con(vec![Rutina::Psm(Box::new(psm))], ficha))
    }

    pub fn abrir_gtr(d: &[u8]) -> Result<Rastreador, Fallo> {
        let (cuantas, desfase) = mira_gtr(d).ok_or(Fallo::Desconocido)?;
        let datos = Datos(d.to_vec());
        let w = |i: usize| datos.w(i) as usize;
        // Los samples: el tamano y la vuelta vienen en bytes, y cada linea
        // ocupa cuatro.
        let samples: Vec<ObjetoFtc<LineaSampleGtr>> = (0..GTR_SAMPLES)
            .map(|n| {
                let mut o = ObjetoFtc::default();
                let sitio = w(39 + n * 2);
                if sitio == 0 {
                    return o;
                }
                let p = sitio - desfase;
                let tam = (if d[p + 1] == 0 { 256 } else { d[p + 1] as usize }) / 4;
                for i in 0..tam.min(64) {
                    let l = p + 2 + (i % 64) * 4;
                    if l + 4 > d.len() {
                        break;
                    }
                    o.lineas.push(LineaSampleGtr {
                        nivel: d[l] as i32,
                        ruido: d[l + 1] & 31,
                        mascara_tono: d[l + 1] & 32 != 0,
                        mascara_ruido: d[l + 1] & 64 != 0,
                        mascara_envolvente: d[l + 1] & 128 != 0,
                        vibrato: u16::from_le_bytes([d[l + 2], d[l + 3]]) as i32,
                    });
                }
                o.bucle = (d[p] as usize / 4).min(o.lineas.len());
                o
            })
            .collect();
        // Los ornamentos: el tamano ya va en lineas.
        let ornamentos: Vec<ObjetoFtc<i8>> = (0..GTR_ORNAMENTOS)
            .map(|n| {
                let mut o = ObjetoFtc::default();
                let sitio = w(69 + n * 2);
                if sitio == 0 {
                    return o;
                }
                let p = sitio - desfase;
                let tam = d[p + 1] as usize;
                for i in 0..tam.min(256) {
                    if p + 2 + i >= d.len() {
                        break;
                    }
                    o.lineas.push(d[p + 2 + i] as i8);
                }
                o.bucle = (d[p] as usize).min(o.lineas.len());
                o
            })
            .collect();
        let posiciones: Vec<usize> = (0..cuantas).map(|i| d[295 + i] as usize / 6).collect();
        let cuantos = posiciones.iter().map(|p| p + 1).max().unwrap_or(0);
        // Los de la 1.0 se portan distinto en dos ordenes.
        let nueva = d[4] != 0x10;
        let cabeza = GTR_CABEZA - 1 + cuantas;
        let mut patrones = Vec::new();
        for n in 0..cuantos {
            let mut dir = [0usize; 3];
            let mut vale = true;
            for (i, dr) in dir.iter_mut().enumerate() {
                let o = w(101 + n * 6 + i * 2);
                if o < desfase + cabeza {
                    vale = false;
                    break;
                }
                *dr = o - desfase;
            }
            let (mut periodo, mut cuenta) = ([0u32; 3], [0u32; 3]);
            let mut filas: Vec<[CeldaGtr; 3]> = vec![[CeldaGtr::default(); 3]; ST_FILAS];
            let (mut fila, mut tam) = (0usize, ST_FILAS);
            while vale && fila < ST_FILAS {
                let salto = cuenta.iter().copied().min().unwrap_or(0);
                if salto > 0 {
                    for c in cuenta.iter_mut() {
                        *c -= salto;
                    }
                    fila += salto as usize;
                    if fila >= ST_FILAS {
                        break;
                    }
                }
                let acaba = (0..3).any(|i| cuenta[i] == 0 && (dir[i] >= d.len() || (i == 0 && d[dir[i]] == 0xFF)));
                if acaba {
                    tam = fila.max(4);
                    break;
                }
                for i in 0..3 {
                    if cuenta[i] != 0 {
                        cuenta[i] -= 1;
                        continue;
                    }
                    let z = &mut filas[fila][i];
                    z.hay = true;
                    // Aqui el salto se pone a cero en cada celda.
                    periodo[i] = 0;
                    while dir[i] < d.len() {
                        let cmd = d[dir[i]];
                        dir[i] += 1;
                        match cmd {
                            0x00..=0x5F => {
                                z.nota = Some(cmd as i32);
                                z.suena = Some(true);
                                break;
                            }
                            0x60..=0x6F => z.sample = Some((cmd - 0x60) as usize),
                            0x70..=0x7F => {
                                z.ornamento = Some((cmd - 0x70) as usize);
                                if nueva {
                                    z.env_no = true;
                                }
                            }
                            0x80..=0xBF => periodo[i] = (cmd - 0x80) as u32,
                            0xC0..=0xCF => {
                                z.env = Some((cmd - 0xC0, d.get(dir[i]).copied().unwrap_or(0)));
                                dir[i] += 1;
                            }
                            0xD0..=0xDF => break,
                            0xE0 => {
                                z.suena = Some(false);
                                if nueva {
                                    break;
                                }
                            }
                            0xE1..=0xEF => z.volumen = Some(15 - (cmd - 0xE0) as i32),
                            _ => {}
                        }
                    }
                    cuenta[i] = periodo[i];
                }
                fila += 1;
            }
            filas.truncate(tam.min(ST_FILAS).max(1));
            patrones.push(filas);
        }
        let gtr = Gtr {
            samples,
            ornamentos,
            posiciones,
            bucle: (d[294] as usize).min(cuantas.saturating_sub(1)),
            patrones,
            tempo: d[0] as u32,
            c: Default::default(),
            posicion: 0,
            fila: 0,
            cuenta: 0,
            aviso: false,
        };
        let ficha = Ficha {
            formato: format!("GTR (Global Tracker 1.{})", d[4] & 15),
            titulo: texto(&d[7..39]),
            sistema: "ZX Spectrum / AY-3-8910".into(),
            ..Default::default()
        };
        crate::debug!("gtr", "«{}»: {cuantas} posiciones, vuelta a la {}, {cuantos} patrones, compas {}, desfase {desfase:#x}", ficha.titulo, gtr.bucle, gtr.tempo);
        Ok(Self::con(vec![Rutina::Gtr(Box::new(gtr))], ficha))
    }

    pub fn abrir_ftc(d: &[u8]) -> Result<Rastreador, Fallo> {
        let (cuantas, tabla, cuantos, desfase) = mira_ftc(d).filter(|_| es_ftc(d)).ok_or(Fallo::Desconocido)?;
        let datos = Datos(d.to_vec());
        let w = |i: usize| datos.w(i) as usize;
        // Los samples: tamano, vuelta y tope, y cinco bytes por linea. Se
        // leen hasta el tope, como hace ZXTune.
        let samples: Vec<ObjetoFtc<LineaSampleFtc>> = (0..FTC_SAMPLES)
            .map(|n| {
                let p = w(82 + n * 2) - desfase;
                let tope = (d[p + 2] as usize + 1).min(FTC_LARGO).min(d[p] as usize + 1);
                let mut o = ObjetoFtc::default();
                for i in 0..tope {
                    let l = p + 3 + i * 5;
                    if l + 5 > d.len() {
                        break;
                    }
                    o.lineas.push(LineaSampleFtc {
                        nivel: (d[l + 3] & 15) as i32,
                        desliz_vol: if d[l + 3] & 32 != 0 { if d[l + 3] & 16 != 0 { -1 } else { 1 } } else { 0 },
                        ruido: (d[l] & 31) as i32,
                        acumula_ruido: d[l] & 128 != 0,
                        mascara_ruido: d[l] & 64 != 0,
                        tono: (d[l + 2] & 15) as i32 * 256 + d[l + 1] as i32,
                        acumula_tono: d[l + 2] & 128 != 0,
                        mascara_tono: d[l + 2] & 64 != 0,
                        suma_env: d[l + 4] as i8 as i32,
                        acumula_env: d[l + 3] & 128 != 0,
                        con_envolvente: d[l + 3] & 64 != 0,
                    });
                }
                o.bucle = (d[p + 1] as usize).min(o.lineas.len());
                o
            })
            .collect();
        let ornamentos: Vec<ObjetoFtc<LineaOrnFtc>> = (0..FTC_ORNAMENTOS)
            .map(|n| {
                let p = w(146 + n * 2) - desfase;
                let tope = (d[p + 2] as usize + 1).min(FTC_LARGO).min(d[p] as usize + 1);
                let mut o = ObjetoFtc::default();
                for i in 0..tope {
                    let l = p + 3 + i * 2;
                    if l + 2 > d.len() {
                        break;
                    }
                    o.lineas.push(LineaOrnFtc {
                        suma_nota: d[l + 1] as i8 as i32,
                        mantiene_nota: d[l] & 64 != 0,
                        suma_ruido: (d[l] & 31) as i32,
                        mantiene_ruido: d[l] & 128 != 0,
                    });
                }
                o.bucle = (d[p + 1] as usize).min(o.lineas.len());
                o
            })
            .collect();
        let posiciones: Vec<(usize, i32)> = (0..cuantas).map(|i| (d[212 + i * 2] as usize, d[213 + i * 2] as i8 as i32)).collect();
        // La version menor sale de las dos ultimas letras del editor, y con
        // ella se elige la tabla de notas.
        let menor = if d[67].is_ascii_digit() && d[68].is_ascii_digit() { (d[67] - b'0') as u32 * 10 + (d[68] - b'0') as u32 } else { 0 };
        let tabla_notas = if menor < 7 {
            0
        } else {
            match d[50] {
                0x01 => 1,
                0x02 => 2,
                _ => 0,
            }
        };
        // Los patrones: tres flujos de ordenes, uno por canal.
        let mut patrones = Vec::new();
        for n in 0..cuantos {
            let mut dir = [0usize; 3];
            for (i, dr) in dir.iter_mut().enumerate() {
                *dr = w(tabla + n * 6 + i * 2).saturating_sub(desfase);
            }
            let (mut periodo, mut cuenta) = ([0u32; 3], [0u32; 3]);
            let mut filas: Vec<[CeldaFtc; 3]> = vec![[CeldaFtc::default(); 3]; ST_FILAS];
            let (mut fila, mut tam) = (0usize, ST_FILAS);
            while fila < ST_FILAS {
                let salto = cuenta.iter().copied().min().unwrap_or(0);
                if salto > 0 {
                    for c in cuenta.iter_mut() {
                        *c -= salto;
                    }
                    fila += salto as usize;
                    if fila >= ST_FILAS {
                        break;
                    }
                }
                let acaba = (0..3).any(|i| cuenta[i] == 0 && (dir[i] >= d.len() || (i == 0 && d[dir[i]] == 0xFF)));
                if acaba {
                    tam = fila.max(1);
                    break;
                }
                for i in 0..3 {
                    if cuenta[i] != 0 {
                        cuenta[i] -= 1;
                        continue;
                    }
                    let z = &mut filas[fila][i];
                    z.hay = true;
                    let mut cuantas_ordenes = 0usize;
                    let orden = |z: &mut CeldaFtc, c: &mut usize, que: u8, a: i32, b: i32| {
                        if let Some(sitio) = z.ordenes.iter_mut().find(|o| o.0 == que) {
                            *sitio = (que, a, b);
                        } else if *c < 4 {
                            z.ordenes[*c] = (que, a, b);
                            *c += 1;
                        }
                    };
                    let lee = |dir: &mut usize| {
                        let v = d.get(*dir).copied().unwrap_or(0);
                        *dir += 1;
                        v
                    };
                    while dir[i] < d.len() {
                        let cmd = lee(&mut dir[i]);
                        match cmd {
                            0x00..=0x1F => z.sample = Some(cmd as usize),
                            0x20..=0x2F => z.volumen = Some(cmd - 0x20),
                            0x30 => {
                                z.suena = Some(false);
                                periodo[i] = 0;
                                break;
                            }
                            0x31..=0x3E => {
                                let tono = lee(&mut dir[i]) as i32 | (lee(&mut dir[i]) as i32) << 8;
                                orden(z, &mut cuantas_ordenes, 1, (cmd - 0x30) as i32, tono);
                            }
                            0x3F => orden(z, &mut cuantas_ordenes, 2, 0, 0),
                            0x40..=0x5F => {
                                periodo[i] = (cmd - 0x40) as u32;
                                break;
                            }
                            0x60..=0xCB => {
                                z.nota = Some((cmd - 0x60) as i32);
                                z.suena = Some(true);
                                periodo[i] = 0;
                                break;
                            }
                            0xCC..=0xEC => z.ornamento = Some((cmd - 0xCC) as usize),
                            0xED => {
                                let paso = lee(&mut dir[i]) as i32 | (lee(&mut dir[i]) as i32) << 8;
                                orden(z, &mut cuantas_ordenes, 5, 0, paso as i16 as i32);
                            }
                            0xEE => {
                                let paso = lee(&mut dir[i]) as i32;
                                orden(z, &mut cuantas_ordenes, 6, paso, 0);
                            }
                            0xEF => {
                                let p = lee(&mut dir[i]);
                                if menor >= 8 && p == 0xFE {
                                    orden(z, &mut cuantas_ordenes, 4, 0, 0);
                                } else {
                                    orden(z, &mut cuantas_ordenes, 3, p as i32, 0);
                                }
                            }
                            _ => {
                                let t = lee(&mut dir[i]) as u32;
                                if t < 3 {
                                    return Err(Fallo::Roto("un compas imposible".into()));
                                }
                                z.tempo = Some(t);
                            }
                        }
                    }
                    cuenta[i] = periodo[i];
                }
                fila += 1;
            }
            filas.truncate(tam.min(ST_FILAS).max(1));
            patrones.push(filas);
        }
        let mut ftc = Ftc {
            samples,
            ornamentos,
            posiciones,
            bucle: d[70] as usize,
            patrones,
            tabla: tabla_notas,
            tempo: d[69] as u32,
            tempo_inicial: d[69] as u32,
            c: Default::default(),
            posicion: 0,
            fila: 0,
            cuenta: 0,
            transporte: 0,
            env_tipo: 0,
            env_sucia: true,
            ruido: 0,
            aviso: false,
        };
        ftc.bucle = ftc.bucle.min(ftc.posiciones.len().saturating_sub(1));
        let titulo = if &d[..8] == FTC_FIRMA { texto(&d[8..50]) } else { String::new() };
        let ficha = Ficha { formato: "FTC (Fast Tracker)".into(), titulo, sistema: "ZX Spectrum / AY-3-8910".into(), ..Default::default() };
        crate::debug!(
            "ftc",
            "«{}», hecho con «{}»: {} posiciones, vuelta a la {}, {cuantos} patrones, compas {}, tabla {tabla_notas}, version menor {menor}, desfase {desfase}",
            ficha.titulo,
            texto(&d[51..69]),
            ftc.posiciones.len(),
            ftc.bucle,
            ftc.tempo
        );
        Ok(Self::con(vec![Rutina::Ftc(Box::new(ftc))], ficha))
    }

    pub fn abrir_stp(d: &[u8]) -> Result<Rastreador, Fallo> {
        let (pos, pat, orn, sam, desfase) = mira_stp(d).ok_or(Fallo::Desconocido)?;
        let datos = Datos(d.to_vec());
        let w = |i: usize| datos.w(i) as usize;
        // Los samples: dos bytes de vuelta y tamano, y cuatro por linea.
        let samples: Vec<SampleStp> = (0..STP_SAMPLES)
            .map(|n| {
                let p = w(sam + n * 2) - desfase;
                let tam = (d[p + 1] as i8).max(0) as usize;
                let bucle = if (d[p] as i8) < 0 { tam } else { d[p] as usize };
                let mut sa = SampleStp { lineas: Vec::new(), bucle: bucle.min(tam) };
                for i in 0..tam {
                    // Las lineas dan la vuelta cada 64, como en ZXTune.
                    let l = p + 2 + (i % 64) * 4;
                    if l + 4 > d.len() {
                        break;
                    }
                    sa.lineas.push(LineaSampleStp {
                        nivel: d[l] & 15,
                        ruido: (d[l + 1] & 62) >> 1,
                        mascara_tono: d[l] & 16 != 0,
                        mascara_ruido: d[l] & 128 != 0,
                        mascara_envolvente: d[l + 1] & 1 != 0,
                        vibrato: i16::from_le_bytes([d[l + 2], d[l + 3]]) as i32,
                    });
                }
                sa.bucle = sa.bucle.min(sa.lineas.len());
                sa
            })
            .collect();
        let ornamentos: Vec<OrnamentoStp> = (0..STP_ORNAMENTOS)
            .map(|n| {
                let p = w(orn + n * 2) - desfase;
                let tam = (d[p + 1] as i8).max(0) as usize;
                let bucle = if (d[p] as i8) < 0 { tam } else { d[p] as usize };
                let mut o = OrnamentoStp { lineas: Vec::new(), bucle: 0 };
                for i in 0..tam {
                    let l = p + 2 + (i % 256);
                    if l >= d.len() {
                        break;
                    }
                    o.lineas.push(d[l] as i8);
                }
                o.bucle = bucle.min(o.lineas.len());
                o
            })
            .collect();
        // Las posiciones: a que patron van y cuanto transportan.
        let cuantas = d[pos] as usize;
        let posiciones: Vec<(usize, i32)> = (0..cuantas).map(|i| (d[pos + 2 + i * 2] as usize / 6, d[pos + 3 + i * 2] as i8 as i32)).collect();
        let cuantos = posiciones.iter().map(|p| p.0 + 1).max().unwrap_or(0);
        // Los patrones: tres flujos de ordenes, uno por canal.
        let mut patrones = Vec::new();
        for n in 0..cuantos {
            let mut dir = [0usize; 3];
            for (i, dr) in dir.iter_mut().enumerate() {
                let o = w(pat + n * 6 + i * 2);
                *dr = o.saturating_sub(desfase);
            }
            let (mut periodo, mut cuenta) = ([0u32; 3], [0u32; 3]);
            let mut filas: Vec<[CeldaStp; 3]> = vec![[CeldaStp::default(); 3]; ST_FILAS];
            let (mut fila, mut tam) = (0usize, ST_FILAS);
            while fila < ST_FILAS {
                let salto = cuenta.iter().copied().min().unwrap_or(0);
                if salto > 0 {
                    for c in cuenta.iter_mut() {
                        *c -= salto;
                    }
                    fila += salto as usize;
                    if fila >= ST_FILAS {
                        break;
                    }
                }
                // Aqui el patron acaba con un cero en el primer canal.
                let acaba = (0..3).any(|i| cuenta[i] == 0 && (dir[i] >= d.len() || (i == 0 && d[dir[i]] == 0)));
                if acaba {
                    tam = fila.max(5);
                    break;
                }
                for i in 0..3 {
                    if cuenta[i] != 0 {
                        cuenta[i] -= 1;
                        continue;
                    }
                    let z = &mut filas[fila][i];
                    z.hay = true;
                    let mut cuantas_ordenes = 0usize;
                    let orden = |z: &mut CeldaStp, c: &mut usize, que: u8, a: i32, b: i32| {
                        // Cada clase de orden solo cuenta una vez.
                        if let Some(sitio) = z.ordenes.iter_mut().find(|o| o.0 == que) {
                            *sitio = (que, a, b);
                        } else if *c < 3 {
                            z.ordenes[*c] = (que, a, b);
                            *c += 1;
                        }
                    };
                    while dir[i] < d.len() {
                        let cmd = d[dir[i]];
                        dir[i] += 1;
                        match cmd {
                            0x00 => continue,
                            0x01..=0x60 => {
                                z.nota = Some(cmd as i32 - 1);
                                z.suena = Some(true);
                                break;
                            }
                            0x61..=0x6F => z.sample = Some((cmd - 0x61) as usize),
                            0x70..=0x7F => orden(z, &mut cuantas_ordenes, 2, (cmd - 0x70) as i32, 0),
                            0x80..=0xBF => periodo[i] = (cmd - 0x80) as u32,
                            0xC0 => orden(z, &mut cuantas_ordenes, 1, 0, 0),
                            0xC1..=0xCF => {
                                let tono = d.get(dir[i]).copied().unwrap_or(0) as i32;
                                dir[i] += 1;
                                orden(z, &mut cuantas_ordenes, 1, (cmd - 0xC0) as i32, tono);
                            }
                            0xD0..=0xDF => {
                                z.suena = Some(false);
                                break;
                            }
                            0xE0..=0xEF => break,
                            0xF0 => {
                                let paso = d.get(dir[i]).copied().unwrap_or(0) as i8 as i32;
                                dir[i] += 1;
                                orden(z, &mut cuantas_ordenes, 3, 0, paso);
                            }
                            _ => z.volumen = Some(cmd - 0xF1),
                        }
                    }
                    cuenta[i] = periodo[i];
                }
                fila += 1;
            }
            filas.truncate(tam.min(ST_FILAS).max(1));
            patrones.push(filas);
        }
        let stp = Stp {
            samples,
            ornamentos,
            posiciones,
            bucle: d[pos + 1] as usize,
            patrones,
            tempo: d[0] as u32,
            c: Default::default(),
            posicion: 0,
            fila: 0,
            cuenta: 0,
            ruido: 0,
            aviso: false,
        };
        let titulo = if d.len() > 63 && &d[10..38] == ST3_FIRMA { texto(&d[38..63]) } else { String::new() };
        let ficha = Ficha { formato: "STP (Sound Tracker Pro)".into(), titulo, sistema: "ZX Spectrum / AY-3-8910".into(), ..Default::default() };
        crate::debug!("stp", "«{}»: {} posiciones, vuelta a la {}, {cuantos} patrones, compas {}, desfase {desfase}", ficha.titulo, stp.posiciones.len(), stp.bucle, stp.tempo);
        Ok(Self::con(vec![Rutina::Stp(Box::new(stp))], ficha))
    }

    pub fn abrir_st3(d: &[u8]) -> Result<Rastreador, Fallo> {
        let (pos, sam, orn, pat) = mira_st3(d).ok_or(Fallo::Desconocido)?;
        let datos = Datos(d.to_vec());
        let w = |i: usize| datos.w(i) as usize;
        // Los samples: dos bytes de vuelta y 32 lineas de cuatro bytes.
        let ns = d[sam] as usize;
        let mut samples: Vec<SampleSt> = (0..ns)
            .map(|n| {
                let p = w(sam + 1 + n * 2);
                let mut sa = SampleSt::default();
                for i in 0..ST_LINEAS {
                    let l = p + 2 + i * 4;
                    let marca = d[l + 2];
                    sa.lineas.push(LineaSampleSt {
                        nivel: marca & 15,
                        ruido: d[l + 3],
                        mascara_ruido: marca & 128 != 0,
                        mascara_envolvente: marca & 16 != 0,
                        efecto: i16::from_le_bytes([d[l], d[l + 1]]) as i32,
                    });
                }
                sa.bucle = (d[p] as u32).min(ST_LINEAS as u32);
                sa.tope = (d[p] as u32 + d[p + 1] as u32).min(ST_LINEAS as u32);
                sa
            })
            .collect();
        samples.resize(ST_SAMPLES, SampleSt::default());
        samples.push(SampleSt::default());
        let no = d[orn] as usize;
        let mut ornamentos: Vec<OrnamentoSt> = (0..no)
            .map(|n| {
                let p = w(orn + 1 + n * 2);
                OrnamentoSt { lineas: d[p..p + ST_LINEAS].iter().map(|v| *v as i8).collect() }
            })
            .collect();
        ornamentos.resize(ST_ORNAMENTOS, OrnamentoSt::default());
        ornamentos.push(OrnamentoSt::default());
        // Las posiciones: cuanto transporta y que patron.
        let cuantas = d[pos] as usize;
        let posiciones: Vec<(usize, i32)> = (0..cuantas).map(|i| (d[pos + 2 + i * 2] as usize / 6, d[pos + 1 + i * 2] as i8 as i32)).collect();
        let cuantos = posiciones.iter().map(|p| p.0 + 1).max().unwrap_or(0);
        // Los patrones: tres flujos de ordenes, uno por canal.
        let mut patrones = Vec::new();
        for n in 0..cuantos {
            let mut dir = [0usize; 3];
            for (i, dr) in dir.iter_mut().enumerate() {
                *dr = w(pat + n * 6 + i * 2);
            }
            let (mut periodo, mut cuenta) = ([0u32; 3], [0u32; 3]);
            let mut filas: Vec<[CeldaSt; 3]> = vec![[CeldaSt::default(); 3]; ST_FILAS];
            let mut fila = 0usize;
            let mut tam = ST_FILAS;
            while fila < ST_FILAS {
                // Saltar las filas que todos los canales tienen en espera.
                let salto = cuenta.iter().copied().min().unwrap_or(0);
                if salto > 0 {
                    for c in cuenta.iter_mut() {
                        *c -= salto;
                    }
                    fila += salto as usize;
                    if fila >= ST_FILAS {
                        break;
                    }
                }
                // El patron acaba cuando a un canal se le acaban los datos
                // o el primero trae un 0xFF.
                let acaba = (0..3).any(|i| cuenta[i] == 0 && (dir[i] >= d.len() || (i == 0 && d[dir[i]] == 0xFF)));
                if acaba {
                    tam = fila.max(5);
                    break;
                }
                for i in 0..3 {
                    if cuenta[i] != 0 {
                        cuenta[i] -= 1;
                        continue;
                    }
                    let z = &mut filas[fila][i];
                    z.hay = true;
                    while dir[i] < d.len() {
                        let cmd = d[dir[i]];
                        dir[i] += 1;
                        match cmd {
                            0x00..=0x5F => {
                                z.nota = Some(cmd as i32);
                                z.suena = Some(true);
                                break;
                            }
                            0x60..=0x6F => z.sample = Some((cmd - 0x60) as usize),
                            0x70..=0x7F => {
                                z.env_no = true;
                                z.ornamento = Some((cmd - 0x70) as usize);
                            }
                            0x80 => {
                                z.suena = Some(false);
                                break;
                            }
                            0x81 => break,
                            0x82 => {
                                z.ornamento = Some(0);
                                z.env_no = true;
                            }
                            0x83..=0x8E => {
                                z.ornamento = Some(0);
                                z.env = Some((cmd - 0x80, d.get(dir[i]).copied().unwrap_or(0)));
                                dir[i] += 1;
                            }
                            _ => periodo[i] = cmd.wrapping_sub(0xA1) as u32,
                        }
                    }
                    cuenta[i] = periodo[i];
                }
                fila += 1;
            }
            filas.truncate(tam.min(ST_FILAS).max(1));
            patrones.push(filas);
        }
        let st = St {
            samples,
            ornamentos,
            posiciones,
            bucle: 0,
            patrones,
            tempo: d[0] as u32,
            c: Default::default(),
            posicion: 0,
            fila: 0,
            cuenta: 0,
            env_tipo: 0,
            env_tono: 0,
            ruido: 0,
            aviso: false,
        };
        let titulo = if d.len() > 9 + 55 && &d[9..37] == ST3_FIRMA { texto(&d[37..64]) } else { String::new() };
        let ficha = Ficha { formato: "ST3 (Sound Tracker 3.x)".into(), titulo, sistema: "ZX Spectrum / AY-3-8910".into(), ..Default::default() };
        crate::debug!("st3", "«{}»: {} posiciones, {cuantos} patrones, {ns} samples, {no} ornamentos, compas {}", ficha.titulo, st.posiciones.len(), st.tempo);
        Ok(Self::con(vec![Rutina::St(Box::new(st))], ficha))
    }

    pub fn abrir_st1(d: &[u8]) -> Result<Rastreador, Fallo> {
        if !es_st1(d) {
            return Err(Fallo::Desconocido);
        }
        // Los samples: 32 niveles, 32 ruidos, 32 sumas de tono y la vuelta.
        let mut samples = vec![SampleSt::default()];
        for n in 0..15 {
            let s = n * 130;
            let mut sa = SampleSt::default();
            for i in 0..ST_LINEAS {
                let ruido = d[s + 32 + i];
                let efecto = u16::from_le_bytes([d[s + 64 + i * 2], d[s + 65 + i * 2]]) as i32;
                sa.lineas.push(LineaSampleSt {
                    nivel: d[s + i] & 15,
                    ruido: ruido & 31,
                    mascara_ruido: ruido & 128 != 0,
                    mascara_envolvente: ruido & 64 != 0,
                    // El bit 12 dice si la suma va hacia arriba.
                    efecto: if efecto & 0x1000 != 0 { efecto & 0xFFF } else { -(efecto & 0xFFF) },
                });
            }
            sa.bucle = (d[s + 128] as u32).min(ST_LINEAS as u32);
            sa.tope = (d[s + 128] as u32 + d[s + 129] as u32).min(ST_LINEAS as u32);
            samples.push(sa);
        }
        samples.push(SampleSt::default());
        // Los ornamentos: 32 sumas de nota cada uno.
        let mut ornamentos: Vec<OrnamentoSt> = (0..ST_ORNAMENTOS).map(|n| OrnamentoSt { lineas: d[2463 + n * 32..2495 + n * 32].iter().map(|v| *v as i8).collect() }).collect();
        ornamentos.push(OrnamentoSt::default());
        // Las posiciones: que patron y cuanto transporta.
        let cuantas = d[2462] as usize + 1;
        let posiciones: Vec<(usize, i32)> = (0..cuantas).map(|i| (d[1950 + i * 2] as usize - 1, d[1951 + i * 2] as i8 as i32)).collect();
        let tam = d[3008] as usize;
        let cabe = 1 + (d.len() - (3009 + 576)) / 576;
        let cuantos = posiciones.iter().map(|p| p.0 + 1).max().unwrap_or(0);
        let mut patrones = Vec::new();
        let mut hay_patron = false;
        for n in 0..cuantos {
            let mut filas = vec![[CeldaSt::default(); 3]; tam];
            if n < cabe {
                let base = 3009 + n * 576;
                // El estado de cada canal: el ultimo sample y la ultima
                // envolvente, que no se repiten en el fichero.
                let mut ultimo = [(0usize, 0u8, 0u8); 3];
                for f in 0..ST_FILAS {
                    for i in 0..3 {
                        let p = base + f * 9 + i * 3;
                        let (nota, es, eo) = (d[p], d[p + 1], d[p + 2]);
                        if nota & 128 == 0 && nota & 0x78 == 0 && es == 0 {
                            continue;
                        }
                        if f >= tam {
                            return Err(Fallo::Roto("una fila se sale del patron".into()));
                        }
                        let z = &mut filas[f][i];
                        z.hay = true;
                        if nota & 128 != 0 {
                            z.suena = Some(false);
                            continue;
                        }
                        if nota & 0x78 == 0 {
                            continue;
                        }
                        hay_patron = true;
                        z.suena = Some(true);
                        z.nota = Some(nota_st(nota));
                        let sample = (es >> 4) as usize;
                        if sample != 0 && sample != ultimo[i].0 {
                            z.sample = Some(sample);
                        }
                        ultimo[i].0 = sample;
                        match es & 15 {
                            15 => {
                                z.ornamento = Some((eo & 15) as usize);
                                z.env_no = true;
                                ultimo[i].1 = 0;
                            }
                            e @ (8 | 10 | 12 | 13 | 14) => {
                                if e != ultimo[i].1 || eo != ultimo[i].2 {
                                    ultimo[i].1 = e;
                                    ultimo[i].2 = eo;
                                    z.ornamento = Some(0);
                                    z.env = Some((e, eo));
                                }
                            }
                            1 => {
                                z.env_no = true;
                                z.ornamento = Some(0);
                                ultimo[i].1 = 0;
                            }
                            _ => {}
                        }
                    }
                }
            }
            patrones.push(filas);
        }
        if !hay_patron {
            return Err(Fallo::Desconocido);
        }
        let st = St {
            samples,
            ornamentos,
            posiciones,
            bucle: 0,
            patrones,
            tempo: d[3007] as u32,
            c: Default::default(),
            posicion: 0,
            fila: 0,
            cuenta: 0,
            env_tipo: 0,
            env_tono: 0,
            ruido: 0,
            aviso: false,
        };
        let ficha = Ficha { formato: "ST1 (Sound Tracker 1.x)".into(), sistema: "ZX Spectrum / AY-3-8910".into(), ..Default::default() };
        crate::debug!("st1", "{} posiciones, {cuantos} patrones de {tam} filas, compas {}", st.posiciones.len(), st.tempo);
        Ok(Self::con(vec![Rutina::St(Box::new(st))], ficha))
    }

    pub fn abrir_asc(d: &[u8], v0: bool) -> Result<Rastreador, Fallo> {
        let fin = mira_asc(d, v0).ok_or(Fallo::Desconocido)?;
        let cabeza = if v0 { 8 } else { 9 };
        let datos = Datos(d.to_vec());
        let w = |i: usize| datos.w(i) as usize;
        let (pat, sam, orn) = (w(cabeza - 7), w(cabeza - 5), w(cabeza - 3));
        let asc = Asc {
            patrones: pat,
            posiciones: d[cabeza..fin].to_vec(),
            bucle: if v0 { 0 } else { d[1] as usize },
            samples: (0..ASC_SAMPLES).map(|i| sample_asc(&datos, sam + w(sam + i * 2))).collect(),
            ornamentos: (0..ASC_ORNAMENTOS).map(|i| ornamento_asc(&datos, orn + w(orn + i * 2))).collect(),
            d: datos,
            c: Default::default(),
            posicion: 0,
            fila: 0,
            cuenta: 0,
            tempo: d[0] as u32,
            env_tono: 0,
            forma: None,
            ruido: 0,
            vacio: false,
        };
        // El titulo y el autor, si lleva la firma: veinte letras cada uno,
        // con cuatro en medio que suelen decir « BY ».
        let (mut titulo, mut autor) = (String::new(), String::new());
        if &d[fin..fin + 19] == ASC_FIRMA {
            let id = &d[fin + 19..fin + 63];
            if texto(&id[20..24]).eq_ignore_ascii_case("BY") {
                titulo = texto(&id[..20]);
                autor = texto(&id[24..44]);
            } else {
                titulo = texto(&id[..44]);
            }
        }
        let ficha = Ficha {
            formato: if v0 { "AS0 (ASC Sound Master 0.x)".into() } else { "ASC (ASC Sound Master 1.x)".into() },
            titulo,
            autor,
            sistema: "ZX Spectrum / AY-3-8910".into(),
            ..Default::default()
        };
        crate::debug!(
            "asc",
            "«{}» de «{}»: {} posiciones, vuelta a la {}, compas {}, patrones en {pat:#x}, samples en {sam:#x}, ornamentos en {orn:#x}",
            ficha.titulo,
            ficha.autor,
            fin - cabeza,
            if v0 { 0 } else { d[1] as usize },
            d[0]
        );
        Ok(Self::con(vec![Rutina::Asc(Box::new(asc))], ficha))
    }

    pub fn abrir_pt1(d: &[u8]) -> Result<Rastreador, Fallo> {
        if !es_pt1(d) {
            return Err(Fallo::Desconocido);
        }
        let posiciones = d[PT1_CABEZA..].iter().position(|b| *b == 0xFF).unwrap_or(0) as u8;
        let pt1 = Pt1 {
            d: Datos(d.to_vec()),
            c: Default::default(),
            retardo: 0,
            cuenta: 1,
            posicion: 0,
            posiciones,
            bucle: d[2],
            ruido: 0,
            env_tono: 0,
            forma: None,
        };
        let ficha = Ficha {
            formato: "PT1 (Pro Tracker 1)".into(),
            titulo: texto(&d[0x45..PT1_CABEZA]),
            sistema: "ZX Spectrum / AY-3-8910".into(),
            ..Default::default()
        };
        crate::debug!("pt1", "«{}»: {posiciones} posiciones, vuelta a la {}, compas {}", ficha.titulo, d[2], d[0]);
        Ok(Self::con(vec![Rutina::Pt1(Box::new(pt1))], ficha))
    }

    pub fn abrir_pt2(d: &[u8]) -> Result<Rastreador, Fallo> {
        if !es_pt2(d) {
            return Err(Fallo::Desconocido);
        }
        let posiciones = d[PT2_CABEZA..].iter().position(|b| *b == 0xFF).unwrap_or(0) as u8;
        let pt2 = Pt2 {
            d: Datos(d.to_vec()),
            c: Default::default(),
            retardo: 0,
            cuenta: 1,
            posicion: 0,
            posiciones,
            bucle: d[2],
            ruido: 0,
            env_tono: 0,
            forma: None,
        };
        let ficha = Ficha {
            formato: "PT2 (Pro Tracker 2)".into(),
            titulo: texto(&d[0x65..0x83]),
            sistema: "ZX Spectrum / AY-3-8910".into(),
            ..Default::default()
        };
        crate::debug!("pt2", "«{}»: {posiciones} posiciones, vuelta a la {}, compas {}", ficha.titulo, d[2], d[0]);
        Ok(Self::con(vec![Rutina::Pt2(Box::new(pt2))], ficha))
    }

    pub fn abrir_pt3(d: &[u8]) -> Result<Rastreador, Fallo> {
        if !es_pt3(d) {
            return Err(Fallo::Desconocido);
        }
        if d[0x65] == 0 || d[0x64] == 0 {
            return Err(Fallo::Roto("no tiene posiciones o no tiene tempo".into()));
        }
        // La version es la cifra de «3.x»; lo de Vortex Tracker cuenta
        // como 3.6.
        let version = match d[0x0D] {
            c @ b'0'..=b'9' if d.starts_with(b"ProTracker 3.") => c - b'0',
            _ => 6,
        };
        let pt3 = Pt3 {
            d: Datos(d.to_vec()),
            version,
            tabla: d[0x63],
            c: Default::default(),
            retardo: 0,
            cuenta: 1,
            posicion: 0,
            ruido_base: 0,
            ruido_mas: 0,
            env_base: 0,
            env_desliz: 0,
            env_paso: 0,
            env_retardo: 0,
            env_cuenta: 0,
            forma: None,
            espejo: None,
        };
        // Un modulo TurboSound (dos chips) de la 3.7: el byte de modo dice
        // de donde se cuentan los patrones del segundo chip. Vale si cae
        // entre el numero del ultimo patron y su doble, como comprueba ZXTune.
        let patrones = d[0xC9..].iter().take_while(|b| **b != 0xFF).map(|b| *b as usize / 3).max().unwrap_or(0);
        let modo = d[0x62] as usize;
        let segundo = (modo != 0x20 && modo > patrones && modo < patrones * 2).then(|| {
            let mut otro = pt3.clone();
            otro.espejo = Some(modo as u8);
            otro
        });
        let ficha = Ficha {
            formato: if segundo.is_some() {
                format!("PT3 (Pro Tracker 3.{version}, TurboSound)")
            } else if d.starts_with(b"Vortex") { "PT3 (Vortex Tracker II)".into() } else { format!("PT3 (Pro Tracker 3.{version})") },
            titulo: texto(&d[0x1E..0x3E]),
            autor: texto(&d[0x42..0x62]),
            sistema: "ZX Spectrum / AY-3-8910".into(),
            ..Default::default()
        };
        let mut rutinas = vec![Rutina::Pt3(Box::new(pt3))];
        rutinas.extend(segundo.map(|o| Rutina::Pt3(Box::new(o))));
        Ok(Self::con(rutinas, ficha))
    }

    /// Un `.ts`: cada mitad se abre como lo que sea (PT3 o STC) y suenan
    /// las dos a la vez, cada una en su chip.
    pub fn abrir_ts(d: &[u8]) -> Result<Rastreador, Fallo> {
        let (uno, dos) = partes_ts(d).ok_or(Fallo::Desconocido)?;
        let abrir = |m: &[u8]| {
            if es_pt3(m) {
                Self::abrir_pt3(m)
            } else if es_stc(m) {
                Self::abrir_stc(m)
            } else {
                Err(Fallo::SinHacer("un TurboSound con modulos que no son PT3 ni STC".into()))
            }
        };
        let (a, b) = (abrir(uno)?, abrir(dos)?);
        let mut ficha = a.ficha.clone();
        ficha.formato = format!("TurboSound: {} + {}", a.ficha.formato, b.ficha.formato);
        let mut rutinas = a.rutinas;
        rutinas.truncate(1);
        rutinas.extend(b.rutinas.into_iter().take(1));
        Ok(Self::con(rutinas, ficha))
    }

    pub fn abrir_stc(d: &[u8]) -> Result<Rastreador, Fallo> {
        if !es_stc(d) {
            return Err(Fallo::Desconocido);
        }
        let stc = Stc { d: Datos(d.to_vec()), c: Default::default(), cuenta: 1, posicion: 0, transposicion: 0, ruido: 0, env: 0, forma: None };
        // El nombre: 18 letras tras la cabecera. Muchos llevan ahi la firma
        // del compilador en vez de un titulo.
        let nombre = texto(&d[7..25]);
        let ficha = Ficha {
            formato: "STC (Sound Tracker)".into(),
            titulo: if nombre.starts_with("SONG BY ST COMPIL") { String::new() } else { nombre },
            sistema: "ZX Spectrum / AY-3-8910".into(),
            ..Default::default()
        };
        Ok(Self::con(vec![Rutina::Stc(Box::new(stc))], ficha))
    }

    fn con(mut rutinas: Vec<Rutina>, mut ficha: Ficha) -> Rastreador {
        for r in rutinas.iter_mut() {
            r.empezar();
        }
        // Lo que dura: se toca en seco hasta que da la vuelta (manda el
        // primer chip).
        let mut prueba = rutinas[0].clone();
        let mut cuadros = 0u64;
        while cuadros < TOPE_CUADROS {
            cuadros += 1;
            if prueba.cuadro().vuelta {
                ficha.muestras = Some((cuadros - 1).max(1) * HZ as u64 / CUADROS_HZ as u64);
                ficha.en_bucle = true;
                break;
            }
        }
        let pasos_hz = RELOJ_SPECTRUM / 8;
        Rastreador {
            ay: rutinas.iter().map(|_| Ay::nuevo()).collect(),
            rutinas,
            remuestreo: Remuestreo::nuevo(pasos_hz as f64),
            resto: 0,
            quedan: 0,
            acabada: false,
            ficha,
        }
    }
}

impl Cancion for Rastreador {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let mut hechos = 0;
        while hechos < pares {
            if self.quedan == 0 {
                if self.acabada {
                    break;
                }
                // Se mira el cuadro siguiente en una copia: si es el de la
                // vuelta, la cancion acaba aqui y quien toca decide si sigue.
                let antes = self.rutinas.clone();
                let cuadros: Vec<Cuadro> = self.rutinas.iter_mut().map(|r| r.cuadro()).collect();
                if cuadros[0].vuelta {
                    self.rutinas = antes;
                    self.acabada = true;
                    break;
                }
                self.poner(&cuadros);
            }
            self.quedan -= 1;
            let (mut izq, mut der) = (0.0, 0.0);
            for ay in self.ay.iter_mut() {
                let [a, b, c] = ay.paso();
                izq += (a + b * 0.7) / 2.4;
                der += (c + b * 0.7) / 2.4;
            }
            // Con dos chips se deja holgura para que no recorten juntos.
            if self.ay.len() > 1 {
                izq *= 0.6;
                der *= 0.6;
            }
            if let Some((l, r)) = self.remuestreo.paso(izq, der) {
                salida[hechos * 2] = a_i16(l);
                salida[hechos * 2 + 1] = a_i16(r);
                hechos += 1;
            }
        }
        hechos
    }

    fn reiniciar(&mut self) {
        for r in self.rutinas.iter_mut() {
            r.empezar();
        }
        self.ay = self.rutinas.iter().map(|_| Ay::nuevo()).collect();
        self.remuestreo = Remuestreo::nuevo((RELOJ_SPECTRUM / 8) as f64);
        self.quedan = 0;
        self.resto = 0;
        self.acabada = false;
    }

    fn al_bucle(&mut self) -> bool {
        if !self.acabada {
            return false;
        }
        // La rutina quedo justo antes del cuadro de la vuelta: se toca.
        let cuadros: Vec<Cuadro> = self.rutinas.iter_mut().map(|r| r.cuadro()).collect();
        self.poner(&cuadros);
        self.acabada = false;
        true
    }
}

impl Rastreador {
    fn poner(&mut self, cuadros: &[Cuadro]) {
        for (q, ay) in cuadros.iter().zip(self.ay.iter_mut()) {
            for (r, v) in q.reg.iter().enumerate() {
                ay.escribir(r as u8, *v);
            }
            if let Some(f) = q.forma {
                ay.escribir(13, f);
            }
        }
        let pasos = RELOJ_SPECTRUM / 8 + self.resto;
        self.quedan = pasos / CUADROS_HZ;
        self.resto = pasos % CUADROS_HZ;
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    #[test]
    fn las_tablas_de_notas_bajan_de_semitono_en_semitono() {
        for (nombre, t, margen) in [
            ("pt vieja", &NOTAS_PT_VIEJA, 0.03),
            ("pt", &NOTAS_PT, 0.03),
            ("asm vieja", &NOTAS_ASM_VIEJA, 0.03),
            ("asm", &NOTAS_ASM, 0.03),
            ("real", &NOTAS_REAL, 0.03),
            // La de Sound Tracker esta afinada «a oido».
            ("st", &NOTAS_ST, 0.05),
            ("sound tracker", &NOTAS_STK, 0.05),
        ] {
            for n in 0..84 {
                // Una octava arriba es la mitad del periodo.
                let (grave, aguda) = (t[n] as f64, t[n + 12] as f64 * 2.0);
                assert!((grave - aguda).abs() <= 2.0 + aguda * margen, "{nombre} nota {n}: {grave} y {aguda}");
                assert!(t[n] > t[n + 1], "{nombre} nota {n}");
            }
        }
        // Las de volumenes: sin volumen no suena y con todo sale lo que entra.
        for a in 0..16u8 {
            assert_eq!((volumen_nuevo(15, a), volumen_nuevo(0, a), VOLUMEN_VIEJO[15][a as usize]), (a, 0, a));
        }
        assert_eq!((0..16).map(|a| volumen_nuevo(1, a)).collect::<Vec<_>>(), [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1]);
    }

    /// Un PT3 de la version 3.5 con dos posiciones (el mismo patron dos
    /// veces, y la vuelta a la segunda): en el canal A la nota 45 de la tabla
    /// (periodo 0xE7: 479,8 Hz) y luego su octava; B y C callados.
    /// Un `.st3` con dos posiciones de cinco filas a tres cuadros: la nota
    /// 47 (440 Hz) y, en la segunda, la 59. Los sitios van donde ZXTune
    /// espera encontrarlos.
    pub fn st3_de_prueba() -> Vec<u8> {
        let (pos, sam, orn, pat, datos, ornamento) = (0x100usize, 0x150, 0x1E8, 0x200, 0x220, 0x250);
        let mut d = vec![0u8; 0x280];
        d[0] = 3;
        d[1..3].copy_from_slice(&(pos as u16).to_le_bytes());
        d[3..5].copy_from_slice(&(sam as u16).to_le_bytes());
        d[5..7].copy_from_slice(&(orn as u16).to_le_bytes());
        d[7..9].copy_from_slice(&(pat as u16).to_le_bytes());
        // Dos posiciones, sin transportar, a los patrones 0 y 1.
        d[pos] = 2;
        d[pos + 2] = 0;
        d[pos + 4] = 6;
        // Un sample que se oye entero: nivel 15, tono si, ruido no.
        d[sam] = 1;
        d[sam + 1..sam + 3].copy_from_slice(&0x160u16.to_le_bytes());
        d[0x160] = 0;
        d[0x161] = 31;
        for i in 0..ST_LINEAS {
            d[0x162 + i * 4 + 2] = 0x8F;
        }
        // Un ornamento que no suma nada.
        d[orn] = 1;
        d[orn + 1..orn + 3].copy_from_slice(&(ornamento as u16).to_le_bytes());
        // Los dos patrones: sample 0, saltar cuatro filas y la nota.
        let flujos: [&[u8]; 6] = [&[0x60, 0xA5, 47, 0xFF], &[0xA5, 0x81], &[0xA5, 0x81], &[0x60, 0xA5, 59, 0xFF], &[0xA5, 0x81], &[0xA5, 0x81]];
        let mut donde = datos;
        for (i, f) in flujos.iter().enumerate() {
            d[pat + i * 2..pat + i * 2 + 2].copy_from_slice(&(donde as u16).to_le_bytes());
            d[donde..donde + f.len()].copy_from_slice(f);
            donde += f.len();
        }
        d
    }

    #[test]
    fn un_st3_toca_sus_notas_y_da_la_vuelta() {
        let d = st3_de_prueba();
        assert!(es_st3(&d));
        let mut c = crate::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "ST3 (Sound Tracker 3.x)");
        let mut s = vec![0i16; 44100 * 2];
        let n = c.tocar(&mut s);
        assert!((n as i64 - 44100 * 6 / 10).abs() <= 2, "{n} muestras");
        let hz = crate::pruebas_comunes::frecuencia(&s[2000..24000], 0);
        assert!((hz - 440.0).abs() < 3.0, "{hz} Hz");
        let hz = crate::pruebas_comunes::frecuencia(&s[30000..50000], 0);
        assert!((hz - 880.0).abs() < 6.0, "{hz} Hz");
        assert!(c.al_bucle());
        // Y no se confunde con los otros Sound Tracker.
        assert!(!es_st1(&d) && !es_stp(&d) && !es_ftc(&d));
    }

    /// Un `.asc` con dos posiciones de cinco filas a tres cuadros: la nota
    /// 47 (440 Hz) y, en la segunda, la 59. Vuelve a la segunda.
    pub fn asc_de_prueba() -> Vec<u8> {
        let posiciones = [0u8, 1];
        let patrones = 9 + posiciones.len();
        let tabla = patrones + 12;
        // Sample 0: nivel 15, tono si, ruido no, y vuelve a su unica linea.
        let sample = [0xE0u8, 0x00, 0xF8];
        // Ornamento 0: una linea que no suma nada.
        let ornamento = [0xE0u8, 0x00];
        let flujos: Vec<Vec<u8>> = vec![
            vec![0xA0, 0xEF, 0x64, 47, 0xFF],
            vec![0x64, 0x56],
            vec![0x64, 0x56],
            vec![0xA0, 0xEF, 0x64, 59, 0xFF],
            vec![0x64, 0x56],
            vec![0x64, 0x56],
        ];
        let mut cuerpo = Vec::new();
        let mut donde = Vec::new();
        for f in flujos.iter() {
            donde.push(tabla - patrones + cuerpo.len());
            cuerpo.extend_from_slice(f);
        }
        let sam = tabla + cuerpo.len();
        let orn = sam + 64 + sample.len();
        let mut d = vec![0u8; 9];
        d[0] = 3;
        d[1] = 1;
        d[2..4].copy_from_slice(&(patrones as u16).to_le_bytes());
        d[4..6].copy_from_slice(&(sam as u16).to_le_bytes());
        d[6..8].copy_from_slice(&(orn as u16).to_le_bytes());
        d[8] = posiciones.len() as u8;
        d.extend_from_slice(&posiciones);
        for w in donde.iter() {
            d.extend_from_slice(&(*w as u16).to_le_bytes());
        }
        d.extend_from_slice(&cuerpo);
        // Las dos tablas: los treinta y dos sitios apuntan al mismo sitio.
        for _ in 0..ASC_SAMPLES {
            d.extend_from_slice(&64u16.to_le_bytes());
        }
        d.extend_from_slice(&sample);
        for _ in 0..ASC_ORNAMENTOS {
            d.extend_from_slice(&64u16.to_le_bytes());
        }
        d.extend_from_slice(&ornamento);
        d.resize(d.len().max(9 + 64 + 63), 0);
        d
    }

    #[test]
    fn un_asc_toca_sus_notas_y_da_la_vuelta_donde_dice() {
        let d = asc_de_prueba();
        assert!(es_asc(&d));
        assert!(!es_as0(&d));
        let mut c = crate::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "ASC (ASC Sound Master 1.x)");
        let mut s = vec![0i16; 44100 * 2];
        let n = c.tocar(&mut s);
        assert!((n as i64 - 44100 * 6 / 10).abs() <= 2, "{n} muestras");
        let hz = crate::pruebas_comunes::frecuencia(&s[2000..24000], 0);
        assert!((hz - 440.0).abs() < 3.0, "{hz} Hz");
        let hz = crate::pruebas_comunes::frecuencia(&s[30000..50000], 0);
        assert!((hz - 880.0).abs() < 6.0, "{hz} Hz");
        assert!(c.al_bucle());
        // La vuelta es a la segunda posicion: solo la nota alta.
        let n = c.tocar(&mut s);
        assert!((n as i64 - 44100 * 3 / 10).abs() <= 2, "{n} muestras");
    }

    /// Un PT1 con dos posiciones de cinco filas a tres cuadros: la nota 47
    /// (440 Hz) y, en la segunda, la 59. Vuelve a la segunda.
    pub fn pt1_de_prueba() -> Vec<u8> {
        let posiciones = [0u8, 1, 0xFF];
        let patrones = PT1_CABEZA + posiciones.len();
        let tabla = patrones + 12;
        let flujos: Vec<Vec<u8>> = vec![
            // Volumen 15, sample 0, saltar cuatro filas y la nota; detras,
            // el 0xFF que acaba el patron.
            vec![0xB0, 0x60, 0xB5, 47, 0xFF],
            vec![0xB5, 0x90, 0x90],
            vec![0xB5, 0x90, 0x90],
            vec![0xB0, 0x60, 0xB5, 59, 0xFF],
            vec![0xB5, 0x90, 0x90],
            vec![0xB5, 0x90, 0x90],
        ];
        let mut cuerpo = Vec::new();
        let mut donde = Vec::new();
        for f in flujos.iter() {
            donde.push(tabla + cuerpo.len());
            cuerpo.extend_from_slice(f);
        }
        // El sample 0: una linea, nivel 15, sin ruido.
        let sample = tabla + cuerpo.len();
        cuerpo.extend_from_slice(&[1, 0, 0x0F, 0x80, 0x00]);
        // El ornamento 0: sesenta y cuatro ceros.
        let ornamento = tabla + cuerpo.len();
        cuerpo.extend_from_slice(&[0u8; PT1_ORNAMENTO]);
        let mut d = vec![0u8; PT1_CABEZA];
        d[0] = 3;
        d[1] = 2;
        d[2] = 1;
        d[3] = sample as u8;
        d[4] = (sample >> 8) as u8;
        d[0x23] = ornamento as u8;
        d[0x24] = (ornamento >> 8) as u8;
        d[0x43] = patrones as u8;
        d[0x44] = (patrones >> 8) as u8;
        d[0x45..0x45 + 10].copy_from_slice(b"Una prueba");
        d.extend_from_slice(&posiciones);
        for w in donde.iter() {
            d.extend_from_slice(&(*w as u16).to_le_bytes());
        }
        d.extend_from_slice(&cuerpo);
        d.resize(d.len().max(256), 0);
        d
    }

    #[test]
    fn un_pt1_toca_sus_notas_y_da_la_vuelta_donde_dice() {
        let d = pt1_de_prueba();
        assert!(es_pt1(&d));
        let mut c = crate::abrir(&d).unwrap();
        let f = c.ficha().clone();
        assert_eq!((f.formato.as_str(), f.titulo.as_str()), ("PT1 (Pro Tracker 1)", "Una prueba"));
        assert_eq!(f.en_bucle, true);
        let mut s = vec![0i16; 44100 * 2];
        let n = c.tocar(&mut s);
        assert!((n as i64 - 44100 * 6 / 10).abs() <= 2, "{n} muestras");
        let hz = crate::pruebas_comunes::frecuencia(&s[2000..24000], 0);
        assert!((hz - 440.0).abs() < 3.0, "{hz} Hz");
        let hz = crate::pruebas_comunes::frecuencia(&s[30000..50000], 0);
        assert!((hz - 880.0).abs() < 6.0, "{hz} Hz");
        assert!(c.al_bucle());
        let n = c.tocar(&mut s);
        assert!((n as i64 - 44100 * 3 / 10).abs() <= 2, "{n} muestras");
        // Y un PT1 no se confunde con un PT2: la cabecera es mas corta.
        assert!(!es_pt2(&d));
    }

    /// Un PT2 con dos posiciones de cinco filas a tres cuadros: la primera
    /// toca la nota 47 (440 Hz) por el canal A y la segunda, la 59 (una
    /// octava arriba). Vuelve a la segunda.
    pub fn pt2_de_prueba() -> Vec<u8> {
        let posiciones = [0u8, 1, 0xFF];
        let patrones = PT2_CABEZA + posiciones.len();
        // Detras de la tabla de patrones (dos patrones de 6 bytes) van los
        // flujos de cada canal, el sample y el ornamento.
        let tabla = patrones + 12;
        let flujos: Vec<Vec<u8>> = vec![
            // Canal A del patron 0: volumen 15, sample 1, nota 47, cuatro
            // filas saltadas y el cero del final.
            vec![0x1F, 0xE1, 0x24, 0x80 + 47, 0x00],
            vec![0x24, 0x70, 0x00],
            vec![0x24, 0x70, 0x00],
            // Patron 1: la misma nota una octava arriba.
            vec![0x1F, 0xE1, 0x24, 0x80 + 59, 0x00],
            vec![0x24, 0x70, 0x00],
            vec![0x24, 0x70, 0x00],
        ];
        let mut cuerpo = Vec::new();
        let mut donde = Vec::new();
        for f in flujos.iter() {
            donde.push(tabla + cuerpo.len());
            cuerpo.extend_from_slice(f);
        }
        // El sample 1: una sola linea, sin ruido, con el volumen entero.
        let sample = tabla + cuerpo.len();
        cuerpo.extend_from_slice(&[1, 0, 0x01, 0xF0, 0x00]);
        // El ornamento 0: una linea a cero.
        let ornamento = tabla + cuerpo.len();
        cuerpo.extend_from_slice(&[1, 0, 0x00]);
        let mut d = vec![0u8; PT2_CABEZA];
        d[0] = 3; // tres cuadros por fila
        d[1] = 2; // dos posiciones
        d[2] = 1; // la vuelta, a la segunda
        d[3 + 2] = sample as u8;
        d[3 + 3] = (sample >> 8) as u8;
        d[0x43] = ornamento as u8;
        d[0x44] = (ornamento >> 8) as u8;
        d[0x63] = patrones as u8;
        d[0x64] = (patrones >> 8) as u8;
        d[0x65..0x65 + 10].copy_from_slice(b"Una prueba");
        d.extend_from_slice(&posiciones);
        for w in donde.iter() {
            d.extend_from_slice(&(*w as u16).to_le_bytes());
        }
        d.extend_from_slice(&cuerpo);
        d.resize(d.len().max(100), 0);
        d
    }

    #[test]
    fn un_pt2_toca_sus_notas_y_da_la_vuelta_donde_dice() {
        let d = pt2_de_prueba();
        assert!(es_pt2(&d));
        let mut c = crate::abrir(&d).unwrap();
        let f = c.ficha().clone();
        assert_eq!((f.formato.as_str(), f.titulo.as_str()), ("PT2 (Pro Tracker 2)", "Una prueba"));
        // Dos posiciones de cinco filas a tres cuadros: 30 cuadros, 0.6 s.
        assert_eq!((f.muestras, f.en_bucle), (Some(44100 * 6 / 10), true));
        let mut s = vec![0i16; 44100 * 2];
        // El remuestreo del chip a 44100 no es exacto: una muestra arriba o
        // abajo.
        let n = c.tocar(&mut s);
        assert!((n as i64 - 44100 * 6 / 10).abs() <= 2, "{n} muestras");
        let hz = crate::pruebas_comunes::frecuencia(&s[2000..24000], 0);
        assert!((hz - 440.0).abs() < 3.0, "{hz} Hz");
        let hz = crate::pruebas_comunes::frecuencia(&s[30000..50000], 0);
        assert!((hz - 880.0).abs() < 6.0, "{hz} Hz");
        // La vuelta va a la segunda posicion: solo la octava alta.
        assert!(c.al_bucle());
        let n = c.tocar(&mut s);
        assert!((n as i64 - 44100 * 3 / 10).abs() <= 2, "{n} muestras");
        let hz = crate::pruebas_comunes::frecuencia(&s[2000..24000], 0);
        assert!((hz - 880.0).abs() < 6.0, "{hz} Hz");
        // Y desde el principio suena igual que la primera vez.
        c.reiniciar();
        let mut t = vec![0i16; 44100 * 2];
        c.tocar(&mut t);
        c.reiniciar();
        c.tocar(&mut s);
        assert!(s == t);
    }

    pub fn pt3_de_prueba() -> Vec<u8> {
        let mut d = b"ProTracker 3.5 compilation of ".to_vec();
        d.extend_from_slice(format!("{:<32}", "Una prueba").as_bytes());
        d.extend_from_slice(b" by ");
        d.extend_from_slice(format!("{:<32}", "WTune").as_bytes());
        d.push(b' ');
        assert_eq!(d.len(), 0x63);
        d.push(0); // tabla de notas 0
        d.push(5); // tempo: 5 cuadros por fila
        d.push(2); // posiciones
        d.push(1); // la vuelta, a la segunda
        d.extend_from_slice(&[0; 2]); // puntero a los patrones
        d.extend_from_slice(&[0; 64]); // samples
        d.extend_from_slice(&[0; 32]); // ornamentos
        d.extend_from_slice(&[0, 0, 0xFF]); // posiciones: patron 0 dos veces
        let poner = |d: &mut Vec<u8>, donde: usize| {
            let aqui = d.len() as u16;
            d[donde..donde + 2].copy_from_slice(&aqui.to_le_bytes());
        };
        // El ornamento 0: vuelta 0, largo 1, sin cambio.
        poner(&mut d, 0xA9);
        d.extend_from_slice(&[0, 1, 0]);
        // El sample 1: un paso que se repite, tono abierto, ruido cerrado,
        // volumen 15.
        poner(&mut d, 0x69 + 2);
        d.extend_from_slice(&[0, 1, 0x00, 0x8F, 0, 0]);
        // Los patrones.
        poner(&mut d, 0x67);
        let tabla = d.len();
        d.extend_from_slice(&[0; 6]);
        // Canal A: cada nota dura 10 filas; sample 1, volumen 15, la nota 45
        // y la de la octava de arriba (periodos 0xE7 y 0x73).
        poner(&mut d, tabla);
        d.extend_from_slice(&[0xB1, 10, 0xD1, 0xCF, 0x50 + 45, 0x50 + 57, 0x00]);
        // Canales B y C: callados todo el patron.
        poner(&mut d, tabla + 2);
        d.extend_from_slice(&[0xB1, 20, 0xC0, 0x00]);
        poner(&mut d, tabla + 4);
        d.extend_from_slice(&[0xB1, 20, 0xC0, 0x00]);
        d
    }

    #[test]
    fn un_pt3_toca_sus_notas_y_da_la_vuelta_donde_dice() {
        let mut c = crate::abrir(&pt3_de_prueba()).unwrap();
        let f = c.ficha().clone();
        assert_eq!((f.formato.as_str(), f.titulo.as_str(), f.autor.as_str()), ("PT3 (Pro Tracker 3.5)", "Una prueba", "WTune"));
        // Dos posiciones de 20 filas a 5 cuadros: 4 segundos, y da la vuelta.
        assert_eq!((f.muestras, f.en_bucle), (Some(4 * 44100), true));
        let mut s = vec![0i16; 44100 * 2 * 5];
        assert_eq!(c.tocar(&mut s), 4 * 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[2000..80000], 0);
        assert!((hz - 479.8).abs() < 2.0, "{hz} Hz");
        let hz = crate::pruebas_comunes::frecuencia(&s[90000..170000], 0);
        assert!((hz - 963.8).abs() < 5.0, "{hz} Hz");
        // La vuelta va a la segunda posicion: dos segundos mas.
        assert!(c.al_bucle());
        assert_eq!(c.tocar(&mut s), 2 * 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[2000..80000], 0);
        assert!((hz - 479.8).abs() < 2.0, "{hz} Hz");
        // Y desde el principio suena igual que la primera vez.
        c.reiniciar();
        let mut t = vec![0i16; 44100 * 2 * 5];
        assert_eq!(c.tocar(&mut t), 4 * 44100);
        c.reiniciar();
        c.tocar(&mut s);
        assert!(s == t);
    }

    #[test]
    fn los_turbosound_suenan_con_dos_chips() {
        // Un `.ts`: dos modulos y el pie con sus largos.
        let (uno, dos) = (pt3_de_prueba(), pt3_de_prueba());
        let mut d = uno.clone();
        d.extend_from_slice(&dos);
        d.extend_from_slice(b"PT3!");
        d.extend_from_slice(&(uno.len() as u16).to_le_bytes());
        d.extend_from_slice(b"PT3!");
        d.extend_from_slice(&(dos.len() as u16).to_le_bytes());
        d.extend_from_slice(b"02TS");
        let mut c = crate::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "TurboSound: PT3 (Pro Tracker 3.5) + PT3 (Pro Tracker 3.5)");
        let mut s = vec![0i16; 44100 * 2 * 5];
        assert_eq!(c.tocar(&mut s), 4 * 44100);
        // Los dos chips tocan lo mismo: suena mas que uno solo (con su
        // holgura: 2 x 0,6).
        let mut solo = crate::abrir(&uno).unwrap();
        let mut t = vec![0i16; 44100 * 2 * 5];
        solo.tocar(&mut t);
        let pico = |v: &[i16]| v[2000..80000].iter().map(|x| x.abs() as i32).max().unwrap();
        assert!((pico(&s) as f64 / pico(&t) as f64 - 1.2).abs() < 0.05, "{} y {}", pico(&s), pico(&t));
        // Con el pie mal (los largos no suman), no es un TurboSound.
        let n = d.len();
        d[n - 6] ^= 1;
        assert!(partes_ts(&d).is_none());
        // El de la 3.7: un solo modulo con el byte de modo. Con tres
        // patrones y modo 3, el segundo chip toca el 2 cuando el primero
        // toca el 0, y al reves.
        let mut d = pt3_de_prueba();
        d[0x0D] = b'7';
        assert!(crate::abrir(&d).unwrap().ficha().formato == "PT3 (Pro Tracker 3.7)");
        // Se anaden los patrones 1 y 2 (callados) y la segunda posicion
        // pasa a tocar el 2.
        let tabla = u16::from_le_bytes([d[0x67], d[0x68]]) as usize;
        let callado = u16::from_le_bytes([d[tabla + 2], d[tabla + 3]]);
        let nueva = d.len() as u16;
        let viejos: Vec<u8> = d[tabla..tabla + 6].to_vec();
        d.extend_from_slice(&viejos);
        for _ in 0..2 {
            d.extend_from_slice(&[callado as u8, (callado >> 8) as u8, callado as u8, (callado >> 8) as u8, callado as u8, (callado >> 8) as u8]);
        }
        d[0x67..0x69].copy_from_slice(&nueva.to_le_bytes());
        d[0xCA] = 6;
        d[0x62] = 3;
        let mut c = crate::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "PT3 (Pro Tracker 3.7, TurboSound)");
        // En la primera posicion suena el primer chip (patron 0) y el
        // segundo calla (patron 2); en la segunda, al reves: nunca hay
        // silencio.
        assert_eq!(c.tocar(&mut s), 4 * 44100);
        assert!(s[2000..80000].iter().any(|v| v.abs() > 2000) && s[180000..340000].iter().any(|v| v.abs() > 2000));
    }

    /// Un STC con un patron: en el canal A un LA y su octava; B y C
    /// callados.
    pub fn stc_de_prueba() -> Vec<u8> {
        let mut d = vec![5u8, 0, 0, 0, 0, 0, 0];
        d.extend_from_slice(format!("{:<18}", "Prueba").as_bytes());
        d.extend_from_slice(&[0, 0]);
        // El sample 1: 32 pasos a volumen 15, con el tono abierto y el
        // ruido cerrado, y que se repite entero.
        d.push(1);
        for _ in 0..32 {
            d.extend_from_slice(&[0x0F, 0x80, 0x00]);
        }
        d.extend_from_slice(&[1, 31]);
        // Las posiciones: una (la cuenta es el numero de la ultima), con el
        // patron 1 sin transponer.
        let pos = d.len() as u16;
        d[1..3].copy_from_slice(&pos.to_le_bytes());
        d.extend_from_slice(&[0, 1, 0]);
        // El ornamento 0, vacio.
        let orn = d.len() as u16;
        d[3..5].copy_from_slice(&orn.to_le_bytes());
        d.push(0);
        d.extend_from_slice(&[0; 32]);
        // Los patrones.
        let pat = d.len();
        d[5..7].copy_from_slice(&(pat as u16).to_le_bytes());
        d.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0xFF]);
        let poner = |d: &mut Vec<u8>, donde: usize| {
            let aqui = d.len() as u16;
            d[donde..donde + 2].copy_from_slice(&aqui.to_le_bytes());
        };
        // Canal A: cada nota dura 10 filas (9 vacias detras). El LA de
        // 440 Hz es la nota 47 de la tabla de Sound Tracker (periodo 0xFC).
        poner(&mut d, pat + 1);
        d.extend_from_slice(&[0xA1 + 9, 0x61, 47, 59, 0xFF]);
        poner(&mut d, pat + 3);
        d.extend_from_slice(&[0xA1 + 19, 0x80, 0xFF]);
        poner(&mut d, pat + 5);
        d.extend_from_slice(&[0xA1 + 19, 0x80, 0xFF]);
        d
    }

    #[test]
    fn un_stc_se_reconoce_sin_marca_y_toca_sus_notas() {
        let d = stc_de_prueba();
        assert!(es_stc(&d));
        let mut c = crate::abrir(&d).unwrap();
        let f = c.ficha().clone();
        assert_eq!((f.formato.as_str(), f.titulo.as_str()), ("STC (Sound Tracker)", "Prueba"));
        // 20 filas a 5 cuadros: 2 segundos.
        assert_eq!((f.muestras, f.en_bucle), (Some(2 * 44100), true));
        let mut s = vec![0i16; 44100 * 2 * 3];
        assert_eq!(c.tocar(&mut s), 2 * 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[2000..80000], 0);
        assert!((hz - 439.8).abs() < 2.0, "{hz} Hz");
        let hz = crate::pruebas_comunes::frecuencia(&s[90000..170000], 0);
        assert!((hz - 879.7).abs() < 4.0, "{hz} Hz");
        assert!(c.al_bucle());
        assert_eq!(c.tocar(&mut s), 2 * 44100);
        // Un fichero cualquiera no pasa por STC.
        assert!(!es_stc(&vec![0x55; 4096]) && !es_stc(&crate::rastreador::pruebas::pt3_de_prueba()));
    }
}
