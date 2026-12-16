# Sim mode: estimates and per-process measurements

Evidence for [../sim.md](../sim.md). Newest first. The measured ms/tick of
real matches is in [../../perf/sim-budget.md](../sim-budget.md); this
page holds the estimate they replaced and one memory measurement.

## 2026-11-20: memory of one Waterworks 2v2 sim process

Commit: not recorded. Machine: macOS. One Waterworks 2v2 sim process.
Reproduce: run `h2 sim run` on a Waterworks 2v2 match and read the `wall`
block's `peak_rss_mib` and `footprint_mib`.

- Peak RSS about 981 MiB, 791 MiB of it the resident pages of the whole
  mmapped disc image.
- Footprint (dirty) 143 MiB: 103 MiB Malloc Large, of which guest RAM is
  64 MiB, and 35 MiB Malloc Small.
- Shared `__TEXT` 414 MiB.

## 2026-11-20: the speed-up estimate for Clanker Training (a prediction)

Not a measurement; written before the light-profile matches were run, from
the earlier two-bot run at about 11.9 ms/tick.

- That run's whole kernel, XAPI and DirectSound bucket was 1.5 to 2.1
  ms/tick, so removing the mixer alone could save only part of it.
- Starting allowance for a comparable unaudited workload: 10 to 12 ms/tick
  and 1 GiB RSS per process. Guest RAM accounts for 64 MiB.
- For 5,000 games at 1,800 ticks that is about 25 to 30 core-hours of tick
  work before loading and match setup.
- With eight effective cores and 12 GiB available, start from at most eight
  workers before allowing for headroom.

The measured numbers that replace it are in
[sim-budget.md](../sim-budget.md): 14.12 ms/tick on Waterworks and
8.49 ms/tick on Lockout with four local bots.

## 2026-11-21: same-seed repeatability on Lockout

Two runs of `sim-examples/results/aggressive-vs-base/runs/lockout-s1/match.toml`
(Lockout, seed 1, four phantoms, 9000 ticks, `H2_FEATURES=-impl.sim.native`,
`H2_OPT=2`) on one image. Before the spawn words were written, `h2 sim diff`
found the first difference at tick 1: every player spawned elsewhere, with
the shared seed (`0x8116017e`), its second word and the logical clock equal
in both. A trace at `PLAYER_SPAWN` showed the game options' words
`[[0x4e6948]+0x10]`, `+0x14` differing between runs (`0x6ca0017e
0xd66f5226` against `0x1ca36eaa 0x044b844f`); `0x14ef00` mixes them into the
spot choice. With `sim_glue::spawn_words` written ahead of the first spawn
(branch `sim-seed-early`), the two runs were identical: 9000 ticks, every
component equal.

Reproduce: run the match twice with `--report a.json` and `--report b.json`
(separate `--data` directories), then `h2 sim diff a.json b.json`.

## 2026-11-22: repeatability and native parity on 15 matches

Branch `sim-seed-early` (spawn words, inline bot map data, the point-shape
fix that lets `sim-native` install). The 15 matches of
`sim-examples/batch.toml` (Lockout, Midship and Ascension, seeds 1 to 5,
base against aggressive tuning, 9000 ticks each) each ran three times on
one image: twice with `H2_FEATURES=-impl.sim.native` and once with
`impl.sim.native` (412 hooked points against 317, so the subsystems were
installed). `h2 sim diff` found every pair identical, every component at
every tick: 15 of 15 off against off, 15 of 15 off against on. The host
was loaded far past its cores (load average near 200), so the runs say
nothing about speed; before the inline map read, the same load split two
off runs soon after tick 56.

Reproduce: for each match, `h2 sim run <match.toml> --report <arm>.json`
per arm with its `H2_FEATURES`, separate `--data` directories, then
`h2 sim diff`.

## 2026-12-14: arena.00 differs between same-seed runs

Three `h2 sim run`s of one match (same seed, same image,
`impl.sim.arena-hash`, lab reports `hash-r1..r3`, base `a010276bf6`) had
equal gameplay digests and a different `arena.00` on every tick. The
`state_components_v1.arena_probe` grids at tick 1 differed in row 1 and
columns 56 to 63 alone: arena `+0x138..+0x140`, 8 bytes, constant within
a run.

Read from the lifted C: `game_state_arena_initialize` (`0x123b30`) puts a
`0x1288`-byte header first (`[0x4e6094]`); its new-map row `0x123c20`
copies the globals' options (`[0x4e6948]+8`, `0x1118` bytes) to header
`+0x130`, so arena `+0x138` is options `+0x8`. `OPTIONS_NEW` (`0x138110`)
fills those 8 bytes through `0x7ad80`: `XNetRandom` (`0x3cd0c0`) when
`[0x4cf790]` is set, else `rand` seeded from the clock. They are the
spawn words of the 2026-11-21 entry: sim rewrote the globals' copy at the
first spawn, after the header had kept the drawn ones.

Fix: sim writes the words into the options `GAME_ACTIVATE` takes
(`sim_glue::write_option_spawn_words`), ahead of both copies; no arena
bytes are masked.

Reproduce: run one match three times with `impl.sim.arena-hash`
(separate `--data`), then `h2 sim diff` each pair; it exits non-zero on
any difference.
