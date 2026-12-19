//! Los `.at3` de PSP: musica grabada, comprimida con ATRAC3plus y metida en
//! un fichero WAV (RIFF). La cabecera dice los canales, la frecuencia y el
//! tamano de cada trama; el trozo `fact`, cuantas muestras son de verdad y
//! cuantas hay que tirar del principio (lo que tarda el codec en arrancar);
//! y el trozo `smpl`, donde da la vuelta la cancion.
//!
//! El codec esta en `at3p.rs`. El ATRAC3 de antes (sin «plus»), que tambien
//! va en ficheros `.at3`, no esta hecho.

use crate::at3p::{At3p, POR_TRAMA};
use crate::nintendo::{Fuente, Grabada};
use crate::{Cancion, Fallo, Ficha, HZ};

/// La marca del ATRAC3plus dentro de un WAV «extensible».
const GUID: [u8; 16] = [0xBF, 0xAA, 0x23, 0xE9, 0x58, 0xCB, 0x71, 0x44, 0xA1, 0x19, 0xFF, 0xFA, 0x01, 0xE4, 0xCE, 0x62];
/// Tramas que se descodifican antes de la que se quiere al saltar, para que
/// el solape y los filtros lleguen bien puestos.
const ARRANQUE: usize = 2;

fn u16le(d: &[u8], en: usize) -> u32 {
    d.get(en..en + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as u32).unwrap_or(0)
}

fn u32le(d: &[u8], en: usize) -> u32 {
    d.get(en..en + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0)
}

/// El trozo `nombre` de un RIFF: donde empieza su contenido y cuanto ocupa
/// (recortado a lo que haya de fichero).
fn trozo(d: &[u8], nombre: &[u8; 4]) -> Option<(usize, usize)> {
    let mut en = 12;
    while en + 8 <= d.len() {
        let largo = u32le(d, en + 4) as usize;
        if &d[en..en + 4] == nombre {
            return Some((en + 8, largo.min(d.len() - en - 8)));
        }
        en = en.checked_add(8 + largo + (largo & 1))?;
    }
    None
}

/// Que codec dice la cabecera: 1 para ATRAC3plus, 2 para el ATRAC3 viejo.
fn codec(d: &[u8]) -> Option<u8> {
    if d.len() < 12 || &d[..4] != b"RIFF" || &d[8..12] != b"WAVE" {
        return None;
    }
    let (f, largo) = trozo(d, b"fmt ")?;
    match u16le(d, f) {
        0xFFFE if largo >= 40 && d[f + 24..f + 40] == GUID => Some(1),
        0x0270 => Some(2),
        _ => None,
    }
}

pub fn es_at3(d: &[u8]) -> bool {
    codec(d).is_some()
}

pub struct At3 {
    datos: Vec<u8>,
    /// Donde empiezan las tramas, cuanto ocupa cada una y cuantas hay.
    inicio: usize,
    bloque: usize,
    tramas: usize,
    canales: usize,
    dec: At3p,
    buf: Box<[[f32; POR_TRAMA]; 2]>,
    /// La trama que hay en `buf`.
    cargada: Option<usize>,
    /// La muestra que toca, contando desde la primera que da el codec; y
    /// donde empieza la cancion, donde acaba y donde da la vuelta.
    pos: u64,
    salto: u64,
    fin: u64,
    vuelta: Option<u64>,
    /// Tramas que no se han podido descodificar (suenan a silencio).
    rotas: u32,
}

