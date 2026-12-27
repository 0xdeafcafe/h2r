//! The flow as nodes: a screen with its buttons down its side, or a whole
//! area folded into one node.

use std::collections::{BTreeMap, BTreeSet};

use crate::app::ui_flow::check::Finding;
use crate::app::ui_flow::layout::{Boxed, lay};
use crate::app::ui_flow::{AREAS, Graph, How, Kind, Link, To};
use crate::ui::kit::graph::{Dot, End, Node, Now, Wire, rect};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens as t;

/// The node of a folded area is its number from here on.
const AREA: u32 = 10_000;
/// The room a button's words have beside the dot that takes.
pub(super) const WORDS_W: f32 = 104.0;
/// The screens a folded area's node names at the most.
const NAMED: usize = 8;

pub(super) fn node_of(screen: usize) -> u32 {
    screen as u32
}

/// What a node stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum What {
    Screen(usize),
    Area(usize),
}

pub(super) fn what(node: u32) -> What {
    if node >= AREA { What::Area((node - AREA) as usize) } else { What::Screen(node as usize) }
}

/// A button down a node's right side.
pub(super) struct Port {
    pub words: String,
    pub does: String,
    pub ink: [f32; 4],
    /// The link it is; none on a folded area.
    pub link: Option<usize>,
    /// The node its line goes to.
    pub to: Option<u32>,
    pub broken: bool,
}

pub(super) struct Shown {
    pub id: u32,
    pub at: [f32; 2],
    pub icon: Icon,
    pub name: String,
    pub does: String,
    pub picture: bool,
    /// Something opens it.
    pub taken: bool,
    pub ports: Vec<Port>,
    pub wrong: Option<String>,
}

impl Shown {
    /// The node of it, drawn with `picture`.
    pub fn node<'a>(&'a self, picture: Option<dear_imgui_rs::TextureId>, off: bool) -> Node<'a> {
        let takes = Dot { name: "In", does: "What opens it", colour: t::LABEL, joined: self.taken, now: Now::Nothing };
        Node {
            id: self.id,
            at: self.at,
            icon: self.icon,
            name: &self.name,
            does: &self.does,
            picture: self.picture.then_some(picture),
            screen: true,
            takes: vec![takes],
            gives: self.ports.iter().map(|p| Dot { name: &p.words, does: &p.does, colour: p.ink, joined: p.to.is_some(), now: Now::Nothing }).collect(),
            wrong: self.wrong.as_deref(),
            off,
        }
    }
}

/// The colour of a link: how it is known.
pub(super) fn ink(how: How) -> [f32; 4] {
    match how {
        How::Code => t::LABEL,
        How::Tag => t::OK,
        How::Rust => t::GOLD,
        How::File => t::LINK,
        How::Guess => t::DIM,
    }
}

pub(super) fn icon(kind: Kind) -> Icon {
    match kind {
        Kind::Screen => Icon::List,
        Kind::Dialog => Icon::Chat,
        Kind::Overlay => Icon::Layers,
        Kind::Pause => Icon::Pause,
        Kind::Place => Icon::Flag,
    }
}

/// What a link's button says, with the button of the pad before it when it
/// is not A.
pub(super) fn said(link: &Link) -> String {
    match link.press.as_str() {
        "A" | "event" => link.words.clone(),
        press => format!("{press}  {}", link.words),
    }
}

/// Where a link goes and how that is known, in a line.
pub(super) fn told(graph: &Graph, link: &Link) -> String {
    let comes = if link.press == "event" { "Comes by itself. " } else { "" };
    let goes = match &link.to {
        To::Screen(n) => format!("Opens {}", graph.screens[*n].name),
        To::Missing(id) => format!("Goes to {id}, and there is no such screen"),
        To::Back => "Goes back to the one before".to_owned(),
        To::Stays => "Opens nothing".to_owned(),
        To::Unread => "Nobody has read where it goes".to_owned(),
    };
    format!("{comes}{goes}. {}: {}", link.how.words(), if link.at.is_empty() { &link.note } else { &link.at })
}

