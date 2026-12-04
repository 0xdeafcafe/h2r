"""grip.py MAP...: per first-person weapon (each weap's first_person[0], the Chief's), where node 0 is
against the right hand at idle frame 0, and where its barrel points.

Columns: weapon, fp mode node 0 name, its graph parent, the palm centre (mean of the hand's
*_low finger roots) in the node-0 frame, the muzzle marker (primary_trigger) in the node-0
frame and the marker's forward, the angle between the marker's forward and node 0's +x."""
import sys, os, struct, math
sys.path.insert(0, os.path.dirname(__file__))
from h2map import Map, Iso
from anim0 import frame0


def qmul(a, b):
    ax, ay, az, aw = a; bx, by, bz, bw = b
    return (aw*bx + ax*bw + ay*bz - az*by, aw*by - ax*bz + ay*bw + az*bx,
            aw*bz + ax*by - ay*bx + az*bw, aw*bw - ax*bx - ay*by - az*bz)


def qrot(q, v):
    r = qmul(qmul(q, (v[0], v[1], v[2], 0.0)), (-q[0], -q[1], -q[2], q[3]))
    return r[:3]


def qinv(q):
    return (-q[0], -q[1], -q[2], q[3])


def norm(q):
    n = math.sqrt(sum(c*c for c in q)) or 1
    return tuple(c/n for c in q)


def sub(a, b):
    return tuple(x - y for x, y in zip(a, b))


def add(a, b):
    return tuple(x + y for x, y in zip(a, b))


def fmt(v):
    return '(' + ', '.join('%+.3f' % x for x in v) + ')'


iso = Iso()
seen = set()
maps = sys.argv[1:]
anim_name = os.environ.get('ANIM', 'first_person:idle')
char = int(os.environ.get('CHAR', '0'))
for mp in maps:
    m = Map(mp, iso)
    arms_default = {}
    arm_rotations = {}
    g = m.find('matg')[0][1][2]
    reps = [r for r in m.block(g, 0x138, 0xbc) if m.tag(m.u32(r, 4))]
    if reps:
        rep = reps[min(char, len(reps) - 1)]
        for a in m.block(m.tag(m.u32(rep, 4))[2], 0x48, 0x60):
            arm_rotations[m.sid(m.u32(a, 0))] = norm(m.f32s(a + 0x18, 4))
            arms_default[m.sid(m.u32(a, 0))] = m.f32s(a + 0xc, 3)
    for name, t in m.find('weap'):
        fps = m.block(t[2], 0x2a8, 0x10)
        if len(fps) <= char:
            continue
        md, jd = m.u32(fps[char], 4), m.u32(fps[char], 0xc)
        if not m.tag(md) or not m.tag(jd):
            continue
        key = (m.name(md), m.name(jd))
        if key in seen:
            continue
        seen.add(key)
        ma, ja = m.tag(md)[2], m.tag(jd)[2]
        mnodes = []
        for a in m.block(ma, 0x48, 0x60):
            mnodes.append((m.sid(m.u32(a, 0)), m.i16(a + 4), m.f32s(a + 0xc, 3), norm(m.f32s(a + 0x18, 4))))
        gnodes = []
        for a in m.block(ja, 0xc, 0x20):
            gnodes.append((m.sid(m.u32(a, 0)), m.i16(a + 8)))
        gidx = {n[0]: i for i, n in enumerate(gnodes)}
        root = mnodes[0][0]
        gi = gidx.get(root)
        parent = gnodes[gnodes[gi][1]][0] if gi is not None and gnodes[gi][1] >= 0 else None
        f0 = frame0(m, ja, anim_name)
        line = '%-62s %-4s root %-10s parent %-8s' % (name.split('\\')[-1] + ' [' + key[0].split('\\')[-1] + ']', mp[:4], root, parent)
        if f0 is None:
            print(line, 'no', anim_name)
            continue
        rots, trs = f0

        def local(i):
            n = gnodes[i][0]
            # default from the arms or weapon model when the animation lacks the channel
            q = rots.get(i)
            tr = trs.get(i)
            return q, tr
        # gun local in its parent (r_hand) frame
        qg, tg = local(gi)
        if qg is None:
            qg = [n for n in mnodes if n[0] == root][0][3]
        if tg is None:
            tg = [n for n in mnodes if n[0] == root][0][2]
        # palm: mean of the parent hand's *_low children translations (animation, else 0)
        side = parent[:2] if parent else 'r_'
        lows = [i for i, n in enumerate(gnodes) if n[0].startswith(side) and n[0].endswith('_low') and gnodes[n[1]][0] == parent]
        pts = [trs.get(i) or arms_default.get(gnodes[i][0]) for i in lows]
        pts = [p for p in pts if p]
        palm = tuple(sum(p[k] for p in pts) / len(pts) for k in range(3)) if pts else None
        palm_g = qrot(qinv(qg), sub(palm, tg)) if palm else None
        hand_g = qrot(qinv(qg), sub((0, 0, 0), tg))
        # Compose the left finger roots through the idle graph into gun space.
        defaults = {n: (q, p) for n, _, p, q in mnodes}

        def global_pose(i):
            name, parent_index = gnodes[i]
            q, p = defaults.get(name, (arm_rotations.get(name, (0, 0, 0, 1)),
                                       arms_default.get(name, (0, 0, 0))))
            q, p = rots.get(i, q), trs.get(i, p)
            if parent_index < 0:
                return q, p
            parent_q, parent_p = global_pose(parent_index)
            return qmul(parent_q, q), add(parent_p, qrot(parent_q, p))

        gun_q, gun_p = global_pose(gi)
        fingers = [global_pose(i)[1] for i, (n, _) in enumerate(gnodes)
                   if n.startswith('l_') and n.endswith('_low')]
        left_palm = None
        if fingers:
            centre = tuple(sum(p[k] for p in fingers) / len(fingers) for k in range(3))
            left_palm = qrot(qinv(gun_q), sub(centre, gun_p))
        # muzzle marker in node-0 frame (model default pose)
        mk = None
        for g in m.block(ma, 0x58, 0xc):
            gname = m.sid(m.u32(g, 0))
            if gname not in ('primary_trigger', 'barrel'):
                continue
            for k in m.block(g, 4, 0x24):
                node = m.v(k + 2, 1)[0]
                kt, kq = m.f32s(k + 4, 3), norm(m.f32s(k + 0x10, 4))
                i = node
                while i > 0:
                    nn = mnodes[i]
                    kt = add(qrot(nn[3], kt), nn[2]); kq = qmul(nn[3], kq); i = nn[1]
                fwd = qrot(kq, (1, 0, 0))
                ang = math.degrees(math.acos(max(-1, min(1, fwd[0]))))
                dirp = math.degrees(math.atan2(math.hypot(kt[1], kt[2]), kt[0]))
                mk = (gname, kt, fwd, ang, dirp)
                break
            if mk:
                break
        print(line, 'hand-origin %s palm %s' % (fmt(hand_g), fmt(palm_g) if palm_g else '-'),
              'left palm %s' % (fmt(left_palm) if left_palm else '-'),
              'muzzle %s %s fwd %s off+x %.1fdeg (pos %.1fdeg)' % (mk[0], fmt(mk[1]), fmt(mk[2]), mk[3], mk[4]) if mk else 'no muzzle marker')
