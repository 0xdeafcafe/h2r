# Play sessions: what `h2 play` leaves behind

Status: Built. The summary maths, pruning and the fetch are tested; the console copy has not been run in a window.
Code: `crates/apps/cli/src/play_session.rs` (tests in `play_session/tests.rs`), started from `play_cmd.rs`; the shell's hook is `app::observe_frames` (`crates/apps/app/src/pacing.rs`).
Switch: `H2_PLAY_LOG=0` turns it off ([switches.md](../../runtime/switches.md)).

After the owner closes a game, "check out the data" needs the console log and the frame timing as well as the memory recorder. Every windowed `h2 play` writes both under its data root:

| File | Holds |
|---|---|
| `<data>/logs/play/<unix>-<pid>.log` | everything the process printed on stdout and stderr, from `h2 play`'s start, without colour codes |
| `<data>/logs/play/<unix>-<pid>.summary.json` | the numbers below, written every 60 s and at exit |
| `<data>/logs/mem/mem-<pid>.ndjson` | the memory flight recorder (`crates/runtime/mem-watch`; `h2 lab mem`, `h2 mem`) |

The newest 20 sessions stay; the next start deletes the older ones' log and summary files.

## How it is written

```mermaid
flowchart LR
  P[stdout, stderr] -->|pipe| T[copier threads] --> L[(.log)]
  T --> C[the console as before]
  S[shell: frame shown / dropped] -->|app::observe_frames| M[session state]
  R[logging ring] -->|polled each second| M
  M -->|each 60 s, at exit| J[(.summary.json)]
```

- Fd 1 and 2 are each replaced by a pipe; a thread per descriptor writes what it reads to the original console and to the log. The logging subscriber's lines reach stderr, so they are in the file; the file holds the `eprintln!` lines too, such as `present N: last 100 at X fps`. Where the copy cannot be made, the poller writes the ring's lines to the file instead.
- When the game ends, `Session::finish` puts the console back (a restart in place must not inherit the pipes) and writes the final summary with `ended: true`. A summary with `ended: false` is a game that crashed or was killed; it is at most a minute old.
- No file write runs on the shell's or the game's thread. The shell's hook takes one lock per shown frame.

## The summary

| Field | Meaning |
|---|---|
| `commit`, `pid`, `started_unix`, `updated_unix`, `seconds` | the build ([`app::BuildInfo`]) and the session's span |
| `maps[]` | per map the game was on (`(menu)` before the first and between): `seconds`, `frames`, `dropped`, the intervals between shown frames as `p50_ms`/`p95_ms`/`p99_ms` and their rates `fps_p50`/`fps_p95`/`fps_p99`, and `worst_ms` (the five longest intervals) |
| `dropped_frames` | frames the game made that never reached the window |
| `mem_peak_bytes` | the memory watchdog's peak footprint |
| `gaps`, `gap_lines[]` | `gap!` lines (target `gap`) in total and by distinct text, most frequent first |
| `warns`, `warn_lines[]` | other warn and error lines, the same way |

The map is the one the memory recorder reads (`mem_watch::game_context`), sampled each second; a frame counts toward the map current when it was shown. A shown frame is one the shell drew new (the watermark's ShownSpread, [app.md](../app/app.md#watermark)). Percentiles are nearest rank over a 0.25 ms histogram, so an interval reads as the upper edge of its bin; `fps_p99` is the rate of the slow tail, not the 99th percentile of a rate. Distinct lines are capped at 1000; further ones count under `(other distinct lines)`.

## Fetching it

`h2 lab player-data --host H [--last N] [--to DIR]` brings the newest sessions from the lab host and prints each headline; see [lab-runs.md](lab-runs.md#the-players-sessions).
