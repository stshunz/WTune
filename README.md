# WTune

Reproductor de chiptunes y música para Linux con interfaz en español e inglés, mando, ratón, skins y conversión a MP3, Ogg Vorbis y FLAC.

**WTune 1.0.2 · edición de código fuente para Linux.** Consulta el [alcance de la auditoría de la 1.0.0](docs/AUDITORIA.md) antes de redistribuir binarios.

El reproductor registra 204 extensiones de audio y admite listas M3U y M3U8. Las pruebas de las 12 incorporaciones de la versión 1.0.0 se ejecutan sin motor privado. La compatibilidad varía según los chips, los efectos y los recursos que acompañan a la canción. Consulta [formatos y límites](docs/FORMATOS.md), [chips arcade](docs/CHIPS.md) y [componentes externos](docs/TERCEROS.md).

## Audio en la versión 1.0.2

Se admiten M4A con AAC o ALAC y AAC en ADTS, además de MP3 con una cabecera ID3v2 vacía. La reproducción y la conversión a MP3, OGG o FLAC funcionan con el auxiliar wt-media incluido en la compilación. Se conserva el fichero original por defecto. Los archivos con DRM quedan fuera del soporte. La duración de un AAC sin contenedor MP4 puede ser aproximada.

Para repetir la prueba con señales sintéticas ejecuta `python3 tools/tests/media.py dist/wtune`. Solo para generar esos ejemplos se necesita el programa ffmpeg con libmp3lame.

## Pruebas de las doce extensiones de la versión 1.0.0

Ejecuta `python3 tools/tests/pack202.py Pruebas-202` y abre `Pruebas-202/Probar las 12.m3u8`. Empieza con el volumen bajo. Las pistas comprueban PSF2, SNSF, módulos de Furnace y FamiTracker y perfiles Namco. Conserva los ejecutables wt-* junto a wtune.

## Pruebas de recreativas

La AppImage arranca en ventana y crea una carpeta Pruebas-Arcade en su directorio .home. Arrástrala al reproductor o inicia la AppImage con --arcade. Para generar las mismas pistas desde las fuentes ejecuta `python3 tools/demo_arcade.py dist/Pruebas-Arcade`. Consulta [los detalles de los tres chips](docs/CHIPS.md).

## Compilar y probar

Necesitas Rust y Cargo (probados con 1.90), compiladores C y C++17, Bash y Linux. El reproductor enlaza con libsndfile.so.1, libsamplerate.so.0, libgme.so.0 y libopenmpt.so.0. Para la ventana usa libSDL3.so.0. Los ejemplos y pruebas necesitan Python 3 y un compilador C.
 
Para compilar los auxiliares se necesitan CMake, Make, Python 3, zlib y las cabeceras de AdPlug, libbinio, OpenMPT, libxmp, libsidplayfp y libarchive. La lista para Ubuntu se encuentra en .github/workflows/ci.yml. La variable WTUNE_SDK permite indicar otro prefijo para las cabeceras y bibliotecas de wt-retro.

~~~bash
bash compilar.sh
python3 tools/demo.py dist/demo
./dist/wtune --windowed --player dist/demo
~~~

El script no instala paquetes. La primera compilación descarga unos 106 MiB de fuentes de terceros mediante curl y comprueba los 16 SHA-256 de [sources.lock](engines/sources.lock) y el de FFmpeg en [build.sh](engines/media/build.sh). Se necesitan además tar, gzip, xz, patch, sha256sum y pkg-config. Usa CMake 3.31 o una versión compatible. Para reutilizar las descargas, conserva target/sources o indica su ruta absoluta con WTUNE_SOURCES. Con la caché completa puedes ejecutar `WTUNE_OFFLINE=1 bash compilar.sh test`. WTUNE_JOBS controla los trabajos de Play! y Furnace y vale 4 por defecto.

 La orden `bash compilar.sh test` ejecuta las pruebas con SDL3 simulada. Puedes ejecutar `./dist/wtune --formats` sin entorno gráfico.

## Uso

- Arranca en ventana. Usa `--menu` para el menú inicial o `--player` para el reproductor. Arrastra una carpeta sobre la ventana.
- Pulsa F11 o L3 para cambiar de modo de pantalla. Usa el botón derecho o B sobre una canción para abrir las opciones de conversión. En **Carpeta de salida** entra con A o Intro y confirma la carpeta abierta con X, Espacio o el ratón. El destino queda en wtune.cfg. **Usar output/** restaura la ruta portable. Selecciona después MP3, OGG o FLAC.
- Durante la conversión se muestra el porcentaje de audio procesado. En lote cada pista tiene igual peso. Si se desconoce la duración se muestra una barra en movimiento.
- **Original · Conservar** es el valor inicial de cada conversión. Cámbialo a **Preguntar** antes de convertir una pista individual para decidir después de guardar y comprobar el audio. El borrado definitivo requiere elegirlo expresamente. B o Esc conservan el archivo. Las listas guardadas fuera de WTune no se modifican.
- El borrado se limita a audio convencional y pistas independientes VGM, VGZ, PSG, MOD, XM, IT, S3M, SPC, GYM y S98. Quedan protegidos los lotes, las subpistas, los enlaces simbólicos, los archivos sin duración verificable y los que cambien antes de confirmar.
- Mantén pulsada la derecha del teclado o cruceta, o el botón de pista siguiente con el ratón, para avanzar a 4×. Suelta para seguir a velocidad normal. Un toque corto cambia de pista.
- Guarda tus skins en `dist/skins/` o en `$WTUNE_HOME/skins/` si has definido esa ruta. Las skins externas dependen de sus recursos y diseño. WTune no ejecuta sus scripts.
- Un [motor externo](docs/PCM.md) puede ampliar los formatos. El programa solo lo inicia si defines explícitamente `WTUNE_DECODER` (preferente) o `WTUNE_FALLBACK` (solo tras un fallo de apertura) con una ruta absoluta. Instala únicamente motores de confianza.

~~~bash
./dist/wtune --info dist/demo/Afterglow.vgm
./dist/wtune --seconds 10 --flac muestra.flac dist/demo/Afterglow.vgm
~~~

## Licencia

Las aportaciones originales de WTune se distribuyen bajo [GPL-3.0-only](LICENSE). Los programas y componentes de terceros mantienen sus términos individuales. Consulta los [avisos de terceros y los límites de distribución](NOTICE.md). Este repositorio se entrega sin AppImage ni motores privados.


## Preparar el repositorio

Utiliza únicamente el árbol de fuentes, incluidos .github, .gitattributes y .gitignore. Ejecuta `python3 tools/comprobar_fuentes.py` en la copia Git para detectar archivos binarios y rutas prohibidas en el índice. La comprobación no valida la compatibilidad jurídica. No incluyas dist, target, la AppImage de ensayo ni tu biblioteca musical.
