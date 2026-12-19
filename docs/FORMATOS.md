# Compatibilidad de WTune

[Inicio](../README.md) · [Prioridades](ROADMAP.md) · [Escáner](../tools/auditar_vgm.py)

## Qué significa «compatible»

El catálogo de [wtune-core](../crates/wtune-core/src/lib.rs) declara 193 extensiones. Incluye variantes, formatos comprimidos y bibliotecas compartidas. Las listas M3U y M3U8 van aparte. La extensión sirve para descubrir pistas. El resultado depende del contenido y de los recursos asociados.

Consulta la [beta 5](BETA5.md) y la [guía de la beta 3](BETA3.md) para consultar los requisitos y el alcance de las pruebas. Esta tabla agrupa las familias principales. La lista completa se obtiene con `--formats`.

| Familia | Extensiones declaradas |
|---|---|
| Nuevas en Beta 6 | sc68, zsm |
| Nuevas en Beta 5 | snsf, minisnsf, sseq, xgm2, xgz2, mid, midi, kar, rmi |
| Registros y volcados | vgm, vgz, dro, s98, gym, psg, ym, fym, ayc, vtx |
| Consolas y ordenadores | nsf, nsfe, gbs, spc, hes, kss, sgc, ay, sid, sap |
| PlayStation, Capcom, Nintendo y Sega | psf, minipsf, psf2, minipsf2, qsf, miniqsf, qsflib, usf, miniusf, dsf, minidsf, ssf, minissf, gsf, minigsf, 2sf, mini2sf |
| Audio de juegos | xa, mib, ads, ss2, at3, adx, dvi, vag, dsp, adp, dtk, brstm, bcwav, bfwav |
| Módulos | mod, s3m, xm, it, ahx, thx, hvl |
| Trackers de ZX Spectrum y afines | pt1, pt2, pt3, stc, ts, sqt, psc, psm, gtr, ftc, stp, st3, st1, asc, as0 |
| Música | mp3, ogg, flac, opus, wav, aif, aiff |

Conserva las bibliotecas de los miniarchivos en sus rutas relativas. El motor puede cargar una dependencia aunque su extensión no se muestre como pista. WAV es una opción de exportación. AHX identifica módulos de Amiga en este catálogo.

## Recreativas en VGM y VGZ

