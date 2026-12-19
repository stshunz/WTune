# Third-party test files (not shipped)

Some unit tests check WTune against well-known test files made by other
people. They are not part of WTune and are not shipped with it; put them
here and `./compilar.sh test` uses them. Without them, those checks are
skipped (the test passes and says it had nothing to run).

| Put here | What | From |
|---|---|---|
| `6502_functional_test.bin` | Klaus Dormann's 6502 functional test: every documented instruction and decimal mode | `bin_files/` of github.com/Klaus2m5/6502_65C02_functional_tests |
| `gb/*.gb` | Blargg's Game Boy CPU instruction tests, the eleven individual ROMs | `cpu_instrs/individual/` of github.com/retrio/gb-test-roms |
| `zexdoc.com` | Frank Cringle's Z80 instruction exerciser (takes about half a minute) | `testfiles/` of github.com/anotherlin/z80emu |
| `lha/*.lzh` | real LHA archives (`-lh5-` and `-lh0-`, header levels 0, 1 and 2) made by LHA on several machines | `test/archives/` of github.com/fragglet/lhasa |

## Real music to try by hand

The `samples/chiptunes/` folder of ZXTune's sources (github.com/vitamin-caig/zxtune)
has one or two real files of nearly every format WTune plays. They are not
used by the automatic tests; `wtune --wav out.wav --seconds 20 <file>` on each
is a quick way to see that nothing has gone silent. That is how the wrong
addressing mode in the HuC6280 shifts was found.
