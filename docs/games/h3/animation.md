# Halo 3 skinned models and animation graphs as Halo 2 tags

Status: Partly built (slice 13 of [import.md](import.md)). Skinned render models and `jmad` graphs convert: the players' and their first-person graphs, each vehicle's, each weapon's, equipment's and projectile's world model graph (`arsenal`, [weapons.md](weapons.md)) and each placed object's (`objects::convert_object`, [objects.md](objects.md)), each through `characters::graph_out`. The Spartan and the multiplayer Elite are stored whole: each one's `bipd` (over Halo 2's player biped of its kind, with Halo 3's numbers in its fields), `hlmt` (with Halo 3's damage information), `coll`, a ragdoll `phmo`, its models, its graph and its first-person weapon graphs; the `halo3` sandbox's player rows name both. Not yet played in a game; disc tier written, not yet run.
Code: `crates/games/h3-convert/src/animation.rs` (`read`, `decode_member`, `decode_stream`, `encode`, `convert`), `h3-convert/src/faces.rs`, `h3-convert/src/characters.rs` (`convert_spartan`, `convert_ai_with`, `spartan_biped`, `biped_physics`, `collision_globals`, `first_person_hands`, `first_person_body`, `first_person_graph`), `h3-convert/src/geometry.rs` (`DECL_SKINNED`, `Skin`), `h3-convert/src/model.rs` (`to_halo1_skinned`), `crates/games/h1-assets/src/models/mode.rs` (`convert_model_skinned`, `four_influences`), `crates/games/h3-import/src/h3_store_level.rs` (`character_step`, `ai_characters`). Tests: `h3-convert/src/animation_tests.rs`, `h3-convert/src/faces_tests.rs`, `h3-convert/src/characters_tests.rs`, `h1-assets/src/models/skin_tests.rs` (`four_influences_sum_to_255`).
Switch: none.

A Halo 3 skinned vertex names up to four nodes; Halo 2 sections take four too, so the weights carry over. A Halo 3 animation keeps its data in a resource group member, in Halo 2's codecs but big-endian; each stream is decoded to values per frame and written again in Halo 2's layout with the same channels. The rule that must hold: a converted animation samples, through Halo 2's sampler (`tags::anim_sample`), to the values the Halo 3 member decodes to.

## How it works

```mermaid
flowchart LR
  mode[H3 mode: skinned meshes] --> read[model::read]
  read --> h1[model::to_halo1_skinned]
  h1 --> mout[mode_out: convert_model_skinned]
  jmad[H3 jmad] --> aread[animation::read]
  zone[zone resource groups] --> aread
  aread --> graph[Graph: nodes, screens, records, clips, modes]
  graph --> conv[animation::convert]
  conv --> jout[H2 jmad + its raw resources]
  mout --> store[character_step: store under halo3]
  jout --> store
```

### Skinned vertices

