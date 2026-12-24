# Sound playback and routing

Status: Built. Code: `crates/extensions/game-core/src/sound_feed.rs`, `crates/engine/sim-bridge/src/sim_sound/mixer_feed.rs`. Tests: `sound_feed::worker::tests`, `sim_sound::mixer_feed::tests`.

[Sound instances](sound-instances.md) · [DirectSound](../../platform/dsound/dsound.md)

## Mixer feed

`TableEvent::Started` carries what the host plays: `handle`, `tag`, `selection`, `gain`, `pitch`, `level`, `source`, `distance`, `track`, `follows`, `tick`. `Stopped` carries the fade length; `Ended` the reason. The host uses the table’s range and permutation. `sim_sound::feed::TableHost` is the host's side; `NullTableHost` hears nothing.

```text
service (0x125b40, once a frame)
  outbox, in the table's order ──> host.event   starts, stops, ends
  Scene { tick, ears, sources, gains } ──> host.submit ──> MixerHost::frame
```

The table's order in a tick is the guest frame's: the tick's calls (starts, stops), then `0x21b0e0` (a loop's next segment), then `0x1290d0` (the ends, in slot order); in the frame the sources (`0x128020`) come before the channels and streams (`0x1282d0`, `0x21ee80`).

`sim_bridge::sim_sound::mixer_feed::MixerHost` is the audible host. Boot sets it on the table once the audio is up (`game::sound_feed::connect`), over `MapClips`: a `ClipSource` over the running map's gestalt and raw files (`native_map::open`, `GestaltLibrary::from_map`), opened again when the map changes, with the XWMA shim's codec tables (`WmaHle::tables`).

On a real-time device the game thread submits an owned scene with its map
name, events, effects and reverb. The `sound-playback` worker opens clips,
updates voices and routes the mix in order (`game-core/src/sound_feed/worker.rs`).
It accepts one waiting batch, then the producer waits for space. The
worker receives no guest memory.

A clear waits for earlier frames and discards unsubmitted changes.
Diagnostics read the worker's state in queue order. Shutdown joins the
worker before releasing the mixer. Logical audio clocks run the playback
updates synchronously.

