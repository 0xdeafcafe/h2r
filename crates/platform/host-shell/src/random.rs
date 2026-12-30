//! Bytes nobody can guess.

use std::io;
#[cfg(not(any(unix, windows)))]
use std::sync::OnceLock;

/// Fills the bytes it is given, or answers that it could not.
#[cfg(not(any(unix, windows)))]
pub type Fill = fn(&mut [u8]) -> bool;

#[cfg(not(any(unix, windows)))]
static LENT: OnceLock<Fill> = OnceLock::new();

/// Has [`random`] ask `fill`: the page lends `crypto.getRandomValues` as it
/// starts. The first one lent stays.
#[cfg(not(any(unix, windows)))]
pub fn lend_random(fill: Fill) {
    let _ = LENT.set(fill);
}

/// Fills `bytes` from the system's random source.
pub fn random(bytes: &mut [u8]) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Read;
        std::fs::File::open("/dev/urandom")?.read_exact(bytes)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
        // SAFETY: the buffer is `bytes`, with its length; no algorithm is
        // named, as the flag asks.
        let status = unsafe { BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), bytes.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
        if status < 0 {
            return Err(io::Error::other(format!("no random bytes from Windows ({status:#x})")));
        }
        Ok(())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let Some(fill) = LENT.get() else {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "no random source here"));
        };
        if fill(bytes) {
            return Ok(());
        }
        Err(io::Error::other("the browser gave no random bytes"))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn random_bytes_differ() {
        let (mut a, mut b) = ([0u8; 16], [0u8; 16]);
        super::random(&mut a).unwrap();
        super::random(&mut b).unwrap();
        assert_ne!(a, b);
    }
}
