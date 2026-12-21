# Opcional. Regenera la fuente del reproductor con Pillow y DejaVu Sans.
from PIL import Image,ImageDraw,ImageFont
from pathlib import Path
with (Path(__file__).resolve().parents[1]/'crates/wtune/src/letras.bin').open('wb') as out:
    for size,bold in [(10,False),(11,True),(18,True)]:
        font=ImageFont.truetype('DejaVuSans'+('-Bold' if bold else '')+'.ttf',size,layout_engine=ImageFont.Layout.BASIC)
        for n in range(32,256):
            im=Image.new('L',(24,24))
            ImageDraw.Draw(im).text((0,0),chr(n),font=font,fill=255)
            out.write(bytes([round(font.getlength(chr(n)))])+im.tobytes())

# Texto a resolución de salida. Los dos últimos estilos son las filas de la cola.
with (Path(__file__).resolve().parents[1]/'crates/wtune/src/letras_hd.bin').open('wb') as out:
    for size,bold in [(20,False),(22,True),(36,True),(24,False),(24,True)]:
        font=ImageFont.truetype('DejaVuSans'+('-Bold' if bold else '')+'.ttf',size,layout_engine=ImageFont.Layout.BASIC)
        for n in range(32,256):
            im=Image.new('L',(48,48))
            ImageDraw.Draw(im).text((0,0),chr(n),font=font,fill=255)
            out.write(bytes([round(font.getlength(chr(n)))])+im.tobytes())
