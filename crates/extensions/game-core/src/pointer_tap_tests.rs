//! Tests for `pointer_tap`, over a fake guest: a screen with three list rows
//! and a button.
use super::*;
use crate::ui_watch;
use guest_layout::datum::DatumArray;
use guest_layout::testing::FakeGuest;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

const SCREEN: u32 = 0x1000;
pub const LIST_AT: u32 = 0x2000;
const ARRAY: u32 = 0x5000;
pub const BUTTON_AT: u32 = 0x9000;
const DIALOG: u32 = 0x7000;
const DIALOG_BUTTON: u32 = 0x8000;
const FULL: (u32, u32) = (640, 480);

fn widget(m: &mut FakeGuest, addr: u32, kind: u32, parent: u32) {
    m.map(addr, 0x800)
        .put_u32(addr + 4, kind)
        .put_u16(addr + 8, 1)
        .put_u32(addr + 0x10, parent)
        .put_u8(addr + 0x6d, 1)
        .put_u8(addr + 0x6e, 1);
    if parent != 0 {
        let mut link = parent + 0x14;
        while m.u32(link).unwrap() != 0 {
            link = m.u32(link).unwrap() + 0x18;
        }
        m.put_u32(link, addr);
    }
}

/// `[top, left, bottom, right]` about the centre, Y up.
fn place(m: &mut FakeGuest, at: u32, r: [i16; 4]) {
    for (i, e) in r.into_iter().enumerate() {
        m.put_u16(at + 0x20 + i as u32 * 2, e as u16);
    }
}

fn channel(m: &mut FakeGuest, window: u32, slot: u32, screen: u32, leaf: u32) {
    let ch = ui_watch::channel(window, slot).unwrap();
    m.put_u32(ch + 8, screen).put_u32(ch + 0x34, leaf);
}

fn focus(m: &mut FakeGuest, leaf: u32) {
    channel(m, 5, 0, SCREEN, leaf);
}

/// Row i spans canvas y 140+40i to 180+40i, x 220 to 420.
pub fn row_at(i: u32) -> u32 {
    0x3000 + i * 0x800
}

pub fn fixture() -> (FakeGuest, Vec<DatumHandle>) {
    let mut m = FakeGuest::new();
    widget(&mut m, SCREEN, 0, 0);
    m.put_u16(SCREEN + 0x70, 91);
    widget(&mut m, LIST_AT, LIST, SCREEN);
    m.put_u32(LIST_AT + 0x70, ARRAY)
        .map(ARRAY, 0x1000)
        .put(ARRAY + 0x800, b"audit\0");
    let array = DatumArray::at(ARRAY);
    array.initialize_contiguous(&mut m, ARRAY + 0x800, 4, 0x5c, 4, 0).unwrap();
    array.make_valid(&mut m).unwrap();
    let mut rows = Vec::new();
    for i in 0..3 {
        let h = array.new_datum(&mut m).unwrap().unwrap();
        let at = row_at(i);
        widget(&mut m, at, ITEM, LIST_AT);
        m.put_u32(at + 0x70, h.0);
        let top = 100 - 40 * i as i16;
        place(&mut m, at, [top, -100, top - 40, 100]);
        rows.push(h);
    }
    widget(&mut m, BUTTON_AT, BUTTON, SCREEN);
    m.put_u16(BUTTON_AT + 0xf8, 0xffff);
    place(&mut m, BUTTON_AT, [100, 140, 60, 240]);
    focus(&mut m, row_at(0));
    (m, rows)
}

#[derive(Default)]
struct Shared {
    input: Option<PointerInput>,
    up: Option<bool>,
}

struct Fake(Arc<Mutex<Shared>>, (u32, u32));

impl PointerSource for Fake {
    fn read(&mut self) -> Option<PointerInput> {
        self.0.lock().unwrap().input.take()
    }
    fn output(&self) -> (u32, u32) {
        self.1
    }
    fn publish_menu_up(&mut self, up: bool) {
        self.0.lock().unwrap().up = Some(up);
    }
}

struct Rig {
    tap: PointerTap,
    shared: Arc<Mutex<Shared>>,
    now: Arc<AtomicU64>,
}

