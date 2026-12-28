`cheat.*`, `player.*`, `bots.*` |# Game agent connections and wire format

Status: Built. The client and server use JSON-RPC to exchange requests, replies and game stamps.
Code: `crates/extensions/agent-proto`, `crates/extensions/agent`.
Switch: [Switches](../../runtime/switches.md).

[Back to Agent API: driving the running game without pixels](agent-api.md)

## Connecting

```sh
H2_OPT=2 h2 serve disc/halo2.iso --out <the image you built>   # never builds
h2 agent status
h2 agent count
h2 agent query '{"kind":["actor"],"near":{"player":0,"radius":30},"fields":["pos","team"]}'
h2 agent watch phase map
printf 'claim\npause\nstep 30\ncount\nresume\n' | h2 agent -
```

- **The game that serves.** `h2 serve` is `h2 run` with the agent socket
  on, no window, optional GPU rendering and optional real-time pacing
  (`H2_BOOT_REALTIME=1`); it is the shared instance agents use. `h2 play`
  with `H2_AGENT` set serves the same API with a window, which is what
  `h2 lab run --serve` and `h2 lab bench` launch. Frame cost measured on
  `h2 serve` without a GPU view backend is not what a player sees. Agents
  attach to a running game and never build one. `h2 serve --system-link
  --host-light` always paces to real time ([dedicated-host.md](../../live/live-server/dedicated-host/dedicated-host.md)).
