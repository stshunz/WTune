"""Compara el PCM de los ejemplos sintéticos antes y después de gzip."""
import gzip
from pathlib import Path
import subprocess
import sys
import tempfile
import wave

base = Path(__file__).resolve().parents[2]
binary = (base / "target/release/wtune").resolve()
with tempfile.TemporaryDirectory() as tmp:
    subprocess.run([sys.executable, base / "tools/tests/generar_arcades.py", tmp], check=True)
    inputs = sorted(Path(tmp).glob("*.vgm"))
    assert len(inputs) == 7
    for vgm in inputs:
        vgz = vgm.with_suffix(".vgz")
        vgz.write_bytes(gzip.compress(vgm.read_bytes()))
        pcm = []
        for src in (vgm, vgz):
            out = str(src) + ".wav"
            subprocess.run([binary, "--wav", out, "--seconds", "1", src], cwd=tmp, check=True)
            with wave.open(out) as f:
                pcm.append(f.readframes(f.getnframes()))
        assert any(pcm[0]) and pcm[0] == pcm[1], vgm.name
        print(vgm.name, "PCM OK")
