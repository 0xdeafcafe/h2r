//! Shaders to start from. Each draws as it is; its pictures are left for a
//! person to choose, and until then a texture is white and a normal map
//! flat.

use serde::{Deserialize, Serialize};

use super::kinds::{Combine, Kind, Sum, Value, Wave};
use super::{Cover, End, Graph, Look, NodeId};

/// A shader to start from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Template {
    GlowStrip,
    Metal,
    Glass,
    EnergyShield,
    Hologram,
    Water,
    Skin,
}

struct Build(Graph);

impl Build {
    fn new(name: &str, cover: Cover, two_sided: bool) -> Self {
        let mut graph = Graph::new(name);
        graph.look = Look { cover, two_sided };
        Self(graph)
    }

    /// A node `column` columns left of the surface.
    fn node(&mut self, kind: Kind, name: &str, column: u8, row: u8) -> NodeId {
        let id = self
            .0
            .add(kind, [-240.0 * f32::from(column), 160.0 * f32::from(row)]);
        if let Some(n) = self.0.node_mut(id) {
            name.clone_into(&mut n.name);
        }
        id
    }

    fn set(&mut self, node: NodeId, input: &str, value: Value) {
        if let Some(n) = self.0.node_mut(node) {
            n.values.insert(input.to_owned(), value);
        }
    }

    fn number(&mut self, node: NodeId, input: &str, value: f32) {
        self.set(node, input, Value::Number(value));
    }

    fn colour(&mut self, node: NodeId, input: &str, value: [f32; 3]) {
        self.set(node, input, Value::Colour(value));
    }

    fn pair(&mut self, node: NodeId, input: &str, value: [f32; 2]) {
        self.set(node, input, Value::Uv(value));
    }

    fn wire(&mut self, from: NodeId, output: &str, to: NodeId, input: &str) {
        self.0.wire(End::new(from, output), End::new(to, input));
    }
}

/// The surface of a new graph.
const SURFACE: NodeId = NodeId(0);

fn picture() -> Kind {
    Kind::Texture {
        picture: String::new(),
        repeat: true,
    }
}

fn bumps() -> Kind {
    Kind::Normal {
        picture: String::new(),
        repeat: true,
    }
}

impl Template {
    /// Sand, the starting colour for the paint over Metal's two pictures.
    pub const SAND: [f32; 3] = [182.0 / 255.0, 153.0 / 255.0, 95.0 / 255.0];

    pub const ALL: [Self; 7] = [
        Self::GlowStrip,
        Self::Metal,
        Self::Glass,
        Self::EnergyShield,
        Self::Hologram,
        Self::Water,
        Self::Skin,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::GlowStrip => "Glow strip",
            Self::Metal => "Metal",
            Self::Glass => "Glass",
            Self::EnergyShield => "Energy shield",
            Self::Hologram => "Hologram",
            Self::Water => "Water",
            Self::Skin => "Skin",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::GlowStrip => "A dark surface with a light that breathes",
            Self::Metal => "Painted metal that reflects more at its edges",
            Self::Glass => "Clear in front, bright at its edges",
            Self::EnergyShield => "Moving energy that fades with the shield",
            Self::Hologram => "Lines of light that climb and flicker",
            Self::Water => "Two sets of ripples over a deep colour",
            Self::Skin => "A soft surface, warmer at its edges",
        }
    }

    /// The template as a new graph.
    pub fn graph(self) -> Graph {
        let name = self.label();
        let mut graph = match self {
            Self::GlowStrip => glow_strip(name),
            Self::Metal => metal(name),
            Self::Glass => glass(name),
            Self::EnergyShield => energy_shield(name),
            Self::Hologram => hologram(name),
            Self::Water => water(name),
            Self::Skin => skin(name),
        };
        graph.template = Some(self);
        graph
    }
}

fn glow_strip(name: &str) -> Graph {
    let mut b = Build::new(name, Cover::Solid, false);
    let strip = b.node(picture(), "Strip picture", 3, 0);
    let colour = b.node(Kind::Colour, "Glow colour", 3, 1);
    let pulse = b.node(Kind::Pulse { wave: Wave::Smooth }, "Breathing", 2, 2);
    let tint = b.node(Kind::Tint, "", 2, 0);
    let glow = b.node(Kind::Glow, "", 1, 1);
    b.colour(colour, "value", [0.1, 0.65, 1.0]);
    b.number(pulse, "speed", 0.5);
    b.number(pulse, "low", 0.9);
    b.number(pulse, "high", 1.5);
    b.wire(strip, "colour", tint, "colour");
    b.wire(colour, "colour", tint, "tint");
    b.wire(tint, "colour", glow, "colour");
    b.wire(pulse, "value", glow, "brightness");
    b.wire(glow, "colour", SURFACE, "glow");
    b.colour(SURFACE, "colour", [0.04; 3]);
    b.colour(SURFACE, "shine", [0.2; 3]);
    b.0
}

