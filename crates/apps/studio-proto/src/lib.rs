//! The studio agent API (docs/apps/studio/agent-api/agent-api.md): what `h2studio`
//! answers on its socket, and the client both `h2 studio` and
//! `h2studio call` use.
//!
//! The wire is the game's agent API's ([`agent_proto`]): JSON-RPC 2.0, one
//! JSON object per line each way, over a Unix socket. The studio only
//! listens on a local Unix socket, never TCP.
//!
//! This crate has no editor dependencies, so the `h2` CLI links it without
//! wgpu or Dear ImGui.

pub mod cli;
pub mod extract;
pub mod library;
pub mod mcp;
pub mod own;
mod short;
pub mod tasks;
pub mod tools;

pub use short::{parse_call, split};

/// Bumped when a method or a field changes meaning. Additions don't bump it.
pub const PROTOCOL: u32 = 1;

/// The environment variable naming where the studio listens (a Unix socket
/// path).
pub const ENV: &str = "H2_STUDIO";

/// The environment variable carrying an agent session's binding token
/// (docs/apps/studio/studio-agent.md, "Fence 3: the scope"). With it set,
/// the client binds on the agent socket `$H2_STUDIO` names before its call,
/// and never falls back to the ordinary socket.
pub const AGENT_ENV: &str = "H2_STUDIO_AGENT";

/// Where `h2studio` listens and `h2 studio` connects when neither is told:
/// `$H2_STUDIO`, else `studio.sock` in the user's cache directory (beside
/// the game's `agent.sock`, never in a repository).
pub fn default_socket() -> std::path::PathBuf {
    if let Some(p) = std::env::var_os(ENV).filter(|p| !p.is_empty()) {
        return p.into();
    }
    cache_socket()
}

/// `studio.sock` in the user's cache directory: the ordinary socket when
/// `$H2_STUDIO` names none.
pub fn cache_socket() -> std::path::PathBuf {
    agent_proto::cache_dir().join("studio.sock")
}

/// Where API outputs go when a call names no path: `studio/` in the user's
/// cache directory (renders, snapshots). Never a repository.
pub fn output_dir() -> std::path::PathBuf {
    agent_proto::cache_dir().join("studio")
}

/// Error codes past JSON-RPC's own (which [`agent_proto::code`] has).
pub mod code {
    pub use agent_proto::code::{INVALID_PARAMS, INVALID_REQUEST, METHOD_NOT_FOUND, PARSE};
    /// The document the call needs is not open (no map, no variant, no
    /// playlist file).
    pub const NO_DOCUMENT: i64 = 10;
    /// The edit was checked and refused; `message` says why (a block that
    /// can't grow safely, a read-only field, a built-in variant).
    pub const REFUSED: i64 = 11;
    /// The call would drop unsaved edits; pass `"discard": true`, or save
    /// first.
    pub const UNSAVED: i64 = 12;
    /// A planned method: its namespace is designed but not built yet.
    /// `data.lane` names who builds it.
    pub const NOT_YET: i64 = 13;
    /// The call failed while running (I/O, a map that does not read).
    pub const FAILED: i64 = 14;
    /// Nothing renders here (no wgpu adapter).
    pub const NO_GPU: i64 = 15;
}

/// Method names, by namespace. `session.methods` lists them with their
/// param and result schemas.
pub mod method {
    pub const STATUS: &str = "session.status";
    pub const METHODS: &str = "session.methods";
    /// Ties an agent listener's connection to an agent session's grant
    /// (docs/apps/studio/studio-agent.md, "Fence 3: the scope").
    pub const SESSION_BIND: &str = "session.bind";
    pub const LOG: &str = "session.log";
    /// Take or decline the safe start offered after a run that did not end
    /// (docs/apps/studio/frame.md, "The session and a safe start").
    pub const SESSION_SAFE_START: &str = "session.safe_start";
    /// Home: the install state and what Continue would reopen, and
    /// whether it checks out (docs/apps/studio/home.md, "Home").
    pub const GET_STARTED_READ: &str = "get_started.read";
    /// Home's Continue: check the held session, then reopen it.
    pub const GET_STARTED_CONTINUE: &str = "get_started.continue";
    /// Open a row of Home's **Where you were** as it was left.
    pub const GET_STARTED_OPEN: &str = "get_started.open";
    /// Take a row off that list. Its files stay.
    pub const GET_STARTED_FORGET: &str = "get_started.forget";
    /// The guide's pages, or the words of one
    /// (docs/apps/studio/design/guide.md).
    pub const GUIDE_READ: &str = "guide.read";
    /// Try it: open an editor on something of the disc, with saves going to
    /// the Practice package.
    pub const GUIDE_TRY: &str = "guide.try";
    /// The Practice package: how it is, and begin it again, throw it away,
    /// leave it or put it back.
    pub const GUIDE_PRACTICE: &str = "guide.practice";
    /// Frame timing: frame ms, p95, max, the costliest stages, the
    /// allocations per frame and the redraw mode (studio's `perf`).
    pub const STUDIO_PERF: &str = "studio.perf";
    /// CPU per thread name since the last call (studio's `api::perf`).
    pub const STUDIO_THREADS: &str = "studio.threads";
    /// Whether a newer Studio or game is on disk, and what waits on a restart.
    pub const STUDIO_UPDATE: &str = "studio.update";
    /// Restart Studio, or the game it started.
    pub const STUDIO_RESTART: &str = "studio.restart";

    /// What ick makes of the disc in the background: how far, how fast, why.
    pub const READY_STATUS: &str = "ready.status";
    /// Hold that work, or let it go on.
    pub const READY_PAUSE: &str = "ready.pause";
    /// Do one kind of it first, or none.
    pub const READY_FIRST: &str = "ready.first";
    /// When it is done with nobody asking.
    pub const READY_WHEN: &str = "ready.when";

    pub const JOB_LIST: &str = "job.list";
    pub const JOB_START: &str = "job.start";
    pub const JOB_STOP: &str = "job.stop";
    pub const JOB_LOG: &str = "job.log";
    /// Preview, run, inspect or cancel a local device recipe.
    pub const DEVICE_BUILD: &str = "device.build";
    /// The devices and game content Device builds can pick from.
    pub const DEVICES_LIST: &str = "devices.list";
    /// The person's own devices: where Play goes, playing there, the game
    /// that runs there and what is on the device
    /// (docs/apps/studio/design/devices.md).
    pub const DEVICE_TARGET: &str = "device.target";
    pub const DEVICE_PLAY: &str = "device.play";
    pub const DEVICE_STOP: &str = "device.stop";
    pub const DEVICE_OPEN: &str = "device.open";
    pub const DEVICE_PAUSE: &str = "device.pause";
    pub const DEVICE_STEP: &str = "device.step";
    pub const DEVICE_DEBUGGER: &str = "device.debugger";
    pub const DEVICE_LOG: &str = "device.log";
    pub const DEVICE_PICTURE: &str = "device.picture";
    pub const DEVICE_CRASHES: &str = "device.crashes";
    pub const DEVICE_FILES: &str = "device.files";
    pub const DEVICE_SETUP: &str = "device.setup";
    pub const DEVICE_PAIR: &str = "device.pair";
    /// The Android debug key this Mac signs Quest APKs with.
    pub const DEVICE_SIGNING: &str = "device.signing";

    pub const SOURCE_OPEN: &str = "source.open";
    pub const SOURCE_MAPS: &str = "source.maps";

    /// The disc folder's sources (`h2 ark`'s scan) with their install
    /// state and maps (Home's content sections).
    pub const CONTENT_SOURCES: &str = "content.sources";
    /// The Maps page's content library: the cards of its My, Official and
    /// Downloaded tabs, filtered by a search.
    pub const CONTENT_LIST: &str = "content.list";
    /// Install one of them as a console job (`install-content`).
    pub const CONTENT_INSTALL: &str = "content.install";

    /// The Games page's list: the discs and folders of maps, and what the
    /// page does with one (docs/apps/studio/design/games.md).
    pub const GAMES_LIST: &str = "games.list";
    pub const GAMES_ADD: &str = "games.add";
    pub const GAMES_TAKE_OFF: &str = "games.take_off";
    pub const GAMES_CONVERT: &str = "games.convert";
    pub const GAMES_LEAVE_ALONE: &str = "games.leave_alone";
    pub const GAMES_COPY_IN: &str = "games.copy_in";
    pub const GAMES_START_LEVEL: &str = "games.start_level";
    pub const GAMES_KEEP: &str = "games.keep";
    pub const GAMES_ROOM: &str = "games.room";
    pub const GAMES_DELETE: &str = "games.delete";
    pub const GAMES_UNDO_DELETE: &str = "games.undo_delete";
    pub const GAMES_FREE_ROOM: &str = "games.free_room";

    /// What was converted of Halo 1 and Halo 3: each map's state, gaps and
    /// log (docs/apps/studio/imports.md).
    pub const IMPORTS_LIST: &str = "imports.list";
    pub const IMPORTS_LOG: &str = "imports.log";
    pub const IMPORTS_CONVERT: &str = "imports.convert";
    pub const IMPORTS_OPEN: &str = "imports.open";
    pub const IMPORTS_VIEW: &str = "imports.view";

    /// The Extract tool: tags of the map in front written out as glb, wav,
    /// png and json (docs/apps/studio/extract.md).
    pub const EXTRACT_PLAN: &str = "extract.plan";
    pub const EXTRACT_RUN: &str = "extract.run";

    /// Each BSP's lightmap on disk, the bake's state and the World's
    /// lighting views in one answer (docs/apps/studio/light-lens.md, "Lightmaps").
    pub const LIGHTING_LIGHTMAPS: &str = "lighting.lightmaps";
    /// The lightmaps in the World (Content > Lightmaps): show the
    /// Light tool's Bake section, and the World's shading.
    pub const LIGHTING_VIEW: &str = "lighting.view";

    pub const DOC_LIST: &str = "doc.list";
    pub const DOC_OPEN: &str = "doc.open";
    pub const DOC_SAVE: &str = "doc.save";
    pub const DOC_SAVE_AS: &str = "doc.save_as";
    pub const DOC_DIFF: &str = "doc.diff";
    pub const DOC_UNDO: &str = "doc.undo";
    pub const DOC_REDO: &str = "doc.redo";
    pub const DOC_CLOSE: &str = "doc.close";

