#!/usr/bin/env python3
"""HaloScript builtin generator (docs/formats/hs/hs_vm.md, "The generator").

Reads the retail evaluator of each builtin gap, classifies its shape from the
disassembly and emits the Rust for the shapes that are mechanical:

  sim-script  natives/generated.rs   Spec, body and `GeneratedHost` trait method
  engine      hs_runtime/host/generated.rs   the `GuestHost` impl
  sim-bridge  hs_differential/builtins/generated_cases.rs   the argument sets
  sim-script  natives/guest_calls.rs   the guest calls and their evaluator table

An evaluator is `unpack + one call`: it unpacks its arguments (`0x209d50`),
loads them from the unpacked cells, calls one leaf and answers (`0x209ae0`).
The shapes:

  rust-leaf   the leaf has a hand-written port (`fn leaf_<addr>` in
              engine/src/hs_runtime/host/leaves.rs): emitted and run.
  guest-call  the leaf has no port: emitted as a guest call (`SoundCall`) in
              sim-script natives/guest_calls.rs, when every input is a cell
              or a constant and the leaf reads no other register.
  guest-leaf  the leaf has no port and the guest call would guess: hand-port.
  store       unpack + stores to a global or a field: hand-port.
  other       a branch, an unknown instruction, several calls: hand-port.

The report ends with the hand-port list (address, name, reason).

Usage:
  scripts/hs-gen.py                 report the shapes of the census's gaps
  scripts/hs-gen.py --emit          write the three generated files
  scripts/hs-gen.py --eval 0x2a2280=cinematic_lighting_set_primary_light ...
                                    add evaluators the census does not reach
  scripts/hs-gen.py --drop 0x2a2280 leave an evaluator out (one whose cases
                                    did not match its lifted evaluator)

Needs `h2` on PATH, `$H2_XBE` (the disc's default.xbe) and, for the gap list,
the disc (`python3 scripts/crash-census.py` reads the same).
"""

import argparse
import importlib.util
import os
import re
import struct
import subprocess
import sys
from collections import defaultdict

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RW = os.path.join(REPO, "crates", "rewrites")
OUT_NATIVES = os.path.join(RW, "sim-script/src/natives/generated.rs")
OUT_HOST = os.path.join(RW, "engine/src/hs_runtime/host/generated.rs")
OUT_CASES = os.path.join(RW, "sim-bridge/src/sim_native/hs_differential/builtins/generated_cases.rs")
LEAVES = os.path.join(RW, "engine/src/hs_runtime/host/leaves.rs")
DROPPED = os.path.join(REPO, "scripts/hs-gen-dropped.txt")

FUNCTION_TABLE = 0x4744E0
TYPE_NAMES = 0x46FF00
UNPACK = 0x209D50
ANSWER = 0x209AE0


# ------------------------------------------------------------------ the image

class Xbe:
    def __init__(self, path):
        self.path = path
        self.data = open(path, "rb").read()
        x = self.data
        base, = struct.unpack_from("<I", x, 0x104)
        n, = struct.unpack_from("<I", x, 0x11C)
        sh, = struct.unpack_from("<I", x, 0x120)
        self.secs = [struct.unpack_from("<5I", x, sh - base + i * 56)[1:] for i in range(n)]

    def read(self, va, n):
        for sva, vs, ra, _rs in self.secs:
            if sva <= va < sva + vs:
                return self.data[ra + va - sva: ra + va - sva + n]
        raise KeyError(hex(va))

    def u32(self, va):
        return struct.unpack("<I", self.read(va, 4))[0]

    def cstr(self, va):
        b = self.read(va, 64)
        return b.split(b"\0")[0].decode()

    def catalog(self):
        """index -> (return type name, [parameter type names], evaluator)."""
        types = [self.cstr(self.u32(TYPE_NAMES + 4 * i)) for i in range(62)]
        out = {}
        for i in range(911):
            d = self.u32(FUNCTION_TABLE + 4 * i)
            h = self.read(d, 14)
            ret, = struct.unpack_from("<H", h, 0)
            ev, = struct.unpack_from("<I", h, 4)
            count, = struct.unpack_from("<H", h, 12)
            ps = struct.unpack("<%dH" % count, self.read(d + 14, 2 * count)) if count else ()
            out[i] = (types[ret], [types[p] for p in ps], ev)
        return out


def xbe_path():
    p = os.environ.get("H2_XBE")
    if p:
        return p
    d = os.environ.get("H2_DISC")
    if d:
        cand = os.path.join(os.path.dirname(os.path.realpath(d)), "default.xbe")
        if os.path.exists(cand):
            return cand
    cand = os.path.join(REPO, "disc/default.xbe")
    return cand if os.path.exists(cand) else None


