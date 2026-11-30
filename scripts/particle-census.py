#!/usr/bin/env python3
"""How many particle systems each static particle-walk refusal blocks, over
every disc map's prt3 tags (docs/rewrites/native-render/objects/native-particles.md,
"Walking a system's particles").

    python3 scripts/particle-census.py [--repo DIR] [-v]

Reads the tag repository `h2 tags extract` writes (default
<data>/tags, docs/formats/tags/tag-repo.md): each map's manifest names its
prt3 tags and their content; each tag file is decoded here. Reasons are
checked in the walk's order: the mirror's `orientation_<class>`, then the
host's `template_<name>`, then `particle_definition::definition`'s first
refusal as the baker reaches it (frame, rotation, alpha, size, colour;
in each the modifier, the argument, the range), by its name, with
`lacks_<input>` for `input_the_gpu_lacks_<input>`. Taken as on the sprite
path: the frame property is read unless the definition's fixed window
flag is set. The classes, templates and lanes are `particle_mirror::check`,
`native_particle_systems::TEMPLATES` and `particle_definition`'s
`INPUT_LANES` and `particle_system::HELD_INPUTS`; keep them in step.
Counts are (map, prt3) pairs, distinct paths and maps. A drawn pair whose
held input a baked curve covers only over 0..1 is drawn on a frame its
value is in 0..1 (`held_beyond_the_curve` otherwise); those are counted
under the table.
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
    'particle_alpha_test_no_lighting', 'particle_alpha_blend_tint',
}
# particle_definition::INPUT_LANES.
LANES = {0, 1, 2, 3, 11, 14, 15}
# particle_system::HELD_INPUTS, HELD lanes; of them those not in 0..1 by
# construction (particle_definition::HELD_IN_UNIT is 12 and 13).
HELD = {4, 5, 6, 7, 8, 9, 10, 12, 13}
HELD_LANES = 4
HELD_IN_UNIT = {12, 13}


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


# tags::effects::function::FunctionType bytes.
IDENTITY, CONSTANT, TRANSITION = 0, 1, 2
NOT_EVALUATED = {6, 8}  # multi linear key, multi spline; past 10 too
FIXED_WINDOW = 0x10000
CALLBACK_INPUTS = 0xf80f


def function(t, at):
    """A property's function blob: (kind, flags), None with no data."""
    n, addr = struct.unpack_from('<II', t.data, at + 8)
    if n < 4:
        return None
    return t.data[addr], t.data[addr + 1]


def baked(t, r):
    """particle_definition::definition's refusal, by its name, or None, and
    whether a held lane is bounded (`Held::bounded`)."""
    flags, mask = struct.unpack_from('<I', t.data, r)[0], struct.unpack_from('<I', t.data, r + 0x98)[0] & CALLBACK_INPUTS
    held, bounded = [], [False]

    def lane(i, argument=False, holds=True):
        if i in HELD:
            if i not in held:
                if len(held) == HELD_LANES:
                    return 'held_lanes'
                held.append(i)
            if argument and not holds and i not in HELD_IN_UNIT:
                bounded[0] = True
            return None
        if i not in LANES:
            return f'lacks_{i}'
        if not mask & (1 << i):
            return 'input_outside_the_mask'
        if i == 1 and argument and not holds:
            return 'age_beyond_the_curve'
        return None

    order = [(0x5c, 'frame')] if flags & FIXED_WINDOW == 0 else []
    order += [(0x4c, 'rotation'), (0x2c, 'alpha'), (0x3c, 'size'), (0x1c, 'colour')]
    for off, slot in order:
        at = r + off
        i, rg, mod, mi = struct.unpack_from('<hhhh', t.data, at)
        f = function(t, at)
        if f is None:
            return 'no_function', False
        kind, fflags = f
        ranged = fflags & 1
        if slot == 'colour':
            stops = fflags >> 4
            if (kind == CONSTANT and (not ranged or stops <= 1)) or stops == 1 or stops >= 5:
                continue
        if mi >= 0 and mod in (1, 2):
            x = lane(mi)
            if x:
                return x, False
        if kind not in (CONSTANT, 6, 8) and kind <= 10:
            x = lane(i, True, kind in (IDENTITY, TRANSITION))
            if x:
                return x, False
        if ranged and kind not in NOT_EVALUATED and kind <= 10:
            x = lane(rg)
            if x:
                return x, False
    return None, bounded[0]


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
    b, bounded = baked(t, r)
    if b:
        out.append(b)
    return out, bounded


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--repo', default=os.path.expanduser('~/Library/Application Support/h2recomp/data/tags'))
    ap.add_argument('-v', action='store_true', help='each prt3 path and its reasons')
    a = ap.parse_args()
    cache, paths = {}, {}
    first, maps = collections.Counter(), collections.defaultdict(set)
    pairs = 0
    checked, checked_paths = [0], set()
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
            out, bounded = cache[path, f[3]]
            if bounded and not out:
                checked[0] += 1
                checked_paths.add(path)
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
    print(f'drawn with a held input checked against 0..1 each frame: {checked[0]} pairs, {len(checked_paths)} paths')
    if a.v:
        for p, o in sorted(paths.items()):
            print(p, ' '.join(o) or 'drawn')


if __name__ == '__main__':
    main()
