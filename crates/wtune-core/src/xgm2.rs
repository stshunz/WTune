//! SGDK XGM2. Merge independent timelines into the XGM register/DAC mixer.
use super::*;
use std::collections::BTreeMap;

fn stream(src: &[u8], packed: bool) -> Result<Vec<u8>, Fallo> {
    if !packed {
        return Ok(src.to_vec());
    }
    let mut s = src.iter().copied();
    let mut out = Vec::new();
    while let Some(h) = s.next() {
        let n = h & 31;
        let distance = if n > 1 {
            s.next().ok_or_else(bad)? as usize
        } else {
            0
        };
        for _ in 0..h >> 5 {
            out.push(s.next().ok_or_else(bad)?)
        }
        if n > 1 {
            if distance == 0 || distance > out.len() {
                return Err(bad());
            }
            for _ in 0..n {
                out.push(out[out.len() - distance])
            }
        }
        if out.len() > 4 << 20 {
            return Err(bad());
        }
    }
    Ok(out)
}

type Frames = BTreeMap<usize, Vec<u8>>;
fn delta(v: u16, n: u8) -> u16 {
    let step = (n >> 1) as u16 + 1;
    if n & 1 != 0 {
        v.wrapping_sub(step)
    } else {
        v.wrapping_add(step)
    }
}
fn psg(src: &[u8], frames: &mut Frames) -> Result<usize, Fallo> {
    let mut s = src.iter().copied();
    let mut tone = [0u16; 4];
    let mut vol = [15u16; 4];
    let mut t = 0;
    while let Some(op) = s.next() {
        if t > 216000 {
            return Err(bad());
        }
        let h = op >> 4;
        let x = op & 15;
        let mut next = || s.next().ok_or_else(bad);
        let out = frames.entry(t).or_default();
        match h {
            0 => match x {
                15 => {
                    next()?;
                    next()?;
                    next()?;
                    return Ok(t);
                }
                14 => t += 15 + next()? as usize,
                _ => t += 1 + x as usize,
            },
            1 => {
                let b = next()?;
                let c = ((b >> 5) & 3) as usize;
                tone[c] = (tone[c] & 0x3f0) | u16::from(b & 15);
                out.extend([0x10, b]);
                t += (x & 1) as usize
            }
            2..=7 => {
                let c = if h <= 3 { x >> 2 } else { h & 3 };
                let v = &mut tone[c as usize];
                if h <= 3 {
                    *v = (u16::from(x & 3) << 8) | u16::from(next()?);
                    t += (h & 1) as usize
                } else {
                    *v = delta(*v, ((x & 3) << 1) | ((x >> 2) & 1)) & 1023;
                    t += (x >> 3) as usize
                }
                out.extend([
                    if c == 3 { 0x10 } else { 0x11 },
                    0x80 | (c << 5) | (*v as u8 & 15),
                ]);
                if c != 3 {
                    out.push((*v >> 4) as u8)
                }
            }
            _ => {
                let c = h & 3;
                let v = &mut vol[c as usize];
                if h < 12 {
                    *v = x.into()
                } else {
                    *v = delta(*v, ((x & 3) << 1) | ((x >> 2) & 1)) & 15;
                    t += (x >> 3) as usize
                }
                out.extend([0x10, 0x90 | (c << 5) | *v as u8]);
            }
        }
    }
    Err(bad())
}
struct Bank<'a> {
    header: &'a [u8],
    pcm: &'a [u8],
    cache: std::collections::HashMap<(u8, bool), u8>,
    sounds: Vec<Vec<u8>>,
    size: usize,
}
fn pages(d: &[u8], at: usize) -> usize {
    u16::from_le_bytes([d[at], d[at + 1]]) as usize * 256
}
impl Bank<'_> {
    fn sound(&mut self, id: u8, half: bool) -> Result<u8, Fallo> {
        if id == 0 {
            return Ok(0);
        }
        if let Some(&v) = self.cache.get(&(id, half)) {
            return Ok(v);
        }
        let i = 10 + 2 * id as usize;
        if i + 4 > self.header.len() || self.sounds.len() >= 255 {
            return Err(bad());
        }
        let data = self
            .pcm
            .get(pages(self.header, i)..pages(self.header, i + 2))
            .ok_or_else(bad)?;
        let rate = if half { 6650 } else { 13300 };
        let len = (data.len() * 14000).div_ceil(rate);
        self.size += len;
        if self.size > 32 << 20 {
            return Err(bad());
        }
        self.sounds
            .push((0..len).map(|j| data[j * rate / 14000]).collect());
        let slot = self.sounds.len() as u8;
        self.cache.insert((id, half), slot);
        Ok(slot)
    }
}
fn fm(src: &[u8], frames: &mut Frames, bank: &mut Bank) -> Result<usize, Fallo> {
    let mut s = src.iter().copied();
    let mut regs = [[0u8; 256]; 2];
    let mut t = 0;
    while let Some(op) = s.next() {
        if t > 216000 {
            return Err(bad());
        }
        let h = op >> 4;
        let x = op & 15;
        let c = x & 3;
        let p = (x >> 2) & 1;
        let mut next = || s.next().ok_or_else(bad);
        let out = frames.entry(t).or_default();
        macro_rules! write_reg {
            ($port:expr,$reg:expr,$val:expr) => {{
                let (port, r, v): (u8, u8, u8) = ($port, $reg, $val);
                regs[port as usize][r as usize] = v;
                out.extend([0x20 + 16 * port, r, v]);
            }};
        }
        let key = |on: bool| (x & 7) | if on { 0xf0 } else { 0 };
        match h {
            0 => {
                t += if x == 15 {
                    16 + next()? as usize
                } else {
                    x as usize + 1
                }
            }
            1 => out.extend([0x50 | (x & 11), bank.sound(next()?, x & 4 != 0)?]),
            2 => {
                for i in 0..28 {
                    write_reg!(p, 0x30 + 4 * i + c, next()?)
                }
                write_reg!(p, 0xb0 + c, next()?);
                write_reg!(p, 0xb4 + c, next()?)
            }
            3 | 8 | 10 | 11 => {
                let r = if x & 8 != 0 && c != 3 {
                    0xa8 + c
                } else if x & 8 != 0 {
                    0xa2
                } else {
                    0xa0 + c
                };
                let freq = if h >= 10 {
                    let old = &regs[p as usize];
                    delta(
                        u16::from_be_bytes([old[r as usize + 4], old[r as usize]]),
                        next()?,
                    ) & 0x3fff
                } else {
                    u16::from_be_bytes([next()?, next()?])
                };
                if freq & 0x4000 != 0 {
                    write_reg!(0, 0x28, key(false))
                }
                write_reg!(p, r + 4, (freq >> 8) as u8 & 63);
                write_reg!(p, r, freq as u8);
                if freq & 0x8000 != 0 {
                    write_reg!(0, 0x28, key(true))
                }
                if h == 8 || h == 11 {
                    t += 1
                }
            }
            4 | 5 => {
                write_reg!(0, 0x28, key(x & 8 != 0));
                if h == 5 {
                    write_reg!(0, 0x28, key(x & 8 == 0))
                }
            }
            6 | 7 => write_reg!(
                h - 6,
                0xb4 + c,
                (regs[(h - 6) as usize][0xb4 + c as usize] & 63) | (x << 4 & 192)
            ),
            9 | 12 | 13 => {
                let b = next()?;
                let port = b & 1;
                let r = 0x40 + x;
                let level = if h == 9 {
                    b >> 1
                } else {
                    delta(regs[port as usize][r as usize].into(), b >> 1) as u8 & 127
                };
                write_reg!(port, r, level);
                if h == 13 {
                    t += 1
                }
            }
            14 => {
                for _ in 0..=(x & 7) {
                    write_reg!(x >> 3, next()?, next()?)
                }
            }
            _ => match x {
                0 => {}
                8 => write_reg!(0, 0x28, next()?),
                9 => write_reg!(0, 0x22, next()?),
                10 | 11 => write_reg!(0, 0x27, if x == 10 { 64 } else { 0 }),
                12 | 13 => write_reg!(0, 0x2b, if x == 12 { 128 } else { 0 }),
                15 => {
                    next()?;
                    next()?;
                    next()?;
                    return Ok(t);
                }
                _ => return Err(bad()),
            },
        }
    }
    Err(bad())
}

