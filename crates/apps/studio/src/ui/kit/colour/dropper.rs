//! The eyedropper: while it is up nothing in the window takes the pointer,
//! and a loupe beside it shows the points under it, their colour and what
//! they are part of. Letting a press go takes the colour, a drag the middle
//! colour of the square it went over, for the field
//! whose picker is open, else for Recent and the clipboard. Escape or a
//! right click puts it away.
//!
//! It reads the window as it was drawn, so anything in it can be read, the
//! World's picture included. The frame loop asks [`wants`] once the window
//! has been laid out, draws that frame into a picture it can read back
//! instead of on the screen, and hands it to [`give`].

use std::cell::RefCell;

use dear_imgui_rs::{Condition, Key, MouseButton, Ui, WindowFlags, sys};

use super::picker;
use super::swatches;
use super::value::Colour;
use crate::theme;
use crate::ui::interact;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, line, text};

/// Its row in the shortcut table.
pub(crate) const KEYS: &str = "Eyedropper: a colour from anything in the window";
pub(crate) const KEY: Bound = Bound::Panel(KEYS);

/// How old a picture of the window can be before another is taken.
const FRESH: f64 = 0.3;
/// The loupe: this many points across, each this big.
const ACROSS: i32 = 13;
const EACH: f32 = 9.0;

/// The window as it was drawn.
struct Still {
    rgba: Vec<u8>,
    size: [u32; 2],
    at: f64,
}

/// A press that goes this far takes a square, and one that does not a dot.
const DRAG: f32 = 4.0;

/// The corners of the square dragged from `from` towards `to`, as long each
/// way as the longer of the two.
fn square(from: [f32; 2], to: [f32; 2]) -> Option<[[f32; 2]; 2]> {
    let by = [to[0] - from[0], to[1] - from[1]];
    let side = by[0].abs().max(by[1].abs());
    (side >= DRAG).then(|| {
        let far = [0, 1].map(|i| from[i] + side.copysign(by[i]));
        [[0, 1].map(|i| from[i].min(far[i])), [0, 1].map(|i| from[i].max(far[i]))]
    })
}

/// What the pointer is over: its window, and the smallest named part there.
#[derive(Default)]
struct Over {
    window: usize,
    title: String,
    part: Option<(f32, String)>,
}

#[derive(Default)]
struct Up {
    /// A frame began with it up: `end` has something to put back.
    begun: bool,
    still: Option<Still>,
    /// This frame is drawn for [`give`].
    wants: bool,
    /// The left button went down since it came up.
    pressed: bool,
    /// Where it went down: a drag from there takes a square.
    from: [f32; 2],
    released: bool,
    gone: bool,
    pointer: [f32; 2],
    down: [bool; 5],
    now: f64,
    over: Over,
}

thread_local! {
    static UP: RefCell<Option<Up>> = const { RefCell::new(None) };
    /// What the last colour taken was, to say.
    static SAID: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The frame loop can read the window back.
    static READS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The frame loop says it calls [`give`].
pub(crate) fn can_read() {
    READS.set(true);
}

/// Why there is no eyedropper here.
pub(crate) fn why_not() -> Option<&'static str> {
    (!READS.get()).then_some("The window cannot be read back here")
}

pub(crate) fn on() -> bool {
    UP.with(|u| u.borrow().is_some())
}

/// Bring it up.
pub(crate) fn start() {
    if why_not().is_none() {
        UP.with(|u| *u.borrow_mut() = Some(Up::default()));
    }
}

/// What was taken last, once: `#8AB4D0, pale blue, from World`.
pub(crate) fn said() -> Option<String> {
    SAID.with(|s| s.borrow_mut().take())
}

/// This frame is to be drawn into a picture and handed to [`give`].
pub(crate) fn wants() -> bool {
    UP.with(|u| u.borrow().as_ref().is_some_and(|u| u.wants))
}

/// The picture [`wants`] asked for could not be read.
pub(crate) fn give_up(why: &str) {
    UP.with(|u| *u.borrow_mut() = None);
    SAID.with(|s| *s.borrow_mut() = Some(format!("The window's colours could not be read: {why}")));
}

/// Its key was pressed: Shift+I, while nothing is typed in.
pub(crate) fn key(ui: &Ui) -> bool {
    let io = ui.io();
    let others = io.key_super() || io.key_ctrl() || io.key_alt() || io.want_text_input();
    io.key_shift() && !others && ui.is_key_pressed_with_repeat(Key::I, false)
}

