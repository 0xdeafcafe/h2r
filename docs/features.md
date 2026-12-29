# Features, speed and roadmap

Status: Built, as a reference. Each row's state is the state its own page gives; where they differ, the linked page wins.
Code: the pages linked from each row.
Switch: none of its own; the switches it names are listed in [switches.md](runtime/switches.md).

The [README](../README.md) explains how to run Halo 2. Use the table
below to check which features work on your platform and find the
implementation guides. [Speed](#speed) separates measurements from
targets and work in flight.

**Built**: works in the game or the tools. **Partly built**: some of it
works, and its page says which part. **Design**: written up, not built.

## Features

| Area | Feature | State | Docs |
| --- | --- | --- | --- |
| Recompiler | XBE analysis (about 18,700 functions), x86 to IR to C11, clang build with source and object caches | Built | [LIFTER](recompiler/README.md), [cache](recompiler/emit/build-cache.md) |
| | Native x87 and SSE fast paths, inline guest RAM, direct calls (all on by default) | Built | [x87](recompiler/emit/x87-native.md), [memory](recompiler/emit/guest-memory.md) |
| | Cranelift fast start with an optimised clang build in the background, opt-in (`H2_TIER=bridge`); inline fast memory, direct calls and native floating point open | Partly built | [fast tier](recompiler/clif/cranelift-tier.md), [player](apps/app/app.md) |
| Runtime | Xbox kernel, XAPI, saves and storage replaced in Rust, on a deterministic logical clock with checkpoints | Built | [BOOT](runtime/boot.md), [storage](runtime/vfs/storage.md) |
| | Direct3D 8 on wgpu (push buffer, NV2A shaders to WGSL), render thread, merged passes | Built | [d3d](graphics/d3d.md), [graphics](platform/gfx/graphics.md) |
| | DirectSound mixer, native WMA, Bink playback with optional offline movie conversion | Built | [audio](platform/audio/audio.md), [movies](formats/movies/movies.md) |
| Player | `h2 play`: window, sound, keyboard, mouse, pads; any level or map from the command line; `--follow` rebuilds as master moves | Built | [app](apps/app/app.md), [levels](apps/app/level-boot.md) |
| Agent API | `h2 serve` runs the game headless with a JSON-RPC socket; `h2 agent` queries state, drives input, waits on conditions, saves and restores state, replays scenarios | Built | [agent API](extensions/agent/agent-api.md) |
| Sim and hosts | Headless simulation: Halo 2 matches without a window, bots on a host | Built | [sim](live/sim-bench/sim.md) |
| | Dedicated and light hosts for Live matches | Partly built | [dedicated host](live/live-server/dedicated-host/dedicated-host.md) |
| Platforms | macOS (Metal) | Built | [building](apps/cli/building.md) |
| | iPhone and iPad app, with touch controls | Built | [iOS](apps/h2host/ios.md) |
| | Apple TV app: boots to the menu and plays the bundled levels, slowly | Partly built | [tvOS](apps/h2host/tvos.md) |
| | Linux desktop and SteamOS on a Steam Machine via Buck2 | Built | [Linux and SteamOS](apps/app/steamos.md) |
| | Meta Quest 3 streams stereo views from a Mac over USB and returns head and controller poses | Built | [Quest client](../ship/platform/quest/README.md), [head and hands](extensions/game/vr-head-look.md), [menus](extensions/game/vr-menu-panel.md) |
| | Windows x64 desktop host. Booting from disc on a PC needs hardware verification | Partly built | [windows](apps/app/windows.md) |
| | Xbox in Developer Mode (UWP app): runs on a Series X and presents frames while the title boots; pads and levels are not verified | Partly built | [xbox](apps/uwp-host/xbox.md) |
| Graphics | Native GPU renderer, on by default: world, objects, lights, shadows, transparents, decals, particles, fog, water, post, HUD and UI. Scene lists are built in Rust, the guest's opaque handlers are skipped, geometry is cached across frames, and anything it can't take falls back to D3D (`impl.render.native=off` turns it all off) | Built | [native renderer](engine/native-render/native-renderer.md) |
| | Native and fixed resolutions, arbitrary display aspect, live resize and one copy drawn at display size in every session | Built | [high-res](engine/native-render/post/high-resolution.md) |
| | Choose Retail lightmaps or Evolve lighting with per-pixel lights, live shadows and bounce | Built | [Graphics options](engine/native-render/post/graphics-options.md) |
| | Save a fixed hour or cycle in Studio. Choose the hour a match is lit for, or start the clock, in Quick Options, More Options or the game type (`time_of_day = dusk`, `day_night = true`); a script can change it as the match runs | Built, in-game verification pending | [Day and night](engine/native-render/lighting/day-night.md#map-and-match-defaults), [the match's hour](extensions/game/match-time-of-day.md), [game types](formats/variants/rules-variants.md#quick-options-in-the-lobby) |
| | 60 and 120 fps over the 30 Hz tick: the setting, determinism harness and the frame owner's display frames between two scenes | Partly built | [high-framerate](extensions/game/high-framerate.md) |
| Game | Expanded settings screens: Video, Controls, FOV, voice | Built | [settings](formats/settings/settings-menu.md) |
| | Campaign skulls per profile, a Skulls page, our own skulls | Built | [skulls](extensions/game/skulls.md) |
| | 18 game variants as built-ins, each a rules script: the community classics (Zombies, SWAT and more), a Superbounce practice mode and the scripted Siege, Gun Game, Race and VIP | Built | [variants](formats/variants/community-gametypes.md) |
| | Aim assist strength setting | Built | [aim assist](extensions/game/aim-assist.md) |
| | A Pogo Stick as Superbounce's secondary weapon, in three looks: ridden in the air with a trick for each bounce of a chain, behind a chase camera | Partly built | [pogo stick](live/superbounce/pogo-stick.md) |
| | Multiplayer bots (Clankers) join hosted matches as phantom peers, and controller ports stay for people; their nav meshes build in the background, again when a map or the generator changes (`H2_BOTS_NAV_AUTO=0` turns that off) | Built | [bots](live/bots/bots.md) |
| | Multiplayer Map Pack installed from your own disc (`h2 import-mappack`, or `mappack.iso` beside the disc) | Partly built | [map pack](formats/content/map-pack.md) |
| | New, edited and patched maps as packages, shared over Live, with a Mods screen; map variants in a package play from the lobby; Serenity deltas open | Partly built | [maps](formats/content/maps.md) |
| | More than one campaign: picker and per-campaign progress | Built | [campaigns](games/h1-runtime/campaign-picker.md) |
| | Halo 1 health model and meter | Built | [health](games/h1-runtime/health.md) |
| | Theater: `.h2film` recording, in-game library, director cameras and seek from compatible keyframes | Partly built | [theater](live/theater-state/theater.md), [film format](live/film/film-format.md) |
| | Forge: the monitor's in-game editing (pick up, manipulate, undo and redo, the object menu, a Properties page) over a document and edit log with `h2 forge` package builds; movement snap, Coordinates and Live sharing are design | Partly built | [editing](extensions/forge/forge-editing.md), [forge](extensions/forge/forge.md), [design](extensions/forge/forge-design.md) |
| Halo 1 | Halo 1 campaign levels convert offline into Halo 2 maps for the Halo 2 engine, with Halo 1 assets and a Halo 2 setting | Partly built | [campaign](games/h1/campaign/campaign.md) |
| | The 13 Halo 1 multiplayer maps convert to Halo 2 maps (collision, BSP, MOPP, objects, shaders) | Built | [h1 multiplayer](games/h1/multiplayer/multiplayer.md) |
| | Halo 1 maps, bitmaps, models and animations read and converted to Halo 2 tags | Built | [h1 format](games/h1/assets/map-format.md), [models](games/h1/objects/models.md) |
| Halo 3 | All 11 Xbox 360 multiplayer maps and experimental campaign imports for nine missions. Arrival and Epilogue can be walked, without their films. Campaign progression is incomplete. | Partly built | [Halo 3 import](games/h3/import.md), [materials](games/h3/materials.md) |
| Sandbox | Switch between the map's native sandbox, Halo 1, Halo 2 and Halo 3. Mix HUD, weapons, vehicles, characters and gameplay in Custom | Built | [Settings](games/h1/asset-store.md#settings), [apply to a running game](extensions/agent/agent-api-sandbox.md) |
| Input | Remappable bindings, input timelines, typing into the game's keyboard | Built | [input](platform/input/input.md) |
| | Button icons that follow the pad (Xbox, PlayStation, keyboard); extra button layouts | Built | [icons](platform/input/button-icons.md), [layouts](platform/input/controller-layouts.md) |
| | DualSense: speaker routing and the mute button; the microphone is a design | Partly built | [PlayStation](platform/audio/playstation-audio.md) |
| | Steam Controller | Built | [Steam](platform/input/steam-controller.md) |
| Live | Service: accounts, friends, teams, invites, stats, title files, cloud saves, custom maps, a relay | Built | [live](live/live.md), [API](live/live-server/api/live-api.md) |
| | In the game: sign-in, matchmaking, custom games browser with saved filters | Built | [matchmaking](live/live-hle/live-matchmaking.md), [custom games](live/live-custom-games.md) |
| | Co-op campaign over Live | Built | [co-op](live/coop/live-coop.md) |
| | Cloud saves: profiles, campaign progress, variants and settings follow the account | Built | [cloud saves](live/cloud-saves/live-cloud-saves.md) |
| | Web app: dashboard, stats site, live top-down map, replays, admin | Built | [web](../web/README.md), [web-app](live/web/web-app.md), [admin](live/live-server/admin/live-admin.md), [art](live/live-server/art/live-art.md) |
| | Hosting: Docker with Cloudflare Tunnel, SQLite and R2; or Cloudflare Workers | Built | [hosting](live/live-server/live-hosting.md), [Workers](live/live-worker/live-worker.md) |
| Studio | The native editor opens maps, edits tags and follows references across assets. Imports reports the status of each Halo 1 and Halo 3 map | Built | [Guide](apps/studio/README.md), [imports](apps/studio/imports.md), [tags](apps/studio/tag-editing.md) |
| | Sketch a map, shape its geometry, light rooms and place AI encounters | Partly built | [Block-out](apps/studio/blockout.md), [geometry](apps/studio/bsp-editing.md), [lighting](apps/studio/light-lens.md), [encounters](apps/studio/encounters.md) |
| | Preview models, edit textures and audio, pose rigs and tune tracked hands | Partly built | [Models](apps/studio/model-editor.md), [pictures](apps/studio/design/picture.md), [audio](apps/studio/rich-editors.md), [VR](apps/studio/design/vr.md) |
| | Edit game types, HUDs, menus, playlists and cinematics. Playtest with bots | Partly built | [Menus and HUD](apps/studio/design/hud-ui.md), [setup](apps/studio/game-setup.md), [cinematics](apps/studio/cinematics.md), [playtests](apps/studio/playtest.md) |
| | Review Git changes per asset, stage and commit edits, and work with agents in the editor | Built | [Versions](apps/studio/project-history.md), [assistant](apps/studio/assistant.md), [API](apps/studio/agent-api/agent-api.md) |
| Tools | `h2 lab`: remote builds and agent-driven play, input replay and profiling over SSH | Built | [lab](apps/cli/lab.md) |
| | Tag decoders (`h2 bitmap`, `sound`, `ui`, `hs`, ...), map builder, profiler, benchmarks | Built | [formats](README.md#data-formats-and-tags-formats), [perf](tools/perf/profiling.md) |

## Speed

Three different things, kept apart. Only the first table holds numbers
anyone has taken.

### Measured

| What | Before | After | Where |
| --- | --- | --- | --- |
| Native world prep | 5.9 ms/frame | 0.19 ms/frame | Headless Metal, Old Mombasa gameplay, 4x, 2026-11-20 |
| World upload | 3.1 MB/frame | 38 KB/frame | same |
| Guest opaque handlers skipped | 0 | 124 handlers (291 draws) per frame | same |
| Dedicated host, Waterworks, 4 bots | 14.96 ms/tick | 14.12 ms/tick | Five-minute run, same seed, 2026-11-20 |
| Dedicated host, Lockout | 9.07 ms/tick | 8.49 ms/tick | same |
| Campaign frame rate | | steady 30 fps, dips with 6+ enemies | Owner's M3, 4K, 4x |
| Headless gameplay, 600 ticks, native on vs off | 34.3 fps (off) | 32.4 fps (on) | Old Mombasa, 4x, M3, quiet machine, 2026-11-20 |
| Flat guest RAM, Waterworks 2v2 | 10.11 ms/tick (off) | 21.67 ms/tick (on), state diverges at tick 6 | 3600 ticks, same seed, 2026-11-20 |

Two of those rows are regressions. The native renderer (on by default) is
about 6% slower than the D3D path at 4x in that run (its submit is
1.4 ms/frame dearer, with object and light fallbacks still drawing through
the guest), and flat guest RAM (off by default) doubles the tick and breaks
determinism. The host numbers are one run each, and same-build
repeatability on Waterworks is open ([sim-budget.md](live/sim-bench/sim-budget.md)).
The A/B record of the native renderer, including the rounds that were
slower than D3D, is in [native-ab.md](graphics/notes/native-ab.md); the
gameplay frame budget is in
[gameplay-budget.md](live/sim-bench/notes/gameplay-budget.md).

<img src="images/readme/measured-costs.svg" alt="Bar chart of the measured costs before and after" width="100%">

### Targets

| Target | Measured |
| --- | --- |
| Uncapped frame rates; a locked 30 fps at 4x on an M3 first | 32-34 fps headless, dips with 6+ enemies |
| Sim about 2x faster per tick: Waterworks at 7.48 ms/tick | 14.12 ms/tick |
| One render path: sim, then native render, nothing drawn twice | Native on by default; 0 reference-copy draws in the measured scene, other scenes unchecked |

### In flight

Built or being built, not measured. The figures are estimates, not timings.

| Work | Estimate |
| --- | --- |
| 32 native sim functions replacing guest code | 0.5-0.6 ms/tick for each batch |
| SIMD transform and collision | not estimated |
| Pipelined frames (tick N+1 overlapping frame N) | not estimated |

<img src="images/readme/render-pipeline.svg" alt="Render pipeline before and after: guest front-end, D3D translate, two copies; then native scene lists and one native render" width="100%">

## Roadmap

No dates. Items move when they are measured, not when they are written down.

<img src="images/readme/roadmap.svg" alt="Roadmap: now, next, later" width="100%">

**Now**

- A locked 30 fps at 4x on an M3: the rest of the gameplay frame and the
  residual render callers
  ([native-renderer.md](engine/native-render/native-renderer.md),
  [gameplay-budget.md](live/sim-bench/notes/gameplay-budget.md)).
- Measure the in-flight sim work (flat guest RAM, the native sim batches) on
  the Waterworks and Lockout cases ([sim-budget.md](live/sim-bench/sim-budget.md)).
- Fidelity gaps, such as point sprites and the open items in
  [BOOT.md](runtime/boot.md) and [shaders.md](formats/shaders/shaders.md).

**Next**

- SIMD transform and collision; rewrites of the hot guest families in
  [sim-budget.md](live/sim-bench/sim-budget.md), toward 7.48 ms/tick on Waterworks.
- One render path: every scene native, the D3D fallback for leftovers only.

**Later**

- 60 and 120 fps over the 30 Hz tick in the game, and the rest of Vibey lighting.
- Broader recording and sharing in Theater, in-game Forge tools, and Firefight with networked AI.
- Verify Windows startup from disc and test controllers and levels on Xbox Series X.

## Not verified

- The rows marked Partly built list their open items on their own pages.
- The frame rates above 30 fps are not measured on this page; the
  60 and 120 fps work's own record is [high-framerate.md](extensions/game/high-framerate.md).

## Related

[ARCHITECTURE.md](ARCHITECTURE.md), [building.md](apps/cli/building.md),
[app.md](apps/app/app.md), [live.md](live/live.md).
