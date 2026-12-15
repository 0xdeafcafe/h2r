//! Get Started: the page every ordinary launch opens on, and Home after it
//! (docs/apps/studio/home.md, "Get Started"). A first-time user reaches a
//! level without knowing about tags, packages or scenarios:
//!
//! - An open in flight, with what it is waiting on, while it lasts.
//! - Unsaved text a run that did not end left (`app::draft_journal`), to
//!   restore or discard apart from the workspace.
//! - The safe start after a run that did not end, and where the install
//!   stands: looking, empty, installing or missing content
//!   (`App::content_summary`).
//! - **Open level** (the one level picker, `ui::chain_row`, whose empty
//!   state sets up a source) and **New scenario**.
//! - **Recent levels**: **Continue** first, with what the held session
//!   reopens and whether it checks out (`App::continue_check`), then the
//!   levels last opened.
//! - Below: **Devices**, **Packages**, **Game content**, **Tag library** and
//!   **Disc and maps**.
use std::sync::Arc;

use dear_imgui_rs::{StyleColor, StyleVar, Ui};

use super::{HomeExit, Page, WorkspaceUi, destination};
use crate::app::level_catalog::{OpenWith, StartState};
use crate::app::map_pack::Picture;
use crate::app::tags_side::{self as recents, RECENT_SHOWN};
use crate::app::{Action, App};
use crate::theme::{self, Fonts};
use crate::ui::chain_row::{crop, entry_glyph, open_action};
use crate::ui::controls;
use crate::viewport::Gpu;

/// Recent levels shown: the last one too, since Continue is the session.
const RECENT_MAX: usize = RECENT_SHOWN + 1;

