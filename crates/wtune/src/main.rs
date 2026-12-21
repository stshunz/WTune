//! WTune: un reproductor de chiptunes.
//!
//! El programa es la lista, la pantalla, el mando y el sonido. Lo que suena
//! (los chips y los formatos) esta en `wtune-core`, detras de una sola
//! interfaz, y aqui no se sabe nada de ello.

mod caratulas;
mod desktop;
mod audio;
mod art;
mod playlist;
mod shuffle;
mod export;
use audio::Format;
mod espectro;
mod eq;
mod fuente;
mod lienzo;
mod skins;
mod player;
mod lista;
mod png;
mod textos;
mod volumen;

use caratulas::{Caratulas, Estado};
use lienzo::Lienzo;
use lista::{Repetir, Reproductor};
use std::os::raw::c_void;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use textos::{t, Idioma, T};
use wtune_core::{debug, info, log, warn, HZ};
use wtune_sdl3::*;

const NOMBRE: &str = "WTune";

struct Opciones {
    player: Option<bool>,
    pedidos: Vec<PathBuf>,
    info: bool,
    wav: Option<PathBuf>,
    encode: Option<Format>,
    segundos: Option<f64>,
    cancion: Option<u32>,
    ventana: bool,
    idioma: Option<String>,
    nivel: Option<String>,
}

fn ayuda() {
    println!(
        "{NOMBRE} {} - reproductor de chiptunes

Uso: wtune [opciones] [fichero o carpeta]...

  Sin ficheros se usa startup de wtune.cfg. La biblioteca muestra las carpetas de musica que se hayan
  elegido (START, «Anadir carpeta de musica») y la carpeta music/ que haya
  junto al programa. Con ficheros o carpetas, los toca directamente.

  --player           abre el reproductor parado con music/ o una lista vacia
  --menu             abre la biblioteca habitual
  --info             dice que es cada fichero (formato, titulo, duracion) y sale
  --wav <salida>     vuelca la primera cancion a un WAV y sale
  --mp3 <salida>     convierte la primera pista a MP3
  --ogg <salida>     convierte la primera pista a OGG Vorbis
  --flac <salida>    convierte la primera pista a FLAC
  --seconds <n>      al exportar, lo mas que se vuelca (por omision, la cancion
                     entera)
  --tune <n>         al exportar, cual de las canciones de un fichero que lleva
                     varias dentro (.nsf, .gbs); por omision, la primera
  --formats          lista las extensiones del motor activo
  --windowed         en una ventana en vez de a pantalla completa (L3 o F11 cambia el modo)
  --lang <es|en>     idioma de la pantalla (por omision, el de la maquina)
  --log-level <n>    trace, debug, info, warn o error
  --version, --help

Mando: A abre o toca, X pausa (en la biblioteca, toca la carpeta entera),
L1/R1 anterior y siguiente, Y cambia el modo de repetir, B abre las opciones de pista o vuelve atrás, L3 alterna pantalla,
START abre el menu. Dejando apretada la derecha de la cruceta, la cancion
avanza deprisa (un toque pasa a la siguiente). El volumen: R2 lo sube y L2 lo baja (o la palanca
derecha, arriba y abajo). Teclado: flechas, Intro, Espacio, R, Escape
(atras), M (menu), + y - (volumen), RePag y AvPag (pista) y Q (salir).",
        env!("CARGO_PKG_VERSION")
    );
}

fn leer_opciones() -> Result<Opciones, String> {
    let mut o = Opciones { player: None, pedidos: Vec::new(), info: false, wav: None, encode:None, segundos: None, cancion: None, ventana: false, idioma: None, nivel: None };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let mut valor = |nombre: &str| it.next().ok_or_else(|| format!("{nombre} necesita un valor"));
        match a.as_str() {
            "--help" | "-h" => {
                ayuda();
                std::process::exit(0);
            }
            "--version" => {
                println!("{NOMBRE} {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--formats" => {
                if let Some(exe)=std::env::var_os("WTUNE_DECODER"){
                    if std::path::Path::new(&exe).is_absolute(){
                        let status=std::process::Command::new(exe).env_remove("WTUNE_DECODER").env_remove("WTUNE_FALLBACK").arg("--formats").status();
                        std::process::exit(if status.is_ok_and(|s|s.success()){0}else{1});
                    }
                }
                println!(".m3u / .m3u8   Listas de archivos locales");
                for (ext, que) in wtune_core::FORMATOS {
                    if !wtune_core::local(ext) {continue}
                    println!(".{ext:<5} {que}");
                }
                std::process::exit(0);
            }
            "--player" => o.player = Some(true),
            "--menu" => o.player = Some(false),
            "--info" => o.info = true,
            "--windowed" => o.ventana = true,
            "--wav"|"--mp3"|"--ogg"|"--flac"=>{
                if o.wav.is_some(){return Err("Solo se admite una salida".into())}
                o.encode=match a.as_str(){"--mp3"=>Some(Format::Mp3),"--ogg"=>Some(Format::Ogg),"--flac"=>Some(Format::Flac),_=>None};
                o.wav=Some(PathBuf::from(valor(&a)?));
            },
            "--seconds" => {
                let v = valor("--seconds")?;
                o.segundos = Some(v.parse::<f64>().ok().filter(|s| *s > 0.0).ok_or_else(|| format!("--seconds: '{v}' no es un numero de segundos"))?);
            }
            "--tune" => {
                let v = valor("--tune")?;
                o.cancion = Some(v.parse::<u32>().ok().filter(|n| *n > 0).ok_or_else(|| format!("--tune: '{v}' no es un numero de cancion"))?);
            }
            "--lang" => o.idioma = Some(valor("--lang")?),
            "--log-level" => o.nivel = Some(valor("--log-level")?),
            "--" => o.pedidos.extend(it.by_ref().map(PathBuf::from)),
            otra if otra.starts_with("--") => return Err(format!("opcion desconocida: {otra}")),
            _ => o.pedidos.push(PathBuf::from(a)),
        }
    }
    Ok(o)
}

/// La carpeta del programa: ahi van `wtune.cfg`, `logs/` y `lib/`.
fn raiz() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."))
}

/// Lo que se recuerda de una vez para otra, en `wtune.cfg`.
struct Ajustes {
    shuffle:bool,
    eq: eq::Ajuste,
    player: bool,
    panel: i32,
    skin: String,
    idioma: String,
    repetir: Repetir,
    pantalla_completa: bool,
    /// Las carpetas de musica de la biblioteca, en el orden en que se
    /// anadieron.
    musica: Vec<PathBuf>,
    /// El volumen de quien escucha, de 0 a 100.
    volumen: u32,
    /// Si se suben las canciones que suenan bajas.
    igualar: bool,
    /// Si las carpetas de la biblioteca se ven con su caratula.
    caratulas: bool,
    /// Donde estaba el explorador de carpetas la ultima vez.
    destino: Option<PathBuf>,
    explorar: Option<PathBuf>,
    /// Si en «sonando» se ven las barras del ecualizador en vez de la onda.
    barras: bool,
    /// Si ha cambiado algo que haya que guardar.
    cambiado: bool,
}

impl Ajustes {
    fn toggle_shuffle(&mut self,r:&mut Reproductor){
       self.shuffle=!r.shuffle.enabled;
       r.set_shuffle(self.shuffle);
       self.cambiado=true;
    }
    fn leer(ruta: &Path) -> Ajustes {
        let mut a = Ajustes { shuffle:false,eq: eq::Ajuste::default(), player: false, panel: 0, skin: "WTune Hi-Fi".into(), idioma: "auto".into(), repetir: Repetir::No, pantalla_completa: false, musica: Vec::new(), volumen: 100, igualar: true, caratulas: false, destino:None, explorar: None, barras: false, cambiado: false };
        let Ok(texto) = std::fs::read_to_string(ruta) else {
            info!("ajustes", "no hay '{}': se empieza con lo de fabrica", ruta.display());
            return a;
        };
        for linea in texto.lines() {
            let linea = linea.trim();
            if linea.is_empty() || linea.starts_with('#') {
                continue;
            }
            let Some((k, v)) = linea.split_once('=') else {
                warn!("ajustes", "linea que no se entiende en wtune.cfg: '{linea}'");
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "winamp_eq" => a.eq = eq::Ajuste::parse(v).unwrap_or_default(),
                "startup" => a.player = v == "player",
                "panel_percent" => a.panel = v.parse().ok().filter(|n| (75..=100).contains(n)).unwrap_or(0),
                "skin" => a.skin = v.to_string(),
                "language" => a.idioma = v.to_string(),
                "shuffle"=>a.shuffle=v=="yes",
                "repeat" => a.repetir = Repetir::de(v),
                "fullscreen" => a.pantalla_completa = v != "no",
                "volume" => match v.parse::<u32>() {
                    Ok(n) if n <= 100 => a.volumen = n,
                    _ => warn!("ajustes", "volume = '{v}' no es un numero de 0 a 100: se deja en {}", a.volumen),
                },
                "normalize" => a.igualar = v != "no",
                "view" => a.caratulas = v == "covers",
                "visual" => a.barras = v == "bars",
                "output_dir" => a.destino=Some(PathBuf::from(v)).filter(|p|p.is_absolute()),
                "browse" => a.explorar = Some(PathBuf::from(v)).filter(|_| !v.is_empty()),
                "music" => {
                    let carpeta = PathBuf::from(v);
                    if !v.is_empty() && !a.musica.contains(&carpeta) {
                        if !carpeta.is_dir() {
                            // Se guarda igual: puede ser un disco que hoy no
                            // esta enchufado.
                            warn!("ajustes", "la carpeta de musica '{v}' no esta ahora mismo");
                        }
                        a.musica.push(carpeta);
                    }
                }
                _ => warn!("ajustes", "clave desconocida en wtune.cfg: '{k}'"),
            }
        }
        info!(
            "ajustes",
            "leido '{}': language={} repeat={} fullscreen={} volume={} normalize={} view={} visual={} browse={:?} y {} carpeta(s) de musica",
            ruta.display(),
            a.idioma,
            a.repetir.nombre(),
            a.pantalla_completa,
            a.volumen,
            a.igualar,
            if a.caratulas { "covers" } else { "list" },
            if a.barras { "bars" } else { "wave" },
            a.explorar,
            a.musica.len()
        );
        a
    }

    fn guardar(&self, ruta: &Path) {
        let mut texto = format!(
            "# WTune\n# language: auto, es, en\nlanguage = {}\n# repeat: off, one, all\nrepeat = {}\n# fullscreen: yes, no\nfullscreen = {}\n# volume: 0 to 100\nvolume = {}\n# normalize: yes (quiet tunes are raised), no\nnormalize = {}\n# view: list, covers (folders shown with their picture)\nview = {}\n# visual: wave, bars (what is drawn while a tune plays)\nvisual = {}\n",
            self.idioma,
            self.repetir.nombre(),
            if self.pantalla_completa { "yes" } else { "no" },
            self.volumen,
            if self.igualar { "yes" } else { "no" },
            if self.caratulas { "covers" } else { "list" },
            if self.barras { "bars" } else { "wave" }
        );
        texto.push_str(&format!("winamp_eq = {}\n",self.eq.guardar()));
        texto.push_str(&format!("# startup: menu, player\nstartup = {}\n", if self.player {"player"}else{"menu"}));
        texto.push_str(&format!("# Fullscreen panel size: auto or 75 to 100\npanel_percent = {}\n", if self.panel==0 {"auto".into()}else{self.panel.to_string()}));
        texto.push_str(&format!("shuffle = {}\n",if self.shuffle{"yes"}else{"no"}));
        texto.push_str(&format!("skin = {}\n", self.skin));
        if let Some(dir)=&self.destino {texto.push_str(&format!("output_dir = {}\n",dir.display()));}
        if let Some(e) = &self.explorar {
            texto.push_str(&format!("# browse: where the folder chooser was last time\nbrowse = {}\n", e.display()));
        }
        texto.push_str("# music: a folder of the library; one line per folder\n");
        for m in &self.musica {
            texto.push_str(&format!("music = {}\n", m.display()));
        }
        match std::fs::write(ruta, texto) {
            Ok(()) => info!("ajustes", "guardado '{}'", ruta.display()),
            Err(e) => warn!("ajustes", "no se ha podido guardar '{}': {e}", ruta.display()),
        }
    }
}

