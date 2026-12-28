//! The World while the renderer's own process draws the level
//! (docs/apps/studio/level-view.md, "Who draws"): its picture, edited in as
//! the game's is, over one line that says where the game is when that
//! matters: Play waiting for it, or why it is not there and the way back.

use std::time::Instant;

use dear_imgui_rs::{Key, Ui};

use super::{PlayUi, recovery, toasts};
use crate::app::App;
use crate::play::need::{self, Need};
use crate::play::recovery::{Phase, Recovery, Step};
use crate::play::{LinkState, LinkView};
use crate::theme;
use crate::ui::kit::tips;
use crate::viewport::{Gpu, ViewportView};

/// The progress bar's size beside its line.
const BAR: [f32; 2] = [96.0, 4.0];

/// What the line's button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    /// The recovery screen's own way on.
    Recover(recovery::Offer),
    /// Open the level the running game is on.
    OpenGameMap,
    /// Drop what waits for the game.
    Cancel,
}

impl Way {
    fn button(self) -> (&'static str, &'static str) {
        match self {
            Self::Recover(offer) => (offer.label, offer.id),
            Self::OpenGameMap => ("Open in ick", "world-open-game-map"),
            Self::Cancel => ("Cancel", "world-play-cancel"),
        }
    }

    /// What the button does, its tooltip.
    fn does(self) -> &'static str {
        match self {
            Self::Recover(offer) => offer.act.does(),
            Self::OpenGameMap => "Opens the map the game is on, in place of this one",
            Self::Cancel => "Drops what waits for the game, which goes on starting",
        }
    }
}

/// The line under the renderer's picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Line {
    pub text: String,
    pub warn: bool,
    /// How far the game's start is, while something waits for it.
    pub share: Option<f32>,
    pub way: Option<Way>,
    /// **Details** opens the recovery screen over the picture.
    pub details: bool,
}

/// What the line says, or nothing: a game starting quietly behind the
/// picture is not the editor's concern.
pub(super) fn line(app: &App, link: &LinkView, loading: bool) -> Option<Line> {
    let recovery = &app.pairing.recovery;
    let waits = app.pairing.play_due.is_some();
    // What it starts for (`play::need`).
    let need = need::waiting(app).unwrap_or(Need::Play).reason();
    match recovery {
        Recovery::Building(b) => (waits || b.asked).then(|| Line {
            text: format!("{need}: {}", lower(&b.line())),
            share: Some(0.0),
            way: waits.then_some(Way::Cancel),
            ..Line::default()
        }),
        Recovery::Starting(s) => {
            let cancel = waits.then_some(Way::Cancel);
            if !waits && s.reload.is_none() && app.pairing.play_state != crate::play::warm::PlayState::Booting {
                return None;
            }
            let mut text = format!("{need}: {}", s.step.label().to_lowercase());
            if let Some(load) = s.load.as_deref().filter(|_| s.step == Step::Load) {
                text = format!("{text} \u{b7} {load}");
            }
            let text = format!("{text} \u{b7} {} s", s.elapsed.as_secs());
            Some(Line { text, share: Some(share(s.step)), way: cancel, ..Line::default() })
        }
        Recovery::None => {
            if let LinkState::OtherMap { game, .. } = &link.state
                && !loading
            {
                return Some(Line {
                    text: format!("The game is on {game}: edits stay here"),
                    way: Some(Way::OpenGameMap),
                    ..Line::default()
                });
            }
            waits.then(|| Line {
                text: need.into(),
                share: Some(0.0),
                way: Some(Way::Cancel),
                ..Line::default()
            })
        }
        // The new link answers: the game comes back on its own.
        Recovery::Waiting { load, .. } => Some(Line {
            text: match load {
                Some(load) => format!("The game is busy \u{b7} {load}"),
                None => "The game is busy".into(),
            },
            ..Line::default()
        }),
        _ => {
            let phase = app.pairing.phase;
            let text = match recovery {
                Recovery::Stopped => "The game is stopped".into(),
                _ => recovery.reason().unwrap_or_else(|| phase.label().to_owned()),
            };
            Some(Line {
                text: one_line(&text),
                warn: phase != Phase::Stopped,
                share: None,
                way: recovery::primary(recovery, phase).map(Way::Recover),
                details: true,
            })
        }
    }
}

