# Halo 1 models and animations as Halo 2 tags (`crates/games/h1-assets`)

Status: **Built** for Halo 1 Xbox `mode` -> Halo 2 `mode` and `antr` -> `jmad`,
including compressed (keyframed) animations. Decoding the converted tags
through `crates/formats/tags` and comparing them with the source proves it;
the converted maps load in the game ([campaign.md](../campaign/campaign.md),
[multiplayer.md](../multiplayer/multiplayer.md)).

| Page | Holds |
|---|---|
| this page | H1 `mode` layout, name tables, API, tests, first-person graphs |
| [models-animation.md](models-animation.md) | H1 `antr`, compressed animations, the H2 `mode` and `jmad` output, emblem, marker names |
| [map-format.md](../assets/map-format.md) | the H1 cache container |
| [map-format.md](../../../formats/map/map-format.md), [structure-bsp.md](../../../formats/tags/structure-bsp.md), [animation.md](../../../formats/tags/animation.md) | the H2 targets |
| [map-builder.md](../../../formats/map/map-builder.md) | the builder the output feeds |

No map bytes, tag dumps or extracted assets are in the repository. Tests
build invented tags in memory; the `#[ignore]` tests read real maps at run
time and print only counts and error figures.

## Evidence labels

| Label | Meaning |
|---|---|
| V1 | owner's Halo 1 Xbox multiplayer maps (`beavercreek.map`, `carousel.map`): all 103 `mode` and 39 `antr` tags read and convert, values pass the stated checks |
| V2 | retail Halo 2 `mode` tags (`lockout.map`), ignored test `retail_h2_mode_layouts` |
| V3 | the `jmad` mode/class/type/action trees of every map on the retail disc (30 maps, 2,268 graphs), ignored test `retail_h2_animation_names` (`crates/games/h1-assets/src/models/names.rs`) |
| V4 | every map of the Halo 1 disc (24 maps, 628 graphs, 186 compressed animations), ignored test `h1_disc_compressed_animations_decode` |
| V5 | every biped and first-person model of a10 and Blood Gulch, ignored tests in `crates/games/h1-assets/src/models/skin_tests.rs` |
| V | checked on real data by a test named in the row |
| X | read from the Halo 1 Xbox XBE (`default.xbe`; virtual addresses) |
| E | read from the Halo 2 engine's code |
| S | field order and meaning unverified; a V label says where data checks it |
| Design | an implementation choice |

## Halo 1 Xbox `mode` (render model)

Xbox maps use the `mode` group; a Custom Edition model is a `mod2` and reads
as the same `mode` with the same key. Xbox `mode` differs from PC `mod2` in
its vertex form, in having no local node table and in where the part data is.

| Rule | Summary |
|---|---|
| Layout | header `0xe8`, then markers, nodes, regions, geometries, shaders (12-byte blocks); a part holds compressed 32-byte vertices and one strip, both outside the tag in cache files |
| Rotations | every Halo 1 rotation (nodes, markers, animation frames) is the conjugate of Halo 2's; `h1::h2_rotation` converts and the reader returns Halo 2's convention |
| Strips | opposite parity to Halo 2's: faces agree with their normals as `(a, c, b)` on even triangles, `(a, b, c)` on odd |
| Inverse frames | cache-computed per node at `68`, stored as columns; the skin test checks against them |
| Custom Edition | `mod2` parts carry 68-byte vertices, local node lists and offsets into the model data |

