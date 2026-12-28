//! Routes between states in the animation graph, read from the same
//! document that supplies the clips and their properties.

use std::collections::{BTreeMap, BTreeSet};

use anim_edit::graph::{Clip, ClipRef, ClipType, Edit, Graph, Pick, Place, Set, Type, What};
use dear_imgui_rs::{Key, StyleVar, Ui};
use map::TagId;

use super::Shown;
use crate::app::{App, anim::{bench::ClipPage, find::event_words}};
use crate::ui::kit::{bar, button};
use crate::ui::kit::feedback;
use crate::ui::kit::field::Combo;
use crate::ui::kit::graph::{Canvas, Dot, End, Hit, Node, View, Wire};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Column};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::shell::Cx;

const PICK_WIDTH: f32 = size::COMBO_MIN;
pub(super) const PROPERTIES_HEIGHT: f32 = size::DIALOG_WIDTH;
pub(super) const LIST_HEIGHT: f32 = size::FORM_LABEL_W;

pub(super) const MODES: [(&str, &str); 3] = [
    ("Clip", "Edit a single clip"),
    ("Graph", "See the ways between states"),
    ("Table", "List the transitions and their clips"),
];

pub(super) struct Routes {
    set: [usize; 3],
    view: View,
    picked: Option<usize>,
    route_folded: bool,
    joining: Option<(u32, Option<u32>)>,
    pub(super) unavailable: Option<&'static str>,
    mode: usize,
}

impl Default for Routes {
    fn default() -> Self {
        Self { set: [0; 3], view: View::walking(), picked: None, route_folded: false, joining: None, unavailable: None, mode: 0 }
    }
}

