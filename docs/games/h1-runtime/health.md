# Health: Halo 1's model on Halo 2's engine

Status: **Built.** The hooks and the switch are confirmed in a game run; the
meter's placement is not.
Code: `crates/extensions/game-core/src/health.rs` (feature `h1-health`), `crates/tools/workspace/src/sandbox_health.rs` (the meter in a build), `crates/tools/workspace/src/sandbox_health_meter.rs` (its fit and image), `crates/games/h1-convert/src/health_hud.rs` (its numbers), `crates/engine/hud-kit-core/src/walk.rs` (its low-health colours), `crates/games/h1-objects/src/health_hud.rs` (the converter's copy). Tests: `crates/extensions/game-core/src/health/tests.rs`, `crates/apps/boot/tests/health_xbe.rs`.
Switch: `H2_HEALTH_MODEL` (debug override), listed in [switches.md](../../runtime/switches.md).

Halo 1 has a shield that recharges over a health bar that doesn't, and
health packs that refill it. Halo 2 has a shield over hidden body health that
regenerates. For Halo 1 content we keep Halo 1's model, the one agreed
exception to "Halo 2's engine wins" ([campaign.md](../h1/campaign/campaign.md)
decision 2); damage, shield and physics code stay Halo 2's.

| Part | How |
|---|---|
| Which model | each game start sets it from the loaded level's sandbox (`health::model_for_map`, the image's `health`, [asset-store.md](../h1/asset-store.md) "Settings"); a Halo 1 sandbox gets Halo 1's |
| No regeneration | `before`/`after` hooks on the damage update undo a rise in a player biped's health |
| Health packs | retail already has them; the converter writes an `eqip` of type 5 |
| Meter | a widget the build adds to each player HUD, drawn with the HUD's other widgets |

Labels: **confirmed** is read from the retail XBE with `h2 disasm` and
asserted by `health_xbe.rs` (ignored; needs `H2_XBE`); **likely** is strong
evidence without every path read; **D** is read from `shared.map`, not kept.
The converted player shows Halo 1's own HUD by default ([hud.md](hud.md));
the meter below supplies body health for `health: halo1` with either
`hud: halo2` or `hud: halo3`.

## What the game does

### Body regeneration (confirmed)

| Address | What |
|---|---|
| `0x0bc470` | `object_update`: per object `0xd5de0`, then its children |
| `0x0d5de0` | `OBJECT_DAMAGE_UPDATE`: stdcall `(object datum)`, `ret 4`, AL whether anything changed; only caller `0xbc527`, once per object per tick |
| `0x0d5b60` | damage info: definition `+0x38` (`hlmt`) to its damage info block (`+0x60` count, `+0x64` pointer), element 0 |
| `0x0d63de`..`0x0d64b5` | **the regeneration.** Target = damage info `+0x38` (likely the body recharge fraction), rate = `+0xd4` (likely the recharge velocity); an AI unit takes both from its character's vitality block (`0x1e4a10`, `+0x14`, `+0x68`). With target above health and rate above 0: if the stun timer (`+0x106`, `i16`) is 0, `health += rate * dt` (`[0x510c54]+4`) times a team scale for units (`0x1e9720`), clamped to the target, with "body recharging" (`+0x10b` bit 0) set until the target; else the timer counts down |
| stores to `+0xec` in `0xd5de0` | only `0xd647b` (add) and `0xd6485` (clamp) |

Writers of `+0xec` outside the update: `0xd5c90` (reset from the definition),
`0xd6790` (body restore), `0xd8056`, `0xda51d`, `0xdc168` (kills, set 0),
`0xd8cb0` (body damage), `0xdb71f` (a floor, `0xeaaad`), HaloScript and checkpoints.

### Health packs (confirmed)

