//! Reading a package from its folder, and `package.check`: what is wrong
//! with a package or a set of them before any map is built.
use hostfs::PathExt;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use content_hash::Sha256;
use content::package::{
    Kind, LOCK_FILE, Lock, MANIFEST_FILE, Manifest, Maps, Package, PackageError,
};

use crate::build::Loaded;
use crate::builders::{self, Job, overrides_whole};

/// A source larger than this is refused: the content store's cap.
pub const MAX_FILE_BYTES: u64 = 64 << 20;

/// Why a package folder cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadError {
    pub dir: PathBuf,
    pub why: String,
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.dir.display(), self.why)
    }
}
impl std::error::Error for LoadError {}

impl Loaded {
    /// The package in `dir`: `package.toml` and every file it names. The
    /// lock is made from the files as they are; compare it with the one on
    /// disc ([`read_lock`], [`lock_findings`]).
    pub fn from_dir(dir: &Path) -> Result<Self, LoadError> {
        let fail = |why: String| LoadError {
            dir: dir.to_owned(),
            why,
        };
        let text = hostfs::read_to_string(dir.join(MANIFEST_FILE))
            .map_err(|e| fail(format!("{MANIFEST_FILE}: {e}")))?;
        let manifest = Manifest::from_toml(&text).map_err(|e| fail(e.to_string()))?;
        let mut files = BTreeMap::new();
        let art = crate::bitmap_images::art_files(&manifest);
        for name in manifest.files() {
            match hostfs::read(dir.join(name)) {
                Ok(bytes) => {
                    files.insert(name.to_owned(), bytes);
                }
                // Art not made yet: the `bitmap-images` build skips or
                // names it (`bitmap_images`, "Missing art").
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && art.inputs.contains(name) => {}
                Err(e) => return Err(fail(format!("{name}: {e}"))),
            }
        }
        // The other PNGs of the art directories: they decide whether the
        // art is there at all.
        for sub in &art.dirs {
            let Ok(read) = hostfs::read_dir(dir.join(sub)) else {
                continue;
            };
            let mut found: Vec<_> = read.flatten().collect();
            found.sort_by_key(|e| e.file_name());
            for e in found {
                let Some(file) = e.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                let name = if sub.is_empty() { file } else { format!("{sub}/{file}") };
                if e.path().fs_is_file() && crate::bitmap_images::is_png(&name) && !files.contains_key(&name) {
                    let bytes = hostfs::read(e.path()).map_err(|x| fail(format!("{name}: {x}")))?;
                    files.insert(name, bytes);
                }
            }
        }
        let lock = Lock::new(
            files
                .iter()
                .map(|(n, b)| (n.clone(), Sha256::of(b)))
                .collect(),
        );
        let package =
            Package::new(manifest, lock).map_err(|e: PackageError| fail(e.to_string()))?;
        // The package's shared assets are not an item: kept apart from the
        // lock, for the tag workspace's project (`maps::SharedSpec`).
        let shared = dir.join(crate::maps::SHARED_FILE);
        if shared.fs_is_file() {
            let bytes = hostfs::read(&shared)
                .map_err(|e| fail(format!("{}: {e}", crate::maps::SHARED_FILE)))?;
            files.insert(crate::maps::SHARED_FILE.to_owned(), bytes);
        }
        Ok(Self { package, files })
    }
}

impl Loaded {
    /// The package whose files are `files`, by path in the package:
    /// `package.toml` and every file it names (a baked package). `name`
    /// says where it came from in an error.
    pub fn from_files(name: &str, files: &BTreeMap<String, Vec<u8>>) -> Result<Self, LoadError> {
        let fail = |why: String| LoadError {
            dir: PathBuf::from(name),
            why,
        };
        let text = files
            .get(MANIFEST_FILE)
            .ok_or_else(|| fail(format!("no {MANIFEST_FILE}")))?;
        let text = std::str::from_utf8(text).map_err(|e| fail(format!("{MANIFEST_FILE}: {e}")))?;
        let manifest = Manifest::from_toml(text).map_err(|e| fail(e.to_string()))?;
        let mut named = BTreeMap::new();
        let art = crate::bitmap_images::art_files(&manifest);
        for file in manifest.files() {
            match files.get(file) {
                Some(bytes) => {
                    named.insert(file.to_owned(), bytes.clone());
                }
                None if art.inputs.contains(file) => {}
                None => return Err(fail(format!("{file}: not in the package"))),
            }
        }
        for (file, bytes) in files {
            if crate::bitmap_images::is_png(file)
                && art.dirs.iter().any(|d| crate::bitmap_images::in_dir(file, d))
                && !named.contains_key(file)
            {
                named.insert(file.clone(), bytes.clone());
            }
        }
        let lock = Lock::new(
            named
                .iter()
                .map(|(n, b)| (n.clone(), Sha256::of(b)))
                .collect(),
        );
        let package =
            Package::new(manifest, lock).map_err(|e: PackageError| fail(e.to_string()))?;
        Ok(Self {
            package,
            files: named,
        })
    }
}