def disasm(xbe, addr, n=60):
    r = subprocess.run(["h2", "disasm", xbe, hex(addr), str(n)], capture_output=True, text=True)
    out = []
    for line in r.stdout.splitlines():
        m = re.match(r"0x([0-9a-f]+)\s+([0-9a-f]+)\s+(.*)$", line)
        if m:
            out.append((int(m.group(1), 16), m.group(3).strip()))
    return out


# --------------------------------------------------------------- the analysis

def num(s):
    s = s.strip()
    if s.lower().endswith("h"):
        return int(s[:-1], 16)
    return int(s, 16) if s.lower().startswith("0x") else int(s)


XMM = tuple(f"xmm{i}" for i in range(8))
REGS32 = ("eax", "ecx", "edx", "ebx", "esi", "edi")
SUB = {"al": "eax", "cl": "ecx", "dl": "edx", "bl": "ebx", "ax": "eax", "cx": "ecx", "dx": "edx", "bx": "ebx",
       "si": "esi", "di": "edi"}
MEM = re.compile(r"^(?:(byte|word|dword) ptr )?\[(?:(\w+))?(?:\+(\w+h?))?(?:([+-])([0-9a-f]+h))?\]$", re.I)


def parse_mem(s):
    """`[reg+off]` or `[abs]` -> (width|None, base reg|None, offset)."""
    m = re.match(r"^(?:(byte|word|dword) ptr )?\[(.*)\]$", s.strip())
    if not m:
        return None
    w = {"byte": 1, "word": 2, "dword": 4, None: None}[m.group(1)]
    body = m.group(2)
    if "*" in body:
        return None
    base, off = None, 0
    for tok in re.findall(r"[+-]?[0-9a-zA-Z]+", body):
        sign = -1 if tok.startswith("-") else 1
        t = tok.lstrip("+-")
        if t in REGS32 or t == "esp":
            base = t
        else:
            off += sign * num(t)
    return w, base, off


