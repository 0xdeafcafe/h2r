# The many-track sound editor

Status: Partly built. The core is built; Studio has no page or method over it.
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
| As it plays | gain, equaliser, high pass, low pass, compressor, limiter, echo, reverb, drive, noise removal |
| Over the whole signal first | normalise (peak, loudness), pitch, speed, reverse |

A clip's effects are all worked out when the clip changes, and kept. On a
track or the mix the first kind runs as it plays; the second is worked out
over the whole track or mix each time anything on it changes. The reverb is the game mixer's own
(`audio::reverb`). `fx::presets::Voice` gives the radio and helmet chains,
tuned by us.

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
| Change a stretch or some clips | `Project::change(&on, change)`: volume, fades, level, pitch, length, reverse. `On::Range` cuts the clips at the stretch's edges first |
| Take out, copy what is picked | `Project::take_out(&on, ripple)`, `copy_on(&on)` |
| Say where the finished sound goes | `project.target`: the sound, the take, its class, distances and pitch |
| Split, trim, move | `split`, `split_tracks`, `trim`, `trim_to`, `move_clips` |
| Crossfade | `crossfade(left, right, frames, shape)`, or `fade_across(&on, frames, shape)` for every pair that meets there |
| Snap a drag | `Snap::at` for a point, `Snap::clip` for a clip |
| Avoid a click at a cut | `Audio::zero_crossing` |
| Gain, pan, mute, solo, fades | the fields of `clip_mut(id)` and `track_mut(id)` |
| Volume lines | `Envelope::set`, `shift`, `remove` on `volume` |
| Effects | `Chain::insert`, `remove`, `reorder`, `slot_mut(i)?.on` |
| Markers, labels, loop points | `add_marker`, `add_label`, `mark_mut`, `loop_points` |
| Play | `Mixer::begin(&project, &pool)`, `render(&mut block)`, `seek`, `position`, `frames` |
| Hear an edit | `Mixer::change(&project, &pool)`, then `work(more)` once a frame |
| Say what is catching up | `Mixer::catching_up`, or `behind` for which clips and tracks |
| Record | `Take::start`, `append` with each block, `finish`; `choose_take` between takes |
| Draw a waveform | `Overviews::get(&audio).columns(..)`, then `work(more)` and `tidy()` once a frame |
| Draw a spectrogram | `Spectrogram::want(&view)`, `work(more)`, `picture(&view)` once a frame |
| Draw a clip after its effects | `Mixer::clip_sound(id)`, or the source with none on |
| Save as a sound | `mixdown(&project, &pool, range, &output)`, `Wave::to_wav` |
| Save a looping sound | `loop_parts(&project, &pool, &output, seam_ms)` |

A column of a waveform that is not worked out is `None`. A spectrogram
counts its own in `Picture::missing` and draws them from a further zoom if one
is kept. Draw again until `work` returns true.

A steady tone in a spectrogram reads its own level at every zoom, on one side
or both: each bin holds the louder side, and a full scale sine is 0 dB. Far out
a column is a mean over its stretch, so a sound shorter than that reads lower.

A take is drawn as it is recorded with an `Overview` of its own:
`overview.work(take.samples(), more)`.

## The agent API

Status: Design. Studio has none of these methods; they are added with the
editor's page.

They work on the project open in the editor, so the owner sees and can undo
what an agent does. `op` picks an action where a method has several.

| Shared | Rule |
|---|---|
| Times | whole frames at the project's rate, given by `mix.read` as `rate` |
| Tracks, clips, marks | by the `id` `mix.read` gives |
| `Ripple` | `off` (default), `tracks` or `all` |
| `Effect` | the object a saved project holds, such as `{"kind":"gain","db":-3}` |
| A write | one undo step. Answers `{revision, changed}` and what its row adds |
| `revision?` | any write takes it: refused if the project has moved on since |

