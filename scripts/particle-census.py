#!/usr/bin/env python3
"""How many particle systems each static particle-walk refusal blocks, over
every disc map's prt3 tags (docs/rewrites/native-render/objects/native-particles.md,
"Walking a system's particles").

    python3 scripts/particle-census.py [--repo DIR] [-v]

Reads the tag repository `h2 tags extract` writes (default
<data>/tags, docs/formats/tags/tag-repo.md): each map's manifest names its
prt3 tags and their content; each tag file is decoded here. Reasons are
checked in the walk's order: the mirror's `orientation_<class>`, then the
host's `template_<name>`, then the definition's inputs the GPU lacks
(`lacks_<inputs>`, an upper bound: a property whose function does not
depend on the input is not refused). The classes and templates drawn are
`particle_mirror::check` and `native_particle_systems::TEMPLATES`; keep
them in step. Counts are (map, prt3) pairs, distinct paths and maps.
"""
import argparse
import collections
import glob
import os
import struct

DRAWN_CLASSES = {0, 1, 2}
DRAWN_TEMPLATES = {
    'particle_alpha_blend', 'particle_additive', 'particle_alpha_multiply_add',
    'particle_alpha_test_no_lighting_fixed_for_glass', 'particle_additive_tint',
}
# particle_definition::INPUT_LANES.
LANES = {0, 1, 2, 3, 11, 14, 15}


class Tag:
    """An H2TG file: its refs and the data, a block's address word the
    child's offset in the data."""

    def __init__(self, path):
        b = open(path, 'rb').read()
        if b[:4] != b'H2TG':
            raise ValueError(f'{path}: not a tag file')
        at = 16  # magic, version, kind, group, flags

        def u32():
            nonlocal at
            at += 4
            return struct.unpack_from('<I', b, at - 4)[0]
        strings = []
        for _ in range(u32()):
            n = struct.unpack_from('<H', b, at)[0]
            strings.append(b[at + 2:at + 2 + n].decode())
            at += 2 + n
        self.refs = []
        for _ in range(u32()):
            u32()
            self.refs.append(strings[u32()])
        n = u32()  # raws
        at += 44 * n
        n = u32()  # losses
        at += 4 * n
        n = u32()  # nodes: node 0 is the root
        self.root = struct.unpack_from('<I', b, at)[0] if n else 0
        at += 24 * n
        n = u32()  # fixups
        at += 12 * n
        n = u32()
        self.data = b[at:at + n]

    def ref(self, off):
        i = struct.unpack_from('<I', self.data, off + 4)[0]
        return self.refs[i] if i < len(self.refs) else None


def reasons(t):
    r = t.root
    cls = struct.unpack_from('<H', t.data, r + 4)[0]
    template = t.ref(r + 0xc)
    name = template.split('\\')[-1].lower() if template else 'unnamed'
    out = []
    if cls not in DRAWN_CLASSES:
        out.append(f'orientation_{cls}')
    if name not in DRAWN_TEMPLATES:
        out.append(f'template_{name}')
    lacked = set()
    for off in (0x1c, 0x2c, 0x3c, 0x4c, 0x5c):
        i, rg, mod, mi = struct.unpack_from('<hhhh', t.data, r + off)
        for v in (i, rg) + ((mi,) if mod in (1, 2) else ()):
            if v not in LANES:
                lacked.add(v)
    if lacked:
        out.append('lacks_' + '_'.join(str(x) for x in sorted(lacked)))
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--repo', default=os.path.expanduser('~/Library/Application Support/h2recomp/data/tags'))
    ap.add_argument('-v', action='store_true', help='each prt3 path and its reasons')
    a = ap.parse_args()
    cache, paths = {}, {}
    first, maps = collections.Counter(), collections.defaultdict(set)
    pairs = 0
    for manifest in sorted(glob.glob(os.path.join(a.repo, 'maps', '*.txt'))):
        mname = os.path.basename(manifest)[:-4]
        for line in open(manifest):
            f = line.rstrip('\n').split('\t')
            if len(f) < 4 or f[:2] != ['tag', 'prt3']:
                continue
            path = f[2].replace('\\\\', '\\')
            if (path, f[3]) not in cache:
                base = os.path.join(a.repo, 'tags', path.replace('\\', '/')) + '.prt3'
                variant = f'{base}~{f[3]}'
                cache[path, f[3]] = reasons(Tag(variant if os.path.exists(variant) else base))
            out = cache[path, f[3]]
            paths[path] = out
            pairs += 1
            k = out[0] if out else 'drawn'
            first[k] += 1
            maps[k].add(mname)
    by_path = collections.Counter((o[0] if o else 'drawn') for o in paths.values())
    print(f'{pairs} (map, prt3) pairs, {len(paths)} distinct paths')
    print(f'{"first reason":48s} {"pairs":>6s} {"paths":>6s} {"maps":>5s}')
    for k, n in first.most_common():
        print(f'{k:48s} {n:6d} {by_path[k]:6d} {len(maps[k]):5d}')
    if a.v:
        for p, o in sorted(paths.items()):
            print(p, ' '.join(o) or 'drawn')


if __name__ == '__main__':
    main()
