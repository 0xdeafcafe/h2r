//! What a change does to the wires around a node: joining two ends, taking
//! a node out of the middle, putting one in, and one that is off.

use super::document::Op;
use super::kinds::{Kind, Out, Port, Type};
use super::{End, Graph, Node, NodeId, Wire, wrong_value};
use crate::{Result, refuse};

/// What an input reads through its wire, past nodes that are off.
pub(super) enum Given<'a> {
    Output(&'a Node, &'static Out),
    /// The value of its own that an input of a node that is off has.
    Own(&'a Node, &'static Port),
}

impl Kind {
    /// The input that goes on to an output of this type when the node is
    /// taken out or turned off: the first of the same type.
    pub fn passes(&self, gives: Type) -> Option<&'static Port> {
        self.inputs().iter().find(|p| p.ty == gives)
    }
}

impl Graph {
    /// Why `from` cannot be wired to `to`, or nothing when it can.
    pub fn cannot_join(&self, from: &End, to: &End) -> Option<String> {
        self.misfit(from, to).or_else(|| {
            self.leads_to(to.node, from.node)
                .then(|| "that would make these nodes feed each other in a loop".to_owned())
        })
    }

    /// The edits that put a node with no wires in the middle of the wire
    /// into `to`, or nothing where it does not fit.
    pub fn put_into(&self, node: NodeId, to: &End) -> Option<Vec<Op>> {
        let n = self.node(node)?;
        let wire = self.wires.iter().find(|w| w.to == *to)?;
        let free = |w: &Wire| w.to.node != node && w.from.node != node;
        if !self.wires.iter().all(free) {
            return None;
        }
        let gives = self.node(wire.from.node)?.kind.output(&wire.from.port)?.ty;
        let takes = self.node(to.node)?.kind.input(&to.port)?.ty;
        let ends = |into: &Port, out: &Out| (into.ty.takes(gives) && takes.takes(out.ty));
        let exact = |into: &Port, out: &Out| into.ty == gives && out.ty == takes;
        let pairs = || {
            let outs = n.kind.outputs().iter();
            outs.flat_map(|o| n.kind.inputs().iter().map(move |i| (i, o)))
        };
        let (into, out) = pairs()
            .find(|(i, o)| exact(i, o))
            .or_else(|| pairs().find(|(i, o)| ends(i, o)))?;
        Some(vec![
            Op::Connect {
                from: wire.from.clone(),
                to: End::new(node, into.id),
            },
            Op::Connect {
                from: End::new(node, out.id),
                to: to.clone(),
            },
        ])
    }

    /// What `input` of a node reads, or nothing where it has no wire that
    /// leads to anything.
    pub(super) fn given(&self, node: NodeId, input: &str) -> Option<Given<'_>> {
        let mut from = self.source(node, input)?;
        // A graph has no loops, and one that had would stop here.
        for _ in 0..=self.nodes.len() {
            let n = self.node(from.node)?;
            let out = n.kind.output(&from.port)?;
            if !n.off {
                return Some(Given::Output(n, out));
            }
            let past = n.kind.passes(out.ty)?;
            match self.source(n.id, past.id) {
                Some(next) => from = next,
                None => return Some(Given::Own(n, past)),
            }
        }
        None
    }

    /// Refuses a change that would take the surface away.
    pub(super) fn spare(&self, nodes: &[NodeId]) -> Result<()> {
        for id in nodes {
            match self.node(*id) {
                None => return refuse("that node is not here"),
                Some(n) if n.kind == Kind::Surface => {
                    return refuse("a shader keeps its surface");
                }
                Some(_) => {}
            }
        }
        Ok(())
    }

    /// Takes nodes out with their wires, and out of their groups.
    pub(super) fn remove(&mut self, nodes: &[NodeId]) {
        self.nodes.retain(|n| !nodes.contains(&n.id));
        self.wires
            .retain(|w| !nodes.contains(&w.from.node) && !nodes.contains(&w.to.node));
        self.ungroup(nodes);
    }

    /// Takes nodes out of their groups. A group with none left goes.
    pub(super) fn ungroup(&mut self, nodes: &[NodeId]) {
        for g in &mut self.groups {
            g.nodes.retain(|n| !nodes.contains(n));
        }
        self.groups.retain(|g| !g.nodes.is_empty());
    }

    /// Joins what feeds a node to what it gives.
    pub(super) fn bridge(&mut self, id: NodeId) {
        let Some(kind) = self.node(id).map(|n| n.kind.clone()) else {
            return;
        };
        let gives: Vec<End> = self
            .wires
            .iter()
            .filter(|w| w.from.node == id)
            .map(|w| w.to.clone())
            .collect();
        for to in gives {
            let from = self.source(to.node, &to.port).and_then(|out| {
                let past = kind.passes(kind.output(&out.port)?.ty)?;
                self.source(id, past.id).cloned()
            });
            if let Some(from) = from
                && self.misfit(&from, &to).is_none()
            {
                self.wire(from, to);
            }
        }
    }

    /// Makes a node another kind, with the wires and the values that fit.
    pub(super) fn replace(&mut self, id: NodeId, kind: &Kind) {
        let Some(node) = self.node_mut(id) else {
            return;
        };
        let was = std::mem::replace(&mut node.kind, kind.clone());
        node.values.retain(|input, value| {
            kind.input(input)
                .is_some_and(|p| wrong_value(p, *value).is_none())
        });
        let old = std::mem::take(&mut self.wires);
        let (around, rest): (Vec<Wire>, Vec<Wire>) = old
            .into_iter()
            .partition(|w| w.from.node == id || w.to.node == id);
        self.wires = rest;
        for mut w in around {
            if w.to.node == id && kind.input(&w.to.port).is_none() {
                let ty = was.input(&w.to.port).map(|p| p.ty);
                let Some(into) = ty.and_then(|ty| kind.passes(ty)) else {
                    continue;
                };
                into.id.clone_into(&mut w.to.port);
            }
            if w.from.node == id && kind.output(&w.from.port).is_none() {
                let ty = was.output(&w.from.port).map(|o| o.ty);
                let Some(out) = ty.and_then(|ty| kind.outputs().iter().find(|o| o.ty == ty)) else {
                    continue;
                };
                out.id.clone_into(&mut w.from.port);
            }
            if self.misfit(&w.from, &w.to).is_none() && !self.wires.iter().any(|o| o.to == w.to) {
                self.wires.push(w);
            }
        }
        self.wires.sort();
    }
}
