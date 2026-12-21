//! La lista de canciones y lo que suena: todo lo que el reproductor decide
//! sin saber nada de pantallas ni de tarjetas de sonido. Se le piden
//! muestras y se le dan ordenes (tocar esta, la siguiente, pausa).

use std::path::{Path, PathBuf};
use crate::playlist::{self,Source};
use wtune_core::{debug, info, warn, Cancion, Ficha, HZ};

/// Una entrada de la lista.
#[derive(Clone)]
pub struct Entrada {
    pub ruta: PathBuf,
    /// El nombre que se ensena: el titulo de la cancion si lo trae, o el del
    /// fichero.
    pub nombre: String,
    pub ficha: Option<Ficha>,
    /// Por que no se puede tocar, si no se puede.
    pub fallo: Option<String>,
    /// Si el fichero lleva varias canciones dentro (un `.nsf`, un `.gbs`),
    /// cual es esta (contando desde cero) y cuantas son.
    pub sub: Option<(u32, u32)>,
    /// Lo que dura el tramo que se repite, si la cancion da la vuelta y
    /// se sabe (en muestras).
    pub vuelta: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Repetir {
    No,
    Una,
    Todas,
}

impl Repetir {
    pub fn nombre(self) -> &'static str {
        match self {
            Repetir::No => "off",
            Repetir::Una => "one",
            Repetir::Todas => "all",
        }
    }
    pub fn de(s: &str) -> Repetir {
        match s {
            "one" => Repetir::Una,
            "all" => Repetir::Todas,
            _ => Repetir::No,
        }
    }
    pub fn siguiente(self) -> Repetir {
        match self {
            Repetir::No => Repetir::Una,
            Repetir::Una => Repetir::Todas,
            Repetir::Todas => Repetir::No,
        }
    }
}

/// Lo mas hondo que se baja por las carpetas.
const HONDURA: usize = 6;

/// Los perfiles arcade comparten extensión con archivos de configuración.
pub fn es_pista(p: &Path) -> bool {
    let Some(ext) = p.extension().and_then(|e| e.to_str()) else {return false};
    if !wtune_core::es_extension_conocida(ext) {return false}
    let ext = ext.to_ascii_lowercase();
    if !matches!(ext.as_str(), "xml" | "ini" | "lst") {return true}
    let Ok(meta) = p.metadata() else {return false};
    if !meta.is_file() || meta.len() > 1 << 20 {return false}
    let Ok(bytes) = std::fs::read(p) else {return false};
    let text = String::from_utf8_lossy(&bytes);
    match ext.as_str() {
        "xml" => text.matches("<romlist").count()==1 && text.contains("<titlelist") && text.contains("<title "),
        "lst" => text.contains("$name=") && text.contains("$main"),
        _ => {
            let lower = text.to_ascii_lowercase();
            lower.contains("[data]") && lower.contains("[playlist]") && lower.lines().any(|line|
                line.split_once('=').is_some_and(|(key,value)| key.trim()=="driver" &&
                    matches!(value.split(';').next().unwrap_or("").trim().trim_matches('"'), "quattro"|"system2x")))
        }
    }
}

fn recoger(ruta: &Path, hondura: usize, salida: &mut Vec<Source>) {
    if ruta.is_dir() {
        if hondura == 0 {
            warn!("lista", "'{}' esta demasiado hondo: no se mira dentro", ruta.display());
            return;
        }
        let mut dentro: Vec<PathBuf> = match std::fs::read_dir(ruta) {
            Ok(d) => d.filter_map(|e| e.ok().map(|e| e.path())).collect(),
            Err(e) => {
                warn!("lista", "no se puede leer la carpeta '{}': {e}", ruta.display());
                return;
            }
        };
        // Por nombre, sin distinguir mayusculas: «02» detras de «01».
        dentro.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default());
        let antes = salida.len();
        for p in dentro {
            // Dentro de una carpeta solo se cogen los ficheros de musica; lo
            // demas (caratulas, textos) no es un fallo, es que no va aqui.
            let es_musica = es_pista(&p);
            if p.is_dir() || es_musica {
                recoger(&p, hondura - 1, salida);
            }
        }
        info!("lista", "carpeta '{}': {} cancion(es)", ruta.display(), salida.len() - antes);
    } else {
        if playlist::is_list(ruta){
            match playlist::read(ruta){
                Ok(items)=>salida.extend(items),
                Err(e)=>warn!("m3u","{}: {e}",ruta.display()),
            }
        }else{salida.push(Source{path:ruta.to_path_buf(),title:None,sub:None});}
    }
}

/// Lo mas que puede ocupar un fichero de los que pide otro.
const LIMITE_HERMANO: u64 = 16 << 20;

