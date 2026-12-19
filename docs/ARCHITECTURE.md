# Architecture

```
crates/
  wtune-core/   chips and formats. No dependencies, no SDL, no screen.
    ay.rs         AY-3-8910 / YM2149
    sn76489.rs    SN76489 (Sega's variant, and the others by their noise settings)
    okim6295.rs   OKI MSM6295 (arcade ADPCM voices), after MAME's
    qsound.rs     Capcom QSound, after superctr's accurate core (libvgm)
    qsound_tablas.rs  its pan and filter tables (written by a tool)
    c352.rs       Namco C352, after MAME's
    okim6258.rs   OKI MSM6258 (the ADPCM voice of the Sharp X68000), after MAME's
    wonderswan.rs the WonderSwan's sound (four wavetable channels, voice,
                  sweep and noise), after libvgm's
    nes_apu.rs    the NES sound (2A03) and the cartridge chips VRC6, MMC5, 5B
    pokey.rs      POKEY (Atari)
    psg6280.rs    el PSG del HuC6280 (PC Engine): seis canales de tabla de
                  ondas, ruido, el modo DDA y el LFO
    scc.rs        el K051649 (el SCC de Konami en MSX): cinco canales de
                  tabla de ondas
    rf5c68.rs     el RF5C68 y el RF5C164 (el PCM del Mega CD): ocho canales
                  de muestras con su RAM de 64 KB
    pwm.rs        el PWM de la 32X: anchos de pulso como muestras
    ga20.rs       el GA20 de Irem (M72/M92): cuatro canales de 8 bits
    k053260.rs    el K053260 de Konami: cuatro canales de PCM o del ADPCM
                  de la casa, con ocho sitios en el estereo
    k054539.rs    el K054539 de Konami: ocho canales de PCM de 8 o 16 bits
                  o DPCM, con su curva de volumen y su eco
    c140.rs       el C140 de Namco (System 2 y 21): veinticuatro canales en
                  PCM o mu-law, con interpolacion
    x1_010.rs     el X1-010 de Seta: dieciseis canales de muestras o de
                  ondas de su propia memoria, con envolvente
    upd7759.rs    el uPD7759 de NEC: su tabla de muestras y la tira de
                  ordenes, con el ADPCM de quince escalones
    multipcm.rs   el MultiPCM de Sega (YMW258-F): veintiocho voces con
                  envolvente de cuatro tramos, vibrato y tremolo
    ym2612.rs     YM2612 (Mega Drive FM)
    sid.rs        SID (Commodore 64) and .sid
    gb_apu.rs     the Game Boy sound
    m6502.rs      6502 CPU
    lr35902.rs    Game Boy CPU
    z80.rs        Z80 CPU
    psg.rs        .psg
    vgm.rs        .vgm (and GD3 tags)
    gym.rs        .gym (Mega Drive)
    volcado.rs    .ym and .vtx (AY/YM register dumps)
    nsf.rs        .nsf and .nsfe
    gbs.rs        .gbs
    ayemul.rs     .ay (Spectrum and Amstrad CPC)
    sgc.rs        .sgc (Master System, Game Gear)
    kss.rs        .kss (MSX) and Konami's SCC
    ym2413.rs     the YM2413 (OPLL), a port of emu2413
    opl.rs        YM3526, YM3812, Y8950, YMF262 (OPL to OPL3), after MAME's
    opn.rs        YM2203, YM2608, YM2610: ym2612.rs plus SSG and ADPCM
    ym2151.rs     the YM2151 (arcade FM), after MAME's
    segapcm.rs    Sega PCM (the samples of Sega's arcade boards)
    ymz280b.rs    YMZ280B (arcade sample chip), after MAME's
    mib.rs        .mib (PlayStation 2 streams) and the PlayStation ADPCM decoder
    adx.rs        .adx (CRI's ADPCM) and .dvi (Konami's Saturn streams)
    s98.rs        .s98 (register dumps of Japanese computers)
    opna_ritmo.rs the YM2608's internal rhythm ROM (written by a tool)
    gba.rs        .gsf / .minigsf: the Game Boy Advance (memory, timers, DMA,
                  hand-made BIOS, its two sample queues plus gb_apu.rs)
    at3.rs        .at3 (PSP streams): the WAV container, start delay and loop
    at3p.rs       the ATRAC3plus decoder, after FFmpeg's
    at3p_tablas.rs  its tables (written by a tool from FFmpeg's; not by hand)
    n64.rs        .usf / .miniusf: the Nintendo 64 (memory, interrupts, video
                  timing, cartridge, audio output) started from a snapshot
    vr4300.rs     the Nintendo 64 CPU
    dreamcast.rs  .dsf / .minidsf: the sound side of the Dreamcast (ARM7, 8 MB,
                  the chip), 64 instructions per sample
    aica.rs       the AICA: 64 sample channels, the effects processor (DSP),
                  timers and interrupts, after Highly Theoretical's yam.c.
                  The same code is the Saturn's SCSP (32 channels, FM)
    saturn.rs     .ssf / .minissf: the sound side of the Saturn (68000,
                  512 KB, the SCSP), 256 processor cycles per sample
    m68k.rs       the Motorola 68000
    nds.rs        .2sf / .mini2sf: puts the Nintendo DS cartridge together
                  from its pieces (the common .2sflib is shared in memory by
                  all the tunes of a game) and makes a song of it
    ds.rs         the Nintendo DS around its processors: memory of each one,
                  interrupts, timers, the message queue between the two,
                  cartridge reads, DMA, divider, and the BIOS done by hand.
                  Time is shared out as vio2sf does: each processor runs
                  half a screen line at a time, timers are looked at once
                  per line
    ds_spu.rs     its 16-channel sound unit, straight at 44100 Hz
    arm.rs        the two ARM processors of the Nintendo DS (ARM and Thumb
                  instructions, modes, interrupts); system calls are handed
                  back to whoever runs the console
    rsp.rs        its second processor, the one that mixes the sound
    xa.rs         .xa (PlayStation CD-ROM XA streams)
    nintendo.rs   .adp / .dtk (GameCube), .brstm (Wii), .bcwav / .bfwav (3DS,
                  Wii U): recorded music, and Nintendo's ADPCM decoder
    psf.rs        .psf / .minipsf: reading the file (container, program, tags)
    psx.rs        the PlayStation that runs it: memory, interrupts, timers,
                  DMA and a hand-written BIOS; and the tune itself (Psx)
    r3000.rs      the PlayStation CPU
    spu.rs        the PlayStation sound unit (24 voices, envelopes, reverb)
    spu_gauss.rs  its interpolation table
    spc700.rs     the Super Nintendo sound CPU
    spc.rs        .spc and the Super Nintendo DSP
    huc6280.rs    the PC Engine CPU
    hes.rs        .hes (PC Engine) and its sound
    rastreador.rs .pt3, .pt2, .pt1, .stc, .st1, .st3, .stp, .asc, .as0,
                  .ftc, .gtr, .psm, .psc, .sqt and .ts: the Spectrum
                  trackers' own routines
    sap.rs        .sap (Atari 8-bit)
    modulo.rs     .mod (Amiga modules)
    s3m.rs        .s3m (Scream Tracker 3)
    xm.rs         .xm (FastTracker II, with envelopes)
    it.rs         .it (Impulse Tracker: envelopes, new-note actions and
                  IT's own sample compression)
    ahx.rs        .ahx / .thx / .hvl (AHX and HivelyTracker: cuatro
                  osciladores, el filtro de dos polos con sus 62 juegos de
                  ondas, la cuadrada que se mueve y la lista de ejecucion
                  de cada instrumento)
    qsf.rs        .qsf / .miniqsf (la placa Q-Sound de Capcom: el Z80 con
                  su banco de ROM, el chip de qsound.rs y el descifrado
                  Kabuki de las CPS1.5)
    lha.rs        LHA archives and -lh5-, for .ym and .vtx
    inflate.rs    deflate, for .vgz
    wav.rs        WAV writer
    lib.rs        the `Cancion` trait, `abrir()`, the resampler
  wtune-sdl3/   SDL3 loaded with dlopen: only the functions the player uses
  wtune/        the program
    lista.rs      the playlist and what is playing (no SDL: unit-tested)
    volumen.rs    raising quiet tunes (a thread measures each tune by
                  playing its own copy silently), the listener's volume and
                  the soft limiter: the last thing before the sound card
    espectro.rs   the equalizer bars: a Fourier transform of the last tenth
                  of a second, 32 bars spread like notes
    caratulas.rs  the cover of each folder, found, read and shrunk by
                  another thread
    png.rs        a PNG reader (all colour types and depths, interlaced too)
    lienzo.rs     the canvas the screen is painted on, by hand
    fuente.rs     8x8 font, ASCII and Latin-1
    textos.rs     the texts, English and Spanish
    main.rs       arguments, settings, the screen, pad and keyboard, sound
tools/
  sdl3-stub/    the fake SDL3 of the tests
  tests/        makes test tunes; measures WAVs and screenshots
```

