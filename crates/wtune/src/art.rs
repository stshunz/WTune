//! Lectura limitada de imágenes incrustadas. Solo se leen las cabeceras.
use crate::png::{self, Imagen};
use std::{
    fs::File,
    io::{BufReader, Read},
    path::Path,
};
const MAX: usize = 24 * 1024 * 1024;
fn be(b: &[u8]) -> usize {
    b.iter().fold(0, |v, x| v * 256 + *x as usize)
}
fn sync(b: &[u8]) -> Option<usize> {
    b.iter()
        .try_fold(0usize, |v, x| (*x < 128).then_some(v * 128 + *x as usize))
}
fn take<'a>(b: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (p, q) = b.split_at_checked(n)?;
    *b = q;
    Some(p)
}
fn sized<'a>(b: &mut &'a [u8]) -> Option<&'a [u8]> {
    let n = be(take(b, 4)?);
    take(b, n)
}
fn picture(mut b: &[u8]) -> Option<(usize, &[u8])> {
    let kind = be(take(&mut b, 4)?);
    sized(&mut b)?;
    sized(&mut b)?;
    take(&mut b, 16)?;
    Some((kind, sized(&mut b)?))
}
fn apic(mut b: &[u8], old: bool) -> Option<(usize, &[u8])> {
    let enc = take(&mut b, 1)?[0];
    let n = if old {
        3
    } else {
        b.iter().position(|v| *v == 0)? + 1
    };
    take(&mut b, n)?;
    let kind = take(&mut b, 1)?[0] as usize;
    let wide = enc == 1 || enc == 2;
    let size = if wide {
        2 * (b.chunks_exact(2).position(|v| v == [0, 0])? + 1)
    } else {
        b.iter().position(|v| *v == 0)? + 1
    };
    take(&mut b, size)?;
    Some((kind, b))
}
fn id3(mut b: &[u8], v: u8, flags: u8) -> Option<Vec<u8>> {
    let old = v == 2;
    if flags & 64 != 0 {
        let n = if v == 4 {
            sync(b.get(..4)?)?
        } else {
            be(b.get(..4)?) + 4
        };
        take(&mut b, n)?;
    }
    let mut alt = None;
    while b.first().copied().unwrap_or(0) != 0 {
        let Some(h) = take(&mut b, if old { 6 } else { 10 }) else {
            break;
        };
        let size = match v {
            2 => be(&h[3..]),
            3 => be(&h[4..8]),
            4 => sync(&h[4..8])?,
            _ => return None,
        };
        let Some(mut data) = take(&mut b, size) else {
            break;
        };
        if !h.starts_with(b"APIC") && !h.starts_with(b"PIC") {
            continue;
        }
        if v == 4 && h[9] & 1 != 0 {
            take(&mut data, 4)?;
        }
        if let Some((kind, p)) = apic(data, old) {
            let mut out = p.to_vec();
            if flags & 128 != 0 || (v == 4 && h[9] & 2 != 0) {
                out = p
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &x)| (!(x == 0 && i > 0 && p[i - 1] == 255)).then_some(x))
                    .collect();
            }
            if kind == 3 {
                return Some(out);
            }
            if alt.is_none() {
                alt = Some(out)
            }
        }
    }
    alt
}
fn base64(b: &[u8]) -> Option<Vec<u8>> {
    let (mut a, mut bits) = (0u32, 0);
    let mut out = Vec::new();
    for &x in b {
        let d = match x {
            b'A'..=b'Z' => x - 65,
            b'a'..=b'z' => x - 97 + 26,
            b'0'..=b'9' => x - 48 + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | 10 | 13 | 9 => continue,
            _ => return None,
        };
        a = (a << 6) | d as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((a >> bits) as u8)
        }
    }
    Some(out)
}
fn comment<'a>(b: &mut &'a [u8]) -> Option<&'a [u8]> {
    let n = u32::from_le_bytes(take(b, 4)?.try_into().ok()?) as usize;
    take(b, n)
}
fn comments(mut b: &[u8]) -> Option<Vec<u8>> {
    comment(&mut b)?;
    let n = u32::from_le_bytes(take(&mut b, 4)?.try_into().ok()?);
    let mut alt = None;
    for _ in 0..n.min(65536) {
        let c = comment(&mut b)?;
        let Some(idx) = c.iter().position(|&x| x == b'=') else {
            continue;
        };
        if c[..idx].eq_ignore_ascii_case(b"METADATA_BLOCK_PICTURE") {
            if let Some(d) = base64(&c[idx + 1..]) {
                if let Some((k, p)) = picture(&d) {
                    if k == 3 {
                        return Some(p.to_vec());
                    } else if alt.is_none() {
                        alt = Some(p.to_vec())
                    }
                }
            }
        } else if c[..idx].eq_ignore_ascii_case(b"COVERART") {
            alt = base64(&c[idx + 1..]);
        }
    }
    alt
}
fn block(r: &mut impl Read, n: usize) -> Option<Vec<u8>> {
    if n > MAX {
        return None;
    }
    let mut b = vec![0; n];
    r.read_exact(&mut b).ok()?;
    Some(b)
}
fn ogg(r: &mut impl Read) -> Option<Vec<u8>> {
    let mut packet = Vec::new();
    for _ in 0..512 {
        let h = block(r, 27)?;
        if !h.starts_with(b"OggS") {
            return None;
        }
        for n in block(r, h[26] as usize)? {
            let start = packet.len();
            packet.resize(start + n as usize, 0);
            r.read_exact(&mut packet[start..]).ok()?;
            if n < 255 {
                if let Some(body) = packet
                    .strip_prefix(b"\x03vorbis")
                    .or_else(|| packet.strip_prefix(b"OpusTags"))
                {
                    return comments(body);
                }
                if !packet.starts_with(b"\x01vorbis") && !packet.starts_with(b"OpusHead") {
                    return None;
                }
                packet.clear();
            }
        }
    }
    None
}
pub fn embedded(path: &Path) -> Option<Imagen> {
    let mut r = BufReader::new(File::open(path).ok()?.take(MAX as u64));
    let h = block(&mut r, 4)?;
    let bytes = if h.starts_with(b"ID3") {
        let meta = block(&mut r, 6)?;
        id3(&block(&mut r, sync(&meta[2..])?)?, h[3], meta[1])?
    } else if h == b"fLaC" {
        let mut alt = None;
        for _ in 0..512 {
            let head = block(&mut r, 4)?;
            let n = be(&head[1..]);
            if head[0] & 127 == 6 {
                let d = block(&mut r, n)?;
                if let Some((k, p)) = picture(&d) {
                    if k == 3 || alt.is_none() {
                        alt = Some(p.to_vec())
                    }
                    if k == 3 {
                        break;
                    }
                }
            } else if head[0] & 128 == 0 {
                std::io::copy(&mut r.by_ref().take(n as u64), &mut std::io::sink()).ok()?;
            }
            if head[0] & 128 != 0 {
                break;
            }
        }
        alt?
    } else if h == b"OggS" {
        ogg(&mut h.as_slice().chain(r))?
    } else {
        return None;
    };
    decode(&bytes)
}
pub fn decode(bytes: &[u8]) -> Option<Imagen> {
    if !bytes.starts_with(&[255, 216]) {
        return png::leer(bytes).ok();
    }
    use jpeg_decoder::{Decoder, PixelFormat::*};
    let mut d = Decoder::new(bytes);
    d.set_max_decoding_buffer_size(48 << 20);
    d.read_info().ok()?;
    let i = d.info()?;
    if i.width as usize * i.height as usize > 32_000_000 {
        return None;
    }
    d.scale(192, 192).ok()?;
    let pix = d.decode().ok()?;
    let i = d.info()?;
    let px = pix
        .chunks_exact(i.pixel_format.pixel_bytes())
        .map(|v| {
            let [r, g, b] = match i.pixel_format {
                RGB24 => [v[0], v[1], v[2]],
                L8 | L16 => [v[0]; 3],
                CMYK32 => {
                    std::array::from_fn(|k| ((255 - v[k]) as u16 * (255 - v[3]) as u16 / 255) as u8)
                }
            };
            u32::from_be_bytes([255, r, g, b])
        })
        .collect();
    Some(Imagen {
        ancho: i.width as usize,
        alto: i.height as usize,
        px,
    })
}
