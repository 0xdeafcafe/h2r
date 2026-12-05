# Load time, CPU and waits, 2026-12-05

Where a level boot's time goes, from launch to gameplay, and what the
game thread waits on while playing. Evidence for
[cache-slots.md](../cache-slots.md), "Copy speed on the loading screen".

## Runs

Five lab jobs on `lab-mac` (M3 Pro, Metal, 2560x1662 window, clang tier,
`H2_OPT=2`), all `--level 05a_deltaapproach`, normal difficulty, no
`--fresh-data`. 0065 to 0067 are `h2 lab bench` runs (600-tick capture at
map tick about 5100, 30 fps cap).

| Job | Commit | Kind |
|---|---|---|
| 0061 | f0a1e06cd | `run`, frames |
| 0062 | eacce383c | `run`, frames |
| 0065 | d451bb5f1 | `bench` |
| 0066 | 0ef7ec0a1 | `bench` |
| 0067 | 93642ebac | `bench` |

No lab run of Lockout or a Halo 1 level has frame stats yet (job 0001,
Lockout, kept its build log only; 0059, Blood Gulch, found no converted
level). Their rows are open below. This note's lane could not start a
game: lanes may not run `h2 lab` or `h2 run`, and the owner was playing
on the driving Mac.

```sh
python3 scripts/load-phases.py <run dir>...   # the load table below
```

The phases come from `frames.csv` (`native_ui_loading_frames` marks the
loading widget's frames) and `level_boot`'s "loaded at present N". Times
are on the frame-stats clock, which starts at the process's first
frame-stats use, after the module loads ("registered 15488 entries ...
in 1.9s" in `run.log` comes before it).

## Menu to gameplay: 05a

```text
menu ready   widget opens   map copies into its slot          activation   gameplay
  3.7 s  -->  2.2 s stall -> 31.5 s, 1,889 frames, 814 MB  ->  2.3 s    -->
```

| Job | Menu ready | Open | Copy | Copy frames | Copied | Activate | Menu to gameplay |
|---|---|---|---|---|---|---|---|
| 0061 | 3.96 s | 2.27 s | 32.45 s | 1,889 | 814 MB | 2.51 s | 37.2 s |
| 0062 | 4.15 s | 2.13 s | 31.60 s | 1,889 | 814 MB | 2.32 s | 36.1 s |
| 0065 | 3.80 s | 2.17 s | 31.50 s | 1,889 | 814 MB | 2.23 s | 35.9 s |
| 0066 | 3.55 s | 2.04 s | 31.50 s | 1,889 | 814 MB | 2.25 s | 35.8 s |
| 0067 | 3.73 s | 2.22 s | 31.50 s | 1,889 | 814 MB | 2.29 s | 36.0 s |

- **Copy.** Every second widget frame reads exactly 1 MiB (frames 1000
  to 1010 of 0067: 1,048,576 bytes, then 0, in turn). The frames are
  paced at 60 Hz: 6.1 ms CPU and 10.6 ms pacer sleep each. A read frame
  costs about 9.5 ms CPU, a write frame about 3 ms. This is the main
  loop's copy (`0x12b56c`, returning to `0x12b571`), not the
  loading-screen loop's that `map-copy` already boosted: the widget is a
  main-menu screen, and the main loop steps the copy once a frame.
  `0x2141f0` has three direct callers in the XBE: `0x12b56c`, `0x1639bd`
  (the loading-screen loop) and `0x213fc0` (the flush loop).
- **Open.** One frame of 2.0 to 2.3 s, 18 KB read. `run.log` shows, in
  it, `packages: <map> is served without its packages` for 25 maps in
  name order, campaign and multiplayer: a listing of `maps` makes
  `RewriteBackend` rewrite every map to give its size
  (`crates/runtime/vfs/src/rewrite.rs`, `read_directory`), and each
  rewrite hashes the whole map (`PackageRewrite::base_id`, SHA-256) and
  then fails on lab-mac's `ui` and `pogo` packages (Git LFS pointers).
- **Activate.** One frame of 2.2 to 2.5 s: `map_load::finish` waits for
  the native sets. Worker time in that frame (0067): objects 1.81 s,
  pipelines 0.71 s, lights 0.32 s, layers 0.19 s, world 0.17 s. The
  objects set loads one definition at a time on one worker
  (`native_objects_glue::load_objects`).

## Launch to menu: 05a boot

| Job | First present | Menu ready (widget opens) |
|---|---|---|
| 0061 | 1.07 s | 3.96 s |
| 0065 | 1.22 s | 3.80 s |
| 0067 | 1.12 s | 3.73 s |

The first frame takes 0.8 to 1.0 s (0.55 to 0.77 s of file I/O); the
main menu's sets load in one 1.2 to 1.3 s frame (objects 0.50 s,
pipelines 0.14 s, world 0.12 s of worker time). Process start to the
first frame-stats use is not measured; the module's registration alone
logs 1.9 s.

## Gameplay: 05a, 30 fps cap

`capture` (600 ticks) and `profile.counters` (150 frames), map tick
about 5100.

| Job | fps | Frame p50 / p95 | `cpu` phase p50 / p95 | Pace mean | Sim frame | Frame wait | Sim tick |
|---|---|---|---|---|---|---|---|
| 0065 | 29.6 | 30.7 / 52.7 ms | 24.0 / 30.3 ms | 9.1 ms | 29.4 ms | 18.2 ms | 5.9 ms |
| 0066 | 29.4 | 32.0 / 52.7 ms | 24.0 / 32.0 ms | 8.8 ms | 29.5 ms | 18.1 ms | 6.1 ms |
| 0067 | 29.8 | 30.2 / 51.9 ms | 26.1 / 32.4 ms | 7.1 ms | 29.4 ms | 17.4 ms | 6.5 ms |

The frame wait is the engine's own (`0x12b2e0`, overridden by
`render_bridge::frame_wait`): it yields until the 60 Hz vblank count
arrives, which is retail's 30 Hz pacing. The kernel advances to the next
deadline and the pacer sleeps in it, so of its 17 to 18 ms, 7 to 9 ms is
the pacer's sleep; the other 9 to 10 ms is other guest threads' slices
and the yields, counted as `cpu`. Process CPU (`host.metrics`) is not in
the bench's artifacts.

