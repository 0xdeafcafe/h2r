//! Game setup in Studio (docs/apps/studio/game-setup.md): the skull sets
//! and the campaigns, each a tab of its own (`Doc::Skulls`,
//! `Doc::Campaigns`, opened by page key with `App::open_page`), and the
//! Firefight and Siege tools of the Map home. Each saves as content of the
//! edit target: a skull set and a campaign as a `data` item, a Firefight
//! or Siege setup as the open map's map variant (`map-variant` item).
//!
//! **Game content** (`Doc::GameContent`, page key `game-content`,
//! [`game_content`]) lists the game types, one `.rules` file each. A game
//! type opens on the game type page ([`game_type`]: its Rules, Presets and
//! Map setup lenses; the rules and the presets are one file and save
//! together). A mode the open level cannot take stays listed with
//! [`mode_blocker`]'s reason.
pub mod campaign;
pub mod game_content;
pub mod game_type;
pub mod firefight;
pub mod presets;
pub mod siege;
pub mod skulls;
pub mod steps;
pub mod variant_doc;

use super::level_tab::LevelTab;
pub use super::rules_edit::Resolve;

/// A game mode authored on one map, in an editor of its own in the Map
/// home: its marks, its schedule and its playtest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapMode {
    Firefight,
    Siege,
}

impl MapMode {
    pub const ALL: [Self; 2] = [Self::Firefight, Self::Siege];

    pub fn label(self) -> &'static str {
        match self {
            Self::Firefight => "Firefight",
            Self::Siege => "Siege",
        }
    }

    /// The mode's word (`shell.menu` ids, `game_setup.open`).
    pub fn word(self) -> &'static str {
        match self {
            Self::Firefight => "firefight",
            Self::Siege => "siege",
        }
    }

    pub fn of(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.word() == word)
    }

    /// The Map home tool that edits it.
    pub fn tab(self) -> LevelTab {
        match self {
            Self::Firefight => LevelTab::Firefight,
            Self::Siege => LevelTab::Siege,
        }
    }

    /// What it plays like, one line.
    pub fn pitch(self) -> &'static str {
        match self {
            Self::Firefight => "Co-op survival: waves of AI arrive by Phantom, pod or on foot",
            Self::Siege => "Attackers take sites phase by phase, then storm the final stand",
        }
    }

    /// What its editor sets, one line.
    pub fn authors(self) -> &'static str {
        match self {
            Self::Firefight => "Drops, defend points, crates, rounds, waves and squads",
            Self::Siege => "Phases, sites, attack and defend spawns, gates and the goal",
        }
    }

    /// The editor's test button.
    pub fn playtest_label(self) -> &'static str {
        match self {
            Self::Firefight => "Test my waves",
            Self::Siege => "Walk phases",
        }
    }

    /// What the test runs, truthfully: what it takes from the editor and
    /// what it does not check.
    pub fn playtest_note(self) -> &'static str {
        match self {
            Self::Firefight => {
                "Boots this map in a Forge session holding the editor's marks, crates, AI ground recipe and \
                 waves as they are now, unsaved edits included. Start them with Test waves in Forge's Waves \
                 screen: the test runs at Normal with no skulls and does not spend lives"
            }
            Self::Siege => {
                "Runs the siege script on the fake game over the layout as it is now, unsaved edits included: \
                 one attacker stands on each phase's first site, then on the goal. It checks the phase order, \
                 spawns, gates and the win; not the map's geometry, reach or balance"
            }
        }
    }
}

/// The kind of level open, as far as the map modes care.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenLevel {
    None,
    Multiplayer,
    Campaign,
    Halo1,
    /// A main menu or shared map.
    Other,
}

/// Why no map mode can be authored on `level`, and how to get one that
/// can; `None` when it can.
pub fn mode_blocker(level: OpenLevel) -> Option<&'static str> {
    match level {
        OpenLevel::Multiplayer => None,
        OpenLevel::None => Some("Needs a Halo 2 multiplayer map. Open one from Content > Scenarios (Lockout, Coagulation, any custom map)"),
        OpenLevel::Campaign => Some("This is a campaign mission. Open a Halo 2 multiplayer map from Content > Scenarios"),
        OpenLevel::Halo1 => Some("Halo 1 maps are not supported yet. Open a Halo 2 multiplayer map from Content > Scenarios"),
        OpenLevel::Other => Some("This level is not a multiplayer map. Open one from Content > Scenarios"),
    }
}

/// One line of an editor's readiness list: what it is, whether it is
/// done, what to do or what was found, and whether Save waits on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub label: &'static str,
    pub done: bool,
    pub note: String,
    pub blocks: bool,
}

