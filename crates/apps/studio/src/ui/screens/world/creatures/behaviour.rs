//! How the picked flock goes about, as a graph
//! (docs/apps/studio/creatures.md, "The behaviour graph"). Each rule the
//! flock has is a node with its own numbers, joined to its place on
//! **Turn**: a line taken off takes the rule out of the flock and leaves the
//! node beside it, to be joined again as it was. Nothing here is a second
//! copy: the flock's numbers are the graph, and only where the nodes lie is
//! the sheet's.

use std::collections::BTreeMap;

use ::content::creatures_doc::{Flock, MANNERS, N, Rule};
use dear_imgui_rs::{TextureId, Ui};
use shader_edit::canvas;

use crate::app::CreatureAction;
use crate::app::creatures::Change;
use crate::ui::kit::graph::{Canvas, Dot, End, Hit, Node, Now, On, View, Wire};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens as t;

const OTHERS: u32 = 1;
const TURN: u32 = 2;
const SPEED: u32 = 3;
const ITSELF: u32 = 4;
/// The first rule's; the rest follow in [`Rule::ALL`]'s order.
const RULE: u32 = 10;

const MENU: &str = "##creature-graph-menu";
/// Between two columns of nodes, and between two nodes of one.
const GAP: [f32; 2] = [2.0 * t::size::PANE_TOOLS, t::size::BAND];
const COMPACT_GAP: [f32; 2] = [t::size::STRIP, 3.0 * t::size::PANE_GAP];
const FIT_EDGE: f32 = t::size::STRIP;
/// The least a drag leaves of a strength.
const LEAST: f32 = 0.01;

fn node_of(rule: Rule) -> u32 {
    RULE + rule as u32
}

fn rule_of(node: u32) -> Option<Rule> {
    Rule::ALL.into_iter().find(|r| node_of(*r) == node)
}

/// What node `node` takes, down its left side: a number, or a line.
fn rows(node: u32) -> Vec<Option<N>> {
    match node {
        OTHERS => vec![Some(N::Sees), Some(N::Angle)],
        TURN => Rule::ALL.iter().map(|_| None).chain([Some(N::TurnsOver)]).collect(),
        SPEED => vec![Some(N::Throttle), Some(N::MaxThrottle)],
        ITSELF => vec![None, None],
        _ => match rule_of(node) {
            Some(rule) => rule.of_others().then_some(None).into_iter().chain(rule.numbers().iter().map(|n| Some(*n))).collect(),
            None => Vec::new(),
        },
    }
}

/// The number at `end` of the graph.
fn number_at(end: End, compact: bool, turns: &[Rule]) -> Option<N> {
    if end.gives {
        return None;
    }
    if end.node == TURN {
        return (end.row == turns.len()).then_some(N::TurnsOver);
    }
    if compact && end.node == ITSELF && end.row == 1 {
        return Some(N::Throttle);
    }
    *rows(end.node).get(end.row)?
}

/// The numbers of node `node`, for the pane that types them.
fn numbers_of(node: u32) -> Vec<N> {
    rows(node).into_iter().flatten().collect()
}

/// Whether [`N`] `n` is shown in degrees: the document has it in radians.
pub(super) fn is_angle(n: N) -> bool {
    n == N::Angle
}

/// `n`'s value as it is shown, and what is shown as it is kept.
pub(super) fn shown(n: N, value: f32) -> f32 {
    if is_angle(n) { value.to_degrees() } else { value }
}

pub(super) fn kept(n: N, value: f32) -> f32 {
    if is_angle(n) { value.to_radians() } else { value }
}

/// The least `n` is dragged to. A rule whose strength is 0 is gone, from
/// under the pointer too.
pub(super) fn floor(n: N) -> f32 {
    if Rule::ALL.iter().any(|r| r.strength() == n) { LEAST } else { n.is().ends[0] }
}

/// What a row of a node calls `n`: its title says the rest.
fn short(n: N) -> &'static str {
    match n {
        N::Sees => "As far as",
        N::Angle => "To each side",
        _ => n.is().name,
    }
}

/// What the graph's screen names node `node`.
fn title(node: u32) -> Option<&'static str> {
    match node {
        OTHERS => Some("Neighbours"),
        TURN => Some("Turn"),
        SPEED => Some("Speed"),
        ITSELF => None,
        _ => rule_of(node).map(Rule::name),
    }
}

