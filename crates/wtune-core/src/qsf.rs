//! QSF para programas de audio CPS2 sin cifrar.
use crate::psf::Psf;
use crate::qsound::Qsound;
use crate::z80::{BusZ80, Z80};
use crate::{Cancion, Fallo, Ficha, HZ};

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

struct Maquina {
    rom: Vec<u8>,
    ram: [u8; 0x1000],
    ram2: [u8; 0x1000],
    banco: usize,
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

    fn escribir(&mut self, dir: u16, valor: u8) {
        match dir {
            0xC000..=0xCFFF => self.ram[(dir & 0x0FFF) as usize] = valor,
            0xD000 => self.alto = valor,
            0xD001 => self.bajo = valor,
            // Al escribir el numero de registro se manda lo que haya en los
            // dos bytes de antes.
            0xD002 => self
                .qs
                .escribir(valor, ((self.alto as u16) << 8) | self.bajo as u16),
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
        let mut puesto = false;
        // Primero las bibliotecas que diga, en orden, y encima lo suyo.
        for nombre in psf.bibliotecas() {
            if let Some(datos) = hermano(nombre) {
                if let Ok(lib) = Psf::leer_version(&datos, 0x41) {
                    repartir(&lib.reservado, &mut rom, &mut muestras, &mut puesto)?;
                }
            }
        }
        repartir(&psf.reservado, &mut rom, &mut muestras, &mut puesto)?;
        if !puesto {
            return Err(Fallo::Roto("este .qsf no trae el programa del Z80".into()));
        }
        let mut qs = Qsound::nuevo(RELOJ_QSOUND);
        // La ROM entera, aunque el juego no la llene: el chip tapa las
        // direcciones con su tamaño, asi que recortarla cambiaria a donde
        // va a parar una direccion grande.
        qs.cargar_rom(ROM_MUESTRAS, 0, &muestras);
        let titulo = psf.etiqueta("title").unwrap_or("").to_string();
        let juego = psf.etiqueta("game").unwrap_or("").to_string();
        let autor = psf.etiqueta("artist").unwrap_or("").to_string();
        let muestras_total = psf
            .milisegundos("length")
            .map(|ms| ms * HZ as u64 / 1000)
            .unwrap_or(0);
        let ficha = Ficha {
            formato: "QSF (Capcom QSound)".into(),
            titulo,
            autor,
            juego,
            sistema: "Capcom CPS2".into(),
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
fn repartir(d: &[u8], rom: &mut [u8], muestras: &mut [u8], puesto: &mut bool) -> Result<(), Fallo> {
    let mut p = 0usize;
    while p + 11 <= d.len() {
        let etiqueta = d[p];
        let donde = u32::from_le_bytes([d[p + 3], d[p + 4], d[p + 5], d[p + 6]]) as usize;
        let cuanto = u32::from_le_bytes([d[p + 7], d[p + 8], d[p + 9], d[p + 10]]) as usize;
        let datos = d
            .get(p + 11..p + 11 + cuanto)
            .ok_or_else(|| Fallo::Roto("un trozo de este .qsf esta cortado".into()))?;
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
            b'K' => return Err(Fallo::SinHacer("QSF con bloque KEY".into())),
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
