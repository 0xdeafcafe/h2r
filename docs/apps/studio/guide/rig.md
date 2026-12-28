# Rig and animation

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/rig.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Pose a character, change their bones, and make or change the clips that move them. A clip is one movement, such as a wave. Your disc is never written to.

**To open it:** **Animate > Pose**; a set of animations in the **Library**.

## What is where

- **Pose**: Put them in a pose, to keep or to save as a clip
- **Bones**: Add bones, move where they rest and say what they hang from
- **Match**: Give them a clip made on another skeleton
- **Poses**: The poses you kept
- **The timeline**: Under a clip: its frames, keys, sounds and moments

## Things people do first

1. **Turn a bone**: Click it, point beside them and press `R`, then move the pointer and click. `G` moves it, `S` sizes it in a clip.
2. **Turn it exactly**: Press `R`, then `X`, `Y` or `Z`, type the degrees and press `Enter`. `Escape` takes it back.
3. **Close a hand, look, blink**: **Hands** and **Face** have the fingers, the eyes, the brows and the mouth. **Mirror it** gives the other side the same.
4. **Keep the pose**: Press **Save as a clip**.
5. **Key a clip**: With a clip open, pose them at a frame and press `K`. `Space` plays it.
6. **Step through it**: `,` goes a frame back and `.` a frame on.
7. **Borrow a clip**: In **Match**, open a `.glb` or `.gltf` file, then press **Make the clip**.

## What Cmd+S keeps

The clips and bone changes, in your package. A pose is not in the game until you save it as a clip.

## What the game can't do

- There is a limit to how many bones a character can have. **Add a bone** says why when there is no room.
- A clip runs at 30 frames a second, up to 18,000 frames.
- Models that share a body or clips change together.

## What ick can't do yet

- Show a weapon in their hand while posing.
- Pick several bones at once in **Pose**.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

| Keys | What they do |
|---|---|
| `Space` | Play it here, or stop |
| `Home` | To the start |
| `End` | To the end |
| `,` | A frame back |
| `.` | A frame on |
| `J` | The frame with a key before |
| `L` | The frame with a key after |
| `I` | The part that repeats starts here |
| `O` | The part that repeats ends here |
| `K` | Key what is picked here, or the whole body |
| `A` | Key as I go, or not |
| `Shift+K` | What the game does at this frame |
| `Q` | Pick bones and change nothing |
| `G` | Move the bone picked with the pointer: X, Y or Z, a number, Return keeps |
| `R` | Turn the bone picked with the pointer: X, Y or Z, degrees, Return keeps |
| `S` | Size the bone picked with the pointer: a factor, Return keeps |
| `X` | After G or R: along X |
| `Y` | After G or R: along Y |
| `C` | Move a hand or a foot with its limb, or alone |
| `H` | Show his bones, or not |
| `Z` | The light on, or his plain colours. After G or R: along Z |
| `Shift+Z` | The next light |
| `T` | What moves in his materials runs, or stops |
| `Shift+T` | An eighth further through what moves in his materials |
| `M` | Mirror what is picked, or the whole clip |
| `Cmd+C` | Copy the keys picked, or those here |
| `Cmd+V` | Put the copied keys here |
| `Shift+Cmd+V` | Put the copied keys on the other side |
| `Cmd+D` | Duplicate what is picked |
| `Delete` | Delete what is picked |
| `Cmd+Down` | His bones |
| `Cmd+Up` | His clips |
| `1` | Seen from the front |
| `2` | Seen from the side |
| `3` | Seen from between the two |
| `4` | Seen from the back |
| `0` | Seen as it was at first |
| `F` | Show what is picked, or all of it |
| `Up` | The bone it hangs from, or the picked keys higher |
| `Down` | A bone that hangs from it, or the picked keys lower |
| `Left` | The bone beside it, or the picked keys earlier |
| `Right` | The bone on its other side, or the picked keys later |
| `Escape` | Let go of the keys picked, then the bones |

## Read next

- [Motion capture and your face](mocap.md): act it out instead
- [Voice and lips](voice.md): make their mouth move
- [Cinematic](cinematic.md): use the clip in a scene
- [Model](model.md): their looks
