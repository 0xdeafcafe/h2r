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

/// Prefer the IoStore index over its companion pak when both share a stem.
pub fn resolve_container(folder: &Path, stem: &str) -> Option<PathBuf> {
    std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path())
        .filter(|p| p.is_file() && is_container(p)
            && p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case(stem)))
        .min_by_key(|p| usize::from(!p.extension().is_some_and(|s| s.eq_ignore_ascii_case("utoc"))))
}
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
    deferred: usize,
    errors: usize,
    results: HashMap<(String, String), Value>,
    selected: Option<(String, String)>,
    selected_file: Option<Value>,
    view: Option<Value>,
}

/// One cancellable folder scan. Clones refer to the same worker and journal.
#[derive(Clone)]
pub struct Scan {
    id: u64,
    state: Arc<Mutex<State>>,
    cancelled: Arc<AtomicBool>,
    defs_path: Option<PathBuf>,
    source: PathBuf,
}

impl Scan {
    pub fn start(path: PathBuf, defs: Option<PathBuf>) -> Self {
        let defs = defs.or_else(|| std::env::var_os("H2_CAMPAIGN_EVOLVED_DEFS")
            .or_else(|| std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS")).map(PathBuf::from));
        let scan = Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            state: Arc::new(Mutex::new(State::default())),
            cancelled: Arc::new(AtomicBool::new(false)),
            defs_path: defs.clone(),
            source: path.clone(),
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
            "assets_deferred": state.deferred, "errors": state.errors,
            "source": self.source,
            "current": state.current, "events": &state.events[from..end]})
    }

    pub fn source(&self) -> &Path { &self.source }
    pub fn definitions(&self) -> Option<&Path> { self.defs_path.as_deref() }

