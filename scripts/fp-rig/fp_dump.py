"""Dump first-person facts for lane L0: weapons, fp models, fp graphs, arms.

usage: python3 -I fp_dump.py MAP [weapon substring]
"""
import sys, struct, math
sys.path.insert(0, __import__('os').path.dirname(__file__))
from h2map import Map

m = Map(sys.argv[1])
filt = sys.argv[2] if len(sys.argv) > 2 else None


def qmul(a, b):
    ax, ay, az, aw = a; bx, by, bz, bw = b
    return (aw*bx + ax*bw + ay*bz - az*by,
            aw*by - ax*bz + ay*bw + az*bx,
            aw*bz + ax*by - ay*bx + az*bw,
            aw*bw - ax*bx - ay*by - az*bz)


def qrot(q, v):
    x, y, z, w = q
    p = (v[0], v[1], v[2], 0.0)
    qc = (-x, -y, -z, w)
    r = qmul(qmul(q, p), qc)
    return r[:3]


def norm(q):
    n = math.sqrt(sum(c*c for c in q)) or 1
    return tuple(c/n for c in q)


def mode_nodes(addr):
    out = []
    for a in m.block(addr, 0x48, 0x60):
        name = m.sid(m.u32(a, 0))
        parent, child, sib = struct.unpack('<hhh', m.v(a + 4, 6))
        t = m.f32s(a + 0xc, 3)
        q = m.f32s(a + 0x18, 4)
        out.append(dict(name=name, parent=parent, t=t, q=q))
    return out


def mode_markers(addr):
    out = []
    for g in m.block(addr, 0x58, 0xc):
        gname = m.sid(m.u32(g, 0))
        for k in m.block(g, 4, 0x24):
            reg, perm, node = struct.unpack('<bbB', m.v(k, 3))
            t = m.f32s(k + 4, 3)
            q = m.f32s(k + 0x10, 4)
            out.append(dict(name=gname, region=reg, perm=perm, node=node, t=t, q=q))
    return out


def mode_regions(addr):
    out = []
    for r in m.block(addr, 0x1c, 0x10):
        perms = [m.sid(m.u32(p, 0)) for p in m.block(r, 8, 0x10)]
        out.append((m.sid(m.u32(r, 0)), perms))
    return out


def in_root(nodes, idx, t, q, root=0):
    """Express a local (t, q) on node idx in node `root`'s frame by the default pose."""
    while idx != root and idx >= 0:
        n = nodes[idx]
        nq = norm(n['q'])
        t = tuple(a + b for a, b in zip(qrot(nq, t), n['t']))
        q = qmul(nq, q)
        idx = n['parent']
    if idx != root:
        return None, None
    return t, q


def graph_nodes(addr):
    out = []
    for a in m.block(addr, 0xc, 0x20):
        name = m.sid(m.u32(a, 0))
        sib, child, parent, fa = struct.unpack('<hhhH', m.v(a + 4, 8))
        fc = m.u32(a, 0xc)
        out.append(dict(name=name, parent=parent, fa=fa, fc=fc))
    return out


def fmt(v):
    return '[' + ', '.join('%.4f' % x for x in v) + ']'


weaps = m.find('weap')
print('map', sys.argv[1])
for name, t in weaps:
    if filt and filt not in name:
        continue
    a = t[2]
    flags = m.u32(a, 0x12c)
    cls = m.sid(m.u32(a, 0x288))
    wname = m.sid(m.u32(a, 0x28c))
    fps = m.block(a, 0x2a8, 0x10)
    print('\nWEAP %s flags=0x%08x b22=%d b23=%d class=%s name=%s fp=%d' % (
        name, flags, (flags >> 22) & 1, (flags >> 23) & 1, cls, wname, len(fps)))
    for i, e in enumerate(fps):
        md = m.u32(e, 4); jd = m.u32(e, 0xc)
        print('  fp[%d] mode=%s jmad=%s' % (i, m.name(md), m.name(jd)))


def dump_mode(label, datum):
    t = m.tag(datum)
    if not t:
        return
    a = t[2]
    nodes = mode_nodes(a)
    print('  %s mode %s: %d nodes, regions %s' % (label, m.name(datum), len(nodes), mode_regions(a)))
    for i, n in enumerate(nodes):
        print('    node %2d %-22s parent %2d t %s q %s' % (i, n['name'], n['parent'], fmt(n['t']), fmt(n['q'])))
    for k in mode_markers(a):
        rt, rq = in_root(nodes, k['node'], k['t'], k['q'])
        fwd = qrot(norm(rq), (1, 0, 0)) if rq else None
        print('    marker %-22s node %2d(%s) in node0: p %s fwd %s' % (
            k['name'], k['node'], nodes[k['node']]['name'], fmt(rt) if rt else '-', fmt(fwd) if fwd else '-'))


