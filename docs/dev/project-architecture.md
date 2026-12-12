# Project architecture

Status: Design. The migration starts with the import scheduler. Each later step removes a specific dependency or a proven guest implementation.
Code: [domains](../../scripts/crate-domains.toml), [import](../../crates/apps/cli/src/import_cmd.rs), [level assembly](../../crates/tools/workspace/src/level_sandbox.rs), [game plan](../../crates/extensions/game/src/plan.rs), [boot profiles](../../crates/apps/boot/src/registration/profiles.rs).
Tests: `crates/apps/studio/src/app/level_catalog_tests.rs`, `crates/apps/cmd-import/src/tests.rs`, `import_cmd::tests`, `workspace::convert_tests`, `boot::registration::tests`.
Switch: none.

```text
Owned discs and maps → discover → import → local tag store ┐
Studio projects and installed packages ────────────────────┴→ assemble → VFS
                                                                        │
Owned Halo 2 executable → recompiler → runtime ──────────────────────────┤
                                                                        ↓
                                                        boot and hook plan
                                                                        ↓
                                          native simulation ↔ game state
                                                                   ↓
                                    scene extraction → FrameScene → renderer
                                                                      ↓
                                                 player, Studio World, VR
```

Halo 2 supplies the tag model and systems for every game. Imports keep the
source look. A dedicated host runs the same simulation without presenting
frames, and an editor at rest presents frames without advancing the simulation.

## How it works

| Boundary | Owner | Output and lifetime |
|---|---|---|
| Discover | `level-sources` and the finders the app registers | One read-only folder snapshot per refresh. An edition, path and level list describe what is present. Install state comes from the data root. |
| Import | `cmd_dev::store_prepare` for the Halo 2 base, game converters through `workspace::Converter` for other sources | Local tags, raw resources and level records. A unit stamp records completion or the reason it failed. A retained import works with the source removed. |
| Finish | The installer, using `game_core::finish_stamp` | Store key index, navigation meshes and ported variants. Stamp successful steps independently. Boot reads the index without walking the store. |
| Select | `content::package::{Manifest, Lock, Set}`, `workspace::GameSet` | Ordered baked and installed packages, identities and refusals. Use the same loader for loose development content and release content. |
| Assemble | `workspace::level` and `workspace::level_sandbox` | Retail bytes or a level image and its dependencies. `boot::store_status` mounts the result through `vfs::level_map::LevelServe`. Studio opens store levels through `level_map_bytes`. |
| Run | `boot`, `game::plan`, `hooks::Registry` | A checked plan for the selected services, a world per session and frame data per view. |

[`sim-bridge::tick`](../../crates/engine/sim-bridge/src/tick.rs) owns the
guest entry. `engine::sim_tick::run` orders the simulation phases. Keep
rules, lockstep and recording observers in their hook order around it.
Extraction reads the resulting world, with separate render scratch and
random state so a second view cannot advance gameplay.

Keep the domains and dependency checks in [crate structure](crate-structure.md).
Split a crate when moving a caller or a type removes an unwanted dependency
or isolates a build target. Keep a module when its callers and dependencies
stay together.

### Import another game

| Input | Conversion and destination |
|---|---|
| Source maps, geometry, placements, scripts and sounds | Read the owner's files in `crates/games/<game>-<role>`. Convert into Halo 2 scenario, model, script and sound data. Resolve references against the extracted base and the imported level. Report missing required tags with their source and role. |
| Materials, shaders and bitmaps | Preserve the source bindings, parameters and textures. A `native_render::family::ShaderFamily` claims batches by material. The shared renderer owns visibility, pass order, targets and presentation. |
| Gameplay, HUD and effects | Reference a suitable Halo 2 tag directly, including active camouflage and overshield templates. Where values differ, write the Halo 2 tag type and units. Both imports use the Halo 2 lens flare system. |
| Water | The explicit system exception. Keep Halo 3 water through `h3_render::water`, the level water pack and `native_render::water::gpu::Water`. Its inputs and shading can differ within the same frame. |

