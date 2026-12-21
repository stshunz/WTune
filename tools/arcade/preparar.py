"""Prepara una copia temporal solo a partir de archivos de la revisión verificada."""
import hashlib,sys
from pathlib import Path
src,dst=map(Path,sys.argv[1:])
here=Path(__file__).parent
for line in (here/'libvgm.sha256').read_text().splitlines():
    digest,name=line.split('  ',1)
    data=(src/name).read_bytes()
    if hashlib.sha256(data).hexdigest()!=digest:
        sys.exit(f'Revisión incorrecta de libvgm en {name}')
    path=dst/name
    path.parent.mkdir(parents=True,exist_ok=True)
    path.write_bytes(data)
# Cambios locales de WTune. No se modifica la copia del usuario.
(dst/'emu/cores/es5506.c').write_bytes((here/'es5506.c').read_bytes())
def edit(file,changes):
    p=dst/'player'/file
    lines=p.read_text().splitlines(keepends=True)
    for n,change in changes.items():
        lines[n-1]=change(lines[n-1])
    p.write_text(''.join(lines))
edit('vgmplayer.hpp',{234:lambda line:' UINT16 wtWait[2]; void Cmd_WaitOverride();\n'+line})
edit('vgmplayer.cpp',{
    1016:lambda line:' wtWait[0]=735; wtWait[1]=882;\n'+line,
    1321:lambda line:line.replace('= devCfg.clock * 224 / 180;', '= (UINT32)((UINT64)devCfg.clock * 224 / 180);'),
    1374:lambda line:' devCfg.clock=(UINT32)((UINT64)devCfg.clock*72 / (_hdrBuffer[0xd6] ? _hdrBuffer[0xd6] : 72));\n',
    1387:lambda line:' devCfg.flags=(_hdrBuffer[0xd5]&15)|((hdrClock>>24)&128);\n'})
edit('vgmplayer_cmdhandler.cpp',{
    123:lambda line:' {0xFF,4,&VGMPlayer::Cmd_WaitOverride},\n',
    620:lambda line:'void VGMPlayer::Cmd_WaitOverride(){if(fData[1]==98 || fData[1]==99) wtWait[fData[1]-98]=ReadLE16(fData+2);}\n'+line,
    622:lambda line:' _fileTick+=wtWait[0];\n',
    628:lambda line:line.replace('882;', 'wtWait[1];')})
