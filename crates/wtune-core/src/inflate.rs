//! Descompresor DEFLATE (RFC 1951) y envoltorio zlib (RFC 1950).
//!
//! Escrito a mano porque el nucleo no tiene dependencias y porque un ROM
//! comprimido son unos pocos megas: no hace falta la implementacion mas rapida
//! del mundo, hace falta una correcta. El algoritmo de decodificacion Huffman
//! es el canonico (el mismo esquema que usa `puff`, la implementacion de
//! referencia de zlib), que es facil de auditar.
//!
//! Esta validado contra miles de casos generados con zlib: datos aleatorios,
//! datos muy repetitivos, bloques almacenados, ficheros vacios y ROMs reales.

use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// Se ha acabado la entrada antes de terminar.
    SinDatos,
    /// Tipo de bloque reservado o cabecera invalida.
    BloqueInvalido(u32),
    /// Tabla de Huffman incompleta o incoherente.
    HuffmanInvalido(&'static str),
    /// Codigo de longitud o distancia fuera de rango.
    CodigoInvalido(u32),
    /// Una distancia apunta antes del principio de la salida.
    DistanciaInvalida { distancia: usize, salida: usize },
    /// La salida supera el limite pedido (proteccion contra bombas zip).
    DemasiadoGrande(usize),
    /// Cabecera zlib invalida.
    ZlibInvalido,
    /// La suma de comprobacion no cuadra.
    ChecksumMal { esperado: u32, obtenido: u32 },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::SinDatos => write!(f, "datos comprimidos truncados"),
            Error::BloqueInvalido(t) => write!(f, "tipo de bloque invalido: {t}"),
            Error::HuffmanInvalido(q) => write!(f, "tabla de Huffman invalida: {q}"),
            Error::CodigoInvalido(c) => write!(f, "codigo invalido: {c}"),
            Error::DistanciaInvalida { distancia, salida } => write!(
                f,
                "distancia {distancia} mayor que la salida producida ({salida} bytes)"
            ),
            Error::DemasiadoGrande(max) => {
                write!(f, "la salida supera el limite de {max} bytes")
            }
            Error::ZlibInvalido => write!(f, "cabecera zlib invalida"),
            Error::ChecksumMal { esperado, obtenido } => write!(
                f,
                "suma de comprobacion incorrecta: se esperaba {esperado:08x} y sale {obtenido:08x}"
            ),
        }
    }
}

struct LectorBits<'a> {
    datos: &'a [u8],
    pos: usize,
    /// Bits ya leidos del byte actual (0..8).
    bit: u32,
}

impl<'a> LectorBits<'a> {
    fn nuevo(datos: &'a [u8]) -> Self {
        LectorBits { datos, pos: 0, bit: 0 }
    }