Follow [multi-game](multi-game.md) and list each game crate under `[games]`.
Keep source names and mappings in that game's crates. Where conversion alone
cannot express a capability, the subsystem defines a typed trait and registry.
Apps register implementations explicitly at build time or startup.

| Keep from [cross-game data](cross-game-data.md) | Apply it to one simulation |
|---|---|
| Facets are views of Halo 2 tags. A home says where a value fits. | Keep sandbox and Gameplay words as user choices. Resolve them to data and shared operations. A source name never selects a second tick loop. |
| `facets.yaml`, `SandboxSource::fill`, `ImageEntry::homes` | Resolve portable values at level build by own value, role, alias and declared kind donor. Respect explicit absence. Copy only eligible values and links, leaving presentation and the stored original intact. Report a required gap through `h2 sandbox explain` and refuse that mix. |
| Body-bound values and `native` Gameplay | Keep the body's own data for native play. For a foreign bound facet use the object's Halo 2 fields. Never transplant a donor skeleton or seat layout. |
| Model-specific steps | Keep existing `h1-sim` and `h3-sim` steps until the shared operation reproduces the selected behaviour. Adding a source adds data. A missing behaviour extends the shared operation once. |
| Extension fields | Read existing areas in place. Use the fill area for donor values that lack a suitable field. Promote a shared meaning when another source needs it. |

Resolve a rules override that affects the mix before computing the level
identity. Keep the existing `movement::rules_override` route until the caller
can supply that choice in time. A changed choice requires a fresh resolution
before peers start. A tag's source remains useful for inspection and shading.

### Build a level on demand

| Path | Identity and cache behaviour |
|---|---|
| Retail in its own sandbox | Keep `level::assemble` and its unmodified map path. Settle applicable packages, report overrides and reject conflicting packages with their dependants. Only accepted packages enter the settled identity. |
| Imported or mixed | Keep `level_sandbox::built_inputs` and `built_id`. They cover the scenario, mix, rows, relevant store revisions, extract and builder versions, and ordered package IDs. A hit needs the image and its matching `.entry` with formats and homes. |
| Disc or file mount | Keep `workspace::PackageRewrite` for files the VFS serves directly. Give each map one owner for applying its changes. A store image must never receive the same edits twice. |

`built_id` takes the package list while `build_file` takes the resolved
sandboxes. This conservative key can cost a rebuild on an unrelated package
change. Before narrowing it, check the actual served field and the refusals
for a package edit on both paths. A changed ID alone cannot prove the edit
reached the map.

## Interfaces

### Add an expansion or an extension

| Change | Author or implement here | Consumer and check |
|---|---|---|
| Map or patch | Studio project and `workspace` builders. A `map` item builds a map package with its own base and layers. | Open, preview, install, disable and reopen. Check the base hash, the changed field and the restored original. |
| Mode | `.rules` script, `rules` and `variant` items. Scenarios exercise the script. | `game-rules` runs the script on client and host. Check the start gate, score and end condition on the same inputs. |
| Campaign | `campaign.toml`, level records, scenario scripts and pictures. Keep campaign manifests distinct from `package.toml`. | `content::campaign_list::check` validates IDs and order. Test selection, progression and resume with an existing profile. |
| Forge | `forge-doc` and a `map-variant` item carry edits. `game-forge` owns live editing. | Check the saved variant in the lobby, during play and in a film. |
| VR | Grip and tuning documents supply data. `game-vr` supplies pose, controls and eye views. | Render both eyes from the same tick. Compare the simulation digest with presentation disabled for identical gameplay inputs. |
| Theater | `film` owns the recording format. `game-theater` owns playback and controls. | Restore the recorded content and hook profile, seek and replay. Keep referenced images available. Refuse mismatched inputs with a reason. |

