//! El formato 2SF: la musica de un juego de Nintendo DS. Dentro va el
//! cartucho del juego, recortado a lo que hace falta para que suene, a
//! trozos: cada fichero lleva (comprimido) un sitio, un tamano y lo que va
//! ahi. Un `.mini2sf` lleva solo un par de bytes (que cancion toca) y
//! nombra el fichero (`.2sflib`) con el cartucho.
//!
//! Aqui se junta el cartucho, se lee su cabecera y se hace de el una
//! cancion. La consola que lo ejecuta esta en `ds.rs`, sus procesadores en
//! `arm.rs` y su sonido en `ds_spu.rs`.

use std::sync::{Arc, Mutex};

use crate::ds::Consola;
use crate::inflate;
use crate::psf::Psf;
use crate::{Cancion, Fallo, Ficha, HZ};

/// Lo mas que puede ocupar el cartucho.
const TOPE: usize = 256 << 20;

pub fn es_2sf(d: &[u8]) -> bool {
    d.len() > 16 && d.starts_with(b"PSF\x24")
}

/// El cartucho de un 2SF y lo que dice su cabecera de los dos programas
/// que lleva: donde estan, donde se cargan y por donde empiezan.
#[derive(Clone, Debug, Default)]
pub struct Cartucho {
    pub rom: Vec<u8>,
    pub titulo: String,
    pub arm9: Programa,
    pub arm7: Programa,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Programa {
    pub en_rom: u32,
    pub entrada: u32,
    pub carga: u32,
    pub largo: u32,
}

/// Pone en `rom` el trozo de cartucho de un fichero: la zona del programa
/// (comprimida con zlib) lleva el sitio, el tamano y los datos.
fn poner_trozo(d: &[u8], rom: &mut Vec<u8>) -> Result<(), Fallo> {
    let le32 = |i: usize| u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
    let (reservado, comprimido, crc) = (le32(4), le32(8), le32(12) as u32);
    if comprimido == 0 {
        return Ok(());
    }
    let zona = 16usize.checked_add(reservado).and_then(|e| d.get(e..e.checked_add(comprimido)?)).ok_or_else(|| Fallo::Roto("el trozo de cartucho se sale del fichero".into()))?;
    if inflate::crc32(zona) != crc {
        return Err(Fallo::Roto("el trozo de cartucho no pasa su comprobacion (CRC)".into()));
    }
    let t = inflate::inflate_zlib(zona, TOPE).map_err(|e| Fallo::Roto(format!("el trozo de cartucho no se descomprime: {e}")))?;
    if t.len() < 8 {
        return Err(Fallo::Roto("el trozo de cartucho no dice donde va".into()));
    }
    let sitio = u32::from_le_bytes([t[0], t[1], t[2], t[3]]) as usize;
    let largo = (u32::from_le_bytes([t[4], t[5], t[6], t[7]]) as usize).min(t.len() - 8);
    let fin = sitio.checked_add(largo).filter(|f| *f <= TOPE).ok_or_else(|| Fallo::Roto("un trozo cae fuera de lo que puede medir un cartucho".into()))?;
    if rom.len() < fin {
        rom.resize(fin, 0);
    }
    rom[sitio..fin].copy_from_slice(&t[8..8 + largo]);
    Ok(())
}

/// Los ultimos ficheros comunes vistos. Las canciones de un juego comparten
/// el mismo (que lleva el cartucho entero): con esto lo comparten tambien
/// en memoria, en vez de guardar cada una su copia.
static COMUNES: Mutex<Vec<Arc<Vec<u8>>>> = Mutex::new(Vec::new());

pub(crate) fn compartido(d: Vec<u8>) -> Arc<Vec<u8>> {
    let Ok(mut vistos) = COMUNES.lock() else {
        return Arc::new(d);
    };
    if let Some(v) = vistos.iter().find(|v| ***v == d) {
        return v.clone();
    }
    let nuevo = Arc::new(d);
    if vistos.len() >= 4 {
        vistos.remove(0);
    }
    vistos.push(nuevo.clone());
    nuevo
}

/// Los ficheros que forman una cancion, en el orden en que se aplican.
fn juntar(d: Arc<Vec<u8>>, hermano: &dyn Fn(&str) -> Option<Vec<u8>>, piezas: &mut Vec<Arc<Vec<u8>>>, hondura: u32) -> Result<Psf, Fallo> {
    if hondura > 8 {
        return Err(Fallo::Roto("los ficheros `_lib` se llaman unos a otros sin fin".into()));
    }
    let psf = Psf::leer_version(&d, 0x24)?;
    let otro = |nombre: &str, piezas: &mut Vec<Arc<Vec<u8>>>| -> Result<(), Fallo> {
        let o = hermano(nombre).ok_or_else(|| Fallo::Roto(format!("le falta el fichero «{nombre}», que lleva el juego y tiene que estar en la misma carpeta")))?;
        juntar(compartido(o), hermano, piezas, hondura + 1).map(|_| ()).map_err(|e| Fallo::Roto(format!("«{nombre}»: {e}")))
    };
    let bibliotecas = psf.bibliotecas();
    let antes = psf.etiqueta("_lib").is_some();
    if antes {
        otro(bibliotecas[0], piezas)?;
    }
    piezas.push(d);
    for b in bibliotecas.iter().skip(antes as usize) {
        otro(b, piezas)?;
    }
    Ok(psf)
}

/// Lee un 2SF (con los ficheros de los que dependa): el cartucho entero y
/// las etiquetas del fichero principal.
pub fn leer(d: &[u8], hermano: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<(Cartucho, Psf), Fallo> {
    let mut piezas = Vec::new();
    let psf = juntar(Arc::new(d.to_vec()), hermano, &mut piezas, 0)?;
    Ok((montar(&piezas)?, psf))
}

/// El cartucho, de sus piezas.
fn montar(piezas: &[Arc<Vec<u8>>]) -> Result<Cartucho, Fallo> {
    let mut rom = Vec::new();
    for p in piezas {
        poner_trozo(p, &mut rom)?;
    }
    if rom.len() < 0x200 {
        return Err(Fallo::Roto("no trae el cartucho".into()));
    }
    let le32 = |i: usize| u32::from_le_bytes([rom[i], rom[i + 1], rom[i + 2], rom[i + 3]]);
    let programa = |i: usize| Programa { en_rom: le32(i), entrada: le32(i + 4), carga: le32(i + 8), largo: le32(i + 12) };
    let (arm9, arm7) = (programa(0x20), programa(0x30));
    for (p, cual) in [(&arm9, "principal"), (&arm7, "de sonido")] {
        if p.en_rom as usize + p.largo as usize > rom.len() || p.largo == 0 {
            return Err(Fallo::Roto(format!("el programa {cual} del cartucho no esta entero")));
        }
    }
    let titulo = String::from_utf8_lossy(&rom[..12]).trim_end_matches('\0').trim().to_string();
    Ok(Cartucho { rom, titulo, arm9, arm7 })
}

/// Una cancion 2SF.
pub struct Dsf {
    /// Los ficheros que la forman. La consola no se monta hasta que hace
    /// falta, y el fichero comun se comparte con las demas del juego.
    piezas: Vec<Arc<Vec<u8>>>,
    /// Cuanto se frena cada procesador (lo dicen las etiquetas).
    freno: [u32; 2],
    consola: Option<Box<Consola>>,
    rota: bool,
    volumen: i64,
    dura: Option<u64>,
    fundido: u64,
    hechas: u64,
    ficha: Ficha,
}

impl Dsf {
    pub fn abrir(d: &[u8], hermano: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Dsf, Fallo> {
        let mut piezas = Vec::new();
        let psf = juntar(Arc::new(d.to_vec()), hermano, &mut piezas, 0)?;
        // Se monta una vez para comprobarlo (y se suelta).
        let cartucho = montar(&piezas)?;
        if !psf.reservado.is_empty() {
            crate::warn!("nds", "trae una foto del estado de la consola: no se usa, se arranca el juego desde el principio");
        }
        let numero = |n: &str| psf.etiqueta(n).and_then(|t| t.trim().parse::<u32>().ok());
        let comun = numero("_clockdown").unwrap_or(0);
        let freno = [numero("_vio2sf_arm9_clockdown_level").filter(|v| *v > 0).unwrap_or(comun), numero("_vio2sf_arm7_clockdown_level").filter(|v| *v > 0).unwrap_or(comun)];
        let e = |n: &str| psf.etiqueta(n).unwrap_or("").to_string();
        let mut ficha = Ficha { formato: "2SF (Nintendo DS)".into(), titulo: e("title"), juego: e("game"), autor: e("artist"), sistema: "Nintendo DS".into(), ..Default::default() };
        if ficha.juego.is_empty() {
            ficha.juego = cartucho.titulo.clone();
        }
        let (mut dura, mut fundido) = (None, 0u64);
        if let Some(ms) = psf.milisegundos("length").filter(|ms| *ms > 0) {
            fundido = psf.milisegundos("fade").unwrap_or(0).min(60_000) * HZ as u64 / 1000;
            dura = Some(ms * HZ as u64 / 1000 + fundido);
        }
        ficha.muestras = dura;
        let volumen = psf.etiqueta("volume").and_then(|t| t.trim().replace(',', ".").parse::<f64>().ok()).filter(|v| *v > 0.0 && *v <= 16.0).unwrap_or(1.0);
        Ok(Dsf { piezas, freno, consola: None, rota: false, volumen: (volumen * 4096.0) as i64, dura, fundido, hechas: 0, ficha })
    }

    fn siguiente(&mut self) -> Option<(i16, i16)> {
        if self.rota {
            return None;
        }
        if self.consola.is_none() {
            match montar(&self.piezas) {
                Ok(c) => {
                    crate::info!("nds", "«{}»: cartucho «{}» de {} bytes; frenos {:?}", self.ficha.titulo, c.titulo, c.rom.len(), self.freno);
                    self.consola = Some(Box::new(Consola::arrancar(&c, self.freno)));
                }
                Err(e) => {
                    crate::warn!("nds", "«{}» no se puede montar: {e}", self.ficha.titulo);
                    self.rota = true;
                    return None;
                }
            }
        }
        let c = self.consola.as_mut()?;
        while c.salida.is_empty() {
            c.linea();
        }
        // Si en veinte segundos el juego no ha tocado una nota, no lo hara.
        if c.m.spu.notas == 0 && self.hechas > 20 * HZ as u64 {
            crate::warn!("nds", "«{}»: el juego no toca nada (cosas que no se saben hacer: {}; llamadas al sistema: {:?})", self.ficha.titulo, c.rarezas(), c.m.llamadas);
            self.rota = true;
            return None;
        }
        c.salida.pop_front()
    }

    #[cfg(test)]
    pub(crate) fn consola(&mut self) -> Option<&mut Consola> {
        self.consola.as_deref_mut()
    }
}

impl Cancion for Dsf {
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
            let Some(m) = self.siguiente() else { break };
            let (mut l, mut r) = ((m.0 as i64 * self.volumen) >> 12, (m.1 as i64 * self.volumen) >> 12);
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
        self.consola = None;
        self.rota = false;
        self.hechas = 0;
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Un fichero 2SF que pone `datos` en `sitio` del cartucho.
    pub fn dos_sf(sitio: u32, datos: &[u8], etiquetas: &str) -> Vec<u8> {
        let mut t = sitio.to_le_bytes().to_vec();
        t.extend((datos.len() as u32).to_le_bytes());
        t.extend(datos);
        let z = crate::psf::pruebas::zlib(&t);
        let mut d = b"PSF\x24".to_vec();
        d.extend(0u32.to_le_bytes());
        d.extend((z.len() as u32).to_le_bytes());
        d.extend(inflate::crc32(&z).to_le_bytes());
        d.extend(z);
        if !etiquetas.is_empty() {
            d.extend(b"[TAG]");
            d.extend(etiquetas.as_bytes());
        }
        d
    }

    /// Un cartucho minimo: la cabecera y dos programas de 16 bytes.
    pub fn cartucho() -> Vec<u8> {
        let mut r = vec![0u8; 0x300];
        r[..12].copy_from_slice(b"JUEGO PRUEBA");
        for (i, v) in [(0x20, 0x200u32), (0x24, 0x0200_0800), (0x28, 0x0200_0000), (0x2C, 16), (0x30, 0x280), (0x34, 0x0238_0000), (0x38, 0x0238_0000), (0x3C, 16)] {
            r[i..i + 4].copy_from_slice(&v.to_le_bytes());
        }
        r
    }

    /// Un 2SF entero cuyo juego enciende una onda cuadrada de 440 Hz.
    pub fn dsf_que_suena(etiquetas: &str) -> Vec<u8> {
        let mut r = cartucho();
        r[0x2C..0x30].copy_from_slice(&4u32.to_le_bytes());
        r[0x3C..0x40].copy_from_slice(&44u32.to_le_bytes());
        // El principal no hace nada.
        r[0x200..0x204].copy_from_slice(&0xEAFF_FFFEu32.to_le_bytes());
        let sonido: [u32; 11] = [
            0xE3A0_0301, // mov r0, #0x04000000
            0xE280_0B01, // add r0, r0, #0x400
            0xE3A0_107F, // mov r1, #0x7F
            0xE580_1100, // str r1, [r0, #0x100]   (el volumen general)
            0xE59F_100C, // ldr r1, [pc, #0xC]
            0xE580_1088, // str r1, [r0, #0x88]    (el temporizador del canal 8)
            0xE59F_1008, // ldr r1, [pc, #8]
            0xE580_1080, // str r1, [r0, #0x80]    (y a sonar)
            0xEAFF_FFFE, // b .
            0x0000_ED67, // 440 Hz por ocho pasos
            0xE340_007F, // onda cuadrada, mitad y mitad, en el centro, a tope
        ];
        for (k, w) in sonido.iter().enumerate() {
            r[0x280 + k * 4..0x284 + k * 4].copy_from_slice(&w.to_le_bytes());
        }
        dos_sf(0, &r, etiquetas)
    }

    #[test]
    fn un_2sf_suena_dura_lo_que_dice_y_se_repite_igual() {
        let d = dsf_que_suena("title=La\ngame=Prueba\nlength=0:02\nfade=1\n");
        let mut c = crate::abrir(&d).unwrap();
        assert_eq!((c.ficha().titulo.as_str(), c.ficha().sistema.as_str(), c.ficha().segundos()), ("La", "Nintendo DS", Some(3.0)));
        let mut v = vec![0i16; HZ as usize * 8];
        assert_eq!(c.tocar(&mut v), HZ as usize * 3);
        let f = crate::pruebas_comunes::frecuencia(&v[..HZ as usize * 4], 0);
        assert!((f - 440.0).abs() < 1.5, "{f}");
        // Al final se va apagando.
        let nivel = |t: &[i16]| t.iter().map(|x| x.unsigned_abs() as u32).max().unwrap();
        assert!(nivel(&v[HZ as usize * 2..HZ as usize * 3]) > 15000 && nivel(&v[HZ as usize * 6 - 2000..HZ as usize * 6]) < 600);
        // Y vuelta a empezar, sale lo mismo.
        c.reiniciar();
        let mut w = vec![0i16; HZ as usize * 8];
        assert_eq!(c.tocar(&mut w), HZ as usize * 3);
        assert!(v == w);
        // El mini con su fichero comun, igual que el entero.
        let comun = dsf_que_suena("");
        let mini = dos_sf(0x2F0, &[0, 0], "_lib=j.2sflib\nlength=0:01\n");
        let mut m = crate::abrir_con(&mini, &|n| (n == "j.2sflib").then(|| comun.clone())).unwrap();
        let mut x = vec![0i16; HZ as usize * 2];
        assert_eq!(m.tocar(&mut x), HZ as usize);
        assert!(x[..] == v[..HZ as usize * 2]);
        assert!(matches!(crate::abrir(&mini), Err(Fallo::Roto(_))));
    }

    #[test]
    fn el_cartucho_se_junta_de_sus_trozos() {
        let comun = dos_sf(0, &cartucho(), "");
        let mini = dos_sf(0x2F0, &[7, 0], "_lib=juego.2sflib\ntitle=Una cancion\nlength=1:30\n");
        assert!(es_2sf(&mini));
        let (c, psf) = leer(&mini, &|n| (n == "juego.2sflib").then(|| comun.clone())).unwrap();
        assert_eq!(c.titulo, "JUEGO PRUEBA");
        assert_eq!(c.arm9, Programa { en_rom: 0x200, entrada: 0x0200_0800, carga: 0x0200_0000, largo: 16 });
        assert_eq!(c.arm7.carga, 0x0238_0000);
        // Lo del mini va encima de lo del fichero comun.
        assert_eq!(&c.rom[0x2F0..0x2F2], &[7, 0]);
        assert_eq!(psf.etiqueta("title"), Some("Una cancion"));
        // Sin el fichero comun, se dice cual falta; y roto, tambien.
        assert!(matches!(leer(&mini, &|_| None), Err(Fallo::Roto(ref m)) if m.contains("juego.2sflib")));
        let mut malo = comun.clone();
        let n = malo.len();
        malo[n - 3] ^= 0x55;
        assert!(matches!(leer(&malo, &|_| None), Err(Fallo::Roto(_))));
    }
}

#[cfg(test)]
mod de_verdad {
    use super::*;

    /// Diagnostico con un juego de verdad: `DSF=<fichero .mini2sf o .2sf>`
    /// (y `SEGUNDOS=n`, `WAV=<salida>`, `CORTO=1` para una sola linea).
    #[test]
    #[ignore]
    fn mirar_2sf() {
        let ruta = std::path::PathBuf::from(std::env::var("DSF").expect("DSF=<fichero>"));
        let d = std::fs::read(&ruta).unwrap();
        let carpeta = ruta.parent().unwrap().to_path_buf();
        let segundos: usize = std::env::var("SEGUNDOS").ok().and_then(|s| s.parse().ok()).unwrap_or(10);
        let mut c = match Dsf::abrir(&d, &|n| std::fs::read(carpeta.join(n)).ok()) {
            Ok(c) => c,
            Err(e) => {
                println!("{}: NO ABRE: {e:?}", ruta.display());
                return;
            }
        };
        let antes = std::time::Instant::now();
        let mut todo = vec![0i16; segundos * HZ as usize * 2];
        if std::env::var("ESPIA").is_ok() {
            c.tocar(&mut todo[..2]);
            let k = c.consola().unwrap();
            k.m.espia = true;
            k.cpu[0].rastro = Some(Default::default());
            k.cpu[1].rastro = Some(Default::default());
        }
        let n = c.tocar(&mut todo);
        todo.truncate(n * 2);
        let tardo = antes.elapsed().as_secs_f64();
        let pico = todo.iter().map(|x| x.unsigned_abs()).max().unwrap_or(0);
        let primera = todo.chunks(2).position(|p| p[0] != 0 || p[1] != 0).map(|p| p as f64 / HZ as f64);
        let topes = todo.iter().filter(|x| x.unsigned_abs() >= 32767).count();
        let titulo = c.ficha().titulo.clone();
        let (notas, rarezas, llamadas, pcs) = match c.consola() {
            Some(k) => (k.m.spu.notas, [k.cpu[0].rarezas, k.cpu[1].rarezas, k.m.rarezas], k.m.llamadas, [k.cpu[0].pc, k.cpu[1].pc]),
            None => (0, [0; 3], [0; 2], [0; 2]),
        };
        if std::env::var("CORTO").is_ok() {
            println!("{:<44.44} {:5.1}s x{:<5.1} pico {:5} topes {:4} notas {:5} empieza {:?} raras {:?}", titulo, n as f64 / HZ as f64, n as f64 / HZ as f64 / tardo, pico, topes, notas, primera.map(|p| (p * 100.0).round() / 100.0), rarezas);
        } else {
            println!("«{titulo}»: {} muestras ({:.1} s) en {tardo:.2} s (x{:.1})", n, n as f64 / HZ as f64, n as f64 / HZ as f64 / tardo);
            println!("pico {pico}, muestras en el tope {topes}, primera con sonido en {primera:?} s, notas empezadas {notas}");
            println!("cosas que no se saben hacer (principal, sonido, consola): {rarezas:?}; llamadas al sistema {llamadas:?}; procesadores en {pcs:08X?}");
        }
        if let Some(k) = c.consola().filter(|k| k.m.espia) {
            for (cual, nombre) in ["principal", "sonido"].iter().enumerate() {
                let llamadas: Vec<_> = k.m.por_llamada[cual].iter().enumerate().filter(|(_, n)| **n > 0).map(|(i, n)| format!("{i:#04X}x{n}")).collect();
                println!("{nombre}: llamadas {llamadas:?}; r0-r3 {:08X?} lr {:08X} cpsr {:08X} parado {}", &k.cpu[cual].r[..4], k.cpu[cual].r[14], k.cpu[cual].cpsr, k.cpu[cual].parado);
                let saltos: Vec<_> = k.cpu[cual].rastro.iter().flat_map(|r| r.iter()).map(|(de, a)| format!("{de:08X}>{a:08X}")).collect();
                println!("   ultimos saltos: {}", saltos[saltos.len().saturating_sub(120)..].join(" "));
                for ((de, escribe, dir), (veces, valor)) in &k.m.registros {
                    if *de == cual {
                        println!("   {} {dir:08X} x{veces:<9} ultimo {valor:08X}", if *escribe { "escribe" } else { "lee    " });
                    }
                }
            }
        }
        if let Ok(wav) = std::env::var("WAV") {
            let mut f = Vec::new();
            let bytes = todo.len() as u32 * 2;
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
            for m in &todo {
                f.extend(m.to_le_bytes());
            }
            std::fs::write(wav, f).unwrap();
        }
    }
}
