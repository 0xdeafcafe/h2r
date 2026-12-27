//! Which light the renderer draws a level in, and the live sun's call
//! (docs/apps/studio/game-view.md, "Lighting" and "Sun").

use serde_json::{Value, json};

/// The lighting the game runs under (`graphics.lighting`, `H2_LIGHTING`;
/// docs/engine/native-render/post/graphics-options.md, row "Lighting").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lighting {
    Retail,
    Dynamic,
}

impl Lighting {
    pub const ALL: [Lighting; 2] = [Lighting::Retail, Lighting::Dynamic];

    /// The name `graphics.lighting` and `H2_LIGHTING` take.
    pub fn name(self) -> &'static str {
        match self {
            Self::Retail => "retail",
            Self::Dynamic => "dynamic",
        }
    }

    /// What a person reads: the live light is Evolve wherever it is offered.
    pub fn label(self) -> &'static str {
        match self {
            Self::Retail => "Retail",
            Self::Dynamic => "Evolve",
        }
    }

    /// The menu's one line for the choice.
    pub fn blurb(self) -> &'static str {
        match self {
            Self::Retail => "the game's own lights; changes live",
            Self::Dynamic => "the live sun over split lightmaps; changes live",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        // The label, and the removed Evolved value's names.
        if ["evolve", "evolved", "vibey"].iter().any(|n| text.eq_ignore_ascii_case(n)) {
            return Some(Self::Dynamic);
        }
        Self::ALL.into_iter().find(|l| l.name().eq_ignore_ascii_case(text))
    }
}

impl Lighting {
    /// The lighting a game starts under with nothing chosen: what the game
    /// itself reads (`native_render::lighting::lighting`, the Lighting row's
    /// default, Retail). Read from the game's own code, not typed here.
    pub fn game_default() -> Self {
        match native_render::lighting::lighting() {
            Ok(native_render::Lighting::Dynamic) => Self::Dynamic,
            _ => Self::Retail,
        }
    }
}

/// The `settings.set` params that put `choice` on the running game: every
/// lighting, Dynamic too, is the Lighting row's value.
pub fn lighting_params(choice: Lighting) -> Value {
    json!({"key": "graphics.lighting", "value": choice.name()})
}

/// The `render.sun` params of the Sun strip
/// (docs/extensions/agent/agent-api-render-passes.md, "The live sun"): each
/// given value, in degrees for yaw and pitch, and `reset` (the tag's sun
/// first). A missing one is left out, so the game keeps its own.
pub fn sun_params(yaw: Option<f32>, pitch: Option<f32>, scale: Option<f32>, reset: bool) -> Value {
    let mut p = serde_json::Map::new();
    if reset {
        p.insert("reset".into(), json!(true));
    }
    for (key, v) in [("yaw", yaw), ("pitch", pitch), ("scale", scale)] {
        if let Some(v) = v {
            p.insert(key.into(), json!(v));
        }
    }
    Value::Object(p)
}
