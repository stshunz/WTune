//! Translate register dumps to an in-memory VGM for the isolated chip engine.
use crate::{Cancion, Fallo, Ficha};
fn bad() -> Fallo {
    Fallo::Roto("volcado incompleto o comando inválido".into())
}
fn header() -> Vec<u8> {
    let mut v = vec![0; 256];
    v[..4].copy_from_slice(b"Vgm ");
    word(&mut v, 8, 0x171);
    word(&mut v, 52, 256 - 52);
    v
}
fn word(v: &mut [u8], i: usize, n: u32) {
    v[i..i + 4].copy_from_slice(&n.to_le_bytes());
}
fn finish(
    mut v: Vec<u8>,
    samples: u32,
    fmt: &str,
    system: &str,
) -> Result<Box<dyn Cancion>, Fallo> {
    if samples == 0 {
        return Err(bad());
    }
    v.push(0x66);
    let len = v.len() as u32;
    word(&mut v, 4, len - 4);
    word(&mut v, 24, samples);
    crate::ext::arcade(
        &v,
        Ficha {
            formato: fmt.into(),
            sistema: system.into(),
            muestras: Some(samples.into()),
            ..Default::default()
        },
    )
}
pub fn sap(d: &[u8]) -> Result<Box<dyn Cancion>, Fallo> {
    let i = d
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(bad)?;
    let h = String::from_utf8_lossy(&d[..i]);
    let data = &d[i + 4..];
    let stereo = h.lines().any(|l| l == "STEREO");
    let ntsc = h.lines().any(|l| l == "NTSC");
    let clock = if ntsc { 1789773 } else { 1773447 };
    let scan = h
        .lines()
        .find_map(|l| l.strip_prefix("FASTPLAY "))
        .unwrap_or(if ntsc { "262" } else { "312" })
        .parse::<u64>()
        .map_err(|_| bad())?;
    if !(1..=1000).contains(&scan) {
        return Err(bad());
    }
    let mut v = header();
    word(&mut v, 176, clock | if stereo { 1 << 30 } else { 0 });
    let stride = if stereo { 18 } else { 9 };
    if data.len() % stride != 0 || data.len() > 16 << 20 {
        return Err(bad());
    }
    let mut total = 0u32;
    for (i, row) in data.chunks_exact(stride).enumerate() {
        for (reg, &value) in row.iter().enumerate() {
            v.extend([0xbb, (reg % 9 + 128 * (reg / 9)) as u8, value]);
        }
        let at =
            u32::try_from((i as u64 + 1) * 44100 * 114 * scan / clock as u64).map_err(|_| bad())?;
        v.push(0x61);
        v.extend(((at - total) as u16).to_le_bytes());
        total = at;
    }
    finish(v, total, "SAP R · POKEY", "Atari 8 bits")
}