fn icon(rule: Rule) -> Icon {
    match rule {
        Rule::Forward => Icon::Forward,
        Rule::Middle => Icon::Weld,
        Rule::Align => Icon::Path,
        Rule::Apart => Icon::Scale,
        Rule::Wander => Icon::Noise,
        Rule::Level => Icon::Flatten,
        Rule::Danger => Icon::Warning,
        Rule::Sink => Icon::Target,
    }
}

/// The colour of a rule's line: what it is about.
fn ink(rule: Rule) -> [f32; 4] {
    match rule {
        Rule::Middle | Rule::Align | Rule::Apart => t::LINK,
        Rule::Danger => t::ERROR,
        Rule::Sink => t::OK,
        Rule::Forward | Rule::Wander | Rule::Level => t::GOLD,
    }
}

/// How the flock's creature is shown at the graph's end.
#[derive(Clone, Copy, Default)]
pub(super) struct Itself<'a> {
    pub name: &'a str,
    pub picture: Option<TextureId>,
}

#[derive(Default)]
pub(super) struct Sheet {
    pub view: View,
    compact: bool,
    pub(super) speed_open: bool,
    /// A graph pick reveals the fields even when their inspector band was folded.
    pub(super) reveal_controls: bool,
    /// Where nodes were dragged to. The rest lie where [`laid`] has them.
    places: BTreeMap<u32, [f32; 2]>,
    /// The rules whose line was taken off, with the strength they had.
    aside: BTreeMap<Rule, f32>,
    /// A rule to pick once the flock has it.
    wanted: Option<Rule>,
    /// The flock that is shown.
    of: Option<(u64, usize)>,
    menu: Option<(On, [f32; 2])>,
}

impl Sheet {
    /// It shows flock `index` of world `world`.
    pub(super) fn turn_to(&mut self, world: u64, index: usize) {
        if self.of.replace((world, index)) != Some((world, index)) {
            self.aside.clear();
            self.wanted = None;
            self.speed_open = false;
            self.reveal_controls = false;
            self.view.pick([]);
            self.view.fit_words();
        }
    }

    /// The node that is picked alone.
    fn picked(&self) -> Option<u32> {
        let mut all = self.view.picked.iter();
        let one = all.next().copied().filter(|_| all.next().is_none());
        self.wanted.map(node_of).or(one)
    }

    pub(super) fn pick(&mut self, rule: Rule) {
        self.wanted = Some(rule);
    }

    pub(super) fn inspected(&self, flock: &Flock) -> Option<(&'static str, Vec<N>)> {
        let node = self.picked()?;
        if node == SPEED || node == ITSELF {
            return None;
        }
        if let Some(rule) = rule_of(node)
            && !flock.has(rule) && !self.aside.contains_key(&rule)
        {
            return None;
        }
        Some((title(node)?, numbers_of(node)))
    }

    fn reveal_picked(&mut self) {
        let Some(node) = self.picked() else { return };
        self.reveal_controls = true;
        if node == SPEED || (self.compact && node == ITSELF) {
            self.speed_open = true;
        }
    }

    fn fit_layout(&mut self, [width, height]: [f32; 2]) {
        let wide = 4.0 * canvas::WIDTH + 3.0 * GAP[0] + 2.0 * FIT_EDGE;
        let stack = canvas::node([0.0; 2], rows(TURN).len(), false).size[1]
            + GAP[1] + canvas::node([0.0; 2], rows(SPEED).len(), false).size[1];
        let compact = width < wide || height < stack + 2.0 * FIT_EDGE;
        if self.compact != compact {
            self.compact = compact;
            if compact && self.view.picked.remove(&SPEED) {
                self.view.picked.insert(ITSELF);
            }
            self.view.fit_words();
        }
    }

    /// The rules that have a node.
    fn there(&self, flock: &Flock) -> Vec<Rule> {
        Rule::ALL.into_iter().filter(|r| flock.has(*r) || self.aside.contains_key(r)).collect()
    }

