"""Minimal reader: Halo 2 Xbox map files straight off the XISO (lane L0 research)."""
import struct, functools

import os
REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
ISO = os.environ.get('H2_ISO', os.path.join(REPO, 'disc', 'halo2.iso'))
XBE = os.environ.get('H2_XBE', os.path.join(REPO, 'disc', 'default.xbe'))
SECTOR = 2048


class Iso:
    def __init__(self, path=ISO):
        self.f = open(path, 'rb')
        for base in (0, 0x18300000, 0xFD90000, 0x2080000):
            self.f.seek(base + 0x10000)
            if self.f.read(20) == b'MICROSOFT*XBOX*MEDIA':
                self.base = base
                break
        else:
            raise SystemExit('no xdvdfs volume')
        self.f.seek(self.base + 0x10000 + 20)
        self.root_sector, self.root_size = struct.unpack('<II', self.f.read(8))

    def read(self, off, n):
        self.f.seek(off)
        return self.f.read(n)

    def _dir(self, sector, size):
        data = self.read(self.base + sector * SECTOR, size)
        out = {}
        stack = [0]
        seen = set()
        while stack:
            o = stack.pop()
            if o in seen or o * 4 + 14 > len(data):
                continue
            seen.add(o)
            p = o * 4
            l, r, s, sz, attr, nl = struct.unpack_from('<HHIIBB', data, p)
            if l == 0xffff and r == 0xffff and s == 0xffffffff:
                continue
            name = data[p + 14:p + 14 + nl].decode('latin1')
            out[name.lower()] = (s, sz, attr)
            if l:
                stack.append(l)
            if r:
                stack.append(r)
        return out

    def find(self, path):
        sector, size = self.root_sector, self.root_size
        parts = [p for p in path.strip('/').split('/')]
        for i, part in enumerate(parts):
            d = self._dir(sector, size)
            s, sz, attr = d[part.lower()]
            if i == len(parts) - 1:
                return self.base + s * SECTOR, sz
            sector, size = s, sz


class Map:
    def __init__(self, name, iso=None):
        iso = iso or Iso()
        self.iso = iso
        self.off, self.size = iso.find('maps/%s.map' % name)
        h = self.r(0, 0x800)
        assert h[:4] == b'daeh'
        I, D = struct.unpack_from('<II', h, 0x10)
        self.I, self.D = I, D
        ih = self.r(I, 0x20)
        G, gc, T, scn, glb, _, slots, _ = struct.unpack('<IIIIIIII', ih)
        ivb = G - 0x20
        pm = ivb - I
        if T < G:
            ivb = T - 0x20
            pm = ivb - I
        et = T - pm
        self.tags = []
        ents = self.r(et, slots * 16)
        for i in range(slots):
            cls, datum, addr, sz = struct.unpack_from('<IIII', ents, i * 16)
            self.tags.append((struct.pack('<I', cls)[::-1].decode('latin1'), datum, addr, sz))
        self.meta_file = I + D
        first = next(t for t in self.tags if t[2])
        self.secmagic = first[2] - self.meta_file
        # names
        cnt, boff, blen, aoff = struct.unpack_from('<IIII', h, 0x2c0)
        arr = self.r(aoff, cnt * 4)
        blob = self.r(boff, blen)
        self.names = []
        for i in range(cnt):
            o = struct.unpack_from('<I', arr, i * 4)[0]
            if o == 0xffffffff:
                self.names.append(None)
            else:
                self.names.append(blob[o:blob.index(b'\0', o)].decode('latin1'))
        scnt, sblen, saoff, sboff = struct.unpack_from('<IIII', h, 0x164)
        self.sid_arr = self.r(saoff, scnt * 4)
        self.sid_blob = self.r(sboff, sblen)
        self.sid_count = scnt

    def r(self, off, n):
        return self.iso.read(self.off + off, n)

    def v(self, addr, n):
        return self.r(addr - self.secmagic, n)

    def sid(self, s):
        i = s & 0xffffff
        if s == 0 or i >= self.sid_count:
            return None if s == 0 else '<sid %x>' % s
        o = struct.unpack_from('<I', self.sid_arr, i * 4)[0]
        return self.sid_blob[o:self.sid_blob.index(b'\0', o)].decode('latin1')

    def tag(self, datum):
        if datum in (0xffffffff, 0):
            return None
        i = datum & 0xffff
        if i >= len(self.tags):
            return None
        return self.tags[i]

    def name(self, datum):
        if datum in (0xffffffff, 0):
            return None
        return self.names[datum & 0xffff]

    def find(self, group, name=None):
        out = []
        for i, t in enumerate(self.tags):
            if t[0] == group and (name is None or self.names[i] == name):
                out.append((self.names[i], t))
        return out

    def u32(self, addr, o):
        return struct.unpack('<I', self.v(addr + o, 4))[0]

    def block(self, addr, o, stride):
        cnt, ptr = struct.unpack('<II', self.v(addr + o, 8))
        return [ptr + i * stride for i in range(cnt)] if cnt and ptr else []

    def f32s(self, addr, n):
        return struct.unpack('<%df' % n, self.v(addr, 4 * n))

    def i16(self, addr):
        return struct.unpack('<h', self.v(addr, 2))[0]


