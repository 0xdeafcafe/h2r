# Fonts

Status: Built. Not yet seen in a running window or on a disc's fonts; the tests use invented fonts.
Code: `crates/apps/studio/src/app/font_edit.rs` (`FontEdit`, `OpenFont`, `EditBox`, `rasterise`, `search_units`, `count_changes`), `crates/apps/studio/src/ui/screens/fonts/` (`mod.rs`, `list.rs`, `sheet.rs`, `glyph.rs`, `line.rs`, `side.rs`), `crates/apps/studio/src/app/pending_edits.rs` (`Scope::Font`, `PendingEdit::Font`), `crates/apps/studio/src/api/fonts.rs`, `crates/apps/studio/src/app/browser/fonts.rs` (the browser), `crates/formats/font/src/edit.rs`. Tests: `crates/apps/studio/src/app/font_edit_tests.rs`, `crates/apps/studio/src/ui/screens/fonts/tests.rs`, `crates/apps/studio/src/headless/font_screen_shots.rs`, `crates/apps/studio/src/api/fonts/tests.rs`, `crates/formats/font/src/edit.rs` (`tests`).
Switch: none.

Halo 2 (Xbox) fonts are not tags. They are packed files under `maps/fonts`
that the engine loads by `font_table.txt` line ([fonts.md](../../formats/font/fonts.md)).
**Tag → Fonts** opens a page that shows each of them by a line drawn in it,
edits a character's pixels, place and kerning, makes characters from a TTF or
OTF, slants a run of them, and saves the edited file. Nothing is written
until Save, and Save never writes over a disc image.

## How it works

```mermaid
flowchart LR
  S[open source] -->|font_origin| O[Origin: disc, folder, file]
  O -->|list, read| F[OpenFont: bytes as edited]
  F --> G[sheet, your line]
  B[EditBox + brush] -->|patch::apply| F
  M[metrics, kerning, italic] -->|font::edit| F
  T[TTF/OTF] -->|rasterise| F
  F -->|save| W[file outside Git]
```

| Piece | Where |
|---|---|
| Where fonts come from | `App::font_origin`: a disc image's `/maps/fonts`, a maps folder's `fonts`, a loose map's neighbouring `fonts`. **Open a font file…**, **Open a folder of fonts…** and `font.list {disc}` or `{path}` choose another and pin it; **The game's fonts** goes back |
| The list | `font_edit::list`: every file but `.txt`, with the `font_table.txt` lines (engine font ids) naming each |
| The open font | `OpenFont`: the bytes as read and as edited, 64 undo steps, `rev` bumped per edit. A drag of one number is one step (`OpenFont::joined`) |
| The sheet | `font_edit::rows`: units whose record is neither record 0 nor U+FFFF's stand-in, and the space, each in a cell as large as the font's largest (`OpenFont::cells`) |
| Painting | `EditBox::of` lays the glyph in a box the line's height (ascent above the baseline, descent below) and the pen step's width; `bitmap_edit::Stroke` paints it (left paints white, right rubs out); `EditBox::replacement` keeps the glyph's own bitmap, grown to hold ink painted outside it, so paint inside it leaves the size and offsets alone. It snaps alpha to the eight run levels and keeps the pen step |
| Metrics | `font::edit::set_metrics`: advance, `x_offset`, and `y_offset` (rows above the baseline) |
| Kerning | `font::edit::set_kerning`: the whole table, 96 pairs, units 1 to 255 |
| A line of text | `font::render`: the game's layout (offsets, kerning, line height) |
| Import | `font_edit::rasterise`: `ab_glyph` outlines at a pixel size, coverage as alpha, the face's baseline on the font's |
| Italic | `font::edit::shear` per glyph, about its baseline |
| Save | `OpenFont::save`: refused over the disc image and inside a Git checkout |

## The page

A font is open as soon as there are fonts to read: the one with the lowest
line in `font_table.txt`, or the one of the same name when the source changes.

