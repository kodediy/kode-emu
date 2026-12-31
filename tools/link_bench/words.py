"""Makes main/words.h: what the bench writes on the glass, one bit a pixel."""
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont
F = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"
LABELS = ["65.000   |   16,7 millones\n¿Ves mejor la derecha?\nBotón de arriba: seguir",
          "24 bits a 480 Mbps\n¿Tiembla alguna línea?\nBotón de arriba: seguir",
          "24 bits a 500 Mbps\n¿Tiembla alguna línea?\nBotón de arriba: seguir",
          "16 bits a 480 Mbps\n¿Tiembla alguna línea?\nBotón de arriba: seguir",
          "Prueba sola, unos 3 minutos\nNo hay que mirar ni tocar nada\nTe avisa cuando te toque",
          "En movimiento, 16,7 millones\n¿Va suave y sin cortes?\nBotón de arriba: seguir"]
PAGE = ("Kode Dot. Las palabras de esta página tienen que estar quietas. Si una línea se mueve, aunque sea "
        "unos píxeles, la pantalla está leyendo mal el cable. " * 9).split()
def bits(im):
    w, h = im.size
    p = im.load()
    return [sum((p[x + i, y] > 0) << i for i in range(8) if x + i < w) for y in range(h) for x in range(0, w, 8)]
out = ["/* Made by words.py. */", "#define LABEL_H 84"]
rows = []
for t in LABELS:
    im = Image.new("1", (410, 84)); ImageDraw.Draw(im).multiline_text((205, 42), t, 1, ImageFont.truetype(F, 19), anchor="mm", align="center", spacing=5); rows.append(bits(im))
out.append("static const unsigned char LABEL[][52 * 84] = {" + ",\n".join("{" + ",".join(map(str, r)) + "}" for r in rows) + "};")
im = Image.new("1", (410, 502)); d = ImageDraw.Draw(im); f = ImageFont.truetype(F, 17); line, y = "", 100
for w in PAGE:
    if d.textlength(line + w, f) > 350: d.text((30, y), line, 1, f); line, y = "", y + 24
    if y > 460: break
    line += w + " "
out.append("static const unsigned char PAGE[52 * 502] = {" + ",".join(map(str, bits(im))) + "};")
Path(__file__).with_name("main").joinpath("words.h").write_text("\n".join(out) + "\n")
