//! Home, the pinned first tab and the page every ordinary launch opens on
//! (docs/apps/studio/home.md, "Home"). A first-time user reaches a
//! level without knowing about tags, packages or scenarios:
//!
//! - An open in flight, with what it is waiting on, while it lasts.
//! - Calm notices: the safe start after a run that did not end, unsaved
//!   text that run left (`app::draft_journal`), and where the install
//!   stands (`App::content_summary`).
//! - Needs attention: the current problems with an action to repair each.
//! - The hero: the held session with **Continue** (`App::continue_check`),
//!   else the level open in the editor with **Return to editor**, else a
//!   welcome with **Open level** (the one level picker, `ui::chain_row`,
//!   whose empty state sets up a source).
//! - **Recent levels**: the levels last opened as a gallery of cards, a
//!   designed poster for a level with no picture.
//! - **Start**: tiles for **Open level** (when the hero holds another
//!   action), **New scenario**, **Devices**, **Packages**, **Game
//!   content** and **Games**.
//!
//! The painting is `theme::welcome`.
use std::path::Path;
use std::sync::{Arc, OnceLock};

use cmd_import::Game;
use dear_imgui_rs::{StyleVar, TextureId, Ui};
use level_sources::Mode;

use super::{HomeExit, WorkspaceUi};
use crate::app::level_catalog::{ContentSummary, Entry, OpenWith, StartState, What};
use crate::app::map_pack::Picture;
use crate::app::tags_side::{self as recents, RECENT_SHOWN};
use crate::app::{Action, App};
use crate::theme::welcome::{self, CardLook, HeroLine, HeroLook, Poster, TileLook};
use crate::theme::{self, icon};
use crate::ui::chain_row::{entry_glyph, open_action};
use crate::ui::controls;
use crate::ui::map_list::MapListUi;
use crate::viewport::Gpu;

/// Recent levels shown: the last one too, since Continue is the session.
const RECENT_MAX: usize = RECENT_SHOWN + 1;
/// Between Home's own notices (the library's and the install's): one
/// block, so the hero and the Start tiles stay in view below them.
const NOTICE_GAP: f32 = 4.0;

/// A level as the hero and its card show it, read from the level catalog.
struct Level {
    id: String,
    title: String,
    /// The game's description of it, under the hero's title.
    about: String,
    /// Its game and the card's line (`Halo 2 · lockout.map`).
    line: String,
    tip: Option<String>,
    picture: Option<Arc<Picture>>,
    game: Game,
    mode: Mode,
    glyph: &'static str,
    open: OpenWith,
}

impl Level {
    fn of(e: &Entry<'_>, open: &OpenWith) -> Self {
        let game = open.identity().0;
        Level {
            id: e.id.clone(),
            title: e.title.clone(),
            about: e.card.map(|c| c.description.clone()).unwrap_or_default(),
            line: format!("{} \u{b7} {}", game.label(), e.line),
            tip: e.tooltip(),
            picture: e.picture.cloned(),
            game,
            mode: e.mode,
            glyph: entry_glyph(e).0,
            open: open.clone(),
        }
    }

    fn poster(&self) -> Poster {
        poster(self.game, self.mode)
    }

    /// Its game and mode, for the hero's eyebrow: `Halo 2 · Multiplayer`.
    fn kind(&self) -> String {
        match mode_label(self.mode) {
            Some(mode) => format!("{} \u{b7} {mode}", self.game.label()),
            None => self.game.label().to_owned(),
        }
    }
}

/// A level's poster tone, as every surface draws a level with no picture
/// (`welcome::poster_of`): its game's hue, cool for a campaign, warm for
/// multiplayer, slate for a shared map.
fn poster(game: Game, mode: Mode) -> Poster {
    welcome::poster_of(game.key(), mode)
}

fn mode_label(mode: Mode) -> Option<&'static str> {
    match mode {
        Mode::Campaign => Some("Campaign"),
        Mode::Multiplayer => Some("Multiplayer"),
        Mode::Shared => None,
    }
}

