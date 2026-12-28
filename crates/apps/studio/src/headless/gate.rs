//! The UI quality gate (docs/apps/studio/ui-quality-gate.md): every panel
//! declares what it shows in four fixtures (empty, loaded, error, lost
//! session), every workspace is drawn with each fixture at a compact and a
//! normal size, at 1x and 2x, and the geometry and item checks of
//! [`layout_check`] must find nothing but what [`KNOWN`] lists with its
//! reason. A gate that cannot draw fails ([`renderer`]).
use std::collections::BTreeMap;

use super::*;
use crate::ToolKind;
use crate::app::panel_state::{Kind, Panel};
use crate::app::shell::Scope;
use crate::app::{Action, App};
use crate::layout_check::{self, Finding};
use crate::play::testing::{Temp, fake};
use crate::ui::states::window_id;
use agent_proto::sim::SessionKind;

/// Set on a machine with no GPU adapter to let the gate stop without
/// drawing; it then prints that it did not run. Unset, a gate that cannot
/// draw fails (docs/apps/studio/ui-quality-gate.md, "No renderer").
const NO_RENDERER: &str = "H2_STUDIO_NO_GPU";

/// The headless window the gate and the frame's screens draw in. With no
/// renderer the test fails, unless [`NO_RENDERER`] says this machine has
/// none: a gate that returns early passes without having looked.
pub(super) fn renderer(size: [f32; 2], scale: f32) -> Option<Headless> {
    match Headless::new(size, scale) {
        Ok(h) => Some(h),
        Err(e) if std::env::var_os(NO_RENDERER).is_some() => {
            eprintln!(
                "UI QUALITY GATE NOT RUN: no renderer at {}x{} @{scale}x ({e}); {NO_RENDERER} is set",
                size[0], size[1]
            );
            None
        }
        Err(e) => panic!(
            "the UI quality gate cannot draw at {}x{} @{scale}x: {e}. \
             On a machine with no GPU adapter set {NO_RENDERER}=1 to record that it did not run",
            size[0], size[1]
        ),
    }
}

fn headless() -> Option<(std::sync::MutexGuard<'static, ()>, Headless)> {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    renderer([1280.0, 800.0], 1.0).map(|h| (turn, h))
}

/// A map file named past every column, so the document tab has to fit it.
const LONG_NAME: &str = "a-level-with-a-very-long-name-that-keeps-going-and-going-past-every-column-width-of-every-panel";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scenario {
    /// No source, no game.
    Empty,
    /// The invented map open, under a long name.
    Loaded,
    /// A source that does not read, under a long name.
    Error,
    /// The map open, a game paired, then the link lost.
    LostSession,
}

const SCENARIOS: [Scenario; 4] = [
    Scenario::Empty,
    Scenario::Loaded,
    Scenario::Error,
    Scenario::LostSession,
];

/// What a panel shows in each scenario, in [`SCENARIOS`] order: the state
/// `App::panel_state` answers. An exhaustive match: a panel added without
/// fixtures does not compile.
fn fixtures(panel: Panel) -> [Kind; 4] {
    use Kind::{Empty as E, Error as X, Ready as R, Stale as T};
    use Panel as P;
    match panel {
        P::Browser => [R, R, R, R],
        P::Levels => [E, R, E, R],
        P::Scene => [E, R, E, R],
        P::Scripts => [E, X, E, X],
        P::Viewport => [E, R, E, R],
        P::Inspector => [E, E, E, E],
        P::Game => [T, T, T, T],
        P::RenderPasses => [T, T, T, T],
        P::Bench => [T, T, T, T],
        P::Patches => [E, E, E, E],
        P::Log => [E, R, R, R],
        P::Problems => [E, E, E, E],
        P::Playtest => [E, E, E, E],
        P::Cinematics => [E, E, E, E],
        P::GameScript => [R, R, R, R],
        P::Package => [E, E, E, E],
        P::PlaylistList => [E, E, E, E],
        P::PlaylistEntries => [E, E, E, E],
        P::PlaylistInspector => [E, E, E, E],
        P::ScreenList => [R, R, R, R],
        P::ScreenPreview => [E, E, E, E],
        P::ScreenInspector => [E, E, E, E],
    }
}

