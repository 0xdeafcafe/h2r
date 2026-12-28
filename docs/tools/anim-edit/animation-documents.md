# Animation documents: the graph, the clip, the rig and the mouth

Status: Built. The Rig screen ([rig.md](../../apps/studio/design/rig.md)) edits the bones.
Code: `crates/tools/anim-edit/src/graph.rs` and `graph/` (`Graph`, `Edit`, `GraphDoc`), `clip.rs` (`ClipEdit`), `layers.rs` (`Layer`), `foot.rs`, `mirror.rs`, `ik.rs`, `rig.rs` (`Limit`), `mouth.rs` (`Face`), `fit.rs`; `crates/formats/key-curves/src/mouth.rs` (`MouthKeys`); `crates/tools/sound-edit/src/mouth.rs` (`hear`); `crates/tools/mesh-edit/src/ops/weights.rs`; `crates/tools/geometry-edit/src/rig.rs` (`RigEdit`) and `skin.rs`; in `crates/apps/studio/src/`, `app/anim_graph.rs`, `app/anim/clip.rs`, `app/anim/mouth.rs`, `app/rig.rs` (`MarkerEdit`), `app/rig/bones.rs` (`BoneEdit`), `api/anim/graph.rs`, `api/anim/clip.rs`, `api/anim/mouth.rs` and `api/geometry/rig.rs`.
Tests: `crates/tools/anim-edit/src/graph/tests.rs`, `clip_tests.rs`, `rig_tests.rs` and `mouth_tests.rs`, `crates/formats/key-curves/src/mouth_tests.rs`, `crates/tools/sound-edit/src/mouth_tests.rs`, `crates/tools/mesh-edit/src/ops/weights_tests.rs`, `crates/tools/geometry-edit/src/rig_tests.rs` and `skin_tests.rs`, `crates/apps/studio/src/api/anim/graph_tests.rs`, `clip_tests.rs` and `mouth_tests.rs`, `crates/apps/studio/src/api/geometry/rig_tests.rs`, `crates/apps/studio/src/app/rig/bones_tests.rs`.
Switch: none.

What a creature, a weapon or a vehicle does is a graph: which clip plays
in which state, and how one state goes to the next. This page is the
documents behind an editor for it. They draw nothing.

```mermaid
flowchart LR
  G["Graph<br/>sets, states, transitions, events"] --> C["Clip<br/>keys per bone, layers"]
  C --> R["Rig<br/>IK, limits, parents, weights"]
  A["A line's audio"] --> M["Mouth<br/>face shapes as keys"] --> C
  C --> S["Save<br/>the animation package item"]
  G --> T["Save<br/>the tag's fields and lists"]
```

Every document lives in `anim-edit`: no files, clocks, threads or devices
in it, so a browser runs the same code. Studio adds the open map and the
undo steps.

## What there is

| Part | Where | What it does |
|---|---|---|
| Read a graph, every codec, pose and compose | `tags::anim`, `tags::anim_sample` ([animation.md](../../formats/tags/animation.md)) | the game's own data, decoded |
| A clip as sparse keys, with undo | `anim_edit::AnimDoc` | one key per bone, channel and frame, stepped, linear or smooth |
| Retarget and glTF import | `anim_edit::retarget`, `gltf_clips` | a clip onto another skeleton |
| The Clip screen, `clip.*` and `anim.*` | [animation-editor.md](../../apps/studio/animation-editor.md) | timeline, curves, gizmo, checks, Save to a package |
| Arms and legs that reach a point, a held hand, look, mirror | `anim_edit::ik`, `anim_edit::mirror` ([pose-studio.md](../../apps/studio/pose-studio.md)) | one pose; a clip uses them frame by frame |
| A mouth curve from audio | `sound_edit::lipsync` | how far the jaw is open at each tick |
| A line's words where they are said | `sound_edit::words` ([lips.md](../../apps/studio/lips.md)) | a shape for each part of a word, and the jaw's curve for them |
| A mesh's own weights through a cut, a copy or a new level of detail | `mesh_edit`, `geometry-edit/src/grow.rs` ([modeling.md](../mesh-edit/modeling.md)) | interpolated, and the strongest kept where a vertex has room for fewer |
| Keys and curves | `key-curves` ([key-curves.md](../../formats/key-curves/key-curves.md)) | the one curve type |