    // The document tabs (docs/apps/studio/studio-redesign.md, "The shell").
    pub const SHELL_TABS: &str = "shell.tabs";
    pub const SHELL_OPEN: &str = "shell.open";
    pub const SHELL_FOCUS: &str = "shell.focus";
    pub const SHELL_SPLIT: &str = "shell.split";
    pub const SHELL_CLOSE: &str = "shell.close";
    pub const SHELL_FRONT: &str = "shell.front";
    // What each panel shows before its content
    // (docs/apps/studio/studio-redesign.md, "States").
    pub const SHELL_STATE: &str = "shell.state";
    pub const SHELL_THEME: &str = "shell.theme";
    // The shell drawn at a size and scale, with its geometry checks
    // (docs/apps/studio/ui-quality-gate.md; api/shell_capture.rs).
    pub const SHELL_CAPTURE: &str = "shell.capture";
    // The browser (docs/apps/studio/studio-redesign.md, "The browser";
    // api/assets.rs).
    pub const ASSET_LIST: &str = "asset.list";
    pub const ASSETS_TREE: &str = "assets.tree";
    pub const ASSET_THUMB: &str = "asset.thumb";
    pub const ASSET_COPY: &str = "asset.copy";
    pub const ASSET_LINKS: &str = "asset.links";
    pub const ASSET_WHERE_USED: &str = "asset.where_used";
    pub const ASSET_EDITS: &str = "asset.edits";
    pub const ASSET_DROP: &str = "asset.drop";
    pub const ASSET_FORK: &str = "asset.fork";
    // Forge map variants and the Forge palette (api/forge_variants.rs).
    pub const FORGE_VARIANT_LIST: &str = "forge.variant.list";
    pub const FORGE_VARIANT_READ: &str = "forge.variant.read";
    pub const FORGE_VARIANT_SET: &str = "forge.variant.set";
    pub const FORGE_VARIANT_SAVE: &str = "forge.variant.save";
    pub const FORGE_VARIANT_PLACE: &str = "forge.variant.place";
    pub const FORGE_VARIANT_MOVE: &str = "forge.variant.move";
    pub const FORGE_VARIANT_DELETE: &str = "forge.variant.delete";
    pub const FORGE_VARIANT_ROTATE: &str = "forge.variant.rotate";
    pub const FORGE_MODE: &str = "forge.mode";
    pub const FORGE_BUDGET: &str = "forge.budget";
    pub const FORGE_VARIANT_PICKER: &str = "forge.variant.picker";
    pub const FORGE_EXPORT: &str = "forge.export";
    pub const FORGE_PALETTE: &str = "forge.palette";
    pub const FORGE_PREFAB_PLACE: &str = "forge.prefab.place";
    pub const FORGE_PREFAB_SAVE: &str = "forge.prefab.save";
    pub const FORGE_ITEMS: &str = "forge.items";
    // The Live account Studio signs in to, and the Forge variant's upload
    // to it (api/live_account.rs).
    pub const FORGE_UPLOAD: &str = "forge.upload";
    pub const LIVE_STATUS: &str = "live.status";
    pub const LIVE_SIGN_IN: &str = "live.sign_in";
    pub const LIVE_SIGN_OUT: &str = "live.sign_out";
    pub const ASSET_REVERT: &str = "asset.revert";
    // The package document (api/packages.rs).
    pub const PACKAGE_LIST: &str = "package.list";
    pub const PACKAGE_READ: &str = "package.read";
    pub const PACKAGE_NEW: &str = "package.new";
    pub const PACKAGE_SET: &str = "package.set";
    pub const PACKAGE_PATCH_ADD: &str = "package.patch.add";
    pub const PACKAGE_ITEM_ADD: &str = "package.item.add";
    pub const PACKAGE_ITEM_SET: &str = "package.item.set";
    pub const PACKAGE_ITEM_REMOVE: &str = "package.item.remove";
    pub const PACKAGE_TARGET: &str = "package.target";
    pub const PACKAGE_ENABLE: &str = "package.enable";
    pub const PACKAGE_ORDER: &str = "package.order";
    pub const PACKAGE_CHECK: &str = "package.check";
    pub const PACKAGE_BUILD: &str = "package.build";
    pub const PACKAGE_EXPORT: &str = "package.export";
    pub const PACKAGE_PICTURE: &str = "package.picture";
    pub const PACKAGE_SHARE_CHECK: &str = "package.share.check";
    pub const PACKAGE_SHARE: &str = "package.share";
    pub const PACKAGE_SHARE_WORDS: &str = "package.share.words";
    pub const PACKAGE_SHARED: &str = "package.shared";
    pub const PACKAGE_STACK: &str = "package.stack";
    pub const PACKAGE_MOVE: &str = "package.move";
    pub const PACKAGE_IMPORT_CHECK: &str = "package.import.check";
    pub const PACKAGE_IMPORT: &str = "package.import";
    pub const PACKAGE_PLAY: &str = "package.play";
    pub const PACKAGE_DIFF: &str = "package.diff";
    // What a package changes (docs/apps/studio/design/package.md,
    // docs/apps/studio/design/package.md; api/change_rows.rs,
    // api/change_page.rs).
    pub const CHANGE_ROWS: &str = "change.rows";
    pub const CHANGE_MOVE: &str = "change.move";
    pub const CHANGE_PAGE: &str = "change.page";
    pub const CHANGE_TIMELINE: &str = "change.timeline";
    pub const CHANGE_DISC: &str = "change.disc";
    // A package's journal: its changes, named, renamed and reverted
    // (api/changes.rs; docs/tools/workspace/package-journal.md).
    pub const CHANGE_LIST: &str = "change.list";
    // What was changed in the open level during play (api/play_changes.rs;
    // docs/apps/studio/studio-flow.md, "What was changed during play").
    pub const CHANGE_DURING_PLAY: &str = "change.during_play";
    pub const CHANGE_KEEP: &str = "change.keep";
    pub const CHANGE_PUT_BACK: &str = "change.put_back";
    pub const CHANGE_READ: &str = "change.read";
    pub const CHANGE_RENAME: &str = "change.rename";
    pub const CHANGE_REVERT: &str = "change.revert";
    // The Problems panel (docs/apps/studio/studio-redesign.md; api/problems.rs).
    pub const PROBLEMS_LIST: &str = "problems.list";
    // The tag workspace (docs/tools/workspace/tag-workspace.md, "Interfaces";
    // api/workspace.rs).
    pub const WORKSPACE_STATUS: &str = "workspace.status";
    pub const WORKSPACE_EXTRACT: &str = "workspace.extract";
    pub const WORKSPACE_IMPORT: &str = "workspace.import";
    pub const WORKSPACE_PRUNE: &str = "workspace.prune";
    // The graph: node addresses and the Index over the tree (api/nodes.rs).
    pub const NODE_RESOLVE: &str = "node.resolve";
    pub const NODE_LINKS: &str = "node.links";
    pub const NODE_REACH: &str = "node.reach";
    // The frame: the chain of hops, and what a click would open (api/chain.rs,
    // api/nodes.rs; docs/apps/studio/frame.md).
    pub const NODE_PEEK: &str = "node.peek";
    pub const CHAIN_GET: &str = "chain.get";
    pub const CHAIN_OPEN: &str = "chain.open";
    pub const CHAIN_BACK: &str = "chain.back";
    pub const CHAIN_FORWARD: &str = "chain.forward";
    pub const CHAIN_CLOSE: &str = "chain.close";
    pub const CHAIN_LAYOUT: &str = "chain.layout";
    // The fixed regions: the side panel, its width, the drawer, the World tool
    // (api/layout.rs; docs/apps/studio/agent-api/agent-api-workspace.md).
    pub const LAYOUT_GET: &str = "layout.get";
    pub const LAYOUT_SET: &str = "layout.set";
    // The test, read-only: a node's Links column, the Library, the Live lens
    // and the Timeline (api/bench.rs; docs/apps/studio/frame.md).
    pub const NODE_COLUMN: &str = "node.column";
    pub const LIBRARY_LIST: &str = "library.list";
    pub const LIBRARY_OBJECT: &str = "library.object";
    // What fills the Tags home beside the tree (api/tags_side.rs).
    pub const TAGS_SIDE: &str = "tags.side";
    pub const BENCH_LIVE: &str = "bench.live";
    pub const BENCH_TIMELINE: &str = "bench.timeline";
    // The stage's Draft, Game and Diff switch over one preview job, and the
    // diff (api/preview.rs, api/bench_compare.rs; docs/apps/studio/benches.md).
    pub const BENCH_STAGE: &str = "bench.stage";
    pub const BENCH_COMPARE: &str = "bench.compare";
    // One World and the Engine bench: the World's source, a gizmo move
    // written as a level-scoped patch, and the game's pass switches and
    // timing (api/world.rs; docs/apps/studio/frame.md).
    pub const WORLD_GET: &str = "world.get";
    pub const WORLD_SOURCE: &str = "world.source";
    pub const WORLD_MOVE: &str = "world.move";
    // The tool in hand over the level, what Place puts down and whether the
    // structure is worked on (api/world.rs; docs/apps/studio/screens.md,
    // "The World's tools").
    pub const WORLD_TOOL: &str = "world.tool";
    // The lighting of Studio's own game (api/world.rs; docs/apps/studio/game-view.md, "Lighting").
    pub const WORLD_LIGHTING: &str = "world.lighting";
    // The live sun of Studio's own game under Dynamic lighting (api/world.rs; game-view.md, "Sun").
    pub const WORLD_SUN: &str = "world.sun";
    // The World's pick of anything the game drew: the hover, a click's
    // selection and their records (api/world_pick.rs; docs/apps/studio/world-pick.md).
    pub const WORLD_PICK: &str = "world.pick";
    pub const BENCH_ENGINE: &str = "bench.engine";
    // The Engine pages' live reads of the paired game: Session, Rendering
    // and Objects (api/bench.rs; docs/apps/studio/frame-world.md, "Engine pages").
    pub const ENGINE_LIVE: &str = "engine.live";
    // The Light bench's volumetric clouds panel (api/world.rs;
    // docs/apps/studio/benches.md, G5): the paired game's `clouds.*`
    // `render.param` parameters, read and set live.
    pub const CLOUDS_PARAMS: &str = "clouds.params";
    pub const CLOUDS_SET: &str = "clouds.set";
    // The cloud layer's save into the map's `clds` tag source.
    pub const CLOUDS_SAVE: &str = "clouds.save";
    // The clouds with depth (docs/apps/studio/clouds-editor.md): a style put
    // on the map's `clds` tag, and its 3D picture written as a PNG.
    pub const CLOUDS_STYLE: &str = "clouds.style";
    pub const CLOUDS_RENDER: &str = "clouds.render";
    // The tuned sky light and atmosphere written into the map's `sky-light` item.
    pub const SKY_LIGHT_SAVE: &str = "sky_light.save";
    // The Sky tool's dials (api/world.rs; docs/apps/studio/light-lens.md): every
    // `render.param` of the paired game, grouped, read and set live.
    pub const LIGHT_PARAMS: &str = "light.params";
    pub const LIGHT_SET: &str = "light.set";
    // The Light tool's bake (api/light_bake.rs; docs/apps/studio/light-lens.md,
    // "Bake"): `h2 lighting lightmaps` as a console job, its phases, the
    // paired game's `lighting.reload`, and the map's lightmap recipe.
    pub const LIGHTING_BAKE: &str = "lighting.bake";
    pub const LIGHTING_BAKE_RESULT: &str = "lighting.bake.result";
    pub const LIGHTING_STATUS: &str = "lighting.status";
    pub const LIGHTING_BAKE_CANCEL: &str = "lighting.bake.cancel";
    pub const LIGHTING_BAKE_QUEUE: &str = "lighting.bake.queue";
    pub const LIGHTING_BAKE_RELOAD: &str = "lighting.bake.reload";
    pub const LIGHTING_BAKE_STATUS: &str = "lighting.bake.status";
    pub const LIGHTING_BAKE_AUTO: &str = "lighting.bake.auto";
    pub const LIGHTING_RECIPE: &str = "lighting.recipe";
    pub const LIGHTING_RECIPE_SET: &str = "lighting.recipe.set";
    // The Light tool's power tools (api/light_tools.rs; docs/apps/studio/light-lens.md):
    // named dial sets with the A|B flip, term views and the per-light inspector.
    pub const LIGHT_SETS: &str = "light.sets";
    pub const LIGHT_VIEW: &str = "light.view";
    pub const LIGHT_INSPECT: &str = "light.inspect";
    // The Lighting tool (api/lighting.rs; docs/apps/studio/lighting-editor.md):
    // every light of the level, one edited, placements added and moved.
    pub const LIGHT_LIST: &str = "light.list";
    pub const LIGHT_EDIT: &str = "light.edit";
    pub const LIGHT_PLACE: &str = "light.place";
    // A new light of any kind the game has, and settings for one by place
    // (docs/apps/studio/level-lights.md, "New lights").
    pub const LIGHT_NEW: &str = "light.new";
    pub const LIGHT_PRESETS: &str = "light.presets";
    // What lights one spot (docs/apps/studio/level-lights.md).
    pub const LIGHTING_AT: &str = "lighting.at";
    // The Sky tool's time of day (api/environment.rs;
    // docs/apps/studio/light-lens.md, "Time of day"): time of day and the
    // cycle type, kept per map.
    pub const ENV_GET: &str = "env.get";
    pub const ENV_SET: &str = "env.set";
    pub const ENV_SUN: &str = "env.sun";
    pub const ENV_SKY: &str = "env.sky";
    pub const ENV_TAB: &str = "env.tab";
    // The 3D sky's preset library (api/sky.rs; docs/apps/studio/sky-library.md):
    // every preset, its draft, live on the worn sky, saved into a local package.
    pub const SKY_LIST: &str = "sky.list";
    pub const SKY_GET: &str = "sky.get";
    pub const SKY_SET: &str = "sky.set";
    pub const SKY_REVERT: &str = "sky.revert";
    pub const SKY_SAVE: &str = "sky.save";
    pub const SKY_NEW: &str = "sky.new";
    // The World's projection of the game's picture (api/world.rs;
    // docs/apps/studio/inspect.md, "Views"): `render.mode` on the paired game.
    pub const INSPECT_MODE: &str = "inspect.mode";
    // The Inspect tool, the Face lens's Draft and the strip's time
    // (api/inspect.rs; docs/apps/studio/inspect.md, "Pick anything").
    pub const INSPECT_PICK: &str = "inspect.pick";
    pub const INSPECT_FACE: &str = "inspect.face";
    pub const INSPECT_TIME: &str = "inspect.time";
    // Scoped patches: the write target's list, the maps picker's counts,
    // rescope, revert, toggle and the build receipt (api/patches.rs;
    // docs/tools/workspace/tag-workspace.md, "Patches").
    pub const PATCHES_LIST: &str = "patches.list";
    pub const PATCHES_PICKER: &str = "patches.picker";
    pub const PATCHES_ADD: &str = "patches.add";
    pub const PATCHES_RESCOPE: &str = "patches.rescope";
    pub const PATCHES_REVERT: &str = "patches.revert";
    pub const PATCHES_TOGGLE: &str = "patches.toggle";
    pub const PATCHES_RECEIPT: &str = "patches.receipt";
    // The workspace's projects and edit files (docs/tools/workspace/tag-workspace.md,
    // "Projects", "Edits are data"; api/projects.rs).
    pub const PROJECT_LIST: &str = "project.list";
    pub const PROJECT_READ: &str = "project.read";
    pub const PROJECT_BUILD: &str = "project.build";
    pub const PROJECT_PLAY: &str = "project.play";
    pub const EDITS_LIST: &str = "edits.list";
    pub const EDITS_CHECK: &str = "edits.check";
    pub const EDITS_SET: &str = "edits.set";
    // The content stage on Studio's own game (docs/apps/studio/content-stage.md,
    // "The agent flow"; api/stage.rs).
    pub const STAGE_STATUS: &str = "stage.status";
    pub const STAGE_OPEN: &str = "stage.open";
    pub const STAGE_SHOOT: &str = "stage.shoot";
    pub const STAGE_LISTEN: &str = "stage.listen";
    pub const STAGE_RUN: &str = "stage.run";
    pub const STAGE_GOLDEN: &str = "stage.golden";
    pub const STAGE_ACT: &str = "stage.act";
    pub const STAGE_CAMERA: &str = "stage.camera";

