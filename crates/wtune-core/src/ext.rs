//! Decoders run in separate Linux processes. Only bytes cross the boundary.
#[path = "ext5.rs"]
mod ext5;
use crate::{psf::Psf, Cancion, Fallo, Ficha, HZ};
use std::{
    io::{Read, Write},
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::{Child, Command, Stdio},
    time::Duration,
};

struct Run {
    child: Child,
    stream: UnixStream,
}
impl Drop for Run {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
struct Retro {
    engine: &'static str,
    extension: String,
    tracks: Vec<Ficha>,
    first: u32,
    selected: u32,
}
struct Track {
    retro: Option<Retro>,
    info: Ficha,
    worker: &'static str,
    data: Vec<u8>,
    run: Option<Run>,
    pos: u64,
    fade: u64,
}
fn bad(msg: &str) -> Fallo {
    Fallo::Roto(msg.into())
}
impl Track {
    fn start(&mut self) -> Result<(), Fallo> {
        self.run = None;
        self.pos = 0;
        let mut path = std::env::current_exe().map_err(|_| bad("ruta de WTune"))?;
        path.set_file_name(self.worker);
        let (reader, writer) = UnixStream::pair().map_err(|_| bad("canal de audio"))?;
        reader
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|_| bad("temporizador"))?;
        let mut cmd = Command::new(path);
        if let Some(r) = &self.retro {
            cmd.arg(r.engine).arg(&r.extension);
        }
        let child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::from(OwnedFd::from(writer)))
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| {
                Fallo::SinHacer(format!("motor {} ausente o no ejecutable", self.worker))
            })?;
        let mut run = Run {
            child,
            stream: reader,
        };
        let mut input = run.child.stdin.take().unwrap();
        input
            .write_all(&(self.data.len() as u32).to_le_bytes())
            .and_then(|_| input.write_all(&self.data))
            .map_err(|_| bad("el motor no aceptó los datos"))?;

        let mut bytes = [0; 4];
        run.stream
            .read_exact(&mut bytes)
            .map_err(|_| bad("el motor no pudo cargar la pista o sus chips"))?;
        let n = u32::from_le_bytes(bytes);
        if let Some(r) = &mut self.retro {
            if !(1..=1024).contains(&n) {
                return Err(bad("índice no válido"));
            }
            run.stream
                .read_exact(&mut bytes)
                .map_err(|_| bad("índice incompleto"))?;
            r.first = u32::from_le_bytes(bytes);
            if r.tracks.is_empty() {
                r.selected = r.first;
            }
            if r.selected >= n || r.first >= n {
                return Err(bad("subcanción inválida"));
            }
            r.tracks.clear();
            for _ in 0..n {
                let mut row = [0; 260];
                run.stream
                    .read_exact(&mut row)
                    .map_err(|_| bad("pista incompleta"))?;
                let clean = |b: &[u8]| {
                    String::from_utf8_lossy(b.split(|&v| v == 0).next().unwrap_or_default())
                        .trim()
                        .to_owned()
                };
                let frames = u32::from_le_bytes(row[..4].try_into().unwrap());
                r.tracks.push(Ficha {
                    titulo: if r.engine == "nitro" && row[4] == 0 {
                        self.info.titulo.clone()
                    } else {
                        clean(&row[4..132])
                    },
                    autor: if r.engine == "nitro" {
                        self.info.autor.clone()
                    } else {
                        clean(&row[132..])
                    },
                    muestras: (frames != 0)
                        .then_some(frames as u64)
                        .or(if r.engine == "nitro" {
                            self.info.muestras
                        } else {
                            None
                        }),
                    ..self.info.clone()
                });
            }
            self.info = r.tracks[r.selected as usize].clone();
            run.child.stdin = Some(input);
        } else if n > 0 && n != u32::MAX {
            self.info.muestras = Some(n.into());
        }
        self.run = Some(run);
        Ok(())
    }
    fn open(
        worker: &'static str,
        data: Vec<u8>,
        info: Ficha,
        fade: u64,
    ) -> Result<Box<dyn Cancion>, Fallo> {
        if data.len() > 64 << 20 {
            return Err(bad("más de 64 MiB"));
        }
        let mut t = Track {
            retro: None,
            worker,
            data,
            info,
            fade,
            pos: 0,
            run: None,
        };
        t.start()?;
        Ok(Box::new(t))
    }
}
impl Cancion for Track {
    fn primera(&self) -> u32 {
        self.retro.as_ref().map_or(0, |r| r.first)
    }
    fn subcanciones(&self) -> u32 {
        self.retro.as_ref().map_or(1, |r| r.tracks.len() as u32)
    }
    fn elegir(&mut self, n: u32) {
        if let Some(r) = &mut self.retro {
            if let Some(track) = r.tracks.get(n as usize) {
                r.selected = n;
                self.info = track.clone();
                if self
                    .run
                    .as_ref()
                    .is_none_or(|run| run.child.stdin.is_none())
                {
                    self.reiniciar();
                }
            }
        }
    }
    fn ficha(&self) -> &Ficha {
        &self.info
    }
    fn reiniciar(&mut self) {
        let _ = self.start();
    }
    fn tocar(&mut self, out: &mut [i16]) -> usize {
        let Some(run) = &mut self.run else { return 0 };
        if let Some(mut pipe) = run.child.stdin.take() {
            if pipe
                .write_all(&self.retro.as_ref().unwrap().selected.to_le_bytes())
                .is_err()
            {
                return 0;
            }
        }
        let end = self.info.muestras.unwrap_or(u64::MAX);
        let want = (out.len() / 2).min(end.saturating_sub(self.pos) as usize);
        let mut done = 0;
        let mut bytes = [0; 8192];
        while done < want {
            let n = (want - done).min(bytes.len() / 4) * 4;
            let mut got = 0;
            while got < n {
                match run.stream.read(&mut bytes[got..n]) {
                    Ok(0) | Err(_) => break,
                    Ok(k) => got += k,
                }
            }
            for pair in bytes[..got].chunks_exact(4) {
                let remaining = end - self.pos;
                for ch in 0..2 {
                    let val = i16::from_le_bytes([pair[2 * ch], pair[2 * ch + 1]]);
                    out[done * 2 + ch] = if remaining < self.fade {
                        (val as i64 * remaining as i64 / self.fade as i64) as i16
                    } else {
                        val
                    };
                }
                done += 1;
                self.pos += 1;
            }
            if got < n {
                self.run = None;
                break;
            }
        }
        done
    }
}
pub fn arcade(data: &[u8], info: Ficha) -> Result<Box<dyn Cancion>, Fallo> {
    Track::open("wt-arcade", data.to_vec(), info, 0)
}
pub fn ps2(data: &[u8], get: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Box<dyn Cancion>, Fallo> {
    fn add(
        psf: &Psf,
        get: &dyn Fn(&str) -> Option<Vec<u8>>,
        seen: &mut Vec<String>,
        out: &mut Vec<u8>,
    ) -> Result<(), Fallo> {
        let fs = &psf.reservado;
        if !fs.is_empty() {
            if fs.len() < 4 || out.len() + fs.len() + 4 > 64 << 20 {
                return Err(bad("sistema de archivos PSF2 inválido"));
            }
            out.extend_from_slice(&(fs.len() as u32).to_le_bytes());
            out.extend_from_slice(fs);
        }
        for name in psf.bibliotecas() {
            if name.is_empty() || name.contains(['/', '\\', '\0']) || matches!(name, "." | "..") {
                return Err(bad("ruta de biblioteca PSF2 inválida"));
            }
            if seen.iter().any(|s| s.eq_ignore_ascii_case(name)) {
                continue;
            }
            if seen.len() >= 15 {
                return Err(bad("demasiadas bibliotecas PSF2"));
            }
            seen.push(name.to_owned());
            let d = get(name).ok_or_else(|| bad(&format!("falta la biblioteca PSF2 {name}")))?;
            add(&Psf::leer_version(&d, 2)?, get, seen, out)?;
        }
        Ok(())
    }
    let psf = Psf::leer_version(data, 2)?;
    let mut payload = Vec::new();
    add(&psf, get, &mut Vec::new(), &mut payload)?;
    if payload.is_empty() {
        return Err(bad("PSF2 sin recursos"));
    }
    let tag = |k| psf.etiqueta(k).unwrap_or("").to_string();
    let frames = |k| psf.milisegundos(k).map(|ms| ms * HZ as u64 / 1000);
    let fade = frames("fade").unwrap_or(0);
    let info = Ficha {
        formato: "PSF2 (IOP + SPU2)".into(),
        titulo: tag("title"),
        autor: tag("artist"),
        juego: tag("game"),
        sistema: "PlayStation 2".into(),
        muestras: frames("length").filter(|n| *n > 0).map(|n| n + fade),
        en_bucle: false,
    };
    Track::open("wt-ps2", payload, info, fade)
}

// Keep native playback for ordinary streams and detect extended commands at
// command boundaries only. In particular, skip ROM contents and operands.
pub fn vgm(d: &[u8]) -> Result<Box<dyn Cancion>, Fallo> {
    use crate::vgm::{gd3, Vgm, OTROS_CHIPS};
    let u = |i: usize| u32::from_le_bytes(d[i..i + 4].try_into().unwrap());
    let v = u(8);
    let start = if v >= 0x150 && u(52) != 0 {
        52 + u(52) as usize
    } else {
        64
    };
    if start < 64 || start >= d.len() {
        return Err(bad("inicio VGM inválido"));
    }
    let header = if v >= 0x170 && start >= 192 && u(188) > 0 {
        start.min(188 + u(188) as usize)
    } else {
        start
    };
    let mut names = vec![];
    for &(pos, version, name) in OTROS_CHIPS {
        if pos + 4 <= header && v >= version && u(pos) & 0x3fffffff != 0 {
            names.push(if pos == 0xd0 {
                if u(pos) & 0x80000000 != 0 {
                    "ES5506"
                } else {
                    "ES5505"
                }
            } else {
                name
            });
        }
    }
    let dual = [
        0x10usize, 0x2c, 0x30, 0x38, 0x40, 0x44, 0x48, 0x4c, 0x50, 0x54, 0x58, 0x5c, 0x68, 0x6c,
        0x70, 0x74, 0x80, 0x84, 0x88, 0x8c, 0x90, 0x98, 0x9c, 0xa0, 0xa4, 0xa8, 0xac, 0xb0, 0xb4,
        0xc0, 0xd8, 0xdc, 0xe0,
    ]
    .iter()
    .any(|&p| p + 4 <= header && u(p) & 0x40000000 != 0);
    let mut extended =
        dual || !names.is_empty() || (header >= 0xac && d[0x96] == 2 && u(0xa8) != 0);
    let mut i = start;
    while i < d.len() {
        let op = d[i];
        let n = match op {
            0x66 => break,
            0x64 | 0x68 | 0x90..=0x95 => {
                extended = true;
                break;
            }
            0x67 => {
                if i + 7 > d.len() || d[i + 1] != 0x66 {
                    return Err(bad("bloque VGM truncado"));
                }
                if (0x40..=0x7f).contains(&d[i + 2]) {
                    extended = true;
                }
                7 + (u(i + 3) & 0x7fffffff) as usize
            }
            0x30..=0x3f | 0x4f | 0x50 => 2,
            0x40..=0x5f | 0x61 | 0xa0..=0xbf => 3,
            0xc0..=0xdf => 4,
            0xe0..=0xff => 5,
            _ => 1,
        };
        i += n;
    }
    if !extended {
        return Ok(Box::new(Vgm::abrir(d)?));
    }
    let tags = gd3(d);
    let tag = |i: usize| tags.get(i).cloned().unwrap_or_default();
    let label = if names.is_empty() {
        "PCM/control".into()
    } else {
        names.join(", ")
    };
    let info = Ficha {
        formato: format!(
            "VGM {:x}.{:02x} · libvgm · {label}{}",
            v >> 8,
            v & 255,
            if dual { " · dual" } else { "" }
        ),
        titulo: tag(0),
        juego: tag(2),
        sistema: tag(4),
        autor: tag(6),
        ..Default::default()
    };
    arcade(d, info)
}

fn nitro(
    d: &[u8],
    get: &dyn Fn(&str) -> Option<Vec<u8>>,
    info: &mut Ficha,
) -> Result<Vec<u8>, Fallo> {
    let psf = Psf::leer_version(d, 0x25)?;
    let tag = |name| psf.etiqueta(name).unwrap_or("").to_owned();
    info.titulo = tag("title");
    info.autor = tag("artist");
    info.juego = tag("game");
    info.muestras = psf
        .milisegundos("length")
        .map(|x| x.saturating_mul(44100) / 1000);
    let mut seq = vec![0; 4];
    if !psf.reservado.is_empty() {
        seq.copy_from_slice(
            psf.reservado
                .get(..4)
                .ok_or_else(|| bad("índice NCSF incompleto"))?,
        );
        if seq == [255; 4] {
            return Err(bad("índice NCSF inválido"));
        }
    }
    let mut data = d.to_vec();
    for _ in 0..8 {
        let file = Psf::leer_version(&data, 0x25)?;
        let word = |i: usize| u32::from_le_bytes(data[i..i + 4].try_into().unwrap());
        let start = 16 + file.reservado.len();
        if word(8) > 0 {
            let z = &data[start..start + word(8) as usize];
            if crate::inflate::crc32(z) != word(12) {
                return Err(bad("CRC NCSF incorrecto"));
            }
            let rom = crate::inflate::inflate_zlib(z, (64 << 20) - 4)
                .map_err(|_| bad("SDAT comprimido inválido"))?;
            seq.extend(rom);
            return Ok(seq);
        }
        let libs = file.bibliotecas();
        if libs.len() != 1 {
            return Err(bad("se requiere una biblioteca NCSF"));
        }
        data = get(libs[0]).ok_or_else(|| bad("falta la biblioteca NCSF"))?;
    }
    Err(bad("demasiadas referencias NCSF"))
}

fn mdx(d: &[u8], get: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Vec<u8>, Fallo> {
    let pos = d
        .windows(3)
        .position(|w| w == b"\r\n\x1a")
        .ok_or_else(|| bad("cabecera MDX"))?
        + 3;
    let end = d[pos..]
        .iter()
        .position(|&x| x == 0)
        .ok_or_else(|| bad("nombre PDX incompleto"))?;
    let mut data = (d.len() as u32).to_le_bytes().to_vec();
    data.extend_from_slice(d);
    if end != 0 {
        let mut name = std::str::from_utf8(&d[pos..pos + end])
            .map_err(|_| bad("nombre PDX no UTF-8"))?
            .to_owned();
        if !name.to_ascii_lowercase().ends_with(".pdx") {
            name.push_str(".pdx")
        }
        data.extend(get(&name).ok_or_else(|| bad(&format!("falta {name}")))?);
    }
    Ok(data)
}

fn nsfe_extra(d: &[u8]) -> bool {
    let Some(mut chunks) = d.strip_prefix(b"NSFE") else {
        return false;
    };
    while chunks.len() >= 8 {
        let len = u32::from_le_bytes(chunks[..4].try_into().unwrap()) as usize;
        if len > chunks.len() - 8 {
            return false;
        }
        if &chunks[4..8] == b"INFO" {
            return len >= 8 && chunks[15] & 0x16 != 0;
        }
        chunks = &chunks[8 + len..];
    }
    false
}

pub fn abrir_archivo(
    ext: &str,
    d: &[u8],
    get: &dyn Fn(&str) -> Option<Vec<u8>>,
    pmd_banks: &dyn Fn() -> Option<Vec<u8>>,
) -> Result<Box<dyn Cancion>, Fallo> {
    let ext = ext.to_ascii_lowercase();
    let sap_type = if ext == "sap" && d.starts_with(b"SAP") {
        d[..d.len().min(8192)]
            .split(|&x| x == 10)
            .take_while(|line| !line.starts_with(&[255, 255]))
            .find_map(|line| line.strip_prefix(b"TYPE ").and_then(|b| b.first()).copied())
    } else {
        None
    };
    let (engine, system) = match ext.as_str() {
        "nsf" if d.starts_with(b"NESM\x1a") && d.get(123).is_some_and(|v| v & 0x16 != 0) => {
            ("gme", "NES · expansión")
        }
        "nsfe" if nsfe_extra(d) => ("gme", "NES · expansión"),
        "gbr" => return crate::gbs::Gbs::gbr(d).map(|g| Box::new(g) as Box<dyn Cancion>),
        "ncsf" | "minincsf" | "sdat" => ("nitro", "Nintendo DS"),
        "mdx" => ("mdx", "Sharp X68000"),
        "wsr" => ("wsr", "WonderSwan"),
        "sc68" => ("sc68","Atari ST / Amiga"),
        "zsm" => return crate::zsm::open(d),
        "sseq" => ("nitro", "Nintendo DS"),
        "snsf" | "minisnsf" => return ext5::snsf(d, get),
        "mid" | "midi" | "kar" | "rmi" => return ext5::midi(d, get),
        "liq" => ("xmp", "Liquid Tracker"),
        "m" | "m2" | "m26" | "m86" | "mz" => ("pmd", "PC-98 · PMD"),
        "xgm" | "xgm2" => return crate::dumps::xgm(d),
        "xgz" | "xgz2" => return crate::dumps::xgm(&crate::sin_gzip(d)?),
        "sap" if sap_type == Some(b'R') => return crate::dumps::sap(d),
        "mgs" | "opx" | "mpk" | "mbm" | "bgm" => ("msx", "MSX"),
        "rol" => ("opl", "AdLib"),
        "sid" if d.starts_with(b"RSID") => ("sid", "Commodore 64"),
        "sap" if matches!(sap_type, Some(b'D' | b'S')) => ("asap", "Atari 8 bits"),
        "psm" if d.starts_with(b"PSM ") || d.starts_with(b"PSM\xfe") => ("mpt", "Epic MegaGames"),
        "imf" if d.get(60..64) == Some(b"IM10") => ("mpt", "Imago Orpheus"),
        "cmc" | "cm3" | "cmr" | "cms" | "dmc" | "dlt" | "fc" | "mpt" | "mpd" | "rmt" | "tmc"
        | "tm8" | "tm2" => ("asap", "Atari 8 bits"),
        "mptm" | "667" | "669" | "amf" | "ams" | "c67" | "dbm" | "digi" | "dmf" | "dsm"
        | "dsym" | "dtm" | "far" | "fmt" | "fst" | "j2b" | "m15" | "mdl" | "med" | "mms"
        | "mt2" | "mtm" | "nst" | "okt" | "plm" | "pt36" | "ptm" | "sfx" | "sfx2" | "st26"
        | "stk" | "stm" | "stx" | "symmod" | "gtk" | "gt2" | "ult" | "wow" | "xmf" | "gdm"
        | "mo3" | "oxm" | "umx" | "xpk" | "ppm" | "mmcmp" => ("mpt", "Tracker · OpenMPT"),
        "imf" | "wlf" | "cmf" | "rad" | "hsc" | "raw" | "d00" | "amd" | "a2m" | "hsp" | "laa"
        | "mad" | "mkj" | "sng" | "sat" | "sa2" | "xad" | "xsm" => ("opl", "AdLib · OPL"),
        "sndh" | "snd" => ("sndh", "Atari ST"),
        "rsn" => ("rsn", "Super Nintendo"),
        "sp2" => ("gme", "Super Nintendo"),
        "rsid" => ("sid", "Commodore 64"),

        _ => return crate::abrir_con(d, get),
    };
    if d.len() > 64 << 20 {
        return Err(bad("más de 64 MiB"));
    }
    let mut info = Ficha {
        formato: format!("{} ({})", ext.to_ascii_uppercase(), engine),
        sistema: system.into(),
        ..Default::default()
    };
    let data = match ext.as_str() {
        "sc68" if d.starts_with(&[0x1f, 0x8b]) => crate::sin_gzip(d)?,
        "m" | "m2" | "m26" | "m86" | "mz" => {
            let mut data = (d.len() as u32).to_le_bytes().to_vec();
            data.extend_from_slice(d);
            if let Some(banks) = pmd_banks() {
                data.extend(banks);
            }
            data
        }
        "ncsf" | "minincsf" => nitro(d, get, &mut info)?,
        "sseq" => ext5::sseq(d, get)?,
        "sdat" => [&[255u8; 4][..], d].concat(),
        "mdx" => mdx(d, get)?,
        "mgs" | "opx" | "mpk" | "mbm" | "bgm" | "rol" => {
            let name = match ext.as_str() {
                "mgs" => "mgsdrv.com",
                "opx" => "opx4kss.bin",
                "bgm" => "kinrou5.bin",
                "mbm" => "mbr143.bin",
                "rol" => "standard.bnk",
                _ if d.get(3..6).is_some_and(|s| s <= &b"103"[..]) => "mpk103.bin",
                _ => "mpk.bin",
            };
            let driver = get(name).ok_or_else(|| bad(&format!("falta {name}")))?;
            [&(d.len() as u32).to_le_bytes()[..], d, &driver].concat()
        }
        _ => d.to_vec(),
    };
    if data.len() > 64 << 20 {
        return Err(bad("más de 64 MiB"));
    }
    let mut t = Track {
        retro: Some(Retro {
            engine,
            extension: ext,
            tracks: vec![],
            first: 0,
            selected: 0,
        }),
        info,
        worker: if engine == "sc68" {
            "wt-sc68"
        } else if engine == "pmd" {
            "wt-pmd"
        } else {
            "wt-retro"
        },
        data,
        run: None,
        pos: 0,
        fade: 0,
    };
    t.start()?;
    Ok(Box::new(t))
}
