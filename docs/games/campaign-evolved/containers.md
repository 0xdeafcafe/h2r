# Halo: Campaign Evolved containers

Status: Reference. The reader is built ([`campaign-evolved-map`](../../../crates/games/campaign-evolved-map/));
partial canonical tag conversion is described in [import.md](import.md).
Code: [`crates/games/campaign-evolved-map/`](../../../crates/games/campaign-evolved-map/).
Switch: none. CLI: `h2 campaign-evolved list|extract|dump|dependencies` ([`campaign_evolved_cmd.rs`](../../../crates/apps/cli/src/campaign_evolved_cmd.rs)).

Halo: Campaign Evolved is a fan remake of Halo 1's campaign on Unreal
Engine 5 (project `Meteorite`). Its install is UE5 IoStore ("Zen")
containers, a `.utoc` table of contents beside a `.ucas` chunk store,
plus legacy `.pak` files. The game embeds a Halo-style tag system of its
own (the community's `camden-smallwood/definitions` repo, tree
`haloce_evolved`, dumps its `HaloSimulation_tag_release.dll` registry),
so a level's exports carry tag-shaped data rather than plain UE assets.

## What the install holds

`h2 campaign-evolved dependencies CONTAINER NAME` follows the cooked
package's explicit imported-package names transitively. The reader visits
each normalized package identity once, tolerates cycles, reports missing
imports and refuses conflicting duplicate copies. Its JSON lists each
package's exports and available bulk sidecars without extracting copies.
This dependency discovery does not claim that a mesh or texture is decoded.

## Source visual data

The Halo tag bulk and the Unreal visual packages are separate inputs.
`campaign-evolved-tags` retains serialized string-ID text for bone and
animation identities. `campaign-evolved-map` reads the cooked visual streams:

| Module | Source data |
|---|---|
| `texture` | Validated Texture2D platform records, original BC mip blocks and virtual texture tile tables |
| `skeletal_mesh` | Vertex/index streams, UV channels, skin weights and section bone maps |
| `static_mesh` | Complete inline native LOD arrays, original indices, material sections and vertex attributes |
| `reference_skeleton` | Named reference bones, hierarchy and float or double transforms |
| `nanite` | Cluster topology, vertex attributes, material slots and checked cross-page vertex references |
| `nanite_resource` | Root/stream page tables, dependencies and full-detail leaf selection |
| `reflection` | Compiled UE property metadata from the installed executable |
| `bindings` | Schema-checked UObject fields, named variants, component paths and material overrides |

Native stream discovery requires a complete, uniquely validated framing;
unsupported or ambiguous records fail. A dependency filename does not select
a cosmetic variant, material slot or bone binding. Material UV conversion
requires explicit source semantics; a virtual texture's UDIM grid alone does
not establish how the material uses its coordinates.

`campaign-evolved-convert::visual` writes source geometry and source bone
maps to canonical model buffers. Unit and handedness conversion are explicit.
Deriving missing tangent frames or reducing skin weights to four influences
requires a declared policy and reports the affected vertices.

`campaign-evolved-convert::animation` writes compatible source node channels
and named action routes; unsupported graph inheritance, transitions and
supplemental streams remain named gaps. The content importer stages these
readers and writers through its shared source cache and central repository
transaction. [import.md](import.md) states its coverage and explicit host
approximations.

All containers live in `Meteorite/Content/Paks/`. The game key is
`campaign-evolved`: `evolved` alone reads as Combat Evolved, and `hce` is
taken by Halo 1 Custom Edition. Most level containers mount at
`../../../Meteorite/Content/`; only the cinematic container `340` mounts at
its own folder.

| Set | Files | Holds |
|---|---|---|
| `global` | `.utoc`/`.ucas`, uncompressed, not indexed | one loader-global chunk |
| `pakchunk0-Windows` | 2.6 GB `.pak`, 40.2 GB `.ucas`, 26 MB `.utoc` | the shared pool: 122,800 chunks |
| `pakchunk<N>-Windows` (N 1..13) | `.pak` 310–370 MB | Wwise `.wem` audio only |
| `pakchunk<level>-Windows` (115, 130, 150, 230, 240, 310, 320, 345, 340, 420, 440, 510, 520, 530) | `.ucas` 263 MB–2.7 GB, `.utoc`, 339-byte `.pak` | one campaign level each; the `.pak`s are empty stubs |

The level chunk numbers are the Halo CE level ids with the letter as a
digit (A=1..E=5): `340` is C40's cinematic (mount
`../../../Meteorite/Content/Levels/Halo1/Solo/C40/Cinematic/`), `115`
is A15's level. The `.utoc` tables are not encrypted and no signature
block is written.

## The `.utoc`

Toc version 8 (`ReplaceIoChunkHashWithIoHash`, UE 5.4-era): a fixed
144-byte header, then tables in order.

