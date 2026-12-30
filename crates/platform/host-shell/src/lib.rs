//! What the host desktop, or the browser, offers an app, behind one typed
//! interface (docs/platform/host-shell/host-shell.md). An app asks here and
//! never names a platform itself: what a platform lacks answers with its
//! reason ([`can`]), and what it calls things is in [`words`].
//!
//! Each platform is one file with the same functions (`mac.rs`,
//! `windows.rs`, `linux.rs`, `web.rs`, `other.rs`), and nothing else in the
//! crate but `machine.rs`, `process.rs`, `thread.rs`, `random.rs`, `clock.rs` and
//! `files.rs` differs between them.

#[cfg(all(feature = "dialogs", not(target_arch = "wasm32")))]
pub mod dialog;

pub mod clipboard;
pub mod clock;
mod device;
pub mod files;
mod look;
mod machine;
pub mod notice;
pub mod power;
#[cfg(not(target_arch = "wasm32"))]
pub mod process;
pub mod program;
pub mod progress;
mod random;
pub mod thread;
#[cfg(not(target_arch = "wasm32"))]
pub mod vault;
pub mod words;

#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod sys;
#[cfg(windows)]
#[path = "windows.rs"]
mod sys;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod sys;
#[cfg(target_arch = "wasm32")]
#[path = "web.rs"]
mod sys;
#[cfg(not(any(target_os = "macos", target_os = "linux", windows, target_arch = "wasm32")))]
#[path = "other.rs"]
mod sys;

// Built for the tests too: its messages are only bytes.
#[cfg(any(target_os = "linux", all(test, unix)))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod dbus;

pub use device::{Rgba, device_picture};
pub use look::{Look, look};
pub use machine::{Heat, Machine, Memory, Power, Pressure, machine};
pub use random::random;
#[cfg(not(any(unix, windows)))]
pub use random::lend_random;

/// Where the app runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    Mac,
    Windows,
    Linux,
    Browser,
    Other,
}

impl Host {
    pub const ALL: [Host; 5] = [Host::Mac, Host::Windows, Host::Linux, Host::Browser, Host::Other];
}

pub const fn host() -> Host {
    if cfg!(target_arch = "wasm32") {
        Host::Browser
    } else if cfg!(target_os = "macos") {
        Host::Mac
    } else if cfg!(windows) {
        Host::Windows
    } else if cfg!(target_os = "linux") {
        Host::Linux
    } else {
        Host::Other
    }
}

/// Whether what is outside the app is left alone ([`keep_apart`]).
static APART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Leaves the rest of the machine alone from here on: no file or link is
/// opened, nothing is shown in the file manager or as a notice, and the vault
/// and the picture on the clipboard are neither read nor written. For a test
/// that presses every control there is. [`can`] answers as before, so a
/// control is on where it would be.
pub fn keep_apart() {
    APART.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn outside() -> Result<(), &'static str> {
    if APART.load(std::sync::atomic::Ordering::Relaxed) { Err("Nothing outside the app is reached in this run") } else { Ok(()) }
}

/// What was asked for and not done since [`keep_apart`].
static TURNED_AWAY: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// [`outside`] for something the person sees happen. `what` it was is kept
/// for [`turned_away`].
pub(crate) fn outside_to(what: impl FnOnce() -> String) -> Result<(), &'static str> {
    let may = outside();
    if may.is_err() {
        TURNED_AWAY.lock().unwrap_or_else(|e| e.into_inner()).push(what());
    }
    may
}

