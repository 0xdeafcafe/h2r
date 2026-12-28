# sound-edit

The sound editor, UI-free and without files, devices or threads. Two
documents are built on the same samples: one sound's edit list, and a
many-track project.

## One sound

The waveform edits of a package sound. A source WAV is never
rewritten: its edits are a list in `<name>.sound.yaml` ([`SoundDoc`]),
and [`render`] applies the list to the decoded source, so an edit is undone
by dropping it from the list and reordered by moving it.

- `wave`: [`Wave`], 16-bit interleaved samples; WAV read and write; peaks and levels.
- `edit`: [`Edit`] (`trim`, `fade_in`, `fade_out`, `gain`, `normalise`, `silence`, `loop_crossfade`), [`render`], and the list operations.
- `doc`: [`SoundDoc`] (`class`, `edits`, `permutations`, `replace`, `mouth`, `subtitle`) and [`Permutation`] (a WAV file with weight, gain, skip fraction, edits and mouth). [`Mouth`] is the game's bytes or keys by shape.
- `flac`: a FLAC decoder (RFC 9639, ours): one or two channels, 16-bit or narrower, CRCs checked. [`Wave::from_audio`] takes WAV or FLAC by its first bytes.
- `tempo`: a beat finder (onset autocorrelation, ours) and snapping to its beats.
- `loops`: a loop's tail crossfaded over its head (equal power), and repeats for a preview.
- `lipsync`: mouth curves as keys and back, the shapes they draw, and `auto`, a curve drawn from audio (silence, vowel, fricative, closure; energy alone as the fallback). Ours, not retail's method.
- `lag`: how far a mouth curve runs behind its sound, from the loudness of the one and the openness of the other, and the curve moved by that much.
- `mouth`: `hear`, a line's audio as mouth shapes over time. Ours too.
- `words`: `fit`, where each word of a line is said and the shapes its spelling needs, and `mouth`, the shapes over time.
- `mouths`: [`Mouths`], the curves given to a sound that came without a mouth (`<name>.mouth.yaml`).

## Many tracks

A [`Project`] is tracks of clips. A clip plays a range of a source, which is
never written, so split, trim and paste only change ranges. Times are whole
frames at the project's rate. How it behaves and which calls the editor makes:
[sound-editor.md](../../../docs/tools/sound-edit/sound-editor.md).

- `project`: [`Project`], its tracks, clips, markers, labels and loop points; cut, copy, paste, split, trim, move, crossfade and ripple; [`History`] (undo and redo); snapping to edges, marks, a grid or beats.
- `pool`: [`Pool`], the decoded sources at the project's rate, each through its own edit list. A clone shares the samples. [`Loading`] adds or loads one a piece of work at a time.
- `envelope`: volume lines and fade shapes.
- `fx`: effects as settings, and the chains of them on a clip, a track and the mix: gain, normalise (peak and loudness), equaliser, high and low pass, compressor, limiter, echo, reverb (the game mixer's own), drive, pitch, speed, reverse and noise removal. `fx::presets` has the radio and helmet voices.
- `fx::run`: most effects run block by block and give the same samples whatever the blocks.
- `fx::whole`: a whole signal through a chain, a piece of work at a time. Normalise, pitch, speed and reverse hear all of it first.
- `mix`: [`Mixer`], the project played block by block. `change` takes the edited document and plays on from the same place, the old sound faded into the new; `work` then works out the effects that changed, a piece at a time, and `behind` says which are still heard as they were. `new` and `update` do it all at once.
- `mixdown`: the mix, a range of it, or a looping sound's start, body and end, as 16-bit PCM at a rate the game has, dithered; `adpcm` for the codec (`audio::adpcm`).
- `overview`: waveforms at any zoom from summaries, and `Overviews`, one budget for all on show.
- `spectrogram`: spectrograms at any zoom, in tiles worked out as they come into view and kept.
- `take`: recording as an append API. The caller owns the device.

## Who uses it

The Studio methods over the edit list are `sound.edit`, `sound.render` and
`sound.permutation` (`crates/apps/studio/src/api/sound_edit.rs`); the package
build renders the list before it encodes (`crates/tools/workspace/src/sound.rs`).
