//! Game setup in Studio (docs/apps/studio/game-setup.md): the skull sets
//! and campaigns of the Game setup document (`Doc::GameSetup`), and the Firefight and Siege
//! tools of the Map home. Each saves as content of the edit target: a
//! skull set and a campaign as a `data` item, a Firefight or Siege setup as
//! the open map's map variant (`map-variant` item). The Game variants page
//! makes `.h2variant` files of the game's `game-variants` folder.
//!
//! **Game content** (`GameSetup::hub`, [`game_content`]) is the one way in
//! to all of it: one searchable list of the game types and rules scripts,
//! the saved game variants, the map variants and the films. A game type
//! opens on the game type page ([`game_type`]: its Script, Variants and
//! Map setup lenses, each saving on its own). A mode the open level cannot
//! take stays listed with [`mode_blocker`]'s reason.
pub mod campaign;
pub mod game_content;
pub mod game_type;
pub mod firefight;
pub mod siege;
pub mod skulls;
pub mod variant_doc;
pub mod game_variants;

use super::level_tab::LevelTab;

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

/// Game setup's pages, one document (`Doc::GameSetup`) on the Engine
/// bench: the skull sets and the campaigns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SetupPage {
    #[default]
    Skulls,
    Campaigns,
    Variants,
}

impl SetupPage {
    pub const ALL: [Self; 3] = [Self::Skulls, Self::Campaigns, Self::Variants];

    /// The page's tab id after `game-setup:` (`shell.tabs`).
    pub fn slug(self) -> &'static str {
        match self {
            Self::Skulls => "skulls",
            Self::Campaigns => "campaigns",
            Self::Variants => "game-variants",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Skulls => "Skulls",
            Self::Campaigns => "Campaigns",
            Self::Variants => "Game variants",
        }
    }
}

/// The game setup's state in the App.
#[derive(Default)]
pub struct GameSetup {
    /// The page the document shows.
    pub page: SetupPage,
    /// The document's tab is open.
    pub opened: bool,
    pub skulls: skulls::SkullsPage,
    pub campaign: campaign::CampaignEditor,
    pub variants: game_variants::VariantsPage,
    pub firefight: firefight::FirefightTool,
    pub siege: siege::SiegeTool,
    /// The document shows Game content rather than its page.
    pub hub: bool,
    /// Game content's search, kind filter and selected row (its id).
    pub content_query: String,
    pub content_kind: Option<game_content::RowKind>,
    pub content_pick: Option<String>,
    /// Game content's rows, kept between frames, with whether the films
    /// had been scanned when they were read.
    pub rows: Option<(bool, Vec<game_content::Row>)>,
    /// The mode Game content points at: the one asked for that the open
    /// level cannot take.
    pub hub_focus: Option<MapMode>,
    /// The game type page's lens.
    pub game_type: game_type::GameTypePage,
    /// The open level's kind, by map name: read from its header once.
    level: Option<(Option<String>, OpenLevel)>,
}

/// An edit from the game setup's pages and tools: what the window's
/// controls send, which the agent API's methods make through the same
/// functions.
#[derive(Clone, Debug, PartialEq)]
pub enum SetupAction {
    Page(SetupPage),
    Skulls(skulls::SkullsEdit),
    Campaign(campaign::CampaignEdit),
    Firefight(firefight::FirefightEdit),
    Siege(siege::SiegeEdit),
    /// An edit of the Game variants page.
    Variants(game_variants::VariantsEdit),
    /// Give the open game variant to a playlist entry.
    UseVariant { playlist: usize, entry: usize },
    /// Save the open game variant and start it in Launch.
    LaunchVariant,
    /// Save the open game variant over a different variant saved under
    /// its file name: only when chosen (Save keeps that one and saves a
    /// copy).
    ReplaceVariant,
    /// Open the script a variant names in the Game types editor, by its
    /// starter label (`rules.open {starter}` opens the same script).
    OpenScript(String),
    /// Open a skull set or a campaign saved in a package.
    OpenSkulls { package: String, path: String },
    OpenCampaign { package: String, path: String },
    /// Save to the edit target, as the page's or tool's Save does.
    Save(Saved),
    /// Play the open campaign from mission n (`campaign.play`).
    PlayMission(usize),
    /// The Siege tool's Plan from map, with the layout recipe's defaults.
    PlanSiege,
    /// Show Game content in the Game setup document, or go back to its
    /// page (`shell.menu game-content` shows it).
    Hub(bool),
    /// Select a Game content row by its id.
    ContentPick(String),
    /// Show one kind of Game content row, or all.
    ContentKind(Option<game_content::RowKind>),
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

/// What a [`SetupAction::Save`] writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    Skulls,
    Campaign,
    Firefight,
    Siege,
    /// The open game variant, as a file of the `game-variants` folder.
    Variants,
}

