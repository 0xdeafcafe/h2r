//! A compiled shader of our own, as plain data
//! (docs/formats/shader-program/shader-program.md). `shader-edit` writes
//! a [`Cooked`] from its nodes, and a renderer draws one without knowing
//! of them. No GPU, files or clock.

mod object;

use serde::{Deserialize, Serialize};

pub use object::ObjectBlock;

/// The version of the saved form.
pub const FORMAT: u32 = 1;
/// Most values in a shader: the length of `GraphMaterial.values`.
pub const MAX_VALUES: usize = 128;
/// Most pictures a shader draws from.
pub const MAX_TEXTURES: usize = 8;
/// Most object functions a shader reads.
pub const MAX_FUNCTIONS: usize = 8;

/// The binding in group 1 of the picture at `index` of
/// [`Program::pictures`].
pub const fn texture_binding(index: usize) -> u32 {
    1 + index as u32
}

/// The binding in group 1 of that picture's sampler.
pub const fn sampler_binding(index: usize) -> u32 {
    1 + (MAX_TEXTURES + index) as u32
}

/// How the surface goes over what is behind it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cover {
    /// Hides it. Opacity is not read.
    #[default]
    Solid,
    /// Hides it, with holes where opacity is under a half.
    CutOut,
    /// Lets it through by opacity.
    Blend,
    /// Adds light to it.
    Add,
}

impl Cover {
    /// Whether the surface writes depth and draws with the solid ones.
    pub fn is_solid(self) -> bool {
        matches!(self, Self::Solid | Self::CutOut)
    }
}

/// What of the pipeline a shader chooses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub cover: Cover,
    /// Draws the backs of triangles too.
    pub two_sided: bool,
}

/// A picture a program draws from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    /// The bitmap tag's path.
    pub path: String,
    /// Whether it repeats past its edges.
    pub repeat: bool,
}

/// A shader's program and what it draws from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Program {
    pub look: Look,
    /// Everything but the host ([`Program::module`]).
    pub wgsl: String,
    /// In the order of their bindings.
    pub pictures: Vec<Picture>,
    /// The object functions [`ObjectBlock::functions`] holds, in order.
    pub functions: Vec<String>,
}

impl Program {
    /// The whole module under `host`, which declares bind group 0 and
    /// `graph_clip`, `graph_depth` and `graph_fog`.
    pub fn module(&self, host: &str) -> String {
        format!("{host}\n{}", self.wgsl)
    }
}

/// A shader as a renderer takes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cooked {
    pub format: u32,
    pub name: String,
    pub program: Program,
    /// What `GraphMaterial.values` holds, at most [`MAX_VALUES`].
    pub values: Vec<[f32; 4]>,
    /// Whether `fs_glow` draws anything.
    pub glows: bool,
}

impl Cooked {
    /// Why a renderer cannot take it, in a sentence. The WGSL is not read.
    pub fn problem(&self) -> Option<String> {
        let over = |has: usize, most: usize, what: &str| {
            (has > most)
                .then(|| format!("this shader has {has} {what}, and a shader has at most {most}"))
        };
        if self.format != FORMAT {
            return Some(format!(
                "this shader is saved in form {}, and this build reads form {FORMAT}",
                self.format
            ));
        }
        over(self.values.len(), MAX_VALUES, "values")
            .or_else(|| over(self.program.pictures.len(), MAX_TEXTURES, "pictures"))
            .or_else(|| {
                over(
                    self.program.functions.len(),
                    MAX_FUNCTIONS,
                    "object functions",
                )
            })
    }

    /// `GraphMaterial` as the buffer holds it: always the same size, zeros
    /// after the last value.
    pub fn material_bytes(&self) -> Vec<u8> {
        material_bytes(&self.values)
    }
}

/// `GraphMaterial` from its values.
pub fn material_bytes(values: &[[f32; 4]]) -> Vec<u8> {
    let mut out: Vec<u8> = values
        .iter()
        .take(MAX_VALUES)
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    out.resize(MAX_VALUES * 16, 0);
    out
}