## Ranked

Round 1's ranking; round 2's is under [Round 2](#round-2-launch-to-menu-and-the-copy-at-disk-speed).

| # | Cost | Size (05a, lab-mac) | State |
|---|---|---|---|
| 1 | The menu's copy at 1 MiB every two frames | 31.5 s of 36 s menu to gameplay | `map-copy.menu`: 36.6 s to 22.7 s, the copy still 17.8 s; round 2: `map-copy.direct`, `map-copy.keep` |
| 2 | Opening the widget rewrites and hashes all 25 maps | 2.0 to 2.3 s, once a process | Round 2: base hashes kept by identity |
| 3 | Activation waits for the objects set, loaded serially | 2.2 to 2.5 s (objects 1.8 s) | Open: load definitions on several workers |
| 4 | Gameplay frame wait: 9 to 10 ms a frame of other threads' slices and yields | up to a third of the 29 ms sim frame | Open: `host.metrics` CPU % and a `profile.sample` of the wait, to tell needed guest work from polling |
| 5 | Launch to menu | 3.7 s after the frame clock starts, plus module load (1.9 s registration) | Round 2: timed from `main` (`launch:`); N: kept |
| 6 | Lockout and a Halo 1 level | not measured | Open: runs below |

## The fix: the menu's copy

`map-copy.menu` (`crates/extensions/game-core/src/map_copy.rs`, on by
default): while the main menu is the active game
(`level_boot::active_mode` is 3), the main loop's call to the copy
machine runs up to 16 steps and hands back after `MENU_FRAME_LIMIT`
(16 ms), as the loading-screen loop's does within 60 ms. The machine sees
the same calls in the same order with the same job results; only fewer
menu frames pass. In a campaign or multiplayer game the call is as the
game makes it. Test: `map_copy::tests::a_boosted_menu_copy_makes_the_same_steps_and_bytes_in_fewer_frames`.

Measured on lab-mac at b649632ae9 (05a, `H2_OPT=2`, jobs 0068 and
0069; `scripts/load-phases.py`). The estimate (about 6 s of copy) does
not hold: a boosted frame copies about 1.5 MB, not three chunks, and
takes 22 ms, so the copy is held by the per-frame budget and the frame
it runs in, not by the bytes.

Measured by the coordinator's lab runs after `419166feb4`: menu to
gameplay 36.6 s to 22.7 s. The copy still took 17.8 s, at 22 ms and
about 1.5 MB a frame: the 16 ms limit holds one or two chunks, each
waiting on the guest's job worker, which moves its chunk a piece a
worker slice. The frames and the worker hold the copy, not the bytes.

| Arm | Menu to gameplay | Copy | Copy frames | Copy pace |
|---|---|---|---|---|
| before (`H2_FEATURES=-map-copy.menu`, 0068) | 36.56 s | 31.53 s | 1889 | 10.7 ms/frame (2 frames a step) |
| after (0069) | 22.70 s | 17.78 s | 552 | 22.0 ms/frame |

```sh
h2 lab bench --name "load: menu copy off" --host lab-mac --branch master \
  --level 05a_deltaapproach --build-env H2_OPT=2 --env H2_FEATURES=-map-copy.menu --to "$out"
h2 lab bench --name "load: menu copy on" --host lab-mac --branch master \
  --level 05a_deltaapproach --build-env H2_OPT=2 --to "$out"
python3 scripts/load-phases.py "$out"/<id>...
```

Lockout: the same two `bench` lines with `--level lockout`. A Halo 1
level needs its conversion on the host first: job 0059 stopped at
`no level "h1_bloodgulch"` with 55 maps not converted (`h2 package
prepare` on lab-mac), then `--level h1_bloodgulch`.

## Round 2: launch to menu, and the copy at disk speed

Targets: 05a menu to gameplay in 5 s (22.7 s after round 1), and a
launch that goes straight to the menu with no loading % screen.

What the launch's loading screen waits on: the main menu's map copying
into slot 2 through the loading-screen loop. N: (Partition4, cache slots
2 to 5) is formatted on every boot by `XMountCacheDrive`
(`VfsStorage::mount_cache`). Z: (slots 0 and 1) is not formatted, but
on lab-mac its slots are copied again on every launch too ([Why](#why-four-copies-a-launch-two-without-the-host-and-a-fixed-tail)).

| Change | Code | What it buys toward 5 s |
|---|---|---|
| The host copies a slot's payload (`map-copy.direct`) | `game-core/src/map_copy_direct.rs` | The copy machine's state-11 payload (every chunk but the last) moves at disk speed in the first call; the game then runs the last chunk's job, check and finish itself, so it sees the same calls, order, checksum and results. 814 MB at about 1 GB/s: 17.8 s to under 1 s on a first play |
| N: kept across launches (`map-copy.keep`) | `vfs` `format_cache_device`, `HostBackend::format_keeping`, kernel `note_slot_source` | A slot whose source file is unchanged (same identity: path, size, mtime, inode) is kept through the format, so boot finds it already copied: no launch loading screen, and a level played before has no copy at all |
| Base hashes kept by identity | `workspace/src/rewrite.rs` `base_id`, `<cache>/base-ids` | The widget's first frame no longer reads and hashes 25 maps: 2.0 s to the rewrite's own work |
| Launch timed from `main` | `timeline/src/launch.rs`, `load.timeline`'s `boot` load (`launch_ms`, `launch_steps`) | Measures what is left; the `launch:` log line and `load-phases.py` name each step |
| Rebuild reasons logged | `firefight_kits.rs`, `maps.rs` `why_built` | Tells why kits or the map stage rebuild on a launch, the next item to cache |

The estimate these were made with (05a menu to gameplay 3.5 s on a first
play, 2.5 s on a second) took the copy as the widget's only wait and
05a as 814 MB; neither holds ([Why](#why-four-copies-a-launch-two-without-the-host-and-a-fixed-tail)).

`copy_mb` in `load-phases.py` counts the game's frame reads only; the
host copy's reads are not in `frames.csv`, so with `map-copy.direct` on
it reads near 0 MB.

| Arm | Launch to first tick | Open | Copy | Activate | Menu to gameplay |
|---|---|---|---|---|---|
| off (`H2_FEATURES=-map-copy.direct,-map-copy.keep`, 0072) | 11.55 s | 2.19 s | 23.71 s (814 MB, 526 frames) | 2.23 s | 28.14 s |
| on, first launch (0073) | 4.98 s | 0.41 s | 13.24 s (202 MB, 572 frames) | 2.03 s | 15.69 s |
| on, second launch (0074) | 4.58 s | 0.41 s | 13.97 s (199 MB, 561 frames) | 2.02 s | 16.40 s |

Measured on lab-mac at 5ebd8b6f74 (05a, `H2_OPT=2`). Launch to first
tick fell by 7 s (module registration 1.91 s to 0.01 s, map stage
1.19 s to 0.03 s, store levels 0.95 s to 0.18 s). The copy did not
fall as expected: with `map-copy.direct` on, about 200 MB still moves
through the game's frames, and the second launch copies as much as the
first, so `map-copy.keep` kept nothing 05a needs. The 5 s target is not
met.

### Why: four copies a launch, two without the host, and a fixed tail

Each copy's reads in `frames.csv` are whole MiB, starting after a
2,048-byte header read and ending with the payload's remainder, which
names the map (`h2 ls` sizes, less the 0x800 header):

| Copy | Slot | Ends with | When (0073) | 0072 | 0073 / 0074 |
|---|---|---|---|---|---|
| `mainmenu` (59.7 MB) | 2 | 947,712 | launch, frames 3 to 17 | in frames | in frames |
| `shared` (183.4 MB) | 0 | 916,480 | menu, frames 18 to 74 | in frames | in frames |
| `single_player_shared` (429.0 MB) | 1 | 147,456 | widget, frames 78 to 85 | in frames | host |
| `05a_deltaapproach` (195.0 MB) | 4 or 5 | 1,045,504 | widget, frames 88 to 93 | in frames | host |

So the 814 MB of round 1 and 0072 are four maps, and all four copy on
every launch, in every arm.

- **The host skips the main menu and `shared`.** `0x55bf24` is the
  copy's priority (`0x213d20`'s argument, raised in place at
  `0x213db6`), not a map type, and it indexes seven-entry tables
  (`0x448fd4`; chunk sizes at `0x448ff0`: 256 KiB for 0, 1 MiB for 1 to
  6). `map_copy_direct::payload` took 0 to 4 only, so the two copies at
  higher priorities ran in the game's jobs at 3 to 6 MiB a frame:
  237 MiB, the ~200 MB `copy_mb` counts (part of `shared` lands before
  the widget opens) and the launch loading screen's 1.7 s. The other two
  took about 1 s together.
- **The kept slots are deleted at boot.** `vfs: N: kept cache002.map,
  cache004.map, cache005.map` prints in 0073 and 0074, and all three are
  copied again. The boot's slot pass (`0x213970`) deletes every slot
  above the first slot file whose size is not its capacity. A campaign
  boot never fills slot 3, so the format removes `cache003.map`, the pass
  finds it at size 0, and deletes slots 4 and 5. Slots 0 to 2 are copied
  again too, so a slot below 2 is also deleted, or every slot is (the
  preferences check `0x2136c0` deletes `cache000` to `cache005` when
  `z:\preferences.dat` does not load); run.log does not say which.
- **The widget's tail is retail's music fade.** The widget ends 8.5 s
  after the last copy in 0073 and 0074 (499 and 495 frames with no
  reads) and 5.3 s after it in 0072. Its progress (`0x2c52e7`,
  `loading_progress::update`) is 0.3 of the menu music fade plus 0.7 of
  the copy, each step capped at elapsed time over the scenario's `wigl`
  music fade length (`+0x1c0`), and the campaign starts at 1. The fade
  starts when the map is ready, or during a copy once the estimated time
  left is within the fade length (0072's long copy). So from the widget's
  open to gameplay takes at least that length (about 8.5 s here) plus
  activation, however fast the copy: 5 s cannot be met while the widget
  paces as retail's does.

The fixes, on the branch after 7629e79152:

| Fix | Code | Test |
|---|---|---|
| The host copies at every priority 0 to 6 | `map_copy_direct::addr::TYPES`, `payload` | `map_copy_direct::tests::the_host_copies_at_every_priority` |
| A payload that starts inside a boosted call is recorded before the host's first chunk | `map_copy_direct::advance` (`note_start`) | the host-copy tests |
| Slot files below a kept slot stay, at their size, header zeroed | `vfs::Vfs::format_cache_device`, `blank_slots` | `vfs` `tests/storage.rs` `the_cache_format_keeps_unchanged_slots_and_empties_the_slots_below` |
| A slot the title deletes loses its record and is named | `Vfs::close` (`slot_removed`) | the same test |
| One `map_copy` line a slot copy (`direct` or `in-frame`, MB, ms) and one a slot at boot (`kept` or `empty`) | `map_copy_direct::{note_start, idle, census}` | none: log lines |

What the next run shows: `slot N: kept ...` or `empty at boot` for each
slot, then `vfs: the title deleted ...` for each slot the boot throws
away, which names the deletion that sends slots 0 to 2 back to the copy.

Expected next (`on`, both launches, until that deletion is fixed): every
copy `direct`; `copy_mb` near 0; the launch's `mainmenu` copy a few
loading frames instead of 1.7 s; the copy over about 1 s after the open;
menu to gameplay about 11 to 12 s (open 0.4 s, the fade's 8.5 s
from the copy's end or less, activation 2.0 s). With the slots kept, no
copy at all, and menu to gameplay about 11 s: the music fade.

The runs:

```sh
out=$TMPDIR/load-r2
h2 lab bench --name "load r2: off" --host lab-mac --branch master \
  --level 05a_deltaapproach --build-env H2_OPT=2 \
  --env H2_FEATURES=-map-copy.direct,-map-copy.keep --to "$out"
h2 lab bench --name "load r2: on, first" --host lab-mac --branch master \
  --level 05a_deltaapproach --build-env H2_OPT=2 --to "$out"
h2 lab bench --name "load r2: on, second" --host lab-mac --branch master \
  --level 05a_deltaapproach --build-env H2_OPT=2 --to "$out"
python3 scripts/load-phases.py "$out"/<id>...
```

### Remaining, ranked

| # | Cost | Next step |
|---|---|---|
| 0a | The widget's music fade, about 8.5 s from the map ready | Owner chose a short fade (1a): `load.fast-fade`, [Round 5](#round-5-the-menu-music-fade) |
| 0b | Slots 0 to 2 copied again each launch (mainmenu 1.7 s at launch, `shared` in the menu) | Read the next run's `slot N: ... at boot` and `vfs: the title deleted` lines |
| 1 | Activation's objects set, one definition at a time (1.8 s) | Load definitions on several workers; `preload_model` shares `&mut Opened`, the lit set and the H1 state, so split the read and decode from the shared insert |
| 2 | Module registration (1.9 to 3.7 s) | dlopen, two ABI probe passes an entry, the pcmap scans and the host-fault fixup sort; keep the probe results by module identity |
| 3 | The map stage reads and hashes the Lockout base before its held check | Check the receipt first |
| 4 | Firefight kits rebuilding on launch | Read the logged reason; the stamps look stable, so a changed data dir or `--fresh-data` is likely |
| 5 | The map list install has no receipt | Add one keyed by the package set's identity |
| 6 | Campaign cards reparse mainmenu and encode a PNG every launch | Keep the PNG by the map's identity |
| 7 | The game variants store opens twice; the memory recorder recovers a stream after an unclean exit | Share one open; off the critical path |

## Round 3: why every boot deletes the slots

Lab at master 1c7d34c624 on lab-mac (05a, `H2_OPT=2`, `h2 lab bench`),
the same data directory for both:

| Job | Launch | Open | Widget (`copy_s`) | `copy_mb` | Activate | Menu to gameplay |
|---|---|---|---|---|---|---|
| 0075 (first) | 6.65 s | 0.42 s | 12.62 s, 690 frames | 25.3 MB | 2.07 s | 15.11 s |
| 0076 (second) | 3.83 s | 0.41 s | 12.21 s, 688 frames | 21.9 MB | 2.16 s | 14.78 s |

Both launches print, in order:

```text
vfs: N: kept cache002.map, cache004.map, cache005.map across its format (sources unchanged)
vfs: the title deleted ...Partition5\cache000.map (shared), ...cache001.map (single_player_shared),
     ...Partition4\cache002.map (mainmenu), cache004.map (05a), cache005.map (05b)
map_copy: slot 0..5: empty at boot
map_copy: slot 2: direct, 59.7 MB in 1858 ms (56.6 MB by the host, 3.0 MB in the game's frames)
map_copy: slot 0: direct, 183.4 MB in 89 ms;  slot 1: direct, 429.0 MB in 232 ms
map_copy: slot 4: direct, 195.0 MB in 142 ms
map_copy: slot 5: in-frame, 213.9 MB in 54699 ms (0.0 MB by the host)
```

**The deletion is the preferences check, every boot.** Slot 0 itself is
deleted, on Z:, which is never formatted, and slot 0 goes first: the boot's
slot pass (`0x213970`) deletes only the slots above a wrong-sized file, so
this is `0x2138f0(0, 6)`, called from `0x21371f` or `0x213743` in the
cache services (`0x2136c0`, called at `0x1204f` right after the
preferences load at `0x12045`). Those calls run when the language at
`0x510838` or the build at `0x510a08` differs from the running one, which
is what the defaults (`0x121220`: -1 and 0) give when
`z:\preferences.dat` does not load.

The file is there and written (a player's data directory holds a 0x1fc-byte
file with version 8, language 0 and build `0x2651`), so the load refuses
it. `0x121350` reads 0x1fc bytes, then needs the count, the version word
and the signature to match (`0x1214b0` to `0x1214eb`).

The signature is `XCalculateSignatureBegin(1)` (`0x2d6765`, non-roamable), `Update` over the
0x1e8 bytes, and `0x213380` (`XCalculateSignatureEnd`, `0x2d67c7`). For
flag 1 the end (`0x2d6627`) runs the HMAC with `XboxSignatureKey`, then
`0x2d6532`, which reads `XboxHDKey` (import `0x4115e8`, ordinal 323). Ours
is all zero (`kernel::crypto::XBOX_HD_KEY`), and for a zero key
`0x2d6532` asks `XQueryValue(XC_MAX_ALL)` (`0x2d6f62`, `push 0FFFFh`)
for the whole EEPROM into `ebp-0x108` and keys the second HMAC with the
16 bytes at `ebp-0xd2` (EEPROM 0x36), without checking the result.

The kernel answered `XC_MAX_ALL` with `OBJECT_NAME_NOT_FOUND` and wrote
nothing, so the key was stack garbage: different in the main loop's save
(`0x121120`) and the next boot's load. The player's file bears it out: its
signature matches neither `HMAC(0, data)` nor
`HMAC(0, HMAC(0, data))`. Every boot fell back to the defaults and deleted
the six slots.

**Fix.** The kernel answers `XC_MAX_ALL` with this console's EEPROM image
(`kernel::console::ConsoleConfig::eeprom`: the configured settings in the
xboxdevwiki layout, serial number and MAC zero), so the key at 0x36 is
zero, the same as `XboxHDKey`, and the signature is
`HMAC(0, HMAC(0, data))` at every call. The file then loads, the check
passes, Z: keeps slots 0 and 1, and N: keeps what `map-copy.keep` kept.
Tests: kernel `tests/xapi.rs`
`xc_max_all_is_the_configured_eeprom_image`,
`eeprom_checksums_fold_the_carry`.

**Slot 2's 1858 ms is the log, not the copy.** The line ended at the
machine's next idle call. The main menu's copy runs in the launch's
loading frames 4 and 5 of 0075 (2.0 MB and 0.9 MB of game reads, the 3.0 MB
the line names); the next idle call is the main loop's first, after
frame 6 (the menu's 1.34 s load) and frame 7 (0.42 s). 1858 ms is 1.19 s
to 3.08 s on the frame clock. The line now ends at the first call that
finds the machine past the payload (`map_copy_direct::observe`).
Test: `map_copy_direct::tests::a_copys_time_ends_at_the_first_call_past_its_payload`.

**Slot 5 is 05b, copied behind 05a's gameplay.** A game's main-loop call
was never boosted (`MainLoop::Paced`), and the host copy ran only inside
boosted calls, so the game's jobs moved all 213.9 MB at 1 MiB every two
frames: 54.7 s. With `map-copy.direct`, a game's call at state 11 now
gets the host copy before its one step, within `GAME_FRAME_LIMIT` (2 ms,
at least one chunk) a frame (`map_copy::paced_direct`); the steps stay one
a frame. Test:
`map_copy_direct::tests::a_games_paced_copy_gets_the_host_chunks_and_ends_as_retail`.

The menu music fade's pacing is unchanged here; [Round 5](#round-5-the-menu-music-fade) shortens it.

Measured on lab-mac at f814f98936 (05a, `H2_OPT=2`, the same data
directory, jobs 0079 to 0081; `scripts/load-phases.py`):

| Run | Launch to first tick | First present | Copy window (frame reads) | Activate | Menu to gameplay |
|---|---|---|---|---|---|
| first after the fix (0079) | 6.95 s | 1.11 s | 12.66 s (22.3 MB) | 2.07 s | 15.16 s |
| second (0080) | 3.32 s | 2.08 s, the menu | 5.85 s (6.6 MB) | 2.12 s | 8.45 s |
| third (0081) | 2.36 s | 1.34 s, the menu | 6.04 s (6.6 MB) | 2.01 s | 8.43 s |

0079 still deletes the six slots (the old signature) and copies them, each
by the host: `slot 2` 96 ms, `slot 0` 53 ms, `slot 1` 89 ms, `slot 4`
101 ms, `slot 5` (05b, behind gameplay) 2656 ms. From 0080 on there is no
`vfs: the title deleted` line, slots 0, 1, 2, 4 and 5 are `kept ... ready
at boot, no copy`, and the first present is the menu itself
(`first_present_s` equals `menu_end_s`): no launch loading screen. The
copy window that remains (about 6 s) is the widget's music-fade pacing,
with no copy in it.

```sh
out=$TMPDIR/load-r4
for n in first second third; do
  h2 lab bench --name "load r4: $n" --host lab-mac --branch master \
    --level 05a_deltaapproach --build-env H2_OPT=2 --to "$out"
done
python3 scripts/load-phases.py "$out"/*
```

## Round 5: the menu music fade

Owner decision (1a): the level starts as soon as it is loaded, and the
menu music fades out fast rather than pacing the widget. Target: 05a menu
to gameplay about 2.5 to 3 s.

**What paces it.** One length, `wigl +0x1c0` (`0x235ca9`), 5,500 ms in
`mainmenu.map`'s `ui\ui_shared_globals`. Four readers pace the widget: the
progress step limit (`0x2c530c`), the music's 30% share (`0x235ce6`, from
`0x2c53e1`), the copy-time fade start (`0x235c8e`) and the fade-complete
check the campaign start waits on (`0x235cbf` through `0x14a217`, from
`0x2c54f8`).

The audio is separate: the controller's stop (`0x235b82`,
`0x18a5e0`) reaches `0x21a250` as a mode-2 call with fade 0 (`0x18aa0a`'s
`push 0`), so the loop plays its track's fade-out, 5 s for
`sound\ui\main_menu_music\main_menu_music` (track `+0x10`). Retail's
5.5 s wait covers that 5 s fade; a shorter wait alone would cut the music
at the map switch. The table is in
[the menu music fade](../../rewrites/native-render/ui/native-menus-overlay.md#the-menu-music-fade).

**Change.** `load.fast-fade`, on by default: those four readers take the
shorter of the scenario's length and 500 ms (`loading_progress::paced`),
the fade-complete check runs in Rust at that length, and the music loop's
stop fades over 500 ms (`Table::hasten_stop`, armed each widget frame the
callback asks for the stop). The attract lead (`0x2239e9`) and the
controller's 6 s change guard (`0x235b9c`) stay retail's.
`H2_FEATURES=-load.fast-fade` is retail's pacing.

Tests: render-bridge `loading_progress::tests`
(`with_fast_fade_a_loaded_level_starts_half_a_second_after_the_stop`: 528 ms
on, 5,511 ms off, at 33 ms ticks; `fast_fade_limits_the_step_and_weighs_the_music_by_the_short_fade`;
`fade_complete_is_0x235cbf_at_the_paced_length`;
`the_hastened_stop_is_the_wigl_music_loop_and_only_when_shortened`;
`fast_fade_shortens_only_a_longer_fade`); sim-bridge `sim_sound::entries`
`a_hastened_stop_fades_the_loop_over_the_hosts_length_once`,
`a_stale_hastened_stop_leaves_the_stop_retails`.

**Measured** on lab-mac at 4be70eb4c6 (05a, `H2_OPT=2`, jobs 0003, 0005
and 0007 after the host's job ids restarted; `scripts/load-phases.py`):

| Run | Launch to first tick | Open | Widget window | Activate | Menu to gameplay |
|---|---|---|---|---|---|
| off (`H2_FEATURES=-load.fast-fade`, 0003) | 5.68 s | 0.48 s | 5.65 s (331 frames) | 2.63 s | 8.76 s |
| on (0005) | 4.32 s | 0.44 s | 0.53 s (31 frames) | 2.50 s | 3.48 s |
| on (0007) | 2.42 s | 0.42 s | 0.53 s (31 frames) | 2.37 s | 3.31 s |

Each on run logs, once:

```text
INFO loading: load.fast-fade: the widget paces by a 500 ms menu music fade, not the scenario's 5500 ms; the level starts once loaded
```

The widget's window is the 0.5 s fade and nothing else; the first
present is the menu (`first_present_s` equals `menu_end_s`). What is left
of 05a's 3.3 s is activation (about 2.4 s, the objects set loaded one
definition at a time, ranked item 1) and the widget's open.

```sh
out=$TMPDIR/load-r5
h2 lab bench --name "load r5: off" --host lab-mac --branch master \
  --level 05a_deltaapproach --build-env H2_OPT=2 \
  --env H2_FEATURES=-load.fast-fade --to "$out"
for n in first second; do
  h2 lab bench --name "load r5: on, $n" --host lab-mac --branch master \
    --level 05a_deltaapproach --build-env H2_OPT=2 --to "$out"
done
python3 scripts/load-phases.py "$out"/*
grep -h "load.fast-fade" "$out"/*/run.log
```
