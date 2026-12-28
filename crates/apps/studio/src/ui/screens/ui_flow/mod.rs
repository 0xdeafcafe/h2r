//! The Flow view of the menus (docs/apps/studio/design/menu-flow.md): every
//! screen as a node with its buttons, on the kit's canvas. The menus'
//! workspace (`super::menus`) draws it in its middle, beside one tree and
//! one Properties for all its views.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};

use super::menus::pictures::{Pictures, Small};
use super::parts::on_glass;
use crate::app::menus::MenusAction;
use crate::app::pieces::Front;
use crate::app::ui_flow::check::{self, Finding};
use crate::app::ui_flow::paths::{self, Ways};
use crate::app::ui_flow::{AREAS, Graph, How, Kind, Link, area, sites};
use crate::app::ui_screens::edit::EditAction;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field;
use crate::ui::kit::graph::{Canvas, End, Group, Hit, Node, On, View};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;

mod export;
mod sheet;
mod side;

pub(in crate::ui) use side::goes_to;

use sheet::{Sheet, What, node_of, what};

const MENU: &str = "##menu-flow-menu";
const SEND: &str = "##menu-flow-send";
const FOUND: &str = "##menu-flow-found";
const OUT: &str = "##menu-flow-out";
const FIND_W: f32 = size::LEVEL_CARD;
/// The list of screens a button can be sent to, and the one of findings.
const LIST_W: f32 = size::DIALOG_PREVIEW;
const LIST_ROWS: usize = 14;
/// The ways between two screens that are looked for.
const WAYS: usize = 60;
/// How long a line about a press that did nothing stays.
const SAID: f64 = 5.0;

/// The ways between the two screens that are picked.
struct Route {
    from: usize,
    to: usize,
    found: Ways,
    on: usize,
}

pub(crate) struct FlowView {
    graph: Arc<Graph>,
    found: Vec<Finding>,
    sheet: Sheet,
    /// What the sheet was made of has changed.
    old: bool,
    view: View,
    /// The areas that are unfolded.
    open: BTreeSet<usize>,
    expanded: BTreeSet<usize>,
    /// Where nodes were dragged to.
    moved: BTreeMap<u32, [f32; 2]>,
    /// The nodes that are picked, in the order they were.
    order: Vec<u32>,
    /// The screen the workspace had picked last.
    seen: Option<Front>,
    /// The link that is picked, by its line or its button.
    edge: Option<usize>,
    route: Option<Route>,
    find: String,
    /// The search was typed in last: Return is its own.
    finding: bool,
    menu: Option<On>,
    // Port rows can move when a compact node expands under a popup.
    menu_link: Option<usize>,
    /// The button a screen is being chosen for, and what is typed.
    sending: Option<usize>,
    /// The one Properties asked that for: its list opens there.
    asked: Option<usize>,
    typed: String,
    said: Option<(String, f64)>,
}

impl Default for FlowView {
    fn default() -> Self {
        Self {
            graph: Arc::default(),
            found: Vec::new(),
            sheet: Sheet::default(),
            old: true,
            view: View::walking(),
            open: FIRST.map(area).into(),
            expanded: BTreeSet::new(),
            moved: BTreeMap::new(),
            order: Vec::new(),
            seen: None,
            edge: None,
            route: None,
            find: String::new(),
            finding: false,
            menu: None,
            menu_link: None,
            sending: None,
            asked: None,
            typed: String::new(),
            said: None,
        }
    }
}

/// Start with the main menu. A pick opens its own area alongside it.
const FIRST: [&str; 1] = ["menu"];

fn enter(ui: &Ui) -> bool {
    ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter)
}

/// Whether link `from` may be sent to the node `to`: the link, and the
/// screen's name, or why not.
fn may(graph: &Graph, sheet: &Sheet, from: End, to: End) -> Result<(usize, String), String> {
    let Some(link) = sheet.port(from).and_then(|p| p.link) else {
        return Err("Unfold the area to change where its buttons go".to_owned());
    };
    let What::Screen(n) = what(to.node) else {
        return Err("Unfold the area, and take the line to one screen of it".to_owned());
    };
    sends(graph, link, n).map(|to| (link, to))
}

/// Whether link `link` may be sent to screen `n`: its name, or why not.
fn sends(graph: &Graph, link: usize, n: usize) -> Result<String, String> {
    let (link, screen) = (&graph.links[link], &graph.screens[n]);
    if let Some(why) = link.fixed() {
        return Err(why);
    }
    // One of the game's own may go to a few of the game's screens too.
    let game = matches!(link.site, Some(sites::Site::Game(_)));
    if screen.kind == Kind::Place || (screen.tag.is_some() && !game) {
        return Err(format!("A button of ours opens a screen of ours, and {} is the game's", screen.name));
    }
    if let Some(site) = &link.site {
        sites::takes(&graph.screens[link.from].id, site, &screen.id)?;
    }
    Ok(screen.id.clone())
}

