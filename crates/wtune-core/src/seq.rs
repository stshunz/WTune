//! Sony SEQp and VAB. Translate events and ADPCM sample zones in memory.
//! No intermediate files or General MIDI fallback for a missing bank.
use super::{bad, Track};
use crate::{Cancion, Fallo, Ficha};

fn invalid() -> Fallo {
    bad("SEQ o VAB dañado o variante no admitida")
}
fn smf(d: &[u8]) -> Result<Vec<u8>, Fallo> {
    if !d.starts_with(b"pQES\0\0\0\x01")
        || d.len() < 17
        || d.len() > 8 << 20
        || u16::from_be_bytes([d[8], d[9]]) == 0
        || d[8] >= 128
    {
        return Err(invalid());
    }
    let mut track = vec![0, 255, 81, 3];
    track.extend(&d[10..13]);
    let mut i = 15;
    let mut running = 0;
    loop {
        let mut delta = 0;
        loop {
            let b = *d.get(i).ok_or_else(invalid)?;
            i += 1;
            delta += 1;
            if delta > 4 {
                return Err(invalid());
            }
            track.push(b);
            if b & 128 == 0 {
                break;
            }
        }
        let op = *d.get(i).ok_or_else(invalid)?;
        if op >= 128 {
            running = op;
            i += 1
        }
        track.push(running);
        let size = match running {
            0x80..=0xbf | 0xe0..=0xef => 2,
            0xc0..=0xdf => 1,
            255 => {
                let kind = *d.get(i).ok_or_else(invalid)?;
                i += 1;
                match kind {
                    47 => {
                        track.extend([47, 0]);
                        break;
                    }
                    81 => {
                        track.extend([81, 3]);
                        3
                    }
                    _ => return Err(invalid()),
                }
            }
            _ => return Err(invalid()),
        };
        let data = d.get(i..i + size).ok_or_else(invalid)?;
        if running != 255 && data.iter().any(|&v| v > 127) {
            return Err(invalid());
        }
        track.extend_from_slice(data);
        i += size;
    }
    let mut midi = b"MThd\0\0\0\x06\0\0\0\x01".to_vec();
    midi.extend(&d[8..10]);
    midi.extend(b"MTrk");
    midi.extend((track.len() as u32).to_be_bytes());
    midi.extend(track);
    Ok(midi)
}
fn chunk(tag: &[u8], data: &[u8]) -> Vec<u8> {
    let mut out = tag.to_vec();
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    if data.len() % 2 != 0 {
        out.push(0)
    }
    out
}
fn named(out: &mut Vec<u8>, name: &[u8]) {
    out.extend(name);
    out.resize(out.len() + 20 - name.len(), 0)
}
fn pair(out: &mut Vec<u8>, key: u16, val: u16) {
    out.extend(key.to_le_bytes());
    out.extend(val.to_le_bytes())
}
fn word(bytes: &[u8]) -> usize {
    u16::from_le_bytes([bytes[0], bytes[1]]) as usize
}

