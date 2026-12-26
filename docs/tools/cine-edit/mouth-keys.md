# Mouth keys

Status: Design. The one way to write what a mouth does, for lip sync and for cinematics. Nothing reads or writes it yet.
Code: to be `crates/formats/key-curves/src/mouth.rs` (`MouthKeys`). Beside it are `crates/tools/sound-edit/src/lipsync.rs` (`auto`, `curve_from_keys`) and `crates/tools/cine-edit/src/timeline.rs` (`Face::mouth`).
Switch: none.

A mouth is a weight over time for each of a few named shapes. The shapes
themselves are poses of one character's face and stay with the character, so
one line's keys play on any face.

```mermaid
flowchart LR
  A["A line's audio"] -->|lipsync| K["MouthKeys<br/>shape: weight over time"]
  R["A retail mouth curve"] -->|"shape open"| K
  P["Hand edits"] --> K
  K -->|jaw| J["one byte a tick<br/>in the line's sound"]
  K -->|"the character's shapes"| F["a face clip<br/>in a cutscene"]
```

## The format

```yaml
mouth:
  open:
    keys:
      - {at: 0, value: 0}
      - {at: 4, value: 0.8, ease: ease_in_out}
      - {at: 9, value: 0.1}
  teeth:
    keys: [{at: 9, value: 0}, {at: 11, value: 1}, {at: 13, value: 0}]
```

| Part | Rule |
|---|---|
| Type | `MouthKeys(BTreeMap<Shape, Keyed<f64>>)`. Each curve is a `key-curves` one, with its eases, handles and ends ([key-curves.md](../../formats/key-curves/key-curves.md)). A number in place of a curve holds all the way |
| Time | ticks, 30 a second, from the first sample of the line. Fractions are allowed |
| Weight | 0 to 1. A key outside is refused. A curve that swings past is cut to the range when it is read |
| A shape left out | 0 all the way |
| An empty map | a closed mouth. No `mouth` at all is different: use what the line has |
| Order | by name, so the same keys are the same file |

| Shape | The mouth |
|---|---|
| `open` | the jaw all the way down |
| `wide` | corners out, as in "see" |
| `round` | lips forward, as in "you" |
| `closed` | lips pressed, as in "m", "b" and "p". Not the same as no shape, which is the face at rest |
| `teeth` | lower lip under the upper teeth, as in "f" and "v" |

These five are the whole list. A name that isn't one is refused, so a
mistyped one is found. A character without a pose for a shape goes without it.

## Reading it

At a tick, the weights are read and, when they add up to more than 1, each is
divided by their sum. Then:

| For | Value |
|---|---|
| A face | the face at rest, plus each shape's difference from it by its weight, by the rule the game adds an overlay with (`Pose::add_overlay`) |
| The jaw | the sum of each weight by how far that shape opens the jaw, 0 to 1: `open` 1, `wide` 0.3, `round` 0.4, `closed` 0, `teeth` 0.1. These are defaults of a parameter: where the character has a pose for a shape, the amount is how far that pose opens the jaw |
| The game's curve | the jaw at each whole tick by 255, rounded (`lipsync`'s bytes) |

A retail curve, or one `lipsync::auto` draws, is `open` alone
(`Curve::from_samples`), and comes back as the same bytes when its keys keep
every tick. A line has as many ticks as its sound, rounded up.

## Where it is kept

| Place | Holds |
|---|---|
| A line's `.sound.yaml` (`mouth`) | the keys, or the list of bytes it holds today. The build writes the bytes |
| A cinematic's Face clip (`Face::mouth`) | the same map, in place of its one number. Time counts from the clip's own start, with its trim and speed, and its fades weigh it |
| A character's face shapes | not here: they are poses, beside the animation graph they are for |

A Face clip without `mouth` leaves the line's own. With one, it has the say
for as long as it shows.

## Who does what

| Part | Where |
|---|---|
| The type, its checks, `weights_at(tick)`, `jaw_at(tick)` and `bytes(ticks)` | `key-curves`, `mouth.rs`: both editors use that crate already, and it has no files, devices or clocks |
| Keys from audio, a character's shapes, the face at a tick, and a face clip of `MouthKeys` for a length | `anim-edit`, slice 4 ([animation-documents.md](../anim-edit/animation-documents.md)), over `sound_edit::lipsync` |
| Keys on a timeline, and the face clip laid over what the actor does | `cine-edit` and `workspace::cinematic`, which bakes an actor's poses already ([cinematics.md](../../apps/studio/cinematics.md#an-actor-on-its-way)) |

## Open

| Question | Proposed |
|---|---|
| Are five shapes enough? | start with five. Another is a new row here and a new name in the enum |
| The jaw each shape opens, without a pose to read it from | the defaults above are a first guess, to be set by looking at a face |
| A line that already has bytes and gets a Face clip in a cutscene | the game plays both. The build has to write the line again with no curve, under a path of its own, or the jaw opens twice |
