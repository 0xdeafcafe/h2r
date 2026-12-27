//! **Levels it is for**: which levels take one saved change. The scopes
//! each say how many levels hold the tag there, and why one is left out; a
//! level can be ticked on its own from a list with a search.

use std::collections::BTreeSet;

use content::package::{MapScope, Maps};
use dear_imgui_rs::{ListClipper, Ui};

use crate::app::App;
use crate::app::frame::plural;
use crate::app::patch_store::PickerRow;
use crate::ui::controls;
use crate::ui::kit::button::{Button, Tone, check, radio};
use crate::ui::kit::feedback;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll, tight};
use ::workspace::patches::{Outcome, Patch, Resolution};

const DIALOG: &str = "Levels it is for###tag-levels";
/// The key of the levels ticked one by one.
const TICKED: &str = "choose";
/// What stands under the list: the links, and the foot.
const UNDER: f32 = size::FORM_ROW + 2.0 * space::WORD + size::DIALOG_BUTTON[1];

/// A level that has the tag: its map, its name, and why it would keep its
/// own value.
#[derive(Clone, Debug, PartialEq)]
struct Level {
    map: String,
    name: String,
    why: Option<String>,
}

/// The change asked about, and what is picked.
pub(super) struct Levels {
    package: String,
    patch: Patch,
    /// The field, as its row says it.
    words: String,
    rows: Vec<PickerRow>,
    levels: Vec<Level>,
    on: Option<String>,
    ticked: BTreeSet<String>,
    find: String,
}

/// Whether both are for the same levels, in whatever order.
fn same(a: &Maps, b: &Maps) -> bool {
    match (a, b) {
        (Maps::Names(a), Maps::Names(b)) => a.len() == b.len() && a.iter().all(|m| b.iter().any(|n| n.eq_ignore_ascii_case(m))),
        (a, b) => a == b,
    }
}

/// The key of the row that says what `maps` does, of `rows`.
fn row_of(rows: &[PickerRow], maps: &Maps) -> Option<String> {
    let named = || matches!(maps, Maps::Names(_)).then(|| TICKED.to_owned());
    rows.iter().find(|r| same(&r.maps, maps)).map(|r| r.key.clone()).or_else(named)
}

/// The levels of `every` that have the tag, by name.
fn levels(every: &Resolution, name: impl Fn(&str) -> String) -> Vec<Level> {
    fn level<'a>((map, outcome): (&'a String, &'a Outcome)) -> Option<(&'a String, Option<String>)> {
        match outcome {
            Outcome::Applies => Some((map, None)),
            Outcome::Skipped(why) => Some((map, Some(why.clone()))),
            Outcome::Lacks => None,
        }
    }
    let mut out: Vec<Level> = every.maps.iter().filter_map(level).map(|(map, why)| Level { map: map.clone(), name: name(map), why }).collect();
    out.sort_by(|a, b| (a.name.to_lowercase(), &a.map).cmp(&(b.name.to_lowercase(), &b.map)));
    out
}

/// How many levels take a change: `12 levels`, `10 of 12 levels`.
fn count(r: &Resolution) -> String {
    match (r.applying().len(), r.total()) {
        (_, 0) => "no level".to_owned(),
        (n, all) if n == all => plural(n, "level", "levels"),
        (n, all) => format!("{n} of {}", plural(all, "level", "levels")),
    }
}

impl Levels {
    /// The levels of the patch `id` of `package`, which holds the change
    /// `words`.
    pub(super) fn of(app: &mut App, package: &str, id: &str, words: &str) -> Result<Self, String> {
        let patch = app.patches_read(package)?.into_iter().find(|p| p.id == id).ok_or("The package holds it no more")?;
        let rows = app.picker_rows(&patch, None)?;
        let name = |map: &str| app.name_of_map(map);
        let every = rows.iter().find(|r| r.maps == Maps::Scope(MapScope::All)).ok_or("No level can be listed")?;
        let levels = levels(&every.resolution, name);
        let on = row_of(&rows, &patch.maps);
        // What it is for now is what the ticks start from.
        let ticked = match &patch.maps {
            Maps::Names(names) => names.iter().cloned().collect(),
            maps => rows.iter().find(|r| r.maps == *maps).map(|r| r.resolution.applying().into_iter().collect()).unwrap_or_default(),
        };
        Ok(Self { package: package.to_owned(), words: words.to_owned(), rows, levels, on, ticked, find: String::new(), patch })
    }

