# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-FileCopyrightText: Anthropic PBC (the Clawd sprite grid)
# SPDX-License-Identifier: AGPL-3.0-or-later AND LicenseRef-Anthropic-clawd
# From agent-ways: https://github.com/aaronsb/agent-ways

"""Clawd wearing a 'HELLO my name is' sticker. Sprite grid taken from Claude Code's own 'Clawd stirs a steaming pot' SVG
(body colour clawd_body rgb(215,119,87)), turned to face front with both arm nubs down."""
import sys
from PIL import Image, ImageDraw, ImageFont

SPLEEN5 = "/usr/share/fonts/spleen/spleen-5x8.otb"
CLAWD = (215, 119, 87)
EYE = (20, 20, 20)
RED = (204, 51, 43)
WHITE = (250, 247, 240)
INK = (28, 30, 58)
GROUND = (107, 114, 128)
BG = (38, 40, 52)

# front-facing Clawd, 17 x 10 cells. # body, E eye
SPRITE = [
    "..#############..",
    "..#############..",
    "..###E#####E###..",
    "..###E#####E###..",
    "#################",
    "#################",
    "..#############..",
    "..#############..",
    "..#.#.......#.#..",
    "..#.#.......#.#..",
]
CELL = 6
W, H = 120, 78
SCALE = 6


def frame(name):
    img = Image.new("RGB", (W, H), BG)
    d = ImageDraw.Draw(img)
    d.fontmode = "1"
    ox = (W - len(SPRITE[0]) * CELL) // 2
    oy = 8
    for j, row in enumerate(SPRITE):
        for i, ch in enumerate(row):
            if ch in "#E":
                c = EYE if ch == "E" else CLAWD
                d.rectangle((ox + i * CELL, oy + j * CELL, ox + i * CELL + CELL - 1, oy + j * CELL + CELL - 1), fill=c)
    d.rectangle((0, oy + 10 * CELL, W, oy + 10 * CELL + 1), fill=GROUND)

    # the sticker, slapped on the lower half of the body at native pixel size
    f = ImageFont.truetype(SPLEEN5, 8)
    nl, nt, nr, nb = d.textbbox((0, 0), name, font=f)
    bw = max(nr - nl, 25) + 10
    bh = 24
    bx = ox + (len(SPRITE[0]) * CELL - bw) // 2
    by = oy + 4 * CELL + 1
    d.rectangle((bx - 1, by - 1, bx + bw, by + bh), fill=WHITE)  # sticker's white edge
    d.rectangle((bx, by, bx + bw - 1, by + 10), fill=RED)
    hl, ht, hr, hb = d.textbbox((0, 0), "HELLO", font=f)
    d.text((bx + (bw - (hr - hl)) // 2 - hl, by + 2 - ht), "HELLO", font=f, fill=WHITE)
    d.rectangle((bx, by + 11, bx + bw - 1, by + bh - 2), fill=WHITE)
    d.rectangle((bx, by + bh - 1, bx + bw - 1, by + bh - 1), fill=RED)
    d.text((bx + (bw - (nr - nl)) // 2 - nl, by + 13 - nt), name, font=f, fill=INK)
    return img.resize((W * SCALE, H * SCALE), Image.NEAREST)


def sheet(names, out):
    tiles = [frame(n) for n in names]
    tw, th = tiles[0].size
    cols, pad = 2, 12
    rows = (len(tiles) + cols - 1) // cols
    s = Image.new("RGB", (cols * tw + (cols + 1) * pad, rows * th + (rows + 1) * pad), (20, 20, 26))
    for i, t in enumerate(tiles):
        r, c = divmod(i, cols)
        s.paste(t, (pad + c * (tw + pad), pad + r * (th + pad)))
    s.save(out)


if __name__ == "__main__":
    sheet(["Chaucer", "Debussy", "Monet", "Claudia"], sys.argv[1])
