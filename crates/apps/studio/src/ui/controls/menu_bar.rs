//! Menus that act as one bar (docs/apps/studio/design-standards.md,
//! "Menus"): once any menu of a bar is open, the pointer over a sibling
//! opens that one instead, and Left and Right step to the neighbour.
//!
//! A bar's drawing code holds a [`Bar`] while it draws its menus. Every
//! [`super::menu`] drawn meanwhile (and the session pill, through
//! [`visit`]) is a member of the bar named by the window being built. A
//! member reports itself here after its button is drawn; this keeps the
//! members of the last frame, in draw order, and says whether the member
//! being drawn must open now.

use std::cell::{Cell, RefCell};

use dear_imgui_rs::{ItemHoveredFlags, Key, Ui};

/// One menu a bar drew.
#[derive(Clone)]
struct Member {
    window: String,
    list: String,
    open: bool,
}

#[derive(Default)]
struct State {
    frame: usize,
    now: Vec<Member>,
    last: Vec<Member>,
    /// The menu Left or Right chose, to open when its button is drawn.
    next: Option<String>,
    /// A stationary pointer must not reopen its menu after a keyboard move.
    keyboard_at: Option<[f32; 2]>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    static BARS: Cell<usize> = const { Cell::new(0) };
}

/// Alive while a bar draws its menus.
pub struct Bar(());

impl Bar {
    pub fn begin() -> Bar {
        BARS.with(|b| b.set(b.get() + 1));
        Bar(())
    }
}

impl Drop for Bar {
    fn drop(&mut self) {
        BARS.with(|b| b.set(b.get().saturating_sub(1)));
    }
}

/// A menu's button was drawn: `list` is its popup's id, `hovered` whether
/// the pointer is over the button (also while a popup is open) and `open`
/// whether its list is open. Whether it must be opened now.
pub fn visit(ui: &Ui, list: &str, hovered: bool, open: bool) -> bool {
    if BARS.with(Cell::get) == 0 {
        return false;
    }
    let window = crate::probe::current_window();
    STATE.with(|s| {
        let s = &mut *s.borrow_mut();
        let frame = ui.frame_count();
        if s.frame != frame {
            s.last = if frame == s.frame + 1 { std::mem::take(&mut s.now) } else { Vec::new() };
            s.now.clear();
            s.frame = frame;
            if s.keyboard_at != Some(ui.io().mouse_pos()) || s.last.is_empty() {
                s.keyboard_at = None;
            }
        }
        s.now.push(Member { window: window.clone(), list: list.to_owned(), open });
        let siblings: Vec<&Member> = s.last.iter().filter(|m| m.window == window).collect();
        if open && !ui.io().want_text_input() {
            let step = if ui.is_key_pressed(Key::RightArrow) {
                Some(1)
            } else if ui.is_key_pressed(Key::LeftArrow) {
                Some(siblings.len().saturating_sub(1))
            } else {
                None
            };
            if let (Some(step), Some(at)) = (step, siblings.iter().position(|m| m.list == list)) {
                if siblings.len() > 1 {
                    s.next = Some(siblings[(at + step) % siblings.len()].list.clone());
                    s.keyboard_at = Some(ui.io().mouse_pos());
                }
            }
        }
        if s.next.as_deref() == Some(list) {
            s.next = None;
            return !open;
        }
        !open && hovered && s.keyboard_at.is_none() && siblings.iter().any(|m| m.open && m.list != list)
    })
}

/// Whether the last item is under the pointer, even with a popup open.
pub fn hovered(ui: &Ui) -> bool {
    ui.is_item_hovered_with_flags(ItemHoveredFlags::ALLOW_WHEN_BLOCKED_BY_POPUP)
}
