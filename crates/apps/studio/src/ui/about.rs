//! ick's About window and the ".ASS Error!" photo
//! (docs/apps/studio/native-menu.md, "About"). ick draws the window
//! itself on every host, so it looks the same on macOS, where the app
//! menu's About ick opens it in place of AppKit's panel, and everywhere
//! else. `shell.dialog {id: "about"}` opens it too (`app::dialogs`).
//!
//! ```text
//! +-----------------------------------------------------------------+
//! | About ick                                                     x |
//! |  ick    the Halo 2 editing kit, again ...          [   OK   ]  |
//! |         the H2EK homage                            +---------+  |
//! |         commit and build date                      |  photo  |  |
//! |         credits                                    |         |  |
//! |                                                    |.ASS Err!|  |
//! +-----------------------------------------------------------------+
//! ```
//!
//! The right column is an homage to the Halo 2 Editing Kit's Error Report,
//! which showed a small photo of a man's bare backside captioned
//! ".ASS Error!", a pun on its `.ass` export format. Ours is clothed.
//!
//! The photo is `assets/about/ass.jpg`, compiled in (`include_bytes!`,
//! kept out of LFS by `.gitattributes`) and decoded once. The frame is
//! [`FRAME_W`] by [`FRAME_H`] points (240 x 480, 1:2 portrait), its
//! caption strip drawn over the bottom [`CAPTION_H`] points (56) inside
//! the frame. The image is expected at 480 x 960 pixels (2x for Retina);
//! any other size is scaled to cover the frame, centred, the overflow
//! cropped, never stretched.
//!
//! [`ass_error`] is the one widget for the photo and its caption: the
//! About window draws it full size, and the Problems drawer draws it
//! smaller in its corner when a check finishes with no errors and some
//! warnings, as H2EK's Error Report did.

use std::cell::Cell;
use std::sync::{Arc, OnceLock};

use dear_imgui_rs::{TextureId, Ui, WindowFlags};

use super::{controls, map_list::MapListUi};
use crate::app::App;
use crate::app::map_pack::Picture;
use crate::theme::{self, ButtonKind, Fonts};
use crate::viewport::Gpu;

/// The popup's title and id.
pub(super) const POPUP: &str = concat!("About ", crate::product!(), "###about");

/// The frame's size in points: 1:2 portrait, tall and narrow like H2EK's.
pub(crate) const FRAME_W: f32 = 240.0;
pub(crate) const FRAME_H: f32 = 480.0;
/// The caption strip's height, inside the frame at its foot.
pub(crate) const CAPTION_H: f32 = 56.0;
/// The caption, white on dark as H2EK set it.
const CAPTION: &str = ".ASS Error!";

/// The photo, 480 x 960 pixels.
static PHOTO_JPEG: &[u8] = include_bytes!("../../assets/about/ass.jpg");

/// The left column (the wordmark), the middle (the words), the gap.
const LEFT_W: f32 = 72.0;
const MIDDLE_W: f32 = 320.0;
const GAP: f32 = 20.0;
const OK_W: f32 = 88.0;
/// The OK row above the photo.
const OK_ROW: f32 = 36.0;

thread_local! {
    /// The photo's texture, once uploaded.
    static TEXTURE: Cell<Option<TextureId>> = const { Cell::new(None) };
    /// A widget drew the photo this frame: the next frame keeps it uploaded.
    static WANTED: Cell<bool> = const { Cell::new(false) };
}

/// The photo decoded, once per process. `None` if the file is not a
/// picture (an LFS pointer, say).
fn photo() -> Option<&'static Arc<Picture>> {
    static PHOTO: OnceLock<Option<Arc<Picture>>> = OnceLock::new();
    PHOTO
        .get_or_init(|| {
            let rgba = image::load_from_memory(PHOTO_JPEG).ok()?.to_rgba8();
            Some(Arc::new(Picture { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() }))
        })
        .as_ref()
}

/// Upload the photo when a widget drew it last frame (`Studio::frame`,
/// which has the GPU). The pictures cache keeps the one texture.
pub(super) fn upload(gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
    if !WANTED.with(|w| w.replace(false)) {
        return;
    }
    let id = photo().and_then(|p| pictures.picture(gpu, "about:ass", p));
    TEXTURE.with(|t| t.set(id));
}

/// The part of a `w` x `h` picture that covers a 1:2 frame, centred:
/// `(uv_min, uv_max)`.
fn cover_uv(w: f32, h: f32) -> ([f32; 2], [f32; 2]) {
    let frame = FRAME_W / FRAME_H;
    if w <= 0.0 || h <= 0.0 {
        return ([0.0; 2], [1.0; 2]);
    }
    let aspect = w / h;
    if aspect > frame {
        // Wider than the frame: crop the sides.
        let keep = frame / aspect;
        ([(1.0 - keep) * 0.5, 0.0], [(1.0 + keep) * 0.5, 1.0])
    } else {
        // Taller: crop the top and bottom.
        let keep = aspect / frame;
        ([0.0, (1.0 - keep) * 0.5], [1.0, (1.0 + keep) * 0.5])
    }
}

