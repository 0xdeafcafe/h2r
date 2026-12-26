//! The text files the packages under `<data>/packages/` carry as `data`
//! items, for the game systems that read one kind of them: campaigns
//! (`campaigns/<key>/campaign.toml`) and skull sets
//! (`skulls/<name>.skulls.toml`).
//!
//! A package counts when the user's `set.toml` leaves it on, and every
//! package it `requires` too. What only the assembled set knows is not
//! decided here: a `requires` naming a package that is neither here nor
//! built in, and a package's `features`
//! (`workspace::GameSet`, docs/apps/studio/studio-redesign.md).
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use hostfs::PathExt;

use super::{Kind, MANIFEST_FILE, Manifest, SET_FILE, SetFile};

/// The folder of the data root the packages are in.
pub const DIR: &str = "packages";

/// One `data` item's file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataFile {
    /// The package's id, its folder's name.
    pub package: String,
    /// The package's display name.
    pub title: String,
    /// The item's source: a path in the package.
    pub source: String,
    /// The file's text, or why it could not be read.
    pub text: Result<String, String>,
}

impl DataFile {
    /// `package/source`: how a list and the log name the file.
    pub fn name(&self) -> String {
        format!("{}/{}", self.package, self.source)
    }
}

/// What [`data_files`] read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DataFiles {
    /// In the packages' load order, then the manifest's.
    pub files: Vec<DataFile>,
    /// What could not be read at all, a line each: a package whose manifest
    /// is refused, or the set file.
    pub problems: Vec<String>,
}

