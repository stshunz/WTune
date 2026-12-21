//! Descompresion LHA, metodo `-lh5-` (y `-lh0-`, sin comprimir): es como
//! vienen empaquetadas las canciones de Atari ST (`.ym`) y los volcados de
//! Vortex (`.vtx`).
//!
//! `-lh5-` es LZ77 con una ventana de 8 KB y codigos de Huffman que cambian
//! por bloques. Cada bloque trae cuantos simbolos lleva y tres tablas de
//! longitudes de codigo: la de las propias longitudes, la de literales y
//! largos (510 simbolos) y la de distancias (14).

use crate::Fallo;

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    acumulado: u32,
    cuantos: u32,
}

impl<'a> Bits<'a> {
    fn nuevo(d: &'a [u8]) -> Bits<'a> {
        Bits { d, pos: 0, acumulado: 0, cuantos: 0 }
    }
    /// Los `n` bits siguientes (hasta 16), el mas alto primero. Pasado el
    /// final de los datos, ceros.
    fn leer(&mut self, n: u32) -> u32 {
        while self.cuantos < n {
            let b = self.d.get(self.pos).copied().unwrap_or(0);
            self.pos += 1;
            self.acumulado = (self.acumulado << 8) | b as u32;
            self.cuantos += 8;
        }
        self.cuantos -= n;
        if n == 0 {
            0
        } else {
            (self.acumulado >> self.cuantos) & ((1u32 << n) - 1)
        }
    }
    fn agotado(&self) -> bool {
        self.pos > self.d.len() + 4
    }
}

/// Un codigo de Huffman canonico, a partir de las longitudes: los codigos se
/// reparten por longitud y, dentro de cada una, por numero de simbolo.
struct Huffman {
    /// Con un solo simbolo no hay bits que leer: siempre es ese.
    unico: Option<u16>,
    cuenta: [u16; 17],
    simbolos: Vec<u16>,
}

impl Huffman {
    fn unico(s: u16) -> Huffman {
        Huffman { unico: Some(s), cuenta: [0; 17], simbolos: Vec::new() }
    }
    fn de(longitudes: &[u8]) -> Huffman {
        let mut cuenta = [0u16; 17];
        for l in longitudes {
            cuenta[(*l).min(16) as usize] += 1;
        }
        cuenta[0] = 0;
        let mut simbolos = Vec::with_capacity(longitudes.len());
        for largo in 1..=16u8 {
            for (s, l) in longitudes.iter().enumerate() {
                if *l == largo {
                    simbolos.push(s as u16);
                }
            }
        }
        Huffman { unico: None, cuenta, simbolos }
    }
    fn leer(&self, b: &mut Bits) -> Result<u16, Fallo> {
        if let Some(s) = self.unico {
            return Ok(s);
        }
        let (mut codigo, mut primero, mut indice) = (0u32, 0u32, 0u32);
        for largo in 1..=16 {
            codigo |= b.leer(1);
            let n = self.cuenta[largo] as u32;
            if codigo < primero + n {
                return Ok(self.simbolos[(indice + codigo - primero) as usize]);
            }
            indice += n;
            primero = (primero + n) << 1;
            codigo <<= 1;
        }
        Err(Fallo::Roto("lh5: un codigo que no esta en la tabla".into()))
    }
}

/// La tabla de longitudes pequena (la de las longitudes y la de distancias).
fn tabla_corta(b: &mut Bits, simbolos: usize, bits: u32, especial: Option<usize>) -> Huffman {
    let n = b.leer(bits) as usize;
    if n == 0 {
        return Huffman::unico(b.leer(bits) as u16);
    }
    let mut l = vec![0u8; simbolos];
    let mut i = 0;
    while i < n.min(simbolos) {
        let mut c = b.leer(3);
        if c == 7 {
            while b.leer(1) == 1 && c < 16 {
                c += 1;
            }
        }
        l[i] = c as u8;
        i += 1;
        if Some(i) == especial {
            // Detras del tercero, cuantos ceros seguidos vienen.
            i += b.leer(2) as usize;
        }
    }
    Huffman::de(&l)
}

const NC: usize = 510;

/// La tabla de literales y largos, escrita con la tabla corta.
fn tabla_larga(b: &mut Bits, corta: &Huffman) -> Result<Huffman, Fallo> {
    let n = b.leer(9) as usize;
    if n == 0 {
        return Ok(Huffman::unico(b.leer(9) as u16));
    }
    let mut l = vec![0u8; NC];
    let mut i = 0;
    while i < n.min(NC) {
        let c = corta.leer(b)? as usize;
        if c <= 2 {
            // Tiradas de ceros: 1, de 3 a 18, o de 20 a 531.
            let ceros = match c {
                0 => 1,
                1 => b.leer(4) as usize + 3,
                _ => b.leer(9) as usize + 20,
            };
            i += ceros;
        } else {
            l[i] = (c - 2) as u8;
            i += 1;
        }
    }
    Ok(Huffman::de(&l))
}

/// Descomprime un flujo `-lh5-` del que se sabe cuanto ocupa descomprimido.
pub fn lh5(datos: &[u8], largo: usize) -> Result<Vec<u8>, Fallo> {
    let mut b = Bits::nuevo(datos);
    let mut salida: Vec<u8> = Vec::with_capacity(largo);
    while salida.len() < largo {
        let en_el_bloque = b.leer(16);
        if en_el_bloque == 0 || b.agotado() {
            return Err(Fallo::Roto("lh5: los datos se acaban antes de tiempo".into()));
        }
        let corta = tabla_corta(&mut b, 19, 5, Some(3));
        let literales = tabla_larga(&mut b, &corta)?;
        let distancias = tabla_corta(&mut b, 14, 4, None);
        for _ in 0..en_el_bloque {
            if salida.len() >= largo {
                break;
            }
            let c = literales.leer(&mut b)? as usize;
            if c < 256 {
                salida.push(c as u8);
            } else {
                let cuantos = c - 256 + 3;
                let p = distancias.leer(&mut b)? as u32;
                let atras = if p == 0 { 0 } else { (1usize << (p - 1)) + b.leer(p - 1) as usize } + 1;
                if atras > salida.len() {
                    // Antes del principio la ventana esta llena de espacios.
                    for _ in 0..cuantos.min(largo - salida.len()) {
                        let de = salida.len() as i64 - atras as i64;
                        salida.push(if de < 0 { b' ' } else { salida[de as usize] });
                    }
                } else {
                    for _ in 0..cuantos.min(largo - salida.len()) {
                        salida.push(salida[salida.len() - atras]);
                    }
                }
            }
            if b.agotado() {
                return Err(Fallo::Roto("lh5: los datos se acaban antes de tiempo".into()));
            }
        }
    }
    Ok(salida)
}

fn u32le(d: &[u8], i: usize) -> usize {
    d.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).unwrap_or(0)
}
fn u16le(d: &[u8], i: usize) -> usize {
    d.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).unwrap_or(0)
}

