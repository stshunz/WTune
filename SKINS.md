# WTune Hi-Fi · WT-01 · Linux x86-64

## Carátulas, listas y reproducción aleatoria

En WTune Hi-Fi y Pulse, cada pista puede mostrar su propia portada JPEG o PNG. Se buscan las etiquetas ID3 de MP3, el bloque PICTURE de FLAC y los campos METADATA_BLOCK_PICTURE o COVERART de OGG. Sin portada incrustada se busca una imagen en la carpeta. La biblioteca también puede mostrarla en el panel lateral. Los paneles de Winamp conservan su propio diseño.

**Abrir listas.** Suelta un archivo .m3u o .m3u8 sobre WTune, selecciónalo en la biblioteca o pásalo como argumento. Se admiten archivos locales con rutas absolutas, rutas relativas al directorio de la lista y enlaces file:// locales. Se conservan el orden y las entradas duplicadas. Las carpetas se reproducen sin expandir sus listas para evitar duplicar álbumes. Las direcciones de Internet, listas anidadas y archivos ausentes se omiten. El límite por lista es de 8 MiB.

**Guardar listas.** En el reproductor, elige Menú → Guardar lista M3U8. Se crea Listas/WTune-001.m3u8, WTune-002.m3u8 y así sucesivamente junto a wtune.cfg. El AppImage usa WTune.AppImage.home/Listas/. Puedes cambiar el nombre del archivo. La lista se vuelve a abrir desde Biblioteca → Listas. Las rutas son relativas y solo apuntan a tu música. Al trasladar la colección conserva la estructura de carpetas. Los archivos con varias pistas usan una etiqueta #WTUNE-SUB para que WTune recupere la subpista correcta.

**Random.** Actívalo en Menú → Random, con RANDOM en Hi-Fi, SHUFFLE en Classic o SHUF en Modern. La preferencia queda guardada. El orden visible de la lista se mantiene. Cada entrada se reproduce una vez por ronda, salvo que elijas una pista a mano. Anterior recorre el historial y Siguiente vuelve a avanzar por él. Con Repetir todas empieza una ronda distinta al terminar. Repetir una mantiene la misma pista. Las listas guardadas y las conversiones usan el orden visible.

## Música y conversión

Puedes abrir MP3, OGG Vorbis y FLAC desde la biblioteca o soltando archivos y carpetas sobre WTune. La lista admite música y chiptunes juntos. Se leen título, artista y álbum cuando están disponibles. El motor reproduce en estéreo a 44,1 kHz y 16 bits. Las pistas mono se duplican en ambos canales y otras frecuencias se remuestrean.

Haz clic derecho en una canción o selecciónala con la cruceta y pulsa **B**. Elige **Convertir a MP3**, **Convertir a OGG** o **Convertir a FLAC** y confirma con clic o **A**. También puedes convertir la lista completa. En la biblioteca, si el archivo tiene varias subpistas, puedes convertir la primera o el archivo completo. Para elegir una subpista concreta abre la lista del reproductor. La pista se convierte desde el principio. La lista usa el orden de reproducción y omite las entradas no reproducibles. En archivos con varias canciones se exporta una por pista. La conversión funciona en segundo plano. Espera al aviso final antes de cerrar WTune, porque al salir se cancela el trabajo pendiente.

- El AppImage guarda las pistas en `WTune.AppImage.home/output/`. En el paquete ZIP se guardan en `output/` junto a wtune. Los duplicados se numeran y los originales no se modifican.
- MP3 y OGG Vorbis usan compresión con pérdida. FLAC conserva sin pérdida la salida estéreo de WTune a 44,1 kHz y 16 bits. No recupera lo perdido en un MP3 ni conserva la resolución original de archivos de alta resolución.
- Se exporta el audio sin el volumen de escucha, el ecualizador ni la normalización automática. Los bucles y las pistas sin duración usan las reglas del reproductor. Una pista sin duración puede cortarse por silencio o a los 150 segundos.
- Desde un terminal se puede limitar la duración y elegir una pista concreta. Los siguientes ejemplos requieren rutas de salida que no existan.

```bash
./WTune.AppImage --mp3 "Last Wave.mp3" "Last Wave.vgm"
./WTune.AppImage --ogg "Pista 2.ogg" --tune 2 "Juego.nsf"
./WTune.AppImage --flac "Intro.flac" --seconds 60 "Intro.vgz"
```

Las compilaciones desde el código fuente necesitan las bibliotecas de audio indicadas en el README. No hace falta instalar FFmpeg. La versión compilada es para Linux x86-64.
## Navegación con el ratón

