//! El formato PSF: la musica de un juego de PlayStation. Dentro va el
//! programa del juego recortado a lo que toca la musica (un ejecutable de
//! la consola, comprimido) y unas etiquetas con el titulo, el autor y lo
//! que dura. Un `.minipsf` lleva solo lo propio de una cancion y nombra el
//! fichero (`_lib`) que tiene el programa comun a todas.
//!
//! El fichero: `PSF`, la version (1 es PlayStation), el tamano de una zona
//! reservada, el del programa comprimido y su CRC; la zona reservada, el
//! programa (zlib) y, al final, `[TAG]` y las etiquetas, una por linea.
//!
//! Esto abre el fichero, lo comprueba, descomprime el programa y lee las
//! etiquetas. Quien lo hace sonar es `psx.rs` (la consola), con la CPU de
//! `r3000.rs` y el chip de sonido de `spu.rs`.

use crate::inflate;
use crate::Fallo;

/// Lo mas que puede ocupar el programa: los 2 MB de la consola y su
/// cabecera.
const LIMITE: usize = 0x20_0800;

pub fn es_psf(d: &[u8]) -> bool {
    d.len() > 16 && d.starts_with(b"PSF\x01")
}

/// El ejecutable de un PSF: donde se carga, por donde empieza y su pila.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Programa {
    pub pc: u32,
    pub gp: u32,
    pub sp: u32,
    /// La direccion de carga y lo que se carga en ella.
    pub destino: u32,
    pub cuerpo: Vec<u8>,
    /// Si es de una consola europea (50 imagenes por segundo).
    pub europea: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Psf {
    /// Nada si el fichero no trae programa (solo etiquetas).
    pub programa: Option<Programa>,
    pub etiquetas: Vec<(String, String)>,
    /// La zona reservada, tal cual: en los PSF de PlayStation va vacia; en
    /// otros de la familia (los USF de Nintendo 64) lleva lo principal.
    pub reservado: Vec<u8>,
}

impl Psf {
    pub fn leer(d: &[u8]) -> Result<Psf, Fallo> {
        Self::leer_version(d, 1)
    }

    /// Lee un fichero de la familia PSF de la version que se diga (1 es
    /// PlayStation; 0x21, Nintendo 64). El programa de dentro solo se
    /// interpreta en los de PlayStation.
    pub fn leer_version(d: &[u8], version: u8) -> Result<Psf, Fallo> {
        if d.len() <= 16 || !d.starts_with(b"PSF") || d[3] != version {
            return Err(Fallo::Desconocido);
        }
        let le32 = |i: usize| u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
        let (reservado, comprimido, crc) = (le32(4), le32(8), le32(12) as u32);
        let empieza = 16usize.checked_add(reservado).filter(|e| *e <= d.len()).ok_or_else(|| Fallo::Roto("la zona reservada se sale del fichero".into()))?;
        let acaba = empieza.checked_add(comprimido).filter(|a| *a <= d.len()).ok_or_else(|| Fallo::Roto("el programa se sale del fichero".into()))?;
        let programa = if comprimido == 0 || version != 1 {
            None
        } else {
            let zona = &d[empieza..acaba];
            if inflate::crc32(zona) != crc {
                return Err(Fallo::Roto("el programa no pasa su comprobacion (CRC)".into()));
            }
            let exe = inflate::inflate_zlib(zona, LIMITE).map_err(|e| Fallo::Roto(format!("el programa no se descomprime: {e}")))?;
            Some(Self::programa_de(&exe)?)
        };
        // Las etiquetas: lineas `nombre=valor`. Las que se repiten son
        // lineas del mismo texto.
        let mut etiquetas: Vec<(String, String)> = Vec::new();
        if let Some(texto) = d.get(acaba..).filter(|t| t.starts_with(b"[TAG]")) {
            for linea in String::from_utf8_lossy(&texto[5..]).lines() {
                let Some((nombre, valor)) = linea.split_once('=') else { continue };
                let (nombre, valor) = (nombre.trim().to_lowercase(), valor.trim().to_string());
                match etiquetas.iter_mut().find(|(n, _)| *n == nombre) {
                    Some((_, v)) => {
                        v.push('\n');
                        v.push_str(&valor);
                    }
                    None => etiquetas.push((nombre, valor)),
                }
            }
        }
        Ok(Psf { programa, etiquetas, reservado: d[16..empieza].to_vec() })
    }

