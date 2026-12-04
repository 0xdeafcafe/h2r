//! Tests for `pointer_agent`, over the fake guest of `pointer_tap_tests`.
use super::*;
use crate::pointer_tap::PointerInput;
use crate::pointer_tap::tests::{BUTTON_AT, LIST_AT, fixture, row_at};
use input::pointer::{Pointers, PointerId::Mouse};

fn leaked() -> &'static Slots {
    Box::leak(Box::new(Pointers::new()))
}

fn at(x: f32, y: f32) -> [f32; 2] {
    [x / 640.0, y / 480.0]
}

#[test]
fn params_reject_unknown_fields_pointers_and_buttons() {
    for bad in [
        json!({"pointer": "hand2", "button": "primary"}),
        json!({"button": "middle"}),
        json!({"button": "primary", "extra": 1}),
        json!({"pointer": "mouse"}),
    ] {
        assert!(serde_json::from_value::<ClickParams>(bad.clone()).is_err(), "{bad}");
    }
    let ok: ClickParams = serde_json::from_value(json!({"pointer": "hand1", "button": "secondary"})).unwrap();
    assert_eq!((ok.pointer, ok.button), (Some(Which::Hand1), Btn::Secondary));
    assert!(serde_json::from_value::<SetParams>(json!({"pos": [0.5, 0.5], "x": 1})).is_err());
    assert!(serde_json::from_value::<SetParams>(json!({"pos": null})).unwrap().pos.is_none());
    assert!(serde_json::from_value::<ScrollParams>(json!({})).is_err());
}

#[test]
fn a_position_outside_the_frame_is_refused() {
    for pos in [[1.5, 0.5], [0.5, -0.1]] {
        assert_eq!(check_pos(Some(pos)).unwrap_err().code, code::INVALID_PARAMS);
    }
    assert!(check_pos(Some([0.0, 1.0])).is_ok());
    assert!(check_pos(None).is_ok());
}

#[test]
fn set_moves_the_pointer_and_names_the_widget_under_it() {
    let (m, rows) = fixture();
    let (slots, shared) = (leaked(), TapShared::default());
    let r = set(slots, &shared, &m, SetParams { pointer: None, pos: Some(at(320.0, 200.0)) }).unwrap();
    assert_eq!(slots.pos(Mouse), Some(at(320.0, 200.0)));
    assert_eq!(r["under"]["kind"], "row");
    assert_eq!(r["under"]["widget"], row_at(1));
    assert_eq!(r["under"]["row"], u32::from(rows[1].index()));
    assert_eq!(r["under"]["list"], LIST_AT);
    // Off every widget, then off the screen.
    let r = set(slots, &shared, &m, SetParams { pointer: None, pos: Some(at(10.0, 10.0)) }).unwrap();
    assert!(r["under"].is_null());
    let r = set(slots, &shared, &m, SetParams { pointer: None, pos: None }).unwrap();
    assert!(r["under"].is_null());
    assert_eq!(slots.pos(Mouse), None);
}

#[test]
fn state_reports_the_pointers_the_focus_and_is_a_pure_hit_test_with_pos() {
    let (m, _) = fixture();
    let (slots, shared) = (leaked(), TapShared::default());
    slots.set_pos(Mouse, Some(at(10.0, 10.0)));
    slots.set_button(Mouse, Button::Primary, true);
    slots.set_menu_up(true);
    let s = state(slots, &shared, &m, StateParams::default()).unwrap();
    assert_eq!(s["menu_up"], true);
    assert_eq!(s["active"], "mouse");
    assert_eq!(s["pointers"].as_array().unwrap().len(), 1 + HANDS);
    assert_eq!(s["pointers"][0]["primary"], true);
    assert!(s["under"].is_null());
    assert_eq!(s["focus"]["widget"], row_at(0));
    assert_eq!(s["pending"], false);
    // With pos it tests that point and moves nothing.
    let s = state(slots, &shared, &m, StateParams { pos: Some(at(500.0, 150.0)) }).unwrap();
    assert_eq!((s["under"]["kind"].as_str(), s["under"]["widget"].as_u64()), (Some("button"), Some(u64::from(BUTTON_AT))));
    assert_eq!(slots.pos(Mouse), Some(at(10.0, 10.0)));
}

#[test]
fn scroll_needs_a_menu_and_the_active_pointer() {
    let slots = leaked();
    let go = |notches| scroll(slots, ScrollParams { pointer: None, notches });
    assert_eq!(go(1.0).unwrap_err().code, code::UNAVAILABLE);
    slots.set_menu_up(true);
    assert_eq!(go(f32::INFINITY).unwrap_err().code, code::INVALID_PARAMS);
    go(-2.0).unwrap();
    assert_eq!(slots.take_scroll(Mouse), -2.0);
    slots.set_pos(PointerId::Hand(0), Some([0.5, 0.5]));
    assert_eq!(go(1.0).unwrap_err().code, code::UNAVAILABLE, "the hand is active now");
}

fn click(pointer: Option<Which>, button: Btn, pos: Option<[f32; 2]>) -> ClickParams {
    ClickParams { pointer, button, pos }
}