    /// Where every node lies: in columns, but for those dragged elsewhere.
    fn laid(&self, rules: &[Rule]) -> BTreeMap<u32, [f32; 2]> {
        let tall = |node: u32, picture: bool| canvas::node([0.0; 2], rows(node).len(), picture).size[1];
        let gap = if self.compact { COMPACT_GAP } else { GAP };
        let across = canvas::WIDTH + gap[0];
        let mut out = BTreeMap::new();
        let mut y = 0.0;
        for rule in rules {
            out.insert(node_of(*rule), [across, y]);
            y += tall(node_of(*rule), false) + gap[1];
        }
        let middle = (y - gap[1]).max(0.0) * 0.5;
        out.insert(OTHERS, [0.0, 0.0]);
        let turn_h = canvas::node([0.0; 2], turn_rules(rules, self.compact).len() + 1, false).size[1];
        let both = turn_h + if self.compact { 0.0 } else { gap[1] + tall(SPEED, false) };
        let top = (middle - both * 0.5).max(0.0);
        out.insert(TURN, [across * 2.0, top]);
        if !self.compact {
            out.insert(SPEED, [across * 2.0, top + turn_h + gap[1]]);
        }
        let end_y = if self.compact { top } else { (middle - tall(ITSELF, true) * 0.5).max(0.0) };
        out.insert(ITSELF, [across * 3.0, end_y]);
        out.into_iter().map(|(node, at)| (node, self.places.get(&node).copied().unwrap_or(at))).collect()
    }

