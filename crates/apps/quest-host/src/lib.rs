//! The Android activity owns the OpenXR session and the lifetime of the native
//! window. Only its XR thread enters this bridge. The guest runs on h2host's
//! worker and sees the same headset pad as a streamed session.
#![allow(unsafe_code)]

#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "android", test))]
mod launch;
#[cfg(target_os = "android")]
mod ui;

#[cfg(any(target_os = "android", test))]
fn check_pack(files: &std::path::Path, expected: &[u8]) -> Result<(), &'static str> {
    if !files.join("disc/default.xbe").is_file() {
        return Err("Game files missing. Run just quest-run on your Mac, then press A.");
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
    Ok(())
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
}
