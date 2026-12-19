//! WTune: chips de sonido y formatos de chiptune.
//!
//! Todo lo que suena esta detras de una sola interfaz, `Cancion`: se abre un
//! fichero, se le piden muestras y se le pregunta lo que sabe de si mismo. El
//! reproductor (la lista, la pantalla, el mando, el sonido) no sabe nada de
//! formatos, y un formato nuevo —hecho aqui o por una libreria de fuera— es
//! otra cosa que cumple la interfaz.
//!
//! Sin dependencias: esto compila igual en un PC que en una consola ARM.

#[macro_use]
pub mod log;
pub mod hora;
pub mod dl;
pub mod aica;
pub mod arm;
pub mod ahx;
pub mod ay;
pub mod ayemul;
pub mod ga20;
pub mod gb_apu;
pub mod gbs;
pub mod gym;
pub mod hes;
pub mod huc6280;
pub mod inflate;
pub mod k053260;
pub mod k054539;
pub mod kss;
pub mod lha;
pub mod lr35902;
pub mod m6502;
pub mod adx;
mod opna_ritmo;
pub mod s98;
pub mod gba;
pub mod at3;
mod qsound_tablas;
pub mod c140;
pub mod c352;
pub mod at3p;
mod at3p_tablas;
pub mod mib;
pub mod dreamcast;
pub mod ds;
pub mod ds_spu;
pub mod m68k;
pub mod multipcm;
pub mod n64;
pub mod nds;
pub mod modulo;
pub mod it;
pub mod s3m;
pub mod xm;
pub mod nes_apu;
pub mod nintendo;
pub mod nsf;
pub mod okim6258;
pub mod okim6295;
pub mod opl;
pub mod opn;
pub mod pokey;
pub mod psg6280;
pub mod psf;
pub mod psx;
pub mod spu;
mod spu_gauss;
pub mod psg;
pub mod pwm;
pub mod qsf;
pub mod qsound;
pub mod r3000;
pub mod rsp;
pub mod rastreador;
pub mod rf5c68;
pub mod sap;
pub mod saturn;
pub mod segapcm;
pub mod scc;
pub mod sgc;
pub mod sid;
pub mod sn76489;
pub mod spc;
pub mod spc700;
pub mod upd7759;
pub mod vgm;
mod dumps;
mod ext;
pub use ext::abrir_archivo;
mod ads;
pub mod vr4300;
pub mod wonderswan;
pub mod volcado;
pub mod wav;
pub mod x1_010;
pub mod xa;
pub mod ym2151;
mod zsm;
pub mod ym2413;
pub mod ym2612;
pub mod ymz280b;
pub mod z80;

/// La frecuencia a la que se entrega el sonido.
pub const HZ: u32 = 44_100;

/// Lo que una cancion cuenta de si misma. Lo que no sabe, vacio.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ficha {
    /// El formato, para ensenar: «PSG (AY-3-8910)», «VGM 1.50 (SN76489)».
    pub formato: String,
    pub titulo: String,
    pub juego: String,
    pub autor: String,
    pub sistema: String,
    /// Lo que dura, en muestras a `HZ`. Nada si no se sabe (o no acaba).
    pub muestras: Option<u64>,
    /// Si vuelve a empezar al acabar.
    pub en_bucle: bool,
}

impl Ficha {
    /// La duracion en segundos, si se sabe.
    pub fn segundos(&self) -> Option<f64> {
        self.muestras.map(|m| m as f64 / HZ as f64)
    }
}

/// Una cancion abierta: algo a lo que se le piden muestras.
pub trait Cancion {
    fn ficha(&self) -> &Ficha;
    /// Rellena `salida` con muestras estereo intercaladas (izquierda,
    /// derecha) a `HZ`. Devuelve cuantos PARES ha escrito: menos de los que
    /// caben quiere decir que la cancion ha terminado.
    fn tocar(&mut self, salida: &mut [i16]) -> usize;
    /// Vuelve al principio.
    fn reiniciar(&mut self);
    /// Para las canciones que dicen donde dan la vuelta: salta ahi despues
    /// de haber llegado al final. Devuelve si la cancion tiene vuelta.
    fn al_bucle(&mut self) -> bool {
        false
    }
    /// Lo que dura el tramo que se repite al dar la vuelta, en muestras a
    /// `HZ`, si se sabe. Sirve para decir cuanto va a durar de verdad una
    /// cancion que se toca con su vuelta.
    fn vuelta_muestras(&self) -> Option<u64> {
        None
    }
    /// Cuantas canciones lleva dentro el fichero (un `.nsf` o un `.gbs` son
    /// un juego entero).
    fn subcanciones(&self) -> u32 {
        1
    }
    /// La que el fichero dice que es la primera, contando desde cero.
    fn primera(&self) -> u32 {
        0
    }
    /// Pone otra de las canciones de dentro, desde su principio. La ficha
    /// pasa a ser la de esa cancion (su titulo y su duracion, si se saben).
    fn elegir(&mut self, _n: u32) {}
}

