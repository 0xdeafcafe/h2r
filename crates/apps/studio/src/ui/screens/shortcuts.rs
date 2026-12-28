//! Help > Keyboard shortcuts. A press on a command records the next
//! chord. Until a clash is resolved, both original commands keep working.
use dear_imgui_rs::Ui;
use crate::app::App;
use crate::app::shell::{LinkPage, Page};
use crate::app::shortcuts::{self, Chord, Context, bindings::{self, Layout}};
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::keys::keyboard::{self, Light};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, feedback, field, find, row, touch, words};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

struct Line {
    does: String,
    keys: String,
    default: String,
    place: Context,
    original: Option<Chord>,
}

struct Clash {
    chord: Chord,
    others: Vec<usize>,
}

pub(super) struct Shortcuts {
    lines: Vec<Line>,
    layout: Layout,
    undo: Vec<Layout>,
    redo: Vec<Layout>,
    find: String,
    place: Option<Context>,
    picked: Option<usize>,
    editing: Option<usize>,
    clash: Option<Clash>,
    reveal: Option<usize>,
    sorted: Option<(usize, bool)>,
    modifiers: [bool; 3],
    problem: Option<&'static str>,
}

fn printed(chord: Chord) -> String {
    host_shell::words::keys(&chord.label())
}

// Keys handled by the focused kit control, outside the global bindings.
const WORLD_KEYS: &[(&str, &str)] = &[
    ("Cmd+A / Shift+Cmd+A", "Textures · Tick all matching pictures or none"),
    ("X", "Textures · Cycle Before, Now and Both"),
    ("Return / Esc", "Recolour · Keep or put back the changes"),
    ("Return", "Building · Choose a view, floor or fitting piece on the focused row"),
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
        let layout = bindings::current();
        let lines = shortcuts::defaults().into_iter().map(|r| Line {
            does: r.label,
            keys: String::new(),
            default: String::new(),
            place: r.context,
            original: Some(r.chord),
        }).chain(WORLD_KEYS.iter().map(|&(keys, does)| Line {
            keys: host_shell::words::keys(keys), does: does.into(), place: Context::Viewport,
            default: String::new(), original: None,
        })).collect();
        let mut page = Self {
            layout, lines, undo: Vec::new(), redo: Vec::new(), find: String::new(), place: None,
            picked: None, editing: None, clash: None, reveal: None, sorted: None, modifiers: [false; 3],
            problem: bindings::problem(),
        };
        page.refresh();
        page
    }
}

impl Shortcuts {
    fn refresh(&mut self) {
        for (i, line) in self.lines.iter_mut().enumerate() {
            let Some(original) = line.original else { continue };
            let key = self.layout.get(i).copied().unwrap_or(Some(original));
            line.keys = key.map(printed).unwrap_or_else(|| "Unassigned".into());
            line.default = if key == Some(original) { String::new() } else { printed(original) };
        }
    }

    fn key(&self, n: usize) -> Option<Chord> {
        self.layout.get(n).copied().unwrap_or(self.lines[n].original)
    }

    fn found(&self) -> Vec<usize> {
        let mut found = Vec::new();
        let places = self.place.map(Context::chain).unwrap_or_else(|| Context::ALL.to_vec());
        let mut taken = std::collections::HashSet::new();
        for place in places {
            let start = found.len();
            for (i, l) in self.lines.iter().enumerate().filter(|(_, l)| l.place == place) {
                if self.place.is_some() && self.key(i).is_some_and(|k| !taken.insert(k)) { continue }
                if !self.find.is_empty() && find::fits(&format!("{} {} {} {}", l.does, l.keys, l.default, place.title()), &self.find).is_none() {
                    continue;
                }
                found.push(i);
            }
            if let Some((column, down)) = self.sorted {
                found[start..].sort_by_key(|&n| self.cells(n)[column].to_lowercase());
                if !down { found[start..].reverse() }
            }
        }
        found
    }

    fn cells(&self, n: usize) -> [&str; 3] {
        let line = &self.lines[n];
        [&line.does, &line.keys, &line.default]
    }

