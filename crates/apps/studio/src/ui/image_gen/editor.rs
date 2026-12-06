use crate::ui::controls;
use std::{collections::HashMap, path::Path, sync::Arc};

use crate::{
    app::{App, map_pack::Picture},
    imagegen::Slot,
    theme,
    ui::map_list::MapListUi,
    viewport::Gpu,
};
use bitmap_edit::LayerId;
use dear_imgui_rs::{MouseButton, TextureId, Ui};

#[derive(Default)]
pub(in crate::ui) struct Editor {
    textures: MapListUi,
    slot: Option<(u64, map::TagId, usize, u32, u32)>,
    pub(super) coverage: Vec<u8>,
    painted_pixels: usize,
    brush: f32,
    feather: f32,
    erase: bool,
    last: Option<[f32; 2]>,
    canvas: Option<(u64, Arc<Picture>)>,
    history: HashMap<u64, Arc<Picture>>,
    original: Option<(u64, Arc<Picture>)>,
    compare: bool,
    tiled: bool,
}

impl Editor {
    pub(super) fn has_mask(&self) -> bool {
        self.painted_pixels != 0
    }

    pub(super) fn canvas(&mut self, ui: &Ui, gpu: &mut Gpu<'_>, app: &App, slot: &Slot) {
        let (w, h) = (slot.width, slot.height);
        let key = (app.textures.generation, slot.tag, slot.image, w, h);
        if self.slot != Some(key) {
            self.textures.forget(gpu, "editor/");
            *self = Self {
                slot: Some(key),
                brush: 12.0,
                coverage: vec![0; w as usize * h as usize],
                ..Default::default()
            };
        }
        let Some(open) = app.textures.open.get(&slot.tag) else {
            return;
        };
        let Some(layer) = open.bitmap.layer(LayerId::new(slot.image as u32, 0, 0)) else {
            return;
        };
        let rev = open.bitmap.rev();
        if self.canvas.as_ref().is_none_or(|(r, _)| *r != rev) {
            let pic = sample(w, h, |x, y| {
                let mut p = layer.canvas.pixel(x, y);
                let mask = self.coverage[(y * w + x) as usize] as u32;
                for (c, tint) in p[..3].iter_mut().zip([230, 70, 40]) {
                    *c = ((*c as u32 * (510 - mask) + tint * mask) / 510) as u8;
                }
                p[3] = p[3].max((mask / 2) as u8);
                p
            });
            self.canvas = Some((rev, Arc::new(pic)));
        }
        if let Some((_, pic)) = &self.canvas
            && let Some(id) = self.textures.picture(gpu, "editor/canvas", pic)
        {
            let scale = display_scale(ui, w, h);
            let origin = ui.cursor_screen_pos();
            ui.image(id, [w as f32 * scale, h as f32 * scale]);
            if ui.is_item_hovered() && ui.is_mouse_down(MouseButton::Left) {
                let mouse = ui.io().mouse_pos();
                let point = [
                    (mouse[0] - origin[0]) / scale,
                    (mouse[1] - origin[1]) / scale,
                ];
                let changed = stroke(
                    &mut self.coverage,
                    w,
                    h,
                    self.last.unwrap_or(point),
                    point,
                    self.brush,
                    self.feather,
                    self.erase,
                );
                self.painted_pixels = self.painted_pixels.saturating_add_signed(changed);
                self.last = Some(point);
                self.canvas = None;
            } else {
                self.last = None;
            }
        }
        ui.slider_f32("Brush diameter (px)", &mut self.brush, 1.0, 256.0);
        ui.slider_f32("Feather", &mut self.feather, 0.0, 1.0);
        theme::checkbox(ui, &"Erase mask", &mut self.erase);
        ui.same_line();
        if controls::ghost(ui, "Clear mask", "Clear mask") {
            self.coverage.fill(0);
            self.painted_pixels = 0;
            self.canvas = None;
        }
    }

    pub(super) fn history(&mut self, ui: &Ui, gpu: &mut Gpu<'_>, app: &mut App, slot: &Slot) {
        let jobs = app.imagegen.jobs();
        self.history.retain(|id, _| {
            let keep = jobs.iter().any(|j| j.id == *id);
            if !keep {
                self.textures.forget(gpu, &format!("editor/job/{id}/"));
            }
            keep
        });
        let mut index = 0;
        for job in jobs.iter().filter(|j| j.spec.slot.as_ref() == Some(slot)) {
            let Some(out) = job.outcome() else { continue };
            if !self.history.contains_key(&job.id)
                && let Some(pic) = picture(&out.fitted)
            {
                self.history.insert(job.id, pic);
            }
            let Some(pic) = self.history.get(&job.id) else {
                continue;
            };
            if index == 0 {
                theme::section(ui, "History");
            }
            if index % 6 != 0 {
                ui.same_line();
            }
            if let Some(tex) = self
                .textures
                .picture(gpu, &format!("editor/job/{}/", job.id), pic)
            {
                ui.image(tex, [52., 52.]);
                ui.set_item_tooltip(format!("Image {} · {}", job.id, job.spec.prompt));
                if ui.is_item_clicked() {
                    app.image_panel.job = Some(job.id);
                    self.compare = false;
                }
            }
            index += 1;
        }
        let Some(id) = app.image_panel.job else {
            return;
        };
        let Some(pic) = self.history.get(&id) else {
            return;
        };
        theme::checkbox(ui, &"Show original (A/B)", &mut self.compare);
        ui.same_line();
        theme::checkbox(ui, &"Tile 3 × 3", &mut self.tiled);
        let Some(job) = app.imagegen.job(id) else {
            return;
        };
        let shown = if self.compare {
            if self.original.as_ref().is_none_or(|(j, _)| *j != id) {
                let pic = picture(&job.dir.join("input.png"));
                self.original = pic.map(|p| (id, p));
            }
            self.original.as_ref().map(|(_, p)| p)
        } else {
            Some(pic)
        };
        if let Some(pic) = shown
            && let Some(tex) = self.textures.picture(gpu, "editor/compare", pic)
        {
            preview(ui, tex, pic.width, pic.height, self.tiled);
        }
    }
}

