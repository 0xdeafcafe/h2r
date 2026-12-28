//! Help > Keyboard shortcuts (Cmd+/): every key, found by its command, its
//! keys or where it works. The smallest whole [`Screen`], to copy from.

use crate::app::App;
use crate::app::shell::{LinkPage, Page};
use crate::app::shortcuts::{self, Context};
use crate::ui::interact;
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::{feedback, field, find, row, touch};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

/// One key and what it does.
struct Line {
    does: String,
    keys: String,
    place: Context,
}

pub(super) struct Shortcuts {
    lines: Vec<Line>,
    find: String,
    /// The place picked in the pane; every one when `None`.
    place: Option<Context>,
    picked: Option<usize>,
    /// The column sorted by, and whether from the top down.
    sorted: Option<(usize, bool)>,
}

// Keys handled by the focused kit control, outside the global bindings.
const WORLD_KEYS: &[(&str, &str)] = &[
    ("Return", "Paint · Choose a layer or material, toggle visibility or open the plant brush"),
    ("Control + drag", "Paint · Remove hand paint"),
    ("Option + click", "Paint · Pick the layer under the pointer"),
    ("Shift + click", "Inspect · Sample lights and transparent surfaces"),
    ("Arrows", "Inspect · Move the sample by one pixel"),
    ("Space / Return", "Inspect · Select an edge or open its neighbour"),
    ("Return", "Inspect · Choose the view, speed, step, pass or table, copy a value or check faces"),
    ("G / R", "Pose · Move or turn the selected bone"),
    ("X / Y / Z", "Pose · Constrain the handle to an axis"),
    ("P / M", "Pose · Pin a limb or mirror the selected bone"),
    ("H / F", "Pose · Hide the bones or frame the character"),
    ("L / Shift + L", "Pose · Next or previous light"),
    ("Command + S", "Pose · Name the working pose"),
    ("Return", "Pose · Apply the focused pose, edit the stage or save a picture"),
    ("Menu", "Pose · Copy or delete a saved pose"),
    ("Escape", "Pose · Dismiss the shelf preview"),
    ("Return", "Pose · Select, mirror or reset a hand, or edit a finger joint"),
    ("Enter", "Creature · Pause or restart the preview, or show the flight path"),
    ("F2", "Creature · Name the focused flock"),
    ("Command + D", "Creature · Duplicate the flock"),
    ("Delete", "Creature · Remove the focused rule, place or flock"),
    ("Space", "Forge · Toggle the focused game type"),
    ("Command + click", "Forge · Place another copy or extend a selection"),
    ("Menu", "Forge · Delete a placement or restore the original"),
    ("Enter", "Forge · Choose a piece, turn a placement or use the focused tool"),
    ("Return on a level camera", "Pick it in Cameras"),
    ("Space on Look through it", "Fly the camera or return to the outside view"),
    ("Arrows in the picture frame", "Nudge the crop, with Shift for a larger step"),
    ("Enter in the picture frame", "Set the level picture without the guides"),
    ("Return on Add bot or Remove", "Change seats in the current round"),
    ("Return on Reload level", "Apply outstanding edits by restarting a supported game"),
    ("Space on Spartan or Free cam", "Choose whose eyes show the running level"),
    ("Space on Keep level open", "Keep a ready game loaded after Stop"),
    ("Return on Sandbox and loadout", "Choose the setup for the next start"),
    ("Arrows on a gold end label", "Trim the start or end of the path"),
    ("Return on a path row", "Pick its recipe and take the Path tool"),
    ("Tab / Shift+Tab", "Volume: next or previous face over the picture"),
    ("Return", "Volume: open Sound or Fog from Used by"),
    ("Space", "Volume: toggle Faces, Isolate or Keep opposite"),
    ("Return", "Volume: choose a face, move it or open a linked event"),
    ("Return", "Squad: open the focused order, area or event"),
];

impl Default for Shortcuts {
    fn default() -> Self {
        let lines = shortcuts::cheat_sheet()
            .into_iter()
            .flat_map(|(place, lines)| lines.into_iter().map(move |(keys, does)| Line { does, keys: host_shell::words::keys(&keys), place }))
            .chain(WORLD_KEYS.iter().map(|&(keys, does)| Line { keys: keys.into(), does: does.into(), place: Context::Viewport }))
            .collect();
        Self { lines, find: String::new(), place: None, picked: None, sorted: None }
    }
}

impl Shortcuts {
    /// The lines in the picked place that fit what was typed, sorted.
    fn found(&self) -> Vec<usize> {
        let fits = |l: &Line| find::fits(&format!("{} {} {}", l.does, l.keys, l.place.title()), &self.find).is_some();
        let mut found: Vec<usize> = (0..self.lines.len())
            .filter(|n| self.place.is_none_or(|p| p == self.lines[*n].place) && fits(&self.lines[*n]))
            .collect();
        if let Some((column, down)) = self.sorted {
            let cell = |n: &usize| self.cells(*n)[column].to_lowercase();
            found.sort_by_key(cell);
            if !down {
                found.reverse();
            }
        }
        found
    }

