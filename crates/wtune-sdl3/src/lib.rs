//! SDL3 cargado en tiempo de ejecucion con dlopen.
//!
//! Por que asi y no enlazando:
//!   * el proyecto sigue compilando en cualquier maquina con rustc y cc, sin
//!     necesitar las cabeceras ni la libreria de SDL3 instaladas
//!   * si falta SDL3 en la maquina del usuario, el programa lo dice con un
//!     mensaje claro y la ruta exacta que ha intentado, en vez de no arrancar
//!   * se puede meter una libSDL3.so dentro de dist/lib y usarla sin tocar el
//!     sistema, que es como se distribuyen los proyectos de esta familia
//!
//! Solo se declaran las funciones que se usan. Las firmas estan tomadas de la
//! API estable de SDL 3.2 (SDL_CreateRenderer(window, name), SDL_AudioSpec
//! con el orden format/channels/freq, etc.).
#![allow(non_snake_case)]
#![allow(non_camel_case_types)]

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_float, c_int, c_void};
use std::path::{Path, PathBuf};
use wtune_core::dl::Library;
use wtune_core::{debug, info, warn};

// --- tipos opacos ---------------------------------------------------------
pub type SDL_Window = c_void;
pub type SDL_Renderer = c_void;
pub type SDL_Texture = c_void;
pub type SDL_AudioStream = c_void;
pub type SDL_Gamepad = c_void;
pub type SDL_JoystickID = u32;
pub type SDL_AudioDeviceID = u32;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_Rect {
    pub x: c_int,
    pub y: c_int,
    pub w: c_int,
    pub h: c_int,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_FRect {
    pub x: c_float,
    pub y: c_float,
    pub w: c_float,
    pub h: c_float,
}

/// Un punto en coma flotante: el centro de giro de una textura.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SDL_FPoint {
    pub x: c_float,
    pub y: c_float,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SDL_AudioSpec {
    /// Orden real en SDL3: format, channels, freq.
    pub format: u32,
    pub channels: c_int,
    pub freq: c_int,
}

/// Orden de campos confirmado contra la documentacion de SDL 3.2:
/// displayID, format, w, h, pixel_density, refresh_rate, numerador,
/// denominador, internal.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_DisplayMode {
    pub displayID: u32,
    pub format: u32,
    pub w: c_int,
    pub h: c_int,
    pub pixel_density: c_float,
    pub refresh_rate: c_float,
    pub refresh_rate_numerator: c_int,
    pub refresh_rate_denominator: c_int,
    pub internal: *mut c_void,
}

/// SDL_Event es una union de 128 bytes. En vez de redeclararla entera (que
/// ataria el programa a una version concreta de SDL), la tratamos como un
/// bloque opaco. El tipo esta en el offset 0 y determina los campos validos.
/// El estado de teclado y mandos se consulta con SDL_GetKeyboardState y
/// SDL_GetGamepadButton, que es mas robusto y encaja mejor con libretro.
#[repr(C, align(8))]
#[derive(Clone, Copy)]
pub struct SDL_Event(pub [u8; 128]);

impl Default for SDL_Event {
    fn default() -> Self {
        SDL_Event([0; 128])
    }
}

impl SDL_Event {
    pub fn event_type(&self) -> u32 {
        u32::from_ne_bytes([self.0[0], self.0[1], self.0[2], self.0[3]])
    }
}

// --- constantes -----------------------------------------------------------
pub const SDL_INIT_AUDIO: u32 = 0x0000_0010;
pub const SDL_INIT_VIDEO: u32 = 0x0000_0020;
pub const SDL_INIT_JOYSTICK: u32 = 0x0000_0200;
pub const SDL_INIT_GAMEPAD: u32 = 0x0000_2000;
pub const SDL_INIT_EVENTS: u32 = 0x0000_4000;

pub const SDL_WINDOW_FULLSCREEN: u64 = 0x0000_0001;
pub const SDL_WINDOW_RESIZABLE: u64 = 0x0000_0020;
pub const SDL_WINDOW_HIGH_PIXEL_DENSITY: u64 = 0x0000_2000;

