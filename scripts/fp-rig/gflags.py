"""gflags.py MAP...: over every first-person graph (characters\\...\\fp\\...), check the node flag
word (+0xa) against the names, and the +0x5c / +0x7c node masks against flag 0x20."""
import sys, os, struct
sys.path.insert(0, os.path.dirname(__file__))
from h2map import Map, Iso
iso = Iso()
seen = set()
bad = []
count = 0
flagnames = {}
for mp in sys.argv[1:]:
    m = Map(mp, iso)
    for name, t in m.find('jmad'):
        if '\\fp\\' not in name or name in seen:
            continue
        seen.add(name)
        a = t[2]
        nodes = []
        for x in m.block(a, 0xc, 0x20):
            nodes.append((m.sid(m.u32(x, 0)), struct.unpack('<H', m.v(x + 0xa, 2))[0]))
        if not any(n.startswith('l_') for n, _ in nodes):
            continue
        count += 1
        left = struct.unpack('<8I', m.v(a + 0x5c, 32))
        right = struct.unpack('<8I', m.v(a + 0x7c, 32))
        lm = sum(w << (32 * i) for i, w in enumerate(left))
        rm = sum(w << (32 * i) for i, w in enumerate(right))
        for i, (n, f) in enumerate(nodes):
            flagnames.setdefault(f, set()).add(n if not n[:2] in ('l_', 'r_') or n.endswith('hand') else n[:2] + '*')
            if bool(f & 0x20) != n.startswith('l_'):
                bad.append((name, n, 'flag 0x20'))
            if bool(lm >> i & 1) != bool(f & 0x20):
                bad.append((name, n, 'left mask'))
            if bool(rm >> i & 1) == bool(lm >> i & 1) and n != 'camera_control':
                bad.append((name, n, 'right mask not the complement'))
            if bool(f & 0x8) != (n == 'l_hand') or bool(f & 0x10) != (n == 'r_hand'):
                bad.append((name, n, 'hand flags'))
print('graphs with arms:', count)
for f in sorted(flagnames):
    print('flags 0x%04x: %s' % (f, sorted(flagnames[f])[:12]))
print('mismatches:', len(bad))
for b in bad[:30]:
    print(' ', b)
