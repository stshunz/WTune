# PSF: how it is done and how to look into one

The PlayStation part is `psf.rs` (the file), `psx.rs` (the console and its
BIOS), `r3000.rs` (the CPU) and `spu.rs` (the sound unit).

## What runs

- The program of the PSF is loaded into 2 MB of RAM and started at its
  entry point with interrupts allowed, as the real BIOS leaves things. A
  `.minipsf` first loads the file named in `_lib` (which gives the entry
  point and the stack), then itself on top, then `_lib2`, `_lib3`...
- Time is counted in console clock cycles: 33868800 a second, two per
  instruction, 768 per sound sample (so the SPU's 44100 Hz need no
  resampling). The screen refresh is 60 a second, or 50 if the tag
  `_refresh` says so or the program is a European one.
- The BIOS is not Sony's: each call is answered in Rust. Done: events
  (Open / Close / Enable / Disable / Test / Wait / Deliver / UnDeliver),
  root counters (Set / Get / Start / Stop / Reset, ChangeClearRCnt),
  interrupts (HookEntryInt, ResetEntryInt, ReturnFromException, SysEnqIntRP,
  SysDeqIntRP, Enter / ExitCriticalSection, ChangeClearPad, StartPAD),
  memory (InitHeap, malloc, free, calloc, realloc), setjmp / longjmp and the
  string and copy functions. Anything else returns zero and is written to
  the log once: `llamada a la BIOS sin atender: B0:xx (...)`.
- When the program just spins in place (a jump to itself, or WaitEvent),
  time jumps to the next interrupt, so an idle tune costs nothing.
- The output is halved before the `volume` tag is applied: that is the
  level of the reference player (Highly Experimental), and the tags are
  written for it.

## Looking into a file

    PSF=/path/to/file.psf SEGUNDOS=30 WAV=/tmp/out.wav \
        cargo test --release -p wtune-core mirar_psf -- --ignored --nocapture

prints the tags, how fast it runs, the unanswered BIOS calls and, second by
second, the peak, the level, the clipped samples and the voices sounding;
and writes what it plays to a WAV.

## What the Alundra set (45 files) showed

All of them play, with no unanswered call. The program uses Sony's own
libraries: it hooks its interrupt entry (HookEntryInt), tells the BIOS not
to acknowledge the refresh (ChangeClearPad, ChangeClearRCnt) and does it
itself, waits for the refresh reading the GPU status and timer 1, and
sends the instruments to the SPU by DMA. The strongest notes of the first
tune sit on 73.4, 98, 110, 146.8, 220 and 880 Hz (in tune), and the jingles
end where their `length` tag says.
