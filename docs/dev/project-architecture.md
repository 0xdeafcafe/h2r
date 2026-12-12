# Project architecture

Status: In progress. CLI and Studio share discovery, scheduling and installation. The migration table separates landed boundaries from open work.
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
| Desktop, embedded and browser players | Window, device, filesystem and service adapters | `boot` and `web-runtime` in `crates/apps` pass ordered `game_core::GameFeatures` implementations to the shared plan. Boot's pruning profiles use the same list as the running host. |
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

### Shared import path

| Owner | Contract | Regression check |
|---|---|---|
| `cmd_import::schedule` | `run_stale` probes once per enabled part. `run_picks` always dispatches the selection. Both put the base first and deduplicate work. | Fake work covers a current store, failure isolation and progress for every kind. |
| `ark_install::discovery` | An app registry combines host and game finders. One snapshot projects picker rows and Studio cards. The picker has no reader dependencies. | Mixed folders, rejected files, resources, source order, IDs, fingerprints and changed inputs. |
| `ark_install::Import` | Probes and writes use the same converter options and selected image. `workspace::pending` and `convert` own the stamps. Finishing runs only the steps still pending. | Check interrupted work, a second run and reopening retained levels with the source removed. |

`Scan::fingerprint` uses total size and newest modification time per kind.
The snapshot keeps individual file stamps for the pre-write check. Studio
passes the selected source and the snapshot to the worker. A changed input
requires a refresh before installation.

| Fixture | Required result |
|---|---|
| Mixed editions, damaged header, resource file and unsupported PC edition | Touching one edition changes only its source metadata. Preserve unknown-file reasons, suppress resource rows, show the unsupported source and exclude it from automatic picks. Keep Studio's `slug:path` IDs and separate open and install capabilities. |
| Renamed disc, explicit disc outside the folder, multiple sources for one part | Preserve CLI path precedence and stable ordering. Pass the discovered Halo 3 image to both dry run and conversion. |
| Failed probe, interrupted conversion, absent disc | Distinguish a failed probe from a current store. Keep successful units, report unchanged failures without automatic retry and honour explicit force. Manual import reports failure. Automatic launch can use installed content. |
| Source-specific import or failed finishing step | Keep `cli::refresh_store_levels` semantics for level manifests, including partial success and the lightmaps-only exemption. Retry only pending finishing steps. Test a subsequent store open without a rescan. |

### Dependency changes

| Boundary | Code and tests |
|---|---|
| Package selection | Boot and browser install selected scripts and variants. Forge reads the shared `forge-doc` records. Check enabled and disabled lobby entries and malformed packages. |
| Store | `level-store` owns names, kinds, variants and revisions. The importer retains source mapping and writes. Compare qualified and bare names, lookup order and mixed-level revisions. |
| Host bundle | Desktop `cmd-host` stages Firefight kits. `host-data` accepts a builder and reads staged files by path. Compare the package ID and bytes and refuse missing builders. |
| Game registration | Native boot, browser and pruning profiles supply game features at the same positions in the plan. The shared HaloScript hook lives in `game`. |
| Authoring | `campaign-cards` compiles package cards. Boot provides the picture callback. `tag-writers` supplies common sound, locale and sky writers for tools and importers. |
| Rendering | `frame-scene` owns flare and decorator records, vertex classification and transparent sorting. Renderer-only builds omit `scene-extract/frame-step`. |
| Collision | `sim-collision` owns decoded shapes and queries. `sim-collision-bridge` owns the ABI, guest memory and Havok adapters used from several hosts. Compare whole buffers after hits, misses and declined queries. |

### Path to zero exceptions

A step closes when its last normal or build dependency disappears, the
corresponding exception is deleted, and the focused checks pass. Keep
the allowed domain directions and guest-memory restrictions in place.
Moving an import behind a re-export or a default feature can leave the
same build dependency.

