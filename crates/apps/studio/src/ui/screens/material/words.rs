//! What a material's nodes are called and coloured on the screen, and what
//! is wrong with one: the parts with nothing to draw, so they are tested
//! without a window.

use std::collections::BTreeSet;

use map::FourCC;
use shader_edit::graph::{self, Combine, Cover, Graph, Kind, MAX_NODES, MAX_TEXTURES, NodeId, ObjectColour, Op, Sum, Type, Value, Wave};

use crate::app::tag_doc::TagDoc;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::wire;

pub(super) const BITM: FourCC = FourCC(*b"bitm");

/// The list of nodes to add, by what they are for.
pub(super) const GROUPS: [&str; 6] = ["Pictures", "Colour", "Shape and light", "Movement", "Numbers", "The object"];

/// Which of [`GROUPS`] a kind is in.
pub(super) fn group(kind: &Kind) -> usize {
    match kind {
        Kind::Texture { .. } | Kind::Normal { .. } | Kind::Detail { .. } => 0,
        Kind::Colour | Kind::Tint | Kind::Glow | Kind::Mask | Kind::Combine { .. } | Kind::Split => 1,
        Kind::Surface | Kind::Fresnel | Kind::Reflection | Kind::MixNormals => 2,
        Kind::Scroll | Kind::Distort | Kind::Pulse { .. } | Kind::Noise | Kind::Lines | Kind::Time => 3,
        Kind::Number | Kind::Range | Kind::Sum { .. } => 4,
        Kind::Damage | Kind::TeamColour { .. } | Kind::Object { .. } => 5,
    }
}

pub(super) fn icon(kind: &Kind) -> Icon {
    match kind {
        Kind::Surface => Icon::Material,
        Kind::Texture { .. } | Kind::Normal { .. } | Kind::Detail { .. } => Icon::Picture,
        Kind::Colour => Icon::Colour,
        Kind::Number | Kind::Sum { .. } => Icon::Measure,
        Kind::Tint => Icon::Paint,
        Kind::Glow => Icon::Light,
        Kind::Fresnel | Kind::Range => Icon::Curve,
        Kind::Reflection => Icon::Sky,
        Kind::Scroll => Icon::Move,
        Kind::Distort | Kind::Pulse { .. } => Icon::Wave,
        Kind::Noise => Icon::Noise,
        Kind::Lines => Icon::List,
        Kind::Mask | Kind::MixNormals | Kind::Combine { .. } => Icon::Layers,
        Kind::Damage => Icon::Skull,
        Kind::TeamColour { .. } => Icon::Flag,
        Kind::Object { .. } => Icon::Crate,
        Kind::Time => Icon::Clock,
        Kind::Split => Icon::Split,
    }
}

pub(super) fn ink(ty: Type) -> [f32; 4] {
    match ty {
        Type::Colour => wire::COLOUR,
        Type::Number => wire::NUMBER,
        Type::Direction => wire::DIRECTION,
        Type::Uv => wire::PLACE,
    }
}

/// Whether the preview has to play to show what a node does.
pub(super) fn moves(kind: &Kind) -> bool {
    matches!(kind, Kind::Time | Kind::Scroll | Kind::Pulse { .. } | Kind::Lines)
}

/// Whether the preview's health and shield change what the graph shows.
pub(super) fn hurts(graph: &Graph) -> bool {
    graph.nodes.iter().any(|n| n.kind == Kind::Damage)
}

/// The kind with another picture.
pub(super) fn with_picture(kind: &Kind, path: &str) -> Kind {
    let mut kind = kind.clone();
    if let Kind::Texture { picture, .. } | Kind::Normal { picture, .. } | Kind::Detail { picture } = &mut kind {
        path.clone_into(picture);
    }
    kind
}

