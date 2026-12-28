//! Cargo publishes a bin from its completed unit under `deps`, then
//! commits the unit fingerprint. A dirty unit clears that fingerprint
//! before running the compiler. Cargo holds the profile lock over all
//! three steps.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use super::{Identity, executable};

pub(super) fn profile(program: &Path) -> Option<PathBuf> {
    let dir = program.parent()?;
    dir.join(".cargo-lock").is_file().then(|| dir.to_owned())
}

pub(super) fn try_lock(profile: &Path) -> io::Result<File> {
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .open(profile.join(".cargo-lock"))?;
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(TryLockError::WouldBlock) => Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "Cargo is still building",
        )),
        Err(TryLockError::Error(why)) => Err(why),
    }
}

/// A changed Cargo binary needs the completed unit's receipt. Outside a
/// Cargo target the installer publishes by rename and there is no receipt.
pub(super) fn check(program: &Path, expect: &Identity, changed: bool) -> io::Result<Option<File>> {
    let profile = profile(program);
    let lock = profile.as_deref().map(try_lock).transpose()?;
    let mut file = File::open(program)?;
    let meta = file.metadata()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    if Identity::of(&meta).as_ref() != Some(expect) {
        return Err(io::ErrorKind::WouldBlock.into());
    }
    executable::check(&mut file)?;
    if changed && let Some(profile) = &profile {
        receipt(profile, program, expect)?;
    }
    if Identity::read(program).as_ref() != Some(expect) {
        return Err(io::ErrorKind::WouldBlock.into());
    }
    Ok(lock)
}

fn receipt(profile: &Path, program: &Path, expect: &Identity) -> io::Result<()> {
    let stem = program
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("h2studio");
    let prefix = format!("{stem}-");
    let receipt_name = format!("bin-{stem}");
    let missing = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Cargo has no completed Studio build for this executable",
        )
    };
    for entry in profile
        .join("deps")
        .read_dir()
        .map_err(|_| missing())?
        .flatten()
    {
        let name = entry.file_name();
        let Some(hash) = name
            .to_str()
            .and_then(|n| n.strip_prefix(&prefix))
            .and_then(|n| n.strip_suffix(std::env::consts::EXE_SUFFIX))
            .filter(|hash| hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        else {
            continue;
        };
        let Some(unit) = Identity::read(&entry.path()).filter(|unit| unit.len == expect.len) else {
            continue;
        };
        let fingerprint = profile
            .join(".fingerprint")
            .join(format!("studio-{hash}"))
            .join(&receipt_name);
        if completed(&fingerprint, &unit)
            && (unit.same_file(expect) || equal(program, &entry.path())?)
        {
            return Ok(());
        }
    }
    // MSVC writes its PDB reference using the unadorned executable name.
    // There is no hash in the deps name to join to the fingerprint.
    if cfg!(windows)
        && let Some(name) = program.file_name()
    {
        let path = profile.join("deps").join(name);
        if let Some(unit) = Identity::read(&path).filter(|unit| unit.len == expect.len) {
            let completed_unit = profile
                .join(".fingerprint")
                .read_dir()
                .map_err(|_| missing())?
                .flatten()
                .any(|entry| {
                    entry.file_name().to_string_lossy().starts_with("studio-")
                        && completed(&entry.path().join(&receipt_name), &unit)
                });
            if completed_unit && equal(program, &path)? {
                return Ok(());
            }
        }
    }
    Err(missing())
}

fn completed(fingerprint: &Path, unit: &Identity) -> bool {
    let Ok(meta) = fingerprint.metadata() else {
        return false;
    };
    if meta.len() != 16 || !meta.modified().is_ok_and(|at| at >= unit.modified) {
        return false;
    }
    let mut bytes = [0; 16];
    File::open(fingerprint)
        .and_then(|mut file| file.read_exact(&mut bytes))
        .is_ok()
        && bytes.iter().all(u8::is_ascii_hexdigit)
}

// Cargo falls back to copying on file systems without hard links. The
// bytes must match its completed unit in that case. The watch checks
// this on a worker; launch checks the already validated identity.
fn equal(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    let (mut left, mut right) = ([0; 64 * 1024], [0; 64 * 1024]);
    let mut remaining = a.metadata()?.len();
    while remaining > 0 {
        let size = remaining.min(left.len() as u64) as usize;
        a.read_exact(&mut left[..size])?;
        b.read_exact(&mut right[..size])?;
        if left[..size] != right[..size] {
            return Ok(false);
        }
        remaining -= size as u64;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_cut_off_cargo_unit_has_no_receipt_for_its_output() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path();
        let program = profile.join(format!("h2studio{}", std::env::consts::EXE_SUFFIX));
        let hash = "0123456789abcdef";
        fs::create_dir(profile.join("deps")).unwrap();
        let unit = profile
            .join("deps")
            .join(format!("h2studio-{hash}{}", std::env::consts::EXE_SUFFIX));
        fs::write(&unit, b"linked image").unwrap();
        fs::hard_link(&unit, &program).unwrap();
        let expect = Identity::read(&program).unwrap();
        let receipt_path = profile
            .join(".fingerprint")
            .join(format!("studio-{hash}"))
            .join("bin-h2studio");
        fs::create_dir_all(receipt_path.parent().unwrap()).unwrap();
        fs::write(&receipt_path, b"").unwrap();
        assert!(receipt(profile, &program, &expect).is_err());
        fs::write(&receipt_path, hash).unwrap();
        assert!(receipt(profile, &program, &expect).is_ok());
    }

    #[test]
    fn the_build_lock_is_observed_without_waiting() {
        let dir = tempfile::tempdir().unwrap();
        File::create(dir.path().join(".cargo-lock")).unwrap();
        let held = try_lock(dir.path()).unwrap();
        assert_eq!(
            try_lock(dir.path()).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        drop(held);
        assert!(try_lock(dir.path()).is_ok());
    }
}
