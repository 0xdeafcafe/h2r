use super::*;

#[test]
fn head_body_and_foot_follow_the_sheet() {
    let viewport = [1200.0, 900.0];
    assert_eq!(layout(viewport, Frame::Standard), Layout { width: 480.0, head: 32.0, body_max: 788.0, foot: 48.0 });
    assert_eq!(layout(viewport, Frame::New).width, 672.0);
    assert_eq!(layout(viewport, Frame::Open).width, 760.0);
    assert_eq!(layout(viewport, Frame::Command(200)), Layout { width: 860.0, head: 0.0, body_max: 520.0, foot: 0.0 });
    assert!(layout(viewport, Frame::Command(2)).body_max < 160.0);
    assert_eq!(layout(viewport, Frame::Report), Layout { width: 560.0, head: 28.0, body_max: 791.0, foot: 49.0 });
    assert_eq!(size::dialog_inset(), 16.0);
    assert_eq!((size::dialog_min_button(), size::dialog_control()), (80.0, 24.0));
    for frame in [Frame::New, Frame::Open, Frame::Report] {
        assert_eq!(frame.body_top(), 12.0);
    }
}

#[test]
fn one_three_and_fifty_rows_fit_then_scroll() {
    assert_eq!(list_height(1, false), 32.0);
    assert_eq!(list_height(3, false), 88.0);
    assert_eq!(list_height(3, true), 96.0);
    assert_eq!(list_height(50, false), 256.0);
}

#[test]
fn narrow_windows_shrink_both_widths_and_only_the_body() {
    for frame in [Frame::Standard, Frame::New, Frame::Open, Frame::Preview] {
        assert_eq!(layout([340.0, 240.0], frame), Layout { width: 308.0, head: 32.0, body_max: 128.0, foot: 48.0 });
    }
}

#[test]
fn arrows_stop_at_the_ends_and_a_child_list_owns_return() {
    assert_eq!(moved(1, 3, true, false), 2);
    assert_eq!(moved(2, 3, true, false), 2);
    assert_eq!(moved(0, 3, false, true), 0);
    assert_eq!(moved(1, 0, true, false), 0);
    assert_eq!(answer(false, None, true, true, true), None);
    assert_eq!(answer(false, None, true, true, false), Some(Foot::Does));
    assert_eq!(answer(true, None, true, true, false), Some(Foot::Leaves));
}

#[test]
fn an_off_button_cannot_submit() {
    let off = Button::new("go", "Make", "Makes the package").off(Some("Name the package"));
    assert!(!off.foot().enabled());
    assert_eq!(answer(false, None, off.enabled(), true, false), None);
}

#[test]
fn confirmation_and_destructive_dialog_layout_audit() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::theme::Theme;
    use crate::ui::kit;
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for palette in [Theme::Dark, Theme::Light] {
        let _shot = theme::photograph(palette);
        for width in [1000.0, 1440.0] {
            let size = [width, 800.0];
            let Ok(mut h) = Headless::new(size, 1.0) else { return };
            for danger in [false, true] {
                let mut want = true;
                let verb = if danger { "Replace" } else { "Save" };
                for _ in 0..4 {
                    h.draw(|ui| {
                        kit::begin_frame(ui);
                        ui.window("Confirm host").build(|| {
                            Dialog::new("Package###confirm-package").show(ui, &mut want, |d| {
                                d.body(|| d.ask(&format!("{verb} the package?"), "History keeps the last copy."));
                                let discard = (!danger).then(|| Button::new("discard", "Discard", "Drops these changes").tone(Tone::Danger));
                                d.actions("confirm", verb, danger, None, discard).is_some()
                            });
                        });
                        kit::end_frame(ui);
                    }).unwrap();
                }
                kit::audit::forms().assert_aligned();
                let ok = h.scene.find("###confirm-ok").unwrap().0;
                let cancel = h.scene.find("###confirm-cancel").unwrap().0;
                assert_eq!([ok[1], ok[3]], [cancel[1], cancel[3]]);
                assert_eq!(ok[3] - ok[1], size::dialog_control());
                assert!(ok[2] < cancel[0]);
                if !danger {
                    let discard = h.scene.find("###discard").unwrap().0;
                    assert_eq!([ok[1], ok[3]], [discard[1], discard[3]]);
                    assert!(ok[2] < discard[0] && discard[2] < cancel[0]);
                }
                let issues: Vec<_> = crate::layout_check::check(&h.scene.items, &h.scene.windows, size)
                    .into_iter().chain(crate::layout_check::check_items(&h.scene.items, &h.scene.windows))
                    .filter(|f| f.window.contains("###confirm-package")).collect();
                assert!(issues.is_empty(), "{palette:?} {width} {verb}: {issues:?}");
            }
        }
    }
}

