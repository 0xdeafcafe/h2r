# Agent API: driving the running game without pixels

Status: Built. Every method below is registered by the code; the ones no run has exercised are named under "Not verified".
Code: `crates/extensions/agent-proto` (wire types, blocking client), `crates/extensions/agent` (server, tick-boundary executor, most methods), `crates/extensions/game/src/agent_methods.rs` (the methods the host answers) and `agent_glue.rs` (the handle and the socket choice), `crates/apps/cmd-dev/src/agent_cmd.rs` (`h2 agent`). Tests: `crates/extensions/agent/src/exec/tests.rs`, `crates/extensions/agent/src/sim/tests.rs`, `crates/extensions/agent/src/trace/tests.rs`, `crates/apps/boot/tests/feature_plan.rs`.
Switch: `agent` feature (`H2_FEATURES=-agent` removes the tick hooks), `H2_AGENT` (the socket), listed in [switches.md](../../runtime/switches.md).

An agent, a script or a test reads and drives a running Halo 2 through one
JSON-RPC interface: what is in the level, where frame time goes, what the
menus show, how to put the game in a state and act in it. It replaces
screenshots, pasted logs and environment variables read at launch. The
command-line client is `h2 agent`. The editor connects to the same endpoint.

Reads of game state run on the game's thread at a boundary. The `at`
stamp identifies that moment. Independent host reads such as `host.memory`
use their own sample clock and carry the game stamp at reply time.

## Method index

`session.methods` lists what the running process registers; a host method
appears only where the host adds it. Access (`agent::Access`): **read**
answers any connection; **act** answers any connection while none holds
control, else only the controller (`NOT_CONTROLLER`); **claim** needs this
connection to hold `session.claim`.

