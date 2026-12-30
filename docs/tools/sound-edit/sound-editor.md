# The many-track sound editor

Status: Built.
Code: `crates/tools/sound-edit/src/project.rs` (`Project`), `mix.rs` (`Mixer`), `mix/work.rs` (`Mixer::work`), `pool.rs` (`Loading`), `mixdown.rs`, `overview.rs`, `spectrogram.rs`. Tests: the `*_tests.rs` beside each.
Switch: none.

A project is tracks of clips over source sounds. A source is never written:
a clip names a range of one and how it is heard. The core opens no file,
device or thread, so it builds for wasm32, and the same document gives the
same samples whatever the block length.

The edit list of one sound (`trim`, `fade_in` and the other five) is
[The sound editor](../../apps/studio/studio-redesign.md). A project hears a
source through that list.

## How it works

```
file --> Wave --> Pool (each source at the project's rate, through its edits)
                    |
Project (text) ---> Mixer --> blocks for the device
                    |
                    +-------> mixdown / loop_parts --> 16-bit PCM --> adpcm
```

Sound passes through these in order:

| Part | Order |
|---|---|
| Clip | source range, effects, gain, volume line, fades, pan |
| Track | its clips added up, effects, gain, volume line, pan |
| Mix | the tracks added up, effects, gain, volume line |