MP = ['ascension', 'beavercreek', 'burial_mounds', 'coagulation', 'colossus', 'cyclotron',
      'foundation', 'headlong', 'lockout', 'midship', 'waterworks', 'zanzibar', 'containment',
      'deltatap', 'dune', 'elongation', 'gemini', 'triplicate', 'turf', 'warlock']
SP = ['00a_introduction', '01a_tutorial', '01b_spacestation', '03a_oldmombasa', '03b_newmombasa',
      '04a_gasgiant', '04b_floodlab', '05a_deltaapproach', '05b_deltatowers', '06a_sentinelwalls',
      '06b_floodzone', '07a_highcharity', '07b_forerunnership', '08a_deltacliffs', '08b_deltacontrol']


_others = {}


def raw(m, ptr, size):
    """Bytes of a raw-resource pointer (selector in the top two bits)."""
    sel = ptr >> 30
    off = ptr & 0x3fffffff
    if sel == 0:
        return m.r(off, size)
    name = {1: 'mainmenu', 2: 'shared', 3: 'single_player_shared'}[sel]
    if name not in _others:
        _others[name] = m.iso.find('maps/%s.map' % name)
    base, _ = _others[name]
    return m.iso.read(base + off, size)


def section_node_maps(m, mode_addr):
    """Per mode section: its node map (u8 node indices), from the raw block's resources."""
    out = []
    for s in m.block(mode_addr, 0x24, 0x5c):
        ptr, size, sss, ras = struct.unpack('<IIII', m.v(s + 0x38, 16))
        nm = []
        if ptr not in (0, 0xffffffff):
            data = raw(m, ptr, size)
            base = 8 + sss
            for r in m.block(s, 0x48, 0x10):
                kind, _, _, fo, es, sz, ro = struct.unpack('<BBHHHII', m.v(r, 16))
                if fo == 0x64:
                    nm = list(data[base + ro: base + ro + sz])
        out.append(nm)
    return out


def section_weights(m, mode_addr):
    """Per mode section: {mode node index: summed skin weight} over its vertices."""
    out = []
    for s in m.block(mode_addr, 0x24, 0x5c):
        ptr, size, sss, ras = struct.unpack('<IIII', m.v(s + 0x38, 16))
        data = raw(m, ptr, size)
        base = 8 + sss
        res = []
        for r in m.block(s, 0x48, 0x10):
            res.append(struct.unpack('<BBHHHII', m.v(r, 16)))
        nm, desc, bufs = [], None, {}
        for kind, _, _, fo, sec, sz, ro in res:
            chunk = data[base + ro: base + ro + sz]
            if kind == 0 and fo == 0x64:
                nm = list(chunk)
            elif kind == 0 and fo == 0x38:
                desc = [chunk[i:i + 0x20] for i in range(0, len(chunk), 0x20)]
            elif kind == 2 and fo == 0x38:
                bufs[sec] = chunk
        parts, idx = [], []
        for kind, _, _, fo, sec, sz, ro in res:
            chunk = data[base + ro: base + ro + sz]
            if kind == 0 and fo == 0:
                parts = [struct.unpack_from('<HHHHH', chunk, o) for o in range(0, len(chunk), 0x48)]
            if kind == 0 and fo == 0x20:
                idx = list(struct.unpack('<%dH' % (len(chunk) // 2), chunk))
        vnodes = []  # per vertex: [(mode node, weight)]
        w = {}
        for i, d in enumerate(desc or []):
            t = d[0]
            b = bufs.get(i)
            if b is None:
                continue
            if t == 0x04:
                for o in range(0, len(b) - 7, 8):
                    n = nm[b[o + 6]]
                    w[n] = w.get(n, 0) + 1.0
                    vnodes.append([(n, 1.0)])
            elif t in (0x06, 0x08, 0x0a):
                stride, k, no = {0x06: (12, 2, 8), 0x08: (12, 3, 6), 0x0a: (16, 4, 8)}[t]
                for o in range(0, len(b) - stride + 1, stride):
                    ns = b[o + no:o + no + k]
                    ws = b[o + no + k:o + no + 2 * k]
                    tot = sum(ws) or 1
                    vn = []
                    for n, x in zip(ns, ws):
                        if x:
                            n = nm[n]
                            w[n] = w.get(n, 0) + x / tot
                            vn.append((n, x / tot))
                    vnodes.append(vn)
        pinfo = []
        for p in parts:
            kind, flags, mat, first, count = p
            verts = set(idx[first:first + count])
            pw = {}
            for v in verts:
                if v < len(vnodes):
                    for n, x in vnodes[v]:
                        pw[n] = pw.get(n, 0) + x
            pinfo.append((mat, pw))
        out.append((w, pinfo, vnodes, idx, parts))
    return out
