//! El formato HES: la musica de un juego de PC Engine (TurboGrafx-16) con el
//! programa que la toca. Se ejecuta en un HuC6280 y suena en el generador de
//! sonido de la consola.
//!
//! La cabecera (32 bytes): `HESM`, la primera cancion, la direccion de INIT
//! (que recibe el numero de cancion en A), como arrancan los ocho registros
//! de pagina, y el programa con la direccion de la memoria fisica donde se
//! carga. A diferencia de otros formatos no hay rutina PLAY: INIT deja
//! puesta una interrupcion (la del refresco de pantalla o la del
//! temporizador) y es esa la que toca, asi que hay que hacer de consola: el
//! chip de video lo justo para dar su interrupcion 60 veces por segundo, el
//! temporizador (7 kHz entre su cuenta) y el control de interrupciones.
//!
//! El sonido: seis canales que tocan una onda de 32 muestras de 5 bits que
//! dibuja el programa (f = 3579545 / (32 x periodo)); los dos ultimos pueden
//! hacer ruido, y cualquiera puede sacar muestras directamente (DDA). Cada
//! canal tiene su volumen y su reparto a izquierda y derecha, y hay un
//! volumen general; todos van en pasos de decibelios. El LFO (que casi
//! ningun juego uso) no esta.
//!
//! El sonido, las interrupciones y el arranque estan hechos como en
//! Game_Music_Emu (el que lleva ZXTune), que es con lo que se han probado
//! los `.hes` que circulan.
//!
//! El formato no dice cuantas canciones hay: se cuentan probandolas.

use crate::huc6280::{BusHuc, Huc6280};
use crate::{a_i16, Cancion, Fallo, Ficha, HZ};

/// El reloj rapido de la CPU; el del sonido es la mitad.
const RELOJ: u32 = 7_159_090;

#[derive(Clone, Copy)]
struct CanalPsg {
    onda: [u8; 32],
    /// El paso de la onda: el mismo para sonar y para dibujarla.
    fase: u8,
    periodo: u32,
    control: u8,
    balance: u8,
    ruido: u8,
    cuenta: i32,
    dac: u8,
    lfsr: u32,
    cuenta_ruido: i32,
}

#[derive(Clone)]
struct Psg {
    c: [CanalPsg; 6],
    elegido: usize,
    general: u8,
    /// La amplitud de cada uno de los 32 niveles (1,5 dB por paso; el
    /// cero, callado).
    niveles: [f64; 32],
}

impl Psg {
    fn nuevo() -> Psg {
        let mut niveles = [0.0; 32];
        for (i, n) in niveles.iter_mut().enumerate().skip(1) {
            *n = 10f64.powf(-((31 - i) as f64) * 1.5 / 20.0);
        }
        let mut c = [CanalPsg { onda: [0; 32], fase: 0, periodo: 0, control: 0, balance: 0, ruido: 0, cuenta: 0, dac: 0, lfsr: 0, cuenta_ruido: 0 }; 6];
        // Solo los dos ultimos canales tienen generador de ruido.
        c[4].lfsr = 1;
        c[5].lfsr = 1;
        Psg { c, elegido: 0, general: 0, niveles }
    }

    /// Escribe un registro: `reg` de 0 a 9 (desde 0x0800).
    fn escribir(&mut self, reg: u8, v: u8) {
        if reg == 0 {
            self.elegido = (v & 7) as usize;
            return;
        }
        if reg == 1 {
            self.general = v;
            return;
        }
        if self.elegido > 5 {
            return;
        }
        let ch = &mut self.c[self.elegido];
        match reg {
            2 => ch.periodo = (ch.periodo & 0xF00) | v as u32,
            3 => ch.periodo = (ch.periodo & 0x0FF) | ((v as u32 & 15) << 8),
            4 => {
                // Al salir del modo de muestras directas la onda vuelve a
                // su primer paso.
                if ch.control & 0x40 != 0 && v & 0x40 == 0 {
                    ch.fase = 0;
                }
                ch.control = v;
            }
            5 => ch.balance = v,
            6 => {
                if ch.control & 0x40 == 0 {
                    ch.onda[ch.fase as usize] = v & 31;
                    ch.fase = (ch.fase + 1) & 31;
                } else if ch.control & 0x80 != 0 {
                    ch.dac = v & 31;
                }
            }
            7 => ch.ruido = v,
            _ => {}
        }
    }

