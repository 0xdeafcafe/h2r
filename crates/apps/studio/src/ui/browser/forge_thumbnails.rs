//! The Forge palette's pictures in the browser: the same ones the level's
//! own palettes show (`app::object_pictures`), of what is drawn so far. A
//! piece with none yet shows its icon.
use dear_imgui_rs::Ui;
use serde_json::Value;

use super::kit::{card::Shown, tokens::size};
use super::map_list::MapListUi;
use crate::app::App;
use crate::viewport::Gpu;

const PREFIX: &str = "forge-thumbnail-";

#[derive(Default)]
pub(super) struct Thumbnails {
    /// The store the uploaded ones came from.
    turn: u32,
}

impl Thumbnails {
    pub(super) fn clear(&mut self, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        pictures.forget(gpu, PREFIX);
    }

    pub(super) fn shown(
        &mut self,
        ui: &Ui,
        app: &mut App,
        row: &Value,
        gpu: &mut Gpu<'_>,
        pictures: &mut MapListUi,
        preview: bool,
    ) -> Option<Shown> {
        let room = if preview { size::FORGE_PREVIEW } else { [size::CHIP; 2] };
        if !ui.is_rect_visible(room) {
            return None;
        }
        // A marker or a prefab is pictured by the object it stands for.
        let tag = row.get("preview").unwrap_or(row);
        let id = format!("{}:{}", tag["group"].as_str()?, tag["path"].as_str()?);
        let picture = app.object_picture(&id);
        let turn = app.object_thumbnails.turn();
        if std::mem::replace(&mut self.turn, turn) != turn {
            self.clear(gpu, pictures);
        }
        if app.object_thumbnails.waiting() {
            crate::perf::keep_drawing("Forge thumbnails");
        }
        let picture = picture?;
        Some((pictures.picture(gpu, &format!("{PREFIX}{id}"), &picture)?, [picture.width, picture.height]))
    }
}
