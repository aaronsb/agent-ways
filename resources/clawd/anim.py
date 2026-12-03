# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-FileCopyrightText: Anthropic PBC (the Clawd sprite grid)
# SPDX-License-Identifier: AGPL-3.0-or-later AND LicenseRef-Anthropic-clawd
# From agent-ways: https://github.com/aaronsb/agent-ways

"""Clawd at a party: grabs a name sticker, slaps it on off-centre, wears it long enough to read, tears it off and drops it.
Each loop is a new name; the torn-off stickers pile up on the floor. Writes an animated GIF and a key-frame contact sheet."""
import sys
from PIL import Image, ImageDraw, ImageFont

SPLEEN5 = "/usr/share/fonts/spleen/spleen-5x8.otb"
CLAWD = (215, 119, 87)
EYE = (20, 20, 20)
RED = (204, 51, 43)
WHITE = (250, 247, 240)
INK = (28, 30, 58)
GROUND = (107, 114, 128)
POST = (90, 96, 112)
BG = (38, 40, 52)

CELL, SCALE = 6, 4
W, H = 220, 80
OX, OY = (W - 17 * CELL) // 2, 12
FLOOR = OY + 10 * CELL

STAND = [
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
REACH_L = [
    "....#############..",
    "##..#############..",
    ".##.###E#####E###..",
    "..#####E#####E###..",
    "....###############",
    "....###############",
    "....#############..",
    "....#############..",
    "....#.#.......#.#..",
    "....#.#.......#.#..",
]
REACH_R = [row[::-1] for row in REACH_L]


def blink(sprite):
    return [row.replace("E", "#") if i == 2 else row for i, row in enumerate(sprite)]


def sticker(name):
    f = ImageFont.truetype(SPLEEN5, 8)
    probe = ImageDraw.Draw(Image.new("RGB", (1, 1)))
    nl, nt, nr, nb = probe.textbbox((0, 0), name, font=f)
    bw, bh = max(nr - nl, 25) + 10, 24
    im = Image.new("RGBA", (bw + 2, bh + 2), WHITE + (255,))
    d = ImageDraw.Draw(im)
    d.fontmode = "1"
    d.rectangle((1, 1, bw, 11), fill=RED)
    hl, ht, hr, hb = d.textbbox((0, 0), "HELLO", font=f)
    d.text((1 + (bw - (hr - hl)) // 2 - hl, 3 - ht), "HELLO", font=f, fill=WHITE)
    d.rectangle((1, bh, bw, bh), fill=RED)
    d.text((1 + (bw - (nr - nl)) // 2 - nl, 14 - nt), name, font=f, fill=INK)
    return im


def flat(width):
    """a sticker lying face-up on the floor, seen from the side: a thin strip"""
    im = Image.new("RGBA", (width, 3), WHITE + (255,))
    ImageDraw.Draw(im).rectangle((0, 0, width - 1, 0), fill=RED)
    return im


def scene(sprite, sx, held=None, pile=0, pile_w=46, pad=True, ticks=False):
    img = Image.new("RGB", (W, H), BG)
    d = ImageDraw.Draw(img)
    d.rectangle((0, FLOOR, W, FLOOR + 1), fill=GROUND)
    # the sticker pad on its post, left
    d.rectangle((18, 46, 21, FLOOR - 1), fill=POST)
    d.rectangle((8, 42, 31, 45), fill=POST)
    if pad:
        d.rectangle((9, 38, 30, 41), fill=WHITE)
        d.rectangle((9, 38, 30, 38), fill=RED)
    for j, row in enumerate(sprite):
        for i, ch in enumerate(row):
            if ch in "#E":
                d.rectangle((sx + i * CELL, OY + j * CELL, sx + i * CELL + CELL - 1, OY + j * CELL + CELL - 1),
                            fill=EYE if ch == "E" else CLAWD)
    # the pile of torn-off stickers, right
    for k in range(pile):
        img.paste(flat(pile_w), (164 + (k % 2) * 3, FLOOR - 3 * (k + 1)))
    if held is not None:
        im, (x, y) = held
        img.paste(im, (x, y), im)
    if ticks:  # slap lines
        for (x0, y0, x1, y1) in [(70, 34, 66, 30), (70, 50, 65, 50), (70, 64, 66, 68)]:
            d.line((x0, y0, x1, y1), fill=WHITE)
    return img


def loop(name, pile):
    st = sticker(name)
    chest = (OX + 2 * CELL + 6, OY + 4 * CELL + 3)  # off-centre: left half of the body
    frames = [
        (scene(STAND, OX, pile=pile), 700),
        (scene(REACH_L, OX - 2 * CELL, pile=pile, pad=False, held=(st, (6, 14))), 260),
        (scene(REACH_L, OX - 2 * CELL, pile=pile, pad=False, held=(st, (34, 22))), 140),
        (scene(STAND, OX, pile=pile, pad=False, held=(st, (58, 32))), 120),
        (scene(STAND, OX, pile=pile, held=(st, chest), ticks=True), 160),
        (scene(STAND, OX, pile=pile, held=(st, chest)), 1500),
        (scene(blink(STAND), OX, pile=pile, held=(st, chest)), 120),
        (scene(STAND, OX, pile=pile, held=(st, chest)), 1100),
        (scene(REACH_R, OX, pile=pile, held=(st, (chest[0] + 8, chest[1] - 3))), 260),  # peeling
        (scene(REACH_R, OX, pile=pile, held=(st, (150, 10))), 220),  # torn off, held out
    ]
    # the drop
    for k, (x, y) in enumerate([(156, 24), (160, 38), (163, FLOOR - 26)]):
        frames.append((scene(STAND, OX, pile=pile, held=(st, (x, y))), 70))
    frames.append((scene(STAND, OX, pile=pile + 1), 500))
    return frames


if __name__ == "__main__":
    names = ["Chaucer", "Debussy", "Monet", "Claudia"]
    frames = []
    for n, name in enumerate(names):
        frames += loop(name, n)
    big = [f.resize((W * SCALE, H * SCALE), Image.NEAREST) for f, _ in frames]
    big[0].save(sys.argv[1], save_all=True, append_images=big[1:], duration=[t for _, t in frames], loop=0, disposal=1)
    # key frames of the first loop, for review
    keys = [0, 1, 4, 5, 8, 9, 11, 13]
    tiles = [frames[i][0].resize((W * 3, H * 3), Image.NEAREST) for i in keys]
    tw, th = tiles[0].size
    cols, pad = 2, 10
    rows = (len(tiles) + cols - 1) // cols
    sheet = Image.new("RGB", (cols * tw + (cols + 1) * pad, rows * th + (rows + 1) * pad), (20, 20, 26))
    for i, t in enumerate(tiles):
        r, c = divmod(i, cols)
        sheet.paste(t, (pad + c * (tw + pad), pad + r * (th + pad)))
    sheet.save(sys.argv[2])
