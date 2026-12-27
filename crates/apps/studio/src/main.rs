//! h2studio: the Dear ImGui editor suite. See crates/apps/studio/README.md.
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Result, anyhow, bail};
use dear_imgui_rs::{Context, ScopedActivationError, SuspendedContext};
use dear_imgui_wgpu::{FramebufferExtent, GammaMode, WgpuInitInfo, WgpuRenderer};
use dear_imgui_winit::{HiDpiMode, WinitPlatform};
use studio::app::game_window::{Placement, Rect as GameRect};
use studio::app::{Action, App, ToolKind};
use studio::ui::Studio;
use studio::viewport::Gpu;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
#[cfg(target_os = "macos")]
use winit::platform::macos::WindowAttributesExtMacOS;
use winit::window::{Window, WindowId};

#[cfg(all(target_os = "macos", feature = "rules-web"))]
mod rules_window;

// Counted for `studio.perf`'s allocations per frame (studio::perf).
#[global_allocator]
static ALLOCATOR: studio::perf::Counting<mem_watch::TaggedAllocator> =
    studio::perf::Counting(mem_watch::TaggedAllocator);

const USAGE: &str = "usage: h2studio call <call> [args] | h2studio extract <map> [--help] | h2studio --serve [--socket PATH] [...] | h2studio <file.h2film | screenshot.png>
       h2studio [--socket PATH | --no-listen] [--disc <iso> | --map <file.map> | --folder <maps dir>] \
