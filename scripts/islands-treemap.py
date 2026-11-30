# islands-treemap.py <graph db> <out.svg> <out.html> <out table.md>
# islands-treemap.py <graph db> --poster OUT.svg   (the one-glance graphic in docs/tools/notes/islands.md)
# The treemap in docs/tools/notes/islands.md.
# Nested treemap of the dominator tree: L1 top-level islands, L2 their child
# islands, L3 functions. Two panels, same layout: retail Halo 2 (all original
# code) and now (lifted / Rust / pruned).
import sqlite3, collections, sys, html, json
# --html OUT [--ledger F]: the zoomable page (islands-treemap.html is its template);
# then only <graph db> is needed. Otherwise the four positionals make the SVG, HTML and table.
args = sys.argv[1:]; HTML_OUT = LEDGER = POSTER = None
for flag in ('--html', '--ledger', '--poster'):
    if flag in args:
        i = args.index(flag); val = args[i + 1]; del args[i:i + 2]
        if flag == '--html': HTML_OUT = val
        elif flag == '--poster': POSTER = val
        else: LEDGER = val
db = args[0]
if not (HTML_OUT or POSTER): out_svg, out_html, out_tab = args[1:4]
c = sqlite3.connect(db)
F = {a: dict(side=s, bytes=b or 0, name=n or '', src=src, lib=lib) for a, s, b, n, src, lib in
     c.execute("select addr,side,bytes,coalesce(name,''),source,lib from functions")}
succ = collections.defaultdict(set); pred = collections.defaultdict(set)
ROOT = -1; roots = {a for a, f in F.items() if f['src'] in ('Entry', 'CodeRef', 'DataPointer')}
TICK = 0x137fe0; roots.add(TICK)
for a, b, k in c.execute("select caller,callee,kind from calls"):
    if a not in F or b not in F or a == b: continue
    if k in ('address_taken', 'ref', 'vtable'): roots.add(b); continue
    if k == 'declared' and F[a]['side'] != 'rust': continue
    succ[a].add(b); pred[b].add(a)
for r in roots: succ[ROOT].add(r); pred[r].add(ROOT)
order = []; seen = {ROOT}; st = [(ROOT, iter(sorted(succ[ROOT])))]
while st:
    v, it = st[-1]
    for w in it:
        if w not in seen: seen.add(w); st.append((w, iter(sorted(succ[w])))); break
    else: st.pop(); order.append(v)
rpo = order[::-1]; idx = {v: i for i, v in enumerate(rpo)}; idom = {ROOT: ROOT}
def inter(a, b):
    while a != b:
        while idx[a] > idx[b]: a = idom[a]
        while idx[b] > idx[a]: b = idom[b]
    return a
ch = True
while ch:
    ch = False
    for v in rpo[1:]:
        ps = [p for p in pred[v] if p in idom]
        if not ps: continue
        n = ps[0]
        for p in ps[1:]: n = inter(p, n)
        if idom.get(v) != n: idom[v] = n; ch = True
kids = collections.defaultdict(list)
for v, d in idom.items():
    if v != d: kids[d].append(v)
sub = {}
for v in reversed(rpo):
    if v in idom:
        s = [v]
        for k in kids[v]: s += sub[k]
        sub[v] = s
unreached = [a for a in F if a not in idom]
STATE = {'lifted': 'Original (lifted)', 'rust': 'Rust', 'dropped': 'Pruned from the lift'}
def by(fs): return sum(F[a]['bytes'] for a in fs)
def label(a):
    n = F[a]['name']; return f"{n} ({a:#x})" if n else f"{a:#x}"
# Known regions to call out.
NET = (0x337000, 0x389000)
CALLOUTS = {0x17ee20: 'Decal builder', 0x270930: 'AI path search', 0x303dd0: 'Havok closest query', TICK: 'Game tick'}
# Level 1: graph clusters (the system a function belongs to).
cl = dict(c.execute("select addr,cluster from analysis"))
groups = collections.defaultdict(list)
for a in F:
    if not F[a]['lib']: groups[cl.get(a, -1)].append(a)