/// Every `data` item whose source `want` takes, from the packages that are
/// on under `data_root`. A source named twice in one package is one file.
pub fn data_files(data_root: &Path, want: &dyn Fn(&str) -> bool) -> DataFiles {
    let mut out = DataFiles::default();
    let root = data_root.join(DIR);
    let set = match hostfs::read_to_string(root.join(SET_FILE)) {
        Ok(text) => SetFile::from_toml(&text).unwrap_or_else(|e| {
            out.problems.push(format!("{e}; every package is on, in the default order"));
            SetFile::default()
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => SetFile::default(),
        Err(e) => {
            out.problems.push(format!("{SET_FILE}: {e}; every package is on, in the default order"));
            SetFile::default()
        }
    };
    let mut packages: Vec<(PathBuf, Manifest)> = Vec::new();
    let mut dirs: Vec<PathBuf> = hostfs::read_dir(&root)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join(MANIFEST_FILE).fs_is_file())
        .collect();
    dirs.sort();
    for dir in dirs {
        let folder = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let manifest = hostfs::read_to_string(dir.join(MANIFEST_FILE))
            .map_err(|e| e.to_string())
            .and_then(|t| Manifest::from_toml(&t).map_err(|e| e.to_string()));
        match manifest {
            Ok(m) if packages.iter().any(|(_, p)| p.package.id == m.package.id) => {
                out.problems.push(format!("package {folder}: another package is already named {:?}", m.package.id));
            }
            Ok(m) => packages.push((dir, m)),
            Err(e) => out.problems.push(format!("package {folder}: {e}")),
        }
    }
    let mut off: BTreeSet<String> = set.off.iter().cloned().collect();
    // A package that needs one that is off is off too, and so on up.
    while let Some((id, needs)) = packages.iter().map(|(_, m)| &m.package).find_map(|p| {
        let needs = p.requires.iter().find(|r| off.contains(*r))?;
        (!off.contains(&p.id)).then(|| (p.id.clone(), needs.clone()))
    }) {
        out.problems.push(format!("package {id}: needs {needs:?}, which is off"));
        off.insert(id);
    }
    packages.retain(|(_, m)| !off.contains(&m.package.id));
    packages.sort_by_key(|(_, m)| {
        let id = &m.package.id;
        (set.order.iter().position(|o| o == id).unwrap_or(usize::MAX), id.clone())
    });
    for (dir, m) in packages {
        let mut seen = BTreeSet::new();
        for source in m.items.iter().filter(|i| i.kind == Kind::Data).filter_map(|i| i.source.as_deref()) {
            if !want(source) || !seen.insert(source) {
                continue;
            }
            // `Manifest::validate` refused a source that leaves the package.
            let text = hostfs::read_to_string(dir.join(source)).map_err(|e| e.to_string());
            out.files.push(DataFile {
                package: m.package.id.clone(),
                title: m.package.name.clone(),
                source: source.to_owned(),
                text,
            });
        }
    }
    out
}

/// A parse error as one line for a list: the words, without the quoted
/// source lines a TOML error draws.
pub fn plain(why: &str) -> String {
    let quoted = |l: &str| l.split_once('|').is_some_and(|(n, _)| n.trim().bytes().all(|b| b.is_ascii_digit()));
    let words: Vec<&str> = why.lines().map(str::trim).filter(|l| !l.is_empty() && !quoted(l)).collect();
    words.join(": ")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Root(PathBuf);
    impl Root {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("h2-content-local-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join(DIR)).unwrap();
            Self(dir)
        }
        fn write(&self, path: &str, text: &str) {
            let path = self.0.join(DIR).join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        fn package(&self, id: &str, extra: &str, sources: &[&str]) {
            let mut text = format!("[package]\nformat = 1\nid = \"{id}\"\nname = \"The {id}\"\n{extra}\n");
            for s in sources {
                text += &format!("\n[[item]]\nkind = \"data\"\nsource = \"{s}\"\n");
                self.write(&format!("{id}/{s}"), &format!("{id}:{s}"));
            }
            self.write(&format!("{id}/{MANIFEST_FILE}"), &text);
        }
        fn read(&self) -> DataFiles {
            data_files(&self.0, &|s| s.starts_with("notes/"))
        }
    }
    impl Drop for Root {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn data_files_come_in_the_sets_order_and_only_the_kind_asked_for() {
        let root = Root::new("order");
        root.package("alpha", "", &["notes/one.txt", "other/two.txt"]);
        root.package("beta", "", &["notes/three.txt"]);
        root.package("gone", "", &["notes/four.txt"]);
        root.package("needs", "requires = [\"gone\"]", &["notes/five.txt"]);
        root.write("set.toml", "order = [\"beta\"]\noff = [\"gone\"]\n");
        let read = root.read();
        let names: Vec<String> = read.files.iter().map(DataFile::name).collect();
        assert_eq!(names, ["beta/notes/three.txt", "alpha/notes/one.txt"]);
        assert_eq!(read.files[0].title, "The beta");
        assert_eq!(read.files[0].text.as_deref(), Ok("beta:notes/three.txt"));
        assert_eq!(read.problems.len(), 1, "{:?}", read.problems);
        assert!(read.problems[0].contains("needs") && read.problems[0].contains("gone"));
    }

    #[test]
    fn a_toml_error_is_one_plain_line() {
        let why = "campaign manifest: TOML parse error at line 3, column 1\n  |\n3 | colour = 1\n  | ^^^^^^\nunknown field `colour`\n";
        assert_eq!(plain(why), "campaign manifest: TOML parse error at line 3, column 1: unknown field `colour`");
        assert_eq!(plain("no skull \"x\""), "no skull \"x\"");
    }

    #[test]
    fn what_cannot_be_read_is_named() {
        let root = Root::new("refused");
        assert_eq!(root.read(), DataFiles::default(), "no package, nothing to say");
        root.package("alpha", "", &["notes/one.txt"]);
        std::fs::remove_file(root.0.join(DIR).join("alpha/notes/one.txt")).unwrap();
        root.write("broken/package.toml", "[package]\nformat = 9\nid = \"broken\"\nname = \"x\"\n");
        root.write("set.toml", "colour = 1\n");
        let read = root.read();
        assert_eq!(read.files.len(), 1);
        assert!(read.files[0].text.is_err(), "a listed file that is not there says so");
        assert_eq!(read.problems.len(), 2, "{:?}", read.problems);
        assert!(read.problems[0].contains("set.toml") && read.problems[1].contains("broken"));
    }
}
