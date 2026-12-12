//! **Pair over lab**: a game on a paired lab Mac, for the Game link popup
//! and the VR header's connection list
//! (docs/apps/studio/game-view.md, "Pair over lab").

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::theme;
use crate::ui::controls;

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
    /// The lab pairing fields and **Pair**, which only a click runs.
    pub(super) fn lab_pairing(&mut self, ui: &Ui, app: &mut App) {
        const WIDTH: f32 = 200.0;
        theme::group_header(ui, "Pair over lab");
        if self.play.is_paired() {
            if let Some(address) = self.play.endpoint() {
                ui.text_wrapped(address.to_string());
            }
            if self.play.lab_read_only() {
                ui.text_colored(theme::DIM, "Player · read only");
            }
            if ui.button("Disconnect game##lab-disconnect") {
                self.play.request(crate::play::pair::Request::Unpair);
            }
            return;
        }
        let lab = &mut self.lab;
        ui.set_next_item_width(WIDTH);
        ui.input_text("##lab-host", &mut lab.host)
            .hint("Lab host")
            .build();
        ui.set_item_tooltip("The paired Mac the game runs on");
        let selected = usize::from(lab.target == Target::Player);
        if let Some(i) = controls::segmented(ui, &["Run job", "Player"], "lab-target", selected) {
            lab.target = if i == 0 { Target::Run } else { Target::Player };
        }
        ui.set_next_item_width(WIDTH);
        match lab.target {
            Target::Run => {
                ui.input_text("##lab-job", &mut lab.job)
                    .hint("Job number, such as 0001")
                    .build();
                ui.set_item_tooltip("A run job that is still running on the host");
            }
            Target::Player => {
                ui.input_text("##lab-pid", &mut lab.pid)
                    .hint("Process id (optional)")
                    .build();
                ui.set_item_tooltip("The player's game on the host; empty when it runs just one");
                if controls::switch(ui, "Allow player controls", "lab-controls", lab.controls) {
                    lab.controls = !lab.controls;
                }
                ui.set_item_tooltip(
                    "Off: read the player's game only. On: Studio may also control it",
                );
            }
        }
        let uri = lab.uri();
        if controls::action_off(ui, "Pair", "lab-pair", uri.as_ref().err().copied())
            && let Ok(uri) = uri
        {
            // A later player selection must opt in separately.
            lab.controls = false;
            self.play.socket_text = uri;
            self.play.pair_socket_text(app);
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
