//! El formato VGM (Video Game Music): lo que un juego le fue escribiendo a
//! sus chips de sonido, con las esperas entre una escritura y otra contadas
//! en muestras de 44100 Hz. Sigue la especificacion de vgmrips (hasta la 1.71
//! para saltarse lo que no se toca).
//!
//! De la cabecera se usa: la marca `Vgm `, la version (0x08), el reloj del
//! SN76489 (0x0C), donde estan las etiquetas GD3 (0x14), las muestras que
//! dura (0x18), donde vuelve a empezar (0x1C) y donde empiezan los datos
//! (0x34; antes de la 1.50, siempre en 0x40).
//!
//! Matriz de relojes y limitaciones en docs/FORMATOS.md.
//! Algunos comandos se omiten. Una ficha válida no garantiza una mezcla completa.

use crate::ay::Ay;
use crate::c140::{Bancos, C140};
use crate::c352::C352;
use crate::ga20::Ga20;
use crate::gb_apu::GbApu;
use crate::k053260::K053260;
use crate::k054539::K054539;
use crate::multipcm::MultiPcm;
use crate::nes_apu::NesApu;
use crate::okim6258::Okim6258;
use crate::okim6295::Okim6295;
use crate::opl::{Clase as ClaseOpl, Opl};
use crate::opn::{Clase, Opn};
use crate::pokey::Pokey;
use crate::psg6280::Psg6280;
use crate::pwm::Pwm;
use crate::rf5c68::{Clase as ClaseRf, Rf5c68};
use crate::scc::Scc;
use crate::segapcm::SegaPcm;
use crate::sn76489::Sn76489;
use crate::upd7759::Upd7759;
use crate::x1_010::X1_010;
use crate::ym2151::Ym2151;
use crate::ym2413::Ym2413;
use crate::ym2612::Ym2612;
use crate::ymz280b::Ymz280b;
use crate::{a_i16, Cancion, Fallo, Ficha, Remuestreo, HZ};

pub fn es_vgm(datos: &[u8]) -> bool {
    datos.len() >= 0x40 && datos.starts_with(b"Vgm ")
}

