# Paced background work

Status: Built. How fast it goes on a real machine is not measured.
Code: `crates/tools/paced-work/src/` (`pace`, `queue`, `desk`, `crew`), `crates/platform/host-shell/src/thread.rs` (a worker's place), `crates/apps/studio/src/app/ready_work.rs` (Studio's use of it). Tests: `cargo xtask test --lib -p paced-work`.
Switch: Studio's setting **Get things ready in the background** ([home.md](../../apps/studio/home.md#in-the-background)).

`paced-work` holds pieces of background work in an order, and one function
decides how fast they may go from facts about the machine and the person.
The crate reads no clock and asks the system nothing: the caller does.

```text
 facts, once a second and when one turns ──> pace() ──> workers, rest, place, why
                                                │
 work: key, name, needs, rank, room ──> Queue ──┴──> which piece may start a unit
                                          │
                     Desk::turn ──────────┴────────── Crew
           a read with a thread of its own    threads for lists of units
```

## The pace

`pace(ask, facts, ramp, now)` gives two speeds, one for what nobody waits for
and one for what somebody does, and the reason. The first row that is true
decides.

| When | What nobody waits for | What somebody waits for |
|---|---|---|
| Paused | Stopped | Stopped |
| Under 5 GiB free on the disk (`DISK`) | Stopped | Stopped |
| Short of memory, or hot | Stopped | Stopped |
| Low power mode, or on battery | Stopped | One worker |
| A game or a build runs | One worker, resting three times as long as it worked | One worker |
| Flying through the level, a touch in the last 8 s (`STILL`), or over half of the machine busy with something else (`BUSY`) | The same | 1 to 4 workers, by the cores |
| Warm | The same | One worker that rests as long as it worked |
| Nothing of these | 1, 2, 4 and so on, doubling every 10 s (`STEP`), to three of every four cores | At least 4 |

- **Only when the Mac is quiet** stops where the table says one worker that
  rests. **Only when I ask** stops everything nobody waits for.
- A fact the system does not give is never a reason to wait.
- The machine's load has this work in it. `pace` takes off its own part, which
  it follows with the same one-minute lag as the system's number.
- 3 GiB or an eighth of the memory, the larger, is left alone (`MEMORY`,
  `MEMORY_PART`). Units run side by side only while their `room` fits in the
  rest.
- With no facts at all nothing is held back: four workers and no rest.

## The queue

| Part | Rule |
|---|---|
| `Work::needs` | The keys that go first. One that is not in the queue, or is over, is done |
| `Work::rank` | The order. What was put first by hand leads, then what a page wants, each with what it needs |
| `Work::most` | The most units of it side by side, for what one writer owns |
| `Ticket` | One entry. Work put again under a key has another ticket, and what the old one says is not heard |

A pace that falls takes effect at the next unit: a unit under way runs on to
its end.

## Who does the work

| | For | How it waits |
|---|---|---|
| `Desk::turn` | A read that has a thread of its own | Blocks until a unit may start. The unit is over when the `Turn` is dropped |
| `Crew` with `Units` | A list of units: levels, pictures | `Units::list` says which are kept already, and `Units::make` does one, whole or not at all. A unit that fails or panics is counted and the rest goes on |

A worker's thread stands behind the rest of the system while a unit starts
(`host_shell::thread::stand`):

| Place | macOS | Linux | Windows |
|---|---|---|---|
| `Low`, for full speed | Quality of service utility | nice 15 | Lowest thread priority |
| `Behind`, for the slow pace | Quality of service background: the small cores, and the disk behind others | nice 15 | Idle thread priority |

The browser has no such threads. Its Studio has neither the queue nor the
page, and reads a thing when it is asked to.

## Not verified

- The speeds, the 8 s and the 10 s on a person's machine: **S**, chosen by
  reasoning. A day of use with the page's line and the system's load beside it
  would settle them.
- The Linux and Windows threads have not been run.
