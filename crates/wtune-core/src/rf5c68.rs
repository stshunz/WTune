//! El RF5C68 de Ricoh y su hermano el RF5C164: el PCM del Mega CD (y de las
//! placas System 18 y System 32 de Sega).
//!
//! Ocho canales que leen muestras de 8 bits de su propia RAM de 64 KB, cada
//! uno con su paso (que es el tono), su volumen, su panoramica de cuatro bits
//! por lado y su punto de vuelta. Una muestra de 0xFF no es un valor: dice
//! que se ha acabado el trozo y que hay que saltar al punto de vuelta.
//!
//! Las muestras no van en complemento a dos: el bit 7 es el signo y los otros
//! siete el valor, asi que el 0x80 y el 0x00 son los dos el silencio.
//!
//! Sigue al `rf5c68.cpp` de MAME: el chip saca una muestra cada 384 ciclos de
//! reloj, la direccion lleva once bits de parte decimal, el principio va en
//! paginas de 256 bytes y el punto de vuelta es una direccion de byte tal
//! cual.

use crate::HZ;

/// Cuantos canales tiene.
pub const CANALES: usize = 8;
/// Lo que mide su RAM.
pub const RAM: usize = 0x1_0000;

#[derive(Clone, Copy, PartialEq)]
pub enum Clase {
    /// El del Mega CD y el System 18: saca 10 bits.
    Rf5c68,
    /// El del Mega CD (lado de la consola) y el System 32: saca 16.
    Rf5c164,
}

#[derive(Clone)]
pub struct Rf5c68 {
    clase: Clase,
    ram: Vec<u8>,
    /// Que canal reciben los registros de canal.
    canal: usize,
    /// Que pagina de la RAM ve la ventana de 4 KB de la CPU.
    banco: usize,
    encendido: bool,
    /// Un bit por canal, al reves: a 1 el canal esta apagado.
    apagados: u8,
    volumen: [u8; CANALES],
    lados: [u8; CANALES],
    paso: [u16; CANALES],
    vuelta: [u16; CANALES],
    principio: [u8; CANALES],
    /// Por donde va cada canal, con 11 bits de parte decimal.
    donde: [u32; CANALES],
    /// Los que han llegado a un 0xFF que vuelve a si mismo.
    callados: [bool; CANALES],
    paso_hz: f64,
    fase: f64,
    ultima: (f64, f64),
}

impl Rf5c68 {
    pub fn nuevo(reloj: u32, clase: Clase) -> Rf5c68 {
        Rf5c68 {
            clase,
            ram: vec![0xFF; RAM],
            canal: 0,
            banco: 0,
            encendido: false,
            apagados: 0xFF,
            volumen: [0; CANALES],
            lados: [0; CANALES],
            paso: [0; CANALES],
            vuelta: [0; CANALES],
            principio: [0; CANALES],
            donde: [0; CANALES],
            callados: [false; CANALES],
            // Una muestra cada 384 ciclos.
            paso_hz: reloj as f64 / 384.0,
            fase: 0.0,
            ultima: (0.0, 0.0),
        }
    }

    /// Escribe uno de los nueve registros.
    pub fn escribir(&mut self, reg: u8, v: u8) {
        let c = self.canal;
        match reg & 0x0F {
            0x00 => self.volumen[c] = v,
            0x01 => self.lados[c] = v,
            0x02 => self.paso[c] = (self.paso[c] & 0xFF00) | v as u16,
            0x03 => self.paso[c] = (self.paso[c] & 0x00FF) | ((v as u16) << 8),
            0x04 => self.vuelta[c] = (self.vuelta[c] & 0xFF00) | v as u16,
            0x05 => self.vuelta[c] = (self.vuelta[c] & 0x00FF) | ((v as u16) << 8),
            0x06 => {
                self.principio[c] = v;
                // Con el canal apagado, el principio se coge ya.
                if self.apagados & (1 << c) != 0 {
                    self.donde[c] = (v as u32) << 19;
                    self.callados[c] = false;
                }
            }
            0x07 => {
                self.encendido = v & 0x80 != 0;
                if v & 0x40 != 0 {
                    self.canal = (v & 7) as usize;
                } else {
                    self.banco = ((v & 0x0F) as usize) << 12;
                }
            }
            0x08 => {
                // Un bit a cero enciende el canal; al apagarlo, vuelve a su
                // principio.
                for n in 0..CANALES {
                    if v & (1 << n) != 0 && self.apagados & (1 << n) == 0 {
                        self.donde[n] = (self.principio[n] as u32) << 19;
                        self.callados[n] = false;
                    }
                }
                self.apagados = v;
            }
            _ => {}
        }
    }

    /// Escribe un byte en su RAM, por donde diga la direccion de 16 bits.
    pub fn escribir_ram(&mut self, donde: u16, v: u8) {
        self.ram[donde as usize] = v;
    }

    /// Mete un trozo de RAM de golpe (lo que trae un bloque de datos de un
    /// VGM).
    pub fn cargar_ram(&mut self, desde: u16, datos: &[u8]) {
        for (i, b) in datos.iter().enumerate() {
            let p = desde as usize + i;
            if p >= RAM {
                break;
            }
            self.ram[p] = *b;
        }
    }

