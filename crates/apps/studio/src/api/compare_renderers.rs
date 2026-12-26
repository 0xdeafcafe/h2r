//! `view.compare_renderers` and its status: the level's picture from the
//! renderer alone against the game's (`play::level_view::compare`,
//! docs/apps/studio/level-view.md, "The same picture, checked").

use std::time::Instant;

use serde_json::Value;
use studio_proto::{code, method as m};

use super::{MethodDef, Provider, Reply, def, err};
use crate::App;
use crate::play::level_view::compare;

pub struct CompareRenderers;

const STATUS: &str = r#"{"id":"u64, counts this window's comparisons","state":"idle|waiting|comparing|done|failed","waits_for":"string|null","why":"string|null","result":"{size:[w,h],differing:u64,share:f64 of the pixels,max_channel:u8,mean:f64,first:[x,y]|null,within_bar:bool,diff:PNG path,game:{path,camera,tick},renderer:{path,camera,gaps:[string],edits},over_the_game:[markers|gizmo]}|null, the numbers as render.compare gives them; gaps: what the renderer alone does not draw; over_the_game: what only the game draws over the level"}"#;

impl Provider for CompareRenderers {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::VIEW_COMPARE_RENDERERS,
                "Compare the open level's picture from the renderer alone (level-view) with the game's: the same level, camera and size, pixel by pixel. The renderer draws from the game's camera until both pictures hold still. Needs the game at rest or paused on the open level. Answers at once: poll view.compare_renderers.status",
                "{}",
                STATUS,
                "null",
            ),
            def(
                m::VIEW_COMPARE_RENDERERS_STATUS,
                "The comparison under way or the last one: how many pixels differ and by how much, both pictures and their difference as PNG files, and what the renderer alone does not draw",
                "{}",
                STATUS,
                "null",
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, _params: &Value) -> Option<Reply> {
        match method {
            m::VIEW_COMPARE_RENDERERS => Some(
                compare::start(app, Instant::now())
                    .map(|()| app.pairing.level_view.compare.json())
                    .map_err(|why| err(code::REFUSED, why)),
            ),
            m::VIEW_COMPARE_RENDERERS_STATUS => Some(Ok(app.pairing.level_view.compare.json())),
            _ => None,
        }
    }
}