/// The scope each tool's workspace is drawn in, `None` for a tool with no
/// workspace of its own. An exhaustive match: a tool added without one does
/// not compile.
fn scope_of(tool: ToolKind) -> Scope {
    match tool {
        ToolKind::Scenario | ToolKind::Scripts | ToolKind::Textures => Scope::Level,
        ToolKind::Tags => Scope::Disc,
        ToolKind::Playlists | ToolKind::UiScreens | ToolKind::Hud => {
            Scope::Engine
        }
        ToolKind::Package => Scope::Package,
    }
}

/// Every workspace the window draws: each tool in its scope, then the
/// Project scope that shows the levels.
fn workspaces() -> Vec<(String, ToolKind, Scope)> {
    let mut out: Vec<_> = ToolKind::ALL
        .iter()
        .map(|&t| (format!("{t:?}"), t, scope_of(t)))
        .collect();
    out.push(("Project".into(), ToolKind::Scenario, Scope::Project));
    out.push(("Package".into(), ToolKind::Package, Scope::Package));
    out
}

/// Sizes (points) and scales every workspace is drawn at.
const SIZES: [(&str, [f32; 2]); 2] = [("compact", [1024.0, 700.0]), ("normal", [1440.0, 900.0])];
const SCALES: [f32; 2] = [1.0, 2.0];

/// Findings not yet fixed: the workspace, `kind|window|widget|other`, why.
/// A finding not here fails the workspace's test; one here that no longer
/// occurs fails it too, so the list only shrinks.
const KNOWN: &[(&str, &str, &str)] = &[];

/// The app a scenario is, with the game it keeps paired.
fn build(h: &mut Headless, tmp: &Temp, scenario: Scenario) -> (App, Option<fake::Game>) {
    h.studio.play.play = crate::play::Play::new();
    let mut app = App::new();
    app.set_data_root(tmp.0.join(format!("data-{scenario:?}")));
    let mut game = None;
    match scenario {
        Scenario::Empty => {}
        Scenario::Loaded | Scenario::LostSession => {
            app.dispatch(Action::OpenSource(tmp.map(LONG_NAME)));
            if scenario == Scenario::LostSession {
                let g = fake::Game::start("ui-gate", LONG_NAME, SessionKind::Local);
                fake::pair_for_view(&mut h.studio.play.play, &mut app, &g);
                fake::lose_link(&mut h.studio.play.play, &mut app);
                game = Some(g);
            }
        }
        Scenario::Error => {
            let broken = tmp.0.join(format!("{LONG_NAME}-that-does-not-read.map"));
            std::fs::write(
                &broken,
                b"not a map, however long this error line is made to be",
            )
            .unwrap();
            app.dispatch(Action::OpenSource(broken));
        }
    }
    (app, game)
}

fn key(f: &Finding) -> String {
    format!(
        "{}|{}|{}|{}",
        f.kind.id(),
        window_id(&f.window),
        f.item,
        f.other.as_deref().unwrap_or("")
    )
}

/// The panels of the workspace that offer a command whose button is not
/// among the widgets drawn.
fn unreachable_fixes(app: &App, h: &Headless) -> Vec<String> {
    let scope = app.scope();
    let mut out = Vec::new();
    for panel in app.panels_shown() {
        let state = app.panel_state(panel);
        // A quiet panel leaves the asking to the one beside it
        // (`State::quiet`): its fix is drawn there, not here.
        if matches!(&state, crate::app::panel_state::State::Empty(e) if e.quiet) {
            continue;
        }
        let Some(fix) = state.fix() else {
            continue;
        };
        let id = panel.window_id(scope);
        let mine: Vec<_> = h
            .scene
            .items
            .iter()
            .filter(|i| i.label != i.window && window_id(&i.window) == id)
            .collect();
        // A panel behind another tab draws nothing.
        if !mine.is_empty() && !mine.iter().any(|i| i.label.contains(fix.label())) {
            out.push(format!("fix|{id}|{}|", fix.label()));
        }
    }
    out
}

