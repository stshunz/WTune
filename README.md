# WTune · 0.2.0-beta.6

**[Beta 6](docs/BETA6.md)** · SC68 para Atari ST y Amiga, ZSM para Commander X16 y conversiones en `output/`.

**[Beta 5](docs/BETA5.md)** · SNSF y miniSNSF, SSEQ con bancos independientes, XGM multipista, XGM2 y MIDI. El motor SNSF incorpora componentes de uso personal no comercial.

**Beta 4** · Clic derecho o B sobre una canción para convertir. L3 o F11 para alternar entre ventana y pantalla completa. El modo aleatorio se llama Random en la interfaz española.

[Novedades y pruebas de la beta 3](docs/BETA3.md) · [Guía de la beta arcade y PS2](docs/BETA.md)

**Reproductor de chiptunes y música para Linux y Steam Deck**, escrito en Rust con SDL3. Abre un álbum de recreativa, mezcla sus pistas con tu música habitual y guarda la selección como lista M3U8.

![Reproductor WTune Hi-Fi con su lista de pistas](docs/img/wtune.png)

[Formatos y compatibilidad](docs/FORMATOS.md) · [Controles y skins](SKINS.md) · [Próximos pasos](docs/ROADMAP.md) · [Colaborar](CONTRIBUTING.md)

## Qué puedes hacer

- Arrastrar archivos, carpetas y listas locales al reproductor. Navegar por la biblioteca con mando, teclado o ratón.
- Reproducir VGM/VGZ, NSF, SPC, PSF de PlayStation, QSF, módulos de tracker, MP3, OGG Vorbis y FLAC, entre otros.
- Ver portadas incrustadas y de carpeta, activar Random y guardar listas que conservan las subpistas.
- Elegir WTune Hi-Fi, Pulse o Classic HD y cargar skins externas compatibles de Winamp.
- Exportar una pista o toda la lista a MP3, OGG Vorbis o FLAC. La línea de comandos también permite generar WAV.

## Primer arranque

Si tienes una compilación **AppImage x86-64**, guárdala en una carpeta con permisos de escritura y ejecución. El AppImage arranca directamente en ventana y crea `WTune.AppImage.home/` a su lado.

```bash
chmod +x WTune.AppImage
./WTune.AppImage
```

Para escuchar las canciones de demostración, ejecuta `./WTune.AppImage --demo`. En Steam Deck puedes añadir el AppImage a Steam desde el modo escritorio como aplicación nativa de Linux, sin activar Proton. L3 (pulsar el stick izquierdo) o F11 alternan entre ventana y pantalla completa.

### Compilar desde este repositorio

Necesitas Rust estable con Cargo, compiladores C y C++, CMake, Make, cabeceras de zlib y Linux, Bash, Python 3, libsndfile con soporte MPEG, Vorbis y FLAC, y libsamplerate. Para la interfaz necesitas SDL3. En CachyOS los paquetes de audio se llaman `libsndfile`, `libsamplerate` y `sdl3`. Usa ./compilar.sh para compilar también los motores auxiliares wt-arcade, wt-ps2, wt-retro y wt-pmd. Las dependencias Rust necesarias están en el árbol y Cargo usa el fichero de bloqueo sin descargar crates.

Para compilar la beta 3 instala en el entorno de desarrollo las cabeceras de libsidplayfp 2.x con ReSID, AdPlug, libbinio, libopenmpt, libarchive y libxmp. La integración continua incluye los nombres de los paquetes para Ubuntu. Con un SDK externo usa WTUNE_SDK para indicar el prefijo que contiene include y lib. El ejecutable AppImage incluye las bibliotecas de ejecución.

```bash
./compilar.sh release
./dist/wtune --windowed ./dist/demo
```

El directorio `dist/` se reconstruye al compilar. Mueve la carpeta completa a otra ubicación para conservar tu configuración, listas y exportaciones entre compilaciones. Mantén tu música fuera del directorio de compilación.

| Arranque | Comando |
|---|---|
| Reproductor en ventana | `./dist/wtune --windowed --player` |
| Biblioteca | `./dist/wtune --menu` |
| Álbum o lista | `./dist/wtune "/ruta/a/mi álbum"` |
| Extensiones y descripciones | `./dist/wtune --formats` |

### Crear un AppImage

