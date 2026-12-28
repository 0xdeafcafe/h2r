//! Small Forge palette pictures, with object tags in Studio light.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use dear_imgui_rs::Ui;
use serde_json::{Value, json};
use studio_proto::method;

use super::kit::{card::Shown, tokens::size};
use super::map_list::MapListUi;
use crate::api::{Provider, blockout::Blockout, models::Models};
use crate::app::{App, map_cards, map_pack::Picture};
use crate::viewport::Gpu;

const PREFIX: &str = "forge-thumbnail-";
const PREVIEW_PREFIX: &str = "forge-thumbnail-preview-";
const THUMB_PIXELS: [u32; 2] = [64; 2];

#[derive(Default)]
pub(super) struct Thumbnails {
    models: Models,
    blockout: Blockout,
    context: (Option<PathBuf>, Option<String>, u64),
    pictures: HashMap<String, Option<Arc<Picture>>>,
    preview: Option<(String, Option<Arc<Picture>>)>,
    rendered_frame: Option<usize>,
}

fn render_request(row: &Value, map: Option<&str>, pixels: [u32; 2]) -> Option<(&'static str, Value)> {
    let tag = row.get("preview").unwrap_or(row);
    let path = tag["path"].as_str()?;
    if let Some(name) = path.strip_prefix("forge\\blockout\\") {
        return Some((
            method::BLOCKOUT_RENDER,
            json!({"name": name, "pixels": pixels}),
        ));
    }
    let group = tag["group"].as_str()?;
    Some((
        method::MODEL_RENDER,
        json!({"tag":format!("{group}:{path}"),"map":map?}),
    ))
}

impl Thumbnails {
    pub(super) fn clear(&mut self, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        self.models = Models::default();
        self.pictures.clear();
        self.preview = None;
        self.rendered_frame = None;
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
        let map = app.forge_variants.open.as_ref().map(|o| o.map.clone());
        let context = (
            app.source().map(|s| s.path().to_owned()),
            map,
            app.package_document.revision,
        );
        if self.context != context {
            self.clear(gpu, pictures);
            self.context = context;
        }
        let pixels = if preview { size::FORGE_PREVIEW.map(|v| v as u32) } else { THUMB_PIXELS };
        let (method, params) = render_request(row, self.context.1.as_deref(), pixels)?;
        let prefix = if preview { PREVIEW_PREFIX } else { PREFIX };
        let key = format!("{prefix}{method}{params}");
        let picture = if preview {
            if self.preview.as_ref().is_none_or(|(shown, _)| shown != &key) {
                pictures.forget(gpu, PREVIEW_PREFIX);
                self.preview = Some((key.clone(), self.render(app, method, params, pixels)));
            }
            self.preview.as_ref()?.1.as_ref()?
        } else {
            if !self.pictures.contains_key(&key) {
                if self.rendered_frame == Some(ui.frame_count()) {
                    crate::perf::keep_drawing("Forge thumbnails");
                    return None;
                }
                self.rendered_frame = Some(ui.frame_count());
                let picture = self.render(app, method, params, pixels);
                self.pictures.insert(key.clone(), picture);
            }
            self.pictures.get(&key)?.as_ref()?
        };
        Some((pictures.picture(gpu, &key, picture)?, [picture.width, picture.height]))
    }

    fn render(&mut self, app: &mut App, method: &str, mut params: Value, pixels: [u32; 2]) -> Option<Arc<Picture>> {
        if method == method::MODEL_RENDER {
            return self.models.thumbnail(app, &params, pixels).ok().map(Arc::new);
        }
        // The decoded pixels live in the cache. Reuse the blockout target.
        params["out"] = json!(
            studio_proto::output_dir()
                .join("forge-palette")
                .join(format!("preview-{}.png", std::process::id()))
        );
        self.blockout
            .call(app, method, &params)
            .and_then(Result::ok)
            .and_then(|r| std::fs::read(r["path"].as_str()?).ok())
            .and_then(|png| bitmap_edit::decode_png(&png).ok())
            .and_then(|(w, h, rgba)| map_cards::picture(w, h, rgba))
    }
}
