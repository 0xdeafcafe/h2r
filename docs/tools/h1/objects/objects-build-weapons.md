# Halo 1 objects: weapon and model details

Weapon class, model materials, cut-out shaders, change colours, zoom,
ammunition counter, tuning and hit registration. Part of
[objects-build.md](objects-build.md).

| Section | One line |
|---|---|
| [Weapon class and type](#weapon-class-and-type-weap-0x288-0x28c-built) | the graph must hold the weapon or the unit refuses it |
| [Model materials](#model-materials-hlmt-0x58-built) | `hlmt +0x58` maps a hit to a global material |
| [Cut-out model shaders](#cut-out-model-shaders-built) | leaf cards need a bump map whose alpha cuts the depth |
| [Change colours](#change-colours-obje-0xac-built) | player and team colour through four slots |
| [Weapon zoom](#weapon-zoom) | magnification count and range |
| [Ammunition counter](#ammunition-counter-built) | the assault rifle's two digits |
| [Tuning carried over](#tuning-carried-over) | every field written from Halo 1 |
| [Blood Gulch hit registration](#blood-gulch-hit-registration-built) | aim assist, headshots, travel, damage |

### Weapon class and type (`weap +0x288`, `+0x28c`, **Built**)

A unit takes a weapon, picked up or given at spawn, only when its animation
graph holds it. `0x000cd6a0` (from `unit_add_weapon` `0x000cd0c0` at
`0x000cd12e`, and the pickup paths `0x000e8a63`, `0x000ea475`) passes the
weapon's class (`+0x288`) and type (`+0x28c`) string IDs, with mode
`current` (sid `0x101`) or the seat's, to `0x0010fcd0`; that asks
`0x001cc3f0` for action `idle` (sid `0xc`) and refuses the weapon when
there is none (E). Retail: SMG `rifle`/`smg`, magnum `pistol`/`hp`, rocket
launcher `missile`/`rl`, vehicle guns `fixed`/`gun` (V, Coagulation). A
rebuilt weapon with both null cannot be picked up, so never fires.

**Player classes.** Halo 1 stores the type on the weapon (`weap +0x30c`) and
lists it under a standing class in the cyborg graph; the converted weapon
and graph use that class.

| Class/type | Weapons |
|---|---|
| `rifle/ar`, `rifle/sg`, `rifle/sr`, `rifle/pr` | Blood Gulch rifles |
| `missile/rl` | rocket launcher |
| `pistol/hp`, `pistol/pp`, `pistol/ne` | pistol, plasma pistol, needler (clips under pistol, an empty secondary listing under rifle) |
| `support/ft` | flamethrower (no source idle for the class) |
| `rifle/f`, `pistol/b` | objective weapons |

Guns outside the cyborg's tables use their unit graph. The ignored sandbox
disc tests read class/type from each converted weapon and look up its source
slots.

**Holding is finding.** The graph lookup `0x001db170` finds mode, class,
type and action each by binary search over signed string IDs (`0x001dd560`;
type falls back to `any`), so a graph holds a weapon only if every level is
in string-ID order. In name order the cyborg's graph finds `idle` and
`throw_grenade` for none of the eight Halo 1 weapons, producing "no
starting weapon", "can't pick up weapons" and no first-person arms. Trees
are laid out by string ID when the map is built ([models.md](models.md),
`jmad`), and the disc tests look each weapon up as the engine does: `idle`
under `combat`, its class and type, `idle` in its first-person graph, and
`throw_grenade` under `combat`, class and type. H1 has no class fallback for
the throw; it finds animations through slot tables (unit, weapon class and
type, a list of animation indices) and on the cyborg every class's throw
slot names `stand rifle throw-grenade` (V). The converter carries those slots
over: a slot naming another class's animation becomes an action of the
borrowing class naming the same animation (`jmad::player`), so pistol,
plasma pistol, needler and rocket launcher throw with the rifle's
animation. The test fails on any multiplayer weapon whose path finds no
throw.

### Model materials (`hlmt +0x58`, **Built**)

`hlmt +0x58` holds the model's materials, `0x14` each. The engine maps a
hit to a global material through it: `0x000d8ae0` (ecx object, esi index,
eax output) goes object tag `+0x38` (`hlmt`) to `+0x5c` and reads element
`esi`'s u16 at `+0x10` with no bound check (E). Its one caller, `0x001695fb`
in `0x00169510`, tests a ray against an object's model. An empty block
faults reading `[0 + esi*0x14 + 0x10]` (pc `0x000d8b33`, address `0x10`, a
few seconds into play with the player on the health pack).

Retail (V, `hlmt_materials_disc.rs` on coagulation, beavercreek, 05a: 100
`hlmt`s, 197 elements):

| Offset | Field |
|---|---|
| `+0` | name: the `coll`'s material `k` (80 of 80 `hlmt`s with a `coll`, in order, never fewer elements) |
| `+4` | two i16s; `0xffff0000` most often (67 of 197) |
| `+8` | low i16 `k`, high -1 (185 of 197) or 0 |
| `+0xc` | the global material's name (empty on some; then `+0` names it) |
| `+0x10` | u16 index in the globals' materials (`matg +0x150`) of the `+0xc` name, else of `+0` (197 of 197); high half 0 |

A `phmo`'s shapes name material indices below the count on 60 of 62
(exceptions: powerhaus, pelican_rear_gun, invisible_box, the phantom).

The converter (`rebuild::model_materials`) writes one element per converted
`coll` material, in order: name, `+4` `0xffff0000`, `+8` `k | 0xffff0000`,
the H2 global material of its H1 type (`arsenal::MATERIALS`) and its index
in the base's globals. A `phmo` the converter builds (shapes name material
0) adds an element per material past the `coll`'s; a borrowed retail `phmo`
keeps the template's elements past the `coll`'s, each named as its global
material. `h1objects::verify::hlmt_materials` checks the rule on a built
map; no test runs it on a converted map.

### Cut-out model shaders (**Built**)

Halo 1 alpha-tests a model shader (`soso`) on its base map's alpha unless
its flags (`+0x28`) set bit 2, which no Blood Gulch `soso` does
(`h1convert::shad::soso_alpha_tested`). The leaf cards of trees and plants
are such shaders, each a DXT3 base three quarters clear:

| Object | `soso` | Base |
|---|---|---|
| `tree_desert_whitebark` | `whitebark_leaves` (flags 2, two-sided) | `whitebark_leaves`, 128 x 128, 72 % clear |
| `shrub_large` | `tree_leafy_leaves` (2) | `tree_leafy_leaves`, 256 x 256 |
| `plant fern` | `plant fern` (2) | `plant fern`, 256 x 256 |
| `plant_broadleaf_short` | `broadleaf top`, `broadleaf bottom` (0) | `plant_broadleaf_leaf`, 256 x 256 |

`tree_desert_dead` has no leaves (V). The whitebark's model scales texture
coordinates by (255.9, 119.1) (`mode +0x30`); its cards span one tile each
(u 104.9 to 106.0, v 95.0 to 96.0), so the whole leaf lies on each card.

These draw on `opaque\tex_bump_alpha_test_single_pass` with the leaf in
slot 2, the base. That stem cuts out in two places (V, `h2 shader` on
coagulation's `bush_vine` and `tree_cliff_leaf`; `model_shaders_disc.rs`):
its colour pass (layer 3, `lightmap_tex_detail_alpha_test`) alpha-tests with
the base at stage 0, and its layer 10 (`shadow\shadow_generate`,
implementations 1 and 2 write depth only, which the light passes test equal
against) samples **slot 0, the bump map**, at stage 0 with `D3DTSS_ALPHAKILL`
on. Retail's alpha-tested bump maps carry the cut-out: P8 bump with palette
index 255 exactly where the colour map is clear (`tree_cliff_leaf_bump`:
24,367 of 24,396 texels with colour alpha below 128 are index 255, none
above 159). A shader with `default_vector` there is opaque, so each card's
depth covers the whole card and the canopies drew as flat near-black
diamonds; pointing slot 0 at the leaf bitmap cut them into its star shape
([notes/objects.md](../notes/objects.md)).

The converter binds a bump map of its own in slot 0 when a cut-out `soso`
has none (`h1_assets::bitmaps::mask::cutout_bump`, tag `<base
name>_alpha_test_bump`, built once per base): DXT5 of the base's size and
mip chain, every texel the flat normal (129, 128, 255), alpha 0 where the
base's level is below 128 and 255 elsewhere (Halo 1's half threshold, as in
retail's leaf bump). Tiling and LOD offset are the base's; every image of a
multi-image base is cut the same way; a base that doesn't decode fails the
conversion. Proof: `a_cut_out_base_gives_a_flat_bump_with_its_binary_alpha`;
`model_shaders_disc::bloodgulch_leaves_cut_their_depth_out_by_the_leaf_alpha`.
Not covered: an alpha-tested `senv` (structure) shader on the same stem
still binds its own P8 bump or the default.

### Change colours (`obje +0xac`, **Built**)

Halo 2 colours a player by its object's change colours, not its shader.
`object_new` keeps `0x18` bytes per change colour at object `+0x124`
(initial and current RGB); `0x000bacc0` sets one (esi index, edi RGB,
bound-checked against the definition's count) and `0x000bad50` reads it (E).
`0x0014bfc0` writes the player's four colours into slots 0 to 3 through
`0x000bacc0`, from `0x0015f330` and `0x0007f790` (appearance bytes 0 to 3:
primary, secondary, tertiary, quaternary, through the palette `0x001a06a0`).
In a team game `0x0007f790` makes slot 0 the team colour (`0x0007f720`) and
slot 1 the player's primary. When that fails, and for every non-player
object, `0x000be240` resets colours from the definition: white
(`[0x468710]`) unless the slot has initial permutations, then a weighted pick
among those whose variant (`+0x1c`) is 0 or the object's, and a colour between
its bounds (`0x000be40e..0x000be44b`). The `obje +0xac` block (`0x10` each)
holds `initial_permutations` (`0x20` each: `+0` weight, `+4` lower RGB,
`+0x10` upper RGB, `+0x1c` variant) and the functions (E), so the count must
reach the slots the shaders read.

The Chief's stem `opaque\tex_bump_env_four_change_color` draws base x detail
x 2 x the product over `k` of `lerp(1, colour k, change map channel k)`: red
slot 0, green 1, blue 2, alpha 3 (V2, coagulation's three instances;
`h1convert::shad`, `TEX_BUMP_ENV_FOUR_CHANGE_COLOR`).

Halo 1 (V, every object tag on Blood Gulch, a10 and the multiplayer maps): a
`soso` names its change colour source at `+0x4c` (0 none, 1 to 4 = A to D)
and masks it with its multipurpose map's blue (the cyborg's white armour
plates; red is the reflection mask, green near 0). An object's change colours
are at `obje +0x164` (`0x2c` each: `+0` darken by, `+2` scale by, `+4`
flags, `+8` and `+0x14` the function's bounds, `+0x20` permutations of
`0x1c`: weight, lower, upper).

| Source | Read by |
|---|---|
| A | scenery, the Scorpion's darkened hull (grey 0.45), Covenant, doors |
| B | marines' faces, the flood, the crewman's flesh |
| C | cyborg armour, visor, first-person hands, cryo tube, cyborg helmet: Halo 1's player colour (campaign cyborg's C is the Chief's green; the multiplayer cyborg's A and B have only functions) |

No object reads both A and C.

**The converter (Design):**

- A `soso` with a change colour that isn't cut out draws with
  `tex_bump_env_four_change_color` (the black default cube without
  reflection, as retail's `elite_fp_leather`). Its change map is the
  multipurpose blue moved into the channel of the H2 slot
  (`h1_assets::bitmaps::mask::channel_into`, DXT5, tag
  `<mask>_change_color_<slot>`), other channels 0. A cut-out one (leaves)
  stays without: the base has no alpha-tested change-colour stem.
- Slots: A and C go to 0, B to 1, D to 2
  (`h1convert::shad::halo2_change_colour_slot`). C is the player's colour in
  both games and no object reads A and C together, so slot 0 is C when the
  model's shaders read C, else A (`h1::halo2_slots`).
- Every object with a Halo 1 change colour, or whose model reads C, gets four
  elements (`rebuild::object_change_colors`) holding the H1 permutations as
  initial permutations (variant 0). Devices also carry darken-by and
  scale-by imports or converted outputs in the second block (a10's shield
  station's two ranges follow its two power outputs;
  [role-audit.md](role-audit.md)).
- A device colour bound to an output whose function did not convert fails
  the conversion; one bound to an output the device has no function for binds
  `zero`. E (H1): the allocator zeroes the object (`0x8b8d8..0x8b8e6`), only
  the function loop writes outputs (`0x8c092`, count `+0x158`, `0x8c0d5`),
  and the colour update applies the zero (`0x8c162` scale-by, `0x8c1be`
  darken-by). E (H2): the update looks the name up with `0xbab40`, which
  clears the value first, and keeps zero for a name no function exports
  (`0xbe9bc..0xbe9c8`); dropping the colour's function would stop it
  following.

So the cyborg's armour takes the player's primary colour, or the team's.
H1's cyborg has one mask, so the secondary colour has no area. H2 does not
team-colour vehicles; a vehicle keeps its own colour. Proof:
`a_multipurpose_blue_becomes_one_change_colour_channel`,
`halo1_change_colours_go_to_halo2_slots`,
`the_change_colour_layout_puts_the_mask_and_the_reflection_where_the_stem_reads_them`,
`change_colours_go_to_halo2_slots_with_c_first_when_read`,
`rebuilt_scenery_carries_its_change_colours`, and disc tests
`bloodgulch_cyborg_and_scorpion_take_change_colours` and `rebuild_disc.rs`.

### Weapon zoom

`arsenal::weapon` copies H1's magnification count and range (`weap +0x3da`,
`+0x3dc`) to H2's `+0x1fe` (i16) and `+0x200` (two f32). The engine checks
the count at `0x001010cd` and reads the range at `0x00101103`, `0x0010111c`.
Blood Gulch's pistol keeps one level, the sniper rifle two; an unscoped
weapon has zero and a zero range, like the retail magnum and shotgun. A zero
count lets H2 use the player's binocular zoom, so unscoped converted weapons
set `weap +0x12c` bit 16 to skip it (E `0x000c89c1..0x000c89df`), keeping the
assault rifle at the unzoomed field of view. Scope HUD:
[hud-weapons.md](../../../extensions/h1-runtime/hud-weapons.md#scope-mask).

### Ammunition counter (**Built**)

The assault rifle's first-person model shows the rounds loaded on two digits.

| | Halo 1 (E XBE; D Blood Gulch) | Halo 2 (E, V) |
|---|---|---|
| Digit shader | `schi` with the numeric flag (`+0x29` bit 7): `weapons\assault rifle\fp\shaders\numbers`, limit (`+0x28`) 60, one additive map `numbers_plate` of ten images | two `shad`s, `tens` and `ones`, on `opaque\illum_detail` (additive, layer 7), bitmap 0 its own `numbers_plate` of ten images |
| Which digit | the model names the shader twice (`mode +0xdc` element `+0x10`): permutation 1 left, 0 right | each animates bitmap 0's frame from one property whose input is a weapon function `primary_ammunition_tens` or `_ones`, an identity onto 0 to 10 |
| Value | draw (`0x00067ad1..0x00067c32`) gives image `(n / base^p) mod base`, `n = floor(limit x out + 0.5)` clamped 0..limit, `out` the object's A out (D out for an eight-image bitmap, the rifle's `compass`); extra flags `+0x60` bit 1 takes an engine number (`[0x2e34a0]`, `0x00056aa0`). The rifle's A out is function 0, "one" scaled by B in (`weap +0x332` = 2, primary ammunition): rounds over 60 | handler `0x000ff600..0x000ffc57` answers with the tens or ones digit of magazine 0's rounds loaded (weapon `+0x22c`) times 0.1 (`h1convert::shad::AMMUNITION_DIGITS`, `COUNTER_TREE`) |

**Conversion.** When a weapon's A out is its primary ammunition as it is
(`h1::Weapon::rounds_counter`, the first magazine's loaded maximum), the
first-person model's numeric `schi` entries whose bitmap has ten images,
whose limit is that maximum and whose permutation is 0 or 1 become H2 counter
digits (`Converter::counter_shader`): one `shad` per digit, `<schi>_ones` or
`<schi>_tens`, on `illum_detail` with retail's counter tree
(`h1convert::shad::counter_shader`). The detail is plain grey, colour 0
white, so the digit draws as H1's additive `schi` did. Any other numeric
`schi`, and every model of a weapon whose counters don't count its rounds,
converts as a plain additive picture (both entries would draw the first
image, so the rifle would read 00). Not converted: the rifle's `compass`,
which draws its first image.

Proof: `a_counter_digit_is_halo2s_ammunition_digit_only_when_it_counts_the_rounds`,
`a_counter_digit_draws_on_illum_detail_its_frame_from_the_weapons_digit`,
`shad_rebuild.rs::ammunition_counter_instances_share_one_tree`,
`model_shaders_disc::bloodgulch_assault_rifle_counter_shows_the_rounds_loaded`.

### Tuning carried over

Every field in the offsets table of [objects-build.md](objects-build.md) is
written from Halo 1 for each object: weapon heat and aim assist, magazine
counts and reload time, each trigger's rate of fire, error, spread and
projectile (as a barrel), each projectile's radii, timer, range, gravity,
damage ranges and velocities, the health pack's powerup type and amount, and
every bounding sphere. The values are retail data and not committed:
`bloodgulch_sandbox_converts_and_reads_back` prints, per object, each field
with the H1 value, the value written and the template value it replaced
(`ObjectReport::tuning`). On Blood Gulch the changes that play most are the
assault rifle's reserve ammunition and reload time, every weapon's error
angles and cone ranges, the plasma rifle's heat, the needler's magazine and
rate of fire, and every bullet's speed (H1's are slower than the templates').

Each barrel's cached rates (`+0xcc..+0xe0`: illumination and ejection port
recovery, rate-of-fire acceleration `+0xd4` and deceleration `+0xd8`, error
acceleration and deceleration) are inverse seconds of H1's trigger times
(`arsenal::barrel_rates`); a zero time is 1000, an instant change. Retail H2
stores the same (every zero-time barrel on Coagulation holds 1000/1000; the
plasma rifle's 0.8 s and 0.6 s hold 1.25/1.67). They are not heat: heat is
the barrel's `+0xa4` (H1 trigger `+0xb8`) and the weapon's heat words (H1
`weap +0x34c..+0x360`). The converted plasma pistol's 1000/1000 is its H1
trigger's zero ramp; the H1 plasma rifle's 0.56/4.0 is its 1.8 s and 0.25 s.

### Blood Gulch hit registration (**Built**)

The imported cyborg has one collision region and permutation,
`cyborg/__base`, with 16 BSPs on the same numbered nodes as the render
skeleton. In the default pose collision runs from about -0.002 to 0.705
vertically on both the H1 disc and converted Blood Gulch, against a
render-model top of 0.704. The pills use H1's standing height 0.7, crouching
0.5 and radius 0.2; Coagulation's Chief has four collision regions, standing
0.725, crouching 0.5, radius 0.175. A weapon's model ray uses the node BSPs
(`0x001695fb`).

| Part | What happens |
|---|---|
| Aim assist | weapon cones already reach the engine (`weap +0x208..0x218`, `0x001a5137..0x001a5199`); the converted cyborg had an empty `hlmt +0x68`. The target search (`0x001a5d18`) and shot-aim lookup (`0x001a6ca3`) read it and resolve each entry's marker. The converter writes the cyborg's authored `body` and `head` markers with the radii, flags, angular limits and lock distance of Coagulation's player Chief; positions and nodes are H1's |
| Headshots | H1 uses material `+0x20` bit 0 (`0x00095089`) with damage flag bit 1 (`0x00095092`); H2 reads `hlmt` material `+6` for the damage section and checks its bit 7 and the flag (`0x000d8d50..0x000d8d79`). Imported cyborg materials would have section -1, so they select rebuilt body or head sections by the source material flag; a pistol or sniper round can take the native headshot path |
| Projectile travel | bullets, pellets, bolts, needles, shells, rockets take their collision radii and ranges, speeds converted from per tick to per second. H1 computes drag over its authored air interval (`0x000c1ac0`, `0x000c3f0e`); it is written into H2's distance-based speed transition (`proj +0x18c..0x194`, `0x000f9527..0x000f95b4`). A plasma rifle bolt starts at 50 units/s and reaches 25 over 20 to 50 units of travel. The flight hook uses H1's acceleration law with the authored air or water interval for the medium |
| Damage | cyborg 75 shield and 75 body; converted `jpt!`s carry the source damage bounds and reach. H1 indexes material scales at `jpt! +0x200` (`0x00094a45`, `0x0009505c`, descriptor `+0x3c`); armour and shield scales use native damage table rows (`matg +0xd0`, `0x000d5bc0`): a plasma rifle bolt scales shield damage by 2 and body by 0.5. The plasma grenade's free explosion and the needler's super explosion list an impulse-only `jpt!` before the vitality damage: the damaging part goes in the projectile's native damage slot, the impulse stays in the effect and runs through H2's effect-part dispatch (`0x0017a97f`); attached detonation damage uses its dedicated slot |

The grown damage rows go after the pinned intermediate's metadata, outside
the globals' bytes, so the globals are recorded as grown
(`map::build::PinnedImage::grown`). The fresh build's unpinning and
from-scratch read take those arrays as the globals' own and leave the
replaced rows out (`tags::schema::transplant::Unpinner::add_grown`,
`h1convert::fresh::grown`); without that the globals are refused and every
Halo 1 sandbox build and Halo 1 assets level fails with "root tag missing or
of the wrong class". The edit also records the stock rows and value arrays as
replaced (`map::build::GrownTag::replaced`, counted by
`tags::repo::MapSource::add_replaced`); without that every fresh build fails
with "globals\globals.matg (3072 nonzero bytes in 1 ranges no array covers)".
Test: `a_grown_tag_unpins_with_its_new_array_and_without_its_old_one`.

The Halo 2 sandbox uses its native player models and weapons.

## What's left

| Item | State | Where |
|---|---|---|
| Weapons lie detached in the world while their unit is seated | open (2026-12-05 Blood Gulch play test) | seated-unit weapon attach |
| Alpha-tested `senv` shader on the cut-out stem | still binds its own P8 bump or the default, whether or not the bump's alpha cuts | `h1convert::shad` |
| Change-colour stem for cut-out shaders | none in the base, leaves stay without | `h1_assets::bitmaps::mask` |
| Rifle `compass` (D out) | draws its first image | `Converter::counter_shader` |
| Ammunition digits changing as the rifle fires | needs a game run | `model_shaders_disc` |
| `hlmt` materials rule on a converted map | `verify::hlmt_materials` exists, no test runs it | `h1objects::verify` |
| Cyborg hit and aim check | needs a game run; the Halo 2 sandbox uses native models | [objects.md](objects.md) |
| Cyborg secondary colour | H1 has one mask, so no area to show it | `h1::halo2_slots` |
