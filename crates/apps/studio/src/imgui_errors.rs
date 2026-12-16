//! Dear ImGui's recoverable user errors (docs/apps/studio/ui-quality-gate.md,
//! "Dear ImGui errors"):
//! a window that ends on a cursor set past its content, a missing pop, an
//! `End` too many. ImGui recovers from each and hands it to the context's
//! error callback, which keeps it here with the window it was raised in.
//! The window logs each one to the Console once a session
//! (`Studio::log_imgui_errors`); the headless frames fail on any
//! (`Headless::build`), naming the window. Neither asserts nor shows
//! ImGui's own error tooltip.

use std::cell::RefCell;

/// One error: the window ImGui was in (its full name, a child's path
/// included) and ImGui's words.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ImguiError {
    pub window: String,
    pub message: String,
}

impl ImguiError {
    /// The Console's line: ImGui's words on one line, then the window.
    pub fn line(&self) -> String {
        let words = self.message.split_whitespace().collect::<Vec<_>>().join(" ");
        format!("Dear ImGui error in window '{}': {words}", self.window)
    }
}

/// The most errors kept between takes: a frame that raises one every frame
/// with nothing taking them stays bounded.
#[cfg(any(not(target_arch = "wasm32"), test))]
const KEEP: usize = 64;

thread_local! {
    static ERRORS: RefCell<Vec<ImguiError>> = const { RefCell::new(Vec::new()) };
}

/// The errors raised since the last take, oldest first, each once.
pub fn take() -> Vec<ImguiError> {
    ERRORS.with(|e| std::mem::take(&mut *e.borrow_mut()))
}

#[cfg(any(not(target_arch = "wasm32"), test))]
fn keep(error: ImguiError) {
    ERRORS.with(|e| {
        let mut e = e.borrow_mut();
        if e.len() < KEEP && !e.contains(&error) {
            e.push(error);
        }
    });
}

/// ImGui's settings for its errors, and the callback, on the current
/// context: recovered, not asserted, no tooltip, not in ImGui's debug log
/// (which would grow with an error a frame); each kept for [`take`].
pub(crate) fn install(io: &mut dear_imgui_rs::Io) {
    io.set_config_error_recovery(true);
    io.set_config_error_recovery_enable_assert(false);
    io.set_config_error_recovery_enable_tooltip(false);
    #[cfg(not(target_arch = "wasm32"))]
    {
        io.set_config_error_recovery_enable_debug_log(false);
        // SAFETY: the current context, on the UI thread; the callback is a
        // plain function that outlives it.
        unsafe {
            let ctx = dear_imgui_rs::sys::igGetCurrentContext();
            if !ctx.is_null() {
                (*ctx).ErrorCallback = Some(on_error);
                (*ctx).ErrorCallbackUserData = std::ptr::null_mut();
            }
        }
    }
    // The browser build's ImGui has no callback to set: its errors stay in
    // ImGui's debug log.
    #[cfg(target_arch = "wasm32")]
    io.set_config_error_recovery_enable_debug_log(true);
}

/// The context's error callback: the window ImGui is in and its words,
/// kept. It never panics (it is called from C).
#[cfg(not(target_arch = "wasm32"))]
unsafe extern "C" fn on_error(
    ctx: *mut dear_imgui_rs::sys::ImGuiContext,
    _user: *mut std::os::raw::c_void,
    msg: *const std::os::raw::c_char,
) {
    use std::ffi::CStr;
    // SAFETY: ImGui passes its live context and a NUL-terminated message;
    // the current window's name is NUL-terminated while the window lives.
    let (window, message) = unsafe {
        let window = if ctx.is_null() || (*ctx).CurrentWindow.is_null() || (*(*ctx).CurrentWindow).Name.is_null() {
            "(no window)".to_owned()
        } else {
            CStr::from_ptr((*(*ctx).CurrentWindow).Name).to_string_lossy().into_owned()
        };
        let message = if msg.is_null() { String::new() } else { CStr::from_ptr(msg).to_string_lossy().into_owned() };
        (window, message)
    };
    keep(ImguiError { window, message });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_names_the_window_and_keeps_the_words_on_one_line() {
        let e = ImguiError {
            window: "Pose###page/##pose-left_1A2B".into(),
            message: "Code uses SetCursorPos()/SetCursorScreenPos() to extend window/parent boundaries.\nPlease submit an item e.g. Dummy() afterwards in order to grow window/parent boundaries.".into(),
        };
        let line = e.line();
        assert!(line.starts_with("Dear ImGui error in window 'Pose###page/##pose-left_1A2B': Code uses"), "{line}");
        assert!(!line.contains('\n'), "{line}");
    }

    #[test]
    fn an_error_is_kept_once_until_taken() {
        let _ = take();
        let e = ImguiError { window: "w".into(), message: "m".into() };
        keep(e.clone());
        keep(e.clone());
        assert_eq!(take(), vec![e]);
        assert!(take().is_empty());
    }
}
