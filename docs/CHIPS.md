# WTune Arcade en pruebas · 21 de diciembre de 2026

El lector VGM programa los registros y las esperas, descomprime VGZ y mezcla los canales Rust con el audio del auxiliar local wt-chips. Mantén juntos los ejecutables que genera compilar.sh. La AppImage de pruebas los incluye y arranca en ventana. Usa su propia carpeta .home.

## Alcance

Con bash compilar.sh test se ensayan 49 señales sintéticas para 48 campos de reloj (ES5505 y ES5506 comparten uno). Cada par VGM y VGZ debe producir el mismo PCM con señal. También se ensayan los divisores del YM2203 y la suma de SAA1099 con SN76489. Para repetir solo las señales usa python3 tools/tests/beta10.py dist/wtune desde la raíz. Haz la prueba en una compilación limpia sin wt-arcade ni WTUNE_DECODER.

[Comparación con el reproductor privado](comparacion.csv) para un segundo por señal, 44100 Hz estéreo. De 49 señales, 31 coinciden muestra a muestra y 18 difieren. Pico a pico, cruces ascendentes por cero en el canal izquierdo, nivel RMS y muestras cercanas al límite describen la señal. Estos datos no certifican la fidelidad de una banda sonora.

## Arcade 3

Donkey Kong 3 usa dos APU de NES en diez pistas. WTune conserva el estado de cada una, separa sus bancos de DPCM y mezcla ambas a la mitad de nivel. La variante FDS sigue requiriendo el motor adicional.

QSound interpola las muestras a partir del reloj sin redondear. El panorama y los filtros del modo principal se han ajustado con impulsos sintéticos medidos en la versión anterior de WTune. La salida sigue siendo aproximada sin DSP externo. Las pruebas incluyen ambos extremos de la mezcla de APU y el panorama lateral de QSound.

## Pistas de prueba

La AppImage genera cuatro pistas VGZ de 16 segundos en su carpeta .home/Pruebas-Arcade. Puedes arrastrar la carpeta a WTune o usar la opción `--arcade`.

1. **Panorama** mueve la línea de bajo de QSound entre los altavoces y añade golpes ADPCM con eco.
2. **Cristal** toca una melodía con una onda PCM de 16 bits en el YMF278B.
3. **Seis golpes** presenta bombo, caja, plato, charles, tom y golpe de aro del YM2608. A los tres segundos comienza un ritmo.
4. **Recreativa** mezcla los tres chips. Las pistas se pueden convertir desde el menú de cada canción.

QSound usa 16 canales PCM, tres ADPCM, eco, retardos y filtros. Se admiten volcados antiguos a 4 MHz. Por defecto el panorama y los filtros se aproximan con coeficientes propios. El YM2608 usa seis muestras sintetizadas por WTune y codificadas en ADPCM-A. Su timbre difiere del original. El YMF278B usa ymfm para mezclar FM y 24 voces de tabla de ondas, con bloques de ROM 0x84 y RAM 0x87 aportados por el VGM. Si el tema omite las muestras necesarias, no se pueden reconstruir a partir de las notas.

Opcionalmente, si tienes tus propios volcados, colócalos dentro de la carpeta `.home/roms/` de la AppImage, o en `dist/roms/` para el ejecutable suelto. El DSP de QSound se llama `dl-1425.bin` (8192 bytes, CRC32 d6cf5ef5). El banco ADPCM-A del YM2608 se llama `ym2608_adpcm_rom.bin` (8192 bytes). Se leen al abrir la canción. No se requieren para los ejemplos. No se ha comprobado el resultado con volcados físicos originales.

## Cobertura pendiente

Quedan por validar álbumes completos, bucles, búsqueda, reinicio y exportación en hardware real. ES550x sigue siendo experimental. Algunas variantes de doble chip, los flujos DAC y las órdenes especiales pueden necesitar un motor adicional. La cobertura de M1, Hoot y PSF2 sigue dependiendo de un motor externo.

