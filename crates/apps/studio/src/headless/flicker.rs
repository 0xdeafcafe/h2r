//! Flicker, measured (docs/apps/studio/design-standards.md, "Motion"):
//! frames of a still scene drawn headless and compared pixel by pixel, a
//! pointer swept across stacked rows with the hovered item read each
//! frame, a settled window asking for no redraw, and a hover card keeping
//! its rectangle when its picture arrives. Motion is on in these
//! (`theme::motion::force_reduced(Some(false))`), as in the window.
use super::*;
use crate::app::shell::LinkPage;
use crate::app::{Action, App};
use crate::script::{Button, Step};
use crate::theme::{self, motion};

/// Frames a still scene is compared over, after it settles.
const STILL: usize = 4;

/// The pixels that differ between two RGBA8 frames `w` wide: how many, and
/// their bounding box in pixels.
fn changed(a: &[u8], b: &[u8], w: u32) -> Option<(usize, [u32; 4])> {
    let mut n = 0;
    let mut bb = [u32::MAX, u32::MAX, 0, 0];
    for (i, (pa, pb)) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate() {
        if pa != pb {
            n += 1;
            let (x, y) = (i as u32 % w, i as u32 / w);
            bb = [bb[0].min(x), bb[1].min(y), bb[2].max(x), bb[3].max(y)];
        }
    }
    (n > 0).then_some((n, bb))
}

/// A headless studio with motion on and the caret steady.
fn animated(size: [f32; 2]) -> Option<(std::sync::MutexGuard<'static, ()>, Headless)> {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = super::gate::renderer(size, 1.0)?;
    // As in the window: Guilty Spark floats for as long as he is there, and
    // is drawn over the interface's picture, which stays as it is.
    h.studio.floats_spark();
    motion::force_reduced(Some(false));
    // A blinking caret is motion the comparison would count.
    h.ctx.io_mut().set_config_input_text_cursor_blink(false);
    Some((turn, h))
}

/// The work in the background, whose name and seconds the status bar shows,
/// is over, or a minute has gone by.
fn at_rest(h: &mut Headless, app: &mut App) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !app.activity().is_empty() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.frames(app, 1).unwrap();
    }
}

/// Settle `app`, then draw [`STILL`] more frames with nothing changing:
/// each must be the first one's pixels. A difference is noted in `found`.
fn still(h: &mut Headless, app: &mut App, name: &str, found: &mut Vec<String>) {
    h.frames(app, 30).unwrap();
    at_rest(h, app);
    // The status bar shows an error for some seconds.
    app.error_seen();
    h.frames(app, 1).unwrap();
    let (first, [w, _]) = h.capture(app, 1).unwrap();
    for n in 1..=STILL {
        let (next, _) = h.capture(app, 1).unwrap();
        if let Some((count, bb)) = changed(&first, &next, w) {
            found.push(format!("{name}: frame {n} differs from the first in {count} pixels within {bb:?}"));
            return;
        }
    }
}

/// The weapon's page in front, on `lens`.
fn weapon_on(h: &mut Headless, app: &mut App, lens: &str) {
    app.frame.world_beside = Some(false);
    let key = ::tags::repo::TagKey::new(map::FourCC(*b"weap"), "objects\\test\\blaster");
    app.frame.chain.restore(None);
    app.frame.chain.hop(crate::app::frame::Link {
        address: crate::app::graph::Address::tag(&key),
        lens: lens.into(),
        selection: None,
        scope: crate::app::frame::Scope::Everywhere,
    });
    h.frames(app, 2).unwrap();
    let weapon = crate::app::Doc::Tag(crate::app::tag_tests::weap_id());
    if app.front_doc() != Some(weapon) {
        app.dispatch(Action::OpenDoc(weapon));
    }
}

