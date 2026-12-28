//! What the World's tools wrote, kept from one visit to the next
//! (docs/apps/studio-web/web-editor.md, "What is kept"): the page's host
//! has a copy of every file under [`DATA`], and hands them back when the
//! page opens. This side finds what changed since it was last handed over.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::Path;

use hostfs::portable as fs;

use super::files::{DATA, Files, data_file};

/// The structures cut out of the visitor's disc: the page keeps them itself,
/// marked as built from it (docs/apps/studio/structure-pack.md, "In the
/// browser").
pub(crate) const STRUCTURES: &str = "/data/packages/disc-structures";

/// A file of ours by its path, and its bytes; none for one that is gone.
pub type Changed = (String, Option<Vec<u8>>);

/// What the page's host has.
#[derive(Debug, Default)]
pub struct Kept {
    /// The files' count of changes when they were last looked over.
    seen: u64,
    /// The sum of each file the host has.
    has: BTreeMap<String, u64>,
}

fn sum(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// Every file under `folder`, by its path.
pub(crate) fn walk(folder: &Path, out: &mut Vec<(String, Vec<u8>)>) -> io::Result<()> {
    walk_but(folder, None, out)
}

/// [`walk`], without what the folder `skipped` has.
fn walk_but(folder: &Path, skipped: Option<&Path>, out: &mut Vec<(String, Vec<u8>)>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        if skipped == Some(path.as_path()) {
            continue;
        }
        if entry.file_type()?.is_dir() {
            walk_but(&path, skipped, out)?;
        } else {
            out.push((hostfs::slash_path(&path), fs::read(&path)?));
        }
    }
    Ok(())
}

