//! A graph of our own from a retail shader: its pictures joined to what the
//! shader's own parameters say they are for, and a list of what no node
//! stands for.

use std::collections::BTreeMap;

use super::read::{block, int, leaf, named};
use super::{Plain, ShaderTag, SlotKind, plain};
use crate::graph::{Cover, Document, End, Graph, Kind, Look, NodeId, Op, Value};
use crate::{Result, refuse};

/// The rows of `parameter_bitmaps` ([`super::PICTURES`]).
const BASE: usize = 0;
const GLOW: usize = 1;
const CUT: usize = 2;
const SHINE: usize = 3;

const WHITE: [f32; 3] = [1.0; 3];

/// Builds the graph an edit at a time, as a person would.
struct Build {
    doc: Document,
    surface: NodeId,
    pictures: BTreeMap<usize, NodeId>,
}

impl Build {
    fn add(&mut self, kind: Kind, name: &str) -> Result<NodeId> {
        let done = self.doc.apply(&Op::Add { kind, at: [0.0; 2] })?;
        let Some(node) = done.nodes.first().copied() else {
            return refuse("a node was not added");
        };
        self.doc.apply(&Op::Name {
            node,
            name: name.to_owned(),
        })?;
        Ok(node)
    }

    fn join(&mut self, from: (NodeId, &str), to: (NodeId, &str)) -> Result<()> {
        self.doc.apply(&Op::Connect {
            from: End::new(from.0, from.1),
            to: End::new(to.0, to.1),
        })?;
        Ok(())
    }

    fn set(&mut self, node: NodeId, input: &str, value: Value) -> Result<()> {
        self.doc.apply(&Op::Value {
            node,
            input: input.to_owned(),
            value,
        })?;
        Ok(())
    }

    /// The node of the picture in a slot, one however often it is used.
    fn picture(&mut self, slot: usize, path: &str) -> Result<NodeId> {
        if let Some(node) = self.pictures.get(&slot) {
            return Ok(*node);
        }
        let kind = Kind::Texture {
            picture: path.to_owned(),
            repeat: true,
        };
        let node = self.add(kind, leaf(path))?;
        self.pictures.insert(slot, node);
        Ok(node)
    }

    /// A picture through a colour, or the picture alone where the colour
    /// changes nothing.
    fn tinted(&mut self, picture: NodeId, tint: [f32; 3]) -> Result<NodeId> {
        if tint == WHITE {
            return Ok(picture);
        }
        let node = self.add(Kind::Tint, "")?;
        self.join((picture, "colour"), (node, "colour"))?;
        self.set(node, "tint", Value::Colour(tint))?;
        Ok(node)
    }
}

/// `n` of something, in words.
fn count(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("One {one}"),
        n => format!("{n} {many}"),
    }
}