/// The photo in its frame with the ".ASS Error!" strip across its foot,
/// `height` points tall and half as wide (the About window's is
/// [`FRAME_H`]; the caption scales with it).
pub(crate) fn ass_error(ui: &Ui, height: f32) {
    WANTED.with(|w| w.set(true));
    let scale = height / FRAME_H;
    let (w, h) = (FRAME_W * scale, height);
    let [x, y] = ui.cursor_screen_pos();
    ui.dummy([w, h]);
    let (a, b) = ([x, y], [x + w, y + h]);
    let hovered = ui.is_item_hovered();
    let dl = ui.get_window_draw_list();
    let clip = dl.push_clip_rect(a, b, true);
    match (TEXTURE.with(Cell::get), photo()) {
        (Some(tex), Some(p)) => {
            let (uv0, uv1) = cover_uv(p.width as f32, p.height as f32);
            dl.add_image(tex, a, b, uv0, uv1, [1.0; 4]);
        }
        // The frame before the upload, or no picture.
        _ => dl.add_rect(a, b, theme::CANVAS).filled(true).build(),
    }
    // The caption strip, inside the frame at its foot.
    let strip = CAPTION_H * scale;
    dl.add_rect([x, y + h - strip], b, [0.0, 0.0, 0.0, 0.82]).filled(true).build();
    {
        let _font = theme::push_title_at(ui, (24.0 * scale).max(9.0));
        let size = ui.calc_text_size(CAPTION);
        let at = [(x + (w - size[0]) * 0.5).round(), (y + h - strip + (strip - size[1]) * 0.5).round()];
        dl.add_text(at, [1.0; 4], CAPTION);
    }
    dl.add_rect([x + 0.5, y + 0.5], [b[0] - 0.5, b[1] - 0.5], theme::CONTROL_BORDER).thickness(1.0).build();
    drop(clip);
    drop(dl);
    if hovered {
        ui.tooltip_text("After the Halo 2 Editing Kit's Error Report: .ass was its export format");
    }
}

/// What the build was made from, `a1987da master · built 2026-12-15 14:02 UTC`
/// (the game's watermark's `BuildInfo`, `crates/apps/app/build.rs`).
fn build_line() -> String {
    let b = ::app::BuildInfo::baked();
    format!("{} {}  \u{b7}  built {}", b.sha, b.branch, ::app::watermark::utc_minute(b.unix))
}

/// Draw the About window while it is asked for: the menu's About ick
/// (`WindowItem::About`) and `shell.dialog {id: "about"}` queue it.
pub(super) fn window(ui: &Ui, app: &mut App, fonts: &Fonts) {
    let asked = app.dialogs.take_want("about");
    let mut want = asked.unwrap_or_else(|| ui.is_popup_open(POPUP));
    let pad = theme::DIALOG_PADDING;
    let content = [LEFT_W + GAP + MIDDLE_W + GAP + FRAME_W, OK_ROW + FRAME_H];
    let size = [content[0] + 2.0 * pad[0] + 4.0, content[1] + 2.0 * pad[1] + theme::DIALOG_HEADER_H + 4.0];
    let still = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE;
    controls::dialog(ui, POPUP, &mut want, size, size, || {
        let pane = |id: &str, width: f32, body: &mut dyn FnMut()| {
            ui.child_window(id).size([width, content[1]]).flags(still).build(ui, body);
        };
        pane("##about-mark", LEFT_W, &mut || theme::wordmark(ui, fonts));
        ui.same_line_with_spacing(0.0, GAP);
        pane("##about-words", MIDDLE_W, &mut || words(ui, fonts));
        ui.same_line_with_spacing(0.0, GAP);
        let mut ok = false;
        pane("##about-photo", FRAME_W, &mut || {
            // OK at the top right of the photo's column, as H2EK had it.
            ui.set_cursor_pos_x(FRAME_W - OK_W);
            ok = ButtonKind::Primary.draw_sized(ui, "OK###about-ok", OK_W);
            theme::enter_ring(ui);
            ui.set_cursor_pos([0.0, OK_ROW]);
            ass_error(ui, FRAME_H);
        });
        ok || controls::enter_pressed(ui)
    });
    app.dialogs.show("about", want);
}

/// The middle column: what ick is, its lineage, the build, the credits.
fn words(ui: &Ui, fonts: &Fonts) {
    ui.text_wrapped("the Halo 2 editing kit, again: h2studio, launched with h2 studio");
    ui.dummy([0.0, 6.0]);
    theme::caption(
        ui,
        fonts,
        "Bungie's Halo 2 Editing Kit made the tags, the levels and the .ass exports. \
         Its Error Report showed a photo of a bare backside captioned .ASS Error!; \
         the one at the right keeps the joke, with clothes on.",
        None,
    );
    ui.dummy([0.0, 10.0]);
    theme::caption(ui, fonts, &build_line(), Some(theme::FAINT));
    ui.dummy([0.0, 10.0]);
    theme::caption(
        ui,
        fonts,
        "Made by the h2recomp contributors. Halo 2 and H2EK are Bungie's and Microsoft's; \
         ick is not made or endorsed by either.",
        Some(theme::FAINT),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_photo_decodes_and_covers_its_frame() {
        let p = photo().expect("assets/about/ass.jpg is a JPEG, not an LFS pointer");
        assert!(p.width > 0 && p.height > 0);
        // The expected 480 x 960 fills the frame whole.
        assert_eq!(cover_uv(480.0, 960.0), ([0.0, 0.0], [1.0, 1.0]));
        // A square crops its sides to the middle half.
        assert_eq!(cover_uv(100.0, 100.0), ([0.25, 0.0], [0.75, 1.0]));
        // A taller one crops top and bottom.
        assert_eq!(cover_uv(100.0, 400.0), ([0.0, 0.25], [1.0, 0.75]));
    }
}