fn metal(name: &str) -> Graph {
    let mut b = Build::new(name, Cover::Solid, false);
    let base = b.node(picture(), "Base picture", 3, 0);
    let dirt = b.node(picture(), "Dirt", 3, 2);
    let bump = b.node(bumps(), "Bumps", 3, 4);
    let scratches = b.node(Kind::Mask, "Scratches", 2, 0);
    let paint = b.node(Kind::Tint, "Paint", 1, 0);
    let edge = b.node(Kind::Fresnel, "Edges", 2, 2);
    let sky = b.node(Kind::Reflection, "Sky in it", 2, 4);
    let shine = b.node(Kind::Tint, "Shine there", 1, 3);

    b.pair(dirt, "tiling", [10.0, 10.0]);
    b.wire(base, "colour", scratches, "under");
    b.wire(dirt, "colour", scratches, "over");
    b.number(scratches, "mask", 0.7);
    b.wire(scratches, "colour", paint, "colour");
    b.colour(paint, "tint", Template::SAND);
    b.wire(paint, "colour", SURFACE, "colour");
    b.wire(bump, "normal", SURFACE, "normal");
    b.wire(bump, "normal", edge, "normal");
    b.wire(bump, "normal", sky, "normal");
    b.number(edge, "centre", 0.12);
    b.number(edge, "edge", 0.93);
    b.wire(sky, "colour", shine, "colour");
    b.wire(edge, "value", shine, "tint");
    b.wire(shine, "colour", SURFACE, "reflection");
    b.colour(SURFACE, "shine", [0.21; 3]);
    b.0
}

fn glass(name: &str) -> Graph {
    let mut b = Build::new(name, Cover::Blend, true);
    let edge = b.node(Kind::Fresnel, "Edges", 2, 1);
    let around = b.node(Kind::Reflection, "", 1, 0);
    b.number(edge, "centre", 0.15);
    b.number(edge, "edge", 0.9);
    b.wire(edge, "value", around, "tint");
    b.wire(around, "colour", SURFACE, "reflection");
    b.wire(edge, "value", SURFACE, "opacity");
    b.colour(SURFACE, "colour", [0.05, 0.08, 0.09]);
    b.colour(SURFACE, "shine", [1.0; 3]);
    b.number(SURFACE, "gloss", 0.9);
    b.0
}

fn energy_shield(name: &str) -> Graph {
    let mut b = Build::new(name, Cover::Add, true);
    let slide = b.node(Kind::Scroll, "Flow", 5, 0);
    let cloud = b.node(Kind::Noise, "Energy", 4, 0);
    let veins = b.node(Kind::Range, "Veins", 3, 0);
    let edge = b.node(Kind::Fresnel, "Edges", 3, 1);
    let both = b.node(Kind::Sum { sum: Sum::Add }, "", 2, 0);
    let colour = b.node(Kind::Colour, "Shield colour", 2, 1);
    let glow = b.node(Kind::Glow, "", 1, 0);
    let state = b.node(Kind::Damage, "Shield left", 1, 2);
    b.pair(slide, "speed", [0.03, 0.12]);
    b.wire(slide, "uv", cloud, "uv");
    b.number(cloud, "speed", 0.7);
    b.wire(cloud, "value", veins, "value");
    b.number(veins, "low", 0.5);
    b.number(veins, "high", 0.8);
    b.number(edge, "power", 2.5);
    b.wire(veins, "value", both, "a");
    b.wire(edge, "value", both, "b");
    b.colour(colour, "value", [0.95, 0.6, 0.15]);
    b.wire(colour, "colour", glow, "colour");
    b.wire(both, "value", glow, "brightness");
    b.wire(glow, "colour", SURFACE, "glow");
    b.wire(state, "shield", SURFACE, "opacity");
    b.colour(SURFACE, "colour", [0.0; 3]);
    b.0
}

