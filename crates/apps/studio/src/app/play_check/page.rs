//! Navigation and selection shared by the Level checks page and socket.

use play_check::{Game, Kind, Status};
use serde::Serialize;

use super::{App, PlayCheck};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum View {
    #[default]
    Levels,
    Fault,
    Physics,
    Campaign,
}

impl View {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text {
            "levels" => Some(Self::Levels),
            "fault" => Some(Self::Fault),
            "physics" => Some(Self::Physics),
            "campaign" => Some(Self::Campaign),
            _ => None,
        }
    }
}

#[derive(Default, Serialize)]
pub(crate) struct PageState {
    pub view: View,
    pub game: Option<Game>,
    pub kind: Option<Kind>,
    pub level: Option<String>,
    pub check: Option<String>,
}

impl PlayCheck {
    pub(crate) fn has_fault(&self, game: Game, level: &str, check: &str) -> Result<(), String> {
        self.level(game, level)?.checks.iter().find(|row| row.id == check && row.status == Status::Failed)
            .map(|_| ()).ok_or_else(|| format!("{level} has no failed check named {check}."))
    }
}

impl App {
    pub(crate) fn show_play_checks(
        &mut self,
        view: View,
        game: Option<Game>,
        level: Option<&str>,
        check: Option<&str>,
    ) -> Result<(), String> {
        self.poll_play_check_report();
        if let Some(name) = level {
            let game = game.ok_or("Give the game for this level.")?;
            let result = self.play_check.level(game, name)?;
            if view == View::Campaign && result.level.kind != Some(Kind::Campaign) {
                return Err("Choose a campaign level.".into());
            }
            if let Some(id) = check && !result.checks.iter().any(|row| row.id == id) {
                return Err(format!("{name} has no saved check named {id}."));
            }
        } else if check.is_some() {
            return Err("Give the game and level for this check.".into());
        }
        if view == View::Fault && level.is_none() {
            return Err("Choose a level to show its checks.".into());
        }
        let was = &self.play_check.page;
        let level = level.map(str::to_owned).or_else(|| {
            (view == View::Levels && game == was.game).then(|| was.level.clone()).flatten()
        });
        let kind = level.as_deref().zip(game).and_then(|(name, game)| self.play_check.level(game, name).ok()?.level.kind)
            .or(self.play_check.page.kind);
        self.play_check.page = PageState { view, game, kind, level, check: check.map(str::to_owned) };
        let page = super::super::shell::LinkPage::LevelChecks;
        if self.front_page() != super::super::shell::Page::Link(page) {
            self.open_link_page(page);
        }
        Ok(())
    }
}
