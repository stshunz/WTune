//! Pruebas del lector y del reproductor de AHX y HVL.
use super::*;

/// Arma un fichero AHX o HVL de mentira.
///
/// `notas` son (fila, nota, instrumento, fx, param) de la pista 1, y el
/// instrumento 1 lleva la envolvente y la lista que se digan.
pub struct Constructor {
    pub hvl: bool,
    pub canales: usize,
    pub largo_pista: usize,
    pub posiciones: Vec<Vec<(u8, i8)>>,
    pub pasos: Vec<(usize, u8, u8, u8, u8)>,
    pub instrumentos: Vec<(i32, i32, Vec<(u8, u8, u8, u8, u8)>)>,
    pub titulo: String,
    pub tempo: u8,
    /// La nota que pone el primer paso de la lista del instrumento.
    pub lista_nota: u8,
}

impl Default for Constructor {
    fn default() -> Constructor {
        Constructor {
            hvl: false,
            canales: 4,
            largo_pista: 8,
            posiciones: vec![vec![(1, 0), (0, 0), (0, 0), (0, 0)]],
            // Una nota en la fila 0 con el instrumento 1, y el tempo en la
            // misma fila para que no haga falta tocarlo luego.
            pasos: vec![(0, 25, 1, 0, 0)],
            // (volumen, largo de onda, lista) con la onda 1 (triangulo).
            instrumentos: vec![(0x40, 0, vec![(0, 0, 1, 0, 0)])],
            titulo: "Prueba".into(),
            tempo: 6,
            lista_nota: 0,
        }
    }
}

impl Constructor {
    pub fn armar(&self) -> Vec<u8> {
        let mut d: Vec<u8> = Vec::new();
        let cab = if self.hvl { 16usize } else { 14 };
        d.extend_from_slice(if self.hvl { b"HVL" } else { b"THX" });
        d.push(if self.hvl { 1 } else { 2 });
        d.extend_from_slice(&[0, 0]); // el sitio del nombre, luego
        let posn = self.posiciones.len();
        d.push((((posn >> 8) & 0x0f) as u8) | 0x20); // multiplicador 2... no: bits 5-6
        d[6] = ((posn >> 8) & 0x0f) as u8; // multiplicador 1 (bits 5-6 a cero)
        d.push((posn & 0xff) as u8);
        if self.hvl {
            d.push((((self.canales - 4) as u8) << 2) | 0);
            d.push(0);
        } else {
            d.push(0);
            d.push(0);
        }
        d.push(self.largo_pista as u8);
        d.push(1); // la pista mas alta: 0 y 1
        d.push(self.instrumentos.len() as u8);
        d.push(0); // sin subcanciones
        if self.hvl {
            d.push(100); // ganancia
            d.push(0); // estereo
        }
        assert_eq!(d.len(), cab);
        // Las posiciones.
        for fila in &self.posiciones {
            for n in 0..self.canales {
                let (p, t) = fila.get(n).copied().unwrap_or((0, 0));
                d.push(p);
                d.push(t as u8);
            }
        }
        // Las pistas: la 0 vacia y la 1 con lo que se haya dicho.
        for pista in 0..2usize {
            for fila in 0..self.largo_pista {
                let paso = if pista == 1 {
                    self.pasos.iter().find(|p| p.0 == fila).copied()
                } else {
                    None
                };
                let (nota, ins, fx, param) = paso.map(|p| (p.1, p.2, p.3, p.4)).unwrap_or((0, 0, 0, 0));
                if self.hvl {
                    if nota == 0 && ins == 0 && fx == 0 && param == 0 {
                        d.push(0x3f);
                    } else {
                        d.push(nota);
                        d.push(ins);
                        d.push(fx << 4);
                        d.push(param);
                        d.push(0);
                    }
                } else {
                    d.push((nota << 2) | (ins >> 4));
                    d.push(((ins & 0x0f) << 4) | (fx & 0x0f));
                    d.push(param);
                }
            }
        }
        // Los instrumentos.
        for (vol, largo, lista) in &self.instrumentos {
            let mut b = vec![0u8; 22];
            b[0] = *vol as u8;
            b[1] = *largo as u8; // largo de onda, velocidad de filtro 0
            b[2] = 1; // un cuadro de ataque
            b[3] = *vol as u8; // hasta el volumen entero
            b[6] = 60; // sostenido largo
            b[12] = 1; // filtro bajo
            b[19] = 31; // filtro alto
            b[20] = 1; // velocidad de la lista
            b[21] = lista.len() as u8;
            d.extend_from_slice(&b);
            for (fx0, fx1, onda, p0, p1) in lista {
                if self.hvl {
                    d.push(fx0 & 0x0f);
                    d.push(((fx1 & 0x0f) << 3) | (onda & 7));
                    d.push(self.lista_nota & 0x3f);
                    d.push(*p0);
                    d.push(*p1);
                } else {
                    d.push(((fx0 & 7) << 2) | ((fx1 & 7) << 5) | ((onda >> 1) & 3));
                    d.push(((onda & 1) << 7) | (self.lista_nota & 0x3f));
                    d.push(*p0);
                    d.push(*p1);
                }
            }
        }
        // Los nombres.
        let donde = d.len();
        d[4] = (donde >> 8) as u8;
        d[5] = (donde & 0xff) as u8;
        d.extend_from_slice(self.titulo.as_bytes());
        d.push(0);
        for n in 0..self.instrumentos.len() {
            d.extend_from_slice(format!("ins{n}").as_bytes());
            d.push(0);
        }
        d
    }
}

