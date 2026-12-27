//! Secrets, where the system keeps passwords: the macOS login Keychain, or
//! Windows Credential Manager, whose generic credentials have the service for
//! their name and no account. [`crate::Offer::Vault`] says whether there is
//! one. No error holds a secret.

use crate::{Offer, can};

/// The secret this app kept there.
pub fn read(service: &str, account: &str) -> Option<String> {
    crate::sys::vault::read(service, account)
}

/// Keeps `secret`, letters, digits, `-` and `_` alone (base64url), in place of
/// the one there.
pub fn keep(service: &str, account: &str, secret: &str) -> Result<(), String> {
    can(Offer::Vault)?;
    if !secret.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("The sign-in is not a value the system keeps".into());
    }
    crate::sys::vault::keep(service, account, secret)
}

/// Forgets it. One that was never there is no error.
pub fn forget(service: &str, account: &str) -> Result<(), String> {
    if can(Offer::Vault).is_err() {
        return Ok(());
    }
    crate::sys::vault::forget(service, account)
}

/// A secret the user put there under `service`, whatever its account: a key
/// for a web service. `None` when there is none; the error says why it could
/// not be read.
pub fn find(service: &str) -> Result<Option<String>, String> {
    can(Offer::Vault)?;
    let found = crate::sys::vault::find(service, true)?;
    Ok(found.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()))
}

/// Whether [`find`] would have one. On a Mac the secret itself is not read, so
/// the system asks the user nothing.
pub fn has(service: &str) -> Result<bool, String> {
    can(Offer::Vault)?;
    Ok(crate::sys::vault::find(service, false)?.is_some())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_secret_that_a_shell_could_read_is_refused_and_not_repeated() {
        let why = super::keep("h2-test", "none", "two words; and more").unwrap_err();
        assert!(!why.contains("words"), "{why}");
    }
}
