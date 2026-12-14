# map-pc

Halo 2 for PC cache containers: Halo 2 Vista (cache v8) and Halo 2 in The Master Chief Collection (cache v13). `PcMap` reads either: the header, the tag index, tag names, string ids, tag data by address, the XOR checksum, and MCC's chunk compression (`compress`). It reads no tag layouts.

## Where it sits

`formats` domain. Depends on `map` (the identifier types and its error) and `flate2`. `src/header.rs` holds the two header layouts, `src/reader.rs` the reader, `src/compress.rs` MCC's chunk compression.

## Tests

`cargo xtask test -p map-pc`, on invented maps. `h2 cache info MAP` prints what the reader finds in a real file.

## Docs

- [formats/map/pc-container.md](../../../docs/formats/map/pc-container.md)
- [formats/map/cache-targets.md](../../../docs/formats/map/cache-targets.md)