/// The steps done of a start's.
fn share(step: Step) -> f32 {
    let done = Step::ALL.iter().position(|s| *s == step).unwrap_or(0);
    done as f32 / Step::ALL.len() as f32
}

/// `text` as it goes on in a sentence.
fn lower(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default()
}

fn one_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().trim().to_owned()
}

impl PlayUi {
    /// Takes the newest frame of the renderer's picture while the World
    /// waits for the game's, and answers whether it is what the World
    /// shows.
    pub(in crate::ui) fn take_level_picture(&mut self, app: &mut App, engine_picture: bool) -> bool {
        if !self.level_game || engine_picture || app.game_window.popped() || app.session.map_name().is_none() {
            return false;
        }
        let world = app.session.world_rev();
        let now = Instant::now();
        let Some(picture) = app.pairing.level_view.place(now) else { return false };
        picture.poll(now);
        app.pairing.level_view.shows(world)
    }

    /// The renderer's picture of the level with the World's tools on it,
    /// and the line under it.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui) fn level_drawn(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        viewport: &mut ViewportView,
        hint: &mut Option<String>,
        cancel: bool,
        actions: &mut Vec<crate::app::Action>,
    ) {
        let link = self.play.displayed_link(app);
        let line = line(app, &link, self.play.game_load().is_some());
        let [x, y] = ui.cursor_screen_pos();
        let Some([w, h]) = self.level_view.draw_level(ui, app, gpu, viewport, &self.play, cancel, actions) else {
            viewport.hide_surface();
            let ([w, h], _) = crate::ui::game_view::pane(ui);
            ui.dummy([w, h]);
            self.overlay(ui, app, Some([x, y, w, h]));
            return;
        };
        self.walk_key(ui, app, ui.is_window_hovered());
        if viewport.hovered() || viewport.looking() {
            *hint = Some(viewport.tool_hint().unwrap_or_else(|| super::WORLD_HINT.into()));
        } else if let Some(armed) = viewport.tool_hint()
            && ui.is_window_hovered()
        {
            *hint = Some(armed);
        }
        if !line.as_ref().is_some_and(|l| l.details) {
            self.level_details = false;
        }
        if let Some(line) = &line {
            use crate::ui::kit::anchored::{Anchor, Host, anchored_window};
            use crate::ui::kit::tokens::space;
            use dear_imgui_rs::WindowFlags;
            let rect = [x, y, w, h];
            if line.way.is_none() && !line.details && line.share.is_none() {
                recovery::busy(ui, rect, &line.text);
            } else {
                let flags = WindowFlags::NO_DECORATION | WindowFlags::NO_FOCUS_ON_APPEARING | WindowFlags::ALWAYS_AUTO_RESIZE;
                let width = (w - 2.0 * space::edge()).max(1.0);
                anchored_window(ui, "##world-game-progress", Host::rect(rect), Anchor::Top, [0.0, space::edge()], flags)
                    .size_constraints([1.0, 1.0], [width, h])
                    .build(|| self.level_line(ui, app, &link, line, width - 2.0 * space::edge()));
            }
        }
        if self.level_details {
            if ui.is_key_pressed(Key::Escape) && !ui.io().want_text_input() {
                self.level_details = false;
            } else {
                self.recovery_card(ui, app, &link, [x, y, w, h]);
            }
        }
        toasts::draw(ui, &self.play, [x, y, w, h]);
    }

    fn level_line(&mut self, ui: &Ui, app: &mut App, link: &LinkView, line: &Line, width: f32) {
        let gap = ui.clone_style().item_spacing()[0];
        let button = line.way.map(Way::button);
        let kind = crate::ui::kit::button::ButtonKind::Secondary;
        let action_width = button.map_or(0.0, |(label, _)| crate::ui::kit::bar::action_width(ui, label, kind));
        let detail_width = crate::ui::kit::bar::action_width(ui, "Details", crate::ui::kit::button::ButtonKind::Ghost);
        let kept = action_width + if button.is_some() { gap } else { 0.0 }
            + if line.details { detail_width + gap } else { 0.0 }
            + line.share.map_or(0.0, |_| BAR[0] + gap);
        let text = crate::ui::kit::words::fit(ui, &line.text, (width - kept).max(1.0));
        crate::ui::kit::bar::action_group(ui, |row| {
            row.item(ui.calc_text_size(&text)[0], |ui| {
                if button.is_some() || line.details {
                    ui.align_text_to_frame_padding();
                }
                crate::ui::kit::words::readout(ui, &text, line.warn.then_some(theme::WARN));
                if text != line.text {
                    tips::says(ui, &line.text);
                }
            });
            if let Some(share) = line.share {
                row.item(BAR[0], |ui| {
                    use crate::ui::kit::layout::{Area, Stick};
                    let height = if button.is_some() { ui.frame_height() } else { ui.text_line_height() };
                    let area = Area::here(ui, [BAR[0], height]);
                    area.draw(ui, |area| {
                        let (a, b) = area.stick(Stick::Centre, BAR).corners();
                        crate::ui::kit::feedback::progress_at(ui, a, b, Some(share));
                    });
                });
            }
            if let (Some(way), Some((label, id))) = (line.way, button) {
                let off = match way {
                    Way::Recover(offer) => self.recover_off(app, link, offer.act),
                    Way::OpenGameMap | Way::Cancel => None,
                };
                if tips::told(ui, row.action_off(label, id, off), way.does()) {
                    match way {
                        Way::Recover(offer) => self.recover(app, offer.act),
                        Way::OpenGameMap => self.play.open_game_map(app),
                        Way::Cancel => app.pairing.play_due = None,
                    }
                }
            }
            if line.details {
                if row.ghost("Details", "world-game-details") {
                    self.level_details = !self.level_details;
                }
                tips::says(ui, "Why the game is not there, its log and the other ways on");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::Play;
    use crate::play::pair::Request;
    use crate::play::recovery::Starting;
    use std::time::Duration;

    fn link(app: &App) -> LinkView {
        (*Play::default().displayed_link(app)).clone()
    }

    fn starting(step: Step) -> Recovery {
        Recovery::Starting(Starting {
            level: "ascension".into(),
            step,
            elapsed: Duration::from_secs(7),
            slow: None,
            load: Some("62%".into()),
            reload: None,
            after: None,
        })
    }

    /// A start behind the picture is quiet until something waits for it,
    /// and says what.
    #[test]
    fn the_line_says_what_the_game_starts_for_and_nothing_of_a_quiet_start() {
        let mut app = App::new();
        let link = link(&app);
        assert_eq!(line(&app, &link, false), None);
        app.pairing.recovery = starting(Step::Load);
        assert_eq!(line(&app, &link, false), None);
        app.pairing.play_due = Some((1, Request::Play));
        let shown = line(&app, &link, false).unwrap();
        assert_eq!(shown.text, "Starting the game to play this level: load the level \u{b7} 62% \u{b7} 7 s");
        assert_eq!((shown.share, shown.way, shown.warn), (Some(0.5), Some(Way::Cancel), false));
        app.pairing.play_due = Some((1, Request::Need(Need::Script)));
        assert!(line(&app, &link, false).unwrap().text.starts_with("Starting the game to ask its scripts: "));
    }

    #[test]
    fn a_game_that_ended_says_why_and_offers_its_restart() {
        let mut app = App::new();
        app.pairing.recovery = Recovery::Failed { why: "h2 ended with code 3\nmore".into() };
        app.pairing.phase = Phase::Exited;
        let shown = line(&app, &link(&app), false).unwrap();
        assert_eq!(shown.text, "h2 ended with code 3");
        assert!(shown.warn && shown.details);
        assert_eq!(shown.way.map(Way::button), Some(("Restart game", "render-retry")));
    }

    #[test]
    fn a_game_on_another_level_leaves_the_edits_here() {
        let app = App::new();
        let link = LinkView {
            state: LinkState::OtherMap { game: "lockout".into(), open: "ascension".into() },
            ..link(&app)
        };
        let shown = line(&app, &link, false).unwrap();
        assert_eq!(shown.text, "The game is on lockout: edits stay here");
        assert_eq!(shown.way, Some(Way::OpenGameMap));
        assert_eq!(line(&app, &link, true), None, "it is loading the open level");
    }
}