/// The `package.lock` beside the manifest, if there is one.
pub fn read_lock(dir: &Path) -> Result<Option<Lock>, LoadError> {
    let path = dir.join(LOCK_FILE);
    match hostfs::read_to_string(&path) {
        Ok(text) => Lock::from_toml(&text).map(Some).map_err(|e| LoadError {
            dir: dir.to_owned(),
            why: e.to_string(),
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(LoadError {
            dir: dir.to_owned(),
            why: format!("{LOCK_FILE}: {e}"),
        }),
    }
}

/// How a lock on disc differs from the files: one line per file.
pub fn lock_findings(on_disc: &Lock, actual: &Lock) -> Vec<String> {
    let mut out = Vec::new();
    for (name, hash) in &actual.files {
        match on_disc.files.get(name) {
            None => out.push(format!("{name}: not in {LOCK_FILE}")),
            Some(h) if h != hash => {
                out.push(format!("{name}: {LOCK_FILE} has {h}, the file is {hash}"))
            }
            Some(_) => {}
        }
    }
    for name in on_disc.files.keys() {
        if !actual.files.contains_key(name) {
            out.push(format!("{name}: in {LOCK_FILE}, no longer in the manifest"));
        }
    }
    out
}

/// One thing `check` found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub package: String,
    /// The item's place in the manifest, when it is about one.
    pub item: Option<usize>,
    pub file: Option<String>,
    pub line: Option<usize>,
    pub what: String,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.package)?;
        if let Some(i) = self.item {
            write!(f, " item {i}")?;
        }
        if let Some(file) = &self.file {
            write!(f, " {file}")?;
            if let Some(l) = self.line {
                write!(f, " line {l}")?;
            }
        }
        write!(f, ": {}", self.what)
    }
}

/// Everything wrong with one package that needs no map: an item with no
/// builder, a missing or oversize source, a source its builder refuses, a
/// `replaces` its builder cannot act on, a new tag outside the
/// package's own folder.
pub fn check_package(loaded: &Loaded) -> Vec<Finding> {
    let manifest = &loaded.package.manifest;
    let package = manifest.package.id.clone();
    let mut out = Vec::new();
    for (index, item) in manifest.items.iter().enumerate() {
        let found = |line: Option<usize>, what: String| Finding {
            package: package.clone(),
            item: Some(index),
            file: item.source.clone(),
            line,
            what,
        };
        let Some(builder) = builders::builder(item.kind) else {
            out.push(found(
                None,
                format!("{:?} has no builder in this build", item.kind),
            ));
            continue;
        };
        if let Some(want) = &item.replaces
            && !overrides_whole(item.kind)
        {
            out.push(found(
                None,
                format!(
                    "`replaces` ({want}) is for a `tag` item: the {} builder writes its tags through the map and overrides nothing whole",
                    builder.name
                ),
            ));
            continue;
        }
        let source: &[u8] = match &item.source {
            Some(path) => match loaded.files.get(path) {
                Some(b) if b.len() as u64 > MAX_FILE_BYTES => {
                    out.push(found(
                        None,
                        format!("{} bytes: over the {MAX_FILE_BYTES} a file may be", b.len()),
                    ));
                    continue;
                }
                Some(b) => b,
                None => {
                    out.push(found(None, format!("the package has no file {path:?}")));
                    continue;
                }
            },
            None => &[],
        };
        let job = Job {
            item,
            source,
            files: &loaded.files,
        };
        if let Err(f) = (builder.check)(&job) {
            out.push(found(f.line, format!("{}: {}", builder.name, f.why)));
        }
        if let Some(why) = outside_its_folder(manifest, &job) {
            out.push(found(None, why));
        }
    }
    out
}

/// Why the tag that `job`'s item makes may not have the path it has, if it
/// may not: a package's new tags are in a folder of its own
/// (docs/formats/content/package-paths.md). What the item changes or brings
/// in from another level is not new, and keeps the game's path.
fn outside_its_folder(manifest: &Manifest, job: &Job<'_>) -> Option<String> {
    if !job.item.adds_tag() {
        return None;
    }
    let key = added_tag(job.item)?;
    if manifest.may_make(&key.path) || replaces_the_games(job) {
        return None;
    }
    Some(match manifest.own_path(&key.path) {
        Some(own) => format!("{} is a new tag outside the package's own folder: it is to be called {own}", key.path),
        None => format!("{} is in the folder of another package's own tags, and this package has no folder", key.path),
    })
}