Declaration 3 (`geometry::DECL_SKINNED`), stride 32: bytes 0 to 23 are a rigid vertex's (position and uv over the compression bounds, three `DHEN3N`), 24 to 27 four `u8` node indices, 28 to 31 four `u8` weights, largest first. The node indices are the model's own nodes, unless the mesh has a per-mesh node map: then they number that map's entries, and `model::name_nodes` turns them into the model's (Miranda's face has one, no Guardian model does). Weights sum to 255 with rounding (254 to 257), so `Skin::from_bytes` divides by their sum, not by 255.

| Model | Nodes | Skinned vertices | Influences |
|---|---|---|---|
| `mp_masterchief` | 51 | 17,857 | 1: 16,825, 2: 888, 3: 144 |
| `mp_masterchief\fp\fp` | 37 | 2,961 | up to 4 |
| `mp_masterchief\fp_body\fp_body` | 51 | 2,640 | up to 4 |

`model::to_halo1_skinned` writes the first two influences into the Halo 1 vertex the shared writer takes, and the third and fourth beside it (`Extra`). `convert_model_skinned` writes a section whose vertices all have two or fewer influences as before, and one with a third as the four-node row: three `s16` positions, two zero bytes, four node bytes, four weight bytes (`four_influences`: a node named twice merges, the weights quantise to bytes summing to exactly 255 by largest remainder); its part and section maximum node count is 4.

Node rotations use Halo 2's convention as they are: each model's stored inverse matrices equal the matrices its default rotations and translations build (largest error 0.0; the conjugates give 1.5).

### The graph

`animation::read` reads the typed `jmad` (`h3-map/src/defs/jmad.txt`) and, one resource group at a time, every animation's member.

If **all** group slots are vacant, or hold a definition whose segment names no page (the magnum's first person clips in 030_outskirts, 070_waste and 120_halo), the disc index looks for the same `jmad` path with populated groups.
It checks the source owner, resource type and datum, the ordered skeleton, the node and production checksums, and each clip’s compression, frame and membership fields.
Only the member data comes from the other map. Names, events and references come from the local graph.

A graph that is blank in every map (the gravity hammer's own, `powerup_red`) keeps its records with every clip at the rest pose, as does a cinematic clip made for a skeleton of another node count. Both are named losses.

All matching copies must agree on the member headers and payloads. The converter reports each source and rejects missing or conflicting data.
`disc_chill_stripped_graph_matches_guardian_clips` compares the five Narrows Shade clips with Guardian and tests a changed checksum and conflicting member data.

| Member (`0x30`, big-endian) | Field |
|---|---|
| `+8` | frame count `i16` |
| `+0xa` | node count `u8` |
| `+0xc`, `+0xd` | static and animated flag set bytes |
| `+0xe` | movement bytes `u16` |
| `+0x10` | pill bytes (0 on retail; non-zero refused) |
| `+0x12` | static stream bytes `u16` |
| `+0x14` | uncompressed stream bytes (0 on retail; non-zero refused) |
| `+0x18` | animated stream bytes |
| `+0x1c` | data reference: size, address fixup at `+0x28` |

The blob holds, in order: static stream, uncompressed stream, animated stream, static flag set, animated flag set, movement. The sizes add up on all 694 of the Spartan's animations. They are Halo 2's record fields `+0x3c` to `+0x4c` in another order.

A stream is Halo 2's (`docs/formats/tags/animation.md`) in big-endian: codec byte and three channel counts, then header offsets. Flag sets are three arrays of big-endian words, node `n` at bit `n % 32` of word `n / 32` (Halo 2: bit `n % 8` of byte `n / 8`).

| Codec | Read | Written as |
|---|---|---|
| 1 static | `i16` rotations, float translations and scales | 1 |
| 3 | `i16` rotations a frame, stride `+0x14` | 3 |
| 2, 8 | float rotations a frame | 8 with a blend screen, else 3 |
| 4, 6 (byte times), 5, 7 (word times) | key words: rotations inline at `+0x30`, translations and scales at `[+0xc]`, `[+0x10]`; count `w & 0xfff`, first key `w >> 12`; times at `[+0x14]`, `[+0x18]`, `[+0x1c]`; values at `[+0x20]`, `[+0x24]`, `[+0x28]` | 3, one value a frame |

Between keys a rotation is the raw quaternions weighted by distance and normalised, a translation or scale interpolated; before the first key the first holds, past the last the last (`tags::anim_sample`'s rule). An animation that names a blend screen is written with codec 8 and its static stream padded to 16 bytes. Movement is big-endian floats, swapped to little-endian.

| Halo 3 | Halo 2 |
|---|---|
| skeleton node: name, sibling, child, parent, model flags (`+0xa` `u8`), joint flags (`+0xb`), base vector, range | node `0x20`: `+0xa` flags `u16`, `+0xc` joint flags, `+0x10` base vector, `+0x1c` range |
| blend screen `0x1c` | blend screen `0x1c`, same fields little-endian |
| animation `0x88`: name, weight, loop frame, playback flags, blend screen, node count, frames, type, frame info, node list checksum, parent and next animation, frame events | record `0x6c`: `+0` name, `+4` checksum, `+0x10` type, `+0x11` frame info, `+0x12` screen (`0xff` none), `+0x13` nodes, `+0x14` frames, `+0x16` `0x10` (in the resource), `+0x18` playback, `+0x1c` weight, `+0x24` resource, `+0x28` offset, `+0x2e` loop frame, `+0x30` parent, `+0x32` next, `+0x3c` sizes, `+0x4c` frame events |
| mode `0x28`: label, classes, mode IK | mode `0x14`: `+4` classes, `+0xc` IK |
| class `0x1c`: label, types, weapon IK | class `0x14`: `+4` types, `+0xc` IK |
| type `0x34`: actions, overlays, death and damage, transitions | type `0x34`: `+4` actions, `+0xc` overlays, `+0x14` damage (`0xc`), `+0x1c` transitions (`0x14`) |
| weapon list `(name, class)` | `+0x54` pairs |
| left and right arm node words | `+0x5c` left arm mask, `+0x7c` the rest |

Each level of the mode tree is sorted by string ID, as Halo 2 searches it.

#### Resources

The blobs are packed in order into raw resources of at most `animation::RESOURCE_TARGET` (`0x8000`) bytes, each blob 16-aligned, each resource placed at a `0x200` boundary; a blob larger than that has a resource of its own. A record names its resource (`+0x24`) and offset (`+0x28`); the graph's resource block (`+0xac`, `0x14` each) holds per resource the graph's datum, its length and its raw pointer. This is retail's packing (V: the elite graph's 101 resources, the largest `0x7ff0`; masterchief's 64, the largest `0x9cd8`).

The guest loads a whole resource into its animation cache to play any animation in it (E `0x1237e0`). `0x123230` carves retail's store, 4 MiB in memory mode 1 and 3 MiB in modes 2 to 5; a map whose largest resource is over that gets a store of retail's size plus the resource, at its own arena depth, once its tags load ([animation-cache.md](../../engine/sim-anim/animation-cache.md)).

A resource no store can hold (the map depth out of room) is not allocated (`0x1234a0` gives none after three flushes) and the load reads it to an address made from that none: the job worker's `ReadFile` (`0x1a0ec6`) writes to unmapped memory. The Spartan's 694 animations in one resource, `0x4075d0` bytes, did that on Guardian under the `halo3` sandbox before the cache was sized to the map; packing keeps each of its resources under `0x8000`.

No guest index caps a blob below that: the cache's handles index `0x200` entries, a record's offset and a resource's size are `u32`, and the allocator's page count is an `i32`. A blob over `animation::ANIMATION_BLOB_MAX` (the map arena less the larger mode store, `0x4ce4000`) can load in no map and is refused with the animation's name and the bound; an inherited animation over it, or over 32767 animations, is dropped and counted in the graph's losses.

Test: `a_large_graph_is_split_into_resources_the_animation_cache_holds` (invented clips).

### The Spartan

Campaign reads `characters::CHIEF` from the mission's `objects\characters\masterchief` folder. The campaign biped uses the exported Halo 2 campaign player template and its own `fp\fp` and `fp_body\fp_body` models. The converter reads movement values from that biped and shares the animation graph directory and HUD path with multiplayer.

`characters::convert_spartan` converts, under `halo3\`:

| Halo 3 tag | Stored key |
|---|---|
| `objects\characters\masterchief\mp_masterchief\mp_masterchief.bipd` | `halo3\...\mp_masterchief.bipd`: Halo 2's `objects\characters\masterchief\masterchief_mp` from the store (`spartan_biped`) with the Spartan's `hlmt`, bounding sphere, its `mode` the one predicted resource, and the node indices of `pelvis` and `head` |
| its `hlmt` | `halo3\...\mp_masterchief.hlmt`: render, collision, physics model and graph (`objects::hlmt_root_edited`, Halo 3's `new_damage_info` written by `characters::damage_information`), regions mapped by name, materials from Halo 3's `hlmt +0x7c` table |
| `objects\characters\masterchief\masterchief.coll` | `halo3\...\masterchief.coll` (`objects::coll_root`) |
| none (Halo 3's `phmo` is not read) | `halo3\...\masterchief.phmo`: built from the collision (`biped_physics`) |
| `objects\characters\masterchief\mp_masterchief\mp_masterchief.mode` | `halo3\objects\characters\masterchief\mp_masterchief\mp_masterchief.mode` |
| `...\mp_masterchief\fp\fp.mode` (first-person hands) | `characters::first_person_hands` |
| `...\mp_masterchief\fp_body\fp_body.mode` (first-person body) | `characters::first_person_body` |
| `objects\characters\masterchief\masterchief.jmad` | `halo3\objects\characters\masterchief\masterchief.jmad` |
| each `objects\characters\masterchief\fp\weapons\<kind>\fp_<weapon>\fp_<weapon>.jmad` | `characters::first_person_graph` |

The converted `bipd` starts with Halo 2's player biped. [`characters::biped_numbers`](bipeds.md#data-read-from-halo-3) writes Halo 3's turning, jump, landing, crouch, first-person camera, character physics, slopes and velocities into the matching Halo 2 fields. The `bipd·h3` extension carries extra flag bits, airborne parameters and animation values. The converter binds the converted melee damage effects (`jpt!`) and body materials from the global material list.

The player keeps the template's character shapes and starting weapons. Its HUD interface points at the converted Halo 3 player HUD (`BipedSource::hud`, [hud.md](hud.md), “Who names the HUDs”). The converter reports missing unit markers (`unit.camera_marker_name`, `right_hand_node`, `left_hand_node`). The Spartan model has `head`, `right_hand` and `left_hand`.

The collision's materials (`head`, `body`) name no global material themselves: Halo 3's `hlmt` holds the pairs (`+0x7c`, `0x14` each: name at `+0`, global material at `+0xc`; V: both `hard_metal_thin_hum_masterchief`, a Halo 2 global material). `collision_globals` maps each through them.

The physics model is the Halo 1 import's biped recipe on the converted collision: one rigid body per model node whose first-permutation BSPs have solid cells (`h1_objects::physics::solid_cells`), in that node's space, retail's biped body words (`h1_objects::rebuild::BIPED_BODY`), joined as a ragdoll (`h1_objects::convert::biped_ragdoll`: Halo 3's `l_thigh`, `l_calf` and so on match its joint names); over 64 pieces each body keeps one enclosing piece.

### The Elite

`characters::convert_player(.., &ELITE)` runs the same chain for the multiplayer Elite (`characters::Player`: biped, hands, body, first-person graph folder, HUD, Halo 2 template):

| | Spartan (`SPARTAN`) | Elite (`ELITE`) |
|---|---|---|
| biped | `...\mp_masterchief\mp_masterchief` | `objects\characters\elite\mp_elite\mp_elite` |
| first-person hands, body | `...\mp_masterchief\fp\fp`, `...\fp_body\fp_body` | `...\mp_elite\fp\fp`, `...\mp_elite\fp_body\fp_body` |
| first-person weapon graphs | `objects\characters\masterchief\fp\weapons\` | `objects\characters\dervish\fp\weapons\` (the Arbiter's) |
| HUD | `ui\chud\spartan` | `ui\chud\elite` |
| Halo 2 template | `masterchief_mp` | `objects\characters\elite\elite_mp` |

V: every multiplayer map on the disc holds these tags (`cargo xtask probe h3-sandbox-inventory`, [sandbox-audit.md](sandbox-audit.md)). A build for the `halo3` sandbox puts the Elite in the globals' multiplayer Elite slot (`player_representations` element 3) with its hands (`player.elite.unit`, `player.elite.arms`; `workspace::sandbox_source`, `swap_globals`).

Both multiplayer bipeds request the `default` model variant (`characters::player_variants`; the solo `CHIEF` keeps none). The variant names each region's `base` permutation, found by name: the Elite's head and shoulders have different base indices.

The torso already includes the base chest, so the optional `chest` overlay is hidden by a [hidden permutation](../../formats/tags/objects.md) (permutation index -1). A region with no `base` fails the conversion, named. The render model keeps every other armour permutation in source order, but nothing picks one per player: per-player armour selection is unsupported.

`h3_store_level::character_step` converts the Spartan, then the Elite (`character_unit_step`); each reads its template, then puts the chain and the `bipd` with the level, after the placed objects; their material keys join the level's shaders (stored Halo 3 or placeholder, [materials.md](materials.md), "Object materials") and their losses go under the scenario's `objects` key. A first-person graph that does not convert is a loss under its key; the other tags failing fails the step, named.

### Campaign units

The [campaign character import](import.md#campaign-characters) supplies
the bodies for **AI Characters → Halo 3**. After extracting Halo 2, run
`h2 import halo3 disc/halo3.iso --map guardian --force`
against the same data root as the campaign. Guardian supplies the Elite.
The importer locates the remaining roles by biped path on each run that
converts levels.

| Role in `halo3.sandbox.yaml` | Halo 3 body | Animation source |
|---|---|---|
| `elite` | Multiplayer Elite (`mp_elite`) | `dervish` with inherited weapon clips |
| `grunt`, `jackal`, `brute`, `bugger` | Grunt, Jackal, Brute, Drone | Each unit's own graph |
| `hunter` | Hunter | Hunter graph with an `any` idle and a head marker on `headextend` |
| `marine`, `crewman` | Marine and crewman, separate models | Marine graph shared by both |
| Flood, Sentinel, Monitor | `keep` | The mission retains the original unit and graph |

`characters::convert_ai_with` uses the same third-person conversion as the
players. It skips player HUD and first-person assets. The mission supplies
the AI, squad and team.

The selected biped supplies the model, collision,
ragdoll and a Halo 2 `jmad` converted from the model's Halo 3 graph.
Hand markers use the source rig's names where the model carries them.

The Brute body keeps all twelve named variants and their region maps.

The actor converter in `model/instances.rs` expands each instance group
into weighted sets of rigid attachments. Each distinct set becomes a
permutation of one extra Halo 2 render region. A mirrored placement
reverses triangle winding, and each piece follows its source bone.

The original model variant selects the permutation through its region
table. This preserves the rank-specific sets without using a new renderer.
Armour destruction via instance groups remains unsupported.

Jackals retain the minor, shieldless, sniper and major looks. Halo 2 cannot
express the shield’s unshielded transition. The converter records this
loss and keeps the base permutation.

`check_ai_graph` checks the node order, names and parents against the render
model and requires an idle with animation channels in `combat` or `any`
after inheritance is resolved. A failed check names the unit in the import
losses.

The disc tests `disc_elite_converts_from_its_own_tags` and
`disc_campaign_ai_units_have_their_own_models_and_resolved_animations`
follow each converted model's references through the store representation.

### Campaign actors

The opening of Sierra 117 references the male and female Marine units, the AI Arbiter and the Elite parent character. Each uses the same world model, graph, collision, physics and damage conversion as the player (`characters::convert_character`). The actor path skips the player HUD, hands, body and first-person graphs.

The importer resolves the Halo 2 biped template by key in the exported tag store. The AI Arbiter uses the Halo 2 Arbiter behaviour template and keeps its own `dervish_ai` biped and model keys. An actor conversion failure names the missing chain in the level report. Exporting those tags does not place the squads.

## Faces

Whoever can talk stands on a graph called `lipsync`, found through the inheritance list. `h3_convert::faces` reads its three clips, which no mode names.

| Clip | What it is |
|---|---|
| `facial_animation_base` | the resting face: frame 0 |
| `facial_animation_cinematic_base` | the resting mouth, for films, whose clips move the eyes and brows themselves |
| `facial_animation_overlay` | 200 changes to the resting face: 0 is none, 1 and 2 are looks, 3 is a blink, 4 to 19 are the 16 phonemes, and the rest are the same for other moods |

| Body | Who | Bones under the head | Bones of the resting face |
|---|---|---|---|
| `lord_hood` | Lord Hood | 52 | 49, 24 of them lips, mouth or jaw |
| `miranda` | Miranda | 80, her hair among them | 47, 23 of them lips, mouth or jaw |
| `marine` | Johnson and every marine, by look | 21 | 18 |
| `dervish`, on `elite`'s graph | the Arbiter | 16 | 4: the mandibles |
| `masterchief`, `grunt`, `jackal` | | | no `lipsync` graph |

Which frame is which phoneme is worked out from the jaw, not read ([evidence](notes/2026-12-05-sound-evidence.md#mouths-2027-01-01)).

In play, `characters::add_face` gives the graph two clips by the names Halo 2 looks them up by (`0x10dbc0`). `mouth_closed` is the resting face, and `phonemes` has a phoneme a frame, then none, then a blink, which Halo 2 plays from frame 17. The line's facial sequence drives them ([sound.md](sound.md#mouths)). The moods are left out.

In a film an actor is scenery, which has no mouth step, so `faces::speak` writes the words into the clip. While a line lasts the mouth comes to its rest and makes the phonemes from there, by the line's own fades. A face without poses, or a line with a curve alone, opens the bones called `jaw` by the curve, 8 degrees at most. Every other bone keeps what the film does.

## Rules and limits

Sound references and sound events carry over ([sound.md](sound.md), "Animation sounds"); named losses (`Graph::losses`, counted): effect references and events, sound events that name a sound reference the graph lacks (an index of -1 is no sound and no loss), dialogue events, object-space parent nodes, foot tracking, foot markers and mode foot defaults, Halo 3's frame event type 11 (`left_back_foot`), playback bit 7 (`force_weapon_ik_on`), node `z_position`, inheritance (a mode tree entry whose inherited clip cannot be carried is written as no animation, graph and animation -1, counted; see "Inherited graphs"), inheritance flags and root z offsets, suspension entries and object overlays that name another graph, additional node data.

### Inherited graphs

A graph's `inheritance_list` names parent graphs, and a mode tree entry's graph index `k >= 0` picks list entry `k` (`animation::own_ref`: graph -1 is this graph, 0 is this graph only when the list is empty). Halo 2 resolves such an entry through a list the converted graph does not carry, and retail faults on a missing parent graph. The Elite's `dervish` graph holds almost no clips of its own (about 1600 mode tree entries into its two parents), so Halo 2's `unit_add_weapon` (`0xcd0c0` -> `0xcd6a0` -> `0x10fcd0`), which asks the unit's graph for `idle` of the weapon's mode, class and type, found none and refused every weapon.

The converter flattens it (`animation::flatten`, called at the end of `read`):

| Step | Rule |
|---|---|
| Parent | each entry's graph is read once, itself flattened (`read_in`); a graph already being read is a cycle and is refused (`inheritance cycles`) |
| Nodes | a parent node goes to the child node of the same name; else to the entry's `node_map[parent node]` when the map has one per parent node; else its channels are dropped (`inherited animation channels on nodes the child lacks`). A child node the parent does not drive keeps its rest pose (`remap_clip`) |
| Clips | only animations the mode tree names are appended, with the animations they link to (`parent`, `next`) and the blend screens they use; each is encoded once to test the animation cache limit and the `i16` index limit, and one over is a named loss |
| Entries | each inherited `(graph, animation)` is rewritten to graph -1 and the appended index; one that cannot be carried is -1/-1 and counted |

The entry's `inheritance_flags` and `root_z_offset` are not applied (named loss when set). Tests: `an_inherited_entry_resolves_to_an_appended_clip_with_nodes_remapped_by_name`, `an_entry_into_a_graph_that_cannot_be_read_is_no_animation_and_counted`, `an_inheritance_cycle_is_guarded`, `a_node_the_names_miss_goes_where_the_entry_map_puts_it`, and on the disc `disc_elite_graph_has_its_rifle_idle` (`dervish` has a combat `rifle` `idle` that resolves to an animation).

### Vehicle overlays

Halo 3's `vehicle_suspension` (`0x28` each) and `object_overlays` (`0x14` each) have Halo 2's layouts and go to graph `+0x3c` and `+0x44` as they are (`Suspension`, `ObjectOverlay`; `animation::convert`). Each names an animation of this graph (graph index -1 or 0, `own_animation`); one into an inherited graph is a named loss. An object overlay's function name is an object function the vehicle carries (`Graph::overlay_functions`, [vehicles.md](vehicles.md), "Moving parts"). Tests: `a_vehicle_graphs_suspension_and_object_overlays_are_written`, `an_entry_into_another_graph_is_not_kept`.

Refused: a codec past 8, an animation whose blob is over 3 MiB (the smallest animation cache), a member whose frame or node count differs from its record, a blob shorter than its sizes, a read past a stream, a rotation of length 0, a static stream of `0x8000` bytes or more.

Uncompressed or pill data (the morph clips) is not refused: the graph reads on and that clip becomes `Clip::rest` (a codec 1 static stream of no channels, no movement, `frame_info` 0), a named loss. A stream whose channels name a node past the clip's nodes, or number over 255, is refused at `encode` (the header's counts are bytes and its flag arrays hold one bit a node). Tests: `a_clip_left_at_the_rest_pose_writes_a_valid_blob`, `an_inherited_graph_with_a_rest_clip_writes_whole_blobs`, `disc_graph_blobs_hold_their_headers`.

Not carried: Halo 3's leap block, reanimation and death spawn, its pill and sphere shapes (the Halo 2 player's shapes stand in), Halo 3's `phmo` (built from the collision instead). A store without Halo 2's `masterchief_mp` (no `h2 tags extract`) puts none of the chain, named. A store without Halo 2's `elite_mp` puts none of the Elite's chain, named, and the `halo3` sandbox is not offered.

## Evidence

| Fact | Source |
|---|---|
| `jmad` layout | The Assembly Halo 3 retail plugin, proven on all 86 of Guardian's graphs: 4,044 blocks, 14,362 string IDs, every reference in its group (`h3-map/src/tag_tests.rs`) |
| Member layout and blob order | Sizes add up on all 694 Spartan animations |
| Keyframe layout | 688 of 688 channels ascending, first key at frame 0, last at the last frame |
| Codecs on the Spartan | static 1 x343; animated 3 x570, 8 x85, 6 x21, 4 x18 |
| Animation rotations need no conjugation | Unanimated finger tips' static rotations equal the model's defaults (dot 1.0000) |
| Arm masks | The left words hold the left-arm member nodes (model flag bit 5), the right words every other node, on the Spartan and the Elite |
| `combat:any:landing_dead`, pelvis, frame 0 | rotation (-0.610238, 0.703384, -0.361626, -0.045688), translation (-1.6e-05, 0.002734, 0.074228); decoded from the retail member apart from this code |

## Not verified

The Halo 2 graph has not been played: the mode tree's names, transitions and IK are carried as Halo 3 holds them, untested against Halo 2's player animation code. The four-node section row is not drawn in a game. No game has spawned the Spartan: its camera, hands, held weapon and ragdoll are unseen. The disc tests (`disc_spartan_landing_dead_matches_the_retail_decode`, `disc_spartan_model_skin_weights_sum_to_one`, `disc_spartan_converts_with_its_collision_and_physics`, `disc_elite_converts_from_its_own_tags`) are written, not yet run.

## Related

[objects.md](objects.md), [geometry.md](geometry.md), [tags.md](tags.md), [../h1/objects/models-animation.md](../h1/objects/models-animation.md), `docs/formats/tags/animation.md`.
