# Componentes de WTune · 21 de diciembre de 2026

WTune 1.0.0 se entrega en código fuente. Esta relación amplía NOTICE.md y conserva las licencias individuales. Las adaptaciones a WTune, los cambios de integración y el empaquetado corresponden a esta revisión.

## Adaptaciones Rust

- DS, ARM y 2SF se basan en vio2sf y DeSmuME (yopyop, Theo Berkau y equipo DeSmuME, GPL-2.0-or-later).
- GBA toma como referencia mGBA de Jeffrey Pfau, MPL-2.0. El archivo gba.rs se conserva en las fuentes.
- AICA, Dreamcast y Saturn se basan en Highly Theoretical. Las tablas de interpolación de PlayStation proceden de Highly Experimental. Ambos son de Neill Corlett, según las versiones GPLv3 de ZXTune. No se incorpora su firmware.
- ATRAC3plus adapta código y tablas de FFmpeg, copyright 2010–2013 Maxim Poliakovski, LGPL-2.1-or-later.
- AHX, THX y HVL derivan del reproductor de HivelyTracker, Pete Gordon, BSD-3-Clause. Los módulos AY y AYC adaptan ZXTune (Vitamin/CAIG, GPLv3) y toman como referencia Ay_Emul de Sergey Bulba.
- QSF usa el mapa de audio y los bloques descritos en el SDK de Audio Overload de R. Belmont y Richard Bannister. Véanse AO-BSD.txt y los avisos QSound de NOTICE.md. S98 sigue la organización descrita en s98player de libvgm (GPL-2.0-or-later). VERA conserva X16-BSD.txt.

## Auxiliares

Los archivos de engines conservan sus propios avisos. wt-midi usa TinySoundFont y un banco generado. wt-sc68 usa sc68 sin la colección de reproductores binarios. wt-pmd utiliza pmdmini-rs bajo AGPL-3.0-only con las excepciones de su NOTICE. wt-retro reúne GME, ASAP, Nitro, MDX, WSR, reproducción Atari ST y conversión MSX sin kss-drivers. Enlaza también con bibliotecas de la distribución. Consultar LICENSES/engines, las cabeceras originales y los avisos de cada dependencia.

## Cambios para las 202 extensiones

| Componente | Base y cambios del 21 de diciembre de 2026 |
|---|---|
| SNSF | [LakeSnes](https://github.com/angelo-wf/LakeSnes/tree/9db90b86e46a377609305e298dd92d71cd1d4c8a), angelo_wf y colaboradores, MIT. Se conserva el núcleo en engines/snsf/snes. Se sustituye el IPL por una transferencia de datos por puertos, se acotan los tamaños declarados y se añade salida estéreo. Sin Snes9x. |
| PSF2 | [Play!](https://github.com/jpd002/Play-), Framework y CodeGen de Jean-Philip Desjardins, BSD de dos cláusulas. El auxiliar usa IOP y SPU2, un disco de solo lectura en memoria y soporte para módulos sencillos sin descriptor de programa. Se evita acceder a un descriptor IOP ausente. Se desactiva RAR y no se incluye BIOS de Sony ni el antiguo Audio Overload. Se mantienen los avisos de libchdr, bzip2, xxHash y zstd. |
| Furnace | [Furnace](https://github.com/tildearrow/furnace), tildearrow y colaboradores. Proyecto mayoritariamente GPL-2.0-or-later con excepciones por archivo. portable.patch adapta CMake, el manejo de audio y la configuración. Se compila sin interfaz gráfica, ASIO ni Opus. Las licencias de sus núcleos no se sustituyen por la del reproductor. |
| Perfiles de recreativas | [QuattroPlay](https://github.com/superctr/QuattroPlay), Ian Karlsson, GPL-2.0-only. Se compila un programa separado con su propia interfaz de consola, sin enlazarlo con WTune ni compartir su cabecera worker.h. Se sustituye la estructura SDL de audio por el campo utilizado por el renderizador. No se distribuye el catálogo de perfiles. |
| Otros componentes | ASAP 5.3.0 con sus fuentes de generación, WSR de Kodi, mdxmini y pmdmini-rs se obtienen directamente de sus proyectos. La integración usa la API pública WSR. El manifiesto de pmd-core se adapta para usar dependencias locales. Los originales permanecen en target/retro-src. |

Los 16 paquetes externos se identifican en [sources.lock](../engines/sources.lock) mediante URL y SHA-256. Los árboles de compilación quedan en target, fuera del repositorio. La coincidencia del resumen verifica los bytes, no los permisos de redistribución.

## Alcance de la entrega

Consulta [la auditoría](AUDITORIA.md) y el [inventario de bibliotecas de la AppImage de pruebas](debian-sources.json). Los avisos históricos de XBMC y los actuales de Kodi se conservan por separado. Los enlaces a componentes externos no implican que estén incluidos en el repositorio.
