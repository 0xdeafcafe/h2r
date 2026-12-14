//! Get Started: the page every ordinary launch opens on, and Home after it
//! (docs/apps/studio/home.md, "Get Started").
//!
//! - The safe start after a run that did not end, and where the install
//!   stands: looking, empty, installing or missing content
//!   (`App::content_summary`).
//! - **Continue**: what the held session reopens and whether it checks out
//!   (`App::continue_check`); off, with why, when it does not.
//! - **Recent scenarios**, **New scenario**, **Open disc or maps**.
//! - **Devices**, **Game content**, **Rules** and **Tag repo**.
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

/// Recent scenarios shown: the last one too, since Continue is the session.
const RECENT_MAX: usize = RECENT_SHOWN + 1;

/// A recent scenario as its card shows it.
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
    interrupted(ui, app);
    install_state(ui, app, st);
    if let Some(exit) = continue_card(ui, app, st, fonts) {
        return Some(exit);
    }
    if let Some(exit) = recent(ui, app, actions, pictures, gpu) {
        return Some(exit);
    }
    theme::section(ui, "Start");
    if controls::picker(ui, "New scenario", "get-started-new") {
        return Some(HomeExit::NewScenario);
    }
    ui.same_line();
    if controls::picker(ui, "Open disc or maps", "home-maps") {
        st.page = Page::Maps;
        return None;
    }
    if can_resume {
        controls::same_line_if_fits(ui, "Return to editor");
        if controls::action(ui, "Return to editor", "workspace-resume") {
            return Some(HomeExit::Editor);
        }
    }
    theme::section(ui, "More");
    entries(ui, app, st, fonts)
}

/// After a run that did not end: nothing was reopened and no game started.
/// Continue (below) restores, checked; Start safe keeps the defaults.
fn interrupted(ui: &Ui, app: &mut App) {
    if app.frame.safe_start.is_none() {
        return;
    }
    {
        let _warn = ui.push_style_color(StyleColor::Text, theme::WARN);
        ui.text_wrapped(
            "Studio did not close properly last time. Nothing was reopened and no game started. Continue restores the last session once it checks out, or start safe with the default layout.",
        );
    }
    if controls::action(ui, "Start safe", "workspace-safe-start") {
        app.keep_safe_start();
    }
    ui.spacing();
}

/// Looking, empty install, installing or missing content, with the next step.
fn install_state(ui: &Ui, app: &App, st: &mut WorkspaceUi) {
    let summary = app.content_summary();
    match summary.state() {
        StartState::Ready => {}
        StartState::Looking => ui.text_disabled("Looking in the disc folder\u{2026}"),
        StartState::Installing => {
            let (_, line) = summary.installing.as_ref().expect("installing");
            ui.text_wrapped(format!("Installing: {line}"));
            if controls::action(ui, "View the install", "get-started-install") {
                st.page = Page::Maps;
            }
        }
        StartState::MissingContent => {
            {
                let _warn = ui.push_style_color(StyleColor::Text, theme::WARN);
                ui.text_wrapped(format!(
                    "{} found and not imported yet. Import to open their levels.",
                    crate::app::frame::plural(summary.to_import, "source is", "sources are"),
                ));
            }
            if controls::action(ui, "Import", "get-started-import") {
                st.page = Page::Maps;
            }
        }
        StartState::Empty => {
            ui.text_wrapped(
                "Studio has no Halo content yet. Open a disc image, a map or a folder of maps, or put them in the disc folder.",
            );
            if let Some(folder) = app.content_folder() {
                ui.text_disabled(format!("Disc folder \u{b7} {}", folder.display()));
            }
            if controls::action(ui, "Set up Tags", "get-started-extract") {
                st.page = Page::Extract;
            }
        }
    }
}

/// The held session: what Continue reopens, whether it checks out, what
/// will not come back, and the last Continue's failure.
fn continue_card(ui: &Ui, app: &mut App, st: &mut WorkspaceUi, fonts: &Fonts) -> Option<HomeExit> {
    let plan = app.continue_check()?;
    theme::section(ui, "Continue");
    {
        let _font = ui.push_font(fonts.medium);
        ui.text(plan.title());
    }
    ui.text_disabled(plan.line());
    if plan.ok() {
        let _ok = ui.push_style_color(StyleColor::Text, theme::OK);
        ui.text_wrapped("Checked: everything it reopens is there. No game starts.");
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
    theme::section(ui, "Recent scenarios");
    if cards.is_empty() {
        ui.text_disabled("The levels you open show here.");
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

/// Devices, Game content, Rules and Tag repo.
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
    if destination(ui, fonts, "Game content###home-packages", "Packages, patches and their load order.") {
        return Some(HomeExit::Packages);
    }
    if destination(ui, fonts, "Rules###home-game-types", "Rule scripts and the maps they play on.") {
        return Some(HomeExit::GameTypes);
    }
    let ready = app.tags_root().join("repo.txt").is_file() || app.workspace.progress().is_some();
    let repo = if ready {
        "Browse tags and inspect their references."
    } else {
        "Extract tags from a Halo 2 source to browse and inspect them."
    };
    if destination(ui, fonts, "Tag repo###home-repository", repo) {
        if ready {
            return Some(HomeExit::Repository);
        }
        st.page = Page::Extract;
    }
    None
}