/// Otro fichero de la misma carpeta, por su nombre, sin distinguir
/// mayusculas. El nombre viene escrito dentro de un fichero de musica: solo
/// vale un nombre a secas, nada que salga de la carpeta.
fn hermano(carpeta: &Path, nombre: &str) -> Option<Vec<u8>> {
    if nombre.is_empty() || nombre.contains(['/', '\\']) || nombre == "." || nombre == ".." {
        warn!("lista", "se pide un fichero con un nombre que no vale: '{nombre}'");
        return None;
    }
    let mut ruta = carpeta.join(nombre);
    if !ruta.is_file() {
        ruta = std::fs::read_dir(carpeta).ok()?.filter_map(|e| e.ok()).find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(nombre))?.path();
    }
    if std::fs::metadata(&ruta).map(|m| m.len() > if nombre.ends_with(".zip") {128 << 20} else {LIMITE_HERMANO}).unwrap_or(true) {
        warn!("lista", "'{}' no se puede leer o es demasiado grande", ruta.display());
        return None;
    }
    match std::fs::read(&ruta) {
        Ok(d) => {
            debug!("lista", "se carga tambien '{}' ({} bytes)", ruta.display(), d.len());
            Some(d)
        }
        Err(e) => {
            warn!("lista", "no se puede leer '{}': {e}", ruta.display());
            None
        }
    }
}

/// Abre una cancion. Si esta repartida en varios ficheros (un `.minipsf`
/// lleva lo suyo y nombra el fichero con el programa comun), se le dan los
/// de su carpeta.
pub fn abrir(ruta: &Path, datos: &[u8]) -> Result<Box<dyn wtune_core::Cancion>, wtune_core::Fallo> {
    if let Some(exe)=std::env::var_os("WTUNE_DECODER"){return crate::pcm::open(Path::new(&exe),ruta)}
    let carpeta = ruta.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf();
    let ext = ruta.extension().and_then(|e|e.to_str()).unwrap_or("");
    wtune_core::abrir_archivo(ext,datos, &|nombre|{
        if (ext.eq_ignore_ascii_case("sseq") || ext.eq_ignore_ascii_case("seq")) && nombre.starts_with('.') {
            let stem=ruta.file_stem()?.to_str()?;
            return hermano(&carpeta,&format!("{stem}{nombre}"));
        }
        hermano(&carpeta,nombre)
    }, &|| {
        let mut banks=Vec::new();
        let base=&carpeta;
        for entry in std::fs::read_dir(base).ok()?.flatten().filter(|e|{
            e.file_type().is_ok_and(|t|t.is_file()) &&
            e.path().extension().and_then(|x|x.to_str()).is_some_and(|x|
                matches!(x.to_ascii_lowercase().as_str(),"ppc"|"pps"|"pzi"|"pvi"|"p86"))
        }).take(64) {
            let Ok(key)=entry.file_name().into_string() else{continue};
            let Some(bank)=hermano(base,&key) else{continue};
            if banks.len()+bank.len()+key.len()+8+datos.len()+4>64<<20{break;}
            for b in [key.as_bytes(),&bank]{
                banks.extend((b.len() as u32).to_le_bytes());
                banks.extend_from_slice(b);
            }
        }
        Some(banks)
    }).or_else(|error| {
        let Some(exe) = std::env::var_os("WTUNE_FALLBACK") else { return Err(error) };
        if !Path::new(&exe).is_absolute() { return Err(error) }
        crate::pcm::open(Path::new(&exe), ruta).map_err(|other| {
            warn!("lista", "Fallo del motor alternativo para {}: {other}", ruta.display());
            if wtune_core::local(&ext.to_ascii_lowercase()) { error } else { other }
        })
    })
}

pub fn open_path(ruta:&Path)->Result<Box<dyn Cancion>,String>{
    if crate::audio::supported(ruta){return crate::audio::open(ruta).map_err(|e|e.to_string())}
    let data=std::fs::read(ruta).map_err(|e|e.to_string())?;
    abrir(ruta,&data).map_err(|e|e.to_string())
}