fn hologram(name: &str) -> Graph {
    let mut b = Build::new(name, Cover::Add, true);
    let shape = b.node(picture(), "Picture", 4, 0);
    let colour = b.node(Kind::Colour, "Light colour", 4, 1);
    let tint = b.node(Kind::Tint, "", 3, 0);
    let lines = b.node(Kind::Lines, "Scan lines", 4, 2);
    let edge = b.node(Kind::Fresnel, "Edges", 4, 3);
    let both = b.node(Kind::Sum { sum: Sum::Add }, "", 3, 2);
    let flicker = b.node(
        Kind::Pulse {
            wave: Wave::Triangle,
        },
        "Flicker",
        3,
        3,
    );
    let bright = b.node(Kind::Sum { sum: Sum::Multiply }, "", 2, 2);
    let glow = b.node(Kind::Glow, "", 1, 0);
    b.colour(colour, "value", [0.2, 0.7, 1.0]);
    b.wire(shape, "colour", tint, "colour");
    b.wire(colour, "colour", tint, "tint");
    b.number(lines, "spacing", 0.03);
    b.number(edge, "centre", 0.2);
    b.wire(lines, "value", both, "a");
    b.wire(edge, "value", both, "b");
    b.number(flicker, "speed", 9.0);
    b.number(flicker, "low", 0.8);
    b.wire(both, "value", bright, "a");
    b.wire(flicker, "value", bright, "b");
    b.wire(tint, "colour", glow, "colour");
    b.wire(bright, "value", glow, "brightness");
    b.wire(glow, "colour", SURFACE, "glow");
    b.colour(SURFACE, "colour", [0.0; 3]);
    b.0
}

fn water(name: &str) -> Graph {
    let mut b = Build::new(name, Cover::Blend, false);
    let near = b.node(Kind::Scroll, "Ripples one way", 5, 0);
    let far = b.node(Kind::Scroll, "Ripples another", 5, 1);
    let first = b.node(bumps(), "Ripples", 4, 0);
    let second = b.node(bumps(), "Ripples again", 4, 1);
    let mixed = b.node(Kind::MixNormals, "", 3, 0);
    let edge = b.node(Kind::Fresnel, "Edges", 2, 1);
    let around = b.node(Kind::Reflection, "", 1, 1);
    let cloud = b.node(Kind::Noise, "Depth", 3, 2);
    let deep = b.node(Kind::Mask, "Water colour", 2, 2);
    let sky = b.node(
        Kind::Combine {
            how: Combine::Screen,
        },
        "",
        1,
        2,
    );
    b.pair(near, "speed", [0.03, 0.02]);
    b.pair(near, "tiling", [4.0, 4.0]);
    b.pair(far, "speed", [-0.02, 0.035]);
    b.pair(far, "tiling", [7.0, 7.0]);
    b.wire(near, "uv", first, "uv");
    b.wire(far, "uv", second, "uv");
    b.wire(first, "normal", mixed, "a");
    b.wire(second, "normal", mixed, "b");
    b.wire(mixed, "normal", SURFACE, "normal");
    b.wire(mixed, "normal", edge, "normal");
    b.wire(mixed, "normal", around, "normal");
    b.number(edge, "power", 4.0);
    b.number(edge, "centre", 0.05);
    b.number(edge, "edge", 0.8);
    b.wire(edge, "value", around, "tint");
    b.wire(around, "colour", SURFACE, "reflection");
    b.pair(cloud, "size", [2.0, 2.0]);
    b.number(cloud, "speed", 0.2);
    b.colour(deep, "under", [0.01, 0.08, 0.1]);
    b.colour(deep, "over", [0.03, 0.2, 0.22]);
    b.wire(cloud, "value", deep, "mask");
    b.wire(deep, "colour", sky, "a");
    b.colour(sky, "b", [0.01, 0.02, 0.03]);
    b.wire(sky, "colour", SURFACE, "colour");
    b.colour(SURFACE, "shine", [0.9; 3]);
    b.number(SURFACE, "gloss", 0.85);
    b.number(SURFACE, "opacity", 0.85);
    b.0
}

fn skin(name: &str) -> Graph {
    let mut b = Build::new(name, Cover::Solid, false);
    let base = b.node(picture(), "Skin picture", 3, 0);
    let bump = b.node(bumps(), "Bumps", 3, 1);
    let edge = b.node(Kind::Fresnel, "Edges", 2, 1);
    let warm = b.node(Kind::Tint, "Warmer", 2, 0);
    let mixed = b.node(Kind::Mask, "", 1, 0);
    b.wire(base, "colour", warm, "colour");
    b.colour(warm, "tint", [1.0, 0.62, 0.5]);
    b.wire(base, "colour", mixed, "under");
    b.wire(warm, "colour", mixed, "over");
    b.wire(bump, "normal", edge, "normal");
    b.number(edge, "power", 2.0);
    b.number(edge, "edge", 0.7);
    b.wire(edge, "value", mixed, "mask");
    b.wire(mixed, "colour", SURFACE, "colour");
    b.wire(bump, "normal", SURFACE, "normal");
    b.colour(SURFACE, "shine", [0.12; 3]);
    b.number(SURFACE, "gloss", 0.35);
    b.0
}