/// Por que no se ha podido abrir un fichero.
#[derive(Clone, Debug, PartialEq)]
pub enum Fallo {
    /// No es de ningun formato que se entienda.
    Desconocido,
    /// Es de un formato que se entiende, pero esta roto o cortado.
    Roto(String),
    /// Se entiende el formato pero pide algo que todavia no esta hecho (un
    /// chip, la compresion). Se dice que, para que no parezca un fichero malo.
    SinHacer(String),
}

impl std::fmt::Display for Fallo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fallo::Desconocido => write!(f, "no es de ningun formato que WTune entienda"),
            Fallo::Roto(m) => write!(f, "el fichero esta roto: {m}"),
            Fallo::SinHacer(m) => write!(f, "todavia no se sabe reproducir: {m}"),
        }
    }
}

/// Los formatos que se saben tocar hoy: extension y lo que es.
pub const FORMATOS: &[(&str, &str)] = &[
    ("cmc","Atari 8 bits"),
    ("cm3","Atari 8 bits"),
    ("cmr","Atari 8 bits"),
    ("cms","Atari 8 bits"),
    ("dmc","Atari 8 bits"),
    ("dlt","Atari 8 bits"),
    ("fc","Atari 8 bits"),
    ("mpt","Atari 8 bits"),
    ("mpd","Atari 8 bits"),
    ("rmt","Atari 8 bits"),
    ("tmc","Atari 8 bits"),
    ("tm8","Atari 8 bits"),
    ("tm2","Atari 8 bits"),
    ("mptm","Tracker · OpenMPT"),
    ("667","Tracker · OpenMPT"),
    ("669","Tracker · OpenMPT"),
    ("amf","Tracker · OpenMPT"),
    ("ams","Tracker · OpenMPT"),
    ("c67","Tracker · OpenMPT"),
    ("dbm","Tracker · OpenMPT"),
    ("digi","Tracker · OpenMPT"),
    ("dmf","Tracker · OpenMPT"),
    ("dsm","Tracker · OpenMPT"),
    ("dsym","Tracker · OpenMPT"),
    ("dtm","Tracker · OpenMPT"),
    ("far","Tracker · OpenMPT"),
    ("fmt","Tracker · OpenMPT"),
    ("fst","Tracker · OpenMPT"),
    ("j2b","Tracker · OpenMPT"),
    ("m15","Tracker · OpenMPT"),
    ("mdl","Tracker · OpenMPT"),
    ("med","Tracker · OpenMPT"),
    ("mms","Tracker · OpenMPT"),
    ("mt2","Tracker · OpenMPT"),
    ("mtm","Tracker · OpenMPT"),
    ("nst","Tracker · OpenMPT"),
    ("okt","Tracker · OpenMPT"),
    ("plm","Tracker · OpenMPT"),
    ("pt36","Tracker · OpenMPT"),
    ("ptm","Tracker · OpenMPT"),
    ("sfx","Tracker · OpenMPT"),
    ("sfx2","Tracker · OpenMPT"),
    ("st26","Tracker · OpenMPT"),
    ("stk","Tracker · OpenMPT"),
    ("stm","Tracker · OpenMPT"),
    ("stx","Tracker · OpenMPT"),
    ("symmod","Tracker · OpenMPT"),
    ("gtk","Tracker · OpenMPT"),
    ("gt2","Tracker · OpenMPT"),
    ("ult","Tracker · OpenMPT"),
    ("wow","Tracker · OpenMPT"),
    ("xmf","Tracker · OpenMPT"),
    ("gdm","Tracker · OpenMPT"),
    ("mo3","Tracker · OpenMPT"),
    ("oxm","Tracker · OpenMPT"),
    ("umx","Tracker · OpenMPT"),
    ("xpk","Tracker · OpenMPT"),
    ("ppm","Tracker · OpenMPT"),
    ("mmcmp","Tracker · OpenMPT"),
    ("imf","AdLib · OPL"),
    ("wlf","AdLib · OPL"),
    ("cmf","AdLib · OPL"),
    ("rad","AdLib · OPL"),
    ("hsc","AdLib · OPL"),
    ("raw","AdLib · OPL"),
    ("d00","AdLib · OPL"),
    ("amd","AdLib · OPL"),
    ("a2m","AdLib · OPL"),
    ("hsp","AdLib · OPL"),
    ("laa","AdLib · OPL"),
    ("mad","AdLib · OPL"),
    ("mkj","AdLib · OPL"),
    ("sng","AdLib · OPL"),
    ("sat","AdLib · OPL"),
    ("sa2","AdLib · OPL"),
    ("xad","AdLib · OPL"),
    ("xsm","AdLib · OPL"),
    ("sndh","Atari ST"),
    ("sc68","Atari ST / Amiga"),
    ("zsm","Commander X16 · VERA y YM2151"),
    ("snd","Atari ST"),
    ("rsn","Super Nintendo"),
    ("sp2","Super Nintendo"),
    ("rsid","Commodore 64"),
    ("gbr","Game Boy GBRF"),
    ("ncsf","Nintendo DS Nitro Composer"),
    ("minincsf","Nintendo DS con NCSFLIB"),
    ("sdat","Nintendo DS, secuencias con bancos"),
    ("wsr","WonderSwan, canción inicial"),
    ("mdx","Sharp X68000, MDX con PDX"),
    ("mgs","MGSDRV"),
    ("opx","OPX4KSS"),
    ("mpk","MPK"),
    ("mbm","MoonBlaster"),
    ("bgm","KINROU5"),
    ("rol","AdLib con STANDARD.BNK"),
    ("xgm","Mega Drive SGDK"),
    ("xgm2","Mega Drive SGDK XGM2"),
    ("xgz2","XGM2 con gzip"),
    ("xgz","XGM con gzip"),
    ("m","PC-98 · PMD"),
    ("m2","PC-98 · PMD"),
    ("m26","PC-98 · PMD"),
    ("m86","PC-98 · PMD"),
    ("mz","PC-98 · PMD"),
    ("liq","Liquid Tracker"),
    ("wav","WAVE"),
    ("opus","Ogg Opus"),
    ("aif","Audio Interchange File Format"),
    ("aiff","Audio Interchange File Format"),
    ("sseq","Nitro con SBNK y SWAR"),
    ("snsf","Super Nintendo"),
    ("minisnsf","Super Nintendo con SNSFLIB"),
    ("mid","Standard MIDI"),
    ("midi","Standard MIDI"),
    ("rmi","RIFF MIDI"),
    ("kar","MIDI Karaoke, audio"),
    ("mp3","MPEG Audio Layer III"),
    ("ogg","Ogg Vorbis / Opus"),
    ("flac","Free Lossless Audio Codec"),
    ("psg", "volcado de registros del AY-3-8910 (ZX Spectrum, Amstrad CPC, MSX)"),
    ("vgm", "Video Game Music, motor nativo y libvgm"),
    ("dro", "DOSBox Raw OPL"),
    ("psf2", "PlayStation 2, IOP y SPU2 experimental"),
    ("minipsf2", "PlayStation 2 con bibliotecas .psf2lib"),
    ("ads", "PlayStation 2 SShd/SSbd PCM16LE y ADPCM"),
    ("ss2", "PlayStation 2 SShd/SSbd"),
    ("vgz", "un VGM comprimido con gzip"),
    ("s98", "volcado de registros de un PC-88, PC-98, X1 o MSX (el primo del VGM)"),
    ("gym", "volcado del sonido de la Mega Drive (YM2612 y SN76489), cuadro a cuadro"),
    ("nsfe", "un NSF con el titulo y la duracion de cada cancion"),
    ("nsf", "la musica de un juego de NES, con su programa (APU y expansiones)"),
    ("gbs", "la musica de un juego de Game Boy, con su programa"),
    ("ay", "la musica de un juego de ZX Spectrum o Amstrad CPC, con su programa (AY-3-8910 y el altavoz del Spectrum)"),
    ("hes", "la musica de un juego de PC Engine / TurboGrafx-16, con su programa"),
    ("pt1", "un modulo de Pro Tracker 1 (ZX Spectrum)"),
    ("pt2", "un modulo de Pro Tracker 2 (ZX Spectrum)"),
    ("pt3", "un modulo de Pro Tracker 3 o de Vortex Tracker II (AY del Spectrum)"),
    ("stc", "un modulo de Sound Tracker compilado (AY del Spectrum)"),
    ("ts", "TurboSound: dos modulos de tracker, uno por chip AY"),
    ("spc", "la musica de un juego de Super Nintendo, con su programa y sus instrumentos"),
    ("psf", "la musica de un juego de PlayStation, con su programa y sus instrumentos"),
    ("qsf", "la musica de las placas Q-Sound de Capcom (CPS1.5 y CPS2): el programa del Z80 de la placa y su chip de muestras"),
    ("miniqsf", "un QSF que lleva solo lo propio de una cancion; la placa va en un fichero comun (`.qsflib`)"),
    ("qsflib", "el programa comun de los `.miniqsf` de un juego"),
    ("minipsf", "un PSF que lleva solo lo propio de una cancion; el programa va en un fichero comun (`.psflib`) de la misma carpeta"),
    ("usf", "la musica de un juego de Nintendo 64: una foto de la consola con el juego en marcha"),
    ("miniusf", "un USF que lleva solo lo propio de una cancion; el juego va en un fichero comun (`.usflib`) de la misma carpeta"),
    ("dsf", "la musica de un juego de Dreamcast: el programa de sonido del juego y sus muestras (puede necesitar un `.dsflib` de la misma carpeta)"),
    ("minidsf", "un DSF que lleva solo lo propio de una cancion; lo demas va en un fichero comun (`.dsflib`) de la misma carpeta"),
    ("ssf", "la musica de un juego de Saturn: el programa de sonido del juego y sus muestras (puede necesitar un `.ssflib` de la misma carpeta)"),
    ("minissf", "un SSF que lleva solo lo propio de una cancion; lo demas va en un fichero comun (`.ssflib`) de la misma carpeta"),
    ("gsf", "la musica de un juego de Game Boy Advance: el cartucho del juego, recortado a lo que hace falta para que suene"),
    ("minigsf", "un GSF que lleva solo que cancion es; el cartucho va en un fichero comun (`.gsflib`) de la misma carpeta"),
    ("2sf", "la musica de un juego de Nintendo DS: el cartucho del juego, recortado a lo que hace falta para que suene"),
    ("mini2sf", "un 2SF que lleva solo que cancion es; el cartucho va en un fichero comun (`.2sflib`) de la misma carpeta"),
    ("xa", "musica grabada de un juego de PlayStation, tal como va en su CD"),
    ("mib", "musica grabada de un juego de PlayStation 2 (ADPCM, sin cabecera)"),
    ("at3", "musica grabada de un juego de PSP (ATRAC3plus dentro de un WAV)"),
    ("adx", "musica grabada de un juego de Dreamcast, Saturn, PlayStation 2 o GameCube (el ADPCM de CRI)"),
    ("dvi", "musica grabada de un juego de Konami de Saturn (ADPCM IMA)"),
    ("vag", "musica o sonido de un juego de PlayStation, PS2, PSP o Vita (el formato del kit de Sony)"),
    ("dsp", "musica o sonido de un juego de GameCube, Wii, 3DS o Switch (el ADPCM de Nintendo, suelto)"),
    ("adp", "musica grabada de un juego de GameCube: una pista de su disco"),
    ("dtk", "lo mismo que un `.adp`"),
    ("brstm", "musica grabada de un juego de Wii"),
    ("bcwav", "sonido grabado de un juego de Nintendo 3DS"),
    ("bfwav", "sonido grabado de un juego de Wii U"),
    ("kss", "la musica de un juego de MSX, con su programa (AY-3-8910 y el SCC de Konami)"),
    ("sgc", "la musica de un juego de Master System, Game Gear o ColecoVision, con su programa"),
    ("sid", "la musica de un programa de Commodore 64, con su rutina (chip SID; PSID y RSID)"),
    ("sap", "la musica de un programa de Atari de 8 bits, con su rutina (POKEY; tipos B, C, D, S y R)"),
    ("mod", "modulos de Amiga (ProTracker y parientes, de 4 a 32 canales)"),
    ("s3m", "modulos de Scream Tracker 3 (PC, hasta 32 canales con muestras de 8 y 16 bits)"),
    ("xm", "modulos de FastTracker II (PC, con envolventes y varias muestras por instrumento)"),
    ("ahx", "modulos de AHX (Amiga): cuatro osciladores con filtro, al estilo del SID"),
    ("thx", "lo mismo que un .ahx (el nombre viejo del formato)"),
    ("hvl", "modulos de HivelyTracker: el AHX ampliado, hasta 16 canales con panoramica y modulacion en anillo"),
    ("it", "modulos de Impulse Tracker (PC, con envolventes, acciones de nota nueva y muestras comprimidas)"),
    ("ym", "volcado de registros del YM2149 (Atari ST; tambien Amstrad CPC y Spectrum), de YM2 a YM6"),
    ("fym", "volcado de registros del AY-3-8910 comprimido con zlib (el de Fuse)"),
    ("sqt", "SQ-Tracker (ZX Spectrum)"),
    ("psc", "Pro Sound Creator (ZX Spectrum)"),
    ("psm", "Pro Sound Maker (ZX Spectrum)"),
    ("gtr", "Global Tracker (ZX Spectrum)"),
    ("ftc", "Fast Tracker (ZX Spectrum)"),
    ("stp", "Sound Tracker Pro (ZX Spectrum)"),
    ("st3", "Sound Tracker 3.x (ZX Spectrum)"),
    ("st1", "Sound Tracker 1.x sin compilar (ZX Spectrum)"),
    ("asc", "ASC Sound Master 1.x (ZX Spectrum)"),
    ("as0", "ASC Sound Master 0.x (ZX Spectrum)"),
    ("ayc", "volcado de registros del AY de un Amstrad CPC, comprimido"),
    ("vtx", "volcado de registros del AY-3-8910 / YM2149, de Vortex"),
];