An expansion ships authored files, references and patches through the
[package rules](../tools/workspace/asset-store-packages.md). An extension
adds a compiled capability consumed by those files or by a host. Keep
feature ordering in `hooks` and calls from core to leaves in `mode_hooks`
and `forge_view`. This requires a binary release for a new capability and
keeps executable plugins out of the package format.

### Compose a host

| Entry | Owns | Shares |
|---|---|---|
| CLI | Arguments, source selection, progress, failure policy and command dispatch | `h2 import`, automatic preparation for `play`, `run` and `serve`, and Studio use the same install work. Keep source-specific options and dry runs. |
| Studio | Documents, undo, selection, overlays and preview requests | World displays the [game picture](../apps/studio/game-view.md). Keep editing at rest and mount simulation for play. Check `game.status`, `game.snapshot` and `render.picture` through the agent APIs. Respect the edit lease on connected games. |
| Desktop, embedded and browser players | Window, device, filesystem and service adapters | Native boot and `web_runtime::services` use the common registration order with each host's supported features. Keep browser services at the application boundary. |
| Live | `live-proto`, local `live-server` and hosted `live-worker` coordinate identity, admission and leases | Compare required content and rules identities before play. Keep local and hosted refusals consistent. Keep owned assets out of public packages and service messages. |
| Dedicated host | `cmd-host` supervises a playerless game per lease. Desktop `h2 host bundle` prepares private data. | Load the same rules, map and simulation with the light profile. `host-data` packages prepared inputs. The running host needs neither the editor nor a GPU build of the player. |

### Replace a guest subsystem

| Step | Owner and required output |
|---|---|
| Choose the cut | Use [`h2 graph`](../apps/cli/graph.md) on the owned Halo 2 executable. Grade libraries, inspect `cut`, `boundary` and `brief`. List callers, indirect targets, shared state, writes and callouts for a cohesive cluster. Leave unrelated code lifted. |
| Define the boundary | `guest-layout` owns named points and typed layouts. Record each entry's address, calling convention, live registers, memory read and written, return state and snapshot obligations in the subsystem spec. |
| Write the replacement | Use [`h2 port plumb`](../apps/cli/port.md) for mechanical calls, fields and registration. Review unresolved sites. Write the logic as ordinary Rust. `sim-bridge` owns ABI reads and write-back. `scene-extract` and `render-bridge` deliver typed frame inputs to `native-render`. |
| Prove ownership | Capture native ticks with `sim.parity.capture` on the clang tier and replay against the lifted reference in [sim_parity.rs](../../crates/engine/engine/tests/sim_parity.rs). Check save/restore separately. Compare fixed camera frames and verify that draw frequency leaves tick state unchanged. Record uncovered paths as named gaps. |
| Remove the body | Check the real boot and `registration::profiles` plans together. [Lift pruning](../recompiler/emit/lift-pruning.md) keeps any entry still needed by a playing, film or host profile and honours declared callouts. Delete a replacement's lifted body only after parity and that reachability check. |

Start with the [candidate audit](../engine/sim-bridge/notes/2026-12-12-lift-removal.md).
It identifies small groups with differential fixtures and records callers
that still need the original code.

The recompiler lifts the remaining executable code. `recomp` builds and
loads the module. The runtime owns guest memory, scheduling and snapshots.

Keep a single writer for each state transition. A missing case in a native
owner reports its site once and uses the subsystem's defined failure result.
Keep the lifted reference in a separate build for comparison.

## Migration

### Pilot the import path

