//! What a restart keeps: the source, the level (or package entry) and the
//! chain (docs/apps/studio/update.md, "What a restart keeps"). The window
//! writes it to a file before it closes and the next Studio reads it
//! (`--restore`, `crate::update::relaunch`).

use std::path::PathBuf;

use serde_json::{Value, json};

use super::frame::{Chain, Link, Scope};
use super::graph::Address;
use super::{Action, App};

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
            "package": self.opened_package,
            "chain": {"cursor": self.frame.chain.cursor, "links": links},
        })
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
            self.dispatch(Action::SelectMap(map.to_owned()));
        }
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