    fn copy(&self, ui: &Ui) {
        let text: Vec<_> = self.found().into_iter().map(|n| {
            let l = &self.lines[n];
            [l.place.title(), &l.does, &l.keys].join("\t")
        }).collect();
        interact::set_system_text(ui, &text.join("\n"));
    }

    fn cancel(&mut self) {
        self.editing = None;
        self.clash = None;
        self.modifiers = [false; 3];
    }

    fn start(&mut self, n: usize) {
        self.cancel();
        self.picked = Some(n);
        if bindings::editable(n) {
            self.editing = Some(n);
        }
    }

    fn write(&mut self, layout: Layout) -> bool {
        self.cancel();
        match bindings::save(&layout) {
            Ok(()) => {
                self.problem = None;
                self.layout = layout;
                self.refresh();
                true
            }
            Err(why) => {
                self.problem = Some(why);
                false
            }
        }
    }

    fn change(&mut self, layout: Layout) {
        let before = self.layout.clone();
        if self.write(layout) && self.layout != before {
            self.undo.push(before);
            self.redo.clear();
        }
    }

    fn history(&mut self, redo: bool) {
        let from = if redo { &self.redo } else { &self.undo };
        if let Some(keys) = from.last().cloned() {
            let before = self.layout.clone();
            if self.write(keys) {
                let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
                from.pop();
                to.push(before);
            }
        }
    }

    fn offer(&mut self, n: usize, chord: Chord) {
        if chord.key == "Escape" || Some(chord) == self.key(n) {
            self.cancel();
            return;
        }
        if chord.key == "Tab" { return }
        if !bindings::editable(n) && self.lines[n].original != Some(chord) { return }
        let others = bindings::conflicts(&self.layout, n, chord);
        if !others.is_empty() {
            self.editing = Some(n);
            self.clash = Some(Clash { chord, others });
            self.reveal = Some(n);
        } else {
            let mut keys = self.layout.clone();
            keys[n] = Some(chord);
            self.change(keys);
        }
    }

    fn take(&mut self) {
        let (Some(n), Some(clash)) = (self.editing, self.clash.as_ref()) else { return };
        if !clash.others.iter().copied().all(bindings::removable) { return }
        let mut keys = self.layout.clone();
        for &other in &clash.others { keys[other] = None }
        keys[n] = Some(clash.chord);
        self.change(keys);
    }

    fn keyboard(&mut self, ui: &Ui, room: [f32; 2]) {
        let here = self.place.or_else(|| self.picked.map(|i| self.lines[i].place)).unwrap_or_else(interact::previous_tool);
        let mut mods = interact::held(ui, "");
        mods.shift |= self.modifiers[0];
        mods.cmd |= self.modifiers[1];
        mods.alt |= self.modifiers[2];
        let chord = |key| Chord { key, ctrl: key == "Tab" && mods.cmd, cmd: key != "Tab" && mods.cmd, ..mods };
        let mut live = std::collections::HashMap::new();
        for place in here.chain() {
            for (i, l) in self.lines.iter().enumerate().filter(|(_, l)| l.place == place) {
                if let Some(c) = self.key(i) && c == chord(c.key) {
                    live.entry(c.key).or_insert((i, l.does.as_str()));
                }
            }
        }
        let picked = keyboard::show(ui, room, |name| {
            let modifier = match name {
                "Shift" => Some(mods.shift),
                "Alt" => Some(mods.alt),
                "Cmd" | "Ctrl" => Some(mods.cmd),
                _ => None,
            };
            if let Some(on) = modifier {
                return (if on { Light::Picked } else { Light::Off }, "Hold or click to see these combinations");
            }
            if self.clash.as_ref().is_some_and(|clash| clash.chord.key == name) {
                return (Light::Clash, "Clash");
            }
            if let Some(&(i, words)) = live.get(name) {
                (if self.picked == Some(i) { Light::Picked } else { Light::On }, words)
            } else {
                (Light::Off, "No command on this key here")
            }
        });
        if let Some(name) = picked {
            match name {
                "Shift" => self.modifiers[0] ^= true,
                "Cmd" | "Ctrl" => self.modifiers[1] ^= true,
                "Alt" => self.modifiers[2] ^= true,
                _ => {
                    if let Some(n) = self.editing {
                        self.offer(n, chord(name));
                    } else if let Some(&(n, _)) = live.get(name) {
                        self.find.clear();
                        self.picked = Some(n);
                        self.reveal = Some(n);
                    }
                }
            }
        }
    }

