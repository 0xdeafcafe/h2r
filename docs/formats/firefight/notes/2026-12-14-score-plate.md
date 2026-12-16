# Firefight: where Halo 2 draws its score plate

Evidence for [firefight.md](../firefight.md), "The HUD", and for
`hud_kit_core::plate` (`crates/engine/hud-kit-core/src/plate.rs`).

## 2026-12-14: the scoreboard tag and the frames of a match

Read offline at commit `6722d8c877`. The tag is from the owner's disc
(`coagulation.map`); the frames are lab run 0156, part `play-6`, a Firefight
match on Coagulation recorded at commit `1d174973`: 2,639 frames,
`frame-000000.jpg` to `frame-002638.jpg`, 960 by 622. Nothing was run in
the game for this note.

### The tag

`ui\hud\scoreboard` is the `nhdt` the game draws at the bottom right of a
multiplayer game. `h2 tags coagulation.map` lists it; `h2 tag` does not
decode `nhdt`, so its 2,464 bytes were cut from the map with `dd` and read
with `od` and an `awk` script (not kept). A bitmap widget is 100 bytes
(anchor `+0x1c`, sequence a mode at `+0x30`, offsets full, half, quarter at
`+0x34`, effects at `+0x58`); a text widget is 84 bytes (anchor `+0x1c`,
fonts a mode at `+0x30`, offsets at `+0x40`). The names are string ids.

Every widget below is on anchor 3, the frame's bottom right corner,
(592, 444) at 640 by 480. Offsets are (x, y); a text's x is where its words
end.

| Widget | Kind | Full | Half | Quarter | Shown |
|---|---|---|---|---|---|
| `player_score` | bar | (-84, -34) | same | not drawn | always |
| `other_player_score` | bar | (-84, -16) | same | not drawn | a rival has a score |
| `player_emblem`, `player_emblem_teams` | emblem, half size | (-101, row) | same | (-21, row) | with its row |
| `player_arrow` | arrow | (-4, -34) | same | same | always |
| `player_score` | text | (-103, -36) | same | (-23, -36) | always |
| `other_player_score` | text | (-103, -18) | same | (-23, -18) | a rival has a score |
| `variant_name` | text | (-6, -56) | same | off the screen | always |
| `time_left` | text | (-6, -70) | same | (-6, -56) | show word `0x40`: a time limit |
| `talking_player_icon` | icon | (-20, -86) | same | off the screen | show word `0x800`: a player talks |
| `talking_player` | text | (-22, -88) | same | off the screen | show word `0x800` |

Each score bar has an effect that moves it 18 pixels on the widget's second
input, so the two rows swap between -34 and -16 and are nowhere else.
`bomb_defusal` and `territory_meter_hahaha` are on anchor 4, the centre.

### The frames

One screen pixel is 480 / 622 of a HUD pixel (1.296 screen pixels a HUD
pixel); the picture is 960 wide for 640, so the frame's right edge (592) is
at screen x 897.8 and its bottom (444) at y 575.3.

**Method.** What the game draws in every frame is the darkest value of each
pixel over many frames: `ffmpeg -start_number N -i frame-%06d.jpg -vf
"select='not(mod(n\,24))',tmedian=radius=R:percentile=0"`, cropped to a
corner. The rows and columns the blue channel is lit in give the extents
(`ffmpeg -f rawvideo -pix_fmt rgb24`, then `od` and `awk`). Single frames
give the words that change.

| What | Frame | Screen pixels | HUD pixels | The tag |
|---|---|---|---|---|
| Score bar's rows | `frame-001400.jpg` | y 532..551 | 410.5..426 | -34, 16 high |
| Score bar's columns | `frame-001400.jpg` | x 789..889, the arrow to 898 | 508..586 | -84 to -6 |
| Emblem | `frame-001400.jpg` | x 767..788 | from 491 | -101, 16 wide |
| Score `0` | `frame-000030.jpg` | x 755..765 | ends 489.6 | ends -103 |
| Score `110` | `frame-001400.jpg` | x 733..765 | 25 wide | 9 a digit |
| Variant name `Holdout`, ink | `frame-001400.jpg` | y 508..523, ends x 888 | 392.8..404.4, ends 586 | top -56, ends -6 |
| Our lives line at -72, ink | `frame-000030.jpg` | y 489..502 | 377.4..388.2 | font 6's ink is rows 5 to 17 of its line |
| Our meter at -94 | `frame-000030.jpg` | x 778..897, y 454..463 | 92 wide, 350..358 | checks the scale |
| Weapon panel and rounds | every 24th frame | | (489, 36) to (592, 77) | |
| Grenades | every 24th frame | | (52, 36) to (151, 55) | |
| Tracker, with the shield over it | every 24th frame | | x 48.6..130.4, y 360.4..443; the shield from 346 | |

What the frames show of the layout at commit `1d174973`:

- `SCORE 0` and, from about `frame-001350.jpg`, `SCORE 110` are drawn at
  -58, on the variant's name at -56. The plate shows the same number left
  of the emblem.
