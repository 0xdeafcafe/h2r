//! Routes between states in the animation graph, read from the same
//! document that supplies the clips and their properties.

use std::collections::BTreeMap;

use anim_edit::graph::{Clip, ClipRef, Graph, Type};
use dear_imgui_rs::{StyleVar, Ui};

use super::Shown;
use crate::app::App;
use crate::ui::kit::bar;
use crate::ui::kit::feedback;
use crate::ui::kit::field::Combo;
use crate::ui::kit::graph::{Canvas, Dot, End, Hit, Node, View, Wire};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Column, Row};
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
    pub(super) unavailable: Option<&'static str>,
    mode: usize,
}

impl Default for Routes {
    fn default() -> Self {
        Self { set: [0; 3], view: View::walking(), picked: None, route_folded: false, unavailable: None, mode: 0 }
    }
}

struct Route {
    from: u32,
    to: u32,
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
                net.routes.push(Route { from, to, clip: end.clip });
            }
        }
        net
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
        if mode == 0 {
            self.unavailable = None;
        }
        self.view.fit(false);
    }

    fn scope<'a>(&self, graph: &'a Graph) -> Option<(&'a str, &'a Type)> {
        let at = |n: usize, len: usize| self.set[n].min(len.saturating_sub(1));
        let mode = graph.modes.get(at(0, graph.modes.len()))?;
        let class = mode.classes.get(at(1, mode.classes.len()))?;
        let kind = class.types.get(at(2, class.types.len()))?;
        Some((&mode.name, kind))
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
            self.unavailable = None;
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, graph: &Graph) {
        let Some((mode, kind)) = self.scope(graph) else {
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
        let dot = |does: &'static str| Dot { name: "", does, colour: t::LINK, joined: true, ..Dot::default() };
        let mut nodes: Vec<_> = labels.iter().enumerate().map(|(i, name)| Node {
            id: i as u32,
            at: [(i % 4) as f32 * 198.0, (i / 4) as f32 * 116.0],
            icon: Icon::Film,
            name,
            does: "Double click to edit the clip this state plays",
            picture: None,
            screen: false,
            middle: false,
            takes: Vec::new(),
            gives: Vec::new(),
            wrong: None,
            off: false,
        }).collect();
        let wires: Vec<_> = net.routes.iter().map(|r| {
            let gives = &mut nodes[r.from as usize].gives;
            let from = End { node: r.from, row: gives.len(), gives: true };
            gives.push(dot("Transition from this state"));
            let takes = &mut nodes[r.to as usize].takes;
            let to = End { node: r.to, row: takes.len(), gives: false };
            takes.push(dot("Transition to this state"));
            Wire { from, to, bends: &[], broken: false }
        }).collect();
        let canvas = Canvas { id: "clip-graph", nodes: &nodes, wires: &wires, groups: &[], joins: &|_, _| Err("Edit the transition in the tag fields".into()), off: None };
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
                            self.show(0);
                        }
                    }
                }
                _ => {}
            }
        }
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

    pub(super) fn overlays(&mut self, cx: &mut Cx<'_, '_>, graph: &Graph) {
        let Some((_, kind)) = self.scope(graph) else { return };
        let ui = cx.ui;
        let _spacing = ui.push_style_var(StyleVar::ItemSpacing([0.0; 2]));
        Area::here(ui, cx.room).scroll(ui, "##clip-graph-overlays", |column| column.put(|_| {
            if kind.overlays.is_empty() {
                crate::ui::kit::words::muted(ui, "This set has no overlays");
            }
            for (i, overlay) in kind.overlays.iter().enumerate() {
                let clip = local(graph, overlay.clip);
                let length = clip.map(|c| format!("{} frames", c.frames)).unwrap_or_default();
                if Row::new(&format!("clip-graph-overlay-{i}"), &overlay.name)
                    .note(&length).icon(Icon::Film).does(clip.map_or(why(overlay.clip), |c| c.name.as_str())).show(ui).clicked
                {
                    self.picked = None;
                    self.select(cx.app, graph, overlay.clip);
                }
            }
        }));
    }

    pub(super) fn properties(&mut self, ui: &Ui, graph: &Graph) -> bool {
        let Some((mode, kind)) = self.scope(graph) else { return false };
        let net = Network::read(kind, mode);
        let Some(route) = self.picked.and_then(|n| net.routes.get(n)) else { return false };
        let [from, to] = [route.from, route.to].map(|n| net.states[n as usize].0.as_str());
        let title = format!("{from} to {to}");
        let mut open = !self.route_folded;
        crate::ui::kit::form::band(ui, "clip-graph-route", "Goes through", &title, &mut open);
        if open {
            let fact = super::super::parts::fact;
            let clip = local(graph, route.clip);
            let name = clip.map_or(why(route.clip), |c| c.name.as_str());
            fact(ui, "clip-graph-route-name", "Clip", "The clip played during this transition", name);
            if let Some(clip) = clip {
                fact(ui, "clip-graph-route-length", "Lasts", "How long this clip takes", &format!("{} frames", clip.frames));
            }
        }
        self.route_folded = !open;
        true
    }

    fn select(&mut self, app: &mut App, graph: &Graph, clip: ClipRef) -> bool {
        let index = clip.local().filter(|n| graph.clips.get(*n).is_some());
        self.unavailable = index.is_none().then(|| why(clip));
        let Some(index) = index else { return false };
        app.clip_pick(Shown::Retail(index));
        true
    }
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
