//! The Campaigns page of the Game setup document
//! (docs/apps/studio/game-campaigns.md): a campaign is its missions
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
use super::Replace;
use super::SaveAs;
use super::steps::Steps;

/// The folder of a package campaigns are saved in.
pub const DIR: &str = "campaigns";

/// Whether `map` is one of `missions` already: a level is in a campaign
/// once, by its map name whatever game it is from. Add refuses it and
/// Add mission's picker does not offer it.
pub fn mission_taken(missions: &[LevelInfo], map: &str) -> bool {
    missions.iter().any(|m| m.map == map)
}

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
    /// The missions Remove took, newest last: Undo Remove puts the newest
    /// back where it was, with its settings and the selection it had.
    pub removed: Vec<Removed>,
    /// New or another saved campaign, asked for while this one has
    /// unsaved edits: it waits on Save, Discard or Cancel
    /// (`SetupAction::ResolveCampaign`).
    pub pending: Option<Replace>,
    /// The campaign before each edit since it was opened: Edit > Undo and
    /// Redo while the page is in front.
    pub steps: Steps<Snapshot>,
}

/// What a step of [`CampaignEditor::steps`] puts back: the campaign, its
/// missions, the selection and the missions Undo Remove can still return.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    info: CampaignInfo,
    missions: Vec<LevelInfo>,
    selected: Option<usize>,
    removed: Vec<Removed>,
}

/// A mission Remove took: where it was, the whole mission and the
/// selection before it went.
#[derive(Clone, Debug, PartialEq)]
pub struct Removed {
    pub at: usize,
    pub mission: LevelInfo,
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
            removed: Vec::new(),
            pending: None,
            steps: Steps::default(),
        }
    }
}

/// Where Save would write the open campaign in a package, and what is
/// saved there already ([`App::campaign_destination`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    pub package: String,
    /// `campaigns/<key>/campaign.toml`.
    pub path: String,
    /// The name of a different campaign saved at `path`: one that was not
    /// opened from or saved to it here. Save leaves it alone unless
    /// Replace is chosen.
    pub taken: Option<String>,
    /// When taken: the free key a copy saves under.
    pub copy: Option<String>,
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
    /// Put back the mission Remove took last, where it was.
    UndoRemove,
    /// Drag a mission to another place in the order.
    Move { from: usize, to: usize },
    /// Merge `set` (a level's fields as the manifest spells them) onto
    /// mission `index`; `null` clears a field.
    Set { index: usize, set: Value },
    Select(Option<usize>),
    New,
}

/// What differs between two of the campaign's states, as the name of a step.
fn did(before: &Snapshot, after: &Snapshot) -> String {
    let (was, now) = (&before.missions, &after.missions);
    let missing = |of: &[LevelInfo], from: &[LevelInfo]| of.iter().find(|m| !from.contains(m)).map(|m| if m.name.is_empty() { m.map.clone() } else { m.name.clone() });
    match now.len().cmp(&was.len()) {
        std::cmp::Ordering::Greater => format!("add {}", missing(now, was).unwrap_or_else(|| "a mission".into())),
        std::cmp::Ordering::Less => format!("remove {}", missing(was, now).unwrap_or_else(|| "a mission".into())),
        std::cmp::Ordering::Equal => match missing(now, was) {
            Some(name) => format!("change {name}"),
            None if was != now => "move a mission".to_owned(),
            None if before.info.name != after.info.name => "change the name".to_owned(),
            None => "change the campaign".to_owned(),
        },
    }
}

impl CampaignEditor {
    pub fn manifest(&self) -> CampaignManifest {
        CampaignManifest { format: FORMAT, campaign: self.info.clone(), levels: self.missions.clone() }
    }

    /// It differs from what was last opened or saved; a new campaign
    /// nobody has touched has nothing to save.
    pub fn dirty(&self) -> bool {
        match &self.saved {
            Some((info, missions)) => (info, missions) != (&self.info, &self.missions),
            None => {
                let blank = Self::default();
                (&blank.info, &blank.missions) != (&self.info, &self.missions)
            }
        }
    }

    /// Why the campaign cannot be saved, or `None`.
    pub fn refusal(&self) -> Option<String> {
        if self.missions.is_empty() {
            return Some("a campaign has at least one mission".into());
        }
        self.manifest().validate().err().map(|e| e.0)
    }