| Error | When |
|---|---|
| `INVALID_PARAMS` | a missing or misspelt field, or a setting outside its limits. The message names it |
| `NO_DOCUMENT` | no sound project is open |
| `REFUSED` | the document's own rules say no, or `revision` is old. Nothing changes |
| `NOT_YET` | the answer needs work that is not done, and `wait` was not given |
| `FAILED` | a file or an audio device |

Every method but `mix.open` can answer `NO_DOCUMENT`, and every one
`INVALID_PARAMS`. The tables give the rest.

### Projects and playing

| Method | Params | Result | Errors |
|---|---|---|---|
| `mix.open` | `{package, source}` for a package sound, `{package, file}` for a saved project, or `{package, rate}` for an empty one | `{revision, rate, frames, tracks, sources: [{key, file, frames, state}]}`; `state` is `loading`, `ready` or an error | `REFUSED` over unsaved changes; `FAILED` |
| `mix.read` | `{}` | `{revision, rate, frames, project, unsaved, undo, redo, behind, playback}`. `project` is the document; `behind` is a list of `{clip}`, `{track}` or `{mix: true}`; `playback` is `{playing, position, output}` | |
| `mix.save` | `{file?}`, a path in the package | `{package, file, bytes}` | `REFUSED` for a path outside it; `FAILED` |
| `mix.source` | `{op: "add", key, file}` or `{op: "remove", key}` | `{key, state, frames?}`. Added in the background | `REFUSED` for a key in use; `FAILED` |
| `mix.undo` | `{op?: "undo" \| "redo", steps?}` | `{undone: [name]}` | `REFUSED` when there is nothing to undo |
| `mix.play` | `{from?, to?, loop?, solo?: [track]}` | `{playback, behind}`. Plays at once: what is `behind` is heard as it was | `FAILED` without a device |
| `mix.stop` | `{}` | `{playback}` | |
| `mix.record` | `{op: "start", track, at}` or `{op: "stop"}` | `{recording}`; on stop `{clip, file, frames, clipped}` | `REFUSED` until the owner has armed recording; `FAILED` without a microphone |

```json
{"method":"mix.open","params":{"package":"mine","source":"sounds/boing.wav"}}
{"method":"mix.read","params":{}}
{"method":"mix.save","params":{"file":"sounds/boing.mix.yaml"}}
{"method":"mix.source","params":{"op":"add","key":"hit","file":"sounds/hit.wav"}}
{"method":"mix.undo","params":{"op":"undo","steps":2}}
{"method":"mix.play","params":{"from":44100,"loop":true}}
{"method":"mix.stop","params":{}}
{"method":"mix.record","params":{"op":"start","track":3,"at":0}}
```

### Changing it

| Method | Params | Result adds | Errors |
|---|---|---|---|
| `mix.clip` | by `op`: `insert {track, source, at}`, `set {clip, name?, gain_db?, pan?, mute?, fade_in?, fade_out?}`, `move {clips, by, rows?, ripple?}`, `trim {clip, edge: "start" \| "end", to, ripple?}`, `split {clip, at}`, `crossfade {left, right, frames, shape?}`, `take {clip}`, `remove {clips}` | `{clips: [id]}`: the new or changed ones | `REFUSED` for an unknown id, a split outside the clip or clips that do not meet |
| `mix.range` | `{op: "cut" \| "copy" \| "delete" \| "trim_to" \| "split", from, to, tracks, ripple?}`, or `{op: "paste", at, track?, ripple?}` | `{clips: [id]}` | `REFUSED` for an empty range, nothing copied or another rate |
| `mix.track` | by `op`: `add {name}`, `remove {track}`, `move {track, to}`, `set {track, name?, gain_db?, pan?, mute?, solo?}` | `{track}` | `REFUSED` for an unknown id |
| `mix.effect` | `{on: {clip} \| {track} \| {mix: true}}` and by `op`: `add {effect, at?}`, `set {index, effect?, enabled?}`, `move {from, to}`, `remove {index}`, `voice {name: "radio" \| "helmet"}` | `{effects, behind}` | `REFUSED` for an unknown index, or too short a noise sample |
| `mix.volume` | `{on, op: "set", at, db}`, `{on, op: "shift", from, to, db}` or `{on, op: "remove", at}` | `{points: [{at, db}]}` | `REFUSED` where there is no point |
| `mix.mark` | by `op`: `add {from, to?, text}`, `set {mark, from?, to?, text?}`, `remove {mark}`, `loop {from, to}`, `unloop {}` | `{mark?, loop?}` | `REFUSED` for an unknown id or an end before its start |

