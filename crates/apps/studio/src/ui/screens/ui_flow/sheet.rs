//! The flow as nodes: a screen with its buttons down its side, or a whole
//! area folded into one node.

use std::collections::{BTreeMap, BTreeSet};

use crate::app::ui_flow::check::Finding;
use crate::app::ui_flow::layout::{Boxed, lay};
use crate::app::ui_flow::{AREAS, Graph, How, Kind, Link, To, START, UNOPENED, area};
use crate::ui::kit::graph::{Dot, End, MenuSlot, Node, Now, Wire, rect};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens as t;

/// The node of a folded area is its number from here on.
const AREA: u32 = 10_000;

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
    pub press: String,
    pub disclosure: bool,
    pub unknown: bool,
    pub does: String,
    pub ink: [f32; 4],
    /// The link it is; none on a folded area.
    pub link: Option<usize>,
    /// The node its line goes to.
    pub to: Option<u32>,
    pub broken: bool,
}

impl Port {
    fn more(words: String, does: String) -> Self {
        Self { words, press: String::new(), disclosure: true, unknown: false, does, ink: t::LINK, link: None, to: None, broken: false }
    }
}

pub(super) struct Shown {
    pub id: u32,
    pub at: [f32; 2],
    pub icon: Icon,
    pub name: String,
    pub does: String,
    pub picture: bool,
    slot: MenuSlot,
    buttons: Option<String>,
    pub count: Option<String>,
    /// Something opens it.
    pub taken: bool,
    pub ports: Vec<Port>,
    pub wrong: Option<String>,
}

impl Shown {
    fn height(&self) -> f32 {
        rect(&self.node(None, false)).size[1]
    }

    fn summarise(&mut self, graph: &Graph, focus: u32) {
        let mut hidden = Vec::new();
        self.ports.retain(|p| {
            let Some(i) = p.link else { return true };
            // If an alternate is the way here, keep its line in sight.
            if p.to != Some(focus) && conditional(graph, i) {
                hidden.push(p.words.clone());
                return false;
            }
            true
        });
        if !hidden.is_empty() {
            let words = format!("Show all routes (+{})", hidden.len());
            self.ports.push(Port::more(words, format!("Also show {}", hidden.join(", "))));
        }
    }

    /// The node of it, drawn with `picture`.
    pub fn node<'a>(&'a self, picture: Option<dear_imgui_rs::TextureId>, off: bool) -> Node<'a> {
        let takes = Dot {
            name: self.count.as_deref().unwrap_or("In"),
            does: "What opens it",
            colour: t::LABEL,
            joined: self.taken,
            now: Now::Menu { slot: self.slot, buttons: self.buttons.as_deref() },
        };
        Node {
            id: self.id,
            at: self.at,
            icon: self.icon,
            name: &self.name,
            does: &self.does,
            picture: self.picture.then_some(picture),
            screen: true,
            middle: self.slot == MenuSlot::Source,
            takes: vec![takes],
            gives: self.ports.iter().map(|p| {
                let now = if p.disclosure {
                    Now::More
                } else if p.link.is_some() {
                    Now::Press { button: &p.press, unknown: p.unknown }
                } else if p.press == "B" {
                    Now::Back
                } else {
                    Now::Nothing
                };
                Dot { name: &p.words, does: &p.does, colour: p.ink, joined: p.to.is_some(), now }
            }).collect(),
            wrong: self.wrong.as_deref(),
            off,
        }
    }
}

