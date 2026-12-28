//! The shader as a graph: what moves a curve, the curve, the slot it
//! drives, the pass that reads the slot, and the shader. It is made from
//! the document each time it is asked for and holds nothing of its own.

use std::collections::BTreeSet;

use serde::Serialize;
use tags::defs::{Record, Val};

use super::read::{block, leaf, named};
use super::template::{PassAt, Slot, SlotKind, Use, colour_words, vector_words};
use super::tree::{BITMAPS, PIXELS, Tree, VERTICES, WRITES, Write};
use super::words::{curve_words, short};
use super::{Driver, ShaderTag, lanes_written, register};
use crate::Result;
use crate::canvas::{self, Rect};

/// A node, by what it is.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeId {
    /// Game time.
    Time,
    /// A function of the object the shader is on.
    Object(String),
    /// An animated value's curve.
    Curve(usize),
    Slot(Slot),
    /// A pass of the template.
    Pass {
        layer: usize,
        pass: usize,
    },
    /// The shader: what the passes add up to.
    Shader,
}

/// A value of a node, and the path that changes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Field {
    pub label: &'static str,
    /// The path `tag.set` takes, or empty for one that is only shown.
    pub path: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ViewNode {
    pub id: NodeId,
    pub title: String,
    /// One line under the title.
    pub detail: String,
    pub fields: Vec<Field>,
}

/// A wire: what `from` gives, and how `to` takes it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Wire {
    pub from: NodeId,
    pub to: NodeId,
    /// In words: `texture stage 1`, `image`, `final combiner c0`.
    pub into: String,
}

/// The shader as a graph, at one level of detail.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct View {
    /// In columns from what drives to the shader, each in its own order.
    pub nodes: Vec<ViewNode>,
    pub wires: Vec<Wire>,
    /// What is not shown and why, each in a sentence.
    pub problems: Vec<String>,
}

impl View {
    pub fn node(&self, id: &NodeId) -> Option<&ViewNode> {
        self.nodes.iter().find(|n| n.id == *id)
    }

    /// The wires into a node.
    pub fn wires_to(&self, id: &NodeId) -> impl Iterator<Item = &Wire> {
        self.wires.iter().filter(move |w| w.to == *id)
    }

    /// Where each node lies, in the order of the nodes: columns from what
    /// drives to the shader. A row under the title is the detail, and one
    /// for each field follows.
    pub fn places(&self) -> Vec<Rect> {
        let place = |id: &NodeId| self.nodes.iter().position(|n| n.id == *id);
        let rects: Vec<Rect> = self
            .nodes
            .iter()
            .map(|n| canvas::node([0.0; 2], 1 + n.fields.len(), false))
            .collect();
        let sizes: Vec<[f32; 2]> = rects.iter().map(|r| r.size).collect();
        let wires: Vec<(usize, usize)> = self
            .wires
            .iter()
            .filter_map(|w| Some((place(&w.from)?, place(&w.to)?)))
            .collect();
        canvas::columns(&sizes, &wires)
            .into_iter()
            .zip(sizes)
            .map(|(at, size)| Rect { at, size })
            .collect()
    }

    /// A wire's curve among nodes at `places`.
    pub fn line(&self, wire: &Wire, places: &[Rect]) -> Option<[[f32; 2]; 4]> {
        let place = |id: &NodeId| places.get(self.nodes.iter().position(|n| n.id == *id)?);
        Some(canvas::wire(
            place(&wire.from)?.right(),
            place(&wire.to)?.left(),
        ))
    }
}