/// Hace la lista con lo que se ha pedido: ficheros tal cual y carpetas con
/// todo lo que llevan dentro. Cada fichero se abre una vez para saber que es
/// y cuanto dura; el que no se puede tocar se queda en la lista con su
/// porque, para que se vea y no desaparezca sin mas.
pub fn hacer(pedidos: &[PathBuf]) -> Vec<Entrada> {
    let mut rutas = Vec::new();
    for p in pedidos {
        recoger(p, HONDURA, &mut rutas);
    }
    let mut lista = Vec::new();
    // Las listas guardadas pueden repetir el mismo ZIP una vez por subpista.
    // Conservar solo sus metadatos mientras las entradas sean consecutivas.
    let mut previous: Option<(PathBuf, Vec<Ficha>, Option<u64>)> = None;
    for Source{path:ruta,sub,title} in rutas {
        let de_fichero = ruta.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // Las fichas: una por cancion de las que lleve dentro el fichero.
        let mut fallo = None;
        if previous.as_ref().map(|v| &v.0) != Some(&ruta) {
            let mut vuelta = None;
            let (f, error) = match open_path(&ruta) {
                Ok(mut c) => {
                    let n = c.subcanciones().max(1);
                    vuelta = c.vuelta_muestras();
                    if n == 1 {
                        (vec![c.ficha().clone()], None)
                    } else {
                        let todas = (0..n)
                            .map(|i| {
                                c.elegir(i);
                                c.ficha().clone()
                            })
                            .collect();
                        (todas, None)
                    }
                }
                Err(e) => (Vec::new(), Some(e.to_string())),
        };
            previous = if error.is_none() { Some((ruta.clone(), f, vuelta)) } else { None };
            fallo = error;
        }
        let (fichas, vuelta) = previous.as_ref()
            .map(|(_, f, v)| (f.as_slice(), *v)).unwrap_or((&[], None));
        let dentro = fichas.len().max(1) as u32;
        let ficha = fichas.first().cloned();
        let nombre = match &ficha {
            Some(f) if dentro == 1 && !f.titulo.is_empty() => f.titulo.clone(),
            // Un fichero con un juego entero dentro: el nombre del juego.
            Some(f) if dentro > 1 && !f.juego.is_empty() => f.juego.clone(),
            _ => de_fichero,
        };
        match (&ficha, &fallo) {
            (Some(f), _) => info!(
                "lista",
                "{:>3}. '{}': {} | titulo '{}' | juego '{}' | autor '{}' | sistema '{}' | dura {} | {} | {} cancion(es) dentro",
                lista.len() + 1,
                ruta.display(),
                f.formato,
                f.titulo,
                f.juego,
                f.autor,
                f.sistema,
                f.segundos().map(|s| format!("{s:.1} s")).unwrap_or_else(|| "no se sabe".into()),
                if f.en_bucle { "da la vuelta" } else { "acaba" },
                dentro
            ),
            (_, Some(e)) => warn!("lista", "{:>3}. '{}': NO se puede tocar: {e}", lista.len() + 1, ruta.display()),
            _ => {}
        }
        if dentro > 1 {
            // Cada cancion de dentro es una entrada de la lista.
            // Si todas dicen el mismo titulo (un `.sid` lo trae para el
            // fichero entero), no es el de cada cancion: se numeran.
            let mismo_titulo = fichas.windows(2).all(|p| p[0].titulo == p[1].titulo);
            let nombre = if mismo_titulo && !fichas[0].titulo.is_empty() { fichas[0].titulo.clone() } else { nombre };
            for (i, f) in fichas.iter().enumerate() {
                if sub.is_some_and(|v|v!=i as u32){continue}
                // Con su titulo, si lo trae; si no, el del juego y su numero.
                let suyo = if f.titulo.is_empty() || mismo_titulo { format!("{nombre} - {}/{dentro}", i + 1) } else { f.titulo.clone() };
                lista.push(Entrada { ruta: ruta.clone(), nombre: suyo, ficha: Some(f.clone()), fallo: None, sub: Some((i as u32, dentro)), vuelta: None });
            }
            continue;
        }
        let nombre=if ficha.as_ref().is_some_and(|f|f.titulo.is_empty()){title.unwrap_or(nombre)}else{nombre};
        lista.push(Entrada { ruta, nombre, ficha, fallo, sub: None, vuelta });
    }
    lista
}

/// Cuantas veces se repite el tramo de vuelta de una cancion que no acaba
/// sola, antes de pasar a la siguiente.
const VUELTAS: u32 = 1;

/// Las canciones que son un programa (`.nsf`, `.gbs`) no dicen cuanto duran
/// ni se acaban solas. Se pasa a la siguiente cuando llevan este tiempo...
const TOPE_SIN_FIN: u64 = 150 * HZ as u64;
/// ...o cuando se quedan calladas este rato despues de haber sonado...
const SILENCIO_FINAL: u64 = 4 * HZ as u64;
/// ...o si en este tiempo no han sonado nada (una cancion vacia).
const SILENCIO_INICIAL: u64 = 6 * HZ as u64;
/// Por debajo de esto, una muestra es silencio.
const UMBRAL: i16 = 24;

/// Quita la componente continua: los chips sacan su onda de cero hacia
/// arriba, y sin esto cada principio y cada final de cancion daria un
/// chasquido. Es un paso alto de un polo, con el corte hacia los 20 Hz.
#[derive(Default, Clone, Copy)]
pub struct PasoAlto {
    x: f64,
    y: f64,
    /// La primera muestra solo fija el nivel de partida: un chip que
    /// arranca con su salida arriba no es un golpe.
    en_marcha: bool,
}

impl PasoAlto {
    #[inline]
    pub fn pasar(&mut self, x: i16) -> i16 {
        let x = x as f64;
        if !self.en_marcha {
            self.en_marcha = true;
            self.x = x;
        }
        self.y = x - self.x + 0.9972 * self.y;
        self.x = x;
        self.y.clamp(-32768.0, 32767.0) as i16
    }
}

