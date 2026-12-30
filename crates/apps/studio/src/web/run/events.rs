//! ClipboardEvent is synchronous. Run the focused part before returning
//! to the browser, without acquiring a surface or changing documents in
//! response to the disc worker.

use std::cell::RefCell;
use std::rc::Rc;

use dear_imgui_rs::{Key, Ui, sys};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{ClipboardEvent, Document, Event, KeyboardEvent};

use super::{CANVAS_ID, Win};
use crate::web::clipboard::{self, Reply, Target};
use crate::web::shell::Tone;

const EVENTS: [&str; 4] = ["keydown", "copy", "cut", "paste"];

pub(super) struct Listeners {
    document: Document,
    handler: Closure<dyn Fn(Event)>,
}

impl Listeners {
    pub(super) fn install(win: &Rc<RefCell<Win>>) -> Result<Self, JsValue> {
        let document = web_sys::window().and_then(|w| w.document()).ok_or("No document")?;
        let canvas = document.get_element_by_id(CANVAS_ID).ok_or("No Studio canvas")?;
        let page = document.clone();
        let win = Rc::downgrade(win);
        let handler = Closure::<dyn Fn(Event)>::new(move |event: Event| {
            // Clipboard events can target the body even with canvas focus.
            // Leave DOM fields, other pages and already handled events alone.
            if !event.is_trusted() || event.default_prevented() || page.active_element().as_ref() != Some(&canvas) {
                return;
            }
            if let Some(key) = event.dyn_ref::<KeyboardEvent>() {
                if !key.is_composing() && clipboard::browser_key(&key.key(), key.ctrl_key(), key.meta_key(), key.shift_key(), key.alt_key())
                {
                    // winit would cancel the browser's default action and
                    // also send the letter to Studio. Only the clipboard
                    // event gets to run it, once per physical press.
                    key.stop_immediate_propagation();
                    if key.repeat() {
                        key.prevent_default();
                    }
                }
                return;
            }
            let Some(event) = event.dyn_ref::<ClipboardEvent>().filter(|e| e.cancelable()) else {
                return;
            };
            let Some(data) = event.clipboard_data() else { return };
            let Some(win) = win.upgrade() else { return };
            let Ok(mut win) = win.try_borrow_mut() else { return };
            if !win.finish_input() {
                return;
            }
            match clipboard::transfer(&mut *win, &event.type_(), || data.get_data("text/plain").ok()) {
                Reply::Ignore => return,
                Reply::Write(text) => {
                    if let Err(e) = data.set_data("text/plain", &text) {
                        let why = if event.type_() == "cut" {
                            "The browser refused the clipboard. Use Undo to put back the cut"
                        } else {
                            "The browser refused the clipboard. Nothing was copied"
                        };
                        win.studio.say(Tone::Bad, why);
                        web_sys::console::error_2(&"Could not write to the clipboard".into(), &e);
                        return;
                    }
                }
                Reply::Pasted => {}
            }
            event.prevent_default();
        });
        let listeners = Self { document, handler };
        for name in EVENTS {
            listeners
                .document
                .add_event_listener_with_callback_and_bool(name, listeners.handler.as_ref().unchecked_ref(), true)?;
        }
        Ok(listeners)
    }
}

impl Drop for Listeners {
    fn drop(&mut self) {
        for name in EVENTS {
            let _ = self
                .document
                .remove_event_listener_with_callback_and_bool(name, self.handler.as_ref().unchecked_ref(), true);
        }
    }
}

/// Read-only text still owns Copy and refuses Cut and Paste. Unlike an
/// editable field it does not request the on-screen keyboard, so the
/// shell's want_text_input check alone cannot protect the selection.
pub(super) fn give_field_ownership(ui: &Ui, key: Key) {
    ui.with_bound_context(|| {
        // SAFETY: this is the current frame on the context's UI thread.
        unsafe {
            let ctx = sys::igGetCurrentContext();
            let owner = (*ctx).ActiveId;
            if owner != 0 && owner == (*ctx).InputTextState.ID {
                sys::igSetKeyOwner(
                    key as sys::ImGuiKey,
                    owner,
                    sys::ImGuiInputFlags_LockThisFrame as sys::ImGuiInputFlags,
                );
            }
        }
    });
}

impl Win {
    /// Dear ImGui can split a click, typed text or a previous key release
    /// across frames. Finish these before asking who owns this gesture.
    fn finish_input(&mut self) -> bool {
        // SAFETY: this window owns the live context on the browser thread.
        // Read only the queue length, with no borrow across a frame.
        let pending = |win: &Win| unsafe { (*win.ctx.as_raw()).InputEventsQueue.Size };
        let mut left = pending(self);
        while left > 0 {
            self.input_frame(None);
            let next = pending(self);
            if next >= left {
                return false;
            }
            left = next;
        }
        true
    }

    fn input_frame(&mut self, clipboard: Option<Key>) {
        // The animation frame still accounts for elapsed time.
        self.ctx.io_mut().set_delta_time(f32::EPSILON);
        if let Err(e) = self.interface(clipboard, [self.config.width, self.config.height]) {
            web_sys::console::error_1(&e.into());
        }
        self.ctx.end_frame();
    }
}

impl Target for Win {
    fn local_text(&self) -> String {
        self.ctx.clipboard_text().unwrap_or_default()
    }

    fn set_local_text(&mut self, text: &str) {
        self.ctx.set_clipboard_text(text);
    }

    fn route(&mut self, key: Key) {
        // Translate a trusted clipboard event to Dear ImGui's command
        // chord. Its text widgets, the kit and Studio::keys share it.
        // The chord's modifier is Cmd on an Apple computer, where ImGui reads
        // it as its Ctrl and Ctrl as its Super, and Ctrl elsewhere. Restore
        // the held modifiers afterwards.
        let io = self.ctx.io_mut();
        let (command, other) =
            if io.config_macosx_behaviors() { (Key::ModSuper, Key::ModCtrl) } else { (Key::ModCtrl, Key::ModSuper) };
        let held = [
            (command, io.key_ctrl()),
            (other, io.key_super()),
            (Key::ModAlt, io.key_alt()),
            (Key::ModShift, io.key_shift()),
        ];
        for (modifier, _) in held {
            io.add_key_event(modifier, modifier == command);
        }
        io.add_key_event(key, true);
        self.input_frame(Some(key));
        let io = self.ctx.io_mut();
        io.add_key_event(key, false);
        for (modifier, down) in held {
            io.add_key_event(modifier, down);
        }
    }
}
