"""Per-frame rotations of one first-person jmad animation (codec 4 to 7 keyed streams), for the
middle-finger gesture's pose (docs/extensions/game/vr-head-look.md, "The middle finger").

usage: python3 -I sprint_pose.py MAP 'weapon substring' ANIM_NAME [FRAME ...]
       e.g. sprint_pose.py ascension 'smg\\smg' first_person:dual:sprint:var0 0 10 20

Prints, per left-hand finger bone, the rotation angle (degrees) at each asked frame (all frames
when none are given), and with FRAME the quaternion x y z w. Layout: docs/formats/tags/animation.md.
Read-only; reads `disc/halo2.iso` or `H2_ISO`.
"""
import math
import struct
import sys

sys.path.insert(0, __import__('os').path.dirname(__file__))
from h2map import Map, raw


def q_of(b, o):
    q = struct.unpack_from('<4h', b, o)
    n = math.sqrt(sum(x * x for x in q)) or 1
    return tuple(x / n for x in q)


def bits(flags, n):
    return [i for i in range(n) if flags[i // 8] >> (i % 8) & 1]


def keyed_rot(s, rank, frame):
    """Rotation of the `rank`-th rotation channel of a keyed stream at `frame`."""
    codec = s[0]
    tw = 1 if codec in (4, 6) else 2
    times_at = struct.unpack_from('<I', s, 0x14)[0]
    vals_at = struct.unpack_from('<I', s, 0x20)[0]
    w = struct.unpack_from('<I', s, 0x30 + rank * 4)[0]
    count, first = w & 0xfff, w >> 12

    def time(k):
        o = times_at + (first + k) * tw
        return s[o] if tw == 1 else struct.unpack_from('<H', s, o)[0]

    lo = 0
    for k in range(count):
        if time(k) <= frame:
            lo = k
    a = q_of(s, vals_at + (first + lo) * 8)
    if lo + 1 >= count or time(lo) >= frame:
        return a
    b = q_of(s, vals_at + (first + lo + 1) * 8)
    t0, t1 = time(lo), time(lo + 1)
    f = (frame - t0) / (t1 - t0)
    if sum(x * y for x, y in zip(a, b)) < 0:
        b = tuple(-x for x in b)
    q = tuple(x + (y - x) * f for x, y in zip(a, b))
    n = math.sqrt(sum(x * x for x in q)) or 1
    return tuple(x / n for x in q)


def angle(q):
    return math.degrees(2 * math.acos(min(1.0, abs(q[3]))))


def main():
    mp, filt, anim = sys.argv[1:4]
    frames = [int(x) for x in sys.argv[4:]]
    m = Map(mp)
    weap = [t for n, t in m.find('weap') if filt in n][0]
    jm = m.tag(m.u32(m.block(weap[2], 0x2a8, 0x10)[0], 0xc))[2]
    names = [m.sid(m.u32(n, 0)) for n in m.block(jm, 0xc, 0x20)]
    res = m.block(jm, 0xac, 0x14)
    for a in m.block(jm, 0x2c, 0x6c):
        if m.sid(m.u32(a, 0)) != anim:
            continue
        nc = m.v(a + 0x13, 1)[0]
        nframes = m.i16(a + 0x14)
        ri, off = struct.unpack('<II', m.v(a + 0x24, 8))
        sfs, afs = m.v(a + 0x3c, 2)
        ssz = struct.unpack('<H', m.v(a + 0x42, 2))[0]
        asz = struct.unpack('<I', m.v(a + 0x48, 4))[0]
        rsz, rptr = struct.unpack('<II', m.v(res[ri] + 4, 8))
        blob = raw(m, rptr, rsz)[off:]
        st = blob[ssz:ssz + asz]
        fl = blob[ssz + asz:]
        w = sfs // 3
        w2 = afs // 3
        rot_flags = fl[sfs:sfs + w2]
        rot_nodes = bits(rot_flags, nc)
        assert st[0] in (4, 5, 6, 7), 'codec %d' % st[0]
        fingers = [i for i, n in enumerate(names) if n.startswith('l_') and n.endswith(('_low', '_mid', '_tip'))]
        print('%s: %d frames, %d rotation channels, codec %d' % (anim, nframes, len(rot_nodes), st[0]))
        print('l_ finger nodes with a channel:', [names[i] for i in fingers if i in rot_nodes])
        for f in frames or range(nframes):
            row = []
            for i in fingers:
                if i in rot_nodes:
                    q = keyed_rot(st, rot_nodes.index(i), f)
                    row.append('%s %5.1f' % (names[i][2:], angle(q)))
                    if frames:
                        print('  frame %2d %-14s q %s' % (f, names[i], ' '.join('%+.4f' % x for x in q)))
            print('frame %2d: %s' % (f, ' | '.join(row)))
        return
    sys.exit('no animation %s' % anim)


main()
