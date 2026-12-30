//! Where the asset's pages meet the parts that are built apart from them:
//! the model by AI (`app/asset_model_ai.rs`) and the tags of the vehicle
//! (`app/asset_compile.rs`). Each is asked for here and nowhere else.

use map::{FourCC, TagId};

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
    Running(AiWork),
    Done,
    Failed(String),
}

impl App {
    /// Why AI can't build the model of an asset.
    pub(crate) fn asset_ai_off(&self) -> Option<&'static str> {
        self.asset_model_ai.running().then_some("Stop the current model build or let it finish first")
    }

    /// Why an asset can't be put in the level.
    pub(crate) fn asset_compile_off(&self) -> Option<&'static str> {
        self.asset_compile_refusal()
    }

    pub(super) fn ai_start(&mut self, package: &str, name: &str) -> Result<(), String> {
        self.start_asset_model_in_window(&serde_json::json!({"asset":name, "package":package})).map(drop)
    }

    pub(super) fn ai_stop(&mut self) -> Result<(), String> {
        self.asset_model_stop()
    }

    pub(super) fn ai_says(&mut self) -> Ai {
        let state = self.asset_model_ai.json();
        let words = state["step"].as_str().unwrap_or_default().to_owned();
        match state["state"].as_str() {
            Some("running" | "stopping") => {
                let attempt = state["attempt"].as_u64().unwrap_or(0);
                let done = state["limit"].as_u64().filter(|n| *n > 0)
                    .map(|n| attempt.saturating_sub(1) as f32 / n as f32);
                Ai::Running(AiWork { words, done })
            }
            Some("done") => Ai::Done,
            Some("failed") => Ai::Failed(words),
            _ => Ai::Idle,
        }
    }

    /// Compiles and places the vehicle as one level edit. A new build keeps
    /// the first placement's transform, name and palette slot.
    pub(super) fn asset_compiled(&mut self, package: &str, name: &str, path: &str, at: Option<[f32; 3]>) -> Result<TagId, String> {
        self.sync_tags();
        let already_placed = self.tags.tags().iter()
            .find(|tag| tag.group.0 == *b"vehi" && tag.name.eq_ignore_ascii_case(path))
            .is_some_and(|tag| self.asset_placement(tag.id).is_some());
        let at = if already_placed {
            None
        } else {
            let kind = self.placing_block(FourCC(*b"vehi")).ok_or("This level has no vehicle palette")?;
            if let Some(why) = self.session.add_refusal(kind) {
                return Err(why.to_owned());
            }
            Some(at.or_else(|| self.session.ground_below(self.session.camera().target))
                .filter(|at| at.iter().all(|value| value.is_finite()))
                .ok_or("Point the level's camera at ground where the vehicle can stand")?)
        };
        let label = format!("Put {name} in the level");
        let since = self.step_clock_now();
        let trial = self.try_edits();
        let result = (|| {
            let (tag, _) = self.compile_vehicle(package, name).map_err(|why| why.to_string())?;
            if !self.expect_vehicle(tag, path)? {
                return Err("The level uses this vehicle's tag number already".to_owned());
            }
            if let Some((kind, index)) = self.asset_placement(tag) {
                self.session.select(Some((kind, index)));
            } else if let Some(at) = at {
                use super::super::interact::{Payload, Target};
                self.drop_apply(&Payload::Tag(format!("vehi:{path}")), &Target::Viewport { at })?;
            } else {
                return Err("The previous vehicle's placement could not be found".into());
            }
            Ok(tag)
        })();
        match result {
            Ok(tag) => {
                self.keep_together(since, label);
                Ok(tag)
            }
            Err(why) => {
                self.take_back_edits(trial)?;
                Err(why)
            }
        }
    }

    fn asset_placement(&self, tag: TagId) -> Option<(scenario_edit::BlockKind, usize)> {
        let level = self.session.scenario()?;
        let kind = self.placing_block(FourCC(*b"vehi"))?;
        (0..level.block(kind).len()).find(|&index| {
            level.placed_tags(kind, index).iter().any(|t| t.id == tag)
        }).map(|index| (kind, index))
    }

    /// Where the vehicle that document `id` makes goes: in its package's own
    /// folder.
    pub(super) fn asset_tag_path(&self, id: u64) -> Result<String, String> {
        let open = self.asset_docs.get(id)?;
        self.own_path_shown(Some(&open.package), &open.asset().tag_path())
    }

    pub(crate) fn asset_placed_tag(&self, id: u64) -> Option<TagId> {
        let path = self.asset_tag_path(id).ok()?;
        let tag = self.tags.tags().iter().find(|t| t.group.0 == *b"vehi" && t.name.eq_ignore_ascii_case(&path))?;
        self.asset_placement(tag.id).map(|_| tag.id)
    }
}
