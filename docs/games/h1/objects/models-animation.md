# Halo 1 models: animation graphs and Halo 2 output

The Halo 1 `antr` graph and what it becomes in Halo 2, split from
[models.md](models.md) (which defines the evidence labels V1-V5, X, E, S).

| Section | Holds |
|---|---|
| [Halo 1 Xbox `antr`](#halo-1-xbox-antr-animation-graph) | header, first-person and vehicle graphs, animation record, compressed data |
| [Halo 2 output](#halo-2-output) | `mode`, emblem, marker names, `jmad`, inheritance |
| [What's left](#whats-left) | open gaps |

## Halo 1 Xbox `antr` (animation graph)

### Graph and animation layout

A graph holds blocks for objects, units, weapons, vehicles, devices, unit
damage, first-person weapons, sounds, nodes (`0x40`) and animations
(`0xb4`). Each animation's frame data is, per frame and per node, the
rotation (i16 x4), translation (f32x3) and scale (f32), each only if
flagged; channels the node does not animate sit in constant default data.

| Graph | How it converts |
|---|---|
| Unit (cyborg, bipeds) | slots by unit position, class and weapon type become `mode:class:type:action` keys; aim, fire, reload and melee replacements are overlays, the grenade throw an action, on foot only: the cyborg's seat classes take no `throw_grenade`, as the retail Chief's seat modes hold none, so no rider throws (`jmad::player::ON_FOOT`, E `0xe8220`); class slot 39 (Halo PC's `melee`, label table `0x1fea30`, XBE) binds `melee` after the weapon types and yields to a weapon type's slot 8 on the same path; the 176-entry damage table becomes `s_ping`, `h_ping`, `s_kill`, `h_kill` in the `any:any:any` type of the cyborg's and every actor's biped graph (`jmad::player::PlayerData::bind_damage`), where Halo 2 looks a unit's flinch and death animations up, so a dying marine plays Halo 1's kill animation before Halo 2's ragdoll takes the body; loop starts are used as stored |
| First-person weapon | each filled slot names its action for the animation it holds (`jmad::first_person_slots`), overriding the clip label; overlays go to the overlays block; one pair (`any`, `any`) |
| Vehicle (`jmad::vehicle_plan`) | vehicle slots become overlays of `any:any:any`; blend screens, suspension and object overlays, `aim_still_up` names; codec 8 streams 16-byte aligned |
| Device (`device position`) | The [machine position lookup](../../../formats/tags/animation.md#modes-classes-types-actions-and-overlays) reads the `position` overlay of `any:any:any`. It shares the `device:position` clip with the named action so the moving nodes follow the machine's position. |
| No node block (warthog, ghost, scorpion, beavercreek scenery) | the nodes come from the model |

Header and animation-record offsets, slot tables, unit and vehicle rules with
their engine addresses: [Header](notes/2026-12-05-models-animation-reference.md#header-0x80),
[Unit graphs](notes/2026-12-05-models-animation-reference.md#unit-graphs), [Vehicle graphs](notes/2026-12-05-models-animation-reference.md#vehicle-graphs),
[Animation](notes/2026-12-05-models-animation-reference.md#animation-0xb4).

### Compressed animations

186 animations on the disc have flag bit 0 set, all on cinematic graphs
(`cinematics\animations\...`: the pilot, captain, chief, Cortana,
marines and others on a10, a30, a50, b40, c40, d20 and d40). None occur in
the multiplayer maps. They are keyframed rather than stored per frame;
`crates/games/h1-assets/src/models/compressed.rs` decodes them to the same per-frame
transforms as the uncompressed path, and they convert through the same
`jmad` path.

Compressed data sits after the frame data's start plus `[+88]` and holds,
per kind (rotation, translation, scale), key times (u16), per-node statics
and key values (48-bit rotations, f32x3, f32). A channel is a flagged
(node, kind) pair whose table entry gives its key count and first key. A
sample with no keys is the static; before the first key it blends from the
static; between keys it blends linearly (rotations componentwise, then
normalised); undriven channels take the node's static and scale 1.
Compressed animations have no default data.

Header, channel table, sampling rules, the 48-bit rotation and the measured
error: [reference](notes/2026-12-05-models-animation-reference.md#compressed-animations).

## Halo 2 output

### `mode`

Built as a `map::build` tree (header `0x84`) plus one raw block per section.
Halo 1 LODs (super low to super high) fill Halo 2 LOD 0..4, super high also
LOD 5; one section per Halo 1 geometry; parts are triangle lists (the strip
unrolled with Halo 1's parity); vertices type `04` (one node) or `06` (two
nodes); nodes carry default scale 1 and the inverse frame; header flags stay 0
and the detail-level group holds all six levels. The fields, offsets and
evidence for the Halo 2 side: [reference](notes/2026-12-05-models-animation-reference.md#mode).

### The emblem (**Built**)

Halo 2 draws a player's emblem as a part of the body's model: a square with
the native emblem program and foreground atlas, bound to the player's emblem
inputs. The source cyborg models have none, so the converter adds one to a
player biped's model (`h1_assets::models::emblem`, called from
`Converter::model` for a `bipd` that `health_hud::is_player_biped` names):

| Step | What |
|---|---|
| `place` | casts a ray from the anchor node (default `bip01 l upperarm`, direction model +y, reach 0.3) and takes the farthest hit on triangles bound to that node |
| `part` | lays a 0.07 square on the hit, lifted 0.002, texture coordinates 0 to 1, bound to the anchor |
| `add_emblem` | puts the square in every detail level of that permutation with a shader of group `embl` and a new `h1\player_emblem` material |

The default placement is the outside of the left shoulder plate; the model is
converted once per `mode` tag, so every object drawing the cyborg model wears
it. Engine addresses and the placement figures:
[reference](notes/2026-12-05-models-animation-reference.md#the-emblem-built).

Tests: the unit tests in `crates/games/h1-assets/src/models/emblem.rs` (an
invented arm); `bloodgulch_cyborg_wears_the_chiefs_emblem_on_its_left_shoulder`
(`crates/games/h1-objects/tests/model_shaders_disc.rs`) hides the base's
`mc_emblem` instance and checks the cyborg binds the rebuilt material;
`rebuilt_emblem_binds_the_player_inputs_at_the_native_pass`
(`crates/games/h1-convert/src/shad.rs`) checks the animation bindings and the
foreground frame function.

### Marker names

Halo 2 finds a marker by string ID, taking the first group of that name
(`0x000b8d30`). Most names come from tags and stay Halo 1's; the few the
engine's code names (`left_hand`, `head`, `body`, `primary_trigger`,
`ground_point`, `hover_thrusters`, `drop`, `melee`, `fp_body_cam`, `bumper`,
`flashlight`) and their uses: [reference](notes/2026-12-05-models-animation-reference.md#marker-names).

Halo 1 writes marker names with spaces (`left hand`, `primary trigger`).
A converted model carries each engine name it has a Halo 1 marker for in
Halo 2's form (lower case, `_` for spaces and `-`) as an extra group with
the same instances (`mode::marker_aliases`); Halo 1's names stay, so the
seat, attachment and unit fields the converter writes still resolve. The
unit test `a_converted_model_carries_the_engine_s_marker_names` checks both.
Without the alias the cyborg has no `left_hand` and its grenades leave from
its origin (inferred: the lookup's fallback).

A marker instance names a region and a permutation, and the lookup's name
filter (`0x1d8f50`, `sim_anim::markers::select`) passes it only when the
object's permutation byte for that region equals the instance's; region
`0xff` always passes. Retail's global markers (the `smg`'s `primary_trigger`,
`flashlight`, `gun`) are `0xff`, `0xff`. A converted object has no variant to
pick a permutation, so `mode::marker_filter` writes Halo 1's base instances
(region 0, permutation 0, 413 of the store's 460) as `0xff`, `0xff`; the
rest keep theirs. Without it the lookup of `primary trigger` on a weapon can
find nothing, and a creator with an `any` location (the weapon's firing
effect) places the part at the creator's point with no node (`ffff`): the
muzzle flash is not at the gun.

A weapon's grip goes the same way. Halo 2's biped graphs pin the left hand
to a weapon marker by name (`jmad` class `+0xc`): the Elite's rifle classes
to `left_hand_elite`, crouching to `left_hand`. Halo 1's weapons have one
grip, `left hand cyborg`, so a converted model that has it carries it under
both names as well (`mode::GRIP_MARKERS`;
`a_converted_weapon_carries_its_grip_under_halo_2_s_grip_names`). The
cyborg's graph keeps naming `left hand cyborg`.

### `jmad`

A converted `jmad` holds nodes from the graph (or the model, for graphs
without nodes), one animation per Halo 1 animation, one raw resource for the
whole graph with each blob 16-byte aligned, and a modes tree (mode, class,
type, action) with every level in ascending string-ID order. Layout:
[reference](notes/2026-12-05-models-animation-reference.md#jmad).

**Inheritance (cinematic graphs).** A cinematic graph holds only its scene's
clips, and `custom_animation` binds it to the unit with the character's own
graph never restored, so a talker would stand in the T-pose. Retail
cinematic graphs name the character's graph as a parent
(`jmad +0x4c`). `h1_assets::models::graph_parent` finds the parent of a
cinematic graph (same node list checksum and node count); the converter
writes one parent element and adds every action and overlay of the parent
that the graph lacks. A graph with no such parent inherits nothing. Layout
and tests: [reference](notes/2026-12-05-models-animation-reference.md#inheritance-cinematic-graphs).

Animation sounds (first-person graphs): see
[Animation sounds](models.md#animation-sounds). Left empty: effect references and events,
static poses and the header word at `+8`. Cyborg and vehicle
graphs carry their blend screens and weapon pairs. First-person graphs
carry the single pair (`any`, `any`).

## What's left

| Item | State | Where |
|---|---|---|
| Weapons lie detached in the world while their unit is seated | open (2026-12-05 Blood Gulch play test); cause not yet traced | seated unit graphs ([Vehicle graphs](#halo-1-xbox-antr-animation-graph)), weapon attachment markers ([Marker names](#marker-names)) |
| Ghost `suspension` overlay, `stand fixed c ghost gun fire-1`, scorpion `tread pitch ...` overlays | not converted; they stay overlays under their names, and the Halo 2 lookup the ghost overlay matches is not established | `jmad.rs` |
| Type 2 (replacement) animations in vehicle graphs | engine behaviour not established; no H1 vehicle graph has one (86 graphs on the disc hold types 0 and 1 only), so there is no rule | `jmad::vehicle_plan` |
| Effect references and events, static poses, header word `+8` of the `jmad` | left empty | [`jmad`](#jmad) |
| Header flags `0x4`/`0x8` of the converted `mode` | left 0; no reader of `0x8` found, and nothing drawn is known to need `0x4` | [`mode`](#mode) |
| Marker field `+0x20` | written 0; retail has it nonzero on 80 of 922 lockout markers (likely a scale) | [`mode`](#mode) |
| Section blocks the decoder skips (node map `50`, errors, PRT, render leaves) | left empty | [`mode`](#mode) |
