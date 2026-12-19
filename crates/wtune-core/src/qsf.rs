//! `.qsf` y `.miniqsf`: la musica de las placas Q-Sound de Capcom.
//!
//! Es de la familia del PSF (version 0x41): dentro no hay notas, sino el
//! programa de sonido de la placa. Aqui el que suena es el Z80 de la placa
//! (CPS1.5 y CPS2) mandandole ordenes al chip QSound, que es el que tiene
//! las muestras. Asi que esto monta la placa: el Z80, su mapa de memoria con
//! el banco conmutado, el chip (que ya esta hecho para los VGM) y el reloj
//! de interrupciones.
//!
//! El fichero trae su programa en trozos con etiqueta, en la parte
//! «reservada» del PSF: `Z80` el programa del Z80, `SMP` la ROM de muestras
//! y `KEY` la clave del cifrado Kabuki que llevan las CPS1.5. Cada trozo es
//! una etiqueta de 3 letras, 4 bytes de donde va y 4 bytes de cuanto ocupa.
//!
//! Esto va paso a paso con el `eng_qsf.c` del Audio Overload SDK, que es la
//! documentacion del formato, y con su `kabuki.c` para el descifrado.

use crate::psf::Psf;
use crate::qsound::Qsound;
use crate::z80::{BusZ80, Z80};
use crate::{Cancion, Fallo, Ficha, HZ};

/// Lo que ocupa la ROM del Z80: 256 KB de programa y otros tantos para las
/// instrucciones descifradas.
const ROM_Z80: usize = 512 * 1024;
/// Y la de muestras del QSound.
const ROM_MUESTRAS: usize = 8 << 20;
/// El reloj del Z80 de la placa.
const RELOJ_Z80: u32 = 8_000_000;
/// El reloj del QSound: los 60 MHz de verdad. Se le dan asi (y no los
/// 4 MHz que dicen los VGM viejos) para que las ordenes le lleguen al chip
/// tal cual, sin el apaño que llevan esos VGM.
const RELOJ_QSOUND: u32 = 60_000_000;
/// Cada cuantas muestras le entra una interrupcion al Z80: 285 veces por
/// segundo, que es lo que marca la placa.
const CADA_IRQ: u32 = HZ / 285;

/// Cambia dos bits de sitio si el bit que dice la clave esta puesto.
fn cambia(v: u8, a: u32, b: u32) -> u8 {
    let x = (v >> a) & 1;
    let y = (v >> b) & 1;
    (v & !((1 << a) | (1 << b))) | (x << b) | (y << a)
}

/// El primero de los dos bailes de bits del Kabuki: los pares de bits de
/// abajo arriba, y cada uno mira el bit del selector que diga su cuarteto de
/// la clave.
fn baile1(mut v: u8, clave: u16, sel: u8) -> u8 {
    for (par, giro) in [(0u32, 0u32), (1, 4), (2, 8), (3, 12)] {
        if (sel >> ((clave >> giro) & 7)) & 1 != 0 {
            v = cambia(v, par * 2, par * 2 + 1);
        }
    }
    v
}

/// Y el segundo, igual pero mirando los cuartetos al reves.
fn baile2(mut v: u8, clave: u16, sel: u8) -> u8 {
    for (par, giro) in [(0u32, 12u32), (1, 8), (2, 4), (3, 0)] {
        if (sel >> ((clave >> giro) & 7)) & 1 != 0 {
            v = cambia(v, par * 2, par * 2 + 1);
        }
    }
    v
}

fn gira(v: u8) -> u8 {
    ((v & 0x7f) << 1) | (v >> 7)
}

/// Un byte descifrado: dos bailes, el o-exclusivo y tres giros, en ese
/// orden. El byte de abajo del selector manda en los dos primeros bailes y
/// el de arriba en los dos ultimos.
fn descifra_byte(v: u8, clave1: u32, clave2: u32, xor: u8, sel: u16) -> u8 {
    let bajo = sel as u8;
    let alto = (sel >> 8) as u8;
    let mut v = baile1(v, clave1 as u16, bajo);
    v = gira(v);
    v = baile2(v, (clave1 >> 16) as u16, bajo);
    v ^= xor;
    v = gira(v);
    v = baile2(v, clave2 as u16, alto);
    v = gira(v);
    baile1(v, (clave2 >> 16) as u16, alto)
}

/// Descifra el Kabuki de una CPS1.5: los primeros 32 KB de la ROM. Las
/// instrucciones salen en la mitad de arriba de la ROM (desde 0x40000) y los
/// datos se quedan donde estaban, porque son dos memorias distintas.
fn descifra_kabuki(rom: &mut [u8], clave1: u32, clave2: u32, dir: u16, xor: u8) {
    const SALTO: usize = 0x40000;
    for a in 0..0x8000usize {
        let v = rom[a];
        // La instruccion y el dato de la misma direccion no se descifran
        // igual: cada uno lleva su selector.
        let sel_op = (a as u16).wrapping_add(dir);
        let sel_dato = ((a as u16) ^ 0x1FC0).wrapping_add(dir).wrapping_add(1);
        rom[SALTO + a] = descifra_byte(v, clave1, clave2, xor, sel_op);
        rom[a] = descifra_byte(v, clave1, clave2, xor, sel_dato);
    }
}

