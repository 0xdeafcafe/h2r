//! The Campaigns page of the Game types workspace
//! (docs/apps/studio/game-setup.md, "Campaigns"): a campaign is its missions
//! in play order, each a level of any game the store holds (Halo 1, 2 or
//! 3), with the difficulty it starts on, its skulls, its co-op seats and
//! where it starts and ends. It is the campaign manifest the game's picker
//! reads (`content::campaign_list::CampaignManifest`,
//! docs/games/h1-runtime/campaign-picker.md), saved as a `data` item of the
//! edit target at `campaigns/<key>/campaign.toml`.
use content::campaign_list::{CampaignInfo, CampaignManifest, FORMAT, LevelInfo, MANIFEST_FILE, MAX_LEVELS};
use content::package::{Kind, Maps};
use serde_json::{Value, json};

use super::super::App;
use super::super::package_doc::{self, Refusal};

/// The folder of a package campaigns are saved in.
pub const DIR: &str = "campaigns";

/// Where campaign `key` saves in a package.
pub fn source_of(key: &str) -> String {
    format!("{DIR}/{key}/{MANIFEST_FILE}")
}

/// The open campaign. Its missions may be none while it is being made; it
/// saves once it has one.
#[derive(Clone, Debug, PartialEq)]
pub struct CampaignEditor {
    pub info: CampaignInfo,
    pub missions: Vec<LevelInfo>,
    pub saved: Option<(CampaignInfo, Vec<LevelInfo>)>,
    pub source: Option<(String, String)>,
    /// The mission the inspector shows.
    pub selected: Option<usize>,
}

impl Default for CampaignEditor {
    fn default() -> Self {
        Self {
            info: CampaignInfo { key: "my_campaign".into(), name: "My campaign".into(), description: None, order: None },
            missions: Vec::new(),
            saved: None,
            source: None,
            selected: None,
        }
    }
}

/// An edit of the open campaign.
#[derive(Clone, Debug, PartialEq)]
pub enum CampaignEdit {
    /// The campaign's key, name, description or order, as the manifest
    /// spells them.
    Info(Value),
    /// A mission of `game`'s level `map`, at `at` (the end when `None`).
    Add { game: String, map: String, name: String, at: Option<usize> },
    Remove(usize),
    /// Drag a mission to another place in the order.
    Move { from: usize, to: usize },
    /// Merge `set` (a level's fields as the manifest spells them) onto
    /// mission `index`; `null` clears a field.
    Set { index: usize, set: Value },
    Select(Option<usize>),
    New,
}

impl CampaignEditor {
    pub fn manifest(&self) -> CampaignManifest {
        CampaignManifest { format: FORMAT, campaign: self.info.clone(), levels: self.missions.clone() }
    }

    pub fn dirty(&self) -> bool {
        self.saved.as_ref() != Some(&(self.info.clone(), self.missions.clone()))
    }

    /// Why the campaign cannot be saved, or `None`.
    pub fn refusal(&self) -> Option<String> {
        if self.missions.is_empty() {
            return Some("a campaign has at least one mission".into());
        }
        self.manifest().validate().err().map(|e| e.0)
    }

    pub fn apply(&mut self, edit: CampaignEdit) -> Result<(), String> {
        let mut next = self.clone();
        match edit {
            CampaignEdit::Info(set) => {
                let mut v = serde_json::to_value(&next.info).map_err(|e| e.to_string())?;
                merge(&mut v, &set)?;
                next.info = serde_json::from_value(v).map_err(|e| format!("campaign: {e}"))?;
            }
            CampaignEdit::Add { game, map, name, at } => {
                if next.missions.len() >= MAX_LEVELS {
                    return Err(format!("a campaign has {MAX_LEVELS} missions at most"));
                }
                if next.missions.iter().any(|m| m.map == map) {
                    return Err(format!("{map} is a mission already: a level is in a campaign once"));
                }
                let mut level = LevelInfo::new(map, name);
                level.game = Some(game);
                let at = at.unwrap_or(next.missions.len()).min(next.missions.len());
                next.missions.insert(at, level);
                next.selected = Some(at);
            }
            CampaignEdit::Remove(i) => {
                if i >= next.missions.len() {
                    return Err(format!("no mission {}", i + 1));
                }
                next.missions.remove(i);
                next.selected = None;
            }
            CampaignEdit::Move { from, to } => {
                if from >= next.missions.len() || to >= next.missions.len() {
                    return Err(format!("missions are 0 to {}", next.missions.len().saturating_sub(1)));
                }
                let m = next.missions.remove(from);
                next.missions.insert(to, m);
                next.selected = Some(to);
            }
            CampaignEdit::Set { index, set } => {
                let m = next.missions.get_mut(index).ok_or_else(|| format!("no mission {}", index + 1))?;
                let mut v = serde_json::to_value(&*m).map_err(|e| e.to_string())?;
                merge(&mut v, &set)?;
                *m = serde_json::from_value(v).map_err(|e| format!("mission: {e}"))?;
            }
            CampaignEdit::Select(i) => {
                next.selected = i.filter(|i| *i < next.missions.len());
            }
            CampaignEdit::New => next = Self::default(),
        }
        // A level's own settings are checked as they are set; the whole
        // manifest (a key, a name, the map names) when it is saved.
        for m in &next.missions {
            m.check_setup().map_err(|why| format!("{}: {why}", m.map))?;
        }
        *self = next;
        Ok(())
    }