def cname(fs):
    named = sorted((a for a in fs if F[a]['name']), key=lambda a: -F[a]['bytes'])
    if named: return f"{F[named[0]]['name']} and {len(fs)-1} more"
    return f"{min(fs):#x}..{max(fs):#x}"
order_cl = sorted(groups, key=lambda k: -by(groups[k]))
NL1 = len(order_cl) if HTML_OUT else 40   # the page keeps every system, so none hides in "Other"
L1 = [(cname(groups[k]), k, groups[k]) for k in order_cl[:NL1]]
if order_cl[NL1:]: L1.append(('Other systems', None, [a for k in order_cl[NL1:] for a in groups[k]]))
# Level 2: within a system, functions grouped by the island they sit in: the
# nearest called-out island above them, else their top-level island.
def home(a):
    v = a; top = a
    while v in idom and v != ROOT:
        if v in CALLOUTS or NET[0] <= v < NET[1]: return v
        top = v; v = idom[v]
    return top if a in idom else None
H_OF = {a: home(a) for a in F}
def tag_of(v):
    if NET[0] <= v < NET[1]: return 'Network stack'
    return CALLOUTS.get(v)
def L2_of(k, fs):
    g = collections.defaultdict(list)
    for a in fs: g[H_OF[a]].append(a)
    items = sorted(g.items(), key=lambda kv: -by(kv[1]))
    keep = [kv for i, kv in enumerate(items) if i < 16 or (kv[0] is not None and tag_of(kv[0]))]
    out = [(label(v) if v is not None else 'unreached', v, f) for v, f in keep]
    rest = [a for i, (_, f) in enumerate(items) if i >= 16 and not (items[i][0] is not None and tag_of(items[i][0])) for a in f]
    if rest: out.append(('smaller islands', None, rest))
    return out
if HTML_OUT:
    import os, glob
    ran = {}   # addr -> entries; covered -> counted by some session
    covered = []
    lp = LEDGER or (sorted(glob.glob(os.path.expanduser('~/Library/Caches/h2recomp/coverage/*.json')), key=os.path.getmtime) or [None])[-1]
    if lp:
        led = json.load(open(lp)); ran = {f['addr']: f['entries'] for f in led['functions']}
        covered = [(x['start'], x['end']) for x in led['covered']]
    def ran_of(a):
        if a in ran: return ran[a]
        return 0 if any(s <= a < e for s, e in covered) else -1
    SIDE = {'lifted': 0, 'rust': 1, 'dropped': 2}
    names = {}
    def fn(a):
        f = F[a]
        if f['name']: names[a] = f['name']
        return [a, f['bytes'], SIDE.get(f['side'], 0), len(pred[a] - {ROOT}), len(succ[a]), ran_of(a)]
    tree = []
    for n1, v1, fs1 in L1:
        isl = []
        for n2, v2, fs2 in L2_of(v1, fs1):
            fs2 = sorted(fs2, key=lambda a: -F[a]['bytes'])
            isl.append({'n': n2, 'v': v2, 'tag': tag_of(v2) if v2 is not None else None, 'f': [fn(a) for a in fs2]})
        tree.append({'n': n1, 'i': isl})
    data = {'tree': tree, 'names': {hex(a): n for a, n in names.items()}, 'ledger': bool(lp),
            'regions': [{'tag': t, 'v': v} for v, t in list(CALLOUTS.items())] + [{'tag': 'Network stack', 'v': NET[0]}]}
    tpl = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'islands-treemap.html')).read()
    open(HTML_OUT, 'w').write(tpl.replace('/*DATA*/null', json.dumps(data, separators=(',', ':'))))
    print('wrote', HTML_OUT, 'ledger' if lp else 'no ledger', sum(len(i['f']) for c in tree for i in c['i']), 'functions')
    sys.exit(0)

