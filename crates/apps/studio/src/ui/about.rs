//! ick's About window and its .ASS Error photo
//! (docs/apps/studio/native-menu.md, "About"). ick draws the window
//! itself on every host, so it looks the same on macOS, where the app
//! menu's About ick opens it in place of AppKit's panel, and everywhere
//! else. `shell.dialog {id: "about"}` opens it too (`app::dialogs`).
//!
//! ```text
//! +----------------------------------------------------------------------+
//! | About ick                                                          x |
//! | +------+  ick                                         +-----------+  |
//! | | mark |  The Halo 2 editing kit, again.              |           |  |
//! | +------+  Version, Commit, Built, Platform            |   photo   |  |
//! |           After H2EK -----------------------------    |  240x480  |  |
//! |           the homage, wrapped to the column           |           |  |
//! |           Where things are -----------------------    |           |  |
//! |           [Cmd+K] Command pane  [Cmd+/] Shortcuts     +-----------+  |
//! |           Credits, the source link                    |  caption  |  |
//! |                                                       +-----------+  |
//! | [Copy version info]                                           [ OK ] |
//! +----------------------------------------------------------------------+
//! ```
//!
//! The left column is ick's icon (`app_icon::ick::icon`: the owner's
//! personal or checkout `logo.png` when there is one, else the bundled portrait; the
//! icon `ick.app` and the unbundled Dock tile carry), as a texture. The
//! middle column wraps every line to its width and scrolls if a short
//! window leaves it too little room, so nothing is cut.
//!
//! The right column is an homage to the Halo 2 Editing Kit's Error Report,
//! which showed a small photo of a man's bare backside captioned
//! ".ASS Error!", a pun on its `.ass` export format. Ours is clothed and
//! has its own line ([`CAPTION`]).
//!
//! About uses the owner's `ick/ass.jpg` from the host config directory
//! when present. The Problems drawer always uses the built-in photo,
//! `assets/about/ass.jpg`, also About's fallback. The picture fills a
//! [`FRAME_W`] by [`FRAME_H`] point frame (240 x 480, 1:2 portrait) edge to
//! edge; the caption sits in a [`CAPTION_H`] point band (36) below it, the
//! two one bordered card. The image is expected at 480 x 960 pixels (2x for
//! Retina); any other size is scaled to cover the frame, centred, the
//! overflow cropped, never stretched.
//!
//! [`photo_card`] is the one widget for the photo and its caption: the
//! About window draws it full size, and the Problems drawer draws it
//! smaller in its corner when a check finishes with no errors and some
//! warnings, as H2EK's Error Report did.

use std::cell::Cell;
use std::sync::{Arc, OnceLock};

use dear_imgui_rs::{TextureId, Ui, WindowFlags};

use super::{interact, map_list::MapListUi};
use crate::app::App;
use crate::app::map_pack::Picture;
use crate::app::shortcuts::{self, Command};
use crate::theme::{self, ButtonKind, Fonts};
use crate::ui::kit::tips;
use crate::viewport::Gpu;

/// The popup's title and id.
pub(super) const POPUP: &str = concat!("About ", crate::product!(), "###about");

/// The photo's frame in points: 1:2 portrait, tall and narrow like H2EK's.
pub(crate) const FRAME_W: f32 = 240.0;
pub(crate) const FRAME_H: f32 = 480.0;
/// The caption band's height, below the photo.
pub(crate) const CAPTION_H: f32 = 36.0;
/// The caption: H2EK's ".ASS Error!", groaned at the second time round.
pub(crate) const CAPTION: &str = "Not this .ASS again";
/// The caption's size in the full-size card, SemiBold.
const CAPTION_SIZE: f32 = 18.0;
/// The thinnest band the drawer's small card keeps.
const CAPTION_MIN_H: f32 = 16.0;

/// The bundled photo. The card centre-crops it to 1:2 at display time.
static PHOTO_JPEG: &[u8] = include_bytes!("../../assets/about/ass.jpg");

/// The mark's size in the left column, and the pixels it is rendered at
/// (2x and more, for Retina).
const MARK_PT: f32 = 96.0;
const MARK_PX: u32 = 256;