def dump_graph(datum):
    t = m.tag(datum)
    if not t:
        return
    a = t[2]
    g = graph_nodes(a)
    print('  graph %s: %d nodes' % (m.name(datum), len(g)))
    for i, n in enumerate(g):
        print('    gnode %2d %-22s parent %2d fa 0x%04x fc 0x%08x' % (i, n['name'], n['parent'], n['fa'], n['fc']))
    masks = struct.unpack('<16I', m.v(a + 0x5c, 64))
    print('    words +0x5c..+0x9b', ' '.join('%08x' % x for x in masks))
    pairs = [(m.sid(m.u32(p, 0)), m.sid(m.u32(p, 4))) for p in m.block(a, 0x54, 8)]
    print('    +0x54 pairs', pairs)
    anims = m.block(a, 0x2c, 0x6c)
    anames = [m.sid(m.u32(x, 0)) for x in anims]
    for md in m.block(a, 0x34, 0x14):
        for c in m.block(md, 4, 0x14):
            for ty in m.block(c, 4, 0x34):
                acts = []
                for ac in m.block(ty, 4, 8):
                    gi, ai = struct.unpack('<hh', m.v(ac + 4, 4))
                    acts.append('%s->%s' % (m.sid(m.u32(ac, 0)), anames[ai] if gi == -1 and 0 <= ai < len(anames) else '%d:%d' % (gi, ai)))
                ovs = []
                for ac in m.block(ty, 0xc, 8):
                    gi, ai = struct.unpack('<hh', m.v(ac + 4, 4))
                    ovs.append('%s->%s' % (m.sid(m.u32(ac, 0)), anames[ai] if gi == -1 and 0 <= ai < len(anames) else '%d:%d' % (gi, ai)))
                print('    %s:%s:%s actions %s' % (m.sid(m.u32(md, 0)), m.sid(m.u32(c, 0)), m.sid(m.u32(ty, 0)), acts))
                print('      overlays %s' % ovs)
    print('    animations', len(anames))
    for x, n in zip(anims, anames):
        typ, fi, bs, nc = struct.unpack('<BBbB', m.v(x + 0x10, 4))
        fc = m.i16(x + 0x14)
        codec_hint = ''
        print('      %-40s type %d frames %3d nodes %d screen %d' % (n, typ, fc, nc, bs))


if len(sys.argv) > 3:
    what = sys.argv[3]
    if what == 'arms':
        g = m.find('matg')[0][1][2]
        for i, r in enumerate(m.block(g, 0x138, 0xbc)):
            hands = m.u32(r, 4); body = m.u32(r, 0xc); unit = m.u32(r, 0xb4)
            print('rep %d hands %s body %s unit %s' % (i, m.name(hands), m.name(body), m.name(unit)))
            dump_mode('hands', hands)
    else:
        for name, t in weaps:
            if filt not in name:
                continue
            for i, e in enumerate(m.block(t[2], 0x2a8, 0x10)):
                if what == 'model' and i == 0:
                    dump_mode('weapon', m.u32(e, 4))
                if what == 'graph':
                    dump_graph(m.u32(e, 0xc))
            break


def region_nodes(datum):
    from h2map import section_node_maps
    a = m.tag(datum)[2]
    nodes = mode_nodes(a)
    maps = section_node_maps(m, a)
    for r in m.block(a, 0x1c, 0x10):
        for p in m.block(r, 8, 0x10):
            secs = sorted(set(x for x in struct.unpack('<6h', m.v(p + 4, 12)) if x >= 0))
            used = sorted(set(n for s in secs for n in maps[s]))
            print('  region %s perm %s sections %s nodes %s' % (
                m.sid(m.u32(r, 0)), m.sid(m.u32(p, 0)), secs,
                [nodes[n]['name'] if n < len(nodes) else '#%d' % n for n in used]))
            from h2map import section_weights
            ws = section_weights(m, a)
            def sides(wd):
                tot = sum(wd.values()) or 1
                side = {}
                for n, x in wd.items():
                    k = nodes[n]['name'][:2] if n < len(nodes) else '#'
                    side[k] = side.get(k, 0) + x
                return {k: round(v / tot, 4) for k, v in sorted(side.items())}, tot
            for s in secs:
                w, pinfo, vnodes, idx, parts = ws[s]
                sd, tot = sides(w)
                print('    section %d vertex weight by side: %s (vertices %d)' % (s, sd, len(vnodes)))
                for pi, (mat, pw) in enumerate(pinfo):
                    print('      part %d material %d: %s' % (pi, mat, sides(pw)[0]))
                # mixed vertices: weighted to both an l_ and an r_ node
                mixed = sum(1 for vn in vnodes if {nodes[n]['name'][:2] for n, _ in vn} >= {'l_', 'r_'})
                print('      vertices weighted to both sides: %d' % mixed)
                def vside(v):
                    return frozenset(nodes[n]['name'][:2] for n, _ in vnodes[v])
                cross = tris = 0
                for kind, flags, mat, first, count in parts:
                    seq = idx[first:first + count]
                    for j in range(len(seq) - 2):
                        a3 = seq[j:j + 3]
                        if len(set(a3)) < 3:
                            continue
                        tris += 1
                        if len(set(vside(v) for v in a3)) > 1:
                            cross += 1
                print('      strip triangles %d, spanning both sides %d (part kinds %s)' % (
                    tris, cross, [p[0] for p in parts]))


if len(sys.argv) > 3 and sys.argv[3] == 'armregions':
    g = m.find('matg')[0][1][2]
    for i, r in enumerate(m.block(g, 0x138, 0xbc)):
        hands = m.u32(r, 4)
        if m.tag(hands):
            print('rep %d %s' % (i, m.name(hands)))
            region_nodes(hands)
