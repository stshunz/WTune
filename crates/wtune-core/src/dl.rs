//! Carga dinamica de bibliotecas (dlopen/dlsym/dlclose) via FFI directo.
//!
//! No usamos el crate `libloading` para que el nucleo siga sin dependencias.
//! Solo Linux/Unix: los cores de libretro en Linux son .so.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::Path;

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
    fn dlerror() -> *mut c_char;
}

pub const RTLD_LAZY: c_int = 0x0001;
pub const RTLD_NOW: c_int = 0x0002;
pub const RTLD_LOCAL: c_int = 0x0000;
pub const RTLD_GLOBAL: c_int = 0x0100;

pub struct Library {
    handle: *mut c_void,
    pub path: String,
}

// El handle de dlopen es valido para cualquier hilo; el core en si puede no
// serlo, de eso se encarga la sesion.
unsafe impl Send for Library {}

fn last_error() -> String {
    unsafe {
        let e = dlerror();
        if e.is_null() {
            "sin detalle de dlerror()".to_string()
        } else {
            CStr::from_ptr(e).to_string_lossy().into_owned()
        }
    }
}

impl Library {
    /// Abre la biblioteca. RTLD_NOW para que los simbolos que falten salten
    /// aqui y no a mitad de partida; RTLD_LOCAL para no contaminar el espacio
    /// de simbolos global (importante si se cargan varios cores).
    pub fn open(path: &Path) -> Result<Library, String> {
        let c = CString::new(path.as_os_str().as_encoded_bytes())
            .map_err(|_| format!("ruta con bytes nulos: {}", path.display()))?;
        unsafe {
            dlerror(); // limpia error previo
            let handle = dlopen(c.as_ptr(), RTLD_NOW | RTLD_LOCAL);
            if handle.is_null() {
                return Err(format!("dlopen fallo: {}", last_error()));
            }
            Ok(Library {
                handle,
                path: path.display().to_string(),
            })
        }
    }

    /// Resuelve un simbolo. Devuelve el puntero crudo; quien llama lo
    /// transmuta al tipo de funcion correcto.
    pub fn symbol(&self, name: &str) -> Result<*mut c_void, String> {
        let c = CString::new(name).map_err(|_| format!("nombre invalido: {name}"))?;
        unsafe {
            dlerror();
            let p = dlsym(self.handle, c.as_ptr());
            if p.is_null() {
                return Err(format!("simbolo '{name}' no encontrado: {}", last_error()));
            }
            Ok(p)
        }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                dlclose(self.handle);
            }
            self.handle = std::ptr::null_mut();
        }
    }
}