pub struct Reproductor {
    pub shuffle: crate::shuffle::Shuffle,
    pub lista: Vec<Entrada>,
    /// La que suena (o la ultima que sono).
    pub actual: Option<usize>,
    pub cursor: usize,
    pub scroll: Option<usize>,
    cancion: Option<Box<dyn Cancion>>,
    pub pausa: bool,
    pub repetir: Repetir,
    /// Pares de muestras entregados de la cancion en curso.
    pub entregadas: u64,
    vueltas: u32,
    filtro: [PasoAlto; 2],
    /// Si la cancion en curso no dice cuanto dura.
    sin_fin: bool,
    filtrar_chip:bool,
    /// Pares de muestras calladas seguidas, y si ya ha sonado algo.
    callada: u64,
    ha_sonado: bool,
    /// Para el resumen del final.
    pub tocadas: u32,
    pub muestras_en_total: u64,
}

impl Reproductor {
    pub fn nuevo(lista: Vec<Entrada>, repetir: Repetir) -> Reproductor {
        Reproductor {
            lista,
            actual: None,
            cursor: 0, scroll: None,
            shuffle:Default::default(),
            cancion: None,
            pausa: false,
            repetir,
            entregadas: 0,
            vueltas: 0,
            filtro: [PasoAlto::default(); 2],
            sin_fin: false,
            filtrar_chip:true,
            callada: 0,
            ha_sonado: false,
            tocadas: 0,
            muestras_en_total: 0,
        }
    }

    pub fn sonando(&self) -> bool {
        self.cancion.is_some() && !self.pausa
    }

    pub fn hay_cancion(&self) -> bool {
        self.cancion.is_some()
    }

    /// Los segundos que lleva la cancion en curso.
    pub fn segundos(&self) -> f64 {
        self.entregadas as f64 / HZ as f64
    }

    /// Pone a sonar la cancion `i`. Devuelve si ha podido.
    pub fn set_shuffle(&mut self,on:bool){
        self.shuffle.reset(on,&self.lista,self.actual);
        info!("toca","shuffle={on}");
    }
    pub fn tocar(&mut self, i: usize) -> bool {
        let old=self.actual;
        if !self.play(i){return false}
        self.shuffle.record(old,i);
        true
    }
    fn shuffled(&mut self,wrap:bool)->bool{
        let old=self.actual;
        while let Some(i)=self.shuffle.next(&self.lista,old,wrap){
            if self.play(i){self.shuffle.forward(old,i);return true;}
        }
        false
    }
    fn play(&mut self, i: usize) -> bool {
        let Some(e) = self.lista.get(i) else { return false };
        let abierta = open_path(&e.ruta);
        match abierta {
            Ok(mut c) => {
                if let Some((n, _)) = e.sub {
                    c.elegir(n);
                }
                self.filtrar_chip=!crate::audio::supported(&e.ruta);
                self.sin_fin = c.ficha().muestras.is_none();
                self.filtro = [PasoAlto::default(); 2];
                self.callada = 0;
                self.ha_sonado = false;
                info!("toca", "empieza {} de {}: '{}' ({}) [{}]", i + 1, self.lista.len(), e.nombre, c.ficha().formato, e.ruta.display());
                self.cancion = Some(c);
                self.actual = Some(i);
                self.cursor = i;
                self.pausa = false;
                self.entregadas = 0;
                self.vueltas = 0;
                self.tocadas += 1;
                true
            }
            Err(m) => {
                warn!("toca", "'{}' no se puede tocar: {m}", e.ruta.display());
                self.lista[i].fallo = Some(m);
                false
            }
        }
    }

    /// La primera que se puede tocar a partir de `desde`, andando `paso`
    /// (+1 o -1). Con `vuelta`, al llegar a un extremo sigue por el otro.
    fn buscar(&self, desde: i64, paso: i64, vuelta: bool) -> Option<usize> {
        let n = self.lista.len() as i64;
        let mut i = desde;
        for _ in 0..n {
            if i < 0 || i >= n {
                if !vuelta {
                    return None;
                }
                i = i.rem_euclid(n);
            }
            if self.lista[i as usize].fallo.is_none() {
                return Some(i as usize);
            }
            i += paso;
        }
        None
    }

    /// Empieza por la primera que se pueda tocar.
    pub fn empezar(&mut self) -> bool {
        if self.shuffle.enabled{return self.shuffled(true)}
        self.saltar_a(0, 1, false)
    }

    fn saltar_a(&mut self, desde: i64, paso: i64, vuelta: bool) -> bool {
        let mut desde = desde;
        // Una que parecia buena puede fallar al abrirla de verdad (la han
        // borrado): se prueba con la siguiente, sin dar vueltas para siempre.
        for _ in 0..self.lista.len() {
            match self.buscar(desde, paso, vuelta) {
                Some(i) => {
                    if self.tocar(i) {
                        return true;
                    }
                    desde = i as i64 + paso;
                }
                None => break,
            }
        }
        false
    }

    pub fn siguiente(&mut self) -> bool {
        if self.shuffle.enabled{return self.shuffled(true)}
        let desde = self.actual.map(|a| a as i64 + 1).unwrap_or(0);
        self.saltar_a(desde, 1, true)
    }