impl FlowView {
    fn source(&self) -> Option<usize> {
        let [node] = self.order.as_slice() else { return None };
        let What::Screen(n) = what(*node) else { return None };
        self.graph.screens.get(n).map(|_| n)
    }

    /// Takes in what changed since the last frame: the links, and the screen
    /// the workspace has picked.
    fn follow(&mut self, app: &mut App) {
        let graph = app.ui_flow();
        if !Arc::ptr_eq(&graph, &self.graph) {
            // The places in the graph are other ones: what is picked is found
            // again by its name.
            let edge = self.edge.take().map(|n| {
                let l = &self.graph.links[n];
                (self.graph.screens[l.from].id.clone(), l.port().to_owned(), l.how)
            });
            let was: Vec<String> = self.order.iter().filter_map(|n| self.name(*n)).collect();
            let moved = std::mem::take(&mut self.moved);
            let moved: Vec<(String, [f32; 2])> = moved.into_iter().filter_map(|(n, at)| Some((self.name(n)?, at))).collect();
            let route = self.route.take().map(|r| (self.graph.screens[r.from].id.clone(), self.graph.screens[r.to].id.clone()));
            self.graph = graph;
            self.expanded.clear();
            let graph = &self.graph;
            self.found = check::check(graph);
            self.moved = moved.into_iter().filter_map(|(id, at)| Some((node_of(graph.at(&id)?), at))).collect();
            self.order = was.iter().filter_map(|id| graph.at(id).map(node_of)).collect();
            // A button of the game's is a file's once it is sent elsewhere.
            self.edge = edge.and_then(|(from, port, how)| {
                let same = |l: &Link| graph.screens[l.from].id == from && l.port() == port;
                graph.links.iter().position(|l| same(l) && l.how == how).or_else(|| graph.links.iter().position(same))
            });
            self.view.pick(self.order.iter().copied());
            if let Some((from, to)) = route.and_then(|(from, to)| Some((graph.at(&from)?, graph.at(&to)?))) {
                self.go(from, to);
            }
            (self.sending, self.asked) = (None, None);
            self.menu = None;
            self.menu_link = None;
            self.old = true;
        }
        let picked = app.menus_picked();
        if self.seen.is_none() && self.order.is_empty() && picked.is_none()
            && let Some(n) = self.graph.at("game:6")
        {
            self.reveal(n);
        }
        if picked != self.seen {
            self.seen.clone_from(&picked);
            if let Some(n) = picked.and_then(|front| self.graph.find(&front))
                && self.order != [node_of(n)]
            {
                self.edge = None;
                self.route = None;
                self.reveal(n);
            }
        }
        if let Some(n) = self.source() {
            let asked = app.menus.flow_button.as_deref();
            let next = self.edge.filter(|&i| {
                let link = &self.graph.links[i];
                link.from == n && Some(link.port()) == asked
            }).or_else(|| self.graph.buttons(n).find(|(_, link)| Some(link.port()) == asked).map(|(i, _)| i));
            if self.edge != next {
                self.edge = next;
                if next.is_some_and(|i| sheet::conditional(&self.graph, i)) {
                    self.expanded.insert(n);
                }
                self.old = true;
            }
        }
    }

    /// The name of a node's screen.
    fn name(&self, node: u32) -> Option<String> {
        let What::Screen(n) = what(node) else { return None };
        self.graph.screens.get(n).map(|s| s.id.clone())
    }

    /// Lays the nodes out again when what they show is not what they did.
    fn lay(&mut self) {
        if std::mem::take(&mut self.old) {
            self.sheet = Sheet::new(&self.graph, &self.found, &self.open, &self.moved);
            let focus = self.source();
            if self.route.is_none() && self.open.len() < AREAS.len() {
                self.sheet.compact(&self.graph, focus, &self.expanded, &self.moved);
            }
            self.view.wire = self.edge.and_then(|n| self.sheet.known(self.sheet.end(n)?));
        }
    }

    fn unfold(&mut self, area: usize) {
        self.old |= self.open.insert(area);
    }

    /// Picks screen `n` alone and brings it into sight.
    fn reveal(&mut self, n: usize) {
        self.old = true;
        self.unfold(self.graph.screens[n].area);
        self.order = vec![node_of(n)];
        self.view.pick([node_of(n)]);
        self.view.fit(true);
    }

