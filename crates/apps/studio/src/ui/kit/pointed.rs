//! What the last frame drew that can be pointed at: every part that offers
//! a tip ([`super::tips`]), with its name and place, and which of them was
//! pressed or typed in (docs/apps/studio/spark.md, "What is on screen").

use std::cell::RefCell;
use std::ffi::CString;

use dear_imgui_rs::sys;
use spark_guide::look::{self, Control};

use super::tips::Tip;
#[cfg(test)]
use super::tips::Part;

#[derive(Default)]
struct Seen {
    now: Vec<Control>,
    pressed: Option<u32>,
    typed: Option<u32>,
    /// The whole names of their windows, to scroll one ([`bring`]).
    windows: Vec<(u32, String)>,
    /// Those of the frame before, and what is drawn off with no word why, for a
    /// test that presses every one (`headless::hits`).
    #[cfg(test)]
    last_windows: Vec<(u32, String)>,
    #[cfg(test)]
    mute: Vec<String>,
    /// What each part is for, and those of the frame before.
    #[cfg(test)]
    parts: Vec<(u32, Part)>,
    #[cfg(test)]
    last_parts: Vec<(u32, Part)>,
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
pub(super) fn saw(tip: &Tip<'_>, off: Option<String>, min: [f32; 2], max: [f32; 2]) {
    let Tip { name, does, .. } = *tip;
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
    #[cfg(test)]
    // SAFETY: as above.
    let mute = off.is_none() && unsafe { sys::igGetItemFlags() } & sys::ImGuiItemFlags_Disabled as sys::ImGuiItemFlags != 0;
    SEEN.with_borrow_mut(|s| {
        #[cfg(test)]
        if mute {
            s.mute.push(name.to_owned());
        }
        #[cfg(test)]
        s.parts.push((key, tip.part));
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
    SEEN.with_borrow_mut(|s| {
        #[cfg(test)]
        {
            s.last_windows.clone_from(&s.windows);
            s.last_parts = std::mem::take(&mut s.parts);
        }
        s.windows.clear();
    });
}

/// The whole name of the window `control` was in in the last frame.
#[cfg(test)]
pub(crate) fn window_of(control: &Control) -> Option<String> {
    SEEN.with_borrow(|s| s.last_windows.iter().rev().find(|(key, _)| *key == control.key).map(|(_, name)| name.clone()))
}

/// What `control` was for in the last frame. A page may say more of a part than
/// the part did, and not what it is for.
#[cfg(test)]
pub(crate) fn part_of(control: &Control) -> Part {
    let of = |s: &Seen| s.last_parts.iter().filter(|(key, _)| *key == control.key).map(|(_, part)| *part).find(|part| part.may_rest());
    SEEN.with_borrow(of).unwrap_or_default()
}

/// What was drawn off with no word why, since the last look.
#[cfg(test)]
pub(crate) fn mute() -> Vec<String> {
    SEEN.with_borrow_mut(|s| std::mem::take(&mut s.mute))
}

/// Whether `at` is in what shows of the window `control` is in: the middle of
/// one that is half scrolled away is not.
#[cfg(test)]
pub(crate) fn in_sight(control: &Control, at: [f32; 2]) -> bool {
    let Some(name) = window_of(control).and_then(|name| CString::new(name).ok()) else { return true };
    // SAFETY: between two frames of the one context.
    let clip = unsafe { sys::igFindWindowByName(name.as_ptr()).as_ref() }.map(|w| w.InnerClipRect);
    clip.is_none_or(|c| (c.Min.x..=c.Max.x).contains(&at[0]) && (c.Min.y..=c.Max.y).contains(&at[1]))
}

/// [`bring`] between two frames, when the last one's windows are let go.
#[cfg(test)]
pub(crate) fn bring_again(control: &Control) {
    SEEN.with_borrow_mut(|s| s.windows.clone_from(&s.last_windows));
    bring(control);
    SEEN.with_borrow_mut(|s| s.windows.clear());
}