/// The window's own points as red, green, blue and alpha bytes, as the
/// display is sent them.
pub(crate) fn give(rgba: Vec<u8>, size: [u32; 2]) {
    UP.with(|u| {
        if let Some(u) = u.borrow_mut().as_mut() {
            u.still = Some(Still { rgba, size, at: u.now });
        }
    });
}

impl Still {
    /// The dot at `at` points of a window `display` points big.
    fn dot(&self, at: [f32; 2], display: [f32; 2]) -> [i32; 2] {
        [0, 1].map(|i| (at[i] * self.size[i] as f32 / display[i].max(1.0)).floor() as i32)
    }

    fn read(&self, [x, y]: [i32; 2]) -> Option<Colour> {
        let ([x, y], [w, h]) = ([u32::try_from(x).ok()?, u32::try_from(y).ok()?], self.size);
        if x >= w || y >= h {
            return None;
        }
        let at = (y as usize * w as usize + x as usize) * 4;
        let rgb = self.rgba.get(at..at + 3)?;
        Some(Colour::plain([0, 1, 2].map(|i| f32::from(rgb[i]) / 255.0)))
    }

    /// The middle colour of the dots from one corner to the other.
    fn middle(&self, a: [i32; 2], b: [i32; 2]) -> Option<Colour> {
        let last = self.size.map(|n| n as i32 - 1);
        let ends = |i: usize| (a[i].min(b[i]).max(0), a[i].max(b[i]).min(last[i]));
        let ((left, right), (top, bottom)) = (ends(0), ends(1));
        let (mut sum, mut count) = ([0.0f64; 3], 0.0);
        for c in (top..=bottom).flat_map(|y| (left..=right).map(move |x| [x, y])).filter_map(|at| self.read(at)) {
            sum = [0, 1, 2].map(|i| sum[i] + f64::from(c.shown[i]));
            count += 1.0;
        }
        (count > 0.0).then(|| Colour::plain(sum.map(|s| (s / count) as f32)))
    }
}

/// The part of a window's or a part's label that is read.
fn title(label: &str) -> &str {
    label.split("##").next().unwrap_or("").trim_end_matches('/').trim()
}

/// Before the window's first part draws: take the pointer and Escape from
/// all of them.
pub(super) fn begin(ui: &Ui) {
    UP.with(|u| {
        let mut u = u.borrow_mut();
        let Some(u) = u.as_mut() else { return };
        u.begun = true;
        u.now = ui.time();
        u.pointer = ui.io().mouse_pos();
        if ui.is_mouse_clicked(MouseButton::Left) {
            (u.pressed, u.from) = (true, u.pointer);
        }
        u.released = u.pressed && ui.is_mouse_released(MouseButton::Left);
        u.gone = ui.is_key_pressed(Key::Escape) || ui.is_mouse_clicked(MouseButton::Right);
        let stale = u.still.as_ref().is_none_or(|s| u.now - s.at > FRESH);
        u.wants = stale && !u.gone && !u.released;
        u.over = Over::default();
        // SAFETY: edits the current context and its IO on the UI thread,
        // inside a frame. What is cleared is worked out again as the next
        // frame begins, but for the pointer's place and what is held, which
        // [`end`] puts back.
        unsafe {
            let ctx = &mut *sys::igGetCurrentContext();
            if !ctx.HoveredWindow.is_null() {
                let window = &*ctx.HoveredWindow;
                let root = if window.RootWindow.is_null() { ctx.HoveredWindow } else { window.RootWindow };
                let name = |w: *mut sys::ImGuiWindow| std::ffi::CStr::from_ptr((*w).Name).to_string_lossy().into_owned();
                u.over.window = root as usize;
                u.over.title = title(&name(root)).to_owned();
            }
            (ctx.HoveredWindow, ctx.HoveredWindowUnderMovingWindow) = (std::ptr::null_mut(), std::ptr::null_mut());
            let io = &mut *sys::igGetIO_Nil();
            u.down = io.MouseDown;
            (io.MouseDown, io.MouseClicked, io.MouseReleased, io.MouseDoubleClicked) = ([false; 5], [false; 5], [false; 5], [false; 5]);
            (io.MouseWheel, io.MouseWheelH) = (0.0, 0.0);
            io.MousePos = sys::ImVec2_c { x: -f32::MAX, y: -f32::MAX };
            sys::igSetKeyOwner(Key::Escape as sys::ImGuiKey, 1, sys::ImGuiInputFlags_LockThisFrame as sys::ImGuiInputFlags);
        }
        crate::perf::keep_drawing("eyedropper");
    });
}