/// The settings of a kind a list picks: its name, what there is and which
/// it has.
pub(super) fn choice(kind: &Kind) -> Option<(&'static str, &'static str, &'static [&'static str], usize)> {
    Some(match kind {
        Kind::Texture { repeat, .. } | Kind::Normal { repeat, .. } => ("Edges", "What is past the picture's edges", &["Repeat", "Hold the edge"], usize::from(!*repeat)),
        Kind::Pulse { wave } => ("Shape", "How it rises and falls", &["Sine", "Straight", "Up, then back", "On and off"], match wave {
            Wave::Smooth => 0,
            Wave::Triangle => 1,
            Wave::Saw => 2,
            Wave::Blink => 3,
        }),
        Kind::TeamColour { which } => ("Which", "Which of the object's colours. A player's armour takes the team's in the first", &["First", "Second", "Third", "Fourth"], match which {
            ObjectColour::Primary => 0,
            ObjectColour::Secondary => 1,
            ObjectColour::Tertiary => 2,
            ObjectColour::Quaternary => 3,
        }),
        Kind::Sum { sum } => ("How", "What is done with the two numbers", &["Add", "Take away", "Multiply", "To the power of", "The smaller", "The larger"], match sum {
            Sum::Add => 0,
            Sum::Subtract => 1,
            Sum::Multiply => 2,
            Sum::Power => 3,
            Sum::Smaller => 4,
            Sum::Larger => 5,
        }),
        Kind::Combine { how } => ("How", "What is done with the two colours", &["Add", "Multiply", "Screen"], match how {
            Combine::Add => 0,
            Combine::Multiply => 1,
            Combine::Screen => 2,
        }),
        _ => return None,
    })
}

/// The kind with choice `n` of [`choice`].
pub(super) fn chosen(kind: &Kind, n: usize) -> Kind {
    let mut kind = kind.clone();
    match &mut kind {
        Kind::Texture { repeat, .. } | Kind::Normal { repeat, .. } => *repeat = n == 0,
        Kind::Pulse { wave } => *wave = [Wave::Smooth, Wave::Triangle, Wave::Saw, Wave::Blink][n.min(3)],
        Kind::TeamColour { which } => {
            *which = [ObjectColour::Primary, ObjectColour::Secondary, ObjectColour::Tertiary, ObjectColour::Quaternary][n.min(3)];
        }
        Kind::Sum { sum } => *sum = [Sum::Add, Sum::Subtract, Sum::Multiply, Sum::Power, Sum::Smaller, Sum::Larger][n.min(5)],
        Kind::Combine { how } => *how = [Combine::Add, Combine::Multiply, Combine::Screen][n.min(2)],
        _ => {}
    }
    kind
}

pub(super) const COVERS: [(Cover, &str); 4] =
    [(Cover::Solid, "Solid"), (Cover::CutOut, "Solid, with holes"), (Cover::Blend, "See-through"), (Cover::Add, "Adds light")];

/// A number with no more places than it needs, two at most.
pub(super) fn number(v: f32) -> String {
    let text = format!("{v:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text.is_empty() || text == "-0" { "0".to_owned() } else { text.to_owned() }
}

/// A value in words: `0.5`, `10 × 10`, `#d99a4e`.
pub(super) fn value(v: Value) -> String {
    match v {
        Value::Number(v) => number(v),
        Value::Uv([x, y]) => format!("{} \u{d7} {}", number(x), number(y)),
        Value::Colour(c) => hex(c),
    }
}

pub(super) fn hex(c: [f32; 3]) -> String {
    let [r, g, b] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The last part of a tag's path.
pub(super) fn leaf(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// How long ago, in words.
pub(super) fn ago(seconds: f64) -> String {
    let some = |n: f64, one: &str| {
        let n = n.floor();
        format!("{n} {one}{} old", if n == 1.0 { "" } else { "s" })
    };
    match seconds {
        s if s < 60.0 => some(s.max(1.0), "second"),
        s if s < 3600.0 => some(s / 60.0, "minute"),
        s => some(s / 3600.0, "hour"),
    }
}

/// How a problem is put right by one press.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Fix {
    /// Edits, and what the press says.
    Edit(String, Vec<Op>),
    /// Pick a picture for the node.
    Picture,
}

/// Something wrong with a graph. `error` stops it being drawn as it is.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Wrong {
    pub node: Option<NodeId>,
    /// In a few words, beside the node.
    pub short: String,
    pub why: String,
    pub error: bool,
    pub fix: Option<Fix>,
    pub missing_picture: Option<String>,
}

/// How many letters two names differ by: how near a missing picture's
/// name another is.
fn apart(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut last = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let here = if x == *y { last } else { 1 + last.min(row[j]).min(row[j + 1]) };
            last = std::mem::replace(&mut row[j + 1], here);
        }
    }
    row[b.len()]
}

