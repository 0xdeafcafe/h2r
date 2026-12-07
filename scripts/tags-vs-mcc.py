#!/usr/bin/env python3
"""Compare our tag definitions with the MCC PC tag layouts, names only.

    python3 scripts/tags-vs-mcc.py <mcc halo2_mcc dir> [--group char] [--apply] [-v]

The MCC layouts are the PC build. They are read for field names, enum and
flag names, block names and field order, never for sizes: every MCC struct
is laid out here with the Xbox widths (a block, tag reference or data
reference is 8 bytes, as in `defs.rs`), and an MCC struct is compared with
one of ours only when that Xbox-width size equals our element size. Nothing
from the MCC files is copied into the repo except the names `--apply`
writes. Our offsets and sizes are never changed.

Per group it reports:
  * unnamed:    our unknown/pad bytes that MCC names (scalar fields at the
                same offset and width are the ones `--apply` names)
  * enum/flags: values MCC names that we lack (`--apply` fills `_` holes
                and appends missing tail names) and names that disagree
  * conflicts:  our typed field and the MCC field at the same offset differ
                in width or kind (an Xbox vs PC layout disagreement)
  * blocks:     MCC blocks where we have none, and our blocks MCC lacks
  * sizes:      blocks whose size does not match any MCC layout (skipped)
"""
import argparse
import json
import os
import re
import sys
from collections import defaultdict

HERE = os.path.dirname(os.path.abspath(__file__))
DEFS = os.path.join(HERE, "..", "crates", "formats", "tag-defs-data", "defs")

# ---------------------------------------------------------------- our defs

TOK = re.compile(r'(?:[^\s"]|"(?:[^"\\]|\\.)*")+')


class Node:
    def __init__(self, file, line, indent, off, ty, name, words, params, meaning):
        self.file, self.line, self.indent = file, line, indent
        self.off, self.ty, self.name = off, ty, name
        self.words, self.params, self.meaning = words, params, meaning
        self.children = []
        self.size = None
        self.ref = None  # struct name for ty == struct


def num(s):
    return int(s, 16) if s.startswith("0x") else int(s)


def width(n):
    ty = n.ty
    if ty in ("unknown", "pad"):
        return num(n.words[0])
    if ty == "block":
        return 8
    if ty in ("tagref", "data"):
        return 8
    if ty in ("string", "datum", "raw", "rawsize", "word"):
        return 4
    if ty == "bsp":
        return 12
    m = re.match(r"(u|i)(8|16|32)(?:\[(\w+)\])?$", ty)
    if m:
        return int(m.group(2)) // 8 * (num(m.group(3)) if m.group(3) else 1)
    m = re.match(r"f32(?:\[(\w+)\])?$", ty)
    if m:
        return 4 * (num(m.group(1)) if m.group(1) else 1)
    m = re.match(r"(?:enum|flags)(8|16|32)$", ty)
    if m:
        return int(m.group(1)) // 8
    return None


class Defs:
    def __init__(self, path):
        self.path = path
        self.structs = {}  # name -> Node (header)
        self.groups = {}  # tag -> Node
        self.lines = {}  # file -> list of lines
        for f in sorted(os.listdir(path)):
            if f.endswith(".txt"):
                self.load(f)

    def load(self, f):
        with open(os.path.join(self.path, f)) as fh:
            lines = fh.read().split("\n")
        self.lines[f] = lines
        stack = []
        for i, raw in enumerate(lines):
            if not raw.strip() or raw.lstrip().startswith("#"):
                continue
            indent = len(raw) - len(raw.lstrip(" "))
            body, _, meaning = raw.strip().partition(" -- ")
            toks = TOK.findall(body)
            params = {}
            words = []
            for t in toks[1:] if indent == 0 else toks[3:]:
                if "=" in t and not t.startswith("0x"):
                    k, _, v = t.partition("=")
                    params[k] = v
                else:
                    words.append(t)
            if indent == 0:
                kind, name, size = toks[0], toks[1], num(toks[2])
                n = Node(f, i, 0, 0, kind, name, [], params, meaning)
                n.size = size
                (self.groups if kind == "group" else self.structs)[name] = n
                stack = [n]
                continue
            off, ty = num(toks[0]), toks[1]
            if ty in ("unknown", "pad"):
                name, rest = None, toks[2:]
            else:
                name, rest = toks[2], toks[3:]
            words, params = [], {}
            for t in rest:
                if "=" in t and not t.startswith("0x"):
                    k, _, v = t.partition("=")
                    params[k] = v
                else:
                    words.append(t)
            n = Node(f, i, indent, off, ty, name, words, params, meaning)
            if ty in ("unknown", "pad"):
                n.words = [toks[2]]
            if ty == "block":
                n.size = num(words[0])
            if ty == "struct":
                n.ref = words[0]
            while stack and stack[-1].indent >= indent:
                stack.pop()
            stack[-1].children.append(n)
            stack.append(n)

    def leaves(self, fields, base=0):
        """Flat (abs offset, node) with structs expanded; blocks stay leaves."""
        for n in fields:
            if n.ty == "struct":
                yield from self.leaves(self.structs[n.ref].children, base + n.off)
            else:
                yield base + n.off, n


