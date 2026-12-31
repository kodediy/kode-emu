"""Makes main/words.h: what the bench writes on the glass, one bit a pixel."""
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont
F = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"
LABELS = ["16 bits   |   24 bits", "Moving, 24 bits", "Text, 24 bits at 480", "Text, 24 bits at 500", "Text, 16 bits at 480"]
PAGE = ("About. Kode Dot. The words of this page have to stand still. If a line of them moves, even a few pixels, "
        "the panel is misreading the link. " * 9).split()
def bits(im):
    w, h = im.size
    p = im.load()
    return [sum((p[x + i, y] > 0) << i for i in range(8) if x + i < w) for y in range(h) for x in range(0, w, 8)]
out = ["/* Made by words.py. */", "#define LABEL_H 36"]
rows = []
for t in LABELS:
    im = Image.new("1", (410, 36)); ImageDraw.Draw(im).text((205, 18), t, 1, ImageFont.truetype(F, 22), anchor="mm"); rows.append(bits(im))
out.append("static const unsigned char LABEL[][52 * 36] = {" + ",\n".join("{" + ",".join(map(str, r)) + "}" for r in rows) + "};")
im = Image.new("1", (410, 502)); d = ImageDraw.Draw(im); f = ImageFont.truetype(F, 17); line, y = "", 60
for w in PAGE:
    if d.textlength(line + w, f) > 350: d.text((30, y), line, 1, f); line, y = "", y + 24
    if y > 460: break
    line += w + " "
out.append("static const unsigned char PAGE[52 * 502] = {" + ",".join(map(str, bits(im))) + "};")
Path(__file__).with_name("main").joinpath("words.h").write_text("\n".join(out) + "\n")
