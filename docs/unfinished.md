# Unfinished features

Status: Reference. Collected from the status line of each feature's own page; where they differ, the linked page wins.
Code: the pages linked from each row.
Switch: none.

| Section | What it lists |
|---|---|
| [Built, not connected](#built-not-connected) | code that exists and nothing uses |
| [Half built](#half-built) | part works, part is missing |
| [Built, never tried for real](#built-never-tried-for-real) | written, but not seen in a game, window, browser or device |
| [Designed only](#designed-only) | a page and no feature |

A status line can lag behind the code. Check the linked page and its code
before picking a row up. Finished features are in [features.md](features.md).

## Built, not connected

| Feature | What exists | What it needs |
|---|---|---|
| [Show channel on System Link](formats/rules/rules-world-api-limits.md) | `crates/live/show-lan`, the LAN carrier and its tests | wiring into System Link, which waits on research item R10 |
| [Studio curve tool](tools/path-array/studio-path-tool.md) | `crates/tools/path-array`, the path maths | the `[path]` tool, the `path.*` API, the Level and Forge targets |
| [Incursion regions](apps/studio-director/incursion-regions.md) | regions built, measured and fitted to retail archetypes offline | something that places them in a run |
| [Incursion retail interiors](apps/studio-director/retail-interiors.md) | chunks and joins cut offline | the Director laying them |
| [Halo 1 shared map](games/h1-runtime/shared-map.md) | the sandbox layer, as the asset store | the appendix that removes repeated raw bytes from each image |

## Half built

### Playing the game

| Feature | Works | Missing |
|---|---|---|
| [60 and 120 fps](extensions/game/high-framerate.md) | blended cameras, objects, first-person models and lights | particles and effect geometry, 120 measured in game, variable refresh |
| [Skull sets](extensions/game/skulls.md#skull-sets) and [campaigns](apps/studio/game-campaigns.md#what-a-missions-settings-do) from Studio | picking a set, the campaign list, a mission's settings; tests only | a run in the game, a message for a set's strengths in co-op, a settings check on System Link, Studio's own play button sending the settings |
| [Game options](extensions/game/game-options.md) | added choices, the More Options page, movement speed, extra weapons | team size, slots 15, 16 and 20 in the game's editor rows, lobby texts, names with any character |
| [Party lobby](extensions/game/party-lobby.md) | the GAME MODE picker | the prompt line's tag edit, the host's mode on Xbox Live |
| [UI in maps](extensions/game/ui-in-maps.md) | our screens as tags in each map | the levels' maps, text and picture blocks, dialog classes |
| [Map packages](formats/content/maps.md) | loading, slots, Live sharing, the Mods screens | `map-variant` packs, Serenity deltas |
| [Multiplayer Map Pack](formats/content/map-pack.md) | import and automatic install | playing the maps on 1.0 confirmed, running the title update |
| [Pogo Stick](live/superbounce/pogo-stick.md) | the weapon and its tricks | the Elite's own pose set |
| [Scripted HUDs](tools/hud-kit/hud-kit.md) | the kit, prompts, banners, navpoints, the Superbounce and Firefight HUDs | the slices its page lists as open |
| [DSP effects](platform/audio/dsp-effects.md) | the core effects | function-driven parameters, chorus, headset effects |
| [DualSense audio](platform/audio/playstation-audio.md) | speaker routing, the mute button | the microphone |

### Forge, Firefight and game types

| Feature | Works | Missing |
|---|---|---|
| [Forge editing](extensions/forge/forge-editing.md) | moving, snapping, undo, the object menu, Properties, Links and Nav tools | the other tools in [Forge features](extensions/forge/forge-features.md) |
| [Map variants](extensions/forge/forge-map-variants.md) | the document, save and load, the lobby pick, objects by game type, AI ground | V3 to V6, V8 and V9: joiners' checks, Live upload and listing, playlist entries, web pages, the Studio side |
| [Map variant screens](extensions/forge/forge-map-variants-ui.md) | most of the Forge screens | Upload to Xbox Live, goal game types in the map picker |
| [Forge block-out pieces](extensions/forge/forge-blockout.md) | shapes, natural pieces, dev textures | the later slices |
| [Forge Firefight](extensions/forge/forge-firefight.md) | AI ground, wave sets in the document, the HUD | the rest of the design |
| [Firefight](formats/firefight/firefight.md) | waves, director, home bases, host runtime | the open stages on its page |
| [Rules engine](formats/rules/rules-engine.md) | the language, the VM, the workbench, the host runtime | its page records the host runtime as run on invented memory only |
| [Rules world API](formats/rules/rules-world-api.md) | messages, script HUD, moving objects, events, bot orders, modules | `say`, `sound_at`, `music` and `announce`, generic AI orders, skull writes, advanced data |
| [Rules without carriers](formats/rules/game-types-without-carriers.md) | Slayer scripts, zones, the flag, bomb and ball as objects | the slices left on its page |
| [Game type markers](formats/game-markers/gametype-markers.md) | drawing in Studio, Forge and play | the remaining marker slices |

### Live, theater and bots

| Feature | Works | Missing |
|---|---|---|
| [Theater](live/theater-state/theater.md) | recording, library, film page, cameras, playback by exact replay | the full-fidelity state track and playback from it |
| [Film side stream](live/film/input-film.md) | capture, codec, start points | the tunnel frame that carries it |
| [Replay fidelity](live/web/replay-fidelity.md) | the game clock, chunked recording, archives, interpolation | denser spectator fields, codec 2 |
| [Viewer effects](live/web/viewer-effects.md) | damage bars, ticks, kill confirms | the shared combat effects pool |
| [AI over the network](live/actor-net/ai-networking.md) | actor channel, client puppets, digests, films | item P7 and the later steps |
| [Native replication](live/netcode-options.md) | the datagram path, objects and players, acknowledgements, events | the rest of option (c)'s steps |
| [Voice chat](platform/voice/live-voice.md) | the headset and microphone, once a microphone is chosen in settings, and the mute list | the rest of the page, and its checks in a Live match |
| [Browser peers](live/live-hle/webrtc-peers.md) | two native consoles over WebRTC | parties of three or more with a browser, host migration, TURN |
| [Dedicated hosts](live/live-server/dedicated-host/dedicated-host.md) | hosts for Live matches | the open items on its page |
| [Live federation](live/live-security.md) | nothing | §5 |
| [Clanker bounce search](live/bots/training/bounce-search-fork.md) | the search, the fork, the command | measured costs and trial outcomes |
| [3D dashboard](live/web/xdash.md) | main menu, Games, sign in, sounds | create account in the scene, the [game picker](live/web/xdash/games.md), [Settings](live/web/xdash/settings.md) icons, the [message](live/web/xdash/overlays.md) progress bar |

### Halo 1, Halo 3 and other imports

| Feature | Works | Missing |
|---|---|---|
| [Halo 1 campaign](games/h1/campaign/campaign.md) | all ten levels convert | behaviour checks past a30 ([parity](games/h1-runtime/parity.md)) |
| [Halo 1 physics](games/h1/physics.md) | slices 1 to 17 and 19 | slice 17's render check and slice 18 |
| [Halo 1 Race](games/h1/multiplayer/race.md) | checkpoints and the three race types | vehicle reach, the height test, best-lap times |
| [Halo 1 sounds](games/h1/assets/global-sounds.md) | water, grenades, falling, announcer, alarms | flashlight, melee material and co-op teleport sounds |
| [Halo 1 shaders](engine/native-render/h1-shaders.md) | the base, layouts and `spla` | every other shader group draws a placeholder |
| [Halo 1 live reflections](engine/native-render/h1-live-reflections.md) | slices 1 to 4 | slices 5 to 10 |
| [Halo 3 maps](games/h3/import.md) | 11 multiplayer maps and nine missions import | many materials are placeholders, ambience is unheard |
| [Halo 3 campaign](games/h3/campaign.md) | encounters and automatic changes | every mission has gaps in progression or presentation |
| [Halo 3 players](games/h3/bipeds.md) | slices 1 to 9: movement, jumping, shields and damage | the later slices |
| [Halo 3 weapons](games/h3/weapons.md) | weapons, grenades, powerups | effect parts beyond sounds, damage, decals, particles and lights |
| [Halo 3 lighting](games/h3/dynamic-lighting.md) | diffuse, Dynamic shadows, the live sun | the gel, local specular, PRT, the other probe rays |
| [Campaign Evolved](games/campaign-evolved/import.md) | E10 as a grey box, player weapons staged | portals, lighting, textures on the level; [loading blocks](games/campaign-evolved/geometry.md) the gameplay proof |
| [Vista maps](formats/map/vista-import.md) | two maps import, load and draw | shaders no rule fits are approximated |
| [MCC and Vista export](formats/map/cache-targets.md) | a tag set exports | MCC raw resources; no exported map has been loaded |
| [Capabilities](dev/game-capabilities.md), [cross-game data](dev/cross-game-data.md) | the first slices of each | cross-game slices 2 to 7 |

### Studio

| Feature | Works | Missing |
|---|---|---|
| [Geometry editing](apps/studio/bsp-editing.md) | selection, shaping, painting, retexturing | the viewport gizmo; no game has loaded a saved patch |
| [Instance snipping](apps/studio/bsp-surgery.md) | cutting | saving a snipped instance, drawing the lasso in the World |
| [Mesh modelling](tools/mesh-edit/modeling-targets.md) | render geometry and render models | collision, portals, lightmap rebakes, physics models |
| [Model editor](apps/studio/model-editor.md) | one render section at a time | full materials; no game has loaded a saved patch |
| [Sound, script and curve editors](apps/studio/rich-editors.md) | audition, loop, replace, lipsync, scripts, recordings | the slices not named in its status |
| [Tag editing](apps/studio/tag-editing.md) | names, units, choices, the reference picker | the later slices |
| [Live editors](apps/studio/live-editors.md), [realtime edits](apps/studio/realtime-edits.md) | the first slices of each | the later slices, among them raw sync's caller (`play/raw_sync.rs`) |
| [Cinematics](apps/studio/cinematics.md) | playing, camera edits, recording, package cinematics | a map's own title and flag edits, seeking in game |
| [Pose studio](apps/studio/pose-studio.md) | posing under the game's renderer | brow sliders, picker thumbnails, saving a pose as an animation |
| [Main menu editing](apps/studio/main-menu.md) | `mainmenu.map` elements | model scenes and the 3D backdrop, `shared.map` screens |
| [Playtest](apps/studio/playtest.md) | static checks, the runner | the rest of the design; `playtest.run` is tested on fakes |
| [Play modes](apps/studio/game-view.md) | the paired Game panel, `game.start`, F5 | starting in a Forge variant or with bots (`play/mode.rs` refuses both) |
| [Sketch and concepts](apps/studio/concepts.md) | reading a sketch, the concept board | direct-manipulation gestures |
| [Inspect](apps/studio/inspect.md) | the Inspect tool, the Face lens, Shading | the Targets lens |
| [Click to edit](apps/studio/click-to-edit.md) | C1 to C3 | the later slices |
| [Gameplay objects](apps/studio/view-gameplay-objects.md) | markers, grouping | links, motion and flight previews |
| [Changes page](apps/studio/changes-page.md) | Now, History, Stack | Against disc |
| [Package journal](tools/workspace/package-journal.md) | writes, renames, reverts over the API | the History tab, `change.move`, the other writers |
| [Rules editor](apps/studio/rules-editor.md) | the single-script editor | the multi-document editor, scoped agent edits |
| [Studio agent](apps/studio/studio-agent.md) | grants, the listener, two admitted methods | anything that opens the listener |
| [Extract](apps/studio/extract.md) | sounds, models, bitmaps, strings, placements | BSP geometry, sound permutation names, an `h2` command |
| [Loading](apps/studio/loading.md) | levels on a worker | a browsed map's tags, bitmaps, models and saves still block the UI |
| [Sky library](apps/studio/sky-library.md) | local presets in Studio | the game reading a local preset |
| [Agent sweeps](apps/studio/agent-api/agent-api-sweep.md) | `held-weapons` at `draft` | the game tier, the other kinds |

### Platforms

| Platform | Works | Missing |
|---|---|---|
| [Apple TV](apps/h2host/tvos.md) | boots and plays bundled levels | speed: it is a slow spike |
| [Xbox Series X, Developer Mode](apps/uwp-host/xbox.md) | presents frames while booting | pads and levels verified |
| [Windows](apps/app/windows.md) | the x64 desktop host | playing from a disc to the menu on real hardware |
| [Quest](apps/h2host/quest.md) | the app, marked experimental | boot, gameplay and speed tested on a headset |
| [Browser](apps/h2-web/web-play.md) | reads a disc, browses tags, the 3D room | a match played in the browser |

### Engine, renderer and recompiler

The native engine work has its own trackers. These pages hold the slice
tables; this page does not copy them.

| Area | State | Tracker |
|---|---|---|
| Simulation in Rust | phases 1 to 7 partly built | [sim-rewrite.md](engine/sim-rewrite.md) |
| AI | written functions, most not hooked | [ai-boundary.md](engine/sim-ai/ai-boundary.md) |
| Havok | shells and several agents in Rust | [havok-world-design.md](engine/havok-world-design.md) |
| Objects and devices | update slices built, devices awaiting a run | [object-update.md](engine/sim-objects/object-update.md), [devices.md](engine/sim-objects/devices.md) |
| Removing Direct3D | the device is gone, some guest calls remain | [retire-d3d.md](graphics/retire-d3d.md) |
| Frame scene | slices 0 to 3 built, 4 to 6 and 8 part built | [frame-scene.md](engine/frame-scene/frame-scene.md) |
| Dynamic and Vibey lighting | direct light and shadows | [dynamic-lighting.md](engine/native-render/lighting/dynamic-lighting.md), [vibey-lighting.md](engine/native-render/lighting/vibey-lighting.md) |
| Wide geometry | store, loader, renderer, twin writer | [wide-geometry.md](engine/wide-geometry.md) |
| Fast start | opt-in, without direct calls or native floating point | [cranelift-tier.md](recompiler/clif/cranelift-tier.md) |
| WebAssembly | passes fixtures, no run of the retail image | [wasm-tier.md](recompiler/wasmgen/wasm-tier.md) |

## Built, never tried for real

| Feature | Still to do |
|---|---|
| [Halo 3 equipment](games/h3/equipment.md), [vehicles](games/h3/vehicles.md), [sound](games/h3/sound.md), [decals](games/h3/decals.md) | use, drive, hear and see them in a game |
| [Bytes lens](apps/studio/bytes-lens.md), [fonts](apps/studio/fonts.md), [camera tracks](apps/studio/camera-tracks.md), [clouds editor](apps/studio/clouds-editor.md) | open them in a Studio window |
| [Background light bake](apps/studio/light-bake-background.md) | bake a real level |
| [Voice cloning](apps/studio/voice-cloning.md) | run the whisper.cpp sidecar and tag rules against a disc |
| [Studio in the browser](apps/studio-web/web-editor.md), [web networking](apps/web-runtime/web-network.md), [web content](apps/web-runtime/web-content.md) | run them in a browser |
| [VR menu panel](extensions/game/vr-menu-panel.md), [VR Grunt carry](extensions/game/vr-grunt-carry.md) | check them on a headset or in a live game |
| [Player appearance](extensions/game/player-appearance.md) | change a living player in a run |
| [Generated nav for Forge](tools/forge-nav/forge-nav.md) | check a retail map in a running match |
| [Snapshots](runtime/snapshot/snapshots.md) | run against the game |
| [Day and night](engine/native-render/lighting/day-night.md), [adaptive exposure](engine/native-render/lighting/adaptive-exposure.md), [soft sun shadows](engine/native-render/lighting/sun-soft-shadows.md) | run the tests and look at them on screen |

## Designed only

| Feature | Page |
|---|---|
| More characters on the on-screen keyboard | [keyboard-charset.md](platform/input/keyboard-charset.md) |
| Running title updates | [title-updates.md](formats/map/title-updates.md) |
| Bot training | [bot-training.md](live/bots/training/bot-training.md) |
| Incursion space generator | [space-generator.md](apps/studio-director/space-generator.md) |
| Halo 3 particles | [h3-particles.md](engine/native-render/h3-particles.md) |
| One import path for every game | [game-import.md](dev/game-import.md) |
| Ten times faster sim | [sim-10x.md](live/sim-bench/sim-10x.md), [sim-10x-tier.md](recompiler/emit/sim-10x-tier.md) |
