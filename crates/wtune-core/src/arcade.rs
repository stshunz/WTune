#[path="dac_stream.rs"] mod dac_stream;
use crate::{Cancion, Fallo, Ficha};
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
struct Track {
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
        let child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::from(OwnedFd::from(writer)))
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| {
                Fallo::SinHacer(format!(
                    "variante VGM sin soporte integrado (motor opcional {} ausente)",
                    self.worker
                ))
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
        if n > 0 && n != u32::MAX {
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
    fn ficha(&self) -> &Ficha {
        &self.info
    }
    fn reiniciar(&mut self) {
        let _ = self.start();
    }
    fn tocar(&mut self, out: &mut [i16]) -> usize {
        let Some(run) = &mut self.run else { return 0 };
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
    let mut legacy = None;
    let mut extra_dual = false;
    for &(pos, version, name) in OTROS_CHIPS {
        if pos + 4 <= header && v >= version && u(pos) & 0x3fffffff != 0 {
            extra_dual |= u(pos) & 0x40000000 != 0;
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
    // No leer órdenes ni datos de la cabecera extra como relojes.
    let clock = |p: usize| {
        let since = match p {
            0x0c | 0x10 => 0x100,
            0x2c | 0x30 => 0x110,
            0x38..=0x74 => 0x151,
            0x80..=0xb4 => 0x161,
            0xb8..=0xe0 => 0x171,
            _ => 0x172,
        };
        if v >= since && p + 4 <= header {
            u(p)
        } else {
            0
        }
    };
    let has = |p| clock(p) & 0x3fff_ffff != 0;
    let flag = |p: usize| if p < header { d[p] } else { 0 };
    let dual = [
        0x10usize, 0x2c, 0x38, 0x40, 0x44, 0x48, 0x4c, 0x50, 0x54, 0x58, 0x5c, 0x68, 0x6c,
        0x70, 0x74, 0x80, 0x88, 0x8c, 0x90, 0x98, 0x9c, 0xa0, 0xa4, 0xa8, 0xac, 0xb0, 0xb4,
        0xc0, 0xd8, 0xdc, 0xe0,
    ]
    .iter()
    .any(|&p| has(p) && clock(p) & 0x40000000 != 0);
    // Las variantes y opciones que no implementa el motor nativo se
    // reproducen con el motor opcional, instalado localmente.
    let variants = [
        (0x0c, "SN76489", v >= 0x151 && flag(0x2b) & 0x1e != 0),
        (0x10, "YM2413/VRC7", clock(0x10) >> 31 != 0),
        (0x2c, "YM2612", clock(0x2c) >> 31 != 0),
        (0x44, "YM2203", flag(0x7a) & !0xf != 0),
        (0x48, "YM2608", flag(0x7b) & !0xf != 0),
        (0x4c, "YM2610B", clock(0x4c) >> 31 != 0),
        (
            0x74,
            "AY-3-8910",
            !matches!(flag(0x78),0..=2|0x10..=0x13) || flag(0x79) & !0x9f != 0,
        ),
        (0x80, "Game Boy", clock(0x80) >> 31 != 0),
        (0x84, "NES/FDS", clock(0x84) >> 31 != 0),
        (0x8c, "uPD7759", clock(0x8c) >> 31 != 0),
        (0x9c, "SCC+", clock(0x9c) >> 31 != 0),
        (0xa0, "K054539", flag(0x95) != 0),
        (0xa4, "HuC6280", clock(0xa4) >> 31 != 0),
    ];
    let base_names = names.len();
    for (p, name, special) in variants {
        if has(p) && special {
            names.push(name);
        }
    }
    let mut extended =
        dual || extra_dual || names.len() > base_names || mix(d, header, start).is_err();

    let mut i = start;
    while i < d.len() {
        let op = d[i];
        let n = match op {
            0x66 => break,
            0x64 => 4,
            0x52..=0x54 if v < 0x110 && has(0x10) => {
                legacy = Some(if op == 0x54 { 0x30 } else { 0x2c });
                3
            }
            0xd0 if d.get(i + 1).is_some_and(|p| *p > 2) => {
                extended = true;
                break;
            }
            0x68 | 0x90..=0x95 => {
                if op==0x90 && !extended && has(0x2c) {
                    if let Some(data)=dac_stream::expand(d,start){return Ok(Box::new(Vgm::open(&data,true)?))}
                }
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
        if i + n > d.len() {
            return Err(bad("orden o bloque VGM truncado"));
        }
        i += n;
    }
    if header < start && extended {
        extended = true;
        for (p, name) in [(0x44, "YM2203"), (0x48, "YM2608"), (0x74, "AY-3-8910")] {
            if has(p) && !names.contains(&name) {
                names.push(name);
            }
        }
        if names.is_empty() {
            names.push("mezcla VGM");
        }
    }
    if !extended {
        let mut old;
        let source = if let Some(offset) = legacy {
            old = d.to_vec();
            old[8..12].copy_from_slice(&0x110u32.to_le_bytes());
            old[16..20].fill(0);
            old[44..52].fill(0);
            old[offset..offset + 4].copy_from_slice(&d[16..20]);
            &old[..]
        } else {
            d
        };
        return Ok(Box::new(Vgm::open(source, true)?));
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

// El auxiliar recibe una única copia del VGM. Los mensajes siguientes indican
// desplazamientos validados por el secuenciador, o una cantidad de fotogramas.
pub struct Rack {
    run: Run,
    tx: std::io::BufWriter<UnixStream>,
    buf: [u8; 8192],
    cursor: usize,
    end: usize,
    failed: bool,
}
impl Rack {
    pub fn open(data: &[u8]) -> Result<Self, Fallo> {
        if data.len() > 64 << 20 {
            return Err(bad("VGM demasiado grande"));
        }
        let path = std::env::current_exe()
            .map_err(|_| bad("ruta"))?
            .with_file_name("wt-chips");
        let (rx, peer) = UnixStream::pair().map_err(|_| bad("canal de chips"))?;
        let timeout = Some(Duration::from_secs(8));
        rx.set_read_timeout(timeout)
            .and_then(|_| rx.set_write_timeout(timeout))
            .map_err(|_| bad("temporizador"))?;
        let mut tx = rx.try_clone().map_err(|_| bad("canal de control"))?;
        let child = Command::new(path)
            .stdin(Stdio::from(OwnedFd::from(
                peer.try_clone().map_err(|_| bad("entrada"))?,
            )))
            .stdout(Stdio::from(OwnedFd::from(peer)))
            .spawn()
            .map_err(|_| {
                Fallo::SinHacer("falta wt-chips junto a wtune, ejecuta bash compilar.sh".into())
            })?;
        let mut run = Run { child, stream: rx };
        let mut ack = [0; 4];
        tx.write_all(&(data.len() as u32).to_le_bytes())
            .and_then(|_| tx.write_all(data))
            .and_then(|_| run.stream.read_exact(&mut ack))
            .map_err(|_| bad("no se pudo inicializar wt-chips"))?;
        if ack == *b"QDSP" {
            let dsp = rom_local("dl-1425.bin").filter(|d| crate::inflate::crc32(d) == 0xd6cf5ef5);
            tx.write_all(&[dsp.is_some() as u8])
                .and_then(|_| tx.write_all(dsp.as_deref().unwrap_or_default()))
                .and_then(|_| run.stream.read_exact(&mut ack))
                .map_err(|_| bad("no se pudo iniciar QSound"))?;
        }
        if ack != *b"WTCH" {
            return Err(bad("versión incorrecta de wt-chips"));
        }
        Ok(Self {
            run,
            tx: std::io::BufWriter::new(tx),
            buf: [0; 8192],
            cursor: 0,
            end: 0,
            failed: false,
        })
    }
    pub fn command(&mut self, offset: usize) {
        if self.tx.write_all(&(offset as u32).to_le_bytes()).is_err() {
            self.failed = true;
        }
    }
    pub fn sample(&mut self, wait: u64) -> Option<(f64, f64)> {
        if self.failed {
            return None;
        }
        if self.cursor == self.end {
            let n = wait.min(2048) as u32;
            self.cursor = 0;
            self.end = n as usize * 4;
            if self
                .tx
                .write_all(&(0x80000000 | n).to_le_bytes())
                .and_then(|_| self.tx.flush())
                .and_then(|_| self.run.stream.read_exact(&mut self.buf[..self.end]))
                .is_err()
            {
                self.failed = true;
                crate::warn!("vgm", "wt-chips dejó de responder");
                return None;
            }
        }
        let i = self.cursor;
        self.cursor += 4;
        let val = |p: usize| i16::from_le_bytes([self.buf[p], self.buf[p + 1]]) as f64 / 32768.;
        Some((val(i), val(i + 2)))
    }
}

// Volúmenes de AY y de los bloques FM y SSG de los tres OPN.
// Los desplazamientos de la cabecera extra son relativos a cada campo.
pub(crate) fn mix(d: &[u8], header: usize, start: usize) -> Result<[f64; 7], Fallo> {
    let mut gains = [1.; 7];
    if header >= start {
        return Ok(gains);
    }
    let extra = &d[header..start];
    let num = |p: usize| {
        extra
            .get(p..p + 4)
            .map(|s| u32::from_le_bytes(s.try_into().unwrap()) as usize)
            .ok_or_else(|| bad("cabecera extra truncada"))
    };
    let size = num(0)?;
    if size == 0 {
        return Ok(gains);
    }
    if size < 4 || size > extra.len() {
        return Err(bad("tamaño de cabecera extra"));
    }
    if size >= 8 && num(4)? != 0 {
        return Err(Fallo::SinHacer("reloj adicional".into()));
    }
    if size < 12 || num(8)? == 0 {
        return Ok(gains);
    }
    let pos = 8 + num(8)?;
    let count = *extra.get(pos).ok_or_else(|| bad("tabla de volumen"))? as usize;
    let table = extra
        .get(pos + 1..pos + 1 + 4 * count)
        .ok_or_else(|| bad("volúmenes incompletos"))?;
    for row in table.chunks_exact(4) {
        let i = match row[0] {
            0x12 => 0,
            6 => 1,
            0x86 => 2,
            7 => 3,
            0x87 => 4,
            8 => 5,
            0x88 => 6,
            _ => return Err(Fallo::SinHacer("mezcla adicional".into())),
        };
        if row[1] & 1 != 0 {
            return Err(Fallo::SinHacer("segundo chip".into()));
        }
        let value = u16::from_le_bytes([row[2], row[3]]);
        let unit = if value & 0x8000 != 0 || i < 2 {
            256.
        } else {
            128.
        };
        gains[i] = (value & 0x7fff) as f64 / unit;
    }
    Ok(gains)
}

// Solo se consultan nombres fijos en la carpeta local del reproductor.
pub(crate) fn rom_local(name: &str) -> Option<Vec<u8>> {
    let dir = std::env::var_os("WTUNE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_exe().ok()?.parent().map(|p| p.to_owned()))?;
    let path = dir.join("roms").join(name);
    let meta = path.metadata().ok()?;
    if !meta.is_file() || meta.len() != 8192 {
        return None;
    }
    let mut data = vec![0; 8192];
    std::fs::File::open(path).ok()?.read_exact(&mut data).ok()?;
    if data.iter().all(|b| *b == data[0]) {
        return None;
    }
    Some(data)
}