impl At3 {
    pub fn abrir(d: &[u8]) -> Result<Grabada<At3>, Fallo> {
        match codec(d) {
            None => return Err(Fallo::Desconocido),
            Some(2) => return Err(Fallo::SinHacer("ATRAC3 (el de antes del ATRAC3plus)".into())),
            _ => {}
        }
        let (f, _) = trozo(d, b"fmt ").ok_or(Fallo::Desconocido)?;
        let canales = u16le(d, f + 2) as usize;
        let hz = u32le(d, f + 4);
        let bloque = u16le(d, f + 12) as usize;
        if canales == 0 || canales > 2 {
            return Err(Fallo::SinHacer(format!("ATRAC3plus de {canales} canales")));
        }
        if !(8000..=96000).contains(&hz) {
            return Err(Fallo::Roto(format!("dice una frecuencia imposible ({hz} Hz)")));
        }
        if bloque < 8 {
            return Err(Fallo::Roto("dice un tamano de trama imposible".into()));
        }
        let (inicio, largo) = trozo(d, b"data").ok_or_else(|| Fallo::Roto("no trae sonido".into()))?;
        let tramas = largo / bloque;
        if tramas == 0 {
            return Err(Fallo::Roto("no trae ni una trama de sonido".into()));
        }
        let todo = (tramas * POR_TRAMA) as u64;
        // `fact`: las muestras de verdad y, lo ultimo, las que sobran al
        // principio.
        let (mut total, mut salto) = (todo, 0u64);
        if let Some((en, largo)) = trozo(d, b"fact") {
            if largo >= 8 {
                total = u32le(d, en) as u64;
                salto = u32le(d, en + if largo >= 12 { 8 } else { 4 }) as u64;
            }
        }
        if salto >= todo {
            salto = 0;
        }
        let mut fin = (salto + total).min(todo);
        if fin <= salto {
            fin = todo;
        }
        // `smpl`: la vuelta, contada desde la primera muestra del codec (con
        // las que sobran), y con el final incluido.
        let mut vuelta = None;
        if let Some((en, largo)) = trozo(d, b"smpl") {
            if largo >= 60 && u32le(d, en + 28) >= 1 {
                let desde = u32le(d, en + 44) as u64;
                let hasta = u32le(d, en + 48) as u64 + 1;
                if desde >= salto && desde < hasta && desde < fin {
                    vuelta = Some(desde);
                    if hasta > desde && hasta < fin {
                        fin = hasta;
                    }
                }
            }
        }
        let cuantos = if canales == 1 { "mono" } else { "estereo" };
        let ficha = Ficha {
            formato: format!("AT3 (ATRAC3plus, {cuantos}, {hz} Hz, {} kbps)", (bloque as u64 * 8 * hz as u64 / POR_TRAMA as u64 + 500) / 1000),
            sistema: "PSP".into(),
            muestras: Some((fin - salto) * HZ as u64 / hz as u64),
            en_bucle: vuelta.is_some(),
            ..Default::default()
        };
        crate::debug!("at3", "{canales} canales, {hz} Hz, tramas de {bloque} bytes ({tramas}); sobran {salto} muestras, acaba en la {fin}, vuelta {vuelta:?}");
        let at3 = At3 { datos: d.to_vec(), inicio, bloque, tramas, canales, dec: At3p::nuevo(canales), buf: Box::new([[0.0; POR_TRAMA]; 2]), cargada: None, pos: salto, salto, fin, vuelta, rotas: 0 };
        let vuelta_hz = vuelta.map(|v| (fin - v) * HZ as u64 / hz as u64);
        Ok(Grabada::con_vuelta(at3, hz, ficha, vuelta_hz))
    }

    fn descodificar(&mut self, n: usize) {
        let en = self.inicio + n * self.bloque;
        if self.dec.trama(&self.datos[en..en + self.bloque], &mut self.buf).is_err() {
            for c in self.buf.iter_mut() {
                c.fill(0.0);
            }
            self.rotas += 1;
            if self.rotas <= 3 {
                crate::warn!("at3", "la trama {n} esta rota: se queda en silencio");
            }
        }
        self.cargada = Some(n);
    }

    /// Deja en `buf` la trama `n`. Si no es la siguiente a la que habia,
    /// arranca el codec de nuevo unas tramas antes.
    fn cargar(&mut self, n: usize) {
        if self.cargada == Some(n) {
            return;
        }
        let seguida = match self.cargada {
            Some(c) => c + 1 == n,
            None => n == 0,
        };
        if !seguida {
            self.dec.reiniciar();
            for k in n.saturating_sub(ARRANQUE)..n {
                self.descodificar(k);
            }
        }
        self.descodificar(n);
    }
}

fn a_16(v: f32) -> i16 {
    v.round().clamp(-32768.0, 32767.0) as i16
}

impl Fuente for At3 {
    fn siguiente(&mut self) -> Option<(i16, i16)> {
        if self.pos >= self.fin {
            return None;
        }
        let n = (self.pos / POR_TRAMA as u64) as usize;
        if n >= self.tramas {
            return None;
        }
        self.cargar(n);
        let i = (self.pos % POR_TRAMA as u64) as usize;
        self.pos += 1;
        let izq = a_16(self.buf[0][i]);
        Some((izq, if self.canales == 2 { a_16(self.buf[1][i]) } else { izq }))
    }

    fn reiniciar(&mut self) {
        self.pos = self.salto;
        self.cargada = None;
        self.dec.reiniciar();
    }

    fn al_bucle(&mut self) -> bool {
        match self.vuelta {
            Some(v) => {
                self.pos = v;
                true
            }
            None => false,
        }
    }
}