    pub fn anterior(&mut self) -> bool {
        if self.shuffle.enabled{
            let old=self.actual;
            while let Some(i)=self.shuffle.previous(){
                if self.play(i){if let Some(id)=old{self.shuffle.back(id)}return true}
            }
            return old.is_some_and(|i|self.play(i));
        }
        // Pasados tres segundos, «anterior» vuelve al principio de la misma.
        if self.segundos() > 3.0 {
            if let Some(a) = self.actual {
                return self.tocar(a);
            }
        }
        let desde = self.actual.map(|a| a as i64 - 1).unwrap_or(0);
        self.saltar_a(desde, -1, true)
    }

    pub fn parar(&mut self) {
        if self.cancion.take().is_some() {
            info!("toca", "parado a los {:.1} s", self.segundos());
        }
        self.pausa = false;
        self.entregadas = 0;
    }

    /// Lo que va a durar de verdad la cancion `i`, en segundos: lo suyo
    /// y, si da la vuelta, las veces que se repite su tramo de vuelta (que
    /// con «repetir la cancion» no se toca: vuelve a empezar). Nada si no
    /// se sabe.
    pub fn dura(&self, i: usize) -> Option<f64> {
        let e = self.lista.get(i)?;
        let f = e.ficha.as_ref()?;
        let suyo = f.muestras?;
        let de_vuelta = if f.en_bucle && self.repetir != Repetir::Una { VUELTAS as u64 * e.vuelta.unwrap_or(suyo) } else { 0 };
        Some((suyo + de_vuelta) as f64 / HZ as f64)
    }

    /// Avanza deprisa: toca y tira `veces` bloques como `desecho`, sin que
    /// suenen. Si la cancion se acaba por el camino, se pasa a la siguiente
    /// como siempre.
    pub fn saltar(&mut self, desecho: &mut [i16], veces: u32) {
        let track=self.tocadas;
        for _ in 0..veces {
            if self.tocadas!=track || !self.sonando() || self.render_block(desecho,true) == 0 {
                break;
            }
        }
    }

    /// La cancion `i`, para quien lleva cuentas por cancion: su fichero y,
    /// si lleva varias dentro, cual.
    pub fn clave(&self, i: usize) -> Option<(PathBuf, Option<u32>)> {
        self.lista.get(i).map(|e| (e.ruta.clone(), e.sub.map(|s| s.0)))
    }

    /// La que sonara cuando acabe la que suena, si nadie toca nada.
    pub fn proxima(&self) -> Option<usize> {
        let a = self.actual?;
        match self.repetir {
            Repetir::Una => Some(a),
            _ if self.shuffle.enabled=>self.shuffle.peek(),
            rep => self.buscar(a as i64 + 1, 1, rep == Repetir::Todas),
        }
    }

    pub fn first(&self,rows:usize)->usize{
        self.scroll.unwrap_or_else(||self.cursor.saturating_sub(rows/2)).min(self.lista.len().saturating_sub(rows))
    }
    pub fn mover_cursor(&mut self, cuanto: i64) {
        if self.lista.is_empty() {
            return;
        }
        let n = self.lista.len() as i64;
        self.cursor = (self.cursor as i64 + cuanto).clamp(0, n - 1) as usize;
    }

