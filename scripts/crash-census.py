#!/usr/bin/env python3
"""Crash census: the named crashes a normal game can reach, ranked by how early they fire.

Reruns from source (docs/engine/notes/2026-11-30-crash-census.md):

  python3 scripts/crash-census.py            # markdown report on stdout
  python3 scripts/crash-census.py --json     # the findings as JSON

Sources (the static part needs only the checkout):

  1. hs builtin gaps: the retail evaluators 0x29ed00..0x2ae000 that have no
     `sim_script::natives` body and are not HOOKED
     (crates/engine/engine/src/hs_runtime/builtins.rs). Which of them a map's
     scripts reach needs the disc: `$H2_DISC` (an ISO path with no `github`
     in it is safest for tool sandboxes) and `h2 hs MAP --builtins` per map.
     Without the disc the static part still prints the counts.
  2. guest callouts: every callee the Rust rows declare (ai_update, havok
     shell and bracket, players, effects, lights, game, players_phases).
     Each target is looked up in the lift's pruned table, read from the image
     module (`$H2_IMAGE_LIB`, default the agent image's fast module). A target in
     left-out code that no Rust hook owns stops by name.
  3. panic!/unimplemented! sites in the rewrites crates that are named gaps
     (a "not ported", "gap", "no lifted fallback" message, or `gap!`), split
     from the declined cases of the render and collision ports and from
     the invariant guards, which are counted and not ranked.

Rank: boot and menu, then every multiplayer tick, then every campaign tick, then
per-map script calls (campaign order, 01a first), then rare events.
"""
import bisect
import json
import os
import re
import subprocess
import sys
from collections import Counter, defaultdict

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
RW = os.path.join(REPO, "crates", "engine")
BUILTINS = os.path.join(RW, "engine/src/hs_runtime/builtins.rs")
NATIVES = os.path.join(RW, "sim-script/src/natives")
LEDGER = os.path.join(RW, "sim-bridge/seam-ledger.toml")
RETAIL = (0x0029ED00, 0x002AE000)
DEFAULT_IMAGE = "/Volumes/Builds/h2recomp/image/fast/libh2game.dylib"

CRATES = [
    "engine", "sim-ai", "sim-anim", "sim-bridge", "sim-collision", "sim-collision-bridge", "sim-core", "sim-effects",
    "sim-game", "sim-havok", "sim-net", "sim-objects", "sim-players", "sim-script", "sim-sound",
    "sim-state", "sim-tags", "sim-world", "render-bridge", "native-render",
]
# Campaign order, 01a first; the menu and shared maps are not levels.
CAMPAIGN = [
    "01a_tutorial", "01b_spacestation", "03a_oldmombasa", "03b_newmombasa", "04a_gasgiant",
    "04b_floodlab", "05a_deltaapproach", "05b_deltatowers", "06a_sentinelwalls", "06b_floodzone",
    "07a_highcharity", "07b_forerunnership", "08a_deltacliffs", "08b_deltacontrol", "00a_introduction",
]
MULTI = [
    "ascension", "beavercreek", "burial_mounds", "coagulation", "colossus", "cyclotron",
    "foundation", "headlong", "lockout", "midship", "waterworks", "zanzibar",
]
MENU = ["mainmenu"]

TIERS = {
    0: "boot/menu",
    1: "multiplayer",
    2: "campaign tick",
    3: "per-map script call",
    4: "rare event",
}


def git_files():
    """Every .rs file under a crate's src, relative to crates/engine."""
    out = []
    for c in CRATES:
        for d, _dirs, names in os.walk(os.path.join(RW, c, "src")):
            for n in names:
                if n.endswith(".rs"):
                    out.append(os.path.relpath(os.path.join(d, n), RW))
    return sorted(out)


def is_test_path(f):
    return bool(re.search(r"(^|/)(tests?|benches)(/|\.rs$)|_tests?\.rs$|tests\.rs$", f))


def read(path):
    with open(path, encoding="utf-8", errors="replace") as fh:
        return fh.read()


def hexv(s):
    return int(s.replace("_", ""), 16)


