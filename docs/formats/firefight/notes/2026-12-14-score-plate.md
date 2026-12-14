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
  stage. The cause is not traced. The skull slots are glyph gauges too.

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