[--halo1 <iso|maps dir>] [--mappack <iso|folder>] [--data <dir>] [--package <dir>[#H1|#H2]] [--halo1-map <map>] [--overlay on|off] [--tool scenario|tags|scripts|textures|playlists|ui-screens|hud] [--hs-doc <hs_doc.txt>] [--tags-map <map>] [--tag <group>:<path>] [--ui-screen <screen>/<state> [--ui-press up,a,...]] \
[--hud-map <map>|--hud-package <key>] [--hud <nhdt name>] [--hud-widget <name>] [--pick <map>] [--select <block>:<index>] [--hopper <file.dat>|default] \
[--playlist <1..16>] [--preset <n>] \
[--focus] [--camera <yaw>,<pitch>,<distance>] [--dialog unsaved|edit-target] \
[--no-disc] [--nudge <x>,<y>,<z>] [--screenshot <out.png> [--size <w>x<h>] [--scale <s>] [--do <steps>] \
[--crop <target>]... [--pad <points>] [--crop-height <points>] [--callout <target>=<badge>]...]
--serve: the agent API with no window (docs/apps/studio/agent-api/agent-api.md); the window listens too, \
on --socket, else $H2_STUDIO, else the cache directory's studio.sock (--no-listen: not at all). \
`h2studio call` (or `h2 studio`) is the client.
--do steps (separated by ;): hover|click|rclick|dclick|move <target>, down, up, \
type <text>, key <name>[*n], wait <frames>, sleep <ms>, wheel <dy>. A target: x,y | win:<name> | \
[<window>>]<label>[#n], each optionally @dx,dy from its top left (see studio::script).";

struct Args {
    source: Option<PathBuf>,
    halo1: Option<PathBuf>,
    /// The Halo 2 Map Pack (`--mappack`), else found beside the disc.
    mappack: Option<PathBuf>,
    halo1_map: Option<String>,
    overlay: Option<bool>,
    package: Option<String>,
    data: Option<PathBuf>,
    screenshot: Option<PathBuf>,
    size: [f32; 2],
    scale: f32,
    pick: Option<String>,
    tool: Option<ToolKind>,
    /// The UI Screens tool's screen and state, and presses on it.
    ui_screen: Option<String>,
    ui_press: Option<String>,
    /// The HUD tool's map (or package), HUD and selected widget.
    hud_map: Option<String>,
    hud_package: Option<String>,
    hud: Option<String>,
    hud_widget: Option<String>,
    /// The Tags tool's tag, `group:path`.
    tag: Option<String>,
    /// Another map of the source browsed in the Tags tool (`shared`).
    tags_map: Option<String>,
    /// The script documentation listing the Scripts tool names builtins
    /// from (the user's own copy, read at run time).
    hs_doc: Option<PathBuf>,
    hopper: Option<String>,
    playlist: Option<usize>,
    select: Option<String>,
    preset: Option<usize>,
    focus: bool,
    /// Yaw and pitch in degrees, distance in world units.
    camera: Option<[f32; 3]>,
    dialog: Option<String>,
    /// Open no disc and no Halo 1 source (the first run).
    no_disc: bool,
    /// Move the selection by this much, as an edit.
    nudge: Option<[f32; 3]>,
    steps: Vec<studio::script::Step>,
    crop: Vec<String>,
    pad: f32,
    crop_height: Option<f32>,
    callouts: Vec<(String, String)>,
    /// The agent API with no window.
    serve: bool,
    /// Where the agent API listens.
    socket: Option<PathBuf>,
    /// The window does not listen.
    no_listen: bool,
    /// The level and chain a restart kept (`studio::update`).
    restore: Option<PathBuf>,
    /// A film or screenshot to open in its player or viewer
    /// (`h2studio <file.h2film|file.png>`, docs/apps/studio/films.md).
    open: Option<PathBuf>,
}

fn args() -> Result<Args> {
    let mut a = Args {
        source: None,
        halo1: None,
        mappack: None,
        halo1_map: None,
        overlay: None,
        package: None,
        data: None,
        screenshot: None,
        size: [1600.0, 1000.0],
        scale: 2.0,
        pick: None,
        tool: None,
        ui_screen: None,
        ui_press: None,
        hud_map: None,
        hud_package: None,
        hud: None,
        hud_widget: None,
        tag: None,
        tags_map: None,
        hs_doc: None,
        hopper: None,
        playlist: None,
        select: None,
        preset: None,
        focus: false,
        camera: None,
        dialog: None,
        no_disc: false,
        nudge: None,
        steps: Vec::new(),
        crop: Vec::new(),
        pad: 8.0,
        crop_height: None,
        callouts: Vec::new(),
        serve: false,
        socket: None,
        no_listen: false,
        restore: None,
        open: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = || {
            it.next()
                .ok_or_else(|| anyhow!("{flag} needs a value\n{USAGE}"))
        };
        match flag.as_str() {
            "--disc" | "--map" | "--folder" => a.source = Some(value()?.into()),
            "--data" => a.data = Some(value()?.into()),
            "--restore" => a.restore = Some(value()?.into()),
            "--halo1" => a.halo1 = Some(value()?.into()),
            "--mappack" => a.mappack = Some(value()?.into()),
            "--halo1-map" => a.halo1_map = Some(value()?),
            "--overlay" => {
                a.overlay = Some(match value()?.as_str() {
                    "on" => true,
                    "off" => false,
                    other => bail!("--overlay wants on or off, not {other:?}"),
                })
            }
            "--package" => a.package = Some(value()?),
            "--screenshot" => a.screenshot = Some(value()?.into()),
            "--pick" => a.pick = Some(value()?),
            "--ui-screen" => a.ui_screen = Some(value()?),
            "--ui-press" => a.ui_press = Some(value()?),
            "--hud-map" => a.hud_map = Some(value()?),
            "--hud-package" => a.hud_package = Some(value()?),
            "--hud" => a.hud = Some(value()?),
            "--hud-widget" => a.hud_widget = Some(value()?),
            "--tag" => a.tag = Some(value()?),
            "--tags-map" => a.tags_map = Some(value()?),
            "--hs-doc" => a.hs_doc = Some(value()?.into()),
            "--tool" => {
                a.tool = Some(match value()?.as_str() {
                    "scenario" => ToolKind::Scenario,
                    "playlists" => ToolKind::Playlists,
                    "ui-screens" => ToolKind::UiScreens,
                    "hud" => ToolKind::Hud,
                    "tags" => ToolKind::Tags,
                    "scripts" => ToolKind::Scripts,
                    "textures" => ToolKind::Textures,
                    t => bail!("unknown tool {t}\n{USAGE}"),
                })
            }
            "--hopper" => a.hopper = Some(value()?),
            "--playlist" => a.playlist = Some(value()?.parse::<usize>()?.clamp(1, 16) - 1),
            "--select" => a.select = Some(value()?),
            "--preset" => a.preset = Some(value()?.parse()?),
            "--focus" => a.focus = true,
            "--camera" => {
                let v = value()?;
                let n: Vec<f32> = v
                    .split(',')
                    .map(str::parse)
                    .collect::<Result<_, _>>()
                    .map_err(|_| anyhow!("--camera wants <yaw>,<pitch>,<distance>"))?;
                let [yaw, pitch, distance] = n[..] else {
                    bail!("--camera wants <yaw>,<pitch>,<distance>");
                };
                a.camera = Some([yaw, pitch, distance]);
            }
            "--dialog" => a.dialog = Some(value()?),
            "--no-disc" => a.no_disc = true,
            "--nudge" => {
                let v = value()?;
                let n: Vec<f32> = v
                    .split(',')
                    .map(str::parse)
                    .collect::<Result<_, _>>()
                    .map_err(|_| anyhow!("--nudge wants <x>,<y>,<z>"))?;
                let [x, y, z] = n[..] else {
                    bail!("--nudge wants <x>,<y>,<z>");
                };
                a.nudge = Some([x, y, z]);
            }
            "--do" => a.steps.extend(studio::script::parse(&value()?)?),
            "--crop" => a.crop.push(value()?),
            "--pad" => a.pad = value()?.parse()?,
            "--crop-height" => a.crop_height = Some(value()?.parse()?),
            "--callout" => {
                let v = value()?;
                let (target, badge) = v
                    .rsplit_once('=')
                    .ok_or_else(|| anyhow!("--callout wants <target>=<badge>"))?;
                a.callouts.push((target.to_owned(), badge.to_owned()));
            }
            "--serve" => a.serve = true,
            "--socket" => a.socket = Some(value()?.into()),
            "--no-listen" => a.no_listen = true,
            "--scale" => a.scale = value()?.parse()?,
            "--size" => {
                let v = value()?;
                let (w, h) = v
                    .split_once('x')
                    .ok_or_else(|| anyhow!("--size wants <w>x<h>"))?;
                a.size = [w.parse()?, h.parse()?];
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            _ if !flag.starts_with('-') && a.open.is_none() => {
                let path = PathBuf::from(&flag);
                if studio::app::films::opens(&path).is_none() {
                    bail!("{flag}: h2studio opens a .h2film or a screenshot PNG\n{USAGE}");
                }
                a.open = Some(path);
            }
            _ => bail!("unknown argument {flag}\n{USAGE}"),
        }
    }
    Ok(a)
}

/// `<block>:<index>`, the block by its name without case or spaces
/// (`vehicles:0`, `netgameflags:3`).
fn parse_selection(v: &str) -> Result<(scenario_edit::BlockKind, usize)> {
    let (block, index) = v
        .split_once(':')
        .ok_or_else(|| anyhow!("--select wants <block>:<index>"))?;
    let want = block.replace([' ', '_'], "").to_ascii_lowercase();
    let kind = scenario_edit::layout::BLOCKS
        .iter()
        .map(|b| b.kind)
        .find(|k| format!("{k:?}").to_ascii_lowercase() == want)
        .ok_or_else(|| anyhow!("--select: no block {block:?}"))?;
    Ok((kind, index.parse()?))
}

/// Moves the selected placement by `d`, as an edit.
fn nudge_selection(app: &mut App, d: [f32; 3]) {
    let (Some((kind, index)), Some(t)) = (app.session.selected(), app.session.selected_transform())
    else {
        return;
    };
    let [x, y, z] = t.position;
    let edit = scenario_edit::Command::set(
        kind,
        index,
        "position",
        scenario_edit::Value::Vec3([x + d[0], y + d[1], z + d[2]]),
    );
    if let Err(e) = app.session.apply(edit) {
        app.error(e.to_string());
    }
}

/// Dear ImGui's errors as anyhow errors (they need not be `Send`).
/// The window's title: the app's (`App::title`), then the build's short
/// commit, as the game's window shows it, so a screenshot says which
/// build it came from.
fn window_title(app: &App) -> String {
    format!("{} \u{b7} {}", app.title(), ::app::BuildInfo::baked().sha)
}

fn imgui_err(e: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("{e}")
}

fn ini_path() -> PathBuf {
    content::store::default_data_root().join("h2studio.ini")
}

fn main() -> Result<()> {
    // The games, before any subcommand runs: a sandbox file names its games
    // by their keys, and the level store's games are theirs.
    boot::register_games();
    // The agent API's client: `h2studio call <call> [args]`.
    if std::env::args().nth(1).as_deref() == Some("call") {
        return studio_proto::cli::run("h2studio call", std::env::args().skip(2).collect());
    }
    // Expired captures, old bakes and dead sockets, in the background at
    // most every six hours (docs/runtime/vfs/storage.md, "Tidying").
    host_dirs::tidy::run_due(&[]);
    // The tag definitions, before anything reads one.
    boot::install_tag_definitions();
    // The leaf features' screens, in the UI kit's registry (the Screens page and its checks).
    boot::registration::register_screens();
    // The UI screens' docs are the checkout's `ui` package's (boot installs
    // the loaded set's when it runs a game).
    if let Err(e) = boot::packages::install_ui_docs_for_tool() {
        eprintln!("h2studio: the ui package's docs: {e}");
    }
    // Phase 0 of the sim in Studio's process (studio::sim_spike): a hidden entry.
    if studio::sim_spike::requested() {
        return studio::sim_spike::run();
    }
    // Tags of a map as standard files, with no window: `h2studio extract`.
    if std::env::args().nth(1).as_deref() == Some("extract") {
        return studio::extract_cli::run(&std::env::args().skip(2).collect::<Vec<_>>());
    }
    let args = args()?;
    // The maps a killed Studio played from, each time: one is a few hundred
    // megabytes. This one's go when `main` is left, after its game.
    let _ = std::thread::Builder::new()
        .name("tidy-temp".into())
        .spawn(|| host_dirs::tidy::studio_temp(&std::env::temp_dir()));
    let _scratch = studio::play::launch::ScratchGuard;
    let data = args
        .data
        .clone()
        .unwrap_or_else(content::store::default_data_root);
    mem_watch::start(&data, option_env!("H2_BUILD_SHA"));
    let mut app = App::new();
    // Edits are lines in the edit target (docs/apps/studio/studio-redesign.md).
    app.edits_to_target();
    if let Some(d) = &args.data {
        app.set_data_root(d.clone());
    }
    app.scripts.doc_path = args.hs_doc.clone();
    // The field panel's, the workspace's and the frame's settings live in the layout's
    // file (`shutdown`).
    let ini = std::fs::read_to_string(ini_path()).unwrap_or_default();
    app.tag_fields = studio::fields::Settings::from_ini(&ini);
    app.workspace = studio::app::workspace::Workspace::from_ini(&ini);
    app.pairing.game_audio = studio::play::pair::game_audio_from_ini(&ini);
    if let Some(start) = studio::play::pair::game_start_from_ini(&ini) {
        app.pairing.set_game_start(start);
    }
    app.frame.aside_folded = studio::app::frame::aside_from_ini(&ini);
    app.refresh_packages();
    let disc = editor_core::default_disc(args.source.clone()).filter(|_| !args.no_disc);
    // The Map Pack: --mappack, else $H2_MAPPACK_ISO, else mappack.iso beside
    // the disc just found, else disc/mappack.iso. Opened after the disc, so
    // its maps resolve their shared caches from it.
    let mappack = editor_core::mappack::default_source(args.mappack.clone(), disc.as_deref())
        .filter(|_| !args.no_disc);
    // Halo 1 maps: --halo1, else $H1_ISO, $H1_MAP_DIR or disc/halo1.iso.
    let halo1 = args
        .halo1
        .clone()
        .or_else(h1_view::view::default_source)
        .filter(|_| !args.no_disc);
    let window_session = !args.serve && args.screenshot.is_none();
    app.no_window = !window_session;
    let normal_session = !args.no_disc && window_session;
    // What to show, named past the source: read before anything after it.
    let names_document = args.pick.is_some()
        || args.package.is_some()
        || args.halo1_map.is_some()
        || args.hud_map.is_some()
        || args.hud_package.is_some()
        || args.ui_screen.is_some()
        || args.tag.is_some()
        || args.tags_map.is_some()
        || args.hopper.is_some()
        || args.open.is_some()
        || args.tool.is_some();
    let explicit_document = args.source.is_some() || args.halo1.is_some() || names_document;
    let scripted = args.select.is_some()
        || args.focus
        || args.camera.is_some()
        || args.nudge.is_some()
        || args.dialog.is_some();
    // A run that did not end last time offers a safe start (Home,
    // the default layout, no game) over its session; this run's marker
    // goes down now and comes up at a clean exit (`App::begin_run`).
    if normal_session {
        app.begin_run(!explicit_document && args.restore.is_none());
    }
    // A plain start shows the window first, then opens the sources and
    // holds the last session for Home's Continue, which checks it
    // before it reopens anything (docs/apps/studio/home.md, "Home").
    // A start that names what to show (`--map`, `--tool`, ...) skips Home and reads it all here; `--restore` (a restart) applies at once.
    let sources: Vec<PathBuf> = [disc, mappack, halo1].into_iter().flatten().collect();
    let mut startup = None;
    if window_session && !names_document && !scripted {
        if let Some(first) = sources.first() {
            app.info(format!("Opening {}", first.display()));
        }
        startup = Some(Startup {
            sources,
            restore: args.restore.clone(),
            session: normal_session && !explicit_document && args.restore.is_none(),
        });
    } else {
        for src in sources {
            app.dispatch(Action::OpenSource(src));
        }
    }
    if startup.is_some() {
        // The window's first turn restores ([`Startup::run`]).
    } else if let Some(file) = &args.restore {
        restore_from(&mut app, file);
    } else if normal_session && !explicit_document {
        app.load_session_snapshot();
    }
    if let Some(name) = &args.pick {
        app.dispatch(Action::SelectMap(name.clone()));
    }
    if let Some(key) = &args.package {
        app.dispatch(Action::OpenPackageEntry(key.clone()));
    }
    if let Some(name) = &args.halo1_map {
        app.dispatch(Action::SelectHalo1Map(name.clone()));
    }
    if let Some(on) = args.overlay {
        app.dispatch(Action::SetOverlay(on));
    }
    // The Playlists tool is a Live admin's: `--hopper` and `--tool
    // playlists` say so and open nothing for anyone else.
    let playlists = args.hopper.is_some() || args.tool == Some(ToolKind::Playlists);
    let refused = if playlists { app.playlists_refusal() } else { None };
    if let Some(why) = refused {
        eprintln!("h2studio: {why}");
        app.error(why);
    }
    match args.hopper.as_deref().filter(|_| refused.is_none()) {
        Some("default") => app.dispatch(Action::NewDefaultHopper),
        Some(path) => app.dispatch(Action::OpenHopper(path.into())),
        None => {}
    }
    if let Some(tool) = args.tool.filter(|_| refused.is_none() || args.tool != Some(ToolKind::Playlists)) {
        app.dispatch(Action::Show(tool.into()));
    }
    if let Some(pick) = &args.ui_screen {
        let (screen, state) = pick.split_once('/').unwrap_or((pick, ""));
        let state = match state {
            "" => studio::app::UiScreens::tree()
                .into_iter()
                .find(|(n, _)| *n == screen)
                .and_then(|(_, s)| s.into_iter().next())
                .unwrap_or_default(),
            s => s.to_owned(),
        };
        app.dispatch(Action::SetTool(ToolKind::UiScreens));
        app.dispatch(Action::UiPick(studio::app::Pick::Native {
            screen: screen.to_owned(),
            state,
        }));
        for p in args.ui_press.iter().flat_map(|p| p.split(',')) {
            match boot::ui_kit::input::Input::named(p.trim()) {
                Some(i) => app.dispatch(Action::UiPress(i)),
                None => bail!("--ui-press: no input {p:?}"),
            }
        }
    }
    if args.hud_map.is_some() || args.hud_package.is_some() {
        app.dispatch(Action::SetTool(ToolKind::Hud));
        if let Some(m) = &args.hud_map {
            app.dispatch(Action::HudOpenMap(m.clone()));
        }
        if let Some(k) = &args.hud_package {
            app.dispatch(Action::HudOpenPackage(k.clone()));
        }
        let session = app.hud.session.as_ref();
        if let Some(name) = &args.hud {
            let id = session
                .and_then(|s| s.huds.iter().find(|e| e.name == *name || e.name.ends_with(&format!("\\{name}"))))
                .map(|e| e.id)
                .ok_or_else(|| anyhow!("--hud: no HUD {name:?}"))?;
            app.dispatch(Action::HudPick(id));
        }
        if let Some(name) = &args.hud_widget {
            let key = app
                .hud
                .session
                .as_ref()
                .and_then(|s| s.hud())
                .and_then(|h| h.widgets.iter().find(|w| w.name == *name))
                .map(|w| w.key)
                .ok_or_else(|| anyhow!("--hud-widget: no widget {name:?}"))?;
            app.dispatch(Action::HudSelect(Some(key)));
        }
    }
    if let Some(m) = &args.tags_map {
        app.dispatch(Action::SetTool(ToolKind::Tags));
        app.dispatch(Action::BrowseTags(Some(m.clone())));
        if app.browsing().is_none() {
            bail!("--tags-map: {m} could not be browsed (the log says why)");
        }
    }
    if let Some(t) = &args.tag {
        app.dispatch(Action::SetTool(ToolKind::Tags));
        match studio::app::tag_api::find_tag(app.shown_tags(), t) {
            Some(id) => app.dispatch(Action::Tag(studio::app::TagAction::Select(id))),
            None => bail!("--tag: no tag {t:?} in the map shown"),
        }
    }
    if let Some(i) = args.playlist {
        app.hopper_selected = i;
    }
    if let Some(action) = args.open.as_deref().and_then(studio::app::films::opens) {
        app.dispatch(action);
    }
    if let Some(sel) = &args.select {
        app.dispatch(Action::Select(Some(parse_selection(sel)?)));
    }
    if let Some(i) = args.preset {
        app.hopper_preset = Some(i);
    }
    if args.focus {
        app.dispatch(Action::FocusSelected);
    }
    if let Some([yaw, pitch, distance]) = args.camera {
        let c = app.session.camera_mut();
        c.yaw = yaw.to_radians();
        c.pitch = pitch.to_radians();
        c.distance = distance;
    }
    if let Some(d) = args.nudge {
        nudge_selection(&mut app, d);
    }
    match args.dialog.as_deref() {
        None => {}
        Some("edit-target") => app.edits.open_picker(),
        // An unsaved edit (the selection nudged, or a variant copy) and
        // Quit: the unsaved-changes prompt.
        Some("unsaved") => {
            nudge_selection(&mut app, [0.5, 0.0, 0.0]);
            app.dispatch(Action::Quit);
        }
        Some(d) => bail!("unknown dialog {d}\n{USAGE}"),
    }
    if let Some(out) = &args.screenshot {
        // The map grid's names and pictures, so a shot shows them.
        app.wait_cards();
        // A shot is of the editor alone: it never finds a running game.
        studio::play::pair::isolate_discovery();
        let mut h = studio::headless::Headless::new(args.size, args.scale)?;
        studio::probe::want(studio::script::labels(
            studio::script::targets(&args.steps)
                .chain(args.crop.iter().map(String::as_str))
                .chain(args.callouts.iter().map(|(t, _)| t.as_str())),
        ));
        h.callouts = args.callouts.clone();
        h.scripted(
            &mut app,
            6,
            &args.steps,
            &args.crop,
            args.pad,
            args.crop_height,
            out,
        )?;
        println!("wrote {}", out.display());
        return Ok(());
    }
    let socket = args
        .socket
        .clone()
        .unwrap_or_else(studio_proto::default_socket);
    // A later start's plan: with a tree and a disc, what is stale
    // re-extracts in the background while the editor answers
    // (docs/tools/workspace/tag-workspace.md, "First start"). With no tree the
    // start page shows instead.
    app.start_workspace();
    if args.serve {
        return serve(app, &socket);
    }
    // The window listens too, so an agent drives what the user sees.
    let mut chat_listener = None;
    let mut director_listener = None;
    let listening = if args.no_listen {
        None
    } else {
        match studio::api::server::listen(&socket) {
            Ok(l) => {
                app.set_agent_socket(Some(socket.clone()));
                app.incursion_door = Some(l.0.incursion_door());
                studio::director::live::recover(app.data_root());
                // The Chat's listener: the whole API but the owner's
                // verdicts (docs/apps/studio/studio-chat.md, "Scope").
                let chat = studio::app::chat_session::chat_socket(&socket);
                match l.0.chat(&chat) {
                    Ok(c) => {
                        app.set_chat_socket(Some(chat));
                        chat_listener = Some(c);
                    }
                    Err(e) => app.info(format!("the Chat's socket is off: {e}")),
                }
                // The Director's listener: director.act, director.obs, director.terrain, director.site, director.places and director.templates
                // only (docs/apps/studio/director.md).
                let director = studio::api::server::director_socket(&socket);
                match l.0.director(&director) {
                    Ok(d) => {
                        app.set_director_socket(Some(director));
                        director_listener = Some(d);
                    }
                    Err(e) => app.info(format!("the Director's socket is off: {e}")),
                }
                Some(l)
            }
            Err(e) => {
                app.info(format!("agent API off: {e}"));
                None
            }
        }
    };
    let mut api = studio::api::Api::new();
    api.window = true;
    // The window watches its own executable, and can start itself again.
    app.update.watch_studio(studio::update::Watch::from_current_exe());
    app.update.set_can_relaunch(true);
    // The app menu and the Dock read the process name (src/brand.rs).
    Studio::name_process();
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    // An agent request wakes an idle window (studio::perf::Redraw).
    let proxy = event_loop.create_proxy();
    studio::api::server::set_waker(move || {
        let _ = proxy.send_event(());
    });
    let redraw = studio::perf::Redraw::from_env();
    studio::perf::with(|r| r.mode = redraw.mode());
    // The window reads levels on a worker and stays live while they load
    // (docs/apps/studio/loading.md).
    app.loads.background = true;
    app.loads.keep_renderer_warm = normal_session;
    let mut runner = Runner {
        startup,
        drawn: false,
        app,
        win: None,
        api,
        listening,
        _chat_listener: chat_listener,
        _director_listener: director_listener,
        redraw,
        redraw_covered_at: std::time::Instant::now(),
        save_session: normal_session,
        keys: Default::default(),
        buttons: Default::default(),
    };
    event_loop.run_app(&mut runner)?;
    // A restart: the level and chain wait in a file for the next Studio,
    // which starts once this one has let go of its window and socket.
    if runner.app.update.relaunch_requested() {
        let restore = studio::update::restore_path();
        let written = std::fs::write(&restore, runner.app.restore_snapshot().to_string());
        drop(runner);
        if let Err(e) = written {
            eprintln!("h2studio: restart: the level and chain were not kept: {e}");
        }
        studio::update::relaunch(&restore)?;
    }
    Ok(())
}

/// How long `--serve` waits for a request before running the game link.
const SERVE_FRAME: std::time::Duration = std::time::Duration::from_millis(16);

/// `h2studio --serve`: the agent API with no window, until killed.
fn serve(mut app: App, socket: &std::path::Path) -> Result<()> {
    let (listener, rx) = studio::api::server::listen(socket)
        .map_err(|e| anyhow!("listening on {}: {e}", socket.display()))?;
    eprintln!("h2studio: agent API on {} (no window)", socket.display());
    app.incursion_door = Some(listener.incursion_door());
    studio::director::live::recover(app.data_root());
    // The Director's listener, as the window opens it: a headless run can
    // put the Director's own session on a game (docs/apps/studio/director.md).
    let director = studio::api::server::director_socket(socket);
    let _director_listener = match listener.director(&director) {
        Ok(d) => {
            app.set_director_socket(Some(director));
            Some(d)
        }
        Err(e) => {
            eprintln!("h2studio: the Director's socket is off: {e}");
            None
        }
    };
    let mut api = studio::api::Api::new();
    // The game link runs here as it does between the window's frames.
    let mut play = studio::play::Play::discovering();
    play.update(&mut app);
    while api.serve_once(&mut app, &mut play, &rx, SERVE_FRAME) {}
    Ok(())
}

/// The level and chain the Studio before a restart kept (`--restore`).
fn restore_from(app: &mut App, file: &std::path::Path) {
    match std::fs::read_to_string(file)
        .map_err(|e| e.to_string())
        .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()))
    {
        Ok(snapshot) => app.apply_restore(&snapshot),
        Err(e) => app.error(format!("restart: {} was not read: {e}", file.display())),
    }
    let _ = std::fs::remove_file(file);
}

/// What a plain start opens once the window is on screen: the sources,
/// then the restart's level (its level loads on its worker,
/// `studio::app::loading`), or Home with the last session held.
struct Startup {
    sources: Vec<PathBuf>,
    restore: Option<PathBuf>,
    session: bool,
}

impl Startup {
    fn run(self, app: &mut App) {
        app.frame.panes.fresh = true;
        for src in self.sources {
            app.dispatch(Action::OpenSource(src));
        }
        if let Some(file) = &self.restore {
            restore_from(app, file);
        } else if self.session {
            app.load_session_snapshot();
        }
    }
}

/// How often a covered window tries a frame ([`Win::covered`]).
const COVERED_RETRY: std::time::Duration = std::time::Duration::from_millis(100);

struct Runner {
    /// Opened after the window's first frame ([`Startup`]).
    startup: Option<Startup>,
    /// The window has drawn a frame.
    drawn: bool,
    app: App,
    win: Option<Win>,
    api: studio::api::Api,
    /// The agent API's socket and its queue (none when it could not bind).
    listening: Option<(
        studio::api::server::Listener,
        std::sync::mpsc::Receiver<studio::api::server::Incoming>,
    )>,
    /// The Chat's listener, beside the agent API's socket on its queue.
    _chat_listener: Option<studio::api::server::Listener>,
    /// The Director's listener, beside the agent API's socket on its queue.
    _director_listener: Option<studio::api::server::Listener>,
    /// When the window draws: on input, agent requests and motion.
    redraw: studio::perf::Redraw,
    /// The next frame tried while the window is covered ([`Win::covered`]).
    redraw_covered_at: std::time::Instant,
    save_session: bool,
    /// Keys and mouse buttons held: the viewport's fly keys and drags
    /// draw at full rate until released.
    keys: std::collections::HashSet<winit::keyboard::PhysicalKey>,
    buttons: std::collections::HashSet<winit::event::MouseButton>,
}

struct Win {
    // Drop the AppKit child before its parent window.
    #[cfg(all(target_os = "macos", feature = "rules-web"))]
    rules: rules_window::RulesWindow,
    _census: mem_watch::gpu::DeviceRegistration,
    window: Arc<Window>,
    /// The surfaces' instance: the Game window's surface comes from it too.
    instance: wgpu::Instance,
    /// The device's context, which the World viewport's renderer is made on.
    gfx: gfx::GfxContext,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    platform: WinitPlatform,
    renderer: WgpuRenderer,
    studio: Studio,
    /// Where the pointer is, in points, and when the title row was pressed
    /// ([`Win::title_press`]).
    pointer: [f32; 2],
    title_press: Option<std::time::Instant>,
    title: String,
    /// The Game panel popped out (`GameWin`), while it is.
    game: Option<GameWin>,
    /// When this window last drew a frame: the Game window draws alone
    /// only while it does not (`Win::redraw_game_alone`).
    drew: std::time::Instant,
    /// The surface gave no frame because the window is covered, minimized
    /// or on another Space. While it is, frames are tried every
    /// [`COVERED_RETRY`], not at full rate: a camera move still under way
    /// keeps Studio busy, and polling a surface that gives nothing spun a
    /// core.
    covered: bool,
    // Declared last: dropped after the platform and renderer. `None` only
    // while the Game window's context is current (`with_game_ctx`).
    ctx: Option<Context>,
}

impl Win {
    fn new(event_loop: &ActiveEventLoop, title: String) -> Result<Self> {
        let look = Window::default_attributes().with_title(&title).with_inner_size(LogicalSize::new(1600.0, 1000.0));
        // Studio draws the title row itself (`ui::shell::chrome`), with the
        // system's lights over it.
        #[cfg(target_os = "macos")]
        let look = look.with_titlebar_transparent(true).with_title_hidden(true).with_fullsize_content_view(true);
        let window = Arc::new(event_loop.create_window(look)?);
        // The game copies its picture no faster than this display shows it.
        if let Some(mhz) = window.current_monitor().and_then(|m| m.refresh_rate_millihertz()) {
            studio::play::picture::set_display_hz(mhz.div_ceil(1000));
        }
        // Unbundled, the editor gives its Dock tile ick's mark, the icon
        // ick.app carries. Run from ick.app (its launcher sets
        // H2_STUDIO_APP), the bundle's icon stays
        // (crates/apps/cli/src/studio_app.rs).
        if std::env::var_os("H2_STUDIO_APP").is_none()
            && let Ok(png) = app_icon::ick::png(512)
        {
            app_icon::set_dock_icon_png(&png);
        }
        let instance = gfx::instance();
        let surface = instance.create_surface(window.clone())?;
        // The game's own device setup (`gfx::GfxContext`): the World viewport
        // draws with `native_render::Renderer` on this device, so the picture
        // it makes is shown with no copy through the CPU
        // (docs/apps/studio/frame.md, "One World").
        let gfx = pollster::block_on(gfx::GfxContext::new(instance.clone(), Some(&surface)))?;
        let (device, queue) = (gfx.device.clone(), gfx.queue.clone());
        let census = gfx.watch_resources();
        let caps = surface.get_capabilities(&gfx.adapter);
        let format = [
            wgpu::TextureFormat::Bgra8UnormSrgb,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        ]
        .into_iter()
        .find(|f| caps.formats.contains(f))
        .unwrap_or(caps.formats[0]);
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: vec![],
            // One frame queued at most: the picture is taken after the
            // frame's vsync wake (`get_current_texture` blocks on it), and
            // it is shown at the next one, with no frame waiting between.
            desired_maximum_frame_latency: 1,
        };
        surface.configure(&device, &config);

        let (mut ctx, fonts) = studio::context(Some(ini_path()));
        let mut platform = WinitPlatform::new(&mut ctx).map_err(imgui_err)?;
        platform
            .attach_window(window.clone(), HiDpiMode::Default, &mut ctx)
            .map_err(imgui_err)?;
        let mut renderer = WgpuRenderer::new(
            WgpuInitInfo::new(device.clone(), queue.clone(), format),
            &mut ctx,
        )
        .map_err(imgui_err)?;
        // The exact sRGB curve on an sRGB target, as `theme::clear_colour` decodes.
        renderer.set_gamma_mode(if format.is_srgb() { GammaMode::Srgb } else { GammaMode::Linear });
        let studio = Studio::new(fonts);
        studio.can_read_picture();
        Ok(Self {
            #[cfg(all(target_os = "macos", feature = "rules-web"))]
            rules: Default::default(),
            _census: census,
            window,
            instance,
            gfx,
            surface,
            config,
            device,
            queue,
            platform,
            renderer,
            studio,
            pointer: [0.0; 2],
            title_press: None,
            title,
            game: None,
            drew: std::time::Instant::now(),
            covered: false,
            ctx: Some(ctx),
        })
    }

    /// A press on the title row where nothing else takes it moves the
    /// window, and a second one soon after fills the screen or goes back,
    /// as a system title bar does. Whether `event` was one.
    fn title_press(&mut self, event: &WindowEvent) -> bool {
        const AGAIN: std::time::Duration = std::time::Duration::from_millis(400);
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let at = position.to_logical::<f32>(self.window.scale_factor());
                self.pointer = [at.x, at.y];
                false
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: winit::event::MouseButton::Left, .. }
                if cfg!(target_os = "macos") && self.studio.title_takes(self.pointer) =>
            {
                let now = std::time::Instant::now();
                if self.title_press.take().is_some_and(|last| now - last < AGAIN) {
                    self.window.set_maximized(!self.window.is_maximized());
                } else {
                    self.title_press = Some(now);
                    // It fails only where the system has no such drag.
                    let _ = self.window.drag_window();
                }
                true
            }
            _ => false,
        }
    }

    fn resize(&mut self, w: u32, h: u32) {
        if w > 0 && h > 0 {
            self.config.width = w;
            self.config.height = h;
            self.surface.configure(&self.device, &self.config);
        }
    }

    fn redraw(&mut self, app: &mut App, api: &mut studio::api::Api) -> Result<()> {
        let _scope = mem_watch::scope("studio.render");
        studio::perf::begin_frame();
        let r = self.draw(app, api);
        #[cfg(all(target_os = "macos", feature = "rules-web"))]
        if !matches!(r, Ok(true)) {
            self.rules.child.hide(&mut app.rules_view, "surface unavailable");
        }
        // The Game window's frame follows this one's: the game link ran
        // in it, and the Game window feeds the input it sends next.
        if matches!(r, Ok(true)) {
            self.drew = std::time::Instant::now();
            self.draw_game(app);
        }
        studio::perf::end_frame();
        r.map(|_| ())
    }

    /// The Game window's frame, when it is open.
    fn draw_game(&mut self, app: &mut App) {
        let Some(game) = self.game.as_mut() else {
            return;
        };
        let _t = studio::perf::span("game_window.frame");
        if let Err(e) = game.draw(&mut self.ctx, &self.device, &self.queue, &self.gfx, app, &mut self.studio) {
            eprintln!("h2studio: the Game window: {e:#}");
        }
    }

    /// The Game window's own redraw. Drawn alone, after the game link's
    /// turn, only while this window does not draw (minimised, or covered
    /// by the Game window); else this window's frame draws it.
    fn redraw_game_alone(&mut self, app: &mut App) {
        if self.drew.elapsed() < MAIN_STALE {
            return;
        }
        self.studio.play.update(app);
        self.draw_game(app);
    }

    /// Do what `app.game_window` asked: open or close the Game window,
    /// bring it to the front. True when something changed.
    fn place_game(&mut self, event_loop: &ActiveEventLoop, app: &mut App) -> bool {
        let mut changed = false;
        match app.game_window.take_request() {
            Some(Placement::Window) if self.game.is_none() => {
                changed = true;
                match GameWin::open(event_loop, self, app.game_window.rect()) {
                    Ok(game) => {
                        self.game = Some(game);
                        app.game_window.opened();
                    }
                    Err(e) => {
                        app.game_window.open_failed();
                        app.error(format!("The Game window did not open: {e:#}"));
                    }
                }
            }
            Some(Placement::Docked) => {
                changed = true;
                let rect = self.game.take().map(|game| game.close(&mut self.ctx));
                app.game_window.closed(rect);
            }
            _ => {}
        }
        if app.game_window.take_raise()
            && let Some(game) = &self.game
        {
            game.window.focus_window();
            changed = true;
        }
        changed
    }

    /// Draws a frame; false when the surface gave none (lost, covered,
    /// timed out).
    fn draw(&mut self, app: &mut App, api: &mut studio::api::Api) -> Result<bool> {
        let capture = app.window_capture.take();
        let r = self.draw_frame(app, api, capture);
        // A frame that failed answers the capture it took.
        if let Err(e) = &r
            && app.window_capture.drawing()
        {
            app.window_capture.finish(Err(format!("{e:#}")));
        }
        r
    }

    fn draw_frame(
        &mut self,
        app: &mut App,
        api: &mut studio::api::Api,
        capture: Option<PathBuf>,
    ) -> Result<bool> {
        let acquire = studio::perf::span("gpu.acquire");
        let texture = self.surface.get_current_texture();
        self.covered = matches!(texture, wgpu::CurrentSurfaceTexture::Occluded);
        // A `shell.capture` waits for this frame: it is drawn into a
        // texture of its own and read back, whether or not the surface
        // gave a frame (a covered window gives none).
        let (frame, reconfigure) = match texture {
            wgpu::CurrentSurfaceTexture::Success(f) => (Some(f), false),
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => (Some(f), true),
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                if capture.is_none() {
                    return Ok(false);
                }
                (None, false)
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => (None, false),
            wgpu::CurrentSurfaceTexture::Validation => {
                bail!("surface acquisition failed with a wgpu validation error")
            }
        };
        drop(acquire);
        let had_frame = frame.is_some();
        if frame.is_none() && capture.is_none() {
            // Covered: the window draws nothing, but the game link and
            // the document tabs keep their turn, so an agent's calls
            // reach the game with the window behind another.
            self.studio.service_hidden(app);
            return Ok(false);
        }
        self.platform
            .prepare_frame(main_ctx(&mut self.ctx)?, &self.window)
            .map_err(imgui_err)?;
        #[cfg(all(target_os = "macos", feature = "rules-web"))]
        studio::ui::rules_slot::begin();
        let ui = main_ctx(&mut self.ctx)?.frame();
        let mut gpu = Gpu {
            device: &self.device,
            queue: &self.queue,
            renderer: &mut self.renderer,
            ctx: Some(&self.gfx),
        };
        {
            let _t = studio::perf::span("ui.frame");
            self.studio.title_lights(cfg!(target_os = "macos") && self.window.fullscreen().is_none());
            self.studio.frame(ui, app, api, &mut gpu);
        }
        self.platform
            .prepare_render(ui, &self.window)
            .map_err(imgui_err)?;
        let render = studio::perf::span("gpu.render");

        // The frame's own texture, or the capture's: a capture frame is
        // drawn once, into the texture the picture is read back from, and
        // is not shown (the next frame is). The eyedropper reads one the
        // same way.
        let pick = self.studio.wants_picture();
        let shot = (pick || capture.is_some()).then(|| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("h2studio window capture"),
                size: wgpu::Extent3d {
                    width: self.config.width,
                    height: self.config.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.config.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        });
        let target = match (&shot, &frame) {
            (Some(t), _) => t,
            (None, Some(f)) => &f.texture,
            (None, None) => unreachable!("a frame, or a capture, is drawn"),
        };
        let view = target.create_view(&Default::default());
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("h2studio"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear({
                            let [r, g, b, a] = studio::theme::clear_colour(self.config.format.is_srgb());
                            wgpu::Color { r, g, b, a }
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let consumer = self.renderer.renderer_consumer().map_err(imgui_err)?;
            let pending = main_ctx(&mut self.ctx)?.try_render(consumer).map_err(imgui_err)?;
            self.renderer
                .render(
                    pending,
                    &mut pass,
                    FramebufferExtent::from_texture(target),
                )
                .map_err(imgui_err)?;
        }
        #[cfg(all(target_os = "macos", feature = "rules-web"))]
        if app.rules_view.enabled {
            let (bounds, obstruction) = studio::ui::rules_slot::placement(main_ctx(&mut self.ctx)?);
            let obstruction = if self.rules.occluded || self.window.is_minimized() == Some(true) {
                Some("window occluded")
            } else {
                obstruction
            };
            self.rules.child.place(&self.window, &mut app.rules_view, bounds, obstruction);
        }
        self.queue.submit([enc.finish()]);
        // The game's surface slots this frame no longer shows go back to
        // the game once the GPU is done with them (`play::picture`).
        for picture in app.pairing.pictures_mut() {
            picture.after_submit(&self.queue);
        }
        drop(render);
        if let (true, Some(shot)) = (pick, &shot) {
            self.studio.read_picture(self.read_capture(shot));
        }
        if let (Some(out), Some(shot)) = (capture, &shot) {
            match self.read_capture(shot) {
                Ok((rgba, [w, h])) => {
                    // The PNG is encoded off the UI thread: the window keeps drawing.
                    let (tx, rx) = std::sync::mpsc::channel();
                    let spawned = std::thread::Builder::new().name("h2studio-capture".into()).spawn(move || {
                        let r = studio::headless::write_png(&out, &rgba, w, h)
                            .map(|()| [w, h])
                            .map_err(|e| format!("{}: {e:#}", out.display()));
                        let _ = tx.send(r);
                    });
                    match spawned {
                        Ok(_) => app.window_capture.finish_later(rx),
                        Err(e) => app.window_capture.finish(Err(format!("starting the capture's writer: {e}"))),
                    }
                }
                Err(why) => app.window_capture.finish(Err(why)),
            }
        }
        let present = studio::perf::span("gpu.present");
        // A capture frame is not shown: the window draws the next one.
        if shot.is_none() && let Some(frame) = frame {
            self.queue.present(frame);
        }
        drop(present);
        if reconfigure {
            self.surface.configure(&self.device, &self.config);
        }
        let title = window_title(app);
        if title != self.title {
            self.window.set_title(&title);
            self.title = title;
        }
        Ok(had_frame)
    }

    /// The capture's texels, RGBA: the window's picture as it is drawn,
    /// with the surface's blue and red put in PNG order.
    fn read_capture(&self, shot: &wgpu::Texture) -> Result<(Vec<u8>, [u32; 2]), String> {
        let mut rgba = studio::headless::read_texture(&self.device, &self.queue, shot)
            .map_err(|e| format!("reading the window's frame: {e:#}"))?;
        if matches!(
            self.config.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        ) {
            for px in rgba.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
        }
        Ok((rgba, [shot.width(), shot.height()]))
    }

    /// Save the layout, with the field panel's settings after Dear
    /// ImGui's own sections (`fields::Settings`).
    fn shutdown(&mut self, app: &App) {
        // Closed without snapping back: session.json keeps the pop-out.
        if let Some(game) = self.game.take() {
            game.close(&mut self.ctx);
        }
        let Some(ctx) = self.ctx.as_mut() else {
            eprintln!("h2studio: the layout was not saved: ick's context is not current");
            return;
        };
        let mut ini = String::new();
        ctx.save_ini_settings(&mut ini);
        if !ini.is_empty() && !ini.ends_with('\n') {
            ini.push('\n');
        }
        ini.push_str(&app.tag_fields.ini());
        ini.push_str(&app.workspace.ini());
        ini.push_str(&studio::play::pair::game_audio_ini(app.pairing.game_audio));
        ini.push_str(&studio::play::pair::game_start_ini(app.pairing.game_start()));
        ini.push_str(&studio::app::frame::aside_ini(app.frame.aside_folded));
        if let Err(e) = std::fs::write(ini_path(), ini) {
            eprintln!("h2studio: the layout was not saved: {e}");
        }
        let _ = ctx.end_frame();
        if let Err(e) = self.renderer.shutdown(ctx) {
            eprintln!("renderer shutdown: {e}");
        }
        if let Err(e) = self.platform.shutdown(ctx) {
            eprintln!("platform shutdown: {e}");
        }
    }
}

/// How long this window may go without a frame before the Game window
/// draws alone (`Win::redraw_game_alone`).
const MAIN_STALE: std::time::Duration = std::time::Duration::from_millis(250);

/// Studio's own context, current except inside [`with_game_ctx`].
fn main_ctx(ctx: &mut Option<Context>) -> Result<&mut Context> {
    ctx.as_mut()
        .ok_or_else(|| anyhow!("ick's Dear ImGui context is not current"))
}

/// Runs `f` with the Game window's context current. One context is current
/// at a time: Studio's is suspended around `f` and made current again
/// after, whatever `f` returned.
fn with_game_ctx<T>(
    main: &mut Option<Context>,
    game: &mut SuspendedContext,
    f: impl FnOnce(&mut Context) -> Result<T>,
) -> Result<T> {
    let ctx = main
        .take()
        .ok_or_else(|| anyhow!("ick's Dear ImGui context is not current"))?;
    let suspended = match ctx.suspend() {
        Ok(suspended) => suspended,
        Err(e) => {
            let why = e.to_string();
            *main = Some(e.into_owner());
            bail!("{why}");
        }
    };
    let result = game.try_with_active(f);
    *main = Some(suspended.activate_or_panic());
    match result {
        Ok(v) => Ok(v),
        Err(ScopedActivationError::Closure(e)) => Err(e),
        Err(ScopedActivationError::Scope(e)) => Err(anyhow!("the Game window's context: {e}")),
        Err(_) => Err(anyhow!("the Game window's context could not be made current")),
    }
}

/// The Game window: the Game panel popped out into an OS window of
/// Studio's own (docs/apps/studio/game-view.md, "Pop out"). A wgpu surface
/// on the main window's instance and device, and its own Dear ImGui
/// context, platform and renderer, so the main window's frame and docking
/// are untouched. It draws `studio::ui::game_window` (the one picture and
/// a slim bar) right after the main window's frame.
struct GameWin {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    platform: WinitPlatform,
    renderer: WgpuRenderer,
    ui: studio::ui::game_window::GameWindowUi,
    // Declared last: dropped after the platform and renderer.
    ctx: SuspendedContext,
}

impl GameWin {
    fn open(event_loop: &ActiveEventLoop, win: &mut Win, rect: GameRect) -> Result<Self> {
        let [min_w, min_h] = studio::app::game_window::MIN_SIZE;
        let mut attributes = Window::default_attributes()
            .with_title("Game")
            .with_inner_size(LogicalSize::new(rect.size[0], rect.size[1]))
            .with_min_inner_size(LogicalSize::new(min_w, min_h));
        if let Some([x, y]) = rect.pos {
            attributes = attributes.with_position(LogicalPosition::new(x, y));
        }
        let window = Arc::new(event_loop.create_window(attributes)?);
        // The game copies its picture no faster than this display shows it.
        if let Some(mhz) = window.current_monitor().and_then(|m| m.refresh_rate_millihertz()) {
            studio::play::picture::set_display_hz(mhz.div_ceil(1000));
        }
        let surface = win.instance.create_surface(window.clone())?;
        let size = window.inner_size();
        let mut config = win.config.clone();
        config.width = size.width.max(1);
        config.height = size.height.max(1);
        surface.configure(&win.device, &config);
        let mut ctx = SuspendedContext::try_create().map_err(imgui_err)?;
        let format = config.format;
        let (device, queue) = (win.device.clone(), win.queue.clone());
        let attach = window.clone();
        let (platform, renderer) = with_game_ctx(&mut win.ctx, &mut ctx, move |ctx| {
            studio::game_window_context(ctx);
            let mut platform = WinitPlatform::new(ctx).map_err(imgui_err)?;
            platform
                .attach_window(attach, HiDpiMode::Default, ctx)
                .map_err(imgui_err)?;
            let mut renderer =
                WgpuRenderer::new(WgpuInitInfo::new(device, queue, format), ctx).map_err(imgui_err)?;
            renderer.set_gamma_mode(if format.is_srgb() { GammaMode::Srgb } else { GammaMode::Linear });
            Ok((platform, renderer))
        })?;
        Ok(Self {
            window,
            surface,
            config,
            platform,
            renderer,
            ui: Default::default(),
            ctx,
        })
    }

    /// The window's event, to its own context's input.
    fn handle(&mut self, main: &mut Option<Context>, event: &WindowEvent) -> Result<()> {
        let id = self.window.id();
        let Self { platform, ctx, .. } = self;
        with_game_ctx(main, ctx, |ctx| {
            platform.handle_window_event(ctx, id, event).map_err(imgui_err)?;
            Ok(())
        })
    }

    fn resize(&mut self, device: &wgpu::Device) {
        let size = self.window.inner_size();
        if size.width > 0 && size.height > 0 && (size.width, size.height) != (self.config.width, self.config.height) {
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(device, &self.config);
        }
    }

    /// The window's frame in logical points, for the next pop-out.
    fn rect(&self) -> GameRect {
        let scale = self.window.scale_factor();
        let size = self.window.inner_size().to_logical::<f64>(scale);
        let pos = self.window.outer_position().ok().map(|p| {
            let p = p.to_logical::<f64>(scale);
            [p.x, p.y]
        });
        GameRect { pos, size: [size.width, size.height] }
    }

    /// One frame: the picture and the bar (`studio::ui::game_window`).
    fn draw(
        &mut self,
        main: &mut Option<Context>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        gfx: &gfx::GfxContext,
        app: &mut App,
        studio: &mut Studio,
    ) -> Result<()> {
        let (frame, reconfigure) = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => (f, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => (f, true),
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(device, &self.config);
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                bail!("the Game window's surface failed with a wgpu validation error")
            }
        };
        let Self { window, platform, renderer, ui: game_ui, ctx, .. } = self;
        with_game_ctx(main, ctx, |ctx| {
            platform.prepare_frame(ctx, window).map_err(imgui_err)?;
            let ui = ctx.frame();
            {
                let mut gpu = Gpu {
                    device,
                    queue,
                    renderer: &mut *renderer,
                    // The main window's device context: a viewport here
                    // draws the level through the game's renderer too.
                    ctx: Some(gfx),
                };
                game_ui.frame(ui, app, studio, &mut gpu);
            }
            platform.prepare_render(ui, window).map_err(imgui_err)?;
            let view = frame.texture.create_view(&Default::default());
            let mut enc = device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("h2studio game window"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                let consumer = renderer.renderer_consumer().map_err(imgui_err)?;
                let pending = ctx.try_render(consumer).map_err(imgui_err)?;
                renderer
                    .render(pending, &mut pass, FramebufferExtent::from_texture(&frame.texture))
                    .map_err(imgui_err)?;
            }
            queue.submit([enc.finish()]);
            Ok(())
        })?;
        for picture in app.pairing.pictures_mut() {
            picture.after_submit(queue);
        }
        queue.present(frame);
        if reconfigure {
            self.surface.configure(device, &self.config);
        }
        Ok(())
    }

    /// Shut the window down in its own context and close it. Returns its
    /// last frame, for the next pop-out.
    fn close(self, main: &mut Option<Context>) -> GameRect {
        let rect = self.rect();
        let GameWin { window, surface, mut platform, mut renderer, ui, mut ctx, .. } = self;
        let shut = with_game_ctx(main, &mut ctx, |ctx| {
            renderer.shutdown(ctx).map_err(imgui_err)?;
            platform.shutdown(ctx).map_err(imgui_err)?;
            Ok(())
        });
        if let Err(e) = shut {
            eprintln!("h2studio: the Game window's shutdown: {e:#}");
        }
        drop(ui);
        drop(renderer);
        drop(platform);
        drop(surface);
        drop(window);
        drop(ctx);
        rect
    }
}