# ---------------------------------------------------------------- MCC side

XBOX = {
    "real": 4, "real_fraction": 4, "angle": 4, "short_integer": 2,
    "long_integer": 4, "char_integer": 1, "short_enum": 2, "char_enum": 1,
    "long_enum": 4, "word_flags": 2, "long_flags": 4, "byte_flags": 1,
    "string_id": 4, "old_string_id": 4, "tag_reference": 8, "block": 8,
    "data": 8, "pointer": 4, "string": 32, "long_string": 256,
    "rgb_color": 4, "argb_color": 4, "real_rgb_color": 12,
    "real_argb_color": 16, "real_point_3d": 12, "real_vector_3d": 12,
    "real_euler_angles_3d": 12, "real_euler_angles_2d": 8,
    "real_plane_3d": 16, "real_plane_2d": 12, "real_quaternion": 16,
    "point_2d": 4, "real_point_2d": 8, "real_vector_2d": 8,
    "rectangle_2d": 8, "short_bounds": 4, "angle_bounds": 8,
    "real_bounds": 8, "fraction_bounds": 8, "tag": 4, "custom": 0,
    "terminator": 0, "vertex_buffer": None,
}
# our type word for a plain scalar MCC type (named only where width matches)
SCALAR = {
    "real": "f32", "real_fraction": "f32", "angle": "f32",
    "short_integer": "i16", "long_integer": "i32", "char_integer": "i8",
    "real_point_3d": "f32[3]", "real_vector_3d": "f32[3]",
    "real_euler_angles_3d": "f32[3]", "real_rgb_color": "f32[3]",
    "real_bounds": "f32[2]", "fraction_bounds": "f32[2]",
    "angle_bounds": "f32[2]", "real_point_2d": "f32[2]",
    "real_vector_2d": "f32[2]", "real_euler_angles_2d": "f32[2]",
    "real_argb_color": "f32[4]", "real_quaternion": "f32[4]",
    "real_plane_3d": "f32[4]", "real_plane_2d": "f32[3]",
    "point_2d": "i16[2]", "short_bounds": "i16[2]", "string": "u8[32]",
}
ENUMS = {"short_enum": "enum16", "char_enum": "enum8", "long_enum": "enum32"}
FLAGS = {"word_flags": "flags16", "long_flags": "flags32", "byte_flags": "flags8"}
PADS = ("pad", "useless_pad", "skip")
POINTERISH = ("tag_reference", "block", "data", "string_id", "old_string_id", "pointer")


RUST_KEYWORDS = set(
    "as break const continue crate else enum extern false fn for if impl in let loop "
    "match mod move mut pub ref return self static struct super trait true type unsafe "
    "use where while async await dyn box do final macro yield try abstract become "
    "override priv typeof unsized virtual".split()
)


def norm(s):
    return re.sub(r"[^a-z0-9]+", "_", (s or "").lower()).strip("_")


def good_name(s, value=False):
    """A field name, or with `value` an enum or flag value name. Value names
    are never Rust identifiers, so keywords (`static`) are kept."""
    n = norm(s)
    # padding and placeholder names carry no meaning
    if not n or re.match(r"(unused|padding|pad|reserved|useless|zzz|unknown)(\d|_|$)", n):
        return None
    if n[0].isdigit():
        n = "f_" + n
    # sim-tags emits a name as a Rust field, so keywords cannot be used
    if value:
        return n
    return {"type": "kind"}.get(n, n) if n not in RUST_KEYWORDS - {"type"} else None


