# Unfinished features

Status: Reference. Collected from each feature's own page and checked against the code; where they differ, the linked page wins. The "Engine, renderer and recompiler" table is not checked here.
Code: the pages linked from each row.
Switch: none.

| Section | What it lists |
|---|---|
| [Built, not connected](#built-not-connected) | code that exists and nothing uses |
| [Half built](#half-built) | part works, part is missing |
| [Built, never tried for real](#built-never-tried-for-real) | written, but not seen in a game, window, browser or device |
| [Designed only](#designed-only) | a page and no feature |

A row can lag behind the code. Check the linked page and its code before
picking one up. Finished features are in [features.md](features.md).

| Column | Meaning |
|---|---|
| Size | S: under a day of focused change in one crate. M: several crates. L: needs research, a device or a decision |
| Needs | what closing the row takes besides code: **owner** (a decision or taste), **hardware**, **game** (a running game), **browser** or **window** (Studio on screen). Empty: code and tests are enough |

## Built, not connected

| Feature | What exists | What it needs | Size | Needs |
|---|---|---|---|---|
| [Show channel on System Link](formats/rules/rules-world-api-limits.md) | `crates/live/show-lan`, the LAN carrier and its tests | wiring into System Link, which waits on research item R10 | L | game |
| [Incursion regions](apps/studio-director/incursion-regions.md) | regions built, measured and fitted to retail archetypes offline; runs place retail ground instead (`director/live/place/ground.rs`) | something that places them in a run | M | owner |
| [Incursion retail interiors](apps/studio-director/retail-interiors.md) | chunks and joins cut offline (`h2 playspace interiors`) | the Director laying them, AI walking through the joins | L | game |
| [Halo 1 shared map](games/h1-runtime/shared-map.md) | the sandbox layer, as the asset store | the appendix that removes repeated raw bytes from each image | L | |
| [Mist on disc maps](engine/native-render/post/mist.md#from-the-fog-document) | `game::level_mist::install_packaged` takes the fog documents of the packages that are on; `ensure` finds a disc map's by name at its load | one call in `crates/apps/boot/src/packages.rs`, `at_boot`, beside `game::map_variant::install_packaged` (line 158, before `set.loaded` is moved): the bytes, `l.files[item.source]`, of every `Kind::Fog` item in `set.loaded`, in the set's order. The page has the lines. `lib.rs` does not change. The browser host makes the same call. Then make `GAME_SKIPS_THE_DISCS` false in `crates/apps/studio/src/app/level_fog.rs`: until then Studio says of each placed mist that a map of the disc does not show it | S | game |

## Half built

### Playing the game

| Feature | Works | Missing | Size | Needs |
|---|---|---|---|---|
| [60 and 120 fps](extensions/game/high-framerate.md) | blended cameras, objects, first-person models and lights; 120 can be picked and falls back to 60 | particles and effect geometry, 120 measured in game, variable refresh | L | game, hardware |
| [Skull sets](extensions/game/skulls.md#skull-sets) and [campaigns](apps/studio/game-campaigns.md#what-a-missions-settings-do) from Studio | picking a set, the campaign list, a mission's settings; tests only | a run in the game, from the campaign picker and from Studio | M | game |
| [Game options](extensions/game/game-options.md) | added choices, the More Options page, movement speed, team size, extra weapons, every weapon slot in the game's editor, lobby texts | names with any character | L | game |
| [UI in maps](extensions/game/ui-in-maps.md) | our list screens as tags in the three shared maps | the levels' maps, text and picture blocks, dialog classes | L | game |
| [Map packages](formats/content/maps.md) | loading, slots, Live sharing, the Mods screens, `map-variant` packs as the lobby's map variants | a pack played in a running game, Serenity deltas (refused by name, L) | L | game |
| [Multiplayer Map Pack](formats/content/map-pack.md) | import and automatic install | playing the maps on 1.0 confirmed (S); running the title update is [its own design](formats/map/title-updates.md) | S | game |
| [Pogo Stick](live/superbounce/pogo-stick.md) | the weapon and its tricks | the Elite's own pose set | M | owner, game |
| [Scripted HUDs](tools/hud-kit/hud-kit.md) | the kit, prompts, banners, navpoints, the Superbounce and Firefight HUDs, the scripts' objective HUDs | the colour hook and flash, the pointer's turn, the game's `hud.kit` method | M | game |
| [DSP effects](platform/audio/dsp-effects.md) | the core effects | function-driven parameters, chorus, headset effects | L | hardware |
| [DualSense audio](platform/audio/playstation-audio.md) | speaker routing, the mute button, the microphone over USB as a voice input | the microphone over Bluetooth, the DualShock 4's speaker | L | hardware |

### Forge, Firefight and game types

| Feature | Works | Missing | Size | Needs |
|---|---|---|---|---|
| [Forge editing](extensions/forge/forge-editing.md) | moving, snapping, undo, the object menu, Properties, the Objects, Links, Nav and AI tools | the Volumes, Emitters, Shape and Paint tools ([Forge features](extensions/forge/forge-features.md)) | L | owner, game |
| [Map variants](extensions/forge/forge-map-variants.md) | the document, save and load, the lobby pick, objects by game type, AI ground, joining on a variant, Live upload and listing, playlist entries, the site's pages, Studio's side | a dedicated host playing an entry's variant, a check in a running game | M | game |
| [Map variant screens](extensions/forge/forge-map-variants-ui.md) | the Forge screens, the map picker with its goal game types | the readout's ring feed, a check in a running game | S | game |
| [Forge block-out pieces](extensions/forge/forge-blockout.md) | shapes, natural pieces, dev textures, barrier rows | tag slots and live writes (BO10), the barrier's enable input, collision group options | L | game |
| [Firefight](formats/firefight/firefight.md) | waves, director, home bases, host runtime, stats, skulls, two player teams | the 16-player playlist (FF13): no cap to publish until probe P5 passes with 16 seats on the chosen host class, and a 16-player match with no actors is already at the host's CPU target. The playlist itself is then S | L | hardware, game, owner |
| [Rules engine](formats/rules/rules-engine.md) | the language, the VM, the workbench, the host runtime | its page records the host runtime as run on invented memory only | S | game |
| [Rules world API](formats/rules/rules-world-api.md) | messages, sounds, music and dialogue, script HUD, moving objects, events, bot orders, modules | generic AI orders, skull writes, `attach`, `launch`, held weapon and tag values | L | game |
| [Rules without carriers](formats/rules/game-types-without-carriers.md) | Slayer scripts, zones, the flag, bomb and ball as objects, AI ground with the reload in Forge | the `points` label on the game's own scoreboard (GT6) | M | game |
| [Game type markers](formats/game-markers/gametype-markers.md) | drawing in Studio, Forge and play, areas in a saved map, walls on every client, markers a script shows | a spawn's use (MK16) | S | owner |

### Live, theater and bots

| Feature | Works | Missing | Size | Needs |
|---|---|---|---|---|
| [Theater](live/theater-state/theater.md) | recording with the full-fidelity state track, library, film page, cameras, playback by exact replay | playback from the state track (`StateWatch` has no caller) | M | game |
| [Film side stream](live/film/input-film.md) | capture, codec, start points, frames | the tunnel frame that carries it live, its pacing, the host and client that call it | M | game |
| [Replay fidelity](live/web/replay-fidelity.md) | the game clock, chunked recording, archives, interpolation, the denser fields, powerups, players at 30 Hz, codec 2 | the campaign size target (distant actors at 5 Hz), the 2 ms browser decode target | M | |
| [Viewer effects](live/web/viewer-effects.md) | damage bars, ticks, kill confirms, active camouflage | the shared combat effects pool and the effects drawn from it | M | owner |
| [AI over the network](live/actor-net/ai-networking.md) | actor channel, client puppets, digests, films | the P7 run, joining in progress (AN9, AN10), the full creature entity (AN13) | L | game |
| [Native replication](live/netcode-options.md) | the datagram path, objects and players, acknowledgements, events | receiving creations, the correction appliers, the budget's driver, session messages, co-op's scripts, any mode moved onto it | L | game |
| [Voice chat](platform/voice/live-voice.md) | the headset and microphone, once a microphone is chosen in settings, and the mute list | voice messages, checks in a Live match | M | game, hardware |
| [Browser peers](live/live-hle/webrtc-peers.md) | two native consoles over WebRTC | parties of three or more with a browser, host migration, TURN | M | browser, owner |
| [Dedicated hosts](live/live-server/dedicated-host/dedicated-host.md) | hosts for Live matches | a remote player's join run, the [template fork](live/live-server/dedicated-host/host-halving.md) that halves memory, several slots a machine | L | game |
| [Live federation](live/live-security.md) | nothing | following other servers' logs, sign-in on a remote server, local ids for remote accounts | L | owner |
| [Clanker bounce search](live/bots/training/bounce-search-fork.md) | the search, the fork, the command | measured costs and trial outcomes | S | game |
| [Bot training](live/bots/training/bot-training.md) | `h2 sim sweep` tunes the bots' parameters | the table file, the search service, the admin views | L | game |
| [3D dashboard](live/web/xdash.md) | main menu, Games, sign in, an account by code, the Settings list, sounds | the [game picker](live/web/xdash/games.md) and per-list screens, [Settings](live/web/xdash/settings.md) icons, the [message](live/web/xdash/overlays.md) progress bar | M | owner |

### Halo 1, Halo 3 and other imports

| Feature | Works | Missing | Size | Needs |
|---|---|---|---|---|
| [Halo 1 campaign](games/h1/campaign/campaign.md) | all ten levels convert | behaviour checks past a30 ([parity](games/h1-runtime/parity.md)) | L | game |
| [Halo 1 physics](games/h1/physics.md) | vehicle and player record preparation, deletion, curve tools | host dispatch and Havok gravity integration, slice 17 render, slice 18 live comparisons | L | game |
| [Halo 1 sounds](games/h1/assets/global-sounds.md) | water, grenades, falling, announcer, alarms | flashlight, melee material and co-op teleport sounds | M | owner |
| [Halo 1 shaders](engine/native-render/h1-shaders.md) | the base, layouts and `spla`; the other groups convert to Halo 2 shaders | the other groups drawn natively | L | game |
| [Halo 1 live reflections](engine/native-render/h1-live-reflections.md) | slices 1 to 4 | first person, the world and glass, the Halo 1 family, mirrors, budgets (slices 5 to 10) | L | game |
| [Halo 3 maps](games/h3/import.md) | 11 multiplayer maps, nine missions and the two film levels import | many materials are placeholders, ambience is unheard, the films of Arrival and Epilogue do not play | L | game |
| [Halo 3 campaign](games/h3/campaign.md) | encounters and automatic changes | dialogue, music, cinematics, objective text, tactical orders, many vehicle flights, later insertion points | L | game |
| [Halo 3 players](games/h3/bipeds.md) | slices 1 to 11: movement, jumping, shields, damage, stun, the lunge | the Guardian runs (slice 12), the rules' movement override (only tests call it), Halo 3's lunge steering | M | game |
| [Halo 3 weapons](games/h3/weapons.md) | weapons, grenades, powerups, their effects' sounds, damage, decals, particles and lights | the other effect parts, pickup and swap glyph rows | M | game |
| [Halo 3 particles](engine/native-render/h3-particles.md) | each system converted to a Halo 2 one | Halo 3's own particle system | L | owner |
| [Halo 3 lighting](games/h3/dynamic-lighting.md) | diffuse, Dynamic shadows, the live sun, the first probe ray | the gel, local specular, PRT, the other probe rays | L | game |
| [Campaign Evolved](games/campaign-evolved/import.md) | E10 as a grey box, player weapons staged | portals, lighting, textures on the level; [loading blocks](games/campaign-evolved/geometry.md) the gameplay proof | L | game |
| [Vista maps](formats/map/vista-import.md) | two maps import, load and draw | shaders no rule fits are approximated | M | game |
| [MCC and Vista export](formats/map/cache-targets.md) | a tag set exports | MCC raw resources; no exported map has been loaded | L | hardware |
| [Capabilities](dev/game-capabilities.md), [cross-game data](dev/cross-game-data.md) | the first slices of each, the motion sensor's | the HUD parts and alarms, globals, unit feel, fill area, the mix matrix | L | |

### Studio

| Feature | Works | Missing | Size | Needs |
|---|---|---|---|---|
| [New vehicles](apps/studio/new-asset-flow.md) on a level made here | one of the disc's levels takes a vehicle, a recoloured picture and a mouth of one's own | a level whose map ick built refuses them (`App::kept_in_package`) | M | code |
| [A menu of your own](apps/studio/design/menu-flow.md) | made of ready parts, drawn, checked, saved and gone through in Studio; one of our existing menus is changed and opened in the game | the game opens a new one: it is a file of the checkout, not of a package, and no class of the game stands behind it (`list_class::loader_of`) | L | game |
| [Sandbox and HUD Design](apps/studio/design/hud-ui.md#sandbox-huds) | Six sources per mode, local HUD edits, fitted pictures, wide previews, hit and recharge examples and comparison | Verify the nine disc routes, live switching, edited package composition, browser imports, animated copies and live frame holds | L | [Game boundary](apps/studio/engine-needs.md), Studio and converters |
| [History](apps/studio/design/history.md) | everything that was done in one list, values, levels, models, menus, textures, sounds and texts before and after, undo of any part, looking back, save points, commits | pictures of what is not saved; the open level itself as it was; the same entries in tag forms, on placed objects and in the assistant's cards; its own API methods; a look at that page with a real package and a disc | L | window, owner |
| [Geometry editing](apps/studio/bsp-editing.md) | selection, the gizmo, shaping, painting, retexturing | re-clustering, the T-junction repair, a shader the BSP lacks; no game has loaded a saved patch | M | game |
| [Instance snipping](apps/studio/bsp-surgery.md) | cutting, moving and copying, selecting with a lasso | saving a snipped instance (slice 6), with its collision, physics and lightmap tables | L | game |
| [Mesh modelling](tools/mesh-edit/modeling-targets.md) | render geometry, render models, collision, physics shapes | lightmap rebakes; portals are shown, not edited | L | |
| [Level document](tools/scenario-edit/level-document.md) | palettes that grow, names for objects, volumes, squads, device groups and recordings that scripts compile against, lights, decals, sound scenery, controls and device groups as rows to add, change and remove, the placements, names, volumes, areas, AI marks, squads, scripts, cutscene camera points and recordings saved in a package and opened again | the same names in a panel, a squad's starting locations in scripts, a decal turned to face its surface, ambience and weather, a game run on a map with the new rows, areas or squads, and the other edits in the document | L | game |
| [Sound screen](apps/studio/design/sound.md) | tracks, effects, volume lines, spectrograms, recording, saving over any take of any pitch range, new sounds of several takes, new looping sounds, and every part of a looping sound | the flags and fades of a looping sound's tracks, which the Music window has. Nothing saved has been heard in a game | M | game |
| [Editing a render model's mesh](apps/studio/model-editor.md) | one render section at a time | no game has loaded a saved patch | M | game |
| [A model made from words](apps/studio/asset-makers.md#what-each-kind-is-made-with-makekinds) | `ai.generate` asks for pictures and lines | a provider for its `model` kind, then a card on the Model page's start list | M | owner |
| [Sound, script and curve editors](apps/studio/rich-editors.md) | audition, loop, replace, lipsync, scripts, recordings, curves, shaders, effects | shader template parameter names (S3), re-recording from input (K4), writing Xbox shader programs (S6) | L | game |
| [Our own shaders](formats/shader-program/shader-program.md#what-the-game-needs) | the node graph, its checks, the WGSL and seven to start from; tests only | the renderer that draws one (ten pieces, waiting on `crates/engine`), the page in Studio | L | game |
| [Effects on a timeline](tools/effect-edit/effect-documents.md#what-the-game-needs) | the document, its drops, curves, copies and templates, Studio's calls and its screen over them; tests only | `effect.play` and live changes of shape in the game (seven pieces) | L | game |
| [Tag editing](apps/studio/tag-editing.md) | names for every field, units, choices, lists, search, the reference picker, bytes, the guide's section | when a change takes effect for the groups with no `applies` (T11, one group at a time: each field needs its reader found), the guide's screenshots (T12) | S a group | window for T12 |
| [Live editors](apps/studio/live-editors.md) | the registry, the subject, bitmaps, UV, the effect tabs, the sky | swatch objects, looping effects at the pad, the object editor (LE5), colour tables (LE6) | L | game |
| [Realtime edits](apps/studio/realtime-edits.md) | geometry, pixels, placements, collision, blocks and sounds sent live | painted shaders and models in Studio's own view (R15), `applies=` for the remaining groups (R13), the live checks | M | game |
| [Cinematics](apps/studio/cinematics.md) | playing, camera edits, recording, package cinematics, seek and step in game | a map's own title and flag edits (slice 4), a successful seek seen in game | M | game |
| [Pose studio](apps/studio/pose-studio.md) | posing under the game's renderer, brows, a pose saved as an animation | a Level light preset, a level's objects on the stage | M | |
| [Main menu editing](apps/studio/main-menu.md) | `mainmenu.map` and in-game screens, the 3D backdrop and characters | the 3D scene and an edited in-game screen compared with the game | S | game |
| [Playtest](apps/studio/playtest.md) | static checks, the runner over `h2 sim batch`, overlays, before and after | the run on save (PT4), the pool of kept games (PT7), fresh maps (PT8) | M | game |
| [Play modes](apps/studio/game-view.md) | the paired Game panel, input, `game.start`, F5, starts with bots and in Forge from the Launch dialog and `game.start` | a normal round, not a Forge session, in a map variant (`h2 play` refuses `--map-variant` without `--forge`), the picture of a game over `tcp://` | M | window |
| [Sketch and concepts](apps/studio/concepts.md) | reading a sketch, drawing its marks, the concept board, the look and lighting | depth and normal passes, a scoped agent session, a picked sky, props | L | owner |
| [Inspect](apps/studio/inspect.md) | the Inspect tool, the Face lens, Shading | the Why, Layers, Values, Mind, Targets and Sim lenses, the ring (I2 to I7, I9) | L | game |
| [Click to edit](apps/studio/click-to-edit.md) | C1 to C6 | a map with tags of its own loaded by the game, on disc and made maps; the Halo 1 slices (H1 to H5) | L | game |
| [Gameplay objects](apps/studio/view-gameplay-objects.md) | markers, grouping | start and item previews, links, motion and flight previews (GO4 to GO11) | L | |
| [Path tool](tools/path-array/studio-path-tool.md) | drawing a curve, repeating pieces along it on a level, `path.*` | Forge variants, which have no field for a recipe | M | |
| [Rules editor](apps/studio/rules-editor.md) | the single-script editor | four owner checks on the web view spike, then the multi-document editor and scoped agent edits | L | owner |
| [Studio agent](apps/studio/studio-agent.md) | grants, the listener, two admitted methods | anything that opens the listener or issues a grant, the Agent panel | M | owner |
| [Halo 1 and Halo 3 things](apps/studio/other-games.md) | finding, converting and placing them, a Halo 1 vehicle's own or Halo 2's physics, Halo 3's water as a look | the match's physics kept with a level, one Halo 3 level's own water on another, the Warthog driven on a Halo 2 map with that water | M | game |
| [Extract](apps/studio/extract.md) | `h2 studio extract` and the page: sounds, models, bitmaps, structures, strings, placements | a structure's lightmap UVs | S | |
| [Loading](apps/studio/loading.md) | levels, another map's tags, bitmaps, meshes and the open map's saves on a worker | opening a source, the preview of a hovered tag, a check run and a save of several documents at once still block the UI | M | |
| [Skybox](apps/studio/design/skybox.md) | the document, the pieces, the list, the build into a sky tag, a sky of the game's taken whole or in part | the rows of [the table below](#skybox-what-a-game-cannot-show-yet); no built sky has been seen in a running game | M | game |
| [Sky library](apps/studio/sky-library.md) | local presets in Studio | the game reading a local preset | M | game |
| [Menus in the browser's Studio](apps/studio-web/web-editor.md#ui-screens) | our menus and the game's as pictures, by `ui_kit` in `game-core` | `ui_kit` in a crate of its own, so the page builds without the rest of `game-core`: it stays where it is until the engine's rewrite is done, since both change the same files | M | |
| [Agent sweeps](apps/studio/agent-api/agent-api-sweep.md) | `held-weapons` at `draft` | the game tier, the other kinds | M | game |
| [Tests of Studio's browser build](apps/studio-web/web-editor.md) | `cargo check -p studio --no-default-features --features web,web-screens` in CI, and `studio-web` for wasm32; tests of the page's own files (`app/browser/sky_parts_tests.rs`, `script_names_tests.rs`) are written | nothing compiles them: `crates/apps/studio/src/lib.rs` leaves the page's `app`, `ui` and `viewport` out of a test of that build, since the kit's and the viewport's tests draw through the native build's `headless`. Take them in, give each test module of shared code that uses `headless`, `app::map_cards_tests` or a call of the native `App` the gate `#[cfg(all(test, feature = "native"))]`, as `app/pose.rs` has, then add a CI step for `cargo test -p studio --no-default-features --features web` | M | |
| [Parts of Studio the page could have](apps/studio-web/web-editor.md#limits) | the page has the other screens | Forge is native code with a row in `crates/apps/studio/src/web/gated.rs` to delete when it is ported | L | browser |

#### Skybox: what a game cannot show yet

The [Skybox](apps/studio/design/skybox.md) document holds each of these.
Studio says them beside the layer (`skybox::game::not_done`,
`sky_edit::game::ROWS`).

| In the document | In a game today | Where | It needs |
|---|---|---|---|
| Keys over the day, clouds that drift, a piece on its way | The sky as it is at the hour it was built at | `plan`, `crates/extensions/level-objects/src/sky.rs:583`: each section's pose and nothing more for its parts | A place, a tint and a strength for each part, each frame |
| A piece held to the level, or that faces one who goes about | All of a sky goes with the eye alike | the sky tag's one `follows`, `crates/tools/workspace/src/skybox_item.rs:261` | A movement for each part |
| Light of the hour on a piece | Its picture as it was painted | the layer-15 passes, `crates/extensions/level-objects/src/sky.rs:534` | A lit shader for skies |
| An alpha piece brighter than its picture | Its picture's own brightness | `Dye`, `crates/tools/skybox/src/scene.rs:101`: strength over 1 only brightens what adds light | The same shader |
| Fog of the document on a level of the disc | The fog of the level | `wear`, `crates/tools/workspace/src/skybox_item.rs:255` | The build writing the sky tag's fog |
| Shadows that follow the moon on a level of the disc | They lie where they were baked, in the new light's colour | `relight`, `crates/tools/workspace/src/baked_light.rs:49` | A new bake of the level's lightmap |
| The moon's colour on the ground in Studio's Dynamic view of a level of the disc | The way and the strength of the document, the colour of the level's tag | `settle`, `crates/apps/studio/src/app/environment/level_sky.rs:206` | A colour beside the live sun's angles |
| A sky for each part of a level that has several | One document, for the first | `crates/apps/studio/src/app/environment/level_docs.rs:410` | A document for each sky tag |
| A dark gradient with no bands | A compressed picture of 2,048 by 1,024 | `crates/tools/skybox/src/build.rs:531` | A look at one in a game, and an uncompressed picture if it bands |

#### The VR page: what the renderer and the game do not give yet

The [VR page](apps/studio/design/vr.md) has no row for any of these, and lists
each there. The functions each one needs are in
[What the engine must give](apps/studio/design/vr.md#what-the-engine-must-give).

| Wanted | In a game today | Where | It needs |
|---|---|---|---|
| Edges that darken while the player moves, against sickness | Nothing darkens them | `native_render::immersive` | A pass over both eyes, with how dark and from what angle out |
| A weapon's whole hold changed while the game runs | Only where the right hand touches the gun. The left hand, the stock, the muzzle, the turn and the settling come with the next level | `native_render::hand_pose::set_grip` | The call to take the whole hold and not one point |
| A scope changed while the game runs, and a first scope for a weapon that has none | The scopes the game was built with | `native_render::sight::spec_for` | A scope that can be set and put back |
| Parts of the HUD that follow the head slowly | All of it goes with the head | the renderer's HUD draw | Which parts go with the head and which come after it |
| A gun held by a left-handed player | The left hand has the pointer in a menu and nothing more | the game's hands, `crates/platform/input-hands` | The two hands changed over, for the gun, the sticks and the buttons |
| Buttons of their own for one vehicle or one weapon | One set each for on foot, in a vehicle and with two weapons | `controls` of `content/vr/tuning.vr.yaml` | The game saying which vehicle and which weapon it is |
| Why a picture was late, when the renderer left it out | How many were left out, not which or why | `native_render::eye_flight::take_skipped` | Each one left out, with when and why |
| Which of the renderer's passes made a picture late | One time for all of the GPU's work | the renderer's eye frame | A time for each pass, and the number of the game's frame it was drawn in |

### Platforms

| Platform | Works | Missing | Size | Needs |
|---|---|---|---|---|
| [Apple TV](apps/h2host/tvos.md) | boots to the menu | levels and their speed measured on the device | L | hardware |
| [Xbox Series X, Developer Mode](apps/uwp-host/xbox.md) | presents frames while booting | pads and levels verified | L | hardware |
| [Windows](apps/app/windows.md) | the x64 desktop host, Studio and its renderer | playing from a disc to the menu on real hardware; [Studio](#studio-on-windows) in a window | L | hardware |
| [Play on a device](apps/device-play/device-play.md) | what is stale is built and sent, and the game is followed, on a stand-in device | tried on a Quest, an Apple TV and an iPhone, then `just`'s device recipes on a Mac as calls to it | L | hardware |
| [Quest](apps/h2host/quest.md) | the app installs and launches on a Quest 3, marked experimental | boot, gameplay and speed confirmed on the headset | L | hardware |
| [Browser](apps/h2-web/web-play.md) | reads a disc, browses tags, the 3D room, loads levels in the lifted game | a match played in the browser | M | browser |

#### Studio on Windows

Studio is built and checked on Windows, and nobody has used its window
there ([windows.md](apps/app/windows.md#studio)). These parts have no
Windows path:

| Part | What happens | Where | Needs |
|---|---|---|---|
| Devices | a Quest is set up, built for and played on by `cargo xtask device` and the Devices page, which nobody has run on Windows ([device-play.md](apps/device-play/device-play.md)). The self-contained Quest kit, the VR viewer and the Xbox go through `just` to shell scripts (`scripts/device.sh`, `ship/platform/quest`, `ship/platform/xbox`). Apple's need Xcode | `crates/apps/device-play/src/quest.rs`, `crates/apps/device-play/src/xbox.rs` | a headset beside a Windows computer, and the Xbox's recipe in Rust: `xbox.yml` builds its program on Windows, and packing, signing and sending it are what is left |
| Rebuilding while a game from a terminal runs | the build fails: it runs the build's own file | `crates/apps/studio/src/play/running_copy.rs` | the terminal's game closed |
| A console window | a double click shows one for a moment, until Studio has started again without it | `crates/apps/studio/src/console_window.rs` | a second program that is no console program |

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
| Clearing some of the colour channels (`native_render::masked_clear`) | wrong on software Vulkan (Mesa's, on the build machines): `a_clear_of_some_colour_channels_writes_only_those` in `crates/engine/native-render/tests/world_layers_gpu/frame_graph.rs` fails there at "red and green". The ocean's alpha clear (`0x0003c515`) is drawn by it. The cause is not known | [native-renderer.md](engine/native-render/native-renderer.md) |
| Studio and the game under a high Dynamic sun | the two pictures differ by 7 of 255 at most, in 372 (a Mac) to 502 (software Vulkan) of 307,200 pixels round the shadow of the roof, where 307 are let through: `dynamic_follows_the_sun_with_the_cascades_shadow` in `crates/engine/level-frame/tests/studio_game_parity.rs`. The cause is not known | [level-world.md](engine/native-render/world/level-world.md) |
| Two picture checks on software Vulkan | `a_weather_plate_samples_one_mip_over_the_whole_sheet` (`crates/engine/native-render/tests/ribbons_gpu.rs`) and `encoded_stages_get_ordered_nonzero_times_from_their_passes` (`tests/world_layers_gpu/stage_timing.rs`) fail on the build machines. The causes are not known | [native-renderer.md](engine/native-render/native-renderer.md) |
| A hosted frame's options (`level_frame::LevelFrame::draw`) | takes them from its `Look` alone, which can ask for neither smoothed edges nor another texture filter, and every hosted frame has epoch 1. Studio's object pictures go round it (`drawn` in `crates/apps/studio/src/app/object_picture/shared.rs`: `Look::put_in_force`, `debug_mode`, `Renderer::draw_hosted`). Wanted: `RenderOptions` and an epoch as arguments of `LevelFrame::draw` | [level-lights.md](apps/studio/level-lights.md#the-light-of-an-objects-picture) |

#### Engine refactor: what is ready and waits on `crates/apps/boot`

Joining a lobby on a map that is
[shared as a recipe](apps/studio/shared-recipes.md#what-boot-needs). Everything
but boot is written. Size M, needs a game and two machines. Boot has to:

| # | Do | With |
|---|---|---|
| 1 | Give the lobby's map gate a builder. Without one a join is refused before it downloads | `live_hle::maps::MapGate::on_recipe`, given `starter_map::shared::build_for(manifest, recipe, data directory, &Tools)` over a `level_read::cutter::OffDisc` of the mounted disc. `with` in `crates/apps/h2-tools/src/recipe_cmd.rs` is the same few lines |
| 2 | Show what the build is doing on the join's status line, and keep the join waiting for it: it takes longer than a download | `MapGate::doing` |
| 3 | Put the shared copy in the lobby when the host picks a working map that has a current one. Otherwise say `Share this map in Studio to host it.` Until then the host picks the copy itself, under Mods | `starter_map::shared::copy_of`, its `current` |
| 4 | See that the copy is on Live before anyone joins, unlisted, as a lobby's Forge variant is sent. Until then the maker sends it by hand | `h2 live maps publish DIR --unlisted`, `live_maps::publish_member` |

#### HUDs and menus on wide windows

The game lays out every HUD and menu at 640 by 480 and only moves the result to
fit the window ([Every shape](tools/hud-edit/hud-editor.md#every-shape)). Studio
offers what the game reads and nothing more. For more, the engine needs:

| Missing | Where | Do | Size | Needs |
|---|---|---|---|---|
| An offset for a wide window. A piece has one for each split screen alone | `Place` (`crates/engine/hud-kit-core/src/model.rs:437`), `PlaceFile` (`crates/engine/hud-kit-core/src/data.rs:240`), `group_fit` (`crates/engine/render-bridge/src/ui_layout.rs:98`) | Add `at.wide` to a kit piece and add its difference from `at.full` to the fit when `stretch_ratio` is above 1. A disc HUD's tag has no field for one | M | game |
| Holding a piece to the middle of the top or the bottom, or a line of text to the centre. Converted widgets have it | `widget_fit` (`crates/engine/render-bridge/src/native_hud/walk.rs:445`) reads the high byte of the flags at `+0x1e`; the kit writes the low byte alone (`crates/engine/hud-kit-core/src/records.rs`) | Add `top`, `bottom` and `middle` to the kit's `AnchorName` and write `tags::hud_fit` in the record. On the disc's own HUDs see first that retail never sets those bits | S | game |
| A safe area of the player's own: the frame is 7.5 % in on every side | `Frame::for_mode` (`crates/tools/hud-edit/src/place.rs:141`); the game's is the camera's `+0x38` | A setting that moves the camera's frame in | M | game |
| A menu that uses the width. Its widgets stay in the centred 4:3 box; only art that reaches both edges is stretched over the window | `menu_fit` (`crates/engine/render-bridge/src/ui_layout.rs:59`), `is_background` (`crates/extensions/game-core/src/render_aspect.rs:619`) | Give a widget of our screens (`crates/extensions/game-core/src/ui_kit/view.rs`, `Widget`) an anchor and fit each about it, as a HUD's | L | owner, game |

## Built, never tried for real

| Feature | Still to do | Size | Needs |
|---|---|---|---|
| [Cursors and buttons](apps/studio/design/controls.md) | check both window sizes, package art after relaunch, pad switching and remapping in play, and both eye views with the updated Quest viewer | M | window, browser, game, hardware |
| [Halo 3 equipment](games/h3/equipment.md), [sound](games/h3/sound.md), [decals](games/h3/decals.md) | use, hear and see them in a game | S | game |
| [Halo 3 vehicles](games/h3/vehicles.md) | drive them in a game | M | game |
| [Halo 1 Race](games/h1/multiplayer/race.md) | race on a converted level, on foot and in a vehicle | S | game |
| [Party lobby](extensions/game/party-lobby.md) | join an Xbox Live lobby in FORGE from a second console and see it named FORGE there | S | game |
| [Forge Firefight](extensions/forge/forge-firefight.md) | every slice is built; play a variant with its own waves | S | game |
| [Bytes lens](apps/studio/bytes-lens.md), [fonts](apps/studio/fonts.md), [camera tracks](apps/studio/camera-tracks.md), [the clouds' pane](apps/studio/clouds-editor.md) | open them in a Studio window | S | window, owner |
| [Background light bake](apps/studio/light-bake-background.md) | bake a real level | S | window |
| [Voice cloning](apps/studio/voice-cloning.md) | run the whisper.cpp sidecar and tag rules against a disc | M | |
| [Studio in the browser](apps/studio-web/web-editor.md), [web networking](apps/web-runtime/web-network.md) | run them in a browser. In Studio, look at the Effect screen's particles on the page's device first, and that a package made in the Packages pane is there after a reload, with a picture picked on its own page, a tag saved into it for one level alone, a level's geometry, and what was placed on it. Then the file that is made for the original Xbox, a font downloaded, a camera track drawn in the World, the game types in one list, and a character posed (`ui/browser/pose_picture.rs`) and saved as a clip | M | browser |
| [Web content](apps/web-runtime/web-content.md) | keep saves and settings across visits in a browser | S | browser |
| [VR menu panel](extensions/game/vr-menu-panel.md) | check it on a headset | S | hardware |
| [Studio's VR page](apps/studio/design/vr.md) | measure the stream with the stand-in on a real level, then with a headset, and look at every pane; what it waits on is in [the table above](#the-vr-page-what-the-renderer-and-the-game-do-not-give-yet) | S | game, hardware |
| [VR Grunt carry](extensions/game/vr-grunt-carry.md) | check the carry and its writes in a live game | M | game, hardware |
| [Player appearance](extensions/game/player-appearance.md) | change a living player in a run | S | game |
| [Generated nav for Forge](tools/forge-nav/forge-nav.md) | check a retail map in a running match | S | game |
| [Snapshots](runtime/snapshot/snapshots.md) | a save and load on the game; only its probe has run there | M | game |
| [Day and night](engine/native-render/lighting/day-night.md) | the sweep of hours on the listed maps; one day on Coagulation has been captured | S | game, owner |
| [Adaptive exposure](engine/native-render/lighting/adaptive-exposure.md) | settle the target and bands against day, night and interior pictures | S | game, owner |
| [Soft sun shadows](engine/native-render/lighting/sun-soft-shadows.md) | run the tests and look at them on screen | S | game |

### A level on an original Xbox

A level can be [written for Halo 2 on the original Xbox](apps/studio/xbox-export.md)
and played in this build of the original's code. No console has played one.
Only a console can show:

| What | Why nothing here can | Size |
|---|---|---|
| That the game loads the file at all, in place of a map of the disc and from an installed package | [the original's own loading code](apps/studio/xbox-export.md#tried-on-the-originals-loader) is run here on memory and a disc that are ours | S |
| That it has room: the console has 64 MB for everything, and tag memory, textures and geometry are streamed through caches of the original's size | this build's pools and caches are larger | S |
| How fast it runs, and what a level with everything in view does | this build draws with another renderer on another processor | S |
| That each picture shows: a smaller copy, one of half its bytes, one at the largest size on the disc | the console's own graphics chip reads the texture | S |
| That a new level's shaders look as they do here | the preview draws the original's shader templates with code of ours | M |
| That sounds play, and stream without a gap from a disc | the console's own sound chip decodes them | S |
| That a null slot in the middle of the tag index does no harm | retail's maps have some, but not where a removed tag was | S |
| What a title update does with a map that is not on its list | none has been run with one | S |

Each needs hardware. Start with a stock level exported unchanged, then one
with a single edit, then a new map: a refusal then says which step it is.

## Designed only

| Feature | Page | Size | Needs |
|---|---|---|---|
| More keys on the on-screen keyboard (typing on a real one is built) | [keyboard-charset.md](platform/input/keyboard-charset.md) | L | owner |
| Running title updates | [title-updates.md](formats/map/title-updates.md) | L | |
| Incursion space generator | [space-generator.md](apps/studio-director/space-generator.md) | L | owner |
| One import path for every game | [game-import.md](dev/game-import.md) | L | |
| Ten times faster sim: its first lanes are built, the sim tier is not | [sim-10x.md](live/sim-bench/sim-10x.md), [sim-10x-tier.md](recompiler/emit/sim-10x-tier.md) | L | hardware |
