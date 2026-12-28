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
        let selected = if let Some(name) = level {
            let game = game.ok_or("Give the game for this level.")?;
            let result = self.play_check.level(game, name)?;
            if view == View::Campaign && result.level.kind != Some(Kind::Campaign) {
                return Err("Choose a campaign level.".into());
            }
            if let Some(id) = check && !result.checks.iter().any(|row| row.id == id) {
                return Err(format!("{name} has no saved check named {id}."));
            }
            Some(result)
        } else if check.is_some() {
            return Err("Give the game and level for this check.".into());
        } else {
            None
        };
        if view == View::Fault && level.is_none() {
            return Err("Choose a level to show its checks.".into());
        }
        let was = &self.play_check.page;
        let kind = selected.as_ref().and_then(|row| row.level.kind).or(was.kind);
        let asked_check = check;
        let check = check.map(str::to_owned).or_else(|| {
            let report = selected.as_ref()?;
            let matches = |row: &&play_check::CheckResult| match view {
                View::Physics => row.requested_physics == Some(Game::Halo1) && !row.numbers.is_empty(),
                View::Campaign => row.id.starts_with("campaign.trigger."),
                View::Fault => row.status == Status::Failed,
                View::Levels => false,
            };
            report.checks.iter().filter(matches).find(|row| row.status == Status::Failed)
                .or_else(|| report.checks.iter().find(matches)).map(|row| row.id.clone())
        });
        let kept_level = level.map(str::to_owned).or_else(|| {
            (view == View::Levels && game == was.game).then(|| was.level.clone()).flatten()
        });
        self.play_check.page = PageState { view, game, kind, level: kept_level, check: check.clone() };
        let page = super::super::shell::LinkPage::LevelChecks;
        if self.front_page() != super::super::shell::Page::Link(page) {
            self.open_link_page(page);
        }
        if view != View::Levels && let Some((game, name)) = game.zip(level) {
            let at = if view == View::Campaign { asked_check } else { check.as_deref() };
            if self.play_check_source_is_here(game, name) {
                self.play_check_preview(game, name, at)?;
            }
        }
        Ok(())
    }
}

/// Frame the reported trigger centres from above, even when the route has
/// only one observed point. This does not imply the player took a straight
/// line between them.
pub(super) fn route_camera(points: &[[f32; 3]]) -> Option<scenario_edit::geometry::Camera> {
    use scenario_edit::geometry::{Camera, Ortho};
    let mut lo = *points.first()?;
    let mut hi = lo;
    for point in points.iter().skip(1) {
        for axis in 0..3 {
            lo[axis] = lo[axis].min(point[axis]);
            hi[axis] = hi[axis].max(point[axis]);
        }
    }
    let extent = (hi[0] - lo[0]).max(hi[1] - lo[1]);
    let span = (extent * 1.65 + 30.0).max(64.0);
    Some(Camera {
        target: std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5),
        yaw: std::f32::consts::FRAC_PI_2,
        pitch: 1.56,
        distance: span + hi[2] - lo[2],
        ortho: Some(Ortho { span, near: 0.05, far: span * 3.0 + hi[2] - lo[2] }),
        ..Camera::default()
    })
}