    /// Rellena `salida` con lo que toca sonar. Devuelve los pares escritos:
    /// menos de los que caben cuando ya no queda nada que tocar (o en pausa).
    pub fn rellenar(&mut self, salida: &mut [i16]) -> usize {
        self.render_block(salida,false)
    }
    fn render_block(&mut self, salida:&mut [i16], stop_at_track:bool)->usize {
        let pares = salida.len() / 2;
        let mut hechos = 0;
        // Tope de canciones seguidas en una sola llamada, por si la lista
        // entera fueran canciones vacias con «repetir todas».
        let mut vacias = 0;
        while hechos < pares && !self.pausa {
            let Some(c) = self.cancion.as_mut() else { break };
            // Una cancion sin final se da por terminada por tiempo o por
            // silencio.
            let cortar = self.sin_fin
                && (self.entregadas >= TOPE_SIN_FIN
                    || (self.ha_sonado && self.callada >= SILENCIO_FINAL)
                    || (!self.ha_sonado && self.callada >= SILENCIO_INICIAL));
            let n = if cortar {
                info!(
                    "toca",
                    "cancion sin final: se corta {}",
                    if self.entregadas >= TOPE_SIN_FIN { "por tiempo" } else if self.ha_sonado { "porque se ha callado" } else { "porque no suena nada" }
                );
                0
            } else if self.sin_fin {
                // En trozos de una decima de segundo, para mirar el silencio.
                let hasta = (hechos + HZ as usize / 10).min(pares);
                c.tocar(&mut salida[hechos * 2..hasta * 2])
            } else {
                c.tocar(&mut salida[hechos * 2..])
            };
            if self.filtrar_chip {
            for par in salida[hechos * 2..(hechos + n) * 2].chunks_exact_mut(2) {
                par[0] = self.filtro[0].pasar(par[0]);
                par[1] = self.filtro[1].pasar(par[1]);
                if par[0].abs() < UMBRAL && par[1].abs() < UMBRAL {
                    self.callada += 1;
                } else {
                    self.callada = 0;
                    self.ha_sonado = true;
                }
            }
            }
            let pedidos_todos = !cortar && self.sin_fin;
            hechos += n;
            vacias = if n > 0 { 0 } else { vacias + 1 };
            self.entregadas += n as u64;
            self.muestras_en_total += n as u64;
            if hechos >= pares || (pedidos_todos && n > 0) {
                continue;
            }
            // La cancion ha terminado.
            if self.vueltas < VUELTAS && self.repetir != Repetir::Una && c.al_bucle() {
                self.vueltas += 1;
                info!("toca", "la cancion da la vuelta ({} de {VUELTAS})", self.vueltas);
                continue;
            }
            info!("toca", "termina a los {:.1} s", self.entregadas as f64 / HZ as f64);
            if vacias > 8 {
                warn!("toca", "varias canciones seguidas sin una sola muestra: se para");
                self.cancion = None;
                break;
            }
            // Al pasar sola a la siguiente, el cursor la sigue solo si
            // estaba sobre la que sonaba: quien anda mirando la lista no
            // pierde su sitio.
            let (cursor, mirando) = (self.cursor, self.actual != Some(self.cursor));
            let sigue = match (self.repetir, self.actual) {
                (Repetir::Una, Some(a)) => self.play(a),
                (rep,Some(_)) if self.shuffle.enabled=>self.shuffled(rep==Repetir::Todas),
                (rep, Some(a)) => self.saltar_a(a as i64 + 1, 1, rep == Repetir::Todas),
                _ => false,
            };
            if mirando {
                self.cursor = cursor;
            }
            if sigue && stop_at_track { break; }
            if !sigue {
                info!("toca", "fin de la lista");
                self.cancion = None;
                break;
            }
        }
        hechos
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Un PSG de `cuadros` cuadros (50 por segundo).
    fn psg(cuadros: usize) -> Vec<u8> {
        let mut d = b"PSG\x1a".to_vec();
        d.extend_from_slice(&[0; 12]);
        d.extend_from_slice(&[0, 200, 7, 0xFE, 8, 15]);
        d.extend(std::iter::repeat(0xFF).take(cuadros));
        d
    }

    fn carpeta(nombre: &str) -> PathBuf {
        let c = std::env::temp_dir().join(format!("wtune-prueba-{nombre}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&c);
        std::fs::create_dir_all(c.join("disco/dentro")).unwrap();
        std::fs::write(c.join("disco/02 dos.psg"), psg(10)).unwrap();
        std::fs::write(c.join("disco/01 Uno.psg"), psg(5)).unwrap();
        std::fs::write(c.join("disco/dentro/03 tres.psg"), psg(5)).unwrap();
        std::fs::write(c.join("disco/caratula.png"), b"no es musica").unwrap();
        std::fs::write(c.join("disco/00 roto.vgm"), b"Vgm ").unwrap();
        c
    }

    #[test]
    fn la_carpeta_se_ordena_y_lo_roto_se_queda_con_su_porque() {
        let c = carpeta("orden");
        let lista = hacer(&[c.join("disco")]);
        let nombres: Vec<&str> = lista.iter().map(|e| e.nombre.as_str()).collect();
        assert_eq!(nombres, ["00 roto", "01 Uno", "02 dos", "03 tres"]);
        assert!(lista[0].fallo.is_some() && lista[0].ficha.is_none());
        assert!(lista[1].fallo.is_none());
        assert_eq!(lista[2].ficha.as_ref().unwrap().muestras, Some(10 * 882));
        // Un fichero pedido por su nombre entra aunque no sea musica: se dice.
        let suelto = hacer(&[c.join("disco/caratula.png")]);
        assert_eq!(suelto.len(), 1);
        assert!(suelto[0].fallo.is_some());
        let _ = std::fs::remove_dir_all(&c);
    }

    #[test]
    fn fast_forward_keeps_next_intro(){
        let dir=carpeta("avance101");
        let mut r=Reproductor::nuevo(hacer(&[dir.join("disco/01 Uno.psg"),dir.join("disco/02 dos.psg")]),Repetir::No);
        assert!(r.tocar(0));
        r.saltar(&mut [0i16;12000],3);
        assert_eq!((r.actual,r.entregadas),(Some(1),0));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Un NSF de dos canciones: la primera pone un tono y lo deja; la
    /// segunda no toca nada. (INIT guarda el numero; PLAY, la primera vez y
    /// solo en la cancion 0, enciende el pulso 1 con duracion corta.)
    fn nsf() -> Vec<u8> {
        let mut d = b"NESM\x1a\x01".to_vec();
        d.extend_from_slice(&[2, 1, 0x00, 0x80, 0x00, 0x80, 0x10, 0x80]);
        let campo = |t: &str| {
            let mut c = t.as_bytes().to_vec();
            c.resize(32, 0);
            c
        };
        d.extend(campo("Un Juego"));
        d.extend(campo("Ella"));
        d.extend(campo(""));
        d.resize(0x80, 0);
        let mut c = vec![0u8; 0x40];
        // INIT: STA $00; LDA #0; STA $01; RTS
        c[..7].copy_from_slice(&[0x85, 0x00, 0xA9, 0x00, 0x85, 0x01, 0x60]);
        // PLAY: LDA $00; BNE fin; LDA $01; BNE fin; INC $01; LDA #$9F;
        //   STA $4000; LDA #253; STA $4002; LDA #$18; STA $4003; fin: RTS
        c[0x10..0x29].copy_from_slice(&[
            0xA5, 0x00, 0xD0, 0x14, 0xA5, 0x01, 0xD0, 0x10, 0xE6, 0x01, 0xA9, 0x9F, 0x8D, 0x00, 0x40, 0xA9, 253, 0x8D, 0x02, 0x40, 0xA9, 0x18, 0x8D, 0x03,
            0x40,
        ]);
        c[0x29] = 0x60;
        d.extend(c);
        d
    }

    #[test]
    fn un_juego_entero_son_varias_entradas_y_se_cortan_solas() {
        let c = std::env::temp_dir().join(format!("wtune-prueba-nsf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&c);
        std::fs::create_dir_all(&c).unwrap();
        std::fs::write(c.join("juego.nsf"), nsf()).unwrap();
        let lista = hacer(&[c.clone()]);
        let nombres: Vec<&str> = lista.iter().map(|e| e.nombre.as_str()).collect();
        assert_eq!(nombres, ["Un Juego - 1/2", "Un Juego - 2/2"]);
        assert_eq!(lista[1].sub, Some((1, 2)));
        let m3u = c.join("orden.m3u8");
        std::fs::write(&m3u, "#EXTM3U\n#WTUNE-SUB:2\njuego.nsf\n#WTUNE-SUB:1\njuego.nsf\n#WTUNE-SUB:2\njuego.nsf\n").unwrap();
        let ordered = hacer(&[m3u]);
        assert_eq!(ordered.iter().map(|e| e.nombre.as_str()).collect::<Vec<_>>(),
                   [nombres[1], nombres[0], nombres[1]]);
        let mut r = Reproductor::nuevo(lista, Repetir::No);
        assert!(r.empezar());
        // La primera suena un momento (duracion 3 de la tabla: 2 medios
        // cuadros) y se calla: a los cuatro segundos de silencio pasa a la
        // segunda, que no suena nada y se corta a los seis.
        let mut s = vec![0i16; 2 * HZ as usize * 20];
        let n = r.rellenar(&mut s);
        assert!(n > 10 * HZ as usize && n < 11 * HZ as usize, "{n}");
        assert!(!r.hay_cancion());
        assert_eq!(r.tocadas, 2);
        // Lo que ha sonado va centrado en cero: tanto por arriba como por abajo.
        let sonado = &s[..HZ as usize / 50];
        assert!(sonado.iter().any(|v| *v > 500) && sonado.iter().any(|v| *v < -500));
        let _ = std::fs::remove_dir_all(&c);
    }

    #[test]
    fn la_lista_se_toca_seguida_y_se_repite_como_se_pida() {
        let c = carpeta("seguida");
        let mut r = Reproductor::nuevo(hacer(&[c.join("disco")]), Repetir::No);
        // Empieza por la primera que vale, saltandose la rota.
        assert!(r.empezar());
        assert_eq!(r.actual, Some(1));
        // Las tres canciones buenas son 5 + 10 + 5 cuadros = 0,4 s.
        let mut s = vec![0i16; HZ as usize * 2];
        let n = r.rellenar(&mut s);
        assert!((n as i64 - 20 * 882).abs() < 30, "{n}");
        assert_eq!(r.actual, Some(3));
        assert!(!r.hay_cancion());
        assert_eq!(r.tocadas, 3);
        // En pausa no sale nada, y al quitarla sigue.
        assert!(r.tocar(2));
        r.pausa = true;
        assert_eq!(r.rellenar(&mut s[..2000]), 0);
        r.pausa = false;
        assert_eq!(r.rellenar(&mut s[..2000]), 1000);
        // Siguiente y anterior dan la vuelta a la lista y se saltan la rota.
        assert!(r.siguiente());
        assert_eq!(r.actual, Some(3));
        assert!(r.siguiente());
        assert_eq!(r.actual, Some(1));
        assert!(r.anterior());
        assert_eq!(r.actual, Some(3));
        // Repetir la cancion: no pasa de ella. Repetir todas: no se acaba.
        r.repetir = Repetir::Una;
        assert_eq!(r.rellenar(&mut s), HZ as usize);
        assert_eq!(r.actual, Some(3));
        r.repetir = Repetir::Todas;
        assert_eq!(r.rellenar(&mut s), HZ as usize);
        assert!(r.hay_cancion());
        // Quien anda mirando la lista no pierde su sitio cuando la cancion
        // acaba y empieza otra; quien esta sobre la que suena, la sigue.
        r.repetir = Repetir::No;
        assert!(r.tocar(1));
        assert_eq!((r.cursor, r.proxima()), (1, Some(2)));
        r.rellenar(&mut s[..2 * 6 * 882]);
        assert_eq!((r.actual, r.cursor), (Some(2), 2));
        r.mover_cursor(-2);
        r.rellenar(&mut s[..2 * 11 * 882]);
        assert_eq!((r.actual, r.cursor), (Some(3), 0));
        assert_eq!((r.proxima(), r.clave(3).unwrap().1), (None, None));
        r.repetir = Repetir::Todas;
        assert_eq!(r.proxima(), Some(1));
        // Avanzar deprisa: lo que se salta cuenta como tocado, y no suena.
        r.repetir = Repetir::No;
        assert!(r.tocar(2));
        let mut desecho = vec![0i16; 2 * 882];
        r.saltar(&mut desecho, 4);
        assert!((r.segundos() - 4.0 / 50.0).abs() < 0.001 && r.actual == Some(2));
        // Lo que dura una cancion sin vuelta es lo que dice.
        assert_eq!(r.dura(2), Some(10.0 * 882.0 / HZ as f64));
        r.repetir = Repetir::Todas;
        // El cursor no se sale de la lista.
        r.mover_cursor(-50);
        assert_eq!(r.cursor, 0);
        r.mover_cursor(50);
        assert_eq!(r.cursor, 3);
        r.parar();
        assert!(!r.hay_cancion());
        assert_eq!(Repetir::de(Repetir::Todas.nombre()), Repetir::Todas);
        let _ = std::fs::remove_dir_all(&c);
    }
    #[test]
    fn shuffle_history_and_repeat(){
        let c=carpeta("shuffle");
        let mut r=Reproductor::nuevo(hacer(&[c.join("disco")]),Repetir::No);
        r.set_shuffle(true);
        assert!(r.empezar());
        let a=r.actual.unwrap();
        let b=r.proxima().unwrap();
        assert!(r.siguiente());assert_eq!(r.actual,Some(b));
        assert!(r.anterior());assert_eq!(r.actual,Some(a));
        assert!(r.siguiente());assert_eq!(r.actual,Some(b));
        assert!(r.siguiente());
        let last=r.actual.unwrap();
        assert!(a!=b&&a!=last&&b!=last&&a!=0&&b!=0&&last!=0);
        assert!(r.proxima().is_none());
        assert!(r.siguiente());assert_ne!(r.actual,Some(last));
        r.repetir=Repetir::Una;
        assert_eq!(r.actual,r.proxima());
        let curr=r.actual;
        r.rellenar(&mut vec![0;22050]);
        assert_eq!(r.actual,curr);
        r.set_shuffle(false);
        assert!(r.tocar(1)&&r.siguiente());assert_eq!(r.actual,Some(2));
        std::fs::remove_dir_all(c).unwrap();
    }
    #[test]
    fn shuffle_finishes_and_wraps(){
        let c=carpeta("shuffle-wrap");
        for mode in [Repetir::No,Repetir::Todas]{
            let mut r=Reproductor::nuevo(hacer(&[c.join("disco")]),mode);
            r.set_shuffle(true);assert!(r.empezar());
            r.rellenar(&mut vec![0;2*HZ as usize]);
            assert_eq!(r.sonando(),mode==Repetir::Todas);
            if mode==Repetir::No{assert_eq!(r.tocadas,3)}
        }
        std::fs::remove_dir_all(c).unwrap();
    }
    #[test]
    fn m3u_local_order_subtracks_and_save(){
        let c=carpeta("m3u");
        std::fs::write(c.join("disco/Música.nsf"),nsf()).unwrap();
        let p=c.join("mix.M3U8");
        std::fs::write(&p,"\u{feff}#EXTM3U\r\n#EXTINF:2,Título\r\ndisco/02 dos.psg\r\ndisco/Música.nsf\nmix.M3U8\nmissing.mp3\nhttps://example.invalid/x.mp3\ndisco\\02 dos.psg\n").unwrap();
        let items=hacer(&[p]);
        assert_eq!(items.len(),4);
        assert_eq!(items[0].nombre,"Título");
        assert_eq!(items[0].ruta,items[3].ruta);
        let r=Reproductor::nuevo(items,Repetir::No);
        let dest=playlist::save(&c,&r).unwrap();
        assert_ne!(dest,playlist::save(&c,&r).unwrap());
        let restored=hacer(&[dest]);
        assert_eq!(restored.len(),4);
        for (a,b) in restored.iter().zip(&r.lista){
            assert_eq!(a.sub,b.sub);
            assert_eq!(a.ruta.canonicalize().unwrap(),b.ruta.canonicalize().unwrap());
        }
        std::fs::remove_dir_all(c).unwrap();
    }
}
