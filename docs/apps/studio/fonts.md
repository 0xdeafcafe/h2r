# The Font editor

Status: Built. Not yet seen in a running window or on a disc's fonts; the tests use invented fonts.
Code: `crates/apps/studio/src/app/font_edit.rs` (`FontEdit`, `OpenFont`, `EditBox`, `rasterise`, `search_units`, `count_changes`), `crates/apps/studio/src/app/pending_edits.rs` (`Scope::Font`, `PendingEdit::Font`), `crates/apps/studio/src/ui/font_edit.rs` (`draw`), `crates/apps/studio/src/api/fonts.rs`, `crates/formats/font/src/edit.rs`. Tests: `crates/apps/studio/src/app/font_edit_tests.rs`, `crates/apps/studio/src/api/fonts/tests.rs`, `crates/formats/font/src/edit.rs` (`tests`).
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

The bench is a data view on the kit
([design-standards.md](design-standards.md), "Data views"):

```text
 ✎ conduit-13   ● /tmp/out/conduit-13 · This font  3 unsaved  [Save] [Save as…] [Undo] [Redo]
 [font] /Volumes/disc.iso/maps/fonts/conduit-13
 ─────────────────────────────────────────────────────────────────────────────────────
 conduit-13 · font 1, 3 | ▾ Glyphs 224                     ▾ U+0041 'A'
 conduit-18 · font 2    | [⌕ A-Z, U+0041, 0x41 ......]    +-----------------------------+
 fixedsys-9             | (<)(>) page 1 of 2               |  the glyph, as large as fits |
                        | +------------------------------+ |  ....##....  <- blue baseline|
                        | | glyph cells, up to 16 across | |  ...#..#...  <- grey origin, |
                        | | (the selected one outlined)  | |  ..######..     pen lines    |
                        | +------------------------------+ +-----------------------------+
                        |                                  Brush  ━━━━━━━━━━━━━  3.0 px
                        |                                  ▾ Metrics
                        |                                    Advance    px [ 9 ]
                        |                                    Bearing X  px [ 0 ]
                        |                                    Bearing Y  px [ 12 ]
                        |                                    Size       px 8 by 12
                        |                                    Record        41
                        | ▾ Sample  [text ...........]  (1x|2x)   the text as the game lays it out
                        | ▸ Font  ▸ Kerning 12  ▸ Import and italic
                        | ▾ Output  File [path .................]
```

| Part | What it does |
|---|---|
| Header | The open font, the type chip and where it is read from. The write chip names the output file and counts the changes not yet written to it (`OpenFont::changes`, `count_changes`: one a glyph that differs, one for the kerning table, one for the line metrics, against the last save or the source). **Save** writes to the output file (greyed with no output file, saying where to name one: `NO_OUTPUT_HERE`); **Save as…** picks a file in the native dialog, makes it the output file and writes the font there (`App::save_font_draft_as`), and stays on without an output file; **Undo** and **Redo** step the font's 64 steps. While the page is in front, File > Save and Cmd+S run the same Save (`Action::SaveFont`, off for the same reason, `App::font_save_off`), and Cmd+Z and Shift+Cmd+Z the same steps (`EditOwner::Font`): a step the font lacks is off, never taken from an editor behind the page |
| Font list | The origin's fonts with the `font_table.txt` lines (engine font ids) that name each, at the left; a fold above the bench when the pane is narrower than the list plus 420 points. A pick runs `Action::OpenFont`. The open font's row is the same file of the same origin (`is_open_row`): when the open source moves, a font of the same name in the new origin is another font, a line above the list names the open font and its origin, the header, glyphs and output stay that font's, and a pick opens the new one through the unsaved-edits list with its own output |
| Glyph grid | A search (`search_units`: a range or a character as **Units** takes it, else part of a unit's label such as `0041`), 256 units a page, up to 16 cells across, fewer on a narrow pane |
| Glyph | The selected unit large, a whole number of points a pixel from 6 to 16 (`canvas_zoom`). Left paints, right erases. The three guide lines drag the metrics, one undo step per drag (`moved_metrics`). A glyph with no pixels says so |
| Metrics | Advance, bearing X and bearing Y as number fields, entered as one undo step (`entered_metrics`); size and record as facts. A unit on record 0 (the space, a missing unit) has its fields off until it is painted |
| Font | Ascent, descent, leading, records, drawn units, kerning pairs, `font_table.txt` lines |
| Sample, Kerning, Import and italic, Output | The game's layout at 1x or 2x; the pairs as bars with a remove tool and **Add pair after this glyph**; a TTF or OTF, size, units, slant, **Import** and **Slant these units**; the output file |

The grid and the glyph stand side by side when the pane is wide enough
(`GRID_W` plus 276 points), one over the other when it is not.

| Guide | Dragging it | Sets |
|---|---|---|
| baseline (blue, horizontal) | down one pixel | bearing Y, one row more above the baseline |
| origin (grey, vertical, left) | right one pixel | bearing X, one pixel less |
| pen (grey, vertical, right) | right one pixel | advance, one pixel more |

| State | What shows |
|---|---|
| No source | `NoSource`: open a disc image or a maps folder, with the read's cause, in place of the list alone: a font open from before keeps its body and Output, so its draft can still be saved |
| A folder with no fonts | `Empty`, in place of the list alone, as for no source |
| No font open | `Empty`: pick one in the list |
| A search that hides every glyph | `NoMatches`, with **Clear search** |
| A font that draws no glyphs | `Empty`: import some |
| A command that failed (a font that no longer reads, a refused save) | a `Failed` band with the cause and **Dismiss**; the open font stays |

### Another font over unsaved edits

Opening another font while the open one has unsaved edits holds
`Action::OpenFont` on the one unsaved-edits list
([studio-flow.md](studio-flow.md), "Unsaved edits at every exit"), as a
map change or Quit does. Its row is **Font · name**. **Save all** or the
row's **Save** writes the font to the output field's file (or its last
save) and opens the other; with no output file the row stays and says
where to name one (`font_edit::NO_OUTPUT`): **Save as…** in the header,
or the Output field. **Review** brings the Fonts page forward on the edited font.
**Discard** opens the other font without the edits; **Cancel** keeps
them. The output field clears when a different font opens. Studio compares the current bytes
with the last successful save, including after undo and redo. The API's
`edited` field compares the open font with its original source.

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
