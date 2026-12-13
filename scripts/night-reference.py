#!/usr/bin/env python3
"""The night reference's numbers, read off the owner's discs without a build
(docs/engine/native-render/notes/2026-12-12-halo-night-reference.md).

    python3 -I scripts/night-reference.py h2 > h2.txt     # needs disc/halo2.iso
    python3 -I scripts/night-reference.py h1 > h1.txt     # needs disc/halo1.iso
    python3 -I scripts/night-reference.py h3 > h3.txt     # needs disc/halo3.iso

Prints, per map, every sky tag's lights, fog and ambient (Halo 1: the sky's
two ambient colours, two fog runs, lights; Halo 2: the fallback object-light
colour, the fog and tint blocks, the lights, and every scenario atmosphere's
first fog). The ignored Rust tests `night_reference_h1`, `night_reference_h2`
(crates/games/h1-assets/src/sky/night_reference.rs) and `night_reference_h3`
(crates/games/h3-convert/src/night_reference.rs) print the same through the
repo's own readers, and Halo 3's.
"""
import os
import struct
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "fp-rig"))


def lum(c):
    return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]


def rgb(c):
    return "%.3f %.3f %.3f (L %.3f)" % (c[0], c[1], c[2], lum(c))


def h2():
    import h2map

    iso = h2map.Iso()
    names = h2map.SP + h2map.MP
    for name in names:
        try:
            m = h2map.Map(name, iso)
        except Exception as e:  # a map the disc does not have
            print("H2 %s: %s" % (name, e))
            continue
        for tag_name, t in m.find("sky "):
            addr = t[2]
            print("H2 %s sky %s" % (name, tag_name))
            print("  fallback %s" % rgb(m.f32s(addr + 0x34, 3)))
            for label, off in (("fogA", 0x48), ("fogB", 0x50)):
                for k, e in enumerate(m.block(addr, off, 0x18)):
                    c = m.f32s(e, 6)
                    print("  %s[%d] %s fraction %.3f tail %.3f %.3f" % (label, k, rgb(c[:3]), c[3], c[4], c[5]))
            for e in m.block(addr, 0x58, 0x10):
                c = m.f32s(e, 4)
                print("  tint %s scalar %.3f" % (rgb(c[:3]), c[3]))
            for e in m.block(addr, 0x78, 0x34):
                yaw, pitch = m.f32s(e + 0x0C, 2)
                for p in m.block(e, 0x2C, 0x28):
                    col = m.f32s(p + 0x08, 3)
                    power = m.f32s(p + 0x14, 1)[0]
                    import math

                    print("  light %s power %.3f yaw %.1f pitch %.1f" % (rgb(col), power, math.degrees(yaw), math.degrees(pitch)))
        for tag_name, t in m.find("scnr"):
            for k, e in enumerate(m.block(t[2], 0x340, 0xF4)):
                c = m.f32s(e + 0x04, 3)
                density, start, opaque = m.f32s(e + 0x18, 3)
                print("H2 %s atmosphere[%d] %s density %.3f start %g opaque %g" % (name, k, rgb(c), density, start, opaque))


def h1():
    import h2map

    iso = h2map.Iso(os.environ.get("H1_ISO", os.path.join(h2map.REPO, "disc", "halo1.iso")))
    base = 0x803A6000
    for name in ["a10", "a30", "a50", "b30", "b40", "c10", "c20", "c40", "d20", "d40"]:
        try:
            off, size = iso.find("maps/%s.map" % name)
        except KeyError:
            print("H1 %s: not on the disc" % name)
            continue
        raw = iso.read(off, size)
        # The Xbox disc keeps each map as a 0x800 header and a zlib body.
        data = raw[:0x800] + zlib.decompressobj().decompress(raw[0x800:])
        ioff = struct.unpack_from("<I", data, 0x10)[0]
        arr, _scen, _ck, cnt = struct.unpack_from("<IIII", data, ioff)

        def at(a):
            return ioff + (a - base)

        for i in range(cnt):
            e = data[at(arr) + i * 0x20: at(arr) + i * 0x20 + 0x20]
            if e[0:4][::-1] != b"sky ":
                continue
            na, da = struct.unpack_from("<II", e, 0x10)
            o = at(na)
            tag = data[o: data.index(b"\0", o)].decode("latin1")
            d = at(da)
            s = struct.unpack_from("<20f", data, d + 0x48)
            print("H1 %s sky %s" % (name, tag))
            print("  ambient1 %s fraction %.3f; ambient2 %s" % (rgb(s[0:3]), s[3], rgb(s[4:7])))
            for label, k in (("fogA", 4), ("fogB", 12)):
                if s[k + 5] > 0:
                    print("  %s %s density %.3f start %g opaque %g" % (label, rgb(s[k:k + 3]), s[k + 5], s[k + 6], s[k + 7]))
            lc, lp = struct.unpack_from("<II", data, d + 0xC4)
            for j in range(lc):
                le = at(lp) + j * 0x74
                col = struct.unpack_from("<3f", data, le + 0x50)
                power, = struct.unpack_from("<f", data, le + 0x5C)
                yaw, pitch = struct.unpack_from("<2f", data, le + 0x68)
                import math

                print("  light %s power %.3f yaw %.1f pitch %.1f" % (rgb(col), power, math.degrees(yaw), math.degrees(pitch)))