    fn edit_row(&mut self, ui: &Ui, n: usize, w: f32) {
        let line = &self.lines[n];
        let name = line.does.split([':', ',']).next().unwrap_or(&line.does);
        let mut take = false;
        let mut cancel = false;
        bar::action_group(ui, |bar| {
            let width = (w * 0.32).min(300.0);
            bar.item(width, |ui| row::Row::new("recording", name).list().selected(true, true).note(&line.keys).show_width(ui, width));
            if let Some(clash) = &self.clash {
                let key = printed(clash.chord);
                bar.item(76.0, |ui| words::warning(ui, &key));
                let other = &self.lines[clash.others[0]].does;
                let who = if clash.others.len() == 1 { other.clone() } else { format!("{} commands", clash.others.len()) };
                let blocked = !clash.others.iter().copied().all(bindings::removable);
                if blocked {
                    let why = format!("Already used by {who}. Pick another key.");
                    bar.item(w * 0.35, |ui| row::Row::new("reserved", &why).does(&why).show_width(ui, w * 0.35));
                } else {
                    let who = who.split_once(':').map_or(who.as_str(), |(name, _)| name);
                    let label = format!("Take it from {who}");
                    take = bar.show(Button::new("take-key", &label, "Leaves the other command without this key"));
                }
            } else {
                bar.item(120.0, |ui| words::muted(ui, "Press a new key"));
            }
            cancel = bar.show(Button::new("cancel-key", "Cancel", "Keeps the current keys"));
        });
        if take { self.take() }
        if cancel { self.cancel() }
    }

    fn record(&mut self, ui: &Ui, n: usize) {
        if let Some(chord) = interact::recorded(ui) {
            if self.clash.is_some() && chord.key == "Enter" {
                self.take();
            } else {
                self.offer(n, chord);
            }
        }
    }
}

impl Screen for Shortcuts {
    fn id(&self) -> &'static str { "shortcuts" }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Shortcuts)
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("places", "Where they work", Icon::Filter, Place::Left).size(220.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let places = std::iter::once(None).chain(Context::ALL.into_iter().map(Some));
        for place in places {
            if place.is_some_and(|p| !self.lines.iter().any(|l| p == l.place)) { continue }
            let title = place.map_or("All", Context::title);
            let id = format!("place-{}", place.map_or("all", Context::id));
            let row = row::Row::new(&id, title).list().selected(place == self.place, cx.focused);
            if row.does("Shows the keys here and the commands they inherit").show(cx.ui).clicked {
                self.place = place;
                self.cancel();
                self.picked = None;
                self.reveal = self.found().first().copied();
            }
        }
    }

