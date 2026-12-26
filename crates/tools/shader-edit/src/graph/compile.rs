//! A graph as WGSL. The text comes from the nodes the surface reaches, in
//! an order that depends on the graph alone, and the values stay out of it:
//! the same graph always gives the same text, and dragging a value gives
//! the same text again with other numbers in the buffer.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use super::kinds::{Combine, Kind, ObjectColour, Sum, Type, Unwired, Value, Wave};
use super::{Cover, FORMAT, Graph, Look, Node, NodeId};
use crate::{Result, refuse};

/// Most inputs with a value of their own in a shader: the length of
/// `GraphMaterial.values`.
pub const MAX_VALUES: usize = 128;
/// Most pictures a shader draws from.
pub const MAX_TEXTURES: usize = 8;
/// Most object functions a shader reads.
pub const MAX_FUNCTIONS: usize = 8;

/// The host a preview puts ahead of a program: one matrix in bind group 0,
/// and no fog.
pub const HOST_PREVIEW: &str = include_str!("host_preview.wgsl");

const SHARED: &str = include_str!("graph.wgsl");

/// The binding in group 1 of the picture at `index` of
/// [`Program::pictures`].
pub const fn texture_binding(index: usize) -> u32 {
    1 + index as u32
}

/// The binding in group 1 of that picture's sampler.
pub const fn sampler_binding(index: usize) -> u32 {
    1 + (MAX_TEXTURES + index) as u32
}

/// Whose value a place in the material's buffer holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValueSlot {
    pub node: NodeId,
    pub input: String,
}

/// A picture a program draws from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    /// The bitmap tag's path.
    pub path: String,
    /// Whether it repeats past its edges.
    pub repeat: bool,
}

/// A compiled graph.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Program {
    pub look: Look,
    /// Everything but the host ([`Program::module`]).
    pub wgsl: String,
    /// `GraphMaterial.values`, a place an input.
    pub values: Vec<ValueSlot>,
    pub pictures: Vec<Picture>,
    /// The object functions `GraphObject.functions` holds, in order.
    pub functions: Vec<String>,
}

impl Program {
    /// The whole module under `host`, which declares bind group 0 and
    /// `graph_clip`, `graph_depth` and `graph_fog`.
    pub fn module(&self, host: &str) -> String {
        format!("{host}\n{}", self.wgsl)
    }
}

/// A shader as a renderer takes it, with no graph to read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cooked {
    pub format: u32,
    pub name: String,
    pub program: Program,
    /// The numbers `GraphMaterial.values` starts with, [`MAX_VALUES`] long.
    pub values: Vec<[f32; 4]>,
    /// Whether `fs_glow` draws anything.
    pub glows: bool,
}

impl Graph {
    /// The graph as WGSL, or what stops it.
    pub fn compile(&self) -> Result<Program> {
        if let Some(p) = self.problems().into_iter().next() {
            return refuse(p.why);
        }
        let values = self.value_slots();
        if values.len() > MAX_VALUES {
            return refuse(format!(
                "this shader's nodes have {} values between them, and a shader has at most {MAX_VALUES}",
                values.len()
            ));
        }
        let Some(surface) = self.surface() else {
            return refuse("this shader has no surface, so it draws nothing");
        };
        let order = match self.order([surface.id]) {
            Ok(order) => order,
            Err(_) => return refuse("these nodes feed each other in a loop"),
        };
        let mut w = Writer {
            graph: self,
            slots: values
                .iter()
                .enumerate()
                .map(|(i, s)| ((s.node, s.input.as_str()), i))
                .collect(),
            pictures: Vec::new(),
            functions: Vec::new(),
            body: String::new(),
        };
        for node in order.iter().filter_map(|id| self.node(*id)) {
            w.node(node)?;
        }
        let Writer {
            graph: _,
            slots,
            pictures,
            functions,
            body,
        } = w;
        drop(slots);
        let mut wgsl = SHARED.to_owned();
        for i in 0..pictures.len() {
            let (texture, sampler) = (texture_binding(i), sampler_binding(i));
            let _ = write!(
                wgsl,
                "\n@group(1) @binding({texture}) var graph_picture_{i}: texture_2d<f32>;\n\
                 @group(1) @binding({sampler}) var graph_sampler_{i}: sampler;\n"
            );
        }
        let _ = write!(
            wgsl,
            "\nfn graph_surface(px: GraphPixel, face: vec3<f32>, eye_way: vec3<f32>) -> GraphSurface {{\n{body}}}\n{}",
            stages(self.look.cover)
        );
        Ok(Program {
            look: self.look,
            wgsl,
            values,
            pictures,
            functions,
        })
    }

