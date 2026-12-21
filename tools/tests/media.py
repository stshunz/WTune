"""Generate local test signals. No user recordings needed."""
import array, subprocess as sp, tempfile, wave, sys
from pathlib import Path
player=Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory() as td:
    d=Path(td)
    def run(*cmd):
        return sp.check_output(cmd,cwd=d,timeout=30)
    def tone(name,codec):
        run('ffmpeg','-v','error','-f','lavfi','-i','sine=frequency=440:sample_rate=48000:duration=2',
            '-map_metadata','-1','-c:a',codec,name)
    def decode(name):
        run(player,'--wav',name+'.wav',name)
        with wave.open(str(d/(name+'.wav'))) as w:
            assert w.getframerate()==44100 and w.getnchannels()==2
            s=array.array('h',w.readframes(w.getnframes()))
            assert 1.99<=len(s)/88200<=2.1 and max(s)>1000,name
            return s
    tone('base.mp3','libmp3lame')
    raw=(d/'base.mp3').read_bytes()
    if raw.startswith(b'ID3'):
        n=0
        for b in raw[6:10]:n=n*128+b
        raw=raw[n+10:]
    (d/'empty.mp3').write_bytes(b'ID3\x03'+bytes(6)+raw)
    (d/'clean.mp3').write_bytes(raw)
    assert decode('empty.mp3')==decode('clean.mp3')
    for name,codec in [('AAC.M4A','aac'),('lossless.m4a','alac'),('stream.aac','aac')]:
        tone(name,codec)
        decode(name)
    (d/'bad.m4a').write_bytes(b'bad data')
    bad=sp.run([player,'--info','bad.m4a'],cwd=d,capture_output=True,timeout=10)
    assert bad.returncode==1 and b'cannot be played' in bad.stdout
    print('MP3 ID3, M4A AAC/ALAC, ADTS and invalid input OK')
