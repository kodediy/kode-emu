#!/usr/bin/env python3
"""Draws words.h, what the bench writes on the glass: `python words.py`. Needs Pillow and the Inter font."""
import math
import pathlib

from PIL import Image, ImageDraw, ImageFont

FONT = "/usr/share/fonts/opentype/inter/Inter-Bold.otf"
STEPS = [
    ("Espera un\nmomento", "La pantalla se pondrá blanca al final"),
    ("Pulsa 5 teclas\ndel mando", "A un palmo, hacia el borde derecho"),
    ("Deja una tecla\npulsada 3 s", "A un palmo, y luego suéltala"),
    ("Pulsa 5 teclas\na 4 metros", "Apuntando al borde derecho del Kode"),
    ("Pon una luz\nfuerte al lado", "Que dé de cerca en el borde derecho"),
    ("No toques\nel mando", "Unos segundos, con la luz puesta"),
    ("Pulsa 5 teclas\ncon esa luz", "A un palmo, hacia el borde derecho"),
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


def remote(waves):
    """A remote control, and its light going right."""
    def draw(d):
        d.rounded_rectangle((40, 40, 220, 440), 50, fill=255)
        for x in (95, 165):
            for y in (110, 190, 270, 350):
                d.ellipse((x - 22, y - 22, x + 22, y + 22), fill=0)
        for i in range(waves):
            r = 80 + 80 * i
            d.arc((220 - r, 240 - r, 220 + r, 240 + r), -40, 40, fill=255, width=34)
    return picture(draw)


def lamp(d):
    d.ellipse((150, 150, 330, 330), fill=255)
    for i in range(8):
        a = math.pi * i / 4
        d.line([(240 + r * math.cos(a), 240 + r * math.sin(a)) for r in (130, 220)], fill=255, width=34)


blank = Image.new("L", (4, 4))
pictures = [blank, remote(2), remote(3), remote(3), picture(lamp), picture(lamp), remote(2), blank]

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
put([text(t, 19) for _, t in STEPS], "detail")
put(pictures, "icon")
put([text(f"Paso {i + 1} de 5", 26) for i in range(5)], "step")
put([text(str(i), 110) for i in range(6)], "digit")
put([text(t, s) for t, s in [("quedan", 24), ("¡Hecho!", 44), ("Ahora", 44), ("Botón de arriba: saltar", 18), ("Pulsa el botón de arriba", 26)]], "word")
pathlib.Path(__file__).with_name("words.h").write_text("\n".join(out) + "\n")