    /// The material's values, as [`Program::values`] of this graph places
    /// them. A changed value changes these and nothing of the program.
    pub fn values(&self) -> Vec<[f32; 4]> {
        let mut out: Vec<[f32; 4]> = self
            .value_slots()
            .iter()
            .filter_map(|s| self.node(s.node)?.value(&s.input))
            .map(Value::lanes)
            .collect();
        out.resize(MAX_VALUES, [0.0; 4]);
        out
    }

    /// Whether the surface can glow: a wire says it does, a value when it
    /// is not black.
    pub fn glows(&self) -> bool {
        self.surface().is_some_and(|s| {
            self.source(s.id, "glow").is_some()
                || s.value("glow")
                    .is_some_and(|v| v.lanes().iter().any(|&v| v != 0.0))
        })
    }

    /// The compiled shader with its values, for the game.
    pub fn cook(&self) -> Result<Cooked> {
        Ok(Cooked {
            format: FORMAT,
            name: self.name.clone(),
            program: self.compile()?,
            values: self.values(),
            glows: self.glows(),
        })
    }

    /// Every input that can hold a value, wired or not and reached or not:
    /// so a wire moves no value.
    fn value_slots(&self) -> Vec<ValueSlot> {
        self.nodes
            .iter()
            .flat_map(|n| {
                let own = n
                    .kind
                    .inputs()
                    .iter()
                    .filter(|p| matches!(p.unwired, Unwired::Value(_)));
                own.map(move |p| ValueSlot {
                    node: n.id,
                    input: p.id.to_owned(),
                })
            })
            .collect()
    }
}

struct Writer<'a> {
    graph: &'a Graph,
    slots: BTreeMap<(NodeId, &'a str), usize>,
    pictures: Vec<Picture>,
    functions: Vec<String>,
    body: String,
}

