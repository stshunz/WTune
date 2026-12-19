//! El lienzo: un bloque de pixeles ARGB en el que se pinta la pantalla a
//! mano (rectangulos y la letra de 8x8). Se pinta al tamano que toque y la
//! grafica solo lo amplia un numero entero de veces, asi que la letra sale
//! siempre nitida.

use crate::fuente;

/// Lo que ocupa cada letra a lo ancho: sus ocho columnas y una de aire.
/// Las letras de la fuente llenan las ocho, y pegadas se confundian.
const PASO: i32 = fuente::ANCHO as i32 + 1;

/// Los textos que no caben y van pasando: lo que esperan quietos al
/// principio y al final, y a que velocidad corren (puntos por segundo).
const ESPERA_MS: u64 = 1300;
const PUNTOS_POR_SEGUNDO: u64 = 36;

pub struct Lienzo {
    pub ancho: usize,
    pub alto: usize,
    pub px: Vec<u32>,
    /// Si en lo ultimo que se ha pintado hay algun texto que va pasando
    /// (y por tanto hay que seguir pintando aunque no cambie nada).
    pub rodando: bool,
    pub hd: bool,
    pub agujas: Vec<crate::player::hifi::Needle>,
    pub layers: Vec<crate::player::detail::Layer>,
    pub rotulos: Vec<crate::player::hd::Texto>,
}

impl Lienzo {
    pub fn nuevo(ancho: usize, alto: usize) -> Lienzo {
        Lienzo { ancho, alto, px: vec![0xFF00_0000; ancho * alto], rodando: false, hd: false, agujas: Vec::new(), layers: Vec::new(), rotulos: Vec::new() }
    }

    pub fn limpiar(&mut self, color: u32) {
        self.rotulos.clear();
        self.layers.clear();
        self.agujas.clear();
        self.px.fill(color);
        self.rodando = false;
    }

    /// Un marco de `grosor` puntos por dentro de ese rectangulo.
    pub fn marco(&mut self, x: i32, y: i32, w: i32, h: i32, grosor: i32, color: u32) {
        self.caja(x, y, w, grosor, color);
        self.caja(x, y + h - grosor, w, grosor, color);
        self.caja(x, y, grosor, h, color);
        self.caja(x + w - grosor, y, grosor, h, color);
    }

    /// Pinta una imagen (ARGB opaco, `w` puntos por fila) con su esquina
    /// en `x`, `y`.
    pub fn imagen(&mut self, x: i32, y: i32, w: usize, px: &[u32]) {
        if w == 0 {
            return;
        }
        for (fila, linea) in px.chunks_exact(w).enumerate() {
            let yy = y + fila as i32;
            if yy < 0 || yy >= self.alto as i32 {
                continue;
            }
            let x0 = x.clamp(0, self.ancho as i32);
            let x1 = (x + w as i32).clamp(0, self.ancho as i32);
            if x1 > x0 {
                let de = (x0 - x) as usize;
                let n = (x1 - x0) as usize;
                let en = yy as usize * self.ancho + x0 as usize;
                self.px[en..en + n].copy_from_slice(&linea[de..de + n]);
            }
        }
    }

    /// Una letra (con su acento, si lo lleva), pintando solo lo que cae
    /// entre `x0` y `x1`.
    fn letra(&mut self, cx: i32, y: i32, ch: char, color: u32, escala: i32, x0: i32, x1: i32) {
        let (ch, acento) = sin_acento(ch);
        let punto = |l: &mut Lienzo, fx: i32, fy: i32| {
            let (a, b) = ((cx + fx * escala).max(x0), (cx + (fx + 1) * escala).min(x1));
            if b > a {
                l.caja(a, y + fy * escala, b - a, escala, color);
            }
        };
        // El acento va ENCIMA de la casilla de la letra (dos filas, dejando
        // una de aire): metido dentro de las ocho filas se pegaba a la
        // letra y la bajaba de la linea.
        if let Some(filas) = acento {
            for (fy, bits) in filas.iter().enumerate() {
                for fx in 0..8 {
                    if bits & (0x80 >> fx) != 0 {
                        punto(self, fx, fy as i32 - 3);
                    }
                }
            }
        }
        if let Some(g) = fuente::glifo(ch).or_else(|| fuente::glifo('?')) {
            for (fy, bits) in g.iter().enumerate() {
                for fx in 0..8 {
                    if bits & (0x80 >> fx) != 0 {
                        punto(self, fx, fy as i32);
                    }
                }
            }
        }
    }

