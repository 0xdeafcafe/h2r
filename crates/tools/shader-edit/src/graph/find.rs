//! Finding a node to add: by words, and by the wire it is for.

use serde::Serialize;

use super::kinds::{Kind, Type};

/// The wire a person dragged off a node and let go of over the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loose {
    /// From an output that gives this: the node has to take it.
    Gives(Type),
    /// From an input that takes this: the node has to give it.
    Takes(Type),
}

/// A kind that was found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Found {
    pub kind: Kind,
    pub label: &'static str,
    pub about: &'static str,
    /// The end the loose wire goes to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<&'static str>,
}

/// Other words people look for a kind by.
fn also(kind: &Kind) -> &'static str {
    match kind {
        Kind::Texture { .. } => "picture image bitmap sample map",
        Kind::Normal { .. } => "bump",
        Kind::Detail { .. } => "tile close",
        Kind::Colour => "color rgb",
        Kind::Number => "float constant value",
        Kind::Tint => "multiply colour color",
        Kind::Glow => "emissive bright light bloom",
        Kind::Fresnel => "rim edge view",
        Kind::Reflection => "cube environment mirror",
        Kind::Scroll => "pan slide offset tile uv",
        Kind::Distort => "warp refract bend uv",
        Kind::Pulse { .. } => "sine wave blink flash",
        Kind::Noise => "cloud random",
        Kind::Lines => "scanline hologram stripe",
        Kind::Mask => "lerp mix blend",
        Kind::Range => "clamp remap smoothstep threshold",
        Kind::MixNormals => "blend bump",
        Kind::Damage => "health shield hurt",
        Kind::TeamColour { .. } => "armour armor player color",
        Kind::Object { .. } => "ammunition heat charge",
        Kind::Time => "clock seconds",
        Kind::Sum { .. } => "add subtract multiply power minimum maximum maths",
        Kind::Combine { .. } => "add multiply screen blend",
        Kind::Split => "channel red green blue rgb",
        Kind::Surface => "",
    }
}

/// How well `word` fits, less being better.
fn fits(kind: &Kind, word: &str) -> Option<u32> {
    let starts = |text: &str| {
        text.to_lowercase()
            .split_whitespace()
            .any(|w| w.starts_with(word))
    };
    if kind.label().to_lowercase().starts_with(word) {
        Some(0)
    } else if starts(kind.label()) {
        Some(1)
    } else if starts(also(kind)) {
        Some(2)
    } else {
        starts(kind.about()).then_some(3)
    }
}

/// The end of `kind` a loose wire goes to: one of its very type before one
/// that turns it into another.
fn end(kind: &Kind, wire: Loose) -> Option<(u32, &'static str)> {
    let best = |ends: &mut dyn Iterator<Item = (bool, &'static str)>| {
        let mut taken = None;
        for (same, id) in ends {
            if same {
                return Some((0, id));
            }
            taken = taken.or(Some((1, id)));
        }
        taken
    };
    match wire {
        Loose::Gives(ty) => best(
            &mut kind
                .inputs()
                .iter()
                .filter(|p| p.ty.takes(ty))
                .map(|p| (p.ty == ty, p.id)),
        ),
        Loose::Takes(ty) => best(
            &mut kind
                .outputs()
                .iter()
                .filter(|p| ty.takes(p.ty))
                .map(|p| (p.ty == ty, p.id)),
        ),
    }
}

/// The kinds that every word of `words` fits and that the loose wire can go
/// to, best first. No words and no wire is every kind, as a menu lists
/// them.
pub fn find(words: &str, wire: Option<Loose>) -> Vec<Found> {
    let words = words.to_lowercase();
    let mut out: Vec<(u32, u32, Found)> = Vec::new();
    for kind in Kind::all() {
        let score: Option<u32> = words.split_whitespace().map(|w| fits(&kind, w)).sum();
        let Some(score) = score else { continue };
        let port = match wire {
            None => None,
            Some(w) => match end(&kind, w) {
                None => continue,
                found => found,
            },
        };
        out.push((
            score,
            port.map_or(0, |p| p.0),
            Found {
                label: kind.label(),
                about: kind.about(),
                port: port.map(|p| p.1),
                kind,
            },
        ));
    }
    out.sort_by_key(|f| (f.0, f.1));
    out.into_iter().map(|f| f.2).collect()
}