Desde el reproductor, pulsa **← Biblioteca** o haz clic derecho fuera de las pistas para volver a la carpeta abierta. La reproducción continúa. Para subir un nivel usa **Volver**, el clic derecho fuera de las canciones o el botón lateral de retroceso. En la biblioteca, la línea inferior con el título en reproducción te devuelve al reproductor. En la raíz, el clic derecho también vuelve al reproductor si hay una canción activa.

Usa **Menú** en la cabecera para abrir los ajustes. En el menú y el selector de carpetas puedes usar el clic derecho para volver.

Cuando no caben todas las pistas, usa la rueda, arrastra la barra vertical o pulsa sobre su recorrido. La canción no cambia hasta que elijas otra pista. En la biblioteca, el selector y la vista de carátulas también puedes arrastrar la barra. La rueda sigue moviendo la selección en estas vistas.

## AppImage y Classic HD

El AppImage abre directamente el reproductor en ventana aunque haya ajustes anteriores. Pulsa L3 (stick izquierdo) o F11 para alternar con pantalla completa durante la sesión. Puedes abrir la biblioteca desde el botón Biblioteca o con ./WTune.AppImage --menu.

En Linux x86-64, guarda WTune.AppImage en una carpeta con permisos de escritura y ejecución. Dale permiso de ejecución con `chmod +x WTune.AppImage` y ábrelo. Usa `./WTune.AppImage --demo` para escuchar los ejemplos. Para Steam Deck, añade el AppImage como juego externo sin Proton.

Junto al AppImage se crea `WTune.AppImage.home/` con wtune.cfg, skins/ y los registros. Guarda ahí tus temas adicionales. Puedes copiar tu wtune.cfg anterior con WTune cerrado. Para actualizar conserva la carpeta y sustituye el AppImage con el mismo nombre.

Abre el menú con Start, M o Tab y selecciona Skin → Classic HD con las flechas. Esta versión redibuja botones, rótulos, ecualizador y lista a la resolución de salida. Si quieres usar Classic.wsz, aporta tu propia copia. El tema inicial es WTune Hi-Fi.

## Paquete portátil sin AppImage

Descomprime el paquete completo en una carpeta con permisos de escritura y ejecución. Abre `Demo.sh` para escuchar ocho pistas VGM originales o `wtune` para elegir tu música. Para Steam Deck, añade el ejecutable nativo `wtune` a Steam como juego externo y deja desactivada la compatibilidad con Proton. Desde un terminal puedes usar `./wtune --windowed ./demo`.

El paquete compilado arranca en español, con barras y volumen al 75 %. El registro se guarda en `logs/`. Para empezar con tu biblioteca crea `music/` junto a `wtune` o usa Añadir carpeta de música. Dentro del explorador, A entra en una carpeta y X añade la carpeta abierta.

## Biblioteca y selector de carpetas

Pulsa **Añadir carpeta** en la biblioteca o entra desde el menú. Con A, Enter o un clic abres una carpeta. La ruta superior y la ficha de la derecha indican la carpeta abierta. En la izquierda aparecen las subcarpetas y, cuando hay espacio, una muestra de los archivos musicales. El contador solo incluye los archivos del nivel abierto. Pulsa **Añadir esta carpeta**, X o Espacio para guardarla. B o Esc cancela. Para subir un nivel elige la primera fila.

En la biblioteca, selecciona una carpeta y pulsa X o **Reproducir** para escuchar su contenido. A o un clic abre la carpeta. La rueda del ratón mueve la selección. Se mantiene la vista opcional de carátulas.

## Modo ventana y arrastre

Pulsa L3 o F11. También puedes alternar entre **Pantalla completa** y **Modo ventana** desde el menú (Start, M o Tab). La elección se guarda al cerrar normalmente. La ventana se puede mover y redimensionar. El acceso `Ventana.sh` arranca directamente en el reproductor en ventana sin cambiar la preferencia guardada. Equivale a `./wtune --player --windowed`.

Desde el gestor de archivos del escritorio suelta una o varias carpetas o pistas sobre WTune. La aplicación busca música en segundo plano y mantiene el límite de seis niveles del lector de carpetas. Cuando encuentra una pista válida, sustituye la cola y comienza a reproducir. Si la selección no contiene música compatible, conserva lo que estaba sonando. Arrastrar no copia archivos ni guarda las carpetas en la biblioteca. Usa **Añadir carpeta** para conservarlas.

## Modos de arranque