| Remaining after step | Dependency to remove | Change and proof |
|---:|---|---|
| 22 | `content`, `emit` → `timeline` | The remaining calls use `host_clock` for file times and compile timings. Pass time into the resolver's file-touch operation and keep timing in the compiler host. Preserve the browser clock and the no-clock startup case. Test stale eviction, unchanged receipts and wasm builds. |
| 20 | `level-light`, `native-render` → `logging` | Separate event production and once-per-site suppression from subscriber, file and ring setup. Have the runtime consume the typed events. Check duplicate suppression, named gaps, panic-on-gap tests and the existing agent log. |
| 18 | `sim-core`, `sim-anim` → `simd` | Share the integer SSE model in a dependency-free arithmetic crate. Keep the generated C interface and hardware comparisons with the recompiler. Compare signed zero, denormals, NaNs, rounding and exception bits in both consumers. |
| 17 | `sim-core` → `x87` | Separate integer ext80 operations and safe state transitions from exported C shims. Check `det::x87_neg_quotient_under` and `det/guest87.rs` against the ABI oracle, including flags and control words. |
| 16 | `sim-script` → `sim-world` | Move the section contract (`Store`, `kind`, `RestoreError`) used by `table.rs` into the shared simulation types. Keep the world for integration tests. Check identical saves and refusal of malformed sections. |
| 14 | `game`, `game-core` → `perf` | Boot supplies the sampler behind the existing feature. Route `sampling.rs`, `presents.rs` and `agent_methods.rs` through that service. Check start, read, stop and unavailable responses with profiling on and off. |
| 12 | `game-render` → `hud-edit`, `blockout-build` | Share bitmap, font and sprite reads below the editor. Give `instance_draw.rs` resolved starter material records. Compare HUD glyphs, crop bounds and starter surfaces before and after an editor preview. |
| 11 | `workspace` → `game-core` | Campaign cards are separate. Supply the remaining screen samples, font transforms, preview overrides and limits from the app. Move screen, settings and skin compilation together. Check package bytes, rejected inputs and a warm kit cache. |
| 10 | `workspace` → `h1-convert` | Move the shared globals, vitality, HUD and camera writers into format code. Pass the stage's keep list from its caller. Compare levels with different sandbox and presentation choices and a package override on the served map. |
| 8 | `firefight-kit` → `h1-campaign`, `h1-convert` | Pass decoded scenario, AI, script and structure data from game adapters to the builder. Compare the desktop and host package IDs, bytes and missing-input refusals. |
| 4 | `content-kit` → `h1-assets`, `h1-map`, `h1-objects`, `h1-convert` | Let the app compose a source adapter that reads source tags and builds model, bitmap and object records. Keep package assembly in the tool. Compare a staged level, missing references and the second unchanged build. |
| 3 | `native-render` → `scene-extract` | Move the remaining layout, layer, HUD, fog and particle reads into extraction. Feed the renderer owned records. Check the standalone dependency graph, frame equivalence and that another view cannot tick the world. |
| 0 | `game-render` → `h1-render`, `h3-render`, `h3-tags` | Apps register material, object, probe, atmosphere and water providers. Resolve stored shader roots before drawing. Compare world and first-person captures on each source and a mixed level. Require exactly one owner per batch. |

Run both crate graph checks at every step. Check the headless CLI and
standalone renderer separately to avoid feature unification. At zero,
remove the final exception table and verify the checker accepts an empty
list and still rejects a forbidden edge in a disposable fixture.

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
| **Code** | [Studio's worker](../../crates/apps/studio/src/app/content_sources.rs), [Ark](../../crates/apps/ark-install/src/lib.rs) and [folder facts](../../crates/tools/level-sources/src/facts.rs) share the snapshot and its per-file metadata. |
| **Code** | [Conversion stamps](../../crates/tools/workspace/src/convert.rs), [retail settlement](../../crates/tools/workspace/src/level.rs) and [package installation](../../crates/tools/workspace/src/serve.rs) define the persistence and ownership boundaries. |
| **Design** | Remaining dependency cuts and native replacements require the comparisons listed above. |

## Not verified

- Which existing movement and vehicle steps can share parameters alone. Compare traces for each Gameplay selection, including a foreign bound body, before retiring a step.
- Whether every rules override is known before level assembly. Trace lobby, script and first dispatch together.
- Whether a mixed build applies every package edit expected by a retail build. Compare served tag bytes and refusal lists with the same authored change.

## Related

[Import](../apps/cli/import.md), [asset store](../tools/workspace/asset-store.md),
[simulation and rendering](../engine/sim-bridge/sim-render-split.md),
[dedicated host](../live/live-server/dedicated-host/dedicated-host.md),
[build and test](build-speed.md).
