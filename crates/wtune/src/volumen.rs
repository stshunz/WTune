//! El volumen: igualar las canciones que suenan bajas y el mando de volumen
//! de quien escucha.
//!
//! Para igualar hay que saber como de fuerte suena una cancion ANTES de que
//! suene, y eso no lo dice ningun fichero: se mide. Un hilo aparte abre su
//! propia copia de la cancion, la reproduce a toda velocidad (sin sonar) un
//! rato y mira su nivel; con eso se decide cuanto se sube. Se mide la que
//! suena y la que va detras, asi que al cambiar de cancion lo normal es que
//! ya se sepa. Si no, la cancion espera un momento a un adelanto de la
//! medida (los primeros segundos, que se miden enseguida) para empezar ya
//! en su sitio; la medida entera lo afina despues, poco a poco. Solo si ni
//! el adelanto llega a tiempo suena como viene y se sube al llegar.
//!
//! Solo se sube, nunca se baja: lo que ya suena fuerte se queda como esta.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use wtune_core::{debug, info, warn, Cancion, HZ};

/// Una cancion: su fichero y, si el fichero lleva varias, cual.
pub type Clave = (PathBuf, Option<u32>);

/// El nivel (la media cuadratica de sus tramos fuertes) al que se lleva una
/// cancion: unos 13 dB por debajo del tope.
const OBJETIVO: f64 = 7000.0;
/// Lo mas que se sube una cancion.
const SUBIDA_MAXIMA: f64 = 6.0;
/// Cuanto se deja pasar el pico por encima del tope: lo que sobra lo recoge
/// el limitador, que redondea en vez de cortar.
const HOLGURA_DE_PICO: f64 = 1.4;
/// Lo que se mide de cada cancion, desde su principio.
const SEGUNDOS_MEDIDOS: usize = 20;
/// Lo que se mide antes de dar un primer nivel, provisional: con el ya se
/// puede empezar a sonar casi en su sitio, sin esperar a la medida entera.
const SEGUNDOS_DE_ADELANTO: usize = 3;
/// Lo mas que espera una cancion a su primera medida antes de empezar a
/// sonar como viene.
pub const ESPERA_MAXIMA: std::time::Duration = std::time::Duration::from_millis(1500);
/// Cada tramo del que se saca un nivel: cuatro decimas de segundo.
const TRAMO: usize = HZ as usize * 4 / 10;
/// Por debajo de esto un tramo es silencio y no cuenta.
const SILENCIO: f64 = 40.0;
/// A partir de aqui el limitador empieza a redondear.
const RODILLA: f64 = 24000.0;

/// Lo que se ha medido de una cancion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Medida {
    /// El nivel de sus tramos fuertes (el que deja por debajo a nueve de
    /// cada diez).
    pub nivel: f64,
    pub pico: f64,
}

/// Mide una cancion desde donde este. `sigue` se pregunta cada decima de
/// segundo de musica: si dice que no, se deja (`Err`). `Ok(None)` es una
/// cancion que no suena.
#[cfg(test)]
pub fn medir(c: &mut dyn Cancion, sigue: &dyn Fn() -> bool) -> Result<Option<Medida>, ()> {
    medir_con(c, sigue, &mut |_| {})
}

/// El nivel de una lista de tramos: el que deja por debajo a nueve de cada
/// diez de los que no son silencio.
fn nivel_de(niveles: &[f64]) -> Option<f64> {
    let mut n: Vec<f64> = niveles.iter().copied().filter(|n| *n > SILENCIO).collect();
    if n.is_empty() {
        return None;
    }
    n.sort_by(|a, b| a.total_cmp(b));
    Some(n[(n.len() * 9 / 10).min(n.len() - 1)])
}

