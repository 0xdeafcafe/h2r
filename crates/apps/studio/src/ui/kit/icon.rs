//! The kit's icons on screen. [`sheet`] rasterises every [`Icon`] at one,
//! two and three pixels a point into one picture, once a run; [`upload`]
//! puts it on the GPU, and [`draw`] shows an icon from the band that
//! matches the window's scale.

use std::cell::Cell;
use std::sync::{Arc, OnceLock};

use dear_imgui_rs::{TextureId, Ui};

pub(crate) use super::icon_art::Icon;
use crate::app::map_pack::Picture;
use crate::ui::map_list::MapListUi;
use crate::viewport::Gpu;

/// Icons in a row of the sheet, and an icon's cell in points: the icon and
/// a clear point on each side, so a neighbour never bleeds in.
const ACROSS: usize = 16;
const CELL: u32 = 18;
const SCALES: [u32; 3] = [1, 2, 3];

thread_local! {
    static SHEET: Cell<Option<TextureId>> = const { Cell::new(None) };
}

fn rows() -> u32 {
    Icon::ALL.len().div_ceil(ACROSS) as u32
}

/// Where scale `s`'s band starts down the sheet, in pixels.
fn band(s: u32) -> u32 {
    (1..s).map(|s| rows() * CELL * s).sum()
}

fn sheet_size() -> [u32; 2] {
    let most = SCALES[SCALES.len() - 1];
    [ACROSS as u32 * CELL * most, band(most + 1)]
}

/// An icon as a drawing of its own.
fn svg(icon: Icon) -> String {
    format!("<svg xmlns='http://www.w3.org/2000/svg' width='16' height='16' viewBox='0 0 16 16'>{}</svg>", icon.art())
}