| Cut | Change and output | Acceptance and rollback |
|---|---|---|
| Share scheduling | Move `Part`, `Work`, `Report` and `run_stale` from `cli::import_cmd` to `cmd-import`. Leave `Real`, paths and converter calls in the app. Preserve the distinction between explicit picks and stale-only work. | Move the fake-work tests. Assert base first, deduplication, disabled parts skipped, progress per pick, no work when current and continued independent work after failure. Revert the module move alone. |
| Share discovery | Compose `level_sources::host_registry`, `h1_store::finder` and `h3_map::finder` in `ark-install`. Project picker rows and level cards from one snapshot. Remove both classifiers and the normal `cmd-import → xiso, xbe, map, h1-map` edges. | Run `the_finders_agree_with_the_installers_scan` before deleting the duplicate. Keep independent fixture expectations for order, source IDs, diagnostics and fingerprints. Revert the adapter and classifier deletion together. |
| Share execution | Implement `Work` in `ark-install`. Unify the probes in `Ark::at` and `Real`, the walks in `package_prepare` and `ark_install::prepare`, and finishing. Keep `workspace::pending` and `convert` in charge of unit stamps. | Run CLI and Studio against identical fixture roots. Compare dry runs, imported units, progress and the next empty run. Revert both front ends together. Stamps and store files keep their formats. |

`MapDir` totals cover the whole folder. `Scan::fingerprint` uses size and
newest modification time per kind. Carry paths, per-file metadata and read
failures through `Facts`. Group claims by path and kind, keeping ignored
resources separate from rejections.

Keep `Kind` as the installer policy for each slug. Parse arguments once,
then pass the snapshot to `cmd_import::run` and the installer. Studio's
worker can reuse it for `Ark` and Open level. Recheck the selected input
before writing if the folder changes while the picker is open.

| Fixture | Required result |
|---|---|
| Mixed editions, damaged header, resource file and unsupported PC edition | Touching one edition changes only its source metadata. Preserve unknown-file reasons, suppress resource rows, show the unsupported source and exclude it from automatic picks. Keep Studio's `slug:path` IDs and separate open and install capabilities. |
| Renamed disc, explicit disc outside the folder, multiple sources for one part | Preserve CLI path precedence and stable ordering. Pass the discovered Halo 3 image to both dry run and conversion. `ark_install::prepare::walk` supplies `iso: None` where the CLI passes its selection. |
| Failed probe, interrupted conversion, absent disc | Distinguish a failed probe from a current store. Keep successful units, report unchanged failures without automatic retry and honour explicit force. Manual import reports failure. Automatic launch can use installed content. |
| Source-specific import or failed finishing step | Keep `cli::refresh_store_levels` semantics for level manifests, including partial success and the lightmaps-only exemption. Retry only pending finishing steps. Test a subsequent store open without a rescan. |

### Cut dependencies in working slices

| Owner and output | Edge to remove | Acceptance before removal |
|---|---|---|
| Boot and browser pass `workspace::script_registry` and `map_variants` to the game before first use. Keep `Packaged::read` and installation together in Forge. | `workspace → forge` | Compare enabled and disabled lobby lists, the `<package>.<stem>` handle and malformed-item diagnostics. Check the browser's baked set with its own feature choices. |
| UI owners extract screen, settings and skin compilation into guest-free code. Apps supply campaign cards, font transforms, preview paths, limits and observers to `kits`, `onto` and `serve`. | `workspace → game-core` (aliased as `game`) | Compare built tags and kit bytes, preview overrides and the campaign size refusal. A screen-only move leaves this edge live. |
| Store owners expose level keys, kinds, variants and revisions as plain format records. Keep source path mappings in game crates. | `game-core → h1-store`, `workspace → h1-store` | Open existing qualified and bare level names. Compare index rows, offered sandboxes, image IDs and revision changes. |
| Move common sound, locale and globals writers to host format modules. Apps supply game-specific staging through a `content-kit` trait implemented in game crates. | Remaining `workspace → h1-*`, `content-kit → h1-*`, `firefight-kit → h1-*` | Compare mixed HUD and globals, sound references, campaign and multiplayer images, and a staged kit. Check for cycles before moving each implementation. |
| App owners pass ordered game contributions at the existing core, HUD and late registration sites. Move browser composition to `apps` before it needs game crates. Remove the façade re-export. | `game → h1-runtime` | Compare ordered hook chains, snapshot policy and pruning sets for boot, plan fixtures and browser features. Run the browser plan tests and a campaign save/restore. |
| Render owners move camera reads and layer walks to extraction, plain draw records to `frame-scene`, and object and layer preparation behind the material family boundary. | `native-render → scene-extract` and `game-render → h1-render, h3-render, h3-tags` | Compare world, object, first-person, flare and water frames on retail and imported content. Verify a mixed scene claims each batch once. |
| Simulation owners move collision ABI adapters and guest writes behind `sim-bridge`. Leave decoded shapes, queries and result types in `sim-collision`. | `sim-collision → runtime, guest-layout, sim-havok` | Compare hit records and guest writes on hit, miss and declined queries. Exercise the `runtime-glue` path as well as the pure kernels. |
| Host tooling supplies built Firefight kit bytes and refusal records to the bundle writer. | `host-data → firefight-kit` | Compare bundle index and contents. Start a lease from the bundle with the desktop feature off and check missing-kit refusal. |