fn rig(output: (u32, u32)) -> Rig {
    let shared = Arc::new(Mutex::new(Shared::default()));
    let now = Arc::new(AtomicU64::new(0));
    let n = now.clone();
    let tap = PointerTap::with_clock(
        None,
        Box::new(Fake(shared.clone(), output)),
        Box::new(move || n.load(Ordering::Relaxed)),
    );
    Rig { tap, shared, now }
}

impl Rig {
    fn feed(&self, i: PointerInput) {
        self.shared.lock().unwrap().input = Some(i);
    }
    fn read(&mut self, m: &FakeGuest) -> u16 {
        self.tap.bits(m)
    }
    fn up(&self) -> Option<bool> {
        self.shared.lock().unwrap().up
    }
    /// One whole step: the first read's bits; the press, then the release.
    fn pulse(&mut self, m: &FakeGuest) -> u16 {
        let first = self.read(m);
        for _ in 0..2 * HOLD_READS - 1 {
            self.read(m);
        }
        first
    }
}

fn on(x: f32, y: f32) -> PointerInput {
    PointerInput { pos: Some([x / 640.0, y / 480.0]), moved: true, ..Default::default() }
}

const UP: u16 = 1;
const DOWN: u16 = 2;
const RIGHT: u16 = 8;

#[test]
fn hit_names_the_row_the_button_and_nothing_between() {
    let (mut m, rows) = fixture();
    let u = hit(&m, [320.0 / 640.0, 200.0 / 480.0], FULL).unwrap();
    assert_eq!((u.kind, u.widget, u.row), (Kind::Row, row_at(1), Some(u32::from(rows[1].index()))));
    assert_eq!(u.list, Some(LIST_AT));
    assert_eq!(u.rect, [220.0, 180.0, 420.0, 220.0]);
    let b = hit(&m, [500.0 / 640.0, 150.0 / 480.0], FULL).unwrap();
    assert_eq!((b.kind, b.widget, b.row), (Kind::Button, BUTTON_AT, None));
    assert!(hit(&m, [10.0 / 640.0, 10.0 / 480.0], FULL).is_none());
    // A disabled row is not there.
    m.put_u8(row_at(1) + 0x6e, 0);
    assert!(hit(&m, [320.0 / 640.0, 200.0 / 480.0], FULL).is_none());
}

#[test]
fn hit_sees_through_the_window_fit() {
    let (m, _) = fixture();
    // 16:9: the canvas keeps its 4:3 box in the middle of the frame.
    let fit = canvas_fit::window_fit((1920, 1080), [320.0, 240.0]).unwrap();
    let p = canvas_fit::map_point(fit, [320.0, 200.0]);
    let frame = [p[0] / 640.0, p[1] / 480.0];
    assert_eq!(hit(&m, frame, (1920, 1080)).unwrap().widget, row_at(1));
    // The bar left of the canvas is no widget.
    assert!(hit(&m, [0.01, 200.0 / 480.0], (1920, 1080)).is_none());
    let back = frame_to_canvas(frame, (1920, 1080));
    assert!((back[0] - 320.0).abs() < 1e-3 && (back[1] - 200.0).abs() < 1e-3);
}

#[test]
fn a_dialog_on_top_takes_the_pointer() {
    let (mut m, _) = fixture();
    widget(&mut m, DIALOG, 0, 0);
    widget(&mut m, DIALOG_BUTTON, BUTTON, DIALOG);
    m.put_u16(DIALOG + 0x70, 0x21).put_u16(DIALOG_BUTTON + 0xf8, 0xffff);
    place(&mut m, DIALOG_BUTTON, [20, -50, -20, 50]);
    channel(&mut m, 3, 0, DIALOG, DIALOG_BUTTON);
    // The menu row is under the pointer but the dialog owns the pad.
    assert!(hit(&m, [320.0 / 640.0, 200.0 / 480.0], FULL).is_none());
    let u = hit(&m, [320.0 / 640.0, 240.0 / 480.0], FULL).unwrap();
    assert_eq!((u.widget, u.target.id), (DIALOG_BUTTON, 0x21));
}

#[test]
fn a_transition_blocks_hit_and_pad() {
    let (mut m, _) = fixture();
    let mut r = rig(FULL);
    r.feed(on(320.0, 240.0));
    m.put_u8(SCREEN + 0x42, 1);
    assert!(hit(&m, [0.5, 0.5], FULL).is_none());
    assert_eq!(r.read(&m), 0);
    assert_eq!(r.up(), Some(false));
    m.put_u8(SCREEN + 0x42, 0);
    r.read(&m);
    assert_eq!(r.up(), Some(true));
}

