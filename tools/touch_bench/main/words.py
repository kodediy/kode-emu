#!/usr/bin/env python3
"""Draws words.h, what the bench writes on the glass: `python words.py`. Needs Pillow and the Inter font."""
import pathlib

from PIL import Image, ImageDraw, ImageFont

FONT = "/usr/share/fonts/opentype/inter/Inter-Bold.otf"
STEPS = [
    ("Da 6 toques", "Primero muy cortos y luego más largos"),
    ("Desliza a la\nderecha", "El primero muy corto y cada vez más largo"),
    ("Desliza a la\nizquierda", "El primero muy corto y cada vez más largo"),
    ("Desliza hacia\narriba", "El primero muy corto y cada vez más largo"),
    ("Desliza hacia\nabajo", "El primero muy corto y cada vez más largo"),
    ("Da 6 toques\ndobles", "Primero rápidos y luego más lentos"),
    ("Deja el dedo\nquieto 3 s", "Y luego levántalo"),
    ("Pon dos dedos\na la vez", "Quietos, luego separándolos y moviéndolos"),
    ("No toques\nla pantalla", "Unos segundos, hasta que se duerma"),
    ("Desliza hacia\narriba", "Una vez, para despertarlo"),
    ("¡Listo,\ngracias!", "El Kode Dot se reinicia solo"),
]


def text(words, size):
    font = ImageFont.truetype(FONT, size)
    box = ImageDraw.Draw(Image.new("L", (1, 1))).multiline_textbbox((0, 0), words, font, align="center", spacing=6)
    im = Image.new("L", (int(box[2] - box[0]) + 2, int(box[3] - box[1]) + 2))
    ImageDraw.Draw(im).multiline_text((1 - box[0], 1 - box[1]), words, 255, font, align="center", spacing=6)
    assert im.width <= 390, (words, im.width)
    return im


def picture(draw):
    im = Image.new("L", (480, 480))
    draw(ImageDraw.Draw(im))
    return im.resize((120, 120), Image.LANCZOS)


def dots(*at, r=90, ring=False):
    def draw(d):
        for x, y in at:
            if ring:
                d.ellipse((x - 200, y - 200, x + 200, y + 200), outline=255, width=30)
            d.ellipse((x - r, y - r, x + r, y + r), fill=255)
    return picture(draw)


arrow = picture(lambda d: (d.rectangle((20, 190, 290, 290), fill=255), d.polygon([(260, 60), (460, 240), (260, 420)], fill=255)))
blank = Image.new("L", (4, 4))
pictures = [dots((240, 240)), arrow, arrow.rotate(180), arrow.rotate(90), arrow.rotate(-90), dots((130, 240), (350, 240)),
            dots((240, 240), ring=True), dots((130, 330), (350, 150)), blank, arrow.rotate(90), blank]

out = ["/* Drawn by words.py. Two bits a pixel, the first on top. */", "#pragma once", "#include <stdint.h>",
       "typedef struct { int w, h; const uint8_t *bits; } picture_t;"]


def put(images, name):
    table = []
    for i, im in enumerate(images):
        px = [v >> 6 for v in im.tobytes()]
        px += [0] * (-len(px) % 4)
        data = [px[k] << 6 | px[k + 1] << 4 | px[k + 2] << 2 | px[k + 3] for k in range(0, len(px), 4)]
        out.append(f"static const uint8_t {name}_{i}[] = {{{','.join(map(str, data))}}};")
        table.append(f"{{{im.width}, {im.height}, {name}_{i}}}")
    out.append(f"static const picture_t {name.upper()}[] = {{{', '.join(table)}}};")


put([text(t, 46) for t, _ in STEPS], "title")
put([text(t, 18) for _, t in STEPS], "detail")
put(pictures, "icon")
put([text(f"Paso {i + 1} de 8", 26) for i in range(8)], "step")
put([text(str(i), 110) for i in range(10)], "digit")
put([text(t, s) for t, s in [("quedan", 24), ("¡Hecho!", 44), ("Ahora", 44), ("Botón de arriba: saltar", 18)]], "word")
pathlib.Path(__file__).with_name("words.h").write_text("\n".join(out) + "\n")