impl Check {
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({"label": self.label, "done": self.done, "note": self.note, "blocks": self.blocks})
    }
}

/// The game setup's state in the App.
#[derive(Default)]
pub struct GameSetup {
    pub skulls: skulls::SkullsPage,
    pub campaign: campaign::CampaignEditor,
    /// The game type page's Presets lens.
    pub presets: presets::PresetsPage,
    pub firefight: firefight::FirefightTool,
    pub siege: siege::SiegeTool,
    /// Game content's tab is open (`Doc::GameContent`): set by its page
    /// key, cleared when the tab closes.
    pub hub: bool,
    /// Game content's search and filter.
    pub content_query: String,
    pub content_origin: Option<game_content::Origin>,
    /// The row Game content has selected (its id): its Open and Playtest
    /// stay shown.
    pub content_selected: Option<String>,
    /// Game content's rows, kept between frames.
    pub rows: Option<Vec<game_content::Row>>,
    /// The mode Game content points at: the one asked for that the open
    /// level cannot take.
    pub hub_focus: Option<MapMode>,
    /// The game type page's lens.
    pub game_type: game_type::GameTypePage,
    /// Skull sets and campaigns written so far: a page's saved list and
    /// where Save writes are read again when it moves, after the write
    /// rather than when Save is pressed.
    pub written: u64,
    /// The open level's kind, by map name: read from its header once.
    level: Option<(Option<String>, OpenLevel)>,
}

/// An edit from the game setup's pages and tools: what the window's
/// controls send, which the agent API's methods make through the same
/// functions.
#[derive(Clone, Debug, PartialEq)]
pub enum SetupAction {
    Skulls(skulls::SkullsEdit),
    Campaign(campaign::CampaignEdit),
    Firefight(firefight::FirefightEdit),
    Siege(siege::SiegeEdit),
    /// An edit of the open game type's presets (its Presets lens).
    Preset(presets::PresetEdit),
    /// Open a skull set or a campaign saved in a package.
    OpenSkulls { package: String, path: String },
    OpenCampaign { package: String, path: String },
    /// Save to the edit target, as the page's or tool's Save does.
    Save(Saved),
    /// Save a skull set or a campaign whose file holds a different one in
    /// the edit target, as chosen: a copy beside it, or over it.
    SaveAs(Saved, SaveAs),
    /// The answer to New or another saved set or campaign, waiting on the
    /// open one's unsaved edits ([`Replace`]).
    ResolveSkulls(Resolve),
    ResolveCampaign(Resolve),
    /// Play the open campaign from mission n (`campaign.play`).
    PlayMission(usize),
    /// The Siege tool's Plan from map, with the layout recipe's defaults.
    PlanSiege,
    /// Show Game content in the Game setup document, or go back to its
    /// page (`shell.menu game-content` shows it).
    Hub(bool),
    /// Show the game types of one origin, or all.
    ContentOrigin(Option<game_content::Origin>),
    /// Read Game content's rows again.
    ContentRefresh,
    /// Run a row's action ([`App::game_content_open`]).
    ContentOpen { id: String, act: game_content::RowAction },
    /// Show a lens of the game type page.
    Lens(game_type::Lens),
    /// Save one lens of the game type page, and nothing else.
    SaveLens(game_type::Lens),
    /// Open a map mode's editor, or, when the open level cannot take it,
    /// Game content on its row with the reason.
    OpenMode(MapMode),
    /// Test the editor's own setup ([`MapMode::playtest_note`]): Firefight
    /// boots a Forge session with the waves, Siege walks the layout.
    Playtest(MapMode),
}

/// What would take the open skull set's or campaign's place: New, or one
/// saved in a package. With unsaved edits it waits on Save, Discard or
/// Cancel; the one open already is never opened over itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Replace {
    New,
    Open { package: String, path: String },
}

/// What a [`SetupAction::Save`] writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    Skulls,
    Campaign,
    Firefight,
    Siege,
}

/// How Save treats a different skull set or campaign saved under the open
/// one's file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveAs {
    /// Keep it: save the open one beside it under a free name.
    Copy,
    /// Overwrite it. Only when chosen.
    Replace,
}

