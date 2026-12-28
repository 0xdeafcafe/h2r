//! The file preview in Make. The caller handles choosing and staging a file.

use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};

use super::see::{See, square};
use crate::app::map_pack::Picture;
use crate::app::new_asset::Staged;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::easel::{Easel, View};
use crate::ui::kit::feedback;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::marks::Over;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{self, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{aside, end_at};
use crate::ui::kit::words;
use crate::ui::shell::Cx;

const CACHE: &str = "make-staged-preview/";
const COLOUR: &str = "make-staged-preview/colour";
const ALPHA: &str = "make-staged-preview/alpha";
const CHOOSE_FIRST: &str = "Choose a picture first";
pub(super) const ZOOM_FIELD: f32 = 80.0;

const CHANNELS: [(&str, &str); 2] = [
    ("Colour", "Shows the picture over squares where it is transparent"),
    ("Alpha", "Shows opacity in greyscale. Black is clear and white is opaque"),
];
const ZOOM_LABELS: [&str; 6] = ["Fit", "25%", "50%", "100%", "200%", "400%"];
const ZOOM_LEVELS: [f32; 5] = [0.25, 0.5, 1.0, 2.0, 4.0];

#[derive(Default)]
pub(in crate::ui::screens) struct Preview {
    revision: Option<u64>,
    view: View,
    alpha: bool,
}

impl Preview {
    pub(in crate::ui::screens) fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.follow(cx);
        let off = unavailable(cx.app.new_asset.staged.as_ref(), cx.gpu.device.limits().max_texture_dimension_2d);
        self.zoom_tools(cx.ui, off);
    }

    pub(in crate::ui::screens) fn draw(&mut self, cx: &mut Cx<'_, '_>) -> bool {
        self.follow(cx);
        let Some(staged) = cx.app.new_asset.staged.as_ref() else {
            return feedback::empty(
                cx.ui, "make-staged-choose", Icon::Picture, "Drop a picture here",
                "Preview a PNG, JPG, TGA, PSD or DDS file before saving it.",
                Some(("Choose file…", "Open a picture from this computer")), cx.room,
            );
        };
        let off = unavailable(Some(staged), cx.gpu.device.limits().max_texture_dimension_2d);
        let ui = cx.ui;
        let top = ui.cursor_screen_pos()[1];
        let choose = self.source(ui, cx.room[0], Some(&staged.file), off);
        let room = [cx.room[0], cx.room[1] - (ui.cursor_screen_pos()[1] - top)];
        if room.into_iter().any(|side| side < 1.0) {
            return choose;
        }

        match off {
            Some(why) => self.failed(ui, room, why),
            None => {
                let key = if self.alpha { ALPHA } else { COLOUR };
                let images = &mut cx.studio.map_list;
                let gpu = &mut *cx.gpu;
                let texture = images.held(key).or_else(|| images.picture(gpu, key, &Arc::new(picture(staged, self.alpha))));
                if let Some(texture) = texture {
                    self.canvas(ui, room, [staged.width, staged.height], Some(texture));
                } else {
                    self.failed(ui, room, "The preview could not be uploaded");
                }
            }
        }
        choose
    }

    fn follow(&mut self, cx: &mut Cx<'_, '_>) {
        if self.set_revision(cx.app.new_asset.staged.as_ref().map(|s| s.revision)) {
            cx.studio.map_list.forget(cx.gpu, CACHE);
        }
    }

    fn set_revision(&mut self, revision: Option<u64>) -> bool {
        if self.revision == revision {
            return false;
        }
        *self = Self { revision, ..Self::default() };
        true
    }

    fn source(&mut self, ui: &Ui, width: f32, file: Option<&str>, off: Option<&str>) -> bool {
        let button = Button::new("make-staged-choose", "Choose file…", "Choose a PNG, JPG, TGA, PSD or DDS file to preview").icon(Icon::FolderOpen);
        let button_w = button.natural(ui);
        let channel_w = tabs::switch_width(ui, &CHANNELS);
        let bar_inset = 2.0 * space::icon();
        let wrap = width < bar_inset + button_w + channel_w + space::WORD;
        let [x, y] = ui.cursor_screen_pos();
        let mut choose = false;
        let mut channels = || {
            let labels = CHANNELS.map(|(label, _)| label);
            let tips = CHANNELS.map(|(_, tip)| tip);
            if let Some(mode) = tabs::segmented_all(ui, &labels, &tips, &[off; 2], "make-staged-channel", usize::from(self.alpha)) {
                self.alpha = mode == 1;
            }
        };
        bar::ground(ui, width, size::PANE_TOOLS);
        bar::ends(ui, width, if wrap { 0.0 } else { channel_w }, |end| match end {
            End::Left => {
                let reserved = if wrap { 0.0 } else { channel_w };
                let file_w = width - bar_inset - reserved - button_w - space::WORD - bar::NEXT;
                if let Some(file) = file.filter(|_| file_w >= ui.calc_text_size("…")[0]) {
                    let shown = words::fit_middle(ui, file, file_w);
                    bar::said(ui, &shown);
                    tips::last(ui, &Tip::new("Source file", "The file held for this preview").note(file));
                    bar::next(ui);
                }
                choose = bar::centred(ui, size::button(), || button.show(ui));
            }
            End::Right if !wrap => channels(),
            End::Right => {}
        });
        end_at(ui, [x, y + size::PANE_TOOLS]);
        if wrap {
            bar::ground(ui, width, size::PANE_TOOLS);
            channels();
            end_at(ui, [x, y + 2.0 * size::PANE_TOOLS]);
        }
        choose
    }

    fn zoom_tools(&mut self, ui: &Ui, off: Option<&str>) {
        if Tool::new("make-staged-zoom-out", Icon::Remove, "Zoom out", "Shows more of the picture").off(off).show(ui) {
            self.view.step(false);
        }
        bar::next(ui);
        let zoom = self.view.zoom();
        let shown = percent(zoom);
        let current = ZOOM_LEVELS.iter().position(|&level| level == zoom).map_or(ZOOM_LABELS.len(), |index| index + 1);
        let tip = Tip::new("Zoom", "Choose a zoom level or fit the whole picture");
        if let Some(index) = Combo::new("make-staged-zoom", tip, &shown, ZOOM_FIELD).bar().off(off).choose(ui, &ZOOM_LABELS, current) {
            if index == 0 {
                self.view.fit();
            } else {
                // These presets are all on the Easel's zoom steps.
                let level = ZOOM_LEVELS[index - 1];
                self.view.full();
                let nearer = level > 1.0;
                while if nearer { self.view.zoom() < level } else { self.view.zoom() > level } {
                    let before = self.view.zoom();
                    self.view.step(nearer);
                    if self.view.zoom() == before {
                        break;
                    }
                }
            }
        }
        bar::next(ui);
        if Tool::new("make-staged-zoom-in", Icon::Add, "Zoom in", "Shows the picture larger").off(off).show(ui) {
            self.view.step(true);
        }
        bar::next(ui);
        if Tool::new("make-staged-fit", Icon::Fit, "Fit", "Puts the whole picture in sight").off(off).show(ui) {
            self.view.fit();
        }
    }

    fn canvas(&mut self, ui: &Ui, room: [f32; 2], size: [u32; 2], texture: Option<TextureId>) {
        let [x, y] = ui.cursor_screen_pos();
        let hit = Easel {
            id: "make-staged-picture",
            tip: Tip::new("Picture preview", "Scroll to zoom or drag to move the picture"),
            picture: texture,
            size,
            around: false,
            grid: None,
        }
        .show(ui, room, &mut self.view, |_| Vec::new());
        if hit.touch.held && !hit.moving {
            self.view.slide(ui.io().mouse_delta());
        }
        let over = Over::new([x, y], room);
        let [w, h] = size.map(|n| words::thousands(n as usize));
        let zoom = percent(self.view.zoom());
        let bottom = y + room[1] - size::TOOL - space::edge();
        aside(ui, || {
            over.chip(ui, [x + space::edge(), bottom], &format!("{w} by {h}"), t::TEXT);
            if room[0] >= size::COMBO_MIN {
                let right = x + room[0] - ui.calc_text_size(&zoom)[0].ceil() - 3.0 * space::edge();
                over.chip(ui, [right, bottom], &zoom, t::TEXT);
            }
        });
    }

    fn failed(&self, ui: &Ui, room: [f32; 2], why: &str) {
        feedback::empty(ui, "make-staged-unavailable", Icon::Warning, "The picture cannot be shown", why, None, room);
    }
}