    /// The names of the steps Undo (`undo`), or Redo, takes, the next one
    /// first and at most `most`.
    pub fn step_names(&self, undo: bool, most: usize) -> Vec<String> {
        let now = self.snapshot();
        self.steps.changes(&now, undo).take(most).map(|(before, after)| did(before, after)).collect()
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            info: self.info.clone(),
            missions: self.missions.clone(),
            selected: self.selected,
            removed: self.removed.clone(),
        }
    }

    /// Take one step of the campaign's history back (`undo`) or forward:
    /// false with none that way.
    pub fn step(&mut self, undo: bool) -> bool {
        let Some(s) = self.steps.step(self.snapshot(), undo) else { return false };
        (self.info, self.missions, self.selected, self.removed) = (s.info, s.missions, s.selected, s.removed);
        true
    }

    /// Apply `edit`. A change to the campaign is a step of
    /// [`Self::steps`]: the letters typed into one field are one step.
    pub fn apply(&mut self, edit: CampaignEdit) -> Result<(), String> {
        let mut next = self.clone();
        let run = match &edit {
            CampaignEdit::Info(set) => text_run(set).map(|k| format!("info:{k}")),
            CampaignEdit::Set { index, set } => text_run(set).map(|k| format!("set:{index}:{k}")),
            _ => None,
        };
        let fresh = matches!(edit, CampaignEdit::New);
        if matches!(edit, CampaignEdit::Select(_)) {
            next.steps.seal();
        }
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
                if mission_taken(&next.missions, &map) {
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
                let mission = next.missions.remove(i);
                next.removed.push(Removed { at: i, mission, selected: next.selected });
                next.selected = None;
            }
            CampaignEdit::UndoRemove => {
                let r = next.removed.pop().ok_or("no removed mission to put back")?;
                if next.missions.iter().any(|m| m.map == r.mission.map) {
                    return Err(format!("{} is a mission again: remove it first to put the old one back", r.mission.map));
                }
                if next.missions.len() >= MAX_LEVELS {
                    return Err(format!("a campaign has {MAX_LEVELS} missions at most"));
                }
                let at = r.at.min(next.missions.len());
                next.missions.insert(at, r.mission);
                next.selected = r.selected.filter(|s| *s < next.missions.len());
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
        if !fresh {
            // Selection alone is no step: the snapshot's selection rides
            // with the edit it came with.
            let (before, after) = (self.snapshot(), next.snapshot());
            if (&before.info, &before.missions) != (&after.info, &after.missions) {
                next.steps.record(before, &after, run);
            }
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
            "removed": self.removed.last().map(|r| json!({"map": r.mission.map, "at": r.at})),
        })
    }
}

/// The text fields `set` names, sorted and joined: the run of typing an
/// edit of them belongs to. A pick (a number, a list, a choice) is a step
/// of its own.
fn text_run(set: &Value) -> Option<String> {
    let obj = set.as_object()?;
    if obj.is_empty() || !obj.values().all(Value::is_string) {
        return None;
    }
    let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
    keys.sort_unstable();
    Some(keys.join(","))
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

/// A level a mission may be: its game, map and name, from the catalogue
/// a level opens from, and whether it opens now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pickable {
    pub game: String,
    pub map: String,
    pub name: String,
    pub state: LevelState,
}

/// Whether a mission's level opens, as the catalogue says: ready, in a
/// source to import first, in one being imported now, in one Studio
/// cannot open (the catalogue's own reason), or in no source at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LevelState {
    Ready,
    /// Its source is to import first (the Imports page).
    NeedsImport,
    /// Its source is being imported: it opens when that is done.
    Importing,
    /// Its source is one Studio cannot open, for this reason; nothing
    /// Studio offers changes that.
    Unsupported(String),
    /// No source Studio has holds it (open a disc or map).
    Missing,
}