if POSTER:
    # Static poster: the game code in address order (link order, so slices are modules),
    # 20 slices of equal bytes, each split Rust / pruned / original. Names are the
    # commonest first words of the functions we have named in the slice.
    import re
    PAL = {'light': dict(rust='#257de0', pruned='#f47230', orig='#c4c4c4', surface='#ffffff', ink='#191919', ink2='#5a5a5a', rule='#e4e4e4'),
           'dark': dict(rust='#338ced', pruned='#e76624', orig='#5e5e5e', surface='#191919', ink='#efefef', ink2='#a8a8a8', rule='#333333')}
    rows = sorted((a, f['bytes'], f['side'], f['name']) for a, f in F.items() if not f['lib'] and f['bytes'])
    rows = [r for r in rows if r[2] in STATE]
    total = sum(r[1] for r in rows); NB = 20; per = total / NB
    bands = []; cur = []; acc = 0
    for r in rows:
        cur.append(r); acc += r[1]
        if acc >= per and len(bands) < NB - 1: bands.append(cur); cur = []; acc = 0
    if cur: bands.append(cur)
    SKIP = {'FIRST', 'FUNCTION', 'SCENE', 'SIM', 'TICK', 'VIEW', 'WORLD', 'VIRTUAL', 'CS', 'CRT', 'THE'}
    def bname(b):
        t = collections.Counter()
        for a, by, sd, n in b:
            w = re.split(r'[_ ]', n)[0].upper() if n else ''
            if w and w not in SKIP and len(w) > 1: t[w] += by
        top = [w for w, _ in t.most_common(2)]
        nm = {'HS': 'Scripts', 'UI': 'UI', 'AI': 'AI', 'HUD': 'HUD', 'CTF': 'CTF'}
        return ', '.join(nm.get(w, w.capitalize()) for w in top) or 'No names yet'
    def split(b):
        c = collections.Counter()
        for a, by, sd, n in b: c[sd] += by
        return c['rust'], c['dropped'], c['lifted']
    T = collections.Counter()
    for r in rows: T[r[2]] += r[1]
    pct = lambda v: round(100 * v / total)
    kb = lambda v: f"{v/1024:,.0f}"
    W = 1200; X0 = 40; BW = 1120
    BX, BWID = 400, 600
    o = []
    A = o.append
    A(f'<text x="{X0}" y="64" class="title">Retail Halo 2 was all original code. Today {pct(T["lifted"])}% still is.</text>')
    A(f'<text x="{X0}" y="104" class="sub">{pct(T["rust"])}% has moved to Rust and {pct(T["dropped"])}% has been pruned from the lift. Game code only: {kb(total)} KB, library code left out.</text>')
    y = 150
    for lab, parts in (('Retail', [('orig', total)]), ('Now', [('rust', T['rust']), ('pruned', T['dropped']), ('orig', T['lifted'])])):
        A(f'<text x="{X0}" y="{y+38}" class="bar">{lab}</text>')
        x = X0 + 110; full = BW - 110
        for k, v in parts:
            w = full * v / total
            A(f'<rect x="{x:.1f}" y="{y}" width="{max(w-2,1):.1f}" height="54" rx="3" fill="var(--{k})"/>')
            x += w
        y += 70
    y += 14
    for i, (k, nm, v) in enumerate((('rust', 'Rust', T['rust']), ('pruned', 'Pruned', T['dropped']), ('orig', 'Original', T['lifted']))):
        x = X0 + i * 380
        A(f'<rect x="{x}" y="{y}" width="14" height="14" rx="3" fill="var(--{k})"/>')
        A(f'<text x="{x+24}" y="{y+13}" class="lab">{nm}, {kb(v)} KB</text>')
        A(f'<text x="{x}" y="{y+68}" class="big">{pct(v)}%</text>')
    y += 124
    A(f'<line x1="{X0}" x2="{X0+BW}" y1="{y}" y2="{y}" stroke="var(--rule)"/>')
    A(f'<text x="{X0}" y="{y+40}" class="head">Where it moved</text>')
    A(f'<text x="{X0}" y="{y+66}" class="sub">The code in address order, in {len(bands)} slices of about {total/NB/1024:.0f} KB. Each bar is one slice.</text>')
    A(f'<text x="{X0+270}" y="{y+92}" class="addr">starts at</text>')
    y += 96; RH = 30
    for b in bands:
        r, d, l = split(b); n = r + d + l
        moved = round(100 * (r + d) / n)
        hot = moved >= 25
        A(f'<text x="{X0}" y="{y+17}" class="{"row hot" if hot else "row"}">{html.escape(bname(b))}</text>')
        A(f'<text x="{X0+270}" y="{y+17}" class="addr">{b[0][0]:#x}</text>')
        x = BX
        for k, v in (('rust', r), ('pruned', d), ('orig', l)):
            w = BWID * v / n
            if w > 0: A(f'<rect x="{x:.1f}" y="{y}" width="{max(w-2,1):.1f}" height="22" rx="2" fill="var(--{k})"/>')
            x += w
        if moved >= 10:
            A(f'<text x="{BX+BWID+14}" y="{y+17}" class="{"row hot" if hot else "row"}">{moved}% moved</text>')
        y += RH
    A(f'<text x="{X0}" y="{y+30}" class="note">Slices are consecutive stretches of the executable, laid out module by module by the linker; names come from the functions we have named in each. Moved = Rust or pruned.</text>')
    H = y + 56
    css = """.title{font:700 40px system-ui,sans-serif;fill:var(--ink)}.sub{font:20px system-ui,sans-serif;fill:var(--ink2)}
.bar{font:600 22px system-ui,sans-serif;fill:var(--ink)}.lab{font:600 20px system-ui,sans-serif;fill:var(--ink)}.big{font:700 56px system-ui,sans-serif;fill:var(--ink)}
.head{font:700 28px system-ui,sans-serif;fill:var(--ink)}.row{font:17px system-ui,sans-serif;fill:var(--ink2)}.row.hot{font-weight:700;fill:var(--ink)}
.addr{font:13px ui-monospace,Menlo,monospace;fill:var(--ink2)}.note{font:13px system-ui,sans-serif;fill:var(--ink2)}"""
    def vv(m): return ';'.join(f'--{k}:{v}' for k, v in PAL[m].items())
    open(POSTER, 'w').write(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" role="img" aria-label="Halo 2 game code: {pct(T["lifted"])} percent original, {pct(T["rust"])} percent Rust, {pct(T["dropped"])} percent pruned, by address slice">'
        f'<style>:root{{{vv("light")}}}@media (prefers-color-scheme:dark){{:root{{{vv("dark")}}}}}{css}</style>'
        f'<rect width="{W}" height="{H}" fill="var(--surface)"/>' + '\n'.join(o) + '</svg>')
    print('wrote', POSTER, f"{total//1024} KB", {k: pct(v) for k, v in T.items()})
    sys.exit(0)
