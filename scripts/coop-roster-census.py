#!/usr/bin/env python3
"""Census the player representations of every campaign map on the disc.

Opens the Halo 2 ISO's XDVDFS volume, reads each campaign map's tag
index, finds the game globals (matg) tag and walks its player
representation block, and prints, per map, each representation element's
first-person hands and body and unit tagrefs, and the biped tags the map
carries.

Layouts as the repo's own readers parse them: the XDVDFS volume
descriptor and directory tree from crates/formats/xiso/src/lib.rs, the
map header, index and metadata address space from
crates/formats/map/src/reader.rs, and the representation block constants
from crates/games/h1-convert/src/globals.rs (PLAYER_REPRESENTATION 0x138,
PLAYER_REPRESENTATION_SIZE 0xbc, REPRESENTATION_UNIT 0xb0). The count is
four on every disc map (the ignored h1-convert test
`every_disc_map_names_its_player_bipeds_there`); this script prints what
each element is, which that test only asserts.

    scripts/coop-roster-census.py [disc/halo2.iso] [--bipds]

Reads the disc only; writes nothing.
"""

import struct
import sys

SECTOR = 2048
REPRESENTATION = 0x138
REPRESENTATION_SIZE = 0xBC


class Xdvdfs:
    """The disc's XDVDFS volume, walked as crates/formats/xiso does."""

    def __init__(self, path):
        self.f = open(path, "rb")
        part = 0
        while True:
            self.f.seek(part + 32 * SECTOR)
            desc = self.f.read(28)
            if desc[:20] == b"MICROSOFT*XBOX*MEDIA":
                break
            part += SECTOR
            if part > 1 << 22:
                raise SystemExit("no XDVDFS volume in " + path)
        self.part = part
        self.root_sector, self.root_size = struct.unpack("<II", desc[20:28])

    def entries(self, sector, size, prefix, out):
        if size == 0:
            return
        self.f.seek(self.part + sector * SECTOR)
        table = self.f.read(size)
        stack = [(0, False)]
        while stack:
            node, expanded = stack.pop()
            at = node * 4
            if at + 14 > len(table):
                raise SystemExit("corrupt directory")
            left, right = struct.unpack("<HH", table[at : at + 4])
            if left == 0xFFFF:
                continue  # sector padding
            if not expanded:
                if right:
                    stack.append((right, False))
                stack.append((node, True))
                if left:
                    stack.append((left, False))
                continue
            start, length = struct.unpack("<II", table[at + 4 : at + 12])
            attr, name_len = table[at + 12], table[at + 13]
            if name_len == 0:
                continue
            name = table[at + 14 : at + 14 + name_len].decode("ascii", "replace")
            path = prefix + "/" + name
            out.append((path, start, length, bool(attr & 0x10)))
            if attr & 0x10:
                self.entries(start, length, path, out)

    def files(self):
        out = []
        self.entries(self.root_sector, self.root_size, "", out)
        return out

    def read(self, start, length):
        self.f.seek(self.part + start * SECTOR)
        return self.f.read(length)


