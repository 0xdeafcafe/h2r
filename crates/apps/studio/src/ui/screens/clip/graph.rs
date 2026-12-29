//! Routes between states in the animation graph, read from the same
//! document that supplies the clips and their properties.

use std::collections::{BTreeMap, BTreeSet};

use anim_edit::graph::{CHANGE_POINTS, Clip, ClipRef, ClipType, Edit, Graph, LINK_NONE, Pick, Place, Set, Type, What};
use dear_imgui_rs::{Key, StyleVar, Ui};
use map::TagId;

use super::Shown as ShownClip;
use super::super::model::parts::{property, words_in};
use super::super::parts::fact;
use super::super::rig::Bands;
use crate::app::{Action, App, anim::{bench::ClipPage, find::event_words}, shell::Dest};
use crate::ui::kit::{bar, button};
use crate::ui::kit::feedback;
use crate::ui::kit::field::{Combo, Shown};
use crate::ui::kit::graph::{Canvas, Dot, End, Group, Hit, Node, View, Wire};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Column};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::shell::Cx;

const PICK_WIDTH: f32 = size::COMBO_MIN;
pub(super) const PROPERTIES_HEIGHT: f32 = size::DIALOG_WIDTH;
pub(super) const LIST_HEIGHT: f32 = size::FORM_LABEL_W;

/// The node the ways he runs are folded into: no state has this number.
const RUNS: u32 = u32::MAX;
/// From one node to the next, across and down.
const STEP: [f32; 2] = [198.0, 116.0];

pub(super) const MODES: [(&str, &str); 3] = [
    ("Clip", "Edit a single clip"),
    ("Graph", "See the ways between states"),
    ("Table", "List the transitions and their clips"),
];

pub(super) struct Routes {
    set: [usize; 3],
    view: View,
    picked: Option<usize>,
    bands: Bands,
    /// The ways he runs are one node.
    runs_folded: bool,
    /// Where nodes were dragged to, by state.
    moved: BTreeMap<u32, [f32; 2]>,
    joining: Option<(u32, Option<u32>)>,
    /// The way just made, picked once the graph holds it.
    made: Option<(u32, u32)>,
    pub(super) unavailable: Option<&'static str>,
    mode: usize,
    /// The clip the set was chosen for.
    of: Option<usize>,
}

impl Default for Routes {
    fn default() -> Self {
        Self { set: [0; 3], view: View::walking(), picked: None, bands: Bands::default(), runs_folded: false, moved: BTreeMap::new(), joining: None, made: None, unavailable: None, mode: 0, of: None }
    }
}

struct Route {
    from: u32,
    to: u32,
    destination: String,
    clip: ClipRef,
    /// The moment of the clip being left it is tied to.
    link: u8,
}

#[derive(Default)]
struct Network {
    names: BTreeMap<String, u32>,
    states: Vec<(String, ClipRef)>,
    routes: Vec<Route>,
}

impl Network {
    fn state(&mut self, name: String, clip: ClipRef) -> u32 {
        if let Some(&id) = self.names.get(&name) {
            return id;
        }
        let id = self.states.len() as u32;
        self.names.insert(name.clone(), id);
        self.states.push((name, clip));
        id
    }

    fn read(kind: &Type, mode: &str) -> Self {
        let mut net = Self::default();
        for action in &kind.actions {
            net.state(action.name.clone(), action.clip);
        }
        for start in &kind.transitions {
            let from = net.state(start.state.clone(), ClipRef::NONE);
            for end in &start.to {
                let name = if end.mode.is_empty() || end.mode == mode {
                    end.state.clone()
                } else {
                    format!("{}: {}", end.mode, end.state)
                };
                let to = net.state(name, ClipRef::NONE);
                let effect_mode = if end.mode.is_empty() { mode } else { &end.mode };
                let destination = format!("{effect_mode}:{}", end.state);
                net.routes.push(Route { from, to, destination, clip: end.clip, link: end.link });
            }
        }
        net
    }

    /// The states of running one way or another, when there is more than one.
    fn runs(&self) -> Vec<u32> {
        let runs = self.states.iter().enumerate().filter(|(_, (name, _))| name.starts_with("move_"));
        let runs: Vec<_> = runs.map(|(i, _)| i as u32).collect();
        if runs.len() > 1 { runs } else { Vec::new() }
    }