    fn cells(&self, n: usize) -> [&str; 3] {
        let line = &self.lines[n];
        [&line.does, &line.keys, line.place.title()]
    }
}

impl Screen for Shortcuts {
    fn id(&self) -> &'static str {
        "shortcuts"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Shortcuts)
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("places", "Places", Icon::Filter, Place::Left).size(240.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let count = |place: Option<Context>| self.lines.iter().filter(|l| place.is_none_or(|p| p == l.place)).count();
        let places = std::iter::once(None).chain(Context::ALL.into_iter().map(Some));
        let mut picked = self.place;
        for place in places.filter(|p| count(*p) > 0) {
            let words = place.map_or("All", Context::title);
            let id = format!("place-{}", place.map_or("all", Context::id));
            let row = row::Row::new(&id, words).list().selected(place == self.place, cx.focused);
            if row.does("Shows the keys that work here").note(&count(place).to_string()).show(cx.ui).clicked {
                picked = place;
            }
        }
        self.place = picked;
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        if Tool::new("copy-shortcuts", Icon::Copy, "Copy the list", "Copies the keys shown, one a line").show(cx.ui) {
            let text: Vec<String> = self.found().into_iter().map(|n| self.cells(n).join("\t")).collect();
            interact::set_system_text(cx.ui, &text.join("\n"));
        }
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let [w, h] = cx.room;
        if cx.focused && interact::page_escape(ui) {
            cx.app.close_tool_page(LinkPage::Shortcuts);
        }
        let tip = Tip::new("Search", "Finds a key by its command, its keys or where it works");
        field::search(ui, "find-shortcut", tip, "Search shortcuts", &mut self.find, w);
        let columns = [("Command", 0.0), ("Keys", 160.0), ("Works in", 240.0)].map(|(title, width)| row::Column { title, width, right: false });
        if let Some(by) = row::table_head(ui, "shortcuts", &columns, self.sorted) {
            let down = self.sorted != Some((by, true));
            self.sorted = Some((by, down));
        }
        let found = self.found();
        let room = [w, (h - size::SEARCH - size::BAND).max(1.0)];
        if found.is_empty() {
            let hint = "Try the command's name, or its keys";
            if feedback::empty(ui, "no-shortcuts", Icon::Search, "No keys match", hint, Some(("Show all", "Empties the search and shows every place")), room) {
                self.find.clear();
                self.place = None;
            }
            return;
        }
        touch::scroll(ui, "##shortcut-rows", room, || {
            for n in &found {
                let on = row::table_row(ui, &format!("shortcut-{n}"), &columns, &self.cells(*n), self.picked == Some(*n), cx.focused, None);
                if on.clicked {
                    self.picked = Some(*n);
                }
            }
        });
    }

    fn status(&self, _app: &App) -> Status {
        let shown = self.found().len();
        let words = if shown == self.lines.len() { format!("{shown} shortcuts") } else { format!("{shown} of {} shortcuts", self.lines.len()) };
        Status {
            hint: "A place's keys work while it has the keyboard".into(),
            cells: vec![Cell { id: "count", words, does: "How many keys show", acts: false }],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};

    #[test]
    fn a_shortcut_is_found_by_its_command_its_keys_and_its_place() {
        let mut s = Shortcuts::default();
        let all = s.found().len();
        assert_eq!(all, s.lines.len());
        s.find = "bevel".into();
        let bevel = s.found();
        assert!(!bevel.is_empty() && bevel.iter().all(|n| s.lines[*n].does.to_lowercase().contains("bevel")));
        s.find.clear();
        s.place = Some(Context::MeshEdit);
        let edit = s.found();
        assert!(edit.len() < all && edit.iter().all(|n| s.lines[*n].place == Context::MeshEdit));
        s.sorted = Some((0, true));
        let down = s.found();
        s.sorted = Some((0, false));
        assert_eq!(s.found().into_iter().rev().collect::<Vec<_>>(), down);
    }

    #[test]
    fn a_place_pressed_in_the_pane_narrows_the_document() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1280.0, 800.0], 1.0).unwrap();
        let mut app = App::new();
        app.open_page("shortcuts").unwrap();
        for _ in 0..3 {
            h.frame(&mut app, 1.0 / 60.0).unwrap();
        }
        for part in ["pane-shortcuts-places>###place-all", "tools-shortcuts>##copy-shortcuts", "screen-shortcuts>##find-shortcut"] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        let edit = "pane-shortcuts-places>###place-mesh-edit";
        h.step(&mut app, &Step::Click(edit.into(), Button::Left)).unwrap();
        let lines = Shortcuts::default().lines;
        let rows: Vec<usize> = h.scene.items.iter().filter_map(|i| i.label.rsplit_once("###shortcut-")?.1.parse().ok()).collect();
        assert!(!rows.is_empty());
        assert!(rows.iter().all(|n| lines[*n].place == Context::MeshEdit), "{rows:?}");
    }
}