# ---------------------------------------------------------------- hs builtins

def native_specs():
    """evaluator -> first name, from every `Spec::new(0x..., "name", ...)`."""
    out = {}
    for fn in sorted(os.listdir(NATIVES)):
        if not fn.endswith(".rs") or fn == "tests.rs":
            continue
        for m in re.finditer(r'Spec::new\(\s*(0x[0-9a-f_]+)\s*,\s*"([^"]+)"', read(os.path.join(NATIVES, fn))):
            out.setdefault(hexv(m.group(1)), m.group(2))
    return out


def hooked():
    s = read(BUILTINS)
    m = re.search(r"const HOOKED: &\[u32\] = &\[(.*?)\];", s, re.S)
    return {hexv(a) for a in re.findall(r"0x[0-9a-f_]+", m.group(1))}


def disc_maps():
    """Map names the disc holds, from `h2 maps`."""
    r = subprocess.run(["h2", "maps"], capture_output=True, text=True, env=os.environ)
    names = []
    for line in r.stdout.splitlines():
        m = re.match(r"(\S+)\.map\s+\d+\s+(\S+)", line)
        if m:
            names.append((m.group(1), m.group(2)))
    return names


LINE = re.compile(r"^\s*(\d+)\s+(\S+)\s+\(([^)]*)\)\s+->\s+(\S+)\s+eval=0x([0-9a-f]+)")


def map_builtins(name):
    r = subprocess.run(["h2", "hs", name, "--builtins"], capture_output=True, text=True, env=os.environ)
    out = []
    for line in r.stdout.splitlines():
        m = LINE.match(line)
        if m:
            out.append((int(m.group(1)), m.group(2), m.group(3), int(m.group(5), 16)))
    return out, r.returncode


# Evaluators the VM answers itself (`hs::vm::Native`), whatever the engine adapter has.
VM_NATIVE = {0x002A0C40: "not", 0x002A0C90: "pin", 0x002A29D0: "random_range", 0x002A2A50: "real_random_range"}


def xbe_path():
    p = os.environ.get("H2_XBE")
    if p:
        return p
    d = os.environ.get("H2_DISC")
    if d:
        cand = os.path.join(os.path.dirname(os.path.realpath(d)), "default.xbe")
        if os.path.exists(cand):
            return cand
    return None


def xbe_stubs(path):
    """Evaluators in the retail range the VM discards (the unevaluated and evaluated stubs,
    `hs::vm::image::stub_shape_bytes`), by their opening bytes; `{}` without the XBE."""
    if not path or not os.path.exists(path):
        return {}
    import struct
    x = open(path, "rb").read()
    base, = struct.unpack_from("<I", x, 0x104)
    n, = struct.unpack_from("<I", x, 0x11C)
    sh, = struct.unpack_from("<I", x, 0x120)
    secs = [struct.unpack_from("<5I", x, sh - base + i * 56)[1:] for i in range(n)]
    # The whole stub, the rel32 of each call masked (`hs::vm::image::UNEVALUATED`
    # and `EVALUATED`). The evaluated prologue also opens every real evaluator,
    # so a prefix match would call each of them a stub.
    unevaluated = bytes.fromhex("8b4c240833c0e8") + b"\0" * 4 + bytes.fromhex("c20c00")
    evaluated_head = bytes.fromhex("0fbf4424048b0485e04447008b4c240c568b74240c518d500e0fbf400c525056e8")
    evaluated_tail = bytes.fromhex("85c0740933c08bcee8")
    out = {}
    for ev in range(RETAIL[0], RETAIL[1], 16):
        for va, vs, ra, _rs in secs:
            if va <= ev < va + vs:
                b = x[ra + ev - va: ra + ev - va + 64]
                if b[:7] == unevaluated[:7] and b[11:14] == unevaluated[11:]:
                    out[ev] = "discarded"
                else:
                    n = len(evaluated_head)
                    m = n + 4 + len(evaluated_tail)
                    if (b.startswith(evaluated_head) and b[n + 4:m] == evaluated_tail
                            and b[m + 4:m + 8] == bytes.fromhex("5ec20c00")):
                        out[ev] = "discarded (args evaluated)"
                break
    return out


