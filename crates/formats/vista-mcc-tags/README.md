# vista-mcc-tags

Halo 2 Vista and MCC tag layouts, written as an edit table over this repository's Xbox layouts (`tags::schema`). `schema(kind)` gives a Vista/MCC schema for reading Vista/MCC tags; `convert_element` and `revert_element` move one element's bytes between the Xbox and Vista/MCC layouts.

## Where it sits

`formats` domain. Depends on `tags` (the Xbox layouts and the schema types), `map` (`FourCC`) and `vista-mcc-map` (`VistaMccKind`). `src/edits.txt` is the table, `src/lib.rs` its parser and the functions that apply it.

## Tests

`cargo xtask test -p vista-mcc-tags`, on invented layouts and over the checked-in table.

## Docs

- [formats/tags/vista-mcc-layouts.md](../../../docs/formats/tags/vista-mcc-layouts.md)
- [formats/tags/tag-schema.md](../../../docs/formats/tags/tag-schema.md)
