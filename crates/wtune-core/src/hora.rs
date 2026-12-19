//! La hora de la maquina: desfase local, calendario y formato.
//!
//! Sin dependencias ni libc. El desfase horario sale de los ficheros de zona
//! del sistema (`/etc/localtime`, formato TZif), que es lo que lee cualquier
//! programa: asi el reloj de WStation ensena la misma hora que el escritorio,
//! con horario de verano incluido y sin pedirle nada al usuario.
//!
//! El formato copia al pie de la letra lo que hacen ES-DE y Batocera:
//!
//!   * Batocera (`ClockComponent`): `%I:%M %p` con el reloj de 12 horas y
//!     `%H:%M` con el de 24.
//!   * ES-DE (elemento `clock`): el tema manda su propio `format`, con las
//!     mismas marcas de `strftime` que documentan: `%Y`, `%m`, `%d`, `%H`,
//!     `%M` y `%S`.
//!
//! Para las pruebas hay dos valvulas, que ademas sirven para mirar un fallo
//! sin tocar el reloj de la maquina:
//!
//!   * `WTUNE_HORA`: segundos desde 1970, la hora que se da por buena.
//!   * `WTUNE_DESFASE`: segundos de desfase con UTC, en vez del de la zona.


use std::sync::OnceLock;

/// Segundos desde 1970 (UTC).
pub fn ahora() -> i64 {
    if let Ok(v) = std::env::var("WTUNE_HORA") {
        if let Ok(n) = v.trim().parse::<i64>() {
            return n;
        }
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Cuanto hay que sumarle a UTC para tener la hora de aqui, en segundos.
///
/// Depende del momento: el mismo sitio va a +1 en invierno y a +2 en verano,
/// asi que la tabla de la zona se busca por la fecha que se pregunta.
pub fn desfase_local(ts: i64) -> i32 {
    if let Ok(v) = std::env::var("WTUNE_DESFASE") {
        if let Ok(n) = v.trim().parse::<i32>() {
            return n;
        }
    }
    let tabla = zona();
    let mut d = 0;
    for (desde, off) in tabla.iter() {
        if *desde <= ts {
            d = *off;
        } else {
            break;
        }
    }
    d
}

/// La tabla de la zona, leida una sola vez.
fn zona() -> &'static Vec<(i64, i32)> {
    static TABLA: OnceLock<Vec<(i64, i32)>> = OnceLock::new();
    TABLA.get_or_init(|| {
        for ruta in rutas_de_zona() {
            match std::fs::read(&ruta) {
                Ok(datos) => match leer_tzif(&datos) {
                    Some(t) => {
                        debug!(
                            "hora",
                            "zona horaria de {}: {} cambios de horario",
                            ruta.display(),
                            t.len().saturating_sub(1)
                        );
                        return t;
                    }
                    None => warn!("hora", "{} no parece un fichero TZif", ruta.display()),
                },
                Err(e) => debug!("hora", "no se pudo leer {}: {e}", ruta.display()),
            }
        }
        warn!(
            "hora",
            "sin fichero de zona horaria: el reloj ira en UTC. \
             Se puede forzar el desfase con WTUNE_DESFASE (en segundos)"
        );
        vec![(i64::MIN, 0)]
    })
}

/// Donde buscar la zona, en orden. `TZ` manda si trae un nombre de zona
/// («Europe/Madrid», con o sin dos puntos delante), que es como se escribe
/// casi siempre; si trae la forma larga de POSIX («CET-1CEST,M3.5.0»), no
/// casa con ningun fichero y se cae en el enlace del sistema.
fn rutas_de_zona() -> Vec<std::path::PathBuf> {
    let mut v = Vec::new();
    if let Ok(tz) = std::env::var("TZ") {
        let n = tz.trim().trim_start_matches(':');
        // Nada de subir por el arbol con «..»: esto acaba en una ruta de
        // fichero y viene del entorno.
        let limpio = !n.is_empty()
            && !n.contains("..")
            && n.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '+'));
        if limpio {
            if n.starts_with('/') {
                v.push(std::path::PathBuf::from(n));
            } else {
                v.push(std::path::Path::new("/usr/share/zoneinfo").join(n));
                v.push(std::path::Path::new("/etc/zoneinfo").join(n));
            }
        }
    }
    v.push(std::path::PathBuf::from("/etc/localtime"));
    v.push(std::path::PathBuf::from("/usr/share/zoneinfo/localtime"));
    v
}

