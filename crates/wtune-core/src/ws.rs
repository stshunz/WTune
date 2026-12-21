// SPDX-License-Identifier: GPL-3.0-only
// WonderSwan. Cuatro voces de 32 muestras de 4 bits, con memoria compartida.
// Mapa de puertos según WSdev y audiodecoder.wsr (ver NOTICE.md).
pub struct Ws {
    pub hz: u32,
    ports: [u8; 21],
    ram: [u8; 16384],
    phase: [f64; 4],
    ticks: f64,
    noise: u16,
}
impl Ws {
    pub fn new(hz: u32) -> Self {
        Self {
            hz,
            ports: [0; 21],
            ram: [0; 16384],
            phase: [0.; 4],
            ticks: 0.,
            noise: 1,
        }
    }
    pub fn write(&mut self, addr: usize, v: u8) {
        if let Some(reg) = self.ports.get_mut(addr) {
            *reg = v;
        }
        match addr {
            14 if v & 8 != 0 => self.noise = 1,
            18 => self.noise = (self.noise & 0x7f00) | v as u16,
            19 => self.noise = (self.noise & 255) | ((v as u16 & 127) << 8),
            _ => {}
        }
    }
    pub fn memory(&mut self, addr: usize, v: u8) {
        if let Some(b) = self.ram.get_mut(addr) {
            *b = v;
        }
    }
    pub fn sample(&mut self) -> (f64, f64) {
        let r = &mut self.ports;
        let cycles = self.hz as f64 / crate::HZ as f64;
        let (mut l, mut right) = (0., 0.);
        if r[16] & 0x44 == 0x44 {
            self.ticks += cycles;
            let t = 8192. * (1. + (r[13] & 31) as f64);
            while self.ticks >= t {
                self.ticks -= t;
                let f = (u16::from_le_bytes([r[4], r[5]]).wrapping_add_signed(r[12] as i8 as i16))
                    & 2047;
                r[4] = f as u8;
                r[5] = (f >> 8) as u8;
            }
        }
        for ch in 0..4 {
            if r[16] & (1 << ch) == 0 {
                continue;
            }
            let vol = r[8 + ch];
            if ch == 1 && r[16] & 32 != 0 {
                let x = (vol as f64 - 128.) / 512.;
                let v = |p: u8| {
                    if p & 2 != 0 {
                        x
                    } else if p & 1 != 0 {
                        x * 0.5
                    } else {
                        0.
                    }
                };
                l += v(r[20] >> 2);
                right += v(r[20]);
                continue;
            }
            let period = 2048 - (u16::from_le_bytes([r[2 * ch], r[2 * ch + 1]]) & 2047);
            let before = self.phase[ch];
            let next = before + cycles / period as f64;
            self.phase[ch] = next % 32.;
            let sample = if ch == 3 && r[16] & 128 != 0 {
                let tap = [14, 10, 13, 4, 8, 6, 9, 11][(r[14] & 7) as usize];
                if r[14] & 16 != 0 {
                    for _ in before as u32..next as u32 {
                        let bit = ((self.noise >> 7) ^ (self.noise >> tap) ^ 1) & 1;
                        self.noise = ((self.noise << 1) | bit) & 0x7fff;
                    }
                }
                if self.noise & 1 != 0 {
                    7.5
                } else {
                    -7.5
                }
            } else {
                let i = before as usize;
                let packed = self.ram[r[15] as usize * 64 + ch * 16 + i / 2];
                ((packed >> (4 * (i % 2))) & 15) as f64 - 7.5
            };
            l += sample * (vol >> 4) as f64 / 1040.;
            right += sample * (vol & 15) as f64 / 1040.;
        }
        (l, right)
    }
}