class MapImage:
    """One retail .map image, indexed as crates/formats/map's reader does."""

    def __init__(self, path, data):
        self.path = path
        self.b = data
        if self.b[:4] != b"daeh":
            raise SystemExit("not a map: " + path)
        index = self.w(0x10)
        ih = data[index : index + 32]
        if ih[28:32] != b"sgat":
            raise SystemExit("no tag index in " + path)
        groups_at, group_count, entries_at = (
            self.w32(ih, 0),
            self.w32(ih, 4),
            self.w32(ih, 8),
        )
        slots = self.w32(ih, 24)
        anchor = entries_at if entries_at and entries_at < groups_at else groups_at
        # The tables' addresses are in the index's address space, where the
        # header starts at anchor - 32: file offset = index + addr - anchor
        # + 32. Retail maps anchor on the groups, so both follow the
        # 32-byte header.
        group_off = index + groups_at - anchor + 32
        tag_off = index + entries_at - anchor + 32
        self.groups = set()
        for g in range(group_count):
            four = data[group_off + g * 12 : group_off + g * 12 + 4]
            self.groups.add(four)
        self.slots = []
        for s in range(slots):
            e = tag_off + s * 16
            group, tid, addr, size = struct.unpack("<IIII", data[e : e + 16])
            if group == 0xFFFFFFFF or tid == 0xFFFFFFFF or addr in (0, 0xFFFFFFFF):
                self.slots.append(None)
                continue
            self.slots.append((group, tid, addr, size))
        # The metadata space: the first tag's address anchors it at the
        # file offset just past the index region.
        first = next(a for s in self.slots if s for a in [s[2]])
        self.meta_off = index + self.w(0x14)
        self.meta_base = first
        count, offs, data_at, size = (
            self.w(0x2C0),
            self.w(0x2CC),
            self.w(0x2C4),
            self.w(0x2C8),
        )
        self.names = []
        for i in range(count):
            o = struct.unpack("<I", data[offs + 4 * i : offs + 4 * i + 4])[0]
            end = data.index(b"\0", data_at + o)
            self.names.append(
                data[data_at + o : end].decode("ascii", "replace")
            )

    def w(self, at):
        return struct.unpack("<I", self.b[at : at + 4])[0]

    def w32(self, buf, at):
        return struct.unpack("<I", buf[at : at + 4])[0]

    def file_off(self, addr):
        return addr - self.meta_base + self.meta_off

    def name_of(self, tid):
        for s in self.slots:
            if s and s[1] == tid:
                return self.names[self.slots.index(s)]
        return None

    def bipds(self):
        # The group fourcc reads big-endian out of the little-endian word.
        bipd = int.from_bytes(b"bipd", "big")
        out = []
        for i, s in enumerate(self.slots):
            if s and s[0] == bipd:
                out.append(self.names[i])
        return sorted(out)

    def roster_datums(self):
        """The hero and armour bipeds the co-op roster uses, with their
        datums (the runtime table keys by the level's own hero datum)."""
        want = {
            "objects\\characters\\masterchief\\masterchief": "chief",
            "objects\\characters\\dervish\\dervish": "dervish",
            "objects\\characters\\elite\\elite": "elite",
            "objects\\characters\\elite\\elite_ranger\\elite_ranger": "ranger",
            "objects\\characters\\heretic\\heretic": "heretic",
        }
        bipd = int.from_bytes(b"bipd", "big")
        out = {}
        for s in self.slots:
            if not s or s[0] != bipd:
                continue
            name = self.names[self.slots.index(s)]
            if name in want:
                out[want[name]] = s[1]
        return out
        # The group fourcc reads big-endian out of the little-endian word.
        bipd = int.from_bytes(b"bipd", "big")
        out = []
        for i, s in enumerate(self.slots):
            if s and s[0] == bipd:
                out.append(self.names[i])
        return sorted(out)

    def representations(self):
        # The index header names the globals tag (ih +16).
        index = self.w(0x10)
        gid = self.w32(self.b[index : index + 32], 16)
        addr = next((s[2] for s in self.slots if s and s[1] == gid), None)
        if addr is None:
            raise SystemExit("no globals tag in " + self.path)
        g = self.file_off(addr)
        count, block_addr = self.w(g + REPRESENTATION), self.w(g + REPRESENTATION + 4)
        first = self.file_off(block_addr)
        out = []
        for e in range(count):
            el = first + e * REPRESENTATION_SIZE

            def tagref(field):
                group, datum = struct.unpack("<II", self.b[el + field : el + field + 8])
                if datum in (0, 0xFFFFFFFF) or group in (0, 0xFFFFFFFF):
                    return None
                return (datum, self.name_of(datum))

            out.append((tagref(0x0), tagref(0x8), tagref(0xB0)))
        return out


def campaign(path):
    name = path.rsplit("/", 1)[-1]
    return name.endswith(".map") and name[0].isdigit() and not name.startswith("2")


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    with_bipds = "--bipds" in sys.argv
    disc = args[0] if args else "disc/halo2.iso"
    iso = Xdvdfs(disc)
    maps = []
    for path, start, length, is_dir in iso.files():
        if not campaign(path):
            continue
        name = path.rsplit("/", 1)[-1][:-4]
        maps.append((name, MapImage(name, iso.read(start, length))))
    for name, m in sorted(maps):
        print(f"== {name}")
        for i, (hands, body, unit) in enumerate(m.representations()):
            print(f"  [{i}] unit={unit} hands={hands} body={body}")
        # The roster's bipeds with their datums, as the runtime table
        # wants them (the loaded game's tag index carries no names).
        for path, datum in sorted(m.roster_datums().items()):
            print(f"  roster {path} {datum:#010x}")
        if with_bipds:
            for b in m.bipds():
                print(f"  bipd {b}")


if __name__ == "__main__":
    main()
