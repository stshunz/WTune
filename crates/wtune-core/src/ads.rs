//! Standard SShd/SSbd streams, at most two channels.
use crate::{
    mib::trama,
    nintendo::{Fuente, Grabada},
    Cancion, Fallo, Ficha, HZ,
};
struct Ads {
    data: Vec<u8>,
    channels: usize,
    block: usize,
    pcm: bool,
    frames: usize,
    pos: usize,
    history: [(i32, i32); 2],
    cache: [[i16; 28]; 2],
}
pub fn open(d: &[u8]) -> Result<Box<dyn Cancion>, Fallo> {
    let bad = || Fallo::Roto("cabecera o bloques ADS/SS2 inválidos".into());
    if d.len() < 40 || &d[32..36] != b"SSbd" {
        return Err(bad());
    }
    let val = |p: usize| u32::from_le_bytes(d[p..p + 4].try_into().unwrap()) as usize;
    let pcm = match val(8) {
        1 | 0x80000001 => true,
        2 | 16 => false,
        _ => return Err(Fallo::SinHacer("variante SShd".into())),
    };
    let (rate, channels, size) = (val(12), val(16), val(36));
    let unit = if pcm { 2 } else { 16 };
    let block = if channels == 1 { unit } else { val(20) };
    if !matches!(channels, 1 | 2)
        || !(4000..=192000).contains(&rate)
        || size == 0
        || size > d.len() - 40
        || block == 0
        || block % unit != 0
        || size % (block * channels) != 0
    {
        return Err(bad());
    }
    if d[40..].starts_with(b"PAD!") || (pcm && rate == 12000 && block == 512) {
        return Err(Fallo::SinHacer(
            "ADS con alineación o códec alternativo".into(),
        ));
    }
    let frames = size / channels / unit * if pcm { 1 } else { 28 };
    let info = Ficha {
        formato: format!(
            "ADS/SS2 {} {rate} Hz",
            if pcm { "PCM16LE" } else { "ADPCM" }
        ),
        sistema: "PlayStation 2".into(),
        muestras: Some(frames as u64 * HZ as u64 / rate as u64),
        ..Default::default()
    };
    let source = Ads {
        data: d[40..40 + size].to_vec(),
        channels,
        block,
        pcm,
        frames,
        pos: 0,
        history: [(0, 0); 2],
        cache: [[0; 28]; 2],
    };
    Ok(Box::new(Grabada::con_vuelta(
        source,
        rate as u32,
        info,
        None,
    )))
}
impl Fuente for Ads {
    fn siguiente(&mut self) -> Option<(i16, i16)> {
        if self.pos >= self.frames {
            return None;
        }
        let mut pair = [0; 2];
        let offset = if self.pcm {
            self.pos * 2
        } else {
            self.pos / 28 * 16
        };
        for c in 0..self.channels {
            let p = (offset / self.block * self.channels + c) * self.block + offset % self.block;
            pair[c] = if self.pcm {
                i16::from_le_bytes([self.data[p], self.data[p + 1]])
            } else {
                if self.pos % 28 == 0 {
                    trama(
                        &self.data[p..p + 16],
                        &mut self.history[c],
                        &mut self.cache[c],
                    );
                }
                self.cache[c][self.pos % 28]
            };
        }
        self.pos += 1;
        Some((pair[0], pair[self.channels - 1]))
    }
    fn reiniciar(&mut self) {
        self.pos = 0;
        self.history = [(0, 0); 2];
    }
    fn al_bucle(&mut self) -> bool {
        false
    }
}
