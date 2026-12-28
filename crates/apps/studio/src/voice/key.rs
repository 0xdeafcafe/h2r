//! The Fish Audio key, from where the system keeps passwords
//! (`host_shell::vault`). It is read when a line is asked of the service
//! (never for a cached one), held in a [`Secret`] that prints as `[key]`,
//! sent as a bearer header, and dropped. It is never logged, never put in an
//! error message and never written to disk.

use std::fmt;

/// The service name the key is kept under.
pub const SERVICE: &str = "fish-audio";

/// The one-time setup: the command to run in a terminal, with a placeholder
/// where the key goes. `None` where the system keeps no passwords.
pub fn add_command() -> Option<String> {
    host_shell::vault::add_command(SERVICE, Some("<your-fish-audio-key>")).ok()
}

/// What Studio says when there is no key.
pub fn add_key_help() -> String {
    let asks = match host_shell::vault::add_command(SERVICE, None) {
        Ok(command) => command,
        Err(why) => return format!("add your Fish Audio key: there is none, and nowhere to keep one. {why}"),
    };
    let whole = add_command().unwrap_or_default();
    format!(
        "add your Fish Audio key: there is none in {} (service \"{SERVICE}\"). \
         Make a key at https://fish.audio/app/api-keys/, then run this once in a terminal: \
         {whole}   (`{asks}` asks for the key instead, \
         which keeps it out of your shell history)",
        host_shell::words::secrets()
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

/// Where the key comes from: the system's store, or a fake in the tests.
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
