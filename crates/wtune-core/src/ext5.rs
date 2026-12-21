use super::{bad, Track};
use crate::{psf::Psf, Cancion, Fallo, Ficha, HZ};
type Get<'a> = &'a dyn Fn(&str) -> Option<Vec<u8>>;

fn u32at(b: &[u8], i: usize) -> Result<usize, Fallo> {
    Ok(u32::from_le_bytes(
        b.get(i..i + 4)
            .ok_or_else(|| bad("cabecera truncada"))?
            .try_into()
            .unwrap(),
    ) as usize)
}
pub(super) fn midi(d: &[u8], get: Get) -> Result<Box<dyn Cancion>, Fallo> {
    let midi = if d.starts_with(b"RIFF") && d.get(8..12) == Some(b"RMID") {
        let mut i = 12;
        loop {
            let size = u32at(d, i + 4)?;
            let chunk = d
                .get(i + 8..i + 8 + size)
                .ok_or_else(|| bad("RIFF MIDI truncado"))?;
            if &d[i..i + 4] == b"data" {
                break chunk;
            }
            i += 8 + size + (size & 1);
        }
    } else {
        d
    };
    if !midi.starts_with(b"MThd") || midi.len() < 14 || midi.len() > 16 << 20 {
        return Err(bad("MIDI inválido"));
    }
    if midi[8] != 0 || midi[9] > 1 || midi[12] & 128 != 0 {
        return Err(Fallo::SinHacer("MIDI tipo 2 o SMPTE".into()));
    }
    let mut packet = (midi.len() as u32).to_le_bytes().to_vec();
    packet.extend_from_slice(midi);
    let bank = get("wtune.sf2");
    let label = if bank.is_some() {
        "MIDI · SF2"
    } else {
        "MIDI · WTune Chip"
    };
    if let Some(bank) = bank {
        packet.extend(bank)
    }
    Track::open(
        "wt-midi",
        packet,
        Ficha {
            formato: label.into(),
            sistema: "General MIDI".into(),
            ..Default::default()
        },
        0,
    )
}

#[derive(Default)]
struct Snes {
    rom: Vec<u8>,
    ram: Vec<u8>,
    base: Option<usize>,
    count: usize,
    remaining: usize,
}
impl Snes {
    fn patch(&mut self, d: &[u8], get: Get) -> Result<(), Fallo> {
        self.count += 1;
        if self.count > 16 {
            return Err(bad("demasiadas referencias SNSF"));
        }
        let p = Psf::leer_version(d, 0x23)?;
        let load = |this: &mut Self, name: &str| {
            if name.is_empty() || name.contains(['/', '\\', '\0']) || matches!(name, "." | "..") {
                return Err(bad("nombre de biblioteca SNSF inválido"));
            }
            let b = get(name).ok_or_else(|| bad(&format!("falta {name}")))?;
            this.patch(&b, get)
        };
        if let Some(name) = p.etiqueta("_lib") {
            load(self, name)?
        }
        let start = 16 + p.reservado.len();
        let compressed = &d[start..start + u32at(d, 8)?];
        if !compressed.is_empty() {
            if crate::inflate::crc32(compressed) != u32at(d, 12)? as u32 {
                return Err(bad("CRC SNSF incorrecto"));
            }
            let patch = crate::inflate::inflate_zlib(compressed, self.remaining.min((8 << 20) + 8))
                .map_err(|_| bad("ROM SNSF inválida"))?;
            self.remaining = self
                .remaining
                .checked_sub(patch.len())
                .ok_or_else(|| bad("demasiados datos SNSF"))?;
            let off = u32at(&patch, 0)? & 0x1ffffff;
            let size = u32at(&patch, 4)?;
            let addr = if let Some(base) = self.base {
                base + off
            } else {
                if off > 0xff00 {
                    return Err(bad("base SNSF fuera de rango"));
                }
                self.base = Some(off);
                off
            };
            if size + addr > 8 << 20 || size + 8 != patch.len() {
                return Err(bad("longitud de ROM SNSF inválida"));
            }
            self.rom.resize(self.rom.len().max(addr + size), 0);
            self.rom[addr..addr + size].copy_from_slice(&patch[8..]);
        }
        let mut b = p.reservado.as_slice();
        while !b.is_empty() {
            let kind = u32at(b, 0)?;
            if kind == 0xffffffff {
                break;
            }
            let len = u32at(b, 4)?;
            let block = b
                .get(8..8 + len)
                .ok_or_else(|| bad("bloque SNSF incompleto"))?;
            if kind == 0 {
                let addr = u32at(block, 0)?;
                let end = addr + len - 4;
                if end > 131072 {
                    return Err(bad("SRAM fuera de rango"));
                }
                self.ram.resize(self.ram.len().max(end), 255);
                self.ram[addr..end].copy_from_slice(&block[4..]);
            }
            b = &b[8 + len..];
        }
        for i in 2..=9 {
            if let Some(name) = p.etiqueta(&format!("_lib{i}")) {
                load(self, name)?
            }
        }
        Ok(())
    }
}
pub(super) fn snsf(d: &[u8], get: Get) -> Result<Box<dyn Cancion>, Fallo> {
    let mut s = Snes {
        remaining: 32 << 20,
        ..Default::default()
    };
    s.patch(d, get)?;
    if s.rom.len() < 32768 {
        return Err(bad("ROM SNSF incompleta"));
    }
    let mut packet = (s.rom.len() as u32).to_le_bytes().to_vec();
    packet.extend(s.rom);
    packet.extend(s.ram);
    let p = Psf::leer_version(d, 0x23)?;
    let tag = |name| p.etiqueta(name).unwrap_or("").to_owned();
    let time = |name| p.milisegundos(name).map(|ms| ms * HZ as u64 / 1000);
    let fade = time("fade").unwrap_or(0);
    Track::open(
        "wt-snsf",
        packet,
        Ficha {
            titulo: tag("title"),
            autor: tag("artist"),
            juego: tag("game"),
            sistema: "Super Nintendo".into(),
            formato: "SNSF".into(),
            muestras: time("length").filter(|&x| x > 0).map(|n| n + fade),
            en_bucle: false,
        },
        fade,
    )
}