impl ShaderTag {
    /// The shader as a graph at level of detail `lod` (0 is the nearest).
    pub fn view(&self, lod: usize) -> Result<View> {
        let compiled = self.compiled()?;
        let mut out = View::default();
        let mut wires = BTreeSet::new();
        let mut drivers = BTreeSet::new();

        let mut curves = Vec::new();
        for index in 0..self.curves() {
            let id = NodeId::Curve(index);
            let (from, speed) = match self.driver(index)? {
                Driver::Time { seconds } => (NodeId::Time, format!("every {} s", short(seconds))),
                Driver::Object { function, range } => {
                    if let Some(range) = range {
                        drivers.insert(NodeId::Object(range.clone()));
                        wires.insert(Wire {
                            from: NodeId::Object(range),
                            to: id.clone(),
                            into: "second input".into(),
                        });
                    }
                    (NodeId::Object(function), String::new())
                }
            };
            let into = if speed.is_empty() {
                "input".to_owned()
            } else {
                speed
            };
            drivers.insert(from.clone());
            wires.insert(Wire {
                from,
                to: id.clone(),
                into,
            });
            let detail = match self.curve(index) {
                Ok(f) => curve_words(&f),
                Err(why) => {
                    out.problems.push(why.to_string());
                    "does not read".to_owned()
                }
            };
            curves.push(ViewNode {
                id,
                title: format!("Curve {index}"),
                fields: vec![Field {
                    label: "Curve",
                    path: format!("postprocess[0].properties[{index}].function"),
                    value: detail.clone(),
                }],
                detail,
            });
        }
        out.nodes.extend(drivers.into_iter().map(|id| ViewNode {
            title: match &id {
                NodeId::Object(name) => name.replace('_', " "),
                _ => "Time".to_owned(),
            },
            detail: match &id {
                NodeId::Object(_) => "a function of the object".to_owned(),
                _ => "game time".to_owned(),
            },
            fields: Vec::new(),
            id,
        }));
        out.nodes.extend(curves);

        let names = self.names();
        for kind in [SlotKind::Bitmap, SlotKind::Colour, SlotKind::Vector] {
            let list = block(compiled, super::list_of(kind))?;
            for (index, r) in list.iter().enumerate() {
                let slot = Slot::new(kind, index);
                let title = names
                    .of(slot)
                    .map_or_else(|| super::names::unnamed(slot), |n| n.name.clone());
                let node = self.slot_node(slot, title, r, lod);
                if let Some(t) = &self.state.template {
                    for u in t.uses(slot).iter().filter(|u| u.at.lod == lod) {
                        wires.insert(Wire {
                            from: node.id.clone(),
                            to: pass_id(u.at),
                            into: u.reads.clone(),
                        });
                    }
                }
                out.nodes.push(node);
            }
        }

        match &self.state.template {
            Some(t) => {
                out.problems.extend(t.problems.iter().cloned());
                for (at, tag) in t.passes().filter(|(at, _)| at.lod == lod) {
                    let id = pass_id(at);
                    wires.insert(Wire {
                        from: id.clone(),
                        to: NodeId::Shader,
                        into: format!("layer {}", at.layer),
                    });
                    out.nodes.push(ViewNode {
                        id,
                        title: format!("Layer {}, pass {}", at.layer, at.pass),
                        detail: leaf(tag).replace('_', " "),
                        fields: Vec::new(),
                    });
                }
            }
            None => out
                .problems
                .push("The template is not here, so what reads each slot is not shown.".to_owned()),
        }
        self.animations(lod, &mut wires, &mut out.problems)?;

        out.nodes.push(ViewNode {
            id: NodeId::Shader,
            title: leaf(&self.key().path).replace('_', " "),
            detail: self
                .template_path()
                .map(|p| leaf(&p).replace('_', " "))
                .unwrap_or_default(),
            fields: self
                .settings()
                .into_iter()
                .map(|s| Field {
                    label: s.label,
                    path: s.path.to_owned(),
                    value: plain_words(&s.value),
                })
                .collect(),
        });
        out.wires = wires.into_iter().collect();
        Ok(out)
    }