/// The level the catalog lists that `rank` ranks best (lowest) among
/// those that open; the first listed on a tie.
fn find_level(app: &App, rank: impl Fn(&Entry<'_>, &OpenWith) -> Option<u8>) -> Option<Level> {
    let catalog = app.level_catalog("");
    catalog
        .tabs
        .iter()
        .flat_map(|t| &t.groups)
        .flat_map(|g| &g.entries)
        .filter_map(|e| match &e.what {
            What::Open(with) => rank(e, with).map(|r| (r, e, with)),
            _ => None,
        })
        .min_by_key(|(r, ..)| *r)
        .map(|(_, e, with)| Level::of(e, with))
}

/// The held session's level: from its own source first, then one with a
/// picture.
fn held_level(app: &App, level: &str, source: Option<&Path>) -> Option<Level> {
    let want = level.strip_suffix(".map").unwrap_or(level).to_ascii_lowercase();
    find_level(app, |e, with| {
        (with.identity().1 == want).then(|| {
            let same = matches!(with, OpenWith::Content { path, .. } if Some(path.as_path()) == source);
            u8::from(!same) * 2 + u8::from(e.picture.is_none())
        })
    })
}

/// A level's picture on the GPU, under the key its card uses.
fn texture(level: &Level, pictures: &mut MapListUi, gpu: &mut Gpu<'_>) -> Option<(TextureId, [u32; 2])> {
    let pic = level.picture.as_ref()?;
    let texture = pictures.picture(gpu, &format!("get-started-{}", level.id), pic)?;
    Some((texture, [pic.width, pic.height]))
}

/// The icon's portrait layer, without its plate or lettering. Share the
/// decoded pixels across frames and let each renderer own its texture.
fn portrait(pictures: &mut MapListUi, gpu: &mut Gpu<'_>) -> Option<TextureId> {
    static PORTRAIT: OnceLock<Arc<Picture>> = OnceLock::new();
    let pic = PORTRAIT.get_or_init(|| {
        let image = app_icon::decode(include_bytes!("../../../assets/about/cortana.png"))
            .expect("bundled ick portrait");
        Arc::new(Picture { width: image.width, height: image.height, rgba: image.pixels })
    });
    pictures.picture(gpu, "get-started:portrait", pic)
}

/// The room between Home's blocks on a page of [`welcome::tallness`]
/// `tall`, over the item spacing on each side.
fn gap(ui: &Ui, tall: f32) {
    let spacing = ui.clone_style().item_spacing()[1];
    ui.dummy([0.0, (welcome::home_gap(tall) - 2.0 * spacing).max(0.0)]);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    ui: &Ui,
    app: &mut App,
    st: &mut WorkspaceUi,
    actions: &mut Vec<Action>,
    can_resume: bool,
    dialogs: bool,
    pictures: &mut MapListUi,
    gpu: &mut Gpu<'_>,
) -> Option<HomeExit> {
    let plan = app.continue_check();
    let held = plan.is_some();
    let greeting = !held && !can_resume;
    // Resolve the picture once so the header and the hero agree on
    // where Cortana belongs, even for a level without a thumbnail.
    let level = match plan {
        Some(plan) => plan.level.as_deref().and_then(|l| held_level(app, l, plan.source.as_deref())),
        None if can_resume => find_level(app, |e, _| e.current.then_some(u8::from(e.picture.is_none()))),
        None => latest_level(app),
    };
    let picture = level.as_ref().and_then(|l| texture(l, pictures, gpu));
    let art = welcome::masthead(ui, picture, portrait(pictures, gpu));
    let tall = welcome::tallness(ui.content_region_avail()[1]);
    opening(ui, app);
    interrupted(ui, app);
    needs_attention(ui, app, dialogs);
    recovered_text(ui, app);
    let summary = app.content_summary();
    {
        let spacing = ui.clone_style().item_spacing();
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([spacing[0], NOTICE_GAP]));
        library_notice(ui, app);
        if !greeting || level.is_some() || summary.state() == StartState::MissingContent {
            install_state(ui, app, st, &summary);
        }
    }
    let compact = can_resume && !held && ui.window_size()[1] < welcome::HOME_TALL[0];
    let exit = if held {
        continue_hero(ui, app, st, can_resume, tall, level.as_ref(), art).flatten()
    } else if can_resume {
        return_hero(ui, app, tall, level.as_ref(), art, compact)
    } else {
        welcome_hero(ui, app, level.as_ref(), actions, tall, art, &summary)
    };
    if exit.is_some() {
        return exit;
    }
    before_safe_start(ui, app);
    if !compact {
        gap(ui, tall);
    }
    if let Some(exit) = recent(ui, app, actions, tall, pictures, gpu, compact) {
        return Some(exit);
    }
    start_tiles(ui, app, st, !greeting)
}