    fn destination<'a>(&'a self, id: u32, mode: &'a str) -> (&'a str, &'a str) {
        let name = &self.states[id as usize].0;
        name.split_once(": ").unwrap_or((mode, name))
    }

    fn can_join(&self, graph: &Graph, set: &Set, from: u32, to: u32) -> Result<(), String> {
        if [from, to].iter().any(|id| *id as usize >= self.states.len()) {
            return Err("Open Move to join one of the ways he runs".into());
        }
        let source = &self.states[from as usize].0;
        let (mode, name) = self.destination(to, &set.mode);
        let target = Set::new(mode, &set.class, &set.kind);
        if from == to {
            return Err("Choose a different state".into());
        }
        if graph.find(set, false, source).is_none() {
            return Err("This state cannot start a transition in this set".into());
        }
        if graph.find(&target, false, name).is_none() {
            return Err("There is no action for this state in this set".into());
        }
        if self.routes.iter().any(|route| route.from == from && route.to == to) {
            return Err("These states already have a way between them".into());
        }
        Ok(())
    }
}

impl Routes {
    pub(super) fn showing(&self) -> bool {
        self.mode != 0
    }

    pub(super) fn mode(&self) -> usize {
        self.mode
    }

    pub(super) fn show(&mut self, mode: usize) {
        self.mode = mode;
        self.joining = None;
        if mode == 0 {
            self.unavailable = None;
        }
        self.view.fit(false);
    }

    /// Goes to the set that plays clip `clip` when another one is picked, so
    /// that the ways shown are its own. A set that has it stays, and so does
    /// one that is chosen on the bar.
    pub(super) fn follow(&mut self, graph: &Graph, clip: Option<usize>) {
        if !self.showing() || self.of == clip {
            return;
        }
        self.of = clip;
        let Some(clip) = clip else { return };
        if self.scope(graph).is_some_and(|(.., kind)| kind.has(|c| c.local() == Some(clip))) {
            return;
        }
        if let Some(at) = graph.set_of(clip) {
            self.set = at;
            self.start_over();
        }
    }

    /// Another set: nothing of the last one is picked or moved.
    fn start_over(&mut self) {
        self.view = View::walking();
        self.moved.clear();
        self.picked = None;
        self.joining = None;
        self.unavailable = None;
    }

