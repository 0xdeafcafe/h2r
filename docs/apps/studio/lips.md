# The Lips screen: a line and the mouth that says it

Status: Built. What it draws and does not do is in [Limits](#limits). The drawing it follows is [design/animation.md](design/animation.md#lips).
Code: `crates/apps/studio/src/ui/screens/lips/` (the screen), `crates/apps/studio/src/app/lips.rs` (what it shows and does), `crates/apps/studio/src/app/sound_mouth.rs` (the curve and its steps), `crates/apps/studio/src/app/lipsync.rs` and `crates/apps/studio/src/app/lipsync_face.rs` (the curve from a sound, the face), `crates/apps/studio/src/api/lips.rs` (`lips.view`, `lips.do`, `lips.lines`), `crates/tools/sound-edit/src/words.rs` (the words). Tests: `app/lips_tests.rs`, `api/lips_tests.rs`, `ui/screens/lips/tests.rs` and in its parts, `crates/tools/sound-edit/src/words_tests.rs`.
Switch: none.

A `snd!` that has a mouth opens with **Wave** and **Lips** at its top. Lips
shows the face of who says the line over its words, the shape for each part
of them and the curve the game plays.

```text
 Wave|Lips  Speaker  Take  | from the sound, or from, from the words | undo     Seen from Show | light
+-------------+--------------------------------------------------+--------------------+
| Lines       |                                                  | Properties         |
| by scene    |              the speaker's face                  |  Mouth at 0.42 s   |
| or speaker  |                                                  |  The words         |
| search      |  0.42 s                "the line, as it is said" |  Whole line        |
| v x05     4 |--------------------------------------------------+--------------------|
|   a line    | The line      loudness                           |                    |
|   a line    | Words         [ To ][ war ]                      |                    |
| v c05     2 | Mouth shapes  [t][o][w][ar]                      |                    |
|   a line    | Mouth open    o----o--o-----o                    |                    |
+-------------+--------------------------------------------------+--------------------+
```

```mermaid
flowchart LR
  P[a press, a drag, a key] --> B["app::lips<br/>lips_act"]
  A["lips.do"] --> B
  V["lips.view"] --> B
  B --> S["Sheet<br/>words, shapes, what drew the curve"]
  S --> C["the curve<br/>one byte a tick"]
  S -->|Save| F["lips/*.yaml in the package"]
  C -->|Export map| M["the sound's extra info"]
```

## What is kept

The game keeps one number a tick, 30 a second: how far open the mouth is. The
words and their shapes are Studio's own (`Sheet`).

| Part | Kept in | Reaches the game |
|---|---|---|
| The curve | the open map's sound, at the length it came with (`App::sound_mouth_put`) | with the map that is exported |
| The words, their shapes, the gain | `lips/<sound>-<range>-<take>.yaml` of the package that is saved to, on Save (`App::lips_keep`) | they do not |

One change is one step of the sound's own Undo, with the words and the curve
in it. A drag is one step however long it is (`Bench::run`).

## What draws the curve

The curve is what was drawn, opened further and softened
(`sound_edit::words::finish`). `By` says what drew it.

| From | Is | A change to a word |
|---|---|---|
| The sound came with it | the disc's curve | leaves it |
| **From the words** | each shape's part of the jaw | draws it again |
| **From the sound** | how loud the line is, or a file, or the new line a voice said | leaves it |
| A hand's keys | straight lines between them | leaves it |

- A key on a curve that was drawn takes the curve as it is seen: its gain and
  softness are then in the keys.
- **The mouth it came with** puts the disc's curve back and leaves the words.
- A curve another call draws (`sound.mouth`, `lipsync.set`) keeps the words.

## The words

A line nobody changed has the words the level shows for it in English,
found by the sound's own name in its strings, and put where they are heard
([how](../../tools/anim-edit/animation-documents.md#a-lines-words)).
**Shown** in **The words** lists every language, and a press takes one.

What is typed is fitted 0.6 s after the last letter, or when the box is left.
A word nothing was heard for is gold, and the status bar counts them; a press
there goes to the first.

| Gesture | Does |
|---|---|
| Drag a word, or its edge | moves it between the words beside it. Its shapes stretch with it |
| Drag a shape's edge | makes it longer from the one beside it |
| Click a shape | asks for another, over it |
| Double click a word | puts the playhead on it |
| Drag a key, double click the curve | changes how open it is, keys it there |

## The face

The speaker is the one picked for the sound, else the one the sound names
([rich-editors.md](rich-editors.md#lipsync-face) has how). With neither the
screen asks, over the picture. A face whose model has no mouth that moves
says so, and the line gets its curve all the same.

The picture is drawn at twice the size it is shown and only when something in
it changed (`Portrait`). A frame that does not show it lets it go.

## Lines

Every dialogue sound of the level, under its scene or under who says it, both
read from the sound's path (`scene_of`, `who_of`). A search looks in the
names, in who says them and in what is said in every language.

## Keyboard

The Shortcuts page and the cheat sheet have them all, under Lips
(`app/shortcuts.rs`). Those of the timeline work in the picture too.

| Key | Does |
|---|---|
| 1, 2 | the wave, the lips |
| Space, Home, End | play or stop, to the start, to the end |
| J, L | the key before, the key after |
| Comma, full stop | a tick back, a tick on |
| K | keys how open it is here |
| I, O | the part that repeats starts, ends here |
| Delete | takes the picked keys away |
| F | shows all of it |
| Escape | lets go of the keys, the shape, then the word |

## Agent API

| Method | Is |
|---|---|
| `lips.view` | what is shown and picked, the words, the shapes and the keys. Its parameters change what is shown |
| `lips.do` | anything a press does, by its name (`app::lips::Act`) |
| `lips.lines` | the Lines pane |
| `lipsync.*`, `sound.mouth` | the curve alone, without words |
| `lipsync.face` | the face as a PNG |

Shapes are in [agent-api-methods-assets.md](agent-api/agent-api-methods-assets.md).

## Limits

| Drawn or asked for | What there is |
|---|---|
| The shapes on the face | the picture and the game show how far open the mouth is. The shapes make that curve and are kept with the words |
| Pictures in the grid of mouths | icons |
| **Looks at**, **Brows**, **Blinks** | not there: the sound's facial sequence is neither read nor written |
| **Between keys** | straight lines, a byte a tick |
| A slower line | not there: it plays at the speed it has |
| A mouth for a line that came without one | refused. The curve keeps the length it came with |
| A line of a shared map, or one split over several sounds | shown, and refused when it is changed |
| The words the level shows | not changed by what is typed here. Its strings are |
| Other languages | words are taken apart as English is spelt |

## Related

- [design/animation.md](design/animation.md): the drawing.
- [rich-editors.md](rich-editors.md#sounds-and-facial-animation): the sound's data, and the curve from a sound.
- [mouth-keys.md](../../tools/cine-edit/mouth-keys.md): shapes as keys, for a cinematic.