    /// Picks screen `n` here and in the rest of the workspace.
    fn pick(&mut self, cx: &mut Cx<'_, '_>, n: usize) {
        cx.app.menus.flow_button = None;
        self.edge = None;
        self.route = None;
        self.reveal(n);
        self.tell(cx, n);
    }

    /// Has the workspace pick screen `n`.
    fn tell(&mut self, cx: &mut Cx<'_, '_>, n: usize) {
        if let Some(front) = self.graph.screens[n].front() {
            self.seen = Some(front.clone());
            cx.actions.push(Action::Menus(MenusAction::Pick(front)));
        }
    }

    fn open_in_design(&self, cx: &mut Cx<'_, '_>, n: usize) {
        if let Some(front) = self.graph.screens[n].front() {
            cx.actions.push(Action::Menus(MenusAction::Design(front)));
        }
    }

    /// Finds the ways from one screen to another, and shows the shortest.
    fn go(&mut self, from: usize, to: usize) {
        let found = paths::between(&self.graph, from, to, WAYS);
        self.edge = None;
        self.route = Some(Route { from, to, found, on: 0 });
        self.show_way(false);
    }

    /// Lights the way that is on: its screens are picked, and unfolded.
    fn show_way(&mut self, fit: bool) {
        self.old = true;
        let Some(route) = &self.route else { return };
        let mut on = vec![route.from];
        on.extend(route.found.ways.get(route.on).into_iter().flatten().map(|s| s.to));
        if on.len() == 1 {
            on.push(route.to);
        }
        for n in &on {
            self.unfold(self.graph.screens[*n].area);
        }
        self.view.pick(on.into_iter().map(node_of));
        if fit {
            self.view.fit(true);
        }
    }

    fn say(&mut self, ui: &Ui, words: impl Into<String>) {
        self.said = Some((words.into(), ui.time()));
    }

    pub(crate) fn draw(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut Pictures) {
        let ui = cx.ui;
        self.follow(cx.app);
        self.lay();
        let area = Area::here(ui, cx.room);
        area.draw(ui, |area| {
            let unread = format!("Unknown ({})", self.graph.share().unread);
            let parts = [
                ("Game code", sheet::ink(How::Code)),
                ("Tag", sheet::ink(How::Tag)),
                ("Our code", sheet::ink(How::Rust)),
                ("Screen file", sheet::ink(How::File)),
                ("Assumed", sheet::ink(How::Guess)),
                (unread.as_str(), t::ERROR),
            ];
            let room = crate::ui::kit::graph::legend(ui, cx.room, &parts);
            let hits = self.canvas(cx, pictures, room);
            for hit in hits {
                self.answer(cx, hit);
            }
            let (top, _) = area.pad(Pad::all(space::EDGE)).corners();
            self.glass(ui, top);
            self.menus(cx);
        });
    }

    fn canvas(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut Pictures, room: [f32; 2]) -> Vec<Hit> {
        let ui = cx.ui;
        let words = self.find.trim().to_lowercase();
        let graph = &self.graph;
        // Only what is in sight has its picture asked for.
        let drawn: Vec<Option<TextureId>> = self
            .sheet
            .nodes
            .iter()
            .map(|n| {
                let What::Screen(screen) = what(n.id) else { return None };
                if !n.picture { return None; }
                let size = crate::ui::kit::graph::rect(&n.node(None, false)).size;
                let (a, b) = (self.view.point(n.at), self.view.point([n.at[0] + size[0], n.at[1] + size[1]]));
                let seen = (0..2).all(|i| b[i] >= 0.0 && a[i] <= room[i]);
                let front = graph.screens[screen].front().filter(|_| seen)?;
                match pictures.get(cx, &front) {
                    Small::Ready(picture, _) => Some(picture),
                    Small::Coming | Small::Failed(_) => None,
                }
            })
            .collect();
        let nodes: Vec<Node<'_>> = self.sheet.nodes.iter().zip(drawn).map(|(n, picture)| n.node(picture, !words.is_empty() && !n.name.to_lowercase().contains(&words))).collect();
        let wires = self.sheet.wires();
        let groups: Vec<Group<'_>> = self.sheet.groups.iter().map(|(a, nodes)| Group { name: AREAS[*a].1, nodes }).collect();
        let sheet = &self.sheet;
        let joins = |from: End, to: End| may(graph, sheet, from, to).map(|_| ());
        Canvas { id: "menu-flow", nodes: &nodes, wires: &wires, groups: &groups, joins: &joins, off: None }.show(ui, room, &mut self.view)
    }