#[derive(Default)]
pub(super) struct Sheet {
    pub nodes: Vec<Shown>,
    /// The areas that are open, and their nodes.
    pub groups: Vec<(usize, Vec<u32>)>,
}

impl Sheet {
    /// The nodes with the areas `open` unfolded, their words cut by `fit`; `moved` are the places
    /// nodes were dragged to.
    pub fn new(fit: &dyn Fn(&str) -> String, graph: &Graph, found: &[Finding], open: &BTreeSet<usize>, moved: &BTreeMap<u32, [f32; 2]>) -> Self {
        let depths = graph.depths();
        let node = |n: usize| if open.contains(&graph.screens[n].area) { node_of(n) } else { AREA + graph.screens[n].area as u32 };
        let mut nodes = Vec::new();
        for (n, screen) in graph.screens.iter().enumerate().filter(|(_, s)| open.contains(&s.area)) {
            let mut ports: Vec<Port> = Vec::new();
            for (i, link) in graph.out(n) {
                // What a press does where it is, and where it only goes
                // back, are no lines of the map.
                if matches!(link.to, To::Stays | To::Back) {
                    continue;
                }
                let to = if let To::Screen(to) = link.to { Some(node(to)) } else { None };
                let ink = if to.is_some() { ink(link.how) } else { t::ERROR };
                ports.push(Port { words: fit(&said(link)), does: format!("{}. {}", link.words, told(graph, link)), ink, link: Some(i), to, broken: link.how == How::Guess });
            }
            if graph.goes_back(n) {
                ports.push(Port { words: "B  Back".to_owned(), does: "Goes back to the screen that opened it".to_owned(), ink: t::DIM, link: None, to: None, broken: false });
            }
            let wrong = found.iter().find(|f| f.screen == n && f.what.error()).map(|f| f.what.words().to_owned());
            let of = screen.tag.as_deref().unwrap_or(&screen.id);
            nodes.push(Shown {
                id: node_of(n),
                at: [0.0; 2],
                icon: icon(screen.kind),
                name: screen.name.clone(),
                does: format!("{} of {}, {of}. {}", screen.kind.words(), AREAS[screen.area].1, screen.shut().unwrap_or("Double click opens it")),
                picture: screen.shut().is_none(),
                taken: graph.openers(n).next().is_some(),
                ports,
                wrong,
            });
        }
        let folded: BTreeSet<usize> = graph.screens.iter().map(|s| s.area).filter(|a| !open.contains(a)).collect();
        for area in folded {
            let count = graph.screens.iter().filter(|s| s.area == area).count();
            let id = AREA + area as u32;
            let mut to: Vec<(u32, &str, bool)> = Vec::new();
            for link in graph.links.iter().filter(|l| graph.screens[l.from].area == area) {
                let To::Screen(n) = link.to else { continue };
                let on = node(n);
                if on == id {
                    continue;
                }
                let name = if on >= AREA { AREAS[graph.screens[n].area].1 } else { graph.screens[n].name.as_str() };
                match to.iter_mut().find(|(seen, _, _)| *seen == on) {
                    // One that was read makes the line whole.
                    Some(seen) => seen.2 &= link.how == How::Guess,
                    None => to.push((on, name, link.how == How::Guess)),
                }
            }
            let left = to.len().saturating_sub(NAMED);
            let mut ports: Vec<Port> = to.iter().take(NAMED).map(|(on, name, broken)| Port { words: fit(name), does: format!("Something in it opens {name}"), ink: t::LABEL, link: None, to: Some(*on), broken: *broken }).collect();
            if left > 0 {
                ports.push(Port { words: format!("and {left} more"), does: "Open the area to see them all".to_owned(), ink: t::DIM, link: None, to: None, broken: false });
            }
            let does = if count == 1 { "1 screen. Double click unfolds it".to_owned() } else { format!("{count} screens. Double click unfolds them") };
            let taken = graph.links.iter().any(|l| graph.screens[l.from].area != area && matches!(l.to, To::Screen(n) if graph.screens[n].area == area));
            nodes.push(Shown { id, at: [0.0; 2], icon: Icon::Folder, name: AREAS[area].1.to_owned(), does, picture: false, taken, ports, wrong: None });
        }
        let area_of = |id: u32| match what(id) {
            What::Screen(n) => graph.screens[n].area,
            What::Area(a) => a,
        };
        let near = |id: u32| match what(id) {
            What::Screen(n) => depths[n],
            What::Area(a) => graph.screens.iter().zip(&depths).filter(|(s, _)| s.area == a).filter_map(|(_, d)| *d).min(),
        };
        let boxes: Vec<Boxed> = nodes.iter().map(|n| Boxed { id: n.id, area: area_of(n.id), depth: near(n.id), size: rect(&n.node(None, false)).size }).collect();
        let at = lay(&boxes);
        for n in &mut nodes {
            n.at = moved.get(&n.id).or_else(|| at.get(&n.id)).copied().unwrap_or_default();
        }
        let groups = open.iter().map(|a| (*a, nodes.iter().map(|n| n.id).filter(|id| matches!(what(*id), What::Screen(n) if graph.screens[n].area == *a)).collect::<Vec<_>>())).filter(|(_, nodes)| !nodes.is_empty()).collect();
        Self { nodes, groups }
    }

