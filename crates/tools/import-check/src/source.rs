//! Where the discs and the extracted Halo 2 are.

use std::path::{Path, PathBuf};

/// The path in the environment variable `var`; unset, `disc/<name>` in a
/// directory above `from` (a worktree inside the main checkout finds the
/// main checkout's).
///
/// # Errors
///
/// Says what to set when there is neither, so a test with no disc fails
/// and is not passed over.
pub fn disc(var: &str, name: &str, from: &Path) -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from) {
        return if path.exists() { Ok(path) } else { Err(format!("{var} is {}, which is not there", path.display())) };
    }
    from.ancestors()
        .map(|dir| dir.join("disc").join(name))
        .find(|p| p.exists())
        .ok_or_else(|| format!("no disc/{name}: put it there or set {var}"))
}

/// The tag store with Halo 2 extracted: `$H2_TAGS`, else `default` (the
/// game's own data). It is only read.
///
/// # Errors
///
/// Says what to set when Halo 2 is not extracted there.
pub fn halo2_tags(default: PathBuf) -> Result<PathBuf, String> {
    let root = std::env::var_os("H2_TAGS").filter(|v| !v.is_empty()).map_or(default, PathBuf::from);
    if root.join("extract.toml").is_file() {
        Ok(root)
    } else {
        Err(format!("Halo 2 is not extracted in {}: run h2 tags extract or set H2_TAGS", root.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disc_is_found_above_and_a_missing_one_is_said() {
        let main = tempfile::tempdir().unwrap();
        let crate_dir = main.path().join(".claude/worktrees/one/crates/games/h3-import");
        std::fs::create_dir_all(&crate_dir).unwrap();
        std::fs::create_dir_all(main.path().join("disc")).unwrap();
        std::fs::write(main.path().join("disc/a.iso"), b"").unwrap();
        assert_eq!(disc("IMPORT_CHECK_NO_VAR", "a.iso", &crate_dir).unwrap(), main.path().join("disc/a.iso"));
        let why = disc("IMPORT_CHECK_NO_VAR", "no-such-disc.iso", &crate_dir).unwrap_err();
        assert!(why.contains("no-such-disc.iso") && why.contains("IMPORT_CHECK_NO_VAR"), "{why}");
    }

    #[test]
    fn a_store_without_halo_2_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        if std::env::var_os("H2_TAGS").is_none() {
            assert!(halo2_tags(dir.path().to_owned()).unwrap_err().contains("h2 tags extract"));
            std::fs::write(dir.path().join("extract.toml"), b"").unwrap();
            assert_eq!(halo2_tags(dir.path().to_owned()).unwrap(), dir.path());
        }
    }
}