- Player.sh o ./wtune --player abre el reproductor con la skin guardada. Si hay una carpeta music/ junto al ejecutable, prepara sus canciones y espera a que pulses A o Enter. Si no hay canciones, el reproductor abre vacío. No elige ninguna carpeta por ti ni arranca las demos. Con bibliotecas grandes, preparar la lista de music/ puede llevar tiempo.
- Menu.sh o ./wtune --menu abre la biblioteca habitual.
- El ejecutable wtune sin argumentos obedece a Start → Arranque. Cambia la opción con izquierda o derecha y sal normalmente. También puedes escribir startup = player o startup = menu en wtune.cfg. Por defecto se abre la biblioteca. Los dos accesos .sh tienen prioridad para esa sesión.
- En el reproductor pulsa B sobre una pista y elige **Ir a biblioteca**. También puedes pulsar el botón Biblioteca. Y o R recupera el reproductor desde la biblioteca. Con la lista vacía, A o Enter también abre la biblioteca. Start o M abre los ajustes.
- Con rutas explícitas se mantiene la reproducción inmediata de los archivos o carpetas solicitados. Demo.sh sigue arrancando las demos.
- En Steam puedes crear dos accesos al mismo ejecutable nativo y usar --player o --menu en sus parámetros de lanzamiento.

## Pantalla completa y texto HD

En monitores de 1440 × 900 o superiores, el panel ocupa por defecto cinco sextas partes del ancho y el alto. Por ejemplo, a 1920 × 1080 queda centrado a 1600 × 900. El texto de las pistas se dibuja a 24 píxeles en Full HD, en negrita para la selección. Classic.wsz usa ampliación entera sin interpolación siempre que hay espacio para los dos paneles y la lista. Con el tamaño automático se usan 3× a 1920 × 1080 y 2× a 1280 × 800. Las demás skins clásicas conservan el filtro bicúbico. Los trazos finos de los botones y títulos clásicos se ajustan a los píxeles de salida. La lista conserva su tipografía HD. En Pulse, el botón circular de reproducción y pausa y las flechas se dibujan con bordes suavizados.

En wtune.cfg, panel_percent = auto activa el tamaño predeterminado. Puedes escribir un número entero de 75 a 100 sin el signo de porcentaje y reiniciar WTune. El valor 100 ocupa toda la pantalla. Las pantallas de 1280 × 800 y 1280 × 720 y el modo ventana siguen utilizando toda el área disponible.

Para actualizar una instalación anterior, basta con cerrar WTune y extraer la actualización junto al ejecutable. La actualización de biblioteca incluye wtune, Ventana.sh y SKINS.md. Se conservarán la configuración y las skins. Si descomprimes desde Android y pierdes los permisos, ejecuta chmod +x wtune Player.sh Menu.sh Ventana.sh en la carpeta de WTune desde Linux.

## El receptor WT-01

En WTune Hi-Fi, cada aguja gira sobre un eje fijo oculto bajo su tapa negra. Las marcas siguen el arco de la punta y el trazo pasa por delante de las letras VU. Hi-Fi arranca por defecto en el paquete nuevo. Si conservas tu wtune.cfg, elige WTune Hi-Fi en el menú. El frontal se muestra durante la reproducción. La biblioteca usa la tipografía y los colores del menú.

- **Carátulas.** Coloca un archivo cover.png en la carpeta de cada álbum. También se reconocen nombres como front.png, folder.png y portada.png. Si falta la imagen aparece el paisaje de WTune. La opción de carátulas de la biblioteca es independiente.
- **Vúmetros.** Cada aguja indica el nivel RMS de su canal tras aplicar la normalización y el volumen. El cero de la escala corresponde a −12 dBFS RMS. Son indicadores digitales orientativos. En mono las agujas se mueven juntas.
- **Pantalla.** Pulsa Visor para alternar entre barras y onda. Con mando, abre Start y cambia la opción de visualización. La línea naranja indica el progreso cuando se conoce la duración.
- **Transporte.** Las cinco teclas son anterior, reproducir, pausa, detener y siguiente. Pulsa una pista para reproducirla. Pulsa en la escala del dial para ajustar el volumen. Repetir alterna entre desactivado, una y todas.
- **Resolución.** A 1280 × 800 el diseño usa una cuadrícula de 640 × 400 con texto a 1280 × 800. Hi-Fi requiere al menos 500 × 320 interiores. En tamaños inferiores WTune muestra una vista más sencilla.
- **Demos.** Demo.sh abre Night Drive, ocho composiciones VGM con registro de estéreo de Game Gear, bajo centrado y dos voces repartidas entre canales.

## Cambiar de skin

1. Copia tus archivos .wal compatibles, .wsz, .zip o .skin en `skins/`. Las skins externas se aportan por separado. Vuelve a abrir WTune si estaba en marcha.
2. Pulsa Start, M o Tab. Baja hasta Skin y usa izquierda o derecha. La vista previa se actualiza al cambiar de tema. A o Enter avanza una posición.
3. Pulsa B o Esc para volver. El cierre normal guarda la elección en `wtune.cfg`.