/// A PNG file as a picture for the GPU, at most 512 pixels a side.
pub(in crate::ui) fn picture(path: &Path) -> Option<Arc<Picture>> {
    let (w, h, rgba) = bitmap_edit::decode_png(&std::fs::read(path).ok()?).ok()?;
    Some(Arc::new(sample(w, h, |x, y| {
        let at = ((y * w + x) * 4) as usize;
        rgba[at..at + 4].try_into().unwrap()
    })))
}

/// A `w` by `h` image read pixel by pixel as a picture at most 512 pixels
/// a side.
pub(in crate::ui) fn sample(w: u32, h: u32, mut read: impl FnMut(u32, u32) -> [u8; 4]) -> Picture {
    let scale = (512.0 / w.max(h) as f32).min(1.0);
    let width = (w as f32 * scale).round().max(1.) as u32;
    let height = (h as f32 * scale).round().max(1.) as u32;
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            rgba.extend(read(x * w / width, y * h / height));
        }
    }
    Picture {
        width,
        height,
        rgba,
    }
}

fn display_scale(ui: &Ui, w: u32, h: u32) -> f32 {
    (ui.content_region_avail()[0].max(1.) / w as f32).min(240. / h as f32)
}

fn preview(ui: &Ui, tex: TextureId, w: u32, h: u32, tiled: bool) {
    let n = if tiled { 3 } else { 1 };
    let scale = display_scale(ui, w, h);
    let at = ui.cursor_screen_pos();
    let size = [w as f32 * scale, h as f32 * scale];
    ui.dummy(size);
    let dl = ui.get_window_draw_list();
    let pos = |x, y| {
        [
            at[0] + size[0] * x as f32 / n as f32,
            at[1] + size[1] * y as f32 / n as f32,
        ]
    };
    for y in 0..n {
        for x in 0..n {
            dl.add_image(
                tex,
                pos(x, y),
                pos(x + 1, y + 1),
                [0., 0.],
                [1., 1.],
                theme::IMAGE,
            );
        }
    }
}

fn stroke(
    mask: &mut [u8],
    w: u32,
    h: u32,
    from: [f32; 2],
    to: [f32; 2],
    diameter: f32,
    feather: f32,
    erase: bool,
) -> isize {
    let mut changed = 0;
    let radius = diameter.max(1.) / 2.;
    let [dx, dy] = [to[0] - from[0], to[1] - from[1]];
    let len2 = dx * dx + dy * dy;
    let range = |axis: usize, limit: u32| {
        let lo = (from[axis].min(to[axis]) - radius).floor().max(0.) as u32;
        let hi = (from[axis].max(to[axis]) + radius).ceil() as u32;
        lo.min(limit)..hi.min(limit)
    };
    for y in range(1, h) {
        for x in range(0, w) {
            let px = x as f32 + 0.5 - from[0];
            let py = y as f32 + 0.5 - from[1];
            let t = if len2 > 0. {
                ((px * dx + py * dy) / len2).clamp(0., 1.)
            } else {
                0.
            };
            let distance = (px - t * dx).hypot(py - t * dy);
            if distance <= radius {
                let alpha = if feather > 0. {
                    ((radius - distance) / (radius * feather)).clamp(0., 1.)
                } else {
                    1.
                };
                let a = (alpha * 255.).round() as u8;
                let i = (y * w + x) as usize;
                let was = mask[i] != 0;
                mask[i] = if erase {
                    mask[i].min(255 - a)
                } else {
                    mask[i].max(a)
                };
                changed += (mask[i] != 0) as isize - was as isize;
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn feathered_mask_stroke_interpolates_and_erases() {
        let mut mask = vec![0; 9 * 7];
        stroke(&mut mask, 9, 7, [2.5, 3.5], [6.5, 3.5], 4., 1., false);
        assert_eq!(mask[3 * 9 + 4], 255);
        assert_eq!(mask[2 * 9 + 4], 128);
        assert_eq!(mask[4], 0);
        stroke(&mut mask, 9, 7, [4.5, 3.5], [4.5, 3.5], 1., 0., true);
        assert_eq!(mask[3 * 9 + 4], 0);
        assert_eq!(mask[3 * 9 + 5], 255);
    }
}
