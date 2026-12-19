#!/usr/bin/env python3
"""Hace canciones de prueba para WTune en la carpeta que se le diga.

Son ficheros de verdad en los formatos que WTune toca, escritos a mano:
una escala en PSG (AY-3-8910), una melodia en VGM (SN76489) con etiquetas,
otra en VGZ (AY-3-8910, comprimida) que da la vuelta, y dos que no se
pueden tocar (una rota y una para un chip que aun no suena, el YMF271)
para ver que se dice por que.
"""
import gzip
import struct
import sys
from pathlib import Path

RELOJ_AY = 1773400
RELOJ_SN = 3579545
RELOJ_MSX = 1789772
NOTAS = [261.63, 293.66, 329.63, 349.23, 392.00, 440.00, 493.88, 523.25]


def psg(cuadros_por_nota=8):
    d = bytearray(b"PSG\x1a" + bytes(12))
    d += bytes([7, 0xFE, 8, 15])
    for hz in NOTAS:
        p = round(RELOJ_AY / (16 * hz))
        d += bytes([0, p & 255, 1, p >> 8])
        d += bytes([0xFF]) * cuadros_por_nota
    d += bytes([8, 0, 0xFF, 0xFD])
    return bytes(d)


def gd3(campos):
    cuerpo = b"".join(c.encode("utf-16-le") + b"\0\0" for c in campos)
    return b"Gd3 " + struct.pack("<II", 0x100, len(cuerpo)) + cuerpo


def vgm(version, ordenes, muestras, sn=0, ay=0, ymf271=0, etiquetas=None, bucle=None, largo_cabecera=0x40):
    c = bytearray(largo_cabecera)
    c[0:4] = b"Vgm "
    struct.pack_into("<I", c, 0x08, version)
    struct.pack_into("<I", c, 0x0C, sn)
    struct.pack_into("<I", c, 0x18, muestras)
    if largo_cabecera >= 0x68:
        struct.pack_into("<I", c, 0x64, ymf271)
    struct.pack_into("<I", c, 0x34, largo_cabecera - 0x34)
    if largo_cabecera >= 0x78:
        struct.pack_into("<I", c, 0x74, ay)
    if bucle is not None:
        struct.pack_into("<I", c, 0x1C, largo_cabecera + bucle - 0x1C)
    d = bytes(c) + bytes(ordenes)
    if etiquetas:
        d = bytearray(d)
        struct.pack_into("<I", d, 0x14, len(d) - 0x14)
        d = bytes(d) + gd3(etiquetas)
    d = bytearray(d)
    struct.pack_into("<I", d, 0x04, len(d) - 4)
    return bytes(d)


def melodia_sn():
    o = bytearray([0x50, 0x90, 0x50, 0xBF, 0x50, 0xDF, 0x50, 0xFF])
    for hz in NOTAS[::-1]:
        n = round(RELOJ_SN / (32 * hz))
        o += bytes([0x50, 0x80 | (n & 15), 0x50, n >> 4])
        o += bytes([0x61]) + struct.pack("<H", 8820)
    o += bytes([0x50, 0x9F, 0x66])
    return bytes(o), 8820 * len(NOTAS)


def melodia_ay():
    o = bytearray([0xA0, 7, 0xFE, 0xA0, 8, 13])
    intro = len(o)
    for hz in NOTAS[:4]:
        p = round(RELOJ_MSX / (16 * hz))
        o += bytes([0xA0, 0, p & 255, 0xA0, 1, p >> 8])
        o += bytes([0x61]) + struct.pack("<H", 11025)
    o += bytes([0x66])
    return bytes(o), 11025 * 4, intro


def campo(texto):
    return texto.encode("latin-1").ljust(32, b"\0")


