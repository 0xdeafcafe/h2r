//! Incremental, read-only inventory of a Campaign Evolved installation.
//!
//! The worker owns all container handles. Pollers only copy events newer than
//! their cursor; no decompression or filesystem work happens on the UI thread.
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
const FILE_BATCH: usize = 512;
// Full tag trees can be very large. Keep the inventory responsive and bounded;
// an oversized asset can be inspected separately when it is opened.
const MAX_EAGER_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Default)]
struct State {
    events: Vec<Value>,
    found: usize,
    indexed: usize,
    total: usize,
    decoded: usize,
    processed: usize,
    current: Option<String>,
    done: bool,
    assets: HashMap<(String, String), Asset>,
    opens_pending: usize,
}

/// One cancellable folder scan. Clones refer to the same worker and journal.
#[derive(Clone)]
pub struct Scan {
    id: u64,
    state: Arc<Mutex<State>>,
    cancelled: Arc<AtomicBool>,
    defs_path: Option<PathBuf>,
}

impl Scan {
    pub fn start(path: PathBuf, defs: Option<PathBuf>) -> Self {
        let defs = defs.or_else(|| std::env::var_os("H2_CAMPAIGN_EVOLVED_DEFS").map(PathBuf::from));
        let scan = Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            state: Arc::new(Mutex::new(State::default())),
            cancelled: Arc::new(AtomicBool::new(false)),
            defs_path: defs.clone(),
        };
        let worker = scan.clone();
        std::thread::spawn(move || worker.run(&path, defs.as_deref()));
        scan
    }

    pub fn cancel(&self) {
        let _state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    /// Returns only events at or after `cursor`; an invalid cursor resets to 0.
    pub fn snapshot(&self, cursor: usize) -> Value {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let from = if cursor <= state.events.len() {
            cursor
        } else {
            0
        };
        let mut end = from;
        let mut rows = 0usize;
        while end < state.events.len() && end - from < 256 && rows < 1024 {
            rows += state.events[end]
                .get("files")
                .and_then(Value::as_array)
                .map_or(1, Vec::len);
            end += 1;
        }
        json!({"id": self.id, "cursor": end, "done": state.done, "has_more": end < state.events.len(),
            "containers_found": state.found, "containers_indexed": state.indexed,
            "assets_total": state.total, "assets_decoded": state.decoded, "assets_processed": state.processed,
            "opens_pending": state.opens_pending,
            "current": state.current, "events": &state.events[from..end]})
    }

    fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Schedule a full decode of an indexed asset without blocking the caller.
    pub fn open_asset(&self, container: &str, name: &str) -> Result<(), String> {
        if self.stopped() {
            return Err("scan is cancelled".into());
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if self.stopped() {
            return Err("scan is cancelled".into());
        }
        if self.stopped() {
            return Err("scan is cancelled".into());
        }
        let asset = state
            .assets
            .get(&(container.to_owned(), name.to_owned()))
            .cloned()
            .ok_or_else(|| "asset is not indexed in this scan".to_owned())?;
        if state.opens_pending >= 4 {
            return Err("four asset opens are already in progress".into());
        }
        state.opens_pending += 1;
        state
            .events
            .push(json!({"kind":"asset", "container":container, "name":name, "status":"opening"}));
        drop(state);
        let worker = self.clone();
        let path = PathBuf::from(container);
        std::thread::spawn(move || {
            let result = (|| {
                let defs = worker
                    .defs_path
                    .as_deref()
                    .map(campaign_evolved_tags::Definitions::load_dir)
                    .transpose()
                    .map_err(|e| e.to_string())?;
                let mut container =
                    campaign_evolved_map::Container::open(&path).map_err(|e| e.to_string())?;
                // The install may have changed since indexing: resolve the name again.
                let bulk = format!("{}.ubulk", asset.name);
                let chunk = container
                    .package(&bulk)
                    .ok_or_else(|| "asset no longer exists in container".to_owned())?
                    .chunk as usize;
                let payload = container.read_chunk(chunk).map_err(|e| e.to_string())?;
                Ok::<_, String>(decode_asset(&path, &asset, &payload, defs.as_ref()))
            })();
            let mut state = worker.state.lock().unwrap_or_else(|e| e.into_inner());
            state.opens_pending -= 1;
            if !worker.stopped() {
                let mut row = match result {
                    Ok((row, _)) => row,
                    Err(error) => {
                        json!({"kind":"asset", "container":path.to_string_lossy(), "name":asset.name, "class":asset.class, "size":asset.size, "error":error})
                    }
                };
                row["status"] = json!("opened");
                state.events.push(row);
            }
        });
        Ok(())
    }
    fn event(&self, value: Value) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !self.stopped() {
            state.events.push(value);
        }
    }
    fn container(&self, path: &Path, format: &str, status: &str, extra: Value) {
        let mut row = json!({"kind":"container", "path":path.to_string_lossy(), "format":format, "status":status});
        if let (Some(row), Some(extra)) = (row.as_object_mut(), extra.as_object()) {
            row.extend(extra.clone());
        }
        self.event(row);
    }

    fn run(&self, root: &Path, defs_path: Option<&Path>) {
        if defs_path.is_none() {
            self.event(json!({"kind":"error", "error":"no definitions supplied; set H2_CAMPAIGN_EVOLVED_DEFS or pass a definitions directory"}));
        }
        let defs = defs_path
            .map(campaign_evolved_tags::Definitions::load_dir)
            .transpose();
        let defs = match defs {
            Ok(defs) => defs,
            Err(error) => {
                self.event(json!({"kind":"error", "path":defs_path.map(|p| p.to_string_lossy().to_string()), "error":error.to_string()}));
                None
            }
        };
        let mut paths = Vec::new();
        self.discover(root, &mut paths);
        paths.sort();
        for path in &paths {
            let format = format_of(path);
            self.container(path, format, "found", json!({}));
        }
        self.state.lock().unwrap_or_else(|e| e.into_inner()).found = paths.len();
        let mut containers = Vec::new();
        // Finish every index before reading any asset. Keep the open handles to
        // avoid parsing the very large shared index a second time.
        for path in paths {
            if self.stopped() {
                break;
            }
            let format = format_of(&path);
            self.container(&path, format, "indexing", json!({}));
            self.state.lock().unwrap_or_else(|e| e.into_inner()).current =
                Some(path.to_string_lossy().to_string());
            if format == "utoc" {
                match campaign_evolved_map::Container::open(&path) {
                    Ok(container) => {
                        let mount = container.mount_point().to_owned();
                        let files: Vec<_> = container
                            .packages()
                            .iter()
                            .map(|p| json!({"name":p.name,"size":p.size}))
                            .collect();
                        let mut assets = Vec::new();
                        let asset_stems: std::collections::HashSet<_> = container
                            .packages()
                            .iter()
                            .filter_map(|p| p.name.strip_suffix(".uasset"))
                            .collect();
                        for p in container.packages() {
                            if let Some(stem) = p.name.strip_suffix(".ubulk") {
                                if (stem.starts_with("Tags/")
                                    || stem.starts_with("Meteorite/Content/Tags/"))
                                    && asset_stems.contains(stem)
                                {
                                    if let Some((_, class)) =
                                        stem.rsplit('/').next().unwrap_or(stem).rsplit_once('-')
                                    {
                                        assets.push(Asset {
                                            name: stem.to_owned(),
                                            class: class.to_owned(),
                                            size: p.size,
                                            chunk: p.chunk as usize,
                                        });
                                    }
                                }
                            }
                        }
                        {
                            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                            for asset in &assets {
                                state.assets.insert(
                                    (path.to_string_lossy().to_string(), asset.name.clone()),
                                    asset.clone(),
                                );
                            }
                        }
                        self.indexed(&path, format, &mount, &files, assets.len());
                        containers.push((path, container, assets));
                    }
                    Err(error) => {
                        self.container(&path, format, "error", json!({"error":error.to_string()}))
                    }
                }
            } else {
                match campaign_evolved_map::Pak::open(&path) {
                    Ok(pak) => {
                        let files: Vec<_> = pak
                            .entries()
                            .iter()
                            .map(|p| json!({"name":p.name,"size":p.uncompressed}))
                            .collect();
                        self.indexed(&path, format, pak.mount_point(), &files, 0);
                        self.container(&path, format, "done", json!({}));
                    }
                    Err(error) => {
                        self.container(&path, format, "error", json!({"error":error.to_string()}))
                    }
                }
            }
        }
        // Level containers before the shared pool; their scenario/BSP/light
        // assets before the remaining tags in those containers.
        containers.sort_by_key(|(path, _, _)| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("pakchunk0-Windows"))
        });
        for (path, mut container, mut assets) in containers {
            if self.stopped() {
                break;
            }
            assets.sort_by_key(|a| priority(&a.class));
            self.container(&path, "utoc", "reading", json!({}));
            for asset in assets {
                if self.stopped() {
                    break;
                }
                self.state.lock().unwrap_or_else(|e| e.into_inner()).current =
                    Some(format!("{}: {}", path.display(), asset.name));
                let (row, decoded) = if asset.size > MAX_EAGER_BYTES {
                    (
                        json!({"kind":"asset", "container":path.to_string_lossy(), "name":asset.name, "class":asset.class, "size":asset.size, "deferred":"payload exceeds eager decode limit"}),
                        false,
                    )
                } else {
                    match container.read_chunk(asset.chunk) {
                        Ok(payload) => decode_asset(&path, &asset, &payload, defs.as_ref()),
                        Err(error) => (
                            json!({"kind":"asset", "container":path.to_string_lossy(), "name":asset.name, "class":asset.class, "size":asset.size, "error":error.to_string()}),
                            false,
                        ),
                    }
                };
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if self.stopped() {
                    break;
                }
                state.processed += 1;
                state.decoded += usize::from(decoded);
                state.events.push(row);
            }
            if !self.stopped() {
                self.container(&path, "utoc", "done", json!({}));
            }
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.current = None;
        state.done = true;
    }

    fn indexed(&self, path: &Path, format: &str, mount: &str, files: &[Value], assets: usize) {
        for batch in files.chunks(FILE_BATCH) {
            if self.stopped() {
                return;
            }
            self.event(json!({"kind":"files", "path":path.to_string_lossy(), "files":batch}));
        }
        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.indexed += 1;
            state.total += assets;
        }
        self.container(
            path,
            format,
            "indexed",
            json!({"entries":files.len(), "mount":mount, "assets":assets}),
        );
    }

    fn discover(&self, root: &Path, paths: &mut Vec<PathBuf>) {
        let entries = match std::fs::read_dir(root) {
            Ok(entries) => entries,
            Err(error) => {
                self.event(json!({"kind":"error", "path":root.to_string_lossy(), "error":error.to_string()}));
                return;
            }
        };
        for entry in entries {
            if self.stopped() {
                return;
            }
            match entry {
                Ok(entry) => {
                    let path = entry.path();
                    match entry.file_type() {
                        Ok(ty) if ty.is_file() => add_path(path, paths),
                        Ok(ty) if ty.is_dir() => match std::fs::read_dir(&path) {
                            Ok(children) => for child in children {
                                if self.stopped() { return; }
                                match child {
                                    Ok(child) => match child.file_type() { Ok(ty) if ty.is_file() => add_path(child.path(), paths), Err(error) => self.event(json!({"kind":"error", "path":child.path().to_string_lossy(), "error":error.to_string()})), _ => {} },
                                    Err(error) => self.event(json!({"kind":"error", "path":path.to_string_lossy(), "error":error.to_string()})),
                                }
                            },
                            Err(error) => self.event(json!({"kind":"error", "path":path.to_string_lossy(), "error":error.to_string()})),
                        },
                        Err(error) => self.event(json!({"kind":"error", "path":path.to_string_lossy(), "error":error.to_string()})),
                        _ => {}
                    }
                }
                Err(error) => self.event(json!({"kind":"error", "path":root.to_string_lossy(), "error":error.to_string()})),
            }
        }
    }
}

