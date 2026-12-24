# Buffer memory and voice effects

Status: Built. Code: `crates/platform/dsound/src/`. Tests: `crates/platform/dsound/tests/`.

[DirectSound call sites and guest objects](dsound.md) · [Output clock](output-clock.md) · [Registration](registration.md)

## Memory model

Xbox buffers *are* guest memory: `Lock` returns pointers into it, `Unlock` is
a no-op, and `SetBufferData` points a buffer at memory the game owns. The
shim keeps that contract:

- `dwBufferBytes != 0`: the shim allocates the memory from the guest
  (`GuestMemory::alloc`), filled with silence (`0x80` for PCM8).
- `Lock` returns `base + offset` (and `base` for the wrapped second region),
  never a host copy. `FROMWRITECURSOR` is a stop.
- The decoded float copy inside `audio::SoundBuffer` is refreshed from guest
  memory at `Unlock`, `Play` and `SetBufferData`. A game that rewrites a
  *playing* buffer without `Unlock` is heard at the next `Play` or `Unlock`.
  Closing that gap needs `audio` to read through a shared view (see the
  audio-crate wishes below).
- Stream packets are copied out of guest memory at `Process`.

## What is implemented

| area | state |
|---|---|
| `DirectSoundCreate`, `DirectSoundCreateBuffer/Stream`, `CreateSoundBuffer/Stream`, refcounts, `Release` freeing | real |
| `SetBufferData`, `Lock`, `Unlock`, `Play` (looping, from-start), `Stop`, `StopEx` (immediate), `Pause`, `GetStatus`, `Get/SetCurrentPosition` | real, mapped to `audio::SoundBuffer` |
| `SetVolume`, `SetFrequency`, stream `SetPitch` (1/4096 octave about 48 kHz), 3D position/min/max distance, cone angles/orientation/outside volume, rolloff factor (buffer and listener), listener position/orientation | real, applied to `audio` |
| `SetMixBins`, `SetMixBinVolumes` (buffer and stream) | real: routing through `audio::route`, FX sends into mix-ins |
| stream `Process`, `GetStatus`, `GetInfo`, `Flush`, `FlushEx` (any flags, timestamp 0), `Pause`, `SetVolume`, `Discontinuity` (counted, no mixer state to reset), `DirectSoundDoWork` | real (see "Effects, voice entries and FlushEx") |
| buffer and stream `SetFilter`, stream `SetLFO` and `SetEG` (amplitude generator), `SetHeadroom`, buffer `SetI3DL2Source`, `SetDopplerFactor` (buffer and listener), `SetOutputBuffer`, `XAudioSetEffectData` type 12 on the reverb index | real, applied to `audio` (see "Voice effects") |
| `SetMixBinHeadroom`, `SetEffectData`, distance factor, `UseLightHRTF4Channel`, `SetEG` generator 0 (pitch/filter envelope) | stored; counted by name in `DirectSound::ignored()` where counted |
| `GetCaps`, `GetSpeakerConfig` | answered (`DSCAPS` layout from memory: free 2D/3D voices 64, SGEs `0x7fff`, 0; stereo speakers) |
| mix-in/FX buffers | real buses (`audio::MixIn`, see "Positioned sound"): FX-in buffers on their FX send, `DSBCAPS_MIXIN` submixes on the library's bin `0x1f` and a host bus of their own; `Play` counted as `mix-in buffer Play`; I3DL2 source and headroom apply |
| the game's WMA codec (`0x38a0c5`..`0x38a1cc`) | native, `dsound::xwma` over `wma::boundary` (see `docs/platform/wma/wma.md`, "Runtime boundary") |
| `XAudioDownloadEffectsImage` (flags 1, name `"DSPImage"`, dry image), `Get/SetEffectData` | real, against the dry image (see "Dry effects image") |
| `XAudioSetEffectData` | real, dry (see "Effects, voice entries and FlushEx") |
| buffer and stream `GetVoiceProperties` | real: mix-bin routing; **stop** is gone |
| `XAudioDownloadEffectsImage` with another name, `StopEx` or `FlushEx` with a timestamp, `Pause(3)` on an inactive voice, `Lock(FROMWRITECURSOR)`, data buffer without a format, `XAudioDownloadEffectsImage` with flags other than 1 | **stop** (`Stop::Unimplemented`) |
| `SynchPlayback` | real: `Play(SYNCHPLAYBACK)` and `Pause(2)` hold the voice (`Gate::Held`) until `SynchPlayback` releases it; `CommitDeferredSettings` is immediate |