WTune Hi-Fi, WTune Pulse y Original van integradas. Amatista y Glaciar son paletas editables de Pulse. Duplica una con otro nombre y cambia los colores RGB de seis cifras. Las claves son accent (resaltado), background (fondo), panel (selección), sky (cielo), horizon (horizonte) y sun (sol). Mantén oscuros fondo y panel para conservar el contraste. Las líneas que empiezan por # son comentarios. La biblioteca y el explorador conservan sus listas y carátulas de WTune.

## Winamp Modern

En el menú Skin elige `Winamp-Modern.wal` y vuelve con B o Esc. Si prefieres editar `wtune.cfg` con el programa cerrado, usa `skin = Winamp-Modern.wal`. Se mantiene el modo de inicio que tenías configurado.

WTune interpreta siete mapas de imágenes PNG del diseño Modern 5.66 y añade sus textos HD, controles, lista de reproducción y ecualizador de diez bandas. El botón Menú de la cabecera abre los ajustes, SHUF activa el modo aleatorio y REP cambia la repetición. E o R3 activa el control del ecualizador como en las skins clásicas. No se ejecutan scripts ni se interpretan los diseños XML. Otros .wal con estructuras diferentes no son compatibles. Algunos adornos de ventana y la barra de progreso son solo indicadores.

El archivo de skin es Winamp5 Base Skin, de Sven Kistner, distribuido en el proyecto Webamp como [WinampModern566.wal](https://github.com/captbaritone/webamp/blob/master/packages/webamp-modern/assets/skins/WinampModern566.wal). Se incluye sin modificar salvo el nombre del archivo. La integración con WTune es una adaptación.

## Winamp clásico

Copia el .wsz o .zip en `skins/` sin descomprimirlo. En la vista de reproducción WTune usa MAIN.BMP para el reproductor, EQMAIN.BMP para el ecualizador y PLEDIT.BMP para el marco y los controles de la cola. Los colores de las canciones, la pista en reproducción, el fondo y la selección se leen de PLEDIT.TXT. WTune conserva la tipografía de alta definición, la biblioteca y el menú. Si falta un gráfico secundario se utiliza un visualizador o una lista sencilla. En ventanas pequeñas se usa la vista compacta.

Pulsa una canción para reproducirla. Puedes arrastrar cada deslizador con el ratón o entrar en el ecualizador con E o R3. Usa izquierda y derecha para elegir el preamplificador o una de las diez bandas y arriba y abajo para ajustar la ganancia. El rango real es ±12 dB aunque la imagen de algunas skins indique otra escala. A o Enter activa o desactiva el efecto, X o Espacio pone el control seleccionado a cero, Y o R recorre los perfiles plano, graves, voz y curva en V. Sal con B, Esc, E o R3. AUTO compensa una vez el mayor realce con el preamplificador. PRESETS cambia de perfil. El ajuste se guarda en winamp_eq en wtune.cfg al cerrar y se comparte entre las skins con ecualizador.

Se aceptan ZIP sin cifrar, almacenados o Deflate, con MAIN.BMP de al menos 275 × 116 y BMP sin compresión de 1, 4, 8, 24 o 32 bits o comprimidos RLE4 y RLE8. Se admiten subcarpetas interiores y mayúsculas. Límites de 16 MiB por archivo, 1024 entradas y 8 MiB en recursos descomprimidos. No se interpretan scripts, ventanas adicionales, balance ni regiones transparentes. Algunos botones del gráfico, como SUB, son decorativos.

## Controles

| Acción | Mando | Teclado |
|---|---|---|
| Seleccionar o reproducir | A | Enter |
| Pausar o reanudar | X | Espacio |
| Cambiar pista | L1 / R1 | Re Pág / Av Pág |
| Repetición | Y | R |
| Volumen | L2 / R2 | − / + del teclado numérico |
| Parar | Select | S |
| Menú | Start | M o Tab |
| Opciones de canción | B sobre la pista | Clic derecho sobre la pista |
| Cambiar pantalla | L3 | F11 |
| Atrás | B en menús y carpetas | Esc |
| Salir | Menú → Salir | Q |

Con ratón puedes pulsar la cabecera para abrir el menú, elegir una fila y usar el transporte y volumen de Pulse. En el menú, pulsa la mitad izquierda o derecha de la fila Skin. En el panel Winamp puedes usar anterior, reproducción, pausa, parada, siguiente, repetición y volumen. En ventanas pequeñas usa el mando o el teclado. A partir de 510 × 308 píxeles internos se muestra la vista completa de Pulse. En pantallas menores se usa la vista original o el panel compacto de la skin clásica.