pub const SDL_EVENT_DROP_FILE:u32=0x1000;
pub const SDL_EVENT_DROP_BEGIN:u32=0x1002;
pub const SDL_EVENT_DROP_COMPLETE:u32=0x1003;
pub const SDL_EVENT_KEY_DOWN:u32=0x300;
pub const SDL_EVENT_MOUSE_WHEEL:u32=0x403;
#[repr(C)]
struct SDL_DropEvent {
    kind:u32,reserved:u32,timestamp:u64,window_id:u32,x:f32,y:f32,
    source:*const c_char,data:*const c_char,
}
impl SDL_Event {
    /// # Safety
    /// Debe ser un evento real recién recibido de SDL_PollEvent. SDL3 gestiona
    /// la vida de la cadena y el llamador solo conserva la copia.
    pub unsafe fn drop_file(&self)->Option<PathBuf>{
        if self.event_type()!=SDL_EVENT_DROP_FILE{return None;}
        let p=unsafe{self.0.as_ptr().cast::<SDL_DropEvent>().read_unaligned().data};
        if p.is_null(){return None;}
        let name=unsafe{std::ffi::CStr::from_ptr(p)};
        #[cfg(unix)] {use std::os::unix::ffi::OsStrExt;Some(PathBuf::from(std::ffi::OsStr::from_bytes(name.to_bytes())))}
        #[cfg(not(unix))] {Some(PathBuf::from(name.to_string_lossy().as_ref()))}
    }
}
pub const SDL_EVENT_QUIT: u32 = 0x100;
pub const SDL_EVENT_WINDOW_FIRST: u32 = 0x202;
pub const SDL_EVENT_WINDOW_LAST: u32 = 0x21F;
pub const SDL_EVENT_GAMEPAD_ADDED: u32 = 0x653;
pub const SDL_EVENT_GAMEPAD_REMOVED: u32 = 0x654;

/// Calculados con la macro SDL_DEFINE_PIXELFORMAT:
/// (1<<28) | (tipo<<24) | (orden<<20) | (disposicion<<16) | (bits<<8) | bytes
pub const SDL_PIXELFORMAT_XRGB8888: u32 = 0x1616_1804;
pub const SDL_PIXELFORMAT_ARGB8888: u32 = 0x1636_2004;
pub const SDL_PIXELFORMAT_RGB565: u32 = 0x1515_1002;
pub const SDL_PIXELFORMAT_XRGB1555: u32 = 0x1513_0F02;

pub const SDL_TEXTUREACCESS_STATIC: c_int = 0;
pub const SDL_TEXTUREACCESS_STREAMING: c_int = 1;

pub const SDL_BLENDMODE_NONE: u32 = 0x0000_0000;
pub const SDL_BLENDMODE_BLEND: u32 = 0x0000_0001;

pub const SDL_SCALEMODE_NEAREST: c_int = 0;
pub const SDL_SCALEMODE_LINEAR: c_int = 1;

/// SDL_DEFINE_AUDIO_FORMAT(signo=1, be=0, flt=0, tam=16)
pub const SDL_AUDIO_S16: u32 = 0x8010;
pub const SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK: SDL_AudioDeviceID = 0xFFFF_FFFF;