    fn nodes<'a>(&self, flock: &Flock, itself: Itself<'a>) -> Vec<Node<'a>> {
        let rules = self.there(flock);
        let laid = self.laid(&rules);
        let at = |node: u32| laid.get(&node).copied().unwrap_or_default();
        let value = |n: N, colour: [f32; 4]| {
            let is = n.is();
            // A point is a hundredth of what is offered of it, or a little.
            let step = if is_angle(n) { 1.0 } else if is.ends[1] <= 5.0 { 0.01 } else { 0.05 };
            Dot { name: short(n), does: is.does, colour, joined: false, now: Now::Number { value: shown(n, flock.numbers[n]), step } }
        };
        let gives = |name: &'a str, does: &'a str, colour: [f32; 4], joined: bool| vec![Dot { name, does, colour, joined, now: Now::Nothing }];
        let looks = rules.iter().any(|r| r.of_others() && flock.has(*r));
        let blind = looks && flock.numbers[N::Sees] <= 0.0;
        let mut out = vec![Node {
            id: OTHERS,
            at: at(OTHERS),
            icon: Icon::Show,
            name: "Neighbours",
            does: "The others of the flock that one sees",
            picture: None,
            screen: false,
            middle: false,
            takes: vec![value(N::Sees, t::LINK), value(N::Angle, t::LINK)],
            gives: gives("Seen", "Goes to each rule that is about the others", t::LINK, looks),
            wrong: blind.then_some("They see nobody at 0"),
            off: !looks,
        }];
        for rule in &rules {
            let on = flock.has(*rule);
            let hue = ink(*rule);
            let mut takes: Vec<Dot<'a>> = Vec::new();
            if rule.of_others() {
                takes.push(Dot { name: "Neighbours", does: "The others it sees", colour: t::LINK, joined: true, now: Now::Nothing });
            }
            takes.extend(rule.numbers().iter().map(|n| value(*n, hue)));
            out.push(Node {
                id: node_of(*rule),
                at: at(node_of(*rule)),
                icon: icon(*rule),
                name: rule.name(),
                does: rule.does(),
                picture: None,
                screen: false,
                middle: false,
                takes,
                gives: gives("Pull", "Join it to its place on Turn, and they do it", hue, on),
                wrong: (*rule == Rule::Sink && on && flock.sinks.is_empty()).then_some("The flock has no end: put one down"),
                off: !on,
            });
        }
        let mut pulls: Vec<Dot<'a>> = turn_rules(&rules, self.compact)
            .iter()
            .map(|r| Dot { name: r.name(), does: r.does(), colour: ink(*r), joined: flock.has(*r), now: Now::Nothing })
            .collect();
        pulls.push(value(N::TurnsOver, t::GOLD));
        out.push(Node {
            id: TURN,
            at: at(TURN),
            icon: Icon::Rotate,
            name: "Turn",
            does: "Every pull together is the way one turns",
            picture: None,
            screen: false,
            middle: false,
            takes: pulls,
            gives: gives("Direction", "The way it goes", t::OK, true),
            wrong: None,
            off: false,
        });
        let still = flock.numbers[N::Throttle] <= 0.0 && flock.numbers[N::MaxThrottle] <= 0.0;
        if !self.compact {
            out.push(Node {
                id: SPEED,
                at: at(SPEED),
                icon: Icon::Profile,
                name: "Speed",
                does: "How fast one goes, as a part of the creature's own speed",
                picture: None,
                screen: false,
                middle: false,
                takes: vec![value(N::Throttle, t::OK), value(N::MaxThrottle, t::OK)],
                gives: gives("Pace", "How fast it goes", t::OK, true),
                wrong: still.then_some("They stay where they are at 0"),
                off: false,
            });
        }
        let speed = if self.compact {
            Dot { name: "Speed", ..value(N::Throttle, t::OK) }
        } else {
            Dot { name: "Speed", does: "How fast it goes", colour: t::OK, joined: true, now: Now::Nothing }
        };
        out.push(Node {
            id: ITSELF,
            at: at(ITSELF),
            icon: Icon::Creature,
            name: itself.name,
            does: if self.compact { "Pick it to show both speed controls" } else { "Each of the flock" },
            picture: (!self.compact).then_some(itself.picture),
            screen: false,
            middle: false,
            takes: vec![
                Dot { name: "Direction", does: "The way it goes", colour: t::OK, joined: true, now: Now::Nothing },
                speed,
            ],
            gives: Vec::new(),
            wrong: (self.compact && still).then_some("They stay where they are at 0"),
            off: false,
        });
        out
    }

    /// Draws the flock as a graph, `size` large. What was asked of the
    /// flock, and why a line cannot go where it was let go.
    pub(super) fn show(&mut self, ui: &Ui, flock: &Flock, index: usize, itself: Itself<'_>, size: [f32; 2], off: Option<&str>) -> (Vec<CreatureAction>, Vec<Ask>) {
        self.fit_layout(size);
        self.aside.retain(|r, _| !flock.has(*r));
        if let Some(rule) = self.wanted.take_if(|r| flock.has(*r)) {
            self.view.pick([node_of(rule)]);
        }
        let nodes = self.nodes(flock, itself);
        let rules = self.there(flock);
        let wires = wires(&rules, flock, self.compact);
        let turns = turn_rules(&rules, self.compact);
        let joins = |from, to| joins(from, to, turns);
        let hits = Canvas { id: "creature", nodes: &nodes, wires: &wires, groups: &[], joins: &joins, off }.show(ui, size, &mut self.view);
        let (mut acts, mut asks) = (Vec::new(), Vec::new());
        for hit in hits {
            self.answer(ui, flock, index, hit, &mut acts, &mut asks);
        }
        if let Some(_menu) = menu::popup(ui, MENU)
            && let Some((on, at)) = self.menu
        {
            self.rows(ui, flock, index, on, at, &mut acts, &mut asks);
        }
        (acts, asks)
    }

    fn answer(&mut self, ui: &Ui, flock: &Flock, index: usize, hit: Hit, acts: &mut Vec<CreatureAction>, asks: &mut Vec<Ask>) {
        match hit {
            Hit::Menu { on, at, anchor } => {
                self.menu = Some((on, at));
                menu::open_at(ui, MENU, anchor);
            }
            Hit::Add(at) => {
                self.menu = Some((On::Sheet, at));
                menu::open_here(ui, MENU);
            }
            Hit::Value(end) => {
                self.wanted = None;
                self.view.pick([end.node]);
                self.reveal_picked();
                asks.push(Ask::Type);
            }
            Hit::Picked => {
                self.wanted = None;
                self.reveal_picked();
            }
            Hit::Picture(_) => asks.push(Ask::Look),
            hit => acts.extend(self.edit(flock, index, hit)),
        }
    }

    /// The edits `hit` is of flock `index`.
    fn edit(&mut self, flock: &Flock, index: usize, hit: Hit) -> Vec<CreatureAction> {
        let change = |change: Change, drag: bool| CreatureAction::Change { flock: index, change, drag };
        let rules = self.there(flock);
        let turns = turn_rules(&rules, self.compact);
        match hit {
            Hit::Moved { places, .. } => {
                self.places.extend(places);
                Vec::new()
            }
            Hit::Number { end, value, done } => {
                let Some(n) = number_at(end, self.compact, turns) else { return Vec::new() };
                let set = change(Change::Number(n, kept(n, value.clamp(floor(n), n.is().ends[1]))), true);
                [set].into_iter().chain(done.then_some(CreatureAction::EndGesture)).collect()
            }
            Hit::Join { from, .. } => rule_of(from.node).map_or_else(Vec::new, |r| self.join(flock, index, r)),
            // A new line from Turn's own dot, or one to nothing: the rule
            // that belongs there.
            Hit::Loose { end, at } if end.node == TURN && !end.gives => match turns.get(end.row) {
                Some(rule) if !flock.has(*rule) => {
                    self.places.entry(node_of(*rule)).or_insert(at);
                    self.join(flock, index, *rule)
                }
                _ => Vec::new(),
            },
            Hit::Cut(end) => {
                let rule = if end.node == TURN { turns.get(end.row).copied() } else { rule_of(end.node) };
                rule.map_or_else(Vec::new, |r| self.cut(flock, index, r).into_iter().collect())
            }
            Hit::Delete => self.delete(flock, index),
            _ => Vec::new(),
        }
    }

    pub(super) fn has_picked_rule(&self) -> bool {
        self.view.picked.iter().any(|&node| rule_of(node).is_some())
    }

    pub(super) fn delete(&mut self, flock: &Flock, index: usize) -> Vec<CreatureAction> {
        let rules: Vec<Rule> = self.view.picked.iter().filter_map(|&node| rule_of(node)).collect();
        self.view.pick([]);
        self.aside.retain(|rule, _| !rules.contains(rule));
        let out: Vec<_> = rules.into_iter().filter(|&rule| flock.has(rule))
            .map(|rule| CreatureAction::Change { flock: index, change: Change::Rule(rule, false), drag: true })
            .collect();
        let end = (!out.is_empty()).then_some(CreatureAction::EndGesture);
        out.into_iter().chain(end).collect()
    }

    /// `rule` works, as strong as it was when its line was taken off.
    fn join(&mut self, flock: &Flock, index: usize, rule: Rule) -> Vec<CreatureAction> {
        if flock.has(rule) {
            return Vec::new();
        }
        let change = match self.aside.remove(&rule) {
            Some(strength) => Change::Number(rule.strength(), strength),
            None => Change::Rule(rule, true),
        };
        vec![CreatureAction::Change { flock: index, change, drag: false }]
    }

    /// `rule` stops, and its node stays beside the rest.
    fn cut(&mut self, flock: &Flock, index: usize, rule: Rule) -> Option<CreatureAction> {
        flock.has(rule).then(|| {
            self.aside.insert(rule, flock.numbers[rule.strength()]);
            CreatureAction::Change { flock: index, change: Change::Rule(rule, false), drag: false }
        })
    }

    fn rows(&mut self, ui: &Ui, flock: &Flock, index: usize, on: On, at: [f32; 2], acts: &mut Vec<CreatureAction>, asks: &mut Vec<Ask>) {
        if on == On::Node(ITSELF) {
            if MenuRow::new("behaviour-open-model", "Open model").does("Opens the creature's own tag")
                .icon(Icon::Creature).off(flock.creature.is_empty().then_some("Pick a creature first")).show(ui)
            {
                asks.push(Ask::Look);
            }
            menu::rule(ui);
        }
        let rule = match on {
            On::Node(node) => rule_of(node),
            On::Wire(end) if end.node == TURN => turn_rules(&self.there(flock), self.compact).get(end.row).copied(),
            On::Wire(end) => rule_of(end.node),
            On::Sheet => None,
        };
        if let Some(rule) = rule {
            if flock.has(rule) {
                if MenuRow::new("behaviour-cut", "Stop it").does("They no longer do this. The node stays, to be joined again").icon(Icon::Pause).show(ui) {
                    acts.extend(self.cut(flock, index, rule));
                }
            } else if MenuRow::new("behaviour-join", "Join it again").icon(Icon::Play).show(ui) {
                acts.extend(self.join(flock, index, rule));
            }
            if MenuRow::new("behaviour-delete", "Take it out").icon(Icon::Delete).key(Bound::Own("Delete")).danger().show(ui) {
                self.view.pick([node_of(rule)]);
                acts.extend(self.edit(flock, index, Hit::Delete));
            }
            return;
        }
        if let Some(rule) = missing(ui, flock) {
            self.places.entry(node_of(rule)).or_insert(at);
            acts.extend(self.join(flock, index, rule));
        }
        menu::rule(ui);
        menu::sub(ui, "behaviour-start", "Start from", "Puts all the numbers to those of one way of going about", None, || {
            for m in &MANNERS {
                if MenuRow::new(&format!("behaviour-{}", m.id), m.name).does(m.does).check(flock.manner() == Some(m)).show(ui) {
                    acts.push(CreatureAction::Change { flock: index, change: Change::Manner(m), drag: false });
                }
            }
        });
        if MenuRow::new("behaviour-fit", "Fit the whole graph").icon(Icon::Fit).show(ui) {
            self.view.fit(false);
        }
        if MenuRow::new("behaviour-sort", "Sort into columns").icon(Icon::Sort).show(ui) {
            self.sort();
        }
    }

    /// Every node back in its column.
    pub(super) fn sort(&mut self) {
        self.places.clear();
        self.view.fit(false);
    }

    /// The list of rules to add, in a menu that is open. Whether one was.
    pub(super) fn add_row(&mut self, ui: &Ui, flock: &Flock, index: usize) -> Vec<CreatureAction> {
        missing(ui, flock).map_or_else(Vec::new, |rule| {
            self.pick(rule);
            self.join(flock, index, rule)
        })
    }
}