impl Writer<'_> {
    /// An input as an expression of its own type.
    fn input(&self, node: &Node, id: &str) -> String {
        let Some(port) = node.kind.input(id) else {
            return "0.0".to_owned();
        };
        let wired = self.graph.source(node.id, id).and_then(|from| {
            let source = self.graph.node(from.node)?;
            let given = source.kind.output(&from.port)?.ty;
            Some((read(source, &from.port), given))
        });
        if let Some((text, given)) = wired {
            return if given == Type::Number && port.ty == Type::Colour {
                format!("vec3<f32>({text})")
            } else {
                text
            };
        }
        match port.unwired {
            Unwired::ModelUv => "px.uv".to_owned(),
            Unwired::ModelNormal => "face".to_owned(),
            Unwired::Value(v) => {
                let slot = self.slots.get(&(node.id, id)).copied().unwrap_or_default();
                format!("graph_material.values[{slot}].{}", v.ty().wgsl())
            }
        }
    }

    /// A picture's sample, or `none` where no picture is chosen.
    fn sample(&mut self, picture: &str, repeat: bool, uv: &str, none: &str) -> Result<String> {
        if picture.is_empty() {
            return Ok(none.to_owned());
        }
        let want = Picture {
            path: picture.to_owned(),
            repeat,
        };
        let i = match self.pictures.iter().position(|p| *p == want) {
            Some(i) => i,
            None if self.pictures.len() == MAX_TEXTURES => {
                return refuse(format!(
                    "a shader draws from at most {MAX_TEXTURES} pictures"
                ));
            }
            None => {
                self.pictures.push(want);
                self.pictures.len() - 1
            }
        };
        Ok(format!(
            "textureSample(graph_picture_{i}, graph_sampler_{i}, {uv})"
        ))
    }

    /// An object function's place, or nothing for no name.
    fn function(&mut self, name: &str) -> Result<String> {
        if name.is_empty() {
            return Ok("0.0".to_owned());
        }
        let i = match self.functions.iter().position(|f| f == name) {
            Some(i) => i,
            None if self.functions.len() == MAX_FUNCTIONS => {
                return refuse(format!(
                    "a shader reads at most {MAX_FUNCTIONS} object functions"
                ));
            }
            None => {
                self.functions.push(name.to_owned());
                self.functions.len() - 1
            }
        };
        Ok(format!(
            "graph_object.functions[{}].{}",
            i / 4,
            ["x", "y", "z", "w"][i % 4]
        ))
    }

    fn node(&mut self, n: &Node) -> Result<()> {
        let g = |id: &str| self.input(n, id);
        let text = match &n.kind {
            Kind::Surface => {
                let text = format!(
                    "    var out: GraphSurface;\n    out.colour = {};\n    out.normal = {};\n    out.shine = {};\n    \
                     out.gloss = {};\n    out.reflection = {};\n    out.glow = {};\n    out.opacity = {};\n    return out;\n",
                    self.input(n, "colour"),
                    self.input(n, "normal"),
                    self.input(n, "shine"),
                    self.input(n, "gloss"),
                    self.input(n, "reflection"),
                    self.input(n, "glow"),
                    self.input(n, "opacity"),
                );
                self.body += &text;
                return Ok(());
            }
            Kind::Number | Kind::Colour => g("value"),
            Kind::Texture { picture, repeat } => {
                let uv = g("uv");
                self.sample(picture, *repeat, &uv, "vec4<f32>(1.0)")?
            }
            Kind::Normal { picture, repeat } => {
                let (uv, strength) = (g("uv"), g("strength"));
                let texel = self.sample(picture, *repeat, &uv, "vec4<f32>(0.5, 0.5, 1.0, 1.0)")?;
                format!("graph_bump({texel}.rgb, {strength}, px, face)")
            }
            Kind::Detail { picture } => {
                let (colour, uv, tiling, amount) = (g("colour"), g("uv"), g("tiling"), g("amount"));
                let texel =
                    self.sample(picture, true, &format!("{uv} * {tiling}"), "vec4<f32>(0.5)")?;
                format!("{colour} * mix(vec3<f32>(1.0), 2.0 * {texel}.rgb, {amount})")
            }
            Kind::Tint => format!("{} * {}", g("colour"), g("tint")),
            Kind::Glow => format!("{} * {}", g("colour"), g("brightness")),
            Kind::Fresnel => {
                format!(
                    "graph_fresnel({}, eye_way, {}, {}, {})",
                    g("normal"),
                    g("power"),
                    g("centre"),
                    g("edge")
                )
            }
            Kind::Scroll => format!(
                "{} * {} + graph_seconds() * {}",
                g("uv"),
                g("tiling"),
                g("speed")
            ),
            Kind::Distort => format!("{} + (2.0 * {} - 1.0) * {}", g("uv"), g("by"), g("amount")),
            Kind::Pulse { wave } => {
                let wave = match wave {
                    Wave::Smooth => "smooth",
                    Wave::Triangle => "triangle",
                    Wave::Saw => "saw",
                    Wave::Blink => "blink",
                };
                format!(
                    "mix({}, {}, graph_wave_{wave}(graph_seconds() * {} + {}))",
                    g("low"),
                    g("high"),
                    g("speed"),
                    g("offset")
                )
            }
            Kind::Noise => format!(
                "graph_noise({} * {}, graph_seconds() * {})",
                g("uv"),
                g("size"),
                g("speed")
            ),
            Kind::Lines => {
                format!(
                    "graph_lines(px.world.z, {}, {}, {})",
                    g("spacing"),
                    g("speed"),
                    g("width")
                )
            }
            Kind::Mask => format!(
                "mix({}, {}, clamp({}, 0.0, 1.0))",
                g("under"),
                g("over"),
                g("mask")
            ),
            Kind::Range => format!("graph_range({}, {}, {})", g("value"), g("low"), g("high")),
            Kind::MixNormals => format!("graph_unit({} + {} - face)", g("a"), g("b")),
            Kind::Reflection => format!(
                "textureSampleLevel(graph_cube, graph_cube_sampler, reflect(-eye_way, {}), 6.0 * clamp({}, 0.0, 1.0)).rgb * {}",
                g("normal"),
                g("blur"),
                g("tint")
            ),
            Kind::Damage => {
                "clamp(graph_object.state.xy, vec2<f32>(0.0), vec2<f32>(1.0))".to_owned()
            }
            Kind::TeamColour { which } => {
                let i = match which {
                    ObjectColour::Primary => 0,
                    ObjectColour::Secondary => 1,
                    ObjectColour::Tertiary => 2,
                    ObjectColour::Quaternary => 3,
                };
                format!("graph_object.colours[{i}].rgb")
            }
            Kind::Object { function } => self.function(function)?,
            Kind::Time => "graph_seconds()".to_owned(),
            Kind::Sum { sum } => {
                let (a, b) = (g("a"), g("b"));
                match sum {
                    Sum::Add => format!("{a} + {b}"),
                    Sum::Subtract => format!("{a} - {b}"),
                    Sum::Multiply => format!("{a} * {b}"),
                    Sum::Power => format!("pow(max({a}, 1e-5), {b})"),
                    Sum::Smaller => format!("min({a}, {b})"),
                    Sum::Larger => format!("max({a}, {b})"),
                }
            }
            Kind::Combine { how } => {
                let (a, b) = (g("a"), g("b"));
                match how {
                    Combine::Add => format!("{a} + {b}"),
                    Combine::Multiply => format!("{a} * {b}"),
                    Combine::Screen => format!("1.0 - (1.0 - {a}) * (1.0 - {b})"),
                }
            }
            Kind::Split => g("colour"),
        };
        let _ = writeln!(self.body, "    let n{} = {text};", n.id.0);
        Ok(())
    }
}