pub fn ahx_de_prueba() -> Vec<u8> {
    Constructor::default().armar()
}

pub fn hvl_de_prueba() -> Vec<u8> {
    Constructor {
        hvl: true,
        canales: 6,
        posiciones: vec![vec![(1, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0)]],
        ..Constructor::default()
    }
    .armar()
}

/// Toca `segundos` y devuelve las muestras.
fn tocar(d: &[u8], segundos: f32) -> Vec<i16> {
    let mut c = Ahx::abrir(d).unwrap();
    let pares = (HZ as f32 * segundos) as usize;
    let mut v = vec![0i16; pares * 2];
    let hechos = c.tocar(&mut v);
    v.truncate(hechos * 2);
    v
}

/// La frecuencia que mas suena, mirando los cruces por cero.
fn frecuencia(v: &[i16]) -> f64 {
    let mono: Vec<f64> = v.chunks_exact(2).map(|p| (p[0] as f64 + p[1] as f64) / 2.0).collect();
    // Se deja fuera el principio (el ataque) y se cuentan los cruces.
    let desde = mono.len() / 4;
    let mut cruces = 0usize;
    let mut antes = mono[desde];
    for x in &mono[desde + 1..] {
        if antes <= 0.0 && *x > 0.0 {
            cruces += 1;
        }
        antes = *x;
    }
    let largo = (mono.len() - desde) as f64 / HZ as f64;
    cruces as f64 / largo
}

#[test]
fn las_ondas_salen_como_dice_el_formato() {
    let o = ondas();
    let base = SIN_FILTRO * TAM_JUEGO;
    // El triangulo mas corto: sube, pico, y la otra mitad en negativo.
    let t: Vec<i8> = (0..4).map(|i| o.dato(base + O_TRIANGULO + i)).collect();
    assert_eq!(t, vec![0, 127, 0, -128]);
    // La sierra mas corta va de -128 a 127 en pasos iguales.
    let s: Vec<i8> = (0..4).map(|i| o.dato(base + O_SIERRA + i)).collect();
    assert_eq!(s, vec![-128, -43, 42, 127]);
    // La primera cuadrada: 126 muestras abajo y 2 arriba.
    let c: Vec<i8> = (0..0x80).map(|i| o.dato(base + O_CUADRADA + i)).collect();
    assert_eq!(c.iter().filter(|x| **x == 0x7f).count(), 2);
    assert_eq!(c.iter().filter(|x| **x == -128).count(), 126);
    // Y la ultima, al reves.
    let c: Vec<i8> = (0..0x80).map(|i| o.dato(base + O_CUADRADA + 31 * 0x80 + i)).collect();
    assert_eq!(c.iter().filter(|x| **x == 0x7f).count(), 64);
    // El ruido no es constante y usa todo el rango.
    let r: Vec<i8> = (0..0x280).map(|i| o.dato(base + O_RUIDO + i)).collect();
    assert!(r.iter().any(|x| *x > 100) && r.iter().any(|x| *x < -100));
    assert!(r.windows(2).filter(|w| w[0] != w[1]).count() > 100, "el ruido tendria que cambiar");
}

