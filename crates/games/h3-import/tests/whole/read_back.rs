//! What a store holds of a level after its import.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use h1_store::key::Game;
use h1_store::{LevelEntry, Store, View};
use h3_import::h3_store_bsp_dirs::files_of_level;
use import_check::Faults;
use import_check::store::Data;
use level_packs::{lightmap_bundle, texture_pack, water_pack};
use map::FourCC;
use tags::repo::closure;

/// The sandboxes a level is built under, each where the store offers it.
const SANDBOXES: [&str; 3] = ["halo2", "halo1", "halo3"];

/// A level as the store holds it.
pub struct Held {
    entry: LevelEntry,
    revision: String,
    /// Its packs and lightmaps, each with its length and when it was
    /// written.
    files: BTreeMap<PathBuf, (u64, std::time::SystemTime)>,
}

impl Held {
    /// Names what of the level `after` changed.
    pub fn unchanged(&self, after: &str, data: &Data, faults: &mut Faults) {
        let stem = &self.entry.stem;
        let Some(now) = faults.ok(format!("after {after}"), held(data, stem)) else { return };
        if now.entry != self.entry {
            faults.add(format!("{after} changed the level's entry"));
        }
        if now.revision != self.revision {
            faults.add(format!("{after} changed the store"));
        }
        self.same_files(after, &now, faults);
    }

    /// As [`Held::unchanged`], of a store that lists a failure: only the
    /// level's own entry and files.
    pub fn still_there(&self, after: &str, data: &Data, faults: &mut Faults) {
        let Some(now) = faults.ok(format!("after {after}"), held(data, &self.entry.stem)) else { return };
        if now.entry != self.entry {
            faults.add(format!("{after} changed the level's entry"));
        }
        self.same_files(after, &now, faults);
    }

    fn same_files(&self, after: &str, now: &Held, faults: &mut Faults) {
        let all: BTreeSet<&PathBuf> = self.files.keys().chain(now.files.keys()).collect();
        for file in all.into_iter().filter(|f| self.files.get(*f) != now.files.get(*f)) {
            faults.add(format!("{after} changed {}", name(file)));
        }
    }
}

/// The file with its folder, which names the level and the BSP.
fn name(file: &std::path::Path) -> String {
    let folder = file.parent().and_then(|p| p.file_name()).unwrap_or_default();
    format!("{}/{}", folder.to_string_lossy(), file.file_name().unwrap_or_default().to_string_lossy())
}

fn open(data: &Data) -> Result<Store, String> {
    Store::open_game(Game::Halo3, content::store::tags_root(data.path())).map_err(|e| format!("the store does not open: {e}"))
}

fn held(data: &Data, stem: &str) -> Result<Held, String> {
    let store = open(data)?;
    let entry = store.level(stem).cloned().ok_or("the store has no entry for the level")?;
    let mut files = BTreeMap::new();
    for file in files_of_level(data.path(), stem) {
        let stat = std::fs::metadata(&file).and_then(|m| Ok((m.len(), m.modified()?))).map_err(|e| format!("{}: {e}", name(&file)))?;
        files.insert(file, stat);
    }
    Ok(Held { entry, revision: store.revision().to_owned(), files })
}

/// Every error the store lists of the level and of the characters the
/// import shares between missions.
pub fn errors(data: &Data, stem: &str, faults: &mut Faults) {
    let Some(store) = faults.ok("the errors", open(data)) else { return };
    for (level, key, why) in store.error_lines() {
        if level != stem && !level.starts_with("shared-") {
            continue;
        }
        let of = if level == stem { String::new() } else { format!("{level}: ") };
        faults.add(format!("{of}{key}: {}", why.unwrap_or("the level is refused for it")));
    }
}

