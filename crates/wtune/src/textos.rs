//! Los textos de la pantalla, en espanol y en ingles.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Idioma {
    Es,
    En,
}

impl Idioma {
    /// `es`, `en` o lo que diga la maquina (`LC_ALL`, `LC_MESSAGES`, `LANG`).
    pub fn de(pedido: &str) -> Idioma {
        let de_la_maquina = || {
            ["LC_ALL", "LC_MESSAGES", "LANG"]
                .iter()
                .filter_map(|v| std::env::var(v).ok())
                .find(|v| !v.is_empty())
                .unwrap_or_default()
        };
        let t = match pedido.to_ascii_lowercase().as_str() {
            "es" => return Idioma::Es,
            "en" => return Idioma::En,
            _ => de_la_maquina().to_ascii_lowercase(),
        };
        if t.starts_with("es") {
            Idioma::Es
        } else {
            Idioma::En
        }
    }
}

#[derive(Clone, Copy)]
pub enum T {
    Vacia,
    Sonando,
    Rapido,
    Pausa,
    Parado,
    Repetir,
    RepNo,
    RepUna,
    RepTodas,
    NoSeToca,
    De,
    // Las pantallas.
    Biblioteca,
    Explorador,
    Menu,
    SinCarpetas,
    SinCarpetasComo,
    CarpetaVacia,
    Subir,
    CancionesAqui,
    // El menu.
    MVolver,
    MAnadir,
    MQuitar,
    MQuitarCual,
    MVista,
    VistaLista,
    VistaCaratulas,
    MVolumen,
    MIgualar,
    MVisual,
    VisualOnda,
    VisualBarras,
    Si,
    Vol,
    MIdioma,
    MSalir,
    // Los pies de ayuda.
    AyudaSonando,
    AyudaSonandoSola,
    AyudaBiblioteca,
    AyudaExplorador,
    AyudaMenu,
}

pub fn t(i: Idioma, c: T) -> &'static str {
    let es = i == Idioma::Es;
    match c {
        T::Vacia => if es { "NO HAY CANCIONES" } else { "NO TUNES" },
        T::Sonando => if es { "SONANDO" } else { "PLAYING" },
        T::Rapido => if es { "AVANCE RÁPIDO" } else { "FAST FORWARD" },
        T::Pausa => if es { "EN PAUSA" } else { "PAUSED" },
        T::Parado => if es { "PARADO" } else { "STOPPED" },
        T::Repetir => if es { "REPETIR" } else { "REPEAT" },
        T::RepNo => "NO",
        T::RepUna => if es { "LA CANCIÓN" } else { "TUNE" },
        T::RepTodas => if es { "TODAS" } else { "ALL" },
        T::NoSeToca => if es { "no se puede reproducir" } else { "cannot be played" },
        T::De => if es { "de" } else { "of" },
        T::Biblioteca => if es { "BIBLIOTECA" } else { "LIBRARY" },
        T::Explorador => if es { "ELIGE UNA CARPETA DE MÚSICA" } else { "CHOOSE A MUSIC FOLDER" },
        T::Menu => if es { "MENÚ" } else { "MENU" },
        T::SinCarpetas => if es { "AÚN NO HAY CARPETAS DE MÚSICA" } else { "NO MUSIC FOLDERS YET" },
        T::SinCarpetasComo => if es { "Pulsa A para elegir dónde está tu música" } else { "Press A to choose where your music is" },
        T::CarpetaVacia => if es { "Aquí no hay música" } else { "No music here" },
        T::Subir => if es { "(subir)" } else { "(up)" },
        T::CancionesAqui => if es { "canciones en esta carpeta" } else { "tunes in this folder" },
        T::MVolver => if es { "Volver" } else { "Back" },
        T::MAnadir => if es { "Añadir carpeta de música" } else { "Add a music folder" },
        T::MQuitar => if es { "Quitar de la biblioteca:" } else { "Remove from the library:" },
        T::MQuitarCual => if es { "Quitar una carpeta de música..." } else { "Remove a music folder..." },
        T::MVista => if es { "Carpetas" } else { "Folder view" },
        T::VistaLista => if es { "LISTA" } else { "LIST" },
        T::VistaCaratulas => if es { "CARÁTULAS" } else { "COVERS" },
        T::MVolumen => if es { "Volumen" } else { "Volume" },
        T::MIgualar => if es { "Igualar volumen" } else { "Normalize volume" },
        T::MVisual => if es { "Visor" } else { "While playing, show" },
        T::VisualOnda => if es { "LA ONDA" } else { "THE WAVE" },
        T::VisualBarras => if es { "BARRAS DE ECUALIZADOR" } else { "EQUALIZER BARS" },
        T::Si => if es { "SÍ" } else { "YES" },
        T::Vol => "VOL",
        T::MIdioma => if es { "Idioma: Español" } else { "Language: English" },
        T::MSalir => if es { "Salir de WTune" } else { "Quit WTune" },
        T::AyudaSonando => if es { "A REPRODUCIR  X PAUSA  L1/R1 PISTA  Y REPETIR  B CONVERTIR  L3 PANTALLA" } else { "A PLAY  X PAUSE  L1/R1 TRACK  Y REPEAT  B CONVERT  L3 DISPLAY" },
        T::AyudaSonandoSola => if es { "A REPRODUCIR  X PAUSA  L1/R1 PISTA  Y REPETIR  B CONVERTIR  L3 PANTALLA" } else { "A PLAY  X PAUSE  L1/R1 TRACK  Y REPEAT  B CONVERT  L3 DISPLAY" },
        T::AyudaBiblioteca => if es { "A ABRIR  X REPRODUCIR CARPETA  B ATRÁS  Y SONANDO  START MENÚ" } else { "A OPEN  X PLAY FOLDER  B BACK  Y NOW PLAYING  START MENU" },
        T::AyudaExplorador => if es { "A ENTRAR   X ELEGIR ESTA CARPETA   B CANCELAR" } else { "A ENTER   X CHOOSE THIS FOLDER   B CANCEL" },
        T::AyudaMenu => if es { "A ELEGIR   IZQUIERDA/DERECHA CAMBIAR   B VOLVER" } else { "A SELECT   LEFT/RIGHT CHANGE   B BACK" },
    }
}