impl ShaderTag {
    /// A graph that comes as near to this shader as its nodes can, and what
    /// of the shader it leaves out, a line each.
    pub fn as_graph(&self) -> Result<(Graph, Vec<String>)> {
        let compiled = self.compiled()?;
        let slots = block(compiled, "bitmaps")?;
        let paths: Vec<Option<String>> = slots.iter().map(|r| named(r.get("bitmap"))).collect();
        let rows = block(compiled, "parameter_bitmaps")?;
        let role = |row: usize| {
            let slot = usize::try_from(int(rows.get(row)?, "bitmap_index").ok()?).ok()?;
            Some((slot, paths.get(slot)?.clone()?))
        };
        let colour = |path: &str| {
            let value = self.state.record.at(path).and_then(plain);
            match value {
                Some(Plain::Colour(c)) if c != [0.0; 3] => Some(c),
                _ => None,
            }
        };
        let (base, glow, cut, shine) = (role(BASE), role(GLOW), role(CUT), role(SHINE));
        let template = self.template_path().unwrap_or_default();
        let mut graph = Graph::new(leaf(&self.key().path));
        graph.look = Look {
            cover: if cut.is_some() {
                Cover::CutOut
            } else if template.contains("transparent") {
                Cover::Blend
            } else {
                Cover::Solid
            },
            two_sided: false,
        };
        let doc = Document::open(graph)?;
        let Some(surface) = doc.graph().surface().map(|n| n.id) else {
            return refuse("a graph has a surface");
        };
        let mut b = Build {
            doc,
            surface,
            pictures: BTreeMap::new(),
        };
        let mut left = Vec::new();

        // Its name says which of the others is the bumps and which the
        // fine picture: the shader's parameters name neither.
        let used = [&base, &glow, &cut, &shine];
        let other = |slot: usize| used.iter().all(|r| r.as_ref().is_none_or(|r| r.0 != slot));
        let mut onto = None;
        if let Some((slot, path)) = &base {
            onto = Some((b.picture(*slot, path)?, "colour"));
        }
        for (slot, path) in paths.iter().enumerate().filter(|(slot, _)| other(*slot)) {
            let Some(path) = path else { continue };
            let word = leaf(path).to_lowercase();
            if word.contains("bump") || word.contains("normal") {
                let kind = Kind::Normal {
                    picture: path.clone(),
                    repeat: true,
                };
                let node = b.add(kind, leaf(path))?;
                if b.doc.graph().source(surface, "normal").is_none() {
                    b.join((node, "normal"), (surface, "normal"))?;
                } else {
                    left.push(format!("{}: a second set of bumps", leaf(path)));
                }
            } else if word.contains("detail") {
                let kind = Kind::Detail {
                    picture: path.clone(),
                };
                let node = b.add(kind, leaf(path))?;
                if let Some((from, port)) = onto {
                    b.join((from, port), (node, "colour"))?;
                }
                onto = Some((node, "colour"));
            } else {
                b.picture(slot, path)?;
                left.push(format!(
                    "{}: nothing in the shader says what it is for",
                    leaf(path)
                ));
            }
        }
        if let Some(from) = onto {
            b.join(from, (b.surface, "colour"))?;
        }
        if let Some((slot, path)) = &glow {
            let picture = b.picture(*slot, path)?;
            let tint = colour("parameters[0].self_illum_color").unwrap_or(WHITE);
            let from = b.tinted(picture, tint)?;
            let node = b.add(Kind::Glow, "")?;
            b.join((from, "colour"), (node, "colour"))?;
            b.join((node, "colour"), (surface, "glow"))?;
        }
        if let Some((slot, path)) = &cut {
            let picture = b.picture(*slot, path)?;
            b.join((picture, "alpha"), (surface, "opacity"))?;
        }
        let shiny = colour("parameters[0].specular_color");
        match &shine {
            Some((slot, path)) => {
                let picture = b.picture(*slot, path)?;
                let from = b.tinted(picture, shiny.unwrap_or(WHITE))?;
                b.join((from, "colour"), (surface, "shine"))?;
            }
            None => {
                if let Some(c) = shiny {
                    b.set(surface, "shine", Value::Colour(c))?;
                }
            }
        }

        let colours = self.slots(SlotKind::Colour);
        if colours > 0 {
            let what = count(colours, "colour", "colours");
            left.push(format!("{what} its template reads by number"));
        }
        let vectors = self.slots(SlotKind::Vector);
        if vectors > 0 {
            let what = count(vectors, "set of numbers", "sets of numbers");
            left.push(format!("{what} its template reads by number"));
        }
        if self.curves() > 0 {
            left.push(count(self.curves(), "value that moves", "values that move"));
        }
        if !template.is_empty() {
            left.push(format!(
                "How {} lays its passes over each other",
                leaf(&template)
            ));
        }
        let tidy = b.doc.graph().tidy(&[]);
        b.doc.apply(&tidy)?;
        Ok((b.doc.graph().clone(), left))
    }
}