    /// The levels picked, unless there are none.
    fn picked(&self) -> Option<Maps> {
        match self.on.as_deref()? {
            TICKED if self.ticked.is_empty() => None,
            TICKED => Some(Maps::Names(self.ticked.iter().cloned().collect())),
            key => self.rows.iter().find(|r| r.key == key).map(|r| r.maps.clone()),
        }
    }

    /// The scopes, one under another.
    fn scopes(&mut self, ui: &Ui, app: &App) {
        let mut picked = None;
        for row in &self.rows {
            let words = match (row.key.as_str(), &row.maps) {
                ("level", Maps::Names(names)) => {
                    let map = names.first().map_or("", String::as_str);
                    format!("Only {}", app.name_of_map(map))
                }
                ("all", _) => "Every level that has the tag".to_owned(),
                ("multiplayer", _) => "Every multiplayer level".to_owned(),
                ("campaign", _) => "Every campaign level".to_owned(),
                _ => row.label.clone(),
            };
            let words = format!("{words}, {}", count(&row.resolution));
            let summary = row.resolution.summary();
            let tip = Tip::new(&words, "The change is for these levels, and new ones of the kind").note(&summary);
            if radio(ui, &format!("tag-levels-{}", row.key), &tip, self.on.as_ref() == Some(&row.key), false, None) {
                picked = Some(row.key.clone());
            }
        }
        let words = format!("The levels ticked, {}", self.ticked.len());
        let tip = Tip::new(&words, "The change is for these levels alone");
        if radio(ui, "tag-levels-choose", &tip, self.on.as_deref() == Some(TICKED), false, None) {
            picked = Some(TICKED.to_owned());
        }
        if let Some(key) = picked {
            // The ticks start from what was picked before.
            if key == TICKED && self.ticked.is_empty() {
                let was = self.rows.iter().find(|r| self.on.as_ref() == Some(&r.key));
                self.ticked = was.map(|r| r.resolution.applying().into_iter().collect()).unwrap_or_default();
            }
            self.on = Some(key);
        }
    }

    /// The levels that have the tag, each with a tick, in `room`.
    fn list(&mut self, ui: &Ui, room: [f32; 2]) {
        let typed = self.find.to_lowercase();
        let shown: Vec<&Level> = self.levels.iter().filter(|l| l.name.to_lowercase().contains(&typed) || l.map.to_lowercase().contains(&typed)).collect();
        if shown.is_empty() {
            let words = if self.levels.is_empty() { "No level has the tag" } else { "No level has that name" };
            feedback::empty(ui, "tag-levels-none", Icon::Level, words, "", None, room);
            return;
        }
        let mut flipped = None;
        scroll(ui, "##tag-levels-list", room, || {
            for i in ListClipper::new(shown.len()).items_height(size::BUTTON).begin(ui).iter() {
                let l = shown[i];
                let mut on = self.ticked.contains(&l.map);
                let why = l.why.as_ref().map(|why| format!("It keeps its own value: {why}"));
                let tip = Tip::new(&l.name, "Whether the change is for this level").note(why.as_deref().unwrap_or(&l.map));
                if tight(ui, || check(ui, &format!("tag-level-{}", l.map), &tip, &mut on, false, None)) {
                    flipped = Some((l.map.clone(), on));
                }
            }
        });
        if let Some((map, on)) = flipped {
            if on { self.ticked.insert(map) } else { self.ticked.remove(&map) };
            // A tick is the choice of the ticked ones.
            self.on = Some(TICKED.to_owned());
        }
    }
}

