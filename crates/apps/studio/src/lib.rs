//! h2studio: the editor suite on Dear ImGui (docking branch, through
//! `dear-imgui-rs`), rendered with wgpu and windowed with winit, over the
//! UI-free crates (`editor-core`, `scenario-edit`'s `Session`, `variants`,
//! `hopper-edit`).
//!
//! - [`app`]: the state and commands, testable without a window.
//! - [`ui`]: the shell (menus, the one frame of Here, the chain, the Bench
//!   and the Drawer, modals).
//! - [`fields`]: the tag field panel (every field of a tag element,
//!   labelled, a widget per type), for the Tags tool and any other.
//! - [`viewport`]: the 3D view with picking and the ImGuizmo gizmo.
//! - [`camera`]: the viewport's camera controls as plain maths.
//! - [`play`]: Play and pair: the game started on the edited map, or a
//!   running one attached, through its agent socket.
//! - [`theme`]: the dark theme, bundled fonts and icons.
//! - [`headless`]: renders real frames offscreen to PNG (screenshots),
//!   with [`script`]ed input aimed at widgets that [`probe`] finds.
//! - [`imagegen`]: image generation (the Codex CLI, or a fake for
//!   tests): a picture made from a prompt and references, fitted to a
//!   bitmap slot.
//! - [`concepts`]: block-out to concepts: the clay and ID passes of a
//!   pinned view, the request rules and adherence.
//! - [`look`]: chosen concept to look: a key painting's regions qualified,
//!   materials ranked, and the typed patch over the block-out.
//! - [`pads`]: a controller plugged in, for what steers by one.
//! - [`perf`]: frame timing (`studio.perf`, View > Performance) and when
//!   the window redraws.
//! - [`api`]: the agent API: every edit as a JSON method on a local
//!   socket, answered by the window or by `h2studio --serve`
//!   (docs/apps/studio/agent-api/agent-api.md).
//! - [`web`] (feature `web`): Studio in the browser, the shell, tag tree
//!   and tag fields over a map the page hands in (docs/apps/studio-web/web-editor.md).
//!
//! The modules above `web` are the `native` feature (on by default):
//! `h2studio` and everything it reaches. The web build is
//! `--no-default-features --features web` through `crates/apps/studio-web`.
//! It has [`theme`], [`camera`], [`perf`] and [`viewport`] too, and an `app`
//! and a `ui` of its own (`app/browser.rs`, `ui/browser.rs`) that hold the
//! parts of the native ones the level and the new shell are made of, under
//! the same names (docs/apps/studio-web/viewport-desk.md, "The shell").
//!
//! Nothing here contains game data: maps come from the user's own disc.

// The tag definitions for this crate's tests (`tags::defs::install`), and
// the games as the window registers them (`boot::register_level_build`):
// what a tag path, a search word or an import tab names is the registry's.
#[cfg(all(test, feature = "native"))]
fn install_for_tests(files: tags::defs::Files) {
    tags::defs::install(files);
    boot::register_level_build();
}
#[cfg(all(test, feature = "native"))]
tag_defs_data::install_for_tests!(crate::install_for_tests);
#[cfg(all(test, not(feature = "native")))]
tag_defs_data::install_for_tests!();

pub mod brand;
#[cfg(feature = "native")]
mod upscale;
#[cfg(all(feature = "web", not(any(feature = "native", test))))]
#[path = "upscale_web.rs"]
mod upscale;
pub mod plain;

