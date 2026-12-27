//! One secret under a service and an account, kept where the system keeps
//! passwords: the macOS Keychain. [`crate::Offer::Vault`] says whether there
//! is one.

/// The secret kept there.
pub fn read(service: &str, account: &str) -> Option<String> {
    crate::sys::vault::read(service, account)
}

/// Keeps `secret`, letters, digits, `-` and `_` alone (base64url), in place of
/// the one there. The error never holds the secret.
pub fn keep(service: &str, account: &str, secret: &str) -> Result<(), String> {
    crate::can(crate::Offer::Vault)?;
    if !secret.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("The sign-in is not a value the Keychain keeps".into());
    }
    crate::sys::vault::keep(service, account, secret)
}

/// Forgets it. One that was never there is no error.
pub fn forget(service: &str, account: &str) -> Result<(), String> {
    if crate::can(crate::Offer::Vault).is_err() {
        return Ok(());
    }
    crate::sys::vault::forget(service, account)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_secret_that_a_shell_could_read_is_refused_and_not_repeated() {
        let why = super::keep("h2-test", "none", "two words; and more").unwrap_err();
        assert!(!why.contains("words"), "{why}");
    }
}
