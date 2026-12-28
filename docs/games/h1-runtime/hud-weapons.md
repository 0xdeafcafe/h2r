# Halo 1 HUD: weapon HUDs

Status: Built. Panels, meters, counts, warnings, zoom labels, scope mask, blur and colour filters convert; the scope's in-game look is not verified.
Code: `crates/games/h1-objects/src/h1hud.rs` (`weapon_entries`, `weapon_widget`, `weapon_number`, `h1hud::scope`), `crates/games/h1-objects/src/h1hud/weapon.rs` (hand layouts), `crates/games/h1-objects/src/convert.rs` (`Converter::weapon_hud`), `crates/games/h1-runtime/src/h1_hud_text/weapon.rs` (inputs, warnings and reticles), `crates/games/h1-runtime/src/h1_scope_zoom.rs` (scope filters).
Tests: `crates/games/h1-objects/tests/hud_layout_disc.rs`, `h1hud` unit tests.
Switch: feature `h1-scope-zoom` ([switches.md](../../runtime/switches.md)).

Weapon HUD conversion, split from [hud.md](hud.md), which holds the unit HUD, placement rules, colours and the HUD swap. Labels as there: **E** Halo 1's XBE address unless marked, **V** checked on the owner's discs.

| Section | What |
|---|---|
| [Weapon HUDs](#weapon-huds) | `wphi` to `nhdt`, held and stowed weapons, elements |
| [Overlay elements](#overlay-elements-the-ammunition-type-icon) | the ammunition type icon |
| [Warnings](#warnings) | reload, ammo, battery, grenade |
| [Zoom level](#zoom-level) | "2x" and "10x" |
| [Scope mask](#scope-mask) | mask, blur, colour filters |
| [Counts](#the-ammunition-and-battery-counts) | digits, sniper range |

## Weapon HUDs

`h1hud::weapon_entries` reads a weapon's `wphi` and its children (the child first, as Halo 1 draws it: E `0x000dbded`; V: the assault rifle's `wphi` to `ui\hud\master rounds` to `ui\hud\master`). `Converter::weapon_hud` writes one `nhdt` per `wphi`, `<wphi name>_h1_weapon_hud`; a vehicle weapon's is `<wphi name>_seat_h1_weapon_hud`, its widgets shown in Halo 2's vehicle pass too (`h1hud::seated_state`, [vehicle weapons](../h1/objects/objects-build-weapons.md#vehicle-weapons-built)). The rebuilt weapon (`convert_arsenal`) names it at `weap +0x2b0`; the Halo 2 counterpart becomes the Halo 2 side of the weapon's HUD pair. A chain with no element (V: the multiplayer flamethrower) becomes an `nhdt` with no widget. A failed element stops conversion with the map and source interface in the error.

### Held and stowed weapons

Halo 2 calls a weapon's `nhdt` for the primary, off-hand and stowed weapons, looking each up separately (Halo 2 `0x00139ca0`, `0x00139d00`, `0x00139dba`) and setting word C to `0x01`, `0x02` or `0x04` for their passes (`0x0013a1d8`). The widget gate (`0x0013ac87`) accepts a match on **any** show word. Retail panels hide on `0x06`; the stowed weapon's `backpack` widget shows on `0x04`.

Halo 2 reads the right and left inventory slots at unit `+0x212` and `+0x213`. With two occupied hands it sets HUD byte `+0x31` (word A `0x20`), with one it sets `+0x30` (word A `0x10`). See `0xcb45d`..`0xcb4a0`, `0x139a07` and `hud_kit_core::walk::state_words`. The two walks use different weapon records even when both objects have the same definition.

| Hand | HUD record | Hide C | Layout in HUD pixels |
|---|---|---|---|
| Right | `+0x88` | `0x06` | Source ammo panel and warning position |
| Left | `+0xc0` | `0x05` | Second panel 48 pixels inward vertically, warnings 24 pixels below the originals |

`h1hud::weapon::Interface` uses the same bitmaps, shaders, digits, meter ramps and screen selectors for both layouts. The additional widgets show only on word A `0x20`. The hide masks exclude the opposite hand and the backpack. Hidden elements, seat HUDs, zoom graphics, sniper readouts and the unit's grenade warning stay single.

A single weapon draws its complete aim sprite. In dual wield, each weapon supplies its own half of the reticle at the same aim point. The bitmap special type at `+0x60` selects the left (`0x400`) or right (`0x401`) half. `h1_hud_text::weapon::select_sprite` splits the selected sprite's horizontal texture bounds after target acquisition, or the whole image for a direct overlay. Registration X of 1 on the left and 0 on the right keeps both inner edges at the authored centre through scaling and split screen.

The aim crosshair and the zoomed reticle (`h1_crosshair`, `h1_scope`) turn red on an aim target: the build gives them HUD input 4 `0x12` (autoaimed) and, but for the dual halves, special `0x0803`, and the walk draws them in `#f60606` over Halo 1's colour while the input is 1 (`workspace::sandbox_reticle`, [native-hud-overlay.md](../../engine/native-render/ui/native-hud-overlay.md#target-reticles)).

### Elements

Halo 1's `wphi` layout (E `0x000db5d0`..): child `+0x00`, anchor `+0x3c`, static elements `+0x60` (`0xb4` each), meters `+0x6c` (`0xb4`), numbers `+0x78` (`0xa0`), crosshairs `+0x84` (`0x68`, overlays `+0x34`, `0x6c`), overlay elements `+0x90`. An entry's head: weapon state `+0`, flags `+2` (bit 0 not drawn), screen type `+4`; the element at `+0x24`. See `h1hud::wphi`.

| Halo 1 | Widget |
|---|---|
| static element | static at the `wphi`'s anchor, offset turned to screen directions, corner registration |
| meter states 0 to 5 | native legacy meter with the source minimum, multiplier and bias |
| reserve, loaded rounds, battery percentage | number text with authored padding and screen selector |
| counts in magazines | signed whole division by the first magazine's capacity |
| secondary reserve, loaded, heat | number input from the matching magazine or heat byte |
| sniper range and elevation | signed fixed-precision number texts while the target is fully acquired |
| aim and zoom crosshairs | centred sprite or direct image, gated by source zoom flags |
| warning crosshairs | centred sprite with the owner's thresholds, source flash colours and clock |
| ammunition type icon | source overlay bitmap at its authored anchor |
| held weapon picture | a separate 34 × 12 `h1_weapon_picture` slot for each hand, filled from the weapon model through [weapon icons](../../dev/cross-game-data.md#weapon-icons) even on an empty HUD chain |

A hidden source entry or transparent static keeps its widget with empty show words. Screen selectors 1 and 2 select single-player and split views by local player count. The vehicle draw uses pass 4, whose weapon snapshot is at HUD `+0x50` and whose slot bits are zero (Halo 2 `0x13a069`, `0x13a1d8`).

Meter values (H1 `0xdbc4e`): reserve, loaded rounds, heat, remaining battery and the second magazine's two counts. The meter reads the low byte of the selected value, applies the multiplier and bias, and bounds it by the authored minimum and 255 (H1 `0xe213a`..`0xe21c7`); four sniper rounds give 241/255. Halo 2 walks the two magazine records at a 16-byte stride (`0x100603`, `0x10064a`) and the draw adapter feeds the legacy-meter shader at `0x13ad48`.

### Overlay elements: the ammunition type icon

Halo 1 draws a `wphi`'s overlay elements (`+0x90`, `0x68` each) after its numbers (E `0x000dc031`..`0x000dc0b1`). Each has an entry head, a bitmap at `+0x24` and its overlays (block `+0x34`, `0x88` each; `h1hud::wphi::element_overlay`): offset `+0`, scale `+4`, colour `+0x24`, frame rate `+0x44`, sequence `+0x48`, the conditions it shows on `+0x4a`, flags `+0x4c` (bit 0 flashes, bit 1 not drawn).

Conditions (`h1hud::overlay_shown`) are a mask tested against one the weapon draw builds per state (E `0x000db917`..`0x000db9d6`): 1 below the state's threshold with no reload, 2 the value is 0, 4 a reload under way, 8 none of those, `0x10` always. On Blood Gulch (V) the only overlays are `ui\hud\master rounds` (full and split screen; sequence 0 at (53, 4), shown always) and `ui\hud\master plasma` (sequence 4 at (51, 2), shown always, flashing).

The converter draws an overlay shown always as a static (`h1_weapon_overlay`), the icon right of the count. Flashing is not carried. Overlays shown on a condition or animated are refused (`Skip::OverlayCondition`, `Skip::Animated`); none is on the disc (V: `no_overlay_on_the_disc_is_shown_on_a_condition`).

### Warnings

Warning crosshairs (types 2 and up, `h1hud::crosshair_type`) sit on `hud_reticle_warnings`, a sheet of words. Each is active on its own test of the weapon state (E `0x000da70a`, table `0x000daa18`) against the low thresholds of the weapon's own `wphi` (`+0x14` reserve, `+0x16` loaded, `+0x18` heat, `+0x1a` battery; `0x000da67b` reads the `wphi` called with, not the child). All seven are converted (V, every `wphi` on every map):

| Type | Active when (E) | Sprite (V) | Where |
|---|---|---|---|
| 3 | reserve left, loaded at or below `+0x16` (`0x000da7ab`) | "Reload" | `master rounds` |
| 6 | battery below 1, percent at or below `+0x1a` (`0x000da814`) | "Low battery" | plasma pistol, rifle |
| 7 | a reload under way (state `+0x0c`, `0x000da7a1`) | arrows | Banshee, Scorpion guns |
| 8 | trigger held, nothing loaded or in reserve (`0x000da874`) | "No ammo" (`empty`: "No weapon") | `master rounds` |
| 9 | no grenades, grenade action idle, throw pressed (`0x000da889`) | "No grenades" | `master` |
| 10 | nothing in reserve, loaded at or below `+0x16` (`0x000da8e7`) | "Low ammo" | `master rounds` |
| 18 | battery spent, trigger held (`0x000da855`) | "Battery depleted" | `master plasma` |

The game samples both held weapons, the vehicle weapon and the local unit on simulation ticks (`h1_hud_text::weapon`). For type 9, H1 checks the idle action byte at unit `+0x23d` (`0xda8bb`). Halo 2 keeps it at action block `+0x0c`. The biped supplies the signed block displacement at `+0x346` (`0xe775b`, `0xe78d4`, `0xe78e9`).

Each local user has independent clocks for the right hand, left hand and vehicle, started as H1 does at `0xda9d4`. The right and left triggers read unit control bits 16 and 17 respectively (Halo 2 `0x1867d3`). A change of weapon object clears just that slot's clocks. The draw matches the walk's object handle to its user's clocks.

Most warnings draw while their predicate holds; the empty-trigger and failed-throw branches keep their clock through the authored display window after release (`0xdb052`). The flash record carries both colours, period, delay, count, flags and on-time (retail periods include 3 seconds for ammunition, 4.05 for low battery, 1 for vehicle arrows); the arrows also advance their sequence from the clock (`0xdb094`).

A converted warning stores the owning interface's four signed thresholds and the original 24-byte flash record in the inactive rotation-data slot of its bitmap effect. The native walk passes each widget's user and weapon record to the gate, sprite and tint adapters. Switching HUDs returns the native widgets to the normal paths. Halo 2 supplies weapon state in `0x13afa9`.

The thresholds word (`00 0b 01 00` at the widget's `+0x18`) is left out of the inferred schema (`tags::schema::infer::ENGINE_DATA`), or the from-scratch map build would type it as a raw-resource pointer and write a copy's offset there. A live gate test that writes thresholds with `edit.set` after the build cannot see a wrong word in the built map ([notes/hud.md](notes/hud.md), "The reload warning's thresholds").

### Zoom level

Halo 1 draws the zoom-level readout (crosshair type 1) as one overlay whose sprite the zoom level picks. The type's value is the unit's zoom level plus 2 (E `0x000da775`, level from `0x000f8c80`, 1 unzoomed), less one (`0x000da9e5`). An overlay with flag bit 2 draws only while that is above 0 (`0x000dae69`) and takes sprite value less one (`0x000daf55`): sprite 0 at level 0, sprite 1 at level 1. V: the sniper rifle's is `ui\hud\bitmaps\sniper\hud_reticles_scope` sequence 1, "2x" then "10x".

A Halo 2 widget draws its sequence's first sprite, and its state words tell zoom levels apart (word A `0x40` unzoomed, `0x80` level 0, `0x100` level 1; Halo 2 `0x0013a0df`..`0x0013a127`, unit `+0x3c`). The converter writes a widget per authored level sprite, each with a single selectable frame, so target acquisition cannot switch the label. Without flag bit 2, frame zero is the unzoomed label; bit 6 hides an overlay at both levels; bit 1 selects the source image directly (H1 `0xdaeb2`, `0xdb12b`), as a one-image native sequence.

States follow Halo 2's own sniper "5x" and "10x" (V: `ui\hud\sniper_rifle`): show word A `0x90`, hide `0x140`; show `0x110`, hide `0xc0`; shown on word C `0x01`, hidden on `0x06` (`ZOOM_LEVEL_STATES`). Widgets use Halo 1's sprite placement. The converter keeps the zoom levels of the pistol and sniper rifle; unscoped weapons have zero levels and suppress Halo 2's binocular fallback ([Weapon zoom](../h1/objects/objects-build-weapons.md#weapon-zoom)).

### Scope mask

The scope lines and zoom labels come from the converted crosshairs; the surrounding mask is a separate screen effect. Halo 1 reads the first screen effect in the weapon's `wphi +0xac` before drawing the weapon HUD (E `0x000d6b37`, `0x000d6e33`). The effect is `0xb8` bytes: flag 0 at `+0x04` gates the mask on zoom, and the references at `+0x18` and `+0x28` select the first image of the full- and split-screen bitmap (E `0x000d6b85`..`0x000d6bb2`). 

The pistol and rocket launcher share the pistol art; the sniper has its own (V, Blood Gulch). The mask's luminance is the dark surround, transparent opening and brighter edge (V).

`h1hud::scope` converts those images into one `bitm` with a sequence per mode. The rebuilt `nhdt` puts the effect at `+0x20`. 

Halo 2 gates it before the weapon widgets (Halo 2 `0x0013a57d`..`0x0013a5d8`) and selects the sequence and `egor` by mode (`0x0022b8e2`). The new `egor`, `shad`, `stem` and `spas` use the layer-15 screen-effect draw, which samples the HUD's engine texture 16 (`0x0022bb20`, `0x0022bb9f`, `0x00019817`) and blends black into the view by the mask's luminance. UVs come from the position normalised inside the current viewport (`0x0002d5e0`), so each view gets the whole mask.

#### Zoom blur and colour filters

The same effect has a zoom gate and two angle/radius pairs at `+0x40`. The draw interpolates by the rendered camera's FOV, clamps to the endpoints and skips blur in split screen (E `0x000d6bd2`..`0x000d6c63`); the pistol, rocket launcher and sniper specify the curve (V). The converted full-screen effect copies the view to target 1, runs Halo 2's screen convolution (`0x0002da96` to `0x000211a0`) with the interpolated spread, and blends it by mask alpha before the luminance overlay. It uses Halo 2's four-tap kernel with two steps at half resolution; Halo 1 used radially spaced taps (E `0x0006bacc`..`0x0006bc36`).

Desaturation (`+0x6c`) and tint (`+0x8c`) have independent zoom and night-vision gates and strengths. The colour pass averages the scene's RGB for desaturation and uses that luminance for the additive or blended tint; each filter can limit its coverage by the mask's luminance (E `0x000d6c6e`..`0x000d6e23`, `0x0006cb9d`..`0x0006cde8`). The sniper uses both, with green additive tint (V). The four Halo 1 script channels start at 1 (E `0x000805bf`, `0x0011a8fe`) and the retail maps leave them there, so the draw uses those values.

`h1-scope-zoom` reads the profile on converted HUD effect draws (`0x0022bbbb`) and supplies the view's blur radius and the two colour strengths as the call's values; the native post plans the blur from the radius ([native-post.md](../../engine/native-render/post/native-post.md#the-halo-1-scope)). The flashlight button toggles night vision on supported scopes; the unit-light update at `0x000c50a0` advances its fade with simulation time at Halo 1's rise and fall rates (`0x00045c6c`, `0x00045cae`). State follows the local unit and resets at game activation.

Synthetic tests cover the gates, FOV curve, per-view inputs, fade and pixel combiner; the ignored disc test `scope_masks_use_the_hud_screen_effect_in_each_view` resolves the rebuilt shader passes and checks the masks and zoom profiles.

### The sniper rifle's angle ticks

The sniper's `wphi` has two statics on `angle_ticks_black` at (92, 85) and (445, 85). Halo 1 draws statics whatever the zoom (E `0x000dbe4d`..`0x000dbead`), but the bitmap is black with alpha 0 in every texel (V), so under blend mode 7 it adds nothing. The converted widgets show nothing either; no zoom gate is needed.

### The ammunition and battery counts

`h1hud::weapon_entries` reads the weapon numbers (`wphi +0x78`, `0xa0` each; E `0x000dbf1e`..`0x000dc0f0`, number draw `0x000e1a60`) and `Converter::rebuild_weapon_hud` draws each whole number (`h1hud::digits_drawable`) as the grenade count is ([hud.md](hud.md), "The count"): one digit widget per cell (`h1hud::digit_widgets`, named `h1_weapon_digit`) on Halo 1's `hud#` digits bitmap, so the counts keep Halo 1's slanted digits, each cell where Halo 1's number draw puts it, the scale the number's. A number with fraction digits or a glyph cell (the sniper range and elevation below) stays a Halo 2 number text (`h1hud::weapon_number`, [hud.md](hud.md), "Numbers left as Halo 2 text"). The number element: offset `+0x24` (anchor the `wphi`'s), colour `+0x48`, digits `+0x68`, flags `+0x69`, fraction digits `+0x6a`; entry `+0x78` bit 0 divides by the magazine size (`0x000dbf5f`, `0x000dc0de`).

| Halo 1 state (E `0x000dbc4e`..`0x000dbc99`) | Value | Halo 2 input |
|---|---|---|
| 0 | magazine `+6`, reserve | `0x33` = `[ecx+8]`, magazine `+0x22a` (V: retail counts read it) |
| 1 | magazine `+8`, loaded | `0x30` = `[ecx+6]`, magazine `+0x22c` |
| 3 | `(1 - age) * 100`, battery percent | `0x32` = `100 - [ecx+0x10] * 100` |

The order matches by field order (inferred). A converted reserve count reads the hand's own magazine in the frame's object table via the weapon handle at record `+0`, as H1 does (`0xbe3c5`). Loaded rounds, battery age and heat come from that hand's record at `+6`, `+0x10` and `+0x14`.

On Blood Gulch (V) full-screen counts are one per weapon: reserve, three digits at (29, 3) on the ballistic weapons and needler; battery, three digits at (26, 3), on the plasma weapons. Rounds loaded and reserve in magazines are split-screen only. The scale field is 0: the number draw reads its scale from its eighth argument (E `0x000e1b3d`), and not above 0 is 1.0 (`0x000e1b58`), so they are not refused as scaled.

Leading zeros are Halo 1's: flag bit `0x01` draws every cell (E `0x000e1f5d`..`0x000e1f6f`), the digit widget's pad bit; 60 rounds in a three-cell padded field reads `060`.

The two sniper values need a valid target with acquisition strength exactly 1. H1 measures observer-to-target distance and signed vertical separation, multiplies by 3.048, and sets both to an invalid float when acquisition fails (`0xdbd15`..`0xdbde6`). The converted readouts measure from the local user's sight point to the target's world origin: standing or crouching height on foot, the vehicle origin or active seat marker when seated (H1 `0x3e480`, Halo 2 `0xcafc0`, `0x1d8f50`); attached targets inherit their parent node transform (H1 `0x8ba10`, Halo 2 `0xba160`). Digit and fraction counts come from the source, spacing from `hud# +0x14` (6 pixels on all 23 maps).

### Statics of colour 0

Halo 1's element draw (E `0x000e1320`) sets blend mode 7 and writes the element's colour into each vertex's diffuse. Mode 7 (tables `0x0007f4e0`: `0x001e9c0c`, `0x001e9c30`, `0x001e9c54`; V) is ONE, ONE_MINUS_SRC_ALPHA, ADD, premultiplied, so an element of colour `0x00000000` adds nothing: Halo 1 does not draw it. 

Each ballistic weapon on Blood Gulch has one (`hud_ammo_alphas`), which would draw opaque. `h1hud::static_alpha` gives such a weapon static empty show words; unit and grenade statics of that colour are omitted. 

A colour with alpha 0 but some RGB adds the sprite's colour in Halo 1; Halo 2's `widget_gradient_flash` blends by alpha only, so it is drawn at full alpha. Any other alpha goes into the sprite as for the unit HUD ([hud.md](hud.md), "Colours: alpha only; the motion sensor"), giving weapon panels their `<bitmap>_alpha_<aa>` copies.

## What's left

| Item | State | Where |
|---|---|---|
| Scope mask, blur, filters and night vision | built; look in game not verified | "Scope mask" |
| Zoom-label widgets | draw not checked in a game run | "Zoom level" |
| Overlays shown on a condition or animated | refused; none on the disc | "Overlay elements" |
| Overlay and static flashing | not carried | "Overlay elements" |
| Backpack icon for the stowed weapon | none, only held weapons draw panels | "Held and stowed weapons" |