fn reloj(segundos: f64) -> String {
    let s = segundos.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// `--info`: lo que es cada fichero, por la salida normal.
fn decir_info(pedidos: &[PathBuf]) -> i32 {
    let lista = lista::hacer(pedidos);
    let mut malas = 0;
    for e in &lista {
        // Un fichero con varias canciones dentro se dice una sola vez.
        if matches!(e.sub, Some((n, _)) if n > 0) {
            continue;
        }
        println!("{}", e.ruta.display());
        match (&e.ficha, &e.fallo) {
            (Some(f), _) => {
                println!("  format:   {}", f.formato);
                for (k, v) in [("title", &f.titulo), ("game", &f.juego), ("author", &f.autor), ("system", &f.sistema)] {
                    if !v.is_empty() {
                        println!("  {:<9} {v}", format!("{k}:"));
                    }
                }
                if let Some((_, n)) = e.sub {
                    println!("  tunes:    {n}");
                }
                match f.segundos() {
                    Some(s) => println!("  length:   {} ({s:.2} s){}", reloj(s), if f.en_bucle { ", loops" } else { "" }),
                    None => println!("  length:   unknown"),
                }
            }
            (_, Some(m)) => {
                malas += 1;
                println!("  cannot be played: {m}");
            }
            _ => {}
        }
    }
    if lista.is_empty() {
        eprintln!("wtune: no se ha pasado ningun fichero");
        return 2;
    }
    if malas == lista.len() {
        1
    } else {
        0
    }
}

/// `--wav`: la primera cancion que se pueda tocar, a un fichero.
fn volcar_wav(pedidos: &[PathBuf], salida: &Path, tope: Option<f64>, cual: Option<u32>,encode:Option<Format>) -> i32 {
    let lista = lista::hacer(pedidos);
    // La primera que se pueda tocar; y, si se pide, la cancion `cual` de
    // las que lleva dentro ese fichero.
    let Some(primera) = lista.iter().position(|e| e.fallo.is_none()) else {
        let reason = lista.iter().find_map(|e| e.fallo.as_deref()).unwrap_or("no hay nada que se pueda reproducir");
        eprintln!("wtune: {reason}");
        return 1;
    };
    let elegida = match (cual, lista[primera].sub) {
        (Some(n), Some((_, total))) if n <= total => primera + n as usize - 1,
        (Some(n), sub) if n > 1 || sub.is_none() && n != 1 => {
            eprintln!("wtune: --tune {n}: ese fichero lleva {} cancion(es)", sub.map(|s| s.1).unwrap_or(1));
            return 1;
        }
        _ => primera,
    };
    if let Some(format)=encode{
        return match export::convert(lista[elegida].clone(),salida,format,tope,false,&std::sync::atomic::AtomicBool::new(false)){
            Ok(p)=>{println!("{}",p.display());0}
            Err(e)=>{eprintln!("wtune: {e}");1}
        }
    }
    let mut r = Reproductor::nuevo(lista, Repetir::No);
    if !r.tocar(elegida) {
        eprintln!("wtune: no hay nada que se pueda reproducir");
        return 1;
    }
    let tope_pares = tope.map(|t| (t * HZ as f64) as usize).unwrap_or(usize::MAX);
    let mut todo: Vec<i16> = Vec::new();
    let mut bloque = vec![0i16; 8192];
    // Solo esa cancion: en cuanto la lista pasa a otra, se acabo.
    while r.actual == Some(elegida) && r.hay_cancion() && todo.len() / 2 < tope_pares {
        let antes = r.tocadas;
        let n = r.rellenar(&mut bloque);
        if r.tocadas != antes {
            // Ha saltado a la siguiente dentro de este bloque: lo de la
            // elegida es lo que habia hasta el cambio.
            let suyas = n.saturating_sub(r.entregadas as usize);
            todo.extend_from_slice(&bloque[..suyas * 2]);
            break;
        }
        todo.extend_from_slice(&bloque[..n * 2]);
        if n == 0 {
            break;
        }
    }
    todo.truncate(tope_pares.saturating_mul(2).min(todo.len()));
    match wtune_core::wav::escribir(salida, &todo, HZ) {
        Ok(()) => {
            info!("wav", "'{}': {:.2} s en '{}'", r.lista[elegida].ruta.display(), todo.len() as f64 / 2.0 / HZ as f64, salida.display());
            0
        }
        Err(e) => {
            eprintln!("wtune: no se puede escribir '{}': {e}", salida.display());
            1
        }
    }
}

// --- la pantalla ------------------------------------------------------------

const FONDO: u32 = 0xFF10_1218;
const PANEL: u32 = 0xFF1B_1F2A;
const CLARO: u32 = 0xFFE8_ECF4;
const GRIS: u32 = 0xFF8A_93A6;
const APAGADO: u32 = 0xFF4E_5566;
const VERDE: u32 = 0xFF4A_D97A;
const AMBAR: u32 = 0xFFF2_B544;
const BARRA: u32 = 0xFF2C_3242;
const ACENTO: u32 = 0xFF7C_8CFF;
const CABECERA: u32 = 0xFF23_2940;

/// Dibujitos de 8x8 para las listas: una fila por byte, el bit alto a la
/// izquierda.
const ICONO_CARPETA: [u8; 8] = [0x00, 0x70, 0xFE, 0x82, 0x82, 0x82, 0xFE, 0x00];
const ICONO_NOTA: [u8; 8] = [0x1E, 0x12, 0x12, 0x12, 0x72, 0xF6, 0x66, 0x00];
const ICONO_SUBIR: [u8; 8] = [0x10, 0x38, 0x7C, 0x10, 0x10, 0x10, 0xF0, 0x00];

fn icono(l: &mut Lienzo, x: i32, y: i32, dibujo: &[u8; 8], color: u32) {
    icono_grande(l, x, y, dibujo, color, 1);
}

fn icono_grande(l: &mut Lienzo, x: i32, y: i32, dibujo: &[u8; 8], color: u32, escala: i32) {
    for (fy, bits) in dibujo.iter().enumerate() {
        for fx in 0..8 {
            if bits & (0x80 >> fx) != 0 {
                l.caja(x + fx * escala, y + fy as i32 * escala, escala, escala, color);
            }
        }
    }
}

/// La rejilla de caratulas: lo que ocupa cada casilla (la imagen, el nombre
/// debajo y el aire).
const LADO: i32 = caratulas::LADO as i32;
const CASILLA_W: i32 = LADO + 12;
const CASILLA_H: i32 = LADO + 20;

/// Cuantas columnas y filas de caratulas caben, y donde empieza la primera
/// columna para que queden centradas.
fn rejilla(w: i32, y0: i32, y1: i32) -> (usize, usize, i32) {
    let columnas = ((w - 28) / CASILLA_W).max(1);
    let filas = ((y1 - y0) / CASILLA_H).max(1);
    (columnas as usize, filas as usize, (w - 12 - columnas * CASILLA_W) / 2 + 6)
}

/// Entre que alturas va la lista (o la rejilla) de la biblioteca y del
/// explorador.
fn zona_de_hojeo(h: i32, explorando: bool, hay_tira: bool) -> (i32, i32) {
    (if explorando { 68 } else { 56 }, h - if hay_tira { 44 } else { 26 })
}

/// La pantalla en la que se esta.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Vista {
    Biblioteca,
    Sonando,
    Explorador,
    Menu,
}

/// Una fila de la biblioteca o del explorador.
struct Item {
    nombre: String,
    ruta: PathBuf,
    carpeta: bool,
    subir: bool,
}

/// Una lista de carpetas y ficheros por la que se anda: la biblioteca (que
/// arriba del todo ensena las carpetas de musica elegidas) y el explorador
/// (que anda por el disco entero para elegir una).
struct Hojeo {
    muestra:Vec<Item>,
    /// Donde se esta. Nada es la lista de carpetas de musica.
    ruta: Option<PathBuf>,
    items: Vec<Item>,
    cursor: usize,
    /// Por donde se ha entrado, con el cursor que habia, para volver.
    pila: Vec<(Option<PathBuf>, usize)>,
    /// Cuantas canciones hay directamente en la carpeta (para el explorador).
    canciones: usize,
}

fn es_musica(p: &Path) -> bool {
    playlist::is_list(p) || lista::es_pista(p)
}

/// Lo que hay en una carpeta: primero las carpetas y luego la musica, cada
/// cosa por su nombre. Lo que empieza por punto no se ensena.
fn leer_carpeta(ruta: &Path, con_ficheros: bool) -> (Vec<Item>, usize) {
    let mut carpetas = Vec::new();
    let mut ficheros = Vec::new();
    match std::fs::read_dir(ruta) {
        Ok(dir) => {
            for e in dir.filter_map(|e| e.ok()) {
                let p = e.path();
                let nombre = e.file_name().to_string_lossy().into_owned();
                if nombre.starts_with('.') {
                    continue;
                }
                if p.is_dir() {
                    carpetas.push(Item { nombre, ruta: p, carpeta: true, subir: false });
                } else if es_musica(&p) {
                    ficheros.push(Item { nombre, ruta: p, carpeta: false, subir: false });
                }
            }
        }
        Err(e) => warn!("hojeo", "no se puede leer '{}': {e}", ruta.display()),
    }
    carpetas.sort_by_key(|i| i.nombre.to_lowercase());
    ficheros.sort_by_key(|i| i.nombre.to_lowercase());
    let canciones = ficheros.len();
    if con_ficheros {
        carpetas.extend(ficheros);
    }
    (carpetas, canciones)
}

impl Hojeo {
    fn nuevo() -> Hojeo {
        Hojeo { muestra:Vec::new(), ruta: None, items: Vec::new(), cursor: 0, pila: Vec::new(), canciones: 0 }
    }

    fn mover(&mut self, cuanto: i64) {
        if !self.items.is_empty() {
            self.cursor = (self.cursor as i64 + cuanto).clamp(0, self.items.len() as i64 - 1) as usize;
        }
    }

    fn elegido(&self) -> Option<&Item> {
        self.items.get(self.cursor)
    }

    /// La biblioteca: las carpetas de musica arriba, y dentro lo que haya.
    fn ver_biblioteca(&mut self, raices: &[PathBuf]) {
        match &self.ruta {
            None => {
                self.items = raices
                    .iter()
                    .map(|r| Item { nombre: r.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| r.display().to_string()), ruta: r.clone(), carpeta: true, subir: false })
                    .collect();
                self.canciones = 0;
            }
            Some(r) => {
                let (items, canciones) = leer_carpeta(r, true);
                self.items = items;
                self.canciones = canciones;
            }
        }
        self.cursor = self.cursor.min(self.items.len().saturating_sub(1));
    }

    /// El explorador: solo carpetas, con la de subir la primera.
    fn ver_explorador(&mut self) {
        let ruta = self.ruta.clone().unwrap_or_else(|| PathBuf::from("/"));
        let (mut items, canciones) = leer_carpeta(&ruta, true);
        self.muestra=items.split_off(items.len()-canciones);
        self.muestra.truncate(20);
        if let Some(arriba) = ruta.parent() {
            items.insert(0, Item { nombre: String::new(), ruta: arriba.to_path_buf(), carpeta: true, subir: true });
        }
        self.items = items;
        self.canciones = canciones;
        self.cursor = self.cursor.min(self.items.len().saturating_sub(1));
    }
}

#[derive(Clone, PartialEq, Debug)]
enum OpcionMenu {
    Aleatorio,
    ListaM3u,
    Biblioteca,
    Guardar(Format,bool),
    Destino, Predeterminada, Preguntar, Conservar, Eliminar,
    Pantalla,
    Arranque,
    Skin,
    Volver,
    Anadir,
    Quitar(PathBuf),
    /// Abre la lista de carpetas de musica para elegir cual se quita.
    QuitarCual,
    Vista,
    Volumen,
    Igualar,
    Visual,
    Idioma,
    Repetir,
    Salir,
}

/// Todo lo que se ve en pantalla que no es del reproductor.
struct Interfaz {
    destino:Option<PathBuf>,
    pregunta:bool,
    export: export::Job,
    seleccion: Option<export::Seleccion>,
    list_notice:Option<(Instant,String)>,
    completa:bool,
    drops:desktop::Drops,
    eq: eq::Ajuste,
    eq_focus: Option<usize>,
    eq_drag: Option<usize>,
    drag_bar: Option<(Vista,i32)>,
    wheel_rest: f32,
    inicio_player: bool,
    skins: skins::Catalogo,
    idioma: Idioma,
    vista: Vista,
    /// La vista a la que vuelve el menu.
    antes_del_menu: Vista,
    biblioteca: Hojeo,
    explorador: Hojeo,
    menu: Vec<OpcionMenu>,
    cursor_menu: usize,
    /// Si hay biblioteca a la que volver (WTune abierto sin ficheros); si
    /// no, B en «sonando» cierra el programa.
    con_biblioteca: bool,
    /// Las ultimas muestras que han salido, para dibujar la onda.
    vu: [f32;2],
    onda: Vec<i16>,
    /// Las barras del ecualizador, y si se ven en vez de la onda.
    espectro: espectro::Espectro,
    con_barras: bool,
    /// Si se esta avanzando deprisa por la cancion.
    rapido: bool,
    /// Las ultimas muestras que han salido (en mono), para las barras.
    recientes: Vec<i16>,
    /// Las caratulas de las carpetas, y si la biblioteca se ve con ellas.
    caratulas: Caratulas,
    con_caratulas: bool,
    /// El volumen de quien escucha (0 a 100), si se igualan las canciones
    /// y cuanto se esta subiendo la que suena.
    volumen: u32,
    igualar: bool,
    subida: f64,
    /// Hasta cuando se ensena el aviso de volumen.
    aviso_de_volumen: Option<Instant>,
    /// El tamano del lienzo, para saber cuantas caratulas caben.
    tam: (i32, i32),
    detalle: i32,
    /// Desde cuando esta la pantalla como esta (para los textos que van
    /// pasando), y los milisegundos que lleva.
    quieta_desde: Instant,
    ms: u64,
}

impl Interfaz {
    /// Si la biblioteca se esta viendo como una rejilla de caratulas: con
    /// esa vista elegida, donde haya alguna carpeta.
    fn en_rejilla(&self) -> bool {
        self.con_caratulas && self.biblioteca.items.iter().any(|i| i.carpeta)
    }

    fn cambiar_volumen(&mut self, ajustes: &mut Ajustes, cuanto: i32, ahora: Instant) {
        let nuevo = (self.volumen as i32 + cuanto).clamp(0, 100) as u32;
        if nuevo != self.volumen {
            self.volumen = nuevo;
            ajustes.volumen = nuevo;
            ajustes.cambiado = true;
            info!("volumen", "volumen: {nuevo} %");
        }
        self.aviso_de_volumen = Some(ahora + Duration::from_millis(1500));
    }
}

fn pie(l: &mut Lienzo, texto: &str) {
    let (w, h) = (l.ancho as i32, l.alto as i32);
    l.caja(0, h - 20, w, 20, PANEL);
    l.caja(0, h - 20, w, 1, BARRA);
    l.texto(((w - Lienzo::ancho_de(texto, 1)) / 2).max(4), h - 14, texto, GRIS, 1, w - 4);
}

fn cabecera(l: &mut Lienzo, derecha: &str) {
    let w = l.ancho as i32;
    l.caja(0, 0, w, 28, CABECERA);
    l.caja(0, 28, w, 2, ACENTO);
    // El logotipo: tres barras de ecualizador y el nombre.
    for (i, alto) in [10, 16, 7].into_iter().enumerate() {
        l.caja(14 + i as i32 * 5, 22 - alto, 3, alto, VERDE);
    }
    l.texto(34, 6, "WTUNE", CLARO, 2, w);
    l.texto(w - 16 - Lienzo::ancho_de(derecha, 1), 10, derecha, GRIS, 1, w);
}

