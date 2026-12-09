#!/usr/bin/env python3
"""Read the pieces of Halo 3's water ripple and underwater path off the retail disc.

    python3 -I scripts/h3-water-ripple-dump.py disc/halo3.iso <map> list <substring>...
    python3 -I scripts/h3-water-ripple-dump.py disc/halo3.iso <map> shader <pixl|vtsh> <tag path>
    python3 -I scripts/h3-water-ripple-dump.py disc/halo3.iso <map> bitmap <tag path>
    python3 -I scripts/h3-water-ripple-dump.py disc/halo3.iso <map> raw <group> <tag path> [bytes]
    python3 -I scripts/h3-water-ripple-dump.py disc/halo3.iso <map> shaderrefs <group> <tag path>

Read only. `list` prints the tags whose names hold a substring. `shader`
prints a standalone `pixl` or `vtsh` tag (the ones no render method
template names, such as rasterizer\\shaders\\water_ripple): its entry
point flags, every compiled shader's constant table, literals and
microcode. `bitmap` prints a `bitm` tag's usage, flags and each image's
size, format and mip count. `raw` hexdumps a tag's root struct.
`shaderrefs` lists every tag the map holds of that group (a count and
the names), for finding what names a shader. The reader and the Xenos
disassembler are those of scripts/h3-render-method-dump.py
(docs/games/h3/notes/2026-12-09-h3-water-ripple-underwater.md).
"""
import importlib.util
import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("h3dump", os.path.join(HERE, "h3-render-method-dump.py"))
h3dump = importlib.util.module_from_spec(spec)
spec.loader.exec_module(h3dump)

PART = h3dump.PART
SECTOR = h3dump.SECTOR
SET = h3dump.SET
be32 = lambda b, o: struct.unpack_from(">I", b, o)[0]
bef = lambda b, o: struct.unpack_from(">f", b, o)[0]
FMT = "a8 y8 ay8 a8y8 r8 unused2 r5g6b5 unused3 a1r5g5b5 a4r4g4b4 x8r8g8b8 a8r8g8b8 unused4 unused5 dxt1 dxt3 dxt5 a4r4g4b4_font unused7 unused8 software_rgbfp32 unused9 v8u8 g8b8 abgrfp32 abgrfp16 q8w8v8u8 a2r10g10b10 a16b16g16r16 v16u16 dxt3a dxt5a dxt3a_1111 dxn ctx1 dxt3a_alpha dxt3a_mono dxt5a_alpha dxt5a_mono dxn_mono_alpha".split()
KIND = ["2d", "3d", "cube", "array"]
USAGE = "diffuse_map specular_map bump_map_from_height_map detail_bump_map detail_map self_illum_map change_color_map cube_map_reflection_map sprite_additive sprite_blend sprite_double_multiply interface_bitmap warp_map_embm vector_map 3d_texture float_map_warning height_map_for_parallax zbrush_bump_map blend_map_linear_for_terrains palettized_effects_only chud_related lightmap_array water_array interface_sprite interface_gradient".split()
CURVE = "unknown xrgb_gamma_about_2_0 gamma_2_0 linear offset_log srgb".split()


class Disc:
    def __init__(self, path):
        self.f = open(path, "rb")
        hdr = self.rd(PART + 32 * SECTOR, 0x24)
        if hdr[:20] != b"MICROSOFT*XBOX*MEDIA":
            sys.exit("not an XGD2 image")
        root_sec, root_size = struct.unpack_from("<II", hdr, 20)
        self.files = {}
        self.walk(root_sec, root_size, "")

    def rd(self, off, n):
        self.f.seek(off)
        return self.f.read(n)

    def walk(self, sec, size, prefix):
        data = self.rd(PART + sec * SECTOR, size)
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
                self.walk(start, length, prefix + name + "/")
            else:
                self.files[(prefix + name).lower()] = (PART + start * SECTOR, length)