/// No tag tree: the library's empty state used to say so beside Home. A
/// notice above the hero, one line like the others there, with the way in:
/// Home's own Set up tag library page.
fn library_notice(ui: &Ui, app: &mut App) {
    if !app.no_tag_library() {
        return;
    }
    if controls::notice(
        ui,
        theme::type_glyph::tags_home().0,
        "No tag library yet",
        "Set up the library to browse tags across maps.",
        Some("Set up tag library###home-tags-setup"),
    ) {
        app.frame.home_extract = true;
    }
    controls::name_last_control("Set up tag library · No tag library yet");
}

/// Repairs use the same commands as the pages that own each problem.
fn needs_attention(ui: &Ui, app: &mut App, dialogs: bool) {
    use crate::app::home_attention::Repair;
    use crate::ui::games_page;

    let rows = app.home_attention();
    if rows.is_empty() {
        return;
    }
    welcome::heading(ui, "Needs attention", None);
    for (i, row) in rows.into_iter().enumerate() {
        let picker = matches!(row.action, Repair::ChooseFolder);
        let off = match &row.action {
            Repair::ChooseFolder if !dialogs => Some(games_page::NO_WINDOW),
            Repair::Retry(_) | Repair::Update(_) if app.content_progress().is_some() => {
                Some("Wait for the current installation to finish")
            }
            _ => None,
        };
        if controls::repair_band(
            ui,
            &row.message,
            row.action.is_stale(),
            row.action.label(),
            &format!("home-attention-{i}"),
            off,
        ) {
            if picker {
                games_page::choose_folder(app);
            } else {
                row.action.run(app);
            }
        }
    }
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
/// A calm band with Start safe, which keeps the defaults; Continue (the
/// hero) shows what Restore brings back and restores it, checked. Either
/// way saving resumes.
fn interrupted(ui: &Ui, app: &mut App) {
    if app.frame.safe_start.is_none() {
        return;
    }
    let detail = if app.continue_check().is_some() {
        "Nothing was reopened and no game started. Continue shows what the last session brings back; or start safe with the default layout."
    } else {
        "It left no session to restore, so ick starts with the default layout and no game."
    };
    let title = "ick did not close properly last time";
    if controls::notice(ui, icon::INFO, title, detail, Some("Start safe###workspace-safe-start")) {
        app.keep_safe_start();
    }
}

/// Unsaved text a run that did not end left (`app::draft_journal`), apart
/// from the workspace Continue restores: a band, then each draft with its
/// map, language, key, package and when it changed, to **Restore** among
/// the drafts or **Discard**.
fn recovered_text(ui: &Ui, app: &mut App) {
    if app.string_drafts.recovered.is_empty() {
        return;
    }
    let now = recents::now();
    let title = format!(
        "{} left by a run that did not end",
        crate::app::frame::plural(app.string_drafts.recovered.len(), "unsaved string", "unsaved strings"),
    );
    controls::notice(
        ui,
        icon::SAVE,
        &title,
        "Restore puts it back as unsaved text; nothing is saved until you save it.",
        None,
    );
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

/// What the welcome hero says for the install: looking, empty, installing
/// or missing content, else that a level is a pick away.
fn install_words(summary: &ContentSummary) -> (&'static str, String) {
    match summary.state() {
        StartState::Ready | StartState::MissingContent => (
            "Open a level",
            "Pick a level from your discs, maps and packages, or start a scenario of your own.".to_owned(),
        ),
        StartState::Looking => ("Open a level", "Looking in the disc folder\u{2026}".to_owned()),
        StartState::Installing => {
            let (_, line) = summary.installing.as_ref().expect("installing");
            ("Installing your content", format!("Installing: {line}"))
        }
        StartState::Empty => (
            "Bring in your Halo content",
            "ick has no Halo content yet. Open level to open a disc image, a map or a folder of maps.".to_owned(),
        ),
    }
}

/// Where the install stands as a calm band, when the hero holds a level
/// (the welcome hero says it itself). Nothing when it is ready.
fn install_state(ui: &Ui, app: &mut App, st: &mut WorkspaceUi, summary: &ContentSummary) {
    let (title, detail) = match summary.state() {
        StartState::Ready => return,
        StartState::Looking => ("Looking in the disc folder\u{2026}".to_owned(), String::new()),
        StartState::Installing => {
            let (_, line) = summary.installing.as_ref().expect("installing");
            ("Installing".to_owned(), line.clone())
        }
        StartState::MissingContent => {
            let count = crate::app::frame::plural(summary.to_import, "source", "sources");
            let title = format!("{count} available to convert");
            let names = app.conversion_sources().map(|s| app.source_display_name(s)).collect::<Vec<_>>().join(", ");
            let clicked = controls::notice(ui, icon::DISC, &title, &names, Some("View in Games###home-conversions"));
            controls::name_last_control(&format!("View in Games · {title} · {names}"));
            if clicked {
                st.games.show_conversions(app.conversion_sources().map(crate::app::content_sources::source_id).collect());
                app.dispatch(Action::OpenPage("games".into()));
            }
            return;
        }
        StartState::Empty => (
            "ick has no Halo content yet".to_owned(),
            "Open level to open a disc image, a map or a folder of maps.".to_owned(),
        ),
    };
    controls::notice(ui, icon::DISC, &title, &detail, None);
}

/// The level last opened that the catalog still has, for the welcome.
fn latest_level(app: &mut App) -> Option<Level> {
    let list = app.recent_levels();
    let catalog = app.level_catalog("");
    let shown = recents::resolve(&list, &catalog);
    shown.first().map(|s| Level::of(s.entry, &s.with))
}

/// No session held and nothing open: the welcome. With a level opened
/// before, it picks that one up, over its picture: **Open <level>** first,
/// **Open level** beside it. Else it says what the install needs next and
/// **Open level** is its one action.
fn welcome_hero(
    ui: &Ui,
    app: &mut App,
    latest: Option<&Level>,
    actions: &mut Vec<Action>,
    tall: f32,
    art: welcome::HeroArt,
    summary: &ContentSummary,
) -> Option<HomeExit> {
    let (title, about, eyebrow) = match latest {
        Some(l) => (
            format!("Pick up {}", l.title),
            "Or open another level from your discs, maps and packages.".to_owned(),
            format!("Home \u{b7} {}", l.kind()),
        ),
        None => {
            let (title, about) = install_words(summary);
            (title.to_owned(), about, "Home".to_owned())
        }
    };
    let room = welcome::hero(
        ui,
        &HeroLook {
            art,
            poster: latest.map_or(welcome::POSTER_H2_CAMPAIGN, Level::poster),
            glyph: latest.map_or(icon::MAP, |l| l.glyph),
            eyebrow: &eyebrow,
            title: &title,
            about: &about,
            lines: &[],
            tall,
            compact: false,
        },
    );
    ui.set_cursor_screen_pos(room.actions);
    let mut exit = None;
    if let Some(l) = latest {
        if controls::primary_action_off(ui, &format!("Open {}", l.title), "get-started-pick-up", None) {
            app.frame.chain.restore(None);
            actions.push(open_action(l.open.clone()));
            exit = Some(HomeExit::Editor);
        }
        ui.same_line();
        if controls::action(ui, "Open level", "get-started-open") {
            open_picker(app);
        }
    } else if controls::primary_action_off(ui, "Open level", "get-started-open", None) {
        open_picker(app);
    }
    welcome::hero_end(ui, &room);
    exit
}

/// Back on Home with a level open: that level, with **Return to editor**.
fn return_hero(ui: &Ui, app: &App, tall: f32, level: Option<&Level>, art: welcome::HeroArt, compact: bool) -> Option<HomeExit> {
    let title = match &level {
        Some(l) => l.title.clone(),
        None => app.loaded_map().map_or_else(|| "Pick up where you were".to_owned(), str::to_owned),
    };
    let eyebrow = level.map_or_else(|| "Open now".to_owned(), |l| format!("Open now \u{b7} {}", l.kind()));
    let about = level.map(|l| l.about.clone()).unwrap_or_default();
    let lines = [HeroLine { glyph: "", tone: theme::DIM, text: "Your tabs and edits are as you left them." }];
    let room = welcome::hero(
        ui,
        &HeroLook {
            art,
            poster: level.map_or(welcome::POSTER_OTHER, Level::poster),
            glyph: level.map_or(icon::FOLDER_OPEN, |l| l.glyph),
            eyebrow: &eyebrow,
            title: &title,
            about: if compact { "" } else { &about },
            lines: if compact { &[] } else { &lines },
            tall,
            compact,
        },
    );
    ui.set_cursor_screen_pos(room.actions);
    let back = controls::primary_action_off(ui, "Return to editor", "workspace-resume", None);
    welcome::hero_end(ui, &room);
    back.then_some(HomeExit::Editor)
}

/// The held session as the hero: its level's picture and name, what
/// Continue reopens, whether it checks out, what will not come back and
/// the last Continue's failure, with **Continue**, **Forget** and, with a
/// level open, **Return to editor**. None when no session is held.
fn continue_hero(
    ui: &Ui,
    app: &mut App,
    st: &mut WorkspaceUi,
    can_resume: bool,
    tall: f32,
    level: Option<&Level>,
    art: welcome::HeroArt,
) -> Option<Option<HomeExit>> {
    let plan = app.continue_check()?;
    let mut lines: Vec<(&'static str, [f32; 4], String)> = vec![("", theme::DIM, plan.line())];
    if plan.ok() {
        // "Checked" only for a level found in its source's list of maps;
        // else that the source is there and the level is checked on open.
        let (checked, line) = plan.check_line();
        lines.push(if checked { (icon::CHECK_CIRCLE, theme::OK, line) } else { (icon::INFO, theme::INFO, line) });
    } else {
        lines.extend(plan.blockers.iter().map(|why| (icon::ALERT_TRIANGLE, theme::ERROR, why.clone())));
    }
    lines.extend(plan.left_out.iter().map(|part| ("", theme::FAINT, format!("Left out: {part}"))));
    if let Some(why) = app.continue_failed().map(str::to_owned).or_else(|| st.continue_note.clone()) {
        lines.push((icon::ALERT, theme::WARN, why));
    }
    let title = level.map_or_else(|| plan.title(), |l| l.title.clone());
    let eyebrow = level.map_or_else(|| "Continue".to_owned(), |l| format!("Continue \u{b7} {}", l.kind()));
    let glyph = match &level {
        Some(l) => l.glyph,
        None if plan.package.is_some() => icon::PACKAGE,
        None if plan.repository => theme::type_glyph::tags_home().0,
        None => icon::FOLDER_OPEN,
    };
    let about = level.map(|l| l.about.clone()).unwrap_or_default();
    let shown: Vec<HeroLine<'_>> = lines.iter().map(|(glyph, tone, text)| HeroLine { glyph, tone: *tone, text }).collect();
    let room = welcome::hero(
        ui,
        &HeroLook {
            art,
            poster: level.map_or(welcome::POSTER_OTHER, Level::poster),
            glyph,
            eyebrow: &eyebrow,
            title: &title,
            about: &about,
            lines: &shown,
            tall,
            compact: false,
        },
    );
    ui.set_cursor_screen_pos(room.actions);
    let off = (!plan.ok()).then_some("Its source, level or package is gone");
    let mut exit = None;
    if controls::primary_action_off(ui, "Continue", "get-started-continue", off) {
        match app.continue_session() {
            Ok(done) => {
                st.continue_note = None;
                exit = if done.repository {
                    Some(HomeExit::Repository)
                } else if done.opens() || !app.home_front() {
                    Some(HomeExit::Editor)
                } else {
                    None
                };
            }
            Err(why) => st.continue_note = Some(why),
        }
    }
    if exit.is_none() && !plan.interrupted && app.continue_check().is_some() {
        ui.same_line();
        if controls::action(ui, "Forget", "get-started-forget") {
            app.forget_held_session();
            st.continue_note = None;
        }
    }
    if exit.is_none() && can_resume {
        ui.same_line();
        if controls::action(ui, "Return to editor", "workspace-resume") {
            exit = Some(HomeExit::Editor);
        }
    }
    welcome::hero_end(ui, &room);
    Some(exit)
}

/// The levels last opened, as a gallery of cards: each its picture, or a
/// poster in its game's and mode's tone with its name; when it was opened
/// on a pill. The open level already has the banner.
fn recent(
    ui: &Ui,
    app: &mut App,
    actions: &mut Vec<Action>,
    tall: f32,
    pictures: &mut MapListUi,
    gpu: &mut Gpu<'_>,
    compact: bool,
) -> Option<HomeExit> {
    let list = app.recent_levels();
    let cards: Vec<(Level, u64)> = {
        let catalog = app.level_catalog("");
        recents::resolve(&list, &catalog)
            .into_iter()
            .filter(|s| !s.entry.current)
            .take(RECENT_MAX)
            .map(|s| (Level::of(s.entry, &s.with), s.recent.at))
            .collect()
    };
    if cards.is_empty() {
        if app.continue_check().is_none() && !app.session.is_open() {
            welcome::heading(ui, "Recent levels", None);
            ui.text_disabled("The levels you open show here.");
            gap(ui, tall);
        }
        return None;
    }
    if welcome::heading(ui, "Recent levels", Some("More levels\u{2026}###get-started-more-levels")) {
        open_picker(app);
    }
    let now = recents::now();
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let step = welcome::CARD_GAP;
    let cols = welcome::columns(w, welcome::CARD_MIN_W, step, welcome::CARD_MAX_COLUMNS);
    let cw = welcome::column_w(w, cols, step);
    let ch = welcome::card_h(ui, cw);
    // Whole rows only: no card alone on a row; the rest are in the picker.
    let max_rows = if compact { 1 } else { welcome::CARD_MAX_ROWS };
    let cards = &cards[..welcome::whole_rows(cards.len(), cols, max_rows)];
    let mut open = None;
    for (i, (card, at)) in cards.iter().enumerate() {
        let (col, row) = ((i % cols) as f32, (i / cols) as f32);
        ui.set_cursor_screen_pos([x + col * (cw + step), y + row * (ch + step)]);
        let ago = recents::opened_ago(now, *at);
        let look = CardLook {
            picture: texture(card, pictures, gpu),
            poster: card.poster(),
            poster_title: Some(&card.title),
            glyph: card.glyph,
            title: &card.title,
            line: &card.line,
            badge: &ago,
        };
        if welcome::level_card(ui, &format!("{}###get-started-recent-{}", card.title, card.id), cw, &look) {
            open = Some(card.open.clone());
        }
        crate::ui::controls::tooltip_data(ui, &[card.tip.clone().unwrap_or_default(), format!("Opened {ago}")]);
    }
    let rows = cards.len().div_ceil(cols) as f32;
    ui.set_cursor_screen_pos([x, y]);
    ui.dummy([w, rows * (ch + step) - step]);
    gap(ui, tall);
    let with = open?;
    app.frame.chain.restore(None);
    actions.push(open_action(with));
    Some(HomeExit::Editor)
}

/// Where a start tile leads.
#[derive(Clone, Copy)]
enum Start {
    OpenLevel,
    NewScenario,
    Devices,
    Packages,
    GameContent,
    Games,
}

/// One start tile: where it leads, its whole label (its stable ID), its
/// icon and tint, its title and what it opens.
struct Tile {
    to: Start,
    label: &'static str,
    glyph: &'static str,
    tint: [f32; 4],
    title: &'static str,
    about: &'static str,
}

/// The start tiles: Open level (unless the hero holds it), New scenario,
/// Devices, Packages, Game content and Games (the disc folder by game, its installs
/// and your packages), in rows as even as the width allows.
fn start_tiles(ui: &Ui, app: &mut App, st: &mut WorkspaceUi, with_open: bool) -> Option<HomeExit> {
    let devices = if app.device_build.busy() {
        "A device job is running. View its output or cancel it."
    } else {
        "Build, install and debug on iPhone, iPad, Apple TV, Quest or Xbox."
    };
    let inks = theme::RIBBON_INKS;
    let mut tiles = Vec::new();
    if with_open {
        tiles.push(Tile {
            to: Start::OpenLevel,
            label: "Open level###get-started-open",
            glyph: icon::FOLDER_OPEN,
            tint: theme::ACCENT,
            title: "Open level",
            about: "Pick a level from your discs, maps and packages.",
        });
    }
    tiles.extend([
        Tile {
            to: Start::NewScenario,
            label: "New scenario\u{2026}###get-started-new",
            glyph: icon::MAP_PLUS,
            tint: inks[1],
            title: "New scenario",
            about: "Name a scenario, pick a starter and build it.",
        },
        Tile {
            to: Start::Devices,
            label: "Devices###home-devices",
            glyph: icon::MONITOR_SMARTPHONE,
            tint: inks[2],
            title: "Devices",
            about: devices,
        },
        Tile {
            to: Start::Packages,
            label: "Packages###home-packages",
            glyph: icon::PACKAGE,
            tint: inks[3],
            title: "Packages",
            about: "Packages, patches and their load order.",
        },
        Tile {
            to: Start::GameContent,
            label: "Game content###home-game-types",
            glyph: icon::SWORDS,
            tint: inks[0],
            title: "Game content",
            about: "Game types, scripts, variants, map variants and films.",
        },
        Tile {
            to: Start::Games,
            label: "Games###home-games",
            glyph: icon::DISC,
            tint: inks[2],
            title: "Games",
            about: "The disc folder by game, its installs, and your packages.",
        },
    ]);
    welcome::heading(ui, "Start", None);
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let step = welcome::CARD_GAP;
    let fit = welcome::columns(w, welcome::TILE_MIN_W, step, welcome::TILE_MAX_COLUMNS);
    let cols = welcome::balanced(tiles.len(), fit);
    let tw = welcome::column_w(w, cols, step);
    let th = tiles.iter().map(|t| welcome::tile_h(ui, tw, t.about)).fold(0.0, f32::max);
    let mut picked = None;
    for (i, t) in tiles.iter().enumerate() {
        let (col, row) = ((i % cols) as f32, (i / cols) as f32);
        ui.set_cursor_screen_pos([x + col * (tw + step), y + row * (th + step)]);
        let look = TileLook { glyph: t.glyph, tint: t.tint, title: t.title, about: t.about };
        if welcome::start_tile(ui, t.label, [tw, th], &look) {
            picked = Some(t.to);
        }
    }
    let rows = tiles.len().div_ceil(cols) as f32;
    ui.set_cursor_screen_pos([x, y]);
    ui.dummy([w, rows * (th + step) - step]);
    match picked? {
        Start::OpenLevel => {
            open_picker(app);
            None
        }
        Start::NewScenario => Some(HomeExit::NewScenario),
        Start::Devices => {
            st.device_builds(app);
            None
        }
        Start::Packages => Some(HomeExit::Packages),
        Start::GameContent => Some(HomeExit::GameTypes),
        Start::Games => {
            app.dispatch(Action::OpenPage(crate::app::shell::LinkPage::Games.key().into()));
            None
        }
    }
}
