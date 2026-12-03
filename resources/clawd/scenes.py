# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-FileCopyrightText: Anthropic PBC (the Clawd sprite grid)
# SPDX-License-Identifier: AGPL-3.0-or-later AND LicenseRef-Anthropic-clawd
# From agent-ways: https://github.com/aaronsb/agent-ways

"""Clawd scenes, one per way. Everything is drawn on one art grid (1 unit = 1 art pixel) so pixel size stays uniform;
the caption strip under each scene is the only native-resolution text."""
import sys
from PIL import Image, ImageDraw, ImageFont

SPLEEN = "/usr/share/fonts/spleen/spleen-8x16.otf"
U = 10  # display pixels per art unit
SW, SH = 64, 34  # scene size in art units

PAL = {
    "#": (215, 119, 87),   # clawd_body
    "E": (20, 20, 20),     # eyes
    "w": (240, 236, 226),  # paper
    "y": (250, 214, 90),   # sticky note
    "k": (70, 74, 88),     # keyboard / dark prop
    "K": (110, 116, 132),  # key
    "r": (220, 60, 50),    # red lamp
    "g": (70, 190, 100),   # green lamp
    "b": (40, 30, 30),     # bug
    "c": (150, 156, 170),  # code lines
    "s": (190, 150, 90),   # broom handle / wood
    "S": (230, 200, 120),  # broom bristles
    "i": (60, 70, 110),    # ink
    "G": (107, 114, 128),  # ground
    "d": (90, 70, 60),     # desk
}
BG = (38, 40, 52)

CLAWD = [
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
# reaching right: right nub raised and extended
CLAWD_REACH = [
    "..#############....",
    "..#############..##",
    "..###E#####E###.##.",
    "..###E#####E#####..",
    "###############....",
    "###############....",
    "..#############....",
    "..#############....",
    "..#.#.......#.#....",
    "..#.#.......#.#....",
]


def blit(px, sprite, x, y):
    for j, row in enumerate(sprite):
        for i, ch in enumerate(row):
            if ch in PAL:
                px[(x + i, y + j)] = ch


def rect(px, x0, y0, x1, y1, ch):
    for x in range(x0, x1 + 1):
        for y in range(y0, y1 + 1):
            px[(x, y)] = ch


def ground(px):
    rect(px, 0, SH - 3, SW - 1, SH - 3, "G")


def render(px, caption):
    img = Image.new("RGB", (SW * U, SH * U + 28), BG)
    d = ImageDraw.Draw(img)
    for (x, y), ch in px.items():
        if 0 <= x < SW and 0 <= y < SH:
            d.rectangle((x * U, y * U, x * U + U - 1, y * U + U - 1), fill=PAL[ch])
    d.fontmode = "1"
    f = ImageFont.truetype(SPLEEN, 16)
    d.rectangle((0, SH * U, SW * U, SH * U + 28), fill=(28, 29, 38))
    d.text((12, SH * U + 5), caption, font=f, fill=(200, 200, 210))
    return img


# --- delivery/github: reaching for the force-push key, a sticky note lands on it first ---
def github():
    px = {}
    ground(px)
    blit(px, CLAWD_REACH, 8, SH - 13)
    # keyboard on a low desk
    rect(px, 30, SH - 8, 58, SH - 4, "d")
    rect(px, 31, SH - 10, 57, SH - 9, "k")
    for x in range(32, 56, 3):
        rect(px, x, SH - 11, x + 1, SH - 11, "K")
    # the big key, and the note slapped on it
    rect(px, 44, SH - 14, 51, SH - 11, "K")
    rect(px, 43, SH - 20, 52, SH - 13, "y")
    # "PR" in a 3x5 hand
    blit(px, ["iii.iii", "i.i.i.i", "iii.ii.", "i...i.i", "i...i.i"], 44, SH - 19)
    # motion lines: the note just arrived
    for k in range(3):
        rect(px, 54 + k * 2, SH - 22 + k, 54 + k * 2, SH - 22 + k, "w")
    return render(px, "delivery/github")


# --- code/testing/gates: plant a bug, lamp red; remove it, lamp green ---
def gates():
    px = {}
    ground(px)
    # left half: bug planted in the code, red lamp
    rect(px, 3, SH - 16, 16, SH - 5, "w")
    for j, w in enumerate([9, 6, 10, 7, 8]):
        rect(px, 5, SH - 14 + j * 2, 5 + w, SH - 14 + j * 2, "c")
    blit(px, ["b.b", ".b.", "bbb", ".b."], 11, SH - 11)
    rect(px, 19, SH - 19, 23, SH - 15, "r")
    rect(px, 21, SH - 14, 21, SH - 4, "k")
    # divider
    rect(px, 31, 3, 31, SH - 4, "G")
    # right half: Clawd holds the bug up, lamp green
    blit(px, CLAWD_REACH, 34, SH - 13)
    blit(px, ["b.b", ".b.", "bbb", ".b."], 52, SH - 17)
    rect(px, 57, SH - 19, 61, SH - 15, "g")
    rect(px, 59, SH - 14, 59, SH - 4, "k")
    return render(px, "code/testing/gates")


# --- meta/compaction-checkpoint: the cluttered desk, then one index card ---
def compaction():
    px = {}
    ground(px)
    # left: desk buried in paper
    rect(px, 2, SH - 9, 26, SH - 4, "d")
    piles = [(3, 5), (7, 8), (11, 6), (15, 10), (19, 7), (23, 4)]
    for x, h in piles:
        for j in range(h):
            off = (j % 2)
            rect(px, x + off, SH - 10 - j, x + off + 3, SH - 10 - j, "w" if j % 3 else "y")
    # a broom sweeping it
    rect(px, 28, SH - 22, 28, SH - 9, "s")
    rect(px, 26, SH - 8, 30, SH - 5, "S")
    # divider
    rect(px, 33, 3, 33, SH - 4, "G")
    # right: Clawd at a clean desk with one card, held up
    blit(px, CLAWD_REACH, 36, SH - 13)
    rect(px, 53, SH - 20, 60, SH - 15, "w")
    for j in range(3):
        rect(px, 54, SH - 19 + j * 2, 58 - j, SH - 19 + j * 2, "i")
    return render(px, "meta/compaction-checkpoint")


if __name__ == "__main__":
    tiles = [github(), gates(), compaction()]
    tw, th = tiles[0].size
    pad = 12
    sheet = Image.new("RGB", (tw + 2 * pad, len(tiles) * th + (len(tiles) + 1) * pad), (20, 20, 26))
    for i, t in enumerate(tiles):
        sheet.paste(t, (pad, pad + i * (th + pad)))
    sheet.save(sys.argv[1])
