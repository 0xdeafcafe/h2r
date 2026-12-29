//! Short notices share the kit's dismissible toast in one anchored stack.
//! Hover pauses the stack so nothing moves out from under the pointer.
use std::cell::RefCell;
use std::time::Duration;

use dear_imgui_rs::{StyleVar, Ui, WindowFlags};
use timeline::host_clock::Instant;

use super::kit::feedback::{self, Level, ToastHit};
use super::kit::tokens::space;
use super::kit::{anchored, tips, words};

const LIFE: Duration = Duration::from_millis(1600);
const STAYS: Duration = Duration::from_secs(8);
const MAX_SHOWN: usize = 3;

struct Notice {
    text: String,
    remaining: Duration,
    last: Instant,
}

impl Notice {
    fn tick(&mut self, now: Instant, held: bool) -> bool {
        if !held {
            self.remaining = self.remaining.saturating_sub(now.duration_since(self.last));
        }
        self.last = now;
        !self.remaining.is_zero()
    }
}

thread_local! {
    static NOTICES: RefCell<Vec<Notice>> = const { RefCell::new(Vec::new()) };
}

/// Show a short acknowledgement.
pub fn push(text: impl Into<String>) {
    put(text.into(), LIFE);
}

/// Give somebody returning to the window longer to read the result.
pub fn stay(text: impl Into<String>) {
    put(text.into(), STAYS);
}

fn put(text: String, life: Duration) {
    NOTICES.with_borrow_mut(|stack| {
        stack.retain(|n| n.text != text);
        if stack.len() == MAX_SHOWN {
            stack.remove(0);
        }
        stack.push(Notice { text, remaining: life, last: Instant::now() });
    });
}

pub fn draw(ui: &Ui) {
    if NOTICES.with_borrow(Vec::is_empty) {
        return;
    }
    let flags = WindowFlags::NO_DECORATION
        | WindowFlags::NO_BACKGROUND
        | WindowFlags::NO_FOCUS_ON_APPEARING
        | WindowFlags::ALWAYS_AUTO_RESIZE;
    let _pad = ui.push_style_var(StyleVar::WindowPadding([space::icon(), 0.0]));
    anchored::toast_window(ui, "##studio-toast", flags).build(|| {
        let now = Instant::now();
        let held = ui.is_window_hovered();
        let width = (anchored::Host::main(ui).size[0] - 2.0 * anchored::TOAST_OFFSET[0] - 80.0).clamp(1.0, 440.0);
        NOTICES.with_borrow_mut(|stack| {
            stack.retain_mut(|notice| {
                if !notice.tick(now, held) {
                    return false;
                }
                let _id = ui.push_id(notice.text.as_str());
                let plain = crate::plain::shown(&notice.text);
                let line = plain.split_whitespace().collect::<Vec<_>>().join(" ");
                let shown = words::fit(ui, &line, width);
                let mut hit = None;
                ui.group(|| {
                    hit = feedback::toast(ui, "notice", Level::Info, &shown, "", "", f32::INFINITY);
                });
                if shown != line && ui.is_item_hovered() {
                    tips::tooltip_data_now(ui, &words::wrap_lines(ui, &line, width));
                }
                hit != Some(ToastHit::Close)
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading_a_notice_preserves_its_remaining_time() {
        let start = Instant::now();
        let mut notice = Notice { text: "Copied".into(), remaining: LIFE, last: start };
        assert!(notice.tick(start + LIFE / 2, false));
        assert!(notice.tick(start + STAYS, true));
        assert_eq!(notice.remaining, LIFE / 2);
        assert!(!notice.tick(start + STAYS + LIFE / 2, false));
    }

    #[test]
    fn a_repeated_notice_has_one_close_button_and_dismisses() {
        use crate::headless::{Headless, ONE_CONTEXT};
        use crate::script::{Button, Step};

        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1024.0, 700.0], 1.0).unwrap();
        let mut app = crate::app::App::new();
        stay("Copied");
        stay("Copied");
        h.frames(&mut app, 3).unwrap();
        assert_eq!(NOTICES.with_borrow(Vec::len), 1);
        let close = "##studio-toast>##notice-close";
        h.step(&mut app, &Step::Click(close.into(), Button::Left)).unwrap();
        assert!(NOTICES.with_borrow(Vec::is_empty));
        assert!(h.scene.find(close).is_err());
    }
}