/// Tags of ours that a level has one of, by the name the game looks for in
/// every level: its clouds and its far world.
const LEVELS_OWN: [[u8; 4]; 2] = [*b"clds", *b"wrld"];

/// Whether `job`'s item, which names no `replaces`, is still not a new tag:
/// a level's clouds, one brought from another level, a sound heard in place of
/// the game's, or the mouths of one.
fn replaces_the_games(job: &Job<'_>) -> bool {
    if added_tag(job.item).is_some_and(|key| LEVELS_OWN.contains(&key.group.0)) {
        return true;
    }
    if job.item.kind == Kind::Tag && crate::tagitem::taken(job.source).is_some() {
        return true;
    }
    job.item.kind == Kind::Sound
        && (crate::sound::doc_of(job).is_ok_and(|doc| doc.replace) || crate::sound::mouths_of(job).is_ok_and(|mouths| mouths.is_some()))
}

/// Files and folders in `dir` a package may not hold, by name (a package
/// is data we can ship: no cache map, tag bundle, disc file, voice dataset
/// or model weights), whether the manifest names them or not.
pub fn forbidden_files(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(read) = hostfs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = read.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let path = e.path();
            let rel = hostfs::slash_path(path.strip_prefix(root).unwrap_or(&path));
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            if path.fs_is_dir() {
                if matches!(
                    name.as_str(),
                    "dataset" | "datasets" | "voice-dataset" | "weights"
                ) {
                    out.push(format!("{rel}: a voice dataset or model weights folder"));
                } else {
                    walk(root, &path, out);
                }
                continue;
            }
            let what = match path.extension().and_then(|x| x.to_str()) {
                Some(x) => match x.to_ascii_lowercase().as_str() {
                    "map" => Some("a cache map"),
                    "h2tag" => Some("a .h2tag bundle"),
                    "xbe" | "iso" | "xiso" => Some("disc files"),
                    "safetensors" | "ckpt" | "pt" | "pth" => Some("model weights"),
                    "h2lm" => Some("a lightmap bundle (each machine bakes its own from the recipe)"),
                    "h2gi" => Some("a light transport cache (each machine bakes its own)"),
                    "h2lb" => Some("a live sun bounce file (each machine bakes its own)"),
                    _ => None,
                },
                None => None,
            };
            let what = what.or_else(|| starts_as_weights(&path).then_some("model weights"));
            if let Some(what) = what {
                out.push(format!("{rel}: {what}"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out
}

/// Whether the file at `path` is model weights under another name.
fn starts_as_weights(path: &Path) -> bool {
    use std::io::Read;
    let mut start = Vec::new();
    hostfs::File::open(path).is_ok_and(|f| f.take(crate::h2pkg::WEIGHTS_HEAD as u64).read_to_end(&mut start).is_ok()) && crate::h2pkg::model_weights(&start)
}

/// Files of `loaded` that the tag store at `store` holds
/// (docs/tools/workspace/asset-store.md, "Rules and limits"): a raw resource by that
/// SHA-256 (`<store>/raw/<hh>/<sha256>`), or a tag file with those bytes
/// (`<store>/tags/**`, read only where one is as long as a file of the
/// package). The user's own store is the retail list on their machine: no
/// list of the disc's hashes is shipped. Each finding names the file and
/// the item that names it. A store that is not there names nothing.
pub fn store_findings(store: &Path, loaded: &Loaded) -> Vec<Finding> {
    let manifest = &loaded.package.manifest;
    let found = |file: &str, hash: &str, what: &str| Finding {
        package: manifest.package.id.clone(),
        item: manifest
            .items
            .iter()
            .position(|i| i.source.as_deref() == Some(file) || i.inputs.iter().any(|x| x == file)),
        file: Some(file.to_owned()),
        line: None,
        what: format!(
            "{what} of the store, by its SHA-256 {hash}: a package never holds the store's bytes"
        ),
    };
    // Files not yet found in the store, by length.
    let mut by_len: BTreeMap<u64, Vec<(&str, String)>> = BTreeMap::new();
    let mut out = Vec::new();
    for (path, bytes) in &loaded.files {
        let hash = Sha256::of(bytes).to_string();
        if store.join("raw").join(&hash[..2]).join(&hash).fs_is_file() {
            out.push(found(path, &hash, "a raw resource"));
        } else if !bytes.is_empty() {
            by_len
                .entry(bytes.len() as u64)
                .or_default()
                .push((path.as_str(), hash));
        }
    }
    if by_len.is_empty() {
        return out;
    }
    let files = crate::store_files::StoreFiles::of(store);
    for (len, mut want) in by_len {
        for path in files.as_long_as(len) {
            if want.is_empty() {
                break;
            }
            let Ok(bytes) = hostfs::read(&path) else { continue };
            let hash = Sha256::of(&bytes).to_string();
            want.retain(|(file, h)| {
                if *h != hash {
                    return true;
                }
                out.push(found(file, &hash, "a tag file"));
                false
            });
        }
    }
    out
}

fn overlap(a: &Maps, b: &Maps) -> bool {
    use content::package::MapScope::All;
    match (a, b) {
        (Maps::Scope(All), _) | (_, Maps::Scope(All)) => true,
        (Maps::Scope(x), Maps::Scope(y)) => x == y,
        (Maps::Names(x), Maps::Names(y)) => x
            .iter()
            .any(|x| y.iter().any(|y| x.eq_ignore_ascii_case(y))),
        // A map's name does not say its class: assume it can be.
        _ => true,
    }
}

/// The tag a `tag`, `bitmap`, `model` or `sound` item adds (a `model`'s is
/// its `hlmt` or `vehi`, a `sound`'s its `snd!`), from the manifest alone. A `bitmap`
/// painted over one the map has adds none ([`painted_tag`]).
pub fn added_tag(item: &content::package::Item) -> Option<tags::repo::TagKey> {
    let path = item.tag.as_deref()?.replace('/', "\\");
    let group = match item.kind {
        Kind::Bitmap if item.like.is_some() => return None,
        Kind::Bitmap => map::FourCC(*b"bitm"),
        Kind::Model if path.starts_with("vehi:") => {
            return Some(tags::repo::TagKey::new(map::FourCC(*b"vehi"), path[5..].to_owned()));
        }
        Kind::Model => map::FourCC(*b"hlmt"),
        Kind::Sound => map::FourCC(*b"snd!"),
        Kind::Tag => crate::tagitem::group_of_source(item.source.as_deref()?).ok()?,
        _ => return None,
    };
    Some(tags::repo::TagKey::new(group, path))
}

/// The bitmap of the map that a `bitmap` item is painted over: one image of
/// it, `like`, is the item's.
pub fn painted_tag(item: &content::package::Item) -> Option<tags::repo::TagKey> {
    item.like.filter(|_| item.kind == Kind::Bitmap)?;
    let path = item.tag.as_deref()?.replace('/', "\\");
    Some(tags::repo::TagKey::new(map::FourCC(*b"bitm"), path))
}

fn adds(item: &content::package::Item) -> Option<(String, String)> {
    let key = added_tag(item)?;
    Some((tags::defs::fourcc_text(key.group), key.path))
}

/// Two items, in the same package or different ones, that add the same tag
/// path, or override the same asset whole, for maps they could share: on a
/// map they share the later package is off, so `check` names both before it.
pub fn check_set(packages: &[Loaded]) -> Vec<Finding> {
    let mut seen: BTreeMap<(String, String), Vec<(&str, usize, &Maps)>> = BTreeMap::new();
    let mut overridden: BTreeMap<(String, String), Vec<(&str, usize, &Maps)>> = BTreeMap::new();
    let mut out = Vec::new();
    for p in packages {
        let id = p.package.manifest.package.id.as_str();
        for (i, item) in p.package.manifest.items.iter().enumerate() {
            let Some(key) = adds(item) else { continue };
            if item.replaces.is_some() {
                // Two packages override one asset whole: the later is off
                // where their maps meet.
                let list = overridden.entry(key.clone()).or_default();
                if let Some((first, fi)) = list
                    .iter()
                    .find(|(_, _, m)| overlap(m, &item.maps))
                    .map(|(p, i, _)| (*p, *i))
                {
                    out.push(Finding {
                        package: id.to_owned(),
                        item: Some(i),
                        file: item.source.clone(),
                        line: None,
                        what: format!(
                            "overrides {}.{}, which package {first:?} item {fi} overrides too",
                            key.1, key.0
                        ),
                    });
                }
                list.push((id, i, &item.maps));
                continue;
            }
            let list = seen.entry(key.clone()).or_default();
            if let Some((first, fi, _)) = list.iter().find(|(_, _, m)| overlap(m, &item.maps)) {
                out.push(Finding {
                    package: id.to_owned(),
                    item: Some(i),
                    file: item.source.clone(),
                    line: None,
                    what: format!(
                        "adds tag {}.{}, which package {first:?} item {fi} adds too",
                        key.1, key.0
                    ),
                });
            }
            list.push((id, i, &item.maps));
        }
    }
    out
}
