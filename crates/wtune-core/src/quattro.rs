//! Map QuattroPlay INI, BridgeM1 lists and individual Hoot entries onto
//! the supported Namco drivers. Only sibling ROMs are passed to the worker.
use super::bad;
use crate::Fallo;
type Get<'a> = &'a dyn Fn(&str) -> Option<Vec<u8>>;
fn invalid() -> Fallo {
    bad("perfil o lista de Namco no compatible")
}
pub(super) fn num(s: &str) -> Result<usize, Fallo> {
    if let Some(hex) = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .or_else(|| s.strip_prefix("$"))
    {
        usize::from_str_radix(hex, 16)
    } else {
        s.parse()
    }
    .map_err(|_| invalid())
}
pub(super) fn attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let v = tag
        .split_once(key)?
        .1
        .trim_start()
        .strip_prefix('=')?
        .trim_start();
    let q = v.chars().next()?;
    if q != '"' && q != '\'' {
        return None;
    }
    v[1..].split_once(q).map(|p| p.0)
}
pub(super) fn titles<'a>(ext: &str, s: &'a str) -> Result<(&'a str, Vec<(usize, String)>), Fallo> {
    let mut tracks = vec![];
    let name = if ext == "lst" {
        let mut name = "";
        let mut main = false;
        for line in s.lines().map(str::trim) {
            if let Some(id) = line.strip_prefix("$name=") {
                name = id.trim()
            }
            if line == "$main" {
                main = true
            }
            if line == "$end" {
                break;
            }
            if main {
                if let Some((id, title)) = line
                    .strip_prefix('#')
                    .and_then(|v| v.split_once(char::is_whitespace))
                {
                    tracks.push((num(id)?, title.trim().to_owned()));
                }
            }
        }
        name
    } else {
        let mut lists = s.split("<romlist").skip(1);
        let tag = lists.next().ok_or_else(invalid)?;
        if lists.next().is_some() {
            return Err(bad("elige un único juego de Hoot"));
        }
        let name = attr(tag.split('>').next().unwrap(), "archive").ok_or_else(invalid)?;
        let entries = tag
            .split_once("<titlelist")
            .and_then(|(_, v)| v.split_once("</titlelist>"))
            .ok_or_else(invalid)?
            .0;
        for item in entries.split("<title").skip(1) {
            let (attrs, rest) = item.split_once('>').ok_or_else(invalid)?;
            let id = num(attr(attrs, "code").ok_or_else(invalid)?)?;
            let title = rest
                .split_once("</title>")
                .ok_or_else(invalid)?
                .0
                .trim()
                .replace("&amp;", "&")
                .replace("&lt;", "<")
                .replace("&gt;", ">");
            tracks.push((id, title));
        }
        name
    };
    if tracks.is_empty()
        || name.is_empty()
        || !name
            .bytes()
            .all(|v| v.is_ascii_alphanumeric() || v == b'_' || v == b'-')
    {
        return Err(invalid());
    }
    Ok((name, tracks))
}
#[derive(Default)]
struct Wave<'a> {
    file: &'a str,
    pos: usize,
    len: usize,
    offset: usize,
    swap: bool,
}
fn fixed(out: &mut Vec<u8>, s: &str, n: usize) {
    let l = s.len().min(n - 1);
    out.extend(&s.as_bytes()[..l]);
    out.resize(out.len() + n - l, 0)
}
fn swap(d: &mut [u8]) {
    for pair in d.chunks_exact_mut(2) {
        pair.swap(0, 1)
    }
}
fn read(name: &str, get: Get) -> Result<Vec<u8>, Fallo> {
    if name.is_empty()
        || name.contains(['/', '\\', '\0'])
        || name.starts_with('.')
        || name.len() > 128
    {
        return Err(invalid());
    }
    get(name).ok_or_else(|| bad(&format!("falta la ROM de sonido {name}")))
}
pub(super) fn pack(ext: &str, d: &[u8], get: Get) -> Result<Vec<u8>, Fallo> {
    if d.len() > 1 << 20 {
        return Err(invalid());
    }
    let text = String::from_utf8_lossy(d);
    let mut tracks = vec![];
    let local;
    let external = ext == "xml" || ext == "lst";
    let cfg = if external {
        let (name, list) = titles(ext, &text)?;
        tracks = list;
        local = get(&format!("{name}.ini")).or_else(|| get(&format!("{name}.qpi")));
        if let Some(ref b) = local {
            std::str::from_utf8(b).map_err(|_| invalid())?
        } else {
            return Err(bad("se necesita el perfil .ini o .qpi junto a la lista"));
        }
    } else {
        &text
    };
    if cfg.len() > 1 << 20 {
        return Err(invalid());
    }
    let zip = std::cell::OnceCell::new();
    let archive = if external {
        Some(titles(ext, &text)?.0)
    } else {
        None
    };
    let sibling = |name: &str| {
        get(name).or_else(|| {
            let key = archive?;
            let data = zip.get_or_init(|| get(&format!("{key}.zip"))).as_ref()?;
            member(data, name, None)
        })
    };
    let get: Get = &sibling;
    let mut files = vec![];
    let mut waves: Vec<Wave> = vec![];
    let mut config = vec![];
    let mut patches = vec![];
    let mut section = String::new();
    let mut driver = 0u32;
    let mut kind = "";
    let mut gain = 1f32;
    let mut rear = 0;
    let mut clock = 0;
    let mut swap_data = false;
    let mut interleave = false;
    let mut addr = 0usize;
    for line in cfg.lines() {
        let line = line.split(';').next().unwrap().trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].to_ascii_lowercase();
            if section.starts_with("wave.") {
                waves.push(Wave::default())
            }
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim().to_ascii_lowercase();
        let key = k.as_str();
        let v = v.trim().trim_matches('"');
        match section.as_str() {
            "data" => match key {
                "driver" => {
                    driver = match v.to_ascii_lowercase().as_str() {
                        "quattro" => 1,
                        "system2x" => 2,
                        _ => return Err(invalid()),
                    }
                }
                "type" => kind = v,
                "filename" => files.push(v),
                "gain" => gain = v.parse().map_err(|_| invalid())?,
                "muterear" => rear = num(v)?,
                "chipfreq" => clock = num(v)?,
                "byteswap" => swap_data = num(v)? != 0,
                "interleave" => interleave = num(v)? != 0,
                _ => (),
            },
            "config" => {
                fixed(&mut config, key, 16);
                fixed(&mut config, v, 48)
            }
            "patch" => match key {
                "address" => addr = num(v)?,
                "song" => addr = num(v)?.checked_mul(3).ok_or_else(invalid)?,
                "byte" | "word" | "pos" => {
                    let n = if key == "byte" {
                        1
                    } else if key == "word" {
                        2
                    } else {
                        3
                    };
                    patches.push((addr, n, (num(v)? as u32).to_le_bytes()));
                    addr = addr.checked_add(n).ok_or_else(invalid)?
                }
                _ => (),
            },
            "playlist" if !external => {
                if let Ok(id) = usize::from_str_radix(key.trim_start_matches("0x"), 16) {
                    tracks.push((id, v.to_owned()))
                }
            }
            s if s.starts_with("wave.") => {
                let w = waves.last_mut().ok_or_else(invalid)?;
                match key {
                    "filename" => w.file = v,
                    "length" => w.len = num(v)?,
                    "offset" => w.offset = num(v)?,
                    "position" => w.pos = num(v)?,
                    "byteswap" => w.swap = num(v)? != 0,
                    _ => (),
                }
            }
            _ => (),
        }
    }
    if driver == 0
        || files.is_empty()
        || files.len() > 16
        || waves.len() > 16
        || tracks.is_empty()
        || tracks.len() > 256
        || config.len() > 16384
        || !gain.is_finite()
        || clock > 100000000
    {
        return Err(invalid());
    }
    let mut out = driver.to_le_bytes().to_vec();
    fixed(&mut out, kind, 64);
    out.extend((rear as u32).to_le_bytes());
    out.extend((clock as u32).to_le_bytes());
    out.extend(gain.to_le_bytes());
    out.extend(((config.len() / 64) as u32).to_le_bytes());
    out.extend(config);
    let mut data = vec![];
    for file in files {
        let mut b = read(file, get)?;
        if swap_data {
            swap(&mut b)
        }
        if data.len() + b.len() > 8 << 20 {
            return Err(invalid());
        }
        data.extend(b)
    }
    if interleave {
        if data.len() % 2 != 0 {
            return Err(invalid());
        }
        let old = data.clone();
        for (i, pair) in data.chunks_exact_mut(2).enumerate() {
            pair.copy_from_slice(&[old[i], old[i + old.len() / 2]])
        }
    }
    for (addr, n, val) in patches {
        data.get_mut(addr..addr + n)
            .ok_or_else(invalid)?
            .copy_from_slice(&val[..n])
    }
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    let mut samples = vec![];
    for w in waves {
        if w.file.is_empty() {
            continue;
        }
        let rom = read(w.file, get)?;
        let slice = rom.get(w.offset..).ok_or_else(invalid)?;
        let n = if w.len == 0 { slice.len() } else { w.len };
        if n > 0x1000000 || n > slice.len() || w.pos > 0x1000000 - n {
            return Err(invalid());
        }
        samples.resize(samples.len().max(w.pos + n), 0);
        let dst = &mut samples[w.pos..w.pos + n];
        dst.copy_from_slice(&slice[..n]);
        if w.swap {
            swap(dst)
        }
    }
    out.extend((samples.len() as u32).to_le_bytes());
    out.extend(samples);
    out.extend((tracks.len() as u32).to_le_bytes());
    for (id, name) in tracks {
        if id > 4095 {
            return Err(invalid());
        }
        out.extend((id as u32).to_le_bytes());
        out.extend([0; 4]);
        fixed(&mut out, &name, 128);
        out.extend([0; 128])
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_profile_and_track_ids() {
        let list = b"$name=rthunder\n$main\n#0x06 Round Start\n#10 Cave\n$end\n";
        let packet = pack("lst", list, &|n| match n {
            "rthunder.ini" => {
                Some(b"[data]\ndriver=System2x\ntype=System86\nfilename=test.rom\n".to_vec())
            }
            "test.rom" => Some(vec![0; 0xc000]),
            _ => None,
        })
        .unwrap();
        let data = &packet[packet.len() - 532..];
        assert_eq!(&data[0..8], &[2, 0, 0, 0, 6, 0, 0, 0]);
        assert_eq!(&data[268..272], &10u32.to_le_bytes());
        assert!(titles("lst", "$name=../x\n$main\n#1 test").is_err());
    }
    #[test]
    fn reject_shared_catalog_and_non_audio_configs() {
        assert!(titles("xml", "<romlist/><romlist/>").is_err());
        assert!(pack("ini", b"[settings]\nvolume=1", &|_| None).is_err());
    }
}
use crate::inflate::{crc32, inflate};
// Only read selected members. Check sizes, method and CRC before use.
pub(super) fn member(d: &[u8], name: &str, crc: Option<u32>) -> Option<Vec<u8>> {
    let word = |i: usize| Some(u16::from_le_bytes(d.get(i..i + 2)?.try_into().ok()?) as usize);
    let long = |i: usize| Some(u32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?) as usize);
    let start = d.len().saturating_sub(65557);
    let end = start + d[start..].windows(4).rposition(|w| w == b"PK\x05\x06")?;
    let mut p = long(end + 16)?;
    for _ in 0..word(end + 10)?.min(8192) {
        if long(p)? != 0x02014b50 {
            return None;
        }
        let len = word(p + 28)?;
        let file = d.get(p + 46..p + 46 + len)?.rsplit(|b| *b == 47).next()?;
        let sum = long(p + 16)? as u32;
        if file.eq_ignore_ascii_case(name.as_bytes()) || crc == Some(sum) {
            let n = long(p + 24)?;
            let h = long(p + 42)?;
            if n > 16 << 20 || word(p + 8)? & 1 != 0 || long(h)? != 0x04034b50 {
                return None;
            }
            let a = h + 30 + word(h + 26)? + word(h + 28)?;
            let data = d.get(a..a + long(p + 20)?)?;
            let out = match word(p + 10)? {
                0 if data.len() == n => data.to_vec(),
                8 => inflate(data, n).ok()?,
                _ => return None,
            };
            return (out.len() == n && crc32(&out) == sum).then_some(out);
        }
        p += 46 + len + word(p + 30)? + word(p + 32)?;
    }
    None
}