    /// Does what the canvas was asked.
    fn answer(&mut self, cx: &mut Cx<'_, '_>, hit: Hit) {
        let ui = cx.ui;
        match hit {
            Hit::Picked => self.picked_now(cx),
            Hit::Value(end) => {
                if self.sheet.port(end).is_some_and(|p| p.disclosure)
                    && let What::Screen(n) = what(end.node)
                {
                    self.expanded.insert(n);
                    self.old = true;
                    if self.sheet.node(end.node).is_some_and(|node| node.ports.len() == 1) {
                        self.pick(cx, n);
                    } else {
                        self.view.fit(true);
                    }
                } else if let Some(link) = self.sheet.port(end).and_then(|p| p.link) {
                    self.pick_link(cx, link);
                }
            }
            Hit::Moved { places, .. } => {
                self.moved.extend(places);
                self.old = true;
            }
            Hit::Join { from, to, .. } => match may(&self.graph, &self.sheet, from, to) {
                Ok((link, to)) => self.send(cx, link, to),
                Err(why) => self.say(ui, why),
            },
            Hit::Loose { end, .. } => match self.sheet.port(end).and_then(|p| p.link) {
                Some(link) => self.choose(ui, link),
                None if end.gives => self.say(ui, "Unfold the area to change where its buttons go"),
                None => {}
            },
            Hit::Cut(end) => {
                if let Some(link) = self.sheet.link(end) {
                    let why = self.graph.links[link].fixed();
                    self.say(ui, why.unwrap_or_else(|| "A button always goes somewhere: send it to another screen".to_owned()));
                }
            }
            Hit::Picture(node) => match what(node) {
                What::Screen(n) => match self.graph.screens[n].shut() {
                    Some(why) => self.say(ui, why),
                    None => self.open_in_design(cx, n),
                },
                What::Area(a) => self.unfold(a),
            },
            Hit::Fold(group) => {
                if let Some((area, _)) = self.sheet.groups.get(group) {
                    self.open.remove(area);
                    self.old = true;
                }
            }
            Hit::Step(by) => self.step(cx, by),
            Hit::Menu { on, anchor, .. } => {
                self.menu_link = if let On::Wire(end) = on { self.sheet.link(end) } else { None };
                self.menu = Some(on);
                menu::open_at(ui, MENU, anchor);
            }
            Hit::Into { .. } | Hit::Bend { .. } | Hit::Number { .. } | Hit::Name { .. } | Hit::GroupName(..) => {}
            Hit::Add(_) | Hit::Delete | Hit::Duplicate | Hit::Copy | Hit::Paste(_) => {}
        }
    }

    /// Other nodes are picked, or a line: one screen is the workspace's too,
    /// and between two of them the ways are found.
    fn picked_now(&mut self, cx: &mut Cx<'_, '_>) {
        self.old = true;
        self.route = None;
        self.edge = self.view.wire.and_then(|end| self.sheet.link(end));
        if let Some(link) = self.edge {
            return self.pick_link(cx, link);
        }
        cx.app.menus.flow_button = None;
        self.order.retain(|n| self.view.picked.contains(n));
        let new: Vec<u32> = self.view.picked.iter().copied().filter(|n| !self.order.contains(n)).collect();
        self.order.extend(new);
        match self.order[..] {
            [one] => {
                if let What::Screen(n) = what(one) {
                    self.view.fit(true);
                    self.tell(cx, n);
                }
            }
            [a, b] => {
                if let (What::Screen(a), What::Screen(b)) = (what(a), what(b)) {
                    self.go(a, b);
                }
            }
            _ => {}
        }
    }

    fn pick_link(&mut self, cx: &mut Cx<'_, '_>, link: usize) {
        self.route = None;
        let from = self.graph.links[link].from;
        self.old = true;
        self.order = vec![node_of(from)];
        self.view.pick([node_of(from)]);
        self.view.fit(true);
        if sheet::conditional(&self.graph, link) {
            self.expanded.insert(from);
        }
        if let Some(front) = self.graph.screens[from].front() {
            self.seen = Some(front.clone());
            cx.app.menus_pick(front);
        }
        cx.app.menus.flow_button = Some(self.graph.links[link].port().to_owned());
        self.edge = Some(link);
        self.unfold(self.graph.screens[self.graph.links[link].from].area);
        self.view.wire = self.sheet.end(link).and_then(|end| self.sheet.known(end));
        cx.show_pane("properties");
    }

