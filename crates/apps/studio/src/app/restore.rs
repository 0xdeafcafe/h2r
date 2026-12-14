//! What a restart keeps: the source, the level (or package entry) and the
//! chain (docs/apps/studio/update.md, "Restarting Studio"). The window
//! writes it to a file before it closes and the next Studio reads it
//! (`--restore`, `crate::update::relaunch`).

use std::path::PathBuf;

use serde_json::{Value, json};

use super::frame::{Chain, Drawer, Link, PanelLayout, Scope};
use super::graph::Address;
use super::{Action, App, ToolKind};

const SESSION: &str = "session.json";
const SESSION_LAST_GOOD: &str = "session.last-good.json";
/// Written at the start of a window run and removed at its clean exit: one
/// that is left means the run did not end.
const RUNNING: &str = "running.marker";

/// A safe start on offer after a run that did not end: Home over the
/// default layout, no game launched, and the session the crashed run left
/// held back until it is asked for ([`App::restore_after_crash`]).
#[derive(Debug, Default)]
pub struct SafeStart {
    pub(super) snapshot: Option<Value>,
}

impl SafeStart {
    /// The offer as `session.status` answers it: whether a session is
    /// held for Restore.
    pub fn json(&self) -> Value {
        json!({ "held": self.snapshot.is_some() })
    }
}