# Squarify.
def squarify(items, x, y, w, h):
    items = [it for it in items if it[0] > 0]
    tot = sum(s for s, _ in items); out = []
    if tot <= 0 or w <= 0 or h <= 0: return out
    items = sorted(items, key=lambda t: -t[0]); sc = w * h / tot
    items = [(s * sc, d) for s, d in items]
    def worst(row, side):
        s = sum(r for r, _ in row); return max(max(side*side*r/(s*s), (s*s)/(side*side*r)) for r, _ in row)
    while items:
        side = min(w, h); row = [items.pop(0)]
        while items and worst(row + [items[0]], side) <= worst(row, side): row.append(items.pop(0))
        s = sum(r for r, _ in row); thick = s / side
        off = 0
        for r, d in row:
            ln = r / thick
            if w >= h: out.append((x, y + off, thick, ln, d))
            else: out.append((x + off, y, ln, thick, d))
            off += ln
        if w >= h: x += thick; w -= thick
        else: y += thick; h -= thick
    return out
W, H = 760, 560
def leaves(fs):
    big = [a for a in fs if F[a]['bytes'] >= 160]
    small = collections.defaultdict(int)
    for a in fs:
        if F[a]['bytes'] < 160: small[F[a]['side']] += F[a]['bytes']
    L = [(F[a]['bytes'], ('f', a)) for a in big]
    L += [(b, ('s', s)) for s, b in small.items()]
    return L