def analyse(lines):
    """Walk an evaluator linearly: the unpack, the loads, the calls, the answer.
    Returns a dict, or {"shape": "other", "why": ...}."""
    regs = {r: ("init",) for r in REGS32 + XMM}
    stack = []
    slots = {}
    unpacked = False
    calls = []
    stores = []
    answer = None
    dirty = set()
    prev = ""
    start = lines[0][0] if lines else 0  # the marshal code: after the unpack, else the entry
    take_start = False
    for addr, text in lines:
        if take_start:
            start, take_start = addr, False
        mn, _, rest = text.partition(" ")
        ops = [o.strip() for o in re.split(r",(?![^\[]*\])", rest)] if rest else []

        def other(why):
            return {"shape": "other", "why": f"{addr:#x} {text}: {why}"}

        if mn in ("int3",):
            break
        if mn == "ret":
            break
        if mn == "push":
            v = ops[0]
            dirty.discard(v)  # a pushed register is a stack argument, not a register input
            if v in REGS32:
                stack.append(("slot",) if regs[v] == ("init",) else regs[v])
            elif re.match(r"^[0-9a-f]+h?$", v, re.I):
                stack.append(("const", num(v)))
            else:
                return other("push operand")
            prev = mn
            continue
        if mn == "pop":
            if stack:
                stack.pop()
            regs[ops[0]] = ("unk",)
            continue
        if mn == "call":
            target = num(ops[0])
            if target == UNPACK:
                unpacked = True
                take_start = True
                del stack[-4:]
                regs["eax"] = ("p",)
            elif target == ANSWER:
                answer = regs["eax"]
            else:
                args = [v for v in stack if v != ("slot",)]
                inputs = {r: regs[r] for r in ("ecx", "edx", "eax", "esi", "edi", "ebx") + XMM if r in dirty and regs[r][0] in ("arg", "const")}
                calls.append({"to": target, "stack": args, "regs": inputs, "site": addr})
                regs["eax"] = ("res",)
                regs["ecx"] = regs["edx"] = ("unk",)
                stack = [v for v in stack if v == ("slot",)]
            continue
        if mn in ("test", "cmp"):
            prev = text
            continue
        if mn in ("je", "jne", "jz", "jnz"):
            if prev.startswith("test eax,eax") or prev.startswith("test eax, eax"):
                continue
            return other("branch")
        if mn in ("movss", "movd") and len(ops) == 2 and ops[0].startswith("xmm") and "[" in ops[1]:
            # a real argument loaded into an SSE register the leaf takes it in
            mem = parse_mem(ops[1])
            if mem is None or mem[1] is None or regs[mem[1]] != ("p",):
                return other("xmm source")
            regs[ops[0]] = ("arg", mem[2], 4, False)
            dirty.add(ops[0])
            prev = mn
            continue
        if mn in ("movsx", "movzx", "mov"):
            if len(ops) != 2:
                return other("operands")
            d, s = ops
            dreg = SUB.get(d, d)
            dw = {"al": 1, "cl": 1, "dl": 1, "bl": 1, "ax": 2, "cx": 2, "dx": 2, "bx": 2, "si": 2, "di": 2}.get(d)
            if d in REGS32 or d in SUB:
                dirty.add(dreg)
                mem = parse_mem(s) if "[" in s else None
                if "[" in s and mem is None:
                    regs[dreg] = ("unk",)  # the descriptor lookup `[eax*4+table]`
                elif mem is not None:
                    w, base, off = mem
                    if base == "esp":
                        # a stack slot: the prologue's (unk) or a spilled answer
                        key = (len(stack), s.split("[", 1)[1])
                        regs[dreg] = slots.get(key, ("unk",))
                    elif base is not None and regs[base] == ("p",):
                        width = w or dw or 4
                        regs[dreg] = ("arg", off, width, mn == "movsx")
                    elif base is None:
                        regs[dreg] = ("global", off, w or dw or 4)
                    else:
                        regs[dreg] = ("field", regs[base], off, w or dw or 4)
                elif s in REGS32 or s in SUB:
                    regs[dreg] = narrow(regs[SUB.get(s, s)], s)
                elif re.match(r"^-?[0-9a-f]+h?$", s, re.I):
                    regs[dreg] = ("const", num(s) if not s.startswith("-") else -num(s[1:]))
                else:
                    return other("mov source")
                continue
            # a store
            mem = parse_mem(d)
            if mem is None:
                return other("store target")
            w, base, off = mem
            src = narrow(regs[SUB.get(s, s)], s) if (s in REGS32 or s in SUB) else ("const", num(s))
            if base == "esp":
                slots[(len(stack), d.split("[", 1)[1])] = src if src[0] != "init" else ("unk",)
                if s in ("al", "ax", "cl"):
                    slots[(len(stack), d.split("[", 1)[1])] = src
                continue
            stores.append({"base": (regs[base] if base else None), "off": off, "w": w, "src": src})
            continue
        if mn == "xor" and len(ops) == 2 and ops[0] == ops[1]:
            regs[SUB.get(ops[0], ops[0])] = ("const", 0)
            dirty.add(SUB.get(ops[0], ops[0]))
            continue
        if mn == "lea":
            regs[ops[0]] = ("unk",)
            continue
        if mn == "or" and len(ops) == 2 and ops[1].lower() == "0ffffffffh":
            regs[SUB.get(ops[0], ops[0])] = ("const", 0xFFFFFFFF)
            dirty.add(SUB.get(ops[0], ops[0]))
            continue
        return other(f"mnemonic {mn}")
    nleaf = len(calls)
    if nleaf == 1 and not stores:
        shape = "leaf"
    elif nleaf == 0 and stores:
        shape = "store"
    else:
        return {"shape": "other", "why": f"{nleaf} calls, {len(stores)} stores"}
    return {"shape": shape, "calls": calls, "stores": stores, "answer": answer, "unpacked": unpacked, "start": start}


def narrow(v, s):
    """A leaf's answer read through `al`/`ax` keeps its width: ("res", 1|2)."""
    if v == ("res",) and s in SUB:
        return ("res", 1 if s.endswith("l") else 2)
    return v


# -------------------------------------------------------------------- the rust

RUST_OF_WIDTH = {1: "u8", 2: "u16", 4: "u32"}


def snake(s):
    return re.sub(r"\W", "_", s)


def leaf_fn(addr):
    return f"leaf_{addr:08x}"


def ported_leaves():
    if not os.path.exists(LEAVES):
        return set()
    return {int(m, 16) for m in re.findall(r"fn leaf_([0-9a-f]{8})\b", open(LEAVES).read())}


def leaf_signature(a):
    """The leaf's inputs in call order: stack arguments from the last push (the
    first parameter of a stdcall) then the register inputs (ecx, edx, eax, then
    xmm0..7; a leaf's Rust parameters follow this order). Returns a list of
    ("arg", off, width, signed) | ("const", v)."""
    call = a["calls"][0]
    ins = list(reversed(call["stack"]))
    seen = []
    for r in ("ecx", "edx", "eax", "esi", "edi", "ebx") + XMM:
        # a register copied from another (`mov eax,esi`) is one input
        if r in call["regs"] and call["regs"][r] not in seen:
            seen.append(call["regs"][r])
            ins.append(call["regs"][r])
    return ins


def rust_param(i, v):
    if v[0] == "const":
        return None
    return RUST_OF_WIDTH[v[2]]


# ------------------------------------------------------------------ the cases