#[path = "xgm2.rs"]
mod xgm2;
#[derive(Default)]
struct Album {
    tracks: Vec<(Vec<u8>, Ficha)>,
    size: usize,
    current: usize,
    run: Option<Box<dyn Cancion>>,
}
impl Album {
    fn add(&mut self, mut v: Vec<u8>, total: u32, fmt: &str) -> Result<(), Fallo> {
        self.size += v.len();
        if self.size > 64 << 20 || total == 0 || self.tracks.len() >= 128 {
            return Err(bad());
        }
        v.push(0x66);
        let len = v.len() as u32;
        word(&mut v, 4, len - 4);
        word(&mut v, 24, total);
        self.tracks.push((
            v,
            Ficha {
                formato: format!("{fmt} · YM2612 + PSG"),
                sistema: "Mega Drive".into(),
                muestras: Some(total.into()),
                ..Default::default()
            },
        ));
        Ok(())
    }
    fn open(mut self) -> Result<Box<dyn Cancion>, Fallo> {
        let (v, info) = self.tracks.first().ok_or_else(bad)?;
        if self.tracks.len() == 1 {
            return crate::ext::arcade(v, info.clone());
        }
        self.run = Some(crate::ext::arcade(v, info.clone())?);
        Ok(Box::new(self))
    }
}
impl Cancion for Album {
    fn ficha(&self) -> &Ficha {
        &self.tracks[self.current].1
    }
    fn subcanciones(&self) -> u32 {
        self.tracks.len() as u32
    }
    fn elegir(&mut self, n: u32) {
        if (n as usize) < self.tracks.len() {
            self.current = n as usize;
            self.reiniciar()
        }
    }
    fn reiniciar(&mut self) {
        self.run = None
    }
    fn tocar(&mut self, out: &mut [i16]) -> usize {
        if self.run.is_none() {
            let (v, info) = &self.tracks[self.current];
            self.run = crate::ext::arcade(v, info.clone()).ok()
        }
        self.run.as_mut().map_or(0, |t| t.tocar(out))
    }
}
pub fn xgm(d: &[u8]) -> Result<Box<dyn Cancion>, Fallo> {
    if d.starts_with(b"XGM2") {
        return xgm2::open(d);
    }
    if !d.starts_with(b"XGM ") || d.len() < 264 {
        return Err(bad());
    }
    let page = |i: usize| 256 * usize::from(u16::from_le_bytes([d[i], d[i + 1]]));
    let end = 260 + page(256);
    let samples = d.get(260..end).ok_or_else(bad)?;
    let mut data = d.get(end..).ok_or_else(bad)?;
    let mut album = Album::default();
    let size = |b: &[u8]| -> Result<usize, Fallo> {
        Ok(u32::from_le_bytes(b.get(..4).ok_or_else(bad)?.try_into().unwrap()) as usize)
    };
    while !data.is_empty() {
        let n = size(data)?;
        let (v, total) = xgm_track(data.get(4..4 + n).ok_or_else(bad)?, d[259] & 1 != 0, |id| {
            if id >= 64 {
                return Err(bad());
            }
            let start = page(id * 4);
            samples.get(start..start + page(id * 4 + 2)).ok_or_else(bad)
        })?;
        album.add(v, total, "XGM")?;
        if d[259] & 4 == 0 {
            break;
        }
        data = &data[4 + n..];
        if data.starts_with(b"Gd3 ") {
            let len = size(&data[8.min(data.len())..])?;
            data = data.get(12 + len..).ok_or_else(bad)?;
        }
    }
    album.open()
}
fn xgm_track<'a>(
    data: &[u8],
    pal: bool,
    sample: impl Fn(usize) -> Result<&'a [u8], Fallo>,
) -> Result<(Vec<u8>, u32), Fallo> {
    let size = data.len();
    let frame = if pal { 882 } else { 735 };
    let mut v = header();
    word(&mut v, 12, if pal { 3546893 } else { 3579545 });
    word(&mut v, 44, if pal { 7600489 } else { 7670454 });
    v[40] = 9;
    v[42] = 16;
    let mut voices = [(&[][..], 0u8); 4];
    let mut pos = 0;
    let mut total = 0u32;
    let mut loop_pos = None;
    if data.len() >= 4 && data[size - 4] == 0x7e {
        loop_pos =
            Some(u32::from_le_bytes([data[size - 3], data[size - 2], data[size - 1], 0]) as usize);
    }
    let mut loop_start = None;
    loop {
        if v.len() >= (64 << 20) - 8192 {
            return Err(bad());
        }
        if Some(pos) == loop_pos {
            loop_start = Some((v.len() as u32, total));
        }
        let op = *data.get(pos).ok_or_else(bad)?;
        pos += 1;
        let count = (op & 15) as usize + 1;
        let mut next = || {
            let b = *data.get(pos).ok_or_else(bad)?;
            pos += 1;
            Ok::<_, Fallo>(b)
        };
        match op {
            0 => {
                if voices.iter().all(|(s, _)| s.is_empty()) {
                    v.push(if pal { 0x63 } else { 0x62 });
                } else {
                    let mut elapsed = 0;
                    while elapsed < frame {
                        let mut mix = 0i32;
                        for (s, _) in &mut voices {
                            if let Some((&a, rest)) = s.split_first() {
                                mix += a as i8 as i32;
                                *s = rest;
                            }
                        }
                        // 14 kHz DAC on a 44.1 kHz timeline. Use absolute time to avoid drift.
                        let tick = (total as u64 + elapsed as u64) * 20 / 63;
                        let step = (((tick + 1) * 63).div_ceil(20) - total as u64 - elapsed as u64)
                            .min((frame - elapsed) as u64)
                            as u32;
                        v.extend([
                            0x52,
                            0x2a,
                            (mix + 128).clamp(0, 255) as u8,
                            0x70 + step as u8 - 1,
                        ]);
                        elapsed += step;
                    }
                }
                total = total.checked_add(frame).ok_or_else(bad)?;
            }
            0x10..=0x1f => {
                for _ in 0..count {
                    v.extend([0x50, next()?]);
                }
            }
            0x20..=0x3f => {
                for _ in 0..count {
                    v.extend([0x50 + (op >> 4), next()?, next()?]);
                }
            }
            0x40..=0x4f => {
                for _ in 0..count {
                    v.extend([0x52, 0x28, next()?]);
                }
            }
            0x50..=0x5f => {
                let id = next()? as usize;
                let voice = &mut voices[(op & 3) as usize];
                if voice.0.is_empty() || op & 12 >= voice.1 {
                    if id == 0 {
                        *voice = (&[], 0)
                    } else {
                        let sample = sample(id)?;
                        *voice = (sample, op & 12);
                        v.extend([0x52, 0x2b, 0x80]);
                    }
                }
            }
            0x7e => {
                let (offset, at) = loop_start.ok_or_else(bad)?;
                if at >= total {
                    return Err(bad());
                }
                word(&mut v, 28, offset - 28);
                word(&mut v, 32, total - at);
                break;
            }
            0x7f => break,
            _ => return Err(bad()),
        }
    }
    Ok((v, total))
}