#[test]
fn a_click_with_nothing_under_the_pointer_is_gone() {
    let (m, _) = fixture();
    let (slots, shared) = (leaked(), Arc::new(TapShared::default()));
    let e = begin_click(slots, &shared, &m, click(None, Btn::Primary, Some(at(10.0, 10.0)))).err().unwrap();
    assert_eq!(e.code, code::GONE);
    assert!(!slots.held(Mouse, Button::Primary), "nothing was pressed");
    let e = begin_click(slots, &shared, &m, click(None, Btn::Primary, None)).err().unwrap();
    assert_eq!(e.code, code::INVALID_PARAMS, "no position anywhere");
}

#[test]
fn a_click_names_its_target_and_holds_the_button_until_dropped() {
    let (m, rows) = fixture();
    let (slots, shared) = (leaked(), Arc::new(TapShared::default()));
    let (c, held) = begin_click(slots, &shared, &m, click(None, Btn::Primary, Some(at(320.0, 200.0)))).unwrap();
    assert_eq!(c.result["widget"], row_at(1));
    assert_eq!(c.result["row"], u32::from(rows[1].index()));
    assert_eq!(c.result["button"], "primary");
    assert!(slots.held(Mouse, Button::Primary));
    assert_eq!(slots.pos(Mouse), Some(at(320.0, 200.0)));
    drop(held);
    assert!(!slots.held(Mouse, Button::Primary));
}

#[test]
fn a_secondary_click_needs_a_menu_and_no_widget() {
    let (m, _) = fixture();
    let (slots, shared) = (leaked(), Arc::new(TapShared::default()));
    let (c, _held) = begin_click(slots, &shared, &m, click(None, Btn::Secondary, None)).unwrap();
    assert!(c.result["widget"].is_null());
    assert_eq!(c.result["button"], "secondary");
    assert!(slots.held(Mouse, Button::Secondary));
    let empty = guest_layout::testing::FakeGuest::new();
    let e = begin_click(slots, &shared, &empty, click(None, Btn::Secondary, None)).err().unwrap();
    assert_eq!(e.code, code::UNAVAILABLE);
}

#[test]
fn a_click_while_input_is_in_flight_is_busy() {
    let (m, _) = fixture();
    let (slots, shared) = (leaked(), Arc::new(TapShared::default()));
    let mut tap = tap_on(&shared);
    tap.feed(PointerInput { scroll: -1, ..Default::default() });
    tap.read(&m);
    assert!(shared.pending());
    let e = begin_click(slots, &shared, &m, click(None, Btn::Secondary, None)).err().unwrap();
    assert_eq!(e.code, code::BUSY);
}

/// A tap reporting to `shared`, fed by hand.
struct Fed {
    tap: crate::pointer_tap::PointerTap,
    input: Arc<std::sync::Mutex<Option<PointerInput>>>,
}

struct Src(Arc<std::sync::Mutex<Option<PointerInput>>>);

impl crate::pointer_tap::PointerSource for Src {
    fn read(&mut self) -> Option<PointerInput> {
        self.0.lock().unwrap().take()
    }
    fn output(&self) -> (u32, u32) {
        (640, 480)
    }
    fn publish_menu_up(&mut self, _: bool) {}
}

fn tap_on(shared: &Arc<TapShared>) -> Fed {
    let input = Arc::new(std::sync::Mutex::new(None));
    let tap = crate::pointer_tap::PointerTap::with_clock(None, Box::new(Src(input.clone())), Box::new(|| 0))
        .with_shared(shared.clone());
    Fed { tap, input }
}

impl Fed {
    fn feed(&self, i: PointerInput) {
        *self.input.lock().unwrap() = Some(i);
    }
    fn read(&mut self, m: &guest_layout::testing::FakeGuest) -> u16 {
        self.tap.bits(m)
    }
}

#[test]
fn a_click_is_answered_after_the_tap_has_pressed_and_released_a() {
    let (m, _) = fixture();
    let (slots, shared) = (leaked(), Arc::new(TapShared::default()));
    // Row 0 is focused; click it.
    let (c, _held) = begin_click(slots, &shared, &m, click(None, Btn::Primary, Some(at(320.0, 160.0)))).unwrap();
    assert!(c.poll().is_none(), "the tap has not read the press");
    let mut tap = tap_on(&shared);
    tap.feed(PointerInput { pos: Some(at(320.0, 160.0)), moved: true, primary_edge: Some(true), ..Default::default() });
    assert_eq!(tap.read(&m), 0x1000, "A");
    assert!(c.poll().is_none(), "A is still held");
    tap.read(&m);
    let done = c.poll().expect("released");
    assert_eq!(done["delivered"], true);
    assert_eq!(done["widget"], row_at(0));
}

#[test]
fn a_click_the_tap_drops_is_answered_not_delivered() {
    let (m, _) = fixture();
    let (slots, shared) = (leaked(), Arc::new(TapShared::default()));
    // The tab-less button is off the d-pad's reach once the focus stops
    // moving: aim at the button, whose step does not move the focus.
    let (c, _held) = begin_click(slots, &shared, &m, click(None, Btn::Primary, Some(at(500.0, 150.0)))).unwrap();
    let mut tap = tap_on(&shared);
    tap.feed(PointerInput { pos: Some(at(500.0, 150.0)), moved: true, primary_edge: Some(true), ..Default::default() });
    let mut answer = None;
    for _ in 0..64 {
        tap.read(&m);
        if let Some(a) = c.poll() {
            answer = Some(a);
            break;
        }
    }
    let a = answer.expect("answered");
    assert_eq!(a["delivered"], false);
    assert!(a["reason"].is_string());
}