En Linux x86-64 necesitas Inkscape, mksquashfs (squashfs-tools) y el [runtime Type 2 para x86-64](https://github.com/AppImage/type2-runtime/releases). Para una compilación portable, prepara un directorio dedicado con SDL3, libsndfile.so.1, libsamplerate.so.0, las dependencias de audio y sus avisos. El script copia todo su contenido. Evita apuntarlo a una carpeta general del sistema.

```bash
WTUNE_LIB_DIR="$PWD/vendor-local/lib" ./compilar.sh release
./appimage/build.sh dist ./vendor-local/runtime-x86_64
./WTune.AppImage --demo
```

Sin WTUNE_LIB_DIR, el script busca SDL3 en el sistema y las demás bibliotecas se resuelven en el equipo de destino. Comprueba el resultado en el sistema de destino antes de distribuirlo.

## Controles y temas

| Acción | Mando | Teclado o ratón |
|---|---|---|
| Abrir o reproducir | A | Intro o clic |
| Pausar | X | Espacio |
| Pista anterior o siguiente | L1 / R1 | Re Pág / Av Pág |
| Opciones de canción | B sobre la pista | Clic derecho sobre la pista |
| Volver a la biblioteca | B → Ir a biblioteca | Botón Biblioteca o clic derecho fuera de la lista |
| Ventana y pantalla completa | L3 | F11 |
| Ver más pistas | Cruceta | Rueda o barra de desplazamiento |
| Abrir menú | Start | M o Tab |

Copia tus archivos de skin en `WTune.AppImage.home/skins/` o en `dist/skins/` si ejecutas el binario. Reinicia WTune y abre **Menú → Skin**. Las skins clásicas .wsz y .zip se leen sin descomprimir. El soporte .wal se limita a diseños compatibles con Winamp Modern 5.66. Las skins externas no se distribuyen en este repositorio.

## Convertir música

![Selección de formato y alcance de la conversión](docs/img/convertir.png)

Haz clic derecho en una canción o selecciónala con la cruceta y pulsa **B**. Elige **Convertir a MP3**, **Convertir a OGG** o **Convertir a FLAC**. Confirma con clic o **A**. Puedes convertir la pista seleccionada mientras escuchas otra. Las opciones **Lista completa** incluyen todas las pistas reproducibles de la cola. Las exportaciones se guardan en `output/` junto a la configuración. La salida es estéreo a 44,1 kHz y 16 bits antes de la codificación. FLAC conserva esa señal. Para limitar la duración desde la terminal, usa un destino que aún no exista.

```bash
./dist/wtune --info ./dist/demo/Afterglow.vgm
./dist/wtune --flac Afterglow.flac --seconds 60 ./dist/demo/Afterglow.vgm
```

## Compatibilidad de recreativas y PS2

Se combinan 34 entradas del motor habitual con 14 entradas adicionales del motor auxiliar, incluidos los ES5505 y ES5506 experimentales. La fidelidad varía según la pista. Un tema puede perder canales si combina varios chips o usa órdenes pendientes. Para comprobar un álbum y generar un informe local ejecuta

```bash
python3 tools/auditar_vgm.py "/ruta/a/arcades" --csv informe.csv
```

WTune ya reproduce algunas variantes MIB, VAG y ADX de PS2. La beta añade **PSF2 y miniPSF2** mediante emulación IOP y SPU2, audio ADS/SS2 y capturas DRO. Consulta el [inventario de formatos, chips y limitaciones](docs/FORMATOS.md).

## Pruebas

Después de compilar en modo release, ejecuta desde la raíz

```bash
cargo test --release --locked --offline --workspace
python3 -m unittest tools.tests.test_audit
python3 tools/tests/arcade.py
python3 tools/tests/extended.py
python3 tools/tests/chips.py
./tools/tests/audio.sh
./tools/tests/raton.sh
```

Las pruebas generan sus pistas. La navegación usa una SDL simulada. Las pruebas opcionales con datos externos se describen en [archivos de referencia](tools/tests/externos/README.md). El flujo de GitHub Actions ejecuta estas comprobaciones en Linux.

## Código y distribución

El motor está en [wtune-core](crates/wtune-core/src), la interfaz de SDL en [wtune-sdl3](crates/wtune-sdl3/src) y la aplicación en [wtune](crates/wtune/src).

Consulta [procedencia y licencias](NOTICE.md), [créditos de terceros](docs/THIRD-PARTY.md) y [preparación de GitHub](docs/PUBLICACION.md). La licencia global del proyecto está pendiente de revisión.
