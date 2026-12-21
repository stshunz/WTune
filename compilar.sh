#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
unset WTUNE_DECODER WTUNE_FALLBACK
cargo build --release --locked --offline
mkdir -p dist/skins
bash engines/retro/build.sh "$PWD/dist"
bash engines/media/build.sh "$PWD/dist"
bash engines/midi/build.sh "$PWD/dist"
bash engines/sc68/build.sh "$PWD/dist"
for engine in snsf quattro ps2 furnace;do bash "engines/$engine/build.sh" "$PWD/dist";done
bash chips/build.sh "$PWD/dist/wt-chips"
install -m755 target/release/wtune dist/wtune
cp skins/*.skin dist/skins/
if [[ ! -e dist/wtune.cfg ]]; then cp wtune.example.cfg dist/wtune.cfg;fi
cp LICENSE NOTICE.md DejaVu.txt dist/
cp -R LICENSES docs dist/
cp vendor/jpeg-decoder/LICENSE-MIT dist/LICENSES/jpeg-decoder-MIT
cp vendor/jpeg-decoder/LICENSE-APACHE dist/LICENSES/jpeg-decoder-APACHE
if [[ "${1:-}" == test ]];then
  cargo test --workspace --locked --offline
  for test in audio contexto raton pcm; do bash "tools/tests/$test.sh"; done
  if command -v ffmpeg >/dev/null;then python3 tools/tests/media.py dist/wtune;fi
  python3 tools/tests/beta9.py
  python3 tools/tests/beta10.py dist/wtune
  python3 tools/tests/mezcla.py
  python3 tools/tests/arcade3.py
  for test in retro beta6 multisistema formats202 extended; do python3 "tools/tests/$test.py" dist/wtune; done
fi
