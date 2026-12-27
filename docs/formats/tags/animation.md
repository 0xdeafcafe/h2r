# Animation graphs (`jmad`) and animation data

Status: Built. Code: `crates/formats/tags/src/anim.rs`, `crates/formats/tags/src/anim_sample.rs`, encoder `crates/formats/tags/src/anim_write.rs`, Vista/MCC form `crates/formats/tags/src/vista_mcc_anim.rs`. Tests: `crates/formats/tags/src/anim_tests.rs`, `anim_write_tests.rs`, `vista_mcc_anim_tests.rs`. Switch: none.

This describes `crates/formats/tags/src/anim.rs` (the `jmad` tag), `crates/formats/tags/src/anim_sample.rs`
(decompression and sampling) and `h2 anim` in `crates/apps/h2-tools`. Like
[sound.md](sound.md) it is hand-written and self-contained: it does not use the
schema generator in `crates/formats/tags`.

No game data is in the repository or in the tests. Tests build invented tags and
streams in memory; the disc check (`crates/formats/tags/examples/anim_survey.rs`) prints
aggregate counts only.

## Evidence labels and provenance

Every layout below was derived from the retail engine's own code and the disc,
not transcribed from a community definition.

- **E** engine: the field is read at that offset by the retail animation code
  (addresses in [engine-map.md](../../retail/engine-map/README.md), "Animation graphs").
- **V** disc: checked on every `jmad` tag of the retail disc (2,268 tags,
  77,856 animations, counted per map, so shared graphs repeat). For blocks this
  means counts times stride fit the payload and the modelled blocks never
  overlap one another.
- **S** unconfirmed name or meaning: a name chosen from general Halo-modding
  vocabulary for a field the engine reads but never labels, or for a layout that
  was recognised rather than proven. No community layout file was consulted
  while writing this; where a name is marked S it is only a label, and the
  evidence column says what was actually established.
- **raw** kept verbatim and not interpreted.

Disc validation does not prove semantics. Where it does confirm one, the
consequence is stated (for example, string-ID names of nodes, modes, classes,
types and animations all resolve to sensible words, which confirms the
hierarchy and the string-ID fields).

## Tag layout

All integers are little-endian, pointers are virtual addresses inside the tag's
own metadata region (`address - tag_base`). A block is `{count: u32, address: u32}`;
`0` count means empty and its address is ignored. Header size is `0xbc`.

