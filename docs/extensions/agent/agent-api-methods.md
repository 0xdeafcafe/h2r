# Game agent method index

Status: Built. Use `session.methods` for the methods registered in a running process.
Code: `crates/extensions/agent-proto`, `crates/extensions/agent`.
Switch: [Switches](../../runtime/switches.md).

[Back to Agent API: driving the running game without pixels](agent-api.md)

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
| `memory.state` | read | [`memory.state`](agent-api-world.md#memorystate) |
| `memory.tags` | read | [`memory.tags`](agent-api-world.md#memorytags) |
| `sim.pools` | read | [`sim.pools`](agent-api-world.md#simpools) |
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
| `render.record.start`, `render.record.status`, `render.record.stop` | read | [`render.record`](agent-api-render.md#renderrecord) |
| `render.coop_look` | read | [`render`](agent-api-render.md#render-the-frame-and-the-pipeline) |
| `render.compare`, `render.capture`, `render.scene`, `render.object`, `render.particles`, `render.sun_tiles`, `render.pick`, `render.lights.mask`, `render.flares`, `render.first_person`, `render.effects`, `render.target`, `render.view.current`, `render.head.current`, `sim.hashes` | read | [FrameScene checks](agent-api-render-checks.md#framescene-checks-compare-capture-scene-parity-hashes) |
| `render.spawn_view`, `render.view`, `render.flycam`, `render.head`, `head.testcard` | act | [FrameScene checks](agent-api-render-checks.md#framescene-checks-compare-capture-scene-parity-hashes) |
| `render.parity` | act | [FrameScene checks](agent-api-render-checks.md#framescene-checks-compare-capture-scene-parity-hashes) |
| `render.particles.refusals` | read | [`render.particles.refusals`](agent-api-render.md#renderparticlesrefusals) |
| `render.sun.coverage` | read | [Sun shadow coverage](agent-api-render.md#rendersuncoverage) |
| `render.cluster.info` | read | [Cluster lighting](agent-api-render.md#rendercluster) |
| `render.cluster.override`, `render.cluster.file` | act | [Cluster lighting](agent-api-render.md#rendercluster) |
| `render.clouds` | read | [`render.clouds`](agent-api-render.md#renderclouds) |
| `render.settled` | read | [Settled](agent-api-edit.md#settled) |
| `render.overrides`, `render.programs` | read | [`edit` and hot `render`](agent-api-edit.md#edit-and-hot-render-live-tag-and-shader-changes) |
| `render.reload`, `render.dump`, `render.param`, `render.toggle` | act | [`edit` and hot `render`](agent-api-edit.md#edit-and-hot-render-live-tag-and-shader-changes) |
| `render.passes` | read | [Render pass tree](agent-api-render-passes.md) |
| `render.pass.set`, `render.pass.reset`, `render.mode`, `render.sun`, `render.environment` | act | [Render pass tree](agent-api-render-passes.md) |
| `lighting.state` | read | [`lighting`](agent-api.md#lighting-where-each-bsps-lightmaps-come-from) |
| `lighting.rebuild` | act | [`lighting`](agent-api.md#lighting-where-each-bsps-lightmaps-come-from) |
| `lighting.reload` | act | [`lighting`](agent-api.md#lighting-where-each-bsps-lightmaps-come-from) |
| `water.state` | read | [`water`](agent-api.md#water-the-packages-placed-water) |
| `water.reload` | act | [`water`](agent-api.md#water-the-packages-placed-water) |
| `edit.map`, `edit.tags`, `edit.get`, `edit.changes`, `edit.paths` | read | [`edit` and hot `render`](agent-api-edit.md#edit-and-hot-render-live-tag-and-shader-changes) |
| `edit.set`, `edit.batch`, `edit.revert` | act | [`edit` and hot `render`](agent-api-edit.md#edit-and-hot-render-live-tag-and-shader-changes) |
| `edit.arena` | read | [Block moves](agent-api-edit.md#block-moves) |
| `world.instance.set`, `world.instance.remove`, `world.instance.clear` | act | [Live instances](agent-api-edit.md#live-instances) |
| `world.instances` | read | [Live instances](agent-api-edit.md#live-instances) |
| `world.patch.set`, `world.patch.stroke`, `world.patch.state`, `world.patch.remove`, `world.patch.clear` | act | [Live terrain patches](agent-api-edit.md#live-terrain-patches) |
| `world.patches`, `world.patch.at` | read | [Live terrain patches](agent-api-edit.md#live-terrain-patches) |
| `world.ground` | read | [Live terrain patches](agent-api-edit.md#live-terrain-patches) |
| `world.region.set` | act | [Incursion regions](agent-api-edit.md#incursion-regions) |
| `world.region.status` | read | [Incursion regions](agent-api-edit.md#incursion-regions) |
| `edit.collision.pairs` | read | [Collision edits](agent-api-edit.md#collision-edits) |
| `edit.collision.stage`, `edit.collision.commit` | act | [Collision edits](agent-api-edit.md#collision-edits) |
| `log.read` | read | [Reading the log](../../runtime/logging/logging.md#reading-the-log) |
| `load.timeline` | read | [Load timeline](agent-api-host.md#load-timeline) |
| `load.progress` | read | [Load progress](agent-api-host.md#load-progress) |
| `game.menu` | act | [Returning to the main menu](agent-api-host.md#returning-to-the-main-menu) |
| `game.load`, `game.levels` | act, read | [Loading a level](agent-api-host.md#loading-a-level) |
| `game.coming` | read | [Maps still to come](agent-api-host.md#maps-still-to-come) |
| `game.code`, `game.code.restart` | read, act | [Game code](agent-api-host.md#game-code-full-speed-or-the-slower-start) |
| `features.list` | read | [`session`](agent-api-session.md#session-what-is-running-and-its-clock) |
| `live.join.open`, `live.join.status` | act, read | [Live session links](agent-api-host.md#live-session-links) |
| `live.matchmaking.trace` | read | [Matchmaking transitions](agent-api-host.md#matchmaking-transitions) |
| `host.metrics`, `host.threads`, `host.memory`, `host.audit`, `host.perf` | read | [`host`](agent-api-host.md#host-the-process-and-its-lobby) |
| `host.memory.history`, `heap`, `gpu`, `diff`, `postmortem` | read | [Finding a leak after the fact](agent-api-host.md#finding-a-leak-after-the-fact) |
| `host.lobby.open`, `close`, `start` | act | [`host.lobby`](agent-api-host.md#hostlobby) |
| `host.lobby.state` | read | [`host.lobby`](agent-api-host.md#hostlobby) |
| `ui.screen`, `ui.campaign`, `ui.audit`, `ui.stack`, `ui.lobby.players`, `ui.lobby.tabs`, `ui.browser.filters`, `ui.attract` | read | [`ui`](agent-api-host.md#ui-what-the-menus-show) |
| `ui.press` | act | [Menu inspection and navigation](agent-api-host.md#menu-inspection-and-navigation) |
| `pointer.set`, `pointer.click`, `pointer.scroll`, `pointer.state` | act, act, act, read | [`pointer`](agent-api-input.md#pointer-the-menu-pointer) |
| `audio.voices`, `audio.requests`, `audio.listeners`, `audio.loops` | read | [`audio`](agent-api-input.md#audio-voice-routing) |
| `audio.meter` | read | [`audio.meter`](agent-api-input.md#audiometer) |
| `audio.pcm` | act | [`audio.pcm`](agent-api-input.md#audiopcm) |
| `audio.play` | act | [`audio.play`](agent-api-input.md#audioplay) |
| `effect.play` | act | [`effect.play`](agent-api-input.md#effectplay) |
| `recording.play` | act | [`recording.play`](agent-api-input.md#recordingplay) |
| `cinematic.list` | read | [`cinematic`](agent-api-input.md#cinematic-play-a-cutscene) |
| `cinematic.play`, `cinematic.stop`, `cinematic.skip`, `cinematic.point.set` | act | [`cinematic`](agent-api-input.md#cinematic-play-a-cutscene) |
| `unit.targets`, `unit.capture.status` | read | [`unit`](agent-api-input.md#unit-possess-and-capture) |
| `unit.possess`, `unit.ability`, `unit.release`, `unit.capture.start`, `unit.capture.stop` | act | [`unit`](agent-api-input.md#unit-possess-and-capture) |
| `hs.threads`, `hs.globals`, `hs.player_actions` | read | [HaloScript state](agent-api-input.md#haloscript-state) |
| `hs.calls` | read | [`hs.calls`](agent-api-input.md#hscalls) |
| `hs.faults` | read | [Errors retained by the current script VM](agent-api-input.md#hsfaults) |
| `hs.eval` | read | [`hs.eval`](agent-api-input.md#hseval) |
| `hs.swap` | act | [`hs.swap`](agent-api-input.md#hsswap) |
| `hs.stops`, `hs.step` | act | [`hs.stops` and `hs.step`](agent-api-input.md#hsstops-and-hsstep) |
| `input.pad`, `release`, `record`, `replay`, `stop` | act | [`input`](agent-api-input.md#input-act-like-a-player) |
| `input.state`, `input.host` | read | [`input`](agent-api-input.md#input-act-like-a-player) |
| `input.route`, `input.route.stop` | act | [Routes](agent-api-input.md#routes) |
| `input.route.status` | read | [Routes](agent-api-input.md#routes) |
| `state.save`, `load`, `list`, `drop`, `fork` | act (`list` read) | [`state`](agent-api-input.md#state-machine-snapshots) |
| `bots.stats` | read | [Bot combat](agent-api-sim.md#bot-combat) |
| `bots.timing` | read | [Bot timing](agent-api-sim.md#bot-timing) |
| `bots.add`, `bots.remove` | act | [Seating bots](agent-api-sim.md#seating-bots) |
| `incursion.status` | read | [Incursion encounters](agent-api-sim.md#incursion-encounters) |
| `incursion.encounter` | act | [Incursion encounters](agent-api-sim.md#incursion-encounters) |
| `bots.bounce_to` | act | [Bounce routes](agent-api-sim.md#bounce-routes) |
| `bots.bounce_status`, `superbounce.spots` | read | [Bounce routes](agent-api-sim.md#bounce-routes) |
| `player.goto`, `player.goto_cancel` | act | [`player.goto`](agent-api-sim.md#playergoto-drive-the-player-somewhere) |
| `player.goto_status` | read | [`player.goto`](agent-api-sim.md#playergoto-drive-the-player-somewhere) |
| `player.bot` | act | [`player.bot`](agent-api-sim.md#playerbot-a-clanker-plays-the-players-seat) |
| `player.bot_status` | read | [`player.bot`](agent-api-sim.md#playerbot-a-clanker-plays-the-players-seat) |
| `campaign.route` | read | [`campaign.route`](agent-api-sim.md#campaignroute-the-levels-waypoints). Each volume also gives its box: `corner`, `axes` (forward, left, up) and `size` along each |
| `campaign.waits` | read | [`campaign.waits`](agent-api-sim.md#campaignwaits) |
| `campaign.checkpoint` | read | [`campaign.checkpoint`](agent-api-sim.md#campaigncheckpoint) |
| `campaign.revert` | act | [`campaign.revert`](agent-api-sim.md#campaignrevert) |
| `player.mark`, `player.recall` | act | [Saved places](agent-api-sim.md#saved-places-playermark-and-playerrecall) |
| `player.appearance` | act | [The appearance](agent-api-sim.md#the-appearance-playerappearance) |
| `profile.view` | act | [The player overhead, for profiling](agent-api-sim.md#profileview-the-player-overhead-for-profiling) |
| `sim.ai.squads`, `sim.ai.place` | read, act | [AI squads](agent-api-sim.md#ai-squads-simaisquads-and-simaiplace) |
| `sim.bsp.switch` | act | [`sim.bsp.switch`](agent-api-sim.md#the-games-own-functions-teleport-give-spawn) |
| `sim.bsps` | read | the loaded and active BSP, the scenario's count and a pending switch ([agent-api-sim.md](agent-api-sim.md)) |
| `sim.vehicle.seats` | read | [Vehicle seats and entry labels](agent-api-sim.md#simvehicleseats) |
| `sim.*` | read or act | [`sim`](agent-api-sim.md#sim-simulated-players-and-direct-state) |
| `probe.spawns` | read | [Player starting locations](agent-api.md#probespawns) |
| `forge.status`, `forge.things`, `forge.doc`, `forge.log`, `forge.propose`, `forge.input`, `forge.tool`, `forge.look`, `forge.look.set`, `forge.status.monitors`, `forge.ground`, `forge.ground.build`, `forge.nav`, `forge.waves`, `forge.waves.test`, `forge.pieces` | read or act | [Local Forge session](agent-api-modes.md#local-forge-session) |
| `forge.capacity`, `forge.probe` | read, act | [Forge probes](agent-api-modes.md#forge-probes) |
| `firefight.state`, `firefight.kit` | read | [Firefight](agent-api-modes.md#firefight) |
| `firefight.command` | act | [Firefight](agent-api-modes.md#firefight) |
| `rules.state`, `rules.zones`, `rules.watch`, `rules.reload` | read, act | [Rules scripts](agent-api-modes.md#rules-scripts) |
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
| `store.status`, `store.imports` | read | [The tag store](agent-api-checks.md#the-tag-store) |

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