def hs_gaps(specs, hook, have_disc):
    """Gap evaluators: [{eval, names, maps}], and the per-map reach counts."""
    if not have_disc:
        return None, {}
    maps = {n: t for n, t in disc_maps()}
    vm_own = dict(VM_NATIVE)
    vm_own.update(xbe_stubs(xbe_path()))
    reach = {}
    gaps = defaultdict(lambda: {"names": {}, "maps": []})
    for name in MENU + CAMPAIGN + MULTI + [m for m in maps if m in ("shared", "single_player_shared")]:
        if name not in maps:
            continue
        calls, rc = map_builtins(name)
        if rc != 0:
            reach[name] = None
            continue
        reach[name] = len(calls)
        for idx, bname, _args, ev in calls:
            if not (RETAIL[0] <= ev < RETAIL[1]) or ev in specs or ev in hook or ev in vm_own:
                continue
            g = gaps[ev]
            g["names"][idx] = bname
            g["maps"].append(name)
    return gaps, reach


def area(name):
    for prefix, a in (
        ("ai_", "ai"), ("object_", "object"), ("unit_", "unit"), ("vehicle", "vehicle"),
        ("sound_", "sound"), ("music_", "sound"), ("camera_", "camera"), ("cinematic", "cinematic"),
        ("game_", "game"), ("player", "player"), ("device_", "device"), ("effect", "effect"),
        ("hud", "hud"), ("objectives", "hud"), ("render", "render"), ("scenery", "object"),
        ("volume_", "volume"), ("cs_", "command-script"), ("physics", "physics"),
        ("weapon", "weapon"), ("player", "player"), ("mission", "game"), ("campaign", "game"),
        ("cheat", "game"), ("texture_camera", "camera"), ("pvs", "camera"),
    ):
        if name.startswith(prefix) or name.startswith("b_" + prefix):
            return a
    return "other"


def map_key(name):
    if name in MENU:
        return (0, 0, name)
    if name in CAMPAIGN:
        return (2, CAMPAIGN.index(name), name)
    if name in MULTI:
        return (1, MULTI.index(name), name)
    return (3, 0, name)


def hs_findings(gaps, reach):
    out = []
    if gaps is None:
        return out
    for ev, g in gaps.items():
        maps = sorted(set(g["maps"]), key=map_key)
        names = [g["names"][i] for i in sorted(g["names"])]
        menu = any(m in MENU for m in maps)
        mp = [m for m in maps if m in MULTI]
        camp = [m for m in maps if m in CAMPAIGN]
        if menu:
            tier, where = 0, "mainmenu.map scripts (boot/menu)"
        elif mp:
            tier, where = 1, "every match on " + ", ".join(mp[:4]) + (f" +{len(mp) - 4}" if len(mp) > 4 else "")
        else:
            tier, where = 3, ""
        if camp:
            where += ("; " if where else "") + f"campaign {camp[0]}" + (f" +{len(camp) - 1} more" if len(camp) > 1 else "")
        # Within the per-map tier, the earliest campaign level and then the widest reach first.
        first = min((map_key(m) for m in maps), default=(9, 0, ""))
        out.append({
            "kind": "hs builtin gap", "tier": tier, "site": f"{ev:#010x} {'/'.join(names[:3])}",
            "owner": "Scripts", "area": area(names[0]) if names else "other",
            "when": where or "scripts of " + ", ".join(maps[:3]),
            "sort": (tier, first[0] if tier else 0, first[1], -len(maps), ev),
            "maps": maps,
        })
    return out


# -------------------------------------------------------------- pruned table

