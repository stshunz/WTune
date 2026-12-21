//! El formato DSF: la musica de un juego de Dreamcast (o de la placa NAOMI).
//! Dentro va el programa de sonido del juego, el que corre en el ARM7 que
//! acompana al chip AICA, con sus muestras: se carga en la memoria de
//! sonido, se arranca y suena. Un fichero puede nombrar otros (`_lib`) con
//! lo comun a varias canciones.
//!
//! La consola es poca cosa: el procesador (el mismo de `arm.rs`), ocho
//! megas de memoria y el chip (`aica.rs`), que le interrumpe con sus
//! temporizadores. Los tiempos son los de Highly Theoretical.
//!
//! El formato SSF, el de la Saturn, es el mismo con otro numero y otra
//! maquina dentro (`saturn.rs`): aqui se abren los dos.

use std::sync::Arc;

use crate::aica::Aica;
use crate::arm::{Arm, BusArm, Evento, MODO_SVC};
use crate::inflate;
use crate::psf::Psf;
use crate::{Cancion, Fallo, Ficha, HZ};

const RAM: usize = 0x80_0000;
/// Las instrucciones que da tiempo a ejecutar por muestra de sonido (128
/// ciclos, a dos por instruccion).
const INSTRUCCIONES_POR_MUESTRA: u32 = 64;

pub fn es_dsf(d: &[u8]) -> bool {
    d.len() > 16 && d.starts_with(b"PSF\x12")
}

pub fn es_ssf(d: &[u8]) -> bool {
    d.len() > 16 && d.starts_with(b"PSF\x11")
}

/// La parte de sonido de una consola, andando: lo que una cancion de
/// estas necesita de ella.
pub trait Sonido {
    /// Lo que dura una muestra: el procesador y luego el chip.
    fn muestra(&mut self) -> (i16, i16);
    /// Las notas que ha empezado el programa.
    fn notas(&self) -> u64;
    /// Como va, para el registro: lo que no conoce, por donde va.
    fn estado(&self) -> String;
}

/// La zona de programa de un fichero de la familia PSF, descomprimida.
pub(crate) fn programa_de(d: &[u8], tope: usize) -> Result<Vec<u8>, Fallo> {
    let le32 = |i: usize| u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
    let (reservado, comprimido, crc) = (le32(4), le32(8), le32(12) as u32);
    if comprimido == 0 {
        return Ok(Vec::new());
    }
    let zona = 16usize.checked_add(reservado).and_then(|e| d.get(e..e.checked_add(comprimido)?)).ok_or_else(|| Fallo::Roto("el programa se sale del fichero".into()))?;
    if inflate::crc32(zona) != crc {
        return Err(Fallo::Roto("el programa no pasa su comprobacion (CRC)".into()));
    }
    inflate::inflate_zlib(zona, tope).map_err(|e| Fallo::Roto(format!("el programa no se descomprime: {e}")))
}