```json
{"method":"mix.clip","params":{"op":"split","clip":4,"at":22050}}
{"method":"mix.range","params":{"op":"cut","from":1000,"to":9000,"tracks":[1,2],"ripple":"tracks"}}
{"method":"mix.track","params":{"op":"set","track":1,"gain_db":-3,"pan":0.2}}
{"method":"mix.effect","params":{"on":{"clip":4},"op":"add","effect":{"kind":"high_pass","hz":120}}}
{"method":"mix.volume","params":{"on":{"track":1},"op":"set","at":44100,"db":-12}}
{"method":"mix.mark","params":{"op":"loop","from":11025,"to":88200}}
```

### Seeing and saving the sound

| Method | Params | Result | Errors |
|---|---|---|---|
| `mix.measure` | `{on?, from?, to?, bins?, wait?}`; the whole mix by default | `{levels, peaks: [[low, high]], behind}`; `levels` as `sound.measure` gives them | `NOT_YET` |
| `mix.picture` | `{out, on?, from?, to?, kind: "waveform" \| "spectrogram", width?, height?, scale?, low_hz?, high_hz?, wait?}` | `{out, width, height, missing}`; `missing` columns had no time | `NOT_YET`; `FAILED` |
| `mix.render` | `{out, rate, channels?, dither?, from?, to?, codec?: "pcm" \| "adpcm"}`, or `{source, loop?: {seam_ms}, ...}` to put it in the package as a sound | `{files: [{file, frames, bytes}], levels, clipped}`; a loop has up to 3 files | `REFUSED` for a rate the game has not, a loop without loop points, or `out` inside the package; `FAILED` |

```json
{"method":"mix.measure","params":{"on":{"track":1},"bins":256,"wait":true}}
{"method":"mix.picture","params":{"out":"$OUT/mix.png","kind":"spectrogram","width":1200,"height":400}}
{"method":"mix.render","params":{"source":"sounds/engine.wav","rate":22050,"loop":{"seam_ms":30}}}
```

`wait` holds the answer until nothing asked about is `behind`. A render always
does.

## Rules and limits

- Clips that overlap both play. A paste without a ripple lays over what is
  there.
- `Ripple::All` moves whole clips on the tracks that are not edited, and never
  cuts them.
- A clip's fade out silences the tail of its echo or reverb too. With no fade
  out the tail rings on past the clip.
- An echo or reverb tail ends where it is 60 dB down, or after 30 s.
- An edit made as the project plays fades in over 20 ms, and what was playing
  fades out under it, so a tail the edit cuts short does not click. A jump
  (`seek`) is not faded.
- Changing a track's effects starts that track's effects again from at least
  half a second back. Changing the mix's does so for every track. A tail
  longer than that comes back shorter.
- A piece of work is short but for these, which take longer the longer the
  sound: learning from a noise sample (again at each `seek`, and at an edit
  that starts the effect afresh), a source's own `trim` and `loop_crossfade`,
  and making room for the tail of an echo or reverb.
- A clip drawn out past what was worked out is silent there until it is done.
- `mixdown`, `loop_parts` and `Project::from_sound` work everything out before
  they return, so a long sound holds up the thread they are called on.
- A split inside a fade ends the fade at the split.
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
