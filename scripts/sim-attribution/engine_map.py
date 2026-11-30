#!/usr/bin/env python3
"""The engine map's numbers from the call and data graph (docs/retail/engine-map/README.md).

Reads ~/Library/Caches/h2recomp/graph/h2.db read-only (built by `h2 graph build`,
docs/apps/cli/graph.md) and puts each function in one of the fifteen groups of
docs/rewrites/sim-bridge/lifted-to-rust-map.md, by the owner map in owner_map.py plus
three rules: library sections are Maths/CRT/XDK, 0xa4000..0xb5270 is Network, and
a function below 0x2d0000 at an address not a multiple of 16 is UI/HUD unless its
window is first person.

    engine_map.py groups              size, sides and owner-map confidence per group
    engine_map.py calls               the group-to-group matrix of direct call pairs
    engine_map.py data                the writer-to-reader matrix of shared globals
    engine_map.py group "UI/HUD"      one group: calls in and out, entries, globals
    engine_map.py order 0x137fe0      a function's direct callees in call-site order
    --db FILE                         another database
"""
import collections
import os
import sqlite3
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from owner_map import owner  # noqa: E402

GROUPS = {
    'AI': ['ai.'], 'HaloScript': ['hs', 'ai.hs'], 'Physics/Havok': ['havok', 'havok_glue'],
    'Animation': ['anim'],
    'Objects/units/weapons/vehicles': ['obj', 'light', 'unit', 'dmg', 'biped', 'veh', 'weap', 'dev', 'model'],
    'Collision': ['coll'], 'Effects': ['fx', 'func'],
    'Players/input/camera/FP': ['players', 'camera', 'fp', 'input'], 'Game engine': ['gameeng'],
    'Network': ['net'], 'UI/HUD': ['ui'], 'Render front-end': ['render'], 'Sound': ['sound'],
    'Cache/tags/IO/pools/shell': ['cache', 'main', 'data'], 'Maths/CRT/XDK': ['math', 'crt'],
}
SHORT = dict(zip(GROUPS, ['AI', 'HS', 'PHY', 'ANM', 'OBJ', 'COL', 'FX', 'PLY', 'GE', 'NET', 'UI',
                          'RND', 'SND', 'SHL', 'XDK']))
LIBRARY_SECTIONS = {'D3D', 'DSOUND', 'WMADEC', 'XNET', 'XONLINE', 'XPP'}
DIRECT = ('call', 'tail', 'branch')


def group_of(addr, section):
    if section in LIBRARY_SECTIONS or section.startswith('BINK'):
        return 'Maths/CRT/XDK'
    family, _ = owner(addr)
    if 0xa4000 <= addr < 0xb5270:
        family = 'net'
    if addr < 0x2d0000 and addr % 16 and family != 'fp':
        family = 'ui'
    if family in ('hs', 'ai.hs'):
        return 'HaloScript'
    if family.startswith('ai.'):
        return 'AI'
    for g, families in GROUPS.items():
        if family in families:
            return g
    return 'Maths/CRT/XDK'


def main(argv):
    db = os.path.expanduser('~/Library/Caches/h2recomp/graph/h2.db')
    if '--db' in argv:
        i = argv.index('--db')
        db = argv[i + 1]
        del argv[i:i + 2]
    if not argv:
        print(__doc__)
        return 2
    con = sqlite3.connect(f'file:{db}?mode=ro', uri=True)
    fns = {}
    for addr, _stop, size, section, _src, name, side, _lib in con.execute('select * from functions'):
        fns[addr] = dict(size=size, name=name, side=side, g=group_of(addr, section), conf=owner(addr)[1])
    g = lambda a: fns[a]['g'] if a in fns else None

    pairs = collections.Counter()
    callers = collections.defaultdict(set)
    for caller, callee, kind, _site, _n in con.execute('select * from calls where kind in (?,?,?)', DIRECT):
        if g(caller) and g(callee) and g(caller) != g(callee):
            pairs[(g(caller), g(callee))] += 1
            callers[callee].add(caller)

    writers = collections.defaultdict(lambda: collections.defaultdict(set))
    readers = collections.defaultdict(lambda: collections.defaultdict(set))
    for func, base, _d, _p, _s, rd, wr, _a, _site, _n in con.execute('select * from accesses'):
        if g(func):
            if wr:
                writers[base][g(func)].add(func)
            if rd:
                readers[base][g(func)].add(func)
    names = collections.defaultdict(list)
    for name, addr, *_ in con.execute('select * from regions'):
        names[addr].append(name)

    def matrix(cell):
        print('       ' + ' '.join(f'{SHORT[b]:>5}' for b in GROUPS))
        for a in GROUPS:
            print(f'{SHORT[a]:>6} ' + ' '.join(f'{cell(a, b):>5}' for b in GROUPS))

    cmd = argv[0]
    if cmd == 'groups':
        for name in GROUPS:
            members = [f for f in fns.values() if f['g'] == name]
            sides = collections.Counter(f['side'] for f in members)
            conf = collections.Counter(f['conf'] for f in members)
            print(f'{name}: {len(members)} functions, {sum(f["size"] for f in members)} bytes, '
                  f'{dict(sides)}, owner map {dict(conf)}')
    elif cmd == 'calls':
        matrix(lambda a, b: pairs[(a, b)])
    elif cmd == 'data':
        flows = collections.Counter()
        for base in set(writers) | set(readers):
            for w in writers[base]:
                for r in readers[base]:
                    if w != r:
                        flows[(w, r)] += 1
        matrix(lambda a, b: flows[(a, b)])
    elif cmd == 'group':
        name = argv[1]
        members = [a for a in fns if fns[a]['g'] == name]
        print('in ', sorted(((SHORT[a], v) for (a, b), v in pairs.items() if b == name), key=lambda x: -x[1]))
        print('out', sorted(((SHORT[b], v) for (a, b), v in pairs.items() if a == name), key=lambda x: -x[1]))
        entries = []
        for a in members:
            outside = [c for c in callers[a] if g(c) != name]
            if outside:
                entries.append((len(outside), a, collections.Counter(SHORT[g(c)] for c in outside)))
        print(f'entries: {len(entries)}')
        for n, a, by in sorted(entries, reverse=True)[:25]:
            print(f'  0x{a:x} {fns[a]["name"]} {n} {dict(by.most_common(4))}')
        print('globals written and read outside:')
        rows = []
        for base in writers:
            if name in writers[base]:
                out = {SHORT[k]: len(v) for k, v in readers[base].items() if k != name}
                if out:
                    rows.append((sum(out.values()), base, len(writers[base][name]), out))
        for _n, base, nw, out in sorted(rows, reverse=True)[:20]:
            print(f'  0x{base:x} {names.get(base, [""])[0]} writers {nw} readers {out}')
    elif cmd == 'order':
        addr = int(argv[1], 16)
        for callee, kind, site in con.execute(
                'select callee, kind, site from calls where caller = ? and kind in (?,?,?) order by site',
                (addr, *DIRECT)):
            print(f'0x{site:x} 0x{callee:x} {fns.get(callee, {}).get("name", "")} {g(callee)} {kind}')
    else:
        print(__doc__)
        return 2
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