class Mcc:
    def __init__(self, d):
        self.d = d
        self.structs = d["structs"]
        self.versions = d.get("struct_versions", {})
        self.memo = {}

    def candidates(self, name):
        """Struct names for a base name, latest first."""
        v = self.versions.get(name)
        if v:
            order = sorted(v, key=int, reverse=True)
            return [v[k] for k in order]
        return [name]

    def flat(self, sname, base=0, deep=True):
        """Leaves of a struct laid out with Xbox widths: (off, size, field).
        Embedded structs are expanded when `deep`, else kept as one leaf.
        Returns (leaves, size) or None when a width is unknown."""
        key = (sname, base, deep)
        if key in self.memo:
            return self.memo[key]
        out, off = [], base
        for f in self.structs[sname]["fields"]:
            t = f["type"]
            if t == "terminator":
                continue
            if t in PADS:
                n = f["definition"]
                out.append((off, n, f))
                off += n
            elif t == "struct":
                sub = self.pick_any(f["definition"])
                if sub is None:
                    self.memo[key] = None
                    return None
                leaves, size = self.flat(sub, off) or (None, None)
                if leaves is None:
                    self.memo[key] = None
                    return None
                if deep:
                    out += leaves
                else:
                    out.append((off, size, f))
                off += size
            elif t == "array":
                a = self.d["arrays"][f["definition"]]
                sub = self.pick_any(a["struct"])
                if sub is None:
                    self.memo[key] = None
                    return None
                for _ in range(a["count"]):
                    r = self.flat(sub, off)
                    if r is None:
                        self.memo[key] = None
                        return None
                    out += r[0]
                    off += r[1]
            else:
                w = XBOX.get(t)
                if w is None:
                    self.memo[key] = None
                    return None
                out.append((off, w, f))
                off += w
        self.memo[key] = (out, off - base)
        return self.memo[key]

    def pick_any(self, base):
        c = self.candidates(base)
        c = [x for x in c if x in self.structs]
        return c[0] if c else None

    def pick(self, base, size):
        for c in self.candidates(base):
            if c in self.structs:
                r = self.flat(c)
                if r and r[1] == size:
                    return c
        return None

    def block_struct(self, f):
        b = self.d["blocks"].get(f["definition"])
        return b["struct"] if b else None


# ---------------------------------------------------------------- compare
#
# Offsets are not comparable: the PC layouts carry padding the Xbox cache
# lacks. Each element (a group root or a block's element) is aligned with an
# MCC struct as two sequences of fields, in order, by kind and width. A span
# of our `unknown` bytes is named only when the MCC fields that follow the
# last matched field add up to exactly the span's width and the next field
# after it matches again.


class Report:
    def __init__(self):
        self.lines = defaultdict(list)
        self.splits = defaultdict(list)  # (file,line) -> [proposal]
        self.enums = defaultdict(list)  # (file,line) -> [(key, names)]
        self.counts = defaultdict(int)

    def add(self, group, kind, text):
        self.lines[group].append((kind, text))
        self.counts[kind] += 1


def mcc_enum(m, f):
    return m.d["enums_flags"].get(f.get("definition"), {}).get("options", [])


def mkind(t):
    if t in ("real", "real_fraction", "angle") or t.startswith("real_") and t not in ("real_rgb_color",) or t == "angle_bounds":
        return "float"
    if t == "real_rgb_color":
        return "float"
    if t == "block":
        return "block"
    if t == "tag_reference":
        return "ref"
    if t == "data":
        return "data"
    if t in ("string_id", "old_string_id"):
        return "sid"
    return "int"


def okind(n):
    t = n.ty
    if t == "struct":
        return "struct"
    if t == "block":
        return "block"
    if t == "tagref":
        return "ref"
    if t == "data":
        return "data"
    if t == "string":
        return "sid"
    if t.startswith("f32"):
        return "float"
    return "int"


def mleaves(m, cname):
    """Leaves of an MCC struct: (class, width, field); pads are ("pad", n, f)."""
    res = m.flat(cname, 0, False)
    if res is None:
        return None
    return [("pad" if f["type"] in PADS else "f", w, f) for _, w, f in res[0] if f["type"] != "custom" and (w > 0 or f["type"] in PADS)]


class Result:
    def __init__(self):
        self.score = 0
        self.events = []  # (kind, text)
        self.splits = []  # (file, line, proposal)
        self.enums = []  # (file, line, key, names)

    def absorb(self, r):
        self.score += r.score
        self.events += r.events
        self.splits += r.splits
        self.enums += r.enums