def pruned_table(path):
    """roots {entry: (point, feature)} and sorted ranges [(start, end, root)], or None."""
    try:
        with open(path, "rb") as fh:
            data = fh.read()
    except OSError:
        return None
    m = re.search(rb"(?:(?:root|range)\t[0-9a-f]{8}\t[^\n]*\n)+", data)
    if not m:
        return None
    roots, ranges = {}, []
    for line in m.group().decode().splitlines():
        f = line.split("\t")
        if f[0] == "root":
            roots[int(f[1], 16)] = (f[2], f[3])
        else:
            ranges.append((int(f[1], 16), int(f[2], 16), int(f[3], 16)))
    ranges.sort()
    return roots, ranges


def pruned_lookup(table, addr):
    roots, ranges = table
    starts = [r[0] for r in ranges]
    i = bisect.bisect_right(starts, addr) - 1
    if i >= 0 and ranges[i][0] <= addr < ranges[i][1]:
        return ranges[i]
    return None


# ------------------------------------------------------------------- callouts

# Where a row's callees live: file -> (owner track, tier, "fires when").
DECL_FILES = {
    "engine/src/ai_update/callees.rs": ("AI", 2, "the AI row (tick phase 3) calls it; campaign ticks with AI on"),
    "engine/src/havok_shell.rs": ("Physics", 1, "row 11, the Havok step shell, every tick with bodies"),
    "engine/src/havok_bracket.rs": ("Physics", 1, "the Havok checkpoint bracket, every tick"),
    "engine/src/lights_seam/rows.rs": ("Effects", 1, "row 16, the light walk, every tick"),
    "engine/src/lights_seam/leaves.rs": ("Effects", 1, "row 16, the light walk, every tick"),
    "engine/src/players_seam/calls.rs": ("Players", 1, "rows 1 and 18, the players, every tick"),
    "engine/src/players_phases/row.rs": ("Players", 1, "row 26, first person, every tick with a local player"),
    "engine/src/effects_seam/rows.rs": ("Effects", 1, "row 15, the effects, every tick"),
    "engine/src/game_seam/rows.rs": ("Network", 1, "the game rows (results, timers, rounds, policy), every tick"),
}


def const_map(files):
    out = {}
    for f in files:
        for m in re.finditer(r"\bconst\s+([A-Z][A-Z0-9_]*)\s*:\s*u32\s*=\s*(0x[0-9a-f_]+)\s*;", read(os.path.join(RW, f))):
            out.setdefault(m.group(1), hexv(m.group(2)))
    return out


def block(src, start_re):
    """Text of a `const ...: [..] = [ ... ];` array or slice from its declaration."""
    m = re.search(start_re, src)
    if not m:
        return ""
    i = src.find("=", m.end())
    j = src.find(";", i)
    return src[i:j]


def guest_calls(files, consts):
    """Every address a `GUEST_CALLS` or `ADDRESSES` array lists: the lift keeps these (`calls_guest_at`)."""
    out = set()
    for f in files:
        src = read(os.path.join(RW, f))
        for m in re.finditer(r"\b(?:GUEST_CALLS|ADDRESSES)\s*:[^=]*=\s*&?\[(.*?)\];", src, re.S):
            for tok in re.findall(r"0x[0-9a-f_]+|[A-Z][A-Z0-9_:]*[A-Z0-9_]", m.group(1)):
                tok = tok.split("::")[-1]
                a = hexv(tok) if tok.startswith("0x") else consts.get(tok)
                if a:
                    out.add(a)
    return out


def declared_callees(consts):
    """[(file, line, name, addr)] from each declaring file."""
    out = []
    for f in DECL_FILES:
        src = read(os.path.join(RW, f))
        for m in re.finditer(r'\b(?:callee|declared)\(\s*([A-Za-z_0-9:]+)\s*,\s*"([^"]*)"', src):
            out.append((f, src.count("\n", 0, m.start()) + 1, m.group(2), m.group(1)))
        for m in re.finditer(r'entry:\s*([A-Za-z_0-9:]+)\s*,\s*name:\s*"([^"]*)"', src):
            out.append((f, src.count("\n", 0, m.start()) + 1, m.group(2), m.group(1)))
        for m in re.finditer(r'\(\s*(0x[0-9a-f_]+)\s*,\s*"([a-z_0-9]+)"\s*\)', src):
            out.append((f, src.count("\n", 0, m.start()) + 1, m.group(2), m.group(1)))
    res = []
    seen = set()
    for f, ln, name, tok in out:
        tok = tok.split("::")[-1]
        if re.fullmatch(r"0x[0-9a-f_]+", tok):
            addr = hexv(tok)
        else:
            addr = consts.get(tok)
        if not addr or not (0x1000 <= addr < 0x330000):
            continue
        if (f, addr) in seen:
            continue
        seen.add((f, addr))
        res.append((f, ln, name, addr))
    return res