    pub fn wires(&self) -> Vec<Wire<'static>> {
        let from = |n: &Shown| n.id;
        self.nodes
            .iter()
            .flat_map(|n| {
                n.ports.iter().enumerate().filter_map(move |(row, p)| {
                    let to = p.to?;
                    Some(Wire { from: End { node: from(n), row, gives: true }, to: End { node: to, row: 0, gives: false }, bends: &[], broken: p.broken })
                })
            })
            .collect()
    }

    pub fn node(&self, id: u32) -> Option<&Shown> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// The port of a dot that gives.
    pub fn port(&self, end: End) -> Option<&Port> {
        self.node(end.node).filter(|_| end.gives)?.ports.get(end.row)
    }

    /// The dot of link `n`.
    pub fn end(&self, link: usize) -> Option<End> {
        self.nodes.iter().find_map(|n| {
            let row = n.ports.iter().position(|p| p.link == Some(link))?;
            Some(End { node: n.id, row, gives: true })
        })
    }

    /// The link of the line known by `end`: by the end it leaves, or by the
    /// one it comes to where it is the only one there.
    pub fn link(&self, end: End) -> Option<usize> {
        if end.gives {
            return self.port(end)?.link;
        }
        self.nodes.iter().flat_map(|n| &n.ports).find(|p| p.to == Some(end.node))?.link
    }

    /// What the canvas knows the line of `end` by.
    pub fn known(&self, end: End) -> Option<End> {
        let to = self.port(end)?.to?;
        let one = self.nodes.iter().flat_map(|n| &n.ports).filter(|p| p.to == Some(to)).count() == 1;
        Some(if one { End { node: to, row: 0, gives: false } } else { end })
    }

    /// The nearest node from `from` in the direction `by`.
    pub fn beside(&self, from: u32, by: [i8; 2]) -> Option<u32> {
        let at = self.node(from)?.at;
        let by = by.map(f32::from);
        let far = |n: &Shown| {
            let d = [n.at[0] - at[0], n.at[1] - at[1]];
            let (along, aside) = (d[0] * by[0] + d[1] * by[1], (d[0] * by[1]).abs() + (d[1] * by[0]).abs());
            (along > 1.0).then_some(along + 3.0 * aside)
        };
        self.nodes.iter().filter(|n| n.id != from).filter_map(|n| Some((far(n)?, n.id))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|n| n.1)
    }
}