/// The picture whose name is nearest `path`'s, when one is near enough to
/// be meant: the same name in another folder before a name that differs.
pub(super) fn nearest<'a>(path: &str, pictures: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let name = leaf(path).to_lowercase();
    let most = name.chars().count() / 3;
    pictures
        .map(|p| (apart(&name, &leaf(p).to_lowercase()), p))
        .filter(|(far, _)| *far <= most)
        .min_by_key(|(far, p)| (*far, apart(path, p)))
        .map(|(_, p)| p)
}

/// Everything wrong with `graph` beside the pictures of `doc`; none of them
/// are looked for while no map is open.
pub(super) fn wrong(graph: &Graph, doc: &TagDoc) -> Vec<Wrong> {
    let pictures: BTreeSet<&str> = doc.tags().iter().filter(|t| t.group == BITM).map(|t| t.name.as_str()).collect();
    wrong_beside(graph, &pictures)
}

fn wrong_beside(graph: &Graph, pictures: &BTreeSet<&str>) -> Vec<Wrong> {
    let mut out: Vec<Wrong> = graph
        .problems()
        .into_iter()
        .map(|p| Wrong { node: p.node, short: p.why.clone(), why: p.why, error: true, fix: None, missing_picture: None })
        .collect();
    let used = read(graph);
    for n in &graph.nodes {
        let Some(path) = n.kind.picture() else { continue };
        let title = n.title();
        // One that nothing reads stops nothing.
        let error = used.contains(&n.id);
        if path.is_empty() {
            let why = format!("{title} has no picture");
            out.push(Wrong { node: Some(n.id), short: "It has no picture. Pick one".to_owned(), why, error: false, fix: Some(Fix::Picture), missing_picture: None });
        } else if !pictures.is_empty() && !pictures.contains(path) {
            let near = nearest(path, pictures.iter().copied());
            let fix = near.map_or(Fix::Picture, |to| {
                Fix::Edit(format!("Use {}", leaf(to)), vec![Op::Settings { node: n.id, kind: with_picture(&n.kind, to) }])
            });
            let short = "Its picture is gone".to_owned();
            out.push(Wrong { node: Some(n.id), why: format!("{title} has a picture that is not in this level"), short, error, fix: Some(fix), missing_picture: Some(path.to_owned()) });
        }
    }
    // A disconnected overlay is different from one with a chosen solid colour.
    // Taking it out must keep the original colour flowing to every consumer.
    for n in graph.nodes.iter().filter(|n| !n.off && n.kind == Kind::Mask && used.contains(&n.id)) {
        let over = graph.source(n.id, "over");
        let gone = over.is_some_and(|end| out.iter().any(|w| w.node == Some(end.node) && w.missing_picture.is_some()));
        if graph.source(n.id, "under").is_some()
            && (gone || (over.is_none() && !n.values.contains_key("over")))
            && (graph.source(n.id, "mask").is_some() || !matches!(n.value("mask"), Some(Value::Number(v)) if v <= 0.0))
        {
            let why = format!("{} has nothing over it", n.title());
            let fix = Fix::Edit(format!("Take {} out", n.title()), vec![Op::TakeOut { nodes: vec![n.id] }]);
            out.push(Wrong { node: Some(n.id), short: why.clone(), why, error: gone, fix: Some(fix), missing_picture: None });
        }
    }
    // Only claim full white when both inputs have known constant values.
    if let Some(surface) = graph.surface() {
        let white = |port: &str| {
            let value = match graph.source(surface.id, port) {
                None => surface.value(port),
                Some(end) => graph.node(end.node)
                    .filter(|n| matches!(n.kind, Kind::Colour | Kind::Number) && graph.source(n.id, "value").is_none())
                    .and_then(|n| n.value("value")),
            };
            match value {
                Some(Value::Colour(rgb)) => rgb.into_iter().all(|v| v >= 1.0),
                Some(Value::Number(v)) => v >= 1.0,
                _ => false,
            }
        };
        if white("colour") && white("reflection") {
            let why = "Colour and Reflection both reach full white".to_owned();
            out.push(Wrong { node: Some(surface.id), short: why.clone(), why, error: false, fix: None, missing_picture: None });
        }
    }
    let cost = cost(graph);
    if let Some((node, why)) = cost.excess {
        out.insert(0, Wrong { node: Some(node), short: why.clone(), why, error: true, fix: None, missing_picture: None });
    }
    if out.iter().all(|w| !w.error)
        && let Err(e) = graph.compile()
    {
        out.push(Wrong { node: None, short: e.to_string(), why: e.to_string(), error: true, fix: None, missing_picture: None });
    }
    for n in graph.nodes.iter().filter(|n| !used.contains(&n.id)) {
        let title = n.title();
        let fix = Fix::Edit(format!("Take {title} out"), vec![Op::Remove { nodes: vec![n.id] }]);
        out.push(Wrong { node: Some(n.id), short: "Nothing uses it".to_owned(), why: format!("Nothing uses {title}"), error: false, fix: Some(fix), missing_picture: None });
    }
    out.sort_by_key(|w| !w.error);
    out
}