/// What the graph asks of the screen, and not of the flock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    /// Type the number that was pressed: the pane has its field.
    Type,
    /// Open the creature itself.
    Look,
}

/// A row for each rule `flock` is without. The one picked.
fn missing(ui: &Ui, flock: &Flock) -> Option<Rule> {
    let mut picked = None;
    menu::group(ui, "Add");
    for rule in Rule::ALL {
        let off = flock.has(rule).then_some("They do this already");
        if MenuRow::new(&format!("behaviour-add-{}", rule.id()), rule.name()).does(rule.does()).icon(icon(rule)).off(off).show(ui) {
            picked = Some(rule);
        }
    }
    picked
}

/// A short dock shows ports for active rules and rules available to rejoin.
fn turn_rules(rules: &[Rule], compact: bool) -> &[Rule] {
    if compact { rules } else { &Rule::ALL }
}

/// The lines there are: from the neighbours to the rules about them, from
/// each rule the flock has to Turn, and on to the creature.
fn wires(rules: &[Rule], flock: &Flock, compact: bool) -> Vec<Wire<'static>> {
    let wire = |from: u32, to: u32, row: usize| Wire { from: End { node: from, row: 0, gives: true }, to: End { node: to, row, gives: false }, bends: &[], broken: false, words: "" };
    let sees = rules.iter().filter(|r| r.of_others()).map(|r| wire(OTHERS, node_of(*r), 0));
    let pulls = turn_rules(rules, compact).iter().enumerate().filter(|(_, r)| flock.has(**r)).map(|(row, r)| wire(node_of(*r), TURN, row));
    sees.chain(pulls).chain([wire(TURN, ITSELF, 0)])
        .chain((!compact).then(|| wire(SPEED, ITSELF, 1))).collect()
}

