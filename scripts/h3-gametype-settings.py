#!/usr/bin/env python3
"""Halo 3's game variant settings from the retail disc (docs/formats/rules/halo3-game-types.md).

    python3 -I scripts/h3-gametype-settings.py disc/halo3.iso [filter] > settings.txt

Reads maps/mainmenu.map on the Xbox 360 disc (XGD2, the same reader as
scripts/h3-map-census.py) and prints every `sily` setting tag under
multiplayer\\game_variant_settings\\: the setting's number, its path, the
option the tag marks as its default and every option's value with its
string id name. A `sily` is `+0 setting number, +4 title, +8 help string id,
+0xc option count, +0x10 option block`; an option is 0x14 bytes: `+0 flags
(bit 0 default)`, `+4 value (i32)`, `+0xc name string id`, `+0x10 help string
id`. `filter` keeps the paths containing it (`vip`, `koth_`). Read only.
Layouts: Assembly's retail Halo 3 plugins and the bytes (no tag definition of
`sily` is in crates/games/h3-map yet).
"""
import collections
import struct
import sys

PART = 0x0FD90000
SECTOR = 2048


def setup(path):
    f = open(path, "rb")

    def rd(off, n):
        f.seek(off)
        return f.read(n)

    hdr = rd(PART + 32 * SECTOR, 0x24)
    if hdr[:20] != b"MICROSOFT*XBOX*MEDIA":
        sys.exit("not an XGD2 image")
    root_sec, root_size = struct.unpack_from("<II", hdr, 20)
    files = {}

    def walk(sec, size, prefix):
        data = rd(PART + sec * SECTOR, size)
        stack, seen = [0], set()
        while stack:
            o = stack.pop()
            if o in seen or o * 4 + 14 > len(data):
                continue
            seen.add(o)
            b = o * 4
            left, right, start, length, attr, nl = struct.unpack_from("<HHIIBB", data, b)
            if left == 0xFFFF:
                continue
            name = data[b + 14 : b + 14 + nl].decode("latin1")
            if left:
                stack.append(left)
            if right:
                stack.append(right)
            if attr & 0x10:
                walk(start, length, prefix + name + "/")
            else:
                files[(prefix + name).lower()] = (PART + start * SECTOR, length)

    walk(root_sec, root_size, "")

    class Map:
        def __init__(self, name):
            self.base, _ = files[name]
            h = rd(self.base, 0x3000)
            be = lambda o: struct.unpack_from(">I", h, o)[0]
            self.type = struct.unpack_from(">h", h, 0x13C)[0]
            self.meta_base = be(0x2E8)
            self.sections = [(be(0x47C + 8 * i), be(0x480 + 8 * i), be(0x46C + 4 * i)) for i in range(4)]
            self.tags, self.groups, self.names = [], [], []
            index = be(0x10)
            if not index:
                return
            ng, gp, nt, tp = struct.unpack_from(">IIII", self.tag(index, 24))
            gb = self.tag(gp, ng * 16)
            self.groups = [gb[i * 16 : i * 16 + 4].decode("latin1") for i in range(ng)]
            tb = self.tag(tp, nt * 8)
            self.tags = [struct.unpack_from(">hHI", tb, i * 8) for i in range(nt)]
            count, data, size, idx = be(0x2B4), be(0x2B8), be(0x2BC), be(0x2C0)
            ix = rd(self.debug(idx), count * 4)
            blob = rd(self.debug(data), size)
            for i in range(count):
                o = struct.unpack_from(">i", ix, i * 4)[0]
                self.names.append(blob[o : blob.find(b"\0", o)].decode("latin1") if o >= 0 else "")

        def debug(self, v):
            va, _, mask = self.sections[0]
            return self.base + ((va + mask) & 0xFFFFFFFF) + (v - va)

        def tag(self, addr, n):
            va, _, mask = self.sections[2]
            return rd(self.base + ((va + mask) & 0xFFFFFFFF) + (addr - self.meta_base), n)

        def group(self, i):
            g = self.tags[i][0]
            return self.groups[g] if g >= 0 else None

        def block(self, s, off, size):
            n, a = struct.unpack_from(">II", s, off)
            return [self.tag(a + i * size, size) for i in range(n)]

    return Map, files, rd


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    Map, files, rd = setup(sys.argv[1])
    flt = sys.argv[2] if len(sys.argv) > 2 else ""
    m = Map("maps/mainmenu.map")
    hdr = rd(m.base, 0x3000)
    sc, ssz, sidx, sdat = struct.unpack_from(">IIII", hdr, 0x158)
    ix = rd(m.debug(sidx), sc * 4)
    blob = rd(m.debug(sdat), ssz)
    strs = []
    for k in range(sc):
        o = struct.unpack_from(">i", ix, k * 4)[0]
        strs.append(blob[o : blob.find(b"\0", o)].decode("latin1") if o >= 0 else "")
    SET = [0xC11, 0x4B7, 0xA7D, 0xB0F, 0xBAF, 0xB63, 0xBBF, 0xBF0, 0xC04]

    def sid(v):
        s, i = (v >> 16) & 0xFF, v & 0xFFFF
        if v in (0, 0xFFFFFFFF) or s >= len(SET):
            return ""
        k = (i if i < 0x4B7 else i - 0x4B7 + SET[0]) if s == 0 else SET[s] + i
        return strs[k] if 0 <= k < len(strs) else "?%x" % v

    def s32(v):
        return v - (1 << 32) if v >= 1 << 31 else v

    rows = []
    for i in range(len(m.tags)):
        if m.group(i) != "sily" or flt not in m.names[i]:
            continue
        b = m.tag(m.tags[i][2], 0x14)
        idx, title, _help, n, a = struct.unpack_from(">IIIII", b, 0)
        raw = m.tag(a, n * 0x14) if n else b""
        opts, default = [], None
        for k in range(n):
            e = raw[k * 0x14 : (k + 1) * 0x14]
            v, name = s32(struct.unpack_from(">I", e, 4)[0]), sid(struct.unpack_from(">I", e, 0xC)[0])
            opts.append("%d=%s" % (v, name))
            if e[0] & 1:
                default = v
        rows.append((idx, m.names[i].split("game_variant_settings\\")[-1], default, opts))
    for idx, path, default, opts in sorted(rows):
        print("%d\t%s\tdefault=%s\t%s" % (idx, path, default, " ".join(opts)))


if __name__ == "__main__":
    main()
