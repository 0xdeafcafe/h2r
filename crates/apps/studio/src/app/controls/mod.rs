//! Package-owned edits shared by the window, browser and agent. Built-ins
//! occupy the first indices and never become editable package records.
pub mod capture;
pub mod glyphs;
mod pictures;
pub mod storage;

use super::App;
use content::controls::{self, BUTTONS, ButtonSet, CURSORS, CursorSet, Headset, SOURCES, Sets};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum View {
    #[default]
    Screen,
    Headset,
    Buttons,
}

struct Step {
    label: &'static str,
    sets: Sets,
    cursor: usize,
    button: usize,
    unit: usize,
    view: View,
    pressed: bool,
}

#[derive(Default)]
pub struct Desk {
    pub view: View,
    pub cursor: usize,
    pub button: usize,
    pub unit: usize,
    pub pressed: bool,
    pub both: bool,
    pub compare: bool,
    pub sets: Sets,
    pub revision: u64,
    pub hover: Option<usize>,
    pub over_picture: bool,
    pub listening: bool,
    pub(crate) tour_listen: bool,
    pub error: Option<String>,
    key: Option<String>,
    root: std::path::PathBuf,
    base: Headset,
    saved: Sets,
    undo: Vec<Step>,
    redo: Vec<Step>,
    held: bool,
    changed: bool,
}

impl Desk {
    pub fn dirty(&self) -> bool {
        self.changed
    }
    pub fn ready(&self) -> bool {
        self.key.is_some()
    }
    pub fn can_undo(&self, redo: bool) -> bool {
        self.steps(redo).next().is_some()
    }
    pub fn steps(&self, redo: bool) -> impl Iterator<Item = &str> {
        (if redo { &self.redo } else { &self.undo }).iter().rev().map(|s| s.label)
    }

    pub fn cursor_names(&self) -> Vec<String> {
        CURSORS.map(str::to_owned).into_iter().chain(self.sets.cursors.iter().map(|s| s.name.clone())).collect()
    }
    pub fn button_names(&self) -> Vec<String> {
        BUTTONS.map(str::to_owned).into_iter().chain(self.sets.buttons.iter().map(|s| s.name.clone())).collect()
    }
    pub fn cursor_at(&self, index: usize) -> &CursorSet {
        index.checked_sub(CURSORS.len()).and_then(|i| self.sets.cursors.get(i)).unwrap_or_else(|| {
            pictures::builtin(index == 1, self.sets.cursors.iter().any(|s| if index == 1 { s.elite } else { s.spartan }))
        })
    }
    pub fn cursor_set(&self) -> &CursorSet {
        self.cursor_at(self.cursor)
    }

    pub fn button_at(&self, index: usize) -> ButtonSet {
        if let Some(set) = index.checked_sub(BUTTONS.len()).and_then(|i| self.sets.buttons.get(i)) {
            return set.clone();
        }
        let stock = if index < BUTTONS.len() { index } else { 0 };
        ButtonSet {
            name: BUTTONS[stock].into(),
            device: String::new(),
            mapping: std::array::from_fn(|i| i as u8),
            pictures: Default::default(),
            copied: std::array::from_fn(|_| Some(SOURCES[stock].into())),
        }
    }
    pub fn button_set(&self) -> ButtonSet {
        self.button_at(self.button)
    }
    pub fn headset(&self) -> Headset {
        self.sets.headset.unwrap_or(self.base)
    }
    pub fn headset_defaults(&self) -> Headset {
        self.base
    }
    pub fn stock(&self) -> bool {
        if self.view == View::Buttons { self.button < BUTTONS.len() } else { self.cursor < CURSORS.len() }
    }

    fn check(&self, name: &str, except: Option<usize>) -> Result<(), String> {
        controls::check_name(name)?;
        let names = if self.view == View::Buttons { self.button_names() } else { self.cursor_names() };
        if names.iter().enumerate().any(|(i, n)| Some(i) != except && n.to_lowercase() == name.to_lowercase()) {
            return Err(format!("A set called {name} already exists. Choose another name."));
        }
        Ok(())
    }

    fn snapshot(&self, label: &'static str) -> Step {
        Step {
            label,
            sets: self.sets.clone(),
            cursor: self.cursor,
            button: self.button,
            unit: self.unit,
            view: self.view,
            pressed: self.pressed,
        }
    }

    pub fn settle(&mut self) {
        self.held = false;
    }

    fn before(&mut self, label: &'static str, held: bool) {
        if !(held && self.held && self.undo.last().is_some_and(|s| s.label == label)) {
            self.undo.push(self.snapshot(label));
            if self.undo.len() > 48 {
                self.undo.remove(0);
            }
        }
        self.held = held;
        self.redo.clear();
    }

    fn after(&mut self) {
        self.changed = self.sets != self.saved;
        self.error = None;
        self.revision = self.revision.wrapping_add(1);
    }
}

