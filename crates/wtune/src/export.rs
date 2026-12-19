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
    let mut r = Reproductor::nuevo(vec![entry], Repetir::No);
    if !r.tocar(0) {
        return Err("No se pudo abrir la pista".into());
    }
    let (mut pending, f) = reserve(path, unique)?;
    let mut writer = Writer::new(f, format, &r.lista[0])?;
    let mut block = [0i16; 8192];
    let max = limit.map_or(u64::MAX, |v| (v * HZ as f64) as u64);
    let mut count = 0;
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
    }
    if count == 0 {
        return Err("La pista está vacía".into());
    }
    writer.finish()?;
    let output = pending.0.take().unwrap();
    Ok(output)
}
#[derive(Default)]
pub struct Job {
    worker: Option<std::thread::JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    rx: Option<Receiver<String>>,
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
        root: &Path,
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
        let dir = root.join("output");
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.message = format!("output · {e}");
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
                let _ = tx.send(format!(
                    "{} {} / {}   ·   {}",
                    if es { "Convirtiendo" } else { "Converting" },
                    i + 1,
                    total,
                    ext.to_uppercase()
                ));
                match convert(e, &path, format, None, true, &stop) {
                    Ok(p) => {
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
            let _ = tx.send(format!("{result}   {ok}/{total}   ·   output/"));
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
                    self.message = m;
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
