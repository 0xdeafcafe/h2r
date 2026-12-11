#!/usr/bin/env python3
"""Dump Halo 3 render methods of a retail map: picks, option parameters, template, postprocess values.

    python3 -I scripts/h3-render-method-dump.py disc/halo3.iso <map> [name-substring] [--level] [--ucode] [--vtsh]

Read only; same disc reader as scripts/h3-map-census.py (docs/tools/h3/notes/
2026-12-06-self-illum-families-evidence.md). For each rmsh/rmhg/rmcs whose picks
include self_illumination plasma, 3_channel_self_illum, multilayer_additive or
that is an rmcs (or whose name contains the substring) it prints the group,
name, category=option picks, each picked option's rmop parameters (name, type,
default), the template's parameter names and the postprocess values, and with
--ucode the hex of every pixel shader the template names (entry point,
size, constants). Layouts: crates/games/h3-map/src/defs/{rmdf,rmop,rmsh,rmcs,rmt2,pixl}.txt.
"""
import os
import struct
import sys

PART = 0x0FD90000
SECTOR = 2048
SET = [0xC11, 0x4B7, 0xA7D, 0xB0F, 0xBAF, 0xB63, 0xBBF, 0xBF0, 0xC04]
be32 = lambda b, o: struct.unpack_from(">I", b, o)[0]
bef = lambda b, o: struct.unpack_from(">f", b, o)[0]


# ---- Xenos microcode disassembler (port of crates/formats/xenos-ucode, read only) ----
VOPS = "add mul max min seq sgt sge sne frc trunc floor mad cndeq cndge cndgt dp4 dp3 dp2add cube max4 setp_eq_push setp_ne_push setp_gt_push setp_ge_push kill_eq kill_gt kill_ge kill_ne dst maxa".split()
VARGS = [2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 3, 3, 3, 3, 2, 2, 3, 2, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 0, 0]
SOPS = {0: ("adds", 2), 1: ("adds_prev", 1), 2: ("muls", 2), 3: ("muls_prev", 1), 4: ("muls_prev2", 2), 5: ("maxs", 2), 6: ("mins", 2), 7: ("seqs", 1), 8: ("sgts", 1), 9: ("sges", 1), 10: ("snes", 1), 11: ("frcs", 1), 12: ("truncs", 1), 13: ("floors", 1), 14: ("exp", 1), 15: ("logc", 1), 16: ("log", 1), 17: ("rcpc", 1), 18: ("rcpf", 1), 19: ("rcp", 1), 20: ("rsqc", 1), 21: ("rsqf", 1), 22: ("rsq", 1), 23: ("maxas", 2), 24: ("maxasf", 2), 25: ("subs", 2), 26: ("subs_prev", 1), 27: ("setp_eq", 1), 28: ("setp_ne", 1), 29: ("setp_gt", 1), 30: ("setp_ge", 1), 31: ("setp_inv", 1), 32: ("setp_pop", 1), 33: ("setp_clr", 0), 34: ("setp_rstr", 1), 35: ("kills_eq", 1), 36: ("kills_gt", 1), 37: ("kills_ge", 1), 38: ("kills_ne", 1), 39: ("kills_one", 1), 40: ("sqrt", 1), 42: ("mulsc", 3), 43: ("mulsc", 3), 44: ("addsc", 3), 45: ("addsc", 3), 46: ("subsc", 3), 47: ("subsc", 3), 48: ("sin", 1), 49: ("cos", 1), 50: ("retain_prev", 0)}


def bits(w, lo, n):
    return (w >> lo) & ((1 << n) - 1)


def sext(v, n):
    return v - (1 << n) if v & (1 << (n - 1)) else v


def comp(i):
    return "xyzw"[i & 3]


