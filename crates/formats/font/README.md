# font

The packed bitmap fonts of Halo 2 (Xbox): a parser, a glyph decoder, an
encoder and a CPU text rasteriser. The layout was read from the retail
binary and checked against every font file on the disc.

## Where it sits

Domain `formats`; no workspace dependencies. `boot` and `game` use it to
draw host text, `hud-edit` and `h1-objects` to read and write fonts, and
`cli` to inspect them.

## Layout

- `src/lib.rs`: the file layout, parser and glyph decoder.
- `src/raster.rs`: `render`, `RenderOptions`, `Bitmap`.
- `src/encode.rs`: font writer.
- `src/edit.rs`: the kerning table, a unit's metrics and the italic
  shear (Studio's Font editor, docs/apps/studio/fonts.md).
- `src/patch.rs`, `src/mod_marks.rs`: patching a font file and the marks
  that identify one of ours.
- `src/gear.rs`, `src/icons/`: the button and gear icon glyphs.
- `src/medals/`: the superbounce medal glyphs; `art.rs` is the pictures,
  written by `cargo xtask gen medals superbounce`.

## Tests

`cargo nextest run -p font`. The tests that read real fonts are `#[ignore]`d
and need `H2_DISC` set to your own disc image
(`cargo test -p font -- --ignored`).

## Docs

- [docs/formats/font/fonts.md](../../../docs/formats/font/fonts.md): format and evidence.
- [docs/platform/input/button-icons.md](../../../docs/platform/input/button-icons.md)
