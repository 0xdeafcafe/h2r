# The host's own services

Status: **Built** (`crates/platform/host-shell`).

| Ask | Answers | macOS | Windows | Linux | Browser |
|---|---|---|---|---|---|
| `machine()` | cores, load, memory, power | `getloadavg`, `kern.memorystatus_level`, IOKit power sources, Low Power Mode | `GlobalMemoryStatusEx`, `GetSystemPowerStatus` | `/proc/loadavg`, `/proc/meminfo`, `/sys/class/power_supply` | cores only |

An app asks this crate and never names a platform itself.

## The machine (`machine.rs`)

`Machine` is plain values, read on the calling thread once a second at most,
with no process and no thread. `None` and `Pressure::Unknown` mean the
platform doesn't say, which is never a reason to wait. Memory pressure and
the memory's size come from `mem_watch`. Deciding what to do about a busy
machine belongs to the caller.