/// Still pages draw the same pixels frame after frame: a tag open on each
/// of its tabs, Games, Devices, the command pane (a dialog) and the bar's
/// content menu (a popup). A difference is a flicker source: a layout
/// measured a frame late, a list re-keyed, a picture dropped and uploaded
/// again, a state toggling.
#[test]
fn still_pages_draw_the_same_frame_again() {
    let Some((turn, mut h)) = animated([1280.0, 800.0]) else {
        return;
    };
    let t = crate::app::shell_tests::Temp::new("flicker-still");
    let (mut app, ..) = crate::app::tag_tests::app(&t.0);
    h.frames(&mut app, 4).unwrap();
    let mut found = Vec::new();
    for lens in ["primary", "data", "model", "vr", "bytes", "live", "patches"] {
        weapon_on(&mut h, &mut app, lens);
        still(&mut h, &mut app, &format!("tag on {lens}"), &mut found);
    }
    for page in [LinkPage::Games, LinkPage::Devices] {
        app.dispatch(Action::OpenPage(page.key().into()));
        still(&mut h, &mut app, page.key(), &mut found);
    }
    // The command pane: a dialog over the page.
    h.ctx.io_mut().add_key_event(dear_imgui_rs::Key::ModCtrl, true);
    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::K, 1)).unwrap();
    h.ctx.io_mut().add_key_event(dear_imgui_rs::Key::ModCtrl, false);
    still(&mut h, &mut app, "command pane", &mut found);
    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
    // The Level menu: a popup.
    h.step(&mut app, &Step::Click("##menu-row>###menus-head-3".into(), Button::Left)).unwrap();
    still(&mut h, &mut app, "level menu", &mut found);
    motion::force_reduced(None);
    drop(turn);
    assert!(found.is_empty(), "{found:#?}");
}

/// Stacked rows of each shared kind, `n` of them, in one window.
fn rows(ui: &dear_imgui_rs::Ui, n: usize) {
    ui.window("##flicker-rows").position([0.0, 0.0], dear_imgui_rs::Condition::Always).size([320.0, 600.0], dear_imgui_rs::Condition::Always).build(|| {
        for i in 0..n {
            crate::ui::kit::disclosure::tree_row(ui, &format!("##flicker-tree-{i}"), crate::ui::kit::disclosure::TreeRow { label: "a row", ..crate::ui::kit::disclosure::TreeRow::default() });
        }
        for i in 0..n {
            let look = crate::ui::kit::menu::rich::MenuRowLook {
                icon: "",
                title: "A command",
                explain: "",
                shortcut: "",
                current: false,
                checked: false,
                colour: None,
                switch: None,
                value: "",
                danger: false,
                submenu: false,
            };
            crate::ui::kit::menu::rich::menu_row(ui, &format!("A command###flicker-menu-{i}"), 300.0, &look);
        }
        for i in 0..n {
            crate::ui::kit::drawer::Row::new(&format!("A drawer row###flicker-drawer-{i}"), "A drawer row").draw(ui);
        }
    });
}

/// The ImGui id the pointer is over this frame (0: none).
fn hovered_id() -> u32 {
    // SAFETY: the UI thread's context is only read, after its frame.
    unsafe {
        let ctx = dear_imgui_rs::sys::igGetCurrentContext();
        if ctx.is_null() { 0 } else { (*ctx).HoveredId }
    }
}

/// A pointer moved down a stack of rows 1 pt a frame is always over a
/// row: the hit boxes tile, with no gap where the hover drops out and the
/// fill flickers. Tree rows, menu rows and the drawer's rows.
#[test]
fn a_pointer_moving_down_stacked_rows_never_falls_between_them() {
    let Some((turn, mut h)) = animated([400.0, 700.0]) else {
        return;
    };
    let n = 6;
    h.draw(|ui| rows(ui, n)).unwrap();
    h.draw(|ui| rows(ui, n)).unwrap();
    let mut gaps = Vec::new();
    for kind in ["flicker-tree-", "flicker-menu-", "flicker-drawer-"] {
        let mut stack: Vec<[f32; 4]> = h.scene.items.iter().filter(|i| i.label.contains(kind)).map(|i| i.rect).collect();
        stack.sort_by(|a, b| a[1].total_cmp(&b[1]));
        assert_eq!(stack.len(), n, "{kind}: the rows drew");
        let (top, bottom, x) = (stack[0][1], stack[n - 1][1], stack[0][0] + 40.0);
        let mut y = top + 1.0;
        while y < bottom {
            h.mouse([x, y], false);
            h.draw(|ui| rows(ui, n)).unwrap();
            if hovered_id() == 0 {
                gaps.push(format!("{kind}: nothing hovered at y {y}"));
            }
            y += 1.0;
        }
    }
    motion::force_reduced(None);
    drop(turn);
    assert!(gaps.is_empty(), "{gaps:#?}");
}

