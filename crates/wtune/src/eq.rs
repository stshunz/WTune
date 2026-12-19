//! Diez filtros de pico estéreo en cascada. Un estado por canal y banda.
use super::HZ;
pub const HZ_BANDA: [u32; 10] = [60, 170, 310, 600, 1000, 3000, 6000, 12000, 14000, 16000];
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ajuste {
    pub on: bool,
    pub db: [i8; 11],
}
impl Ajuste {
    pub fn parse(s: &str) -> Option<Self> {
        let (on, rest) = s.split_once(',')?;
        let on = match on.trim() {
            "on" => true,
            "off" => false,
            _ => return None,
        };
        let mut db = [0; 11];
        let mut nums = rest.split(',');
        for d in &mut db {
            *d = nums.next()?.trim().parse::<i8>().ok()?.clamp(-12, 12)
        }
        nums.next().is_none().then_some(Self { on, db })
    }
    pub fn guardar(self) -> String {
        let mut s = if self.on { "on" } else { "off" }.to_owned();
        for g in self.db {
            s.push_str(&format!(",{g}"))
        }
        s
    }
    pub fn preset(&mut self) {
        let perfiles = [
            [0; 11],
            [-5, 6, 5, 3, 1, 0, 0, 0, 0, 0, 0],
            [-4, -2, -1, 0, 2, 4, 3, 2, 0, -1, -2],
            [-4, 4, 3, 1, -1, -2, 0, 2, 3, 4, 3],
        ];
        let n = perfiles
            .iter()
            .position(|v| *v == self.db)
            .map_or(0, |i| (i + 1) % 4);
        self.db = perfiles[n];
        self.on = true;
    }
}
#[derive(Default, Clone, Copy)]
struct Banda {
    b0: f64,
    b1: f64,
    b2: f64,
    a2: f64,
    z: [[f64; 2]; 2],
}
impl Banda {
    fn nueva(hz: u32, g: i8) -> Self {
        let a = 10f64.powf(g as f64 / 40.);
        let w = 2. * std::f64::consts::PI * hz as f64 / HZ as f64;
        let alpha = w.sin() / (2. * if hz >= 12000 { 4.0 } else { 1.4 });
        let den = 1. + alpha / a;
        Self {
            b0: (1. + alpha * a) / den,
            b1: -2. * w.cos() / den,
            b2: (1. - alpha * a) / den,
            a2: (1. - alpha / a) / den,
            z: [[0.; 2]; 2],
        }
    }
    fn paso(&mut self, c: usize, x: f64) -> f64 {
        let z = &mut self.z[c];
        let y = self.b0 * x + z[0];
        z[0] = self.b1 * (x - y) + z[1];
        z[1] = self.b2 * x - self.a2 * y;
        y
    }
}
#[derive(Default)]
pub struct Filtros {
    ultimo: Ajuste,
    bandas: [Banda; 10],
    n: usize,
    previo: f64,
}
impl Filtros {
    pub fn aplicar(&mut self, buf: &mut [i16], a: Ajuste) {
        if a != self.ultimo {
            self.ultimo = a;
            self.n = 0;
            self.previo = 10f64.powf(a.db[0] as f64 / 20.);
            for (i, hz) in HZ_BANDA.iter().enumerate() {
                if a.db[i + 1] != 0 {
                    self.bandas[self.n] = Banda::nueva(*hz, a.db[i + 1]);
                    self.n += 1;
                }
            }
        }
        if !a.on || a.db == [0; 11] {
            return;
        }
        for (i, p) in buf.iter_mut().enumerate() {
            let mut x = *p as f64 * self.previo;
            for b in &mut self.bandas[..self.n] {
                x = b.paso(i % 2, x)
            }
            *p = super::volumen::limitar(x);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plano_y_canales() {
        let mut v = Vec::new();
        for i in 0..4410 {
            v.extend([
                ((i as f64 * 2. * std::f64::consts::PI * 1000. / HZ as f64).sin() * 2000.) as i16,
                0,
            ]);
        }
        let orig = v.clone();
        let mut f = Filtros::default();
        let mut a = Ajuste::default();
        a.on = true;
        f.aplicar(&mut v, a);
        assert_eq!(orig, v);
        a.db[5] = 6;
        f.aplicar(&mut v, a);
        assert!(v.iter().skip(1000).max().unwrap() > &3900);
        assert!(v.iter().skip(1).step_by(2).all(|s| *s == 0));
        a.on = false;
        let mut v = orig.clone();
        f.aplicar(&mut v, a);
        assert_eq!(v, orig);
        assert_eq!(Ajuste::parse(&a.guardar()), Some(a));
    }
}
