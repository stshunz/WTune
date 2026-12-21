"""Crea una lista de pruebas para copiar en la Deck. Ejecutar con una ruta nueva."""
import sys
from pathlib import Path
from formats202 import make

folder=Path(sys.argv[1])
folder.mkdir(parents=True,exist_ok=False)
make(folder)
tracks=['tone.psf2','mini.minipsf2','tone.snsf','mini.minisnsf','test.fur','test.ftm',
        'basic.dnm','basic.eft','namco.ini','board.qpi','Bridge.lst','Hoot.xml']
(folder/'Probar las 12.m3u8').write_text('#EXTM3U\n'+'\n'.join(tracks)+'\n')
(folder/'LEEME.txt').write_text("""WTune · 12 pruebas sintéticas

Descomprime el ZIP y abre Probar las 12.m3u8 con WTune. Baja primero el volumen.
Conserva todos los ficheros juntos. Algunas señales son continuas, pasa a la siguiente con R1.
Las pistas 1 y 2 deben coincidir entre sí. También la 3 y la 4.
Las pistas 5 a 8 prueban el importador de trackers con una melodía NES.
Las pistas 9 a 12 deben producir el mismo sonido FM. test.rom contiene datos sintéticos
generados para la prueba. No necesitas ROM ni música de juegos.

Para probar la conversión, usa el botón derecho o B sobre una pista.
Las pruebas verifican la apertura y la salida de audio. No cubren todas las variantes.
""")
(folder/'test.dmf').unlink()