    /// Escribe un texto que, si no cabe hasta `x_max`, va pasando: espera
    /// un momento, corre hasta ensenar el final, espera y vuelve a
    /// empezar. `ms` es el tiempo que lleva en pantalla.
    pub fn texto_rodante(&mut self, x: i32, y: i32, s: &str, color: u32, escala: i32, x_max: i32, ms: u64) {
        let sobra = Lienzo::ancho_de(s, escala) - escala - (x_max - x);
        if sobra <= 0 {
            self.texto(x, y, s, color, escala, x_max.max(x + Lienzo::ancho_de(s, escala)));
            return;
        }
        self.rodando = true;
        let corre = sobra as u64 * 1000 / (PUNTOS_POR_SEGUNDO * escala as u64);
        let t = ms % (2 * ESPERA_MS + corre);
        let corrido = if t < ESPERA_MS {
            0
        } else if t < ESPERA_MS + corre {
            ((t - ESPERA_MS) * PUNTOS_POR_SEGUNDO * escala as u64 / 1000) as i32
        } else {
            sobra
        };
        let paso = PASO * escala;
        for (i, ch) in s.chars().enumerate() {
            let cx = x - corrido + i as i32 * paso;
            if cx + paso > x && cx < x_max {
                self.letra(cx, y, ch, color, escala, x, x_max);
            }
        }
    }

    pub fn caja(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        let x0 = x.clamp(0, self.ancho as i32) as usize;
        let x1 = (x + w).clamp(0, self.ancho as i32) as usize;
        let y0 = y.clamp(0, self.alto as i32) as usize;
        let y1 = (y + h).clamp(0, self.alto as i32) as usize;
        for fila in y0..y1 {
            self.px[fila * self.ancho + x0..fila * self.ancho + x1].fill(color);
        }
    }

    /// Lo que ocupa un texto de ancho, en pixeles.
    pub fn ancho_de(s: &str, escala: i32) -> i32 {
        s.chars().count() as i32 * PASO * escala
    }

    /// Escribe un texto. Lo que no cabe hasta `x_max` se corta con «..».
    pub fn texto(&mut self, x: i32, y: i32, s: &str, color: u32, escala: i32, x_max: i32) {
        let paso = PASO * escala;
        let caben = ((x_max - x) / paso).max(0) as usize;
        let total = s.chars().count();
        let mut cx = x;
        for (i, ch) in s.chars().enumerate() {
            if i >= caben {
                break;
            }
            // Los dos ultimos huecos son para los puntos si el texto no cabe.
            let ch = if total > caben && i + 2 >= caben { '.' } else { ch };
            self.letra(cx, y, ch, color, escala, i32::MIN / 2, i32::MAX / 2);
            cx += paso;
        }
    }
}

