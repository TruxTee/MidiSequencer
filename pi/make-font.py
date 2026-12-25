"""Builds the console font: Terminus 12x24 (Uni2) plus the glyphs Terminus lacks: the dark
shade U+2593 (the light shade inverted: 25 % lit becomes 75 % lit) and the bars U+2581..2587
(the lowest 1..7 eighths of the cell lit) for the velocity signs. They take the slots of
Cyrillic letters the screen never shows.
Usage: python make-font.py Uni2-Terminus24x12.psf.gz seq-terminus24x12.psf
The output stays uncompressed: setfont loads it, and seq-screen draws its glyphs."""
import gzip
import struct
import sys

src, dst = sys.argv[1], sys.argv[2]
d = gzip.open(src).read()
magic, _, hs, flags, n, size, h, w = struct.unpack("<8I", d[:32])
assert magic == 0x864AB572 and flags & 1, "PSF2 with a unicode table"
glyphs = [bytearray(d[hs + i * size: hs + (i + 1) * size]) for i in range(n)]
# One entry per glyph: UTF-8 code points, sequences after 0xFE, ended by 0xFF.
table = d[hs + n * size:].split(b"\xff")[:n]
chars = [e.split(b"\xfe")[0].decode("utf-8") for e in table]

row = (w + 7) // 8
mask = ((1 << w) - 1) << (row * 8 - w)
light = glyphs[next(i for i, c in enumerate(chars) if "\u2591" in c)]


def dark():
    out = bytearray()
    for y in range(h):
        bits = int.from_bytes(light[y * row:(y + 1) * row], "big")
        out += ((~bits) & mask).to_bytes(row, "big")
    return out


def bar(k):
    lit = h * k // 8
    return b"".join((mask if y >= h - lit else 0).to_bytes(row, "big") for y in range(h))


new = [("\u2593", dark())] + [(chr(0x2580 + k), bar(k)) for k in range(1, 8)]
spares = (i for i, c in enumerate(chars) if c and all(0x0400 <= ord(x) <= 0x04FF for x in c))
for ch, glyph in new:
    assert not any(ch in c for c in chars), f"font already has U+{ord(ch):04X}"
    i = next(spares)
    print(f"glyph {i} (U+{ord(chars[i][0]):04X}) is now U+{ord(ch):04X}")
    glyphs[i] = bytearray(glyph)
    table[i] = ch.encode("utf-8")

out = d[:hs] + b"".join(glyphs) + b"".join(e + b"\xff" for e in table)
with open(dst, "wb") as f:
    f.write(out)