/// Abre un `.at3` como cancion.
pub fn abrir(d: &[u8]) -> Result<Box<dyn Cancion>, Fallo> {
    At3::abrir(d).map(|c| Box::new(c) as Box<dyn Cancion>)
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Una trama de un canal hecha a mano: una sola unidad de cuantizacion
    /// con una linea de espectro (la 12 de la primera banda, hacia 135 Hz) y
    /// nada mas.
    fn trama(bloque: usize) -> Vec<u8> {
        let mut bits: Vec<bool> = Vec::new();
        let mut pon = |v: u32, n: u32| {
            for k in (0..n).rev() {
                bits.push(v >> k & 1 != 0);
            }
        };
        pon(0, 1); // empieza por cero
        pon(0, 2); // unidad de un canal
        pon(0, 5); // una unidad de cuantizacion
        pon(0, 1); // no es muda
        pon(0, 2); // bits: escritos tal cual
        pon(7, 3);
        pon(0, 2); // escala: tal cual
        pon(40, 6);
        pon(1, 1); // tabla entera
        pon(0, 1); // tipo de tabla
        pon(0, 2); // libros: tal cual
        pon(0, 1); // todos
        pon(0, 3);
        for linea in 0..16 {
            let (codigo, largo) = crate::at3p::codigo_de_espectro(6, if linea == 12 { 20 } else { 0 });
            pon(codigo, largo);
        }
        pon(0, 1); // ventanas largas
        pon(0, 1); // sin ganancia
        pon(0, 1); // sin tonos
        pon(0, 1); // sin ruido
        pon(3, 2); // fin
        let mut t = vec![0u8; bloque];
        for (i, b) in bits.iter().enumerate() {
            if *b {
                t[i / 8] |= 0x80 >> (i % 8);
            }
        }
        t
    }

    /// Un `.at3` de un canal con `tramas` tramas iguales; sobran 2048
    /// muestras al principio y da la vuelta a media cancion.
    pub fn at3_de_prueba(tramas: usize, con_vuelta: bool) -> Vec<u8> {
        let bloque = 64;
        let total = ((tramas - 1) * POR_TRAMA) as u32;
        let salto = POR_TRAMA as u32;
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&0xFFFEu16.to_le_bytes());
        fmt.extend_from_slice(&1u16.to_le_bytes());
        fmt.extend_from_slice(&44100u32.to_le_bytes());
        fmt.extend_from_slice(&(bloque as u32 * 44100 / POR_TRAMA as u32).to_le_bytes());
        fmt.extend_from_slice(&(bloque as u16).to_le_bytes());
        fmt.extend_from_slice(&0u16.to_le_bytes());
        fmt.extend_from_slice(&34u16.to_le_bytes());
        fmt.extend_from_slice(&(POR_TRAMA as u16).to_le_bytes());
        fmt.extend_from_slice(&4u32.to_le_bytes());
        fmt.extend_from_slice(&GUID);
        fmt.extend_from_slice(&[1, 0, 0x24, 0x2E, 0, 0, 0, 0, 0, 0, 0, 0]);
        let mut d = b"RIFF\0\0\0\0WAVE".to_vec();
        let mut pon = |nombre: &[u8; 4], cuerpo: &[u8]| {
            d.extend_from_slice(nombre);
            d.extend_from_slice(&(cuerpo.len() as u32).to_le_bytes());
            d.extend_from_slice(cuerpo);
        };
        pon(b"fmt ", &fmt);
        let mut fact = total.to_le_bytes().to_vec();
        fact.extend_from_slice(&salto.to_le_bytes());
        pon(b"fact", &fact);
        if con_vuelta {
            let mut smpl = vec![0u8; 60];
            smpl[28..32].copy_from_slice(&1u32.to_le_bytes());
            smpl[44..48].copy_from_slice(&(salto + total / 2).to_le_bytes());
            smpl[48..52].copy_from_slice(&(salto + total - 1).to_le_bytes());
            pon(b"smpl", &smpl);
        }
        let una = trama(bloque);
        let datos: Vec<u8> = (0..tramas).flat_map(|_| una.clone()).collect();
        pon(b"data", &datos);
        let largo = (d.len() - 8) as u32;
        d[4..8].copy_from_slice(&largo.to_le_bytes());
        d
    }

    #[test]
    fn un_at3_suena_y_da_la_vuelta() {
        let d = at3_de_prueba(12, true);
        assert!(es_at3(&d));
        let mut c = abrir(&d).unwrap();
        let total = 11 * POR_TRAMA;
        assert_eq!(c.ficha().muestras, Some(total as u64));
        assert!(c.ficha().en_bucle);
        assert_eq!(c.vuelta_muestras(), Some((total - total / 2) as u64));
        let mut m = vec![0i16; (total + 100) * 2];
        let hechos = c.tocar(&mut m);
        assert_eq!(hechos, total);
        // Suena, y por los dos lados lo mismo.
        let pico = m[..total * 2].iter().map(|v| v.unsigned_abs()).max().unwrap();
        assert!(pico > 100, "pico {pico}");
        assert!(m[..total * 2].chunks_exact(2).all(|p| p[0] == p[1]));
        // La linea 12 de la primera banda anda por los 135 Hz: se cuentan
        // los cruces por cero de un segundo.
        let izq: Vec<i16> = m[..total * 2].chunks_exact(2).map(|p| p[0]).collect();
        let cruces = izq[..44100.min(izq.len())].windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
        let segundos = 44100.min(izq.len()) as f64 / 44100.0;
        let hz = cruces as f64 / segundos;
        assert!((100.0..170.0).contains(&hz), "{hz} Hz");
        // Al dar la vuelta sigue desde la mitad: lo mismo que sono alli
        // (casi: el codec arranca de nuevo dos tramas antes). La primera
        // muestra es todavia la ultima de antes de la vuelta.
        assert!(c.al_bucle());
        let mut otra = vec![0i16; 2000];
        assert_eq!(c.tocar(&mut otra), 1000);
        let en = total / 2;
        let dif = (1..1000).map(|i| (otra[i * 2] as i32 - izq[en + i] as i32).abs()).max().unwrap();
        assert!(dif <= 2, "al dar la vuelta se va {dif}");
        // Y empezar de nuevo da lo mismo que la primera vez.
        c.reiniciar();
        let mut de_nuevo = vec![0i16; 2000];
        c.tocar(&mut de_nuevo);
        assert_eq!(&de_nuevo[..], &m[..2000]);
    }

    #[test]
    fn el_atrac3_viejo_se_dice_que_no_esta_hecho() {
        let mut d = at3_de_prueba(3, false);
        // La marca del ATRAC3 de antes.
        d[20] = 0x70;
        d[21] = 0x02;
        assert!(es_at3(&d));
        assert!(matches!(abrir(&d), Err(Fallo::SinHacer(_))));
        // Y un WAV corriente no es cosa de WTune.
        d[20] = 1;
        d[21] = 0;
        assert!(!es_at3(&d));
    }

    /// Para mirar un `.at3` de verdad: `AT3=fichero [CRUDO=salida]`. Saca
    /// todo lo que da el codec (sin quitar el principio), en 16 bits, para
    /// compararlo con otro descodificador.
    #[test]
    #[ignore]
    fn mirar_at3() {
        let Ok(ruta) = std::env::var("AT3") else { return };
        let d = std::fs::read(&ruta).unwrap();
        let (f, _) = trozo(&d, b"fmt ").unwrap();
        let canales = u16le(&d, f + 2) as usize;
        let bloque = u16le(&d, f + 12) as usize;
        let (inicio, largo) = trozo(&d, b"data").unwrap();
        let mut dec = At3p::nuevo(canales);
        let mut buf = Box::new([[0f32; POR_TRAMA]; 2]);
        let mut crudo = Vec::new();
        let (mut rotas, mut recortes) = (0, 0);
        let antes = std::time::Instant::now();
        let tramas = largo / bloque;
        for n in 0..tramas {
            let en = inicio + n * bloque;
            if let Err(e) = dec.trama(&d[en..en + bloque], &mut buf) {
                rotas += 1;
                if rotas <= 5 {
                    println!("trama {n}: {}", e.0);
                }
                buf[0].fill(0.0);
                buf[1].fill(0.0);
            }
            for i in 0..POR_TRAMA {
                for c in buf.iter().take(canales) {
                    if c[i].abs() > 32767.5 {
                        recortes += 1;
                    }
                    crudo.extend_from_slice(&a_16(c[i]).to_le_bytes());
                }
            }
        }
        let tardo = antes.elapsed().as_secs_f64();
        let dura = (tramas * POR_TRAMA) as f64 / 44100.0;
        println!("{ruta}: {canales} canales, {tramas} tramas de {bloque}, {rotas} rotas, {recortes} recortes, {:.1} veces el tiempo real", dura / tardo);
        if let Ok(salida) = std::env::var("CRUDO") {
            std::fs::write(salida, crudo).unwrap();
        }
    }
}
