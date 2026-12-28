//! Saved script drafts and their timed cues in the Cinematic tree. The
//! inspector changes the title, picked cue and source of the open draft.
//! A cue is written before changing drafts, picking another or compiling.

use std::cell::RefCell;
use std::path::PathBuf;

use dear_imgui_rs::{StyleVar, Ui};
use hs::cinematic::{Event, Track};

use crate::app::cinematic_drafts::{self, Draft};
use crate::app::cinematics::{timeline::timecode, words::call_words};
use crate::app::{Action, App};
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Shown, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{self, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, disclosure, feedback, field, touch};
use crate::ui::shell::Cx;

const PANE: &str = "script-draft";

/// Directory reads belong to opening or refreshing the list, never a frame
/// of typing. Only names are cached. A press reads the saved source afresh.
#[derive(Default)]
struct Index {
    of: Option<(PathBuf, Option<u64>)>,
    names: Vec<(u64, String)>,
    issue: Option<String>,
    folded: bool,
}

thread_local! {
    static INDEX: RefCell<Index> = RefCell::default();
}

impl Index {
    fn follow(&mut self, app: &App) {
        let active = app.cinematic_drafts.active.as_ref();
        let key = (app.data_root(), active.map(|d| d.id));
        if self.of.as_ref() != Some(&key) {
            self.names.clear();
            self.issue = match cinematic_drafts::saved(&key.0) {
                Ok(saved) => {
                    self.names.extend(saved.into_iter().map(|d| (d.id, d.title)));
                    None
                }
                Err(why) => Some(why.to_string()),
            };
            if self.of.as_ref().is_none_or(|(root, _)| root != &key.0) {
                self.folded = active.is_none();
            } else if active.is_some() {
                self.folded = false;
            }
            self.of = Some(key);
        }
        // Keep the current draft reachable even when its file could not be saved.
        if let Some(active) = active {
            if let Some((_, name)) = self.names.iter_mut().find(|(id, _)| *id == active.id) {
                name.clone_from(&active.title);
            } else {
                self.names.insert(0, (active.id, active.title.clone()));
            }
        }
    }

    /// Whether there was a match, and whether to bring up the inspector.
    fn rows(&mut self, ui: &Ui, app: &mut App, find: &str, focused: bool) -> (bool, bool) {
        self.follow(app);
        let find = find.trim().to_lowercase();
        let active = app.cinematic_drafts.active.as_ref().map(|d| d.id);
        let open = !self.folded || !find.is_empty();
        let entries = self.names.iter().filter(|(_, title)| title.to_lowercase().contains(&find));
        let count = entries.clone().count();
        if count == 0 && !find.is_empty() {
            return (false, false);
        }
        let head = Row::new("cine-script-drafts", "Script drafts")
            .icon(Icon::Folder).tree(0, Some(open)).note(&count.to_string())
            .does("Saved cutscene scripts and the open draft's cues")
            .trail(Icon::Refresh, "Refresh", "Reads the saved draft names again").show(ui);
        if head.trail {
            self.of = None;
        }
        if let Some(expand) = head.fold.or_else(|| head.clicked.then_some(!open)) {
            self.folded = !expand;
        }
        if !open {
            return (true, false);
        }
        if let Some(why) = &self.issue {
            problem(ui, "Can't read the saved drafts. Refresh to try again.", why);
        } else if count == 0 {
            feedback::message(ui, Level::Info, "No saved drafts", ui.content_region_avail()[0]);
        }
        let mut asked = false;
        for (id, name) in entries {
            let current = Some(*id) == active;
            let name = if name.trim().is_empty() { "Untitled cinematic" } else { name };
            let hit = Row::new(&format!("draft-{id}"), name).icon(Icon::Script).tree(1, None)
                .selected(current, focused).does("Opens this script and its cues in Script draft").show(ui);
            if hit.clicked || hit.opened {
                if !current {
                    open_saved(app, *id);
                }
                return (true, true);
            }
            if current {
                asked |= cues(ui, app, focused);
            }
        }
        (true, asked)
    }
}

/// Called among the Cinematic tree's groups, inside its search and scroll.
pub(super) fn tree(cx: &mut Cx<'_, '_>, find: &str) -> bool {
    let (any, asked) = INDEX.with_borrow_mut(|index| index.rows(cx.ui, cx.app, find, cx.focused));
    if asked {
        cx.show_pane(PANE);
    }
    any
}

