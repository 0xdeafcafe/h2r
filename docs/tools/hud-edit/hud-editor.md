# The HUD editor

Status: Built. Code: `crates/tools/hud-edit/src`, the HUD tool in `crates/apps/studio/src`. Tests: in-source unit tests.
Switch: none.

The editor's **HUD** tool shows a map's HUDs (`nhdt` tags) as the game
places them on a 640 by 480 screen, at a state you pick (shield, health,
grenades, ammunition, zoom, split screen), and edits their widgets: drag
one to move it, change its anchor, offset, registration, sequence,
bitmap, shader, inputs or state flags, and save the map as a new `.map`
that differs from the source only in the edited bytes. It flags art that
partly covers other art, art off the screen, and text that spills out of
the art it sits on, which is how the layout bugs of converted Halo 1 HUDs
show (a shield bar over the health bar, a grenade count outside its box).

To use it, read the guide's page: [HUD and menus](../../../crates/apps/studio/assets/guide/hud.md).
This page is the developer's view: where the logic lives, what each
placement rule rests on, and what is not modelled.

Labels, as elsewhere: **E** engine code in the retail `default.xbe`
(read with `h2 disasm`), **V** seen on the owner's disc or in a frame of
the game, **D** assumed here.

## Code

Studio opens HUD maps through the scenario tool's source resolver. A loose
inspection map or generated package keeps its local data and save path,
with shared caches supplied by the open source or the configured Halo 2
fallback. HUD sessions look for fonts beside the local map first, then in
the shared-cache source's fonts folder or disc image.
Opening a Halo 2 disc or shared-map folder retains it as the fallback when
a loose derived map replaces the visible source, including the startup
`--disc` followed by `source.open` flow.

