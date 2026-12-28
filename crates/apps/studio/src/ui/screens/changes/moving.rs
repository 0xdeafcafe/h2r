//! The questions of the page: which package changes go to, and what a change
//! of the history is called. A tag's Save asks them too
//! (`ui::tags::receipt`).

use dear_imgui_rs::Ui;

use ::workspace::journal::{Change, Row as Did};

use super::parts::counted;
use crate::app::App;
use crate::app::changes_rows::RowKey;
use crate::app::package_journal::ChangeRef;
use crate::app::working_package::new_package;
use crate::ui::kit::dialog::Dialog;
use crate::ui::kit::tips::Tip;

const MOVE: &str = "Move to a package###changes-moving";
const RENAME: &str = "Name the change###changes-naming";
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
    focus: bool,
    /// The package picked; none for a new one.
    to: Option<String>,
    name: String,
    why: Option<String>,
}

impl Move {
    fn new(app: &App, from: &str, what: What) -> Self {
        let working = app.working_summary().id;
        let to = if working != from {
            Some(working)
        } else {
            app.package_summaries().iter().find(|s| s.id != from).map(|s| s.id.clone())
        };
        Self {
            from: from.to_owned(),
            what,
            focus: false,
            find: String::new(),
            to,
            name: String::new(),
            why: None,
        }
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
        let count = counted(open.count(), "change");
        let verb = if open.count() == 1 { "leaves" } else { "leave" };
        let lead = format!("*{count}* {verb} *{}* for the package you pick.", app.package_name(&open.from));
        let mut want = true;
        let mut moved = false;
        Dialog::new(MOVE).lead(&lead).show(ui, &mut want, |d| {
            d.body(|| {
                if d.search("changes-move-find", "Find a package", &mut open.find) {
                    open.why = None;
                }
                let needle = open.find.trim().to_lowercase();
                let rows = app.package_summaries();
                let rows = rows
                    .iter()
                    .filter(|s| s.id != open.from && s.name.to_lowercase().contains(&needle))
                    .map(|s| {
                        (
                            s.id.as_str(),
                            s.name.as_str(),
                            if s.changes == 0 { "Empty".to_owned() } else { counted(s.changes, "change") },
                        )
                    })
                    .collect::<Vec<_>>();
                let issue = open.why.clone().or_else(|| {
                    if open.name.trim().is_empty() { None } else { new_package(&open.name, &app.known_packages()).refusal() }
                });
                if crate::ui::package_dialogs::packages(
                    d, &rows, &mut open.to, &mut open.name, &mut open.focus, true, issue.as_deref(),
                ) {
                    open.why = None;
                }
                if open.to.is_some() && let Some(why) = &open.why {
                    d.error(why);
                }
            });
            let off = open.to.is_none().then(|| new_package(&open.name, &app.known_packages()).refusal()).flatten();
            match d.action("changes-move", "Move", false, off.as_deref()) {
                Some(true) => match open.go(app) {
                    Ok(()) => moved = true,
                    Err(why) => open.why = Some(why),
                },
                Some(false) => return true,
                None => {}
            }
            moved
        });
        if !want {
            *slot = None;
        }
        moved
    }
}

/// The question of what a change is called.
pub(in crate::ui) struct Rename {
    change: ChangeRef,
    name: String,
    why: Option<String>,
}

impl Rename {
    pub(in crate::ui) fn new(change: ChangeRef) -> Self {
        Self {
            name: change.name.clone(),
            change,
            why: None,
        }
    }

    /// The question, while there is one. The change, once it has its name.
    pub(in crate::ui) fn ask(slot: &mut Option<Self>, ui: &Ui, app: &mut App) -> Option<Change> {
        let open = slot.as_mut()?;
        let mut want = true;
        let mut named = None;
        Dialog::new(RENAME).lead("Rename this change in the package history.").show(ui, &mut want, |d| {
            d.body(|| {
                let tip = Tip::new("Name", "What the change is called in the history");
                if d.input("Name", "changes-rename-name", tip, "Name", &mut open.name, open.why.as_deref()) {
                    open.why = None;
                }
            });
            let off = open.name.trim().is_empty().then_some("Give it a name");
            match d.action("changes-rename", "Rename", false, off) {
                Some(true) => match app.change_rename(&open.change.package, &open.change.id, &open.name) {
                    Ok(change) => named = Some(change),
                    Err(why) => open.why = Some(why),
                },
                Some(false) => return true,
                None => {}
            }
            named.is_some()
        });
        if !want {
            *slot = None;
        }
        named
    }
}