fn write_pending(app: &mut App) -> bool {
    if app.cinematic_cue_apply().is_err() {
        return false;
    }
    if app.cinematic_drafts.issue.is_some() {
        app.save_cinematic_draft();
    }
    app.cinematic_drafts.issue.is_none()
}

fn open_saved(app: &mut App, id: u64) {
    if !write_pending(app) {
        return;
    }
    let read = cinematic_drafts::saved(&app.data_root()).map_err(|why| why.to_string())
        .and_then(|saved| saved.into_iter().find(|d| d.id == id).ok_or_else(|| "That draft is no longer saved. Refresh the list.".to_owned()));
    match read {
        Ok(draft) => {
            if app.cinematic_draft_switch(draft).is_ok() {
                app.cinematic_drafts.said = None;
            }
        }
        Err(why) => app.cinematic_drafts.said = Some(Err(why)),
    }
}

/// The tree comes from the source *before* applying the cue in hand. An
/// earlier replacement can change every later byte offset, including when
/// several calls are written into the same cue.
fn pick(app: &mut App, mut span: (usize, usize)) {
    if let Some(cue) = &app.cinematic_drafts.cue {
        if cue.span == span {
            return;
        }
        if cue.edited() && cue.span.1 <= span.0 {
            let shift = cue.text.trim().len() as isize - cue.before.len() as isize;
            span = (span.0.saturating_add_signed(shift), span.1.saturating_add_signed(shift));
        }
    }
    if let Err(why) = app.cinematic_cue_apply().and_then(|_| app.cinematic_cue_pick(span)) {
        app.cinematic_drafts.said = Some(Err(why));
    }
}

fn cue_icon(event: &Event) -> Icon {
    match event.track {
        Track::Control => Icon::Film,
        Track::Camera => Icon::Camera,
        Track::Title => Icon::Text,
        Track::Fade => Icon::Moon,
        Track::Recording => Icon::Players,
        Track::Wait => Icon::Clock,
        Track::Script => Icon::Script,
    }
}

fn cues(ui: &Ui, app: &mut App, focused: bool) -> bool {
    let Some(Draft { id, source, .. }) = &app.cinematic_drafts.active else { return false };
    let timeline = match hs::cinematic::timeline(source, &format!("shot_{id}"), &|_| false) {
        Ok(line) => line,
        Err(why) => {
            problem(ui, "Check the script to see its cues.", &why);
            return false;
        }
    };
    if timeline.events.is_empty() {
        feedback::message(ui, Level::Info, "The script has no timed cues", ui.content_region_avail()[0]);
    }
    for event in timeline.events {
        let (start, end) = event.span;
        let words = call_words(&event.call, &event.args, event.ticks);
        let mut at = timecode(event.tick);
        if event.after_open {
            at.push('+');
        }
        let selected = app.cinematic_drafts.cue.as_ref().is_some_and(|c| c.draft == *id && c.span == event.span);
        let call = source.get(start..end).unwrap_or(&event.call);
        let hit = Row::new(&format!("cue-{start}"), &words).icon(cue_icon(&event)).tree(2, None)
            .note(&at).selected(selected, focused).does(call).show(ui);
        if hit.clicked || hit.opened {
            pick(app, event.span);
            return true;
        }
    }
    false
}

/// The right dock when the tree lives in Cinematic.
pub(super) fn pane(cx: &mut Cx<'_, '_>) {
    touch::scroll(cx.ui, "##cine-draft", cx.room, || inspector(cx.ui, cx.app));
}

/// Single-pane host. The same tree stays available above the inspector
/// where the screen gives the draft only its right dock.
pub(super) fn draw(ui: &Ui, app: &mut App, _actions: &mut Vec<Action>) {
    let room = [ui.content_region_avail()[0], size::row() * 7.0];
    touch::scroll(ui, "##cine-draft-list", room, || {
        INDEX.with_borrow_mut(|index| index.rows(ui, app, "", true));
    });
    inspector(ui, app);
}