impl super::App {
    /// [`super::Action::GameSetup`].
    pub(super) fn run_game_setup(&mut self, action: SetupAction) {
        let done = match action {
            // New waits on a changed set or campaign's Save, Discard or
            // Cancel, as opening another saved one does.
            SetupAction::Skulls(skulls::SkullsEdit::New) => self.skulls_replace(Replace::New),
            SetupAction::Campaign(campaign::CampaignEdit::New) => self.campaign_replace(Replace::New),
            SetupAction::Skulls(edit) => self.game_setup.skulls.apply(edit),
            SetupAction::Campaign(edit) => self.game_setup.campaign.apply(edit),
            SetupAction::ResolveSkulls(answer) => self.skulls_resolve(answer),
            SetupAction::ResolveCampaign(answer) => self.campaign_resolve(answer),
            SetupAction::Firefight(edit) => self.firefight_edit(edit),
            SetupAction::Siege(edit) => self.game_setup.siege.apply(edit),
            SetupAction::Preset(edit) => {
                // Only what the person did is said: the form's own changes
                // show in the form.
                let said = matches!(
                    edit,
                    presets::PresetEdit::Import(_) | presets::PresetEdit::Export(_) | presets::PresetEdit::Playtest
                );
                self.preset_apply(edit).map(|line| {
                    if said {
                        self.info(line);
                    }
                })
            }
            SetupAction::OpenSkulls { package, path } => self.skulls_replace(Replace::Open { package, path }),
            SetupAction::OpenCampaign { package, path } => self.campaign_replace(Replace::Open { package, path }),
            // With no package to save in, the picker asks which and the
            // save runs once one is chosen (`App::hold_target_save`).
            SetupAction::Save(what) if self.edit_target().is_none() => {
                self.hold_target_save(super::Action::GameSetup(SetupAction::Save(what)));
                Ok(())
            }
            SetupAction::Save(what) => {
                self.game_setup.rows = None;
                self.save_setup(what)
            }
            SetupAction::SaveAs(what, how) => {
                self.game_setup.rows = None;
                self.save_setup_as(what, how)
            }
            SetupAction::PlayMission(n) => self.campaign_play(n).map(|played| {
                let map = played.mission.map;
                if played.started {
                    self.info(format!("Asked the game to start {map} with its defaults: {}", campaign::MISSION_SETTINGS_NOT_SENT));
                } else {
                    self.info(format!("Opening {map}"));
                }
            }),
            SetupAction::PlanSiege => self.siege_plan(&forge_doc::siege_layout::Recipe::default()),
            // Game content is a tab: shown by its page key, gone when closed.
            SetupAction::Hub(true) => {
                self.game_setup.rows = None;
                self.open_page(game_content::KIND)
            }
            SetupAction::Hub(false) => {
                self.close_doc(super::Doc::GameContent);
                Ok(())
            }
            SetupAction::ContentOrigin(origin) => {
                self.game_setup.content_origin = origin;
                Ok(())
            }
            SetupAction::ContentRefresh => {
                self.game_setup.rows = None;
                Ok(())
            }
            SetupAction::ContentOpen { id, act } => self.game_content_open(&id, act, None, false).map(|said| self.info(said)),
            SetupAction::Lens(lens) => {
                self.game_type_lens(lens);
                Ok(())
            }
            // Map setup and the Presets shortcut save as Save does: with no
            // package, the picker asks which first.
            SetupAction::SaveLens(lens) if self.edit_target().is_none() && self.game_type_save_refusal(lens).is_none() => {
                self.hold_target_save(super::Action::GameSetup(SetupAction::SaveLens(lens)));
                Ok(())
            }
            SetupAction::SaveLens(lens) => {
                self.game_setup.rows = None;
                self.game_type_save(lens).map(|said| self.info(said))
            }
            SetupAction::OpenMode(mode) => {
                self.open_map_mode(mode);
                Ok(())
            }
            SetupAction::Playtest(mode) => self.playtest_map_mode(mode).map(|said| self.info(said)),
        };
        if let Err(why) = done {
            self.error(why);
        }
    }

    /// The open level's kind, read from its header the first time a map is
    /// asked about (a Halo 1 level, or one with no readable header, without).
    pub fn map_mode_level(&mut self) -> OpenLevel {
        let name = self.session.map_name().map(str::to_owned);
        let halo1 = self.loaded_halo1().is_some();
        if !halo1
            && let Some((known, kind)) = &self.game_setup.level
            && *known == name
        {
            return *kind;
        }
        let kind = if halo1 {
            OpenLevel::Halo1
        } else if !self.session.is_open() || name.is_none() {
            OpenLevel::None
        } else {
            let header = self.session.source().and_then(|s| s.open().ok()).map(|m| m.header().cache_type);
            match header {
                // A map Studio made has no file yet: it is a multiplayer map.
                None | Some(map::CacheType::Multiplayer) => OpenLevel::Multiplayer,
                Some(map::CacheType::Campaign) => OpenLevel::Campaign,
                Some(_) => OpenLevel::Other,
            }
        };
        self.game_setup.level = Some((name, kind));
        kind
    }