def align(defs, m, path, fields, cands):
    """Best alignment of `fields` against the candidate MCC structs."""
    best = None
    for c in cands:
        if c not in m.structs:
            continue
        ml = mleaves(m, c)
        if ml is None:
            continue
        r = align_one(defs, m, path, fields, ml, c)
        if best is None or r.score > best.score:
            best = r
    return best


def span_take(M, j, need):
    """Smallest k with the widths of M[j:k] summing to need (pads counted,
    then pads counted as nothing). Returns (k, counted) or None."""
    for with_pads in (True, False):
        acc, k = 0, j
        while k < len(M) and acc < need:
            kind, w, _ = M[k]
            acc += w if (with_pads or kind != "pad") else 0
            k += 1
        if acc == need and k > j:
            return k, with_pads
    return None


def compat(n, leaf):
    kind, w, f = leaf
    if kind == "pad":
        return False
    if n.ty == "struct" or f["type"] == "struct":
        return n.ty == "struct" and f["type"] == "struct"
    return okind(n) == mkind(f["type"]) and width(n) == XBOX[f["type"]]


def align_one(defs, m, path, fields, M, cname):
    res = Result()
    own = Result()  # this element's own proposals, kept only if it aligns well
    lg = lc = 0
    O = [(n.off, n) for n in fields]
    taken = {n.name for _, n in O if n.name}
    # drop our pads: zero in retail, they match nothing
    O = [(o, n) for o, n in O if n.ty != "pad"]
    i = j = 0
    while i < len(O):
        o, n = O[i]
        while j < len(M) and M[j][0] == "pad" and n.ty != "unknown":
            j += 1
        if n.ty == "unknown":
            w = width(n)
            take = span_take(M, j, w)
            nxt = O[i + 1][1] if i + 1 < len(O) else None
            if take:
                k, with_pads = take
                kk = k
                while kk < len(M) and M[kk][0] == "pad":
                    kk += 1
                ok = (nxt is None and kk >= len(M)) or (nxt is not None and (nxt.ty == "unknown" or (kk < len(M) and compat(nxt, M[kk]))))
                if ok:
                    pieces, off = [], n.off
                    for kind, mw, f in M[j:k]:
                        t = f["type"]
                        if kind == "pad":
                            if with_pads:
                                off += mw
                            continue
                        nm = good_name(f.get("name"))
                        if nm and nm in taken:
                            q = 2
                            while f"{nm}_{q}" in taken:
                                q += 1
                            nm = f"{nm}_{q}"
                        if nm and (t in SCALAR or t in ENUMS or t in FLAGS):
                            taken.add(nm)
                        if t in SCALAR or t in ENUMS or t in FLAGS:
                            if nm:
                                pieces.append((off, mw, f, nm, [good_name(x, True) or "_" for x in mcc_enum(m, f)]))
                                own.events.append(("unnamed",f"{path} @{off:#x}: unknown -> {t} {nm}"))
                        elif t == "block":
                            res.events.append(("blocks", f"{path} @{off:#x}: MCC block '{f.get('name')}' (max {m.d['blocks'].get(f['definition'], {}).get('max_count')}) inside our unknown span"))
                        elif t in POINTERISH:
                            res.events.append(("conflicts", f"{path} @{off:#x}: MCC {t} '{f.get('name')}' inside our unknown span"))
                        off += mw
                    res.score += 1
                    lg += 1
                    if pieces:
                        if n.meaning:
                            res.events.append(("conflicts", f"{path} @{n.off:#x}: unknown span has evidence text, left alone ({len(pieces)} MCC names)"))
                        else:
                            own.splits.append((n.file, n.line, (n.off, n.off + w, pieces, n.indent)))
                    j = k
                    i += 1
                    continue
            # no exact fit: skip the span, keep rough sync by width
            acc, k = 0, j
            while k < len(M) and acc < w:
                acc += M[k][1] if M[k][0] != "pad" else 0
                k += 1
            res.events.append(("conflicts", f"{path} @{n.off:#x}: unknown {w:#x} bytes, MCC next {[(x[2].get('name'), x[1]) for x in M[j:k + 1] if x[0] != 'pad'][:5]} does not tile it"))
            res.score -= 1
            lc += 1
            j = k
            i += 1
            continue
        # typed leaf
        if j < len(M) and compat(n, M[j]):
            matched = M[j]
        else:
            matched = None
            for d in range(1, 7):
                if j + d < len(M) and compat(n, M[j + d]):
                    nxt_ok = i + 1 >= len(O) or O[i + 1][1].ty == "unknown" or any(compat(O[i + 1][1], M[q]) for q in range(j + d + 1, min(j + d + 3, len(M))))
                    if nxt_ok:
                        res.events.append(("conflicts", f"{path}: MCC has {[(x[2].get('name'), x[2]['type']) for x in M[j:j + d] if x[0] != 'pad']} before our '{n.name}'"))
                        res.score -= 1
                        lc += 1
                        j += d
                        matched = M[j]
                        break
        if matched is None:
            cur = M[j][2] if j < len(M) else None
            res.events.append(("conflicts", f"{path} @{n.off:#x}: ours {n.ty} '{n.name}', MCC {cur['type'] + ' ' + str(cur.get('name')) if cur else 'end'}"))
            res.score -= 1
            lc += 1
            nn = O[i + 1][1] if i + 1 < len(O) else None
            if not (nn is not None and j < len(M) and nn.ty != "unknown" and compat(nn, M[j])):
                j += 1
            i += 1
            continue
        res.score += 1
        lg += 1
        f = matched[2]
        t = f["type"]
        if n.ty == "block":
            sub = m.block_struct(f)
            if sub:
                r = align(defs, m, f"{path}.{n.name}", n.children, m.candidates(sub))
                if r:
                    res.absorb(r)
        elif n.ty == "struct":
            r = align(defs, m, f"{path}.{n.name}", defs.structs[n.ref].children, m.candidates(f["definition"]))
            if r:
                res.absorb(r)
        elif n.ty.startswith(("enum", "flags")) and (t in ENUMS or t in FLAGS) and (n.ty.startswith("enum") == (t in ENUMS)):
            enum_event(own, m, path, n, f)
        elif n.ty.startswith(("enum", "flags")) != (t in ENUMS or t in FLAGS):
            res.events.append(("typing",f"{path} @{n.off:#x}: ours {n.ty} '{n.name}', MCC {t} '{f.get('name')}'"))
        j += 1
        i += 1
    for kind, w, f in M[j:]:
        if kind != "pad" and f["type"] == "block":
            res.events.append(("blocks", f"{path}: MCC block '{f.get('name')}' (max {m.d['blocks'].get(f['definition'], {}).get('max_count')}) after our last field"))
    # adopt names only from an element that lines up well with its MCC struct
    if lg >= 1 and lc * 4 <= lg:
        res.splits += own.splits
        res.enums += own.enums
        res.events += own.events
    else:
        for k, t in own.events:
            res.events.append((k + "-skipped", t))
        if own.splits or own.enums:
            res.events.append(("conflicts", f"{path}: aligns poorly ({lg} matches, {lc} conflicts), names not adopted"))
    return res