class Map:
    def __init__(self, disc, name):
        self.d = disc
        self.base, _ = disc.files[name]
        h = disc.rd(self.base, 0x3000)
        be = lambda o: struct.unpack_from(">I", h, o)[0]
        self.meta_base = be(0x2E8)
        self.sections = [(be(0x47C + 8 * i), be(0x480 + 8 * i), be(0x46C + 4 * i)) for i in range(4)]
        index = be(0x10)
        ng, gp, nt, tp = struct.unpack_from(">IIII", self.tag(index, 24))
        gb = self.tag(gp, ng * 16)
        self.groups = [gb[i * 16 : i * 16 + 4].decode("latin1") for i in range(ng)]
        tb = self.tag(tp, nt * 8)
        self.tags = [struct.unpack_from(">hHI", tb, i * 8) for i in range(nt)]
        count, data, size, idx = be(0x2B4), be(0x2B8), be(0x2BC), be(0x2C0)
        ix = disc.rd(self.debug(idx), count * 4)
        blob = disc.rd(self.debug(data), size)
        self.names = []
        for i in range(count):
            o = struct.unpack_from(">i", ix, i * 4)[0]
            self.names.append(blob[o : blob.find(b"\0", o)].decode("latin1") if o >= 0 else "")
        sc, ssz, sidx, sdat = struct.unpack_from(">IIII", h, 0x158)
        ix = disc.rd(self.debug(sidx), sc * 4)
        blob = disc.rd(self.debug(sdat), ssz)
        self.strs = []
        for k in range(sc):
            o = struct.unpack_from(">i", ix, k * 4)[0]
            self.strs.append(blob[o : blob.find(b"\0", o)].decode("latin1") if o >= 0 else "")

    def debug(self, v):
        va, _, mask = self.sections[0]
        return self.base + ((va + mask) & 0xFFFFFFFF) + (v - va)

    def tag(self, addr, n):
        va, _, mask = self.sections[2]
        return self.d.rd(self.base + ((va + mask) & 0xFFFFFFFF) + (addr - self.meta_base), n)

    def group(self, i):
        g = self.tags[i][0]
        return self.groups[g] if g >= 0 else None

    def find(self, group, name):
        for i in range(len(self.tags)):
            if self.group(i) == group and self.names[i].lower() == name.lower():
                return i
        sys.exit("no %s %s" % (group, name))

    def root(self, i, n):
        return self.tag(self.tags[i][2], n)

    def block(self, s, off, size):
        n, a = struct.unpack_from(">II", s, off)
        return [self.tag(a + i * size, size) for i in range(n)]

    def sid(self, v):
        s, i = (v >> 16) & 0xFF, v & 0xFFFF
        k = (i if i < 0x4B7 else i - 0x4B7 + SET[0]) if s == 0 else SET[s] + i
        return self.strs[k] if 0 <= k < len(self.strs) else "?%x" % v