#[cfg(feature = "native")]
pub mod ai;
#[cfg(feature = "native")]
pub mod director;
#[cfg(all(target_os = "macos", feature = "rules-web"))]
mod rules_web;
#[cfg(all(target_os = "macos", feature = "rules-web"))]
mod rules_web_assets;
#[cfg(all(target_os = "macos", feature = "rules-web"))]
pub use rules_web::Child as RulesChild;
#[cfg(feature = "native")]
pub mod api;
#[cfg(feature = "native")]
pub mod app;
#[cfg(feature = "native")]
pub mod assistant;
// Left out of a test of the web build alone: the kit's and the viewport's
// tests draw through the native build's headless frame.
#[cfg(all(feature = "web", not(any(feature = "native", test))))]
#[path = "app/browser.rs"]
#[allow(dead_code, unused_imports)]
pub mod app;
#[cfg(any(feature = "native", all(feature = "web", not(test))))]
#[cfg_attr(not(feature = "native"), allow(dead_code))]
pub mod camera;
pub mod restart_record;
#[cfg(any(feature = "native", all(feature = "web", not(test))))]
mod shortcut_store;
#[cfg(feature = "native")]
pub mod concepts;
pub use device_play::board as devices;
#[cfg(feature = "native")]
pub mod device_build;
#[cfg(feature = "native")]
pub mod device_discovery;
#[cfg(feature = "native")]
pub mod look;
#[cfg(feature = "native")]
pub mod extract_cli;
#[cfg(feature = "native")]
pub mod tasks;
#[cfg(any(feature = "native", all(feature = "web", not(test))))]
#[cfg_attr(not(feature = "native"), allow(dead_code, unused_imports))]
pub mod fields;
#[cfg(feature = "native")]
pub mod headless;
#[cfg(feature = "native")]
pub mod layout_check;
#[cfg(feature = "native")]
pub mod asset_maker;
#[cfg(feature = "native")]
pub mod codex_link;
#[cfg(feature = "native")]
pub mod dock_start;
#[cfg(feature = "native")]
pub mod console_shell;
#[cfg(all(windows, feature = "native"))]
pub mod console_window;
#[cfg(feature = "native")]
pub mod imagegen;
pub mod imgui_errors;
#[cfg(feature = "native")]
pub mod pads;
#[cfg(feature = "native")]
mod paint_probe;
#[cfg(not(feature = "native"))]
#[path = "paint_probe/web.rs"]
#[allow(dead_code)]
mod paint_probe;
#[cfg(any(feature = "native", all(feature = "web", not(test))))]
#[cfg_attr(not(feature = "native"), allow(dead_code))]
pub mod perf;
#[cfg(feature = "native")]
pub mod play;
#[cfg(feature = "native")]
pub(crate) mod sandbox_library;
#[cfg(all(feature = "web", not(any(feature = "native", test))))]
#[path = "play/browser.rs"]
#[allow(dead_code, unused_imports)]
pub mod play;
#[cfg(feature = "native")]
pub mod probe;
#[cfg(feature = "native")]
pub mod script;
#[cfg(feature = "native")]
pub mod sim_spike;
#[cfg(all(test, feature = "native"))]
mod platform_tests;
#[cfg(all(test, feature = "native"))]
pub(crate) mod source_scan;
#[cfg(feature = "native")]
pub mod stop;
pub mod theme;
#[cfg(feature = "native")]
pub mod ui;
#[cfg(all(feature = "web", not(any(feature = "native", test))))]
#[path = "ui/browser.rs"]
#[allow(dead_code, unused_imports)]
pub mod ui;
#[cfg(feature = "native")]
pub mod update;
#[cfg(any(feature = "native", all(feature = "web", not(test))))]
#[cfg_attr(not(feature = "native"), allow(dead_code, unused_imports))]
pub mod viewport;
#[cfg(feature = "native")]
pub mod voice;
#[cfg(all(feature = "web", not(feature = "native")))]
#[path = "voice/browser.rs"]
pub mod voice;
// Also in the native test build, so `cargo xtask test -p studio` runs the
// web shell's host tests.
#[cfg(any(feature = "web", test))]
pub mod web;

#[cfg(feature = "native")]
pub use app::{Action, Answer, App, ToolKind};
#[cfg(all(feature = "web", not(any(feature = "native", test))))]
pub use app::App;

/// Registers the leaves' screens (Forge, Theater) when this crate's test
/// binary starts, before any test, as `main` does at start
/// (`boot::registration::register_screens`): the UI Screens tool and
/// `ui.*` list and draw them. A start-up entry, as the `ctor` crate makes,
/// without the dependency (the same as `game`'s `INSTALL_LEAVES_FOR_TESTS`).
#[cfg(all(test, feature = "native"))]
#[used]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__mod_init_func"))]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(windows, unsafe(link_section = ".CRT$XCU"))]
static REGISTER_LEAF_SCREENS_FOR_TESTS: extern "C" fn() = {
    extern "C" fn register() {
        boot::registration::register_screens();
    }
    register
};

use dear_imgui_rs::{BackendFlags, ConfigFlags, Context};

