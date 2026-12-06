#!/usr/bin/env python3
"""Per-map census of the Halo 3 multiplayer maps (docs/games/h3/notes/2026-12-06-seven-maps-survey.md).

    python3 -I scripts/h3-map-census.py disc/halo3.iso > census.json

Same reader as scripts/h3-sandbox-inventory.py (read only). JSON per map: tag
group counts, scnr placement block counts and palette tags, structure bsp
fields, sbsp block counts, and every render method (rmsh, rmtr, rmd, rmhg,
rmfl, rmw, rmcs) with its picks as category=option.

Original docstring of the reader:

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
GROUPS = []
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

    import json
    be32 = lambda b, o: struct.unpack_from(">I", b, o)[0]
    ALL = {}
    for name in sorted(k for k in files if k.startswith("maps/") and k.endswith(".map")):
        m = Map(name)
        if m.type != 1 or not m.tags:
            continue
        stem = name[5:-4]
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
            k = (i if i < 0x4B7 else i - 0x4B7 + SET[0]) if s == 0 else SET[s] + i
            return strs[k] if 0 <= k < len(strs) else "?%x" % v

        def ref(b, o):
            d = be32(b, o + 12)
            return None if d == 0xFFFFFFFF else d & 0xFFFF

        res = {"groups": dict(collections.Counter(m.group(i) for i in range(len(m.tags))))}
        scnr = next(i for i in range(len(m.tags)) if m.group(i) == "scnr")
        s = m.tag(m.tags[scnr][2], 0x7B8)
        blocks = {"structure_bsps": 0x14, "skies": 0x30, "zone_sets": 0x54, "scenery": 0xBC, "bipeds": 0xD4, "vehicles": 0xEC, "equipment": 0x104, "weapons": 0x11C, "device_groups": 0x134, "machines": 0x140, "terminals": 0x158, "controls": 0x170, "sound_scenery": 0x188, "giants": 0x1A0, "effect_scenery": 0x1B8, "light_volumes": 0x1D0, "soft_ceilings": 0x23C, "player_starting_locations": 0x254, "trigger_volumes": 0x260, "decals": 0x350, "squads": 0x38C, "scripts": 0x3F4, "globals": 0x400, "cutscene_flags": 0x430, "atmosphere": 0x4F8, "crates": 0x5E8, "flocks": 0x60C, "creatures": 0x628}
        res["scnr"] = {k: be32(s, o) for k, o in blocks.items()}
        res["bsp_fields"] = [dict(flags=struct.unpack_from(">H", b, 0x40)[0], cubemap=ref(b, 0x48) is not None, wind=ref(b, 0x58) is not None) for b in m.block(s, 0x14, 0x6C)]
        pal = {}
        for nm, po in [("scenery", 0xC8), ("crates", 0x5F4), ("machines", 0x14C), ("controls", 0x17C), ("sound_scenery", 0x194), ("giants", 0x1AC), ("effect_scenery", 0x1C4), ("creatures", 0x634), ("flocks", 0x600)]:
            try:
                pal[nm] = [(m.names[ref(e, 0)] if ref(e, 0) is not None else None) for e in m.block(s, po, 0x30)]
            except Exception as ex:
                pal[nm] = str(ex)
        res["palettes"] = pal
        sb = next(i for i in range(len(m.tags)) if m.group(i) == "sbsp")
        sr = m.tag(m.tags[sb][2], 0x388)
        names = {"clusters": 0xB4, "materials": 0xC0, "instances": 0x1B0, "decorator_sets": 0x1BC, "runtime_decals": 0x164, "detail_objects": 0xA8, "weather_palette": 0x78, "atmosphere_palette": 0x84, "environment_objects": 0x17C, "conveyor_surfaces": 0xD8, "breakable_surface_sets": 0xE4, "transparent_planes": 0x270, "cluster_portals": 0x6C, "markers": 0x140, "acoustics_palette": 0x108, "render_geometry_meshes": 0x2E4, "collision_materials": 0x24}
        res["sbsp"] = {k: be32(sr, o) for k, o in names.items()}
        level = {ref(e, 0) for e in m.block(sr, 0xC0, 0x24)} - {None}
        defcache = {}

        def defn(i):
            if i not in defcache:
                r = m.tag(m.tags[i][2], 0x5C)
                defcache[i] = [(sid(be32(c, 0)), [sid(be32(o, 0)) for o in m.block(c, 4, 0x1C)]) for c in m.block(r, 0x10, 0x18)]
            return defcache[i]

        rms = []
        for i in range(len(m.tags)):
            g = m.group(i)
            if g in ["rmsh", "rmtr", "rmd ", "rmhg", "rmfl", "rmw ", "rmcs"]:
                r = m.tag(m.tags[i][2], 0x20)
                d = ref(r, 0)
                opts = [struct.unpack_from(">h", o, 0)[0] for o in m.block(r, 0x10, 2)]
                picks = []
                if d is not None:
                    for k, (cn, ol) in enumerate(defn(d)):
                        v = opts[k] if k < len(opts) else 0
                        picks.append((cn, ol[v] if 0 <= v < len(ol) else "?%d" % v))
                rms.append(dict(group=g, name=m.names[i], level=i in level, picks=picks))
        res["rm"] = rms
        ALL[stem] = res
    json.dump(ALL, sys.stdout)


if __name__ == "__main__":
    main()
