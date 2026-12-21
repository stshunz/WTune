//! La parte de sonido de la Saturn, para el formato SSF: un 68000, medio
//! mega de memoria y el chip SCSP (que hace `aica.rs`), que le interrumpe
//! con sus temporizadores. El programa de sonido del juego se carga en la
//! memoria, el procesador arranca como al encenderse (su pila y su
//! principio estan al comienzo de la memoria) y suena.
//!
//! Los tiempos son los de Highly Theoretical: 256 ciclos del procesador
//! por muestra de sonido.

use crate::aica::Aica;
use crate::dreamcast::Sonido;
use crate::m68k::{Bus68k, M68k};

pub const RAM: usize = 0x8_0000;
const CICLOS_POR_MUESTRA: u64 = 256;

struct Maquina {
    ram: Vec<u8>,
    scsp: Aica,
}

impl Bus68k for Maquina {
    #[inline]
    fn leer8(&mut self, d: u32) -> u8 {
        if d < RAM as u32 {
            self.ram[d as usize]
        } else if (0x10_0000..0x10_1000).contains(&d) {
            (self.scsp.leer_scsp(d & 0xFFE) >> (((d & 1) ^ 1) * 8)) as u8
        } else {
            0
        }
    }
    #[inline]
    fn leer16(&mut self, d: u32) -> u16 {
        if d < RAM as u32 - 1 {
            u16::from_be_bytes([self.ram[d as usize], self.ram[d as usize + 1]])
        } else if (0x10_0000..0x10_1000).contains(&d) {
            self.scsp.leer_scsp(d & 0xFFE) as u16
        } else {
            0
        }
    }
    #[inline]
    fn escribir8(&mut self, d: u32, v: u8) {
        if d < RAM as u32 {
            self.ram[d as usize] = v;
        } else if (0x10_0000..0x10_1000).contains(&d) {
            let de = ((d & 1) ^ 1) * 8;
            self.scsp.escribir_scsp(d & 0xFFE, (v as u32) << de, 0xFF << de);
        }
    }
    #[inline]
    fn escribir16(&mut self, d: u32, v: u16) {
        if d < RAM as u32 - 1 {
            self.ram[d as usize..d as usize + 2].copy_from_slice(&v.to_be_bytes());
        } else if (0x10_0000..0x10_1000).contains(&d) {
            self.scsp.escribir_scsp(d & 0xFFE, v as u32, 0xFFFF);
        }
    }
}

pub struct Consola {
    m: Maquina,
    cpu: M68k,
    /// Los ciclos que tiene que haber gastado el procesador al acabar la
    /// muestra que viene.
    hasta: u64,
}

impl Consola {
    pub fn arrancar(ram: Vec<u8>) -> Consola {
        let mut m = Maquina { ram, scsp: Aica::scsp() };
        let mut cpu = M68k::nuevo();
        cpu.reiniciar(&mut m);
        cpu.ciclos = 0;
        Consola { m, cpu, hasta: 0 }
    }
}

impl Sonido for Consola {
    fn muestra(&mut self) -> (i16, i16) {
        self.hasta += CICLOS_POR_MUESTRA;
        while self.cpu.ciclos < self.hasta {
            // El chip pide su interrupcion mientras no se le atienda; el
            // procesador la coge cuando su nivel se lo permite.
            let nivel = self.m.scsp.inton as u32 & 7;
            if nivel != 0 {
                self.cpu.interrumpir(&mut self.m, nivel);
            }
            self.cpu.paso(&mut self.m);
        }
        let Maquina { ram, scsp } = &mut self.m;
        scsp.muestra(ram)
    }

    fn notas(&self) -> u64 {
        self.m.scsp.notas
    }

    fn estado(&self) -> String {
        format!("instrucciones que no conoce: {} (la primera: {:X?}); suenan {} canales; va por {:06X}, con el estado {:04X}{}", self.cpu.rarezas, self.cpu.primera_rara, self.m.scsp.sonando(), self.cpu.pc, self.cpu.sr, if self.cpu.parado { ", parado" } else { "" })
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use crate::dreamcast::pruebas::fichero;
    use crate::HZ;

    /// Un SSF cuyo programa pone a sonar una onda cuadrada de 441 Hz que
    /// lleva detras (en 0x1000).
    pub fn ssf_que_suena(etiquetas: &str) -> Vec<u8> {
        // Que se escribe y en que registro del chip.
        let escrituras: [(u16, u16); 9] = [
            (0x020F, 0x0400), // volumen general
            (0x1000, 0x0002), // donde esta la muestra
            (0x0000, 0x0004),
            (100, 0x0006), // lo que mide
            (0x001F, 0x0008), // ataque al instante
            (0x001F, 0x000A),
            (0x0000, 0x000C), // a todo volumen
            (0xE000, 0x0016), // directo, a tope, en el centro
            (0x1820, 0x0000), // en bucle, y a sonar
        ];
        let mut programa: Vec<u16> = vec![
            0x0000, 0x2000, // la pila
            0x0000, 0x0400, // el principio
        ];
        programa.resize(0x200, 0);
        programa.extend([
            0x41F9, 0x0010, 0x0000, // lea $100000, a0
            0x43FA, 0x0012, // lea tabla(pc), a1      (a 0x41A)
            0x7008, // moveq #8, d0
            0x3219, // otra: move.w (a1)+, d1
            0x3419, // move.w (a1)+, d2
            0x3181, 0x2000, // move.w d1, (a0, d2.w)
            0x51C8, 0xFFF6, // dbra d0, otra
            0x60FE, // bra .
        ]);
        for (v, r) in escrituras {
            programa.extend([v, r]);
        }
        let mut datos: Vec<u8> = programa.iter().flat_map(|w| w.to_be_bytes()).collect();
        datos.resize(0x1000, 0);
        for i in 0..100 {
            datos.extend((if i < 50 { 12000i16 } else { -12000 }).to_be_bytes());
        }
        fichero(0x11, 0, &datos, etiquetas)
    }

    #[test]
    fn un_ssf_suena_y_dura_lo_que_dice() {
        let d = ssf_que_suena("title=La\nlength=0:02\n");
        assert!(crate::dreamcast::es_ssf(&d));
        let mut c = crate::abrir(&d).unwrap();
        assert_eq!((c.ficha().titulo.as_str(), c.ficha().sistema.as_str(), c.ficha().segundos()), ("La", "Saturn", Some(2.0)));
        let mut v = vec![0i16; HZ as usize * 6];
        assert_eq!(c.tocar(&mut v), HZ as usize * 2);
        let f = crate::pruebas_comunes::frecuencia(&v[..HZ as usize * 4], 0);
        assert!((f - 441.0).abs() < 1.6, "{f}");
        assert!(v.iter().any(|x| x.unsigned_abs() > 8000));
        c.reiniciar();
        let mut w = vec![0i16; HZ as usize * 6];
        assert_eq!(c.tocar(&mut w), HZ as usize * 2);
        assert!(v == w);
    }
}
