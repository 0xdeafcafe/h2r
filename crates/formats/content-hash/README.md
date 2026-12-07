# content-hash

SHA-256 digests as lowercase hex: `Sha256` (a 32-byte value that parses from
either case and serialises as lowercase), `Hasher` (incremental) and
`BadHex`. `parse_hex32` and `write_hex` are the hex helpers the id types in
`content` build on.

## Where it sits

The `formats` domain, a leaf: `serde`, `sha2` and `thiserror` only. `content`,
`tags` and the Live and game crates take digests from here, so a change to
the map package code does not rebuild them.

## Docs

- [Map packages](../../../docs/formats/content/maps.md)
