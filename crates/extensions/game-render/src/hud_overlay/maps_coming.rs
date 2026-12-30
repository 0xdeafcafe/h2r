//! The small panel in the main menu that says which maps are still to come to
//! this device (`game_core::maps_coming`; docs/apps/device-play/device-play.md,
//! "What the menu says"). It is drawn once over the menu, in the menu's font.

use std::sync::atomic::{AtomicBool, Ordering};

use frame_scene::{ClipRect, Overlay, ViewSlot};
use game_core::maps_coming::{self, Panel};

use super::canvas::{self, Canvas, Colour, ICE, TEXT};

const HEIGHT: f32 = 720.;
const PLATE: Colour = [0.008, 0.035, 0.105, 0.78];
const EDGE: Colour = [0.45, 0.72, 1., 0.75];
const TRACK: Colour = [0.45, 0.72, 1., 0.22];
const WIDTH: f32 = 292.;
const TALL: f32 = 92.;
/// Clear of what a television cuts off, and above the buttons' line.
const LEFT: f32 = 40.;
const BOTTOM: f32 = 640.;
const INSET: f32 = 14.;

/// The menu drew the main menu in this frame.
static MENU: AtomicBool = AtomicBool::new(false);
/// It drew a loading screen in this frame.
static LOADS: AtomicBool = AtomicBool::new(false);

/// Hears each run of menu widgets that is placed in the frame.
pub(super) fn observe_menu(mem: &dyn guest_layout::GuestMemory, loading: bool) {
    if loading {
        LOADS.store(true, Ordering::Relaxed);
        return;
    }
    if game_core::ui_watch::shows_main_menu(&game_core::layout_glue::ReadGm(mem)) {
        MENU.store(true, Ordering::Relaxed);
    }
}

fn paint(c: &mut Canvas<'_>, panel: &Panel) {
    let (x, y) = (LEFT, BOTTOM - TALL);
    let left = x + INSET;
    let room = WIDTH - 2. * INSET;
    c.fill(x, y, WIDTH, TALL, PLATE);
    c.fill(x, y, 2., TALL, EDGE);
    c.text(panel.title, [left, y + 8.], room, 21., TEXT, false);
    c.text(&panel.now, [left, y + 34.], room, 18., ICE, false);
    c.fill(left, y + 58., room, 3., TRACK);
    c.fill(left, y + 58., room * panel.share.unwrap_or(0.), 3., ICE);
    c.text(&panel.count, [left, y + 67.], room, 17., ICE, false);
}

pub(crate) fn draw() {
    let menu = MENU.swap(false, Ordering::Relaxed);
    let loads = LOADS.swap(false, Ordering::Relaxed);
    let panel = maps_coming::panel().filter(|_| menu && !loads);
    let fonts = panel.as_ref().and_then(|_| super::fonts());
    maps_coming::drew(fonts.is_some());
    let (Some(panel), Some(fonts)) = (panel, fonts) else {
        return;
    };
    let output = crate::render_aspect::layout_output();
    let width = (HEIGHT * output.0 as f32 / output.1.max(1) as f32)
        .round()
        .max(640.);
    let size = [width as u32, HEIGHT as u32];
    let mut c = Canvas {
        fonts: &fonts,
        overlay: Overlay::new(size),
        clip: ClipRect::full(size),
    };
    paint(&mut c, &panel);
    c.overlay.set_slot(ViewSlot::Ui);
    canvas::submit(c.overlay.into(), &fonts, output, "maps still to come");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn painted(share: Option<f32>) -> Overlay {
        let letter = [(u16::from(b'A'), 6, 8, 15)];
        let file = super::super::tests::invented_font(&letter);
        let fonts = hud_edit::render::Fonts::served(b"0\nhud", [("hud".to_owned(), file)]);
        let mut c = Canvas {
            fonts: &fonts,
            overlay: Overlay::new([960, 720]),
            clip: ClipRect::full([960, 720]),
        };
        let panel = Panel {
            title: "A",
            now: "A".repeat(80),
            share,
            count: "A".into(),
        };
        paint(&mut c, &panel);
        c.overlay
    }

    #[test]
    fn the_panel_keeps_its_words_inside_and_leaves_the_middle_free() {
        let overlay = painted(Some(0.5));
        assert!(!overlay.glyphs.is_empty());
        for glyph in &overlay.glyphs {
            let [x0, y0, x1, y1] = glyph.rect;
            assert!(x0 >= LEFT && x1 <= LEFT + WIDTH, "{:?}", glyph.rect);
            assert!(y0 >= BOTTOM - TALL && y1 <= BOTTOM, "{:?}", glyph.rect);
        }
        // The menu's rows are in the middle, on the narrowest picture too.
        assert!(LEFT + WIDTH < 960. / 2. - 140.);
    }

    #[test]
    fn a_map_that_has_not_begun_has_an_empty_bar() {
        let (none, half) = (painted(None), painted(Some(0.5)));
        assert_eq!(none.items.len() + 1, half.items.len());
    }
}