### Pause, synch and status

Voice state word bits (`CMcpxVoiceClient+0x12`): `0x3` active, `0x4` paused,
`0x40` held until `SynchPlayback`, `0x400` hardware-paused, `0x20` pending
synch start. Buffer and stream pause keep the caller's intent: `Play`,
`Pause(1)`, `Pause(1)`, `Pause(0)` resumes playback (with its looping and
from-start choice). `Pause(2)` holds until `SynchPlayback`; `Pause(3)` on an
inactive voice is a stop request in the original and is a `Stop` here.

Stream `GetStatus`: bit 0 (`ACCEPT_INPUT_DATA`) and `0x20000` (paused,
produced at `0x37f591`; Halo tests it at `0x2ae4c4` before `Pause(0)` at
`0x2ae4d3`) are produced. The documented `0x10000`, `0x40000` and `0x80000`
bits are not produced.

## Dry effects image

Halo's sound init (`0x191300`, called from `0x21e610`) calls
`XAudioDownloadEffectsImage("DSPImage", pImageLoc, 1, &pDesc)` at `0x1913a4`
and then reads effect state with `GetEffectData`. The real call uploads a DSP
program to the Xbox's GP/EP DSP. The shim models the image as dry: the
effects exist and their state is plain storage; nothing is processed.

Evidence for the model (all from Halo's code, not from the library's
internals, which are unmatched):

- **Descriptor layout.** After the call Halo reads the first dword of `*ppDesc`
  and proceeds down the effect-state path only if it equals 15 (check at
  `0x19142f`; the disassembly at `0x191420..0x19142f` shows only this). That
  first dword is the only part of the layout the evidence supports. The rest of
  the layout is read elsewhere: `0x37e39e` computes the map for effect `i`
  as `desc + 8 + i * 32` (maps are 32 bytes, bounds-checked against the
  count at `+0`), `GetEffectData` copies from `[map + 8] + offset`
  (`0x37e5f2`) and the XHV voice engine (`XHVEngineCreate`, `0x333055`, its
  callee `0x333330`) dereferences `[map + 8]` and reads the dword at `+0x14`
  of that state (`0x33337a`, `0x33337d`) for the effects at its start index
  (`0xb`) onwards. The shim therefore builds `8 + 15 * 32` descriptor bytes
  with `lpvStateSegment` (map `+8`) pointing into a separate zeroed
  `15 * 0x1000` byte state block in guest memory; the other map fields are
  not read by anything found and stay zero. The block is the effect state
  itself: `GetEffectData`, `SetEffectData` and `XAudioSetEffectData` read and
  write it, so a guest read through the pointer and the API agree. The
  dword at state `+0x14` is set to `0x1400`, which XHV turns into a zero
  index (`(v - 0x1400) >> 5`); that value is invented, as the real one is a
  DSP address.
- **`pImageLoc`.** The caller passes `{ reverbIndex = 9, crosstalkIndex = 10 }`
  (two dwords). Both must be below the count of 15; otherwise `E_INVALIDARG`.
- **Flags and name.** Halo always passes flags 1 and the name `"DSPImage"`.
  The shim reads the name (an unmapped pointer faults), accepts only
  `"DSPImage"`, and stops on any other name and on flags other than 1 (the
  file-based form). The `DSPImage` section in the XBE holds the image
  encrypted (nonzero from `+0x804`), so its programs and initial state are
  not read.
