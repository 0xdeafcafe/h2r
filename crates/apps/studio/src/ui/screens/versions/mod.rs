//! Versions (docs/apps/studio/project-history.md): a project's folder in
//! Git. Its branches and commits are at the left ([`past`]), the files that
//! changed since the last commit in the middle ([`files`]), what changed in
//! the one picked at the foot, and the next commit at the right
//! ([`commit`]). A package's own history is the Changes screen's.
//!
//! Every control is a `history.*` call (`api::history`) that passes the
//! status's `state`, so an edit made from a view gone stale is refused. What
//! ick holds and has not saved is no file yet, and is named apart.

mod asks;
mod commit;
mod files;
mod past;

use dear_imgui_rs::{Key, Ui};
use serde_json::{Value, json};
use studio_proto::method as m;
use workspace::history::Status as Files;

use self::asks::{Branching, PutBack};
use self::files::Side;
use super::model::free;
use crate::app::shell::{LinkPage, Page};
use crate::app::{Action, App};
use crate::ui::file_dialog::FileDialog;
use crate::ui::interact;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const PAST: &str = "past";
const COMMIT: &str = "commit";
const DIFF: &str = "diff";
const LOG: &str = "log";
const DIFF_H: f32 = 260.0;

/// The keys, as `app::shortcuts` names them.
const STAGE_KEY: &str = "Put the file in the next commit, or take it out";
const STAGE_ALL_KEY: &str = "Put every file in the next commit";
const BRANCH_KEY: &str = "Make a branch";
const READ_KEY: &str = "Read the project's folder again";
const BACK_KEY: &str = "Put the file back as it was";
const COMMIT_KEY: &str = "Commit";
const MESSAGE_KEY: &str = "Write the message";

/// Whether the keyboard is the page's.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    app.front_page() == Page::Link(LinkPage::Git)
}

fn call(cx: &mut Cx<'_, '_>, method: &'static str, params: Value) {
    cx.actions.push(Action::HistoryCommand { method, params });
}

/// A call that changes the project: it carries the state the window shows.
fn edit(cx: &mut Cx<'_, '_>, method: &'static str, mut params: Value) {
    let Some(state) = cx.app.history.status.as_ref().map(|s| s.state.clone()) else { return };
    params["expect"] = json!(state);
    call(cx, method, params);
}