    /// Los niveles de un canal a cada lado: el del canal mas dos veces el
    /// del reparto y el general, menos 60, sobre la tabla de 32.
    fn lados(&self, ch: &CanalPsg) -> (f64, f64) {
        let vol = (ch.control & 31) as i32 - 60;
        let izq = vol + ((ch.balance >> 3) & 0x1E) as i32 + ((self.general >> 3) & 0x1E) as i32;
        let der = vol + ((ch.balance << 1) & 0x1E) as i32 + ((self.general << 1) & 0x1E) as i32;
        (self.niveles[izq.clamp(0, 31) as usize], self.niveles[der.clamp(0, 31) as usize])
    }

    fn suena(&self) -> bool {
        self.c.iter().any(|c| {
            let (i, d) = self.lados(c);
            c.control & 0x80 != 0 && (i > 0.0 || d > 0.0)
        })
    }

    /// Avanza `ciclos` de su reloj (3,58 MHz) y devuelve la mezcla, de 0 a
    /// 1 por lado.
    fn paso(&mut self, ciclos: i32) -> (f64, f64) {
        let (mut izq, mut der) = (0.0, 0.0);
        for n in 0..6 {
            let (vi, vd) = self.lados(&self.c[n]);
            let ch = &mut self.c[n];
            if ch.control & 0x80 == 0 {
                continue;
            }
            let con_ruido = ch.lfsr != 0 && ch.ruido & 0x80 != 0;
            if ch.lfsr != 0 {
                // El ruido: su divisor es el complemento de sus 5 bits.
                let periodo = match (!ch.ruido & 31) as i32 * 64 {
                    0 => 32,
                    p => p,
                };
                ch.cuenta_ruido -= ciclos;
                while ch.cuenta_ruido < 0 {
                    ch.cuenta_ruido += periodo;
                    if con_ruido {
                        let bit = ch.lfsr & 1;
                        ch.lfsr = (ch.lfsr >> 1) ^ if bit != 0 { 0x30061 } else { 0 };
                        ch.dac = if bit != 0 { 31 } else { 0 };
                    }
                }
            }
            if ch.control & 0x40 == 0 && !con_ruido {
                // Por debajo de un periodo de 7 no se oye nada: la onda se
                // queda quieta. Tampoco avanza con el volumen a cero.
                if ch.periodo >= 7 && (vi > 0.0 || vd > 0.0) {
                    ch.cuenta -= ciclos;
                    while ch.cuenta < 0 {
                        ch.cuenta += ch.periodo as i32;
                        ch.fase = (ch.fase + 1) & 31;
                        ch.dac = ch.onda[ch.fase as usize];
                    }
                }
            }
            let valor = ch.dac as f64 / 31.0;
            izq += valor * vi;
            der += valor * vd;
        }
        (izq / 6.0, der / 6.0)
    }
}

struct Consola {
    rom: Vec<u8>,
    ram: Vec<u8>,
    paginas: [u8; 8],
    psg: Psg,
    // El chip de video: el registro elegido y si da su interrupcion.
    vdc_elegido: u8,
    vdc_irq: bool,
    vdc_estado: u8,
    // El temporizador.
    timer_recarga: u8,
    timer_cuenta: i32,
    timer_activo: bool,
    /// Las interrupciones pendientes y las quitadas: bit 1 la del video,
    /// bit 2 la del temporizador.
    pendientes: u8,
    quitadas: u8,
}