def callout_findings(table):
    files = git_files()
    consts = const_map(files)
    callees = declared_callees(consts)
    kept = guest_calls(files, consts)
    rows = []
    stops = []
    for f, ln, name, addr in callees:
        owner, tier, when = DECL_FILES[f]
        if table is None:
            rows.append((f, ln, name, addr, "unchecked"))
            continue
        r = pruned_lookup(table, addr)
        if r is None:
            rows.append((f, ln, name, addr, "lifted"))
        elif r[0] == addr and addr in table[0]:
            rows.append((f, ln, name, addr, "rust:" + table[0][addr][0]))
        elif addr in kept:
            rows.append((f, ln, name, addr, "kept by GUEST_CALLS (image older than source)"))
        else:
            rows.append((f, ln, name, addr, "STOP"))
            stops.append({
                "kind": "callout into left-out code", "tier": tier,
                "site": f"{addr:#x} {name} ({os.path.basename(f)}:{ln})",
                "owner": owner, "area": "callout",
                "when": when + f"; the range {r[0]:#x}..{r[1]:#x} belongs to {table[0].get(r[2], ('?',))[0]}",
                "sort": (tier, 0, 0, 0, addr),
            })
    return rows, stops


def ledger_counts():
    s = read(LEDGER)
    m = re.search(r"^\[callout_rows\]\n(.*?)(?:\n\[|\Z)", s, re.S | re.M)
    out = {}
    if m:
        for k, v in re.findall(r"^(\w+)\s*=\s*(\d+)", m.group(1), re.M):
            out[k] = int(v)
    return out


# ------------------------------------------------------------------ panic sites

# Owner track by path.
OWNERS = [
    ("sim-ai/", "AI"), ("sim-havok/", "Physics"), ("engine/src/havok", "Physics"),
    ("sim-collision/", "Physics"), ("sim-collision-bridge/", "Physics"), ("engine/src/sim_physics", "Physics"),
    ("sim-objects/", "Objects"), ("engine/src/sim_objects", "Objects"), ("sim-bridge/src/sim_object", "Objects"),
    ("sim-bridge/src/sim_vehicle", "Objects"), ("sim-bridge/src/sim_weapon", "Objects"),
    ("sim-players/", "Players"), ("engine/src/players", "Players"), ("engine/src/sim_seats", "Players"),
    ("sim-bridge/src/sim_seats", "Players"), ("sim-bridge/src/present", "Players"),
    ("sim-script/", "Scripts"), ("engine/src/hs_", "Scripts"),
    ("sim-effects/", "Effects"), ("engine/src/sim_effects", "Effects"), ("sim-bridge/src/sim_effects", "Effects"),
    ("engine/src/sim_lightmap", "Effects"), ("sim-bridge/src/sim_lightmap", "Effects"),
    ("sim-net/", "Network"), ("sim-bridge/src/net", "Network"),
    ("render-bridge/", "Render"), ("native-render/", "Render"), ("engine/src/render", "Render"),
    ("sim-anim/", "Objects"), ("engine/src/sim_anim", "Objects"), ("sim-sound/", "Effects"),
]
GAP_KW = re.compile(
    r"not ported|\bgap\b|no rust|named stop|unported|not yet|port it|no body|no lifted|unhandled|unsupported",
    re.I)
