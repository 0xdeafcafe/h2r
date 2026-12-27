//! How the person has set their system to look.

use std::sync::Mutex;

use timeline::host_clock::Instant;

/// What the system's settings say. A platform that doesn't say answers as
/// though nothing were set.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// Reduce Motion: nothing should slide or fade.
    pub reduced_motion: bool,
    /// Whether windows are dark. `None` when the system doesn't say.
    pub dark: Option<bool>,
    /// The accent colour, as sRGB. `None` when none is chosen.
    pub accent: Option<[u8; 3]>,
}

/// The settings as they were at most a second ago. A frame may ask.
pub fn look() -> Look {
    static LAST: Mutex<Option<(Instant, Look)>> = Mutex::new(None);
    let now = Instant::now();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, look)) = *last
        && now.duration_since(at).as_secs() < 1
    {
        return look;
    }
    let look = crate::sys::look();
    *last = Some((now, look));
    look
}