#[test]
fn hover_walks_the_focus_one_step_per_pair_and_only_when_moved() {
    let (mut m, _) = fixture();
    let mut r = rig(FULL);
    // Focus is on row 0; the pointer is on row 2 but did not move: no step.
    r.feed(PointerInput { pos: Some([0.5, 240.0 / 480.0]), ..Default::default() });
    assert_eq!(r.read(&m), 0);
    r.feed(on(320.0, 240.0));
    // A step is a press held HOLD_READS reads, then as many released.
    assert_eq!([r.read(&m), r.read(&m), r.read(&m), r.read(&m)], [DOWN, DOWN, 0, 0]);
    focus(&mut m, row_at(1));
    assert_eq!(r.pulse(&m), DOWN);
    focus(&mut m, row_at(2));
    // Arrived: nothing more, and no A (a hover is not a click).
    assert_eq!([r.read(&m), r.read(&m)], [0, 0]);
}

#[test]
fn a_step_that_moves_nothing_ends_the_hover() {
    let (m, _) = fixture();
    let mut r = rig(FULL);
    r.feed(on(320.0, 240.0));
    assert_eq!(r.pulse(&m), DOWN);
    // The focus did not move: the list's edge; no second step.
    assert_eq!(r.read(&m), 0);
}

#[test]
fn hovering_a_button_steps_along_the_larger_axis() {
    let (m, _) = fixture();
    let mut r = rig(FULL);
    r.feed(on(500.0, 160.0));
    assert_eq!(r.read(&m), RIGHT);
}

#[test]
fn the_wheel_is_one_step_then_rests() {
    let (mut m, _) = fixture();
    let mut r = rig(FULL);
    // The last row focused, wheel down: still one step (the list wraps).
    focus(&mut m, row_at(2));
    r.feed(PointerInput { scroll: -1, ..Default::default() });
    assert_eq!(r.pulse(&m), DOWN);
    assert_eq!(r.read(&m), 0);
    r.feed(PointerInput { scroll: 2, ..Default::default() });
    assert_eq!(r.pulse(&m), UP);
    // A hover in progress is dropped by the wheel and stays dropped.
    r.feed(on(320.0, 240.0));
    r.read(&m);
    r.feed(PointerInput { scroll: 1, ..Default::default() });
    for _ in 0..12 {
        assert_ne!(r.read(&m) & DOWN, DOWN);
    }
}

#[test]
fn pointer_clicks_reach_the_pad_as_pressure_without_clobbering_other_input() {
    let (m, _) = fixture();
    for (primary, button) in [(true, AnalogButton::A), (false, AnalogButton::B)] {
        let mut r = rig(FULL);
        r.feed(PointerInput {
            primary_edge: primary.then_some(true),
            secondary_edge: (!primary).then_some(true),
            ..on(320.0, 160.0)
        });
        let mut pad = Gamepad { buttons: Buttons::START, ..Gamepad::default() };
        pad.analog[AnalogButton::LeftTrigger.index()] = 42;
        let mut expected = pad;
        expected.analog[button.index()] = 255;
        apply_pulse(&mut pad, r.read(&m));
        assert_eq!(Gamepad::from_bytes(&pad.to_bytes()), expected);
    }
}

#[test]
fn a_click_holds_a_only_when_the_focus_is_on_the_widget() {
    let (mut m, _) = fixture();
    let mut r = rig(FULL);
    r.feed(PointerInput { primary_edge: Some(true), ..on(320.0, 240.0) });
    let mut seen = vec![r.read(&m)];
    assert_eq!(seen[0], DOWN, "the focus is walked first, no A");
    for _ in 0..3 {
        seen.push(r.read(&m));
    }
    focus(&mut m, row_at(1));
    // The hand keeps moving slightly while the menu's focus catches up.
    r.now.store(CLICK_MS - 1, Ordering::Relaxed);
    r.feed(on(319.0, 241.0));
    seen.push(r.pulse(&m));
    focus(&mut m, row_at(2));
    r.now.store(2 * (CLICK_MS - 1), Ordering::Relaxed);
    assert!(seen.iter().all(|b| b & A == 0), "{seen:?}");
    // The focus is on it: A is held two reads, then released.
    assert_eq!([r.read(&m), r.read(&m), r.read(&m)], [A, A, 0]);
}