impl LevelState {
    /// Its word in `campaign.levels` and on the page.
    pub fn word(&self) -> &'static str {
        match self {
            LevelState::Ready => "ready",
            LevelState::NeedsImport => "needs import",
            LevelState::Importing => "importing",
            LevelState::Unsupported(_) => "unsupported",
            LevelState::Missing => "missing",
        }
    }

    /// Why it does not open, in words; none when it opens.
    pub fn why(&self) -> Option<String> {
        match self {
            LevelState::Ready => None,
            LevelState::NeedsImport => Some("Its level is in a source not imported yet: import it on the Imports page, then it opens".into()),
            LevelState::Importing => Some(super::super::level_catalog::IMPORTING.into()),
            LevelState::Unsupported(why) => Some(why.clone()),
            LevelState::Missing => Some("Its level is in no game file Studio has: open the disc or map it is from".into()),
        }
    }

    /// Which of two sources of one level decides: the one nearest to
    /// opening.
    fn rank(&self) -> u8 {
        match self {
            LevelState::Ready => 0,
            LevelState::Importing => 1,
            LevelState::NeedsImport => 2,
            LevelState::Unsupported(_) => 3,
            LevelState::Missing => 4,
        }
    }
}

/// Mission `m`'s level among `levels` ([`App::campaign_levels`]).
pub fn mission_state(levels: &[Pickable], m: &LevelInfo) -> LevelState {
    let game = m.game.as_deref().unwrap_or("halo2");
    levels
        .iter()
        .find(|l| l.game == game && l.map.eq_ignore_ascii_case(&m.map))
        .map_or(LevelState::Missing, |l| l.state.clone())
}

/// What [`App::campaign_play`] did.
pub struct Played {
    pub mission: LevelInfo,
    /// The game was asked for; else the level was opened.
    pub started: bool,
}

/// What a mission's play button sends with the level.
pub const MISSION_SETTINGS_SENT: &str =
    "It plays on the mission's difficulty, skulls, start and end. Co-op seats count in a lobby, and this game has one player";

impl App {
    /// Mission level `map` is the open document, so its play button asks
    /// the game to start it rather than opening it.
    pub fn campaign_mission_open(&self, map: &str) -> bool {
        self.session.map_name().is_some_and(|m| m.eq_ignore_ascii_case(map))
            || self.loaded_halo1().is_some_and(|m| m.eq_ignore_ascii_case(map))
    }

    /// The picture of level `map` of `game`, once it is read: from its
    /// source's own files, else the open Halo 2 source's card.
    pub fn campaign_level_picture(&self, game: &str, map: &str) -> Option<std::sync::Arc<super::super::map_pack::Picture>> {
        let found: &[level_sources::Found] = self.content().map_or(&[], |f| &f.levels);
        found
            .iter()
            .filter(|f| f.game == game)
            .find_map(|f| self.level_picture(&f.path, map))
            .or_else(|| self.halo2_card(map).filter(|_| game == "halo2")?.picture.as_ref())
            .cloned()
    }