fn inspector(ui: &Ui, app: &mut App) {
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
    let width = ui.content_region_avail()[0].max(1.0);
    bar::pane_tools(ui, width, size::TOOL, |end| match end {
        bar::End::Left => bar::word(ui, "Script draft"),
        bar::End::Right => {
            if Tool::new("create-cinematic-draft", Icon::Add, "New draft", "Starts a cutscene script and saves it separately").show(ui)
                && write_pending(app) && app.new_cinematic_draft()
            {
                app.cinematic_drafts.said = None;
            }
        }
    });
    let Some(draft) = &mut app.cinematic_drafts.active else { return };
    let tip = Tip::new("Title", "The name in the list of drafts");
    let mut renamed = false;
    Property { id: "cine-draft-name", tip, ..Property::default() }.show(ui, |w, _| {
        renamed = TextField::new("cinematic-draft-title", tip, "Untitled cinematic", w).show(ui, &mut draft.title);
    });
    if renamed {
        app.save_cinematic_draft();
    }
    if let Some(cue) = &mut app.cinematic_drafts.cue {
        let tip = Tip::new("Cue", "The selected call. Picking another cue, switching drafts or compiling writes it first.");
        let mut apply = false;
        let mut reset = false;
        // A cue can hold several calls and may span several lines.
        if disclosure::fold(ui, "Selected cue", true) {
            field::area(ui, "cinematic-cue", tip, &mut cue.text, [-1.0, 3.0 * size::ROW]);
            let off = (!cue.edited()).then_some("The cue matches the script");
            bar::action_group_spaced(ui, space::ICON, |row| {
                apply = row.show(Button::new("update-cinematic-cue", "Update cue", "Writes this cue into the saved script").icon(Icon::Done).off(off));
                reset = row.show(Button::new("reset-cinematic-cue", "Put back", "Leaves the script as it is").icon(Icon::Undo).off(off));
            });
        } else if cue.edited() {
            feedback::message(ui, Level::Info, "The selected cue has edits", width);
        }
        if apply {
            let _ = app.cinematic_cue_apply();
        } else if reset {
            app.cinematic_drafts.cue = None;
            app.cinematic_drafts.said = None;
        }
    }
    let pending = app.cinematic_drafts.cue.as_ref().is_some_and(|cue| cue.edited());
    if disclosure::fold(ui, "Script", true)
        && let Some(draft) = &mut app.cinematic_drafts.active
    {
        let tip = Tip::new("Script", "The whole cutscene. Changes are saved to this draft as you type.");
        let _off = touch::disabled::off_if(ui, pending, "Update the cue or put it back before editing the script");
        if field::area(ui, "cinematic-draft-source", tip, &mut draft.source, [-1.0, 8.0 * size::ROW]) {
            app.cinematic_drafts.cue = None;
            app.cinematic_drafts.said = None;
            app.save_cinematic_draft();
        }
    }
    compile(ui, app, width);
}

/// Check precisely the script Compile would write, without applying the
/// pending edit. The app caches the dry run by source and level revision.
fn check(app: &mut App) -> Result<(), String> {
    let drafts = &mut app.cinematic_drafts;
    let Some(cue) = drafts.cue.as_ref().filter(|cue| cue.edited()) else {
        return app.cinematic_draft_fit();
    };
    let draft = drafts.active.as_mut().ok_or("Open a draft first")?;
    let (a, b) = cue.span;
    if draft.id != cue.draft || draft.source.get(a..b) != Some(cue.before.as_str()) {
        return Err("The cue has moved in the script. Copy your edit, put the cue back and pick it again.".into());
    }
    let original = draft.source.clone();
    draft.source.replace_range(a..b, cue.text.trim());
    let fit = app.cinematic_draft_fit();
    if let Some(active) = &mut app.cinematic_drafts.active {
        active.source = original;
    }
    fit
}

fn compile(ui: &Ui, app: &mut App, width: f32) {
    let map = app.session.map_name().map(str::to_owned);
    let tip = Tip::new("Level", "Compile adds the script to this level as one change. Save keeps it.");
    Property { id: "cine-draft-target", tip, ..Property::default() }.show(ui, |w, _| {
        Shown::new("cine-draft-level", tip, map.as_deref().unwrap_or("None open"), w).show(ui);
    });
    let why = check(app).err().map(|reason| crate::plain::shown(&reason).into_owned());
    let does = "Checks the script and adds it to the level as one change";
    if Button::new("install-cinematic-draft", "Compile into level", does).tone(Tone::Primary)
        .width(width).off(why.as_deref()).show(ui) && write_pending(app)
    {
        let _ = app.cinematic_draft_compile();
    }
    if let Some(reason) = why {
        feedback::explain(ui, Level::Warning, &reason, width);
    }
    match &app.cinematic_drafts.said {
        Some(Ok(line)) => {
            let words = if line.starts_with("cue written") { "Cue saved" } else { "Script added to the level. Save to keep it." };
            if app.cinematic_drafts.issue.is_none() {
                feedback::message(ui, Level::Done, words, width);
            }
        }
        Some(Err(why)) => problem(ui, "Couldn't finish. Your changes are still here.", why),
        None => {}
    }
    if let Some(why) = &app.cinematic_drafts.issue {
        problem(ui, "Couldn't save the draft.", why);
        if Button::new("retry-cinematic-draft", "Try again", "Writes this draft to its own file again").show(ui) {
            app.save_cinematic_draft();
        }
    }
}