/// Every icon at every scale, as straight RGBA.
fn sheet() -> Option<&'static Arc<Picture>> {
    static SHEET: OnceLock<Option<Arc<Picture>>> = OnceLock::new();
    SHEET.get_or_init(|| {
        use resvg::{tiny_skia, usvg};
        let [w, h] = sheet_size();
        let mut pixels = tiny_skia::Pixmap::new(w, h)?;
        for (n, icon) in Icon::ALL.iter().enumerate() {
            let tree = usvg::Tree::from_str(&svg(*icon), &usvg::Options::default()).ok()?;
            for s in SCALES {
                let x = (n % ACROSS) as u32 * CELL * s + s;
                let y = band(s) + (n / ACROSS) as u32 * CELL * s + s;
                let place = tiny_skia::Transform::from_scale(s as f32, s as f32).post_translate(x as f32, y as f32);
                resvg::render(&tree, place, &mut pixels.as_mut());
            }
        }
        let rgba = pixels
            .pixels()
            .iter()
            .flat_map(|p| {
                let c = p.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect();
        Some(Arc::new(Picture { width: w, height: h, rgba }))
    })
    .as_ref()
}

/// Put the sheet on the GPU, once (`Studio::frame`, which has it).
pub(crate) fn upload(gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
    let id = sheet().and_then(|p| pictures.picture(gpu, "kit:icons", p));
    SHEET.with(|s| s.set(id));
}

/// The sheet itself, as a picture.
pub(super) fn shown() -> Option<super::card::Shown> {
    SHEET.with(Cell::get).map(|id| (id, sheet_size()))
}

/// A square picture of the product's own (its mark) with its top left at
/// `at`, `side` points wide.
pub(crate) fn mark(ui: &Ui, picture: TextureId, at: [f32; 2], side: f32) {
    ui.get_window_draw_list().add_image(picture, at, [at[0] + side, at[1] + side], [0.0; 2], [1.0; 2], crate::theme::IMAGE);
}

/// `picture`, `[pw, ph]` of its own pixels, in the middle of `[w, h]` at
/// the cursor: as big as it fits, up to twice its own size.
pub(crate) fn fitted(ui: &Ui, picture: TextureId, [pw, ph]: [f32; 2], [w, h]: [f32; 2]) {
    let [x, y] = ui.cursor_screen_pos();
    let fit = (w / pw.max(1.0)).min(h / ph.max(1.0)).min(2.0);
    let [pw, ph] = [pw * fit, ph * fit];
    let at = [(x + (w - pw) * 0.5).round(), (y + (h - ph) * 0.5).round()];
    ui.get_window_draw_list().add_image(picture, at, [at[0] + pw, at[1] + ph], [0.0; 2], [1.0; 2], crate::theme::IMAGE);
}

/// The part of `picture` from `from` to `to`, each a share of it, over
/// `a`..`b`.
pub(crate) fn part(ui: &Ui, picture: TextureId, a: [f32; 2], b: [f32; 2], from: [f32; 2], to: [f32; 2]) {
    ui.get_window_draw_list().add_image(picture, a, b, from, to, crate::theme::IMAGE);
}

/// The part of the sheet `icon` takes at `s` pixels a point.
fn uv(icon: Icon, s: u32) -> ([f32; 2], [f32; 2]) {
    let n = Icon::ALL.iter().position(|i| *i == icon).unwrap_or(0);
    let [w, h] = sheet_size().map(|v| v as f32);
    let x = ((n % ACROSS) as u32 * CELL * s + s) as f32;
    let y = (band(s) + (n / ACROSS) as u32 * CELL * s + s) as f32;
    let side = (16 * s) as f32;
    ([x / w, y / h], [(x + side) / w, (y + side) / h])
}

/// The band for an icon `side` points wide in a window of `scale` pixels a
/// point: the smallest that is not blown up.
fn band_for(side: f32, scale: f32) -> u32 {
    let need = side / 16.0 * scale;
    SCALES.into_iter().find(|s| *s as f32 + 0.05 >= need).unwrap_or(3)
}

/// Draw `icon` with its top left at `at`, `side` points wide.
pub(crate) fn draw_at(ui: &Ui, icon: Icon, at: [f32; 2], side: f32, alpha: f32) {
    let Some(sheet) = SHEET.with(Cell::get) else { return };
    let scale = ui.io().display_framebuffer_scale()[0].max(1.0);
    let (uv0, uv1) = uv(icon, band_for(side, scale));
    // On whole pixels, so an icon is as sharp as it was drawn.
    let snap = |v: f32| (v * scale).round() / scale;
    let at = [snap(at[0]), snap(at[1])];
    let tint = crate::theme::ink([1.0, 1.0, 1.0, alpha]);
    ui.get_window_draw_list().add_image(sheet, at, [at[0] + side, at[1] + side], uv0, uv1, tint);
}

/// [`draw_at`] at an icon's own size.
pub(crate) fn draw(ui: &Ui, icon: Icon, at: [f32; 2]) {
    draw_at(ui, icon, at, 16.0, 1.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every icon draws something at every scale, inside its own cell.
    #[test]
    fn every_icon_is_on_the_sheet() {
        let sheet = sheet().expect("the drawings parse");
        let ink = |x: u32, y: u32| sheet.rgba[((y * sheet.width + x) * 4 + 3) as usize] > 0;
        for (n, icon) in Icon::ALL.iter().enumerate() {
            for s in SCALES {
                let (x, y) = ((n % ACROSS) as u32 * CELL * s, band(s) + (n / ACROSS) as u32 * CELL * s);
                let side = CELL * s;
                assert!((0..side).any(|v| (0..side).any(|u| ink(x + u, y + v))), "{icon:?} at {s}x is empty");
            }
        }
    }

    #[test]
    fn a_window_takes_the_band_of_its_scale() {
        assert_eq!([1.0, 1.5, 2.0, 3.0].map(|s| band_for(16.0, s)), [1, 2, 2, 3]);
        assert_eq!(band_for(24.0, 2.0), 3);
        assert_eq!(band_for(14.0, 1.0), 1);
    }
}
