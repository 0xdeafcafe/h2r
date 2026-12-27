//! The palette uses the same small offscreen renders as the Studio socket.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use dear_imgui_rs::Ui;
use serde_json::{Value, json};
use studio_proto::method;

use super::map_list::MapListUi;
use crate::api::{Provider, blockout::Blockout, models::Models};
use crate::app::{App, map_cards, map_pack::Picture};
use crate::viewport::Gpu;

pub(super) const THUMB: f32 = 24.0;
const PREFIX: &str = "forge-thumbnail-";

#[derive(Default)]
pub(super) struct Thumbnails {
    models: Models,
    blockout: Blockout,
    context: (Option<PathBuf>, Option<String>, u64),
    pictures: HashMap<String, Option<Arc<Picture>>>,
    rendered_frame: Option<usize>,
}

fn render_request(row: &Value, map: Option<&str>) -> Option<(&'static str, Value)> {
    let tag = row.get("preview").unwrap_or(row);
    let path = tag["path"].as_str()?;
    if let Some(name) = path.strip_prefix("forge\\blockout\\") {
        return Some((
            method::BLOCKOUT_RENDER,
            json!({"name": name, "pixels": [64,64]}),
        ));
    }
    let group = tag["group"].as_str()?;
    Some((
        method::MODEL_RENDER,
        // One a frame, drawn while the palette is scrolled: the quick one.
        json!({"tag":format!("{group}:{path}"),"map":map?,"size":[64,64],"plain":true}),
    ))
}

impl Thumbnails {
    pub(super) fn texture(
        &mut self,
        ui: &Ui,
        app: &mut App,
        row: &Value,
        gpu: &mut Gpu<'_>,
        pictures: &mut MapListUi,
    ) -> Option<dear_imgui_rs::TextureId> {
        if !ui.is_rect_visible([THUMB; 2]) {
            return None;
        }
        let map = app.forge_variants.open.as_ref().map(|o| o.map.clone());
        let context = (
            app.source().map(|s| s.path().to_owned()),
            map,
            app.package_document.revision,
        );
        if self.context != context {
            self.context = context;
            self.pictures.clear();
            pictures.forget(gpu, PREFIX);
            self.models = Models::default();
        }
        let (method, mut params) = render_request(row, self.context.1.as_deref())?;
        let key = format!("{PREFIX}{method}{params}");
        if !self.pictures.contains_key(&key) && self.rendered_frame != Some(ui.frame_count()) {
            self.rendered_frame = Some(ui.frame_count());
            // The decoded pixels live in the cache. Reuse one render target on disk.
            params["out"] = json!(
                studio_proto::output_dir()
                    .join("forge-palette")
                    .join(format!("preview-{}.png", std::process::id()))
            );
            let provider: &mut dyn Provider = if method == method::BLOCKOUT_RENDER {
                &mut self.blockout
            } else {
                &mut self.models
            };
            let picture = provider
                .call(app, method, &params)
                .and_then(Result::ok)
                .and_then(|r| std::fs::read(r["path"].as_str()?).ok())
                .and_then(|png| bitmap_edit::decode_png(&png).ok())
                .and_then(|(w, h, rgba)| map_cards::picture(w, h, rgba));
            self.pictures.insert(key.clone(), picture);
        }
        pictures.picture(gpu, &key, self.pictures.get(&key)?.as_ref()?)
    }
}
