//! A graph being edited: one operation at a time, each checked and each an
//! undo step.

use std::collections::BTreeMap;
use std::mem::discriminant;

use editor_core::UndoStack;
use serde::{Deserialize, Serialize};

use super::kinds::{Kind, Unwired, Value};
use super::templates::Template;
use super::{End, Graph, Group, Look, MAX_NODES, Node, NodeId, Wire, wrong_value};
use crate::{Result, refuse};

/// Nodes copied with the wires among them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub wires: Vec<Wire>,
}

/// A node and where it goes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    pub node: NodeId,
    pub at: [f32; 2],
}

/// One change to a graph.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    /// Starts over from a template, or from a surface alone. The name stays.
    Start {
        template: Option<Template>,
    },
    Add {
        kind: Kind,
        at: [f32; 2],
    },
    /// Takes nodes out, with their wires. The surface stays.
    Remove {
        nodes: Vec<NodeId>,
    },
    /// Takes nodes out and joins what fed each to what it gave, where the
    /// two fit.
    TakeOut {
        nodes: Vec<NodeId>,
    },
    /// Turns nodes off, or on again. What one that is off is given goes
    /// past it unchanged.
    Off {
        nodes: Vec<NodeId>,
        off: bool,
    },
    /// Another kind of node in a node's place, with the wires and the
    /// values that fit it.
    Replace {
        node: NodeId,
        kind: Kind,
    },
    /// Frames nodes together under a name, taken out of the groups they
    /// were in. With no name they are in none.
    Group {
        nodes: Vec<NodeId>,
        #[serde(default)]
        name: String,
    },
    Move {
        nodes: Vec<NodeId>,
        by: [f32; 2],
    },
    /// Puts nodes at places, as [`Graph::tidy`] does.
    Arrange {
        places: Vec<Placed>,
    },
    /// A person's name for a node; empty goes back to the kind's.
    Name {
        node: NodeId,
        name: String,
    },
    /// Other settings for a node: another picture, another wave.
    Settings {
        node: NodeId,
        kind: Kind,
    },
    Value {
        node: NodeId,
        input: String,
        value: Value,
    },
    /// Back to the kind's own value.
    Reset {
        node: NodeId,
        input: String,
    },
    /// Wires an output to an input, in place of what was there.
    Connect {
        from: End,
        to: End,
    },
    Disconnect {
        to: End,
    },
    /// The places a wire goes through on its way.
    Bend {
        to: End,
        bends: Vec<[i32; 2]>,
    },
    Look {
        look: Look,
    },
    Rename {
        name: String,
    },
    /// Puts copied nodes down, moved by `by`.
    Paste {
        clip: Clip,
        by: [f32; 2],
    },
}

impl Op {
    /// What it does, in a few words for an undo list.
    pub fn label(&self) -> String {
        let count = |n: usize| match n {
            1 => "a node".to_owned(),
            n => format!("{n} nodes"),
        };
        match self {
            Self::Start { template: Some(t) } => {
                format!("start from {}", t.label().to_lowercase())
            }
            Self::Start { template: None } => "start from nothing".to_owned(),
            Self::Add { kind, .. } => format!("add {}", kind.label().to_lowercase()),
            Self::Remove { nodes } => format!("remove {}", count(nodes.len())),
            Self::TakeOut { nodes } => format!("take out {}", count(nodes.len())),
            Self::Off { nodes, off: true } => format!("turn off {}", count(nodes.len())),
            Self::Off { nodes, off: false } => format!("turn on {}", count(nodes.len())),
            Self::Replace { kind, .. } => {
                format!("replace with {}", kind.label().to_lowercase())
            }
            Self::Group { nodes, name } if name.trim().is_empty() => {
                format!("ungroup {}", count(nodes.len()))
            }
            Self::Group { nodes, .. } => format!("group {}", count(nodes.len())),
            Self::Bend { .. } => "bend a wire".to_owned(),
            Self::Move { nodes, .. } => format!("move {}", count(nodes.len())),
            Self::Arrange { places } => format!("arrange {}", count(places.len())),
            Self::Name { .. } => "name a node".to_owned(),
            Self::Settings { kind, .. } => format!("change {}", kind.label().to_lowercase()),
            Self::Value { input, .. } => format!("set {input}"),
            Self::Reset { input, .. } => format!("reset {input}"),
            Self::Connect { .. } => "add a wire".to_owned(),
            Self::Disconnect { .. } => "remove a wire".to_owned(),
            Self::Look { .. } => "change how it covers".to_owned(),
            Self::Rename { .. } => "rename the shader".to_owned(),
            Self::Paste { clip, .. } => format!("paste {}", count(clip.nodes.len())),
        }
    }
}

/// What an operation did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Applied {
    pub changed: bool,
    /// Whether the program is another one. Otherwise only
    /// [`Graph::values`] can be, and nothing compiles.
    pub program: bool,
    /// The nodes it made.
    pub nodes: Vec<NodeId>,
}