# Argument values by hs type; every list holds the edge values the branches
# of a body can tell apart.
REALS = ["0x00000000", "0x7fc00000", "0x7f800000", "0x3f800000", "0xbf800000", "0x3f000000", "0x40490fdb", "0xc0490fdb", "0x7f7fffff", "0x00000001", "0x42c80000", "0x3fc90fdb"]
SHORTS = [0, 1, 0xFFFF, 0x7FFF, 0x8000, 30, 2]
LONGS = [0, 1, 0xFFFFFFFF, 0x7FFFFFFF, 0x80000000, 30, 2]
BOOLS = [0, 1, 2, 0x102]


def values(ty):
    if ty == "real":
        return REALS
    if ty in ("short", "ai_line", "enum"):
        return SHORTS
    if ty == "long":
        return LONGS
    if ty == "boolean":
        return BOOLS
    if ty == "object_list" or ty == "list":
        return ["w.lists[0]", "w.lists[1]", "u32::MAX", "w.lists[0] ^ 0x0001_0000"]
    if ty in ("object", "unit", "vehicle", "weapon", "device", "scenery", "effect_scenery"):
        return ["w.objects[0]", "w.objects[1]", "w.objects[2]", "u32::MAX", "w.objects[0] ^ 0x0001_0000", "0x8000_0040"]
    if ty in ("ai", "ai_actor", "ai_squad", "ai_group"):
        return ["w.ai[0]", "w.ai[1]", "w.ai[2]", "w.ai[3]", "w.ai[4]", "w.ai[5]"]
    if ty in ("trigger_volume", "cutscene_flag", "cutscene_camera_point", "cutscene_title", "cutscene_recording"):
        return [0, 1, 2, 3, 0xFFFF, 0xFFFFFFFF]
    return LONGS


def case_rows(ptypes):
    vs = [values(t) for t in ptypes]
    if not vs:
        return [[]]
    rows = [[v[0] for v in vs]]
    for i in range(max(len(v) for v in vs) + 3):
        rows.append([v[(i + j) % len(v)] for j, v in enumerate(vs)])
    # each parameter alone off its first value
    for j, v in enumerate(vs):
        for x in v[1:]:
            r = [u[0] for u in vs]
            r[j] = x
            rows.append(r)
    seen, out = set(), []
    for r in rows:
        k = tuple(map(str, r))
        if k not in seen:
            seen.add(k)
            out.append(r)
    return out


def lit(v):
    return str(v) if isinstance(v, str) else (f"{v:#x}" if v > 9 else str(v))


# ------------------------------------------------------------------ the driver

def load_census():
    spec = importlib.util.spec_from_file_location("census", os.path.join(REPO, "scripts/crash-census.py"))
    c = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(c)
    gaps, reach = c.hs_gaps(c.native_specs(), c.hooked(), True)
    return c, gaps, reach