layout = []  # (level, x, y, w, h, payload)
for (x, y, w, h, l1) in squarify([(by(fs), (n, v, fs)) for n, v, fs in L1], 0, 0, W, H):
    n1, v1, fs1 = l1; layout.append((1, x, y, w, h, l1))
    for (x2, y2, w2, h2, l2) in squarify([(by(fs), (n, v, fs)) for n, v, fs in L2_of(v1, fs1)], x+1.5, y+1.5, w-3, h-3):
        layout.append((2, x2, y2, w2, h2, l2))
        for (x3, y3, w3, h3, lf) in squarify(leaves(l2[2]), x2+0.5, y2+0.5, w2-1, h2-1):
            layout.append((3, x3, y3, w3, h3, lf))
COL = {'light': {'lifted': '#b8b8b8', 'rust': '#257de0', 'dropped': '#f47230', 'surface': '#ffffff', 'ink': '#191919', 'ink2': '#666666', 'retail': '#b8b8b8'},
       'dark': {'lifted': '#5e5e5e', 'rust': '#338ced', 'dropped': '#e76624', 'surface': '#191919', 'ink': '#efefef', 'ink2': '#9c9c9c', 'retail': '#5e5e5e'}}
def panel(now, ox, oy, cls):
    o = []
    for lv, x, y, w, h, p in layout:
        X, Y = ox + x, oy + y
        if lv == 3:
            kind, a = p
            st = F[a]['side'] if kind == 'f' else a
            if st not in STATE: st = 'lifted'
            fill = f"var(--{st if now else 'retail'})"
            tip = (f"{label(a)}: {F[a]['bytes']} bytes, {STATE[st]}" if kind == 'f' else f"small functions: {STATE[st]}")
            if not now: tip = tip.rsplit(',', 1)[0] + ', original'
            o.append(f'<rect x="{X:.1f}" y="{Y:.1f}" width="{max(w-0.6,0):.1f}" height="{max(h-0.6,0):.1f}" fill="{fill}"><title>{html.escape(tip)}</title></rect>')
    for lv, x, y, w, h, p in layout:
        X, Y = ox + x, oy + y
        if lv == 2 and w > 4 and h > 4:
            o.append(f'<rect x="{X:.1f}" y="{Y:.1f}" width="{w:.1f}" height="{h:.1f}" fill="none" stroke="var(--surface)" stroke-width="1"/>')
        if lv == 1:
            o.append(f'<rect x="{X:.1f}" y="{Y:.1f}" width="{w:.1f}" height="{h:.1f}" fill="none" stroke="var(--surface)" stroke-width="3"/>')
    for lv, x, y, w, h, p in layout:
        if lv == 1 and w > 90 and h > 40:
            n = p[0] if len(p[0]) < w/6.5 else p[0][:int(w/6.5)-1] + '…'
            o.append(f'<text x="{ox+x+4:.1f}" y="{oy+y+h-5:.1f}" class="sys">{html.escape(n)}</text>')
    # Callouts: outline + label for known islands (L2 by entry) and the network range.
    placed = []; labelled = set()
    cands = []
    for lv, x, y, w, h, p in layout:
        if lv != 2: continue
        n, v, fs = p
        tag = CALLOUTS.get(v)
        if v is not None and NET[0] <= v < NET[1]: tag = 'Network stack'
        if tag and w > 6 and h > 6: cands.append((w*h, tag, x, y, w, h))
    for _, tag, x, y, w, h in sorted(cands, reverse=True):
        X, Y = ox + x, oy + y
        o.append(f'<rect x="{X+1:.1f}" y="{Y+1:.1f}" width="{max(w-2,1):.1f}" height="{max(h-2,1):.1f}" fill="none" stroke="var(--ink)" stroke-width="1.5" stroke-dasharray="4 2"/>')
        if tag in labelled: continue
        lw = 6.6 * len(tag) + 6; lx, ly = X + 2, Y - 4 if Y - 16 > oy else Y + h + 13
        box = (lx, ly - 11, lx + lw, ly + 3)
        for _ in range(6):
            if not any(not (box[2] < b[0] or box[0] > b[2] or box[3] < b[1] or box[1] > b[3]) for b in placed): break
            ly += 15; box = (lx, ly - 11, lx + lw, ly + 3)
        placed.append(box); labelled.add(tag)
        o.append(f'<text x="{lx:.1f}" y="{ly:.1f}" class="lab">{html.escape(tag)}</text>')
    return '\n'.join(o)