impl BusHuc for Consola {
    fn leer(&mut self, d: u16) -> u8 {
        let (pagina, dentro) = (self.paginas[(d >> 13) as usize], (d & 0x1FFF) as usize);
        match pagina {
            0x00..=0x7F => self.rom.get(pagina as usize * 0x2000 + dentro).copied().unwrap_or(0xFF),
            0xF8..=0xFB => self.ram[(pagina as usize - 0xF8) * 0x2000 + dentro],
            0xFF => match dentro {
                0x0000 => {
                    // Leer el estado del video da por atendida su interrupcion.
                    let v = self.vdc_estado;
                    self.vdc_estado = 0;
                    self.pendientes &= !2;
                    v
                }
                0x0002 | 0x0003 => 0,
                0x0C00 | 0x0C01 => (self.timer_cuenta.max(0) as u8) & 0x7F,
                0x1402 => self.quitadas,
                0x1403 => self.pendientes,
                _ => 0xFF,
            },
            _ => 0xFF,
        }
    }
    fn escribir(&mut self, d: u16, v: u8) {
        let (pagina, dentro) = (self.paginas[(d >> 13) as usize], (d & 0x1FFF) as usize);
        match pagina {
            0xF8..=0xFB => self.ram[(pagina as usize - 0xF8) * 0x2000 + dentro] = v,
            0xFF => match dentro {
                0x0000 => self.vdc_elegido = v & 31,
                // El registro 5 del video es su control: el bit 3 pide la
                // interrupcion de cada refresco.
                0x0002 if self.vdc_elegido == 5 => self.vdc_irq = v & 0x08 != 0,
                0x0800..=0x0BFF => self.psg.escribir((dentro & 15) as u8, v),
                0x0C00 => {
                    self.timer_recarga = v & 0x7F;
                    self.timer_cuenta = self.timer_recarga as i32;
                }
                0x0C01 => {
                    let activo = v & 1 != 0;
                    if activo && !self.timer_activo {
                        self.timer_cuenta = self.timer_recarga as i32;
                    }
                    self.timer_activo = activo;
                }
                0x1402 => self.quitadas = v,
                // Escribir aqui da por atendida la del temporizador, que
                // vuelve a contar desde el principio.
                0x1403 => {
                    self.pendientes &= !4;
                    if self.timer_activo {
                        self.timer_cuenta = self.timer_recarga as i32;
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    fn poner_pagina(&mut self, r: usize, p: u8) {
        self.paginas[r] = p;
    }
    fn pagina(&self, r: usize) -> u8 {
        self.paginas[r]
    }
}

pub struct Hes {
    cabecera: Vec<u8>,
    cpu: Huc6280,
    con: Consola,
    canciones: u32,
    actual: u32,
    /// Ciclos del reloj rapido que la CPU debe, y los que faltan para el
    /// proximo refresco de pantalla y el proximo tic del temporizador.
    debe: f64,
    hasta_refresco: i64,
    hasta_timer: i64,
    debe_psg: f64,
    ficha: Ficha,
}

pub fn es_hes(d: &[u8]) -> bool {
    d.len() > 0x20 && d.starts_with(b"HESM")
}

/// Un refresco de pantalla: 262 lineas de 455 ciclos.
const CICLOS_REFRESCO: i64 = 262 * 455;
/// Donde vuelve INIT si acaba: ahi la CPU solo espera interrupciones.
const ESPERA: u16 = 0x1FFF;

impl Hes {
    pub fn abrir(d: &[u8]) -> Result<Hes, Fallo> {
        if !es_hes(d) {
            return Err(Fallo::Desconocido);
        }
        let le32 = |i: usize| u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
        if &d[0x10..0x14] != b"DATA" {
            return Err(Fallo::Roto("le falta el bloque DATA".into()));
        }
        let (largo, carga) = (le32(0x14), le32(0x18) & 0xF_FFFF);
        let cuerpo = &d[0x20..(0x20 + largo).min(d.len())];
        if cuerpo.is_empty() {
            return Err(Fallo::Roto("no trae programa".into()));
        }
        // La memoria fisica del programa: un mega, en paginas de 8 KB.
        let mut rom = vec![0xFFu8; 0x10_0000];
        let cabe = cuerpo.len().min(rom.len() - carga);
        rom[carga..carga + cabe].copy_from_slice(&cuerpo[..cabe]);
        let mut h = Hes {
            cabecera: d[..0x20].to_vec(),
            cpu: Huc6280::nuevo(),
            con: Consola {
                rom,
                ram: vec![0; 0x8000],
                paginas: [0; 8],
                psg: Psg::nuevo(),
                vdc_elegido: 0,
                vdc_irq: false,
                vdc_estado: 0,
                timer_recarga: 0,
                timer_cuenta: 0,
                timer_activo: false,
                pendientes: 0,
                quitadas: 0,
            },
            canciones: 1,
            actual: 0,
            debe: 0.0,
            hasta_refresco: CICLOS_REFRESCO,
            hasta_timer: 1024,
            debe_psg: 0.0,
            ficha: Ficha { formato: "HES (HuC6280)".into(), sistema: "PC Engine".into(), ..Default::default() },
        };
        h.canciones = h.contar();
        h.elegir((d[5] as u32).min(h.canciones - 1));
        Ok(h)
    }

    /// Corre la consola `ciclos` del reloj rapido: la CPU, el temporizador,
    /// el refresco y sus interrupciones.
    fn correr(&mut self, ciclos: f64) {
        self.debe += ciclos;
        while self.debe > 0.0 {
            // Las interrupciones: primero la del temporizador, luego la del
            // video, si no estan quitadas y la CPU las deja pasar.
            let listas = self.con.pendientes & !self.con.quitadas;
            let gastados = if listas != 0 && self.cpu.interrupciones_permitidas() {
                let vector = if listas & 4 != 0 { 0xFFFA } else { 0xFFF8 };
                self.cpu.interrumpir(&mut self.con, vector)
            } else if self.cpu.pc == ESPERA {
                4
            } else {
                self.cpu.paso(&mut self.con)
            } as i64;
            self.debe -= gastados as f64;
            self.hasta_refresco -= gastados;
            if self.hasta_refresco <= 0 {
                self.hasta_refresco += CICLOS_REFRESCO;
                self.con.vdc_estado |= 0x20;
                if self.con.vdc_irq {
                    self.con.pendientes |= 2;
                }
            }
            self.hasta_timer -= gastados;
            while self.hasta_timer <= 0 {
                self.hasta_timer += 1024;
                if self.con.timer_activo {
                    self.con.timer_cuenta -= 1;
                    if self.con.timer_cuenta < 0 {
                        self.con.timer_cuenta = self.con.timer_recarga as i32;
                        self.con.pendientes |= 4;
                    }
                }
            }
        }
    }

    fn preparar(&mut self, n: u32) {
        self.con.ram.fill(0);
        self.con.paginas.copy_from_slice(&self.cabecera[8..16]);
        self.con.psg = Psg::nuevo();
        self.con.vdc_irq = false;
        self.con.vdc_estado = 0;
        self.con.timer_activo = false;
        self.con.timer_recarga = 0x7F;
        self.con.pendientes = 0;
        // Las dos interrupciones empiezan quitadas: las pone INIT.
        self.con.quitadas = 6;
        self.cpu = Huc6280::nuevo();
        // Como Game_Music_Emu: el reloj va siempre al rapido, y si INIT
        // acaba con un RTS vuelve a la direccion de espera.
        self.cpu.lenta = false;
        self.cpu.s = 0xFD;
        self.con.ram[0x1FF] = ((ESPERA - 1) >> 8) as u8;
        self.con.ram[0x1FE] = (ESPERA - 1) as u8;
        self.cpu.a = n as u8;
        self.cpu.pc = u16::from_le_bytes([self.cabecera[6], self.cabecera[7]]);
        self.debe = 0.0;
        self.hasta_refresco = CICLOS_REFRESCO;
        self.hasta_timer = 1024;
        self.debe_psg = 0.0;
    }

    /// Cuenta las canciones probandolas: cada una corre un segundo (sin
    /// sacar sonido) y cuenta si pone algun canal a sonar. Se deja de
    /// buscar tras dieciseis seguidas calladas.
    fn contar(&mut self) -> u32 {
        let (mut ultima, mut calladas) = (0u32, 0);
        for n in 0..256u32 {
            self.preparar(n);
            let mut ha_sonado = false;
            for _ in 0..20 {
                self.correr(RELOJ as f64 / 20.0);
                if self.con.psg.suena() {
                    ha_sonado = true;
                    break;
                }
            }
            if ha_sonado {
                ultima = n;
                calladas = 0;
            } else {
                calladas += 1;
                if calladas >= 16 {
                    break;
                }
            }
        }
        ultima + 1
    }
}

impl Cancion for Hes {
    fn ficha(&self) -> &Ficha {
        &self.ficha
    }

    fn tocar(&mut self, salida: &mut [i16]) -> usize {
        let pares = salida.len() / 2;
        let por_muestra = RELOJ as f64 / HZ as f64;
        // El sonido va a la mitad del reloj; se saca en cuatro trozos por
        // muestra y se promedia.
        let por_cuarto = por_muestra / 2.0 / 4.0;
        for par in salida.chunks_exact_mut(2).take(pares) {
            self.correr(por_muestra);
            let (mut izq, mut der) = (0.0, 0.0);
            for _ in 0..4 {
                self.debe_psg += por_cuarto;
                let ciclos = self.debe_psg as i32;
                self.debe_psg -= ciclos as f64;
                let (l, r) = self.con.psg.paso(ciclos);
                izq += l / 4.0;
                der += r / 4.0;
            }
            // La salida va de cero hacia arriba, como la del chip: el nivel
            // medio lo quita quien reproduce.
            par[0] = a_i16(izq * 3.0);
            par[1] = a_i16(der * 3.0);
        }
        pares
    }

    fn reiniciar(&mut self) {
        self.elegir(self.actual);
    }

    fn subcanciones(&self) -> u32 {
        self.canciones
    }

    fn elegir(&mut self, n: u32) {
        self.actual = n.min(self.canciones - 1);
        self.preparar(self.actual);
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    #[allow(unused_imports)]
    use super::*;

    /// Un HES con dos canciones. INIT guarda cual es, pide al chip de video
    /// su interrupcion de refresco, las deja pasar y acaba;
    /// la rutina de la interrupcion, la primera vez, dibuja una onda cuadrada
    /// en el canal 0 y la pone a 440 u 880 Hz, a la izquierda.
    pub fn hes_de_prueba() -> Vec<u8> {
        let mut c = vec![0xEAu8; 0x2000];
        // INIT (0xE000): STA $00; LDA #5; STA $0000; LDA #8; STA $0002;
        //   STZ $1402 (deja pasar las interrupciones); CLI; RTS
        let init = [0x85, 0x00, 0xA9, 0x05, 0x8D, 0x00, 0x00, 0xA9, 0x08, 0x8D, 0x02, 0x00, 0x9C, 0x02, 0x14, 0x58, 0x60];
        c[..init.len()].copy_from_slice(&init);
        // La interrupcion (0xE020).
        let mut r: Vec<u8> = vec![
            0x48, 0xDA, 0x5A, // PHA; PHX; PHY
            0xAD, 0x00, 0x00, // LDA $0000 (la da por atendida)
            0xA5, 0x01, 0xD0, 0, // LDA $01; BNE fin
            0xE6, 0x01, // INC $01
            0xA6, 0x00, 0xE0, 0x02, 0xB0, 0, // LDX $00; CPX #2; BCS fin
            0x9C, 0x00, 0x08, // STZ $0800: canal 0
            0xA9, 0xFF, 0x8D, 0x01, 0x08, // volumen general a tope
            0xA9, 0x40, 0x8D, 0x04, 0x08, // modo de muestras directas...
            0x9C, 0x04, 0x08, // ...y fuera: la onda, a su primer paso
            0xA0, 0x10, 0xA9, 0x1F, 0x8D, 0x06, 0x08, 0x88, 0xD0, 0xFA, // 16 arriba
            0xA0, 0x10, 0xA9, 0x00, 0x8D, 0x06, 0x08, 0x88, 0xD0, 0xFA, // 16 abajo
            0xBD, 0x80, 0xE0, 0x8D, 0x02, 0x08, // LDA tabla,X; STA $0802
            0x9C, 0x03, 0x08, // STZ $0803
            0xA9, 0xF0, 0x8D, 0x05, 0x08, // solo a la izquierda
            0xA9, 0x9F, 0x8D, 0x04, 0x08, // encendido, volumen 31
        ];
        let fin = r.len();
        r.extend_from_slice(&[0x7A, 0xFA, 0x68, 0x40]); // PLY; PLX; PLA; RTI
        r[9] = (fin - 10) as u8;
        r[17] = (fin - 18) as u8;
        c[0x20..0x20 + r.len()].copy_from_slice(&r);
        // La tabla de periodos (0xE080): 254 (440,4 Hz) y 127 (880,8 Hz).
        c[0x80] = 254;
        c[0x81] = 127;
        // El vector de la interrupcion del video.
        c[0x1FF8] = 0x20;
        c[0x1FF9] = 0xE0;
        let mut d = b"HESM".to_vec();
        d.extend_from_slice(&[0, 0, 0x00, 0xE0]);
        // Las paginas: la de los aparatos abajo, la RAM en la segunda y el
        // programa (pagina 0) arriba del todo.
        d.extend_from_slice(&[0xFF, 0xF8, 0, 0, 0, 0, 0, 0x00]);
        d.extend_from_slice(b"DATA");
        d.extend_from_slice(&(c.len() as u32).to_le_bytes());
        d.extend_from_slice(&0u32.to_le_bytes());
        d.extend_from_slice(&[0; 4]);
        d.extend(c);
        d
    }

    #[test]
    fn la_interrupcion_del_refresco_toca_y_cada_cancion_suena_a_lo_suyo() {
        let mut c = crate::abrir(&hes_de_prueba()).unwrap();
        assert_eq!((c.ficha().formato.as_str(), c.ficha().sistema.as_str()), ("HES (HuC6280)", "PC Engine"));
        // No dice cuantas son: se han contado dos.
        assert_eq!(c.subcanciones(), 2);
        let mut s = vec![0i16; 88200];
        assert_eq!(c.tocar(&mut s), 44100);
        let hz = crate::pruebas_comunes::frecuencia(&s[8000..], 0);
        assert!((hz - 440.4).abs() < 2.0, "{hz} Hz");
        // A la izquierda (el reparto a cero de la derecha la deja 45 dB
        // por debajo, no muda), y a buen volumen.
        assert!(s.chunks_exact(2).all(|p| p[1].abs() < 100));
        assert!(s.iter().any(|v| *v > 12000) && s.iter().step_by(2).any(|v| *v == 0));
        c.elegir(1);
        c.tocar(&mut s);
        let hz = crate::pruebas_comunes::frecuencia(&s[8000..], 0);
        assert!((hz - 880.8).abs() < 4.0, "{hz} Hz");
    }
}