struct Maquina {
    rom: Vec<u8>,
    ram: [u8; 0x1000],
    ram2: [u8; 0x1000],
    banco: usize,
    kabuki: bool,
    qs: Qsound,
    alto: u8,
    bajo: u8,
}

impl BusZ80 for Maquina {
    fn leer(&mut self, dir: u16) -> u8 {
        match dir {
            0x0000..=0x7FFF => self.rom[dir as usize],
            0x8000..=0xBFFF => self.rom[(dir as usize - 0x8000 + self.banco) & (ROM_Z80 - 1)],
            0xC000..=0xCFFF => self.ram[(dir & 0x0FFF) as usize],
            // El chip dice que esta listo para la siguiente orden.
            0xD007 => 0x80,
            0xF000..=0xFFFF => self.ram2[(dir & 0x0FFF) as usize],
            _ => 0,
        }
    }

    fn leer_op(&mut self, dir: u16) -> u8 {
        // Con el Kabuki, lo que se ejecuta sale de la otra memoria.
        if self.kabuki && dir < 0x8000 {
            self.rom[0x40000 + dir as usize]
        } else {
            self.leer(dir)
        }
    }

    fn escribir(&mut self, dir: u16, valor: u8) {
        match dir {
            0xC000..=0xCFFF => self.ram[(dir & 0x0FFF) as usize] = valor,
            0xD000 => self.alto = valor,
            0xD001 => self.bajo = valor,
            // Al escribir el numero de registro se manda lo que haya en los
            // dos bytes de antes.
            0xD002 => self.qs.escribir(valor, ((self.alto as u16) << 8) | self.bajo as u16),
            0xD003 => {
                let n = (valor & 0x0f) as usize;
                let b = 0x8000 + n * 0x4000;
                self.banco = if b >= 0x40000 { 0 } else { b };
            }
            0xF000..=0xFFFF => self.ram2[(dir & 0x0FFF) as usize] = valor,
            _ => {}
        }
    }

    fn entrada(&mut self, _puerto: u16) -> u8 {
        // El programa de sonido de estas placas no usa los puertos.
        0xFF
    }

    fn salida(&mut self, _puerto: u16, _valor: u8) {}
}

pub struct Qsf {
    ficha: Ficha,
    cpu: Z80,
    m: Maquina,
    /// Ciclos del Z80 que faltan por correr de la muestra de ahora.
    deuda: i32,
    cuenta_irq: u32,
    hechas: u64,
    acabada: bool,
}

impl Qsf {
    pub fn es_qsf(d: &[u8]) -> bool {
        d.len() > 16 && d.starts_with(b"PSF\x41")
    }

    pub fn abrir(d: &[u8]) -> Result<Qsf, Fallo> {
        Self::abrir_con(d, &|_| None)
    }