    pub const TAG_LIST: &str = "tag.list";
    pub const TAG_DATA: &str = "tag.data";
    pub const TAG_VIEW: &str = "tag.view";
    pub const TAG_OUTLINE: &str = "tag.outline";
    pub const TAG_STEER_READ: &str = "tag.steer.read";
    pub const TAG_STEER_SET: &str = "tag.steer.set";
    pub const TAG_FIND: &str = "tag.find";
    pub const TAG_SEARCH: &str = "tag.search";
    pub const TAG_CHOICES: &str = "tag.choices";
    pub const DISC_SEARCH: &str = "disc.search";
    pub const DISC_VALUES: &str = "disc.values";
    pub const DISC_OPEN: &str = "disc.open";
    pub const DISC_SAVED: &str = "disc.saved";
    pub const DISC_FAVOURITE: &str = "disc.favourite";
    pub const DISC_REFERENCES: &str = "disc.references";
    pub const DISC_UNREFERENCED: &str = "disc.unreferenced";
    pub const TAG_NAMES: &str = "tag.names";
    pub const TAG_BYTES: &str = "tag.bytes";
    pub const TAG_RESET: &str = "tag.reset";
    pub const TAG_ELEMENTS: &str = "tag.elements";
    pub const TAG_READ: &str = "tag.read";
    pub const TAG_TREE: &str = "tag.tree";
    pub const TAG_REFS: &str = "tag.refs";
    pub const TAG_KINDS: &str = "tag.kinds";
    // What a kind's numbers are measured in, a sensible range and a drag step
    // (app/field_units.rs; docs/apps/studio/tag-fields.md).
    pub const TAG_UNITS: &str = "tag.units";
    /// The picture a field's numbers have, opened under its row.
    pub const TAG_PICTURE: &str = "tag.picture";
    pub const TAG_OPEN: &str = "tag.open";
    pub const TAG_SUBJECT: &str = "tag.subject";
    pub const STRINGS_LIST: &str = "strings.list";
    pub const STRINGS_SET: &str = "strings.set";
    pub const STRINGS_RESET: &str = "strings.reset";
    pub const STRINGS_DRAFT_LIST: &str = "strings.draft.list";
    pub const STRINGS_DRAFT_SAVE: &str = "strings.draft.save";
    pub const STRINGS_DRAFT_DISCARD: &str = "strings.draft.discard";
    // The map's names, which join tags to each other (api/string_ids.rs;
    // docs/apps/studio/string-ids.md); strings.* is the text players read.
    pub const STRING_ID_LIST: &str = "string_id.list";
    pub const STRING_ID_USES: &str = "string_id.uses";
    pub const STRING_ID_NEW: &str = "string_id.new";
    pub const STRING_ID_RENAME: &str = "string_id.rename";
    pub const STRING_ID_MERGE: &str = "string_id.merge";
    pub const TAG_CHAIN: &str = "tag.chain";
    pub const TAG_USES: &str = "tag.uses";
    pub const TAG_FOLLOW: &str = "tag.follow";
    pub const TAG_SET: &str = "tag.set";
    // New and take: a copy of a tag as a new tag, and a tag brought into maps
    // that lack it, each a patch with its closure counted first
    // (api/patches.rs; docs/apps/studio/agent-api/agent-api-workspace.md).
    pub const TAG_NEW_FROM: &str = "tag.new_from";
    pub const TAG_TAKE: &str = "tag.take";
    pub const TAG_BLOCK_ADD: &str = "tag.block.add";
    pub const TAG_BLOCK_REMOVE: &str = "tag.block.remove";
    pub const TAG_BLOCK_DUPLICATE: &str = "tag.block.duplicate";
    pub const TAG_BLOCK_INSERT: &str = "tag.block.insert";
    pub const TAG_BLOCK_CLEAR: &str = "tag.block.clear";
    pub const TAG_BLOCK_MOVE: &str = "tag.block.move";
    // The tags' draft and Save: the Changes account, storage owners, Save of
    // one tag, copies between packages and checkpoints (api/tag_draft.rs;
    // docs/apps/studio/editor-tags.md, "The document").
    pub const TAG_CHANGES: &str = "tag.changes";
    pub const TAG_OWNERS: &str = "tag.owners";
    pub const TAG_SAVE: &str = "tag.save";
    pub const TAG_COPY_CHANGES: &str = "tag.copy_changes";
    pub const TAG_CHECKPOINT_ADD: &str = "tag.checkpoint.add";
    pub const TAG_CHECKPOINT_LIST: &str = "tag.checkpoint.list";
    pub const TAG_CHECKPOINT_RESTORE: &str = "tag.checkpoint.restore";
    // A field's value on the open level beside its value everywhere
    // (api/level_values.rs; docs/apps/studio/editor-tags.md, "Everywhere, or
    // one level").
    pub const TAG_LEVEL_READ: &str = "tag.level.read";
    pub const TAG_LEVEL_LIST: &str = "tag.level.list";
    pub const TAG_LEVEL_REACH: &str = "tag.level.reach";
    pub const TAG_LEVEL_CHOOSE: &str = "tag.level.choose";
    pub const TAG_LEVEL_CLEAR: &str = "tag.level.clear";
    pub const TAG_LEVEL_MOVE: &str = "tag.level.move";
    // The globals by what each value does, and how near the level is to what
    // a game holds (api/globals.rs; docs/apps/studio/globals-editor.md).
    pub const GLOBALS_AREAS: &str = "globals.areas";
    pub const GLOBALS_READ: &str = "globals.read";
    pub const GLOBALS_SET: &str = "globals.set";
    pub const GLOBALS_BACK: &str = "globals.back";
    pub const LIMITS_LIST: &str = "limits.list";
    pub const LIMITS_PICK: &str = "limits.pick";
    pub const LIMITS_MEASURE: &str = "limits.measure";
    // A tag of its own for one use on the open level, and back to the shared
    // one (api/own_tags.rs; docs/apps/studio/click-to-edit.md, "Only here,
    // everywhere on this map, in every map").
    pub const TAG_OWN_READ: &str = "tag.own.read";
    pub const TAG_OWN_LIST: &str = "tag.own.list";
    pub const TAG_OWN_MAKE: &str = "tag.own.make";
    pub const TAG_OWN_SHARE: &str = "tag.own.share";
    pub const TAG_REFERENCE: &str = "tag.reference";
    pub const TAG_FORM: &str = "tag.form";
    pub const TAG_TABLE: &str = "tag.table";
    pub const TAG_BROWSE: &str = "tag.browse";
    pub const TAG_RESOURCES: &str = "tag.resources";
    pub const TAG_EXPORT: &str = "tag.export";
    pub const TAG_IMPORT: &str = "tag.import";

    // Curve functions of a function field (api/curves.rs).
    pub const FUNCTION_READ: &str = "function.read";
    pub const FUNCTION_SET: &str = "function.set";
    pub const FUNCTION_SAMPLE: &str = "function.sample";
    pub const FUNCTION_COLOURS: &str = "function.colours";

    // Colour fields of a tag (api/colours.rs).
    pub const TAG_COLOURS: &str = "tag.colours";

    // Sets of colours, and many colours changed together
    // (api/colour_sets.rs; docs/apps/studio/design/colour.md).
    pub const COLOUR_SETS: &str = "colour.sets";
    pub const COLOUR_MAKE: &str = "colour.make";
    pub const COLOUR_CHANGE: &str = "colour.change";
    pub const COLOUR_READ_GAME: &str = "colour.read_game";
    pub const COLOUR_FOUND: &str = "colour.found";
    pub const COLOUR_SHIFT: &str = "colour.shift";
    pub const COLOUR_PICTURES: &str = "colour.pictures";

    // The effects family's tabs (api/fx.rs; docs/apps/studio/rich-editors.md,
    // "Effects, particles, decals and sky").
    pub const FX_READ: &str = "fx.read";
    pub const FX_RENDER: &str = "fx.render";

    // The Shader tab (api/shader.rs; slice S1 of
    // docs/apps/studio/rich-editors.md): a shad's slots read and written, and
    // the material drawn alone.
    pub const SHADER_READ: &str = "shader.read";
    pub const SHADER_SET: &str = "shader.set";
    pub const SHADER_PREVIEW: &str = "shader.preview";
    // The Code section (slice S4): a pass's programs as text.
    pub const SHADER_CODE: &str = "shader.code";
    // WGSL overrides from the editor (slice S5): a pass's program edited,
    // pushed to the paired game as an override file, and reverted.
    pub const SHADER_OVERRIDE: &str = "shader.override";
    pub const SHADER_PUSH: &str = "shader.push";
    pub const SHADER_REVERT: &str = "shader.revert";

    // An effect as a timeline of items with their curves (api/effect.rs;
    // docs/tools/effect-edit/effect-documents.md).
    pub const EFFECT_TIMELINE: &str = "effect.timeline";
    pub const EFFECT_ITEM: &str = "effect.item";
    pub const EFFECT_EDIT: &str = "effect.edit";
    pub const EFFECT_COPY: &str = "effect.copy";
    pub const EFFECT_PASTE: &str = "effect.paste";
    pub const EFFECT_START: &str = "effect.start";
    pub const EFFECT_FIT: &str = "effect.fit";
    pub const EFFECT_KINDS: &str = "effect.kinds";
    // Planned: needs the game's `effect.play`.
    pub const EFFECT_FIRE: &str = "effect.fire";

    // Shaders as nodes and wires (api/shader_graph.rs;
    // docs/tools/shader-edit/shader-documents.md): a shad on its draft, and
    // graphs of our own, which are files.
    pub const SHADER_VIEW: &str = "shader.view";
    pub const SHADER_EDIT: &str = "shader.edit";
    pub const SHADER_GRAPH_NEW: &str = "shader.graph.new";
    pub const SHADER_GRAPH_OPEN: &str = "shader.graph.open";
    pub const SHADER_GRAPH_LIST: &str = "shader.graph.list";
    pub const SHADER_GRAPH_READ: &str = "shader.graph.read";
    pub const SHADER_GRAPH_EDIT: &str = "shader.graph.edit";
    pub const SHADER_GRAPH_UNDO: &str = "shader.graph.undo";
    pub const SHADER_GRAPH_TIDY: &str = "shader.graph.tidy";
    pub const SHADER_GRAPH_COPY: &str = "shader.graph.copy";
    pub const SHADER_GRAPH_KINDS: &str = "shader.graph.kinds";
    pub const SHADER_GRAPH_COMPILE: &str = "shader.graph.compile";
    pub const SHADER_GRAPH_RENDER: &str = "shader.graph.render";
    pub const SHADER_GRAPH_SAVE: &str = "shader.graph.save";
    pub const SHADER_GRAPH_CLOSE: &str = "shader.graph.close";

    pub const SOUND_READ: &str = "sound.read";
    pub const SOUND_PLAY: &str = "sound.play";
    pub const SOUND_STOP: &str = "sound.stop";
    pub const SOUND_MOUTH: &str = "sound.mouth";
    pub const SOUND_MEASURE: &str = "sound.measure";
    // A permutation replaced from a WAV or FLAC file as a package patch
    // (api/sound.rs, app/sound_replace.rs).
    pub const SOUND_REPLACE: &str = "sound.replace";
    // The Sound screen's documents of many tracks (api/mix.rs, app/mixes.rs,
    // docs/tools/sound-edit/sound-editor.md).
    pub const MIX_OPEN: &str = "mix.open";
    pub const MIX_READ: &str = "mix.read";
    pub const MIX_SAVE: &str = "mix.save";
    pub const MIX_SOURCE: &str = "mix.source";
    pub const MIX_UNDO: &str = "mix.undo";
    pub const MIX_PLAY: &str = "mix.play";
    pub const MIX_STOP: &str = "mix.stop";
    pub const MIX_PICK: &str = "mix.pick";
    pub const MIX_LOOK: &str = "mix.look";
    pub const MIX_CLIP: &str = "mix.clip";
    pub const MIX_RANGE: &str = "mix.range";
    pub const MIX_CHANGE: &str = "mix.change";
    pub const MIX_TRACK: &str = "mix.track";
    pub const MIX_EFFECT: &str = "mix.effect";
    pub const MIX_LABELS: &str = "mix.labels";
    pub const MIX_EDITING: &str = "mix.editing";
    pub const MIX_GENERATE: &str = "mix.generate";
    pub const MIX_COMPARE: &str = "mix.compare";
    pub const MIX_LINE: &str = "mix.line";
    pub const MIX_MARK: &str = "mix.mark";
    pub const MIX_TARGET: &str = "mix.target";
    pub const MIX_GAME: &str = "mix.game";
    pub const MIX_MEASURE: &str = "mix.measure";
    pub const MIX_RECORD: &str = "mix.record";
    // The music editor over looping sounds (api/lsnd.rs, app/music.rs).
    pub const LSND_READ: &str = "lsnd.read";
    pub const LSND_SET: &str = "lsnd.set";
    pub const LSND_PLAY: &str = "lsnd.play";
    pub const LSND_SAVE: &str = "lsnd.save";
    // Mouth keys over a permutation's curve (api/lipsync.rs, app/lipsync.rs).
    pub const LIPSYNC_READ: &str = "lipsync.read";
    pub const LIPSYNC_SET: &str = "lipsync.set";
    pub const LIPSYNC_AUTO: &str = "lipsync.auto";
    // The Lips screen: a line, its words and the mouth that says them
    // (api/lips.rs, app/lips.rs).
    pub const LIPS_VIEW: &str = "lips.view";
    pub const LIPS_DO: &str = "lips.do";
    pub const LIPS_LINES: &str = "lips.lines";
    // Motion capture: the takes, and the clip one becomes (api/mocap.rs,
    // app/mocap.rs).
    pub const MOCAP_VIEW: &str = "mocap.view";
    pub const MOCAP_DO: &str = "mocap.do";
    // My face: the takes of a face on a line, and what the line is given
    // (api/faces.rs, app/faces.rs).
    pub const FACE_VIEW: &str = "face.view";
    pub const FACE_DO: &str = "face.do";
    // Short films (api/film.rs, app/film.rs).
    pub const FILM_STATE: &str = "film.state";
    pub const FILM_DO: &str = "film.do";
    pub const FILM_RENDER: &str = "film.render";
    // The lipsync face: the actor's head by the curve (api/lipsync.rs,
    // app/lipsync_face.rs).
    pub const LIPSYNC_FACE: &str = "lipsync.face";
    // The face preview: a model's talk overlay by a mouth curve (api/anim.rs).
    pub const SOUND_FACE: &str = "sound.face";
    // Waveform edits and permutations of a package sound (api/sound_edit.rs).
    pub const SOUND_EDIT: &str = "sound.edit";
    // The Pixels bench's paint document over a bitmap tag (api/pixels.rs).
    pub const PIXELS_IMPORT: &str = "pixels.import";
    pub const PIXELS_STROKE: &str = "pixels.stroke";
    pub const PIXELS_LAYER: &str = "pixels.layer";
    pub const PIXELS_MIPS: &str = "pixels.mips";
    pub const PIXELS_SAVE: &str = "pixels.save";
    pub const PIXELS_RENAME: &str = "pixels.rename";
    pub const PIXELS_KEEP: &str = "pixels.keep";
    pub const PIXELS_VIEW: &str = "pixels.view";
    pub const PIXELS_STRIPE: &str = "pixels.stripe";
    pub const PIXELS_SEEN: &str = "pixels.seen";
    pub const PIXELS_LEVELS: &str = "pixels.levels";
    pub const PIXELS_MATERIAL: &str = "pixels.material";
    // The Pixels bench's 3D preview: the bitmap on an object that uses
    // it, or on a shape (api/pixels.rs, app/bitmap_preview.rs).
    pub const BITMAP_PREVIEW: &str = "bitmap.preview";
    pub const SOUND_RENDER: &str = "sound.render";
    pub const SOUND_PERMUTATION: &str = "sound.permutation";
    // A WAV imported into a package as a `sound` item (api/import.rs).
    pub const IMPORT_SOUND: &str = "import.sound";
    pub const IMPORT_MODEL: &str = "import.model";
    // A PNG imported into a package as a `bitmap` item (api/import.rs).
    pub const IMPORT_BITMAP: &str = "import.bitmap";
    // A PNG put into one existing material slot as two package items, and
    // its before and after (api/slot_art.rs).
    pub const IMPORT_SLOT: &str = "import.slot";
    pub const SLOT_PREVIEW: &str = "slot.preview";