- **Effect indices read.** `GetEffectData(ds, effect, offset, buf, size)` is
  called for effects 4..7 at offset `0x20`, size 8 (`0x1913d0..0x191411`),
  and effects 1 and `0xb..0xe` at offset 0, size `0x3c` (`0x191451`). The
  shim backs each effect with `0x1000` bytes of guest memory, zero
  except for the dword above, and round-trips `SetEffectData` writes (Halo
  writes back at `0x19128f`). An index at or above the count is
  `DSERR_INVALIDCALL` (`0x37e39e`); offset+size beyond `0x1000` is
  `E_INVALIDARG` (this model's own limit, the library has none); any use
  before the download is `DSERR_INVALIDCALL`.
- **Zero initial effect state is an assumption.** The real initial state
  lives in the DSP image, which is encrypted in the XBE. Zero is not derived
  from evidence; revisit it if sound init misbehaves.
- **`XAudioSetEffectData` is dry too.** See the next section.
- **The XHV voice effects run on the host.** Effects 0xb..=0xe are the
  per-port voice effects. On an Xbox each writes its port's voice mix into
  a ring that the headphone feed (`0x334d1f`, through `0x332c9c`) reads:
  the ring base is at map +0x18, its size at map +0x1c, and the write
  offset (bytes) at state +0x34. The feed divides by the size, so the
  descriptor gives each of these effects a 0x1400-byte ring (80 ms of
  16 kHz 32-bit samples); the other effects keep zeros there. The engine's
  voice streams (`0x335ed3`) take their one mix bin from `0x333330`, as
  `(state +0x14 - 0x1400) >> 5` of effect `0xb + port`. A shared `0x1400` base
  would put every port's remote voice on bin 0, the left speaker. Each voice effect gets its own invented base,
  `0x1400 + (bin << 5)` with bins `0x1b..=0x1e` (the top four FX sends,
  clear of the mix-ins' `0x17..=0x19`), so each port's streams have a bin
  of their own. The mixer captures those bins instead of mixing them
  (`audio::Mixer::set_taps`): remote voice is not on the speakers, as on an
  Xbox. After every render (`service_all`, so on every consumer's clock)
  `voice_rings::VoiceRings::pump` converts what was captured to 16 kHz,
  writes it into the port's ring as `sample << 16`, and moves state +0x34
  on. The rings advance by exactly the frames rendered, voice or not. The
  capture leaves out the master volume (it is the speakers'). Tested by
  reading the ring the way `0x334d1f` does (`tests/guest.rs`,
  `remote_voice_reaches_the_ports_ring_not_the_speakers`).

This is enough for the init path to proceed. The guest-visible image stays
dry: the DSP program is never run and the converted DSP words are not
computed. The reverb is a host-side stand-in instead: an
`XAudioSetEffectData` type 12 (`DSI3DL2LISTENER`) on the effect index the
game passed as `reverbIndex` configures `audio::Mixer::set_reverb`, and
mix bin 10 (the I3DL2 send) feeds it (see "Voice effects"). Crosstalk
routing through the DSP is not modelled.

## Effects, voice entries and FlushEx

Everything here was read from the retail disassembly (`h2 disasm`), not from
headers. Halo's reach into each entry is given so the model is no wider than
the use.

### `XAudioSetEffectData(index, pDesc, pRaw)` (`0x37ba6f`, `ret 0Ch`)

Callers: `0x21ee6f` (from `0x21ece0`, which `0x21ee80` runs once per effect
whose dirty byte at sound globals `+0x2a08 + i` is set, clearing it
afterwards) and `0x21fa07` (a per-effect record, index from a bit scan).
Both pass `pRaw = 0`. `0x21ece0` builds a `DSI3DL2LISTENER` for index 9 on
its stack and sets its first dword (the type) to 12 at `0x21ece3`.

Contract, in the order the binary does it:

1. `[0x387198]` is the live `CDirectSound` (set at `0x37a144`, cleared at
   `0x37a19f`). With none, the result is `DSERR_INVALIDCALL` before the
   descriptor is read. The shim tests for the root object.
2. `*pDesc` is the type. `4`, `10` and `12` are handled; anything else is
   `DSERR_INVALIDCALL` (`0x37baca`).
3. Parameters follow the type: type 4 reads 7 dwords (`+4..+0x1c`), type 10
   reads 3 (`+4..+0xc`), type 12 copies the 12 dwords of `DSI3DL2LISTENER`.
4. An effect index at or above the image's effect count fails inside
   `0x37e39e`. Type 12 does this before touching the parameters (its first
   call is the state read `0x37a34f`) and the failed read jumps to the
   epilogue with the return local still 0 (`0x37ba78`, `0x37baef`): the call
   returns **`S_OK`** and reads, writes and outputs nothing. Types 4 and 10
   read their floats first (an unreadable descriptor faults), store the
   failed write's `DSERR_INVALIDCALL` (`0x37bc4b`) and still copy their
   converted buffer to a non-null `pRaw` (the type word, then zeros here).
5. Type 12 reads the effect's first `0x118` state bytes, ORs `4` into the
   dword at `+0x10`, writes that dword back (apply = 1) and writes `0x108`
   converted bytes at `+0x118` (the I3DL2 converter, `0x3838a4`). Types 4
   and 10 write `0x2c` and `0x14` converted bytes at `+0x1c` (biquad
   coefficients, `0x37a032`, with `fsin`/`fcos`).
6. A non-null `pRaw` receives the type and then the converted bytes
   (`0x108`, `0x2c` or `0x14`).

The dry model keeps the observable parts: the checks and error codes above,
the `+0x10 |= 4` flag, and the descriptor (`DirectSound::effect_desc(index)`).
The converted DSP words are **not** computed: the converter and the biquad
generator need the DSP image's constants and floating-point behaviour, and
the image is encrypted. So the destination range is left as the effect state
holds it (zeros unless the game wrote it with `SetEffectData`), and `pRaw`
receives exactly that range.

This keeps one invariant: after the call,
`*pRaw` equals `GetEffectData(index, dest_offset, dest_len)`. Do not take
`pRaw` as real coefficients; Halo never asks for it.

`GetEffectData`/`SetEffectData` with an index past the image return
`DSERR_INVALIDCALL` (the same `0x37e39e` check).
The real code has no offset or size check; the `0x1000` cap stays as this
model's own limit (`E_INVALIDARG`).

### `GetVoiceProperties` (`0x37b7e3` buffer, `0x37b83f` stream)

Both reach `0x3818e5` with the voice client. Halo's readers are
`0x21fb38` (stream, once) and `0x21ff51`/`0x21ff62` (two voices of a
stereo pair); they hand the output to `0x2215d0`/`0x2216f0`, which compare
the count and every `{bin, volume}` pair with what Halo wants and call
`SetMixBins`/`SetMixBinVolumes` when they differ. Halo ignores the result,
so a failed call leaves uninitialised stack in its comparison.

- State bit 0 of the voice word at `+0x12` clear (never started, stopped,
  flushed) is `DSERR_INVALIDCALL` and nothing is written. The shim: a stream
  is active from its first `Process` until a flush; a buffer while playing or
  paused; a mix-in buffer while "played".
- Output, `0x5c` bytes: `+0x00` mix-bin count; `+0x04` eight pairs
  `{dwMixBin, lVolume}` (volume is `-((hw * 100) >> 6)`), unused slots are
  `{0xffffffff, 0xffffd8f0}`; `+0x44` a signed 16-bit voice word from voice
  RAM `+0x7c` (written as 0, not modelled); `+0x48..+0x5b` five dwords from
  the 3D/LFO state object (0 unless the voice has one; not modelled).
- The shim reports the routing the game set, in millibels. The hardware
  quantises to 1/64 dB steps; that is not reproduced.
- Default routing is materialised when a voice is created or `SetMixBins`
  is called with a null `DSMIXBINS` (default tables read at `0x38590c`..
  `0x38595c`, chosen at `0x37bc89`): mono and stereo `{0, 1}`, 4 channels
  `{0, 1, 4, 5}`, 6 channels `{0..5}`, all volume 0; a voice with
  `flags & 0x200010` (3D) gets `{6, 8, 7, 9, 10}`; mix-in buffers get none.

### `GetInfo` (`0x37abd5`)

`XMEDIAINFO { dwFlags, dwInputSize, dwOutputSize, dwMaxLookahead }`: flags 5,
input size the low byte of `nBlockAlign`, output 0, lookahead
`2 * max(nBlockAlign, ((bits * channels) >> 3) << 5)` (`0x379eeb`), with 4
bits for ADPCM (tag `0x69`). No call site in the XBE reaches it: the
`[reg+8]` virtual calls in the stream users (`0x33400b`, `0x33446e`) are on
Halo's own objects. It is implemented because the vtable slot is overridden
and the derivation is short.

### `FlushEx` and `StopEx`

`FlushEx(this, tsLo, tsHi, flags)` is reached from five sites, all with a zero
timestamp: `0x2ae4e2` (flags 3), `0x333ef6`, `0x335744`, `0x335d13` (flags 1)
and `0x33598d` (flags 1, taken from `cmp edi, 1`). The old shim stopped on
flags 1 and 3, so streams could not even be shut down.

With flags 0 the library takes the plain flush (`0x37fbfe`). Otherwise it
runs `CMcpxStream_Stop` (`0x37f51f`), which tests only bits 2 and 4
(`ENVELOPE`, `IMMEDIATE`): they pick an envelope release or an immediate
voice stop, and (without `IMMEDIATE`) queue a "complete" command through
schedule slot `0x37f8dc`. `ASYNC` (1) is not tested.

The shim has no envelope
and no scheduler, so **every flags value flushes at once**: packets complete
with `XMEDIAPACKET_STATUS_FLUSHED` before the call returns, statuses and
sizes first, then events or callbacks. The call is counted as
`FlushEx(flags)` in `ignored()`. A non-zero timestamp is scheduled on the DSP
clock by the library (`0x37f9ee`); nothing in the XBE passes one, and it
stays a stop.

`StopEx(this, tsLo, tsHi, flags)` has a single call site, `0x220052`, which
pushes `ebp` three times with `ebp` zeroed at `0x21ff35`: timestamp 0, flags
0. A timestamp stays a stop for the same reason.

## Voice effects

What reaches `audio` (`crates/platform/audio/src/fx.rs`, `reverb.rs`), where the layouts
came from, and what is assumed. Descriptor layouts were read from how Halo
builds them (`h2 disasm`; constants read from the retail image and reduced to
the scalar meanings below, none copied). Halo's sites: the stream sound
builder (`0x220200..0x220700`) fills `SetFilter` (`0x2203e9`) and two
`SetLFO` calls (`0x220508`, `0x22065f`..); the fade helper `0x2ae7a0` fills
`SetEG` (`0x2ae812`); the occlusion code at `0x221300..0x221422` fills
`SetI3DL2Source`; `0x21f8f0` calls `SetOutputBuffer` with a mix-in or null.

| call | descriptor | model |
|---|---|---|
| `SetFilter(pDesc)` | `DSFILTERDESC`: `dwMode`, `dwQCoefficient`, 4 coefficient dwords; null = bypass | mode 1 (DLS2): low pass, cutoff word `c0`, damping word `c1`. Mode 2 (PARAMEQ): one peaking band `(c0, c1)` = (cutoff word, gain word), Q index `dwQCoefficient` 0..7 (the Q table **assumed**). `c2`, `c3` in modes 1 and 2 are the right pair, for a stereo voice's second channel, not modelled. Mode 3 (MULTI, Halo's filter type "both", mono only): low pass `c0`/`c1`, then a peaking band `(c2, c3)` at the Q index. Mode 0 bypass. Halo's type-to-mode mapping and converters: [dsp-effects.md](../audio/dsp-effects.md) |
| `SetLFO(pDesc)` | `dwLFO`, `dwDelay`, `dwDelta`, `lPitchModulation`, `lFilterCutOffRange`, `lAmplitudeModulation` | `dwLFO` 1 = pitch LFO (Halo's first call, pitch only), otherwise the filter/amplitude LFO (second call). Delay `/1500` s, rate `delta·1500/65536` Hz, triangle from 0 after the delay. Depth units **assumed**: pitch 1/128 octave, cutoff 1/16 octave, amplitude 1/16 dB (Halo scales its tag floats by 128, 16, 16 and clamps to a signed byte) |
| `SetEG(pDesc)` | `dwEG`, `dwMode`, `dwDelay`, `dwAttack`, `dwHold`, `dwDecay`, `dwRelease`, `dwSustain`, `lPitchScale`, `lFilterCutOff` | generator 1 = amplitude (Halo's fade: mode 2, attack and release set, sustain `0xff`); modes 1..5 pick the start stage, 0 bypasses. Times in 1/93.75 s (Halo multiplies seconds by 93.75). Release not entered. Generator 0 (pitch/filter) counted, not applied |
| `SetHeadroom(mB)` | scalar | the voice is attenuated by `mB` (0..6000); Halo passes 0 |
| `SetI3DL2Source(pDesc, apply)` | `DSI3DL2BUFFER`, 9 dwords: direct, directHF, room, roomHF, roomRolloff, obstruction (HF, LF ratio), occlusion (HF, LF ratio) | direct level = `direct + Σ HF·LFratio` (broadband gain), HF level = `direct + directHF + obstruction + occlusion` as a one-pole high-frequency shelf; room LF = `room + occlusion·LFratio`; room HF = `room + roomHF + occlusion`. Both paths use the environment HF reference. Room rolloff scales the positioned send beyond min distance (see above) |
| `SetOutputBuffer(pBuffer)` | guest pointer or null | a mix-in replaces the stream's bins with its input bin at `1 / channels`; later `SetMixBins` pairs play alongside it and `SetMixBinVolumes` scales it; null takes the send out; a non-mix-in is counted (see "Distance attenuation") |
| `SetDopplerFactor` (buffer, listener) | float | scales the Doppler shift (see `docs/platform/audio/audio.md`). No guest call sets a velocity (Halo never calls `SetVelocity`), so the shift is 1 for Halo; the machinery is tested in `audio` |
| `XAudioSetEffectData(9, type 12)` | `DSI3DL2LISTENER`, 12 dwords | `Mixer::set_reverb` (index = the `reverbIndex` of the last `XAudioDownloadEffectsImage`) |

Corrections after review: a cut in a PARAMEQ gain word is biased (`0xc000 -
v`, `0xc000..=0xdfff`), a boost is `v` up to `0x7fff` (an ignored test
`parameq_gain_converter_uses_the_biased_cut_encoding` checks the converter's
limits against `$H2_XBE`); obstruction and the direct HF level shape the
direct path only (speakers and mix-in sends), never the reverb send; source
descriptors are clamped to the I3DL2 ranges and Doppler factors, velocities
and the final ratio are limited so nothing non-finite reaches the mix;
recursive filter, shelf and diffuser state is flushed to zero when tiny;
`SetOutputBuffer` holds a reference on its target (balanced on replace,
clear and stream destruction; a stale pointer is a `BadHandle` stop).
Further rules: the direct shelf runs over only the frames a
voice produced in a render (its state does not advance over block padding, so
tails do not depend on block size; tests `direct_shelf_does_not_depend_on_render_block_size`
and `direct_shelf_survives_starvation_and_resume_identically`); a stream keeps
the last 514 frames of completed packets in a preallocated ring so a negative
read offset reads real history across a packet join (test
`packet_boundaries_do_not_change_a_stream_under_receding_doppler`); the deepest
PARAMEQ cut `0xdfff` decodes to -78.27 dB (the ignored xbe pin asserts it); and the phase-bound test drives receding and
approaching Doppler and checks the stream's real offset saturates at +-512.

Determinism and timing. Each voice's effects advance on a frame clock that
the voice itself counts (stream clocks do not advance while starved, a
`Flush` or a buffer `Play` from position 0 starts them over), so the output
is the same for any `Output::advance_to` slicing and any render block size
(`audio` tests render the same stream in blocks of 97, 512 and 24000
frames). Nothing changes how many frames a voice consumes, so packet
completion order and timing are the same with every effect on (tests
`effects_leave_packet_completion_alone`, `fx_do_not_change_packet_completion`).

On a **stream** the pitch LFO and Doppler do not change consumption either:
packets are consumed at the nominal (`SetPitch`) rate, and the modulation
moves only the read position, by an offset accumulating `(ratio - 1)` per
frame and bounded to +-512 frames, so a vibrato is faithful until its swing
exceeds that window and then saturates (a constant Doppler shift therefore
shows as a bounded phase shift, not a pitch change). Test
`pitch_lfo_leaves_packet_completion_alone` services the stream and compares
status and completed size frame by frame. On a **buffer** (no packets) they
change the playback rate like `SetFrequency`, so a buffer's end moves.

Left out, on purpose:

- **Envelope release** (`FlushEx`/`StopEx` with the envelope flag): Halo's
  `FlushEx(.., 3)` at `0x2ae4e2` asks the hardware to fade out first. Fading
  asynchronously would hold packets pending and change completion timing, so
  stops stay immediate. The fade-in is audible; the fade-out is a cut.
- **Mix-bin headroom** (`SetMixBinHeadroom`): stored (`mix_bin_headroom`) but
  without a level effect; on the MCPX the bin gives back what it takes, and
  the float mix does not clip until the output stage.
- **Pitch and filter envelope**, **second DLS2 cutoff/damping pair**, **LFO
  waveforms other than triangle**, **crosstalk-cancellation**, **HRTF**.
- **Doppler on mix-ins**: a mix-in has no samples to resample.

Assumptions to check against hardware or xemu: the MULTI selector bits,
the PARAMEQ Q table (`8..0.5`, index 0 narrowest), the LFO depth units, the `dwEG` generator
numbering, the `DSEG_MODE` stage numbers beyond attack (2), triangle LFO
shape and the 5 kHz default I3DL2 HF reference for a source. The coefficient
word encodings (cutoff, damping, gain, EG and LFO time units) are read from
Halo's converters and are not assumptions.

The reverb is a clean-room approximation from the published I3DL2 parameter
semantics (see the `audio::reverb` module docs); the Xbox DSP image and its
converter (`0x3838a4`) are not used. Tests check decay time (Schroeder RT60
within 20%), first-reflection and late-onset timing, levels in millibels,
HF damping, block-size independence and stability.
