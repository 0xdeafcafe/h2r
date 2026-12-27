//! How far the longest job is, where it is seen with the window away: a badge
//! on the Dock icon, the taskbar button's bar, or the browser tab's title.

use std::borrow::Cow;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Progress {
    /// It runs, and has no measure.
    Running,
    /// A share of the whole, 0 to 1.
    Share(f32),
}

impl Progress {
    /// In whole hundredths, so a bar is set again only when it moves.
    pub(crate) fn percent(self) -> Option<u32> {
        match self {
            Progress::Running => None,
            Progress::Share(share) => Some((share.clamp(0.0, 1.0) * 100.0) as u32),
        }
    }

    fn same(self, other: Self) -> bool {
        self.percent() == other.percent()
    }
}

static NOW: Mutex<Option<Progress>> = Mutex::new(None);

/// Shows `progress`, or takes it away. Every frame may call it, from the
/// thread that has the window.
pub fn set(progress: Option<Progress>) {
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    let same = match (*now, progress) {
        (None, None) => true,
        (Some(a), Some(b)) => a.same(b),
        _ => false,
    };
    if !same {
        *now = progress;
        crate::sys::progress(progress);
    }
}

/// The window's title. In a browser it begins with how far the job is, which
/// is all a tab in the background shows.
pub fn titled(title: &str) -> Cow<'_, str> {
    if crate::host() != crate::Host::Browser {
        return Cow::Borrowed(title);
    }
    with(title, *NOW.lock().unwrap_or_else(|e| e.into_inner()))
}

fn with(title: &str, now: Option<Progress>) -> Cow<'_, str> {
    match now.map(Progress::percent) {
        Some(Some(percent)) => Cow::Owned(format!("{percent}% \u{b7} {title}")),
        _ => Cow::Borrowed(title),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_says_how_far_the_job_is_first() {
        assert_eq!(with("Lockout", Some(Progress::Share(0.426))), "42% \u{b7} Lockout");
        assert_eq!(with("Lockout", Some(Progress::Running)), "Lockout");
        assert_eq!(with("Lockout", None), "Lockout");
    }

    #[test]
    fn a_bar_moves_a_hundredth_at_a_time() {
        assert!(Progress::Share(0.421).same(Progress::Share(0.429)));
        assert!(!Progress::Share(0.42).same(Progress::Share(0.43)));
        assert!(!Progress::Share(0.0).same(Progress::Running));
        assert_eq!(Progress::Share(7.0).percent(), Some(100));
    }
}
