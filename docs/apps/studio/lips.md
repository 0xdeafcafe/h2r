# The Lips screen: a line and the mouth that says it

Status: Built. What it draws and does not do is in [Limits](#limits). The drawing it follows is [design/animation.md](design/animation.md#lips).
Code: `crates/apps/studio/src/ui/screens/lips/` (the screen), `crates/apps/studio/src/app/lips.rs` (what it shows and does), `crates/apps/studio/src/app/sound_mouth.rs` (the curve and its steps), `crates/apps/studio/src/app/lipsync.rs` and `crates/apps/studio/src/app/lipsync_face.rs` (the curve from a sound, the face), `crates/apps/studio/src/api/lips.rs` (`lips.view`, `lips.do`, `lips.lines`), `crates/tools/sound-edit/src/words.rs` (the words), `crates/tools/sound-edit/src/lag.rs` and `crates/apps/studio/src/app/lips/matching.rs` (**Match the sound**). Tests: `app/lips_tests.rs`, `api/lips_tests.rs`, `ui/screens/lips/tests.rs` and in its parts, `crates/tools/sound-edit/src/words_tests.rs`.
Switch: none.

A `snd!` that is speech opens with **Wave**, **Lips** and [**My face**](face-page.md) at its top. Lips
shows the face of who says the line over its words, the shape for each part
of them and the curve the game plays.

The bar over the face holds **Speaker** and **Seen from**. **Show** picks
what is drawn over the face. The timeline's **Take** switches the sound
and mouth together, stopping the line and returning to the start.
**Speed** changes the preview's playback rate and pitch, with the ruler
and loop staying in the line's own time. **Clips** shows brows and blinks
as keys and **Curves** also shows their values between keys.

```text
 Wave|Lips|My face | Speaker | from the sound, or from, from the words | undo | Seen from | Show | light
+-------------+--------------------------------------------------+--------------------+
| Lines       |                                                  | Properties         |
| by scene    |              the speaker's face                  |  Mouth at 0.42 s   |
| or speaker  |                                                  |  Face              |
| search      |  0.42 s                "the line, as it is said" |  The words         |
| v x05     4 |--------------------------------------------------+--------------------|
|   a line    | The line      loudness                           |  Whole line        |
|   a line    | Words         [ To ][ war ]                      |                    |
| v c05     2 | Mouth shapes  [t][o][w][ar]                      |                    |
|   a line    | Mouth open    o----o--o-----o                    |                    |
|             | Looks at                                         |                    |
|             | Brows         ◇           ◇                     |                    |
|             | Blinks             ◇◇◇                         |                    |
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
  C -->|Save| Y["sources/mouths/*.mouth.yaml<br/>and a patch, in the package"]
  C -->|"a map saved as a file: Save"| M["the sound's extra info"]
  Y -->|"the level's build, Export map"| M
```

## What is kept

The game keeps one number a tick, 30 a second: how far open the mouth is. The
words and their shapes are Studio's own (`Sheet`).

| Part | Kept in | Reaches the game |
|---|---|---|
| The curve of a line that came with one or without | `sources/mouths/<sound>.mouth.yaml` of the package that is saved to, and a `raw` patch of the sound, on Save (`App::mouths_keep`). The file has only the takes that were drawn. Drawn back to what the sound came with, a take goes out of it on the next Save | with the level that is built. The sound's audio is not touched |
| The curve of a line whose mouth is in a shared cache | the same file and patch, with a copy of every mouth the sound has (`whole: true`). Drawn back to what the sound came with, the copy goes on the next Save | with the level that is built. The shared cache is not written, so other levels keep the mouth they have |
| The words, their shapes, the gain, the way mouth keys join, the brow and blink keys | `lips/<sound>-<range>-<take>.yaml` of the package that is saved to, on Save (`App::lips_keep`) | they are Studio editing and portrait data |

Save from Lips keeps the mouth and its timing sheet. At the end of the
line the preview holds the last mouth sample, which **Key it here** uses.
Home and End change the value of a focused Properties slider at the
current playhead tick.

**Export map** writes the curves the package has, and those not saved yet, over
the ones the map's own sounds came with (`App::mouths_exported`). A take that
came without one, or has it in a shared cache, has no place in the map's file:
only a build gives it one, and the export says how many it leaves out.

A map saved as a file, or opened from a map package of its own, keeps a curve it
came with in that file, at the length it came with (`App::kept_in_package`).
**Save as** takes the package's into it (`App::mouths_into_map`).

A browser writes no map, so every curve goes into the package there. A patched
copy keeps the mouths its sounds came with, and says so.

One change is one step of the sound's own Undo, with the words and the curve
in it. A drag is one step however long it is (`Bench::run`). Undo works past a
Save: the next one writes the package again, and takes the patch out of it
when no take of the sound has a mouth any more.

## A line without a mouth

It opens shut, for as long as it lasts, with every tool ready. The first thing
that draws it, **From the words**, **From the sound** or a key, gives it a
mouth. A line that is made or put in place of another has one from the start:

| Line | Its mouth |
|---|---|
| A take kept in Voice | from its words, unless **Lips** there says from the sound, or shut |
| A file put in place of a line | from the sound, when the line's kind speaks |
| A mix put in place of a line | the same |

A few sounds can have none. Lips says which rule it is where the line would be,
and a call is refused with the same words (`App::sound_mouth_never`):

| Sound | Why |
|---|---|
| An effect, music, a menu's sound | the game moves a mouth only to a [class that speaks](../../formats/tags/sound.md#giving-a-sound-a-mouth) |
| One with `dont_use_lipsync_data` on | the game is told not to |
| One with more than 128 takes, or longer than 18 minutes | the game cannot count further |
| One the package puts other audio in place of | that audio brings its own mouth |
| One whose length cannot be read | its audio does not decode here |

## What draws the curve

The curve is what was drawn, opened further and softened
(`sound_edit::words::finish`). `By` says what drew it.

| From | Is | A change to a word |
|---|---|---|
| None yet | shut | leaves it |
| The sound came with it | the disc's curve | leaves it |
| **From the words** | each shape's part of the jaw | draws it again |
| **From the sound** | how loud the line is, or a file, or the new line a voice said | leaves it |
| A hand's keys | **Straight lines** or **Smooth**, chosen under **Between keys** | leaves it |

**Smooth** eases into and out of each mouth key. It keeps the key values and
bakes the opening between them to the same 30 ticks per second.

- A key on a curve that was drawn takes the curve as it is seen: its gain and
  softness are then in the keys.
- **The mouth it came with** puts the disc's curve back and leaves the words.
  For a line that came without one it is **The mouth as it was saved**.
- A curve another call draws (`sound.mouth`, `lipsync.set`) keeps the words.

### Match the sound

The curves on the disc run about 0.37 s behind their sound. One drawn
**From the sound** does not. **Match the sound**, under **Whole line**, moves a
mouth to its sound when it is pressed, never by itself.

| Part | What it does |
|---|---|
| How far | worked out for each line: its loudness is laid over how open the mouth is, up to half a second either way, and the place where they rise and fall together best is taken (`sound_edit::lag::behind`). The tooltip says it |
| Off | when the two are within a tick, when the line has no mouth, or when they do not go together. It says which |
| Moved | the curve, and its keys when a hand gave it some. The words, brows and blinks stay: they were put where the sound is |
| Many lines | a press with Command or Shift in **Lines** picks more. The button moves every mouth of each of them, each by its own distance |
| Undo | one step, however many lines. A line changed since keeps what it has |

By a call it is `lips.do {"do": "match_sound"}`, with `lines` for many.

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
([rich-editors.md](rich-editors.md#lipsync-face) has how). **Face** in
Properties holds the brow and blink weights at the playhead. Without a speaker, the picture points
to **Speaker** or explains that this level has no faces. A face whose model has no mouth that moves
says so, and the line gets its curve all the same.

**Brows** raises or lowers the rig's paired brow bones. **Blinks** moves
each upper lid towards the corresponding lower lid. A slider explains when
the speaker's rig has no bones for it. Changing a value adds a key at the
playhead.

Double-click a key to go to its tick, drag to move it or press Delete to
remove it. Values blend linearly between keys and use the neutral pose
before the first key. The portrait uses these keys even when the mouth is
redrawn.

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
| 1, 2, 3 | the wave, the lips, my face |
| Space, Home, End | play or stop, to the start, to the end |
| J, L | the key before, the key after |
| Comma, full stop | a tick back, a tick on |
| K | keys the picked facial track, or how open the mouth is here |
| I, O | the part that repeats starts, ends here |
| Delete | takes the picked keys away |
| F | shows all of it |
| Escape | lets go of the keys, the shape, the word, then the picked lines |
| Cmd+C, Cmd+V | copy the picked keys and paste from the playhead, preserving their track and spacing |

**Only picked tracks** keeps the tracks of selected rows, clips and keys.
Pasting keeps existing keys outside the pasted ticks and is one undo step.
In Lines, **Filter** can limit the list to the current speaker.
**Show all** expands a scene or speaker's list.

## Agent API

| Method | Is |
|---|---|
| `lips.view` | what is shown and picked, the words, the shapes and the keys. Its parameters change what is shown |
| `lips.do` | anything a press does, by its name (`app::lips::Act`) |
| `lips.lines` | the Lines pane |
| `lipsync.*`, `sound.mouth` | the curve alone, without words |
| `lipsync.face` | the face as a PNG |

In `lips.do`, `face_key` keys a `brows` or `blinks` track at a tick
or at the playhead. `face_keys` replaces its keys. Values run from 0 to 1:
for brows, 0 is lowered, 0.5 is at rest and 1 is raised. For blinks, 0 is
open and 1 is closed. `lips.view` reports both tracks and accepts
`face_keys` as pairs of track and tick to pick. `paste_keys` merges
`mouth`, `brows` and `blinks` key arrays using their absolute ticks.

Shapes are in [agent-api-methods-assets.md](agent-api/agent-api-methods-assets.md).

## Limits

| Drawn or asked for | What there is |
|---|---|
| The shapes on the face | the picture and the game show how far open the mouth is. The shapes make that curve and are kept with the words |
| Pictures in the grid of mouths | icons |
| **Looks at** | the line's portrait has no staged target |
| Another length | not there: a curve is as long as its line |
| A line whose mouth is in a shared cache | changed for the level that is open, not for every level at once. Most lines of the campaign are |
| The words the level shows | not changed by what is typed here. Its strings are |
| Other languages | words are taken apart as English is spelt |

## Related

- [design/animation.md](design/animation.md): the drawing.
- [face-page.md](face-page.md): your own lips on the line.
- [rich-editors.md](rich-editors.md#sounds-and-facial-animation): the sound's data, and the curve from a sound.
- [mouth-keys.md](../../tools/cine-edit/mouth-keys.md): shapes as keys, for a cinematic.
