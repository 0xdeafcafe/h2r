# Bink HLE

Status: Built. Code: `crates/platform/bink-hle/src`, `crates/extensions/game-core/src/movies_glue.rs`, `crates/apps/web-runtime/src/services.rs` (the browser). Tests: `crates/platform/bink-hle` (`xbe_pins` is ignored; `tests/bik.rs` reads the retail disc when it is present).
Switch: `--movies`, `--no-movies`, `--no-bink` (command-line flags).

`crates/platform/bink-hle` replaces the Bink 1.x player that Halo 2 links statically
(sections `BINK*`, `BINKDATA`). It plays the disc's own `.bik` files: the
decoder is the `infinitier_bik_decoder` crate, pure Rust, read a frame at a
time from the disc ([Decoders](#decoders)). It is licensed
GPL-3.0-or-later, so every binary built with the player (the native game,
the apps, the browser's module) is GPL-3.0-or-later as distributed. A
transcode installed by `h2 movies` ([movies.md](../../formats/movies/movies.md)) plays a movie
the disc does not have, on the native hosts.

Every host (`h2 run`, `h2 serve`, `h2 play`, the apps) makes the same choice
at startup (`crates/extensions/game-core/src/movies_glue.rs`), and the browser's
runtime plays the disc's movies through the same player
(`movies_glue::install_from_disc`, [web-runtime.md](../../apps/web-runtime/web-runtime.md),
"Services"). No ffmpeg and no install step are needed.

Playback is optional. Headless runs and level boots
default to skip mode. Skip mode answers the Bink API too (`NO_MOVIE_API`: the
wrapper's init still calls `BinkSetMemory`; the rest serves a movie that is
never open), so the lift leaves the whole Bink library out
([lift-pruning.md](../../recompiler/emit/lift-pruning.md), "Library cuts") and `--no-bink`
is refused on such an image. The log records the selection:

```text
movies: playback (3 from the disc: intro_60, attract_60, credits_60)
movies: playback (3 from the disc: intro_60, attract_60, credits_60; 1 transcoded: intro_60)
movies: playback (3 transcoded: attract_60, credits_60, intro_60)
movies: skip (none installed in ~/Library/Application Support/h2recomp/movies; `h2 movies <disc.iso>` installs them)
movies: skip (none on the disc)
movies: skip (off: --no-movies)
movies: skip (off: headless run; --movies DIR plays them)
movies: skip (off: level boot 01a_tutorial; --movies DIR plays them)
```

The first line is the usual one. The second has a transcode behind the
disc's movie, used only if the `.bik` does not open. The third and fourth
come from a disc without its `bink` directory; the fifth is the browser's
for such a disc.

`--movies DIR` points `h2 run`/`h2 play` at another transcode directory and
plays the movies even headless or on a level boot, `--no-movies` forces skip mode, and `--no-bink` (run only) leaves the original player in
place. Campaign scenes rendered by the engine are separate from disc Bink
files.

All addresses are virtual addresses in the retail XBE (XDK 5849). The
identification was done by hand from `h2 disasm` plus a throwaway
call-site scanner: the Bink code has no signature database (`h2 symbols`
covers XDK libraries only, see [xdk-libraries.md](../../recompiler/symbols/xdk-libraries.md)), so each
function is named from its call shape and the Bink 1.x public API.

## Execution

Bink is linked into the XBE, not an imported DLL. The lifted library is not
run: the HLE overrides the public API at function entries. `BinkOpen`
(`0x003e0af0`) resolves a manifest entry; `BinkDoFrame` (`0x003e2870`)
obtains a host BGRA frame; `BinkCopyToBuffer` (`0x003e2830`) copies the
retained picture into the guest's locked texture. `BinkWait`,
`BinkNextFrame` and `BinkClose` preserve pacing, position, looping and
lifetime.

The engine wrapper remains compiled code. The table below gives
all ten override addresses. A movie missing from the disc, or a corrupt
file, makes the source decline the open; the HLE's NULL return uses the
wrapper's failed-open handling. No code of the retail Bink player is
extracted or copied into this repository; the `.bik` decoder is a separate
Rust crate ([Decoders](#decoders)).

### Read-only address verification

Rechecked on the local retail image using the repository's `h2 disasm`
command, for example:

```sh
h2 disasm /path/to/own/default.xbe 0x156090 300
h2 disasm /path/to/own/default.xbe 0x1568d0 60
h2 disasm /path/to/own/default.xbe 0x3e0af0 100
```

Call sites `0x156256` / `0x156278` target sound setup / open;
`0x1562de` and `0x156316` target mix bins; `0x15632f` targets mix-bin
volumes; `0x155eb9` targets memory setup; and `0x156573` / `0x1566d3`
target close. Wait is called at `0x155faa` and `0x155fc9`. The decode wrapper calls DoFrame at `0x1568da`, NextFrame at
`0x1568e6`, then CopyToBuffer at `0x156949`.

Only addresses and behavioural
observations are recorded here, not instruction bytes. Function names are
inferences from calling convention, call shape and public API behaviour,
not symbols recovered from the stripped executable.

## What the game calls

Only ten functions in the Bink sections are called from outside them, and
every caller is inside the movie wrapper at `0x155e00..0x156b00`. All are
`__stdcall` (callee pops).

| Address | Bink function | Args | Evidence |
|---|---|---|---|
| `0x003e0450` | `BinkSetSoundSystem` | `(open_fn, ds)` ret 8 | called with `0x3e3c90` (Bink's DirectSound opener) and `[kernel_audio + 0x2ab0]` |
| `0x003e0af0` | `BinkOpen` | `(path, flags)` ret 8 | contains the `BIKi` signature compare (`0x3e0be9`); result stored as the handle |
| `0x003e2330` | `BinkWait` | `(bnk)` ret 4 | result negated into the "frame ready" byte |
| `0x003e2630` | `BinkSetMixBins` | `(bnk, track, bins, n)` ret 16 | 4 args, sits next to the volume variant |
| `0x003e2680` | `BinkSetMixBinVolumes` | `(bnk, track, bins, vols, n)` ret 20 | 5 args, run right after the above |
| `0x003e2820` | `BinkSetMemory` | `(alloc, free)` ret 8 | called with the wrapper's alloc/free callbacks `0x156710` / `0x156810` |
| `0x003e2830` | `BinkCopyToBuffer` | `(bnk, dst, pitch, h, x, y, flags)` ret 28 | passed a locked D3D texture, `flags = 3 \| 0x80000000` (32-bit surface, copy all) |
| `0x003e2870` | `BinkDoFrame` | `(bnk)` ret 4 | |
| `0x003e2e50` | `BinkNextFrame` | `(bnk)` ret 4 | |
| `0x003e2ff0` | `BinkClose` | `(bnk)` ret 4 | |

`BinkGoto`, `BinkPause`, `BinkSetVolume`, `BinkGetError` and friends are
linked in but never called; there is nothing to hook.

HBINK fields the wrapper reads: `+0` width, `+4` height, `+8` frames,
`+0xc` current frame (1-based, equals frames on the last frame), `+0x14` and
`+0x18` the frame rate numerator and denominator.

## The engine's movie wrapper

One global state block of `0xe0` bytes at `0x4e9188`:

| Address | Meaning |
|---|---|
| `0x4e9188` u8 | wrapper initialised (set by `0x155ea0`) |
| `0x4e9189` u8 | a movie was started |
| `0x4e918a` u8 | `BinkWait` says a frame is due |
| `0x4e918b` u8 | input skip enabled |
| `0x4e918c` u8 | finished (last frame shown) |
| `0x4e9190` u32 | start flags (below) |
| `0x4e9194` u32 | HBINK, 0 when no movie |
| `0x4e9198` / `0x4e919a` i16 | width / height |
| `0x4e91a0` u32 | D3D texture the frames are copied into |

Functions:

| Address | Role |
|---|---|
| `0x155ea0` / `0x155ed0` | init (calls `BinkSetMemory`) / dispose; referenced from a table at `0x440f64` / `0x440f68` |
| `0x156090` | start movie `(path, flags)` ret 8: allocates a buffer, opens Bink, sets mixbins, creates the texture |
| `0x156040` | per-frame tick: wait, decode and blit, draw, service |
| `0x1568d0` | `BinkDoFrame`, `BinkNextFrame`, lock texture, `BinkCopyToBuffer` |
| `0x156960` | draw the texture as one screen quad (record `0x4e91c4`, rectangle `0x485a8a`) |
| `0x155f80` | service: finished check (current frame == frames), polls skip input via `0x156ab0` |
| `0x156ab0` | true if any of ten controller buttons (ids 0..7, 0xc, 0xd) is down |
| `0x1565a0` / `0x156560` / `0x155f10` / `0x1566c0` | stop variants: `BinkClose`, release texture, clear flags |
| `0x155f60` | `IsPlaying`: `ST_BINK != 0 && ST_ACTIVE` |
| `0x1564e0` | remaining time in ms (`frames * den * 1000 / rate`) |
| `0x223aa8` | path builder: `d:\bink\%s_%d.bik` (`0x4575d0`) with name and `60` |

Start flags (`0x4e9190`): bit 0 loop (never finishes), bit 1 skippable by
button, bit 2 and bit 5 extra mode bits (bit 5 restores state on stop), bit 4
draws the movie stretched over the screen rectangle (clear: centred at its
own size, `0x00156982`), bit 8 large preload buffer and the button skip held to the input-skip byte `0x4e918b`, bit 9 that byte cleared at the start ([Intro skip](#intro-skip)).

Name strings: `attract` `0x4575e4`, `credits` `0x4575ec`, `intro` `0x4575f4`.

Callers of the start function:

| Call site | Movie | Flags | Where |
|---|---|---|---|
| `0x12bff5` | intro | `0x1c6` | `0x12bf90`, boot intro; returns whether a movie is playing; called from `0x18e937` |
| `0x163949` | intro | `0x3c6` | `0x163890`, level/menu entry (the "intro pending" byte `0x547f28`) |
| `0x223a63` | attract | `0xe` | `0x223a21`, from idle timer `0x223976` (called from `0x147aad`) |
| `0x2ab8e7` | credits | `0x40c` | `0x2ab8c0`, credits widget (table `0x44eca8`; remaining time at `0x44ecb8`) |

End-of-movie and skip are entirely wrapper logic: `0x155f80` sets
`ST_FINISHED` when `FrameNum == Frames`, or `0x156ab0` reports a button on a
skippable movie, and the next tick runs the stop path.

### Intro skip

The intro (`intro_60`) starts from the boot intro `0x12bf90` (flags
`0x1c6`) and the loading loop `0x163890` (`0x3c6`), so it plays over the
loading frames while the copy goes on underneath; its picture is the native
movie overlay's ([retire-d3d-display.md](../../engine/render-bridge/display.md#movies))
and its sound the Bink audio path's. Both starts are skippable by button
(bit 1), and both carry bit 8, so the service `0x155f80` polls the buttons
(`0x156ab0`) only while the input-skip byte `0x4e918b` is set. The game
owns that byte; nothing of ours touches the poll:

| Where | `0x4e918b` |
|---|---|
| start `0x156090`, flags with bit 9 (`0x3c6`) | 0 (`0x156113`) |
| start, flags without bit 9 (`0x1c6`) | 1 unless a copy is in progress (`0x2148b0`, `0x156133`) |
| loading loop, once the map's copy is done (status 3 or 4) | 1 (`0x163a69`) |

After the copy the loop does not return: it polls input (`0x124950`),
ticks the movie (`0x155f80`) and draws it (`0x2232a0`) until the movie
ends or a button skips it (`0x163a70`..`0x163ae0`). Only then does the
game activate the map. So a button skips the intro exactly when the map
is in its slot, and the game never shows `LOADING n%` after a skip.

### Intro hold

The menu music cannot start under the intro because the menu does not run
under it. The music request (`0x235bfa`, in the controller `0x235bdb`) tests
only the scenario type (`[0x4e0350]+0x10 == 2`) and the screen id, never a
movie; the controller is called by every UI update (`0x147ac0`). Retail's
UI update does not run during the intro: `0x1483c3` loads the menu map in
the loading loop `0x163890`, which returns only after the movie ends or is
skipped (`0x163a70`..`0x163ae2`), and then the game activates the map.

The loop reaches that wait only if the map's cache status (`0x213f10`, asked
at `0x1638a6`) is not 3 or 4 (`0x1638b0`, `0x1638b9` return at once).
Retail copies `mainmenu.map` at every boot, so it is never ready there. Ours
keeps the slots across launches (`map-copy.keep`), so the loop returned
at once, the map activated and the menu and its music ran under the movie.

The `intro-hold` feature (`crates/extensions/game-core/src/intro_hold.rs`)
answers that one call, the one returning to `0x1638ab`, with 2 (queued) for a
status of 3 or 4 while a movie is live (`ST_BINK`, `ST_ACTIVE`) or the intro
is pending (`0x547f28`). The loop then runs retail's path and its own movie
wait. Music then starts as in retail: at the first UI update after the
activation. The attract movie and the credits start from the running UI
(`0x223a21`, `0x2ab8c0`): attract's music stops before the movie by the
timer's lead (see [Attract timer](#attract-timer)), and the credits' screen id
is not one of the music screens (`0x235c0d`..`0x235c32`); both are retail's
own logic. `ui.attract` reports `movie_active` beside `music_active`.

### Intro at boot: what the log says

The wrapper is initialised by slot 11 of the subsystem table `0x440dd8`
(`0x155ea0`, run by `0x137c20` from `0x12b690`, both lifted and not
replaced), before any load. `0x12b690` sets the intro-pending byte
`0x547f28`; the boot intro `0x12bf90` (from `0x18e937`, game start mode 3)
or the loading loop `0x163890` consumes it. `0x12bf90` clears the byte
whether or not a movie starts (it starts one unless the string at
`0x509344` equals `xdemo`). The loop draws the movie through `0x2232a0`
only while `[0x4e9194]` and `[0x4e9188]` are both set, else `LOADING n%`
through `0x12b6f0`.

A boot logs, once, at debug (target `loading`), at the first loading frame
of either view, one line
(`render_bridge::native_hud::loading::first_frame_line`):

```
loading: first frame (outside view): intro_pending=Some(1) wrapper_init=Some(1) movie_handle=Some(0x...) movie_flags=Some(0x1c6) movie_live=true: ...
```

with a verdict: the movie is live; the wrapper is not initialised (every
start is refused at `0x1560d6`); no intro is pending and no movie is up (the
boot intro consumed the byte without starting one); or the intro is pending
and the loop will start it. Each start the player refuses (`BinkOpen` fails,
or skip mode) prints `movies: start refused: PATH (flags 0x..): REASON`
(`BinkHle::record_request`). A refusal inside the wrapper before `BinkOpen`
shows only in the verdict.

### Attract timer

The idle timer at `0x223976` compares the UI clock with the newer of the
last input and the attract reset. On the title and main-menu screens, the
timer closes the music gate a map-configured lead time before the movie
deadline. The shared UI tag supplies that lead at `wigl +0x1c0` via
`0x235ca9`. The menu-music controller at `0x235b9c` applies the gate subject
to its six-second change guard.

When frame limiting is active, the same
screen check (`0x14a224`) makes frame timing at `0x12b0e0` use at least two
vblanks per guest frame.

The start path at `0x223a21` selects
`d:\bink\attract_60.bik` and passes the skippable movie flags to the wrapper.
Its input skip and end-of-movie paths close Bink and reset idle time at
`0x1565a0`. The next eligible UI update opens the music gate and the
controller restarts the intro.

The `attract` feature (`crates/extensions/game-core/src/attract.rs`) observes
the gate before the timer and checks the decoder when the timer first
closes it. `BinkHle::prepare` opens the disc's `attract_60.bik` (or its
transcode), decodes its first frame and keeps that stream for `BinkOpen`.
The guest starts the movie and opens its audio voice at the usual deadline.

If the clip is
unavailable, the guard keeps the gate open before the music controller
sees it. At the deadline the guard logs once and resets the idle clock.

The guard runs in movie playback mode outside film sessions, natively and in
the browser. In skip mode,
the retail timer can fade the music, call the wrapper's skip stub, then reset
the idle clock and restart the music. Film recording and playback use the
retail timer and the film's movie selection.

[`ui.attract`](../../extensions/agent/agent-api-host.md#uiattract) reports the timer, asset
and the wrapper's last attempt. [`audio.loops`](../../extensions/agent/agent-api-input.md#audioloops)
shows the accompanying music transitions.

## Behaviour

`register(&mut dispatch, &hle)` picks a mode by whether a `MovieSource` is
configured.

**Skip (no source).** One override, on `0x156090`. It reads and
logs the path and flags, writes `ST_BINK = 0`, `ST_MOVIE_OPEN = 0`,
`ST_FINISHED = 1`, and returns with `ret 8`. `IsPlaying` is then false and
every caller carries on at once. It does not touch D3D, Bink or audio, so it
needs nothing else of the boot. If the wrapper's state page is not mapped it
leaves it alone.

**Playback (a source is present).** Ten overrides, one per row in the table
above. The wrapper runs as compiled, except its decode and blit `0x1568d0` and
its draw `0x156960`, which are replaced too: the picture goes to the
overlay without touching the guest's texture, and the screen-quad batch
the draw would begin never runs
([retire-d3d-display.md](../../engine/render-bridge/display.md#movies)). `BinkOpen` asks the source for the
movie's stream and returns a fake HBINK; if it declines (movie not on the
disc nor transcoded, unreadable, nonsense dimensions, no free handle)
it returns 0, which the wrapper already handles as a failed open, so a
missing file is a skip in this mode too.

- HBINK structs live in a one-page arena (8 handles of `0x40` bytes). On the
  first open the crate scans `bink_hle::HLE_RESERVED`
  (`[0xa0000000, 0xa1000000)`, the interval reserved for HLE-owned storage and
  never handed to the guest) for the first completely unmapped page, maps it RW
  itself and uses only that page. The search never leaves that range, so it
  cannot take a page the guest has reserved but not yet committed, and it never
  adopts memory that is already mapped. If the range is exhausted `BinkOpen`
  returns NULL (a clean skip). `with_arena_hint` only moves the start inside
  the range; `BinkHle::arena()` reports the page. Other HLE crates should take
  their pages from the same range.
- `BinkDoFrame` decodes frame `FrameNum - 1` into a host BGRA buffer.
  `BinkNextFrame` advances `FrameNum`; past the last frame it wraps to frame
  1, as the original does (`0x3e2fb9..0x3e2fc8` calling the goto at
  `0x3e0820`), which is what loops rely on (the sound restarts with it).
  Non-looping callers stop at `FrameNum == Frames` first: the service
  (`0x15601c`) compares after the decode and blit, so the last picture of a
  movie is never blitted, as with the original player.
- `BinkCopyToBuffer` copies the *decoded* buffer, since the engine calls it
  after `NextFrame`. Surface 3 (32-bit) and 5 write BGRA; 4 and 6 swap red
  and blue; other types write nothing and return 1. Rows and columns are
  clipped to the destination's pitch and height.
- **Sound.** If the stream has a sound track (`MovieStream::audio_info`) and
  the host set an output (`BinkHle::set_audio_out`), `BinkOpen` opens a
  voice and the player keeps 500 ms of PCM queued on it, in 10 ms packets,
  topping it up on every DoFrame and NextFrame (not on Wait, see Pacing). `MixerAudio` makes the
  voice a stream in the `audio` crate's `Mixer`, the one the DirectSound HLE
  renders (`dsound_glue::Audio::mixer`), so movie sound goes out through the
  game's own output and device, at the track's rate (resampled by the
  mixer). `BinkClose` drops the voice, which removes it from the mixer.
  `BinkSetSoundSystem`, `BinkSetMixBins`, `BinkSetMixBinVolumes` and
  `BinkSetMemory` are accepted and do nothing (the game's mix-bin volumes
  for the movie are ignored).
- **Pacing.** `BinkWait` returns 1 until frame `FrameNum` is due:
  `(FrameNum - 1) * 1000 * den / num` ms of movie time. Movie time is the
  wall clock (`SystemClock`; `ScaledClock` at X under `h2 play --speed X`) from
  `BinkOpen` or the last loop; the sound starts then and plays at its own rate.
  `BinkNextFrame` moves to the frame now due when the clock has run more
  than a frame ahead (dropping frames to keep time, as Bink does), never
  past the last frame. `BinkWait` only reads the clock (one `now_us` read a
  call): no feeding and no mixer lock.
- **Spin yield.** In the browser one thread runs every guest thread under the
  cooperative scheduler, so a guest thread spinning on `BinkWait` holds the
  step while the game's main thread waits; a profile of the title screen
  (8.8 s) spent about 850 ms (10% of the worker) in the clock import for the
  spin's reads alone. With `BinkHle::set_yield_spin` on (the default on
  `wasm32`, off natively, where the spin costs only its own core and timing is
  unchanged), a "not yet" that follows another within 4 ms (`SPIN_GAP_US`) does
  not return: it charges the spin's wall time and calls `NtYieldExecution`
  with `BinkWait`'s own entry as the return address over the untouched
  arguments (`playback.rs`, `BinkHle::wait`), so the other guest threads run
  (or the kernel clock advances to its next deadline) and `BinkWait` runs
  again. The re-entered call answers 1 and starts a new spin, charging
  nothing: the other threads' slice is not the spin's time. A call further
  than 4 ms from the last (a frame loop polling) is answered, never held. No
  Rust state is held across the yield, so snapshots are unaffected. The
  movie's clock stays the wall clock; only the spinning moves to the
  scheduler (`a_spinning_bink_wait_yields_the_thread_only_when_asked`).

  Why not the sound's position: the first playback build used it, and the intro
  ran at 0.3 to 0.5 fps with about 1.4 s of game CPU per present (`mean ms cpu
  1408.8`, d3d 0.1; 240 to 400 fps over the same presents with `--no-movies`).
  The wrapper's service spins on `BinkWait` (`0x155fc2..0x155fd0`) until it
  returns 0, and the mixer renders on the kernel's logical clock, which moves by
  executed guest work (1 ns per access). One spin iteration charges about 4 ns,
  so the sound took about 8 million `BinkWait` calls to cover one 33 ms frame.
  On the wall clock a spin ends within one frame of real time
  (`a_spin_on_bink_wait_ends_on_the_wall_clock_with_the_sound_frozen`).
- **Spin and decode cost.** The pacer never makes logical time catch up
  (`crates/runtime/kernel/src/pacer.rs`), so at 4 ns a call the spin alone would
  leave a logical-clock mixer rendering movie sound at a fraction of real time:
  one note, then a dry output. As on the Xbox, both cost the guest their wall
  time at 1 ns an access (`playback.rs`, `ACCESSES_PER_US`), at most a frame a
  call: each `BinkWait` "not yet" after a spin's first charges the time since
  the one before; `BinkDoFrame` and `0x1568d0` charge the decode and feed.
  Logical time keeps up with the movie and never runs ahead
  (`a_spin_on_bink_wait_charges_its_wall_time_to_the_guest`). In `h2 play` the
  mixer runs on the wall clock
  ([dsound.md](../dsound/dsound.md#real-time-output)), so movie sound keeps the
  picture's clock.
- **Cost.** Measured in release by the tests below on the development Mac: `BinkWait`
  about 1.3 us a call through the test runner; `CopyToBuffer` 33 us at
  640x480 and 75 us at 1280x720 (one `write_bytes` for the whole picture
  when the rows line up, else one per row through a reused row buffer;
  per-pixel-row writes were 54 and 182 us); synthetic decode plus copy and
  NextFrame 0.2 ms and 0.6 ms; AVFoundation 1.1 to 1.6 ms a frame at
  640x480 in order. `DoFrame` never decodes the picture already in the
  buffer, and the AVFoundation stream keeps its last picture: asking for it
  again would restart the reader from frame 0 (201 ms at frame 90, and
  growing); it costs 28 us. Copy and decode are not the cause of a slow
  intro. The `.bik` decoder took 7 to 16 ms a frame at 640x480 in order
  (`intro_60` and `attract_60`, frames 1 to 30) in the test profile
  (`tests/bik.rs`), on `DoFrame` on the emulation thread.
- **What is decoded.** The tick decodes only when `BinkWait` says a frame
  is due, so the decoder keeps the movie's rate (29.97 a second) on the
  wall clock, whatever the present rate. A frame `BinkNextFrame` drops is
  decoded, since the next is built on it, but not converted; only the
  frame `BinkDoFrame` asks for becomes BGRA (from tables of each sample's
  terms, the per-pixel formula's pixels:
  `the_table_conversion_is_the_per_pixel_formula`), handed to the draw
  once (`BinkHle::picture`). `render.stats` counts them:
  `native_ui_movie_decoded`, `native_ui_movie_converted`, `native_ui_movie_pictures`.

`BinkHle::requests()` lists every movie asked for and whether it was played.

### What the wrapper does around the API

Read from the retail image, addresses only:

- `MovieStart` (`0x156090`) calls `GlobalMemoryStatus` (`0x331336`, which
  calls `MmQueryStatistics`, kernel ordinal 181) and stores the free memory
  in KiB at `0x47ff80`; it is informational. The kernel implements 181 from
  its own page accounting.
- It allocates the read buffer through the game's own cache allocator
  (`0x12d2f0`, 4 MiB, or 20 MiB with start flag bit 8), protects it
  write-combined (`0x2d15da`, `MmSetAddressProtect` with `0x404`), calls
  `BinkSetSoundSystem` only when the DirectSound object at
  `[0x51ebe4] + 0x2ab0` is set, then `BinkOpen(path, 0x8002000 or 0)`.
- The texture comes from `0x23e340(width, height, 10, ...)`: Halo 2 bitmap
  format 10 (X8R8G8B8) with the linear flag in its `bitm` header (`0x10`),
  so `CopyToBuffer`'s rows are plain linear BGRA at the lock's pitch.
- `0x1568d0` calls `D3D_BlockOnResource` (`0x3fad50`, overridden by
  crates/platform/d3d), the native lock helper `0x3fdbc0` (texture address and
  pitch), then `BinkCopyToBuffer(h, bits, pitch, height, 0, 0, 3 | 0x80000000)`.
  `CopyToBuffer` writes through `Guest::write_bytes`, so the runtime's write
  watch marks the texture's physical pages and the D3D write barrier
  (`d3d_glue::install_write_barrier`) re-uploads them at the next D3D entry,
  as for any guest store; nothing D3D-specific is needed in this crate.

## Host integration

`boot::movies_glue::install` wires the sources and returns the attract
guard for the feature registry. `RunOpts::movies` is a
`movies_glue::Movies`: `Auto` (the default: the disc's movies, and
transcodes in the app data directory, `default_dir()`), `Dir(path)`
(`--movies DIR`: the disc's, and transcodes in `path`) or `Off`
(`--no-movies`). `movies_glue::why_off` gives the reason a run skips
regardless:

- The disc's movies are found through the same VFS that serves the guest
  (`movies_glue::disc_files`: `\Device\CdRom0\bink\<name>.bik` for the
  intro, attract and credits). Each is read where the VFS has it
  (`vfs::FileSource`): a region of the disc image, a file of an extracted
  game folder, or the browser's disc reader (`movies_glue::bik_source`).
  The `.bik` source comes first; a transcode plays a movie the disc lacks
  or whose `.bik` does not open (`bink_hle::FirstOf`).
- A transcode is current when the manifest has an entry for its disc path whose
  source size matches the disc file and whose output passes `movies::locate`
  (regular file, recorded size, output hash or install stamp). Source
  hashes are not recomputed at boot (that is `h2 movies`' and the
  installer's job); the size is the cheap tell for another disc.
  Transcodes that are not current are left out of the source
  (`TranscodedSource::only`).
- Nothing is installed or transcoded at boot. Film sessions use the
  recorded hook plan; the movies play from the disc as in any run.
- A lockstep run (`H2_LOCKSTEP`, `H2_INPUT_RECORD`, `H2_INPUT_REPLAY`) is
  forced to skip (`movies: skip (off: lockstep)`): movie pacing follows the
  wall clock, which a schedule comparison must not see.
- With `Auto`, a direct-to-level boot (`h2 play --level`, `H2_LEVEL`) and a
  headless run (no window: `h2 run`, `h2 serve`, benchmarks) skip, with the
  reason in the log line: nothing there wants the intro, and a benchmark
  should not spend its first presents on it. `--movies DIR` plays them
  there; lockstep still skips.
- The `.bik` decoder runs on every host. Transcodes need a platform
  decoder (`bink_hle::platform_decoder()`: AVFoundation on macOS only);
  elsewhere a disc without its movies skips with `no movie decoder on this
  platform`.
- The browser's runtime (`crates/apps/web-runtime/src/services.rs`,
  `install_movies`) calls `movies_glue::install_from_disc` with the disc
  files its kernel's VFS serves: each is a `vfs::FileSource::Stream`, read
  through the page's shared disc reader, so the `.bik` streams from the
  visitor's `File` a packet at a time, through the reader's block cache
  ([web-content.md](../../apps/web-runtime/web-content.md#the-disc-and-the-host-readers)). Sound goes to the DirectSound
  mixer, the picture to the native renderer's overlay
  (`movie_display_glue`, in a `draw` build). In playback `install_plan` adds
  the attract guard it returns to the page's feature plan. It has no
  transcodes; a disc
  without the movies skips (`movies: skip (none on the disc)`). Pacing
  reads `timeline::host_clock`, the page's `performance.now()` there.
- Register after the generated handlers; overrides replace the generated
  original at that entry address, and nothing else is changed.
- Entry addresses must be function starts in the lifted output. The ten Bink API
  entries and `0x156090` were checked against the analyzer's function-start
  list.

### Decoders

`MovieSource` resolves names, `MovieDecoder` opens a container, and
`MovieStream` provides metadata, zero-based BGRA frames and the optional
sound track.

**The disc's `.bik` (`src/bik.rs`, feature `playback`).** `BikSource`
maps each movie name to a `BikOpener`, a function that opens a fresh
`Read + Seek` over the file (`Region` gives one over part of a host file).
`BikStream` decodes with the `infinitier_bik_decoder` crate (version 0.1:
Bink 1 `BIKb`, `f`, `g`, `h`, `i` and `k`; pure Rust, no unsafe code). Its
licence is GPL-3.0-or-later, as is that of its `infinitier_datasource`
dependency: a binary that links `bink-hle` with `playback` is
GPL-3.0-or-later as distributed, while this repository's own source keeps
its licence (`crates/platform/bink-hle/Cargo.toml`,
[THIRD_PARTIES.md](../../../THIRD_PARTIES.md)). The disc's movies are `BIKi`,
640x480 at 2997/100 fps, with one 44.1 kHz stereo track; `intro_60` has
556 frames and `attract_60` 3588.

- Open reads the header and frame index only (`parse_header`). Each
  picture reads its frame's packet at its index offset, skips the sound
  blocks (one `u32` length and its bytes per track) and decodes the video
  (`VideoDecoder::decode_frame`). Nothing holds more than one packet, so
  playback starts as soon as the first frame decodes and memory does not
  grow with the movie: the test reads 159 KB of the 13 MB intro for its
  first 31 frames and a second of sound.
- Frames depend on the ones before. A request decodes forward from where
  the decoder is, or from the last key frame at or before it when that is
  further on (frames dropped to keep time) or the request is earlier (a
  rewind or a loop: a fresh decoder from that key frame). Only the frame
  asked for is converted: BT.601 to BGRA, video range for `BIKb` to
  `BIKi`, full range for `BIKk` (FFmpeg's `bink.c`), each chroma sample
  over a 2x2 block. A failed decode leaves the buffer as it was and starts
  over from a key frame next time.
- The sound reads its own reader: each frame's first track block, decoded
  by `AudioDecoder::decode_packet` to interleaved 16-bit PCM and handed out
  in whatever packet sizes the player asks for, so it runs ahead of the
  picture without either seeking the other's file position.
  `rewind_audio` starts it over with a fresh decoder. A track the decoder
  cannot read leaves the movie silent.
- An open that fails (no file, a short or foreign header such as Bink 2's
  `KB2`) is `MovieOpenError::Decoder`; `FirstOf` then tries the next
  source.

**Transcodes (feature `transcode`, native only).** The macOS `AvFoundationDecoder` uses
`AVAssetReaderTrackOutput`, with system H.264/HEVC decoders and
`kCVPixelFormatType_32BGRA`. It counts compressed samples to avoid
duration-rounding errors, gets the rational timebase from track/sample
metadata, reads sequentially, and recreates the reader for backward requests
(including loops). It rejects unsupported dimensions and unknown timing.

Only one picture is copied at a time, accounting for native row padding.
Failed and out-of-range requests leave the destination buffer untouched.
The sound track is read on a second reader (so video rewinds leave it
alone) as interleaved 16-bit stereo at the track's own rate; Core Audio
decodes the AAC. A movie whose track cannot be read plays silent.
`try_open` exposes diagnostics; the trait's `open` returns `None` on failure.

The Objective-C bridge uses ARC and per-call autorelease pools; its retained
readers have one Rust owner and are released on drop. Other targets can
inject their own `MovieDecoder`. `SyntheticDecoder` (optionally with a
synthetic sound track as long as the video) needs no codecs.
See Apple's [track output documentation](https://developer.apple.com/documentation/avfoundation/avassetreadertrackoutput)
and [sample output contract](https://developer.apple.com/documentation/avfoundation/avassetreaderoutput/copynextsamplebuffer%28%29).

## Tests

`cargo test -p bink-hle` includes synthetic-state tests, a loader-backed test,
the `.bik` tests, and macOS AVFoundation tests using media generated at
test time by ffmpeg. The latter are ignored when ffmpeg is absent at build
time; they need access to macOS's media decoder service. No runtime
overrides are registered in the AVFoundation tests.

`tests/bik.rs` builds Bink headers in memory: one opens with its size,
rate and track and reads no frame; truncated, Bink 2 and unopenable files
are refused as decoder errors; `FirstOf` takes the disc's movie before a
transcode. `retail_movies_decode_from_the_disc_a_frame_at_a_time` reads
`intro_60.bik` and `attract_60.bik` in place from the retail disc
(`H2_ISO`, `H2_DISC`, or `disc/halo2.iso` above the crate; it passes with
a note when there is none): 640x480, 2997/100 fps, over 300 frames and a
44.1 kHz stereo track; frames 0 to 30 decode and move, opaque; a second of
sound comes out and is not silence; under a quarter of the file is read;
frame 300 decodes after a jump; a rewind gives frame 0 and the sound's
start again; and `BinkHle::prepare` opens the attract movie through a disc
region. The unit tests in `src/bik.rs` cover the region reader, the sound
blocks before the video, and the colour conversion's black, white and red.
`movies_glue`'s tests cover the log line, the disc before transcodes, and
skip for `--no-movies`, lockstep and a disc without movies; the web
runtime's (`services`) cover a movie read through the shared disc reader.

The guest-state tests (`tests/synthetic.rs`) cover skip state and stack
cleanup, skip with unmapped state and a null path, fall-through to NULL when
the source declines or the manifest is missing, a full
open/decode/copy/next/close cycle including NextFrame-before-Copy ordering
and pacing, loop wrap (`[0,1,2,0]`), clipping and red/blue swap,
handle-table limits and reuse, setup calls popping their arguments,
restoring a displaced override, arena never adopting existing memory, and
independently written address pins. On top of those, with the synthetic
decoder and a Rust model of the wrapper's calls (start blit, Wait, decode
and blit, the service's `FrameNum == Frames` and skip button, close):

- `mode_is_picked_from_what_is_installed`: off, none installed, current,
  no decoder, stale, and partly stale (only the current movie opens);
- `frames_reach_the_locked_texture_and_mark_its_pages_written`: rows land
  at the lock's pitch in a contiguous-window texture, padding untouched, and
  the runtime's write watch reports the page D3D re-uploads;
- `the_wrapper_sees_the_end_of_the_movie_and_closes_cleanly`: every picture
  once, in order, the end seen through `FrameNum == Frames`, the voice
  removed from the mixer, and the next movie starting clean;
- `a_skip_mid_movie_closes_cleanly`: the voice is gone and the mixer silent
  at once, late calls on the old handle do nothing, and the handle is reused
  from frame 1 and the start of the sound;
- `sound_plays_at_the_movie_rate_through_the_mixer`: 1 s of 48 kHz mixer
  output consumes 44100 (less one 10 ms packet) frames of the 44.1 kHz
  track without starving, the output is the track, the video is at the same
  second, and NextFrame catches up;
- `a_spin_on_bink_wait_ends_on_the_wall_clock_with_the_sound_frozen`: with
  the mixer never rendering, every spin on `BinkWait` ends within one frame
  of wall time and every picture is shown;
- `bink_wait_call_cost` and `decode_and_blit_cost_per_frame` (640x480 and
  1280x720 into a contiguous-window texture with the write watch on) print
  the per-call and per-frame costs; the latter asserts one dirty range of
  the picture's size and a copy under 20 ms.

`tests/avfoundation.rs` also reads a generated movie's AAC track
(`generated_sound_track_reads_as_stereo_pcm_and_rewinds`): 44.1 kHz stereo,
the right length, a tone, unaffected by video reads, and rewindable;
`real_decoder_cost_per_frame_at_640x480` times in-order decoding (under
15 ms a frame) and a repeat of the last picture (a copy, not a rewind).
`movies::status` has its own tests for none, current, partial and stale
installs and extracted-disc listing, `game::movies_glue` for off and none
and for level boots and headless runs skipping unless a directory is named, and
`kernel` for `MmQueryStatistics`.

`tests/loader_arena.rs` builds a tiny XBE, loads it with the runtime's
loader, and checks the arena stays out of the loader's stack with sentinels
in place.

`tests/xbe_pins.rs` is `#[ignore]`d. It checks the constants against the real
retail image (ten Bink entries are called from the wrapper, `BIKi` inside
BinkOpen, the four `MovieStart` call sites, the `ST_*` state words in
`IsPlaying` and the service function):
`H2_XBE=/path/to/default.xbe cargo test -p bink-hle --test xbe_pins -- --ignored`.

## Not verified

Everything above is tested against synthetic guest state. A run of the full
lifted game is needed to show:

1. The wrapper's allocation (`0x12d2f0`, 4 or 20 MiB from the game's cache)
   succeeding at the intro, main menu idle and credits.
2. Sound level and latency: the movie voice plays at full volume with no
   mix bins (the game's `BinkSetMixBinVolumes` is ignored), and picture and
   sound both start at `BinkOpen` and run on their own clocks (wall and
   mixer). The spin and decode charges keep logical time with the wall
   while a movie plays; guest work outside them still runs at 1 ns an
   access, so a slow host drops frames to keep the picture on time while
   the sound lags.
3. Credits (`0x2ab8c0`) show `0x1564e0`'s remaining time on screen; in
   playback mode it works from the HBINK.
4. The `.bik` decoder's frame time in a release build of the game, and in
   the browser's module, against the 33 ms a frame the movies need; and
   the browser's movie picture on its canvas.