# (path substring, message substring) -> (tier, fires-when). First match wins.
WHEN = [
    ("havok_shell.rs", "island solve", (1, "an island's solve declines (a constraint the Rust solver lacks); a match with rolling bodies; frequency not measured")),
    ("havok_agent.rs", "type 0x16", (4, "a type 0x16 agent detaches from its shapes: a body destroyed mid-contact")),
    ("havok_agent.rs", "destroy virtual", (4, "an agent class outside the fourteen tables: a new body pair kind")),
    ("havok_agent.rs", "deleting destructor", (4, "an agent class outside the eleven tables")),
    ("havok_agent.rs", "remove of the half", (4, "the contact manager's constraint removal declines")),
    ("havok_agent.rs", "remove of the contact", (4, "the world's constraint removal declines")),
    ("havok_agent.rs", "last reference", (4, "a body drops its last reference to a contact constraint (Halo callbacks)")),
    ("havok_agent.rs", "heap flag", (4, "a contact constraint with the heap flag set")),
    ("havok_array.rs", "action", (4, "an island holds an action class the image does not have")),
    ("havok_array.rs", "scratch virtual", (4, "a constraint class outside the seven")),
    ("hs_runtime/builtins.rs", "", (3, "see the hs builtin rows")),
    ("sim_lightmap/mod.rs", "", (1, "an object lit by a lightmap record the Rust sample declines")),
    ("sim-ai/src/l2.rs", "", (2, "a perception kind beyond the nine-row table: AI sees an unusual target")),
    ("sim-ai/src/actors.rs", "", (2, "a perception kind beyond the nine-row table: AI sees an unusual target")),
    ("sim-ai/src/perception.rs", "", (2, "an AI perception pairing the port does not do (0x25d020)")),
    ("sim-ai/src/x/unit.rs", "", (2, "an AI unit read before the object body (0x10f8f0)")),
    ("sim-bridge/src/net_world.rs", "", (1, "a network entity type with no store writer (MP, join or co-op)")),
]


def owner_of(f):
    for p, o in OWNERS:
        if f.startswith(p):
            return o
    for p, o in OWNERS:
        if p.rstrip("/") in f:
            return o
    return "?"


def macro_args(s, i):
    d = 1
    j = i
    while d and j < len(s):
        ch = s[j]
        if ch == "(":
            d += 1
        elif ch == ")":
            d -= 1
        j += 1
    return s[i:j - 1]


def panic_sites(files):
    """Every panic!/unimplemented!/todo!/gap! outside tests, classified."""
    sites = []
    for f in files:
        if is_test_path(f):
            continue
        s = read(os.path.join(RW, f))
        cut = s.find("#[cfg(test)]")
        for m in re.finditer(r"(?<![\w:])(crate::)?\b(panic|unimplemented|todo|gap)!\s*\(", s):
            if cut >= 0 and m.start() > cut:
                continue
            # skip the macro definition's own body and a `macro_rules! gap`
            if m.group(2) == "gap" and s[max(0, m.start() - 20):m.start()].endswith("macro_rules! "):
                continue
            txt = " ".join(macro_args(s, m.end()).split())
            ln = s.count("\n", 0, m.start()) + 1
            sites.append((f, ln, m.group(2), txt))
    return sites


def classify(site):
    f, ln, mac, txt = site
    if mac == "gap" and f.endswith("cx.rs"):
        return None  # the macro body itself
    if mac == "gap" or (mac == "panic" and "sim-ai gap" in txt and "$name" not in txt):
        return "named gap"
    if mac == "panic" and GAP_KW.search(txt):
        return "named gap"
    if mac == "unimplemented" and re.search(r"<cause>|\{cause\}|\{why\}|declined|refus|\{gap\}|\{call\}: \{cause\}", txt):
        return "declined case"
    if mac in ("unimplemented", "todo"):
        return "guard"
    return "guard"


def panic_findings(sites):
    out = []
    counts = Counter()
    for site in sites:
        k = classify(site)
        if k is None:
            continue
        counts[(k, site[2])] += 1
        if k != "named gap":
            continue
        f, ln, mac, txt = site
        if f.endswith("hs_runtime/builtins.rs"):
            continue  # the hs builtin rows carry it
        tier, when = 4, "a case the port declines"
        for p, mt, (t, w) in WHEN:
            if p in f and mt in txt:
                tier, when = t, w
                break
        out.append({
            "kind": "named gap panic", "tier": tier,
            "site": f"{f}:{ln} {txt[:70]}", "owner": owner_of(f), "area": "panic",
            "when": when, "sort": (tier, 0, 0, 0, hash(f) & 0xffff),
        })
    return out, counts