/// The nodes the surface reads, by any way, and the surface.
pub(super) fn read(graph: &Graph) -> BTreeSet<NodeId> {
    let mut seen = BTreeSet::new();
    let mut open: Vec<NodeId> = graph.surface().map(|s| s.id).into_iter().collect();
    while let Some(at) = open.pop() {
        if seen.insert(at) {
            open.extend(graph.wires.iter().filter(|w| w.to.node == at).map(|w| w.from.node));
        }
    }
    seen
}

pub(super) struct Cost {
    pub pictures: usize,
    pub functions: usize,
    pub slots: usize,
    pub excess: Option<(NodeId, String)>,
}

/// Mirror the compiler's input order even on a graph too large to compile.
/// Slots are reserved by every input with a default, including wired ones.
pub(super) fn cost(g: &Graph) -> Cost {
    fn visit(g: &Graph, id: NodeId, seen: &mut BTreeSet<NodeId>, order: &mut Vec<NodeId>) {
        if !seen.insert(id) { return; }
        let mut sources: Vec<_> = g.wires.iter().filter(|w| w.to.node == id).map(|w| (&w.to.port, w.from.node)).collect();
        sources.sort_unstable();
        for (_, child) in sources { visit(g, child, seen, order); }
        order.push(id);
    }
    let slots = g.slots();
    let mut excess = g.nodes.get(MAX_NODES).map(|n| (n.id, format!("More than {MAX_NODES} nodes")))
        .or_else(|| slots.get(graph::MAX_VALUES).map(|s| (s.node, format!("More than {} value slots", graph::MAX_VALUES))));
    let mut order = Vec::new();
    if let Some(n) = g.surface() { visit(g, n.id, &mut BTreeSet::new(), &mut order); }
    let (mut pictures, mut functions) = (BTreeSet::new(), BTreeSet::new());
    for id in order {
        let Some(n) = g.node(id).filter(|n| !n.off) else { continue };
        if let Some(path) = n.kind.picture().filter(|p| !p.is_empty()) {
            let repeat = !matches!(&n.kind, Kind::Texture { repeat: false, .. } | Kind::Normal { repeat: false, .. });
            if pictures.insert((path, repeat)) && pictures.len() > MAX_TEXTURES {
                excess.get_or_insert((id, format!("More than {MAX_TEXTURES} picture bindings")));
            }
        }
        if let Kind::Object { function } = &n.kind
            && !function.is_empty() && functions.insert(function) && functions.len() > graph::MAX_FUNCTIONS {
            excess.get_or_insert((id, format!("More than {} object functions", graph::MAX_FUNCTIONS)));
        }
    }
    Cost { slots: slots.len(), pictures: pictures.len(), functions: functions.len(), excess }
}