    // The Announcer: lines said by a voice (api/voice.rs).
    pub const VOICE_SAY: &str = "voice.say";
    pub const VOICE_LIST: &str = "voice.list";
    pub const VOICE_COMMIT: &str = "voice.commit";
    // Voices: game characters cloned from the user's disc (api/voice_clone.rs).
    pub const VOICE_CHARACTERS: &str = "voice.characters";
    pub const VOICE_DATASET_BUILD: &str = "voice.dataset.build";
    pub const VOICE_DATASET_STATUS: &str = "voice.dataset.status";
    // What the sources hold for voice datasets, read only (api/voice_inventory.rs).
    pub const VOICE_INVENTORY: &str = "voice.inventory";
    pub const VOICE_CLONE_TRAIN: &str = "voice.clone.train";
    pub const VOICE_CLONE_SAY: &str = "voice.clone.say";
    // The Voices batch: many lines at once (api/voice_clone.rs).
    pub const VOICE_SAY_BATCH: &str = "voice.say_batch";
    pub const VOICE_BATCH_STATUS: &str = "voice.batch.status";
    pub const VOICE_BATCH_RUN: &str = "voice.batch.run";
    pub const VOICE_BATCH_SAVE: &str = "voice.batch.save";
    // New lines: a character says a line the disc does not have
    // (api/voice_newline.rs).
    pub const VOICE_NEWLINE_VOICES: &str = "voice.newline.voices";
    pub const VOICE_NEWLINE_SETUP: &str = "voice.newline.setup";
    pub const VOICE_NEWLINE_CANCEL: &str = "voice.newline.cancel";
    pub const VOICE_NEWLINE_START: &str = "voice.newline.start";
    pub const VOICE_NEWLINE_WRITE: &str = "voice.newline.write";
    pub const VOICE_NEWLINE_OFFER: &str = "voice.newline.offer";
    pub const VOICE_NEWLINE_PICK: &str = "voice.newline.pick";
    pub const VOICE_NEWLINE_SET: &str = "voice.newline.set";
    pub const VOICE_NEWLINE_GENERATE: &str = "voice.newline.generate";
    pub const VOICE_NEWLINE_SAY_ALL: &str = "voice.newline.say_all";
    pub const VOICE_NEWLINE_STATUS: &str = "voice.newline.status";
    pub const VOICE_NEWLINE_PLAY: &str = "voice.newline.play";
    pub const VOICE_NEWLINE_KEEP: &str = "voice.newline.keep";
    pub const VOICE_NEWLINE_BATCH: &str = "voice.newline.batch";
    pub const VOICE_NEWLINE_DISCARD: &str = "voice.newline.discard";
    // The Voice screen: how the voices stand, their lines and what they
    // made (api/voice_screen.rs).
    pub const VOICE_STATE: &str = "voice.state";
    pub const VOICE_READ: &str = "voice.read";
    pub const VOICE_LISTEN: &str = "voice.listen";
    pub const VOICE_STOP: &str = "voice.stop";
    pub const VOICE_LINES: &str = "voice.lines";
    pub const VOICE_LINE_PLAY: &str = "voice.line.play";
    pub const VOICE_COMPARE: &str = "voice.compare";
    pub const VOICE_MADE_OPEN: &str = "voice.made.open";
    pub const VOICE_MADE_REMOVE: &str = "voice.made.remove";
    pub const VOICE_CAST_SET: &str = "voice.cast.set";
    pub const VOICE_CAST_ADD: &str = "voice.cast.add";
    pub const VOICE_CAST_REMOVE: &str = "voice.cast.remove";
    pub const VOICE_VIEW: &str = "voice.view";
    // Teaching a voice, and what it sounds like along the way (api/voice_teach.rs).
    pub const VOICE_TEACH_STATE: &str = "voice.teach.state";
    pub const VOICE_TEACH_SET: &str = "voice.teach.set";
    pub const VOICE_TEACH_FETCH: &str = "voice.teach.fetch";
    pub const VOICE_TEACH_START: &str = "voice.teach.start";
    pub const VOICE_TEACH_STOP: &str = "voice.teach.stop";
    pub const VOICE_TEACH_KEEP: &str = "voice.teach.keep";
    pub const VOICE_TEACH_REMOVE: &str = "voice.teach.remove";
    pub const VOICE_SAMPLES: &str = "voice.samples";
    pub const VOICE_SAMPLES_PLAY: &str = "voice.samples.play";

    // Every content check in one list (api/checks.rs).
    pub const CHECK_RUN: &str = "check.run";
    // One check over many items, as a job (api/sweep.rs).
    pub const CHECK_SWEEP: &str = "check.sweep";
    pub const CHECK_SWEEP_RESULT: &str = "check.sweep.result";
    pub const CHECK_SWEEP_KINDS: &str = "check.sweep.kinds";

    pub const SCENARIO_BLOCKS: &str = "scenario.blocks";
    pub const SCENARIO_LIST: &str = "scenario.list";
    pub const SCENARIO_GET: &str = "scenario.get";
    pub const SCENARIO_SET: &str = "scenario.set";
    pub const SCENARIO_ADD: &str = "scenario.add";
    pub const SCENARIO_MOVE: &str = "scenario.move";
    pub const SCENARIO_DELETE: &str = "scenario.delete";
    pub const SCENARIO_DUPLICATE: &str = "scenario.duplicate";
    pub const SCENARIO_SELECT: &str = "scenario.select";
    pub const SCENARIO_GROUP: &str = "scenario.group";
    pub const SCENARIO_FIX_FLAGS: &str = "scenario.fix_flags";
    pub const VOLUME_LIST: &str = "volume.list";
    pub const VOLUME_SELECT: &str = "volume.select";
    pub const VOLUME_SET: &str = "volume.set";
    pub const VOLUME_ADD: &str = "volume.add";
    pub const VOLUME_LINK_BSP: &str = "volume.link_bsp";
    pub const VOLUME_LINK_KILL: &str = "volume.link_kill";
    pub const VOLUME_REMOVE: &str = "volume.remove";
    pub const NAMES_LIST: &str = "names.list";
    pub const NAMES_SET: &str = "names.set";
    pub const COLLISION_SURFACES: &str = "collision.surfaces";
    pub const COLLISION_AT: &str = "collision.at";
    pub const COLLISION_SELECT: &str = "collision.select";
    pub const COLLISION_OBJECTS: &str = "collision.objects";
    pub const NAV_STATUS: &str = "nav.status";
    pub const NAV_BACK: &str = "nav.back";
    pub const NAV_FORWARD: &str = "nav.forward";
    pub const NAV_GO: &str = "nav.go";
    pub const NAV_PATHFINDING: &str = "nav.pathfinding";
    pub const NAV_BUILD: &str = "nav.build";
    pub const NAV_BOTS: &str = "nav.bots";
    pub const NAV_PICK: &str = "nav.pick";
    pub const GROUND_STATUS: &str = "ground.status";
    pub const GROUND_BUILD: &str = "ground.build";
    pub const GROUND_SAVE: &str = "ground.save";
    pub const SIEGE_LAYOUT: &str = "siege.layout";
    // Game setup (docs/apps/studio/game-setup.md; api/game_setup.rs): skull
    // sets, campaigns, and the Firefight and Siege tools of the open map.
    pub const SKULLS_LIST: &str = "skulls.list";
    pub const SKULLS_SET: &str = "skulls.set";
    pub const SKULLS_OPEN: &str = "skulls.open";
    pub const SKULLS_SAVE: &str = "skulls.save";
    pub const CAMPAIGN_STATUS: &str = "campaign.status";
    pub const CAMPAIGN_LEVELS: &str = "campaign.levels";
    pub const CAMPAIGN_EDIT: &str = "campaign.edit";
    pub const CAMPAIGN_OPEN: &str = "campaign.open";
    pub const CAMPAIGN_SAVE: &str = "campaign.save";
    pub const CAMPAIGN_PLAY: &str = "campaign.play";
    pub const FIREFIGHT_STATUS: &str = "firefight.status";
    pub const FIREFIGHT_PLACE: &str = "firefight.place";
    pub const FIREFIGHT_SET: &str = "firefight.set";
    pub const FIREFIGHT_WAVES: &str = "firefight.waves";
    pub const FIREFIGHT_ROUND: &str = "firefight.round";
    pub const FIREFIGHT_SQUAD: &str = "firefight.squad";
    pub const FIREFIGHT_SUPPLY: &str = "firefight.supply";
    pub const FIREFIGHT_SAVE: &str = "firefight.save";
    pub const SIEGE_STATUS: &str = "siege.status";
    pub const SIEGE_PLAN: &str = "siege.plan";
    pub const SIEGE_SET: &str = "siege.set";
    pub const SIEGE_SAVE: &str = "siege.save";
    // Game content and the game type page (docs/apps/studio/game-setup.md;
    // api/game_setup.rs).
    pub const GAME_CONTENT_LIST: &str = "game_content.list";
    pub const GAME_CONTENT_OPEN: &str = "game_content.open";
    pub const GAME_TYPE_STATUS: &str = "game_type.status";
    pub const GAME_TYPE_LENS: &str = "game_type.lens";
    pub const GAME_TYPE_SAVE: &str = "game_type.save";
    pub const GAME_TYPE_PRESET_LIST: &str = "game_type.preset.list";
    pub const GAME_TYPE_PRESET_OPEN: &str = "game_type.preset.open";
    pub const GAME_TYPE_PRESET_SET: &str = "game_type.preset.set";
    pub const GAME_TYPE_PRESET_NEW: &str = "game_type.preset.new";
    pub const GAME_TYPE_PRESET_RENAME: &str = "game_type.preset.rename";
    pub const GAME_TYPE_PRESET_DELETE: &str = "game_type.preset.delete";
    pub const GAME_TYPE_PRESET_EXPORT: &str = "game_type.preset.export";
    pub const GAME_TYPE_PRESET_IMPORT: &str = "game_type.preset.import";
    pub const GAME_TYPE_PRESET_PLAYTEST: &str = "game_type.preset.playtest";
    pub const MAP_NEW: &str = "map.new";
    pub const MAP_REPLACED: &str = "map.replaced";
    pub const MAP_BRING_BACK: &str = "map.bring_back";
    pub const MAP_COMPOSE: &str = "map.compose";
    pub const MAP_FORK: &str = "map.fork";
    /// The copy of a map others build from its recipe
    /// (docs/apps/studio/shared-recipes.md).
    pub const MAP_SHARE: &str = "map.share";
    /// What the open level is on the original Xbox, and its map file for this
    /// game or for that one (docs/apps/studio/xbox-export.md).
    pub const MAP_CHECK: &str = "map.check";
    pub const MAP_EXPORT: &str = "map.export";
    pub const SCENERY_PLACE: &str = "scenery.place";
    /// The data directory's Custom Maps packages: the map packages Studio
    /// made (`[package] tool = "studio"`). The game's `maps.list` lists
    /// them under Custom Maps with the tag store's community Halo 1
    /// levels, which are store levels, not packages, and not listed here.
    pub const MAPS_CUSTOM: &str = "maps.custom";
    pub const MAP_TEMPLATES: &str = "map.templates";
    pub const HISTORY_NEW: &str = "history.new";
    pub const HISTORY_START: &str = "history.start";
    pub const HISTORY_OPEN: &str = "history.open";
    pub const HISTORY_STATUS: &str = "history.status";
    pub const HISTORY_DIFF: &str = "history.diff";
    pub const HISTORY_STAGE: &str = "history.stage";
    pub const HISTORY_UNSTAGE: &str = "history.unstage";
    pub const HISTORY_COMMIT: &str = "history.commit";
    pub const HISTORY_RESTORE: &str = "history.restore";
    pub const HISTORY_LOG: &str = "history.log";
    pub const HISTORY_BRANCHES: &str = "history.branches";
    pub const HISTORY_BRANCH: &str = "history.branch";
    pub const HISTORY_SWITCH: &str = "history.switch";
    pub const MAP_REVIEW: &str = "map.review";
    pub const PLAYTEST_STATIC: &str = "playtest.static";
    pub const PLAYTEST_SIMULATION: &str = "playtest.simulation";
    pub const PLAYTEST_RUN: &str = "playtest.run";
    pub const PLAYTEST_STATUS: &str = "playtest.status";
    pub const PLAYTEST_RESULT: &str = "playtest.result";
    pub const PLAYTEST_CANCEL: &str = "playtest.cancel";
    pub const PLAYTEST_COMPARE: &str = "playtest.compare";
    pub const PLAYTEST_MATCHES: &str = "playtest.matches";
    pub const PLAYTEST_WATCH: &str = "playtest.watch";
    pub const PLAYTEST_LEVEL: &str = "playtest.level";
    pub const PLAYTEST_KINDS: &str = "playtest.kinds";
    // Clanker training (docs/apps/studio/design/training.md; api/training.rs).
    pub const TRAIN_SETUP: &str = "train.setup";
    pub const TRAIN_START: &str = "train.start";
    pub const TRAIN_PAUSE: &str = "train.pause";
    pub const TRAIN_STOP: &str = "train.stop";
    pub const TRAIN_RESUME: &str = "train.resume";
    pub const TRAIN_STATUS: &str = "train.status";
    pub const TRAIN_STEP: &str = "train.step";
    pub const TRAIN_RUNS: &str = "train.runs";
    pub const TRAIN_OPEN: &str = "train.open";
    pub const TRAIN_WATCH: &str = "train.watch";
    pub const TRAIN_SAVE: &str = "train.save";
    pub const TRAIN_UNDO: &str = "train.undo";
    pub const TRAIN_MODELS: &str = "train.models";
    pub const TRAIN_COMPARE: &str = "train.compare";
    pub const TRAIN_PLAY: &str = "train.play";

    pub const PLAYLIST_OPEN: &str = "playlist.open";
    pub const PLAYLIST_LIST: &str = "playlist.list";
    pub const PLAYLIST_GET: &str = "playlist.get";
    pub const PLAYLIST_SET: &str = "playlist.set";
    pub const PLAYLIST_ENTRY: &str = "playlist.entry";
    pub const PLAYLIST_ENTRY_VARIANT: &str = "playlist.entry_variant";
    pub const PLAYLIST_LIVE_OPEN: &str = "playlist.live.open";
    pub const PLAYLIST_LIVE_CHANGES: &str = "playlist.live.changes";
    pub const PLAYLIST_LIVE_PUBLISH: &str = "playlist.live.publish";
    pub const PLAYLIST_LIVE_RESTORE: &str = "playlist.live.restore";

    pub const COMMAND_LIST: &str = "command.list";
    pub const COMMAND_RUN: &str = "command.run";
    pub const SHELL_PANEL: &str = "shell.panel";
    pub const SHELL_MENU: &str = "shell.menu";
    pub const SHELL_MENUS: &str = "shell.menus";
    pub const SHELL_COMMAND: &str = "shell.command";
    pub const SHELL_DIALOGS: &str = "shell.dialogs";
    pub const SHELL_DIALOG: &str = "shell.dialog";
    pub const AI_ASK: &str = "ai.ask";
    pub const UI_PALETTE: &str = "ui.palette";
    pub const UI_SCREENS: &str = "ui.screens";
    pub const UI_PICK: &str = "ui.pick";
    pub const UI_EXPORT_EDITS: &str = "ui.export_edits";
    pub const UI_SETTING_ADD: &str = "ui.setting.add";
    // The Screen bench (docs/apps/studio/benches.md, "2. Screen"; api/ui_rules.rs,
    // api/ui_setting.rs).
    pub const UI_SETTING_LIST: &str = "ui.setting.list";
    pub const UI_SCREEN_NEW: &str = "ui.screen.new";
    pub const UI_FLOW: &str = "ui.flow";
    // How the screens link together (docs/apps/studio/design/menu-flow.md;
    // api/ui_flow.rs).
    pub const FLOW_GRAPH: &str = "flow.graph";
    pub const FLOW_PATH: &str = "flow.path";
    pub const FLOW_CHECK: &str = "flow.check";
    pub const FLOW_LINK: &str = "flow.link";
    pub const FLOW_OPEN: &str = "flow.open";
    pub const UI_RULE_CHECK: &str = "ui.rule.check";
    pub const UI_RULE_FIX: &str = "ui.rule.fix";
    pub const UI_PRESS: &str = "ui.press";
    pub const UI_WIDGETS: &str = "ui.widgets";
    pub const UI_RENDER: &str = "ui.render";
    pub const UI_CONSISTENCY: &str = "ui.consistency";
    pub const UI_CHECK: &str = "ui.check";
    pub const UI_COMPONENTS: &str = "ui.components";
    pub const UI_SELECT_FOLDER: &str = "ui.select_folder";
    pub const UI_SHEET: &str = "ui.sheet";
    pub const UI_SELECT: &str = "ui.select";
    pub const UI_MOVE: &str = "ui.move";
    pub const UI_SET_RECT: &str = "ui.set_rect";
    pub const UI_SET_IMAGE: &str = "ui.set_image";
    pub const UI_APPLY_EDITS: &str = "ui.apply_edits";
    pub const UI_SET_TEXT: &str = "ui.set_text";
    pub const UI_REVERT: &str = "ui.revert";
    pub const UI_UNDO: &str = "ui.undo";
    pub const UI_REDO: &str = "ui.redo";
    pub const UI_EDITS: &str = "ui.edits";
    pub const UI_SAVE: &str = "ui.save";
    pub const UI_ANIMATE: &str = "ui.animate";
    pub const UI_HIDE: &str = "ui.hide";
    pub const UI_DUPLICATE: &str = "ui.duplicate";
    pub const UI_SET_STRING: &str = "ui.set_string";
    pub const UI_SET_SKIN: &str = "ui.set_skin";

