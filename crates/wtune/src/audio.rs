//! Decodificación por bloques a 44,1 kHz. Interfaces C de libsndfile y libsamplerate.
use super::*;
use std::{
    ffi::{c_char, CStr, CString},
    fs::File,
    os::fd::AsRawFd,
    ptr,
};
use wtune_core::{Cancion, Fallo, Ficha};

#[repr(C)]
#[derive(Default)]
struct Info {
    frames: i64,
    rate: i32,
    channels: i32,
    format: i32,
    sections: i32,
    seekable: i32,
}
type Handle = *mut c_void;
#[link(name = "libsndfile.so.1", kind = "dylib", modifiers = "+verbatim")]
extern "C" {
    fn sf_open_fd(fd: i32, mode: i32, info: *mut Info, close: i32) -> Handle;
    fn sf_close(file: Handle) -> i32;
    fn sf_get_string(file: Handle, key: i32) -> *const c_char;
    fn sf_set_string(file: Handle, key: i32, s: *const c_char) -> i32;
    fn sf_readf_float(file: Handle, out: *mut f32, n: i64) -> i64;
    fn sf_writef_float(file: Handle, input: *const f32, n: i64) -> i64;
    fn sf_writef_short(file: Handle, input: *const i16, n: i64) -> i64;
    fn sf_seek(file: Handle, pos: i64, whence: i32) -> i64;
    fn sf_command(file: Handle, cmd: i32, ptr: Handle, n: i32) -> i32;
}
#[link(name = "libsamplerate.so.0", kind = "dylib", modifiers = "+verbatim")]
extern "C" {
    fn src_callback_new(
        cb: unsafe extern "C" fn(Handle, *mut *mut f32) -> i64,
        algo: i32,
        channels: i32,
        err: *mut i32,
        user: Handle,
    ) -> Handle;
    fn src_callback_read(state: Handle, ratio: f64, n: i64, out: *mut f32) -> i64;
    fn src_reset(state: Handle) -> i32;
    fn src_delete(state: Handle) -> Handle;
}
struct Sound {
    h: Handle,
    file: File,
}
impl Sound {
    fn open(file: File, mode: i32, i: &mut Info) -> Result<Self, String> {
        let h = unsafe { sf_open_fd(file.as_raw_fd(), mode, i, 0) };
        if h.is_null() {
            return Err("Archivo de audio dañado o formato no compatible".into());
        }
        Ok(Self { h, file })
    }
    fn tag(&self, k: i32) -> String {
        unsafe {
            let s = sf_get_string(self.h, k);
            if s.is_null() {
                return String::new();
            }
            CStr::from_ptr(s)
                .to_string_lossy()
                .trim()
                .chars()
                .take(512)
                .collect()
        }
    }
    fn finish(mut self) -> Result<(), String> {
        let h = std::mem::replace(&mut self.h, ptr::null_mut());
        if unsafe { sf_close(h) } != 0 {
            return Err("Error al cerrar el audio".into());
        }
        self.file.sync_all().map_err(|e| e.to_string())
    }
}
impl Drop for Sound {
    fn drop(&mut self) {
        if !self.h.is_null() {
            unsafe {
                sf_close(self.h);
            }
        }
    }
}
struct Input {
    sf: Sound,
    buf: Vec<f32>,
    channels: usize,
}
impl Input {
    fn read(&mut self, n: usize) -> usize {
        let n = unsafe { sf_readf_float(self.sf.h, self.buf.as_mut_ptr(), n.min(4096) as i64) }
            .max(0) as usize;
        if self.channels == 1 {
            for j in (0..n).rev() {
                let v = self.buf[j];
                self.buf[2 * j] = v;
                self.buf[2 * j + 1] = v;
            }
        } else if self.channels > 2 {
            for j in 0..n {
                let frame = &self.buf[j * self.channels..(j + 1) * self.channels];
                let mix = frame[2..].iter().sum::<f32>() / (self.channels - 2) as f32;
                let (l, r) = (frame[0], frame[1]);
                self.buf[2 * j] = l * 0.7 + mix * 0.3;
                self.buf[2 * j + 1] = r * 0.7 + mix * 0.3;
            }
        }
        n
    }
}
// Input permanece en un Box hasta que se destruye el conversor.
unsafe extern "C" fn fetch(user: Handle, out: *mut *mut f32) -> i64 {
    let input = &mut *user.cast::<Input>();
    let n = input.read(4096);
    *out = input.buf.as_mut_ptr();
    n as i64
}
struct Track {
    meta: Ficha,
    input: Box<Input>,
    state: Handle,
    ratio: f64,
    buf: Vec<f32>,
}
impl Drop for Track {
    fn drop(&mut self) {
        if !self.state.is_null() {
            unsafe {
                src_delete(self.state);
            }
        }
    }
}
impl Cancion for Track {
    fn ficha(&self) -> &Ficha {
        &self.meta
    }
    fn reiniciar(&mut self) {
        unsafe {
            sf_seek(self.input.sf.h, 0, 0);
            if !self.state.is_null() {
                src_reset(self.state);
            }
        }
    }
    fn tocar(&mut self, out: &mut [i16]) -> usize {
        let mut done = 0;
        while done < out.len() / 2 {
            let count = (out.len() / 2 - done).min(4096);
            let (n, samples) = if self.state.is_null() {
                (self.input.read(count), &self.input.buf)
            } else {
                let n = unsafe {
                    src_callback_read(self.state, self.ratio, count as i64, self.buf.as_mut_ptr())
                };
                (n.max(0) as usize, &self.buf)
            };
            if n == 0 {
                break;
            }
            for (v, s) in out[done * 2..].iter_mut().zip(&samples[..2 * n]) {
                *v = (*s * 32768.).round() as i16
            }
            done += n;
        }
        done
    }
}
pub fn supported(p: &Path) -> bool {
    matches!(
        p.extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "m4a" | "aac" | "mp3" | "ogg" | "flac" | "opus" | "wav" | "aif" | "aiff"
    )
}
pub fn open(p: &Path) -> Result<Box<dyn Cancion>, Fallo> {
    let ext=p.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let media=|| {
        let exe=std::env::current_exe().map_err(|e|Fallo::Roto(e.to_string()))?.with_file_name("wt-media");
        crate::pcm::open(&exe,p)
    };
    if matches!(ext.as_str(),"m4a"|"aac"){return media();}
    let mut i = Info::default();
    let mut file=File::open(p).map_err(|e|Fallo::Roto(e.to_string()))?;
    if ext=="mp3" {
        use std::{io::{Seek,SeekFrom},os::unix::fs::FileExt};
        // Some exporters leave a zero-length ID3v2 header before the first MPEG frame.
        let mut h=[0;12];
        if file.read_exact_at(&mut h,0).is_ok() && &h[..3]==b"ID3" && (2..=4).contains(&h[3])
            && h[4..10]==[0;6] && h[10]==255 && h[11]&224==224 {
            file.seek(SeekFrom::Start(10)).map_err(|e|Fallo::Roto(e.to_string()))?;
        }
    }
    let sf=match Sound::open(file,0x10,&mut i){
        Ok(sf)=>sf,
        Err(_) if ext=="mp3"=>return media(),
        Err(e)=>return Err(Fallo::Roto(e)),
    };
    let name = match i.format & 0xff0000 {
        0x010000 | 0x130000 | 0x220000 => "WAV",
        0x020000 => "AIFF",
        0x230000 => "MP3",
        0x200000 if i.format & 0xffff == 0x64 => "OGG Opus",
        0x200000 => "OGG Vorbis",
        0x170000 => "FLAC",
        _ => return Err(Fallo::Desconocido),
    };
    if !(1..=32).contains(&i.channels) || !(1000..=768000).contains(&i.rate) || i.frames <= 0 {
        return Err(Fallo::Roto("Audio sin muestras válidas".into()));
    }
    let ratio = HZ as f64 / i.rate as f64;
    let meta = Ficha {
        titulo: sf.tag(1),
        autor: sf.tag(4),
        juego: sf.tag(7),
        sistema: String::new(),
        formato: format!("{name} · {} Hz · {} ch", i.rate, i.channels),
        muestras: Some((ratio * i.frames as f64).round() as u64),
        en_bucle: false,
    };
    let mut input = Box::new(Input {
        sf,
        buf: vec![0.; 4096 * i.channels.max(2) as usize],
        channels: i.channels as usize,
    });
    let mut state = ptr::null_mut();
    if i.rate != HZ as i32 {
        state = unsafe { src_callback_new(fetch, 2, 2, &mut 0, ptr::from_mut(&mut *input).cast()) };
        if state.is_null() {
            return Err(Fallo::SinHacer("Remuestreo".into()));
        }
    }
    Ok(Box::new(Track {
        meta,
        input,
        state,
        ratio,
        buf: vec![0.; 8192],
    }))
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Mp3,
    Ogg,
    Flac,
}
impl Format {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::Ogg => "ogg",
            Self::Flac => "flac",
        }
    }
}
pub struct Writer(Sound, Format, Vec<f32>);
impl Writer {
    pub fn new(file: File, format: Format, e: &lista::Entrada) -> Result<Self, String> {
        let mut info = Info {
            rate: HZ as i32,
            channels: 2,
            format: match format {
                Format::Mp3 => 0x230082,
                Format::Ogg => 0x200060,
                Format::Flac => 0x170002,
            },
            ..Default::default()
        };
        let sf = Sound::open(file, 0x20, &mut info)?;
        if format != Format::Flac {
            let mut q = 0.8f64;
            unsafe {
                sf_command(sf.h, 0x1300, ptr::from_mut(&mut q).cast(), 8);
            }
        }
        let tag = |k, s: &str| {
            if !s.is_empty() {
                if let Ok(c) = CString::new(s) {
                    unsafe {
                        sf_set_string(sf.h, k, c.as_ptr());
                    }
                }
            }
        };
        tag(1, &e.nombre);
        if let Some(f) = &e.ficha {
            tag(4, &f.autor);
            tag(7, &f.juego);
        }
        Ok(Self(sf, format, Vec::new()))
    }
    pub fn write(&mut self, s: &[i16]) -> Result<(), String> {
        let n = (s.len() / 2) as i64;
        // libsndfile 1.2.0 distorsiona algunos bloques MPEG al recibir enteros.
        let written = if self.1 == Format::Mp3 {
            self.2.clear();
            self.2.extend(s.iter().map(|&v| v as f32 / 32768.));
            unsafe { sf_writef_float(self.0.h, self.2.as_ptr(), n) }
        } else {
            unsafe { sf_writef_short(self.0.h, s.as_ptr(), n) }
        };
        if written != n {
            return Err("No se pudo escribir el audio".into());
        }
        Ok(())
    }
    pub fn finish(self) -> Result<(), String> {
        self.0.finish()
    }
}