VGZ contiene un VGM comprimido con gzip. Algunos ficheros .vgm también llegan comprimidos. Ambos pasan por [el selector de motor](../crates/wtune-core/src/ext.rs). Se compararon los campos de reloj y el manejo de escrituras de WTune con las 48 entradas de las tablas `_DEV_LIST` y `_CHIPCLK_OFS` de [libvgm](https://github.com/ValleyBell/libvgm/blob/master/player/vgmplayer.cpp). El motor habitual cubre 34 entradas. El auxiliar cubre las otras 14 de forma experimental. ES5505 y ES5506 comparten una entrada. RF5C68 y RF5C164 cuentan por separado. Estas cifras miden rutas de código y no permiten estimar el porcentaje de canciones que suenan bien.

| Grupo | Motor Rust, al menos parcial | Motor auxiliar experimental |
|---|---|---|
| Yamaha FM y PCM | YM2413, YM2612, YM2151, YM2203, YM2608, YM2610, YM3812, YM3526, Y8950, YMF262, YMZ280B | YMF278B (OPL4), YMF271 (OPX) |
| Sega y Ricoh | SegaPCM, RF5C68, RF5C164, PWM, MultiPCM | SCSP |
| Konami | K051649, K054539, K053260 | K007232, K005289 |
| OKI y NEC | MSM6258, MSM6295, µPD7759 | MSM5205, MSM5232 |
| Otras placas y sintetizadores | C140, QSound, X1-010, C352, GA20 | ES5503, ES5505/5506, BSMT2000, ICS2115 |
| PSG, consolas y micros | SN76489, AY-3-8910, Game Boy, NES, HuC6280, POKEY, WonderSwan | VSU, SAA1099, Mikey |

Las últimas siete posiciones de la referencia (0xE4 a 0xFC) corresponden a Mikey, K007232, K005289, MSM5205, MSM5232, BSMT2000 e ICS2115. WTune aplica un umbral conservador de versión 1.72 y comprueba la longitud de cabecera para seleccionarlas. Los volcados experimentales o con versiones antiguas pueden escapar a la detección. La presencia en una tabla tampoco acredita emulación completa en el reproductor de referencia.

### Selección del motor

El lector de Rust sigue atendiendo las pistas ordinarias. Las entradas adicionales, parejas de chips distintas del SN76489, C219, órdenes DAC 0x90–0x95, copia PCM 0x68, esperas 0x64 y bloques comprimidos se derivan a wt-arcade. Las muestras comprimidas dentro de un bloque son independientes de la compresión gzip del fichero. El bit 31 del reloj 0xD0 permite distinguir ES5505 de ES5506. Véanse las limitaciones en BETA.md.

La tabla refleja rutas disponibles. Comprueba [las pruebas y limitaciones](BETA.md) antes de dar por compatible un juego.

Consulta la [especificación de VGM](https://vgmrips.net/wiki/VGM_Specification), las [órdenes de libvgm](https://github.com/ValleyBell/libvgm/blob/master/player/vgmplayer_cmdhandler.cpp) y [vgm_cnt](https://github.com/vgmrips/vgmtools/blob/master/vgm_cnt.c).

### Cómo probar un álbum

Desde la raíz del proyecto, con Python 3 y sin instalar módulos adicionales, ejecuta

```bash
python3 tools/auditar_vgm.py "/ruta/a/mis arcades" --csv informe.csv
```

El análisis recorre subcarpetas, detecta gzip por firma y cuenta los archivos que declaran cada chip pendiente. Omite las muestras al recorrer las órdenes. El CSV usa rutas relativas y se crea solo si el destino está libre. Revisa los nombres antes de compartirlo. El programa devuelve 1 si hay errores de lectura o estructura y limita cada fichero a 64 MiB descomprimido. «Sin alertas» significa que no encontró los problemas que comprueba. No mide la calidad del sonido ni valida todas las órdenes.

La prueba `python3 tools/tests/arcade.py` compara el PCM generado en VGM y VGZ para C140, GA20, K053260, K054539, MultiPCM, µPD7759 y X1-010. Comprueba señal no nula e igualdad de muestras durante el primer segundo. La fidelidad a la placa original requiere comparar con grabaciones o un emulador de referencia.

## PlayStation 2

| Entrada | Estado | Siguiente comprobación |
|---|---|---|
| MIB, VAG, ADX | Hay decodificadores para ciertas variantes de audio grabado | Probar frecuencia, intercalado de canales, bucles y variantes por juego |
| PSF2 y miniPSF2 | Experimental, con bibliotecas locales .psf2lib y ejecución de psf2.irx | Validar controladores IOP, efectos SPU2 y juegos reales |
| ADS y SS2 | SShd/SSbd mono y estéreo, PCM16LE y ADPCM | Revisar alineación, bloques parciales y bucles |

PSF y miniPSF corresponden aquí a PlayStation 1. El formato 2SF es de Nintendo DS. Cambiar la extensión no convierte entre ellos. Para PSF2, probar una pista independiente, otra con biblioteca compartida y otra con una dependencia ausente. Verificar límites de duración, fundido, reinicio y exportación.

Referencias de [PSF2](https://www.vgmpf.com/Wiki/index.php?title=PSF2), [estructura PSF](https://gist.github.com/SaxxonPike/11618bd321a45a70c01febae43ff564e) y [formatos de audio de vgmstream](https://github.com/vgmstream/vgmstream/tree/master/src/meta).

## Otras familias que conviene investigar

La lista siguiente compara extensiones con el catálogo actual. Son candidatas para ampliar cobertura y cada una necesita ejemplos de prueba.

| Interés | Candidatos |
|---|---|
| Nintendo | GBS de variantes no cubiertas |
| Producción de chiptunes | Furnace (.fur), DefleMask (.dmf), FamiTracker (.ftm) |
| Otros ordenadores | Hoot y conjuntos de pistas y controladores por juego |
| PlayStation | SEQ con VAB |

Para ampliar la comparación se pueden consultar [Game Music Emu](https://github.com/libgme/game-music-emu), [VGMPlay](https://github.com/ValleyBell/vgmplay-libvgm/blob/master/VGMPlay.txt) y [PRONOM para SNSF](https://pronom.nationalarchives.gov.uk/fmt/959). El orden de implementación debería seguir los informes de los álbumes de prueba.
