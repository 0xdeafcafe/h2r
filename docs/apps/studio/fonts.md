# The Font editor

Status: Built. Not yet seen in a running window or on a disc's fonts; the tests use invented fonts.
Code: `crates/apps/studio/src/app/font_edit.rs` (`FontEdit`, `OpenFont`, `EditBox`, `rasterise`), `crates/apps/studio/src/ui/font_edit.rs` (`draw`), `crates/apps/studio/src/api/fonts.rs`, `crates/formats/font/src/edit.rs`. Tests: `crates/apps/studio/src/app/font_edit_tests.rs`, `crates/apps/studio/src/api/fonts/tests.rs`, `crates/formats/font/src/edit.rs` (`tests`).
Switch: none.

Halo 2 (Xbox) fonts are not tags. They are packed files under `maps/fonts`
that the engine loads by `font_table.txt` line ([fonts.md](../../formats/font/fonts.md)).
**Content → Fonts** opens a bench (`font:Fonts`) that lists them, edits one
glyph's pixels and metrics, the kerning table, imports glyphs from a TTF or
OTF, slants a run of glyphs, and saves the edited file. Nothing is written
until Save, and Save never writes over a disc image.

## How it works

```mermaid
flowchart LR
  S[open source] -->|font_origin| O[Origin: disc, folder, file]
  O -->|list, read| F[OpenFont: bytes as edited]
  F --> G[glyph grid, sample]
  B[EditBox + brush] -->|patch::apply| F
  M[metrics, kerning, italic] -->|font::edit| F
  T[TTF/OTF] -->|rasterise| F
  F -->|save| W[file outside Git]
```

| Piece | Where |
|---|---|
| Where fonts come from | `App::font_origin`: a disc image's `/maps/fonts`, a maps folder's `fonts`, a loose map's neighbouring `fonts`. `font.list {disc}` or `{path}` chooses another and pins it |
| The list | `font_edit::list`: every file but `.txt`, with the `font_table.txt` lines (engine font ids) naming each |
| The open font | `OpenFont`: the bytes as read and as edited, 64 undo steps, `rev` bumped per edit |
| Glyph grid | `font_edit::rows`: units whose record is neither record 0 nor U+FFFF's stand-in, and the space; 256 a page, drawn from one sheet picture (`OpenFont::sheet`) |
| Painting | `EditBox::of` lays the glyph in a box the line's height (ascent above the baseline, descent below) and the pen step's width; `bitmap_edit::Stroke` paints it (left paints white, right erases); `EditBox::replacement` trims to the ink, snaps alpha to the eight run levels and keeps the pen step |
| Metrics | `font::edit::set_metrics`: advance, bearing X (`x_offset`), bearing Y (`y_offset`, rows above the baseline), set by dragging the glyph canvas's guide lines |
| Kerning | `font::edit::set_kerning`: the whole table, 96 pairs, units 1 to 255 |
| Sample | `font::render`: the game's layout (offsets, kerning, line height), at 1x or 2x |
| Import | `font_edit::rasterise`: `ab_glyph` outlines at a pixel size, coverage as alpha, the face's baseline on the font's |
| Italic | `font::edit::shear` per glyph, about its baseline |
| Save | `OpenFont::save`: refused over the disc image and inside a Git checkout |

## The bench

```text
 [conduit-13 v]  (undo)(redo)   ascent 12  descent 4  leading 2  ...   [Edited]
 Glyphs  (<)(>) page 1 of 2        U+0041  A
 +--------------------------------+  +-------------------------------------+
 | a grid of glyph cells, 16 wide |  |  the glyph, 10x up                  |
 | (the selected one outlined)    |  |  |  ....##....                      |
 |                                |  |  |  ...#..#...   <- drag the blue    |
 |                                |  |  |  ..######..      baseline         |
 +--------------------------------+  |  :  ..#....#..   <- drag a grey      |
                                     |  origin line   pen line: bearing,    |
                                     |  advance                             |
                                     |  [Brush ####..  3.0 px]  Left paints |
                                     +-------------------------------------+
 Sample  [text .......................]  (1x|2x)   the text as the game lays it out
 > Kerning        ab [### 0 px] (x)   bc [## -1 px] (x)   ...   [Add pair]
 > Import and italic   TTF [path]  [Size ###]  Units [..]  [Slant ##]  [Import] [Slant these units]
 Save  [path .........................]  [Save font]
```

