# The cinematic timeline

Status: Partly built. Built: the document, its picture at any time, its edits, its file, the scripts it compiles to (`cine-edit`), putting them in a built map (`workspace`), and Studio's screen and agent API over it. Not yet played in the game.
Code: `crates/tools/cine-edit/src/`: `timeline.rs` (tracks, clips and what they hold), `play.rs` (`Player`, `Frame`), `edit.rs` (`Edit`), `change.rs` (`Change`), `snap.rs`, `history.rs`, `file.rs` (`File`), `upgrade.rs` (`Cinematic::to_timeline`), `compile.rs` (`LIMITS`), `check.rs`, `shake.rs`, `ending.rs` (the script for a stop), `walk.rs` (an actor on its way). In a map: `crates/tools/workspace/src/cinematic/install.rs`. Keys: `crates/formats/key-curves` ([key-curves.md](../../formats/key-curves/key-curves.md)). Paths: `crates/tools/path-array`.
Switch: none.

A package cinematic holds camera, actors, dialogue, sound, lights, effects,
titles, fades, the time of day and script calls on one timeline. It is the
same `cinematics/<map>/<script>.cine.yaml`
([cinematics.md](../../apps/studio/cinematics.md#package-cinematics)), with a
`timeline` in place of its `shots` and `titles`.

```
 .cine.yaml ── File ── Cinematic ── History (undo) ── Timeline::edit ── Edit
                          │ to_timeline
                          v
                       Player::at(t) ──> Frame: camera, actors, lines, sounds,
                          │                     lights, effects, titles, fades, hour
                          v
                       compiled() ──> script, end script, points, flags, titles,
                          │              subtitles, sounds, walks, weapons, limits
                          │
                          v
                       install::install ──> the map's scenario
```

## The document

| Thing | Rule |
|---|---|
| Cast | who acts: a name, the scenario object that plays it, and where it stands until a move takes it somewhere. With a `tag` (`bipd:objects\characters\...`) the build places that object. The script makes it at the first tick and takes it away at the last |
| Watching | what the player is while it plays (`player`), and whether the picture has the game's black bars (`bars`) |
| Start | `event` (left out of the file): a rules event or a script runs it by name. `level`: it runs when the level loads. `script`: it runs at the end of the named level script |
| Sequence | tracks, marks, a work area and an optional length. The cinematic plays `main`. The others are played by clips |
| Track | one kind of clip. It mutes, solos and locks, and so does a folder for all that is in it. An actor's tracks sit in a folder that names the actor |
| Clip | `at` and `len` in whole ticks (30 a second), `from` and `speed` into its content, a fade in and out, a group, and takes |
| Take | another go at the same clip. `Clip::choose_take` swaps it with the one in use |
| Key | in content time, so moving, trimming, splitting or slowing a clip leaves its keys as they are |

| Track | A clip holds |
|---|---|
| `camera` | where it stands (a camera point, keys, a path, along with somebody, or a recorded key a tick), what it looks at (an actor, a flag or a place), roll, field of view, focus and blur, shake |
| `body` | an animation of a graph, or a recording |
| `move` | a path, how far along it to be, and the way to face |
| `face` | the mouth, as a weight for each of five shapes ([mouth-keys.md](mouth-keys.md)), and an expression |
| `weapon` | a weapon, or empty hands |
| `dialogue` | a sound, who says it, and the subtitle |
| `sound` | a sound project (`<name>.mix.yaml`, [sound-editor.md](../sound-edit/sound-editor.md)) or a sound tag, and its volume |
| `light` | where, colour, brightness and reach |
| `effect` | an effect, at a place, a flag or an actor's marker |
| `title` | a cutscene title and its text |
| `fade` | a colour over the picture, and how much of it |
| `time_of_day` | the hour |
| `event` | a script call |
| `sequence` | another sequence |

A path's shape and its speed are separate. `along` is a keyed number from 0
at the path's start to 1 at its end, by length, so an ease on it slows the
camera without moving the path.

## The picture at a time

`Player::new` lays every nested sequence out on the main one's time.
`Player::at(t)` then takes any time, whole or not, in any order. Nothing
carries over from one call to the next, so scrubbing back shows what playing
showed.

| Rule | Code |
|---|---|
| Of two camera tracks the upper one shows. On one track the later shot does, and the earlier one comes back after it | `Player::shot_at` |
| A camera's fade in is its move from the shot before, from wherever that had got to | `Player::shot` |
| After its last clip the camera stays, an actor stands where it walked to, and the hour holds | `Kind::stays` |
| A shake is noise made from the time and a seed | `shake::noise` |
| Script calls aren't part of the picture. `Player::events(from, to)` gives the ones playing passes | `Player::events` |
| An animation with an `anchor` has its actor in the frame of that object of the level while it plays, as the game's own scenes have | `Player::acting` |
| Angles use `libm`, and the rest adds, multiplies, divides and takes square roots, so a browser and a Mac agree | `play::angles` |

## Edits

`Timeline::edit(sequence)` opens a sequence. `History` makes each edit one
step, a drag one step, and refuses one that leaves a document that can't
play.

| Edit | Code |
|---|---|
| Move, trim, split, slip, change speed, crossfade, remove | `Edit::move_clips`, `trim`, `split`, `slip`, `set_speed`, `crossfade`, `remove` |
| Cut, copy and paste a range of some tracks | `Edit::cut`, `copy`, `paste` |
| Ripple: off, the edited tracks, or all of them with the marks | `Ripple` |
| Close a gap | `Edit::close_gap` |
| Group and let go | `Edit::group`, `ungroup` |
| Add, remove and move tracks and folders | `Edit::add_track`, `remove_track`, `move_track` |
| Snap to clips, keys, marks or a grid | `Snap` |
| Keys of any value by name | `What::props`, `What::props_mut`, then `key_curves::Curve` |

A clip isn't split inside its fades. A pasted title gets a name of its own.
A locked track refuses an edit and doesn't move when others ripple.

## Changes

A `Change` is one edit as data. The screen, the undo step and `cine.edit` all
use it, so what a person can do an agent can do. A list of them is one step:
all of it lands, or none.

```json
[{"do": "add_clip", "actor": "miranda", "at": 90, "len": 60,
  "what": {"kind": "dialogue", "sound": "sound\\dialog\\example", "speaker": "miranda"}},
 {"do": "set_prop", "clip": 4, "prop": "fov", "at": 90, "value": [35], "key": true}]
```

| `do` | Takes |
|---|---|
| `add_track`, `set_track`, `move_track`, `remove_track` | a kind and a name; `mute`, `solo`, `lock`; the folder it is in and the track it goes above |
| `add_actor`, `set_actor`, `remove_actor` | one of the cast. An actor comes with a folder and a body track. A new name goes to all that has the old one |
| `add_clip` | `at`, `len`, `what`, and a `track`. Without a track it goes on the first unlocked one of its kind, or on a new one |
| `set_clip`, `remove_clips` | a name, `mute`, fades, `what` of the same kind |
| `move_clips`, `trim`, `split`, `duplicate`, `speed` | ticks to move `by`; the `edge` and where `to`; where to cut |
| `roll` | the line between two clips that meet: one gets longer, the next shorter |
| `set_prop` | a value by its name at a tick of the cinematic: a key where it has keys or `key` is set, else the whole value |
| `move_key`, `remove_key` | the key nearest a tick of the cinematic |
| `add_mark`, `set_mark`, `remove_mark` | a named mark, or a label up to `to` |
| `length`, `work` | how long it all is, and the part that repeats |

`ripple` is `off`, `tracks` or `all` where it is taken.

`differs::differs(saved, now)` lists the parts of a document that are not as
they were saved (`Part`) and whether each was added, changed or taken away
(`Way`). `differs::put_back` makes one part as it was saved and leaves the
rest. It refuses, and changes nothing, where the result fails the document's own
check.

## The file

`File::save` gives back the text the file had when the document is the one it
was read from, comments and layout included. The first timeline edit of a
document of shots turns them into clips (`History::edit_timeline`), and undo
turns them back. `Cinematic::parse` refuses a document with a timeline and
shots both.

## What it compiles to

`Cinematic::compiled` writes the script and lists the camera points, flags
and titles it needs. What moves is sampled every 5 ticks (`doc::SAMPLE`).
`Compiled::limits` names each clip the game doesn't play, or plays another
way, and `Compiled::world` each call that changes the world and not only
what is seen and heard. The arguments are the ones the decompiled sources and the native
evaluators use. What the build does with it all is in
[cinematics.md, "In a built map"](../../apps/studio/cinematics.md#in-a-built-map).

`Compiled::sounds` lists a sound for each clip of a mix: the project, where in
it the clip starts, and how loud it is at each tick (`doc::Mixed`). The build
plays the project through and writes that stretch as
`cinematics\<script>\<mix>`, so the script only starts it. Clips that sound
the same share one.

`Compiled::walks` lists an animation for each way an actor goes: for each tick,
where it is, how it has turned, and which poses of which animations it has
(`walk::Walk`). The build bakes each into a clip of its own, `walk` in
`cinematics\<script>\<actor>_walk`, which the script plays in place of what the
Body track has there. A way ends early when the actor's next one starts.

`Compiled::held` lists the weapons the build places. An actor uses the same
object each time it holds the same weapon.

`Compiled::end_source` is a second script, `Cinematic::end_script` by name
(`<script>_end`). Whoever stops the cinematic part way runs it once: it gives
the camera back, clears the fade, puts the field of view and the focus back,
stops the sounds and animations it started and takes away the actors and
weapons the build placed (`ending::undoing`).

| Track | What the game does today | What it can't do yet |
|---|---|---|
| Camera | shots, moves, field of view, depth of field | it eases each 5-tick step, so a fast path is less even than the editor's |
| Body | animations, loops, a start part way in, recordings, an animation played from an object (`custom_animation_relative`) | another speed, a set blend time, a recording or an animation played from an object from part way in |
| Movement | along the path, doing what the Body track plays | fit the feet to the speed. With nothing on the Body track the actor is only put at the start and then at the end |
| Face | an expression, and the mouth's shapes over the animation the Body track plays ([mouth keys](mouth-keys.md)) | move a mouth while no animation plays under it, or over one longer than an animation can be. The mouth a line's sound has is left out under it |
| Weapon | a weapon of the map in the right hand, for as long as the clip | fire or reload it. Empty hands: whoever has a weapon of its own in the map keeps it |
| Dialogue | the line, from who says it, with its subtitle for as long as the clip | a fade, a start part way in, two subtitles at once |
| Sound | a mix with its trim, fades and keyed volume; a sound tag; a looped tag's volume | another speed. A sound tag that doesn't loop plays whole, at the volume it starts with |
| Lights | nothing | make or move a light |
| Effects | at a place, a flag or a marker | move by keys, fade, start part way in |
| Titles | a title written here, with its fades. One with no words is the map's own by that name | another place, font or colour than the game's own titles have; more than four at once |
| Fade | to a colour and back | stop part way, or a keyed amount |
| Time of day | the hour, every 5 ticks | |
| Script | the call | a call that waits holds up what follows |
| Sequences | laid out in the one script | |

`cine_edit::LIMITS` holds the last column for the editor to show.
