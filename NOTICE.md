# WTune · Avisos de autoría y distribución

Las aportaciones originales de WTune a esta edición de código fuente se ofrecen bajo [GPL-3.0-only](LICENSE), sin garantía. Las licencias y derechos de terceros se mantienen. La licencia de los manifiestos Cargo describe la obra conjunta y no sustituye los términos de cada componente.

| Archivos | Procedencia y condiciones |
|---|---|
| vendor/jpeg-decoder | jpeg-decoder 0.3.2, manifiesto reducido para uso sin red. Se conservan [MIT](vendor/jpeg-decoder/LICENSE-MIT) y [Apache-2.0](vendor/jpeg-decoder/LICENSE-APACHE). |
| classic.bin, letras.bin, letras_hd.bin | Atlas generados de DejaVu Sans y DejaVu Sans Condensed. [Avisos de Bitstream Vera y DejaVu](DejaVu.txt). Se pueden regenerar con Pillow y las fuentes instaladas mediante tools/letras.py y tools/classic-font.py. |
| n64.rs y vr4300.rs | Implementaciones Rust para WTune basadas en el comportamiento de [lazyusf2](https://gitlab.com/kode54/lazyusf2) de Christopher Snowhill y mupen64plus. El inventario original identifica [GPL-2.0-or-later](LICENSES/GPL-2). Se usa la opción GPLv3 para la combinación. |
| rsp.rs | Aritmética de vectores según el intérprete de Iconoclast (cxd4), [CC0](LICENSES/CC0-1.0). Accesos y recíprocos según [ares](https://github.com/ares-emulator/ares), [ISC](LICENSES/ares-ISC.txt). |
| adx.rs, nintendo.rs y mib.rs | Lectura de formatos y decodificación en Rust con [vgmstream](https://github.com/vgmstream/vgmstream) como referencia para ADX, DVI, Nintendo y VAG. [Aviso ISC](LICENSES/vgmstream-ISC.txt). |

El repositorio no incluye las bibliotecas dinámicas de la distribución Linux. La versión y las opciones de compilación de cada biblioteca importan si se prepara un binario. Antes de distribuirlo hay que revisar lo que realmente contiene, las fuentes correspondientes, las condiciones de enlace, las licencias y los avisos. El archivo para GitHub se limita a fuentes y documentación.

La compatibilidad con skins usa archivos que aporta cada usuario. Las marcas pertenecen a sus titulares. No se incluyen skins oficiales de Winamp, catálogos de terceros, música comercial, BIOS, juegos ni ROM.

## Chips de sonido
QSound HLE deriva de qsoundhle.cpp y qsoundhle.h de MAME, de superctr y Valley Bell (BSD-3-Clause). El OPL4 usa ymfm de Aaron Giles (BSD-3-Clause). Véanse LICENSES/CHIPS-BSD.txt y LICENSES/ymfm-opl4.txt. El banco sintético del YM2608 y los ejemplos musicales son propios. No se incluyen volcados de los chips.

Consulta el [inventario de adaptaciones de chips](docs/CHIPS.md) y los avisos de LICENSES. La compilación normal incluye una selección de núcleos con avisos individuales. El código de libvgm completo y su binario opcional quedan fuera.

## Exclusiones de la edición pública

Esta compilación de pruebas selecciona componentes de native y reconstruye los auxiliares. Véase [la revisión pendiente](docs/TERCEROS.md). En particular se excluyen la versión integrada de [libvgm](https://github.com/ValleyBell/libvgm/issues/129), Audio Overload con el MAME antiguo, el motor SNSF con [Snes9x](https://github.com/snes9xgit/snes9x/blob/master/LICENSE), las rutinas binarias de SC68 y los datos de placas y perfiles arcade. Una interfaz de procesos no concede permisos para redistribuir un motor ni resuelve por sí sola la compatibilidad de las licencias.

## Extensiones de WTune 202

El [inventario de componentes](docs/TERCEROS.md) y el [registro de descargas](engines/sources.lock) forman parte de esta entrega. Las aportaciones propias de WTune mantienen GPL-3.0-only. El ejecutable independiente de QuattroPlay se construye bajo GPL-2.0-only y el de PMD conserva AGPL-3.0-only. Los avisos de LakeSnes, Play!, Furnace y sus dependencias se conservan en LICENSES/engines y en sus fuentes originales. La AppImage de ensayo debe revisarse por separado antes de redistribuirla.

## WTune 1.0.2 · wt-media

El programa auxiliar usa bibliotecas de [FFmpeg 7.1.3](https://ffmpeg.org/releases/ffmpeg-7.1.3.tar.xz), copyright FFmpeg developers. Véanse [avisos de FFmpeg](LICENSES/engines/FFmpeg.md), [LGPL 2.1](LICENSES/LGPL-2.1) y [configuración](engines/media/configure.sh). Se compila el código original sin modificar y se enlaza estáticamente con el adaptador de WTune. La revisión de la AppImage de la versión 1.0.0 no incluye este componente. Para distribuir binarios se deben revisar también los avisos y fuentes correspondientes a esta compilación.