    /// An arrow key: right along the first line out, left to what opens it,
    /// up and down to the next node there.
    fn step(&mut self, cx: &mut Cx<'_, '_>, by: [i8; 2]) {
        let from = self.order.last().copied().or_else(|| self.graph.at("game:6").map(node_of));
        let Some(from) = from else { return };
        let to = match (what(from), by) {
            (What::Screen(n), [1, 0]) => self.graph.buttons(n).find_map(|(_, l)| if let crate::app::ui_flow::To::Screen(to) = l.to { Some(to) } else { None }).filter(|to| *to != n),
            (What::Screen(n), [-1, 0]) => self.graph.openers(n).map(|(_, l)| l.from).find(|from| *from != n),
            _ => None,
        };
        if let Some(n) = to {
            return self.pick(cx, n);
        }
        match self.sheet.beside(from, by).map(|id| (id, what(id))) {
            Some((_, What::Screen(n))) => self.pick(cx, n),
            Some((id, What::Area(_))) => {
                self.order = vec![id];
                self.view.pick([id]);
                self.view.fit(true);
            }
            None => {}
        }
    }

    /// Sends the button of `link` to the screen `to`, and picks the one it is
    /// on.
    fn send(&mut self, cx: &mut Cx<'_, '_>, link: usize, to: String) {
        let l = &self.graph.links[link];
        let (from, screen, id) = (l.from, self.graph.screens[l.from].id.clone(), l.port().to_owned());
        self.tell(cx, from);
        cx.actions.push(Action::UiEdit(EditAction::SetOpen { screen, id, to }));
    }

    /// Opens the list of screens for the button of `link`, or says why not.
    fn choose(&mut self, ui: &Ui, link: usize) {
        if let Some(why) = self.graph.links[link].fixed() {
            return self.say(ui, why);
        }
        self.sending = Some(link);
        self.typed.clear();
        menu::open_here(ui, SEND);
    }

    /// Why a line can't go where it is held, or the way that is lit.
    fn glass(&mut self, ui: &Ui, top: [f32; 2]) {
        if self.said.as_ref().is_some_and(|(_, since)| ui.time() - since > SAID) {
            self.said = None;
        }
        if let Some(why) = self.view.why.as_ref().or(self.said.as_ref().map(|(words, _)| words)) {
            on_glass(ui, "menu-flow-why", top, Some(Level::Info), &[(why.as_str(), t::TEXT)]);
            crate::perf::keep_drawing("menu-flow");
        } else if let Some(route) = &self.route {
            let trail = self.trail(route, route.on);
            let count = match (route.found.ways.len(), route.found.more) {
                (0, _) => String::new(),
                (n, false) => format!("{} of {n}", route.on + 1),
                (n, true) => format!("{} of the {n} shortest", route.on + 1),
            };
            on_glass(ui, "menu-flow-way", top, None, &[(trail.as_str(), t::TEXT), (count.as_str(), t::DIM)]);
        }
    }

    /// A way as the names it goes through.
    fn trail(&self, route: &Route, way: usize) -> String {
        let name = |n: usize| self.graph.screens[n].name.as_str();
        let Some(way) = route.found.ways.get(way) else {
            return format!("No way from {} to {}", name(route.from), name(route.to));
        };
        std::iter::once(name(route.from)).chain(way.iter().map(|s| name(s.to))).collect::<Vec<_>>().join(" \u{203a} ")
    }

    pub(super) fn zoom(&self) -> f32 {
        self.view.zoom()
    }

    pub(super) fn selection(&self) -> Option<String> {
        let (from, to) = if let Some(route) = &self.route {
            (route.from, route.to)
        } else {
            let link = &self.graph.links[self.edge?];
            let crate::app::ui_flow::To::Screen(to) = link.to else { return None };
            (link.from, to)
        };
        Some(format!("{} to {}", self.graph.screens[from].name, self.graph.screens[to].name))
    }