/// Every pull has one place on Turn, and the other lines are always there.
fn joins(from: End, to: End, turns: &[Rule]) -> Result<(), String> {
    match (rule_of(from.node), to.node) {
        (Some(rule), TURN) if turns.get(to.row) == Some(&rule) => Ok(()),
        (Some(rule), _) => Err(format!("Join it to {} on Turn", rule.name())),
        _ => Err("Only a rule's line can be put elsewhere".into()),
    }
}

#[cfg(test)]
mod tests {
    use ::content::creatures_doc::{Manner, Sink};

    use super::*;

    fn birds() -> Flock {
        let mut flock = Flock { creature: "crea:a\\gull".into(), ..Flock::default() };
        flock.go_about(Manner::from_id("birds").unwrap());
        flock
    }

    fn node(sheet: &Sheet, flock: &Flock, id: u32) -> Option<Node<'static>> {
        sheet.nodes(flock, Itself { name: "Gull", picture: None }).into_iter().find(|n| n.id == id)
    }

    #[test]
    fn each_rule_a_flock_has_is_a_node_joined_to_its_place() {
        let (flock, sheet) = (birds(), Sheet::default());
        let there = sheet.there(&flock);
        assert_eq!(there, Rule::ALL.into_iter().filter(|r| flock.has(*r)).collect::<Vec<_>>());
        let wires = wires(&there, &flock, false);
        for rule in Rule::ALL {
            let row = Rule::ALL.iter().position(|r| *r == rule).unwrap();
            let joined = wires.iter().any(|w| w.from.node == node_of(rule) && w.to == End { node: TURN, row, gives: false });
            assert_eq!(joined, flock.has(rule), "{rule:?}");
            assert_eq!(node(&sheet, &flock, node_of(rule)).is_some(), flock.has(rule), "{rule:?}");
        }
        // Every wire goes from a row there is to a row there is.
        for w in &wires {
            let (from, to) = (node(&sheet, &flock, w.from.node).unwrap(), node(&sheet, &flock, w.to.node).unwrap());
            assert!(from.gives[w.from.row].joined && to.takes[w.to.row].joined, "{w:?}");
        }
    }

    #[test]
    fn a_nodes_rows_are_the_numbers_a_drag_of_them_sets() {
        let (flock, mut sheet) = (birds(), Sheet::default());
        for n in sheet.nodes(&flock, Itself::default()) {
            for (row, dot) in n.takes.iter().enumerate() {
                let end = End { node: n.id, row, gives: false };
                let Now::Number { value, .. } = dot.now else {
                    assert_eq!(number_at(end, false, &Rule::ALL), None, "{} {}", n.name, dot.name);
                    continue;
                };
                let of = number_at(end, false, &Rule::ALL).unwrap();
                assert!((kept(of, value) - flock.numbers[of]).abs() < 1e-4, "{}", dot.name);
                assert_eq!(short(of), dot.name);
            }
        }
        let end = End { node: OTHERS, row: 1, gives: false };
        let acts = sheet.edit(&flock, 3, Hit::Number { end, value: 90.0, done: true });
        let [CreatureAction::Change { flock: 3, change: Change::Number(N::Angle, v), drag: true }, CreatureAction::EndGesture] = acts[..] else {
            panic!("{acts:?}")
        };
        assert!((v - std::f32::consts::FRAC_PI_2).abs() < 1e-5, "degrees are shown, radians kept");
        // A strength is never dragged to nothing, and nothing past its end.
        let end = End { node: node_of(Rule::Forward), row: 0, gives: false };
        let drag = |sheet: &mut Sheet, value: f32| match sheet.edit(&flock, 0, Hit::Number { end, value, done: false })[..] {
            [CreatureAction::Change { change: Change::Number(N::Forward, v), .. }] => v,
            ref other => panic!("{other:?}"),
        };
        assert_eq!([drag(&mut sheet, -4.0), drag(&mut sheet, 99.0)], [LEAST, N::Forward.is().ends[1]]);
    }

    #[test]
    fn a_line_taken_off_stops_the_rule_and_joined_again_it_is_as_strong() {
        let (mut flock, mut sheet) = (birds(), Sheet::default());
        flock.numbers[N::Apart] = 1.75;
        let row = Rule::ALL.iter().position(|r| *r == Rule::Apart).unwrap();
        let to = End { node: TURN, row, gives: false };
        let acts = sheet.edit(&flock, 0, Hit::Cut(to));
        assert_eq!(acts, [CreatureAction::Change { flock: 0, change: Change::Rule(Rule::Apart, false), drag: false }]);
        flock.rule(Rule::Apart, false);
        assert!(node(&sheet, &flock, node_of(Rule::Apart)).is_some_and(|n| n.off), "it stays beside the rest");
        let from = End { node: node_of(Rule::Apart), row: 0, gives: true };
        assert_eq!(joins(from, to, &Rule::ALL), Ok(()));
        assert!(joins(from, End { row: row + 1, ..to }, &Rule::ALL).is_err());
        assert!(joins(End { node: OTHERS, row: 0, gives: true }, to, &Rule::ALL).is_err());
        let acts = sheet.edit(&flock, 0, Hit::Join { from, to, was: None });
        assert_eq!(acts, [CreatureAction::Change { flock: 0, change: Change::Number(N::Apart, 1.75), drag: false }]);
    }

    #[test]
    fn a_line_from_turn_to_nothing_adds_the_rule_of_that_place() {
        let (flock, mut sheet) = (birds(), Sheet::default());
        let row = Rule::ALL.iter().position(|r| *r == Rule::Danger).unwrap();
        let end = End { node: TURN, row, gives: false };
        let acts = sheet.edit(&flock, 0, Hit::Loose { end, at: [40.0, 8.0] });
        assert_eq!(acts, [CreatureAction::Change { flock: 0, change: Change::Rule(Rule::Danger, true), drag: false }]);
        let mut with = flock.clone();
        with.rule(Rule::Danger, true);
        assert_eq!(node(&sheet, &with, node_of(Rule::Danger)).unwrap().at, [40.0, 8.0]);
        // One it has already is not put there twice.
        let row = Rule::ALL.iter().position(|r| *r == Rule::Forward).unwrap();
        assert!(sheet.edit(&flock, 0, Hit::Loose { end: End { row, ..end }, at: [0.0; 2] }).is_empty());
    }

    #[test]
    fn delete_takes_out_the_picked_rules_as_one_step_and_nothing_else() {
        let (flock, mut sheet) = (birds(), Sheet::default());
        sheet.view.pick([TURN, node_of(Rule::Middle), node_of(Rule::Align)]);
        let acts = sheet.edit(&flock, 0, Hit::Delete);
        assert_eq!(acts.len(), 3);
        assert_eq!(acts.last(), Some(&CreatureAction::EndGesture));
        sheet.view.pick([TURN, SPEED]);
        assert!(sheet.edit(&flock, 0, Hit::Delete).is_empty());
    }

    #[test]
    fn no_two_nodes_lie_on_each_other() {
        let mut flock = birds();
        Rule::ALL.into_iter().for_each(|r| flock.rule(r, true));
        let nodes = Sheet::default().nodes(&flock, Itself::default());
        assert_eq!(nodes.len(), Rule::ALL.len() + 4);
        let boxes: Vec<_> = nodes.iter().map(|n| canvas::node(n.at, n.takes.len().max(n.gives.len()), n.picture.is_some())).collect();
        for (i, a) in boxes.iter().enumerate() {
            for (j, b) in boxes.iter().enumerate().skip(i + 1) {
                assert!(!a.meets(b), "{} and {}", nodes[i].name, nodes[j].name);
            }
        }
    }

    #[test]
    fn a_short_dock_folds_speed_into_the_creature_and_remaps_rule_ports() {
        let flock = birds();
        let mut sheet = Sheet::default();
        sheet.fit_layout([1100.0, 480.0]);
        assert!(node(&sheet, &flock, SPEED).is_some());
        let wide = wires(&sheet.there(&flock), &flock, false);
        sheet.view.pick([SPEED]);
        sheet.fit_layout([1100.0, 240.0]);
        assert_eq!(sheet.picked(), Some(ITSELF));
        assert!(node(&sheet, &flock, SPEED).is_none());
        let rules = sheet.there(&flock);
        let compact = wires(&rules, &flock, true);
        assert_eq!(wide.len(), compact.len() + 1);
        assert!(compact.iter().all(|w| w.from.node != SPEED));
        let turn = node(&sheet, &flock, TURN).unwrap();
        assert_eq!(turn.takes.len(), rules.len() + 1);
        for wire in compact.iter().filter(|w| w.to.node == TURN) {
            assert_eq!(joins(wire.from, wire.to, &rules), Ok(()));
            assert_eq!(turn.takes[wire.to.row].name, rule_of(wire.from.node).unwrap().name());
            let acts = sheet.edit(&flock, 3, Hit::Cut(wire.to));
            assert_eq!(acts, [CreatureAction::Change { flock: 3, change: Change::Rule(rules[wire.to.row], false), drag: false }]);
        }
        let creature = node(&sheet, &flock, ITSELF).unwrap();
        assert!(matches!(creature.takes[1].now, Now::Number { value, .. } if value == flock.numbers[N::Throttle]));
        let end = End { node: ITSELF, row: 1, gives: false };
        assert_eq!(
            sheet.edit(&flock, 3, Hit::Number { end, value: 0.5, done: true }),
            [CreatureAction::Change { flock: 3, change: Change::Number(N::Throttle, 0.5), drag: true }, CreatureAction::EndGesture],
        );
        sheet.reveal_picked();
        assert!(sheet.speed_open && sheet.reveal_controls);
        sheet.fit_layout([1100.0, 480.0]);
        assert!(node(&sheet, &flock, SPEED).is_some());
    }

    #[test]
    fn the_inspector_follows_one_rule_and_clears_an_absent_or_multiple_pick() {
        let mut flock = birds();
        let mut sheet = Sheet::default();
        sheet.view.pick([node_of(Rule::Middle)]);
        assert_eq!(sheet.inspected(&flock), Some((Rule::Middle.name(), Rule::Middle.numbers().to_vec())));
        flock.rule(Rule::Middle, false);
        assert_eq!(sheet.inspected(&flock), None);
        sheet.view.pick([TURN, node_of(Rule::Apart)]);
        assert_eq!(sheet.inspected(&flock), None);
        sheet.view.pick([TURN]);
        assert_eq!(sheet.inspected(&flock), Some(("Turn", vec![N::TurnsOver])));
    }

    #[test]
    fn a_flock_with_no_end_says_so_on_the_rule_that_wants_one() {
        let mut flock = birds();
        flock.rule(Rule::Sink, true);
        let wrong = |flock: &Flock| node(&Sheet::default(), flock, node_of(Rule::Sink)).unwrap().wrong;
        assert!(wrong(&flock).is_some());
        flock.sinks.push(Sink::default());
        assert_eq!(wrong(&flock), None);
    }
}
