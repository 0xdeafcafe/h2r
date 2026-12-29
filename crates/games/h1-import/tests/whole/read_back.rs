//! What a store holds of a level after its import.

use h1_store::{LevelEntry, Store, View};
use import_check::Faults;
use import_check::store::Data;
use map::FourCC;
use tags::repo::closure;

/// The sandboxes a level is built under, each where the store offers it.
const SANDBOXES: [&str; 3] = ["halo1", "halo2", "halo3"];

/// A level as the store holds it.
pub struct Held {
    entry: LevelEntry,
    revision: String,
}

impl Held {
    /// Names what of the store `after` changed.
    pub fn unchanged(&self, after: &str, data: &Data, faults: &mut Faults) {
        self.still_there(after, data, faults);
        let Some(store) = faults.ok(format!("after {after}"), open(data)) else { return };
        if store.revision() != self.revision {
            faults.add(format!("{after} changed the store"));
        }
    }

    /// Names a change of the level's entry, or a tag it reaches that is
    /// gone.
    pub fn still_there(&self, after: &str, data: &Data, faults: &mut Faults) {
        let Some(mut store) = faults.ok(format!("after {after}"), open(data)) else { return };
        if store.level(&self.entry.stem) != Some(&self.entry) {
            faults.add(format!("{after} changed the level's entry"));
            return;
        }
        let mut view = View::new(store.repo(), &self.entry.variants);
        let reached = closure(&mut view, std::slice::from_ref(&self.entry.scenario));
        let Some(reached) = faults.ok(format!("after {after}, the level's tags"), reached) else { return };
        for (key, by) in &reached.missing {
            faults.add(format!("after {after} {by} names {key}, which the store does not hold"));
        }
    }
}

fn open(data: &Data) -> Result<Store, String> {
    Store::open(content::store::tags_root(data.path())).map_err(|e| format!("the store does not open: {e}"))
}

/// Names every error the store lists, and counts them.
pub fn errors(data: &Data, faults: &mut Faults) -> usize {
    let Some(store) = faults.ok("the errors", open(data)) else { return 0 };
    let lines = store.error_lines();
    for (level, key, why) in &lines {
        faults.add(format!("{level}: {key}: {}", why.unwrap_or("the level is refused for it")));
    }
    lines.iter().filter(|(_, _, why)| why.is_some()).count()
}

/// Reads the level back: its entry and every tag it reaches, its
/// structures, lightmaps and shaders among them.
pub fn level(data: &Data, stem: &str, faults: &mut Faults) -> Option<Held> {
    let mut store = faults.ok("read back", open(data))?;
    let entry = faults.ok("read back", store.level(stem).cloned().ok_or("the store has no entry for the level"))?;
    let revision = store.revision().to_owned();
    let mut view = View::new(store.repo(), &entry.variants);
    let reached = faults.ok("reading every tag the level reaches", closure(&mut view, std::slice::from_ref(&entry.scenario)))?;
    for (key, by) in &reached.missing {
        faults.add(format!("{by} names {key}, which the store does not hold"));
    }
    let count = |group: &[u8; 4]| reached.tags.iter().filter(|t| t.key.group == FourCC(*group)).count();
    let (structures, lightmaps, shaders) = (count(b"sbsp"), count(b"ltmp"), count(b"shad"));
    faults.note(format!("{} tags, {structures} structure(s), {shaders} shader(s)", reached.tags.len()));
    if structures == 0 {
        faults.add("the level reaches no structure");
    }
    if lightmaps < structures {
        faults.add(format!("{structures} structures and {lightmaps} lightmap tags"));
    }
    if shaders == 0 {
        faults.add("the level reaches no shader");
    }
    Some(Held { entry, revision })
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
    // Halo 2 has a beavercreek of its own.
    let Some(level) = faults.ok("the level to build", level_ref(&root, &format!("halo1/{stem}"))) else { return };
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