    fn bars(&self, _app: &App) -> Bars { Bars { tools: true, strip: false } }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        bar::action_group(ui, |bar| {
            bar.item(size::TOOL, |ui| {
                if Tool::new("copy-shortcuts", Icon::Copy, "Copy list", "Copies the visible commands and keys").show(ui) {
                    self.copy(ui);
                }
            });
            bar.item(size::TOOL, |ui| {
                if Tool::new("undo-key", Icon::Undo, "Undo", "Puts the previous shortcuts back")
                    .off(self.undo.is_empty().then_some("No shortcut changes to undo")).show(ui) {
                    self.history(false);
                }
            });
            bar.item(size::TOOL, |ui| {
                if Tool::new("redo-key", Icon::Redo, "Redo", "Repeats the last shortcut change")
                    .off(self.redo.is_empty().then_some("No shortcut changes to redo")).show(ui) {
                    self.history(true);
                }
            });
            if bar.show(Button::new("reset-keys", "Reset all", "Restores all the standard shortcuts")
                .off((self.problem.is_none() && self.layout == bindings::defaults()).then_some("All keys are at their defaults"))) {
                self.change(bindings::defaults());
            }
        });
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let [w, h] = cx.room;
        if let Some((n, candidate)) = cx.app.interact.show_shortcut.take() {
            self.find.clear();
            self.cancel();
            self.picked = Some(n);
            self.reveal = Some(n);
            self.place = Some(self.lines[n].place);
            if let Some(chord) = candidate {
                let others = bindings::conflicts(&self.layout, n, chord);
                if !others.is_empty() {
                    self.editing = Some(n);
                    self.clash = Some(Clash { chord, others });
                }
            }
        }
        if cx.focused && self.editing.is_none() && !interact::text_active(ui) {
            for c in interact::pressed(ui) {
                if c.cmd && !c.alt && matches!(c.key, "Z" | "Y") {
                    self.history(c.shift || c.key == "Y");
                }
            }
        }
        if let Some(n) = self.editing {
            self.record(ui, n);
        } else if cx.focused && interact::page_escape(ui) {
            cx.app.close_tool_page(LinkPage::Shortcuts);
        }
        let tip = Tip::new("Search", "Finds a command, a key or a place");
        if field::search(ui, "find-shortcut", tip, "Search shortcuts", &mut self.find, w) {
            self.cancel();
            self.picked = None;
        }
        let mut height = h - size::SEARCH - size::BAND;
        if let Some(message) = self.problem {
            feedback::message(ui, feedback::Level::Error, message, w);
            height -= size::row();
        }
        let keys = keyboard::height(height);
        if height > keys + size::row() * 3.0 && w >= 420.0 {
            self.keyboard(ui, [w, keys]);
            height -= keys;
        }
        let columns = [("Command", 0.0), ("Keys", (w * 0.23).min(160.0)), ("Default", (w * 0.2).min(144.0))]
            .map(|(title, width)| row::Column { title, width, right: false });
        let changed = self.lines.iter().any(|l| !l.default.is_empty());
        let columns = if changed { &columns[..] } else { &columns[..2] };
        if let Some(by) = row::table_head(ui, "shortcuts", columns, self.sorted) {
            row::sort_by(&mut self.sorted, by);
        }
        let found = self.found();
        let room = [w, height.max(1.0)];
        if found.is_empty() {
            if feedback::empty(ui, "no-shortcuts", Icon::Search, "No keys match", "Try the command or its keys",
                Some(("Show all", "Empties the search and shows every place")), room) {
                self.find.clear();
                self.place = None;
            }
            return;
        }
        touch::scroll(ui, "##shortcut-rows", room, || {
            let mut group = None;
            for n in found {
                let place = self.lines[n].place;
                if group != Some(place) {
                    row::group(ui, place.title());
                    group = Some(place);
                }
                if self.editing == Some(n) {
                    self.edit_row(ui, n, w);
                    if self.reveal == Some(n) {
                        ui.set_scroll_here_y(0.5);
                        self.reveal = None;
                    }
                    continue;
                }
                let on = row::table_row(ui, &format!("shortcut-{n}"), columns, &self.cells(n)[..columns.len()], self.picked == Some(n), cx.focused, None);
                if self.reveal == Some(n) {
                    ui.set_scroll_here_y(0.5);
                    self.reveal = None;
                }
                if on.clicked { self.start(n) }
                if let Some(_menu) = menu::context(ui, &format!("shortcut-menu-{n}"), &on) {
                    let fixed = (!bindings::editable(n)).then_some("This control reads its own keys");
                    if MenuRow::new("change-key", "Change").does("Records a new key").off(fixed).show(ui) { self.start(n) }
                    let unchanged = self.lines[n].default.is_empty().then_some("Already at its default");
                    if MenuRow::new("restore-key", "Reset").does("Restores this command’s original key").off(unchanged).show(ui) {
                        if let Some(original) = self.lines[n].original { self.offer(n, original) }
                    }
                    if MenuRow::new("copy-keys", "Copy list").does("Copies the visible commands and keys").show(ui) { self.copy(ui) }
                }
            }
        });
        if self.editing.is_some() && !interact::text_active(ui) && !interact::recording() { interact::arm(ui) }
    }

    fn status(&self, _app: &App) -> Status {
        let hint = if self.clash.is_some() {
            "Pick another key or take this one. Escape cancels."
        } else if self.editing.is_some() {
            "Press a key or click one above. Escape keeps the current key."
        } else if self.picked.is_some_and(|i| !bindings::editable(i)) {
            "This control reads its own keys."
        } else {
            "Choose a command to change its key. Hold a modifier to see more keys."
        };
        let shown = self.found().len();
        Status {
            hint: hint.into(),
            cells: vec![Cell { id: "count", words: format!("{shown} shortcuts"), does: "How many commands show", acts: false }],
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
        assert!(edit.len() < all && edit.iter().all(|n| Context::MeshEdit.within(s.lines[*n].place)));
        s.sorted = Some((0, true));
        let down = s.found();
        s.sorted = Some((0, false));
        let by_place = |v: Vec<usize>| v.into_iter().filter(|n| s.lines[*n].place == Context::MeshEdit).collect::<Vec<_>>();
        assert_eq!(by_place(s.found()).into_iter().rev().collect::<Vec<_>>(), by_place(down));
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
        assert!(rows.iter().all(|n| Context::MeshEdit.within(lines[*n].place)), "{rows:?}");
    }

    #[test]
    fn move_takes_f5_only_when_the_inline_button_is_pressed() {
        use crate::app::world_tool::WorldTool;
        use dear_imgui_rs::Key;
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        let mut app = App::new();
        app.open_page("shortcuts").unwrap();
        h.frames(&mut app, 3).unwrap();
        let click = |id: &str| Step::Click(id.into(), Button::Left);
        h.step(&mut app, &click("###place-scene")).unwrap();
        let mv = shortcuts::TABLE.iter().position(|r| r.context == Context::Scene && r.chord.key == "G").unwrap();
        let target = format!("###shortcut-{mv}");
        h.step(&mut app, &click(&target)).unwrap();
        h.step(&mut app, &Step::Key(Key::F5, 1)).unwrap();
        assert_eq!(WorldTool::Move.key().as_deref(), Some("G"));
        assert_eq!(shortcuts::panel_text("Play"), "F5");
        assert!(h.scene.find("Take it from Play").is_ok());
        h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
        assert!(h.scene.find("###take-key").is_err());
        assert_eq!(WorldTool::Move.key().as_deref(), Some("G"));
        h.step(&mut app, &click(&target)).unwrap();
        h.step(&mut app, &Step::Key(Key::F5, 1)).unwrap();
        h.step(&mut app, &click("###take-key")).unwrap();
        assert_eq!(WorldTool::Move.key().as_deref(), Some("F5"));
        assert_eq!(shortcuts::panel_text("Play"), "");
        assert_eq!(shortcuts::resolve(Context::Viewport, WorldTool::Move.chord().unwrap()),
            Some(shortcuts::Command::Take(WorldTool::Move)));
        assert!(h.scene.find("###take-key").is_err());
        h.step(&mut app, &Step::Key(Key::F5, 1)).unwrap();
        assert!(!app.status().is_some_and(|s| s.text().contains("open a scenario")));
        h.step(&mut app, &click("##undo-key")).unwrap();
        assert_eq!(WorldTool::Move.key().as_deref(), Some("G"));
        assert_eq!(shortcuts::panel_text("Play"), "F5");
        h.step(&mut app, &click("##redo-key")).unwrap();
        assert_eq!(WorldTool::Move.key().as_deref(), Some("F5"));
        h.step(&mut app, &click("###reset-keys")).unwrap();
        assert_eq!(bindings::current(), bindings::defaults());
    }
}