/// The columns: the mark, the words, the photo's card, and the gap between.
const LEFT_W: f32 = MARK_PT;
const MIDDLE_W: f32 = 380.0;
const GAP: f32 = 24.0;
/// The columns' height: the card, photo and caption band.
const COLUMN_H: f32 = FRAME_H + CAPTION_H;
/// The footer's buttons.
const OK_W: f32 = 88.0;
/// How long "Copy version info" says it copied, in seconds.
const COPIED_FOR: f64 = 1.5;
/// The source's home (README.md, "Get the code").
const SOURCE_URL: &str = "https://github.com/0xdeafcafe/h2r";
/// Whose the pictures and models are that ship with it.
const CREDITS_URL: &str = "https://github.com/0xdeafcafe/h2r/blob/master/THIRD_PARTIES.md";

thread_local! {
    /// Keep About's personal picture separate from the Problems drawer.
    static ABOUT_TEXTURE: Cell<Option<TextureId>> = const { Cell::new(None) };
    static TEXTURE: Cell<Option<TextureId>> = const { Cell::new(None) };
    /// The mark's texture, once uploaded.
    static MARK: Cell<Option<TextureId>> = const { Cell::new(None) };
    /// The mark the title row draws, 20 points at three pixels a point.
    static TITLE_MARK: Cell<Option<TextureId>> = const { Cell::new(None) };
    static ABOUT_WANTED: Cell<bool> = const { Cell::new(false) };
    static DRAWER_WANTED: Cell<bool> = const { Cell::new(false) };
    /// When "Copy version info" was last pressed (`Ui::time`).
    static COPIED_AT: Cell<f64> = const { Cell::new(f64::NEG_INFINITY) };
}

fn decode_photo(bytes: &[u8]) -> Option<Arc<Picture>> {
    let rgba = image::load_from_memory(bytes).ok()?.to_rgba8();
    Some(Arc::new(Picture { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() }))
}

/// The built-in card is independent of the owner's personal artwork.
fn photo() -> Option<&'static Arc<Picture>> {
    static PHOTO: OnceLock<Option<Arc<Picture>>> = OnceLock::new();
    PHOTO.get_or_init(|| decode_photo(PHOTO_JPEG)).as_ref()
}

fn about_photo() -> Option<&'static Arc<Picture>> {
    static PERSONAL: OnceLock<Option<Arc<Picture>>> = OnceLock::new();
    PERSONAL.get_or_init(|| {
        let bytes = std::fs::read(app_icon::ick::artwork_dir()?.join("ass.jpg")).ok()?;
        decode_photo(&bytes)
    }).as_ref().or_else(photo)
}

/// ick's mark, once per process.
fn mark() -> &'static Arc<Picture> {
    static MARK_PICTURE: OnceLock<Arc<Picture>> = OnceLock::new();
    MARK_PICTURE.get_or_init(|| Arc::new(Picture { width: MARK_PX, height: MARK_PX, rgba: app_icon::ick::icon(MARK_PX) }))
}