| Method | Access | Section |
|---|---|---|
| `session.status`, `methods`, `claim`, `release`, `wait`, `when`, `subscribe` | read | [`session`](agent-api-session.md#session-what-is-running-and-its-clock) |
| `session.takeover_info`, `takeover_status` | read | [Lab consent](agent-api-session.md#lab-consent) |
| `session.request_takeover` | act | [Lab consent](agent-api-session.md#lab-consent) |
| `live.subscribe`, `live.status`, `live.close` | read | [Live mirror](agent-api-session.md#live-mirror) |
| `session.pause`, `resume`, `step` | claim | [Control](agent-api-session.md#control) |
| `sim.mount` | act | [The simulation at rest](agent-api-session.md#the-simulation-at-rest) |
| `host.pause`, `host.step` | act, without the controller check | [Window pause and frame step](agent-api-session.md#window-pause-and-frame-step) |
| `host.screenshot` | act, without the controller check | [Window screenshots](agent-api-session.md#window-screenshots) |
| `host.quit` | act, without the controller check | [Close the window](agent-api-session.md#close-the-window) |
| `host.window.resize` | act, without the controller check | [Resize the window](agent-api-session.md#resize-the-window) |
| `world.count`, `world.query`, `world.object` | read | [`world`](agent-api-world.md#world-what-is-in-the-level) |
| `world.object.set`, `world.object.delete`, `world.object.respawn` | act | [Object edits](agent-api-sim.md#object-edits) |
| `world.object.animate` | act | [`world.object.animate`](agent-api-input.md#worldobjectanimate) |
| `world.placement.edit` | act | [Placement edits](agent-api-sim.md#placement-edits) |
| `world.placement.fill` | act | [Placement fill](agent-api-sim.md#placement-fill) |
| `world.ai` | read | [`world.ai`](agent-api-world.md#worldai) |
| `world.pools` | read | [`world.pools`](agent-api-world.md#worldpools) |
| `world.effect_parts` | read | [`world.effect_parts`](agent-api-world.md#worldeffect_parts) |
| `world.effect_systems` | read | [`world.effect_systems`](agent-api-world.md#worldeffect_systems) |
| `object.markers` | read | [`object.markers`](agent-api-world.md#objectmarkers) |
| `memory.tags` | read | [`memory.tags`](agent-api-world.md#memorytags) |
| `world.breakable` | read | [`world.breakable`](agent-api-world.md#worldbreakable-broken-glass) |
| `net.replication` | read | [`net.replication`](agent-api-world.md#netreplication) |
| `actors.net` | read | [`actors.net`](agent-api-world.md#actorsnet) |
| `world.raw` | read | [`world.raw`](agent-api-world.md#worldraw-an-objects-bytes-before-and-after) |
| `world.poke` | claim | [`world.poke`](agent-api-world.md#worldpoke-replace-bytes-in-one-object-part) |
| `havok.bodies`, `havok.agents`, `havok.contacts`, `havok.digest`, `havok.islands` | read | [`havok`](agent-api-world.md#havok-the-physics-world) |
| `havok.pair.set` | claim | [`havok.pair.set`](agent-api-world.md#havokpairset) |
| `superbounce.state` | read | [`superbounce`](agent-api-world.md#superbounce-the-superbounce-game-type) |
| `superbounce.set` | act | [`superbounce`](agent-api-world.md#superbounce-the-superbounce-game-type) |
| `superbounce.reload`, `superbounce.tune` | act | [`superbounce`](agent-api-world.md#superbounce-the-superbounce-game-type) |
| `superbounce.medal_test` | act | [`superbounce`](agent-api-world.md#superbounce-the-superbounce-game-type) |
| `superbounce.assist` | read | [`superbounce`](agent-api-world.md#superbounce-the-superbounce-game-type) |
| `superbounce.assist_test` | act | [`superbounce`](agent-api-world.md#superbounce-the-superbounce-game-type) |
| `superbounce.verify`, `superbounce.verify_cancel`, `superbounce.verify_save` | act | [`superbounce`](agent-api-world.md#superbounce-the-superbounce-game-type) |
| `superbounce.verify_status` | read | [`superbounce`](agent-api-world.md#superbounce-the-superbounce-game-type) |
| `superbounce.view` | read | [`superbounce`](agent-api-world.md#superbounce-the-superbounce-game-type) |
| `superbounce.view_test` | act | [`superbounce`](agent-api-world.md#superbounce-the-superbounce-game-type) |
| `superbounce.ghosts` | read | [`superbounce`](agent-api-world.md#superbounce-the-superbounce-game-type) |
| `superbounce.ghost_show` | act | [`superbounce`](agent-api-world.md#superbounce-the-superbounce-game-type) |
| `pogo.state` | read | [`pogo`](agent-api-world.md#pogo-superbounces-pogo-stick) |
| `pogo.test` | act | [`pogo`](agent-api-world.md#pogo-superbounces-pogo-stick) |
| `profile.counters`, `profile.capture`, `profile.gpu`, `profile.fallbacks`, `profile.memory`, `profile.faults`, `profile.trips`, `profile.stores` | read | [`profile`](agent-api-render.md#profile-where-a-frame-goes) |
| `profile.entries`, `profile.sample.start`, `profile.sample.stop` | act | [`profile`](agent-api-render.md#profile-where-a-frame-goes) |
| `profile.sample.status` | read | [`profile`](agent-api-render.md#profile-where-a-frame-goes) |
| `render.frame`, `render.stats` | read | [`render`](agent-api-render.md#render-the-frame-and-the-pipeline) |
| `render.reflection_probe` | read | [`render.reflection_probe`](agent-api-render.md#renderreflection_probe) |
| `render.marks` | read | [`render.marks`](agent-api-render.md#rendermarks) |
| `render.markers` | read | [`render.markers`](agent-api-render.md#rendermarkers) |
| `render.capture_clip`, `render.capture_clip.status` | act, read | [Headless display clips](agent-api-render.md#rendercapture_clip) |
| `render.picture.open`, `render.picture.close`, `render.picture.status` | read | [Picture feed](agent-api-render.md#picture-feed-renderpicture) |
| `render.coop_look` | read | [`render`](agent-api-render.md#render-the-frame-and-the-pipeline) |
| `render.compare`, `render.capture`, `render.scene`, `render.object`, `render.particles`, `render.sun_tiles`, `render.pick`, `render.lights.mask`, `render.flares`, `render.first_person`, `render.effects`, `render.target`, `render.view.current`, `render.head.current`, `sim.hashes` | read | [FrameScene checks](agent-api-render-checks.md#framescene-checks-compare-capture-scene-parity-hashes) |
| `render.spawn_view`, `render.view`, `render.flycam`, `render.head`, `head.testcard` | act | [FrameScene checks](agent-api-render-checks.md#framescene-checks-compare-capture-scene-parity-hashes) |
| `render.parity` | act | [FrameScene checks](agent-api-render-checks.md#framescene-checks-compare-capture-scene-parity-hashes) |
| `render.particles.refusals` | read | [`render.particles.refusals`](agent-api-render.md#renderparticlesrefusals) |
| `render.clouds` | read | [`render.clouds`](agent-api-render.md#renderclouds) |
| `render.settled` | read | [Settled](agent-api-edit.md#settled) |
| `render.overrides`, `render.programs` | read | [`edit` and hot `render`](agent-api-edit.md#edit-and-hot-render-live-tag-and-shader-changes) |
| `render.reload`, `render.dump`, `render.param`, `render.toggle` | act | [`edit` and hot `render`](agent-api-edit.md#edit-and-hot-render-live-tag-and-shader-changes) |
| `render.passes` | read | [Render pass tree](agent-api-render-passes.md) |
| `render.pass.set`, `render.pass.reset`, `render.mode`, `render.sun`, `render.environment` | act | [Render pass tree](agent-api-render-passes.md) |
| `lighting.state` | read | [`lighting`](#lighting-where-each-bsps-lightmaps-come-from) |
| `lighting.live_only` | act | `{on?}` | holds Lighting Dynamic on its live, no-bake path (`true`) or lets it bake (`false`, when the game bakes on its own: `lighting.background_rebuild`, off by default); answers `{live_only}`, also `lighting.state`'s `dynamic.live_only`; `h2 play --editor-live-only` starts a game with it on |
| `lighting.rebake`, `lighting.rebake.cancel`, `lighting.rebuild` | act | [`lighting`](#lighting-where-each-bsps-lightmaps-come-from) |
| `lighting.reload` | act | [`lighting`](#lighting-where-each-bsps-lightmaps-come-from) |
| `water.state` | read | [`water`](#water-the-packages-placed-water) |
| `water.reload` | act | [`water`](#water-the-packages-placed-water) |
| `edit.map`, `edit.tags`, `edit.get`, `edit.changes` | read | [`edit` and hot `render`](agent-api-edit.md#edit-and-hot-render-live-tag-and-shader-changes) |
| `edit.set`, `edit.batch`, `edit.revert` | act | [`edit` and hot `render`](agent-api-edit.md#edit-and-hot-render-live-tag-and-shader-changes) |
| `edit.arena` | read | [Block moves](agent-api-edit.md#block-moves) |
| `world.instance.set`, `world.instance.remove`, `world.instance.clear` | act | [Live instances](agent-api-edit.md#live-instances) |
| `world.instances` | read | [Live instances](agent-api-edit.md#live-instances) |
| `edit.collision.pairs` | read | [Collision edits](agent-api-edit.md#collision-edits) |
| `edit.collision.stage`, `edit.collision.commit` | act | [Collision edits](agent-api-edit.md#collision-edits) |
| `log.read` | read | [Reading the log](../../runtime/logging/logging.md#reading-the-log) |
| `load.timeline` | read | [Load timeline](agent-api-host.md#load-timeline) |
| `load.progress` | read | [Load progress](agent-api-host.md#load-progress) |
| `game.menu` | act | [Returning to the main menu](agent-api-host.md#returning-to-the-main-menu) |
| `game.load`, `game.levels` | act, read | [Loading a level](agent-api-host.md#loading-a-level) |
| `game.code`, `game.code.restart` | read, act | [Game code](agent-api-host.md#game-code-full-speed-or-the-slower-start) |
| `features.list` | read | [`session`](agent-api-session.md#session-what-is-running-and-its-clock) |
| `live.join.open`, `live.join.status` | act, read | [Live session links](agent-api-host.md#live-session-links) |
| `live.matchmaking.trace` | read | [Matchmaking transitions](agent-api-host.md#matchmaking-transitions) |
| `host.metrics`, `host.memory`, `host.audit`, `host.perf` | read | [`host`](agent-api-host.md#host-the-process-and-its-lobby) |
| `host.memory.history`, `heap`, `gpu`, `diff`, `postmortem` | read | [Finding a leak after the fact](agent-api-host.md#finding-a-leak-after-the-fact) |
| `host.lobby.open`, `close`, `start` | act | [`host.lobby`](agent-api-host.md#hostlobby) |
| `host.lobby.state` | read | [`host.lobby`](agent-api-host.md#hostlobby) |
| `ui.screen`, `ui.campaign`, `ui.audit`, `ui.stack`, `ui.lobby.players`, `ui.lobby.tabs`, `ui.browser.filters`, `ui.attract` | read | [`ui`](agent-api-host.md#ui-what-the-menus-show) |
| `ui.press` | act | [Menu inspection and navigation](agent-api-host.md#menu-inspection-and-navigation) |
| `pointer.set`, `pointer.click`, `pointer.scroll`, `pointer.state` | act, act, act, read | [`pointer`](agent-api-input.md#pointer-the-menu-pointer) |
| `audio.voices`, `audio.requests`, `audio.listeners`, `audio.loops` | read | [`audio`](agent-api-input.md#audio-voice-routing) |
| `audio.meter` | read | [`audio.meter`](agent-api-input.md#audiometer) |
| `audio.play` | act | [`audio.play`](agent-api-input.md#audioplay) |
| `recording.play` | act | [`recording.play`](agent-api-input.md#recordingplay) |
| `cinematic.list` | read | [`cinematic`](agent-api-input.md#cinematic-play-a-cutscene) |
| `cinematic.play`, `cinematic.stop`, `cinematic.skip`, `cinematic.point.set` | act | [`cinematic`](agent-api-input.md#cinematic-play-a-cutscene) |
| `unit.capture.status` | read | [`unit`](agent-api-input.md#unit-possess-and-capture) |
| `unit.possess`, `unit.release`, `unit.capture.start`, `unit.capture.stop` | act | [`unit`](agent-api-input.md#unit-possess-and-capture) |
| `hs.threads`, `hs.globals`, `hs.player_actions` | read | [HaloScript state](agent-api-input.md#haloscript-state) |
| `hs.calls` | read | [`hs.calls`](agent-api-input.md#hscalls) |
| `hs.eval` | read | [`hs.eval`](agent-api-input.md#hseval) |
| `input.pad`, `release`, `record`, `replay`, `stop` | act | [`input`](agent-api-input.md#input-act-like-a-player) |
| `input.state`, `input.host` | read | [`input`](agent-api-input.md#input-act-like-a-player) |
| `input.route`, `input.route.stop` | act | [Routes](agent-api-input.md#routes) |
| `input.route.status` | read | [Routes](agent-api-input.md#routes) |
| `state.save`, `load`, `list`, `drop`, `fork` | act (`list` read) | [`state`](agent-api-input.md#state-machine-snapshots) |
| `bots.stats` | read | [Bot combat](agent-api-sim.md#bot-combat) |
| `bots.add`, `bots.remove` | act | [Seating bots](agent-api-sim.md#seating-bots) |
| `bots.bounce_to` | act | [Bounce routes](agent-api-sim.md#bounce-routes) |
| `bots.bounce_status`, `superbounce.spots` | read | [Bounce routes](agent-api-sim.md#bounce-routes) |
| `player.goto`, `player.goto_cancel` | act | [`player.goto`](agent-api-sim.md#playergoto-drive-the-player-somewhere) |
| `player.goto_status` | read | [`player.goto`](agent-api-sim.md#playergoto-drive-the-player-somewhere) |
| `player.bot` | act | [`player.bot`](agent-api-sim.md#playerbot-a-clanker-plays-the-players-seat) |
| `campaign.route` | read | [`campaign.route`](agent-api-sim.md#campaignroute-the-levels-waypoints) |
| `player.mark`, `player.recall` | act | [Saved places](agent-api-sim.md#saved-places-playermark-and-playerrecall) |
| `player.appearance` | act | [The appearance](agent-api-sim.md#the-appearance-playerappearance) |
| `profile.view` | act | [The player overhead, for profiling](agent-api-sim.md#profileview-the-player-overhead-for-profiling) |
| `sim.ai.squads`, `sim.ai.place` | read, act | [AI squads](agent-api-sim.md#ai-squads-simaisquads-and-simaiplace) |
| `sim.bsp.switch` | act | [`sim.bsp.switch`](agent-api-sim.md#the-games-own-functions-teleport-give-spawn) |
| `sim.bsps` | read | the loaded BSP and the scenario's count ([agent-api-sim.md](agent-api-sim.md)) |
| `sim.*` | read or act | [`sim`](agent-api-sim.md#sim-simulated-players-and-direct-state) |
| `forge.status`, `forge.things`, `forge.doc`, `forge.log`, `forge.propose`, `forge.input`, `forge.look`, `forge.look.set`, `forge.status.monitors`, `forge.ground`, `forge.ground.build`, `forge.nav`, `forge.waves`, `forge.waves.test`, `forge.pieces` | read or act | [Local Forge session](agent-api-modes.md#local-forge-session) |
| `forge.capacity`, `forge.probe` | read, act | [Forge probes](agent-api-modes.md#forge-probes) |
| `firefight.state`, `firefight.kit` | read | [Firefight](agent-api-modes.md#firefight) |
| `firefight.command` | act | [Firefight](agent-api-modes.md#firefight) |
| `rules.state`, `rules.zones`, `rules.reload` | read, act | [Rules scripts](agent-api-modes.md#rules-scripts) |
| `variants.quick`, `variants.quick.set` | read, act | [Game variants](agent-api-modes.md#game-variants) |
| `match.status`, `match.report`, `match.stop`, `sim.guest_census` | read, read, act, read | [Sim matches](agent-api-modes.md#sim-matches) |
| `debug.views`, `debug.view` | read, act | [World debug views](agent-api-edit.md#world-debug-views) |
| `settings.list`, `settings.set`, `perf.overlay`, `cheat.list`, `cheat.set` | read or act | [Menu methods](agent-api-edit.md#menu-methods-settings-perf-overlay-cheats) |
| `editor.link`, `editor.focus` | read, act | [Paired editor](agent-api-edit.md#editor-a-paired-editor) |
| `editor.marks` | read | [Paired editor](agent-api-edit.md#editor-a-paired-editor) |
| `theater.*` | read or act | [Theater transport](agent-api-modes.md#theater-transport) |
| `collision.stats` | read | [`collision`](agent-api-checks.md#collision-the-native-collision-world) |
| `collision.trace` | read | [`collision`](agent-api-checks.md#collision-the-native-collision-world) |
| `collision.sources`, `collision.sources.clear` | read, claim | [`collision`](agent-api-checks.md#collision-the-native-collision-world) |
| `anim.graph_walk`, `anim.manager` | read | [`anim`](agent-api-checks.md#anim-the-animation-graph-walk) |
| `sim.arms` | read | [`sim.arms`](agent-api-checks.md#simarms-the-native-sim-gate-read) |
| `sim.lights` | read | [`sim.lights`](agent-api-checks.md#simlights-the-live-dynamic-lights) |
| `input.list`, `input.log.read` | read | [Input logs](agent-api-input.md#input-act-like-a-player) |
| `trace.*`, `flight.*` | read | [Tick traces and the flight recorder](agent-api-checks.md#tick-traces-and-the-flight-recorder) |
| `guest.watch`, `guest.watch.read`, `guest.watch.stop` | act, read, act | [Guest call watch](agent-api-checks.md#guest-call-watch) |
| `map.reload` | act | [Test maps](agent-api-checks.md#test-maps) |
| `sandbox.apply` | act | [Sandbox reload](agent-api-sandbox.md#sandbox-reload) |
| `maps.load`, `maps.test.list`, `create`, `load`, `remove` | act, read, act, act, act | [Test maps](agent-api-checks.md#test-maps) |
| `maps.list`, `maps.rescan` | read, act | [The map list](../game/map-select.md#the-map-list-over-the-agent-api) |
| `packages.list` | read | [Content packages](agent-api-checks.md#content-packages) |
| `store.status` | read | [The tag store](agent-api-checks.md#the-tag-store) |

A new method gets a row here and a section for its domain. The names
live in `crates/extensions/agent-proto/src` (`method::ALL`, `hot::method::ALL`,
`state::method::ALL`, `sim`, `forge`, `firefight`, `rules`, `trace`, `guest_watch`, `theater`, `goto`, `host_pause`, `host_shot`, `game_load`, `picture`),
in `agent-proto-render` (`render.*`, `profile.gpu`) and `agent-proto-vr`
(`vr.*`) ([Protocol crates](#protocol-crates)), and where the host adds
them ([Registering methods](#registering-methods)).

### Protocol crates

The wire types are split so that adding a `render.*` or `vr.*` method
rebuilds only the crates that use that group:

| Crate | Holds | Used by |
|---|---|---|
| `crates/extensions/agent-proto` | envelope, client, core groups, `method::ALL`, `render.markers` (`markers.rs`), `vr.headset` and `vr.headset.knock` types, `vr.grip*` names | everything that speaks the API |
| `crates/extensions/agent-proto-render` | `render.*` and `profile.gpu` types and names (`method`), `frame_graph`, `compare` (the PNG compare behind `render.compare`) | `game-render`, `game-vr`, `game`, `cmd-dev`, `cmd-live`, `studio` |
| `crates/extensions/agent-proto-vr` | `vr.*` types and names (`method`), `vr_record` | `game-vr`, `studio`, `h2-lab` |

The handlers sit with the code they read: `render.*` in
`crates/extensions/game-render/src/render_agent.rs` (and
`render_agent/`, `render_gpu_profile.rs`, `agent_spawn_view.rs`,
`render_core_methods.rs`), `vr.*` in `crates/extensions/game-vr`. Core
keeps `render.picture` (`crates/extensions/agent/src/picture.rs`) and
the hot-module `render.*` overrides.

### Registering methods

Methods outside core are registered by the host at startup
(`crates/extensions/game/src/agent_methods.rs`, `registration.rs`,
boot), and `session.methods` lists them with core's:

| Call | Answered |
|---|---|
| `Agent::add_method(name, Access, f)` | between slices too, where the method reads no guest memory |
| `Agent::add_game_method(name, Access, f)` | on the game's thread with guest memory at hand, at a tick boundary |
| `Agent::add_connection_read` | per connection, for reads that keep a cursor |
| `Agent::add_held_method(name, Access, Box<dyn HeldMethod>)` | after a window longer than a deferred call may wait (`profile.gpu`) |

A held method (`crates/extensions/agent/src/exec/held.rs`) gets
`start(params, &HeldCtx)` on the call, `settle(&HeldCtx)` each tick and
on the answer path until it returns the answer, and `cancel()` when the
caller's connection closes or the server stops. One call runs at a time
per method; a second gets `UNAVAILABLE`.

Game-core state the render side answers for reaches it through seams set
at startup: `game_core::capture_hooks` (present and tick-end counts for
`render.capture`, `render.clip`, `render.probe`) and
`game_core::agent_frames::ViewHooks` (the private-camera views).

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
ACL. A windowed macOS game with an enabled agent also listens at this
per-process socket when it has a custom endpoint, so the [lab](../../apps/cli/lab.md) can
find it. Both sockets serve the same agent. A game started any other way
(`h2 serve`, `h2 run`, the Xbox app) opens a socket only where `H2_AGENT` or
`--socket` says. `H2_AGENT=off` keeps `h2 play` from opening one
([switches.md](../../runtime/switches.md)). A client lists the directory
and asks each socket `session.status` (`discover::scan`); a file nothing
answers on, left by a game that was killed, is removed. `h2 agent games`
prints each game's socket, pid, map and phase, and `h2 agent <call>` with
no socket named, no `$H2_AGENT` and nothing at the default socket uses
the one game in the directory. The editor pairs with these games
([editor-guide.md](../../apps/studio/guide/editor-guide.md), "Play from the editor").

### The browser game

The game in the browser ([web-runtime.md](../../runtime/web-runtime/web-runtime.md))
answers the same API when it runs on the dev server, and only there:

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

The worker has one thread, no files, no std clock and no way to hold a
tick, so the browser answers a fixed list (`web_runtime::agent::browser_gate`,
through `Agent::set_gate`): any other method is refused with
`UNAVAILABLE` and the reason, and `session.methods` lists only what it
answers.

| Answers | Refuses |
|---|---|
| `session.status`, `methods`, `claim`, `release`, `resume`, `wait`, `when`, `subscribe` | `session.pause`, `session.step`: the page's step loop can't hold the game inside a tick; read at ticks with `session.wait` |
| `world.count`, `query`, `object`, `breakable` | `render.*` but `render.stats`, and `frame.*`: captures and frame records are files or GPU readbacks; no screenshot yet |
| `input.pad`, `release`, `state`, `route`, `route.status`, `route.stop` | `input.record`, `replay`, `stop`, `list`, `log.read`, `trace.*`, `flight.*`, and `profile.*` but `profile.trips`, `faults`, `stores`, `counters`, `capture` and `gpu`: files or the native sampler |
| `sim.*`, `hs.*`, `ui.*`, `ai.*`, `pools.*`, `havok.*`, `collision.*`, `anim.*`, `actors.*`, `net.*`, `firefight.*`, `cheat.*`, `player.*` | `state.*`: machine snapshots are boot's |
| `features.list`, `load.timeline`, `log.read` (empty: the page installs no log subscriber), `rules.state`, `variants.quick`, `superbounce.state`, `superbounce.assist`, `game.menu`, `profile.trips`, `profile.faults`, `profile.stores` (the runtime's and the stores' counters, `add_runtime_methods`), `profile.counters`, `profile.capture`, `profile.gpu` (the frame-stats window and GPU timing, read in memory), `render.stats` (the renderer's counters: the display-rate loop, effects, uploads) | `host.*`, `live.*` and the rest: the native host's |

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
start for that transition publishes it. A checkpoint revert, a restore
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
thread never waits on a client.

**Host methods.** A host adds methods with `Agent::add_method(name,
Access::Read | Act | Claimed, f)` (answered between slices too, where the
method does not read guest memory) or `Agent::add_game_method` (answered
on the game's thread with guest memory at hand, at a tick boundary while
the game ticks).

## Live mirror

In [agent-api-session.md](agent-api-session.md#live-mirror).

## `session`: what is running and its clock

In [agent-api-session.md](agent-api-session.md#session-what-is-running-and-its-clock).

### Lab consent

In [agent-api-session.md](agent-api-session.md#lab-consent).

### Control

In [agent-api-session.md](agent-api-session.md#control).

### Window pause and frame step

In [agent-api-session.md](agent-api-session.md#window-pause-and-frame-step).

### Window screenshots

In [agent-api-session.md](agent-api-session.md#window-screenshots).

### Close the window

In [agent-api-session.md](agent-api-session.md#close-the-window).

### Resize the window

In [agent-api-session.md](agent-api-session.md#resize-the-window).

## `world`: what is in the level

In [agent-api-world.md](agent-api-world.md#world-what-is-in-the-level).

## `world.breakable`: broken glass

In [agent-api-world.md](agent-api-world.md#worldbreakable-broken-glass).

## `world.pools`

In [agent-api-world.md](agent-api-world.md#worldpools).

## `world.ai`

In [agent-api-world.md](agent-api-world.md#worldai).

## `net.replication`

In [agent-api-world.md](agent-api-world.md#netreplication).

## `actors.net`

In [agent-api-world.md](agent-api-world.md#actorsnet).

## `world.raw`: an object's bytes, before and after

In [agent-api-world.md](agent-api-world.md#worldraw-an-objects-bytes-before-and-after).

## `world.poke`: replace bytes in one object part

In [agent-api-world.md](agent-api-world.md#worldpoke-replace-bytes-in-one-object-part).

## `havok`: the physics world

In [agent-api-world.md](agent-api-world.md#havok-the-physics-world).

### `havok.agents`

In [agent-api-world.md](agent-api-world.md#havokagents).

### `havok.pair.set`

In [agent-api-world.md](agent-api-world.md#havokpairset).

## `superbounce`: the superbounce game type

In [agent-api-world.md](agent-api-world.md#superbounce-the-superbounce-game-type).

## `pogo`: Superbounce's Pogo Stick

In [agent-api-world.md](agent-api-world.md#pogo-superbounces-pogo-stick).

## `profile`: where a frame goes

In [agent-api-render.md](agent-api-render.md#profile-where-a-frame-goes).

## `render`: the frame and the pipeline

In [agent-api-render.md](agent-api-render.md#render-the-frame-and-the-pipeline).

### `render.frame`

In [agent-api-render.md](agent-api-render.md#renderframe).

### `render.stats`

In [agent-api-render.md](agent-api-render.md#renderstats).

### `render.capture_clip`

In [agent-api-render.md](agent-api-render.md#rendercapture_clip).

### Picture feed: `render.picture`

In [agent-api-render.md](agent-api-render.md#picture-feed-renderpicture).

### `render.marks`

In [agent-api-render.md](agent-api-render.md#rendermarks).

### `render.markers`

In [agent-api-render.md](agent-api-render.md#rendermarkers).

### `render.particles.refusals`

In [agent-api-render.md](agent-api-render.md#renderparticlesrefusals).

### `render.clouds`

In [agent-api-render.md](agent-api-render.md#renderclouds).

### `render.coop_look`

In [agent-api-render.md](agent-api-render.md#rendercoop_look).

### FrameScene checks: compare, capture, scene, parity, hashes

In [agent-api-render.md](agent-api-render-checks.md#framescene-checks-compare-capture-scene-parity-hashes).

## Load timeline

In [agent-api-host.md](agent-api-host.md#load-timeline).

## Game code: full speed or the slower start

In [agent-api-host.md](agent-api-host.md#game-code-full-speed-or-the-slower-start).

## Returning to the main menu

In [agent-api-host.md](agent-api-host.md#returning-to-the-main-menu).

## Loading a level

In [agent-api-host.md](agent-api-host.md#loading-a-level).

## Live session links

In [agent-api-host.md](agent-api-host.md#live-session-links).

## `host`: the process and its lobby

In [agent-api-host.md](agent-api-host.md#host-the-process-and-its-lobby).

### `host.perf`

In [agent-api-host.md](agent-api-host.md#hostperf).

### `host.metrics`

In [agent-api-host.md](agent-api-host.md#hostmetrics).

### `host.memory`

In [agent-api-host.md](agent-api-host.md#hostmemory).

### Finding a leak after the fact

In [agent-api-host.md](agent-api-host.md#finding-a-leak-after-the-fact).

### `host.audit`

In [agent-api-host.md](agent-api-host.md#hostaudit).

### `host.lobby`

In [agent-api-host.md](agent-api-host.md#hostlobby).

## `ui`: what the menus show

In [agent-api-host.md](agent-api-host.md#ui-what-the-menus-show).

### `ui.attract`

In [agent-api-host.md](agent-api-host.md#uiattract).

## `audio`: voice routing

In [agent-api-input.md](agent-api-input.md#audio-voice-routing).

### `audio.loops`

In [agent-api-input.md](agent-api-input.md#audioloops).

### `audio.meter`

In [agent-api-input.md](agent-api-input.md#audiometer).

### `audio.play`

In [agent-api-input.md](agent-api-input.md#audioplay).

### `world.object.animate`

In [agent-api-input.md](agent-api-input.md#worldobjectanimate).

### `recording.play`

In [agent-api-input.md](agent-api-input.md#recordingplay).

### `cinematic`

In [agent-api-input.md](agent-api-input.md#cinematic-play-a-cutscene).

## HaloScript state

In [agent-api-input.md](agent-api-input.md#haloscript-state).

### `hs.eval`

In [agent-api-input.md](agent-api-input.md#hseval).

## `input`: act like a player

In [agent-api-input.md](agent-api-input.md#input-act-like-a-player).

## `state`: machine snapshots

In [agent-api-input.md](agent-api-input.md#state-machine-snapshots).

## `edit` and hot `render`: live tag and shader changes

In [agent-api-edit.md](agent-api-edit.md#edit-and-hot-render-live-tag-and-shader-changes).

### Raw edits

In [agent-api-edit.md](agent-api-edit.md#raw-edits).

### Block moves

In [agent-api-edit.md](agent-api-edit.md#block-moves).

### Collision edits

In [agent-api-edit.md](agent-api-edit.md#collision-edits).

## Menu methods: settings, perf overlay, cheats

In [agent-api-edit.md](agent-api-edit.md#menu-methods-settings-perf-overlay-cheats).

## `editor`: a paired editor

In [agent-api-edit.md](agent-api-edit.md#editor-a-paired-editor).

## Bot combat

In [agent-api-sim.md](agent-api-sim.md#bot-combat).

## Bounce routes

In [agent-api-sim.md](agent-api-sim.md#bounce-routes).

## `player.goto`: drive the player somewhere

In [agent-api-sim.md](agent-api-sim.md#playergoto-drive-the-player-somewhere).

## `sim`: simulated players and direct state

In [agent-api-sim.md](agent-api-sim.md#sim-simulated-players-and-direct-state).

### Determinism

In [agent-api-sim.md](agent-api-sim.md#determinism).

### Object edits

In [agent-api-sim.md](agent-api-sim.md#object-edits).

### Placement edits

In [agent-api-sim.md](agent-api-sim.md#placement-edits).

### Live

In [agent-api-sim.md](agent-api-sim.md#live).

## Local Forge session

In [agent-api-modes.md](agent-api-modes.md#local-forge-session).

## Shared Forge session

In [agent-api-modes.md](agent-api-modes.md#shared-forge-session).

## Forge probes

In [agent-api-modes.md](agent-api-modes.md#forge-probes).

## Firefight

In [agent-api-modes.md](agent-api-modes.md#firefight).

## Rules scripts

In [agent-api-modes.md](agent-api-modes.md#rules-scripts).

## Game variants

In [agent-api-modes.md](agent-api-modes.md#game-variants).

## Sim matches

In [agent-api-modes.md](agent-api-modes.md#sim-matches).

## Theater transport

In [agent-api-modes.md](agent-api-modes.md#theater-transport).

## `anim`: the animation graph walk

In [agent-api-checks.md](agent-api-checks.md#anim-the-animation-graph-walk).

## `sim.arms`: the native-sim gate read

In [agent-api-checks.md](agent-api-checks.md#simarms-the-native-sim-gate-read).

## `collision`: the native collision world

In [agent-api-checks.md](agent-api-checks.md#collision-the-native-collision-world).

## Tick traces and the flight recorder

In [agent-api-checks.md](agent-api-checks.md#tick-traces-and-the-flight-recorder).

## Scripted scenarios with a verdict

In [agent-api-checks.md](agent-api-checks.md#scripted-scenarios-with-a-verdict).

## Test maps

In [agent-api-checks.md](agent-api-checks.md#test-maps).

## Content packages

In [agent-api-checks.md](agent-api-checks.md#content-packages).

## The tag store

In [agent-api-checks.md](agent-api-checks.md#the-tag-store).

## `lighting`: where each BSP's lightmaps come from

`lighting.state` (read, no params) says, per loaded BSP, what the loader
took at its load ([gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md),
"Install"): the bundle of the BSP's state hash, a stale bundle of its
structure, or the retail lightmap. `game::lightmap_state` answers it. The
game's process never bakes: a BSP that is not `bundle` carries
`bake_command`, the command that bakes it, which `lighting.rebake` runs
beside the game. `installed` says whether the
world bound the bundle it took (`ProgramSet::install_bundle`): a refused
bundle draws nowhere, under any Lightmaps or Lighting value. `drawn`
counts the last frame walk's world draws of lightmapped parts by the
light their lightmap stage drew, so a check of the Lightmaps and Lighting
rows reads what the frame drew, not what the loader took
([agent-api-render-checks.md](agent-api-render-checks.md#lightmap-source-of-the-world-draws)).

`dynamic` says whether Lighting Dynamic draws its live bounce and, if not,
why (`level_light::dynamic_prep`): `state` is `off` (Lighting is not
Dynamic), `preparing` (the bake of the live bounce file runs beside the
game; `percent` is its progress), `waiting`, `loading` (the file is there,
the world is taking it), `live`, or `unavailable` (`why`: no `h2` to bake
with, the bake failed, or the bundle has no sun), or `live_only` (the run
is held to live light only, or the game bakes nothing on its own).
Under Dynamic the game starts that bake itself, once a BSP, when the active
BSP has no `.h2lb` beside its bundle and the game bakes on its own
(`lighting.background_rebuild`, off by default; with it off `live_only` is
the state, `auto_bake` is false and `why` names the setting, until it is
turned on or a `lighting.rebake` is asked for) (the `lighting.rebake`
path, so the world reloads in place when it ends); there is no step to
run. `path` says which light
draws ([dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md),
"No bake"): `nobake` (the sky's sun and the sky term while the bake is
waited on), `blending` (the bounce fading in; `nobake_share` is the no-bake
look's share, 1 to 0 over a second), `ready`, `failed` (no bounce is
coming; the no-bake path stays) or `off`.

```json
{"bsps": [{"map": "ascension", "bsp": 0, "source": "stale",
           "why": "….h2lm was baked for another state (the lights or the recipe changed)",
           "hash": "<state hash>", "hash_error": null, "bundle_hash": "<the drawn bundle's>",
           "tier": "final", "path": "…/lightmaps/ascension-bsp0/<hash>.h2lm", "bytes": 52428800,
           "recipe": {"density": 2, "shade_density": 4, "sun_radius_deg": 0.27, "sky_gain": 1.0, "fill": 1.0,
                      "calibrate": "retail", "tier": "final", "texels_per_metre": null},
           "bake_command": "h2 lighting lightmaps ascension --bsp 0",
           "installed": true, "refused": null, "live_bounce_refused": null}],
 "rebake": {"ok": true, "why": null, "restart": {"ok": true, "why": null},
            "state": "running", "running": true, "map": "ascension", "bsps": [0], "bsp": 0,
            "phase": "transport traced; baking the pages", "percent": 50, "bsp_seconds_left": 610,
            "log_tail": ["lightmaps: ascension BSP 0: baking at standard", "…"],
            "error": null, "results": [], "retail_while_baking": [0],
            "note": "baking: retail lightmaps until done"},
  "drawn": {"retail": 0, "bundle": 2950, "bundle_live": 0, "sky": 0, "relight": 0},
  "live_bounce": {"surfels": 151000, "links": 7200000, "pages": 12, "reference": "solved",
                  "settled": true, "mode": "live", "phase": "settled", "passes": 51,
                  "lamps": 14, "lamp_taps": 88000, "clusters": 40, "sun_maps": 3, "attached": 1},
  "volumes": {"grid": [160, 90, 64], "grids": 1, "lights": 6, "history": true, "sun": true,
              "far_map": true, "aerial": false, "cloud_shadow": false, "vr": false}}
```

| Field | Is |
|---|---|
| `source` | `bundle`, `stale` or `retail`; `why` says why it is not `bundle` |
| `hash`, `hash_error` | the BSP's state hash, or why it could not be taken (then a bundle draws as `stale`) |
| `bundle_hash`, `tier`, `path`, `bytes` | the drawn bundle; null and 0 under `retail` |
| `bake_command` | for `stale` and `retail`: the command that bakes the BSP; null under `bundle` |
| `baking` | true while a rebake holds the BSP on retail lightmaps; `why` is then `baking: retail lightmaps until done` |
| `installed`, `refused` | whether the world bound the taken bundle, and why not; null with no bundle taken or before the BSP's upload says |
| `live_bounce_refused` | why the live bounce file beside the bundle was not taken (it does not read, it is another bundle's, the bundle names no sun); null when taken or none is there. Dynamic bakes such a BSP again ([dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md), "Before the bounce exists") |
| `drawn` | the last frame walk's world draws of lightmapped parts by source: `retail` (the page), `bundle` (sun shaded by the baked `V`), `bundle_live` (sun cast by the cascades, Dynamic), `sky` (Dynamic on a BSP with no bundle: the no-bake path, the sky term and the sky's sun), `relight` |
| `live_bounce` | the live solve of the drawn BSP under Lighting Evolved and Dynamic ([live-bounce.md](../../engine/native-render/lighting/live-bounce.md), [dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md)): its surfels, links and pages, `reference` (`solving` or `solved`), `settled` (no passes for a still sun and dials), `mode` (`live` under Dynamic, `alone` for the bounce view; under Evolved `drawn`, `alone` or `off` from `gi.bounce` and `gi.bounce.view`), `phase` (`reference`, `burst`, `trickle` or `settled`: wait for `settled` before a Dynamic capture), `passes` (full bounce passes since the install), the file's `lamps`, `lamp_taps` and `clusters`, and `sun_maps` drawn since the install, `attached` (the flashlights lit into the solve, at most 4); null when no BSP holds one or before its first Evolved or Dynamic frame |
| `volumes` | Dynamic's froxel grid in the last frame walk ([dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md#haze-and-shafts)): `grid` (columns, rows, slices), `grids` built, `lights` in the last grid, `history` (last frame's grid blended in), `sun` (the cascades bound), `far_map` (the live solve's whole-level sun map bound), `aerial` and `cloud_shadow` (the atmosphere's aerial-perspective volume and cloud shadow map bound, else neutral), `vr` (the last grid was a two-eye draw's); null before the BSP's first grid (Dynamic with `vol.on` 1 draws one) |
| `rebake` | the rebake beside the game: `ok` when `lighting.rebake` can run one (the game was started by `h2 play`, `h2 run` or `h2 serve`), else `why`; `restart.ok` when the `restart: true` fallback can (an `h2 play` offered it); then the bake: `state` (`idle`, `running`, `reloading`, `done`, `failed`, `cancelled`), `running`, `map`, `bsps`, `bsp` (the one baking), `phase`, `percent` (0 to 100, from the bake's phase and progress lines), `bsp_seconds_left` (the time the BSP baking said it has left, or null), `log_tail` (its last 12 output lines but the progress lines), `error`, `results` (each ended BSP: `baked`, `kept`, `no lightmap`, `failed`), `retail_while_baking`, `note` |

`lighting.rebake` (act, `{all?, bsp?, difficulty?, restart?}`) bakes the
stale and retail BSPs (`all`: every loaded one; `bsp`: that one) beside the
running game: `h2 lighting lightmaps` in a background child process, the
baked BSPs on retail lightmaps until it ends, then the new bundles swapped
in without a map reload
([gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md#rebake-from-the-game)).
It answers `{closing: false, started: true, map, bsps, commands}` at once;
follow the bake in `lighting.state`'s `rebake`. It refuses `BUSY` while a
bake runs, and `UNAVAILABLE` with the commands to run by hand when the game
was not started by `h2`. `restart: true` is the fallback that closes the
game: it hands the bake to the `h2 play` that started it, which bakes on
its terminal and starts the game again on the map (`difficulty` the one to
come back on); it answers `{closing: true, ...}` and refuses when no
`h2 play` offered the loop.

`lighting.rebake.cancel` (act, no params) stops the running bake: its
process is killed and its BSPs go back to what they drew before. It
answers `lighting.state`'s `rebake` with `cancelling: true`, and refuses
(`UNAVAILABLE`) when no bake runs.

`lighting.rebuild` (act, `{pause?}`) pauses (`true`) or resumes (`false`)
the rebuild at launch, the background bake of every disc map with no
lightmaps of its state; with no params it only reads. It answers
`lighting.state`'s `rebuild` (its state, the BSPs done of all, the map and
BSP baking, the percent and the seconds left) and refuses
(`UNAVAILABLE`) when no rebuild runs
([gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md#rebuild-at-launch)).

`lighting.reload` (act, `{bsp?, bsps?, pages?}`) rereads `<data>/lightmaps` after
a bake run beside the open game (`lighting.rebake` calls it when its bake
ends; Studio sends it when any of its bakes ends, with no button,
[light-lens.md](../../apps/studio/light-lens.md#bake)). The active BSP's
world reloads as a BSP switch does (`native_map_work::reload_bsp`): the
map stays loaded and the game keeps running, and the load takes the BSP's
state hash again, the recipe as it is now, the bundle of it, and the live
bounce (`.h2lb`) beside it, read again from disk, with a new live-bounce
schedule that starts with a burst. With no params the active BSP reloads
whatever it is; with `bsp` or `bsps`, only when the active BSP is one of
them, and the others take their bundle at their next load (`next_load`).
`pages` names the lightmap pages a bake rewrote, for a page-at-a-time
update (progressive pages): it is accepted and echoed in the answer as
`pages`, and today the active BSP's world reloads whole whatever it names;
the baker's file contract will let a page swap alone.

It answers `lighting.state` as it was when asked, with `reloading` (true
when the world reloads); the BSP's new record (`hash`, `bundle_hash`,
`source`) replaces it once its world publishes, so read `lighting.state`
again to see the new bundle. It refuses (`UNAVAILABLE`) with no BSP
loaded. The game's process bakes nothing.

## water: the packages' placed water

`water.state` (read, no params) answers what the last BSP load did with the `water` items of the package stack: `loaded`, `map` (bare), `looks` (the water looks the level's own pack has, by name: what a placed surface may name beside `plain`), `plain`, `placed` (surfaces the packages gave), `added` (laid into the level's water), `skipped` (each with why: a look the level lacks), `from` (`<package>:<source>` of each item read) and `problems` (a package or item that did not read).

`water.reload` (act, no params) loads the active BSP's world again so the water the packages hold now is the level's, as `lighting.reload` does: the old world keeps drawing until the new one is ready (`native_map_work::reload_bsp_swap`). It answers `water.state` as it was when asked with `reloading: true`, and refuses (`UNAVAILABLE`) with no BSP loaded. Studio sends it after each edit of the Water tool ([water.md](../../apps/studio/water.md)). The load itself reads the files ([water.md](../../engine/native-render/water.md), "Placed water"); `game_render::native_water_authored` is the game's side.

## Rules and limits

- Agents attach to a running game; a client never builds, relaunches or
  changes `H2_OPT`. A client that needs new code writes a test instead.
- Answers are small by default: counts first, details by id, paging
  everywhere.
- World reads happen between guest ticks inside a hook on the game's own
  thread, so a reply is one consistent moment. Reads from Rust are
  uncharged and invisible to the guest.
- Hooks on shared per-tick entry points need an explicit order, or the
  feature plan refuses to build; the `agent` feature declares its order
  against `lockstep`, co-op and telemetry.
- Text resolved from the user's disc (tag names, strings) is returned to
  the client and never written into the repository; tests use made-up
  names.
- Snapshots, captures, input logs, traces and flights live in the cache
  directory (`agent_proto::cache_dir`), never in the repository.
- Methods a method table names but this build does not register (an
  `input.*` method without XAPI input, `audio.voices` without
  DirectSound, `host.lobby.*` without the light host) are absent from
  `session.methods`.

## Evidence

Statements are **Code** (read from this repository, the path given) unless
labelled. Guest addresses are **E** (read from the retail XBE with `h2
disasm`) and are research points, not data. Tests that cover the page:
`crates/extensions/agent/src/exec/tests.rs` (wire, control, wait, deferred answers),
`crates/extensions/agent/src/sim/tests.rs` (`sim.*`, with the callees played by the
tests), `crates/extensions/agent/src/trace/tests.rs`, `crates/extensions/agent/src/havok.rs` and
`crates/extensions/agent/src/raw.rs` (synthetic guest memory), `crates/extensions/agent-proto`
(wire types), `crates/apps/boot/tests/feature_plan.rs` (the observer order),
`crates/extensions/agent/src/picture/tests.rs` and `exec/picture.rs`
(`render.picture` over a synthetic frame source),
`crates/extensions/game-render/tests/render_agent.rs` (`render.*`).

## Not verified

- Nothing here was checked by running the game unless a section says so:
  the tests above use fake readers, synthetic guest memory, synthetic pads,
  synthetic frames and a fake sampler.
- `ui.audit`, `ui.press` and the menu crawl against a live game. Their regression
  cases use synthetic memory, input and agent replies.
- `input.route` and the Ascension recipe against a running game.
- `state.*` against the real machine: the tests run over fakes.
- `sim.give`, `sim.spawn` and teleport against a running game: the callees
  are played by the tests.
- Lobby steps `invite` and `start` have not been pressed through by `sim`
  in a run.
- `render.frame`, `load.timeline`, `world.raw`, `havok.*` and the
  `trace`/`flight` recorder against a running game.
- `render.compare`, `render.capture`, `render.scene`, `render.parity`
  and `sim.hashes` against a running game.
- `render.picture` against a running game, and its readback's cost to the
  game's frame time: the tests use a synthetic frame source.
- `maps.test.*` against a running game: the build, the slot and the
  queued load ([test-maps.md](../../tools/scenario-edit/test-maps.md#not-verified)).
- Not provided: effect, projectile and particle counts; per-subsystem
  guest time; owner attribution of frame cost; kernel I/O seeks and cache
  hits in the load timeline; a widget-level HUD; setting a feature switch through the API; loading a named level
  other than a test map (`maps.test.load`).

## Behaviour probes

**Built.** A socket-enabled serve registers these five game methods under
`agent-probes`. Their names and wire types are in `agent-proto`'s `probe` module (`crates/extensions/agent-proto/src/probe.rs`); the implementation is `crates/extensions/agent/src/probe/`. Discover them with `session.methods`. The four acting
methods require a writable local/host session and a ticking game. Use a
single controller connection for a multi-call experiment. Object arguments
are full eight-digit hex datums, as returned by `sim.give`, `sim.spawn` or
a player's `world.query` row.

| Method | Request and result |
|---|---|
| `probe.weapon` | Give the weapon with `sim.give` and wait until it is held. Send `{"player":0,"object":"e1230042","ticks":60,"steps":[{"rt":1,"ticks":55},{"ticks":5}]}`. The initial sample and one row per subsequent tick contain first-magazine loaded/reserve counts, magazine state and heat. Each tick's `shots` lists barrel events and the projectiles launched by each. Each projectile has its datum, definition datum, applied cone in radians, barrel error fraction (`bloom`), direction vector and measured deflection in radians. Two trigger steps separated by a neutral step exercise two presses. A step with `"buttons":["x"]` exercises a reload. Every sample (`initial` and each row) also carries the weapon's trigger-side bytes: `overheated` (body `+0x16c` bit 1), `alt_barrel` (`+0x16e` bit 6) and `barrels`, the first two barrel records' `state`, `flags` (request and latch bits) and `burst` counter (a one-barrel weapon reports the second record as the body holds it); `unit` (the holder's handle) and `grenades` when the player has a unit: `selected` and `wanted` (`-1` none), `counts` (all four slots under the `halo3` movement model, slots 0 and 1 otherwise) and `throwing` (the slot of a throw in flight, `-1` none); and `store` when a game's store holds state, `{"weapon": {...}, "unit": {...}}` keyed by the report's name, read through the report seam (`sim_objects::steps::register_report`) so the engine names no game. A Halo 3 weapon has no store state (Halo 2's update fires it, so its trigger and barrel bytes are the ones above); the unit's `store.unit.h3_grenade` has `slot2`, `slot3` and `throwing` (it is absent until the unit has taken a spike or firebomb grenade); its `store.unit.h3_equipment` has `held_definition` and `charges` (its equipment slot, absent while empty) and `deployed` and `last_item` (the items it has deployed and the newest's handle), and reads a deployed item's handle with `item_kind`, `item_owner`, `item_age`, `item_trigger` and `item_fired` (docs/games/h3/equipment.md; `sim.give` an equipment `eqip` to a unit's feet, walk over it, then press the flashlight button (the control-flag bit the pad script sets with `black` on the default layout), and read the slot, `deployed` and the item before and after). New state is added at the end, so read by name. Each row's `commands` lists what the grenade step did in the tick for this weapon's holder, and each projectile the barrel kernel launched or refused for this weapon (`{"source":"weapon","what":"projectile 0x... of 0x... created"}\`, or why none was made); the kernel calls the projectile step directly, so a shot's `projectiles` list stays empty where it runs and `commands` is the reading: `{"source":"grenade","object":"e1230042","what":"pick"}` for each answer of the grenade step (`pick`, `pickup`, `throw start`, `release`, `drops`, `loadout`); grenade rows appear when the host calls the step. The result's `model` and `gaps` are as in `probe.move`; `gaps.unported` also lists the weapon and grenade steps' named answers (`kind` `weapon` or `grenade`). Fire, hold and release with `rt`, switch grenade (`white`) and throw (`lt`) with the pad script's buttons of the default layout. |
| `probe.animation` | Send `{"unit":"e1230043","path":["combat","rifle","ar","fire_1"],"overlay":false}`. The four strings are mode, class, weapon type and action. Set `overlay` for an overlay lookup. Returns the unit's graph datum/name, requested path, selected mode/class/type string IDs and names, inherited graph index, animation index, selected clip name and frame count. The native selector runs against the unit's current animation manager. This samples the answer to a state request without changing the unit's playing channel. |
| `probe.hit` | Send `{"projectile":"proj:weapons/assault rifle/bullet","target":"e1230043","from":[3,0,1],"to":[2,0,1],"ticks":12}`. Coordinates are world-space, or target node-local when `node` is supplied. The projectile starts at `from` and travels in the direction of `to` with the projectile definition's velocity and range. Optional `shield` sets the target's shield fraction at launch. Returns the first collision of this projectile, including kind, position, object datum, region, node and global material index. Object hits include vitality `before` and `after` as [body, shield]. `damage` contains the game's damage reports for the specified victim during that projectile's impact. A wall or a different victim is a reportable hit. A miss through the entire window is an error. Damage and shield preparation affect the world. |
| `probe.move` | Send `{"player":0,"ticks":90,"steps":[{"left":[0,1],"ticks":60},{"buttons":["a"],"ticks":1}]}`. Drives the player's biped (it needs a local controller and a unit) with the pad script through `input.pad`; steps are whole ticks and fit in `ticks` (1-290), and ticks after the script read a neutral pad. Returns `initial` and one row per tick: `tick`, `position`, `velocity`, `speed` (horizontal), `mode` (the physics mode byte), `airborne` (biped flag bit 0), `airborne_ticks`, and `ground_normal` (the ground support's normal, `null` with no support). Rows are read at the tick boundary, so a run under the `halo1`, `halo2` and `halo3` movement models compare row for row. Each row (and `initial`) also carries `control`, the unit's control input as the movement step reads it from the unit part of the body: `throttle` (forward, left, up), `desired_facing`, `desired_aim`, `aim` (vectors) and `flags` (the control flags word). Each row also carries `animation`, what the animation block plays (the clips a root motion is sampled from): `name_a` and `name_b` (the block's state names, string-id words in hex, to compare with a run under another movement model) and `mode_id` (`name_a` as a string id), and `channels`, three entries of `name` and `name_id`, `clip` (the word the sampler takes), `clip_name` (the playing clip's name in the unit's own graph, `null` for an inherited or empty clip), `frame`, `live` and `plays`; `null` for a body with no animation block. A string id is reported as `{word, length, index}`: the length is its top byte and the index the low 24 bits (the agent holds no string table, so the text is read from the map's string table by index). Each row also carries `weapon`: the held weapon's definition and its `class` (`weapon_class`, `+0x288`) and `type` (`weapon_name`, `+0x28c`) string ids, the class and type the animation lookup takes; `null` with no weapon held, `{unreadable}` if its memory cannot be read. Each row also carries `slide` for a biped a registered step moved by its pill (absent otherwise, and for a step that places the biped itself): `delta` (what the step asked, `velocity / 30`), `travelled` (what the pill moved), `hits` (each surface the move met: `normal`, `fraction` and, on a move cut short below half, `source`: `"structure"`, `{object, type, definition}` or `null`), `velocity_in` (the step's) and `velocity_out` (what the move left of it, the velocity written to the object). A biped with `velocity_in` set and `velocity_out` zero was stopped by a wall in `hits`; one with no hits and no `travelled` was not moved; one whose `velocity_out` is set but whose next row's velocity is zero lost it after the step. Each row also carries `children`: the objects attached to the biped (`handle`, `type`, and `collides`, bit 22 of the body state, which the step's collision queries take an object by; the queries ignore only the biped and its first child, so a later child with `collides` true is a surface the pill meets). Each row also carries `store` when a game's store holds state for the biped (absent under Halo 2's update): an object keyed by the store's name, `{"h3": {...}}` for a Halo 3 biped, read through the engine's report seam (`sim_objects::steps::register_report`) so the engine names no game. The `h3` fields are `mode` (`ground`, `airborne`, `dead`), `grounded`, `crouching`, `airborne_ticks`, `landing` and `landing_ticks`, `landing_kind` (`none`, `soft`, `hard`), `since_jump`, `no_ground_ticks`, `crouch_ticks`, `lunge_ticks`, `stun_ticks`, `recharge_ticks` and `shields` (`full`, `stunned`, `recharging`); and, once the step has run a tick on the biped, its last tick (`h3_sim::trace`, not saved): `step` (`ground`, `airborne` or `unported`, the last meaning Halo 2's movement ran the tick) with `step_reason` (the named answer when unported, else empty), `root_motion_x/y/z` (the animation sample per frame, forward, left, up), `throttle_x/y/z` (what the step read), `animation_velocity_x/y/z` (the root motion times 30 times the speed scale), `speed_scale`, `velocity_before_x/y/z` and `velocity_after_x/y/z`, and, only when the ground mode ran on ground it ports, `desired_velocity_x/y/z` and `desired_speed` (the horizontal length): the velocity the solve aimed for. A biped with `step` `ground` and a `desired_speed` above 0 but a `velocity_after` of 0 loses its speed after the solve; a `desired_speed` of 0 with a held `throttle` loses it before (the root motion or the speed scale). New state is added at the end, so read by name. The result's `model` is the match's movement model (`halo1`, `halo2`, `halo3`), and `gaps` is read after the last tick: `gaps.definition` lists the definitions that lack the model's data (`model`, `kind`, `definition`), and `gaps.unported` the named `Unported` answers the steps have given since game start (`model`, `kind`, `reason`). Fails if the biped is gone mid-capture. Moves the biped. |
| `probe.round` | Send `{}`. Returns the engine's round-start tick, per-player first applied control and first movement/fire ticks, and any observation error. Capture starts at map activation, so callers can ask after the countdown. Join player indices to `sim.player.list.clankers` to identify bots. |

Weapon, hit and move captures share one slot. Their window is 1–290 ticks. A
changed weapon, missing object, unreadable fields or discontinuous weapon
trace fails the request. Machine snapshots preserve round history and refuse
an in-progress capture. Take a snapshot before a destructive experiment and
load it afterwards.

The simulation hooks measure the barrel fire call at `0x104150`, the launch
call at `0x1052c5`, projectile collision at `0xfaa60` and its nested damage
report. The animation selectors are `0x1db170` and `0x1dbc80`, with entry
resolution at `0x1daea0`. The round observer uses the two non-neutral
per-player callers of `0xc6de0`. None of the probes requires rendering.

The [Halo 1 parity suite](../../games/h1-runtime/parity.md) drives these methods against
converted Blood Gulch and a30.

## Related

- [feature-engine.md](../../hooking/hooks/feature-engine.md): switches, hooks, native UI screens
- [high-framerate.md](../game/high-framerate.md): `lockstep` and `xapi::tap`
- [profiling.md](../../tools/perf/profiling.md), [gameplay-budget.md](../../live/sim-bench/notes/gameplay-budget.md)
- [level-boot.md](../../apps/app/level-boot.md), [checkpoints.md](../../runtime/checkpoints.md), [snapshots.md](../../runtime/snapshot/snapshots.md)
- [lab.md](../../apps/cli/lab.md): `h2 lab`, runs on a second Mac over SSH with replays and frame stats
- [hot-iteration.md](../../platform/hot-render/hot-iteration.md): `edit.*` and hot `render.*`
- [debug-menu.md](../debug-menu/debug-menu.md): the in-game debug menu, an in-process client of this API
- [sim.md](../../live/sim-bench/sim.md): sim mode and the match report
- [docs/live](../../live/): the Live service, the other reader of `live-telemetry`