/// A recent level as its card shows it.
struct Recent {
    id: String,
    title: String,
    line: String,
    picture: Option<Arc<Picture>>,
    glyph: (&'static str, [f32; 4]),
    current: bool,
    open: OpenWith,
    at: u64,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    ui: &Ui,
    app: &mut App,
    st: &mut WorkspaceUi,
    fonts: &Fonts,
    actions: &mut Vec<Action>,
    can_resume: bool,
    pictures: &mut crate::ui::map_list::MapListUi,
    gpu: &mut Gpu<'_>,
) -> Option<HomeExit> {
    opening(ui, app);
    interrupted(ui, app);
    recovered_text(ui, app);
    install_state(ui, app);
    {
        let _font = ui.push_font(fonts.medium);
        if theme::button(ui, "Open level###get-started-open", theme::ButtonKind::Primary) {
            open_picker(app);
        }
    }
    ui.same_line();
    if controls::picker(ui, "New scenario", "get-started-new") {
        return Some(HomeExit::NewScenario);
    }
    if can_resume {
        controls::same_line_if_fits(ui, "Return to editor");
        if controls::action(ui, "Return to editor", "workspace-resume") {
            return Some(HomeExit::Editor);
        }
    }
    theme::section(ui, "Recent levels");
    if let Some(exit) = continue_card(ui, app, st, fonts) {
        return Some(exit);
    }
    before_safe_start(ui, app);
    if let Some(exit) = recent(ui, app, actions, pictures, gpu) {
        return Some(exit);
    }
    theme::section(ui, "More");
    entries(ui, app, st, fonts)
}

/// The one level picker, the bar's (`shell.dialog {id: "scenarios"}`): it
/// opens on the window's next frame.
fn open_picker(app: &mut App) {
    let _ = app.dialog_set("scenarios", true, &serde_json::Value::Null, true);
}

/// An open in flight stays in view with what it waits on, however long it
/// takes (a quick one does not flash), and can be cancelled.
fn opening(ui: &Ui, app: &mut App) {
    let Some(progress) = app.loading().filter(|p| p.show_notice()) else { return };
    let fraction = progress.step as f32 / progress.of.max(1) as f32;
    ui.progress_bar(fraction).size([ui.content_region_avail()[0], 0.0]).build();
    ui.text_wrapped(progress.step_text());
    if controls::action(ui, "Cancel", "get-started-cancel-open") {
        app.cancel_load();
    }
    ui.spacing();
}

/// After a run that did not end: nothing was reopened and no game started.
/// Continue (below) shows what Restore brings back and restores it, checked;
/// Start safe keeps the defaults. Either way saving resumes.
fn interrupted(ui: &Ui, app: &mut App) {
    if app.frame.safe_start.is_none() {
        return;
    }
    let held = app.continue_check().is_some();
    {
        let _warn = ui.push_style_color(StyleColor::Text, theme::WARN);
        ui.text_wrapped(if held {
            "Studio did not close properly last time. Nothing was reopened and no game started. Continue below shows what the last session brings back; or start safe with the default layout."
        } else {
            "Studio did not close properly last time and left no session to restore. It starts with the default layout and no game."
        });
    }
    if controls::action(ui, "Start safe", "workspace-safe-start") {
        app.keep_safe_start();
    }
    ui.spacing();
}

/// Unsaved text a run that did not end left (`app::draft_journal`), apart
/// from the workspace Continue restores: each draft with its map, language,
/// key, package and when it changed, to **Restore** among the drafts or
/// **Discard**.
fn recovered_text(ui: &Ui, app: &mut App) {
    if app.string_drafts.recovered.is_empty() {
        return;
    }
    let now = recents::now();
    {
        let _warn = ui.push_style_color(StyleColor::Text, theme::WARN);
        ui.text_wrapped(format!(
            "{} left by a run that did not end. Restore puts it back as unsaved text; nothing is saved until you save it.",
            crate::app::frame::plural(app.string_drafts.recovered.len(), "unsaved string", "unsaved strings"),
        ));
    }
    let mut settle = None;
    for (i, r) in app.string_drafts.recovered.iter().enumerate() {
        ui.text(format!("\u{201c}{}\u{201d}", r.text));
        ui.text_disabled(recovered_line(r, now));
        if controls::action(ui, "Restore", &format!("get-started-recover-{i}")) {
            settle = Some((Some(i), true));
        }
        ui.same_line();
        if controls::action(ui, "Discard", &format!("get-started-recover-discard-{i}")) {
            settle = Some((Some(i), false));
        }
    }
    if app.string_drafts.recovered.len() > 1 {
        if controls::action(ui, "Restore all", "get-started-recover-all") {
            settle = Some((None, true));
        }
        ui.same_line();
        if controls::action(ui, "Discard all", "get-started-recover-discard-all") {
            settle = Some((None, false));
        }
    }
    let done = match settle {
        Some((Some(i), restore)) => app.settle_recovered(i, restore),
        Some((None, restore)) => app.settle_all_recovered(restore),
        None => Ok(()),
    };
    if let Err(why) = done {
        app.error(why);
    }
    ui.spacing();
}

/// A recovered draft's line: where it goes and when it changed.
fn recovered_line(r: &crate::app::draft_journal::Recovered, now: u64) -> String {
    let k = &r.key;
    format!(
        "{} \u{b7} {} \u{b7} {} \u{b7} {} \u{b7} {}",
        k.map,
        k.language,
        k.id,
        crate::app::patch_store::package_label(&k.package),
        recents::opened_ago(now, r.at),
    )
}

/// The session a Start safe set aside, while no session is held: **Reopen**
/// holds it again for Continue, **Forget** drops it.
fn before_safe_start(ui: &Ui, app: &mut App) {
    let Some(at) = app.before_safe_start() else { return };
    ui.text_disabled(format!("The session before Start safe \u{b7} {}", recents::opened_ago(recents::now(), at)));
    if controls::action(ui, "Reopen", "get-started-before-safe") && let Err(why) = app.reopen_before_safe_start() {
        app.error(why);
    }
    ui.same_line();
    if controls::action(ui, "Forget", "get-started-before-safe-forget") {
        app.forget_before_safe_start();
    }
}

/// Looking, empty install, installing or missing content. The next step is
/// the level picker: it imports, and its empty state opens a source.
fn install_state(ui: &Ui, app: &mut App) {
    let summary = app.content_summary();
    match summary.state() {
        StartState::Ready => {}
        StartState::Looking => ui.text_disabled("Looking in the disc folder\u{2026}"),
        StartState::Installing => {
            let (_, line) = summary.installing.as_ref().expect("installing");
            ui.text_wrapped(format!("Installing: {line}"));
        }
        StartState::MissingContent => {
            let _warn = ui.push_style_color(StyleColor::Text, theme::WARN);
            ui.text_wrapped(format!(
                "{} found and not imported yet. Open level to import them.",
                crate::app::frame::plural(summary.to_import, "source is", "sources are"),
            ));
        }
        StartState::Empty => {
            ui.text_wrapped(
                "Studio has no Halo content yet. Open level to open a disc image, a map or a folder of maps.",
            );
        }
    }
}

/// The held session: what Continue reopens, whether it checks out, what
/// will not come back, and the last Continue's failure.
fn continue_card(ui: &Ui, app: &mut App, st: &mut WorkspaceUi, fonts: &Fonts) -> Option<HomeExit> {
    let plan = app.continue_check()?;
    {
        let _font = ui.push_font(fonts.medium);
        ui.text(format!("Continue \u{b7} {}", plan.title()));
    }
    ui.text_disabled(plan.line());
    if plan.ok() {
        // "Checked" only for a level found in its source's list of maps;
        // else that the source is there and the level is checked on open.
        let (checked, line) = plan.check_line();
        let _ok = ui.push_style_color(StyleColor::Text, if checked { theme::OK } else { theme::TEXT });
        ui.text_wrapped(line);
    } else {
        let _bad = ui.push_style_color(StyleColor::Text, theme::ERROR);
        for why in &plan.blockers {
            ui.text_wrapped(why);
        }
    }
    for part in &plan.left_out {
        ui.text_disabled(format!("Left out: {part}"));
    }
    let failed = app.continue_failed().map(str::to_owned).or_else(|| st.continue_note.clone());
    if let Some(why) = failed {
        let _warn = ui.push_style_color(StyleColor::Text, theme::WARN);
        ui.text_wrapped(why);
    }
    let off = (!plan.ok()).then_some("Its source, level or package is gone");
    let mut exit = None;
    if controls::primary_action_off(ui, "Continue", "get-started-continue", off) {
        match app.continue_session() {
            Ok(done) => {
                st.continue_note = None;
                exit = if done.repository {
                    Some(HomeExit::Repository)
                } else if done.opens() || !app.frame.home {
                    Some(HomeExit::Editor)
                } else {
                    None
                };
            }
            Err(why) => st.continue_note = Some(why),
        }
    }
    if exit.is_none() && !plan.interrupted && app.continue_check().is_some() {
        controls::same_line_if_fits(ui, "Forget");
        if controls::action(ui, "Forget", "get-started-forget") {
            app.forget_held_session();
            st.continue_note = None;
        }
    }
    exit
}

/// The levels last opened, as the level picker's cards.
fn recent(
    ui: &Ui,
    app: &mut App,
    actions: &mut Vec<Action>,
    pictures: &mut crate::ui::map_list::MapListUi,
    gpu: &mut Gpu<'_>,
) -> Option<HomeExit> {
    let list = app.recent_levels();
    let cards: Vec<Recent> = {
        let catalog = app.level_catalog("");
        recents::resolve(&list, &catalog)
            .into_iter()
            .take(RECENT_MAX)
            .map(|s| Recent {
                id: s.entry.id.clone(),
                title: s.entry.title.clone(),
                line: s.entry.line.clone(),
                picture: s.entry.picture.cloned(),
                glyph: entry_glyph(s.entry),
                current: s.entry.current,
                open: s.with,
                at: s.recent.at,
            })
            .collect()
    };
    if cards.is_empty() {
        if app.continue_check().is_none() {
            ui.text_disabled("The levels you open show here.");
        }
        return None;
    }
    let now = recents::now();
    let avail = ui.content_region_avail()[0];
    let columns = (((avail + theme::MAP_CARD_GAP) / (theme::MAP_CARD_W + theme::MAP_CARD_GAP)).floor() as usize).max(1);
    let _gap = ui.push_style_var(StyleVar::ItemSpacing([theme::MAP_CARD_GAP, theme::MAP_CARD_GAP]));
    let mut open = None;
    for (i, card) in cards.iter().enumerate() {
        if i % columns != 0 {
            ui.same_line();
        }
        let picture = card.picture.as_ref().and_then(|pic| {
            let texture = pictures.picture(gpu, &format!("get-started-{}", card.id), pic)?;
            let (uv0, uv1) = crop(pic.width, pic.height);
            Some((texture, uv0, uv1))
        });
        let look = theme::MapCardLook {
            picture,
            glyph: card.glyph,
            title: &card.title,
            line: &card.line,
            current: card.current,
        };
        if theme::map_card(ui, &format!("{}###get-started-recent-{}", card.title, card.id), &look) {
            open = Some(card.open.clone());
        }
        ui.set_item_tooltip(recents::opened_ago(now, card.at));
    }
    let with = open?;
    app.frame.chain.restore(None);
    actions.push(open_action(with));
    Some(HomeExit::Editor)
}

/// The secondary entries: Devices, Packages, Game content, Tag library, and Disc
/// and maps (the disc folder by game, its installs, and paths to open).
fn entries(ui: &Ui, app: &mut App, st: &mut WorkspaceUi, fonts: &Fonts) -> Option<HomeExit> {
    let devices = if app.device_build.busy() {
        "A device job is running. View its output or cancel it."
    } else {
        "Build, install and debug on iPhone, iPad, Apple TV, Quest or Xbox."
    };
    if destination(ui, fonts, "Devices###home-devices", devices) {
        st.device_builds(app);
        return None;
    }
    if destination(ui, fonts, "Packages###home-packages", "Packages, patches and their load order.") {
        return Some(HomeExit::Packages);
    }
    if destination(ui, fonts, "Game content###home-game-types", "Game types, scripts, variants, map variants and films.") {
        return Some(HomeExit::GameTypes);
    }
    let ready = app.tags_root().join("repo.txt").is_file() || app.workspace.progress().is_some();
    let repo = if ready {
        "Browse tags and inspect their references."
    } else {
        "Set up the tag library to browse every map's tags. New tag works without it."
    };
    if destination(ui, fonts, "Tag library###home-repository", repo) {
        if ready {
            return Some(HomeExit::Repository);
        }
        st.page = Page::Extract;
    }
    if destination(ui, fonts, "Disc and maps###home-maps", "The disc folder by game, its imports, and a path to open.") {
        st.page = Page::Maps;
    }
    None
}
