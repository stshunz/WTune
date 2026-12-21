"""Generate a small coverage atlas for native Classic HD labels."""
from PIL import Image,ImageFont,ImageDraw
from pathlib import Path
with (Path(__file__).resolve().parents[1]/'crates/wtune/src/classic.bin').open('wb') as out:
    for size in (8,12,14,16,18,21,24,28):
        font=ImageFont.truetype('DejaVuSansCondensed-Bold.ttf',size,layout_engine=ImageFont.Layout.BASIC)
        for n in range(32,256):
            im=Image.new('L',(32,32))
            ImageDraw.Draw(im).text((0,0),chr(n),font=font,fill=255)
            out.write(bytes([round(font.getlength(chr(n)))])+im.tobytes())