def nsf():
    """Dos canciones de NES: un La (440 Hz) y el de la octava de arriba, de
    dos segundos cada una. INIT guarda la nota; PLAY la pone en el pulso 1."""
    c = bytearray(b"NESM\x1a\x01" + bytes([2, 1]))
    c += struct.pack("<HHH", 0x8000, 0x8000, 0x8010)
    c += campo("Juego de Prueba") + campo("Alguien") + campo("<?>")
    c += struct.pack("<H", 16639)
    c = c.ljust(0x80, b"\0")
    codigo = bytearray(0x40)
    # INIT: TAX; LDA tabla,X; STA $00; LDA #0; STA $01; RTS
    codigo[0:11] = bytes([0xAA, 0xBD, 0x30, 0x80, 0x85, 0x00, 0xA9, 0x00, 0x85, 0x01, 0x60])
    # PLAY: LDA $01; BNE fin; INC $01; LDA #$9F; STA $4000; LDA $00;
    #   STA $4002; LDA #$08; STA $4003; fin: RTS
    codigo[0x10:0x26] = bytes([0xA5, 0x01, 0xD0, 0x12, 0xE6, 0x01, 0xA9, 0x9F, 0x8D, 0x00, 0x40, 0xA5, 0x00,
                               0x8D, 0x02, 0x40, 0xA9, 0x08, 0x8D, 0x03, 0x40, 0x60])
    codigo[0x30:0x32] = bytes([253, 126])
    return bytes(c + codigo)


def gbs():
    """Dos canciones de Game Boy, de un cuarto de segundo, por la izquierda.
    Usa un RST y un cambio de banco: la tabla de notas esta en el banco 2."""
    c = bytearray(b"GBS\x01" + bytes([2, 1]))
    c += struct.pack("<HHHH", 0x0400, 0x0440, 0x0460, 0xDFFF) + bytes(2)
    c += campo("Juego de Bolsillo") + campo("Alguien") + campo("<?>")
    k = bytearray(0x8000 - 0x400 + 0x10)
    k[0x08:0x0E] = bytes([0x3E, 0x02, 0xEA, 0x00, 0x20, 0xC9])
    k[0x40:0x56] = bytes([0x5F, 0xCF, 0x16, 0x00, 0x21, 0x00, 0x40, 0x19, 0x19, 0x2A, 0xEA, 0x00, 0xC0, 0x7E,
                          0xEA, 0x01, 0xC0, 0xAF, 0xEA, 0x02, 0xC0, 0xC9])
    k[0x60:0x82] = bytes([0xFA, 0x02, 0xC0, 0xB7, 0xC0, 0x3C, 0xEA, 0x02, 0xC0, 0x3E, 0x10, 0xE0, 0x25, 0x3E, 0x80,
                          0xE0, 0x11, 0x3E, 0xF0, 0xE0, 0x12, 0xFA, 0x00, 0xC0, 0xE0, 0x13, 0xFA, 0x01, 0xC0,
                          0xF6, 0xC0, 0xE0, 0x14, 0xC9])
    t = 0x8000 - 0x400
    k[t:t + 4] = struct.pack("<HH", 1750, 1899)
    return bytes(c + k)


def ym3(cuadros=50):
    """Un La de un segundo en el YM2149 de un Atari ST, en YM3 sin comprimir."""
    p = round(2000000 / (16 * 440))
    columnas = [p & 255, p >> 8, 0, 0, 0, 0, 0, 0xFE, 15, 0, 0, 0, 0, 0xFF]
    return b"YM3!" + b"".join(bytes([v]) * cuadros for v in columnas)


def modulo():
    """Un modulo de Amiga de un patron: una onda cuadrada en bucle tocada con
    periodo 254 (436,4 Hz) en el canal 0, a 3 tics por fila y cortado en la
    fila 15: dura 0,96 s."""
    d = bytearray(b"Cancion de prueba".ljust(20, b"\0"))
    inst = bytearray(30)
    inst[0:4] = b"onda"
    struct.pack_into(">H", inst, 22, 16)
    inst[25] = 64
    struct.pack_into(">H", inst, 28, 16)
    d += inst + bytes(30 * 30)
    d += bytes([1, 127]) + bytes(128) + b"M.K."
    patron = bytearray(64 * 4 * 4)
    patron[0:4] = bytes([0x00, 254, 0x1F, 3])
    patron[(15 * 4 + 1) * 4 + 2] = 0x0D
    d += patron
    d += bytes([100] * 16 + [156] * 16)
    return bytes(d)


