//! Background Campaign Evolved imports.
use super::App;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Mutex, OnceLock},
    thread,
};

#[derive(Default)]
struct Jobs {
    next: u64,
    definitions: Option<PathBuf>,
    jobs: BTreeMap<u64, Value>,
}
fn jobs() -> &'static Mutex<Jobs> {
    static JOBS: OnceLock<Mutex<Jobs>> = OnceLock::new();
    JOBS.get_or_init(Default::default)
}
fn update(id: u64, f: impl FnOnce(&mut Value)) {
    if let Some(v) = jobs().lock().unwrap().jobs.get_mut(&id) {
        f(v);
    }
}
fn stage(id: u64, name: &str, done: usize) {
    update(id, |v| {
        v["stage"] = json!(name);
        v["done"] = json!(done);
    });
}

fn validate_definitions(path: &std::path::Path) -> Result<(), String> {
    let definitions = campaign_evolved_tags::Definitions::load_dir(path)
        .map_err(|e| format!("invalid tag definitions: {e}"))?;
    for group in ["scnr", "sbsp"] {
        if definitions.get(group).is_none() {
            return Err(format!("invalid tag definitions: {}: missing definition for tag group {group:?}. Choose the haloce_evolved schema JSON directory, not Paks", path.display()));
        }
    }
    Ok(())
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub fn campaign_evolved_content_source(&self) -> Option<PathBuf> {
        if let Some(scan) = self.campaign_evolved_scan.as_ref() {
            if let Some(path) = scan.container_for("pakchunk0-Windows") { return Some(path); }
            let folder = if scan.source().is_dir() { scan.source() } else { scan.source().parent()? };
            if let Some(path) = super::campaign_evolved_scan::resolve_container(folder, "pakchunk0-Windows") { return Some(path); }
        }
        self.content()?.levels.iter().filter(|source| source.game == "campaign-evolved")
            .find_map(|source| super::campaign_evolved_scan::resolve_container(&source.path, "pakchunk0-Windows"))
    }

    pub fn campaign_evolved_content_start(
        &mut self, container: &str, data: Option<&str>, definitions: Option<&str>,
    ) -> Result<Value, String> {
        let container = PathBuf::from(container);
        if !container.is_file() || !container.with_extension("ucas").is_file() {
            return Err("select the shared pakchunk0 .utoc with its sibling .ucas".into());
        }
        let data = data.map(PathBuf::from).unwrap_or_else(|| self.data_root().to_path_buf());
        let defs = definitions.map(PathBuf::from).or_else(|| self.campaign_evolved_definitions())
            .ok_or("choose the haloce_evolved definitions folder first")?;
        let loaded = campaign_evolved_tags::Definitions::load_dir(&defs).map_err(|e| e.to_string())?;
        for group in ["weap", "bipd", "proj"] {
            if loaded.get(group).is_none() { return Err(format!("definitions lack {group}")); }
        }
        let mut state = jobs().lock().unwrap();
        if state.jobs.values().any(|v| v["status"] == "running") {
            return Err("a Campaign Evolved import is already running".into());
        }
        state.next += 1;
        let id = state.next;
        state.jobs.insert(id, json!({"id":id,"status":"running","stage":"read_objects","done":0,"total":2,"losses":{},"error":null,"level":"campaign-evolved/player-weapons"}));
        drop(state);
        self.set_data_root(data.clone());
        self.imports_forget();
        thread::spawn(move || {
            let result = std::panic::catch_unwind(|| {
                let store = content::store::tags_root(&data);
                let report = campaign_evolved_import::automatic::import_source(&store, &container, &defs)?;
                stage(id, "index", 1);
                boot::finish_stamp::refresh_levels(&data, boot::store_status::build_levels_index)?;
                serde_json::to_value(report).map_err(|e| e.to_string())
            });
            match result {
                Ok(Ok(report)) => update(id, |v| {
                    v["status"] = json!("done"); v["stage"] = json!("done"); v["done"] = json!(2); v["content"] = report;
                }),
                result => update(id, |v| {
                    v["status"] = json!("failed");
                    v["error"] = json!(match result { Ok(Err(e)) => e, _ => "content import worker panicked".into() });
                }),
            }
        });
        Ok(json!({"id":id}))
    }

    pub fn campaign_evolved_definitions(&self) -> Option<PathBuf> {
        std::env::var_os("H2_CAMPAIGN_EVOLVED_DEFS")
            .or_else(|| std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS")).map(PathBuf::from)
            .or_else(|| std::fs::read(self.data_root().join("studio/campaign-evolved-definitions.json")).ok()
                .and_then(|b| serde_json::from_slice::<PathBuf>(&b).ok()))
    }

    pub fn campaign_evolved_remember_definitions(&self, path: &std::path::Path) -> Result<(), String> {
        if !path.is_dir() { return Err("Choose a definitions folder".into()); }
        validate_definitions(path)?;
        let dir = self.data_root().join("studio");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("campaign-evolved-definitions.json"), serde_json::to_vec(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())
    }

    /// The discovered E10 container, when the content scan found it.
    pub fn campaign_evolved_import_source(&self, stem: &str) -> Option<PathBuf> {
        if !stem.eq_ignore_ascii_case("e10") { return None; }
        if let Some(path) = self.campaign_evolved_scan.as_ref().and_then(|s| s.container_for("pakchunk510-Windows")) {
            return Some(path);
        }
        self.content()?.levels.iter().filter(|f| f.game == "campaign-evolved").find_map(|f| {
            if !f.levels.iter().any(|l| l.stem.eq_ignore_ascii_case("pakchunk510-windows")) { return None; }
            std::fs::read_dir(&f.path).ok()?.flatten().map(|e| e.path()).find(|p| {
                p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case("pakchunk510-windows.utoc"))
            })
        })
    }

    pub fn campaign_evolved_import_latest(&self) -> Option<Value> {
        jobs().lock().unwrap().jobs.values().next_back().cloned()
    }

    pub fn campaign_evolved_import_start(
        &mut self,
        container: &str,
        stem: &str,
        data: Option<&str>,
        definitions: Option<&str>,
    ) -> Result<Value, String> {
        if !stem.eq_ignore_ascii_case("e10") {
            return Err("only E10 is supported by the importer".into());
        }
        if container.trim().is_empty() {
            return Err("container is required".into());
        }
        let data = data
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.data_root());
        let settings = data.join("studio").join("campaign-evolved-definitions.json");
        let supplied = definitions
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
        let defs = supplied
            .clone()
            .or_else(|| std::env::var_os("H2_CAMPAIGN_EVOLVED_DEFS")
                .or_else(|| std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS")).map(PathBuf::from))
            .or_else(|| self.campaign_evolved_scan.as_ref().and_then(|s| s.definitions().map(PathBuf::from)))
            .or_else(|| {
                std::fs::read(&settings)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<PathBuf>(&b).ok())
            })
            .ok_or("definitions folder is not set")?;
        if !defs.is_dir() {
            return Err(format!(
                "definitions folder does not exist: {}",
                defs.display()
            ));
        }
        let container = PathBuf::from(container);
        if !container.is_file() {
            return Err(format!("container does not exist: {}", container.display()));
        }
        validate_definitions(&defs)?;
        let mut state = jobs().lock().unwrap();
        if state.jobs.values().any(|v| v["status"] == "running") {
            return Err("a Campaign Evolved import is already running".into());
        }
        if supplied.is_some() {
            std::fs::create_dir_all(settings.parent().unwrap())
                .map_err(|e| format!("saving definitions folder: {e}"))?;
            std::fs::write(
                &settings,
                serde_json::to_vec(&defs).map_err(|e| e.to_string())?,
            )
            .map_err(|e| format!("saving definitions folder: {e}"))?;
        }
        state.definitions = Some(defs.clone());
        self.set_data_root(data.clone());
        self.imports_forget();

        state.next += 1;
        let id = state.next;
        state.jobs.insert(id, json!({"id": id, "status":"running", "stage":"read_scenario", "done":0, "total":5, "losses":{}, "error":null, "level":"campaign-evolved/e10"}));
        drop(state);
        thread::spawn(move || {
            let run = || -> Result<(), String> {
                // The scenario and its BSPs' geometry, as the command reads them.
                let (scenario, geometry) = campaign_evolved_import::source::read_e10(&container, &defs)?;
                stage(id, "write_tags", 1);
                let store = content::store::tags_root(&data);
                let report = campaign_evolved_import::import_e10_with_scenario(&store, &geometry, &scenario)?;
                update(id, |v| {
                    v["losses"] = json!(report.losses);
                    v["counts"] = json!({"bsps":report.bsps,"triangles":report.triangles,"collision_surfaces":report.collision_surfaces,"placements":report.placements.iter().map(|(k,c)| (*k,json!({"placed":c.placed,"substituted":c.substituted,"omitted":c.omitted}))).collect::<BTreeMap<_,_>>(),"substitutions":report.substitutions});
                });
                stage(id, "sweep", 2);
                // The extractor and importers share this lock. Sweep only after
                // the level's new index is committed, with the store's grace.
                let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true)
                    .open(store.join(tag_repo_build::compile::LOCK_FILE)).map_err(|e| e.to_string())?;
                lock.lock().map_err(|e| format!("locking the store for cleanup: {e}"))?;
                let mut destination = h1_store::Store::open_game(campaign_evolved_import::game(), &store).map_err(|e| e.to_string())?;
                if let Err(e) = destination.sweep(h1_store::SWEEP_GRACE) {
                    update(id, |v| v["cleanup_warning"] = json!(e.to_string()));
                }
                drop(destination);
                drop(lock);
                stage(id, "index", 3);
                boot::finish_stamp::refresh_levels(&data, boot::store_status::build_levels_index)?;
                stage(id, "store_scenario", 4);
                campaign_evolved_import::source::store_e10_scenario(&store, &scenario)?;
                Ok(())
            };
            match std::panic::catch_unwind(run) {
                Ok(Ok(())) => update(id, |v| {
                    v["status"] = json!("done");
                    v["stage"] = json!("done");
                    v["done"] = json!(5);
                }),
                result => {
                    let error = match result {
                        Ok(Err(e)) => e,
                        Err(_) => "import worker panicked".into(),
                        _ => unreachable!(),
                    };
                    update(id, |v| {
                        v["status"] = json!("failed");
                        v["error"] = json!(error);
                    });
                }
            }
        });
        Ok(json!({"id":id}))
    }
    pub fn campaign_evolved_import_progress(&self, id: u64) -> Result<Value, String> {
        jobs()
            .lock()
            .unwrap()
            .jobs
            .get(&id)
            .cloned()
            .ok_or_else(|| format!("unknown import {id}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovered_e10_is_listed_with_its_source() {
        let temp = tempfile::tempdir().unwrap();
        let container = temp.path().join("pakchunk510-Windows.utoc");
        std::fs::write(&container, b"fixture").unwrap();
        let source = level_sources::Found {
            game: "campaign-evolved", slug: "campaign-evolved-windows", edition: "Windows",
            path: temp.path().to_owned(),
            levels: vec![level_sources::Level { stem: "pakchunk510-windows".into(), mode: level_sources::Mode::Campaign }],
        };
        let mut app = App::new();
        app.set_data_root(temp.path().join("data"));
        app.set_content_for_test(super::super::content_sources::Found::for_test(temp.path().to_owned(), cmd_import::Scan::default(), vec![source]));
        assert_eq!(app.campaign_evolved_import_source("e10"), Some(container));
        let rows = app.imports_rows(campaign_evolved_import::game(), true);
        assert!(rows.iter().any(|r| r.stem == "e10" && r.state == "not_converted"));
    }
}