/// Si el fichero es un archivo LHA (por la marca del metodo, `-lh?-`).
pub fn es_lha(d: &[u8]) -> bool {
    d.len() > 21 && d[2] == b'-' && d[3] == b'l' && d[4] == b'h' && d[6] == b'-'
}

/// La suma de comprobacion de LHA: CRC-16 de ARC (polinomio 0xA001).
pub fn crc16(d: &[u8]) -> u16 {
    let mut c = 0u16;
    for b in d {
        c ^= *b as u16;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xA001 } else { c >> 1 };
        }
    }
    c
}

/// Lo mas que se acepta descomprimido.
const LIMITE: usize = 64 << 20;

/// Saca el primer fichero de un archivo LHA (cabeceras de nivel 0, 1 y 2).
pub fn primer_fichero(d: &[u8]) -> Result<Vec<u8>, Fallo> {
    if !es_lha(d) {
        return Err(Fallo::Desconocido);
    }
    let roto = |m: &str| Fallo::Roto(format!("LHA: {m}"));
    let metodo = d[5];
    let mut comprimido = u32le(d, 7);
    let largo = u32le(d, 11);
    let nivel = d[20];
    // Donde esta la suma del fichero: detras del nombre en los niveles 0 y
    // 1, y en un sitio fijo en el 2.
    let tras_nombre = 22 + d[21] as usize;
    let (inicio, suma) = match nivel {
        0 => (2 + d[0] as usize, (d[0] as usize >= tras_nombre).then(|| u16le(d, tras_nombre))),
        1 => {
            // Detras de la cabecera base van cabeceras extra encadenadas,
            // cada una con el tamano de la siguiente; su tamano viene
            // contado dentro del «tamano comprimido».
            let mut pos = 2 + d[0] as usize;
            let mut siguiente = u16le(d, pos - 2);
            while siguiente != 0 {
                if siguiente < 2 || pos + siguiente > d.len() {
                    return Err(roto("cabeceras extra que se salen del fichero"));
                }
                comprimido = comprimido.checked_sub(siguiente).ok_or_else(|| roto("tamanos que no cuadran"))?;
                pos += siguiente;
                siguiente = u16le(d, pos - 2);
            }
            (pos, Some(u16le(d, tras_nombre)))
        }
        2 => (u16le(d, 0), Some(u16le(d, 21))),
        n => return Err(Fallo::SinHacer(format!("archivos LHA con cabecera de nivel {n}"))),
    };
    if largo > LIMITE {
        return Err(roto("dice que ocupa mas de lo razonable"));
    }
    let cuerpo = d.get(inicio..(inicio + comprimido).min(d.len())).ok_or_else(|| roto("los datos empiezan fuera del fichero"))?;
    let salida = match metodo {
        b'0' => cuerpo[..largo.min(cuerpo.len())].to_vec(),
        b'5' => lh5(cuerpo, largo)?,
        m => return Err(Fallo::SinHacer(format!("archivos LHA con el metodo -lh{}-", m as char))),
    };
    if let Some(suma) = suma {
        if crc16(&salida) as usize != suma {
            return Err(roto("lo descomprimido no cuadra con su suma de comprobacion"));
        }
    }
    Ok(salida)
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    /// Un compresor `-lh5-` de andar por casa, para las pruebas: un solo
    /// juego de tablas con codigos casi fijos, y coincidencias buscadas a lo
    /// bruto. Lo que saca es un flujo `-lh5-` valido, no uno pequeno.
    pub fn comprimir(datos: &[u8]) -> Vec<u8> {
        struct Sale {
            v: Vec<u8>,
            acumulado: u64,
            cuantos: u32,
        }
        impl Sale {
            fn bits(&mut self, valor: u32, n: u32) {
                self.acumulado = (self.acumulado << n) | valor as u64;
                self.cuantos += n;
                while self.cuantos >= 8 {
                    self.cuantos -= 8;
                    self.v.push((self.acumulado >> self.cuantos) as u8);
                }
            }
        }
        // Las piezas: literales y (largo, distancia).
        let mut piezas: Vec<(u16, u32)> = Vec::new();
        let mut i = 0;
        while i < datos.len() {
            let (mut mejor, mut donde) = (0usize, 0usize);
            for atras in 1..=i.min(8191) {
                let mut n = 0;
                while n < 256 && i + n < datos.len() && datos[i + n - atras] == datos[i + n] {
                    n += 1;
                }
                if n > mejor {
                    mejor = n;
                    donde = atras;
                }
            }
            if mejor >= 3 {
                piezas.push(((256 + mejor - 3) as u16, donde as u32 - 1));
                i += mejor;
            } else {
                piezas.push((datos[i] as u16, 0));
                i += 1;
            }
        }
        let mut s = Sale { v: Vec::new(), acumulado: 0, cuantos: 0 };
        for bloque in piezas.chunks(60000) {
            s.bits(bloque.len() as u32, 16);
            // Tabla corta: solo los simbolos 10 y 11 (longitudes 8 y 9), con
            // un bit cada uno.
            s.bits(12, 5);
            for k in 0..12 {
                s.bits(if k >= 10 { 1 } else { 0 }, 3);
                if k == 2 {
                    s.bits(0, 2);
                }
            }
            // Literales y largos: los dos primeros simbolos con 8 bits y los
            // otros 508 con 9, que es un codigo completo.
            s.bits(510, 9);
            for k in 0..510 {
                s.bits(if k < 2 { 0 } else { 1 }, 1);
            }
            // Distancias: las dos primeras con 3 bits y las otras 12 con 4.
            s.bits(14, 4);
            for k in 0..14 {
                s.bits(if k < 2 { 3 } else { 4 }, 3);
            }
            for (c, dist) in bloque {
                let c = *c as u32;
                if c < 2 {
                    s.bits(c, 8);
                } else {
                    s.bits(4 + (c - 2), 9);
                }
                if c >= 256 {
                    let p = if *dist == 0 { 0 } else { 32 - dist.leading_zeros() };
                    if p < 2 {
                        s.bits(p, 3);
                    } else {
                        s.bits(4 + (p - 2), 4);
                    }
                    if p > 1 {
                        s.bits(dist & ((1 << (p - 1)) - 1), p - 1);
                    }
                }
            }
        }
        s.bits(0, 7);
        s.v
    }

    /// Un archivo LHA de nivel 0 con un fichero dentro.
    pub fn archivo(nombre: &str, datos: &[u8]) -> Vec<u8> {
        let c = comprimir(datos);
        let mut h = vec![0u8, 0];
        h.extend_from_slice(b"-lh5-");
        h.extend_from_slice(&(c.len() as u32).to_le_bytes());
        h.extend_from_slice(&(datos.len() as u32).to_le_bytes());
        h.extend_from_slice(&[0, 0, 0, 0, 0x20, 0, nombre.len() as u8]);
        h.extend_from_slice(nombre.as_bytes());
        h.extend_from_slice(&crc16(datos).to_le_bytes());
        h[0] = (h.len() - 2) as u8;
        h[1] = h[2..].iter().fold(0u8, |a, b| a.wrapping_add(*b));
        h.extend_from_slice(&c);
        h
    }

    #[test]
    fn lo_comprimido_vuelve_igual() {
        let mut datos = Vec::new();
        for i in 0..5000u32 {
            datos.push((i % 7) as u8);
            datos.push((i / 300) as u8);
            if i % 11 == 0 {
                datos.extend_from_slice(b"abcabcabcabc");
            }
        }
        datos.extend((0..600u32).map(|i| (i.wrapping_mul(2654435761u32) >> 24) as u8));
        let c = comprimir(&datos);
        assert!(c.len() < datos.len(), "{} de {}", c.len(), datos.len());
        assert!(lh5(&c, datos.len()).unwrap() == datos);
        let a = archivo("cancion.bin", &datos);
        assert!(es_lha(&a));
        assert!(primer_fichero(&a).unwrap() == datos);
        // Cortado, se dice; y un metodo que no se sabe, tambien.
        assert!(matches!(lh5(&c[..c.len() / 2], datos.len()), Err(Fallo::Roto(_))));
        let mut otro = a.clone();
        otro[5] = b'7';
        assert!(matches!(primer_fichero(&otro), Err(Fallo::SinHacer(_))));
        // Y con un byte cambiado, la suma de comprobacion lo caza.
        let mut otro = a.clone();
        let l = otro.len();
        otro[l - 20] ^= 0x10;
        assert!(primer_fichero(&otro).is_err());
        assert_eq!(crc16(b"123456789"), 0xBB3D);
    }

    /// Archivos de verdad, hechos por los LHA de varias maquinas (los de las
    /// pruebas de Lhasa). No vienen con WTune: si estan en
    /// `tools/tests/externos/lha/`, se descomprimen y se comprueba su suma.
    #[test]
    fn los_archivos_de_verdad_si_estan() {
        let carpeta = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/tests/externos/lha");
        let Ok(dir) = std::fs::read_dir(carpeta) else {
            eprintln!("sin {carpeta}: no se pasan");
            return;
        };
        let (mut bien, mut mal) = (0, Vec::new());
        for e in dir.filter_map(|e| e.ok()) {
            let d = std::fs::read(e.path()).unwrap();
            match primer_fichero(&d) {
                Ok(f) if !f.is_empty() || d[11..15] == [0, 0, 0, 0] => bien += 1,
                otro => mal.push(format!("{}: {:?}", e.file_name().to_string_lossy(), otro.map(|f| f.len()))),
            }
        }
        eprintln!("{bien} archivo(s) de verdad descomprimidos con su suma");
        assert!(mal.is_empty(), "{mal:?}");
    }
}
