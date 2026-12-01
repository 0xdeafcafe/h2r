# Switches

The settings, environment variables and feature switches used by the player,
compiler, service and tools. The tables group related variables. The source
paths name the full lists for settings, diagnostics and test inputs. Removed
render switches are recorded in
[not-adopted.md](../rewrites/notes/not-adopted.md) and in each removal's
commit message.

`H2_FEATURES` takes a comma-separated list: `id`, `-id` or `id=on|off`.
An `impl.` name is an implementation switch
([`feature::switches`](../../crates/hooking/hooks/src/switches.rs)).

## Settings

| Switch | What |
|---|---|
| Every setting in `crates/extensions/game/src/setting_defs.rs` | the Settings menu's values; each has its env name there (`H2_FOV`, `H2_PAD_*`, `H2_VOICE_*`, `H2_TOUCH_*`, `H2_STEAM_*`...) |
| `H2_FPS`, `h2 play --fps` | Window presentation rate. Choose 30 (default), 60, 120 or uncapped. All four use real-time guest pacing in normal play. Above 30 the paced frame owner (`frame-scene.sink`, on by default) draws display frames between sealed scenes ([framescene.md](../rewrites/frame-scene/frame-scene.md), section 7); without it every scene is shown once. |
| `h2 play --unpaced` | Disables the shell's guest pacing for throughput measurements. A fast host can simulate more than 30 ticks per wall second. |
| `H2_GAPS` | `panic` makes every named gap a panic (`logging::gap!`, `crates/runtime/logging/src/gap.rs`). Unset, a gap (a script builtin, sim path or callout the port has not reached, a collision query no Rust body answers, an animation segment that declines at its entry, a bad animation graph) logs one error, target `gap`, and the run carries on with the value the site names; it never runs the lifted code. `cargo xtask test` sets `panic`. An access to an unmapped guest address (a null object body plus a field offset, say) is a gap too, from generated code in both tiers and from Rust handlers (ported sim bodies, HLE) on a guest thread: it logs one error per faulting PC and access, or per maker and faulting address for a callback continuation, whose PC is a fresh token each call in the control-only range `0xb0000000..0xf0000000` (not code, host or guest; target `gap`, with the PC, address and length; a Rust handler's PC is its entry or resume site, and a continuation's line names the Rust continuation that ran, by its `call_guest_named` origin or closure type, and the guest call it resumed after), a read yields 0, a write is dropped, and execution goes on from the next instruction or statement (`crates/runtime/runtime/src/ffi/unmapped.rs`). Under `panic` it stops the thread with its `MemoryFault`. Broken invariants, protection faults and MMIO faults stop either way. |
| `H2_GRAPHICS`, `H2_LIGHTING`, `H2_SHADOWS`, `H2_REFLECTIONS`, `H2_AA`, `H2_ANISO`, `H2_AO` | The Graphics page's rows (`graphics.preset`, `.lighting`, `.shadows`, `.reflections`, `.anti_aliasing`, `.texture_filtering`, `.ambient_occlusion`; [graphics-options.md](../rewrites/native-render/post/graphics-options.md), "The rows"). Each locks its row; defaults are `retail` (`off` for AA and AO). `H2_GRAPHICS` (`retail`, `enhanced`) runs every row at the preset's values, except a row with a variable of its own. A value whose stage is not built is refused by its row and runs the default (graphics-options.md, "Known values"). `H2_LIGHTING` is `retail`, `e3` or `dynamic` (the live sun; needs a bundle from `h2 lighting split --install` with a sky light), and also takes `relight-on` and `relight-off`, which have no row. The startup values `relight-on` and `relight-off` lock the selected lamp state for a [single-BSP review](../rewrites/native-render/lighting/relighting-review.md). The native world stage requires a valid installed bake. Both values request a separate retail readback target. |
| `H2_RESOLUTION` | `native` (physical viewport pixels, with a 3840 × 2160 pixel budget in fullscreen, the default) or a fixed `WxH`, each dimension 1–8192. Locks the Video screen's Resolution row. A headless GPU uses 640x480 for Native. |
| `H2_RENDER_CENSUS_OUT` | File the disc test `every_disc_map_runs_the_census` writes its combined list to (`crates/apps/cli/src/render_census.rs`; [render-census.md](../rewrites/native-render/world/render-census.md)). |
| `H2_RENDER_SCALE` | Legacy resolution override from 1 to 6. A value of 2 means 1280x960. `H2_RESOLUTION` takes precedence. |
| `H2_HUD_POSITION` | `pinned` (default) anchors HUD elements to their screen edges. `centered` uses a centreed safe area. Locks the HUD Position row. |
| `H2_LOD_DISTANCE` | Video’s LOD Distance (`graphics.lod_distance`). Use `highest` (default) for the finest model tier at any distance, 0.5, 1, 1.5, 2, 3 or 4 times the resolution-adjusted distance, or `retail` for 640x480 distances. |
| `H2_ICONS` | Prompt glyphs. `auto` follows the active device. `--icons` takes precedence ([button icons](../platform/input/button-icons.md)). |
| `H2_AUDIO_CLOCK` | `logical` renders a played session's audio on the kernel's logical time, between slices, as headless runs do. Unset, `h2 play` and `h2host` render on the output thread's own real-time clock, so a slow frame never runs the device dry ([dsound.md](../platform/dsound/dsound.md#real-time-output), `crates/extensions/game/src/dsound_glue.rs`). |
| `H2_AUDIO_LATENCY_MS` | Starting audio playout target, 10 to 500 ms: the jitter buffer's on the logical clock, the lead ahead of the device on the real-time clock (`crates/extensions/game/src/dsound_glue.rs`). |
| `H2_MIX_THREAD` | `0` mixes each logical audio quantum on the game thread; otherwise the sample half runs on the `audio-mix` thread. No effect on the real-time clock, which renders on the output thread ([dsound.md](../platform/dsound/dsound.md#mixing-off-the-game-thread)). |
| `H2_AIM_ASSIST` | aim-assist strength. Its Controls row appears on iOS and is editable from the main menu ([aim-assist.md](../extensions/game/aim-assist.md)) |
| `player.bot`, `h2 play --set player.bot=true` | A Clanker brain plays the local human seat through the pad tap, for benchmarks and spectating; a real press hands it back ([agent-api-sim.md](../extensions/agent/agent-api-sim.md#playerbot-a-clanker-plays-the-players-seat)). Off by default; needs the `superbounce-assist` tap |
| `superbounce`, `superbounce-assist` (`H2_FEATURES`) | `-superbounce` switches the whole [superbounce game type](../live/superbounce/superbounce.md#the-superbounce-game-type) off (it is on only in a game whose script requires `hud.superbounce`); `-superbounce-assist` the hold-X fall assist ([superbounce.md](../live/superbounce/superbounce.md#hold-x-the-fall-assist)), which also needs the player's `superbounce.fall_assist` setting on |
| `H2_SUPERBOUNCE_TUTORIAL=1` | shows the [superbounce HUD's tutorial steps](../live/superbounce/superbounce.md#the-superbounce-game-type) in the training box the next time a game starts; without it they are not shown |
| `H2_PAD_MUTE` | DualSense mute button and LED. Locks the Mute Button row in Voice ([playstation-audio.md](../platform/audio/playstation-audio.md)) |
| `--aspect source\|4:3\|16:9` | Desktop presentation shape. Play defaults to the drawable’s aspect. Source fits a fixed raster at its own aspect and follows the drawable in Native resolution. The fixed shapes fit inside the drawable ([app.md](../apps/app/app.md)). |
| `H2_STEAM_KEYBOARD=0` | on Linux under Steam, keeps Steam's on-screen keyboard closed when the game's virtual keyboard gains focus after controller input ([host-keyboard.md](../platform/input/host-keyboard.md#steams-on-screen-keyboard)) |
| `H2_LEVEL`, `H2_DIFFICULTY` | boot straight into a level ([level-boot.md](../apps/app/level-boot.md)) |
| `h2 play --game-variant FILE` | use a portable game variant for an editor-mode multiplayer level ([level-boot.md](../apps/app/level-boot.md#multiplayer)) |
| `h2 play --editor --bots N`, `--bot-difficulty easy\|normal\|heroic\|legendary\|mixed` | seat N (1 to 15) Clankers in an editor-mode multiplayer level, each a phantom peer: the level is hosted as a playerless System Link lobby on loopback XNet instead of the level boot's local game. Difficulty is normal by default; mixed is Normal, Heroic and Easy in turn ([game-view.md](../apps/studio/game-view.md#bots)) |
| `editor-bots` | On by default; `-editor-bots` refuses `h2 play --editor --bots`. The loopback System Link host of an editor-mode game with bots (`crates/extensions/game/src/editor_bots/host.rs`, [game-view.md](../apps/studio/game-view.md#bots)) |
| `h2 play --editor --forge [--map-variant FILE]` | boot an editor-mode multiplayer level as a Forge session, opening with that `.h2mapvariant` of the level's map ([forge-editing.md](../extensions/forge/forge-editing.md#starting-in-forge)) |
| `H2_MAP_DIR` | Startup directory for disc map overrides. The first lookup, including a directory listing, selects the source for each map. A paired editor can request a separate play copy. [Map overrides](vfs/storage.md#map-overrides) |
| `H2_MAPPACK=0`, `H2_HALO1=0` | Leave the `map-pack` or `halo1` converter out of the prepare before boot and of `h2 package prepare`, so the adjacent Map Pack or Halo 1 disc is not imported ([map pack](../formats/content/map-pack.md), [Halo 1](../tools/h1/campaign/campaign.md), [conversions](../apps/studio/studio-redesign.md)). |
| `H2_MAPPACK_ISO`, `H2_MAPPACK_DATA` | Editor Map Pack ISO override and installed Map Pack test-data root (`crates/tools/editor-core/src/mappack.rs`, `crates/apps/studio/src/app/map_pack_tests.rs`). |
| `H2_IMPORT_JOBS` | Parallel jobs for Halo 1 import (`crates/apps/cli/src/h1_import.rs`). |
| `H2_CLOUD_SAVES=0` | Keep saves on this machine during Live play (`crates/apps/cli/src/play_cloud.rs`). |
| `game-variants` | On by default; `-game-variants` turns it off. Writes a game-variant store variant's options and script reference on the game at its start ([Live game variants in the game](../formats/rules/rules-engine.md#live-game-variants-in-the-game)). |
| `H2_LIVE_SERVER` | Service selected by `h2 play --live`. Use a URL or `off` ([app.md](../apps/app/app.md)). |
| `forge` | On by default; `-forge` turns it off. The [local Forge session](../extensions/forge/forge-design.md#the-ui) on offline multiplayer maps: D-pad Up or Tab toggles the monitor. The party lobby has a FORGE mode, and the Xbox Live menu a Forge row, while it is on ([the lobbies](../extensions/forge/forge-firefight-ui.md#the-lobbies)); `-forge` removes both. Light hosts, film replays and lockstep runs never have it. |
| `forge-screens`; `forge-objects`, `forge-properties`, `forge-tools`, `forge-settings`, `forge-link`, `forge-question`, `forge-menu`, `forge-controls`, `forge-games`, `forge-variants`, `forge-variant`, `forge-object-actions` | on with `forge`. The Forge screens in the game and GAME MENU's Forge rows; each screen's class is its own feature. With `-forge-screens` the session refuses every screen by name ([forge-firefight-ui.md](../extensions/forge/forge-firefight-ui.md#the-screens)) |
| `tweakers` | on by default. Files variants by their script type in the lobby and Settings lists and adds Party Games, Firefight and Siege after Territories. With the feature off, the retail list uses stored content categories ([community-gametypes.md](../formats/variants/community-gametypes.md#tweakers)). |
| `teabag` | on by default. Watches every game for teabags and records them to the film and Live, where they take the Incel medal ([teabag.md](../extensions/game/teabag.md)). `H2_FEATURES=-teabag` records none, so Live and the film give Incel to everyone who completes a game |
| `superbounce-ghost` | off by default. Shows a [ghost run](../live/superbounce/superbounce.md#ghost-runs) on request: the chosen strip's recorded run as one faint outline figure, with its prompt on the HUD's prompt line. Runs are recorded either way. `H2_FEATURES=superbounce-ghost` turns it on |
| `pogo`; `pogo-view` | on by default. `pogo` puts [Superbounce's Pogo Stick](../live/superbounce/pogo-stick.md) in the game: the three looks' tags in each multiplayer map as it is read, and the stick as the secondary weapon of a game whose script has its `pogo` option on. It changes the simulation, so every machine in a game runs it or none does. `H2_FEATURES=-pogo` leaves the maps as they are and gives no stick. `pogo-view` is what a player sees and hears of a held stick: the chase camera, the riding pose and tricks, the piston's sounds. `H2_FEATURES=-pogo-view` leaves the stick in the game, carried and seen in first person |
| `medal-announcer` | on by default. The announcer speaks our medals' HUD lines (Superbounce to Monster Bounce) and the Firefight and Siege start clips, queued behind the game's own announcer ([audio.md](../platform/audio/audio.md#our-medals-announcer-lines)). `H2_FEATURES=-medal-announcer` silences these clips |
| `pause-change-map`; `pause-game-setup`, `pause-map-categories`, `pause-game-types`, `pause-game-rules`, `pause-quick-options`, `pause-clanker-options` | on by default. GAME MENU's Game Setup row for the party leader of a custom game: Change Map, Change Rules and Quick Options for a restart with those settings, Clanker Options at once ([settings-menu.md](../formats/settings/settings-menu.md#game-setup-from-the-pause-menu)). `H2_FEATURES=-pause-change-map` leaves GAME MENU retail's; each screen's class is its own feature, and a row whose screen is off is left out |
| `ui-back` | on by default. B or Back returns to Game Setup from its nested selectors. `H2_FEATURES=-ui-back` restores the retail selector Back behaviour ([Back navigation](../extensions/game/ui-screens.md#back-navigation)) |
| `return-to-menu` | on in ordinary windowed runs. Shows the host loading picture on the return from a game ([level-boot.md](../apps/app/level-boot.md#returning-to-the-main-menu)) |
| `impl.render.native=off` | turns off the native GPU renderer, every stage together ([native-renderer.md](../rewrites/native-render/native-renderer.md)). Read only in a build with the `d3d-reference` cargo feature of `hooks` (`boot/d3d-reference`; off by default); without it the switch is ignored and the renderer is always on ([retire-d3d.md](../graphics/retire-d3d.md), R9) |
| `impl.render.native.visibility=off` | the light-frusta and gather-setup byte arms still compare their samples and never answer ([native-visibility.md](../rewrites/native-render/world/native-visibility.md#the-shadow-arms)) |
| `impl.render.native-decal-decorators=off` | disables the native cut at `0x0004ebd0` for decorator types 1 and 2 ([decal decorators](../graphics/retire-d3d-decal-decorators.md)). Off with `impl.render.native=off` |
| `audio.hrtf`, `audio.distance_reverb` | on by default: headphone binaural filtering; extra distance reverb. `audio.hrtf=off` and `audio.distance_reverb=off` turn them off ([audio.md](../platform/audio/audio.md#headphones-3d)). |
| `audio.spatial` | on by default, macOS: `h2 play` opens the output through AVAudioEngine and positioned sounds play as spatial objects (head-tracked on AirPods, multichannel where the device has it). `audio.spatial=off`, or an engine that cannot start, plays the stereo mix through cpal ([audio.md](../platform/audio/spatial-output.md)). |
| `actor-net` | on; `-actor-net` stops capturing replicated AI actors and accepted dialogue after each distributed host tick, and stops a distributed client applying the actor channel's puppets, mode state and digests ([AI over the network](../live/actor-net/ai-networking.md#on-the-host-each-tick)) |
| `firefight`, `firefight-row`, `firefight-options`, `firefight-wavesets` | on; `-firefight` turns off the [Firefight](../formats/firefight/firefight.md#the-host-runtime) director and host log (in each multiplayer game whose map carries the kit; any other map gets the refusal and its reason in `firefight.state`). `-firefight-row` removes the Game Setup row, `-firefight-options` the [Firefight Options...](../formats/firefight/firefight.md#game-setup) page. `-firefight-wavesets` removes the Wave set row's [carousel of cards](../extensions/game/ui-screens.md#cards-and-the-card-row): A on the row then opens nothing, and left and right still step it. With `firefight` on, the party lobby has a FIREFIGHT mode and the Xbox Live menu a Firefight row ([the lobby](../formats/firefight/firefight.md#the-lobby)). |
| `rules` | on by default; `-rules` turns off the [rules script host runtime](../formats/rules/rules-engine.md#the-host-runtime): at each multiplayer game's start it runs the script the record names (a built-in by hash prefix; any other is refused by name until the Live fetch exists) on the machine `GAME_ENGINE_AUTHORITATIVE` answers true for, keeps its state as the `RULES` record of `SimExt`, puts its hash on a Live host's session and advertises `rules/1`. A refused script is logged and the game plays its own engine's rules; `rules.state` says which. The `rules` cargo feature of `game` and `boot` (on by default, and in the cli's `host`) compiles it in |
| `impl.engine.datums`, `impl.engine.tags`, `impl.engine.locale` | on; `=off` turns off the Rust datum, tag and locale leaves, each group or one function (`impl.engine.tags.tag_get_checked=off`) |
| `skulls-model` | on by default, with the native renderer. The Skulls pages' picture is the focused skull's 3D model from the disc, with its glyph, or a silhouette while locked. `H2_FEATURES=-skulls-model` keeps the game's tinted skull bitmap ([skulls.md](../extensions/game/skulls.md#the-model-picture)) |
| `lobby-options=off` | keeps the retail Quick Options lines in the custom game lobby ([ui-builder.md](../extensions/game/ui-builder.md#the-pregame-lobbys-quick-options)); the party lobby's header has its own hook on that update and names the mode either way ([party-lobby.md](../extensions/game/party-lobby.md#the-header-and-the-prompt)) |
| `variant-quick` | on by default, with `lobby-options`. For a variant whose record names a rules script, the custom game lobby's Quick Options lines are the script's `quick` marks, "Label: value" in its order, and Game Setup's "Quick Options..." row opens the `variant-quick` dialog over those marks (greyed for a script with no marks; features `variant-quick-screen` and `variant-quick-row`) ([rules-variants.md](../formats/variants/rules-variants.md#quick-options-in-the-lobby)). `H2_FEATURES=-variant-quick` keeps the retail lines and retail's Quick Options screen for every variant; `variants.quick` then answers `shown: false` |
| `setting-feed` | on by default. The setting setter (`0x2373be`) and getter (`0x2374f0`) answer the setting numbers of our pages (`content/ui/settings/`, `0x1000` and up) from the record, its extension block, the settings store or a list; retail numbers keep the retail body ([adding-ui.md](../extensions/game/adding-ui.md#the-setter-and-getter)). `H2_FEATURES=-setting-feed` leaves them to the retail body, which does nothing for them |

## Build and code generation

Compiler flags contribute to the module stamp. Use matching settings for
build and run (`crates/recompiler/emit/src/compile.rs`,
`crates/runtime/recomp/src/tier.rs`).

| Switch | What |
|---|---|
| `H2_TIER` | Default for `h2 run` and `h2 play` when `--tier` is absent. `auto` runs clang's build, building it first when it is not current. `bridge` uses a current clang build or starts on Cranelift and builds clang in the background, the two competing for the CPU. `fast` selects Cranelift only. `clang` is `auto` by name ([fast tier](../recompiler/clif/cranelift-tier.md)). `h2 serve`, `h2 sim` and `h2 build` read it too, and default to clang without it. Coding agents run with `fast`: `.claude/settings.json` sets it for their commands. |
| `H2_TERMINAL_SYMBOLS_FONT` | Path to the symbol font Studio merges into its terminal font, instead of the bundled `crates/apps/studio/assets/fonts/symbols-nerd-subset.ttf` ([Console](../apps/studio/studio-console.md)). |
| `H2_BOOT_CACHE` | Boot analysis cache directory (default `$TMPDIR/h2boot-cache`). `off` disables it (`crates/runtime/recomp/src/fallback.rs`). |
| `H2_OPT`, `H2_DEBUG`, `H2_CPU`, `H2_PGO`, `H2_HOT`, `H2_OPT_COLD`, `H2_PASSES`, `H2_CLIF_OPT` | optimisation level, debug info, target CPU, PGO, tiers (on at `H2_OPT=2`/`3`; `H2_OPT_COLD=off` turns them off), IR passes ([building.md](../apps/cli/building.md), [BUILD-CACHE.md](../recompiler/emit/build-cache.md); unset or `default` is every pass with imprecise memory faults, `H2_PASSES=all` or `default,-imprecise-faults` keeps faults precise, [block-clock-imprecise-faults.md](block-clock-imprecise-faults.md)) |
| `H2_LIFT_PRUNE` | on by default: the lift leaves out guest code only replaced entries reach, and the module carries its pruned table. `0` lifts everything, for bisecting an `Event::Pruned` stop or booting with a replacing feature off. The module stamp and emit receipt don't name it: rebuild after changing it ([lift-pruning.md](../recompiler/emit/lift-pruning.md)) |
| `H2_EMIT_TARGET`, `H2_XWIN`, `H2_LINUX_SYSROOT`, `H2_LLD`, `H2_LLVM`, `H2_OBJ_CACHE*` | cross targets, toolchains and the object cache |
| `H2_FASTMEM=0`, `H2_X87_NATIVE=0`, `H2_SSE_NATIVE=0`, `H2_ACCESS_COUNT=0`, `H2_DIRECT_CALLS=0` | exact reference builds for bisecting a divergence ([BOOT.md](boot.md)) |
| `H2_ACCESS_COUNT=access`, `H2_PASSES=all` | the access clock and precise memory faults, for A/B runs against the default block clock and imprecise faults; lockstep traces, films, snapshots and sim-diff baselines differ between the two ([block-clock-imprecise-faults.md](block-clock-imprecise-faults.md)) |
| `H2_PERF`, `H2_COLD_STATS` | generated-code counters for profiling |
| `H2_PGO_OUT` | Path for the raw profile from an instrumented clang module (`crates/recompiler/emit/src/compile/pgo.rs`). |
| `H2_CLIF_VERIFY`, `H2_TRACE` | Cranelift verifier; analysis diagnostics |
| `H2_CLIF_CACHE` | The fast tier's shard object cache, in `H2_OBJ_CACHE` or `<out>/obj`: on by default, `off` compiles every shard ([fast tier](../recompiler/clif/cranelift-tier.md#the-object-cache)). |

## Tools

`H2_THEATER_EXPORT_JOB` passes a private job directory from the watching
Theater process to its offline clip worker. The worker reports progress and
the final result through that directory.

| Switch | What |
|---|---|
| `H2_SKULL_YAW`, `H2_SKULL_PITCH`, `H2_SKULL_ROLL` | Degrees that override the skull model's fine-tune constants (`MODEL_YAW_DEGREES`, `MODEL_PITCH_DEGREES`, `MODEL_ROLL_DEGREES`) in the `skulls_model::gpu::preview` test only, so angles can be tried without a code change. The game reads only the constants. [The model picture](../extensions/game/skulls.md#the-model-picture) |
| `H2_SKULL_CANDIDATES` | `yaw/pitch/roll` triples in degrees, comma separated, added to the candidate orientations the `skulls_model::gpu::preview` test draws side by side in `candidates.png`. One that is not upright and face-on by the preview's measure is left off. [The model picture](../extensions/game/skulls.md#the-model-picture) |
| `H2_SKULLS_PREVIEW_DIR` | Output directory for the ignored `skulls_model::gpu::preview` test, which loads the skull model from `H2_DISC` and writes the Skulls page's model pictures, the glyph sheet, and the model's geometry and base maps there. Keep it outside the repository: the pictures come from disc data. [The model picture](../extensions/game/skulls.md#the-model-picture) |
| `H2_FIELD_NAMES` | Assembly's plugin folder (or its `Halo2Xbox` child) for the ignored `every_plugin_merges_against_our_definitions` developer test. The test reads `Halo2Xbox`, its `Halo2` fallback, and the other retail folders as hints. With the variable unset, the test returns immediately. [Field-name comparison](../tools/workspace/notes/tag-field-names.md) |
| `h2 lighting split <map> [--bsp N] [--light ID] [--disc ISO] (--out DIR or --install or --list-lamps)` | Offline [lightmap comparison](../rewrites/native-render/lighting/dynamic-lighting.md#the-split-offline). BSP and sky light default to 0. IDs are zero-based. A number selects a light in scenario sky order among skies used by the BSP; `placed:N` selects scenario lamp placement N. The disc follows the usual map lookup. Use a new or empty directory outside Git and open its `index.html`. `--list-lamps` lists eligible placements with positions and refusal reasons. `--install` requires `--light`: a placed lamp publishes the review directory under the user’s data root, and a sky light publishes the `I` and `D` bundle the Dynamic lighting row reads (`sunlight/<map>-bsp<N>`). All three output choices are mutually exclusive. |
| `h2 lighting bake <map> [--bsp N] [--disc ISO] --out DIR` | Live GI's offline transport for one BSP ([live-gi.md](../rewrites/native-render/lighting/live-gi.md#transport-offline), slice G1): traces surfels, receivers, probes and links, fits the source groups to the retail lightmap with a third of the charts held out, adds the fill, and writes `transport.h2gi`, `fit.json` and `report.md` to a new or empty directory outside Git. BSP defaults to 0. Nothing is installed; no runtime reads the cache yet. |
| `h2 play --join URL`, `live-join-link` | open a [Live session link](../live/live-custom-games.md#join-in-halo-2) on the selected service during Live player runs. A film named with `--film` or `H2_FILM_OUT`, and film playback, disable joins. A session's [default recording](../live/film/film-format.md#recording-every-game) keeps them: a link joined at launch or in the game is noted and the recording carries on, so each game after it still becomes a film. `H2_FEATURES=-live-join-link` disables game-side handling. |
| `H2_AGENT`, `agent-calls` | the agent API socket ([agent-api.md](../extensions/agent/agent-api.md)): a path or `tcp://HOST:PORT`; unset, `h2 play` opens `<cache>/h2recomp/agents/<pid>.sock` for editors to find ("Finding a game"); on macOS, a windowed game also publishes that socket when using a custom endpoint; `off` (or `0`, `none`, `false`, `no`) keeps every socket closed; `-agent-calls` leaves out the agent's calls into the game (`sim` teleports, give and spawn, and `maps.test.load`, [test-maps.md](../tools/scenario-edit/test-maps.md)) |
| `agent-edit-lifecycle` | Permits on-demand editor hooks for live object writes and map reloads. The first authorized write adopts the game. Opening the agent socket or displaying the pairing indicator leaves its hooks untouched. [Object edits](../extensions/agent/agent-api.md#object-edits) |
| `H2_LOG` | Log level filter in `EnvFilter` syntax: `warn`, `info,native_lights=debug`. Default `info` ([logging.md](logging/logging.md#setting-the-filter)). |
| `H2_LOG_JSON=PATH` | Appends every kept log message to `PATH` as one JSON object per line ([logging.md](logging/logging.md#json-lines)). |
| `H2_AGENT_OUT=DIR` | game-side root for `traces/`, `flights/` and `inputs/` ([agent-api.md](../extensions/agent/agent-api.md#tick-traces-and-the-flight-recorder)). Defaults to the game's cache directory when unset or empty. Lab sets it to the job's run directory. |
| `agent-net` | the observer that counts replication events by type for `net.replication` ([agent-api.md](../extensions/agent/agent-api.md#netreplication)); `-agent-net` leaves the counts at zero |
| `creature-probe` | on by default; `-creature-probe` turns it off. Registers the slot-17 creature definition and selects its replication version for Live and System Link. A peer with a different version is refused as `replication_version_mismatch`, so both peers use the same setting ([P7](../live/actor-net/ai-networking.md#creature-slot-probe)) |
| `h2 host bundle --data DIR`, `--no-bots` | where the bundle's bot nav meshes and visibility grids come from (`DIR/bots`, built there when stale; default: the data root `h2 play` uses); `--no-bots` leaves them out ([dedicated-host.md](../live/live-server/dedicated-host/dedicated-host-ops.md#game-data-bundle)) |
| `h2 host bundle --sim-stores DIR` | package verified shared resource stores; leased hosts select the bundle’s store directory ([dedicated-host-build.md](../live/live-server/dedicated-host/dedicated-host-build.md#package-recorded-shared-resources)) |
| `impl.sim.mapped-reads` | use eligible immutable file ranges as private guest pages on a light host; disable for the copy arm ([host-halving.md](../live/live-server/dedicated-host/host-halving.md#halving-the-memory)) |
| `impl.sim.page-census` | on; hashes guest RAM by 4 KiB page on the tick after counting begins and at the end for `wall.guest_pages_written_4k` and `_16k`; `=off` leaves them out of the report, for a timing arm ([sim.md](../live/sim-bench/sim.md#6-metrics)) |
| `impl.sim.frame-guard` | off; a test mode: each frame step's changed game-state arena pages, named by page, pool and writer `pc` on `frame-guard:` lines, with a total at each game's end; pools outside `crates/extensions/lockstep/frame-guard.toml` are failures. Not with `render-census` or the host audit, which use the same access trap ([sim-render-split.md](../rewrites/sim-bridge/sim-render-split.md#the-proof)) |
| `impl.sim.lightmap-store` | on; the lightmap sample `0x000d1e10` is a Rust port over a store of the active structure's geometry blocks and lightmap pixels, read from the map file (`engine::sim_lightmap`), for every caller, and the tick's two render-state record reads (`0x001796e2`, `0x0017b61f`) find a sample of the object made in the tick. Off: the guest's sample, which reads the geometry and texture caches, and the tick's effect tint stays what the effect had at its creation ([sim-render-split.md](../rewrites/sim-bridge/sim-render-split.md#6-render-scratch-and-stamps)) |
| `H2_PACK_LINGER_S` | supervisor idle timeout in seconds, default 60; Live demand holds and cleanup last 60 seconds ([host-halving.md](../live/live-server/dedicated-host/host-halving.md#warm-capacity-from-demand)) |
| `H2_PACK_MAX_MATCHES`, `H2_PACK_MEMORY_MIB`, `H2_PACK_VCPUS`, `LIVE_HOST_PACK_MATCHES` | supervisor slot, memory and CPU budgets; Live selects the class limit or a lower slot count ([dedicated-host.md](../live/live-server/dedicated-host/dedicated-host.md#packed-hosts)) |
| `MALLOC_ARENA_MAX`, `MALLOC_TRIM_THRESHOLD_` | Linux glibc host lease defaults of 2 arenas and 131072 bytes; explicit allocator settings take precedence ([host-halving.md](../live/live-server/dedicated-host/host-halving.md#halving-the-memory)) |
| `H2_STUDIO` | Editor agent socket path when `--socket` is absent (`crates/apps/studio-proto/src/lib.rs`, [editor API](../apps/studio/agent-api/agent-api.md)); `h2 rules lsp` and `h2 hs lsp` call Studio there for the editor extensions' commands ([rules-editors.md](../formats/rules/rules-editors.md#commands-that-talk-to-studio)). |
| `H2_STUDIO_REDRAW` | `continuous`: the Studio window draws every turn of its event loop. Unset, it draws on input, agent requests and motion, else every 100 ms (`crates/apps/studio/src/perf.rs`, [agent-api-perf.md](../apps/studio/agent-api/agent-api-perf.md#redraw)). |
| `H2_CHAT_MODEL` | The model the Studio Chat panel talks to (OpenAI chat completions, Keychain service `openai`). Unset or blank is `gpt-6.2-sol` (`crates/apps/studio/src/ai/chat.rs`, [Chat](../apps/studio/agent-api/agent-api-media.md#chat)). |
| `H2_IMAGEGEN` | Studio image source. `openai` uses the Images API with the macOS Keychain generic password under service `openai`. Studio selects it when the key exists and otherwise selects `codex` (Codex CLI with ChatGPT sign-in). `fake` draws an offline test image. See [Generating images](../apps/studio/agent-api/agent-api-media.md#generating-images). |
| `H2_IMAGEGEN_MODEL` | OpenAI Images model. Defaults to `gpt-image-1`. |
| `H2_IMAGEGEN_CODEX_MODEL` | Codex model for the `codex` image source, passed as `--model` (for example `gpt-6.2-astra`). Unset uses Codex's default. |
| `H2_IMAGEGEN_QUALITY` | OpenAI Images quality. Use `low`, `medium`, `high` or the default `auto`. |
| `H2_FFMPEG` | Selects the local ffmpeg executable for movie conversion (`crates/formats/movies/src/install.rs`). |
| `H2_LAB_JOB_ID`, `H2_LAB_JOB_NAME` | The lab passes its run ID (for example, `0007`) and job label to the game for its window title and memory reports. |
| `H2_MEM_SOFT` | Process footprint at which the game, editor or lab host writes a memory report. Defaults to 8 GiB. Sizes accept binary units such as `12G`. Zero disables both the soft limit and sustained-growth alerts. |
| `H2_MEM_HARD` | Process footprint at which the watchdog writes a report and exits. Defaults to the lesser of 16 GiB and 75% of physical RAM. Zero disables the hard limit. |
| `H2_MEM_SAMPLE` | Mean allocation interval for Poisson stack sampling, in bytes or a binary size such as `1M`. Unset or zero disables sampled stacks. Live bytes and allocation counts per subsystem are always tracked in watched processes ([Finding a leak after the fact](../extensions/agent/agent-api.md#finding-a-leak-after-the-fact)). |
| `H2_MEM_REPORT_DIR` | Directory for watchdog JSON reports and rotating memory flight recorders. Defaults to `logs/mem/` under the selected h2 data directory; a `--follow`/`--watch --fresh-data` child defaults to `<cache>/data/mem`, outside the data dir each launch empties. |
| `h2 lab run --own-data` | Play on the host Mac's own data root, settings and Live accounts, as `h2 play` there would, and keep its `H2_DATA`, `H2_LIVE_*` and `H2_CLOUD_SAVES`. Refused with `--fresh-data`. [Playing on your own data](../apps/cli/lab.md#playing-on-your-own-data) |
| `h2 lab run --mem-limit SIZE` | Cap on the game child's footprint, 12 GiB by default. [Memory limits and reports](../apps/cli/lab.md#memory-limits-and-reports) |
| `h2 lab host [install] --obj-cache-limit SIZE` | Size budget for the object cache image builds use (`obj` beside the lab root, by default `~/Library/Caches/h2recomp/obj`, shared with the Mac's own builds) after each build attempt, 8 GiB by default. The host prunes the least recently used entries first. Zero retains no entries. |
| `h2 lab host [install] --target-limit SIZE` | Size budget for the Cargo target directory image builds and host updates share, 32 GiB by default. The host clears an oversized target after the build. Zero retains no Cargo outputs. |
| `h2 lab host [install] --disk-floor SIZE` | Free space the lab root's volume keeps, 20 GiB by default. A build under it prunes old runs, unused image work directories, the object cache to half its budget and the Cargo target, then fails if still under ([The free-disk floor](../apps/cli/lab.md#the-free-disk-floor-and-h2-lab-clean)). Zero turns it off. |
| `h2 lab clean [--all]` | The same prune on request, or with `--all` everything but a running job's files and the host's binary; prints bytes freed per category and the disk before and after |
| `h2 lab run --dedicated [--host-bots] [--map MAP] [--variant NAME] [--max-players N] [--base-port PORT]` | a headless dedicated System Link host on the lab Mac's LAN IPv4, XNet base 3174 by default (a base reaching the player's 3074 to 3080 is refused), with its lobby opened when `--map` is given ([Dedicated System Link host](../apps/cli/lab.md#dedicated-system-link-host)) |
| `h2 lab sim --arm NAME=VALUE`, `--repeat N`, `--parallel N` | one arm of a sim benchmark and the `H2_FEATURES` its runs get, runs per arm, matches at once in a batch (default 1) ([Sim benchmarks](../apps/cli/lab.md#sim-benchmarks)) |
| `H2_LAB_HOST`, `H2_LAB_SOCKET` | default driving target and local lab socket ([lab.md](../apps/cli/lab.md)) |
| `h2 lab host [install] --max-jobs 1` | active job cap; only 1 is accepted, since the host runs one job at a time ([lab.md](../apps/cli/lab.md#host-files-and-flags)) |
| `h2 lab host watch [--root DIR]`, `h2 lab logs <id\|current> [--follow]` | watch job and service logs on the host or through the paired lab connection ([Watching jobs](../apps/cli/lab.md#watching-jobs)) |
| `h2 lab host [install] --takeover-timeout SECONDS` | player consent answer timeout, 1 to 3600 seconds, default 60; also how long the player has to answer a running job's question ([Player consent](../apps/cli/lab.md#player-consent-before-a-job), [When the player opens a game](../apps/cli/lab.md#when-the-player-opens-a-game)) |
| `h2 lab host [install] --takeover-cooldown SECONDS` | delay after a decline before asking again, default 1800 seconds, 0 lets every job ask ([Player consent](../apps/cli/lab.md#player-consent-before-a-job)) |
| `lab-takeover`, `lab-takeover-dialog`, `lab-takeover-alongside-dialog`, `lab-running-dialog` | the windowed game's consent driver and its three dialogs. Turning off the first, second or third makes consent unavailable while the game window is open; turning off `lab-running-dialog` leaves a running job's question unanswered, so the job finishes and the queue waits ([Player consent](../apps/cli/lab.md#player-consent-before-a-job), [When the player opens a game](../apps/cli/lab.md#when-the-player-opens-a-game)) |
| `agent-audio` | with the agent and DirectSound active, records [`audio.loops`](../extensions/agent/agent-api.md#audioloops) history; switching it off leaves the current-state read available |
| `h2 live mods import --pack`, `--author`, `--source-url`, `--year`, `--version`, `--description`, `--cheating-pack`, `--not-for-online` | pack identity, credit and release metadata ([Importing a mod](../formats/content/maps.md#importing-a-mod)) |
| `h2 live mods capture --disc`, `--out`, `--server`, `--as` | owner’s base disc, compiled image directory, Live endpoint and uploader account ([Mods](../live/live-server/art/live-art-viewer-packs.md#mods)) |
| `attract` | during movie playback outside a film recording or replay, validates the idle movie before the music fades and keeps the music playing if unavailable ([Attract timer](../platform/bink-hle/bink-hle.md#attract-timer)) |
| `H2_SIM` and the sim tooling (`impl.sim.arena-hash`, `H2_DISPATCH_STATS`, `H2_ENTRY_STATS`) | headless matches ([sim.md](../live/sim-bench/sim.md)) |
| `H2_COVERAGE=<ranges>\|all` | counts entries to lifted functions from boot and merges them, on exit and every 60 s, into the coverage ledger `~/Library/Caches/h2recomp/coverage/<image id>.json`; `<ranges>` is `START-END` pairs, comma separated (`0x337000-0x389000,0x2d0000-0x2e0000`), `all` every lifted entry; unset, empty, `0` or `off` counts nothing. Every counted entry takes the host-call thunk, so a wide set costs frame time (`crates/extensions/game/src/coverage_ledger.rs`; [agent-api-render.md](../extensions/agent/agent-api-render.md#profile-where-a-frame-goes), "Entry counts"; read by `h2 graph`, [graph.md](../apps/cli/graph.md#coverage)) |
| `impl.sim.metrics-projection`, `audio.packet-clock` | on; `=off` is the reference the sim budget measures against ([sim-budget.md](../live/sim-bench/sim-budget.md)) |
| `H2_BOOT_VERBOSE`, `H2_FEATURE_PLAN`, `H2_NATIVE_VERBOSE` | log verbosity |
| `H2_BLESS_GOLDEN` | in `forge-shapes`' tests, writes the generators' vertex hashes to `src/tests/golden.txt` instead of comparing them (`crates/formats/forge-shapes/src/tests/shapes.rs`) |
| `H2_PERF_FROM`, `H2_PROFILE*`, `H2_TIMELINE*`, `H2_FRAME_STATS*`, `H2_HOST_PERF`, `H2_AUDIO_STATS`, `H2_SAMPLE_*`, `render-timing`, `render-census` | perf capture ([profiling.md](../tools/perf/profiling.md)) |
| `H2_BOOT_GFX*`, `H2_BOOT_STOP_AT_PRESENT`, `H2_BOOT_INPUT*` | headless rendering, captures and input |
| `H2_BOOT_FPS_FROM`, `H2_BOOT_REALTIME` | Headless frame-report start and wall-clock pacing (`crates/apps/boot/src/lib.rs`). |
| `H2_RENDER_TIMING_SITES` | Row budget of the render timing report (`crates/rewrites/render-bridge/src/render_timing.rs`). |
| `frame-scene.sink` | on; `frame-scene.sink=off` turns it off. Records carried guest work by view and slot. A locked run (headless, unpaced, `H2_BOOT_STOP_AT_PRESENT`) records but adopts frames only when the switch is set explicitly. With `frame-scene.census`, the original renderer presents every frame and the sink records target and readback history. With the native frame step enabled and guest rendering on the game thread, a GPU display supplies sealed scenes for private draws. The headless lighting A/B uses its own pair of views. A display with a render thread can present eligible frames directly at 1x or through its single copy at any render grid `RenderScale::replayable_display` accepts, whole or fractional (3440x1440 is 43/8 across and 3 down; 5120x1440 is 8 and 3); only a window that minifies an axis, magnifies one past 12x, or exceeds 36 times the guest's pixels keeps the original renderer. When not locked, the owner also runs the display-rate loop above 30 fps (`render.stats`' `display_rate`, [section 7](../rewrites/frame-scene/frame-scene.md#7-60-and-120-fps-from-two-scenes)). [FrameScene slice 6](../rewrites/frame-scene/frame-scene.md#slice-6-the-renderer-owns-game-view-frames) |
| `frame-scene.sink` | on; `frame-scene.sink=off` turns it off. Records carried guest work by view and slot. A locked run (headless, unpaced, `H2_BOOT_STOP_AT_PRESENT`) records but adopts frames only when the switch is set explicitly. With `frame-scene.census`, the original renderer presents every frame and the sink records target and readback history. With the native frame step enabled and guest rendering on the game thread, a GPU display supplies sealed scenes for private draws. The headless lighting A/B uses its own pair of views. A display with a render thread can present eligible frames directly at 1x or through its single copy at a uniform integer render scale; other resolutions keep the original renderer. When not locked, the owner also runs the display-rate loop above 30 fps (`render.stats`' `display_rate`, [section 7](../rewrites/frame-scene/frame-scene.md#7-60-and-120-fps-from-two-scenes)). [FrameScene slice 6](../rewrites/frame-scene/frame-scene.md#slice-6-the-renderer-owns-game-view-frames) |
| `H2_PIPELINE_CACHE`, `H2_GFX_COMPILE_THREADS`, `H2_RENDER_OVERRIDES` | D3D pipeline cache and sibling native descriptor archive, D3D compile workers, hot render overrides. The first two, with `H2_PREWARM_PROGRAMS`, are read through `gfx::options` (`GfxOptions::from_env`); the web build has no environment and takes `GfxOptions` from the page (`gfx::options::set`), else no compile worker and no pipeline cache ([wasm32-port.md](web-runtime/wasm32-port.md)) |
| `WGPU_BACKEND` | the wgpu backends a window, headless GPU context, tool or GPU test may use, a comma list (`vulkan`, `metal`, `dx12`, `gl`); unset, by `gfx::GpuHost::backends`: Vulkan on Linux and other Unix, every backend on Apple and Windows. The UWP app (`GpuHost::WindowsApp`) ignores it and uses DX12 alone (`gfx::instance_for`, [linux.md](../apps/app/linux.md#desktop-build)). On wasm32 the backend is the browser's WebGPU |
| `H2_PREWARM_PROGRAMS` | most D3D programs the pipeline cache prewarms at startup and at each map load, most recently seen first; unset or not a number: 1024 (`PREWARM_PROGRAMS`); `0` or `off`: none ([Persisted keys, prewarmed](../platform/gfx/graphics.md)) |
| `H2_LOCKSTEP*` | Lockstep settings |
| `H2_INPUT_RECORD`, `H2_INPUT_REPLAY` | Record or replay the guest's input reads. A boot with either tap excludes editor object edits and map reloads. [Input](../extensions/agent/agent-api.md#input-act-like-a-player) |
| `H2_FILM_OUT`, `H2_FILM_DIR` | Recording destination and film library location ([film format](../live/film/film-format.md)). |
| `film-autorecord` | On by default; `H2_FEATURES=-film-autorecord` turns it off. `h2 play` records each session into the film library when no `--film` or `H2_FILM_OUT` names a file, so each of its games appears in Theater's Recent tab as a film of its own ([Recording every game](../live/film/film-format.md#recording-every-game)). |
| `data-salts` | On by default; `H2_FEATURES=-data-salts` turns it off. Seeds every data array's salt counter before each game starts, so a game's start does not depend on the games before it ([Theater design](../live/theater-state/theater-design.md#the-film)). |
| `object-pool-clear` | On by default; `H2_FEATURES=-object-pool-clear` turns it off. Zeroes the object memory pool before a game loads when no object is live, so a game's objects start in clean memory ([Theater design](../live/theater-state/theater-design.md#the-film)). |
| `H2_THEATER_ARENA_DUMP=DIR` | Writes the game-state arena at entry to each game's first update to `DIR`: `arena-recorded-<tick>-<pid>.bin` by a recording and `arena-watch-<tick>-<pid>.bin` by a film played from its game start. Two dumps of the same start are compared byte for byte to name the structure a start hash that does not reproduce differs in ([Theater design](../live/theater-state/theater-design.md#starting-a-film-in-the-running-game)). |
| `H2_THEATER_MEASURE=1` | enables [Theater measurements](../extensions/agent/agent-api.md#theater-transport) on the recorder or player, including guest write-watch counts during recording |
| `H2_THEATER_RING=0` | turns off the [session ring](../live/theater-state/theater-design.md#the-session-ring) of a film being watched or played: a seek behind the tick shown takes the start route (`crates/extensions/game/src/theater/ring.rs`) |
| `H2_THEATER_RING_MIB=N` | the session ring's cap in MiB of stored entries, past which it thins its older half; unset or not a number: 256 ([session ring](../live/theater-state/theater-design.md#the-session-ring)) |
| `H2_TELEMETRY=0`, `H2_TELEMETRY_FILE` | Disable telemetry or write a local capture (`crates/live/live-telemetry/src/config.rs`). |
| `H2_BACKGROUND_THREADS` | how many threads one background job (including nav, visibility and native pipeline builds) splits across; unset, `0` or not a number: a quarter of the cores, at least one; at most the cores ([background-work.md](background/background-work.md)) |
| `H2_BOTS_MAP_INLINE` | `1`: a map's bot data (nav mesh, walls, visibility grid) is read on the game thread before the frame's pads instead of on a worker, so the tick the bots first have it does not depend on the host's load. `h2 sim` sets it (`crates/extensions/game/src/bot_glue.rs`, `MAP_INLINE_ENV`) |
| `H2_BOT_THREADS` | Bot think workers: a count, `auto` (one fewer than the cores, at most 8), or unset, `0`, `off` for serial. Batched pads equal serial pads. `h2 sim run` sets it from the match's `bot_threads`, else to `min(phantoms, cores - 1)`; a variable already set wins, and `h2 sim batch` children stay serial (`crates/live/bots/src/think.rs`, `THREADS_ENV`; `crates/apps/cli/src/sim_cmd.rs`, `think_env`; [sim.md](../live/sim-bench/sim.md#bot-thinking-across-cores)) |
| `H2_BOT_PIPELINE` | `1`, `on`, `true` or `yes`: the thinks overlap the guest's tick and their pads are the next tick's, a different but repeatable match. `h2 sim run` sets it from the match's `bot_pipeline`; a variable already set wins (`think.rs`, `PIPELINE_ENV`) |
| `H2_PHANTOM_BUILD_CHECK=1` | builds every phantom seat's action twice, on the switches' path, input stage and body and on the other path (the alias on live RAM or the copy-on-write view) with the guest input stage and builder, keeps the first build's result, and counts the seats whose outcome, action bytes or history differ in the sim report's `wall.phantom_build_mismatches` (`crates/extensions/game/src/bot_glue/retail_input.rs`, `check_mode`; [sim-phantom-build.md](../live/sim-bench/sim-phantom-build.md)). A diagnostic: every seat costs both builds |
| `H2_SIM_CACHE_TEMPLATE=0` | `0`, `off`, `false` or `no`: `h2 sim batch` runs start with an empty Z: and an unseeded N:, and copy every map (`shared`, `single_player_shared`, the main menu, the match's map) from the disc, instead of cloning the image's template (`crates/apps/cli/src/sim_cmd/cache_template.rs`, [Sim batches: a warm Z:](cache-slots.md#sim-batches-a-warm-z), [a warm N:](cache-slots.md#sim-batches-a-warm-n)) |
| `H2_SIM_CACHE_SEED` | set by `h2 sim batch` on each child: the template's N: slot directories, joined as `PATH` is. On a light host the VFS clones them into N: straight after the boot's format (`vfs::CACHE_SEED_ENV`, `vfs::Config::cache_seed`, [a warm N:](cache-slots.md#sim-batches-a-warm-n)); not for users |
| `map-copy.lobby` | on for light hosts (sims and dedicated hosts), off elsewhere: the main loop's background map copy (the call returning to `0x12b571`, the one the System Link lobby waits on) runs up to 16 steps a frame, the same calls in the same order. `H2_FEATURES=-map-copy.lobby` is the A/B arm (`crates/extensions/game/src/map_copy.rs`, [Copy speed on the loading screen](cache-slots.md#copy-speed-on-the-loading-screen)) |
| `H2_BOTS_NAV_AUTO` | `0`, `off`, `false` or `no`: the game builds no bot nav meshes or visibility grids by itself; unset or anything else: on (`crates/live/bots/src/autonav.rs`, `ENV`) |
| `H2_WATERMARK` (`0` off; `full` adds the player, level, world and render-picture lines, [app.md](../apps/app/app.md#watermark)), `H2_DEBUG_MENU`, `H2_SNAPSHOT_PROBE`, `H2_UI_WATCH`, `H2_UI_PREVIEW_DIR`, `H2_UI_SHEET_DIR`, `H2_SKULLS_REVEAL` | snapshot, UI and play-test aids |
| `LIVE_MAX_HOSTS` | concurrent dedicated leases, default 4. Zero disables admission. Accepted caps are 0–4, 16, 64, 256 and 1,024. The Worker derives per-class container limits at deploy time ([capacity steps](../live/live-server/dedicated-host/host-halving.md#caps)) |
| `h2 host run --pack-control IP:PORT` | private supervisor address supplied to the packed child to read its usage at match end ([packed hosts](../live/live-server/dedicated-host/dedicated-host.md#packed-hosts)) |
| `h2 live invite grant <gamertag> [--open-cap N]` | grants invite access, optionally limiting a non-admin's open invites ([Live admins](../live/live-server/admin/live-admin.md#5-the-dashboards-server-screen-and-admin-invites)) |
| `h2 live invite ungrant <gamertag>` | removes the explicit grant and closes a non-admin's open invites |
| `H2_LIVE_SCREENSHOT_CLASSIFIER_URL` | optional native screenshot classifier at a literal loopback HTTP address. Unset holds captures for review when no classifier is installed ([Screenshot review](../live/live-server/admin/live-admin-moderation.md#screenshot-review)) |
| `H2_NO_COOP_ROW` | If present, hides the co-op row (`crates/extensions/game/src/registration.rs`). |
| `H2_HOST_*`, `H2_LEASE`, `H2_TOKEN`, `H2_LIVE`, `H2_DATA_*` | Dedicated host settings, leased credentials and bundle selection (`crates/apps/cli/src/host_cmd`, [host build](../live/live-server/dedicated-host/dedicated-host-build.md)). |
| `H2_IMAGE` (`h2 host run --out`) | the game module directory a dedicated host runs. Unset: the verified host-data bundle's `image/`; the host stops with a named error when the bundle has none or its stamp does not match this `h2` ([The game module](../live/live-server/dedicated-host/dedicated-host-build.md#the-game-module)) |
| `H2_HOST_COVERAGE` | `deploy/host/build.sh --module`: the coverage list for a slim module ([slim host](../live/live-server/dedicated-host/dedicated-host-build.md#slim-host)) |
| `H2_LIVE_*` | Live account, server and storage settings (`crates/apps/cli/src/play_live.rs`, `crates/live/live-server/src/standalone.rs`, `crates/live/live-worker/src/settings.rs`). |
| `H2_XNET_*`, `H2_COOP_*` | XNet endpoint and network diagnostics, co-op overrides and test controls (`crates/live/live-hle/src/network_config.rs`, `crates/extensions/game/src/coop_live.rs`, `crates/apps/cli/src/coop_test_cmd.rs`). |
| `H2_DATA`, `H2_DISC`, `H2_XBE`, `H2_BENCH_*`, `H2_REPLACED_OUT`, `H2_DECLARED_OUT`, `H2_CENSUS_OUT` (the census test, lift-pruning.md) | Data directory, local disc and executable inputs, and parameters for individual test or benchmark harnesses. |

## Boot runner

The environment the boot runner reads ([BOOT.md](boot.md)).

| Switch | What |
|---|---|
| `H2_FASTMEM=0` | **On by default.** Generated code does inline RAM checks/copies; unsupported accesses use Rust. `0` compiles without them; set it for both `h2 build` and `h2 run`/`play`, since changing compiler flags invalidates the dylib stamp. This is the gated inline path, not fault-driven fastmem. |
| `H2_X87_NATIVE=0` | **On by default.** Generated code runs range-guarded x87 arithmetic in native binary64 (see [x87-native.md](../recompiler/emit/x87-native.md)). `0` keeps every operation on the `h2x87_v1_*` helpers. A compiler flag: part of the dylib stamp and object cache keys, so set it for both build and run. |
| `H2_SSE_NATIVE=0` | **On by default.** Generated code runs guarded SSE add, subtract, multiply, divide and square root in native SIMD ([sse-native.md](../recompiler/emit/sse-native.md)). `0` uses the integer `h2s_*` helpers for every operation. A compiler flag, like `H2_X87_NATIVE`: set it for both build and run. |
| `H2_ACCESS_COUNT=access`, `H2_ACCESS_COUNT=0` | **The block clock by default** (unset or `block`): generated handlers count the plan's block costs, not guest memory accesses, and charge them in bulk (module feature 64; see crates/recompiler/emit/RUNTIME-CONTRACT.md and [block-clock-imprecise-faults.md](block-clock-imprecise-faults.md)). `access` is the access clock, the handlers counting their accesses (feature 1 alone); `0` lets the runtime charge each accessor call. Any other value is refused. It changes the C: part of the dylib stamp, the emit cache key and an `h2 lab` build variable, as `H2_PASSES` is. |
| `H2_BOOT_VERBOSE=1` | log boot notes, fallback analysis and cache diagnostics |
| `H2_BOOT_GFX=<dir>` | a run with no window (`h2 serve`, `h2 run`) builds the native renderer on a headless GPU, presenting offscreen at the resolution setting's size with every sealed frame drawn in order, and writes presented frames to `<dir>/frame-NNNNN.png` (`crates/extensions/game/src/frame_writer.rs`). Whole-frame `render.capture` needs it in such a run. Ignored with a window, on a light host and in a film replay; refused in sim mode |
| `H2_BOOT_GFX_EVERY=N` | with `H2_BOOT_GFX`, keep the first sealed frame and every present numbered a multiple of N (default 30); `never` renders on the GPU but writes no PNGs |
| `H2_BOOT_STOP_AT_PRESENT=N` | end the run once N frames are presented |
| `H2_BOOT_FPS_FROM=N` | measure the report's fps window from present N (default: the last 100) |
| `H2_BOOT_REALTIME=1` | pace the scheduler to wall-clock time (`Pacer::real_time`); off by default, so runs go as fast as the host allows |
| `H2_BOOT_CACHE=<dir>` or `off` | the boot cache (default `$TMPDIR/h2boot-cache`), shared by every `--out`: the fallback's unread jump-table targets, and the image's analysis (`analysis-<hash>-<size>-<analyzer>.h2a`), keyed on the XBE hash and size and on `ANALYSIS_SOURCE_HASH` (xbe and analyse sources, the `Cargo.lock` entries they reach, rustc version). `h2 build` writes the analysis and the fallback reads it at run time; `H2_TRACE` skips it. `off` caches nothing |
| `H2_BOOT_INPUT=BUTTONS@WHEN,...` | scripted pad timeline through the keyboard pad and XInputGetState. BUTTONS: `A B X Y BLACK WHITE LT RT UP DOWN LEFT RIGHT START BACK LS RS LUP LDOWN LLEFT LRIGHT` or a key name, joined with `\|`. WHEN: `T`, `T+D` or `T-U`, a slice or (`f` prefix) a present count; held 4 presents or 100 slices by default. Each press is printed. |
| `H2_BOOT_INPUT_FILE=<file>` | the same entries, one per line, `#` comments; merged with `H2_BOOT_INPUT` |

## Profiling

`perf::Session::from_env` reads these ([profiling.md](../tools/perf/profiling.md)).

| Switch | What |
|---|---|
| `H2_PROFILE=<dir>` | sample the calling thread, write the profile there |
| `H2_PROFILE_HZ` | rate (default 1000) |
| `H2_PROFILE_TOP` | rows per table (default 25) |
| `H2_PROFILE_CPU=1` | on-CPU samples only |
| `H2_TIMELINE=<file.json>` | record a timeline and write it there |
| `H2_TIMELINE_CATS` | categories, e.g. `all`, `default`, `frame,d3d,gfx`, `all,-hle` |

## Live Worker settings

Worker variables (`[vars]` in wrangler.toml) and secrets. The names are `h2-live-server`'s environment names where it has them (`crates/live/live-worker/src/settings.rs`; [live-worker.md](../live/live-worker/live-worker.md#settings)).

| Switch | What |
|---|---|
| `H2_LIVE_ID` | Worker variable. The server id: the host in every author id. It must stay what the machine's server had. |
| `H2_LIVE_SERVER_KEY` | Worker secret. The server's key, base64 as in `server.key`. |
| `H2_LIVE_PUBLIC_URL` | Worker variable. The URL clients use, shown in discovery. Default `https://<id>`. |
| `H2_LIVE_ADMINS` | Worker variable. Admin gamertags, comma-separated. |
| `H2_LIVE_INVITE_ONLY` | Worker variable. `1`: account creation needs an invite. |
| `H2_LIVE_PRIVATE` | Worker variable. `1`: reads need a token too. |
| `H2_LIVE_BUILD` | Worker variable. The deployed commit, set by `deploy.sh` with `--var`. `/healthz` sends it as the `x-h2-build` header and the deploy check compares it. Unset on a deploy that bypasses the script. |
| `H2_LIVE_FORCE_CONTAINERS` | `deploy.sh`. `1`: roll the host container apps out even when the host image tag is unchanged (needed for a new `LIVE_MAX_HOSTS` or class change). |
| `H2_LIVE_GAME_ART_URL` | Worker variable. Published game art, `<public bucket URL>/art/<stamp>` (what `h2 live assets publish` prints). `/art/game/*` redirects there and `/art/emblem/*` reads its manifest and masks. With it unset, both paths return 404 and the web app uses its own art pack. |

## Cross-build target directories

The cross builds use Cargo target directories of their own, because `RUSTC_BOOTSTRAP` and `-Zbuild-std` would otherwise invalidate the host build's artifacts ([building.md](../apps/cli/building.md)).

| Switch | What |
|---|---|
| `H2_APPLE_TARGET_DIR` | the `h2host` runtime cross-built for tvOS or iOS (`platform/apple/build.sh`). Default `target/<tvos\|ios>-cross`. |
| `H2_APPLE_HOST_TARGET_DIR` | the host-side `h2` and packer that `build.sh` runs for the disc subset and game module. Default `target/apple-host-pack`. |
| `H2_WINDOWS_TARGET_DIR` | the Windows cross build (`platform/windows/env.sh`, so `windows-dll` and `check-windows`). Default `target/windows-cross`. |

## DualSense speaker and mute

Set, each locks its row in the Settings menu ([playstation-audio.md](../platform/audio/playstation-audio.md)).

| Switch | What |
|---|---|
| `H2_PAD_SPEAKER` | `0` off, `1` on with defaults, otherwise a TOML file of the keys below (on unless it says `enabled = false`). Set, it locks the in-game row (below). Default: unset: the in-game row decides, on until turned off. |
| `H2_PAD_SPEAKER_DEVICE` | Output device name (substring, case-insensitive); `auto` tries DualSense, then a DS4, then a Steam Controller's trackpad haptics when one is connected; `haptics` (or `steam`) asks for those alone ([steam-controller.md](../platform/input/steam-controller.md)). Default: `auto`. |
| `H2_PAD_SPEAKER_EXCLUSIVE` | `1` plays routed sounds only on the controller, `0` on both. Default: `1`. |
| `H2_PAD_MUTE` | `1` the mute button toggles mute and its LED, `0` leaves the button alone. Set, it locks the Voice screen's Mute Button row (`[pad] mute_button`; a row press reaches the HID thread at once through `PadHid::mute_switch`: on sets the LED for the current state, off unmutes and puts the LED out). Default: `1` (acts once a DualSense is found). |

## Build metadata and platform scripts

Set by the platform scripts, the justfile and CI; the game reads none of them.

| Switch | What |
|---|---|
| `H2_BUILD_SHA`, `H2_BUILD_BRANCH`, `H2_BUILD_UNIX` | Build identity shown in the watermark and the lab host's report. `H2_BUILD_SHA` and `H2_BUILD_BRANCH` override what `crates/apps/app/build.rs` reads from git; `H2_BUILD_UNIX` is the build time it records. |
| `H2_ISO` | `just iso=PATH` default: the disc image, else `H2_DISC`, else `disc/halo2.iso` (`justfile`). |
| `H2_IMAGE_LIB`, `H2_CENSUS_COMMIT` | `scripts/crash-census.py`: the image module whose pruned table the guest callouts are looked up in (default the agent image's fast module), and the commit label printed in the report (default `the working tree`). |
| `H2_PARITY_BOOT_SECS`, `H2_PARITY_CALL_SECS` | `scripts/render-parity`: the bound on the game reaching gameplay (default 420) and on each other call (default 60), in seconds. |
| `H2_BIN` | An existing `h2` binary for `deploy/host/build.sh` and `scripts/h1-parity.sh`, instead of building one. |
| `H2_OPT_VALUE` | The `H2_OPT` a Buck module rule exports to the build (`platform/linux/BUCK`). |
| `H2_MAKEMSIX`, `H2_XBSYMDB` | Paths to the `makemsix` tool (`scripts/doctor.sh`) and the XbSymbolDatabase checkout (`crates/recompiler/symbols/src/lib.rs`, default `.tools/XbSymbolDatabase`). |
| `H2_APPLE_TARGET_DIR`, `H2_APPLE_HOST_TARGET_DIR`, `H2_WINDOWS_TARGET_DIR` | Cargo target directories for the tvOS and iOS cross build, its host-side packer, and the Windows cross build ([building.md](../apps/cli/building.md)). |
| `H2_XBOX` | The console's address for the `just` Xbox recipes. |
| `H2_XBOX_OUT`, `H2_XBOX_TARGET_DIR`, `H2_XBOX_HOST_TARGET_DIR`, `H2_XBOX_KEYS`, `H2_XBOX_BUILD_DRY_RUN`, `H2_XBOX_API_CHECK` | `platform/xbox/build.sh`: package output directory, the two Cargo target directories, the signing key directory, a dry run that prints the plan, and `warn` to package despite imports missing on the console. |
| `H2_XBOX_CER`, `H2_XBOX_PACKAGE_NAME`, `H2_XBOX_USER` | `platform/xbox/deploy.sh` and `xbox.sh`: the certificate to install, the package name (default `h2recomp.Halo2`) and the Device Portal user. |
| `H2_XBOX_AGENT_CMD`, `H2_XBOX_SYMBOLIZE_CMD`, `H2_XBOX_SYMBOLS`, `H2_XBOX_PROFILE_DIR` | `xbox.sh profile`: the agent and symbolizer commands, the symbol directory and where profiles are written. |
| `H2_WORKER_HOME` | The Worker toolchain's home for `crates/live/live-worker/deploy.sh` and the deploy workflow, and `site-blobs/` there, the browser site's heavy files between the build's split and the R2 upload (default `~/.cache/h2-live-worker`; [web-play.md](../apps/h2-web/web-play.md#heavy-files)). |
| `STUDIO_WEB_PROVIDER_DIR`, `STUDIO_WEB_SKIP_PROVIDER` | `scripts/studio-web.sh`: an existing dear-imgui-rs v0.23.0 checkout to build the `imgui-sys-v1` provider from (default: a clone in the target directory), and `1` to build only Studio's module and its glue ([web-editor.md](../apps/studio-web/web-editor.md)). |
| `H2_CLOUDFLARED` | The `cloudflared` binary the tunnel helper starts (`crates/apps/cli/src/tunnel.rs`); default `cloudflared` on `PATH`. |

## Dedicated host, theater and sim plumbing

Variables one `h2` process sets for a child it starts. They are listed so a
person reading a process environment can tell what set them.

| Switch | What |
|---|---|
| `H2_PACK`, `H2_REGION` | `deploy/host/entrypoint.sh`: `1` starts the pack supervisor instead of a single host; the region passed to it as `--region`. |
| `H2_PACK_CONTROL`, `H2_BASE_PORT`, `H2_PACK_DATA`, `H2_PACK_AGENT_PORT`, `H2_TUNNEL_LISTEN` | Environment form of the `h2 host pack` flags `--control-listen`, `--base-port`, `--data`, `--agent-port` and `--tunnel-listen`; a flag wins (`crates/apps/cli/src/host_cmd/pack.rs`). |
| `H2_PUBLIC_ADDR` | The public IPv4 address or `ADDR:PORT` the host advertises for XNet (`crates/apps/cli/src/host_cmd/process.rs`). |
| `H2_TUNNEL_URL` | The public tunnel URL the supervisor passes to a packed child. The theater child drops both tunnel variables. |
| `H2_TUNNEL_UDP_LISTEN`, `H2_TUNNEL_UDP_PUBLIC` | The host tunnel's datagram path: the UDP address it binds, and the IPv4 `ADDR:PORT` its hello offers clients (default: the bound address; `0.0.0.0` means the tunnel URL's host). Unset, the host offers no datagram path and every client stays on the WebSocket (`crates/live/live-hle/src/tunnel_host.rs`, [dedicated-host-ops.md](../live/live-server/dedicated-host/dedicated-host-ops.md#host-tunnel)). |
| `H2_FILM_GAME_ID`, `H2_FILM_PENDING_RECEIPT` | A dedicated host child's game id and the path of its pending film receipt (`crates/apps/cli/src/host_cmd/process.rs`). |
| `H2_THEATER_WORK`, `H2_THEATER_VIEW`, `H2_THEATER_RANGE`, `H2_THEATER_FILM_ID` | The watching Theater process starts a clip or replay child with a private work directory, a JSON initial view, a `start:end` tick range and the film id (`crates/apps/cli/src/theater_cmd.rs`). |
| `H2_SIM_BATCH_ID`, `H2_SIM_BATCH_LOCKS` | `h2 sim batch` tells each child its batch id and the lock files its slots hold (`crates/apps/cli/src/sim_cmd.rs`). |
| `H2_SIM_REPORT` | Path the sim's report is written to when a run finishes (`crates/live/sim-bench/src/lib.rs`). |
| `H2_OBJECTS_COMPARE` | Any value but `0`: at every `Port` or `Guest` row's seam the objects store is checked against an import of the arena, and a difference panics with the row's name (`sim_bridge::world::check_objects_level`, [sim-world-design.md](../rewrites/sim-world/sim-world-design.md), row O1); each in-place read of an object table (a callout's, an AI entry's, `sim_bridge::object_writes`) is checked against a whole import too (always on in a debug build). Off by default. |
| `H2_SIM_STORE`, `H2_SIM_STORE_RECORD` | A directory of verified map bytes served instead of the disc, and a file that records the bytes a run's guest read to build one (`crates/runtime/vfs/src/sim_store.rs`, `h2 sim store`). |
| `H2_SIM_RIG_FIXTURES` | The directory the sim rig's checks read their snapshot fixtures from; unset, `sim-rig/` beside `H2_XBE`, then `disc/sim-rig/` (`crates/apps/boot/src/sim_rig.rs`, [sim-rig.md](../apps/boot/sim-rig.md)). |
| `store-maps` (`H2_FEATURES`) | Serves the disc's `maps\*.map` from the tag store at `<data>/tags` (each map's skeleton and extent table) and never the disc's files; a map the store lacks is a named error ([asset-store.md](../tools/workspace/asset-store.md), `crates/runtime/vfs/src/store_map.rs`). Off until slice AS2 is accepted. |
| `H2_SERVER_MAP_DIR` | Where a light host reads server-side map overrides (`crates/apps/boot/src/lib.rs`). |
| `H2_SNAPSHOTS` | Snapshot store root; default `snapshots` in the cache directory (`crates/runtime/snapshot/src/store.rs`). |

## Game overrides and diagnostics

| Switch | What |
|---|---|
| `H2_HALO1_SANDBOX`, `H2_HALO1_ASSETS`, `H2_HALO1_HUD` | The Halo 1 options' environment names; each takes `halo1` or `halo2` ([campaign.md](../tools/h1/campaign/campaign.md)). |
| `H2_HEALTH_MODEL` | `halo1` or `halo2`: debug override of the health model chosen per map (`crates/extensions/game/src/health.rs`). |
| `H2_BOT_AIM_MODEL` | `code` or `net`: the aim model for bots whose tuning names none; anything else keeps `code` (`crates/live/bots/src/tuning.rs`). |
| `H2_PHANTOM_LOBBY` | `0`: phantom bots join only a running game and leave when it ends, not the lobby ([bots.md](../live/bots/bots.md)). |
| `H2_ANIM_GRAPH_TRACE` | `1`: print each animation manager graph bind (`mgr+0x68`: the manager, graph, writer, owning object and whether it names a live `jmad`), and stop by name when a bad graph reaches the action lookup `1cc2f0` (`crates/rewrites/engine/src/sim_anim/manager/graph_trace.rs`, [animation-manager.md](../rewrites/sim-anim/animation-manager.md#graph-lookup)). |
| `H2_EDITOR_PROBE` | With the editor's headless screenshot runner, print the windows and widgets a script can aim at (`crates/apps/studio/src/headless.rs`). |
| `H2_BOOT_DYLIB`, `H2_RETAIL_MODULE` | The generated game module for the ignored `boot` and bot-input tests. |

## Test, bench and disc-backed check inputs

Read only by ignored tests, examples and benches. Most need the disc (`H2_DISC`).

| Switch | What |
|---|---|
| `H2_DIFF_SEEDS` | comma-separated seeds; the layer test defaults to `1,7,99`, `differential` to its first default seed. Read by: `crates/rewrites/engine/tests/{differential,layer_differential}.rs` (`--features differential`, need `H2_XBE`). |
| `H2_SIM_PARITY_DIR`, `H2_SIM_PARITY_TICKS`, `H2_SIM_PARITY_ONLY`, `H2_SIM_PARITY_STEPS`, `H2_SIM_PARITY_DUMP`, `H2_SIM_PARITY_WATCH` | The sim parity harness (`crates/rewrites/engine/tests/sim_parity.rs`, `--features differential`, needs `H2_XBE`; `scripts/sim-parity.sh` sets the directory): the directory of `.h2pt` traces (default the cache's `sim-parity`; no traces fails the test), the most ticks per trace, a name filter, the lifted steps one tick may take (default 400,000,000), and, set, every differing byte run printed with its owner and the lifted, Rust and entry bytes; `H2_SIM_PARITY_WATCH` is a hex guest address whose writers (step, registers, open calls) the lifted run prints. |
| `H2_DIFF_SCALE` | a multiplier on the cases per seed (default 1). Read by: `crates/rewrites/engine/tests/differential.rs`. |
| `H2_WEB_STEPS`, `H2_WEB_SECS` | The browser boot on the host (`crates/runtime/web-runtime/tests/retail_boot.rs`, ignored, needs `H2_ISO`): the most page steps (default 600, ten logical seconds at 60 Hz) and wall seconds (default 600) it runs. |
| `H2_EMIT_FULL` | `1`: build the whole image through generated C instead of only the functions the entry run lifted (minutes, cached afterwards). Read by: `crates/recompiler/emit/tests/entry.rs` (needs `H2_XBE`). |
| `H2_PERF_ITERS`, `H2_PERF_TRIALS`, `H2_PERF_KIND`, `H2_PERF_MAPS`, `H2_EXECUTOR_ROUNDS` | Emit tests: iterations, trials, kind filter and mapping count of `perf.rs`; rounds of the second-executor test. |
| `H2_CLIF_JOBS`, `H2_ORACLE_FIXTURES`, `H2_ORACLE_PASSES`, `H2_X87_WIDE_CASES` | Compile threads for the Cranelift image test; fixture list (`xtask` sets it) and pass spec for the lift oracle; case count for the wide x87 test (default 200,000 per width). |
| `H2_SCHEMA_MAPS`, `H2_SCHEMA_OUT`, `H2_SCHEMA_PROBE`, `H2_SCHEMA_WHY`, `H2_SCHEMA_ODD`, `H2_SHUFFLE_LAYOUT`, `H2_TRANSPLANT`, `H2_TRANSPLANT_FROM` | `crates/formats/tags/tests/tag_schema.rs`: maps to infer from, schema output file, root-word probe (`hlmt:0x58`), diagnostics, child layout, and the tag to transplant and its source. |
| `H2_DEFS_GROUPS`, `H2_DEFS_MAPS`, `H2_DEFS_SKELETON`, `H2_DEFS_ANNOTATE`, `H2_DEFS_EXTRA`, `H2_DEFS_DUMP`, `H2_DEFS_DUMP_NODES` | `crates/formats/tags/tests/tag_defs.rs`: tag groups and maps to check, skeleton and annotated modes, extra definition files, and dumps. |
| `H2_BUILD_MAPS`, `H2_GROW_TAGS`, `H2_REPO_MAPS`, `H2_REPO_DIR`, `H2_REPO_COUNT_RAW`, `H2_PROBE`, `H2_PROBE_MAP` | Tag-repository and map-build tests: maps to use, extra tags to add (default 500), where to keep the repository, sizing without writing, and BSP root probes. |
| `H2_TAGS` | The extracted tag tree for the ignored Waterworks arena check (`crates/tools/firefight-kit/src/builtin/ensure/tests.rs`; default `tags`; needs `H2_DISC`). |
| `H2_STAGE_BASE` | The base map of the content stage's disc test (`crates/tools/content-kit/tests/stage_disc.rs`; default: the project's, `lockout`). |
| `H2_HS_MAP`, `H2_HS_TICKS` | The disc script-VM test (`crates/formats/hs/tests/vm_disc.rs`): limit the map and set ticks per phase (default 3000). The disc differential in `crates/rewrites/sim-bridge/src/sim_native/hs_differential.rs` reads them too (default 60 ticks), and `H2_HS_REPORT`, a file that gets one line per map. |
| `H2_SAVED_VARIANT` | A game-written saved variant payload to check (`crates/formats/variants/tests/disc.rs`). |
| `H2_MAP`, `H2_MAPS`, `H2_BASE`, `H2_STEMS`, `H2_LEVELS` | Map stems for the Halo 1 converter and asset tests (defaults such as `lockout`, `beavercreek`, `05a_deltaapproach`). |
| `SHADERS_NO_GPU` | Makes the shader GPU tests pass without an adapter (`crates/formats/shaders/tests/common/mod.rs`). Not an `H2_` variable. |
| `H2_SHADER_CORPUS` | The extracted shader directory for the corpus tests (`crates/formats/shaders/tests/corpus.rs`). |
| `H2_TITLE_CHECK`, `H2_PREVIEW_CHECK`, `H2_GEOMETRY_CHECK`, `H2_GEOMETRY_BEFORE`, `H2_LOOKS_MAPS`, `H2_CATALOG_CHECK` | Output directories and map list for the Live art disc checks (`crates/apps/cli/src/live_*.rs`). |
| `H2_ARCHIVE_DUMP`, `H2_V8_DUMP` | A recorded archive or v8 packed-record file for the Live protocol tests and `web/bench`. |
| `H2_UPDATE_GOLDEN` | `1` rewrites the committed golden files of the Live protocol tests. |
| `H2_S3_TEST_ENDPOINT`, `H2_S3_TEST_ACCESS_KEY`, `H2_S3_TEST_SECRET_KEY`, `H2_S3_TEST_BUCKET`, `H2_S3_TEST_REGION` | An S3-compatible bucket for `crates/live/live-server/tests/s3_server.rs`; the test skips without the first four. Region defaults to `auto`. |
| `H2_LEAK`, `H2_TEST_FLAT_FAULT_CHILD` | Sentinels that the lab and flat-RAM tests set to check that the environment does or does not reach a child. |

## Web mock server

`web/mock/server.ts` serves a fake Live service for the web app.

| Switch | What |
|---|---|
| `H2_MOCK_SESSIONS`, `H2_MOCK_HISTORY_MIN`, `H2_MOCK_QUIET` | Open sessions kept (default 5), minutes of history (default 20), and `1` for no new games. |
| `H2_MOCK_STATIC`, `H2_MOCK_TAMPER` | A built app directory to serve (SPA fallback); corrupt every nth event's data to show bad signatures. |
| `H2_MOCK_GAME_ART`, `H2_MOCK_GAME_ART_DIR`, `H2_MOCK_MAP_GEOMETRY`, `H2_MOCK_MODELS`, `H2_MOCK_FURNITURE`, `H2_MOCK_INDOOR` | Game-art manifest (fake, or a real extraction), map geometry (`0` off), stand-in models (`1` or `static`), map furniture (`0` off) and indoor arenas. |
| `H2_MOCK_ACTION`, `H2_MOCK_ACTORS`, `H2_MOCK_ADMIN`, `H2_MOCK_CUSTOM_MAPS`, `H2_MOCK_HOPPER`, `H2_MOCK_RULES`, `H2_MOCK_STATS_ARCHIVE` | Stances, actions and damage (`0` off); AI and vehicles in every game; every signed-up account an admin; custom-map games (`0` none); the playlist stand-in; the rules tools (`0` off); the stats archive (`0` off). |

## Family members

The family rows in the tables here cover these names.

| Family | Members |
|---|---|
| `H2_COOP_*` | `H2_COOP_MAX_PLAYERS`, `H2_COOP_JOIN_IN_PROGRESS`, `H2_COOP_LOOK_PREDICTION` (the co-op settings' env names); `H2_COOP_JIP_LIFT` and `H2_COOP_JIP_LOG` (`0` keeps retail's join-in-progress check, or drops the stage lines); `H2_COOP_JOIN_SCREEN` (`0` leaves joining to the Co-op Campaign row); `H2_COOP_LIST_UI` (`1` opens the list screen from the lobby); `H2_COOP_LATENCY` (`0` drops the latency line); `H2_COOP_AUTO_INVITE`, `H2_COOP_AUTO_ACCEPT`, `H2_COOP_AUTO_ACCEPT_DELAY` (test automation that invites or accepts the named gamertags, the accept held back by the delay in seconds; `H2_COOP_AUTO` is their common prefix); `H2_COOP_PROBE`, `H2_COOP_PROBE_MAP`, `H2_COOP_PROBE_DIFFICULTY` (the retail campaign over System Link probe); `H2_COOP_LOOK_CAPTURE`, `H2_COOP_LOOK_INPUT` (recordings the co-op look tests read) ([live-coop.md](../live/coop/live-coop.md)). |
| `H2_LIVE_*` | Player side: `H2_LIVE_SERVER` (service URL), `H2_LIVE_TOKEN` (admin token for `h2 sim` cloud runs), `H2_LIVE_DIR` (the player's Live data directory), `H2_LIVE_VISIBILITY` (the setting's env name), `H2_LIVE_NAT` and `H2_LIVE_PING_MATCHMAKING` (`1` turns on ping-based matchmaking with the given NAT type), `H2_LIVE_UPLOAD_KBPS` (upload bandwidth hint for it). Server side: `H2_LIVE_DATA` (data directory), `H2_LIVE_DB` (Postgres URL, else SQLite in the data directory), `H2_LIVE_WEB` (the built web app), `H2_LIVE_BLOBS`, `H2_LIVE_PUBLIC_BLOBS`, `H2_LIVE_PUBLIC_BLOBS_URL` (blob stores), `H2_LIVE_S3_ENDPOINT`, `H2_LIVE_S3_ACCESS_KEY_ID`, `H2_LIVE_S3_SECRET_ACCESS_KEY`, `H2_LIVE_S3_REGION` and the `H2_LIVE_S3_PUBLIC_*` twins read first by the public store, `H2_LIVE_ID`, `H2_LIVE_SERVER_KEY`, `H2_LIVE_PUBLIC_URL`, `H2_LIVE_ADMINS`, `H2_LIVE_INVITE_ONLY`, `H2_LIVE_PRIVATE`, `H2_LIVE_GAME_ART_URL`, `H2_LIVE_SCREENSHOT_CLASSIFIER_URL`; tests: `H2_LIVE_TEST_DB`. The Worker's variables are under [Live Worker settings](#live-worker-settings). |
| `H2_HOST_*` | Set by the supervisor on a host child: `H2_HOST_LEASE_JSON`, `H2_HOST_TOKEN`, `H2_HOST_LIVE_URL`, `H2_HOST_ARCHIVE`, `H2_HOST_LOBBY`, `H2_HOST_LOBBY_MACHINE_START`, `H2_HOST_PARENT_PIPE`, `H2_HOST_AGENT_TCP` (the second agent listener's TCP address), `H2_HOST_CACHE` and `H2_HOST_CACHE_MAX_BYTES` (the data cache and its cap in bytes), `H2_HOST_TICK_PHASE_NS`. Build and diagnostics: `H2_HOST_AUDIT` (the light-host audit report path), `H2_HOST_MODULE` (the light host's module list; needs the clang tier and the light host profile), `H2_HOST_COVERAGE`, `H2_HOST_PERF`. |
| `H2_DATA_*` | `H2_DATA_URL` and `H2_DATA_SHA`: the host-data bundle's signed URL and its SHA-256 (`h2 host`). |
| `H2_XNET_*` | `H2_XNET_ADDR` (the XNet bind address, `ADDR:PORT`), `H2_XNET_LOOPBACK_PEERS` (comma list of same-machine `IPv4:port` peers), `H2_XNET_LOWDELAY` (`1`: low-delay UDP sockets). |
| `H2_LOCKSTEP*` | `H2_LOCKSTEP=FILE` hashes guest RAM at the end of every tick into FILE; `H2_LOCKSTEP_TICKS=0` keeps only the present records (`h2 lockstep A B` compares two traces). |
| `H2_BOOT_*` | The headless boot names: `H2_BOOT_GFX`, `_GFX_EVERY`, `_GFX_SHADOWS` (also write the first N frames that sample shadows), `_GFX_LIGHTING_AB` (draw a retail and an E3 view of one run), `H2_BOOT_INPUT`, `_INPUT_FILE` ([BOOT.md](boot.md)). |
| `H2_PROFILE*`, `H2_TIMELINE*`, `H2_FRAME_STATS*`, `H2_SAMPLE_*` | `H2_PROFILE` (output directory), `_HZ`, `_TOP`, `_CPU`; `H2_TIMELINE` (output file), `_CATS`; `H2_FRAME_STATS`, `_CSV`, `_FROM`; `H2_SAMPLE_DIR`, `H2_SAMPLE_SECONDS` ([profiling.md](../tools/perf/profiling.md)). |
| `H2_PAD_*`, `H2_STEAM_*`, `H2_TOUCH_*`, `H2_VOICE_*` | Setting env names defined in `crates/extensions/game/src/setting_defs.rs`; `H2_PAD_SPEAKER*` and `H2_PAD_MUTE` are in [playstation-audio.md](../platform/audio/playstation-audio.md), `H2_PAD_CHECKPOINT` is a test input. |
| `H2_OBJ_CACHE*` | `H2_OBJ_CACHE` (the object directory clang's objects and the fast tier's shard objects share) and `H2_OBJ_CACHE_MAX` (its size cap). |
| `H2_CACHE_DIR` | The cache directory `h2-jobpool` keeps its pools and binary in (`scripts/jobpool`; default `~/Library/Caches/h2recomp`); its tests point it at a temporary directory ([the job pool](../dev/build-speed.md#the-job-pool)). |

## Waiting for a measurement

These switches select alternate implementations for comparison. The
third column describes the remaining checks.

| Switch | What | Waiting for |
|---|---|---|
| `H2_FLAT_RAM` | at build, the flat memory model: each guest access is one host instruction in the runtime's window, with a fixup to the helper (module feature 16; macOS and x86-64 Linux only); set it on the run too, or the image recompiles paged. At run time it also makes guest RAM aliasable from the start ([contract-thin-transfers-flat-ram.md](contract-thin-transfers-flat-ram.md), section 4.1, slice F3; [RUNTIME-CONTRACT.md](../../crates/recompiler/emit/RUNTIME-CONTRACT.md), "Flat RAM") | M4 of the contract doc |
| `H2_EMIT_FLAT_RAM`, `H2_FLAT_WRITE_WATCH` (+ `H2_FLAT_STATS_OWNER`) | at build, the opt-in span image instead (`H2_FLAT_SPAN`); with it, `H2_FLAT_RAM` at run time turns the span path and its write watch on or off for that image (RUNTIME-CONTRACT.md, "Opt-in flat RAM and first-write faults") | M0 of the contract doc |
| `H2_FLAT_STATS=1` | Records flat RAM protection statistics (`crates/runtime/runtime/src/flat/protection.rs`). | Flat RAM diagnostics |
| `host-light.tick-pacing`, `H2_HOST_TICK_PHASE_NS` | opt-in real-time light-host wake coalescing; the supervisor supplies the slot phase in nanoseconds | four-match tick p99, packet latency and paced hash parity ([host-halving.md](../live/live-server/dedicated-host/host-halving.md#halving-the-cpu)) |
| `host-light-native` | light hosts opt into native animation, collision and objects together; explicit `impl.sim.native` or leaf settings take precedence | Waterworks and Lockout hash parity and Waterworks median CPU saving ([host-halving.md](../live/live-server/dedicated-host/host-halving.md#halving-the-cpu)) |
| `impl.sim.phantom-alias` | on; the phantoms' action build runs on live RAM through `SecondExecutor::alias`, every store journaled and undone before the seat's gather returns; `-impl.sim.phantom-alias`, and any flat-RAM image, build in a copy-on-write view ([sim-phantom-build.md](../live/sim-bench/sim-phantom-build.md), lane P1; [second-executor.md](second-executor.md#the-alias-and-its-journal)) | `H2_PHANTOM_BUILD_CHECK=1` over the eight Lockout seeds with no mismatch, `h2 sim diff` on against off with `impl.sim.arena-hash`, and equal film action columns |
| `impl.sim.native_*` (the individual ports are `crates/rewrites/engine/src/sim_physics`) | native simulation ports | a sim A/B |
| `impl.sim.present` | on. A tick with no local user mapped (`[0x4e8c20] + 0xc` all unmapped: phantoms, hosts) does not call the presentation phases first person `165dc1`, HUD `1917b2` and `16f200`. With a local user they run, each on the presentation's own copy of the two shared random seeds (`engine::sim_tick::PRESENT_SEEDS`, swapped into `[0x4e7408]` around the phase and the sim's put back after), so the sim's draws do not depend on the view count; a phase whose seed words do not read runs on the sim's seeds, counted by `sim_tick::unisolated` (`sim-bridge/src/present.rs`) | `h2 sim diff` against the lifted build with and without it (equal arena hash series), `sim.ledger` phase 26, 28 and 29 calls and ns at 0, and `hash_equal_with_0_and_4_views` |
| `H2_SIGNIN_DIALOG` | the sign-in dialog window | a game run ([ui-builder.md](../extensions/game/ui-builder.md)) |