    /// El ejecutable de la consola: una cabecera de 2 KB (`PS-X EXE`, por
    /// donde empieza, donde se carga y cuanto ocupa, la pila) y el cuerpo.
    fn programa_de(exe: &[u8]) -> Result<Programa, Fallo> {
        if exe.len() < 0x800 || !exe.starts_with(b"PS-X EXE") {
            return Err(Fallo::Roto("lo de dentro no es un programa de PlayStation".into()));
        }
        let le32 = |i: usize| u32::from_le_bytes([exe[i], exe[i + 1], exe[i + 2], exe[i + 3]]);
        // Muchos PSF dicen mal el tamano: manda lo que hay de verdad.
        let largo = (le32(0x1C) as usize).min(exe.len() - 0x800);
        let largo = if largo == 0 { exe.len() - 0x800 } else { largo };
        Ok(Programa { pc: le32(0x10), gp: le32(0x14), sp: le32(0x30), destino: le32(0x18), cuerpo: exe[0x800..0x800 + largo].to_vec(), europea: exe[0x4C..0x100].windows(6).any(|w| w == b"Europe") })
    }

    pub fn etiqueta(&self, nombre: &str) -> Option<&str> {
        self.etiquetas.iter().find(|(n, _)| n == nombre).map(|(_, v)| v.as_str())
    }

    /// Los ficheros de los que depende, en el orden en que se cargan:
    /// `_lib` (antes que el propio) y `_lib2`, `_lib3`... (despues).
    pub fn bibliotecas(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.etiqueta("_lib").into_iter().collect();
        for n in 2..10 {
            match self.etiqueta(&format!("_lib{n}")) {
                Some(b) => v.push(b),
                None => break,
            }
        }
        v
    }

