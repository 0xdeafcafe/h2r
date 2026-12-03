"""Frame 0 of a jmad animation, per node (local rotation, translation), for codecs 1, 3, 4-7, 8.
Layout from docs/formats/tags/animation.md."""
import struct, math
from h2map import raw


def _q(b, o):
    q = struct.unpack_from('<4h', b, o)
    n = math.sqrt(sum(x * x for x in q)) or 1
    return tuple(x / n for x in q)


def _qf(b, o):
    q = struct.unpack_from('<4f', b, o)
    n = math.sqrt(sum(x * x for x in q)) or 1
    return tuple(x / n for x in q)


def _bits(flags, n):
    return [i for i in range(n) if flags[i // 8] >> (i % 8) & 1]


def _stream(s, rot_nodes, tr_nodes, frame=0):
    codec = s[0]
    rots, trs = {}, {}
    if codec == 1:
        to = struct.unpack_from('<I', s, 0xc)[0]
        for k, n in enumerate(rot_nodes):
            rots[n] = _q(s, 0x20 + k * 8)
        for k, n in enumerate(tr_nodes):
            trs[n] = struct.unpack_from('<3f', s, to + k * 12)
    elif codec in (2, 3, 8):
        to = struct.unpack_from('<I', s, 0xc)[0]
        rs, ts = struct.unpack_from('<II', s, 0x14)
        for k, n in enumerate(rot_nodes):
            if codec == 3:
                rots[n] = _q(s, 0x20 + k * rs + frame * 8)
            else:
                rots[n] = _qf(s, 0x20 + k * rs + frame * 16)
        for k, n in enumerate(tr_nodes):
            trs[n] = struct.unpack_from('<3f', s, to + k * ts + frame * 12)
    elif codec in (4, 5, 6, 7):
        tw_off, = struct.unpack_from('<I', s, 0xc)
        rt, tt = struct.unpack_from('<II', s, 0x14)
        rv, tv = struct.unpack_from('<II', s, 0x20)
        tv = struct.unpack_from('<I', s, 0x24)[0]
        for k, n in enumerate(rot_nodes):
            w = struct.unpack_from('<I', s, 0x30 + k * 4)[0]
            first = w >> 12
            rots[n] = _q(s, rv + first * 8)  # first key is at frame 0 on the disc
        for k, n in enumerate(tr_nodes):
            w = struct.unpack_from('<I', s, tw_off + k * 4)[0]
            first = w >> 12
            trs[n] = struct.unpack_from('<3f', s, tv + first * 12)
    else:
        raise ValueError('codec %d' % codec)
    return rots, trs


def frame0(m, jmad_addr, anim_name):
    anims = m.block(jmad_addr, 0x2c, 0x6c)
    res = m.block(jmad_addr, 0xac, 0x14)
    for a in anims:
        if m.sid(m.u32(a, 0)) != anim_name:
            continue
        nc = m.v(a + 0x13, 1)[0]
        ri, off = struct.unpack('<II', m.v(a + 0x24, 8))
        sfs, afs = m.v(a + 0x3c, 2)
        ssz = struct.unpack('<H', m.v(a + 0x42, 2))[0]
        asz = struct.unpack('<I', m.v(a + 0x48, 4))[0]
        rsz, rptr = struct.unpack('<II', m.v(res[ri] + 4, 8))
        blob = raw(m, rptr, rsz)[off:]
        st, an = blob[:ssz], blob[ssz:ssz + asz]
        fl = blob[ssz + asz:]
        w = sfs // 3
        sflags = [fl[i * w:(i + 1) * w] for i in range(3)]
        w2 = afs // 3
        aflags = [fl[sfs + i * w2: sfs + (i + 1) * w2] for i in range(3)]
        rots, trs = {}, {}
        if ssz:
            r, t = _stream(st, _bits(sflags[0], nc), _bits(sflags[1], nc))
            rots.update(r); trs.update(t)
        if asz:
            r, t = _stream(an, _bits(aflags[0], nc), _bits(aflags[1], nc))
            rots.update(r); trs.update(t)
        return rots, trs
    return None
