# The build's low-detail region

Status: Built.
Code: `crates/formats/tag-repo-build/src/build.rs` (`Ctx::place_low_detail`), `crates/formats/tags/src/repo/store.rs` (`TagRepo::low_detail_of`), `crates/platform/assets/src/far.rs` (one made of a picture), `crates/tools/workspace/src/far_copies.rs` (a package's). Tests: `crates/formats/tag-repo-build/src/low_detail_tests.rs`, `assets::encode`, `hot_tags::raw`.
Switch: none.

A retail bitmap image holds, at `+0x60` and `+0x64`, the offset and size
of a small picture in the low-detail region of the map it was extracted
from (header `+0x158`, `+0x15c`). Each map has its own region and its own
copies of these bitmaps, so one map's region does not serve another's
copies. A build from loose tags lays its own region: every picture comes
from the region of the map its copy came from, and a picture no region
holds fails the build.

## How it works

```text
copy of bitmap K ──TagSource::low_detail_region(K)──► region R of the map that lists K at that copy
R = BuildOptions::low_detail (the base) ─► offset kept
other R ─► picture cut out of R, laid after the base at 0x80, once per content, offset rewritten
no R, a base ─► offset kept; the picture must fit the base
no R, no base ─► error "<K>: image <i>'s low-detail picture (...): no region holds it"
picture past R's end ─► error naming K
```

`to_tag_set` starts the region from `BuildOptions::low_detail` (the
base) and places each `bitm` as it resolves its root block. Pictures from
other regions go after the base, each at a multiple of `0x80` (every
retail picture's offset is one), and equal pictures are placed once. The
region is the set's `low_detail` raw, written to the header by the
builder. `BuildReport::low_detail_moved` counts the pictures laid and
their bytes.

A retail map rebuilt with its own region (`build::from_repo`,
`level_sandbox::build_file` for a Halo 2 level) has every copy's region
equal to the base, so its offsets and region stay byte for byte. A Halo 1
level ([asset-store.md](../../games/h1/asset-store.md), "Build on load")
has no base: its region is only the pictures its Halo 2 bitmaps need.

The adds onto a retail file (`add_closure`, `onto_retail_adding`) keep
that file's pinned region and leave pictures as the source has them.
An `add_closure` onto a set with a region of its own (`TagSet::low_detail`)
lays another map's pictures after it, as a fresh build does: a starter's
`import` gives the set a copy of its map's region first
(`cli`'s `starter_serve::import::add`), so a donor's bitmaps stop naming
bytes of the wrong region.

A package that changes a picture lays its new copy itself
(`crates/tools/workspace/src/far_copies.rs`). A `bitmap` item over one of
the map's images makes it from the new picture: the first of its smaller
copies no larger than the old one, the hand-painted one where there is one,
in the format the image is kept in. A `colours` item recolours the old one.
Both go after the region's others, since two images may name one copy. A
picture whose sides are not powers of two is stored in rows, which the
game's copy cannot be, so it has none.

Studio's paint keeps the region as it is laid (`assets::far`):

| | The small copy |
|---|---|
| The level is saved | Made again where the old one is, in its room: a smaller size when it would not fit. At the image's own size and format it keeps the format it had |
| The game runs beside Studio | Made again when a stroke ends, and written in the game's memory and its file view (`edit.batch`, owner `far`) |
| Two pictures have one copy (`tags::low_detail_places`) | A save leaves it to the other, and the painted one has none: it is drawn once its first size is read. Live paint leaves it |
| A volume | Stays, unless its size or format changes: then it has none |

The game reads the region whole when a map starts (`0x12c640`), to an
address at `0x4e646c`. The first draw of an image from far away puts a
texture header over the image's `+0x5c` to `+0x70`, whose second word is the
copy's address and which has no length (`0x12c820`).

## Interfaces

| Source | Region it reports for a copy |
|---|---|
| `TagRepo::for_map(m)` | `m`'s, for every bitmap `m`'s manifest lists |
| `TagRepo` (otherwise), `level_store::View` | `TagRepo::low_detail_of(key, variant)`: the first map in extraction order whose manifest lists the key at that copy (a variant, or the main file) and has a region |
| `MapSource` | the map's own |
| `SandboxSource`, `Edited`, `Layered`, `Only`, `StageSource`, `level_sandbox`'s `Dyn` | the source below's, for the tags they pass through |
| any other (the trait's default) | none: the picture must lie in the base |

The index behind `low_detail_of` reads every manifest once, on the first
bitmap a repository not opened for a map serves; regions are read once
each, by hash.

## Not verified

- Two maps that hold the same bitmap bytes hold the same picture at its
  offset. A main file names the first such map's region. Verify: for each
  key whose main file several maps list, compare the pictures each map's
  region holds at the copy's offsets.
- The engine reads a low-detail picture only through these fields, so
  the picture's place in the region does not matter beyond them. Verify:
  a built Halo 1 level's bitmaps decode (`tags::DecodedTag`) and draw.