/// `one`, or `many` of them: "3 files".
fn counted(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

fn staged(status: &Files) -> usize {
    status.entries.iter().filter(|e| e.staged.is_some()).count()
}

fn unstaged(status: &Files) -> usize {
    status.entries.iter().filter(|e| e.unstaged.is_some()).count()
}

#[derive(Default)]
pub(in crate::ui) struct Versions {
    /// The frame it was last drawn in: coming back reads the folder again.
    frame: Option<usize>,
    folder: String,
    files: files::Files,
    past: past::Past,
    commit: commit::Next,
    branching: Option<Branching>,
    putting_back: Option<PutBack>,
    /// The file whose commits were asked for last.
    logged: Option<String>,
}

impl Versions {
    /// Files change outside ick too, so the folder is read when the page
    /// comes to the front.
    fn turn(&mut self, cx: &mut Cx<'_, '_>) {
        self.files.follow_project(cx.app);
        let now = cx.ui.frame_count();
        if self.frame.is_none_or(|at| now > at + 1) && cx.app.history.root.is_some() {
            call(cx, m::HISTORY_STATUS, json!({}));
        }
        self.frame = Some(now);
        let log = cx.app.history.log.as_ref().map(|(path, _)| path);
        if log != self.logged.as_ref() {
            self.logged = log.cloned();
            if self.logged.is_some() {
                cx.show_pane(LOG);
            }
        }
    }

    /// The page's own keys, in whichever part has the keyboard.
    fn keys(&mut self, cx: &mut Cx<'_, '_>, pane: &str) {
        let ui = cx.ui;
        if !cx.focused || !free(ui) || ui.is_any_item_active() || cx.app.history.status.is_none() {
            return;
        }
        let io = ui.io();
        let pressed = |key| ui.is_key_pressed_with_repeat(key, false);
        if io.key_super() || io.key_ctrl() {
            if pressed(Key::Enter) {
                self.commit.go(cx);
            }
            return;
        }
        if io.key_alt() || io.key_shift() {
            return;
        }
        let by = isize::from(ui.is_key_pressed(Key::DownArrow)) - isize::from(ui.is_key_pressed(Key::UpArrow));
        if by != 0 && pane == PAST {
            self.past.step(cx.app, by);
        } else if by != 0 {
            self.files.step(cx, by);
        } else if pressed(Key::S) {
            self.files.turn_batch(cx);
        } else if interact::edit_escape(ui) {
            self.files.escape();
        } else if pressed(Key::A) {
            edit(cx, m::HISTORY_STAGE, json!({}));
        } else if pressed(Key::R) {
            call(cx, m::HISTORY_STATUS, json!({}));
        } else if pressed(Key::C) {
            self.commit.write = true;
            cx.show_pane(COMMIT);
        } else if pressed(Key::B) {
            self.branch(cx);
        } else if pressed(Key::Delete) || pressed(Key::Backspace) {
            self.put_back(cx, None);
        }
    }

    fn branch(&mut self, cx: &Cx<'_, '_>) {
        if cx.app.history.status.as_ref().is_some_and(|s| s.head.is_some()) {
            self.branching = Some(Branching::new(self.past.start(cx.app)));
        }
    }

    /// Asks whether `path`, or the file picked, goes back to the last commit.
    fn put_back(&mut self, cx: &Cx<'_, '_>, path: Option<String>) {
        let Some(status) = &cx.app.history.status else { return };
        if path.is_none() && self.files.several() {
            return;
        }
        let path = path.or_else(|| files::picked(cx.app).map(|(path, _)| path));
        if let Some(path) = path.filter(|p| files::why_kept(status, p).is_none()) {
            self.putting_back = Some(PutBack::new(path, &status.state));
        }
    }

    /// What is said over the files. The room left under it.
    fn says(&self, cx: &Cx<'_, '_>, room: [f32; 2]) -> [f32; 2] {
        let ui = cx.ui;
        let mut said = Vec::new();
        match &cx.app.history.result {
            Some(Err(why)) => said.push((Level::Error, why.clone())),
            Some(Ok(words)) if !words.is_empty() => said.push((Level::Done, words.clone())),
            _ => {}
        }
        let drafts = cx.app.history_drafts();
        if !drafts.is_empty() && cx.app.history.root.is_some() {
            said.push((Level::Warning, format!("Not saved in ick, so not files yet: {}. Save them to see them here", drafts.join(", "))));
        }
        let [x, y] = ui.cursor_screen_pos();
        for (level, words) in &said {
            let at = ui.cursor_screen_pos()[1];
            ui.set_cursor_screen_pos([x + space::EDGE, at + space::ICON]);
            feedback::explain(ui, *level, words, (room[0] - 2.0 * space::EDGE).max(1.0));
            end_at(ui, [x, ui.item_rect_max()[1] + space::ICON]);
        }
        let high = ui.cursor_screen_pos()[1] - y;
        [room[0], (room[1] - high).max(1.0)]
    }

    /// With no project open: where to keep one.
    fn closed(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2]) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let top = (room[1] * 0.4).min(240.0);
        let hint = "Every commit can be come back to. Git's own tools work in the folder too, and nothing is sent anywhere";
        feedback::empty(ui, "versions-none", Icon::Clock, "Keep a project's versions in a folder of its own", hint, None, [room[0], top]);
        let w = size::FORM_W.min(room[0] - 2.0 * space::EDGE).max(1.0);
        let left = (x + (room[0] - w) * 0.5).round();
        ui.set_cursor_screen_pos([left, y + top]);
        let off = (!cx.studio.dialogs).then_some("File pickers open in the window only");
        let choose = Button::new("versions-choose", "Choose\u{2026}", "Picks the folder").beside_field().off(off);
        let field_w = w - choose.natural(ui) - space::word();
        let tip = Tip::new("Folder", "Where the project is kept, as a full path").note("Not ick's own data folder");
        bar::action_group_spaced(ui, space::word(), |row| {
            row.item(field_w, |ui| TextField::new("versions-folder", tip, "/path/to/project", field_w).show(ui, &mut self.folder));
            if row.show(choose)
                && let Some(at) = FileDialog::new().set_title("Choose the project's folder").pick_folder()
            {
                self.folder = at.display().to_string();
            }
        });
        let folder = self.folder.trim().to_owned();
        let off = folder.is_empty().then_some("Say which folder first");
        ui.set_cursor_screen_pos([left, y + top + size::FIELD + space::EDGE]);
        bar::action_group_spaced(ui, space::word(), |row| {
            let start = Button::new("versions-start", "Start here", "Makes a Git history in this folder, with the rules that leave built maps out and keep pictures and sounds in LFS");
            if row.show(start.tone(Tone::Primary).off(off)) {
                call(cx, m::HISTORY_START, json!({"root": folder}));
            }
            if row.show(Button::new("versions-open", "Open it", "Uses the Git history this folder has already").off(off)) {
                call(cx, m::HISTORY_OPEN, json!({"root": folder}));
            }
        });
        end_at(ui, [x, y + room[1]]);
    }
}