/// A part drew at `min`..`max` with this name (`tips::offer`): the
/// smallest one under the pointer names what is there.
pub(in crate::ui::kit) fn passes(name: &str, min: [f32; 2], max: [f32; 2]) {
    UP.with(|u| {
        let mut u = u.borrow_mut();
        let Some(u) = u.as_mut() else { return };
        let [x, y] = u.pointer;
        let size = (max[0] - min[0]) * (max[1] - min[1]);
        let under = x >= min[0] && x < max[0] && y >= min[1] && y < max[1];
        if name.is_empty() || !under || u.over.part.as_ref().is_some_and(|(s, _)| *s <= size) {
            return;
        }
        // SAFETY: reads the window being drawn on the UI thread's context.
        let root = unsafe {
            let window = sys::igGetCurrentWindow();
            if window.is_null() || (*window).RootWindow.is_null() { window } else { (*window).RootWindow }
        };
        if root as usize == u.over.window {
            u.over.part = Some((size, name.to_owned()));
        }
    });
}

impl Over {
    /// `Armour colour, in Properties`, `World`.
    fn says(&self) -> String {
        match (&self.part, self.title.as_str()) {
            (Some((_, part)), "") => part.clone(),
            (Some((_, part)), title) if part == title => part.clone(),
            (Some((_, part)), title) => format!("{part}, in {title}"),
            (None, "") => "the window".into(),
            (None, title) => title.to_owned(),
        }
    }
}

/// After the window's last part: put the pointer back, draw the loupe, and
/// take the colour once the press is let go.
pub(super) fn end(ui: &Ui) {
    let Some(mut up) = UP.with(|u| u.borrow_mut().take()) else { return };
    if !up.begun {
        UP.with(|u| *u.borrow_mut() = Some(up));
        return;
    }
    // SAFETY: puts back what `begin` took, on the UI thread's IO. Dear
    // ImGui keeps both from one frame to the next.
    unsafe {
        let io = &mut *sys::igGetIO_Nil();
        io.MousePos = sys::ImVec2_c { x: up.pointer[0], y: up.pointer[1] };
        io.MouseDown = up.down;
    }
    if up.gone {
        return;
    }
    let display = ui.io().display_size();
    let dragged = up.pressed.then(|| square(up.from, up.pointer)).flatten();
    let c = up.still.as_ref().and_then(|s| match dragged {
        Some([a, b]) => s.middle(s.dot(a, display), s.dot(b, display)),
        None => s.read(s.dot(up.pointer, display)),
    });
    if up.released {
        let Some(c) = c else { return };
        let from = up.over.says();
        let what = format!("{}, {}, from {from}", c.hex(), c.name());
        SAID.with(|s| {
            *s.borrow_mut() = Some(if picker::give(ui, c) {
                what
            } else {
                interact::set_system_text(ui, &c.hex());
                format!("{what}. It is copied, and first in Recent")
            });
        });
        swatches::used(c);
        return;
    }
    if !up.wants {
        loupe(ui, &up, c, dragged, display);
    }
    up.released = false;
    // `start` can have been pressed again: that is the same one.
    UP.with(|u| *u.borrow_mut() = Some(up));
}