/// What was asked of the machine since the last call and not done, for
/// [`keep_apart`]: `open https://...`, `reveal /a/file`. A test tells a press
/// that asked for it from one that did nothing.
pub fn turned_away() -> Vec<String> {
    std::mem::take(&mut TURNED_AWAY.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Something a platform may offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    /// A notice of the system's own ([`notice`]).
    Notices,
    /// How far a job is, on the Dock icon, the taskbar or the tab.
    Progress,
    /// A file in its own app ([`files::open`]).
    OpenFile,
    /// A file in the file manager ([`files::reveal`]).
    Reveal,
    /// Open and save dialogs that answer with a path.
    Dialogs,
    /// A picture on the system's clipboard ([`clipboard`]).
    CopyPicture,
    /// Staying awake through a long job ([`power::stay_awake`]).
    StayAwake,
    /// A place for a sign-in that is not a file ([`vault`]).
    Vault,
    /// A menu bar outside the window.
    MenuBar,
}

impl Offer {
    pub const ALL: [Offer; 9] =
        [Offer::Notices, Offer::Progress, Offer::OpenFile, Offer::Reveal, Offer::Dialogs, Offer::CopyPicture, Offer::StayAwake, Offer::Vault, Offer::MenuBar];
}

/// Whether this platform has `offer`, or why not, in words for the control
/// that would use it.
pub fn can(offer: Offer) -> Result<(), &'static str> {
    if offer == Offer::Notices
        && let notice::Standing::Lacking(why) = notice::standing()
    {
        return Err(why);
    }
    offered(host(), offer)
}

/// What each platform has, apart from what only a running one knows.
fn offered(host: Host, offer: Offer) -> Result<(), &'static str> {
    use Host::{Browser, Linux, Mac, Other, Windows};
    match (offer, host) {
        (_, Mac) => Ok(()),
        (Offer::Notices, Other) => Err("This system has no notifications ick knows of"),
        (Offer::Notices, _) => Ok(()),
        (Offer::Progress | Offer::StayAwake, Other) => Err("This system has no such thing"),
        (Offer::Progress | Offer::StayAwake, _) => Ok(()),
        (Offer::OpenFile, Browser) => Err("A browser opens no file in another app"),
        (Offer::Reveal, Browser) => Err("A browser downloads its files, and shows them itself"),
        (Offer::Dialogs, Browser) => Err("The page asks the browser for files"),
        (Offer::Dialogs, Other) => Err("This system has no file dialogs"),
        (Offer::OpenFile | Offer::Reveal | Offer::Dialogs, _) => Ok(()),
        (Offer::CopyPicture | Offer::Vault, Windows) => Ok(()),
        (Offer::CopyPicture, _) => Err("Pictures are copied to other apps on a Mac and on Windows only"),
        (Offer::Vault, _) => Err("ick keeps secrets in the macOS Keychain or Windows Credential Manager, and this computer has neither"),
        (Offer::MenuBar, _) => Err("The menus are in the window here"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_platform_lacks_says_why_in_words() {
        for host in Host::ALL {
            for offer in Offer::ALL {
                if let Err(why) = offered(host, offer) {
                    assert!(why.len() > 20 && !why.ends_with('.'), "{host:?} {offer:?}: {why}");
                }
            }
        }
        for offer in Offer::ALL {
            assert_eq!(offered(Host::Mac, offer), Ok(()), "{offer:?}");
        }
    }

    /// Only the platform files, and the few named in the crate's own words,
    /// differ between platforms.
    #[test]
    fn the_platforms_are_told_apart_in_their_own_files() {
        let own = ["lib.rs", "machine.rs", "files.rs", "process.rs", "thread.rs", "random.rs", "clock.rs", "mac.rs", "windows.rs", "linux.rs", "web.rs", "other.rs", "dbus.rs"];
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for file in std::fs::read_dir(src).unwrap().flatten() {
            let name = file.file_name().into_string().unwrap();
            // Windows' own parts have a folder.
            if name == "windows" {
                continue;
            }
            let text = std::fs::read_to_string(file.path()).unwrap();
            let told = text.contains("target_os") || text.contains("target_arch") || text.contains("cfg(unix)") || text.contains("cfg(windows)");
            assert!(!told || own.contains(&name.as_str()), "{name} names a platform");
        }
    }
}
