//! Commander X16 ZSM v1. Keep the song clock separate from VERA's sample clock.
use crate::{ym2151::Ym2151, Cancion, Fallo, Ficha, HZ};
const LEVEL: [i32; 64] = [
    0, 4, 8, 12, 16, 17, 18, 20, 21, 22, 23, 25, 26, 28, 30, 31, 33, 35, 37, 40, 42, 45, 47, 50,
    53, 56, 60, 63, 67, 71, 75, 80, 85, 90, 95, 101, 107, 113, 120, 127, 135, 143, 151, 160, 170,
    180, 191, 202, 214, 227, 241, 255, 270, 286, 303, 321, 341, 361, 382, 405, 429, 455, 482, 511,
];
const PCM_LEVEL: [i32; 16] = [0, 1, 2, 3, 4, 5, 6, 8, 11, 14, 18, 23, 30, 38, 49, 64];
fn bad() -> Fallo {
    Fallo::Roto("ZSM incompleto o índice incorrecto".into())
}
fn addr(d: &[u8]) -> usize {
    u32::from_le_bytes([d[0], d[1], d[2], 0]) as usize
}

#[derive(Clone, Copy, Default)]
struct Sample {
    start: usize,
    end: usize,
    repeat: Option<usize>,
    mode: u8,
}
#[derive(Default)]
struct Channel {
    phase: u32,
    noise: u8,
    regs: [u8; 4],
}
struct State {
    channels: [Channel; 16],
    noise: u16,
    clock: u32,
    opm: Ym2151,
    sample: Sample,
    volume: i32,
    rate: u32,
    pcm_clock: u32,
    pos: usize,
    delay: u64,
    frac: u64,
}
impl Default for State {
    fn default() -> Self {
        Self {
            channels: Default::default(),
            noise: 1,
            clock: 0,
            opm: Ym2151::nuevo(3579545),
            sample: Sample::default(),
            volume: 0,
            rate: 0,
            pcm_clock: 0,
            pos: 16,
            delay: 0,
            frac: 0,
        }
    }
}
struct Song {
    d: Vec<u8>,
    info: Ficha,
    bank: [Sample; 256],
    rate: u64,
    repeat: Option<(usize, u64)>,
    state: State,
}