Field offsets and evidence: [reference](notes/2026-12-05-models-reference.md#halo-1-xbox-mode-render-model),
[Custom Edition `mod2`](notes/2026-12-05-models-reference.md#custom-edition-mod2).

## Halo 1 Xbox `antr` (animation graph)

Moved to [Halo 1 models: animation graphs and Halo 2 output](models-animation.md#halo-1-xbox-antr-animation-graph).

## Halo 2 output

Moved to [Halo 1 models: animation graphs and Halo 2 output](models-animation.md#halo-2-output).

## CE equipment models

With Halo 1 Weapons, `h1_convert::kit` fits a CE mesh to each installed
port's world and first-person render models. The two views retain the source
skeleton, bind transforms and effect markers. The Brute Shot's world rig
has a different pitch from the first-person rig.

Both views taper the pistol jaws, Spiker cover and Brute Shot drum
before UV projection. The grip widths and side profiles stay fixed.

The Spiker's grip curves behind the model origin where the Spartan and
Elite fingers close in the idle pose. In first person, the front housing
fills the source rig's `helmet/major` region and the body fills
`standard/standard`. Both regions need a drawable section at each detail
level. The Hammer's lower handle stays on the shaft node.

The nine CE finishes share one set of repeating 64 × 64 textures per
image. The amber lights use self-illumination.

`SandboxSource` keeps the fitted meshes and texture bytes in the current
build. The stored source tags remain available to their own sandboxes.
An alias keeps its own model, including the ordinary CE plasma pistol.

## Campaign biped idles and talking (Built)

The ten Xbox campaign maps reference 25 distinct animation graphs from their
biped object layers. On a10, crew and armored marines share the marine graph;
Keyes and Cortana have their own; the pilot and cinematic Chief use graphs in
the cinematics directory. The biped's animation reference selects the
conversion, including graphs shared by several models.

Source slots, the Halo 2 lookup, weapon class, fallbacks, graph shape and
the talk overlay: [reference](notes/2026-12-05-models-reference.md#campaign-biped-idles-and-talking-built).

The ignored `campaign_biped_slots_and_talk_frames` follows every campaign
biped reference, checks the installed action and overlay lookups and decodes
a10's talk frames against the original animated channels.

## Animation names

A Halo 1 name is split on spaces: `<unit> [<weapon class> [<weapon type>]]
<action>`, with a `%n` suffix for a random variant. The Halo 2 name is
`mode:class:type:action`, leaving out `any` segments. `-` becomes `_` and
names are lower-cased. A name that an earlier animation already produced
gets `:var1`, `:var2`, ... (Halo 1 repeats names for permutations: three on
the cyborg).

Pelican passenger modes follow the models' seat markers on each side.
`models::names::MODES` supplies the same name to the vehicle seat,
the rider's animation graph and the script's seat argument.

| Halo 1 marker | Left mode | Right mode |
|---|---|---|
| front | `pelican_p_l05` | `pelican_p_r05` |
| middle | `pelican_p_l04` | `pelican_p_r04` |
| back | `pelican_p_l03` | `pelican_p_r03` |
| back01 | `pelican_p_l02` | `pelican_p_r02` |
| back02 | `pelican_p_l01` | `pelican_p_r01` |

The name table (units, vehicle seats, weapon classes and types, actions) and
what has no Halo 2 equivalent: [reference](notes/2026-12-05-models-reference.md#animation-names).

## API

```rust
use h1_assets::models::{graph_from_map, model_from_map, mode::ModelOptions};

let map = h1_map::H1Map::from_reader(file)?;
let tag = map.find(h1_map::Group::new(b"mode"), "characters\\cyborg\\cyborg").unwrap();
let opts = ModelOptions { shaders: vec![/* H2 shad datum per H1 shader index */], ..Default::default() };
let (h1_model, converted) = model_from_map(&map, tag, &opts)?;
let mode_id = converted.install(&mut tag_set, "characters\\cyborg\\cyborg")?;

let antr = map.find(h1_map::Group::new(b"antr"), "vehicles\\warthog\\warthog").unwrap();
let model = map.find(h1_map::Group::new(b"mode"), "vehicles\\warthog\\warthog");
let (h1_graph, report, converted) = graph_from_map(&map, antr, model)?;
let jmad_id = converted.install(&mut tag_set, "vehicles\\warthog\\warthog")?;
```

A `Converted` is `{ group, root: map::build::Block, raw: Vec<(bytes,
align)> }`. Its raw fixups use `RawRef::Local(RawId(i))` with `i` indexing
its own `raw`, and `SELF_ID` stands for its own datum. `install` places the
raw resources in the set, rewrites both, declares the group, and adds the
tag. The lower-level pieces are `h1::Model::read`, `h1::Graph::read` (any
`h1::Memory`), `mode::convert_model` and `jmad::convert_graph`.
`jmad::GraphReport` lists each name mapping, the variants, and what was
dropped. `jmad::animation_names` gives each animation's Halo 2 name (and
whether it is a variant) without converting, so a script that names a
Halo 1 animation can name the converted one (h1-campaign's cutscenes).

## Tests and measured error

`cargo xtask test -p h1-assets` runs the synthetic tests. The real-data tests
build a v8 map in memory with `map::build`, open it with `map::Map`, decode
through `tags::model::RenderModelGeometry` and `tags::anim::AnimationGraph`,
and compare with the Halo 1 source:

```sh
H1_MAPS=<dir with beavercreek.map, carousel.map> H1_ISO=disc/halo1.iso H2_DISC=disc/halo2.iso [H2_MAP=lockout] cargo xtask test --disc -p h1-assets
```

Result table per test: [reference](notes/2026-12-05-models-reference.md#tests-and-measured-error).

Per-model figures are in [notes/models.md](../notes/models.md).

### First-person graphs

The engine binds each node of the hands and weapon models to the weapon
graph by string-ID name (`0x001dd4c0`). The two models have separate
palettes. A weapon's slide, magazine or other moving part belongs to its
weapon model. The first-person body of a converted H1 biped has a different
node count and is never drawn.
[Retail rig facts](../../../extensions/game/notes/2026-12-03-first-person-rig-facts.md),
[body check](notes/2026-12-05-models-reference.md#first-person-graphs).

The multiplayer level import builds `halo1\characters\elite\fp\fp.mode`
from the Halo 1 disc's `characters\elite\elite` biped model by tag key.
The Xbox disc stores it as `mode`.

The `arms` region's default permutation
`base00` selects geometry 0 at super-high detail. Its shoulder seam
separates the arms from the torso. `crates/games/h1-convert/src/elite_arms.rs`
splits this region into `l_arm` and `r_arm`, preserving triangle winding
and the scaled UVs. Both arms use the third-person model's converted
`halo1\characters\elite\shaders\elite arms.shad`, including its bitmaps.

| Halo 1 Elite source | Cyborg first-person binding (both sides, `s` = `l` or `r`) |
|---|---|
| `bip01 s upperarm`, including the shoulder rim shared with `bip01 spine1` | `frame s upperarm` |
| `bip01 s forearm` | `frame s forearm` |
| Palm of `bip01 s hand` | `frame s wriste` |
| Short outer claws of `bip01 s hand` | `frame s thumb` and `frame s pinky`, each with `low`, `mid` and `tip` |
| Long inner claws of `bip01 s hand` | `frame s index` and `frame s ring`, each with `low`, `mid` and `tip` |
| No corresponding Elite digit | `frame l middlelow`, `frame r middle low`, and both sides' `middle mid` and `middle tip` carry zero vertex weight |

The biped's hand nodes carry every digit. The fit follows the mesh edges
from each claw end back to its knuckle, matching rings across UV seams.
On the left hand the thumb and index lie on the negative side of the
wrist's Z axis, the ring and pinky on the positive side. The right hand
mirrors this assignment.

The target supplies the complete 37-node palette, including its unweighted
root `frame bone24`, in the cyborg's original order, hierarchy and bind
pose. Each vertex's packed skin weights sum to 255. The weapon's graph
drives each finger chain.

## Animation sounds

H1 keeps at most one sound per animation (`antr +0x54`); H2 holds sound
references at `jmad +0x14` and events per animation at `+0x54`. Offsets and
the engine's event walk: [reference](notes/2026-12-05-models-reference.md#animation-sounds).

`h1_assets::models::sounds` reads H1's and, after `jmad::convert_graph`, writes
them into the converted graph (`add_sound_events`): the sounds `h1-objects`
converted, in order, and one event per animation that plays one; a sound that
did not convert takes its events with it. The weapons' first-person graphs and
the vehicle graphs the object converter builds carry them
(`Converter::graph_sounds`, `crates/games/h1-objects/src/convert_arsenal.rs`),
and so does every graph the tag store keeps (`models::store::graph_to_store`,
each sound named by its `halo1\` key; `a_stored_graph_keeps_its_animation_sounds`):
the first-person reloads, readies, melees and the cyborg's body falls.

## What's left

| Item | State | Where |
|---|---|---|
| Scorpion and Ghost draw only partly, depending on view angle | open, being fixed (2026-12-05 Blood Gulch play test) | converted vehicle `mode` parts, [Halo 2 output](models-animation.md#halo-2-output) |
| Engine draw of a model whose PRT and other unread header blocks are empty, header flags 0 | needs a game run, and whether it needs the section blocks the decoder skips | `mode.rs` |
| Part kinds 2 and 4 (opaque, transparent), part fields from `0e`, section record `24`..`2c` | meaning unverified | [Halo 1 Xbox `mode`](#halo-1-xbox-mode-render-model) |
| Marker group order | retail may expect it sorted by name | `mode.rs` |
| Marker rotation conjugation | V5 proves it for nodes and frames only | `h1::h2_rotation` |
| Overlay semantics | H1 overlays are copied verbatim (frame 0 not subtracted); the engine may expect another reference | `jmad.rs` |
| Every name in the animation-names table | S rows need a game run | [Animation names](#animation-names) |
| Player emblem on the converted cyborg | how it looks in the running game | [The emblem](models-animation.md#the-emblem-built) |
