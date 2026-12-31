//! What a tool said when it failed, as one plain sentence and what to do.

use crate::board::{Kind, Mend, Need, Stage, Trouble};
use crate::tools::Fail;

/// Whom a known failure is about.
#[derive(Clone, Copy)]
enum On {
    Apple,
    Quest,
}

struct Known {
    on: On,
    /// Any of these, in lower case, in what the tool said.
    said: &'static [&'static str],
    /// `{}` is the device's name.
    what: &'static str,
    todo: &'static str,
    mend: Option<fn(Kind) -> Mend>,
}

fn again(_: Kind) -> Mend {
    Mend::Again
}
fn signing(_: Kind) -> Mend {
    Mend::Signing
}
fn room(_: Kind) -> Mend {
    Mend::MakeRoom
}
fn tools(kind: Kind) -> Mend {
    Mend::SetUp(kind, Need::Tools)
}
fn trust(kind: Kind) -> Mend {
    Mend::SetUp(
        kind,
        if kind == Kind::AppleTv {
            Need::PairCode
        } else {
            Need::Trust
        },
    )
}
fn developer(kind: Kind) -> Mend {
    Mend::SetUp(kind, Need::DeveloperMode)
}
fn connect(kind: Kind) -> Mend {
    Mend::SetUp(kind, Need::Connect)
}
fn usb(kind: Kind) -> Mend {
    Mend::SetUp(kind, Need::UsbDebugging)
}

/// What Apple's tool says of a device that sleeps, when it is asked to open an
/// app there.
pub(crate) const ASLEEP: &str = "system is asleep";

/// The first that fits is the one that is said, so the exact come before the
/// general.
const KNOWN: &[Known] = &[
    Known {
        on: On::Apple,
        said: &[
            "agree to the xcode license",
            "not agreed to the xcode license",
            "xcodebuild -license",
        ],
        what: "Xcode's licence is not accepted",
        todo: "Open Xcode, read and accept it, then try again",
        mend: Some(tools),
    },
    Known {
        on: On::Apple,
        said: &["not been explicitly trusted", "untrusted developer"],
        what: "{} doesn't trust your developer account yet",
        todo: "On it, open Settings, General, VPN & Device Management, choose your account and trust it",
        mend: Some(again),
    },
    Known {
        on: On::Apple,
        said: &[
            "profile has expired",
            "certificate has expired",
            "expired provisioning",
            "0xe8008011",
        ],
        what: "The app's certificate has run out",
        todo: "One from a free Apple account lasts 7 days. Try again: Xcode makes a new one",
        mend: Some(again),
    },
    Known {
        on: On::Apple,
        said: &[
            "maximum number of apps for free development",
            "maximum app id limit",
            "reached the maximum number of installed apps",
        ],
        what: "A free Apple account has no room for another app",
        todo: "Remove one of your own apps from {}, then try again",
        mend: Some(again),
    },
    Known {
        on: On::Apple,
        said: &[
            "requires a development team",
            "no account for team",
            "no accounts",
            "no profiles for",
            "no signing certificate",
            "requires a provisioning profile",
            "your session has expired",
        ],
        what: "Xcode has no account that signs the app",
        todo: "Sign in to your Apple account in Xcode's settings, then choose the team here",
        mend: Some(signing),
    },
    Known {
        on: On::Apple,
        said: &["developer mode"],
        what: "Developer Mode is off on {}",
        todo: "On it, open Settings, Privacy & Security, Developer Mode, and turn it on",
        mend: Some(developer),
    },
    Known {
        on: On::Apple,
        said: &[ASLEEP],
        what: "{} is asleep",
        todo: "Wake it with its remote or its button, then try again",
        mend: Some(again),
    },
    Known {
        on: On::Apple,
        said: &[
            "is locked",
            "device was locked",
            "passcode protected",
            "unlock",
        ],
        what: "{} is locked",
        todo: "Unlock it, then try again",
        mend: Some(again),
    },
    Known {
        on: On::Apple,
        said: &["not paired", "must be paired", "pairing", "trust this"],
        what: "{} doesn't trust this computer yet",
        todo: "Pair it in its set-up",
        mend: Some(trust),
    },
    Known {
        on: On::Apple,
        said: &[
            "unable to locate a device",
            "unable to find a destination",
            "device is not connected",
            "not available because it is unpaired",
            "connection to the device",
            "network connection was lost",
            "device disconnected",
        ],
        what: "{} is not on this network",
        todo: "Turn it on, and put it on the network this computer is on or connect it with a cable",
        mend: Some(connect),
    },
    Known {
        on: On::Quest,
        said: &["license", "licence"],
        what: "Android's licences are not accepted",
        todo: "Read and accept them in the set-up, then try again",
        mend: Some(tools),
    },
    Known {
        on: On::Quest,
        said: &["unauthorized", "not authorized"],
        what: "{} doesn't allow this computer yet",
        todo: "Put it on and allow USB debugging. Tick Always allow from this computer",
        mend: Some(usb),
    },
    Known {
        on: On::Quest,
        said: &["update_incompatible", "signatures do not match"],
        what: "The game on {} was signed by another computer",
        todo: "Bring that computer's Android debug key here, or take the game off the headset. Its saves go with it",
        mend: None,
    },
    Known {
        on: On::Quest,
        said: &[
            "no devices/emulators found",
            "device offline",
            "' not found",
            "device not found",
            "connection reset",
            "closed",
        ],
        what: "{} is not connected",
        todo: "Turn it on and connect it with a USB cable, then try again",
        mend: Some(connect),
    },
];

