#!/usr/bin/env python3
"""Draws words.h, what the test writes on the glass: `python words.py`. Needs Pillow and the Inter font."""
import pathlib

from PIL import Image, ImageDraw, ImageFont

FONT = "/usr/share/fonts/opentype/inter/Inter-Bold.otf"
WORDS = [("LOADING", "Cargando…", 38), ("TITLE", "Ecualizador", 24), ("WAY", "Ninguno", 38), ("", "El del chip", 38),
         ("", "Por software", 38), ("PIECE", "Voz", 30), ("", "Música", 30), ("", "Sonidos de interfaz", 30),
         ("HINT", "Botón de arriba: cambia el ecualizador", 18), ("", "Cruceta, derecha: cambia lo que suena", 18),
         ("", "Cruceta, arriba y abajo: el volumen", 18),
         ("LOUD_WAY", "Ninguno", 34), ("", "Software", 34), ("", "Software y limitador", 34)] + [
             # As kode-sdk counts it: half a dB each.
             ("" if i else "VOLUME", f"Volumen {100 - 6 * i}", 26) for i in range(7)]

out = ["// Drawn by words.py. Two bits a pixel, the first on top.", "#pragma once", "#include <stdint.h>",
       "typedef struct { int w, h; const uint8_t *bits; } picture_t;"]
table, names = [], []
for i, (name, words, size) in enumerate(WORDS):
    font = ImageFont.truetype(FONT, size)
    # As tall as any word of its size, so that they line up.
    top, bottom = font.getbbox("ÁÚgj")[1] - 1, font.getbbox("ÁÚgj")[3] + 1
    box = font.getbbox(words)
    im = Image.new("L", (box[2] - box[0] + 2, bottom - top))
    ImageDraw.Draw(im).text((1 - box[0], -top), words, 255, font)
    assert im.width <= 390, (words, im.width)
    px = [v >> 6 for v in im.tobytes()]
    px += [0] * (-len(px) % 4)
    data = [px[k] << 6 | px[k + 1] << 4 | px[k + 2] << 2 | px[k + 3] for k in range(0, len(px), 4)]
    out.append(f"static const uint8_t word_{i}[] = {{{','.join(map(str, data))}}};")
    table.append(f"{{{im.width}, {im.height}, word_{i}}}")
    if name:
        names.append(f"{name} = {i}")
out.append(f"static const picture_t WORD[] = {{{', '.join(table)}}};")
out.append(f"enum {{ {', '.join(names)} }};")
pathlib.Path(__file__).with_name("words.h").write_text("\n".join(out) + "\n")
