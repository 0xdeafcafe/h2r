"""jumptab.py: decode 0x1665c2's state -> first-person action string ID table (retail XBE),
names from ascension's string IDs."""
import sys, os, struct
sys.path.insert(0, os.path.dirname(__file__))
from h2map import Map
from h2map import XBE as X
d = open(X, 'rb').read()
base = struct.unpack_from('<I', d, 0x104)[0]
nsec, sec_addr = struct.unpack_from('<II', d, 0x11c)
secs = []
for i in range(nsec):
    o = sec_addr - base + i * 0x38
    flags, va, vsz, raw, rsz = struct.unpack_from('<IIIII', d, o)
    secs.append((raw, rsz, va))


def at(va, n):
    for raw, rsz, sva in secs:
        if sva <= va < sva + rsz:
            return d[raw + va - sva: raw + va - sva + n]


m = Map('ascension')
table = 0x1666aa
for state in range(0x29):
    tgt = struct.unpack('<I', at(table + state * 4, 4))[0]
    code = at(tgt, 6)
    if code[0] == 0xb8:
        sid = struct.unpack_from('<I', code, 1)[0]
        print('%2d (0x%02x) -> 0x%06x mov eax,0x%08x %s' % (state, state, tgt, sid, m.sid(sid)))
    else:
        print('%2d (0x%02x) -> 0x%06x %s (none: -1)' % (state, state, tgt, code.hex()))
