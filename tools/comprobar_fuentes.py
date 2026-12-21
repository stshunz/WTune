"""Inspección de contenido de la entrega de fuentes. No interpreta licencias."""
import json
import re
import subprocess
import sys
import zipfile
from pathlib import Path
root=Path(__file__).resolve().parents[1]
def inspect(files):
    required={'LICENSE','README.md','NOTICE.md','docs/TERCEROS.md','engines/sources.lock',
              'LICENSES/engines/LakeSnes-MIT.txt','LICENSES/engines/Play-BSD.txt',
              'engines/quattro/COPYING','engines/furnace/LICENSE','tools/tests/formats202.py'}
    required.update({'docs/AUDITORIA.md','docs/debian-sources.json','LICENSES/engines/wsr-copyright','LICENSES/engines/WSR-Kodi-GPL-2.md'})
    seen=set()
    rejected=[]
    for name,data in files:
        p=Path(name)
        if name in seen or not p.parts or p.as_posix()!=name or '\\' in name:
            raise SystemExit(f'Ruta no válida o duplicada: {name}')
        seen.add(name)
        if name=='docs/debian-sources.json':
            db=json.loads(data)
            if len(db)!=34: rejected.append(name)
            for lib,info in db.items():
                required.add(info['notice'])
                if not info['sources'] or not re.fullmatch('[a-f0-9]{64}',info['sha256']):
                    rejected.append(lib)
        if (p.is_absolute() or '..' in p.parts or p.parts[0] in ('dist','target','native','Local','.git')
            or re.search(r'\.so(?:\.\d+)+$',name.lower())
            or p.suffix.lower() in ('.appimage','.rom','.so','.exe','.dll','.zip','.vgz','.vgm','.psf2lib','.snsflib','.xz','.tgz')
            or p.name in ('wt-engine','wt-arcade','WTune-Motor-Local.sh')
            or data.startswith((b'\x7fELF',b'MZ\x90\0'))):
            rejected.append(name)
        if name=='engines/sources.lock':
            ids=set()
            for row in data.decode().splitlines():
                key,digest,url=row.split()
                if (key in ids or not re.fullmatch('[a-zA-Z0-9._-]+',key)
                    or not re.fullmatch('[a-f0-9]{64}',digest)
                    or not re.fullmatch(r'https://codeload.github.com/[^/]+/[^/]+/tar.gz/([0-9a-f]{40}|refs/tags/[0-9.v]+)',url)):
                    rejected.append(key)
                ids.add(key)
            if len(ids)!=16:rejected.append('sources.lock')
    required-=seen
    if rejected or required:raise SystemExit(f'Excluidos detectados {rejected}, faltan {sorted(required)}')
    print('Control del paquete de fuentes superado')
if len(sys.argv)>1:
    with zipfile.ZipFile(sys.argv[1]) as z:
        if z.testzip():raise SystemExit('ZIP dañado')
        for entry in z.infolist():
            if not entry.filename.startswith('WTune/') or '..' in Path(entry.filename).parts or (entry.external_attr>>16)&0o170000==0o120000:
                raise SystemExit(f'Entrada no permitida: {entry.filename}')
        inspect((n.split('/',1)[1],z.read(n)) for n in z.namelist() if not n.endswith('/'))
else:
    paths=subprocess.check_output(['git','ls-files','-z'],cwd=root).decode().split('\0')
    inspect((n,(root/n).read_bytes()) for n in paths if n)
