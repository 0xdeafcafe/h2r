//! Keeping the machine awake through a long job. What the battery and the
//! memory say is in [`crate::machine`].

/// The machine does not go to sleep by itself while this is held. Its screen
/// may.
#[must_use = "the machine may sleep again once this is dropped"]
pub struct Awake {
    _held: crate::sys::Awake,
}

/// Keeps the machine awake for `why`, which the system may show. Take it and
/// drop it on the thread that has the window.
pub fn stay_awake(why: &'static str) -> Awake {
    Awake { _held: crate::sys::stay_awake(why) }
}