impl Screen for Versions {
    fn id(&self) -> &'static str {
        "versions"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Git)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        self.turn(cx);
        self.keys(cx, "");
        let room = self.says(cx, cx.room);
        if cx.app.history.status.is_none() {
            return self.closed(cx, room);
        }
        if let Some(path) = self.files.draw(cx, room) {
            self.put_back(cx, Some(path));
        }
        Branching::ask(&mut self.branching, cx);
        PutBack::ask(&mut self.putting_back, cx);
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        if app.history.status.is_none() {
            return Vec::new();
        }
        let mut panes = vec![
            Pane::new(PAST, "Branches and commits", Icon::Clock, Place::Left),
            Pane::new(COMMIT, "Next commit", Icon::Save, Place::Right),
            Pane::new(DIFF, "What changed", Icon::Text, Place::Foot).size(DIFF_H),
        ];
        if app.history.log.is_some() {
            panes.push(Pane::new(LOG, "The file's commits", Icon::List, Place::Foot).size(DIFF_H));
        }
        panes
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.keys(cx, id);
        match id {
            PAST => {
                if let Some(from) = self.past.draw(cx) {
                    self.branching = Some(Branching::new(Some(from)));
                }
            }
            COMMIT => self.commit.draw(cx),
            DIFF => self.files.diff(cx),
            LOG => past::log(cx),
            _ => {}
        }
    }

    fn bars(&self, app: &App) -> Bars {
        Bars { tools: app.history.status.is_some(), strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(status) = cx.app.history.status.clone() else { return };
        let read = Tool::new("versions-read", Icon::Refresh, "Read again", "Reads the folder's branches, commits and changed files again");
        if read.key(Bound::Panel(READ_KEY)).show(ui) {
            call(cx, m::HISTORY_STATUS, json!({}));
        }
        bar::gap(ui);
        let picked = files::picked(cx.app);
        let none = picked.is_none().then_some("Pick a file first");
        let batch = self.files.batch(cx.app);
        let out = batch.as_ref().is_ok_and(|(side, _, _)| *side == Side::Staged);
        let (icon, words, does) = if out { files::UNSTAGE } else { files::STAGE };
        let many = batch.as_ref().map_or(0, |(_, paths, _)| paths.len());
        let label = if many > 1 { format!("{words} {many} files") } else { words.to_owned() };
        let does = if many <= 1 { does } else if out { "Takes the picked files out of the next commit" } else { "Puts the picked files in the next commit" };
        if Tool::new("versions-stage", icon, &label, does).key(Bound::Panel(STAGE_KEY)).off(batch.err()).show(ui) {
            self.files.turn_batch(cx);
        }
        bar::next(ui);
        let all = Tool::new("versions-stage-all", Icon::SaveAll, "Put in all", "Puts every changed file in the next commit");
        if all.key(Bound::Panel(STAGE_ALL_KEY)).off((unstaged(&status) == 0).then_some("Every change is in the next commit")).show(ui) {
            edit(cx, m::HISTORY_STAGE, json!({}));
        }
        bar::next(ui);
        let none_in = (staged(&status) == 0).then_some("Nothing is in the next commit");
        if Tool::new("versions-unstage-all", Icon::Close, "Take out all", "Takes every file out of the next commit. The changes stay").off(none_in).show(ui) {
            edit(cx, m::HISTORY_UNSTAGE, json!({}));
        }
        bar::next(ui);
        let kept = picked.as_ref().and_then(|(path, _)| files::why_kept(&status, path));
        let back_off = self.files.several().then_some("Pick one file to put back").or(none).or(kept);
        let back = Tool::new("versions-back", Icon::Undo, "Put back\u{2026}", "Makes the file as the last commit has it. It asks first");
        if back.key(Bound::Panel(BACK_KEY)).off(back_off).show(ui) {
            self.put_back(cx, None);
        }
        bar::gap(ui);
        let no_head = status.head.is_none().then_some("Commit once before making a branch");
        let branch = Tool::new("versions-branch", Icon::Split, "New branch\u{2026}", "Starts another line of work, from what is picked at the left or from here");
        if branch.key(Bound::Panel(BRANCH_KEY)).off(no_head).show(ui) {
            self.branch(cx);
        }
        bar::next(ui);
        let drafts = cx.app.history_drafts();
        let to = self.past.branch(cx.app).cloned();
        let off = match &to {
            None => Some("Pick a branch at the left first".to_owned()),
            Some(to) => past::switch_block(&status, to, &drafts),
        };
        let switch = Tool::new("versions-switch", Icon::Forward, "Switch to it", "Makes the folder's files those of the branch picked");
        if switch.off(off.as_deref()).show(ui)
            && let Some(to) = to
        {
            edit(cx, m::HISTORY_SWITCH, json!({"name": to.name}));
        }
        bar::gap(ui);
        if Tool::new("versions-other", Icon::FolderOpen, "Another project", "Closes this one here, and asks for another's folder").show(ui) {
            self.folder.clear();
            cx.app.history.close();
        }
    }

    fn status(&self, app: &App) -> Status {
        let Some(status) = &app.history.status else {
            return Status { hint: "Say which folder to keep the project in".into(), cells: Vec::new() };
        };
        let branch = status.branch.clone().map_or_else(|| "On no branch".to_owned(), |b| format!("On {b}"));
        let mut cells = vec![
            Cell { id: "staged", words: format!("{} in the next commit", staged(status)), does: "Goes to the next commit", acts: true },
            Cell { id: "branch", words: branch, does: "The branch the folder's files are of", acts: false },
        ];
        let unsaved = app.unsaved_count();
        if unsaved > 0 {
            cells.insert(0, Cell { id: "unsaved", words: format!("{unsaved} not saved"), does: "Edits that are not files yet. Press to save them all", acts: true });
        }
        let hint = if files::picked(app).is_some() { "S puts it in the next commit or takes it out, Delete puts it back" } else { "Press a file to see what changed in it" };
        Status { hint: hint.into(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "unsaved" => cx.actions.push(Action::SaveAll),
            "staged" => cx.show_pane(COMMIT),
            _ => {}
        }
    }
}

/// Room before the next thing in a pane.
fn below(ui: &Ui) {
    let [x, y] = ui.cursor_screen_pos();
    end_at(ui, [x, y + space::EDGE]);
}

#[cfg(test)]
mod tests;
