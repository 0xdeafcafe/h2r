//! Local pack comparison. The editable document is never a preview source.
mod queue;

use std::collections::HashMap;
use std::sync::Arc;

use super::see::{See, square};
use crate::app::map_pack::Picture;
use crate::ui::kit::button::{self, Tool};
use crate::ui::kit::compare::sizes::Sizes;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::label;
use crate::ui::kit::{bar, feedback, tabs};
use crate::ui::screens::parts::texels;
use crate::ui::shell::Cx;

const WHERE: [(&str, &str); 2] = [
    ("Flat", "Inspect the picture from the disc without paint"),
    ("Model", "Compare the sizes on the same object. Pick it in Preview"),
];
const HOW: [(&str, &str); 2] = [
    ("One size", "Look at just one size"),
    ("Compare", "Drag either divider to reveal more of a size"),
];
const CHANNELS: [(&str, &str); 2] = [
    ("RGB", "Show the colour channels"),
    ("Alpha", "Show the fourth channel in greyscale"),
];
const LEAVE_OUT: &str = "Leave out";
const ZOOM_W: f32 = size::DIALOG_BUTTON[0];
const KEY: &str = "picture-upscale-";
const BUSY: &str = "Stop the job before changing the list";

#[derive(Default)]
pub(super) struct Page {
    view: Sizes,
    see: See,
    model: Option<bool>,
    shown: Option<(Arc<Picture>, See)>,
    tiles: HashMap<String, Arc<Picture>>,
    queue: queue::Queue,
}

impl Page {
    pub(super) fn leave(&mut self, cx: &mut Cx<'_, '_>) {
        if self.model.is_some() {
            cx.studio.map_list.forget(cx.gpu, KEY);
            *self = Self::default();
        }
    }

    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>, model: bool, line: f32) {
        let ui = cx.ui;
        if !cx.app.upscale.desktop() {
            return;
        }
        if let Some(n) = tabs::switch(ui, "upscale-on", &WHERE, usize::from(model)) {
            cx.app.upscale_view(Some(n == 1), line);
        }
        bar::gap(ui);
        let compare = self.view.single.is_none();
        if let Some(n) = tabs::switch(ui, "upscale-mode", &HOW, usize::from(compare)) {
            self.view.single = (n == 0).then_some(0);
        }
        bar::next(ui);
        let labels = ["Original", "2×", "4×"];
        let tip = Tip::new("Size", "Show the disc picture or one size from the pack");
        let every = self.view.single.is_none().then_some("Compare shows every size. Press One size first");
        let shown = self.view.single.map_or("All", |index| labels[index]);
        Combo::new("upscale-size", tip, shown, size::UPSCALE_SIZE).bar().off(every).list(ui, || {
            for (i, label) in labels.into_iter().enumerate() {
                if MenuRow::new(&format!("upscale-size-{i}"), label)
                    .does("Show this size alone").radio(self.view.single == Some(i)).show(ui)
                {
                    self.view.single = Some(i);
                }
            }
        });
        bar::gap(ui);
        let zoom = format!("{:.0}%", self.view.scale * 100.0);
        let tip = Tip::new("Zoom", "Current magnification of the original picture");
        Combo::new("upscale-zoom", tip, &zoom, ZOOM_W).bar().list(ui, || {
            if MenuRow::from_label(&label("Zoom out", "upscale-minus")).icon(Icon::Remove)
                .does("See more of the picture").key(Bound::Focused("−")).show(ui)
            {
                self.view.sight.step(false);
            }
            if MenuRow::from_label(&label("Zoom in", "upscale-plus")).icon(Icon::Add)
                .does("See the detail more closely").key(Bound::Focused("+")).show(ui)
            {
                self.view.sight.step(true);
            }
        });
        bar::next(ui);
        if Tool::new("upscale-fit", Icon::Fit, "Fit", "Show the whole picture")
            .key(Bound::Focused("0")).show(ui)
        {
            self.view.sight.fit();
        }
        bar::next(ui);
        if Tool::new("upscale-loupe", Icon::Search, "Loupe", "Magnify the same spot at each size")
            .switch(self.view.loupe).show(ui)
        {
            self.view.loupe ^= true;
        }
    }

    pub(super) fn choices_width(cx: &Cx<'_, '_>, model: bool) -> f32 {
        if !cx.app.upscale.desktop() { return 0.0; }
        let ui = cx.ui;
        let check = (size::CHECK + space::tab() + ui.calc_text_size(LEAVE_OUT)[0]).ceil();
        let channels = if model { 0.0 } else { bar::gap_width() + tabs::switch_width(ui, &CHANNELS) + bar::next_width() + size::TOOL };
        check + channels
    }

    pub(super) fn choices(&mut self, cx: &mut Cx<'_, '_>, model: bool) {
        if !cx.app.upscale.desktop() { return; }
        let ui = cx.ui;
        if let Some(path) = cx.app.pixels.tag.as_deref().and_then(|s| s.strip_prefix("bitm:")) {
            let mut out = cx.app.upscale.excluded(path);
            let tip = Tip::new(LEAVE_OUT, "Keep all frames at their original size in every level");
            let off = cx.app.upscale.running().then_some(BUSY);
            if bar::centred(ui, size::button(), || button::check(ui, "upscale-skip", &tip, &mut out, false, off))
                && cx.app.upscale.exclude(path, out).is_err()
            {
                cx.app.error("Could not save this choice. Check the data folder");
            }
        }
        if !model {
            bar::gap(ui);
            let channels = [See::Colour, See::Fourth];
            let selected = channels.iter().position(|&s| s == self.see).unwrap_or(channels.len());
            if let Some(n) = tabs::switch(ui, "upscale-channel", &CHANNELS, selected) {
                self.see = channels[n];
            }
            bar::next(ui);
            let alpha = cx.app.pixels.alpha();
            let tip = format!("Show the same channel at every size. Current: {}", self.see.words(alpha));
            let open = Tool::new("upscale-see", Icon::Down, "Other channels", &tip).show(ui);
            button::fly_out(ui, "upscale-see", open, || {
                for one in See::ALL.into_iter().filter(|s| *s != See::Over) {
                    if MenuRow::new(&format!("upscale-{one:?}"), one.words(alpha))
                        .does(one.does(alpha)).radio(one == self.see).show(ui)
                    {
                        self.see = one;
                    }
                }
            });
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, area: Area, model: bool, line: f32) {
        let room = area.size();
        let ui = cx.ui;
        if self.model.is_none() {
            self.see = super::tools::first_see(cx.app);
        }
        if self.model != Some(model) {
            self.view.sight.fit();
            self.shown = None;
            self.model = Some(model);
        }
        if let Some(zoom) = cx.app.upscale_zoom(None) {
            self.view.reset(zoom);
            self.queue = queue::Queue::default();
        }
        if model && cx.app.upscale.desktop()
            && let Some(tag) = cx.app.pixels.tag.clone()
            && cx.app.bitmap_preview_waits(&tag)
        {
            feedback::empty(ui, "upscale-reading", Icon::Picture, "Finding what wears it", "", None, room);
            crate::perf::keep_drawing("upscale");
            return;
        }
        let samples = match cx.app.upscale_samples(model.then(|| texels(ui, room))) {
            Ok(samples) => samples,
            Err(_) => {
                self.shown = None;
                self.tiles.clear();
                cx.studio.map_list.forget(cx.gpu, "picture-upscale-tile-");
                let (title, help) = if !cx.app.upscale.desktop() {
                    ("Upscale needs the desktop app", "Larger pictures stay on the computer that builds them")
                } else if model {
                    ("This model could not be drawn", "Try Flat or pick another object in Preview")
                } else {
                    ("This picture could not be read", "Check the disc and the pack in Settings")
                };
                feedback::empty(ui, "upscale-empty", Icon::Picture, title, help, None, room);
                return;
            }
        };
        let Some(original) = &samples[0] else { return };
        let sizes = samples.each_ref().map(|p| p.as_ref().map(|pic| [pic.width, pic.height]));
        let same = self.shown.as_ref().is_some_and(|(old, see)| {
            Arc::ptr_eq(old, original) && *see == self.see
        });
        if !same {
            self.tiles.clear();
            cx.studio.map_list.forget(cx.gpu, "picture-upscale-tile-");
            self.shown = Some((original.clone(), self.see));
        }
        let side = square([original.width, original.height]);
        let mut previous = std::mem::take(&mut self.tiles);
        self.view.sight.line = line;
        self.view.show(ui, "upscale-compare", room, sizes, !model, |i, rect| {
            let pic = samples[i].as_ref()?;
            let [x, y, ..] = rect;
            let name = format!("{KEY}tile-{i}-{x}-{y}/");
            let tile = self.tiles.entry(name.clone()).or_insert_with(|| {
                previous.remove(&name).unwrap_or_else(|| {
                    let channel = (!model).then_some((self.see, side * (pic.width / original.width)));
                    Arc::new(crop(pic, rect, channel))
                })
            });
            cx.studio.map_list.picture(cx.gpu, &name, tile)
        });
        for key in previous.keys() {
            cx.studio.map_list.forget(cx.gpu, key);
        }
        if line != self.view.sight.line {
            cx.app.upscale_view(Some(model), self.view.sight.line);
        }
    }
}

