//! A system ick knows nothing of: it has none of it, and says so
//! ([`crate::can`]).

use std::path::Path;

use crate::look::Look;
use crate::notice::{Notice, Standing};
use crate::progress::Progress;

const NONE: &str = "This system has no notifications ick knows of";

pub(crate) struct Awake;

pub(crate) fn apple_keys() -> bool {
    cfg!(target_vendor = "apple")
}

pub(crate) fn look() -> Look {
    Look::default()
}

pub(crate) fn device_picture(_: &str, _: u32) -> Option<crate::Rgba> {
    None
}

pub(crate) fn notices() -> Standing {
    Standing::Lacking(NONE)
}

pub(crate) fn ask_notices() {}

pub(crate) fn show_notice(_: u32, _: Notice) -> Result<(), &'static str> {
    Err(NONE)
}

pub(crate) fn nudge() {}

pub(crate) fn progress(_: Option<Progress>) {}

pub(crate) fn stay_awake(_: &'static str) -> Awake {
    Awake
}

pub(crate) fn open(target: &str) -> Result<(), String> {
    crate::files::run("xdg-open", &[target.as_ref()])
}

pub(crate) fn reveal(path: &Path) -> Result<(), String> {
    crate::files::run("xdg-open", &[path.parent().unwrap_or(path).as_os_str()])
}

pub(crate) mod pictures {
    pub(crate) fn count() -> Option<isize> {
        None
    }

    pub(crate) fn put(_: &[u8]) -> Option<isize> {
        None
    }

    pub(crate) fn take() -> Option<Vec<u8>> {
        None
    }
}

/// [`crate::vault`] keeps nothing here: [`crate::Offer::Vault`] is not
/// offered.
pub(crate) mod vault {
    pub(crate) fn read(_: &str, _: &str) -> Option<String> {
        None
    }

    pub(crate) fn find(_: &str, _: bool) -> Result<Option<String>, String> {
        Ok(None)
    }

    pub(crate) fn keep(_: &str, _: &str, _: &str) -> Result<(), String> {
        Err("There is no place to keep a sign-in here".into())
    }

    pub(crate) fn forget(_: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
}
