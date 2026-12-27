//! Secrets in the login Keychain, through `/usr/bin/security`. A value never
//! goes on the command line, where a process list would show it: `security
//! -i` reads its command from stdin.

use std::process::{Command, Stdio};

/// A machine with no Keychain keeps nothing.
pub(crate) const HERE: bool = cfg!(target_os = "macos");

fn security(args: &[&str]) -> Command {
    let mut c = Command::new("/usr/bin/security");
    c.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c
}

pub(crate) fn get(service: &str, account: &str) -> Option<String> {
    if !HERE {
        return None;
    }
    let out = security(&["find-generic-password", "-s", service, "-a", account, "-w"]).stdout(Stdio::piped()).output().ok()?;
    let text = std::str::from_utf8(&out.stdout).ok()?.trim();
    (out.status.success() && !text.is_empty() && text.bytes().all(|b| b.is_ascii_graphic())).then(|| text.to_owned())
}

/// Whether it is there, without reading it.
pub(crate) fn has(service: &str, account: &str) -> bool {
    HERE && security(&["find-generic-password", "-s", service, "-a", account]).status().is_ok_and(|s| s.success())
}

/// Whether `value` can be kept: words that need no quoting.
pub(crate) fn takes(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Keeps `value`, in place of the one before. Whether it is there after.
pub(crate) fn set(service: &str, account: &str, value: &str) -> bool {
    use std::io::Write;
    if !HERE || ![service, account, value].into_iter().all(takes) {
        return false;
    }
    let Ok(mut child) = security(&["-i"]).stdin(Stdio::piped()).spawn() else { return false };
    let sent = child
        .stdin
        .take()
        .is_some_and(|mut stdin| writeln!(stdin, "add-generic-password -U -s {service} -a {account} -w {value}").is_ok());
    // The command's own status says nothing in interactive mode: read it back.
    child.wait().is_ok() && sent && get(service, account).as_deref() == Some(value)
}

/// Takes it out. Whether it is gone.
pub(crate) fn clear(service: &str, account: &str) -> bool {
    !HERE || security(&["delete-generic-password", "-s", service, "-a", account]).status().is_ok_and(|s| s.success()) || !has(service, account)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_value_that_needs_no_quoting_is_taken() {
        assert!(takes("sk-invented_Key.1"));
        for odd in ["", "a b", "a\"b", "a\nadd-generic-password", "a$b"] {
            assert!(!takes(odd), "{odd:?}");
        }
    }
}
