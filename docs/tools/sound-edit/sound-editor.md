# The many-track sound editor

Status: Partly built. The core is built; Studio has no page or method over it.
Code: `crates/tools/sound-edit/src/project.rs` (`Project`), `mix.rs` (`Mixer`), `mixdown.rs`, `overview.rs`, `spectrogram.rs`. Tests: the `*_tests.rs` beside each.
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

### Drawing

`Overviews` and `Spectrogram` do their work inside `work(more)`: at least one
piece, then on until `more` returns false. `more` is the caller's clock, as
the core has none. A piece is 16,384 frames of a waveform or one column of a
spectrogram.

## The calls the editor makes

| To | Call |
|---|---|
| Open a package sound | `Project::from_sound(file, &wave, &edits)` |
| Add a source | `Pool::add(&mut project, key, file, &wave, &edits)`, then `Project::insert_clip` |
| Open a saved project | `Project::from_yaml`, then `Pool::load` for each of `used_sources()` |
| Change anything | `History::edit(name, \|p\| ...)`: checked, one undo step, nothing changed if it fails |
| Follow a drag or a knob | `History::amend(name, \|p\| ...)`: part of the last step of that name |
| Undo, redo | `History::undo`, `History::redo` |
| Cut, copy, paste, delete | `Project::cut`, `copy`, `paste`, `delete` with a `Selection` and a `Ripple` |
| Split, trim, move | `split`, `split_tracks`, `trim`, `trim_to`, `move_clips` |
| Crossfade | `crossfade(left, right, frames, shape)` |
| Snap a drag | `Snap::at` for a point, `Snap::clip` for a clip |
| Avoid a click at a cut | `Audio::zero_crossing` |
| Gain, pan, mute, solo, fades | the fields of `clip_mut(id)` and `track_mut(id)` |
| Volume lines | `Envelope::set`, `shift`, `remove` on `volume` |
| Effects | `Chain::insert`, `remove`, `reorder`, `slot_mut(i)?.on` |
| Markers, labels, loop points | `add_marker`, `add_label`, `mark_mut`, `loop_points` |
| Play | `Mixer::new`, `render(&mut block)`, `seek`, `position`, `frames` |
| Hear an edit | `Mixer::update(&project, &pool)` |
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
- `Mixer::new` and `Mixer::update` work out changed clips' effects, and those
  that need the whole signal, before they return. `Pool::add` and
  `Pool::load` do the same with a change of rate. None has a budget, so a
  long sound holds up the thread it is called on.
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
