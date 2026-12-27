//! The questions of the page: which package changes go to, and what a change
//! of the history is called. A tag's Save asks them too
//! (`ui::tags::receipt`).

use dear_imgui_rs::{MouseButton, StyleVar, Ui};

use ::workspace::journal::{Change, Row as Did};

use super::parts::counted;
use crate::app::App;
use crate::app::changes_rows::RowKey;
use crate::app::package_journal::ChangeRef;
use crate::ui::controls;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{TextField, search};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::kit::words::paragraph;

const MOVE: &str = "Move to a package###changes-moving";
const RENAME: &str = "Name the change###changes-naming";
/// How many packages the list shows at once.
const SHOWN: usize = 8;

enum What {
    /// Changes of a package, as it holds them.
    Rows(Vec<RowKey>),
    /// What one Save wrote, by its entry of the history.
    Save { id: String, count: usize },
}

/// The question of which package they go to.
pub(in crate::ui) struct Move {
    from: String,
    what: What,
    find: String,
    /// The package picked; none for a new one.
    to: Option<String>,
    name: String,
    why: Option<String>,
    asked: bool,
}

impl Move {
    fn new(app: &App, from: &str, what: What) -> Self {
        let working = app.working_summary().id;
        let to = if working != from { Some(working) } else { app.package_summaries().iter().find(|s| s.id != from).map(|s| s.id.clone()) };
        Self { from: from.to_owned(), what, find: String::new(), to, name: String::new(), why: None, asked: true }
    }

    pub(super) fn rows(app: &App, from: &str, rows: Vec<RowKey>) -> Self {
        Self::new(app, from, What::Rows(rows))
    }

    /// What `saved` wrote, or why it can't be moved.
    pub(in crate::ui) fn save(app: &App, saved: &ChangeRef) -> Result<Self, String> {
        let change = app.change_read(&saved.package, &saved.id)?;
        let adds = |row: &&Did| match row {
            Did::Field(f) => f.after.is_some(),
            Did::Patch(p) => p.after.is_some(),
            Did::File(_) | Did::Header(_) | Did::Item(_) => false,
        };
        let count = change.rows.iter().filter(adds).count();
        if count == 0 {
            return Err(format!("{} adds nothing that can be moved", saved.name));
        }
        Ok(Self::new(app, &saved.package, What::Save { id: saved.id.clone(), count }))
    }

    fn count(&self) -> usize {
        match &self.what {
            What::Rows(rows) => rows.len(),
            What::Save { count, .. } => *count,
        }
    }

    /// Move them, into a package made for them when none was picked.
    fn go(&self, app: &mut App) -> Result<(), String> {
        let to = match &self.to {
            Some(to) => to.clone(),
            None => {
                let name = self.name.trim();
                let id = crate::app::edit_target::slug_of(name);
                crate::app::package_doc::new(&app.data_root(), &id, name).map_err(|e| e.to_string())?;
                app.packages_changed();
                id
            }
        };
        match &self.what {
            What::Save { id, .. } => app.move_tag_save(&self.from, &to, id),
            What::Rows(rows) => {
                let moved = app.move_rows(&self.from, &to, rows)?;
                for (row, why) in &moved.left {
                    app.error(format!("{} stays: {why}", row.word()));
                }
                Ok(())
            }
        }
    }

    /// The question, while there is one. Whether they were moved.
    pub(in crate::ui) fn ask(slot: &mut Option<Self>, ui: &Ui, app: &mut App) -> bool {
        let Some(open) = slot.as_mut() else { return false };
        if std::mem::take(&mut open.asked) {
            ui.open_popup(MOVE);
        }
        let mut answer = Some(false);
        if let Some(_dialog) = crate::ui::kit::dialog::auto_dialog(ui, MOVE, None) {
            answer = open.draw(ui, app);
            if answer == Some(true)
                && let Err(why) = open.go(app)
            {
                open.why = Some(why);
                answer = None;
            }
            if answer.is_some() {
                ui.close_current_popup();
            }
        }
        if answer.is_some() {
            *slot = None;
        }
        answer == Some(true)
    }