```text
 [open][folder][disc] [save as]  [2x v]      [find A-Z, U+0041] (Sheet|Glyph|On screen)
 +- Fonts ----------+----------------------------------+- Properties ----------+
 | From  halo2.iso  |  A  B  C  D  E  F  G  H  I  J    | Character  A  U+0041  |
 | conduit-13 font 1|  K  L  M  N  O  P  Q  R  S  T    | v Where it sits       |
 |  The quick brown |  U  V  W  X  Y  Z  a  b  c  d    |   Advance      9 px   |
 | conduit-18 font 2|                                  |   From the pen 0 px   |
 |  The quick bro   |                                  |   Above line  12 px   |
 | fixedsys-9       +- Your line ----------------------+ v Kerning     12 of 96|
 |  The quick brow  | [Halo 2 01234] (1x|2x|3x) 120 of |   A V         -2 px x |
 |                  |  Halo 2 0123456789        640 px | > The font            |
 +------------------+----------------------------------+-----------------------+
```

| Part | What it does |
|---|---|
| **Fonts**, on the left | Each 56-point row puts the file name and the engine font IDs above a line drawn in that font. A font with few letters shows its own first characters. A press opens one; Up and Down go to the one beside |
| **Sheet** | Every character, or those a search finds, at 1 to 8 points a pixel (the wheel with Cmd, a pinch, `+` and `-`). A press picks one; a double press or Return shows it large |
| **Glyph** | Paint the picked character beside a sheet of the same font, up to 352 points wide. At 2× its cells are at least 44 points high. Search and selection carry between the sheets. Each keeps its own zoom. The narrow sheet folds away when space runs out and can also be closed from its title |
| **On screen** | Your line in the middle of a 640 by 480 screen, fitted or at its own size |
| **Your line**, under the page | A 156-point drawer for a line typed by hand. It draws the line as the game lays it out at 1×, 2× or 3×, measures it against the screen’s 640 pixels and marks the edge when the line is longer |
| **Properties**, on the right | The picked character's numbers and its kerning, each a number to drag or type, marked when it is not as the font was read, with a press on the mark putting it back. The record index follows the character. **The font** has the name, line height, counts, what **Changed** by kind (`1 character, 2 pairs`) and **Saves to**, with a file picker beside it that writes nothing until you save. Its menu gives the individual metrics, source and game slots |
| **Import**, on the right | A font file, which characters, their size and slant; **Import** draws them over the ones there, **Slant them** leans the ones the font has |

### Search

The field takes a character, a code (`U+0041`, `0x41`, or part of one) or a
run (`A-Z`, `0-9`, `U+E000-U+E0FF`), read by `font_edit::search_units`.

### Placing a character

In **Glyph** each line is taken by its end, outside the picture, so that a
press on the picture always paints. The number changes once, when the line is
let go. Escape gives the drag up. The guide names sit outside the pixels. The Top guide marks the saved glyph’s upper edge. The canvas names the character and shows its current zoom.
The status bar counts columns and rows from 1 at the top left. It shows the
pixel under the pointer or the one marked with the arrows and the brush width.

| Line | Dragging it | Sets |
|---|---|---|
| Baseline (blue) | down one pixel | **Above the line**, one more |
| Pen (gold, left) | right one pixel | **From the pen**, one less |
| Next (gold, right) | right one pixel | **Advance**, one more |

### Kerning

**Kerning** lists the pairs with the picked character in them and gives their count against the font’s capacity; **Every other
pair** has the rest. **Then** takes the letter that comes after it, and **Add
the pair** starts it one pixel closer. **Put all kerning back** restores the
pairs the font was read with.

### Keys

