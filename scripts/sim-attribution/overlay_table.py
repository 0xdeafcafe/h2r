#!/usr/bin/env python3
"""Per-group overlay table for docs/rewrites/overlay.md.

Reads the call graph database (read-only, `h2 graph build` writes it) and
groups every function by `owner_map.owner`. Prints the markdown table, the
bars and the owner counts the page quotes.

    python3 scripts/sim-attribution/overlay_table.py [h2.db]
"""
import os
import sqlite3
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from owner_map import owner  # noqa: E402

GROUPS = {
    'ai': 'AI', 'hs': 'HaloScript', 'havok': 'Physics/Havok', 'havok_glue': 'Physics/Havok',
    'anim': 'Animation', 'coll': 'Collision', 'fx': 'Effects', 'func': 'Effects',
    'players': 'Players/input/camera/FP', 'input': 'Players/input/camera/FP',
    'camera': 'Players/input/camera/FP', 'fp': 'Players/input/camera/FP',
    'gameeng': 'Game engine', 'net': 'Network', 'ui': 'UI/HUD', 'render': 'Render front-end',
    'sound': 'Sound', 'cache': 'Cache/tags/IO/pools/shell', 'data': 'Cache/tags/IO/pools/shell',
    'main': 'Cache/tags/IO/pools/shell', 'math': 'Maths/CRT/XDK', 'crt': 'Maths/CRT/XDK',
}
for k in ('obj', 'unit', 'dmg', 'biped', 'veh', 'weap', 'dev', 'light', 'model'):
    GROUPS[k] = 'Objects/units/weapons/vehicles'
ORDER = ['AI', 'HaloScript', 'Physics/Havok', 'Animation', 'Objects/units/weapons/vehicles',
         'Collision', 'Effects', 'Players/input/camera/FP', 'Game engine', 'Network', 'UI/HUD',
         'Render front-end', 'Sound', 'Cache/tags/IO/pools/shell', 'Maths/CRT/XDK']
COLS = ['rust', 'hooked', 'lifted', 'dropped', 'host']


def group(addr):
    family = owner(addr)[0]
    return 'HaloScript' if family == 'ai.hs' else GROUPS[family.split('.')[0]]


def kb(n):
    return f"{n / 1024:,.0f}" if n >= 10240 else f"{n / 1024:,.1f}"


def main():
    path = sys.argv[1] if len(sys.argv) > 1 else os.path.expanduser('~/Library/Caches/h2recomp/graph/h2.db')
    db = sqlite3.connect(f'file:{path}?mode=ro', uri=True)
    host = {r[0] for r in db.execute("select addr from owners where side='host'")}
    hook = {r[0] for r in db.execute("select addr from owners where side='hook'")}
    rows = {g: {c: [0, 0] for c in COLS} for g in ORDER}
    for addr, size, side in db.execute('select addr, bytes, side from functions'):
        state = 'host' if addr in host else side
        if state == 'lifted' and addr in hook:
            state = 'hooked'
        cell = rows[group(addr)][state]
        cell[0] += 1
        cell[1] += size
    total = {c: [sum(rows[g][c][0] for g in ORDER), sum(rows[g][c][1] for g in ORDER)] for c in COLS}
    fmt = lambda v: f"{v[0]:,} / {kb(v[1])}" if v[0] else '0'
    print('| Group | Rust | Hooked | Lifted | Pruned | Host | Total |')
    print('|---|---:|---:|---:|---:|---:|---:|')
    for g in ORDER:
        n = sum(rows[g][c][0] for c in COLS)
        b = sum(rows[g][c][1] for c in COLS)
        print(f"| {g} | " + ' | '.join(fmt(rows[g][c]) for c in COLS) + f" | {n:,} / {kb(b)} |")
    n = sum(total[c][0] for c in COLS)
    b = sum(total[c][1] for c in COLS)
    print('| **All** | ' + ' | '.join('**' + fmt(total[c]) + '**' for c in COLS) + f" | **{n:,} / {kb(b)}** |")
    glyph = {'rust': '█', 'hooked': '▓', 'lifted': '░', 'dropped': '·', 'host': '▒'}
    width = 40
    print()
    for g in ORDER + ['All']:
        d = total if g == 'All' else rows[g]
        t = sum(d[c][1] for c in COLS)
        bar = ''.join(glyph[c] * round(width * d[c][1] / t) for c in COLS)[:width].ljust(width, '░')
        print(f"{g:<31} {bar} {kb(t):>6} KB  Rust+hook {100 * (d['rust'][1] + d['hooked'][1]) / t:4.1f}%  "
              f"pruned {100 * d['dropped'][1] / t:4.1f}%")
    print()
    print('owners by side and kind:')
    for side, kind, n in db.execute('select side, kind, count(*) from owners group by 1, 2'):
        print(f'  {side}:{kind} {n}')


if __name__ == '__main__':
    main()