/// Las extensiones de `FORMATOS`, para saber que ficheros de una carpeta
/// son musica.
pub fn es_extension_conocida(ext: &str) -> bool {
    FORMATOS.iter().any(|(e, _)| e.eq_ignore_ascii_case(ext))
}

/// Lo mas que puede ocupar un fichero descomprimido: lo que pase de aqui no
/// es musica de chip, es un fichero roto o hecho a mala idea.
const LIMITE_DESCOMPRIMIDO: usize = 64 << 20;

/// Quita el envoltorio de gzip (RFC 1952) y devuelve lo de dentro.
fn sin_gzip(datos: &[u8]) -> Result<Vec<u8>, Fallo> {
    let roto = |m: &str| Fallo::Roto(format!("gzip: {m}"));
    if datos.len() < 18 || datos[2] != 8 {
        return Err(roto("cabecera corta o con un metodo que no es deflate"));
    }
    let banderas = datos[3];
    let mut i = 10;
    if banderas & 0x04 != 0 {
        let n = *datos.get(i).ok_or_else(|| roto("cortado"))? as usize | (*datos.get(i + 1).ok_or_else(|| roto("cortado"))? as usize) << 8;
        i += 2 + n;
    }
    // Nombre y comentario: cadenas acabadas en cero.
    for bit in [0x08, 0x10] {
        if banderas & bit != 0 {
            while *datos.get(i).ok_or_else(|| roto("cortado"))? != 0 {
                i += 1;
            }
            i += 1;
        }
    }
    if banderas & 0x02 != 0 {
        i += 2;
    }
    let cuerpo = datos.get(i..datos.len() - 8).ok_or_else(|| roto("cortado"))?;
    let salida = inflate::inflate(cuerpo, LIMITE_DESCOMPRIMIDO).map_err(|e| roto(&e.to_string()))?;
    let fin = &datos[datos.len() - 8..];
    let crc = u32::from_le_bytes([fin[0], fin[1], fin[2], fin[3]]);
    if inflate::crc32(&salida) != crc {
        return Err(roto("lo descomprimido no cuadra con su suma de comprobacion"));
    }
    Ok(salida)
}