    /// What `campaign.status` answers.
    pub fn json(&self) -> Value {
        json!({
            "campaign": self.info,
            "missions": self.missions.iter().enumerate().map(|(i, m)| {
                let mut v = serde_json::to_value(m).unwrap_or(Value::Null);
                v["index"] = json!(i);
                v
            }).collect::<Vec<_>>(),
            "dirty": self.dirty(),
            "source": self.source.as_ref().map(|(p, r)| json!({"package": p, "path": r})),
            "refusal": self.refusal(),
            "selected": self.selected,
        })
    }
}

/// Merge `set`'s keys onto object `v`; `null` removes a key.
fn merge(v: &mut Value, set: &Value) -> Result<(), String> {
    let (Some(obj), Some(patch)) = (v.as_object_mut(), set.as_object()) else {
        return Err("set takes an object of fields".into());
    };
    for (k, val) in patch {
        if val.is_null() {
            obj.remove(k);
        } else {
            obj.insert(k.clone(), val.clone());
        }
    }
    Ok(())
}

/// A level a mission may be: its game, map and name, from the levels
/// Studio can open (`levels.list`'s cards).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pickable {
    pub game: String,
    pub map: String,
    pub name: String,
}

/// What [`App::campaign_play`] did.
pub struct Played {
    pub mission: LevelInfo,
    /// The game was asked for; else the level was opened.
    pub started: bool,
}

impl App {
    /// The levels a mission may be: every campaign level of Halo 1, 2 or
    /// 3 the sources hold (`levels.list`'s rows), each once.
    pub fn campaign_levels(&self) -> Vec<Pickable> {
        let levels = self.levels_json();
        let mut out: Vec<Pickable> = Vec::new();
        for l in levels["levels"].as_array().into_iter().flatten() {
            let (Some(game), Some(map)) = (l["game"].as_str(), l["map"].as_str()) else { continue };
            if !content::campaign_list::GAMES.contains(&game) || l["mode"].as_str() != Some("campaign") {
                continue;
            }
            if out.iter().any(|p| p.game == game && p.map == map) {
                continue;
            }
            let name = l["label"].as_str().unwrap_or(map);
            out.push(Pickable { game: game.to_owned(), map: map.to_owned(), name: name.to_owned() });
        }
        out
    }

    /// Open campaign `path` of local package `package`.
    pub fn campaign_open(&mut self, package: &str, path: &str) -> Result<(), Refusal> {
        let text = package_doc::item_file(&self.data_root(), package, Kind::Data, path)?
            .ok_or_else(|| Refusal::Params(format!("{package} has no data item {path}")))?;
        let m = CampaignManifest::parse(&text).map_err(|e| Refusal::Refused(format!("{path}: {}", e.0)))?;
        let e = &mut self.game_setup.campaign;
        e.info = m.campaign;
        e.missions = m.levels;
        e.saved = Some((e.info.clone(), e.missions.clone()));
        e.source = Some((package.to_owned(), path.to_owned()));
        e.selected = None;
        Ok(())
    }

    /// Save the open campaign in local package `package`, at
    /// `campaigns/<key>/campaign.toml`. A key changed since the last save
    /// saves beside the old file, which stays.
    pub fn campaign_save(&mut self, package: &str) -> Result<String, Refusal> {
        let e = &self.game_setup.campaign;
        if let Some(why) = e.refusal() {
            return Err(Refusal::Refused(why));
        }
        let text = e.manifest().to_text().map_err(|err| Refusal::Refused(err.0))?;
        let rel = source_of(&e.info.key);
        package_doc::put_item_file(&self.data_root(), package, Kind::Data, &rel, Maps::default(), &text)?;
        let e = &mut self.game_setup.campaign;
        e.saved = Some((e.info.clone(), e.missions.clone()));
        e.source = Some((package.to_owned(), rel.clone()));
        Ok(rel)
    }

