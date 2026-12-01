# Logging

Status: Built. Game and render-bridge messages with a subsystem prefix use it; the other crates still print with `eprintln!`.
Code: `crates/runtime/logging/src/` (`init.rs`, `ring.rs`, `once.rs`), `crates/extensions/agent/src/logs.rs` (`log.read`). Tests: the `tests` modules in those files.
Switch: `H2_LOG` (`info`, with Cranelift, regalloc2, wgpu and naga at `warn`: `logging::DEFAULT` in `crates/runtime/logging/src/init.rs`) and `H2_LOG_JSON`, listed in [switches.md](../switches.md).

Every message has a level and a target (the subsystem). One filter chooses what is kept. Kept messages go to stderr, to a bounded ring that `log.read` returns, and to a JSON lines file if asked.

```mermaid
flowchart LR
  call["logging::warn!(target: ..)"] --> filter["H2_LOG filter"]
  filter --> stderr["stderr, compact"]
  filter --> ring["ring, 4096 lines"]
  filter --> json["H2_LOG_JSON file"]
  ring --> read["log.read"]
```

## Levels

| Level | Use | Examples |
|---|---|---|
| `error` | a stop the run cannot recover from, or a check that failed for good | an actor channel that diverged |
| `warn` | a gap or a refusal: something not drawn, not loaded or not applied; the game goes on | `gap`, a light not drawn, a screen not opened |
| `info` | a load summary or a one-time state change | `native_world` loads, a film opened |
| `debug` | per-event diagnostics | `ui` screen opens, `clankers` lines |
| `trace` | per-frame or per-tick detail | |

The default filter is `info`. A message keeps its text; the old `prefix: ` becomes the target, in snake case (`native-lights:` is `native_lights`, `hud kit:` is `hud_kit`).

## Setting the filter

`H2_LOG` takes `EnvFilter` syntax: a level, or targets with levels.

| `H2_LOG` | Shows |
|---|---|
| unset, `info` | info and above, every target |
| `warn` | warnings and errors only |
| `info,native_lights=debug` | info everywhere, debug for `native_lights` |
| `gap=off,warn` | warnings, without the gaps |

The one filter applies to stderr, the ring and the JSON file alike. A filter that does not parse is reported on stderr and `info` is used. `logging::init` runs first in `h2` (`crates/apps/cli/src/main.rs`) and in `boot::run`; a second call does nothing. There is no `settings.toml` key: settings has no debug section.

## Writing a message

```rust
logging::info!(target: "native_lights", "{} lights loaded", n);
logging::warn_once!(target: "gap", "{name}; it draws as nothing");
logging::warn_once!(target: "native_objects", key: handle, "object {handle:#x} not drawn: {why}");
```

`warn_once!`, `error_once!` and `info_once!` log a key once a run. The key is the target plus the formatted text, or the target plus `key: <expr>` when the text holds something that changes. `render_bridge::gap::once` and `hit` use it for draw gaps ([native-menus-overlay.md](../../rewrites/native-render/ui/native-menus-overlay.md), "Gaps").

## Reading the log

`log.read` (read access) returns the ring's lines, oldest first.

| Param | Meaning |
|---|---|
| `since` | only lines after this `seq`; pass the previous reply's `next` to poll |
| `level` | this level or more severe |
| `target` | this target or one under it (`sim` matches `sim` and `sim::physics`) |
| `limit` | the newest N matches, at most 500 (the default) |

The result is `{entries: [{seq, ms, level, target, message}], next, lost}`. `ms` counts from logger start; `lost` counts lines that left the ring between `since` and its oldest line. Fields given as `name = value` follow the message as `name=value`.

## JSON lines

`H2_LOG_JSON=<path>` appends one object per kept message: `{"ms":..,"level":"warn","target":"gap","message":".."}`. The file is opened when the logger starts; a path that cannot be opened is reported on stderr and logging goes on without it.

## The play session's log

`h2 play` also keeps the process's whole console, the ring's lines included, in `<data>/logs/play/<unix>-<pid>.log`, with a `.summary.json` that counts the `gap` target and warn and error lines by distinct text. The newest 20 sessions stay. Details: [play-session.md](../../apps/cli/play-session.md).

## Not converted

Messages without a subsystem prefix (`eprintln!("{line}")`, a `{name}:` prefix built at run time) and every other crate still print directly, outside the filter, the ring and the file.