#[derive(Clone)]
struct Asset {
    name: String,
    class: String,
    size: u64,
    chunk: usize,
}

fn decode_asset(
    path: &Path,
    asset: &Asset,
    payload: &[u8],
    defs: Option<&campaign_evolved_tags::Definitions>,
) -> (Value, bool) {
    let mut row = json!({"kind":"asset", "container":path.to_string_lossy(), "name":asset.name, "class":asset.class, "size":asset.size});
    let mut decoded = false;
    match campaign_evolved_map::TagFraming::read(payload) {
        Ok(frame) => {
            let group = frame.group_name();
            row["group"] = json!(group);
            row["version"] = json!(frame.version);
            row["facts"] = json!({"strings":frame.strings.len()});
            if let Some(def) = defs.and_then(|defs| defs.get(&group)) {
                match campaign_evolved_tags::decode(payload, def) {
                    Ok(tag) => {
                        decoded = true;
                        let blocks: Vec<_> = tag
                            .root
                            .fields
                            .iter()
                            .filter_map(|field| match &field.value {
                                campaign_evolved_tags::Value::Block(items) if !items.is_empty() => {
                                    Some(json!({"name":field.name, "count":items.len()}))
                                }
                                _ => None,
                            })
                            .take(5)
                            .collect();
                        row["facts"] = json!({"strings":frame.strings.len(), "root_fields":tag.root.fields.len(), "blocks":blocks});
                    }
                    Err(error) => row["error"] = json!(error.to_string()),
                }
            } else {
                row["deferred"] = json!("definition unavailable");
            }
        }
        Err(error) => row["error"] = json!(error.to_string()),
    }
    (row, decoded)
}