/// Separa una letra de su acento: la letra sola y las dos filas del acento.
/// La fuente solo tiene mayusculas, asi que las minusculas van igual.
fn sin_acento(ch: char) -> (char, Option<[u8; 2]>) {
    const AGUDO: [u8; 2] = [0x0c, 0x18];
    const GRAVE: [u8; 2] = [0x30, 0x18];
    const CIRCUNFLEJO: [u8; 2] = [0x18, 0x66];
    const TILDE: [u8; 2] = [0x76, 0xdc];
    const DIERESIS: [u8; 2] = [0x00, 0x66];
    let (base, acento) = match ch {
        'Á' | 'á' => ('A', AGUDO),
        'É' | 'é' => ('E', AGUDO),
        'Í' | 'í' => ('I', AGUDO),
        'Ó' | 'ó' => ('O', AGUDO),
        'Ú' | 'ú' => ('U', AGUDO),
        'Ý' | 'ý' => ('Y', AGUDO),
        'À' | 'à' => ('A', GRAVE),
        'È' | 'è' => ('E', GRAVE),
        'Ì' | 'ì' => ('I', GRAVE),
        'Ò' | 'ò' => ('O', GRAVE),
        'Ù' | 'ù' => ('U', GRAVE),
        'Â' | 'â' => ('A', CIRCUNFLEJO),
        'Ê' | 'ê' => ('E', CIRCUNFLEJO),
        'Î' | 'î' => ('I', CIRCUNFLEJO),
        'Ô' | 'ô' => ('O', CIRCUNFLEJO),
        'Û' | 'û' => ('U', CIRCUNFLEJO),
        'Ã' | 'ã' => ('A', TILDE),
        'Õ' | 'õ' => ('O', TILDE),
        'Ñ' | 'ñ' => ('N', TILDE),
        'Ä' | 'ä' => ('A', DIERESIS),
        'Ë' | 'ë' => ('E', DIERESIS),
        'Ï' | 'ï' => ('I', DIERESIS),
        'Ö' | 'ö' => ('O', DIERESIS),
        'Ü' | 'ü' => ('U', DIERESIS),
        _ => return (ch, None),
    };
    (base, Some(acento))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Las columnas en las que hay algo pintado de ese color.
    fn columnas(l: &Lienzo, color: u32) -> Vec<usize> {
        (0..l.ancho).filter(|x| (0..l.alto).any(|y| l.px[y * l.ancho + x] == color)).collect()
    }

    #[test]
    fn el_texto_que_no_cabe_va_pasando_sin_salirse_de_su_sitio() {
        let blanco = 0xFFFF_FFFF;
        let mut l = Lienzo::nuevo(200, 20);
        // Cabe: se pinta entero y quieto.
        l.texto_rodante(10, 6, "HOLA", blanco, 1, 190, 5000);
        assert!(!l.rodando);
        let c = columnas(&l, blanco);
        assert!(*c.first().unwrap() >= 10 && *c.last().unwrap() < 10 + 4 * PASO as usize);
        // No cabe: 30 letras en un hueco de 90 puntos (de 10 a 100).
        let largo = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123";
        let pintar = |ms: u64| {
            let mut l = Lienzo::nuevo(200, 20);
            l.limpiar(0xFF00_0000);
            l.texto_rodante(10, 6, largo, blanco, 1, 100, ms);
            assert!(l.rodando);
            let c = columnas(&l, blanco);
            assert!(*c.first().unwrap() >= 10 && *c.last().unwrap() < 100, "se sale: {c:?}");
            l.px
        };
        // Al principio esta quieto; luego corre; al final ensena el final
        // y se queda quieto; y vuelve a empezar.
        let sobra = (30 * PASO - 1 - 90) as u64;
        let corre = sobra * 1000 / PUNTOS_POR_SEGUNDO;
        assert!(pintar(0) == pintar(ESPERA_MS - 1));
        assert!(pintar(0) != pintar(ESPERA_MS + 500));
        assert!(pintar(ESPERA_MS + corre) == pintar(ESPERA_MS + corre + 800));
        assert!(pintar(0) == pintar(2 * ESPERA_MS + corre));
        // Al final, la ultima letra acaba justo en el borde.
        let mut l = Lienzo::nuevo(200, 20);
        l.texto_rodante(10, 6, "IIIIIIIIIIIIIIIIIIIIIIIIIIIIIH", blanco, 1, 100, 0);
        let mut m = Lienzo::nuevo(200, 20);
        m.texto_rodante(10, 6, "IIIIIIIIIIIIIIIIIIIIIIIIIIIIIH", blanco, 1, 100, ESPERA_MS + corre);
        assert!(columnas(&m, blanco).last().copied().unwrap() >= 97, "{:?}", columnas(&m, blanco).last());
        assert!(l.px != m.px);
    }

    #[test]
    fn la_imagen_se_pinta_recortada_a_la_pantalla() {
        let mut l = Lienzo::nuevo(10, 10);
        let rojo = vec![0xFFFF_0000u32; 16];
        l.imagen(8, -2, 4, &rojo);
        // De la imagen de 4x4 solo cae dentro la esquina de 2x2.
        assert_eq!(l.px.iter().filter(|p| **p == 0xFFFF_0000).count(), 4);
        assert_eq!((l.px[8], l.px[19], l.px[28]), (0xFFFF_0000, 0xFFFF_0000, 0xFF00_0000));
        l.marco(0, 0, 10, 10, 1, 0xFF00_FF00);
        assert_eq!(l.px.iter().filter(|p| **p == 0xFF00_FF00).count(), 36);
    }
}
