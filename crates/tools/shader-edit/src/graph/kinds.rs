//! The nodes of a graph: what each takes, what it gives and what it is for.
//!
//! A kind's settings are part of the program, so changing one compiles it
//! again. Everything a person drags is an input's value, which is a number
//! in a buffer and compiles nothing.

use serde::{Deserialize, Serialize};

/// What a wire carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Type {
    Number,
    /// A place on a picture, across and down.
    Uv,
    /// Red, green and blue, as the game's textures hold them.
    Colour,
    /// A direction in the world, one unit long.
    Direction,
}

impl Type {
    pub fn label(self) -> &'static str {
        match self {
            Self::Number => "a number",
            Self::Uv => "a place on a picture",
            Self::Colour => "a colour",
            Self::Direction => "a direction",
        }
    }

    /// Whether an input of this type takes `from`. A number does for a
    /// colour, as a grey.
    pub fn takes(self, from: Self) -> bool {
        self == from || (self == Self::Colour && from == Self::Number)
    }

    pub(super) fn wgsl(self) -> &'static str {
        match self {
            Self::Number => "x",
            Self::Uv => "xy",
            Self::Colour | Self::Direction => "xyz",
        }
    }
}

/// The value of an input nothing is wired to.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Value {
    Number(f32),
    Uv([f32; 2]),
    Colour([f32; 3]),
}

impl Value {
    pub fn ty(self) -> Type {
        match self {
            Self::Number(_) => Type::Number,
            Self::Uv(_) => Type::Uv,
            Self::Colour(_) => Type::Colour,
        }
    }

    /// As the material's buffer holds it.
    pub fn lanes(self) -> [f32; 4] {
        match self {
            Self::Number(x) => [x, 0.0, 0.0, 0.0],
            Self::Uv([x, y]) => [x, y, 0.0, 0.0],
            Self::Colour([r, g, b]) => [r, g, b, 0.0],
        }
    }

    pub(super) fn is_finite(self) -> bool {
        self.lanes().iter().all(|v| v.is_finite())
    }
}

/// What an input reads when nothing is wired to it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Unwired {
    /// The node's own value, starting at this.
    Value(Value),
    /// The model's UVs.
    ModelUv,
    /// The model's own normal.
    ModelNormal,
}

/// An input.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Port {
    pub id: &'static str,
    pub label: &'static str,
    pub ty: Type,
    pub unwired: Unwired,
}

/// An output.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Out {
    pub id: &'static str,
    pub label: &'static str,
    pub ty: Type,
}

/// The shape of a pulse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wave {
    #[default]
    Smooth,
    /// Up and down in straight lines.
    Triangle,
    /// Up, then back at once.
    Saw,
    /// On and off.
    Blink,
}

/// One of the object's own colours. A player's armour takes the team's
/// colour in the first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectColour {
    #[default]
    Primary,
    Secondary,
    Tertiary,
    Quaternary,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sum {
    Add,
    Subtract,
    #[default]
    Multiply,
    Power,
    Smaller,
    Larger,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Combine {
    #[default]
    Add,
    Multiply,
    Screen,
}

/// A node, with the settings that are part of the program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// What is drawn. A graph has one.
    Surface,
    Number,
    Colour,
    /// A picture, by its tag's path.
    Texture {
        picture: String,
        repeat: bool,
    },
    /// A bump map.
    Normal {
        picture: String,
        repeat: bool,
    },
    /// A fine picture over a colour, mid grey changing nothing.
    Detail {
        picture: String,
    },
    Tint,
    Glow,
    Fresnel,
    Scroll,
    Distort,
    Pulse {
        wave: Wave,
    },
    Noise,
    Lines,
    Mask,
    Range,
    MixNormals,
    Reflection,
    Damage,
    TeamColour {
        which: ObjectColour,
    },
    /// A function of the object by name (`primary_ammunition`).
    Object {
        function: String,
    },
    Time,
    Sum {
        sum: Sum,
    },
    Combine {
        how: Combine,
    },
    Split,
}

const fn number(id: &'static str, label: &'static str, value: f32) -> Port {
    Port {
        id,
        label,
        ty: Type::Number,
        unwired: Unwired::Value(Value::Number(value)),
    }
}

const fn colour(id: &'static str, label: &'static str, value: [f32; 3]) -> Port {
    Port {
        id,
        label,
        ty: Type::Colour,
        unwired: Unwired::Value(Value::Colour(value)),
    }
}

const fn pair(id: &'static str, label: &'static str, value: [f32; 2]) -> Port {
    Port {
        id,
        label,
        ty: Type::Uv,
        unwired: Unwired::Value(Value::Uv(value)),
    }
}

const UV: Port = Port {
    id: "uv",
    label: "Where",
    ty: Type::Uv,
    unwired: Unwired::ModelUv,
};