def alu_src(w, i, n):
    w0, w1, w2 = w
    reg = bits(w2, 16 - 8 * (i - 1), 8)
    sel = lambda j: bits(w2, 32 - j, 1) == 1
    swz = bits(w1, 16 - 8 * (i - 1), 8)
    neg = bits(w1, 27 - i, 1) == 1
    at = lambda j: ((swz >> (2 * j)) + j) & 3
    sw = [at(3)] if n == 1 else [at(3), at(0)] if n == 2 else [at(j) for j in range(4)]
    if sel(i):
        idx, rel, ab = reg & 0x3F, reg & 0x40, reg & 0x80
        name, pre, post = "r", ("-" if neg else "") + ("|" if ab else ""), "|" if ab else ""
        body = "r[%d+aL]" % idx if rel else "r%d" % idx
    else:
        earlier = sum(1 for j in range(1, i) if not sel(j))
        rel = bits(w1, 31 - min(earlier, 1), 1)
        ab = bits(w0, 7, 1)
        pre, post = ("-" if neg else "") + ("|" if ab else ""), "|" if ab else ""
        body = ("c[%d+%s]" % (reg, "a0" if bits(w1, 29, 1) else "aL")) if rel else "c%d" % reg
    s = "".join(comp(c) for c in sw)
    return pre + body + post + ("" if sw == [0, 1, 2, 3] else "." + s)


def export_name(pix, r):
    if r == 32:
        return "eA"
    if 33 <= r <= 37:
        return "eM%d" % (r - 33)
    if pix and r <= 3:
        return "oC%d" % r
    if pix and r == 61:
        return "oDepth"
    if not pix and r <= 15:
        return "o%d" % r
    if not pix and r == 62:
        return "oPos"
    return "export%d" % r


def alu_text(w, pix):
    w0, w1, w2 = w
    vop, sop = bits(w2, 24, 5), bits(w0, 26, 6)
    export = bits(w0, 15, 1)
    vm, sm = bits(w0, 16, 4), bits(w0, 20, 4)
    pred = ""
    if bits(w1, 28, 1):
        pred = "(p0) " if bits(w1, 27, 1) else "(!p0) "
    if export:
        ones = vm & sm
        zeros = (0xF & ~(vm | sm)) if bits(w0, 14, 1) else 0
        vec = vm & ~sm
        vw = "".join("1" if ones & (1 << i) else "0" if zeros & (1 << i) else comp(i) if vec & (1 << i) else "_" for i in range(4))
        smask = sm & ~vm
        vd = export_name(pix, bits(w0, 0, 6))
        sd = vd
    else:
        vw = "".join(comp(i) if vm & (1 << i) else "_" for i in range(4))
        smask = sm
        vd = ("r[%d+aL]" if bits(w0, 6, 1) else "r%d") % bits(w0, 0, 6)
        sd = ("r[%d+aL]" if bits(w0, 14, 1) else "r%d") % bits(w0, 8, 6)
    vlive = vw != "____" or 20 <= vop <= 27 or vop == 29
    sinfo = SOPS.get(sop)
    slive = smask != 0 or (sinfo and (sop in (23, 24) or 27 <= sop <= 39)) or (sinfo is None and sop != 50) or (sop != 50 and os.environ.get('H3_ALLSCALAR'))
    out = []
    if vlive:
        name = VOPS[vop] if vop < len(VOPS) else "vop%d" % vop
        sat = "_sat" if bits(w0, 24, 1) else ""
        line = "%s%s%s %s%s" % (pred, name, sat, vd, "" if vw == "xyzw" else "." + vw)
        for i in range(1, VARGS[vop] + 1):
            line += ", " + alu_src(w, i, 4)
        out.append(line)
    if slive:
        name, args = sinfo if sinfo else ("sop%d" % sop, 0)
        sat = "_sat" if bits(w0, 25, 1) else ""
        mask = "".join(comp(i) if smask & (1 << i) else "_" for i in range(4))
        line = "%s%s%s %s.%s" % (("  + " if vlive else "") + pred, name, sat, sd, mask)
        if args == 1:
            line += ", " + alu_src(w, 3, 1)
        elif args == 2:
            line += ", " + alu_src(w, 3, 2)
        elif args == 3:
            swz = bits(w1, 0, 8)
            neg = "-" if bits(w1, 24, 1) else ""
            ab = bits(w0, 7, 1)
            earlier = sum(1 for j in (1, 2) if bits(w2, 32 - j, 1) == 0)
            rel = bits(w1, 31 if earlier == 0 else 30, 1)
            cn = ("c[%d+%s]" % (bits(w2, 0, 8), "a0" if bits(w1, 29, 1) else "aL")) if rel else "c%d" % bits(w2, 0, 8)
            reg = (sop & 1) | (bits(w2, 29, 1) << 1) | (swz & 0x3C)
            line += ", %s%s%s%s.%s, %s%sr%d.%s" % (neg, "|" if ab else "", cn, "|" if ab else "", comp(((swz >> 6) + 3) & 3), neg, "|" if ab else "", reg, comp(swz & 3))
        out.append(line)
    if not out:
        out.append(pred + "nop")
    return out


