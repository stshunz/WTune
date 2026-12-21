# Extensiones de audio

La lista distingue extensiones de sistemas y chips. Un formato puede tener variantes incompatibles. La biblioteca reconoce nombres adicionales para que se puedan usar con otros motores.

Hay 204 extensiones de audio registradas, las 202 anteriores y dos incorporaciones. Cada entrada indica que existe una vía de apertura. Las pruebas de sonido cubren una selección de variantes.

## WTune 1.0.2 · 2

- .m4a con audio AAC o ALAC sin cifrar.
- .aac con tramas ADTS. La duración indicada puede ser aproximada.

## Incorporadas en Multisistema · 107

.2sf .a2m .ahx .amd .as0 .asc .at3 .ayc .bgm .cm3 .cmc .cmf .cmr .cms .d00 .dlt .dmc .dmf .dro .dsf .fc .ftc .fym .gbr .gsf .gtr .hsc .hsp .hvl .imf .kar .laa .liq .m .m2 .m26 .m86 .mad .mbm .mdx .mgs .mid .midi .mini2sf .minidsf .minigsf .minincsf .minipsf .miniqsf .minissf .mkj .mpd .mpk .mpt .mz .ncsf .opx .psc .psf .psm .pt1 .pt2 .pt3 .qsf .qsflib .rad .raw .rmi .rmt .rol .rsn .s98 .sa2 .sat .sc68 .sdat .seq .sgc .snd .sndh .sng .sp2 .sqt .ss2 .sseq .ssf .st1 .st3 .stc .stp .thx .tm2 .tm8 .tmc .ts .vtx .wlf .wsr .xa .xad .xgm .xgm2 .xgz .xgz2 .xsm .ym .zsm

## Incorporadas en WTune 202 · 12

.dnm .eft .ftm .fur .ini .lst .minipsf2 .minisnsf .psf2 .qpi .snsf .xml

| Familia | Comportamiento |
|---|---|
| PSF2, miniPSF2 | Play! con IOP y SPU2. Conserva las bibliotecas .psf2lib junto a las pistas. Algunos módulos requieren servicios de sistema específicos. |
| SNSF, miniSNSF | LakeSnes con transferencia por puertos, SRAM y bibliotecas .snsflib. Hay límites de temporización y de chips de expansión. |
| FUR, FTM, DNM, EFT | Importación mediante Furnace. Se ha probado música NES sintética y un módulo EFT 0.460 con PARAMS 7. Los efectos y expansiones exclusivos requieren más muestras. |
| INI, QPI, LST, XML | Perfiles Namco de QuattroPlay. Una lista BridgeM1 o una entrada individual de Hoot necesitan el perfil .ini o .qpi con el nombre de la placa y las ROM correspondientes en su carpeta. No se admiten todos los juegos, catálogos ni archivos XML genéricos. |

Las pruebas generan un WAV estéreo por extensión, comprueban que contiene señal y comparan los miniformatos y perfiles equivalentes. Que haya señal no demuestra fidelidad al juego original.

## Límites conocidos

- QSF, miniQSF y QSFLIB admiten programas sin cifrar. Para SC68 se necesitan archivos con reproductor propio.
- DMF usa OpenMPT para DDMF y Furnace para DefleMask.
- En la carpeta de la canción, MGS necesita mgsdrv.com, OPX usa opx4kss.bin, BGM usa kinrou5.bin, MBM usa mbr143.bin, MPK usa mpk103.bin o mpk.bin y ROL necesita standard.bnk.
- Conserva las bibliotecas de los miniformatos y los bancos de SEQ y SSEQ junto a las pistas.

## Ya disponibles en Arcade 3 · 83

.667 .669 .adp .ads .adx .aif .aiff .amf .ams .ay .bcwav .bfwav .brstm .c67 .dbm .digi .dsm .dsp .dsym .dtk .dtm .dvi .far .flac .fmt .fst .gbs .gdm .gt2 .gtk .gym .hes .it .j2b .kss .m15 .mdl .med .mib .miniusf .mmcmp .mms .mo3 .mod .mp3 .mptm .mt2 .mtm .nsf .nsfe .nst .ogg .okt .opus .oxm .plm .ppm .psg .pt36 .ptm .rsid .s3m .sap .sfx .sfx2 .sid .spc .st26 .stk .stm .stx .symmod .ult .umx .usf .vag .vgm .vgz .wav .wow .xm .xmf .xpk

## Cobertura de VGM y VGZ

El [motor arcade](CHIPS.md) pasó los 49 pares de señales sintéticas VGM y VGZ. La cobertura de variantes, comandos y mezclas sigue en pruebas.

Las bibliotecas de audio y de módulos también pueden variar según la distribución. M3U y M3U8 son listas y se cuentan aparte.
