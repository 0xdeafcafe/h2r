//! A small JSON file under `<data>/studio` that belongs to the person, not to
//! a level or a package. Every open window shares it: a change locks the
//! file, reads what another window wrote, and writes it whole. The page is
//! one window with files of its own (`web::files`), and locks nothing.

#[cfg(feature = "native")]
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

use hostfs as fs;

pub(crate) struct Kept<T> {
    /// None in tests that give no data root: kept in memory only.
    file: Option<PathBuf>,
    now: T,
}

impl<T: Default + Serialize + DeserializeOwned> Kept<T> {
    /// `name` under the default data root; in a test, no file.
    pub(crate) fn named(name: &str) -> Self {
        if cfg!(test) {
            return Self { file: None, now: T::default() };
        }
        Self::at(&content::store::default_data_root(), name)
    }

    /// `name` under the data root `root`. A file that does not read is left
    /// as it is and nothing is kept from it: the first change says why.
    pub(crate) fn at(root: &Path, name: &str) -> Self {
        let file = root.join("studio").join(name);
        Self { now: Self::read(&file).unwrap_or_default(), file: Some(file) }
    }

    fn read(file: &Path) -> io::Result<T> {
        match fs::read(file) {
            Ok(data) => serde_json::from_slice(&data).map_err(|e| io::Error::other(format!("{}: {e}", file.display()))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
            Err(e) => Err(e),
        }
    }

    pub(crate) fn now(&self) -> &T {
        &self.now
    }

    /// Changes it with `f`, over what the file holds at that moment.
    pub(crate) fn change<R>(&mut self, f: impl FnOnce(&mut T) -> R) -> io::Result<R> {
        let Some(file) = &self.file else { return Ok(f(&mut self.now)) };
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir)?;
        }
        #[cfg(feature = "native")]
        let _held = {
            let lock = File::options().create(true).truncate(false).read(true).write(true).open(file.with_extension("lock"))?;
            lock.lock()?;
            lock
        };
        let mut now = Self::read(file)?;
        let out = f(&mut now);
        content::store::write_atomic(file, &serde_json::to_vec(&now)?)?;
        self.now = now;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_windows_keep_each_others_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = Kept::<Vec<String>>::at(dir.path(), "list.json");
        let mut b = Kept::<Vec<String>>::at(dir.path(), "list.json");
        a.change(|l| l.push("a".into())).unwrap();
        b.change(|l| l.push("b".into())).unwrap();
        assert_eq!(b.now(), &["a", "b"]);
        assert_eq!(Kept::<Vec<String>>::at(dir.path(), "list.json").now(), &["a", "b"]);
    }

    #[test]
    fn a_file_that_does_not_read_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("studio/list.json");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "not json").unwrap();
        let mut kept = Kept::<Vec<String>>::at(dir.path(), "list.json");
        assert!(kept.now().is_empty());
        assert!(kept.change(|l| l.push("a".into())).unwrap_err().to_string().contains("list.json"));
        assert_eq!(fs::read_to_string(&file).unwrap(), "not json");
    }
}