    // The one game session (docs/apps/studio/game-view.md; api/game.rs,
    // api/game_link.rs, api/preview.rs).
    pub const GAME_STATUS: &str = "game.status";
    pub const GAME_LIST: &str = "game.list";
    pub const GAME_CONNECT: &str = "game.connect";
    pub const GAME_DISCONNECT: &str = "game.disconnect";
    pub const GAME_START: &str = "game.start";
    pub const GAME_STOP: &str = "game.stop";
    // The engine edit loop (docs/apps/studio/engine-loop.md; api/rebuild.rs).
    pub const GAME_REBUILD: &str = "game.rebuild";
    pub const GAME_REBUILD_STATUS: &str = "game.rebuild.status";
    pub const GAME_REBUILD_CANCEL: &str = "game.rebuild.cancel";
    pub const GAME_DEBUG_DROP_LINK: &str = "game.debug.drop_link";
    pub const GAME_PLAY: &str = "game.play";
    pub const GAME_EDIT: &str = "game.edit";
    pub const GAME_CONTROL: &str = "game.control";
    pub const GAME_PAUSE: &str = "game.pause";
    pub const GAME_RESUME: &str = "game.resume";
    pub const GAME_POSSESSION: &str = "game.possession";
    pub const GAME_MODE: &str = "game.mode";
    pub const GAME_GRIP: &str = "game.grip";
    pub const GAME_VR: &str = "game.vr";
    // The VR bench (docs/apps/studio/game-view.md, "VR bench"; api/vr_bench.rs).
    pub const VR_BENCH_STATUS: &str = "vr.bench.status";
    pub const VR_BENCH_WEAPONS: &str = "vr.bench.weapons";
    pub const VR_BENCH_GIVE: &str = "vr.bench.give";
    pub const VR_BENCH_MIRROR: &str = "vr.bench.mirror";
    pub const VR_BENCH_SOURCE: &str = "vr.bench.source";
    pub const VR_BENCH_REPLAY: &str = "vr.bench.replay";
    pub const VR_BENCH_HOLD: &str = "vr.bench.hold";
    pub const VR_BENCH_SAVE: &str = "vr.bench.save";
    pub const VR_BENCH_AB: &str = "vr.bench.ab";
    pub const VR_BENCH_VERDICT: &str = "vr.bench.verdict";
    pub const VR_BENCH_VERDICTS: &str = "vr.bench.verdicts";
    // The VR editor (docs/apps/studio/vr-editor.md; api/vr_editor.rs).
    pub const VR_EDITOR_STATUS: &str = "vr.editor.status";
    pub const VR_EDITOR_GRAPHICS: &str = "vr.editor.graphics";
    pub const VR_EDITOR_STREAM: &str = "vr.editor.stream";
    pub const VR_EDITOR_ORBIT: &str = "vr.editor.orbit";
    pub const VR_EDITOR_WEAPON: &str = "vr.editor.weapon";
    pub const VR_EDITOR_RECORD: &str = "vr.editor.record";
    pub const VR_EDITOR_PAUSE_MENU: &str = "vr.editor.pause_menu";
    pub const VR_EDITOR_PERF: &str = "vr.editor.perf";
    // The VR page (docs/apps/studio/design/vr.md; api/vr_desk.rs).
    pub const VR_STATUS: &str = "vr.status";
    pub const VR_SHOW: &str = "vr.show";
    pub const VR_WATCH: &str = "vr.watch";
    pub const VR_FRAMES: &str = "vr.frames";
    pub const VR_FRAME: &str = "vr.frame";
    pub const VR_MEASURE: &str = "vr.measure";
    pub const VR_KEEP: &str = "vr.keep";
    pub const VR_RUNS: &str = "vr.runs";
    pub const VR_RENAME: &str = "vr.rename";
    pub const VR_DELETE: &str = "vr.delete";
    pub const VR_COMPARE: &str = "vr.compare";
    pub const VR_PACING: &str = "vr.pacing";
    pub const VR_HOLD: &str = "vr.hold";
    // What of it needs no game (api/vr_look.rs).
    pub const VR_LOOK: &str = "vr.look";
    pub const VR_COMFORT: &str = "vr.comfort";
    pub const VR_CONTROLS: &str = "vr.controls";
    pub const VR_TRIAL: &str = "vr.trial";
    pub const VR_SETTING: &str = "vr.setting";
    pub const VR_UNDO: &str = "vr.undo";
    pub const VR_SAVE: &str = "vr.save";
    pub const VR_DISCARD: &str = "vr.discard";
    pub const GAME_SETTINGS: &str = "game.settings";
    /// What needs the game, and starting it for one of them; what the
    /// renderer and the game hold and took (api/game_link.rs).
    pub const GAME_NEED: &str = "game.need";
    pub const GAME_COST: &str = "game.cost";
    pub const PLAY_STATE: &str = "play.state";
    pub const GAME_PREVIEW: &str = "game.preview";
    pub const GAME_AUDIO: &str = "game.audio";
    pub const GAME_RESULT: &str = "game.result";
    // A tag tried in the game (docs/apps/studio/design/tags.md, "Trying it
    // in the game"; api/try_it.rs).
    pub const PREVIEW_TRY: &str = "preview.try";
    pub const PREVIEW_DO: &str = "preview.do";
    pub const PREVIEW_STOP: &str = "preview.stop";
    pub const PREVIEW_STATE: &str = "preview.state";
    pub const GAME_POGO: &str = "game.pogo";
    pub const GAME_SNAPSHOT: &str = "game.snapshot";
    pub const GAME_CAMERA: &str = "game.camera";
    pub const GAME_PLACEMENT: &str = "game.placement";
    pub const GAME_WAIT_FRAME: &str = "game.wait_frame";
    // Typed tag edits sent to the paired game with its refresh, waited on
    // (docs/apps/studio/agent-api/agent-api-live.md; api/tune.rs). `tune`,
    // since the game owns `edit.*` and `live.*`.
    pub const TUNE_PLAN: &str = "tune.plan";
    pub const TUNE_APPLY: &str = "tune.apply";
    pub const TUNE_KEEP: &str = "tune.keep";
    pub const TUNE_DROP: &str = "tune.drop";

    // The Director: watch the paired Firefight game, then nudge it
    // (docs/apps/studio/director.md; api/director.rs). `start`, `act` and
    // `rate` are the owner's (api/scope.rs).
    pub const DIRECTOR_STATUS: &str = "director.status";
    pub const DIRECTOR_EXPEDITION: &str = "director.expedition";
    pub const DIRECTOR_INCURSION: &str = "director.incursion";
    pub const INCURSION_OBS: &str = "director.incursion.obs";
    pub const INCURSION_ACT: &str = "director.incursion.act";
    pub const DIRECTOR_PLANS: &str = "director.plans";
    pub const DIRECTOR_PLACES: &str = "director.places";
    pub const DIRECTOR_START: &str = "director.start";
    pub const DIRECTOR_STOP: &str = "director.stop";
    pub const DIRECTOR_OBS: &str = "director.obs";
    pub const DIRECTOR_DECISIONS: &str = "director.decisions";
    pub const DIRECTOR_ACT: &str = "director.act";
    pub const DIRECTOR_RATE: &str = "director.rate";
    pub const DIRECTOR_RUNS: &str = "director.runs";
    pub const DIRECTOR_REPLAY: &str = "director.replay";
    pub const DIRECTOR_TERRAIN: &str = "director.terrain";
    pub const DIRECTOR_SITE: &str = "director.site";
    pub const DIRECTOR_TEMPLATES: &str = "director.templates";
    pub const DIRECTOR_TEMPLATE: &str = "director.template";

    pub const MIRROR_STATUS: &str = "mirror.status";
    pub const MIRROR_PENDING: &str = "mirror.pending";
    pub const MIRROR_APPLY: &str = "mirror.apply";
    pub const MIRROR_PICK: &str = "mirror.pick";
    pub const MIRROR_AIM_SELECT: &str = "mirror.aim_select";
    pub const MIRROR_CAMERA: &str = "mirror.camera";
    pub const MIRROR_CONTROL: &str = "mirror.control";
    pub const MIRROR_PLAYER: &str = "mirror.player";
    pub const MIRROR_OBJECTS: &str = "mirror.objects";

    pub const VIEW_CAMERA: &str = "view.camera";
    pub const VIEW_LAYERS: &str = "view.layers";
    pub const VIEW_LIGHTING: &str = "view.lighting";
    pub const VIEW_OBJECT_LIGHT: &str = "view.object_light";
    pub const VIEW_OBJECT_TIME: &str = "view.object_time";
    pub const VIEW_PICK: &str = "view.pick";
    pub const VIEW_SNAPSHOT: &str = "view.snapshot";
    // The renderer alone against the game (docs/apps/studio/level-view.md).
    pub const VIEW_COMPARE_RENDERERS: &str = "view.compare_renderers";
    pub const VIEW_COMPARE_RENDERERS_STATUS: &str = "view.compare_renderers.status";
    pub const VIEW_STATS: &str = "view.stats";
    pub const VIEW_AIM: &str = "view.aim";
    // Halo 1 levels' menu pictures (docs/games/h1/level-cards.md).
    pub const CARD_LIST: &str = "card.list";
    pub const CARD_RENDER: &str = "card.render";
    // Game type markers (docs/formats/game-markers/gametype-markers.md, "Agent API").
    pub const TOOL_OPTIONS: &str = "tool.options";
    pub const TOOL_NUDGE: &str = "tool.nudge";
    pub const TOOL_DROP: &str = "tool.drop";
    pub const TOOL_FACE: &str = "tool.face";
    pub const TOOL_PLACE: &str = "tool.place";
    pub const TOOL_READOUT: &str = "tool.readout";
    // Scatter and launchers (api/place.rs; docs/apps/studio/editor-scenario.md,
    // "Scatter" and "Launchers").
    pub const PLACE_SCATTER: &str = "place.scatter";
    pub const PLACE_BRUSH: &str = "place.brush";
    pub const PLACE_LAUNCHER: &str = "place.launcher";
    pub const PLACE_SLIDE: &str = "place.slide";
    // Plants of a decorator set (app/plants.rs; editor-scenario.md, "Plants").
    pub const PLACE_PLANTS: &str = "place.plants";
    pub const PLACE_UNPLANT: &str = "place.unplant";
    // A level's own rocks (app/rocks.rs; editor-scenario.md, "Rocks").
    pub const PLACE_ROCKS: &str = "place.rocks";
    // What a level is filled from (api/palettes.rs; docs/apps/studio/level-palettes.md).
    pub const PALETTES_LIST: &str = "palettes.list";
    pub const PALETTES_SIMILAR: &str = "palettes.similar";
    pub const PALETTES_FAVOURITE: &str = "palettes.favourite";
    pub const PALETTES_SAVED: &str = "palettes.saved";
    pub const PALETTES_READ: &str = "palettes.read";
    // What Halo 1 and Halo 3 have to place (api/other_games.rs;
    // docs/apps/studio/other-games.md).
    pub const OTHER_GAMES_LIST: &str = "other_games.list";
    pub const OTHER_GAMES_TAKE: &str = "other_games.take";
    // What the game lists the open level by (api/level_picture.rs;
    // docs/apps/studio/design/level-picture.md).
    pub const LEVEL_PICTURE_GET: &str = "level.picture.get";
    pub const LEVEL_PICTURE_FRAME: &str = "level.picture.frame";
    pub const LEVEL_PICTURE_SET: &str = "level.picture.set";
    pub const LEVEL_PICTURE_WORDS: &str = "level.picture.words";
    pub const LEVEL_PICTURE_RENDER: &str = "level.picture.render";
    // The Water tool (api/water.rs; docs/apps/studio/water.md).
    pub const WATER_TOOL: &str = "water.tool";
    pub const WATER_LIST: &str = "water.list";
    pub const WATER_ADD: &str = "water.add";
    pub const WATER_SET: &str = "water.set";
    pub const WATER_REMOVE: &str = "water.remove";
    pub const WATER_LOOKS: &str = "water.looks";
    pub const WATER_APPLY: &str = "water.apply";
    // The level's own sky and water (api/level_sky.rs, api/level_water.rs;
    // docs/apps/studio/water-and-sky.md).
    pub const LEVEL_SKY_STATE: &str = "level_sky.state";
    pub const LEVEL_SKY_START: &str = "level_sky.start";
    pub const LEVEL_SKY_DO: &str = "level_sky.do";
    pub const LEVEL_SKY_WEATHER: &str = "level_sky.weather";
    pub const LEVEL_SKY_DROP: &str = "level_sky.drop";
    pub const LEVEL_SKY_PICTURE: &str = "level_sky.picture";
    pub const LEVEL_SKY_UNDO: &str = "level_sky.undo";
    // One pick for the whole look of the level (api/level_mood.rs;
    // docs/apps/studio/level-mood.md).
    pub const LEVEL_MOOD_LIST: &str = "level_mood.list";
    pub const LEVEL_MOOD_STATE: &str = "level_mood.state";
    pub const LEVEL_MOOD_SET: &str = "level_mood.set";
    pub const LEVEL_MOOD_WORDS: &str = "level_mood.words";
    pub const LEVEL_MOOD_ADJUST: &str = "level_mood.adjust";
    pub const LEVEL_MOOD_KEEP: &str = "level_mood.keep";
    pub const LEVEL_MOOD_RENAME: &str = "level_mood.rename";
    pub const LEVEL_MOOD_REMOVE: &str = "level_mood.remove";
    pub const LEVEL_MOOD_GIVE: &str = "level_mood.give";
    // Its pieces, and the game's own skies (api/skybox.rs;
    // docs/apps/studio/design/skybox.md).
    pub const SKYBOX_LIBRARY: &str = "skybox.library";
    pub const SKYBOX_OPEN: &str = "skybox.open";
    pub const SKYBOX_PIECES: &str = "skybox.pieces";
    pub const SKYBOX_ADD: &str = "skybox.add";
    pub const SKYBOX_SPLIT: &str = "skybox.split";
    pub const SKYBOX_MESH: &str = "skybox.mesh";
    pub const SKYBOX_RENDER: &str = "skybox.render";
    pub const SKYBOX_PICK: &str = "skybox.pick";
    pub const SKYBOX_CHECK: &str = "skybox.check";
    // Its list, as the Sky tool has it (app/sky_list.rs).
    pub const SKYBOX_LIST: &str = "skybox.list";
    pub const SKYBOX_SELECT: &str = "skybox.select";
    pub const SKYBOX_ARRANGE: &str = "skybox.arrange";
    pub const SKYBOX_TURN: &str = "skybox.turn";
    pub const SKYBOX_COPY: &str = "skybox.copy";
    pub const SKYBOX_PASTE: &str = "skybox.paste";
    // One layer by its numbers, and a sky taken whole or in part
    // (app/sky_place.rs).
    pub const SKYBOX_LAYER: &str = "skybox.layer";
    pub const SKYBOX_PUT: &str = "skybox.put";
    pub const SKYBOX_SIZE: &str = "skybox.size";
    pub const SKYBOX_FACE: &str = "skybox.face";
    pub const SKYBOX_TAKE: &str = "skybox.take";
    pub const SKYBOX_MINE: &str = "skybox.mine";
    // What its screen shows (app/sky_screen.rs).
    pub const SKYBOX_VIEW: &str = "skybox.view";
    pub const LEVEL_WATER_STATE: &str = "level_water.state";
    pub const LEVEL_WATER_DO: &str = "level_water.do";
    // The level's air and mist (api/fog.rs; docs/apps/studio/design/fog.md).
    pub const FOG_STATE: &str = "fog.state";
    pub const FOG_PRESET: &str = "fog.preset";
    pub const FOG_AIR: &str = "fog.air";
    pub const FOG_MIST: &str = "fog.mist";
    pub const FOG_PLACE: &str = "fog.place";
    pub const FOG_FILL: &str = "fog.fill";
    pub const FOG_BRUSH: &str = "fog.brush";
    pub const FOG_ORDER: &str = "fog.order";
    pub const FOG_VIEW: &str = "fog.view";
    // Ground and Paint (api/terrain.rs; docs/apps/studio/ground.md).
    pub const TERRAIN_STATE: &str = "terrain.state";
    pub const TERRAIN_AT: &str = "terrain.at";
    pub const TERRAIN_NEW: &str = "terrain.new";
    pub const TERRAIN_TAKE_PLATE: &str = "terrain.take_plate";
    pub const TERRAIN_BUILD: &str = "terrain.build";
    pub const TERRAIN_DO: &str = "terrain.do";
    pub const TERRAIN_CAVE: &str = "terrain.cave";
    pub const TERRAIN_RESIZE: &str = "terrain.resize";
    pub const TERRAIN_ADJUST: &str = "terrain.adjust";
    pub const TERRAIN_AGAIN: &str = "terrain.again";
    pub const TERRAIN_LOOK: &str = "terrain.look";
    pub const TERRAIN_UNDO: &str = "terrain.undo";
    pub const TERRAIN_STOP: &str = "terrain.stop";
    pub const TERRAIN_TOOL: &str = "terrain.tool";
    // The Path tool (api/path.rs; docs/tools/path-array/studio-path-tool.md).
    pub const PATH_TOOL: &str = "path.tool";
    pub const PATH_LIST: &str = "path.list";
    pub const PATH_PREVIEW: &str = "path.preview";
    pub const PATH_ADD: &str = "path.add";
    pub const PATH_SET: &str = "path.set";
    pub const PATH_REMOVE: &str = "path.remove";
    pub const PATH_BAKE: &str = "path.bake";

