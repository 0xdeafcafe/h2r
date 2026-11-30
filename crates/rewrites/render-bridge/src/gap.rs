//! Draw gaps: a UI, HUD or render draw this crate does not port yet.
//! A gap never stops the game. It is logged once a run by its name,
//! counted by the caller's own counter, and the draw is nothing (or the
//! fallback the caller names). Sim and memory-corruption stops stay
//! panics (docs/rewrites/native-render/ui/native-menus-overlay.md, "Gaps").

use std::fmt::Display;

use timeline::native::Ui;

/// Logs `name` at error the first time it is seen this run (target `gap`);
/// true then, false after.
pub fn once(name: impl Display) -> bool {
    if !logging::once::first(format_args!("gap\0{name}")) {
        return false;
    }
    logging::error!(target: "gap", "{name}; it draws as nothing");
    true
}

/// A refusal `cause` named by a draw of `what`: a gap ([`once`]), except an
/// unreadable or unwritable input, which is a guest memory fault and stops.
pub fn refusal(what: impl Display, cause: impl Display) {
    let cause = cause.to_string();
    if cause.starts_with("unread") || cause.starts_with("unwritable") {
        unimplemented!("{what}: {cause}");
    }
    once(format_args!("{what}: {cause}"));
}

/// The payload of a gap raised deep in a draw ([`raise`]).
#[derive(Debug)]
pub struct Raised(pub String);

/// A gap met where the draw cannot carry on and the caller cannot return
/// it: logs it ([`once`]) and unwinds to the draw's entry ([`catch`]), which
/// skips the draw. Not a panic: no hook message, and only a [`catch`]
/// takes it.
pub fn raise(name: impl Display) -> ! {
    let name = name.to_string();
    once(&name);
    std::panic::resume_unwind(Box::new(Raised(name)))
}

/// Runs `draw`; the gap [`raise`]d inside it (already logged) is `Err`
/// with its name. Any other panic goes on.
pub fn catch<R>(draw: impl FnOnce() -> R) -> Result<R, String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(draw)) {
        Ok(made) => Ok(made),
        Err(payload) => match payload.downcast::<Raised>() {
            Ok(raised) => Err(raised.0),
            Err(other) => std::panic::resume_unwind(other),
        },
    }
}

/// [`catch`], with `skipped` made when the draw raised a gap.
pub fn contain<R>(draw: impl FnOnce() -> R, skipped: impl FnOnce() -> R) -> R {
    catch(draw).unwrap_or_else(|_| skipped())
}

/// A gap met: [`once`] by name, and `counter` counted every time.
pub fn hit(name: impl Display, counter: Ui) {
    counter.count();
    once(name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_new_once() {
        assert!(once("gap test: a name"));
        assert!(!once("gap test: a name"));
        assert!(once("gap test: another name"));
    }

    #[test]
    fn a_raised_gap_is_caught_and_logged() {
        let caught = catch(|| -> u8 { raise("gap test: raised") });
        assert_eq!(caught.unwrap_err(), "gap test: raised");
        assert!(!once("gap test: raised"), "logged by the raise");
        assert_eq!(contain(|| 1, || 2), 1);
        assert_eq!(contain(|| -> u8 { raise("gap test: raised") }, || 2), 2);
    }

    #[test]
    #[should_panic(expected = "a real panic")]
    fn another_panic_goes_on() {
        let _ = catch(|| panic!("a real panic"));
    }
}