| Offset | Meaning | Evidence |
|---|---|---|
| `+0x00` | tag reference to a `jmad` (group, datum), null on most graphs | V (raw meaning S) |
| `+0x08` | version-like word, `0x0006350x` on all but a few tags | V, raw |
| `+0x0c` | nodes, stride `0x20` | V; stride E (node count equals the animations' node count) |
| `+0x14` | sound references, stride `0x0c`: group, datum, u16 flags | E (`0x001c7450`: datum at `+4`, flags at `+8`) |
| `+0x1c` | effect references, stride `0x0c`, same shape | E |
| `+0x24` | blend screens, stride `0x1c` | V (size); field names S |
| `+0x2c` | animations, stride `0x6c` | E |
| `+0x34` | modes, stride `0x14` | E |
| `+0x3c`, `+0x44` | two blocks present on a minority of graphs (72 and 36 of 2,268), stride unknown | V (start pointer only), raw |
| `+0x4c` | inheritance list, stride `0x20`: `+0` parent `jmad` (group, datum at `+4`), `+8` block of i16 (the node map, identity on retail), `+0x10` block of u32 flag words (one bit per node, all set), `+0x18` f32 1.0, `+0x1c` u32 0 | E (datum), V (01b, 03a, 07a: the rest) |
| `+0x54` | pairs of string IDs, stride 8 (count >= 1 on every graph) | V (disjointness), meaning unknown |
| `+0x5c..+0x88` | words, kept as `(offset, value)` pairs when nonzero | V, raw |
| `+0xac` | data resources, stride `0x14` | E |
| `+0xb4` | static poses, stride `0x18` | E |

`check_disjoint` requires every block with a modelled stride to occupy storage of
its own. A wrong stride would make neighbours overlap, so across all 2,268
graphs this is evidence for the strides listed as V.

### Nodes (stride `0x20`)

`+0x00` string-ID name, `+0x04` next sibling, `+0x06` first child, `+0x08`
parent (i16 node indices, -1 for none), `+0x0a` u16 model flags, `+0x0c` u32 joint flags,
`+0x10` base vector (three floats), `+0x1c` vector range. Names are V (every one resolves to a
string such as a bone name), the links form a valid tree. Field names other than the
links are S; the three floats are zero on every node examined.

### Modes, classes, types, actions and overlays

Three nested blocks, then a leaf list, confirmed by the engine's lookup
(`0x001db170`) and by the resolved names (a mode name, a weapon class name and a weapon type name).

| Record | Stride | Fields |
|---|---|---|
| mode | `0x14` | `+0` name, `+4` block of classes, `+0xc` block (count kept, elements not modelled) |
| class | `0x14` | `+0` name, `+4` block of types, `+0xc` block (count kept) |
| type | `0x34` | `+0` name, `+4` block of actions, `+0xc` block of overlays, blocks at `+0x14` and `+0x1c` (counts kept), int lists at `+0x24` and `+0x2c` (resource indices the engine preloads) |
| action or overlay | 8 | `+0` name, `+4` i16 graph index (-1: this graph, otherwise a position in the inheritance list), `+6` i16 animation index |

The overlay lookup at `0x001dbd12` searches the weapon type's `+0xc`
block with an eight-byte stride, then takes the animation reference at
`+4`. For a placed machine, `0x00107815` requests string ID
`0x08000080` (`position`) through `0x001086e0`. The gates, doors, wheels
and lifts checked in the retail maps put it in the `any:any:any` overlay
list and point to an animation named `device:position`.

On the disc 70,817 actions were decoded and every non-null animation index is in
range for its graph or inheritance list.

### Animation record (stride `0x6c`)

| Offset | Field | Evidence |
|---|---|---|
| `+0x00` | string-ID name | V |
| `+0x04` | `node_list_checksum`; constant within a graph | V, S name |
| `+0x08`, `+0x0c` | two checksums | raw |
| `+0x10` | type: 0 base, 1 overlay, 2 replacement | E (0 and 1 are distinguished), 2 S; counts on disc 55,150 / 17,627 / 5,079 |
| `+0x11` | frame-info (movement) type, 0 to 3 | E (passed to the movement decoder), meanings S |
| `+0x12` | i8 blend screen index into `+0x24`, -1 none: `0x001daf30` returns `&blend_screens[i] + 4` unless it is -1, and the unit aim update `0x00112a51` reads that screen's `+0xc` | E |
| `+0x13` | node count | E |
| `+0x14` | frame count (i16); valid frames are `0..frame_count` | E |
| `+0x16` | flags; `0x10`: data lives in a cache resource | E |
| `+0x20` | graph sentinel, identical for every clip in a graph | V, −1 or 0, purpose unconfirmed |
| `+0x24`, `+0x28` | resource index, byte offset of the animation's blob inside it | E |
| `+0x2c` | static pose index, -1 for none | E |
| `+0x2e` | loop start frame, signed i16 | E: `0x1c6810..0x1c6835` adds it to elapsed time after wrapping. Coagulation Chief's 79-frame rifle airborne loop starts at 40 |
| `+0x30`, `+0x32` | permutation head (−1 on the head) and next clip; cumulative weight at `+0x1c` | E: `0x1dd6b9` selects a weighted variant; V: Coagulation Chief |
| `+0x34`, `+0x38` | inline data size and pointer, used when flag `0x10` is clear | E; never taken on the disc |
| `+0x3c..+0x4c` | data sizes, below | E |
| `+0x4c` | frame events, stride 4: type i16, frame i16 | E |
| `+0x54` | sound events, stride 8: sound ref index i16, frame i16, raw u32 | E |
| `+0x5c` | effect events, stride 4: effect ref index i16, frame i16 | E |
| `+0x64` | a block whose count is kept | raw |

Data sizes (16 bytes at `+0x3c`): byte `+0` size of the static flag set, byte `+1`
size of the animated flag set (both `0x18` for 33 nodes: three arrays of 8
bytes). The remaining fields give byte counts.

| Offset in sizes | Type | Meaning |
|---|---|---|
| `+2` | u16 | Movement data. On every Xbox clip, frame count times 0, 8, 12 or 16 for frame-info types 0 through 3. Both campaign converters write this field. |
| `+4` | u16 | Per-frame offset data. On 1,978 clips including climbing and cover, 12 bytes per frame. Zero elsewhere. |
| `+6` | u16 | Static stream. |
| `+8` | u32 | Reserved on Xbox. The matching [Halo 3 size record](../../games/h3/animation.md) calls this the uncompressed stream. Zero on all Xbox clips. |
| `+0xc` | u32 | Animated stream. |

### Data resources (stride `0x14`) and static poses

Resource record: `+0` owning datum, `+4` size, `+8` raw pointer (top two bits
select the file, as for bitmaps and sounds, see [map-format.md](../map/map-format.md)),
`+0xc` runtime handle (`0xffffffff`), `+0x10` load flag. Raw pointers on the disc
select the current map, so animation data is local; the API takes any
`ResourceReader`, as sound does. The engine reads a resource in whole,
rounded up to `0x200` bytes. One resource holds many animations.

A static pose is four i16 (rotation, normalised), three floats, one float. The
engine uses it for one transform of an animation (`0x001dd8f0`); this crate
decodes it and does not use it.

The relocation schema treats the two packed rotation words as data.
An aligned pair can resemble a metadata pointer. In an installed store
whose loose graph omits static poses, `firefight_kit::transplant` reads
the graph again from that donor's stored map with the current schema.

## Animation data

An animation's blob starts at `resource + data_offset` and is laid out as:

```text
static stream     static_size bytes   (present when type == base and static_size != 0)
animated stream   animated_size bytes (present when animated_size != 0)
static flag set   3 arrays            (follows the streams; read only for a static stream)
animated flag set 3 arrays            (static_flags bytes after the first set)
movement          frames times 8, 12 or 16 bytes, by the frame-info type
```

The movement is what the clip moves its object by at each frame, as floats:
`dx dy` for type 1, `dx dy dyaw` for type 2, `dx dy dz dyaw` for type 3 (S).
Units and radians, x forward as the object faces at that frame
(`tags::anim_move`).

Each flag set holds three bit arrays (rotation, translation, scale) of
`((nodes + 31) >> 3) & !3` bytes, bit `n % 8` of byte `n / 8` for node `n`. A
set bit means the node has that channel in that stream; its **index** inside the
stream is the number of set bits before it. This was confirmed on the disc: the
channel counts in each stream header (bytes 1 to 3) equal the bit counts in every
one of the 77,856 animations (`count-mismatch 0`), which is also a hard
precondition in the decoder.

A node with a channel in neither stream has no data for it (`has_* = false`); a
caller falls back to the skeleton's default for that channel. The engine applies
the static stream first and the animated stream after, so the animated value wins
if both exist (never observed).

### Codecs

The first byte of a stream selects a record of the engine's codec table (names are
the engine's own). Disc counts are per stream, summed over all maps:

| Id | Engine name | Streams on disc |
|---|---|---|
| 1 | `uncompressed_static_data` | 55,150 (always the static stream) |
| 2 | `uncompressed_animated_data` | 0 |
| 3 | `8byte_quantized_rotation_only` | 23,055 |
| 4 | `byte_keyframe_lightly_quantized` | 22,564 |
| 5 | `word_keyframe_lightly_quantized` | 65 |
| 6 | `reverse_byte_keyframe_lightly_quantized` | 26,283 |
| 7 | `reverse_word_keyframe_lightly_quantized` | 384 |
| 8 | `blend_screen` | 5,505 |

The most common animated codec is 6 (26,283 streams), then 3, then 4. Codec 2 is
implemented from the engine code and unit-tested on invented data only.

Common header: byte 0 codec, bytes 1 to 3 the rotation, translation and scale
channel counts. Offsets are relative to the stream start. Rotations are written
`x, y, z, w` and are normalised after reading, and a quantised quaternion is four
raw i16 words (the engine normalises; it does not divide by 32767).

**1, static.** Rotation `i` at `0x20 + i*8` (i16x4), translation `i` at
`[+0x0c] + i*12`, scale `i` at `[+0x10] + i*4`. The frame is ignored.

**2, uncompressed animated; 8, blend screen.** Per-channel strides at `+0x14`
(rotation), `+0x18` (translation), `+0x1c` (scale). Rotation as four floats at
`0x20 + i*stride + frame*16`, translation as three floats at
`[+0x0c] + i*stride + frame*12`, scale as a float at
`[+0x10] + i*stride + frame*4`. Codec 8's translation function is `0x0028c750`
(shared with codec 3), not codec 2's `0x002c4da0`, and its scale function is
codec 2's `0x002c4de0`; the layout the functions read is the same, which the disc
confirms for codecs 3 and 8 (codec 2 itself never occurs).

Codec 8's interpolated rotation function (`0x0028c530`) loads the four floats
with `movaps` (`0x0028c589`), so a codec 8 stream and its rotation stride must be
16-byte aligned in the resource; every retail one is
(`AnimationGraph::engine_problems` checks this and the other reader rules).

Codec 8 clips are **aim grids**, not time series: their "frames" are the cells
of a yaw/pitch grid, blended by aim weights at runtime. `AnimationClip::is_aim_grid`
reports them; a viewer should not play them as an animation (41% of them show
rotation steps over 90 degrees between consecutive cells, against 3% to 9% for the
time-based codecs).

**3, 8-byte quantised rotation only.** Rotation as i16x4 at
`0x20 + i*[+0x14] + frame*8`; translation and scale as floats exactly as in 2.

**4 and 6, byte keyframes; 5 and 7, word keyframes.** Every channel owns a
variable number of keys. A channel word `w`: `count = w & 0xfff`, `first = w >> 12`.

| Channel | Words | Key times | Values |
|---|---|---|---|
| rotation | inline at `+0x30`, 4 bytes per channel | at `[+0x14]` + `first` | i16x4 at `[+0x20]` + `first*8` |
| translation | at `[+0x0c]` | at `[+0x18]` + `first` | floats x3 at `[+0x24]` + `first*12` |
| scale | at `[+0x10]` | at `[+0x1c]` + `first` | float at `[+0x28]` + `first*4` |

Times are u8 (4, 6) or u16 (5, 7), `first` counts keys, so it is multiplied by the
time width for the time array. The key used at a frame is the last one with
`time <= frame` (bisection); a frame between two keys interpolates linearly
(rotation: the two raw quaternions weighted by the opposite time distances, then
normalised; the others by the usual fraction). Past the last key the value holds.

On all 498,239 (codec 4), 1,046 (5), 636,811 (6) and 5,377 (7) keyed channels on the
disc the key times are strictly ascending, the first key is at frame 0 and the
last at the final frame. Codecs 6 and 7 call exactly the same engine functions as
4 and 5; the meaning of "reverse" is not established (open item below), and
treating them identically decodes every channel with that structure.

Where this crate deliberately differs from the engine:

- The engine reads `static_size` as a signed 16-bit value (`movsx` at `0x279bd2`
  and `0x279c72`). The field is kept as `u16` and values of `0x8000` and up are
  rejected.
- Before the first key (`t_lo > frame`) the engine's weights at `0x28cdb0` go
  negative and extrapolate; this crate holds the first key. Past the last key the
  engine's rotation code reads the time at index `lo + 1` without checking
  against the key count (`0x28ce1e`); this crate holds the last key. Neither
  happens on the disc (all channels start at frame 0 and end at the last frame).
- A zero or non-finite quaternion is an error (`degenerate rotation`), not
  silently replaced by identity, so damaged data shows up in `h2 anim --all`.
- Every read made for a stream must lie inside that stream's declared bytes
  (`static_size` / `animated_size`); retail data satisfies this everywhere.
- The animation's node count must equal the graph's node count.

### Sampling

`AnimationClip::sample_frame(n)` evaluates frame `n` per node. `sample(f)` clamps
`f` to `[0, frame_count - 1]` and, for a fractional frame, blends the two
neighbouring frames (rotations along the shorter arc, then normalised; the engine
itself does not flip the sign in this case, and no clip on the disc needs it).
The engine's own interpolated functions are the same piecewise-linear blend.

### Composing a pose

These channels are the animation's own, in the node's local space; a caller
composes them onto a skeleton. The rule (settled by the pose viewer,
docs/apps/studio/rich-editors.md slice M1, against the engine's own composition
in [anim-sampling.md](../../engine/sim-anim/anim-sampling.md) and the Halo 1
converter's disc round-trip, [models.md](../../games/h1/objects/models.md)):

- A channel the animation supplies none for is the render model node's
  own default (`mode` node `+0xc` translation, `+0x18` orientation):
  `Pose::merged(&[NodeDefault])` fills them, keeping the animation's
  `has_*` flags. The graph's nodes and the render model's are the same
  list, indexed alike (the engine writes an animation's channels by node
  index into the object's nodes), so the graph is refused over when the
  counts disagree.
- The merged locals compose up the render model's parent links, Halo 2's
  rotation rule (the same as the converter's `mode::quat_matrix`):
  `Pose::world_matrices(&parents)`; a viewer's node matrices take the
  place of the rest pose (`scenario_edit::native_view::posed_nodes`).
- An overlay applies over a base pose with the engine's scaled-add rule
  (its mode 3, weight 0 to 1; 1 is the plain add, its mode 2):
  `Pose::add_overlay(&overlay, weight)` composes rotations `r ⊗ s'`,
  adds translations `weight·s`, scales `((s − 1)·weight + 1)·r`, per
  channel the overlay supplies.

## Vista/MCC form

`tags::vista_mcc_anim` converts a loose `jmad` tree between the Xbox cache form
and the Halo 2 Vista form, both ways (`crates/formats/tags/src/vista_mcc_anim.rs`,
tests `crates/formats/tags/src/vista_mcc_anim_tests.rs`). Labels in this section:
**V** checked on `disc/h2pc/mainmenu.map` (Vista) against the same graphs
in `disc/h2x/derelict.map`, method and counts in
[notes/2026-12-14-jmad-vista-mcc-form.md](notes/2026-12-14-jmad-vista-mcc-form.md);
**S** offset from the public MCC definitions at cache widths, not checked;
**Design** our choice.

```mermaid
flowchart LR
  X["Xbox: root 0xbc, element 0x6c,<br/>bytes in resource groups (+0xac)"] -- "to_vista_mcc: cut each animation from its group" --> P["Vista/MCC: root 0xac, element 0x60,<br/>bytes inline at element +0x28"]
  P -- "from_vista_mcc: pack into groups" --> X
```

| Root | Xbox | Vista/MCC | Evidence |
|---|---|---|---|
| size | `0xbc` | `0xac` | V |
| `+0x00..+0xac` | same bytes and fields | same | V |
| `+0x9` bit `0x10` | set | clear | V |
| `+0xac` resource groups, `+0xb4` static poses | blocks | absent | V |
| weapon type `+0x24`, `+0x2c` precache lists | group indices | empty | V |

| Xbox element | Vista/MCC element | Field | Evidence |
|---|---|---|---|
| `+0x00..+0x20` | `+0x00..+0x20` | name to weight | V |
| `+0x16` bit `0x10` | clear | bytes in a group | V |
| `+0x20` | none | parent graph index (u32) | V |
| `+0x24`, `+0x28` | none | group, offset | V |
| `+0x2c` | none | static pose index | V |
| `+0x2e..+0x34` | `+0x20..+0x26` | loop frame, previous and next variant | V |
| none | `+0x26` | two bytes of zero padding | V |
| `+0x34` inline data, always zero | `+0x28` data reference | the animation's bytes | V |
| `+0x3c..+0x4c` | `+0x30..+0x40` | data sizes | V |
| `+0x4c`, `+0x54`, `+0x5c`, `+0x64` | `+0x40`, `+0x48`, `+0x50`, `+0x58` | frame, sound, effect events, the block at `+0x64` | V |

An animation's bytes are as long as the sum of its seven data sizes (V);
`to_vista_mcc` cuts that many from its group at its offset. `to_vista_mcc` refuses a
group the caller cannot supply, an animation with flag `0x10` clear or
inline data, and any layout field not in the tables. Field names are S.

`from_vista_mcc` writes the fields only the Xbox form has:

| Field | Written | Evidence |
|---|---|---|
| groups | animations in animation order, each at the next 16-byte boundary; a new group when the next would end past `GROUP_CAP` (`0x8000`), so a larger animation has a group to itself | Design; retail offsets are 16-byte aligned (V) |
| group element | owner the tag, size, a local raw resource, `+0xc` -1, `+0x10` 1 | V |
| parent graph index | -1 | Design; most retail graphs (V) |
| static pose index, static poses | -1, none | Design |
| precache lists | empty | Design |

A Vista/MCC tree, then `from_vista_mcc`, then `to_vista_mcc` gives the same tree (**Test**
`from_vista_mcc_then_to_vista_mcc_restores_the_vista_mcc_form`). The other way round restores
only an Xbox tree already in what `from_vista_mcc` writes
(`to_vista_mcc_then_from_vista_mcc_restores_the_tree_and_bytes`).

## Using the decoder

```rust
use tags::anim::AnimationGraph;
use tags::sound::ResourceReader; // supplies raw resource bytes; see crates/apps/h2-tools/src/sound.rs

let graph = AnimationGraph::read(&mut map, tag_id)?;
let idx = graph.find_animation(map.strings(), "<mode>:<action>").unwrap();
let clip = graph.load_clip(idx, &mut resources)?;       // reads the resource, builds the clip
let pose = clip.sample(12.5)?;                           // Pose { nodes: Vec<NodeTransform> }
for (node, t) in graph.nodes.iter().zip(&pose.nodes) {
    let m = t.matrix();                                  // column-major T * R * S
    // t.has_rotation / has_translation / has_scale say whether the animation
    // supplied the channel; otherwise t holds identity for it
}
```

A viewer that draws many animations of one graph should call
`read_resource` once (it returns an `Arc<[u8]>`, capped at `MAX_RESOURCE_BYTES`,
256 MiB) and `clip_from_shared` per animation: the clips borrow the resource and
copy nothing. `clip_from_resource(&[u8])` copies only the animation's declared
span (`AnimationClip::declared_len`).

Per-frame work needs no allocation: `sample_into(f, &mut pose)` and
`sample_frame_into(n, &mut pose)` reuse the pose's storage.
`Pose::world_matrices(&parents)` composes the local transforms up the node tree
(`parents` is `graph.nodes[i].parent`, negative for roots, any node order) into
column-major world matrices. Check `clip.is_aim_grid()` before playing a clip
(codec 8, see above). `NodeTransform` is plain data:
`rotation: [f32; 4]` (x, y, z, w), `translation: [f32; 3]`, `scale: f32`.
These are the animation's own channels in the node's *local* space, with
the node tree given by `graph.nodes[i].parent`; the skeleton in the render
model is not combined here - "Composing a pose" above is how a viewer
does it (`Pose::merged`, `Pose::add_overlay`,
`scenario_edit::native_view::posed_nodes`).

## `h2 anim`

```sh
h2 anim <map> <jmad tag>                     # summary: nodes, modes, animation list with codecs
h2 anim <map> <jmad tag> --actions           # also list every action and its animation
h2 anim <map> <jmad tag> --anim NAME         # one animation in detail
h2 anim <map> <jmad tag> --anim NAME --json PATH [--force]   # sampled transforms
h2 anim <map> <jmad tag> --json PATH         # every animation of the graph
h2 anim --all [<map>]                        # decode and sample every frame; exit status 1 on any failure (a decoder panic counts as a failure)
```

JSON is written to the path the user gives, never over an existing file without
`--force`, and not through symlinks (the same `OutDir` guard as the other exporters).
It is streamed through a buffered writer one frame at a time, so memory stays
small for any graph; a failure part-way removes the partial file.
Each animation lists its nodes (`index`, `parent`, `name`) and then, per frame, one
object per node: `rotation` (`[x,y,z,w]`), `translation`, `scale` and a `has`
object saying which channels the animation supplied. Dumps of retail graphs are
game-derived data: keep them out of the repository (in a directory of your own, not `$TMPDIR`
or the tree).

## Validation on the retail disc

`cargo run --release -p tags --example anim_survey -- <disc.iso>` and
`h2 anim --all` decode every graph on every map, load each animation from its
resource, build the clip (which also samples the first and last frame) and sample
**every frame**. Results across the 30 maps (counted per map instance, so graphs
shared by several maps repeat):

- 2,268 graphs, 77,856 animations, 3,352,998 frames sampled, **0 failures**;
- 0 non-finite values; 0 channel-count mismatches; 0 animations with inline
  data or without data; 0 static streams on non-base animations;
- 6,432 modes, 70,817 actions, none out of range;
- clips by `(static, animated)` codec: (none, 3) 9,238; (none, 4) 3,599;
  (none, 5) 2; (none, 6) 4,362; (none, 8) 5,505; (1, 3) 13,817; (1, 4) 18,965;
  (1, 5) 63; (1, 6) 21,921; (1, 7) 384. Codec 2 never occurs.
- largest animation: 72 nodes, 1,362 frames.

Rotation continuity: the fraction of clips with a single-frame rotation step over
90 degrees is 8% for codec 3, 3% to 9% for the keyed codecs and 42% for the blend
screens (whose cells are not adjacent in time). This supports the decoding but is
not a proof of every value.

## Open items

- `reverse_*` codecs: same functions as the plain keyframe codecs. The two ints in
  each codec table record (`(1,0)`, `(2,1)`, `(2,2)`) and the engine's reason for
  separate ids are not explained.
- The per-frame offset stream after the movement is not decoded. It checks the size and finite values of the blend-screen
  fields. The graph sentinel's purpose remains unconfirmed.
- The blocks at `+0x3c`, `+0x44`, the `+0x54` string-ID pairs, `+0x5c..+0x88`,
  the `ik` blocks inside modes and classes, and the three unmodelled blocks of a
  weapon type are counted, not decoded.
- Inline animation data (flag `0x10` clear) is rejected: no animation on the disc
  uses it, so its layout is unverified.
- Vista/MCC form: whether the Xbox engine plays a graph `from_vista_mcc` wrote (no static
  poses, empty precache lists, its own grouping); whether the codec bytes of
  a Vista/MCC animation equal the Xbox group's bytes (the Xbox groups of the checked
  graphs are in the shared `mainmenu.map`, which `disc/h2x` lacks); MCC's
  form (S) beyond Vista's.
- Overlay (type 1) animations apply additively (`Pose::add_overlay`,
  above); blending several animations at once by weight, as the game does
  between states, is not implemented here.