/// Named conditions use a suffix, but the game also records several outcomes
/// against the same numbered row. An A press alone does not identify a row.
pub(super) fn conditional(graph: &Graph, link: usize) -> bool {
    let l = &graph.links[link];
    let Some(row) = &l.row else { return false };
    let base = row.split_once(':').map_or(row.as_str(), |(base, _)| base);
    graph.buttons(l.from).any(|(i, other)| i != link && other.row.as_deref() == Some(base) && (base != row.as_str() || i < link))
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
        Kind::Screen => Icon::Picture,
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
    /// Keep the full label until the canvas knows the row's width and zoom.
    pub fn new(graph: &Graph, found: &[Finding], open: &BTreeSet<usize>, moved: &BTreeMap<u32, [f32; 2]>) -> Self {
        let depths = graph.depths();
        let node = |n: usize| if open.contains(&graph.screens[n].area) { node_of(n) } else { AREA + graph.screens[n].area as u32 };
        let mut nodes = Vec::new();
        for (n, screen) in graph.screens.iter().enumerate().filter(|(_, s)| open.contains(&s.area)) {
            let mut ports: Vec<Port> = Vec::new();
            for (i, link) in graph.buttons(n) {
                // What a press does where it is, and where it only goes
                // back, are no lines of the map.
                if matches!(link.to, To::Stays | To::Back) {
                    continue;
                }
                let to = if let To::Screen(to) = link.to { Some(node(to)) } else { None };
                let ink = if to.is_some() { ink(link.how) } else { t::ERROR };
                let condition = if link.note.is_empty() || link.at.is_empty() { String::new() } else { format!(". {}", link.note) };
                ports.push(Port {
                    words: link.words.clone(),
                    press: link.press.clone(),
                    disclosure: false,
                    unknown: link.to == To::Unread,
                    does: format!("{}. {}{condition}", link.words, told(graph, link)),
                    ink,
                    link: Some(i),
                    to,
                    broken: link.how == How::Guess,
                });
            }
            if graph.goes_back(n) {
                ports.push(Port {
                    words: "Back".to_owned(),
                    press: "B".to_owned(),
                    disclosure: false,
                    unknown: false,
                    does: "Goes back to the screen that opened it".to_owned(),
                    ink: t::DIM,
                    link: None,
                    to: None,
                    broken: false,
                });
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
                slot: MenuSlot::Free,
                buttons: None,
                count: None,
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
            let ports = to.into_iter().map(|(on, name, broken)| Port {
                words: name.to_owned(),
                press: String::new(),
                disclosure: false,
                unknown: false,
                does: format!("Something in it opens {name}"),
                ink: t::LABEL,
                link: None,
                to: Some(on),
                broken,
            }).collect();
            let count = if count == 1 { "1 screen".to_owned() } else { format!("{count} screens") };
            let does = format!("{count}. Double click to unfold this area");
            let taken = graph.links.iter().any(|l| graph.screens[l.from].area != area && matches!(l.to, To::Screen(n) if graph.screens[n].area == area));
            nodes.push(Shown { id, at: [0.0; 2], icon: Icon::Folder, name: AREAS[area].1.to_owned(), does, picture: false, slot: MenuSlot::Free, buttons: None, count: Some(count), taken, ports, wrong: None });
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
                    Some(Wire { from: End { node: from(n), row, gives: true }, to: End { node: to, row: 0, gives: false }, bends: &[], broken: p.broken, words: "" })
                })
            })
            .collect()
    }

    /// Keep a screen, the screens that open it and the screens it opens
    /// together. A folded area stands in for all its screens. Keep its
    /// line into the selection, and the way from Start to the opener.
    pub fn compact(&mut self, graph: &Graph, focus: Option<usize>, expanded: &BTreeSet<usize>, moved: &BTreeMap<u32, [f32; 2]>) {
        let Some(id) = focus.map(node_of).filter(|id| self.node(*id).is_some()) else { return };
        let mut before = Vec::new();
        let mut after = Vec::new();
        let start = graph.at(START).map(|i| AREA + graph.screens[i].area as u32);
        for n in &mut self.nodes {
            if let What::Screen(i) = what(n.id) && !expanded.contains(&i) {
                n.summarise(graph, id);
            }
            if n.id == id {
                for to in n.ports.iter().filter_map(|p| p.to) {
                    if to != id && !after.contains(&to) {
                        after.push(to);
                    }
                }
            } else if n.ports.iter().any(|p| p.to == Some(id)) {
                before.push(n.id);
            }
        }
        before.retain(|n| !after.contains(n));
        let near: BTreeSet<_> = before.iter().chain(&after).copied().chain([id]).collect();
        let first = after.iter().find(|&&to| to < AREA).copied();
        for n in &mut self.nodes {
            let What::Screen(i) = what(n.id) else {
                n.ports.retain(|p| p.to == Some(id)
                    || Some(n.id) == start && p.to.is_some_and(|to| before.contains(&to)));
                continue;
            };
            if n.id != id && !before.contains(&n.id) && first != Some(n.id) && !expanded.contains(&i) && !n.ports.is_empty() {
                n.picture = false;
                let count = graph.buttons(i).filter(|(_, l)| !matches!(l.to, To::Stays | To::Back)).count() + usize::from(graph.goes_back(i));
                n.buttons = Some(count.to_string());
                n.ports = vec![Port::more("Show buttons".to_owned(), format!("Show every button and route from {}", n.name))];
            }
        }
        let entered: BTreeSet<_> = self.nodes.iter().flat_map(|n| n.ports.iter().filter_map(|p| p.to)).collect();
        for n in &mut self.nodes {
            n.taken = entered.contains(&n.id);
        }
        self.arrange(graph, [before, vec![id], after], &near, moved);
    }

    fn arrange(&mut self, graph: &Graph, columns: [Vec<u32>; 3], near: &BTreeSet<u32>, moved: &BTreeMap<u32, [f32; 2]>) {
        use MenuSlot as Slot;
        let [before, source, after] = columns;
        let focus = source[0];
        let mut places = BTreeMap::new();
        let mut groups: Vec<(usize, Vec<u32>)> = Vec::new();
        let mut local = near.clone();
        let mut bottom = 0.0_f32;

        // Put the opener, selected screen and first destination in one row.
        // Share the frame when the two screens belong to the same area.
        let mut principal = vec![(focus, Slot::Source)];
        if let Some(&id) = before.first() {
            principal.push((id, Slot::Opener));
        }
        let target = after.iter().find(|&&id| id < AREA).copied();
        if let Some(id) = target {
            principal.push((id, Slot::Destination));
        }
        for (id, slot) in principal {
            let node = self.nodes.iter_mut().find(|n| n.id == id).unwrap();
            node.slot = slot;
            let at = slot.at(0.0);
            places.insert(id, at);
            bottom = bottom.max(at[1] + node.height());
            if let What::Screen(i) = what(id) {
                let area = graph.screens[i].area;
                if slot == Slot::Destination && groups.first().is_some_and(|(a, _)| *a == area) {
                    groups[0].1.push(id);
                } else {
                    groups.push((area, vec![id]));
                }
            }
        }

        // Other exits from the opener use the spare spaces around that row.
        // Promote a start area only if it really reaches this opener.
        let mut beside = Vec::new();
        for &opener in &before {
            for p in &self.node(opener).unwrap().ports {
                if let Some(to) = p.to && !local.contains(&to) && !beside.contains(&to)
                    && self.node(to).is_some_and(|n| n.height() <= Slot::CARD)
                {
                    beside.push(to);
                }
            }
        }
        let mut spare = Vec::new();
        if let Some(start) = graph.at(START).map(|i| AREA + graph.screens[i].area as u32)
            && !local.contains(&start) && self.node(start).is_some_and(|n| !n.ports.is_empty())
        {
            spare.push((start, Slot::Start));
            beside.retain(|&id| id != start);
        }
        let mut upper = [Slot::AboveSource, Slot::AboveDestination, Slot::BesideSource].into_iter();
        let mut side = Some(Slot::Beside);
        let mut lower = Some(Slot::BelowOpener);
        for id in beside {
            let back = before.iter().any(|&opener| self.node(opener).unwrap().ports.iter()
                .any(|p| p.to == Some(id) && p.press == "B"));
            let slot = if back { lower.take() } else if id < AREA { side.take() } else { upper.next() };
            if let Some(slot) = slot {
                spare.push((id, slot));
            }
        }
        let unopened = AREA + area(UNOPENED) as u32;
        if !local.contains(&unopened) && self.node(unopened).is_some() && !spare.iter().any(|(id, _)| *id == unopened) {
            spare.push((unopened, Slot::BelowSource));
        }
        let row = bottom;
        for (id, slot) in spare {
            local.insert(id);
            let node = self.nodes.iter_mut().find(|n| n.id == id).unwrap();
            node.slot = slot;
            let at = slot.at(row);
            places.insert(id, at);
            bottom = bottom.max(at[1] + node.height());
        }

        // A folded area sits below the full destination. More destinations
        // keep their own buttons behind a disclosure and wrap to the next row.
        let mut remaining = after.into_iter().filter(|id| Some(*id) != target).collect::<Vec<_>>();
        remaining.sort_by_key(|id| *id < AREA);
        let mut lower = Slot::BelowDestination.at(row)[1];
        for id in remaining {
            let node = self.nodes.iter_mut().find(|n| n.id == id).unwrap();
            node.slot = Slot::BelowDestination;
            let mut at = node.slot.at(row);
            at[1] = lower;
            places.insert(id, at);
            bottom = bottom.max(at[1] + node.height());
            lower += node.height() + Slot::GAP;
        }
        for &id in before.iter().skip(1) {
            let node = self.nodes.iter_mut().find(|n| n.id == id).unwrap();
            node.slot = Slot::BelowOpener;
            let at = node.slot.at(bottom);
            places.insert(id, at);
            bottom = at[1] + node.height();
        }
        // Keep the rest of the map available below, in its normal area and
        // depth order. Separate frames stop a distant screen from stretching
        // a heading over another area.
        let depths = graph.depths();
        let rest: Vec<_> = self.nodes.iter().filter(|n| !local.contains(&n.id)).map(|n| {
            let (area, depth) = match what(n.id) {
                What::Screen(i) => (graph.screens[i].area, depths[i]),
                What::Area(a) => (a, None),
            };
            Boxed { id: n.id, area, depth, size: rect(&n.node(None, false)).size }
        }).collect();
        for (id, [x, y]) in lay(&rest) {
            places.insert(id, [x, y + bottom + Slot::REST]);
        }
        for (area, mut nodes) in self.groups.drain(..) {
            nodes.retain(|id| !local.contains(id));
            if !nodes.is_empty() {
                groups.push((area, nodes));
            }
        }
        self.groups = groups;
        for n in &mut self.nodes {
            n.at = moved.get(&n.id).copied().unwrap_or(places[&n.id]);
        }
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
        let port = self.port(end)?;
        let Some(to) = port.to else { return port.link.map(|_| end) };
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::app::ui_flow::area;

    #[test]
    fn settings_keeps_its_opener_and_destinations_and_condenses_the_next_step() {
        let graph = App::new().ui_flow();
        let settings = graph.at("game:19").unwrap();
        let main = graph.at("game:6").unwrap();
        let players = graph.at("game:30").unwrap();
        let profiles = graph.at("game:193").unwrap();
        let open = BTreeSet::from([area("menu"), area("settings")]);
        let moved = BTreeMap::new();
        let show = |expanded: BTreeSet<usize>| {
            let mut sheet = Sheet::new(&graph, &[], &open, &moved);
            sheet.compact(&graph, Some(settings), &expanded, &moved);
            sheet
        };
        let sheet = show(BTreeSet::new());
        let source = sheet.node(node_of(settings)).unwrap();
        let opener = sheet.node(node_of(main)).unwrap();
        let target = sheet.node(node_of(profiles)).unwrap();
        assert!(source.picture && opener.picture && target.picture);
        assert_eq!(opener.at, [36.0, 128.0]);
        assert_eq!(source.at, [368.0, 232.0]);
        assert_eq!(target.at, [660.0, 232.0]);
        assert_eq!([opener, source, target].map(|n| rect(&n.node(None, false)).size[0]), [196.0, 186.0, 180.0]);
        assert!(sheet.groups.iter().any(|(a, ids)| *a == area("settings") && ids.as_slice() == [source.id, target.id]));
        let start = sheet.node(AREA + area("boot") as u32).unwrap();
        assert_eq!(start.at, [28.0, 16.0]);
        assert!(start.ports.iter().any(|p| p.to == Some(opener.id)));
        assert!(opener.at[0] < source.at[0] && source.at[0] < target.at[0]);
        let live: Vec<_> = opener.ports.iter().filter(|p| p.words.starts_with("Xbox Live")).collect();
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].to, Some(node_of(players)));
        assert!(opener.ports.iter().any(|p| p.disclosure));
        let compact = sheet.node(node_of(players)).unwrap();
        assert!(!compact.picture && compact.ports.len() == 1 && compact.ports[0].disclosure);
        let back = source.ports.iter().find(|p| p.press == "B").unwrap();
        assert!(back.to.is_none() && back.link.is_none() && !back.disclosure);
        let variants = sheet.node(AREA + area("variants") as u32).unwrap();
        let count = graph.screens.iter().filter(|s| s.area == area("variants")).count();
        assert_eq!(variants.count, Some(format!("{count} screens")));
        assert!(variants.height() < 60.0);
        assert_eq!(variants.at, [660.0, 532.0]);
        for (i, node) in sheet.nodes.iter().enumerate() {
            let bounds = rect(&node.node(None, false));
            for other in &sheet.nodes[..i] {
                assert!(!bounds.meets(&rect(&other.node(None, false))), "{} overlaps {}", node.name, other.name);
            }
        }
        let expanded = show(BTreeSet::from([main, players]));
        assert!(expanded.node(node_of(players)).unwrap().picture);
        assert_eq!(expanded.node(node_of(main)).unwrap().ports.iter().filter(|p| p.words.starts_with("Xbox Live")).count(), 3);
    }
}