| Address | What |
|---|---|
| `0x151ea0` | powerup pickup: stdcall `(player datum, equipment datum)`, `ret 8`. Reads the `eqip` powerup type (`+0x12c`, `i16`) and time (`+0x130`, `f32` seconds; **zero or less and nothing happens**). 2 overshield (`0xd6af0`), 3 active camo, **5 health**, 1 and others timed (`0x152000`) |
| `0x151f6a` | type 5: `0xd6790` on the player's unit; if it says yes, `0x14ec00` (likely the flash), then the equipment is deleted (`0xb8540`) |
| `0x0d6790` | `BODY_RESTORE`: EAX the object datum, AL 1 when done. Refuses when the body is depleted (`+0x10a` bit 2) or already at `[0x45dbc0]`; else health = 1.0. Only caller `0x151f73` |
| `0x15102f`, `0x14fbc5` | the pickup's callers: touching an equipment object whose type is not 0 or 6, and the pickup action |

A full-health player walks over a pack and leaves it; a hurt one is healed
to full and the pack goes, as in Halo 1.

### HUD (confirmed)

| Address | What |
|---|---|
| `0x13992a` | per-user HUD state (`0x270` bytes at `0x4e69d0 + user * 0x270`): body `+0xec` to `+0x28`, shield `+0xf0` to `+0x2c`, damage flags to `+0x1e` |
| `0x13ad48` | a widget's four inputs to floats: **input 16 is the shield (`+0x2c`), 17 the body (`+0x28`)**; 0 zero, 1 one, 3 `0x1392a9` |
| `0x13a720` | the shield's state flags (low, empty, ...) |

The shield meter doesn't use input 16: it is the widget with special type 5,
whose draw reads the shield itself.

Draw and gates (asserted by `every_hud_widget_is_drawn_behind_the_same_gates`):

| Address | What |
|---|---|
| `0x13954b` | HUD render: HUD_SHOWN (`0x13939b`) first, return at `0x1396ba` when it says no; fills the state (`0x13992a`), draws each `nhdt` (`0x1394b9`) |
| `0x13939b` | HUD_SHOWN: per-user state (`0x155760`: 2 hides, 3 asks `0x155d60`), the HUD-enabled byte `[0x510c4c]+0x1d2`, and in a campaign the Blind skull's byte (`0x4f55e2`). The multiplayer Blind hook (`skulls_mp`) answers 0 |
| `0x13a532` | one `nhdt`: bitmap widgets (`+0x08` count, `+0x0c` address, `0x64` each): state gate `0x13ac87` on widget `+0x08`, inputs `0x13ad48` from `+0x04`, draw `0x22aff1`; text widgets (`+0x10`, `0x54`) and effects (`+0x20`, `0x50`) the same way |
| `0x22aff1` | bitmap draw: four inputs to HUD shader inputs (`0x4e6980`), placement by screen mode (offsets `+0x34`, `+0x38`, `+0x3c`), then the special type `+0x60`. Type 5 reads the shield (`+0x2c`) and draws up to five layers |
| unit `+0x1a0` | HUD interfaces: 8-byte `nhdt` references (D: `masterchief` and `masterchief_mp` both name `ui\hud\masterchief`) |

D (`ui\hud\masterchief`): 8 bitmap widgets; the shield meter is widget 3
(special type 5, anchor 2, offset (-1, -98) fullscreen and (-1, -76) split,
bitmap `shield_meter` sequences 0 and 2, shader `shield_test` whose fills map
`hud_input1`/`2` to 0.2156..0.992). Widget 4, `shield_mask`, draws the same
bitmap's sequences 1 and 3 at (-1, -99) and (-1, -76) and flashes on input
22 (shield low). The motion tracker sits at the same anchor, (-1, -84)
fullscreen and (-1, -63) split.

Placement (E, `0x22ae21`, `0x22aff1`): the sequence byte for the screen mode
(`+0x30`..`+0x32`) picks the bitmap's sequence, whose first image is drawn
whole at its own size in HUD pixels. The registration point (`+0x40`, two
floats per mode, a fraction of width and height; 0 for the shield meter and
tracker) lands on the anchor plus the offset. Flags `+0x1e` bits 0 and 1
mirror the texture only. At 640 x 480 fullscreen the bottom-left anchor is
(48, 444): the tracker's 83 x 83 rim is at x 47..129, y 360..442, as a frame
of a10 shows.