impl super::App {
    /// [`super::Action::GameSetup`].
    pub(super) fn run_game_setup(&mut self, action: SetupAction) {
        let done = match action {
            SetupAction::Page(page) => {
                self.game_setup.page = page;
                self.game_setup.hub = false;
                self.game_setup.hub_focus = None;
                self.game_setup.opened = true;
                self.open_doc(super::Doc::GameSetup);
                Ok(())
            }
            SetupAction::Skulls(edit) => self.game_setup.skulls.apply(edit),
            SetupAction::Campaign(edit) => self.game_setup.campaign.apply(edit),
            SetupAction::Firefight(edit) => self.firefight_edit(edit),
            SetupAction::Siege(edit) => self.game_setup.siege.apply(edit),
            SetupAction::Variants(edit) => self.variants_apply(edit),
            SetupAction::UseVariant { playlist, entry } => self.variants_use(playlist, entry),
            // The script editor's one dirty check asks before a changed
            // script is replaced.
            SetupAction::OpenScript(name) => match super::rules_edit::find_starter(&name) {
                Some((label, _)) => self.game_type_open(&label, None, game_type::Lens::Script, false).map(|_| ()),
                None => Err(format!("no built-in or example script named {name}")),
            },
            SetupAction::ReplaceVariant => {
                self.game_setup.rows = None;
                self.variants_save_as(game_variants::SaveAs::Replace).map(|path| self.info(format!("saved {}", path.display())))
            }
            SetupAction::LaunchVariant => self.variants_launch().map(|path| self.info(format!("started {}", path.display()))),
            SetupAction::OpenSkulls { package, path } => self.skulls_open(&package, &path).map_err(|e| e.to_string()),
            SetupAction::OpenCampaign { package, path } => {
                self.campaign_open(&package, &path).map_err(|e| e.to_string())
            }
            SetupAction::Save(what) => {
                self.game_setup.rows = None;
                self.save_setup(what)
            }
            SetupAction::PlayMission(n) => self.campaign_play(n).map(|_| ()),
            SetupAction::PlanSiege => self.siege_plan(&forge_doc::siege_layout::Recipe::default()),
            SetupAction::Hub(open) => {
                self.game_setup.hub = open;
                if open {
                    self.game_setup.rows = None;
                    self.game_setup.opened = true;
                    self.open_doc(super::Doc::GameSetup);
                } else {
                    self.game_setup.hub_focus = None;
                }
                Ok(())
            }
            SetupAction::ContentPick(id) => {
                self.game_setup.content_pick = Some(id);
                Ok(())
            }
            SetupAction::ContentKind(kind) => {
                self.game_setup.content_kind = kind;
                Ok(())
            }
            SetupAction::ContentRefresh => {
                self.game_setup.rows = None;
                Ok(())
            }
            SetupAction::ContentOpen { id, act } => self.game_content_open(&id, act, false).map(|said| self.info(said)),
            SetupAction::Lens(lens) => {
                self.game_type_lens(lens);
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
        self.game_setup.content_kind = None;
        self.game_setup.content_pick = Some(game_content::mode_row(mode));
        self.game_setup.opened = true;
        self.open_doc(super::Doc::GameSetup);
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
        if what == Saved::Variants {
            let path = self.variants_save()?;
            self.info(format!("saved {}", path.display()));
            return Ok(());
        }
        let package = self.edit_target().ok_or_else(|| super::edit_target::NO_TARGET.to_owned())?;
        let path = match what {
            Saved::Skulls => self.skulls_save(&package),
            Saved::Campaign => self.campaign_save(&package),
            Saved::Firefight => self.firefight_save(&package),
            Saved::Siege => self.siege_save(&package),
            Saved::Variants => unreachable!("saved to the game-variants folder above"),
        }
        .map_err(|e| e.to_string())?;
        self.info(format!("saved {path} in {package}"));
        Ok(())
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
        assert_eq!(app.front_doc(), Some(crate::app::Doc::GameSetup), "Game content is a page, not a dialog");
        assert_eq!(app.game_setup.content_pick, Some(game_content::mode_row(MapMode::Siege)));
        let why = app.playtest_map_mode(MapMode::Firefight).unwrap_err();
        assert!(why.starts_with("Firefight: Needs a Halo 2 multiplayer map"), "{why}");
        app.run_game_setup(SetupAction::Hub(false));
        assert!(!app.game_setup.hub && app.game_setup.hub_focus.is_none());
    }
}