// Scancodes (iguales que en SDL2)
pub const SCANCODE_A: usize = 4;
pub const SCANCODE_M: usize = 16;
pub const SCANCODE_B: usize = 5;
pub const SCANCODE_C: usize = 6;
pub const SCANCODE_D: usize = 7;
pub const SCANCODE_Q: usize = 20;
pub const SCANCODE_R: usize = 21;
pub const SCANCODE_S: usize = 22;
pub const SCANCODE_W: usize = 26;
pub const SCANCODE_X: usize = 27;
pub const SCANCODE_Z: usize = 29;
pub const SCANCODE_RETURN: usize = 40;
pub const SCANCODE_ESCAPE: usize = 41;
pub const SCANCODE_TAB: usize = 43;
pub const SCANCODE_SPACE: usize = 44;
pub const SCANCODE_MINUS: usize = 45;
pub const SCANCODE_EQUALS: usize = 46;
pub const SCANCODE_PAGEUP: usize = 75;
pub const SCANCODE_PAGEDOWN: usize = 78;
pub const SCANCODE_KP_MINUS: usize = 86;
pub const SCANCODE_KP_PLUS: usize = 87;
pub const SCANCODE_F1: usize = 58;
pub const SCANCODE_F2: usize = 59;
pub const SCANCODE_F3: usize = 60;
pub const SCANCODE_F4: usize = 61;
pub const SCANCODE_F5: usize = 62;
pub const SCANCODE_F6: usize = 63;
pub const SCANCODE_F7: usize = 64;
pub const SCANCODE_F8: usize = 65;
pub const SCANCODE_F9: usize = 66;
pub const SCANCODE_F10: usize = 67;
pub const SCANCODE_F11: usize = 68;
pub const SCANCODE_F12: usize = 69;
pub const SCANCODE_RIGHT: usize = 79;
pub const SCANCODE_LEFT: usize = 80;
pub const SCANCODE_DOWN: usize = 81;
pub const SCANCODE_UP: usize = 82;
pub const SCANCODE_RSHIFT: usize = 229;
pub const SCANCODE_LSHIFT: usize = 225;
pub const SCANCODE_COUNT: usize = 512;

// Botones y ejes de mando en SDL3
pub const SDL_GAMEPAD_BUTTON_SOUTH: c_int = 0;
pub const SDL_GAMEPAD_BUTTON_EAST: c_int = 1;
pub const SDL_GAMEPAD_BUTTON_WEST: c_int = 2;
pub const SDL_GAMEPAD_BUTTON_NORTH: c_int = 3;
pub const SDL_GAMEPAD_BUTTON_BACK: c_int = 4;
pub const SDL_GAMEPAD_BUTTON_GUIDE: c_int = 5;
pub const SDL_GAMEPAD_BUTTON_START: c_int = 6;
pub const SDL_GAMEPAD_BUTTON_LEFT_STICK: c_int = 7;
pub const SDL_GAMEPAD_BUTTON_RIGHT_STICK: c_int = 8;
pub const SDL_GAMEPAD_BUTTON_LEFT_SHOULDER: c_int = 9;
pub const SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER: c_int = 10;
pub const SDL_GAMEPAD_BUTTON_DPAD_UP: c_int = 11;
pub const SDL_GAMEPAD_BUTTON_DPAD_DOWN: c_int = 12;
pub const SDL_GAMEPAD_BUTTON_DPAD_LEFT: c_int = 13;
pub const SDL_GAMEPAD_BUTTON_DPAD_RIGHT: c_int = 14;

pub const SDL_GAMEPAD_AXIS_LEFTX: c_int = 0;
pub const SDL_GAMEPAD_AXIS_LEFTY: c_int = 1;
pub const SDL_GAMEPAD_AXIS_RIGHTX: c_int = 2;
pub const SDL_GAMEPAD_AXIS_RIGHTY: c_int = 3;
pub const SDL_GAMEPAD_AXIS_LEFT_TRIGGER: c_int = 4;
pub const SDL_GAMEPAD_AXIS_RIGHT_TRIGGER: c_int = 5;

