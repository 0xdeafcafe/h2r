# DirectSound (guest side)

Status: Built. Code: `crates/platform/dsound/src` (`register.rs` is the entry). Tests: `crates/platform/dsound/tests`.
Switch: none.

`crates/platform/dsound` is the guest-facing half of audio: it takes the calls Halo 2
makes into its statically linked Xbox DirectSound (`DSOUND` section,
`0x00379c60`..`0x00387374`, XDK 5849) and answers them from Rust. It reads
and writes guest memory through a small trait and drives `crates/platform/audio`
(ADPCM, mixer, cpal), which is described in [audio.md](../audio/audio.md). Only
`register.rs` depends on `crates/runtime/runtime`. Nothing depends on the kernel,
which is reached through the `register::Events` trait.

All addresses below are for the retail 5849 `default.xbe`. The call-site
survey was done on the disassembly (`h2 disasm`, `h2 analyze --functions`,
`h2 symbols --list` with the XbSymbolDatabase from
`scripts/setup-xbsymboldb.sh`): every `call`/`jmp rel32` in the other code
sections whose target lies inside `DSOUND`, plus every 32-bit word in the
data sections that points into it (vtables).

## What the game reaches

Halo 2 never calls a `CMcpx*`, `CHRTF*` or `CDirectSound3DCalculator`
function directly. Every edge from game code (sound core `0x21e4b0`..
`0x2229d0`, the `0x2ae...` and `0x333...`..`0x335...` stream users, `0x1913..`
effects setup, Bink's audio at `0x3e3...`) into `DSOUND` lands on one of the
flat `IDirectSound*_` wrappers below, on a flat stream thunk, or goes through
the stream vtable. XPP also calls the two [packet helpers](#packet-helpers-and-private-vtables).

Calling convention: **every one of them is plain `stdcall`** (arguments on
the stack, `this` first, callee pops with `ret N`, result in `EAX`). No LTCG
register arguments appear on any entry: the thunks only shuffle EAX/ECX/EDX
internally to adjust `this` (`this - 8` for `IDirectSound`, `this - 0x1c` for
`IDirectSoundBuffer`, null stays null) before calling the `CDirectSound*`
method, which is also `stdcall`. Floats are passed as their IEEE bit
pattern in a stack dword (`SetDistanceFactor` is called with `0x4043126f`,
3.048). Because the replacements sit at the flat-wrapper addresses, the
pointer adjustment is irrelevant: whatever value `ppX` received is what comes
back as `this`.

`args` below counts stack dwords including `this`; the callee pops `4 * args`.
`calls` is the number of call sites outside `DSOUND`.

| address | symbol | args | calls | call sites |
|---|---|--:|--:|---|
| `0x379f2a` | `IDirectSound_Release` | 1 | 6 | 21eb8c 333466 3339c7 334232 3e39f8 3e3d14 |
| `0x379f40` | `IDirectSoundBuffer_Unlock` | 5 | 2 | 3e3304 3e36bf |
| `0x379f45` | `IDirectSoundBuffer_Release` | 1 | 3 | 21eb53 21eb68 3e39c0 |
| `0x379f5b` | `DirectSoundUseLightHRTF4Channel` | 0 | 1 | 21e5ff |
| `0x37b5ae` | `IDirectSound_GetCaps` | 2 | 1 | 21e536 |
| `0x37b5ca` | `IDirectSound_GetSpeakerConfig` | 2 | 1 | 21e590 |
| `0x37b5e6` | `IDirectSound_GetEffectData` | 5 | 5 | 1913d0 1913e6 1913fb 191411 191451 |
| `0x37b60d` | `IDirectSound_SetEffectData` | 6 | 10 | 19128f 1912a7 1912be 1912d6 191581 19159d 1915b9 1915d4 21fa74 333ad9 |
| `0x37b637` | `IDirectSound_SetMixBinHeadroom` | 3 | 4 | 21e5df 21f4ba 21f4d8 33390a |
| `0x37b657` | `IDirectSound_SynchPlayback` | 1 | 1 | 21f485j |
| `0x37b66f` | `IDirectSoundBuffer_SetVolume` | 2 | 13 | 21e9e9 21f19b 21f88f 21ffab 220c32 2215a7 2aec90 2aeca1 2aede2 2aedf3 2aef2d 2aef3e |
| `0x37b68b` | `IDirectSoundBuffer_SetFilter` | 2 | 3 | 221477 2aefb7 2aefc8 |
| `0x37b6a7` | `IDirectSoundBuffer_SetHeadroom` | 2 | 2 | 221598 3e318e |
| `0x37b6c3` | `IDirectSoundBuffer_SetMixBinVolumes` | 2 | 2 | 2217d2 3e3253 |
| `0x37b6df` | `IDirectSoundBuffer_Play` | 4 | 9 | 21e83d 21e8b5 21ea24 220028 220cb0 220db4 2215b4 3e35d6 3e3634 |
| `0x37b703` | `IDirectSoundBuffer_Stop` | 1 | 3 | 3e389c 3e3901 3e39ad |
| `0x37b71b` | `IDirectSoundBuffer_StopEx` | 4 | 1 | 220052 |
| `0x37b73f` | `IDirectSoundBuffer_Pause` | 2 | 4 | 21f581 21f5b1 21f795 21f86f |
| `0x37b75b` | `IDirectSoundBuffer_GetStatus` | 2 | 4 | 1296aa 22000e 22003b 3e38ad |
| `0x37b777` | `IDirectSoundBuffer_GetCurrentPosition` | 3 | 6 | 3e331f 3e332f 3e333f 3e35f2 3e3608 3e3650 |
| `0x37b797` | `IDirectSoundBuffer_SetCurrentPosition` | 2 | 2 | 21f887 3e38bc |
| `0x37b7b3` | `IDirectSoundBuffer_Lock` | 8 | 3 | 21f7b2 3e328e 3e3573 |
| `0x37b7e3` | `IDirectSoundBuffer_GetVoiceProperties` | 2 | 2 | 21ff51 21ff62 |
| `0x37b7ff` | `IDirectSoundStream_SetVolume` | 2 | 1 | 21fc09 |
| `0x37b804` | `IDirectSoundStream_SetPitch` | 2 | 1 | 2201c4 |
| `0x37b809` | `IDirectSoundStream_SetLFO` | 2 | 4 | 220508 22065f 2206d0 220704 |
| `0x37b80e` | `IDirectSoundStream_SetEG` | 2 | 1 | 2ae812 |
| `0x37b813` | `IDirectSoundStream_SetFilter` | 2 | 2 | 2203e9 220698 |
| `0x37b818` | `IDirectSoundStream_SetHeadroom` | 2 | 3 | 2ae69e 335c06 335ee2 |
| `0x37b81d` | `IDirectSoundStream_SetMixBinVolumes` | 2 | 4 | 2216b2 333b63 335b89 335bc3 |
| `0x37b822` | `IDirectSoundStream_Pause` | 2 | 4 | 21f45c 21f638 21f8de 2ae4d3 |
| `0x37b827` | `IDirectSoundStream_FlushEx` | 4 | 5 | 2ae4e2 333ef6 335744 33598d 335d13 |
| `0x37b83f` | `IDirectSoundStream_GetVoiceProperties` | 2 | 1 | 21fb38 |
| `0x37b844` | `DirectSoundDoWork` | 0 | 4 | 21ec37 33574c 335be4 335bfc |
| `0x37b86d` | `XAudioDownloadEffectsImage` | 4 | 2 | 1913a4 191647 |
| `0x37ba6f` | `XAudioSetEffectData` | 3 | 2 | 21ee6f 21fa07 |
| `0x37c5c8` | `IDirectSoundBuffer_SetFrequency` | 2 | 1 | 3e314e |
| `0x37c5e4` | `IDirectSoundBuffer_SetMixBins` | 2 | 9 | 21ea16 220b24 220ca5 220d7e 2217f7 2aec82 2aedd4 2aef1f 3e321a |
| `0x37c600` | `IDirectSoundBuffer_SetConeOutsideVolume` | 3 | 1 | 220b69 |
| `0x37c620` | `IDirectSoundBuffer_SetMaxDistance` | 3 | 3 | 21e898 220b39 220d96 |
| `0x37c644` | `IDirectSoundBuffer_SetMinDistance` | 3 | 3 | 21e8a7 220b48 220da5 |
| `0x37c668` | `IDirectSoundBuffer_SetPosition` | 5 | 1 | 220ea1 |
| `0x37c69d` | `IDirectSoundBuffer_SetDopplerFactor` | 3 | 1 | 220b5e |
| `0x37c6c1` | `IDirectSoundBuffer_SetRolloffFactor` | 3 | 1 | 220b53 |
| `0x37c6e5` | `IDirectSoundBuffer_SetI3DL2Source` | 3 | 2 | 221422 2aef65 |
| `0x37c705` | `IDirectSoundStream_SetOutputBuffer` | 2 | 2 | 21f911 21f923 |
| `0x37c70a` | `IDirectSoundStream_SetMixBins` | 2 | 6 | 220136 2216d7 333f7e 335a73 335b1c 335cba |
| `0x37cc4a` | `IDirectSoundBuffer_SetBufferData` | 3 | 2 | 22158d 3e3bb8 |
| `0x37d141` | `IDirectSound_CommitDeferredSettings` | 1 | 1 | 21f1fc |
| `0x37d4be` | `IDirectSound_CreateSoundBuffer` | 4 | 7 | 21e82b 21e885 21e9db 220ac3 220c21 220d1d 3e3b92 |
| `0x37d4e2` | `IDirectSound_CreateSoundStream` | 4 | 1 | 2ae68d |
| `0x37d506` | `IDirectSound_SetDistanceFactor` | 3 | 1 | 21e556 |
| `0x37d52a` | `IDirectSound_SetDopplerFactor` | 3 | 1 | 21e5fa |
| `0x37d54e` | `IDirectSound_SetOrientation` | 8 | 1 | 22088c |
| `0x37d598` | `IDirectSound_SetPosition` | 5 | 1 | 2207ba |
| `0x37d5cd` | `IDirectSound_SetRolloffFactor` | 3 | 1 | 21e572 |
| `0x37d797` | `DirectSoundCreate` | 3 | 4 | 21e516 33334f 3338b0 334167 |
| `0x37d7de` | `DirectSoundCreateBuffer` | 2 | 1 | 221539 |
| `0x37d835` | `DirectSoundCreateStream` | 2 | 1 | 335ed3 |

Notes on the table:

- `args` for `IDirectSoundStream_*` flat entries are taken from the
  `jmp` target (`CDirectSoundStream_*`) and the XDK signatures; the thunks
  themselves are bare `jmp`s. `XAudioSetEffectData` is not a thunk: it is a
  real function at `0x37ba6f` that returns with `ret 0Ch` (at `0x37bc6b`), so
  it takes 3 stack arguments (Halo's calls at `0x21ee6f`/`0x21fa07` push
  three).
- `IDirectSoundBuffer_Unlock` is verified as `xor eax,eax; ret 14h`: on Xbox
  `Unlock` does nothing and the buffer memory is the guest's.
- `IDirectSound_Release`, `IDirectSoundBuffer_Release` call `[vtable+8]`
  (slot 2, `Release`) on the adjusted pointer.

### Packet helpers and private vtables

| address | from | what it is |
|---|---|---|
| `0x37c20a` | `0x3321c8` (`sub ecx,4; jmp`) | secondary-vtable adjustor thunk (vtable at `0x417160`) |
| `0x37f0b8` | `0x3321d0` (`sub ecx,8; jmp`) | same, vtable at `0x4171fc`/`0x417200` |
| `0x37f38a` | `0x410eb5` (XPP) | `XMOAcceptPacket` clears the completed size and marks the packet pending |
| `0x37f3a8` | `0x410ddc`, `0x410e5e`, `0x410ef4` (XPP), `0x37f850` (stream flush) | `XMOCompletePacket` publishes size and status before invoking the callback or signalling the event |

The `0x3321xx` thunks live in `.text` and are only reached through a vtable.
The library walk checks both vtable slots and both jumps before grouping
the thunks with `DSOUND`. An outside caller keeps the library.

`register/xmo.rs` handles both packet calls synchronously, including on
clock-only hosts. The guest callback or `NtSetEvent` runs on the caller's
stack and returns to the helper's epilogue. Stream playback queues its
notifications separately.

### Called through vtables, not flat functions

`IDirectSoundStream` is an XMO. The game calls `AddRef`, `Release`,
`GetInfo`, `GetStatus`, `Process`, `Discontinuity` and `Flush` as virtual
methods. The static vtable is at `0x00417170`, 7 slots in XMO order (checked
by `ret N` and body of each):

| slot | address | method | stack args |
|--:|---|---|--:|
| 0 | `0x37ab40` | `AddRef` | 1 (increments `[this+8]`) |
| 1 | `0x37ab87` | `Release` | 1 |
| 2 | `0x37abd5` | `GetInfo(XMEDIAINFO*)` | 2 |
| 3 | `0x37acd4` | `GetStatus(DWORD*)` | 2 |
| 4 | `0x37ad25` | `Process(src, dst)` | 3 |
| 5 | `0x37ac3c` | `Discontinuity()` | 1 |
| 6 | `0x37ac89` | `Flush()` | 1 |

The stream object's first dword is that vtable pointer, so the shim writes
`Layout::stream_vtable` (default `0x417170`) at offset 0 of every stream it
creates; the override layer replaces the seven slot targets. The real object
keeps its refcount at `+8` and a `CMcpxStream*` at `+0x24`; the shim keeps
all state host-side, so only the vtable word is guest-visible.
Other vtables in `.rdata` (`0x4170e0`..`0x4172c8`, one per `CDirectSound*`
and `CMcpx*` class) are not reached by the game.

## Guest objects

- **`IDirectSound`**: a singleton. `DirectSoundCreate(pguid, ppDS, pOuter)`
  (`ret 0Ch`) creates it, later calls AddRef the same object. Returned
  pointer is `object + 8` in the original; the shim returns an opaque
  guest-allocated block instead.
- **`IDirectSoundBuffer`**: `CreateSoundBuffer(this, DSBUFFERDESC*, ppBuf,
  pOuter)`. Descriptor (6 dwords, `dwSize = 0x18` verified at every call
  site): `dwSize, dwFlags, dwBufferBytes, lpwfxFormat, lpMixBins,
  dwInputMixBin`. Two shapes appear in Halo 2:
  1. flags `0x100000`, `0x100010`, `0x80010`, `0x2010`, no format,
     `dwBufferBytes = 0`: mix-in/FX buffers that carry no samples.
     `CMcpxBuffer_Play` forces looping when `flags & 0x182000`. The
     `DSBCAPS_FXIN` ones (`0x180000` bits; init `0x21e82b`/`0x21e885`,
     sound core `0x220c21`, `0x220d1d`) read the FX send their
     `dwInputMixBin` names (`0x17..0x19` and up). The `DSBCAPS_MIXIN` ones
     (`0x2010`, sound core `0x220ac3`) leave `dwInputMixBin` 0: the library
     gives every mix-in that is not FX-in the input bin `0x1f`
     (`DSMIXBIN_SUBMIX`, `0x37cf1b`..`0x37cf36`).
  2. standalone `DirectSoundCreateBuffer` (`0x221539`): format set, data
     supplied with `SetBufferData(buf, pv, bytes)` pointing into the game's
     own memory (allocated from its arena at `0x510800`), then
     `SetHeadroom(0)`, `SetVolume(-10000)`, `Play(0,0,flags)`.
- **`IDirectSoundStream`**: `CreateSoundStream(this, DSSTREAMDESC*, ppStream,
  pOuter)`; descriptor `{ dwFlags, dwMaxAttachedPackets, lpwfxFormat,
  lpfnCallback, lpvContext, lpMixBins }`. The stream at `0x2ae68d` ORs
  `0x20000000` into the caller's flags; the one at `0x335ed3` uses
  `0x40000000`. The shim stores flags and does not interpret them.
- **`XMEDIAPACKET`**, 6 dwords (verified: `CMcpxStream_Process` copies six
  dwords, zeroes completed size, writes `E_PENDING`):
  `pvBuffer, dwMaxSize, pdwCompletedSize, pdwStatus, hCompletionEvent |
  dwCompletionContext, prtTimestamp`.
- **`WAVEFORMATEX`**: `wFormatTag u16, nChannels u16, nSamplesPerSec u32,
  nAvgBytesPerSec u32, nBlockAlign u16, wBitsPerSample u16, cbSize u16`.
  Xbox ADPCM is tag `0x69`, 4 bits, `nBlockAlign = 36 * channels`, with a
  trailing `wSamplesPerBlock` (64) the shim does not read.
- **`DSMIXBINS`**: `{ dwMixBinCount, lpMixBinVolumePairs }`, pairs
  `{ dwMixBin, lVolume }` (verified: Halo passes count 5 with bins 5..10).

### Positioned sound

Halo 2 positions sound through 3D mix-in buffers, not through 3D streams.
Its sound core keeps a table of submix records at `[sound globals] +
0x1a18` (`0x3c` bytes each, the buffer at `+0x34`, the bin Halo routes to
at `+0`). Two kinds fill it:

- **Static submixes**, one per slot at init (`0x21e755` calls `0x220a70`
  for each of the config's `+0xc` slots, a count kept at globals `+8`).
  Each is a `DSBCAPS_MIXIN | DSBCAPS_CTRL3D` buffer (`0x2010`, no input
  bin) and its record's bin is `0x1f`, the library's `DSMIXBIN_SUBMIX`
  (`0x220b33`). These carry the positioned world sounds.
- **Dynamic submixes** (`0x220b90`, from slot `[globals+6]` up): an FX-in
  pair, a `0x100000` buffer on the caller's FX send with speaker bins
  `0..5`, and a `0x80010`/`0x100010` 3D buffer reading the same send. Their
  record's bin is that send (`0x17` and up).

Every 3D submix's own mix bins are the default 3D set `{6, 8, 7, 9, 10}`
and its min and max distance are `FLT_MAX` (`0x220b29`..`0x220b48`,
`0x220d7e`..`0x220da5`), so no distance is ever past the minimum. The static
ones also get rolloff, Doppler and cone outside volume 0
(`0x220b53`..`0x220b69`). A channel's stream
joins its submix with `SetOutputBuffer` (`0x21f911`), which puts the
submix's input bin in the stream's list (`0x37bd54` through `0x37a500`).

`SetPosition` at `0x220ea1` (to `IDirectSound3DBuffer_SetPosition`,
`0x37c668`) moves the submix. Halo plays every FX-in buffer it makes, and
none of the static submixes: their creation is the only `CreateSoundBuffer`
site with no `Play` after it (call sites in the table above). It calls
`GetStatus` on a sound's static submix before it starts the sound
(`0x1296aa`) and takes "not playing" as free.

The shim gives every mix-in buffer an `audio::MixIn` (removed on `Release`).
An FX-in buffer's bus reads its FX send, as on the MCPX: every voice sending
to that bin reaches it. A static submix's bus gets a host bin of its own
(`audio::Mixer::add_submix`, `0x100` up), because every submix has the same
guest bin `0x1f`, which means "my output buffer" and not a shared bus. The
guest sees `0x1f` in `GetVoiceProperties` and `SetMixBins`, as the library
reports it.

When the shim pushes a stream's routing to the mixer it swaps
`0x1f` for the host bin of the stream's own output buffer
(`state.rs`, `mixer_bins`). A `0x1f` with no submix output buffer reaches
nothing. A static submix passes audio while it is not paused, played or not.

Its `GetStatus` still reports playing only after `Play`, so Halo's free-slot
test finds it free. Every buffer and stream gets its mix bins from creation
and from `SetMixBins`/`SetMixBinVolumes`; position, distances, cone,
rolloff and the listener reach `audio` through `refresh_3d`.

A stream sent
to a submix is heard panned by the submix's position against the listener
(the model is in `docs/platform/audio/audio.md`, "Positional model"). An FX-in
mix-in that is not playing, or a send bin no mix-in owns, is silent, as an
unused FX send was on the MCPX.

With Halo's parameters (rolloff 0,
`FLT_MAX` distances) the DirectSound 3D distance curve is unity: Halo
attenuates by distance itself, through the voice's volume and mix-bin
volumes (below), as it did on the hardware.

### Distance attenuation

Halo 2 computes every gain itself and hands DirectSound millibels; nothing
in the 3D API attenuates (rolloff 0, `FLT_MAX` distances, no listener
rolloff). Per sound channel the update at `0x21fa80` (called from the sound
source update `0x128ca0`, whose spatial inputs `0x12a1b0` copies into the
channel's parameters) takes three paths:

- **Plain streams** (no submix): `SetVolume` with the channel gain, and
  `SetMixBins` (`0x220136`) with pairs from the panner object
  (`[sound globals+0x2ab4]`, vtable methods `0x2af7b0`, `0x2af800`,
  `0x2af920`, `0x2afb80`). The panner sums the channel's dB terms per
  speaker (left and right terms, an overall positional term, a submix term)
  and converts each with `0x12aff0` (clamp to -64..0 dB) to `100·dB` mB.
  Speaker bins are `{0, 1, 4, 5}` for a sound flagged for the speakers,
  otherwise the crosstalk bins `{6, 7, 8, 9}`; bin 10 (I3DL2) carries the
  reverb send.
- **Streams in a static submix** (a slot below globals `+8`, given by
  `SetOutputBuffer` at `0x21f911` when the channel starts): `SetVolume`
  with the channel gain (`0x21fbe1`), and `SetMixBins` (`0x220136`) with
  the panner's pairs, to which panner method `+0x10` appends bin `0x1f`
  at the submix gain term (`0x2200c3`, channel `+0x28`).
- **Streams in a dynamic submix** (a slot from globals `+8` up): the
  stream's `SetVolume` is 0 and the gain goes to the record's send bin
  through `SetMixBinVolumes` (`0x2215d0`, which diffs against
  `GetVoiceProperties` and falls back to `SetMixBins`); the submix's
  buffers get `SetVolume` with the submix gain and their own pairs
  (`0x21ff09`..`0x22002d`).
- **Filters**: `0x2201f0` evaluates the sound's filter curves and calls
  stream `SetFilter` (`0x2203e9`) and `SetLFO`; the submix update
  `0x2211e0` sets the mix-in's `SetI3DL2Source` (obstruction and
  occlusion) and `SetFilter`.

**Whose ears.** Every gain above is computed against one of the game's
own listeners (one per local user, `0x48`-byte records at
`[0x4e6380] + 0x88`), selected at admission (`0x127d00`) and refreshed
per sound each frame (`0x1281da`, stored at sound `+0xa1` at `0x12823a`). The DirectSound listener is not one
of them: the listener update `0x127400` sets it (`0x220790`,
`SetPosition` at `0x2207ba` with `DS3D_DEFERRED`, committed once a frame
at `0x21f1fc`) to the origin facing +x, and mix-in positions are relative
to the sound's own listener.

A sound the game takes as a local user's
own (`0x18d4f0`) starts with no position at all and plays at full level
in the ears. Clanker sounds stay positioned and the game selects a
listener from the human seats ([bots.md](../../live/bots/bots.md#51-what-has-to-be-made-up-traced)).
The shim applies `DS3D_DEFERRED` settings at once. Halo commits
every frame, so only the moment inside a frame differs.

So the attenuation lives in the voice volume and mix-bin volumes, and those
must survive `SetOutputBuffer`. The library keeps a voice's bin list and a per-bin
volume table apart (`crates/platform/dsound/src/mixbins.rs`, from `0x37bc89`
`SetMixBins`, `0x37a4db` `SetMixBinVolumes`, `0x37bd54` `SetOutputBuffer`
and `0x37a500`): `SetOutputBuffer(mix-in)` replaces the list with the
mix-in's input bin at `1 / channels`; a later `SetMixBins` routes the
given pairs and adds the send back; `SetMixBinVolumes` changes volumes
only, never the list; null takes the send out and keeps the rest. A
stream is not sent to the mix-in alone at unity: that would play a sound in
a submix at full level and unpanned however far away it was.

#### What changes the room send

The distance/cone evaluator (`0x12ad30`, distance curve at `0x12ac20`)
takes a listener-relative vector. In `0x129aa0` its magnitude-dependent
gain either contributes dB to the common channel gain, or goes into the
submix gain term. `0x12a1b0` copies the separate sound-class room trim
(class `+0x10`) into channel `+0x14` and the spatial terms into channel
`+0x18` and `+0x28`.

The panner does not measure distance again. For
example, `0x2af920` builds speaker pairs from per-speaker terms, and its
bin-10 pair from the sum of its input record's `+4` and `+8` dB terms,
with an additional trim in the two-channel case. `0x2af7b0` selects
another panner by flags, `0x2af800` appends a specified bin, and
`0x2afb80` handles layout-dependent pairs.

A change in a common gain
affects direct and wet together. The *absolute* bin-10 level can change
with the game mix even with a fixed source room descriptor.

At `0x129790` the submix position is transformed for the assigned
listener. Separately, the game combines a class room trim with a
transmission term when acoustic inputs are available. `0x220e00` submits
position and smooths obstruction and occlusion into submix `+0x30`
and `+0x2c`.

`0x2211e0` converts those to losses and combines the
room trim with the global room level. It writes that same result to
`lRoom` and `lRoomHF`, zero to source room rolloff, and fixed LF ratios
(zero obstruction LF loss, partial occlusion LF loss). At `0x2aef65`
the panner forwards the global descriptor prepared by `0x220fd0`, also
with equal room fields and zero source room rolloff.

`0x2ae7a0` builds
a fade envelope. Neither source setter derives a room HF slope from
geometric distance. Moving across an acoustic boundary can still change
both levels and coloration.

The retail library copies all nine fields at `0x37c0e9`. Its voice
calculator (`0x37ae57`, I3DL2 helper `0x38368b`) splits each loss
by its LF ratio, adding obstruction only on the direct path. The helper
uses the room level again for the wet HF coefficient. The two room fields
agree at both Halo setters.

Its distance correction multiplies voice distance
by both room factors. Above unity the helper adds the product's level
in millibels to the room level. With Halo's zero source factor it skips
the correction. This is a calculation of a voice parameter, before the
MCPX sums the bins.

The software model uses the named roomHF field and an inverse-distance
room curve for general I3DL2 inputs. Nonzero source rolloff with finite
3D distances is a model for other callers, outside the verified Halo case.

### Notification and callback contracts

For a full sim parity report, `DirectSound` records buffer plays and ends,
synchronized releases, stream starts, packet submissions and completions,
and effective frequency changes. It records completion after both guest
writes succeed. The HLE also records successful event signals and dispatch
of each guest callback, including callbacks deferred to a later tick.

The guest scheduling observers identify each admitted instance by its salted
datum, sound tag, owner, track, pitch range, permutation and chunk.
`0x126000` admits or rejects a request, `0x128700` chooses the channel
and `0x128ca0` submits its current owner. The finish observer at
`0x127320` takes the reason before the owner's callback. The observer at
`0x127390` sees the slot released after that callback, so a nested start
or finish retains its place in the sequence.

Entries keep dispatch order and the output frame of each event. Buffer
ends share their mix quantum's closing frame. Simultaneous releases under
one mixer lock are listed by guest handle. The report stores the sequence
in the [sim component series](../../live/sim-bench/sim.md#finding-the-first-differing-state).

- **Packet completion.** `Process` writes `E_PENDING` (`0x8000000A`) to
  `*pdwStatus` and 0 to `*pdwCompletedSize` immediately (verified). When the
  mixer finishes the packet, the shim writes the completed size (the whole
  packet) and `XMEDIAPACKET_STATUS_SUCCESS` (0). A flush completes pending
  packets with `XMEDIAPACKET_STATUS_FLUSHED` (`E_ABORT`, `0x80004004`). The
  completed size written is always the packet's original `dwMaxSize`, even
  for an untouched flushed packet (verified: `0x37f850` calls `0x37f3a8`
  with the size from the packet record).
- **Completion signal (verified, `0x37f3a8`).** The routine writes the
  completed size and status, then, if the stream has a callback, calls
  `lpfnCallback(lpvContext, packetContext, status)` (stdcall); otherwise it
  signals the event handle in the fifth dword through the kernel import at
  `0x411640` with `(handle, 0)`.
- **Ordering.** Packets complete in submission order, including empty ones:
  an empty packet queued behind a pending packet waits for it (and a later
  flush aborts it). `Process` on a stream
  that is not ready returns `DSERR_INVALIDCALL` (`0x88780032`, verified:
  `Process` tests `GetStatus` bit 0 and substitutes that code). The shim
  reports "not ready" once `dwMaxAttachedPackets` are outstanding.
- **Who runs it.** The real library completes packets from the APU
  interrupt/DPC. The shim has no thread of its own by default, so a
  completion is written wherever the game can observe it: `Process` and
  stream `GetStatus` collect first (a game that polls capacity or status sees
  the interrupt's result), `Flush`/`FlushEx` and zero-length packets complete
  at once, and `DirectSoundDoWork` collects everything. The mixer is
  what consumes packets, so something must render it. See "Audio clock".
  Events are `EventSink::signal_event(handle, token)`, and callbacks are queued
  with `EventSink::stream_callback(StreamCallback)`. Through `register`,
  events reach the kernel after the guards drop. Callbacks run as guest
  calls before the override returns (see "Runtime registration"), or, for
  completions a host render produced, from the completion DPC (below).
- **The completion DPC.** On the Xbox a stream callback runs from the APU's
  DPC as soon as its packet completes. `Hle::completion_dpc()` is a kernel
  periodic-source handler that does the same on logical time: while
  callbacks are queued it calls `DirectSoundDoWork()`
  (`register::COMPLETION_DPC_TARGET`, `0x37b844`) on the DPC stack, whose
  override runs every queued callback, in order, before it returns; with
  none queued it calls nothing. `boot::dsound_glue` adds it at one period
  per audio quantum (`COMPLETION_RATE`, 187.5 Hz) from the output's own
  origin, so its deadlines are the grid's. Those deadlines also stop the
  scheduler's idle advance at every quantum, so the runner renders at each
  grid point and a callback runs at most two quanta (10.7 ms) after its
  packet completed, whatever the game's frame rate. Before this, a
  callback waited for the game's next DirectSound call on a guest thread:
  Halo makes those in its once-a-frame sound update, so a voice stream's
  refill came up to a frame and more after the completion, past the one
  20 ms packet it had left, and the stream starved about every packet.
  Events and polled statuses were already current when the game looked:
  they do not depend on this.
- **Order of effects (verified, `0x37f3a8`).** Completed size and status are
  written to guest memory first, then the event is signalled or the callback
  queued. Completion order is submission order. Neither happens while a guest
  memory or `DirectSound` guard is held.
- **Event references.** A packet queued with an event (stream without a
  callback) calls `EventSink::retain_event(handle, token)`, where `token` is unique to
  the packet. Through `register` that
  becomes `Events::reference(handle)`, which a kernel sink implements with
  `Kernel::reference_dispatcher` so the completion still reaches the event if
  the guest closes its handle first. Exactly one `signal_event` follows per
  retained packet, or one `release_event` if the stream is released with the
  packet still pending (the library drops those silently, leaving the status
  `E_PENDING`). Pins are matched by packet token, not by handle or queue
  position, so a packet whose `reference` failed (it has no pin) can never
  consume or drop another packet's pin: it falls back to `Events::signal(handle)`,
  as does any sink that does not pin.
- **Delivery order.** The shim collects each call's event operations
  (retain, signal, release) as one batch and `register` publishes the batch to
  an ordered outbox while the `DirectSound` lock is still held, so batches
  are ordered like the state changes that produced them. They are drained after
  every guard is dropped, one drainer at a time (the pump cannot signal a
  packet before the `Process` that queued it has pinned it, and a concurrent
  close cannot lose a notification).
- **Completion writes are retried, not lost.** A packet stays at the head of
  its stream until its size and status writes succeed. A guest fault in either
  write leaves the packet (and its pin) queued; the next `Process`,
  `GetStatus` or `DoWork` completes it.
- **Buffers have no notifications in Halo 2.** `SetNotificationPositions`,
  `SetPlayRegion` and `SetLoopRegion` are not matched and have no call sites.

### How Halo feeds its streams

Two feeders, read from the disassembly:

- **Sound core streams** (music and dialogue, created at `0x2ae68d`) are
  polled. The once-a-frame sound update (`0x21ee80`, from the frame at
  `0x125b40`) walks the streams (`0x21f22f` → `0x2ae820`): while stream
  `GetStatus` reports room, it asks the source (vtable `0x45711c`, slot 3,
  `0x2ae290`) for a packet, `Process`es it, then calls `Discontinuity`.
  The source keeps two packet slots in one `0x20000`-byte block and reads
  their status words directly; a slot is free once its status is no longer
  `E_PENDING`. The packets carry no event and the stream no callback. The
  packet size is the word at `0x47f0e0`: `0x10000`, or `0x4000` unless
  `[[0x4e6948]+8] == 3` (`0x125797`). At 44.1 kHz stereo PCM16, 16 KB is
  93 ms, so two packets ride out a poll that comes a frame late, but not
  two frames late at 30 Hz with jitter. A source with data waiting also
  feeds at once from the read path (`0x22077d`). The sound table's feed
  plays these sounds on host streams instead, fed from a thread of its own
  1 s ahead, so a slow frame starves none of them
  ([sound-instances.md](../../engine/sim-sound/sound-instances.md#mixer-feed)).
- **Voice streams** (`DirectSoundCreateStream` at `0x335ed3`, flags
  `0x40000000`) are 8 kHz mono PCM16, `dwMaxAttachedPackets = 2`, and are
  refilled only from their completion callback: `0x335d82` → `0x335d38`
  submits the next 320-byte (20 ms) packet; `0x335d99` → `0x3358e5`
  rotates three 320-byte packets and decodes more every third. The
  callback must run within 20 ms of a completion or the stream starves.
  The rest of that code runs from a kernel timer DPC (`KeSetTimer` at
  `0x333c28` and `0x333e3b`, 1 ms or `19 - n` ms) and raises IRQL around
  its stream state, as code whose callbacks come at DPC level must.

## Audio clock

[Output clock and scheduling](output-clock.md#audio-clock)

### Consumers and the output thread

[Output clock and scheduling](output-clock.md#consumers-and-the-output-thread)

### Mixing off the game thread

[Output clock and scheduling](output-clock.md#mixing-off-the-game-thread)

### Real-time output

[Output clock and scheduling](output-clock.md#real-time-output)

### Game speed

[Output clock and scheduling](output-clock.md#game-speed)

### Output thread timing

[Output clock and scheduling](output-clock.md#output-thread-timing)

### Audio stats

[Output clock and scheduling](output-clock.md#audio-stats)

## Memory model

[Buffer memory and voice effects](voice-effects.md#memory-model)

## What is implemented

[Buffer memory and voice effects](voice-effects.md#what-is-implemented)

## Dry effects image

[Buffer memory and voice effects](voice-effects.md#dry-effects-image)

## Effects, voice entries and FlushEx

[Buffer memory and voice effects](voice-effects.md#effects-voice-entries-and-flushex)

## Voice effects

[Buffer memory and voice effects](voice-effects.md#voice-effects)

## Overrides

[Override registration and tests](registration.md#overrides)

### Runtime registration

[Override registration and tests](registration.md#runtime-registration)

### Boot integration

[Override registration and tests](registration.md#boot-integration)

## Tests

[Override registration and tests](registration.md#tests)

## Not verified

[Override registration and tests](registration.md#not-verified)

## Controller-speaker routing

[Override registration and tests](registration.md#controller-speaker-routing)
