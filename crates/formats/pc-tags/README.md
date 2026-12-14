# pc-tags

Halo 2 PC tag layouts, Vista and MCC, written as an edit table over this repository's Xbox layouts (`tags::schema`). `schema(kind)` gives a PC schema for reading PC tags; `convert_element` and `revert_element` move one element's bytes between the Xbox and PC layouts.

## Where it sits

`formats` domain. Depends on `tags` (the Xbox layouts and the schema types), `map` (`FourCC`) and `map-pc` (`PcKind`). `src/edits.txt` is the table, `src/lib.rs` its parser and the functions that apply it.

## Tests

`cargo xtask test -p pc-tags`, on invented layouts and over the checked-in table.

## Docs

- [formats/tags/pc-layouts.md](../../../docs/formats/tags/pc-layouts.md)
- [formats/tags/tag-schema.md](../../../docs/formats/tags/tag-schema.md)
