# level-palettes

The palettes a level is filled from (Rocks, Trees and plants, Animals, Human and so on), with no UI: everything the disc's maps place, and the loose rocks and plants in the levels' own geometry, each sorted by what it is made of.

## Where it sits

`tools` domain. Depends on `building-kit` for a level's faces (`Structure`) and `structure-pack` for what a material is (`matter`). It reads no file and starts no thread: the caller decodes the maps and hands in an `Evidence` a tag and a `Structure` a level. It builds for wasm32.

## Layout

- `src/evidence.rs`: `Evidence`, what a map says of one tag it can place.
- `src/maker.rs`: `Look`, who made a thing, from the words in a path.
- `src/sort.rs`: `sort`, the palette a tag belongs in and why.
- `src/loose.rs`: `loose`, the rocks and plants that stand loose in a level's own geometry.
- `src/names.rs`: a tag path with the makers' abbreviations written out.
- `src/catalogue.rs`: `Catalogue`, every entry once, merged over the maps.
- `src/browse.rs`: finding an entry: a palette's list narrowed (`Filter`), more like one, and how one is placed (`Route`).
- `src/shelf.rs`: `Shelf`, one person's favourites and what they placed last.
- `src/text.rs`: the catalogue as text, a line an entry.

## Tests

`cargo xtask test -p level-palettes`. All on invented tags and meshes; no disc.

## Docs

- [apps/studio/level-palettes.md](../../../docs/apps/studio/level-palettes.md)