    fn scope<'a>(&self, graph: &'a Graph) -> Option<(&'a str, &'a str, &'a Type)> {
        let at = |n: usize, len: usize| self.set[n].min(len.saturating_sub(1));
        let mode = graph.modes.get(at(0, graph.modes.len()))?;
        let class = mode.classes.get(at(1, mode.classes.len()))?;
        let kind = class.types.get(at(2, class.types.len()))?;
        Some((&mode.name, &class.name, kind))
    }

    pub(super) fn counts(&self, graph: &Graph) -> (usize, usize) {
        let Some((mode, _, kind)) = self.scope(graph) else { return (0, 0) };
        let net = Network::read(kind, mode);
        let clips: BTreeSet<_> = net.states.iter().map(|(_, clip)| *clip)
            .chain(net.routes.iter().map(|route| route.clip))
            .chain(kind.overlays.iter().map(|row| row.clip))
            .filter(|clip| clip.clip >= 0)
            .map(|clip| (clip.graph, clip.clip)).collect();
        (clips.len(), net.routes.len())
    }

    pub(super) fn tools(&mut self, ui: &Ui, graph: &Graph) {
        fn choose(ui: &Ui, id: &str, name: &str, at: &mut usize, names: &[&str]) -> bool {
            *at = (*at).min(names.len().saturating_sub(1));
            let Some(&now) = names.get(*at) else { return false };
            bar::word(ui, name);
            let tip = Tip::new(name, "Choose which part of the animation graph to show");
            let to = Combo::new(id, tip, now, PICK_WIDTH).bar().choose(ui, names, *at);
            bar::gap(ui);
            let Some(to) = to.filter(|to| *to != *at) else { return false };
            *at = to;
            true
        }

        let modes: Vec<_> = graph.modes.iter().map(|m| m.name.as_str()).collect();
        let mut changed = choose(ui, "clip-graph-mode", "Doing", &mut self.set[0], &modes);
        if changed {
            self.set[1..].fill(0);
        }
        if let Some(mode) = graph.modes.get(self.set[0]) {
            let classes: Vec<_> = mode.classes.iter().map(|c| c.name.as_str()).collect();
            if choose(ui, "clip-graph-class", "Holding", &mut self.set[1], &classes) {
                self.set[2] = 0;
                changed = true;
            }
            if let Some(class) = mode.classes.get(self.set[1]) {
                let kinds: Vec<_> = class.types.iter().map(|k| k.name.as_str()).collect();
                changed |= choose(ui, "clip-graph-type", "Which", &mut self.set[2], &kinds);
            }
        }
        if changed {
            self.start_over();
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, graph: &Graph) {
        let Some((mode, class, kind)) = self.scope(graph) else {
            feedback::empty(cx.ui, "clip-graph-empty", Icon::Film, "No states in this graph", "", None, cx.room);
            return;
        };
        let net = Network::read(kind, mode);
        if self.mode == 2 {
            self.table(cx, graph, &net);
            return;
        }
        // Name storage outlives the canvas and its tooltips.
        let labels: Vec<_> = net.states.iter().map(|(name, clip)| {
            local(graph, *clip).map_or_else(|| name.clone(), |c| format!("{name} · {}", c.frames))
        }).collect();
        let runs = net.runs();
        let folded = self.runs_folded && !runs.is_empty();
        let node_of = |state: u32| if folded && runs.contains(&state) { RUNS } else { state };
        let dot = |name, does, joined| Dot { name, does, colour: t::LINK, joined, ..Dot::default() };
        let node = |id, name, does| Node {
            id,
            at: self.moved.get(&id).copied().unwrap_or_else(|| place(id, &runs)),
            icon: Icon::Film,
            name,
            does,
            picture: None,
            screen: false,
            middle: false,
            takes: vec![dot("Goes to", "Drop a way from another state here", false)],
            gives: vec![dot("Goes to", "Drag to the state it goes to, or select this state and press Shift+A", false)],
            wrong: None,
            off: false,
        };
        let mut nodes: Vec<_> = labels.iter().enumerate().filter(|(i, _)| node_of(*i as u32) == *i as u32).map(|(i, name)| {
            let inherited = net.states[i].1.graph >= 0 && net.states[i].1.clip >= 0;
            let does = if inherited { "Double click to open the graph this state takes its clip from" } else { "Double click to edit the clip this state plays" };
            node(i as u32, name.as_str(), does)
        }).collect();
        if folded {
            nodes.push(Node { icon: Icon::Folder, ..node(RUNS, "Move", "Any way he runs. Double click to open it") });
        }
        let said: Vec<_> = net.routes.iter().map(|route| lasts(graph, route.clip)).collect();
        // The route of each wire, as those inside a folded group have none.
        let mut ways = Vec::with_capacity(net.routes.len());
        let mut wires = Vec::with_capacity(net.routes.len());
        for (n, r) in net.routes.iter().enumerate() {
            let [a, b] = [r.from, r.to].map(node_of);
            if a == b && a == RUNS {
                continue;
            }
            let mut end = |id: u32, gives: bool| {
                let node = nodes.iter_mut().find(|node| node.id == id).expect("every state has a node");
                let (dots, does) = if gives { (&mut node.gives, "Transition from this state") } else { (&mut node.takes, "Transition to this state") };
                dots.push(dot("", does, true));
                End { node: id, row: dots.len() - 1, gives }
            };
            let (from, to) = (end(a, true), end(b, false));
            wires.push(Wire { from, to, bends: &[], broken: false, words: &said[n] });
            ways.push(n);
        }
        let groups = [Group { name: "Move", note: "any way he runs", nodes: &runs }];
        let groups = if folded || runs.is_empty() { &groups[..0] } else { &groups[..] };
        let set = Set::new(mode, class, &kind.name);
        let joins = |from: End, to: End| {
            if from.row != 0 || to.row != 0 {
                return Err("Drag from one empty dot to the other".into());
            }
            net.can_join(graph, &set, from.node, to.node)
        };
        let area = Area::here(cx.ui, cx.room);
        let canvas = Canvas { id: "clip-graph", nodes: &nodes, wires: &wires, groups, joins: &joins, off: None };
        let key = [("Goes to, with how many frames it takes", t::DIM)];
        for hit in canvas.show_with_key(cx.ui, cx.room, &mut self.view, &key) {
            match hit {
                Hit::Picked => {
                    let wire = self.view.wire;
                    let at = wire.and_then(|end| wires.iter().position(|w| if end.gives { w.from == end } else { w.to == end }));
                    self.picked = at.map(|at| ways[at]);
                    let clip = self.picked.map(|n| net.routes[n].clip).or_else(|| {
                        let id = self.view.picked.first()?;
                        net.states.get(*id as usize).map(|state| state.1)
                    });
                    self.unavailable = None;
                    if let Some(clip) = clip {
                        self.select(cx.app, graph, clip);
                    }
                }
                Hit::Picture(RUNS) => self.runs_folded = false,
                Hit::Picture(id) => {
                    let Some((_, clip)) = net.states.get(id as usize) else { continue };
                    if self.select(cx.app, graph, *clip) {
                        cx.app.anim.bench.page = ClipPage::Clip;
                        self.show(0);
                    } else if let Some(&parent) = usize::try_from(clip.graph).ok().filter(|_| clip.clip >= 0).and_then(|n| graph.parents.get(n)) {
                        match cx.app.shown_tags().tag(TagId(parent)) {
                            Some(_) => cx.actions.push(Action::Go(Dest::Key(format!("tag:{}", TagId(parent))))),
                            None => super::tell(cx.app, Err("This level has no tag for the inherited graph".into())),
                        }
                    }
                }
                Hit::Fold(_) => self.runs_folded = true,
                Hit::Moved { places, .. } => self.moved.extend(places),
                Hit::Join { from, to, was: None } => {
                    self.picked = None;
                    self.joining = Some((from.node, Some(to.node)));
                    cx.show_pane(super::PROPERTIES);
                }
                Hit::Add(_) if self.view.picked.len() == 1 => {
                    let from = *self.view.picked.first().expect("one picked node");
                    if net.states.iter().enumerate().any(|(i, _)| net.can_join(graph, &set, from, i as u32).is_ok()) {
                        self.picked = None;
                        self.joining = Some((from, None));
                        cx.show_pane(super::PROPERTIES);
                    } else {
                        super::tell(cx.app, Err("This state has nowhere else to go in this set".into()));
                    }
                }
                _ => {}
            }
        }
        area.overlay(cx.ui, |area| {
            let marks = crate::ui::kit::marks::Over::new(area.corners().0, area.size());
            marks.count(cx.ui, &format!("{:.0}%", self.view.zoom() * 100.0));
        });
    }

    fn table(&mut self, cx: &mut Cx<'_, '_>, graph: &Graph, net: &Network) {
        let ui = cx.ui;
        let width = cx.room[0] * 0.26;
        let columns = [
            Column { title: "From", width, right: false },
            Column { title: "Goes to", width, right: false },
            Column { title: "Clip", width: 0.0, right: false },
            Column { title: "Lasts", width: size::COMBO_MIN, right: true },
        ];
        let _spacing = ui.push_style_var(StyleVar::ItemSpacing([0.0; 2]));
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        pane.top(size::BAND, |_| row::table_head(ui, "clip-route-head", &columns, None));
        pane.rest().scroll(ui, "##clip-route-list", |column| column.put(|_| {
            for (i, route) in net.routes.iter().enumerate() {
                let clip = local(graph, route.clip);
                let length = clip.map(|c| format!("{} frames", c.frames)).unwrap_or_default();
                let cells = [
                    net.states[route.from as usize].0.as_str(),
                    net.states[route.to as usize].0.as_str(),
                    clip.map_or(why(route.clip), |c| c.name.as_str()),
                    &length,
                ];
                if row::table_row(ui, &format!("clip-route-{i}"), &columns, &cells, self.picked == Some(i), cx.focused, None).clicked {
                    self.picked = Some(i);
                    self.select(cx.app, graph, route.clip);
                }
            }
        }));
    }

    pub(super) fn overlay_count(&self, graph: &Graph) -> usize {
        self.scope(graph).map_or(0, |(_, _, kind)| kind.overlays.len())
    }

    pub(super) fn overlays(&mut self, cx: &mut Cx<'_, '_>, graph: &Graph) {
        let Some((_, _, kind)) = self.scope(graph) else { return };
        let ui = cx.ui;
        let columns = [
            Column { title: "Also plays", width: 132.0, right: false },
            Column { title: "Clip", width: 212.0, right: false },
            Column { title: "Frames", width: 60.0, right: true },
            Column { title: "How", width: 132.0, right: false },
            Column { title: "Feet and moments", width: 168.0, right: false },
            Column { title: "Sounds", width: 0.0, right: false },
        ].map(|mut col| {
            col.width *= (cx.room[0] / 878.0).clamp(0.0, 1.0);
            col
        });
        let _spacing = ui.push_style_var(StyleVar::ItemSpacing([0.0; 2]));
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        pane.top(size::PANE_TOOLS, |_| {
            let tip = Tip::new("Only what is missing", "Show overlays with no clip or an invalid clip reference");
            button::check(ui, "clip-only-missing", &tip, &mut cx.app.anim.bench.only_missing_overlays, false, None);
        });
        pane.top(size::BAND, |_| row::table_labels(ui, &columns));
        let only_missing = cx.app.anim.bench.only_missing_overlays;
        pane.rest().scroll(ui, "##clip-graph-overlays", |column| column.put(|_| {
            let mut shown = false;
            for (i, overlay) in kind.overlays.iter().enumerate() {
                let reference = overlay.clip;
                let clip = local(graph, reference);
                let inherited = reference.clip >= 0
                    && usize::try_from(reference.graph).ok()
                        .and_then(|n| graph.parents.get(n))
                        .is_some_and(|id| cx.app.shown_tags().tag(TagId(*id)).is_some());
                if only_missing && (clip.is_some() || inherited) {
                    continue;
                }
                shown = true;
                let clip_name = clip.map_or_else(
                    || if inherited { "Inherited clip" } else if reference.clip < 0 { "No clip" } else { "Clip unavailable" },
                    |clip| clip.name.as_str(),
                );
                let frames = clip.map(|c| c.frames.to_string()).unwrap_or_default();
                let how = clip.map_or("", |clip| match clip.kind {
                    ClipType::Base => "Whole body",
                    ClipType::Replacement => "In place of",
                    ClipType::Overlay => "On top of the rest",
                    ClipType::Unknown(_) => "Unknown",
                });
                let (moments, sounds) = clip.map(|clip| overlay_events(cx.app, graph, clip)).unwrap_or_default();
                let cells = [overlay.name.as_str(), clip_name, &frames, how, &moments, &sounds];
                let selected = reference.local().is_some_and(|n| cx.app.anim.bench.clip == ShownClip::Retail(n));
                let id = format!("clip-graph-overlay-{i}");
                if row::table_row_with(ui, &id, Some(Icon::Film), &columns, &cells, selected, cx.focused, None).clicked {
                    self.picked = None;
                    if inherited || clip.is_some() {
                        self.select(cx.app, graph, reference);
                    } else {
                        self.unavailable = Some(if reference.clip < 0 { "No clip" } else { "Clip unavailable" });
                    }
                }
            }
            if !shown {
                let empty = if only_missing { "No overlays are missing a clip" } else { "This set has no overlays" };
                crate::ui::kit::words::muted(ui, empty);
            }
        }));
    }

    pub(super) fn properties(&mut self, cx: &mut Cx<'_, '_>, graph: &Graph) -> bool {
        let Some((mode, class, kind)) = self.scope(graph) else { return false };
        let set = Set::new(mode, class, &kind.name);
        let net = Network::read(kind, mode);
        let ui = cx.ui;
        if let Some((from, to)) = self.joining {
            if ui.is_key_pressed(Key::Escape) && !ui.is_popup_open("##clip-route-name-list") {
                self.joining = None;
                return false;
            }
            if net.states.get(from as usize).is_none() {
                self.joining = None;
                return false;
            }
            if let Some(to) = to {
                if net.states.get(to as usize).is_none() {
                    self.joining = None;
                    return false;
                }
                let source = &net.states[from as usize].0;
                let (mode, target) = net.destination(to, &set.mode);
                let title = format!("{source} to {target}");
                if self.bands.show(ui, "clip-graph-route", "Goes through", &title, true)
                    && let Some(n) = route_clip(ui, graph, ClipRef::NONE)
                {
                    let edit = Edit::AddTransition {
                        from: source.clone(), to: format!("{mode}:{target}"), set, clip: Pick::Index(n), link: 0,
                    };
                    if self.edit_route(cx.app, edit, Some(n as usize)) {
                        self.joining = None;
                        self.made = Some((from, to));
                    }
                }
            } else {
                let options: Vec<_> = net.states.iter().enumerate()
                    .filter(|(i, _)| net.can_join(graph, &set, from, *i as u32).is_ok())
                    .map(|(i, (name, _))| (i as u32, name.as_str())).collect();
                let names: Vec<_> = options.iter().map(|(_, name)| *name).collect();
                let tip = Tip::new("Goes to", "Choose the destination of this transition");
                property(ui, "clip-route-to-row", tip, "", None, |width| {
                    if let Some(n) = Combo::new("clip-route-to", tip, "Choose a state", width).choose(ui, &names, names.len()) {
                        self.joining = Some((from, Some(options[n].0)));
                    }
                });
            }
            return true;
        }
        if let Some((from, to)) = self.made.take() {
            self.picked = net.routes.iter().position(|route| (route.from, route.to) == (from, to));
        }
        let Some(route) = self.picked.and_then(|n| net.routes.get(n)) else { return false };
        let [from, to] = [route.from, route.to].map(|n| net.states[n as usize].0.as_str());
        let at = Place { set: set.to_string(), state: Some(from.to_owned()), to: Some(route.destination.clone()), ..Place::default() };
        let clip = local(graph, route.clip);
        let title = format!("{from} to {to}");
        if self.bands.show(ui, "clip-graph-route", "Goes through", &title, true) {
            if let Some(n) = route_clip(ui, graph, route.clip) {
                self.edit_route(cx.app, Edit::Play { at: at.clone(), clip: Pick::Index(n) }, Some(n as usize));
            }
            if let Some(clip) = clip {
                fact(ui, "clip-graph-route-length", "Lasts", "How long this clip takes", &format!("{} frames", clip.frames));
            }
        }
        if self.bands.show(ui, "clip-graph-starts", "Starts", "", true) {
            self.starts(ui, cx.app, graph, &net, route, at);
        }
        let there = net.destination(route.to, mode).1;
        if self.bands.show(ui, "clip-graph-joins", "Joins", "", true) {
            joins(ui, there);
        }
        let Some(index) = route.clip.local().filter(|&index| index < graph.clips.len()) else { return true };
        let travel = cx.app.clip_showing().filter(|shown| shown.retail() == Some(index))
            .and_then(|shown| cx.app.clip_steps(&shown).ok());
        let moves = travel.as_ref().map_or_else(|| "does not read".to_owned(), |steps| crate::app::anim::sheet::moves_words(steps));
        if self.bands.show(ui, "clip-graph-moves", "Moves him", &moves, false) {
            fact(ui, "clip-graph-travel", "Travel", "Travel over the whole transition clip", &moves);
        }
        let uses = graph.uses(index);
        let classes: BTreeSet<_> = uses.iter().filter_map(|row| {
            let (scope, _) = row.words.split_once(' ')?;
            let other = scope.split(':').nth(1)?;
            (!other.is_empty() && other != class).then_some(other)
        }).collect();
        let classes = if classes.is_empty() { "none".into() } else { classes.into_iter().collect::<Vec<_>>().join(", ") };
        if self.bands.show(ui, "clip-graph-same", "Same in", &classes, false) {
            fact(ui, "clip-graph-other-classes", "Holding", "Other weapon classes that use this clip", &classes);
        }
        true
    }

    /// When the game takes the way, and what of the clip it leaves it waits for.
    fn starts(&mut self, ui: &Ui, app: &mut App, graph: &Graph, net: &Network, route: &Route, at: Place) {
        let from = &net.states[route.from as usize];
        let to = net.states[route.to as usize].0.as_str();
        let does = "The game asks for a state, and this way is what it plays on the way there. A graph holds no other condition";
        fact(ui, "clip-graph-when", "When", does, &format!("He is told to {to}"));
        let tip = Tip::new("Waits for", "A moment of the clip he leaves. The game takes this way at that moment or up to two frames before it, and at any time when it waits for nothing");
        let names: Vec<_> = std::iter::once("Nothing".to_owned()).chain(CHANGE_POINTS.map(event_words)).collect();
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        let now = usize::from(route.link);
        let odd = format!("Link {now}");
        let mut next = None;
        property(ui, "clip-route-waits-row", tip, "", None, |width| {
            next = Combo::new("clip-route-waits", tip, names.get(now).copied().unwrap_or(&odd), width)
                .choose(ui, &names, now).filter(|&n| n != now);
        });
        if let Some(link) = next.and_then(|n| u8::try_from(n).ok()) {
            self.edit_route(app, Edit::Link { at, link }, None);
        }
        let leaves = local(graph, from.1);
        if route.link != LINK_NONE && let Some(leaves) = leaves {
            words_in(ui, &waits_words(&leaves.name, &leaves.change_frames(route.link)));
        }
    }

    /// `clip` is shown once the edit is made, or what is shown stays.
    fn edit_route(&mut self, app: &mut App, edit: Edit, clip: Option<usize>) -> bool {
        let Some(tag) = app.clip_graph() else { return false };
        let done = app.edit_anim_graph(tag, &[edit]).map(|words| words.join(". "));
        let changed = done.is_ok();
        if changed && let Some(clip) = clip {
            app.clip_follow(tag);
            app.clip_pick(ShownClip::Retail(clip));
            self.unavailable = None;
        }
        app.anim.bench.said = Some(done);
        changed
    }

    fn select(&mut self, app: &mut App, graph: &Graph, clip: ClipRef) -> bool {
        let index = clip.local().filter(|n| graph.clips.get(*n).is_some());
        self.unavailable = index.is_none().then(|| why(clip));
        let Some(index) = index else { return false };
        app.clip_pick(ShownClip::Retail(index));
        true
    }
}

