//! The tag files of a store by their length, for [`crate::store_findings`].
//! A store has some 200,000 of them, and asking each for its length took six
//! seconds a package. They are asked once, and again when the store is another.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

pub(crate) struct StoreFiles {
    folders: Vec<PathBuf>,
    /// Length, folder and name, by length.
    files: Vec<(u64, u32, Box<str>)>,
}

/// When the store was last written: its extraction record, which every
/// extraction writes last, and the folder of its manifests.
type Stamp = [Option<(u64, SystemTime)>; 2];

struct Kept {
    store: PathBuf,
    stamp: Stamp,
    files: Arc<StoreFiles>,
}

fn stamp(store: &Path) -> Stamp {
    [tags::repo::store::EXTRACT_FILE, "maps"].map(|name| {
        let meta = hostfs::metadata(store.join(name)).ok()?;
        Some((meta.len(), meta.modified().ok()?))
    })
}

impl StoreFiles {
    /// Those of the store at `store`. Whoever asks while they are read waits
    /// for that read.
    pub(crate) fn of(store: &Path) -> Arc<Self> {
        static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
        let stamp = stamp(store);
        // A store with no record has nothing that says when it changes.
        if stamp[0].is_none() {
            return Arc::new(Self::read(store));
        }
        let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(kept) = kept.as_ref()
            && kept.store == store
            && kept.stamp == stamp
        {
            return Arc::clone(&kept.files);
        }
        let files = Arc::new(Self::read(store));
        *kept = Some(Kept { store: store.to_owned(), stamp, files: Arc::clone(&files) });
        files
    }

    fn read(store: &Path) -> Self {
        let mut out = Self { folders: vec![store.join("tags")], files: Vec::new() };
        let mut next = 0;
        while let Some(folder) = out.folders.get(next).cloned() {
            let at = next as u32;
            next += 1;
            let Ok(read) = hostfs::read_dir(&folder) else { continue };
            for e in read.flatten() {
                // A link is not followed: the store's tree is folders and files.
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    out.folders.push(e.path());
                    continue;
                }
                let (Ok(meta), Some(name)) = (e.metadata(), e.file_name().to_str().map(Box::from)) else { continue };
                out.files.push((meta.len(), at, name));
            }
        }
        out.files.sort_unstable();
        out
    }

    /// The files of `len` bytes.
    pub(crate) fn as_long_as(&self, len: u64) -> impl Iterator<Item = PathBuf> + '_ {
        let from = self.files.partition_point(|(l, ..)| *l < len);
        self.files[from..]
            .iter()
            .take_while(move |(l, ..)| *l == len)
            .map(|(_, folder, name)| self.folders[*folder as usize].join(&**name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_store_is_listed_again_only_when_it_was_written() {
        let t = std::env::temp_dir().join(format!("store-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let folder = t.join("tags").join("invented");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.jpt!"), [1u8; 30]).unwrap();
        std::fs::write(folder.join("b.jpt!"), [1u8; 31]).unwrap();
        std::fs::write(t.join(tags::repo::store::EXTRACT_FILE), "one").unwrap();
        let first = StoreFiles::of(&t);
        assert_eq!(first.as_long_as(30).collect::<Vec<_>>(), [folder.join("a.jpt!")]);
        assert_eq!(first.as_long_as(29).count(), 0);
        assert!(Arc::ptr_eq(&first, &StoreFiles::of(&t)), "nothing was written");
        // An extraction adds a tag and writes its record.
        std::fs::write(folder.join("c.jpt!"), [2u8; 30]).unwrap();
        std::fs::write(t.join(tags::repo::store::EXTRACT_FILE), "the second").unwrap();
        assert_eq!(StoreFiles::of(&t).as_long_as(30).count(), 2);
        let _ = std::fs::remove_dir_all(&t);
    }
}
