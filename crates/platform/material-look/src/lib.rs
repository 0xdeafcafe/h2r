//! Per-material look dials as data a content package's `material-look`
//! item sets (docs/engine/native-render/material-look.md): which shader
//! tags a look is for, and how much shinier, more reflective or more
//! glowing they draw under Lighting Evolved and Dynamic. Retail ignores it.
//!
//! A document is a list of looks. A look names shader tags by path globs
//! and gives dials; a dial left out is 1 (the shader as authored). The last
//! look whose glob takes a shader's path gives its dials
//! ([`MaterialLooks::dials_for`]), as a package's last item takes a map.
//!
//! | Dial | What it scales |
//! |---|---|
//! | `specular` | the final combiner's specular term (`E * F`), the highlight |
//! | `gloss` | that term's exponent: above 1 narrows the highlight |
//! | `reflection` | the colour fetched by the shader's cube reflection stages |
//! | `glow` | the shader's glow light (`glow.lights`), by the material's path |
//!
//! The loader (`game_render::material_look_package`) hands the renderer the
//! dials of each shader a map's models use.

use serde::{Deserialize, Serialize};

/// The first and only `material-look` format.
pub const FORMAT: u32 = 1;

/// The most any dial takes.
pub const MAX_DIAL: f32 = 4.0;

/// One material's dials: 1 for each is the shader as authored.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Dials {
    pub specular: f32,
    pub gloss: f32,
    pub reflection: f32,
    pub glow: f32,
}

impl Default for Dials {
    fn default() -> Self {
        Self { specular: 1.0, gloss: 1.0, reflection: 1.0, glow: 1.0 }
    }
}

impl Dials {
    /// Whether every dial is 1: the look changes nothing.
    pub fn is_neutral(&self) -> bool {
        *self == Self::default()
    }

    fn check(&self) -> Result<(), String> {
        for (name, v) in [("specular", self.specular), ("gloss", self.gloss), ("reflection", self.reflection), ("glow", self.glow)] {
            if !v.is_finite() || !(0.0..=MAX_DIAL).contains(&v) {
                return Err(format!("{name} {v} is outside 0 to {MAX_DIAL}"));
            }
        }
        if self.gloss <= 0.0 {
            return Err("gloss must be above 0".into());
        }
        Ok(())
    }
}

/// One look: the shaders it is for and its dials.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    /// Shader tag path globs (`*` any run, `?` one character; `/` and `\`
    /// are the same; case is ignored).
    pub shaders: Vec<String>,
    #[serde(default = "one")]
    pub specular: f32,
    #[serde(default = "one")]
    pub gloss: f32,
    #[serde(default = "one")]
    pub reflection: f32,
    #[serde(default = "one")]
    pub glow: f32,
}

fn one() -> f32 {
    1.0
}

impl Look {
    /// The look's dials.
    pub fn dials(&self) -> Dials {
        Dials { specular: self.specular, gloss: self.gloss, reflection: self.reflection, glow: self.glow }
    }
}

/// A `material-look` document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialLooks {
    /// [`FORMAT`].
    #[serde(default = "format")]
    pub format: u32,
    pub looks: Vec<Look>,
}

fn format() -> u32 {
    FORMAT
}

impl MaterialLooks {
    /// Reads and checks a document: every field known by name, the format
    /// 1, each look naming at least one glob and holding its dials in range.
    pub fn parse(text: &str) -> Result<Self, String> {
        let doc: Self = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
        if doc.format != FORMAT {
            return Err(format!("format {} is not {FORMAT}", doc.format));
        }
        for (i, look) in doc.looks.iter().enumerate() {
            if look.shaders.is_empty() || look.shaders.iter().any(|g| g.trim().is_empty()) {
                return Err(format!("look {}: name at least one shader glob", i + 1));
            }
            look.dials().check().map_err(|e| format!("look {}: {e}", i + 1))?;
        }
        Ok(doc)
    }