def names_by_evaluator(c):
    """evaluator -> sorted builtin names, from every disc map's reached list."""
    out = defaultdict(set)
    for name, _ in c.disc_maps():
        calls, rc = c.map_builtins(name)
        if rc == 0:
            for _idx, bname, _args, ev in calls:
                out[ev].add(bname)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--emit", action="store_true")
    ap.add_argument("--eval", nargs="*", default=[], help="0xADDR=name evaluators beyond the census's")
    ap.add_argument("--drop", nargs="*", default=[])
    args = ap.parse_args()

    xbe_file = xbe_path()
    if not xbe_file:
        sys.exit("set $H2_XBE to the disc's default.xbe")
    xbe = Xbe(xbe_file)
    cat = xbe.catalog()
    by_ev = defaultdict(list)
    for i, (ret, ps, ev) in cat.items():
        by_ev[ev].append(i)

    c, gaps, _ = load_census()
    names = names_by_evaluator(c)
    wanted = {ev: sorted(g["names"].values()) for ev, g in gaps.items()}
    # the evaluators already generated stay (a leaf's port can outlive the
    # census gap it closed)
    if os.path.exists(OUT_NATIVES):
        for a, n in re.findall(r'Spec::new\((0x[0-9a-f]+), "(\w+)"', open(OUT_NATIVES).read()):
            wanted.setdefault(num(a), [n])
    if os.path.exists(OUT_GUEST):
        for a, n in re.findall(r'Spec::new\((0x[0-9a-f_]+), "(\w+)"', open(OUT_GUEST).read()):
            wanted.setdefault(num(a.replace("_", "")), [n])
    # an evaluator with a hand-written body elsewhere is not generated again
    hand_ported = set()
    for fn in os.listdir(os.path.dirname(OUT_NATIVES)):
        path = os.path.join(os.path.dirname(OUT_NATIVES), fn)
        if fn.endswith(".rs") and path not in (OUT_NATIVES, OUT_GUEST):
            hand_ported |= {num(x.replace("_", "")) for x in re.findall(r'Spec::new\(\s*(0x[0-9a-f_]+)', open(path).read())}
    for e in args.eval:
        a, _, n = e.partition("=")
        wanted[num(a)] = [n] if n else names.get(num(a), [])
    dropped = {num(x) for x in args.drop}
    if os.path.exists(DROPPED):
        for line in open(DROPPED):
            line = line.split("#")[0].strip()
            if line:
                dropped.add(num(line))

    ported = ported_leaves()
    rows = []
    for ev in sorted(wanted):
        idx = by_ev.get(ev, [])
        if not idx:
            continue
        ret, ps, _ = cat[idx[0]]
        a = analyse(disasm(xbe_file, ev))
        a.update(ev=ev, names=wanted[ev] or sorted(names.get(ev, [])), ret=ret, ps=ps)
        rows.append(a)

    emit, guest, hand = [], [], []
    pending = defaultdict(list)
    print(f"{len(rows)} evaluators\n")
    for a in rows:
        label = f"{a['ev']:#x} {'/'.join(a['names'][:2])}({', '.join(a['ps'])}) -> {a['ret']}"
        if a["shape"] == "leaf" and a["ret"] != "void" and (a["answer"] or ("",))[0] != "res":
            a.update(shape="other", why="the answer is not the leaf's")
        if a["shape"] == "leaf":
            leaf = a["calls"][0]["to"]
            if leaf in ported and a["ev"] not in dropped:
                emit.append(a)
                print(f"emit        {label}  leaf {leaf:#x}")
            elif a["ev"] in hand_ported:
                print(f"hand-ported {label}  leaf {leaf:#x}")
            else:
                why = guest_check(a, xbe_file)
                if why is None:
                    guest.append(a)
                    print(f"guest-call  {label}  leaf {leaf:#x}")
                else:
                    pending[leaf].append(label)
                    hand.append((a, why))
                    print(f"guest-leaf  {label}  leaf {leaf:#x}: {why}")
        elif a["shape"] == "store":
            print(f"store       {label}  {len(a['stores'])} stores")
            if a["ev"] not in hand_ported:
                hand.append((a, "stores"))
        else:
            print(f"other       {label}  {a['why']}")
            if a["ev"] not in hand_ported:
                hand.append((a, a["why"]))
    print()
    for leaf, labels in sorted(pending.items()):
        print(f"leaf {leaf:#x}: {len(labels)}: " + "; ".join(labels))
    print("\nhand-port:")
    for a, why in hand:
        print(f"  {a['ev']:#x} {'/'.join(a['names'][:2])}: {why}")
    print(f"\nreach: {len(rows)} evaluators, {len(emit)} emitted, {len(guest)} guest calls, "
          f"{len(hand)} to hand-port")
    if args.emit:
        write(emit)
        write_guest(guest, xbe)



# ---------------------------------------------------------------- guest calls
#
# An `unpack + one call` evaluator whose leaf has no Rust port is emitted as a
# guest call (`natives::guest_calls`): the body marshals the cells into the
# registers and stack words the evaluator loads, and names the call as a
# `SoundCall` the driver runs between segments. Only when nothing is left to
# guess: every input is an argument cell or a constant, the leaf reads no
# register the evaluator leaves unset, and the answer is void or the leaf's
# `eax`. The rest go on the hand-port list with the reason.

OUT_GUEST = os.path.join(RW, "sim-script/src/natives/guest_calls.rs")
SAVED = ("ebx", "esi", "edi", "ebp")
FULL = {"al": "eax", "ah": "eax", "ax": "eax", "cl": "ecx", "ch": "ecx", "cx": "ecx", "dl": "edx", "dh": "edx",
        "dx": "edx", "bl": "ebx", "bh": "ebx", "bx": "ebx", "si": "esi", "di": "edi"}
WRITES = ("mov", "movzx", "movsx", "lea", "movss", "movd", "movaps", "cvtsi2ss", "cvttss2si", "pop", "setne",
          "sete", "setg", "setl", "seta", "setb")


def reg_names(op):
    return [FULL.get(t, t) for t in re.findall(r"\b([a-z]{2,3}|xmm\d)\b", op)
            if FULL.get(t, t) in REGS32 + XMM + ("ebp",)]


