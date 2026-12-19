"""Generate a small original IOP program that programs SPU2 voice 0."""
import struct
import zlib

def filesystem():
    code = [0x3c08bf90]
    def reg(addr, value):
        code.extend([0x34090000 | value, 0xa5090000 | addr])
    reg(0x19a,0xc000)
    reg(0x1a8,0)
    reg(0x1aa,0x4000)
    for word in [0x0403]+[0x3333]*7+[0x0303]+[0xdddd]*7:
        reg(0x1ac,word)
    for addr,val in [(0x188,1),(0x190,1),(0x1c0,0),(0x1c2,0x4000),(0,0x3fff),
                     (2,0x3fff),(4,0x500),(6,0xf),(8,0),(0x1a0,1)]:
        reg(addr,val)
    code.extend([0x1000ffff,0])
    payload=struct.pack('<%dI'%len(code),*code)
    elf=bytearray(132)
    elf[:7]=b'\x7fELF\1\1\1'
    struct.pack_into('<HHI',elf,16,0xff80,8,1)
    struct.pack_into('<I',elf,32,52)
    struct.pack_into('<6H',elf,40,52,32,0,40,2,0)
    struct.pack_into('<6I',elf,92,0,1,6,0,132,len(payload))
    elf.extend(payload)
    blob=zlib.compress(elf)
    return struct.pack('<I36s4I',1,b'psf2.irx',52,len(elf),1024,len(blob))+blob

def psf(fs,tags=''):
    return struct.pack('<4sIII',b'PSF\2',len(fs),0,0)+fs+b'[TAG]title=WTune SPU2\nlength=0:02\nfade=0\n'+tags.encode()
