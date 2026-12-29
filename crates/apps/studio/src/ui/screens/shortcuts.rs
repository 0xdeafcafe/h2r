//! Help > Keyboard shortcuts. A press on a command records the next
//! chord. Until a clash is resolved, both original commands keep working.
use std::collections::HashSet;

mod words;

use dear_imgui_rs::{ListClipper, Ui};
use crate::app::App;
use crate::app::shell::{LinkPage, Page};
use crate::app::shortcuts::{self, Chord, Context, bindings::{self, Layout}};
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::keys::keyboard::{self, Light};
use crate::ui::kit::layout::{self, Area, Column, Dock, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::row::{self, TableRow};
use crate::ui::kit::{bar, feedback, field, find};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

struct Line {
    does: String,
    words: words::Words,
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
    tool: Option<LevelKeys>,
    open_places: HashSet<&'static str>,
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

const MODIFIER_HINT: &str = "Hold Shift, Control, Option or Command to see the other keys.";

const BINDING_COLS: [Len; 4] = [
    Len::Part { share: 0.28, least: 0.0, most: f32::MAX },
    Len::Part { share: 0.14, least: 0.0, most: f32::MAX },
    Len::Part { share: 0.14, least: 0.0, most: f32::MAX },
    Len::REST,
];

fn binding_columns(width: f32) -> [row::Column<'static>; 4] {
    let widths = layout::solve(&BINDING_COLS, width, 0.0);
    let titles = ["Command", "Keys", "Default", "What it does"];
    std::array::from_fn(|n| row::Column { title: titles[n], width: widths[n].1, right: false })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LevelKeys {
    Ground,
    Paint,
    Building,
}

impl LevelKeys {
    const fn title(self) -> &'static str {
        match self {
            Self::Ground => "Ground",
            Self::Paint => "Paint",
            Self::Building => "Building",
        }
    }

    /// These tools share the level's binding scopes. Their rows are a view
    /// of the existing shortcuts, including their focused controls.
    fn includes(self, line: &Line) -> bool {
        if line.place == Context::Global {
            return true;
        }
        let subject = line.does.split_once([':', '·']).map_or(line.does.as_str(), |(name, _)| name.trim_end());
        subject == self.title()
            || (self == Self::Ground && line.does == "Build AI ground")
            || (matches!(self, Self::Ground | Self::Paint) && matches!(line.does.as_str(),
                "A smaller brush" | "A larger brush" | "A weaker brush" | "A stronger brush"))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlaceChoice {
    All,
    Context(Context),
    Tool(LevelKeys),
}

/// A place in the navigation tree. Its visual parent does not change the
/// binding scope or the inheritance used by the command table.
struct PlaceRow {
    id: &'static str,
    title: &'static str,
    icon: Icon,
    choice: Option<PlaceChoice>,
    children: &'static [PlaceRow],
}

impl PlaceRow {
    const fn place(context: Context, icon: Icon) -> Self {
        Self { id: context.id(), title: context.title(), icon, choice: Some(PlaceChoice::Context(context)), children: &[] }
    }

    const fn group(id: &'static str, title: &'static str, icon: Icon, children: &'static [PlaceRow]) -> Self {
        Self { id, title, icon, choice: None, children }
    }

    const fn tool(id: &'static str, tool: LevelKeys, icon: Icon) -> Self {
        Self { id, title: tool.title(), icon, choice: Some(PlaceChoice::Tool(tool)), children: &[] }
    }

    const fn title(mut self, title: &'static str) -> Self {
        self.title = title;
        self
    }

    const fn children(mut self, children: &'static [PlaceRow]) -> Self {
        self.children = children;
        self
    }

    fn contains(&self, choice: PlaceChoice) -> bool {
        self.choice == Some(choice) || self.children.iter().any(|row| row.contains(choice))
    }

    fn choices<'a>(&'a self, rows: &mut Vec<&'a Self>) {
        if self.choice.is_some() {
            rows.push(self);
        }
        for row in self.children {
            row.choices(rows);
        }
    }

    fn reveal(&self, choice: PlaceChoice, open: &mut HashSet<&'static str>) -> bool {
        let descendant = self.children.iter().any(|row| row.reveal(choice, open));
        if descendant {
            open.insert(self.id);
        }
        descendant || self.choice == Some(choice)
    }
}

const PLACES: &[PlaceRow] = &[
    PlaceRow { id: "all", title: "Everywhere", icon: Icon::Home, choice: Some(PlaceChoice::All), children: &[
        PlaceRow::place(Context::Global, Icon::Key).title("Global shortcuts"),
        PlaceRow::place(Context::Home, Icon::Home),
        PlaceRow::place(Context::Guide, Icon::Help),
        PlaceRow::place(Context::Games, Icon::Disc),
        PlaceRow::place(Context::Settings, Icon::Settings),
        PlaceRow::place(Context::Shortcuts, Icon::Key),
        PlaceRow::place(Context::History, Icon::Clock),
    ] },
    PlaceRow::place(Context::Scene, Icon::Level).children(&[
        PlaceRow::place(Context::Viewport, Icon::Select).title("Select").children(&[
            PlaceRow::place(Context::Outliner, Icon::List),
        ]),
        PlaceRow::place(Context::MeshEdit, Icon::Mesh).title("Geometry"),
        PlaceRow::tool("ground", LevelKeys::Ground, Icon::Ground),
        PlaceRow::tool("paint", LevelKeys::Paint, Icon::Paint),
        PlaceRow::place(Context::Fog, Icon::Fog).title("Fog"),
        PlaceRow::tool("building", LevelKeys::Building, Icon::Building),
    ]),
    PlaceRow::group("tags", "Tags", Icon::Label, &[
        PlaceRow::place(Context::Browser, Icon::Search),
        PlaceRow::place(Context::TagData, Icon::Label),
        PlaceRow::place(Context::Form, Icon::Text),
        PlaceRow::place(Context::Package, Icon::Package).children(&[
            PlaceRow::place(Context::Versions, Icon::Clock),
            PlaceRow::place(Context::ExportLevel, Icon::Upload),
        ]),
        PlaceRow::place(Context::Extract, Icon::Download),
        PlaceRow::place(Context::GameContent, Icon::Crate),
        PlaceRow::place(Context::Campaigns, Icon::Flag),
        PlaceRow::place(Context::Playlists, Icon::Playlist),
        PlaceRow::place(Context::Skulls, Icon::Skull),
    ]),
    PlaceRow::group("pictures", "Pictures", Icon::Picture, &[
        PlaceRow::place(Context::Picture, Icon::Picture),
        PlaceRow::place(Context::Maker, Icon::Star),
        PlaceRow::place(Context::Skybox, Icon::Sky),
        PlaceRow::place(Context::Fonts, Icon::Text),
        PlaceRow::place(Context::Controls, Icon::Controller),
        PlaceRow::place(Context::UiScreens, Icon::Graph),
    ]),
    PlaceRow::group("sounds", "Sounds", Icon::Sound, &[
        PlaceRow::place(Context::Sound, Icon::Sound),
        PlaceRow::place(Context::Voice, Icon::Mic),
        PlaceRow::place(Context::Lips, Icon::Mouth),
        PlaceRow::place(Context::Face, Icon::Camera),
    ]),
    PlaceRow::group("cinematics", "Cinematics", Icon::Film, &[
        PlaceRow::place(Context::Cinematic, Icon::Camera),
        PlaceRow::place(Context::Clip, Icon::Clip),
        PlaceRow::place(Context::Mocap, Icon::Record),
        PlaceRow::place(Context::ShortFilm, Icon::Film).children(&[
            PlaceRow::place(Context::ShortFilmCameras, Icon::Camera),
        ]),
        PlaceRow::place(Context::Captures, Icon::Record).children(&[
            PlaceRow::place(Context::Film, Icon::Film),
        ]),
    ]),
    PlaceRow::group("scripts", "Scripts", Icon::Script, &[
        PlaceRow::place(Context::LevelScripts, Icon::Script),
        PlaceRow::place(Context::Script, Icon::Rules),
    ]),
    PlaceRow::group("console-group", "Console", Icon::Console, &[
        PlaceRow::place(Context::Console, Icon::Terminal),
        PlaceRow::place(Context::Feedback, Icon::List),
        PlaceRow::place(Context::Assistant, Icon::Chat),
        PlaceRow::place(Context::Running, Icon::Controller),
        PlaceRow::place(Context::Game, Icon::Play),
        PlaceRow::place(Context::Profiler, Icon::Profile),
        PlaceRow::place(Context::Devices, Icon::Device),
        PlaceRow::place(Context::Vr, Icon::Headset).children(&[
            PlaceRow::place(Context::VrLook, Icon::Show),
            PlaceRow::place(Context::VrWeapons, Icon::Weapon),
            PlaceRow::place(Context::VrControls, Icon::Controller),
            PlaceRow::place(Context::VrSpeed, Icon::Profile),
        ]),
        PlaceRow::place(Context::Training, Icon::Bot).children(&[
            PlaceRow::place(Context::Playtest, Icon::Play),
            PlaceRow::place(Context::Superbounce, Icon::Target),
        ]),
    ]),
];

fn binding_group(place: Context) -> &'static str {
    if place.within(Context::Scene) { "In the level" } else { place.title() }
}

impl Line {
    fn command(&self) -> (&str, &str) {
        (&self.words.name, &self.words.what)
    }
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
            words: words::Words::new(r.context, &r.label),
            does: r.label,
            keys: String::new(),
            default: String::new(),
            place: r.context,
            original: Some(r.chord),
        }).chain(WORLD_KEYS.iter().map(|&(keys, does)| Line {
            words: words::Words::new(Context::Viewport, does),
            keys: host_shell::words::keys(keys), does: does.into(), place: Context::Viewport,
            default: String::new(), original: None,
        })).collect();
        let mut page = Self {
            layout, lines, undo: Vec::new(), redo: Vec::new(), find: String::new(), place: None,
            tool: None, open_places: HashSet::from([Context::Scene.id()]),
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
            line.default = printed(original);
        }
    }

    fn key(&self, n: usize) -> Option<Chord> {
        self.layout.get(n).copied().unwrap_or(self.lines[n].original)
    }

    fn found(&self) -> Vec<usize> {
        let mut found = Vec::new();
        let places = self.place.map(Context::chain).unwrap_or_else(|| Context::ALL.to_vec());
        let mut taken = HashSet::new();
        for place in places {
            let start = found.len();
            for (i, l) in self.lines.iter().enumerate().filter(|(_, l)| l.place == place) {
                if self.tool.is_some_and(|tool| !tool.includes(l)) { continue }
                if self.place.is_some() && self.key(i).is_some_and(|k| !taken.insert(k)) { continue }
                let (name, what) = l.command();
                if !self.find.is_empty() && find::fits(&format!("{name} {what} {} {} {} {}", l.does, l.keys, l.default, place.title()), &self.find).is_none() {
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

    fn cells(&self, n: usize) -> [&str; 4] {
        let line = &self.lines[n];
        let (name, what) = line.command();
        [name, &line.keys, &line.default, what]
    }

    fn place_choice(&self) -> PlaceChoice {
        match (self.tool, self.place) {
            (Some(tool), _) => PlaceChoice::Tool(tool),
            (_, Some(place)) => PlaceChoice::Context(place),
            _ => PlaceChoice::All,
        }
    }

    fn place_is(&mut self, choice: PlaceChoice) {
        (self.place, self.tool) = match choice {
            PlaceChoice::All => (None, None),
            PlaceChoice::Context(place) => (Some(place), None),
            PlaceChoice::Tool(tool) => (Some(Context::Viewport), Some(tool)),
        };
        for row in PLACES {
            if row.reveal(choice, &mut self.open_places) {
                break;
            }
        }
        self.cancel();
        self.picked = None;
        self.reveal = self.found().first().copied();
    }

    fn place_row(&mut self, cx: &Cx<'_, '_>, node: &PlaceRow, depth: usize) {
        let open = self.open_places.contains(node.id);
        let branch = !node.children.is_empty();
        let id = format!("place-{}", node.id);
        let tip = match node.choice {
            Some(PlaceChoice::All) => "Shows the shortcuts in every place",
            Some(PlaceChoice::Context(Context::Viewport)) => "Shows the viewport keys and the commands they inherit",
            Some(PlaceChoice::Context(_)) => "Shows the keys here and the commands they inherit",
            Some(PlaceChoice::Tool(_)) => "Shows this tool’s shortcuts and the keys that work everywhere",
            None => "Folds and opens these places",
        };
        let hit = row::Row::new(&id, node.title).tree(depth, branch.then_some(open)).icon(node.icon)
            .selected(node.choice == Some(self.place_choice()), cx.focused).does(tip).show(cx.ui);
        if let Some(next) = hit.fold.or_else(|| (hit.clicked && node.choice.is_none()).then_some(!open)) {
            if next { self.open_places.insert(node.id); } else { self.open_places.remove(node.id); }
        } else if let Some(choice) = node.choice.filter(|_| hit.clicked) {
            self.place_is(choice);
        }
        if self.open_places.contains(node.id) {
            for child in node.children {
                self.place_row(cx, child, depth + 1);
            }
        }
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
        self.picked = Some(n);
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
                    live.entry(c.key).or_insert(i);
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
                return keyboard::Key {
                    light: if on { Light::Picked } else { Light::Off },
                    caption: "",
                    tip: "Hold or click to see these combinations",
                    acts: true,
                };
            }
            let (i, light) = if let Some(clash) = self.clash.as_ref().filter(|clash| clash.chord.key == name) {
                (clash.others[0], Light::Clash)
            } else if let Some(&i) = live.get(name) {
                (i, if self.picked == Some(i) { Light::Picked } else { Light::On })
            } else {
                // While a shortcut is changed any key may be its new one.
                let acts = self.editing.is_some();
                return keyboard::Key { light: Light::Off, caption: "", tip: "No command on this key here", acts };
            };
            let words = &self.lines[i].words;
            keyboard::Key { light, caption: &words.cap, tip: &words.what, acts: true }
        });
        if let Some(name) = picked {
            match name {
                "Shift" => self.modifiers[0] ^= true,
                "Cmd" | "Ctrl" => self.modifiers[1] ^= true,
                "Alt" => self.modifiers[2] ^= true,
                _ => {
                    if let Some(n) = self.editing {
                        self.offer(n, chord(name));
                    } else if let Some(&n) = live.get(name) {
                        self.find.clear();
                        self.picked = Some(n);
                        self.reveal = Some(n);
                    }
                }
            }
        }
    }

    fn edit_row(&mut self, ui: &Ui, n: usize, column: &mut Column<'_>, columns: &[row::Column<'_>; 4]) {
        let [name, current, default, detail] = self.cells(n);
        let recording = self.clash.as_ref().map(|clash| printed(clash.chord));
        let take_it = self.clash.as_ref().and_then(|clash| {
            clash.others.iter().copied().all(bindings::removable).then(|| {
                if clash.others.len() == 1 {
                    format!("Take it from {}", self.lines[clash.others[0]].command().0)
                } else {
                    "Take this key".into()
                }
            })
        });
        let clash = self.clash.as_ref().map(|clash| {
            let other = self.lines[clash.others[0]].command().0;
            if clash.others.len() == 1 { format!("Clashes with {other}") } else { format!("Clashes with {} commands", clash.others.len()) }
        });
        let take_button = take_it.as_deref().map(|label| Button::new("take-key", label, "Removes this key from the conflicting commands"));
        let cancel_button = Button::new("cancel-key", "Cancel", "Keeps the current keys");
        let actions = take_button.iter().copied().chain(std::iter::once(cancel_button)).collect::<Vec<_>>();
        let sizes = actions.iter().map(|b| [b.natural(ui), size::button()]).collect::<Vec<_>>();
        let gap = [space::word(), space::GROUP];
        let action_w = sizes.iter().map(|s| s[0]).sum::<f32>() + gap[0] * (sizes.len() - 1) as f32;
        let message_w = clash.as_deref().map_or(size::ICON, |words| {
            size::ICON + space::WORD + ui.calc_text_size(words)[0].ceil()
        });
        let inline = columns[3].width >= message_w + gap[0] + action_w + 2.0 * space::edge();
        let mut take = false;
        let mut cancel = false;
        let mut buttons = |area: Area| {
            layout::flow(ui, area.width(), gap, &sizes, |n, cell| {
                if actions[n].width(cell.width()).show(ui) {
                    if n + 1 == actions.len() {
                        cancel = true;
                    } else {
                        take = true;
                    }
                }
            });
        };
        let parts = [Len::Is(columns[0].width), Len::Is(columns[1].width), Len::Is(columns[2].width), Len::REST];
        column.band(size::SHORTCUTS_CONFLICT, |area| {
            area.paint(t::SELECTED_IDLE);
            layout::across(ui, area.size(), &parts, 0.0, |i, cell| {
                match i {
                    0 => row::cell(ui, &columns[i], cell.corners().0, cell.width(), cell.height(), t::TEXT, name),
                    1 => row::binding_candidate(ui, cell, recording.as_deref().unwrap_or(current), clash.is_some()),
                    2 => row::cell(ui, &columns[i], cell.corners().0, cell.width(), cell.height(), t::DIM, default),
                    _ => {
                        let inside = cell.pad(Pad::sides(space::edge(), 0.0));
                        let (buttons_w, join) = if inline { (action_w, gap[0]) } else { (0.0, 0.0) };
                        let parts = inside.columns(&[Len::REST, Len::Is(buttons_w)], join);
                        if let Some(clash) = &clash {
                            parts[0].stick(Stick::Left, [parts[0].width(), size::MESSAGE_ROW]).draw(ui, |message| {
                                feedback::message(ui, feedback::Level::Error, clash, message.width());
                            });
                        } else {
                            let width = cell.width() - buttons_w - join;
                            row::cell(ui, &columns[i], cell.corners().0, width, cell.height(), t::TEXT, detail);
                        }
                        if inline {
                            parts[1].stick(Stick::Right, [action_w, size::button()]).draw(ui, &mut buttons);
                        }
                    }
                }
            });
        });
        if !inline {
            column.inset(Pad::sides(space::edge(), space::GROUP), |inner| {
                inner.put(|width| buttons(Area::here(ui, [width, size::button()])));
            });
        }
        if take { self.take() }
        if cancel { self.cancel() }
    }

    /// Row `n`, just drawn, comes to the middle of the list if it was asked
    /// for.
    fn revealed(&mut self, ui: &Ui, n: usize) {
        if self.reveal == Some(n) {
            ui.set_scroll_here_y(0.5);
            self.reveal = None;
        }
    }

    /// The commands `of` the list, one to a row. There are over a thousand,
    /// so only those in sight are drawn, and one that is to come in sight.
    fn rows(&mut self, cx: &Cx<'_, '_>, of: &[usize], column: &mut Column<'_>, columns: &[row::Column<'_>; 4]) {
        if of.is_empty() {
            return;
        }
        let ui = cx.ui;
        column.put(|_| {
            let mut seen = ListClipper::new(of.len()).items_height(TableRow::Binding.height()).begin(ui);
            if let Some(at) = of.iter().position(|n| self.reveal == Some(*n)) {
                seen.include_item_by_index(at);
            }
            for at in seen.iter() {
                self.row(cx, of[at], columns);
            }
        });
    }

    fn row(&mut self, cx: &Cx<'_, '_>, n: usize, columns: &[row::Column<'_>; 4]) {
        let ui = cx.ui;
        let on = TableRow::Binding.show(ui, &format!("shortcut-{n}"), columns, &self.cells(n), self.picked == Some(n), cx.focused, None);
        self.revealed(ui, n);
        if on.clicked { self.start(n) }
        if let Some(_menu) = menu::context(ui, &format!("shortcut-menu-{n}"), &on) {
            let fixed = (!bindings::editable(n)).then_some("This control reads its own keys");
            if MenuRow::new("change-key", "Change").does("Records a new key").off(fixed).show(ui) { self.start(n) }
            let unchanged = (self.key(n) == self.lines[n].original).then_some("Already at its default");
            if MenuRow::new("restore-key", "Reset").does("Restores this command’s original key").off(unchanged).show(ui) {
                if let Some(original) = self.lines[n].original { self.offer(n, original) }
            }
            if MenuRow::new("copy-keys", "Copy list").does("Copies the visible commands and keys").show(ui) { self.copy(ui) }
        }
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
        vec![Pane::new("places", "Where they work", Icon::Filter, Place::Left).size(size::SHORTCUTS_PLACE)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        row::Rows::default().within(cx.ui, || {
            for node in PLACES {
                self.place_row(cx, node, 0);
            }
        });
    }

    fn bars(&self, _app: &App) -> Bars { Bars { tools: true, strip: false } }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        const MORE: &str = "##shortcut-tools";
        let ui = cx.ui;
        let [place_w, within_w, search_w] = size::SHORTCUTS_TOOLS;
        let reset = Button::new("reset-keys", "Reset all", "Restores all the standard shortcuts");
        let off = (self.problem.is_none() && self.layout == bindings::defaults()).then_some("All keys are at their defaults");
        let gap = space::icon();
        let actions = reset.natural(ui) + size::TOOL + gap;
        let left = size::TOOL + space::WORD + 2.0 * gap;
        let find_w = search_w.min((cx.room[0] - left - actions - gap).max(0.0));
        let search_room = if find_w >= size::TOOL { find_w + gap } else { 0.0 };
        bar::tools(ui, "shortcuts-overflow", cx.room[0], actions + search_room, |end, _| match end {
            bar::End::Left => {
                let choice = self.place_choice();
                let at = PLACES.iter().position(|p| p.contains(choice)).unwrap_or(0);
                let names: Vec<_> = PLACES.iter().map(|p| p.title).collect();
                let tip = Tip::new("Where they work", "Shows the commands in a place and their inherited keys");
                let switched = field::Combo::new("shortcut-place", tip, names[at], place_w)
                    .icon(PLACES[at].icon).bar().choose(ui, &names, at).filter(|&n| n != at);
                let mut within = Vec::new();
                PLACES[switched.unwrap_or(at)].choices(&mut within);
                if switched.is_some() && let Some(choice) = within.first().and_then(|p| p.choice) {
                    self.place_is(choice);
                }
                if within.len() > 1 {
                    bar::next(ui);
                    let at = within.iter().position(|p| p.choice == Some(self.place_choice())).unwrap_or(0);
                    let names: Vec<_> = within.iter().map(|p| {
                        if p.choice == Some(PlaceChoice::All) { "All places" } else { p.title }
                    }).collect();
                    let tip = Tip::new("Within this place", "Narrows the keys to a part of this place");
                    if let Some(choice) = field::Combo::new("shortcut-within", tip, names[at], within_w)
                        .icon(within[at].icon).bar().choose(ui, &names, at).and_then(|n| within[n].choice) {
                        self.place_is(choice);
                    }
                }
                bar::gap(ui);
                bar::said(ui, MODIFIER_HINT);
            }
            bar::End::Right => {
                if search_room > 0.0 {
                    let tip = Tip::new("Find a command or key", "Finds a command, a key or a place");
                    bar::centred(ui, size::SEARCH, || {
                        if field::search(ui, "find-shortcut", tip, tip.name, &mut self.find, find_w) {
                            self.cancel();
                            self.picked = None;
                            self.reveal = None;
                        }
                    });
                    bar::next(ui);
                }
                if bar::centred(ui, size::BUTTON, || reset.off(off).show(ui)) {
                    self.change(bindings::defaults());
                }
                bar::next(ui);
                if Tool::new("shortcuts-menu", Icon::Down, "Shortcut actions", "Copies the list or steps through edits").show(ui) {
                    menu::open_below(ui, MORE, false);
                }
                if let Some(_menu) = menu::popup(ui, MORE) {
                    if MenuRow::from_label("Copy list##copy-shortcuts").icon(Icon::Copy)
                        .does("Copies the visible commands and keys").show(ui)
                    {
                        self.copy(ui);
                    }
                    if MenuRow::from_label("Undo##undo-key").icon(Icon::Undo)
                        .does("Puts the previous shortcuts back")
                        .off(self.undo.is_empty().then_some("No shortcut changes to undo")).show(ui)
                    {
                        self.history(false);
                    }
                    if MenuRow::from_label("Redo##redo-key").icon(Icon::Redo)
                        .does("Repeats the last shortcut change")
                        .off(self.redo.is_empty().then_some("No shortcut changes to redo")).show(ui)
                    {
                        self.history(true);
                    }
                }
            }
        });
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let [w, h] = cx.room;
        if let Some((n, candidate)) = cx.app.interact.show_shortcut.take() {
            self.find.clear();
            self.place_is(PlaceChoice::Context(self.lines[n].place));
            self.picked = Some(n);
            self.reveal = Some(n);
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
        if cx.focused {
            if let Some(n) = self.editing {
                self.record(ui, n);
            } else if interact::page_escape(ui) {
                cx.app.close_tool_page(LinkPage::Shortcuts);
            }
        }
        let body = Area::here(ui, [w, h]);
        let mut dock = Dock::new(ui, body);
        if let Some(message) = self.problem {
            dock.top(size::MESSAGE_ROW, |area| feedback::message(ui, feedback::Level::Error, message, area.width()));
        }
        let list_room = 2.0 * size::BAND + 3.0 * TableRow::Binding.height();
        let key_room = dock.rest().height() - list_room;
        let keys = keyboard::height(key_room);
        if key_room >= keys && body.width() >= size::FORM_W {
            dock.top(keys, |area| self.keyboard(ui, area.size()));
            if let Some(n) = self.reveal.filter(|&n| self.picked == Some(n))
                && self.tool.is_some_and(|tool| !tool.includes(&self.lines[n])) {
                self.tool = None;
            }
        }
        let table_w = (body.width() - ui.clone_style().scrollbar_size()).max(0.0);
        let columns = binding_columns(table_w);
        if let Some(Some(by)) = dock.top(size::BAND, |_| row::binding_head(ui, "shortcuts", &columns, self.sorted, table_w)) {
            row::sort_by(&mut self.sorted, by);
        }
        let found = self.found();
        let rest = dock.rest();
        if found.is_empty() {
            rest.draw(ui, |area| {
                if feedback::empty(ui, "no-shortcuts", Icon::Search, "No keys match", "Try the command or its keys",
                    Some(("Show all", "Empties the search and shows every place")), area.size()) {
                    self.find.clear();
                    self.place_is(PlaceChoice::All);
                }
            });
            return;
        }
        let group_of = |n: usize| binding_group(self.lines[n].place);
        let groups: Vec<_> = found.chunk_by(|a, b| group_of(*a) == group_of(*b)).map(|of| (group_of(of[0]), of)).collect();
        rest.scroll(ui, "##shortcut-rows", |column| {
            for (name, group) in groups {
                column.band(size::BAND, |area| row::binding_group(ui, area, name));
                // The row whose key is changed is taller than the others.
                let edited = group.iter().position(|n| self.editing == Some(*n)).unwrap_or(group.len());
                self.rows(cx, &group[..edited], column, &columns);
                let Some((&n, after)) = group[edited..].split_first() else { continue };
                if self.editing == Some(n) {
                    self.edit_row(ui, n, column, &columns);
                    self.revealed(ui, n);
                } else {
                    self.rows(cx, &[n], column, &columns);
                }
                self.rows(cx, after, column, &columns);
            }
        });
        if cx.focused && self.editing.is_some() && !interact::text_active(ui) && !interact::recording() { interact::arm(ui) }
    }

    fn status(&self, _app: &App) -> Status {
        let hint = if let Some(n) = self.editing {
            let line = &self.lines[n];
            let mut hint = format!("Press a new key for {}. Escape keeps {}.", line.command().0, line.keys);
            if let Some(clash) = self.clash.as_ref().filter(|c| c.others.len() == 1 && bindings::removable(c.others[0])) {
                let other = self.lines[clash.others[0]].command().0;
                hint.push_str(&format!(" Taking {} leaves {other} without a shortcut.", printed(clash.chord)));
            }
            hint
        } else if self.picked.is_some_and(|i| !bindings::editable(i)) {
            "This control reads its own keys.".to_owned()
        } else {
            "Choose a command to change its key.".to_owned()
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
    fn every_place_is_listed_once_and_every_command_has_help() {
        let mut rows = Vec::new();
        for group in PLACES {
            group.choices(&mut rows);
        }
        for place in Context::ALL {
            assert_eq!(rows.iter().filter(|r| r.choice == Some(PlaceChoice::Context(place))).count(), 1, "{place:?}");
        }
        for line in Shortcuts::default().lines {
            let words = &line.words;
            assert!(words.what.starts_with(char::is_uppercase) && words.what.ends_with('.'), "{}", words.what);
            assert!(!words.cap.is_empty() && !matches!(words.cap.as_str(), "The" | "A" | "An"), "{}", line.does);
            assert!(words.cap.chars().count() <= 8, "{} on {}", words.cap, line.does);
        }
    }

    #[test]
    fn short_legends_follow_the_command_when_a_key_changes() {
        let mut page = Shortcuts::default();
        for (place, key, cap) in [
            (Context::Global, "F1", "Guide"), (Context::Global, "F11", "Panes"),
            (Context::Scene, "O", "Objects"), (Context::Scene, "Esc", "Cancel"),
            (Context::Scene, "G", "Move"), (Context::Scene, "Z", "Lighting"),
            (Context::Home, "Up", "Up"), (Context::Home, "Down", "Down"),
        ] {
            let i = page.lines.iter().position(|line| line.place == place
                && line.original.is_some_and(|c| c.label() == key)).unwrap();
            page.layout[i] = page.lines[i].original.map(|chord| Chord { key: "F12", ..chord });
            page.refresh();
            assert_eq!(page.lines[i].words.cap, cap);
        }
    }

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
        for part in ["pane-shortcuts-places>###place-all", "tools-shortcuts>##shortcuts-menu", "tools-shortcuts>##find-shortcut"] {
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
        h.step(&mut app, &click("##shortcuts-menu")).unwrap();
        h.step(&mut app, &click("##undo-key")).unwrap();
        assert_eq!(WorldTool::Move.key().as_deref(), Some("G"));
        assert_eq!(shortcuts::panel_text("Play"), "F5");
        h.step(&mut app, &click("##shortcuts-menu")).unwrap();
        h.step(&mut app, &click("##redo-key")).unwrap();
        assert_eq!(WorldTool::Move.key().as_deref(), Some("F5"));
        h.step(&mut app, &click("###reset-keys")).unwrap();
        assert_eq!(bindings::current(), bindings::defaults());
    }
}
