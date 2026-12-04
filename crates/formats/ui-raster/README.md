# ui-raster

The raster half of the UI preview (docs/extensions/game/ui-screens.md): a
`Canvas` of RGBA pixels with its fills, alpha blending, bitmap images and
text runs, and `backdrop`, the blur the game draws under a dialog.

## Where it sits

Domain `formats`. Depends on `font` (glyph rasteriser), `tags` (`Rect`) and
`png`; none on `game`. The screen logic (what to draw, from which tag) stays in
`crates/extensions/game-core/src/ui_kit/preview.rs`, which calls it. The crate is
built at `opt-level = 2` in the dev profile (root `Cargo.toml`), because the
tests that render every UI screen state spend their time here.

## Use

- `Canvas::new`, `fill`, `outline`, `image`, `blit`, `half`, `label`,
  `write_png`.
- `Canvas::text`, `text_alpha`, `text_boxed` take a `Typeface`, the font
  lookups and measures a text draw needs (`game`'s `Fonts` implements it).
- `backdrop::blur` and `backdrop::blurred` apply the dialog blur.
