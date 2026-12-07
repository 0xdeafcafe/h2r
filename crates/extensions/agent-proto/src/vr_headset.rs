//! `vr.headset`, `vr.headset.answer` and `vr.headset.knock`: the Quest app
//! knocking while a headset is plugged in, the `vr.on_headset` setting and the
//! "Switch to VR?" dialog (docs/extensions/game/vr-head-look.md,
//! "Switching from `h2 play`"; docs/extensions/agent/agent-api-input.md).

use serde::{Deserialize, Serialize};

/// What the game saw on adb, the setting and the dialog ([`Reply`]).
pub const STATUS: &str = "vr.headset";
/// Answer the open dialog as a press of its row would ([`AnswerParams`]).
pub const ANSWER: &str = "vr.headset.answer";
/// Feed a knock (the Quest app's controller press) through the same
/// decision the app's own takes ([`KnockParams`]).
pub const KNOCK: &str = "vr.headset.knock";

/// One of the dialog's four rows, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    /// "Switch to VR": this once.
    Switch,
    /// "Always switch": sets `vr.on_headset` to Always, then switches.
    Always,
    /// "Not now": the next knock asks again.
    NotNow,
    /// "Don't ask again": sets `vr.on_headset` to Never.
    Never,
}

impl Choice {
    /// Row order.
    pub const ALL: [Choice; 4] = [
        Choice::Switch,
        Choice::Always,
        Choice::NotNow,
        Choice::Never,
    ];
}

/// One line of `adb devices`, or (no adb installed, macOS) one Meta device
/// of the USB registry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub serial: String,
    /// adb's state: `device`, `unauthorized`, `offline`, ...; `device` for a
    /// headset found in the USB registry.
    pub state: String,
    /// adb saw it. False for a headset found in the USB registry with no
    /// adb installed: its switch opens the service on the LAN and the
    /// player opens the Quest app.
    #[serde(default)]
    pub adb: bool,
}

/// Where the dialog is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DialogState {
    /// No question asked, or the last one is closed.
    #[default]
    None,
    /// Waiting for the menus to take it (a frame or two, or until a level
    /// or another dialog lets it open).
    Queued,
    /// On screen.
    Open,
}

/// The dialog: its state, the headset it asks about and the last answer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dialog {
    pub state: DialogState,
    /// The headset it asks (or last asked) about.
    pub serial: Option<String>,
    /// The last question's answer; `None` while it is pending or when it
    /// was closed with B (as "Not now").
    pub answer: Option<Choice>,
}

/// `vr.headset`'s reply.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    /// The watcher runs: a windowed player game with `adb` on the PATH.
    pub watching: bool,
    /// The devices of the last `adb devices`, whatever their state.
    pub devices: Vec<Device>,
    /// `vr.on_headset`: `ask`, `always` or `never`.
    pub setting: String,
    pub dialog: Dialog,
    /// Headsets switched to this run: their knocks no longer act.
    pub switched: Vec<String>,
    /// The last switch's outcome: what started, or why it failed.
    pub last_switch: Option<String>,
    /// The knock listener is up: a headset adb sees is attached and VR is
    /// off, so the Quest app's controller press reaches the game.
    #[serde(default)]
    pub listening: bool,
}

/// `vr.headset.answer {choice}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnswerParams {
    pub choice: Choice,
}

/// `vr.headset.knock {serial}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KnockParams {
    pub serial: String,
}

/// What a knock did (`vr.headset.knock`'s reply).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// The dialog is queued.
    Ask,
    /// VR is switched on with no question (`always`).
    Switch,
    /// Nothing: `never`, VR already on, this headset switched already, or
    /// a question already open.
    Ignore,
}
