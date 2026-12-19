//! Escribir un WAV de 16 bits estereo: para volcar una cancion a fichero y
//! para comprobar desde fuera lo que suena.

use std::io::Write;
use std::path::Path;

/// Escribe muestras estereo intercaladas a `hz`.
pub fn escribir(ruta: &Path, muestras: &[i16], hz: u32) -> std::io::Result<()> {
    let bytes = (muestras.len() * 2) as u32;
    let mut f = std::io::BufWriter::new(std::fs::File::create(ruta)?);
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + bytes).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?; // PCM
    f.write_all(&2u16.to_le_bytes())?; // estereo
    f.write_all(&hz.to_le_bytes())?;
    f.write_all(&(hz * 4).to_le_bytes())?; // bytes por segundo
    f.write_all(&4u16.to_le_bytes())?; // bytes por par
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&bytes.to_le_bytes())?;
    for m in muestras {
        f.write_all(&m.to_le_bytes())?;
    }
    f.flush()
}