    pub const MARKERS_LIST: &str = "markers.list";
    pub const MARKERS_RENDER: &str = "markers.render";
    pub const MARKERS_AREA_SET: &str = "markers.area.set";
    pub const MARKERS_AREA_CONVERT: &str = "markers.area.convert";
    // Forge block-out pieces (docs/extensions/forge/forge-blockout.md, "Interfaces").
    pub const BLOCKOUT_RENDER: &str = "blockout.render";
    pub const BLOCKOUT_DESCRIBE: &str = "blockout.describe";
    // Block-out and sketch to terrain (docs/apps/studio/blockout.md, "Interfaces").
    pub const BLOCKOUT_GAUGES: &str = "blockout.gauges";
    pub const BLOCKOUT_MEASURE: &str = "blockout.measure";
    pub const BLOCKOUT_GET: &str = "blockout.get";
    pub const BLOCKOUT_BUILD: &str = "blockout.build";
    pub const STRUCTURE_IMPORT: &str = "structure.import";
    pub const STRUCTURE_GET: &str = "structure.get";
    pub const STRUCTURE_EXPORT: &str = "structure.export";
    // Structures of the player's pack (docs/apps/studio/structure-pack.md, "In a level").
    pub const STRUCTURE_PACK: &str = "structure.pack";
    pub const STRUCTURE_PLACED: &str = "structure.placed";
    pub const STRUCTURE_PLACE: &str = "structure.place";
    pub const STRUCTURE_LEVELS: &str = "structure.levels";
    pub const STRUCTURE_SLICE: &str = "structure.slice";
    pub const STRUCTURE_EDGES: &str = "structure.edges";
    pub const STRUCTURE_JOIN: &str = "structure.join";
    pub const STRUCTURE_LIMITS: &str = "structure.limits";
    // What goes between two things of a map (docs/apps/studio/whole-levels.md, "Join").
    pub const JOIN_LOOK: &str = "join.look";
    pub const JOIN_STRAIGHT: &str = "join.straight";
    pub const JOIN_CHECK: &str = "join.check";
    pub const JOIN_MAKE: &str = "join.make";
    pub const JOIN_RESULT: &str = "join.result";
    pub const JOIN_STOP: &str = "join.stop";
    pub const JOIN_KEEP: &str = "join.keep";
    // Buildings made of whole structures (docs/apps/studio/building-tool.md, "In Studio").
    pub const BUILDING_STYLES: &str = "building.styles";
    pub const BUILDING_OFFER: &str = "building.offer";
    pub const BUILDING_OPEN: &str = "building.open";
    pub const BUILDING_HANDLES: &str = "building.handles";
    pub const BUILDING_PARTS: &str = "building.parts";
    pub const BUILDING_STEP: &str = "building.step";
    pub const BUILDING_FITS: &str = "building.fits";
    pub const BUILDING_CHECKS: &str = "building.checks";
    pub const BUILDING_PLACE: &str = "building.place";
    pub const BUILDING_SAVE: &str = "building.save";
    pub const BUILDING_GET: &str = "building.get";
    // Buildings made of single pieces ("From single pieces").
    pub const BUILDING_BEGIN: &str = "building.begin";
    pub const BUILDING_PICK: &str = "building.pick";
    pub const BUILDING_PIECES: &str = "building.pieces";
    pub const BUILDING_KEEP: &str = "building.keep";
    pub const BUILDING_REMOVE: &str = "building.remove";
    pub const BUILDING_CHANGE: &str = "building.change";
    pub const BUILDING_FILL: &str = "building.fill";
    pub const BLOCKOUT_MODE: &str = "blockout.mode";
    pub const BLOCKOUT_ADD: &str = "blockout.add";
    pub const BLOCKOUT_SET: &str = "blockout.set";
    pub const BLOCKOUT_REMOVE: &str = "blockout.remove";
    pub const BLOCKOUT_PLACE: &str = "blockout.place";
    pub const BLOCKOUT_GROUP: &str = "blockout.group";
    pub const BLOCKOUT_MOVE: &str = "blockout.move";
    // The plan and its proposals (docs/apps/studio/blockout.md, "Sketch to terrain").
    pub const PLAN_GET: &str = "plan.get";
    pub const PLAN_SET: &str = "plan.set";
    pub const PLAN_CHECK: &str = "plan.check";
    pub const PLAN_GENERATE: &str = "plan.generate";
    pub const PLAN_RESULT: &str = "plan.result";
    pub const PLAN_ACCEPT: &str = "plan.accept";
    pub const PLAN_DISCARD: &str = "plan.discard";
    // The Plan bench's draft: a calibrated sketch and staged marks
    // (docs/apps/studio/concepts.md, "Flow 1: sketch to block-out").
    pub const PLAN_UNDERLAY: &str = "plan.underlay";
    pub const PLAN_SKETCH: &str = "plan.sketch";
    pub const PLAN_DRAFT: &str = "plan.draft";
    pub const PLAN_PLACE: &str = "plan.place";
    // Block-out to concepts (docs/apps/studio/concepts.md, "Flow 2"; api/concepts.rs).
    pub const CONCEPT_ESTIMATE: &str = "concept.estimate";
    pub const CONCEPT_GENERATE: &str = "concept.generate";
    pub const CONCEPT_RESULT: &str = "concept.result";
    pub const CONCEPT_CANCEL: &str = "concept.cancel";
    // Chosen concept to look (docs/apps/studio/concepts.md, "Flow 3"; api/look.rs).
    pub const LOOK_MEASURE: &str = "look.measure";
    pub const LOOK_SUGGEST: &str = "look.suggest";
    pub const LOOK_DRAFT: &str = "look.draft";
    pub const LOOK_GENERATE: &str = "look.generate";
    pub const LOOK_RESULT: &str = "look.result";
    pub const LOOK_ACCEPT: &str = "look.accept";
    pub const LOOK_DISCARD: &str = "look.discard";
    pub const CONCEPT_SETTLE: &str = "concept.settle";
    // Picking a BSP area (docs/tools/mesh-edit/modeling.md, "Picking an area").
    pub const AREA_LIST: &str = "area.list";
    pub const AREA_SELECT: &str = "area.select";
    pub const AREA_MODE: &str = "area.mode";
    pub const AREA_HOVER: &str = "area.hover";
    // The BSP the paired game renders (docs/apps/studio/bsp-editing.md, "The rendered BSP").
    pub const AREA_MAP: &str = "area.map";
    pub const AREA_RENDERED: &str = "area.rendered";
    pub const AREA_RENDER: &str = "area.render";
    // Interaction: the one clipboard, drops and the shortcut table
    // (docs/apps/studio/studio-redesign.md, "Interaction").
    pub const CLIPBOARD_GET: &str = "clipboard.get";
    pub const CLIPBOARD_COPY: &str = "clipboard.copy";
    pub const CLIPBOARD_CUT: &str = "clipboard.cut";
    pub const CLIPBOARD_PASTE: &str = "clipboard.paste";
    pub const CLIPBOARD_DUPLICATE: &str = "clipboard.duplicate";
    pub const CLIPBOARD_CLEAR: &str = "clipboard.clear";
    pub const DROP_CHECK: &str = "drop.check";
    pub const DROP_APPLY: &str = "drop.apply";
    pub const SHORTCUT_LIST: &str = "shortcut.list";
    pub const SHORTCUT_SHOW: &str = "shortcut.show";
    pub const GEOMETRY_LIST: &str = "geometry.list";
    pub const GEOMETRY_OPEN: &str = "geometry.open";
    pub const GEOMETRY_CLOSE: &str = "geometry.close";
    pub const GEOMETRY_READ: &str = "geometry.read";
    pub const GEOMETRY_CHECK: &str = "geometry.check";
    pub const GEOMETRY_LOWER_LODS: &str = "geometry.lower_lods";
    pub const GEOMETRY_COLLISION_ADD_BOX: &str = "geometry.collision.add_box";
    pub const GEOMETRY_COLLISION_CLEAR: &str = "geometry.collision.clear";
    pub const MESH_MODE: &str = "mesh.mode";
    pub const MESH_SELECT: &str = "mesh.select";
    pub const MESH_UV_GET: &str = "mesh.uv.get";
    pub const MESH_UV_PROJECT: &str = "mesh.uv.project";
    pub const MESH_UV_TRANSFORM: &str = "mesh.uv.transform";
    pub const MESH_UV_UNWRAP: &str = "mesh.uv.unwrap";
    pub const MESH_RETOPO: &str = "mesh.retopo";
    pub const MESH_TRANSFORM: &str = "mesh.transform";
    pub const MESH_OPS: &str = "mesh.ops";
    pub const MESH_APPLY: &str = "mesh.apply";
    pub const MESH_SCULPT: &str = "mesh.sculpt";
    // A render model's mesh (docs/apps/studio/model-editor.md, "Agent API").
    pub const MESH_OPEN: &str = "mesh.open";
    pub const MESH_OP: &str = "mesh.op";
    pub const MESH_STATS: &str = "mesh.stats";
    pub const MESH_SAVE: &str = "mesh.save";

    // The level editor's BSP tab: the structure's own geometry in the World
    // (docs/apps/studio/bsp-editing.md).
    pub const BSP_MESH_STATE: &str = "bsp.mesh.state";
    pub const BSP_MESH_PICK: &str = "bsp.mesh.pick";
    pub const BSP_MESH_SELECT: &str = "bsp.mesh.select";
    pub const BSP_MESH_OP: &str = "bsp.mesh.op";
    pub const BSP_MESH_REBUILD_COLLISION: &str = "bsp.mesh.rebuild_collision";
    pub const BSP_MESH_UNDO: &str = "bsp.mesh.undo";
    pub const BSP_MESH_SAVE: &str = "bsp.mesh.save";
    // BSP surgery (docs/apps/studio/bsp-surgery.md).
    pub const BSP_MESH_SELECT_CONNECTED: &str = "bsp.mesh.select_connected";
    pub const BSP_MESH_JOIN: &str = "bsp.mesh.join";
    pub const BSP_MESH_SNIP: &str = "bsp.mesh.snip";
    pub const BSP_MESH_TRANSFORM: &str = "bsp.mesh.transform";
    pub const BSP_MESH_SEALED: &str = "bsp.mesh.sealed";
    pub const BSP_MESH_SETTLE: &str = "bsp.mesh.settle";

    // The whole BSP as one editable mesh (docs/apps/studio/bsp-editing.md,
    // "The whole BSP"). Undo and save are `bsp.mesh.undo` and `bsp.mesh.save`.
    pub const BSP_WHOLE_OPEN: &str = "bsp.whole.open";
    pub const BSP_WHOLE_CLOSE: &str = "bsp.whole.close";
    pub const BSP_WHOLE_STATE: &str = "bsp.whole.state";
    pub const BSP_WHOLE_PICK: &str = "bsp.whole.pick";
    pub const BSP_WHOLE_SELECT: &str = "bsp.whole.select";
    pub const BSP_WHOLE_OP: &str = "bsp.whole.op";
    pub const BSP_WHOLE_SHAPE: &str = "bsp.whole.shape";
    pub const BSP_WHOLE_DRAG: &str = "bsp.whole.drag";
    pub const BSP_WHOLE_DRAG_END: &str = "bsp.whole.drag_end";
    pub const BSP_WHOLE_KEY: &str = "bsp.whole.key";
    pub const BSP_WHOLE_MATERIALS: &str = "bsp.whole.materials";
    pub const BSP_WHOLE_PAINT: &str = "bsp.whole.paint";
    pub const BSP_WHOLE_BUILD: &str = "bsp.whole.build";
    pub const BSP_WHOLE_CHECK: &str = "bsp.whole.check";