// Parse command boundaries once, including loop destinations. The render path
// can then read whole commands without allocating an expanded event list.
pub fn open(d: &[u8]) -> Result<Box<dyn Cancion>, Fallo> {
    if d.len() < 17 || d.len() > 64 << 20 || !d.starts_with(b"zm\x01") {
        return Err(bad());
    }
    let rate = u16::from_le_bytes([d[12], d[13]]) as u64;
    if rate == 0 || rate > HZ as u64 {
        return Err(bad());
    }
    let target = addr(&d[3..]);
    let pcm = addr(&d[6..]);
    let mut bank = [Sample::default(); 256];
    if pcm != 0 {
        let h = d.get(pcm..pcm + 4).ok_or_else(bad)?;
        if &h[..3] != b"PCM" {
            return Err(bad());
        }
        let base = pcm + 4 + (h[3] as usize + 1) * 12;
        for e in d.get(pcm + 4..base).ok_or_else(bad)?.chunks_exact(12) {
            let start = base + addr(&e[2..]);
            let len = addr(&e[5..]);
            let end = start + len;
            let mode = (e[1] >> 4) & 3;
            let stride = 1 << mode.count_ones();
            let offset = addr(&e[9..]);
            let repeat = (e[8] & 128 != 0).then_some(start + offset);
            if end > d.len()
                || len == 0
                || len % stride != 0
                || repeat.is_some() && (offset >= len || offset % stride != 0)
            {
                return Err(bad());
            }
            bank[e[0] as usize] = Sample {
                start,
                end,
                repeat,
                mode,
            };
        }
    }
    let end = if pcm == 0 { d.len() } else { pcm };
    let stream = d.get(..end).ok_or_else(bad)?;
    let mut i = 16;
    let mut ticks = 0u64;
    let mut loop_tick = None;
    let mut extra = false;
    loop {
        if i == target {
            loop_tick = Some(ticks)
        }
        let op = *stream.get(i).ok_or_else(bad)?;
        i += 1;
        match op {
            0..=63 => i += 1,
            64 => {
                let h = *stream.get(i).ok_or_else(bad)?;
                i += 1;
                let n = (h & 63) as usize;
                let data = stream.get(i..i + n).ok_or_else(bad)?;
                if h < 64 {
                    if n % 2 != 0 {
                        return Err(bad());
                    }
                    for p in data.chunks_exact(2) {
                        if p[0] == 2 && bank[p[1] as usize].end == 0 {
                            return Err(bad());
                        }
                    }
                } else if h >> 6 == 1 {
                    extra = true
                }
                i += n;
            }
            65..=127 => i += 2 * (op & 63) as usize,
            128 => break,
            _ => ticks += (op & 127) as u64,
        }
    }
    if ticks == 0 || target != 0 && loop_tick.is_none_or(|t| t >= ticks) {
        return Err(bad());
    }
    let samples = ticks * HZ as u64 / rate;
    let repeat = loop_tick.map(|t| (target, samples - t * HZ as u64 / rate));
    let info = Ficha {
        formato: if extra {
            "ZSM (sin expansiones)"
        } else {
            "ZSM · VERA + YM2151"
        }
        .into(),
        sistema: "Commander X16".into(),
        muestras: Some(samples),
        en_bucle: repeat.is_some(),
        ..Default::default()
    };
    Ok(Box::new(Song {
        d: d.to_vec(),
        info,
        bank,
        rate,
        repeat,
        state: State::default(),
    }))
}
impl Song {
    fn advance(&mut self) -> bool {
        let s = &mut self.state;
        while s.delay == 0 {
            let op = self.d[s.pos];
            if op == 128 {
                return false;
            }
            s.pos += 1;
            match op {
                0..=63 => {
                    s.channels[(op / 4) as usize].regs[(op % 4) as usize] = self.d[s.pos];
                    s.pos += 1
                }
                64 => {
                    let h = self.d[s.pos];
                    s.pos += 1;
                    let end = s.pos + (h & 63) as usize;
                    if h < 64 {
                        for pair in self.d[s.pos..end].chunks_exact(2) {
                            let v = pair[1];
                            match pair[0] {
                                0 => {
                                    s.volume = PCM_LEVEL[(v & 15) as usize];
                                    if v & 128 != 0 {
                                        s.sample = Sample::default()
                                    }
                                }
                                1 => s.rate = v as u32,
                                2 => {
                                    s.sample = self.bank[v as usize];
                                    s.pcm_clock = 0
                                }
                                _ => (),
                            }
                        }
                    }
                    s.pos = end;
                }
                65..=127 => {
                    for _ in 0..op & 63 {
                        s.opm.escribir(self.d[s.pos], self.d[s.pos + 1]);
                        s.pos += 2
                    }
                }
                _ => {
                    s.frac += (op & 127) as u64 * HZ as u64;
                    s.delay = s.frac / self.rate;
                    s.frac %= self.rate
                }
            }
        }
        s.delay -= 1;
        true
    }
    fn mix(&mut self) -> [i16; 2] {
        let s = &mut self.state;
        let (l, r) = s.opm.muestra();
        let mut mix = [(l * 32768.) as i32, (r * 32768.) as i32];
        s.clock += 25_000_000;
        let steps = s.clock / (512 * HZ);
        s.clock %= 512 * HZ;
        for _ in 0..steps {
            for ch in &mut s.channels {
                let n = s.noise;
                s.noise = (n << 1) | (((n >> 1) ^ (n >> 2) ^ (n >> 4) ^ (n >> 15)) & 1);
                let freq = u16::from_le_bytes([ch.regs[0], ch.regs[1]]) as u32;
                let next = if ch.regs[2] & 192 != 0 {
                    (ch.phase + freq) & 131071
                } else {
                    0
                };
                if next < ch.phase {
                    ch.noise = (s.noise >> 1) as u8 & 63
                }
                ch.phase = next
            }
        }
        for ch in &s.channels {
            let pan = ch.regs[2];
            if pan & 192 == 0 {
                continue;
            }
            let width = ch.regs[3] & 63;
            let phase = (ch.phase >> 10) as u8;
            let wave = match ch.regs[3] >> 6 {
                0 => {
                    if phase <= width {
                        63
                    } else {
                        0
                    }
                }
                1 => (phase >> 1) ^ (width ^ 63),
                2 => (if phase < 64 { phase } else { 127 - phase }) ^ (width ^ 63),
                _ => ch.noise,
            };
            let val = ((wave as i32 - 32) * LEVEL[(pan & 63) as usize]) >> 3;
            if pan & 64 != 0 {
                mix[0] += val
            }
            if pan & 128 != 0 {
                mix[1] += val
            }
        }
        let p = &mut s.sample;
        if p.start < p.end && s.rate > 0 {
            let wide = p.mode & 2 != 0;
            let stereo = p.mode & 1 != 0;
            for (c, v) in mix.iter_mut().enumerate() {
                let j = p.start + if stereo { c << usize::from(wide) } else { 0 };
                let amp = if wide {
                    i16::from_le_bytes([self.d[j], self.d[j + 1]]) as i32
                } else {
                    self.d[j] as i8 as i32 * 256
                };
                *v += amp * s.volume / 64;
            }
            s.pcm_clock += steps * s.rate;
            while s.pcm_clock >= 128 && p.start < p.end {
                s.pcm_clock -= 128;
                p.start += 1 << p.mode.count_ones();
                if p.start == p.end {
                    p.start = p.repeat.unwrap_or(p.end)
                }
            }
        }
        mix.map(|v| (v / 2).clamp(-32768, 32767) as i16)
    }
}
impl Cancion for Song {
    fn ficha(&self) -> &Ficha {
        &self.info
    }
    fn reiniciar(&mut self) {
        self.state = State::default()
    }
    fn al_bucle(&mut self) -> bool {
        if let Some((pos, _)) = self.repeat {
            self.state.pos = pos;
            self.state.delay = 0;
            true
        } else {
            false
        }
    }
    fn vuelta_muestras(&self) -> Option<u64> {
        self.repeat.map(|v| v.1)
    }
    fn tocar(&mut self, out: &mut [i16]) -> usize {
        let mut count = 0;
        for frame in out.chunks_exact_mut(2) {
            if !self.advance() {
                break;
            }
            frame.copy_from_slice(&self.mix());
            count += 1
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loop_timing_and_reset() {
        let data = [
            122, 109, 1, 24, 0, 0, 0, 0, 0, 0, 1, 0, 60, 0, 0, 0, 0, 157, 1, 4, 2, 127, 3, 31, 129,
            128,
        ];
        let mut song = open(&data).unwrap();
        let mut buf = [0; 1600];
        assert_eq!(song.tocar(&mut buf), 735);
        assert!(buf.chunks_exact(2).all(|p| p[1] == 0));
        assert!(buf.iter().any(|&v| v != 0));
        assert_eq!(song.vuelta_muestras(), Some(735));
        assert!(song.al_bucle());
        let mut second = [0; 1600];
        assert_eq!(song.tocar(&mut second), 735);
        song.reiniciar();
        assert_eq!(song.tocar(&mut second), 735);
        assert_eq!(buf, second);
    }
}