/// A graph with its undo.
#[derive(Clone, Debug)]
pub struct Document {
    graph: Graph,
    undo: UndoStack<Graph>,
}

impl Document {
    /// Opens a graph; one with something wrong is refused with the first
    /// of [`Graph::problems`].
    pub fn open(mut graph: Graph) -> Result<Self> {
        if let Some(p) = graph.problems().into_iter().next() {
            return refuse(p.why);
        }
        let used = graph.nodes.last().map_or(0, |n| n.id.0.saturating_add(1));
        graph.next = graph.next.max(used);
        Ok(Self {
            graph,
            undo: UndoStack::default(),
        })
    }

    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    /// Makes one change, one undo step. A refusal changes nothing.
    pub fn apply(&mut self, op: &Op) -> Result<Applied> {
        self.change(op, None)
    }

    /// Makes one change of a drag: a run with the same `run` is one undo
    /// step.
    pub fn apply_run(&mut self, op: &Op, run: u64) -> Result<Applied> {
        self.change(op, Some(run))
    }

    /// Makes several changes, one undo step: all of them, or none. The
    /// error is the place of the one refused, and why.
    pub fn apply_all(
        &mut self,
        ops: &[Op],
        run: Option<u64>,
    ) -> std::result::Result<Applied, (usize, crate::Refused)> {
        let mut after = self.graph.clone();
        let mut nodes = Vec::new();
        for (i, op) in ops.iter().enumerate() {
            nodes.extend(after.apply(op).map_err(|e| (i, e))?);
        }
        Ok(self.adopt(after, nodes, run))
    }

    /// Copies nodes and the wires among them. The surface is left out: a
    /// shader has one.
    pub fn copy(&self, nodes: &[NodeId]) -> Clip {
        let taken: Vec<Node> = self
            .graph
            .nodes
            .iter()
            .filter(|n| n.kind != Kind::Surface && nodes.contains(&n.id))
            .cloned()
            .collect();
        let has = |id: NodeId| taken.iter().any(|n| n.id == id);
        let wires = self
            .graph
            .wires
            .iter()
            .filter(|w| has(w.from.node) && has(w.to.node))
            .cloned()
            .collect();
        Clip {
            nodes: taken,
            wires,
        }
    }

    /// The graph before and after each step [`Self::undo`] (`undo`), or
    /// [`Self::redo`], takes, the next one first.
    pub fn changes(&self, undo: bool) -> impl Iterator<Item = (&Graph, &Graph)> {
        self.undo.changes(&self.graph, undo)
    }

    pub fn undo(&mut self) -> bool {
        self.undo.undo(&mut self.graph)
    }

    pub fn redo(&mut self) -> bool {
        self.undo.redo(&mut self.graph)
    }

    pub fn can_undo(&self) -> bool {
        self.undo.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.undo.can_redo()
    }

    fn change(&mut self, op: &Op, run: Option<u64>) -> Result<Applied> {
        let mut after = self.graph.clone();
        let nodes = after.apply(op)?;
        Ok(self.adopt(after, nodes, run))
    }

    /// Takes the changed graph, one undo step.
    fn adopt(&mut self, after: Graph, nodes: Vec<NodeId>, run: Option<u64>) -> Applied {
        if after == self.graph {
            return Applied::default();
        }
        let program = !self.graph.same_program(&after);
        let before = std::mem::replace(&mut self.graph, after);
        match run {
            Some(run) => self.undo.record_coalesced(before, run),
            None => self.undo.record(before),
        }
        Applied {
            changed: true,
            program,
            nodes,
        }
    }
}

fn finite(v: [f32; 2]) -> Result<()> {
    if v.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        refuse("that is nowhere on the canvas")
    }
}

impl Graph {
    /// Whether `other` compiles to the same program.
    fn same_program(&self, other: &Self) -> bool {
        self.look == other.look
            && self.wires.len() == other.wires.len()
            && self
                .wires
                .iter()
                .zip(&other.wires)
                .all(|(a, b)| a.to == b.to && a.from == b.from)
            && self.nodes.len() == other.nodes.len()
            && self
                .nodes
                .iter()
                .zip(&other.nodes)
                .all(|(a, b)| a.id == b.id && a.kind == b.kind && a.off == b.off)
    }

    fn known(&mut self, id: NodeId) -> Result<&mut Node> {
        self.node_mut(id)
            .map_or_else(|| refuse("that node is not here"), Ok)
    }

    fn room(&self, more: usize) -> Result<()> {
        if self.nodes.len() + more > MAX_NODES || self.next > u32::MAX - MAX_NODES as u32 {
            return refuse(format!("a shader has at most {MAX_NODES} nodes"));
        }
        Ok(())
    }

