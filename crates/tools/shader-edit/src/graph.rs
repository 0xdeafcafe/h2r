//! Our own shaders: nodes and wires, checked as they are made, and compiled
//! to WGSL (docs/tools/shader-edit/shader-documents.md, "Our own shaders").

mod canvas;
mod compile;
mod document;
mod find;
mod kinds;
mod templates;
mod whole;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use canvas::{Hit, Shape};
pub use compile::{HOST_PREVIEW, ValueSlot};
pub use document::{Applied, Clip, Document, Op, Placed};
pub use find::{Found, Loose, find};
pub use kinds::{Combine, Kind, ObjectColour, Out, Port, Sum, Type, Unwired, Value, Wave};
pub use shader_program::{
    Cooked, Cover, Look, MAX_FUNCTIONS, MAX_TEXTURES, MAX_VALUES, ObjectBlock, Picture, Program,
    material_bytes, sampler_binding, texture_binding,
};
pub use templates::Template;

/// The version of the saved form.
pub const FORMAT: u32 = 1;
/// Most nodes in a graph.
pub const MAX_NODES: usize = 256;

/// A node of a graph. A removed node's number is not used again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeId(pub u32);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    pub kind: Kind,
    /// A person's name for it; empty shows the kind's.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Where it lies on the canvas.
    #[serde(default)]
    pub at: [f32; 2],
    /// The inputs' own values where they differ from the kind's.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, Value>,
    /// It is turned off: what it is given goes past it unchanged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
}

impl Node {
    /// What it is called.
    pub fn title(&self) -> &str {
        if self.name.is_empty() {
            self.kind.label()
        } else {
            &self.name
        }
    }

    /// The value of an input when nothing is wired to it; `None` for one
    /// that then reads the model.
    pub fn value(&self, input: &str) -> Option<Value> {
        match self.kind.input(input)?.unwired {
            Unwired::Value(v) => Some(self.values.get(input).copied().unwrap_or(v)),
            _ => None,
        }
    }
}

/// An output or an input of a node.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct End {
    pub node: NodeId,
    pub port: String,
}

impl End {
    pub fn new(node: NodeId, port: &str) -> Self {
        Self {
            node,
            port: port.to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Wire {
    /// The input. It has one wire at most.
    pub to: End,
    /// The output.
    pub from: End,
    /// Where it goes on its way, for looks alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bends: Vec<[i32; 2]>,
}

/// Nodes framed together under a name, for looks alone. A node is in one
/// at most.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    pub nodes: Vec<NodeId>,
}

/// What is wrong with a graph, and where.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Problem {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    pub why: String,
}

/// A shader as nodes and wires.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Graph {
    pub format: u32,
    /// The start chosen for this document, independent of its current name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<Template>,
    pub name: String,
    #[serde(default)]
    pub look: Look,
    /// By number.
    pub nodes: Vec<Node>,
    /// By input.
    #[serde(default)]
    pub wires: Vec<Wire>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
    /// The number the next node takes.
    #[serde(default)]
    next: u32,
}

impl Graph {
    /// A graph with its surface alone.
    pub fn new(name: &str) -> Self {
        let mut out = Self {
            format: FORMAT,
            template: None,
            name: name.to_owned(),
            look: Look::default(),
            nodes: Vec::new(),
            wires: Vec::new(),
            groups: Vec::new(),
            next: 0,
        };
        out.add(Kind::Surface, [0.0, 0.0]);
        out
    }

    /// The number the next node added takes, for an edit that adds one and
    /// wires it in the same step.
    pub fn next_id(&self) -> NodeId {
        NodeId(self.next)
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes
            .binary_search_by_key(&id, |n| n.id)
            .ok()
            .map(|i| &self.nodes[i])
    }

    fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes
            .binary_search_by_key(&id, |n| n.id)
            .ok()
            .map(|i| &mut self.nodes[i])
    }

    /// The surface node.
    pub fn surface(&self) -> Option<&Node> {
        self.nodes.iter().find(|n| n.kind == Kind::Surface)
    }

    /// What is wired to an input.
    pub fn source(&self, node: NodeId, input: &str) -> Option<&End> {
        self.wires
            .iter()
            .find(|w| w.to.node == node && w.to.port == input)
            .map(|w| &w.from)
    }

    fn add(&mut self, kind: Kind, at: [f32; 2]) -> NodeId {
        let id = NodeId(self.next);
        self.next += 1;
        self.nodes.push(Node {
            id,
            kind,
            name: String::new(),
            at,
            values: BTreeMap::new(),
            off: false,
        });
        id
    }

    /// Wires an output to an input, in place of what was there.
    fn wire(&mut self, from: End, to: End) {
        if self.wires.iter().any(|w| w.to == to && w.from == from) {
            return;
        }
        self.wires.retain(|w| w.to != to);
        self.wires.push(Wire {
            to,
            from,
            bends: Vec::new(),
        });
        self.wires.sort();
    }

    /// Why `from` may not be wired to `to`, or nothing.
    fn misfit(&self, from: &End, to: &End) -> Option<String> {
        let (Some(a), Some(b)) = (self.node(from.node), self.node(to.node)) else {
            return Some("a wire names a node that is not here".to_owned());
        };
        let Some(gives) = a.kind.output(&from.port) else {
            return Some(format!("{} gives no `{}`", a.title(), from.port));
        };
        let Some(takes) = b.kind.input(&to.port) else {
            return Some(format!("{} takes no `{}`", b.title(), to.port));
        };
        if takes.ty.takes(gives.ty) {
            return None;
        }
        let hint = match (gives.ty, takes.ty) {
            (Type::Colour, Type::Number) => ": put a Split between them",
            (Type::Number, Type::Uv) => ": put a Distort between them",
            (Type::Colour, Type::Direction) => ": a bump map is a Normal map, not a Texture",
            _ => "",
        };
        Some(format!(
            "{}'s {} is {} and {}'s {} takes {}{hint}",
            a.title(),
            gives.label,
            gives.ty.label(),
            b.title(),
            takes.label,
            takes.ty.label()
        ))
    }

    /// Whether `node` is reached going up the wires from `from`.
    fn leads_to(&self, node: NodeId, from: NodeId) -> bool {
        let mut seen = std::collections::BTreeSet::new();
        let mut open = vec![from];
        while let Some(at) = open.pop() {
            if at == node {
                return true;
            }
            if seen.insert(at) {
                open.extend(
                    self.wires
                        .iter()
                        .filter(|w| w.to.node == at)
                        .map(|w| w.from.node),
                );
            }
        }
        false
    }

    /// The nodes `roots` read, each after what it reads itself: a node's
    /// inputs in order. A node that feeds itself is the error.
    fn order(
        &self,
        roots: impl IntoIterator<Item = NodeId>,
    ) -> std::result::Result<Vec<NodeId>, NodeId> {
        fn visit(
            sources: &BTreeMap<NodeId, Vec<(&str, NodeId)>>,
            at: NodeId,
            done: &mut BTreeMap<NodeId, bool>,
            out: &mut Vec<NodeId>,
        ) -> std::result::Result<(), NodeId> {
            match done.get(&at) {
                Some(true) => return Ok(()),
                Some(false) => return Err(at),
                None => {}
            }
            done.insert(at, false);
            for (_, from) in sources.get(&at).into_iter().flatten() {
                visit(sources, *from, done, out)?;
            }
            done.insert(at, true);
            out.push(at);
            Ok(())
        }
        let mut sources: BTreeMap<NodeId, Vec<(&str, NodeId)>> = BTreeMap::new();
        for w in &self.wires {
            sources
                .entry(w.to.node)
                .or_default()
                .push((w.to.port.as_str(), w.from.node));
        }
        for wires in sources.values_mut() {
            wires.sort_unstable();
        }
        let (mut done, mut out) = (BTreeMap::new(), Vec::new());
        for root in roots {
            visit(&sources, root, &mut done, &mut out)?;
        }
        Ok(out)
    }

    /// Everything wrong with the graph as a whole: what a damaged file or a
    /// hand-written one can hold. An edited graph has none.
    pub fn problems(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        let mut say = |node, why: String| out.push(Problem { node, why });
        if self.format != FORMAT {
            say(
                None,
                format!(
                    "this shader is saved in form {}, and this build reads form {FORMAT}",
                    self.format
                ),
            );
        }
        if self.nodes.len() > MAX_NODES {
            say(
                None,
                format!(
                    "a shader has at most {MAX_NODES} nodes, and this one has {}",
                    self.nodes.len()
                ),
            );
            return out;
        }
        if !self.nodes.is_sorted_by(|a, b| a.id < b.id) {
            say(
                None,
                "two nodes have the same number, or they are out of order".to_owned(),
            );
            return out;
        }
        match self
            .nodes
            .iter()
            .filter(|n| n.kind == Kind::Surface)
            .count()
        {
            1 => {}
            0 => say(
                None,
                "this shader has no surface, so it draws nothing".to_owned(),
            ),
            _ => say(None, "this shader has more than one surface".to_owned()),
        }
        for n in &self.nodes {
            for (input, value) in &n.values {
                match n.kind.input(input) {
                    None => say(Some(n.id), format!("{} takes no `{input}`", n.title())),
                    Some(p) => {
                        if let Some(why) = wrong_value(p, *value) {
                            say(Some(n.id), format!("{}: {why}", n.title()));
                        }
                    }
                }
            }
            if n.off && n.kind == Kind::Surface {
                say(Some(n.id), "the surface is turned off".to_owned());
            }
            if !n.at.iter().all(|v| v.is_finite()) {
                say(
                    Some(n.id),
                    format!("{} lies nowhere on the canvas", n.title()),
                );
            }
        }
        if self.wires.windows(2).any(|w| w[0].to >= w[1].to) {
            say(
                None,
                "an input has more than one wire, or the wires are out of order".to_owned(),
            );
        }
        for w in &self.wires {
            if let Some(why) = self.misfit(&w.from, &w.to) {
                say(Some(w.to.node), why);
            }
        }
        let mut framed = std::collections::BTreeSet::new();
        for id in self.groups.iter().flat_map(|g| &g.nodes) {
            if self.node(*id).is_none() || !framed.insert(*id) {
                say(
                    None,
                    "a group names a node that is not here, or one in another group".to_owned(),
                );
            }
        }
        if let Err(at) = self.order(self.nodes.iter().map(|n| n.id)) {
            say(Some(at), "these nodes feed each other in a loop".to_owned());
        }
        out
    }
}

/// Why an input does not take a value, or nothing.
fn wrong_value(p: &Port, value: Value) -> Option<String> {
    let Unwired::Value(own) = p.unwired else {
        return Some(format!(
            "{} takes a wire and has no value of its own",
            p.label
        ));
    };
    if value.ty() != own.ty() {
        return Some(format!(
            "{} takes {}, not {}",
            p.label,
            own.ty().label(),
            value.ty().label()
        ));
    }
    (!value.is_finite()).then(|| format!("{} is not a number", p.label))
}