/// Whether a folder or immediate child has an Evolved-style IoStore pair.
/// The explicit scan API accepts arbitrary container names; this conservative
/// probe only selects the Evolved flow automatically from source.open.
pub fn detects(root: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(root) else {
        return false;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_file() && is_campaign_evolved_pair(&entry.path()) {
            return true;
        }
        if kind.is_dir()
            && std::fs::read_dir(entry.path()).is_ok_and(|children| {
                children.flatten().any(|child| {
                    child.file_type().is_ok_and(|kind| kind.is_file())
                        && is_campaign_evolved_pair(&child.path())
                })
            })
        {
            return true;
        }
    }
    false
}

fn is_campaign_evolved_pair(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    let Some(number) = name
        .strip_prefix("pakchunk")
        .and_then(|s| s.strip_suffix("-windows.utoc"))
    else {
        return false;
    };
    !number.is_empty()
        && number.bytes().all(|c| c.is_ascii_digit())
        && path.with_extension("ucas").is_file()
}

fn is_container(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pak") || e.eq_ignore_ascii_case("utoc"))
}
fn format_of(path: &Path) -> &'static str {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("utoc"))
    {
        "utoc"
    } else {
        "pak"
    }
}
fn add_path(path: PathBuf, paths: &mut Vec<PathBuf>) {
    if is_container(&path) {
        paths.push(path);
    }
}
fn priority(class: &str) -> u8 {
    match class {
        "scenario" => 0,
        "scenario_structure_bsp" => 1,
        "scenario_structure_lighting_info" => 2,
        _ => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_one_level_only_and_reports_bad_containers() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("child");
        std::fs::create_dir(&nested).unwrap();
        std::fs::write(nested.join("bad.pak"), b"bad").unwrap();
        assert!(!detects(dir.path()));
        let scan = Scan::start(dir.path().to_owned(), None);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !scan.snapshot(0)["done"].as_bool().unwrap() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        let result = scan.snapshot(0);
        assert_eq!(result["containers_found"], 1);
        assert_eq!(result["containers_indexed"], 0);
        assert!(
            result["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["status"] == "error")
        );
        let cursor = result["cursor"].as_u64().unwrap() as usize;
        assert_eq!(scan.snapshot(cursor)["events"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn detects_evolved_named_pairs_at_most_one_folder_deep() {
        let dir = tempfile::tempdir().unwrap();
        let child = dir.path().join("child");
        let deep = child.join("deep");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(child.join("pakchunk510-Windows.utoc"), b"").unwrap();
        assert!(!detects(dir.path()));
        std::fs::write(deep.join("pakchunk510-Windows.ucas"), b"").unwrap();
        assert!(!detects(dir.path()));
        std::fs::write(child.join("pakchunk510-Windows.ucas"), b"").unwrap();
        assert!(detects(dir.path()));
    }

    #[test]
    fn cursor_pages_events_and_resets_out_of_range() {
        let scan = Scan {
            id: 1,
            state: Arc::new(Mutex::new(State::default())),
            cancelled: Arc::new(AtomicBool::new(false)),
            defs_path: None,
        };
        for i in 0..260 {
            scan.event(json!(i));
        }
        let page = scan.snapshot(0);
        assert_eq!(page["cursor"], 256);
        assert_eq!(page["has_more"], true);
        assert_eq!(scan.snapshot(256)["events"].as_array().unwrap().len(), 4);
        assert_eq!(scan.snapshot(300)["cursor"], 256);
    }

    #[test]
    fn asset_open_requires_index_and_reports_worker_failure() {
        let scan = Scan {
            id: 1,
            state: Arc::new(Mutex::new(State::default())),
            cancelled: Arc::new(AtomicBool::new(false)),
            defs_path: None,
        };
        assert!(scan.open_asset("/unindexed", "tag").is_err());
        scan.state.lock().unwrap().assets.insert(
            ("/missing.utoc".into(), "tag".into()),
            Asset {
                name: "tag".into(),
                class: "scenario".into(),
                size: 10,
                chunk: 0,
            },
        );
        scan.open_asset("/missing.utoc", "tag").unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while scan.snapshot(0)["opens_pending"] != 0 {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        let events = scan.snapshot(0)["events"].as_array().unwrap().clone();
        assert_eq!(events[0]["status"], "opening");
        assert_eq!(events[1]["status"], "opened");
        assert!(events[1]["error"].is_string());
        scan.cancel();
        assert!(scan.open_asset("/missing.utoc", "tag").is_err());
    }

    #[test]
    fn opening_another_source_cancels_the_scan() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = super::super::App::new();
        let scan = Scan::start(dir.path().to_owned(), None);
        app.campaign_evolved_scan = Some(scan.clone());
        app.dispatch(super::super::Action::OpenSource(dir.path().join("missing")));
        assert!(scan.stopped());
        assert!(app.campaign_evolved_scan.is_none());
    }
}
