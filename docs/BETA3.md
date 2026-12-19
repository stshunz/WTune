# WTune 0.2.0-beta.3

## Probar la versión

Conserva el AppImage anterior hasta terminar las pruebas. Pon el nuevo en una carpeta con permisos de escritura, dale permiso de ejecución y ábrelo. Arranca en ventana y en la vista del reproductor. F11 alterna la pantalla completa. Puedes arrastrar directamente las carpetas.

El nombre completo del ejecutable determina la ruta de ajustes. Si usabas WTune.AppImage, usa el mismo nombre en esa carpeta para seguir usando WTune.AppImage.home. También puedes conservar ambos ejecutables y copiar la carpeta .home con el nombre de la nueva versión. Haz una copia de seguridad antes de reemplazar nada.

## Cómo interpretar las pruebas

La biblioteca reconoce **182 extensiones**, además de M3U y M3U8. La beta 2 declaraba 76. Varias extensiones identifican variantes, datos auxiliares o contenedores. El contenido del archivo y las bibliotecas disponibles determinan la reproducción. El listado completo se obtiene con `./WTune.AppImage --formats`.

| Familia | Comprobación realizada | Qué queda por probar |
|---|---|---|
| NES | NSF sintéticos con VRC7, FDS y Namco 163 aislados | NSFe, combinaciones y temporización en álbumes |
| C64 | Un RSID con inicialización propia | RSID que requieren ROM, BASIC o periféricos |
| Atari 8 bits | SAP R con nueve registros por cuadro y RMT | Tipos D y S, estéreo y FASTPLAY |
| Atari ST | SNDH con una pieza de ejemplo de AtariAudio | Subpistas, temporización y archivos comprimidos |
| ColecoVision | SGC sintético que escribe directamente al PSG | Uso de rutinas reales de BIOS |
| Nintendo DS | SDAT con secuencia e instrumento PSG, NCSF y miniNCSF con biblioteca | Bancos de muestras, varias bibliotecas, bucles y fundidos |
| Super Nintendo | RSN con dos SPC en RAR sin compresión | Archivos sólidos, RAR5 y SP2 |
| Mega Drive | XGM y XGZ con PSG | Mezcla de cuatro voces PCM, FM, bucles y cambios de prioridad |
| PC-98 | PMD sintético con canal SSG | Bancos externos y distintas versiones de PMD |
| Sharp X68000 | MDX con voz FM sintética | PDX, títulos y nombres japoneses |
| WonderSwan y Game Boy | WSR con tabla de onda y GBR con VBlank | WSR reproduce el tema inicial. GBR ofrece 255 índices posibles, incluidos huecos silenciosos, y admite un temporizador o VBlank |
| AdLib | Ejemplos HSC, CMF, RAD, AMD y ROL con banco | Frecuencias IMF, otros controladores y variantes |
| Módulos y MSX | Integración de OpenMPT, libxmp y conversores de libkss | Verificar cada extensión con música de referencia, especialmente MSX |

Las pruebas sintéticas comprueban que se genera una señal variable. No miden por sí solas la fidelidad al equipo original. El programa de pruebas está en `tools/tests/retro.py`. No contiene música de juegos ni BIOS.

## Archivos que van junto a la música

Los recursos deben ir en la misma carpeta que la canción. WTune busca el nombre sin distinguir mayúsculas de minúsculas. Cada fichero auxiliar puede ocupar hasta 16 MiB. El envío al motor tiene un límite conjunto de 64 MiB.

| Archivo | Recurso |
|---|---|
| SGC de ColecoVision | coleco.rom de 8192 bytes aportada por el usuario |
| miniNCSF | El nombre indicado por la etiqueta _lib, habitualmente un .ncsflib |
| ROL | standard.bnk |
| MDX | Banco .pdx indicado por la pista, si lo utiliza |
| PMD | Hasta 64 bancos PPC, P86, PPS, PZI o PVI |
| MGS, BGM y OPX | mgsdrv.com, kinrou5.bin y opx4kss.bin, respectivamente |
| MPK | mpk103.bin para versiones hasta 103, mpk.bin para las posteriores |
| MBM | mbr143.bin. Los bancos externos MBK siguen pendientes |

Los controladores de MSX se aportan por separado. El DMF de OpenMPT corresponde a X-Tracker. PSM reconoce también la cabecera de Epic. SDAT permite elegir secuencias con bancos incluidos. Un SSEQ suelto carece de esos recursos.

## Pendientes antes de la 1.0

- SC68, SNSF y miniSNSF, XGM2, XGM multipista, ZSM y SSEQ con bancos independientes.
- PC-98 FMP y MUB, Furnace, DefleMask, FamiTracker y formatos adicionales de Amiga y Spectrum.
- MIDI con banco de sonido, Hoot, M1, QuattroPlay y secuencias PSX con VAB.
- Completar NSF2, S98 comprimido y más variantes de chips arcade, PS2 y controladores externos.
- Comparar álbumes reales, comprobar consumo y sonido en Steam Deck y CachyOS y revisar los permisos de distribución antes de publicar.

## Resultado de la compilación x86-64

Se comprobó el arranque en ventana de 1100 × 660 con SDL3 y controladores de prueba en Linux. Las 16 pistas sintéticas generaron audio desde el AppImage. La batería Rust pasó 310 pruebas con 9 omitidas. También pasaron los grupos de pruebas de chips, recreativas, formatos extendidos, conversión, ratón y auditoría VGM. Una pista RMT se exportó a MP3, Vorbis y FLAC y se decodificó de nuevo a 44,1 kHz. Las tres salidas devolvieron 88 200 cuadros estéreo para dos segundos. Se comprobó además la apertura de AIFF, WAV y Opus.

Para repetir la prueba sintética desde el directorio de fuentes se puede ejecutar una de estas órdenes.

```bash
python3 tools/tests/retro.py dist/wtune
python3 tools/tests/retro.py ./WTune.AppImage --appimage-extract-and-run
```