    pub fn view(&self) -> Value {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).view.clone().unwrap_or_else(|| {
            json!({"container":"","kind":if self.source.extension().is_some_and(|s| s.eq_ignore_ascii_case("pak")) {"files"} else {"tags"}, "type":"","state":"all"})
        })
    }

    pub fn set_view(&self, view: Value) -> Result<(), String> {
        if !matches!(view["kind"].as_str(), Some("files" | "tags"))
            || !matches!(view["state"].as_str(), Some("all" | "ready" | "on_demand" | "error"))
            || !view["container"].is_string() || !view["type"].is_string()
        { return Err("view requires kind tags/files, state all/ready/on_demand/error, container and type strings".into()); }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(path) = view["container"].as_str().filter(|s| !s.is_empty())
            && !state.events.iter().any(|e| e["kind"] == "container" && e["path"] == path)
        { return Err("container is not indexed in this scan".into()); }
        state.view = Some(view);
        Ok(())
    }

    pub fn container_for(&self, stem: &str) -> Option<PathBuf> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.assets.keys().find_map(|(path, _)| {
            let path = PathBuf::from(path);
            path.file_stem()?.to_str()?.eq_ignore_ascii_case(stem).then_some(path)
        })
    }

    /// Selection never reads or decodes an asset.
    pub fn select_asset(&self, container: &str, name: &str) -> Result<Value, String> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let key = (container.to_owned(), name.to_owned());
        if self.stopped() || !state.assets.contains_key(&key) {
            return Err("asset is not indexed in this scan".into());
        }
        state.selected = Some(key.clone());
        state.selected_file = None;
        Ok(state.results.get(&key).cloned().unwrap_or(Value::Null))
    }

    pub fn inspection(&self) -> Option<Value> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.selected_file.clone().or_else(|| state.selected.as_ref().and_then(|key| state.results.get(key)).cloned())
    }

    pub fn asset_result(&self, container: &str, name: &str) -> Option<Value> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).results.get(&(container.to_owned(), name.to_owned())).cloned()
    }

    pub fn select_file(&self, container: &str, name: &str) -> Result<Value, String> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if self.stopped() { return Err("scan is cancelled".into()); }
        let file = state.events.iter().filter(|e| e["kind"] == "files" && e["path"] == container)
            .filter_map(|e| e["files"].as_array()).flatten().find(|f| f["name"] == name)
            .cloned().ok_or("file is not indexed in this scan")?;
        let row = json!({"container":container,"name":name,"size":file["size"],"status":"indexed",
            "class":Path::new(name).extension().and_then(|s| s.to_str()).unwrap_or("file"),
            "note":"Package inventory. Unreal meshes, textures and audio do not have a preview decoder."});
        state.selected = None;
        state.selected_file = Some(row.clone());
        Ok(row)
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
        let asset = state
            .assets
            .get(&(container.to_owned(), name.to_owned()))
            .cloned()
            .ok_or_else(|| "asset is not indexed in this scan".to_owned())?;
        let key = (container.to_owned(), name.to_owned());
        if state.results.get(&key).is_some_and(|r| r["status"] == "opening") {
            return Err("asset is already loading".into());
        }
        if state.opens_pending >= 4 {
            return Err("four asset opens are already in progress".into());
        }
        state.opens_pending += 1;
        state.selected = Some(key.clone());
        state.selected_file = None;
        if let Some(row) = state.results.get_mut(&key) { row["status"] = json!("opening"); }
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
                let (row, decoded) = decode_asset(&path, &asset, &payload, defs.as_ref(), true);
                Ok::<_, String>((row, decoded))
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
                record_asset(&mut state, (path.to_string_lossy().to_string(), asset.name.clone()), &row);
                state.events.push(row);
            }
        });
        Ok(())
    }
    fn event(&self, value: Value) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !self.stopped() {
            if value["kind"] == "error" { state.errors += 1; }
            state.events.push(value);
        }
    }
    fn container(&self, path: &Path, format: &str, status: &str, extra: Value) {
        if status == "error" {
            self.state.lock().unwrap_or_else(|e| e.into_inner()).errors += 1;
        }
        let mut row = json!({"kind":"container", "path":path.to_string_lossy(), "format":format, "status":status});
        if let (Some(row), Some(extra)) = (row.as_object_mut(), extra.as_object()) {
            row.extend(extra.clone());
        }
        self.event(row);
    }

    fn run(&self, root: &Path, defs_path: Option<&Path>) {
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
                                let row = json!({"kind":"asset", "container":path, "name":asset.name,
                                    "class":asset.class, "size":asset.size, "status":"indexed"});
                                state.results.insert((path.to_string_lossy().to_string(), asset.name.clone()), row.clone());
                                state.events.push(row);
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
                        Ok(payload) => decode_asset(&path, &asset, &payload, defs.as_ref(), false),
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
                let mut row = row;
                row["decoded"] = json!(decoded);
                row["status"] = json!(if row["error"].is_string() { "error" }
                    else if row["deferred"].is_string() { "on_demand" } else { "ready" });
                let key = (path.to_string_lossy().to_string(), row["name"].as_str().unwrap_or("").to_owned());
                // An explicit inspection may have finished ahead of the eager scan.
                if !state.results.get(&key).is_some_and(|r| r["status"] == "opened" || r["status"] == "opening") {
                    record_asset(&mut state, key, &row);
                    state.events.push(row);
                }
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
        if root.is_file() {
            if is_container(root) { paths.push(root.to_owned()); }
            return;
        }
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

impl super::App {
    /// Open the source in Studio's existing read-only document family.
    pub(crate) fn campaign_evolved_inspect_selection(&mut self) {
        let Some(scan) = self.campaign_evolved_scan.as_ref() else { return };
        let Some(metadata) = scan.inspection() else { return };
        let container = metadata["container"].as_str().unwrap_or("").to_owned();
        let name = metadata["name"].as_str().unwrap_or("").to_owned();
        let id = format!("campaign-evolved:{}", json!([container,name]));
        let source = super::assets::SourceAsset {
            id: id.clone(), package: String::new(), key: None,
            view: super::assets::SourceView::CampaignEvolved { scan: scan.id(), container, name, metadata },
        };
        let slot = if let Some(slot) = self.source_assets.iter().position(|s| s.as_ref().is_some_and(|s| s.id == id)) {
            self.source_assets[slot] = Some(source); slot
        } else {
            self.source_assets.push(Some(source)); self.source_assets.len() - 1
        };
        self.open_tab(super::Doc::SourceAsset(slot));
    }
}

#[derive(Clone)]
struct Asset {
    name: String,
    class: String,
    size: u64,
    chunk: usize,
}

#[cfg(test)]
impl Scan {
    /// A finished scan of `source` with no worker, as if it had indexed
    /// `assets` (container, name, class) and listed `files` (container,
    /// name, size): the agent API's examples run on it with no install.
    pub(crate) fn seeded(source: PathBuf, assets: &[(&str, &str, &str)], files: &[(&str, &str, u64)]) -> Self {
        let scan = Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            state: Arc::new(Mutex::new(State::default())),
            cancelled: Arc::new(AtomicBool::new(false)),
            defs_path: None,
            source,
        };
        {
            let mut state = scan.state.lock().unwrap();
            for &(container, name, class) in assets {
                let asset = Asset { name: name.into(), class: class.into(), size: 0, chunk: 0 };
                state.assets.insert((container.into(), name.into()), asset);
            }
            state.total = assets.len();
            state.deferred = assets.len();
            state.done = true;
        }
        for &(container, name, size) in files {
            scan.event(json!({"kind":"files", "path":container, "files":[{"name":name, "size":size}]}));
        }
        scan
    }
}

fn record_asset(state: &mut State, key: (String, String), row: &Value) {
    let old = state.results.insert(key, row.clone()).unwrap_or(Value::Null);
    state.decoded = state.decoded.saturating_sub(usize::from(old["decoded"] == true)) + usize::from(row["decoded"] == true);
    state.deferred = state.deferred.saturating_sub(usize::from(old["deferred"].is_string())) + usize::from(row["deferred"].is_string());
    state.errors = state.errors.saturating_sub(usize::from(old["error"].is_string())) + usize::from(row["error"].is_string());
}

