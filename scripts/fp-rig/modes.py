"""modes.py MAP JMAD_NAME: the graph's mode:class:type tree with action counts and the blend screens."""
import sys, os, struct
sys.path.insert(0, os.path.dirname(__file__))
from h2map import Map
m = Map(sys.argv[1])
(name, t), = m.find('jmad', sys.argv[2])
a = t[2]
print(name)
anims = m.block(a, 0x2c, 0x6c)
anames = [m.sid(m.u32(x, 0)) for x in anims]
for md in m.block(a, 0x34, 0x14):
    for c in m.block(md, 4, 0x14):
        types = []
        for ty in m.block(c, 4, 0x34):
            types.append('%s(%d/%d)' % (m.sid(m.u32(ty, 0)), len(m.block(ty, 4, 8)), len(m.block(ty, 0xc, 8))))
        print('  %s:%s -> %s' % (m.sid(m.u32(md, 0)), m.sid(m.u32(c, 0)), ' '.join(types)))
print('blend screens')
for i, b in enumerate(m.block(a, 0x24, 0x1c)):
    ry, ly = struct.unpack('<ff', m.v(b + 4, 8))
    rf, lf = struct.unpack('<hh', m.v(b + 0xc, 4))
    dp, up = struct.unpack('<ff', m.v(b + 0x10, 8))
    df, uf = struct.unpack('<hh', m.v(b + 0x18, 4))
    users = [n for x, n in zip(anims, anames) if struct.unpack('<b', m.v(x + 0x12, 1))[0] == i]
    print('  %d %s yaw r %.4f x%d l %.4f x%d pitch d %.4f x%d u %.4f x%d  used by %d: %s' % (
        i, m.sid(m.u32(b, 0)), ry, rf, ly, lf, dp, df, up, uf, len(users), users[:4]))
if len(sys.argv) > 3:
    for x, n in zip(anims, anames):
        if sys.argv[3] in n:
            typ, fi, bs, nc = struct.unpack('<BBbB', m.v(x + 0x10, 4))
            print('  anim %-45s type %d frames %d screen %d' % (n, typ, m.i16(x + 0x14), bs))
