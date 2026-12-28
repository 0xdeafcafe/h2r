//! Repository controls opened from the package's About pane.
//! Each edit goes through the guarded history API.

mod asks;
mod commit;
mod files;
mod past;

use dear_imgui_rs::{Key, PopupQueryFlags};
use serde_json::{Value, json};
use studio_proto::method as m;
use workspace::history::Status as Files;

use self::asks::{Branching, PutBack};
use self::files::Side;
use crate::ui::interact;
use crate::ui::kit::keys;
use crate::app::{Action, App};
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::tabs;
use crate::ui::shell::Cx;

/// The keys, as `app::shortcuts` names them.
const STAGE_KEY: &str = "Put the file in the next commit, or take it out";
const STAGE_ALL_KEY: &str = "Put every file in the next commit";
const BRANCH_KEY: &str = "Make a branch";
const READ_KEY: &str = "Read the project's folder again";
const BACK_KEY: &str = "Put the file back as it was";
const COMMIT_KEY: &str = "Commit";
const MESSAGE_KEY: &str = "Write the message";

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
pub(super) struct Repository {
    open: bool,
    view: usize,
    follow_diff: bool,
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

impl Repository {
    /// Open on the package folder, or keep the same folder's controls.
    pub(super) fn open(&mut self, app: &mut App, folder: &str) {
        let path = std::path::Path::new(folder);
        let same = self.folder == folder || app.history.root.as_deref().is_some_and(|root| {
            hostfs::canonicalize(path).is_ok_and(|at| at == root)
        });
        if !same {
            app.history.close();
            *self = Self::default();
        }
        self.folder = folder.to_owned();
        self.open = true;
        self.frame = None;
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut open = self.open;
        let title = "Keep the package in Git###package-repository";
        crate::ui::kit::dialog::Dialog::new(title).preview()
            .lead("Review files, branches and commits for this package.")
            .show(ui, &mut open, |d| {
                d.panel("##package-repository-body", |room| {
                    let outer = (cx.room, cx.focused);
                    cx.room = room;
                    cx.focused = ui.is_window_focused_with_flags(dear_imgui_rs::FocusedFlags::ROOT_AND_CHILD_WINDOWS);
                    self.draw_inside(cx);
                    (cx.room, cx.focused) = outer;
                });
                let close = Button::new("package-repository-close", "Close", "Returns to the package");
                d.buttons(&[(crate::ui::kit::dialog::Foot::Leaves, close)]).is_some()
            });
        self.open = open;
    }

    fn draw_inside(&mut self, cx: &mut Cx<'_, '_>) {
        self.turn(cx);
        self.says(cx);
        let ui = cx.ui;
        let room = ui.content_region_avail();
        if cx.app.history.status.is_none() {
            self.closed(cx, room);
            return;
        }
        let mut dock = Dock::new(ui, Area::here(ui, room));
        let saved = (cx.app.unsaved_count() == 0).then_some("Nothing is unsaved");
        let save = Button::new("repository-save", "Save all", "Saves open edits to the package that gets your saves").off(saved);
        dock.top(size::PANE_TOOLS, |area| {
            bar::pane_bar(ui, "repository-tools", area.width(), save.natural(ui), |end, _| match end {
                bar::End::Left => self.tools(cx),
                bar::End::Right => {
                    if bar::centred(ui, size::button(), || save.show(ui)) {
                        cx.actions.push(Action::SaveAll);
                    }
                }
            });
        });
        let views = [
            ("Files", "Files that have changed"),
            ("Branches and commits", "Other lines of work and earlier versions"),
            ("Next commit", "What you are about to record"),
            ("What changed", "The lines of the file you picked"),
            ("The file's commits", "Earlier versions of the file you picked"),
        ];
        let count = if cx.app.history.log.is_some() { views.len() } else { views.len() - 1 };
        self.view = self.view.min(count - 1);
        if let Some(view) = tabs::switch(ui, "repository-view", &views[..count], self.view) {
            self.view = view;
        }
        self.keys(cx);
        cx.room = ui.content_region_avail();
        match self.view {
            0 => {
                let from = cx.actions.len();
                if let Some(path) = self.files.draw(cx, cx.room) {
                    self.put_back(cx, Some(path));
                }
                self.follow_diff = !self.files.several() && cx.actions[from..].iter().any(|a| matches!(a, Action::HistoryCommand { method: m::HISTORY_DIFF, .. }));
            }
            1 => {
                if let Some(from) = self.past.draw(cx) {
                    self.branching = Some(Branching::new(Some(from)));
                }
            }
            2 => self.commit.draw(cx),
            3 => self.files.diff(cx),
            _ => past::log(cx),
        }
        Branching::ask(&mut self.branching, cx);
        PutBack::ask(&mut self.putting_back, cx);
    }