    /// Lee `n` bits, el menos significativo primero (como manda DEFLATE).
    fn bits(&mut self, n: u32) -> Result<u32, Error> {
        let mut valor = 0u32;
        for i in 0..n {
            if self.pos >= self.datos.len() {
                return Err(Error::SinDatos);
            }
            let b = (self.datos[self.pos] >> self.bit) & 1;
            valor |= (b as u32) << i;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.pos += 1;
            }
        }
        Ok(valor)
    }

    /// Descarta lo que quede del byte en curso.
    fn alinear(&mut self) {
        if self.bit != 0 {
            self.bit = 0;
            self.pos += 1;
        }
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if self.pos + n > self.datos.len() {
            return Err(Error::SinDatos);
        }
        let s = &self.datos[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
}

/// Tabla de Huffman canonica: cuantos codigos hay de cada longitud y los
/// simbolos ordenados.
struct Huffman {
    cuentas: [u16; 16],
    simbolos: Vec<u16>,
}

impl Huffman {
    fn desde_longitudes(longitudes: &[u8]) -> Result<Huffman, Error> {
        let mut cuentas = [0u16; 16];
        for &l in longitudes {
            if l as usize > 15 {
                return Err(Error::HuffmanInvalido("longitud mayor que 15"));
            }
            cuentas[l as usize] += 1;
        }
        // La longitud 0 significa "este simbolo no se usa".
        cuentas[0] = 0;

        // Comprobacion de que el codigo no esta sobre-suscrito.
        let mut sobrante: i32 = 1;
        for len in 1..16 {
            sobrante <<= 1;
            sobrante -= cuentas[len] as i32;
            if sobrante < 0 {
                return Err(Error::HuffmanInvalido("codigo sobre-suscrito"));
            }
        }

        let mut offsets = [0u16; 16];
        for len in 1..15 {
            offsets[len + 1] = offsets[len] + cuentas[len];
        }
        let total: usize = cuentas.iter().map(|&c| c as usize).sum();
        let mut simbolos = vec![0u16; total];
        for (simbolo, &l) in longitudes.iter().enumerate() {
            if l != 0 {
                simbolos[offsets[l as usize] as usize] = simbolo as u16;
                offsets[l as usize] += 1;
            }
        }
        Ok(Huffman { cuentas, simbolos })
    }

    fn decodificar(&self, br: &mut LectorBits<'_>) -> Result<u16, Error> {
        let mut codigo: i32 = 0;
        let mut primero: i32 = 0;
        let mut indice: i32 = 0;
        for len in 1..16 {
            codigo |= br.bits(1)? as i32;
            let cuenta = self.cuentas[len] as i32;
            if codigo - primero < cuenta {
                return Ok(self.simbolos[(indice + (codigo - primero)) as usize]);
            }
            indice += cuenta;
            primero = (primero + cuenta) << 1;
            codigo <<= 1;
        }
        Err(Error::HuffmanInvalido("codigo sin simbolo"))
    }
}

// Tablas del RFC 1951, seccion 3.2.5
const LONG_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LONG_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

fn huffman_fijo() -> (Huffman, Huffman) {
    let mut ll = [0u8; 288];
    for (i, l) in ll.iter_mut().enumerate() {
        *l = match i {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    let dd = [5u8; 30];
    (
        Huffman::desde_longitudes(&ll).expect("tabla fija de literales"),
        Huffman::desde_longitudes(&dd).expect("tabla fija de distancias"),
    )
}

/// Descomprime un flujo DEFLATE crudo (sin cabecera zlib ni gzip).
///
/// `limite` protege contra bombas de descompresion: si se sabe el tamano real
/// (el ZIP lo trae en su indice), conviene pasarlo.
pub fn inflate(entrada: &[u8], limite: usize) -> Result<Vec<u8>, Error> {
    let mut br = LectorBits::nuevo(entrada);
    let mut salida: Vec<u8> = Vec::with_capacity(entrada.len() * 4);

    loop {
        let ultimo = br.bits(1)?;
        let tipo = br.bits(2)?;
        match tipo {
            0 => {
                // Bloque almacenado tal cual.
                br.alinear();
                let cab = br.bytes(4)?;
                let len = u16::from_le_bytes([cab[0], cab[1]]) as usize;
                let nlen = u16::from_le_bytes([cab[2], cab[3]]) as usize;
                if len != !nlen & 0xffff {
                    return Err(Error::BloqueInvalido(0));
                }
                if salida.len() + len > limite {
                    return Err(Error::DemasiadoGrande(limite));
                }
                salida.extend_from_slice(br.bytes(len)?);
            }
            1 | 2 => {
                let (hl, hd) = if tipo == 1 {
                    huffman_fijo()
                } else {
                    leer_tablas_dinamicas(&mut br)?
                };
                loop {
                    let simbolo = hl.decodificar(&mut br)?;
                    match simbolo {
                        0..=255 => {
                            if salida.len() + 1 > limite {
                                return Err(Error::DemasiadoGrande(limite));
                            }
                            salida.push(simbolo as u8);
                        }
                        256 => break,
                        257..=285 => {
                            let i = (simbolo - 257) as usize;
                            let longitud = LONG_BASE[i] as usize
                                + br.bits(LONG_EXTRA[i] as u32)? as usize;
                            let ds = hd.decodificar(&mut br)?;
                            if ds as usize >= DIST_BASE.len() {
                                return Err(Error::CodigoInvalido(ds as u32));
                            }
                            let di = ds as usize;
                            let distancia = DIST_BASE[di] as usize
                                + br.bits(DIST_EXTRA[di] as u32)? as usize;
                            if distancia > salida.len() {
                                return Err(Error::DistanciaInvalida {
                                    distancia,
                                    salida: salida.len(),
                                });
                            }
                            if salida.len() + longitud > limite {
                                return Err(Error::DemasiadoGrande(limite));
                            }
                            // Copia solapada: tiene que ser byte a byte, porque
                            // la distancia puede ser menor que la longitud (es
                            // justo asi como DEFLATE repite patrones).
                            let inicio = salida.len() - distancia;
                            for k in 0..longitud {
                                let b = salida[inicio + k];
                                salida.push(b);
                            }
                        }
                        _ => return Err(Error::CodigoInvalido(simbolo as u32)),
                    }
                }
            }
            otro => return Err(Error::BloqueInvalido(otro)),
        }
        if ultimo == 1 {
            break;
        }
    }
    Ok(salida)
}

fn leer_tablas_dinamicas(br: &mut LectorBits<'_>) -> Result<(Huffman, Huffman), Error> {
    const ORDEN: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let hlit = br.bits(5)? as usize + 257;
    let hdist = br.bits(5)? as usize + 1;
    let hclen = br.bits(4)? as usize + 4;
    if hlit > 288 || hdist > 32 {
        return Err(Error::HuffmanInvalido("numero de codigos fuera de rango"));
    }

    let mut lc = [0u8; 19];
    for i in 0..hclen {
        lc[ORDEN[i]] = br.bits(3)? as u8;
    }
    let hc = Huffman::desde_longitudes(&lc)?;

    let mut longitudes = vec![0u8; hlit + hdist];
    let mut i = 0;
    while i < longitudes.len() {
        let s = hc.decodificar(br)?;
        match s {
            0..=15 => {
                longitudes[i] = s as u8;
                i += 1;
            }
            16 => {
                if i == 0 {
                    return Err(Error::HuffmanInvalido("repeticion sin longitud previa"));
                }
                let anterior = longitudes[i - 1];
                let veces = 3 + br.bits(2)? as usize;
                for _ in 0..veces {
                    if i >= longitudes.len() {
                        return Err(Error::HuffmanInvalido("repeticion desbordada"));
                    }
                    longitudes[i] = anterior;
                    i += 1;
                }
            }
            17 => {
                let veces = 3 + br.bits(3)? as usize;
                i += veces;
                if i > longitudes.len() {
                    return Err(Error::HuffmanInvalido("ceros desbordados"));
                }
            }
            18 => {
                let veces = 11 + br.bits(7)? as usize;
                i += veces;
                if i > longitudes.len() {
                    return Err(Error::HuffmanInvalido("ceros desbordados"));
                }
            }
            _ => return Err(Error::HuffmanInvalido("simbolo de longitud invalido")),
        }
    }

    let hl = Huffman::desde_longitudes(&longitudes[..hlit])?;
    let hd = Huffman::desde_longitudes(&longitudes[hlit..])?;
    Ok((hl, hd))
}

/// Adler-32 (RFC 1950), para comprobar los flujos zlib.
pub fn adler32(datos: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &x in datos {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// Descomprime un flujo con envoltorio zlib y comprueba el Adler-32.
pub fn inflate_zlib(entrada: &[u8], limite: usize) -> Result<Vec<u8>, Error> {
    if entrada.len() < 6 {
        return Err(Error::ZlibInvalido);
    }
    let cmf = entrada[0];
    let flg = entrada[1];
    if (cmf & 0x0f) != 8 || ((cmf as u16) << 8 | flg as u16) % 31 != 0 {
        return Err(Error::ZlibInvalido);
    }
    if (flg & 0x20) != 0 {
        // Diccionario preestablecido: no se usa en la practica.
        return Err(Error::ZlibInvalido);
    }
    let cuerpo = &entrada[2..entrada.len() - 4];
    let salida = inflate(cuerpo, limite)?;
    let esperado = u32::from_be_bytes([
        entrada[entrada.len() - 4],
        entrada[entrada.len() - 3],
        entrada[entrada.len() - 2],
        entrada[entrada.len() - 1],
    ]);
    let obtenido = adler32(&salida);
    if esperado != obtenido {
        return Err(Error::ChecksumMal { esperado, obtenido });
    }
    Ok(salida)
}

/// CRC-32 (el de ZIP y gzip), tabla generada al vuelo la primera vez.
pub fn crc32(datos: &[u8]) -> u32 {
    use std::sync::OnceLock;
    static TABLA: OnceLock<[u32; 256]> = OnceLock::new();
    let tabla = TABLA.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, e) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *e = c;
        }
        t
    });
    let mut crc = 0xFFFF_FFFFu32;
    for &b in datos {
        crc = tabla[((crc ^ b as u32) & 0xff) as usize] ^ (crc >> 8);
    }
    !crc
}