const fn normal(id: &'static str, label: &'static str) -> Port {
    Port {
        id,
        label,
        ty: Type::Direction,
        unwired: Unwired::ModelNormal,
    }
}

const fn out(id: &'static str, label: &'static str, ty: Type) -> Out {
    Out { id, label, ty }
}

const VALUE: &[Out] = &[out("value", "Value", Type::Number)];
const COLOUR: &[Out] = &[out("colour", "Colour", Type::Colour)];
const PLACE: &[Out] = &[out("uv", "Where", Type::Uv)];
const NORMAL: &[Out] = &[out("normal", "Normal", Type::Direction)];

const BLACK: [f32; 3] = [0.0; 3];
const WHITE: [f32; 3] = [1.0; 3];

/// What a kind is called and does, and its inputs and outputs.
struct About {
    label: &'static str,
    about: &'static str,
    inputs: &'static [Port],
    outputs: &'static [Out],
}

const fn about(
    label: &'static str,
    about: &'static str,
    inputs: &'static [Port],
    outputs: &'static [Out],
) -> About {
    About {
        label,
        about,
        inputs,
        outputs,
    }
}

impl Kind {
    /// A new one of every kind but the surface, in the order a menu lists
    /// them.
    pub fn all() -> Vec<Self> {
        let none = String::new;
        vec![
            Self::Texture {
                picture: none(),
                repeat: true,
            },
            Self::Normal {
                picture: none(),
                repeat: true,
            },
            Self::Detail { picture: none() },
            Self::Colour,
            Self::Number,
            Self::Tint,
            Self::Glow,
            Self::Fresnel,
            Self::Reflection,
            Self::Scroll,
            Self::Distort,
            Self::Pulse {
                wave: Wave::default(),
            },
            Self::Noise,
            Self::Lines,
            Self::Mask,
            Self::Range,
            Self::MixNormals,
            Self::Damage,
            Self::TeamColour {
                which: ObjectColour::default(),
            },
            Self::Object { function: none() },
            Self::Time,
            Self::Sum {
                sum: Sum::default(),
            },
            Self::Combine {
                how: Combine::default(),
            },
            Self::Split,
        ]
    }

