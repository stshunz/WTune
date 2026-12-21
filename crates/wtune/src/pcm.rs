// SPDX-License-Identifier: GPL-3.0-only
//! WTPC 1. Un proceso independiente por canción abierta.
use std::{
    io::{self, BufWriter, Read, Write},
    os::fd::OwnedFd,
    os::unix::net::UnixStream,
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};
use wtune_core::{Cancion, Fallo, Ficha};
type Result<T> = io::Result<T>;
const MAX: usize = 65536;
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "respuesta WTPC no válida")
}
fn bytes<const N: usize>(r: &mut impl Read) -> Result<[u8; N]> {
    let mut a = [0; N];
    r.read_exact(&mut a)?;
    Ok(a)
}
fn num(r: &mut impl Read) -> Result<u32> {
    Ok(u32::from_le_bytes(bytes(r)?))
}
fn time(r: &mut impl Read) -> Result<Option<u64>> {
    let v = u64::from_le_bytes(bytes(r)?);
    Ok((v != u64::MAX).then_some(v))
}
fn string(r: &mut impl Read) -> Result<String> {
    let n = num(r)? as usize;
    if n > MAX {
        return Err(invalid());
    }
    let mut b = vec![0; n];
    r.read_exact(&mut b)?;
    String::from_utf8(b).map_err(|_| invalid())
}
fn send(w: &mut impl Write, s: &str) -> Result<()> {
    if s.len() > MAX {
        return Err(invalid());
    }
    w.write_all(&(s.len() as u32).to_le_bytes())?;
    w.write_all(s.as_bytes())
}
fn describe(w: &mut impl Write, c: &dyn Cancion) -> Result<()> {
    let f = c.ficha();
    for s in [&f.formato, &f.titulo, &f.juego, &f.autor, &f.sistema] {
        send(w, s)?;
    }
    for n in [f.muestras, c.vuelta_muestras()] {
        w.write_all(&n.unwrap_or(u64::MAX).to_le_bytes())?;
    }
    w.write_all(&[f.en_bucle as u8])
}
pub fn serve(path: &Path) -> Result<()> {
    let mut r = io::stdin().lock();
    let mut w = BufWriter::new(io::stdout().lock());
    let mut c = match crate::lista::open_path(path) {
        Ok(c) => c,
        Err(e) => {
            w.write_all(b"ERR1")?;
            send(&mut w, &e)?;
            return w.flush();
        }
    };
    w.write_all(b"WTP1")?;
    w.write_all(&c.subcanciones().to_le_bytes())?;
    w.write_all(&c.primera().to_le_bytes())?;
    describe(&mut w, &*c)?;
    let mut buf = vec![0i16; MAX * 2];
    loop {
        w.flush()?;
        let mut op = [0];
        if r.read(&mut op)? == 0 {
            return Ok(());
        }
        match op[0] {
            b'S' => {
                let i = num(&mut r)?;
                if i >= c.subcanciones() {
                    return Err(invalid());
                }
                c.elegir(i);
                describe(&mut w, &*c)?
            }
            b'R' => {
                c.reiniciar();
                w.write_all(b"K")?
            }
            b'L' => w.write_all(&[c.al_bucle() as u8])?,
            b'P' => {
                let n = num(&mut r)? as usize;
                if n > MAX {
                    return Err(invalid());
                }
                let got = c.tocar(&mut buf[..2 * n]);
                if got > n {
                    return Err(invalid());
                }
                w.write_all(&(got as u32).to_le_bytes())?;
                for a in &buf[..2 * got] {
                    w.write_all(&a.to_le_bytes())?
                }
            }
            _ => return Err(invalid()),
        }
    }
}
struct Stream {
    child: Child,
    s: UnixStream,
    f: Ficha,
    count: u32,
    first: u32,
    replay: Option<u64>,
    buf: Vec<u8>,
}
impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.s.shutdown(std::net::Shutdown::Both);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Stream {
    fn metadata(&mut self) -> Result<()> {
        let s = &mut self.s;
        self.f = Ficha {
            formato: string(s)?,
            titulo: string(s)?,
            juego: string(s)?,
            autor: string(s)?,
            sistema: string(s)?,
            muestras: time(s)?,
            en_bucle: false,
        };
        self.replay = time(s)?;
        self.f.en_bucle = bytes::<1>(s)? == [1];
        Ok(())
    }
    fn play(&mut self, out: &mut [i16]) -> Result<usize> {
        let mut frames = 0;
        for chunk in out.chunks_mut(MAX * 2) {
            let n = chunk.len() / 2;
            if n == 0 {
                break;
            }
            self.s.write_all(b"P")?;
            self.s.write_all(&(n as u32).to_le_bytes())?;
            let got = num(&mut self.s)? as usize;
            if got > n {
                return Err(invalid());
            }
            self.buf.resize(got * 4, 0);
            self.s.read_exact(&mut self.buf)?;
            for (sample, pair) in chunk.iter_mut().zip(self.buf.chunks_exact(2)) {
                *sample = i16::from_le_bytes([pair[0], pair[1]])
            }
            frames += got;
            if got < n {
                break;
            }
        }
        Ok(frames)
    }
    fn connect(exe: &Path, path: &Path) -> Result<Self> {
        if !exe.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "WTUNE_DECODER requiere una ruta absoluta",
            ));
        }
        let (s, peer) = UnixStream::pair()?;
        let t = Some(Duration::from_secs(30));
        s.set_read_timeout(t)?;
        s.set_write_timeout(t)?;
        let child = Command::new(exe)
            .env_remove("WTUNE_DECODER").env_remove("WTUNE_FALLBACK")
            .arg("--wtune-pcm-v1")
            .arg(std::path::absolute(path)?)
            .stdin(Stdio::from(OwnedFd::from(peer.try_clone()?)))
            .stdout(Stdio::from(OwnedFd::from(peer)))
            .spawn()?;
        let mut c = Self {
            child,
            s,
            f: Default::default(),
            count: 0,
            first: 0,
            replay: None,
            buf: Vec::new(),
        };
        match &bytes::<4>(&mut c.s)? {
            b"ERR1" => return Err(io::Error::other(string(&mut c.s)?)),
            b"WTP1" => (),
            _ => return Err(invalid()),
        }
        c.count = num(&mut c.s)?;
        c.first = num(&mut c.s)?;
        if c.count > 1_000_000 || c.first >= c.count {
            return Err(invalid());
        }
        c.metadata()?;
        Ok(c)
    }
}
pub fn open(exe: &Path, path: &Path) -> std::result::Result<Box<dyn Cancion>, Fallo> {
    Stream::connect(exe, path)
        .map(|s| Box::new(s) as Box<dyn Cancion>)
        .map_err(|e| Fallo::SinHacer(format!("motor externo {} ({e})", exe.display())))
}
impl Cancion for Stream {
    fn ficha(&self) -> &Ficha {
        &self.f
    }
    fn subcanciones(&self) -> u32 {
        self.count
    }
    fn primera(&self) -> u32 {
        self.first
    }
    fn vuelta_muestras(&self) -> Option<u64> {
        self.replay
    }
    fn elegir(&mut self, n: u32) {
        if n < self.count {
            if let Err(e) = self
                .s
                .write_all(b"S")
                .and_then(|_| self.s.write_all(&n.to_le_bytes()))
                .and_then(|_| self.metadata())
            {
                wtune_core::warn!("pcm", "{e}");
                let _ = self.s.shutdown(std::net::Shutdown::Both);
            }
        }
    }
    fn reiniciar(&mut self) {
        if self
            .s
            .write_all(b"R")
            .and_then(|_| bytes::<1>(&mut self.s))
            .ok()
            != Some([b'K'])
        {
            let _ = self.s.shutdown(std::net::Shutdown::Both);
        }
    }
    fn al_bucle(&mut self) -> bool {
        self.s
            .write_all(b"L")
            .and_then(|_| bytes::<1>(&mut self.s))
            .ok()
            == Some([1])
    }
    fn tocar(&mut self, out: &mut [i16]) -> usize {
        self.play(out).unwrap_or_else(|e| {
            wtune_core::warn!("pcm", "{e}");
            0
        })
    }
}