- **The socket.** `--socket PATH` selects the endpoint, followed by
  `$H2_AGENT`, then `agent.sock` in the user's cache directory
  (`agent_proto::default_socket`; the directory per host is in
  [storage.md](../../runtime/vfs/storage.md#host-directories)).
  Local clients use an AF_UNIX stream on Unix and on Windows 10 version 1803
  or later. Unix sockets have mode 0600. Windows socket files inherit the
  directory's ACL, so custom socket paths belong in the user's private directory.
  A live listener retains its path. A stale socket file can be replaced at
  startup. On Unix, `h2 serve` removes its socket on Ctrl-C or SIGTERM.
  `tcp://HOST:PORT` selects unauthenticated TCP, including the Xbox app's
  `h2 agent --xbox HOST` endpoint on port 4720 ([xbox.md](../../apps/uwp-host/xbox.md)).
- **Another Mac.** `h2 lab agent --host H <run id> <call>` runs `h2 agent
  <call>` against that run's socket; `h2 lab bench` does a wait, capture,
  `render` and `counters` in one command ([lab.md](../../apps/cli/lab.md#driving-a-run-the-agent-api)).
  `h2 lab games --host H` lists the games a player started on that Mac, and
  `h2 lab agent --host H player [--pid N] <call>` reaches the one in its
  `agents/` directory without a job or consent; calls that claim or change
  the game need `--act`
  ([lab-runs.md](../../apps/cli/lab-runs.md#looking-at-the-players-own-game)).
- **The CLI.** `h2 agent <method> [JSON]` calls any method; short forms
  exist for common ones (`h2 agent --help` lists them). `h2 agent -` reads
  a script on stdin, one call per line, on one connection. `h2 agent run
  <script>` is the same with `expect` lines and one JSON verdict
  ([Scripted scenarios](agent-api-checks.md#scripted-scenarios-with-a-verdict)). A call
  `h2 agent poke ...` takes a claim for its connection. A result prints as
  JSON; an error prints to stderr and exits 1.
- **Settings of a headless run.** A headless run has no settings store
  unless given one, so menus built on settings stay retail and the log
  says so. `--settings DIR` on `serve` and `run` builds the store as
  `h2 play` does (`boot::setting_defs::load`, `crates/apps/cli/src/boot_cmd.rs`):
  `DIR/settings.toml`, then the `H2_*` variables, then the defaults. A
  setting changed in a menu is written back to that file, so pass a copy.
  With a store, `settings.list` and `settings.set` are on the session, and
  `game.sandbox` (or the `game.sandbox.*` axes) in the file is the sandbox
  levels load in from the first open ([the sandbox reload](agent-api-sandbox.md#a-headless-run)).
- **Cost.** The agent is one more observer on `GAME_TICK`, which costs
  dispatch transfers as `lockstep`'s does: compare runs that all have it,
  or all lack it. With `H2_FEATURES=-agent` requests are answered only
  between slices, and pause and step are refused.

### Finding a game

`h2 play` with `H2_AGENT` unset opens its own socket,
`agents/<pid>.sock` under the cache directory (`agent_proto::discover`,
selected by `Host::discoverable_agent`). On Unix its directory has mode 0700,
so only the user can connect. On Windows it inherits the profile directory's
ACL.

A windowed macOS game with an enabled agent also listens at this
per-process socket when it has a custom endpoint, so the [lab](../../apps/cli/lab.md) can
find it. Both sockets serve the same agent.

A game started any other way
(`h2 serve`, `h2 run`, the Xbox app) opens a socket only where `H2_AGENT` or
`--socket` says. `H2_AGENT=off` keeps `h2 play` from opening one
([switches.md](../../runtime/switches.md)). A client lists the directory
and asks each socket `session.status` (`discover::scan`); a file nothing
answers on, left by a game that was killed, is removed. `h2 agent games`
prints each game's socket, pid, map and phase, and `h2 agent <call>` with
no socket named, no `$H2_AGENT` and nothing at the default socket uses
the one game in the directory. The editor pairs with these games
([editor-play.md, "Play and pair"](../../apps/studio/editor-play.md#play-and-pair)).

### The game on a device

While Studio or `cargo xtask device play` follows the game on a person's own
device, its API is a socket here, `.../agents/device-<10 hex digits>.sock`
([device-play.md](../../apps/device-play/device-play.md)). The device itself
answers only the computer it was paired with.

### The browser game

The game in the browser ([web-runtime.md](../../apps/web-runtime/web-runtime.md))
answers the same API. On the dev server other programs reach it:

```sh
cd web && bun run dev            # or: bun run dev --live
# open http://localhost:5174/couch and play; once the game has booted:
h2 agent games                   # .../agents/browser-<pid>-<n>.sock  pid -  ...
h2 agent --socket ~/Library/Caches/h2recomp/agents/browser-<pid>-<n>.sock session.status
```

1. The dev server's `h2-agent-relay` plugin (`web/vite.config.ts`) runs
   the relay (`web/mock/agentRelay.ts`, under Bun) on 127.0.0.1:5175
   (`H2_AGENT_RELAY_PORT`) and proxies the page's WebSocket at
   `/__h2/agent` to it.
2. The game worker opens that WebSocket before it boots, and only when the
   page's host is `localhost`, `127.0.0.1` or `[::1]`
   (`web/src/halo2/agentLink.ts`). When it opens within 1.5 s the game
   boots with option `agent=1`; the site's build has no relay, so its
   pages never do.
3. The runtime puts the agent in the browser's plan with no listener
   (`game::plan::Host::agent`, `AgentSource::Relayed`). Its tick observer
   answers at the game's ticks as natively; `h2rt_agent_serve`, after each
   step and after each relayed message, answers what needs no tick and,
   while the game isn't ticking (a hidden tab), the rest
   (`AgentGlue::after_slice`).
4. Once booted, the page says it is ready and the relay opens
   `browser-<relay pid>-<n>.sock` in the agents directory, where `h2 agent
   games` and the sole-game choice find it. Each client connection is a
   relayed one (`agent::relay::Relay`): its lines go to the page, the
   answers back. The socket goes with the page.

Studio's page speaks to the game it plays over a link inside the page, on
any host, with no relay and no socket ([web-play.md](../../apps/studio-web/web-play.md)).

The worker has one thread, no files, no std clock and no way to hold a
tick, so the browser answers a fixed list (`web_runtime::agent::browser_gate`,
through `Agent::set_gate`): any other method is refused with
`UNAVAILABLE` and the reason, and `session.methods` lists only what it
answers.

| Answers | Refuses |
|---|---|
| `session.status`, `methods`, `claim`, `release`, `resume`, `wait`, `when`, `subscribe` | `session.pause`, `session.step`: the page's step loop can't hold the game inside a tick; read at ticks with `session.wait` |
| `world.count`, `query`, `object`, `breakable`, `render.stats`, `first_person`, `view`, `view.live`, `view.current`, `spawn_view`, `flycam`, `sun`, `environment`, `world.placement.edit`, `world.placement.fill`, `world.object.set`, `animate`, `delete`, `respawn`, `map.reload`, `edit.map`, `tags`, `get`, `set`, `read`, `batch`, `changes`, `revert` | Other `render.*` and `frame.*` methods require desktop services such as file output or GPU readback. |
| `input.pad`, `release`, `state`, `route`, `route.status`, `route.stop` | `input.record`, `replay`, `stop`, `list`, `log.read`, `trace.*`, `flight.*`, and `profile.*` but `profile.trips`, `faults`, `stores`, `counters`, `capture` and `gpu`: files or the native sampler |
| `sim.*`, `hs.*`, `ui.*`, `ai.*`, `pools.*`, `havok.*`, `collision.*`, `anim.*`, `actors.*`, `net.*`, `firefight.*`, `cheat.*`, `player.*` | `state.*`: machine snapshots are boot's |
| `features.list`, `load.timeline`, `log.read` (empty: the page installs no log subscriber), `rules.state`, `variants.quick`, `superbounce.state`, `superbounce.assist`, `game.menu`, `profile.trips`, `profile.faults`, `profile.stores` (the runtime's and the stores' counters, `add_runtime_methods`), `profile.counters`, `profile.capture`, `profile.gpu` (the frame-stats window and GPU timing, read in memory), `render.stats` (the renderer's counters: the display-rate loop, effects, uploads) | `host.*`, `live.*` and the rest: the native host's |

#### Checking a boot

For a local check run `scripts/agent-build scripts/game-web.sh` from the
repository root. From `web/`, with `puppeteer-core` installed, run

```sh
bun scripts/halo2/game-boot.mjs --iso ../disc/halo2.iso --extra halo1=../disc/halo1.iso --level halo1/bloodgulch --out "$RUSH_KEEP/browser-check" --seconds 400
```

The runner gives Chrome the files through the page's disc pickers.
The worker accepts `?level=game/map` only with the local agent relay
connected.

With a Halo 1 disc, a direct Halo 1 launch converts just that map.
Omit `--level` to import the whole disc and open the menu.
Campaign starts use Normal difficulty.

With `--level`, the runner uses `h2` from PATH or `--h2 PATH` on this tab's
agent socket. It checks `session.methods`, waits for gameplay and at least
150 map ticks, and records `session.status` and `render.stats` in the output
directory. Multiplayer also records `world.object` for the local player and the latest
`render.first_person` record when the runtime offers it.
The check requires draw calls and the same active map through the final sample.

Use `--profile DIR` with a dedicated Chrome test directory for repeat
visits. Reusing that directory and origin keeps the tab's extracted tags
and lift cache. Omit the option for a fresh temporary profile.

## Wire

JSON-RPC 2.0, one JSON object per line each way (`crates/extensions/agent-proto/src/lib.rs`).
A request with an `id` gets one response with that `id`. Valid JSON that is
not a request gets `-32600`; params fields a method does not know are
refused; batches are not supported. Method names are `domain.verb`.

**The stamp.** Every result carries `at` (`agent_proto::At`):

```json
{"at": {"tick": 48211, "ticks": 52000, "activation": 3, "map_ticks": 1900, "present": 96400,
        "map": "<map>", "mode": "campaign", "bsp": 1,
        "phase": "gameplay", "paused": false, "boundary": "tick"}}
```

`tick` is the game's own count (absent when no game state is readable),
`ticks` the agent's count since the game started (never resets),
`map_ticks` ticks since the map loaded, `present` frames presented.
After adoption, `activation` identifies the full game start the editor
observes. A reload receipt reserves its own value. Only the successful
start for that transition publishes it.

A checkpoint revert, a restore
or another start cannot satisfy the wait. `map_ticks` counts from the
start and its first tick reports one. A machine snapshot saves and
restores that count. Before adoption, `activation` is zero and
`map_ticks` counts from the map name change.

- **Phase.** `loading` (no tick for 500 ms: `agent::TICK_STALE`), `menu`
  (mode `main_menu`, always: its background runs `cinematic_start` too),
  `gameplay` (campaign or multiplayer), `cinematic` (between HaloScript's
  `cinematic_start` and `cinematic_stop`, which run in the Rust VM, so the
  game glue watches the in-cinematic byte's writer with
  `engine::hs_runtime::on_cinematic`; cleared when the map changes). A
  checkpoint revert restores the byte without either builtin running (a
  skipped Halo 1 intro that started after its save is passed over, so its
  `cinematic_stop` never runs), so the agent's `GAME_STATE_REVERT` observer
  re-reads the byte (`engine::hs_runtime::resync_cinematic`) and the phase
  follows it. A level's first tick comes before its
  scripts start the opening cutscene, so ask for
  `{"phase":"gameplay","map_ticks":30}` to mean "playing". A fade leaves the phase unchanged.
  `ui.audit` reports menu transition state. During a load the mode reads as none.
- **Boundary.** `tick`: read right after a tick returned, one consistent
  simulation state. `slice`: read between scheduler slices with no tick for
  500 ms, where guest memory may be mid-update. While the game ticks,
  answers between slices keep the last tick's state and say `tick`. The
  agent feature observes `GAME_TICK` last, after telemetry and lockstep
  (`crates/apps/boot/tests/feature_plan.rs`).

**Errors** (`agent_proto::code`):

| Code | Name | Meaning |
|---|---|---|
| 1 | `NOT_CONTROLLER` | a control or act method while another connection holds control |
| 2 | `TIMEOUT` | `session.wait` or a deferred answer ran out of time |
| 3 | `GONE` | the object id names an object no longer in the world, or its slot now holds another |
| 4 | `UNAVAILABLE` | the game cannot answer now: nothing loaded, a read faulted, frame stats off, a feature absent |
| 5 | `SHUTDOWN` | the server is stopping |
| 6 | `INTERRUPTED` | a `session.step` ended early |
| 7 | `BUSY` | `state.save` or `state.load` never found a quiescent boundary; `data.blockers` says what stayed live |
| 9 | `LOADING` | a map load is running and the method needs the loaded level; refused at once, `data` is the load's `{stage, fraction, elapsed_ms}`; ask again once `session.status` has no `load` |
| 11 | `REFUSED` (`agent_proto::sim::REFUSED`) | the running session, placement or map cannot support the requested edit |

**Connections.** A client that half-closes (`nc -N`) still gets answers to
what it sent. Closing releases control. Each connection queues at most
4096 lines for its client (`OUT_QUEUE` in `crates/extensions/agent/src/server.rs`); a
client that lets it fill is dropped and its control released, so the game
thread never waits on a client. A request line is at most 1 MiB, its newline
included (`agent_proto::MAX_REQUEST_LINE`); a longer one closes the
connection, so a client still writing it sees `Broken pipe`. A client that
sets `Client::limit_lines(MAX_REQUEST_LINE)` (Studio's link does) never
writes one: the call fails alone with `-32600`, `data: {line_bytes, limit}`,
and the connection stays. `agent_proto::request_line_len` measures a call
ahead.

**Host methods.** A host adds methods with `Agent::add_method(name,
Access::Read | Act | Claimed, f)` (answered between slices too, where the
method does not read guest memory) or `Agent::add_game_method` (answered
on the game's thread with guest memory at hand, at a tick boundary while
the game ticks).