/// Como `medir`, pero a los pocos segundos de musica da un adelanto de la
/// medida (si para entonces ha sonado algo).
pub fn medir_con(c: &mut dyn Cancion, sigue: &dyn Fn() -> bool, adelanto: &mut dyn FnMut(Medida)) -> Result<Option<Medida>, ()> {
    let mut adelantada = false;
    let mut filtro = [crate::lista::PasoAlto::default(); 2];
    let mut trozo = vec![0i16; HZ as usize / 10 * 2];
    let (mut niveles, mut suma, mut en_tramo, mut pico) = (Vec::new(), 0f64, 0usize, 0f64);
    let mut hechas = 0usize;
    while hechas < SEGUNDOS_MEDIDOS * HZ as usize {
        if !sigue() {
            return Err(());
        }
        let n = c.tocar(&mut trozo);
        for par in trozo[..n * 2].chunks_exact(2) {
            let (l, r) = (filtro[0].pasar(par[0]) as f64, filtro[1].pasar(par[1]) as f64);
            suma += (l * l + r * r) / 2.0;
            pico = pico.max(l.abs()).max(r.abs());
            en_tramo += 1;
            if en_tramo == TRAMO {
                niveles.push((suma / TRAMO as f64).sqrt());
                suma = 0.0;
                en_tramo = 0;
            }
        }
        hechas += n;
        if !adelantada && hechas >= SEGUNDOS_DE_ADELANTO * HZ as usize {
            adelantada = true;
            if let Some(nivel) = nivel_de(&niveles) {
                adelanto(Medida { nivel, pico });
            }
        }
        if n < trozo.len() / 2 {
            break;
        }
    }
    // Una cancion mas corta que un tramo: lo que haya.
    if niveles.is_empty() && en_tramo > 0 {
        niveles.push((suma / en_tramo as f64).sqrt());
    }
    Ok(nivel_de(&niveles).map(|nivel| Medida { nivel, pico }))
}

/// Cuanto se sube una cancion con esa medida.
pub fn subida(m: &Medida) -> f64 {
    let por_nivel = (OBJETIVO / m.nivel.max(1.0)).min(SUBIDA_MAXIMA);
    let por_pico = HOLGURA_DE_PICO * 32767.0 / m.pico.max(1.0);
    por_nivel.min(por_pico).max(1.0)
}

struct Compartido {
    /// Las que interesan ahora (la que suena y la que viene). Lo demas no
    /// se mide, y lo que se estuviera midiendo se deja.
    quiero: Mutex<Vec<Clave>>,
    despierta: Condvar,
    hechas: Mutex<HashMap<Clave, f64>>,
    cerrar: AtomicBool,
}

/// El que mide las canciones en su hilo.
pub struct Igualador {
    c: Arc<Compartido>,
    hilo: Option<std::thread::JoinHandle<()>>,
}

impl Igualador {
    pub fn nuevo() -> Igualador {
        let c = Arc::new(Compartido { quiero: Mutex::new(Vec::new()), despierta: Condvar::new(), hechas: Mutex::new(HashMap::new()), cerrar: AtomicBool::new(false) });
        let suyo = c.clone();
        let hilo = std::thread::Builder::new().name("wtune-volumen".into()).spawn(move || medidor(&suyo));
        if let Err(e) = &hilo {
            warn!("volumen", "no se puede abrir el hilo que mide el volumen: {e}. Las canciones sonaran como vienen");
        }
        Igualador { c, hilo: hilo.ok() }
    }

    /// Dice cuales interesan a partir de ahora.
    pub fn pedir(&self, claves: Vec<Clave>) {
        if let Ok(mut q) = self.c.quiero.lock() {
            *q = claves;
        }
        self.c.despierta.notify_all();
    }

    /// Cuanto se sube una cancion, si ya se ha medido.
    pub fn de(&self, clave: &Clave) -> Option<f64> {
        self.c.hechas.lock().ok()?.get(clave).copied()
    }

}

impl Drop for Igualador {
    fn drop(&mut self) {
        self.c.cerrar.store(true, Ordering::Relaxed);
        self.pedir(Vec::new());
        if let Some(h) = self.hilo.take() {
            let _ = h.join();
        }
    }
}

