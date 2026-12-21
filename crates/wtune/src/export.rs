use super::*;
use audio::{Format, Writer};
use std::fs::File;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{channel, Receiver, TryRecvError},
    Arc,
};

// La reserva exclusiva evita sobreescribir pistas o exportaciones anteriores.
struct Pending(Option<PathBuf>);
impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}
fn reserve(path: &Path, unique: bool) -> Result<(Pending, File), String> {
    for n in 1..=99999 {
        let p = if n == 1 {
            path.to_owned()
        } else {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let ext = path.extension().unwrap_or_default().to_string_lossy();
            path.with_file_name(format!("{stem} ({n}).{ext}"))
        };
        match File::create_new(&p) {
            Ok(f) => return Ok((Pending(Some(p)), f)),
            Err(e) if unique && e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", p.display())),
        }
    }
    Err("Demasiadas copias".into())
}
pub fn convert(
    entry: lista::Entrada,
    path: &Path,
    format: Format,
    limit: Option<f64>,
    unique: bool,
    stop: &AtomicBool,
) -> Result<PathBuf, String> {
    render(entry, path, format, limit, unique, stop, |_| {}).map(|v| v.0)
}
fn render(
    entry: lista::Entrada,
    path: &Path,
    format: Format,
    limit: Option<f64>,
    unique: bool,
    stop: &AtomicBool,
    mut report: impl FnMut(Option<u32>),
) -> Result<(PathBuf, u64, Option<u64>), String> {
    let mut r = Reproductor::nuevo(vec![entry], Repetir::No);
    if !r.tocar(0) {
        return Err("No se pudo abrir la pista".into());
    }
    let (mut pending, f) = reserve(path, unique)?;
    let mut writer = Writer::new(f, format, &r.lista[0])?;
    let mut block = [0i16; 8192];
    let max = limit.map_or(u64::MAX, |v| (v * HZ as f64) as u64);
    let expected = r
        .dura(0)
        .map(|v| ((v * HZ as f64).round() as u64).min(max))
        .filter(|n| *n > 0);
    let mut count = 0;
    let mut last = None;
    report(expected.map(|_| 0));
    while count < max && r.hay_cancion() {
        if stop.load(Ordering::Relaxed) {
            return Err("Cancelado".into());
        }
        let size = (max - count).min(4096) as usize;
        let n = r.rellenar(&mut block[..size * 2]);
        if n == 0 {
            break;
        }
        writer.write(&block[..n * 2])?;
        count += n as u64;
        let progress = expected.map(|n| ((count * 100 / n).min(99)) as u32);
        if progress != last {
            report(progress);
            last = progress;
        }
    }
    if count == 0 {
        return Err("La pista está vacía".into());
    }
    writer.finish()?;
    let output = pending.0.take().unwrap();
    Ok((output, count, expected))
}

// Compare identity and change time again after the user confirms.
#[derive(Debug, PartialEq)]
struct Stamp(u64, u64, u64, i64, i64);
fn stamp(path: &Path) -> Option<Stamp> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::symlink_metadata(path).ok()?;
    (m.is_file() && m.len() > 0)
        .then(|| Stamp(m.dev(), m.ino(), m.len(), m.ctime(), m.ctime_nsec()))
}
pub fn independent(e: &lista::Entrada) -> bool {
    let ext = e
        .ruta
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    e.sub.is_none()
        && (audio::supported(&e.ruta)
            || matches!(
                ext.as_str(),
                "vgm" | "vgz" | "psg" | "mod" | "xm" | "it" | "s3m" | "spc" | "gym" | "s98"
            ))
        && stamp(&e.ruta).is_some()
}
pub struct Removal {
    pub src: PathBuf,
    pub dst: PathBuf,
    before: Stamp,
    saved: Stamp,
}
impl Removal {
    fn verified(
        src: PathBuf,
        before: Stamp,
        dst: PathBuf,
        count: u64,
        expected: Option<u64>,
    ) -> Option<Self> {
        let saved = stamp(&dst)?;
        if stamp(&src).as_ref() != Some(&before)
            || (before.0, before.1) == (saved.0, saved.1)
            || expected?.abs_diff(count) > HZ as u64 / 1000
        {
            return None;
        }
        let mut audio = audio::open(&dst).ok()?;
        let frames = audio.ficha().muestras?;
        if frames.abs_diff(count) > HZ as u64 / 1000 || frames == 0 {
            return None;
        }
        let mut block = [0i16; 8192];
        let mut read = 0u64;
        while read < frames {
            let n = audio.tocar(&mut block);
            if n == 0 {
                break;
            }
            read += n as u64;
        }
        if read < frames {
            return None;
        }
        Some(Self {
            src,
            dst,
            before,
            saved,
        })
    }
    pub fn remove(&self) -> bool {
        stamp(&self.dst).as_ref() == Some(&self.saved)
            && stamp(&self.src).as_ref() == Some(&self.before)
            && std::fs::remove_file(&self.src).is_ok()
    }
}
enum Event {
    Text(String),
    Progress(Option<u32>),
    Confirm(Removal),
}
#[derive(Default)]
pub struct Job {
    worker: Option<std::thread::JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    rx: Option<Receiver<Event>>,
    pub confirm: Option<Removal>,
    pub progress: Option<u32>,
    pub message: String,
    until: Option<Instant>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}