    // The Textures tool (docs/tools/mesh-edit/modeling.md, "Texture editing").
    pub const BITMAP_LIST: &str = "bitmap.list";
    pub const BITMAP_READ: &str = "bitmap.read";
    pub const BITMAP_EXPORT: &str = "bitmap.export";
    pub const BITMAP_IMPORT: &str = "bitmap.import";
    pub const BITMAP_PAINT: &str = "bitmap.paint";
    pub const BITMAP_FILL: &str = "bitmap.fill";
    pub const BITMAP_ADJUST: &str = "bitmap.adjust";
    pub const BITMAP_PIXELS: &str = "bitmap.pixels";
    pub const BITMAP_RESHAPE: &str = "bitmap.reshape";
    pub const BITMAP_SPANS: &str = "bitmap.spans";
    pub const BITMAP_IMAGE_ADD: &str = "bitmap.image.add";
    pub const BITMAP_IMAGE_RESIZE: &str = "bitmap.image.resize";
    pub const BITMAP_SEQUENCE_ADD: &str = "bitmap.sequence.add";
    pub const BITMAP_SEQUENCE_SET: &str = "bitmap.sequence.set";
    pub const BITMAP_SPRITES: &str = "bitmap.sprites";
    pub const BITMAP_SPRITE_ADD: &str = "bitmap.sprite.add";
    pub const BITMAP_SPRITE_SET: &str = "bitmap.sprite.set";
    pub const BITMAP_SPRITE_REMOVE: &str = "bitmap.sprite.remove";
    pub const BITMAP_CHANNEL_COPY: &str = "bitmap.channel_copy";
    pub const BITMAP_TURN: &str = "bitmap.turn";
    // The Bitmaps tab's editor (docs/apps/studio/texture-editor.md).
    pub const BITMAP_MOVE: &str = "bitmap.move";
    pub const BITMAP_ADJUST_PREVIEW: &str = "bitmap.adjust.preview";
    pub const BITMAP_SAVE: &str = "bitmap.save";
    /// The level's own pictures in other colours (docs/tools/workspace/level-colours.md).
    pub const BITMAP_RECOLOUR: &str = "bitmap.recolour";

    // Image generation (docs/apps/studio/agent-api/agent-api.md, "Generating images").
    pub const IMAGE_GENERATE: &str = "image.generate";
    pub const IMAGE_EDIT: &str = "image.edit";
    pub const IMAGE_VARIATIONS: &str = "image.variations";
    pub const IMAGE_RESULT: &str = "image.result";
    pub const IMAGE_APPLY: &str = "image.apply";
    pub const IMAGE_ACCEPT: &str = "image.accept";
    pub const IMAGE_DISCARD: &str = "image.discard";
    pub const IMAGE_STOP: &str = "image.stop";
    pub const IMAGE_REFIT: &str = "image.refit";
    // Asset makers (docs/apps/studio/asset-makers.md; api/asset_maker.rs).
    pub const MAKE_STAGE: &str = "make.stage";
    pub const MAKE_KINDS: &str = "make.kinds";
    pub const MAKE_PICTURE_OPEN: &str = "make.picture.open";
    pub const MAKE_PICTURE_DRAFT: &str = "make.picture.draft";
    pub const MAKE_PICTURE_REFERENCE_ADD: &str = "make.picture.reference.add";
    pub const MAKE_PICTURE_REFERENCE_SET: &str = "make.picture.reference.set";
    pub const MAKE_PICTURE_QUOTE: &str = "make.picture.quote";
    pub const MAKE_PICTURE_START: &str = "make.picture.start";
    pub const MAKE_PICTURE_RESULT: &str = "make.picture.result";
    pub const MAKE_PICTURE_PICK: &str = "make.picture.pick";
    pub const MAKE_PICTURE_STOP: &str = "make.picture.stop";
    pub const MAKE_PICTURE_MORE: &str = "make.picture.more";
    pub const MAKE_PICTURE_KEEP: &str = "make.picture.keep";
    pub const MAKE_LIKE: &str = "make.like";
    pub const MAKE_LIKE_RESULT: &str = "make.like.result";
    pub const MAKE_LIKE_KEEP: &str = "make.like.keep";
    pub const MAKE_CODE_ASK: &str = "make.code.ask";
    pub const MAKE_CODE_PARAMS: &str = "make.code.params";
    pub const MAKE_CODE_RUN: &str = "make.code.run";
    pub const MAKE_CODE_RESULT: &str = "make.code.result";
    pub const MAKE_CODE_KEEP: &str = "make.code.keep";
    // Reviews (docs/apps/studio/agent-api/agent-api.md, "Reviews"; api/review.rs).
    pub const REVIEW_ADD: &str = "review.add";
    pub const REVIEW_LIST: &str = "review.list";
    pub const REVIEW_GET: &str = "review.get";
    pub const REVIEW_RESOLVE: &str = "review.resolve";
    pub const REVIEW_WAIT: &str = "review.wait";

    // The visual bible's reference cards (docs/apps/studio/visual-bible.md; api/reference.rs).
    pub const REFERENCE_LIST: &str = "reference.list";
    pub const REFERENCE_READ: &str = "reference.read";
    pub const REFERENCE_CHECK: &str = "reference.check";
    pub const REFERENCE_CAPTURE: &str = "reference.capture";
    pub const REFERENCE_SAMPLE: &str = "reference.sample";
    pub const REFERENCE_MEASURE: &str = "reference.measure";
    pub const REFERENCE_BRIEF: &str = "reference.brief";
    pub const REFERENCE_SOURCES: &str = "reference.sources";
    // The encyclopedia of Halo design (api/reference/encyclopedia.rs).
    pub const REFERENCE_ARTICLES: &str = "reference.articles";
    pub const REFERENCE_ARTICLE: &str = "reference.article";
    pub const REFERENCE_ARTICLES_CHECK: &str = "reference.articles.check";
    /// Each material's surface area, for the visual bible (api/reference.rs).
    pub const GEOMETRY_SURVEY: &str = "geometry.survey";

    // The Scripts tool (docs/apps/studio/rich-editors.md, "Scripts").
    // The Recordings tool (docs/apps/studio/rich-editors.md, "Recordings").
    pub const RECORDING_LIST: &str = "recording.list";
    pub const RECORDING_READ: &str = "recording.read";
    pub const RECORDING_PLAY: &str = "recording.play";
    pub const RECORDING_PATH: &str = "recording.path";
    pub const RECORDING_WRITE: &str = "recording.write";
    pub const RECORDING_REMOVE: &str = "recording.remove";
    pub const RECORDING_UNDO: &str = "recording.undo";
    /// A recording played in the paired game against the open map's stream
    /// (docs/apps/studio/cinematics.md, "Checks against the game").
    pub const RECORDING_CHECK: &str = "recording.check";
    // The Cinematics panel (docs/apps/studio/cinematics.md).
    pub const CINEMATIC_LIST: &str = "cinematic.list";
    pub const CINEMATIC_READ: &str = "cinematic.read";
    pub const CINEMATIC_PLAY: &str = "cinematic.play";
    pub const CINEMATIC_STOP: &str = "cinematic.stop";
    pub const CINEMATIC_SCRUB: &str = "cinematic.scrub";
    pub const CINEMATIC_POINT_SET: &str = "cinematic.point.set";
    pub const CINEMATIC_UNDO: &str = "cinematic.undo";
    // The timeline's skim and markers, and the stage's shot camera
    // (docs/apps/studio/cinematics.md, "Skim", "Markers", "Live in a frame").
    pub const CINEMATIC_SKIM: &str = "cinematic.skim";
    pub const CINEMATIC_MARKERS: &str = "cinematic.markers";
    pub const CINEMATIC_MARKER_ADD: &str = "cinematic.marker.add";
    pub const CINEMATIC_MARKER_SET: &str = "cinematic.marker.set";
    pub const CINEMATIC_MARKER_REMOVE: &str = "cinematic.marker.remove";
    pub const CINEMATIC_STAGE: &str = "cinematic.stage";
    pub const CINEMATIC_VIEW: &str = "cinematic.view";
    // Package cinematics: points, flags and titles added and removed
    // (docs/apps/studio/cinematics.md, "Package cinematics").
    pub const CINEMATIC_POINT_ADD: &str = "cinematic.point.add";
    pub const CINEMATIC_POINT_REMOVE: &str = "cinematic.point.remove";
    pub const CINEMATIC_FLAG_ADD: &str = "cinematic.flag.add";
    pub const CINEMATIC_FLAG_SET: &str = "cinematic.flag.set";
    pub const CINEMATIC_FLAG_REMOVE: &str = "cinematic.flag.remove";
    pub const CINEMATIC_TITLE_SET: &str = "cinematic.title.set";
    pub const CINEMATIC_TITLE_REMOVE: &str = "cinematic.title.remove";
    // The Encounters editor (docs/apps/studio/encounters.md).
    pub const ENCOUNTERS_LIST: &str = "encounters.list";
    pub const ENCOUNTERS_SELECT: &str = "encounters.select";
    pub const ENCOUNTERS_EDIT: &str = "encounters.edit";
    pub const ENCOUNTERS_CHECK: &str = "encounters.check";
    pub const ENCOUNTERS_LIVE: &str = "encounters.live";
    // The Creature tool: flocks and herds (docs/apps/studio/creatures.md).
    pub const CREATURE_LIST: &str = "creature.list";
    pub const CREATURE_KINDS: &str = "creature.kinds";
    pub const CREATURE_SELECT: &str = "creature.select";
    pub const CREATURE_EDIT: &str = "creature.edit";
    pub const CREATURE_TOOL: &str = "creature.tool";
    // The Event tool (docs/apps/studio/events.md).
    pub const EVENTS_LIST: &str = "events.list";
    pub const EVENTS_SELECT: &str = "events.select";
    pub const EVENTS_EDIT: &str = "events.edit";
    pub const EVENTS_TRY: &str = "events.try";
    // Set pieces: a cutscene as shots, actors, lines and calls
    // (docs/apps/studio/cinematics.md, "Set pieces").
    pub const CINE_READ: &str = "cine.read";
    pub const CINE_SET: &str = "cine.set";
    pub const CINE_NEW: &str = "cine.new";
    pub const CINE_SAVE: &str = "cine.save";
    pub const CINE_SHOT_IMPORT: &str = "cine.shot.import";
    // A package cinematic's timeline (docs/tools/cine-edit/cinematic-timeline.md).
    pub const CINE_TIMELINE: &str = "cine.timeline";
    pub const CINE_EDIT: &str = "cine.edit";
    pub const CINE_ABOUT: &str = "cine.about";
    pub const CINE_FILL: &str = "cine.fill";
    pub const CINE_PICK: &str = "cine.pick";
    pub const CINE_MINE: &str = "cine.mine";
    pub const CINE_SHOT_HERE: &str = "cine.shot.here";
    pub const CINE_MOUTH: &str = "cine.mouth";
    pub const CINE_PEOPLE: &str = "cine.people";
    // Camera tracks (`trak`): read, edit, seed, import, check, assign, the
    // editor's selection and pitch, and the paired game's preview
    // (docs/apps/studio/camera-tracks.md).
    pub const CAMERA_TRACK_READ: &str = "camera_track.read";
    pub const CAMERA_TRACK_SET: &str = "camera_track.set";
    pub const CAMERA_TRACK_NEW: &str = "camera_track.new";
    pub const CAMERA_TRACK_IMPORT: &str = "camera_track.import";
    pub const CAMERA_TRACK_CHECK: &str = "camera_track.check";
    pub const CAMERA_TRACK_ASSIGN: &str = "camera_track.assign";
    pub const CAMERA_TRACK_SELECT: &str = "camera_track.select";
    pub const CAMERA_TRACK_SCRUB: &str = "camera_track.scrub";
    pub const CAMERA_TRACK_PREVIEW: &str = "camera_track.preview";
    // The main menu's screens as elements (docs/apps/studio/main-menu.md).
    pub const MENU_READ: &str = "menu.read";
    pub const MENU_SET: &str = "menu.set";
    pub const MENU_SCENE: &str = "menu.scene";
    // Films & Screenshots (docs/apps/studio/films.md).
    pub const FILMS_LIST: &str = "films.list";
    pub const FILM_OPEN: &str = "film.open";
    pub const FILM_CONTROL: &str = "film.control";
    pub const SCREENSHOTS_LIST: &str = "screenshots.list";
    // Theater's saved clips of a film (docs/apps/studio/films.md, "Clips").
    pub const FILMS_CLIPS_LIST: &str = "films.clips.list";
    pub const FILMS_CLIPS_OPEN: &str = "films.clips.open";
    pub const FILMS_CLIPS_ADD: &str = "films.clips.add";
    pub const FILMS_CLIPS_RENAME: &str = "films.clips.rename";
    pub const FILMS_CLIPS_TRIM: &str = "films.clips.trim";
    pub const FILMS_CLIPS_DELETE: &str = "films.clips.delete";
    // The Captures page (docs/apps/studio/design/captures.md).
    pub const FILMS_PAGE: &str = "films.page";
    // Cursors and buttons, the selected package's pointer and controller sets.
    pub const CONTROLS_LIST: &str = "controls.list";
    pub const CONTROLS_OPEN: &str = "controls.open";
    pub const CONTROLS_READ: &str = "controls.read";
    pub const CONTROLS_NEW: &str = "controls.new";
    pub const CONTROLS_SET: &str = "controls.set";
    pub const CONTROLS_DELETE: &str = "controls.delete";
    pub const CONTROLS_UNDO: &str = "controls.undo";
    pub const CONTROLS_DISCARD: &str = "controls.discard";
    pub const CONTROLS_PREVIEW: &str = "controls.preview";
    pub const CONTROLS_SAVE: &str = "controls.save";

    // The Font editor (docs/apps/studio/fonts.md).
    pub const FONT_LIST: &str = "font.list";
    pub const FONT_READ: &str = "font.read";
    pub const FONT_GLYPH_SET: &str = "font.glyph.set";
    pub const FONT_IMPORT: &str = "font.import";
    pub const FONT_SAVE: &str = "font.save";