/// Reads the level back: its entry, every tag it reaches, and the
/// materials, water and lightmaps of each of its structures.
pub fn level(data: &Data, stem: &str, faults: &mut Faults) -> Option<Held> {
    let held = faults.ok("read back", held(data, stem))?;
    let mut store = faults.ok("read back", open(data))?;
    let mut view = View::new(store.repo(), &held.entry.variants);
    let reached = faults.ok("reading every tag the level reaches", closure(&mut view, std::slice::from_ref(&held.entry.scenario)))?;
    for (key, by) in &reached.missing {
        faults.add(format!("{by} names {key}, which the store does not hold"));
    }
    let count = |group: &[u8; 4]| reached.tags.iter().filter(|t| t.key.group == FourCC(*group)).count();
    let (structures, shaders) = (count(b"sbsp"), count(b"rmsh") + count(b"shad"));
    faults.note(format!("{} tags, {structures} structure(s), {shaders} shader(s)", reached.tags.len()));
    if structures == 0 {
        faults.add("the level reaches no structure");
    }
    if count(b"ltmp") < structures {
        faults.add(format!("{structures} structures and {} lightmap tags", count(b"ltmp")));
    }
    if shaders == 0 {
        faults.add("the level reaches no shader");
    }
    files(&held, stem, structures, faults);
    Some(held)
}

/// Reads each pack and lightmap whole. Those of `<stem>-bsp<N>` are what
/// the game loads for structure N; `<stem>-source-bsp<N>` are a joined
/// zone's parts.
fn files(held: &Held, stem: &str, structures: usize, faults: &mut Faults) {
    let mut textured = BTreeSet::new();
    let mut lit = BTreeSet::new();
    for file in held.files.keys() {
        let label = name(file);
        let own = label.starts_with(&format!("{stem}-bsp"));
        if file.extension().is_some_and(|e| e == lightmap_bundle::EXTENSION) {
            let Some(bundle) = faults.ok(&label, lightmap_bundle::Bundle::read(file)) else { continue };
            lit.insert(bundle.manifest.structure_checksum);
            continue;
        }
        if file.file_name().is_some_and(|n| n == water_pack::FILE) {
            faults.ok(&label, water_pack::Pack::read(file));
            continue;
        }
        if file.file_name().is_none_or(|n| n != texture_pack::FILE) {
            continue;
        }
        faults.ok(&label, texture_pack::Pack::read(file));
        if let Some(index) = faults.ok(&label, texture_pack::Index::open(file)).filter(|_| own) {
            textured.insert((label, index.structure_checksum()));
        }
    }
    if textured.len() < structures {
        faults.add(format!("{structures} structures and {} texture packs", textured.len()));
    }
    for (label, _) in textured.iter().filter(|(_, checksum)| !lit.contains(checksum)) {
        faults.add(format!("{label} has no lightmap of the same structure"));
    }
}

/// Lays the level's map out as the build the game loads does, under each
/// sandbox. One past the engine's limit is a fault that says what takes the
/// room.
pub fn sandboxes(data: &Data, stem: &str, faults: &mut Faults) {
    use workspace::level_sandbox::level_ref;
    use workspace::level_sandbox::size::measure;
    use workspace::sandbox::{checkout_dirs, read_dirs, resolve_in};

    let root = content::store::tags_root(data.path());
    let checkout = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3).expect("the repository");
    let Some(dirs) = faults.ok("the sandboxes", checkout_dirs(checkout).ok_or("the checkout has no sandbox files")) else { return };
    let Some(read) = faults.ok("the sandboxes", read_dirs(&dirs)) else { return };
    let Some(set) = faults.ok("the sandboxes", resolve_in(read, &root)) else { return };
    // Halo 2 has a zanzibar of its own.
    let Some(level) = faults.ok("the level to build", level_ref(&root, &format!("halo3/{stem}"))) else { return };
    for sandbox in SANDBOXES {
        if set.get(sandbox).is_none() {
            faults.note(format!("{sandbox} not offered"));
            continue;
        }
        let Some(size) = faults.attempt(format!("built under {sandbox}"), || measure(&root, &set, &level, sandbox)) else { continue };
        faults.note(format!("{sandbox} {} MiB", size.laid.total >> 20));
        if let Some(fault) = import_check::size::fault(size.laid.total, size.limit, &size.by_group()) {
            faults.add(format!("built under {sandbox}: {fault}"));
        }
        if size.laid.memory > size.laid.memory_limit {
            faults.add(format!("built under {sandbox}: tag memory {:#x}, and the most is {:#x}", size.laid.memory, size.laid.memory_limit));
        }
    }
}