/// A process with this id is running.
fn process_alive(pid: u32) -> bool {
    // Process 0 and negative ids name groups: never signal them.
    if pid == 0 || pid > i32::MAX as u32 {
        return false;
    }
    #[cfg(unix)]
    {
        // SAFETY: signal 0 sends nothing; it only checks the process.
        let alive = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0;
        alive || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

impl App {
    /// The source, level and chain, as a restart keeps them.
    pub fn restore_snapshot(&self) -> Value {
        let links: Vec<Value> = self
            .frame
            .chain
            .links
            .iter()
            .map(|l| {
                json!({
                    "address": l.address.to_string(),
                    "lens": l.lens,
                    "selection": l.selection,
                    "scope": l.scope.json(),
                })
            })
            .collect();
        json!({
            "source": self.source().map(|s| s.path().display().to_string()),
            "map": self.loaded,
            "store_level": self.session.is_derived() && self.session.source().is_some_and(|s| s.is_store()),
            "package": self.opened_package,
            "tool": self.tool.title(),
            "split": self.bench_share.json(),
            "level_tabs": self.frame.level_tabs.iter().map(|(key, tab)| (key.clone(), json!(tab.id()))).collect::<serde_json::Map<_, _>>(),
            "panels": self.frame.panels.map(PanelLayout::snapshot),
            "docks": self.frame.docks.each_ref().map(|d| d.snapshot()),
            "widths": self.frame.widths.snapshot(),
            "tags_home": {
                "maps": self.frame.tags_home.maps,
                "shared": self.frame.tags_home.shared,
                "by_type": self.frame.tags_home.by_type,
            },
            "home": self.frame.home,
            "repository": self.frame.repository,
            "drawer": self.frame.drawer.map(Drawer::id),
            "chat": self.chat_session,
            "cinematic_draft": self.cinematic_drafts.active.as_ref().map(|draft| draft.id),
            "game_window": self.game_window.snapshot(),
            "chain": {"cursor": self.frame.chain.cursor, "links": links},
        })
    }

    /// Where the session and its companions live: `<data>/studio/`.
    fn session_dir(&self) -> PathBuf {
        self.data_root().join("studio")
    }

    /// Read the session: `session.json`, else the last good copy when it is
    /// not readable JSON. `None` when neither exists. A damaged file is
    /// logged and the copy used.
    fn read_session(&mut self) -> Option<Value> {
        let dir = self.session_dir();
        let parse = |name: &str| -> Result<Option<Value>, String> {
            match std::fs::read(dir.join(name)) {
                Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|e| e.to_string()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e.to_string()),
            }
        };
        match parse(SESSION) {
            Ok(found) => found,
            Err(why) => match parse(SESSION_LAST_GOOD) {
                Ok(Some(good)) => {
                    self.error(format!("Studio session was damaged ({why}); the last good copy was used"));
                    Some(good)
                }
                _ => {
                    self.error(format!("Studio session was not restored: {why}"));
                    None
                }
            },
        }
    }

    /// Restore the last session. With a safe start offered
    /// ([`Self::begin_run`]) nothing is applied: Home shows over the
    /// default layout, and the session waits for [`Self::restore_after_crash`].
    pub fn load_session_snapshot(&mut self) {
        let snapshot = self.read_session();
        if let Some(offer) = self.frame.safe_start.as_mut() {
            offer.snapshot = snapshot;
            self.frame.home = true;
            return;
        }
        match snapshot {
            Some(snapshot) => self.apply_restore(&snapshot),
            None => self.frame.home = true,
        }
    }

    /// Write the session atomically (a temporary file, then a rename) and
    /// keep the one it replaces, when readable, as `session.last-good.json`.
    /// While a safe start is still on offer the session on disk is the one
    /// the crashed run left and stays as it is.
    pub fn save_session_snapshot(&self) -> std::io::Result<()> {
        if self.frame.safe_start.is_some() {
            return Ok(());
        }
        let dir = self.session_dir();
        if let Ok(old) = std::fs::read(dir.join(SESSION))
            && serde_json::from_slice::<Value>(&old).is_ok()
        {
            content::store::write_atomic(&dir.join(SESSION_LAST_GOOD), &old)?;
        }
        content::store::write_atomic(&dir.join(SESSION), self.restore_snapshot().to_string().as_bytes())
    }

    /// The start of a window run: a marker left by a run that did not end
    /// (and whose process is gone) offers a safe start when `offer` (the
    /// session would load), then the marker is written for this run.
    /// [`Self::end_run`] removes it on a clean exit.
    pub fn begin_run(&mut self, offer: bool) {
        let path = self.session_dir().join(RUNNING);
        let left = std::fs::read_to_string(&path).ok().map(|t| t.trim().parse::<u32>().ok());
        let other_alive = matches!(left, Some(Some(pid)) if pid != std::process::id() && process_alive(pid));
        if left.is_some() && !other_alive && offer {
            self.frame.safe_start = Some(SafeStart::default());
        }
        if !other_alive
            && let Err(why) = content::store::write_atomic(&path, std::process::id().to_string().as_bytes())
        {
            self.error(format!("Studio could not write its run marker: {why}"));
        }
    }

    /// A clean exit: remove this run's marker.
    pub fn end_run(&self) {
        let path = self.session_dir().join(RUNNING);
        let mine = std::fs::read_to_string(&path).is_ok_and(|t| t.trim() == std::process::id().to_string());
        if mine {
            let _ = std::fs::remove_file(path);
        }
    }

    /// The safe start is taken: the default layout stays and no game is
    /// launched. The session written at exit replaces the saved one, which
    /// stays as `session.last-good.json`.
    pub fn keep_safe_start(&mut self) {
        self.frame.safe_start = None;
    }

    /// The safe start is declined: restore the session the crashed run
    /// left, as a normal start does.
    pub fn restore_after_crash(&mut self) {
        if let Some(offer) = self.frame.safe_start.take()
            && let Some(snapshot) = offer.snapshot
        {
            self.apply_restore(&snapshot);
        }
    }

    /// Open what [`Self::restore_snapshot`] kept. A source or level that
    /// is gone is logged and the rest still applies.
    pub fn apply_restore(&mut self, snap: &Value) {
        if let Some(path) = snap["source"].as_str().map(PathBuf::from)
            && self.source().map(|s| s.path()) != Some(path.as_path())
        {
            self.dispatch(Action::OpenSource(path));
        }
        if let Some(key) = snap["package"].as_str() {
            self.dispatch(Action::OpenPackageEntry(key.to_owned()));
        } else if let Some(map) = snap["map"].as_str()
            && self.loaded.as_deref() != Some(map)
        {
            // A store level uses the disc for shared data. Its qualified
            // map name is not one of that disc's files. For older snapshots,
            // preserve a real loose file with the same name.
            let store = h1_store::key::split_map_name(map).filter(|&(game, stem)| {
                snap["store_level"].as_bool().unwrap_or_else(|| {
                    self.source().is_none_or(|s| s.location(map).is_err())
                        && !self.is_mappack_map(map) && self.store_holds(game, stem)
                })
            });
            if let Some((game, stem)) = store {
                self.dispatch(Action::OpenStoreLevel { game, map: stem.into() });
            } else {
                self.dispatch(Action::SelectMap(map.to_owned()));
            }
        }
        if let Some(tool) = ToolKind::ALL.into_iter().find(|tool| snap["tool"].as_str() == Some(tool.title())) {
            self.dispatch(Action::SetTool(tool));
        }
        self.bench_share = super::bench_share::BenchShare::from_json(&snap["split"]);
        self.frame.level_tabs = snap["level_tabs"].as_object().into_iter().flatten()
            .filter_map(|(key, label)| Some((key.clone(), super::level_tab::LevelTab::parse(label.as_str()?)?)))
            .collect();
        self.frame.drawer = snap["drawer"].as_str().and_then(Drawer::parse);
        self.frame.panels = std::array::from_fn(|i| PanelLayout::restore(&snap["panels"][i]));
        // A layout kept before the regions were fixed (a tree of splits
        // and floating panels) gives the default (`Dock::restore`).
        self.frame.docks = std::array::from_fn(|i| super::dock::Dock::restore(&snap["docks"][i]));
        self.frame.widths = super::frame::Widths::restore(&snap["widths"]);
        let home = &snap["tags_home"];
        self.frame.tags_home = super::frame::TagsHome {
            maps: home["maps"].as_array().into_iter().flatten().filter_map(|m| m.as_str().map(str::to_owned)).collect(),
            shared: home["shared"].as_bool().unwrap_or_default(),
            by_type: home["by_type"].as_bool().unwrap_or_default(),
        };
        // A session from before the tool panel had a width of its own kept
        // the World's share from a divider click: the panel's default stands.
        if snap["widths"].is_null() {
            self.bench_share.user[super::bench_share::BenchClass::World.index()] = None;
        }
        self.frame.home = snap["home"].as_bool().unwrap_or_default();
        self.frame.repository = snap["repository"].as_bool().unwrap_or_default();
        self.game_window.restore(&snap["game_window"]);
        self.chat_session = snap["chat"].as_str().filter(|id| super::chat_session::is_uuid(id)).map(str::to_owned);
        if let Some(id) = snap["cinematic_draft"].as_u64() {
            match super::cinematic_drafts::saved(&self.data_root()) {
                Ok(drafts) => self.cinematic_drafts.active = drafts.into_iter().find(|draft| draft.id == id),
                Err(why) => self.error(format!("Cinematic draft was not restored: {why}")),
            }
        }
        // Initialize the open scenario's frame before installing the saved chain.
        self.sync_tabs();
        self.sync_bench();
        match chain_from(&snap["chain"]) {
            Ok(chain) => self.frame.chain = chain,
            Err(why) => self.error(format!("restart: the chain was not restored: {why}")),
        }
    }
}

fn chain_from(v: &Value) -> Result<Chain, String> {
    let mut links = Vec::new();
    for l in v["links"].as_array().into_iter().flatten() {
        let address = Address::parse(l["address"].as_str().ok_or("a link has no address")?)?;
        let scope = match (l["scope"]["kind"].as_str(), l["scope"]["map"].as_str()) {
            (Some("level"), Some(map)) => Scope::Level(map.to_owned()),
            (Some("everywhere"), _) => Scope::Everywhere,
            _ => return Err(format!("{address} has an unknown scope")),
        };
        links.push(Link {
            address,
            lens: l["lens"].as_str().unwrap_or("primary").to_owned(),
            selection: l["selection"].as_str().map(str::to_owned),
            scope,
        });
    }
    let cursor = v["cursor"].as_u64().map(|i| i as usize).filter(|i| *i < links.len());
    Ok(Chain { links, cursor })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::frame::Split;

    fn link(address: &str, scope: Scope, selection: Option<&str>) -> Link {
        Link {
            address: Address::parse(address).unwrap(),
            lens: "fields".into(),
            selection: selection.map(str::to_owned),
            scope,
        }
    }

    #[test]
    fn the_chain_survives_a_restart() {
        let mut app = App::new();
        app.frame.chain = Chain {
            links: vec![
                link("map:ascension", Scope::Level("ascension".into()), None),
                link(&format!("raw:{}", "ab".repeat(32)), Scope::Everywhere, Some("0")),
            ],
            cursor: Some(1),
        };
        let snapshot = app.restore_snapshot();
        let text = snapshot.to_string();

        let mut next = App::new();
        next.apply_restore(&serde_json::from_str(&text).unwrap());
        assert_eq!(next.frame.chain, app.frame.chain);
    }

    #[test]
    fn studio_session_keeps_the_active_editor_and_layout() {
        let data = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(data.path().to_owned());
        app.dispatch(Action::SetTool(ToolKind::UiScreens));
        crate::app::bench_share::set_user(&mut app, Split::Narrow);
        app.frame.level_tabs.insert("h2/ascension".into(), super::super::level_tab::LevelTab::Geometry);
        app.frame.level_tabs.insert("h2/lockout".into(), super::super::level_tab::LevelTab::Environment);
        app.frame.drawer = Some(Drawer::Problems);
        app.frame.docks[1].mirror_main();
        app.frame.docks[1].side_hidden = true;
        app.frame.docks[1].set_side_width(410.0);
        app.frame.panels[1].browser_on_right = true;
        app.frame.panels[1].locked = true;
        app.frame.widths.map_panel = Some(372.0);
        app.frame.widths.map_panel_collapsed = true;
        app.frame.widths.links = Some(240.0);
        app.frame.home = true;
        app.save_session_snapshot().unwrap();

        let mut next = App::new();
        next.set_data_root(data.path().to_owned());
        next.load_session_snapshot();
        assert_eq!(next.tool, ToolKind::UiScreens);
        assert_eq!(next.bench_share, app.bench_share);
        assert_eq!(crate::app::bench_share::split(&next), Split::Narrow);
        assert_eq!(next.frame.drawer, Some(Drawer::Problems));
        assert_eq!(next.frame.panels, app.frame.panels);
        assert_eq!(next.frame.docks, app.frame.docks);
        assert_eq!(next.frame.widths, app.frame.widths);
        assert_eq!(next.frame.level_tabs, app.frame.level_tabs);
        assert!(next.frame.home);
    }

    /// A session kept before the regions were fixed held each workspace's
    /// dock as a tree of splits with floating panels: it loads, with the
    /// default layout and the rest of the session kept.
    #[test]
    fn a_session_with_an_old_dock_tree_loads_the_default_layout() {
        let mut app = App::new();
        let mut snap = app.restore_snapshot();
        let tree = json!({
            "root": {"axis": "across", "ratio": 0.3, "auto": null, "pinned": true,
                     "a": {"tabs": ["library", "world"], "active": "library"},
                     "b": {"tabs": ["inspector", "outliner"], "active": "inspector"}},
            "floats": [{"panel": "geometry", "rect": [30.0, 40.0, 320.0, 480.0]}],
            "closed": ["console"]
        });
        snap["docks"] = json!([tree.clone(), tree]);
        snap["drawer"] = json!("jobs");
        app.frame.docks[1].mirror_main();
        app.apply_restore(&snap);
        assert_eq!(app.frame.docks, <[super::super::dock::Dock; 2]>::default());
        assert_eq!(app.frame.drawer, Some(Drawer::Jobs));
    }

    #[test]
    fn a_cursor_past_the_links_is_dropped() {
        let chain = chain_from(&json!({
            "cursor": 4,
            "links": [{"address": "map:ascension", "lens": "primary", "selection": null,
                       "scope": {"kind": "everywhere"}}],
        }))
        .unwrap();
        assert_eq!(chain.links.len(), 1);
        assert_eq!(chain.cursor, None);
    }

    #[test]
    fn a_link_that_is_not_an_address_refuses_the_whole_chain() {
        let bad = json!({"links": [{"address": "nonsense", "scope": {"kind": "everywhere"}}]});
        assert!(chain_from(&bad).is_err());
        let mut app = App::new();
        app.apply_restore(&json!({"chain": bad}));
        assert!(app.frame.chain.links.is_empty());
    }
    /// An app over a fresh data root with a UI-screens session saved.
    fn saved(data: &std::path::Path) -> App {
        let mut app = App::new();
        app.set_data_root(data.to_owned());
        app.dispatch(Action::SetTool(ToolKind::UiScreens));
        app.save_session_snapshot().unwrap();
        app
    }

    #[test]
    fn a_save_keeps_the_session_it_replaces_and_a_damaged_one_falls_back_to_it() {
        let data = tempfile::tempdir().unwrap();
        let mut app = saved(data.path());
        let dir = data.path().join("studio");
        assert!(!dir.join(SESSION_LAST_GOOD).exists(), "nothing to keep on the first save");
        app.dispatch(Action::SetTool(ToolKind::Hud));
        app.save_session_snapshot().unwrap();
        let kept: Value = serde_json::from_slice(&std::fs::read(dir.join(SESSION_LAST_GOOD)).unwrap()).unwrap();
        assert_eq!(kept["tool"], ToolKind::UiScreens.title());
        // No temporary file is left beside them.
        assert!(std::fs::read_dir(&dir).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".tmp")));

        std::fs::write(dir.join(SESSION), b"{\"tool\": ").unwrap();
        let mut next = App::new();
        next.set_data_root(data.path().to_owned());
        next.load_session_snapshot();
        assert_eq!(next.tool, ToolKind::UiScreens, "the last good copy was used");
    }

    #[test]
    fn a_run_that_did_not_end_offers_a_safe_start_and_a_clean_one_does_not() {
        let data = tempfile::tempdir().unwrap();
        let marker = data.path().join("studio").join(RUNNING);
        saved(data.path());

        // A clean run: the marker goes down and is removed again.
        let mut clean = App::new();
        clean.set_data_root(data.path().to_owned());
        clean.begin_run(true);
        assert!(clean.frame.safe_start.is_none());
        assert!(marker.exists());
        clean.end_run();
        assert!(!marker.exists());

        // A run that left its marker (no live process owns it).
        std::fs::write(&marker, "not a process").unwrap();
        let mut crashed = App::new();
        crashed.set_data_root(data.path().to_owned());
        crashed.begin_run(true);
        assert!(crashed.frame.safe_start.is_some());
        crashed.load_session_snapshot();
        assert_ne!(crashed.tool, ToolKind::UiScreens, "the session is held back");
        assert!(crashed.frame.home);
        // The session on disk stays while the offer is open.
        let before = std::fs::read(data.path().join("studio").join(SESSION)).unwrap();
        crashed.save_session_snapshot().unwrap();
        assert_eq!(std::fs::read(data.path().join("studio").join(SESSION)).unwrap(), before);
        crashed.restore_after_crash();
        assert!(crashed.frame.safe_start.is_none());
        assert_eq!(crashed.tool, ToolKind::UiScreens);
        crashed.end_run();
        assert!(!marker.exists());

        // Taking the safe start leaves the defaults and drops the held session.
        std::fs::write(&marker, "not a process").unwrap();
        let mut safe = App::new();
        safe.set_data_root(data.path().to_owned());
        safe.begin_run(true);
        safe.load_session_snapshot();
        safe.keep_safe_start();
        assert!(safe.frame.safe_start.is_none());
        assert_ne!(safe.tool, ToolKind::UiScreens);

        // A start that would not load the session offers nothing.
        std::fs::write(&marker, "not a process").unwrap();
        let mut named = App::new();
        named.set_data_root(data.path().to_owned());
        named.begin_run(false);
        assert!(named.frame.safe_start.is_none());
    }
}