| Concern | The feed | Source of truth |
|---|---|---|
| Clip | `Clips::get(clip_key(tag, range, permutation))` | the event's selection |
| Volume | The frame reads the current class mix and cinematic master, adds the source offset, gain draw and signed permutation gain, then converts the result to DirectSound millibels | `levels::mix_frame`, `levels::channel_gain`, `mixer_feed::millibels` |
| Flat mix bins | Class byte `+0x4c == 1` selects the ambient panner. The speaker layout selects its output bins and trims. Positioned voices bypass the flat panner | `levels::channel_mix`, `mixer_feed::flat_bins`, retail `0x21fa80`, `0x2aefe0` and `0x2af450` |
| Pitch | the clip's rate times `2^(pitch / 1200)` | `GuestLevels::channel_pitch` applies the scale and pitch draw, then subtracts the recording's natural pitch |
| Position | `Scene::heard(source)`: listener-relative right, up, front, turned into the axes of the mixer's listener (the guest faces it +x, so ahead is not +z) as a head-relative `Source3d`. The voice does not carry it: as in Halo 2 it sends, mono-summed, to a 3D submix of its own (`mixer_feed::route_bus`, crosstalk bins `{6, 8, 7, 9}`) that holds the position, so the binaural filter and the spatial output's object slots ([spatial-output.md](../../platform/audio/spatial-output.md)) see it; the submix goes with the voice or when the sound stops being positioned | the table's sources (`Sounds::sources`: a track sound at its loop's source), the nearest active listener for a world sound (`0x1281da`, `scene::ears`: sound globals `+0x88`, forward `+0xc`, left `+0x18`, up `+0x24`, position `+0x30`) |
| Distance | `0x12ac20` ramps linear gain from the maximum to the minimum, then multiplies by `inner / max(inner, d)`. Source flag 9 complements linear gain. The feed converts the gain to dB and applies it to the channel or its 3D submix (instance `+6` bit 1). Submix rolloff is zero. | `gate::distance_gain_with_bounds`; source words 13 and 14 override the class or playback distances (`0x124fc0`, `0x125010`) |
| Voice limit | `MAX_VOICES` (128): a start past it is culled and counted | the host; a culled voice changes nothing in the sim |
| Fade | the voice's volume over `fade_ticks`, by the scene's tick | the `Stopped` event |
| Codec one-shot | a codec (WMA) sound, dialogue or a cinematic's music, plays from an `audio::Stream` at its start (`Clips::is_codec`), never from a buffer, so it never waits on a whole-clip decode | Halo plays WMA on its sound core's streams ([dsound.md](../../platform/dsound/dsound.md#how-halo-feeds-its-streams)) |
| Codec timing | Wait for the first gain and route before consuming PCM. On natural completion drain the decoder and queued samples. An explicit stop cuts the stream | `MixerHost::place` and the table end reason |
| Prediction | `MapClips` forwards a predicted permutation to `ClipSource::prefetch` for the submitted map | `sound_impulse_predict` |
| Late clip | an ADPCM clip `Pending` at the start plays from the elapsed offset when ready; once pending past 250 ms (`LATE_LIMIT_MS`) it plays from its stream, cut to the offset, so a long line is never lost to its decode; a clip that has ended by the time it is ready is dropped and counted. The release runs in the frame, as retail's channel update does | Design |
| Loop track | an `audio::Stream`, fed chunk by chunk (`Clips::stream`) 1000 ms ahead (`STREAM_AHEAD_MS`) | the event's `track` |
| Stream feed | the frame pumps every stream, and so does the feed's own thread (`MixerHost::spawn_feeder`, `sound-feed`, every 10 ms, `FEED_PERIOD_MS`), which boot starts (`game::sound_feed::connect`). Each chunk decodes outside the mixer lock; a codec stream decodes a packet (about 370 ms) per chunk. A guest frame that takes seconds starves no stream; the frame decides only what plays | Design: what plays when is the frame's, the feeding is the host's |
| Silent voice | a voice at -10000 mB says why in `audio.voices` (`silent`): `no level` (the frame gave no channel gain: the sound system is off, or a level read faulted, `sound.refused_unreadable`), `no listener` (a world sound nobody hears), `faded` | `mixer_feed::SILENT_*` |
| Seam | a segment that `follows` its predecessor queues on the predecessor's stream; queued audio past 66 ms (`SEAM_LEAD_MS`) is cut from the new segment's start and counted | the table's end tick, rounded to a tick |

When game time releases its pause, the frame clears the sound pause and rebases its clock (`0x125b98`). The clock (`0x1269f0`) advances the duck timers and the linear cinematic master. The gameplay master returns to unity at `0x126baf`.

Class volume commands write the class targets, and the frame advances their transitions (`0x221900`). `0x128ca0` recomputes `0x1251e0` with those current inputs and adds the permutation's signed gain byte (`ugh!` permutation row `+4`). DirectSound conversion clamps to −64 to 0 dB and truncates to millibels. [Retail examples at 2 and 10 world units](../../platform/audio/notes/2026-11-29-gameplay-gains.md).

Space 0 sounds (word 0 bits 24 to 27) and unknown spaces are not positioned and play flat (2D). A world sound with no listener is silent (`feed::Heard::Silent`): retail's listener pick (`0x127d00`) answers -1 for it, so it is never heard at the head. A one-shot that played out is left to finish and swept; any other end removes its voice at once.

When a loop ends, its last stream drains the submitted packets and discards the unread segment. A WMA one-shot retains the reader and its routing until the final packet plays.

A driver flush (`0x21f290`, [Entries](sound-instances.md#entries)) clears the streams, voices and undelivered events at a map boundary. A selective stop delivers pending starts before their ends. The table's create and drop (`Table::reset`) clear the host.

### Environment reverb

The listener's sound environment sets the reverb that mix bin 10 (the I3DL2 send) feeds. Retail's listener update copies the environment's effect records into the sound globals (`0x220790`: record `i` at `+0x2950 + 0x48 * i`, dirty byte at `+0x2a08 + i`), and the per-frame effect update `0x21ee80` converts each dirty record (`0x21ece0`) and sends it with `XAudioSetEffectData` type 12. `0x21ee80` has two callers, `0x125b40` and `0x125d60`, both Rust bodies, so the mixer's reverb stayed off and every send to bin 10 (the room send of a flat sound, class byte `+0x10`) was silent.

`sim_bridge::sim_sound::reverb::environment` is `0x21ece0` on effect 0 (DSP index 9, the image's `reverbIndex`): the record's dB levels plus the wet level (`0x2197f0` of `[0x468834]`) are clamped by `0x12aff0` over -64..0, -64..10 and -64..20 dB and scaled to millibels (`* 6400`, `* 7400`, `* 8400`, less 6400); delays, rolloff, decay and the HF reference copy; diffusion and density go from fraction to percent. The frame service hands the twelve words to the host each frame the record is dirty (`TableHost::environment`), and the mixer host sets `Mixer::set_reverb` only when they change. Effect 1 (DSP index 8) is not used by the mixer.

A started sound's playback rows (`0x222770`, `0x2201f0`: the filter, the pitch and filter LFOs, the DSP effect) are read after its `Started` event (`voice_fx::playback_fx`, `TableHost::playback`; a read fault counts `sound.playback_faults` and the voice plays dry). The mixer host sets them on the voice and sends a sound with an effect to the effect's mix-in ([dsp-effects.md](../../platform/audio/dsp-effects.md)).

The positioned radio presets route to the listener with their filter and distortion. The radio send uses the authored channel level and fades independently of the camera's distance to the speaker.

The feed leaves out the chorus and headset effects, the 3D submix's I3DL2 source (`0x2211e0`: obstruction and occlusion) and its room send. See "Deletions".
