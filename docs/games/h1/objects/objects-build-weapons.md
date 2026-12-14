# Halo 1 objects: weapon and model details

Weapon class, model materials, cut-out shaders, change colours, zoom,
ammunition counter, tuning and hit registration. Part of
[objects-build.md](objects-build.md).
Engine addresses, retail layouts and counts: [reference](notes/2026-12-05-objects-build-weapons-reference.md).

| Section | One line |
|---|---|
| [Weapon class and type](#weapon-class-and-type-weap-0x288-0x28c-built) | the graph must hold the weapon or the unit refuses it |
| [Model materials](#model-materials-hlmt-0x58-built) | `hlmt +0x58` maps a hit to a global material |
| [Cut-out model shaders](#cut-out-model-shaders-built) | leaf cards need a bump map whose alpha cuts the depth |
| [Change colours](#change-colours-obje-0xac-built) | player and team colour through four slots |
| [Weapon zoom](#weapon-zoom) | magnification count and range |
| [Ammunition counter](#ammunition-counter-built) | the assault rifle's two digits |
| [Tuning carried over](#tuning-carried-over) | every field written from Halo 1 |
| [Vehicle weapons](#vehicle-weapons-built) | a vehicle's gun spends no rounds |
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

Player weapons use Halo 1's weapon label (`weap +0x30c`) as the type, under a standing class in the cyborg graph (`rifle/ar`, `missile/rl`, `pistol/hp`, `support/ft`). The graph holds a weapon only when every level of its mode, class, type and action tree is in string-ID order, since the engine finds each by binary search; the converter lays trees out that way and the disc tests look every multiplayer weapon up as the engine does, including its grenade throw. Class table, addresses and the throw rule: [reference](notes/2026-12-05-objects-build-weapons-reference.md#weapon-class-and-type-weap-0x288-0x28c-built).

### Model materials (`hlmt +0x58`, **Built**)

`hlmt +0x58` holds the model's materials, `0x14` each; the engine maps a hit to a global material through it and faults on an empty block. `rebuild::model_materials` writes one element per converted `coll` material, in order, and extends it for a built `phmo`. Retail layout, addresses, the fault and counts: [reference](notes/2026-12-05-objects-build-weapons-reference.md#model-materials-hlmt-0x58-built).

### Cut-out model shaders (**Built**)

Halo 1 alpha-tests a model shader (`soso`) on its base map's alpha unless
its flags (`+0x28`) set bit 2, which no Blood Gulch `soso` does
(`h1_convert::shad::soso_alpha_tested`). The leaf cards of trees and plants
are such shaders, each a DXT3 base three quarters clear.

The leaf cards draw on `opaque\tex_bump_alpha_test_single_pass`, which cuts out through the alpha of the bump map in slot 0. A cut-out `soso` with no bump gets one built from its base (`h1_assets::bitmaps::mask::cutout_bump`, tag `<base name>_alpha_test_bump`): flat normal, alpha 0 where the base is below 128. The objects, the stem's passes and the proof: [reference](notes/2026-12-05-objects-build-weapons-reference.md#cut-out-model-shaders-built).

The same template draws alpha-tested environment surfaces (`senv`).
`h1_convert::shad::bindings` uses the base alpha when present. On
Timberland's perimeter trees the DXT1 base is opaque, so the aligned
ARGB normal supplies the silhouette for both colour and depth.
`h1_assets::bitmaps::mask::cutout_into_alpha` thresholds each mip at 128,
preserving the colour and the normal in their respective slots.

### Change colours (`obje +0xac`, **Built**)

Halo 2 colours a player by its object's change colours, not its shader.

Engine reads, Halo 1's change-colour layout and sources, and the sources each object kind reads: [reference](notes/2026-12-05-objects-build-weapons-reference.md#change-colours-obje-0xac-built).

**The converter (Design):**

- A `soso` with a change colour that isn't cut out draws with
  `tex_bump_env_four_change_color` (the black default cube without
  reflection, as retail's `elite_fp_leather`). Its change map is the
  multipurpose blue moved into the channel of the H2 slot
  (`h1_assets::bitmaps::mask::channel_into`, DXT5, tag
  `<mask>_change_color_<slot>`), other channels 0. A cut-out one (leaves)
  stays without: the base has no alpha-tested change-colour stem.
- Slots: A and C go to 0, B to 1, D to 2
  (`h1_convert::shad::halo2_change_colour_slot`). C is the player's colour in
  both games and no object reads A and C together, so slot 0 is C when the
  model's shaders read C, else A (`h1::halo2_slots`).
- Every object with a Halo 1 change colour, or whose model reads C, gets four
  elements (`rebuild::object_change_colors`) holding the H1 permutations as
  initial permutations (variant 0). Xbox and Custom Edition caches store
  cumulative thresholds. `h1::ChangeColour::read_permutations` subtracts
  the previous threshold in each slot because Halo 2 adds the individual
  weights (`0x000be422`). A decreasing or non-finite threshold or one
  outside 0 to 1 fails conversion. Actor variants supply their own RGB
  bounds in the slots they specify. The cryo technician's uniform uses
  the tech variant's yellow while the skin still uses the crewman's
  two equally weighted options.
- Devices also carry darken-by and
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

Halo 1's magnification count and range copy to `weap +0x1fe` and `+0x200`; unscoped weapons set `weap +0x12c` bit 16 to skip the binocular zoom. Addresses: [reference](notes/2026-12-05-objects-build-weapons-reference.md#weapon-zoom). Scope HUD: [hud-weapons.md](../../h1-runtime/hud-weapons.md#scope-mask).

[hud-weapons.md](../../h1-runtime/hud-weapons.md#scope-mask).

### Ammunition counter (**Built**)

The assault rifle's first-person model shows the rounds loaded on two digits.

Halo 1's `schi` digit and Halo 2's ammunition digit side by side: [reference](notes/2026-12-05-objects-build-weapons-reference.md#ammunition-counter-built).

**Conversion.** When a weapon's A out is its primary ammunition as it is
(`h1::Weapon::rounds_counter`, the first magazine's loaded maximum), the
first-person model's numeric `schi` entries whose bitmap has ten images,
whose limit is that maximum and whose permutation is 0 or 1 become H2 counter
digits (`Converter::counter_shader`): one `shad` per digit, `<schi>_ones` or
`<schi>_tens`, on `illum_detail` with retail's counter tree
(`h1_convert::shad::counter_shader`). The detail is plain grey, colour 0
white, so the digit draws as H1's additive `schi` did. Any other numeric
`schi`, and every model of a weapon whose counters don't count its rounds,
converts as a plain additive picture (both entries would draw the first
image, so the rifle would read 00). Not converted: the rifle's `compass`,
which draws its first image.

**In the tag store.** A level built from the store draws the `mode` the
asset stage stored, not the object converter's. So the asset stage does
the same for every model a counting weapon shows
(`h1_objects::convert::weapon_model_rounds` fills
`h1_convert::store::Env::model_rounds` with the weapon's render and
first-person models, `obje +0x28` and `weap +0x45c`). Each digit entry is
put as `halo1\<schi path>_<place>.shad` (`h1_convert::shad::counter_to_store`,
named by `counter_name`, as the object converter's tree names it), and
the stored model names it (`model_to_store`'s `digit`).

**In a Halo 2 level.** The digit `shad` is built on the store's main `illum_detail` template. Some Halo 2 maps hold a newer copy with more parameter bindings, so under `weapons=halo1` the build gives the digits a `halo1\` copy of the main template and pass ([asset-store.md](../asset-store.md#mixed-sandboxes), `sandbox_source::templates`); the player biped, arms and HUD axis do not enter. A game run checks the digits on one of those maps and on one that holds the main copy.

A model shown by two weapons of different magazines has no single count:
the import names it and the model keeps the plain picture. Tests:
`weapon_counter::the_stored_weapon_models_draw_the_rounds_digits` and
`a_model_shown_by_two_magazines_is_named_and_left_as_the_shader_draws_it`.

```text
 weap (A out = primary ammunition, loaded max 60)
   └ fp mode ── entry perm 1 ─► numbers_tens.shad ─ primary_ammunition_tens ─┐
             └─ entry perm 0 ─► numbers_ones.shad ─ primary_ammunition_ones ─┤
                                                     weapon +0x22c rounds ◄──┘
```

### Tuning carried over

Every field in the offsets table ([reference](notes/2026-12-05-objects-build-reference.md#halo-2-offsets-written)) is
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

The barrel's cached rates are inverse seconds of Halo 1's trigger times (`arsenal::barrel_rates`), not heat. Offsets and the heat fields: [reference](notes/2026-12-05-objects-build-weapons-reference.md#tuning-carried-over).

### Vehicle weapons (**Built**)

A weapon a Halo 1 vehicle names in its unit weapons (`unit +0x2d8`;
`Converter::is_vehicle_weapon`) gets barrels that spend no rounds
(`arsenal::vehicle_barrel`):

| Barrel field | Written |
|---|---|
| magazine `+0x28` | -1; the rounds a shot takes (`+0x2a`) stay Halo 1's |
| fire recovery `+0x20` | the magazine's reload plus chamber time when each shot empties it (`arsenal::vehicle_shot_cycle`), if longer than the once-per-press recovery |

E: the barrel start `0x102540` reads `+0x28`; at -1 it skips the
magazine's rounds and reload state, else a shot needs the slot's rounds
and no reload under way (`sim_objects::weapon_fire::start`). V: no retail
vehicle weapon on Coagulation spends a round (13 weapons, 17 barrels: 15
name no magazine, the wraith minigun's and spectre turret's a magazine of
0 rounds at 0 a shot); the retail scorpion cannon recovers 2.85 s between
shells. D: the cycle as reload plus chamber.

| Blood Gulch weapon | Halo 1 magazine | Converted barrels |
|---|---|---|
| scorpion cannon | 1 of 9999 loaded, reload 0, chamber 4 | cannon: no magazine, a shell every 4 s; machine gun (left trigger): no magazine, 15 a second |
| ghost gun | 50 of 300, reload 2 | no magazine, no reload pause |
| warthog gun | 0 rounds, 0 a shot | no magazine (it already took none) |

Proof: `a_vehicle_weapon_spends_no_rounds_and_waits_its_magazine_cycle`.

A vehicle weapon's HUD is its `wphi` converted as a seated HUD
(`Converter::weapon_hud(wphi, true)`, `<wphi name>_seat_h1_weapon_hud`).
Halo 2 draws a seat's weapon (seat flags bit 3, vehicle definition
`+0x1cc`, stride `0xb0`) through `0x0013afa9` in slot 4, and `0x0013a050`
sets word C's slot bits (`0x01`, `0x02`, `0x04`) for slots 1 to 3 only, so
a hand crosshair's show on C `0x01` never matches there.

Every widget of a seated HUD also shows on word A `0x01`, which every pass
sets (`h1hud::seated_state`); its hide words stay. V: the retail banshee,
c_turret_ap, gauss_turret, ghost, h_turret and scorpion crosshairs show on
A `0x01`. Halo 1's scorpion `wphi` holds a crosshair and a warning, no
ammunition count. Proof: `a_seat_draws_its_vehicle_weapons_crosshair`.

| Trigger | Converted scorpion cannon | Retail scorpion cannon |
|---|---|---|
| right (`0`) | input 0, barrel 0: the shell | the same |
| left (`1`) | input 1, behaviour 0, barrel 1: `bullet` at 15 a second | the same input, behaviour and barrel |

E: the left trigger sets action bit 17 (`0x001867d3`); the vehicle copies
the driver's low action word (`0x000c4b9c`..); `0x000c5c50` turns bit 17
into weapon `+0x16e` bit 2, which the weapon update (`0x000fe655`) reads
for input 1. The machine gun's muzzle flash and the bullet's contrail are
particles, so they draw only with [particle
distances](rebuild-effects.md#particles-and-contrails-prt3-cont).

### Blood Gulch hit registration (**Built**)

Aim assist, headshots, projectile travel and damage, with addresses: [reference](notes/2026-12-05-objects-build-weapons-reference.md#blood-gulch-hit-registration-built).

The grown damage rows lie outside the globals' bytes, so the globals are recorded as grown (`map::build::PinnedImage::grown`) and the unpinner takes the new array as the globals' own. Failure messages and tests: [reference](notes/2026-12-05-objects-build-weapons-reference.md#blood-gulch-hit-registration-built).

The Halo 2 sandbox uses its native player models and weapons.

## What's left

| Item | State | Where |
|---|---|---|
| Weapons lie detached in the world while their unit is seated | open (2026-12-05 Blood Gulch play test) | seated-unit weapon attach |
| Converted scorpion: shell explosion, crosshair, left-trigger machine gun in a game run | built (particle distances, seated HUD); not yet seen in a game run. Check the explosion and crosshair by eye, and count the machine gun's bullets with `sim.objects` while holding the left trigger | `particles::EMIT_LOD`, `h1hud::seated_state`, `arsenal::weapon_triggers` |
| `sim.view` weapon while seated | none: the seated biped holds no weapon; the vehicle's weapon is the vehicle's | `sim.view` |
| Halo 1's cannon cycle (reload plus chamber) | D, not read in Halo 1's code | `arsenal::vehicle_shot_cycle` |
| Ghost gun's 50-round reload pause | dropped with the magazine | `arsenal::vehicle_barrel` |
| Warthog gun bullet's range | Halo 1's maximum range is 0; Halo 2 ends a projectile with no range at its air damage range (100) | `arsenal::projectile` |
| Alpha-tested `senv` with a P8 bump | keeps its palette cut-out without comparing it to the base | `h1_convert::shad` |
| Change-colour stem for cut-out shaders | none in the base, leaves stay without | `h1_assets::bitmaps::mask` |
| Rifle `compass` (D out) | draws its first image | `Converter::counter_shader` |
| Ammunition digits changing as the rifle fires | the stored `mode` names the digits; needs a re-import and a game run | `model_shaders_disc`, `weapon_counter` |
| `hlmt` materials rule on a converted map | `verify::hlmt_materials` exists, no test runs it | `h1_objects::verify` |
| Cyborg hit and aim check | needs a game run; the Halo 2 sandbox uses native models | [objects.md](objects.md) |
| Cyborg secondary colour | H1 has one mask, so no area to show it | `h1::halo2_slots` |
