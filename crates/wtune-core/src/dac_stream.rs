// SPDX-License-Identifier: GPL-3.0-only
//! Convert a single linear YM2612 DAC stream to timestamped register writes.
//! Preserve command order and reject modes that require a different renderer.
fn word(d: &[u8], p: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(p..p + 4)?.try_into().ok()?) as usize)
}
fn wait(out: &mut Vec<u8>, n: usize) {
    if n == 0 {
        return;
    }
    if n <= 16 {
        out.push(0x70 + n as u8 - 1);
    } else {
        out.push(0x61);
        out.extend((n as u16).to_le_bytes());
    }
}
pub(super) fn expand(d: &[u8], start: usize) -> Option<Vec<u8>> {
    const LIMIT: usize = 64 << 20;
    let mut out = d.get(..start)?.to_vec();
    let mut p = start;
    let mut bank = Vec::new();
    let mut blocks = Vec::new();
    let (mut hz, mut phase, mut pos, mut end) = (0usize, 0usize, 0usize, 0usize);
    let mut timing = [735, 882];
    let mut id = None;
    let loop_at = word(d, 28)? + 28;
    let gd3 = word(d, 20)? + 20;
    let mut loop_seen = loop_at == 28;
    while out.len() < LIMIT {
        if p == loop_at {
            let at = (out.len() - 28) as u32;
            out[28..32].copy_from_slice(&at.to_le_bytes());
            loop_seen = true;
        }
        let op = *d.get(p)?;
        let len = match op {
            0x66 => {
                if !loop_seen {
                    return None;
                }
                if gd3 != 20 {
                    if gd3 <= p || gd3 >= d.len() {
                        return None;
                    }
                    let at = (out.len() + gd3 - p - 20) as u32;
                    out[20..24].copy_from_slice(&at.to_le_bytes());
                }
                if out.len() + d.len() - p > LIMIT {
                    return None;
                }
                out.extend_from_slice(&d[p..]);
                let size = (out.len() - 4) as u32;
                out[4..8].copy_from_slice(&size.to_le_bytes());
                return Some(out);
            }
            0x67 => 7 + (word(d, p + 3)? & 0x7fff_ffff),
            0x68 | 0x80..=0x8f => return None,
            0x90 | 0x91 | 0x95 => 5,
            0x92 => 6,
            0x93 => 11,
            0x94 => 2,
            0x30..=0x3f | 0x4f | 0x50 => 2,
            0x40..=0x5f | 0x61 | 0xa0..=0xbf => 3,
            0xc0..=0xdf | 0x64 => 4,
            0xe0..=0xff => 5,
            0x62 | 0x63 | 0x70..=0x7f => 1,
            _ => return None,
        };
        let b = d.get(p..p + len)?;
        p += len;
        if (0x90..=0x95).contains(&op) {
            if op == 0x90 && b[2..] == [2, 0, 42] && id.is_none() {
                id = Some(b[1]);
            }
            if id != Some(b[1]) && !(op == 0x94 && b[1] == 255) {
                return None;
            }
            match op {
                0x90 if b[2..] == [2, 0, 42] => (),
                0x91 if b[2..] == [0, 1, 0] => (),
                0x92 => {
                    hz = word(b, 2)?;
                    if !(1..=44100).contains(&hz) {
                        return None;
                    }
                }
                0x93 if b[6] == 1 => {
                    pos = word(b, 2)?;
                    end = pos + word(b, 7)?;
                    phase = 0;
                }
                0x94 => end = pos,
                0x95 if b[4] == 0 => {
                    (pos, end) = *blocks.get(u16::from_le_bytes([b[2], b[3]]) as usize)?;
                    phase = 0;
                }
                _ => return None,
            }
            if end > bank.len() {
                return None;
            }
            continue;
        }
        let mut ticks = match op {
            0x61 => u16::from_le_bytes([b[1], b[2]]) as usize,
            0x62 | 0x63 => timing[(op - 0x62) as usize],
            0x70..=0x7f => (op & 15) as usize + 1,
            _ => {
                if op == 0x67 {
                    if b[1] != 0x66
                        || b[2] != 0
                        || bank.len() + len > LIMIT
                        || blocks.len() >= 65536
                    {
                        return None;
                    }
                    blocks.push((bank.len(), bank.len() + len - 7));
                    bank.extend_from_slice(&b[7..]);
                }
                if op == 0x64 {
                    *timing.get_mut(b[1].checked_sub(0x62)? as usize)? =
                        u16::from_le_bytes([b[2], b[3]]) as usize;
                }
                out.extend_from_slice(b);
                continue;
            }
        };
        while ticks != 0 && pos < end {
            if hz == 0 || out.len() >= LIMIT {
                return None;
            }
            if phase == 0 {
                out.extend_from_slice(&[0x52, 42, bank[pos]]);
                pos += 1;
                phase = 44100;
            }
            let n = ticks.min(phase.div_ceil(hz));
            wait(&mut out, n);
            ticks -= n;
            let spent = n * hz;
            if spent >= phase {
                let excess = spent - phase;
                phase = 0;
                if excess != 0 && pos < end {
                    out.extend_from_slice(&[0x52, 42, bank[pos]]);
                    pos += 1;
                    phase = 44100 - excess;
                }
            } else {
                phase -= spent
            }
        }
        wait(&mut out, ticks);
    }
    None
}
