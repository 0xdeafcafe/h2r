#!/usr/bin/env python3
"""Pixel diff of two PNGs (8-bit RGB/RGBA, as Chrome writes them): python3 bench/pngdiff.py A.png B.png [OUT.png]
Prints the mean and largest channel difference (0..255) and the share of pixels that differ by more than 2;
OUT.png is the difference, times 8, for looking at."""
import struct, sys, zlib

def read(path):
    d = open(path, "rb").read()
    i, idat, w = 8, b"", None
    while i < len(d):
        n, t = struct.unpack(">I4s", d[i:i + 8])
        body = d[i + 8:i + 8 + n]
        if t == b"IHDR": w, h, depth, ctype = struct.unpack(">IIBB", body[:10])
        if t == b"IDAT": idat += body
        i += 12 + n
    assert depth == 8 and ctype in (2, 6), "8-bit RGB or RGBA only"
    bpp = 3 if ctype == 2 else 4
    raw = zlib.decompress(idat)
    stride = w * bpp
    rows, prev = [], bytearray(stride)
    p = 0
    for _ in range(h):
        f = raw[p]; line = bytearray(raw[p + 1:p + 1 + stride]); p += 1 + stride
        for x in range(stride):
            a = line[x - bpp] if x >= bpp else 0
            b = prev[x]; c = prev[x - bpp] if x >= bpp else 0
            if f == 1: line[x] = (line[x] + a) & 255
            elif f == 2: line[x] = (line[x] + b) & 255
            elif f == 3: line[x] = (line[x] + ((a + b) >> 1)) & 255
            elif f == 4:
                pa, pb, pc = abs(b - c), abs(a - c), abs(a + b - 2 * c)
                line[x] = (line[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append(line); prev = line
    return w, h, bpp, rows

def write(path, w, h, rows):
    raw = b"".join(b"\0" + bytes(r) for r in rows)
    def chunk(t, b): return struct.pack(">I", len(b)) + t + b + struct.pack(">I", zlib.crc32(t + b))
    open(path, "wb").write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))

w, h, bp, a = read(sys.argv[1]); w2, h2, bq, b = read(sys.argv[2])
assert (w, h) == (w2, h2), "sizes differ"
tot = mx = bad = 0
out = []
for ra, rb in zip(a, b):
    o = bytearray()
    for x in range(w):
        d = [abs(ra[x * bp + k] - rb[x * bq + k]) for k in range(3)]
        tot += sum(d); mx = max(mx, max(d)); bad += max(d) > 2
        o += bytes(min(255, v * 8) for v in d)
    out.append(o)
print(f"mean {tot / (w * h * 3):.3f}  max {mx}  >2: {100 * bad / (w * h):.3f}% of {w}x{h}")
if len(sys.argv) > 3: write(sys.argv[3], w, h, out)