def psg_flojo(volumen, segundos):
    """Un tono sostenido a un volumen bajo: para ver que se iguala."""
    p = round(RELOJ_AY / (16 * 440))
    d = bytearray(b"PSG\x1a" + bytes(12))
    d += bytes([7, 0xFE, 8, volumen, 0, p & 255, 1, p >> 8])
    d += bytes([0xFF]) * (50 * segundos)
    d += bytes([8, 0, 0xFF, 0xFD])
    return bytes(d)


def png_liso(ancho, alto, rgb):
    """Un PNG de un solo color, como caratula de prueba."""
    import zlib

    def trozo(nombre, cuerpo):
        return struct.pack(">I", len(cuerpo)) + nombre + cuerpo + struct.pack(">I", zlib.crc32(nombre + cuerpo))

    filas = (b"\x00" + bytes(rgb) * ancho) * alto
    return b"\x89PNG\r\n\x1a\n" + trozo(b"IHDR", struct.pack(">IIBBBBB", ancho, alto, 8, 2, 0, 0, 0)) + trozo(b"IDAT", zlib.compress(filas)) + trozo(b"IEND", b"")


def ahx(hvl=False, canales=4, nota=25, largo_pista=8, lista_nota=1):
    """Un AHX (o un HVL) con una nota larga: un triangulo de cuatro muestras.

    Sirve para medirle el tono: el Amiga toca la onda a 3546895/periodo
    muestras por segundo y el ciclo son cuatro muestras.
    """
    import struct
    d = bytearray()
    d += b"HVL\x01" if hvl else b"THX\x02"
    d += b"\x00\x00"                      # el sitio del nombre, se pone luego
    d += bytes([0, 1])                     # una posicion, multiplicador 1
    if hvl:
        d += bytes([((canales - 4) << 2), 0])
    else:
        d += bytes([0, 0])
    d += bytes([largo_pista, 1, 1, 0])     # largo, pista mas alta, 1 instrumento, 0 subcanciones
    if hvl:
        d += bytes([100, 0])               # ganancia y estereo
    for _ in range(canales):               # la posicion: la pista 1 en el canal 0
        pass
    fila = bytearray()
    for n in range(canales):
        fila += bytes([1 if n == 0 else 0, 0])
    d += fila
    # Las pistas: la 0 vacia y la 1 con la nota en la primera fila.
    for pista in (0, 1):
        for f in range(largo_pista):
            pon = pista == 1 and f == 0
            if hvl:
                if not pon:
                    d += b"\x3f"
                else:
                    d += bytes([nota, 1, 0, 0, 0])
            else:
                d += bytes([(nota << 2) | 0 if pon else 0, 0x10 if pon else 0, 0])
    # El instrumento: volumen entero, un cuadro de ataque y sostenido largo.
    ins = bytearray(22)
    ins[0] = 0x40
    ins[2] = 1
    ins[3] = 0x40
    ins[6] = 60
    ins[12] = 1
    ins[19] = 31
    ins[20] = 1
    ins[21] = 1
    d += ins
    if hvl:
        d += bytes([0, 1, lista_nota, 0, 0])    # la onda 1 (triangulo) y su nota
    else:
        d += bytes([0, lista_nota, 0, 0])
    donde = len(d)
    d[4] = donde >> 8
    d[5] = donde & 0xff
    d += b"Cancion de prueba\0ins\0"
    return bytes(d)