## One interface for every format

```rust
pub trait Cancion {
    fn ficha(&self) -> &Ficha;                  // format, title, game, author, system, length
    fn tocar(&mut self, salida: &mut [i16]) -> usize;  // stereo, 44100 Hz; fewer pairs than asked = it ended
    fn reiniciar(&mut self);
    fn al_bucle(&mut self) -> bool { false }    // jump to the loop point, if the tune has one
    fn subcanciones(&self) -> u32 { 1 }         // tunes inside the file (.nsf, .gbs)
    fn elegir(&mut self, n: u32) {}             // switch to another of them
}
```

`wtune_core::abrir(&bytes)` looks at the content, not at the file name, and
returns a `Box<dyn Cancion>` or a `Fallo` that says whether the file is
unknown, broken, or of a known format that asks for something not done yet.
The player knows nothing else. A new format is a new type with this trait
and one more line in `abrir()` and in `FORMATOS`; whether it is written here
or wraps a library does not change anything above it.

## Chips

Each chip is stepped at the smallest unit in which anything of its changes
(the AY at clock / 8, the SN76489 at clock / 16) and is plain integer logic
taken from the data sheet: counters, the noise shift register, the envelope.
`Remuestreo` turns those steps into 44100 Hz by averaging the steps that fall
in each output sample (a box filter), which is what removes the worst of the
aliasing of square waves. Rendering three minutes of AY music takes about
half a second on the development machine.