    /// The view's own part of the bar.
    pub(crate) fn tools(&mut self, cx: &mut Cx<'_, '_>, lead: impl Fn(&mut Cx<'_, '_>)) {
        let ui = cx.ui;
        self.follow(cx.app);
        let count = self.found.len();
        let words = format!("Checks  {count}");
        let does = format!("{count} things to look at: screens nothing opens, those with no way back, and presses nobody has read");
        let checks = Button::new("menu-flow-checks", &words, &does)
            .icon(if count == 0 { Icon::Done } else { Icon::Warning }).beside_field();
        let export = Button::new("menu-flow-export", "Export", "Writes the map to a file").icon(Icon::Upload).beside_field();
        let right = checks.natural(ui) + bar::NEXT + export.natural(ui);
        bar::tools(ui, "menu-flow-more", cx.room[0], right, |end, _| match end {
            bar::End::Left => {
                lead(cx);
                bar::centred(ui, size::SEARCH, || {
                    let tip = Tip::new("Find a screen", "Lights the screens with these words. Return goes to the next one, in any area").key(Bound::Own("Return"));
                    if field::search(ui, "menu-flow-find", tip, "Find a screen", &mut self.find, FIND_W) {
                        self.finding = !self.find.trim().is_empty();
                    }
                });
                self.finding &= !ui.is_mouse_clicked(MouseButton::Left);
                if self.finding && enter(ui) {
                    self.find_next(cx);
                }
                bar::gap(ui);
                if Tool::new("menu-flow-fit", Icon::Fit, "Fit", "Brings what is picked into sight, or the whole map").key(Bound::Focused("F")).show(ui) {
                    self.view.fit(true);
                }
                bar::next(ui);
                let all = AREAS.len() - 1 <= self.open.len();
                let (name, does) = if all { ("Fold", "Keeps the main menu and the selected area open") } else { ("Unfold", "Opens every area and shows every button") };
                if Tool::new("menu-flow-fold", if all { Icon::Folder } else { Icon::FolderOpen }, name, does).show(ui) {
                    self.open = if all { FIRST.map(area).into() } else { (0..AREAS.len()).collect() };
                    self.expanded.clear();
                    if let Some(n) = self.source() {
                        self.open.insert(self.graph.screens[n].area);
                    }
                    self.moved.clear();
                    self.old = true;
                    self.view.fit(false);
                }
                bar::next(ui);
                if Tool::new("menu-flow-tidy", Icon::Sort, "Tidy", "Puts what was dragged back in its column").off(self.moved.is_empty().then_some("Nothing was dragged")).show(ui) {
                    self.moved.clear();
                    self.old = true;
                }
            }
            bar::End::Right => {
                if bar::centred(ui, size::field(), || checks.show(ui)) {
                    menu::open_below(ui, FOUND, false);
                }
                bar::next(ui);
                if bar::centred(ui, size::field(), || export.show(ui)) {
                    menu::open_below(ui, OUT, false);
                }
            }
        });
        if let Some(_list) = menu::popup(ui, FOUND) {
            self.findings(cx);
        }
        if let Some(_list) = menu::popup(ui, OUT) {
            if MenuRow::new("menu-flow-svg", "As a picture\u{2026}").icon(Icon::Picture).does("What is unfolded now, as an SVG: names and lines, without the game's pictures").show(ui) {
                self.lay();
                let fit = |words: &str| crate::ui::kit::words::fit(ui, words, crate::ui::kit::graph::SCREEN_WIDTH - 2.0 * space::EDGE);
                write(cx.app, "menu-flow.svg", "SVG picture", export::svg(&self.sheet, fit));
            }
            if MenuRow::new("menu-flow-json", "As JSON\u{2026}").icon(Icon::Script).does("Every screen and every link, with where each was read").show(ui) {
                write(cx.app, "menu-flow.json", "JSON", format!("{:#}\n", self.graph.json()));
            }
        }
    }

    /// Goes to the next screen with the words that are typed.
    fn find_next(&mut self, cx: &mut Cx<'_, '_>) {
        let words = self.find.trim().to_lowercase();
        if words.is_empty() {
            return;
        }
        let fits: Vec<usize> = self.graph.screens.iter().enumerate().filter(|(_, s)| s.name.to_lowercase().contains(&words) || s.id.contains(&words)).map(|(n, _)| n).collect();
        let now = self.order.first().copied();
        let next = fits.iter().find(|n| now.is_some_and(|now| node_of(**n) > now) && self.order.len() == 1).or(fits.first()).copied();
        match next {
            Some(n) => self.pick(cx, n),
            None => self.say(cx.ui, format!("No screen is called \u{201c}{}\u{201d}", self.find.trim())),
        }
    }

    fn findings(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut to = None;
        let rows = (self.found.len() + check::Wrong::ALL.len()).clamp(1, LIST_ROWS);
        scroll(ui, "##menu-flow-findings", [LIST_W * 1.6, rows as f32 * size::dialog_row()], || {
            if self.found.is_empty() {
                menu::group(ui, "Nothing is wrong");
            }
            for what in check::Wrong::ALL {
                let mut here = self.found.iter().enumerate().filter(|(_, f)| f.what == what).peekable();
                if here.peek().is_some() {
                    menu::group(ui, what.words());
                }
                for (n, f) in here {
                    let icon = if what.error() { Icon::Error } else { Icon::Warning };
                    if MenuRow::new(&format!("menu-flow-found-{n}"), &f.text).icon(icon).does("Goes to it").show(ui) {
                        to = Some((f.screen, f.link));
                    }
                }
            }
        });
        match to {
            Some((_, Some(link))) => self.pick_link(cx, link),
            Some((screen, None)) => self.pick(cx, screen),
            None => {}
        }
    }