/// Deja al hilo que la llama con la prioridad mas baja: lo que hace (medir
/// canciones, leer caratulas) no corre prisa, y no puede quitarle el
/// procesador a quien hace el sonido en una maquina con pocos nucleos.
pub fn sin_prisa(quien: &str) {
    extern "C" {
        fn setpriority(which: std::os::raw::c_int, who: std::os::raw::c_uint, prio: std::os::raw::c_int) -> std::os::raw::c_int;
    }
    // En Linux, «este proceso» (0, 0) dicho desde un hilo es solo ese hilo.
    let r = unsafe { setpriority(0, 0, 19) };
    if r == 0 {
        debug!("hilos", "el hilo de {quien} va con la prioridad mas baja");
    } else {
        warn!("hilos", "no se ha podido bajar la prioridad del hilo de {quien}: {}", std::io::Error::last_os_error());
    }
}

fn medidor(c: &Compartido) {
    sin_prisa("medir el volumen");
    loop {
        // La primera de las que interesan que aun no se haya medido.
        let clave = {
            let Ok(mut q) = c.quiero.lock() else { return };
            loop {
                if c.cerrar.load(Ordering::Relaxed) {
                    return;
                }
                let hechas = c.hechas.lock().map(|h| q.iter().find(|k| !h.contains_key(*k)).cloned());
                match hechas {
                    Ok(Some(k)) => break k,
                    Ok(None) => {}
                    Err(_) => return,
                }
                q = match c.despierta.wait(q) {
                    Ok(q) => q,
                    Err(_) => return,
                };
            }
        };
        let antes = std::time::Instant::now();
        let sigue = || !c.cerrar.load(Ordering::Relaxed) && c.quiero.lock().map(|q| q.contains(&clave)).unwrap_or(false);
        let abierta = crate::lista::open_path(&clave.0);
        let resultado = match abierta {
            Ok(mut cancion) => {
                if let Some(n) = clave.1 {
                    cancion.elegir(n);
                }
                // El adelanto se apunta ya: la cancion puede empezar con
                // el, y la medida entera lo afina despues.
                medir_con(cancion.as_mut(), &sigue, &mut |m| {
                    let s = subida(&m);
                    debug!("volumen", "'{}': adelanto a los {:.0} ms: nivel {:.0}, pico {:.0} -> x{s:.2}", clave.0.display(), antes.elapsed().as_secs_f64() * 1000.0, m.nivel, m.pico);
                    if let Ok(mut h) = c.hechas.lock() {
                        h.insert(clave.clone(), s);
                    }
                })
            }
            Err(e) => {
                debug!("volumen", "'{}' no se puede medir: {e}", clave.0.display());
                Ok(None)
            }
        };
        let cuanto = match resultado {
            // Se ha dejado a medias porque ya no interesa: no se apunta.
            Err(()) => {
                debug!("volumen", "'{}': medida dejada a medias (ya no interesa)", clave.0.display());
                continue;
            }
            Ok(None) => 1.0,
            Ok(Some(m)) => {
                let s = subida(&m);
                info!(
                    "volumen",
                    "'{}'{}: nivel {:.0}, pico {:.0} -> se sube x{s:.2} (medido en {:.0} ms)",
                    clave.0.display(),
                    clave.1.map(|n| format!(" (cancion {})", n + 1)).unwrap_or_default(),
                    m.nivel,
                    m.pico,
                    antes.elapsed().as_secs_f64() * 1000.0
                );
                s
            }
        };
        if let Ok(mut h) = c.hechas.lock() {
            // Que no crezca sin fin en una sesion larga.
            if h.len() > 4000 {
                h.clear();
            }
            h.insert(clave, cuanto);
        }
    }
}

/// Lo ultimo antes de la tarjeta de sonido: la subida de la cancion y el
/// volumen de quien escucha, cambiando poco a poco para que no se note el
/// escalon, y un limitador que redondea lo que se pase del tope.
pub struct Salida {
    ahora: f64,
}

impl Default for Salida {
    fn default() -> Salida {
        Salida { ahora: 1.0 }
    }
}

/// El volumen de quien escucha (de 0 a 100) como multiplicador: al cuadrado,
/// que es como lo nota el oido.
pub fn de_usuario(volumen: u32) -> f64 {
    let v = volumen.min(100) as f64 / 100.0;
    v * v
}