/// Where a state starts on the sheet: the ways he runs stand together at the
/// right, and the rest in rows.
fn place(id: u32, runs: &[u32]) -> [f32; 2] {
    let grid = |n: usize, across: usize| [(n % across) as f32 * STEP[0], (n / across) as f32 * STEP[1]];
    if runs.is_empty() {
        return grid(id as usize, 4);
    }
    let right = 3.0 * STEP[0] + 40.0;
    if id == RUNS {
        return [right, 0.0];
    }
    if let Some(n) = runs.iter().position(|run| *run == id) {
        let [x, y] = grid(n, 2);
        return [right + x, y];
    }
    grid(id as usize - runs.iter().filter(|run| **run < id).count(), 3)
}

/// How many frames a way takes, as its line says it.
fn lasts(graph: &Graph, clip: ClipRef) -> String {
    match local(graph, clip) {
        Some(clip) => clip.frames.to_string(),
        None if clip.clip < 0 => "now".to_owned(),
        None => String::new(),
    }
}

/// Where in the clip he leaves the game can take a way that waits.
fn waits_words(clip: &str, frames: &[i16]) -> String {
    let at: Vec<_> = frames.iter().map(i16::to_string).collect();
    match at.as_slice() {
        [] => format!("{clip} never gets to it, so this way is not taken. Add the moment on its timeline."),
        [one] => format!("{clip} gets to it at frame {one}."),
        [first @ .., last] => format!("{clip} gets to it at frames {} and {last}.", first.join(", ")),
    }
}