/// Los ficheros que forman una cancion, en el orden en que se cargan.
pub(crate) fn juntar(d: Arc<Vec<u8>>, version: u8, hermano: &dyn Fn(&str) -> Option<Vec<u8>>, piezas: &mut Vec<Arc<Vec<u8>>>, hondura: u32) -> Result<Psf, Fallo> {
    if hondura > 8 {
        return Err(Fallo::Roto("los ficheros `_lib` se llaman unos a otros sin fin".into()));
    }
    let psf = Psf::leer_version(&d, version)?;
    let otro = |nombre: &str, piezas: &mut Vec<Arc<Vec<u8>>>| -> Result<(), Fallo> {
        let o = hermano(nombre).ok_or_else(|| Fallo::Roto(format!("le falta el fichero «{nombre}», que tiene que estar en la misma carpeta")))?;
        juntar(crate::nds::compartido(o), version, hermano, piezas, hondura + 1).map(|_| ()).map_err(|e| Fallo::Roto(format!("«{nombre}»: {e}")))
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

/// La memoria de sonido con todas las piezas cargadas: cada una dice en
/// sus cuatro primeros bytes donde va.
fn cargar(piezas: &[Arc<Vec<u8>>], tam: usize) -> Result<Vec<u8>, Fallo> {
    let mut ram = vec![0u8; tam];
    let mut algo = false;
    for p in piezas {
        let t = programa_de(p, RAM + 4)?;
        if t.len() < 4 {
            continue;
        }
        // Lo que no quepa en la memoria se deja fuera (hay ficheros de
        // Saturn que traen mas de lo que cabe): no da la vuelta y pisa el
        // principio.
        let en = (u32::from_le_bytes([t[0], t[1], t[2], t[3]]) & 0x7F_FFFF) as usize;
        for (k, b) in t[4..].iter().enumerate().take(tam.saturating_sub(en)) {
            ram[en + k] = *b;
        }
        algo |= t.len() > 4;
    }
    if !algo {
        return Err(Fallo::Roto("no trae programa".into()));
    }
    Ok(ram)
}

struct Maquina {
    ram: Vec<u8>,
    aica: Aica,
}

impl BusArm for Maquina {
    #[inline]
    fn leer8(&mut self, d: u32) -> u8 {
        if d < RAM as u32 {
            self.ram[d as usize]
        } else if d < 0x81_0000 {
            (self.aica.leer(d & 0xFFFC) >> ((d & 3) * 8)) as u8
        } else {
            0
        }
    }
    #[inline]
    fn leer16(&mut self, d: u32) -> u16 {
        let d = d & !1;
        if d < RAM as u32 {
            u16::from_le_bytes([self.ram[d as usize], self.ram[d as usize + 1]])
        } else if d < 0x81_0000 {
            (self.aica.leer(d & 0xFFFC) >> ((d & 2) * 8)) as u16
        } else {
            0
        }
    }
    #[inline]
    fn leer32(&mut self, d: u32) -> u32 {
        let d = (d & !3) as usize;
        if d < RAM {
            u32::from_le_bytes([self.ram[d], self.ram[d + 1], self.ram[d + 2], self.ram[d + 3]])
        } else if d < 0x81_0000 {
            self.aica.leer(d as u32 & 0xFFFC)
        } else {
            0
        }
    }
    #[inline]
    fn escribir8(&mut self, d: u32, v: u8) {
        if d < RAM as u32 {
            self.ram[d as usize] = v;
        } else if d < 0x81_0000 {
            self.aica.escribir(d & 0xFFFC, (v as u32) << ((d & 3) * 8), 0xFF << ((d & 3) * 8));
        }
    }
    #[inline]
    fn escribir16(&mut self, d: u32, v: u16) {
        let d = d & !1;
        if d < RAM as u32 {
            self.ram[d as usize..d as usize + 2].copy_from_slice(&v.to_le_bytes());
        } else if d < 0x81_0000 {
            self.aica.escribir(d & 0xFFFC, (v as u32) << ((d & 2) * 8), 0xFFFF << ((d & 2) * 8));
        }
    }
    #[inline]
    fn escribir32(&mut self, d: u32, v: u32) {
        let d = (d & !3) as usize;
        if d < RAM {
            self.ram[d..d + 4].copy_from_slice(&v.to_le_bytes());
        } else if d < 0x81_0000 {
            self.aica.escribir(d as u32 & 0xFFFC, v, 0xFFFF_FFFF);
        }
    }
}

pub struct Consola {
    m: Maquina,
    pub cpu: Arm,
    /// Llamadas al sistema que ha hecho el programa (no deberia).
    pub llamadas: u64,
}

impl Consola {
    fn arrancar(ram: Vec<u8>) -> Consola {
        let mut cpu = Arm::nuevo(false);
        // Como al encenderse: en modo supervisor, por la direccion cero.
        cpu.poner_cpsr(MODO_SVC);
        cpu.pc = 0;
        Consola { m: Maquina { ram, aica: Aica::nuevo() }, cpu, llamadas: 0 }
    }

}

impl Sonido for Consola {
    fn muestra(&mut self) -> (i16, i16) {
        for _ in 0..INSTRUCCIONES_POR_MUESTRA {
            if self.m.aica.inton != 0 && self.cpu.admite_fiq() {
                self.cpu.fiq();
            }
            if let Evento::Swi(_) = self.cpu.paso(&mut self.m) {
                // No hay BIOS: va a su vector, como en la maquina.
                self.llamadas += 1;
                let vuelta = self.cpu.pc;
                self.cpu.excepcion(MODO_SVC, 8, vuelta);
            }
        }
        let Maquina { ram, aica } = &mut self.m;
        aica.muestra(ram)
    }

    fn notas(&self) -> u64 {
        self.m.aica.notas
    }

    fn estado(&self) -> String {
        format!("instrucciones que no conoce: {}; llamadas al sistema: {}; suenan {} canales; va por {:06X}", self.cpu.rarezas, self.llamadas, self.m.aica.sonando(), self.cpu.pc)
    }
}

/// Una cancion DSF (Dreamcast) o SSF (Saturn).
pub struct Dsf {
    piezas: Vec<Arc<Vec<u8>>>,
    /// De que maquina es: el numero de su PSF (0x11 Saturn, 0x12
    /// Dreamcast, 0x22 Game Boy Advance).
    clase: u8,
    consola: Option<Box<dyn Sonido>>,
    rota: bool,
    volumen: i64,
    dura: Option<u64>,
    fundido: u64,
    hechas: u64,
    ficha: Ficha,
}

impl Dsf {
    pub fn abrir(d: &[u8], hermano: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Dsf, Fallo> {
        let clase = d.get(3).copied().unwrap_or(0);
        let mut piezas = Vec::new();
        let psf = juntar(Arc::new(d.to_vec()), clase, hermano, &mut piezas, 0)?;
        // Se carga una vez para comprobarlo (y se suelta).
        match clase {
            0x22 => drop(crate::gba::Consola::arrancar(&piezas)?),
            0x11 => drop(cargar(&piezas, crate::saturn::RAM)?),
            _ => drop(cargar(&piezas, RAM)?),
        }
        let e = |n: &str| psf.etiqueta(n).unwrap_or("").to_string();
        let (formato, sistema) = match clase {
            0x22 => ("GSF (Game Boy Advance)", "Game Boy Advance"),
            0x11 => ("SSF (Saturn)", "Saturn"),
            _ => ("DSF (Dreamcast)", "Dreamcast"),
        };
        let mut ficha = Ficha { formato: formato.into(), titulo: e("title"), juego: e("game"), autor: e("artist"), sistema: sistema.into(), ..Default::default() };
        let (mut dura, mut fundido) = (None, 0u64);
        if let Some(ms) = psf.milisegundos("length").filter(|ms| *ms > 0) {
            fundido = psf.milisegundos("fade").unwrap_or(0).min(60_000) * HZ as u64 / 1000;
            dura = Some(ms * HZ as u64 / 1000 + fundido);
        }
        ficha.muestras = dura;
        let volumen = psf.etiqueta("volume").and_then(|t| t.trim().replace(',', ".").parse::<f64>().ok()).filter(|v| *v > 0.0 && *v <= 16.0).unwrap_or(1.0);
        Ok(Dsf { piezas, clase, consola: None, rota: false, volumen: (volumen * 4096.0) as i64, dura, fundido, hechas: 0, ficha })
    }

    fn siguiente(&mut self) -> Option<(i16, i16)> {
        if self.rota {
            return None;
        }
        if self.consola.is_none() {
            let montada: Result<Box<dyn Sonido>, Fallo> = match self.clase {
                0x22 => crate::gba::Consola::arrancar(&self.piezas).map(|c| Box::new(c) as Box<dyn Sonido>),
                0x11 => cargar(&self.piezas, crate::saturn::RAM).map(|ram| Box::new(crate::saturn::Consola::arrancar(ram)) as Box<dyn Sonido>),
                _ => cargar(&self.piezas, RAM).map(|ram| Box::new(Consola::arrancar(ram)) as Box<dyn Sonido>),
            };
            match montada {
                Ok(c) => self.consola = Some(c),
                Err(e) => {
                    crate::warn!("dreamcast", "«{}» no se puede montar: {e}", self.ficha.titulo);
                    self.rota = true;
                    return None;
                }
            }
        }
        let c = self.consola.as_mut()?;
        let m = c.muestra();
        // Si en veinte segundos el programa no ha tocado una nota, no lo hara.
        if c.notas() == 0 && self.hechas > 20 * HZ as u64 {
            crate::warn!("dreamcast", "«{}»: el programa no toca nada ({})", self.ficha.titulo, c.estado());
            self.rota = true;
            return None;
        }
        Some(m)
    }

    #[cfg(test)]
    pub(crate) fn consola(&mut self) -> Option<&mut Box<dyn Sonido>> {
        self.consola.as_mut()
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

    /// Un fichero de la familia PSF con este programa (su direccion de
    /// carga delante).
    pub fn fichero(version: u8, en: u32, datos: &[u8], etiquetas: &str) -> Vec<u8> {
        let mut t = en.to_le_bytes().to_vec();
        t.extend(datos);
        let z = crate::psf::pruebas::zlib(&t);
        let mut d = vec![b'P', b'S', b'F', version];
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

    /// Un DSF cuyo programa pone a sonar una onda cuadrada de 441 Hz que
    /// lleva detras (en 0x1000).
    pub fn dsf_que_suena(etiquetas: &str) -> Vec<u8> {
        // Cada pareja: que se escribe y en que registro del chip (el
        // programa las recorre: ldr, ldr, str).
        let escrituras: [(u32, u32); 9] = [
            (0x000F, 0x2800), // volumen general
            (0x1000, 0x0004), // donde esta la muestra
            (0x0000, 0x0008),
            (100, 0x000C), // lo que mide
            (0x001F, 0x0010), // ataque al instante
            (0x001F, 0x0014),
            (0x0F00, 0x0024), // directo, a tope, en el centro
            (0x0020, 0x0028), // sin filtro
            (0xC200, 0x0000), // en bucle, y a sonar
        ];
        let mut programa: Vec<u32> = vec![
            0xE3A0_0502, // mov r0, #0x00800000
            0xE28F_1018, // add r1, pc, #0x18      -> la tabla
            0xE3A0_4009, // mov r4, #9
            0xE491_2004, // otra: ldr r2, [r1], #4
            0xE491_3004, // ldr r3, [r1], #4
            0xE780_2003, // str r2, [r0, r3]
            0xE254_4001, // subs r4, r4, #1
            0x1AFF_FFFA, // bne otra
            0xEAFF_FFFE, // b .
        ];
        for (v, r) in escrituras {
            programa.extend([v, r]);
        }
        let mut datos: Vec<u8> = programa.iter().flat_map(|w| w.to_le_bytes()).collect();
        datos.resize(0x1000, 0);
        for i in 0..100 {
            datos.extend((if i < 50 { 12000i16 } else { -12000 }).to_le_bytes());
        }
        fichero(0x12, 0, &datos, etiquetas)
    }

    #[test]
    fn un_dsf_suena_dura_lo_que_dice_y_se_reparte_en_ficheros() {
        let d = dsf_que_suena("title=La\ngame=Prueba\nlength=0:02\nfade=1\n");
        assert!(es_dsf(&d));
        let mut c = crate::abrir(&d).unwrap();
        assert_eq!((c.ficha().titulo.as_str(), c.ficha().sistema.as_str(), c.ficha().segundos()), ("La", "Dreamcast", Some(3.0)));
        let mut v = vec![0i16; HZ as usize * 8];
        assert_eq!(c.tocar(&mut v), HZ as usize * 3);
        let f = crate::pruebas_comunes::frecuencia(&v[..HZ as usize * 4], 0);
        assert!((f - 441.0).abs() < 1.5, "{f}");
        let nivel = |t: &[i16]| t.iter().map(|x| x.unsigned_abs() as u32).max().unwrap();
        assert!(nivel(&v[HZ as usize..HZ as usize * 2]) > 8000 && nivel(&v[HZ as usize * 6 - 2000..HZ as usize * 6]) < 600);
        c.reiniciar();
        let mut w = vec![0i16; HZ as usize * 8];
        assert_eq!(c.tocar(&mut w), HZ as usize * 3);
        assert!(v == w);
        // La muestra en un fichero comun y el programa en el suyo: igual.
        let entero = programa_de(&d, RAM).unwrap();
        let comun = fichero(0x12, 0x1000, &entero[4 + 0x1000..], "");
        let suyo = fichero(0x12, 0, &entero[4..4 + 0x100], "_lib=muestras.dsflib\nlength=0:01\n");
        let mut m = crate::abrir_con(&suyo, &|n| (n == "muestras.dsflib").then(|| comun.clone())).unwrap();
        let mut x = vec![0i16; HZ as usize * 2];
        assert_eq!(m.tocar(&mut x), HZ as usize);
        assert!(x[..] == v[..HZ as usize * 2]);
        assert!(matches!(crate::abrir(&suyo), Err(Fallo::Roto(ref t)) if t.contains("muestras.dsflib")));
    }

    /// Diagnostico con un juego de verdad: `DSF=<fichero>` (y `SEGUNDOS=n`,
    /// `WAV=<salida>`, `CORTO=1`).
    #[test]
    #[ignore]
    fn mirar_dsf() {
        let ruta = std::path::PathBuf::from(std::env::var("DSF").expect("DSF=<fichero>"));
        let d = std::fs::read(&ruta).unwrap();
        let carpeta = ruta.parent().unwrap().to_path_buf();
        let segundos: usize = std::env::var("SEGUNDOS").ok().and_then(|s| s.parse().ok()).unwrap_or(10);
        let nombre = ruta.file_name().unwrap().to_string_lossy().into_owned();
        let mut c = match Dsf::abrir(&d, &|n| std::fs::read(carpeta.join(n)).ok()) {
            Ok(c) => c,
            Err(e) => {
                println!("{nombre}: NO ABRE: {e:?}");
                return;
            }
        };
        let antes = std::time::Instant::now();
        let mut todo = vec![0i16; segundos * HZ as usize * 2];
        let n = c.tocar(&mut todo);
        todo.truncate(n * 2);
        let tardo = antes.elapsed().as_secs_f64();
        let pico = todo.iter().map(|x| x.unsigned_abs()).max().unwrap_or(0);
        let primera = todo.chunks(2).position(|p| p[0] != 0 || p[1] != 0).map(|p| (p as f64 / HZ as f64 * 100.0).round() / 100.0);
        let topes = todo.iter().filter(|x| x.unsigned_abs() >= 32767).count();
        let titulo = if c.ficha().titulo.is_empty() { nombre } else { c.ficha().titulo.clone() };
        let (notas, estado) = c.consola().map(|k| (k.notas(), k.estado())).unwrap_or_default();
        println!("{:<34.34} {:5.1}s x{:<5.1} pico {:5} topes {:4} notas {:5} empieza {:?} | {estado}", titulo, n as f64 / HZ as f64, n as f64 / HZ as f64 / tardo, pico, topes, notas, primera);
        if let Ok(wav) = std::env::var("WAV") {
            crate::wav::escribir(std::path::Path::new(&wav), &todo, HZ).unwrap();
        }
    }
}
