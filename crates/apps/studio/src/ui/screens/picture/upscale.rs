//! A read-only view over the pack. Both textures have the same box, even
//! when the original fits a different whole number of times in the room.

use std::sync::Arc;

use super::see::{See, square};
use super::tools::SEE_W;
use crate::app::map_pack::Picture;
use crate::ui::kit::compare::{Compare, Sight, Way};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::{bar, button, feedback, tabs};
use crate::ui::screens::parts::texels;
use crate::ui::shell::Cx;

const WHERE: [(&str, &str); 2] = [
    ("Flat", "Compare the full pictures, without any paint"),
    (
        "Model",
        "Compare them on the same object. Pick it in Preview",
    ),
];
const KEY: &str = "picture-upscale-";
const PAIR: [&str; 2] = ["picture-upscale-disc", "picture-upscale-pack"];

#[derive(Default)]
pub(super) struct Page {
    sight: Sight,
    see: See,
    shown: Option<(Arc<Picture>, See, [Arc<Picture>; 2])>,
    model: Option<bool>,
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
            return bar::said(ui, "Upscale needs the desktop app");
        }
        if let Some(n) = tabs::switch(ui, "upscale-on", &WHERE, usize::from(model)) {
            cx.app.upscale_view(Some(n == 1), line);
        }
        if !model {
            bar::gap(ui);
            let alpha = cx.app.pixels.alpha();
            let tip = Tip::new("See", "Show the same channel on both sides");
            Combo::new("upscale-see", tip, self.see.words(alpha), SEE_W)
                .bar()
                .list(ui, || {
                    for one in See::ALL.into_iter().filter(|s| *s != See::Over) {
                        if MenuRow::new(&format!("upscale-{one:?}"), one.words(alpha))
                            .does(one.does(alpha))
                            .radio(one == self.see)
                            .show(ui)
                        {
                            self.see = one;
                        }
                    }
                });
        }
        bar::gap(ui);
        let Some(path) = cx
            .app
            .pixels
            .tag
            .as_deref()
            .and_then(|s| s.strip_prefix("bitm:"))
        else {
            return;
        };
        let mut out = cx.app.upscale.excluded(path);
        let tip = Tip::new(
            "Leave out",
            "Keep all frames at their original size in every level",
        );
        if button::check(ui, "upscale-skip", &tip, &mut out, false, None)
            && let Err(why) = cx.app.upscale.exclude(path, out)
        {
            cx.app.error(why);
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2], model: bool, line: f32) {
        let ui = cx.ui;
        if self.model.is_none() {
            self.see = super::tools::first_see(cx.app);
        }
        if self.model != Some(model) {
            self.sight.fit();
            self.shown = None;
            self.model = Some(model);
        }
        if model
            && cx.app.upscale.desktop()
            && let Some(tag) = cx.app.pixels.tag.clone()
            && cx.app.bitmap_preview_waits(&tag)
        {
            feedback::empty(
                ui,
                "upscale-reading",
                Icon::Picture,
                "Finding what wears it",
                "",
                None,
                room,
            );
            crate::perf::keep_drawing("upscale");
            return;
        }
        let pair = match cx.app.upscale_pair(model.then(|| texels(ui, room))) {
            Ok(pair) => pair,
            Err(why) => {
                self.shown = None;
                cx.studio.map_list.forget(cx.gpu, KEY);
                let title = if !cx.app.upscale.desktop() {
                    "Upscale needs the desktop app"
                } else if model {
                    "Try Flat or pick another object in Preview"
                } else {
                    "Check the pack in Library > Larger pictures"
                };
                feedback::empty(ui, "upscale-empty", Icon::Picture, title, &why, None, room);
                return;
            }
        };
        let [a, b] = &pair;
        let size = [b.width, b.height];
        if size.into_iter().max().unwrap_or(0) > cx.gpu.device.limits().max_texture_dimension_2d {
            feedback::empty(
                ui,
                "upscale-large",
                Icon::Warning,
                "Too large to show flat",
                "Choose Model to see it on an object",
                None,
                room,
            );
            return;
        }
        let names = if model {
            ["Original".to_owned(), "Upscaled".to_owned()]
        } else {
            [
                format!("Original   {} × {}", a.width, a.height),
                format!("Upscaled   {} × {}", b.width, b.height),
            ]
        };
        let shown = if model { &pair } else { self.channels(&pair) };
        let pictures = [0, 1].map(|i| {
            cx.studio
                .map_list
                .picture(cx.gpu, PAIR[i], &shown[i])
                .map(|id| (id, size))
        });
        self.sight.line = line;
        Compare {
            id: "upscale-compare",
            tip: Tip::new(
                "Compare",
                "Drag the line to see each side. The wheel zooms in and out",
            ),
            names: [&names[0], &names[1]],
            pictures,
            missing: [
                "Could not show the original",
                "Could not show the larger copy",
            ],
            pixels: !model,
            ghosts: &[],
            way: Way::Line,
        }
        .show(ui, room, &mut self.sight);
        if line != self.sight.line {
            cx.app.upscale_view(Some(model), self.sight.line);
        }
    }

    fn channels(&mut self, pair: &[Arc<Picture>; 2]) -> &[Arc<Picture>; 2] {
        // A new input pair always has a new original. The split and the
        // zoom do not change the pixels we send to the GPU.
        if !self
            .shown
            .as_ref()
            .is_some_and(|(first, see, _)| Arc::ptr_eq(first, &pair[0]) && *see == self.see)
        {
            let side = square([pair[0].width, pair[0].height]);
            let shown =
                [0, 1].map(|i| channel(&pair[i], self.see, side * (pair[i].width / pair[0].width)));
            self.shown = Some((pair[0].clone(), self.see, shown));
        }
        &self.shown.as_ref().unwrap().2
    }
}

fn channel(pic: &Arc<Picture>, see: See, square: u32) -> Arc<Picture> {
    if matches!(see, See::Colour | See::Squares) && pic.rgba.chunks_exact(4).all(|p| p[3] == 255) {
        return pic.clone();
    }
    let mut out = (**pic).clone();
    for (n, px) in out.rgba.chunks_exact_mut(4).enumerate() {
        let p = [px[0], px[1], px[2], px[3]];
        px.copy_from_slice(&see.pixel(p, n as u32 % pic.width, n as u32 / pic.width, square));
    }
    Arc::new(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_use_the_same_squares_and_leave_the_pixels_alone() {
        let picture = |width: u32| {
            Arc::new(Picture {
                width,
                height: 1,
                rgba: [50, 70, 90, 0].repeat(width as usize),
            })
        };
        let pair = [picture(2), picture(8)];
        let mut page = Page {
            see: See::Squares,
            ..Page::default()
        };
        let [a, b] = page.channels(&pair);
        assert_ne!(a.rgba[0], a.rgba[4]);
        for x in 0..8 {
            assert_eq!(a.rgba[4 * (x / 4)], b.rgba[4 * x]);
        }
        page.see = See::Fourth;
        assert_eq!(page.channels(&pair)[0].rgba, [0, 0, 0, 255].repeat(2));
        assert_eq!(&pair[0].rgba[..4], &[50, 70, 90, 0]);
    }
}