def fetch_text(w):
    w0, w1, w2 = w
    opc = bits(w0, 0, 5)
    dim = bits(w2, 14, 2)
    pred = ""
    if bits(w1, 31, 1):
        pred = "(p0) " if bits(w2, 31, 1) else "(!p0) "
    dst = ("r[%d+aL]" if bits(w0, 18, 1) else "r%d") % bits(w0, 12, 6)
    src = ("r[%d+aL]" if bits(w0, 11, 1) else "r%d") % bits(w0, 5, 6)
    s = bits(w1, 0, 12)
    sw = "".join(comp(c) if c <= 3 else "0" if c == 4 else "1" if c == 5 else "?" if c == 6 else "_" for c in ((s >> (3 * i)) & 7 for i in range(4)))
    if opc == 0:
        return "%svfetch %s%s, %s.%s, vf%d format=%d" % (pred, dst, "" if sw == "xyzw" else "." + sw, src, comp(bits(w0, 30, 2)), bits(w0, 20, 5) * 3 + bits(w0, 25, 2), bits(w1, 16, 6))
    nm = {1: "tfetch", 16: "getBCF", 17: "getCompTexLOD", 19: "getWeights"}.get(opc)
    if nm:
        nm += ["1D", "2D", "3D", "Cube"][dim]
        comps = [1, 2, 3, 3][dim]
        sws = bits(w0, 26, 6)
        srcs = src + "." + "".join(comp((sws >> (2 * j)) & 3) for j in range(comps))
        extra = ""
        if bits(w0, 25, 1):
            extra += " unnormalized"
        bias = sext(bits(w2, 2, 7), 7)
        if bias:
            extra += " lod_bias=%g" % (bias / 16.0)
        for j, lab in enumerate(("offset_x", "offset_y", "offset_z")):
            off = sext(bits(w2, 16 + 5 * j, 5), 5)
            if j < comps and off:
                extra += " %s=%g" % (lab, off / 2.0)
        return "%s%s %s%s, %s, tf%d%s" % (pred, nm, dst, "" if sw == "xyzw" else "." + sw, srcs, bits(w0, 20, 5), extra)
    return "%sfop%d raw=%08x %08x %08x" % (pred, opc, w0, w1, w2)


