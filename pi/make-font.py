"""Builds the console font from a 12x24 PSF2 font with a unicode table (Terminus Uni2,
Spleen): adds the glyphs the screen uses but the font lacks, in slots without a character or
of Cyrillic letters the screen never shows. Glyphs it can make:
- bars U+2581..2587: the lowest 1..7 eighths of the cell lit (velocity signs);
- dark shade U+2593: the light shade inverted (25 % lit becomes 75 % lit);
- not equal U+2260: '=' and '/' laid over each other.
The output stays uncompressed: setfont loads it, and seq-screen draws its glyphs.
Usage: python make-font.py SOURCE.psf[u][.gz] OUT.psf
The Pi uses Spleen 2.3.0 (spleen-12x24.psfu, BSD 2-clause, see spleen-LICENSE):
    python make-font.py spleen-12x24.psfu console-font.psf"""
import gzip
import struct
import sys

src, dst = sys.argv[1], sys.argv[2]
d = open(src, "rb").read()
if d[:2] == b"\x1f\x8b":
    d = gzip.decompress(d)
magic, _, hs, flags, n, size, h, w = struct.unpack("<8I", d[:32])
assert magic == 0x864AB572 and flags & 1, "PSF2 with a unicode table"
glyphs = [bytearray(d[hs + i * size: hs + (i + 1) * size]) for i in range(n)]
# One entry per glyph: UTF-8 code points, sequences after 0xFE, ended by 0xFF.
table = d[hs + n * size:].split(b"\xff")[:n]
chars = [e.split(b"\xfe")[0].decode("utf-8") for e in table]

row = (w + 7) // 8
mask = ((1 << w) - 1) << (row * 8 - w)


def glyph(c):
    return glyphs[next(i for i, x in enumerate(chars) if c in x)]


def rows(g):
    return [int.from_bytes(g[y * row:(y + 1) * row], "big") for y in range(h)]


def pack(bits):
    return b"".join((b & mask).to_bytes(row, "big") for b in bits)


makers = {chr(0x2580 + k): (lambda k=k: pack([mask if y >= h - h * k // 8 else 0 for y in range(h)])) for k in range(1, 8)}
makers["\u2593"] = lambda: pack([~b for b in rows(glyph("\u2591"))])
makers["\u2260"] = lambda: pack([a | b for a, b in zip(rows(glyph("=")), rows(glyph("/")))])

spares = (i for i in [i for i, c in enumerate(chars) if not c] + [i for i, c in enumerate(chars) if c and all(0x0400 <= ord(x) <= 0x04FF for x in c)])
for ch, make in makers.items():
    if any(ch in c for c in chars):
        continue
    i = next(spares)
    glyphs[i] = bytearray(make())
    table[i] = ch.encode("utf-8")
    chars[i] = ch
    print(f"glyph {i} is now U+{ord(ch):04X}")

with open(dst, "wb") as f:
    f.write(d[:hs] + b"".join(glyphs) + b"".join(e + b"\xff" for e in table))
