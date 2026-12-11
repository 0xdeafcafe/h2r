//! Game setup in Studio (docs/apps/studio/game-setup.md): the skull sets
//! and campaigns of the Game setup document (`Doc::GameSetup`), and the Firefight and Siege
//! tools of the Map home. Each saves as content of the edit target: a
//! skull set and a campaign as a `data` item, a Firefight or Siege setup as
//! the open map's map variant (`map-variant` item). The Game variants page
//! makes `.h2variant` files of the game's `game-variants` folder.
pub mod campaign;
pub mod firefight;
pub mod siege;
pub mod skulls;
pub mod variant_doc;
pub mod game_variants;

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
            SetupAction::OpenScript(name) => {
                if self.rules.dirty() {
                    Err("The open script has unsaved edits: save it first".to_owned())
                } else {
                    self.rules.open_starter(&name).map(|_| self.open_doc(super::Doc::Rules))
                }
            }
            SetupAction::LaunchVariant => self.variants_launch().map(|path| self.info(format!("started {}", path.display()))),
            SetupAction::OpenSkulls { package, path } => self.skulls_open(&package, &path).map_err(|e| e.to_string()),
            SetupAction::OpenCampaign { package, path } => {
                self.campaign_open(&package, &path).map_err(|e| e.to_string())
            }
            SetupAction::Save(what) => self.save_setup(what),
            SetupAction::PlayMission(n) => self.campaign_play(n).map(|_| ()),
            SetupAction::PlanSiege => self.siege_plan(&forge_doc::siege_layout::Recipe::default()),
        };
        if let Err(why) = done {
            self.error(why);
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