fn u32_en(d: &[u8], i: usize) -> u32 {
    d.get(i..i + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .unwrap_or(0)
}

/// Los relojes de otros chips que puede traer la cabecera, para decir cual
/// pide un fichero que todavia no se sabe tocar: desplazamiento, version
/// desde la que existe y nombre.
pub(crate) const OTROS_CHIPS: &[(usize, u32, &str)] = &[
    (0x60, 0x151, "YMF278B (OPL4)"),
    (0x64, 0x151, "YMF271 (OPX)"),
    (0xB8, 0x171, "SCSP (Saturn)"),
    (0xC4, 0x171, "VSU (Virtual Boy)"),
    (0xC8, 0x171, "SAA1099"),
    (0xCC, 0x171, "ES5503"),
    (0xD0, 0x171, "ES5505/ES5506"),
    // Relojes adicionales de la tabla de libvgm. Solo diagnóstico.
    (0xE4, 0x172, "Mikey"),
    (0xE8, 0x172, "K007232"),
    (0xEC, 0x172, "K005289"),
    (0xF0, 0x172, "MSM5205"),
    (0xF4, 0x172, "MSM5232"),
    (0xF8, 0x172, "BSMT2000"),
    (0xFC, 0x172, "ICS2115"),
];

// En los registros VGM las cuatro voces básicas arrancan habilitadas.
// Los programas NSF siguen usando el estado de encendido de la consola.
fn apu_vgm(reloj: u32) -> NesApu {
    let mut apu = NesApu::nuevo(reloj);
    apu.escribir(0x4015, 0x0f);
    apu
}

// Las capturas antiguas guardan la frecuencia de muestreo en lugar del
// reloj maestro. Misma convención que VGMPlayer de libvgm.
fn reloj_c140(valor: u32) -> u32 {
    match valor & 0x3fff_ffff {
        21_390 => 12_288_000,
        hz @ 1..=999_999 => hz * 576,
        hz => hz,
    }
}

/// En que placa va el C140, que es lo que dice como estan puestos sus bancos.
fn bancos_c140(tipo: u8) -> Bancos {
    match tipo {
        0 => Bancos::Sistema2,
        1 => Bancos::Sistema21,
        _ => Bancos::Seguido,
    }
}

/// Cuantos bytes de operandos lleva una orden que no se toca.
fn operandos(orden: u8) -> usize {
    match orden {
        0x30..=0x3F | 0x4F | 0x50 => 1,
        0x40..=0x4E | 0x51..=0x5F | 0x61 | 0xA0..=0xBF => 2,
        0xC0..=0xDF => 3,
        0xE0..=0xFF => 4,
        // 0x62, 0x63, 0x66, 0x70-0x8F: sin operandos.
        _ => 0,
    }
}

pub struct Vgm {
    rack: Option<crate::arcade::Rack>,
    ws: Option<crate::ws::Ws>,
    ay_gain: f64,
    ay_stereo: bool,
    delays: [u64; 2],
    rack_time: u64,
    ganancia_vgm: f64,
    datos: Vec<u8>,
    inicio: usize,
    bucle: Option<usize>,
    /// Lo que dura el tramo de la vuelta, segun la cabecera.
    muestras_vuelta: Option<u64>,
    pos: usize,
    /// Cada chip que lleva el fichero, con su reloj y su paso a 44100 Hz.
    sn: Option<(Sn76489, Remuestreo)>,
    /// El segundo SN76489 de los ficheros que llevan dos, y si entre los dos
    /// hacen un T6W28 (el de la Neo Geo Pocket: uno pone los tonos y el otro
    /// el ruido, y cada uno el volumen de un lado).
    sn2: Option<Sn76489>,
    t6w28: bool,
    sn_como: (u16, u8, bool),
    okim: Option<Okim6295>,
    okim6258: Option<Okim6258>,
    como_okim6258: (u32, u8),
    c352: Option<C352>,
    /// Su reloj (ya con el divisor de la cabecera) y si no lleva altavoces
    /// traseros.
    como_c352: (u32, bool),
    ay: Option<(Ay, Remuestreo)>,
    gb: Option<GbApu>,
    nes: Option<NesApu>,
    nes2: Option<NesApu>,
    mem_nes2: Vec<u8>,
    pokey: Option<Pokey>,
    psg6280: Option<Psg6280>,
    ga20: Option<Ga20>,
    k053260: Option<K053260>,
    k054539: Option<K054539>,
    c140: Option<C140>,
    x1_010: Option<X1_010>,
    upd7759: Option<Upd7759>,
    multipcm: Option<MultiPcm>,
    pwm: Option<Pwm>,
    rf5c68: Option<Rf5c68>,
    rf5c164: Option<Rf5c68>,
    /// Los trozos de RAM de los RF5C, para volver a meterlos al reiniciar.
    ram_rf: Vec<(bool, u16, usize, usize)>,
    scc: Option<Scc>,
    ym2612: Option<Ym2612>,
    reloj_ym2612: u32,
    ym2151: Option<Ym2151>,
    ym2151_b: Option<Ym2151>,
    reloj_ym2151: u32,
    ym2413: Option<Ym2413>,
    reloj_ym2413: u32,
    /// Los de la familia OPN que lleve (YM2203, YM2608, YM2610), con su
    /// reloj, y los bloques de sus ROM de muestras (tipo de bloque, largo
    /// total, desde, donde estan en el fichero y cuanto ocupan).
    opn: Vec<(Clase, u32, Opn)>,
    rom_opn: Vec<(u8, usize, usize, usize, usize)>,
    /// Los de la familia OPL (YM3812, YM3526, Y8950), igual.
    opl: Vec<(ClaseOpl, u32, Opl)>,
    ymz280b: Option<Ymz280b>,
    reloj_ymz280b: u32,
    segapcm: Option<SegaPcm>,
    reloj_segapcm: u32,
    interfaz_segapcm: u32,
    /// Los bloques de la ROM del Sega PCM: (largo total, desde, donde estan
    /// en el fichero y cuanto ocupan), para volver a ponerlos al reiniciar.
    rom_segapcm: Vec<(usize, usize, usize, usize)>,
    /// Las muestras del YM2612 y por donde se va en ellas.
    muestras_ym: Vec<u8>,
    pos_muestras: usize,
    bloques_vistos: Vec<usize>,
    reloj_pokey: u32,
    reloj_psg6280: u32,
    reloj_ga20: u32,
    reloj_k053260: u32,
    reloj_k054539: u32,
    como_c140: (u32, u8),
    reloj_x1_010: u32,
    reloj_upd7759: u32,
    reloj_multipcm: u32,
    reloj_pwm: u32,
    reloj_rf5c68: u32,
    reloj_rf5c164: u32,
    reloj_scc: u32,
    /// La memoria de la que el canal de muestras de la NES lee (de 0x8000
    /// a 0xFFFF), que llega en bloques de datos.
    mem_nes: Vec<u8>,
    reloj_sn: u32,
    reloj_ay: u32,
    reloj_gb: u32,
    reloj_nes: u32,
    /// Muestras que quedan por esperar antes de la siguiente orden.
    espera: u64,
    acabada: bool,
    pub(crate) ficha: Ficha,
}

/// Las etiquetas GD3: cadenas en UTF-16 acabadas en cero, en este orden:
/// cancion, cancion (japones), juego, juego (jp), sistema, sistema (jp),
/// autor, autor (jp), fecha, quien lo saco, notas.
pub(crate) fn gd3(datos: &[u8]) -> Vec<String> {
    let rel = u32_en(datos, 0x14) as usize;
    if rel == 0 {
        return Vec::new();
    }
    let ini = 0x14 + rel;
    if datos.get(ini..ini + 4) != Some(b"Gd3 ") {
        return Vec::new();
    }
    let largo = u32_en(datos, ini + 8) as usize;
    let Some(cuerpo) = datos.get(ini + 12..(ini + 12 + largo).min(datos.len())) else {
        return Vec::new();
    };
    let unidades: Vec<u16> = cuerpo
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    unidades
        .split(|u| *u == 0)
        .map(|c| String::from_utf16_lossy(c).trim().to_string())
        .collect()
}

impl Vgm {
    #[cfg(test)]
    pub fn abrir(datos: &[u8]) -> Result<Vgm, Fallo> {
        Self::open(datos, false)
    }
    pub fn open(datos: &[u8], extras: bool) -> Result<Vgm, Fallo> {
        if !es_vgm(datos) {
            return Err(Fallo::Desconocido);
        }
        let version = u32_en(datos, 0x08);
        let reloj = u32_en(datos, 0x0C) & 0x3FFF_FFFF;
        let (sn_doble, t6w28) = (
            u32_en(datos, 0x0C) & 0x4000_0000 != 0,
            u32_en(datos, 0x0C) & 0xC000_0000 == 0xC000_0000,
        );
        // Que variante del chip es: como hace el ruido y que pasa con el
        // periodo cero.
        let sn_como = if version >= 0x110 {
            (
                u32_en(datos, 0x28) as u16,
                datos.get(0x2A).copied().filter(|a| *a != 0).unwrap_or(16),
                version >= 0x151 && datos.get(0x2B).copied().unwrap_or(0) & 1 != 0,
            )
        } else {
            (0x0009, 16, false)
        };
        let inicio = if version >= 0x150 && u32_en(datos, 0x34) != 0 {
            0x34 + u32_en(datos, 0x34) as usize
        } else {
            0x40
        };
        if inicio >= datos.len() {
            return Err(Fallo::Roto(
                "la cabecera dice que los datos empiezan fuera del fichero".into(),
            ));
        }
        // La cabecera extra puede ocupar posiciones reservadas a relojes posteriores.
        let fin_cabecera = if version >= 0x170 && inicio >= 0xC0 && u32_en(datos, 0xBC) != 0 {
            inicio.min(0xBC + u32_en(datos, 0xBC) as usize)
        } else {
            inicio
        };
        let gains = crate::arcade::mix(datos, fin_cabecera, inicio)?;
        let ay_flags = if fin_cabecera > 0x79 { datos[0x79] } else { 0 };
        let reloj_ay = if version >= 0x151 && fin_cabecera >= 0x78 {
            (u32_en(datos, 0x74) & 0x3FFF_FFFF) >> u32::from(ay_flags & 16 != 0)
        } else {
            0
        };
        let nuevo = |pos: usize| {
            if version >= 0x161 && fin_cabecera >= pos + 4 {
                u32_en(datos, pos) & 0x3FFF_FFFF
            } else {
                0
            }
        };
        let (reloj_gb, reloj_nes, reloj_pokey) = (nuevo(0x80), nuevo(0x84), nuevo(0xB0));
        let dual_nes = reloj_nes != 0 && u32_en(datos, 0x84) & 0x4000_0000 != 0;
        // El PSG de la PC Engine y el SCC de Konami, los dos de la 1.61.
        let reloj_psg6280 = nuevo(0xA4);
        // K051649 en VGM usa el reloj dividido por dos respecto a
        // los ciclos que consume Scc::muestra (como en libvgm).
        let reloj_scc = nuevo(0x9C) * 2;
        // Los arcades: los cinco de la 1.61 y los dos de la 1.71.
        // Los volcados VGM cuentan 180 ciclos por muestra. El emulador
        // MultiPCM recibe el reloj físico y divide entre 224.
        let reloj_multipcm = (u64::from(nuevo(0x88)) * 224 / 180) as u32;
        let reloj_upd7759 = if version >= 0x161 && fin_cabecera >= 0x90 {
            u32_en(datos, 0x8C) & 0x3FFF_FFFF
        } else {
            0
        };
        // Algunas capturas de Konami guardan la tasa PCM (p. ej. 48000).
        let reloj_k054539 = match nuevo(0xA0) {
            hz @ 1..=999_999 => hz * 384,
            hz => hz,
        };
        let reloj_k053260 = if version >= 0x161 && fin_cabecera >= 0xB0 {
            u32_en(datos, 0xAC) & 0x3FFF_FFFF
        } else {
            0
        };
        // El C140 lleva aparte en que placa va, que cambia como estan puestos
        // los bancos de la ROM.
        let como_c140 = if version >= 0x161 && fin_cabecera >= 0xAC {
            (
                reloj_c140(u32_en(datos, 0xA8)),
                if fin_cabecera >= 0x97 { datos[0x96] } else { 0 },
            )
        } else {
            (0, 0)
        };
        let reloj_x1_010 = if version >= 0x171 && fin_cabecera >= 0xDC {
            u32_en(datos, 0xD8) & 0x3FFF_FFFF
        } else {
            0
        };
        let reloj_ga20 = if version >= 0x171 && fin_cabecera >= 0xE4 {
            u32_en(datos, 0xE0) & 0x3FFF_FFFF
        } else {
            0
        };
        // El PCM del Mega CD (los dos lados) y el PWM del 32X.
        let reloj_rf5c68 = if version >= 0x151 && fin_cabecera >= 0x44 {
            u32_en(datos, 0x40) & 0x3FFF_FFFF
        } else {
            0
        };
        let reloj_rf5c164 = if version >= 0x151 && fin_cabecera >= 0x70 {
            u32_en(datos, 0x6C) & 0x3FFF_FFFF
        } else {
            0
        };
        let reloj_pwm = if version >= 0x151 && fin_cabecera >= 0x74 {
            u32_en(datos, 0x70) & 0x3FFF_FFFF
        } else {
            0
        };
        let reloj_ym2612 = if version >= 0x110 {
            u32_en(datos, 0x2C) & 0x3FFF_FFFF
        } else {
            0
        };
        let reloj_ym2151 = if version >= 0x110 {
            u32_en(datos, 0x30) & 0x3FFF_FFFF
        } else {
            0
        };
        let (reloj_segapcm, interfaz_segapcm) = if version >= 0x151 && fin_cabecera >= 0x40 {
            (u32_en(datos, 0x38) & 0x3FFF_FFFF, u32_en(datos, 0x3C))
        } else {
            (0, 0)
        };
        let reloj_okim = if version >= 0x161 && fin_cabecera >= 0x9C {
            u32_en(datos, 0x98) & 0xBFFF_FFFF
        } else {
            0
        };
        let como_okim6258 = if version >= 0x161 && fin_cabecera >= 0x98 {
            (u32_en(datos, 0x90) & 0x3FFF_FFFF, datos[0x94])
        } else {
            (0, 0)
        };
        // El C352: el bit alto del reloj dice que la placa no tiene altavoces
        // traseros, y un byte aparte, por cuanto se divide el reloj (entre 4).
        let como_c352 =
            if version >= 0x171 && fin_cabecera >= 0xE0 && u32_en(datos, 0xDC) & 0x3FFF_FFFF != 0 {
                let crudo = u32_en(datos, 0xDC);
                let divisor = if datos[0xD6] == 0 {
                    72
                } else {
                    datos[0xD6] as u64
                };
                (
                    ((crudo & 0x3FFF_FFFF) as u64 * 72 / divisor) as u32,
                    crudo & 0x8000_0000 != 0,
                )
            } else {
                (0, false)
            };
        let reloj_ymz280b = if version >= 0x151 && fin_cabecera >= 0x6C {
            u32_en(datos, 0x68) & 0x3FFF_FFFF
        } else {
            0
        };
        let reloj_ym2413 = u32_en(datos, 0x10) & 0x3FFF_FFFF;
        let relojes_opn: Vec<(Clase, u32)> = [
            (Clase::Ym2203, 0x44),
            (Clase::Ym2608, 0x48),
            (Clase::Ym2610, 0x4C),
        ]
        .into_iter()
        .filter(|(_, pos)| version >= 0x151 && fin_cabecera >= pos + 4)
        .map(|(c, pos)| (c, u32_en(datos, pos) & 0x3FFF_FFFF))
        .filter(|(_, r)| *r != 0)
        .collect();
        let relojes_opl: Vec<(ClaseOpl, u32)> = [
            (ClaseOpl::Ym3812, 0x50),
            (ClaseOpl::Ym3526, 0x54),
            (ClaseOpl::Y8950, 0x58),
            (ClaseOpl::Ymf262, 0x5C),
        ]
        .into_iter()
        .filter(|(_, pos)| version >= 0x151 && fin_cabecera >= pos + 4)
        .map(|(c, pos)| (c, u32_en(datos, pos) & 0x3FFF_FFFF))
        .filter(|(_, r)| *r != 0)
        .collect();
        let pide: Vec<&str> = OTROS_CHIPS
            .iter()
            .filter(|(pos, desde, _)| {
                version >= *desde
                    && *pos + 4 <= fin_cabecera
                    && u32_en(datos, *pos) & 0x3FFF_FFFF != 0
            })
            .map(|(_, _, n)| *n)
            .collect();
        let ws_hz = if extras && version >= 0x171 && fin_cabecera >= 0xc4 {
            u32_en(datos, 0xc0) & 0x3fffffff
        } else {
            0
        };
        let q = extras && nuevo(0xb4) != 0;
        let c219 = extras && como_c140.0 != 0 && como_c140.1 == 2;
        let use_rack = extras && (q || c219 || !pide.is_empty());
        if !use_rack
            && ws_hz == 0
            && reloj == 0
            && reloj_ay == 0
            && reloj_gb == 0
            && reloj_nes == 0
            && reloj_pokey == 0
            && reloj_ym2612 == 0
            && reloj_ym2151 == 0
            && reloj_ym2413 == 0
            && reloj_segapcm == 0
            && relojes_opn.is_empty()
            && relojes_opl.is_empty()
            && reloj_ymz280b == 0
            && reloj_okim & 0x3FFF_FFFF == 0
            && como_okim6258.0 == 0
            && como_c352.0 == 0
            && reloj_psg6280 == 0
            && reloj_scc == 0
            && reloj_pwm == 0
            && reloj_rf5c68 == 0
            && reloj_rf5c164 == 0
            && reloj_multipcm == 0
            && reloj_upd7759 == 0
            && reloj_k054539 == 0
            && reloj_k053260 == 0
            && como_c140.0 == 0
            && reloj_x1_010 == 0
            && reloj_ga20 == 0
        {
            return Err(Fallo::SinHacer(if pide.is_empty() {
                "un VGM sin ningun chip que se sepa tocar".to_string()
            } else {
                format!("VGM para {}", pide.join(", "))
            }));
        }
        let muestras = u32_en(datos, 0x18) as u64;
        let bucle = match u32_en(datos, 0x1C) as usize {
            0 => None,
            rel => Some(0x1C + rel).filter(|p| *p >= inicio && *p < datos.len()),
        };
        let etiquetas = gd3(datos);
        let de = |i: usize| etiquetas.get(i).cloned().unwrap_or_default();
        // Ganancia global de la cabecera en pasos logarítmicos de 1/32.
        let pasos = if version >= 0x160 && fin_cabecera > 0x7c {
            match datos[0x7c] {
                0xc1 => -64,
                n @ 0xc2..=0xff => n as i32 - 256,
                n => n as i32,
            }
        } else {
            0
        };
        if ws_hz > 16_000_000 {
            return Err(Fallo::Roto("reloj WonderSwan inválido".into()));
        }
        Ok(Vgm {
            delays: [735, 882],
            rack_time: 0,
            ay_gain: gains[0],
            ay_stereo: ay_flags & 128 != 0,
            rack: if use_rack {
                Some(crate::arcade::Rack::open(datos)?)
            } else {
                None
            },
            ws: (ws_hz > 0).then(|| crate::ws::Ws::new(ws_hz)),
            ganancia_vgm: 2f64.powf(pasos as f64 / 32.0),
            datos: datos.to_vec(),
            inicio,
            bucle,
            muestras_vuelta: bucle
                .and(Some(u32_en(datos, 0x20) as u64))
                .filter(|m| *m > 0),
            pos: inicio,
            sn: (reloj != 0).then(|| {
                (
                    Sn76489::con(sn_como.0, sn_como.1, sn_como.2),
                    Remuestreo::nuevo(reloj as f64 / 16.0),
                )
            }),
            sn2: (reloj != 0 && sn_doble).then(|| Sn76489::con(sn_como.0, sn_como.1, sn_como.2)),
            t6w28,
            sn_como,
            okim: (reloj_okim & 0x3FFF_FFFF != 0).then(|| Okim6295::nuevo(reloj_okim)),
            okim6258: (como_okim6258.0 != 0)
                .then(|| Okim6258::nuevo(como_okim6258.0, como_okim6258.1)),
            como_okim6258,
            c352: (como_c352.0 != 0).then(|| C352::nuevo(como_c352.0, como_c352.1)),
            como_c352,
            ay: (reloj_ay != 0).then(|| (Ay::nuevo(), Remuestreo::nuevo(reloj_ay as f64 / 8.0))),
            gb: (reloj_gb != 0).then(|| GbApu::nuevo(reloj_gb)),
            nes2: dual_nes.then(|| apu_vgm(reloj_nes)),
            mem_nes2: if dual_nes {
                vec![0; 0x8000]
            } else {
                Vec::new()
            },
            nes: (reloj_nes != 0).then(|| apu_vgm(reloj_nes)),
            pokey: (reloj_pokey != 0).then(|| Pokey::nuevo(reloj_pokey)),
            psg6280: (reloj_psg6280 != 0).then(|| Psg6280::nuevo(reloj_psg6280)),
            ga20: (reloj_ga20 != 0).then(|| Ga20::nuevo(reloj_ga20)),
            k053260: (reloj_k053260 != 0).then(|| K053260::nuevo(reloj_k053260)),
            k054539: (reloj_k054539 != 0).then(|| K054539::nuevo(reloj_k054539)),
            c140: (!c219 && como_c140.0 != 0)
                .then(|| C140::nuevo(como_c140.0, bancos_c140(como_c140.1))),
            x1_010: (reloj_x1_010 != 0).then(|| X1_010::nuevo(reloj_x1_010)),
            upd7759: (reloj_upd7759 != 0).then(|| Upd7759::nuevo(reloj_upd7759)),
            multipcm: (reloj_multipcm != 0).then(|| MultiPcm::nuevo(reloj_multipcm)),
            pwm: (reloj_pwm != 0).then(|| Pwm::nuevo(reloj_pwm)),
            rf5c68: (reloj_rf5c68 != 0).then(|| Rf5c68::nuevo(reloj_rf5c68, ClaseRf::Rf5c68)),
            rf5c164: (reloj_rf5c164 != 0).then(|| Rf5c68::nuevo(reloj_rf5c164, ClaseRf::Rf5c164)),
            ram_rf: Vec::new(),
            scc: (reloj_scc != 0).then(|| Scc::nuevo(reloj_scc)),
            ym2612: (reloj_ym2612 != 0).then(|| Ym2612::nuevo(reloj_ym2612)),
            reloj_ym2612,
            ym2151: (reloj_ym2151 != 0).then(|| Ym2151::nuevo(reloj_ym2151)),
            ym2151_b: (reloj_ym2151 != 0 && u32_en(datos,0x30) & 0x4000_0000 != 0).then(|| Ym2151::nuevo(reloj_ym2151)),
            reloj_ym2151,
            ym2413: (reloj_ym2413 != 0).then(|| Ym2413::nuevo(reloj_ym2413)),
            reloj_ym2413,
            opn: relojes_opn
                .iter()
                .map(|(c, r)| {
                    let mut chip = Opn::nuevo(*c, *r);
                    let idx = match c {
                        Clase::Ym2203 => 1,
                        Clase::Ym2608 => 3,
                        Clase::Ym2610 => 5,
                    };
                    chip.gains = [gains[idx], gains[idx + 1]];
                    (*c, *r, chip)
                })
                .collect(),
            rom_opn: Vec::new(),
            opl: relojes_opl
                .iter()
                .map(|(c, r)| (*c, *r, Opl::nuevo(*c, *r)))
                .collect(),
            ymz280b: (reloj_ymz280b != 0).then(|| Ymz280b::nuevo(reloj_ymz280b)),
            reloj_ymz280b,
            segapcm: (reloj_segapcm != 0).then(|| SegaPcm::nuevo(reloj_segapcm, interfaz_segapcm)),
            reloj_segapcm,
            interfaz_segapcm,
            rom_segapcm: Vec::new(),
            muestras_ym: Vec::new(),
            pos_muestras: 0,
            bloques_vistos: Vec::new(),
            reloj_pokey,
            reloj_psg6280,
            reloj_ga20,
            reloj_k053260,
            reloj_k054539,
            como_c140,
            reloj_x1_010,
            reloj_upd7759,
            reloj_multipcm,
            reloj_scc,
            reloj_pwm,
            reloj_rf5c68,
            reloj_rf5c164,
            mem_nes: if reloj_nes != 0 {
                vec![0; 0x8000]
            } else {
                Vec::new()
            },
            reloj_sn: reloj,
            reloj_ay,
            reloj_gb,
            reloj_nes,
            espera: 0,
            acabada: false,
            ficha: Ficha {
                formato: format!(
                    "VGM {}.{:02x} ({}){}",
                    version >> 8,
                    version & 0xFF,
                    [
                        (reloj_ym2612, "YM2612"),
                        (reloj_ym2151, if u32_en(datos,0x30) & 0x4000_0000 != 0 {"YM2151 ×2"} else {"YM2151"}),
                        (reloj_ym2413, "YM2413"),
                        (reloj_ymz280b, "YMZ280B"),
                        (reloj_segapcm, "Sega PCM"),
                        (reloj_okim & 0x3FFF_FFFF, "MSM6295"),
                        (como_okim6258.0, "MSM6258"),
                        (como_c352.0, "C352")
                    ]
                    .into_iter()
                    .chain(relojes_opn.iter().map(|(c, r)| {
                        (
                            *r,
                            match c {
                                Clase::Ym2203 => "YM2203",
                                Clase::Ym2608 => "YM2608",
                                Clase::Ym2610 => "YM2610",
                            },
                        )
                    }))
                    .chain(relojes_opl.iter().map(|(c, r)| {
                        (
                            *r,
                            match c {
                                ClaseOpl::Ym3812 => "YM3812",
                                ClaseOpl::Ym3526 => "YM3526",
                                ClaseOpl::Y8950 => "Y8950",
                                ClaseOpl::Ymf262 => "YMF262",
                            },
                        )
                    }))
                    .chain([
                        (reloj, "SN76489"),
                        (reloj_ay, "AY-3-8910"),
                        (reloj_gb, "Game Boy"),
                        (reloj_nes, if dual_nes { "NES ×2" } else { "NES" }),
                        (reloj_pokey, "POKEY"),
                        (reloj_psg6280, "HuC6280"),
                        (reloj_scc, "K051649 (SCC)"),
                        (reloj_rf5c68, "RF5C68"),
                        (reloj_rf5c164, "RF5C164"),
                        (reloj_pwm, "PWM"),
                        (reloj_multipcm, "MultiPCM"),
                        (reloj_upd7759, "uPD7759"),
                        (reloj_k054539, "K054539"),
                        (reloj_k053260, "K053260"),
                        (como_c140.0, if c219 { "C219" } else { "C140" }),
                        (reloj_x1_010, "X1-010"),
                        (reloj_ga20, "GA20")
                    ])
                    .chain([(ws_hz, "WonderSwan"), (q as u32, "QSound")])
                    .chain(pide.iter().map(|n| (1, *n)))
                    .filter(|(r, _)| *r != 0)
                    .map(|(_, n)| n)
                    .collect::<Vec<_>>()
                    .join(" + "),
                    if !extras && !pide.is_empty() {
                        format!(" [parcial, sin {}]", pide.join(", "))
                    } else {
                        String::new()
                    }
                ),
                titulo: de(0),
                juego: de(2),
                sistema: de(4),
                autor: de(6),
                muestras: (muestras > 0).then_some(muestras),
                en_bucle: bucle.is_some(),
            },
        })
    }

    /// Ejecuta ordenes hasta la siguiente espera (o hasta el final).
    fn hasta_la_espera(&mut self) {
        while self.pos < self.datos.len() {
            let orden = self.datos[self.pos];
            self.pos += 1;
            if matches!(
                orden,
                0x32 | 0x40
                    ..=0x44
                        | 0x67
                        | 0xbd
                        | 0xbe
                        | 0xc4
                        | 0xc5
                        | 0xc7
                        | 0xc9
                        | 0xd0
                        | 0xd1
                        | 0xd4
                        | 0xd5
                        | 0xd6
            ) {
                if let Some(r) = &mut self.rack {
                    r.command(self.pos - 1);
                }
            }
            match orden {
                0xbc => {
                    if let (Some(b), Some(ws)) =
                        (self.datos.get(self.pos..self.pos + 2), &mut self.ws)
                    {
                        ws.write(b[0] as usize, b[1]);
                    }
                    self.pos += 2;
                }
                0xc6 => {
                    if let (Some(b), Some(ws)) =
                        (self.datos.get(self.pos..self.pos + 3), &mut self.ws)
                    {
                        ws.memory(u16::from_be_bytes([b[0], b[1]]) as usize, b[2]);
                    }
                    self.pos += 3;
                }
                0xd0 => self.pos += 3,
                0x64 => {
                    if let Some([op @ 0x62..=0x63, a, b]) = self.datos.get(self.pos..self.pos + 3) {
                        self.delays[(*op - 0x62) as usize] = u16::from_le_bytes([*a, *b]) as u64;
                    }
                    self.pos += 3;
                }
                0x50 => {
                    if let (Some(v), Some((chip, _))) = (self.datos.get(self.pos), self.sn.as_mut())
                    {
                        chip.escribir(*v);
                    }
                    self.pos += 1;
                }
                // El segundo SN76489.
                0x30 => {
                    if let (Some(v), Some(chip)) = (self.datos.get(self.pos), self.sn2.as_mut()) {
                        chip.escribir(*v);
                    }
                    self.pos += 1;
                }
                // El MSM6295: registro y valor (el bit 7 del registro es
                // para un segundo chip, que no se toca).
                0xB8 => {
                    if let (Some(rv), Some(chip)) =
                        (self.datos.get(self.pos..self.pos + 2), self.okim.as_mut())
                    {
                        if rv[0] & 0x80 == 0 {
                            chip.escribir(rv[0], rv[1]);
                        }
                    }
                    self.pos += 2;
                }
                // El MSM6258: registro y valor.
                0xB7 => {
                    if let (Some(rv), Some(chip)) = (
                        self.datos.get(self.pos..self.pos + 2),
                        self.okim6258.as_mut(),
                    ) {
                        if rv[0] & 0x80 == 0 {
                            chip.escribir(rv[0], rv[1]);
                        }
                    }
                    self.pos += 2;
                }
                // AY-3-8910: registro y valor. El bit 7 del registro es para
                // un segundo chip, que no se toca.
                0xA0 => {
                    if let (Some(rv), Some((chip, _))) =
                        (self.datos.get(self.pos..self.pos + 2), self.ay.as_mut())
                    {
                        if rv[0] & 0x80 == 0 {
                            chip.escribir(rv[0], rv[1]);
                        }
                    }
                    self.pos += 2;
                }
                0x61 => {
                    let n = self
                        .datos
                        .get(self.pos..self.pos + 2)
                        .map(|b| u16::from_le_bytes([b[0], b[1]]))
                        .unwrap_or(0);
                    self.pos += 2;
                    if n > 0 {
                        self.espera = n as u64;
                        return;
                    }
                }
                // El registro de estereo de la Game Gear.
                0x4F => {
                    if let (Some(v), Some((chip, _))) = (self.datos.get(self.pos), self.sn.as_mut())
                    {
                        chip.estereo = *v;
                    }
                    self.pos += 1;
                }
                0xB3 => {
                    if let (Some(rv), Some(chip)) =
                        (self.datos.get(self.pos..self.pos + 2), self.gb.as_mut())
                    {
                        if rv[0] & 0x80 == 0 {
                            chip.escribir(0xFF10 + rv[0] as u16, rv[1]);
                        }
                    }
                    self.pos += 2;
                }
                0x52 | 0x53 => {
                    if let (Some(rv), Some(chip)) =
                        (self.datos.get(self.pos..self.pos + 2), self.ym2612.as_mut())
                    {
                        chip.escribir(orden - 0x52, rv[0], rv[1]);
                    }
                    self.pos += 2;
                }
                0x51 => {
                    if let (Some(rv), Some(chip)) =
                        (self.datos.get(self.pos..self.pos + 2), self.ym2413.as_mut())
                    {
                        chip.escribir(rv[0], rv[1]);
                    }
                    self.pos += 2;
                }
                0x54 | 0xA4 => {
                    let target = if orden == 0x54 {&mut self.ym2151} else {&mut self.ym2151_b};
                    if let (Some(rv), Some(chip)) =
                        (self.datos.get(self.pos..self.pos + 2), target.as_mut())
                    {
                        chip.escribir(rv[0], rv[1]);
                    }
                    self.pos += 2;
                }
                // La familia OPN: el YM2203 (0x55), y las dos mitades del
                // YM2608 (0x56, 0x57) y del YM2610 (0x58, 0x59).
                0x55..=0x59 => {
                    let (clase, parte) = match orden {
                        0x55 => (Clase::Ym2203, 0),
                        0x56 | 0x57 => (Clase::Ym2608, orden - 0x56),
                        _ => (Clase::Ym2610, orden - 0x58),
                    };
                    if let (Some(rv), Some((_, _, chip))) = (
                        self.datos.get(self.pos..self.pos + 2),
                        self.opn.iter_mut().find(|(c, _, _)| *c == clase),
                    ) {
                        chip.escribir(parte, rv[0], rv[1]);
                    }
                    self.pos += 2;
                }
                // La familia OPL: YM3812 (0x5A), YM3526 (0x5B), Y8950 (0x5C).
                0x5A..=0x5C => {
                    let clase = [ClaseOpl::Ym3812, ClaseOpl::Ym3526, ClaseOpl::Y8950]
                        [(orden - 0x5A) as usize];
                    if let (Some(rv), Some((_, _, chip))) = (
                        self.datos.get(self.pos..self.pos + 2),
                        self.opl.iter_mut().find(|(c, _, _)| *c == clase),
                    ) {
                        chip.escribir(rv[0], rv[1]);
                    }
                    self.pos += 2;
                }
                // El YMZ280B: registro y valor.
                0x5D => {
                    if let (Some(rv), Some(chip)) = (
                        self.datos.get(self.pos..self.pos + 2),
                        self.ymz280b.as_mut(),
                    ) {
                        chip.escribir(0, rv[0]);
                        chip.escribir(1, rv[1]);
                    }
                    self.pos += 2;
                }
                // Las dos mitades del YMF262.
                0x5E | 0x5F => {
                    if let (Some(rv), Some((_, _, chip))) = (
                        self.datos.get(self.pos..self.pos + 2),
                        self.opl.iter_mut().find(|(c, _, _)| *c == ClaseOpl::Ymf262),
                    ) {
                        chip.escribir_en(orden - 0x5E, rv[0], rv[1]);
                    }
                    self.pos += 2;
                }
                // La memoria del Sega PCM: direccion (dos bytes) y valor.
                0xC0 => {
                    if let (Some(b), Some(chip)) = (
                        self.datos.get(self.pos..self.pos + 3),
                        self.segapcm.as_mut(),
                    ) {
                        // El bit alto de la direccion es para un segundo chip.
                        if b[1] & 0x80 == 0 {
                            chip.escribir(u16::from_le_bytes([b[0], b[1]]), b[2]);
                        }
                    }
                    self.pos += 3;
                }
                // El C352: direccion y valor, de 16 bits y con el byte alto
                // primero.
                0xE1 => {
                    if let (Some(b), Some(chip)) =
                        (self.datos.get(self.pos..self.pos + 4), self.c352.as_mut())
                    {
                        if b[0] & 0x80 == 0 {
                            chip.escribir(
                                u16::from_be_bytes([b[0], b[1]]),
                                u16::from_be_bytes([b[2], b[3]]),
                            );
                        }
                    }
                    self.pos += 4;
                }
                // Por donde se va en las muestras del YM2612.
                0xE0 => {
                    self.pos_muestras = u32_en(&self.datos, self.pos) as usize;
                    self.pos += 4;
                }
                // El PCM del Mega CD: registro y valor, el 0xB0 para el
                // RF5C68 y el 0xB1 para el RF5C164.
                0xB0 | 0xB1 => {
                    let cual = orden == 0xB1;
                    if let Some(rv) = self.datos.get(self.pos..self.pos + 2).map(|x| [x[0], x[1]]) {
                        let chip = if cual {
                            self.rf5c164.as_mut()
                        } else {
                            self.rf5c68.as_mut()
                        };
                        if let Some(chip) = chip {
                            chip.escribir(rv[0], rv[1]);
                        }
                    }
                    self.pos += 2;
                }
                // El PWM del 32X: el medio byte de arriba es el registro y
                // los doce de abajo el valor.
                0xB2 => {
                    if let (Some(rv), Some(chip)) =
                        (self.datos.get(self.pos..self.pos + 2), self.pwm.as_mut())
                    {
                        let reg = rv[0] >> 4;
                        let valor = (((rv[0] & 0x0F) as u16) << 8) | rv[1] as u16;
                        chip.escribir(reg, valor);
                    }
                    self.pos += 2;
                }
                // Un byte suelto en la RAM de un RF5C.
                0xC1 | 0xC2 => {
                    let cual = orden == 0xC2;
                    if let Some(rv) = self
                        .datos
                        .get(self.pos..self.pos + 3)
                        .map(|x| [x[0], x[1], x[2]])
                    {
                        let donde = u16::from_le_bytes([rv[0], rv[1]]);
                        let chip = if cual {
                            self.rf5c164.as_mut()
                        } else {
                            self.rf5c68.as_mut()
                        };
                        if let Some(chip) = chip {
                            chip.escribir_ram(donde, rv[2]);
                        }
                    }
                    self.pos += 3;
                }
                // El PSG de la PC Engine: registro y valor.
                0xB9 => {
                    if let (Some(rv), Some(chip)) = (
                        self.datos.get(self.pos..self.pos + 2),
                        self.psg6280.as_mut(),
                    ) {
                        chip.escribir(rv[0], rv[1]);
                    }
                    self.pos += 2;
                }
                // Los arcades de dos operandos: registro y valor.
                0xB5 | 0xB6 | 0xBA | 0xBF => {
                    if let Some(rv) = self.datos.get(self.pos..self.pos + 2) {
                        let (r, v) = (rv[0], rv[1]);
                        match orden {
                            0xB5 => {
                                // El MultiPCM habla por tres puertos: el 1
                                // elige la voz, el 2 el registro y el 0
                                // escribe. Con el bit 7 puesto es la forma
                                // corta: voz y registro en el mismo byte.
                                if let Some(chip) = self.multipcm.as_mut() {
                                    if r & 0x80 != 0 {
                                        chip.escribir(1, (r >> 3) & 0x1F);
                                        chip.escribir(2, r & 7);
                                        chip.escribir(0, v);
                                    } else {
                                        chip.escribir(r, v);
                                    }
                                }
                            }
                            0xB6 => {
                                if let Some(chip) = self.upd7759.as_mut() {
                                    if r & 0x80 == 0 {
                                        chip.escribir(r, v);
                                    }
                                }
                            }
                            0xBA => {
                                if let Some(chip) = self.k053260.as_mut() {
                                    if r & 0x80 == 0 {
                                        chip.escribir(r, v);
                                    }
                                }
                            }
                            _ => {
                                if let Some(chip) = self.ga20.as_mut() {
                                    if r & 0x80 == 0 {
                                        chip.escribir(r, v);
                                    }
                                }
                            }
                        }
                    }
                    self.pos += 2;
                }
                // El banco del MultiPCM: canal y donde empieza.
                0xC3 => {
                    if let (Some(d), Some(chip)) = (
                        self.datos.get(self.pos..self.pos + 3),
                        self.multipcm.as_mut(),
                    ) {
                        chip.banco(d[0], d[2]);
                    }
                    self.pos += 3;
                }
                // El X1-010: dos bytes con la direccion de su memoria y el
                // valor.
                0xC8 => {
                    if let (Some(d), Some(chip)) =
                        (self.datos.get(self.pos..self.pos + 3), self.x1_010.as_mut())
                    {
                        chip.escribir(u16::from_be_bytes([d[0], d[1]]), d[2]);
                    }
                    self.pos += 3;
                }
                // El K054539 y el C140: la direccion en dos bytes y el valor.
                0xD3 | 0xD4 => {
                    if let Some(d) = self.datos.get(self.pos..self.pos + 3) {
                        let dir = u16::from_be_bytes([d[0] & 0x7F, d[1]]);
                        if d[0] & 0x80 == 0 {
                            if orden == 0xD3 {
                                if let Some(chip) = self.k054539.as_mut() {
                                    chip.escribir(dir, d[2]);
                                }
                            } else if let Some(chip) = self.c140.as_mut() {
                                chip.escribir(dir, d[2]);
                            }
                        }
                    }
                    self.pos += 3;
                }
                // El SCC: puerto, registro y valor.
                0xD2 => {
                    if let (Some(rv), Some(chip)) =
                        (self.datos.get(self.pos..self.pos + 3), self.scc.as_mut())
                    {
                        chip.escribir(rv[0], rv[1], rv[2]);
                    }
                    self.pos += 3;
                }
                0xBB => {
                    if let (Some(rv), Some(chip)) =
                        (self.datos.get(self.pos..self.pos + 2), self.pokey.as_mut())
                    {
                        if rv[0] & 0x80 == 0 {
                            chip.escribir(rv[0], rv[1]);
                        }
                    }
                    self.pos += 2;
                }
                0xB4 => {
                    if let Some(&[port, value]) = self.datos.get(self.pos..self.pos + 2) {
                        let apu = if port & 0x80 != 0 {
                            &mut self.nes2
                        } else {
                            &mut self.nes
                        };
                        if let Some(chip) = apu {
                            let reg = port & 0x7f;
                            if reg < 0x20 {
                                chip.escribir(0x4000 + reg as u16, value);
                            }
                        }
                    }
                    self.pos += 2;
                }
                0x62 => {
                    self.espera = self.delays[0];
                    return;
                }
                0x63 => {
                    self.espera = self.delays[1];
                    return;
                }
                0x70..=0x7F => {
                    self.espera = (orden & 0x0F) as u64 + 1;
                    return;
                }
                // Esperas que acompanan a una muestra del YM2612.
                0x80..=0x8F => {
                    // La muestra siguiente, al conversor del YM2612.
                    if let Some(chip) = self.ym2612.as_mut() {
                        if let Some(m) = self.muestras_ym.get(self.pos_muestras) {
                            chip.escribir(0, 0x2A, *m);
                        }
                        self.pos_muestras += 1;
                    }
                    if orden & 0x0F != 0 {
                        self.espera = (orden & 0x0F) as u64;
                        return;
                    }
                }
                0x66 => {
                    // Fin de los datos. Aqui no se da la vuelta sola: quien
                    // toca decide si repite (`reiniciar` o `al_bucle`).
                    self.pos -= 1;
                    break;
                }
                // Un bloque de datos: 0x67 0x66 tipo, largo (4 bytes), datos.
                0x67 => {
                    let tipo = self.datos.get(self.pos + 1).copied().unwrap_or(0);
                    let largo = (u32_en(&self.datos, self.pos + 2) & 0x7FFF_FFFF) as usize;
                    // Las muestras de la NES: dos bytes con la direccion y
                    // lo que va en ella.
                    if tipo == 0x00 && self.ym2612.is_some() {
                        if let Some(b) = self.datos.get(self.pos + 6..self.pos + 6 + largo) {
                            // Al volver a empezar no se anaden otra vez.
                            if self.muestras_ym.len() < 64 << 20
                                && !self.bloques_vistos.contains(&self.pos)
                            {
                                self.bloques_vistos.push(self.pos);
                                self.muestras_ym.extend_from_slice(b);
                            }
                        }
                    }
                    // La ROM de muestras del Sega PCM: el largo total, desde
                    // donde va este trozo, y el trozo.
                    if tipo == 0x80 && largo >= 8 {
                        if let (Some(b), Some(chip)) = (
                            self.datos.get(self.pos + 6..self.pos + 6 + largo),
                            self.segapcm.as_mut(),
                        ) {
                            let (total, desde) = (u32_en(b, 0) as usize, u32_en(b, 4) as usize);
                            chip.cargar_rom(total, desde, &b[8..]);
                            let apunte = (total, desde, self.pos + 14, largo - 8);
                            if !self.rom_segapcm.contains(&apunte) {
                                self.rom_segapcm.push(apunte);
                            }
                        }
                    }
                    // Las ROM de muestras de los OPN: la del ADPCM-B del
                    // YM2608 (0x81) y las del ADPCM-A (0x82) y el ADPCM-B
                    // (0x83) del YM2610.
                    // La ROM del MSM6295.
                    if tipo == 0x8B && largo >= 8 && !self.bloques_vistos.contains(&self.pos) {
                        if let Some(b) = self.datos.get(self.pos + 6..self.pos + 6 + largo) {
                            let (total, desde) = (u32_en(b, 0) as usize, u32_en(b, 4) as usize);
                            self.bloques_vistos.push(self.pos);
                            if let Some(chip) = self.okim.as_mut() {
                                chip.cargar_rom(total, desde, &b[8..]);
                            }
                        }
                    }
                    // La RAM de los RF5C: dos bytes con por donde va y el
                    // trozo detras.
                    if (tipo == 0xC0 || tipo == 0xC1) && largo >= 2 {
                        if let Some(b) = self.datos.get(self.pos + 6..self.pos + 6 + largo) {
                            let desde = u16::from_le_bytes([b[0], b[1]]);
                            let es164 = tipo == 0xC1;
                            let chip = if es164 {
                                self.rf5c164.as_mut()
                            } else {
                                self.rf5c68.as_mut()
                            };
                            if let Some(chip) = chip {
                                chip.cargar_ram(desde, &b[2..]);
                            }
                            let apunte = (es164, desde, self.pos + 8, largo - 2);
                            if !self.ram_rf.contains(&apunte) {
                                self.ram_rf.push(apunte);
                            }
                        }
                    }
                    // Las ROM de muestras de los arcades: MultiPCM (0x89),
                    // uPD7759 (0x8A), K054539 (0x8C), C140 (0x8D), K053260
                    // (0x8E), X1-010 (0x91) y GA20 (0x93). Todas vienen
                    // igual: el largo total, desde donde va el trozo, y el
                    // trozo.
                    if matches!(tipo, 0x89 | 0x8A | 0x8C | 0x8D | 0x8E | 0x91 | 0x93) && largo >= 8
                    {
                        if let Some(b) = self
                            .datos
                            .get(self.pos + 6..self.pos + 6 + largo)
                            .map(|b| b.to_vec())
                        {
                            let (total, desde) = (u32_en(&b, 0) as usize, u32_en(&b, 4) as usize);
                            self.rom_arcade(tipo, total, desde, &b[8..]);
                            let apunte = (tipo, total, desde, self.pos + 14, largo - 8);
                            if !self.rom_opn.contains(&apunte) {
                                self.rom_opn.push(apunte);
                            }
                        }
                    }
                    // La ROM de muestras del C352.
                    if tipo == 0x92 && largo >= 8 {
                        if let (Some(b), Some(chip)) = (
                            self.datos.get(self.pos + 6..self.pos + 6 + largo),
                            self.c352.as_mut(),
                        ) {
                            let (total, desde) = (u32_en(b, 0) as usize, u32_en(b, 4) as usize);
                            chip.cargar_rom(total, desde, &b[8..]);
                            let apunte = (tipo, total, desde, self.pos + 14, largo - 8);
                            if !self.rom_opn.contains(&apunte) {
                                self.rom_opn.push(apunte);
                            }
                        }
                    }
                    // La ROM de muestras del YMZ280B.
                    if tipo == 0x86 && largo >= 8 {
                        if let (Some(b), Some(chip)) = (
                            self.datos.get(self.pos + 6..self.pos + 6 + largo),
                            self.ymz280b.as_mut(),
                        ) {
                            let (total, desde) = (u32_en(b, 0) as usize, u32_en(b, 4) as usize);
                            chip.cargar_rom(total, desde, &b[8..]);
                            let apunte = (tipo, total, desde, self.pos + 14, largo - 8);
                            if !self.rom_opn.contains(&apunte) {
                                self.rom_opn.push(apunte);
                            }
                        }
                    }
                    // La memoria de muestras del Y8950.
                    if tipo == 0x88 && largo >= 8 {
                        if let (Some(b), Some((_, _, chip))) = (
                            self.datos.get(self.pos + 6..self.pos + 6 + largo),
                            self.opl.iter_mut().find(|(c, _, _)| *c == ClaseOpl::Y8950),
                        ) {
                            let (total, desde) = (u32_en(b, 0) as usize, u32_en(b, 4) as usize);
                            chip.cargar_rom(total, desde, &b[8..]);
                            let apunte = (tipo, total, desde, self.pos + 14, largo - 8);
                            if !self.rom_opn.contains(&apunte) {
                                self.rom_opn.push(apunte);
                            }
                        }
                    }
                    if (0x81..=0x83).contains(&tipo) && largo >= 8 {
                        let clase = if tipo == 0x81 {
                            Clase::Ym2608
                        } else {
                            Clase::Ym2610
                        };
                        if let (Some(b), Some((_, _, chip))) = (
                            self.datos.get(self.pos + 6..self.pos + 6 + largo),
                            self.opn.iter_mut().find(|(c, _, _)| *c == clase),
                        ) {
                            let (total, desde) = (u32_en(b, 0) as usize, u32_en(b, 4) as usize);
                            chip.cargar_rom(tipo != 0x82, total, desde, &b[8..]);
                            let apunte = (tipo, total, desde, self.pos + 14, largo - 8);
                            if !self.rom_opn.contains(&apunte) {
                                self.rom_opn.push(apunte);
                            }
                        }
                    }
                    if tipo == 0xC2 && largo >= 2 && !self.mem_nes.is_empty() {
                        let ram = if u32_en(&self.datos, self.pos + 2) >> 31 != 0 {
                            &mut self.mem_nes2
                        } else {
                            &mut self.mem_nes
                        };
                        if let Some(b) = self.datos.get(self.pos + 6..self.pos + 6 + largo) {
                            let dir = u16::from_le_bytes([b[0], b[1]]) as usize;
                            for (i, v) in b[2..].iter().enumerate() {
                                if let Some(hueco) =
                                    (dir + i).checked_sub(0x8000).and_then(|p| ram.get_mut(p))
                                {
                                    *hueco = *v;
                                }
                            }
                        }
                    }
                    self.pos += 6 + largo;
                }
                otra => self.pos += operandos(otra),
            }
        }
        self.acabada = true;
    }

    /// Reparte un bloque de ROM de los arcades al chip al que va.
    fn rom_arcade(&mut self, tipo: u8, total: usize, desde: usize, datos: &[u8]) {
        match tipo {
            0x89 => {
                if let Some(chip) = self.multipcm.as_mut() {
                    chip.cargar_rom(total, desde, datos);
                }
            }
            0x8A => {
                if let Some(chip) = self.upd7759.as_mut() {
                    chip.cargar_rom(total, desde, datos);
                }
            }
            0x8C => {
                if let Some(chip) = self.k054539.as_mut() {
                    chip.cargar_rom(total, desde, datos);
                }
            }
            0x8D => {
                if let Some(chip) = self.c140.as_mut() {
                    chip.cargar_rom(total, desde, datos);
                }
            }
            0x8E => {
                if let Some(chip) = self.k053260.as_mut() {
                    chip.cargar_rom(total, desde, datos);
                }
            }
            0x91 => {
                if let Some(chip) = self.x1_010.as_mut() {
                    chip.cargar_rom(total, desde, datos);
                }
            }
            _ => {
                if let Some(chip) = self.ga20.as_mut() {
                    chip.cargar_rom(total, desde, datos);
                }
            }
        }
    }
}

impl Cancion for Vgm {
    fn elegir(&mut self, n: u32) {
        if n == 0 {
            self.reiniciar();
        }
    }
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let mut hechos = 0;
        while hechos < pares {
            if self.rack.is_some()
                && self.bucle.is_none()
                && self.ficha.muestras.is_some_and(|t| self.rack_time >= t)
            {
                break;
            }
            if self.espera == 0 {
                if self.acabada {
                    break;
                }
                self.hasta_la_espera();
                if self.espera == 0 {
                    continue;
                }
            }
            // Una muestra de salida: los pasos de cada chip que le tocan.
            let (mut izq, mut der) = (0.0, 0.0);
            if let Some((chip, rem)) = self.sn.as_mut() {
                let (l, r) = loop {
                    chip.paso();
                    let (mut l, mut r) = chip.lados();
                    if let Some(otro) = self.sn2.as_mut() {
                        otro.paso();
                        if self.t6w28 {
                            // Los tonos son del primero y el ruido del
                            // segundo; el volumen de la izquierda lo pone el
                            // primero y el de la derecha, el segundo.
                            (l, r) = (0.0, 0.0);
                            for c in 0..4 {
                                let arriba = if c < 3 {
                                    chip.arriba(c)
                                } else {
                                    otro.arriba(3)
                                };
                                if arriba {
                                    l += chip.volumen(c) / 4.0;
                                    r += otro.volumen(c) / 4.0;
                                }
                            }
                        } else {
                            let (l2, r2) = otro.lados();
                            l += l2;
                            r += r2;
                        }
                    }
                    if let Some(m) = rem.paso(l, r) {
                        break m;
                    }
                };
                izq += l;
                der += r;
            }
            if let Some(chip) = self.okim.as_mut() {
                let m = chip.muestra(HZ as f64);
                izq += m;
                der += m;
            }
            if let Some(chip) = self.okim6258.as_mut() {
                let (l, r) = chip.muestra(HZ as f64);
                izq += l;
                der += r;
            }
            if let Some((chip, rem)) = self.ay.as_mut() {
                loop {
                    let [a, b, c] = chip.paso();
                    let mono = (a + b + c) / 3.;
                    let (l, r) = if self.ay_stereo {
                        ((a + b) * 0.5, (c + b) * 0.5)
                    } else {
                        (mono, mono)
                    };
                    if let Some((x, y)) = rem.paso(l, r) {
                        izq += x * self.ay_gain;
                        der += y * self.ay_gain;
                        break;
                    }
                }
            }
            if let Some(chip) = self.gb.as_mut() {
                let (l, r) = chip.muestra();
                izq += l;
                der += r;
            }
            let gain = if self.nes2.is_some() { 0.5 } else { 1.0 };
            for (apu, mem) in [
                (&mut self.nes, &self.mem_nes),
                (&mut self.nes2, &self.mem_nes2),
            ] {
                let Some(chip) = apu else { continue };
                let m = chip.muestra(&mut |dir| {
                    mem.get((dir as usize).wrapping_sub(0x8000))
                        .copied()
                        .unwrap_or(0)
                });
                izq += m * gain;
                der += m * gain;
            }
            if let Some(chip) = self.ym2612.as_mut() {
                let (l, r) = chip.muestra();
                izq += l;
                der += r;
            }
            for chip in [&mut self.ym2151, &mut self.ym2151_b].into_iter().flatten() {
                let (l, r) = chip.muestra();
                izq += l;
                der += r;
            }
            if let Some(chip) = self.ym2413.as_mut() {
                let m = chip.muestra();
                izq += m;
                der += m;
            }
            for (_, _, chip) in self.opn.iter_mut() {
                let (l, r) = chip.muestra();
                izq += l;
                der += r;
            }
            for (_, _, chip) in self.opl.iter_mut() {
                let (l, r) = chip.muestra_estereo();
                izq += l;
                der += r;
            }
            if let Some(chip) = self.ymz280b.as_mut() {
                let (l, r) = chip.muestra();
                izq += l;
                der += r;
            }
            if let Some(chip) = self.c352.as_mut() {
                let (l, r) = chip.muestra();
                izq += l;
                der += r;
            }
            if let Some(chip) = self.segapcm.as_mut() {
                let (l, r) = chip.muestra();
                izq += l;
                der += r;
            }
            if let Some(chip) = self.pokey.as_mut() {
                let m = chip.muestra();
                izq += m;
                der += m;
            }
            if let Some(chip) = self.psg6280.as_mut() {
                let (l, r) = chip.muestra();
                izq += l;
                der += r;
            }
            if let Some(chip) = self.scc.as_mut() {
                let m = chip.muestra();
                izq += m;
                der += m;
            }
            // Los arcades, todos con sus dos lados.
            for (l, r) in [
                self.ga20.as_mut().map(|c| c.muestra()),
                self.k053260.as_mut().map(|c| c.muestra()),
                self.k054539.as_mut().map(|c| c.muestra()),
                self.c140.as_mut().map(|c| c.muestra()),
                self.x1_010.as_mut().map(|c| c.muestra()),
                self.upd7759.as_mut().map(|c| c.muestra()),
                self.multipcm.as_mut().map(|c| c.muestra()),
            ]
            .into_iter()
            .flatten()
            {
                izq += l;
                der += r;
            }
            for chip in [self.rf5c68.as_mut(), self.rf5c164.as_mut()]
                .into_iter()
                .flatten()
            {
                let (l, r) = chip.muestra();
                izq += l;
                der += r;
            }
            if let Some(chip) = self.pwm.as_mut() {
                let (l, r) = chip.muestra();
                izq += l;
                der += r;
            }
            if self.okim.is_some() {
                // Las voces del MSM6295 llenan ellas solas toda la escala:
                // sumadas a lo demas se salen (en VGMPlay recortan). Se
                // baja todo, a la proporcion con que lo mezcla la placa.
                izq *= 0.6;
                der *= 0.6;
            }
            if let Some(r) = &mut self.rack {
                let Some((l, r)) = r.sample(self.espera) else {
                    self.acabada = true;
                    break;
                };
                izq += l;
                der += r;
            }
            if let Some(ws) = &mut self.ws {
                let (l, r) = ws.sample();
                izq += l;
                der += r;
            }
            izq *= self.ganancia_vgm;
            der *= self.ganancia_vgm;
            if self.c140.is_some() {
                // Dejar margen para las 24 voces PCM y la FM. Mantener el
                // balance estéreo si un pico supera el 90% de la escala.
                let pico = izq.abs().max(der.abs()) * 0.6;
                let ganancia = if pico > 0.9 {
                    0.6 * (0.9 + 0.1 * ((pico - 0.9) * 10.0).tanh()) / pico
                } else {
                    0.6
                };
                izq *= ganancia;
                der *= ganancia;
            }
            salida[hechos * 2] = a_i16(izq);
            salida[hechos * 2 + 1] = a_i16(der);
            self.rack_time += 1;
            hechos += 1;
            self.espera -= 1;
        }
        hechos
    }

    fn vuelta_muestras(&self) -> Option<u64> {
        self.muestras_vuelta
    }

    fn al_bucle(&mut self) -> bool {
        match self.bucle {
            Some(p) => {
                self.pos = p;
                self.acabada = false;
                self.espera = 0;
                true
            }
            None => false,
        }
    }

    fn reiniciar(&mut self) {
        self.pos = self.inicio;
        self.rack_time = 0;
        self.delays = [735, 882];
        if let Some(ws) = &mut self.ws {
            *ws = crate::ws::Ws::new(ws.hz);
        }
        if self.rack.is_some() {
            match crate::arcade::Rack::open(&self.datos) {
                Ok(r) => self.rack = Some(r),
                Err(e) => {
                    crate::warn!("vgm", "{e}");
                    self.acabada = true;
                    self.espera = 0;
                    return;
                }
            }
        }
        if self.sn.is_some() {
            self.sn = Some((
                Sn76489::con(self.sn_como.0, self.sn_como.1, self.sn_como.2),
                Remuestreo::nuevo(self.reloj_sn as f64 / 16.0),
            ));
            if self.sn2.is_some() {
                self.sn2 = Some(Sn76489::con(self.sn_como.0, self.sn_como.1, self.sn_como.2));
            }
        }
        if let Some(chip) = self.okim.as_mut() {
            chip.reiniciar();
        }
        if self.okim6258.is_some() {
            self.okim6258 = Some(Okim6258::nuevo(self.como_okim6258.0, self.como_okim6258.1));
        }
        if self.ay.is_some() {
            self.ay = Some((Ay::nuevo(), Remuestreo::nuevo(self.reloj_ay as f64 / 8.0)));
        }
        if self.gb.is_some() {
            self.gb = Some(GbApu::nuevo(self.reloj_gb));
        }
        if self.nes.is_some() {
            self.nes = Some(apu_vgm(self.reloj_nes));
            self.mem_nes.fill(0);
            if self.nes2.is_some() {
                self.nes2 = Some(apu_vgm(self.reloj_nes));
                self.mem_nes2.fill(0);
            }
        }
        if self.pwm.is_some() {
            self.pwm = Some(Pwm::nuevo(self.reloj_pwm));
        }
        if self.rf5c68.is_some() || self.rf5c164.is_some() {
            if self.rf5c68.is_some() {
                self.rf5c68 = Some(Rf5c68::nuevo(self.reloj_rf5c68, ClaseRf::Rf5c68));
            }
            if self.rf5c164.is_some() {
                self.rf5c164 = Some(Rf5c68::nuevo(self.reloj_rf5c164, ClaseRf::Rf5c164));
            }
            // Y se vuelve a meter la RAM que traian los bloques de datos.
            for (es164, desde, en, largo) in self.ram_rf.clone() {
                if let Some(b) = self.datos.get(en..en + largo) {
                    let chip = if es164 {
                        self.rf5c164.as_mut()
                    } else {
                        self.rf5c68.as_mut()
                    };
                    if let Some(chip) = chip {
                        chip.cargar_ram(desde, b);
                    }
                }
            }
        }
        if self.psg6280.is_some() {
            self.psg6280 = Some(Psg6280::nuevo(self.reloj_psg6280));
        }
        // Los arcades: cada uno se hace de nuevo y se le vuelve a dar su ROM.
        if self.ga20.is_some() {
            self.ga20 = Some(Ga20::nuevo(self.reloj_ga20));
        }
        if self.k053260.is_some() {
            self.k053260 = Some(K053260::nuevo(self.reloj_k053260));
        }
        if self.k054539.is_some() {
            self.k054539 = Some(K054539::nuevo(self.reloj_k054539));
        }
        if self.c140.is_some() {
            self.c140 = Some(C140::nuevo(self.como_c140.0, bancos_c140(self.como_c140.1)));
        }
        if self.x1_010.is_some() {
            self.x1_010 = Some(X1_010::nuevo(self.reloj_x1_010));
        }
        if self.upd7759.is_some() {
            self.upd7759 = Some(Upd7759::nuevo(self.reloj_upd7759));
        }
        if self.multipcm.is_some() {
            self.multipcm = Some(MultiPcm::nuevo(self.reloj_multipcm));
        }
        for (tipo, total, desde, donde, largo) in self.rom_opn.clone() {
            if matches!(tipo, 0x89 | 0x8A | 0x8C | 0x8D | 0x8E | 0x91 | 0x93) {
                if let Some(b) = self.datos.get(donde..donde + largo).map(|b| b.to_vec()) {
                    self.rom_arcade(tipo, total, desde, &b);
                }
            }
        }
        if self.scc.is_some() {
            self.scc = Some(Scc::nuevo(self.reloj_scc));
        }
        if self.pokey.is_some() {
            self.pokey = Some(Pokey::nuevo(self.reloj_pokey));
        }
        if self.ym2612.is_some() {
            self.ym2612 = Some(Ym2612::nuevo(self.reloj_ym2612));
        }
        if self.ym2151_b.is_some() {self.ym2151_b=Some(Ym2151::nuevo(self.reloj_ym2151));}
        if self.ym2151.is_some() {
            self.ym2151 = Some(Ym2151::nuevo(self.reloj_ym2151));
        }
        if self.ym2413.is_some() {
            self.ym2413 = Some(Ym2413::nuevo(self.reloj_ym2413));
        }
        if self.c352.is_some() {
            let mut chip = C352::nuevo(self.como_c352.0, self.como_c352.1);
            for (tipo, total, desde, donde, largo) in &self.rom_opn {
                if let (0x92, Some(b)) = (*tipo, self.datos.get(*donde..*donde + *largo)) {
                    chip.cargar_rom(*total, *desde, b);
                }
            }
            self.c352 = Some(chip);
        }
        if self.ymz280b.is_some() {
            let mut chip = Ymz280b::nuevo(self.reloj_ymz280b);
            for (tipo, total, desde, donde, largo) in &self.rom_opn {
                if let (0x86, Some(b)) = (*tipo, self.datos.get(*donde..*donde + *largo)) {
                    chip.cargar_rom(*total, *desde, b);
                }
            }
            self.ymz280b = Some(chip);
        }
        for (clase, reloj, chip) in self.opl.iter_mut() {
            *chip = Opl::nuevo(*clase, *reloj);
            for (tipo, total, desde, donde, largo) in &self.rom_opn {
                if let (0x88, Some(b)) = (*tipo, self.datos.get(*donde..*donde + *largo)) {
                    chip.cargar_rom(*total, *desde, b);
                }
            }
        }
        for (clase, reloj, chip) in self.opn.iter_mut() {
            let gains = chip.gains;
            *chip = Opn::nuevo(*clase, *reloj);
            chip.gains = gains;
            for (tipo, total, desde, donde, largo) in &self.rom_opn {
                let suya = if *tipo == 0x81 {
                    Clase::Ym2608
                } else {
                    Clase::Ym2610
                };
                if let (true, true, Some(b)) = (
                    (0x81..=0x83).contains(tipo),
                    suya == *clase,
                    self.datos.get(*donde..*donde + *largo),
                ) {
                    chip.cargar_rom(*tipo != 0x82, *total, *desde, b);
                }
            }
        }
        if self.segapcm.is_some() {
            // El chip nuevo, con la ROM que ya se habia cargado.
            let mut chip = SegaPcm::nuevo(self.reloj_segapcm, self.interfaz_segapcm);
            for (total, desde, donde, largo) in &self.rom_segapcm {
                if let Some(b) = self.datos.get(*donde..*donde + *largo) {
                    chip.cargar_rom(*total, *desde, b);
                }
            }
            self.segapcm = Some(chip);
        }
        self.pos_muestras = 0;
        self.espera = 0;
        self.acabada = false;
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;
    use crate::pruebas_comunes::frecuencia;

    /// Un VGM 1.50 con SN76489 a 3579545 Hz y las ordenes que se le den.
    pub fn vgm(ordenes: &[u8], muestras: u32, etiquetas: Option<&[&str]>) -> Vec<u8> {
        let mut d = vec![0u8; 0x40];
        d[..4].copy_from_slice(b"Vgm ");
        d[0x08..0x0C].copy_from_slice(&0x150u32.to_le_bytes());
        d[0x0C..0x10].copy_from_slice(&3_579_545u32.to_le_bytes());
        d[0x18..0x1C].copy_from_slice(&muestras.to_le_bytes());
        d[0x34..0x38].copy_from_slice(&0x0Cu32.to_le_bytes());
        d.extend_from_slice(ordenes);
        if let Some(e) = etiquetas {
            let rel = (d.len() - 0x14) as u32;
            d[0x14..0x18].copy_from_slice(&rel.to_le_bytes());
            let mut cuerpo = Vec::new();
            for t in e {
                for u in t.encode_utf16() {
                    cuerpo.extend_from_slice(&u.to_le_bytes());
                }
                cuerpo.extend_from_slice(&[0, 0]);
            }
            d.extend_from_slice(b"Gd3 ");
            d.extend_from_slice(&0x100u32.to_le_bytes());
            d.extend_from_slice(&(cuerpo.len() as u32).to_le_bytes());
            d.extend_from_slice(&cuerpo);
        }
        let fin = (d.len() - 4) as u32;
        d[0x04..0x08].copy_from_slice(&fin.to_le_bytes());
        d
    }

    #[test]
    fn un_la_de_un_segundo_con_sus_etiquetas() {
        // Tono 254 (440,4 Hz) a todo volumen, 60 esperas de 735 muestras
        // (un segundo), con ordenes de otros chips por medio que se saltan.
        let mut o = vec![0x50, 0x80 | 14, 0x50, 15, 0x50, 0x90];
        o.extend_from_slice(&[0x52, 0x2A, 0x80, 0x4F, 0xFF, 0xE0, 1, 2, 3, 4]);
        o.extend_from_slice(&[0x67, 0x66, 0x00, 3, 0, 0, 0, 9, 9, 9]);
        o.extend(std::iter::repeat(0x62).take(60));
        o.push(0x66);
        let d = vgm(
            &o,
            44100,
            Some(&[
                "Tema de prueba",
                "",
                "Juego de prueba",
                "",
                "Sega Master System",
                "",
                "Ella",
                "",
                "1990",
                "yo",
                "",
            ]),
        );
        let mut c = Vgm::abrir(&d).unwrap();
        let f = c.ficha().clone();
        assert_eq!(f.formato, "VGM 1.50 (SN76489)");
        assert_eq!(
            (
                f.titulo.as_str(),
                f.juego.as_str(),
                f.sistema.as_str(),
                f.autor.as_str()
            ),
            (
                "Tema de prueba",
                "Juego de prueba",
                "Sega Master System",
                "Ella"
            )
        );
        assert_eq!(f.muestras, Some(44100));
        assert!(!f.en_bucle);
        let mut s = vec![0i16; HZ as usize * 2 + 4000];
        let n = c.tocar(&mut s);
        assert_eq!(n, 44100, "60 esperas de 735 muestras son un segundo justo");
        let hz = frecuencia(&s[..n * 2], 0);
        assert!((hz - 440.4).abs() < 1.5, "{hz} Hz");
        c.reiniciar();
        let mut otra = vec![0i16; s.len()];
        assert_eq!(c.tocar(&mut otra), n);
        assert!(otra == s, "la segunda vez no suena igual");
    }

    #[test]
    fn un_vgm_de_msx_suena_con_el_ay_y_comprimido_tambien() {
        // VGM 1.51 con cabecera larga: sin SN76489 y con un AY a 1789772 Hz
        // (MSX). Periodo 254: 1789772 / (16 x 254) = 440,4 Hz.
        let mut d = vec![0u8; 0x80];
        d[..4].copy_from_slice(b"Vgm ");
        d[0x08..0x0C].copy_from_slice(&0x151u32.to_le_bytes());
        d[0x18..0x1C].copy_from_slice(&22050u32.to_le_bytes());
        d[0x34..0x38].copy_from_slice(&0x4Cu32.to_le_bytes());
        d[0x74..0x78].copy_from_slice(&1_789_772u32.to_le_bytes());
        d.extend_from_slice(&[0xA0, 0, 254, 0xA0, 1, 0, 0xA0, 7, 0xFE, 0xA0, 8, 15]);
        // Una escritura al segundo chip, que no existe: no cambia nada.
        d.extend_from_slice(&[0xA0, 0x80, 10]);
        d.extend_from_slice(&[0x61, 0x22, 0x56, 0x66]);
        let mut c = Vgm::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "VGM 1.51 (AY-3-8910)");
        let mut s = vec![0i16; 60000];
        let n = c.tocar(&mut s);
        assert_eq!(n, 22050);
        let hz = frecuencia(&s[..n * 2], 0);
        assert!((hz - 440.4).abs() < 2.5, "{hz} Hz");

        // El mismo fichero dentro de un gzip sin comprimir (bloque
        // almacenado), con nombre de fichero en la cabecera.
        let mut z = vec![0x1f, 0x8b, 8, 0x08, 0, 0, 0, 0, 0, 3];
        z.extend_from_slice(b"msx.vgm\0");
        z.push(1);
        z.extend_from_slice(&(d.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(d.len() as u16)).to_le_bytes());
        z.extend_from_slice(&d);
        z.extend_from_slice(&crate::inflate::crc32(&d).to_le_bytes());
        z.extend_from_slice(&(d.len() as u32).to_le_bytes());
        let mut c = crate::abrir(&z).unwrap();
        assert_eq!(c.ficha().formato, "VGM 1.51 (AY-3-8910)");
        let mut otra = vec![0i16; 60000];
        assert_eq!(c.tocar(&mut otra), 22050);
        assert!(otra == s);
        // Con la suma de comprobacion cambiada, se dice que esta roto.
        let l = z.len();
        z[l - 8] ^= 1;
        assert!(matches!(crate::abrir(&z), Err(Fallo::Roto(_))));
    }

    /// Un VGM 1.61 (cabecera de 0x100) con los relojes que se le den.
    fn vgm161(gb: u32, nes: u32, ordenes: &[u8]) -> Vec<u8> {
        let mut d = vec![0u8; 0x100];
        d[..4].copy_from_slice(b"Vgm ");
        d[0x08..0x0C].copy_from_slice(&0x161u32.to_le_bytes());
        d[0x18..0x1C].copy_from_slice(&44100u32.to_le_bytes());
        d[0x34..0x38].copy_from_slice(&0xCCu32.to_le_bytes());
        d[0x80..0x84].copy_from_slice(&gb.to_le_bytes());
        d[0x84..0x88].copy_from_slice(&nes.to_le_bytes());
        d.extend_from_slice(ordenes);
        d.extend_from_slice(&[0x61, 0x44, 0xAC, 0x66]);
        d
    }

    #[test]
    fn nes_vgm_sin_escritura_inicial_y_reinicio() {
        let d = vgm161(0, 1_789_772, &[0xb4, 8, 255, 0xb4, 10, 126, 0xb4, 11, 0]);
        let mut c = Vgm::abrir(&d).unwrap();
        let mut s = vec![0; 88200];
        for _ in 0..2 {
            assert_eq!(c.tocar(&mut s), 44100);
            assert!((frecuencia(&s[2000..], 0) - 440.4).abs() < 2.5);
            c.reiniciar();
        }
    }

    #[test]
    fn nes_doble_registros_y_memoria_independientes() {
        let d = vgm161(
            0,
            0x40000000 | 1_789_772,
            &[
                0x67, 0x66, 0xc2, 3, 0, 0, 0, 0, 0xc0, 0x12, 0x67, 0x66, 0xc2, 3, 0, 0, 0x80, 0,
                0xc0, 0x34, 0xb4, 0x88, 255, 0xb4, 0x8a, 126, 0xb4, 0x8b, 0, 0xb4, 0x15, 0,
            ],
        );
        let mut c = Vgm::abrir(&d).unwrap();
        let mut buf = vec![0; 88200];
        for _ in 0..2 {
            assert_eq!(c.tocar(&mut buf), 44100);
            assert!((frecuencia(&buf[2000..], 0) - 440.4).abs() < 2.5);
            assert_eq!(c.mem_nes[0x4000], 0x12);
            assert_eq!(c.mem_nes2[0x4000], 0x34);
            c.reiniciar();
        }
    }

    #[test]
    fn c140_reloj_antiguo_y_actual() {
        for (raw, expected) in [
            (21390u32, 12288000),
            (22050, 12700800),
            (12288000, 12288000),
        ] {
            let mut d = vgm161(0, 0, &[]);
            d[0xa8..0xac].copy_from_slice(&raw.to_le_bytes());
            assert_eq!(Vgm::abrir(&d).unwrap().como_c140.0, expected);
        }
    }

    #[test]
    fn los_vgm_de_game_boy_y_de_nes() {
        // Game Boy: la cuadrada del canal 2 a 439,8 Hz (x = 1750).
        let d = vgm161(
            4_194_304,
            0,
            &[
                0xB3, 0x16, 0x80, 0xB3, 0x15, 0xFF, 0xB3, 0x14, 0x77, 0xB3, 0x07, 0xF0, 0xB3, 0x08,
                0xD6, 0xB3, 0x09, 0x86,
            ],
        );
        let mut c = Vgm::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "VGM 1.61 (Game Boy)");
        let mut s = vec![0i16; 100_000];
        let n = c.tocar(&mut s);
        assert_eq!(n, 44100);
        let hz = frecuencia(&s[..n * 2], 0);
        assert!((hz - 439.8).abs() < 2.5, "{hz} Hz");
        // NES: el triangulo a 440,4 Hz (t = 126), y un bloque de muestras
        // que acaba en la memoria del canal DMC.
        let mut o = vec![0x67, 0x66, 0xC2, 5, 0, 0, 0, 0x00, 0xC0, 0xAA, 0xBB, 0xCC];
        o.extend_from_slice(&[
            0xB4, 0x15, 0x04, 0xB4, 0x08, 0xFF, 0xB4, 0x0A, 126, 0xB4, 0x0B, 0x00,
        ]);
        let d = vgm161(0, 1_789_772, &o);
        let mut c = Vgm::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "VGM 1.61 (NES)");
        let n = c.tocar(&mut s);
        assert_eq!(n, 44100);
        assert_eq!(&c.mem_nes[0x4000..0x4003], &[0xAA, 0xBB, 0xCC]);
        let hz = frecuencia(&s[2000..n * 2], 0);
        assert!((hz - 440.4).abs() < 2.5, "{hz} Hz");
        // Game Gear: el canal 0 solo a la derecha.
        let d = vgm(
            &[
                0x4F, 0x01, 0x50, 0x8E, 0x50, 0x0F, 0x50, 0x90, 0x61, 0x10, 0x27, 0x66,
            ],
            10000,
            None,
        );
        let mut c = Vgm::abrir(&d).unwrap();
        let n = c.tocar(&mut s);
        assert_eq!(n, 10000);
        assert!(
            s[..n * 2].chunks_exact(2).all(|p| p[0] == 0)
                && s[..n * 2].chunks_exact(2).any(|p| p[1] > 1000)
        );
        // Mega Drive: un seno de 440 Hz en el YM2612, y una muestra mandada
        // al conversor desde un bloque de datos.
        let mut o = vec![0x67, 0x66, 0x00, 2, 0, 0, 0, 0xFF, 0xFF];
        for (r, v) in [
            (0xB0u8, 0x07u8),
            (0xB4, 0xC0),
            (0x40, 0x7F),
            (0x44, 0x7F),
            (0x48, 0x7F),
            (0x3C, 0x01),
            (0x4C, 0x00),
            (0x5C, 0x1F),
            (0x8C, 0x0F),
            (0xA4, 0x24),
            (0xA0, 0x3B),
            (0x28, 0xF0),
        ] {
            o.extend_from_slice(&[0x52, r, v]);
        }
        let mut d = vgm(&o, 44100, None);
        d[0x0C..0x10].copy_from_slice(&0u32.to_le_bytes());
        d[0x2C..0x30].copy_from_slice(&7_670_453u32.to_le_bytes());
        d.extend_from_slice(&[
            0x61, 0x44, 0xAC, 0x53, 0xB6, 0x80, 0x52, 0x2B, 0x80, 0xE0, 0, 0, 0, 0, 0x8F, 0x66,
        ]);
        let mut c = Vgm::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "VGM 1.50 (YM2612)");
        let n = c.tocar(&mut s);
        assert_eq!(n, 44100 + 15);
        let hz = frecuencia(&s[..88200], 0);
        assert!((hz - 440.1).abs() < 2.0, "{hz} Hz");
        // Los ultimos 15 llevan, ademas, la muestra 0xFF en el canal 6.
        assert_eq!(c.muestras_ym, [0xFF, 0xFF]);
        assert_eq!(c.pos_muestras, 1);
        // Una placa de Sega (la de Out Run): un seno de 440 Hz x 4/3,58 en
        // el YM2151 por la izquierda y una onda cuadrada de 244 Hz en el
        // Sega PCM por la derecha, con su ROM en un bloque de datos.
        let mut rom = vec![0x80u8; 0x300];
        for (i, b) in rom.iter_mut().enumerate().skip(0x100) {
            *b = if (i / 32) % 2 == 0 { 0xC0 } else { 0x40 };
        }
        let mut o = vec![0x67, 0x66, 0x80];
        o.extend_from_slice(&(rom.len() as u32 + 8).to_le_bytes());
        o.extend_from_slice(&0x80000u32.to_le_bytes());
        o.extend_from_slice(&0u32.to_le_bytes());
        o.extend_from_slice(&rom);
        for (r, v) in [
            (0x20u8, 0x47u8),
            (0x28, 0x4A),
            (0x40, 0x01),
            (0x48, 0x01),
            (0x50, 0x01),
            (0x58, 0x01),
            (0x60, 0x7F),
            (0x68, 0x7F),
            (0x70, 0x7F),
            (0x78, 0x00),
            (0x98, 0x1F),
            (0xF8, 0x0F),
            (0x08, 0x78),
        ] {
            o.extend_from_slice(&[0x54, r, v]);
        }
        for (r, v) in [
            (0x02u8, 0x00u8),
            (0x03, 0x7F),
            (0x04, 0x00),
            (0x05, 0x01),
            (0x06, 0x02),
            (0x07, 0x80),
            (0x84, 0x00),
            (0x85, 0x01),
            (0x86, 0x00),
        ] {
            o.extend_from_slice(&[0xC0, r, 0x00, v]);
        }
        o.extend_from_slice(&[0x61, 0x44, 0xAC, 0x66]);
        let mut d = vgm(&o, 44100, None);
        d[0x08..0x0C].copy_from_slice(&0x151u32.to_le_bytes());
        d[0x0C..0x10].copy_from_slice(&0u32.to_le_bytes());
        d[0x30..0x34].copy_from_slice(&4_000_000u32.to_le_bytes());
        d[0x38..0x3C].copy_from_slice(&4_000_000u32.to_le_bytes());
        let mut c = Vgm::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "VGM 1.51 (YM2151 + Sega PCM)");
        assert_eq!(c.tocar(&mut s), 44100);
        let hz = frecuencia(&s[8000..88200], 0);
        assert!(
            (hz - 440.0 * 4_000_000.0 / 3_579_545.0).abs() < 2.0,
            "{hz} Hz"
        );
        let hz = frecuencia(&s[8000..88200], 1);
        assert!((hz - 244.1).abs() < 2.0, "{hz} Hz");
        // Al volver a empezar suena igual: la ROM sigue puesta.
        let antes = s.clone();
        c.reiniciar();
        c.tocar(&mut s);
        assert!(s == antes);
        // Una placa con YM2203: su FM a 440 Hz.
        let mut o = Vec::new();
        for (r, v) in [
            (0xB0u8, 0x07u8),
            (0x40, 0x7F),
            (0x44, 0x7F),
            (0x48, 0x7F),
            (0x3C, 0x01),
            (0x4C, 0x00),
            (0x5C, 0x1F),
            (0x8C, 0x0F),
            (0xA4, 0x24),
            (0xA0, 0x0E),
            (0x28, 0xF0),
        ] {
            o.extend_from_slice(&[0x55, r, v]);
        }
        o.extend_from_slice(&[0x61, 0x44, 0xAC, 0x66]);
        let mut d = vgm161(0, 0, &o);
        d[0x44..0x48].copy_from_slice(&4_000_000u32.to_le_bytes());
        let mut c = Vgm::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "VGM 1.61 (YM2203)");
        assert_eq!(c.tocar(&mut s), 44100);
        let hz = frecuencia(&s[8000..88200], 0);
        assert!((hz - 440.0).abs() < 2.0, "{hz} Hz");
        // Una Neo Geo: el YM2610 con su ROM de ADPCM-A en un bloque. Basta
        // ver que la muestra suena y que al reiniciar suena igual.
        let mut rom = vec![0x80u8; 0x100];
        rom.extend(
            std::iter::repeat([0x77u8, 0x77, 0xFF, 0xFF])
                .take(64)
                .flatten(),
        );
        let mut o = vec![0x67, 0x66, 0x82];
        o.extend_from_slice(&(rom.len() as u32 + 8).to_le_bytes());
        o.extend_from_slice(&0x4000u32.to_le_bytes());
        o.extend_from_slice(&0u32.to_le_bytes());
        o.extend_from_slice(&rom);
        for (r, v) in [
            (0x01u8, 0x3Fu8),
            (0x08, 0xDF),
            (0x10, 0x01),
            (0x18, 0x00),
            (0x20, 0x01),
            (0x28, 0x00),
            (0x00, 0x01),
        ] {
            o.extend_from_slice(&[0x59, r, v]);
        }
        o.extend_from_slice(&[0x61, 0x00, 0x10, 0x66]);
        let mut d = vgm161(0, 0, &o);
        d[0x4C..0x50].copy_from_slice(&8_000_000u32.to_le_bytes());
        let mut c = Vgm::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "VGM 1.61 (YM2610)");
        assert_eq!(c.tocar(&mut s), 4096);
        assert!(s[..600].iter().any(|v| v.abs() > 1000));
        let antes = s[..8192].to_vec();
        c.reiniciar();
        c.tocar(&mut s);
        assert!(s[..8192] == antes[..]);
        // Una Master System con su modulo de FM: el YM2413 a 440 Hz.
        let mut d = vgm(
            &[
                0x51, 0x30, 0x40, 0x51, 0x10, 34, 0x51, 0x20, 0x19, 0x61, 0x44, 0xAC, 0x66,
            ],
            44100,
            None,
        );
        d[0x0C..0x10].copy_from_slice(&0u32.to_le_bytes());
        d[0x10..0x14].copy_from_slice(&3_579_545u32.to_le_bytes());
        let mut c = Vgm::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "VGM 1.50 (YM2413)");
        assert_eq!(c.tocar(&mut s), 44100);
        let hz = frecuencia(&s[8000..88200], 0);
        assert!((hz - 440.0).abs() < 2.0, "{hz} Hz");
        // Una tarjeta AdLib: el YM3812 a 440 Hz.
        let mut o = Vec::new();
        for (r, v) in [
            (0x20u8, 0x21u8),
            (0x23, 0x21),
            (0x40, 0x3F),
            (0x43, 0x00),
            (0x60, 0xF0),
            (0x63, 0xF0),
            (0x80, 0x0F),
            (0x83, 0x0F),
            (0xC0, 0x01),
            (0xA0, 0x44),
            (0xB0, 0x32),
        ] {
            o.extend_from_slice(&[0x5A, r, v]);
        }
        o.extend_from_slice(&[0x61, 0x44, 0xAC, 0x66]);
        let mut d = vgm161(0, 0, &o);
        d[0x50..0x54].copy_from_slice(&3_579_545u32.to_le_bytes());
        let mut c = Vgm::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "VGM 1.61 (YM3812)");
        assert_eq!(c.tocar(&mut s), 44100);
        let hz = frecuencia(&s[8000..88200], 0);
        assert!((hz - 440.0).abs() < 2.0, "{hz} Hz");
        // Una Sound Blaster 16: el YMF262 en su modo propio, por la derecha.
        let mut o = vec![0x5F, 0x05, 0x01];
        for (r, v) in [
            (0x20u8, 0x21u8),
            (0x23, 0x21),
            (0x40, 0x3F),
            (0x43, 0x00),
            (0x60, 0xF0),
            (0x63, 0xF0),
            (0x80, 0x0F),
            (0x83, 0x0F),
            (0xC0, 0x21),
            (0xA0, 0x44),
            (0xB0, 0x32),
        ] {
            o.extend_from_slice(&[0x5E, r, v]);
        }
        o.extend_from_slice(&[0x61, 0x44, 0xAC, 0x66]);
        let mut d = vgm161(0, 0, &o);
        d[0x5C..0x60].copy_from_slice(&14_318_180u32.to_le_bytes());
        let mut c = Vgm::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "VGM 1.61 (YMF262)");
        assert_eq!(c.tocar(&mut s), 44100);
        let hz = frecuencia(&s[8000..88200], 1);
        assert!((hz - 440.0).abs() < 2.0, "{hz} Hz");
        assert!(s[..88200].chunks_exact(2).all(|p| p[0] == 0));
        // Una placa de Cave: el YMZ280B con su ROM en un bloque de datos.
        let mut rom = vec![0u8; 0x100];
        rom.extend((0..0x100).map(|i| if (i / 16) % 2 == 0 { 0x60u8 } else { 0xA0 }));
        let mut o = vec![0x67, 0x66, 0x86];
        o.extend_from_slice(&(rom.len() as u32 + 8).to_le_bytes());
        o.extend_from_slice(&0x1000u32.to_le_bytes());
        o.extend_from_slice(&0u32.to_le_bytes());
        o.extend_from_slice(&rom);
        for (r, v) in crate::ymz280b::pruebas::voz(2, 255, 0x200, 0) {
            o.extend_from_slice(&[0x5D, r, v]);
        }
        o.extend_from_slice(&[0x61, 0x44, 0xAC, 0x66]);
        let mut d = vgm161(0, 0, &o);
        d[0x68..0x6C].copy_from_slice(&16_934_400u32.to_le_bytes());
        let mut c = Vgm::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "VGM 1.61 (YMZ280B)");
        assert_eq!(c.tocar(&mut s), 44100);
        let hz = frecuencia(&s[8000..88200], 0);
        assert!((hz - 1378.1).abs() < 6.0, "{hz} Hz");
        let antes = s.clone();
        c.reiniciar();
        c.tocar(&mut s);
        assert!(s == antes);
        // POKEY: un tono puro a 439,8 Hz.
        let mut d = vgm161(0, 0, &[0xBB, 0, 71, 0xBB, 1, 0xAF]);
        d[0xB0..0xB4].copy_from_slice(&1_773_447u32.to_le_bytes());
        let mut c = Vgm::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "VGM 1.61 (POKEY)");
        let n = c.tocar(&mut s);
        let hz = frecuencia(&s[..n * 2], 0);
        assert!((hz - 439.8).abs() < 2.5, "{hz} Hz");
    }

    #[test]
    fn los_vgm_de_pc_engine_y_de_scc() {
        let mut s = vec![0i16; 100_000];
        // El PSG de la PC Engine: el canal 1 con una onda cuadrada de 32
        // muestras y periodo 256, que a 3579545 son 437 Hz.
        let mut o: Vec<u8> = vec![0xB9, 0x01, 0xFF, 0xB9, 0x00, 0x00, 0xB9, 0x04, 0x00];
        for n in 0..32u8 {
            o.extend_from_slice(&[0xB9, 0x06, if n < 16 { 0x1F } else { 0x00 }]);
        }
        o.extend_from_slice(&[
            0xB9, 0x02, 0x00, 0xB9, 0x03, 0x01, 0xB9, 0x05, 0xFF, 0xB9, 0x04, 0x9F,
        ]);
        let mut d = vgm161(0, 0, &o);
        d[0xA4..0xA8].copy_from_slice(&3_579_545u32.to_le_bytes());
        let mut c = Vgm::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "VGM 1.61 (HuC6280)");
        let n = c.tocar(&mut s);
        let hz = frecuencia(&s[..n * 2], 0);
        assert!((hz - 437.0).abs() < 6.0, "{hz} Hz");
        // El SCC: lo mismo con el canal 1 y periodo 255.
        let mut o: Vec<u8> = Vec::new();
        for n in 0..32u8 {
            o.extend_from_slice(&[0xD2, 0x00, n, if n < 16 { 100 } else { 0x9C }]);
        }
        o.extend_from_slice(&[
            0xD2, 0x01, 0x00, 0xFF, 0xD2, 0x01, 0x01, 0x00, 0xD2, 0x02, 0x00, 0x0F, 0xD2, 0x03,
            0x00, 0x01,
        ]);
        let mut d = vgm161(0, 0, &o);
        d[0x9C..0xA0].copy_from_slice(&1_789_773u32.to_le_bytes());
        let mut c = Vgm::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "VGM 1.61 (K051649 (SCC))");
        let n = c.tocar(&mut s);
        let hz = frecuencia(&s[..n * 2], 0);
        assert!((hz - 437.0).abs() < 6.0, "{hz} Hz");
        // Y los dos vuelven a sonar igual tras reiniciar.
        let antes = s.clone();
        c.reiniciar();
        c.tocar(&mut s);
        assert!(s == antes, "tras reiniciar tendria que sonar lo mismo");
    }

    #[test]
    fn los_vgm_de_mega_cd_y_de_32x() {
        let mut s = vec![0i16; 100_000];
        // El RF5C164 del Mega CD: la onda entra por un bloque de datos del
        // tipo 0xC1 y luego se le dan los registros con la orden 0xB1.
        let onda = crate::rf5c68::pruebas::onda();
        let mut o: Vec<u8> = vec![0x67, 0x66, 0xC1];
        o.extend_from_slice(&(onda.len() as u32 + 2).to_le_bytes());
        o.extend_from_slice(&0x100u16.to_le_bytes());
        o.extend_from_slice(&onda);
        for (r, v) in crate::rf5c68::pruebas::voz(0, 1, 0x800, 0x11) {
            o.extend_from_slice(&[0xB1, r, v]);
        }
        let mut d = vgm161(0, 0, &o);
        d[0x6C..0x70].copy_from_slice(&12_500_000u32.to_le_bytes());
        let mut c = Vgm::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "VGM 1.61 (RF5C164)");
        let n = c.tocar(&mut s);
        let hz = frecuencia(&s[..n * 2], 0);
        // 12500000 / 384 / 32 = 1017 Hz.
        assert!((hz - 1017.0).abs() < 20.0, "{hz} Hz");
        // Y tras reiniciar suena lo mismo: la RAM se vuelve a meter.
        let antes = s.clone();
        c.reiniciar();
        c.tocar(&mut s);
        assert!(s == antes, "tras reiniciar tendria que sonar lo mismo");
        // El mismo fichero, pero con la RAM escrita byte a byte (orden 0xC2).
        let mut o: Vec<u8> = Vec::new();
        for (i, b) in onda.iter().enumerate() {
            let donde = 0x100u16 + i as u16;
            o.extend_from_slice(&[0xC2, donde as u8, (donde >> 8) as u8, *b]);
        }
        for (r, v) in crate::rf5c68::pruebas::voz(0, 1, 0x800, 0x11) {
            o.extend_from_slice(&[0xB1, r, v]);
        }
        let mut d = vgm161(0, 0, &o);
        d[0x6C..0x70].copy_from_slice(&12_500_000u32.to_le_bytes());
        let mut c = Vgm::abrir(&d).unwrap();
        let n = c.tocar(&mut s);
        let hz = frecuencia(&s[..n * 2], 0);
        assert!(
            (hz - 1017.0).abs() < 20.0,
            "escribiendo la RAM byte a byte: {hz} Hz"
        );
        // El PWM del 32X: el ciclo y unos anchos de pulso alternos.
        let mut o: Vec<u8> = vec![0xB2, 0x00, 0x05, 0xB2, 0x14, 0x14];
        for n in 0..2000 {
            let v: u16 = if n % 2 == 0 { 1000 } else { 44 };
            o.extend_from_slice(&[0xB2, 0x40 | ((v >> 8) as u8), v as u8]);
            // Dos muestras de espera, que es lo que tarda el chip.
            o.extend_from_slice(&[0x62]);
        }
        let mut d = vgm161(0, 0, &o);
        d[0x70..0x74].copy_from_slice(&23_011_361u32.to_le_bytes());
        let mut c = Vgm::abrir(&d).unwrap();
        assert_eq!(c.ficha().formato, "VGM 1.61 (PWM)");
        let n = c.tocar(&mut s);
        assert!(n > 0);
        let pico = s[..n * 2]
            .iter()
            .map(|x| x.unsigned_abs())
            .max()
            .unwrap_or(0);
        assert!(pico > 10_000, "el PWM tendria que sonar fuerte: {pico}");
    }

    #[test]
    fn lo_que_no_se_sabe_tocar_se_dice_con_su_chip() {
        // Un VGM para un chip que aun no suena: el YMF271.
        let mut d = vgm161(0, 0, &[0x66]);
        d[0x64..0x68].copy_from_slice(&16_934_400u32.to_le_bytes());
        match Vgm::abrir(&d) {
            Err(Fallo::SinHacer(m)) => assert!(m.contains("YMF271"), "{m}"),
            _ => panic!("tenia que decir que chip pide"),
        }
        assert!(matches!(
            crate::abrir(&[0x1f, 0x8b, 8, 0]),
            Err(Fallo::Roto(_))
        ));
        assert!(matches!(crate::abrir(b"nada"), Err(Fallo::Desconocido)));
        // El bucle: se vuelve al punto que dice la cabecera.
        let mut d = vgm(&[0x50, 0x9F, 0x62, 0x62, 0x66], 1470, None);
        let punto = (0x40 + 3 - 0x1C) as u32;
        d[0x1C..0x20].copy_from_slice(&punto.to_le_bytes());
        // Sin decir cuanto dura la vuelta, no se sabe; diciendolo, es eso.
        assert_eq!(Vgm::abrir(&d).unwrap().vuelta_muestras(), None);
        d[0x20..0x24].copy_from_slice(&735u32.to_le_bytes());
        let mut c = Vgm::abrir(&d).unwrap();
        assert!(c.ficha().en_bucle);
        assert_eq!(c.vuelta_muestras(), Some(735));
        let mut s = vec![0i16; 8000];
        assert_eq!(c.tocar(&mut s), 1470);
        assert!(c.al_bucle());
        assert_eq!(c.tocar(&mut s), 735);
    }
}

#[cfg(test)]
mod coverage {
    use super::*;
    #[test]
    fn unsupported_and_mixed() {
        let mut d = vec![0; 257];
        d[..4].copy_from_slice(b"Vgm ");
        d[8..12].copy_from_slice(&0x172u32.to_le_bytes());
        d[0x34..0x38].copy_from_slice(&0xccu32.to_le_bytes());
        d[0xe8..0xec].copy_from_slice(&3579545u32.to_le_bytes());
        d[256] = 0x66;
        assert!(matches!(super::Vgm::abrir(&d),Err(Fallo::SinHacer(s)) if s.contains("K007232")));
        d[0x30..0x34].copy_from_slice(&3579545u32.to_le_bytes());
        let a = super::Vgm::abrir(&d).unwrap();
        assert!(
            a.ficha().formato.contains("YM2151")
                && a.ficha().formato.contains("parcial, sin K007232")
        );
        d[0xbc] = 4;
        assert!(!super::Vgm::abrir(&d)
            .unwrap()
            .ficha()
            .formato
            .contains("K007232"));
        assert!(matches!(
            crate::abrir(b"PSF\x02abcdefghijklmnop"),
            Err(Fallo::Roto(_))
        ));
    }
}