// --- tabla de funciones ---------------------------------------------------
macro_rules! sdl_api {
    (
        $( $name:ident : unsafe extern "C" fn($($arg:ty),* $(,)?) $(-> $ret:ty)? ; )*
        // Los de abajo son los que PUEDEN faltar: si la libreria de la
        // maquina no los trae, el programa arranca igual y lo unico que se
        // pierde es lo que dependa de ellos. Un simbolo de estos que falte
        // no puede tumbar el arranque.
        @opcionales
        $( $opt:ident : unsafe extern "C" fn($($oarg:ty),* $(,)?) $(-> $oret:ty)? ; )*
    ) => {
        pub struct Sdl3 {
            #[allow(dead_code)]
            lib: Library,
            pub ruta: PathBuf,
            $( pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)? , )*
            $( pub $opt: Option<unsafe extern "C" fn($($oarg),*) $(-> $oret)?> , )*
        }
        impl Sdl3 {
            fn resolver(lib: Library, ruta: PathBuf) -> Result<Sdl3, String> {
                $(
                    let $name = {
                        let p = lib.symbol(stringify!($name))?;
                        debug!("sdl3", "simbolo {:<34} -> {:p}", stringify!($name), p);
                        unsafe { std::mem::transmute::<*mut c_void,
                            unsafe extern "C" fn($($arg),*) $(-> $ret)?>(p) }
                    };
                )*
                $(
                    let $opt = match lib.symbol(stringify!($opt)) {
                        Ok(p) => {
                            debug!("sdl3", "simbolo {:<34} -> {:p}", stringify!($opt), p);
                            Some(unsafe { std::mem::transmute::<*mut c_void,
                                unsafe extern "C" fn($($oarg),*) $(-> $oret)?>(p) })
                        }
                        Err(e) => {
                            info!("sdl3", "simbolo opcional que no esta: {e}");
                            None
                        }
                    };
                )*
                Ok(Sdl3 { lib, ruta, $( $name, )* $( $opt, )* })
            }
            /// Numero de simbolos que se resuelven al cargar.
            pub const NUM_SIMBOLOS: usize =
                [ $( stringify!($name) ),* ].len() + [ $( stringify!($opt) ),* ].len();
        }
    };
}

sdl_api! {
    SDL_Init: unsafe extern "C" fn(u32) -> bool;
    SDL_Quit: unsafe extern "C" fn();
    SDL_GetError: unsafe extern "C" fn() -> *const c_char;
    SDL_GetVersion: unsafe extern "C" fn() -> c_int;
    SDL_free: unsafe extern "C" fn(*mut c_void);

    SDL_CreateWindow: unsafe extern "C" fn(*const c_char, c_int, c_int, u64) -> *mut SDL_Window;
    SDL_SetWindowFullscreen: unsafe extern "C" fn(*mut SDL_Window, bool) -> bool;
    SDL_SetWindowMinimumSize: unsafe extern "C" fn(*mut SDL_Window,c_int,c_int) -> bool;
    SDL_DestroyWindow: unsafe extern "C" fn(*mut SDL_Window);
    SDL_GetWindowSizeInPixels: unsafe extern "C" fn(*mut SDL_Window, *mut c_int, *mut c_int) -> bool;

    SDL_CreateRenderer: unsafe extern "C" fn(*mut SDL_Window, *const c_char) -> *mut SDL_Renderer;
    SDL_DestroyRenderer: unsafe extern "C" fn(*mut SDL_Renderer);
    SDL_GetRendererName: unsafe extern "C" fn(*mut SDL_Renderer) -> *const c_char;
    SDL_SetRenderVSync: unsafe extern "C" fn(*mut SDL_Renderer, c_int) -> bool;
    SDL_SetRenderDrawColor: unsafe extern "C" fn(*mut SDL_Renderer, u8, u8, u8, u8) -> bool;
    SDL_RenderClear: unsafe extern "C" fn(*mut SDL_Renderer) -> bool;
    SDL_RenderTexture: unsafe extern "C" fn(*mut SDL_Renderer, *mut SDL_Texture, *const SDL_FRect, *const SDL_FRect) -> bool;
    SDL_RenderPresent: unsafe extern "C" fn(*mut SDL_Renderer) -> bool;

    SDL_CreateTexture: unsafe extern "C" fn(*mut SDL_Renderer, u32, c_int, c_int, c_int) -> *mut SDL_Texture;
    SDL_DestroyTexture: unsafe extern "C" fn(*mut SDL_Texture);
    SDL_UpdateTexture: unsafe extern "C" fn(*mut SDL_Texture, *const SDL_Rect, *const c_void, c_int) -> bool;
    SDL_SetTextureScaleMode: unsafe extern "C" fn(*mut SDL_Texture, c_int) -> bool;

    SDL_PollEvent: unsafe extern "C" fn(*mut SDL_Event) -> bool;
    SDL_GetKeyboardState: unsafe extern "C" fn(*mut c_int) -> *const bool;

    SDL_OpenAudioDeviceStream: unsafe extern "C" fn(SDL_AudioDeviceID, *const SDL_AudioSpec, *const c_void, *mut c_void) -> *mut SDL_AudioStream;
    SDL_DestroyAudioStream: unsafe extern "C" fn(*mut SDL_AudioStream);
    SDL_PutAudioStreamData: unsafe extern "C" fn(*mut SDL_AudioStream, *const c_void, c_int) -> bool;
    SDL_GetAudioStreamQueued: unsafe extern "C" fn(*mut SDL_AudioStream) -> c_int;
    SDL_ClearAudioStream: unsafe extern "C" fn(*mut SDL_AudioStream) -> bool;
    SDL_ResumeAudioStreamDevice: unsafe extern "C" fn(*mut SDL_AudioStream) -> bool;
    SDL_PauseAudioStreamDevice: unsafe extern "C" fn(*mut SDL_AudioStream) -> bool;

    SDL_GetGamepads: unsafe extern "C" fn(*mut c_int) -> *mut SDL_JoystickID;
    SDL_OpenGamepad: unsafe extern "C" fn(SDL_JoystickID) -> *mut SDL_Gamepad;
    SDL_CloseGamepad: unsafe extern "C" fn(*mut SDL_Gamepad);
    SDL_GetGamepadName: unsafe extern "C" fn(*mut SDL_Gamepad) -> *const c_char;
    SDL_GetGamepadButton: unsafe extern "C" fn(*mut SDL_Gamepad, c_int) -> bool;
    SDL_GetGamepadAxis: unsafe extern "C" fn(*mut SDL_Gamepad, c_int) -> i16;

    SDL_DelayNS: unsafe extern "C" fn(u64);

    @opcionales
    // Los mapeos de mandos de la comunidad, si el fichero esta.
    SDL_AddGamepadMappingsFromFile: unsafe extern "C" fn(*const c_char) -> c_int;
}