/// Una lista con su fila elegida, sus dibujitos y su barra de recorrido.
/// `fila` pinta lo de cada elemento a partir de su `x` e `y`.
fn lista(l: &mut Lienzo, y0: i32, y1: i32, w: i32, cuantos: usize, cursor: usize, scroll: Option<usize>, mut fila: impl FnMut(&mut Lienzo, usize, i32, i32, bool)) {
    let alto_fila = 14;
    let caben = ((y1 - y0) / alto_fila).max(1) as usize;
    let primera = scroll.unwrap_or_else(||cursor.saturating_sub(caben / 2)).min(cuantos.saturating_sub(caben));
    for (n, i) in (primera..cuantos.min(primera + caben)).enumerate() {
        let y = y0 + n as i32 * alto_fila;
        let elegida = i == cursor;
        if elegida {
            l.caja(12, y - 3, w - 30, alto_fila, PANEL);
            l.caja(12, y - 3, 3, alto_fila, ACENTO);
        }
        fila(l, i, 22, y, elegida);
    }

}

/// Lo que suena, en una linea, encima del pie de las otras pantallas.
fn tira_de_sonando(l: &mut Lienzo, r: &Reproductor, ms: u64) {
    let (w, h) = (l.ancho as i32, l.alto as i32);
    let Some(e) = r.actual.and_then(|a| r.lista.get(a)).filter(|_| r.hay_cancion()) else { return };
    l.caja(0, h - 38, w, 18, CABECERA);
    icono(l, 16, h - 33, &ICONO_NOTA, if r.pausa { AMBAR } else { VERDE });
    let tiempo = reloj(r.segundos());
    let xt = w - 16 - Lienzo::ancho_de(&tiempo, 1);
    l.texto(xt, h - 33, &tiempo, GRIS, 1, w);
    l.texto_rodante(30, h - 33, &e.nombre, if r.pausa { AMBAR } else { VERDE }, 1, xt - 8, ms);
}