def enum_event(res, m, path, n, f):
    key = "values" if n.ty.startswith("enum") else "bits"
    mine = n.params.get(key, "")
    mine = mine.split("|") if mine else []
    theirs = [good_name(x, True) or "_" for x in mcc_enum(m, f)]
    while theirs and theirs[-1] == "_":
        theirs.pop()
    new = list(mine)
    for i, nm in enumerate(theirs):
        if i < len(new):
            if new[i] in ("_", "") and nm != "_":
                new[i] = nm
            elif nm != "_" and norm(new[i]) != nm:
                res.events.append(("enums", f"{path}.{n.name} [{i}]: ours '{new[i]}', MCC '{nm}'"))
        else:
            new.append(nm)
    real = [x for x in new if x != "_"]
    if new == mine:
        return
    if len(set(real)) != len(real):
        res.events.append(("enums", f"{path}.{n.name}: adopting MCC names would duplicate one, skipped"))
    elif "runtime" in n.params or re.search(r"\bE 0x", n.meaning) or n.meaning.startswith("E "):
        res.events.append(("enums", f"{path}.{n.name}: has E evidence or runtime mark, left alone"))
    else:
        res.enums.append((n.file, n.line, key, new))
        res.events.append(("enums", f"{path}.{n.name}: {len(mine)} -> {len(new)} names"))


# ---------------------------------------------------------------- apply