    /// Read the folder again when the controls open.
    fn turn(&mut self, cx: &mut Cx<'_, '_>) {
        self.files.follow_project(cx.app);
        let now = cx.ui.frame_count();
        if self.frame.is_none_or(|at| now > at + 1) && cx.app.history.root.is_some() {
            call(cx, m::HISTORY_STATUS, json!({}));
        }
        self.frame = Some(now);
        let log = cx.app.history.log.as_ref().map(|(path, _)| path);
        if std::mem::take(&mut self.follow_diff) && cx.app.history.diff.is_some() {
            self.view = 3;
        }
        if log != self.logged.as_ref() {
            self.logged = log.cloned();
            if self.logged.is_some() {
                self.view = 4;
            }
        }
    }

    /// The page's own keys, in whichever part has the keyboard.
    fn keys(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if !cx.focused || interact::text_active(ui) || ui.is_any_item_active() || keys::steering()
            || ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP_ID)
        {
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
        if by != 0 && self.view == 1 {
            self.past.step(cx.app, by);
        } else if by != 0 && self.view == 0 {
            self.files.step(cx, by);
        } else if pressed(Key::S) {
            self.files.turn_batch(cx);
        } else if self.view == 0 && pressed(Key::Escape) && self.files.escape() {
            interact::consume_escape();
        } else if pressed(Key::A) {
            edit(cx, m::HISTORY_STAGE, json!({}));
        } else if pressed(Key::R) {
            call(cx, m::HISTORY_STATUS, json!({}));
        } else if pressed(Key::C) {
            self.commit.write = true;
            self.view = 2;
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
    fn says(&self, cx: &Cx<'_, '_>) {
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
        if !said.is_empty() {
            layout::column(ui, |column| column.inset(Pad::sides(space::edge(), space::icon()), |column| {
                column.gap(space::icon());
                for (level, words) in &said {
                    column.put(|width| feedback::explain(ui, *level, words, width));
                }
            }));
        }
    }

    /// With no project open: where to keep one.
    fn closed(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2]) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, room));
        let head = dock.cut(Edge::Top, Len::Part { share: 0.4, least: 0.0, most: size::LEFT.0 });
        let hint = "Every commit can be come back to. Git's own tools work in the folder too, and nothing is sent anywhere";
        head.draw(ui, |area| feedback::empty(ui, "versions-none", Icon::Clock, "Keep a project's versions in a folder of its own", hint, None, area.size()));
        dock.fill(|area| {
            let area = area.pad(Pad::sides(space::edge(), 0.0));
            area.stick(Stick::Top, [size::FORM_W, area.height()]).draw(ui, |area| self.folder_form(cx, area));
        });
    }

    fn folder_form(&mut self, cx: &mut Cx<'_, '_>, area: Area) {
        let ui = cx.ui;
        let off = (!cx.studio.dialogs).then_some("File pickers open in the window only");
        let choose = Button::new("versions-choose", "Choose\u{2026}", "Picks the folder").beside_field().off(off);
        let tip = Tip::new("Folder", "Where the project is kept, as a full path").note("Not ick's own data folder");
        layout::column_wide(ui, area.width(), |column| {
            column.gap(space::edge());
            column.put(|width| {
                layout::across(ui, [width, size::field()], &[Len::REST, Len::Is(choose.natural(ui))], space::word(), |n, cell| {
                    if n == 0 {
                        TextField::new("versions-folder", tip, "/path/to/project", cell.width()).show(ui, &mut self.folder);
                        interact::cancelled_edit(ui);
                    } else if choose.width(cell.width()).show(ui)
                        && let Some(at) = FileDialog::new().set_title("Choose the project's folder").pick_folder()
                    {
                        self.folder = at.display().to_string();
                    }
                });
            });
            let folder = self.folder.trim().to_owned();
            let off = folder.is_empty().then_some("Say which folder first");
            column.put(|_| bar::action_group_spaced(ui, space::word(), |row| {
                let start = Button::new("versions-start", "Start here", "Makes a Git history in this folder, with the rules that leave built maps out and keep pictures and sounds in LFS");
                if row.show(start.tone(Tone::Primary).off(off)) {
                    call(cx, m::HISTORY_START, json!({"root": folder}));
                }
                if row.show(Button::new("versions-open", "Open it", "Uses the Git history this folder has already").off(off)) {
                    call(cx, m::HISTORY_OPEN, json!({"root": folder}));
                }
            }));
        });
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
            self.past = past::Past::default();
            self.commit = commit::Next::default();
            self.view = 0;
        }
    }

}