    /// Por donde ve la RAM la ventana de la CPU, por si hace falta.
    pub fn banco(&self) -> usize {
        self.banco
    }

    /// Un paso del chip: una muestra suya.
    fn paso_del_chip(&mut self) -> (f64, f64) {
        if !self.encendido {
            return (0.0, 0.0);
        }
        let (mut izq, mut der) = (0i32, 0i32);
        for n in 0..CANALES {
            if self.apagados & (1 << n) != 0 || self.callados[n] {
                continue;
            }
            let mut indice = ((self.donde[n] >> 11) & 0xFFFF) as usize;
            let mut muestra = self.ram[indice];
            if muestra == 0xFF {
                // Se ha acabado: al punto de vuelta.
                self.donde[n] = (self.vuelta[n] as u32) << 11;
                indice = ((self.donde[n] >> 11) & 0xFFFF) as usize;
                muestra = self.ram[indice];
                if muestra == 0xFF {
                    // Si ahi tambien hay un 0xFF, el canal se calla.
                    self.callados[n] = true;
                    continue;
                }
            }
            self.donde[n] = self.donde[n].wrapping_add(self.paso[n] as u32);
            let valor = (muestra & 0x7F) as i32;
            let gi = (self.lados[n] & 0x0F) as i32 * self.volumen[n] as i32;
            let gd = ((self.lados[n] >> 4) & 0x0F) as i32 * self.volumen[n] as i32;
            if muestra & 0x80 != 0 {
                izq += (valor * gi) >> 5;
                der += (valor * gd) >> 5;
            } else {
                izq -= (valor * gi) >> 5;
                der -= (valor * gd) >> 5;
            }
        }
        // El chip no saca todos los bits: se tiran los de abajo.
        let tirar = if self.clase == Clase::Rf5c68 { 6 } else { 0 };
        let tapa = !((1i32 << tirar) - 1);
        let izq = (izq & tapa).clamp(-32768, 32767);
        let der = (der & tapa).clamp(-32768, 32767);
        (izq as f64 / 32768.0, der as f64 / 32768.0)
    }

