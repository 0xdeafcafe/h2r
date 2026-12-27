//! Restart records for views owned by the UI. None of these records carries
//! ImGui input or focus. A scroll is applied only once its child has content.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use super::{
    Studio, library,
    outliner::tree,
    restart_scroll::{self, Scrolls},
    tags,
};
use crate::App;

const VERSION: u32 = 1;

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Record {
    version: u32,
    library: library::Restart,
    outline: [tree::Restart; 2],
    outline_details: bool,
    tags: tags::restart::Kept,
    scroll: BTreeMap<String, [f32; 2]>,
}

impl Studio {
    /// The World's view, even when Skybox or Cinematics temporarily borrows
    /// the viewport to show a different camera.
    pub fn world_camera_for_restart(&self, app: &App) -> scenario_edit::geometry::Camera {
        super::screens::cinematic::borrowed_world_camera(app)
            .or_else(|| super::screens::skybox::borrowed_world_camera(app))
            .unwrap_or(*app.session.camera())
    }

    /// The small view records supplied to the restart writer.
    pub fn restart_views(&self, app: &App) -> Value {
        serde_json::to_value(Record {
            version: VERSION,
            library: self.library.restart(),
            outline: self.outline.each_ref().map(tree::TreeState::restart),
            outline_details: self.outline_details,
            tags: self.tags.restart_snapshot(app),
            scroll: self.restart_scroll.snapshot(),
        })
        .expect("restart view records contain only JSON types")
    }

    /// Install the view records before they are drawn. Tag views wait for
    /// the named tag, and scrolls wait for the corresponding child.
    pub fn restore_restart_views(&mut self, app: &mut App, value: &Value) -> Result<(), String> {
        if value.is_null() {
            return Ok(());
        }
        let record: Record =
            serde_json::from_value(value.clone()).map_err(|why| why.to_string())?;
        if record.version != VERSION {
            return Err(format!("view version {} is unsupported", record.version));
        }
        self.library.restore_restart(record.library, app);
        self.outline = record.outline.map(tree::TreeState::from_restart);
        self.outline_details = record.outline_details;
        self.tags.restore_restart(record.tags);
        self.restart_scroll = Scrolls::restore(record.scroll);
        Ok(())
    }

    /// Discard work that might still move a view after the user acts.
    pub fn cancel_restart_views(&mut self) {
        self.restart_scroll.cancel();
        self.tags.cancel_restart_focus();
    }

    pub(super) fn restart_scroll_begin(&mut self, app: &App) {
        let page = app.front_page();
        let scope =
            serde_json::to_string(&(app.loaded_map(), app.page_key(page))).unwrap_or_default();
        let scroll = std::mem::take(&mut self.restart_scroll);
        restart_scroll::begin(scope, scroll);
    }

    pub(super) fn restart_scroll_end(&mut self, app: &mut App) {
        if let Some(mut scroll) = restart_scroll::end() {
            for id in scroll.take_dropped() {
                app.info(format!("Restart: scroll {id} no longer fits its pane."));
            }
            self.restart_scroll = scroll;
        }
    }
}