def qsf(tono=0x1000):
    """Un .qsf: el programa del Z80 de una placa Q-Sound y su ROM de muestras.

    El Z80 le manda al chip las ordenes de una voz que toca en bucle una
    onda cuadrada de 32 muestras, asi que suena a 24038/32 Hz por el paso
    que se le ponga.
    """
    import struct, zlib
    # Las ordenes del chip: registro y dato de 16 bits.
    ordenes = [(((0 + 15) & 15) * 8, 0x8001), (1, 0x100), (4, 32), (5, 0x120),
               (6, 0x3fff), (0x80, 0x120), (2, tono), (3, 0x8000)]
    prog = bytearray()
    for reg, val in ordenes:
        prog += bytes([0x3E, (val >> 8) & 0xff, 0x32, 0x00, 0xD0])   # LD A,alto; LD (D000),A
        prog += bytes([0x3E, val & 0xff, 0x32, 0x01, 0xD0])          # LD A,bajo; LD (D001),A
        prog += bytes([0x3E, reg & 0xff, 0x32, 0x02, 0xD0])          # LD A,reg;  LD (D002),A
    prog += b"\x76"                                                  # HALT
    # La ROM de muestras: la onda en 0x10100 (el banco 1 del chip).
    smp = bytearray(0x20000)
    for n in range(32):
        smp[0x10100 + n] = 100 if n < 16 else 0x9C
    res = bytearray()
    for tag, donde, datos in ((b"Z80", 0, bytes(prog)), (b"SMP", 0, bytes(smp))):
        res += tag + struct.pack("<II", donde, len(datos)) + datos
    cuerpo = zlib.compress(b"", 9)
    d = bytearray(b"PSF\x41")
    d += struct.pack("<III", len(res), len(cuerpo), zlib.crc32(cuerpo) & 0xffffffff)
    d += res + cuerpo
    d += b"[TAG]utf8=1\ntitle=Cancion de prueba\ngame=Juego Q-Sound\nlength=0:01\n"
    return bytes(d)


def main():
    if sys.argv[1] == "--volumen":
        destino = Path(sys.argv[2])
        destino.mkdir(parents=True, exist_ok=True)
        (destino / "floja.psg").write_bytes(psg_flojo(5, 8))
        print(f"cancion floja en {destino}")
        return
    if sys.argv[1] == "--caratulas":
        # Dos juegos: uno con su caratula (de un color que no hay en la
        # pantalla de WTune) y otro sin ella.
        destino = Path(sys.argv[2])
        for juego, caratula in (("Juego Dos", None), ("Juego Uno", (255, 0, 255))):
            (destino / juego).mkdir(parents=True, exist_ok=True)
            (destino / juego / "01 Escala.psg").write_bytes(psg())
            if caratula:
                (destino / juego / "Cover.png").write_bytes(png_liso(300, 200, caratula))
        print(f"dos juegos en {destino}")
        return
    if sys.argv[1] == "--modulos":
        destino = Path(sys.argv[2])
        destino.mkdir(parents=True, exist_ok=True)
        (destino / "amiga.mod").write_bytes(modulo())
        (destino / "amiga.ahx").write_bytes(ahx())
        (destino / "amiga.hvl").write_bytes(ahx(hvl=True, canales=6))
        (destino / "capcom.qsf").write_bytes(qsf())
        return
    if sys.argv[1] == "--programas":
        destino = Path(sys.argv[2])
        destino.mkdir(parents=True, exist_ok=True)
        (destino / "01 nes.nsf").write_bytes(nsf())
        (destino / "02 gameboy.gbs").write_bytes(gbs())
        (destino / "03 atari.ym").write_bytes(ym3())
        print(f"canciones de prueba en {destino}")
        return
    destino = Path(sys.argv[1])
    destino.mkdir(parents=True, exist_ok=True)
    (destino / "01 Escala.psg").write_bytes(psg())
    o, n = melodia_sn()
    (destino / "02 bajada.vgm").write_bytes(
        vgm(0x150, o, n, sn=RELOJ_SN, etiquetas=["Bajada", "", "Juego de Prueba", "", "Sega Master System", "", "Año Ñu", "", "1990", "wtune", ""])
    )
    o, n, intro = melodia_ay()
    (destino / "03 msx.vgz").write_bytes(gzip.compress(vgm(0x151, o, n, ay=RELOJ_MSX, bucle=intro, largo_cabecera=0x80,
                                                         etiquetas=["Vuelta", "", "Otro Juego", "", "MSX", "", "", "", "", "", ""])))
    (destino / "04 megadrive.vgm").write_bytes(vgm(0x151, [0x66], 0, ymf271=16934400, largo_cabecera=0x80))
    (destino / "05 roto.vgm").write_bytes(b"Vgm \x00\x01")
    (destino / "caratula.png").write_bytes(b"esto no es musica")
    print(f"canciones de prueba en {destino}")


if __name__ == "__main__":
    main()