QSound HLE se adaptó de [MAME](https://github.com/mamedev/mame/blob/master/src/devices/sound/qsoundhle.cpp) y su cabecera con una interfaz de registros propia. [ymfm](https://github.com/aaronsgiles/ymfm/tree/7c14828549bcfc0fde5347aa32518eb25386d68b) se incluye en chips/ymfm. Las pruebas nuevas están en tools/tests/arcade3.py.

Para una prueba local opcional, bash motor-arcade.sh descarga y verifica una revisión concreta de libvgm y genera dist/wt-arcade. También acepta la ruta del árbol original. Este paso es independiente de la compilación normal. No distribuyas ese auxiliar como parte del paquete público sin resolver sus licencias. Para volver a probar únicamente el motor incluido mueve wt-arcade fuera de dist.

## Créditos y modificaciones

Adaptaciones del 21 de diciembre de 2026 en chips/src (interfaz local, mezcla y sincronización) y crates/wtune-core/src (implementaciones Rust y ajustes de audio). Referencia de [libvgm](https://github.com/ValleyBell/libvgm/tree/d21ebe41f7ee5f085b312d036556ff0b735ac9f1/emu/cores) y hashes por archivo en tools/arcade/libvgm.sha256. Se mantienen los términos de cada componente. Véanse LICENSES/CHIPS-BSD.txt, LICENSES/CHIPS-MIT.txt y LICENSES/GPL-2. GPL-2.0+ permite elegir una versión posterior.

ADPCM-B de opn.rs se basa en ymfm_adpcm.cpp de Aaron Giles (2021, BSD-3-Clause, LICENSES/ymfm.txt). ws.rs usa como referencia WSR (Team XBMC, LICENSES/WSR.txt). El diseño de registros de es5506.c se contrastó con ES550x de Aaron Giles en MAME. Valley Bell realizó la adaptación a C de Mikey.

| Archivo | Referencia | Titulares y créditos | Licencia de origen |
|---|---|---|---|
| bsmt2000.c | bsmt2000.c | Aaron Giles, Paul Leaman, Miguel Angel Horna, Mao, cam900 | BSD-3-Clause |
| c219.c | c219.c | R. Belmont, superctr, Valley Bell | BSD-3-Clause |
| es5503.c | es5503.c | R. Belmont | BSD-3-Clause |
| ics2115.c | ics2115.c | Alex Marshall, nimitz, austere | BSD-3-Clause |
| k005289.c | k005289.c | Bryan McPhail | BSD-3-Clause |
| k007232.c | k007232.c | Nicola Salmoria,Hiromitsu Shioya, Mao, cam900 | BSD-3-Clause |
| mikey.c | mikey.c | laoo | MIT |
| msm5205.c | msm5205.c | Aaron Giles | BSD-3-Clause |
| msm5232.c | msm5232.c | Jarek Burczynski, Hiromitsu Shioya, Angelo Salese | GPL-2.0+ |
| qsound_mame.c | qsound_mame.c | Paul Leaman, Miguel Angel Horna | BSD-3-Clause |
| saa1099_mame.c | saa1099_mame.c | Juergen Buchmueller, Manuel Abadia | BSD-3-Clause |
| scsp.c | scsp.c | ElSemi, R. Belmont | BSD-3-Clause |
| scspdsp.c | scspdsp.c | ElSemi, R. Belmont | BSD-3-Clause |
| scsplfo.c | scsplfo.c | ElSemi, R. Belmont | BSD-3-Clause |
| vsu.c | vsu.c | Mednafen | GPL-2.0+ |
| ymf271.c | ymf271.c | superctr | BSD-3-Clause |
| c140.rs | c140.c | R. Belmont | BSD-3-Clause |
| ga20.rs | iremga20.c | Acho A. Tang,R. Belmont, Valley Bell | BSD-3-Clause |
| k053260.rs | k053260.c | Ernesto Corvi, Alex W. Jackson | BSD-3-Clause |
| k054539.rs | k054539.c | Olivier Galibert | BSD-3-Clause |
| multipcm.rs | multipcm.c | Miguel Angel Horna | BSD-3-Clause |
| upd7759.rs | upd7759.c | Juergen Buchmueller, Mike Balfour, Howie Cohen, Olivier Galibert, Aaron Giles | BSD-3-Clause |
| x1_010.rs | x1_010.c | Luca Elia | BSD-3-Clause |
| psg6280.rs | c6280_mame.c | Charles MacDonald | BSD-3-Clause |
| rf5c68.rs | rf5c68.c | Olivier Galibert,Aaron Giles | BSD-3-Clause |
| scc.rs | k051649.c | Bryan McPhail | BSD-3-Clause |
| opl.rs | fmopl.c | Jarek Burczynski,Tatsuyuki Satoh | GPL-2.0+ |
| opl.rs | ymf262.c | Jarek Burczynski | GPL-2.0+ |
| opn.rs | fmopn.c | Jarek Burczynski,Tatsuyuki Satoh | GPL-2.0+ |
| segapcm.rs | segapcm.c | Hiromitsu Shioya, Olivier Galibert | BSD-3-Clause |
| ym2151.rs | ym2151.c | Jarek Burczynski,Ernesto Corvi | GPL-2.0+ |
| c352.rs | c352.c | R. Belmont, superctr | BSD-3-Clause |
| ymz280b.rs | ymz280b.c | Aaron Giles | BSD-3-Clause |
| okim6258.rs | okim6258.c | Barry Rodewald | BSD-3-Clause |
| okim6295.rs | okim6295.c | Mirko Buffoni,Aaron Giles | BSD-3-Clause |
| okim6295.rs | okiadpcm.c | Andrew Gardner,Aaron Giles | BSD-3-Clause |
| ym2413.rs | emu2413.c | Mitsutaka Okazaki | MIT |


## Pruebas adicionales de WTune 202

El lector interpreta el segundo YM2151 con la orden 0xA4. Para YM2612 admite una secuencia DAC lineal de un solo flujo, banco 0 y hasta 44100 Hz. Las pruebas comparan 0x93 y 0x95 y ambos YM2151. Las combinaciones de varios flujos y los bloques comprimidos siguen fuera de esta ampliación. El motor local de libvgm es opcional, no se usa en estas pruebas.
