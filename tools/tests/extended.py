"""Integration tests with original synthetic audio. No game data required."""
import gzip
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import wave
from ps2tone import filesystem, psf

binary=Path(sys.argv[1] if len(sys.argv)>1 else 'target/release/wtune').resolve()

def vgm(offset,clock,commands,frames=44100):
    d=bytearray(256)
    d[:4]=b'Vgm '
    d+=commands+b'\x66'
    for i,val in [(8,0x172),(4,len(d)-4),(52,204),(24,frames),(offset,clock)]:
        struct.pack_into('<I',d,i,val)
    return d

def block(kind,body):
    return bytes([103,102,kind])+struct.pack('<I',len(body))+body

def dro():
    regs=[(0x20,1),(0x23,1),(0x40,0x10),(0x43,0),(0x60,0xf0),(0x63,0xf0),
          (0x80,0x77),(0x83,0x77),(0xa0,0x98),(0xb0,0x31)]
    header=struct.pack('<8sHHII6B',b'DBRAWOPL',2,0,len(regs)+4,1000,0,0,0,0x7e,0x7f,len(regs))
    return header+bytes(r for r,v in regs)+b''.join(bytes([i,v]) for i,(r,v) in enumerate(regs))+bytes([0x7e,249])*4

def ads(codec,channels):
    data=(bytes([3,0])+b'\x33'*14)*128*channels
    return struct.pack('<4s7I4sI',b'SShd',24,codec,44100,channels,16,0,0,b'SSbd',len(data))+data

def play(name,data,signal=True):
    path=root/name
    path.write_bytes(data)
    wav=root/(name+'.wav')
    subprocess.run([binary,'--wav',wav,'--seconds','2',path],cwd=root,check=True,timeout=15)
    with wave.open(str(wav)) as reader:
        assert reader.getframerate()==44100 and reader.getnchannels()==2
        pcm=reader.readframes(reader.getnframes())
    print(name,len(pcm)//4,max(pcm or b'0'))
    assert len(pcm)>0 and (not signal or any(pcm)),name
    return pcm

with tempfile.TemporaryDirectory() as tmp:
    root=Path(tmp)
    song=psf(filesystem())
    expected=play('tone.psf2',song)
    assert len(expected)==44100*2*4 and any(expected[-44100:])
    (root/'lib.psf2lib').write_bytes(song)
    mini=psf(b'', '_lib=lib.psf2lib\n')
    assert play('small.minipsf2',mini)==expected
    (root/'lib.psf2lib').unlink()
    proc=subprocess.run([binary,'--wav','error.wav','small.minipsf2'],capture_output=True,cwd=root,timeout=10)
    assert proc.returncode and b"lib.psf2lib" in proc.stdout+proc.stderr
    play('tone.ss2',ads(16,1))
    play('tone.ads',ads(1,2))
    play('tone.dro',dro())
    wait=bytes.fromhex('61 44 ac')
    rom=(b'\x20'*32+b'\x60'*32)*512
    data=block(0x94,struct.pack('<II',len(rom),0)+rom)
    cmds=b''.join(bytes([0x41,k,v]) for k,v in [(16,180),(17,180),(0,0xf0),(1,1),(5,0)])
    konami=vgm(0xe8,3579545,data+cmds+wait)
    assert play('k007232.vgm',konami)==play('k007232.vgz',gzip.compress(konami))
    play('msm5205.vgm',vgm(0xf0,384000,bytes.fromhex('32 00')+bytes.fromhex('32 17 7a 32 1f 7a')*2000,44000))
    note=bytes.fromhex('50 85 50 11 50 90')
    override=vgm(12,3579545,note+bytes.fromhex('64 62 44 ac 62'))
    assert len(play('wait.vgm',override))==176400
    for pos in [0x60,0x64,0xb8,0xc4,0xc8,0xcc,0xe4,0xe8,0xec,0xf0,0xf4,0xf8,0xfc]:
        play(f'init-{pos:x}.vgm',vgm(pos,3579545,wait),False)
    # Feed the YM2612 DAC from a VGM data bank, with both launch opcodes.
    bank=(b'\x30'*20+b'\xd0'*20)*200
    setup=bytes.fromhex('52 2b 80 53 b6 c0 90 00 02 00 2a 91 00 00 01 00 92 00 40 1f 00 00')
    short=bytes.fromhex('95 00 00 00 00')
    long=bytes.fromhex('93 00 00 00 00 00 01')+struct.pack('<I',len(bank))
    def dac(start):
        return vgm(0x2c,7670454,block(0,bank)+setup+start+wait+bytes.fromhex('94 00'))
    assert play('stream95.vgm',dac(short))==play('stream93.vgm',dac(long))
    twin=vgm(0x30,3579545|0x40000000,note+wait)
    struct.pack_into('<I',twin,12,3579545)
    play('dual.vgm',twin)
    opm=[(0x20,0xc7),(0x28,0x4a),(0x40,1),(0x48,1),(0x50,1),(0x58,1),
         (0x80,31),(0x88,31),(0x90,31),(0x98,31),(0xf8,15),(8,120)]
    def only(op,clock):
        return vgm(0x30,clock,b''.join(bytes([op,k,v]) for k,v in opm)+wait)
    assert play('opm1.vgm',only(0x54,3579545))==play('opm2.vgm',only(0xa4,3579545|0x40000000))
