//! h2studio: the Dear ImGui editor suite. See crates/apps/studio/README.md.
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use dear_imgui_rs::{Context, PopupQueryFlags};
use dear_imgui_wgpu::{FramebufferExtent, GammaMode, WgpuInitInfo, WgpuRenderer};
use dear_imgui_winit::{HiDpiMode, WinitPlatform};
use serde_json::{Value, json};
use studio::app::game_window::{Placement, Rect as GameRect};
use studio::app::{Action, App, RestartWriter, ToolKind};
use studio::ui::Studio;
use studio::viewport::Gpu;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
#[cfg(target_os = "macos")]
use winit::platform::macos::WindowAttributesExtMacOS;
use winit::window::{Window, WindowId};

mod library;
mod restart_window;
#[cfg(all(target_os = "macos", feature = "rules-web"))]
mod rules_window;
mod side_window;
mod splash_window;

use restart_window::SavedWindow;
use side_window::SideWindow;
use splash_window::SplashWindow;

// Counted for `studio.perf`'s allocations per frame (studio::perf).
#[global_allocator]
static ALLOCATOR: studio::perf::Counting<mem_watch::TaggedAllocator> =
    studio::perf::Counting(mem_watch::TaggedAllocator);

const USAGE: &str = "usage: h2studio call <call> [args] | h2studio mcp [--help] | h2studio extract <map> [--help] | h2studio --serve [--socket PATH] [...] | h2studio <file.h2film | screenshot.png>
       h2studio [--socket PATH | --no-listen] [--disc <iso> | --map <file.map> | --folder <maps dir>] \
