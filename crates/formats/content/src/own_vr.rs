//! The VR numbers a person changed, kept in the data folder: the files of
//! `content/vr`, laid out as there, for an editor that has no checkout beside
//! it. The game reads the changed ones over the ones it was built with.
//!
//! Beside each file lies the shipped one it started as ([`SHIPPED`]). A file
//! still like that one was never changed, so the next version replaces it.
use std::io;
use std::path::{Path, PathBuf};

use crate::store::write_atomic;

const SHIPPED: &str = ".shipped";
/// The one file of numbers that shape the whole VR session.
pub const TUNING: &str = "tuning.vr.yaml";
/// The folder with a file for how each weapon is held.
pub const GRIPS: &str = "grips";

/// The folder, in `data_root`.
pub fn dir(data_root: &Path) -> PathBuf {
    data_root.join("vr")
}

/// Puts `shipped` (a path in the folder and its text) into `dir`. A file
/// somebody changed stays as it is.
pub fn lay_out(dir: &Path, shipped: &[(&str, &str)]) -> io::Result<()> {
    for &(path, text) in shipped {
        let (own, start) = (dir.join(path), dir.join(SHIPPED).join(path));
        for file in [&own, &start] {
            if let Some(parent) = file.parent() {
                hostfs::create_dir_all(parent)?;
            }
        }
        let was = hostfs::read_to_string(&start).ok();
        let now = hostfs::read_to_string(&own).ok();
        if now.is_none() || now.as_deref() != Some(text) && now == was {
            write_atomic(&own, text.as_bytes())?;
        }
        if was.as_deref() != Some(text) {
            write_atomic(&start, text.as_bytes())?;
        }
    }
    Ok(())
}

/// The text of the file at `path` in `dir`, if a person changed or added it.
pub fn changed(dir: &Path, path: &str) -> Option<String> {
    let now = hostfs::read_to_string(dir.join(path)).ok()?;
    let was = hostfs::read_to_string(dir.join(SHIPPED).join(path)).ok();
    (was.as_ref() != Some(&now)).then_some(now)
}

/// The changed files of `folder` in `dir`, by name: each path and its text.
pub fn changed_in(dir: &Path, folder: &str) -> Vec<(String, String)> {
    let files = hostfs::read_dir(dir.join(folder)).into_iter().flatten().flatten();
    let mut names: Vec<String> = files
        .filter_map(|f| f.file_name().into_string().ok())
        .filter(|name| name.ends_with(".yaml"))
        .map(|name| format!("{folder}/{name}"))
        .collect();
    names.sort();
    names.into_iter().filter_map(|path| Some((path.clone(), changed(dir, &path)?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_version_replaces_only_what_nobody_changed() {
        let root = std::env::temp_dir().join(format!("own-vr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = dir(&root);
        lay_out(&dir, &[(TUNING, "one"), ("grips/a.grip.yaml", "a1"), ("grips/b.grip.yaml", "b1")]).unwrap();
        assert!(changed(&dir, TUNING).is_none() && changed_in(&dir, GRIPS).is_empty());

        std::fs::write(dir.join("grips/a.grip.yaml"), "mine").unwrap();
        std::fs::write(dir.join("grips/new.grip.yaml"), "new").unwrap();
        lay_out(&dir, &[(TUNING, "two"), ("grips/a.grip.yaml", "a2"), ("grips/b.grip.yaml", "b2")]).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join(TUNING)).unwrap(), "two");
        assert_eq!(std::fs::read_to_string(dir.join("grips/b.grip.yaml")).unwrap(), "b2");
        let mine = [("grips/a.grip.yaml", "mine"), ("grips/new.grip.yaml", "new")];
        assert_eq!(changed_in(&dir, GRIPS), mine.map(|(p, t)| (p.to_owned(), t.to_owned())));
        assert!(changed(&dir, TUNING).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