    pub const SCRIPT_LIST: &str = "script.list";
    pub const SCRIPT_SOURCE: &str = "script.source";
    pub const SCRIPT_TEXT: &str = "script.text";
    pub const SCRIPT_REPLACE: &str = "script.replace";
    pub const SCRIPT_REPLACE_ALL: &str = "script.replace_all";
    pub const SCRIPT_RENAME: &str = "script.rename";
    pub const SCRIPT_AT: &str = "script.at";
    pub const SCRIPT_FOLLOW: &str = "script.follow";
    pub const SCRIPT_USES: &str = "script.uses";
    pub const SCRIPT_BUILTINS: &str = "script.builtins";
    pub const SCRIPT_DOC: &str = "script.doc";
    pub const SCRIPT_EXTERNAL: &str = "script.external";
    pub const SCRIPT_WORKING: &str = "script.working";
    pub const SCRIPT_COMPILE: &str = "script.compile";
    pub const SCRIPT_UNDO: &str = "script.undo";
    pub const SCRIPT_EVAL: &str = "script.eval";
    pub const SCRIPT_SWAP: &str = "script.swap";
    pub const SCRIPT_LIVE: &str = "script.live";
    pub const SCRIPT_RUN: &str = "script.run";
    pub const SCRIPT_STOPS: &str = "script.stops";
    pub const SCRIPT_STEP: &str = "script.step";

    // The game type script editor (docs/apps/studio/design/game-types.md).
    pub const RULES_OPEN: &str = "rules.open";
    pub const RULES_GET: &str = "rules.get";
    pub const RULES_VIEW: &str = "rules.view";
    pub const RULES_SET: &str = "rules.set";
    pub const RULES_SAVE: &str = "rules.save";
    pub const RULES_FORMAT: &str = "rules.format";
    pub const RULES_RELOAD: &str = "rules.reload";
    pub const RULES_LIVE: &str = "rules.live";
    pub const RULES_EXTERNAL: &str = "rules.external";
    pub const RULES_RUN: &str = "rules.run";
    pub const RULES_OPTIONS: &str = "rules.options";
    pub const RULES_OPTION_SET: &str = "rules.option.set";
    pub const RULES_SETTING_SET: &str = "rules.setting.set";
    pub const RULES_SCENARIOS: &str = "rules.scenarios";
    pub const RULES_SCENARIOS_RUN: &str = "rules.scenarios.run";
    pub const RULES_SCENARIOS_KEEP: &str = "rules.scenarios.keep";
    pub const RULES_AT: &str = "rules.at";
    pub const RULES_RENAME: &str = "rules.rename";
    pub const RULES_FIX: &str = "rules.fix";
    pub const RULES_STEPS: &str = "rules.steps";
    pub const RULES_STEP: &str = "rules.step";

    // Model poses (docs/apps/studio/agent-api/agent-api.md, "Model poses"; the M1 slice
    // of docs/apps/studio/rich-editors.md): a `jmad` tag's animations listed
    // and one posed on the model that uses it.
    pub const ANIM_LIST: &str = "anim.list";
    pub const ANIM_POSE: &str = "anim.pose";
    // The animation editor, read (AN1 of docs/apps/studio/studio-redesign.md):
    // one animation's channels as keys, and the events it declares.
    pub const ANIM_READ: &str = "anim.read";
    // In-memory animation documents (AN3).
    pub const ANIM_NEW: &str = "anim.new";
    pub const ANIM_DUPLICATE: &str = "anim.duplicate";
    pub const ANIM_KEY: &str = "anim.key";
    pub const ANIM_CHECK: &str = "anim.check";
    pub const ANIM_SAVE: &str = "anim.save";
    pub const ANIM_RETARGET: &str = "anim.retarget";
    pub const ANIM_IMPORT: &str = "anim.import";
    // Rig and pose authoring on a document (docs/apps/studio/animation-editor.md).
    pub const ANIM_NODES: &str = "anim.nodes";
    pub const ANIM_KEY_POSE: &str = "anim.key_pose";
    pub const ANIM_KEYS: &str = "anim.keys";
    // A graph's sets, states, transitions and events
    // (docs/tools/anim-edit/animation-documents.md).
    pub const ANIM_GRAPH: &str = "anim.graph";
    pub const ANIM_GRAPH_FIND: &str = "anim.graph.find";
    pub const ANIM_GRAPH_CLIP: &str = "anim.graph.clip";
    pub const ANIM_GRAPH_EDIT: &str = "anim.graph.edit";
    // Time, loop, mirror, foot lock and layers of an open document.
    pub const ANIM_CLIP_EDIT: &str = "anim.clip.edit";
    pub const ANIM_CLIP_LAYERS: &str = "anim.clip.layers";
    // What the Clip screen shows, and what is done there.
    pub const CLIP_VIEW: &str = "clip.view";
    pub const CLIP_DO: &str = "clip.do";
    // Mouth shapes, a line's keys and the clip they make.
    pub const ANIM_MOUTH_SHAPES: &str = "anim.mouth.shapes";
    pub const ANIM_MOUTH_AUTO: &str = "anim.mouth.auto";
    pub const ANIM_MOUTH_KEYS: &str = "anim.mouth.keys";
    pub const ANIM_MOUTH_CLIP: &str = "anim.mouth.clip";
    // A render model's bones, markers and weights (the same page).
    pub const RIG_READ: &str = "rig.read";
    pub const RIG_BONES: &str = "rig.bones";
    pub const RIG_BIND: &str = "rig.bind";
    pub const RIG_PAINT: &str = "rig.paint";
    pub const RIG_WEIGHTS: &str = "rig.weights";
    pub const RIG_MARKERS: &str = "rig.markers";
    // The Pose page (api/pose.rs; docs/apps/studio/pose-studio.md): a
    // character of the map posed bone by bone, its mouth by hand or by a
    // sound, presets, mirror, and the stage drawn.
    pub const POSE_OPEN: &str = "pose.open";
    pub const POSE_GET: &str = "pose.get";
    pub const POSE_SET: &str = "pose.set";
    pub const POSE_RESET: &str = "pose.reset";
    pub const POSE_MIRROR: &str = "pose.mirror";
    pub const POSE_UNDO: &str = "pose.undo";
    pub const POSE_PRESETS: &str = "pose.presets";
    pub const POSE_PRESET_SAVE: &str = "pose.preset.save";
    pub const POSE_PRESET_APPLY: &str = "pose.preset.apply";
    pub const POSE_PRESET_DELETE: &str = "pose.preset.delete";
    pub const POSE_CLIPS: &str = "pose.clips";
    pub const POSE_CLIP_APPLY: &str = "pose.clip.apply";
    pub const POSE_ANIMATION_SAVE: &str = "pose.animation.save";
    pub const POSE_MOUTH: &str = "pose.mouth";
    pub const POSE_BROW: &str = "pose.brow";
    pub const POSE_CURL: &str = "pose.curl";
    pub const POSE_BLINK: &str = "pose.blink";
    pub const POSE_LIPSYNC: &str = "pose.lipsync";
    pub const POSE_RENDER: &str = "pose.render";
    pub const POSE_CHARACTERS: &str = "pose.characters";
    pub const POSE_THUMBNAIL: &str = "pose.thumbnail";
    pub const POSE_IK: &str = "pose.ik";
    pub const POSE_LOOK: &str = "pose.look";
    pub const POSE_SELECT: &str = "pose.select";
    pub const POSE_CAMERA: &str = "pose.camera";
    pub const POSE_PANEL: &str = "pose.panel";
    pub const POSE_MATCH: &str = "pose.match";
    pub const POSE_LIGHTS: &str = "pose.lights";
    pub const POSE_LIGHT: &str = "pose.light";
    pub const POSE_BACKGROUND: &str = "pose.background";
    pub const POSE_SKIES: &str = "pose.skies";
    pub const POSE_SPOTS: &str = "pose.spots";
    pub const POSE_SPOT_SAVE: &str = "pose.spot.save";
    // The Model tab (docs/apps/studio/model-tab.md): a model's variants
    // and picks, its animations (inherited ones too) played on it, and
    // clips ported from another graph.
    pub const MODEL_SETUP_READ: &str = "model.setup.read";
    pub const MODEL_SETUP_SET: &str = "model.setup.set";
    pub const MODEL_DAMAGE_READ: &str = "model.damage.read";
    pub const MODEL_DAMAGE_SET: &str = "model.damage.set";
    pub const MODEL_DAMAGE_HIT: &str = "model.damage.hit";
    pub const MODEL_LOOK_OWN_HEALTH: &str = "model.look.own_health";
    pub const MODEL_LOOK_USERS: &str = "model.look.users";
    pub const MODEL_WRAP_READ: &str = "model.wrap.read";
    pub const MODEL_WRAP_SET: &str = "model.wrap.set";
    pub const MODEL_VIEW: &str = "model.view";
    pub const MODEL_NEEDS: &str = "model.needs";
    pub const MODEL_START: &str = "model.start";
    pub const MODEL_FILE_READ: &str = "model.file.read";
    pub const MODEL_FILE_TAKE: &str = "model.file.take";
    pub const MODEL_BUILD_PARTS: &str = "model.build.parts";
    pub const MODEL_BUILD: &str = "model.build";
    pub const MODEL_BUMPS_READ: &str = "model.bumps.read";
    pub const MODEL_BUMPS_MAKE: &str = "model.bumps.make";
    pub const ANIM_PLAY: &str = "anim.play";
    pub const ANIM_SAMPLE: &str = "anim.sample";
    pub const ANIM_PORT: &str = "anim.port";

    // Planned namespaces: listed by `session.methods` with status
    // "planned"; a call answers NOT_YET until its lane registers it.
    pub const HUD_LIST: &str = "hud.list";
    pub const HUD_READ: &str = "hud.read";
    pub const HUD_SET: &str = "hud.set";
    pub const HUD_MOVE: &str = "hud.move";
    pub const HUD_RENDER: &str = "hud.render";
    pub const HUD_CHECK: &str = "hud.check";
    pub const HUD_STATE: &str = "hud.state";
    pub const HUD_SELECT: &str = "hud.select";
    pub const HUD_ANCHOR: &str = "hud.anchor";
    pub const HUD_REVERT: &str = "hud.revert";
    // Menus and HUD (docs/apps/studio/design/hud-ui.md; api/menus.rs).
    pub const MENUS_READ: &str = "menus.read";
    pub const MENUS_SET: &str = "menus.set";
    pub const MENUS_LIST: &str = "menus.list";
    pub const MENUS_TEXTS: &str = "menus.texts";
    pub const MENUS_TYPE: &str = "menus.type";
    pub const MENUS_RENDER: &str = "menus.render";
    pub const MENUS_MOTION: &str = "menus.motion";
    pub const MENUS_TRACK: &str = "menus.track";
    pub const MENUS_PRESS: &str = "menus.press";
    pub const MENUS_CHECKS: &str = "menus.checks";
    pub const MENUS_MEND: &str = "menus.mend";
    pub const MENUS_MEASURE: &str = "menus.measure";
    pub const MENUS_LAYERS: &str = "menus.layers";
    pub const MENUS_VIEWS: &str = "menus.views";
    pub const MENUS_ICONS: &str = "menus.icons";
    pub const MENUS_USE: &str = "menus.use";
    pub const MENUS_PARTS: &str = "menus.parts";
    pub const MENUS_PART: &str = "menus.part";
    // The HUD kit's elements of ours (docs/apps/studio/benches.md, "1. HUD";
    // api/hud_kit.rs).
    pub const HUD_KIT_LIST: &str = "hud.kit.list";
    pub const HUD_KIT_READ: &str = "hud.kit.read";
    pub const HUD_KIT_SET: &str = "hud.kit.set";
    pub const HUD_KIT_REVERT: &str = "hud.kit.revert";
    pub const HUD_KIT_NEW: &str = "hud.kit.new";
    pub const HUD_KIT_COPY: &str = "hud.kit.copy";
    pub const HUD_KIT_DELETE: &str = "hud.kit.delete";
    pub const HUD_KIT_MOVE: &str = "hud.kit.move";
    pub const HUD_KIT_RENDER: &str = "hud.kit.render";
    pub const MODEL_LIST: &str = "model.list";
    pub const MODEL_READ: &str = "model.read";
    pub const MODEL_ATTACHMENTS: &str = "model.attachments";
    pub const MODEL_PARTS: &str = "model.parts";
    pub const MODEL_PHYSICS_SHAPES: &str = "model.physics.shapes";
    pub const MODEL_PHYSICS_SET: &str = "model.physics.set";
    // The live physics inspector (api/physics_lab.rs; docs/apps/studio/physics-lab.md).
    pub const PHYSICS_INSPECT: &str = "physics.inspect";
    // The Profiler (api/profiler.rs; docs/apps/studio/design/profiler.md).
    pub const PROFILER_STATUS: &str = "profiler.status";
    pub const PROFILER_SHOW: &str = "profiler.show";
    pub const PROFILER_WATCH: &str = "profiler.watch";
    pub const PROFILER_FRAMES: &str = "profiler.frames";
    pub const PROFILER_FRAME: &str = "profiler.frame";
    pub const PROFILER_COSTS: &str = "profiler.costs";
    pub const PROFILER_HITCHES: &str = "profiler.hitches";
    pub const PROFILER_DRAWING: &str = "profiler.drawing";
    pub const PROFILER_MEMORY: &str = "profiler.memory";
    pub const PROFILER_RECORD: &str = "profiler.record";
    pub const PROFILER_STOP: &str = "profiler.stop";
    pub const PROFILER_KEEP: &str = "profiler.keep";
    pub const PROFILER_RECORDINGS: &str = "profiler.recordings";
    pub const PROFILER_OPEN: &str = "profiler.open";
    pub const PROFILER_COMPARE: &str = "profiler.compare";
    pub const PROFILER_GOOD: &str = "profiler.good";
    pub const PROFILER_RENAME: &str = "profiler.rename";
    pub const PROFILER_DELETE: &str = "profiler.delete";
    pub const PROFILER_GO: &str = "profiler.go";
    pub const MODEL_COLLISION_FROM_RENDER: &str = "model.collision_from_render";
    pub const MODEL_RENDER: &str = "model.render";
    pub const MODEL_GRIP_DRAFT: &str = "model.grip_draft";
    pub const MODEL_CHECK: &str = "model.check";
    pub const MODEL_COLORS: &str = "model.colors";
    pub const MODEL_EMBLEM: &str = "model.emblem";
    pub const CUSTOM_LIST: &str = "custom.list";
    pub const CUSTOM_SET: &str = "custom.set";
    pub const TOOLS_LIST: &str = "tools.list";
    pub const TOOLS_CALL: &str = "tools.call";
    pub const COPY_SETTING: &str = "copy.setting";
    pub const COPY_START: &str = "copy.start";
    pub const COPY_OPEN: &str = "copy.open";
    pub const COPY_SET: &str = "copy.set";
    pub const COPY_READ: &str = "copy.read";
    pub const COPY_TAKE: &str = "copy.take";
    pub const NOTES_READ: &str = "notes.read";
    pub const NOTES_WRITE: &str = "notes.write";
}

#[cfg(test)]
mod tests;
