//! Las caratulas: la imagen que acompana a la musica de una carpeta (los
//! juegos de musica suelen traer un PNG). Leer y encoger una imagen grande
//! tarda lo suyo, asi que lo hace un hilo aparte: la pantalla pide la de
//! una carpeta, pinta un hueco mientras no esta, y se repinta cuando llega.

use crate::png::Imagen;
#[cfg(test)] use crate::png;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use wtune_core::{debug, info, warn};

/// El lado del cuadro en el que cabe una caratula, en puntos del lienzo.
pub const LADO: usize = 96;
/// Lo mas que puede ocupar el fichero de una imagen.
const TOPE_FICHERO: u64 = 24 << 20;
/// Cuantas carpetas pueden estar esperando: las que se ven y poco mas.
const TOPE_COLA: usize = 48;
/// Cuantas se guardan hechas.
const TOPE_GUARDADAS: usize = 600;
/// El fondo sobre el que se ponen las transparentes (el de los paneles).
const FONDO: u32 = 0xFF1B_1F2A;

/// La imagen de una carpeta: de las que hay directamente dentro, la que se
/// llame como una caratula (cover, front, folder...) y, si no, la primera
/// por nombre.
pub fn buscar(carpeta: &Path) -> Option<PathBuf> {
    let mut imagenes: Vec<PathBuf> = std::fs::read_dir(carpeta)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| matches!(e.to_string_lossy().to_ascii_lowercase().as_str(),"png"|"jpg"|"jpeg")) && p.is_file())
        .filter(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')))
        .collect();
    imagenes.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default());
    let preferida = imagenes.iter().position(|p| {
        let n = p.file_stem().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        ["cover", "front", "folder", "caratula", "carátula", "portada", "boxart", "box"].iter().any(|c| n.contains(c))
    });
    if imagenes.is_empty() {
        return None;
    }
    Some(imagenes.swap_remove(preferida.unwrap_or(0)))
}

/// Lee la caratula de una carpeta y la deja en su tamano.
fn hacer(carpeta: &Path) -> Option<Imagen> {
    if carpeta.is_file(){
        let i=crate::art::embedded(carpeta)?;
        info!("caratula","Incrustada en {}",carpeta.display());
        return Some(i.miniatura(LADO,FONDO));
    }
    let Some(ruta) = buscar(carpeta) else {
        let mut candidates=std::fs::read_dir(carpeta).ok()?.flatten().map(|d|d.path()).filter(|p|crate::audio::supported(p)&&p.is_file()).take(16).collect::<Vec<_>>();
        candidates.sort();
        for p in candidates{if let Some(i)=crate::art::embedded(&p){return Some(i.miniatura(LADO,FONDO))}}
        debug!("caratula", "'{}' no trae ninguna imagen", carpeta.display());
        return None;
    };
    let antes = std::time::Instant::now();
    if std::fs::metadata(&ruta).map(|m| m.len() > TOPE_FICHERO).unwrap_or(true) {
        warn!("caratula", "'{}' es demasiado grande o no se puede leer: no se usa", ruta.display());
        return None;
    }
    let datos = match std::fs::read(&ruta) {
        Ok(d) => d,
        Err(e) => {
            warn!("caratula", "no se puede leer '{}': {e}", ruta.display());
            return None;
        }
    };
    match crate::art::decode(&datos).ok_or("imagen no compatible") {
        Ok(i) => {
            let m = i.miniatura(LADO, FONDO);
            info!("caratula", "'{}': {}x{} -> {}x{} en {:.0} ms", ruta.display(), i.ancho, i.alto, m.ancho, m.alto, antes.elapsed().as_secs_f64() * 1000.0);
            Some(m)
        }
        Err(e) => {
            warn!("caratula", "'{}' no se puede usar: {e}", ruta.display());
            None
        }
    }
}

struct Compartido {
    /// Las carpetas que esperan; la ultima pedida se hace la primera.
    cola: Mutex<Vec<PathBuf>>,
    /// La que se esta haciendo ahora mismo (ya no esta en la cola y aun
    /// no esta hecha): no hay que volver a pedirla.
    en_curso: Mutex<Option<PathBuf>>,
    despierta: Condvar,
    /// Las hechas: su imagen, o nada si la carpeta no trae ninguna.
    hechas: Mutex<HashMap<PathBuf, Option<Arc<Imagen>>>>,
    cerrar: AtomicBool,
    novedad: AtomicBool,
}

pub struct Caratulas {
    c: Arc<Compartido>,
    hilo: Option<std::thread::JoinHandle<()>>,
}

/// Como esta la caratula de una carpeta.
pub enum Estado {
    Lista(Arc<Imagen>),
    /// La carpeta no trae imagen (o no se puede leer).
    Ninguna,
    /// Aun no se ha mirado: ya esta pedida.
    Pendiente,
}

impl Caratulas {
    pub fn nuevas() -> Caratulas {
        let c = Arc::new(Compartido { cola: Mutex::new(Vec::new()), en_curso: Mutex::new(None), despierta: Condvar::new(), hechas: Mutex::new(HashMap::new()), cerrar: AtomicBool::new(false), novedad: AtomicBool::new(false) });
        let suyo = c.clone();
        let hilo = std::thread::Builder::new().name("wtune-caratulas".into()).spawn(move || trabajar(&suyo));
        if let Err(e) = &hilo {
            warn!("caratula", "no se puede abrir el hilo de las caratulas: {e}. No se veran");
        }
        Caratulas { c, hilo: hilo.ok() }
    }