#[cfg(feature = "native")]
#[test]
fn escape_returns_focus_to_the_opener_after_tabbing_in_the_dialog() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::ui::kit;
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([500.0, 360.0], 1.0) else { return };
    let mut want = false;
    let mut query = String::new();
    let mut frame = |h: &mut Headless, seed: bool, open: bool| {
        let mut opener = 0;
        let mut focused = 0;
        want |= open;
        h.draw(|ui| {
            kit::begin_frame(ui);
            ui.window("Host###dialog-host").build(|| {
                opener = Row::new("pick", "Pick").list().show(ui).at.id;
                if seed {
                    kit::keys::take();
                    // SAFETY: the last item belongs to the current test window.
                    unsafe { sys::igSetFocusID(opener, sys::igGetCurrentWindow()) };
                }
                Dialog::new("Pick###dialog-test").show(ui, &mut want, |d| {
                    d.body(|| {
                        d.search("search", "Find", &mut query);
                        ui.dummy([1.0, 800.0]);
                    });
                    d.action("item", "Use it", false, None).is_some()
                });
            });
            kit::end_frame(ui);
            focused = kit::touch::roll::focused();
        }).unwrap();
        (opener, focused, want)
    };
    frame(&mut h, false, false);
    frame(&mut h, true, false);
    frame(&mut h, false, true);
    frame(&mut h, false, false);
    h.hold(Key::Tab, true);
    frame(&mut h, false, false);
    h.hold(Key::Tab, false);
    let (id, on, up) = frame(&mut h, false, false);
    assert!(up && id != on);
    h.hold(Key::Escape, true);
    assert_eq!(frame(&mut h, false, false), (id, id, false));
}

#[cfg(feature = "native")]
#[test]
fn dismissing_a_nested_picker_keeps_the_decision_dialog_and_its_inset() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::ui::kit;

    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([500.0, 360.0], 1.0) else { return };
    let (mut parent, mut child) = (true, true);
    let mut picked = None;
    let mut drew = 0;
    for frame in 0..8 {
        match frame {
            3 => h.hold(Key::DownArrow, true),
            4 => h.hold(Key::DownArrow, false),
            5 => h.hold(Key::Enter, true),
            6 => h.hold(Key::Enter, false),
            7 => h.hold(Key::Escape, true),
            _ => {}
        }
        h.draw(|ui| {
            kit::begin_frame(ui);
            ui.window("Host###nested-test").build(|| {
                Dialog::new("Edit target###test-target").show(ui, &mut parent, |outer| {
                    let origin = ui.window_pos();
                    let font = ui.current_font();
                    outer.body(|| {
                        let at = ui.cursor_screen_pos();
                        if frame >= 3 {
                            assert_eq!(at, [origin[0] + 16.0, origin[1] + 32.0 + 8.0]);
                            assert_eq!(ui.window_size(), [468.0, 248.0]);
                            assert!(ui.scroll_max_y() > 0.0);
                        }
                        Dialog::new("Choose###test-picker").show(ui, &mut child, |inner| {
                            let selected = inner.body(|| {
                                let at = inner.selection(3);
                                inner.list("##choices", 3, false, || {
                                    for (i, label) in ["One", "Two", "Three"].into_iter().enumerate() {
                                        inner.pick(Row::new(label, label), i == at);
                                    }
                                });
                                at
                            });
                            let choice = inner.action("pick", "Pick", false, None);
                            if choice == Some(true) { picked = Some(selected); }
                            choice.is_some()
                        });
                        assert_eq!(ui.cursor_screen_pos(), at);
                        assert_eq!(ui.current_font(), font);
                        ui.dummy([1.0, 800.0]);
                        drew += 1;
                    });
                    if frame >= 3 {
                        assert_eq!(ui.cursor_screen_pos()[1], origin[1] + 328.0 - 48.0);
                    }
                    let action = outer.action("edit", "Save", false, None);
                    assert_ne!(action, Some(true), "Return belongs to the child");
                    action.is_some()
                });
            });
            kit::end_frame(ui);
        }).unwrap();
        assert_eq!(parent, frame < 7);
        assert_eq!(child, frame < 5);
    }
    assert_eq!(picked, Some(1));
    assert_eq!(drew, 8);
}
