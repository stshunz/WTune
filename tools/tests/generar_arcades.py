#!/usr/bin/env python3
"""Un VGM por cada chip de recreativa, con una onda cuadrada de nota conocida.

Cada fichero lleva su ROM de muestras en un bloque de datos y las escrituras
justas para que suene un canal. La nota que tiene que salir va en el nombre,
asi quien lea la prueba sabe que se espera.

Uso: generar_arcades.py <carpeta>
"""
import os
import struct
import sys

destino = sys.argv[1] if len(sys.argv) > 1 else "."
os.makedirs(destino, exist_ok=True)


def cabecera(version, muestras, relojes, largo=0x100):
    c = bytearray(largo)
    c[0:4] = b"Vgm "
    struct.pack_into("<I", c, 0x08, version)
    struct.pack_into("<I", c, 0x18, muestras)
    struct.pack_into("<I", c, 0x34, largo - 0x34)
    for donde, v in relojes.items():
        struct.pack_into("<I", c, donde, v)
    return c


def junta(c, ordenes):
    d = bytearray(bytes(c) + bytes(ordenes))
    struct.pack_into("<I", d, 0x04, len(d) - 4)
    return bytes(d)


def bloque(tipo, total, desde, datos):
    return bytes([0x67, 0x66, tipo]) + struct.pack("<I", len(datos) + 8) \
        + struct.pack("<II", total, desde) + bytes(datos)


def espera(muestras):
    return bytes([0x61]) + struct.pack("<H", muestras)