def apply(defs, rep, path, only_dry):
    edits = defaultdict(dict)  # file -> line -> [new lines]
    skipped = 0
    for (f, ln), props in rep.splits.items():
        sig = lambda p: [(x[0], x[1], x[3]) for x in p[2]]
        if any(sig(p) != sig(props[0]) for p in props):
            skipped += 1
            continue
        lo, hi, pieces, indent = props[0]
        pad = " " * indent
        out, cur = [], lo
        for oo, ww, mf, nm, opts in sorted(pieces, key=lambda p: p[0]):
            if oo < cur:
                continue
            if oo > cur:
                out.append(f"{pad}{cur:#x} unknown {oo - cur:#x}")
            t = mf["type"]
            if t in SCALAR:
                out.append(f"{pad}{oo:#x} {SCALAR[t]} {nm}")
            else:
                key = "values" if t in ENUMS else "bits"
                vals = list(opts)
                while vals and vals[-1] == "_":
                    vals.pop()
                real = [x for x in vals if x != "_"]
                if len(set(real)) != len(real) or not vals:
                    out.append(f"{pad}{oo:#x} u{ww * 8} {nm}")
                else:
                    out.append(f"{pad}{oo:#x} {(ENUMS | FLAGS)[t]} {nm} {key}={'|'.join(vals)}")
            cur = oo + ww
        if cur < hi:
            out.append(f"{pad}{cur:#x} unknown {hi - cur:#x}")
        edits[f][ln] = out
    for (f, ln), props in rep.enums.items():
        if ln in edits[f]:
            continue
        if any(p != props[0] for p in props):
            skipped += 1
            continue
        key, new = props[0]
        line = defs.lines[f][ln]
        val = f"{key}={'|'.join(new)}"
        if f" {key}=" in line:
            line = re.sub(rf" {key}=\S*", " " + val, line, count=1)
        elif " -- " in line:
            line = line.replace(" -- ", f" {val} -- ", 1)
        else:
            line += " " + val
        edits[f][ln] = [line]
    for f, e in edits.items():
        out = []
        for i, l in enumerate(defs.lines[f]):
            out += e.get(i, [l])
        if not only_dry:
            with open(os.path.join(path, f), "w") as fh:
                fh.write("\n".join(out))
    return sum(len(e) for e in edits.values()), skipped


# ---------------------------------------------------------------- main


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("mcc")
    ap.add_argument("--group")
    ap.add_argument("--apply", action="store_true")
    ap.add_argument("-v", action="store_true")
    a = ap.parse_args()
    defs = Defs(DEFS)
    meta = json.load(open(os.path.join(a.mcc, "_meta.json")))["tag_index"]
    bycode = {}
    for code, name in meta.items():
        bycode[code] = name
        bycode[re.sub(r"[^A-Za-z0-9 ]", "_", code)] = name
    for k in list(bycode):
        if len(k) == 4:
            bycode[k.encode().hex()] = bycode[k]
    rep = Report()
    unmatched = []
    for tag, g in sorted(defs.groups.items()):
        if a.group and tag != a.group:
            continue
        name = bycode.get(tag)
        p = os.path.join(a.mcc, f"{name}.json") if name else None
        if not p or not os.path.exists(p):
            unmatched.append(tag)
            continue
        d = json.load(open(p))
        m = Mcc(d)
        bname = d["block"]
        root = d["blocks"].get(bname, {}).get("struct") or bname + "_struct"
        if root not in m.structs and root + "__v0" not in m.structs:
            root = next((s for s in m.structs if s.startswith(bname)), None)
        if root is None:
            unmatched.append(tag)
            continue
        r = align(defs, m, tag, g.children, m.candidates(root))
        if r is None:
            unmatched.append(tag)
            continue
        for kind, text in r.events:
            rep.add(tag, kind, text)
        for f, ln, p in r.splits:
            rep.splits[(f, ln)].append(p)
        for f, ln, key, new in r.enums:
            rep.enums[(f, ln)].append((key, new))
    for tag, items in sorted(rep.lines.items()):
        print(f"== {tag}")
        for kind, text in items:
            print(f"  {kind:9} {text}")
    print("\ntotals:", dict(rep.counts))
    print("groups without an MCC layout:", " ".join(unmatched) or "none")
    if a.apply:
        n, skipped = apply(defs, rep, DEFS, False)
        print(f"applied: {n} line edits, {skipped} shared-struct edits skipped")
    return rep, defs


if __name__ == "__main__":
    main()
