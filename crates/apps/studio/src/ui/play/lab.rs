//! Local games and **Pair over lab** in the Game link popup
//! (docs/apps/studio/game-view.md, "Pair over lab").

use crate::ui::kit::words;
use dear_imgui_rs::Ui;

use crate::app::App;
use crate::play::{LinkState, LinkView, pair::Request};
use crate::theme;
use crate::ui::kit::tips;

const DEFAULT_HOST: &str = "lab-mac";

/// What on the host is paired with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// A running `run` job, by its id.
    Run,
    /// The game the host's player has open.
    Player,
}

/// What the lab pairing fields hold.
pub(crate) struct LabPair {
    host: String,
    target: Target,
    job: String,
    /// Empty: the host's only player game.
    pid: String,
    /// The opt-in for controlling a player's game; read-only without it.
    controls: bool,
}

impl Default for LabPair {
    fn default() -> Self {
        Self {
            host: DEFAULT_HOST.into(),
            target: Target::Run,
            job: String::new(),
            pid: String::new(),
            controls: false,
        }
    }
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

impl LabPair {
    /// `lab://HOST/JOB`, `lab://HOST/player` or `lab://HOST/player/PID`,
    /// with `?act=1` for a player target whose controls are opted into.
    /// The error says which field to fill in.
    pub(crate) fn uri(&self) -> Result<String, &'static str> {
        let host = self.host.trim();
        if host.is_empty() {
            return Err("Type the lab host's name");
        }
        if host.starts_with('-')
            || host
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '/' | '?' | '#'))
        {
            return Err("The host is a name, with no spaces or slashes");
        }
        match self.target {
            Target::Run => {
                let job = self.job.trim();
                if !digits(job) {
                    return Err("Type the running job's number");
                }
                Ok(format!("lab://{host}/{job}"))
            }
            Target::Player => {
                let pid = self.pid.trim();
                let mut uri = format!("lab://{host}/player");
                if !pid.is_empty() {
                    if !digits(pid) || pid.parse::<u32>().ok().is_none_or(|p| p == 0) {
                        return Err("The process id is a number, or empty");
                    }
                    uri.push('/');
                    uri.push_str(pid);
                }
                if self.controls {
                    uri.push_str("?act=1");
                }
                Ok(uri)
            }
        }
    }
}