def h3():
    """Halo 3: every map's `skya` atmosphere settings (the sun a setting
    overrides: colour, intensity; the fog's thickness). The disc reader is
    scripts/h3-map-census.py's (XGD2, big-endian)."""
    iso = os.environ.get("H3_ISO", os.path.join(HERE, "..", "disc", "halo3.iso"))
    if not os.path.exists(iso):
        iso = os.path.join(os.path.dirname(HERE), "..", "..", "..", "disc", "halo3.iso")
    f = open(iso, "rb")
    part, sector = 0x0FD90000, 2048

    def rd(off, n):
        f.seek(off)
        return f.read(n)

    hdr = rd(part + 32 * sector, 0x24)
    root_sec, root_size = struct.unpack_from("<II", hdr, 20)
    files = {}

    def walk(sec, size, prefix):
        data = rd(part + sec * sector, size)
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
            name = data[b + 14: b + 14 + nl].decode("latin1")
            if left:
                stack.append(left)
            if right:
                stack.append(right)
            if attr & 0x10:
                walk(start, length, prefix + name + "/")
            else:
                files[(prefix + name).lower()] = (part + start * sector, length)

    walk(root_sec, root_size, "")
    for name in sorted(k for k in files if k.startswith("maps/") and k.endswith(".map")):
        base = files[name][0]
        h = rd(base, 0x3000)
        be = lambda o: struct.unpack_from(">I", h, o)[0]
        meta_base = be(0x2E8)
        sections = [(be(0x47C + 8 * i), be(0x480 + 8 * i), be(0x46C + 4 * i)) for i in range(4)]
        index = be(0x10)
        if not index:
            continue

        def debug(v):
            va, _, mask = sections[0]
            return base + ((va + mask) & 0xFFFFFFFF) + (v - va)

        def tag(addr, n):
            va, _, mask = sections[2]
            return rd(base + ((va + mask) & 0xFFFFFFFF) + (addr - meta_base), n)

        ng, gp, nt, tp = struct.unpack_from(">IIII", tag(index, 24))
        gb = tag(gp, ng * 16)
        groups = [gb[i * 16: i * 16 + 4].decode("latin1") for i in range(ng)]
        tb = tag(tp, nt * 8)
        count, data, size, idx = be(0x2B4), be(0x2B8), be(0x2BC), be(0x2C0)
        ix = rd(debug(idx), count * 4)
        blob = rd(debug(data), size)
        for i in range(nt):
            g, _id, addr = struct.unpack_from(">hHI", tb, i * 8)
            if g < 0 or groups[g] != "skya" or not addr:
                continue
            o = struct.unpack_from(">i", ix, i * 4)[0] if i < count else -1
            tname = blob[o: blob.find(b"\0", o)].decode("latin1") if o >= 0 else "?"
            root = tag(addr, 0x4C)
            n, a = struct.unpack_from(">II", root, 0x34)
            for k in range(n):
                e = tag(a + k * 0xA4, 0xA4)
                flags, = struct.unpack_from(">H", e, 0)
                pitch, heading = struct.unpack_from(">2f", e, 8)
                col = struct.unpack_from(">3f", e, 0x10)
                intensity, sea = struct.unpack_from(">2f", e, 0x1C)
                maxfog, = struct.unpack_from(">f", e, 0x40)
                print("H3 %s %s [%d] flags %d pitch %.1f heading %.1f colour %s intensity %.3f max_fog %.3f sea %.2f"
                      % (name[5:-4], tname, k, flags, pitch, heading, rgb(col), intensity, maxfog, sea))


if __name__ == "__main__":
    {"h1": h1, "h2": h2, "h3": h3}[sys.argv[1]]()