/// What the game settles by itself where the way ends.
fn joins(ui: &Ui, there: &str) {
    let name = format!("{there} at");
    for (id, name, shown, why) in [
        ("clip-graph-joins-at", name.as_str(), "Its first frame", "The game starts a clip at its first frame, and a graph has nowhere to say another"),
        ("clip-graph-joins-on", "On", "Either foot", "The game does not look at his feet where a way ends. Have the way wait for a moment to choose the foot it leaves on"),
    ] {
        let tip = Tip::new(name, why);
        property(ui, id, tip, "", Some(why), |width| {
            let field = format!("{id}-field");
            Shown { off: Some(why), ..Shown::new(&field, tip, shown, width) }.show(ui);
        });
    }
}

fn route_clip(ui: &Ui, graph: &Graph, current: ClipRef) -> Option<i16> {
    let names: Vec<_> = graph.clips.iter().map(|clip| clip.name.as_str()).collect();
    let tip = Tip::new("Clip", "Choose the clip played during this transition");
    let picked = current.local().unwrap_or(names.len());
    let showing = local(graph, current).map_or(why(current), |clip| clip.name.as_str());
    let mut next = None;
    property(ui, "clip-route-clip-row", tip, "", None, |width| {
        next = Combo::new("clip-route-name", tip, showing, width)
            .off(names.is_empty().then_some("This graph has no clips"))
            .choose(ui, &names, picked).filter(|&n| n != picked).and_then(|n| i16::try_from(n).ok());
    });
    next
}