fn percent(zoom: f32) -> String {
    format!("{:.0}%", zoom * 100.0)
}

fn unavailable(staged: Option<&Staged>, limit: u32) -> Option<&'static str> {
    let Some(staged) = staged else { return Some(CHOOSE_FIRST) };
    if staged.width > limit || staged.height > limit {
        return Some("This picture is too large for the preview");
    }
    let bytes = staged.width.checked_mul(staged.height).and_then(|pixels| pixels.checked_mul(4));
    if staged.width == 0 || staged.height == 0 || bytes.map(|len| len as usize) != Some(staged.rgba.len()) {
        return Some("The picture data is incomplete");
    }
    None
}

fn picture(staged: &Staged, alpha: bool) -> Picture {
    let [width, height] = [staged.width, staged.height];
    let mut rgba = staged.rgba.to_vec();
    let channel = if alpha { Some(See::Fourth) } else { staged.alpha.then_some(See::Squares) };
    if let Some(channel) = channel {
        let side = square([width, height]);
        for (i, pixel) in rgba.chunks_exact_mut(4).enumerate() {
            let i = i as u32;
            let source = [pixel[0], pixel[1], pixel[2], pixel[3]];
            pixel.copy_from_slice(&channel.pixel(source, i % width, i / width, side));
        }
    }
    Picture { width, height, rgba }
}

mod tests;