#[test]
fn every_panel_declares_its_fixtures_and_the_workspaces_show_every_panel() {
    let Some((_turn, mut h)) = headless() else {
        return;
    };
    let tmp = Temp::new("ui-gate-registry");
    // Every panel appears in some workspace of a loaded window.
    let (mut app, _game) = build(&mut h, &tmp, Scenario::Loaded);
    let mut shown = Vec::new();
    for (_, tool, scope) in workspaces() {
        app.dispatch(Action::SetTool(tool));
        app.set_scope(scope);
        shown.extend(app.panels_shown());
    }
    // The game type script's panel is the Engine bench's with a script open.
    app.rules.open_starter("slayer").unwrap();
    app.dispatch(Action::OpenDoc(crate::app::Doc::Rules));
    app.set_scope(Scope::Engine);
    shown.extend(app.panels_shown());
    let missing: Vec<_> = Panel::ALL.iter().filter(|p| !shown.contains(p)).collect();
    assert!(missing.is_empty(), "panels no workspace shows: {missing:?}");
    for panel in Panel::ALL {
        assert_eq!(fixtures(panel).len(), SCENARIOS.len());
    }
}

#[test]
fn every_declared_fixture_is_the_state_the_panel_shows() {
    let Some((_turn, mut h)) = headless() else {
        return;
    };
    let tmp = Temp::new("ui-gate-states");
    let mut wrong = Vec::new();
    let mut observed = BTreeMap::new();
    for (n, scenario) in SCENARIOS.into_iter().enumerate() {
        let (app, _game) = build(&mut h, &tmp, scenario);
        for panel in Panel::ALL {
            let state = app.panel_state(panel);
            observed
                .entry(format!("{panel:?}"))
                .or_insert_with(Vec::new)
                .push(format!("{:?}", state.kind()));
            // A state that takes the panel's place says something.
            if state.kind() != Kind::Ready && state.text().is_empty() {
                wrong.push(format!(
                    "{panel:?} {scenario:?}: {:?} with no line",
                    state.kind()
                ));
            }
            let kind = fixtures(panel)[n];
            if kind != state.kind() {
                wrong.push(format!(
                    "{panel:?} {scenario:?}: declared {kind:?}, shows {:?}",
                    state.kind()
                ));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{}\nobserved: {observed:#?}",
        wrong.join("\n")
    );
}

/// Every workspace uses the shell's document and panes, even without a level.
fn check_document(h: &Headless, at: &str) {
    let windows = &h.scene.windows;
    assert!(windows.iter().any(|w| w.name.starts_with("###screen-")), "{at}: no document");
    for id in ["##side-rail", "##bench-head", "##bench"] {
        assert!(!windows.iter().any(|w| w.name == id), "{at}: unexpected {id}");
    }
}

/// Measure the labels in the captured frame itself. Drawing a separate
/// measurement frame between steps would clear the probe and drop focus.
pub(super) fn measured_shot(h: &mut Headless, app: &mut App, path: &std::path::Path) -> BTreeMap<String, f32> {
    h.frames(app, 5).unwrap();
    let mut widths = BTreeMap::new();
    h.build(|ui, studio, api, gpu| {
        studio.frame(ui, app, api, gpu);
        for item in crate::probe::items() {
            if let Some(text) = layout_check::visible_text(&item.label) {
                widths.entry(text.to_owned()).or_insert_with(|| ui.calc_text_size(text)[0]);
            }
        }
    }).unwrap();
    let (rgba, [w, height]) = h.shot().unwrap();
    write_png(path, &rgba, w, height).unwrap();
    widths
}

/// The width (points) of each shown label text among `items`, in the
/// frame's body font: measured in a frame of its own, drawn after the
/// frames checked so it disturbs none of them.
pub(super) fn text_widths<'a>(
    h: &mut Headless,
    items: impl Iterator<Item = &'a crate::probe::Item>,
) -> BTreeMap<String, f32> {
    let texts: std::collections::BTreeSet<String> = items
        .filter_map(|i| layout_check::visible_text(&i.label))
        .map(str::to_owned)
        .collect();
    let mut widths = BTreeMap::new();
    h.draw(|ui| {
        for t in &texts {
            widths.insert(t.clone(), ui.calc_text_size(t)[0]);
        }
    })
    .unwrap();
    widths
}

/// Every workspace in every fixture, size and scale: a test for each
/// workspace, which run at once.
mod ui_gate_draws_every_workspace_in_every_fixture_without_geometry_findings {
    use super::{KNOWN, draw_in_every_fixture, workspaces};

    macro_rules! gate {
        ($($test:ident: $workspace:literal,)*) => {
            const GATED: &[&str] = &[$($workspace),*];
            $(
                #[test]
                fn $test() {
                    draw_in_every_fixture($workspace);
                }
            )*
        };
    }
    gate! {
        scenario: "Scenario",
        tags: "Tags",
        scripts: "Scripts",
        playlists: "Playlists",
        ui_screens: "UiScreens",
        hud: "Hud",
        textures: "Textures",
        project: "Project",
        package: "Package",
    }

    #[test]
    fn every_workspace_has_a_test() {
        let drawn: Vec<String> = workspaces().into_iter().map(|(name, ..)| name).collect();
        assert_eq!(drawn, GATED);
        for (workspace, key, _) in KNOWN {
            assert!(GATED.contains(workspace), "{key} is listed for {workspace}, which nothing draws");
        }
    }
}

fn draw_in_every_fixture(workspace: &str) {
    let tmp = Temp::new(&format!("ui-gate-{workspace}"));
    // key -> where it was seen.
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut drawn = 0;
    for (size_name, size) in SIZES {
        for scale in SCALES {
            let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
            let Some(mut h) = renderer(size, scale) else {
                return;
            };
            // Each frame's widgets, for the text check after them.
            let mut seen: Vec<(String, Vec<crate::probe::Item>)> = Vec::new();
            for scenario in SCENARIOS {
                let (mut app, _game) = build(&mut h, &tmp, scenario);
                for (name, tool, scope) in workspaces().into_iter().filter(|(name, ..)| name == workspace) {
                    app.dispatch(Action::SetTool(tool));
                    app.set_scope(scope);
                    h.frames(&mut app, 6).unwrap();
                    drawn += 1;
                    // The probe must have seen the frame: the frame's panes
                    // (the bar, document strip, document, edge row) with a
                    // content rectangle and widgets in them. A silent
                    // probe would pass every check.
                    let panes = h
                        .scene
                        .windows
                        .iter()
                        .filter(|w| !w.name.contains('/') && w.inner[2] > w.inner[0])
                        .count();
                    assert!(
                        panes >= 3 && h.scene.items.len() >= 10,
                        "{scenario:?}/{name}/{size_name}@{scale}x: probe saw {panes} panes and {} widgets",
                        h.scene.items.len()
                    );
                    let at = format!("{scenario:?}/{name}/{size_name}@{scale}x");
                    let openers: Vec<_> = h.scene.items.iter()
                        .filter(|item| item.label.ends_with("##bar-maps"))
                        .map(|item| item.window.as_str())
                        .collect();
                    assert_eq!(openers, ["##studio-bar"], "{at}: where Open is");
                    check_document(&h, &at);
                    for f in layout_check::check(&h.scene.items, &h.scene.windows, size) {
                        found
                            .entry(key(&f))
                            .or_default()
                            .push(format!("{at} {}", f.line()));
                    }
                    // Every label the probe saw is in Inter or the icon font.
                    #[cfg(feature = "native")]
                    for f in crate::ui::kit::audit::check_glyphs(&h.scene.items, &h.controls) {
                        found.entry(format!("glyphs|{f}")).or_default().push(at.clone());
                    }
                    for k in unreachable_fixes(&app, &h) {
                        found.entry(k).or_default().push(at.clone());
                    }
                    // Widgets a panel around their child cuts, and widgets
                    // squeezed under the minimum width.
                    for f in layout_check::check_items(&h.scene.items, &h.scene.windows) {
                        found
                            .entry(key(&f))
                            .or_default()
                            .push(format!("{at} {}", f.line()));
                    }
                    seen.push((at.clone(), h.scene.items.clone()));
                }
            }
            // Labels whose text is wider than their widget.
            let widths = text_widths(&mut h, seen.iter().flat_map(|(_, items)| items));
            for (at, items) in &seen {
                for f in layout_check::check_text(items, |t| widths.get(t).copied()) {
                    found
                        .entry(key(&f))
                        .or_default()
                        .push(format!("{at} {}", f.line()));
                }
            }
            drop(turn);
        }
    }
    assert_eq!(drawn, SIZES.len() * SCALES.len() * SCENARIOS.len(), "{workspace}: drawn once in each");
    let known: Vec<&str> = KNOWN.iter().filter(|(of, ..)| *of == workspace).map(|(_, k, _)| *k).collect();
    let new: Vec<String> = found
        .iter()
        .filter(|(k, _)| !known.contains(&k.as_str()))
        .map(|(k, at)| format!("{k}\n    {} times, first: {}", at.len(), at[0]))
        .collect();
    let fixed: Vec<&str> = known
        .iter()
        .copied()
        .filter(|k| !found.contains_key(*k))
        .collect();
    assert!(
        new.is_empty() && fixed.is_empty(),
        "{} new findings:\n{}\nlisted but gone: {fixed:?}",
        new.len(),
        new.join("\n")
    );
}

/// The narrow sizes the game setup pages were reviewed at: the 900 x 640
/// window, where a page's panes are narrowest, and 1280 x 800.
const NARROW_SIZES: [[f32; 2]; 2] = [[900.0, 640.0], [1280.0, 800.0]];

/// A game setup page in the state the narrow check draws it in.
pub(super) fn game_setup_page(app: &mut App, page: &str) {
    use crate::app::game_setup::SetupAction;
    use crate::app::game_setup::campaign::CampaignEdit;
    use crate::app::game_setup::skulls::SkullsEdit;
    let setup = |app: &mut App, a: SetupAction| app.dispatch(Action::GameSetup(a));
    let key = match page {
        // The default lineup: Rumble Pit's sixteen entries, each a map and
        // a variant picker, a weight, a chance and the row's tools.
        "playlists" => {
            app.dispatch(Action::NewDefaultHopper);
            "playlists"
        }
        // A changed set with a long-named skull inspected.
        "skulls" => {
            setup(app, SetupAction::Skulls(SkullsEdit::Name("A skull set with a name long enough to wrap".into())));
            setup(app, SetupAction::Skulls(SkullsEdit::Switch { index: 11, on: true }));
            "skulls"
        }
        // Missions of three games, the first inspected.
        "campaigns" => {
            let missions = [("halo1", "a10", "The Pillar of Autumn"), ("halo2", "03a_oldmombasa", "Outskirts"), ("halo3", "010_jungle", "Sierra 117")];
            setup(app, SetupAction::Campaign(CampaignEdit::Info(serde_json::json!({"key": "a_campaign_key", "name": "A campaign of every game"}))));
            for (game, map, name) in missions {
                setup(app, SetupAction::Campaign(CampaignEdit::Add { game: game.into(), map: map.into(), name: name.into(), at: None }));
            }
            setup(app, SetupAction::Campaign(CampaignEdit::Select(Some(0))));
            "campaigns"
        }
        other => panic!("no game setup page {other}"),
    };
    app.open_page(key).unwrap();
}

/// Design review #1, #6, #9 and #11: the game setup pages at 900 x 640
/// and 1280 x 800, each drawn in its own panes with nothing overlapping,
/// cut by its pane, past it,
/// squeezed under the minimum width, or with its label wider than it.
#[test]
fn game_setup_pages_fit_their_panes_at_900_and_1280() {
    let tmp = Temp::new("ui-gate-game-setup");
    let pages = ["playlists", "skulls", "campaigns"];
    let own = |window: &str| {
        let id = window_id(window);
        pages.iter().any(|page| id.contains(page))
    };
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut drawn = 0;
    for size in NARROW_SIZES {
        let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut h) = renderer(size, 1.0) else {
            return;
        };
        let mut seen: Vec<(String, Vec<crate::probe::Item>)> = Vec::new();
        for page in pages {
            h.studio.play.play = crate::play::Play::new();
            let mut app = App::new();
            app.set_data_root(tmp.0.join(format!("data-{page}")));
            game_setup_page(&mut app, page);
            h.frames(&mut app, 6).unwrap();
            let at = format!("{page}/{}x{}", size[0], size[1]);
            let panes = h.scene.windows.iter().filter(|w| own(&w.name)).count();
            assert!(panes >= 3, "{at}: the page's three panes were not drawn");
            drawn += 1;
            let mut checks = layout_check::check(&h.scene.items, &h.scene.windows, size);
            checks.extend(layout_check::check_items(&h.scene.items, &h.scene.windows));
            for f in checks.into_iter().filter(|f| own(&f.window)) {
                found.entry(key(&f)).or_default().push(format!("{at} {}", f.line()));
            }
            seen.push((at, h.scene.items.clone()));
        }
        let widths = text_widths(&mut h, seen.iter().flat_map(|(_, items)| items));
        for (at, items) in &seen {
            for f in layout_check::check_text(items, |t| widths.get(t).copied()).into_iter().filter(|f| own(&f.window)) {
                found.entry(key(&f)).or_default().push(format!("{at} {}", f.line()));
            }
        }
        drop(turn);
    }
    assert!(drawn > 0);
    assert!(found.is_empty(), "{found:#?}");
}

/// The gate's eyes work end to end: a frame drawn with an overlap, a
/// button cut by its window and one past it is found by the same probe and
/// checks the workspaces go through.
#[test]
fn the_geometry_checks_find_what_a_broken_frame_draws() {
    use dear_imgui_rs::{Condition, WindowFlags};
    let Some((_turn, mut h)) = headless() else {
        return;
    };
    // Content size is known from the frame before: draw it twice.
    let broken = |ui: &dear_imgui_rs::Ui| {
        ui.window("Broken###broken")
            .size([240.0, 140.0], Condition::Always)
            .position([20.0, 20.0], Condition::Always)
            .flags(
                WindowFlags::NO_SCROLLBAR
                    | WindowFlags::NO_SCROLL_WITH_MOUSE
                    | WindowFlags::NO_SAVED_SETTINGS,
            )
            .build(|| {
                ui.set_cursor_pos([10.0, 30.0]);
                ui.button_with_size("Name##name", [120.0, 24.0]);
                ui.set_cursor_pos([60.0, 30.0]);
                ui.button_with_size("Save##save", [100.0, 24.0]);
                ui.set_cursor_pos([180.0, 70.0]);
                ui.button_with_size("Cut##cut", [100.0, 24.0]);
                ui.set_cursor_pos([10.0, 400.0]);
                ui.button_with_size("Gone##gone", [100.0, 24.0]);
            });
    };
    h.draw(broken).unwrap();
    h.draw(broken).unwrap();
    let found = layout_check::check(&h.scene.items, &h.scene.windows, [1280.0, 800.0]);
    let got: Vec<(&str, &str)> = found
        .iter()
        .map(|f| (f.kind.id(), f.item.as_str()))
        .collect();
    assert!(got.contains(&("overlap", "Name##name")), "{got:?}");
    assert!(got.contains(&("clipped", "Cut##cut")), "{got:?}");
    assert!(
        got.contains(&("unreachable", "(content past the window's edge)")),
        "{got:?}"
    );
}

/// The item checks reject what a broken panel draws, through the same
/// probe and text measure the workspaces go through: a label wider than its
/// button, a field squeezed under the minimum width, and a child wider than
/// its panel with a button past the panel's edge. A tidy panel beside it
/// has no findings, so the checks are not merely noisy.
#[test]
fn the_item_checks_reject_a_broken_panel() {
    use dear_imgui_rs::{Condition, WindowFlags};
    let Some((_turn, mut h)) = headless() else {
        return;
    };
    let flags = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE | WindowFlags::NO_SAVED_SETTINGS;
    let frame = |ui: &dear_imgui_rs::Ui| {
        ui.window("Broken panel###broken-panel")
            .size([240.0, 160.0], Condition::Always)
            .position([20.0, 20.0], Condition::Always)
            .flags(flags)
            .build(|| {
                ui.button_with_size("A label far too long for its button##cut-text", [60.0, 24.0]);
                ui.button_with_size("##squeezed", [6.0, 24.0]);
                ui.child_window("rows").size([400.0, 60.0]).build(ui, || {
                    ui.set_cursor_pos([200.0, 10.0]);
                    ui.button_with_size("Apply##past-the-panel", [80.0, 24.0]);
                });
            });
        ui.window("Tidy panel###tidy-panel")
            .size([240.0, 160.0], Condition::Always)
            .position([300.0, 20.0], Condition::Always)
            .flags(flags)
            .build(|| {
                ui.button_with_size("Save##tidy-save", [80.0, 24.0]);
                ui.child_window("rows").size([180.0, 60.0]).build(ui, || {
                    ui.button_with_size("Apply##tidy-apply", [80.0, 24.0]);
                });
            });
    };
    // Content size is known from the frame before: draw it twice.
    h.draw(frame).unwrap();
    h.draw(frame).unwrap();
    let (items, windows) = (h.scene.items.clone(), h.scene.windows.clone());
    let widths = text_widths(&mut h, items.iter());
    let mut found = layout_check::check_items(&items, &windows);
    found.extend(layout_check::check_text(&items, |t| widths.get(t).copied()));
    let got: Vec<(&str, &str)> = found.iter().map(|f| (f.kind.id(), f.item.as_str())).collect();
    assert!(got.contains(&("text-cut", "A label far too long for its button##cut-text")), "{got:?}");
    assert!(got.contains(&("narrow", "##squeezed")), "{got:?}");
    assert!(got.contains(&("outside", "Apply##past-the-panel")), "{got:?}");
    let tidy: Vec<_> = found.iter().filter(|f| f.window.contains("tidy-panel")).collect();
    assert!(tidy.is_empty(), "{tidy:?}");
}

/// The kit's own shortened words pass, as each part has all of them in its
/// tooltip. One whose tooltip lacks them, and one nobody shortened, fail.
#[test]
fn the_text_check_takes_words_shortened_on_purpose_only_with_a_tooltip() {
    use crate::ui::kit::{card::Card, field::{Change, Combo, TagField}, icon::Icon, tips::Tip, touch};
    use dear_imgui_rs::Condition;
    const PATH: &str = "objects\\vehicles\\warthog\\warthog";
    let Some((_turn, mut h)) = headless() else {
        return;
    };
    let frame = |ui: &dear_imgui_rs::Ui| {
        ui.window("Kit###shortened").size([400.0, 500.0], Condition::Always).position([20.0, 20.0], Condition::Always).build(|| {
            let tip = Tip::new("Shader", "Finds another");
            let _ = Combo::new("short-combo", tip, "a value far too long for its box", 90.0).choose(ui, &["one"], 0);
            let field = TagField {
                id: "short-tag", tip, icon: Icon::Label, path: PATH, class: "vehi", missing: false, takes: &[], width: 160.0, change: Change::None, off: None,
            };
            let _ = field.show(ui);
            let card = Card { id: "short-card", tip: Tip::new("a_material_with_a_long_name", "Picks it"), note: "", picture: None, icon: Icon::Picture, selected: false, off: None };
            card.swatch(ui, [64.0, 48.0]);
            Card { id: "bare-card", ..card }.plain(ui, [64.0, 48.0]);
            let part = |id: &str, tip: Tip<'_>, says: bool| {
                touch::touch(ui, &touch::label("Rebuild the whole map", id), [60.0, 24.0], &tip);
                if says {
                    touch::cut_to("Rebuild the whole map", "Rebu\u{2026}");
                }
            };
            part("told", Tip::new("Rebuild the whole map", "Makes it again"), true);
            part("untold", Tip::new("Rebuild", "Makes it again"), true);
            part("unsaid", Tip::new("Rebuild the whole map", "Makes it again"), false);
        });
    };
    h.draw(frame).unwrap();
    h.draw(frame).unwrap();
    let items = h.scene.items.clone();
    let widths = text_widths(&mut h, items.iter());
    let part = |id: &str| items.iter().find(|i| i.label.ends_with(&format!("###{id}"))).unwrap_or_else(|| panic!("no {id}"));
    for id in ["short-combo", "short-tag", "short-card", "told"] {
        let item = part(id);
        assert!(item.cut.is_some(), "{id} says it is shortened: {item:?}");
    }
    // A picture alone shows no words to shorten: its tooltip has them all.
    let bare = part("bare-card");
    assert!(layout_check::visible_text(&bare.label).is_none() && bare.tip.contains("a_material_with_a_long_name"), "{bare:?}");
    let found = layout_check::check_text(&items, |t| widths.get(t).copied());
    let mut got: Vec<_> = found.iter().filter_map(|f| f.item.rsplit("###").next()).collect();
    got.sort_unstable();
    assert_eq!(got, ["unsaid", "untold"], "{found:?}");
}

