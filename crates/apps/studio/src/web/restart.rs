//! Browser workspace records. The browser's host stores them beside the
//! files the editor keeps, and hands them back before opening its disc.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::others::is_converted;
use super::shell::DiscMap;
use super::start::Disc;
use crate::restart_record;

/// Reserved in the host's IndexedDB. This is not a package or a work file.
pub(super) const FILE: &str = "/data/studio/browser-session.json";
/// The name the host hands a record back under when this tab was reloaded:
/// it goes back to the page it was on. A new visit opens on Home.
pub(super) const RELOAD: &str = "/data/studio/browser-reload.json";
const MAX_BYTES: usize = 4 << 20;
pub(crate) const PAGE_VERSION: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Workspace {
    pub pages: Vec<PageRecord>,
    pub front: String,
    pub behind: Option<String>,
    /// The page a new visit puts Home in front of.
    #[serde(skip)]
    pub was: Option<String>,
    pub layout: Value,
    pub strings: Option<Value>,
    pub ui: Value,
}

impl Workspace {
    /// Home comes in front and what was there is behind it.
    pub fn open_on_home(&mut self) {
        self.was = Some(std::mem::replace(&mut self.front, "home".into()));
    }

    pub fn drop_map_pages(&mut self) {
        let map_page = |key: &str| {
            matches!(key, "world" | "scripts" | "cinematics" | "sky") || key.starts_with("tag:")
        };
        self.pages.retain(|page| !map_page(&page.key));
        if map_page(&self.front) {
            self.front = "home".into();
        }
        self.behind = self.behind.take().filter(|key| !map_page(key));
        self.was = self.was.take().filter(|key| !map_page(key));
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct PageRecord {
    pub key: String,
    pub version: u32,
    #[serde(default)]
    pub view: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct MapRecord {
    pub disc: String,
    pub path: String,
    pub name: String,
    pub scenario: String,
    pub bytes: u64,
    pub saved_geometry: bool,
    pub own: bool,
}

impl MapRecord {
    pub fn from_disc(disc: &Disc, map: &DiscMap, saved_geometry: bool) -> Self {
        Self {
            disc: disc.name.clone(),
            path: map.path.clone(),
            name: map.name.clone(),
            scenario: map.scenario.clone(),
            bytes: map.bytes,
            saved_geometry,
            own: false,
        }
    }

    pub fn matches(&self, disc: &Disc) -> bool {
        self.disc == disc.name
            // A converted level is no map of the disc: the page's host says so when it is gone.
            && (self.own
                || is_converted(&self.path)
                || disc.maps.iter().any(|map| {
                    map.path == self.path
                        && map.name == self.name
                        && map.scenario == self.scenario
                        && map.bytes == self.bytes
                }))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Session {
    pub map: Option<MapRecord>,
    pub workspace: Workspace,
}

impl Session {
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let record = serde_json::to_value(self).map_err(|why| why.to_string())?;
        let bytes =
            serde_json::to_vec(&restart_record::seal(&record)).map_err(|why| why.to_string())?;
        if bytes.len() > MAX_BYTES {
            return Err("the workspace record exceeds 4 MiB".to_owned());
        }
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_BYTES {
            return Err("the workspace record exceeds 4 MiB".to_owned());
        }
        let record = serde_json::from_slice(bytes).map_err(|why| why.to_string())?;
        serde_json::from_value(restart_record::open(record)?).map_err(|why| why.to_string())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn ten_reloads_keep_the_browser_workspace_in_order() {
        let keys = [
            "home",
            "world",
            "history",
            "tag:weap:example",
            "scripts",
            "cinematics",
            "sky",
            "material:1",
            "mix:2",
            "rules",
            "ui",
            "hud",
            "package:work",
            "playlists",
            "skulls",
            "campaigns",
            "game-content",
            "item:work/picture",
        ];
        let original = Session {
            map: Some(MapRecord {
                disc: "Halo 2".into(),
                name: "test".into(),
                path: "/maps/test.map".into(),
                scenario: "test".into(),
                bytes: 42,
                saved_geometry: false,
                own: false,
            }),
            workspace: Workspace {
                pages: keys
                    .into_iter()
                    .map(|key| PageRecord {
                        key: key.into(),
                        version: PAGE_VERSION,
                        view: if key == "world" {
                            json!({"camera":{"target":[20.0,2.0,1.0]}})
                        } else {
                            Value::Null
                        },
                    })
                    .collect(),
                front: "world".into(),
                behind: Some("world".into()),
                ..Workspace::default()
            },
        };
        let mut current = original.clone();
        for _ in 0..10 {
            current = Session::decode(&current.encode().unwrap()).unwrap();
            assert_eq!(current, original);
        }
    }

    #[test]
    fn a_new_visit_opens_on_home_and_knows_what_is_behind_it() {
        let mut kept = Workspace { front: "world".into(), ..Workspace::default() };
        kept.open_on_home();
        assert_eq!((kept.front.as_str(), kept.was.as_deref()), ("home", Some("world")));
        // The level is not on the disc: there is no page of it to go back to.
        kept.drop_map_pages();
        assert_eq!((kept.front.as_str(), kept.was.as_deref()), ("home", None));
    }

    #[test]
    fn damaged_workspace_is_rejected() {
        let bytes = Session::default().encode().unwrap();
        assert!(Session::decode(&bytes[..bytes.len() - 3]).is_err());
    }
}