#[test]
fn el_filtro_quita_agudos_o_graves() {
    let o = ondas();
    let crudo: Vec<i8> = (0..0x80).map(|i| o.dato(SIN_FILTRO * TAM_JUEGO + O_CUADRADA + i)).collect();
    // Con el pasa-bajos mas cerrado (posicion 33) la onda cuadrada deja de
    // tener el salto de golpe: la suma de los saltos baja mucho.
    let bajo: Vec<i8> = (0..0x80).map(|i| o.dato(o.trozo(33, O_CUADRADA) + i)).collect();
    let saltos = |v: &[i8]| v.windows(2).map(|w| (w[1] as i32 - w[0] as i32).abs()).max().unwrap_or(0);
    assert!(saltos(&bajo) < saltos(&crudo), "{} contra {}", saltos(&bajo), saltos(&crudo));
    // Y con el pasa-altos (posicion 1) se va el nivel de continua: la media
    // se queda cerca de cero.
    let alto: Vec<i8> = (0..0x80).map(|i| o.dato(o.trozo(1, O_CUADRADA) + i)).collect();
    let media = |v: &[i8]| v.iter().map(|x| *x as i32).sum::<i32>() / v.len() as i32;
    assert!(media(&alto).abs() <= media(&crudo).abs(), "{} contra {}", media(&alto), media(&crudo));
}

#[test]
fn la_ficha_dice_lo_que_es() {
    let c = Ahx::abrir(&ahx_de_prueba()).unwrap();
    assert_eq!(c.ficha().titulo, "Prueba");
    assert_eq!(c.ficha().sistema, "Amiga");
    assert!(c.ficha().formato.contains("AHX"), "{}", c.ficha().formato);
    assert!(c.ficha().en_bucle);
    let h = Ahx::abrir(&hvl_de_prueba()).unwrap();
    assert!(h.ficha().formato.contains("HVL") && h.ficha().formato.contains("6 canales"), "{}", h.ficha().formato);
}

#[test]
fn una_nota_suena_a_la_frecuencia_del_amiga() {
    // El tono sale de sumar la nota de la lista del instrumento, el
    // transporte y la nota de la pista, menos uno; con eso se mira la tabla
    // de periodos y el Amiga toca la onda a 3546895/periodo muestras por
    // segundo, que entre las 4 muestras del ciclo es la frecuencia.
    let comprobar = |d: &[u8], indice: usize| {
        let v = tocar(d, 0.5);
        assert!(!v.is_empty());
        let esperada = RELOJ / PERIODOS[indice] as f64 / 4.0;
        let medida = frecuencia(&v);
        assert!(
            (medida - esperada).abs() < esperada * 0.03,
            "tendria que sonar a {esperada:.1} Hz y suena a {medida:.1} Hz"
        );
    };
    // Con la lista sin nota: 0 + 0 + 25 - 1.
    comprobar(&Constructor::default().armar(), 24);
    // Y con la lista poniendo la nota 1, que es lo normal: 1 + 0 + 25 - 1.
    let mut c = Constructor::default();
    c.instrumentos = vec![(0x40, 0, vec![(0, 0, 1, 0, 0)])];
    c.lista_nota = 1;
    comprobar(&c.armar(), 25);
    // Un transporte de +12 sube una octava justa.
    let mut c = Constructor::default();
    c.lista_nota = 1;
    c.posiciones = vec![vec![(1, 12), (0, 0), (0, 0), (0, 0)]];
    comprobar(&c.armar(), 37);
}