/// An output of a node written by [`Writer::node`].
fn read(node: &Node, port: &str) -> String {
    let n = format!("n{}", node.id.0);
    match (&node.kind, port) {
        (Kind::Texture { .. }, "colour") => format!("{n}.rgb"),
        (Kind::Texture { .. } | Kind::Split, "red") => format!("{n}.r"),
        (Kind::Texture { .. } | Kind::Split, "green") => format!("{n}.g"),
        (Kind::Texture { .. } | Kind::Split, "blue") => format!("{n}.b"),
        (Kind::Texture { .. }, "alpha") => format!("{n}.a"),
        (Kind::Split, "brightness") => format!("dot({n}, vec3<f32>(0.299, 0.587, 0.114))"),
        (Kind::Damage, "health") => format!("{n}.x"),
        (Kind::Damage, "shield") => format!("{n}.y"),
        (Kind::Damage, "damage") => format!("(1.0 - {n}.x)"),
        (Kind::Damage, "shield_loss") => format!("(1.0 - {n}.y)"),
        _ => n,
    }
}

/// The two pixel stages: the surface, and its glow alone for the layer the
/// game blurs.
fn stages(cover: Cover) -> String {
    let (hole, colour, share) = match cover {
        Cover::Solid => (
            "",
            "vec4<f32>(graph_fog(graph_lit(s, eye_way), px.world, false), 1.0)",
            "1.0",
        ),
        Cover::CutOut => (
            "    if (s.opacity < 0.5) {\n        discard;\n    }\n",
            "vec4<f32>(graph_fog(graph_lit(s, eye_way), px.world, false), 1.0)",
            "1.0",
        ),
        Cover::Blend => (
            "",
            "vec4<f32>(graph_fog(graph_lit(s, eye_way), px.world, false), clamp(s.opacity, 0.0, 1.0))",
            "clamp(s.opacity, 0.0, 1.0)",
        ),
        Cover::Add => (
            "",
            "vec4<f32>(graph_fog(graph_lit(s, eye_way) * clamp(s.opacity, 0.0, 1.0), px.world, true), 0.0)",
            "clamp(s.opacity, 0.0, 1.0)",
        ),
    };
    let stage = |name: &str, colour: &str| {
        format!(
            "
@fragment
fn {name}(px: GraphPixel, @builtin(front_facing) front: bool) -> GraphOut {{
    let out_way = graph_unit(px.normal);
    let face = select(-out_way, out_way, front);
    let eye_way = graph_unit(graph_object.eye.xyz - px.world);
    let s = graph_surface(px, face, eye_way);
    var out: GraphOut;
    out.colour = {colour};
    out.depth = graph_depth(px.clip);
{hole}    return out;
}}
"
        )
    };
    let glow = format!("vec4<f32>(graph_fog(s.glow * {share}, px.world, true), 1.0)");
    stage("fs_main", colour) + &stage("fs_glow", &glow)
}