struct Route {
    from: u32,
    to: u32,
    destination: String,
    clip: ClipRef,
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
                net.routes.push(Route { from, to, destination, clip: end.clip });
            }
        }
        net
    }

    fn destination<'a>(&'a self, id: u32, mode: &'a str) -> (&'a str, &'a str) {
        let name = &self.states[id as usize].0;
        name.split_once(": ").unwrap_or((mode, name))
    }

    fn can_join(&self, graph: &Graph, set: &Set, from: u32, to: u32) -> Result<(), String> {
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
            self.view = View::walking();
            self.picked = None;
            self.joining = None;
            self.unavailable = None;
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
        let dot = |name, does, joined| Dot { name, does, colour: t::LINK, joined, ..Dot::default() };
        let mut nodes: Vec<_> = labels.iter().enumerate().map(|(i, name)| Node {
            id: i as u32,
            at: [(i % 4) as f32 * 198.0, (i / 4) as f32 * 116.0],
            icon: Icon::Film,
            name,
            does: "Double click to edit the clip this state plays",
            picture: None,
            screen: false,
            middle: false,
            takes: vec![dot("Goes to", "Drop a way from another state here", false)],
            gives: vec![dot("Goes to", "Drag to the state it goes to, or select this state and press Shift+A", false)],
            wrong: None,
            off: false,
        }).collect();
        let wires: Vec<_> = net.routes.iter().map(|r| {
            let gives = &mut nodes[r.from as usize].gives;
            let from = End { node: r.from, row: gives.len(), gives: true };
            gives.push(dot("", "Transition from this state", true));
            let takes = &mut nodes[r.to as usize].takes;
            let to = End { node: r.to, row: takes.len(), gives: false };
            takes.push(dot("", "Transition to this state", true));
            Wire { from, to, bends: &[], broken: false }
        }).collect();
        let set = Set::new(mode, class, &kind.name);
        let joins = |from: End, to: End| {
            if from.row != 0 || to.row != 0 {
                return Err("Drag from one empty dot to the other".into());
            }
            net.can_join(graph, &set, from.node, to.node)
        };
        let area = Area::here(cx.ui, cx.room);
        let canvas = Canvas { id: "clip-graph", nodes: &nodes, wires: &wires, groups: &[], joins: &joins, off: None };
        for hit in canvas.show(cx.ui, cx.room, &mut self.view) {
            match hit {
                Hit::Picked => {
                    let wire = self.view.wire;
                    self.picked = wire.and_then(|end| wires.iter().position(|w| if end.gives { w.from == end } else { w.to == end }));
                    let clip = self.picked.map(|n| net.routes[n].clip).or_else(|| {
                        let id = self.view.picked.first()?;
                        net.states.get(*id as usize).map(|state| state.1)
                    });
                    self.unavailable = None;
                    if let Some(clip) = clip {
                        self.select(cx.app, graph, clip);
                    }
                }
                Hit::Picture(id) => {
                    if let Some((_, clip)) = net.states.get(id as usize) {
                        if self.select(cx.app, graph, *clip) {
                            cx.app.anim.bench.page = ClipPage::Clip;
                            self.show(0);
                        }
                    }
                }
                Hit::Join { from, to, was: None } => {
                    self.picked = None;
                    self.joining = Some((from.node, Some(to.node)));
                    self.route_folded = false;
                    cx.show_pane(super::PROPERTIES);
                }
                Hit::Add(_) if self.view.picked.len() == 1 => {
                    let from = *self.view.picked.first().expect("one picked node");
                    if net.states.iter().enumerate().any(|(i, _)| net.can_join(graph, &set, from, i as u32).is_ok()) {
                        self.picked = None;
                        self.joining = Some((from, None));
                        self.route_folded = false;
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
            marks.count(cx.ui, &format!("Zoom {:.0}%", self.view.zoom() * 100.0));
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
                let selected = reference.local().is_some_and(|n| cx.app.anim.bench.clip == Shown::Retail(n));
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
                let mut open = !self.route_folded;
                crate::ui::kit::form::band(ui, "clip-graph-route", "Goes through", &title, &mut open);
                self.route_folded = !open;
                if open
                    && let Some(n) = route_clip(ui, graph, ClipRef::NONE)
                {
                    let edit = Edit::AddTransition {
                        from: source.clone(), to: format!("{mode}:{target}"), set, clip: Pick::Index(n), link: 0,
                    };
                    if self.edit_route(cx.app, edit, n as usize) {
                        self.joining = None;
                    }
                }
            } else {
                let options: Vec<_> = net.states.iter().enumerate()
                    .filter(|(i, _)| net.can_join(graph, &set, from, *i as u32).is_ok())
                    .map(|(i, (name, _))| (i as u32, name.as_str())).collect();
                let names: Vec<_> = options.iter().map(|(_, name)| *name).collect();
                let tip = Tip::new("Goes to", "Choose the destination of this transition");
                super::super::model::parts::property(ui, "clip-route-to-row", tip, "", None, |width| {
                    if let Some(n) = Combo::new("clip-route-to", tip, "Choose a state", width).choose(ui, &names, names.len()) {
                        self.joining = Some((from, Some(options[n].0)));
                    }
                });
            }
            return true;
        }
        let Some(route) = self.picked.and_then(|n| net.routes.get(n)) else { return false };
        let [from, to] = [route.from, route.to].map(|n| net.states[n as usize].0.as_str());
        let title = format!("{from} to {to}");
        let mut open = !self.route_folded;
        crate::ui::kit::form::band(ui, "clip-graph-route", "Goes through", &title, &mut open);
        if open {
            let fact = super::super::parts::fact;
            let clip = local(graph, route.clip);
            if let Some(n) = route_clip(ui, graph, route.clip) {
                let edit = Edit::Play {
                    at: Place { set: set.to_string(), state: Some(from.to_owned()), to: Some(route.destination.clone()), ..Place::default() },
                    clip: Pick::Index(n),
                };
                self.edit_route(cx.app, edit, n as usize);
            }
            if let Some(clip) = clip {
                fact(ui, "clip-graph-route-length", "Lasts", "How long this clip takes", &format!("{} frames", clip.frames));
            }
            if let Some(index) = route.clip.local().filter(|&index| index < graph.clips.len()) {
                let travel = cx.app.clip_showing().filter(|shown| shown.retail() == Some(index))
                    .and_then(|shown| cx.app.clip_steps(&shown).ok());
                let moves = travel.as_ref().map_or_else(|| "Travel does not read".to_owned(), |steps| crate::app::anim::sheet::moves_words(steps));
                fact(ui, "clip-graph-travel", "Moves him", "Travel over the whole transition clip", &moves);
                let uses = graph.uses(index);
                let classes: BTreeSet<_> = uses.iter().filter_map(|row| {
                    let (scope, _) = row.words.split_once(' ')?;
                    let other = scope.split(':').nth(1)?;
                    (!other.is_empty() && other != class).then_some(other)
                }).collect();
                let classes = if classes.is_empty() { "none".into() } else { classes.into_iter().collect::<Vec<_>>().join(", ") };
                fact(ui, "clip-graph-other-classes", "Same in other classes", "Other weapon classes that use this clip", &classes);
            }
        }
        self.route_folded = !open;
        true
    }

    fn edit_route(&mut self, app: &mut App, edit: Edit, clip: usize) -> bool {
        let Some(tag) = app.clip_graph() else { return false };
        let done = app.edit_anim_graph(tag, &[edit]).map(|words| words.join(". "));
        let changed = done.is_ok();
        if changed {
            app.clip_follow(tag);
            app.clip_pick(Shown::Retail(clip));
            self.unavailable = None;
        }
        app.anim.bench.said = Some(done);
        changed
    }

    fn select(&mut self, app: &mut App, graph: &Graph, clip: ClipRef) -> bool {
        let index = clip.local().filter(|n| graph.clips.get(*n).is_some());
        self.unavailable = index.is_none().then(|| why(clip));
        let Some(index) = index else { return false };
        app.clip_pick(Shown::Retail(index));
        true
    }
}

fn route_clip(ui: &Ui, graph: &Graph, current: ClipRef) -> Option<i16> {
    let names: Vec<_> = graph.clips.iter().map(|clip| clip.name.as_str()).collect();
    let tip = Tip::new("Clip", "Choose the clip played during this transition");
    let picked = current.local().unwrap_or(names.len());
    let showing = local(graph, current).map_or(why(current), |clip| clip.name.as_str());
    let mut next = None;
    super::super::model::parts::property(ui, "clip-route-clip-row", tip, "", None, |width| {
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