// Build a single-sequence Nitro archive using the existing SDAT worker.
pub(super) fn sseq(seq: &[u8], get: Get) -> Result<Vec<u8>, Fallo> {
    fn put(b: &mut [u8], at: usize, value: usize) {
        b[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes())
    }
    fn check(d: &[u8], signature: &[u8]) -> Result<(), Fallo> {
        if !d.starts_with(signature) || d.len() < 24 || u32at(d, 8)? != d.len() {
            return Err(bad("recurso Nitro inválido"));
        }
        Ok(())
    }
    check(seq, b"SSEQ")?;
    let bank = get(".sbnk").ok_or_else(|| bad("falta el banco .sbnk de la secuencia"))?;
    check(&bank, b"SBNK")?;
    let mut files = vec![seq.to_vec(), bank];
    let mut info = vec![0; 116];
    info[..4].copy_from_slice(b"INFO");
    for (i, n) in [
        (4, 116),
        (8, 40),
        (16, 48),
        (20, 80),
        (40, 1),
        (44, 56),
        (48, 1),
        (52, 68),
        (68, 1),
        (80, 4),
    ] {
        put(&mut info, i, n)
    }
    for i in 0..4 {
        let id = if let Some(w) =
            get(&format!(".{i}.swar")).or_else(|| if i == 0 { get(".swar") } else { None })
        {
            check(&w, b"SWAR")?;
            put(&mut info, 84 + 4 * i, 100 + 4 * i);
            put(&mut info, 100 + 4 * i, files.len());
            files.push(w);
            i as u16
        } else {
            u16::MAX
        };
        info[72 + i * 2..74 + i * 2].copy_from_slice(&id.to_le_bytes());
    }
    let fat = 64 + info.len();
    let start = fat + 12 + files.len() * 16;
    let size = start + 12 + files.iter().map(Vec::len).sum::<usize>();
    if size + 4 > 64 << 20 {
        return Err(bad("bancos Nitro demasiado grandes"));
    }
    let mut b = vec![0; start + 12];
    b[..8].copy_from_slice(b"SDAT\xff\xfe\x00\x01");
    for (at, value) in [
        (8, size),
        (12, 64 + 3 * 65536),
        (24, 64),
        (28, info.len()),
        (32, fat),
        (36, start - fat),
        (40, start),
        (44, size - start),
        (fat + 4, start - fat),
        (fat + 8, files.len()),
        (start + 4, size - start),
        (start + 8, files.len()),
    ] {
        put(&mut b, at, value)
    }
    b[64..fat].copy_from_slice(&info);
    b[fat..fat + 4].copy_from_slice(b"FAT ");
    b[start..start + 4].copy_from_slice(b"FILE");
    for (i, file) in files.into_iter().enumerate() {
        let pos = b.len();
        put(&mut b, fat + 12 + i * 16, pos);
        put(&mut b, fat + 16 + i * 16, file.len());
        b.extend(file)
    }
    Ok([&[0; 4][..], &b].concat())
}