    /// La caratula de una carpeta. Si aun no se ha mirado, se pide.
    pub fn track(&self,p:&Path)->Estado{
        if crate::audio::supported(p){
            match self.de(p){Estado::Ninguna=>{},other=>return other}
        }
        self.de(p.parent().filter(|x|!x.as_os_str().is_empty()).unwrap_or(Path::new(".")))
    }
    pub fn de(&self, carpeta: &Path) -> Estado {
        if let Ok(h) = self.c.hechas.lock() {
            match h.get(carpeta) {
                Some(Some(i)) => return Estado::Lista(i.clone()),
                Some(None) => return Estado::Ninguna,
                None => {}
            }
        }
        if self.hilo.is_none() {
            return Estado::Ninguna;
        }
        if let Ok(mut cola) = self.c.cola.lock() {
            if self.c.en_curso.lock().is_ok_and(|e| e.as_deref() == Some(carpeta)) {
                return Estado::Pendiente;
            }
            // Se pone la ultima (la primera en hacerse); si ya estaba, se
            // adelanta.
            cola.retain(|p| p != carpeta);
            cola.push(carpeta.to_path_buf());
            if cola.len() > TOPE_COLA {
                cola.remove(0);
            }
        }
        self.c.despierta.notify_all();
        Estado::Pendiente
    }

    /// Si ha llegado alguna desde la ultima vez que se pregunto.
    pub fn novedad(&self) -> bool {
        self.c.novedad.swap(false, Ordering::Relaxed)
    }

    /// Olvida lo que se sabia (para volver a mirar las carpetas).
    pub fn olvidar(&self) {
        if let Ok(mut h) = self.c.hechas.lock() {
            h.clear();
        }
    }
}

impl Drop for Caratulas {
    fn drop(&mut self) {
        self.c.cerrar.store(true, Ordering::Relaxed);
        self.c.despierta.notify_all();
        if let Some(h) = self.hilo.take() {
            let _ = h.join();
        }
    }
}

fn trabajar(c: &Compartido) {
    crate::volumen::sin_prisa("las caratulas");
    loop {
        let carpeta = {
            let Ok(mut cola) = c.cola.lock() else { return };
            loop {
                if c.cerrar.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(p) = cola.pop() {
                    if let Ok(mut e) = c.en_curso.lock() {
                        *e = Some(p.clone());
                    }
                    break p;
                }
                cola = match c.despierta.wait(cola) {
                    Ok(q) => q,
                    Err(_) => return,
                };
            }
        };
        let imagen = hacer(&carpeta).map(Arc::new);
        if let Ok(mut h) = c.hechas.lock() {
            if h.len() >= TOPE_GUARDADAS {
                h.clear();
            }
            h.insert(carpeta, imagen);
        }
        // Con la cola cogida, para que nadie la vea ni hecha ni en curso.
        if let (Ok(_cola), Ok(mut e)) = (c.cola.lock(), c.en_curso.lock()) {
            *e = None;
        }
        c.novedad.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn se_elige_la_que_parece_la_caratula_y_llega_por_el_hilo() {
        let c = std::env::temp_dir().join(format!("wtune-prueba-caratulas-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&c);
        for d in ["con", "sin", "rota", "una"] {
            std::fs::create_dir_all(c.join(d)).unwrap();
        }
        std::fs::write(c.join("con/aaa.png"), png::pruebas::liso(4, 4, [0, 255, 0])).unwrap();
        std::fs::write(c.join("con/Cover.PNG"), png::pruebas::liso(300, 150, [255, 0, 0])).unwrap();
        std::fs::write(c.join("con/.oculta.png"), b"x").unwrap();
        std::fs::write(c.join("una/juego.png"), png::pruebas::liso(10, 20, [0, 0, 255])).unwrap();
        std::fs::write(c.join("rota/cover.png"), b"esto no es un PNG").unwrap();
        std::fs::write(c.join("sin/notas.txt"), b"nada").unwrap();
        assert_eq!(buscar(&c.join("con")), Some(c.join("con/Cover.PNG")));
        assert_eq!(buscar(&c.join("una")), Some(c.join("una/juego.png")));
        let car = Caratulas::nuevas();
        let espera = |carpeta: &Path| {
            let antes = std::time::Instant::now();
            loop {
                match car.de(carpeta) {
                    Estado::Pendiente if antes.elapsed().as_secs() < 20 => std::thread::sleep(std::time::Duration::from_millis(2)),
                    otro => return otro,
                }
            }
        };
        match espera(&c.join("con")) {
            Estado::Lista(i) => assert_eq!((i.ancho, i.alto, i.px[0]), (96, 48, 0xFFFF_0000)),
            _ => panic!("la carpeta con caratula no la da"),
        }
        match espera(&c.join("una")) {
            Estado::Lista(i) => assert_eq!((i.ancho, i.alto, i.px[5]), (48, 96, 0xFF00_00FF)),
            _ => panic!("la carpeta con una sola imagen no la da"),
        }
        assert!(matches!(espera(&c.join("sin")), Estado::Ninguna));
        assert!(matches!(espera(&c.join("rota")), Estado::Ninguna));
        assert!(matches!(espera(&c.join("no-existe")), Estado::Ninguna));
        assert!(car.novedad() && !car.novedad());
        car.olvidar();
        assert!(matches!(car.de(&c.join("con")), Estado::Pendiente));
        drop(car);
        let _ = std::fs::remove_dir_all(&c);
    }
}