fn pintar_sonando(l: &mut Lienzo, r: &Reproductor, iu: &Interfaz) {
    let (w, h) = (l.ancho as i32, l.alto as i32);
    let m = 16;
    let v = iu.idioma;
    let cuenta = if r.lista.is_empty() { String::new() } else { format!("{} {} {}", r.actual.map(|a| a + 1).unwrap_or(0), t(v, T::De), r.lista.len()) };
    cabecera(l, &cuenta);
    if r.lista.is_empty() {
        let a = t(v, T::Vacia);
        l.texto((w - Lienzo::ancho_de(a, 2)) / 2, h / 2 - 20, a, CLARO, 2, w);
        return;
    }
    // Lo que suena.
    let y0 = 40;
    let entrada = r.actual.and_then(|a| r.lista.get(a));
    let ficha = entrada.and_then(|e| e.ficha.as_ref());
    if let Some(e) = entrada {
        l.texto_rodante(m, y0, &e.nombre, CLARO, 2, w - m, iu.ms);
    }
    if let Some(f) = ficha {
        let de: Vec<&str> = [f.juego.as_str(), f.autor.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
        l.texto(m, y0 + 22, &de.join(" - "), GRIS, 1, w - m);
        let que: Vec<&str> = [f.sistema.as_str(), f.formato.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
        l.texto(m, y0 + 34, &que.join(" - "), APAGADO, 1, w - m);
    }
    // Estado, tiempo y barra.
    let yb = y0 + 50;
    let (estado, color) = if !r.hay_cancion() {
        (t(v, T::Parado), GRIS)
    } else if iu.rapido && !r.pausa {
        (t(v, T::Rapido), AMBAR)
    } else if r.pausa {
        (t(v, T::Pausa), AMBAR)
    } else {
        (t(v, T::Sonando), VERDE)
    };
    l.texto(m, yb, estado, color, 1, w);
    // En el centro: como se repite, el volumen y, si la cancion se esta
    // subiendo porque viene baja, cuanto.
    let mut rep = format!(
        "{}: {}   {} {}%",
        t(v, T::Repetir),
        t(v, match r.repetir {
            Repetir::No => T::RepNo,
            Repetir::Una => T::RepUna,
            Repetir::Todas => T::RepTodas,
        }),
        t(v, T::Vol),
        iu.volumen
    );
    if iu.igualar && iu.subida > 1.005 && r.hay_cancion() {
        rep.push_str(&format!(" (x{:.1})", iu.subida));
    }
    l.texto((w - Lienzo::ancho_de(&rep, 1)) / 2, yb, &rep, APAGADO, 1, w);
    // Con su vuelta, si la da: lo que va a durar de verdad.
    let total = r.actual.and_then(|a| r.dura(a));
    let tiempo = match total {
        Some(s) => format!("{} / {}", reloj(r.segundos()), reloj(s)),
        None => reloj(r.segundos()),
    };
    l.texto(w - m - Lienzo::ancho_de(&tiempo, 1), yb, &tiempo, CLARO, 1, w);
    l.caja(m, yb + 12, w - 2 * m, 4, BARRA);
    if let Some(s) = total {
        // Una cancion que da la vuelta pasa de lo que dice que dura: la
        // barra se queda llena.
        let parte = (r.segundos() / s.max(0.001)).clamp(0.0, 1.0);
        l.caja(m, yb + 12, ((w - 2 * m) as f64 * parte) as i32, 4, color);
    }
    // La onda de lo que suena.
    let (yo, alto) = (yb + 22, 44);
    l.caja(m, yo, w - 2 * m, alto, PANEL);
    if !iu.con_barras {
        l.caja(m, yo + alto / 2, w - 2 * m, 1, BARRA);
    }
    if iu.con_barras {
        // Las barras: de los graves a los agudos, verdes y con la punta
        // ambar cuando llegan arriba.
        let hueco = w - 2 * m - 8;
        let paso = hueco / espectro::BARRAS as i32;
        let x0 = m + 4 + (hueco - paso * espectro::BARRAS as i32) / 2;
        for (k, nivel) in iu.espectro.barras.iter().enumerate() {
            let alta = ((alto - 6) as f32 * nivel) as i32;
            let x = x0 + k as i32 * paso;
            l.caja(x, yo + alto - 3, paso - 2, 1, BARRA);
            if alta > 0 {
                l.caja(x, yo + alto - 3 - alta, paso - 2, alta, VERDE);
                if *nivel > 0.85 {
                    l.caja(x, yo + alto - 3 - alta, paso - 2, 2, AMBAR);
                }
            }
        }
    } else if !iu.onda.is_empty() && r.sonando() {
        let ancho = (w - 2 * m) as usize;
        let mut antes: Option<i32> = None;
        for x in 0..ancho {
            let muestra = iu.onda[x * iu.onda.len() / ancho] as i32;
            let y = yo + alto / 2 - muestra * (alto / 2 - 2) / 32768;
            // Se une con el punto anterior para que la linea no se rompa.
            let (de, a) = match antes {
                Some(p) => (p.min(y), p.max(y)),
                None => (y, y),
            };
            l.caja(m + x as i32, de, 1, a - de + 1, VERDE);
            antes = Some(y);
        }
    }
    // La lista.
    let ylista = yo + alto + 12;
    lista(l, ylista, h - 24, w, r.lista.len(), r.cursor, r.scroll, |l, i, x, y, elegida| {
        let e = &r.lista[i];
        let suena = r.actual == Some(i) && r.hay_cancion();
        let color = if e.fallo.is_some() {
            APAGADO
        } else if suena {
            VERDE
        } else {
            CLARO
        };
        let numero = format!("{:>3}", i + 1);
        l.texto(x, y, &numero, if suena { VERDE } else { APAGADO }, 1, w);
        if suena {
            icono(l, x + 30, y, &ICONO_NOTA, VERDE);
        }
        let dcha = match (&e.fallo, r.dura(i)) {
            (Some(_), _) => t(v, T::NoSeToca).to_string(),
            (_, Some(s)) => reloj(s),
            _ => String::new(),
        };
        let xd = w - 24 - Lienzo::ancho_de(&dcha, 1);
        l.texto(xd, y, &dcha, APAGADO, 1, w);
        if elegida {
            l.texto_rodante(x + 44, y, &e.nombre, color, 1, xd - 8, iu.ms);
        } else {
            l.texto(x + 44, y, &e.nombre, color, 1, xd - 8);
        }
    });
    pie(l, t(v, if iu.con_biblioteca { T::AyudaSonando } else { T::AyudaSonandoSola }));
}

/// La biblioteca como una rejilla de caratulas: cada carpeta, su imagen (o
/// el dibujo de una carpeta si no trae) y su nombre debajo.
fn pintar_rejilla(l: &mut Lienzo, hojeo: &Hojeo, iu: &Interfaz, y0: i32, y1: i32) {
    let w = l.ancho as i32;
    let (columnas, filas, x0) = rejilla(w, y0, y1);
    let filas_en_total = hojeo.items.len().div_ceil(columnas);
    let fila_del_cursor = hojeo.cursor / columnas;
    let primera = fila_del_cursor.saturating_sub(filas - 1).min(filas_en_total.saturating_sub(filas));
    for i in primera * columnas..hojeo.items.len().min((primera + filas) * columnas) {
        let it = &hojeo.items[i];
        let x = x0 + (i % columnas) as i32 * CASILLA_W;
        let y = y0 + (i / columnas - primera) as i32 * CASILLA_H;
        let elegida = i == hojeo.cursor;
        l.caja(x, y, LADO, LADO, PANEL);
        let imagen = if it.carpeta { iu.caratulas.de(&it.ruta) } else { Estado::Ninguna };
        match imagen {
            Estado::Lista(m) => l.imagen(x + (LADO - m.ancho as i32) / 2, y + (LADO - m.alto as i32) / 2, m.ancho, &m.px),
            // Sin imagen (o mientras llega): el dibujo de lo que es.
            otra => {
                let (dibujo, color) = if it.carpeta { (&ICONO_CARPETA, if matches!(otra, Estado::Pendiente) { APAGADO } else { AMBAR }) } else { (&ICONO_NOTA, VERDE) };
                icono_grande(l, x + (LADO - 48) / 2, y + (LADO - 48) / 2, dibujo, color, 6);
            }
        }
        if player::folders::fits(iu) {player::folders::tile(l,iu,it,x,y,elegida);} else if elegida {
            l.marco(x - 3, y - 3, LADO + 6, LADO + 6, 2, ACENTO);
            l.texto_rodante(x, y + LADO + 6, &it.nombre, CLARO, 1, x + LADO, iu.ms);
        } else {
            l.texto(x, y + LADO + 6, &it.nombre, GRIS, 1, x + LADO);
        }
    }

}

fn pintar_hojeo(l: &mut Lienzo, r: &Reproductor, iu: &Interfaz, explorando: bool) {
    let (w, h) = (l.ancho as i32, l.alto as i32);
    let v = iu.idioma;
    if player::folders::fits(iu){return player::folders::draw(l,r,iu,explorando);}
    let hojeo = if explorando { &iu.explorador } else { &iu.biblioteca };
    cabecera(l, t(v, if explorando { T::Explorador } else { T::Biblioteca }));
    // Donde se esta.
    let donde = match &hojeo.ruta {
        Some(p) => p.display().to_string(),
        None => String::new(),
    };
    l.texto(16, 38, &donde, ACENTO, 1, w - 16);
    // En la rejilla los nombres van cortos debajo de cada caratula: el de
    // la elegida se ensena entero aqui arriba, detras de donde se esta.
    if !explorando && iu.en_rejilla() {
        if let Some(it) = hojeo.elegido() {
            let x = (16 + Lienzo::ancho_de(&donde, 1) + if donde.is_empty() { 0 } else { 12 }).min(w / 2);
            l.caja(x - 6, 36, w - x + 6, 12, FONDO);
            l.texto_rodante(x, 38, &it.nombre, CLARO, 1, w - 16, iu.ms);
        }
    }
    if explorando {
        let aqui = format!("{} {}", hojeo.canciones, t(v, T::CancionesAqui));
        l.texto(16, 50, &aqui, if hojeo.canciones > 0 { VERDE } else { APAGADO }, 1, w - 16);
    }
    let hay_tira = !explorando && r.hay_cancion();
    let (y0, y1) = zona_de_hojeo(h, explorando, hay_tira);
    if hojeo.items.is_empty() {
        if !explorando && hojeo.ruta.is_none() {
            if !iu.skins.original() && w>=460 && h>=300 {
                player::inicio(l,iu);
                pie(l,t(v,T::AyudaMenu));
                return;
            }
            let a = t(v, T::SinCarpetas);
            l.texto((w - Lienzo::ancho_de(a, 2)) / 2, h / 2 - 24, a, CLARO, 2, w);
            let b = t(v, T::SinCarpetasComo);
            l.texto((w - Lienzo::ancho_de(b, 1)) / 2, h / 2 + 4, b, GRIS, 1, w);
        } else {
            let a = t(v, T::CarpetaVacia);
            l.texto((w - Lienzo::ancho_de(a, 1)) / 2, h / 2, a, GRIS, 1, w);
        }
    }
    if !explorando && iu.en_rejilla() {
        pintar_rejilla(l, hojeo, iu, y0, y1);
    } else {
        // Con las caratulas a la vista, la de la carpeta en la que se esta
        // va a la derecha de sus canciones.
        let mut ancho = w;
        if !explorando && iu.con_caratulas {
            if let Some(Estado::Lista(imagen)) = hojeo.ruta.as_ref().map(|p| iu.caratulas.de(p)) {
                ancho = w - LADO - 20;
                l.caja(ancho + 2, y0 - 5, LADO + 8, LADO + 8, PANEL);
                l.imagen(ancho + 6 + (LADO - imagen.ancho as i32) / 2, y0 - 1 + (LADO - imagen.alto as i32) / 2, imagen.ancho, &imagen.px);
            }
        }
        lista(l, y0, y1, ancho, hojeo.items.len(), hojeo.cursor, None, |l, i, x, y, elegida| {
            let it = &hojeo.items[i];
            let (dibujo, color_dibujo) = if it.subir {
                (&ICONO_SUBIR, GRIS)
            } else if it.carpeta {
                (&ICONO_CARPETA, AMBAR)
            } else {
                (&ICONO_NOTA, VERDE)
            };
            icono(l, x, y, dibujo, color_dibujo);
            let nombre = if it.subir { t(v, T::Subir) } else { it.nombre.as_str() };
            // En la lista de carpetas de musica se ensena tambien donde estan.
            let dcha = if !explorando && hojeo.ruta.is_none() { it.ruta.display().to_string() } else { String::new() };
            let xd = if dcha.is_empty() { ancho - 24 } else { (ancho - 24 - Lienzo::ancho_de(&dcha, 1)).max(ancho / 2) };
            if !dcha.is_empty() {
                l.texto(xd, y, &dcha, APAGADO, 1, ancho - 20);
            }
            if elegida {
                l.texto_rodante(x + 14, y, nombre, CLARO, 1, xd - 8, iu.ms);
            } else {
                l.texto(x + 14, y, nombre, GRIS, 1, xd - 8);
            }
        });
    }
    if hay_tira {
        tira_de_sonando(l, r, iu.ms);
    }
    pie(l, t(v, if explorando { T::AyudaExplorador } else { T::AyudaBiblioteca }));
}

fn texto_de_opcion(o: &OpcionMenu, iu: &Interfaz, r: &Reproductor) -> String {
    let v = iu.idioma;
    match o {
        OpcionMenu::Aleatorio=>match(v,r.shuffle.enabled){(Idioma::Es,false)=>"Random  ·  No",(Idioma::Es,true)=>"Random  ·  Sí",(Idioma::En,false)=>"Shuffle  ·  Off",_=>"Shuffle  ·  On"}.into(),
        OpcionMenu::ListaM3u=>if v==Idioma::Es{"Guardar lista M3U8"}else{"Save M3U8 playlist"}.into(),
        OpcionMenu::Biblioteca=>match (v,iu.antes_del_menu) {
            (Idioma::Es,Vista::Biblioteca)=>"Subir carpeta",
            (Idioma::Es,_)=>"Ir a biblioteca",
            (_,Vista::Biblioteca)=>"Parent folder",
            _=>"Go to library",
        }.into(),
        OpcionMenu::Destino=>if v==Idioma::Es{"Carpeta de salida…"}else{"Output folder…"}.into(),
        OpcionMenu::Predeterminada=>if v==Idioma::Es{"Usar output/"}else{"Use output/"}.into(),
        OpcionMenu::Preguntar=>match (v,iu.pregunta){
            (Idioma::Es,false)=>"Original · Conservar",(Idioma::Es,true)=>"Original · Preguntar",
            (_,false)=>"Original · Keep",_=>"Original · Ask"}.into(),
        OpcionMenu::Conservar=>if v==Idioma::Es{"Conservar original"}else{"Keep original"}.into(),
        OpcionMenu::Eliminar=>if v==Idioma::Es{"Eliminar definitivamente"}else{"Delete permanently"}.into(),
        OpcionMenu::Guardar(fmt,all)=>{
            let action=match (v,*all,iu.antes_del_menu){
                (Idioma::Es,false,_)=>"Convertir a",
                (Idioma::Es,true,Vista::Biblioteca)=>"Archivo completo",
                (Idioma::Es,true,_)=>"Lista completa",
                (_,false,_)=>"Convert to",
                (_,true,Vista::Biblioteca)=>"Entire file",
                _=>"Entire queue",
            };
            format!("{action}  {}",fmt.ext().to_uppercase())
        }
        OpcionMenu::Pantalla => match (v,iu.completa){
            (Idioma::Es,true)=>"Pantalla completa   ·   L3 / F11",
            (Idioma::Es,false)=>"Modo ventana   ·   L3 / F11",
            (Idioma::En,true)=>"Fullscreen   ·   L3 / F11",
            (Idioma::En,false)=>"Windowed   ·   L3 / F11",
        }.into(),
        OpcionMenu::Arranque => match (v, iu.inicio_player) {
            (Idioma::Es, true) => "< Arranque: Reproductor >",
            (Idioma::Es, false) => "< Arranque: Biblioteca >",
            (Idioma::En, true) => "< Startup: Player >",
            (Idioma::En, false) => "< Startup: Library >",
        }.into(),
        OpcionMenu::Skin => format!("< Skin: {} >", iu.skins.nombre()),
        OpcionMenu::Volver => t(v, T::MVolver).to_string(),
        OpcionMenu::Anadir => t(v, T::MAnadir).to_string(),
        OpcionMenu::Quitar(p) => format!("{} {}", t(v, T::MQuitar), p.display()),
        OpcionMenu::QuitarCual => t(v, T::MQuitarCual).to_string(),
        OpcionMenu::Vista => format!("{}: {}", t(v, T::MVista), t(v, if iu.con_caratulas { T::VistaCaratulas } else { T::VistaLista })),
        OpcionMenu::Volumen => format!("< {}: {}% >", t(v, T::MVolumen), iu.volumen),
        OpcionMenu::Igualar => format!("{}: {}", t(v, T::MIgualar), t(v, if iu.igualar { T::Si } else { T::RepNo })),
        OpcionMenu::Visual => format!("{}: {}", t(v,T::MVisual), t(v, if iu.con_barras { T::VisualBarras } else { T::VisualOnda })),
        OpcionMenu::Idioma => t(v, T::MIdioma).to_string(),
        OpcionMenu::Repetir => format!(
            "{}: {}",
            t(v, T::Repetir),
            t(v, match r.repetir {
                Repetir::No => T::RepNo,
                Repetir::Una => T::RepUna,
                Repetir::Todas => T::RepTodas,
            })
        ),
        OpcionMenu::Salir => t(v, T::MSalir).to_string(),
    }
}

fn pintar_menu(l: &mut Lienzo, r: &Reproductor, iu: &Interfaz) {
    let (w, h) = (l.ancho as i32, l.alto as i32);
    let v = iu.idioma;
    if w >= 550 && h >= 300 { return player::menu(l, r, iu); }
    cabecera(l, iu.seleccion.as_ref().map_or(t(v,T::Menu),|sel|sel.pista.nombre.as_str()));
    // Un panel en el centro, con las opciones.
    let filas = ((h - 56) / 20).max(1) as usize;
    let inicio = iu.cursor_menu.saturating_sub(filas - 1);
    let alto = iu.menu.len().min(filas) as i32 * 20 + 24;
    let (pw, py) = ((w - 80).min(460), (h - alto) / 2);
    let px = (w - pw) / 2;
    l.caja(px, py, pw, alto, PANEL);
    l.caja(px, py, pw, 2, ACENTO);
    for (i, o) in iu.menu.iter().enumerate().skip(inicio).take(filas) {
        let y = py + 16 + (i-inicio) as i32 * 20;
        let elegida = i == iu.cursor_menu;
        if elegida {
            l.caja(px + 8, y - 5, pw - 16, 18, BARRA);
            l.caja(px + 8, y - 5, 3, 18, ACENTO);
        }
        let texto = texto_de_opcion(o, iu, r);
        if elegida {
            l.texto_rodante(px + 22, y, &texto, CLARO, 1, px + pw - 12, iu.ms);
        } else {
            l.texto(px + 22, y, &texto, GRIS, 1, px + pw - 12);
        }
    }
    pie(l, t(v, T::AyudaMenu));
}

fn pintar(l: &mut Lienzo, r: &Reproductor, iu: &Interfaz) {
    l.limpiar(FONDO);
    match iu.vista {
        Vista::Sonando if !iu.skins.original() => player::pintar(l, r, iu),
        Vista::Sonando => pintar_sonando(l, r, iu),
        Vista::Biblioteca => pintar_hojeo(l, r, iu, false),
        Vista::Explorador => pintar_hojeo(l, r, iu, true),
        Vista::Menu => pintar_menu(l, r, iu),
    }
    player::mouse::draw(l,iu,r);
    // El aviso de volumen, encima de lo que haya, mientras se cambia.
    if iu.aviso_de_volumen.is_some() {
        let w = l.ancho as i32;
        let (ax, ay, aw) = (w - 156, 36, 144);
        l.caja(ax, ay, aw, 26, PANEL);
        l.marco(ax, ay, aw, 26, 1, ACENTO);
        let texto = format!("{} {}%", t(iu.idioma, T::Vol), iu.volumen);
        l.texto(ax + 8, ay + 5, &texto, CLARO, 1, w);
        l.caja(ax + 8, ay + 17, aw - 16, 4, BARRA);
        l.caja(ax + 8, ay + 17, (aw - 16) * iu.volumen as i32 / 100, 4, VERDE);
    }
}

// --- mando y teclado --------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Orden {
    Arriba,
    Abajo,
    Tocar,
    Pausa,
    Anterior,
    Siguiente,
    Repetir,
    Parar,
    Atras,
    Menu,
    Cerrar,
    /// La cruceta a los lados: en la rejilla y en el menu mueven o
    /// cambian; en lo demas hacen de «anterior» y «siguiente».
    Izquierda,
    Derecha,
    VolMas,
    VolMenos,
    Opciones,
    Pantalla,
}

const N_ORDENES: usize = 17;
const ORDENES: [Orden; N_ORDENES] = [
    Orden::Arriba,
    Orden::Abajo,
    Orden::Tocar,
    Orden::Pausa,
    Orden::Anterior,
    Orden::Siguiente,
    Orden::Repetir,
    Orden::Parar,
    Orden::Atras,
    Orden::Menu,
    Orden::Cerrar,
    Orden::Izquierda,
    Orden::Derecha,
    Orden::VolMas,
    Orden::VolMenos,
    Orden::Opciones,
    Orden::Pantalla,
];

/// Convierte lo que esta apretado en ordenes: una al apretar y, para andar
/// por las listas, mas si se deja apretado.
struct Entrada {
    antes: [bool; N_ORDENES],
    desde: [Option<Instant>; N_ORDENES],
    repetida: [Option<Instant>; N_ORDENES],
    /// Si la cruceta a los lados se repite al dejarla apretada (donde
    /// mueve o cambia un valor, no donde cambia de cancion).
    lados_repiten: bool,
    /// Si la cruceta a los lados da su orden al soltarla (y solo si se ha
    /// apretado un momento): donde dejarla apretada es otra cosa (avanzar
    /// deprisa por la cancion).
    lados_al_soltar: bool,
}

impl Entrada {
    fn nueva() -> Entrada {
        Entrada { antes: [false; N_ORDENES], desde: [None; N_ORDENES], repetida: [None; N_ORDENES], lados_repiten: false, lados_al_soltar: false }
    }

    fn ordenes(&mut self, ahora: [bool; N_ORDENES], t: Instant) -> Vec<Orden> {
        let mut v = Vec::new();
        for (i, orden) in ORDENES.iter().enumerate() {
            if self.lados_al_soltar && matches!(orden, Orden::Izquierda | Orden::Derecha) {
                if ahora[i] && !self.antes[i] {
                    self.desde[i] = Some(t);
                } else if !ahora[i] && self.antes[i] {
                    // Un toque corto es la orden; uno largo ya hizo lo suyo.
                    if self.desde[i].is_some_and(|d| t - d < TOQUE) {
                        v.push(*orden);
                    }
                    self.desde[i] = None;
                }
                self.antes[i] = ahora[i];
                continue;
            }
            if ahora[i] && !self.antes[i] {
                v.push(*orden);
                self.desde[i] = Some(t);
                self.repetida[i] = None;
            } else if ahora[i] && (matches!(orden, Orden::Arriba | Orden::Abajo | Orden::VolMas | Orden::VolMenos) || (self.lados_repiten && matches!(orden, Orden::Izquierda | Orden::Derecha))) {
                let apretada = self.desde[i].map(|d| t - d).unwrap_or_default();
                let ultima = self.repetida[i].map(|d| t - d).unwrap_or(Duration::MAX);
                if apretada > Duration::from_millis(400) && ultima > Duration::from_millis(60) {
                    v.push(*orden);
                    self.repetida[i] = Some(t);
                }
            }
            self.antes[i] = ahora[i];
        }
        v
    }
}

impl Entrada {
    /// Si esa orden lleva apretada mas de lo que dura un toque.
    fn mantenida(&self, orden: Orden, t: Instant) -> bool {
        let i = ORDENES.iter().position(|o| *o == orden).unwrap_or(0);
        self.antes[i] && self.desde[i].is_some_and(|d| t - d >= TOQUE)
    }
}

/// Lo mas que dura un toque: mas que eso es dejar apretado.
const TOQUE: Duration = Duration::from_millis(350);
/// Cuantas veces mas deprisa va la cancion al avanzar deprisa.
const VELOCIDAD_RAPIDA: u32 = 4;

/// Lo que esta apretado ahora mismo, entre el teclado y el mando.
fn apretado(sdl: &Sdl3, mando: *mut SDL_Gamepad, eq_key: &mut bool) -> [bool; N_ORDENES] {
    let mut n = 0;
    let teclas = unsafe { (sdl.SDL_GetKeyboardState)(&mut n) };
    let tecla = |codigo: usize| !teclas.is_null() && codigo < n as usize && unsafe { *teclas.add(codigo) };
    let boton = |b| !mando.is_null() && unsafe { (sdl.SDL_GetGamepadButton)(mando, b) };
    let eje = |e| if mando.is_null() { 0 } else { unsafe { (sdl.SDL_GetGamepadAxis)(mando, e) } };
    *eq_key = tecla(8) || boton(SDL_GAMEPAD_BUTTON_RIGHT_STICK);
    [
        tecla(SCANCODE_UP) || boton(SDL_GAMEPAD_BUTTON_DPAD_UP) || eje(SDL_GAMEPAD_AXIS_LEFTY) < -16000,
        tecla(SCANCODE_DOWN) || boton(SDL_GAMEPAD_BUTTON_DPAD_DOWN) || eje(SDL_GAMEPAD_AXIS_LEFTY) > 16000,
        tecla(SCANCODE_RETURN) || boton(SDL_GAMEPAD_BUTTON_SOUTH),
        tecla(SCANCODE_SPACE) || boton(SDL_GAMEPAD_BUTTON_WEST),
        tecla(SCANCODE_PAGEUP) || boton(SDL_GAMEPAD_BUTTON_LEFT_SHOULDER),
        tecla(SCANCODE_PAGEDOWN) || boton(SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER),
        tecla(SCANCODE_R) || boton(SDL_GAMEPAD_BUTTON_NORTH),
        tecla(SCANCODE_S) || boton(SDL_GAMEPAD_BUTTON_BACK),
        tecla(SCANCODE_ESCAPE),
        tecla(SCANCODE_M) || tecla(SCANCODE_TAB) || boton(SDL_GAMEPAD_BUTTON_START),
        tecla(SCANCODE_Q),
        tecla(SCANCODE_LEFT) || boton(SDL_GAMEPAD_BUTTON_DPAD_LEFT) || eje(SDL_GAMEPAD_AXIS_LEFTX) < -16000,
        tecla(SCANCODE_RIGHT) || boton(SDL_GAMEPAD_BUTTON_DPAD_RIGHT) || eje(SDL_GAMEPAD_AXIS_LEFTX) > 16000,
        // El volumen: R2 sube y L2 baja, o la palanca derecha.
        tecla(SCANCODE_EQUALS) || tecla(SCANCODE_KP_PLUS) || eje(SDL_GAMEPAD_AXIS_RIGHT_TRIGGER) > 16000 || eje(SDL_GAMEPAD_AXIS_RIGHTY) < -16000,
        tecla(SCANCODE_MINUS) || tecla(SCANCODE_KP_MINUS) || eje(SDL_GAMEPAD_AXIS_LEFT_TRIGGER) > 16000 || eje(SDL_GAMEPAD_AXIS_RIGHTY) > 16000,
        boton(SDL_GAMEPAD_BUTTON_EAST),
        boton(SDL_GAMEPAD_BUTTON_LEFT_STICK),
    ]
}

/// Busca un mando y lo abre. Devuelve nulo si no hay ninguno.
fn abrir_mando(sdl: &Sdl3) -> *mut SDL_Gamepad {
    unsafe {
        let mut n = 0;
        let ids = (sdl.SDL_GetGamepads)(&mut n);
        if ids.is_null() {
            return std::ptr::null_mut();
        }
        let mut mando = std::ptr::null_mut();
        for i in 0..n.max(0) as usize {
            let id = *ids.add(i);
            mando = (sdl.SDL_OpenGamepad)(id);
            if !mando.is_null() {
                let p = (sdl.SDL_GetGamepadName)(mando);
                let nombre = if p.is_null() { "(sin nombre)".into() } else { std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned() };
                info!("mando", "mando abierto: '{nombre}' (id {id}, {} conectado(s))", n);
                break;
            }
            warn!("mando", "el mando {id} no se deja abrir: {}", sdl.error());
        }
        (sdl.SDL_free)(ids as *mut c_void);
        mando
    }
}

// --- el programa en pantalla ------------------------------------------------

/// Lo que se tiene encolado en la tarjeta de sonido: una decima de segundo.
/// Bastante para que una vuelta lenta no corte el sonido, y poco para que la
/// pausa y los cambios de cancion se noten al momento.
const COLA_BYTES: i32 = (HZ as i32 / 10) * 4;
const BLOQUE_PARES: usize = 1024;
/// Lo que se salta con izquierda y derecha en una lista larga.
const PAGINA: i64 = 8;

/// Las carpetas de musica: las elegidas y, si existe, `music/` junto al
/// programa (para llevarselo todo en una carpeta).
fn raices_de(ajustes: &Ajustes, raiz: &Path) -> Vec<PathBuf> {
    let mut v = ajustes.musica.clone();
    let lists=raiz.join("Listas");
    if lists.is_dir()&&!v.contains(&lists){v.push(lists);}
    let junto = raiz.join("music");
    if junto.is_dir() && !v.contains(&junto) {
        v.insert(0, junto);
    }
    v
}

/// Lo que hace una orden del menu o de las listas y que el bucle tiene que
/// rematar (porque toca el sonido o cierra).
enum Efecto {
    Nada,
    /// Poner esta lista y empezar por la entrada cuya ruta se da (o por la
    /// primera).
    Tocar(Vec<PathBuf>, Option<PathBuf>),
    Salir,
}

impl Interfaz {
    fn opciones_pista(&mut self, r:&Reproductor) -> bool {
        let (pista, archivo) = match self.vista {
            Vista::Sonando => {
                let Some(e)=r.lista.get(r.cursor) else {return false};
                (e.clone(),None)
            }
            Vista::Biblioteca => {
                let Some(it)=self.biblioteca.elegido() else {return false};
                if it.carpeta || playlist::is_list(&it.ruta) {return false}
                let pistas=lista::hacer(std::slice::from_ref(&it.ruta));
                let Some(e)=pistas.first() else{return false};
                (e.clone(),Some(pistas))
            }
            _=>return false,
        };
        let es=self.idioma==Idioma::Es;
        if self.export.busy() || pista.fallo.is_some(){
            let msg=if self.export.busy(){
                if es {"Conversión en curso"} else {"Conversion in progress"}
            }else if es {"No se puede convertir esta pista"} else {"Cannot convert this track"};
            self.list_notice=Some((Instant::now()+Duration::from_secs(3),msg.into()));
            return true
        }
        let sel=export::Seleccion{pista,archivo};
        self.menu.clear();
        self.pregunta=false;
        self.menu.push(OpcionMenu::Destino);
        if self.destino.is_some(){ self.menu.push(OpcionMenu::Predeterminada); }
        if export::independent(&sel.pista){self.menu.push(OpcionMenu::Preguntar);}
        for all in [false,true] {
            if all && sel.total(r)<2 {continue}
            for fmt in [Format::Mp3,Format::Ogg,Format::Flac]{
                self.menu.push(OpcionMenu::Guardar(fmt,all));
            }
        }
        if self.vista==Vista::Sonando || !self.biblioteca.pila.is_empty(){
            self.menu.push(OpcionMenu::Biblioteca);
        }
        self.menu.push(OpcionMenu::Volver);
        info!("menu","Opciones de pista: {} {:?}",sel.pista.ruta.display(),sel.pista.sub);
        self.seleccion=Some(sel);
        self.antes_del_menu=self.vista;
        self.vista=Vista::Menu;
        self.cursor_menu=0;
        true
    }

    fn abrir_menu(&mut self, raices_elegidas: &[PathBuf]) {
        self.seleccion=None;
        self.antes_del_menu = self.vista;
        let mut m = vec![OpcionMenu::Volver, OpcionMenu::Anadir];
        // Con el cursor sobre una carpeta de musica de las elegidas, se
        // puede quitar esa directamente; si no, se elige cual de una lista.
        let sobre_una = Some(self.vista == Vista::Biblioteca && self.biblioteca.ruta.is_none()).filter(|v| *v).and_then(|_| self.biblioteca.elegido()).filter(|it| raices_elegidas.contains(&it.ruta));
        match sobre_una {
            Some(it) => m.push(OpcionMenu::Quitar(it.ruta.clone())),
            None if !raices_elegidas.is_empty() => m.push(OpcionMenu::QuitarCual),
            None => {}
        }
        m.extend([OpcionMenu::Vista, OpcionMenu::Volumen, OpcionMenu::Igualar, OpcionMenu::Visual, OpcionMenu::Repetir, OpcionMenu::Idioma, OpcionMenu::Skin, OpcionMenu::Arranque, OpcionMenu::Pantalla, OpcionMenu::Salir]);
        if self.vista==Vista::Sonando{m.insert(2,OpcionMenu::Aleatorio);m.insert(3,OpcionMenu::ListaM3u);}
        self.menu = m;
        self.cursor_menu = 0;
        self.vista = Vista::Menu;
    }

    fn abrir_explorador(&mut self, ajustes: &Ajustes) {
        // Se empieza donde se dejo la ultima vez (al anadir una carpeta, en
        // la que la contiene, que es donde suelen estar las demas); la
        // primera vez, por la carpeta del usuario.
        let casa = std::env::var("HOME").ok().map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(|| PathBuf::from("/"));
        let inicio = ajustes.explorar.clone().filter(|p| p.is_dir()).unwrap_or(casa);
        self.explorador = Hojeo::nuevo();
        self.explorador.ruta = Some(inicio);
        self.explorador.ver_explorador();
        // Con el cursor en la ultima que se anadio, si esta ahi.
        if let Some(ultima) = ajustes.musica.last() {
            if let Some(i) = self.explorador.items.iter().position(|it| !it.subir && it.ruta == *ultima) {
                self.explorador.cursor = i;
            }
        }
        self.vista = Vista::Explorador;
        info!("hojeo", "explorador abierto en '{}'", self.explorador.ruta.as_ref().map(|p| p.display().to_string()).unwrap_or_default());
    }

    /// Lo que hace una orden en la pantalla en la que se esta (menos en
    /// «sonando», que es cosa del reproductor).
    fn orden(&mut self, orden: Orden, ajustes: &mut Ajustes, raiz: &Path, r: &mut Reproductor) -> Efecto {
        let en_rejilla = self.vista == Vista::Biblioteca && self.en_rejilla();
        // La cruceta a los lados solo es cosa suya en la rejilla y en el
        // menu; en lo demas pasa pagina, como L1 y R1.
        let orden = match orden {
            Orden::Izquierda if !en_rejilla && self.vista != Vista::Menu => Orden::Anterior,
            Orden::Derecha if !en_rejilla && self.vista != Vista::Menu => Orden::Siguiente,
            o => o,
        };
        match self.vista {
            Vista::Biblioteca => {
                let raices = raices_de(ajustes, raiz);
                // En la rejilla, arriba y abajo cambian de fila y la pagina
                // es lo que se ve.
                let (fila, pagina) = if en_rejilla {
                    let (y0,y1)=if player::folders::fits(self){player::folders::limits(self,r)}
                        else {zona_de_hojeo(self.tam.1,false,r.hay_cancion())};
                    let (columnas, filas, _) = rejilla(self.tam.0, y0, y1);
                    (columnas as i64, (columnas * filas) as i64)
                } else {
                    (1, PAGINA)
                };
                match orden {
                    Orden::Arriba => self.biblioteca.mover(-fila),
                    Orden::Abajo => self.biblioteca.mover(fila),
                    Orden::Izquierda => self.biblioteca.mover(-1),
                    Orden::Derecha => self.biblioteca.mover(1),
                    Orden::Anterior => self.biblioteca.mover(-pagina),
                    Orden::Siguiente => self.biblioteca.mover(pagina),
                    Orden::Tocar => match self.biblioteca.elegido() {
                        None if self.biblioteca.ruta.is_none() => self.abrir_explorador(ajustes),
                        None => {}
                        Some(it) if it.carpeta => {
                            let destino = it.ruta.clone();
                            self.biblioteca.pila.push((self.biblioteca.ruta.take(), self.biblioteca.cursor));
                            self.biblioteca.ruta = Some(destino);
                            self.biblioteca.cursor = 0;
                            self.biblioteca.ver_biblioteca(&raices);
                        }
                        Some(it) if playlist::is_list(&it.ruta)=>return Efecto::Tocar(vec![it.ruta.clone()],None),
                        Some(it) => {
                            // Una cancion: suena la carpeta entera, desde ella.
                            let carpeta = it.ruta.parent().map(Path::to_path_buf).unwrap_or_default();
                            return Efecto::Tocar(vec![carpeta], Some(it.ruta.clone()));
                        }
                    },
                    Orden::Pausa => {
                        if let Some(it) = self.biblioteca.elegido() {
                            return Efecto::Tocar(vec![it.ruta.clone()], None);
                        }
                    }
                    Orden::Repetir => {
                        self.vista = Vista::Sonando;
                    }
                    Orden::Atras => {
                        if let Some((ruta, cursor)) = self.biblioteca.pila.pop() {
                            self.biblioteca.ruta = ruta;
                            self.biblioteca.cursor = cursor;
                            self.biblioteca.ver_biblioteca(&raices);
                        }
                    }
                    Orden::Menu => self.abrir_menu(&ajustes.musica),
                    _ => {}
                }
            }
            Vista::Explorador => match orden {
                Orden::Arriba => self.explorador.mover(-1),
                Orden::Abajo => self.explorador.mover(1),
                Orden::Anterior => self.explorador.mover(-PAGINA),
                Orden::Siguiente => self.explorador.mover(PAGINA),
                Orden::Tocar => {
                    if let Some(it) = self.explorador.elegido() {
                        self.explorador.ruta = Some(it.ruta.clone());
                        self.explorador.cursor = 0;
                        self.explorador.ver_explorador();
                    }
                }
                Orden::Pausa | Orden::Repetir => {
                    if let Some(elegida) = self.explorador.ruta.clone() {
                        if self.seleccion.is_some(){
                            if elegida.to_str().is_some_and(|s|s.trim()==s && !s.contains(['\n','\r'])) && elegida.is_dir(){
                                self.destino=Some(elegida);
                                ajustes.destino=self.destino.clone();
                                ajustes.cambiado=true;
                                if !self.menu.contains(&OpcionMenu::Predeterminada){self.menu.insert(1,OpcionMenu::Predeterminada);}
                                self.vista=Vista::Menu;
                            }else{
                                self.list_notice=Some((Instant::now()+Duration::from_secs(3),if self.idioma==Idioma::Es{"Ruta no válida"}else{"Invalid path"}.into()));
                            }
                            return Efecto::Nada
                        }
                        if ajustes.musica.contains(&elegida) {
                            info!("hojeo", "'{}' ya estaba en la biblioteca", elegida.display());
                        } else {
                            info!("hojeo", "carpeta de musica anadida: '{}' ({} cancion(es) a la vista)", elegida.display(), self.explorador.canciones);
                            ajustes.musica.push(elegida.clone());
                        }
                        // La proxima vez se empieza por donde esta esta.
                        ajustes.explorar = Some(elegida.parent().map(Path::to_path_buf).unwrap_or(elegida));
                        ajustes.cambiado = true;
                        self.biblioteca = Hojeo::nuevo();
                        self.biblioteca.ver_biblioteca(&raices_de(ajustes, raiz));
                        self.biblioteca.cursor = self.biblioteca.items.len().saturating_sub(1);
                        self.con_biblioteca = true;
                        self.vista = Vista::Biblioteca;
                    }
                }
                Orden::Atras | Orden::Menu => {
                    if self.seleccion.is_some(){ self.vista=Vista::Menu;return Efecto::Nada }
                    // Aunque no se elija nada, se recuerda donde se estaba.
                    if self.explorador.ruta.is_some() && ajustes.explorar != self.explorador.ruta {
                        ajustes.explorar = self.explorador.ruta.clone();
                        ajustes.cambiado = true;
                    }
                    self.vista = Vista::Biblioteca;
                }
                _ => {}
            },
            Vista::Menu => match orden {
                Orden::Arriba => self.cursor_menu = self.cursor_menu.saturating_sub(1),
                Orden::Abajo => self.cursor_menu = (self.cursor_menu + 1).min(self.menu.len().saturating_sub(1)),
                Orden::Atras | Orden::Menu => self.vista = self.antes_del_menu,
                Orden::Tocar | Orden::Izquierda | Orden::Derecha => {
                    // A elige; los lados cambian el valor de las opciones
                    // que lo tienen (y no hacen nada en las demas).
                    let lado = match orden {
                        Orden::Izquierda => -1,
                        Orden::Derecha => 1,
                        _ => 0,
                    };
                    match self.menu.get(self.cursor_menu).cloned() {
                        Some(OpcionMenu::Aleatorio)=>ajustes.toggle_shuffle(r),
                        Some(OpcionMenu::ListaM3u)=>{
                            if lado==0{
                                let es=self.idioma==Idioma::Es;
                                let msg=match playlist::save(raiz,r){
                                    Ok(path)=>{
                                        self.biblioteca.ver_biblioteca(&raices_de(ajustes,raiz));
                                        let name=path.file_name().unwrap_or_default().to_string_lossy();
                                        info!("m3u","{}",path.display());
                                        format!("{} · Listas/{name}",if es{"Guardada"}else{"Saved"})
                                    }
                                    Err(e)=>{warn!("m3u","{e}");if es{"No se pudo guardar la lista"}else{"Could not save playlist"}.into()}
                                };
                                self.list_notice=Some((Instant::now()+Duration::from_secs(5),msg));
                                self.vista=self.antes_del_menu;
                            }
                        }
                        Some(OpcionMenu::Destino)=>if lado==0{
                            self.abrir_explorador(ajustes);
                            if let Some(d)=self.destino.clone().filter(|p|p.is_dir()){
                                self.explorador.ruta=Some(d);
                                self.explorador.cursor=0;
                                self.explorador.ver_explorador();
                            }
                        },
                        Some(OpcionMenu::Predeterminada)=>if lado==0{
                            self.destino=None;ajustes.destino=None;ajustes.cambiado=true;
                            self.menu.remove(self.cursor_menu);self.cursor_menu=0;
                        },
                        Some(OpcionMenu::Preguntar)=>self.pregunta=!self.pregunta,
                        Some(OpcionMenu::Conservar)=>if lado==0{self.export.confirm=None;self.vista=self.antes_del_menu;},
                        Some(OpcionMenu::Eliminar)=>if lado==0{
                            if let Some(c)=self.export.confirm.take(){
                                let replacement=lista::hacer(std::slice::from_ref(&c.dst)).into_iter().next().filter(|e|e.fallo.is_none());
                                let ok=if let Some(new)=replacement.filter(|_|c.remove()){
                                    for e in &mut r.lista{if e.ruta==c.src{*e=new.clone();}}
                                    self.biblioteca.ver_biblioteca(&raices_de(ajustes,raiz));
                                    true
                                }else{false};
                                let msg=match (self.idioma,ok){
                                  (Idioma::Es,true)=>"Original eliminado",(Idioma::Es,false)=>"No se pudo eliminar · Original conservado",
                                  (_,true)=>"Original deleted",_=>"Could not delete · Original kept"};
                                self.list_notice=Some((Instant::now()+Duration::from_secs(5),msg.into()));
                            }
                            self.vista=self.antes_del_menu;
                        },
                        Some(OpcionMenu::Guardar(f,all)) if lado==0=>{
                            if let Some(sel)=self.seleccion.take(){
                                let dir=self.destino.clone().unwrap_or_else(||raiz.join("output"));
                                self.export.start(sel.jobs(r,all),&dir,self.pregunta && !all,f,all,self.idioma==Idioma::Es);
                            }
                            self.vista=self.antes_del_menu;
                        }
                        Some(OpcionMenu::Guardar(..))=>{}
                        Some(OpcionMenu::Biblioteca) if lado==0=>{
                            self.con_biblioteca=true;
                            self.vista=Vista::Biblioteca;
                            if self.antes_del_menu==Vista::Biblioteca{
                                return self.orden(Orden::Atras,ajustes,raiz,r);
                            }
                        }
                        Some(OpcionMenu::Biblioteca)=>{}
                        Some(OpcionMenu::Volumen) => {
                            if lado != 0 {
                                self.cambiar_volumen(ajustes, lado * 5, Instant::now());
                                // En el menu ya se ve: no hace falta el aviso.
                                self.aviso_de_volumen = None;
                            }
                        }
                        Some(OpcionMenu::Vista) => {
                            self.con_caratulas = !self.con_caratulas;
                            // Por si desde la ultima vez hay imagenes nuevas.
                            self.caratulas.olvidar();
                            ajustes.caratulas = self.con_caratulas;
                            ajustes.cambiado = true;
                            info!("wtune", "vista de las carpetas: {}", if self.con_caratulas { "con caratulas" } else { "lista" });
                        }
                        Some(OpcionMenu::Igualar) => {
                            self.igualar = !self.igualar;
                            ajustes.igualar = self.igualar;
                            ajustes.cambiado = true;
                            info!("volumen", "igualar el volumen de las canciones: {}", if self.igualar { "si" } else { "no" });
                        }
                        Some(OpcionMenu::Visual) => {
                            self.con_barras = !self.con_barras;
                            ajustes.barras = self.con_barras;
                            ajustes.cambiado = true;
                            info!("wtune", "mientras suena se ven: {}", if self.con_barras { "las barras del ecualizador" } else { "la onda" });
                        }
                        Some(OpcionMenu::Pantalla) => self.completa=!self.completa,
                        Some(OpcionMenu::Arranque) => {
                            ajustes.player = !ajustes.player;
                            self.inicio_player = ajustes.player;
                            ajustes.cambiado = true;
                        }
                        Some(OpcionMenu::Skin) => {
                            self.skins.cambiar(lado);
                            ajustes.skin = self.skins.nombre().to_string();
                            ajustes.cambiado = true;
                        }
                        Some(OpcionMenu::Idioma) => {
                            self.idioma = if self.idioma == Idioma::Es { Idioma::En } else { Idioma::Es };
                            ajustes.idioma = if self.idioma == Idioma::Es { "es".into() } else { "en".into() };
                            ajustes.cambiado = true;
                            info!("wtune", "idioma de la pantalla: {:?}", self.idioma);
                        }
                        Some(OpcionMenu::Repetir) => {
                            r.repetir = r.repetir.siguiente();
                            ajustes.repetir = r.repetir;
                            ajustes.cambiado = true;
                            info!("toca", "repetir: {}", r.repetir.nombre());
                        }
                        _ if lado != 0 => {}
                        Some(OpcionMenu::Volver) | None => self.vista = self.antes_del_menu,
                        Some(OpcionMenu::Anadir) => self.abrir_explorador(ajustes),
                        Some(OpcionMenu::QuitarCual) => {
                            // El menu pasa a ser la lista de las carpetas.
                            let mut m = vec![OpcionMenu::Volver];
                            m.extend(ajustes.musica.iter().cloned().map(OpcionMenu::Quitar));
                            self.menu = m;
                            self.cursor_menu = 1;
                        }
                        Some(OpcionMenu::Quitar(p)) => {
                            info!("hojeo", "carpeta de musica quitada de la biblioteca: '{}' (en el disco no se toca)", p.display());
                            ajustes.musica.retain(|m| *m != p);
                            ajustes.cambiado = true;
                            // Se vuelve a la lista de carpetas de musica.
                            self.biblioteca = Hojeo::nuevo();
                            self.biblioteca.ver_biblioteca(&raices_de(ajustes, raiz));
                            self.vista = Vista::Biblioteca;
                        }
                        Some(OpcionMenu::Salir) => return Efecto::Salir,
                    }
                }
                _ => {}
            },
            Vista::Sonando => {}
        }
        Efecto::Nada
    }
}

fn reproducir(o: &Opciones, raiz: &Path, ajustes: &mut Ajustes) -> Result<(), String> {
    let idioma = Idioma::de(o.idioma.as_deref().unwrap_or(&ajustes.idioma));
    info!("wtune", "idioma de la pantalla: {idioma:?}");
    // Los pedidos explícitos de WStation y de la línea de comandos siguen
    // arrancando con sonido. Los accesos sin rutas solo eligen la pantalla.
    let solo = o.pedidos.is_empty();
    let directo = solo && o.player.unwrap_or(ajustes.player);
    let music = raiz.join("music");
    let rutas = if directo && music.is_dir() {
        std::slice::from_ref(&music)
    } else {
        o.pedidos.as_slice()
    };
    let mut r = Reproductor::nuevo(lista::hacer(rutas), ajustes.repetir);
    let buenas = r.lista.iter().filter(|e| e.fallo.is_none()).count();
    info!("wtune", "lista hecha: {} entrada(s), {} que se pueden tocar", r.lista.len(), buenas);
    if directo {
        if let Some(i) = r.lista.iter().position(|e| e.fallo.is_none()) {
            r.cursor = i;
            r.actual = Some(i);
        }
    }
    r.set_shuffle(ajustes.shuffle);
    let vista = if solo && !directo { Vista::Biblioteca } else { Vista::Sonando };
    info!("wtune", "vista inicial: {vista:?}");
    let raices = raices_de(ajustes, raiz);
    info!("wtune", "biblioteca: {} carpeta(s) de musica: {:?}", raices.len(), raices);
    let mut filtros=eq::Filtros::default();
    let mut iu = Interfaz {
        destino:ajustes.destino.clone(),pregunta:false,export:export::Job::default(),seleccion:None,list_notice:None,
        completa:ajustes.pantalla_completa && !o.ventana, drops:desktop::Drops::default(),
        drag_bar:None, wheel_rest:0., eq: ajustes.eq, eq_focus: None, eq_drag: None,
        skins: skins::Catalogo::nuevo(raiz, &ajustes.skin),
        idioma,
        vista,
        inicio_player: ajustes.player,
        antes_del_menu: Vista::Biblioteca,
        biblioteca: Hojeo::nuevo(),
        explorador: Hojeo::nuevo(),
        menu: Vec::new(),
        cursor_menu: 0,
        con_biblioteca: solo,
        vu: [0.;2],
        onda: Vec::new(),
        espectro: espectro::Espectro::nuevo(),
        con_barras: ajustes.barras,
        recientes: Vec::new(),
        rapido: false,
        caratulas: Caratulas::nuevas(),
        con_caratulas: ajustes.caratulas,
        volumen: ajustes.volumen,
        igualar: ajustes.igualar,
        subida: 1.0,
        aviso_de_volumen: None,
        tam: (640, 360),
        detalle: 1,
        quieta_desde: Instant::now(),
        ms: 0,
    };
    // El que mide las canciones para igualar su volumen, y lo ultimo por lo
    // que pasa el sonido antes de la tarjeta.
    let igualador = volumen::Igualador::nuevo();
    let mut salida = volumen::Salida::default();
    let mut suena: Option<volumen::Clave> = None;
    let mut cambio_de_cancion = Instant::now();
    let mut esperaba = false;
    let mut pedidas: Vec<volumen::Clave> = Vec::new();
    info!("volumen", "volumen {} %, igualar las canciones bajas: {}", iu.volumen, if iu.igualar { "si" } else { "no" });
    iu.biblioteca.ver_biblioteca(&raices);

    let sdl = Sdl3::cargar(&crate::raiz())?;
    unsafe {
        if !(sdl.SDL_Init)(SDL_INIT_VIDEO | SDL_INIT_AUDIO | SDL_INIT_GAMEPAD | SDL_INIT_EVENTS) {
            return Err(format!("SDL no arranca: {}", sdl.error()));
        }
        // Los mapeos de mandos de la comunidad, si estan junto al programa.
        if let Some(anadir) = sdl.SDL_AddGamepadMappingsFromFile {
            let fichero = raiz.join("data").join("gamecontrollerdb.txt");
            if fichero.is_file() {
                let n = anadir(Sdl3::nombre_c(&fichero.to_string_lossy()).as_ptr());
                info!("mando", "mapeos de '{}': {n}", fichero.display());
            }
        }
        let mut completa = iu.completa;
        let banderas = SDL_WINDOW_RESIZABLE | if completa {SDL_WINDOW_FULLSCREEN} else {0};
        let titulo = Sdl3::nombre_c(NOMBRE);
        let ventana = (sdl.SDL_CreateWindow)(titulo.as_ptr(), 1100, 660, banderas);
        if ventana.is_null() {
            return Err(format!("no se puede crear la ventana: {}", sdl.error()));
        }
        (sdl.SDL_SetWindowMinimumSize)(ventana,550,320);
        let render = (sdl.SDL_CreateRenderer)(ventana, std::ptr::null());
        if render.is_null() {
            return Err(format!("no se puede crear el render: {}", sdl.error()));
        }
        let p = (sdl.SDL_GetRendererName)(render);
        let nombre_render = if p.is_null() { "?".into() } else { std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned() };
        // Sin esperar al refresco: quien marca el paso es el sonido, y una
        // vuelta parada esperando a la pantalla es sonido que no se encola.
        (sdl.SDL_SetRenderVSync)(render, 0);
        info!("video", "ventana {} y render '{nombre_render}'", if completa { "a pantalla completa" } else { "en ventana" });

        let spec = SDL_AudioSpec { format: SDL_AUDIO_S16, channels: 2, freq: HZ as i32 };
        let flujo = (sdl.SDL_OpenAudioDeviceStream)(SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK, &spec, std::ptr::null(), std::ptr::null_mut());
        if flujo.is_null() {
            // Sin sonido no hay reproductor: se dice y se sale.
            return Err(format!("no se puede abrir el sonido: {}", sdl.error()));
        }
        (sdl.SDL_ResumeAudioStreamDevice)(flujo);
        info!("audio", "sonido abierto: 16 bits, estereo, {HZ} Hz, cola de {} ms", COLA_BYTES / 4 * 1000 / HZ as i32);

        let mut mando = abrir_mando(&sdl);
        if mando.is_null() {
            info!("mando", "no hay ningun mando conectado: se sigue con el teclado y se vuelve a mirar cada segundo");
        }
        let mut entrada = Entrada::nueva();
        // Lo que estuviera apretado al abrir (la A con la que se lanzo desde
        // otro programa) no cuenta como una orden.
        let mut eq_antes = false;
        entrada.antes = apretado(&sdl, mando, &mut eq_antes);

        if !solo { r.empezar(); }
        let mut lienzo = Lienzo::nuevo(1, 1);
        let mut pixels_hd = Vec::new();
        let mut textura: *mut SDL_Texture = std::ptr::null_mut();
        let mut tam_ventana = (0, 0);
        let mut escala = 1;
        let mut bloque = vec![0i16; BLOQUE_PARES * 2];
        let mut ultimo_pintado: Option<Instant> = None;
        let mut ultimo_mando = Instant::now();
        let mut sucio = true;
        let mut secos = 0u32;
        let mut mouse_next:Option<Instant>=None;
        let mut fast_track=None;
        let mut confirm_since=None;
        let mut vueltas = 0u64;
        let mut peor_vuelta = Duration::ZERO;
        let mut pintados = 0u64;
        let empezado = Instant::now();
        let mut seguir = true;

        while seguir {
            let t0 = Instant::now();
            if iu.list_notice.as_ref().is_some_and(|(t,_)|*t<=t0){iu.list_notice=None;sucio=true;}
            if iu.export.poll(t0){sucio=true;}
            if !iu.export.busy() && iu.export.confirm.is_some() && matches!(iu.vista,Vista::Sonando|Vista::Biblioteca) && iu.eq_focus.is_none(){
                iu.antes_del_menu=iu.vista;
                iu.vista=Vista::Menu;
                confirm_since=Some(t0);
                iu.menu=vec![OpcionMenu::Conservar,OpcionMenu::Eliminar];
                iu.cursor_menu=0;
                sucio=true;
            }
            vueltas += 1;
            let mut ev = SDL_Event::default();
            let mut click = None;
            while (sdl.SDL_PollEvent)(&mut ev) {
                match ev.event_type() {
                    SDL_EVENT_KEY_DOWN if ev.0[37]==0 && u32::from_ne_bytes(ev.0[24..28].try_into().unwrap())==68 => {
                        iu.completa=!iu.completa;
                        sucio=true;
                    }
                    SDL_EVENT_DROP_BEGIN=>{iu.drops.begin();sucio=true;}
                    SDL_EVENT_DROP_FILE=>{
                        if let Some(p)=ev.drop_file(){iu.drops.push(p);}
                        if !iu.drops.hovering {iu.drops.finish();}
                        sucio=true;
                    }
                    SDL_EVENT_DROP_COMPLETE=>{iu.drops.finish();sucio=true;}
                    SDL_EVENT_MOUSE_WHEEL=>{
                        let mut dy=f32::from_ne_bytes(ev.0[28..32].try_into().unwrap());
                        if u32::from_ne_bytes(ev.0[32..36].try_into().unwrap())==1{dy= -dy;}
                        if iu.vista==Vista::Sonando{player::mouse::wheel(&mut iu,&mut r,dy);sucio=true;}else if dy!=0.{click=Some(if dy>0.{Orden::Arriba}else{Orden::Abajo});}
                    }
                    // SDL_MouseButtonEvent, cabecera SDL3 de 16 bytes.
                    0x401 if tam_ventana.0 > 0 => {
                        let coord = |off: usize, total: i32, size: i32| {
                            let p = f32::from_ne_bytes(ev.0[off..off+4].try_into().unwrap());
                            ((p - ((total - size * escala) / 2) as f32) / escala as f32).floor() as i32
                        };
                        let x = coord(28, tam_ventana.0, iu.tam.0);
                        let y = coord(32, tam_ventana.1, iu.tam.1);
                        click = player::click(&mut iu, &mut r, ajustes, x, y, ev.0[24]);
                        if ev.0[24]==1 && iu.vista==Vista::Sonando && click==Some(Orden::Siguiente) && r.sonando(){
                            mouse_next=Some(t0);click=None;
                        }
                        sucio = true;
                    }
                    0x402 if ev.0[24]==1 => {
                        if mouse_next.take().is_some_and(|d|t0-d<TOQUE) && iu.vista==Vista::Sonando{click=Some(Orden::Siguiente);}
                        iu.eq_drag=None;iu.drag_bar=None;sucio=true;},
                    0x400 if iu.drag_bar.is_some() => {
                        let py=f32::from_ne_bytes(ev.0[32..36].try_into().unwrap());
                        let y=((py-((tam_ventana.1-iu.tam.1*escala)/2)as f32)/escala as f32).floor()as i32;
                        player::mouse::drag(&mut iu,&mut r,y);
                        sucio=true;
                    }
                    0x400 if iu.eq_drag.is_some() && player::classic::available(&iu) => {
                        let py=f32::from_ne_bytes(ev.0[32..36].try_into().unwrap());
                        let y=((py-((tam_ventana.1-iu.tam.1*escala)/2)as f32)/escala as f32).floor()as i32;
                        player::classic::drag(&mut iu,&r,ajustes,y);
                        sucio=true;
                    }
                    SDL_EVENT_QUIT => {
                        info!("wtune", "el sistema pide cerrar");
                        seguir = false;
                    }
                    SDL_EVENT_GAMEPAD_ADDED | SDL_EVENT_GAMEPAD_REMOVED => {
                        // Se suelta el que hubiera y se vuelve a buscar.
                        if !mando.is_null() {
                            (sdl.SDL_CloseGamepad)(mando);
                        }
                        mando = abrir_mando(&sdl);
                        if mando.is_null() {
                            info!("mando", "ya no hay mando");
                        }
                        ultimo_mando = t0;
                    }
                    tipo if (SDL_EVENT_WINDOW_FIRST..=SDL_EVENT_WINDOW_LAST).contains(&tipo) => sucio = true,
                    _ => {}
                }
            }
            if iu.drops.error_until.is_some_and(|t|t0>=t){iu.drops.error_until=None;sucio=true;}
            if let Some(items)=iu.drops.poll(){
                let mut next=Reproductor::nuevo(items,ajustes.repetir);
                next.set_shuffle(ajustes.shuffle);
                if next.empezar(){
                    (sdl.SDL_ClearAudioStream)(flujo);
                    r=next;
                    suena=None;
                    iu.vista=Vista::Sonando;
                    iu.eq_focus=None; iu.eq_drag=None;
                    iu.quieta_desde=t0;
                    iu.recientes.clear();iu.onda.clear();iu.vu=[0.;2];
                    info!("hojeo","Lista soltada: {} pistas",r.lista.len());
                }else{
                    warn!("hojeo","Sin pistas compatibles, se conserva la lista");
                    iu.drops.error_until=Some(t0+Duration::from_secs(3));
                }
                sucio=true;
            }
            if mando.is_null() && t0 - ultimo_mando > Duration::from_secs(1) {
                mando = abrir_mando(&sdl);
                ultimo_mando = t0;
            }

            let disponible = player::classic::available(&iu);
            if !disponible { iu.eq_focus=None; iu.eq_drag=None; }
            let mut eq_ahora = false;
            let pulsadas = apretado(&sdl, mando, &mut eq_ahora);
            eq_ahora &= disponible;
            if eq_ahora && !eq_antes {
                iu.eq_focus=if iu.eq_focus.is_some(){None}else{Some(0)};
                sucio=true;
            }
            eq_antes=eq_ahora;
            entrada.lados_repiten = iu.eq_focus.is_some() || iu.vista == Vista::Menu || (iu.vista == Vista::Biblioteca && iu.en_rejilla());
            // En «sonando», un toque a los lados cambia de cancion y dejar
            // apretada la derecha avanza deprisa por la que suena.
            entrada.lados_al_soltar = iu.vista == Vista::Sonando && iu.eq_focus.is_none();
            let sonaba_antes_de_orden = r.sonando();
            for orden in entrada.ordenes(pulsadas, t0).into_iter().chain(click) {
                debug!("mando", "orden: {orden:?} en {:?}", iu.vista);
                sucio = true;
                // El volumen se cambia desde cualquier pantalla.
                if matches!(orden, Orden::VolMas | Orden::VolMenos) {
                    iu.cambiar_volumen(ajustes, if orden == Orden::VolMas { 5 } else { -5 }, t0);
                    continue;
                }
                // Los textos que iban pasando vuelven a su principio.
                iu.quieta_desde = t0;
                // Cambiar de cancion tira lo encolado de la anterior, para
                // que la nueva se oiga ya.
                let mut corta = false;
                if orden == Orden::Cerrar {
                    seguir = false;
                    continue;
                }
                if orden==Orden::Pantalla {
                    iu.completa=!iu.completa;
                    continue
                }
                let orden=if orden==Orden::Opciones {
                    if iu.eq_focus.is_none() && iu.opciones_pista(&r){continue}
                    Orden::Atras
                }else{orden};
                if player::classic::command(&mut iu,orden,ajustes){continue}
                if iu.vista != Vista::Sonando {
                    if iu.menu.first()==Some(&OpcionMenu::Conservar) && orden==Orden::Tocar
                        && confirm_since.is_some_and(|t|t0-t<Duration::from_millis(550)){continue}
                    match iu.orden(orden, ajustes, raiz, &mut r) {
                        Efecto::Nada => {}
                        Efecto::Salir => seguir = false,
                        Efecto::Tocar(rutas, desde) => {
                            iu.drops.cancel();
                            info!("wtune", "a tocar: {rutas:?}, empezando por {desde:?}");
                            let nueva = lista::hacer(&rutas);
                            if nueva.iter().any(|e| e.fallo.is_none()) {
                                let primera = desde.and_then(|d| nueva.iter().position(|e| e.ruta == d));
                                r = Reproductor::nuevo(nueva, ajustes.repetir);
                                r.set_shuffle(ajustes.shuffle);
                                let ha_empezado = match primera {
                                    Some(i) => r.tocar(i) || r.empezar(),
                                    None => r.empezar(),
                                };
                                if ha_empezado {
                                    (sdl.SDL_ClearAudioStream)(flujo);
                                    iu.vista = Vista::Sonando;
                                }
                            } else {
                                warn!("wtune", "ahi no hay nada que se pueda reproducir: se sigue con lo que habia");
                            }
                        }
                    }
                    continue;
                }
                if matches!(orden,Orden::Arriba|Orden::Abajo|Orden::Anterior|Orden::Siguiente|Orden::Izquierda|Orden::Derecha){
                    r.scroll=None;
                }
                match orden {
                    Orden::Tocar | Orden::Pausa if r.lista.is_empty() && iu.con_biblioteca => {
                        iu.vista = Vista::Biblioteca;
                    }
                    Orden::Arriba => r.mover_cursor(-1),
                    Orden::Abajo => r.mover_cursor(1),
                    Orden::VolMas | Orden::VolMenos => {}
                    Orden::Tocar => {
                        if r.actual == Some(r.cursor) && r.hay_cancion() {
                            r.pausa = !r.pausa;
                            info!("toca", "{}", if r.pausa { "pausa" } else { "sigue" });
                        } else {
                            let elegida = r.cursor;
                            corta = r.tocar(elegida);
                        }
                    }
                    Orden::Pausa => {
                        if r.hay_cancion() {
                            r.pausa = !r.pausa;
                            info!("toca", "{}", if r.pausa { "pausa" } else { "sigue" });
                        } else {
                            // Parado: la pausa hace de «tocar».
                            let elegida = r.cursor;
                            corta = r.tocar(elegida);
                        }
                    }
                    Orden::Anterior | Orden::Izquierda => corta = r.anterior(),
                    Orden::Siguiente | Orden::Derecha => corta = r.siguiente(),
                    Orden::Repetir => {
                        r.repetir = r.repetir.siguiente();
                        ajustes.repetir = r.repetir;
                        ajustes.cambiado = true;
                        info!("toca", "repetir: {}", r.repetir.nombre());
                    }
                    Orden::Parar => {
                        iu.drops.cancel();
                        r.parar();
                        corta = true;
                    }
                    Orden::Atras => {
                        if iu.con_biblioteca {
                            iu.vista = Vista::Biblioteca;
                        } else {
                            seguir = false;
                        }
                    }
                    Orden::Menu => iu.abrir_menu(&ajustes.musica),
                    Orden::Cerrar | Orden::Opciones | Orden::Pantalla => {}
                }
                if corta {
                    (sdl.SDL_ClearAudioStream)(flujo);
                }
            }

            if iu.vista!=Vista::Menu && iu.vista!=Vista::Explorador {
                iu.seleccion=None;
                if iu.menu.first()==Some(&OpcionMenu::Conservar){iu.export.confirm=None;iu.menu.clear();}
            }
            if iu.completa!=completa{
                if (sdl.SDL_SetWindowFullscreen)(ventana,iu.completa){
                    completa=iu.completa;
                    ajustes.pantalla_completa=completa;
                    ajustes.cambiado=true;
                    tam_ventana=(0,0);
                    info!("video","Pantalla completa: {completa}");
                }else{
                    iu.completa=completa;
                    warn!("video","No se pudo cambiar de pantalla: {}",sdl.error());
                }
                sucio=true;
            }
            // El sonido: se rellena la cola hasta su nivel.
            let habia_cancion = r.hay_cancion();
            let mut en_cola = (sdl.SDL_GetAudioStreamQueued)(flujo);
            // Reanudar después de una pausa empieza con la cola vacía por diseño.
            if en_cola == 0 && sonaba_antes_de_orden && r.sonando() && r.entregadas > 0 {
                secos += 1;
                warn!("audio", "la cola de sonido se ha quedado vacia (van {secos}): la vuelta anterior tardo {:.1} ms", peor_vuelta.as_secs_f64() * 1000.0);
            }
            if iu.vista!=Vista::Sonando || !r.sonando(){mouse_next=None;}
            let held=entrada.mantenida(Orden::Derecha,t0) || mouse_next.is_some_and(|d|t0-d>=TOQUE);
            if !held {fast_track=None;}
            let rapido=held && iu.eq_focus.is_none() && iu.vista==Vista::Sonando && r.sonando()
                && *fast_track.get_or_insert(r.tocadas)==r.tocadas;
            if rapido != iu.rapido {
                iu.rapido = rapido;
                sucio = true;
                info!("toca", "avance rapido (x{VELOCIDAD_RAPIDA}): {} a los {:.1} s", if rapido { "empieza" } else { "acaba" }, r.segundos());
            }
            // Cuanto se sube lo que suena: lo suyo si viene baja (cuando ya
            // se ha medido) y el volumen de quien escucha.
            let nivel = |clave: &Option<volumen::Clave>, iu: &Interfaz| -> (f64, f64) {
                let suya = clave.as_ref().filter(|_| iu.igualar).and_then(|k| igualador.de(k)).unwrap_or(1.0);
                (suya, suya * volumen::de_usuario(iu.volumen))
            };
            // Al cambiar de cancion, su nivel se pone de golpe: no se va a
            // oir el principio de una con la subida de la anterior.
            macro_rules! mirar_cancion {
                () => {
                    let ahora = r.actual.filter(|_| r.hay_cancion()).and_then(|a| r.clave(a));
                    if ahora != suena {
                        filtros=eq::Filtros::default();
                        suena = ahora;
                        cambio_de_cancion = t0;
                        salida.poner(nivel(&suena, &iu).1);
                        iu.quieta_desde = t0;
                    }
                    // Se mide la que suena y la que vendra detras.
                    let quiero: Vec<volumen::Clave> = if iu.igualar { suena.iter().cloned().chain(r.proxima().and_then(|i| r.clave(i))).collect() } else { Vec::new() };
                    if quiero != pedidas {
                        igualador.pedir(quiero.clone());
                        pedidas = quiero;
                    }
                };
            }
            mirar_cancion!();
            // Una cancion que va a empezar y aun no se ha medido espera un
            // momento a su medida, para no empezar baja y subir despues.
            let sin_medir = iu.igualar && r.sonando() && r.entregadas == 0 && suena.as_ref().is_some_and(|k| igualador.de(k).is_none());
            let esperando = sin_medir && t0.duration_since(cambio_de_cancion) < volumen::ESPERA_MAXIMA;
            if esperando != esperaba {
                esperaba = esperando;
                if esperando {
                    debug!("volumen", "la cancion espera a que se mida su volumen (como mucho {} ms)", volumen::ESPERA_MAXIMA.as_millis());
                } else if sin_medir {
                    info!("volumen", "la medida del volumen no ha llegado en {} ms: la cancion empieza como viene", volumen::ESPERA_MAXIMA.as_millis());
                } else {
                    debug!("volumen", "medida lista a los {} ms: la cancion empieza", t0.duration_since(cambio_de_cancion).as_millis());
                }
            }
            if r.entregadas == 0 && !esperando {
                // Empieza ya con su nivel, no acercandose a el.
                salida.poner(nivel(&suena, &iu).1);
            }
            // La primera vuelta crea la textura y pinta por primera vez, que
            // tarda: el sonido se empieza a encolar en la segunda, para que
            // no se quede corto nada mas arrancar.
            while en_cola < COLA_BYTES && r.sonando() && vueltas > 1 && !esperando {
                if rapido && fast_track==Some(r.tocadas) {
                    // De cada cuatro bloques suena uno: los otros se tocan
                    // y se tiran.
                    r.saltar(&mut bloque, VELOCIDAD_RAPIDA - 1);
                }
                let n = r.rellenar(&mut bloque);
                if n == 0 {
                    break;
                }
                mirar_cancion!();
                let (suya, total) = nivel(&suena, &iu);
                salida.aplicar(&mut bloque[..n * 2], total);
                if iu.skins.amp.as_ref().is_some_and(skins::Amp::tiene_eq){
                    filtros.aplicar(&mut bloque[..n*2],iu.eq);
                } else { filtros=eq::Filtros::default(); }
                if iu.skins.hifi() {
                    player::hifi::medir(&mut iu.vu, &bloque[..n*2]);
                }
                if (suya - iu.subida).abs() > 0.004 {
                    iu.subida = suya;
                    sucio = true;
                }
                // Lo ultimo que sale, en mono, para la onda de la pantalla.
                iu.onda.clear();
                iu.onda.extend(bloque[..n * 2].chunks_exact(2).map(|p| ((p[0] as i32 + p[1] as i32) / 2) as i16));
                if iu.con_barras {
                    iu.recientes.extend_from_slice(&iu.onda);
                    let sobran = iu.recientes.len().saturating_sub(espectro::N);
                    iu.recientes.drain(..sobran);
                }
                if !(sdl.SDL_PutAudioStreamData)(flujo, bloque.as_ptr() as *const c_void, (n * 4) as i32) {
                    warn!("audio", "la tarjeta no acepta el sonido: {}", sdl.error());
                    break;
                }
                en_cola += (n * 4) as i32;
            }
            if habia_cancion != r.hay_cancion() {
                sucio = true;
            }
            // Una caratula recien llegada hay que pintarla; el aviso de
            // volumen se quita a su hora.
            if iu.caratulas.novedad() {
                sucio = true;
            }
            if iu.aviso_de_volumen.is_some_and(|hasta| t0 >= hasta) {
                iu.aviso_de_volumen = None;
                sucio = true;
            }

            // La pantalla: cuando cambia algo y, mientras suena, quince
            // veces por segundo para el reloj y la onda.
            let (mut w, mut h) = (0, 0);
            (sdl.SDL_GetWindowSizeInPixels)(ventana, &mut w, &mut h);
            if (w, h) != tam_ventana && w > 0 && h > 0 {
                tam_ventana = (w, h);
                let (ancho,alto,factor)=player::hd::layout(w,h,completa,ajustes.panel);
                escala=factor;
                lienzo=Lienzo::nuevo(ancho as usize,alto as usize);
                lienzo.hd=escala>=2;
                iu.tam=(ancho,alto);
                let detalle=if lienzo.hd {2}else{1};
                iu.detalle=detalle;
                let (lw,lh)=(ancho*detalle,alto*detalle);
                if !textura.is_null() {
                    (sdl.SDL_DestroyTexture)(textura);
                }
                textura = (sdl.SDL_CreateTexture)(render, SDL_PIXELFORMAT_ARGB8888, SDL_TEXTUREACCESS_STREAMING, lw as i32, lh as i32);
                if textura.is_null() {
                    return Err(format!("no se puede crear la textura de {lw}x{lh}: {}", sdl.error()));
                }
                (sdl.SDL_SetTextureScaleMode)(textura, SDL_SCALEMODE_NEAREST);
                info!("video", "ventana de {w}x{h}: panel {ancho}x{alto}, textura {lw}x{lh}, escala {escala}");
                sucio = true;
            }
            let toca_pintar = match ultimo_pintado {
                None => true,
                // Con un texto que va pasando se pinta mas seguido, para
                // que corra suave.
                Some(u) => sucio || (iu.export.busy() && t0-u>Duration::from_millis(50)) || (r.sonando() && t0 - u > Duration::from_millis(if iu.skins.hifi() {33} else {66})) || (lienzo.rodando && t0 - u > Duration::from_millis(33)) || (iu.con_barras && iu.vista == Vista::Sonando && t0 - u > Duration::from_millis(66) && iu.espectro.barras.iter().any(|b| *b > 0.0)),
            };
            if toca_pintar && !textura.is_null() {
                iu.ms = (t0 - iu.quieta_desde).as_millis() as u64;
                if iu.con_barras && iu.vista == Vista::Sonando {
                    // En pausa o parado no hay muestras nuevas: solo bajan.
                    let muestras: &[i16] = if r.sonando() { &iu.recientes } else { &[] };
                    iu.espectro.mirar(muestras);
                }
                if !r.sonando() || !iu.skins.hifi() { iu.vu=[0.;2]; }
                pintar(&mut lienzo, &r, &iu);
                if iu.export.busy(){player::folders::conversion(&mut lienzo,&iu);}
                else if let Some(msg)=iu.drops.status(iu.idioma==Idioma::Es){
                    player::folders::notice(&mut lienzo,msg);
                }
                else if let Some((_,msg))=&iu.list_notice{player::folders::notice(&mut lienzo,msg);}
                else if !iu.export.message.is_empty(){
                    player::folders::conversion(&mut lienzo,&iu);
                }
                let (pixels,detalle)=if lienzo.hd {
                    player::hd::compose(&lienzo,&mut pixels_hd,iu.aviso_de_volumen.is_some());
                    (&pixels_hd,2)
                }else{(&lienzo.px,1)};
                let todo = SDL_Rect { x: 0, y: 0, w: iu.tam.0*detalle, h: iu.tam.1*detalle };
                (sdl.SDL_UpdateTexture)(textura, &todo, pixels.as_ptr() as *const c_void, todo.w*4);
                (sdl.SDL_SetRenderDrawColor)(render, 0x10, 0x12, 0x18, 255);
                (sdl.SDL_RenderClear)(render);
                let origen = SDL_FRect { x: 0.0, y: 0.0, w: todo.w as f32, h: todo.h as f32 };
                let (dw, dh) = (lienzo.ancho as i32 * escala, lienzo.alto as i32 * escala);
                let destino = SDL_FRect { x: ((w - dw) / 2) as f32, y: ((h - dh) / 2) as f32, w: dw as f32, h: dh as f32 };
                (sdl.SDL_RenderTexture)(render, textura, &origen, &destino);
                (sdl.SDL_RenderPresent)(render);
                ultimo_pintado = Some(t0);
                pintados += 1;
                sucio = false;
            }
            let tardo = t0.elapsed();
            // La primera vuelta crea la textura: no cuenta como una lenta.
            if vueltas > 1 {
                peor_vuelta = peor_vuelta.max(tardo);
            }
            (sdl.SDL_DelayNS)(4_000_000);
        }
        info!(
            "wtune",
            "cierre: {:.1} s abierto, {} cancion(es) empezadas, {:.1} s de musica, {vueltas} vueltas ({pintados} pintadas), la peor de {:.2} ms, {secos} corte(s) de sonido",
            empezado.elapsed().as_secs_f64(),
            r.tocadas,
            r.muestras_en_total as f64 / HZ as f64,
            peor_vuelta.as_secs_f64() * 1000.0
        );
        (sdl.SDL_DestroyAudioStream)(flujo);
        if !mando.is_null() {
            (sdl.SDL_CloseGamepad)(mando);
        }
        if !textura.is_null() {
            (sdl.SDL_DestroyTexture)(textura);
        }
        (sdl.SDL_DestroyRenderer)(render);
        (sdl.SDL_DestroyWindow)(ventana);
        (sdl.SDL_Quit)();
    }
    Ok(())
}

mod pcm;
fn main() {
    if std::env::args_os().nth(1).as_deref()==Some(std::ffi::OsStr::new("--wtune-pcm-v1")) {
        std::env::remove_var("WTUNE_DECODER");
        std::env::remove_var("WTUNE_FALLBACK");
        let path=std::env::args_os().nth(2).unwrap_or_default();
        if let Err(e)=pcm::serve(std::path::Path::new(&path)){ eprintln!("{e}"); std::process::exit(1); }
        return;
    }
    let o = match leer_opciones() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("wtune: {e}\n       wtune --help dice como se usa");
            std::process::exit(2);
        }
    };
    let raiz = std::env::var_os("WTUNE_HOME").map(PathBuf::from).unwrap_or_else(raiz);
    let nivel = log::Level::from_str_lossy(o.nivel.as_deref().unwrap_or("info"));
    // `--info` y `--wav` son ordenes de consola: hablan por la salida normal
    // y no escriben registro (los porques van ya en lo que dicen).
    if o.info || o.wav.is_some() {
        log::set_level(if o.nivel.is_some() { nivel } else { log::Level::Error });
        let codigo = match &o.wav {
            Some(salida) => volcar_wav(&o.pedidos, salida, o.segundos, o.cancion,o.encode),
            None => decir_info(&o.pedidos),
        };
        std::process::exit(codigo);
    }
    log::init(&raiz.join("logs"), nivel);
    info!("wtune", "{NOMBRE} {} | carpeta del programa: '{}'", env!("CARGO_PKG_VERSION"), raiz.display());
    info!("wtune", "pedido: {} ruta(s): {:?}", o.pedidos.len(), o.pedidos);
    info!("wtune", "extensiones reconocidas: {}", wtune_core::FORMATOS.iter().map(|(e, _)| format!(".{e}")).collect::<Vec<_>>().join(" "));
    let cfg = raiz.join("wtune.cfg");
    let existia = cfg.is_file();
    let mut ajustes = Ajustes::leer(&cfg);
    let resultado = reproducir(&o, &raiz, &mut ajustes);
    if !existia || ajustes.cambiado {
        ajustes.guardar(&cfg);
    }
    if let Err(e) = &resultado {
        wtune_core::error!("wtune", "{e}");
    }
    log::flush();
    std::process::exit(if resultado.is_ok() { 0 } else { 1 });
}