[--halo1 <iso|maps dir>] [--mappack <iso|folder>] [--data <dir>] [--package <dir>[#H1|#H2]] [--halo1-map <map>] [--overlay on|off] [--tool scenario|tags|scripts|textures|playlists|ui-screens|hud] [--hs-doc <hs_doc.txt>] [--tags-map <map>] [--tag <group>:<path>] [--ui-screen <screen>/<state> [--ui-press up,a,...]] \
[--hud-map <map>|--hud-package <key>] [--hud <nhdt name>] [--hud-widget <name>] [--pick <map>] [--select <block>:<index>] [--hopper <file.dat>|default] \
[--playlist <1..16>] [--preset <n>] \
[--focus] [--camera <yaw>,<pitch>,<distance>] [--dialog unsaved|edit-target] \
[--no-disc] [--nudge <x>,<y>,<z>] [--screenshot <out.png> [--size <w>x<h>] [--scale <s>] [--do <steps>] \
[--crop <target>]... [--pad <points>] [--crop-height <points>] [--callout <target>=<badge>]...]
--serve: the agent API with no window (docs/apps/studio/agent-api/agent-api.md); the window listens too, \
on --socket, else $H2_STUDIO, else the cache directory's studio.sock (--no-listen: not at all). \
`h2studio call` (or `h2 studio`) is the client. --with-stdin: --serve ends when its stdin does. \
--isolated: serve with private data, config, cache, game discovery and socket. \
h2studio mcp gives an AI Studio's tools (docs/apps/studio/agent-api/studio-tools.md).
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
    /// A private serve session for tools that open their own copy of Studio.
    isolated: bool,
    /// `--serve` ends when its stdin does.
    with_stdin: bool,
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
        isolated: false,
        with_stdin: false,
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
            "--isolated" => a.isolated = true,
            "--with-stdin" => a.with_stdin = true,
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
    if a.isolated {
        let private = |name| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
        if !a.serve || a.screenshot.is_some() || !a.socket.as_ref().is_some_and(|p| p.is_absolute()) {
            bail!("--isolated requires --serve and an absolute --socket");
        }
        if private("H2_DATA").as_ref() != a.data.as_ref() || a.data.is_none()
            || private("H2_CACHE_ROOT").is_none() || private("H2_CONFIG_ROOT").is_none()
        {
            bail!("--isolated needs absolute H2_DATA, H2_CACHE_ROOT and H2_CONFIG_ROOT, with --data equal to H2_DATA");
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
    let title = app.restart_opening().map(|title| studio::brand::title(Some(title)))
        .unwrap_or_else(|| app.title());
    format!("{} \u{b7} {}", title, ::app::BuildInfo::baked().sha)
}

fn imgui_err(e: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("{e}")
}

fn ini_path() -> PathBuf {
    content::store::default_data_root().join("h2studio.ini")
}

fn theme_file() -> PathBuf {
    ini_path().with_extension("theme")
}

fn save_theme(theme: studio::theme::Theme) -> Result<(), String> {
    let path = theme_file();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|why| why.to_string())?;
    }
    std::fs::write(path, theme.key()).map_err(|why| why.to_string())
}

fn window_theme() -> Option<winit::window::Theme> {
    use studio::theme::Theme;
    match studio::theme::choice() {
        Theme::Dark => Some(winit::window::Theme::Dark),
        Theme::Light => Some(winit::window::Theme::Light),
        Theme::System => None,
    }
}

fn main() -> Result<()> {
    // A start from ick.app's Dock tile goes through the app's script, and
    // comes back here.
    studio::dock_start::hand_over();
    #[cfg(windows)]
    if studio::console_window::leave() {
        return Ok(());
    }
    let ended = run();
    #[cfg(windows)]
    if let Err(e) = &ended {
        studio::console_window::tell(&format!("{e:#}"));
    }
    ended
}

fn run() -> Result<()> {
    let started = Instant::now();
    // The games, before any subcommand runs: a sandbox file names its games
    // by their keys, and the level store's games are theirs.
    boot::register_games();
    // The agent API's client: `h2studio call <call> [args]`.
    if std::env::args().nth(1).as_deref() == Some("call") {
        return studio_proto::cli::run("h2studio call", std::env::args().skip(2).collect());
    }
    // Studio's tools for an AI, as an MCP server on stdio: `h2studio mcp`.
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        library::install();
        return studio_proto::mcp::run(std::env::args().skip(2).collect());
    }
    // A server of tools the owner added, for the assistant.
    if std::env::args().nth(1).as_deref() == Some(studio::assistant::serve::VERB) {
        return studio::assistant::serve::run(std::env::args().skip(2).collect());
    }
    // What ick speaks to Ollama through, for the assistant.
    if std::env::args().nth(1).as_deref() == Some(studio::assistant::ollama::VERB) {
        return studio::assistant::ollama::run();
    }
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
    // An assistant tried on twenty small jobs, with no window: `h2studio tasks`.
    if std::env::args().nth(1).as_deref() == Some("tasks") {
        library::install();
        return studio::tasks::command(&std::env::args().skip(2).collect::<Vec<_>>());
    }
    let args = args()?;
    if args.isolated {
        studio::play::pair::isolate_discovery();
    } else {
        // Expired captures, old bakes and dead sockets, in the background
        // at most every six hours (docs/runtime/vfs/storage.md, "Tidying").
        host_dirs::tidy::run_due(&[]);
        let _ = std::thread::Builder::new()
            .name("tidy-temp".into())
            .spawn(|| host_dirs::tidy::studio_temp(&std::env::temp_dir()));
    }
    let window_session = !args.serve && args.screenshot.is_none();
    if window_session && studio::update::run_from_build_copy()? {
        return Ok(());
    }
    library::install();
    if args.serve && args.with_stdin {
        studio::stop::with_stdin();
    }
    // This Studio's temporary play copies go after its game.
    let _scratch = studio::play::launch::ScratchGuard;
    let data = args
        .data
        .clone()
        .unwrap_or_else(content::store::default_data_root);
    mem_watch::start(&data, option_env!("H2_BUILD_SHA"));
    let mut app = App::new();
    if args.isolated {
        app.live_account = studio::app::live_account::LiveAccount::isolated();
    }
    app.loads.stream_details = args.serve || window_session;
    // Edits are lines in the edit target (docs/apps/studio/studio-redesign.md).
    app.edits_to_target();
    if let Some(d) = &args.data {
        app.set_data_root(d.clone());
    }
    app.scripts.doc_path = args.hs_doc.clone();
    // The field panel's, the workspace's and the frame's settings live in the layout's
    // file (`shutdown`).
    let preferred = std::fs::read_to_string(theme_file()).ok()
        .and_then(|s| studio::theme::Theme::parse(s.trim())).unwrap_or_default();
    studio::theme::init_theme(preferred, false, save_theme);
    let ini = std::fs::read_to_string(ini_path()).unwrap_or_default();
    app.tag_fields = studio::fields::Settings::from_ini(&ini);
    app.workspace = studio::app::workspace::Workspace::from_ini(&ini);
    app.pairing.game_audio = studio::play::pair::game_audio_from_ini(&ini);
    if let Some(start) = studio::play::pair::game_start_from_ini(&ini) {
        app.pairing.set_game_start(start);
    }
    app.pairing.game_warms = studio::play::pair::game_warms_from_ini(&ini);
    if args.isolated {
        app.pairing.set_game_start(studio::play::pair::GameStart::Never);
        app.pairing.game_warms = false;
    }
    app.pairing.trial_options = studio::play::try_it::TryOptions::from_ini(&ini);
    app.frame.read_ini(&ini);
    app.model_view.backdrop = studio::app::pose_background::Backdrop::from_ini(&ini);
    app.pose.background = app.model_view.backdrop.background();
    app.preview_light.restore_ini(&ini);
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
    app.no_window = !window_session;
    // A no-disc window with its own data directory has its own workspace.
    let normal_session = window_session && (!args.no_disc || args.data.is_some());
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
    let workspace = normal_session && !explicit_document && !scripted;
    if normal_session {
        app.begin_run(workspace);
    }
    let record = if window_session {
        app.read_window_restart(args.restore.as_deref(), workspace)
    } else {
        None
    };
    let restored = record.is_some();
    let held = !restored && app.continue_check().is_some();
    let mut saved_window = SavedWindow::default();
    if let Some(view) = record.as_ref().and_then(|record| record.get("window")).or_else(|| app.held_window_record()) {
        match serde_json::from_value(view.clone()) {
            Ok(window) => saved_window = window,
            Err(why) => app.notice(format!("Restart: window placement was skipped ({why})")),
        }
    }
    if let Some(record) = record {
        app.prepare_window_restart(record, started);
    }
    let sources: Vec<PathBuf> = [disc, mappack, halo1].into_iter().flatten().collect();
    let mut startup = None;
    if restored || (!held && window_session && !names_document && !scripted) {
        if !restored && let Some(first) = sources.first() {
            app.info(format!("Opening {}", first.display()));
        }
        startup = Some(Startup { sources, restored });
    } else if !held {
        for src in sources {
            app.dispatch(Action::OpenSource(src));
        }
        if !window_session && let Some(file) = &args.restore {
            restore_from(&mut app, file);
        }
    }
    // A handoff's workspace takes precedence over document arguments from
    // the original launch. The same arguments still supply data and socket paths.
    if !restored {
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
    // The person's devices are reached from here on, and not by a render or
    // a check that ends above.
    if !args.isolated {
        studio::app::device_machine::begin(&mut app, !args.serve);
    }
    if args.serve {
        return serve(app, &socket, args.isolated);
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
                // The listener of the assistant's tools: the whole API but the
                // owner's verdicts (docs/apps/studio/assistant.md, "Scope").
                let chat = studio::api::server::chat_socket(&socket);
                match l.0.chat(&chat) {
                    Ok(c) => {
                        app.set_chat_socket(Some(chat));
                        chat_listener = Some(c);
                    }
                    Err(e) => app.info(format!("the assistant's tools are off: {e}")),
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
    app.update.watch_studio();
    let data_root = app.data_root();
    app.update.load_settings(&data_root);
    let writer = match RestartWriter::spawn() {
        Ok(writer) => {
            app.enable_restart_drafts();
            Some(writer)
        }
        Err(why) => {
            app.error(format!("The workspace writer did not start ({why})"));
            None
        }
    };
    app.update.set_can_relaunch(writer.is_some());
    // The app menu and the Dock read the process name (src/brand.rs).
    Studio::name_process();
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    #[cfg(all(feature = "native", debug_assertions))]
    {
        let proxy = event_loop.create_proxy();
        if let Err(why) = studio::theme::start_live_look(&data_root, move || {
            let _ = proxy.send_event(());
        }) {
            eprintln!("h2studio: live values worker: {why}");
        }
    }
    // An agent request wakes an idle window (studio::perf::Redraw).
    let proxy = event_loop.create_proxy();
    studio::api::server::set_waker(move || {
        let _ = proxy.send_event(());
    });
    // So does a press on a notice of a job that ended.
    host_shell::notice::on_press(studio::api::server::wake);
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
        splash: None,
        win: None,
        api,
        listening,
        _chat_listener: chat_listener,
        _director_listener: director_listener,
        redraw,
        redraw_covered_at: std::time::Instant::now(),
        save_session: normal_session,
        writer,
        save_window: saved_window,
        checkpoint: None,
        checkpoint_at: Instant::now() + CHECKPOINT_INTERVAL,
        checkpoint_writing: false,
        finalising: false,
        handoff: None,
        reach: Default::default(),
        keys: Default::default(),
        buttons: Default::default(),
    };
    event_loop.run_app(&mut runner)?;
    if let Some((launch, file)) = runner.handoff.take() {
        drop(runner);
        launch.relaunch(&file)?;
    }
    Ok(())
}

/// How long `--serve` waits for a request before running the game link.
const SERVE_FRAME: std::time::Duration = std::time::Duration::from_millis(16);

/// `h2studio --serve`: the agent API with no window, until a signal
/// ([`studio::stop`]). What it runs is let go of on the way out.
fn serve(mut app: App, socket: &std::path::Path, isolated: bool) -> Result<()> {
    studio::stop::watch();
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
    let mut api = if isolated { studio::api::Api::isolated() } else { studio::api::Api::new() };
    // The game link runs here as it does between the window's frames.
    let mut play = studio::play::Play::discovering();
    play.update(&mut app);
    while studio::stop::asked().is_none() && api.serve_once(&mut app, &mut play, &rx, SERVE_FRAME) {}
    studio::stop::say();
    Ok(())
}

/// The level and chain the Studio before a restart kept (`--restore`).
fn restore_from(app: &mut App, file: &std::path::Path) {
    match std::fs::read_to_string(file)
        .map_err(|e| e.to_string())
        .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()))
        .and_then(studio::restart_record::open)
    {
        Ok(snapshot) => app.apply_restore(&snapshot),
        Err(e) => app.error(format!("restart: {} was not read: {e}", file.display())),
    }
    let _ = std::fs::remove_file(file);
}