fn overlay_events(app: &App, graph: &Graph, clip: &Clip) -> (String, String) {
    let mut moments = Vec::new();
    let mut sounds = Vec::new();
    for event in &clip.events {
        let frame = event.frame;
        match &event.what {
            What::Frame(event) => moments.push(format!("{} at {frame}", event_words(*event))),
            What::Sound { sound, .. } => {
                let sound = usize::try_from(*sound).ok().and_then(|n| graph.sounds.get(n));
                let name = sound.and_then(|id| app.shown_tags().tag(TagId(*id)))
                    .map(|tag| tag.name.rsplit('\\').next().unwrap_or(&tag.name)).unwrap_or("Missing sound");
                sounds.push(format!("{name} at {frame}"));
            }
            What::Effect(_) => {}
        }
    }
    let join = |words: Vec<String>| if words.is_empty() { "none".into() } else { words.join(", ") };
    (join(moments), join(sounds))
}

fn local(graph: &Graph, clip: ClipRef) -> Option<&Clip> {
    clip.local().and_then(|n| graph.clips.get(n))
}

fn why(clip: ClipRef) -> &'static str {
    match (clip.graph, clip.clip) {
        (_, n) if n < 0 => "No clip",
        (-1, _) => "Clip unavailable",
        _ => "Inherited clip",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ways_he_runs_stand_beside_the_other_states() {
        let runs = [1, 2, 4];
        assert_eq!([0, 3, 5].map(|id| place(id, &runs)), [[0.0, 0.0], [198.0, 0.0], [396.0, 0.0]]);
        assert_eq!([1, 2, 4].map(|id| place(id, &runs)[1]), [0.0, 0.0, 116.0]);
        assert!(runs.iter().all(|id| place(*id, &runs)[0] > 396.0 + 198.0));
        assert_eq!(place(5, &[]), [198.0, 116.0]);
    }

    #[test]
    fn the_set_goes_with_the_clip_that_is_picked() {
        let play = |clip| anim_edit::graph::Play { name: "idle".into(), clip: ClipRef::own(clip) };
        let kind = |clip| Type { name: "any".into(), actions: vec![play(clip)], ..Type::default() };
        let mode = |name: &str, clip| anim_edit::graph::Mode {
            name: name.into(),
            classes: vec![anim_edit::graph::Class { name: "any".into(), types: vec![kind(clip)], ..Default::default() }],
            ..Default::default()
        };
        let clip = |name: &str| Clip {
            name: name.into(), kind: ClipType::Base, frames: 9, loop_from: 0, weight: 1.0, next: None, first: None, movement: 0, events: Vec::new(),
        };
        let graph = Graph { clips: vec![clip("idle"), clip("combat:idle")], modes: vec![mode("any", 0), mode("combat", 1)], ..Graph::default() };
        let mut routes = Routes::default();
        routes.follow(&graph, Some(1));
        assert_eq!(routes.set, [0; 3], "the graph is not shown");
        routes.show(1);
        routes.follow(&graph, Some(1));
        assert_eq!(routes.set, [1, 0, 0]);
        // Another set is chosen on the bar: the clip that is picked does not take it back.
        routes.set = [0; 3];
        routes.follow(&graph, Some(1));
        assert_eq!(routes.set, [0; 3]);
        routes.follow(&graph, Some(0));
        assert_eq!(routes.set, [0; 3], "this one has it");
    }

    #[test]
    fn a_way_that_waits_says_when_it_can_go() {
        assert!(waits_words("idle", &[]).starts_with("idle never gets to it"));
        assert_eq!(waits_words("walk", &[4]), "walk gets to it at frame 4.");
        assert_eq!(waits_words("walk", &[4, 9, 14]), "walk gets to it at frames 4, 9 and 14.");
    }
}