    /// Abre el fichero, pidiendo con `hermano` los `.qsflib` que diga.
    pub fn abrir_con(d: &[u8], hermano: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Qsf, Fallo> {
        let psf = Psf::leer_version(d, 0x41)?;
        let mut rom = vec![0u8; ROM_Z80];
        let mut muestras = vec![0u8; ROM_MUESTRAS];
        let mut claves: Option<(u32, u32, u16, u8)> = None;
        let mut puesto = false;
        // Primero las bibliotecas que diga, en orden, y encima lo suyo.
        for nombre in psf.bibliotecas() {
            if let Some(datos) = hermano(nombre) {
                if let Ok(lib) = Psf::leer_version(&datos, 0x41) {
                    repartir(&lib.reservado, &mut rom, &mut muestras, &mut claves, &mut puesto)?;
                }
            }
        }
        repartir(&psf.reservado, &mut rom, &mut muestras, &mut claves, &mut puesto)?;
        if !puesto {
            return Err(Fallo::Roto("este .qsf no trae el programa del Z80".into()));
        }
        let kabuki = match claves {
            Some((k1, k2, dir, xor)) if k1 != 0 && k2 != 0 => {
                descifra_kabuki(&mut rom, k1, k2, dir, xor);
                true
            }
            _ => false,
        };
        let mut qs = Qsound::nuevo(RELOJ_QSOUND);
        // La ROM entera, aunque el juego no la llene: el chip tapa las
        // direcciones con su tamaño, asi que recortarla cambiaria a donde
        // va a parar una direccion grande.
        qs.cargar_rom(ROM_MUESTRAS, 0, &muestras);
        qs.reiniciar();
        let titulo = psf.etiqueta("title").unwrap_or("").to_string();
        let juego = psf.etiqueta("game").unwrap_or("").to_string();
        let autor = psf.etiqueta("artist").unwrap_or("").to_string();
        let muestras_total = psf
            .milisegundos("length")
            .map(|ms| ms * HZ as u64 / 1000)
            .unwrap_or(0);
        let ficha = Ficha {
            formato: format!(
                "QSF (Capcom Q-Sound{})",
                if kabuki { ", con el Z80 cifrado" } else { "" }
            ),
            titulo,
            autor,
            juego,
            sistema: if kabuki { "Capcom CPS1.5".into() } else { "Capcom CPS2".into() },
            muestras: (muestras_total > 0).then_some(muestras_total),
            en_bucle: muestras_total == 0,
            ..Ficha::default()
        };
        let mut c = Qsf {
            ficha,
            cpu: Z80::nuevo(),
            m: Maquina {
                rom,
                ram: [0; 0x1000],
                ram2: [0; 0x1000],
                banco: 0,
                kabuki,
                qs,
                alto: 0,
                bajo: 0,
            },
            deuda: 0,
            cuenta_irq: CADA_IRQ,
            hechas: 0,
            acabada: false,
        };
        c.cpu = Z80::nuevo();
        c.m.banco = 0;
        Ok(c)
    }
}

/// Reparte los trozos con etiqueta de la parte reservada.
fn repartir(
    d: &[u8],
    rom: &mut [u8],
    muestras: &mut [u8],
    claves: &mut Option<(u32, u32, u16, u8)>,
    puesto: &mut bool,
) -> Result<(), Fallo> {
    let mut p = 0usize;
    while p + 11 <= d.len() {
        let etiqueta = d[p];
        let donde = u32::from_le_bytes([d[p + 3], d[p + 4], d[p + 5], d[p + 6]]) as usize;
        let cuanto = u32::from_le_bytes([d[p + 7], d[p + 8], d[p + 9], d[p + 10]]) as usize;
        let datos = d.get(p + 11..p + 11 + cuanto).ok_or_else(|| Fallo::Roto("un trozo de este .qsf esta cortado".into()))?;
        match etiqueta {
            b'Z' => {
                let fin = (donde + cuanto).min(0x40000);
                if donde < fin {
                    rom[donde..fin].copy_from_slice(&datos[..fin - donde]);
                    *puesto = true;
                }
            }
            b'S' => {
                let fin = (donde + cuanto).min(muestras.len());
                if donde < fin {
                    muestras[donde..fin].copy_from_slice(&datos[..fin - donde]);
                }
            }
            b'K' => {
                // La clave son 11 bytes, todos con el byte gordo delante.
                // (El aosdk coge el o-exclusivo del byte 9, que es el de
                // abajo de la direccion, y no del 10 que dice su propio
                // comentario; aqui se sigue lo que dice el formato.)
                if datos.len() >= 10 {
                    let k1 = u32::from_be_bytes([datos[0], datos[1], datos[2], datos[3]]);
                    let k2 = u32::from_be_bytes([datos[4], datos[5], datos[6], datos[7]]);
                    let dir = u16::from_be_bytes([datos[8], datos[9]]);
                    let xor = if datos.len() >= 11 { datos[10] } else { datos[9] };
                    *claves = Some((k1, k2, dir, xor));
                }
            }
            _ => {}
        }
        p += 11 + cuanto;
    }
    Ok(())
}

impl Cancion for Qsf {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let por_muestra = (RELOJ_Z80 / HZ) as i32;
        let mut hechos = 0usize;
        for par in salida.chunks_exact_mut(2) {
            if self.acabada {
                break;
            }
            self.deuda += por_muestra;
            while self.deuda > 0 {
                self.deuda -= self.cpu.paso(&mut self.m) as i32;
            }
            self.cuenta_irq -= 1;
            if self.cuenta_irq == 0 {
                self.cuenta_irq = CADA_IRQ;
                self.deuda -= self.cpu.interrumpir(&mut self.m) as i32;
            }
            let (i, de) = self.m.qs.muestra(HZ as f64);
            par[0] = (i * 32767.0).clamp(-32768.0, 32767.0) as i16;
            par[1] = (de * 32767.0).clamp(-32768.0, 32767.0) as i16;
            hechos += 1;
            self.hechas += 1;
            if let Some(t) = self.ficha.muestras {
                if self.hechas >= t {
                    self.acabada = true;
                }
            }
        }
        hechos
    }

    fn reiniciar(&mut self) {
        self.cpu = Z80::nuevo();
        self.m.ram = [0; 0x1000];
        self.m.ram2 = [0; 0x1000];
        self.m.banco = 0;
        self.m.alto = 0;
        self.m.bajo = 0;
        self.m.qs.reiniciar();
        self.deuda = 0;
        self.cuenta_irq = CADA_IRQ;
        self.hechas = 0;
        self.acabada = false;
    }

    fn al_bucle(&mut self) -> bool {
        self.acabada = false;
        self.hechas = 0;
        true
    }
}

#[cfg(test)]
#[path = "qsf_pruebas.rs"]
pub mod pruebas;