    /// Why no map mode's editor can open on the open level now.
    pub fn map_mode_blocker(&mut self) -> Option<&'static str> {
        let level = self.map_mode_level();
        mode_blocker(level).or_else(|| self.level_tab().is_none().then_some("The map is still opening"))
    }

    /// [`SetupAction::OpenMode`]: the mode's Map home editor, else Game
    /// content on the mode's row, which says why and where to go.
    pub fn open_map_mode(&mut self, mode: MapMode) {
        if self.map_mode_blocker().is_none() && self.choose_level_tab(mode.tab()) {
            self.game_setup.hub = false;
            self.game_setup.hub_focus = None;
            return;
        }
        self.game_setup.hub = true;
        self.game_setup.hub_focus = Some(mode);
        self.game_setup.content_query.clear();
        self.game_setup.content_origin = None;
        if let Err(why) = self.open_page(game_content::KIND) {
            self.error(why);
        }
    }

    /// [`SetupAction::Playtest`]: test the editor's own setup on the open
    /// map ([`MapMode::playtest_note`]). Answers what happened, in words.
    pub fn playtest_map_mode(&mut self, mode: MapMode) -> Result<String, String> {
        if let Some(why) = self.map_mode_blocker() {
            return Err(format!("{}: {why}", mode.label()));
        }
        match mode {
            MapMode::Firefight => self.firefight_playtest().map_err(|why| format!("Test my waves: {why}")),
            MapMode::Siege => match self.siege_walk() {
                Ok(true) => Ok("Walk phases: the attackers took every phase and the goal".into()),
                Ok(false) => Err("Walk phases: the walk did not end in the attackers' win: see the Siege editor".into()),
                Err(why) => Err(format!("Walk phases: {why}")),
            },
        }
    }

    /// Save `what` to the edit target.
    fn save_setup(&mut self, what: Saved) -> Result<(), String> {
        let package = self.edit_target().ok_or_else(|| super::edit_target::NO_TARGET.to_owned())?;
        let path = match what {
            Saved::Skulls => self.skulls_save(&package),
            Saved::Campaign => self.campaign_save(&package),
            Saved::Firefight => self.firefight_save(&package),
            Saved::Siege => self.siege_save(&package),
        }
        .map_err(|e| e.to_string())?;
        self.info(format!("saved {path} in {package}"));
        Ok(())
    }

    /// [`SetupAction::SaveAs`]: a skull set or a campaign to the edit
    /// target, as a copy beside a different one saved under its file, or
    /// over it.
    fn save_setup_as(&mut self, what: Saved, how: SaveAs) -> Result<(), String> {
        let package = self.edit_target().ok_or_else(|| super::edit_target::NO_TARGET.to_owned())?;
        let path = match what {
            Saved::Skulls => self.skulls_save_as(&package, how),
            Saved::Campaign => self.campaign_save_as(&package, how),
            _ => return self.save_setup(what),
        }
        .map_err(|e| e.to_string())?;
        self.info(format!("saved {path} in {package}"));
        Ok(())
    }

    /// New or a saved skull set in the open one's place. The one open
    /// already is not opened over itself; with unsaved edits the
    /// replacement waits on [`SetupAction::ResolveSkulls`].
    fn skulls_replace(&mut self, next: Replace) -> Result<(), String> {
        let page = &self.game_setup.skulls;
        if let Replace::Open { package, path } = &next
            && page.source.as_ref().is_some_and(|s| s.package == *package && s.path == *path)
        {
            return Ok(());
        }
        if page.dirty() {
            self.game_setup.skulls.pending = Some(next);
            return Ok(());
        }
        self.skulls_replace_now(next)
    }

    fn skulls_replace_now(&mut self, next: Replace) -> Result<(), String> {
        match next {
            Replace::New => self.game_setup.skulls.apply(skulls::SkullsEdit::New),
            Replace::Open { package, path } => self.skulls_open(&package, &path).map_err(|e| e.to_string()),
        }
    }

    /// The answer to a waiting skull set replacement: Save (a failed save
    /// keeps the set and the question), Discard or Cancel.
    fn skulls_resolve(&mut self, answer: Resolve) -> Result<(), String> {
        let Some(next) = self.game_setup.skulls.pending.take() else { return Ok(()) };
        match answer {
            Resolve::Cancel => Ok(()),
            Resolve::Discard => self.skulls_replace_now(next),
            // With no package to save in, the picker asks which and the
            // answer runs again once one is chosen: Save as every Save.
            Resolve::Save if self.edit_target().is_none() => {
                self.game_setup.skulls.pending = Some(next);
                self.hold_target_save(super::Action::GameSetup(SetupAction::ResolveSkulls(Resolve::Save)));
                Ok(())
            }
            Resolve::Save => match self.save_setup(Saved::Skulls) {
                Ok(()) => self.skulls_replace_now(next),
                Err(why) => {
                    self.game_setup.skulls.pending = Some(next);
                    Err(format!("Not saved, so the skull set was kept: {why}"))
                }
            },
        }
    }

    /// Why Save cannot work now for the open skull set or campaign, as its
    /// page knows it: a campaign with no mission. The question New or
    /// another row waits on offers no Save then: it says why and offers to
    /// go back and fix it. No package to save in is no refusal: Save asks
    /// which, as every Save does.
    pub fn setup_save_refusal(&self, what: Saved) -> Option<String> {
        match what {
            Saved::Campaign => self.game_setup.campaign.refusal(),
            _ => None,
        }
    }

    /// New or a saved campaign in the open one's place, as
    /// [`Self::skulls_replace`].
    fn campaign_replace(&mut self, next: Replace) -> Result<(), String> {
        let e = &self.game_setup.campaign;
        if let Replace::Open { package, path } = &next
            && e.source.as_ref().is_some_and(|(p, r)| p == package && r == path)
        {
            return Ok(());
        }
        if e.dirty() {
            self.game_setup.campaign.pending = Some(next);
            return Ok(());
        }
        self.campaign_replace_now(next)
    }

    fn campaign_replace_now(&mut self, next: Replace) -> Result<(), String> {
        match next {
            Replace::New => self.game_setup.campaign.apply(campaign::CampaignEdit::New),
            Replace::Open { package, path } => self.campaign_open(&package, &path).map_err(|e| e.to_string()),
        }
    }

    /// The answer to a waiting campaign replacement, as
    /// [`Self::skulls_resolve`].
    fn campaign_resolve(&mut self, answer: Resolve) -> Result<(), String> {
        let Some(next) = self.game_setup.campaign.pending.take() else { return Ok(()) };
        match answer {
            Resolve::Cancel => Ok(()),
            Resolve::Discard => self.campaign_replace_now(next),
            Resolve::Save if self.edit_target().is_none() && self.setup_save_refusal(Saved::Campaign).is_none() => {
                self.game_setup.campaign.pending = Some(next);
                self.hold_target_save(super::Action::GameSetup(SetupAction::ResolveCampaign(Resolve::Save)));
                Ok(())
            }
            // The page's own reason, before a save is tried.
            Resolve::Save => match self.setup_save_refusal(Saved::Campaign).map_or_else(|| self.save_setup(Saved::Campaign), Err) {
                Ok(()) => self.campaign_replace_now(next),
                Err(why) => {
                    self.game_setup.campaign.pending = Some(next);
                    Err(format!("Not saved, so the campaign was kept: {why}"))
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_modes_name_their_editor_and_test() {
        for mode in MapMode::ALL {
            assert_eq!(MapMode::of(mode.word()), Some(mode));
            assert!(!mode.pitch().is_empty() && !mode.authors().is_empty());
        }
        assert_eq!(MapMode::Firefight.tab(), LevelTab::Firefight);
        assert_eq!(MapMode::Siege.tab(), LevelTab::Siege);
        assert_eq!(MapMode::Firefight.playtest_label(), "Test my waves");
        assert!(MapMode::Siege.playtest_note().contains("not the map's geometry"));
        assert_eq!(MapMode::of("slayer"), None);
    }

    #[test]
    fn only_a_multiplayer_map_takes_a_map_mode_and_every_refusal_says_where_to_go() {
        assert_eq!(mode_blocker(OpenLevel::Multiplayer), None);
        for level in [OpenLevel::None, OpenLevel::Campaign, OpenLevel::Halo1, OpenLevel::Other] {
            let why = mode_blocker(level).unwrap();
            assert!(why.contains("Content > Scenarios"), "{level:?}: {why}");
        }
    }

    #[test]
    fn with_no_map_open_a_mode_opens_the_window_pointing_at_it_and_playtest_refuses() {
        let mut app = crate::App::new();
        assert_eq!(app.map_mode_level(), OpenLevel::None);
        app.run_game_setup(SetupAction::OpenMode(MapMode::Siege));
        assert!(app.game_setup.hub);
        assert_eq!(app.game_setup.hub_focus, Some(MapMode::Siege));
        assert_eq!(app.front_doc(), Some(crate::app::Doc::GameContent), "Game content is a tab, not a dialog");
        assert_eq!(game_content::mode_row(MapMode::Siege), "script:siege", "Game content names the mode's row");
        let why = app.playtest_map_mode(MapMode::Firefight).unwrap_err();
        assert!(why.starts_with("Firefight: Needs a Halo 2 multiplayer map"), "{why}");
        app.run_game_setup(SetupAction::Hub(false));
        assert!(!app.game_setup.hub && app.game_setup.hub_focus.is_none());
    }

    use super::campaign::CampaignEdit;
    use super::SaveAs;
    use super::skulls::SkullsEdit;
    use crate::app::package_doc;
    use content::package::Kind;
    use serde_json::json;
    use std::path::PathBuf;

    /// An editor over a fresh data root with the local package `ux`.
    fn with_package(tag: &str) -> (crate::App, PathBuf) {
        let dir = std::env::temp_dir().join(format!("h2s-game-setup-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = crate::App::new();
        app.set_data_root(dir.join("data"));
        package_doc::new(&app.data_root(), "ux", "ux").unwrap();
        (app, dir)
    }

    fn campaign(app: &mut crate::App, edit: CampaignEdit) {
        app.run_game_setup(SetupAction::Campaign(edit));
    }

    fn add(app: &mut crate::App, map: &str) {
        campaign(app, CampaignEdit::Add { game: "halo2".into(), map: map.into(), name: map.into(), at: None });
    }

    fn saved_text(app: &crate::App, path: &str) -> String {
        package_doc::item_file(&app.data_root(), "ux", Kind::Data, path).unwrap().expect("saved")
    }

    /// Blind-5 ux #31: an item with no editor of its own (here a skull
    /// set's data item) opens its package and names its file, never the
    /// item's internal key, rather than failing on Open.
    #[test]
    fn an_item_with_no_editor_opens_its_package() {
        let (mut app, dir) = with_package("no-editor");
        app.run_game_setup(SetupAction::Skulls(SkullsEdit::Name("Floaty".into())));
        let path = app.skulls_save("ux").unwrap();
        app.dispatch(crate::app::Action::OpenAsset { asset: "item:ux:0".into(), map: None });
        assert_eq!(app.package_document.id(), Some("ux"));
        assert_eq!(app.front_doc(), Some(crate::app::Doc::Package));
        let line = format!("{:?}", app.status());
        assert!(line.contains(&path) && !line.contains("item:ux"), "{line}");
        assert!(!app.status().unwrap().is_error(), "{line}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review #1: Winter tour saved under `tour`, then New, Summer tour
    /// under the same key: Save refuses and names Winter tour, which stays;
    /// Save as a copy writes beside it; Replace only when chosen. Two
    /// skull set names that give one file are the same case.
    #[test]
    fn new_never_saves_over_a_different_campaign_or_skull_set_without_a_choice() {
        let (mut app, dir) = with_package("collide");
        campaign(&mut app, CampaignEdit::Info(json!({"key": "tour", "name": "Winter tour"})));
        add(&mut app, "01a_tutorial");
        assert_eq!(app.campaign_save("ux").unwrap(), "campaigns/tour/campaign.toml");
        campaign(&mut app, CampaignEdit::New);
        assert!(app.game_setup.campaign.pending.is_none(), "nothing unsaved: New goes through");
        campaign(&mut app, CampaignEdit::Info(json!({"key": "tour", "name": "Summer tour"})));
        add(&mut app, "03a_oldmombasa");
        let dest = app.campaign_destination("ux");
        assert_eq!(dest.taken.as_deref(), Some("Winter tour"));
        assert_eq!(dest.copy.as_deref(), Some("tour_2"));
        let why = app.campaign_save("ux").unwrap_err().to_string();
        assert!(why.contains("Winter tour") && why.contains("tour_2"), "{why}");
        assert!(saved_text(&app, "campaigns/tour/campaign.toml").contains("Winter tour"), "Winter tour is kept");
        assert_eq!(app.campaign_save_as("ux", SaveAs::Copy).unwrap(), "campaigns/tour_2/campaign.toml");
        assert_eq!(app.game_setup.campaign.info.key, "tour_2");
        assert!(saved_text(&app, "campaigns/tour/campaign.toml").contains("Winter tour"));
        // Its own file saves over itself without asking.
        campaign(&mut app, CampaignEdit::Info(json!({"name": "Summer tour 2"})));
        assert!(app.campaign_destination("ux").taken.is_none());
        app.campaign_save("ux").unwrap();
        // Replace, chosen, overwrites the one it names.
        campaign(&mut app, CampaignEdit::Info(json!({"key": "tour"})));
        assert_eq!(app.campaign_save_as("ux", SaveAs::Replace).unwrap(), "campaigns/tour/campaign.toml");
        assert!(saved_text(&app, "campaigns/tour/campaign.toml").contains("Summer tour 2"));

        let set = |app: &mut crate::App, edit: SkullsEdit| app.run_game_setup(SetupAction::Skulls(edit));
        set(&mut app, SkullsEdit::Name("Winter Storm".into()));
        set(&mut app, SkullsEdit::Switch { index: 11, on: true });
        let first = app.skulls_save("ux").unwrap();
        set(&mut app, SkullsEdit::New);
        set(&mut app, SkullsEdit::Name("Winter-Storm".into()));
        set(&mut app, SkullsEdit::Switch { index: 16, on: true });
        let dest = app.skulls_destination("ux");
        assert_eq!(dest.path, first, "the two names give one file");
        assert_eq!(dest.taken.as_deref(), Some("Winter Storm"));
        let why = app.skulls_save("ux").unwrap_err().to_string();
        assert!(why.contains("Winter Storm"), "{why}");
        let copy = app.skulls_save_as("ux", SaveAs::Copy).unwrap();
        assert_ne!(copy, first);
        assert_eq!(app.game_setup.skulls.set.name, "Winter-Storm 2");
        app.skulls_open("ux", &first).unwrap();
        assert_eq!(app.game_setup.skulls.set.on, ["iron"], "Winter Storm is kept");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Blind review #18: a renamed campaign with no mission, then New: the
    /// question knows Save cannot work and says why, and Save there keeps
    /// the campaign and the question without trying; with a mission it
    /// saves.
    #[test]
    fn new_campaign_prompt_knows_save_needs_a_mission() {
        let (mut app, dir) = with_package("prompt");
        package_doc::edit_target(&app.data_root(), Some("ux"), false).unwrap();
        app.packages_changed();
        campaign(&mut app, CampaignEdit::Info(json!({"key": "empty", "name": "My campaignTest"})));
        campaign(&mut app, CampaignEdit::New);
        assert_eq!(app.game_setup.campaign.pending, Some(Replace::New));
        let why = app.setup_save_refusal(Saved::Campaign).expect("Save cannot work");
        assert!(why.contains("mission"), "{why}");
        app.run_game_setup(SetupAction::ResolveCampaign(Resolve::Save));
        assert_eq!(app.game_setup.campaign.pending, Some(Replace::New), "still asking");
        assert_eq!(app.game_setup.campaign.info.name, "My campaignTest", "the draft is kept");
        app.run_game_setup(SetupAction::ResolveCampaign(Resolve::Cancel));
        add(&mut app, "01a_tutorial");
        assert_eq!(app.setup_save_refusal(Saved::Campaign), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Blind review, pass 4: with no package chosen, the unsaved-changes
    /// prompt's Save asks which as every Save does, keeps the question,
    /// and saves then replaces once a package is picked; the written count
    /// moves only after the write.
    #[test]
    fn a_prompt_save_with_no_package_asks_which_then_saves() {
        let (mut app, dir) = with_package("prompt-target");
        app.run_game_setup(SetupAction::Skulls(SkullsEdit::Name("Floaty".into())));
        app.run_game_setup(SetupAction::Skulls(SkullsEdit::New));
        assert_eq!(app.game_setup.skulls.pending, Some(Replace::New));
        assert_eq!(app.setup_save_refusal(Saved::Skulls), None, "no package is no refusal");
        app.run_game_setup(SetupAction::ResolveSkulls(Resolve::Save));
        assert!(app.edits.picker.is_some(), "the picker asks which package");
        assert_eq!(app.game_setup.skulls.pending, Some(Replace::New), "the question waits");
        assert_eq!(app.game_setup.written, 0);
        app.dispatch(crate::app::Action::ChooseEditTarget(crate::app::EditChoice::Existing("ux".into())));
        assert_eq!(app.game_setup.written, 1, "saved once the package is picked");
        assert!(app.game_setup.skulls.pending.is_none(), "then replaced");
        assert!(saved_text(&app, "skulls/floaty.skulls.toml").contains("Floaty"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review #4: with Coast set to Legendary, clicking the campaign that
    /// is open keeps the draft; New waits on Save, Discard or Cancel, and
    /// Cancel keeps the draft and the selection.
    #[test]
    fn the_open_campaign_or_set_is_never_replaced_without_a_choice() {
        let (mut app, dir) = with_package("reselect");
        campaign(&mut app, CampaignEdit::Info(json!({"key": "summer", "name": "Summer tour"})));
        add(&mut app, "03a_oldmombasa");
        let path = app.campaign_save("ux").unwrap();
        campaign(&mut app, CampaignEdit::Set { index: 0, set: json!({"difficulty": "legendary"}) });
        campaign(&mut app, CampaignEdit::Select(Some(0)));
        assert!(app.game_setup.campaign.dirty());
        app.run_game_setup(SetupAction::OpenCampaign { package: "ux".into(), path: path.clone() });
        let e = &app.game_setup.campaign;
        assert!(e.dirty() && e.pending.is_none(), "the open campaign is not opened over itself");
        assert_eq!(e.missions[0].difficulty.as_deref(), Some("legendary"));
        campaign(&mut app, CampaignEdit::New);
        assert_eq!(app.game_setup.campaign.pending, Some(Replace::New));
        assert_eq!(app.game_setup.campaign.missions.len(), 1, "New waits");
        app.run_game_setup(SetupAction::ResolveCampaign(Resolve::Cancel));
        let e = &app.game_setup.campaign;
        assert!(e.pending.is_none() && e.dirty() && e.selected == Some(0));
        assert_eq!(e.missions[0].difficulty.as_deref(), Some("legendary"));
        campaign(&mut app, CampaignEdit::New);
        app.run_game_setup(SetupAction::ResolveCampaign(Resolve::Discard));
        assert!(app.game_setup.campaign.missions.is_empty() && !app.game_setup.campaign.dirty());
        // A changed skull set waits the same way before another opens.
        app.run_game_setup(SetupAction::Skulls(SkullsEdit::Switch { index: 11, on: true }));
        app.run_game_setup(SetupAction::OpenSkulls { package: "ux".into(), path: "skulls/other.skulls.toml".into() });
        assert!(app.game_setup.skulls.pending.is_some() && app.game_setup.skulls.dirty());
        app.run_game_setup(SetupAction::ResolveSkulls(Resolve::Cancel));
        assert_eq!(app.game_setup.skulls.set.on, ["iron"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review #11 and #12: Remove can be undone, the whole mission back in
    /// its place, by the page's Undo Remove and by Edit > Undo; an untouched
    /// campaign has nothing to save. Every edit of the campaign is a step
    /// of its own history (blind-5 ux #5), so Undo walks back to the
    /// untouched campaign and Redo forward again.
    #[test]
    fn a_removed_mission_comes_back_and_an_untouched_campaign_is_clean() {
        let mut app = crate::App::new();
        assert!(!app.game_setup.campaign.dirty(), "an untouched campaign is clean");
        app.open_page("campaigns").unwrap();
        assert!(!app.doc_dirty(crate::app::Doc::Campaigns));
        for map in ["01a_tutorial", "01b_spacestation", "03a_oldmombasa"] {
            add(&mut app, map);
        }
        campaign(&mut app, CampaignEdit::Set { index: 1, set: json!({"difficulty": "heroic", "skulls": ["iron"], "coop": 2}) });
        campaign(&mut app, CampaignEdit::Select(Some(1)));
        let before = app.game_setup.campaign.missions.clone();
        campaign(&mut app, CampaignEdit::Remove(1));
        assert_eq!(app.game_setup.campaign.missions.len(), 2);
        campaign(&mut app, CampaignEdit::UndoRemove);
        assert_eq!(app.game_setup.campaign.missions, before, "back in its place with its settings");
        assert_eq!(app.game_setup.campaign.selected, Some(1));
        campaign(&mut app, CampaignEdit::Remove(1));
        assert_eq!(app.front_page(), crate::app::shell::Page::Doc(crate::app::Doc::Campaigns));
        let campaigns = crate::app::edit_owner::EditOwner::Doc(crate::app::Doc::Campaigns);
        assert_eq!(app.edit_owner(true), Some(campaigns));
        assert_eq!(app.edit_menu_text(true), "Undo in My campaign");
        app.edit_run(true);
        assert_eq!(app.game_setup.campaign.missions, before, "Edit > Undo takes the Remove back");
        for _ in 0..6 {
            assert_eq!(app.edit_owner(true), Some(campaigns));
            app.edit_run(true);
        }
        assert_eq!(app.edit_owner(true), None, "the three Adds, the Set and a Remove pair went back");
        assert!(app.game_setup.campaign.missions.is_empty() && !app.game_setup.campaign.dirty());
        for _ in 0..7 {
            app.edit_run(false);
        }
        assert_eq!(app.edit_owner(false), None);
        assert_eq!(app.game_setup.campaign.missions.len(), 2, "Redo replays up to the last Remove");
    }

}