    fn draw(&mut self, ui: &Ui, app: &App) -> Option<bool> {
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        let w = crate::ui::kit::dialog::dialog_width(ui, size::FORM_W);
        let words = format!("{} of {} go to the package you pick, and out of this one.", counted(self.count(), "change"), app.package_name(&self.from));
        paragraph(ui, &words, t::TEXT, w);
        gap(ui);
        let find = "Find a package";
        search(ui, "changes-move-find", Tip::new(find, "Lists only the packages with these words in their name"), find, &mut self.find, w);
        let mut twice = false;
        let needle = self.find.trim().to_lowercase();
        scroll(ui, "##changes-move-to", [w, SHOWN as f32 * size::ROW], || {
            let new = Row::new("changes-move-new", "A new package").icon(Icon::New).list().selected(self.to.is_none(), true);
            if new.does("Makes a package and puts them in it").show(ui).clicked {
                self.to = None;
            }
            for s in app.package_summaries().iter().filter(|s| s.id != self.from && s.name.to_lowercase().contains(&needle)) {
                let (id, count) = (format!("changes-move-to-{}", s.id), counted(s.changes, "change"));
                let on = self.to.as_deref() == Some(s.id.as_str());
                let hit = Row::new(&id, &s.name).icon(Icon::Package).note(&count).list().selected(on, true).does("They go to this package").show(ui);
                if hit.clicked {
                    self.to = Some(s.id.clone());
                }
                twice |= hit.at.hovered && ui.is_mouse_double_clicked(MouseButton::Left);
            }
        });
        if self.to.is_none() {
            gap(ui);
            let tip = Tip::new("Name", "What the new package is called");
            TextField::new("changes-move-name", tip, "The new package's name", w).show(ui, &mut self.name);
        }
        if let Some(why) = &self.why {
            gap(ui);
            feedback::explain(ui, Level::Error, why, w);
        }
        gap(ui);
        let off = (self.to.is_none() && self.name.trim().is_empty()).then_some("Name the new package");
        menu::dialog_foot(ui, "changes-move", "Move", false, off).or(twice.then_some(true))
    }
}

/// The question of what a change is called.
pub(in crate::ui) struct Rename {
    change: ChangeRef,
    name: String,
    why: Option<String>,
    asked: bool,
}

impl Rename {
    pub(in crate::ui) fn new(change: ChangeRef) -> Self {
        Self { name: change.name.clone(), change, why: None, asked: true }
    }

    /// The question, while there is one. The change, once it has its name.
    pub(in crate::ui) fn ask(slot: &mut Option<Self>, ui: &Ui, app: &mut App) -> Option<Change> {
        let open = slot.as_mut()?;
        let first = std::mem::take(&mut open.asked);
        if first {
            ui.open_popup(RENAME);
        }
        let mut answer = Some(false);
        let mut named = None;
        if let Some(_dialog) = crate::ui::kit::dialog::auto_dialog(ui, RENAME, None) {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let w = crate::ui::kit::dialog::dialog_width(ui, size::FORM_W);
            if first {
                ui.set_keyboard_focus_here();
            }
            TextField::new("changes-rename-name", Tip::new("Name", "What the change is called in the history"), "Name", w).show(ui, &mut open.name);
            if let Some(why) = &open.why {
                gap(ui);
                feedback::explain(ui, Level::Error, why, w);
            }
            gap(ui);
            let off = open.name.trim().is_empty().then_some("Give it a name");
            answer = menu::dialog_foot(ui, "changes-rename", "Rename", false, off);
            if answer == Some(true) {
                match app.change_rename(&open.change.package, &open.change.id, &open.name) {
                    Ok(change) => named = Some(change),
                    Err(why) => (open.why, answer) = (Some(why), None),
                }
            }
            if answer.is_some() {
                ui.close_current_popup();
            }
        }
        if answer.is_some() {
            *slot = None;
        }
        named
    }
}

fn gap(ui: &Ui) {
    let [x, y] = ui.cursor_screen_pos();
    end_at(ui, [x, y + space::EDGE]);
}