/// Lee un fichero TZif y devuelve los cambios de horario: desde cuando vale
/// cada desfase, en orden.
///
/// El fichero trae dos bloques: el viejo con fechas de 32 bits y, en la
/// version 2 y siguientes, otro igual con fechas de 64 bits. Se usa el
/// segundo si esta, que es el que llega mas lejos.
fn leer_tzif(d: &[u8]) -> Option<Vec<(i64, i32)>> {
    let (primero, fin) = bloque(d, 0, 4)?;
    if d.get(4).copied().unwrap_or(b'1') >= b'2' {
        if let Some((segundo, _)) = bloque(d, fin, 8) {
            if !segundo.is_empty() {
                return Some(segundo);
            }
        }
    }
    Some(primero)
}

/// Un bloque del TZif. `tam` es el tamano de cada fecha: 4 u 8 bytes.
/// Devuelve los cambios y donde acaba el bloque.
fn bloque(d: &[u8], off: usize, tam: usize) -> Option<(Vec<(i64, i32)>, usize)> {
    if d.len() < off + 44 || d.get(off..off + 4)? != b"TZif" {
        return None;
    }
    let u32en = |p: usize| -> Option<usize> {
        let b = d.get(p..p + 4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    let isutcnt = u32en(off + 20)?;
    let isstdcnt = u32en(off + 24)?;
    let leapcnt = u32en(off + 28)?;
    let timecnt = u32en(off + 32)?;
    let typecnt = u32en(off + 36)?;
    let charcnt = u32en(off + 40)?;
    if typecnt == 0 {
        return None;
    }
    let mut p = off + 44;
    let mut fechas = Vec::with_capacity(timecnt);
    for i in 0..timecnt {
        let b = d.get(p + i * tam..p + i * tam + tam)?;
        let t = if tam == 4 {
            i32::from_be_bytes([b[0], b[1], b[2], b[3]]) as i64
        } else {
            i64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
        };
        fechas.push(t);
    }
    p += timecnt * tam;
    let indices = d.get(p..p + timecnt)?.to_vec();
    p += timecnt;
    // Cada tipo: desfase con UTC (4 bytes), si es horario de verano (1) y en
    // que letra del monton de nombres empieza su abreviatura (1).
    let mut tipos = Vec::with_capacity(typecnt);
    for i in 0..typecnt {
        let b = d.get(p + i * 6..p + i * 6 + 6)?;
        tipos.push((
            i32::from_be_bytes([b[0], b[1], b[2], b[3]]),
            b[4] != 0,
        ));
    }
    p += typecnt * 6 + charcnt + leapcnt * (tam + 4) + isstdcnt + isutcnt;
    // Antes del primer cambio vale el primer tipo que NO sea horario de
    // verano, que es la regla de la biblioteca de C.
    let base = tipos
        .iter()
        .find(|(_, verano)| !*verano)
        .map(|(o, _)| *o)
        .unwrap_or(tipos[0].0);
    let mut v = Vec::with_capacity(timecnt + 1);
    v.push((i64::MIN, base));
    for (i, f) in fechas.iter().enumerate() {
        let t = indices.get(i).copied().unwrap_or(0) as usize;
        if let Some((o, _)) = tipos.get(t) {
            v.push((*f, *o));
        }
    }
    Some((v, p))
}

/// Ano, mes, dia, hora, minuto y segundo de una marca de tiempo ya local.
///
/// Es el `civil_from_days` de Howard Hinnant, el mismo que usa el resto del
/// programa para las fechas de los gamelists.
pub fn partes(local: i64) -> (i64, u32, u32, u32, u32, u32) {
    let dias = local.div_euclid(86_400);
    let resto = local.rem_euclid(86_400);
    let (h, mi, s) = (resto / 3600, (resto % 3600) / 60, resto % 60);
    let z = dias + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mes = if mp < 10 { mp + 3 } else { mp - 9 };
    let anio = if mes <= 2 { y + 1 } else { y };
    (anio, mes as u32, d as u32, h as u32, mi as u32, s as u32)
}

/// Escribe una hora con las marcas de `strftime` que documentan ES-DE y
/// Batocera para la propiedad `format` del reloj.
pub fn con_formato(ts: i64, formato: &str) -> String {
    con_formato_desfase(ts, desfase_local(ts), formato)
}

/// Igual, pero con el desfase dado. Aparte para poder probarlo sin depender
/// de la zona horaria de la maquina donde corran las pruebas.
pub fn con_formato_desfase(ts: i64, desfase: i32, formato: &str) -> String {
    let (anio, mes, dia, h, mi, s) = partes(ts + desfase as i64);
    let h12 = match h % 12 {
        0 => 12,
        n => n,
    };
    let mut salida = String::with_capacity(formato.len() + 8);
    let mut it = formato.chars().peekable();
    while let Some(c) = it.next() {
        if c != '%' {
            salida.push(c);
            continue;
        }
        match it.next() {
            Some('Y') => salida.push_str(&format!("{anio:04}")),
            Some('y') => salida.push_str(&format!("{:02}", anio.rem_euclid(100))),
            Some('m') => salida.push_str(&format!("{mes:02}")),
            Some('d') => salida.push_str(&format!("{dia:02}")),
            Some('H') => salida.push_str(&format!("{h:02}")),
            Some('M') => salida.push_str(&format!("{mi:02}")),
            Some('S') => salida.push_str(&format!("{s:02}")),
            // `%I` y `%p` no estan en la documentacion del tema, pero son las
            // que usa Batocera para su reloj de 12 horas: si un tema las
            // escribe, se entienden igual.
            Some('I') => salida.push_str(&format!("{h12:02}")),
            Some('p') => salida.push_str(if h < 12 { "AM" } else { "PM" }),
            Some('%') => salida.push('%'),
            // Una marca que no se conoce se deja tal cual: asi se ve en
            // pantalla que el tema pide algo que no hacemos, en vez de
            // desaparecer sin mas.
            Some(otra) => {
                salida.push('%');
                salida.push(otra);
            }
            None => salida.push('%'),
        }
    }
    salida
}

/// El reloj del programa, como en Batocera: `%I:%M %p` o `%H:%M`.
pub fn texto_reloj(ts: i64, doce_horas: bool) -> String {
    con_formato(ts, formato_reloj(doce_horas))
}

/// El formato que toca segun el modo. Esta aparte porque el tema puede
/// mandar el suyo y entonces este no se usa.
pub fn formato_reloj(doce_horas: bool) -> &'static str {
    if doce_horas {
        "%I:%M %p"
    } else {
        "%H:%M"
    }
}

/// Si la maquina tiene la hora puesta.
///
/// Batocera solo ensena el reloj si el ano es mayor que 2000: hay maquinas
/// sin pila que arrancan en 1970 y ahi la hora no significa nada. Se copia
/// tal cual, que el caso es real en placas pequenas.
pub fn hora_creible(ts: i64) -> bool {
    partes(ts + desfase_local(ts) as i64).0 > 2000
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Las dos formas de Batocera, con una hora conocida.
    #[test]
    fn el_reloj_sale_en_24_y_en_12_horas() {
        // 21 de julio de 1991, 13:05:09 UTC.
        let t = 680_101_509;
        assert_eq!(con_formato_desfase(t, 0, "%H:%M"), "13:05");
        assert_eq!(con_formato_desfase(t, 0, "%I:%M %p"), "01:05 PM");
        assert_eq!(con_formato_desfase(t, 0, "%Y-%m-%d"), "1991-07-21");
        assert_eq!(con_formato_desfase(t, 0, "%H:%M:%S"), "13:05:09");
        // Con el desfase de Madrid en verano, dos horas mas.
        assert_eq!(con_formato_desfase(t, 7200, "%H:%M"), "15:05");
    }

    /// La medianoche y el mediodia son los dos sitios donde el reloj de 12
    /// horas se equivoca si se hace a lo tonto: las doce no son las cero.
    #[test]
    fn las_doce_no_son_las_cero() {
        // 1 de enero de 2020, 00:30 UTC.
        let medianoche = 1_577_838_600;
        assert_eq!(con_formato_desfase(medianoche, 0, "%I:%M %p"), "12:30 AM");
        assert_eq!(con_formato_desfase(medianoche, 0, "%H:%M"), "00:30");
        // Y doce horas despues.
        let mediodia = medianoche + 12 * 3600;
        assert_eq!(con_formato_desfase(mediodia, 0, "%I:%M %p"), "12:30 PM");
        assert_eq!(con_formato_desfase(mediodia, 0, "%H:%M"), "12:30");
    }

    /// Un formato con marcas raras no se come el texto del tema.
    #[test]
    fn lo_que_no_se_entiende_se_queda_escrito() {
        let t = 680_101_509;
        assert_eq!(con_formato_desfase(t, 0, "%H h %Q"), "13 h %Q");
        assert_eq!(con_formato_desfase(t, 0, "100%%"), "100%");
    }

    /// Una maquina sin hora puesta arranca en 1970 y ahi no hay reloj que
    /// ensenar.
    #[test]
    fn sin_hora_puesta_no_hay_reloj() {
        assert!(!hora_creible(0));
        assert!(hora_creible(1_700_000_000));
    }
}
