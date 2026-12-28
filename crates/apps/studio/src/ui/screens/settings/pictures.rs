//! A local preview of a small colour crop. The source is the disc picture
//! worker's, never the editable canvas or a file in the person's package.

use std::sync::Arc;

use crate::app::map_pack::Picture;
use crate::app::object_pictures::Stands;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::compare::{Compare, Sight, Way};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::kit::words;
use crate::ui::shell::Cx;
use crate::ui::screens::settings::{Part, Sections};
use crate::upscale::controls;
use crate::App;
use map::TagId;
use tags::repo::TagKey;

const BEFORE: &str = "settings-sample-before";
const AFTER: &str = "settings-sample-after";

#[derive(Default)]
pub(super) struct Sample {
    sight: Sight,
    crop: Option<Crop>,
    chosen: Option<Choice>,
}

struct Choice {
    world: u64,
    map: String,
    current: Option<String>,
    tag: TagId,
    key: TagKey,
}

struct Crop {
    source: Arc<Picture>,
    scale: u32,
    pair: [Arc<Picture>; 2],
}

impl Crop {
    fn new(source: Arc<Picture>, scale: u32) -> Option<Self> {
        let width = source.width.min(160);
        let height = source.height.min(64);
        let x = (source.width - width) / 2;
        let y = (source.height - height) / 2;
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for row in y..y + height {
            let at = ((row * source.width + x) * 4) as usize;
            rgba.extend_from_slice(source.rgba.get(at..at + 4 * width as usize)?);
        }
        let larger = texture_upscale::sharpen_sample(width, height, &rgba, scale).ok()?;
        let original = Picture { width, height, rgba };
        let after = Picture { width: width * scale, height: height * scale, rgba: larger };
        Some(Self { source, scale, pair: [Arc::new(original), Arc::new(after)] })
    }
}

/// Prefer the picture in the editor. Without an open picture, use a colour
/// texture of an object in the current level.
fn pick(app: &App, map: &str) -> Option<Choice> {
    let tags = app.shown_tags();
    let current = app.pixels.tag.clone();
    let picked = current.as_deref().and_then(|s| crate::app::tag_api::find_tag(tags, s)).and_then(|id| tags.tag(id));
    let tag = picked.filter(|t| t.group.0 == *b"bitm").or_else(|| {
        tags.tags().iter().find(|t| {
            t.group.0 == *b"bitm" && t.name.contains("\\bitmaps\\") &&
                !["bump", "normal", "mask", "detail", "lightmap", "noise"].iter().any(|bad| t.name.contains(*bad))
        })
    })?;
    Some(Choice {
        world: app.picture_world(),
        map: map.to_owned(),
        current,
        tag: tag.id,
        key: TagKey::new(tag.group, tag.name.clone()),
    })
}