/// Apply the channel in source coordinates. A checker never starts over
/// at a tile edge, and its squares line up across both dividers.
fn crop(pic: &Picture, [x, y, width, height]: [u32; 4], channel: Option<(See, u32)>) -> Picture {
    let mut rgba = Vec::with_capacity((4 * width * height) as usize);
    for row in y..y + height {
        let first = (4 * (row * pic.width + x)) as usize;
        let bytes = &pic.rgba[first..first + (4 * width) as usize];
        if let Some((see, side)) = channel {
            for (i, p) in bytes.chunks_exact(4).enumerate() {
                let px = [p[0], p[1], p[2], p[3]];
                rgba.extend_from_slice(&see.pixel(px, x + i as u32, row, side));
            }
        } else {
            rgba.extend_from_slice(bytes);
        }
    }
    Picture { width, height, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_sizes_use_the_same_squares_across_tiles_and_leave_the_pixels_alone() {
        for scale in [1, 2, 4] {
            let pic = Picture {
                width: 2 * scale, height: 1, rgba: [50, 70, 90, 0].repeat(2 * scale as usize),
            };
            let tile = |x| crop(&pic, [x, 0, scale, 1], Some((See::Squares, scale)));
            assert_ne!(tile(0).rgba[0], tile(scale).rgba[0]);
            assert_eq!(crop(&pic, [0,0,1,1], Some((See::Fourth, scale))).rgba, [0,0,0,255]);
            assert_eq!(&pic.rgba[..4], &[50, 70, 90, 0]);
        }
    }
}