tot = collections.Counter(); 
for a, f in F.items():
    if not f['lib']: tot[f['side']] += f['bytes']
title_now = f"Now: {tot['rust']//1024} KB Rust, {tot['dropped']//1024} KB pruned, {tot['lifted']//1024} KB original"
retail_kb = sum(tot.values()) // 1024
style = """
.lab{font:600 11px system-ui,sans-serif;fill:var(--ink);paint-order:stroke;stroke:var(--surface);stroke-width:3px}
.sys{font:11px system-ui,sans-serif;fill:var(--ink2);paint-order:stroke;stroke:var(--surface);stroke-width:3px} .h{font:600 14px system-ui,sans-serif;fill:var(--ink)} .s{font:12px system-ui,sans-serif;fill:var(--ink2)}
svg{background:var(--surface)} rect[fill^="var"]:hover{stroke:var(--ink);stroke-width:1.5}
"""
def vars_css(m):
    k = COL[m]; return ';'.join(f'--{n}:{v}' for n, v in k.items())
legend_y = 2*H + 110
def svg(theme_css):
    legend = ''.join(f'<rect x="{20+i*210}" y="{legend_y}" width="12" height="12" rx="2" fill="var(--{k})"/><text x="{38+i*210}" y="{legend_y+11}" class="s">{v}</text>'
                     for i, (k, v) in enumerate(STATE.items()))
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W+40} {2*H+140}" width="{W+40}" role="img" aria-label="Treemap of Halo 2's code by single-entry island, retail against now">
<style>{theme_css}{style}</style>
<text x="20" y="22" class="h">Retail Halo 2: {retail_kb} KB of game code, all original</text>
<text x="20" y="40" class="s">Outer blocks are systems (graph clusters); inner blocks are islands, code reachable only through one entry; tiles are functions, sized by bytes.</text>
<g>{panel(False, 20, 50, 'r')}</g>
<text x="20" y="{H+82}" class="h">{title_now}</text>
<g>{panel(True, 20, H+92, 'n')}</g>
{legend}
</svg>'''
light = ':root{' + vars_css('light') + '}'
open(out_svg, 'w').write(svg(light))
dark = '@media (prefers-color-scheme: dark){:root{' + vars_css('dark') + '}}'
open(out_html, 'w').write(f'<!doctype html><meta charset="utf-8"><title>Halo 2 islands</title><style>body{{margin:0;background:var(--surface)}}</style>' + svg(light + dark))
# Table: L1 islands.
rows = ["| System (largest named function) | KB | Original | Rust | Pruned |", "|---|---:|---:|---:|---:|"]
for n, v, fs in L1:
    cc = collections.Counter()
    for a in fs:
        if not F[a]['lib']: cc[F[a]['side']] += F[a]['bytes']
    t = sum(cc.values()) or 1
    rows.append(f"| {n} | {t//1024} | {100*cc['lifted']//t}% | {100*cc['rust']//t}% | {100*cc['dropped']//t}% |")
open(out_tab, 'w').write('\n'.join(rows) + '\n')
print(title_now, '| retail', retail_kb, 'KB | leaves', sum(1 for l in layout if l[0] == 3))
