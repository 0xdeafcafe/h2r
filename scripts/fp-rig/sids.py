"""sids.py MAP NAME...: the string ID value of each name (length << 24 | index), or a value's name."""
import sys, os, struct
sys.path.insert(0, os.path.dirname(__file__))
from h2map import Map
m = Map(sys.argv[1])
names = {}
for i in range(m.sid_count):
    o = struct.unpack_from('<I', m.sid_arr, i * 4)[0]
    s = m.sid_blob[o:m.sid_blob.index(b'\0', o)].decode('latin1')
    names.setdefault(s, i)
for a in sys.argv[2:]:
    if a.startswith('0x'):
        print(a, m.sid(int(a, 16)))
    else:
        i = names.get(a)
        print(a, None if i is None else '0x%08x' % ((len(a) << 24) | i))
