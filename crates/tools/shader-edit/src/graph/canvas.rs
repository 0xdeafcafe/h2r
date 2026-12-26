//! A graph on its canvas: what is under a pointer, a layout, and a graph
//! that shows one node alone.

use serde::Serialize;

use super::document::{Op, Placed};
use super::kinds::{Kind, Type, Value};
use super::{End, Graph, Look, Node, NodeId, Wire};
use crate::canvas::{self, Rect};
use crate::{Result, refuse};

/// Where a node and its ends are, the ends in the order of
/// [`Kind::inputs`] and [`Kind::outputs`].
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shape {
    pub node: NodeId,
    pub rect: Rect,
    pub inputs: Vec<[f32; 2]>,
    pub outputs: Vec<[f32; 2]>,
}

/// What is at a point of the canvas.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Hit {
    Input(End),
    Output(End),
    Node(NodeId),
    /// A wire, by the input it goes to.
    Wire(End),
}

fn shape(n: &Node) -> Shape {
    let (inputs, outputs) = (n.kind.inputs().len(), n.kind.outputs().len());
    let picture = n.kind.picture().is_some();
    Shape {
        node: n.id,
        rect: canvas::node(n.at, inputs.max(outputs), picture),
        inputs: (0..inputs)
            .map(|i| canvas::input(n.at, i, picture))
            .collect(),
        outputs: (0..outputs)
            .map(|i| canvas::output(n.at, i, picture))
            .collect(),
    }
}

impl Graph {
    /// Every node's shape, in the order of the nodes.
    pub fn shapes(&self) -> Vec<Shape> {
        self.nodes.iter().map(shape).collect()
    }

    /// The two ends of a wire.
    fn ends(&self, wire: &Wire) -> Option<[[f32; 2]; 2]> {
        let (from, to) = (self.node(wire.from.node)?, self.node(wire.to.node)?);
        let out = from.kind.outputs();
        let out = out.iter().position(|p| p.id == wire.from.port)?;
        let into = to.kind.inputs();
        let into = into.iter().position(|p| p.id == wire.to.port)?;
        Some([
            canvas::output(from.at, out, from.kind.picture().is_some()),
            canvas::input(to.at, into, to.kind.picture().is_some()),
        ])
    }

    /// A wire's curves, one for each piece between its bends.
    pub fn line(&self, wire: &Wire) -> Option<Vec<[[f32; 2]; 4]>> {
        let [from, to] = self.ends(wire)?;
        let bends: Vec<[f32; 2]> = wire.bends.iter().map(|b| b.map(|v| v as f32)).collect();
        Some(canvas::path(from, &bends, to))
    }

