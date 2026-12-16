//! The Android activity owns the OpenXR session and the lifetime of the native
//! window. Only its XR thread enters this bridge. The guest runs on h2host's
//! worker and sees the same headset pad as a streamed session.
#![allow(unsafe_code)]

#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "android", test))]
mod launch;
mod screen;

#[cfg(any(target_os = "android", test))]
fn check_pack(files: &std::path::Path, expected: &[u8]) -> Result<(), &'static str> {
    if !files.join("disc/default.xbe").is_file() {
        return Err("Game files missing. Run push-game.sh and press A.");
    }
    let stamp = files.join("libh2game.so.stamp");
    if expected.is_empty()
        || !stamp
            .metadata()
            .is_ok_and(|m| m.len() == expected.len() as u64)
        || !std::fs::read(stamp).is_ok_and(|s| s == expected)
    {
        return Err("Game files do not match this app. Close the game and run push-game.sh.");
    }
    // The app is neither the owner of the pushed files nor in their group, so
    // one directory the transfer left closed stops the game from starting.
    if !enterable(&files.join("disc")) || !enterable(&files.join("bootcache")) {
        return Err("Game files are not readable by this app. Close the game and run push-game.sh.");
    }
    Ok(())
}

/// Whether every directory of a pushed tree opens for listing. A missing
/// tree has nothing to close.
#[cfg(any(target_os = "android", test))]
fn enterable(root: &std::path::Path) -> bool {
    match std::fs::read_dir(root) {
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        Ok(entries) => entries
            .flatten()
            .all(|e| !e.file_type().is_ok_and(|t| t.is_dir()) || enterable(&e.path())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_a_disc_and_the_apks_own_stamp() {
        let root = std::env::temp_dir().join(format!("quest-pack-{}", std::process::id()));
        std::fs::create_dir_all(root.join("disc")).unwrap();
        let stamp = root.join("libh2game.so.stamp");
        std::fs::write(&stamp, b"build1").unwrap();
        assert!(check_pack(&root, b"build1").is_err());
        std::fs::write(root.join("disc/default.xbe"), b"disc").unwrap();
        assert!(check_pack(&root, b"build1").is_ok());
        assert!(check_pack(&root, b"build2").is_err());
        std::fs::write(&stamp, b"").unwrap();
        assert!(check_pack(&root, b"").is_err());
        std::fs::remove_file(&stamp).unwrap();
        assert!(check_pack(&root, b"build1").is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_closed_directory_in_the_pushed_files_is_named() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("quest-pack-closed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("disc/maps")).unwrap();
        let closed = root.join("bootcache/h2data/disk");
        std::fs::create_dir_all(&closed).unwrap();
        std::fs::write(root.join("disc/default.xbe"), b"disc").unwrap();
        std::fs::write(root.join("libh2game.so.stamp"), b"build1").unwrap();
        assert!(check_pack(&root, b"build1").is_ok());
        // This test's user owns the tree, so close the directory fully to
        // stand for one the transfer has not opened to the app.
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert_eq!(
            check_pack(&root, b"build1"),
            Err("Game files are not readable by this app. Close the game and run push-game.sh.")
        );
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(check_pack(&root, b"build1").is_ok(), "opened again, as push-game.sh does");
        std::fs::remove_dir_all(root).unwrap();
    }
}