def compiled(m, e, pix):
    out = []
    for c in m.block(e, 0x28, 8):
        rs = c[7]
        start = struct.unpack_from(">H", c, 4)[0]
        out.append("      ; %s %s %d..%d %s" % ("bool int float sampler vbool vint vfloat vsampler".split()[rs] if rs < 8 else rs, "", start, start + c[6] - 1, m.sid(be32(c, 0))))
    ptr = be32(e, 0x4C)
    osz = 0x28 if pix else 0x368
    obj = m.tag(ptr, osz)
    data_addr = be32(obj, 0x10)
    hsz = be32(m.tag(ptr + osz, 8), 4)
    h = m.tag(ptr + osz, hsz)
    dsz = be32(h, 8)
    ci = be32(h, 0x18)
    lit_b, code_b = (be32(h, ci), be32(h, ci + 4)) if ci else (0, dsz)
    data = m.tag(data_addr, dsz)
    lo = be32(h, 0x14)
    if lo and lit_b:
        first = be32(h, lo + 0x14)
        reg0 = (first >> 16) - (256 if pix else 0)
        for r in range(lit_b // 16):
            v = struct.unpack_from(">4f", data, r * 16)
            out.append("      ; c%d = (%g, %g, %g, %g)" % (reg0 + r, *v))
    words = list(struct.unpack(">%dI" % (code_b // 4), data[lit_b : lit_b + code_b]))
    out.append(h3dump.disassemble(words, pix))
    return "\n".join(out)


def main():
    if len(sys.argv) < 4:
        sys.exit(__doc__)
    disc = Disc(sys.argv[1])
    m = Map(disc, "maps/%s.map" % sys.argv[2].lower())
    cmd = sys.argv[3]
    if cmd == "list":
        pats = [p.lower() for p in sys.argv[4:]]
        for i, n in enumerate(m.names):
            if any(p in n.lower() for p in pats):
                print(i, m.group(i), n)
    elif cmd == "shaderrefs":
        g = sys.argv[4]
        for i in range(len(m.tags)):
            if m.group(i) == g and (len(sys.argv) < 6 or sys.argv[5].lower() in m.names[i].lower()):
                print(i, m.names[i])
    elif cmd == "raw":
        i = m.find(sys.argv[4], sys.argv[5])
        n = int(sys.argv[6], 0) if len(sys.argv) > 6 else 0x80
        b = m.root(i, n)
        for o in range(0, len(b), 16):
            print("%04x  %s" % (o, b[o : o + 16].hex(" ")))
    elif cmd == "shader":
        g, name = sys.argv[4], sys.argv[5]
        pix = g == "pixl"
        i = m.find(g, name)
        r = m.root(i, 0x20)
        print("; ===== %s %s flags=%#x version=%d" % (g, name, be32(r, 0), be32(r, 0x10)))
        eps = m.block(r, 0x4, 2 if pix else 0xC)
        for k, e in enumerate(eps):
            if pix:
                print("; entry point %d: start %d count %d" % (k, e[0], e[1]))
            else:
                vts = m.block(e, 0x0, 2)
                print("; entry point %d: vertex types (type, start, count) %s" % (k, [(t, v[0], v[1]) for t, v in enumerate(vts) if v[1]]))
        for k, e in enumerate(m.block(r, 0x14, 0x50)):
            print("\n; ----- compiled shader %d gprs=%d -----" % (k, be32(e, 0x48)))
            print(compiled(m, e, pix))
    elif cmd == "underwater":
        for i in range(len(m.tags)):
            if m.group(i) != "skya":
                continue
            r = m.root(i, 0x4C)
            atm = m.block(r, 0x34, 0xA4)
            for k, u in enumerate(m.block(r, 0x40, 0x14)):
                print("%s underwater[%d] name %s murkiness %g fog_color (%g, %g, %g)" % (m.names[i], k, m.sid(be32(u, 0)), bef(u, 4), bef(u, 8), bef(u, 12), bef(u, 16)))
            print("%s atmosphere_settings %d underwater_settings %d" % (m.names[i], len(atm), len(m.block(r, 0x40, 0x14))))
    elif cmd == "glvs":
        i = m.find("glvs", sys.argv[4])
        r = m.root(i, 0x20)
        for k, e in enumerate(m.block(r, 0x10, 0x50)):
            if len(sys.argv) > 5 and str(k) not in sys.argv[5:]:
                continue
            print("\n; ----- glvs compiled shader %d gprs=%d -----" % (k, be32(e, 0x48)))
            print(compiled(m, e, False))
    elif cmd == "ripples":
        g = [i for i in range(len(m.tags)) if m.group(i) == "matg"][0]
        r = m.root(g, 0x554)
        for e in m.block(r, 0x17C, 0x170):
            row = []
            for lab, off in (("small", 0x120), ("medium", 0x130), ("large", 0x140)):
                d = be32(e, off + 12)
                row.append("%s=%s" % (lab, "-" if d == 0xFFFFFFFF else "%s %s" % (m.group(d & 0xFFFF), m.names[d & 0xFFFF])))
            if any(not x.endswith("=-") for x in row):
                print(m.sid(be32(e, 0)), "inherit %#x" % be32(e, 0x150), " ".join(row))
    elif cmd == "anim":
        i = m.find("rmw ", sys.argv[4])
        r = m.root(i, 0x40)
        for p in m.block(r, 0x1C, 0x3C):
            for a in m.block(p, 0x30, 0x24):
                size, _, _, addr = struct.unpack_from(">IIII", a, 0x10)
                fn = m.tag(addr, size) if size else b""
                print("%-28s type %d input %#010x (%s) range %#010x (%s) period %g fn %d bytes %s" % (m.sid(be32(p, 0)), be32(a, 0), be32(a, 4), m.sid(be32(a, 4)), be32(a, 8), m.sid(be32(a, 8)), bef(a, 0xC), size, fn[:32].hex(" ")))
        post = m.block(r, 0x28, 0x84)[0]
        for a in m.block(post, 0x5C, 0x24):
            size, _, _, addr = struct.unpack_from(">IIII", a, 0x10)
            fn = m.tag(addr, size) if size else b""
            print("overlay type %d input %#010x (%s) range %#010x (%s) period %g fn %d bytes %s" % (be32(a, 0), be32(a, 4), m.sid(be32(a, 4)), be32(a, 8), m.sid(be32(a, 8)), bef(a, 0xC), size, fn[:32].hex(" ")))
    elif cmd == "bitmap":
        i = m.find("bitm", sys.argv[4])
        r = m.root(i, 0xA4)
        usage = be32(r, 0)
        print("; usage %s (%d) flags %#06x curve_mode %d max_mip %d" % (USAGE[usage] if usage < len(USAGE) else usage, usage, struct.unpack_from(">H", r, 4)[0], r[0x10], r[0x11]))
        for u in m.block(r, 0x14, 0x28):
            ty = u[0xD]
            print("; usage_override gamma %g curve %d slicer %d packer %d type %d (%s) mip_limit %d fmt %d" % (bef(u, 0), be32(u, 4), u[9], u[0xC], ty, KIND[ty] if ty < 4 else "?", struct.unpack_from(">h", u, 0xE)[0], be32(u, 0x24)))
        for k, b in enumerate(m.block(r, 0x60, 0x30)):
            w, h, d, t, f = struct.unpack_from(">hhbxhh", b, 4)[0], struct.unpack_from(">h", b, 6)[0], struct.unpack_from(">b", b, 8)[0], struct.unpack_from(">h", b, 0xA)[0], struct.unpack_from(">h", b, 0xC)[0]
            flags = struct.unpack_from(">H", b, 0xE)[0]
            print("image %d: %dx%dx%d %s %s mips %d curve %s flags %#06x more %#04x pixels_off %d size %d hw %#x" % (k, w, h, d, KIND[t] if t < 4 else t, FMT[f] if f < len(FMT) else f, b[0x14], CURVE[b[0x15]] if b[0x15] < 6 else b[0x15], flags, b[9], be32(b, 0x18), be32(b, 0x1C), be32(b, 0x28)))
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