/// A Dear ImGui context set up the studio's way: docking on (the web
/// shell's panels dock; the window's frame pins its parts and docks
/// nothing, docs/apps/studio/frame.md), the theme and fonts loaded,
/// windows moved by their title bars only (so dragging in the viewport
/// never drags the window). `ini`: where window places persist, or `None`
/// for the defaults every run.
pub fn context(ini: Option<std::path::PathBuf>) -> (Context, theme::Fonts) {
    let mut ctx = Context::create();
    ctx.set_ini_filename(None::<std::path::PathBuf>)
        .expect("no ini path");
    // Loaded and saved by hand so a bad path never fails start-up. The
    // browser has no disk (dear-imgui-rs leaves the call out on wasm32):
    // the web build passes `None` and starts from its default layout.
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Some(text) = ini.and_then(|path| std::fs::read_to_string(path).ok()) {
            // Native windows are anchored; the web shell retains its docked
            // layout (docs/apps/studio/design-standards.md, "Views are anchored").
            #[cfg(feature = "native")]
            let text = crate::ui::kit::anchored::without_window_places(&text);
            ctx.load_ini_settings(&text);
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = ini;
    let io = ctx.io_mut();
    let mut flags = io.config_flags();
    flags.insert(ConfigFlags::DOCKING_ENABLE);
    io.set_config_flags(flags);
    // Without it Dear ImGui lets go of every gamepad key each frame, whoever
    // fills them (`ui::kit::pad`).
    io.set_backend_flags(io.backend_flags() | BackendFlags::HAS_GAMEPAD);
    install_clipboard(&mut ctx);
    settle(&mut ctx);
    let fonts = theme::load_fonts(&mut ctx);
    theme::apply(ctx.style_mut());
    (ctx, fonts)
}

/// The Game window's own context (`h2studio`'s `GameWin`,
/// docs/apps/studio/game-view.md, "Pop out"), set up the studio's way but
/// apart from the window's: no saved layout, the body font only
/// ([`theme::load_body_font`]: the window's font ids belong to its own
/// atlas) and the theme. `ctx` is the Game window's, made current.
pub fn game_window_context(ctx: &mut Context) {
    ctx.set_ini_filename(None::<std::path::PathBuf>)
        .expect("no ini path");
    install_clipboard(ctx);
    settle(ctx);
    theme::load_body_font(ctx);
    theme::apply(ctx.style_mut());
}

/// The system clipboard behind every copy button: without a platform
/// backend Dear ImGui keeps copied text in its own buffer, so the toast says
/// "Copied" and the pasteboard never changes. Left as ImGui's default when
/// the desktop clipboard cannot be opened (and in the browser build).
///
/// The tests keep to that buffer too: many run at once, each a process of
/// its own, and would read what another copied and lose what the person at
/// the machine had there.
#[cfg(all(feature = "native", not(target_arch = "wasm32"), not(test)))]
fn install_clipboard(ctx: &mut Context) {
    match dear_imgui_rs::SystemClipboard::new() {
        Ok(clipboard) => ctx.set_clipboard_backend(clipboard),
        Err(err) => eprintln!("studio: no system clipboard: {err}"),
    }
}

#[cfg(any(not(feature = "native"), target_arch = "wasm32", test))]
fn install_clipboard(_ctx: &mut Context) {}

/// What every Studio context shares: windows move by their title bars only
/// (so dragging in a picture never drags the window), and no ID-conflict
/// highlight for players: the headless frames' gate
/// (`Headless::id_conflicts`, `crate::ui::kit::audit::check_id_conflicts`) fails a
/// duplicate ID instead. Dear ImGui's recoverable errors are recovered and
/// kept, never asserted (an assert once aborted the whole app from
/// `ImGui::End()` under `dock_panel`) nor shown in ImGui's tooltip
/// ([`imgui_errors`]).
fn settle(ctx: &mut Context) {
    let io = ctx.io_mut();
    io.set_config_windows_move_from_title_bar_only(true);
    io.set_config_debug_highlight_id_conflicts(false);
    imgui_errors::install(io);
}

#[cfg(any(feature = "native", all(feature = "web", not(test))))]
mod control_input;
#[cfg(any(feature = "native", all(feature = "web", not(test))))]
mod control_glyphs;
#[cfg(any(feature = "native", all(feature = "web-screens", not(test))))]
#[path = "ui/screens/controls/preview/menu.rs"]
mod controls_menu;
#[cfg(all(feature = "web", not(any(feature = "native", feature = "web-screens", test))))]
mod controls_menu {
    #[derive(Default)]
    pub(crate) struct Menu;
    impl Menu {
        pub(crate) fn focus(&self) -> Option<[f32; 2]> { None }
        pub(crate) fn draw(&mut self, _: &mut crate::app::App, _: Option<[f32; 2]>, _: Option<dear_imgui_rs::Key>) -> Result<(u64, &[u8]), String> {
            Err("Open this package in the desktop editor to try Quick options.".into())
        }
    }
}

#[cfg(feature = "native")]
fn controls_defaults(app: &mut app::App) -> content::controls::Headset {
    let data = app.data_root();
    app.vr_desk.open_here(&data);
    let menu = app.vr_desk.tuning.now.menu;
    content::controls::Headset {
        cursor_deg: menu.cursor_deg,
        dominant_left: menu.dominant_left,
        ray_width_m: menu.ray_width_m,
        distance_m: menu.distance_m,
        width_m: menu.width_m,
        ..Default::default()
    }
}
#[cfg(all(feature = "web", not(any(feature = "native", test))))]
fn controls_defaults(app: &mut app::App) -> content::controls::Headset {
    let _ = app.screens_off();
    Default::default()
}