def live_in(xbe_file, entry, n=64):
    """The registers the leaf reads before it writes them, over its
    fallthrough path (past conditional branches and calls, which clobber
    `eax`, `ecx`, `edx` and the xmm registers, up to the first `jmp` or
    `ret`). A push of a callee-saved register is a save, not a read."""
    read, written = set(), set()
    for i, (_addr, text) in enumerate(disasm(xbe_file, entry, n)):
        mn, _, rest = text.partition(" ")
        ops = [o.strip() for o in re.split(r",(?![^\[]*\])", rest)] if rest else []
        if mn in ("ret", "jmp", "int3"):
            break
        if mn.startswith("j"):
            continue  # a conditional branch: the fallthrough path goes on
        if mn == "call":
            written |= {"eax", "ecx", "edx"} | set(XMM)
            continue
        if mn == "push" and ops and (ops[0] in SAVED or (i == 0 and ops[0] == "ecx")):
            continue  # a save, or the first `push ecx` that makes a local's slot
        if mn == "lea" and len(ops) == 2 and ops[1].replace("+0]", "]") == f"[{ops[0]}]":
            continue  # `lea r,[r]`: alignment padding
        srcs, dsts = ops, []
        if mn == "or" and len(ops) == 2 and ops[1].lower() == "0ffffffffh" and "[" not in ops[0]:
            dsts, srcs = ops[:1], []  # `or r, -1` sets r
        elif ops and "[" not in ops[0] and (mn in WRITES or (mn in ("xor", "sub", "xorps", "pxor") and len(ops) == 2 and ops[0] == ops[1])):
            dsts, srcs = ops[:1], ([] if mn in ("xor", "sub", "xorps", "pxor") else ops[1:])
        for o in srcs:
            for r in reg_names(o):
                if r not in written:
                    read.add(r)
        for o in dsts:
            for r in reg_names(o):
                written.add(r)
    return read - {"ebp"}


def is_input(v):
    return v[0] == "const" or (v[0] == "arg" and v[1] % 4 == 0 and v[1] >= 0 and v[2] in (1, 2, 4))


def guest_check(a, xbe_file):
    """None when the evaluator is a guest call to emit, else why not."""
    call = a["calls"][0]
    for v in call["stack"]:
        if not is_input(v):
            return f"a stack word from {v}"
    for r, v in call["regs"].items():
        if not is_input(v):
            return f"{r} from {v}"
    for v in list(call["stack"]) + list(call["regs"].values()):
        if v[0] == "arg" and v[1] // 4 >= len(a["ps"]):
            return f"cell {v[1] // 4} past the {len(a['ps'])} parameters"
    if a["ret"] == "void":
        if a["answer"] != ("const", 0):
            return f"a void answer of {a['answer']}"
    elif (a["answer"] or ("",))[0] != "res":
        return f"the answer {a['answer']} is not the leaf's"
    if a["ret"] == "real":
        return "a real answer (xmm0 or st0)"
    unset = sorted(live_in(xbe_file, call["to"]) - set(call["regs"]))
    if unset:
        return "the leaf reads " + ", ".join(unset) + " the evaluator does not load from a cell"
    return None


def cell_expr(v):
    if v[0] == "const":
        return f"{v[1] & 0xFFFFFFFF:#x}"
    _, off, w, signed = v
    f = {(4, False): "long", (4, True): "long", (2, False): "word", (2, True): "sword",
         (1, False): "byte", (1, True): "sbyte"}[(w, signed)]
    return f"{f}(a[{off // 4}])"


def layout_text(call):
    def short(v):
        return cell_expr(v).replace("(a[", " a").replace("])", "")
    stack = ", ".join(short(v) for v in reversed(call["stack"]))
    regs = ", ".join(f"{r} {short(v)}" for r, v in call["regs"].items())
    return f"`{call['to']:#x}({stack}{'; ' + regs if regs else ''})`"


def hexu(v, digits=8):
    h = f"{v:0{digits}x}"
    return "0x" + "_".join(h[i:i + 4] for i in range(0, len(h), 4))