- No frame has a second score row or a time left: the match has one player
  and a Firefight record has no time limit (`GameVariant::firefight`).
  Their places are the tag's alone.
- No frame has a talking player. Voice is not built
  ([live-voice.md](../../../platform/voice/live-voice.md)).
- The round and wave pips, glyph gauges at -108, are in no frame, in any
  stage. The skull slots are glyph gauges too. The cause is in
  "2026-12-14: why no gauge of pictures drew" below.

### The font

`h2 font conduit-13 "<words>" --out x.png` draws words in font 6, the
plate's and the kit's HUD font. A line is 21 rows; capitals and digits fill
rows 5 to 16 and a descender reaches row 19. Widths in pixels: a digit 9,
`Lives 999` 64, `Enemies 999` 85, `Wave 16 of 16` 92, `Bonus 99:59` 83,
`Set 256  Round 12 of 12` 156, `Round 2 of 3` 81, `Holdout` 50, `5:00` 31.

### What follows from it

- The plate's top is -56 with no time limit and -70 with one (-36 and -56
  in a quarter). A block over it starts a line of the font above -70.
- The talking player's line at -88 lies in that block's lower line. It is
  the one piece of the plate the Firefight block does not clear.
- `content/modes/huds/base.hud.yaml` puts its lowest line at -79 and
  `siege.hud.yaml` at -58: by these offsets both meet the time left's line,
  and Siege's the variant's name. Neither is checked against the plate
  (`Describe::over_plate` is the Firefight HUD's alone).

**To read it again:** `h2 tags <map>` for the tag's place, the widget
layouts above for its records, and the `ffmpeg` line above on any run's
frames with the scale worked from the frame's height.

## 2026-12-14: why no gauge of pictures drew

Lab job 0161 ran a match on the Firefight Coagulation kit at commit
`f1134f1183`. `firefight.command` appended `skull {id: catch, on: true}`
at tick 976 and Famine's at tick 982. A frame 6 s later (`corner-2.png`
of the run) has the two lines over the plate and no skull picture.
`firefight.state` at tick 1169 gave `director.skulls: ["ghost"]`. The
run's log has Ghost, Catch and Famine switched on in the engine, no
`ERROR gap` line and no HUD walk refusal. The causes were read from the
code and the font files; nothing was run for this part.

| What | Where | Value |
|---|---|---|
| Font 6's line (`conduit-13` on the disc) | header | ascent 16, descent 4, leading 0 |
| A letter's glyph (`L`) | its record | 7 by 21, 16 above the baseline: a cell of the whole line |
| A skull's picture (U+E601), in the rewritten font | its record | 14 by 14, 16 above the baseline: rows 0 to 13 of the line |
| The ring's arcs | `font::ring::BOXES` | 16, 16, 15, 10, 4, 10, 15, 16 and 16 rows |
| The measure's bounds of one skull picture | `hud_kit_core::walk::text_bounds` | top 0, bottom 15 |
| The rectangle the string was shaped in | `hud_kit_core::walk::text_rect` | 15 high |
| The row's baseline in it | `hud_overlay::menu_text::shape_label_wrap` | 16 under the top |

1. **No picture drew.** The line draw draws a row only while the
   rectangle's bottom is below the row's baseline (`0x0013f331`). 15 is
   not below 16, so the gauge's one row was skipped: no glyph, no quad,
   and no gap, since an empty row is not a refusal. A letter's cell gives
   bounds 22 high, so every word drew. A pip (10 rows) and an arc under 16
   rows failed the same way, which is why the pips of commit `1d174973`
   were in no frame; by the same rule only the ring's four 16-row arcs
   draw. The HUD walk shapes a seam's string in the measure's room down as
   well as across (`render_bridge::native_hud::walk::lay_out_text`; test
   `a_seams_picture_that_ends_above_the_baseline_is_drawn`).
2. **Catch and Famine were in no slot's value.** The HUD's skulls are the
   director script's `skulls` mask (`FirefightHost::state`,
   `hud::Mode::of`). The host applied a `Skull` to the game alone, so an
   operator's skull was on in the engine and not in the mask. The host
   records an operator's skull in the mask (`FirefightHost::set_skull`; test
   `an_operators_skull_is_the_directors_and_the_huds`).

Not checked in a game: that the pictures and the whole ring draw with the
two changes, and that Catch and Famine light slots 1 and 4.

**To read it again:** the font file's bytes with `od`, the disc's
`maps/fonts/conduit-13` and the rewritten copy the game leaves in its
cache partition's `fonts` folder: the header at `font::HEADER_OFFSET`, a
character's glyph index at `font::CHARMAP_OFFSET` plus 4 times its code
unit, and the glyph's 16-byte record at `font::RECORDS_OFFSET` plus 16
times the index. Then a match on a Firefight kit with
`firefight.command {"command": {"skull": {"id": "catch", "on": true}}}`,
then `firefight.state` for `director.skulls` and a screenshot of the
bottom right corner.
