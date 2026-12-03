# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

"""Pixel-art 'HELLO my name is' badge mock. Draws at native pixel size, then upscales nearest-neighbour."""
import sys
from PIL import Image, ImageDraw, ImageFont

PS2P = "/usr/share/fonts/TTF/PressStart2P.ttf"
SPLEEN = "/usr/share/fonts/spleen/spleen-8x16.otf"

RED = (204, 51, 43)
RED_DARK = (150, 30, 26)
WHITE = (250, 247, 240)
INK = (28, 30, 58)
SHADOW = (60, 50, 50)
BG = (38, 40, 52)

W, H = 144, 84
SCALE = 6


def text_w(draw, s, font):
    l, t, r, b = draw.textbbox((0, 0), s, font=font)
    return r - l


def badge(name, accent=None):
    img = Image.new("RGB", (W, H), BG)
    d = ImageDraw.Draw(img)
    d.fontmode = "1"  # no antialiasing: hard pixels
    x0, y0, x1, y1 = 6, 6, W - 7, H - 9
    # drop shadow
    d.rounded_rectangle((x0 + 2, y0 + 3, x1 + 2, y1 + 3), radius=6, fill=SHADOW)
    # body
    d.rounded_rectangle((x0, y0, x1, y1), radius=6, fill=RED)
    d.rectangle((x0 + 4, y0 + 30, x1 - 4, y1 - 6), fill=WHITE)
    d.line((x0 + 4, y1 - 6, x1 - 4, y1 - 6), fill=RED_DARK)
    # HELLO
    big = ImageFont.truetype(PS2P, 16)
    s = "HELLO"
    d.text(((W - text_w(d, s, big)) // 2, y0 + 4), s, font=big, fill=WHITE)
    small = ImageFont.truetype(PS2P, 8)
    s = "my name is"
    d.text(((W - text_w(d, s, small)) // 2, y0 + 21), s, font=small, fill=WHITE)
    # the name: a bitmap face at its native 8x16, scaled by whole pixels only
    f = ImageFont.truetype(SPLEEN, 16)
    l, t, r, b = d.textbbox((0, 0), name, font=f)
    layer = Image.new("RGBA", (r - l, b - t), (0, 0, 0, 0))
    ImageDraw.Draw(layer).text((-l, -t), name, font=f, fill=INK + (255,))
    avail = x1 - x0 - 14
    k = 2 if layer.width * 2 <= avail else 1
    layer = layer.resize((layer.width * k, layer.height * k), Image.NEAREST)
    strip_mid = (y0 + 30 + y1 - 6) // 2
    img.paste(layer, ((W - layer.width) // 2, strip_mid - layer.height // 2), layer)
    if accent:  # an optional prop pixel-drawn in the strip corner
        accent(d, x1 - 12, y0 + 6)
    return img.resize((W * SCALE, H * SCALE), Image.NEAREST)


def star(d, x, y):
    o = (232, 132, 82)
    rows = ["...#...", ".#.#.#.", "..###..", "#######", "..###..", ".#.#.#.", "...#..."]
    for dy, row in enumerate(rows):
        for dx, ch in enumerate(row):
            if ch == "#":
                d.point((x + dx - 2, y + dy), fill=o)


def sheet(names, out):
    tiles = [badge(n, star if n == "Claudia" else None) for n in names]
    tw, th = tiles[0].size
    cols = 2
    rows = (len(tiles) + cols - 1) // cols
    pad = 12
    s = Image.new("RGB", (cols * tw + (cols + 1) * pad, rows * th + (rows + 1) * pad), (20, 20, 26))
    for i, t in enumerate(tiles):
        r, c = divmod(i, cols)
        s.paste(t, (pad + c * (tw + pad), pad + r * (th + pad)))
    s.save(out)


if __name__ == "__main__":
    sheet(["Chaucer", "Debussy", "Monet", "Claudia"], sys.argv[1])
