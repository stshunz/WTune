import gzip
import struct
import tempfile
import unittest
from pathlib import Path
from tools.auditar_vgm import inspect, read, CHIPS, OFFSETS, PENDING, EXTENDED


def fixture(*offsets, commands=b"\x66"):
    d = bytearray(256)
    d[:4] = b"Vgm "
    for off, value in [(8, 0x172), (0x34, 256-0x34)] + [(o, 4000000) for o in offsets]:
        struct.pack_into("<I", d, off, value)
    return d + commands


class Audit(unittest.TestCase):
    def test_table(self):
        self.assertEqual((len(CHIPS), len(OFFSETS), len(PENDING)), (48, 48, 0))
        for pos, chip in zip(OFFSETS, CHIPS):
            self.assertEqual(inspect(fixture(pos)), ([chip], [chip] if chip in PENDING else [], ["libvgm experimental " + chip] if chip in EXTENDED else []))

    def test_mixed(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "mixto.vgz"
            p.write_bytes(gzip.compress(fixture(0x30, 0xe8)))
            self.assertEqual(read(p), (["YM2151", "K007232"], [], ["libvgm experimental K007232"]))

    def test_commands(self):
        block = bytes.fromhex("67 66 00 04 00 00 00 90 68 64 66")
        self.assertEqual(inspect(fixture(12, commands=block+b"\x66"))[2], [])
        seq = b"\x90" + bytes(4) + b"\x68\x66" + bytes(10) + b"\x66"
        self.assertEqual(inspect(fixture(12, commands=seq))[2], ["copia PCM", "stream DAC"])

    def test_extra(self):
        d = fixture(12, 0xe8)
        d[0xbc] = 4
        self.assertEqual(inspect(d)[0], ["SN76489"])

    def test_truncated(self):
        for d in (b"", fixture(commands=b"\x67"), fixture(commands=b"\x90")):
            with self.assertRaises(ValueError):
                inspect(d)
