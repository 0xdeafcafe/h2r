//! Windows Credential Manager's generic credentials, by name.

use std::io;

use windows_sys::Win32::Foundation::ERROR_NOT_FOUND;
use windows_sys::Win32::Security::Credentials::{CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Text kept in a credential: `cmdkey` and Credential Manager's own
/// window write UTF-16, [`set`] bytes with no zero among them.
fn text(blob: &[u8]) -> Option<String> {
    if blob.contains(&0) {
        let units: Vec<u16> = blob.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        return String::from_utf16(&units).ok();
    }
    String::from_utf8(blob.to_vec()).ok()
}

/// What is kept as `name`; `None` when nothing is.
pub(super) fn get(name: &str) -> io::Result<Option<String>> {
    let name = wide(name);
    let mut found: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `name` ends in a zero, and `found` is written only
    // when the call succeeds.
    if unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) } == 0 {
        let e = io::Error::last_os_error();
        return if e.raw_os_error() == Some(ERROR_NOT_FOUND as i32) { Ok(None) } else { Err(e) };
    }
    // SAFETY: the credential is whole until `CredFree`, after which
    // it is not read; a blob of no bytes may have no pointer.
    let value = unsafe {
        let c = &*found;
        let blob = if c.CredentialBlob.is_null() { &[0u8; 0][..] } else { std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize) };
        let value = text(blob);
        CredFree(found.cast());
        value
    };
    Ok(value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()))
}

/// Keeps `value` as `name` for this user of this computer.
pub(super) fn set(name: &str, value: &str) -> io::Result<()> {
    let (mut name, mut user, mut blob) = (wide(name), wide("ick"), value.as_bytes().to_vec());
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: name.as_mut_ptr(),
        UserName: user.as_mut_ptr(),
        CredentialBlob: blob.as_mut_ptr(),
        CredentialBlobSize: blob.len() as u32,
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    // SAFETY: every pointer in it is to a buffer that outlives the call.
    if unsafe { CredWriteW(&credential, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Forgets `name`. Nothing kept is as good as forgotten.
pub(super) fn clear(name: &str) -> io::Result<()> {
    let name = wide(name);
    // SAFETY: `name` ends in a zero.
    if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
        let e = io::Error::last_os_error();
        if e.raw_os_error() != Some(ERROR_NOT_FOUND as i32) {
            return Err(e);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_kept_read_and_forgotten() {
        let name = format!("ick-test-{}", std::process::id());
        assert_eq!(get(&name).unwrap(), None);
        set(&name, "not-a-key").unwrap();
        assert_eq!(get(&name).unwrap().as_deref(), Some("not-a-key"));
        clear(&name).unwrap();
        clear(&name).unwrap();
        assert_eq!(get(&name).unwrap(), None);
        let typed: Vec<u8> = "abc".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(text(&typed).as_deref(), Some("abc"));
    }
}