    /// The dials for the shader tag at `path`: the last look a glob of
    /// which takes it, or `None`.
    pub fn dials_for(&self, path: &str) -> Option<Dials> {
        self.looks.iter().rev().find(|l| l.shaders.iter().any(|g| glob_matches(g, path))).map(Look::dials)
    }
}

fn norm(c: char) -> char {
    if c == '/' { '\\' } else { c.to_ascii_lowercase() }
}

/// Whether `glob` takes `path`: `*` matches any run (empty too), `?` one
/// character, `/` and `\` alike, case ignored. The whole path must match.
pub fn glob_matches(glob: &str, path: &str) -> bool {
    let g: Vec<char> = glob.chars().map(norm).collect();
    let p: Vec<char> = path.chars().map(norm).collect();
    let (mut gi, mut pi) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while pi < p.len() {
        if gi < g.len() && g[gi] == '*' {
            star = Some((gi, pi));
            gi += 1;
        } else if gi < g.len() && (g[gi] == '?' || g[gi] == p[pi]) {
            gi += 1;
            pi += 1;
        } else if let Some((sg, sp)) = star {
            gi = sg + 1;
            pi = sp + 1;
            star = Some((sg, sp + 1));
        } else {
            return false;
        }
    }
    g[gi..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "looks:\n  - shaders: [\"*teleporter*\"]\n    specular: 1.5\n    reflection: 1.3\n  - shaders: ['objects\\multi\\teleporter\\shaders\\ring']\n    gloss: 2\n";

    #[test]
    fn a_document_reads_with_dials_left_out_at_one() {
        let d = MaterialLooks::parse(DOC).unwrap();
        assert_eq!(d.format, FORMAT);
        assert_eq!(d.looks[0].dials(), Dials { specular: 1.5, reflection: 1.3, ..Dials::default() });
        assert_eq!(d.looks[1].dials().gloss, 2.0);
        assert!(Dials::default().is_neutral());
    }

    #[test]
    fn a_bad_document_is_refused_by_name() {
        assert!(MaterialLooks::parse("looks: []\nextra: 1\n").is_err(), "unknown field");
        assert!(MaterialLooks::parse("format: 2\nlooks: []\n").is_err());
        assert!(MaterialLooks::parse("looks:\n  - shaders: []\n").is_err(), "no glob");
        assert!(MaterialLooks::parse("looks:\n  - shaders: ['a']\n    specular: 9\n").is_err(), "out of range");
        assert!(MaterialLooks::parse("looks:\n  - shaders: ['a']\n    gloss: 0\n").is_err());
        assert!(MaterialLooks::parse("looks:\n  - shaders: ['a']\n    shine: 2\n").is_err(), "unknown dial");
    }

    #[test]
    fn globs_take_whole_paths_ignoring_case_and_slash_direction() {
        assert!(glob_matches("*teleporter*", "objects\\multi\\Teleporter\\shaders\\ring"));
        assert!(glob_matches("objects/multi/*/shaders/ring", "Objects\\Multi\\teleporter\\shaders\\ring"));
        assert!(glob_matches("a?c", "abc"));
        assert!(!glob_matches("a?c", "ac"));
        assert!(!glob_matches("teleporter", "objects\\teleporter\\x"), "no implied stars");
        assert!(glob_matches("*", ""));
        assert!(!glob_matches("*ring", "ring_of_fire"));
    }

    #[test]
    fn the_last_look_that_takes_a_shader_gives_its_dials() {
        let d = MaterialLooks::parse(DOC).unwrap();
        let ring = d.dials_for("objects\\multi\\teleporter\\shaders\\ring").unwrap();
        assert_eq!(ring.gloss, 2.0);
        assert_eq!(ring.specular, 1.0, "the later look replaces the earlier whole");
        assert_eq!(d.dials_for("objects\\multi\\teleporter\\shaders\\pad").unwrap().specular, 1.5);
        assert_eq!(d.dials_for("scenarios\\shaders\\ground"), None);
    }
}