/// What went wrong in `stage` with `name`, a device of `kind`.
pub fn trouble(kind: Kind, name: &str, stage: Stage, fail: &Fail) -> Trouble {
    let said = fail.said();
    let make = |what: &str, todo: &str, mend: Option<Mend>| Trouble {
        what: what.replace("{}", name),
        todo: todo.replace("{}", name),
        mend,
        said: said.clone(),
    };
    if let Fail::Missing(program) = fail {
        return match program.as_str() {
            "cargo" | "rustc" => make(
                "Rust is not on this computer",
                "Install it from rustup.rs, then try again",
                Some(tools(kind)),
            ),
            "xcrun" | "xcodebuild" => make(
                "Xcode is not on this Mac",
                "Install it from the App Store and open it once",
                Some(tools(kind)),
            ),
            _ if kind == Kind::Quest => make(
                "Android's tools are not on this computer",
                "Install them in the set-up",
                Some(tools(kind)),
            ),
            _ => make(
                &format!("{program} is not on this computer"),
                "Install it, then try again",
                None,
            ),
        };
    }
    let low = said.to_lowercase();
    // A build writes here; what comes after it writes there.
    if [
        "no space left",
        "insufficient_storage",
        "not enough space",
        "not enough storage",
        "insufficient storage",
        "disk is full",
    ]
    .iter()
    .any(|n| low.contains(n))
    {
        return if matches!(stage, Stage::Check | Stage::Build) {
            make(
                "This computer's disk is full",
                "A build for a device needs about 15 GB. Make room, then try again",
                Some(Mend::Again),
            )
        } else {
            make(
                "{} is full",
                "Take something off it, then try again",
                Some(room(kind)),
            )
        };
    }
    let fits = |known: &&Known| {
        (match known.on {
            On::Apple => kind.apple(),
            On::Quest => kind == Kind::Quest,
        }) && known.said.iter().any(|n| low.contains(n))
    };
    // A compiler's text holds any word there is.
    let compiled = low.contains("could not compile") || low.contains("error[e");
    if !compiled && let Some(known) = KNOWN.iter().find(fits) {
        return make(known.what, known.todo, known.mend.map(|m| m(kind)));
    }
    let (what, todo) = match stage {
        Stage::Check => ("{} can't be played on now", "Details has what was found"),
        Stage::Build => (
            "The game doesn't build for {}",
            "Details has the compiler's own words",
        ),
        Stage::Install => ("{} didn't take the app", "Details has its own words"),
        Stage::Content => (
            "The maps didn't all get to {}",
            "Try again: it goes on with what is missing",
        ),
        Stage::Start => (
            "The game didn't start on {}",
            "Open it there, then try again",
        ),
        Stage::Connect => (
            "The game on {} doesn't answer",
            "See that it is open on the device, then try again",
        ),
    };
    make(what, todo, Some(Mend::Again))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(kind: Kind, stage: Stage, said: &str) -> Trouble {
        trouble(kind, "Living Room", stage, &Fail::Said(said.to_owned()))
    }

    #[test]
    fn what_a_tool_says_becomes_what_to_do() {
        for (kind, stage, words, what, mend) in [
            (
                Kind::AppleTv,
                Stage::Start,
                "ERROR: The application failed to launch. (System is asleep - foreground app launch forbidden)",
                "Living Room is asleep",
                Some(Mend::Again),
            ),
            (
                Kind::AppleTv,
                Stage::Install,
                "ERROR: The device is locked. (com.apple.dt.CoreDeviceError error 10003)",
                "Living Room is locked",
                Some(Mend::Again),
            ),
            (
                Kind::Phone,
                Stage::Start,
                "invalid code signature, inadequate entitlements or its profile has not been explicitly trusted by the user",
                "Living Room doesn't trust your developer account yet",
                Some(Mend::Again),
            ),
            (
                Kind::Phone,
                Stage::Install,
                "Developer Mode is disabled",
                "Developer Mode is off on Living Room",
                Some(Mend::SetUp(Kind::Phone, Need::DeveloperMode)),
            ),
            (
                Kind::AppleTv,
                Stage::Install,
                "This device must be paired before use",
                "Living Room doesn't trust this computer yet",
                Some(Mend::SetUp(Kind::AppleTv, Need::PairCode)),
            ),
            (
                Kind::Phone,
                Stage::Install,
                "MIInstallerErrorDomain: the provisioning profile has expired 0xe8008011",
                "The app's certificate has run out",
                Some(Mend::Again),
            ),
            (
                Kind::Tablet,
                Stage::Build,
                "error: Signing for \"H2iOS\" requires a development team.",
                "Xcode has no account that signs the app",
                Some(Mend::Signing),
            ),
            (
                Kind::Phone,
                Stage::Build,
                "You have not agreed to the Xcode license agreements.",
                "Xcode's licence is not accepted",
                Some(Mend::SetUp(Kind::Phone, Need::Tools)),
            ),
            (
                Kind::Quest,
                Stage::Check,
                "error: device unauthorized.",
                "Living Room doesn't allow this computer yet",
                Some(Mend::SetUp(Kind::Quest, Need::UsbDebugging)),
            ),
            (
                Kind::Quest,
                Stage::Install,
                "Failure [INSTALL_FAILED_INSUFFICIENT_STORAGE]",
                "Living Room is full",
                Some(Mend::MakeRoom),
            ),
            (
                Kind::Quest,
                Stage::Build,
                "write error: No space left on device",
                "This computer's disk is full",
                Some(Mend::Again),
            ),
            (
                Kind::Quest,
                Stage::Build,
                "error[E0425]: cannot find value `license`\nerror: could not compile `h2host`",
                "The game doesn't build for Living Room",
                Some(Mend::Again),
            ),
        ] {
            let got = said(kind, stage, words);
            assert_eq!((got.what.as_str(), &got.mend), (what, &mend), "{words}");
            assert_eq!(got.said, words, "the tool's own words are kept");
            assert!(!got.todo.contains("{}") && !got.todo.is_empty());
        }
    }

    #[test]
    fn a_missing_program_says_what_to_install() {
        let missing = |kind, program: &str| {
            trouble(kind, "it", Stage::Check, &Fail::Missing(program.to_owned())).what
        };
        assert_eq!(missing(Kind::Phone, "xcrun"), "Xcode is not on this Mac");
        assert_eq!(
            missing(Kind::Quest, "adb"),
            "Android's tools are not on this computer"
        );
        assert_eq!(
            missing(Kind::Quest, "cargo"),
            "Rust is not on this computer"
        );
    }

    #[test]
    fn every_known_failure_says_something_to_do() {
        for known in KNOWN {
            assert!(!known.what.is_empty() && !known.todo.is_empty());
            assert!(known.said.iter().all(|s| *s == s.to_lowercase()));
        }
    }
}
