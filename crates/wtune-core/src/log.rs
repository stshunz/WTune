//! Registro (log) detallado. Escribe simultaneamente a stderr y a fichero.
//!
//! Filosofia: el registro es la herramienta de diagnostico principal, asi que
//! guarda TODO lo que pueda hacer falta despues (comandos de environment que
//! pide el core, tamanos, pitch, formatos, tiempos por fotograma, simbolos que
//! faltan...). Lo que no se ve en pantalla tiene que estar aqui.

use std::fmt;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use crate::info;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[repr(u8)]
pub enum Level {
    Trace = 0,
    Debug = 1,
    Info = 2,
    Warn = 3,
    Error = 4,
}

impl Level {
    pub fn tag(self) -> &'static str {
        match self {
            Level::Trace => "TRACE",
            Level::Debug => "DEBUG",
            Level::Info => "INFO ",
            Level::Warn => "WARN ",
            Level::Error => "ERROR",
        }
    }
    pub fn from_str_lossy(s: &str) -> Level {
        match s.to_ascii_lowercase().as_str() {
            "trace" => Level::Trace,
            "debug" => Level::Debug,
            "warn" | "warning" => Level::Warn,
            "error" => Level::Error,
            _ => Level::Info,
        }
    }
}

struct Sink {
    file: Option<BufWriter<File>>,
    path: Option<PathBuf>,
    start: Instant,
}

static SINK: OnceLock<Mutex<Sink>> = OnceLock::new();
static MIN_LEVEL: AtomicU8 = AtomicU8::new(Level::Info as u8);

fn sink() -> &'static Mutex<Sink> {
    SINK.get_or_init(|| {
        Mutex::new(Sink {
            file: None,
            path: None,
            start: Instant::now(),
        })
    })
}

/// Arranca el registro. `dir` es la carpeta de logs (se crea si falta).
/// Devuelve la ruta del fichero, o None si no se pudo abrir (nunca es fatal).
pub fn init(dir: &Path, level: Level) -> Option<PathBuf> {
    MIN_LEVEL.store(level as u8, Ordering::Relaxed);
    let _ = fs::create_dir_all(dir);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // El nombre lleva la fecha de verdad, no los segundos desde 1970: con
    // una carpeta llena de registros hay que poder ver de un vistazo cual es
    // el de anoche. Y el numero de proceso detras, para que dos arranques en
    // el mismo segundo no se pisen.
    let fecha = crate::hora::con_formato(stamp as i64, "%Y-%m-%d_%H-%M-%S");
    let path = if crate::hora::hora_creible(stamp as i64) {
        dir.join(format!("wtune-{fecha}-{}.log", std::process::id()))
    } else {
        // Sin reloj en hora la fecha seria mentira: se deja el contador de
        // segundos, que al menos ordena bien.
        dir.join(format!("wtune-{stamp}-{}.log", std::process::id()))
    };
    let mut guard = sink().lock().ok()?;
    match File::create(&path) {
        Ok(f) => {
            guard.file = Some(BufWriter::new(f));
            guard.path = Some(path.clone());
            guard.start = Instant::now();
            drop(guard);
            info!("log", "registro iniciado en {}", path.display());
            Some(path)
        }
        Err(e) => {
            eprintln!("[wtune] no se pudo crear el log en {}: {e}", path.display());
            None
        }
    }
}

pub fn set_level(level: Level) {
    MIN_LEVEL.store(level as u8, Ordering::Relaxed);
}

pub fn enabled(level: Level) -> bool {
    (level as u8) >= MIN_LEVEL.load(Ordering::Relaxed)
}

pub fn log_path() -> Option<PathBuf> {
    sink().lock().ok().and_then(|g| g.path.clone())
}

pub fn flush() {
    if let Ok(mut g) = sink().lock() {
        if let Some(f) = g.file.as_mut() {
            let _ = f.flush();
        }
    }
}

/// Punto unico de escritura. `modulo` identifica el subsistema (core, env,
/// video, audio, input, archive, shader...).
pub fn write(level: Level, modulo: &str, args: fmt::Arguments<'_>) {
    if !enabled(level) {
        return;
    }
    let Ok(mut g) = sink().lock() else { return };
    let ms = g.start.elapsed().as_secs_f64() * 1000.0;
    let line = format!("[{ms:10.3}ms] {} [{:<8}] {}\n", level.tag(), modulo, args);
    if level >= Level::Warn {
        eprint!("{line}");
    } else if level >= Level::Info {
        // stdout queda libre para datos; el registro siempre va a stderr
        eprint!("{line}");
    }
    if let Some(f) = g.file.as_mut() {
        let _ = f.write_all(line.as_bytes());
        if level >= Level::Warn {
            let _ = f.flush();
        }
    }
}

#[macro_export]
macro_rules! trace { ($m:expr, $($a:tt)*) => { $crate::log::write($crate::log::Level::Trace, $m, format_args!($($a)*)) } }
#[macro_export]
macro_rules! debug { ($m:expr, $($a:tt)*) => { $crate::log::write($crate::log::Level::Debug, $m, format_args!($($a)*)) } }
#[macro_export]
macro_rules! info  { ($m:expr, $($a:tt)*) => { $crate::log::write($crate::log::Level::Info,  $m, format_args!($($a)*)) } }
#[macro_export]
macro_rules! warn  { ($m:expr, $($a:tt)*) => { $crate::log::write($crate::log::Level::Warn,  $m, format_args!($($a)*)) } }
#[macro_export]
macro_rules! error { ($m:expr, $($a:tt)*) => { $crate::log::write($crate::log::Level::Error, $m, format_args!($($a)*)) } }