def onda(largo, mitad=16, alto=0x40, bajo=0xC0):
    """Una onda cuadrada de 8 bits con signo, de `mitad` bytes por mitad."""
    return bytes(alto if (i // mitad) % 2 == 0 else bajo for i in range(largo))


SEGUNDO = 44100
hechos = []


def guarda(nombre, datos, hz):
    open(f"{destino}/{nombre}", "wb").write(datos)
    hechos.append((nombre, hz))


# --- GA20 (Irem) -----------------------------------------------------------
# reloj/4 entre (256 - velocidad) y entre 32 bytes por ciclo: 1748 Hz.
rom = bytes(0x100) + onda(0x1FF00)
o = bloque(0x93, len(rom), 0, rom)
for r, v in [(0, 0x10), (1, 0x00), (2, 0xFF), (3, 0xFF), (4, 0xF0), (5, 0xFF), (6, 0x02)]:
    o += bytes([0xBF, r, v])
o += espera(SEGUNDO) + bytes([0x66])
guarda("ga20.vgm", junta(cabecera(0x171, SEGUNDO, {0xE0: 3_579_545}), o), 1748)

# --- K053260 (Konami) ------------------------------------------------------
# reloj / (4096 - tono) entre 32 bytes por ciclo: 437 Hz.
rom = onda(0x8000, 16, 0x60, 0xA0)
o = bloque(0x8E, len(rom), 0, rom)
for r, v in [(0x08, 0x00), (0x09, 0x0F), (0x0A, 0x00), (0x0B, 0x70), (0x0C, 0), (0x0D, 0), (0x0E, 0),
             (0x0F, 0x7F), (0x2A, 0x01), (0x2C, 0x14), (0x2F, 0x02), (0x28, 0x01)]:
    o += bytes([0xBA, r, v])
o += espera(SEGUNDO) + bytes([0x66])
guarda("k053260.vgm", junta(cabecera(0x171, SEGUNDO, {0xAC: 3_579_545}), o), 437)

# --- C140 (Namco) ----------------------------------------------------------
# reloj/288 por la frecuencia (0x8000 es media muestra) entre 32: 1160 Hz.
rom = onda(0x8000)
o = bloque(0x8D, len(rom), 0, rom)
regs = [(0, 0xFF), (1, 0xFF), (2, 0x80), (3, 0x00), (4, 0), (6, 0), (7, 0),
        (8, 0x70), (9, 0x00), (10, 0), (11, 0), (5, 0x90)]
for r, v in regs:
    o += bytes([0xD4, 0x00, r, v])
o += espera(SEGUNDO) + bytes([0x66])
# El tipo 2 es el de bancos seguidos, que es lo que trae el bloque de datos.
cab = cabecera(0x171, SEGUNDO, {0xA8: 21_390_000})
cab[0x96] = 2
guarda("c140.vgm", junta(cab, o), 1160)

# --- X1-010 (Seta) ---------------------------------------------------------
# reloj * frecuencia / 8192 entre 32 bytes por ciclo: 977 Hz.
rom = bytes(0x1000) + onda(0x1F000)
o = bloque(0x91, len(rom), 0, rom)
for dir, v in [(0x01, 0xFF), (0x02, 16), (0x04, 0x01), (0x05, 0x100 - 0x10), (0x00, 0x01)]:
    o += bytes([0xC8, (dir >> 8) & 0xFF, dir & 0xFF, v])
o += espera(SEGUNDO) + bytes([0x66])
guarda("x1-010.vgm", junta(cabecera(0x171, SEGUNDO, {0xD8: 16_000_000}), o), 977)

# --- uPD7759 (NEC) ---------------------------------------------------------
# reloj/4 entre (velocidad + 1) y entre dos medias cifras por ciclo: 5000 Hz.
rom = bytearray(0x4000)
rom[1:5] = b"\x5a\xa5\x69\x55"
rom[5] = 1
rom[6] = 0
p = 0x201  # se omite el byte de relleno
for _ in range(16):
    rom[p] = 0x80 | 15
    rom[p + 1] = 255
    p += 2
    for _ in range(128):
        rom[p] = 0x7F  # media cifra 7 arriba y 15 abajo
        p += 1
rom[p] = 0
o = bloque(0x8A, len(rom), 0, bytes(rom))
o += bytes([0xB6, 2, 0, 0xB6, 1, 0, 0xB6, 1, 1])
o += espera(SEGUNDO) + bytes([0x66])
guarda("upd7759.vgm", junta(cabecera(0x171, SEGUNDO, {0x8C: 640_000}), o), 5000)

# --- K054539 (Konami) ------------------------------------------------------
# reloj/384 por el avance (0x8000 es media muestra) entre 32: 750 Hz.
rom = onda(0x8000)
o = bloque(0x8C, len(rom), 0, rom)
for r, v in [(0x00, 0x00), (0x01, 0x80), (0x02, 0x00), (0x03, 0x00), (0x04, 0x00), (0x05, 0x18),
             (0x08, 0), (0x09, 0), (0x0A, 0), (0x0C, 0), (0x0D, 0), (0x0E, 0),
             (0x200, 0x00), (0x201, 0x01), (0x22F, 0x01), (0x214, 0x01)]:
    o += bytes([0xD3, (r >> 8) & 0x7F, r & 0xFF, v])
o += espera(SEGUNDO) + bytes([0x66])
guarda("k054539.vgm", junta(cabecera(0x171, SEGUNDO, {0xA0: 18_432_000}), o), 750)

# --- MultiPCM (Sega) -------------------------------------------------------
# reloj VGM/180 entre 32 bytes por vuelta, en la octava 1: 1632 Hz.
rom = bytearray(0x1000)
rom[0:3] = (0x100).to_bytes(3, "big")
acaba = 0x10000 - 32
rom[5] = acaba >> 8
rom[6] = acaba & 0xFF
rom[8] = 0xF0        # ataque rapido
rom[10] = 0xFF       # sin escala por tono y soltada rapida
rom[0x100:0x120] = onda(32)
o = bloque(0x89, len(rom), 0, bytes(rom))
for reg, v in [(0, 0x00), (5, 0x01), (2, 0x00), (3, 0x10), (1, 0x00), (4, 0x80)]:
    o += bytes([0xB5, 1, 0])      # la voz 0
    o += bytes([0xB5, 2, reg])    # el registro
    o += bytes([0xB5, 0, v])      # y el valor
o += espera(SEGUNDO) + bytes([0x66])
guarda("multipcm.vgm", junta(cabecera(0x171, SEGUNDO, {0x88: 9_400_000}), o), 1632)

for nombre, hz in hechos:
    print(f"{nombre} {hz}")