    /// Play the open campaign from mission `n`: when its level is the open
    /// document, ask for the editor's own game on it (`started` true);
    /// else open the level as the Open level picker does, to be played
    /// once it is open. The mission's difficulty, skulls and seats are not
    /// sent: the game's start takes none of them from Studio.
    pub fn campaign_play(&mut self, n: usize) -> Result<Played, String> {
        use super::super::level_catalog::{OpenWith, What};
        let mission = self.game_setup.campaign.missions.get(n).cloned().ok_or_else(|| format!("no mission {n}"))?;
        let open = self.session.map_name().is_some_and(|m| m.eq_ignore_ascii_case(&mission.map))
            || self.loaded_halo1().is_some_and(|m| m.eq_ignore_ascii_case(&mission.map));
        if open {
            let req = crate::play::pair::Request::StartOwn;
            let (Some(_), Some(link)) = (self.pairing.published.as_ref(), self.pairing.link.as_deref()) else {
                return Err("the game starts from the editor window or h2-editor --serve: this editor has neither".into());
            };
            if let Some(why) = req.refusal(link) {
                return Err(why.to_string());
            }
            self.pairing.requests.push(req);
            return Ok(Played { mission, started: true });
        }
        let game = mission.game.clone().unwrap_or_else(|| "halo2".into());
        let action = {
            let catalog = self.level_catalog("");
            catalog
                .tabs
                .iter()
                .filter(|t| t.key == game)
                .flat_map(|t| &t.groups)
                .flat_map(|g| &g.entries)
                .find(|e| e.stem.eq_ignore_ascii_case(&mission.map))
                .and_then(|e| match &e.what {
                    What::Open(OpenWith::Content { kind, path, map }) => {
                        Some(super::super::Action::OpenContent { kind: *kind, path: path.clone(), map: map.clone() })
                    }
                    What::Open(OpenWith::Select(stem)) => Some(super::super::Action::SelectMap(stem.clone())),
                    What::Open(OpenWith::SelectHalo1(stem)) => Some(super::super::Action::SelectHalo1Map(stem.clone())),
                    _ => None,
                })
        };
        let action =
            action.ok_or_else(|| format!("{game} {}: no source Studio can open holds it (levels.list)", mission.map))?;
        self.dispatch(action);
        Ok(Played { mission, started: false })
    }

    /// The campaigns saved in the packages that are on.
    pub fn campaigns(&self) -> Vec<(String, String, CampaignManifest)> {
        let set = super::super::assets::read_set(&self.data_root());
        let mut out = Vec::new();
        for loaded in set.loaded() {
            let manifest = &loaded.package.manifest;
            for item in &manifest.items {
                let Some(source) = item.source.as_deref() else { continue };
                if item.kind != Kind::Data || !source.starts_with(&format!("{DIR}/")) || !source.ends_with(MANIFEST_FILE) {
                    continue;
                }
                let Some(text) = loaded.files.get(source).and_then(|b| std::str::from_utf8(b).ok()) else { continue };
                if let Ok(m) = CampaignManifest::parse(text) {
                    out.push((manifest.package.id.clone(), source.to_owned(), m));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(e: &mut CampaignEditor, game: &str, map: &str) {
        e.apply(CampaignEdit::Add { game: game.into(), map: map.into(), name: map.into(), at: None }).unwrap();
    }

    #[test]
    fn missions_mix_games_reorder_and_carry_their_settings() {
        let mut e = CampaignEditor::default();
        assert!(e.refusal().is_some(), "no mission yet");
        add(&mut e, "halo1", "a10");
        add(&mut e, "halo2", "01a_tutorial");
        add(&mut e, "halo3", "010_jungle");
        e.apply(CampaignEdit::Move { from: 2, to: 0 }).unwrap();
        let order: Vec<&str> = e.missions.iter().map(|m| m.map.as_str()).collect();
        assert_eq!(order, ["010_jungle", "a10", "01a_tutorial"]);
        e.apply(CampaignEdit::Set { index: 1, set: json!({"difficulty": "heroic", "skulls": ["iron"], "coop": 2, "end": "tv_end"}) })
            .unwrap();
        assert_eq!(e.missions[1].difficulty.as_deref(), Some("heroic"));
        e.apply(CampaignEdit::Set { index: 1, set: json!({"coop": null}) }).unwrap();
        assert_eq!(e.missions[1].coop, None, "null clears a field");
        assert!(e.apply(CampaignEdit::Set { index: 1, set: json!({"coop": 9}) }).is_err());
        assert!(e.apply(CampaignEdit::Set { index: 1, set: json!({"skulls": ["envy", "envy"]}) }).is_err());
        assert!(e.apply(CampaignEdit::Add { game: "halo1".into(), map: "a10".into(), name: "x".into(), at: None }).is_err());
        assert_eq!(e.refusal(), None);
        let text = e.manifest().to_text().unwrap();
        assert_eq!(CampaignManifest::parse(&text).unwrap().levels, e.missions);
        e.apply(CampaignEdit::Info(json!({"key": "Bad Key"}))).unwrap();
        assert!(e.refusal().unwrap().contains("key"));
        assert_eq!(source_of("mixed"), "campaigns/mixed/campaign.toml");
    }
}