/// Nombres que se prueban, en orden. Primero lo que venga dentro del propio
/// arbol portable (dist/lib), luego el sistema.
fn candidatos(raiz: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for nombre in ["libSDL3.so.0", "libSDL3.so"] {
        v.push(raiz.join("lib").join(nombre));
        v.push(raiz.join(nombre));
    }
    // Sin ruta: deja que el enlazador dinamico lo busque donde toque.
    v.push(PathBuf::from("libSDL3.so.0"));
    v.push(PathBuf::from("libSDL3.so"));
    v
}

impl Sdl3 {
    /// Busca y carga SDL3. `raiz` es la carpeta del programa.
    pub fn cargar(raiz: &Path) -> Result<Sdl3, String> {
        let mut intentos = Vec::new();
        for ruta in candidatos(raiz) {
            match Library::open(&ruta) {
                Ok(lib) => {
                    info!("sdl3", "SDL3 cargado desde '{}'", ruta.display());
                    let sdl = Sdl3::resolver(lib, ruta)?;
                    let v = unsafe { (sdl.SDL_GetVersion)() };
                    info!(
                        "sdl3",
                        "version {}.{}.{} ({} simbolos resueltos)",
                        v / 1_000_000,
                        (v / 1_000) % 1_000,
                        v % 1_000,
                        Sdl3::NUM_SIMBOLOS
                    );
                    if v < 3_002_000 {
                        warn!("sdl3", "SDL anterior a 3.2.0: puede haber firmas distintas");
                    }
                    return Ok(sdl);
                }
                Err(e) => {
                    debug!("sdl3", "no se pudo abrir '{}': {e}", ruta.display());
                    intentos.push(ruta.display().to_string());
                }
            }
        }
        Err(format!(
            "no se encuentra SDL3. Se ha intentado con: {}. \
             Instala SDL3 (en CachyOS/Arch: pacman -S sdl3) o copia libSDL3.so.0 \
             dentro de lib/ junto al ejecutable.",
            intentos.join(", ")
        ))
    }

    pub fn error(&self) -> String {
        unsafe {
            let p = (self.SDL_GetError)();
            if p.is_null() {
                "(sin detalle)".to_string()
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        }
    }

    pub fn nombre_c(s: &str) -> CString {
        CString::new(s).unwrap_or_default()
    }
}