fn problem(ui: &Ui, words: &str, why: &str) {
    feedback::explain(ui, Level::Warning, words, ui.content_region_avail()[0]);
    tips::last(ui, &Tip::new(words, why));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::level_tab::LevelTab;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::play::testing::Temp;
    use crate::script::{Button as Mouse, Step};

    fn frames(h: &mut Headless, app: &mut App) {
        for _ in 0..5 {
            h.frame(app, 1.0 / 60.0).unwrap();
        }
    }

    fn press(h: &mut Headless, app: &mut App, part: &str) {
        h.step(app, &Step::Click(part.to_owned(), Mouse::Left)).unwrap();
        frames(h, app);
    }

    #[test]
    fn the_tree_opens_cues_and_the_right_script_survives_switching_drafts() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        let dir = Temp::new("cine-draft-tree");
        let mut app = App::new();
        app.set_data_root(dir.0.join("data"));
        app.dispatch(Action::OpenSource(dir.map("example")));
        assert!(app.choose_level_tab(LevelTab::Cinematics));
        assert!(app.new_cinematic_draft());
        frames(&mut h, &mut app);

        let first = app.cinematic_drafts.active.clone().unwrap();
        let at = first.source.find("(cinematic_start)").unwrap();
        press(&mut h, &mut app, &format!("###cue-{at}"));
        assert_eq!(app.cinematic_drafts.cue.as_ref().unwrap().text, "(cinematic_start)");
        assert!(h.scene.find("##cinematic-cue").is_ok());
        app.cinematic_drafts.cue.as_mut().unwrap().text = "(cinematic_start) (sleep 15)".into();
        frames(&mut h, &mut app);
        press(&mut h, &mut app, "###update-cinematic-cue");
        assert!(app.cinematic_drafts.cue.is_none());
        assert!(h.scene.find("##cinematic-cue").is_err());
        assert!(h.scene.find("##cinematic-draft-source").is_ok());
        press(&mut h, &mut app, "##create-cinematic-draft");
        assert_ne!(app.cinematic_drafts.active.as_ref().unwrap().id, first.id);
        press(&mut h, &mut app, &format!("###draft-{}", first.id));
        let opened = app.cinematic_drafts.active.as_ref().unwrap();
        assert_eq!(opened.id, first.id);
        assert!(opened.source.contains("(sleep 15)"));
        assert!(h.scene.find("###install-cinematic-draft").is_ok());
    }

    #[test]
    fn checking_does_not_save_a_cue_and_picking_a_later_one_accounts_for_the_write() {
        let dir = Temp::new("cine-draft-shift");
        let mut app = App::new();
        app.set_data_root(dir.0.join("data"));
        assert!(app.new_cinematic_draft());
        let draft = app.cinematic_drafts.active.clone().unwrap();
        let line = hs::cinematic::timeline(&draft.source, &format!("shot_{}", draft.id), &|_| false).unwrap();
        pick(&mut app, line.events[0].span);
        app.cinematic_drafts.cue.as_mut().unwrap().text = "(cinematic_start) (sleep 15)".into();
        assert!(check(&mut app).is_err(), "no level is open");
        assert!(app.cinematic_drafts.fit.as_ref().unwrap().source.contains("(sleep 15)"));
        assert_eq!(app.cinematic_drafts.active.as_ref().unwrap().source, draft.source);
        assert_eq!(cinematic_drafts::saved(&app.data_root()).unwrap()[0].source, draft.source);
        pick(&mut app, line.events[1].span);
        assert_eq!(app.cinematic_drafts.cue.as_ref().unwrap().text, "(cinematic_stop)");
        assert!(cinematic_drafts::saved(&app.data_root()).unwrap()[0].source.contains("(sleep 15)"));
    }
}
