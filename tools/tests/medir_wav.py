#!/usr/bin/env python3
"""Mide lo que sale de WTune, para las pruebas.

  medir_wav.py <wav> <tramos>              duracion y la nota de cada tramo
  medir_wav.py --empieza-igual <wav> <raw> el WAV es el principio del crudo
  medir_wav.py --derecha-callada <wav>     por la derecha no suena nada
  medir_wav.py --colores <ppm>             que colores de la pantalla estan
"""
import struct
import sys


def leer_wav(ruta):
    d = open(ruta, "rb").read()
    assert d[:4] == b"RIFF" and d[8:12] == b"WAVE", "no es un WAV"
    canales, hz = struct.unpack_from("<HI", d, 22)
    assert canales == 2 and hz == 44100, f"{canales} canales a {hz} Hz"
    largo = struct.unpack_from("<I", d, 40)[0]
    assert largo == len(d) - 44, "el tamano de la cabecera no cuadra"
    return d[44:], hz


def nota(izq, hz):
    """La frecuencia de un tramo: las ondas enteras que caben entre la
    primera y la ultima vez que la senal sube por su nivel medio."""
    media = sum(izq) / max(len(izq), 1)
    subidas = [i for i, (a, b) in enumerate(zip(izq, izq[1:])) if a < media <= b]
    if len(subidas) < 2:
        return 0
    return (len(subidas) - 1) * hz / (subidas[-1] - subidas[0])


def main():
    if sys.argv[1] == "--empieza-igual":
        pcm, _ = leer_wav(sys.argv[2])
        crudo = open(sys.argv[3], "rb").read()
        sys.exit(0 if len(pcm) > 1000 and crudo[: len(pcm)] == pcm else 1)
    if sys.argv[1] == "--derecha-callada":
        pcm, _ = leer_wav(sys.argv[2])
        der = struct.unpack(f"<{len(pcm) // 2}h", pcm)[1::2]
        sys.exit(0 if len(der) > 100 and all(v == 0 for v in der) else 1)
    if sys.argv[1] == "--pico":
        # El valor mas alto de un WAV o de un volcado en crudo.
        ruta = sys.argv[2]
        pcm = leer_wav(ruta)[0] if ruta.endswith(".wav") else open(ruta, "rb").read()
        pcm = pcm[: len(pcm) // 2 * 2]
        print(max((abs(v) for v in struct.unpack(f"<{len(pcm) // 2}h", pcm)), default=0))
        return
    if sys.argv[1] == "--tiene":
        # Cuantos puntos de una pantalla son de ese color (RRGGBB).
        color = bytes.fromhex(sys.argv[2])
        px = open(sys.argv[3], "rb").read().split(b"\n", 3)[3]
        print(sum(1 for i in range(0, len(px) - 2, 3) if px[i : i + 3] == color))
        return
    if sys.argv[1] == "--colores":
        d = open(sys.argv[2], "rb").read()
        partes = d.split(b"\n", 3)
        px = partes[3]
        hay = {(px[i], px[i + 1], px[i + 2]) for i in range(0, len(px) - 2, 3)}
        nombres = {"verde": (0x4A, 0xD9, 0x7A), "ambar": (0xF2, 0xB5, 0x44), "claro": (0xE8, 0xEC, 0xF4), "acento": (0x7C, 0x8C, 0xFF)}
        vistos = [n for n, c in nombres.items() if c in hay]
        if (0x67, 0xE8, 0xEC) in hay:
            vistos.append("acento-hifi")
        # En una lista de la biblioteca hay carpetas (ambar) o canciones (verde).
        if "ambar" in vistos or "verde" in vistos:
            vistos.append("carpeta-o-nota")
        print(" ".join(vistos) or "ninguno")
        return
    pcm, hz = leer_wav(sys.argv[1])
    tramos = int(sys.argv[2])
    izq = struct.unpack(f"<{len(pcm) // 2}h", pcm)[0::2]
    paso = len(izq) // tramos
    # De cada tramo se mide el centro, lejos de los cambios de nota.
    notas = [round(nota(izq[i * paso + paso // 4 : i * paso + 3 * paso // 4], hz)) for i in range(tramos)]
    print(f"{len(izq) / hz:.2f} s | " + " ".join(str(n) for n in notas))


if __name__ == "__main__":
    main()