D (bitmaps): `shield_meter` holds four sequences of two images each (the
Master Chief's, the Elite's), `A8Y8`. Shown is an alpha of 16 or more:

| Sequence | Size | Drawn by | Shown texels |
|---|---|---|---|
| 0 | 128 x 32 | the shield meter, fullscreen | rows 0..21; row 0 columns 6..76, widest 1..81; median alpha `0xb0` |
| 1 | 128 x 32 | `shield_mask`, fullscreen: the frame, with the shield glyph | rows 0..24; row 0 columns 6..76 (the Elite's 8..74), widest 0..82; outline `0xaa`, interior `0x27` |
| 2 | 64 x 32 | the shield meter, split | rows 1..20; row 1 columns 4..59, widest 1..62; median `0x6b` |
| 3 | 64 x 32 | `shield_mask`, split | rows 0..21; row 0 columns 4..59, widest 0..63; outline `0xd1`, interior `0x27` |

`motion_sensor` is 83 x 83 fullscreen and 64 x 64 split.
`disintegrator_meter`, sequence 0, is a 92 x 8 bar, its blue rising from 0 at
column 13 to 1 at the right edge. Halo 2 draws it as the energy sword's
battery meter (`ui\hud\plasma_sword` widget 3, input 56, shader `ammo_meter`).

### Damage bleeds through (confirmed)

`0xd7b80` applies a damage instance: the shield step `0xd9110`, then the body
step `0xd8cb0`, sharing one record. The shield step takes the raw damage from
what is left (`+0x1c`) and, if that went below zero, converts the overflow
back through the shield's material scale (`0xd92bd`..`0xd92f7`); the body step
reads `+0x1c` (`0xd9020`). The part of a hit the shield couldn't hold goes to
the body in the same hit, as in Halo 1 (community), so nothing changes.
Halo 2 differs only in taking no body damage while an overshield charges
(`+0x10a` bit 4, `0xd918f`) and in a damage flag (`+0x68`, likely "ignores
shields") that skips the subtraction.

## What we do

The `h1-health` feature, on the feature plan:

- **No regeneration.** `before` on `OBJECT_DAMAGE_UPDATE` notes a player
  biped's health and recharging bit (unit `+0x13c` player datum set; AI and
  vehicles are left alone); `after` puts both back if the update raised the
  health. Only the Halo 1 model does this; under Halo 2's the hooks note
  nothing (one atomic load per call). Damage in the same update still lands;
  packs, scripts, checkpoints and respawns are untouched. The update is a Rust
  body and the installer guards it so the hooks still run
  ([object-update.md](../../engine/sim-objects/object-update.md) "Slice 8 body").
- **Health packs:** no hook; an observer on `BODY_RESTORE` logs each use.
- **HUD:** each player HUD draws the meter as one of its widgets; no host
  overlay is involved.
- **Damage.** Converted weapons and the cyborg carry Halo 1's damage and
  vitality data; collision materials select body or head, and armour and
  shields use each damage effect's source multipliers through Halo 2's damage
  table ([hit registration](../h1/objects/objects-build-weapons.md#blood-gulch-hit-registration-built)).

### The health meter in the HUD

Built into the level by the build on load (`workspace::sandbox_source`,
`workspace::sandbox_health`), so it is data the game draws, not a host
overlay. The sandbox's `health` decides, not the biped:

| Build's `health` | Every player unit's HUD (`nhdt`) |
|---|---|
| `halo1` | has the health widget: Halo 1, Halo 2 and Halo 3 units alike (Chief, Elite, cyborg) |
| `halo2`, `halo3` | has none: a converted Halo 1 player's copy has its widget removed |

- The player units are the build's sandbox's: `player.multiplayer`,
  `player.campaign` and the Elite. The build rewrites the `nhdt` each names
  in its HUD interfaces (`unit +0x1a0`) as the build reads it, in place; a
  HUD the units don't name is the level's own. An `nhdt` shared with a unit
  that is not a player gets the same edit.
- A Halo 1 level's stored player `nhdt` (`<name>_h1_health`, from
  `h1_objects::health_hud`, which still writes it for the converted cyborg)
  carries the converter's widget: input 17 drawing the energy sword's strip
  (`disintegrator_meter`). A `halo1` build puts its meter in the strip's
  place; any other build removes the strip.
- A HUD that draws body health on input 17 with art of its own keeps its
  meter. Otherwise the build looks for the special type 5 shield first, then
  an ordinary `ammo_meter` on input 16 (the converted Halo 3 shield). A
  shield-driven mask alone gives no meter placement and the build reports
  an error.
- The build appends one bitmap widget made from the shield meter's record:
  its state flags, anchor, flags, offsets and effects, so it is drawn from
  the shield meter's point at the shield meter's scale.

  | Field | Value |
  |---|---|
  | inputs | **17** (body), 2 (the HUD clock) |
  | special type | `0x0805` (`hud_kit_core::walk::VITALITY_METER`): the low-health colours below. The shield code of `0x22aff1` doesn't run |
  | shader | `ui\hud\shaders\ammo_meter` (template `widget_legacy_meter`) |
  | bitmap | `<HUD path>_h1_health_meter`, written by the build |
  | sequences, registrations | one per screen mode, from the fit below |

**The look.** Halo 1 draws health as a cross and a row of eight segments (D:
`halo1\ui\hud\bitmaps\combined\hud_unit_meters_meter`). The meter is that
row, made of the target HUD's own parts:

| Part | Source |
|---|---|
| Shape | a cross as high as the meter, then `SEGMENTS` = 8 segments |
| Shader and colours | `ammo_meter`, the shader Halo 2's weapon meters and the converted Halo 3 shield draw through: lit `#4b95de`, unlit `#1f62a5` (D: `shared.map`) |
| Opacity | lit, the median alpha of the shield meter's own shown texels; unlit, a quarter of it |
| Height | a third of the shield meter's shown rows, `MIN_HEIGHT` = 4 at least |
| Width | the flat run of the plate's edge |
| Place | `SEAT` = 1 clear row off the plate's edge that faces the middle of the screen |
| Half health or less | `#fee181`, steady (D: `ui\hud\shaders\dashlight_yellow`, colour 3) |
| A quarter or less | the pulse of an empty shield meter, `#602525` to `#f02525` every 0.6 s ([native-hud-overlay.md](../../engine/native-render/ui/native-hud-overlay.md) "Empty shield warning") |

**The fit** (`workspace::sandbox_health_meter`), for each screen mode:

1. **Plate.** The shield meter, and every other bitmap widget drawn on its
   basis (`sandbox_health::plate_of`): the same anchor, flags, registrations
   and effects, and under effects the same offsets. Each image is laid in
   the shield image's texel space at `floor(registration * shield size) -
   floor(registration * its size) + (its offset - the shield's)`
   (`shift`); one that doesn't meet the shield image's rectangle is left
   out. A texel is shown when it draws with an alpha of `SHOWN_ALPHA` =
   `0x10` or more: its alpha, plus its green through `ammo_meter`. Every
   sprite or image of a sequence counts (the Master Chief's and the
   Elite's).
2. **Side** (`Side`). A shield meter anchored at the bottom of the screen
   (anchor 2 or 3) gets the meter above the plate, one at the top (0 or 1)
   below it.
3. **Edge** (`Outline::run`). The longest run of columns whose shown rows
   reach the plate's first row (above) or last row (below).
4. **Layout** (`layout`). With `h` the height: the cross is `h` x `h`, its
   arms `h / 3` wide (one more where that centres them); the gap between
   segments is `(h + 2) / 4`, one more after the cross; the eight segments
   share the rest, the left ones a texel wider where it does not divide.
5. **Image** (`meter_rgba`), one per distinct fit, linear `ARGB8888`
   (`tags::rgba_bitmap::argb8888_linear`):

   | Texel | R, G, B, A |
   |---|---|
   | cross | 0, 0, 0, lit |
   | segment `i` | 0, lit - lit / 4, `threshold(i)`, lit / 4 |
   | elsewhere | 0, 0, the nearer segment's `threshold`, 0 |

   `threshold(i)` is `ceil(255 * i / 8)`, and 1 for the first: 1, 32, 64,
   96, 128, 160, 192, 224. The shader lights a texel whose blue is below
   `hud_input1` and adds its green to its alpha there, so each eighth of
   health lights a segment (four at half), any health lights the first and
   the cross is always lit.
6. **Registration** (`registration`). The widget keeps the shield meter's
   offset; its registration is `(floor(registration * shield size) - origin
   + 0.5) / meter size`, the half texel keeping the draw's `floor` and
   `ceil` on whole texels. Scale effects then scale the meter and the plate
   about one point.

| HUD, screen mode | Plate edge, in the shield image's texels | Meter | Segments |
|---|---|---|---|
| Halo 2, fullscreen | the frame's top row -1, columns 6..76 | 71 x 7 at (6, -9) | 6, 6, 6, 6, 6, 6, 6, 5 |
| Halo 2, split | the frame's top row 0, columns 4..59 | 56 x 7 at (4, -8) | 4 each |
| Halo 3 (converted), every mode | the border's bottom row 27, columns 0..310 | 311 x 7 at (0, 29) | 36 seven times, 35 |

At 640 x 480 fullscreen Halo 2's meter is x 53..123, y 337..343, over the
frame's top row at y 345. Halo 3's is drawn at the shield's scale (544 /
920): 184 x 4 pixels under the border ([hud.md](../h3/hud.md) "Meters").

The bitmap is the build's own tag: `SandboxSource` serves it and its pixels
(`strip_bitmaps`, `strip_pixels`), it carries no low-detail picture, and
the plate's bitmaps are read, never changed.

**Why it hides with the shield.** Both are widgets of the same `nhdt`, drawn by
the same `0x13a532` pass after HUD_SHOWN said yes, with the shield meter's
state flags, so gate `0x13ac87` answers the same for both. Menus, pause,
cinematics, Blind and death hide it, and it scales with split screen and the
safe area. No hook is involved.

**Where it exists.** In every build whose sandbox has `health: halo1`, with
whatever player unit the sandbox names. A `health: halo2` build has none, a
retail map under `H2_HEALTH_MODEL=halo1` has no meter. A `halo1` build
fails naming the tag (nothing falls back) when its store lacks a bitmap of
the shield plate or the `ammo_meter` shader, its shield meter shows no
texel, the plate's edge is too short for eight segments of `MIN_SEGMENT` =
2 texels, the shield meter is anchored at the centre of the screen or drawn
mirrored, or its player `nhdt` has no shield meter.

The converter's own copy, for the converted cyborg, still skips its strip
with `HUD: no health meter: ...` in the biped's report.

### The switch

At every game start the feature sets the model of the loaded level's image
(`model_for_map`); `set_mode` holds until set again and is read on the next
object update; `mode()` is the model in force.

`H2_HEALTH_MODEL=halo1|halo2` is a debug override that forces a model on
every map; the boot logs `health: DEBUG OVERRIDE ...`. Use it to try the
model on a retail level (which has no meter). `H2_FEATURES` with `h1-health`
off leaves Halo 2's model everywhere.

### What it logs

- `health: hooks installed via feature plan at 0xd5de0 (regeneration), 0xd6790 (health pack log); model now Halo 2`
- each game start: `health: game start: Halo 1 model ...: no body regeneration; the health meter is in a converted Halo 1 map's HUD`
- the first held regeneration of a game: `health: Halo 1 model: held a player's body at 0.412 (Halo 2 would have regenerated it to 0.430); said once per game`
- each pack: `health: health pack: object 0x..., a player's body at 0.300, restored to full (Halo 1 model)`
- a pack a body can't use: `health: health pack refused: object 0x..., a player's body at 1.000 (full or dead; the pack stays)`, once per body until a pack restores one (the game asks every tick the body stands on it)

## What the converter must write

For a Halo 1 health pack: `eqip` `+0x12c` powerup type **5** (`i16`),
`+0x130` powerup time above **0** (any, e.g. 1.0 s; unused otherwise), placed
as scenario or netgame equipment. A biped's damage info body recharge
fraction (`+0x38`) of 0 also stops regeneration in data, but not alone: with
the Halo 2 assets setting the player is Halo 2's biped.

## Tests

- `cargo xtask test -p game-core health`: the model switch and override, the
  hold rule, which objects are sampled, write-back, the log lines, and the
  hooks on a feature plan around stand-ins for the damage update and body restore.
- `cargo xtask test -p workspace sandbox_health` (plates painted from the
  measured row spans of both HUDs): each plate measures as its images do;
  the meter is a cross and eight segments that end where the plate's flat
  run does, one clear row off it, with no texel on the plate or the
  tracker; the registration draws it there through the widget draw's
  corners; a segment lights above its share of the fill; the image is lit
  as the plate and dim where unlit; a Halo 2 biped under `halo1` health
  gets the widget (inputs 17 and 2, special type `0x0805`); the Halo 3 HUD
  keeps the shield's scale effect; the converter's strip is replaced; a
  Halo 1 biped under `halo2` health loses it; a HUD no player unit names is
  left alone; a store lacking a tag the meter needs, a plate too short and
  a shield meter at the centre of the screen fail by name; add and remove
  are idempotent.
- `cargo xtask test -p hud-kit-core walk`
  (`a_vitality_meter_is_yellow_at_half_and_pulses_red_at_a_quarter`): the
  low-health colours and their cut-offs.
- `cargo xtask test -p h1-objects health_hud` (5, invented bytes and
  `ui\hud\masterchief`'s offsets): the health widget reads input 17, has no
  special type or effects, keeps every byte gate `0x13ac87` reads, overlaps
  neither the shield meter nor the tracker in any mode, starts at the shield's
  left edge and ends 2 pixels above it; only the cyborg is the player biped.
- `H2_XBE=disc/default.xbe` `-p boot --test health_xbe -- --ignored` (6):
  every address above and the HUD gates.
- `H1_ISO=... H2_DISC=...` `-p h1-objects --test sandbox_disc -- --ignored`:
  Blood Gulch in the Halo 1 sandbox names a `*_h1_health` `nhdt` per HUD
  interface, with the strip (92 x 8) 2 pixels above the shield meter (128 x 32).

To check in a run, play a map with `health: halo1` on the Halo 2 HUD and on
the Halo 3 HUD; stderr shows `health: game start: Halo 1 model ...`.

- Halo 2: bottom left, a cross and eight segments sit on the shield plate's
  flat top with one clear row between, from the plate's top-left corner to
  its top-right one.
- Halo 3: top centre, the same under the shield border's bottom edge, as
  wide as the border.
- Both: take damage until the shield breaks and hide. The body must **not**
  come back (stderr says `held a player's body at ...` once). A segment
  goes dim for each eighth lost; the meter is yellow from four segments
  down and pulses red from two; it hides with the rest of the HUD.

If it sits wrong, change the numbers in `h1_convert::health_hud` and bump
`SANDBOX_BUILD_VERSION`.

## What's left

| Item | State | Where |
|---|---|---|
| The hold is invisible: no flicker of the HUD or the recharging effect | needs a game run | `health.rs` |
| The meter's look against the shield plate on both HUDs, fullscreen and split: its seat, cross, segments and colours | needs a game run | `workspace::sandbox_health_meter` |
| Unlit segments show at a quarter of the lit opacity (the shader's unfilled side, as the converted Halo 3 shield's empty bar) | needs a game run | `widget_legacy_meter` |
| A health pack in a real level | none in retail maps; needs a converted map or a Forge-placed type 5 | `eqip` `+0x12c` |
| The Elite's HUD: the meter is `ammo_meter`'s blue beside the Elite's purple shield | open | `hud_kit_core::walk::vitality_colour` |
| The cut-offs (half, a quarter) are the meter's own: Halo 1's `unhi` cut-offs are not read | open | `hud_kit_core::walk` |
| Converted AI bodies regenerating | open: the character vitality block decides; the hold is for players | `health::hold` |
| Network | the hold runs where the sim runs (host); a client predicts retail's rule and is corrected. Not checked | `health.rs` |
| Damage info `+0x38`/`+0xd4` names | likely, from use only | `0xd63de` |