    /// La siguiente muestra, de -1 a 1 en cada lado.
    pub fn muestra(&mut self) -> (f64, f64) {
        self.fase += self.paso_hz / HZ as f64;
        // El chip va mas despacio que la salida: mientras no toque un paso
        // suyo, se mantiene la ultima.
        while self.fase >= 1.0 {
            self.fase -= 1.0;
            self.ultima = self.paso_del_chip();
        }
        self.ultima
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Lo que hay que escribirle para que el canal `n` toque en bucle una
    /// onda cuadrada de 32 muestras que empieza en la pagina `pagina`.
    pub fn voz(n: u8, pagina: u8, paso: u16, lados: u8) -> Vec<(u8, u8)> {
        let desde = (pagina as u16) << 8;
        vec![
            (0x07, 0xC0 | n),              // elegir el canal
            (0x00, 0xFF),                  // volumen a tope
            (0x01, lados),                 // los dos lados
            (0x02, paso as u8),
            (0x03, (paso >> 8) as u8),
            (0x04, desde as u8),           // vuelve al principio
            (0x05, (desde >> 8) as u8),
            (0x06, pagina),
            (0x07, 0x80 | 0xC0 | n),       // chip encendido
            (0x08, !(1u8 << n)),           // y este canal sonando
        ]
    }

    /// Una cuadrada de 32 muestras con el 0xFF del final, para meter en la
    /// RAM.
    pub fn onda() -> Vec<u8> {
        let mut v: Vec<u8> = Vec::new();
        for n in 0..32 {
            // Bit 7 el signo y los otros siete el valor.
            v.push(if n < 16 { 0x80 | 100 } else { 100 });
        }
        v.push(0xFF);
        v
    }

    fn frecuencia(v: &[(f64, f64)]) -> f64 {
        let media = v.iter().map(|x| x.0).sum::<f64>() / v.len() as f64;
        let cruces = v.windows(2).filter(|w| w[0].0 <= media && w[1].0 > media).count();
        cruces as f64 * HZ as f64 / v.len() as f64
    }

    fn montar(paso: u16, lados: u8) -> Rf5c68 {
        let mut c = Rf5c68::nuevo(12_500_000, Clase::Rf5c164);
        c.cargar_ram(0x100, &onda());
        for (r, v) in voz(0, 1, paso, lados) {
            c.escribir(r, v);
        }
        c
    }

    #[test]
    fn una_muestra_suena_al_tono_que_dice_su_paso() {
        // El chip saca 12500000/384 = 32552 muestras por segundo; con un
        // paso de 0x800 va una muestra de la onda por muestra del chip. La
        // onda son 32 muestras y un 0xFF detras, pero ese 0xFF no gasta
        // ninguna (al verlo se salta al punto de vuelta y se lee de ahi en
        // la misma vuelta), asi que el ciclo son 32552/32 = 1017 Hz.
        let mut c = montar(0x800, 0x11);
        let v: Vec<(f64, f64)> = (0..HZ as usize / 2).map(|_| c.muestra()).collect();
        let f = frecuencia(&v);
        assert!((f - 1017.0).abs() < 15.0, "{f} Hz");
        // A la mitad de paso, la mitad de tono.
        let mut c = montar(0x400, 0x11);
        let v: Vec<(f64, f64)> = (0..HZ as usize / 2).map(|_| c.muestra()).collect();
        let f = frecuencia(&v);
        assert!((f - 508.6).abs() < 10.0, "{f} Hz");
    }

    #[test]
    fn los_lados_y_el_volumen_mandan() {
        let pico = |lados: u8, vol: u8| {
            let mut c = montar(0x800, lados);
            c.escribir(0x00, vol);
            let v: Vec<(f64, f64)> = (0..HZ as usize / 4).map(|_| c.muestra()).collect();
            (
                v.iter().map(|x| x.0.abs()).fold(0.0, f64::max),
                v.iter().map(|x| x.1.abs()).fold(0.0, f64::max),
            )
        };
        let (i, d) = pico(0x11, 0xFF);
        assert!(i > 0.01 && (i - d).abs() < 1e-9, "igual por los dos lados: {i} y {d}");
        // Solo por la izquierda.
        let (i2, d2) = pico(0x01, 0xFF);
        assert!(i2 > 0.01 && d2 == 0.0, "{i2} y {d2}");
        // Y a menos volumen, menos nivel.
        let (i3, _) = pico(0x11, 0x40);
        assert!(i3 < i / 3.0, "{i} y {i3}");
    }

    #[test]
    fn el_ff_manda_al_punto_de_vuelta() {
        // Una onda que acaba en 0xFF y vuelve a su principio tiene que sonar
        // sin parar.
        let mut c = montar(0x800, 0x11);
        let v: Vec<(f64, f64)> = (0..HZ as usize).map(|_| c.muestra()).collect();
        let segundo_medio = &v[HZ as usize / 2..];
        let pico = segundo_medio.iter().map(|x| x.0.abs()).fold(0.0, f64::max);
        assert!(pico > 0.01, "tendria que seguir sonando: {pico}");
        // Pero si el punto de vuelta es otro 0xFF, el canal se calla.
        let mut c = montar(0x800, 0x11);
        c.escribir(0x04, 0x00);
        c.escribir(0x05, 0x00); // 0x0000, que esta a 0xFF
        let v: Vec<(f64, f64)> = (0..HZ as usize / 4).map(|_| c.muestra()).collect();
        let ultimos = &v[v.len() / 2..];
        assert!(ultimos.iter().all(|x| x.0 == 0.0), "tendria que haberse callado");
    }

    #[test]
    fn el_chip_apagado_y_el_canal_apagado_no_suenan() {
        let mut c = montar(0x800, 0x11);
        c.escribir(0x07, 0x00); // sin el bit de encendido
        let v: Vec<(f64, f64)> = (0..1000).map(|_| c.muestra()).collect();
        assert!(v.iter().all(|x| x.0 == 0.0 && x.1 == 0.0));
        let mut c = montar(0x800, 0x11);
        c.escribir(0x08, 0xFF); // todos los canales apagados
        let v: Vec<(f64, f64)> = (0..1000).map(|_| c.muestra()).collect();
        assert!(v.iter().all(|x| x.0 == 0.0 && x.1 == 0.0));
    }

    #[test]
    fn el_registro_de_control_elige_canal_o_banco() {
        let mut c = Rf5c68::nuevo(12_500_000, Clase::Rf5c68);
        c.escribir(0x07, 0xC0 | 5);
        assert_eq!(c.canal, 5);
        c.escribir(0x07, 0x03); // sin el bit 6: es un banco
        assert_eq!(c.banco(), 0x3000);
        assert_eq!(c.canal, 5, "el canal no cambia al poner el banco");
    }

    #[test]
    fn el_68_saca_menos_bits_que_el_164() {
        let valores = |clase: Clase| {
            let mut c = Rf5c68::nuevo(12_500_000, clase);
            c.cargar_ram(0x100, &onda());
            for (r, v) in voz(0, 1, 0x800, 0x11) {
                c.escribir(r, v);
            }
            // Un volumen bajito, para que se note el recorte de bits.
            c.escribir(0x00, 0x08);
            (0..200).map(|_| c.muestra().0).collect::<Vec<f64>>()
        };
        let a = valores(Clase::Rf5c68);
        let b = valores(Clase::Rf5c164);
        let pico = |v: &[f64]| v.iter().map(|x| x.abs()).fold(0.0, f64::max);
        assert!(pico(&b) > 0.0, "el 164 tendria que sacar algo");
        // El 68 tira los seis bits de abajo: todo lo que saca es multiplo de
        // 64 sobre 32768.
        let cuenta = |x: f64| (x * 32768.0).round() as i32;
        assert!(a.iter().all(|x| cuenta(*x) % 64 == 0), "el 68 tendria que ir de 64 en 64");
        assert!(b.iter().any(|x| cuenta(*x) % 64 != 0), "el 164 saca todos los bits");
    }
}
