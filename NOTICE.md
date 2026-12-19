# Procedencia y distribución

Esta copia de trabajo no establece una licencia global nueva para WTune. Los textos de LICENSES corresponden a componentes. La relación de procedencias y avisos originales está en [THIRD-PARTY](docs/THIRD-PARTY.md).

Antes de abrir el repositorio o distribuir una compilación, confirmar la versión y los avisos de cada componente portado, especialmente qsound_ctr.c y ws_audio.c, y revisar la combinación de componentes GPL, MPL y otras licencias. Identificar los permisos del código y las ilustraciones propias. Completar las atribuciones, incluir las fuentes correspondientes y elegir la licencia del conjunto una vez verificada la compatibilidad.

- Los atlas de DejaVu se acompañan de [DejaVu.txt](DejaVu.txt).
- jpeg-decoder 0.3.2 conserva las licencias [MIT](vendor/jpeg-decoder/LICENSE-MIT) y [Apache 2.0](vendor/jpeg-decoder/LICENSE-APACHE). La copia local usa un manifiesto reducido para compilar sin dependencias opcionales.
- SDL3, libsndfile, libsamplerate y los códecs dinámicos se proporcionan aparte. Al preparar binarios, incluir los avisos y fuentes que correspondan a las versiones empaquetadas.
- Cada usuario aporta sus skins de Winamp y su música. Los ejemplos se generan localmente con tools/demo.py.

## Motores de la beta 0.2.0-beta.2

Los binarios auxiliares se compilan a partir del código incluido en native. Sus atribuciones figuran en las cabeceras originales. Antes de publicar, extender la revisión de permisos a estos componentes y sus núcleos individuales.

- [libvgm de Valley Bell](https://github.com/ValleyBell/libvgm), copia del árbol master de player, emu y utilidades. Se omiten bibliotecas precompiladas. Cambios locales en vgmplayer.hpp, vgmplayer.cpp y vgmplayer_cmdhandler.cpp para la espera 0x64. El auxiliar wt-arcade usa MemoryLoader y PlayerA.
- [Audio Overload SDK de DeaDBeeF](https://github.com/DeaDBeeF-Player/deadbeef/tree/master/plugins/psf), de R. Belmont, Richard Bannister y colaboradores. Se incluye el subconjunto PSF de la adaptación del complemento de DeaDBeeF, con los avisos en native/ao, COPYING y las licencias P.E.Op.S. WTune suministra sistemas de archivos en memoria y modifica las comprobaciones del cargador en eng_psf2.c. El ejecutable wt-ps2 utiliza emulación de alto nivel. No se distribuye una BIOS de Sony.

La segunda beta sustituye la declaración vacía de es5506.c por una implementación PCM experimental propia y conserva el bit de variante en vgmplayer.cpp. Referencias técnicas de [VGM 1.71](https://github.com/vgmrips/vgmplay-legacy/blob/master/VGMPlay/vgmspec171.txt) y [ES550x de MAME, Aaron Giles, BSD-3-Clause](https://github.com/mamedev/mame/blob/master/src/devices/sound/es5506.cpp).

## Motores de la beta 3

El directorio native/retro conserva los textos de procedencia y licencia de cada componente. Las bibliotecas compartidas de la compilación Debian incluyen avisos adicionales en LICENSES/retro. Las versiones de SDK distintas requieren comprobar esos avisos.

- wt-retro integra Game Music Emu, ASAP, AtariAudio, in_wsr de Kodi, mdxmini, los conversores de libkss y el reproductor SSEQ de ZXTune. Usa también libsidplayfp, AdPlug, libbinio, libarchive, OpenMPT y libxmp. Las adaptaciones incluyen entrada en memoria, compilación con C++17 y límites de copia en los conversores MSX. Los controladores externos de kss-drivers se excluyen de la compilación.
- wt-pmd es un ejecutable separado bajo AGPL-3.0-only. El código de pmdmini-rs, sus avisos y el adaptador están en native/retro/pmd. Su Cargo.toml usa rutas locales para compilar sin conexión.
- Las pruebas sintéticas del repositorio se generan con Python. Las muestras musicales externas usadas en comprobaciones manuales quedan fuera de los paquetes.

## Motores de la beta 5

- wt-midi usa TinySoundFont y TinyMidiLoader de Bernhard Schelling, bajo la licencia MIT incluida en native/midi/LICENSE. El generador bank.py crea las ondas del banco integrado.
- wt-snsf es un proceso independiente. Incorpora partes de snsfopt y su núcleo Snes9x. Se incluyen las fuentes adaptadas, la licencia de snsfopt y los avisos originales en native/snsf. En el AppImage están en usr/share/wtune/LICENSES/snsf. Snes9x incluye condiciones específicas de uso personal no comercial en snsf9x/snes9x/snes9x.h. Se requiere permiso previo para uso comercial. Revisar la compatibilidad de las licencias y las condiciones de distribución antes de publicar este motor.

## Beta 6

El proceso independiente wt-sc68 incluye libsc68, file68 y unice68 del proyecto sc68. Fuentes, créditos y licencias en native/sc68, también incluidos en LICENSES/sc68 dentro de la distribución. Se adaptó la configuración para Linux sin diálogos ni acceso a archivos del usuario. La implementación de VERA usa como referencia el emulador de Commander X16. Véase LICENSES/X16-BSD.txt.