- `crates/tools/hud-edit` (no UI):
  - `layout`: the `nhdt` root (`+0x08` bitmap widgets, `0x64` each;
    `+0x10` text widgets, `0x54` each; E `0x13a532`) and every widget
    field with the address that reads it; the field tables
    (`BITMAP_FIELDS`, `TEXT_FIELDS`) that edits by key use (`HudSession::set`)
    and the definition `tag-defs-data/defs/nhdt.txt` agrees with.
  - `place`: the placement maths and `RULES`, each with its proof.
  - `state`: `HudState` (what the HUD is drawn at), the inputs it gives
    (`HudState::input`), and the engine's widget gate (`shown`).
  - `model`: `list` (every `nhdt`, with the bipeds, vehicles, weapons and
    globals that name it) and `read` (a HUD's widgets as their bytes at
    their metadata addresses).
  - `material` reads the map's shader library once per art cache, resolves
    the [game's HUD materials](../../engine/native-render/ui/native-hud-overlay.md#the-material-in-rust)
    and samples their constants for the state shown. The CPU interpreter
    runs the pixel program once per distinct texel in a pass. The pass
    applies the material's alpha tests, blend and colour write mask.
  - `render`: the preview canvas from the map's bitmaps (`tags` decode,
    `assets::decode_image`) and the disc's fonts (`font`: `Fonts`, by
    table line, found with `find` in a disc image or a folder, read through a
    call with `from_files`, or taken with `served` as a running game
    serves them), and where each
    widget landed (`Placed`: point, rectangle, shown, covered pixels).
    `draw_answered` takes `Answers` in place of a widget's gate, fill,
    text, colour, turn, a bitmap's look (`Look`: alpha scaled,
    greyed) and the part of its sprite drawn (`crop`,
    `Sprite::cropped`), as a hook would give them; `sprite_at` is where
    a widget's sprite is in its bitmap. The HUD kit's
    preview draws its widgets that way ([hud-kit.md](../hud-kit/hud-kit.md)).
  - `shapes`: the preview at 4:3, 16:9 and 21:9 in each split screen, side
    by side (`Sheet`; [Every shape](#every-shape)).
  - `overlay`: the same walk as ordered overlay items
    (`frame_scene::overlay`), for the native renderer's overlay stage
    ([retire-d3d.md](../../graphics/retire-d3d.md#what-replaces-each-subsystem)):
    `draw_list` adds a quad over each bitmap widget's image and a text run
    of each text widget's glyphs (`Fonts::layout`), and says why a widget
    has none. Its `Shading` is the preview's (a plain sprite on the fixed
    texture combiner, text in a stand-in colour) or the engine's (every
    bitmap widget by its shader, text in the colour its shader's capture
    gives, `Answers::shader_colour`, from the string the game resolved,
    `Answers::text`); each listed widget says why it is not what the engine draws
    (`Inexact`), and `first_inexact` gives the first, which is how the
    game decides whether the overlay draws a HUD
    ([native-post-hud.md](../../engine/native-render/post/native-post-hud.md#the-hud-on-the-overlay)).
    `state::shown_as_engine` is the gate from the words and record the
    engine passes it.
  - `checks`: the findings.
  - `session`: `HudSession`: the open map, edits by field key, by offset
    (`move_to`) or by address and bytes (`write`, for the field panel),
    undo and redo (a drag is one step), and `save_as` through
    `map::writer::MapEditor`. `open_with` takes the fonts, and
    `forget_read` lets go of what was made of a map whose bytes had not
    all come.
  - `fixture` (feature `fixture`): an invented map for tests, built with
    `map::build` (its bitmap through `h1bitmaps`).
- `crates/apps/studio`: `ui/screens/hud/`
  ([HUD and menus](../../apps/studio/design/hud-ui.md)), which draws a HUD of the
  open level or of a map looked in. Its edits are the tag document's, and
  `app/hud_doc.rs` has the session follow that (`App::hud_follow`,
  `HudSession::adopt`). `app/hud.rs` (`HudTool`) has the session, the
  state, the selection, the picture and findings, and the `Hud*` actions.
  For a map nothing else has open it also has the edits, their history and
  the save (`HudTool::own`, `app/hud_own.rs`, native only); the page then
  has that map to itself.

## Placement

A widget's point is its anchor's point plus the offset of the screen
mode; the art is placed so its registration point lands on that point.

| Rule | Proof |
| --- | --- |
| The anchor point is a corner of the view's HUD frame, the render camera's `+0x38` rectangle (`0x4b9dd8`, i16 top, left, bottom, right): 0 top right, 1 top left, 2 bottom left, 3 bottom right, 4 the frame's centre (integer midpoints) | E `0x1396c7` (`0x139908`, `0x1398f4`, `0x1398eb`, `0x1398e2`, `0x13978a`) |
| Anchor 4: with a live player view the centre's y is the projected aim point (`0x16f3a0`, `0x142570`); the preview uses the frame's centre | E `0x139799`..`0x1398bc` |
| Anchors above 4 go another way (a projected point, not read); the preview draws them at the centre and says so | E `0x1396f4` |
| Fullscreen at 640 x 480 the frame's bottom-left corner is (48, 444) | V a frame of a10 (motion tracker rim x 47..129, y 360..442), the health strip's tests in `h1_objects::health_hud` |
| The frame is the screen inset 7.5% on each side, (48, 36) to (592, 444) | D (symmetric with the corner seen) |
| Split-screen frames: the top half or top-left quarter, inset 7.5% | D |
| Bitmap: point = anchor + offset (`+0x34`, `+0x38`, `+0x3c` by mode); the sprite spans `point - reg * size` to `point + (1 - reg) * size`, `reg` the registration (`+0x40`, `+0x48`, `+0x50`, fractions) | E `0x22aff1`, `0x22b128`..`0x22b179`, `0x22b1eb`..`0x22b234` |
| Sprite: the mode's sequence (`+0x30`..`+0x32`); with sprites, the first sprite's bounds in its image; without, the sequence's first image whole; a bitmap with no sequences, image 0 | E `0x22ae21`, `0x22ae94`..`0x22af3c` |
| Some sequences draw their second image (`0x22acb4`); the preview draws the first | D (condition not read) |
| Sprites are 1:1 in HUD pixels at 640 x 480 fullscreen | V a10 (the tracker's 83 x 83) |
| Text: point = anchor + offset (`+0x40`, `+0x44`, `+0x48`); justification `+0x2c` 0 starts at it, 1 centres on it, 2 ends at it; the text's top is the point | E `0x22aa16`, `0x22ab17`..`0x22ac64` |
| Text font: the mode's byte `+0x30`..`+0x32`, 0 engine font 6, 1 engine font 8 (a `font_table.txt` line), anything else no text | E `0x22a85b`, `0x22a98e`..`0x22a9b6` |
| Text: no shader or no string, no draw | E `0x22aa26`, `0x22aa2f` |
| The first effect (`+0x58`, text `+0x4c`) translates widgets and scales bitmaps about their registration. The canvas and overlay share `hud-edit/src/effects.rs` | E `0x22bcaf`, `0x13b390`, `0x13bb40` |
| Bitmap flags `+0x1e` bits 0 and 1 mirror the texture | E `0x22b29c` (docs/games/h1-runtime/health.md) |
| Shield meter (special type 5) uses the shield level for both inputs at rest, with the player palette on the first layer. At zero only its separate frame remains | `hud_kit_core::walk::bitmap_widget`, `shield_layer_colours` |

The **state gate** (E `0x13ac87`, from `0x13a532`): the 20 state bytes
at `+0x08` hold four show words (A, B, C, D) and four hide words; the
widget is drawn when one show word meets the matching state word and no
hide word does. Bytes `+0x18..+0x1a` are thresholds the engine turns into
word C's bits `0x08`, `0x10`, `0x20` from the weapon's state
(`0x13ac8f`..). The preview applies these thresholds to weapon HUDs.
Studio starts with **As the game** on (`HudState::playing`). Word A
starts at `0x1801`, with the shield and working tracker enabled.
The selected grenade adds `0x04` for frag, `0x08` for plasma or `0x02`
when all four slots are empty. Spike and firebomb selection add `0x4000` and
`0x8000` respectively when the selected count is positive. The weapon pass
and timer gates follow their supplied inputs. Unzoomed adds `0x40`, zoomed `0x80` unless the
second level (`0x100`) is set. Binoculars have their own bit (`0x400`).
Hidden widgets keep their placements for selection in the list. Switching
the gate off bypasses the state flags, as in `HudState::default`.

**Inputs** (E `0x13ad48`) the state sets: 16 shield, 17 body, 20 frag
and 21 plasma grenade counts, `0x28` spikes, `0x29` firebombs, `0x2a` charge,
`0x31` heat, `0x36` rounds loaded over the
magazine, `0x38` battery. The clock starts at zero. The sample values for
`0x30`, `0x32` and `0x33` follow rounds loaded, battery percentage and
reserve rounds. Inputs without a sample are 1 unless typed in. `0x2b`
is the held weapon's zoom magnification in the running game.
A converted weapon widget's first input takes the other three as its own
numbers (`tags::weapon_hud`, `HudState::values`).

**Converted HUDs.** A digit widget (`tags::hud_digit`) draws its place's
digit from its sheet, so the counts of the Halo and Halo 3 HUDs follow the
state. A Halo warning draws while its condition holds against the limits it
carries (`HudState::warns`). "No ammo", "No grenades" and "Battery
depleted" wait for the trigger or a throw in the game. A still has neither,
so they show while there is nothing left. A readout without a target is
hidden.
In the State pane **Says** sets the counts so that one of Reload, Low ammo,
No ammo and No grenades is said, and the others are not
(`HudState::set_said`). A widget the state hides is Hidden in the list and
in Compare (`HudSession::shows`).

The scoreboard uses input 66 to move the two score rows in opposite
directions. Set it to 0 or 1 to check each order. The preview uses the
tag's own scale curves for the emblems and sample values for the scores,
timer and game variant when the game supplies no text. A supplied countdown uses `HudState::clock_text`. Extra shield increases input 16 above one. The preview meter saturates at a full bar.

## Every shape

The game lays a HUD out at 640 by 480 whatever the window is. On a window that
is not 4:3 it draws the art unstretched and moves each piece with the point of
its view it is held to (`canvas_fit::anchor_fit`, called by
`render_bridge::ui_layout::group_fit`). `shapes` calls the same function, so its
sheet has no rule of its own:

| Held to | On a wide window |
|---|---|
| A corner (anchors 0 to 3) | Keeps its distance from that edge of the window, or of the 4:3 box with the setting HUD Position (`graphics.hud_position`) at Centred |
| The middle (4), a mark over the world | Stays in the middle of the window |
| The top's middle, the bottom's middle, the centre | Only a converted widget, by the high byte of its flags (`tags::hud_fit`) |

`HudSession::draw_window` draws a single player's view directly at the
chosen width. It returns the canvas and the placed widgets in the same
coordinates, including when showing the original HUD. Studio uses these
rectangles for selection, dragging, the weapon inset and comparison.
Saved offsets stay relative to the authored anchors.

`Sheet::put` takes the 640 by 480 picture of one shape of the split screen and
puts each pixel where the piece that drew it goes: the top one that covers it,
else the top one it is in the box of. The windows are 480 lines high, so a HUD
pixel is one pixel of the sheet and an offset reads the same in every cell.

## Checks

On the widgets drawn (`checks::check`):

- **off the screen** (warning) checks the full rectangle before clipping.
  **Outside the HUD frame** (note) checks the visible pixels, excluding
  empty font padding and clear sprite edges.
- **art overlaps** (warning): two bitmap widgets share at least four
  opaque pixels (alpha over a quarter) and neither's rectangle holds the
  other's. Nested rectangles are layers by design (a panel over its
  meter, a flash over its bar) and are not flagged;
- **text spills** (warning) when text ink crosses bitmap art and no
  intersecting bitmap contains the text rectangle.
- **texts overlap** (warning).

## The save

`HudSession::save_as` opens the source again and queues one
`MapEditor::patch_metadata` per run of changed bytes in each edited
widget (at the widget's metadata address plus the run's offset), then
writes to a sibling temporary file renamed into place, never over the
source. The output is the source byte for byte but for those runs and
the header checksum (`+0x2d0`). A tag reference's edit changes its datum
only. Nothing grows, so nothing moves.

## The field panel

**Properties** shows the selected widget's fields by its own names, and
the rest of its element with **All its fields**, on the tag's own tab. The
`nhdt` definition `crates/formats/tag-defs-data/defs/nhdt.txt` names them:
anchor (an enum), flags, inputs, the show and hide words of the gate (word
A's known bits named), bitmap and shader references, sequences, offsets and
registrations per screen mode, the special type, and the effects blocks.

A map the page has open for itself keeps one history and one save
(`HudTool::own`): its own `TagDoc` is loaded with the session and only
shows bytes. A field's write comes back as
`Action::HudWrite` and go to `HudSession::write` (address and bytes, which
must fall inside one widget record), and after every change the session's
widget bytes are mirrored into the document (`TagDoc::mirror`, no undo
step). Block changes are refused with a note.

`+0x18..+0x1a` (both widget kinds) are the gate's threshold bytes
(`threshold_battery`, `threshold_loaded`, `threshold_reserve`; E
`0x13ac8f`..`0x13acbd`) and the text widgets' `+0x2c` is the
justification (E `0x22ac0b`). Inference once typed the first as a
raw-resource pointer and the second as its size, so a fresh or
from-scratch map build rewrote the thresholds as a file offset (V: a
converted Blood Gulch's "Reload" widget, `00 0b 01 00` written, `00 da 22
01` built).

The schema leaves that word out
(`tags::schema::infer::ENGINE_DATA`, docs/formats/tags/tag-schema.md step 9)
and the definition types the bytes. The justification is read by
`hud_edit::layout`'s tables. A test
(`the_nhdt_definition_agrees_with_the_layout_tables`) keeps the
definition and the tables together.

## Not modelled

- Rotations, reflected axes, text scaling and effects with unsupported
  inputs. A widget note explains when the preview uses its base placement.
- Changes over time, filtering and materials that need separate textures.
  Text takes its colour from one fully covered glyph texel. When a material
  can't be evaluated the widget notes say why. The preview then shows
  the image itself, an approximate meter fill or light blue text.
- Localized strings. Outside number, player name and scoreboard fields
  the preview shows the string ID's name in angle brackets.
- The motion tracker's blips and the engine's own centre table (see
  docs/games/h1-runtime/hud.md).
- Split-screen frames (D above).
- The second-image choice of `0x22acb4`.

## Tests

- `cargo test -p hud-edit`: the field tables fit their widgets; the
  anchor corners and the retail `ui\hud\masterchief` shield meter and
  tracker rectangles as documented; registration and justification; the
  gate on the retail grenade and scope flags; inputs; over the invented
  map: listing with owners, reading, placement and pixels, meter fill,
  the checks (the stray overlap, a spilling number, off the screen), the
  gate, undo and redo with a drag as one step, and a save that differs
  from the source only in the edited bytes and reads back.
- `H2_DISC=... cargo test -p hud-edit -- --ignored`: Lockout's
  `ui\hud\masterchief` shield meter at x 47..175, y 346..378 and tracker
  at x 47..130, y 360..443, the visible bitmaps and their material colours
  at rest, the empty shield, and every drawn bitmap widget of every HUD on
  the screen.
- `cargo xtask test -p studio hud`: the tool's actions (open, hit testing,
  a drag as one undo step, the dirty marker, the unsaved-edits prompt and
  Save as) and `headless::hud_screen_shots`, which picks a map and a widget
  and drags it on the picture through the test-engine hooks.