A cinematic plays a project as a clip, and the package build makes the sound
([cinematics.md](../../apps/studio/cinematics.md#in-a-built-map)).

Times are whole frames at the project's rate. Projects are saved with
`Project::to_yaml` and read with `Project::from_yaml`; a source is found
again by the `file` it names.

### Effects

`fx::Effect` holds the settings and their limits (`Effect::check`).

| Runs | Effects |
|---|---|
| As it plays | Filters, dynamics, delay, reverb, drive, noise removal, modulation, stereo and sample edits. See the [effects in Studio](../../apps/studio/design/sound.md#effects) |
| Over the whole signal first | Normalise peak or loudness, pitch, speed, reverse, Paulstretch, sliding stretch |

Each clip, track and mix prepares the chain up to the last effect that
needs its whole input. It streams the remaining effects in order, even
when a slider changes one of them. The reverb uses `audio::reverb`.
`fx::presets::Voice` gives the radio and helmet settings.

The `catalog` effect operation returns starting settings. `presets`,
`preset_save`, `preset_load` and `preset_remove` manage named stacks in
the project. An `automation` slot holds `points: [{at, effect}]`. The point
settings are of the same block effect, and their frames are relative to
the scope's start.

### Working while it plays

| Call | Heard until the work is done |
|---|---|
| `Loading::add`, `Loading::load` | nothing: the source is not in the project yet |
| `Mixer::begin` | clips, tracks and the mix without the effects that are not worked out |
| `Mixer::change` | each clip's last finished version, in its new place; a track or mix whose effects need the whole signal, as it was before the edit |

`Loading` and `Mixer` do their work inside `work(more)`: at least one piece,
then on until `more` returns false. `more` is the caller's clock, as the core
has none. `Mixer::behind` lists what is still heard as it was, the clip that
plays next first. Each part fades in as it is finished, and the finished sound
is the same however the work was cut up.

`work` and `render` take turns on one `Mixer`, so the caller renders ahead of
its device by more than one go at the work takes.

`Mixer::new`, `Mixer::update`, `Pool::add` and `Pool::load` are the same work
done at once, for a mix that is saved and for tests.

### Drawing

`Overviews` and `Spectrogram` have a `work(more)` too. A piece is 16,384 frames
of a waveform or one column of a spectrogram.

## The calls the editor makes

| To | Call |
|---|---|
| Open a package sound | `Project::from_sound(file, &wave, &edits)` |
| Add a source | `Loading::add(&project, key, file, wave, &edits)`, `work(more)` once a frame, `finish(&mut project, &mut pool)`, then `Project::insert_clip` |
| Open a saved project | `Project::from_yaml`, then `Loading::load`, `work(more)` and `finish` for each of `used_sources()` |
| Change anything | `History::edit(name, \|p\| ...)`: checked, one undo step, nothing changed if it fails |
| Follow a drag or a knob | `History::amend(name, \|p\| ...)`: part of the last step of that name |
| Undo, redo | `History::undo`, `History::redo` |
| Cut, copy, paste, delete | `Project::cut`, `copy`, `paste`, `delete` with a `Selection` and a `Ripple` |
| Change a stretch or some clips | `Project::change(&on, change)`: volume, fades, level, pitch, length, reverse. `On::Range` cuts the clips at the stretch's edges first, but a fade at a clip's own start or end is that clip's fade and cuts nothing |
| Take out, copy what is picked | `Project::take_out(&on, ripple)`, `copy_on(&on)` |
| Say where the finished sound goes | `project.target`: the sound, the take, its class, distances and pitch |
| Split, trim, move | `split`, `split_tracks`, `trim`, `trim_to`, `move_clips` |
| Crossfade | `crossfade(left, right, frames, shape)`, or `fade_across(&on, frames, shape)` for every pair that meets there |
| Snap a drag | `Snap::at` for a point, `Snap::clip` for a clip |
| Avoid a click at a cut | `Audio::zero_crossing` |
| Gain, pan, mute, solo, fades | the fields of `clip_mut(id)` and `track_mut(id)` |
| Volume lines | `Envelope::set`, `drag`, `remove_all` on `volume` |
| Effects | `Chain::insert`, `remove`, `reorder`, `slot_mut(i)?.on` |
| Markers, labels, loop points | `add_marker`, `add_label`, `mark_mut`, `loop_points` |
| Play | `Mixer::begin(&project, &pool)`, `render(&mut block)`, `seek`, `position`, `frames` |
| Hear an edit | `Mixer::change(&project, &pool)`, then `work(more)` once a frame |
| Say what is catching up | `Mixer::catching_up`, or `behind` for which clips and tracks |
| Record | `Take::start`, `append` with each block, `late` once it is known, `finish` where it goes; `choose_take` between takes |
| Draw a waveform | `Overviews::get(&audio).columns(..)`, then `work(more)` and `tidy()` once a frame |
| Draw a spectrogram | `Spectrogram::want(&view)`, `work(more)`, `picture(&view)` once a frame |
| Draw a clip after its effects | `Mixer::clip_sound(id)`, or the source with none on |
| Save as a sound | `mixdown(&project, &pool, range, &output)`, `Wave::to_wav` |
| Save a looping sound | `loop_parts(&project, &pool, &output, seam_ms)`, or `LoopMix::new(samples, rate, &output)` once and `cut(points, seam_ms)` at each loop that is tried |
| Say how a loop joins | `LoopParts::join(ms)`: the samples on both sides, and `clicks()` |

A column of a waveform that is not worked out is `None`. A spectrogram
counts its own in `Picture::missing` and draws them from a further zoom if one
is kept. Draw again until `work` returns true.

A steady tone in a spectrogram reads its own level at every zoom, on one side
or both: each bin holds the louder side, and a full scale sine is 0 dB. Far out
a column is a mean over its stretch, so a sound shorter than that reads lower.

A take is drawn as it is recorded with an `Overview` of its own:
`overview.work(take.samples(), more)`.

## The agent API

Code: `crates/apps/studio/src/api/mix.rs`. Tests: `crates/apps/studio/src/api/tests/mix_tests.rs`.

They work on the sounds open on the
[Sound screen](../../apps/studio/design/sound.md), so the owner sees and can
undo what an agent does. They are on the one in front, or the one `mix` names.
`op` picks an action where a method has several.

| Shared | Rule |
|---|---|
| Times | whole frames at the project's rate, given by `mix.read` as `rate` |
| Tracks, clips, marks | by the `id` `mix.read` gives |
| `ripple` | `off`, `tracks` or `all`. `off` when left out, but for a `delete`, which closes the gap |
| `effect` | the object a saved project holds, such as `{"kind":"gain","db":-3}` |
| What it is on | `from` and `to`, on `tracks` or all of them, or `clips`. With none, what is picked on the screen, else every clip |
| A write | one undo step. Answers `{mix, revision, changed}` and what its row adds |
| `revision?` | any write takes it: refused if the project has moved on since |

| Error | When |
|---|---|
| `INVALID_PARAMS` | a missing or misspelt field. The message names it |
| `NO_DOCUMENT` | no sound is open |
| `REFUSED` | the document's own rules say no, a setting is outside its limits, or `revision` is old. Nothing changes |
| `NOT_YET` | the answer needs work that is not done, and `wait` was not given |
| `FAILED` | a file or an audio device |

`session.methods` has each one's params and result whole.

### Projects and playing

| Method | Params | Does |
|---|---|---|
| `mix.open` | `{file}`, `{package, source}`, `{tag, range?, permutation?}`, `{tag: "lsnd:...", track?, alternate?, way_out?, detail?, permutation?}` or `{}` for a new one; `wait?` | Opens it in front. Its files are read in the background: `reading` counts them |
| `mix.read` | `{}` | The document as `project`, and what is picked, playing, unsaved and `behind`. `open` lists every open sound |
| `mix.save` | `{package?}` | Writes the finished take, the document and its files into a package. `clipped` counts the samples cut to fit. One that goes into a looping sound is cut into its start, loop and end; a way out or a detail is all of it. A part the looping sound does not have is a new sound, and a looping sound no level has is made new. While the game's tags are still being read nobody knows whether a name in `sound\` is one of the game's own: a sound that goes there is saved, and the call answered, once they are (`app::mixes::saving`) |
| `mix.source` | `{file}` or `{tag}`, `{track?, at?, wait?}` | Brings a sound in as a new clip, on a track of its own when `track` is left out |
| `mix.target` | `{tag?, permutation?, range?, looping?: {track, alternate?, way_out?} or {detail}, every?, when?, class?, distance?, pitch_cents?, volume_db?, format?}`, `{clear: true}`, `{remove: true}` or `{remove_take: true}` | Sets where it goes. A `tag` that is not the level's is a new one, in the package's folder once it is saved ([package-paths.md](../../formats/content/package-paths.md)). A `tag` that starts `lsnd:` is a looping sound, its first track unless `looping` says, and a new one when the level has none of that path. `places` lists what of it there is and what it has room for, each a `looping` to set. `way_out` is said with `alternate`. `every` (`[shortest, longest]`, seconds) and `when` (`always`, `usual`, `alternate`) are a detail's. `remove` takes that part out of the looping sound, when `removable`: a detail, a way out, an alternate with its way out, or a track that was added. `remove_take` takes out a take that was added, one past the `own` the sound came with. What is after either is one less ([Taking out](../../apps/studio/design/sound.md#taking-out)). A field left out stays, and one that is `null` is as the game's sound has it. `range` is the pitch range of a sound of the level. `takes` counts the takes there, with those the package adds; `permutation: takes` is one more |
| `mix.undo` | `{op?: "undo" \| "redo", steps?}` | `undone` names the steps. One that took a take or a part out of a sound puts the package's files and the other open sounds back, and is refused when one of the files was written since. `stopped` says why it went no further than `undone`, `null` when it did all |
| `mix.play` | `{from?, to?, repeat?, away?}`, `{join: true}` or `{game_variation: true, away?}` | Plays the editor output, the loop join or a draw from the game variation ranges. `away` is the listening distance in world units. `heard_db` is the corresponding attenuation. |
| `mix.stop` | `{stay?}` | The playhead goes back to where play began, or stays |
| `mix.record` | `{op}` with the input, capture range, take or comp settings as appropriate | Lists inputs, reads levels and timing, starts and stops an armed capture, drops a take, chooses or joins parts, and measures or applies cleanup. A person opens or switches physical microphones in the window. |
| `mix.compare` | `{on, from?, to?, play?, matched?}` or `{on, band, from?, to?}` | Measures the chosen stack off and on. Auditions either side with optional loudness matching or listens through an EQ point's band. |
| `mix.game` | `{op}` with kind, reference, format or labels as appropriate | Declares the kind alone, reads or applies defaults from the open level, or reads settings, takes and tags that use the sound. |
| `mix.measure` | `{clip?, from?, to?, bins?, join?, wait?}` | `peak_db`, `over` (samples too loud for a file), a clip's waveform, and with `join` how the loop's end meets its start: `{jump, usual, clicks, start_ms, loop_ms, end_ms}`. `NOT_YET` while it is being worked out |

```json
{"method":"mix.open","params":{"package":"mine","source":"sounds/boing.wav","wait":true}}
{"method":"mix.source","params":{"file":"/tmp/hit.wav","at":22050}}
{"method":"mix.target","params":{"tag":"sounds\\boing","class":"object_impacts","distance":[2,30]}}
{"method":"mix.play","params":{"from":0,"away":10}}
{"method":"mix.measure","params":{"wait":true}}
{"method":"mix.save","params":{"package":"mine"}}
```

`game.preview` with `doc: "mix:<id>"` plays it in the paired game, `distance`
units in front of the player. The game has a saved sound only in a level its
package was built on, so one that has changed needs `mix.save` and then
`game.play` or `game.start`, which build in the package last saved to
([With the package](../../apps/studio/editor-play.md#with-the-package));
`package.play {id, map}` does so with any package.
`game.settings {game_audio: true}` lets the game Studio starts be heard: it
opens no audio device without that.

### Changing it

| Method | Params | Answer adds |
|---|---|---|
| `mix.pick` | `{from?, to?, tracks?, clips?, track?, head?}` | What is picked on the screen. No step of undo |
| `mix.look` | `{page?, pencil?, zoom?, snap?, speed?, lines?, spectrograms?, with_wave?, scale?}` | Selects Edit, Record or In the game and controls the drawing, snapping and audition speed. The spectrogram and waveform lists contain track IDs. No undo step. |
| `mix.range` | `{op: "cut" \| "copy" \| "delete" \| "silence" \| "keep" \| "double", ripple?}` and what it is on, or `{op: "paste", at?, track?, ripple?}` | `{clips: [id]}`: the new or changed ones |
| `mix.change` | `{op: "volume" \| "fade_in" \| "fade_out" \| "fade_across" \| "level" \| "pitch" \| "stretch" \| "reverse", amount?, shape?, frames?}` and what it is on, or `{op: "finished_volume", amount}` | `{clips: [id]}` |
| `mix.clip` | by `op`: `set {clips, name?, gain_db?, pan?, mute?, fade_in?, fade_out?}`, `move {clips, by?, rows?, ripple?}`, `trim {clip, edge: "start" \| "end", to, ripple?}`, `split {clips?, at?}`, `take {clip}`: of several recorded over one another, the one that is heard | `{clips: [id]}` |
| `mix.track` | by `op`: `add {name?}`, `remove {track}`, `move {track, to}`, `set {track, name?, gain_db?, pan?, mute?, solo?}` | `{track}` |
| `mix.effect` | `{on: {clip} \| {track} \| {finished: true}}` and by `op`: `add {effect, at?}`, `set {index, effect?, enabled?}`, `move {from, to}`, `remove {index}`, `voice {name: "radio" \| "helmet"}` | `{effects: [{on, effect}]}` |
| `mix.line` | `{on: {clip} \| {track} \| {finished: true}}` and by `op`: `add {at, db?}`, `move {index, at?, db?}`, `remove {index}`, `clear`. `at` is from the start of a clip, or of the sound | `{points: [{at, db}]}` |
| `mix.labels` | `{op}` with label id, bounds, text, label IDs or export folder as appropriate | Label points, stretches and exported WAV files |
| `mix.editing` | `{op}` with clip or selection, then operation settings | Repeat, align, join, rate and channel conversion, silence edits, zero crossing, sample reads and time-frequency or pencil edits |
| `mix.generate` | `{signal, frames, name?, at?, track?, peak_dbfs?}` | The new clip ID |
| `mix.mark` | `{op: "loop", from, to}`, `{op: "unloop"}` or `{op: "blend", ms}`: how much of the loop's end turns into its start | `{loop, blend_ms}` |

```json
{"method":"mix.range","params":{"op":"cut","from":1000,"to":9000,"tracks":[1,2]}}
{"method":"mix.change","params":{"op":"fade_out","from":80000,"to":88200}}
{"method":"mix.clip","params":{"op":"split","clips":[4],"at":22050}}
{"method":"mix.track","params":{"op":"set","track":1,"gain_db":-3,"pan":0.2}}
{"method":"mix.effect","params":{"on":{"clip":4},"op":"add","effect":{"kind":"high_pass","hz":120}}}
{"method":"mix.line","params":{"on":{"clip":4},"op":"add","at":11025,"db":-12}}
{"method":"mix.mark","params":{"op":"loop","from":11025,"to":88200}}
```

## Rules and limits

- Clips that overlap both play. A paste without a ripple lays over what is
  there.
- `Ripple::All` moves whole clips on the tracks that are not edited, and never
  cuts them. `Ripple::Tracks` moves the markers and the loop too when no other
  track has a clip.
- A clip's fade out silences the tail of its echo or reverb too. With no fade
  out the tail rings on past the clip.
- An echo or reverb tail ends where it is 60 dB down, or after 30 s.
- An edit made as the project plays fades in over 20 ms, and what was playing
  fades out under it, so a tail the edit cuts short does not click. A jump
  (`seek`) is not faded.
- A changed streaming clip warms its effects before the current position.
  Track and mix effects warm up for at least half a second when they restart.
- A piece of work is short but for these, which take longer the longer the
  sound: learning from a noise sample (again at each `seek`, and at an edit
  that starts the effect afresh), a source's own `trim` and `loop_crossfade`,
  and making room for the tail of an echo or reverb.
- A clip drawn out past what was worked out is silent there until it is done.
- `mixdown`, `loop_parts` and `Project::from_sound` work everything out before
  they return, so a long sound holds up the thread they are called on.
- A split inside a fade ends the fade at the split.
- The pieces of a clip that was evened out (a normalise effect) keep the gain it
  had on all of it (`Project::keep_levels`), so a cut changes no loudness.
- A mix is made at 22,050, 32,000 or 44,100 Hz, the rates a `snd!` names. The
  package build keeps those as they are.
- Dither is left out when every sample is on a 16-bit step already, so an
  untouched sound mixes down to itself.
- A looping sound's body is brought to the nearest whole number of 64-frame
  ADPCM blocks, so its end moves by up to 32 frames. The start is filled out
  with silence in front.

## Not verified

- How the voice presets sound beside the game's own radio lines (**S**: by
  ear).
- That a looping sound of ours joins without a gap in the running game
  (**S**: `game.preview` on a built `lsnd`).

## Related

[The sound editor](../../apps/studio/studio-redesign.md) (one sound's edits,
import and build), [audio.md](../../platform/audio/audio.md) (the game's
mixer), [voice-cloning.md](../../apps/studio/voice-cloning.md).