/// Bounded root fields for the read-only inspector. Blocks keep their counts;
/// raw buffers never become megabytes of debug text.
fn preview_fields(root: &campaign_evolved_tags::Struct) -> Value {
    use campaign_evolved_tags::Value as V;
    json!(root.fields.iter().take(256).map(|field| {
        let value = match &field.value {
            V::Integer(value) => value.to_string(),
            V::Real(value) => value.to_string(),
            V::Flags(value) => format!("{value:#x}"),
            V::StringId(value) => value.to_string(),
            V::StringIdText { id, bytes } => match std::str::from_utf8(bytes) {
                Ok(text) => format!("{} ({id})", text.chars().take(512).collect::<String>()),
                Err(_) => format!("{id} ({} name bytes)", bytes.len()),
            },
            V::Color(value) => format!("{value:#010x}"),
            V::TagGroup(value) => String::from_utf8_lossy(value).into_owned(),
            V::Point2(value) | V::Euler2(value) | V::Bounds(value) => format!("{value:?}"),
            V::Point3(value) | V::Plane2(value) | V::Euler3(value) | V::RealRgb(value) => format!("{value:?}"),
            V::Plane3(value) | V::Quaternion(value) | V::RealArgb(value) => format!("{value:?}"),
            V::Rectangle2(value) => format!("{value:?}"),
            V::Block(items) | V::Array(items) => format!("{} elements", items.len()),
            V::Struct(s) => format!("{} fields", s.fields.len()),
            V::Data(bytes) | V::Raw(bytes) => format!("{} bytes", bytes.len()),
            V::TagReference(r) => format!("{} {}", r.group, r.path),
            V::Str(s) => s.chars().take(512).collect(),
        };
        json!({"name":field.name,"type":field.ty,"value":value})
    }).collect::<Vec<_>>())
}

fn decode_asset(
    path: &Path,
    asset: &Asset,
    payload: &[u8],
    defs: Option<&campaign_evolved_tags::Definitions>,
    inspect: bool,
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
                        if inspect { row["fields"] = preview_fields(&tag.root); }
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
                        if group == "scnr" {
                            row["scenario"] = json!({
                                "bsps": tag.root.block("structure bsps").map_or(0, |b| b.len()),
                                "player_starts": tag.root.block("player starting locations").map_or(0, |b| b.len()),
                                "trigger_volumes": tag.root.block("trigger volumes").map_or(0, |b| b.len())
                            });
                        }
                    }
                    Err(error) => row["error"] = json!(error.to_string()),
                }
            } else {
                row["deferred"] = json!("definition unavailable");
            }
        }
        Err(error) => row["error"] = json!(error.to_string()),
    }
    row["decoded"] = json!(decoded);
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
    fn resolving_a_stem_prefers_iostore_and_falls_back_to_legacy_pak() {
        let dir = tempfile::tempdir().unwrap();
        let pak = dir.path().join("pakchunk510-Windows.pak");
        let toc = dir.path().join("pakchunk510-Windows.utoc");
        std::fs::write(&pak, b"").unwrap();
        assert_eq!(resolve_container(dir.path(), "PAKCHUNK510-WINDOWS"), Some(pak));
        std::fs::write(&toc, b"").unwrap();
        assert_eq!(resolve_container(dir.path(), "pakchunk510-Windows"), Some(toc));
    }

    #[test]
    fn on_demand_completion_replaces_deferred_counts_and_keeps_selection() {
        let mut state = State::default();
        let key = ("one.utoc".to_owned(), "tag".to_owned());
        record_asset(&mut state, key.clone(), &json!({"deferred":"large","decoded":false}));
        assert_eq!((state.decoded, state.deferred, state.errors), (0, 1, 0));
        record_asset(&mut state, key.clone(), &json!({"decoded":true,"status":"opened"}));
        assert_eq!((state.decoded, state.deferred, state.errors), (1, 0, 0));
        record_asset(&mut state, key, &json!({"error":"changed file"}));
        assert_eq!((state.decoded, state.deferred, state.errors), (0, 0, 1));
    }

    #[test]
    fn file_selection_requires_index_membership_and_does_not_decode() {
        let scan = Scan {
            id: 1, state: Arc::new(Mutex::new(State::default())),
            cancelled: Arc::new(AtomicBool::new(false)), defs_path: None, source: PathBuf::new(),
        };
        scan.event(json!({"kind":"files","path":"one.pak","files":[{"name":"Audio/test.wem","size":9}]}));
        assert!(scan.select_file("other.pak", "Audio/test.wem").is_err());
        let row = scan.select_file("one.pak", "Audio/test.wem").unwrap();
        assert_eq!(row["size"], 9);
        assert_eq!(scan.inspection().unwrap()["name"], "Audio/test.wem");
        assert_eq!(scan.snapshot(0)["opens_pending"], 0);
        let mut app = super::super::App::new();
        app.campaign_evolved_scan = Some(scan.clone());
        app.campaign_evolved_inspect_selection();
        let first = app.front_doc();
        assert!(matches!(first, Some(super::super::Doc::SourceAsset(_))));
        app.campaign_evolved_inspect_selection();
        assert_eq!(app.front_doc(), first);
    }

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
            source: PathBuf::new(),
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
            source: PathBuf::new(),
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