## The slices

| # | Slice | Adds | Calls |
|---|---|---|---|
| 1 (built) | [The graph](#the-graph) | sets, states, overlays, transitions, damage and events, read and edited | `anim.graph`, `anim.graph.find`, `anim.graph.clip`, `anim.graph.edit` |
| 2 (built) | [Clips](#clips) | insert, cut, trim, loop, retime, mirror, layers, foot lock | `anim.clip.edit`, `anim.clip.layers` |
| 3 (built) | [The rig](#the-rig) | chains with a pole, joint limits, parents, bones, markers, weights | `anim.clip.edit` for the first three; `rig.read`, `rig.bones`, `rig.markers`, `rig.bind`, `rig.paint`, `rig.weights` |
| 4 (built) | [The mouth](#the-mouth) | mouth shapes on the character's face, from a line | `anim.mouth.shapes`, `anim.mouth.auto`, `anim.mouth.keys`, `anim.mouth.clip` |

## The graph

```text
 mode ─ weapon class ─ weapon type       a set: combat · rifle · br
   ├─ actions       idle ──────────────► clip 12
   ├─ overlays      aim_still_up ──────► clip 40
   ├─ transitions   idle ─► crouch idle, through clip 132
   └─ damage        h_kill, from the front, head ──► clip 101
 clip ─ events      left foot at 11, sound 3 at 4
```

`Graph::read` reads a graph from any `Source`: something that gives bytes
at an address and the text of a name. `Set` is a weapon type's place and
prints as `combat:rifle:br`.

**Which set the game uses.** A state is looked for in the exact mode, then
in `any`; within each, the exact class, then `any`; within each, the exact
type, then `any` (`Graph::find`; the engine's search,
[animation-manager.md](../../engine/sim-anim/animation-manager.md#graph-lookup)).
Actions and overlays are searched apart.

**Damage** is by where the hit came from (front, left, right, back) and the
part hit (gut, chest, head, then each limb's two parts). The order is **V**:
the clips' own names on the disc's characters spell it.

**Frame events** are numbers. Four have words: 0 the primary key, 1 the
secondary key, 2 the left foot, 3 the right foot
(`crates/games/h1-assets/src/models/jmad/player.rs`). 5 to 8 are change
points A to D ([below](#ways-between-states)). The rest read as `event 10`.

| Edit (`Edit`) | What it does |
|---|---|
| `play` | a state, an overlay, a transition or a damage part plays another clip |
| `add_state` | a state or an overlay, with the mode, class and type it needs |
| `add_transition` | from a state to another, through a clip |
| `link` | the moment of the clip being left that a transition waits for ([below](#ways-between-states)) |
| `copy_set` | a weapon type's whole set under another name |
| `rename` | a mode, class, type, state or overlay; a state's transitions follow |
| `remove` | any of these, with the transitions out of it and those that would arrive nowhere |
| `add_event`, `move_event`, `remove_event` | a clip's frame, sound and effect events |
| `loop_from` | the frame a clip repeats from |

An edit names what it changes, never an entry's number, so a list that
the game keeps in name order can move under it. A batch of edits is one
undo step, all or none.

**Two hosts run the same edits** (`graph::apply` over `Host`):

| Host | Where | Undo |
|---|---|---|
| `GraphDoc` | the tag's bytes in memory: a browser, a test, a tool | its own. Untouched, or undone to the start, it gives back the bytes it was given |
| the open map's tag | `app/anim_graph.rs` over the tag document | the tab's, with the tag form's edits, and saved as they are |

`GraphDoc` writes in place where it can. A list that grows goes to the end
of the tag's bytes and the old one is left, so nothing else moves.

In Studio a list grows only with map growth on. The refusal says so.

`anim.list`, `anim.read`, `anim.pose`, the Clip screen and the Model
tab's player read the draft (`TagDoc::draft_space`), and read it again
when an edit changes the graph (`TagDoc::draft_mark`). An unsaved edit
plays there, and an undo takes it back.

### Ways between states

A transition plays its clip from the first frame when he goes from the one
state to the other. Its `link` says when that clip may start:

| `link` | The clip starts |
|---|---|
| 0 | at any frame of the clip being left |
| 1 to 4 | where the clip being left has frame event 5 to 8 (change points A to D), or at most two frames before it |

The game matches it in `1ccda0`, ported in
`crates/engine/engine/src/sim_anim/manager/channel_blend.rs`. The tag has no
place for a frame to arrive at, or for a foot to be on, and none for a
condition: the game itself picks the state. `graph::change_point`,
`graph::CHANGE_LEAD` and `Clip::change_frames` say where a way can be taken,
and `Edit::Link` ties it.

## Clips

A clip plays at whole frames, so those are what an edit gets right. Each
one works out what every frame should show, keeps the keys that still show
it, with their eases and slopes, and puts straight lines where they do not
(`fit`, over `key_curves::Curve::from_samples`). A frame is within 0.02
degrees, or 0.0002 units, of what it should be.

| Edit (`ClipEdit`) | What it does |
|---|---|
| `insert`, `cut`, `trim`, `reverse` | time opens, closes or runs back. The curve on each side of a cut keeps its shape |
| `retime` | a stretch plays in another number of frames |
| `warp` | a `Curve<f64>`: at each new frame, the old one to show |
| `loop` | the last frames blend round to the first pose, with the root's travel kept or not |
| `mirror` | each bone takes its opposite's keys, by the names `pose.mirror` pairs. Exact, key for key |
| `foot_lock` | a foot stays where it is put, by the leg's two-bone solve, and is brought there and away over a few frames |

Two reads find what an edit puts right: `slides` (a foot that moves while
it is on the ground, at the frame it is furthest) and `past_limits` (a joint
turned further than it may). `slides` finds nothing for a body whose feet are
not under a calf and a thigh, as an Elite's, and `feet_not_followed` says so.
The Clip screen's Check and `anim.check` say
them in words. `AnimDoc::rename` changes a new clip's name, with no step of
Undo.

A list of edits is one undo step, all or none (`AnimDoc::edit`). Mirror and
foot lock need the model's rest, so a model that uses the graph.

**Footfalls** are given, or found where an ankle is within 5 % of the leg's
length of its lowest and moves less than 2 % of it a frame, for three
frames or more. A clip that walks on the spot needs `travel`, how far the
game moves the model a frame.

**Events stay with their poses.** They are the graph's, not the clip's, so
`anim.clip.edit` answers `graph_edits`: the `move_event`, `remove_event`
and `loop_from` that bring them along, for `anim.graph.edit`. They count
from the clip as it was before the edit, so run them before the next one.

```text
 the document's own keys
   + layer "breathe"   add,     all bones,      weight 1
   + layer "reload"    replace, arms and hands, weight 0 ─ 1 ─ 1 ─ 0
   = what plays, what a build bakes
```

**Layers** (`Layer`) are other clips laid over the document's own keys, the
lowest first. `add` puts a clip's changes on top by the rule the game adds
an overlay with; a whole clip added gives how it differs from its own
first frame. `replace` takes the place of what is there. The weight is a
number or a `Curve<f32>`. A package's `.anim.yaml` keeps them (`layers`),
so they are still apart when it is opened again; `flatten` puts them into
the keys.

**Limits.**

- A loop and a foot lock work on the document's own keys, so its layers
  are flattened first. Time edits and mirror take the layers along.
- A document's stored key is a whole frame with one slope for both its
  sides, which is what the Clip screen edits and a package holds.
  `key-curves` does the work, and its bends that need more are written as
  straight lines.
- An event cannot be moved past the number of frames the graph gives a
  clip, which changes when the clip is built. `notes` says which.
- A build refuses a clip with root movement (`frame_info_type`), as it
  does without these edits.

## The rig

| Part | What it is | Where it is kept |
|---|---|---|
| Chain | a bone, the bones above it that turn to bring it to a point, a pole and how much | keys of the clip |
| Limit | how far a joint turns from rest: a cone and a twist, or a hinge | the clip's document and its `.anim.yaml` |
| Parent | a bone that follows another for part of a clip | keys of the clip |
| Bone | a name, the bone it hangs from, and where it rests from that | [every tag](#bones) that has the skeleton |
| Marker | a name, a bone, a place and a turn | the model's tag |
| Weights | up to four bones a vertex, adding to one | the model's section |

### Joints in a clip

More `ClipEdit`s, so a list of them is one undo step with the rest. All but
`limit` need the model's rest, and flat layers.

| Edit | What it does |
|---|---|
| `reach` | turns the bones from `start` down so that `bone` is at a point of the model, or at one that rides on another bone (`on`). A hand or a foot needs no `start`. It keeps its own turn |
| `follow` | holds a bone to another, as the two are at the first frame, whatever its own parent does |
| `limit` | gives a joint a limit or frees it. It changes no key |
| `keep_limits` | brings joints that turn past their limits back to them |

```text
          shoulder ─ elbow ─ wrist ─ hand ──► target
  2 bones   ik::solve: one answer, bent toward the pole
  more      the points move from the target back and from the shoulder out,
            until the hand is there; then the bend is turned to the pole
  limits    from there each joint turns as far as it may, the hand's end
            first, and the nearest it came is kept
```

A `reach` comes on over `ease` frames before its stretch and goes off after
it; a `follow` only goes off, since it starts where the bone already is. In
those frames, and with a `weight` under 1, each joint is part of the way
between its own turn and the solved one. What a reach cannot make is said
(`0.120 short at most`).

A limit is in degrees from the model's rest. `cone` is `swing`, how far the
bone leans any way, and `twist`, two angles about its own length. `hinge` is
an `axis`, given as the bone rests, and two angles. A build plays the keys
as they are and knows no limits.

### A clip from another skeleton

`match_bones` says which bone is which, and why. It goes down this list, and a
bone found on the way tells of the next.

| Step | Finds | Reason |
|---|---|---|
| Chosen | what somebody said, a bone left out too | `choice` |
| Name | `LeftForeArm`, `mixamorig:LeftForeArm` and `l_forearm` are one: the side, then the words | `name` |
| Trunk | the bone all the known ones hang from: `Hips` and `pelvis` | `place` |
| Between | a run between two known bones, in order and by how far along each stands. How the arms are held at rest does not matter | `place` |
| Beside | a bone that hangs from a known one, by where it stands from it | `place` |

A left bone is never matched to a right one, and no bone of ours is given
twice. With under three known by name, place alone is asked first.
`neighbour` is what a bone that was not found might follow instead.

`carry` makes the clip:

```text
  theirs at a frame ─► how far each bone has turned from rest, in the model
                              │  turned to face as he does
                              ▼
  ours at rest ─► arms and legs brought to how theirs are held ─► turned as far
                              │
                hips: their way, by how much longer our legs are
                              ▼
                keys ([`fit`]) ─► feet held where they stand (`foot::lock`)
```

`Fit` has the size, whether feet stand still, whether hands go where theirs
went (`ik::solve`, from the hips) and whether he walks or stays on the spot.
Other bones keep their lengths, so a bone that slides in their clip does not
in his. `retarget` is for two skeletons made alike: it carries a turn in the
bone's own axes, and what slides, slides.

### Bones

The game keeps a character's skeleton in up to six lists and reads each by
place, so `rig.bones` (`App::edit_bones`) writes them all, as one undo step
of the tags.

| Tag | Has |
|---|---|
| `mode` | the bones, where each rests, and the way back from there for the skin |
| `hlmt` | the same again, and with damage, which part of him each bone is |
| `jmad` | the bones, which are of which arm, and in every clip how many it is for. A graph that takes its clips has a map from these bones to its own |
| `coll`, `phmo` | the bones, by name and link |

A body and its clips are often shared, by a marine and his sergeant say. The
edit goes to every model that shares either, and the answer names them
(`models`). Collision or physics with another number of bones is another
model's, borrowed, and stays as it is.

| `do` | Changes | Leaves |
|---|---|---|
| `add` | a bone at the end of each list, under any other | every clip, vertex and marker: they know a bone by its number |
| `rename` | the name in each list | what other tags call it |
| `move` | where it rests, and what is under it with it | the skin, which is measured from the new place |
| `link` | what it hangs from | where it stands. A clip that turns it turns it from the new parent |
| `follow` | the bone a part with no weights goes with | parts with weights: those take `rig.bind` or `rig.paint` |
| `remove` | the last bone, when this project added it | |

A bone is refused where the game has no room for one:

| Where | Why |
|---|---|
| Past 255 bones | a clip counts them in a byte |
| At 32, 64 or 96 bones, with clips | a clip has a bit for each bone, 32 to a word, and no word for the next |
| A body with mixes of bones (`mode` `+0x34`) | the mixes are numbered after the bones |

`remove` names what still has the bone: a bone under it, a marker, a part, the
skin of an open section, or the clips that move it.

An open clip or pose goes on with the skeleton as it is by then
(`AnimDoc::follow`), and what it held for a bone that is gone comes back with
an undo. A clip saved before a bone was added still builds. One saved before a
bone was renamed or linked is refused, and says to save it again.

### Markers

A marker is a place other things ask for by name: a grip, a muzzle, a
badge. A name may have several places, each for any variant or for one
region and permutation. `rig.markers` runs `add`, `set`, `rename` and
`remove` through the tag document (`App::edit_model_markers`), so they undo
and save with the tag form's edits. A rename changes this model alone;
[`string_id.rename`](../../apps/studio/string-ids.md) also changes what asks
for it.

### Weights

Weights belong to a section of the render model, open in edit mode, and
each edit is an undo step of the map ([modeling.md](../mesh-edit/modeling.md)).

**Automatic weights** (`rig.bind`) start each vertex on the nearest bone
behind its surface and measure to every other bone along the surface, not
through the air, so a hand by a hip does not follow the leg. A bone is a
line from its joint to each joint after it; the last of a limb runs on for
half its parent's length. `sharpness` says how quickly a bone lets go. A
loose piece with no bone behind it goes by the nearest.

**Painting** (`rig.paint`) is add, take, smooth and set, within a brush, for
one bone. The vertex's other bones give and take in their own shares, so
they still add to one. Where there is no other, the bone's parent takes it.
A stroke stays on the surface joined to the point under it, so it does not
reach the next finger. The Model view poses the unsaved weights, with any
bone the stroke brings to the section (`App::section_edits`).

A vertex names a bone by its place in the section's node map, and its row
has room for one, two, three or four. An edit that fits both is written in
place. One that does not writes the section again with the row and the map
it needs (`geometry-edit/src/skin.rs`):

| Section | Holds | What an edit may need |
|---|---|---|
| on one bone whole | no bone a vertex, no map | a row with bones and a map. A longer resource list, so a running game takes it on a reload |
| one bone a vertex | a map | a wider row, a longer map |
| up to four | a map | a longer map |

A section draws with at most 40 bones (`MAX_BONES`); an edit past that is
refused. Lower levels of detail are filled with
`geometry.lower_lods {auto}`, which takes the weights along.

## The mouth

The game plays one number for a mouth: how far the `talk` overlay is
blended ([rich-editors.md](../../apps/studio/rich-editors.md#sounds-and-facial-animation)).
A full face in a cutscene is a clip.

```mermaid
flowchart LR
  L["A line's audio"] -->|anim.mouth.auto| K["MouthKeys<br/>shape: weight over time"]
  K <-->|anim.mouth.keys| S["The line<br/>.sound.yaml, or the map's jaw curve"]
  P["A pose"] -->|"anim.mouth.shapes set"| F["The character's shapes<br/>mouth_open, mouth_wide .."]
  K --> C["An overlay clip"]
  F --> C
```

The keys are [mouth keys](../cine-edit/mouth-keys.md): five shapes, each a
weight over time, and the same for every character. This part gives them a
face and an ear.

### The character's shapes

A shape is an **overlay clip of the character's graph** that plays as
`mouth_open`, `mouth_wide`, `mouth_round`, `mouth_teeth` or `mouth_closed`,
found where the game finds `talk`. Frame 0 is the shape, held as a change
from rest. So a shape is keyed, saved and built as any clip is, and there is
no other file.

| `open` comes from | When |
|---|---|
| a draft or clip `mouth_open` | there is one |
| the graph's `talk` overlay | there is not |
| the jaw bone turned by 20 degrees | nor is there a `talk`. A guess |

Any other shape with no clip shows as `open`, by as much as it opens the
jaw, so a character with a jaw alone still talks.

A build lays the same shapes over a cinematic's actors
([cinematics.md](../../apps/studio/cinematics.md#a-mouth-on-the-timeline)). It
takes `mouth_open` or `talk` and never the guess: a character with neither
stops it, by name.

To make one, pose the face in any document and keep that frame
(`anim.mouth.shapes` with `set`). It takes the bones under the head, or the
bones named, as one undo step of the shape's clip.

How far a shape opens the jaw is measured against `open` where both are
posed and there is a jaw bone (`Face::jaw`). Otherwise it is the usual
amount (`Amounts::JAW`).

### A line's shapes

`sound_edit::mouth::hear` starts from the classes `sound_edit::lipsync` puts
each tick in, and tells vowels apart by their first two resonances.

| Heard | Shape |
|---|---|
| a vowel with a high first resonance, "ah" | `open` |
| a low first and a high second, "ee" | `wide` |
| a low first and a low second, "oo" | `round` |
| an even hiss, "f" and "th" | `teeth` |
| a hiss that is all high, "s" | `wide`, a little |
| the silent tick before a voice starts, "p" and "b" | `closed` |

A vowel is as strong as it is loud. Straight lines join the keys, as few as
keep near every tick. It hears no words: a hum, an "m" inside a word and a
"sh" are taken for their nearest. Audio under 8 kHz gives `open` alone, by
loudness.

### A line's words

`sound_edit::words::fit` puts the words of a written line where they are said
and gives each part of them a shape. It is our own method (**Design**), and a
start for a hand to finish.

| Step | Does |
|---|---|
| Spell (`spell`) | takes a word apart by how English is spelt, the longest spelling first, into pieces that are each a vowel, a voice, a hiss or a stop, with a shape and how much of it. A letter twice is said once, and the "e" that ends "gone" is not said |
| Listen | `sound_edit::lipsync` puts each tick in a class: a voice, a hiss, a stop's silence or nothing |
| Lay (`lay`) | finds the cheapest way to lay the pieces over the ticks in order. A piece costs more on a class that is not its own and the further it is from as long as its kind usually is. Nothing may be said between two words |

- A vowel's shape is as strong as it is loud, 0.35 of it at the least.
- A word is `heard` when half of its vowels' ticks have something said in
  them, or when a person put it there.
- More pieces than ticks are refused.
- `curve` turns the pieces into the game's curve: one shape turns into the
  next over a tick, and each opens the jaw by its part (`Amounts::JAW`).
- `place` and `place_piece` move a word and a piece. Neither crosses the one
  beside it.

The same line gives the same words each time. A number is a vowel for each
digit, and another language is read as if it were English.

### Where it goes

| Line | Keeps |
|---|---|
| a package's sound | the keys, in `.sound.yaml` (`mouth`). The build works out the game's curve, for an added sound and for one that replaces the map's |
| a sound of the open map | the jaw's curve alone, at its stored length. One that came without a mouth keeps it in the package, in `.mouth.yaml` ([sound.md](../../formats/tags/sound.md#giving-a-sound-a-mouth)) |
| a cutscene | an overlay clip of the shapes, one frame a tick (`anim.mouth.clip`), laid over what the actor does |

## Not built

- A bone past a multiple of 32 on a character with clips: every clip would
  need its bits written again with another word.
- Taking out a bone the character came with.

## Not verified

- What frame events from 4 up do. The disc's own use of them: 4 and 5 near
  the end of a step or a move, 9 at the start of a turn, 10 where a body
  falls.