impl Kept {
    /// Puts back the file the host has at `path`. One written since the page
    /// opened stays as it is.
    pub fn put_back(&mut self, files: &Files, path: &str, bytes: &[u8]) -> io::Result<()> {
        if !data_file(path) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{path} is not one of Studio's files")));
        }
        self.has.insert(path.to_owned(), sum(bytes));
        files.in_written(|| {
            if fs::exists(path)? {
                return Ok(());
            }
            if let Some(folder) = Path::new(path).parent() {
                fs::create_dir_all(folder)?;
            }
            fs::write(path, bytes)
        })
    }

    /// Takes what the host has at `path` since another wrote it there, the
    /// game or a second tab; none when it is gone. A file changed here since
    /// it was last handed over stays. Whether it was taken.
    pub fn take(&mut self, files: &Files, path: &str, bytes: Option<&[u8]>) -> io::Result<bool> {
        if !data_file(path) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{path} is not one of Studio's files")));
        }
        let had = self.has.get(path).copied();
        let taken = files.in_written(|| -> io::Result<bool> {
            let here = if fs::exists(path)? { Some(sum(&fs::read(path)?)) } else { None };
            if here != had {
                return Ok(false);
            }
            match bytes {
                Some(bytes) => {
                    if let Some(folder) = Path::new(path).parent() {
                        fs::create_dir_all(folder)?;
                    }
                    fs::write(path, bytes)?;
                }
                None if here.is_some() => fs::remove_file(path)?,
                None => {}
            }
            Ok(true)
        })?;
        if taken {
            match bytes {
                Some(bytes) => self.has.insert(path.to_owned(), sum(bytes)),
                None => self.has.remove(path),
            };
        }
        Ok(taken)
    }

    /// The files the host does not have as they are, and those it has that
    /// are gone. They count as handed over.
    pub fn changed(&mut self, files: &Files) -> Vec<Changed> {
        let now = files.changes();
        if now == self.seen {
            return Vec::new();
        }
        self.seen = now;
        let mut all = Vec::new();
        let read = files.in_written(|| if fs::exists(DATA)? { walk_but(Path::new(DATA), Some(Path::new(STRUCTURES)), &mut all) } else { Ok(()) });
        if read.is_err() {
            // Half a list would take the rest for gone.
            return Vec::new();
        }
        let here: BTreeSet<&str> = all.iter().map(|(path, _)| path.as_str()).collect();
        let gone: Vec<String> = self.has.keys().filter(|path| !here.contains(path.as_str())).cloned().collect();
        let mut out = Vec::new();
        for (path, bytes) in all {
            let sum = sum(&bytes);
            if self.has.insert(path.clone(), sum) != Some(sum) {
                out.push((path, Some(bytes)));
            }
        }
        for path in gone {
            self.has.remove(&path);
            out.push((path, None));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_changed_is_handed_over_once() {
        let files = Files::new();
        let mut kept = Kept::default();
        assert!(kept.changed(&files).is_empty());
        files.in_written(|| {
            fs::create_dir_all("/data/packages/a").unwrap();
            fs::write("/data/packages/a/one", "1").unwrap();
            fs::write("/elsewhere", "2").unwrap();
        });
        assert_eq!(kept.changed(&files), [("/data/packages/a/one".to_owned(), Some(b"1".to_vec()))]);
        assert!(kept.changed(&files).is_empty(), "nothing changed since");
        files.in_written(|| fs::write("/data/packages/a/one", "1").unwrap());
        assert!(kept.changed(&files).is_empty(), "written again as it was");
        files.in_written(|| fs::remove_file("/data/packages/a/one").unwrap());
        assert_eq!(kept.changed(&files), [("/data/packages/a/one".to_owned(), None)]);
    }

    #[test]
    fn what_another_wrote_is_taken_unless_it_changed_here() {
        let files = Files::new();
        let mut kept = Kept::default();
        let castle = "/data/map-variants/lockout/castle.h2mapvariant";
        assert!(kept.take(&files, castle, Some(b"1")).unwrap());
        assert!(kept.changed(&files).is_empty(), "the host has it");
        assert!(kept.take(&files, castle, Some(b"2")).unwrap());
        assert_eq!(files.in_written(|| fs::read(castle).unwrap()), b"2");
        files.in_written(|| fs::write(castle, "mine").unwrap());
        assert!(!kept.take(&files, castle, Some(b"3")).unwrap());
        assert_eq!(kept.changed(&files), [(castle.to_owned(), Some(b"mine".to_vec()))]);
        assert!(kept.take(&files, castle, None).unwrap());
        assert!(!files.in_written(|| fs::exists(castle).unwrap()));
        assert!(kept.changed(&files).is_empty());
        assert!(kept.take(&files, "/maps/a.map", None).is_err());
    }

    #[test]
    fn structures_cut_out_of_the_disc_are_not_handed_over() {
        assert_eq!(STRUCTURES, format!("{DATA}/{}", structure_pack::pack::FOLDER));
        let files = Files::new();
        let mut kept = Kept::default();
        files.in_written(|| {
            fs::create_dir_all(STRUCTURES).unwrap();
            fs::write(format!("{STRUCTURES}/structures.h2s"), "disc").unwrap();
            fs::write("/data/packages/mine", "1").unwrap();
        });
        assert_eq!(kept.changed(&files), [("/data/packages/mine".to_owned(), Some(b"1".to_vec()))]);
    }

    #[test]
    fn what_comes_back_is_not_handed_over_again_and_covers_nothing_newer() {
        let files = Files::new();
        let mut kept = Kept::default();
        kept.put_back(&files, "/data/packages/a/one", b"old").unwrap();
        assert!(kept.changed(&files).is_empty());
        files.in_written(|| fs::write("/data/packages/a/two", "new").unwrap());
        kept.put_back(&files, "/data/packages/a/two", b"old").unwrap();
        assert_eq!(kept.changed(&files), [("/data/packages/a/two".to_owned(), Some(b"new".to_vec()))]);
        for path in ["/maps/a.map", "/database", "/data/../maps/a.map", r"/data/..\maps\a.map"] {
            assert!(kept.put_back(&files, path, b"x").is_err(), "{path}");
        }
    }
}