/// Work deferred until a window or splash has had a frame.
struct Startup {
    sources: Vec<PathBuf>,
    restored: bool,
}

impl Startup {
    fn run(self, app: &mut App) {
        if self.restored {
            app.start_window_restart();
        } else {
            app.frame.panes.fresh = true;
            app.start_on_home();
            for src in self.sources {
                app.dispatch(Action::OpenSource(src));
            }
        }
    }
}

const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(3);

/// How often a covered window tries a frame ([`Win::covered`]).
const COVERED_RETRY: std::time::Duration = std::time::Duration::from_millis(100);

struct Runner {
    /// Opened after the splash's first frame, or the window's ([`Startup`]).
    startup: Option<Startup>,
    /// Shown in the place of the window while [`Startup`] runs.
    splash: Option<SplashWindow>,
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
    /// The listener of the assistant's tools, beside the agent API's socket on its queue.
    _chat_listener: Option<studio::api::server::Listener>,
    /// The Director's listener, beside the agent API's socket on its queue.
    _director_listener: Option<studio::api::server::Listener>,
    /// When the window draws: on input, agent requests and motion.
    redraw: studio::perf::Redraw,
    /// The next frame tried while the window is covered ([`Win::covered`]).
    redraw_covered_at: std::time::Instant,
    save_session: bool,
    writer: Option<RestartWriter>,
    save_window: SavedWindow,
    checkpoint: Option<Value>,
    checkpoint_at: Instant,
    checkpoint_writing: bool,
    finalising: bool,
    handoff: Option<(studio::update::LaunchImage, PathBuf)>,
    /// The system's notifications, and the Dock icon or the taskbar.
    reach: studio::app::notices::Reach,
    /// Keys and mouse buttons held: the viewport's fly keys and drags
    /// draw at full rate until released.
    keys: std::collections::HashSet<winit::keyboard::PhysicalKey>,
    buttons: std::collections::HashSet<winit::event::MouseButton>,
}