/// Why a node of `kind` cannot be added, when it cannot.
pub(super) fn full(graph: &Graph, _kind: &Kind) -> Option<&'static str> {
    if graph.nodes.len() >= MAX_NODES {
        return Some("A material holds 256 nodes");
    }
    None
}

/// A graph nobody has done anything with yet: its surface alone.
pub(super) fn is_blank(graph: &Graph) -> bool {
    *graph == Graph::new(&graph.name)
}

/// What a node picked says it takes: `From Scratches`.
pub(super) fn from(graph: &Graph, end: &graph::End) -> String {
    graph.node(end.node).map_or_else(String::new, |n| {
        let one = n.kind.outputs().len() < 2;
        let port = n.kind.output(&end.port).map_or("", |o| o.label);
        if one { format!("From {}", n.title()) } else { format!("From {}, {}", n.title(), port.to_lowercase()) }
    })
}

#[cfg(test)]
mod tests {
    use shader_edit::graph::{Document, End};

    use super::*;

    fn picture(path: &str) -> Kind {
        Kind::Texture { picture: path.into(), repeat: true }
    }

    fn with(kind: Kind, joined: bool) -> Document {
        let mut doc = Document::open(Graph::new("metal")).unwrap();
        let (id, surface) = (doc.graph().next_id(), doc.graph().surface().unwrap().id);
        doc.apply(&Op::Add { kind, at: [-240.0, 0.0] }).unwrap();
        if joined {
            doc.apply(&Op::Connect { from: End::new(id, "colour"), to: End::new(surface, "colour") }).unwrap();
        }
        doc
    }

    #[test]
    fn costs_follow_the_compiler_and_include_wired_defaults() {
        for template in graph::Template::ALL {
            let g = template.graph();
            let c = cost(&g);
            let actual = g.compile().unwrap();
            assert_eq!(c.pictures, actual.pictures.len());
            assert_eq!(c.functions, actual.functions.len());
            assert_eq!(c.slots, g.slots().len());
            assert!(c.excess.is_none());
        }
    }

    #[test]
    fn a_picture_that_is_gone_is_put_right_with_the_nearest_name() {
        let doc = with(picture(r"objects\detail\metal_dirt"), true);
        let there = BTreeSet::from([r"objects\detail\metal_dirty", r"objects\detail\sand", "metal"]);
        let wrong = wrong_beside(doc.graph(), &there);
        assert_eq!(wrong.len(), 1, "{wrong:?}");
        assert!(wrong[0].error && wrong[0].short == "Its picture is gone");
        let Some(Fix::Edit(words, ops)) = &wrong[0].fix else { panic!("{wrong:?}") };
        assert_eq!(words, "Use metal_dirty");
        let mut doc = doc.clone();
        doc.apply_all(ops, None).unwrap();
        assert!(wrong_beside(doc.graph(), &there).is_empty());
        // With no map open nothing is looked for, and with nothing near one
        // is picked.
        assert!(wrong_beside(with(picture("far"), true).graph(), &BTreeSet::new()).is_empty());
        assert_eq!(wrong_beside(with(picture("concrete"), true).graph(), &there)[0].fix, Some(Fix::Picture));
    }

