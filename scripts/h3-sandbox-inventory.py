#!/usr/bin/env python3
"""The Halo 3 multiplayer sandbox inventory (docs/games/h3/sandbox-audit.md).

    python3 -I scripts/h3-sandbox-inventory.py disc/halo3.iso [groups] > inventory.tsv

Reads the retail Xbox 360 disc (XGD2: the XDVDFS game partition at
0x0FD90000) and, for every map whose header says multiplayer (type 1),
lists each weap, eqip, vehi and bipd tag of the map's tag index with how
many placements of the scenario's bipeds, vehicles, equipment and weapons
blocks name it (scnr +0xd4/+0xec/+0x104/+0x11c through their palettes) and
whether the map variant (Forge) palettes name it (+0x1e8, +0x1f4, +0x200).
Layouts: crates/games/h3-map (header.rs, map.rs, defs/scnr.txt). Read only.

Columns: map, group, path, placed, forge, kind: a vehicle's filled type
blocks (vehi +0x310..+0x37c, defs/vehi.txt).
"""
import collections
import struct
import sys

PART = 0x0FD90000
GROUPS = sys.argv[2].split(",") if len(sys.argv) > 2 else ["weap", "eqip", "vehi", "bipd"]
VEHICLE_TYPES = ["human_tank", "human_jeep", "human_plane", "alien_scout", "alien_fighter", "turret", "mantis", "vtol", "chopper", "guardian"]
SECTOR = 2048


def main():
    f = open(sys.argv[1], "rb")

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

    print("map\tgroup\tpath\tplaced\tforge\tkind")
    for name in sorted(k for k in files if k.startswith("maps/") and k.endswith(".map")):
        m = Map(name)
        if m.type != 1 or not m.tags:
            continue
        stem = name[len("maps/") : -len(".map")]
        scnr = next(i for i in range(len(m.tags)) if m.group(i) == "scnr")
        s = m.tag(m.tags[scnr][2], 0x7B8)
        placed = collections.Counter()
        for block, palette, size in [(0xD4, 0xE0, 0x74), (0xEC, 0xF8, 0xA8), (0x104, 0x110, 0x8C), (0x11C, 0x128, 0xA8)]:
            pal = [struct.unpack_from(">I", e, 12)[0] for e in m.block(s, palette, 0x30)]
            for e in m.block(s, block, size):
                p = struct.unpack_from(">h", e, 0)[0]
                if 0 <= p < len(pal) and pal[p] != 0xFFFFFFFF:
                    placed[pal[p] & 0xFFFF] += 1
        forge = set()
        for palette in (0x1E8, 0x1F4, 0x200):
            for e in m.block(s, palette, 0x30):
                d = struct.unpack_from(">I", e, 12)[0]
                if d != 0xFFFFFFFF:
                    forge.add(d & 0xFFFF)
        for i in range(len(m.tags)):
            g = m.group(i)
            if g in GROUPS:
                kind = ""
                if g == "vehi":
                    root = m.tag(m.tags[i][2], 0x388)
                    kind = "+".join(t for k, t in enumerate(VEHICLE_TYPES) if struct.unpack_from(">I", root, 0x310 + 12 * k)[0])
                print(f"{stem}\t{g}\t{m.names[i]}\t{placed.get(i, 0)}\t{'forge' if i in forge else ''}\t{kind}")


if __name__ == "__main__":
    main()