    fn menus(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut choose = None;
        if let Some(_menu) = menu::popup(ui, MENU)
            && let Some(on) = self.menu
        {
            match on {
                On::Node(id) => match what(id) {
                    What::Screen(n) => self.screen_menu(cx, n),
                    What::Area(a) => {
                        if MenuRow::new("flow-unfold", "Unfold").icon(Icon::FolderOpen).show(ui) {
                            self.unfold(a);
                        }
                    }
                },
                On::Wire(_) => choose = self.wire_menu(cx),
                On::Sheet => {
                    if MenuRow::new("flow-fit", "Fit the whole map").icon(Icon::Fit).show(ui) {
                        self.view.fit(false);
                    }
                    if MenuRow::new("flow-unfold-all", "Unfold every area").icon(Icon::FolderOpen).show(ui) {
                        self.open = (0..AREAS.len()).collect();
                        self.old = true;
                    }
                }
            }
        }
        if let Some(link) = choose {
            self.choose(ui, link);
        }
        self.list_here(cx);
    }

    /// The list of screens for a button, where it was asked for.
    fn list_here(&mut self, cx: &mut Cx<'_, '_>) {
        if let Some(_list) = menu::here(cx.ui, SEND)
            && let Some(link) = self.sending
        {
            self.send_list(cx, link);
        }
    }

    fn screen_menu(&mut self, cx: &mut Cx<'_, '_>, n: usize) {
        let ui = cx.ui;
        let place = self.graph.screens[n].shut();
        if MenuRow::new("flow-design", "Open in Design").icon(Icon::Open).key(Bound::Own("Double click")).off(place).show(ui) {
            self.open_in_design(cx, n);
        }
        self.in_game_row(cx, n);
        menu::rule(ui);
        let start = self.graph.at(crate::app::ui_flow::START).filter(|s| *s != n);
        if MenuRow::new("flow-from-start", "Ways here from the start").icon(Icon::Path).off(start.is_none().then_some("It is the start")).show(ui)
            && let Some(start) = start
        {
            self.go(start, n);
            self.show_way(true);
        }
        let menu = self.graph.at("game:6").filter(|s| *s != n);
        if MenuRow::new("flow-from-menu", "Ways here from the main menu").icon(Icon::Path).off(menu.is_none().then_some("It is the main menu")).show(ui)
            && let Some(menu) = menu
        {
            self.go(menu, n);
            self.show_way(true);
        }
        menu::rule(ui);
        let area = self.graph.screens[n].area;
        if MenuRow::new("flow-fold", &format!("Fold {}", AREAS[area].1)).icon(Icon::Folder).show(ui) {
            self.open.remove(&area);
            self.old = true;
        }
        let of = self.graph.screens[n].tag.clone().unwrap_or_else(|| self.graph.screens[n].id.clone());
        if MenuRow::new("flow-copy", "Copy its name").icon(Icon::Duplicate).does("Puts it on the clipboard").show(ui) {
            crate::ui::interact::set_system_text(ui, &of);
        }
    }

    /// The menu of a line. The link to choose a screen for.
    fn wire_menu(&mut self, cx: &mut Cx<'_, '_>) -> Option<usize> {
        let ui = cx.ui;
        let Some(link) = self.menu_link else {
            menu::group(ui, "Several links of a folded area");
            return None;
        };
        let why = self.graph.links[link].fixed();
        let send = MenuRow::new("flow-send", "Send it elsewhere\u{2026}").icon(Icon::Link).off(why.as_deref()).show(ui);
        if let Some(was) = self.graph.links[link].was {
            let does = self.graph.at(was).map_or(was, |n| self.graph.screens[n].name.as_str());
            if MenuRow::new("flow-reset", "Send it where the game does").icon(Icon::Back).does(does).show(ui) {
                self.send(cx, link, was.to_owned());
            }
        }
        if let crate::app::ui_flow::To::Screen(to) = self.graph.links[link].to {
            if MenuRow::new("flow-follow", "Go where it goes").icon(Icon::Forward).show(ui) {
                self.pick(cx, to);
            }
            self.in_game_row(cx, to);
        }
        send.then_some(link)
    }