struct Win {
    preference: studio::theme::Theme,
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
    /// The controllers plugged in, for what asks for one.
    pads: studio::pads::Pads,
    title: String,
    /// The Game panel popped out (`GameWin`), while it is.
    game: Option<GameWin>,
    /// The last frame without Guilty Spark, so that he can float over it
    /// (docs/apps/studio/spark.md, "What the float costs").
    layer: spark_portrait::layer::Layer,
    /// When this window last drew a frame: the Game window draws alone
    /// only while it does not (`Win::redraw_game_alone`).
    drew: std::time::Instant,
    /// The surface gave no frame because the window is covered, minimized
    /// or on another Space. While it is, frames are tried every
    /// [`COVERED_RETRY`], not at full rate: a camera move still under way
    /// keeps Studio busy, and polling a surface that gives nothing spun a
    /// core.
    covered: bool,
    restart_blocked: bool,
    // Declared last: dropped after the platform and renderer. `None` only
    // while a side window's context is current (`side_window`).
    ctx: Option<Context>,
}

impl Win {
    /// `shown`: at once, not after the splash.
    fn new(event_loop: &ActiveEventLoop, title: String, shown: bool, saved: &SavedWindow) -> Result<Self> {
        let system = event_loop.system_theme() == Some(winit::window::Theme::Light);
        studio::theme::init_theme(studio::theme::choice(), system, save_theme);
        let look = Window::default_attributes().with_theme(window_theme()).with_title(&title).with_inner_size(LogicalSize::new(1600.0, 1000.0)).with_visible(shown);
        let look = saved.attributes(look, event_loop);
        // Studio draws the title row itself (`ui::shell::chrome`), with the
        // system's lights over it.
        #[cfg(target_os = "macos")]
        let look = look.with_titlebar_transparent(true).with_title_hidden(true).with_fullsize_content_view(true);
        let window = Arc::new(event_loop.create_window(look)?);
        display_rate(&window);
        // Unbundled, the editor gives its Dock tile ick's mark, the icon
        // ick.app carries. Run from ick.app (its start script sets
        // H2_STUDIO_APP), the bundle's icon stays
        // (crates/apps/cli/src/studio_app.rs).
        if std::env::var_os("H2_STUDIO_APP").is_none()
            && let Ok(png) = app_icon::ick::png(512)
        {
            app_icon::set_dock_icon_png(&png);
        }
        // The one the pictures of agents and of the menu pages are drawn
        // with too, on devices of their own.
        let instance = gfx::GfxContext::shared_instance();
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
        let mut studio = Studio::new(fonts);
        studio.can_read_picture();
        studio.floats_spark();
        studio.spark_comes_out();
        Ok(Self {
            #[cfg(all(target_os = "macos", feature = "rules-web"))]
            rules: Default::default(),
            preference: studio::theme::choice(),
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
            pads: studio::pads::Pads::default(),
            title,
            game: None,
            layer: Default::default(),
            drew: std::time::Instant::now(),
            covered: false,
            restart_blocked: false,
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

    fn redraw(&mut self, app: &mut App, api: &mut studio::api::Api) -> Result<bool> {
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
        r
    }

    /// Guilty Spark a moment later, over the last frame. Nothing else is
    /// built or drawn.
    fn float(&mut self) {
        if !self.layer.keeps() {
            return;
        }
        let _t = studio::perf::span("ui.spark.float");
        let Some(him) = self.studio.spark_drift(&self.device, &self.queue) else { return };
        let wgpu::CurrentSurfaceTexture::Success(frame) = self.surface.get_current_texture() else { return };
        if !self.layer.has(&frame.texture) {
            return;
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.layer.put(&self.device, &mut enc, &frame.texture, Some(him));
        self.queue.submit([enc.finish()]);
        self.queue.present(frame);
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
        self.pads.hold(self.game.as_ref().is_some_and(|g| g.side.window.has_focus()), studio::pads::side(app));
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
            game.side.window.focus_window();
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

    /// The controller for the frame about to be drawn, with this window in
    /// `front` of the others or not.
    fn feed_pads(&mut self, app: &mut App, front: bool) -> Result<()> {
        let io = main_ctx(&mut self.ctx)?.io_mut();
        let over = self.pads.feed(front, studio::pads::side(app), |key, down, v| {
            io.add_key_analog_event(key, down, v);
        });
        app.pairing.hands.fed(over);
        Ok(())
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
            // Nothing is flown in it either: a game gets its controller back.
            if self.covered {
                self.feed_pads(app, false)?;
            }
            self.studio.service_hidden(app);
            return Ok(false);
        }
        let front = self.window.has_focus();
        self.pads.hold(front || self.game.as_ref().is_some_and(|g| g.side.window.has_focus()), studio::pads::side(app));
        self.feed_pads(app, front)?;
        self.studio.take_menu_picks(app, main_ctx(&mut self.ctx)?.io_mut(), front);
        studio::theme::refresh(main_ctx(&mut self.ctx)?.style_mut());
        self.platform
            .prepare_frame(main_ctx(&mut self.ctx)?, &self.window)
            .map_err(imgui_err)?;
        #[cfg(all(target_os = "macos", feature = "rules-web"))]
        studio::ui::rules_slot::begin();
        #[cfg(all(feature = "native", debug_assertions))]
        studio::theme::apply_live_look(main_ctx(&mut self.ctx)?.style_mut());
        let pixels = frame.as_ref().map_or([self.config.width, self.config.height], |f| {
            [f.texture.width(), f.texture.height()]
        });
        let ui = studio::theme::typography::frame(main_ctx(&mut self.ctx)?, pixels, self.config.format);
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
        self.restart_blocked = ui.io().want_text_input()
            || ui.is_any_item_active() || ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP);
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
                    width: pixels[0],
                    height: pixels[1],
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
        // He is not in the interface's own picture: a window at rest keeps
        // that one, and he floats over it until the next frame.
        let him = self.studio.spark_put();
        let rests = shot.is_none() && self.studio.spark_floats() && studio::perf::with(|r| r.reason == "tick");
        let view = match him {
            Some(_) if rests => self.layer.page(&self.device, target),
            _ => target.create_view(&Default::default()),
        };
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
            let pending = studio::theme::typography::finish(main_ctx(&mut self.ctx)?, consumer).map_err(imgui_err)?;
            self.renderer
                .render(
                    pending,
                    &mut pass,
                    FramebufferExtent::from_texture(target),
                )
                .map_err(imgui_err)?;
        }
        match him {
            Some(him) if rests => self.layer.put(&self.device, &mut enc, target, Some(him)),
            Some(him) => self.layer.over(&self.device, &mut enc, target, him),
            None => self.layer.forget(),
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
            if app.restart_needs_view_observation() {
                let observed = self.studio.restart_views(app);
                app.restart_view_observed(observed);
            }
            app.restart_frame_presented();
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
        ini.push_str(&studio::play::pair::game_start_ini(app.pairing.game_start(), app.pairing.game_warms));
        ini.push_str(&app.frame.ini());
        ini.push_str(&app.model_view.backdrop.ini());
        ini.push_str(&app.pairing.trial_options.ini());
        ini.push_str(&app.preview_light.ini_fields());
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

/// Studio's own context, current except while a side window's is.
fn main_ctx(ctx: &mut Option<Context>) -> Result<&mut Context> {
    ctx.as_mut()
        .ok_or_else(|| anyhow!("ick's Dear ImGui context is not current"))
}

/// The Game window: the Game panel popped out into an OS window of
/// Studio's own (docs/apps/studio/game-view.md, "Pop out"), a
/// [`SideWindow`]. It draws `studio::ui::game_window` (the one picture and
/// a slim bar) right after the main window's frame.
struct GameWin {
    side: SideWindow,
    ui: studio::ui::game_window::GameWindowUi,
}

impl GameWin {
    fn open(event_loop: &ActiveEventLoop, win: &mut Win, rect: GameRect) -> Result<Self> {
        let [min_w, min_h] = studio::app::game_window::MIN_SIZE;
        let mut look = Window::default_attributes()
            .with_title("Game")
            .with_inner_size(LogicalSize::new(rect.size[0], rect.size[1]))
            .with_min_inner_size(LogicalSize::new(min_w, min_h));
        if let Some([x, y]) = rect.pos {
            look = look.with_position(LogicalPosition::new(x, y));
        }
        let (side, ()) = SideWindow::open(event_loop, win, look, studio::game_window_context)?;
        display_rate(&side.window);
        Ok(Self { side, ui: Default::default() })
    }

    /// The window's frame in logical points, for the next pop-out.
    fn rect(&self) -> GameRect {
        let scale = self.side.window.scale_factor();
        let size = self.side.window.inner_size().to_logical::<f64>(scale);
        let pos = self.side.window.outer_position().ok().map(|p| {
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
        let Self { side, ui } = self;
        if side.draw(main, device, queue, gfx, |frame, gpu| ui.frame(frame, app, studio, gpu))? {
            for picture in app.pairing.pictures_mut() {
                picture.after_submit(queue);
            }
        }
        Ok(())
    }

    /// Close it. Returns its last frame, for the next pop-out.
    fn close(self, main: &mut Option<Context>) -> GameRect {
        let rect = self.rect();
        self.side.close(main);
        rect
    }
}

/// The game copies its picture no faster than the display `window` is on
/// shows it. A window that is not shown yet is on none.
fn display_rate(window: &Window) {
    if let Some(mhz) = window.current_monitor().and_then(|m| m.refresh_rate_millihertz()) {
        studio::play::picture::set_display_hz(mhz.div_ceil(1000));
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
            && let Err(e) = game.side.handle(&mut win.ctx, &event)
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
                self.app.notices.front(*focused);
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
                    game.side.resize(&win.device);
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

    /// The splash goes, and the window it stood for comes up.
    fn end_splash(&mut self) {
        let (Some(splash), Some(win)) = (self.splash.take(), self.win.as_mut()) else {
            return;
        };
        win.window.set_visible(true);
        display_rate(&win.window);
        let size = win.window.inner_size();
        win.resize(size.width, size.height);
        win.window.focus_window();
        // What he did behind the splash nobody saw.
        win.studio.spark_comes_out();
        win.covered = false;
        // Last, so there is always a window of ick's on the screen.
        splash.close(win);
        self.redraw.wake(std::time::Instant::now(), "shown");
    }
}

impl Runner {
    fn snapshot(&mut self, drafts: bool) -> Value {
        let mut snapshot = self.app.checkpoint_snapshot();
        if let Some(win) = self.win.as_ref() {
            self.save_window.remember(&win.window);
            if !self.app.restart_record_waits() && !snapshot["world"].is_null() {
                let camera = win.studio.world_camera_for_restart(&self.app);
                snapshot["world"]["camera"] = json!(studio::restart_record::CameraRecord::from_camera(&camera));
            }
            if !self.app.restart_record_waits() || snapshot["views"].is_null() {
                snapshot["views"] = win.studio.restart_views(&self.app);
            }
        }
        snapshot["window"] = json!(self.save_window);
        if drafts {
            snapshot["string_drafts"] = json!(self.app.restart_string_drafts());
        } else {
            snapshot.as_object_mut().expect("workspace record").remove("string_drafts");
        }
        snapshot.as_object_mut().expect("workspace record").remove("draft_report");
        snapshot.as_object_mut().expect("workspace record").remove("from_pid");
        snapshot
    }

    fn finish_or_checkpoint(&mut self, event_loop: &ActiveEventLoop) -> bool {
        let written = self.writer.as_ref().map(RestartWriter::written).transpose();
        match written {
            Ok(Some(Some(written))) => {
                if written.final_write {
                    match written.result {
                        Ok(()) => self.finish_exit(event_loop),
                        Err(why) => self.exit_failed(&why),
                    }
                    return true;
                }
                self.checkpoint_writing = false;
                if let Err(why) = written.result {
                    self.checkpoint = None;
                    self.app.notice(format!("Workspace checkpoint failed ({why})"));
                }
            }
            Err(why) => {
                self.writer = None;
                if self.finalising {
                    self.exit_failed(&why);
                    return true;
                }
                self.app.update.set_can_relaunch(false);
                self.app.notice(format!("Workspace checkpoint failed ({why})"));
            }
            _ => {}
        }
        if self.finalising {
            event_loop.set_control_flow(ControlFlow::Wait);
            return true;
        }
        if self.app.should_quit() && self.win.is_some() {
            self.start_exit(event_loop);
            return true;
        }
        let now = Instant::now();
        if now >= self.checkpoint_at && self.save_session && self.app.owns_workspace()
            && self.app.checkpoint_available() && !self.app.loads.busy()
            && !self.checkpoint_writing && self.writer.is_some() && self.drawn
        {
            self.checkpoint_at = now + CHECKPOINT_INTERVAL;
            let snapshot = self.snapshot(true);
            if self.checkpoint.as_ref() != Some(&snapshot) {
                let sent = self.writer.as_ref().expect("writer checked").queue(
                    Some(self.app.session_dir()), None, snapshot.clone(), false,
                );
                match sent {
                    Ok(()) => {
                        self.checkpoint_writing = true;
                        self.checkpoint = Some(snapshot);
                    }
                    Err(why) => self.app.notice(format!("Workspace checkpoint failed ({why})")),
                }
            }
        }
        false
    }

    fn start_exit(&mut self, event_loop: &ActiveEventLoop) {
        let restart = self.app.update.relaunch_requested();
        if restart {
            match self.app.update.prepare_relaunch() {
                Ok(launch) => self.handoff = Some((launch, studio::update::restore_path())),
                Err(why) => {
                    self.exit_failed(&why.to_string());
                    return;
                }
            }
        }
        let session = (self.save_session && self.app.owns_workspace() && self.app.workspace_can_write())
            .then(|| self.app.session_dir());
        if self.writer.is_none() || (session.is_none() && self.handoff.is_none()) {
            if restart {
                self.exit_failed("the workspace writer is unavailable");
            } else {
                self.finish_exit(event_loop);
            }
            return;
        }
        let mut snapshot = self.snapshot(restart);
        let handoff = self.handoff.as_ref().map(|(_, file)| file.clone());
        if handoff.is_some() {
            snapshot["from_pid"] = json!(std::process::id());
        }
        match self.writer.as_ref().expect("writer checked").queue(session, handoff, snapshot, true) {
            Ok(()) => {
                self.finalising = true;
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            Err(why) => self.exit_failed(&why),
        }
    }

    fn exit_failed(&mut self, why: &str) {
        self.handoff = None;
        self.finalising = false;
        self.app.cancel_window_exit();
        self.app.error(format!("ick stayed open ({why})"));
        self.redraw.wake(Instant::now(), "restart refused");
        if let Some(win) = &self.win {
            win.window.request_redraw();
        }
    }

    fn finish_exit(&mut self, event_loop: &ActiveEventLoop) {
        if self.save_session {
            self.app.note_work_now();
            self.app.end_run();
        }
        if let Some(win) = self.win.as_mut() {
            if let Some(splash) = self.splash.take() {
                splash.close(win);
            }
            win.shutdown(&self.app);
        }
        event_loop.exit();
    }
}

impl ApplicationHandler for Runner {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.win.is_none() {
            // A plain start has the splash first, and the window after it.
            let restored = self.startup.as_ref().is_some_and(|s| s.restored);
            let opening = self.startup.as_ref().filter(|s| !s.restored)
                .map(|s| s.sources.first().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()));
            let created_at = Instant::now();
            match Win::new(event_loop, window_title(&self.app), opening.is_none() && !restored, &self.save_window) {
                Ok(mut w) => {
                    self.app.report_restart("window", json!(self.save_window), created_at);
                    if let Some(opening) = opening {
                        match SplashWindow::open(event_loop, &mut w, opening) {
                            Ok(splash) => self.splash = Some(splash),
                            Err(e) => {
                                eprintln!("h2studio: the splash did not open: {e:#}");
                                w.window.set_visible(true);
                            }
                        }
                    }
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
                    if restored {
                        // Some compositors give a surface while it is still
                        // hidden, so the first frame can already be queued.
                        self.drawn = matches!(w.redraw(&mut self.app, &mut self.api), Ok(true));
                        w.window.set_visible(true);
                        w.window.request_redraw();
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
        if self.finalising {
            return;
        }
        if matches!(&event,
            WindowEvent::MouseInput { state: ElementState::Pressed, .. }
            | WindowEvent::KeyboardInput { event: winit::event::KeyEvent { state: ElementState::Pressed, .. }, .. }
            | WindowEvent::Ime(winit::event::Ime::Commit(_))
            | WindowEvent::DroppedFile(_)
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::Touch(_)
        ) {
            self.app.restart_user_input();
            if let Some(win) = self.win.as_mut() {
                win.studio.cancel_restart_views();
            }
        }
        #[cfg(all(target_os = "macos", feature = "rules-web"))]
        if self.route_rules_event(id, &event) {
            return;
        }
        let Some(win) = self.win.as_mut() else {
            return;
        };
        if let Some(splash) = self.splash.as_mut().filter(|s| s.is(id)) {
            if splash.event(win, &self.app, &event) {
                self.end_splash();
            }
            return;
        }
        if win.game.as_ref().is_some_and(|game| game.side.window.id() == id) {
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
                let now = std::time::Instant::now();
                self.app.pairing.hand.key(now);
                self.redraw.wake(now, "input");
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
                self.save_window.remember(&win.window);
                win.window.request_redraw();
            }
            WindowEvent::Moved(_) => self.save_window.remember(&win.window),
            WindowEvent::ScaleFactorChanged { .. } => {
                let size = win.window.inner_size();
                win.resize(size.width, size.height);
                win.window.request_redraw();
            }
            WindowEvent::ThemeChanged(theme) if id == win.window.id() => {
                if window_theme().is_none() {
                    studio::theme::system_changed(theme == winit::window::Theme::Light);
                    win.window.request_redraw();
                }
            }
            WindowEvent::Focused(focused) if id == win.window.id() => {
                win.studio.play.play.window_focus(&self.app, focused);
                self.app.notices.front(focused);
            }
            WindowEvent::CloseRequested => self.app.dispatch(Action::Quit),
            // Files from the Finder over the window: it is outlined, with
            // what it takes (`ui::interact::files_overlay`).
            // A trackpad pinch: the panel under the pointer zooms by it
            // (`ui::interact::pinch_take`).
            WindowEvent::PinchGesture { delta, .. } => studio::ui::interact::pinch(delta),
            WindowEvent::HoveredFile(_) => studio::ui::interact::files_hover(true),
            WindowEvent::HoveredFileCancelled => studio::ui::interact::files_hover(false),
            WindowEvent::DroppedFile(path) => {
                studio::ui::interact::files_hover(false);
                self.app.take_file(path);
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = win.redraw(&mut self.app, &mut self.api) {
                    eprintln!("h2studio: {e:#}");
                }
                self.drawn = true;
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(win) = self.win.as_mut()
            && win.preference != studio::theme::choice()
        {
            win.preference = studio::theme::choice();
            win.studio.sync_native_theme();
            win.window.set_theme(window_theme());
            if window_theme().is_none() {
                let system = event_loop.system_theme().or_else(|| win.window.theme());
                studio::theme::system_changed(system == Some(winit::window::Theme::Light));
            }
            win.window.request_redraw();
        }
        if self.finish_or_checkpoint(event_loop) {
            return;
        }
        #[cfg(all(target_os = "macos", feature = "rules-web"))]
        self.pump_rules_view();
        // The sources and the last level, once the splash or the window is
        // on screen.
        if self.splash.as_ref().map_or(self.drawn, SplashWindow::ready)
            && let Some(startup) = self.startup.take()
        {
            startup.run(&mut self.app);
            if let Some(splash) = self.splash.as_mut() {
                splash.begun();
            }
            self.redraw.wake(std::time::Instant::now(), "startup");
        }
        if let Some(splash) = &self.splash {
            // The window is not drawn at full rate behind it.
            self.app.poll_content();
            splash.again();
            if splash.over(&self.app) {
                self.end_splash();
            }
        }
        // A level read on its worker, before the agent calls waiting on it.
        if self.app.poll_loads() {
            self.redraw.wake(Instant::now(), "level loaded");
        }
        if self.win.as_ref().is_some_and(|w| w.studio.native_menu_picked()) {
            self.app.restart_user_input();
        }
        let was_restoring = self.app.restart_working();
        if let Some(views) = self.app.poll_window_restart()
            && let Some(w) = self.win.as_mut()
        {
            let at = Instant::now();
            let result = match w.studio.restore_restart_views(&mut self.app, &views) {
                Ok(()) => json!({"installed": true}),
                Err(why) => {
                    self.app.notice(format!("Restart: views were skipped ({why})"));
                    json!({"skipped": why})
                }
            };
            self.app.report_restart("views", result, at);
        }
        if was_restoring && !self.app.restart_working() {
            self.redraw.wake(Instant::now(), "workspace reopened");
        }
        if self.save_session {
            self.app.note_work();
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
            self.app.info(if self.app.update.can_restart_when_built() && self.app.update.restart_when_built() {
                "A new build of ick is ready. Restart when built is in Settings."
            } else {
                "An update of ick is ready. Restart from the status bar."
            });
            self.redraw.wake(Instant::now(), "update");
        }
        let blocked = self.splash.is_some() || !self.drawn || !self.keys.is_empty() || !self.buttons.is_empty()
            || self.win.as_ref().is_some_and(|w| w.restart_blocked)
            || self.app.pending().is_some() || self.app.loads.busy() || self.app.saves.busy()
            || self.app.restart_working()
            || self.app.session.in_gesture() || self.app.session.dragging() || self.app.terrain.dragging()
            || self.app.rules_view.composing || self.app.rules_view.focus_owner == "editor";
        if self.app.update.take_auto_restart(blocked, Instant::now()) {
            self.app.dispatch(Action::RestartStudio);
            self.redraw.wake(Instant::now(), "restart");
        }
        if self.app.should_quit() && self.finish_or_checkpoint(event_loop) {
            return;
        }
        if let Some(win) = &self.win {
            let back = self.reach.turn(&mut self.app);
            if back.forward {
                win.window.set_minimized(false);
                win.window.focus_window();
            }
            if let Some(note) = &back.note {
                studio::ui::tell_back(note);
            }
            if back.forward || back.note.is_some() {
                self.redraw.wake(std::time::Instant::now(), "notice");
            }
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
        #[cfg(all(feature = "native", debug_assertions))]
        if studio::theme::poll_live_look() {
            self.redraw.wake(now, "live look");
        }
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
            .or(self.app.faces.busy().then_some("My face"))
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
                    game.side.window.request_redraw();
                }
            }
            studio::perf::Next::Float => {
                self.redraw.floated(now);
                event_loop.set_control_flow(ControlFlow::WaitUntil(now));
                if let Some(w) = self.win.as_mut()
                    && !w.covered
                {
                    w.float();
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