#[test]
fn la_nota_de_la_lista_manda_sobre_la_de_la_pista() {
    // Un instrumento cuya lista pone la nota 13 fija: suene lo que suene la
    // pista, el tono es el de la lista.
    let mut c = Constructor::default();
    c.instrumentos = vec![(0x40, 0, vec![(0, 0, 1, 0, 0)])];
    let normal = frecuencia(&tocar(&c.armar(), 0.4));
    // Con la onda 2 (sierra) tiene que sonar igual de tono.
    c.instrumentos = vec![(0x40, 0, vec![(0, 0, 2, 0, 0)])];
    let sierra = frecuencia(&tocar(&c.armar(), 0.4));
    assert!((normal - sierra).abs() < normal * 0.1, "{normal:.1} contra {sierra:.1}");
}

#[test]
fn el_volumen_del_instrumento_se_nota() {
    let mut c = Constructor::default();
    let fuerte = tocar(&c.armar(), 0.3);
    c.instrumentos = vec![(0x10, 0, vec![(0, 0, 1, 0, 0)])];
    let flojo = tocar(&c.armar(), 0.3);
    let suma = |v: &[i16]| v.iter().map(|x| x.unsigned_abs() as u64).sum::<u64>();
    assert!(suma(&fuerte) > suma(&flojo) * 2, "{} contra {}", suma(&fuerte), suma(&flojo));
}

#[test]
fn el_tempo_y_el_largo_dicen_lo_que_dura() {
    // Ocho filas a seis tics por fila, a 50 tics por segundo.
    let c = Ahx::abrir(&ahx_de_prueba()).unwrap();
    let esperado = 8 * 6 * HZ as u64 / 50;
    let dura = c.ficha().muestras.unwrap();
    assert!(
        dura.abs_diff(esperado) <= HZ as u64 / 10,
        "tendria que durar {esperado} muestras y dice {dura}"
    );
}

#[test]
fn el_salto_de_posicion_hacia_atras_acaba_la_cancion() {
    // B00 en la fila 2 manda a la posicion 0, que es por donde iba: se acaba.
    let mut c = Constructor::default();
    c.pasos = vec![(0, 25, 1, 0, 0), (2, 0, 0, 0xB, 0)];
    let s = Ahx::abrir(&c.armar()).unwrap();
    let dura = s.ficha().muestras.unwrap();
    let esperado = 3 * 6 * HZ as u64 / 50;
    assert!(dura.abs_diff(esperado) <= HZ as u64 / 10, "{dura} contra {esperado}");
}

#[test]
fn el_hvl_lee_sus_canales_y_su_ganancia() {
    let h = Ahx::abrir(&hvl_de_prueba()).unwrap();
    assert_eq!(h.canales, 6);
    assert_eq!(h.ganancia, 100 * 256 / 100);
    assert_eq!(h.voces.len(), 6);
}

#[test]
fn lo_que_no_es_un_ahx_no_se_abre() {
    assert!(matches!(Ahx::abrir(b"no soy un modulo de amiga"), Err(Fallo::Desconocido)));
    // Una cabecera buena pero con tamanos imposibles se dice que esta rota.
    let mut d = ahx_de_prueba();
    d[10] = 99; // largo de pista imposible
    assert!(matches!(Ahx::abrir(&d), Err(Fallo::Roto(_))));
    // Y un fichero cortado tambien.
    let d = ahx_de_prueba();
    for corte in [20, 30, 40] {
        assert!(Ahx::abrir(&d[..corte.min(d.len())]).is_err());
    }
}

#[test]
fn una_version_que_no_se_conoce_no_se_abre() {
    let mut d = ahx_de_prueba();
    d[3] = 9;
    assert!(matches!(Ahx::abrir(&d), Err(Fallo::Desconocido)));
}
