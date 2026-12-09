#!/usr/bin/env python3
"""Where a Halo 3 level's tag memory goes, read from the tag store alone.

    python3 -I scripts/h3-tag-memory.py snowbound [--store DIR]

Prints, for the level `<stem>` of the store (`<store>/tags/halo3/levels/<stem>.toml`):

1. the closure of its scenario and the globals, tag bytes by group, as the
   store holds them (an estimate of ordinary metadata: the node bytes of each
   tag, without the per-build sound gestalt, alignment or the index);
2. the same closure with the `halo3` sandbox's swaps for the roles the level
   reaches (weapons, vehicles, equipment, the multiplayer Spartan and Elite),
   an emulation of `level_sandbox::build_file(.., "halo3")`;
3. the structure BSP's bytes by root block (the BSP region of the map).

Read only; no game and no cargo. Notes using it:
docs/games/h3/notes/2026-12-09-snowbound-halo3-tag-memory.md
"""
import collections
import hashlib
import os
import re
import struct
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
args = sys.argv[1:]
store = os.path.expanduser("~/Library/Application Support/h2recomp/data/tags")
if "--store" in args:
    i = args.index("--store")
    store = args[i + 1]
    del args[i : i + 2]
stem = args[0] if args else "snowbound"
TAGS = store + "/tags"
variants = {}
for line in open(f"{store}/halo3/levels/{stem}.toml"):
    m = re.match(r"'([^:']{4}):(.*)' = \"([0-9a-f]+)\"", line.rstrip("\n"))
    if m:
        variants[(m.group(1), m.group(2))] = m.group(3)


def path_of(g, p):
    base = TAGS + "/" + p.replace("\\", "/") + "." + g
    h = variants.get((g, p))
    if h and os.path.exists(base + "~" + h):
        return base + "~" + h
    return base if os.path.exists(base) else None


class Tag:
    """The loose tag file (crates/formats/tags/src/repo/format.rs)."""

    def __init__(self, b):
        self.b = b
        pos = 16
        n = struct.unpack_from("<I", b, pos)[0]
        pos += 4
        strs = []
        for _ in range(n):
            ln = struct.unpack_from("<H", b, pos)[0]
            strs.append(b[pos + 2 : pos + 2 + ln].decode("utf8", "replace"))
            pos += 2 + ln
        self.alias = struct.unpack_from("<H", b, 6)[0] == 1
        self.refs, self.nodes, self.fix, self.data = [], [], [], b""
        if self.alias:
            return
        n = struct.unpack_from("<I", b, pos)[0]
        pos += 4
        for _ in range(n):
            g, pi = struct.unpack_from("<II", b, pos)
            pos += 8
            self.refs.append((struct.pack("<I", g)[::-1].decode("latin1"), strs[pi]))
        n = struct.unpack_from("<I", b, pos)[0]
        pos += 4 + n * 44  # raws
        n = struct.unpack_from("<I", b, pos)[0]
        pos += 4 + n * 4  # losses
        n = struct.unpack_from("<I", b, pos)[0]
        pos += 4
        self.nodes = [struct.unpack_from("<6I", b, pos + i * 24) for i in range(n)]
        pos += n * 24
        n = struct.unpack_from("<I", b, pos)[0]
        pos += 4
        self.fix = [struct.unpack_from("<IBxxxI", b, pos + i * 12) for i in range(n)]
        pos += n * 12
        self.data = b[pos + 4 :]

    def size(self):
        return sum(c * es for (_, c, es, _, _, _) in self.nodes)


cache = {}


def load(k):
    f = path_of(*k)
    if not f:
        return None
    if f not in cache:
        cache[f] = Tag(open(f, "rb").read())
    return cache[f]


def closure(roots, swap):
    seen, stack = {}, list(roots)
    while stack:
        k = stack.pop()
        k = swap.get(k, k)
        if k in seen:
            continue
        t = load(k)
        seen[k] = None if t is None else t.size()
        if t is not None:
            stack.extend(r for r in t.refs if swap.get(r, r) not in seen)
    return seen


def rows(path):
    out = {}
    for line in open(path):
        m = re.match(r"\s+([a-z0-9_.]+):\s*\{\s*group:\s*(\w+),\s*path:\s*'([^']*)'", line)
        if m:
            out[m.group(1)] = (m.group(2), m.group(3))
    return out


def report(title, seen):
    by, cnt = collections.Counter(), collections.Counter()
    for (g, _), s in seen.items():
        by[g] += s or 0
        cnt[g] += 1
    print(f"\n{title}: {len(seen)} tags, {sum(by.values()):#x} bytes, "
          f"without the sbsp {sum(by.values()) - by['sbsp']:#x}")
    for g, s in by.most_common(10):
        print(f"  {g} {cnt[g]:5d} tags {s:#9x}")


roots = [("scnr", f"halo3\\levels\\multi\\{stem}\\{stem}"), ("matg", "globals\\globals")]
base = closure(roots, {})
report("closure as stored (the level's own items)", base)

h2 = rows(ROOT + "/content/core/sandboxes/halo2.sandbox.yaml")
h3 = rows(ROOT + "/content/halo3/sandboxes/halo3.sandbox.yaml")
by_h2 = collections.defaultdict(list)
for role, key in h2.items():
    by_h2[key].append(role)
swap = {}
for key, rs in by_h2.items():
    if key in base:
        for r in rs:
            if r in h3:
                swap[key] = h3[r]
swap[("bipd", "objects\\characters\\masterchief\\masterchief_mp")] = (
    "bipd", "halo3\\objects\\characters\\masterchief\\mp_masterchief\\mp_masterchief")
swap[("bipd", "objects\\characters\\elite\\elite_mp")] = (
    "bipd", "halo3\\objects\\characters\\elite\\mp_elite\\mp_elite")
extra = [("nhdt", "halo3\\ui\\chud\\scoreboard_h3_hud"), ("matg", "halo3\\globals\\materials"),
         ("matg", "halo3\\globals\\globals")]
swapped = closure(roots + extra, swap)
report("closure with the halo3 sandbox's swaps", swapped)
folders = collections.Counter()
for (g, p), s in swapped.items():
    if s and p.startswith("halo3\\objects\\"):
        folders["\\".join(p.split("\\")[2:4])] += s
print("  halo3 objects by folder:", ", ".join(f"{k} {v:#x}" for k, v in folders.most_common(8)))

# The BSP region: the sbsp's bytes by root block.
t = load(("sbsp", f"halo3\\levels\\multi\\{stem}\\{stem}"))
sys.setrecursionlimit(100000)
kids = lambda i: [(fx[0], fx[2]) for fx in t.fix[t.nodes[i][4] : t.nodes[i][4] + t.nodes[i][5]] if fx[1] in (0, 1)]
sub = lambda i: t.nodes[i][1] * t.nodes[i][2] + sum(sub(v) for _, v in kids(i))
names = {0x138: "instanced_geometry_definitions", 0x14: "collision_bsp", 0x4c: "data_4c", 0x1e0: "level mopp",
         0x2c: "structure_leaves", 0x140: "instanced_geometry_instances", 0x9c: "clusters"}
print(f"\nthe sbsp, {sub(0):#x} bytes (the BSP region of the map), by root block:")
for s, off in sorted(((sub(v), off) for off, v in kids(0)), reverse=True)[:6]:
    print(f"  +{off:#x} {names.get(off, '?'):32s} {s:#9x}")