impl Runner {
    /// An event of the Game window: its context's input, its close button
    /// (snap back), its frame (remembered) and its focus (whether it feeds
    /// the input capture, `GameWindow::feeds`).
    fn game_window_event(&mut self, event: WindowEvent) {
        let Some(win) = self.win.as_mut() else {
            return;
        };
        if let Some(game) = win.game.as_mut()
            && let Err(e) = game.handle(&mut win.ctx, &event)
        {
            eprintln!("h2studio: the Game window: {e:#}");
        }
        match &event {
            WindowEvent::KeyboardInput { event: key, .. } => {
                match key.state {
                    ElementState::Pressed => self.keys.insert(key.physical_key),
                    ElementState::Released => self.keys.remove(&key.physical_key),
                };
            }
            WindowEvent::MouseInput { state, button, .. } => {
                match state {
                    ElementState::Pressed => self.buttons.insert(*button),
                    ElementState::Released => self.buttons.remove(button),
                };
            }
            WindowEvent::Focused(focused) => {
                if !focused {
                    self.keys.clear();
                    self.buttons.clear();
                }
                self.app.game_window.focus(*focused);
            }
            _ => {}
        }
        match event {
            WindowEvent::CloseRequested => {
                let rect = win.game.take().map(|game| game.close(&mut win.ctx));
                self.app.game_window.closed(rect);
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Moved(_) => {
                if let Some(game) = win.game.as_mut() {
                    game.resize(&win.device);
                    self.app.game_window.moved(game.rect());
                }
            }
            // The main window's frame draws this one; alone only while it
            // does not.
            WindowEvent::RedrawRequested => {
                win.redraw_game_alone(&mut self.app);
                return;
            }
            _ => {}
        }
        self.redraw.wake(std::time::Instant::now(), "game window");
    }
}

impl ApplicationHandler for Runner {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.win.is_none() {
            match Win::new(event_loop, window_title(&self.app)) {
                Ok(mut w) => {
                    // macOS draws its menus in the system menu bar.
                    w.studio.install_native_menu(&self.app);
                    #[cfg(all(target_os = "macos", feature = "rules-web"))]
                    {
                        self.app.rules_view.enabled = w.studio.has_native_menu();
                        self.app.rules_view.reason = if self.app.rules_view.enabled {
                            "hidden tab"
                        } else {
                            "native menu unavailable"
                        };
                        self.app.rules_view.scale = w.window.scale_factor();
                        if self.app.rules_view.enabled {
                            self.app.rules_view.text = rules::builtin::GUN_GAME.to_owned();
                        }
                        self.app.rules_view.record();
                    }
                    self.win = Some(w);
                    // The Game panel can pop out into a window of its own.
                    self.app.game_window.set_hosted(true);
                }
                Err(e) => {
                    eprintln!("h2studio: {e:#}");
                    event_loop.exit();
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        #[cfg(all(target_os = "macos", feature = "rules-web"))]
        if self.route_rules_event(id, &event) {
            return;
        }
        let Some(win) = self.win.as_mut() else {
            return;
        };
        if win.game.as_ref().is_some_and(|game| game.window.id() == id) {
            self.game_window_event(event);
            return;
        }
        if win.title_press(&event) {
            return;
        }
        let Some(ctx) = win.ctx.as_mut() else {
            return;
        };
        if let Err(e) = win.platform.handle_window_event(ctx, id, &event) {
            eprintln!("h2studio: {e}");
            event_loop.exit();
            return;
        }
        match &event {
            WindowEvent::RedrawRequested => {}
            // Shown again: draw at once ([`Win::covered`]).
            WindowEvent::Occluded(false) => {
                win.covered = false;
                self.redraw.wake(std::time::Instant::now(), "shown");
            }
            WindowEvent::KeyboardInput { event: key, .. } => {
                match key.state {
                    ElementState::Pressed => self.keys.insert(key.physical_key),
                    ElementState::Released => self.keys.remove(&key.physical_key),
                };
                self.redraw.wake(std::time::Instant::now(), "input");
            }
            WindowEvent::MouseInput { state, button, .. } => {
                match state {
                    ElementState::Pressed => self.buttons.insert(*button),
                    ElementState::Released => self.buttons.remove(button),
                };
                self.redraw.wake(std::time::Instant::now(), "input");
            }
            // Releases outside the window never arrive.
            WindowEvent::Focused(false) => {
                self.keys.clear();
                self.buttons.clear();
                self.redraw.wake(std::time::Instant::now(), "input");
            }
            _ => self.redraw.wake(std::time::Instant::now(), "input"),
        }
        match event {
            // A new size is drawn in the same step of a live resize, so macOS
            // never shows the last frame stretched to it.
            WindowEvent::Resized(size) => {
                win.resize(size.width, size.height);
                win.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                let size = win.window.inner_size();
                win.resize(size.width, size.height);
                win.window.request_redraw();
            }
            WindowEvent::Focused(focused) if id == win.window.id() => {
                win.studio.play.play.window_focus(&self.app, focused);
            }
            WindowEvent::CloseRequested => self.app.dispatch(Action::Quit),
            // Files from the Finder over the window: it is outlined, with
            // what it takes (`ui::interact::files_overlay`).
            // A trackpad pinch: the panel under the pointer zooms by it
            // (`ui::interact::pinch_take`).
            WindowEvent::PinchGesture { delta, .. } => studio::ui::interact::pinch(delta),
            WindowEvent::HoveredFile(_) => studio::ui::interact::files_hover(true),
            WindowEvent::HoveredFileCancelled => studio::ui::interact::files_hover(false),
            // A source file (a WAV, a PNG, a model YAML) goes into the
            // package the Packages bench shows, else the edit target; a map, a disc
            // image or a folder opens as the source; any other file is
            // refused with the reason (`app::interact`, `drop.apply`).
            WindowEvent::DroppedFile(path) => {
                studio::ui::interact::files_hover(false);
                // A film opens in the player, a screenshot in the viewer
                // (docs/apps/studio/films.md).
                // A PNG dropped while the Bitmaps canvas is on show
                // replaces its image, or the selection
                // (`Textures::png_drop`, docs/apps/studio/texture-editor.md).
                if let Some(action) = studio::app::films::opens(&path) {
                    self.app.dispatch(action);
                } else if let Some(import) = self.app.textures.png_drop(&path) {
                    self.app.dispatch(Action::Bitmap(import));
                } else if let Some(import) = self.app.mix_file_drop(&path) {
                    // A sound goes on a track of the one in front.
                    self.app.dispatch(import);
                } else if self.app.clip_file_drop(&path) {
                    // A clip out of another tool is one of the graph in front.
                } else if let Some(shot) = self.app.cinematic_file_drop(&path) {
                    // A camera animation is a shot of the cinematic in front.
                    for action in shot {
                        self.app.dispatch(action);
                    }
                } else {
                    let package = match self.app.frame.chain.current().map(|l| &l.address) {
                        Some(studio::app::graph::Address::Other { kind, rest }) if kind == "pkg" => Some(rest.clone()),
                        _ => None,
                    };
                    self.app.dispatch(Action::Drop {
                        payload: studio::app::interact::Payload::Files(vec![path]),
                        target: studio::app::interact::Target::Window { package },
                    });
                }
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = win.redraw(&mut self.app, &mut self.api) {
                    eprintln!("h2studio: {e:#}");
                }
                self.drawn = true;
            }
            _ => {}
        }
        if self.app.should_quit() {
            if self.save_session && let Err(why) = self.app.save_session_snapshot() {
                eprintln!("h2studio: the workspace was not saved: {why}");
            }
            if self.save_session {
                self.app.end_run();
            }
            win.shutdown(&self.app);
            event_loop.exit();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(all(target_os = "macos", feature = "rules-web"))]
        self.pump_rules_view();
        // The sources and the last level, once the window is on screen.
        if self.drawn
            && let Some(startup) = self.startup.take()
        {
            startup.run(&mut self.app);
            self.redraw.wake(std::time::Instant::now(), "startup");
        }
        // A level read on its worker, before the agent calls waiting on it.
        if self.app.poll_loads() {
            self.redraw.wake(std::time::Instant::now(), "level loaded");
        }
        // A Continue whose level did not land returns to Home.
        if self.app.settle_continue() {
            self.redraw.wake(std::time::Instant::now(), "continue settled");
        }
        // A seek of the game lands, a release included, whether or not the
        // preview plays or the Cinematics panel is open.
        if self.app.cinematic_seek_pump() {
            self.redraw.wake(std::time::Instant::now(), "cinematic seek");
        }
        if self.app.update.poll() {
            self.app
                .info("ick update ready. Restart from the bar to use it.");
            self.redraw
                .wake(std::time::Instant::now(), "release update");
        }
        if self.win.as_ref().is_some_and(|w| w.studio.native_menu_picked()) {
            self.redraw.wake(std::time::Instant::now(), "menu");
        }
        // Agent calls run between frames, on the app the window draws.
        let served = {
            let _t = studio::perf::span("agent.pump");
            if let Some((_, rx)) = &self.listening {
                self.api.pump(&mut self.app, rx)
            } else {
                self.api.run_preview_asks(&mut self.app);
                self.api.settle_waits(&mut self.app);
                0
            }
        };
        let now = std::time::Instant::now();
        if served > 0 {
            self.redraw.wake(now, "agent");
        }
        // The game's picture is read every turn while a pane shows it, so
        // the game's copier never idles out on frames nobody took
        // (`play::picture`).
        // The surface slots Studio drew with go back to the game once the
        // GPU is done with them (`Picture::releases_pending`).
        if let Some(w) = &self.win
            && self.app.pairing.pictures().any(|p| p.releases_pending())
        {
            let _ = w.device.poll(wgpu::PollType::Poll);
        }
        // A frame is one redraw, not an input burst. Extending the input
        // linger on each arrival would redraw the same texture at full rate
        // between frames, even on a quiet or low-rate connection.
        let picture_ready = self.app.pairing.pictures_mut().fold(false, |any, p| p.pump(now) || any);
        // Pop out, snap back or raise the Game window, as asked.
        if let Some(w) = self.win.as_mut()
            && w.place_game(event_loop, &mut self.app)
        {
            self.redraw.wake(now, "game window");
        }
        // A `shell.capture` waits for a frame: drawn now, covered or not,
        // then the next normal frame shows the window again.
        if self.app.window_capture.wanted()
            && let Some(w) = self.win.as_mut()
        {
            if let Err(e) = w.redraw(&mut self.app, &mut self.api) {
                eprintln!("h2studio: capture frame: {e:#}");
            }
            self.redraw.wake(now, "capture");
            event_loop.set_control_flow(ControlFlow::Poll);
        }
        let Some(w) = &self.win else {
            return;
        };
        // Frames at full rate while anything moves or is held; else one
        // every tick (studio::perf::Redraw, docs/apps/studio/agent-api/agent-api.md,
        // "studio.perf").
        let held = (!self.keys.is_empty() || !self.buttons.is_empty()).then_some("held");
        let busy = held
            .or(w.studio.busy())
            .or(picture_ready.then_some("picture"))
            .or(self.app.loads.busy().then_some("loading"))
            .or(self.app.reads.busy().then_some("reading"))
            .or(self.app.saves.busy().then_some("saving"))
            .or(self.app.cinematics.seek.busy().then_some("cinematic seek"))
            .or(self.api.sweeping().then_some("sweep"));
        match self.redraw.next(now, busy) {
            studio::perf::Next::Draw(_) if w.covered && now < self.redraw_covered_at => {
                // A covered window still takes the game's frames every few
                // ms (an atomic read, no draw), and gives each back: the
                // game's copier never waits on slots nobody looks at.
                let shown = self.app.pairing.pictures().any(|p| p.is_shown(now));
                let until = if shown {
                    self.redraw_covered_at.min(now + std::time::Duration::from_millis(4))
                } else {
                    self.redraw_covered_at
                };
                event_loop.set_control_flow(ControlFlow::WaitUntil(until));
            }
            studio::perf::Next::Draw(why) => {
                if w.covered {
                    self.redraw_covered_at = now + COVERED_RETRY;
                }
                self.redraw.drew(now);
                studio::perf::with(|r| r.reason = why);
                event_loop.set_control_flow(ControlFlow::Poll);
                w.window.request_redraw();
                if let Some(game) = &w.game {
                    game.window.request_redraw();
                }
            }
            studio::perf::Next::Idle(until) => {
                studio::perf::with(|r| r.skipped += 1);
                // A shown game picture is looked at every few ms: a new
                // frame wakes the loop (it is an atomic read, not a draw).
                let shown = self.app.pairing.pictures().any(|p| p.is_shown(now));
                let until = if shown { until.min(now + std::time::Duration::from_millis(4)) } else { until };
                event_loop.set_control_flow(ControlFlow::WaitUntil(until));
            }
        }
    }
}