/// docs/apps/studio/frame.md, "Controls": in every fixture and workspace,
/// every labelled widget of the global bar, document strip, Bench header
/// and edge row is one of `ui::kit::audit`'s kinds, each control looks
/// like its kind (a ▾ only on a menu, a … only on a picker), no two
/// controls on screen share a name, and no row shows a chip equal to its
/// group's type. `ui::kit::audit::tests` shows the check
/// finding each of these in a broken frame.
#[test]
fn ui_gate_every_control_looks_like_its_kind_and_no_two_share_a_name() {
    let Some((_turn, mut h)) = headless() else {
        return;
    };
    let tmp = Temp::new("ui-gate-controls");
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for scenario in SCENARIOS {
        let (mut app, _game) = build(&mut h, &tmp, scenario);
        for (name, tool, scope) in workspaces() {
            app.dispatch(Action::SetTool(tool));
            app.set_scope(scope);
            h.frames(&mut app, 6).unwrap();
            // Check the command records for screens that use them.
            let screen = h.studio.has_screen(&app);
            assert!(screen || !h.controls.is_empty(), "{scenario:?} {name}: no controls recorded");
            for f in crate::ui::kit::audit::check(&h.scene.items, &h.controls) {
                found.entry(f).or_default().push(format!("{scenario:?} {name}"));
            }
            // The World's overlay text neither overlaps nor runs off, and
            // no empty kind is listed with Show empty kinds off.
            let world = h.scene.find("win:screen-world").ok().map(|(r, _)| r);
            let mut more = crate::ui::kit::overlay::check_overlay(&h.overlay, world);
            more.extend(crate::ui::kit::audit::check_empty_kinds(&h.scene.items, h.studio.outline_empty));
            for f in more {
                found.entry(f).or_default().push(format!("{scenario:?} {name}"));
            }
        }
        // Exercise the recorder on a known screen and its kit controls.
        app.open_page("generate-lightmaps").unwrap();
        h.frames(&mut app, 6).unwrap();
        assert!(h.studio.has_screen(&app));
        for id in ["###lq-generate", "##lq-title-Close"] {
            h.scene.find(&format!("screen-generate-lightmaps>{id}")).unwrap();
        }
        for id in ["###lq-mode-0", "###lq-mode-1"] {
            assert!(h.controls.iter().any(|d| d.label.ends_with(id)), "{scenario:?}: {id} is recorded");
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}