#[test]
fn a_click_on_the_focused_widget_presses_at_once_and_expires() {
    let (mut m, _) = fixture();
    let mut r = rig(FULL);
    r.feed(PointerInput { primary_edge: Some(true), ..on(320.0, 160.0) });
    assert_eq!(r.read(&m), A);
    for _ in 0..4 {
        r.read(&m);
    }
    // Another click and the focus never arrives: A is dropped after 500 ms.
    r.feed(PointerInput { primary_edge: Some(true), ..on(320.0, 240.0) });
    assert_eq!(r.pulse(&m), DOWN);
    r.now.store(CLICK_MS + 1, Ordering::Relaxed);
    focus(&mut m, row_at(2));
    assert_eq!([r.read(&m), r.read(&m)], [0, 0]);
}

#[test]
fn a_secondary_press_is_b() {
    let (m, _) = fixture();
    let mut r = rig(FULL);
    r.feed(PointerInput { secondary_edge: Some(true), ..Default::default() });
    assert_eq!([r.read(&m), r.read(&m), r.read(&m)], [B, B, 0]);
}

#[test]
fn closing_on_the_first_read_delivers_once_and_releases_the_button() {
    let (mut m, _) = fixture();
    let mut r = rig(FULL);
    let shared = Arc::new(TapShared::default());
    r.tap = r.tap.with_shared(shared.clone());
    r.feed(PointerInput { primary_edge: Some(true), ..on(320.0, 160.0) });
    assert_eq!(r.read(&m), A);
    channel(&mut m, 5, 0, 0, 0);
    assert_eq!(r.read(&m), 0);
    focus(&mut m, row_at(0));
    assert_eq!(r.read(&m), 0);
    assert_eq!(shared.delivered(), 1);
}

#[test]
fn a_screen_change_drops_the_pending_goal() {
    let (mut m, _) = fixture();
    let mut r = rig(FULL);
    r.feed(on(320.0, 240.0));
    assert_eq!(r.read(&m), DOWN);
    let other = 0xa000;
    widget(&mut m, other, 0, 0);
    widget(&mut m, 0xa800, BUTTON, other);
    m.put_u16(other + 0x70, 5);
    channel(&mut m, 5, 0, other, 0xa800);
    assert_eq!([r.read(&m), r.read(&m), r.read(&m)], [0, 0, 0]);
}

#[test]
fn unused_dir_constant_matches_the_pad() {
    assert_eq!(UP, Dir::Up.bits());
}

#[test]
fn input_pointer_drives_the_pad_bits() {
    use input::pointer::{self, Button, PointerId};
    // The VR tests that share the immersive pointer state run in `game`'s test
    // binary; within this one, this lock serialises the pointer tests.
    static IMMERSIVE_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = IMMERSIVE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (m, _) = fixture();
    let mut tap = PointerTap::new(None, Box::new(InputPointer::new(None)));
    // The first read learns the motion count and finds nothing to do.
    assert_eq!(tap.bits(&m), 0);
    assert!(pointer::menu_up());
    // The mouse lands on row 2 and clicks: the focus is walked first.
    pointer::set_pos(PointerId::Mouse, Some([320.0 / 640.0, 240.0 / 480.0]));
    pointer::set_button(PointerId::Mouse, Button::Primary, true);
    assert_eq!(tap.bits(&m), DOWN);
    // Edges and motion are taken once.
    let mut source = InputPointer::new(None);
    assert!(!source.read().unwrap().moved);
    assert_eq!(source.read().unwrap().primary_edge, None);
    assert_eq!(source.output(), (640, 480));
    pointer::set_button(PointerId::Mouse, Button::Primary, false);
    pointer::take_edges(PointerId::Mouse);
    pointer::set_pos(PointerId::Mouse, None);
    pointer::set_menu_up(false);
}