/// Draw the dialog of `ask`, and give the levels picked to the package.
pub(super) fn draw(ui: &Ui, app: &mut App, ask: &mut Option<Levels>) {
    let Some(mut st) = ask.take() else { return };
    let mut want = true;
    crate::ui::kit::dialog::dialog(ui, DIALOG, &mut want, [440.0, 460.0], [560.0, 640.0], || {
        let [w, _] = ui.content_region_avail();
        feedback::message(ui, feedback::Level::Info, &format!("{} in {}", st.words, st.package), w);
        // The page has one map open, and reads no other's list of tags.
        #[cfg(not(feature = "native"))]
        feedback::message(ui, feedback::Level::Info, "The counts are of the open level: the browser reads no other's tags", w);
        st.scopes(ui, app);
        let [x, y] = ui.cursor_screen_pos();
        end_at(ui, [x, y + space::ICON]);
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        let tip = Tip::new("Find a level", "Lists only the levels with these words in their name");
        search(ui, "tag-levels-find", tip, "Find a level", &mut st.find, w);
        let room = [w, (ui.content_region_avail()[1] - UNDER).max(size::ROW)];
        st.list(ui, room);
        let clear = Button::new("tag-levels-clear", "Tick none", "Takes every tick away").tone(Tone::Link);
        if clear.off(st.ticked.is_empty().then_some("None are ticked")).show(ui) {
            st.ticked.clear();
        }
        let picked = st.picked();
        let off = match &picked {
            None => Some("Pick which levels first"),
            Some(maps) if same(maps, &st.patch.maps) => Some("It is for these levels already"),
            Some(_) => None,
        };
        let foot = menu::dialog_foot(ui, "tag-levels", "Use these levels", false, off);
        if let Some(maps) = picked.filter(|_| foot == Some(true))
            && let Err(why) = app.patches_edit(&st.package, |list| ::workspace::patches::rescope(list, &st.patch.id, maps))
        {
            app.error(why);
        }
        foot.is_some()
    });
    *ask = want.then_some(st);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolution(maps: &[(&str, Outcome)]) -> Resolution {
        Resolution { maps: maps.iter().map(|(m, o)| ((*m).to_owned(), o.clone())).collect(), variants: 1 }
    }

    fn row(key: &str, maps: Maps) -> PickerRow {
        PickerRow { key: key.to_owned(), label: key.to_owned(), maps, resolution: resolution(&[]) }
    }

    #[test]
    fn a_patch_is_on_the_row_that_says_its_levels() {
        let rows = [row("level", Maps::Names(vec!["lockout".into()])), row("all", Maps::Scope(MapScope::All))];
        let on = |maps: Maps| row_of(&rows, &maps);
        assert_eq!(on(Maps::Names(vec!["Lockout".into()])).as_deref(), Some("level"));
        assert_eq!(on(Maps::Scope(MapScope::All)).as_deref(), Some("all"));
        assert_eq!(on(Maps::Names(vec!["lockout".into(), "midship".into()])).as_deref(), Some(TICKED));
        assert_eq!(on(Maps::Scope(MapScope::Shared)), None, "a scope that has no row");
        let two = |a: &str, b: &str| Maps::Names(vec![a.into(), b.into()]);
        assert!(same(&two("a", "b"), &two("b", "A")) && !same(&two("a", "b"), &two("a", "c")));
    }

    #[test]
    fn the_levels_that_have_the_tag_are_listed_by_name() {
        let r = resolution(&[("b", Outcome::Applies), ("a", Outcome::Skipped("was 6.0".into())), ("c", Outcome::Lacks)]);
        let named = levels(&r, |m| if m == "a" { "Zanzibar".to_owned() } else { "ascension".to_owned() });
        assert_eq!(named.iter().map(|l| (l.map.as_str(), l.why.is_some())).collect::<Vec<_>>(), [("b", false), ("a", true)]);
        assert_eq!(count(&r), "1 of 2 levels");
        assert_eq!(count(&resolution(&[("b", Outcome::Applies)])), "1 level");
        assert_eq!(count(&resolution(&[("c", Outcome::Lacks)])), "no level");
    }
}