/// Upload the photo and the mark when a widget drew one last frame
/// (`Studio::frame`, which has the GPU). The pictures cache keeps the
/// textures, and what is drawn is always what it holds: a texture's number
/// means nothing to another renderer than the one that gave it.
pub(super) fn upload(gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
    const SIDE: u32 = 60;
    static PICTURE: OnceLock<Arc<Picture>> = OnceLock::new();
    let small = PICTURE.get_or_init(|| Arc::new(Picture { width: SIDE, height: SIDE, rgba: app_icon::ick::icon(SIDE) }));
    TITLE_MARK.with(|t| t.set(pictures.picture(gpu, "title:ick", small)));
    if DRAWER_WANTED.with(|w| w.replace(false)) {
        if let Some(p) = photo() {
            pictures.picture(gpu, "about:ass", p);
        }
    }
    if ABOUT_WANTED.with(|w| w.replace(false)) {
        if let Some(p) = about_photo() {
            pictures.picture(gpu, "about:photo", p);
        }
        pictures.picture(gpu, "about:ick", mark());
    }
    TEXTURE.with(|t| t.set(pictures.held("about:ass")));
    ABOUT_TEXTURE.with(|t| t.set(pictures.held("about:photo")));
    MARK.with(|t| t.set(pictures.held("about:ick")));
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

/// The card [`photo_card`] draws `height` points tall: `(width, photo,
/// band)`, the photo exactly twice as tall as wide in whole points, the
/// caption band the rest.
pub(crate) fn card(height: f32) -> (f32, f32, f32) {
    let band = (CAPTION_H * height / COLUMN_H).round().max(CAPTION_MIN_H).min(height * 0.5);
    let width = ((height - band) * FRAME_W / FRAME_H).floor().max(1.0);
    let photo = width * FRAME_H / FRAME_W;
    (width, photo, height - photo)
}

/// The caption's size for a card `width` points wide with a `band`
/// point band: [`CAPTION_SIZE`] at full size, smaller where the line
/// would cross the card's edges or fill the band.
fn caption_size(width: f32, band: f32, measured: f32) -> f32 {
    let room = (width - 2.0 * (8.0 * width / FRAME_W).max(3.0)).max(1.0);
    let scale = width / FRAME_W;
    let fit = if measured > 0.0 { CAPTION_SIZE * room / measured } else { CAPTION_SIZE };
    (CAPTION_SIZE * scale).max(9.0).min(fit).min(band * 0.62)
}

/// The Problems drawer always draws the bundled card.
pub(crate) fn ass_error(ui: &Ui, height: f32) {
    DRAWER_WANTED.with(|w| w.set(true));
    photo_card(ui, height, TEXTURE.with(Cell::get), photo());
}

/// The photo filling its 1:2 frame, the caption in a band below it, one
/// bordered card `height` points tall ([`card`] gives its width; the About
/// window's is [`COLUMN_H`]).
fn photo_card(ui: &Ui, height: f32, texture: Option<TextureId>, picture: Option<&Arc<Picture>>) {
    let (w, photo_h, band) = card(height);
    let [x, y] = ui.cursor_screen_pos().map(f32::round);
    ui.dummy([w, height]);
    let hovered = ui.is_item_hovered();
    let (a, b) = ([x, y], [x + w, y + height]);
    let split = y + photo_h;
    let dl = ui.get_window_draw_list();
    let radius = theme::CONTAINER_R;
    let clip = dl.push_clip_rect(a, b, true);
    match (texture, picture) {
        (Some(tex), Some(p)) => {
            let (uv0, uv1) = cover_uv(p.width as f32, p.height as f32);
            dl.add_image_rounded(tex, a, [b[0], split], uv0, uv1, theme::IMAGE, radius, dear_imgui_rs::DrawFlags::ROUND_TOP);
        }
        // The frame before the upload, or no picture.
        _ => dl.add_rect(a, [b[0], split], theme::CANVAS).rounding(radius).flags(dear_imgui_rs::DrawFlags::ROUND_TOP).filled(true).build(),
    }
    dl.add_rect([x, split], b, theme::BG).rounding(radius).flags(dear_imgui_rs::DrawFlags::ROUND_BOTTOM).filled(true).build();
    {
        let measured = {
            let _font = theme::push_title_at(ui, CAPTION_SIZE);
            ui.calc_text_size(CAPTION)[0]
        };
        let _font = theme::push_title_at(ui, caption_size(w, band, measured));
        let size = ui.calc_text_size(CAPTION);
        let at = [(x + (w - size[0]) * 0.5).round(), (split + (band - size[1]) * 0.5).round()];
        dl.add_text(at, theme::TEXT, CAPTION);
    }
    // The rule between photo and band, then the card's edge, both inside it.
    dl.add_line([x, split + 0.5], [b[0], split + 0.5], theme::CONTROL_BORDER).build();
    dl.add_rect([x + 0.5, y + 0.5], [b[0] - 0.5, b[1] - 0.5], theme::CONTROL_BORDER).rounding(radius).thickness(1.0).build();
    drop(clip);
    drop(dl);
    if hovered {
        ui.tooltip_text("After the Halo 2 Editing Kit's \".ASS Error!\" report: .ass was its export format");
    }
}

/// The mark for the title row, once it is on the GPU.
pub(super) fn title_mark() -> Option<TextureId> {
    TITLE_MARK.with(Cell::get)
}

/// ick's mark, `size` points square (a plain plate before the upload).
fn mark_image(ui: &Ui, size: f32) {
    let [x, y] = ui.cursor_screen_pos().map(f32::round);
    ui.dummy([size, size]);
    let dl = ui.get_window_draw_list();
    match MARK.with(Cell::get) {
        Some(tex) => dl.add_image(tex, [x, y], [x + size, y + size], [0.0; 2], [1.0; 2], theme::IMAGE),
        None => {
            let inset = size * 0.1;
            dl.add_rect([x + inset, y + inset], [x + size - inset, y + size - inset], theme::BG)
                .rounding(size * 0.18)
                .filled(true)
                .build();
        }
    }
}

/// What the build is, a row each: `(label, value)`. The commit, branch
/// and time are the game watermark's `BuildInfo` (`crates/apps/app/build.rs`).
fn build_rows() -> [(&'static str, String); 4] {
    let b = ::app::BuildInfo::baked();
    [
        ("Version", env!("CARGO_PKG_VERSION").to_owned()),
        ("Commit", format!("{} on {}", b.sha, b.branch)),
        ("Built", ::app::watermark::utc_minute(b.unix)),
        ("Platform", format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)),
    ]
}

/// The build rows as "Copy version info" copies them: one line each.
fn version_text() -> String {
    let mut s = format!("{} (h2studio)\n", crate::brand::PRODUCT);
    for (label, value) in build_rows() {
        s.push_str(&format!("{label}: {value}\n"));
    }
    s
}

/// Draw the About window while it is asked for: the menu's About ick
/// (`WindowItem::About`) and `shell.dialog {id: "about"}` queue it.
pub(super) fn window(ui: &Ui, app: &mut App, fonts: &Fonts) {
    let asked = app.dialogs.take_want("about");
    let mut want = asked.unwrap_or_else(|| ui.is_popup_open(POPUP));
    let (pad, header) = (theme::WINDOW_PADDING, theme::PANE_HEAD_H);
    let footer = theme::space().section_gap + theme::control_h();
    let content = [LEFT_W + GAP + MIDDLE_W + GAP + FRAME_W, COLUMN_H + footer];
    let size = [content[0] + 2.0 * pad[0] + 4.0, content[1] + 2.0 * pad[1] + header + 4.0];
    let still = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE;
    crate::ui::kit::dialog::dialog(ui, POPUP, &mut want, size, size, || {
        ABOUT_WANTED.with(|w| w.set(true));
        crate::theme::scroll_region(ui, "##about-mark", [LEFT_W, COLUMN_H], still, dear_imgui_rs::ChildFlags::NONE, "the mark's column", || mark_image(ui, MARK_PT));
        ui.same_line_with_spacing(0.0, GAP);
        // The words take a scrollbar rather than cut when they outgrow it.
        crate::theme::scroll_region(ui, "##about-words", [MIDDLE_W, COLUMN_H], dear_imgui_rs::WindowFlags::empty(), dear_imgui_rs::ChildFlags::NONE, "the words' column, which scrolls", || words(ui, fonts));
        ui.same_line_with_spacing(0.0, GAP);
        crate::theme::scroll_region(ui, "##about-photo", [FRAME_W, COLUMN_H], still, dear_imgui_rs::ChildFlags::NONE, "the photo's column", || {
            photo_card(ui, COLUMN_H, ABOUT_TEXTURE.with(Cell::get), about_photo());
        });
        footer_row(ui, content[0])
    });
    app.dialogs.show("about", want);
}

/// The footer: Copy version info at the left, OK, the primary, at the
/// right. Whether OK (or Enter) closes the window.
fn footer_row(ui: &Ui, width: f32) -> bool {
    theme::section_gap(ui);
    let copied = ui.time() - COPIED_AT.with(Cell::get) < COPIED_FOR;
    let label = if copied { "Copied###about-copy" } else { "Copy version info###about-copy" };
    let copy_w = theme::action_width(ui, "Copy version info", ButtonKind::Secondary);
    if tips::told(ui, ButtonKind::Secondary.draw_sized(ui, label, copy_w), "Copies the version, the commit and this Mac's details, to paste in a report") {
        interact::set_system_text(ui, &version_text());
        COPIED_AT.with(|t| t.set(ui.time()));
    }
    ui.same_line_with_spacing(0.0, (width - copy_w - OK_W).max(theme::space().item_spacing[0]));
    let ok = tips::told(ui, ButtonKind::Primary.draw_sized(ui, "OK###about-ok", OK_W), "Closes this window");
    theme::enter_ring(ui);
    ok || crate::ui::kit::popup_anchor::enter_pressed(ui)
}

/// The middle column: what ick is, the build, the H2EK homage, where
/// things are, the credits. Every line wraps at the column's edge.
fn words(ui: &Ui, fonts: &Fonts) {
    theme::title(ui, fonts, crate::brand::PRODUCT);
    crate::ui::kit::words::note(ui, "The Halo 2 editing kit, again. The app is h2studio; h2 studio starts it.", Some(theme::DIM));
    ui.dummy([0.0, 4.0]);
    for (label, value) in build_rows() {
        theme::kv(ui, label, &value);
    }

    theme::group_header(ui, "After H2EK");
    crate::ui::kit::words::note(
        ui,
        "Someone at Bungie's ass slipped into the H2EK for the Vista public release and gave us \
         all the ick, especially Microsoft. Some traditions are more important than ass, and need \
         to be maintained, so ick keeps this one strong. Ickarus flies again.",
        Some(theme::DIM),
    );

    theme::group_header(ui, "Where things are");
    key_hints(ui);
    crate::ui::kit::words::note(ui, "Panels: View > Panels. The game's switches: the Game menu.", Some(theme::FAINT));

    theme::group_header(ui, "Credits");
    crate::ui::kit::words::note(ui, "Made by the h2recomp contributors.", Some(theme::DIM));
    ui.text_link_open_url("github.com/0xdeafcafe/h2r", SOURCE_URL);
    crate::ui::kit::words::note(
        ui,
        "Photographs of devices: Quest 3 by Kyu3a (CC BY-SA 4.0, cut out), Xbox Series X by Der. Bellemer (CC BY 4.0), the first Xbox by Evan-Amos.",
        Some(theme::DIM),
    );
    ui.text_link_open_url("Sources, licences and what was changed", CREDITS_URL);
    let _caption = ui.push_font(fonts.caption);
    crate::ui::kit::words::note(
        ui,
        "Halo 2 and H2EK are Bungie's and Microsoft's; ick is not made or endorsed by either.",
        Some(theme::FAINT),
    );
}

/// The keys to the rest of ick, from the shortcut table
/// (`app::shortcuts`), two to a row where the column has room for two.
fn key_hints(ui: &Ui) {
    let hints = [
        (shortcuts::text(Command::CommandBar), "Command pane"),
        (shortcuts::text(Command::CheatSheet), "All shortcuts"),
        (shortcuts::panel_text("Play"), "Play"),
    ];
    let hints: Vec<_> = hints.iter().filter(|(key, _)| !key.is_empty()).collect();
    let half = (ui.content_region_avail()[0] * 0.5).floor();
    let pairs = hints.iter().all(|(key, what)| theme::key_hint_width(ui, key, what) <= half - 12.0);
    for (i, (key, what)) in hints.iter().enumerate() {
        if pairs && i % 2 == 1 {
            ui.same_line_with_pos(half);
        }
        theme::key_hint(ui, key, what);
    }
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

    #[test]
    fn the_card_keeps_the_photo_one_by_two_with_the_band_below() {
        // Full size: the 240 x 480 frame and the 36 pt band, exactly.
        assert_eq!(card(COLUMN_H), (FRAME_W, FRAME_H, CAPTION_H));
        // The drawer's sizes: whole points, 1:2, the band the rest.
        for h in [60.0, 97.0, 133.0, 160.0] {
            let (w, photo, band) = card(h);
            assert_eq!(photo, 2.0 * w, "1:2 at {h}");
            assert_eq!(w.fract(), 0.0, "whole points at {h}");
            assert!(band >= CAPTION_MIN_H && (photo + band - h).abs() < 1e-3, "band {band} at {h}");
        }
    }

    #[test]
    fn the_caption_fits_its_card() {
        // Full size it is the design size when the line fits.
        assert_eq!(caption_size(FRAME_W, CAPTION_H, 180.0), CAPTION_SIZE);
        // A line too wide for the card shrinks until it fits.
        let s = caption_size(FRAME_W, CAPTION_H, 300.0);
        assert!(s < CAPTION_SIZE && 300.0 * s / CAPTION_SIZE <= FRAME_W - 16.0, "{s}");
        // A small card never lets the line cross its edges.
        let (w, _, band) = card(100.0);
        let s = caption_size(w, band, 180.0);
        assert!(180.0 * s / CAPTION_SIZE <= w, "{s} in {w}");
    }
}
