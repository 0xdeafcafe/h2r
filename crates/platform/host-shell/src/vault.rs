//! Secrets, where the system keeps passwords: the macOS login Keychain, or
//! Windows Credential Manager, whose generic credentials have the service for
//! their name and no account. [`crate::Offer::Vault`] says whether there is
//! one. No error holds a secret.

use crate::{Host, Offer, can, host};

/// The secret this app kept there.
pub fn read(service: &str, account: &str) -> Option<String> {
    crate::outside().ok()?;
    crate::sys::vault::read(service, account)
}

/// Keeps `secret`, letters, digits, `-` and `_` alone (base64url), in place of
/// the one there.
pub fn keep(service: &str, account: &str, secret: &str) -> Result<(), String> {
    can(Offer::Vault)?;
    if !secret.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("The sign-in is not a value the system keeps".into());
    }
    crate::outside()?;
    crate::sys::vault::keep(service, account, secret)
}

/// Forgets it. One that was never there is no error.
pub fn forget(service: &str, account: &str) -> Result<(), String> {
    if can(Offer::Vault).is_err() {
        return Ok(());
    }
    crate::outside()?;
    crate::sys::vault::forget(service, account)
}

/// A secret the user put there under `service`, whatever its account: a key
/// for a web service. `None` when there is none; the error says why it could
/// not be read.
pub fn find(service: &str) -> Result<Option<String>, String> {
    can(Offer::Vault)?;
    crate::outside()?;
    let found = crate::sys::vault::find(service, true)?;
    Ok(found.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()))
}

/// Whether [`find`] would have one. On a Mac the secret itself is not read, so
/// the system asks the user nothing.
pub fn has(service: &str) -> Result<bool, String> {
    can(Offer::Vault)?;
    crate::outside()?;
    Ok(crate::sys::vault::find(service, false)?.is_some())
}

/// The command that keeps a secret under `service` for [`find`], for a user to
/// run once in a terminal. `secret` is what to write where the secret goes;
/// with none, the command asks for it, which keeps it out of the shell's
/// history. Where there is no vault, why not.
pub fn add_command(service: &str, secret: Option<&str>) -> Result<String, &'static str> {
    can(Offer::Vault)?;
    Ok(adds(host(), service, secret))
}

fn adds(host: Host, service: &str, secret: Option<&str>) -> String {
    match (host, secret) {
        (Host::Windows, None) => format!("cmdkey /generic:{service} /user:me /pass"),
        (Host::Windows, Some(secret)) => format!("cmdkey /generic:{service} /user:me /pass:{secret}"),
        (_, None) => format!("security add-generic-password -s {service} -a \"$USER\" -w"),
        (_, Some(secret)) => format!("security add-generic-password -s {service} -a \"$USER\" -w '{secret}'"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_added_with_the_systems_own_command() {
        assert_eq!(adds(Host::Mac, "h2-test", None), "security add-generic-password -s h2-test -a \"$USER\" -w");
        assert_eq!(adds(Host::Mac, "h2-test", Some("<key>")), "security add-generic-password -s h2-test -a \"$USER\" -w '<key>'");
        assert_eq!(adds(Host::Windows, "h2-test", None), "cmdkey /generic:h2-test /user:me /pass");
        assert_eq!(adds(Host::Windows, "h2-test", Some("<key>")), "cmdkey /generic:h2-test /user:me /pass:<key>");
        assert_eq!(add_command("h2-test", None).is_ok(), can(Offer::Vault).is_ok(), "no command where there is no vault");
    }

    #[test]
    fn a_secret_that_a_shell_could_read_is_refused_and_not_repeated() {
        let why = keep("h2-test", "none", "two words; and more").unwrap_err();
        assert!(!why.contains("words"), "{why}");
    }
}