    /// Makes one change, answering the nodes it made. After an error the
    /// graph is half changed: the document drops it.
    fn apply(&mut self, op: &Op) -> Result<Vec<NodeId>> {
        match op {
            Op::Start { template } => {
                let mut fresh = template.map_or_else(|| Graph::new(""), Template::graph);
                // A removed node's number is not used again, so these start
                // after the last one.
                let first = self.next;
                fresh.nodes.iter_mut().for_each(|n| n.id.0 += first);
                for w in &mut fresh.wires {
                    w.to.node.0 += first;
                    w.from.node.0 += first;
                }
                for g in &mut fresh.groups {
                    g.nodes.iter_mut().for_each(|n| n.0 += first);
                }
                fresh.next += first;
                fresh.name = std::mem::take(&mut self.name);
                *self = fresh;
            }
            Op::Add { kind, at } => {
                if *kind == Kind::Surface {
                    return refuse("a shader has one surface");
                }
                finite(*at)?;
                self.room(1)?;
                return Ok(vec![self.add(kind.clone(), *at)]);
            }
            Op::Remove { nodes } => {
                self.spare(nodes)?;
                self.remove(nodes);
            }
            Op::TakeOut { nodes } => {
                self.spare(nodes)?;
                for id in nodes {
                    self.bridge(*id);
                    self.remove(&[*id]);
                }
            }
            Op::Off { nodes, off } => {
                for id in nodes {
                    let node = self.known(*id)?;
                    if node.kind == Kind::Surface {
                        return refuse("the surface is what is drawn: it stays on");
                    }
                    node.off = *off;
                }
            }
            Op::Replace { node, kind } => {
                self.spare(&[*node])?;
                if *kind == Kind::Surface {
                    return refuse("a shader has one surface");
                }
                self.replace(*node, kind);
            }
            Op::Group { nodes, name } => {
                for id in nodes {
                    self.known(*id)?;
                }
                self.ungroup(nodes);
                let name = name.trim();
                if !name.is_empty() && !nodes.is_empty() {
                    let mut nodes = nodes.clone();
                    nodes.sort_unstable();
                    nodes.dedup();
                    self.groups.push(Group {
                        name: name.to_owned(),
                        nodes,
                    });
                }
            }
            Op::Bend { to, bends } => {
                let Some(w) = self.wires.iter_mut().find(|w| w.to == *to) else {
                    return refuse("nothing is wired there to bend");
                };
                w.bends.clone_from(bends);
            }
            Op::Move { nodes, by } => {
                for id in nodes {
                    let node = self.known(*id)?;
                    let to = [node.at[0] + by[0], node.at[1] + by[1]];
                    finite(to)?;
                    node.at = to;
                }
            }
            Op::Arrange { places } => {
                for p in places {
                    finite(p.at)?;
                    self.known(p.node)?.at = p.at;
                }
            }
            Op::Name { node, name } => self.known(*node)?.name = name.trim().to_owned(),
            Op::Settings { node, kind } => {
                let node = self.known(*node)?;
                if discriminant(&node.kind) != discriminant(kind) {
                    return refuse(format!(
                        "{} cannot become another kind of node",
                        node.title()
                    ));
                }
                node.kind = kind.clone();
            }
            Op::Value { node, input, value } => {
                let node = self.known(*node)?;
                let Some(port) = node.kind.input(input) else {
                    return refuse(format!("{} takes no `{input}`", node.title()));
                };
                if let Some(why) = wrong_value(port, *value) {
                    return refuse(why);
                }
                if port.unwired == Unwired::Value(*value) {
                    node.values.remove(input);
                } else {
                    node.values.insert(input.clone(), *value);
                }
            }
            Op::Reset { node, input } => {
                self.known(*node)?.values.remove(input);
            }
            Op::Connect { from, to } => {
                if let Some(why) = self.cannot_join(from, to) {
                    return refuse(why);
                }
                self.wire(from.clone(), to.clone());
            }
            Op::Disconnect { to } => self.wires.retain(|w| w.to != *to),
            Op::Look { look } => self.look = *look,
            Op::Rename { name } => self.name = name.trim().to_owned(),
            Op::Paste { clip, by } => return self.paste(clip, *by),
        }
        Ok(Vec::new())
    }

    fn paste(&mut self, clip: &Clip, by: [f32; 2]) -> Result<Vec<NodeId>> {
        self.room(clip.nodes.len())?;
        let mut ids = BTreeMap::new();
        let mut made = Vec::with_capacity(clip.nodes.len());
        for n in &clip.nodes {
            let id = self.add(n.kind.clone(), [n.at[0] + by[0], n.at[1] + by[1]]);
            let node = self.known(id)?;
            node.name.clone_from(&n.name);
            node.values.clone_from(&n.values);
            node.off = n.off;
            ids.insert(n.id, id);
            made.push(id);
        }
        for w in &clip.wires {
            let (Some(from), Some(to)) = (ids.get(&w.from.node), ids.get(&w.to.node)) else {
                return refuse("what was copied has a wire to a node that was not");
            };
            self.wire(End::new(*from, &w.from.port), End::new(*to, &w.to.port));
        }
        // A clip can come from outside the document.
        match self.problems().into_iter().next() {
            Some(p) => refuse(p.why),
            None => Ok(made),
        }
    }
}