impl Sample {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, sections: &mut Sections) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let width = ui.content_region_avail()[0];
        let left = size::form_label_w() + size::FORM_W + 2.0 * space::edge();
        let beside = width - left >= 240.0;
        let form_w = width.min(left);
        sections.mark(ui, Part::Larger);
        controls::choices(ui, cx.app, form_w);
        sections.mark(ui, Part::Cost);
        controls::estimate(ui, cx.app, form_w);
        let bottom = ui.cursor_screen_pos()[1];
        let right = if beside { left } else { space::edge() };
        let w = (width - right - space::edge()).clamp(1.0, 600.0);
        ui.set_cursor_screen_pos([x + right, if beside { y } else { bottom }]);
        ui.group(|| self.show(cx, w));
        let foot = bottom.max(ui.item_rect_max()[1]) + space::icon();
        end_at(ui, [x, foot]);
        controls::progress(ui, cx.app, form_w);
    }

    fn show(&mut self, cx: &mut Cx<'_, '_>, width: f32) {
        let ui = cx.ui;
        let map = cx.app.shown_map_name().unwrap_or_default();
        if self.chosen.as_ref().is_none_or(|old| {
            old.world != cx.app.picture_world() || old.map != map || old.current != cx.app.pixels.tag
        }) {
            self.chosen = pick(cx.app, map);
            self.crop = None;
            self.sight = Sight::default();
        }
        let Some(chosen) = &self.chosen else {
            words::paragraph(ui, "Open a picture from a level to compare sizes and see the queue.", t::DIM, width);
            return;
        };
        let busy = cx.app.upscale.job().busy;
        let caption = if busy { "Show queue" } else { "Compare sizes" };
        let compare = Button::new("settings-upscale", caption, "Open this picture and its queue in Upscale").tone(Tone::Link);
        let name = chosen.key.path.rsplit(['/', '\\']).next().unwrap_or_default();
        let [x, y] = ui.cursor_screen_pos();
        let room = width - compare.natural(ui);
        words::paragraph(ui, name, t::TEXT, (room - space::word()).max(1.0));
        ui.set_cursor_screen_pos([x + room.max(0.0), y]);
        if compare.show(ui) {
            let frame = if chosen.current.as_deref().and_then(|s| s.strip_prefix("bitm:")) == Some(chosen.key.path.as_str()) {
                cx.app.pixels.at.image
            } else {
                0
            };
            if let Err(why) = cx.app.open_upscale_picture(chosen.tag, frame) {
                cx.app.error(why);
            }
        }
        let scale = cx.app.upscale.settings.scale;
        let source = match cx.app.tag_picture(&chosen.key, true, |_| vec![chosen.map.clone()]) {
            Stands::Ready(pic) | Stands::Coming(Some(pic)) => pic,
            Stands::Coming(None) => {
                words::paragraph(ui, "Reading the sample from the disc…", t::DIM, width);
                crate::perf::keep_drawing("larger-pictures");
                return;
            }
            Stands::Never => {
                words::paragraph(ui, "No preview for this picture. Open another picture from the disc.", t::DIM, width);
                return;
            }
        };
        if self.crop.as_ref().is_none_or(|c| c.scale != scale || !Arc::ptr_eq(&source, &c.source)) {
            self.crop = Crop::new(source, scale);
        }
        let Some(crop) = &self.crop else {
            words::paragraph(ui, "This picture has no colour sample.", t::DIM, width);
            return;
        };
        let size = [crop.pair[1].width, crop.pair[1].height];
        let pictures = [BEFORE, AFTER].into_iter().zip(&crop.pair);
        let mut images = [None; 2];
        for (i, (key, picture)) in pictures.enumerate() {
            images[i] = cx.studio.map_list.picture(cx.gpu, key, picture).map(|id| (id, size));
        }
        let label = format!("{scale}× Sharpen");
        let preview = Compare {
            id: "settings-sample",
            tip: Tip::new("Sharpen sample", "Drag the divider or use Left and Right. This colour crop stays on your computer"),
            names: ["Original", &label],
            pictures: images,
            missing: ["Could not show the original", "Could not show the larger copy"],
            pixels: false,
            ghosts: &[],
            way: Way::Line,
        };
        preview.show(ui, [width, (width * 0.4).clamp(80.0, 224.0)], &mut self.sight);
        if cx.app.upscale.settings.network {
            words::paragraph(ui, "This sample uses Sharpen. Compare the model result after the build.", t::DIM, width);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_uses_a_bounded_centre_crop_and_the_proposed_scale() {
        let mut source = Picture { width: 256, height: 128, rgba: vec![255; 256 * 128 * 4] };
        let start = 4 * (32 * 256 + 48);
        source.rgba[start..start + 4].copy_from_slice(&[80, 90, 100, 255]);
        let source = Arc::new(source);
        for scale in [2, 4] {
            let crop = Crop::new(source.clone(), scale).unwrap();
            let [a, b] = &crop.pair;
            assert_eq!(a.rgba[..4], [80, 90, 100, 255]);
            assert_eq!([a.width, a.height], [160, 64]);
            assert_eq!([b.width, b.height], [160 * scale, 64 * scale]);
        }
    }
}