fn soundfont(v: &[u8]) -> Result<Vec<u8>, Fallo> {
    if !v.starts_with(b"pBAV") || v.len() < 2080 {
        return Err(invalid());
    }
    let programs = word(&v[18..]);
    let samples = word(&v[22..]);
    if !(1..=128).contains(&programs) || !(1..=255).contains(&samples) {
        return Err(invalid());
    }
    let table = 2080 + 512 * programs;
    let mut pos = table + 512;
    if pos > v.len() {
        return Err(invalid());
    }
    let mut pcm = Vec::new();
    let mut shdr = vec![];
    let mut loops = vec![false];
    for i in 1..=samples {
        let n = word(&v[table + 2 * i..]) * 8;
        let data = v.get(pos..pos + n).ok_or_else(invalid)?;
        pos += n;
        if n < 16 || n % 16 != 0 {
            return Err(invalid());
        }
        let begin = (pcm.len() / 2) as u32;
        let mut start = begin;
        let mut repeat = false;
        let mut hist = (0, 0);
        for frame in data.chunks_exact(16) {
            if frame[1] & 4 != 0 {
                start = (pcm.len() / 2) as u32
            }
            let mut buf = [0; 28];
            crate::mib::trama(frame, &mut hist, &mut buf);
            for x in buf {
                pcm.extend(x.to_le_bytes())
            }
            if frame[1] & 1 != 0 {
                repeat = frame[1] & 2 != 0;
                break;
            }
        }
        let end = (pcm.len() / 2) as u32;
        loops.push(repeat);
        pcm.extend([0; 92]);
        named(&mut shdr, b"VAG");
        for n in [begin, end, start, end, 44100] {
            shdr.extend(n.to_le_bytes())
        }
        shdr.extend([60, 0, 0, 0, 1, 0]);
    }
    named(&mut shdr, b"EOS");
    shdr.extend([0; 26]);
    let (mut phdr, mut pbag, mut pgen, mut inst, mut ibag, mut igen) =
        (vec![], vec![], vec![], vec![], vec![], vec![]);
    let mut index = 0;
    for program in 0..128 {
        let p = &v[32 + program * 16..][..16];
        if p[0] == 0 {
            continue;
        }
        if index >= programs || p[0] > 16 {
            return Err(invalid());
        }
        named(&mut phdr, b"VAB");
        pair(&mut phdr, program as u16, 0);
        phdr.extend((index as u16).to_le_bytes());
        phdr.extend([0; 12]);
        pair(&mut pbag, index as u16, 0);
        pair(&mut pgen, 41, index as u16);
        named(&mut inst, b"Program");
        inst.extend(((ibag.len() / 4) as u16).to_le_bytes());
        for t in v[2080 + index * 512..][..p[0] as usize * 32].chunks_exact(32) {
            let sample = word(&t[22..]);
            if sample == 0 || sample > samples || t[6] > t[7] || t[7] > 127 || t[4] > 127 {
                return Err(invalid());
            }
            pair(&mut ibag, (igen.len() / 4) as u16, 0);
            pair(&mut igen, 43, word(&t[6..]) as u16);
            let pan = (t[3] as i16 + p[4] as i16 + v[25] as i16 - 192).clamp(-64, 64);
            pair(&mut igen, 17, (pan * 500 / 64) as u16);
            let gain =
                (v[24] as f64 * p[1] as f64 * t[2] as f64 / 127f64.powi(3)).clamp(0.0001, 1.);
            pair(&mut igen, 48, (-400. * gain.log10()) as u16);
            pair(&mut igen, 34, (-11000i16) as u16);
            pair(&mut igen, 38, (-4300i16) as u16);
            pair(&mut igen, 52, (t[5].min(127) as u16 * 100) / 128);
            pair(&mut igen, 54, loops[sample] as u16);
            pair(&mut igen, 58, t[4] as u16);
            pair(&mut igen, 53, (sample - 1) as u16);
        }
        index += 1;
    }
    if index != programs {
        return Err(invalid());
    }
    named(&mut phdr, b"EOP");
    pair(&mut phdr, 0, 0);
    phdr.extend((index as u16).to_le_bytes());
    phdr.extend([0; 12]);
    pair(&mut pbag, index as u16, 0);
    pgen.extend([0; 4]);
    named(&mut inst, b"EOI");
    inst.extend(((ibag.len() / 4) as u16).to_le_bytes());
    pair(&mut ibag, (igen.len() / 4) as u16, 0);
    igen.extend([0; 4]);
    let mut out = b"sfbk".to_vec();
    let mut info = b"INFO".to_vec();
    info.extend(chunk(b"ifil", &[2, 0, 1, 0]));
    info.extend(chunk(b"INAM", b"VAB\0"));
    out.extend(chunk(b"LIST", &info));
    let mut data = b"sdta".to_vec();
    data.extend(chunk(b"smpl", &pcm));
    out.extend(chunk(b"LIST", &data));
    let mut pdta = b"pdta".to_vec();
    let empty = vec![0; 10];
    for (tag, bytes) in [
        (b"phdr", &phdr),
        (b"pbag", &pbag),
        (b"pmod", &empty),
        (b"pgen", &pgen),
        (b"inst", &inst),
        (b"ibag", &ibag),
        (b"imod", &empty),
        (b"igen", &igen),
        (b"shdr", &shdr),
    ] {
        pdta.extend(chunk(tag, bytes))
    }
    out.extend(chunk(b"LIST", &pdta));
    Ok(chunk(b"RIFF", &out))
}
pub(super) fn open(
    d: &[u8],
    get: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<Box<dyn Cancion>, Fallo> {
    let midi = smf(d)?;
    let bank = if let Some(b) = get(".vab") {
        b
    } else if let Some(mut h) = get(".vh") {
        h.extend(get(".vb").ok_or_else(|| bad("falta el archivo VB"))?);
        h
    } else {
        get("bank.vab").ok_or_else(|| bad("falta el VAB, VH/VB o bank.vab de la secuencia"))?
    };
    let mut packet = (midi.len() as u32).to_le_bytes().to_vec();
    packet.extend(midi);
    packet.extend(soundfont(&bank)?);
    if packet.len() > 64 << 20 {
        return Err(invalid());
    }
    Track::open(
        "wt-midi",
        packet,
        Ficha {
            formato: "SEQ + VAB".into(),
            sistema: "PlayStation".into(),
            ..Default::default()
        },
        0,
    )
}
