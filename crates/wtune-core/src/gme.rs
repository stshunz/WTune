// SPDX-License-Identifier: GPL-3.0-only
//! Enlace con la ABI pública de Game_Music_Emu instalada en Linux.
use super::{Cancion, Fallo, Ficha, HZ};
use std::ffi::{c_char, c_long, c_void, CStr};
type Emu = *mut c_void;
type Error = *const c_char;
#[repr(C)]
struct Info {
    times: [i32; 16],
    system: Error,
    game: Error,
    song: Error,
    author: Error,
}
#[link(name = "libgme.so.0", kind = "dylib", modifiers = "+verbatim")]
extern "C" {
    fn gme_open_data(d: *const u8, size: c_long, out: *mut Emu, rate: i32) -> Error;
    fn gme_track_count(e: Emu) -> i32;
    fn gme_track_info(e: Emu, out: *mut *mut Info, i: i32) -> Error;
    fn gme_free_info(p: *mut Info);
    fn gme_start_track(e: Emu, i: i32) -> Error;
    fn gme_track_ended(e: Emu) -> i32;
    fn gme_play(e: Emu, n: i32, out: *mut i16) -> Error;
    fn gme_delete(e: Emu);
}
unsafe fn text(p: Error) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}
struct Song {
    e: Emu,
    f: Ficha,
    i: u32,
    remaining: Option<u64>,
    ok: bool,
}
impl Drop for Song {
    fn drop(&mut self) {
        unsafe { gme_delete(self.e) }
    }
}
impl Cancion for Song {
    fn ficha(&self) -> &Ficha {
        &self.f
    }
    fn subcanciones(&self) -> u32 {
        unsafe { gme_track_count(self.e).max(0) as u32 }
    }
    fn elegir(&mut self, n: u32) {
        if n >= self.subcanciones() {
            return;
        }
        self.i = n;
        unsafe {
            self.ok = gme_start_track(self.e, n as i32).is_null();
            let mut p = std::ptr::null_mut();
            if gme_track_info(self.e, &mut p, n as i32).is_null() && !p.is_null() {
                let i = &*p;
                self.f.sistema = text(i.system);
                self.f.titulo = text(i.song);
                self.f.juego = text(i.game);
                self.f.autor = text(i.author);
                let ms = if i.times[0] > 0 {
                    i.times[0]
                } else {
                    i.times[3]
                };
                self.f.muestras = (ms > 0).then(|| ms as u64 * HZ as u64 / 1000);
                gme_free_info(p)
            }
            self.remaining = self.f.muestras;
        }
    }
    fn reiniciar(&mut self) {
        self.elegir(self.i)
    }
    fn tocar(&mut self, out: &mut [i16]) -> usize {
        let n = (out.len() / 2)
            .min(self.remaining.unwrap_or(u64::MAX) as usize)
            .min(i32::MAX as usize / 2);
        if !self.ok
            || n == 0
            || unsafe {
                gme_track_ended(self.e) != 0
                    || !gme_play(self.e, (2 * n) as i32, out.as_mut_ptr()).is_null()
            }
        {
            return 0;
        }
        if let Some(left) = &mut self.remaining {
            *left -= n as u64
        }
        n
    }
}
pub fn open(ext: &str, d: &[u8]) -> Result<Box<dyn Cancion>, Fallo> {
    let ext = ext.to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "vgm" | "vgz" | "spc" | "gym" | "kss" | "hes" | "sap" | "nsf" | "nsfe" | "gbs" | "ay" | ""
    ) {
        return Err(Fallo::SinHacer(format!(
            ".{ext} necesita un motor externo WTUNE_DECODER"
        )));
    }
    let mut e = std::ptr::null_mut();
    let err = unsafe {
        gme_open_data(
            d.as_ptr(),
            d.len().try_into().map_err(|_| Fallo::Desconocido)?,
            &mut e,
            HZ as i32,
        )
    };
    if !err.is_null() {
        if ext.is_empty(){return Err(Fallo::Desconocido)}
        return Err(Fallo::Roto(unsafe { text(err) }));
    }
    if e.is_null() {
        return Err(Fallo::Desconocido);
    }
    let mut song = Song {
        e,
        f: Ficha {
            formato: format!("{} · Game Music Emu", ext.to_uppercase()),
            ..Default::default()
        },
        i: 0,
        remaining: None,
        ok: false,
    };
    song.elegir(0);
    if !song.ok {
        return Err(Fallo::SinHacer("Game Music Emu".into()));
    }
    Ok(Box::new(song))
}