| Keys | Sheet | Glyph | On screen |
|---|---|---|---|
| `1` `2` `3` | the three views | the same | the same |
| arrows | the character beside, above or below | the mark, a pixel | |
| Page Up, Page Down, Home, End | a page, the first, the last | | |
| Return | shows it large | paints under the mark | |
| Delete | | clears under the mark | |
| `B` `E` `[` `]` | | brush, rubber, smaller, larger | |
| `,` `.` | | the character before, after | |
| `F` `+` `-` | nearer and farther | fit, nearer, farther | the same |
| `0` | | | its own size |
| Escape | | back to the sheet | |
| S | | show or hide the narrow sheet | |

They are rows of the shortcut table (`Context::Fonts`).

### What shows when there is nothing to show

| State | What shows |
|---|---|
| No source | **No fonts to read**, with **Open a disc or a level…** |
| Fonts that cannot be read | the reason, with **Try again** |
| A folder with no fonts | **This folder has no fonts**, with **Open another…** |
| A search that finds nothing | what was searched for, with **Show them all** |
| A font that draws nothing | **This font draws nothing**, with **Import…** |
| A character that does not open | **This character can't be read**, with **To the sheet** |
| A command that failed (a refused save, a font that no longer reads) | a strip over the page with the reason; the open font stays |

### Another font over unsaved edits

Opening another font while the open one has unsaved edits holds
`Action::OpenFont` on the one unsaved-edits list
([studio-flow.md](studio-flow.md), "Unsaved edits at every exit"), as a
map change or Quit does. Its row is **Font · name**. **Save all** or the
row's **Save** writes the font to the file in **Saves to** (or its last
save) and opens the other; with no output file the row stays and says
where to name one (`font_edit::NO_OUTPUT`): **Save font as…** in the tool bar,
or **Saves to** under Properties. **Review** brings the Fonts page forward on the edited font.
**Discard** opens the other font without the edits; **Cancel** keeps
them. **Saves to** clears when a different font opens. Studio compares the current bytes
with the last successful save, including after undo and redo. The API's
`edited` field compares the open font with its original source.

## In the browser

**Tag > Fonts** in the browser's Studio is the same page (`crates/apps/studio/src/app/browser/fonts.rs`). What differs:

| Part | In the browser |
|---|---|
| The disc's fonts | read while the page shows and a level of the disc is open, one after the other: `font_table.txt`, then the font that is asked for or that the game calls first, then the rest. A press on one that is not here yet opens it once it is |
| **Open a font file…** | the browser's picker. The file's name needs no ending: what it holds says that it is a font (`App::takes_font`) |
| A folder of fonts | read with the game folder that has it (**File > Open from this device > Open game folder**) |
| **Import** | takes a TTF or OTF from the picker or dropped on the page |
| **Download the font**, Ctrl+S | gives the visitor the edited font under its own name. There is no **Saves to**: a package holds no fonts |
| Another font over unsaved edits | is refused once, with why. The same press again drops them |
| Unsaved edits | one row of the page's list, and **Save all** downloads the font |

## Italic

Halo 1's HUD text draws in Halo 2's `conduit-13`
([hud.md](../../games/h1-runtime/hud.md)), and Halo 1's own HUD numbers are
slanted art. The italic HUD font the owner asked for is that font slanted:
open `conduit-13`, name the range, **Slant them** (or
`font.import {italic}` without `ttf`). The default slant, 0.2 pixels right
per pixel up, is a guess at the digits' lean, not a measurement. An import
takes the same slant.

## Interfaces

| Method | Params | Answers |
|---|---|---|
| `font.list` | `disc?`, `path?` | origin, fonts with bytes and table lines, the open font |
| `font.read` | `font?`, `disc?`, `path?`, `units?`, `text?`, `out?`, `show?`, `scale?` | header, kerning, glyph rows (512 listed, `more`), a PNG of `text` or the first unit. With `"show":"glyph"` the first listed character opens in Glyph beside the sheet. Your line shows `text` at `scale` (1 to 3, default 3) |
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
- The italic slant against Halo 1's HUD digits.

## Related

- [fonts.md](../../formats/font/fonts.md): the format and its edits.
- [texture-editor.md](texture-editor.md): the brush.