fn loupe(ui: &Ui, up: &Up, c: Option<Colour>, dragged: Option<[[f32; 2]; 2]>, display: [f32; 2]) {
    let Some(still) = &up.still else { return };
    if let Some([a, b]) = dragged {
        let dl = ui.get_foreground_draw_list();
        for (out, ink) in [(1.0, t::BLACK), (0.0, t::MARK)] {
            dl.add_rect([a[0] - out, a[1] - out], [b[0] + out, b[1] + out], theme::ink(ink)).build();
        }
    }
    let side = ACROSS as f32 * EACH;
    let words = c.map_or_else(String::new, |c| format!("{}  {}", c.hex(), c.name()));
    let from = up.over.says();
    let wide = [&words, &from].into_iter().map(|w| ui.calc_text_size(w)[0]).fold(side, f32::max).min(320.0).ceil();
    let tall = side + 2.0 * size::row() + 2.0 * space::icon();
    let [x, y] = up.pointer;
    let place = |at: f32, long: f32, room: f32| if at + 20.0 + long + 2.0 * space::edge() > room { at - 20.0 - long - 2.0 * space::edge() } else { at + 20.0 };
    let flags = WindowFlags::NO_DECORATION | WindowFlags::NO_INPUTS | WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::NO_SAVED_SETTINGS;
    let style = crate::ui::kit::popup_anchor::style(ui);
    ui.window("##kit-eyedropper").flags(flags).position([place(x, wide, display[0]), place(y, tall, display[1])], Condition::Always).build(|| {
        // SAFETY: lifts the window being drawn over the popups.
        unsafe { sys::igBringWindowToDisplayFront(sys::igGetCurrentWindow()) };
        let [left, top] = ui.cursor_screen_pos();
        let dl = theme::paint();
        let [dx, dy] = still.dot(up.pointer, display);
        fill(&dl, [left, top], [left + side, top + side], t::WELL);
        for (row, col) in (0..ACROSS).flat_map(|r| (0..ACROSS).map(move |c| (r, c))) {
            let half = ACROSS / 2;
            if let Some(c) = still.read([dx + col - half, dy + row - half]) {
                let at = [left + col as f32 * EACH, top + row as f32 * EACH];
                dl.add_rect(at, [at[0] + EACH, at[1] + EACH], c.ink()).filled(true).build();
            }
        }
        line(&dl, [left, top], [left + side, top + side], t::LINE);
        let middle = [left + (ACROSS / 2) as f32 * EACH, top + (ACROSS / 2) as f32 * EACH];
        line(&dl, [middle[0] - 2.0, middle[1] - 2.0], [middle[0] + EACH + 2.0, middle[1] + EACH + 2.0], t::BLACK);
        line(&dl, [middle[0] - 1.0, middle[1] - 1.0], [middle[0] + EACH + 1.0, middle[1] + EACH + 1.0], t::MARK);
        let foot = top + side + space::icon();
        text(ui, &dl, left, foot, size::row(), wide, t::TEXT, &words);
        text(ui, &dl, left, foot + size::row(), size::row(), wide, t::DIM, &from);
        ui.dummy([wide, tall]);
    });
    drop(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn still() -> Still {
        // Four dots: red, green, then blue and a half grey.
        Still { rgba: vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 128, 128, 128, 0], size: [2, 2], at: 0.0 }
    }

    #[test]
    fn a_dot_is_read_under_the_pointer() {
        let s = still();
        // A window 1 point big drawn at two dots a point.
        let at = |x, y| s.read(s.dot([x, y], [1.0, 1.0])).map(Colour::hex);
        assert_eq!(at(0.1, 0.1).as_deref(), Some("#FF0000"));
        assert_eq!(at(0.6, 0.1).as_deref(), Some("#00FF00"));
        assert_eq!(at(0.1, 0.9).as_deref(), Some("#0000FF"));
        assert_eq!(at(0.6, 0.9).as_deref(), Some("#808080"), "how much there is of a dot is not the window's");
        assert_eq!((at(-0.1, 0.5), at(1.0, 0.5)), (None, None), "outside there is nothing");
    }

    #[test]
    fn a_drag_takes_the_middle_colour_of_a_square() {
        let s = still();
        let hex = |a, b| s.middle(a, b).map(Colour::hex);
        assert_eq!(hex([0, 0], [1, 0]).as_deref(), Some("#808000"), "red and green");
        assert_eq!(hex([1, 0], [-5, 0]).as_deref(), Some("#808000"), "what is off the window is left out");
        assert_eq!(hex([4, 4], [6, 6]), None);
        assert_eq!(square([10.0, 10.0], [12.0, 11.0]), None, "a click");
        assert_eq!(square([10.0, 10.0], [4.0, 30.0]), Some([[-10.0, 10.0], [10.0, 30.0]]));
    }

    #[test]
    fn what_is_under_the_pointer_is_said_in_words() {
        assert_eq!(title("World###level-view"), "World");
        assert_eq!(title("##side-head"), "");
        let over = |title: &str, part: Option<&str>| Over { window: 1, title: title.into(), part: part.map(|p| (1.0, p.into())) }.says();
        assert_eq!(over("World", None), "World");
        assert_eq!(over("Properties", Some("Armour colour")), "Armour colour, in Properties");
        assert_eq!(over("", Some("Armour colour")), "Armour colour");
        assert_eq!(over("", None), "the window");
    }
}