    /// The levels a mission may be: every campaign level of Halo 1, 2 or
    /// 3 in the catalogue a level opens from (`level_catalog`, what Open
    /// level and [`Self::campaign_play`] use: the scanned folder and the
    /// disc or map opened by hand), each once, with whether it opens now
    /// or needs importing first.
    pub fn campaign_levels(&self) -> Vec<Pickable> {
        use super::super::level_catalog::What;
        use level_sources::Mode;
        let catalog = self.level_catalog("");
        let mut out: Vec<Pickable> = Vec::new();
        for tab in catalog.tabs.iter().filter(|t| content::campaign_list::GAMES.contains(&t.key.as_str())) {
            for e in tab.groups.iter().flat_map(|g| &g.entries) {
                if e.mode != Mode::Campaign || e.stem.is_empty() {
                    continue;
                }
                // The catalogue's own reason: a source being imported, one
                // Studio cannot open, or one to import.
                let state = match &e.what {
                    What::Open(_) => LevelState::Ready,
                    What::Import { .. } | What::ImportOpen { .. } => LevelState::NeedsImport,
                    What::Locked(why) if why == super::super::level_catalog::IMPORTING => LevelState::Importing,
                    What::Locked(why) => LevelState::Unsupported(why.clone()),
                    What::Unsupported(_) | What::Package(_) => continue,
                };
                match out.iter_mut().find(|p| p.game == tab.key && p.map.eq_ignore_ascii_case(&e.stem)) {
                    // Its best source decides: the one nearest to opening.
                    Some(p) => {
                        if state.rank() < p.state.rank() {
                            p.state = state;
                        }
                    }
                    None => out.push(Pickable { game: tab.key.clone(), map: e.stem.clone(), name: e.title.clone(), state }),
                }
            }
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
        e.removed.clear();
        e.steps = Steps::default();
        Ok(())
    }

    /// Where Save would write the open campaign in local package
    /// `package`, and the name of a different campaign saved there: one
    /// this campaign was not opened from or saved to.
    pub fn campaign_destination(&self, package: &str) -> Destination {
        let data = self.data_root();
        let e = &self.game_setup.campaign;
        let saved_name = |rel: &str| -> Option<String> {
            let text = package_doc::item_file(&data, package, Kind::Data, rel).ok().flatten()?;
            Some(CampaignManifest::parse(&text).map_or_else(|_| rel.to_owned(), |m| m.campaign.name))
        };
        let path = source_of(&e.info.key);
        let own = e.source.as_ref().is_some_and(|(p, r)| p == package && *r == path);
        let taken = if own { None } else { saved_name(&path) };
        let copy = taken.as_ref().map(|_| {
            (2..)
                .map(|n| format!("{}_{n}", e.info.key))
                .find(|key| saved_name(&source_of(key)).is_none())
                .expect("some number is free")
        });
        Destination { package: package.to_owned(), path, taken, copy }
    }

    /// Save the open campaign in local package `package`, at
    /// `campaigns/<key>/campaign.toml`. A key changed since the last save
    /// saves beside the old file, which stays. Refused when a different
    /// campaign is saved there ([`Self::campaign_save_as`] chooses).
    pub fn campaign_save(&mut self, package: &str) -> Result<String, Refusal> {
        let dest = self.campaign_destination(package);
        if let (Some(name), Some(copy)) = (&dest.taken, &dest.copy) {
            return Err(Refusal::Refused(format!(
                "{} in {package} holds the campaign {name}: save this one as a copy ({copy}) or replace it",
                dest.path
            )));
        }
        self.campaign_save_as(package, SaveAs::Replace)
    }

    /// [`Self::campaign_save`], with the choice made for a different
    /// campaign saved under the key: `Copy` saves this one under the free
    /// key beside it, `Replace` overwrites it.
    pub fn campaign_save_as(&mut self, package: &str, how: SaveAs) -> Result<String, Refusal> {
        if let Some(why) = self.game_setup.campaign.refusal() {
            return Err(Refusal::Refused(why));
        }
        if how == SaveAs::Copy
            && let Some(key) = self.campaign_destination(package).copy
        {
            self.game_setup.campaign.apply(CampaignEdit::Info(json!({"key": key}))).map_err(Refusal::Refused)?;
        }
        let e = &self.game_setup.campaign;
        let text = e.manifest().to_text().map_err(|err| Refusal::Refused(err.0))?;
        let rel = source_of(&e.info.key);
        package_doc::put_item_file(&self.data_root(), package, Kind::Data, &rel, Maps::default(), &text)?;
        self.game_setup.written += 1;
        let e = &mut self.game_setup.campaign;
        e.saved = Some((e.info.clone(), e.missions.clone()));
        e.source = Some((package.to_owned(), rel.clone()));
        Ok(rel)
    }

    /// Play the open campaign from mission `n`: when its level is the open
    /// document, ask for the editor's own game on it with the mission's
    /// settings as the page has them, saved or not (`started` true); else
    /// open the level as the Open level picker does, to be played once it
    /// is open. The page's button says which: Open level or Start mission.
    pub fn campaign_play(&mut self, n: usize) -> Result<Played, String> {
        use super::super::level_catalog::{OpenWith, What};
        let mission = self.game_setup.campaign.missions.get(n).cloned().ok_or_else(|| format!("no mission {n}"))?;
        if self.campaign_mission_open(&mission.map) {
            let req = crate::play::pair::Request::StartMission(Box::new(mission.clone()));
            let (Some(_), Some(link)) = (self.pairing.published.as_ref(), self.pairing.link.as_deref()) else {
                return Err("the game starts from the editor window or h2studio --serve: this editor has neither".into());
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
            action.ok_or_else(|| format!("{game} {}: no source ick can open holds it (levels.list)", mission.map))?;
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