def write_guest(rows, xbe):
    out = [header("sim_script::natives::guest_calls")]
    out.append("//! The one-call builtins whose leaf has no Rust port: each body loads the\n"
               "//! argument cells into the registers and stack words its evaluator loads and\n"
               "//! names the leaf as a [`SoundCall`], which the driver runs between segments\n"
               "//! (`engine::hs_runtime::sound`). [`EVALUATORS`] keeps each evaluator's\n"
               "//! marshal code, from the unpack's return to the leaf call, for the table test.\n"
               "use super::sound::{SoundCall, SoundThen};\n"
               "use super::{Body, Host, HostResult, Spec, VOID};\nuse hs::vm::Cell;\n\n")
    specs, bodies, table = [], [], []
    fns = defaultdict(int)
    for a in rows:
        fns[snake(a["names"][0])] += 1
    for a in rows:
        call = a["calls"][0]
        name = a["names"][0]
        fn = snake(name) if fns[snake(name)] == 1 else f"{snake(name)}_{a['ev']:x}"
        if a["ret"] == "void":
            then = "SoundThen::Void"
        elif len(a["answer"]) == 2:
            then = f"SoundThen::EaxMask {{ mask: {(1 << (8 * a['answer'][1])) - 1:#x} }}"
        else:
            then = "SoundThen::Eax"
        specs.append(f"    Spec::new({hexu(a['ev'])}, \"{name}\", {fn} as Body),\n")
        lines = [f"    let mut c = SoundCall::new({hexu(call['to'])}, {then});\n"]
        if call["stack"]:
            lines.append(f"    c.stack = vec![{', '.join(cell_expr(v) for v in reversed(call['stack']))}];\n")
        xmm = []
        for r, v in call["regs"].items():
            if r.startswith("xmm"):
                xmm.append(f"({r[3:]}, {cell_expr(v)})")
            elif r == "ecx":
                lines.append(f"    c.ecx = Some({cell_expr(v)});\n")
            else:
                lines.append(f"    c.{r} = {cell_expr(v)};\n")
        if xmm:
            lines.append(f"    c.xmm = vec![{', '.join(xmm)}];\n")
        if len(lines) == 1:
            lines[0] = lines[0].replace("let mut c", "let c")
        args = "a" if any(v[0] == "arg" for v in list(call["stack"]) + list(call["regs"].values())) else "_"
        bodies.append(f"/// `{a['ev']:#x}` `{name}`({', '.join(a['ps'])}) -> {a['ret']}: {layout_text(call)}.\n"
                      f"fn {fn}(h: &mut dyn Host, {args}: &[Cell]) -> HostResult<Cell> {{\n" + "".join(lines)
                      + "    h.sound_call(c)?;\n    Ok(VOID)\n}\n\n")
        end = call["site"] + 5
        code = xbe.read(a["start"], end - a["start"])
        params = ", ".join(f'"{p}"' for p in a["ps"])
        table.append(f"    Evaluator {{\n        evaluate: {hexu(a['ev'])},\n        params: &[{params}],\n"
                     f"        ret: \"{a['ret']}\",\n        start: {hexu(a['start'])},\n"
                     f"        code: &[{', '.join(f'0x{b:02x}' for b in code)}],\n    }},\n")
    out.append("pub const SPECS: &[Spec] = &[\n" + "".join(specs) + "];\n\n")
    out.append("/// One evaluator's facts: its parameters and answer from the builtin table\n"
               "/// (`0x4744e0`), and its bytes from `start` to the end of the leaf call.\n"
               "pub struct Evaluator {\n    pub evaluate: u32,\n    pub params: &'static [&'static str],\n"
               "    pub ret: &'static str,\n    pub start: u32,\n    pub code: &'static [u8],\n}\n\n")
    out.append("pub const EVALUATORS: &[Evaluator] = &[\n" + "".join(table) + "];\n\n")
    out.append("/// A cell as the dword `mov r32, [eax+n]` loads.\nfn long(c: Cell) -> u32 {\n    c.0\n}\n\n"
               "/// A cell's low word, zero-extended (`movzx`, or `mov r16` into a cleared register).\n"
               "fn word(c: Cell) -> u32 {\n    c.0 & 0xffff\n}\n\n"
               "/// A cell's low word, sign-extended (`movsx r32, word`).\n"
               "fn sword(c: Cell) -> u32 {\n    c.0 as u16 as i16 as i32 as u32\n}\n\n"
               "/// A cell's low byte, zero-extended.\nfn byte(c: Cell) -> u32 {\n    c.0 & 0xff\n}\n\n"
               "/// A cell's low byte, sign-extended (`movsx r32, byte`).\n"
               "fn sbyte(c: Cell) -> u32 {\n    c.0 as u8 as i8 as i32 as u32\n}\n\n")
    out.append("".join(bodies).rstrip("\n") + "\n")
    text = "".join(out)
    for helper in ("long", "word", "sword", "byte", "sbyte"):
        if f"{helper}(a[" not in text:
            text = re.sub(r"\n/// [^\n]*\n(?:/// [^\n]*\n)*fn " + helper + r"\(c: Cell\) -> u32 \{\n[^\n]*\n\}\n", "\n", text)
    text = re.sub(r"\n{3,}", "\n\n", text)
    open(OUT_GUEST, "w").write(text)

# ---------------------------------------------------------------- the emitter

def header(kind):
    return (f"// GENERATED by scripts/hs-gen.py ({kind}); do not edit. Each evaluator's shape is read\n"
            "// from its disassembly (docs/formats/hs/hs_vm.md, \"The generator\").\n")


def ret_rust(ret):
    return None if ret == "void" else "u32"