    pub fn label(&self) -> &'static str {
        self.describe().label
    }

    /// One line on what it is for.
    pub fn about(&self) -> &'static str {
        self.describe().about
    }

    pub fn inputs(&self) -> &'static [Port] {
        self.describe().inputs
    }

    pub fn outputs(&self) -> &'static [Out] {
        self.describe().outputs
    }

    pub fn input(&self, id: &str) -> Option<&'static Port> {
        self.inputs().iter().find(|p| p.id == id)
    }

    pub fn output(&self, id: &str) -> Option<&'static Out> {
        self.outputs().iter().find(|p| p.id == id)
    }

    /// The picture it draws from.
    pub fn picture(&self) -> Option<&str> {
        match self {
            Self::Texture { picture, .. }
            | Self::Normal { picture, .. }
            | Self::Detail { picture } => Some(picture),
            _ => None,
        }
    }

    fn describe(&self) -> About {
        match self {
            Self::Surface => about(
                "Surface",
                "What is drawn",
                const {
                    &[
                        colour("colour", "Colour", [0.5; 3]),
                        normal("normal", "Normal"),
                        colour("shine", "Shine", BLACK),
                        number("gloss", "Gloss", 0.5),
                        colour("reflection", "Reflection", BLACK),
                        colour("glow", "Glow", BLACK),
                        number("opacity", "Opacity", 1.0),
                    ]
                },
                &[],
            ),
            Self::Number => about(
                "Number",
                "One number",
                const { &[number("value", "Value", 1.0)] },
                VALUE,
            ),
            Self::Colour => about(
                "Colour",
                "One colour",
                const { &[colour("value", "Colour", WHITE)] },
                COLOUR,
            ),
            Self::Texture { .. } => about(
                "Texture",
                "A picture on the model",
                const { &[UV, pair("tiling", "Tiling", [1.0, 1.0])] },
                const {
                    &[
                        out("colour", "Colour", Type::Colour),
                        out("red", "Red", Type::Number),
                        out("green", "Green", Type::Number),
                        out("blue", "Blue", Type::Number),
                        out("alpha", "Alpha", Type::Number),
                    ]
                },
            ),
            Self::Normal { .. } => about(
                "Normal map",
                "Small bumps from a picture",
                const { &[UV, number("strength", "Strength", 1.0)] },
                NORMAL,
            ),
            Self::Detail { .. } => about(
                "Detail",
                "A fine repeating picture over a colour",
                const {
                    &[
                        colour("colour", "Colour", [0.5; 3]),
                        UV,
                        pair("tiling", "Tiling", [8.0, 8.0]),
                        number("amount", "Amount", 1.0),
                    ]
                },
                COLOUR,
            ),
            Self::Tint => about(
                "Tint",
                "One colour through another",
                const {
                    &[
                        colour("colour", "Colour", WHITE),
                        colour("tint", "Tint", WHITE),
                        number("amount", "Amount", 1.0),
                    ]
                },
                COLOUR,
            ),
            Self::Glow => about(
                "Glow",
                "A colour made brighter than the light on it",
                const {
                    &[
                        colour("colour", "Colour", WHITE),
                        number("brightness", "Brightness", 1.0),
                    ]
                },
                COLOUR,
            ),
            Self::Fresnel => about(
                "Fresnel",
                "More at the edge than facing you",
                const {
                    &[
                        normal("normal", "Normal"),
                        number("power", "Tightness", 3.0),
                        number("centre", "Facing you", 0.0),
                        number("edge", "At the edge", 1.0),
                    ]
                },
                VALUE,
            ),
            Self::Scroll => about(
                "Scroll",
                "Slides and repeats a picture",
                const {
                    &[
                        UV,
                        pair("speed", "Speed", [0.1, 0.0]),
                        pair("tiling", "Tiling", [1.0, 1.0]),
                    ]
                },
                PLACE,
            ),
            Self::Distort => about(
                "Distort",
                "Pushes a picture about",
                const {
                    &[
                        UV,
                        number("by", "By", 0.5),
                        pair("amount", "Amount", [0.05, 0.05]),
                    ]
                },
                PLACE,
            ),
            Self::Pulse { .. } => about(
                "Pulse",
                "Rises and falls with time",
                const {
                    &[
                        number("speed", "Times a second", 1.0),
                        number("low", "Low", 0.0),
                        number("high", "High", 1.0),
                        number("offset", "Start", 0.0),
                    ]
                },
                VALUE,
            ),
            Self::Noise => about(
                "Noise",
                "A cloudy pattern that can churn",
                const {
                    &[
                        UV,
                        pair("size", "Tiling", [8.0, 8.0]),
                        number("speed", "Churn", 0.0),
                    ]
                },
                VALUE,
            ),
            Self::Lines => about(
                "Lines",
                "Lines across the object that can climb it",
                const {
                    &[
                        number("spacing", "Spacing", 0.05),
                        number("speed", "Lines a second", 1.0),
                        number("width", "Width", 0.5),
                    ]
                },
                VALUE,
            ),
            Self::Mask => about(
                "Mask",
                "One colour over another, where the mask is white",
                const {
                    &[
                        colour("under", "Colour", BLACK),
                        colour("over", "Over it", WHITE),
                        number("mask", "Amount", 0.5),
                    ]
                },
                COLOUR,
            ),
            Self::Range => about(
                "Range",
                "Picks out part of a number's range",
                const {
                    &[
                        number("value", "Value", 0.5),
                        number("low", "From", 0.0),
                        number("high", "To", 1.0),
                    ]
                },
                VALUE,
            ),
            Self::MixNormals => about(
                "Mix normals",
                "Two sets of bumps together",
                const { &[normal("a", "First"), normal("b", "Second")] },
                NORMAL,
            ),
            Self::Reflection => about(
                "Reflection",
                "What is around the object",
                const {
                    &[
                        normal("normal", "Normal"),
                        colour("tint", "Tint", WHITE),
                        number("blur", "Blur", 0.0),
                    ]
                },
                COLOUR,
            ),
            Self::Damage => about(
                "Damage",
                "The object's health and shield",
                &[],
                const {
                    &[
                        out("damage", "Damage", Type::Number),
                        out("health", "Health", Type::Number),
                        out("shield_loss", "Shield lost", Type::Number),
                        out("shield", "Shield", Type::Number),
                    ]
                },
            ),
            Self::TeamColour { .. } => about(
                "Team colour",
                "One of the object's own colours",
                &[],
                COLOUR,
            ),
            Self::Object { .. } => about(
                "Object function",
                "A number the object gives, 0 to 1",
                &[],
                VALUE,
            ),
            Self::Time => about("Time", "Seconds", &[], VALUE),
            Self::Sum { .. } => about(
                "Sum",
                "Two numbers together",
                const { &[number("a", "First", 1.0), number("b", "Second", 1.0)] },
                VALUE,
            ),
            Self::Combine { .. } => about(
                "Combine",
                "Two colours together",
                const { &[colour("a", "First", WHITE), colour("b", "Second", BLACK)] },
                COLOUR,
            ),
            Self::Split => about(
                "Split",
                "A colour's numbers",
                const { &[colour("colour", "Colour", WHITE)] },
                const {
                    &[
                        out("red", "Red", Type::Number),
                        out("green", "Green", Type::Number),
                        out("blue", "Blue", Type::Number),
                        out("brightness", "Brightness", Type::Number),
                    ]
                },
            ),
        }
    }
}