Land each edge with its last caller, tests and deleted exception in
`scripts/crate-domains.toml`. Revert that slice as a unit if the check fails.
For a native cut restore the prior plan and matching image together. Keep
rollback in source control, without a permanent second execution path.

## Rules and limits

| Concern | Gate |
|---|---|
| Build scope | Keep desktop installers behind the CLI's desktop feature. Check the host with `cargo check -p cli --no-default-features --features host`. Inspect normal and build dependencies for new editor, converter or GPU paths. |
| Verification | Run `python3 scripts/crate-graph.py layers --check` and `python3 scripts/crate-graph.py game-split --check`. Refresh generated crate and Buck metadata for manifest changes. Check touched crates with tests enabled, then run focused `cargo xtask test` suites, including the feature that exercises each bridge. |
| Build reuse | Keep tag definitions and baked package inputs at the app boundary. A loose package edit should exercise the builder without relinking the engine. Reuse the clang image and object cache for unchanged guest inputs. Recheck the image receipt when hook entries change. |
| Storage | Preserve store paths, stamps, package locks, campaign IDs and film references. Reuse raw extents by hash. Publish the extent table last. Test a stopped write and a missing entry. Trim derived images while protecting active and film-pinned IDs. |
| Invalidation | A code move changes no converter version. For a real output change invalidate the smallest affected unit or derived image, rebuilding on demand. Test a warm start with no conversion and an unrelated level still hot. Avoid a store-wide recook. |

## Evidence

| Label | Basis |
|---|---|
| **Code** | [Studio's worker](../../crates/apps/studio/src/app/content_sources.rs), [Ark](../../crates/apps/ark-install/src/lib.rs) and [folder facts](../../crates/tools/level-sources/src/facts.rs) show the separate scans and metadata available to each. |
| **Code** | [Conversion stamps](../../crates/tools/workspace/src/convert.rs), [retail settlement](../../crates/tools/workspace/src/level.rs) and [package installation](../../crates/tools/workspace/src/serve.rs) define the persistence and ownership boundaries. |
| **Design** | The target owners, shared operations, migration cuts and acceptance criteria are proposed. |

## Not verified

- Which existing movement and vehicle steps can share parameters alone. Compare traces for each Gameplay selection, including a foreign bound body, before retiring a step.
- Whether every rules override is known before level assembly. Trace lobby, script and first dispatch together.
- Whether a mixed build applies every package edit expected by a retail build. Compare served tag bytes and refusal lists with the same authored change.

## Related

[Import](../apps/cli/import.md), [asset store](../tools/workspace/asset-store.md),
[simulation and rendering](../engine/sim-bridge/sim-render-split.md),
[dedicated host](../live/live-server/dedicated-host/dedicated-host.md),
[build and test](build-speed.md).
