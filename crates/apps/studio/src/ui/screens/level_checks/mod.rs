//! The level tester's report pages. See docs/apps/studio/level-checks.md.

use std::{collections::{BTreeMap, BTreeSet}, sync::Arc};

use dear_imgui_rs::Ui;
use play_check::{Game, LevelReport, Status};

use crate::app::map_pack::Picture;
use crate::app::play_check::{Entry, Spec, View};
use crate::app::shell::{LinkPage, Page};
use crate::ui::kit::{card::Shown, feedback, icon::Icon, report};
use crate::ui::kit::layout::Area;
use crate::ui::map_list::MapListUi;
use crate::ui::shell::{Cx, Screen};
use crate::viewport::Gpu;
use crate::App;

mod levels;

#[derive(Default)]
pub(super) struct LevelChecks {
    picked: BTreeSet<String>,
    search: String,
    filter: levels::Filter,
    pictures: MapListUi,
    art: BTreeMap<String, Option<Arc<Picture>>>,
}

enum Ask {
    Run(Spec),
    Stop,
    Show(View, Game, Option<String>, Option<String>),
}

impl Ask {
    fn perform(self, app: &mut App) -> Result<(), String> {
        match self {
            Self::Run(spec) => app.play_check_start(spec),
            Self::Stop => app.play_check.stop(),
            Self::Show(view, game, level, check) => app.show_play_checks(view, Some(game), level.as_deref(), check.as_deref()),
        }
    }
}

impl Screen for LevelChecks {
    fn id(&self) -> &'static str { "level-checks" }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::LevelChecks)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        cx.app.poll_play_check_catalogue();
        let (nav, body) = report::split(cx.ui, cx.room);
        let ask = match cx.app.play_check.page.view {
            View::Levels => self.levels(cx, nav, body),
            view => self.saved(cx, nav, body, view),
        };
        if let Some(Err(why)) = ask.map(|ask| ask.perform(cx.app)) {
            cx.app.error(why);
        }
    }
}

impl LevelChecks {
    fn saved(&mut self, cx: &mut Cx<'_, '_>, nav: Area, body: Area, _view: View) -> Option<Ask> {
        let game = cx.app.play_check.page.game.unwrap_or(Game::Halo1);
        let back = nav.draw(cx.ui, |_| back(cx.ui, game)).flatten();
        body.draw(cx.ui, |area| {
            feedback::empty(cx.ui, "checks-report", Icon::Level, "Level checks",
                "Choose a level to see the last run.", None, area.size());
        });
        back
    }

    fn picture(&mut self, app: &App, gpu: &mut Gpu<'_>, entry: &Entry) -> Option<Shown> {
        let level = &entry.level;
        let key = format!("check-level/{}", level.load_name);
        let picture = match level.game {
            Game::Halo2 => app.halo2_card(&level.name)?.picture.as_ref()?,
            _ => self.art.entry(key.clone()).or_insert_with(|| app.play_check_level_picture(level)).as_ref()?,
        };
        self.pictures.picture(gpu, &key, picture).map(|id| (id, [picture.width, picture.height]))
    }
}

fn back(ui: &Ui, game: Game) -> Option<Ask> {
    use crate::ui::kit::button::Button;
    Button::new("checks-levels", "Level checks", "Returns to the list of levels")
        .show(ui).then_some(Ask::Show(View::Levels, game, None, None))
}

fn game_name(game: Game) -> &'static str {
    match game {
        Game::Halo1 => "Halo",
        Game::Halo2 => "Halo 2",
        Game::Halo3 => "Halo 3",
    }
}

fn status(status: Status) -> (feedback::Level, &'static str) {
    match status {
        Status::Passed => (feedback::Level::Done, "Passed"),
        Status::Failed => (feedback::Level::Error, "Failed"),
        Status::NotRun => (feedback::Level::Info, "Not checked yet"),
    }
}

fn first_fault(report: &LevelReport) -> Option<&play_check::CheckResult> {
    report.checks.iter().find(|row| row.status == Status::Failed)
}
