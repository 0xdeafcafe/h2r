# Health: Halo 1's model on Halo 2's engine

Status: **Built.** The hooks and the switch are confirmed in a game run; the
meter's placement is not.
Code: `crates/extensions/game-core/src/health.rs` (feature `h1-health`), `crates/tools/workspace/src/sandbox_health.rs` (the meter in a build), `crates/games/h1-convert/src/health_hud.rs` (its numbers), `crates/games/h1-objects/src/health_hud.rs` (the converter's copy). Tests: `crates/extensions/game-core/src/health/tests.rs`, `crates/apps/boot/tests/health_xbe.rs`.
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
| Meter | a widget in the converted player's Halo 2 HUD, drawn by retail code |

Labels: **confirmed** is read from the retail XBE with `h2 disasm` and
asserted by `health_xbe.rs` (ignored; needs `H2_XBE`); **likely** is strong
evidence without every path read; **D** is read from `shared.map`, not kept.
The converted player shows Halo 1's own HUD by default ([hud.md](hud.md));
the strip below supplies body health for `health: halo1` with either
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
bitmap `shield_meter`, shader `shield_test` whose fills map
`hud_input1`/`2` to 0.2156..0.992). Widget 4, `shield_mask`, flashes on input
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

D (bitmaps): `shield_meter` is 128 x 32 fullscreen (sequence 0) and 64 x 32
split (sequence 2); what shows is columns 0..82 and rows 0..24. 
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
- **HUD:** the converted player's HUD draws the meter; nothing on the host does.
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
  already has the widget: a `halo1` build leaves it, any other build removes it.
- A HUD that draws body health on input 17 keeps its own meter. Otherwise
  the build looks for the special type 5 shield first, then an ordinary
  `ammo_meter` on input 16 (the converted Halo 3 shield). A shield-driven
  mask alone gives no meter placement and the build reports an error.
- The build appends two bitmap widgets made from the shield meter's (same
  state flags, anchor, flags; special type 0 so the shield code of `0x22aff1`
  doesn't run; no effects), the backing first and the fill over it:

  | Widget | Input | Shader | Bitmap |
  |---|---|---|---|
  | backing | 0 | `ui\hud\shaders\widget_gradient_flash` (the plain shader the masterchief grenade and motion tracker backgrounds draw through) | `<shield bitmap>_h1_health_backing` |
  | fill | **17** (body) | `ui\hud\shaders\ammo_meter` (template `widget_legacy_meter`: fills where the bitmap's blue is below `hud_input1`, so from the left as the body goes 0..1; fixed colours) | `<shield bitmap>_h1_health_fill` |

- **The strip spans the visible shield band.** The build
  (`workspace::sandbox_health_strip`) reads the shield bitmap's image for
  each distinct sequence the shield widget draws (fullscreen, and split
  screen's), takes the band of texels whose alpha is at least
  `BAND_ALPHA` (`0x80`), squashes the band's alpha to `METER_HEIGHT` = 6
  rows (each row the mean of the source rows it covers), and writes two new
  `bitm` tags, one linear `ARGB8888` image and one sequence per distinct
  shield sequence (`tags::rgba_bitmap::argb8888_linear`, the `bitmap`
  builder's encoder):

  | Bitmap | Texel |
  |---|---|
  | fill | alpha the silhouette; blue the ramp, 0 at the left column rising by one step per column to `RAMP_MAX` = 254 at the right (below 255, so the right column fills at full health whether the shader's test is strict or not); red and green 0, since the shader adds a texel's green to its alpha on the filled side |
  | backing | white, alpha the silhouette times `BACKING_ALPHA` / 255 (64) |

  The strip is as wide as the band and carries the shield's cut corners at
  its ends. At 640 x 480 fullscreen the band is x 47..129.
- **Placement.** The widget's offset puts the strip's left edge on the
  band's and its bottom `GAP` = 2 HUD pixels above the band's top row, for the
  shield widget's registration (`sandbox_health_strip::place`): the offset
  moves by `registration * (strip size - bitmap size) + band origin`. The
  converted Halo 3 HUD keeps the meter's top-centre registration, so the strip
  is centred on its band. The special shield's registration is the top left.
- Sequences: the strip bitmaps' sequence `n` is the `n`th distinct shield
  sequence in the order fullscreen, half, quarter; the widget's three
  sequence fields point at it.
- The two bitmaps are the build's own tags: `SandboxSource` serves them and
  their pixels (`strip_bitmaps`, `strip_pixels`), they carry no low-detail
  picture, and the shield bitmap's tag is read, never changed.

**Why it hides with the shield.** Both are widgets of the same `nhdt`, drawn by
the same `0x13a532` pass after HUD_SHOWN said yes, with the shield meter's
state flags, so gate `0x13ac87` answers the same for all three. Menus, pause,
cinematics, Blind and death hide it, and it scales with split screen and the
safe area. No hook is involved.

**Where it exists.** In every build whose sandbox has `health: halo1`, with
whatever player unit the sandbox names. A `health: halo2` build has none, a
retail map under `H2_HEALTH_MODEL=halo1` has no meter. A `halo1` build whose
store lacks the shield meter's bitmap, the `ammo_meter` shader or the
`widget_gradient_flash` shader, whose shield bitmap has no visible band or
whose player `nhdt` has no shield meter, fails naming the tag (nothing
falls back). The converter's own copy, for the converted cyborg, still
skips the meter with `HUD: no health meter: ...` in the biped's report.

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
- `cargo xtask test -p workspace sandbox_health` (invented shield image): a
  Halo 2 biped under `halo1` health gets the backing and the fill (input 17,
  2 pixels above the band), the strip is as wide as the band in both
  sequences, the ramp rises monotonically, the alpha follows the shield's cut
  corners, the Halo 3 top-centre registration is kept, a Halo 1 biped under
  `halo2` health loses both, a HUD no player unit names is left alone, a
  store lacking a tag the meter needs fails naming it, and add and remove
  are idempotent.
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

To check in a run: play a converted Halo 1 map; stderr shows
`health: game start: Halo 1 model ...`; bottom left a thin strip, as wide as
the shield band and with its cut corners, sits 2 pixels above the shield bar
with a dim backing behind its empty part; take damage until the shield breaks, hide, and
the strip and body must **not** come back (stderr says `held a player's body
at ...` once); the strip hides with the rest of the HUD. If it sits wrong,
change `health_hud::GAP` or the numbers in `health_hud` and bump `SANDBOX_BUILD_VERSION`.

## What's left

| Item | State | Where |
|---|---|---|
| The hold is invisible: no flicker of the HUD or the recharging effect | needs a game run | `health.rs` |
| The strip's look against the shield meter in fullscreen and split: its span, corners, backing and fill | needs a game run | `workspace::sandbox_health_strip` |
| Whether `ammo_meter` shows the unfilled side (the backing is drawn either way) | needs a game run | `widget_legacy_meter` |
| A health pack in a real level | none in retail maps; needs a converted map or a Forge-placed type 5 | `eqip` `+0x12c` |
| Strip turns red when low, as Halo 1's did | open: the shader's colours are fixed | `widget_legacy_meter` |
| Converted AI bodies regenerating | open: the character vitality block decides; the hold is for players | `health::hold` |
| Network | the hold runs where the sim runs (host); a client predicts retail's rule and is corrected. Not checked | `health.rs` |
| Damage info `+0x38`/`+0xd4` names | likely, from use only | `0xd63de` |