The grid and the glyph stand side by side when the pane is wide enough
(`GRID_W` plus 276 points), one over the other when it is not. The glyph is
the subject: its three metrics are guide lines on its canvas, dragged
there and written as one undo step when the drag ends
(`moved_metrics`).

| Guide | Dragging it | Sets |
|---|---|---|
| baseline (blue, horizontal) | down one pixel | bearing Y, one row more above the baseline |
| origin (grey, vertical, left) | right one pixel | bearing X, one pixel less |
| pen (grey, vertical, right) | right one pixel | advance, one pixel more |

| Value | Control |
|---|---|
| Brush size | one bar, 0.5 to 32 px |
| A kerning pair | a bar, -16 to 16 pixels, and a remove tool; Add pair stays a verb |
| Import size, italic slant | bars, 4 to 64 px and 0 to 1 |
| Undo, Redo, page steps | icon tools |
| Picture paths, sample text | text fields |

Switching fonts with unsaved edits offers **Cancel**, **Discard and open**
or **Save and open** with an output path. The output path clears when a
different font opens. Studio compares the current bytes with the last successful
save, including after undo and redo. The API’s `edited` field compares
the open font with its original source.

## Italic

Halo 1's HUD text draws in Halo 2's `conduit-13`
([hud.md](../../games/h1-runtime/hud.md)), and Halo 1's own HUD numbers are
slanted art. The italic HUD font the owner asked for is that font slanted:
open `conduit-13`, name the range, **Slant these units** (or
`font.import {italic}` without `ttf`). The default slant, 0.2 pixels right
per pixel up, is a guess at the digits' lean, not a measurement. An import
takes the same slant.

## Interfaces

| Method | Params | Answers |
|---|---|---|
| `font.list` | `disc?`, `path?` | origin, fonts with bytes and table lines, the open font |
| `font.read` | `font?`, `disc?`, `path?`, `units?`, `text?`, `out?` | header, kerning, glyph rows (512 listed, `more`), a PNG of `text` or the first unit |
| `font.glyph.set` | `unit`, `pixels?` or `png?`, `advance?`, `x_offset?`, `y_offset?`, `kerning?` | the glyph's row, kerning count, `edited`, `rev` |
| `font.import` | `ttf?`, `size?`, `range?`, `italic?` | units imported, units left out with why |
| `font.save` | `out`, `font?` | path, bytes |

A range is `all`, or items split by commas, each a unit or `first-last`; a
unit is a character, `U+XXXX` or `0xXXXX`. Opening another font over
unsaved edits answers `UNSAVED` unless `discard` is set.

## Rules and limits

| Rule | What happens |
|---|---|
| A unit that shares a record | it gets a record of its own; the others keep theirs |
| Metrics of record 0 (the space, unmapped units) | refused: it has no pixels to copy; paint the glyph first |
| Glyph size | 1 to 128 pixels each way; a slant that passes 128 is refused |
| Alpha | snapped to 0, 3, 4, 7, 8, 11, 12, 15 (`encode::quantize_alpha`) |
| File growth | each edit appends its stream; the replaced one stays, unused |
| Kerning | units 1 to 255, 96 pairs, no repeats |
| Save | not over the disc image, not inside a Git checkout |

## Not verified

- A saved font in a running game: put it in `maps/fonts` of a folder copy
  of the disc. The format checks hold (`Font::validate`), the game load has
  not been run.
- The window has not been drawn by a headless test.
- The italic slant against Halo 1's HUD digits.

## Related

- [fonts.md](../../formats/font/fonts.md): the format and its edits.
- [texture-editor.md](texture-editor.md): the brush.