const COPY: &str = "Choose New set to make an editable copy first.";

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub fn controls_open(&mut self, view: View) -> Result<(), String> {
        let key = self.patch_package(None);
        let root = self.data_root();
        if self.controls.key.as_ref() != Some(&key) || self.controls.root != root {
            if self.controls.dirty() {
                return Err("Save the changes to the previous package or discard them before switching.".into());
            }
            let (key, sets) = storage::load(self)?;
            self.controls_cancel();
            self.controls = Desk {
                key: Some(key),
                root,
                saved: sets.clone(),
                sets,
                base: crate::controls_defaults(self),
                revision: self.controls.revision.wrapping_add(1),
                ..Default::default()
            };
        }
        if view != self.controls.view {
            self.controls_cancel();
            if view == View::Headset {
                self.controls.pressed = false;
            }
        }
        self.controls.view = view;
        Ok(())
    }

    pub fn controls_discard(&mut self) {
        self.controls_cancel();
        let d = &mut self.controls;
        if !d.dirty() {
            return;
        }
        d.before("Revert cursors and buttons", false);
        d.sets = d.saved.clone();
        d.cursor = 0;
        d.button = 0;
        d.after();
    }

    pub fn controls_save(&mut self) -> Result<(), String> {
        let key = self.controls.key.clone().ok_or("Open Cursors and buttons first.")?;
        if self.controls.root != self.data_root() {
            return Err("The data folder changed. Return to the original folder before saving these sets.".into());
        }
        let sets = self.controls.sets.clone();
        storage::save(self, &key, &sets)?;
        self.controls.saved = sets;
        self.controls.changed = false;
        self.controls.error = None;
        self.controls.settle();
        Ok(())
    }

    pub fn controls_new(&mut self, name: &str) -> Result<(), String> {
        self.controls_cancel();
        let d = &mut self.controls;
        d.check(name, None)?;
        d.before("New set", false);
        if d.view == View::Buttons {
            let mut s = d.button_set();
            s.name = name.into();
            s.device.clear();
            d.button = BUTTONS.len() + d.sets.buttons.len();
            d.sets.buttons.push(s);
        } else {
            let mut s = d.cursor_set().clone();
            s.name = name.into();
            s.spartan = false;
            s.elite = false;
            d.cursor = CURSORS.len() + d.sets.cursors.len();
            d.sets.cursors.push(s);
        }
        d.after();
        Ok(())
    }

    /// The initial inline name belongs to the copy's undo step. If Save
    /// already kept the proposed name, a later rename is its own edit.
    pub(crate) fn controls_finish_copy(&mut self, name: Option<&str>) -> Result<(), String> {
        let d = &mut self.controls;
        if !d.dirty() || d.stock() || d.undo.last().is_none_or(|s| s.label != "New set") {
            return Err("The copy changed. Choose Rename to give it a new name.".into());
        }
        let Some(name) = name else {
            self.controls_undo(false)?;
            self.controls.redo.clear();
            return Ok(());
        };
        if d.view == View::Buttons {
            d.check(name, Some(d.button))?;
            d.sets.buttons[d.button - BUTTONS.len()].name = name.into();
        } else {
            d.check(name, Some(d.cursor))?;
            d.sets.cursors[d.cursor - CURSORS.len()].name = name.into();
        }
        d.after();
        Ok(())
    }

    pub fn controls_delete(&mut self) -> Result<(), String> {
        if self.controls.stock() {
            return Err("The game's own sets cannot be deleted.".into());
        }
        self.controls_cancel();
        let d = &mut self.controls;
        d.before("Delete set", false);
        if d.view == View::Buttons {
            d.sets.buttons.remove(d.button - BUTTONS.len());
            d.button = 0;
        } else {
            d.sets.cursors.remove(d.cursor - CURSORS.len());
            d.cursor = 0;
        }
        d.after();
        Ok(())
    }

    pub fn controls_edit_cursor(&mut self, set: CursorSet) -> Result<(), String> {
        self.controls_drag(set, false)
    }

    pub fn controls_drag(&mut self, set: CursorSet, held: bool) -> Result<(), String> {
        let d = &mut self.controls;
        let i = d.cursor.checked_sub(CURSORS.len()).ok_or(COPY)?;
        d.check(&set.name, Some(d.cursor))?;
        if set.size == 0 || set.size > 32 || set.hot.iter().flatten().any(|v| *v > 127) {
            return Err("Use a size of 1 to 32 px and a hot spot inside the 128 px picture.".into());
        }
        if d.sets.cursors[i] == set {
            return Ok(());
        }
        d.before("Edit cursor", held);
        for other in &mut d.sets.cursors {
            if set.spartan {
                other.spartan = false;
            }
            if set.elite {
                other.elite = false;
            }
        }
        d.sets.cursors[i] = set;
        d.after();
        Ok(())
    }

    pub fn controls_edit_headset(&mut self, settings: Headset) -> Result<(), String> {
        self.controls_tune(settings, false)
    }

    pub fn controls_tune(&mut self, settings: Headset, held: bool) -> Result<(), String> {
        settings.validate()?;
        let d = &mut self.controls;
        if d.sets.headset != Some(settings) {
            d.before("Adjust headset", held);
            d.sets.headset = Some(settings);
            d.after();
        }
        Ok(())
    }

    pub fn controls_edit_button(&mut self, set: ButtonSet) -> Result<(), String> {
        let d = &mut self.controls;
        let i = d.button.checked_sub(BUTTONS.len()).ok_or(COPY)?;
        d.check(&set.name, Some(d.button))?;
        set.validate()?;
        if !set.device.is_empty() && d.sets.buttons.iter().enumerate().any(|(j, b)| j != i && b.device.eq_ignore_ascii_case(&set.device)) {
            return Err("That device already has a set. Clear its device name there first.".into());
        }
        if d.sets.buttons[i] == set {
            return Ok(());
        }
        d.before("Edit button set", false);
        d.sets.buttons[i] = set;
        d.after();
        Ok(())
    }

    pub fn controls_assign(&mut self, device: String, physical: u8) -> Result<(), String> {
        let mut set = self.controls.button_set();
        set.assign(self.controls.unit, physical)?;
        set.device = device.trim().into();
        self.controls_edit_button(set)
    }

    pub fn controls_copy(&mut self, from: usize) {
        if from >= BUTTONS.len() + self.controls.sets.buttons.len() {
            self.controls.error = Some("Choose a set to copy from.".into());
            return;
        }
        let source = self.controls.button_at(from);
        let mut dest = self.controls.button_set();
        let unit = self.controls.unit;
        dest.pictures[unit] = source.pictures[unit].clone();
        dest.copied[unit] = source.copied[unit].clone();
        self.controls.error = self.controls_edit_button(dest).err();
    }

    pub fn controls_clear(&mut self) {
        let mut set = self.controls.button_set();
        set.pictures[self.controls.unit] = None;
        set.copied[self.controls.unit] = None;
        self.controls.error = self.controls_edit_button(set).err();
    }

    pub fn controls_undo(&mut self, redo: bool) -> Result<(), String> {
        self.controls_cancel();
        let d = &mut self.controls;
        let step = (if redo { &mut d.redo } else { &mut d.undo }).pop().ok_or("There are no more edits in this direction.")?;
        let was = d.snapshot(step.label);
        (if redo { &mut d.undo } else { &mut d.redo }).push(was);
        d.view = step.view;
        d.pressed = step.pressed;
        d.unit = step.unit;
        d.cursor = step.cursor;
        d.button = step.button;
        d.sets = step.sets;
        d.settle();
        d.after();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::level_file::tests::Temp;

    #[test]
    fn one_drag_is_one_step_and_a_bad_bake_does_not_replace_the_saved_art() {
        let temp = Temp::with("controls-drag", &scenario_edit::fixture::fixture_at_end());
        let mut app = temp.open();
        app.controls_open(View::Screen).unwrap();
        app.controls.cursor = 1;
        app.controls_new("Violet").unwrap();
        let mut set = app.controls.cursor_set().clone();
        assert_eq!(set.rest, app.controls.cursor_at(1).rest);
        assert!(!set.elite && app.controls.cursor_at(1).elite);
        set.elite = true;
        set.size = 28;
        set.hot = [[9; 2]; 2];
        app.controls_edit_cursor(set.clone()).unwrap();
        assert!(!app.controls.cursor_at(1).elite);
        app.controls_save().unwrap();
        let mut moved = set.clone();
        for n in [12, 35, 127] {
            moved.hot = [[n; 2]; 2];
            app.controls_drag(moved.clone(), true).unwrap();
        }
        app.controls.settle();
        let why = app.controls_save().unwrap_err();
        assert!(why.contains("Across") && why.contains("Size"));
        assert_eq!(storage::load(&app).unwrap().1.cursors, [set.clone()]);
        app.controls_undo(false).unwrap();
        assert_eq!(app.controls.cursor_set(), &set);
        assert!(!app.controls.dirty());
        app.controls_undo(true).unwrap();
        assert_eq!(app.controls.cursor_set(), &moved);
        app.controls_delete().unwrap();
        assert!(app.controls.cursor_at(1).elite);
    }

    #[test]
    fn a_set_copied_from_another_device_has_no_binding_until_a_press() {
        let temp = Temp::with("controls-device", &scenario_edit::fixture::fixture_at_end());
        let mut app = temp.open();
        app.controls_open(View::Buttons).unwrap();
        app.controls.button = 2;
        app.controls_new("Arcade").unwrap();
        app.controls_assign("Red pad".into(), 1).unwrap();
        app.controls_new("Other").unwrap();
        let b = app.controls.button_set();
        assert!(b.device.is_empty());
        assert_eq!(&b.mapping[..2], &[1, 0]);
        assert!(app.controls_assign("red pad".into(), 2).is_err());
        assert_eq!(app.controls.button_set(), b);
        app.controls_assign("Blue pad".into(), 7).unwrap();
        assert_eq!(app.controls.button_set().mapping[7], 1);
        app.controls_undo(false).unwrap();
        assert_eq!(app.controls.button_set(), b);
    }
}