    /// The wires from curves: to a slot where the curve writes one, to the
    /// pass where it writes a register no slot fills.
    fn animations(
        &self,
        lod: usize,
        wires: &mut BTreeSet<Wire>,
        problems: &mut Vec<String>,
    ) -> Result<()> {
        let tree = Tree::read(self.compiled()?)?;
        let Some(layers) = tree.lods.get(lod) else {
            return Ok(());
        };
        let curves = self.curves();
        for (layer, passes) in layers.iter().enumerate() {
            for (pass, implementations) in passes.iter().enumerate() {
                for (implementation, writes) in implementations.iter().enumerate() {
                    let at = PassAt { lod, layer, pass };
                    for (kind, w) in writes
                        .iter()
                        .enumerate()
                        .flat_map(|(k, l)| l.iter().map(move |w| (k, w)))
                    {
                        // Only a picture takes every curve it names.
                        let take = if kind == BITMAPS { w.sources.len() } else { 1 };
                        for &(property, component) in w.sources.iter().take(take) {
                            let Some(curve) =
                                usize::try_from(property).ok().filter(|p| *p < curves)
                            else {
                                problems.push(format!("Layer {layer}, pass {pass} is animated by a curve the shader does not have."));
                                continue;
                            };
                            let to = self.written(at, implementation, kind, w);

                            let into = match kind {
                                BITMAPS => movement_words(component),
                                PIXELS => format!(
                                    "{}, {}",
                                    colour_words(w.word),
                                    lane_words(u16::from(w.how) & 7)
                                ),
                                VERTICES if (5..=20).contains(&(w.word >> 5 & 0x1f)) => continue,
                                VERTICES => format!(
                                    "{}, {}",
                                    vector_words(w.word),
                                    lane_words(w.word >> 5 & 0x1f)
                                ),
                                _ => format!(
                                    "{} {}",
                                    WRITES[kind]
                                        .trim_end_matches("_animations")
                                        .replace('_', " "),
                                    w.word & 0xff
                                ),
                            };
                            wires.insert(Wire {
                                from: NodeId::Curve(curve),
                                to,
                                into,
                            });
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// The slot whose own value a write stands in for, or the pass.
    fn written(&self, at: PassAt, implementation: usize, kind: usize, w: &Write) -> NodeId {
        let slots = match kind {
            BITMAPS => SlotKind::Bitmap,
            PIXELS => SlotKind::Colour,
            VERTICES => SlotKind::Vector,
            _ => return pass_id(at),
        };
        let Some(t) = &self.state.template else {
            return pass_id(at);
        };
        let reads = |u: &Use| {
            if kind == BITMAPS {
                return u.word & 0xff == w.word & 0xff;
            }
            register(kind, u.word) == register(kind, w.word)
                && lanes_written(kind, u.word, u.lanes) & lanes_written(kind, w.word, w.how) != 0
        };
        (0..self.slots(slots))
            .map(|i| Slot::new(slots, i))
            .find(|s| {
                t.uses(*s)
                    .iter()
                    .any(|u| u.at == at && u.implementation == implementation && reads(u))
            })
            .map_or_else(|| pass_id(at), NodeId::Slot)
    }

    fn slot_node(&self, slot: Slot, title: String, r: &Record, lod: usize) -> ViewNode {
        let path = |field: &str| {
            format!(
                "postprocess[0].{}[{}].{field}",
                super::list_of(slot.kind),
                slot.index
            )
        };
        let show = |field: &str| r.get(field).map(tags::defs::show).unwrap_or_default();
        let (value, fields) = match slot.kind {
            SlotKind::Bitmap => {
                let name = named(r.get("bitmap"));
                let picture = name.as_deref().map_or_else(
                    || "the game's default".to_owned(),
                    |n| leaf(n).replace('_', " "),
                );
                (
                    picture,
                    vec![
                        Field {
                            label: "Picture",
                            path: path("bitmap"),
                            value: name.unwrap_or_default(),
                        },
                        Field {
                            label: "Image",
                            path: path("image"),
                            value: show("image"),
                        },
                        Field {
                            label: "Loads smaller by",
                            path: path("lod_offset"),
                            value: show("lod_offset"),
                        },
                    ],
                )
            }
            SlotKind::Colour => {
                let argb = match r.get("color") {
                    Some(Val::Int(v)) => *v as u32,
                    _ => 0,
                };
                let words = format!(
                    "#{:06x}, alpha {}",
                    argb & 0x00ff_ffff,
                    short((argb >> 24) as f32 / 255.0)
                );
                (
                    words.clone(),
                    vec![Field {
                        label: "Colour",
                        path: path("color"),
                        value: words,
                    }],
                )
            }
            SlotKind::Vector => {
                let words = match r.get("vector") {
                    Some(Val::List(l)) => l
                        .iter()
                        .map(|v| match v {
                            Val::Float(f) => short(*f),
                            other => tags::defs::show(other),
                        })
                        .collect::<Vec<_>>()
                        .join(", "),
                    _ => String::new(),
                };
                (
                    words.clone(),
                    vec![Field {
                        label: "Numbers",
                        path: path("vector"),
                        value: words,
                    }],
                )
            }
        };
        let used = self
            .state
            .template
            .as_ref()
            .is_none_or(|t| t.uses(slot).iter().any(|u| u.at.lod == lod));
        ViewNode {
            id: NodeId::Slot(slot),
            title,
            detail: if used {
                value
            } else {
                format!("{value} (not read at this distance)")
            },
            fields,
        }
    }
}

fn pass_id(at: PassAt) -> NodeId {
    NodeId::Pass {
        layer: at.layer,
        pass: at.pass,
    }
}

/// What a picture's component moves
/// (docs/formats/tags/shader-instances.md, "Animated bitmap frames and
/// components").
fn movement_words(component: i16) -> String {
    match component {
        0 => "image",
        1 => "scale across",
        2 => "scale down",
        3 => "scale deep",
        4 => "offset across",
        5 => "offset down",
        6 => "offset deep",
        7 => "turn",
        _ => "nothing the game reads",
    }
    .to_owned()
}

/// The lanes a direct write's mode names.
fn lane_words(mode: u16) -> &'static str {
    match mode {
        0 => "red (x)",
        1 => "green (y)",
        2 => "blue (z)",
        3 => "alpha (w)",
        4 => "colour",
        _ => "nothing",
    }
}

fn plain_words(p: &super::Plain) -> String {
    use super::Plain;
    match p {
        Plain::Number(v) => short(*v),
        Plain::Whole(v) => v.to_string(),
        Plain::Colour([r, g, b]) => format!("{}, {}, {}", short(*r), short(*g), short(*b)),
        Plain::Text(t) => t.clone(),
        Plain::Choice(c) => format!("choice {c}"),
        Plain::Flags(f) => format!("{f:#x}"),
    }
}