impl Salida {
    /// Pone el nivel de golpe (al empezar otra cancion).
    pub fn poner(&mut self, cuanto: f64) {
        self.ahora = cuanto;
    }

    #[cfg(test)]
    pub fn ahora(&self) -> f64 {
        self.ahora
    }

    /// Aplica el nivel a un bloque, acercandose a `objetivo`.
    pub fn aplicar(&mut self, bloque: &mut [i16], objetivo: f64) {
        // Sin nada que hacer, las muestras pasan sin tocar.
        if self.ahora == 1.0 && objetivo == 1.0 {
            return;
        }
        // Llega en unas dos decimas de segundo.
        let k = 1.0 / (0.07 * HZ as f64);
        for par in bloque.chunks_exact_mut(2) {
            self.ahora += (objetivo - self.ahora) * k;
            par[0] = limitar(par[0] as f64 * self.ahora);
            par[1] = limitar(par[1] as f64 * self.ahora);
        }
        if (self.ahora - objetivo).abs() < 0.0005 {
            self.ahora = objetivo;
        }
    }
}

/// Hasta la rodilla, tal cual; por encima se va redondeando hasta el tope
/// sin llegar a cortarse.
pub(crate) fn limitar(x: f64) -> i16 {
    let a = x.abs();
    if a <= RODILLA {
        return x as i16;
    }
    let sitio = 32767.0 - RODILLA;
    let y = RODILLA + sitio * ((a - RODILLA) / sitio).tanh();
    (y.copysign(x)) as i16
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use wtune_core::Ficha;

    /// Una onda cuadrada de la altura que se diga, con un silencio delante.
    struct Cuadrada {
        ficha: Ficha,
        alto: i16,
        dadas: usize,
        dura: usize,
    }

    impl Cancion for Cuadrada {
        fn ficha(&self) -> &Ficha {
            &self.ficha
        }
        fn tocar(&mut self, salida: &mut [i16]) -> usize {
            let n = (salida.len() / 2).min(self.dura - self.dadas);
            for (i, par) in salida[..n * 2].chunks_exact_mut(2).enumerate() {
                let t = self.dadas + i;
                let v = if t < HZ as usize {
                    0
                } else if (t / 50) % 2 == 0 {
                    self.alto
                } else {
                    -self.alto
                };
                par[0] = v;
                par[1] = v;
            }
            self.dadas += n;
            n
        }
        fn reiniciar(&mut self) {
            self.dadas = 0;
        }
    }

    fn cuadrada(alto: i16, segundos: usize) -> Cuadrada {
        Cuadrada { ficha: Ficha::default(), alto, dadas: 0, dura: segundos * HZ as usize }
    }

    #[test]
    fn se_mide_el_nivel_sin_contar_el_silencio_y_se_sube_lo_justo() {
        // Una cancion floja: onda cuadrada de 1000 (su nivel es su altura).
        let m = medir(&mut cuadrada(1000, 5), &|| true).unwrap().unwrap();
        assert!((m.nivel - 1000.0).abs() < 60.0 && (m.pico - 1000.0).abs() < 200.0, "{m:?}");
        // Se sube hasta el tope de subida, no mas.
        assert_eq!(subida(&m), SUBIDA_MAXIMA);
        // Una mediana llega al objetivo.
        let m = medir(&mut cuadrada(3500, 5), &|| true).unwrap().unwrap();
        assert!((subida(&m) * m.nivel - OBJETIVO).abs() < 5.0);
        // Una que ya suena fuerte no se toca, ni se baja.
        let m = medir(&mut cuadrada(20000, 5), &|| true).unwrap().unwrap();
        assert_eq!(subida(&m), 1.0);
        // Poco nivel pero mucho pico (un golpe): manda el pico.
        assert!((subida(&Medida { nivel: 500.0, pico: 30000.0 }) - 1.4 * 32767.0 / 30000.0).abs() < 1e-9);
        // Callada entera: nada que medir. Y si se dice que no siga, se deja.
        assert_eq!(medir(&mut cuadrada(0, 3), &|| true), Ok(None));
        assert_eq!(medir(&mut cuadrada(1000, 3), &|| false), Err(()));
        // A los tres segundos de musica da un adelanto, que aqui (una onda
        // que no cambia) ya es la medida.
        let mut adelantos = Vec::new();
        let entera = medir_con(&mut cuadrada(1000, 8), &|| true, &mut |m| adelantos.push(m)).unwrap().unwrap();
        assert_eq!(adelantos.len(), 1);
        assert!((adelantos[0].nivel - entera.nivel).abs() < 1.0, "{adelantos:?} {entera:?}");
        // Una cancion mas corta que eso no lo da; ni una que aun no suena.
        let mut n = 0;
        medir_con(&mut cuadrada(1000, 2), &|| true, &mut |_| n += 1).unwrap();
        medir_con(&mut cuadrada(0, 5), &|| true, &mut |_| n += 1).unwrap();
        assert_eq!(n, 0);
        // No se mide mas que el principio, dure lo que dure.
        let mut larga = cuadrada(1000, 600);
        medir(&mut larga, &|| true).unwrap();
        assert_eq!(larga.dadas, SEGUNDOS_MEDIDOS * HZ as usize);
    }

    #[test]
    fn la_salida_sube_poco_a_poco_no_toca_lo_que_no_hay_que_tocar_y_no_corta() {
        let mut s = Salida::default();
        let original: Vec<i16> = (0..2000).map(|i| (i * 37 % 30000) as i16 - 15000).collect();
        let mut b = original.clone();
        s.aplicar(&mut b, 1.0);
        assert_eq!(b, original);
        // A subir x3: empieza casi como estaba y acaba en x3.
        let mut b = vec![1000i16; HZ as usize * 2];
        s.aplicar(&mut b, 3.0);
        assert!(b[0] < 1010 && b[HZ as usize / 2] > 2500 && *b.last().unwrap() >= 2999, "{} {}", b[0], b[HZ as usize / 2]);
        assert_eq!(s.ahora(), 3.0);
        // Lo que se pasa del tope se redondea: crece siempre y no llega a el.
        let v: Vec<i16> = [20000.0, 24000.0, 28000.0, 40000.0, 90000.0].iter().map(|x| limitar(*x)).collect();
        assert_eq!((v[0], v[1]), (20000, 24000));
        assert!(v[2] > 27000 && v[2] < 28000 && v[3] > v[2] && v[4] > v[3] && v[4] > 32000, "{v:?}");
        assert_eq!(limitar(-90000.0), -v[4]);
        // El mando de volumen: al cuadrado.
        assert_eq!((de_usuario(100), de_usuario(50), de_usuario(0), de_usuario(900)), (1.0, 0.25, 0.0, 1.0));
    }

    #[test]
    fn el_hilo_mide_lo_que_se_le_pide() {
        let c = std::env::temp_dir().join(format!("wtune-prueba-volumen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&c);
        std::fs::create_dir_all(&c).unwrap();
        // Un PSG con un tono a volumen bajo (4 de 15) durante un segundo.
        let mut d = b"PSG\x1a".to_vec();
        d.extend_from_slice(&[0; 12]);
        d.extend_from_slice(&[0, 200, 7, 0xFE, 8, 4]);
        d.extend(std::iter::repeat(0xFF).take(50));
        let ruta = c.join("flojo.psg");
        std::fs::write(&ruta, d).unwrap();
        let ig = Igualador::nuevo();
        let clave: Clave = (ruta, None);
        assert_eq!(ig.de(&clave), None);
        ig.pedir(vec![clave.clone(), (c.join("no-esta.psg"), None)]);
        let antes = std::time::Instant::now();
        while (ig.de(&clave).is_none() || ig.de(&(c.join("no-esta.psg"), None)).is_none()) && antes.elapsed().as_secs() < 20 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(ig.de(&clave).unwrap() > 1.5, "{:?}", ig.de(&clave));
        // La que no se puede abrir se queda como viene, y no se reintenta.
        assert_eq!(ig.de(&(c.join("no-esta.psg"), None)), Some(1.0));
        drop(ig);
        let _ = std::fs::remove_dir_all(&c);
    }
}