impl super::PlayUi {
    /// Only offer a new target when the session is free.
    pub(super) fn game_pairing(&mut self, ui: &Ui, app: &mut App, view: &LinkView) {
        const WIDTH: f32 = 200.0;
        if view.paired {
            crate::ui::kit::words::group_header(ui, if view.over_lab { "Paired over lab" } else { "Connected game" });
            if let Some(address) = self.play.endpoint() {
                words::wrapped(ui, address.to_string());
            }
            if self.play.lab_read_only() {
                words::coloured(ui, theme::DIM, "Player · read only");
            }
            if tips::told(ui, crate::ui::kit::button::Button::from_label("Disconnect game##lab-disconnect", crate::ui::kit::button::ButtonKind::Secondary).show(ui), "Lets go of the game on the other Mac. It keeps running") {
                self.play.request(Request::Unpair);
            }
            return;
        }
        if view.can_stop
            || view.playtest_busy
            || !matches!(view.state, LinkState::NoGame | LinkState::Found { .. } | LinkState::Lost { .. })
        {
            return;
        }
        self.local_games(ui);
        crate::ui::kit::words::group_header(ui, "Pair over lab");
        let lab = &mut self.lab;
        use crate::ui::kit::{field::TextField, tips::Tip};
        TextField::new("lab-host", Tip::new("Lab host", "The paired Mac the game runs on"), "Lab host", WIDTH)
            .show(ui, &mut lab.host);
        let selected = usize::from(lab.target == Target::Player);
        if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &["Run job", "Player"], &["Pairs with a game a lab job started", "Pairs with the game someone is playing on that Mac"], "lab-target", selected) {
            lab.target = if i == 0 { Target::Run } else { Target::Player };
        }
        match lab.target {
            Target::Run => {
                TextField::new("lab-job", Tip::new("Job number", "A run job that is still running on the host"), "Job number, such as 0001", WIDTH)
                    .show(ui, &mut lab.job);
            }
            Target::Player => {
                TextField::new("lab-pid", Tip::new("Process ID", "The player's game on the host. Leave empty when it runs just one"), "Process ID (optional)", WIDTH)
                    .show(ui, &mut lab.pid);
                if crate::ui::kit::button::switch(ui, "Allow player controls", "lab-controls", lab.controls) {
                    lab.controls = !lab.controls;
                }
                tips::says(ui,
                    "Off: read the player's game only. On: ick may also control it",
                );
            }
        }
        let uri = lab.uri();
        if tips::told(ui, crate::ui::kit::button::action_off(ui, "Pair", "lab-pair", uri.as_ref().err().copied()), "Connects to the game named above")
            && let Ok(uri) = uri
        {
            // A later player selection must opt in separately.
            lab.controls = false;
            self.play.socket_text = uri;
            self.play.pair_socket_text(app);
        }
    }

    fn local_games(&mut self, ui: &Ui) {
        use crate::ui::kit::bar::{self, End};
        use crate::ui::kit::button::{Button, Tone};
        use crate::ui::kit::tokens::size;

        let finder = &mut self.play.finder;
        let rescan = Button::new("local-rescan", "Rescan", "Looks for games running on this Mac again").tone(Tone::Ghost);
        crate::ui::kit::words::section_gap(ui);
        bar::ends(ui, ui.content_region_avail()[0], rescan.natural(ui), |end| match end {
            End::Left => {
                let _medium = crate::ui::kit::words::push_medium(ui);
                bar::said(ui, "Local games");
            }
            End::Right => {
                if bar::centred(ui, size::button(), || rescan.show(ui)) {
                    finder.look_again();
                }
            }
        });
        let games = finder.running();
        if games.is_empty() {
            let note = if !finder.scanned {
                "Looking for games on this computer…"
            } else if finder.games.is_empty() {
                "Start h2 on this computer. The game will appear here."
            } else {
                "Waiting for a local game to respond. Loading can take a moment."
            };
            crate::ui::kit::words::note(ui, note, None);
            return;
        }
        crate::ui::kit::words::note(ui, "Connect in View mode. Edits stay in Ick.", None);
        for game in games {
            let id = format!("local-connect-{}", game.path.display());
            let map = game.map().unwrap_or("No map yet");
            let identity = game.pid.map_or_else(
                || game.path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                |pid| format!("PID {pid}"),
            );
            let text = format!("{map} · {identity}");
            let clicked = crate::ui::kit::bar::action_group(ui, |row| {
                let clicked = row.action_off("Connect", &id, None);
                tips::says(ui, game.path.display().to_string());
                row.item(ui.calc_text_size(&text)[0], |ui| words::body(ui, &text));
                clicked
            });
            if clicked {
                let endpoint = game.endpoint();
                self.play.request(Request::Pair(endpoint));
                ui.close_current_popup();
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_job_keeps_its_zeros_and_never_asks_for_controls() {
        let lab = LabPair {
            job: " 0001 ".into(),
            controls: true,
            ..Default::default()
        };
        assert_eq!(lab.uri().as_deref(), Ok("lab://lab-mac/0001"));
    }

    #[test]
    fn a_player_is_read_only_unless_controls_are_allowed() {
        let mut lab = LabPair {
            target: Target::Player,
            ..Default::default()
        };
        assert_eq!(lab.uri().as_deref(), Ok("lab://lab-mac/player"));
        lab.pid = "4321".into();
        assert_eq!(lab.uri().as_deref(), Ok("lab://lab-mac/player/4321"));
        lab.controls = true;
        assert_eq!(lab.uri().as_deref(), Ok("lab://lab-mac/player/4321?act=1"));
    }

    #[test]
    fn a_field_that_would_change_the_uri_is_refused() {
        assert!(LabPair::default().uri().is_err());
        let host = LabPair {
            host: "a/player".into(),
            job: "1".into(),
            ..Default::default()
        };
        assert!(host.uri().is_err());
        let pid = LabPair {
            target: Target::Player,
            pid: "1?act=1".into(),
            ..Default::default()
        };
        assert!(pid.uri().is_err());
    }
}
