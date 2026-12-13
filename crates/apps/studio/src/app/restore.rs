//! What a restart keeps: the source, the level (or package entry) and the
//! chain (docs/apps/studio/update.md, "Restarting Studio"). The window
//! writes it to a file before it closes and the next Studio reads it
//! (`--restore`, `crate::update::relaunch`).

use std::path::PathBuf;

use serde_json::{Value, json};

use super::frame::{Chain, Drawer, Link, PanelLayout, Scope};
use super::graph::Address;
use super::{Action, App, ToolKind};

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

    pub fn load_session_snapshot(&mut self) {
        let path = self.data_root().join("studio").join("session.json");
        match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(snapshot) => self.apply_restore(&snapshot),
                Err(why) => self.error(format!("Studio session was not restored: {why}")),
            },
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => self.frame.home = true,
            Err(why) => self.error(format!("Studio session was not read: {why}")),
        }
    }

    pub fn save_session_snapshot(&self) -> std::io::Result<()> {
        let path = self.data_root().join("studio").join("session.json");
        content::store::write_atomic(&path, self.restore_snapshot().to_string().as_bytes())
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
        // A session from before the dock kept the drawer's tab only.
        let drawer = self.frame.drawer;
        self.frame.docks = std::array::from_fn(|i| {
            let mut dock = super::dock::Dock::restore(&snap["docks"][i]);
            if dock.front_drawer() != drawer {
                dock.set_drawer(drawer);
            }
            dock
        });
        self.frame.drawer_seen = drawer;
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
        app.frame.docks.iter_mut().for_each(|d| d.set_drawer(Some(Drawer::Problems)));
        app.frame.docks[1].dock(super::super::dock::Panel::Tags, super::super::dock::Drop::Window(super::super::dock::Side::Right));
        app.frame.docks[1].float(super::super::dock::Panel::Geometry, super::super::dock::Area::new(30.0, 40.0, 320.0, 480.0));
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
}
