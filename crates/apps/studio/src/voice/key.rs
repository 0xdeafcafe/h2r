//! The Fish Audio key, from the macOS Keychain or Windows Credential
//! Manager. It is read when a line is
//! asked of the service (never for a cached one), held in a [`Secret`]
//! that prints as `[key]`, sent as a bearer header, and dropped. It is
//! never logged, never put in an error message and never written to disk.

use std::fmt;

/// The Keychain item's service name.
pub const SERVICE: &str = "fish-audio";


/// The one-time setup: the command to run in a terminal, with a
/// placeholder where the key goes.
pub const ADD_COMMAND: &str = if cfg!(windows) {
    "cmdkey /generic:fish-audio /user:me /pass:<your-fish-audio-key>"
} else {
    "security add-generic-password -s fish-audio -a \"$USER\" -w '<your-fish-audio-key>'"
};

/// What Studio says when there is no key.
pub fn add_key_help() -> String {
    let (kept, off) = if cfg!(windows) {
        ("Windows Credential Manager", ":<your-fish-audio-key> and `cmdkey`")
    } else {
        ("the Keychain", "the key after -w and `security`")
    };
    format!(
        "add your Fish Audio key: there is none in {kept} (service \"{SERVICE}\"). \
         Make a key at https://fish.audio/app/api-keys/, then run this once in a terminal: \
         {ADD_COMMAND}   (leave off {off} asks for it, \
         which keeps it out of your shell history)"
    )
}

/// A key. Its `Debug` and `Display` say nothing of it.
pub struct Secret(String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Secret {
        Secret(s.into())
    }

    /// The key itself: for the request header only.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// `text` with the key, if it is in it, taken out.
    pub fn scrub(&self, text: &str) -> String {
        if self.0.is_empty() {
            text.to_owned()
        } else {
            text.replace(&self.0, "[key]")
        }
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([key])")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[key]")
    }
}

/// Why the key was not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyError {
    Missing,
    /// Why not; never the key.
    Unreadable(String),
}

/// Where the key comes from: the Keychain, or a fake in the tests.
pub trait KeySource {
    /// The key.
    fn key(&self) -> Result<Secret, KeyError>;
    /// Whether there is one, without reading it.
    fn present(&self) -> Result<bool, KeyError>;
}

/// The system's store of secrets (`host_shell::vault`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Keychain;

impl KeySource for Keychain {
    fn key(&self) -> Result<Secret, KeyError> {
        match host_shell::vault::find(SERVICE) {
            Ok(Some(key)) => Ok(Secret::new(key)),
            Ok(None) => Err(KeyError::Missing),
            Err(why) => Err(KeyError::Unreadable(why)),
        }
    }

    fn present(&self) -> Result<bool, KeyError> {
        host_shell::vault::has(SERVICE).map_err(KeyError::Unreadable)
    }
}
