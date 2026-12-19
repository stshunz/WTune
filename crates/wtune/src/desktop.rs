//! Archivos soltados por SDL3. Copiar las rutas antes del siguiente sondeo.
use super::*;
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Default)]
pub struct Drops {
    group: Vec<PathBuf>,
    job: Option<Receiver<Vec<lista::Entrada>>>,
    pub hovering: bool,
    pub error_until: Option<Instant>,
}
impl Drops {
    pub fn begin(&mut self) {
        self.group.clear();
        self.hovering = true;
        self.error_until = None;
    }
    pub fn push(&mut self, p: PathBuf) {
        if !self.group.contains(&p) {
            self.group.push(p);
        }
    }
    pub fn finish(&mut self) {
        self.hovering = false;
        if self.group.is_empty() {
            return;
        }
        let paths = std::mem::take(&mut self.group);
        info!("hojeo", "Archivos soltados: {paths:?}");
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        self.error_until = None;
        std::thread::spawn(move || {
            let paths: Vec<_> = paths
                .into_iter()
                .filter(|p| p.is_dir() || (p.is_file() && es_musica(p)))
                .collect();
            let _ = tx.send(lista::hacer(&paths));
        });
    }
    pub fn cancel(&mut self) {
        self.job = None;
        self.error_until = None;
    }
    pub fn poll(&mut self) -> Option<Vec<lista::Entrada>> {
        let result = match self.job.as_ref()?.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Vec::new(),
            Ok(items) => items,
        };
        self.job = None;
        Some(result)
    }
    pub fn status(&self, es: bool) -> Option<&'static str> {
        if self.hovering {
            Some(if es {
                "Suelta aquí tu música"
            } else {
                "Drop your music here"
            })
        } else if self.job.is_some() {
            Some(if es {
                "Buscando pistas..."
            } else {
                "Scanning tracks..."
            })
        } else if self.error_until.is_some() {
            Some(if es {
                "Sin pistas compatibles"
            } else {
                "No playable tracks"
            })
        } else {
            None
        }
    }
}