pub(super) fn open(d: &[u8]) -> Result<Box<dyn Cancion>, Fallo> {
    if d.len() < 260 || d[4] != 16 {
        return Err(bad());
    }
    let flags = d[5];
    let multi = flags & 2 != 0;
    let packed = flags & 8 != 0;
    let base = if multi { 1028 } else { 260 };
    let a = base + pages(d, 6);
    let b = a + pages(d, 8);
    let end = b + pages(d, 10);
    if end > d.len() {
        return Err(bad());
    }
    let mut bank = Bank {
        header: &d[..if multi { 516 } else { 260 }],
        pcm: &d[base..a],
        cache: Default::default(),
        sounds: vec![],
        size: 0,
    };
    let mut album = Album::default();
    for i in 0..if multi { 128 } else { 1 } {
        if multi && pages(d, 516 + 2 * i) == 0xffff00 {
            break;
        }
        let track = |at: usize, data: &[u8]| {
            if !multi {
                return stream(data, packed);
            }
            let pos = at + i * 2;
            let first = pages(d, pos);
            let last = if i == 127 || pages(d, pos + 2) == 0xffff00 {
                data.len()
            } else {
                pages(d, pos + 2)
            };
            if first >= last {
                return Err(bad());
            }
            stream(data.get(first..last).ok_or_else(bad)?, packed)
        };
        let mut frames = Frames::new();
        let f = fm(&track(516, &d[a..b])?, &mut frames, &mut bank)?;
        let p = psg(&track(772, &d[b..end])?, &mut frames)?;
        let mut commands = Vec::new();
        for t in 0..f.max(p) {
            if let Some(row) = frames.remove(&t) {
                commands.extend(row)
            }
            commands.push(0);
        }
        commands.push(0x7f);
        let (v, total) = xgm_track(&commands, flags & 1 != 0, |id| {
            bank.sounds.get(id - 1).map(Vec::as_slice).ok_or_else(bad)
        })?;
        album.add(v, total, "XGM2")?;
    }
    album.open()
}
