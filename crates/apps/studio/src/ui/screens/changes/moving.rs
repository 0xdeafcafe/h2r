//! The questions of the page: which package changes go to, and what a change
//! of the history is called. A tag's Save asks them too
//! (`ui::tags::receipt`).

use dear_imgui_rs::Ui;

use ::workspace::journal::{Change, Row as Did};

use super::parts::counted;
use crate::app::App;
use crate::app::changes_rows::RowKey;
use crate::app::package_journal::ChangeRef;
use crate::app::working_package::Picker;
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
    picker: Picker,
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
            picker: Picker { creating: to.is_none(), focus: to.is_none(), selected: to, ..Picker::default() },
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

    /// Preset the regular Move modal from a saved change in an isolated capture.
    #[cfg(feature = "native")]
    pub(in crate::ui) fn for_capture(app: &App, request: &crate::probe::pose::PackageMove) -> Result<Self, String> {
        let source = &request.from;
        let mut dialog = app.change_list(source)?.iter().find_map(|change| {
            Self::save(app, &ChangeRef::new(source, change)).ok()
        }).ok_or_else(|| format!("{source} has no saved changes that can be moved"))?;
        if let Some(to) = &request.to {
            if to == source || !app.package_summaries().iter().any(|package| &package.id == to) {
                return Err(format!("Choose a different local package for the move: {to}"));
            }
            dialog.picker = Picker { selected: Some(to.clone()), ..Picker::default() };
        }
        if let Some(name) = &request.new_name {
            dialog.picker = Picker { creating: true, focus: true, new_name: name.clone(), ..Picker::default() };
        }
        Ok(dialog)
    }

    pub(super) fn new_name(&mut self, name: Option<String>) {
        if let Some(name) = name {
            self.picker.selected = None;
            self.picker.creating = true;
            self.picker.focus = true;
            self.picker.new_name = name;
        }
    }

    fn count(&self) -> usize {
        match &self.what {
            What::Rows(rows) => rows.len(),
            What::Save { count, .. } => *count,
        }
    }

    /// Move them, into a package made for them when none was picked.
    fn go(&self, app: &mut App) -> Result<(), String> {
        let to = match &self.picker.selected {
            Some(to) => to.clone(),
            None => {
                let name = self.picker.new_name.trim();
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
        let (leave, go) = if open.count() == 1 { ("leaves", "goes") } else { ("leave", "go") };
        let lead = format!("*{count}* {leave} *{}* and {go} to the package you pick.", app.package_name(&open.from));
        let mut want = true;
        let mut moved = false;
        Dialog::new(MOVE).lead(&lead).show(ui, &mut want, |d| {
            d.body(|| crate::ui::package_dialogs::packages(d, app, &mut open.picker, Some(&open.from)));
            let off = open.picker.refusal(app);
            match d.action("changes-move", "Move", false, off.as_deref()) {
                Some(true) => match open.go(app) {
                    Ok(()) => moved = true,
                    Err(why) => open.picker.error = Some(why),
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

#[test]
fn move_to_package_layout_audit() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::theme::{self, Theme};
    use crate::ui::kit;
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let temp = crate::app::map_cards_tests::Temp::new("move-layout");
    for palette in [Theme::Dark, Theme::Light] {
        let _shot = theme::photograph(palette);
        for width in [1000.0, 1440.0] {
            let size = [width, 800.0];
            let Ok(mut h) = Headless::new(size, 1.0) else { return };
            let mut app = App::new();
            app.set_data_root(temp.0.join("data"));
            let mut slot = Some(Move::rows(&app, &app.working_summary().id, Vec::new()));
            for _ in 0..4 {
                h.draw(|ui| {
                    kit::begin_frame(ui);
                    ui.window("Move host").build(|| assert!(!Move::ask(&mut slot, ui, &mut app)));
                    kit::end_frame(ui);
                }).unwrap();
            }
            kit::audit::forms().assert_aligned();
            h.scene.find("##changes-move-find").unwrap();
            h.scene.find("##changes-move-name").unwrap();
            let issues: Vec<_> = crate::layout_check::check(&h.scene.items, &h.scene.windows, size)
                .into_iter().chain(crate::layout_check::check_items(&h.scene.items, &h.scene.windows))
                .filter(|f| f.window.contains("###changes-moving")).collect();
            assert!(issues.is_empty(), "{palette:?} {width}: {issues:?}");
        }
    }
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
