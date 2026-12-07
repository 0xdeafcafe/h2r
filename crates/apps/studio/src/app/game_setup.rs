//! Game setup in Studio (docs/apps/studio/game-setup.md): the skull sets
//! and campaigns of the Game setup document (`Doc::GameSetup`), and the Firefight and Siege
//! tools of the Map home. Each saves as content of the edit target: a
//! skull set and a campaign as a `data` item, a Firefight or Siege setup as
//! the open map's map variant (`map-variant` item).
pub mod campaign;
pub mod firefight;
pub mod siege;
pub mod skulls;
pub mod variant_doc;

/// Game setup's pages, one document (`Doc::GameSetup`) on the Engine
/// bench: the skull sets and the campaigns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SetupPage {
    #[default]
    Skulls,
    Campaigns,
}

impl SetupPage {
    pub const ALL: [Self; 2] = [Self::Skulls, Self::Campaigns];

    pub fn label(self) -> &'static str {
        match self {
            Self::Skulls => "Skulls",
            Self::Campaigns => "Campaigns",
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
}
