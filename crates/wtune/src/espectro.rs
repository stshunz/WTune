//! Las barras del ecualizador: lo que suena, repartido por alturas, de los
//! graves a la izquierda a los agudos a la derecha. Se saca de las ultimas
//! muestras que han salido con una transformada de Fourier, y cada barra
//! baja poco a poco para que el dibujo no tiemble.

use wtune_core::HZ;

/// Las muestras que se miran cada vez (una potencia de dos): casi una
/// decima de segundo, para que los graves se distingan unos de otros.
pub const N: usize = 4096;
pub const BARRAS: usize = 32;
/// De que altura a que altura van las barras, en Hz.
const GRAVE: f64 = 50.0;
const AGUDO: f64 = 16000.0;
/// Lo que abarca una barra de abajo arriba, en decibelios.
const MARGEN_DB: f32 = 54.0;
/// Cuanto por debajo del tope llena ya una barra: la musica reparte su
/// fuerza entre muchas notas, y ninguna llega sola al tope.
const HOLGURA_DB: f32 = 12.0;
/// Lo que baja una barra en cada dibujo (de 0 a 1).
const CAIDA: f32 = 0.07;

pub struct Espectro {
    /// La altura de cada barra, de 0 a 1.
    pub barras: [f32; BARRAS],
    ventana: Vec<f32>,
    /// Entre que casillas de la transformada cae cada barra.
    tramos: Vec<(usize, usize)>,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Espectro {
    pub fn nuevo() -> Espectro {
        let ventana = (0..N).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / N as f32).cos()).collect();
        // Repartidas como las notas: cada barra, la misma porcion de octava.
        let borde = |k: usize| GRAVE * (AGUDO / GRAVE).powf(k as f64 / BARRAS as f64);
        let casilla = |hz: f64| (hz * N as f64 / HZ as f64).round() as usize;
        let mut tramos = Vec::new();
        let mut anterior = 0;
        for k in 0..BARRAS {
            // Las graves caen varias en la misma casilla: cada una coge la
            // siguiente a la de antes, para que no salgan repetidas.
            let de = casilla(borde(k)).max(anterior + 1).max(1);
            let a = casilla(borde(k + 1)).max(de + 1).min(N / 2);
            tramos.push((de.min(N / 2 - 1), a));
            anterior = de;
        }
        Espectro { barras: [0.0; BARRAS], ventana, tramos, re: vec![0.0; N], im: vec![0.0; N] }
    }

    /// Pone las barras al dia con las ultimas muestras (en mono). Sin
    /// muestras (en pausa o parado), las barras solo bajan.
    pub fn mirar(&mut self, muestras: &[i16]) {
        let mut nuevas = [0f32; BARRAS];
        if !muestras.is_empty() {
            // Las ultimas N; si hay menos, el resto es silencio.
            let de = muestras.len().saturating_sub(N);
            let trozo = &muestras[de..];
            for i in 0..N {
                self.re[i] = trozo.get(i).map(|m| *m as f32 / 32768.0).unwrap_or(0.0) * self.ventana[i];
                self.im[i] = 0.0;
            }
            fourier(&mut self.re, &mut self.im);
            for (k, (de, a)) in self.tramos.iter().enumerate() {
                let fuerza = (*de..*a).map(|i| self.re[i] * self.re[i] + self.im[i] * self.im[i]).fold(0f32, f32::max);
                // Una onda a tope da N/4 en su casilla (por la ventana).
                let db = 10.0 * (fuerza / ((N / 4) * (N / 4)) as f32).max(1e-12).log10();
                nuevas[k] = ((db + HOLGURA_DB + MARGEN_DB) / MARGEN_DB).clamp(0.0, 1.0);
            }
        }
        for (b, n) in self.barras.iter_mut().zip(nuevas) {
            *b = n.max(*b - CAIDA).max(0.0);
        }
    }
}

/// La transformada rapida de Fourier, en el sitio (la de siempre, de base
/// dos). El largo tiene que ser una potencia de dos.
fn fourier(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut largo = 2;
    while largo <= n {
        let angulo = -2.0 * std::f32::consts::PI / largo as f32;
        let (wr, wi) = (angulo.cos(), angulo.sin());
        for inicio in (0..n).step_by(largo) {
            let (mut cr, mut ci) = (1f32, 0f32);
            for k in 0..largo / 2 {
                let (a, b) = (inicio + k, inicio + k + largo / 2);
                let (tr, ti) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nuevo = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nuevo;
            }
        }
        largo <<= 1;
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn tono(hz: f64, alto: f64) -> Vec<i16> {
        (0..N).map(|i| ((2.0 * std::f64::consts::PI * hz * i as f64 / HZ as f64).sin() * alto) as i16).collect()
    }

    /// En que barra cae una altura.
    fn barra_de(hz: f64) -> usize {
        ((hz / GRAVE).ln() / (AGUDO / GRAVE).ln() * BARRAS as f64) as usize
    }

    #[test]
    fn cada_nota_sube_su_barra_y_luego_baja_sola() {
        let mut e = Espectro::nuevo();
        for hz in [220.0, 1000.0, 5000.0] {
            e.barras = [0.0; BARRAS];
            e.mirar(&tono(hz, 30000.0));
            let mas_alta = (0..BARRAS).max_by(|a, b| e.barras[*a].total_cmp(&e.barras[*b])).unwrap();
            assert!((mas_alta as i64 - barra_de(hz) as i64).abs() <= 1, "{hz} Hz: barra {mas_alta}, se esperaba la {}", barra_de(hz));
            // A tope llega arriba; y lejos de la nota no hay casi nada.
            assert!(e.barras[mas_alta] > 0.95 && e.barras[(mas_alta + 12) % BARRAS] < 0.3, "{:?}", e.barras);
        }
        // Mas floja, mas baja: 20 dB menos son 20/54 de barra.
        e.barras = [0.0; BARRAS];
        e.mirar(&tono(5000.0, 3000.0));
        let alta = e.barras.iter().cloned().fold(0f32, f32::max);
        e.barras = [0.0; BARRAS];
        e.mirar(&tono(5000.0, 300.0));
        let floja = e.barras.iter().cloned().fold(0f32, f32::max);
        assert!((alta - floja - 20.0 / MARGEN_DB).abs() < 0.03, "{alta} {floja}");
        // Sin sonido van bajando hasta el suelo, sin pasarse.
        e.mirar(&[]);
        assert!((e.barras.iter().cloned().fold(0f32, f32::max) - (floja - CAIDA)).abs() < 1e-5);
        for _ in 0..40 {
            e.mirar(&[]);
        }
        assert!(e.barras.iter().all(|b| *b == 0.0));
        // Con menos muestras de las que se miran, tambien vale.
        e.mirar(&tono(1000.0, 30000.0)[..1200]);
        assert!(e.barras[barra_de(1000.0)] > 0.5);
        // Y las barras graves no repiten casilla.
        assert!(e.tramos.windows(2).all(|p| p[1].0 > p[0].0 && p[0].1 > p[0].0));
    }
}
