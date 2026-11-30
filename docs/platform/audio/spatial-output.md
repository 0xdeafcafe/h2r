# Spatial output

Status: Built. macOS only; listening checks on AirPods, the built-in speakers and a multichannel device are open.
Code: `crates/platform/audio/src/objects.rs` (`Mixer::render_wide`, `Synth::mix_wide`), `crates/platform/audio/src/spatial_out.rs` (`SpatialSink`), `crates/platform/dsound/src/output.rs` (the wide queue). Tests: `crates/platform/audio/tests/objects.rs`.
Switch: `audio.spatial` (on), listed in [switches.md](../../runtime/switches.md).


On macOS the game's audio plays through AVAudioEngine by default, so the
system's spatial audio places positioned sounds: personalised, head-tracked
binaural on AirPods, the built-in speakers' virtualiser, or a speaker
layout on a multichannel device. `H2_FEATURES=audio.spatial=off` plays the
stereo mix through cpal instead, as does any host where the engine cannot
start (`h2 play` prints which it opened). The mixer stays the one in
[audio.md](audio.md): this page is what leaves it in place of the stereo
pair.

## How it works

```text
 mixer ── wide frame ── playout queue ── SpatialSink ring
                                          │
             bed (L, R) ──────────────────┼──────────────────────┐
             slot k (signal, direction) ──┴─ environment node ───┴─ main mixer ─ device
```

## What becomes an object

The sound table's sounds ([sound-instances.md](../../rewrites/sim-sound/sound-instances.md#mixer-feed))
reach this path the way Halo's do: each positioned voice sends to a 3D
submix of its own that holds its position. A playing, positioned mix-in (Halo's 3D submixes) that a voice sends to at
a level above silence takes one of 16 slots (`objects::Slots`, lowest free first, assigned in the state half so
the inline and deferred renders agree). It keeps the slot for 250 ms after
it goes quiet (`HOLD_MS`), longer than the playout queue, then frees it. Its
crosstalk bins go to the slot as one mono signal instead of the pan or the
HRTF; its speaker bins, sends and reverb send are routed as ever. Music, UI,
first-person sounds, the reverb tail and any mix-in past the sixteenth stay
in the stereo bed, mixed as before (HRTF included).

## The wide frame

`objects::frame_width`: 66 channels for 16 slots.

| channel | carries |
|---|---|
| 0, 1 | the bed |
| `2 + 4k` | slot `k`'s signal: `object_gain` of its crosstalk gains × `OBJECT_TRIM` |
| `3 + 4k ..= 5 + 4k` | slot `k`'s unit direction in the listener's frame: right, up, front |

- `object_gain` weights the front and back bins as the HRTF does,
  `(1 + front)/2` front, and combines the ears by power.
- `OBJECT_TRIM` is +3 dB: a spatial renderer keeps a point source's power
  (about -3 dB per ear straight ahead), where the stereo path puts the
  crosstalk level in each ear in full.
- The direction rides in band, so the queue's drops and its rate trim treat
  it exactly as the sound, and a slot handed over never puts the old
  sound's tail at the new place.
- `objects::downmix` folds a wide frame to the stereo render (pan law and
  all). The sample tap (meter, recordings) gets that fold.

## The engine

`SpatialSink`, opened on the output thread:

| node | set up as |
|---|---|
| bed source (stereo) | straight to the main mixer: head-locked, front pair on a multichannel device |
| slot source (mono) × 16 | into the environment node; rendering algorithm `.auto` (HRTF HQ before macOS 13), source mode point source, reverb blend 0 |
| environment node | listener at the origin facing -z; output type `.auto`; listener head tracking on (macOS 14 on); distance attenuation flat (reference 1 m, rolloff 0) and its reverb off, as the mixer has applied distance, cone and room already |
| main mixer → output | the device's layout when it has more than two channels; the environment node renders 4.0, 5.0, 6.0 or 7.0 to it (no LFE) |

A slot's node sits at its direction 1 m out (`objects::engine_position`
maps DirectSound's left-handed axes to the engine's right-handed ones).
Every source node's render block reads one ring through a short history
keyed by the cycle's sample time, so the bed and all slots play the same
frames in one cycle whatever order the engine pulls them. The output
thread moves each node to the direction its last rendered frame carried,
every wake (5 ms). When the engine stops (a device or format change) it is
rebuilt at most once a second; `connected()` is false meanwhile.

Under logical pacing `dsound::Output` reads the sink's
`AudioSink::object_slots` once it has opened it, gives the mixer that many
slots and renders wide; a block rendered at the old width is dropped.
Device pacing (`Pump`) is stereo only.

## Tests

`crates/platform/audio/tests/objects.rs` checks the assignment (fed,
idle, past the last slot, a new sound mid-run), what a slot carries, that
the deferred wide mix equals the inline one, and that the fold is the
stereo render. The ring, the history and the layouts have unit tests;
`spatial_out`'s engine test needs a device and is `#[ignore]`d. The
`audio.voices` agent method lists the slot assignment (`objects`).

