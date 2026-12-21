// SPDX-License-Identifier: GPL-3.0-only
use std::ffi::c_void;
extern "C" {
    fn qnew(mem: *const u8, len: usize, dsp: *const u8) -> *mut c_void;
    fn qdelete(q: *mut c_void);
    fn qwrite(q: *mut c_void, r: u8, v: u16);
    fn qsample(q: *mut c_void, lr: *mut i16);
}
pub struct Qsound {
    ptr: *mut c_void,
    mem: Vec<u8>,
    clock: f64,
    phase: f64,
    prev: [i16; 2],
    now: [i16; 2],
}
// El objeto C++ pertenece a una única canción y no tiene estado compartido.
unsafe impl Send for Qsound {}
impl Drop for Qsound {
    fn drop(&mut self) {
        unsafe { qdelete(self.ptr) }
    }
}
impl Qsound {
    pub fn nuevo(hz: u32) -> Self {
        Self {
            ptr: std::ptr::null_mut(),
            mem: vec![],
            clock: hz as f64 / 2496.,
            phase: 1.,
            prev: [0; 2],
            now: [0; 2],
        }
    }
    pub fn cargar_rom(&mut self, total: usize, offset: usize, data: &[u8]) {
        self.mem.resize(total, 0);
        if let Some(buf) = self.mem.get_mut(offset..) {
            let n = buf.len().min(data.len());
            buf[..n].copy_from_slice(&data[..n]);
        }
        self.reiniciar();
    }
    pub fn reiniciar(&mut self) {
        self.phase = 1.;
        self.prev = [0; 2];
        self.now = [0; 2];
        let dsp = crate::arcade::rom_local("dl-1425.bin")
            .filter(|d| crate::inflate::crc32(d) == 0xd6cf5ef5);
        unsafe {
            qdelete(self.ptr);
            self.ptr = qnew(
                self.mem.as_ptr(),
                self.mem.len(),
                dsp.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            );
        }
    }
    pub fn escribir(&mut self, reg: u8, v: u16) {
        unsafe { qwrite(self.ptr, reg, v) }
    }
    pub fn muestra(&mut self, hz: f64) -> (f64, f64) {
        while self.phase >= 1. {
            self.phase -= 1.;
            self.prev = self.now;
            unsafe { qsample(self.ptr, self.now.as_mut_ptr()) }
        }
        let sample = |i: usize| {
            (self.prev[i] as f64 * (1. - self.phase) + self.now[i] as f64 * self.phase) / 32768.
        };
        let out = (sample(0), sample(1));
        self.phase += self.clock / hz;
        out
    }
}