    /// Una duracion de las etiquetas (`length`, `fade`) en milisegundos:
    /// segundos con decimales, o con minutos y horas delante.
    pub fn milisegundos(&self, nombre: &str) -> Option<u64> {
        let texto = self.etiqueta(nombre)?.replace(',', ".");
        let mut total = 0f64;
        for parte in texto.split(':') {
            total = total * 60.0 + parte.trim().parse::<f64>().ok()?;
        }
        (total >= 0.0 && total < 360_000.0).then_some((total * 1000.0).round() as u64)
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Un zlib sin comprimir: bloques «tal cual» y la suma del final.
    pub fn zlib(d: &[u8]) -> Vec<u8> {
        let mut z = vec![0x78, 0x01];
        let trozos: Vec<&[u8]> = d.chunks(65535).collect();
        for (i, t) in trozos.iter().enumerate() {
            z.push((i + 1 == trozos.len()) as u8);
            z.extend_from_slice(&(t.len() as u16).to_le_bytes());
            z.extend_from_slice(&(!(t.len() as u16)).to_le_bytes());
            z.extend_from_slice(t);
        }
        z.extend_from_slice(&inflate::adler32(d).to_be_bytes());
        z
    }

    /// Un PSF con el programa y las etiquetas que se le den.
    pub fn psf(programa: &[u32], etiquetas: &str) -> Vec<u8> {
        psf_en(0x8001_0000, programa, etiquetas)
    }

    /// Lo mismo, con el programa cargado (y empezando) donde se diga.
    pub fn psf_en(destino: u32, programa: &[u32], etiquetas: &str) -> Vec<u8> {
        let mut exe = b"PS-X EXE".to_vec();
        exe.resize(0x800, 0);
        exe[0x10..0x14].copy_from_slice(&destino.to_le_bytes());
        exe[0x18..0x1C].copy_from_slice(&destino.to_le_bytes());
        exe[0x1C..0x20].copy_from_slice(&(programa.len() as u32 * 4).to_le_bytes());
        exe[0x30..0x34].copy_from_slice(&0x801F_FFF0u32.to_le_bytes());
        for w in programa {
            exe.extend_from_slice(&w.to_le_bytes());
        }
        let z = zlib(&exe);
        let mut d = b"PSF\x01".to_vec();
        d.extend_from_slice(&0u32.to_le_bytes());
        d.extend_from_slice(&(z.len() as u32).to_le_bytes());
        d.extend_from_slice(&inflate::crc32(&z).to_le_bytes());
        d.extend_from_slice(&z);
        if !etiquetas.is_empty() {
            d.extend_from_slice(b"[TAG]");
            d.extend_from_slice(etiquetas.as_bytes());
        }
        d
    }

    #[test]
    fn se_lee_el_programa_y_las_etiquetas() {
        let d = psf(&[0x2408_0005, 0x0000_000D], "title=Una cancion\nartist=Alguien\ngame=Un juego\nlength=2:05.5\nfade=10\ncomment=uno\ncomment=dos\n_lib=comun.psflib\n_lib2=otra.psflib\n");
        let p = Psf::leer(&d).unwrap();
        let prog = p.programa.as_ref().unwrap();
        assert_eq!((prog.pc, prog.destino, prog.sp, prog.cuerpo.len()), (0x8001_0000, 0x8001_0000, 0x801F_FFF0, 8));
        assert_eq!(&prog.cuerpo[..4], &[0x05, 0x00, 0x08, 0x24]);
        assert_eq!((p.etiqueta("title"), p.etiqueta("artist"), p.etiqueta("comment")), (Some("Una cancion"), Some("Alguien"), Some("uno\ndos")));
        assert_eq!((p.milisegundos("length"), p.milisegundos("fade"), p.milisegundos("year")), (Some(125_500), Some(10_000), None));
        assert_eq!(p.bibliotecas(), ["comun.psflib", "otra.psflib"]);
        // Con un byte cambiado en el programa, el CRC lo delata.
        let mut roto = d.clone();
        roto[40] ^= 1;
        assert!(matches!(Psf::leer(&roto), Err(Fallo::Roto(_))));
        // Y lo que no es de PlayStation (otra version del formato) no es.
        let mut otro = d.clone();
        otro[3] = 0x02;
        assert!(matches!(Psf::leer(&otro), Err(Fallo::Desconocido)));
    }

    #[test]
    fn el_programa_de_un_psf_corre_en_la_cpu() {
        use crate::r3000::pruebas::{i, r, Ram, BREAK};
        use crate::r3000::{BusR3000, Evento, R3000};
        // t0 = 1 + 2 + ... + 10, guardado en 0x8001_0100.
        let d = psf(&[i(9, 0, 8, 0), i(9, 0, 9, 10), r(33, 8, 9, 8, 0), i(9, 9, 9, -1), i(5, 9, 0, -3), 0, i(15, 0, 10, 0x8001u16 as i16 as i32), i(43, 10, 8, 0x100), BREAK], "");
        let p = Psf::leer(&d).unwrap().programa.unwrap();
        let mut m = Ram(vec![0; 0x10000]);
        m.0[..p.cuerpo.len()].copy_from_slice(&p.cuerpo);
        let mut c = R3000::nuevo(p.pc);
        c.r[29] = p.sp;
        let mut pasos = 0;
        while c.paso(&mut m) == Evento::Nada {
            pasos += 1;
            assert!(pasos < 1000);
        }
        assert_eq!(m.leer32(0x100), 55);
    }
}
