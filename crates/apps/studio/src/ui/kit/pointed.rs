//! What the last frame drew that can be pointed at: every part that offers
//! a tip ([`super::tips`]), with its name and place, and which of them was
//! pressed or typed in (docs/apps/studio/spark.md, "What is on screen").

use std::cell::RefCell;
use std::ffi::CString;

use dear_imgui_rs::sys;
use spark_guide::look::{self, Control};

#[derive(Default)]
struct Seen {
    now: Vec<Control>,
    pressed: Option<u32>,
    typed: Option<u32>,
    /// The whole names of their windows, to scroll one ([`bring`]).
    windows: Vec<(u32, String)>,
}

/// A whole frame's controls, named.
#[derive(Default)]
pub(crate) struct Screen {
    pub controls: Vec<Control>,
    pub pressed: Option<Control>,
    pub typed: Option<Control>,
}

thread_local! {
    static SEEN: RefCell<Seen> = RefCell::default();
}

/// The last item is the part `name`, over `min`..`max`.
pub(super) fn saw(name: &str, does: &str, off: Option<String>, min: [f32; 2], max: [f32; 2]) {
    if name.is_empty() || super::touch::posed().is_some() {
        return;
    }
    // SAFETY: reads the last item's state on the UI thread's context.
    let (key, visible, let_go, edited, hovered) = unsafe {
        (sys::igGetItemID(), sys::igIsItemVisible(), sys::igIsItemDeactivated(), sys::igIsItemDeactivatedAfterEdit(), sys::igIsItemHovered(0))
    };
    let window = crate::probe::current_window();
    // Guilty Spark's own box is not something he points at.
    if window.starts_with(super::spark::WINDOW) {
        return;
    }
    // SAFETY: as above. A press by mouse ends over the part; one by the
    // keyboard ends with no button let go.
    let mouse = unsafe { sys::igIsMouseReleased_Nil(0) };
    SEEN.with_borrow_mut(|s| {
        if edited {
            s.typed = Some(key);
        } else if let_go && (hovered || !mouse) {
            s.pressed = Some(key);
        }
        s.windows.push((key, window.clone()));
        s.now.push(Control {
            name: name.to_owned(),
            does: does.to_owned(),
            window,
            rect: [min[0], min[1], max[0], max[1]],
            hidden: !visible,
            off: off.unwrap_or_default(),
            key,
            ..Control::default()
        });
    });
}

/// The frame is drawn: what it had, and the next one begins.
pub(crate) fn take() -> Screen {
    SEEN.with_borrow_mut(|s| {
        let mut controls = std::mem::take(&mut s.now);
        look::name_all(&mut controls);
        let of = |key: Option<u32>| key.and_then(|key| controls.iter().find(|c| c.key == key).cloned());
        let (pressed, typed) = (of(s.pressed.take()), of(s.typed.take()));
        Screen { pressed, typed, controls }
    })
}

/// Scroll the window control `key` is in until it shows. Called after
/// [`take`], before the next frame draws.
pub(crate) fn bring(control: &Control) {
    let name = SEEN.with_borrow(|s| s.windows.iter().rev().find(|(key, _)| *key == control.key).map(|(_, name)| name.clone()));
    let Some(name) = name.and_then(|name| CString::new(name).ok()) else { return };
    // SAFETY: the window is looked up and scrolled on the UI thread's
    // context, between two of its uses.
    unsafe {
        let window = sys::igFindWindowByName(name.as_ptr());
        if let Some(w) = window.as_ref() {
            let y = (control.rect[1] + control.rect[3]) * 0.5 - w.Pos.y - w.Size.y * 0.5;
            sys::igSetScrollY_WindowPtr(window, (w.Scroll.y + y).clamp(0.0, w.ScrollMax.y));
        }
    }
}

/// The names of the windows of the frame before are let go.
pub(crate) fn forget_windows() {
    SEEN.with_borrow_mut(|s| s.windows.clear());
}