def args_of(a, shared=False):
    """The leaf's inputs as (rust param type, expression over `args`). A leaf
    two evaluators share (`custom_animation` and its loop) takes the constants
    as parameters, which tell the evaluators apart."""
    out = []
    for v in leaf_signature(a):
        if v[0] == "const":
            out.append(("u32", f"{v[1]:#x}") if shared else (None, f"{v[1]:#x}"))
            continue
        _, off, w, signed = v
        i = off // 4
        t = RUST_OF_WIDTH[w]
        e = f"args[{i}].0" if w == 4 else f"args[{i}].0 as {t}"
        out.append((t, e))
    return out


def write(emit):
    for f in (OUT_NATIVES, OUT_HOST, OUT_CASES):
        os.makedirs(os.path.dirname(f), exist_ok=True)
    nat = [header("sim_script::natives")]
    nat.append("use super::{Body, Host, HostResult, Spec, VOID};\nuse hs::vm::Cell;\n\n")
    methods, specs, bodies, host_impls, mocks = [], [], [], [], []
    case_blocks = []
    uses = defaultdict(int)
    for a in emit:
        uses[a["calls"][0]["to"]] += 1
    declared = set()
    for a in emit:
        leaf = a["calls"][0]["to"]
        fn = f"leaf_{leaf:08x}"
        name = a["names"][0]
        ins = args_of(a, uses[leaf] > 1)
        params = ", ".join(f"a{i}: {t}" for i, (t, _) in enumerate(ins) if t)
        callargs = ", ".join(e for t, e in ins if t)
        rr = ret_rust(a["ret"])
        res = "" if not rr else f" -> HostResult<{rr}>"
        sig_ret = "HostResult<()>" if not rr else f"HostResult<{rr}>"
        first = fn not in declared
        declared.add(fn)
        methods.append("" if not first else f"    /// The guest leaf `{leaf:#010x}` of `{name}` (`{a['ev']:#010x}`).\n"
                       f"    fn {fn}(&mut self{', ' if params else ''}{params}) -> {sig_ret};\n")
        specs.append(f"    Spec::new({a['ev']:#010x}, \"{name}\", {snake(name)} as Body),\n")
        if not rr:
            tail = f"    h.{fn}({callargs})?;\n    Ok(VOID)\n"
        else:
            tail = f"    Ok(Cell(h.{fn}({callargs})?))\n"
        bodies.append(f"/// `{a['ev']:#010x}` (`{name}`): the unpacked cells to the leaf `{leaf:#010x}`.\n"
                      f"fn {snake(name)}(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {{\n{tail}}}\n\n")
        pnames = [f"a{i}" for i, (t, _) in enumerate(ins) if t]
        host_impls.append("" if not first else f"    fn {fn}(&mut self{', ' if params else ''}{params}) -> {sig_ret} {{\n"
                          f"        self.at(|m| super::leaves::{fn}(m{''.join(', ' + p for p in pnames)}))\n    }}\n")
        mocks.append("" if not first else f"    fn {fn}(&mut self{', ' if params else ''}{params}) -> {sig_ret} {{\n"
                     f"        {'let _ = (' + ', '.join(pnames) + ',);' if pnames else ''}\n"
                     f"        unreachable!(\"the host's {fn} is run by the differential\")\n    }}\n")
        rows = case_rows(a["ps"])
        body = "".join(f"    add({a['ev']:#010x}, &[{', '.join(lit(v) for v in r)}]);\n" for r in rows)
        case_blocks.append(f"    // {name}\n{body}")
    nat.append("/// The leaves of the generated builtins: one method each, over guest memory in the engine.\n"
               "pub trait GeneratedHost {\n" + "".join(methods) + "}\n\n")
    nat.append("pub const SPECS: &[Spec] = &[\n" + "".join(specs) + "];\n\n")
    nat.append("".join(bodies))
    nat.append("#[cfg(test)]\nimpl GeneratedHost for super::tests::Mock {\n" + "".join(mocks) + "}\n")
    open(OUT_NATIVES, "w").write("".join(nat))
    open(OUT_HOST, "w").write(
        header("engine host") + "use super::GuestHost;\nuse sim_script::natives::{HostResult, generated::GeneratedHost};\n\n"
        "impl GeneratedHost for GuestHost<'_> {\n" + "".join(host_impls) + "}\n")
    open(OUT_CASES, "w").write(
        header("differential cases") + "use super::{Case, World};\n\n"
        "/// The generated evaluators over their argument sets.\n"
        "pub(super) fn cases(w: &World, game: (u32, u16, u8, u16), cases: &mut Vec<Case>) {\n    let _ = w;\n"
        "    let mut add = |evaluate: u32, arguments: &[u32]| {\n"
        "        cases.push(Case { evaluate, arguments: arguments.to_vec(), game, pokes: Vec::new() })\n    };\n"
        + "".join(case_blocks) + "}\n")


if __name__ == "__main__":
    main()
