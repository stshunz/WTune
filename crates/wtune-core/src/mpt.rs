// SPDX-License-Identifier: GPL-3.0-only
//! API C de libopenmpt del sistema.
use super::{Cancion, Fallo, Ficha, HZ};
use std::ffi::{c_char, c_void, CStr};
type M = *mut c_void;
#[link(name = "libopenmpt.so.0", kind = "dylib", modifiers = "+verbatim")]
extern "C" {
    fn openmpt_module_create_from_memory(
        data: *const u8,
        len: usize,
        log: Option<unsafe extern "C" fn(*const c_char, M)>,
        user: M,
        ctl: *const c_void,
    ) -> M;
    fn openmpt_module_destroy(m: M);
    fn openmpt_module_get_num_subsongs(m: M) -> i32;
    fn openmpt_module_select_subsong(m: M, i: i32) -> i32;
    fn openmpt_module_get_duration_seconds(m: M) -> f64;
    fn openmpt_module_get_metadata(m: M, key: *const c_char) -> *const c_char;
    fn openmpt_free_string(p: *const c_char);
    fn openmpt_module_set_position_seconds(m: M, t: f64) -> f64;
    fn openmpt_module_read_interleaved_stereo(m: M, hz: i32, n: usize, data: *mut i16) -> usize;
}
struct Module(M, Ficha);
impl Drop for Module {
    fn drop(&mut self) {
        unsafe { openmpt_module_destroy(self.0) }
    }
}
impl Cancion for Module {
    fn ficha(&self) -> &Ficha {
        &self.1
    }
    fn subcanciones(&self) -> u32 {
        unsafe { openmpt_module_get_num_subsongs(self.0).max(1) as u32 }
    }
    fn elegir(&mut self, n: u32) {
        if n >= self.subcanciones() {
            return;
        }
        unsafe {
            openmpt_module_select_subsong(self.0, n as i32);
            let t = openmpt_module_get_duration_seconds(self.0);
            self.1.muestras = (t.is_finite() && t > 0.).then(|| (t * HZ as f64) as u64);
            let tag = |key: &CStr| {
                let p = openmpt_module_get_metadata(self.0, key.as_ptr());
                if p.is_null() {
                    return String::new();
                }
                let v = CStr::from_ptr(p).to_string_lossy().into_owned();
                openmpt_free_string(p);
                v
            };
            self.1.titulo = tag(c"title");
            self.1.autor = tag(c"artist");
            self.1.formato = tag(c"type_long");
            self.1.sistema = tag(c"tracker");
        }
    }
    fn reiniciar(&mut self) {
        unsafe {
            openmpt_module_set_position_seconds(self.0, 0.);
        }
    }
    fn tocar(&mut self, out: &mut [i16]) -> usize {
        unsafe {
            openmpt_module_read_interleaved_stereo(
                self.0,
                HZ as i32,
                out.len() / 2,
                out.as_mut_ptr(),
            )
        }
    }
}
pub fn open(d: &[u8]) -> Result<Box<dyn Cancion>, Fallo> {
    let m = unsafe {
        openmpt_module_create_from_memory(
            d.as_ptr(),
            d.len(),
            None,
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    };
    if m.is_null() {
        return Err(Fallo::SinHacer(
            "módulo no reconocido por la versión instalada de libopenmpt".into(),
        ));
    }
    let mut song = Module(m, Ficha::default());
    song.elegir(0);
    Ok(Box::new(song))
}