    /// Opens screen `n` in the game that runs.
    fn in_game_row(&self, cx: &mut Cx<'_, '_>, n: usize) {
        let screen = &self.graph.screens[n];
        let off = cx.app.flow_open_off(screen);
        if MenuRow::new("flow-in-game", "Open it in the game").icon(Icon::Play).does(&screen.name).off(off.as_deref()).show(cx.ui) {
            cx.actions.push(Action::Menus(MenusAction::InGame(screen.id.clone())));
        }
    }

    /// The screens the button of `link` can go to under a search, and a new
    /// one by the words that are typed.
    fn send_list(&mut self, cx: &mut Cx<'_, '_>, link: usize) {
        let ui = cx.ui;
        let opening = ui.is_window_appearing();
        let search = field::Search {
            id: "menu-flow-to",
            tip: Tip::new("Find a screen", "Return chooses the first matching destination").key(Bound::Focused("Return")),
            hint: "A screen, or the title of a new one",
            width: LIST_W,
            count: "",
        };
        search.input(ui, &mut self.typed, &mut false, opening, dear_imgui_rs::InputTextFlags::empty());
        let enter = !opening && field::returned(ui);
        let title = self.typed.trim().to_owned();
        let words = title.to_lowercase();
        let (mut to, mut new) = (None, false);
        let graph = self.graph.clone();
        let fits: Vec<usize> = (0..graph.screens.len()).filter(|n| graph.screens[*n].name.to_lowercase().contains(&words) && sends(&graph, link, *n).is_ok()).collect();
        let rows = (fits.len() + 1).clamp(1, LIST_ROWS);
        let from = &graph.screens[graph.links[link].from].id;
        scroll(ui, "##menu-flow-screens", [LIST_W, rows as f32 * size::dialog_row()], || {
            let name = crate::app::ui_flow::named_new(from, &title);
            let (said, does) = if title.is_empty() { ("New screen here\u{2026}".to_owned(), String::new()) } else { (format!("New screen \u{201c}{title}\u{201d}"), format!("Makes {name} in the package, and sends the button there")) };
            let off = new_off(&graph, link, &title);
            new = MenuRow::new("menu-flow-new", &said).does(&does).icon(Icon::New).off(off.as_deref()).show(ui);
            for (i, n) in fits.iter().enumerate() {
                let s = &graph.screens[*n];
                if MenuRow::new(&format!("menu-flow-to-{}", s.id), &s.name).does(&s.id).icon(sheet::icon(s.kind)).show(ui) || (enter && i == 0 && !title.is_empty()) {
                    to = Some(s.id.clone());
                }
            }
        });
        if let Some(to) = to {
            ui.close_current_popup();
            self.send(cx, link, to);
        } else if new {
            ui.close_current_popup();
            let from = (from.clone(), graph.links[link].port().to_owned());
            self.tell(cx, graph.links[link].from);
            let name = crate::app::ui_flow::named_new(&from.0, &title);
            cx.actions.push(Action::UiEdit(EditAction::NewScreen { name, title, from: Some(from) }));
        }
    }
}

/// Why no new screen can be made for the button of `link`.
fn new_off(graph: &Graph, link: usize, title: &str) -> Option<String> {
    if !cfg!(feature = "native") {
        return Some("A new screen is a file of ick's own content, which h2studio on a Mac writes".to_owned());
    }
    if title.is_empty() {
        return Some("Type its title in the box above first".to_owned());
    }
    let link = &graph.links[link];
    let name = crate::app::ui_flow::named_new(&graph.screens[link.from].id, title);
    if graph.at(&name).is_some() {
        return Some(format!("{name} is a screen already"));
    }
    link.site.as_ref().and_then(|site| sites::takes(&graph.screens[link.from].id, site, &name).err())
}

/// Writes `text` where the owner says.
#[cfg(feature = "native")]
fn write(app: &mut App, name: &str, kind: &str, text: String) {
    let end = name.rsplit('.').next().unwrap_or_default();
    let Some(file) = crate::ui::file_dialog::FileDialog::new().set_title("Export the menu flow").add_filter(kind, &[end]).set_file_name(name).save_file() else { return };
    match std::fs::write(&file, text) {
        Ok(()) => app.info(format!("wrote {}", file.display())),
        Err(e) => app.error(format!("{}: {e}", file.display())),
    }
}

/// Hands `text` to the visitor.
#[cfg(not(feature = "native"))]
fn write(app: &mut App, name: &str, _kind: &str, text: String) {
    app.download_file(name, text.into_bytes());
}

#[cfg(test)]
mod tests;