// Keep the chosen subsong stable even if the player advances while the menu is open.
pub struct Seleccion {
    pub pista: lista::Entrada,
    pub archivo: Option<Vec<lista::Entrada>>,
}
impl Seleccion {
    fn tracks<'a>(&'a self, r: &'a Reproductor) -> &'a [lista::Entrada] {
        self.archivo.as_deref().unwrap_or(&r.lista)
    }
    pub fn total(&self, r: &Reproductor) -> usize {
        self.tracks(r).iter().filter(|e| e.fallo.is_none()).count()
    }
    pub fn jobs(self, r: &Reproductor, all: bool) -> Vec<lista::Entrada> {
        if all {
            self.tracks(r)
                .iter()
                .filter(|e| e.fallo.is_none())
                .cloned()
                .collect()
        } else {
            vec![self.pista]
        }
    }
}
impl Job {
    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }
    pub fn start(
        &mut self,
        jobs: Vec<lista::Entrada>,
        folder: &Path,
        ask: bool,
        format: Format,
        all: bool,
        es: bool,
    ) {
        if self.busy() {
            return;
        }
        self.until = Some(Instant::now() + Duration::from_secs(6));
        if jobs.is_empty() {
            self.message = if es {
                "Carga una pista primero"
            } else {
                "Load a track first"
            }
            .into();
            return;
        }
        self.progress = None;
        self.confirm = None;
        let dir = folder.to_owned();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.message = format!("{} · {e}", dir.display());
            return;
        }
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.message = if es {
            "Convirtiendo…"
        } else {
            "Converting…"
        }
        .into();
        self.until = None;
        let stop = self.stop.clone();
        self.worker = Some(std::thread::spawn(move || {
            volumen::sin_prisa("export");
            let total = jobs.len();
            let mut ok = 0;
            for (i, e) in jobs.into_iter().enumerate() {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let title: String = e
                    .nombre
                    .chars()
                    .take(55)
                    .map(|c| {
                        if c.is_control() || "/\\:*?\"<>|".contains(c) {
                            '_'
                        } else {
                            c
                        }
                    })
                    .collect();
                let ext = format.ext();
                let prefix = if all {
                    format!("{:02} - ", i + 1)
                } else {
                    String::new()
                };
                let path = dir.join(format!(
                    "{prefix}{}.{ext}",
                    if title.trim_matches([' ', '.']).is_empty() {
                        "WTune"
                    } else {
                        title.trim()
                    }
                ));
                let _ = tx.send(Event::Text(format!(
                    "{} {} / {}   ·   {}",
                    if es { "Convirtiendo" } else { "Converting" },
                    i + 1,
                    total,
                    ext.to_uppercase()
                )));
                let candidate = if ask && !all && total == 1 && independent(&e) {
                    stamp(&e.ruta).map(|s| (e.ruta.clone(), s))
                } else {
                    None
                };
                match render(e, &path, format, None, true, &stop, |p| {
                    let _ = tx.send(Event::Progress(
                        p.map(|n| ((i * 100 + n as usize) / total) as u32),
                    ));
                }) {
                    Ok((p, count, expected)) => {
                        if let Some((src, before)) = candidate {
                            if let Some(check) =
                                Removal::verified(src, before, p.clone(), count, expected)
                            {
                                let _ = tx.send(Event::Confirm(check));
                            }
                        }
                        ok += 1;
                        info!("export", "{}", p.display());
                    }
                    Err(e) => warn!("export", "{e}"),
                }
            }
            let result = match (es, ok == total) {
                (true, true) => "Guardadas",
                (false, true) => "Saved",
                (true, false) => "Guardadas (ver registro)",
                _ => "Saved (see log)",
            };
            let _ = tx.send(Event::Progress((ok == total).then_some(100)));
            let _ = tx.send(Event::Text(format!(
                "{result}   {ok}/{total}   ·   {}",
                dir.file_name().unwrap_or_default().to_string_lossy()
            )));
        }));
    }
    pub fn poll(&mut self, now: Instant) -> bool {
        if self.until.is_some_and(|t| t <= now) {
            self.message.clear();
            self.until = None;
            return true;
        }
        let mut changed = false;
        while let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(m) => {
                    match m {
                        Event::Text(s) => self.message = s,
                        Event::Progress(n) => self.progress = n,
                        Event::Confirm(c) => self.confirm = Some(c),
                    }
                    changed = true
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.rx = None;
                    self.until = Some(now + Duration::from_secs(6));
                    changed = true;
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(name: &str) -> (PathBuf, lista::Entrada) {
        let dir = std::env::temp_dir().join(format!("wtune-101-{name}-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let p = dir.join("música.psg");
        let mut d = b"PSG\x1a".to_vec();
        d.resize(16, 0);
        d.extend([0, 200, 7, 0xfe, 8, 15]);
        d.extend([0xff; 100]);
        std::fs::write(&p, d).unwrap();
        (dir, lista::hacer(&[p]).remove(0))
    }
    #[test]
    fn progress_and_protected_original() {
        let (dir, e) = sample("progress");
        let src = e.ruta.clone();
        let dst = dir.join("converted.flac");
        let mut marks = vec![];
        let (saved, n, expected) = render(
            e.clone(),
            &dst,
            Format::Flac,
            None,
            true,
            &AtomicBool::new(false),
            |v| marks.push(v.unwrap()),
        )
        .unwrap();
        assert!(marks.len() > 4 && marks.windows(2).all(|p| p[0] <= p[1]));
        let check =
            Removal::verified(src.clone(), stamp(&src).unwrap(), saved, n, expected).unwrap();
        assert!(src.exists());
        std::fs::write(&dst, b"damaged").unwrap();
        assert!(!check.remove() && src.exists());
        let (saved, n, expected) = render(
            e,
            &dst,
            Format::Flac,
            None,
            true,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        assert_ne!(saved, dst);
        let check = Removal::verified(
            src.clone(),
            stamp(&src).unwrap(),
            saved.clone(),
            n,
            expected,
        )
        .unwrap();
        assert!(check.remove() && !src.exists() && saved.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn batch_and_cancel_preserve_original() {
        let (dir, mut e) = sample("batch");
        let path = dir.join("cancel.mp3");
        assert!(convert(
            e.clone(),
            &path,
            Format::Mp3,
            None,
            true,
            &AtomicBool::new(true)
        )
        .is_err());
        assert!(!path.exists() && e.ruta.exists());
        let mut job = Job::default();
        job.start(
            vec![e.clone(), e.clone()],
            &dir.join("Mi salida"),
            true,
            Format::Ogg,
            true,
            true,
        );
        job.worker.take().unwrap().join().unwrap();
        job.poll(Instant::now());
        assert_eq!(job.progress, Some(100));
        assert!(job.confirm.is_none() && e.ruta.exists());
        e.sub = Some((0, 2));
        assert!(!independent(&e));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