/// Moving within one row keeps its look: once the hover has eased in,
/// frames with the pointer travelling along the row are pixel for pixel
/// the same.
#[test]
fn a_pointer_moving_along_a_row_keeps_it_steady() {
    let Some((turn, mut h)) = animated([400.0, 700.0]) else {
        return;
    };
    h.draw(|ui| rows(ui, 3)).unwrap();
    let (row, _) = h.scene.find("##flicker-tree-1").unwrap();
    let y = (row[1] + row[3]) * 0.5;
    h.mouse([row[0] + 120.0, y], false);
    for _ in 0..20 {
        h.draw(|ui| rows(ui, 3)).unwrap();
    }
    let [w, _] = Headless::pixels(h.size, h.scale);
    let first = h.read(&h.target).unwrap();
    let mut found = Vec::new();
    for dx in 0..6 {
        h.mouse([row[0] + 121.0 + dx as f32 * 7.0, y], false);
        h.draw(|ui| rows(ui, 3)).unwrap();
        let next = h.read(&h.target).unwrap();
        // The pointer itself is not drawn: any change is the row's.
        if let Some((count, bb)) = changed(&first, &next, w) {
            found.push(format!("step {dx}: {count} pixels within {bb:?}"));
        }
    }
    motion::force_reduced(None);
    drop(turn);
    assert!(found.is_empty(), "{found:#?}");
}

/// The idle rule: a frame with nothing moving asks for no next one, so the
/// window idles, with the pointer at rest over a tool too.
#[test]
fn a_settled_window_asks_for_no_redraw() {
    let Some((turn, mut h)) = animated([1280.0, 800.0]) else {
        return;
    };
    let mut app = App::new();
    h.frames(&mut app, 30).unwrap();
    // What Home reads in the background shows its progress until it is read.
    for _ in 0..100 {
        if h.studio.busy().is_none() {
            break;
        }
        h.step(&mut app, &Step::Sleep(50)).unwrap();
    }
    assert_eq!(h.studio.busy(), None, "a still window idles");
    // Onto a tool of the bar, which lights at once.
    let (button, at) = h.scene.find("##bar-new").unwrap();
    assert!(button[2] > button[0]);
    h.mouse(at, false);
    h.frames(&mut app, 20).unwrap();
    assert_eq!(h.studio.busy(), None, "settled hovered, the window idles again");
    motion::force_reduced(None);
    drop(turn);
}

/// A card with a preview slot, auto-sized round its contents.
fn card(ui: &dear_imgui_rs::Ui, ready: bool) {
    ui.window("##flicker-card")
        .position([20.0, 20.0], dear_imgui_rs::Condition::Always)
        .flags(dear_imgui_rs::WindowFlags::ALWAYS_AUTO_RESIZE | dear_imgui_rs::WindowFlags::NO_DECORATION)
        .build(|| {
            ui.text("battle_rifle");
            ui.text_disabled("Bitmap · Halo 2");
            crate::ui::kit::card::picture::preview_slot(ui, "##slot", [320.0, 240.0], (theme::icon::IMAGE, theme::DIM), ready, |a, b, alpha| {
                ui.get_window_draw_list().add_rect(a, b, theme::faded(theme::ACCENT, alpha)).filled(true).build();
            });
            ui.text_disabled("Shows the first image at its top mip.");
        });
}

/// The card's rectangle on the frames before its picture is read (the
/// skeleton) equals its rectangle once the picture has arrived and faded
/// in: a preview never makes its card jump (`crate::ui::kit::card::picture::preview_slot`, which
/// the tag hover card's pictures and waveforms are drawn through).
#[test]
fn a_preview_card_keeps_its_rect_when_the_picture_arrives() {
    let Some((turn, mut h)) = animated([800.0, 600.0]) else {
        return;
    };
    let rect = |h: &Headless| h.scene.windows.iter().find(|w| w.name.contains("##flicker-card")).map(|w| w.rect);
    // An auto-sized window measures itself on its first frame.
    h.draw(|ui| card(ui, false)).unwrap();
    h.draw(|ui| card(ui, false)).unwrap();
    let opened = rect(&h).expect("the card drew");
    h.draw(|ui| card(ui, true)).unwrap();
    assert_eq!(rect(&h), Some(opened), "the frame the picture arrives");
    for _ in 0..20 {
        h.draw(|ui| card(ui, true)).unwrap();
    }
    assert_eq!(rect(&h), Some(opened), "after the fade");
    motion::force_reduced(None);
    drop(turn);
}