def disassemble(words, pix):
    slots = len(words) // 3
    cf = []
    bound = slots
    i = 0
    while i < bound:
        w = words[3 * i : 3 * i + 3]
        for lo, hi in ((w[0], w[1] & 0xFFFF), ((w[1] >> 16) | ((w[2] << 16) & 0xFFFFFFFF), w[2] >> 16)):
            opc = bits(hi, 12, 4)
            cond = bits(hi, 10, 1)
            c = dict(opc=opc, lo=lo, hi=hi)
            if opc in (1, 2, 3, 4, 5, 6, 13, 14):
                c["exec"] = (bits(lo, 0, 12), bits(lo, 12, 3), bits(lo, 16, 12), opc in (2, 4, 6, 14))
                bound = min(bound, bits(lo, 0, 12))
            cf.append(c)
        i += 1
    out = []
    for n, c in enumerate(cf):
        opc, lo, hi = c["opc"], c["lo"], c["hi"]
        cond = bits(hi, 10, 1)
        if "exec" in c:
            addr, cnt, seq, end = c["exec"]
            gate = {1: "", 2: "", 3: " %sb%d" % ("" if cond else "!", bits(hi, 2, 8)), 4: " %sb%d" % ("" if cond else "!", bits(hi, 2, 8)), 5: " %sp0" % ("" if cond else "!"), 6: " %sp0" % ("" if cond else "!"), 13: " b%d" % bits(hi, 2, 8), 14: " b%d" % bits(hi, 2, 8)}[opc]
            out.append("cf%d: exec%s%s @%d x%d%s" % (n, "e" if end else "", gate, addr, cnt, " yield" if bits(lo, 15, 1) else ""))
            for k in range(cnt):
                at = 3 * (addr + k)
                w = words[at : at + 3]
                if (seq >> (2 * k)) & 1:
                    out.append("    %3d: %s" % (addr + k, fetch_text(w)))
                else:
                    for j, l in enumerate(alu_text(w, pix)):
                        out.append("    %3d: %s" % (addr + k, l))
        elif opc == 12:
            out.append("cf%d: alloc kind=%d" % (n, bits(hi, 9, 2)))
        elif opc == 11:
            if bits(lo, 13, 1):
                gate = ""
            elif bits(lo, 14, 1):
                gate = " %sp0" % ("" if cond else "!")
            else:
                gate = " %sb%d" % ("" if cond else "!", bits(hi, 2, 8))
            out.append("cf%d: jmp%s -> cf%d" % (n, gate, bits(lo, 0, 13)))
        elif opc != 0:
            out.append("cf%d: op%d lo=%08x hi=%04x" % (n, opc, lo, hi))
    return "\n".join(out)


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    flags = [a for a in sys.argv[1:] if a.startswith("--")]
    mapname = args[1].lower()
    needle = args[2].lower() if len(args) > 2 else None
    want_ucode = '--ucode' in flags
    level_only = '--level' in flags
    f = open(args[0], "rb")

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


    m = Map("maps/%s.map" % mapname)
    hdr = rd(m.base, 0x3000)
    sc, ssz, sidx, sdat = struct.unpack_from(">IIII", hdr, 0x158)
    ix = rd(m.debug(sidx), sc * 4)
    blob = rd(m.debug(sdat), ssz)
    strs = []
    for k in range(sc):
        o = struct.unpack_from(">i", ix, k * 4)[0]
        strs.append(blob[o : blob.find(b"\0", o)].decode("latin1") if o >= 0 else "")

    def sid(v):
        s, i = (v >> 16) & 0xFF, v & 0xFFFF
        k = (i if i < 0x4B7 else i - 0x4B7 + SET[0]) if s == 0 else SET[s] + i
        return strs[k] if 0 <= k < len(strs) else "?%x" % v

    def ref(b, o):
        d = be32(b, o + 12)
        return None if d == 0xFFFFFFFF else d & 0xFFFF

    sb = next(i for i in range(len(m.tags)) if m.group(i) == "sbsp")
    sr = m.tag(m.tags[sb][2], 0x388)
    level = {ref(e, 0) for e in m.block(sr, 0xC0, 0x24)} - {None}
    TYPES = ["bitmap", "color", "real", "int", "bool", "argb"]
    defcache = {}

    def defn(i):
        if i not in defcache:
            r = m.tag(m.tags[i][2], 0x5C)
            cats = []
            for c in m.block(r, 0x10, 0x18):
                opts = [(sid(be32(o, 0)), ref(o, 4)) for o in m.block(c, 4, 0x1C)]
                cats.append((sid(be32(c, 0)), opts))
            defcache[i] = cats
        return defcache[i]

    def rmop(i):
        out = []
        r = m.tag(m.tags[i][2], 0xC)
        for p in m.block(r, 0x0, 0x48):
            out.append((sid(be32(p, 0)), TYPES[be32(p, 4)] if be32(p, 4) < 6 else be32(p, 4), be32(p, 8), ref(p, 0xC), bef(p, 0x1C), struct.unpack_from(">i", p, 0x20)[0], p[0x2C:0x30].hex()))
        return out


    def compiled_text(e, pix):
        out = []
        for c in m.block(e, 0x28, 8):
            rs = c[7]
            out.append("      ; %s %d..%d %s" % ("bifs"[rs & 3] if rs < 4 or True else "?", struct.unpack_from(">H", c, 4)[0], struct.unpack_from(">H", c, 4)[0] + c[6] - 1, sid(be32(c, 0))))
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
        out.append(disassemble(words, pix))
        return "\n".join(out)

    if "--vtsh" in flags:
        # A global vertex shader tag (`glvs`, e.g. `shaders\foliage_shared_vertex_shaders`,
        # name contains $H3_VTSH): for each vertex type the shader index of each
        # entry point, then each shader's constant map, literal constants and
        # microcode ($H3_VTSH_INDEX picks one shader). Layout: a block of 22
        # vertex types (12 bytes: an entry point count, an address, 4 bytes),
        # each a block of 16-byte entry points whose last word is the shader
        # index (-1 none), then a block of 0x50-byte compiled shaders (as `vtsh`).
        want = os.environ.get("H3_VTSH", "foliage_shared_vertex_shaders").lower()
        only = os.environ.get("H3_VTSH_INDEX")
        EPN = "default albedo static_default static_per_pixel static_per_vertex static_sh static_prt_ambient static_prt_linear static_prt_quadratic dynamic_light shadow_generate shadow_apply active_camo lightmap_debug_mode vertex_color_lighting water_tessellation water_shading dynamic_light_cinematic".split()
        VT = "world rigid skinned particle_model flat_world flat_rigid flat_skinned screen debug transparent particle contrail light_volume chud_simple chud_fancy decorator tiny_position patchy_fog water ripple implicit_geometry beam".split()
        for i in range(len(m.tags)):
            if m.group(i) != "glvs" or want not in m.names[i].lower():
                continue
            gr = m.tag(m.tags[i][2], 0x18)
            print("=== glvs %s" % m.names[i])
            for t, e in enumerate(m.block(gr, 0x0, 12)):
                n, at = struct.unpack_from(">II", e, 0)
                if n > 64:
                    continue
                ix = [struct.unpack_from(">i", m.tag(at + 16 * k, 16), 12)[0] for k in range(n)]
                if any(v >= 0 for v in ix):
                    print("  vertex type %s: %s" % (VT[t] if t < len(VT) else t, " ".join("%s=%d" % (EPN[k], v) for k, v in enumerate(ix) if v >= 0)))
            for k, e in enumerate(m.block(gr, 0x10, 0x50)):
                if only is not None and k != int(only):
                    continue
                print("  --- vertex shader [%d] gprs=%d" % (k, be32(e, 0x48)))
                print(compiled_text(e, False))
        return

    INTEREST = ("plasma", "3_channel_self_illum", "multilayer_additive")
    for i in range(len(m.tags)):
        g = m.group(i)
        if g not in ("rmsh", "rmhg", "rmcs", "rmtr", "rmw ", "rmd ", "rmfl"):
            continue
        if level_only and i not in level:
            continue
        r = m.tag(m.tags[i][2], 0x44)
        d = ref(r, 0)
        if d is None:
            continue
        opts = [struct.unpack_from(">h", o, 0)[0] for o in m.block(r, 0x10, 2)]
        picks = []
        for k, (cn, ol) in enumerate(defn(d)):
            v = opts[k] if k < len(opts) else 0
            picks.append((cn, ol[v] if 0 <= v < len(ol) else ("?%d" % v, None), v))
        text = " ".join("%s=%s" % (c, o[0]) for c, o, _ in picks)
        hit = g == "rmcs" or any(t in text for t in INTEREST)
        if needle:
            hit = needle in m.names[i].lower()
        if not hit:
            continue
        print("=== %s %s%s" % (g, m.names[i], " [level]" if i in level else ""))
        print("definition:", m.names[ref(r, 0)])
        print("picks:", text)
        for c, o, v in picks:
            if o[1] is not None and (g == "rmcs" or c in ("self_illumination", "overlay", "edge_fade", "warp")) and o[0] not in ("off", "none"):
                print("  option %s=%s -> %s" % (c, o[0], m.names[o[1]]))
                for p in rmop(o[1]):
                    print("    rmop param %-28s %-6s extern=%d bitmap=%s real=%g int=%d color=%s" % (p[0], p[1], p[2], m.names[p[3]] if p[3] is not None else None, p[4], p[5], p[6]))
        for p in m.block(r, 0x1C, 0x3C):
            ptype = be32(p, 4)
            anim = be32(p, 0x30)
            print("  param %-30s %-6s bitmap=%s real=%g int=%d anim=%d" % (sid(be32(p, 0)), TYPES[ptype] if ptype < 6 else ptype, m.names[ref(p, 8)] if ref(p, 8) is not None else None, bef(p, 0x18), struct.unpack_from(">i", p, 0x1C)[0], anim))
            for a in m.block(p, 0x30, 0x24):
                print("      anim type=%d input=%s range=%s period=%g func=%s" % (be32(a, 0), sid(be32(a, 4)), sid(be32(a, 8)), bef(a, 0xC), m.tag(be32(a, 0x1C), be32(a, 0x10)).hex() if be32(a, 0x10) else ""))
        pp = m.block(r, 0x28, 0x84)
        if not pp:
            continue
        pp = pp[0]
        t = ref(pp, 0)
        print("  template:", m.names[t] if t is not None else None)
        tr = m.tag(m.tags[t][2], 0x84)
        fnames = [sid(be32(e, 0)) for e in m.block(tr, 0x48, 4)]
        tnames = [sid(be32(e, 0)) for e in m.block(tr, 0x6C, 4)]
        fv = m.block(pp, 0x1C, 0x10)
        tv = m.block(pp, 0x10, 0x18)
        print("  blend_mode:", struct.unpack_from(">i", pp, 0x68)[0])
        for n, v in zip(fnames, fv):
            print("    float %-32s (%g, %g, %g, %g)" % (n, bef(v, 0), bef(v, 4), bef(v, 8), bef(v, 12)))
        for n, v in zip(tnames, tv):
            print("    tex   %-32s %s xform=%d data=%#x" % (n, m.names[ref(v, 0)] if ref(v, 0) is not None else None, v[0x15] if v[0x15] < 128 else v[0x15] - 256, struct.unpack_from(">H", v, 0x16)[0]))
        for o in m.block(pp, 0x5C, 0x24):
            print("    overlay type=%d input=%s range=%s period=%g" % (be32(o, 0), sid(be32(o, 4)), sid(be32(o, 8)), bef(o, 0xC)))

        if want_ucode:
            pi = ref(tr, 0x10)
            pr = m.tag(m.tags[pi][2], 0x20)
            eps = [(e[0], e[1]) for e in m.block(pr, 0x4, 2)]
            shaders = m.block(pr, 0x14, 0x50)
            EPN = "default albedo static_default static_per_pixel static_per_vertex static_sh static_prt_ambient static_prt_linear static_prt_quadratic dynamic_light shadow_generate shadow_apply active_camo lightmap_debug_mode vertex_color_lighting water_tessellation water_shading dynamic_light_cinematic".split()
            wanted = [int(x) for x in os.environ.get("H3_EP", "1,3,5").split(",")]
            for epi in wanted:
                if epi >= len(eps):
                    continue
                st, cnt = eps[epi]
                for k in range(st, st + cnt):
                    e = shaders[k]
                    print("  --- pixel shader %s [%d] gprs=%d" % (EPN[epi], k, be32(e, 0x48)))
                    for c in m.block(e, 0x28, 8):
                        rs = c[7]
                        print("      ; %s %d..%d %s" % ("bifs"[rs & 3] if rs < 4 else "?", struct.unpack_from(">H", c, 4)[0], struct.unpack_from(">H", c, 4)[0] + c[6] - 1, sid(be32(c, 0))))
                    print(compiled_text(e, True))


if __name__ == "__main__":
    main()