# --------------------------------------------------------------------- report

def md_table(rows, head):
    lines = ["| " + " | ".join(head) + " |", "|" + "|".join("---" for _ in head) + "|"]
    for r in rows:
        lines.append("| " + " | ".join(str(c).replace("|", "/") for c in r) + " |")
    return "\n".join(lines)


def main():
    as_json = "--json" in sys.argv
    files = git_files()
    specs = native_specs()
    hook = hooked()
    disc = os.environ.get("H2_DISC")
    have_disc = bool(disc) and os.path.exists(disc)
    gaps, reach = hs_gaps(specs, hook, have_disc)
    image = os.environ.get("H2_IMAGE_LIB", DEFAULT_IMAGE)
    table = pruned_table(image)

    findings = []
    findings += hs_findings(gaps, reach)
    rows, stops = callout_findings(table)
    findings += stops
    pf, pcounts = panic_findings(panic_sites(files))
    findings += pf
    findings.sort(key=lambda x: x["sort"])

    if as_json:
        for f in findings:
            f["sort"] = list(f["sort"])
        print(json.dumps({"findings": findings}, indent=1))
        return

    head = os.environ.get("H2_CENSUS_COMMIT", "the working tree")
    print(f"# Crash census at {head}\n")
    print("## Static part\n")
    print(md_table([
        ("hs: evaluators with a Rust body", len(specs)),
        ("hs: HOOKED (run in the guest)", len(hook)),
        ("hs: retail evaluator range", f"{RETAIL[0]:#x}..{RETAIL[1]:#x}"),
        ("callouts declared (rows read)", len(rows)),
        ("callout ledger lines", sum(ledger_counts().values())),
        ("panic sites: named gap", sum(v for (k, _), v in pcounts.items() if k == "named gap")),
        ("panic sites: declined case", sum(v for (k, _), v in pcounts.items() if k == "declined case")),
        ("panic sites: invariant guard", sum(v for (k, _), v in pcounts.items() if k == "guard")),
    ], ("what", "count")))
    print()
    if table:
        roots, ranges = table
        print(f"Pruned table: {len(roots)} roots, {len(ranges)} ranges, from `{image}` "
              f"(built {os.path.getmtime(image) and __import__('time').strftime('%Y-%m-%d %H:%M', __import__('time').localtime(os.path.getmtime(image)))}).\n")
        c = Counter(r[4].split(":")[0].split(" (")[0] for r in rows)
        print("Declared callouts by state: " + ", ".join(f"{k} {v}" for k, v in sorted(c.items())) + "\n")
    else:
        print(f"No pruned table at `{image}` (set `$H2_IMAGE_LIB`); callouts unchecked.\n")
    if gaps is None:
        print("No `$H2_DISC`: the per-map hs reach is not computed.\n")
    else:
        print(f"hs gap evaluators reached by some map: {len(gaps)}.\n")
        print("Maps read: " + ", ".join(f"{k} {v}" for k, v in reach.items()) + "\n")

    print("## Ranked findings\n")
    rows_out = []
    for n, f in enumerate(findings, 1):
        rows_out.append((n, f["site"], f["kind"], f["owner"], f"{TIERS[f['tier']]}: {f['when']}"))
    print(md_table(rows_out, ("rank", "site", "kind", "owner", "fires when")))
    print()
    if table:
        print("## Declared callouts that are Rust-owned entries\n")
        r_rows = [(f"{a:#x}", n, st[5:], os.path.basename(f)) for f, ln, n, a, st in rows if st.startswith("rust:")]
        print(md_table(r_rows, ("entry", "callee", "owning point", "declared in")))


if __name__ == "__main__":
    main()