/// Abre una cancion a partir de sus bytes. El formato se reconoce por lo
/// que trae dentro, no por el nombre del fichero.
pub fn abrir(datos: &[u8]) -> Result<Box<dyn Cancion>, Fallo> {
    abrir_con(datos, &|_| None)
}

/// Como `abrir`, para los formatos que reparten una cancion en varios
/// ficheros (un `.minipsf` lleva lo suyo y nombra el fichero con el
/// programa comun): `hermano` da el contenido de otro fichero de la misma
/// carpeta, por su nombre.
pub fn abrir_con(datos: &[u8], hermano: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Box<dyn Cancion>, Fallo> {
    if psg::es_psg(datos) {
        return psg::Psg::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if vgm::es_vgm(datos) {
        return ext::vgm(datos);
    }
    if datos.starts_with(b"DBRAWOPL") {
        return ext::arcade(datos,Ficha{formato:"DRO (DOSBox OPL)".into(),sistema:"DOS".into(),..Default::default()});
    }
    if datos.starts_with(b"SShd") {
        return ads::open(datos);
    }
    if s98::es_s98(datos) {
        return s98::S98::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if at3::es_at3(datos) {
        return at3::abrir(datos);
    }
    if nintendo::es_dsp(datos) {
        return nintendo::Nw::abrir_dsp(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if mib::es_vag(datos) {
        return mib::abrir_vag(datos);
    }
    if adx::es_adx(datos) {
        return adx::abrir_adx(datos);
    }
    if adx::es_dvi(datos) {
        return adx::abrir_dvi(datos);
    }
    if nsf::es_nsf(datos) {
        return nsf::Nsf::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if nsf::es_nsfe(datos) {
        return nsf::Nsf::abrir_nsfe(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if gbs::es_gbs(datos) {
        return gbs::Gbs::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if ayemul::es_ay(datos) {
        return ayemul::AyEmul::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if hes::es_hes(datos) {
        return hes::Hes::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if rastreador::partes_ts(datos).is_some() {
        return rastreador::Rastreador::abrir_ts(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if rastreador::es_pt3(datos) {
        return rastreador::Rastreador::abrir_pt3(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if dreamcast::es_dsf(datos) || dreamcast::es_ssf(datos) || gba::es_gsf(datos) {
        return Ok(Box::new(dreamcast::Dsf::abrir(datos, hermano)?));
    }
    if nds::es_2sf(datos) {
        return Ok(Box::new(nds::Dsf::abrir(datos, hermano)?));
    }
    if n64::es_usf(datos) {
        return n64::Usf::abrir(datos, hermano).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if qsf::Qsf::es_qsf(datos) {
        return qsf::Qsf::abrir_con(datos, hermano).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if datos.starts_with(b"PSF\x02") {
        return ext::ps2(datos, hermano);
    }
    if psf::es_psf(datos) {
        return psx::Psx::abrir(datos, hermano).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if nintendo::es_brstm(datos) {
        return nintendo::Nw::abrir_brstm(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if nintendo::es_bxwav(datos) {
        return nintendo::Nw::abrir_bxwav(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if xa::es_xa(datos) {
        return xa::Xa::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if spc::es_spc(datos) {
        return spc::Spc::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if kss::es_kss(datos) {
        return kss::Kss::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if sgc::es_sgc(datos) {
        return sgc::Sgc::con_bios(datos, hermano).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if sid::es_sid(datos) {
        return sid::SidFichero::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if sap::es_sap(datos) {
        return sap::Sap::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if lha::es_lha(datos) {
        // Un .ym viene dentro de un archivo LHA: se abre lo de dentro.
        let dentro = lha::primer_fichero(datos)?;
        if lha::es_lha(&dentro) {
            return Err(Fallo::Roto("LHA dentro de LHA".into()));
        }
        return abrir(&dentro);
    }
    if volcado::es_ym(datos) {
        return volcado::Volcado::abrir_ym(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if rastreador::es_sqt(datos) {
        return rastreador::Rastreador::abrir_sqt(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if rastreador::es_psc(datos) {
        return rastreador::Rastreador::abrir_psc(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if rastreador::es_psm(datos) {
        return rastreador::Rastreador::abrir_psm(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if rastreador::es_gtr(datos) {
        return rastreador::Rastreador::abrir_gtr(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if rastreador::es_ftc(datos) {
        return rastreador::Rastreador::abrir_ftc(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if rastreador::es_stp(datos) {
        return rastreador::Rastreador::abrir_stp(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if rastreador::es_st3(datos) {
        return rastreador::Rastreador::abrir_st3(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if rastreador::es_st1(datos) {
        return rastreador::Rastreador::abrir_st1(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if rastreador::es_asc(datos) {
        return rastreador::Rastreador::abrir_asc(datos, false).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if rastreador::es_as0(datos) {
        return rastreador::Rastreador::abrir_asc(datos, true).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if volcado::es_ayc(datos) {
        return volcado::Volcado::abrir_ayc(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if volcado::es_vtx(datos) {
        return volcado::Volcado::abrir_vtx(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if datos.starts_with(&[0x1f, 0x8b]) {
        // Un .vgz (y muchos .vgm que lo son sin decirlo): se abre lo de dentro.
        let dentro = sin_gzip(datos)?;
        if dentro.starts_with(&[0x1f, 0x8b]) {
            return Err(Fallo::Roto("gzip dentro de gzip".into()));
        }
        return abrir(&dentro);
    }
    // Un zlib: lo que lleva dentro puede ser un FYM.
    if datos.len() > 6 && datos[0] & 0x0F == 8 && (datos[0] as u16 * 256 + datos[1] as u16) % 31 == 0 {
        if let Ok(dentro) = inflate::inflate_zlib(datos, LIMITE_DESCOMPRIMIDO) {
            return volcado::Volcado::abrir_fym(&dentro).map(|c| Box::new(c) as Box<dyn Cancion>);
        }
    }
    // Un GYM con su cabecera; y, lo ultimo, los que no tienen marca.
    if gym::es_gym(datos) && datos.starts_with(b"GYMX") {
        return gym::Gym::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    // Los modulos y los de Sound Tracker no tienen marca: se miran los
    // ultimos.
    if nintendo::es_dtk(datos) {
        return nintendo::Dtk::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if rastreador::es_pt1(datos) {
        return rastreador::Rastreador::abrir_pt1(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if rastreador::es_pt2(datos) {
        return rastreador::Rastreador::abrir_pt2(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if rastreador::es_stc(datos) {
        return rastreador::Rastreador::abrir_stc(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if ahx::Ahx::es_ahx(datos) {
        return ahx::Ahx::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if it::es_it(datos) {
        return it::It::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if xm::es_xm(datos) {
        return xm::Xm::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if s3m::es_s3m(datos) {
        return s3m::S3m::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if modulo::es_mod(datos) {
        return modulo::Modulo::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if mib::es_mib(datos) {
        return mib::Mib::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    if gym::es_gym(datos) {
        return gym::Gym::abrir(datos).map(|c| Box::new(c) as Box<dyn Cancion>);
    }
    Err(Fallo::Desconocido)
}

/// Mezcla de un chip a `HZ`: va sumando lo que el chip saca a su propio
/// ritmo y entrega la media de cada muestra. Es un filtro de caja, que para
/// ondas cuadradas es lo que quita los silbidos de plegado mas gordos.
pub(crate) struct Remuestreo {
    /// Pasos del chip por segundo.
    pasos_hz: f64,
    fase: f64,
    suma: (f64, f64),
    cuantos: u32,
}

impl Remuestreo {
    pub(crate) fn nuevo(pasos_hz: f64) -> Remuestreo {
        Remuestreo { pasos_hz, fase: 0.0, suma: (0.0, 0.0), cuantos: 0 }
    }

    /// Apunta un paso del chip. Devuelve una muestra cuando toca.
    #[inline]
    pub(crate) fn paso(&mut self, izq: f64, der: f64) -> Option<(f64, f64)> {
        self.suma.0 += izq;
        self.suma.1 += der;
        self.cuantos += 1;
        self.fase += HZ as f64;
        if self.fase >= self.pasos_hz {
            self.fase -= self.pasos_hz;
            let n = self.cuantos as f64;
            let m = (self.suma.0 / n, self.suma.1 / n);
            self.suma = (0.0, 0.0);
            self.cuantos = 0;
            Some(m)
        } else {
            None
        }
    }
}

/// De -1..1 a 16 bits, recortando.
#[inline]
pub(crate) fn a_i16(v: f64) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0) as i16
}

#[cfg(test)]
pub(crate) mod pruebas_comunes {
    /// La frecuencia de una onda, contando las veces que sube por el cero.
    pub fn frecuencia(muestras: &[i16], canal: usize) -> f64 {
        let v: Vec<i16> = muestras.chunks_exact(2).map(|p| p[canal]).collect();
        // Una onda cuadrada de un chip no baja de cero: se mide contra su
        // nivel medio.
        let media = v.iter().map(|x| *x as f64).sum::<f64>() / v.len().max(1) as f64;
        let subidas = v.windows(2).filter(|w| (w[0] as f64) < media && (w[1] as f64) >= media).count();
        subidas as f64 * super::HZ as f64 / v.len() as f64
    }
}

#[cfg(test)]
mod pruebas_de_aguante {
    use super::*;

    /// Escribe en `/tmp/ejemplos` un modulo de cada formato nuevo, para
    /// poder pasarselos al programa de verdad:
    /// `cargo test -p wtune-core escribe_ejemplos -- --ignored`
    #[test]
    #[ignore]
    fn escribe_ejemplos() {
        let dir = std::path::Path::new("/tmp/ejemplos");
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("prueba.s3m"), s3m::pruebas::s3m_de_prueba()).unwrap();
        std::fs::write(dir.join("prueba.xm"), xm::pruebas::xm_de_prueba()).unwrap();
        std::fs::write(dir.join("prueba.it"), it::pruebas::it_de_prueba()).unwrap();
        std::fs::write(dir.join("prueba.mod"), modulo::pruebas::modulo(&[(0, 0, 254, 1, 0, 0)])).unwrap();
    }

    /// Ficheros rotos de todas las maneras: cortados por cualquier sitio y
    /// con bytes cambiados. Ninguno puede tirar el programa: o se abren y
    /// suenan a lo que sea, o se dice que estan rotos.
    #[test]
    fn un_fichero_roto_no_tira_el_programa() {
        let buenos: Vec<(&str, Vec<u8>)> = vec![
            ("nsf", nsf::pruebas::nsf_de_prueba()),
            ("gbs", gbs::pruebas::gbs_de_prueba()),
            ("ay", ayemul::pruebas::ay_de_prueba()),
            ("sgc", sgc::pruebas::sgc_de_prueba()),
            ("sap", sap::pruebas::sap_de_prueba()),
            ("kss", kss::pruebas::kss_de_prueba()),
            ("gym", gym::pruebas::gym_de_prueba()),
            ("s98", s98::pruebas::s98(4, 7_987_200, &s98::pruebas::esperar(5), "TITLE=x")),
            ("hes", hes::pruebas::hes_de_prueba()),
            ("mib", mib::pruebas::mib_de_prueba()),
            ("vag", mib::pruebas::vag_de_prueba(20, true)),
            ("dsp", nintendo::pruebas::dsp_de_prueba(20, true)),
            ("at3", at3::pruebas::at3_de_prueba(4, true)),
            ("adx", adx::pruebas::adx_de_prueba(20, 2, true)),
            ("dvi", adx::pruebas::dvi_de_prueba(200)),
            ("xa", xa::pruebas::xa_de_prueba()),
            ("usf", n64::pruebas::usf_que_suena("title=x\nlength=0:01\n")),
            ("dsf", dreamcast::pruebas::dsf_que_suena("title=x\nlength=0:01\n")),
            ("ssf", saturn::pruebas::ssf_que_suena("title=x\nlength=0:01\n")),
            ("2sf", nds::pruebas::dsf_que_suena("title=x\nlength=0:01\n")),
            ("gsf", gba::pruebas::gsf_que_suena("title=x\nlength=0:01\n")),
            ("adp", nintendo::pruebas::adp_de_prueba()),
            ("brstm", nintendo::pruebas::brstm_de_prueba(true)),
            ("bcwav", nintendo::pruebas::bcwav_de_prueba(true)),
            ("psf", psx::pruebas::psf_que_suena("title=x\nlength=0:01\n")),
            ("spc", spc::pruebas::spc_de_prueba()),
            ("pt3", rastreador::pruebas::pt3_de_prueba()),
            ("stc", rastreador::pruebas::stc_de_prueba()),
            ("pt2", rastreador::pruebas::pt2_de_prueba()),
            ("sid", sid::pruebas::sid_de_prueba(true)),
            ("sid sin play", sid::pruebas::sid_de_prueba(false)),
            ("mod", modulo::pruebas::modulo(&[(0, 0, 254, 1, 0xE, 0x61), (1, 1, 300, 1, 0x9, 0xFF), (2, 2, 113, 31, 0xB, 9), (3, 3, 856, 1, 0xF, 0)])),
            ("s3m", s3m::pruebas::s3m_de_prueba()),
            ("xm", xm::pruebas::xm_de_prueba()),
            ("it", it::pruebas::it_de_prueba()),
            ("ahx", ahx::pruebas::ahx_de_prueba()),
            ("qsf", qsf::pruebas::qsf_de(&[0x76], &[], None, "title=x\n")),
            ("hvl", ahx::pruebas::hvl_de_prueba()),
            ("lha", lha::pruebas::archivo("x.ym", b"YM3!una cancion que no es una cancion pero vale para romperla, repetida repetida")),
            ("psg", {
                let mut d = b"PSG\x1a".to_vec();
                d.extend_from_slice(&[0; 12]);
                d.extend_from_slice(&[0, 200, 7, 0xFE, 8, 15, 0xFF, 0xFE, 3, 0xFF]);
                d
            }),
            ("vgm", vgm::pruebas::vgm(&[0x50, 0x9F, 0x67, 0x66, 0, 4, 0, 0, 0, 1, 2, 3, 4, 0x62, 0xA0, 1, 2, 0x61, 9, 0, 0x66], 800, Some(&["a", "b", "c"]))),
        ];
        let mut semilla = 0x2545F491u32;
        let mut azar = move || {
            semilla ^= semilla << 13;
            semilla ^= semilla >> 17;
            semilla ^= semilla << 5;
            semilla
        };
        let mut probados = 0;
        let mut caidas = Vec::new();
        for (nombre, bueno) in &buenos {
            let mut variantes: Vec<Vec<u8>> = Vec::new();
            // Cortado: byte a byte al principio y a saltos despues.
            let paso = (bueno.len() / 150).max(1);
            variantes.extend((0..bueno.len().min(200)).map(|n| bueno[..n].to_vec()));
            variantes.extend((200..bueno.len()).step_by(paso * 5).map(|n| bueno[..n].to_vec()));
            // Con bytes cambiados, sobre todo en la cabecera.
            for _ in 0..80 {
                let mut v = bueno.clone();
                for _ in 0..1 + azar() % 4 {
                    let donde = if azar() % 3 == 0 { azar() as usize % v.len() } else { azar() as usize % v.len().min(200) };
                    v[donde] = azar() as u8;
                }
                variantes.push(v);
            }
            for v in variantes {
                probados += 1;
                let r = std::panic::catch_unwind(|| {
                    if let Ok(mut c) = abrir(&v) {
                        let mut s = vec![0i16; 4000];
                        for n in 0..c.subcanciones().min(3) {
                            c.elegir(n);
                            c.tocar(&mut s);
                        }
                        c.reiniciar();
                        c.al_bucle();
                        c.tocar(&mut s);
                    }
                });
                if r.is_err() && caidas.len() < 12 {
                    caidas.push(format!("{nombre} ({} bytes)", v.len()));
                }
            }
        }
        assert!(caidas.is_empty(), "de {probados}, se caen: {caidas:?}");
    }
}