The NES and Game Boy chips are stepped per CPU cycle (and per two clock
cycles) and keep, for each output sample, the average of each channel, so
the NES's non-linear mix is done once per sample and not once per cycle. A
NES tune renders at about 55 times real time on the development machine; a
Game Boy one at about 70.

## Formats that are programs

`.nsf` and `.gbs` carry the game's own music routine. The CPU runs INIT once
and PLAY at every tick; the routine returns to an address where there is
nothing, which is how the player knows it has finished. The writes of a tick
take effect at its start (the CPU is not interleaved with the sound cycle by
cycle), which is exact for music routines and not for the few that play
samples by writing to the DAC in a timed loop. A routine that does not
return in its time is left to carry on at the next tick instead of being
called again.

`.ay` and `.sgc` are the same idea on a Z80, but there the CPU and the chip
are interleaved (the CPU runs the 16 clock cycles of each chip step), which
is what the Spectrum's beeper needs: its music is made of the exact moments
the program toggles one bit.

The three CPUs are checked against the standard test programs when those
are present in `tools/tests/externos/`.

## The player

`Reproductor` (in `lista.rs`) owns the list and the tune that is playing and
is asked for samples with `rellenar()`: it moves to the next tune, repeats
the loop of a looping one once, honours the repeat mode and skips what
cannot be played. It also removes the DC offset (the chips output from zero
upwards) with a one-pole high-pass, and ends the tunes that have no end: on
four seconds of silence, or at two and a half minutes. It does not know about SDL, so all of that is unit-tested.

Around it, `main.rs` has four screens: the library (the chosen music
folders and what is inside them), now playing (with an oscilloscope of what
is coming out), the folder chooser (which walks the whole disk) and the
menu. The library and the chooser are the same list type (`Hojeo`). Opened
with files, WTune goes straight to now playing and B quits; opened alone,
it starts in the library and B goes back to it.

The loop in `main.rs` is paced by the sound, not by the screen: every 4 ms it
reads the pad, tops the sound queue up to a tenth of a second and, only when
something changed (or fifteen times a second while playing), repaints. The
screen is painted on a canvas of at least 360 lines and enlarged a whole
number of times, so the 8x8 font is always sharp, on a 720p handheld and on
a 4K television alike. Changing tune clears what was queued of the previous
one, so it is heard at once.