#[test]
fn a_forge_click_waits_for_the_logical_row_even_when_the_list_has_focus() {
    let (mut m, _) = fixture();
    let mut r = rig(FULL);
    r.read(&m);
    r.tap.goal = Some(Goal {
        widget: LIST_AT, kind: Kind::Row, list: Some(LIST_AT), row: Some(2),
        rect: [0.; 4], click_at: Some(0), steps: 0, before: None,
    });
    assert_eq!(r.pulse(&m), DOWN);
    focus(&mut m, row_at(1));
    assert_eq!(r.pulse(&m), DOWN);
    focus(&mut m, row_at(2));
    assert_eq!(r.pulse(&m), A);
}

#[test]
fn a_rebound_widget_cannot_confirm_the_wrong_row() {
    let (mut m, rows) = fixture();
    let mut r = rig(FULL);
    r.feed(PointerInput { primary_edge: Some(true), ..on(320.0, 240.0) });
    assert_eq!(r.pulse(&m), DOWN);
    focus(&mut m, row_at(2));
    m.put_u32(row_at(2) + 0x70, rows[1].0);
    assert_eq!(r.pulse(&m), DOWN, "the old widget holds row one");
    m.put_u32(row_at(2) + 0x70, rows[2].0);
    assert_eq!(r.pulse(&m), A);
}

#[test]
fn the_stationary_quest_hit_lights_and_presses_the_same_row() {
    // Same panel run as pad_test.c::menu_aim, including five-decimal wire UV.
    let (mut m, _) = fixture();
    let mut r = rig(FULL);
    let dot = PointerInput { pos: Some([0.5, 0.41667]), panel: true, ..Default::default() };
    r.feed(dot);
    assert_eq!(r.pulse(&m), DOWN, "first hover needs no movement");
    focus(&mut m, row_at(1));
    r.feed(dot);
    assert_eq!(r.read(&m), 0);
    let lit = ui_audit::pointed(&m).unwrap().row;
    assert_eq!(lit, Some(1));
    r.feed(PointerInput { primary_edge: Some(true), ..dot });
    assert_eq!(r.pulse(&m), A);
    assert_eq!(ui_audit::pointed(&m).unwrap().row, lit);
    // Stick input clears the ray. A new acquisition starts a fresh walk.
    let absent = PointerInput { panel: true, ..Default::default() };
    r.feed(absent);
    assert_eq!(r.read(&m), 0);
    focus(&mut m, row_at(2));
    r.feed(absent);
    assert_eq!(r.read(&m), 0);
    r.feed(dot);
    assert_eq!(r.read(&m), UP);
    r.feed(absent);
    assert_eq!(r.read(&m), 0, "losing the ray stops the walk");
}

#[test]
fn the_moved_main_menu_label_owns_the_hit() {
    let (mut m, _) = fixture();
    m.put_u32(LIST_AT, crate::ui_kit::main_menu::VTABLE);
    let label = 0xb000;
    widget(&mut m, label, ui_audit::TEXT, row_at(2));
    place(&mut m, label, [50, -100, 22, 100]);
    let pick = |y: f32| hit(&m, [0.5, y / 480.0], FULL).map(|u| u.row);
    assert_eq!(pick(200.0), Some(Some(2)));
    assert_eq!(pick(240.0), None, "the old container cannot steal a hit");
}

#[test]
fn a_shared_keyboard_or_dialog_blocks_the_list_beneath_it() {
    let (mut m, _) = fixture();
    let mut r = rig(FULL);
    r.read(&m);
    widget(&mut m, DIALOG, 0, 0);
    widget(&mut m, DIALOG_BUTTON, BUTTON, DIALOG);
    m.put_u16(DIALOG + 0x70, 0xa7);
    place(&mut m, DIALOG_BUTTON, [20, -50, -20, 50]);
    let pull = PointerInput { panel: true, primary_edge: Some(true), ..on(320.0, 240.0) };
    for window in [2, 0] {
        channel(&mut m, window, ui_watch::SHARED, DIALOG, DIALOG_BUTTON);
        assert!(ui_audit::target(&m).is_none(), "audit still sees two receivers");
        assert!(hit(&m, [0.5, 0.4], FULL).is_none());
        assert_eq!(hit(&m, [0.5, 0.5], FULL).unwrap().widget, DIALOG_BUTTON);
        r.feed(pull);
        assert_eq!(r.read(&m), 0, "no press carried from the previous screen");
        r.feed(pull);
        assert_eq!(r.pulse(&m), A);
        channel(&mut m, window, ui_watch::SHARED, 0, 0);
        r.read(&m);
    }
}
