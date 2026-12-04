# DSP effects

Status: Partly built. Function-driven effect parameters, the chorus and the headset effects are not.
Code: `crates/rewrites/sim-bridge/src/sim_sound/voice_fx.rs` (`playback_fx`, `voice_fx`), `crates/rewrites/sim-bridge/src/sim_sound/mixer_feed.rs` (`TableHost::playback`, `effect_bus`), `crates/platform/audio/src/dspfx.rs` (`DspState`). Tests: `voice_fx/tests.rs`, `mixer_feed/tests.rs` (`a_playback_filters_its_voice_and_sends_it_to_its_effect`), `dspfx::tests`.
Switch: none.

A sound's tag picks its voice effects through its playback rows: a filter,
two LFOs and a GP DSP effect such as the radio's distortion. Retail reads
the rows as the voice starts and turns them into `SetFilter`, `SetLFO` and
`XAudioSetEffectData` calls. Here the sim bridge reads the same rows and the
mixer runs the effects natively. Every value a voice gets comes from its
sound's tag data.

## How it works

The rows are the sound's own row in the gestalt (`ugh!` `+0x30`, `0x34`
bytes) and, when the start names one, a custom row from `sound\global_fx`
(`sfx+`) or the scenario's list (`0x222770`). The custom row replaces each
part it has.

```text
playback row (0x34)
 +0x14 filter (0x48)       type, width, 4 params ──► SetFilter  (0x2201f0)
 +0x1c pitch LFO (0x30)    delay, freq, pitch     ──► SetLFO 1
 +0x24 filter LFO (0x40)   delay, freq, cut, gain ──► SetLFO 0
 +0x2c effect (0x28)       <fx> template ──► input name ──► mix bin (0x1914f0)
                           collection: constants  ──► XAudioSetEffectData (0x21f960)
```

1. The service hands the host a `Started` event, then reads the rows
   (`voice_fx::playback_fx`, with the instance's custom word `+8` and seed
   `+0x98`) and calls `TableHost::playback`.
2. The mixer host keeps the rows on the voice. At its first frame it sets
   the filter and the LFOs (`voice_fx::voice_fx`); when the sound's scale
   (source word 1) moves it draws the filter again (`filter_at`).
3. A sound with an effect makes or reuses the effect's mix-in on its input
   bin (`mixer_feed::effect_bus`), sets the parameters its tag gives, and
   sends the voice only to that bin.
4. The mix-in runs `dspfx::DspState` over what reaches the bin.

Each parameter is 16 bytes, `{scale lo, scale hi, random base, random
variance}`, drawn at the scale by `0x219880`: `lerp(lo, hi, scale) + base +
variance·(2r − 1)`. `r` is the top 16 bits of `seed·0x19660d + 0x3c6ef35f`
times `f32 0x37800080`.

| Retail | Here | Test |
|---|---|---|
| `0x2201f0` filter: EQ mode 2, DLS2 mode 1, both mode 3 (mono only); hz `0x21e270`, damping `0x21e2d0`, gain `0x21e330` | `voice_fx::filter_desc`, `fx::db_to_damping_word` | `the_filter_types_choose_the_mode_and_the_converters` |
| `0x2201f0` LFOs: delay `×1500`, frequency `×43.69067`, pitch `×128`, cutoff and gain `×16` | `voice_fx::lfo_descs` | `the_lfos_take_retail_scales_and_limits` |
| `0x2222c0` template values: default, constant override, min/max | `voice_fx::effect_params` | `the_template_defaults_stand_where_nothing_overrides_and_values_are_limited` |
| `0x1914f0` input name to bin: `0x1300012d` 13, `0x14000135` 14, `0x1600013c..f` 27 to 30 | `voice_fx::effect_bin` | `the_input_effect_names_give_their_bins` |
| `XAudioSetEffectData` type 4 (`0x37bbea`): level `0x379fc4`, two peaking sections `0x37a032` | `dspfx::distortion_words` | `dspfx::tests` |

## The campaign's effects

From `sound\global_fx` and the gestalt rows:

| Effect | Rows that use it | Built |
|---|---|---|
| filter rows (EQ, DLS2, both) | radio (`radio_default`: 1200 Hz DLS2 + 150 Hz −64 dB), heretic grunt and elite, the gestalt's scale-swept filters | yes |
| pitch and filter LFOs | heretic grunt and elite; nine gestalt rows carry a pitch LFO | yes |
| `sfx_mono_distortion` (DSP effect 1, input bin 13) | `radio_default` and the radio rows | yes, constants only |
| `radio_3d`, `radio_covy_3d` | a function override (input 3, distance gain) and the flag "use 3d radio hack" | the distortion level uses the remote end of the tag's spline and the radio send plays at the listener |
| `global_speaker_chorus` (effects 4 to 7, mask `0xf0`) | `global_test` only | no |
| `controller_0..3_headset` (bins 27 to 30) | the headset outputs | no |

## Rules and limits

- The filter's type 2 ("both") is for mono voices only; a stereo voice with
  it gets no filter, as in `0x2201f0`.
- The effect is shared: the last start's parameters stand, as each
  `XAudioSetEffectData` replaces the last.
- For the 3D radio presets, the channel's authored gain and fades feed
  the radio bus. Camera distance and direction do not change the radio
  send. Retail's `0x21fd3e` calculates a radio send from four speaker
  gains. The host uses a centred send.
- A read fault in the rows counts `sound.playback_faults` and the voice
  plays dry.
- The right pair of a stereo voice's filter (`c2`, `c3` in modes 1 and 2)
  is not modelled.

Where retail's data ends: every parameter, and the DSP words they become,
come from the tags and retail's conversions. The DSP program that reads the
words is in the title's `DSPImage` section, which is encrypted. So
`dspfx::DspState` is a reading of the parameter layout, not a port: pre
section, clip at the level, post section, each channel alone. The effect's
output goes to the front pair at 0 dB; retail's output bins are in the
image's chain. The parametric EQ's Q table (`fx::parameq_q`, the width read as a width: 8 at index 0 to 0.5 at index 7) is a guess too; read the other way, the radio's -64 dB band at width 1 took 13 to 23 dB off 500 to 1200 Hz.

## Not verified

- The voice's direct bins are left out for a sound with an effect from a
  partial read of `0x21fea5` (template flag bit 0).
- The distortion's level, clip shape and output level against a retail
  capture of a radio line.

## Related

- [audio.md](audio.md), "Voice effects": the filter modes and the LFO units.
- [dsound.md](../dsound/dsound.md), "Dry effects image": the guest's DSP image
  download and effect state.
- [sound-instances.md](../../rewrites/sim-sound/sound-instances.md): the feed.
