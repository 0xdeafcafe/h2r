//! A notice of the system's own, for when the app is not in front.
//!
//! A notice's words are `&'static str`, so no person's name and no path can
//! get into one: a lock screen shows them, and other apps keep them. What it
//! is about is a `key` that stays in this process. The system sees a number.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notice {
    pub title: &'static str,
    pub words: &'static str,
}

/// Whether notices reach the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// They do.
    Allowed,
    /// The person has not been asked. [`ask`] asks.
    Unasked,
    /// The person said no, and changes it in the system's own settings.
    Refused,
    /// There are none to be had here, and why.
    Lacking(&'static str),
}

/// How many notices can still be pressed.
const KEPT: usize = 32;

#[derive(Default)]
struct Shown {
    last: u32,
    keys: VecDeque<(u32, String)>,
    pressed: Vec<String>,
}

static SHOWN: Mutex<Shown> = Mutex::new(Shown { last: 0, keys: VecDeque::new(), pressed: Vec::new() });
static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

fn shown() -> MutexGuard<'static, Shown> {
    SHOWN.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shown {
    fn add(&mut self, key: &str) -> u32 {
        self.last = self.last.wrapping_add(1).max(1);
        self.keys.push_back((self.last, key.to_owned()));
        if self.keys.len() > KEPT {
            self.keys.pop_front();
        }
        self.last
    }

    fn press(&mut self, n: u32) -> bool {
        let Some(at) = self.keys.iter().position(|(known, _)| *known == n) else { return false };
        let key = self.keys.remove(at).map(|(_, key)| key);
        self.pressed.extend(key);
        true
    }
}

pub fn standing() -> Standing {
    crate::sys::notices()
}

/// Asks the person to allow notices, where that is asked. In a browser, call
/// it only from a press: a page that asks as it loads is refused by most.
pub fn ask() {
    if standing() == Standing::Unasked && crate::outside_to(|| "ask to show notices".to_owned()).is_ok() {
        crate::sys::ask_notices();
    }
}

/// Shows `notice`. When it is pressed, [`pressed`] answers `key`. Errs with
/// why nothing will be seen.
pub fn show(key: &str, notice: Notice) -> Result<(), &'static str> {
    match standing() {
        Standing::Lacking(why) => return Err(why),
        Standing::Refused => return Err("Notifications are turned off for ick in the system's settings"),
        // A browser may only ask at a press, and a Mac asks as it shows one.
        Standing::Unasked if crate::host() == crate::Host::Browser => return Err("The browser has not been asked to allow notifications"),
        Standing::Unasked | Standing::Allowed => {}
    }
    crate::outside_to(|| format!("show the notice {key}"))?;
    let n = shown().add(key);
    crate::sys::show_notice(n, notice)
}

/// The keys of the notices pressed since the last call, the first first.
pub fn pressed() -> Vec<String> {
    std::mem::take(&mut shown().pressed)
}

/// Runs `wake` when a notice is pressed, on any thread: an app that sleeps
/// between events looks at [`pressed`] then. The first call holds.
pub fn on_press(wake: impl Fn() + Send + Sync + 'static) {
    let _ = WAKE.set(Box::new(wake));
}

/// The system says notice `n` was pressed.
#[allow(dead_code)] // not called where there are no notices
pub(crate) fn was_pressed(n: u32) {
    if shown().press(n)
        && let Some(wake) = WAKE.get()
    {
        wake();
    }
}

/// Asks for a look without words: the Dock icon jumps once, the taskbar
/// button flashes. Nothing where there is no such thing.
pub fn nudge() {
    crate::sys::nudge();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_answers_what_the_notice_was_about_once() {
        let mut shown = Shown::default();
        let (bake, share) = (shown.add("job:7"), shown.add("share"));
        assert_ne!(bake, share);
        assert!(shown.press(share) && shown.press(bake));
        assert!(!shown.press(bake), "a notice is pressed once");
        assert_eq!(shown.pressed, ["share", "job:7"]);
    }

    #[test]
    fn only_the_newest_are_kept() {
        let mut shown = Shown::default();
        let first = shown.add("first");
        for n in 0..KEPT {
            shown.add(&n.to_string());
        }
        assert_eq!(shown.keys.len(), KEPT);
        assert!(!shown.press(first));
    }
}