    /// What is under a pointer: the nearest end within `reach`, then the
    /// node on top, then the nearest wire within `reach`.
    pub fn hit(&self, at: [f32; 2], reach: f32) -> Option<Hit> {
        let near = |p: [f32; 2]| Some((p[0] - at[0]).hypot(p[1] - at[1])).filter(|d| *d <= reach);
        let mut best: Option<(f32, Hit)> = None;
        let mut offer = |d: Option<f32>, hit: &dyn Fn() -> Hit| {
            if let Some(d) = d
                && best.as_ref().is_none_or(|b| d < b.0)
            {
                best = Some((d, hit()));
            }
        };
        for (n, s) in self.nodes.iter().zip(self.shapes()) {
            for (port, p) in n.kind.inputs().iter().zip(&s.inputs) {
                offer(near(*p), &|| Hit::Input(End::new(n.id, port.id)));
            }
            for (port, p) in n.kind.outputs().iter().zip(&s.outputs) {
                offer(near(*p), &|| Hit::Output(End::new(n.id, port.id)));
            }
        }
        if best.is_none() {
            let on = self.nodes.iter().rev().find(|n| shape(n).rect.holds(at));
            if let Some(n) = on {
                return Some(Hit::Node(n.id));
            }
            for w in &self.wires {
                let d = self.line(w).map(|l| {
                    let far = l.iter().map(|piece| canvas::distance(piece, at));
                    far.fold(f32::INFINITY, f32::min)
                });
                let d = d.filter(|d| *d <= reach);
                if let Some(d) = d
                    && best.as_ref().is_none_or(|b| d < b.0)
                {
                    best = Some((d, Hit::Wire(w.to.clone())));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// The nodes a dragged box touches.
    pub fn within(&self, dragged: Rect) -> Vec<NodeId> {
        let touched = |n: &&Node| shape(n).rect.meets(&dragged);
        self.nodes.iter().filter(touched).map(|n| n.id).collect()
    }

    /// The edit that lays nodes out in columns, by what they feed. With
    /// none named it is the whole graph, and the surface stays where it
    /// is. Named ones keep the place of their top right corner.
    pub fn tidy(&self, nodes: &[NodeId]) -> Op {
        let taken: Vec<&Node> = self
            .nodes
            .iter()
            .filter(|n| nodes.is_empty() || nodes.contains(&n.id))
            .collect();
        let place = |id: NodeId| taken.iter().position(|n| n.id == id);
        let sizes: Vec<[f32; 2]> = taken.iter().map(|n| shape(n).rect.size).collect();
        let wires: Vec<(usize, usize)> = self
            .wires
            .iter()
            .filter_map(|w| Some((place(w.from.node)?, place(w.to.node)?)))
            .collect();
        let places = canvas::columns(&sizes, &wires);
        let surface = taken.iter().position(|n| n.kind == Kind::Surface);
        let by = match surface.filter(|_| nodes.is_empty()) {
            Some(i) => [0, 1].map(|k| taken[i].at[k] - places[i][k]),
            None => {
                let was: Vec<[f32; 2]> = taken.iter().map(|n| n.at).collect();
                let (a, b) = (corner(&was), corner(&places));
                [a[0] - b[0], a[1] - b[1]]
            }
        };
        Op::Arrange {
            places: taken
                .iter()
                .zip(places)
                .map(|(n, at)| Placed {
                    node: n.id,
                    at: [at[0] + by[0], at[1] + by[1]],
                })
                .collect(),
        }
    }

    /// The graph with one output alone on its surface, for a small picture
    /// of the node: a colour or a number as it is, a direction as the
    /// light falls on it.
    pub fn showing(&self, end: &End) -> Result<Self> {
        let Some(node) = self.node(end.node) else {
            return refuse("that node is not here");
        };
        let Some(out) = node.kind.output(&end.port) else {
            return refuse(format!("{} gives no `{}`", node.title(), end.port));
        };
        let into = match out.ty {
            Type::Colour | Type::Number => "glow",
            Type::Direction => "normal",
            Type::Uv => {
                return refuse(format!(
                    "{} gives a place on a picture, which has no picture of its own",
                    node.title()
                ));
            }
        };
        let mut alone = self.clone();
        alone.look = Look::default();
        let Some(surface) = alone.surface().map(|s| s.id) else {
            return refuse("this shader has no surface, so it draws nothing");
        };
        alone.wires.retain(|w| w.to.node != surface);
        let base = if into == "glow" { 0.0 } else { 0.5 };
        if let Some(s) = alone.node_mut(surface) {
            s.values.clear();
            s.values
                .insert("colour".to_owned(), Value::Colour([base; 3]));
        }
        alone.wire(end.clone(), End::new(surface, into));
        Ok(alone)
    }
}

/// The right side and the top of some nodes.
fn corner(places: &[[f32; 2]]) -> [f32; 2] {
    if places.is_empty() {
        return [0.0; 2];
    }
    places
        .iter()
        .fold([f32::NEG_INFINITY, f32::INFINITY], |c, p| {
            [c[0].max(p[0]), c[1].min(p[1])]
        })
}
