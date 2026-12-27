# Crate structure: domains, and the windows that move to them

Status: Built. The workspace uses domain directories and checks their dependencies.
Code: [crate-domains.toml](../../scripts/crate-domains.toml), [crate_graph.rs](../../crates/tools/xtask/src/crate_graph.rs), [workspace manifest](../../Cargo.toml).
Switch: none.

A Cargo package's directory, `crates/<domain>/<crate>`, defines its domain.
Cargo discovers the manifests through one workspace glob per domain.
The generated [crate table](../ARCHITECTURE.md#crates)
lists the packages that exist. The domain rules can also reserve names
for designs, so the rules file alone is not a package inventory.

## The domains

| Domain | Owns |
|---|---|
| `formats` | Disc, tag and file formats, including settings, variants and Forge documents |
| `recompiler` | XBE analysis, x86 lifting, IR, the C and Cranelift backends and CPU oracles |
| `runtime` | CPU state, guest memory, scheduling, filesystems, snapshots and image build/load |
| `platform` | Host implementations of Xbox platform services, including graphics, audio and input |
| `hooking` | Hook plans, guest layout and entry points, and implementation switches |
| `engine` | Native simulation and rendering subsystems and their guest bridges |
| `live` | Live service and client, co-op transport, bots, film containers, telemetry and cloud saves |
| `extensions` | In-game features including menus, bot glue, Theater, and the agent API |
| `tools` | Offline editors and converters, Forge materialisation, profiling and workspace checks |
| `games` | Every crate for one game other than Halo 2, named `<game>-<role>`, behind the engine's seams; no engine domain uses it ([multi-game.md](multi-game.md)) |
| `apps` | The game composition root, player shell, command line, editor and embedded hosts |

### What each domain may use

A package may depend on its own domain and the domains in the `uses`
list in `scripts/crate-domains.toml`. The check applies to normal and
build dependencies. Tests can use dev-dependencies from other domains.

Engine crates and `h2-game` cannot reach the `extensions` domain, even
indirectly through an allowed edge or exception. The core supplies the
retail default for each generic policy. Applications select replacements.
The boundary follows manifest domains. Code still inside engine crates
such as `level-geo` remains visible until its callers migrate.

The `guest_free` lists impose a tighter boundary: a guest-free crate
may use `formats`, `platform` and other guest-free crates in any domain.
For example, `frame-scene` and `native-render` consume typed frame data,
and `background` and `timeline` are guest-free runtime utilities. The
runtime and hook dependencies sit in `render-bridge`; `scene-extract`,
which reads guest offsets, is not guest-free. The types `d3d` and
`frame-scene` share sit below both in `crates/platform/frame-types`.

`level-light` is the guest-free home of level lighting, so Studio loads it
without the game's process: the lightmap bundle pick and state hash
(`relight`, `lightmap_state`), the sky and material look packages, the
rebake's state machine (`rebake_job::Job`), the rebuild at launch's plan and progress (`auto_rebake`), Dynamic's own-bake decision
(`dynamic_prep`) and the map's sky tags put in force (`sky_tag_store::install`).
`game-render` and `game-core` keep the guest side (the loaded-BSP record, the
bake's child process, the tag index) and wrap it at the old paths.
`level-frame` is the spike of Studio's own level frame: a `FrameScene` and
its `FrameOp`s made from a map document's typed data (layers a host
gives, each as one stage at its slot) and drawn by `native_render::Renderer`,
so the game's passes run in the game's order with no game
(docs/engine/native-render/notes/2026-12-07-level-frame-spike.md).
Tools may depend on it; it depends on no tool (its tests use `scenario-edit` as a dev-dependency).
The rules file lists each dependency exception and the condition for
removing it.

### `scenario-core` and `scenario-edit`

`scenario-core` is a scenario as data: blocks, edits, saving, geometry,
collision, pathfinding and art, with no renderer below it. `scenario-edit`
is the session, packages, recipes and the native viewport on top, and
re-exports `scenario-core` at its own paths. Cargo builds one feature set
per crate, so while `cli` or Studio turns on `scenario-edit/native-preview`
every crate that depends on `scenario-edit` is rebuilt by a `native-render`
edit, whatever features it asks for. A crate that needs no session takes
`scenario-core`.

### The check

```sh
cargo xtask crate-graph layers
cargo xtask crate-graph layers --check
```

The check reads manifests through `crates/tools/xtask/src/manifests.rs`. It reports an
unclaimed package, a package in the wrong directory, a refused
dependency or an unused exception.

### The `game` split

```sh
cargo xtask crate-graph game-split
cargo xtask crate-graph game-split --check
```

`game-split` reads the top-level modules of every
`crates/extensions/game*/src` and `crates/games/h1-runtime/src`, and the `crate::` and `super::` references
between them. A table keyed by module name assigns each module to its
target crate (core, render, vr, h1, rules, superbounce, forge, theater or
top), so it gives the same answer before and after a module moves into a
new crate. Core uses no leaf, a leaf uses core and, among leaves, only
`h1`→`render`, `vr`→`render`, `forge`→`rules`, `theater`→`rules` and `theater`→`forge`;
the top crate uses anything.

Each leaf reads the core through a private `use game_core::*;`. The `game`
façade re-exports the extension leaves. The native and browser hosts take
`h1-runtime` directly and pass its `Halo1` implementation of
`game_core::GameFeatures` to the shared plan.

| Crate | Holds |
|---|---|
| `game-vr` | the headset: head pose and eye stream, hand aim, grip and interact hooks, VR capture, the `vr.cull_snapshot` method (`vr_cull_snapshot`); it reads `game-render`'s frame capture |
| `game-render` | the render glue (`render_glue`, `scene_glue`, the `native_*` and `render_*` modules), HUD and overlay draws, the loading screen, relighting's glue (the pure parts are `level-light`), the lightmap state record, the rebake beside the game (`rebake_job`), the rebuild at launch (`auto_rebake`) and the Dynamic bake it starts (`dynamic_prep`), the live instances' draws, the VR grip, VR tuning and sky clouds packages, the flare store, the cinematic pass and reflection tint seam (`cinematic_pass`), the debug views and the live-cube seam (`live_cubes`), and the `render.*` agent methods (`render_agent`, `render_gpu_profile`, `agent_spawn_view`, `agent_flycam`, `render_core_methods`) |
| `level-objects` | the placed objects', the sky model's, the decals' and the live ground's load, plans and stages with no game crate below them; `game-render` runs them over the guest's records and hands them the game's answers as `Seams`, Studio's hosts and `level-view` run them over a document |
| `h1-runtime` (in `crates/games`, listed in `SPLIT_HOMES`) | Halo 1: command atoms, conversations, flags, glow, lightning, particle physics, recordings, squads, HUD text, the script builtins, `h1_cinematics` (it fills `game-render`'s `cinematic_pass` seam), the projectile curves and the scope zoom; it reads `game-core` and `game-render` through private globs |
| `level-mist` | the mists of a level's fog document as `native-render` draws them; `game-render`, Studio and `level-view` use it, with no game crate below it |
| `game-superbounce` | the Superbounce mode, the Pogo Stick, the practice bot and teabag |
| `game-rules` | the rules script runtime, the Firefight host, `actor_net` and `objective_hud`; `game` takes it behind its `rules` feature |
| `game-forge` | the `forge_*` modules and `monitor_model`; it reads `game-rules` through a second private glob |
| `game-theater` | `theater` and `theater_ui`, which read `game-rules` and `game-forge` |

The command lists each leaf in `SPLIT_HOMES` (`crates/tools/xtask/src/crate_graph.rs`). The `game-split --check` command
refuses a module declared in another crate's `lib.rs`.

Each refused reference belongs to one open break (B1 to B18 in
`SPLIT_BREAKS` in the command), and the report counts the module edges per
break. `--check` exits 1 on a refused reference that no break explains, and
on an allowlisted edge that is gone: a landed break loses its entry.

Core reaches the modes through two tables their installs fill, both put in
by `registration::register_mode_hooks`: `crates/extensions/game-core/src/mode_hooks.rs`
holds what core calls on Firefight, the Superbounce mode and its verifier,
the Forge's staged nav and the rules runtime (its census, install state,
local script blobs, the bounce feed, map tags and scores; the compiled-in
scripts and the start gate's layouts are core's, `rules_builtins.rs` and
`rules_gate.rs`) and the Films opener the Theater rows hold (a hook not put in is a `logging::gap!` and the
call does nothing); `forge_view.rs` holds whether the local player flies
the Forge monitor, the monitor's HUD user, the bodies a film's monitor
records give, the Block-out pieces the markers' source draws and, under `gpu`, what the native HUD and object stages read of
the Forge (the HUD biped, the parked biped, the profile page's monitor
picture, a block-out's dev twin and the placement ghost); none put in means
no Forge or no film.

`world_read.rs` holds the world reads the models and Theater's host view
share with the render glue (`Raw`, `ReadMemory`, `decode_image`,
`active_bsp_index`) and `preview_targets.rs` the frame stage push the model
previews use (`push`, `encoded`); `native_world_glue` and
`native_targets_glue` re-export them.

`feature_ids.rs` holds the ids of the features others order their hooks
around (`h1-hud-text`, `forge`, `pogo`); the owners' `FEATURE` consts are
defined from them. `png_out.rs` holds `encode_png` (`render_glue` re-exports
it) and `weapon_origin.rs` the weapon and eye origins (`h1_hud_text::weapon`
re-exports it as `origin`). `frame_sink.rs` is where the render glue reads a
frame's readback and the presents begin a capture check: the frame writer
puts itself in at `registration::register_frame_sink`, and with none in there
is no consumer.

### The `cli` split

The `h2` bin keeps the commands that need `boot` or the game and dispatches
the rest to six command crates beside it, none of which depends on `boot` or
`game`. Each names the lower ones and `cli-common` through private globs, so
`crate::default_disc` and `crate::live_cmd` resolve as they did in the bin;
`main.rs` names a module it dispatches to with `use cmd_live::live_cmd;`.

```text
cli (bin: play, boot, sim, graph, completion, …) ──► boot ──► game
 │
 ├► cmd-dev ─► cmd-drive ─► cmd-live ─► cmd-h1 ─► cmd
 └► cmd-host ────────────────────────────────────► cmd
```

| Crate | Holds |
|---|---|
| `cmd` | bitmap export, play sessions, the tunnel, the web build, the Live account store |
| `cmd-h1` | `h2 h1` and the Halo 1 import |
| `cmd-host` | the dedicated-host supervisor and the server's map |
| `cmd-live` | `h2 live`, the Map Pack, lighting and forge looks |
| `cmd-drive` | the bots and co-op drives, tests and verdicts, `follow`, `watch` |
| `cmd-dev` | `h2 agent`, emit output, films, lockstep, memory, movies, parity, the store |

The game reaches a command crate only through what the bin hands it: the
Map Pack bases `live_mod_capture` installs over are `MAP_BASES`, filled in
`main`. Tests that read what an import installed (`h1_import_tests.rs`)
take `boot` as a dev-dependency. `build.rs` reads every command crate's
usage tables for shell completion.

### W3. The Halo 1 merge

`crates/games/h1-map` reads Halo 1 maps. `crates/games/h1-assets`,
`crates/games/h1-objects`, `crates/games/h1-convert` and
`crates/games/h1-campaign` handle conversion. `crates/games/h1-contract`
names the markers and script slots the converters and the game's
`crates/games/h1-runtime` hooks both read.

### S2. `guest-layout` takes `engine`'s guest boundary and points

`crates/hooking/guest-layout` owns the guest's typed layouts and hook
points, the async entries, the override adapters and their runtime
registration, the locale table and the point shapes. `hooks` depends on
it, not on `engine`. `crates/engine/engine` re-exports the paths its
callers use.

### S3. `hooks` gives away what is not the hook engine

`crates/hooking/hooks` builds and installs hook plans and reads
implementation switches. The render and simulation bridges are
`crates/engine/render-bridge` and `crates/engine/sim-bridge`.

### S4. `recomp` out of `boot`

`crates/runtime/recomp` builds, selects and loads game modules.
`crates/apps/boot` supplies the services those modules run against, and
registers the retail image's hooked interior sites with the builder
(`boot::register_image_entries`), so `recomp` names no hook point.

### S5. `boot` keeps the root

The host composition is in `crates/apps/boot/src/lib.rs`. The feature
registration is in `crates/extensions/game/src/registration.rs`, beside
the features it adds, so the browser's runtime builds the same plan from
the same functions (`game::plan`, [web-runtime.md](../apps/web-runtime/web-runtime.md),
"The feature plan"); boot re-exports it as `boot::registration` with its
checks against the lift (`crates/apps/boot/src/registration/`). In-game
extensions and their UI helpers live in `crates/extensions/game`. Command
implementations live with the `h2` binary in `crates/apps/cli`.

### Following a screen callback

| Responsibility | Start here |
|---|---|
| Read the desktop command | `crates/apps/cli/src/main.rs` |
| Select the profile and install callbacks | `crates/apps/boot/src/lib.rs`, in `run` and `native_callbacks` |
| Find the screen and its entry points | `crates/engine/screen-bridge/src/lib.rs`, in `FAMILIES` |
| Follow a handler and its fixtures | `screen-bridge/src/pause.rs` and `screen-bridge/src/pause/tests.rs` |
| Find Havok callbacks | `crates/engine/physics-bridge/src/lib.rs`, in `FAMILIES` |
| Compare guest and Rust results | `crates/runtime/callback-tests/src/lib.rs` |
| Check guest stack and flag semantics | `crates/runtime/guest-callback/src/lib.rs` |

Each screen or physics family lists its entries and the targets it keeps callable.
Boot passes the selected addresses, a byte reader and a dispatch table to
`Family::install`. The screen package has no dependency on boot, the
renderer or the simulation.

Run `scripts/agent-build cargo xtask test --disc -p screen-bridge -p physics-bridge` to compare
the handlers with the original code. The boot registration tests check
the combined profiles and the exact functions removed from the image.

## Local registration

`crates/extensions/game/src/registration.rs` assembles the feature registry.
It calls each game's contributions in host order around the shared registrations.
The script VM hook lives in `crates/extensions/game/src/hs_runtime.rs`.
Boot and its pruning profiles use the same game list and check the guest call
inventories from both `game` and `h1-runtime`.

Features declare their hooks through `hooks::Feature` and
`hooks::Builder` in `crates/hooking/hooks/src/lib.rs`.
`Registry::build` checks the plan, and the chain orders operations at
their named hook points. See [the feature engine](../hooking/hooks/feature-engine.md).

## Data a binary installs

Data that changes often and that a crate low in the graph reads stays out
of that crate, so an edit to it does not rebuild everything above. The tag
definition files are the case: they live in `tag-defs-data` (no
dependencies), and binaries hand them to `tags` at startup
(`tags::defs::install`); test binaries use
`tag_defs_data::install_for_tests!()`. See
[tag-definitions.md](../formats/tags/tag-definitions.md#installing-the-files).

## Gates

`crates/tools/xtask` owns the local check and test workflow.
[Build speed](build-speed.md) describes its inputs, test tiers and
shared ledger. CI jobs are defined in
[.github/workflows/ci.yml](../../.github/workflows/ci.yml): the `repo checks`
job runs `cargo xtask crate-graph layers --check`, `cargo xtask crate-table --check` and
`cargo xtask docs-check` (xtask builds alone, without the workspace), and the test jobs, every six hours and on pull
requests, run the workspace's tests: most on ten Linux runners side by side
(`cargo xtask test --all --exclude P --shard K/10 --no-ledger`, over nextest as
agents run them), and the crates that need a GPU or Apple's tools on a Mac on the pinned compiler from
`rust-toolchain.toml` (`scripts/ci/install-rust.sh`). The repo checks also
exercise path selection and the Live gate with `scripts/tests/ci.sh`.
CI calls [linux.yml](../../.github/workflows/linux.yml) to run clippy over the
workspace and its tests on Linux on every push. Clippy reports warnings
without failing on them.

The pre-commit hook keeps the generated files with the manifests:

| Commit stages | The hook |
|---|---|
| a `Cargo.toml` or `Cargo.lock` | regenerates and stages the Buck rules, and the crate table with the `xtask` already built |
| anything else | nothing |

It never runs cargo, which would wait for any build in the worktree, and
Reindeer runs only when an external package changed. CI refuses a stale
file and a broken layer rule; a finding needs a hand edit, an exception in
`scripts/crate-domains.toml` or the module in `game-split`'s table. The hook is
[scripts/git-hooks/pre-commit](../../scripts/git-hooks/pre-commit); a clone
turns it on once with `scripts/git-hooks/install`, which adds it beside the
hooks already in `.git/hooks` (`core.hooksPath` would replace them).

## The crate table

`cargo xtask crate-table` renders the table in
[ARCHITECTURE.md](../ARCHITECTURE.md#crates) from the package manifests.
It reads the description and the `doc` and `status` fields under
`package.metadata.h2`. Update the package metadata when adding a crate
or changing its purpose, then regenerate the table. The command's
`--check` mode checks the generated table.

## Related

[Architecture](../ARCHITECTURE.md), [developer checks](build-speed.md),
[feature engine](../hooking/hooks/feature-engine.md).

## Independent engine builds

The Engine isolation workflow runs `scripts/ci/engine-domain.sh` separately
for the default GPU renderer, simulation libraries and simulator utilities
(`sim-bench`). Each job checks normal and build dependencies transitively,
then compiles the libraries with only that job’s features. The simulator
check covers pacing, metrics and batch configuration. Running a level
also requires the host.

The `wave` crate owns water displacement and tick conversion. Light pass
selection belongs with frame data in `frame-scene`. The renderer’s default
build has no simulation dependency. The game’s render bridge and differential
tests opt into `simulation-readers` for the live tag and lighting paths.
