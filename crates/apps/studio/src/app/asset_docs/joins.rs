//! Where the asset's pages meet the parts that are built apart from them:
//! the model by AI (`app/asset_model_ai.rs`) and the tags of the vehicle
//! (`app/asset_compile.rs`). Each is asked for here and nowhere else.
//!
//! Neither is in this build yet, and each page's button says so. To join
//! one, put its call in place of the refusal:
//!
//! ```text
//! off            None once it is there
//! ai_start       self.asset_save(id)?; self.asset_model_build(&name).map(drop)
//! ai_stop        self.asset_model_stop()
//! ai_says        self.asset_model_state(): state, step, attempt, limit
//! compile        self.compile_asset(&package, &name), and then the tag
//! ```

use map::TagId;

use super::super::App;

/// What the model builder is doing: its step in words, and how far it is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AiWork {
    pub words: String,
    pub done: Option<f32>,
}

/// How a build of the model ended, or that it goes on.
pub(super) enum Ai {
    Idle,
    #[allow(dead_code)] // Answered once the builder is joined.
    Running(AiWork),
    #[allow(dead_code)]
    Done,
    #[allow(dead_code)]
    Failed(String),
}

const NO_AI: &str = "The AI model builder is not in this build of ick yet. Import a model or build one here";
const NO_COMPILE: &str = "Turning an asset into the game's tags is not in this build of ick yet. Everything here is saved until it is";

impl App {
    /// Why AI can't build the model of an asset.
    pub(crate) fn asset_ai_off(&self) -> Option<&'static str> {
        Some(NO_AI)
    }

    /// Why an asset can't be put in the level.
    pub(crate) fn asset_compile_off(&self) -> Option<&'static str> {
        Some(NO_COMPILE)
    }

    pub(super) fn ai_start(&mut self, _package: &str, _name: &str) -> Result<(), String> {
        Err(NO_AI.into())
    }

    pub(super) fn ai_stop(&mut self) -> Result<(), String> {
        Err("No model is being built".into())
    }

    pub(super) fn ai_says(&mut self) -> Ai {
        Ai::Idle
    }

    /// Puts the asset's tags in the open level's draft. Its own tag.
    pub(super) fn asset_compiled(&mut self, _package: &str, _name: &str) -> Result<TagId, String> {
        Err(NO_COMPILE.into())
    }
}