```text
0x00  magic "-==--==--==--==-"
0x10  version 8                       0x14  header size 144
0x18  chunk count N                   0x1c  block count B
0x20  block entry size 12             0x24  method name count M
0x28  method name length 32           0x2c  block size 0x10000
0x30  directory index size            0x34  partition count 1
0x38  container id (u64; all ones for the global container)
0x40  encryption key guid (zero)      0x50  flags (bit 0 compressed, bit 3 indexed)
0x51  encryption method               0x54  perfect-hash seed count S
0x58  partition size (all ones)       0x60  chunks without perfect hash
then, in order:
  chunk ids       N x 12   [id u64 LE][index u16][pad u8][type u8]
  offset/length   N x 10   [offset BE5][length BE5]
  perfect-hash seeds S x i32
  blocks          B x 12   [offset LE5][csize LE3][usize LE3][method u8]
  method names    M x 32   zero-padded ASCII
  directory index (indexed containers)
  chunk metas     N x 24   [SHA-1][flags u8][pad 3]
```

Chunk types in this install: 1 export bundle, 2 bulk, 6 container header
(the serialized `nCoI` container header, stored as a chunk), 5 the
global container's loader chunk. The block entry's offset/size fields
are little-endian packed; the chunk offset/length table is big-endian
5-byte fields, the one asymmetry to remember.

**The block domain.** Block *k* holds uncompressed
`[k * 0x10000, k * 0x10000 + usize)`. A chunk's offset names its first
block (`offset / 0x10000`) and its length says how far the blocks run;
the domain is sparse (level containers leave holes). Reading a chunk
([`ucas.rs`](../../../crates/games/campaign-evolved-map/src/ucas.rs)) walks those
blocks, skipping the padding the store leaves between them. Blocks with
method 0 are stored; method 1 is the toc's method name 0, `Oodle`.
`Ucas::len` reports the backing file's byte count; `Ucas::is_empty`
reports whether that count is zero.

`Oodle` blocks are Kraken-family streams that [`lztans`][lztans]
decodes in pure Rust, so no native Oodle library is needed. The seed
table exists for the runtime's perfect hash over package ids and can be
skipped wherever the directory index is present.

[lztans]: https://github.com/patodois/lztans

**The directory index** ([`directory.rs`](../../../crates/games/campaign-evolved-map/src/directory.rs))
is a mount point string, a directory array (name, first child, next
sibling, first file), a file array (name, next file, user data) and a
string table. Entry 0 is the null root; a file's user data is its chunk
index. The reader lists files as `dir/name` under the mount point.

The accounting identity `144 + 12N + 10N + 4S + 12B + 32M + D + 24N =
utoc size` holds on every container of the install and is checked by
the reader.

## The `.pak`

Footer (last 224 bytes, version 11): key guid, encrypted flag, magic
`0x5A6F12E1`, version, index offset/size, index hash, five 32-byte
method names (`Oodle`). The index: mount string, entry count, path-hash
seed, optional path-hash and full-directory tables (flag, offset, size,
hash), the encoded-entries blob, then non-encoded entries. The full
directory index names every entry and points into the blob, where each
entry is bit-packed ([`pak.rs`](../../../crates/games/campaign-evolved-map/src/pak.rs)):
compression in bits 23..29, block count in 6..22, 32-bit-field flags in
29..31, block size shift in 0..6.

The per-level `.pak`s are stubs (mount `/`, no entries): everything a
level holds is in its `.utoc`/`.ucas` pair.

## Reading

```sh
h2 campaign-evolved list '/Meteorite/Content/Paks'                # one line per container
h2 campaign-evolved list '/Meteorite/Content/Paks/pakchunk340-Windows.utoc'
h2 campaign-evolved extract pakchunk340-Windows.utoc 'm08_TB-cin01_intro/LS_m08_TB-cin01_intro-audio.uasset' --out /tmp/a.uasset
```

Studio's Open level picker lists the install too: picking the `Paks`
folder (or `Content`, whose immediate subfolder it is) shows a Campaign
Evolved tab whose source is that folder and whose levels are the level
containers ([`finder`](../../../crates/games/campaign-evolved-map/src/finder.rs),
which claims the `.utoc` files by their magic and tells levels from the
pool, stubs and cinematic by the chunk count and flags in their heads).

Tests build invented containers in memory (stored blocks and hand-built
stored-Kraken streams, so no game data is needed); the tier on the
owner's install is gated by `CAMPAIGN_EVOLVED_PAKS` naming `Content/Paks` and
skips without it. It verifies every chunk of a level container
decompresses to its recorded size (767 chunks in `pakchunk115`).

The format was decoded against the install directly and cross-checked
with umodel's `IOStoreFileSystem.cpp` (gildor2/UEViewer) and CUE4Parse's
`FIoStoreTocResource` (FabianFG/CUE4Parse); the `.pak` index against
trumank/repak.

See the [E10 content evidence note](notes/2026-12-15-e10-content-evidence.md) for a tag-class census, UE level inventory, wrapper references, and baseline test results.
