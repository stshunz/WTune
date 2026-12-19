# Other people's work inside WTune

WTune is written from scratch, but some of its chips follow existing
emulators closely, so that they sound the same. This is where each one
comes from and under which licence, because it decides how WTune itself
can be distributed.

| File | Follows | Licence of the original |
|---|---|---|
| `ym2413.rs` | emu2413 by Mitsutaka Okazaki (a line-by-line port, with its tables and instrument data). Copyright (C) 2001-2019 Mitsutaka Okazaki | MIT: the copyright notice must be kept |
| `ym2151.rs` | MAME's YM2151 by Jarek Burczynski, as shipped in libvgm (same arithmetic, its measured tables) | GPL-2.0-or-later |
| `opl.rs` | MAME's fmopl.c and ymf262.c by Jarek Burczynski and Tatsuyuki Satoh, as shipped in libvgm | GPL-2.0-or-later |
| `opn.rs` (the two ADPCM decoders) | MAME's fm.c / ymdeltat.c, as shipped in libvgm | GPL-2.0-or-later |
| `ymz280b.rs` | MAME's YMZ280B by Aaron Giles, as shipped in libvgm | BSD-3-Clause |
| `okim6295.rs` | MAME's MSM6295, as shipped in libvgm | BSD-3-Clause |
| `qsound.rs`, `qsound_tablas.rs` (a step-by-step port: the same arithmetic, its filter and pan tables; and what libvgm's player does to old VGM files) | `qsound_ctr.c` by superctr (Ian Karlsson) with Valley Bell, as shipped in libvgm (the file carries no licence notice of its own; the same author's version in MAME is BSD-3-Clause) | see libvgm |
| `c352.rs` | MAME's C352 by R. Belmont and superctr, as shipped in libvgm | BSD-3-Clause |
| `okim6258.rs` | MAME's MSM6258 by Barry Rodewald, as shipped in libvgm | BSD-3-Clause |
| `wonderswan.rs` | libvgm's `ws_audio.c` (which comes from the in_wsr player; the file carries no licence notice of its own) | see libvgm |
| `arm.rs`, `nds.rs`, `ds.rs`, `ds_spu.rs` (the 2SF file, how time is shared out, what the hardware registers and the hand-made BIOS do, the sound mixing; written from reading it, the ADPCM step table and the BIOS stubs are the same numbers) | vio2sf, built on DeSmuME (yopyop, Theo Berkau, DeSmuME team) | GPL-2.0-or-later |
| `aica.rs`, `dreamcast.rs`, `saturn.rs` (written from reading it: the same arithmetic, the envelope and filter tables, the timings) | Highly Theoretical by Neill Corlett (`yam.c`, `dcsound.c`, `satsound.c`, `arm.c`), as shipped in ZXTune | GPL-3.0 |
| `at3p.rs`, `at3p_tablas.rs` (the ATRAC3plus decoder: written from reading it, step by step, with the same arithmetic; the tables are its tables, converted by a tool) | FFmpeg's `atrac3plus.c`, `atrac3plusdsp.c`, `atrac3plusdec.c`, `atrac3plus_data.h` and `atrac.c`. Copyright (c) 2010-2013 Maxim Poliakovski | LGPL-2.1-or-later |
| `s98.rs` (the file layout, the clock dividers and how the time is counted) | libvgm's `s98player.cpp` | GPL-2.0-or-later |
| `opna_ritmo.rs` (the YM2608's rhythm ROM, which cannot be read off the chip: MAME derived it from its output and checked it against a real one) | MAME's `fmopn_2608rom.h`, as shipped in libvgm | GPL-2.0-or-later |
| `segapcm.rs` | MAME's Sega PCM, as shipped in libvgm | BSD-3-Clause |
| `spc.rs` (the DSP: same arithmetic, the chip's interpolation table) | snes_spc by Shay Green, as shipped in Game_Music_Emu | LGPL-2.1-or-later |
| `hes.rs` (sound, interrupts, start-up) | Game_Music_Emu by Shay Green | LGPL-2.1-or-later |
| `spu_gauss.rs` (the sound unit's interpolation table), and `spu.rs` / `psx.rs` checked against it (output level, register order of the reverb) | Highly Experimental by Neill Corlett, as shipped in ZXTune. The rest follows Martin Korth's written description of the console (psx-spx) | GPL-3.0 |
| `gba.rs` (written from reading how the hardware behaves there: the sample queues and what feeds them, the timers, the BIOS calls) | mGBA by Jeffrey Pfau (endrift), as shipped in ZXTune | MPL-2.0 |
| `adx.rs` (the file layouts and the two decoders, as vgmstream describes them) | vgmstream (`meta/adx.c`, `coding/adx_decoder.c`, `meta/sat_dvi.c`) | ISC |
| `nintendo.rs` (the file layouts and the two decoders, as vgmstream describes them) | vgmstream by Adam Gashlin, bnnm and others | ISC: permissive, nothing to keep beyond the credit |
| `n64.rs`, `vr4300.rs` (how the hardware behaves and its timings, the snapshot layout, what BREAK means in a USF) | lazyusf2 by Christopher Snowhill, built on mupen64plus | GPL-2.0-or-later |
| `rsp.rs` (the vector arithmetic and its flags) | the RSP interpreter by Iconoclast (cxd4), as shipped in lazyusf2; loads, stores and reciprocals as in ares | CC0 (cxd4), ISC (ares) |
| `ahx.rs` (`.ahx`, `.thx`, `.hvl`: the file layout, the period and vibrato tables, how the waveforms are built, the envelope, the effects, the performance list and the mixing; written from reading it, with the same arithmetic. Its author says the replayer is the only documentation of the format. The one thing not taken: HivelyTracker ships a table with the filter's starting state for each of its 45 blocks, and here that state is worked out by running each block through the filter until it settles, which is where that table comes from) | HivelyTracker by Pete Gordon (IRIS / Up Rough), `hvl_replay.c` and `hvl_tables.c`, on Dexter/Abyss's AHX | BSD-3-Clause: permissive, the credit is what it asks for |
| `qsf.rs` (the file's tagged chunks, the Z80 memory map of the board, its interrupt rate, and the Kabuki cipher: written from reading them, with the same arithmetic) | the Audio Overload SDK's `eng_qsf.c` and `kabuki.c` (R. Belmont and others, on Neill Corlett's QSF format); the Kabuki code comes from MAME | AO SDK (BSD-style: the credit is what it asks for), MAME BSD-3-Clause |
| `rf5c68.rs` (the register map, the fixed-point address accumulator, the 0xFF terminator and the loop, the envelope and pan gains, and the output depth of each of the two chips: written from reading it, with the same arithmetic) | MAME's `rf5c68.cpp` | BSD-3-Clause: permissive, the credit is what it asks for |
| `pwm.rs` (the 32X's pulse-width modulator: written from the hardware's own definition — the cycle register sets the sample rate and a pulse width is a sample measured from half the cycle — not from anyone's player) | the 32X hardware documentation | — |
| `psg6280.rs` and `scc.rs` (the register maps, how the counters and the wave index advance, the HuC6280's logarithmic volume table and its 16-entry scale table, and the SCC's shared wave table for channels 4 and 5: written from reading them, with the same arithmetic) | MAME's `c6280.cpp` and `k051649.cpp` | BSD-3-Clause: permissive, the credit is what it asks for |
| `rastreador.rs` (note and volume tables, behaviour; the Pro Tracker 1/2, ASC Sound Master, Sound Tracker 1.x/3.x, Sound Tracker Pro, Fast Tracker, Global Tracker, Pro Sound Maker, Pro Sound Creator and SQ-Tracker routines and their format readers, ported line by line from `module/players/aym/` and `formats/chiptune/aym/`), `volcado.rs` (the `.ayc` decompressor, from `formats/chiptune/aym/ayc.cpp`) | ZXTune by Vitamin/CAIG, and Ay_Emul by Sergey Bulba | GPL-3.0 (ZXTune) |

Not in the table, and on purpose: `modulo.rs` (`.mod`), `s3m.rs` (`.s3m`),
`xm.rs` (`.xm`) and `it.rs` (`.it`) are written from the published
descriptions of those formats — the Scream Tracker 3 and FastTracker II
documents and ITTECH.TXT, Impulse Tracker's own — and from WTune's own
tests. No
line of them comes from anyone's player, so they carry no licence of
anyone else's.

Because of the GPL parts, a WTune that is given to other people has to be
released under a GPL-compatible licence, with its sources. If that is not
wanted, those files have to be rewritten without following that code.

## Beta 5

- [TinySoundFont y TinyMidiLoader](https://github.com/schellingb/TinySoundFont) en native/midi.
- [snsfopt](https://github.com/loveemu/snsfopt) en native/snsf. Adaptación para recibir datos en memoria, sintetizar en un proceso separado y acceder al área de relleno de RAM del SPC700 por su campo propio. Véase [NOTICE.md](../NOTICE.md).
- Implementación Rust de XGM2 basada en la [especificación de SGDK](https://github.com/Stephane-D/SGDK/blob/master/bin/xgm2.txt).

## Beta 6

- [sc68 en el repositorio de WACUP](https://github.com/WACUP/in_sc68k) para el motor aislado wt-sc68. El código local adapta las rutas y strdup a Linux, desactiva los diálogos y compila con los reproductores integrados y zlib.
- [Especificación ZSM de Zsound](https://github.com/ZeroByteOrg/zsound), [VERA en x16-emulator](https://github.com/X16Community/x16-emulator) y [exportador ZSM de Furnace](https://github.com/tildearrow/furnace/blob/master/src/engine/export/zsm.cpp) como referencias de implementación.
