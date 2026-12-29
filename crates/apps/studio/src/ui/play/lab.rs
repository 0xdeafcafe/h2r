//! Local games and **Pair over lab** in the Game link popup
//! (docs/apps/studio/game-view.md, "Pair over lab").

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::play::{LinkState, LinkView, pair::Request};
use crate::theme;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::dialog::{Dialog, Foot};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{self, Tip};
use crate::ui::kit::words;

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
    open: bool,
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
            open: false,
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

pub(super) fn can_pair(view: &LinkView) -> bool {
    !view.paired && !view.can_stop && !view.playtest_busy
        && matches!(view.state, LinkState::NoGame | LinkState::Found { .. } | LinkState::Lost { .. })
}

/// A game of this computer in a list: its level, and which process it is.
pub(super) fn named(game: &agent_proto::discover::Found) -> String {
    let identity = game.pid.map_or_else(
        || game.path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        |pid| format!("PID {pid}"),
    );
    format!("{} · {identity}", game.map().unwrap_or("No map yet"))
}

impl LabPair {
    /// Opens the dialog.
    pub(super) fn ask(&mut self) {
        self.open = true;
    }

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
    pub(super) fn game_pairing(&mut self, ui: &Ui, view: &LinkView) {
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
        if !can_pair(view) {
            return;
        }
        menu::rule(ui);
        menu::sub(ui, "pair-local", "Local games", "Find a game on this computer", None, || self.local_games(ui));
        if MenuRow::new("pair-lab", "Pair over lab…").icon(Icon::Device).does("Find a game on a lab host").show(ui) {
            self.lab.ask();
        }
    }

    pub(super) fn lab_dialog(&mut self, ui: &Ui, app: &mut App, view: &LinkView) {
        let lab = &mut self.lab;
        let mut open = lab.open;
        let mut chosen = None;
        Dialog::new("Pair over lab###lab-pair-dialog").show(ui, &mut open, |d| {
            d.body(|| {
                let host = Tip::new("Lab host", "The paired Mac the game runs on");
                d.input("Lab host", "lab-host", host, "Lab host", &mut lab.host, None);
                d.form("Target", |_| {
                    let selected = usize::from(lab.target == Target::Player);
                    let options = ["Run job", "Player"];
                    let tips = ["Pairs with a game a lab job started", "Pairs with the game someone is playing on that Mac"];
                    if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &options, &tips, "lab-target", selected) {
                        lab.target = if i == 0 { Target::Run } else { Target::Player };
                    }
                });
                match lab.target {
                    Target::Run => {
                        let tip = Tip::new("Job number", "A run job that is still running on the host");
                        d.input("Job number", "lab-job", tip, "Job number, such as 0001", &mut lab.job, None);
                    }
                    Target::Player => {
                        let tip = Tip::new("Process ID", "The player's game on the host. Leave empty when it runs just one");
                        d.input("Process ID", "lab-pid", tip, "Process ID (optional)", &mut lab.pid, None);
                        d.form("", |_| {
                            if crate::ui::kit::button::switch(ui, "Allow player controls", "lab-controls", lab.controls) {
                                lab.controls = !lab.controls;
                            }
                            tips::says(ui, "Off: read the player's game only. On: ick may also control it");
                        });
                    }
                }
            });
            let uri = lab.uri();
            let off = (!can_pair(view)).then_some("Another game session is in use").or(uri.as_ref().err().copied());
            let pair = Button::new("lab-pair", "Pair", "Connects to the game named above").tone(Tone::Primary).off(off);
            let cancel = Button::new("lab-pair-cancel", "Cancel", "Closes without connecting to a game");
            let answer = d.buttons(&[(Foot::Does, pair), (Foot::Leaves, cancel)]);
            if answer == Some(Foot::Does) {
                chosen = uri.ok();
            }
            answer.is_some()
        });
        lab.open = open;
        if !open {
            // A later player selection opts in separately.
            lab.controls = false;
        }
        if let Some(uri) = chosen {
            self.play.socket_text = uri;
            self.play.pair_socket_text(app);
        }
    }

    fn local_games(&mut self, ui: &Ui) {
        let finder = &mut self.play.finder;
        if MenuRow::new("local-rescan", "Rescan").icon(Icon::Refresh).stays().does("Looks for games running on this computer again").show(ui) {
            finder.look_again();
        }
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
            let text = named(game);
            let path = game.path.to_string_lossy();
            if MenuRow::new(&id, &text).icon(Icon::Play).does(&path).show(ui) {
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