    #[test]
    fn a_missing_overlay_can_be_taken_out_without_losing_the_base() {
        let mut doc = Document::open(graph::Template::Metal.graph()).unwrap();
        let node = |name: &str| doc.graph().nodes.iter().find(|n| n.title() == name).unwrap().id;
        let (base, dirt, paint, mask) = (node("Base picture"), node("Dirt"), node("Paint"), node("Scratches"));
        doc.apply(&Op::Settings { node: dirt, kind: picture("metal_dirt") }).unwrap();
        let pictures = BTreeSet::from(["metal_dirty"]);
        let findings = wrong_beside(doc.graph(), &pictures);
        assert_eq!(findings.iter().filter(|w| w.error).count(), 2);
        let mask_finding = findings.iter().find(|w| w.node == Some(mask)).unwrap();
        assert_eq!(mask_finding.why, "Scratches has nothing over it");
        let Some(Fix::Edit(_, ops)) = &mask_finding.fix else { panic!() };
        doc.apply_all(ops, None).unwrap();
        assert_eq!(doc.graph().source(paint, "colour"), Some(&End::new(base, "colour")));
        assert!(doc.undo());
        doc.apply(&Op::Disconnect { to: End::new(mask, "over") }).unwrap();
        assert!(wrong_beside(doc.graph(), &pictures).iter().any(|w| w.node == Some(mask)));
        doc.apply(&Op::Value { node: mask, input: "over".into(), value: Value::Colour([0.3; 3]) }).unwrap();
        assert!(!wrong_beside(doc.graph(), &pictures).iter().any(|w| w.node == Some(mask)));
    }

    #[test]
    fn white_is_reported_at_the_surface_only_when_both_inputs_are_white() {
        let mut doc = with(Kind::Colour, true);
        let surface = doc.graph().surface().unwrap().id;
        let change = |v| Op::Value { node: surface, input: "reflection".into(), value: Value::Colour([v; 3]) };
        doc.apply(&change(1.0)).unwrap();
        let issues = wrong_beside(doc.graph(), &BTreeSet::new());
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].node, Some(surface));
        assert!(!issues[0].error);
        doc.apply(&change(0.9)).unwrap();
        assert!(wrong_beside(doc.graph(), &BTreeSet::new()).is_empty());
    }

    #[test]
    fn a_node_nothing_uses_is_said_and_stops_nothing() {
        let doc = with(Kind::Colour, false);
        let wrong = wrong_beside(doc.graph(), &BTreeSet::new());
        assert_eq!(wrong.len(), 1);
        assert!(!wrong[0].error);
        assert!(matches!(&wrong[0].fix, Some(Fix::Edit(words, _)) if words == "Take Colour out"));
        assert!(is_blank(&Graph::new("anything")) && !is_blank(doc.graph()));
    }

    #[test]
    fn every_kind_has_a_group_and_its_choices_go_there_and_back() {
        for kind in Kind::all() {
            assert!(group(&kind) < GROUPS.len());
            let Some((_, _, words, on)) = choice(&kind) else { continue };
            for n in 0..words.len() {
                assert_eq!(choice(&chosen(&kind, n)).unwrap().3, n, "{kind:?}");
            }
            assert_eq!(chosen(&kind, on), kind);
        }
    }

    #[test]
    fn values_and_times_are_said_shortly() {
        assert_eq!(value(Value::Uv([10.0, 0.5])), "10 \u{d7} 0.5");
        assert_eq!((number(0.0), number(-0.001), number(1.25)), ("0".into(), "0".into(), "1.25".into()));
        assert_eq!(value(Value::Colour([1.0, 0.5, 0.0])), "#ff8000");
        assert_eq!((ago(0.2), ago(200.0)), ("1 second old".into(), "3 minutes old".into()));
        assert_eq!(apart("metal_dirt", "metal_dirty"), 1);
    }
}
