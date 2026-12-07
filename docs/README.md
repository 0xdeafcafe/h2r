# Docs

```mermaid
flowchart LR
    disc[retail disc] --> formats
    disc --> lifter
    lifter --> runtime
    runtime --> graphics & audio & input
    formats --> engine
    engine --> game
    game --> halo1 & live
    editor --> formats & game
    perf -.-> runtime
```

| Area | Folder | Pages | Start here |
|---|---|---|---|
| Lifter | `lifter/` | 20 | [LIFTER.md](recompiler/README.md) |
| Runtime | `runtime/` | 33 | [BOOT.md](runtime/boot.md) |
| Input | `input/` | 6 | [input.md](platform/input/input.md) |
| Graphics | `graphics/` | 50 | [graphics.md](platform/gfx/graphics.md) |
| Audio and movies | `audio/` | 9 | [audio.md](platform/audio/audio.md) |
| Performance | `perf/` | 19 | [README.md](tools/perf/README.md) |
| Formats and tags | `formats/` | 22 | [map-format.md](formats/map/map-format.md) |
| Engine | `engine/` | 40 | [engine-map](retail/engine-map/README.md) |
| Game features | `game/` | 74 | [settings-menu.md](formats/settings/settings-menu.md) |
| Halo 1 | `halo1/` | 32 | [halo1 section](#halo-1-halo1) |
| Xbox Live | `live/` | 70 | [live.md](live/live.md) |
| Editor | `editor/` | 28 | [editor-guide.md](apps/studio/guide/editor-guide.md) |
| Development | `dev/` | 6 | [crate-structure.md](dev/crate-structure.md) |

The whole project starts at [ARCHITECTURE.md](ARCHITECTURE.md): goals,
targets, the pipeline and the crate table. [features.md](features.md) lists
every feature beyond the retail game with its state and its page, the
measured speed numbers and the roadmap. Dated reviews of the code are under
[Reviews](#reviews).

Every page below has a status line: built, partly built or a design. Pages
follow [meta/docs-style.md](meta/docs-style.md).

## Lifter: analysis, lifting and CPU semantics (`lifter/`)

- [LIFTER.md](recompiler/README.md) (**start here**): the lifter: x86 to IR to C11, the runtime contract, the validation plan. Where it and the code differ, the code wins
- [FLOAT.md](recompiler/float.md): what floating point the game uses (measured with `h2 fpstats`) and the correctness-first plan
- [FLOAT-ABI.md](recompiler/x87/float-abi.md): the x87 IR ops and `h2x87_v1_*` runtime helpers (`crates/recompiler/x87`), #MF included; read when touching x87 lowering
- [x87-native.md](recompiler/emit/x87-native.md): the guarded native binary64 x87 path, on by default (`H2_X87_NATIVE=0` disables it): range proof, status bits, fallbacks
- [x87-transcendentals.md](recompiler/x87/x87-transcendentals.md): the guarded 128-bit first pass for FYL2X, F2XM1 and the trig ops, and the table-driven FYL2X and F2XM1: guards and rules
- [sse-native.md](recompiler/emit/sse-native.md): guarded native SSE arithmetic, on by default (`H2_SSE_NATIVE=0` disables it): eligibility and range proof
- [simd.md](recompiler/simd/simd.md): bit-exact SSE1 reference semantics (`crates/recompiler/simd`), its C twin and how it is tested
- [oracle.md](recompiler/oracle/oracle.md): independent x86 instruction oracle on Unicorn (`crates/recompiler/oracle`)
- [sse-oracle.md](recompiler/sse-oracle/sse-oracle.md): SSE/MMX results measured on Rosetta 2 (`crates/recompiler/sse-oracle`)
- [cranelift-tier.md](recompiler/clif/cranelift-tier.md): Cranelift fast start, the background clang build and the shared module contract
- [wasm-tier.md](recompiler/wasmgen/wasm-tier.md): the WebAssembly backend, its import contract (`wasmgen-abi`) and the lift from XBE bytes in the browser
- [lowering.md](recompiler/lowering/lowering.md): the lowering decisions the back ends share (guest memory in place, direct calls) as recipes each one translates, and the runtime layout they read
- [dispatch-coverage.md](recompiler/analyze/dispatch-coverage.md): indirect-dispatch coverage of the campaign's main tables, and how to reproduce it
- [locate.md](recompiler/locate/locate.md): where every memory operand, indirect call and return of the lifted image can point, the residue with a reason per site, and the live in of each guest function Rust calls ([P0 and P1 residue](recompiler/locate/notes/2026-12-01-p0-p1-residue.md), [P2 residue](recompiler/locate/notes/2026-12-01-p2-residue.md), [live-in check](recompiler/locate/notes/2026-12-01-live-in-check.md)).
- [xdk-libraries.md](recompiler/symbols/xdk-libraries.md): how `h2 symbols` identifies statically linked XDK library code
- [BUILD-CACHE.md](recompiler/emit/build-cache.md): generated-source and object caches, locking, iteration builds, `H2_EMIT_TARGET`; read before changing the build
- [lift-pruning.md](recompiler/emit/lift-pruning.md): design for leaving out guest functions that Rust replaces outright and all that only they reach: the replaced list, reachability, the named stop
- Notes: [2026-11-29-perf-drive.md](recompiler/emit/notes/2026-11-29-perf-drive.md) (the ranked plan for faster, smaller builds), [2026-12-01-build-output.md](recompiler/emit/notes/2026-12-01-build-output.md) (what a clang build writes and keeps, by size), [2026-12-06-c-size.md](recompiler/emit/notes/2026-12-06-c-size.md) (what the generated C is made of, and shared lazy-flag formulas), [2026-12-07-cold-oz.md](recompiler/emit/notes/2026-12-07-cold-oz.md) (image code size by -O level and memory model; cold tier at -Oz), [2026-11-29-wasm-retail-boot.md](recompiler/wasmgen/notes/2026-11-29-wasm-retail-boot.md) (the retail XBE lifted to wasm and booted on the browser runtime), [build-perf.md](recompiler/emit/notes/build-perf.md) (build-time measurements behind the caches), [fp-census.md](recompiler/notes/fp-census.md) (floating-point census of the retail image), [not-adopted.md](recompiler/notes/not-adopted.md) (lifter experiments that lost), [precedents.md](recompiler/notes/precedents.md) (public lifter projects read), [x87-native.md](recompiler/emit/notes/x87-native.md) (guarded native x87 measurements), [x87-transcendentals.md](recompiler/x87/notes/x87-transcendentals.md) (guarded transcendental measurements)

## Runtime: booting and running the game (`runtime/`)

- [BOOT.md](runtime/boot.md) (**start here**): `h2 build` and `h2 run`, the boot runner's flags and environment, stopgaps, current state
- [logging.md](runtime/logging/logging.md): structured logging: levels, targets, `H2_LOG`, the `log.read` ring and the JSON lines file
- [switches.md](runtime/switches.md): every env var and `H2_FEATURES` switch left, one line each, and the experiments still waiting for a measurement
- [cli-tools.md](apps/h2-tools/cli-tools.md): `h2-tools`, the offline map, tag and script tools in a binary without the game; `h2 <tool>` runs it, `cargo h2-tools` builds only it
- [help.md](apps/cli/help.md): the one format of every `h2` and `h2-tools` command's help (`cli-help`), the grouped command list, and the tests that keep help and parsers in step
- [building.md](apps/cli/building.md): the root `justfile`: building every target (Mac, Apple TV, iPhone, Windows, Xbox) from your disc, `just doctor`, `maps=demo|all`
- [app.md](apps/app/app.md): the host shell, `h2 play`, `h2 play --follow` and `h2 play --watch` (`crates/apps/app`): flags, pacing, frame stats, embedded hosts (tvOS, iOS)
- [app-overlays.md](apps/app/app-overlays.md): app: the `--frame-stats` overlay and the watermark
- [app-follow.md](apps/app/app-follow.md): app: `h2 play --follow` and `--watch`
- [level-boot.md](apps/app/level-boot.md): `h2 play --level` / `H2_LEVEL`: start a campaign level or a local multiplayer game directly
- [kernel-imports.md](runtime/kernel/kernel-imports.md): work list of every kernel import Halo 2 uses, with signatures
- [scheduler.md](runtime/kernel/scheduler.md): kernel: the slice loop, the wake pass and its fixed wake order
- [2026-12-05-kernel-overhead-profile.md](runtime/kernel/notes/2026-12-05-kernel-overhead-profile.md): kernel scheduler overhead, from lab profile 0078
- [xapi.md](platform/xapi/xapi.md): which XAPI services are replaced (`crates/platform/xapi`) and which stay generated, native saves included
- [xapi-saves.md](platform/xapi/xapi-saves.md): XAPI: generated and native saves, the N: volume
- [xapi-inventory.md](platform/xapi/xapi-inventory.md): XAPI: runtime registration and the inventory of matched and inferred entries
- [storage.md](runtime/vfs/storage.md): the Xbox storage boundary (`crates/runtime/vfs`): volumes, FATX names, file semantics, map overrides
- [storage-writes.md](runtime/vfs/storage-writes.md): xbox storage: write metadata and write-behind
- [storage-nt.md](runtime/vfs/storage-nt.md): xbox storage: file objects, NT behaviour and kernel integration
- [background-work.md](runtime/background/background-work.md): work nothing on the frame waits for (nav meshes, film hashes, uploads) on threads below the game's priority, and the worker cap (`crates/runtime/background`, `H2_BACKGROUND_THREADS`)
- [agent-api.md](extensions/agent/agent-api.md): the agent API to the running game (`h2 serve`, `h2 agent`): UI and world views, profiling by owner, snapshots, input, overrides, sim matches and tick traces
- [agent-api-session.md](extensions/agent/agent-api-session.md): the agent API, the live mirror and `session.*`
- [agent-api-world.md](extensions/agent/agent-api-world.md): the agent API, the world, Havok and Superbounce views
- [agent-api-render.md](extensions/agent/agent-api-render.md): the agent API, profiling and `render.*`
- [web-play.md](apps/h2-web/web-play.md): h2r in the browser at live.forbes.red/halo2/ (the Live app's `/halo2/` route, `web/src/halo2/`, `crates/apps/h2-web`): reading a disc in a worker, the route, the build check and the Live deploy, the base path, and the plan for playing in the browser
- [web-intro.md](apps/h2-web/web-intro.md): Halo 2's intro movie on the room's TV while the game comes up (`web/src/halo2/intro.ts`, `introState.ts`): the race for its first frame, skipping at 100%, and the page's prompts by the input used last
- [web-room.md](apps/h2-web/web-room.md): the site's Xbox room (`web/src/halo2/room.ts`): the phases, the baked room and its console, the dashboard picture on the CRT, depth of field and quality tiers, the synthesised sound, the fallback stills, and the way in through the TV
- [web-room-tv.md](apps/h2-web/web-room-tv.md): the room's TV: playing the game from the couch or full screen (Tab, `, a pad's touchpad or View), its picture fed to the tube from the game's worker, the menu's aspect morphing between the TV and the site through the glass, and the light the picture throws on the room
- [web-room-build.md](apps/h2-web/web-room-build.md): rebuilding the site's Xbox room in Blender: the one command, its flags, the steps by hand, and how a rebuild keeps the owner's pictures
- [web-room-cover.md](apps/h2-web/web-room-cover.md): the room's game case cover and framed poster: `room_cover.py`'s drawing, the owner's own pictures (`room:cover`, `room:poster`), and the case's open lid and the disc's face
- [web-room-pads.md](apps/h2-web/web-room-pads.md): the room's Duke controllers: one on the bench for each pad on a port, its cable in the console's matching port, how one comes and goes, and `duke_import.mjs`
- [web-room-install.md](apps/h2-web/web-room-install.md): Halo 2's install as the TV's Audio CD player shows it: the four steps, the forward-only bar and their weights, each step's time (`installState.ts`)
- [web-runtime.md](runtime/web-runtime/web-runtime.md): the runtime in the browser: guest RAM in linear memory, the kernel stepped a frame at a time, the disc and saves through the page, the lifted module's side of the wasm contract, the browser's lifter and game worker, and the renderer's seam
- [2026-12-06-device-system-research.md](engine/sim-objects/notes/2026-12-06-device-system-research.md): Halo 3 and Halo 1 device tags against Halo 2's field by field, the Halo 2 device code still lifted, and the open choices for one native device system
- [2026-12-02-entry-store-reads.md](engine/sim-objects/notes/2026-12-02-entry-store-reads.md): the AI entries' and the callout seam's store reads visiting only what the guest wrote: 984 to 752 frames over 33 ms over twelve level starts
- [2026-12-02-browser-menu-profile.md](runtime/web-runtime/notes/2026-12-02-browser-menu-profile.md): the browser game on the menu against native clang: the renderer on the guest's worker holds it under real time, the lifted module runs at about native speed, and with no drawing it runs at 1.00x
- [web-network.md](runtime/web-runtime/web-network.md): the network in the browser: the worker's requests, WebSockets and WebRTC links, tickets, the Live HLE on one thread, the in-memory sockets and the tunnel client
- [web-content.md](runtime/web-runtime/web-content.md): files, content and saves in the browser: the disc reader, the baked content set, and the saves and settings kept between visits
- [web-input.md](runtime/web-runtime/web-input.md): input in the browser: pads, keyboard, mouse, focus and button icons from the page
- [wasm32-port.md](runtime/web-runtime/wasm32-port.md): the game crates on `wasm32-unknown-unknown`: per crate, what stops the build and what fails at run time, and the wasm32 check that keeps the clean ones clean
- [agent-api-render-checks.md](extensions/agent/agent-api-render-checks.md): the agent API, FrameScene checks and residual D3D work
- [agent-api-render-passes.md](extensions/agent/agent-api-render-passes.md): the agent API, the executed frame graph as a tree (`render.passes`) and its private Off/Solo switches
- [agent-api-host.md](extensions/agent/agent-api-host.md): the agent API, load timeline, `host.*`, lobby and `ui.*`
- [agent-api-input.md](extensions/agent/agent-api-input.md): the agent API, audio, HaloScript, input and `state.*`
- [agent-api-edit.md](extensions/agent/agent-api-edit.md): the agent API, `edit.*`, menu methods and the paired editor
- [agent-api-sim.md](extensions/agent/agent-api-sim.md): the agent API, bots, bounce routes, `player.goto` and `sim.*`
- [agent-api-modes.md](extensions/agent/agent-api-modes.md): the agent API, Forge, Firefight, rules, variants and Theater
- [agent-api-checks.md](extensions/agent/agent-api-checks.md): the agent API, `anim`, `collision`, traces, test maps and the tag store
- [agent-api-sandbox.md](extensions/agent/agent-api-sandbox.md): the agent API, `sandbox.apply`: reloading the game in play in another sandbox
- [2026-12-03-ui-tree-and-navigation.md](extensions/agent/notes/2026-12-03-ui-tree-and-navigation.md): the widget tree, focus and press paths behind a proposed `ui.current` read and `ui.act` intent actions, traced from the retail image and the existing readers
- [2026-12-02-view-swaps.md](apps/h2-web/notes/2026-12-02-view-swaps.md): switching views: what each swap waited on
- [2026-12-02-immersive-encoder-bench.md](extensions/game/notes/2026-12-02-immersive-encoder-bench.md): immersive VR hardware encode bench
- [2026-12-03-eye-stream-latency.md](extensions/game/notes/2026-12-03-eye-stream-latency.md): eye stream latency: the sidecar's frame delay
- [2026-12-03-first-person-rig-facts.md](extensions/game/notes/2026-12-03-first-person-rig-facts.md): first-person rig facts from the retail XBE and tags
- [2026-12-03-transition-state-row.md](extensions/game/notes/2026-12-03-transition-state-row.md): the `transition_state` loop row
- [2026-12-03-vr-hands-retail-facts.md](extensions/game/notes/2026-12-03-vr-hands-retail-facts.md): retail facts for the VR hands
- [2026-12-04-vr-frame-budget.md](extensions/game/notes/2026-12-04-vr-frame-budget.md): VR frame budget at 72 Hz
- [2026-12-05-vr-render-thread.md](extensions/game/notes/2026-12-05-vr-render-thread.md): VR render thread: where its time goes
- [2026-12-01-p4-residue.md](recompiler/locate/notes/2026-12-01-p4-residue.md): P4 residue over the retail image
- [2026-12-01-memory.md](engine/native-render/notes/2026-12-01-memory.md): object and light model memory
- [2026-12-01-vt-poisoned-in-game.md](engine/native-render/notes/2026-12-01-vt-poisoned-in-game.md): videoToolbox sessions die after one frame in the game's process
- [2026-12-03-05a-opening.md](engine/native-render/notes/2026-12-03-05a-opening.md): delta Halo's opening: CPU and memory
- [Parallel shader module loading](engine/native-render/notes/2026-12-05-parallel-shader-modules.md), [Cloud deck frame times](engine/native-render/notes/2026-12-06-clouds-decks.md), [Halo 3 particle evidence](engine/native-render/notes/2026-12-06-h3-particles-evidence.md), [Disc lightmap coverage](engine/native-render/notes/2026-12-06-lightmap-coverage.md), [Midship floor and VR body lighting](engine/native-render/notes/2026-12-06-midship-dark-floor.md), [Coagulation rebaked: the sunlit ground under retail](engine/native-render/notes/2026-12-07-coagulation-sunlit-dark.md), [Halo-style volumetric clouds](engine/native-render/notes/2026-12-07-halo-style-volumetric-clouds.md), [Dynamic and clouds optimisation pass](engine/native-render/notes/2026-12-07-dynamic-optimisation-pass.md), [A 3D sky and a sunset that sets](engine/native-render/notes/2026-12-07-3d-sky.md)
- [2026-12-01-browser-title-profile.md](engine/notes/2026-12-01-browser-title-profile.md): browser title screen: where the game thread goes
- [parity-scoreboard.md](engine/notes/parity-scoreboard.md): parity scoreboard
- [2026-12-01-menu-trips.md](runtime/notes/2026-12-01-menu-trips.md): the runner's trips on the main menu
- [2026-12-05-load-cpu-waits.md](runtime/notes/2026-12-05-load-cpu-waits.md): 05a menu to gameplay, launch to menu and the gameplay frame wait, ranked
- [2026-12-01-runner-trips.md](runtime/notes/2026-12-01-runner-trips.md): the runner's trips: the retail image's sites and the wasm boot
- [debug-menu.md](extensions/debug-menu/debug-menu.md): our in-game debug menu: an overlay over the game image, in the 8x8 font, over the same registries as `h2 agent` (built and unit tested, not yet seen in the game)
- [contract-thin-transfers-flat-ram.md](runtime/contract-thin-transfers-flat-ram.md): spec for the first recompiler-contract change: calls and host calls that stay off the runner, and one-instruction guest memory with a fixup table and card marking; why the opt-in flat RAM is slower; slices, gates and measurements (design only)
- [contract-thin-transfers-flat-ram-target.md](runtime/contract-thin-transfers-flat-ram-target.md): spec section 4: the flat memory model and the thin transfers
- [runner-trips.md](runtime/runner-trips.md): the runner's trips: every transfer it routes counted by why control came back to it, read on the host, in `retail_boot` and on the page's `pace:` line
- [block-clock-imprecise-faults.md](runtime/block-clock-imprecise-faults.md): the fault census (`profile.faults`: which guest memory faults need a precise exit), the block clock (the default; the scheduler counts planned block costs, not accesses) and imprecise memory faults (the default)
- [lab.md](apps/cli/lab.md): `h2 lab`: start levels on a second Mac over the LAN, build branches there, replay input recordings, fetch frame stats, profiles and logs
- [lab-bakes.md](apps/cli/lab-bakes.md): the lab: lightmap bakes on the lab Mac into its own data root (`h2 lab bake`)
- [lab-consent.md](apps/cli/lab-consent.md): the lab: player consent before a job, what happens when the player opens a game, memory limits
- [play-session.md](apps/cli/play-session.md): what `h2 play` leaves in `<data>/logs/play`: the console log and a summary with per-map shown fps, dropped frames, memory peak and gap counts (`h2 lab player-data` fetches them)
- [import.md](apps/cli/import.md): `h2 import`: one import per source (Halo 2, Map Pack, Halo 1, Halo 3), the picker, and the import `h2 play` does at start; what the disc folder holds, found by contents (Halo 2, Map Pack, Halo 1, Halo 3 discs; Halo PC, Custom Edition, h2x and Vista map folders) its fingerprint, the flags, the full-screen picker and the installs
- [lab-runs.md](apps/cli/lab-runs.md): the lab: the agent API on a run, own-data play, the dedicated System Link host, sim benchmarks, Theater runs, recordings
- The [agent API skill](../.claude/skills/h2-agent-api/SKILL.md) and [lab skill](../.claude/skills/h2-lab/SKILL.md) guide coding agents through live checks and remote runs.
- [checkpoints.md](runtime/checkpoints.md): the checkpoint save and revert acceptance test
- [sim.md](live/sim-bench/sim.md): headless bot matches, tuning comparisons and uploads to Clanker Training in Uplink
- [sim-match-setup.md](live/sim-bench/sim-match-setup.md): sim mode: the playerless host and start, the match file, rules scripts, Firefight, bot parameters
- [sim-metrics.md](live/sim-bench/sim-metrics.md): sim mode: the tally and report, the spatial trace, sim stores, shared guest RAM
- [sim-parallel.md](live/sim-bench/sim-parallel.md): sim mode: batches, arm swaps, Uplink watching, batches on hosts
- [sim-bounce.md](live/sim-bench/sim-bounce.md): sim mode: bounce practice, the drill, sweeps, site training, seam drops
- [sim-determinism.md](live/sim-bench/sim-determinism.md): sim mode: post-tick state hashes, finding the first differing state, bot navigation cost, host audit corpus
- [sim-rig.md](apps/boot/sim-rig.md): the played game's tick in a test process on a snapshot fixture, for one-function simulation checks
- [bounce-search.md](live/bots/training/bounce-search-fork.md): the forked bounce search: superbounce trials from a saved machine, the region that bounces on each seam and the seams ranked by ease
- [snapshots.md](runtime/snapshot/snapshots.md): machine snapshots for `state.save`/`state.load`: what state lives outside guest RAM, the file format, the quiescence rule
- [snapshots-state.md](runtime/snapshot/snapshots-state.md): machine snapshots: kernel and machine state, devices, the `state.*` wiring
- [snapshots-quiescence.md](runtime/snapshot/snapshots-quiescence.md): machine snapshots: the quiescence probe
- [cache-slots.md](runtime/cache-slots.md): the campaign cache-slot integration test
- [cache-slots-host-copy.md](runtime/cache-slots-host-copy.md): the host's payload copy and N: kept across launches
- [quest.md](apps/h2host/quest.md): design for Halo 2 running natively on the Meta Quest 3 (aarch64 Android, wgpu on OpenXR's Vulkan device, `H2_EMIT_TARGET=android`): build chain, risks, stages
- [tvos.md](apps/h2host/tvos.md): building and deploying to Apple TV (`ship/platform/tvos`, `H2_EMIT_TARGET=tvos`)
- [windows.md](apps/app/windows.md): cross-building the runtime and the game module as a Windows DLL from a Mac (`x86_64-pc-windows-msvc`)
- [linux.md](apps/app/linux.md): the Linux desktop `h2 play` (Buck2 build, Vulkan, XDG data, a prebuilt module on a machine without clang) and the Linux x86-64 game module (`libh2game.so`) the dedicated host runs
- [steamos.md](apps/app/steamos.md): playing on Linux and on a Steam Machine in Developer Mode through Buck (`//ship/platform/linux:play`, `//ship/platform/steamos:run`), the disc from `.buckconfig.local`
- [xbox.md](apps/uwp-host/xbox.md): the UWP app for an Xbox in Dev Mode, packaged, signed and deployed from a Mac (`ship/platform/xbox`, `H2_EMIT_TARGET=windows`)
- [title-updates.md](formats/map/title-updates.md): design for title-update XBEs (1.1 and later): what assumes the 1.0 image, the address-map plan; design only, the one built part is `h2 import-mappack` copying the Map Pack's update aside
- [title-updates-design.md](runtime/title-updates-design.md): title updates: version detection, the per-version address map, hook translation, testing
- [second-executor.md](runtime/second-executor.md): a second guest executor, the runtime building block the phantoms' action build runs on
- [ios.md](apps/h2host/ios.md): the iOS app: building, deploying and the touch controls (`ship/platform/ios`, `input::touch`)
- Notes: [2026-11-26-agent-api-detail.md](runtime/notes/2026-11-26-agent-api-detail.md) (the agent API pages' detail), [2026-12-03-atomic-continuation-scan.md](runtime/notes/2026-12-03-atomic-continuation-scan.md) (06b's AI and Havok spikes: the walk of the continuation pool at every transfer, and the count that replaced it, with the 12-level corpus), [2026-11-29-web-room-concept.md](apps/h2-web/notes/2026-11-29-web-room-concept.md) (the Xbox room's path-traced concept beside the built room), [2026-11-30-tv-handover.md](apps/h2-web/notes/2026-11-30-tv-handover.md) (the TV handover's offsets before and after the aspect's morph; getting the game's picture to the tube), [2026-11-30-tv-light.md](apps/h2-web/notes/2026-11-30-tv-light.md) (the TV's light read off its picture: the gain, and the room's levels before and after), [boot-log.md](runtime/notes/boot-log.md) (the boot milestone log), [sim.md](live/sim-bench/notes/sim-mode.md) (sim mode's speed-up estimate and per-process memory), [snapshots.md](runtime/snapshot/notes/snapshots.md) (snapshot quiescence probe runs), [steamos-boot.md](apps/app/notes/steamos-boot.md) (the first Steam Machine boot), [play-memory-cpu.md](apps/app/notes/play-memory-cpu.md) (a windowed game's memory by owner and CPU by thread)

## Development (`dev/`)

- [buck.md](dev/buck.md): the Buck2 build on Linux: the devenv shell, `.buckconfig.local`, the generated BUCK files (`scripts/update-buck.py`), Reindeer fixups, the SteamOS sysroot mode
- [build-speed.md](dev/build-speed.md): the Rust build and test loop: the dev profile, one test binary per crate (`tests/it.rs`), building many worktrees (target directories, the cache), `cargo xtask` (the affected packages, the test ledger, one nextest run per branch); the measurement plan and what is left
- [xbe-ci.md](dev/xbe-ci.md): the CI check of the generated C from the retail XBE alone: emit, the clang module at `H2_OPT=0`, emit's disc tests and a boot with no DVD
- [render-parity.md](dev/render-parity.md): `scripts/render-parity`: capture frames per map and view from a build, compare them with D3D-path reference frames (Git LFS, `docs/images/parity/`) into a worst-first report
- Notes: [2026-11-20-nightly-rust.md](dev/notes/2026-11-20-nightly-rust.md) (nightly Rust, Cranelift and `-Zthreads` timed against stable), [not-adopted.md](dev/notes/not-adopted.md) (developer tooling experiments that lost)

## Input (`input/`)

- [input.md](platform/input/input.md) (**start here**): XInput replacement, device model, backends, bindings and input timelines (`crates/platform/input`)
- [input-default.toml](input/input-default.toml): the default binding file; [input-menu-example.toml](input/input-menu-example.toml): an example input timeline
- [host-keyboard.md](platform/input/host-keyboard.md): host typing in the game's virtual keyboard
- [controller-layouts.md](platform/input/controller-layouts.md): the retail button layouts and the extra ones we add
- [button-icons.md](platform/input/button-icons.md): button glyphs that follow the device in use (Xbox 360, PlayStation, keyboard; `H2_ICONS`)
- [steam-controller.md](platform/input/steam-controller.md): Steam Controllers over raw HID, trackpad aim and haptics (`H2_STEAM_*`)
- [keyboard-charset.md](platform/input/keyboard-charset.md): design for extending the on-screen keyboard's characters (not built)

## Graphics (`graphics/`)

- [graphics.md](platform/gfx/graphics.md) (**start here**): D3D8 state and textures on wgpu (`crates/platform/gfx`): batching, merged passes, the pipeline cache; textures in [graphics-textures.md](platform/gfx/graphics-textures.md) (decode, the Xbox D3DFORMAT to wgpu table)
- Guest D3D reference: [d3d.md](graphics/d3d.md) (the guest-facing Direct3D 8 the game links and the native renderer replaces; no crate implements it), [entries](engine/render-bridge/guest-entries.md) (functions with address, convention, status), [device](graphics/d3d-device.md) (guest structures, state ordering, draws, clears, swap), [NV2A](graphics/d3d-nv2a.md) (fragments, registers, boot path), [visibility](graphics/d3d-visibility.md) (visibility tests and lens flares)
- [framescene.md](engine/frame-scene/frame-scene.md): design for `FrameScene` and a native renderer that owns the frame: the snapshot type, threads, 60/120 fps from two snapshots, the order D3D is cut and deleted, slices with tests and gates
- FrameScene slices: [0 to 2](graphics/framescene-slices-0-2.md) (agent methods, crates, stages), [3](graphics/framescene-slice-3.md) (opaque block, objects, lights, layer items), [4](graphics/framescene-layer-plan.md) (layer items), [5](graphics/framescene-late-passes.md) (fog, water, post), [6](graphics/framescene-owner.md) (carried census, sink, display owner), [7 to 10](graphics/framescene-display-rate.md) (the blend, the loop, fractional grids)
- FrameScene checks: [parity](graphics/framescene-parity.md) (corpus, pixel bar, hash gate), [measure](graphics/framescene-measure.md) (A/B, counters, run commands), [deletion](graphics/framescene-deletion.md) (the deletion table and risks)
- [retire-d3d.md](graphics/retire-d3d.md): design for retiring the guest D3D path: what the native stages leave on D3D by caller, what replaces each guest render subsystem, the slices and the zero-residual gate for deleting the guest D3D path
- retire-d3d slices: [R2](graphics/retire-d3d-r2.md) (transparents, effects, particles), [R5](graphics/retire-d3d-r5.md) (rest of a game view: fog, water, sky, layer 2), [R7](graphics/retire-d3d-menus.md) (menu-frame draws from the overlay, `scene_kept_ui_<kind>_<cause>`), [R8](engine/render-bridge/display.md) (`0x00223240` as the Rust frame step, the movie picture), [remainders](graphics/retire-d3d-remainders.md) (what is left on the guest's draws by counter, what R10 and R11 delete), [R1, the decal call](graphics/retire-d3d-decals.md) (the decal callback returns without its body, records drawn from the mode's template), [the decal decorators' draw](graphics/retire-d3d-decal-decorators.md) (`0x0004ebd0` draws BSP decal resources in sorted order), [the fog quad](graphics/retire-d3d-fog-quad.md) (the planar fog's screen quad `0x00025d50` drawn natively, its fan cut), [the fog fans](graphics/retire-d3d-fog-fans.md) (the second fog's fans `0x00025dc0`, a named panic until they have a native stage)
- [shaders.md](formats/shaders/shaders.md): NV2A vertex microcode, register combiners, fog and shadow maps to WGSL (`crates/formats/shaders`); [pixel](formats/shaders/shaders-pixel.md) (combiners, texture modes, HILO, COLORSIGN), [fog](formats/shaders/shaders-fog.md), [shadow maps](formats/shaders/shaders-shadow-maps.md), [testing](formats/shaders/shaders-testing.md) (test map, conformance coverage)
- [render-thread.md](engine/render-bridge/render-thread.md): the render thread: what the guest can observe
- Retail renderer reads: [render-loop.md](engine/engine/render-loop.md) (view and pass loops, the render-state list ported to Rust), [occlusion-culling.md](engine/engine/occlusion-culling.md) (object choice, the per-object skip point, the W-buffer scale), [layer-draw.md](engine/engine/layer-draw.md) (the layer draw and its entry loop, the `render-timing` breakdown)
- [hot-iteration.md](platform/hot-render/hot-iteration.md): live tag edits (`edit.*`) and hot WGSL overrides, parameters and toggles for the host renderer (`render.*`), without a rebuild or restart
- High resolution: [high-resolution.md](engine/native-render/post/high-resolution.md) (native and fixed output sizes, per-axis raster scaling, widescreen projection), [widescreen](engine/native-render/post/high-resolution-widescreen.md) (menu and HUD fit, gather lens, ocean grid), [prior art](engine/native-render/post/high-resolution-prior-art.md) (xemu and Halo-2-HD scaling)
- [stereo-single-pass.md](engine/native-render/stereo-single-pass.md): both eyes in one multiview pass (`stereo::single_pass`): wgpu's multiview on Metal, the eye block, what blocks each stage, what a two-eye draw computes once
- [water.md](engine/native-render/water.md): water surfaces: Halo 3's water shader ported game-neutral, tessellated, refracting, reflecting under the Reflections row (partly built)
- [native-renderer.md](engine/native-render/native-renderer.md): the native GPU renderer (`impl.render.native`, `crates/engine/native-render`): the frame, the stages and how a frame is checked; [admission](engine/native-render/native-renderer-admission.md) (`DrawAdmission`, external passes, refusals); [the map load](engine/native-render/world/native-map-load.md) (`render_bridge::map_load`: every stage's set in before the first game frame)
- [material-look.md](engine/native-render/material-look.md): per-material look dials (`material-look` content item): shader path globs with specular, gloss, reflection and glow gains, drawn under Evolved and Dynamic only
- Retail draw traces: [shader animation writes at draw time](engine/native-render/notes/2026-11-24-shader-constant-animation.md), [HUD shader selection and constant upload](engine/native-render/notes/2026-11-24-hud-shader-setup.md), [lens-flare draws](engine/native-render/notes/2026-11-24-lens-flares.md), [where the view snapshot draws](engine/native-render/notes/2026-11-27-snapshot-slot.md) (layers 18, 19 and 21 and the colour copy `0x000352e0`), [the particle setup's routines](engine/native-render/notes/2026-11-28-particle-routines.md), [map-load memory](engine/native-render/notes/2026-11-24-map-load-memory.md), [campaign frame time and retained render state](engine/native-render/notes/2026-11-24-campaign-frame-time.md), [D3D gap callers that still run](graphics/notes/2026-11-28-d3d-live-callers.md), [retail per-view writes against the one frame](engine/native-render/notes/2026-11-28-one-frame-audit.md), [state only the D3D path wrote](graphics/notes/2026-11-29-d3d-only-state.md); menu widget reads: [text](engine/native-render/notes/2026-11-24-menu-text.md), [scroll arrows and buttons](engine/native-render/notes/2026-11-24-menu-list-button.md), [model selection](engine/native-render/notes/2026-11-24-menu-model-selection.md)
- Stage 1, the world: [native-visibility.md](engine/native-render/world/native-visibility.md) (retire-d3d R4: every mode's clusters and objects, window frusta, light views), [native-world.md](engine/native-render/world/native-world.md) (the static world), [materials](engine/native-render/world/native-world-materials.md) (layer-3 translation and refusals), [live](engine/native-render/world/native-world-live.md) (display lightmaps, live editor edits), [walk](engine/native-render/world/native-world-walk.md) (stage 1b: other layers, the BSP scene walk), [render census](engine/native-render/world/render-census.md) (`h2 render-census`: what the renderer refuses, offline)
- Stage 2, objects: [native-objects.md](engine/native-render/objects/native-objects.md) (objects and skinning), [fade](engine/native-render/objects/native-objects-fade.md) (fade byte, shader flag bit 0), [first person](engine/native-render/objects/native-objects-first-person.md) (cut, items, effects, drops), [programs](engine/native-render/objects/native-objects-programs.md) (shading, lighting, render state, streams); [native-decorators.md](engine/native-render/objects/native-decorators.md) (BSP model decorators drawn instanced)
- [native-transparents.md](engine/native-render/world/native-transparents.md): native renderer stage 3: transparents
- [h1-shaders.md](engine/native-render/h1-shaders.md): design for Halo 1's nine shader groups drawn natively (one hand-written material family, tags stored as-is, the Xbox executable's draw code as the spec, slices)
- [h1-live-reflections.md](engine/native-render/h1-live-reflections.md): design for live reflections on Halo 1 levels at Reflections Planar and Full (water on the lake mirror, objects, first person and world on a per-view cube probe, the march where a pass can take it; Retail unchanged; slices)
- [h3-particles.md](engine/native-render/h3-particles.md): design for Halo 3 effects' particles, lights and decals (a new particle group, births in the sim, GPU ageing and draw on the Halo 2 particle stage; slices and open choices)
- Stage 4, lights: [native-lights.md](engine/native-render/lighting/native-lights.md) (lights and shadows), [constants](engine/native-render/lighting/native-lights-constants.md) (light constants, lights over the native world), [glow lights](engine/native-render/lighting/glow-lights.md) (glowing objects cast light under Evolved and Dynamic), [emitted lights](engine/native-render/lighting/emitted-lights.md) (plasma bolts and shield flashes), [flashlight spot](engine/native-render/lighting/flashlight-spot.md) (the flashlight lights its cone alone under Evolved and Dynamic)
- [native-light-gather.md](engine/native-render/lighting/native-light-gather.md): the light gather, the first-person lights, the object shadows and the light passes as Rust bodies (design, retire-d3d R3): the model, the guest state per step, the slices and their checks; [checks](graphics/native-light-gather-checks.md) (counters, tests, live checks, refusals)
- [texture-camera.md](engine/native-render/world/texture-camera.md): the texture camera: a second game view copied into target 0x12 for a cinematic screen
- [wide-shot.md](engine/native-render/world/wide-shot.md): the wide shot's cube faces drawn as immersive frames with swapped poses (`vr.capture` wide)
- [native-water-fog.md](engine/native-render/world/native-water-fog.md): native renderer stage 4b: water, fog and camouflage
- Stage 5, post and HUD: [native-post-hud.md](engine/native-render/post/native-post-hud.md), [frame](engine/native-render/post/native-post-frame.md) (where post and the HUD sit), [post](engine/native-render/post/native-post.md) (colour pass glow, admission, hooks), [screen effects](engine/native-render/post/native-screen-effects.md) (evaluator, plans, convolutions), [depth of field](engine/native-render/post/native-depth-of-field.md) (cinematic focus blur), [UI producers](engine/native-render/ui/native-ui-producers.md) (draw primitives, producers Rust reads), [HUD overlay](engine/native-render/ui/native-hud-overlay.md) (bitmaps, text, shader state, glyph pages), [menus overlay](engine/native-render/ui/native-menus-overlay.md) (bitmap widgets, fade, bars, loading screen, dialog blur)
- Shadows and effects: [native-shadows.md](engine/native-render/lighting/native-shadows.md) (caster enumeration, projection, the light graph), [native-shadow-layers.md](engine/native-render/lighting/native-shadow-layers.md) (layers 10, 11 and 14 from the gathered groups, design), [native-gels.md](engine/native-render/objects/native-gels.md) (shader gel quads through `DrawAdmission`), [native-particles.md](engine/native-render/objects/native-particles.md) (particles, contrails, beams, immediate effects), [native-decals-research.md](engine/native-render/objects/native-decals.md) (the dynamic decal path read from guest code)
- [vibey-lighting.md](engine/native-render/lighting/vibey-lighting.md): Vibey lighting (retail lighting plus a live sun and shadows, in the spirit of the 2003 E3 demo) on the native renderer over FrameScene (design): sun shadows from objects, the renderer's own choice of lights, shadows from every cone light, the sharp edge, the budget and the slices; retail light-path findings
- Vibey lighting parts: [target](graphics/vibey-lighting-target.md) (the look, sources, evidence labels), [sun](engine/native-render/lighting/vibey-lighting-sun.md), [lights](engine/native-render/lighting/vibey-lighting-lights.md) (choice, flashlight, first-person pass), [cones](engine/native-render/lighting/vibey-lighting-cones.md) (guest tiles and renderer cones), [setting](graphics/vibey-lighting-setting.md) (the Lighting row on the D3D path, `H2_LIGHTING`)
- E3 stencil research: [pstencil.md](engine/native-render/post/pstencil.md) (the Digsite E3 tag set's lights, and why shadows stay shadow maps), [pstencil-history.md](engine/native-render/post/pstencil-history.md) (how the cut stencil lighting worked and why it was cut; the look to tune against, §4)
- Notes: [vibey-lighting.md](engine/native-render/notes/vibey-lighting.md) (shadow-prototype timings, in-level Lighting runs, the budget arithmetic and the reading of Sev's shaders), [editor-guest-reads.md](engine/native-render/notes/editor-guest-reads.md) (which of the renderer's guest reads are tag data and which are run state), [decorator-stages.md](graphics/notes/decorator-stages.md) (the lightmap page a decorator samples and what engine-driven states need), [native-ab.md](graphics/notes/native-ab.md) (the all-native A/B record behind the native renderer defaults), [not-adopted.md](engine/notes/not-adopted.md) (removed render switches and experiments that lost), [pipeline-cache.md](engine/native-render/notes/pipeline-cache.md) (the unbounded pipeline-cache prewarm that ran out of memory at boot), [pipelined-render.md](engine/render-bridge/notes/pipelined-render.md) (pipelined rendering: census, prototype and measurements), [render-thread.md](engine/render-bridge/notes/render-thread.md) (render thread measurements), [scene-pass-timing.md](engine/native-render/notes/scene-pass-timing.md) (scene pass timing), [2026-11-28-effect-leaves.md](engine/native-render/notes/2026-11-28-effect-leaves.md) (what the lifted effect leaves draw, from the image), [Dynamic lighting: where slices 5 and 6 live in the code](graphics/notes/2026-11-30-dynamic-lighting-slices-5-6.md)
- More notes: [2026-11-pstencil-research](engine/native-render/notes/2026-11-pstencil-research.md) (pstencil research record: library, recovery, sources), [2026-12-03-gpu-stage-times](engine/native-render/notes/2026-12-03-gpu-stage-times.md) (GPU time per stage and graphics row on 06b at 1080p and 4K, and the particle stage's one compute pass), [gpu-ray-rate](engine/native-render/notes/gpu-ray-rate.md) (the light bake's GPU tracer: rays a second, from `h2 lighting rays`), [2026-12-05-gi-checkpoint-03a](engine/native-render/notes/2026-12-05-gi-checkpoint-03a.md) (live GI checkpoint's first disc run: 03a BSP 0, explained share and held-out error), [2026-12-06-h1-object-lighting](engine/native-render/notes/2026-12-06-h1-object-lighting.md) (Halo 1 Xbox object lighting routines against Halo 2's default arm on converted levels), [d3d-caches](graphics/notes/d3d-caches.md) (vertex cache measurements and visibility polling), [high-resolution-seams-and-text](graphics/notes/high-resolution-seams-and-text.md) (glyph filter, seam pixels and BSP crack survey), [live-gi-technique](engine/native-render/notes/live-gi-technique.md) (live GI technique costs and ray-query reads), [merged-passes](engine/native-render/notes/merged-passes.md) (merged-pass evidence), [native-objects-resources](graphics/notes/native-objects-resources.md) (shared program resource counts), [pipeline-compile-cost](graphics/notes/pipeline-compile-cost.md) (Metal pipeline compile cost), [pipelined-render-census](engine/render-bridge/notes/pipelined-render-census.md) (pipelined rendering: census and dependency tables), [pipelined-render-prototype](engine/render-bridge/notes/pipelined-render-prototype.md) (pipelined rendering: prototype, faults, measurements), [render-state-skip](engine/native-render/notes/render-state-skip.md) (render-state skip rates), [residual-callers](graphics/notes/residual-callers.md) (the callers left on D3D in a 16-bot game, read by caller), [shaders-corpus](formats/shaders/notes/shaders-corpus.md) (retail shader corpus counts)
- [relighting-review.md](engine/native-render/lighting/relighting-review.md): bake one lamp on the owner’s disc and compare three captures from a pinned frame
- [dynamic-lighting.md](engine/native-render/lighting/dynamic-lighting.md): design (investigation) for an opt-in live sun over the baked lightmaps: what lighting data the disc holds, the approaches with costs on an M3 at 4x, the offline lightmap split, what FrameScene carries, and the slices
- [dynamic-gpu-memory.md](engine/native-render/lighting/dynamic-gpu-memory.md): Lighting Dynamic's per-frame values in kept buffers written in record order (casters, local lights, clouds, volumetrics), no buffer or group a settled frame, and the `gfx.churn_*` probes that show it
- [dynamic-live-gi.md](engine/native-render/lighting/dynamic-live-gi.md): Lighting Dynamic with no baked ambient: live sky light from an atmosphere model tinted to the map's sky through baked sky visibility, every emitter and two to three bounces through the surfel solve, exposure in the light, froxel haze, sun shafts and lamp volumes, the dials, three slices (Bright Dynamic built; Atmosphere, Volumetrics), cost and memory targets
- [clouds-sun-fog.md](engine/native-render/lighting/clouds-sun-fog.md): what the viewport draws of the clouds, the sun under them and the fog: the one source of the layer, cover dimming the sun, low cloud as ground fog, which fog each Lighting draws, what Studio's preview feeds the game's graph
- [day-night.md](engine/native-render/lighting/day-night.md): the day cycle under Lighting Dynamic: `sun.time` on the map's world (planet, Halo ring or fixed), the sun's fade below the horizon, the moon as the night's light, the sky, fog and clouds following the true sun, the night's floor
- [sun-soft-shadows.md](engine/native-render/lighting/sun-soft-shadows.md): Dynamic's soft sun shadows: blocker search, penumbra filter, receiver plane, cascade blend and the terminator lift
- [live-sun-facing.md](engine/native-render/lighting/live-sun-facing.md): how Dynamic's bundle arm lights each texel with the live sun's facing (`render.sun`), the tangent frame it rebuilds and its limits
- [live-bounce.md](engine/native-render/lighting/live-bounce.md): the first sun's bounce following the live sun under Lighting Evolved, and the passes Dynamic shares: the `.h2lb` file beside a bundle, the frame-counted schedule, the sun map and passes, `gi.bounce` and `gi.bounce.view`
- [live-gi.md](engine/native-render/lighting/live-gi.md): design for the `dynamic` mode's indirect light computed every sim tick: the technique choice with costs on an M3 at 4x, wgpu's Metal ray queries as built, transport traced offline and relit live, the fit to the retail lightmap and the fill, objects, leaks and caches, the engine shared with Vibey lighting, the slices and the go or stop checkpoint
- [fit-tints.md](engine/native-render/lighting/fit-tints.md): the fit's tints: a placed light definition fits one strength in its `ligh` tag's colour and a glow one strength on its emission, so lamps light in their own colour in the bake and the live light
- [gpu-lightmaps.md](engine/native-render/lighting/gpu-lightmaps.md): design for a GPU bake of our own lightmaps (path tracing by wgpu compute, seconds per BSP on an M1 Max), the layered bundle on the retail charts that every Lighting mode draws, the `lightmap` package item, the sun and lights edited as patches in Studio with a live progressive re-bake, the agent API, and the slices
- [bake-cutouts.md](engine/native-render/lighting/bake-cutouts.md): the light bake's alpha-tested cutouts: palettised cutouts through the scene palette, the any-hit test on every ray, and a card's back face lit rather than a leak
- [gpu-paths.md](engine/native-render/lighting/gpu-paths.md): the lightmap bake's paths (step 5) as a wavefront on the GPU around the compute tracer, held to the CPU's paths with the same seeds
- [lighting-tiers.md](engine/native-render/lighting/lighting-tiers.md): design for the next step of the Retail, Vibey and Dynamic lighting tiers: a `shade` layer for sharp sun edges under a byte limit, leak and seam fixes in the bake, Vibey's look terms, Dynamic's candidates ranked by look for cost, the slices, and the in-game bake as an open decision ([bundle sizes](engine/native-render/notes/2026-12-06-bundle-sizes.md))
- [graphics-options.md](engine/native-render/post/graphics-options.md): design for the Graphics page's rows (Lighting: Retail, Evolved, Dynamic, which sets lightmaps, lights, shadows and contact shade; Reflections, Anti-Aliasing, Texture Filtering, a preset): techniques, stages, costs on an M3 at 4x, slices
- [glamour.md](engine/native-render/post/glamour.md): the Glamour row: a post layer of bloom, sun glare, a highlight shoulder and a mild grade, per eye, on by default
- [clouds.md](engine/native-render/post/clouds.md): the Clouds row (an experiment): a raymarched volumetric cloud layer over open skies, per map from its `clds` tag (with the `wrld` world tag), the same in both eyes, with its cost at 4K per eye

## Audio and movies (`audio/`)

- [audio.md](platform/audio/audio.md) (**start here**): the mixer behind DirectSound (`crates/platform/audio`): voices, ADPCM, mix bins, effects, output
- [dsp-effects.md](platform/audio/dsp-effects.md): the voice effects a sound's tag picks (filter, LFOs, the radio's distortion) and how the mixer runs them
- [spatial-output.md](platform/audio/spatial-output.md): positioned sounds as spatial objects through AVAudioEngine on macOS (head-tracked AirPods, multichannel)
- [dsound.md](platform/dsound/dsound.md): the guest-facing DirectSound shim (`crates/platform/dsound`): call sites, buffers, streams, audio stats
- [wma.md](platform/wma/wma.md): ASF demuxing and native WMAv2 decoding (`crates/formats/asf`, `crates/platform/wma`)
- [playstation-audio.md](platform/audio/playstation-audio.md): DualSense/DS4 speaker routing, mute button and microphone design
- [bink-hle.md](platform/bink-hle/bink-hle.md): the Bink player replacement (`crates/platform/bink-hle`): playback of the disc's `.bik` movies with sound, skip mode
- [movies.md](formats/movies/movies.md): optional Bink movie conversion with your own ffmpeg (`h2 movies`)
- [Gameplay sound gains](platform/audio/notes/2026-11-29-gameplay-gains.md) compares weapon, footstep, ambience and dialogue levels with the retail mixer.

## Performance (`perf/`)

- [README.md](tools/perf/README.md) (**start here**): where the frame rate stands, which doc answers which question, and the order to read them in
- [profiling.md](tools/perf/profiling.md): the profiler, timeline traces and benchmarks (`h2 profile`, `h2 bench`, `crates/tools/perf`, `crates/runtime/timeline`); test and bench knobs
- [guest-memory.md](recompiler/emit/guest-memory.md): guest memory accessors, the inline RAM path (`H2_FASTMEM`, on by default), direct calls, the one exit call, the lent view and runtime counters
- [sim-budget.md](live/sim-bench/sim-budget.md): the Waterworks and Lockout simulation tick budget: where an unrendered sim's main thread spends its time
- [sim-attribution.md](live/sim-bench/sim-attribution.md): every sample of that Waterworks sim given an owner, the runtime share split, and the rewrite phase order it implies
- [sim-10x.md](live/sim-bench/sim-10x.md): one sim match at 10 to 20 times real time: the Lockout budget, every lever ranked, the lanes, the ceiling of each step and the measurements that confirm or kill each
- [sim-10x-tier.md](recompiler/emit/sim-10x-tier.md): spec for the sim tier in the image: roots, journaled segments, the exact clock, call-outs and the fallback to the reference image
- [sim-10x-callouts.md](runtime/sim-10x-callouts.md): `ExecCtx::call_inline`: a Rust body calls lifted code in place and leaves to the runner only when the runner has work
- [sim-headless-skips.md](live/sim-bench/sim-headless-skips.md): what a headless sim still computes for a screen, a speaker or a local player, what the title already skips for a phantom roster, and each candidate skip classed for game state, films and the viewer
- [sim-phantom-build.md](live/sim-bench/sim-phantom-build.md): the phantoms' action build call by call, where its 1.15 ms goes, and the design that runs it on live RAM with an undo journal
- [sim-light.md](live/sim-bench/sim-light.md): RAM, disk and setup time per headless match: why mapped reads never fire in a sim, the levers ranked, and the lanes for a warm N:, frozen slots and lean reports
- Notes: [device-cost.md](perf/notes/device-cost.md) (D3D device CPU cost), [fastmem-proto.md](recompiler/emit/notes/fastmem-proto.md) (the Mach write-watch prototype), [gameplay-budget.md](live/sim-bench/notes/gameplay-budget.md) (where an in-level frame goes), [guest-memory.md](recompiler/emit/notes/guest-memory.md) (guest memory and runner measurements), [menu-budget.md](live/sim-bench/notes/menu-budget.md) (the main-menu frame budget), [steammachine-perf.md](live/sim-bench/notes/steammachine-perf.md) (the Steam Machine profile and the music hangs), [sim-10x.md](live/sim-bench/notes/sim-10x.md) (phantom-roster sim speeds and the Lockout budget arithmetic), [not-adopted.md](tools/notes/not-adopted.md) (performance experiments that lost)

## Data formats and tags (`formats/`)

- [map-format.md](formats/map/map-format.md) (**start here**): the cache file (v8) format and the `map` reader; read before the tag docs Also [map-format-records.md](formats/map/map-format-records.md).
- [map-builder.md](formats/map/map-builder.md): writing whole maps from a tag set (`map::build`): layout, fixups, retail round trips
- [tag-schema.md](formats/tags/tag-schema.md): tag layouts inferred from every retail map; relocating any retail tag (`tags::schema`), shuffle proof, coverage
- [tag-definitions.md](formats/tags/tag-definitions.md): typed tag definitions (`tags::defs`): every field named or an explicit unknown span; decode, encode, defaults, diff; disc round trip and coverage per group; scenery rebuilt with no template bytes
- [source-formats.md](formats/tags/source-formats.md): a converted tag's source format marker (`TagFormat`: `bipd·h1`, `bipd·h3`): the tag file's flags, the store, the image's format table, the simulation's lookup
- [tag-repo.md](formats/tags/tag-repo.md): the loose tag repository: one position-independent file per tag (`tags::repo`), `h2 tags extract` / `h2 tags build`, variants, rebuild proof
- [low-detail-region.md](formats/tags/low-detail-region.md): the low-detail region a build from loose tags lays: each bitmap copy's pictures cut from its own map's region, a picture no region holds a named error
- [animation.md](formats/tags/animation.md): animation graphs (`jmad`) and frame decompression (`h2 anim`)
- [bitmaps.md](platform/assets/bitmaps.md): bitmap tags to textures and PNG (`crates/platform/assets`, `h2 bitmap`)
- [collision.md](formats/tags/collision.md): collision and physics model tags (`h2 collision`)
- [effects.md](formats/tags/effects.md): the effects family (`effe`, `prt3`, `pmov` and more; `h2 effect`)
- [fonts.md](formats/font/fonts.md): packed bitmap fonts and the text rasteriser (`crates/formats/font`, `h2 font`)
- [haloscript.md](formats/hs/haloscript.md): HaloScript syntax, builtins and decoding (`crates/formats/hs`, `h2 hs`)
- [lighting.md](formats/tags/lighting.md): level lighting, lightmaps and atmosphere
- [localization.md](formats/tags/localization.md): string IDs and localized text
- [mopp.md](formats/mopp/mopp.md): Havok MOPP code in structure BSPs: the engine's opcodes, a query model, and the writer (`crates/formats/mopp`)
- [objects.md](formats/tags/objects.md): object tags (`obje` family, `hlmt`, `itmc`, `vehc`; `h2 object`)
- [pathfinding.md](formats/tags/pathfinding.md): AI pathfinding data in structure BSPs, and generating it from collision (`crates/formats/pathfind`)
- [shader-instances.md](formats/tags/shader-instances.md): shader instance, template and pass tags (`shad`, `stem`, `spas`)
- [sound.md](formats/tags/sound.md): sound tags (`snd!`, `ugh!`) and `h2 sound`
- [xenos-ucode.md](formats/xenos-ucode/xenos-ucode.md): the Xbox 360 Xenos shader microcode disassembler (`crates/formats/xenos-ucode`): control flow, ALU, fetch, the XDK container
- [xma.md](formats/xma/xma.md): the pure-Rust XMA2 decoder (`crates/formats/xma`) and where Halo 3 keeps its sounds
- [structure-bsp.md](formats/tags/structure-bsp.md): render model and structure BSP geometry, lightmaps, and the viewer
- [ui.md](formats/tags/ui.md): user-interface tags (`wgit`, `wgtz`, `wigl`, `skin`) Also [ui-validation.md](formats/tags/ui-validation.md), [ui-classes.md](formats/tags/ui-classes.md).
- Notes: [2026-11-24-facial-sequences.md](formats/tags/notes/2026-11-24-facial-sequences.md) (the engine read of a sound's facial sequence), [asset-variants.md](formats/tags/notes/asset-variants.md) (a store's variants by group as files and as assets), [2026-11-29-mcc-tag-names.md](formats/tags/notes/2026-11-29-mcc-tag-names.md) (MCC tag names adopted into the definitions)

## Engine (`engine/`)

- [engine-map](retail/engine-map/README.md) (**start here**): the whole retail executable by subsystem: the fifteen groups, who calls whom with weights, the main loop, the tick order, the system table and who owns which globals
  - Groups: [AI](retail/engine-map/ai.md), [HaloScript](retail/engine-map/haloscript.md), [Physics/Havok](retail/engine-map/physics.md), [Animation](retail/engine-map/animation.md), [Objects/units/weapons/vehicles](retail/engine-map/objects.md), [Collision](retail/engine-map/collision.md), [Effects](retail/engine-map/effects.md), [Players/input/camera/FP](retail/engine-map/players.md), [Game engine](retail/engine-map/game-engine.md), [Network](retail/engine-map/network.md), [UI/HUD](retail/engine-map/ui.md), [Render front-end](retail/engine-map/render.md), [Sound](retail/engine-map/sound.md), [Cache/tags/IO/pools/shell](retail/engine-map/shell.md), [Maths/CRT/XDK](retail/engine-map/xdk.md): each group's entry points, key functions, globals, calls in and out and the data it hands over
  - [formats.md](retail/engine-map/formats.md): the engine map's data layouts: collision and physics models, UI tags, animation graphs, effects, objects and shaders
  - Notes: [2026-11-30-engine-map-graph.md](retail/notes/2026-11-30-engine-map-graph.md) (the graph measurements behind the map: group sizes, call pairs, how to repeat them)
- [feature-engine.md](hooking/hooks/feature-engine.md): the feature engine: Rust subsystems at clean boundaries, hooks, settings; what is built and what is design
- [guest-layout.md](hooking/guest-layout/guest-layout.md): `crates/hooking/guest-layout`: guest structure offsets and globals, the `impl.*` switch table, hook point shapes
- [anim-sampling.md](engine/sim-anim/anim-sampling.md): animation sampling in Rust (`sim-anim`), native only: the contract, the decoded clips and the disc sweep
- [skeleton-walk.md](engine/engine/skeleton-walk.md): `bd090`'s skeleton walk (node records to node matrices) as one Rust call, `sim_anim::build_matrices`
- [markers.md](engine/engine/markers.md): `b8d30`'s marker lookup (the group scan `1d8f00` and the transform fill `1d8f50`) as one Rust call, `sim_anim::model_markers`, native only
- [palette.md](engine/engine/palette.md): the first-person bone palette of `16760c` (the identity fill and the model-node overlay) as one Rust call, `sim_anim::palette`, native only
- [animation-manager.md](engine/sim-anim/animation-manager.md): channel advance, graph lookup, preload and selector fallback
- [unit-pose.md](engine/engine/unit-pose.md): the unit pose entry, aim channels, angle projection, overlay callouts and return-site fallback
- [first-person-filters.md](engine/engine/first-person-filters.md): the first-person seat and weapon-slot update `166d75`, including the inline axis filter `11eed0`
- [sim-effects.md](engine/sim-effects/sim-effects.md): phase 6 effects, particles, contrails and decals ports, always installed, and their parity arm
- [object-functions-native.md](engine/sim-objects/object-functions-native.md): object function exports another game evaluates with its own formulas (flag bit 31), and Halo 1's evaluator behind the seam; research in [the note](games/h1/objects/notes/2026-12-07-h1-function-evaluator.md)
- [object-update.md](engine/sim-objects/object-update.md): the object update's contracts read from the lifted code (callouts, flag setters, register liveness) and how the phase 3 bodies, native only, keep them
- [object-update-bodies-core.md](engine/sim-objects/object-update-bodies-core.md): the object update bodies of slices 0, 1, 3 and 4 (walks, function values, post-update shell)
- [object-update-bodies-types.md](engine/sim-objects/object-update-bodies-types.md): the bodies of slices 8, 11, 5 and 6b (damage, small types, lights, unit state)
- [object-update-bodies-units.md](engine/sim-objects/object-update-bodies-units.md): the bodies of the unit, weapon, vehicle and biped updates
- [object-update-liveness.md](engine/sim-objects/object-update-liveness.md): register liveness over every object update entry and call site
- [sim-review.md](engine/sim-review.md): typed simulation state and the experimental leaf compiler contract
- [sim-tier-experiment.md](recompiler/emit/sim-tier-experiment.md): the sim-tier experiment: the tick's leaves compiled under a looser contract (`emit::sim`), checked against the interpreter and timed against the hand ports
- [sim-tier-writes.md](recompiler/emit/sim-tier-writes.md): a static census of every store the game tick can make
- [README.md](engine/engine/README.md): contracts for the engine functions rewritten in Rust (`crates/engine/engine`) and their differential tests, indexing [datum_new.md](hooking/guest-layout/datum_new.md), [tag_get_checked.md](hooking/guest-layout/tag_get_checked.md), [locale_string_id_find.md](hooking/guest-layout/locale_string_id_find.md), [memory_pool.md](retail/memory_pool.md) and the HaloScript VM, [hs_vm.md](formats/hs/hs_vm.md)
- [shadow-exec.md](runtime/lifted/shadow-exec.md): native-port differential tests and the shared `lifted` crate
- [havok-world-design.md](engine/havok-world-design.md): phase 5's end state and route: the Havok step, library and glue as Rust under the `World`'s row 11 over a `Space` of retail-layout bytes; data ownership, the twelve slices with sizes and oracles, float rules, the resume sites and arms that must go, the perf target and risks (design; slice HV1 built)
- [havok-runtime.md](engine/sim-havok/havok-runtime.md): how the retail game keeps its Havok world in guest memory: world, islands, bodies, shapes, contacts, agents
- [collision-queries.md](engine/sim-collision/collision-queries.md): the always-installed native collision world: entries, contract and bail reasons
- [notes/2026-12-03-collision-cache-churn.md](engine/sim-collision/notes/2026-12-03-collision-cache-churn.md): under AI waves the collision world flushed every tick and decoded every shape again, before and after the byte compare
- [collision-queries-entries.md](engine/sim-collision/collision-queries-entries.md): the per-entry contracts of the collision queries (E, F, G, H, I, J) and the sphere pretest
- [asset-store.md](tools/workspace/asset-store.md): the asset store (slices AS1 to AS5 built, not run on the disc): every disc tag extracted once into a shared, deduplicated store; levels assembled from it as images and extents; assets by hash; mods as packages of patches and new assets; `LevelId`
- [asset-store-packages.md](tools/workspace/asset-store-packages.md): how packages lay over the asset store, conflicts, and level identity on the network and in films
- [asset-store-plan.md](engine/asset-store-plan.md): the asset store's risks, build slices, decisions and evidence
- [sim-ownership.md](engine/sim-ownership.md): designated blocks, one owner per range of the sim arena behind the page table's permission bits, chosen from `h2 graph weigh`'s time, traffic and separation figures (design)
- [h1-physics.md](games/h1/physics.md): design for Halo 1 vehicles and bipeds moving by Halo 1's own physics, hand-ported to a native sim system (tags kept as-is, Havok for object contacts only, the Xbox executable on the interpreter as the oracle, slices)
  - [notes/2026-12-06-h1-physics-census.md](games/h1/notes/2026-12-06-h1-physics-census.md): every disc `vehi` type word, `phys` radius sign and point counts, `bipd` flags, and the vehicle update's reads on the oracle rig
- [h3-bipeds.md](games/h3/bipeds.md): design for Halo 3 bipeds (Spartan, Elite) moving, taking shields and taking damage by Halo 3's own maths, hand-ported from the Xbox 360 executable to a native sim system and chosen per biped by the `bipd·h3` format marker (the `bipd` engine extension, what stays Halo 2's, tests, slices, open choices); research in [the note](games/h3/notes/2026-12-06-h3-bipeds-research.md) and [the ground solve](games/h3/notes/2026-12-06-h3-bipeds-ground-solve.md)
- [2026-12-06-h3-damage-maths.md](games/h3/notes/2026-12-06-h3-damage-maths.md): the Halo 3 damage routines (amount, shield, body, table, update) with every operand and fused site, read from the XEX
- [h3-weapons.md](games/h3/weapon-sim.md): design for Halo 3 weapon kinds Halo 2 lacks (the Spartan laser's charge trigger, sword charge, lock-on times, four grenade slots with the spike and firebomb grenades and their HUD) as a `·h3` engine extension plus native Rust behaviour, with open choices and slices; research in [the note](games/h3/notes/2026-12-06-h3-weapons-research.md)
- [devices.md](engine/sim-objects/devices.md): design for one native device system for Halo 1, 2 and 3 over Halo 2's `mach` and `ctrl` layout, an end-byte extension and renamed flag bits for `·h3` tags, `·h1` per-tick values, a native terminal, and the slices in port order; slice 1 (tags, reader, converter) written; research in [the note](engine/sim-objects/notes/2026-12-06-device-system-research.md)
- [sim-rewrite.md](engine/sim-rewrite.md): plan for rewriting the simulation as Rust subsystems (not built), with the phase specs [sim-rewrite-collision.md](engine/sim-collision/sim-rewrite-collision.md) (phase 2), [sim-rewrite-objects.md](engine/sim-objects/sim-rewrite-objects.md) (phase 3) and [sim-rewrite-havok.md](engine/sim-havok/sim-rewrite-havok.md) (phase 4), whose contract page is [havok-step.md](engine/sim-havok/havok-step.md), with the collide phase in [havok-collide.md](engine/sim-havok/havok-collide.md), the integrate phase in [havok-integrate.md](engine/sim-havok/havok-integrate.md) the structure polygon in [havok-structure.md](engine/sim-havok/havok-structure.md) and the convex agent (separated pairs, the closest-feature query, contact points) in [havok-convex.md](engine/sim-havok/havok-convex.md); phase 1 is [sim-rewrite-phase-1.md](engine/sim-rewrite-phase-1.md), the subsystem sketches are [sim-rewrite-sketches.md](engine/sim-rewrite-sketches.md) and the tick driver is [sim-rewrite-tick.md](engine/sim-bridge/sim-rewrite-tick.md)
- [sim-render-split.md](engine/sim-bridge/sim-render-split.md): design for a simulation that never depends on rendering: each render-to-sim coupling, where it moves, its proof, the slices, and the end of exact mode and the reference copy (built)
- [sim-world.md](engine/sim-world/sim-world.md): the native simulation's `World`: salted slot pools, canonical save and restore, the incremental hash and the shared RNG (`sim-world`)
- [tag-store.md](engine/sim-tags/tag-store.md): the simulation's typed tag store (`sim-tags`): Rust structs generated from the tag definitions, decoded by tag index through a byte source, dropped by epoch or tag write, with a ratchet on raw `tag_data` reads
- [netgame-equipment.md](engine/engine/netgame-equipment.md): the netgame equipment spawner's state sized by `map::limits::Limits` (255 entries, retail 100): the five state routines in Rust, the object's entry byte read unsigned
- [world-teardown.md](engine/engine/world-teardown.md): design for the world's teardown and rebuild as Rust: the 68-row lifecycle table and its four drivers, physics' teardown, rebuild and pressure eviction step by step, what each store needs, and the lanes (the drivers are built)
- [sim-world-design.md](engine/sim-world/sim-world-design.md): the end state of the simulation (typed stores per subsystem, the system schedule and its store sets, the seams to guest memory) and the migration order, slice by slice (design)
- [lifted-to-rust-map.md](engine/sim-bridge/lifted-to-rust-map.md): what the build still lifts, by subsystem with counts and sizes, the Rust crate each part ends in, what is deleted without a port, and the order (design)
- [overlay.md](engine/overlay.md): what we run on top of the retail executable, per group: Rust, hooked, lifted, pruned and host-answered code, the seams between them and the gaps (built)
- [translated-tier.md](apps/cli/translated-tier.md): hybrid porting: `h2 graph cut` scopes a cluster, `h2 graph brief` prints its port brief, a rewrite tool plumbs cut calls, guest calls and fields, agents write the logic, tick parity proves it before the prune (partly built)
- [decal-builder-port.md](engine/sim-effects/decal-builder-port.md): the plan to port the decal builder island under `0x17ee20` to Rust: its 18 functions, state ownership, the cut, the proof and the lane split (design)
- [ai-port-plan.md](engine/sim-ai/ai-port-plan.md): the AI port: the function census, the `Ai` store's records, the seams with units, HaloScript, objects and Havok, and six leaf-first lanes with their entries and briefs (design)
- [ai-boundary.md](engine/sim-ai/ai-boundary.md): where the AI port ends: every AI subsystem by lifted, Rust and dropped KB, its seam calls and tangle, three boundaries, the recommended one (senses and routes in Rust, decisions and actions retail) and its 27 lanes (design)
- [notes/2026-11-30-ai-boundary.md](engine/sim-ai/notes/2026-11-30-ai-boundary.md): the AI boundary measurements from the graph: per-subsystem KB, written-but-unhooked functions, seam and tangle counts (note)
- [notes/2026-12-03-ai-waves-callouts.md](engine/sim-ai/notes/2026-12-03-ai-waves-callouts.md): AI waves under 06b's overhead view, what a port's callout cost and the per-call numbers before and after the storeless and watched callouts (note)
- [effects-parts.md](engine/sim-effects/effects-parts.md): the effects phase of the tick in Rust: the effect walk, the damage part arm compared with the guest, decal, light and lens flare parts as scene events (`sim-effects`, `sim-bridge`)
- [sound-sim.md](engine/sim-sound/sound-sim.md): the native sound simulation, the Rust sound table on every run: sounds as records with end ticks computed from the tag, no voice state, the host mixer fed from events (`sim-sound`, `sim-bridge`)
- [sound-instances.md](engine/sim-sound/sound-instances.md): design for the Rust sound instance table: admission and its RNG order, owners, looping sounds, the shared clip decoder, the mixer feed and the staged DirectSound cut (not built)
- Notes: [2026-11-21-engine-vtables.md](engine/notes/2026-11-21-engine-vtables.md) (the retail game engines' vtables and the slots that make rules), [2026-11-22-script-scoring-and-roles.md](formats/rules/notes/2026-11-22-script-scoring-and-roles.md) (the carriers' scoring sites, Juggernaut's role and Oddball's ball return, for script games), [2026-11-23-round-start-and-player-quit.md](formats/rules/notes/2026-11-23-round-start-and-player-quit.md) (the round reset and the player-left notice that deliver `on round_start` and `on quit`), [2026-11-28-players-phases-map.md](engine/sim-players/notes/2026-11-28-players-phases-map.md) (what the players_before and players_after systems cover, and their seams), [2026-11-27-next-round.md](formats/rules/notes/2026-11-27-next-round.md) (the round end with the game going on, behind `next_round`), [2026-11-27-forge-spawner-rows.md](extensions/forge/notes/2026-11-27-forge-spawner-rows.md) (the netgame item state and spawn weighing behind Forge's Spare clips and Weight, and what Place at start needs), [2026-11-27-sound-events-parity.md](engine/sim-sound/notes/2026-11-27-sound-events-parity.md) (the sound events switch off against on, identical over a Firefight run), [feature-engine.md](hooking/hooks/notes/feature-engine.md) (feature engine and engine contracts evidence), [2026-12-05-hook-entry-cost.md](hooking/hooks/notes/2026-12-05-hook-entry-cost.md) (what the guest thread pays to cross from lifted code into Rust hooks and back) Detail and lists: [2026-11-26-object-update-detail.md](engine/notes/2026-11-26-object-update-detail.md) (the object update, in detail), [2026-11-28-ai-function-list.md](engine/sim-ai/notes/2026-11-28-ai-function-list.md) (the AI function list), [2026-11-29-ai-census.md](engine/sim-ai/notes/2026-11-29-ai-census.md) (every AI function by port lane and height, and the behaviour table), [2026-11-28-sim-guest-calls.md](engine/sim-bridge/notes/2026-11-28-sim-guest-calls.md) (every call the native sim still makes into game code, by how often a tick makes it), [2026-12-05-guest-tick-ranking.md](engine/sim-bridge/notes/2026-12-05-guest-tick-ranking.md) (the guest thread's frame on Delta 05a, ranked by subsystem from `sample` captures), [2026-11-29-render-front-end-holders.md](engine/notes/2026-11-29-render-front-end-holders.md) (who holds the render front-end in the lift), [2026-11-30-crash-census.md](engine/notes/2026-11-30-crash-census.md) (the named crashes a normal game can reach)

## Game features and enhancements (`game/`)

- [settings-menu.md](formats/settings/settings-menu.md) (**start here**): the in-game settings screens (Video, Voice, pause menus), FOV, the settings schema and `h2 settings`; how Halo 2's own settings screens work
- [settings-menu-screens.md](formats/settings/settings-menu-screens.md): The pause menu, voice, profile and field-of-view screens, and settings as a schema.
- Notes: [2026-11-27-firefight-sky-materials.md](formats/firefight/notes/2026-11-27-firefight-sky-materials.md) (sky materials of the retail maps), [2026-11-27-insertion-pod-donors.md](formats/content/notes/2026-11-27-insertion-pod-donors.md) (which campaign maps hold the insertion pod, and the kit's pods on Coagulation and Zanzibar)
- [teabag.md](extensions/game/teabag.md): teabags in every game (two crouches over a fresh body), the `Teabag` event and the Incel medal for a game without one
- [vr-head-look.md](extensions/game/vr-head-look.md): the VR head-look offset: a view-only (yaw, pitch) turn of one local player's drawn camera (`render.head`); aim, movement and netcode never see it
- [vr-menu-panel.md](extensions/game/vr-menu-panel.md): VR menus as a world-locked panel with the menu frame as its texture and a controller laser that drives the UI cursor (`game_vr::menu_panel`)
- [vr-grunt-carry.md](extensions/game/vr-grunt-carry.md): the left hand catches, carries and throws a living Grunt (`sim_objects::biped::carry`, `grunt_carry_glue`)
- [pogo-stick.md](live/superbounce/pogo-stick.md): Superbounce's Pogo Stick: a weapon of our own in three looks built from the `pogo` package (`content/pogo/`) into each multiplayer map, the secondary weapon by a script option, carried on the ground and ridden in the air with a trick for each bounce of a chain, the chase camera, `pogo.state` and `pogo.test`
- [superbounce.md](live/superbounce/superbounce.md): how a superbounce happens: a landing in a floor crease next to a seam, the Havok push, the forced-crouch and crouch-height code, per-tick traces on Ascension; the scan for spots in a map's collision (`h2 superbounce scan`); the bounce medals (design)
- [superbounce-traces.md](live/superbounce/superbounce-traces.md): superbounce: the traces behind the rules
- [superbounce-spots.md](live/superbounce/superbounce-spots.md): Where bounces and crouch spots are in the map geometry.
- [superbounce-game-type.md](live/superbounce/superbounce-game-type.md): The superbounce game type: targets and the second bounce.
- [superbounce-guide.md](live/superbounce/superbounce-guide.md): The approach guide, the HUD options, the hold-X fall assist, the flight model and what is open.
- [superbounce-landings.md](live/superbounce/superbounce-landings.md): Charge, crouch spots, landings, floor marks, lock-on and how spots are verified.
- [superbounce-ghosts-medals.md](live/superbounce/superbounce-ghosts-medals.md): Ghost runs, the medals, recording and the bounce view.
- [aim-assist.md](extensions/game/aim-assist.md): the Aim Assist setting (Auto, Default, Strong, Very Strong), the weapon and globals fields it scales at map load
- [adding-ui.md](extensions/game/adding-ui.md): how to add UI as tag data in a content package (screens, retail edits, setting rows, data feeds, checks and previews), and the migration of runtime list classes to retail classes
- [ui-builder.md](extensions/game/ui-builder.md): the UI builder for native screens: pages as pure state machines, one `View` drawn offline from the disc, layout checks, the fidelity loop against game captures
- [ui-builder-dialogs.md](extensions/game/ui-builder-dialogs.md): The modal dialog, panel texts and the Dialog kind.
- [ui-builder-settings-dialog.md](extensions/game/ui-builder-settings-dialog.md): The settings dialog, the value picker, a page header, Game Setup picture and description, Quick Options and behaviour.
- [ui-builder-yaml-editor.md](extensions/game/ui-builder-yaml-editor.md): Screens in YAML, the design system, the layout gallery, editing in the editor and retail-screen fidelity.
- [ui-screens.md](extensions/game/ui-screens.md): the UI kit for list screens of ours: ids, input, previews, the checklist
- [ui-primitives.md](engine/ui-prim/ui-primitives.md): UI primitives (design): widgets a package composes from engine base draw ops and data points, placed on a menu screen or the HUD; how to add one, the examples, the Studio surface and the build slices
- [ui-in-maps.md](extensions/game/ui-in-maps.md): our screens as generated `wgit` tags in the mainmenu and shared maps, listed in the `wgtz`, cached by disc map and docs hash
- [hud-kit.md](tools/hud-kit/hud-kit.md): the HUD kit (design): what Halo 2's HUD is made of (widgets, messages, training prompts, colours, fonts, anchors), HUD elements of ours drawn by the game's own HUD code, `h2 hud preview` and its checks, the superbounce HUD rebuilt on it
- [hud-kit-how-it-works.md](tools/hud-kit/hud-kit-how-it-works.md): The mechanism: how the kit builds and draws the HUD.
- [hud-kit-preview-superbounce.md](tools/hud-kit/hud-kit-preview-superbounce.md): The preview and the checks, and the superbounce HUD built on the kit.
- [hud-kit-readout-interfaces.md](tools/hud-kit/hud-kit-readout-interfaces.md): The superbounce readout, the scripted objective HUD, interfaces, rules, evidence and the build plan.
- [player-appearance.md](extensions/game/player-appearance.md): the local player's model, colours and emblem as settings, put on the player through the game's profile path
- [skulls.md](extensions/game/skulls.md): campaign skulls per profile, the skulls menu, and our own skulls
- [skulls-model.md](extensions/game/skulls-model.md): skulls: the model picture and gold and silver skulls
- [skulls-modes.md](extensions/game/skulls-modes.md): Where each effect lives, and how skulls work in multiplayer and Firefight.
- [skulls-ours.md](extensions/game/skulls-ours.md): The skulls we add, and what is not verified.
- [community-gametypes.md](formats/variants/community-gametypes.md): community classics (Zombies, SWAT and more) as extra built-in game variants
- [game-options.md](extensions/game/game-options.md): game variant options retail doesn't allow (no-weapon starts, instant respawn, gravity) and names with any character (design)
- [game-options-extension.md](extensions/game/game-options-extension.md): The option extension.
- [game-options-names-tests.md](extensions/game/game-options-names-tests.md): Names with any character, tests and open items.
- [maps.md](formats/content/maps.md): map packages, patches applied at load, separate mod slots, and Live downloads
- [maps-new-maps.md](formats/content/maps-new-maps.md): New maps and the Map Pack.
- [maps-sharing.md](formats/content/maps-sharing.md): Sharing map layers through Live.
- [maps-saving.md](formats/content/maps-saving.md): Saving packages from the editor, and what is not verified.
- [test-maps.md](tools/scenario-edit/test-maps.md): test maps from recipes (spawn grid, weapon range, superbounce patch...), built from the disc and loaded through the agent API's `maps.test.*`
- [bots.md](live/bots/bots.md): Clanker navigation, beliefs, personality, phantom seats, appearance, player options, and Clankermatch
- [bots-appearance.md](live/bots/bots-appearance.md): bots: Clanker appearance and Live player options
- [bots-perception-navigation.md](live/bots/navigation/bots-perception-navigation.md): Perception and navigation
- [bots-navigation.md](live/bots/navigation/bots-navigation.md): bots perception navigation: navigation, traversal, belief and pace (3.2)
- [bots-decision-aim.md](live/bots/aim/bots-decision-aim.md): Decisions, aim and emotes
- [bots-aim.md](live/bots/aim/bots-aim.md): bots decision aim: aim, the aim net and the emote layer (3.4, 3.5)
- [bots-weapons-objectives.md](live/bots/bots-weapons-objectives.md): Weapons and objectives
- [bots-glitches.md](live/bots/navigation/bots-glitches.md): Glitches
- [bots-bounce-practice.md](live/bots/training/bots-bounce-practice.md): Practising and driving bounces
- [bots-vehicles-firefight.md](live/bots/bots-vehicles-firefight.md): Vehicles and Firefight
- [bots-local-slots.md](live/bots/phantoms/bots-local-slots.md): Way in 1, local slots
- [bots-phantom-peers.md](live/bots/phantoms/bots-phantom-peers.md): Way in 2, phantom peers
- [bots-phantom-peers-pad.md](live/bots/phantoms/bots-phantom-peers-pad.md): bots phantom peers: phantom audio, the action from a pad and ping
- [bots-phantom-runtime.md](live/bots/phantoms/bots-phantom-runtime.md): Phantom runtime and custom games
- [bots-clankermatch.md](live/bots/training/bots-clankermatch.md): Clankermatch
- [bots-clankermatch-search.md](live/bots/training/bots-clankermatch-search.md): bots clankermatch: the empty search, the lobby and the game-run checklist (8.4, 8.5)
- [bots-server.md](live/bots/phantoms/bots-server.md): The server interface
- [bots-stages.md](live/bots/bots-stages.md): Stages
- [bots-stages-late.md](live/bots/bots-stages-late.md): bots stages: stages 6 to 9, combat decisions, weapon skill and the library surface
- [bots-game-run.md](live/bots/bots-game-run.md): Game runs and testing
- [bot-training.md](live/bots/training/bot-training.md): tuning the Clanker table from sim matches: what is searched, the fitness against people, throughput, the admin's Training views and promoting a table (design)
- [bounce-search.md](live/bots/training/bounce-search.md): the bots learn each superbounce spot by a per-spot knob search in headless sims (design): the knobs, the search, `<map>.learned`, `h2 sim train`
- [map-pack.md](formats/content/map-pack.md): the Multiplayer Map Pack disc, `h2 import-mappack` and how 1.0 lists its maps
- [map-pack-playing.md](formats/content/map-pack-playing.md): How the maps play on 1.0, why the game said the content was damaged, and playing the map pack on 1.0.
- [map-select.md](extensions/game/map-select.md): Change Map categories for Halo 2, Map Pack, Mods and Halo: CE, with separate retail and mod slots
- [high-framerate.md](extensions/game/high-framerate.md): 60 and 120 fps with the 30 Hz tick exact (`H2_FPS`): the determinism harness and display frames between two scenes (built, not yet run in game)
- [theater.md](live/theater-state/theater.md): Theater, the in-game product: library, film page, controls, bar and pause menu, and what it plays (a recorded state track, no simulation)
- [theater-research.md](live/theater-state/theater-research.md): Halo 3 Theater and the retail engine facts the design rests on, and the client machine tape
- [Theater seek measurements](live/theater-state/notes/theater-seek.md): cold launch, keyframe capture and tape size procedure
- [film-format.md](live/film/film-format.md): the `.h2film` a recording writes (game start, state track, determinism blocks) and the stats container beside it: layout, recording every game, the machine tape
- [film-format-container.md](live/film/film-format-container.md): the `H2BLAM3!` stats container and its records, keyframes and seeking, the determinism checks, camera selection, size targets and live storage
- [forge.md](extensions/forge/forge.md): what Halo 3's Forge is and what retail Halo 2 has for one to sit on: placement blocks, the netgame equipment spawner, object creation
- [forge-design.md](extensions/forge/forge-design.md): Forge documents, edit logs, local map builds and the design for in-game tools and sharing
- [forge-design-features.md](extensions/forge/forge-design-features.md): The Forge feature list, its UI, interfaces, rules and risks.
- [forge-design-slices.md](game/forge-design-slices.md): The build slices, decisions, evidence and open items.
- [Forge probes](game/notes/forge-probes.md) records the runtime measurement procedure and results for Forge.
- [forge-features.md](extensions/forge/forge-features.md): design for each Forge feature: monitor bodies, objects, links and triggers, emitters, barriers, nav, AI, geometry and paint, character import (not built)
- [forge-monitor-appearance.md](extensions/forge/forge-monitor-appearance.md): design for what a Forge monitor looks like: its model from the disc, colours, tint and light, the picker and preview, how a session agrees on it, and how Theater shows it (not built)
- [forge-monitor-appearance-contract.md](game/forge-monitor-appearance-contract.md): Interfaces, rules, slices, decisions, evidence and open items.
- [ai-networking.md](live/actor-net/ai-networking.md): AI actors in network games: host actors in the distributed model, the synchronous model for campaign, what retail replicates, the actor channel, budgets, probes and slices
- [ai-networking-budgets.md](live/actor-net/ai-networking-budgets.md): Budgets, join in progress, Theater, determinism, Forge, interfaces, probes and slices.
- [firefight.md](formats/firefight/firefight.md): Firefight: waves of AI on multiplayer maps for up to 16 players, the director, the offline map kit, wave-set definitions and the design for scoring, lives, skulls and Live
- [forge-nav.md](tools/forge-nav/forge-nav.md): Forge's Generate nav: the bots' mesh with the placed objects merged in, its problems and their marks (partly built)
- [forge-editing.md](extensions/forge/forge-editing.md): what a Forge monitor can do, after Halo 3, Reach and Infinite: controls, tools, snapping and Coordinates, the object menu, properties by kind, groups and prefabs (partly built)
- [gametype-markers.md](formats/game-markers/gametype-markers.md): the markers Forge and Studio draw for a game type's parts (spawns, flag and bomb places, hills, territories, teleporters, item spawns, volumes, script labels) from one generated set (`game_markers`), and the area of a hill or a site as a radius or a dropped path that a script's zone reads (design; the set and the area model are built)
- [gametype-markers-drawing.md](formats/game-markers/gametype-markers-drawing.md): Drawing, editing, the agent API, rules, slices and evidence.
- [forge-blockout.md](extensions/forge/forge-blockout.md): design for Forge block-out (slice F8): pieces from a definition in the document (block, ramp, wedge, stairs, cylinder, arch), sizes on a power-of-two grid of units, generated `bloc`, `coll`, `phmo` and `mode` tags, the seeded natural set of rocks textured from the map's own shaders, the code-drawn dev textures with a size label on each face, Dev view, slots and slices BO1 to BO12 (design)
- [forge-blockout-set.md](extensions/forge/forge-blockout-set.md): The natural set, the dev textures, the monitor, interfaces, rules, slices and evidence.
- [gametype-marker-forms.md](formats/game-markers/gametype-marker-forms.md): design for the markers' icons on a plate, the edit form and the play form of each kind (capture plate, plant zone, portal, boundary), box and sphere areas, and what shows in a match, slices MK10 to MK16 (design)
- [forge-map-variants.md](extensions/forge/forge-map-variants.md): design for Forge as a scenario editor: edits of the map's own placements named by identity with a print, the fields by kind, game types, the map variant file, how a lobby, a playlist entry and a game variant name one, materialising, Live, the named refusals, slices (design)
- [forge-map-variants-games-ai.md](extensions/forge/forge-map-variants-games-ai.md): forge map variants: game types and the AI ground
- [forge-map-variants-files.md](extensions/forge/forge-map-variants-files.md): forge map variants: the file, packages, picks, the lobby, materialising and Live
- [forge-map-variants-status.md](game/forge-map-variants-status.md): forge map variants: slices, open decisions, evidence and what is not verified
- [forge-map-variants-ui.md](extensions/forge/forge-map-variants-ui.md): design for that editor's UI on the kits: Properties rows by kind from a YAML doc, the bottom-left readout, world marks, the budget, the map variant save, load and rename screens, previews, slices (design)
- [Forge prior art](extensions/forge/notes/forge-prior-art.md) records what Halo 3, Reach and Infinite Forge do, with sources.
- [forge-firefight.md](extensions/forge/forge-firefight.md): design for building a Firefight map in a Forge session and playing it: placed drops, bases and cover, the wave set in the map variant, the wave test, Map Waves in the lobby, enemy classes, slices FA1 to FA8 (the markers and the ground build are built)
- [forge-firefight-ui.md](extensions/forge/forge-firefight-ui.md): Forge and Firefight UI as Halo 2 draws it: an audit of each screen, HUD piece and overlay, the retail screen or HUD element each copies, the six-row main menu, the lobby modes, and the slices (design)
- [forge-firefight-ui-session.md](extensions/forge/forge-firefight-ui-session.md): forge firefight ui: the monitor HUD, screens, markers, AI tool and Waves screens
- [party-lobby.md](extensions/game/party-lobby.md): the party lobby's modes (Multiplayer, Custom Games, Forge, Firefight, Co-op): the header that names the mode, the leader's GAME MODE picker on X, the Xbox Live menu's mode rows, where each mode runs, what a switch does, and its slices
- [halo3-game-types.md](formats/rules/halo3-game-types.md): Halo 3's game types as rules scripts: the nine scripts of `content/halo3/rules/` (Slayer, Juggernaut, Infection, VIP, and settings scripts for CTF, Assault, Oddball, King, Territories), each rule's retail source in the `sily` setting tags, the language gaps, the objective counts per disc level and the check script; [the settings read from the disc](formats/rules/notes/2026-12-06-h3-game-variant-settings.md)
- [game-types-without-carriers.md](formats/rules/game-types-without-carriers.md): design for game types as rules scripts with no retail game type under them: what the `carrier` supplies today and what replaces each part, the `type` line (menu row, start line, what a point is), one scoring model, objectives owned by the script, retail records, an index of ours with the four retail paths answered natively and no retail engine object, Firefight and Siege maps made in Forge or Studio with AI ground built on demand, the engine reads needed and the slices
- [rules-engine.md](formats/rules/rules-engine.md): scripted game types: a typed rules language and Forge's logic graph compiled to one verified IR, a host-only VM over named engine entries, script ports of the seven retail engines (design)
- [rules-engine-carrying.md](formats/rules/rules-engine-carrying.md): rules engine: compiler, verifier, variant record, engine index, blob transport
- [rules-engine-host.md](formats/rules/rules-engine-host.md): rules engine: the host runtime, reload, live variants
- [rules-engine-language.md](formats/rules/rules-engine-language.md): rules engine: the `.rules` language
- [rules-engine-modes.md](formats/rules/rules-engine-modes.md): rules engine: Slayer, Infection, Firefight, phased Siege, Forge graph
- [rules-engine-ir-api.md](formats/rules/rules-engine-ir-api.md): rules engine: IR, VM, engine API, roles and capabilities
- [rules-engine-security.md](formats/rules/rules-engine-security.md): rules engine: VM budgets, threat model, usability
- [rules-engine-workbench.md](formats/rules/rules-engine-workbench.md): rules engine: Studio and web workbench
- [rules-engine-ports.md](formats/rules/rules-engine-ports.md): rules engine: engine ports, Firefight, payoff, Forge labels
- [rules-language-types.md](formats/rules/rules-language-types.md): the rules language with Forge labels as declared, typed names and map requirements; nullable handles with narrowing, `time`, `zone` and `weapon` types, `match`, constants; diagnostics with fixes; the IR's label table; the slices (design)
- [rules-language-types-tooling.md](formats/rules/rules-language-types-tooling.md): Diagnostics and the editor, the workbench, the IR and the implementation plan.
- [rules-start-gate.md](formats/rules/rules-start-gate.md): a map that breaks a script's label requirements blocks the game: the check in the lobby, on the host at game start and on Live's hopper edits (design)
- [rules-variants.md](formats/variants/rules-variants.md): a game variant as one rules script: the `settings` block for record settings, `quick` marks for the lobby's Quick Options, `type` and `uses`, the community variants as scripts in place of the Rust table, the slices (design)
- [rules-variants-lineup.md](formats/variants/rules-variants-lineup.md): rules variants: built-in list entries, the default Live lineup, copies, saves and files
- [rules-world-api.md](formats/rules/rules-world-api.md): the world API for rules scripts: who runs a script in each session kind, the authenticated show channel for HUD, messages and sounds, entries for objects, drop ships, AI squads, bots, audio, HUD and physics, security and limits, per-entry costs and bench gates, splitting a script, the slices (design)
- [rules-world-api-reference.md](formats/rules/rules-world-api-reference.md): The world API.
- [rules-world-api-limits.md](formats/rules/rules-world-api-limits.md): Firefight and Superbounce as scripts, splitting a script, security, performance and the plan.
- [rules-world-limits.md](formats/rules/rules-world-limits.md): the world API's security, limits and performance: what an attacker controls in each direction, verifier refusals, caps on every write, the show channel's validation, the hopper gate, a property test per entry, per-entry costs and bench gates (design)
- [rules-world-modes.md](formats/rules/rules-world-modes.md): Firefight and Superbounce as plain scripts over the world API: what each needs, what is engine code today, a sketch of each, and when the Rust oracles go (design)
- [theater-design.md](live/theater-state/theater-design.md): design for Theater: the state track and state playback (being built), the shared clock with the Viewer, and the exact-replay determinism test with its start state, update stream, numbers, interfaces and slices
- [theater-design-recording-playback.md](live/theater-state/theater-design-recording-playback.md): recording steps, the built watch path, seeking and the session ring, cameras, kinds of game, sharing through Live, the account library and the determinism test procedure
- [input-film.md](live/film/input-film.md): what a film holds (seed, per-seat inputs, joins, digests), every host answer replay depends on, the Halo 3 reference, the column encoding, sizes and memory (design)
- [Vehicle actions and Havok transforms](extensions/game/notes/2026-11-24-vehicle-actions.md) (retail traces for rules research R6 and R7)
- Notes: [not-adopted.md](extensions/notes/not-adopted.md) (game designs built and removed), [2026-11-26-forge-loose-ends.md](extensions/forge/notes/2026-11-26-forge-loose-ends.md) (static traces for the Forge loose ends: the arming bits, the weapon reserve, the spawn weight), [2026-11-24-game-type-engine-reads.md](formats/rules/notes/2026-11-24-game-type-engine-reads.md) (the engine reads for game types without carriers: the start line, the list's filing, the post-game, carried objectives, the four index paths, the clean-up's and protocol map's answers), [2026-11-26-firefight-class-census.md](formats/firefight/notes/2026-11-26-firefight-class-census.md) (which retail maps hold each Firefight class's character, by tag name), [2026-11-23-firefight-kit-headroom.md](formats/firefight/notes/2026-11-23-firefight-kit-headroom.md) (where the Firefight kit's tag memory goes on Zanzibar and the other large maps), [2026-11-22-retail-settings-dialogs.md](extensions/game/notes/2026-11-22-retail-settings-dialogs.md) (where retail's settings dialogs put the window's line and a setting's help), [high-framerate.md](extensions/game/notes/high-framerate.md) (prior art and measurements for 60 and 120 fps), [halo3-film.md](live/film/notes/halo3-film.md) (Halo 3's saved film layout and sizes, from public sources), [ai-networking.md](live/actor-net/notes/ai-networking.md) (what retail's distributed replication carries, read from the image) Detail and runs: [2026-11-26-bots-detail.md](game/notes/2026-11-26-bots-detail.md) (bots, detail moved off the design page), [2026-11-26-rules-engine-detail.md](game/notes/2026-11-26-rules-engine-detail.md) (the rules engine, detail), [2026-11-26-superbounce-detail.md](game/notes/2026-11-26-superbounce-detail.md) (Superbounce, detail), [2026-11-28-bot-train-r4.md](live/bots/notes/2026-11-28-bot-train-r4.md) (bot training, round 4)
- [creature-entity.md](live/actor-net/notes/creature-entity.md) (retail creature-slot registration, scheduler bounds, wire dispatch and session admission)
- [2026-11-21-h2-custom-hud-mods.md](tools/hud-kit/notes/2026-11-21-h2-custom-hud-mods.md) (how Halo 2 mods did custom HUD work and how an `nhdt` meter is made, from public sources), [superbounce-spots.md](live/superbounce/notes/superbounce-spots.md) (the pair word tick by tick round a forced crouch, the time to sleep, and what a stricter crouch filter keeps per map), [2026-11-21-known-superbounce-spots.md](live/superbounce/notes/2026-11-21-known-superbounce-spots.md) (the community's documented superbounce spots per map and technique facts, set against our scan), [2026-11-21-bot-bounce-sim.md](live/bots/notes/2026-11-21-bot-bounce-sim.md) (the bots' superbounce practice and tuning sweeps in sim mode: commands and results tables), [2026-11-22-seam-drop-depth.md](live/superbounce/notes/2026-11-22-seam-drop-depth.md) (seam drops with a carried velocity: the Ascension seam bounces when the last free tick ends deep enough), [2026-11-23-why-bounces-work.md](live/superbounce/notes/2026-11-23-why-bounces-work.md) (what the engine needs on the tick of contact to superbounce: the pair pass, the agent's sweep threshold, the edge rule, stepped traces and a predictor scored on the search), [2026-11-23-pogo-static-reads.md](live/superbounce/notes/2026-11-23-pogo-static-reads.md) (the Pogo Stick's static reads: the starting weapon pick and the spawn's weapon pass in the image, what can refuse a weapon, the camera route, the node rows), [2026-11-23-item-game-types.md](formats/rules/notes/2026-11-23-item-game-types.md) (the item spawner's game-type slots, the matcher and the respawn modes, read from the image), [2026-11-24-siege-spawns-and-bodies.md](formats/rules/notes/2026-11-24-siege-spawns-and-bodies.md) (the spawn chooser and its free-spot test, and the model byte the spawn reads for a player's body, read from the image, for a script's spawn rules and team bodies), [2026-11-23-bots-natural-round1.md](live/bots/notes/2026-11-23-bots-natural-round1.md) (bots fighting like people: Midship Slayer and Juggernaut activity, accuracy by range and melee before the fixes)

## Halo 3 (`tools/h3/`)

- [import.md](games/h3/import.md): hub: one Halo 3 map (Guardian) into the tag store under `halo3\`; pipeline, slice status, the import CLI and the one "What's left" table (partly built)
- [map-format.md](games/h3/map-format.md): `h3-map`, the cache map reader: partition, header, sections, tag index and names, `zone` resources and `play` pages (built)
- [tags.md](games/h3/tags.md): typed definitions for 32 groups as text files, read into named values and written back to the same bytes (built)
- [bitmaps.md](games/h3/bitmaps.md): `bitm` pixels untiled and converted to Halo 2 `bitm` (partly built: interleaved, array and volume images refused)
- [geometry.md](games/h3/geometry.md): `h3-convert`: a structure BSP as a Halo 2 `sbsp`: render geometry, collision, fresh MOPP, instances, portals (built)
- [lighting.md](games/h3/lighting.md): the SH lightmap read from `static_per_pixel` and written into a lightmap bundle (per-pixel built, per-vertex not decoded)
- [dynamic-lighting.md](games/h3/dynamic-lighting.md): Halo 3 surfaces in the light gather: view lights shaded as retail's `dynamic_light`, Dynamic's live shadows and fitted sun, retail's object probe ray (partly built)
- [materials.md](games/h3/materials.md): Guardian's four material families, compiled shaders, the stored material, the texture pack and the native standard `rmsh` pass (partly built)
- [scenario.md](games/h3/scenario.md): a scenario as a Halo 2 level: starts, flags, items through the sandbox rows, fog, level entry and discovery (built; Guardian plays)
- [level-info.md](games/h3/level-info.md): a level's name, description and picture from Halo 3's own `.mapinfo` and `.blf` files, and its teams per game type from the converted scenario, for the map list (built; not yet seen in game)
- [animation.md](games/h3/animation.md): skinned render models and `jmad` graphs as Halo 2 tags; the Spartan stored as the `halo3` sandbox's player (partly built: not yet played)
- [hud.md](games/h3/hud.md): Halo 3's HUD (`chdt`, `chgd`) as Halo 2 `nhdt` widgets laid out as Halo 3's 4:3 view, named by the Spartan and the Halo 3 weapons, under `hud: halo3`
- [decals.md](games/h3/decals.md): scenario decals (`decs`, `rmd `) projected onto the structure at conversion and drawn by the decal family, faded and depth offset (built; not yet seen in game)
- [objects.md](games/h3/objects.md): scenery, machines, controls, crates and the sky as Halo 2 objects, static, every loss named (partly built)
- [sandbox-audit.md](games/h3/sandbox-audit.md): every weapon, vehicle, equipment and player biped of Halo 3's multiplayer maps, whether it converts, places and plays, and what is lost (partly built)
- [weapons.md](games/h3/weapons.md): weapons, grenades and powerups with their projectiles and damage as Halo 2 items for the `halo3` sandbox, every loss named (partly built)
- [vehicles.md](games/h3/vehicles.md): warthog with its turrets, Mongoose, Ghost, Banshee, Scorpion, Wraith and turrets as Halo 2 `vehi` tags over Halo 2's of their kind, with the sandbox rows (partly built: not yet run)
- [sound.md](games/h3/sound.md): ambient sound: palette loops and environments from XMA2 to Xbox ADPCM, named per cluster (partly built; not yet heard)
- Notes: [2026-12-05-guardian-game-start.md](games/h3/notes/2026-12-05-guardian-game-start.md) (headless boots of Guardian), [2026-12-05-model-vertex-streams.md](games/h3/notes/2026-12-05-model-vertex-streams.md) (vertex buffer declarations by slot), [2026-12-05-rigid-vertex-encoding.md](games/h3/notes/2026-12-05-rigid-vertex-encoding.md) (rigid vertices are unsigned), evidence and measurements per page ([map-format](games/h3/notes/2026-12-05-map-format-evidence.md), [tags](games/h3/notes/2026-12-05-tags-evidence.md), [bitmaps](games/h3/notes/2026-12-05-bitmaps-evidence.md), [geometry](games/h3/notes/2026-12-05-geometry-evidence.md), [materials](games/h3/notes/2026-12-05-materials-evidence.md), [lighting](games/h3/notes/2026-12-05-lighting-evidence.md), [per-vertex SH](games/h3/notes/2026-12-06-per-vertex-sh-evidence.md), [scenario](games/h3/notes/2026-12-05-scenario-evidence.md), [objects](games/h3/notes/2026-12-05-objects-evidence.md), [sound](games/h3/notes/2026-12-05-sound-evidence.md), [vehicles](games/h3/notes/2026-12-06-vehicles-evidence.md), [Hornet and Chopper research](games/h3/notes/2026-12-06-hornet-chopper-research.md), [sandbox inventory](games/h3/notes/2026-12-06-sandbox-inventory.md), [exposure](games/h3/notes/2026-12-06-exposure-evidence.md), [auto exposure](games/h3/notes/2026-12-06-auto-exposure-evidence.md), [to the screen](games/h3/notes/2026-12-06-composite-evidence.md), [blend modes](games/h3/notes/2026-12-06-blend-evidence.md), [water streams](games/h3/notes/2026-12-06-water-streams-evidence.md), [dynamic lighting](games/h3/notes/2026-12-06-dynamic-lighting-evidence.md), [interleaved textures, foliage, the counter](games/h3/notes/2026-12-06-interleaved-foliage-counter-evidence.md), [decals](games/h3/notes/2026-12-06-decals-evidence.md)), [xma](formats/xma/notes/2026-12-05-xma-evidence.md)
- [Character materials](games/h3/notes/2026-12-06-character-materials-evidence.md), [HUD](games/h3/notes/2026-12-06-hud-evidence.md), [Pit and Sandtrap bitmaps](games/h3/notes/2026-12-06-pit-sandtrap-bitmaps-evidence.md), [Riverworld materials](games/h3/notes/2026-12-06-riverworld-materials-evidence.md), [Sky](games/h3/notes/2026-12-06-sky-evidence.md), [Sound scenery](games/h3/notes/2026-12-06-sound-scenery-evidence.md), [Water shaders](games/h3/notes/2026-12-06-water-shader-evidence.md), [World atmosphere](games/h3/notes/2026-12-06-world-atmosphere-evidence.md)

## Halo 1 (`halo1/`)

Halo 1 (Xbox) running in the Halo 2 engine: its data read from your own `halo1.iso` and converted offline into Halo 2 maps. [README.md](games/h1/README.md) (**start here**) says where each part stands.

- [rebuild.md](games/h1/objects/rebuild.md): the Halo 1 converter writing objects from typed definitions: scenery, vehicles, bipeds, devices, physics, effects, weapons, particles Also [rebuild-vehicles.md](games/h1/objects/rebuild-vehicles.md), [rebuild-effects.md](games/h1/objects/rebuild-effects.md).
- [campaign.md](games/h1/campaign/campaign.md): Halo 1's campaign in the Halo 2 engine: the decisions, the pipeline, and every step. All ten levels convert offline at import (`h2 import halo1`); a30 has run headless, none has been played yet Also [campaign-levels.md](games/h1/campaign/campaign-levels.md).
- [multiplayer.md](games/h1/multiplayer/multiplayer.md): Halo 1's 13 disc multiplayer maps converted onto Halo 2 base maps (`h2 h1 convert`): collision, structure BSP, MOPP, placements, packages with variants Also [multiplayer-vehicles.md](games/h1/multiplayer/multiplayer-vehicles.md), [multiplayer-convert.md](games/h1/multiplayer/multiplayer-convert.md), [multiplayer-structure.md](games/h1/multiplayer/multiplayer-structure.md), [multiplayer-sandbox.md](games/h1/multiplayer/multiplayer-sandbox.md).
- [race.md](games/h1/multiplayer/race.md): Halo 1's race on Halo 2's Race script: race track flags as numbered race checkpoints, the in-order, any-order and rally orders, team lap scoring and Halo 1's four race variants
- [Elite player measurements](games/h1/multiplayer/notes/2026-12-06-elite-player.md) cover weapon and seat graphs, vitality and camera heights.
- [asset-store.md](games/h1/asset-store.md): design: every Halo 1 asset imported once into the tag store under `halo1\`, levels as scenario and BSP, the sandbox as a data table for any map, maps built on load for (level, sandbox), and the build slices
- [global-sounds.md](games/h1/assets/global-sounds.md): Halo 1's announcer, water, grenade, falling and HUD alarm sounds in a store build: sheets stored at import, copied over Halo 2's globals on load
- [level-cards.md](games/h1/level-cards.md): each Halo 1 level's menu picture rendered from the level at 880x828 from a card camera kept as content (`h2 h1 cards`, Studio's `card.render`), and where the pictures go
- [asset-store-levels.md](games/h1/asset-store-levels.md): a Halo 1 level as loose tags in the store: the conversion's set turned into scenario, BSP and lightmap tags naming `halo1\` keys, the import's three steps, and how a level with an errored key is refused
- [campaign-picker.md](games/h1-runtime/campaign-picker.md): how 1.0's menus list campaign levels and keep progress, and the campaign picker and per-campaign progress built on them (confirmed in the game)
- [parity.md](games/h1-runtime/parity.md): headless behavioural checks of converted Blood Gulch and a30 against the Halo 1 disc, driven through the agent API's `probe.*` methods (`h2 parity`)
- [health.md](games/h1-runtime/health.md): Halo 1's health model on Halo 2's engine: no body regeneration, health packs, the meter in Halo 2's HUD; picked from the map at game start (`H2_HEALTH_MODEL` overrides)
- [hud.md](games/h1-runtime/hud.md): Halo 1's HUD on converted maps: unit, grenade and weapon HUDs are built and the default; the HUD globals are not converted. Also [hud-weapons.md](games/h1-runtime/hud-weapons.md).
- [script-builtins.md](games/h1-runtime/script-builtins.md): Halo 1 unit, object and miscellaneous script builtins: retail equivalents and the hooks on converted campaign maps (`boot::h1_script_builtins`)
- [shared-map.md](games/h1-runtime/shared-map.md): design for a shared Halo 1 cache: the Halo 1 raw kept once in an appendix to `shared.map`'s offset space (not built; the sandbox-as-a-layer half is the asset store)
- Notes: [shared-map.md](games/h1-runtime/notes/shared-map.md) (what the converted maps repeat, and the room in the shared caches)
- Notes: [campaign.md](games/h1/notes/campaign.md) (campaign conversion sizes, per-level counts, the stub survey and import timing)
- Notes: [sky.md](games/h1/notes/sky.md) (a10's grey slab under the space sky)
- Notes: [2026-12-07-halo-pc-disc-copies.md](games/h1/notes/2026-12-07-halo-pc-disc-copies.md) (Halo PC levels read stale main files the disc's levels no longer read: Gephyrophobia's grenades)
- Notes: [sounds.md](games/h1/notes/sounds.md) (the sound audit of a10 on the Delta Approach base)
- [Blood Gulch store sounds](games/h1/assets/notes/2026-12-06-bloodgulch-store-sounds.md), [Graphics settings on converted levels](games/h1/notes/graphics.md)
- Notes: [models.md](games/h1/notes/models.md) (the model and animation round trips: skinning error, geometry error)
- Notes: [objects.md](games/h1/notes/objects.md) (game-run observations on converted Blood Gulch: ghost, scorpion treads, scenery bodies, leaf shaders)
- Notes: [rebuild.md](games/h1/notes/rebuild.md) (game runs on converted Blood Gulch behind the rebuilt vehicles, scenery and weapons)
- Notes: [hud.md](games/h1-runtime/notes/hud.md) (the reload warning's thresholds on a converted map)
- Notes: [multiplayer.md](games/h1/notes/multiplayer.md) (the teleporter receiver's brightness against Halo 1's)
- Notes: [campaign-picker.md](games/h1-runtime/notes/campaign-picker.md) (the card rewrite on the disc's mainmenu, the retail level-picture frame, the owner's progress)
- Reference notes (addresses, offsets and evidence moved off the Halo 1 design pages): [campaign-picker](games/h1-runtime/notes/2026-12-05-campaign-picker-reference.md), [h1-shaders](engine/native-render/notes/2026-12-05-h1-shaders-reference.md), [h1-physics](games/h1/notes/2026-12-05-h1-physics-reference.md), [ai-conversion](games/h1/ai/notes/2026-12-05-ai-conversion-reference.md), [ai](games/h1/ai/notes/2026-12-05-ai-reference.md), [map-format](games/h1/assets/notes/2026-12-05-map-format-reference.md), [sky](games/h1/assets/notes/2026-12-05-sky-reference.md), [sounds](games/h1/assets/notes/2026-12-05-sounds-reference.md), [campaign-levels](games/h1/campaign/notes/2026-12-05-campaign-levels-reference.md), [campaign](games/h1/campaign/notes/2026-12-05-campaign-reference.md), [scripts](games/h1/campaign/notes/2026-12-05-scripts-reference.md), [text](games/h1/campaign/notes/2026-12-05-text-reference.md), [multiplayer](games/h1/multiplayer/notes/2026-12-05-multiplayer-reference.md), [multiplayer-sandbox](games/h1/multiplayer/notes/2026-12-05-multiplayer-sandbox-reference.md), [multiplayer-structure](games/h1/multiplayer/notes/2026-12-05-multiplayer-structure-reference.md), [asset-store](games/h1/notes/2026-12-05-asset-store-reference.md), [models-animation](games/h1/objects/notes/2026-12-05-models-animation-reference.md), [models](games/h1/objects/notes/2026-12-05-models-reference.md), [objects-build](games/h1/objects/notes/2026-12-05-objects-build-reference.md), [objects-build-weapons](games/h1/objects/notes/2026-12-05-objects-build-weapons-reference.md), [objects](games/h1/objects/notes/2026-12-05-objects-reference.md), [rebuild-effects](games/h1/objects/notes/2026-12-05-rebuild-effects-reference.md), [rebuild](games/h1/objects/notes/2026-12-05-rebuild-reference.md), [rebuild-vehicles](games/h1/objects/notes/2026-12-05-rebuild-vehicles-reference.md), [role-audit](games/h1/objects/notes/2026-12-05-role-audit-reference.md)
- Notes: [not-adopted.md](games/h1/notes/not-adopted.md) (Halo 1 designs built and removed)
- Notes: [2026-12-06-import-reconversion.md](games/h1/notes/2026-12-06-import-reconversion.md) (where a map's import time goes by stage; the conversion memo's before and after)

Reading and converting Halo 1 data:

- [map-format.md](games/h1/assets/map-format.md): Halo 1 Xbox cache files (v5, zlib) and the `h1-map` reader (`h2 h1 info|tags|convert`, `h2 import halo1`)
- [models.md](games/h1/objects/models.md): Halo 1 Xbox models and animation graphs converted to Halo 2 `mode` and `jmad` (`crates/games/h1-assets`) Also [models-animation.md](games/h1/objects/models-animation.md).
- [bitmaps.md](games/h1/assets/bitmaps.md): Halo 1 Xbox bitmaps: where the pixels are, decoding with Halo 2's decoder, conversion to Halo 2 `bitm` and lightmap pages (`crates/games/h1-assets`, `h2 h1 bitmap`)
- [sounds.md](games/h1/assets/sounds.md): Halo 1 Xbox sounds: where the samples are, decoding to PCM, conversion to Halo 2 `snd!` plus `ugh!` gestalt entries, the whole gestalt layout, class mapping (`crates/games/h1-assets`, `h2 h1 sound`)
- [objects.md](games/h1/objects/objects.md): Halo 1 sandbox objects (`weap`, `proj`, `eqip`, `bipd`, `vehi`, `coll`, `phys`) read from Halo 1 and built as Halo 2 tags on retail templates, with the tuning carried over (`crates/games/h1-objects`) Also [objects-tests.md](games/h1/objects/objects-tests.md), [objects-build-weapons.md](games/h1/objects/objects-build-weapons.md), [objects-build.md](games/h1/objects/objects-build.md).
- [role-audit.md](games/h1/objects/role-audit.md): Halo 2 values left in converted tags (role words, counterpart references), each allowed or a bug
- [ai.md](games/h1/ai/ai.md): Halo 1 AI data (actors, encounters, command lists) read, Halo 2's scenario AI blocks and `char` decoded, and the conversion between them (`crates/games/h1-campaign`) Also [ai-conversion.md](games/h1/ai/ai-conversion.md).
- [ai-control.md](games/h1-runtime/ai-control.md): Halo 1 encounter script controls bound to Halo 2 evaluators (`h1_campaign::scripts::aicontrol`, `h1-runtime`)
- [scripts.md](games/h1/campaign/scripts.md): Halo 1 campaign scripts decoded, decompiled, translated to Halo 2 builtins and compiled to Halo 2 nodes (`crates/games/h1-campaign`) Also [scripts-levels.md](games/h1/campaign/scripts-levels.md).
- [sky.md](games/h1/assets/sky.md): Halo 1 and Halo 2 `sky ` tags: layouts, the disc census, and conversion (`crates/games/h1-assets`)
- [text.md](games/h1/campaign/text.md): Halo 1 `ustr` and `hmt ` text: reading UTF-16 lists and HUD messages, converting them to Halo 2 `unic` locale rows (`crates/games/h1-assets`)

## Xbox Live (`live/`)

- [live.md](live/live.md) (**start here**): the Xbox Live replacement: overview, CLI, service and every client HLE section
- [live-pieces.md](live/live-server/live-pieces.md): the pieces: the server, protocol and client parts and where each lives
- [live-client-hle.md](live/live-hle/live-client-hle.md): client HLE: sign-in, sockets, System Link, service logon
- [live-client-hle-services.md](live/live-hle/live-client-hle-services.md): client HLE: feedback, mute list, bans, storage, stats, messages
- [live-client-hle-offline.md](live/live-hle/live-client-hle-offline.md): client HLE: Live not set up, invitations, sessions, teams
- [game-traffic.md](live/live-hle/game-traffic.md): how game traffic travels (direct UDP, the co-op relay, a dedicated host's UDP or tunnel, WebRTC links) and what each path needs, browsers and matchmaking included
- [webrtc-peers.md](live/live-hle/webrtc-peers.md): a browser player's game traffic to another console over a WebRTC data channel, signalled through Live
- [live-api.md](live/live-server/api/live-api.md): the service's HTTP and WebSocket contract
- [live-api-events.md](live/live-server/api/live-api-events.md): events and read endpoints
- [live-api-theater-stats.md](live/live-server/api/live-api-theater-stats.md): theater, stats, medals and clanker training
- [live-api-sessions.md](live/live-server/api/live-api-sessions.md): sessions, invites, sign-ins and hosts
- [live-api-social.md](live/live-server/api/live-api-social.md): friends, teams, moderation, saves and the co-op relay
- [live-api-content.md](live/live-server/api/live-api-content.md): custom maps and packages
- [live-api-rules.md](live/live-server/api/live-api-rules.md): rules scripts and game variants
- [live-api-details.md](live/live-server/api/live-api-details.md): game art, clarifications, account details, ranks and arbitration
- [live-security.md](live/live-security.md): identity, signing, token checks, recovery, rate limits and the federation design
- [live-cloud-saves.md](live/cloud-saves/live-cloud-saves.md): cloud saves: profiles, variants, campaign saves and profile settings follow the account; the merge and conflict rules
- [live-admin.md](live/live-server/admin/live-admin.md): who may publish title files, and the web MOTD editor and playlist builder
- [live-admin-api.md](live/live-server/admin/live-admin-api.md): the admin API
- [live-admin-moderation.md](live/live-server/admin/live-admin-moderation.md): custom content moderation, reports and bans
- [web-boundary.md](live/web/web-boundary.md): what goes on the dashboard and what on the stats site, and the dashboard's dense style for admin and ops screens
- [web-app.md](live/web/web-app.md): the Live web app: its pages, the mock server and its `H2_MOCK_*` knobs, derived stats, sign-up, social features, link previews and the state architecture
- [web-app-pages.md](live/web/web-app-pages.md): the web app's pages, one by one
- [web-viewer.md](live/web/web-viewer.md): the Viewer, the browser replay for stats: the web app's optional game art, the game page's 2D map and 3D view
- [viewer-overlay.md](live/web/viewer-overlay.md): the Viewer's 3D opening camera, Halo 2-style overlay, name tags and progressive reveal
- [viewer-overlay-layers.md](live/web/viewer-overlay-layers.md): the overlay, name tags and progressive reveal
- [viewer-effects.md](live/web/viewer-effects.md): how damage reads in the Viewer, and its combat effects: shields, explosions, impacts, melee, teleporters and deaths, what each derives from and the new telemetry two need (partly built)
- [Netcode map](live/notes/2026-11-29-netcode-map.md): retail's multiplayer networking from the disassembly, what ours replaces, and the modernisation options for dedicated hosts.
- [Telemetry cost](live/live-telemetry/notes/2026-11-19-telemetry-cost.md): frame sizes and CPU per version, with the benchmark commands.
- [Replay: the original 1 Hz recording](live/web/notes/2026-11-18-replay-original-1hz.md): stage rates, fields and sizes of the first recording.
- xdash notes: [the Body face's cap height](live/web/notes/2026-11-30-xdash-body-cap.md) (the Body and SELECT caps measured on the retail captures); [the Heading face's width](live/web/notes/2026-11-30-xdash-heading-width.md) (retail's heading words, letters, gaps and stroke in cap heights on four captures, corrected for perspective, and the monospaced face fitted to them); [GameHilite's textures measured](live/web/notes/2026-11-30-gamehilite-textures.md) (GameHilite_01's and outline's profiles, the bars' UVs, the painted fit and the capture); [the Games screen's backing masks](live/web/notes/2026-11-30-games-backing-masks.md) (memory_files2.xip's mask contours, feathers and peaks, the row panels' plain material, and the disc row header's leg); [the wait cursor](live/web/notes/2026-11-30-wait-cursor.md) (waitcursor.xip's segment outline, transforms and solid greens, and the ring against the retail capture); [the message overlay](live/web/notes/2026-11-30-message.md) (message.xip's parts as numbers, panel8's mask carried to the mesh, and the text frame against the f069 capture); [the on-screen keyboard](live/web/notes/2026-11-30-keyboard.md) (keyboard.xip's keys, panels and tubes as numbers, keyboard_alpha carried to the mesh, and the still against the signed-off mock); [the account List](live/web/notes/2026-11-30-account-list.md) (accountselection.xip's and passcodeverify.xip's parts as numbers); [the field list](live/web/notes/2026-11-30-field-list.md) (SIGN IN WITH A CODE against the signed-off mock and the recovery capture at four picture shapes, and a sign-in run against the mock); [CREATE ACCOUNT?](live/web/notes/2026-11-30-create-confirm.md) (the code level's panel against the create capture by edge match, and a sign-up run against the mock); [SIGN-IN CODE](live/web/notes/2026-11-30-sign-in-code.md) (the code state and the post-code question against the mocks, the QR read back from the stills, and a sign-up to YES run against the mock); [the cell wall's net](live/web/notes/2026-11-30-xdash-wall-net.md) (cellwall.xm's 48 by 24 tiles and the lines' strength at retail's 480 lines, against the main menu and recovery captures); [the SIGN-IN CODE QR's style](live/web/notes/2026-11-30-qr-style.md) (the three plates and their decode reads at four sizes); [the Audio CD player measured](live/web/notes/2026-11-30-cd-player-measurements.md) (its parts, masks and track lines, and the scene against the capture); [Live Today measured](live/web/notes/2026-11-30-live-today.md) (livetoday.xip's level, menu pairing, materials, its 25 meshes as parts and its five textures as painted fits); [Live Today's list states measured](live/web/notes/2026-12-01-live-list.md) (the bars' far ends, the row marks' and arrows' columns, and the pocket word's limit); [the FRIENDS and MESSAGES screens measured](live/web/notes/2026-12-01-friends-screens.md) (the rows, marks, arrows and pocket in px, the message area's lines, and the state crossfade); [ACCOUNT and SIGNED IN built](live/web/notes/2026-12-01-account-state.md) (the two states and SIGN-IN CODE's four buttons as built, and their stills).
- [xdash: the Settings screen measured](live/web/notes/2026-11-30-xdash-settings.md): settings3.xip against the capture, the per-node text fit, the tubes' radii, the culling and the panel backing's mask.
- [Live Worker rehearsal](live/live-worker/notes/2026-11-18-worker-rehearsal.md): the migration rehearsal on a copy of the real log.
- [Live Worker slice measurements](live/live-worker/notes/2026-11-18-worker-slice-results.md): cold start, stream, ingest, upload and relay timings under local `wrangler dev`.
- [MOTD first reading](live/live-hle/notes/2026-11-16-motd-first-reading.md): the superseded XONLINE call-chain reading, kept for its addresses.
- [Dedicated host measurements](live/live-server/notes/host-halving.md): the evidence for halving the dedicated host.
- [Telemetry precision and replay measurements](live/live-telemetry/notes/2026-11-19-telemetry-precision.md) for the Live v8 stream: the workload, byte counts per player and the finished-archive limits.
- [Grenade trajectories](live/live-telemetry/notes/grenade-trajectories.md) compares the telemetry viewer’s grenade arcs with recorded Lockout projectiles.
- [Live and co-op detail](live/notes/2026-11-26-live-coop-detail.md): the detail moved off the Live and co-op pages.
- [xdash.md](live/web/xdash.md): the 3D replica of the original Xbox dashboard from the retail numbers, its frame, interfaces and limits (partly built); its topic pages: [engine](live/web/xdash/engine.md) (camera, wall, materials, parts, levels), [type](live/web/xdash/type.md), [main menu](live/web/xdash/main-menu.md), [Games screen](live/web/xdash/games.md), [account List](live/web/xdash/accounts.md), [code level](live/web/xdash/code.md) (create account), [ACCOUNT screen](live/web/xdash/account.md) (Live Today), [FRIENDS and MESSAGES screens](live/web/xdash/friends.md) (their rows, states, actions and status lines), [Settings screen](live/web/xdash/settings.md), [Audio CD player](live/web/xdash/cd-player.md) (the install on the TV) and [overlays](live/web/xdash/overlays.md) (layer, keyboard, message, wait)
- [dash-concepts.md](live/web/dash-concepts.md): the Live dashboard as it is now: the orb, the menu blades, the Games screen and its Halo 2 panel
- The [xdash screens skill](../.claude/skills/xdash-screens/SKILL.md) guides coding agents through designing and building a screen of the dashboard replica: the retail data first, mocks for sign-off, then slices.
- [live-hosting.md](live/live-server/live-hosting.md): hosting a server for friends (Cloudflare Tunnel, docker compose)
- [live-worker.md](live/live-worker/live-worker.md): the Live service on Workers, Durable Objects and R2, including the game header and cutover runbook
- [live-worker-deploy.md](live/live-worker/live-worker-deploy.md): deploy, cutover runbook and rollback
- [live-worker-slices.md](live/live-worker-slices.md): build slices and how to build and run the Worker locally
- [dedicated-host.md](live/live-server/dedicated-host/dedicated-host.md): native game hosting, zero-local trial, light host, cloud choices and Ranked telemetry design
- [netcode-options.md](live/netcode-options.md): the native replication layer (`sim-net`) that replaces retail's multiplayer netcode, the datagram path, host settings and what online co-op needs
- [dedicated-host-light.md](live/live-server/dedicated-host/dedicated-host-light.md): the light host
- [dedicated-host-ops.md](live/live-server/dedicated-host/dedicated-host-ops.md): game data bundle, routing, tunnel, playerless lobby and the Fly provider
- [dedicated-host-build.md](live/live-server/dedicated-host/dedicated-host-build.md): the shared contract of the parallel dedicated-host build: the slim host, contracts and file ownership
- [host-halving.md](live/live-server/dedicated-host/host-halving.md): dedicated host resource profiles, pack admission and fleet sizing, measurement gates and the proposed template start
- [live-boundary.md](retail/live-boundary.md): static inventory of the retail XOnline/XNet entry points and the sign-in sequence
- [live-motd.md](live/live-hle/live-motd.md): how retail fetches and parses `message_of_the_day.dat` and `multiplayer_hopper.dat`
- [live-matchmaking.md](live/live-hle/live-matchmaking.md): sessions, invites, arbitration, the Ranked page and ping-aware host selection in progress
- [live-matchmaking-hoppers.md](live/live-hle/live-matchmaking-hoppers.md): the hopper file, field by field
- [live-matchmaking-search.md](live/live-hle/live-matchmaking-search.md): OptiMatch search and ping-aware assignments
- [live-matchmaking-ranks.md](live/live-hle/live-matchmaking-ranks.md): ranks: what the game does and what the server does
- [live-custom-games.md](live/live-custom-games.md): the custom games browser, filters, visibility and joining
- [live-coop.md](live/coop/live-coop.md): campaign co-op over Live: options, decisions, and what is built and probed (Co-op over Live built and confirmed in the game)
- [live-coop-lockstep.md](live/coop/live-coop-lockstep.md): the retail engine, lockstep below the game and the settings layer
- [live-coop-crate.md](live/coop/live-coop-crate.md): the coop crate, the probe and the retail lobby
- [live-coop-test.md](live/coop/live-coop-test.md): `h2 coop test`, one command on one Mac
- [live-coop-join.md](live/coop/live-coop-join.md): more than two players and join in progress
- [live-coop-live.md](live/coop/live-coop-live.md): co-op over Live, latency and prediction
- [live-coop-clankers.md](live/coop/live-coop-clankers.md): co-op Clankers: the assist brain, the seating and the pad's push in a synchronous world, the campaign as the brains hold it, and each player a hero or a Sangheili armour (built on tests; no game run yet)
- [co-op roster census](live/coop/notes/2026-12-02-coop-roster-census.md): every campaign map's player representations and bipeds
- [co-op Game Setup rows](live/coop/notes/2026-12-03-coop-game-setup-rows.md): the Cooperative Setup traced, Clanker Options in it for one player, and the skulls line under the level description
- [the run's co-op lobby](live/coop/notes/2026-12-04-coop-lobby-registration.md): why a fast-tier co-op lobby hosted nobody (the disc-less profile plan took the lobby's slot), the checklist blind to `coop_live:` lines, and the fix
- [the first co-op campaign start](live/coop/notes/2026-12-04-coop-campaign-start.md): retail's options check refused a co-op campaign's options (it wants one or two listed players), the hooks that show it two, the first start on the retail synchronous path, and the restart at the opening cinematic's end
- [live-voice.md](platform/voice/live-voice.md): voice chat, voice messages and the mute list: how the title does voice, and the host design (design only, not built)
- [live-voice-host.md](platform/voice/live-voice-host.md): voice host design
- [live-gamestate.md](retail/live-gamestate.md): retail game-state addresses and layouts for the scoreboard and map
- [live-gamestate-objects.md](retail/live-gamestate-objects.md): objects, positions, hooks and the structure map
- [live-telemetry.md](live/live-telemetry/live-telemetry.md): capture hooks, events, machine travel, negotiated v8 live frames and the archive handoff
- [live-telemetry-frames.md](live/live-telemetry/live-telemetry-frames.md): frame species, cinematics, velocity and appearance
- [live-telemetry-packed.md](live/live-telemetry/live-telemetry-packed.md): packed frames
- [replay-fidelity.md](live/web/replay-fidelity.md): the Viewer's track: the game clock, current recording and playback, animation state, and how the Viewer and Theater share a clock and events
- [replay-fidelity-spectator.md](live/web/replay-fidelity-spectator.md): the spectator track, the low-fidelity form of Theater's state track
- [replay-migration.md](live/web/replay-migration.md): migrate, verify and roll back finished-game archives in both homes
- [live-art.md](live/live-server/art/live-art.md): map geometry and pre-drawn views extracted from the disc for the stats site
- [live-art-viewer-packs.md](live/live-server/art/live-art-viewer-packs.md): the 3D viewer, map packs and mods
- [live-art-pipeline.md](live/live-server/art/live-art-pipeline.md): packing, pipeline and limits
- [live-art-models.md](live/live-server/art/live-art-models.md): player and weapon models

## Editor (`editor/`)

- [editor-guide.md](apps/studio/guide/editor-guide.md) (**start here**): user guide to `h2-editor`: map placements, tags, variants, playlists, UI screens, HUDs and Halo 1 maps
- [editor-guide-maps.md](apps/studio/guide/editor-guide-maps.md): editor guide, section 4: editing a map, playing it, saving, packages, Map Pack, Halo 1 maps
- [editor-guide-variants.md](apps/studio/guide/editor-guide-variants.md): editor guide, sections 5 and 6: game type scripts, playlists
- [editor-guide-content.md](apps/studio/guide/editor-guide-content.md): editor guide, sections 7 to 9: UI Screens, reviewing agent work, HUD, tags, announcer, voices
- [editor-guide-troubleshooting.md](apps/studio/guide/editor-guide-troubleshooting.md): editor guide, section 12: troubleshooting
- [editor.md](apps/studio/editor.md): the editor for developers (`crates/apps/studio`, Dear ImGui + wgpu): window, the tools, Halo 1 maps and converting, the playlist format rules, code layout, scripted headless screenshots (`--do`, `--crop`, `--callout`), viewport gaps
- [editor-scenario.md](apps/studio/editor-scenario.md): the editor for developers, Scenario: the Maps list, packages, Halo 1 maps, the Map Pack, what the viewport shows
- [home.md](apps/studio/home.md): Studio Home: the Maps page's disc folder sections by game (`h2 ark`'s scan), Install and Update as a console job, opening a source's map
- [loading.md](apps/studio/loading.md): the editor for developers, loading levels on a worker thread: progress, supersede and cancel, agent calls held until the level lands, the deferred start
- [editor-play.md](apps/studio/editor-play.md): the editor for developers, play and pair, start mode and playlists
- [editor-tags.md](apps/studio/editor-tags.md): the editor for developers, the Tags tool: field registry, document, bundles, windows and panel
- [model-tab.md](apps/studio/model-tab.md): the Tags tool's Model tab: a model's variants and region picks, its animations (inherited too) played on it, and clips ported from another graph
- [project-history.md](apps/studio/project-history.md): a project's history in Git: the authoring root, ignore and LFS rules, status, diff, stage, commit, restore, per-asset log
- [encounters.md](tools/scenario-edit/encounters.md): a campaign level's encounter blocks read, edited as one undo step and written in place or grown
- [scenario-editor.md](tools/scenario-edit/scenario-editor.md): the scenario placement editor (`crates/tools/scenario-edit`): blocks, fields, save rules, packages
- [rules-editors.md](formats/rules/rules-editors.md): game type scripts in VS Code and Zed: the extensions in `editors/`, `h2 rules editors`, the language server's features, CI and troubleshooting
- [variants.md](formats/variants/variants.md): the game variant record, its schema and saved files (`crates/formats/variants`)
- [hud-editor.md](tools/hud-edit/hud-editor.md): the HUD tool (`nhdt` tags): placement, checks, the save, what is not modelled
- [web-editor.md](apps/studio-web/web-editor.md): the editor in the browser at live.forbes.red/couch/halo2/edit/: Studio's `web` build on the Dear ImGui wasm provider and WebGPU, how a disc gets in through the site's worker, what is gated, the per-crate wasm32 blockers, the shared agent API methods, the build, the slices, and the tag repository in the browser
- [agent-api.md](apps/studio/agent-api/agent-api.md): the editor's socket API: JSON methods over maps, tags, placements, variants, playlists and UI screens, and content previews in a paired game (`game.preview`, `game.audio`)
- [agent-api-methods.md](apps/studio/agent-api/agent-api-methods.md): the editor API, method reference by namespace
- [agent-api-pairing.md](apps/studio/agent-api/agent-api-pairing.md): the editor API, pairing, mirror, views and previews in a paired game
- [agent-api-live.md](apps/studio/agent-api/agent-api-live.md): the editor API, `tune.*`: live tag edits in one call, planned by rung, applied, waited on, kept or dropped
- [agent-api-workspace.md](apps/studio/agent-api/agent-api-workspace.md): the editor API, tag workspace, Browser, packages, Forge variants, problems
- [agent-api-media.md](apps/studio/agent-api/agent-api-media.md): the editor API, image generation, reviews, content checks, announcer and voices
- [agent-api-extensions.md](apps/studio/agent-api/agent-api-extensions.md): the editor API, provider extension points per tool
- [agent-api-models.md](apps/studio/agent-api/agent-api-models.md): the editor API, `model.*`, poses and customisation
- [agent-api-sweep.md](apps/studio/agent-api/agent-api-sweep.md): the editor API, `check.sweep`: one check over many items (every weapon in a biped's hands) as a job, with a contact sheet
- [agent-api-perf.md](apps/studio/agent-api/agent-api-perf.md): the editor API, `studio.perf` frame timing and when the window redraws
- The [Studio content skill](../.claude/skills/h2-studio-content/SKILL.md) guides coding agents through building content in Studio: render, `check.run`, then preview it in a running game.
- [live-mirror.md](apps/live-mirror/live-mirror.md): paired game discovery, live world state, conditional edit batches, undo and conflict handling
- [click-to-edit.md](apps/studio/click-to-edit.md): placement-to-tag navigation, editable tag documents, references and the remaining unified Map work
- [tag-editing.md](apps/studio/tag-editing.md): design for the tag field panel: rows in plain words, when a change takes effect, folded unnamed fields, lists, pickers, search, the naming workflow and the API additions
- [rich-editors.md](apps/studio/rich-editors.md): design for editors past raw fields: colour pickers, curves, the shader tab and its preview, the effect, particle, decal, sky, flare and light tabs, script source and compiler, sounds with mouth curves, recordings, and what each can write
- [encounters.md](apps/studio/encounters.md): the Encounters level tab: squads, spawns, zones, areas, firing positions and orders in an outliner, the viewport and `encounters.*`; the AI checks, sector binding and the live AI view
- [main-menu.md](apps/studio/main-menu.md): the main menu's screens in Studio: elements with text, place and bitmap, model scenes and background listed, `menu.read` and `menu.set`
- [cinematics.md](apps/studio/cinematics.md): cutscenes in Studio: the timeline read from a script, the timeline panel (tracks, cut styles, moved calls), possess and record a take, the main menu flythrough, play and stop in the paired game, camera point edits, scrub and look through, and the slices left
- [modeling.md](tools/mesh-edit/modeling.md): mesh kernel and the design for editing geometry, collision, lightmaps and textures
- [model-editor.md](apps/studio/model-editor.md): the model editor: a render model's section in its own window, solid, wire or textured, Blender selection and modal G, R, S, ops as undo steps, live counts, `mesh.open`, `mesh.op`, `mesh.stats`, `mesh.save`, and the save into the edit target as a `map-patch` item
- [modeling-targets.md](tools/mesh-edit/modeling-targets.md): design for the Halo 2 round trip of each modeling target: read path, edit model, write classes, what is recomputed, limits and risks for `sbsp` render geometry and collision, portals, lightmaps, `mode`, `coll` and `phmo`
- [studio-path-tool.md](tools/path-array/studio-path-tool.md): the curve tool's maths (`crates/tools/path-array`): a bezier path as a recipe, arc-length spacing, rotation-minimising frames with tilt, how pieces are fitted, and the placements it returns
- [realtime-edits.md](apps/studio/realtime-edits.md): design for sending geometry, placement add and remove, collision and texture edits to the running game without a reload: the raw overlay, the edit arena, the agent methods and the build slices
- [tag-workspace.md](tools/workspace/tag-workspace.md): design for Studio as the whole tools suite: tags extracted from the user's disc into a local tree on first start and again when layouts improve, layers, edit files, projects, kits as build steps, the incremental map build, what the game can run, and the build slices
- [announcer.md](apps/studio/announcer.md): the Announcer: announcer lines from text with a Fish Audio voice, its key in the Keychain, trimmed and brought to the retail announcer's loudness, cached, saved under the data root, and the explicit step that copies one into `content/announcer`
- [voice-cloning.md](apps/studio/voice-cloning.md): new lines in a game character's voice: a dataset of their lines from the user's disc paired with subtitles or a local Whisper, a local clone model (F5-TTS on MLX, Qwen3-TTS) in a managed Python sidecar, the fine-tune, and `voice.clone.*`
- [content-stage.md](apps/studio/content-stage.md): design for the content stage, the first map built from the tree: a test map of ours from `content/stage`, `stage.*` in Studio (open, shoot, listen, run), the fixed cameras and checks, and its slices
- [live-editors.md](apps/studio/live-editors.md): design for an editor and a preview for every tag kind: the kind registry, what each kind has and lacks, the subject, and how one write reaches Studio's preview, its own game and an attached game
- [view-gameplay-objects.md](apps/studio/view-gameplay-objects.md): design for gameplay objects over the full render in the level view: rest, hover, selected and Function states per kind (spawns, objectives and zones, items, vehicles, devices, teleporters, lifts and launch arcs, volumes, sound, decals), the fields that drive each, links, the colour language, density rules, the overlay cost and the slices
- [vr-editor.md](apps/studio/vr-editor.md): design for the VR workspace (Engine → VR): one picture (headset, left eye, body orbit, wide) beside an inspector of Performance, Hold, Body, Controls and Settings, the VR settings edited in place, a weapon's hold and grip, the Touch key map, and recording and replaying headset motion; `vr.editor.*`
- [game-view.md](apps/studio/game-view.md): design for the game's picture inside Studio: the frame ring and stream (`render.picture`), editor mode, the one game session (launched or connected), input and cameras
- [Game view cost and latency](apps/studio/notes/game-view.md) records how to measure the Studio frame stream.
- [Gamma and translucent tokens](apps/studio/notes/2026-12-06-gamma-and-translucent-tokens.md)
- [films.md](apps/studio/films.md): Films & Screenshots: the browser of the owner's films and screenshots, the film player on the theater player, the screenshot viewer, `films.*`, `film.*`, `screenshots.list`
- [fonts.md](apps/studio/fonts.md): the Font editor: Halo 2's packed fonts (not tags), the glyph grid, brush, metrics, kerning, the sample as the game lays it out, TTF/OTF import, the italic slant for Halo 1's HUD, Save, `font.*`
- [pixels.md](apps/studio/pixels.md): the Pixels bench of a bitmap tag: paint layers, strokes into the paired game, import, mips, resize and format, UV wires, Save as a `raw` patch
- [asset-makers.md](apps/studio/asset-makers.md): Make one like this (a brief from an asset's measured traits, candidates beside the original, Keep) and Make with code (a generator script run in a sandbox, sliders from its params), `make.*`, Halo 1, 2 and 3 assets
- [texture-editor.md](apps/studio/texture-editor.md): a bitmap tag's editor: zoom, pan, pixel grid, channel and mip views, the 3 x 3 tiled preview with its seams, the tools, the selection's move, copy and paste, adjustments with a live preview, the save cost, PNG drop, `bitmap.move`, `bitmap.adjust.preview`, `bitmap.save`
- [Studio design standards](apps/studio/design-standards.md) for colours, control states, spacing and icons
- [frame.md](apps/studio/frame.md): the Studio frame: Here, Chain, Bench; the node types and destinations, the chip, the chain's hops and back, the peek and the edit strip's level or every-map scope
- [inspect.md](apps/studio/inspect.md): design for Inspect, Studio paired with the running game: time (pause, step, speed, the ring), a pick in the game picture explained on the Bench (a pixel's passes, lights, lightmap texel and fog; a face's neighbours and seam findings; an AI's stack, perception, path and decision trace), the layer tree with Off and Solo, declared `render.param` values that bake into tag patches, view modes and the render-target browser, physics, scripts and timers, the new game methods and the slices
- [benches.md](apps/studio/benches.md): design for seven Bench bodies on the frame (HUD, Screen, Cutscene, Motion, Lip sync, Effect, Light): what each edits, its layout on the Bench and Here, how an edit becomes a patch, the loop with the game (`game.preview`), its AI tools, its methods and its slices with a proof each; the build order and the decisions
- [bytes-lens.md](apps/studio/bytes-lens.md): a tag's Bytes lens, a hex editor that knows the fields: tints per field, a field tree synced with Fields, typed readings and edits with undo, find, go to, bookmarks, changes from the file, and `tag.bytes`
- [clouds-editor.md](apps/studio/clouds-editor.md): the `clds` tag's own editor: the map's cloud layer drawn in 3D by the game's cloud march, style tiles, handles for its place, depth, size, stretch and wind, and bars and swatches for the rest
- [light-lens.md](apps/studio/light-lens.md): the level's Environment tool: the sun, lightmap, live bounce, atmosphere and cloud values as live dials in Studio's own state, and Save to scenario, which writes the tuned sky light into the map's `content/sky` item
- [environment-state.md](apps/studio/environment-state.md): where the Environment tool's values live (the renderer's process-global parameters, no game) and how Cmd+Z takes back its edits
- [light-bake-background.md](apps/studio/light-bake-background.md): the level's lighting bake kept current in the background: what an edit invalidates, the scheduler, what the baker can bake per area, the foot line and `lighting.bake.status`
- [bsp-editing.md](apps/studio/bsp-editing.md): the Geometry tool's edit mode on the level's own geometry: pick, select coplanar, move, extrude, delete, merge with the level collision kept in step, the rebake note, and Save as a `map-patch` item; `bsp.mesh.*`
- [bsp-surgery.md](apps/studio/bsp-surgery.md): BSP surgery in the Geometry tool: snip a piece of the level to an instance or within the structure, move or copy it, the structure kept sealed; `bsp.mesh.snip`, `bsp.mesh.sealed`
- [blockout.md](apps/studio/blockout.md): design for getting a new map off the ground: Block-out mode in the World (brushes, snaps, the grid, gauges from Master Chief and the vehicles, play-test in the running game), how brushes and a height grid become a structure BSP with collision, portals and light, the sketch and tips to terrain pipeline (`plan.yaml`, the tip vocabulary, the generator, base textures, the check pass), the `h2-blockout` skill, packages, slices, risks and decisions
- [concepts.md](apps/studio/concepts.md): design for three proposal flows over a block-out: sketch to block-out (underlay and scale, the Plan tool, the gridded sheet an agent reads, review before generation), block-out to concepts (views, clay, depth, normal and id passes, briefed paintings, the Concepts board, cost limits, `concept.*`), and a chosen concept to a look (`look.yaml`, measured region palettes, material ranking, mood, `look.*`, Accept as one undo step)
- [visual-bible.md](apps/studio/visual-bible.md): design for Studio's visual bible: reference cards (evidence, measured / estimated / authored values, rules, material bindings), the catalogue on disk, capture through the agent API with the proposed `reference.*` methods, briefs for `plan.generate` and the AI asset tools, review states, and the first thirteen cards for Human, Covenant and Forerunner.
- [studio-redesign.md](apps/studio/studio-redesign.md): design for Studio redone as one window over the tag tree of every map, where opening a tag opens the editor for its kind; packages as the one format for all added content (manifest, item kinds, load order, the game's single rewrite, Live sharing, signing and credit) with each current content path mapped onto one; the animation editor and the sound editor; where the other editors dock; and the build slices
- [ui-quality-gate.md](apps/studio/ui-quality-gate.md): the test gate over Studio's panels: four fixtures per panel (empty, loaded, error, lost session), every workspace drawn at compact and normal sizes at 1x and 2x, geometry checks for overlap, clipping and unreachable actions, and `shell.capture`
- [update.md](apps/studio/update.md): Studio and the game it started noticing a newer binary on disk, the bar items "Update ready · Restart", "Game out of date · Restart game" and "Restart needed", the restart that reopens the level and chain, `studio.update` and `studio.restart`
- [native-menu.md](apps/studio/native-menu.md): the macOS system menu bar built from Studio's command list: the menus, key equivalents, and the per-frame state and pick protocol
- [studio-console.md](apps/studio/studio-console.md) covers the interactive shell, job forms, output and Studio job API.
- [studio-chat.md](apps/studio/studio-chat.md) covers the Chat, Studio's one conversation: a Rush session on the user's Claude or Codex sign-in that drives the whole app but the owner's verdicts, its sign-in card, the `rush` commands Studio runs and its socket.
- [studio-agent.md](apps/studio/studio-agent.md) designs the in-Studio agent: the Agent view, the Rush setup and agent home, and the scope that limits the session to Studio.
- [rules-editor.md](apps/studio/rules-editor.md): design for editing game type scripts in Studio with Monaco in one embedded web view: the panel, the `h2 rules lsp` link, agent edits, packaging, security and slices
- [studio-flow.md](apps/studio/studio-flow.md): design for one way through Studio: every asset opens its editors from a shared header, links to what it uses and what uses it, one preview, check, save and undo for every kind, voices and the announcer as assets, and the slices
- [playtest.md](apps/studio/playtest.md): design for headless bot matches on the map being edited: static checks, the spatial trace, heatmaps, spawn, flow, sightline, item and stuck-spot overlays, seeds, before and after, and what a fresh map needs
- Notes: [2026-12-07-c20-h2-ai.md](apps/studio/notes/2026-12-07-c20-h2-ai.md) (c20's Halo 2 AI setup against the Encounters tab: the gap table and what remains), [2026-12-07-level-navigation-duplicates.md](apps/studio/notes/2026-12-07-level-navigation-duplicates.md) (every path to each level thing before the two homes), [2026-12-07-live-edit-audit.md](apps/studio/notes/2026-12-07-live-edit-audit.md) (every edit Studio sends to a paired game, what the game does with it, and what moved from reload to in memory), [2026-11-24-studio-flow-survey.md](apps/studio/notes/2026-11-24-studio-flow-survey.md) (three journeys through Studio read from the code, and where each loses the person), [2026-11-23-realtime-survey.md](apps/studio/notes/2026-11-23-realtime-survey.md) (what a live edit of each tag group does today and what realtime needs, sized), [game-view.md](apps/studio/notes/game-view.md) (the game view's cost and latency, not yet measured), [tag-field-names.md](tools/workspace/notes/tag-field-names.md) (the sources of tag field names, their links and licences), [tag-workspace.md](tools/workspace/notes/tag-workspace.md) (the project build's cold, warm and one-tag timings, not yet measured)

## Working on the repository (`dev/`)

- [crate-structure.md](dev/crate-structure.md): crate domains, dependency checks, composition and the crate table
- [multi-game.md](dev/multi-game.md): other games in the engine: the `games` domain, `<game>-<role>` names and the seams
- [cross-game-data.md](dev/cross-game-data.md): one game's content in another's sandbox: facets a converter fills once, gaps the build fills by role, steps routed by the match's model; the pairwise patches it replaces
- [build-iteration-plan.md](dev/build-iteration-plan.md) covers warm desktop builds, crate dependencies and live shader and Rust reload.
- [2026-12-03-build-iteration.md](dev/notes/2026-12-03-build-iteration.md) records the two-day desktop build audit and the plan review.

## Tools (`tools/`)

- [ghidra.md](apps/cli/ghidra.md): the Ghidra project of the retail XBE with the repo's knowledge applied: `h2 ghidra export` (the JSON), `h2 ghidra build` and the apply script (`crates/apps/cli/src/ghidra`, `scripts/ghidra-scripts`)
- [graph.md](apps/cli/graph.md): the retail XBE's call and global-data graph in SQLite with the Rust/lifted ownership overlay, and `h2 graph` queries (`callers`, `path`, `reach`, `touches`, `boundary`, `vital`, `dead`, `clusters`, `core`, `cut`) for choosing what to port (`crates/recompiler/analyze/src/access.rs`, `crates/apps/cli/src/graph`)
- [notes/islands.md](tools/notes/islands.md): dated: the single-entry islands of retail Halo 2 against now, as a treemap, and what can be cut
- [port.md](apps/cli/port.md): `h2 port plumb <cluster>`, the static rewrite tool of hybrid porting: calls across the cut, guest calls and raw field access into one form, plus the cluster's registration rows (`crates/apps/cli/src/port`)

## Reviews

Dated reviews of the code or a plan, frozen on their date. The design pages
hold what was done about their findings.

- [2026-11-16-frame-time.md](reviews/2026-11-16-frame-time.md): why gameplay runs at about 18 fps against a 33.3 ms budget, with ranked structural changes
- [2026-11-20-architecture.md](reviews/2026-11-20-architecture.md): a read of the whole repository (recompiler, runtime, hooks, renderers, crate structure) and an ordered list of ten changes
- [2026-11-20-vibey-lighting.md](reviews/2026-11-20-vibey-lighting.md): the Vibey lighting design against the public record of the 2003 renderer and against FrameScene: what holds, what is stale, what was missing
- [2026-11-20-sim.md](reviews/2026-11-20-sim.md): how the Halo 2 sim works, why it is slow, and a critique of the rewrite plan

## About these docs (`meta/`)

- [docs-style.md](meta/docs-style.md): how docs here are written, where each kind goes, the evidence labels and the checker
