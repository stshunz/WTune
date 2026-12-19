#!/usr/bin/env python3
"""Inspección local y orientativa de VGM/VGZ para WTune. No renderiza audio."""
import argparse
import csv
import gzip
import struct
import zlib
from collections import Counter
from pathlib import Path

CHIPS = """SN76489 YM2413 YM2612 YM2151 SegaPCM RF5C68 YM2203 YM2608 YM2610 YM3812
YM3526 Y8950 YMF262 YMF278B YMF271 YMZ280B RF5C164 PWM AY8910 GameBoy NES MultiPCM
uPD7759 MSM6258 MSM6295 K051649 K054539 HuC6280 C140 K053260 POKEY QSound SCSP
WonderSwan VSU SAA1099 ES5503 ES5505/5506 X1-010 C352 GA20 Mikey K007232 K005289
MSM5205 MSM5232 BSMT2000 ICS2115""".split()
OFFSETS = [int(x, 16) for x in """0C 10 2C 30 38 40 44 48 4C 50 54 58 5C 60 64 68
6C 70 74 80 84 88 8C 90 98 9C A0 A4 A8 AC B0 B4 B8 C0 C4 C8 CC D0 D8 DC E0 E4 E8 EC F0 F4 F8 FC""".split()]
EXTENDED = set("YMF278B YMF271 SCSP VSU SAA1099 ES5503 ES5505/5506".split() + CHIPS[41:])
PENDING = set()
EXTENDED -= PENDING
LIMIT = 64 * 1024 * 1024


def commands(data, i, warnings):
    while i < len(data):
        op = data[i]
        if op == 0x66:
            return
        if op == 0x67:
            if i + 7 > len(data) or data[i+1] != 0x66:
                raise ValueError("bloque inválido")
            if 0x40 <= data[i+2] <= 0x7f:
                warnings.add("bloque comprimido o tabla")
            size = 7 + (struct.unpack_from("<I", data, i+3)[0] & 0x7fffffff)
        elif 0x90 <= op <= 0x95:
            warnings.add("stream DAC")
            size = (5, 5, 6, 11, 2, 5)[op-0x90]
        elif op in (0x64, 0x68):
            warnings.add("espera variable" if op == 0x64 else "copia PCM")
            size = 4 if op == 0x64 else 12
        elif op in (0x62, 0x63) or 0x70 <= op <= 0x8f:
            size = 1
        elif 0x30 <= op <= 0x3f or op in (0x4f, 0x50):
            size = 2
        elif 0x40 <= op <= 0x5f or op == 0x61 or 0xa0 <= op <= 0xbf:
            size = 3
        elif op >= 0xc0:
            size = 4 if op < 0xe0 else 5
        else:
            warnings.add(f"análisis interrumpido en 0x{op:02X}")
            return
        i += size
    raise ValueError("comando truncado o falta fin 0x66")


def inspect(data):
    if len(data) < 64 or data[:4] != b"Vgm ":
        raise ValueError("cabecera VGM inválida")

    def u32(offset):
        return struct.unpack_from("<I", data, offset)[0]

    version = u32(8)
    start = 0x34 + u32(0x34) if version >= 0x150 and u32(0x34) else 64
    end = u32(4) + 4 if u32(4) else len(data)
    if not 64 <= start < end <= len(data):
        raise ValueError("longitud o comienzo de datos inválido")
    header = start
    if version >= 0x170 and start >= 0xc0 and u32(0xbc):
        header = min(start, 0xbc + u32(0xbc))
    names, warnings = [], set()
    for i, (name, pos) in enumerate(zip(CHIPS, OFFSETS)):
        since = (0x100 if i < 2 else 0x110 if i < 4 else 0x151 if i < 19
                 else 0x161 if i < 32 else 0x171 if i < 41 else 0x172)
        if pos + 4 > header or version < since or not u32(pos) & 0x3fffffff:
            continue
        names.append(name)
        if name in EXTENDED:
            warnings.add("libvgm experimental " + name)
        if i and u32(pos) & 0x40000000:
            warnings.add("doble " + name)
        if name == "C140" and header > 0x96 and data[0x96] == 2:
            warnings.add("variante C219")
    if not names:
        warnings.add("sin relojes identificados")
    if version < 0x110:
        warnings.add("cabecera antigua")
    commands(data[:end], start, warnings)
    return names, sorted(PENDING.intersection(names)), sorted(warnings)


def read(path):
    with path.open("rb") as file:
        compressed = file.read(2) == b"\x1f\x8b"
        file.seek(0)
        if compressed:
            with gzip.GzipFile(fileobj=file) as stream:
                data = stream.read(LIMIT+1)
        else:
            data = file.read(LIMIT+1)
    if len(data) > LIMIT:
        raise ValueError("supera 64 MiB descomprimido")
    return inspect(data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ruta", type=Path)
    parser.add_argument("--csv", type=Path, help="informe nuevo, separado por punto y coma")
    args = parser.parse_args()
    base = args.ruta
    if not base.exists():
        parser.error("ruta inexistente")
    files = [base] if base.is_file() else sorted(
        p for p in base.rglob("*") if p.suffix.lower() in (".vgm", ".vgz") and p.is_file())
    if not files:
        parser.error("sin archivos VGM/VGZ")
    rows, counts = [], Counter()
    errors = 0
    for p in files:
        label = p.name if base.is_file() else str(p.relative_to(base))
        try:
            chips, missing, alerts = read(p)
            counts.update(missing)
            status = "revisar" if missing or alerts else "sin alertas"
            fields = [status, ", ".join(chips), ", ".join(missing), ", ".join(alerts)]
        except (ValueError, EOFError, OSError, zlib.error) as exc:
            fields = ["error", "", "", str(exc) if not isinstance(exc, OSError) else "lectura o gzip inválido"]
            errors += 1
        print(label, *fields, sep=" | ")
        rows.append([("'" if label.lstrip().startswith(("=", "+", "-", "@")) else "") + label] + fields)
    print(f"{len(files)} ficheros, {errors} errores. Pistas por chip pendiente", counts.most_common())
    if args.csv:
        with args.csv.open("x", encoding="utf-8-sig", newline="") as out:
            writer = csv.writer(out, delimiter=";")
            writer.writerow(["Archivo", "Estado", "Chips", "Pendientes", "Observaciones"])
            writer.writerows(rows)
    return int(bool(errors))


if __name__ == "__main__":
    raise SystemExit(main())
