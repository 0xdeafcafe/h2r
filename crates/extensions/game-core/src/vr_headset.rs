//! The Quest app knocking while a headset is plugged in
//! (docs/extensions/game/vr-head-look.md, "Switching from `h2 play`"). A
//! thread polls `adb devices` every two seconds (the PATH's `adb`, else
//! platform-tools where Android Studio, `ANDROID_HOME` or Homebrew put it:
//! [`adb_path`]). Plugging a headset in shows nothing. While a headset is
//! in state `device` and VR is off, the thread keeps a small listener on
//! [`KNOCK_PORT`] behind `adb reverse` for that serial ([`Knock`]); the
//! Quest app's controller press is an HTTP POST to it, and that knock is
//! what the `vr.on_headset` setting decides on ([`decide`]): Ask opens the
//! "Switch to VR?" dialog, Always switches with no question, Never does
//! nothing. With no `adb` found (asked each poll) a Mac still lists Meta
//! headsets in the USB registry ([`parse_ioreg`]) for `vr.headset`, but no
//! knock can arrive, so nothing is asked; elsewhere the thread logs where
//! it looked, once, and ends.
//!
//! The dialog is the lab takeover's kind (`crate::lab_takeover`): a Large
//! dialog of ours over whatever is open, menus or gameplay, holding the
//! campaign pause latch while it is up as the pause menu does. Its four
//! rows are [`Choice::ALL`]. The switch itself is the VR crate's
//! ([`set_vr`]): the headset service and stereo eyes as `vr.stream.start`
//! opens them, the `adb reverse` routes and the Quest app started on the
//! headset. A headset switched to is not asked about again this run; a
//! detach leaves VR running.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use agent::Access;
use agent_proto::vr_headset::{
    self as proto, Action, AnswerParams, Choice, Device, DialogState, KnockParams,
};
use agent_proto::{RpcError, code};
use guest_layout::entry::{Cx, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use hooks::{BuildError, Builder, Feature, Flow, Manifest, SnapshotPolicy};
use runtime::guest::Permissions;
use serde_json::{Value, json};
use settings::{Store, Value as SettingValue};

use crate::lab_takeover::CampaignPause;
use crate::layout_glue::ReadGm;
use crate::list_class::{Button, ListClass, ListLayout, Panel, PanelText, Rows, TextBlock};
use crate::setting_defs::{
    VR_ON_HEADSET, VR_ON_HEADSET_ALWAYS, VR_ON_HEADSET_ASK, VR_ON_HEADSET_NEVER,
};
use crate::ui::{Chosen, LABEL_SLOT};
use crate::ui_kit::dialog::{self, DialogBase, DialogGeometry, DialogSpec};
use crate::ui_kit::input::{Glyph, HeldLatch, Input, PadHeld, Prompt};
use crate::ui_kit::page::ListPage;
use crate::ui_kit::screen::{SLOT_LEN, SlotTexts};
use crate::ui_kit::spec::{ListPlace, Press, RowSpec, ScreenSpec};
use crate::ui_kit::view::Opener;
use crate::{level_boot, ui_kit, ui_watch};

pub const GUEST_CALLS: &[u32] = &[points::UI_UPDATE.base];

pub const SCREEN: &str = "vr.headset";
const CLASS: &str = "vr-headset-dialog";
const IDS: ui_kit::ids::Family = ui_kit::ids::family("vr headset");
const TITLE: &str = "VR HEADSET";
const BODY: &str = "Headset detected. Switch to VR?";
/// The body when no adb is installed: the switch cannot start the Quest app.
const BODY_NO_ADB: &str = "Headset detected. Switch to VR? Then open h2 in the headset.";
const TITLE_ID: u32 = 0;
const BODY_ID: u32 = 1;
const FOOTER_ID: u32 = 2;
/// Row `n`'s label is id `FIRST_ROW_ID + n`.
const FIRST_ROW_ID: u32 = 3;

/// How often `adb devices` is asked.
const POLL: Duration = Duration::from_secs(2);

/// The rows, in [`Choice::ALL`]'s order. Skin 0's label is 190 wide
/// (`ui_kit::text_fit::ROW`): "Always switch automatically" (225) would
/// not fit, so the row says "Always switch".
const LABELS: [&str; 4] = [
    "Switch to VR",
    "Always switch",
    "Not now",
    "Don't ask again",
];

// The list is on skin 0 as the lab's (`lab_takeover`, "The dialog's list"):
// a row's cap is 34 high from 1 below its anchor, rows 22 apart. The body
// is one line, its ink ending 19 under `dialog::BODY_TOP` (72) at 53. At
// -10 row 0's cap tops out at 23, 30 under the body, and row 3's ends at
// -77, above the footer's -83.
const ANCHOR: i16 = -10;

/// `vr.on_headset`'s three values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnHeadset {
    Ask,
    Always,
    Never,
}

impl OnHeadset {
    pub fn of(store: &Store) -> OnHeadset {
        match store.get(VR_ON_HEADSET.key) {
            Some(SettingValue::Int(VR_ON_HEADSET_ALWAYS)) => OnHeadset::Always,
            Some(SettingValue::Int(VR_ON_HEADSET_NEVER)) => OnHeadset::Never,
            _ => OnHeadset::Ask,
        }
    }

    fn value(self) -> i64 {
        match self {
            OnHeadset::Ask => VR_ON_HEADSET_ASK,
            OnHeadset::Always => VR_ON_HEADSET_ALWAYS,
            OnHeadset::Never => VR_ON_HEADSET_NEVER,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            OnHeadset::Ask => "ask",
            OnHeadset::Always => "always",
            OnHeadset::Never => "never",
        }
    }
}

/// The host port the Quest app's knock comes to (the app's own 8772 is
/// routed to it with `adb reverse`); next to the pose server's 8771.
pub const KNOCK_PORT: u16 = 8772;

/// What the run knows when the app knocks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Run {
    /// The headset service is open already (`h2 vr`, `vr.stream.start`, a
    /// switch before).
    pub vr_on: bool,
    /// This headset was switched to this run.
    pub switched: bool,
    /// A question is queued or on screen.
    pub asking: bool,
}

/// What a knock does: nothing when the setting is Never, VR is on
/// already, this headset was switched to, or a question is up; else the
/// setting's action.
pub fn decide(on: OnHeadset, run: Run) -> Action {
    if on == OnHeadset::Never || run.vr_on || run.switched || run.asking {
        return Action::Ignore;
    }
    match on {
        OnHeadset::Always => Action::Switch,
        _ => Action::Ask,
    }
}

/// What an answer does: the setting it saves, if any, and whether VR
/// switches on now. B (no answer) does what "Not now" does.
pub fn answer_effect(choice: Option<Choice>) -> (Option<OnHeadset>, bool) {
    match choice {
        Some(Choice::Switch) => (None, true),
        Some(Choice::Always) => (Some(OnHeadset::Always), true),
        Some(Choice::Never) => (Some(OnHeadset::Never), false),
        Some(Choice::NotNow) | None => (None, false),
    }
}

/// `adb devices`' lines: serial and state, after the `List of devices`
/// header (adb's own start-up lines come first).
pub fn parse_devices(text: &str) -> Vec<Device> {
    text.lines()
        .skip_while(|l| !l.starts_with("List of devices"))
        .skip(1)
        .filter_map(|l| {
            let mut parts = l.split_whitespace();
            let serial = parts.next()?;
            let state = parts.next()?;
            Some(Device {
                serial: serial.into(),
                state: state.into(),
                adb: true,
            })
        })
        .collect()
}

/// The headsets ready in `now` (state `device`) that were not ready in
/// `before`: plugged in, authorised or woken since.
pub fn attaches(before: &[Device], now: &[Device]) -> Vec<String> {
    let ready = |d: &&Device| d.state == "device";
    now.iter()
        .filter(ready)
        .filter(|d| !before.iter().filter(ready).any(|b| b.serial == d.serial))
        .map(|d| d.serial.clone())
        .collect()
}

/// Meta's (Oculus) USB vendor id, as `ioreg` prints it: 0x2833.
const META_VENDOR: u64 = 10291;

/// The Meta headsets of `ioreg -p IOUSB -l -w0`: each device block holds
/// `"idVendor" = 10291`. Serial from `"USB Serial Number"`, else
/// `"kUSBSerialNumberString"`, else `usb-<locationID>`. All in state
/// `device`, with `adb` false.
pub fn parse_ioreg(text: &str) -> Vec<Device> {
    fn value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
        // A property line hangs under the tree's `|` bars.
        let line = line.trim_start_matches(|c: char| c == '|' || c.is_whitespace());
        let rest = line.strip_prefix(key)?.trim_start().strip_prefix('=')?;
        Some(rest.trim())
    }
    fn number(line: &str, key: &str) -> Option<u64> {
        value(line, key)?.parse().ok()
    }
    fn string(line: &str, key: &str) -> Option<String> {
        let s = value(line, key)?.strip_prefix('"')?.strip_suffix('"')?;
        (!s.is_empty()).then(|| s.to_owned())
    }
    // One block per `+-o` line; its properties follow until the next.
    let mut blocks: Vec<Vec<&str>> = Vec::new();
    for line in text.lines() {
        if line.contains("+-o ") {
            blocks.push(Vec::new());
        } else if let Some(b) = blocks.last_mut() {
            b.push(line);
        }
    }
    blocks
        .iter()
        .filter(|b| b.iter().any(|l| number(l, "\"idVendor\"") == Some(META_VENDOR)))
        .map(|b| {
            let find = |key: &str| b.iter().find_map(|l| string(l, key));
            let serial = find("\"USB Serial Number\"")
                .or_else(|| find("\"kUSBSerialNumberString\""))
                .or_else(|| {
                    b.iter()
                        .find_map(|l| number(l, "\"locationID\""))
                        .map(|id| format!("usb-{id}"))
                })
                .unwrap_or_else(|| "usb".into());
            Device {
                serial,
                state: "device".into(),
                adb: false,
            }
        })
        .collect()
}

/// Meta headsets on USB through macOS's registry.
#[cfg(target_os = "macos")]
fn usb_headsets() -> Vec<Device> {
    Command::new("/usr/sbin/ioreg")
        .args(["-p", "IOUSB", "-l", "-w0"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| parse_ioreg(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}

#[cfg(not(target_os = "macos"))]
fn usb_headsets() -> Vec<Device> {
    Vec::new()
}

/// Whether headsets are looked for without adb (the USB registry).
const USB_FALLBACK: bool = cfg!(target_os = "macos");

/// The dialog's body for a headset adb saw or not.
pub fn body(adb: bool) -> &'static str {
    if adb { BODY } else { BODY_NO_ADB }
}

/// The VR crate's side: whether the headset service is open, and the
/// switch for a headset's serial (its outcome as one line, or why not);
/// the flag is whether adb saw the headset.
#[derive(Clone, Copy)]
pub struct Vr {
    pub on: fn() -> bool,
    pub switch: fn(&str, bool) -> Result<String, String>,
}

static VR: OnceLock<Vr> = OnceLock::new();

/// Called by the VR crate when its head look is installed.
pub fn set_vr(vr: Vr) {
    let _ = VR.set(vr);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    Queued,
    Opening,
    Open(u32),
    Closing(u32),
    Gone,
}

struct Question {
    serial: String,
    adb: bool,
    screen: Screen,
    answered: bool,
    answer: Option<Choice>,
    pause: Option<CampaignPause>,
}

impl Question {
    fn asking(&self) -> bool {
        !self.answered || !matches!(self.screen, Screen::Queued | Screen::Gone)
    }
}

#[derive(Default)]
struct State {
    watching: bool,
    devices: Vec<Device>,
    switched: BTreeSet<String>,
    question: Option<Question>,
    last_switch: Option<String>,
    /// The knock listener is up.
    listening: bool,
}

/// Where the pads' held state comes from: the guest's reads
/// (`ui_kit::input::pads`), or a test's own.
type Pads = Arc<dyn Fn() -> PadHeld + Send + Sync>;

struct Offer {
    store: Arc<Store>,
    texts: SlotTexts,
    state: Mutex<State>,
    /// Only a fresh press answers: a jump's A, a B or a d-pad held as the
    /// dialog opens over gameplay is dropped until released and pressed
    /// again.
    latch: HeldLatch,
    pads: Pads,
}

impl Offer {
    fn new(store: Arc<Store>) -> Self {
        let texts = SlotTexts::new(IDS);
        texts.set(TITLE_ID, TITLE);
        texts.set(BODY_ID, BODY);
        texts.set(FOOTER_ID, &ui_kit::input::legend(&prompts()));
        for (row, label) in LABELS.iter().enumerate() {
            texts.set(FIRST_ROW_ID + row as u32, label);
        }
        Offer {
            store,
            texts,
            state: Mutex::default(),
            latch: HeldLatch::default(),
            pads: Arc::new(ui_kit::input::pads),
        }
    }

    /// The class's event hook: an input held from before the opening is
    /// taken and dropped, so neither the list nor B sees it.
    fn fresh(&self, kind: u32, button: u32) -> Button {
        match Input::from_event(kind, button) {
            Some(input) if !self.latch.admits(input, &(self.pads)()) => Button::Handled,
            _ => Button::Pass,
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A knock for a headset ready on adb: the setting's action, taken.
    #[cfg(test)]
    fn knock(self: &Arc<Self>, serial: &str) -> Action {
        self.knock_via(serial, true)
    }

    /// The setting's action for a knock from the app on the headset
    /// `serial` (`adb`: adb saw it; false only from the agent's knock with
    /// no adb installed).
    fn knock_via(self: &Arc<Self>, serial: &str, adb: bool) -> Action {
        let on = OnHeadset::of(&self.store);
        let vr_on = VR.get().is_some_and(|vr| (vr.on)());
        let mut state = self.state();
        let run = Run {
            vr_on,
            switched: state.switched.contains(serial),
            asking: state.question.as_ref().is_some_and(Question::asking),
        };
        let action = decide(on, run);
        match action {
            Action::Ask => {
                logging::info!(target: "vr_headset", "headset {serial} knocked: asking");
                self.texts.set(BODY_ID, body(adb));
                state.question = Some(Question {
                    serial: serial.into(),
                    adb,
                    screen: Screen::Queued,
                    answered: false,
                    answer: None,
                    pause: None,
                });
            }
            Action::Switch => {
                drop(state);
                logging::info!(target: "vr_headset", "headset {serial} knocked: switching (vr.on_headset always)");
                self.switch(serial.into(), adb);
            }
            Action::Ignore => {}
        }
        action
    }

    /// The pending question answered (a row's press, B, or the agent's
    /// `vr.headset.answer`). False when no question waits.
    fn answer(self: &Arc<Self>, choice: Option<Choice>) -> bool {
        let (serial, adb) = {
            let mut state = self.state();
            let Some(q) = state.question.as_mut().filter(|q| !q.answered) else {
                return false;
            };
            q.answered = true;
            q.answer = choice;
            (q.serial.clone(), q.adb)
        };
        let (set, switch) = answer_effect(choice);
        if let Some(on) = set
            && let Err(e) = self
                .store
                .set(VR_ON_HEADSET.key, SettingValue::Int(on.value()))
        {
            logging::info!(target: "vr_headset", "saving vr.on_headset: {e}");
        }
        logging::info!(target: "vr_headset", "headset {serial}: {choice:?}");
        if switch {
            self.switch(serial, adb);
        }
        true
    }

    /// Switches to VR for `serial` off the game's thread (adb takes its
    /// time), and records the outcome.
    fn switch(self: &Arc<Self>, serial: String, adb: bool) {
        let offer = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("vr-headset-switch".into())
            .spawn(move || {
                let result = match VR.get() {
                    Some(vr) => (vr.switch)(&serial, adb),
                    None => Err("this game has no VR (head look is off)".into()),
                };
                let line = match &result {
                    Ok(done) => format!("switched to VR on {serial}: {done}"),
                    Err(why) => format!("no switch to VR on {serial}: {why}"),
                };
                logging::info!(target: "vr_headset", "{line}");
                let mut state = offer.state();
                if result.is_ok() {
                    state.switched.insert(serial);
                }
                state.last_switch = Some(line);
            });
        if spawned.is_err() {
            logging::info!(target: "vr_headset", "no thread for the switch to VR");
        }
    }

    /// The dialog's screen `screen` freed: B answers as "Not now". The
    /// pause it held, to release.
    fn close(self: &Arc<Self>, screen: u32) -> Option<CampaignPause> {
        let pending = {
            let mut state = self.state();
            let q = state.question.as_mut().filter(
                |q| matches!(q.screen, Screen::Open(at) | Screen::Closing(at) if at == screen),
            )?;
            q.screen = Screen::Gone;
            let pause = q.pause.take();
            (!q.answered, pause)
        };
        if pending.0 {
            self.answer(None);
        }
        pending.1
    }

    fn reply(&self) -> proto::Reply {
        let state = self.state();
        let dialog = state
            .question
            .as_ref()
            .map_or_else(proto::Dialog::default, |q| proto::Dialog {
                state: match q.screen {
                    Screen::Queued if !q.answered => DialogState::Queued,
                    Screen::Opening | Screen::Open(_) | Screen::Closing(_) => DialogState::Open,
                    _ => DialogState::None,
                },
                serial: Some(q.serial.clone()),
                answer: q.answer,
            });
        proto::Reply {
            watching: state.watching,
            devices: state.devices.clone(),
            setting: OnHeadset::of(&self.store).name().into(),
            dialog,
            switched: state.switched.iter().cloned().collect(),
            last_switch: state.last_switch.clone(),
            listening: state.listening,
        }
    }

    fn class(self: &Arc<Self>) -> ListClass {
        let closed = Arc::clone(self);
        let latched = Arc::clone(self);
        let g = DialogGeometry::fallback();
        let rows = Arc::new(OfferRows(Arc::clone(self)));
        ListClass::with_rows(CLASS, SCREEN, rows)
            .dialog(DialogBase::Large)
            .layout(layout())
            .panel(Panel {
                art: Vec::new(),
                texts: vec![PanelText {
                    block: TextBlock {
                        rect: [
                            dialog::BODY_TOP,
                            dialog::LEFT,
                            dialog::STATUS.top + 8,
                            dialog::RIGHT,
                        ],
                        font: g.body_font,
                        colour: g.body_colour,
                        animation: 0,
                    },
                    right: false,
                    bias: 0,
                }],
            })
            .footer(IDS.id(FOOTER_ID))
            .action(Arc::new(|cx, screen| {
                Box::pin(async move { ui_kit::dialog_tag::close(&cx, screen).await })
            }))
            .action_buttons(&[])
            .buttons(Arc::new(move |kind, button| latched.fresh(kind, button)))
            .on_free(Arc::new(move |cx, screen| {
                if let Some(pause) = closed.close(screen) {
                    cx.write(|m| pause.release(m));
                }
                Box::pin(async { Ok(()) })
            }))
    }

    fn spec(&self) -> ScreenSpec {
        let mut spec = ScreenSpec::new(SCREEN, TITLE);
        spec.list = ListPlace::from(Some(layout()));
        spec.rows = LABELS
            .iter()
            .enumerate()
            .map(|(row, label)| {
                RowSpec::action(label)
                    .press(Press::Act)
                    .ids(&[IDS.id(FIRST_ROW_ID + row as u32)])
            })
            .collect();
        spec.ids = vec![IDS.id(TITLE_ID), IDS.id(BODY_ID), IDS.id(FOOTER_ID)];
        spec.prompts = prompts().into();
        spec.footer = true;
        spec.inputs = vec![Input::Up, Input::Down, Input::A, Input::B];
        spec.dialog = Some(DialogSpec {
            rows: spec.rows.clone(),
            ..DialogSpec::new(BODY, Opener::MAIN_MENU)
        });
        spec
    }

    fn page(self: &Arc<Self>) -> ListPage {
        let offer = Arc::clone(self);
        ListPage::new(self.class(), move || offer.spec())
    }

    /// A press on row `row`: its answer, when the question is on screen.
    fn press(self: &Arc<Self>, row: i16) -> Chosen {
        let Some(&choice) = usize::try_from(row).ok().and_then(|r| Choice::ALL.get(r)) else {
            return Chosen::Nothing;
        };
        let open = self
            .state()
            .question
            .as_ref()
            .is_some_and(|q| matches!(q.screen, Screen::Open(_)));
        if open {
            self.answer(Some(choice));
        }
        Chosen::Act
    }
}

fn prompts() -> [Prompt; 2] {
    [
        Prompt::new(&[Glyph::A], "Select"),
        Prompt::new(&[Glyph::B], "Back"),
    ]
}

fn layout() -> ListLayout {
    let mut l = ui_kit::dialog_tag::base_layout(DialogBase::Large, LABELS.len());
    l.anchor[1] = ANCHOR;
    l
}

struct OfferRows(Arc<Offer>);

impl Rows for OfferRows {
    fn title(&self) -> u32 {
        IDS.id(TITLE_ID)
    }

    fn count(&self) -> usize {
        LABELS.len()
    }

    fn texts(&self, row: i16) -> Vec<(u32, u32)> {
        if (0..LABELS.len() as i16).contains(&row) {
            vec![(LABEL_SLOT, IDS.id(FIRST_ROW_ID + row as u32))]
        } else {
            Vec::new()
        }
    }

    fn panel_text(&self, index: usize) -> Option<u32> {
        (index == 0).then(|| IDS.id(BODY_ID))
    }

    fn write_texts(&self, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
        self.0.texts.write(m)
    }

    fn press(&self, row: i16) -> Chosen {
        self.0.press(row)
    }
}

/// Where `adb` is looked for, in order: each `PATH` directory, then
/// `platform-tools` under `ANDROID_HOME`, `ANDROID_SDK_ROOT` and Android
/// Studio's `~/Library/Android/sdk`, then Homebrew's and `/usr/local`'s
/// `bin`. A game started from Finder, the Dock or a LaunchAgent has no
/// shell `PATH` (no `/opt/homebrew/bin`), so the PATH alone misses it.
pub fn adb_candidates(path: Option<OsString>, android_home: Option<OsString>, sdk_root: Option<OsString>, home: Option<OsString>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = path.map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    for sdk in [android_home, sdk_root].into_iter().flatten().map(PathBuf::from) {
        dirs.push(sdk.join("platform-tools"));
    }
    if let Some(home) = home {
        dirs.push(Path::new(&home).join("Library/Android/sdk/platform-tools"));
    }
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    dirs.into_iter().filter(|d| !d.as_os_str().is_empty()).map(|d| d.join("adb")).collect()
}

/// The first [`adb_candidates`] file of this process's environment.
pub fn adb_path() -> Option<PathBuf> {
    let var = std::env::var_os;
    adb_candidates(var("PATH"), var("ANDROID_HOME"), var("ANDROID_SDK_ROOT"), var("HOME")).into_iter().find(|p| p.is_file())
}

/// `adb` as [`adb_path`] finds it; with none, plain `adb` (it fails to
/// spawn with `NotFound`).
pub fn adb_command() -> Command {
    Command::new(adb_path().unwrap_or_else(|| PathBuf::from("adb")))
}

/// The headset a knock is for: the first one adb sees ready. The app's
/// route is the same port on every headset, so a knock names no serial.
pub fn knock_target(devices: &[Device]) -> Option<String> {
    devices
        .iter()
        .find(|d| d.adb && d.state == "device")
        .map(|d| d.serial.clone())
}

/// Whether `request` (the start of an HTTP request) is the app's knock.
pub fn is_knock(request: &str) -> bool {
    request.starts_with("POST /knock")
}

/// Takes knocks from `listener` until `stop`: one short request each, `204`
/// back, `on_knock` called. A connection that sends something else, or
/// nothing in half a second, is dropped.
pub fn serve_knocks(listener: TcpListener, stop: &AtomicBool, on_knock: impl Fn()) {
    if listener.set_nonblocking(true).is_err() {
        return;
    }
    while !stop.load(Ordering::SeqCst) {
        let Ok((stream, _)) = listener.accept() else {
            std::thread::park_timeout(Duration::from_millis(100));
            continue;
        };
        if take_knock(stream) {
            on_knock();
        }
    }
}

fn take_knock(mut stream: TcpStream) -> bool {
    let timeout = Some(Duration::from_millis(500));
    if stream.set_nonblocking(false).is_err()
        || stream.set_read_timeout(timeout).is_err()
        || stream.set_write_timeout(timeout).is_err()
    {
        return false;
    }
    let mut buf = [0u8; 256];
    let n = stream.read(&mut buf).unwrap_or(0);
    let knock = is_knock(&String::from_utf8_lossy(&buf[..n]));
    let status = if knock { "204 No Content" } else { "400 Bad Request" };
    let _ = stream.write_all(
        format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").as_bytes(),
    );
    knock
}

/// The knock listener, up while a headset is attached and VR is off.
/// Dropping it closes the port.
struct KnockListener {
    stop: Arc<AtomicBool>,
}

impl Drop for KnockListener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl KnockListener {
    fn start(port: u16, offer: Arc<Offer>) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("vr-headset-knock".into())
            .spawn(move || {
                serve_knocks(listener, &flag, || {
                    let serial = knock_target(&offer.state().devices);
                    match serial {
                        Some(serial) => {
                            offer.knock_via(&serial, true);
                        }
                        None => {
                            logging::info!(target: "vr_headset", "a knock with no headset ready on adb")
                        }
                    }
                })
            })?;
        Ok(KnockListener { stop })
    }
}

/// The watcher's knock path: the listener and the serials routed to it.
#[derive(Default)]
struct Knock {
    listener: Option<KnockListener>,
    routed: BTreeSet<String>,
    failed: BTreeSet<String>,
    bind_failed: bool,
}

impl Knock {
    /// Brings the listener and its `adb reverse` routes to what `ready`
    /// (serials adb sees in state `device`) and `vr_on` call for: up while
    /// a headset is ready and VR is off, else down.
    fn sync(&mut self, offer: &Arc<Offer>, ready: &[String], vr_on: bool) {
        if vr_on || ready.is_empty() {
            self.listener = None;
            self.routed.clear();
            self.failed.clear();
            offer.state().listening = false;
            return;
        }
        if self.listener.is_none() {
            match KnockListener::start(KNOCK_PORT, Arc::clone(offer)) {
                Ok(l) => {
                    self.listener = Some(l);
                    self.bind_failed = false;
                    logging::info!(target: "vr_headset", "listening for the Quest app's knock on 127.0.0.1:{KNOCK_PORT}");
                }
                Err(e) => {
                    if !self.bind_failed {
                        logging::info!(target: "vr_headset", "no knock listener on {KNOCK_PORT}: {e}");
                    }
                    self.bind_failed = true;
                }
            }
        }
        self.routed.retain(|s| ready.contains(s));
        if self.listener.is_some() {
            for serial in ready {
                if self.routed.contains(serial) {
                    continue;
                }
                let port = format!("tcp:{KNOCK_PORT}");
                let ok = adb_command()
                    .args(["-s", serial, "reverse", &port, &port])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success());
                if ok {
                    self.routed.insert(serial.clone());
                    logging::info!(target: "vr_headset", "headset {serial} attached: waiting for a controller press in the Quest app");
                } else if self.failed.insert(serial.clone()) {
                    logging::info!(target: "vr_headset", "adb reverse {port} failed on {serial}: its knock cannot arrive");
                }
            }
        }
        offer.state().listening = self.listener.is_some();
    }
}

/// Polls `adb devices` for the life of the process and keeps the knock
/// listener up for the offer. No adb found ([`adb_path`]) logs once and
/// ends it.
fn watch(offer: Arc<Offer>) {
    offer.state().watching = true;
    let watcher = Arc::clone(&offer);
    let spawned = std::thread::Builder::new()
        .name("vr-headset-watch".into())
        .spawn(move || {
            let mut said = false;
            let mut knock = Knock::default();
            loop {
                // Checked each poll: installing adb mid-run switches over.
                let adb = adb_path().is_some();
                let now = if adb {
                    let out = adb_command()
                        .arg("devices")
                        .stdin(Stdio::null())
                        .stderr(Stdio::null())
                        .output();
                    match out {
                        Ok(out) if out.status.success() => {
                            parse_devices(&String::from_utf8_lossy(&out.stdout))
                        }
                        // A stuck or restarting adb server: try again later.
                        _ => {
                            std::thread::park_timeout(POLL);
                            continue;
                        }
                    }
                } else if USB_FALLBACK {
                    if !said {
                        said = true;
                        logging::info!(target: "vr_headset", "no adb found: a headset on USB is listed, but with no adb the Quest app's knock has no route, so nothing is asked");
                    }
                    usb_headsets()
                } else {
                    logging::info!(target: "vr_headset", "no adb on the PATH, in ANDROID_HOME, ~/Library/Android/sdk/platform-tools, /opt/homebrew/bin or /usr/local/bin: a plugged-in headset is not noticed (brew install android-platform-tools)");
                    watcher.state().watching = false;
                    return;
                };
                watcher.state().devices = now.clone();
                let ready: Vec<String> = if adb {
                    now.iter()
                        .filter(|d| d.adb && d.state == "device")
                        .map(|d| d.serial.clone())
                        .collect()
                } else {
                    Vec::new()
                };
                let vr_on = VR.get().is_some_and(|vr| (vr.on)());
                knock.sync(&watcher, &ready, vr_on);
                std::thread::park_timeout(POLL);
            }
        });
    if spawned.is_err() {
        offer.state().watching = false;
        logging::info!(target: "vr_headset", "no thread to watch for a headset");
    }
}

fn parse<T: serde::de::DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params).map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))
}

fn add_methods(agent: &agent::Agent, offer: &Arc<Offer>) {
    let o = Arc::clone(offer);
    agent.add_method(proto::STATUS, Access::Read, move |_| Ok(json!(o.reply())));
    let o = Arc::clone(offer);
    agent.add_method(proto::ANSWER, Access::Act, move |params| {
        let AnswerParams { choice } = parse(params)?;
        if !o.answer(Some(choice)) {
            return Err(RpcError::new(code::GONE, "no headset question is waiting"));
        }
        Ok(json!(o.reply()))
    });
    let o = Arc::clone(offer);
    agent.add_method(proto::KNOCK, Access::Act, move |params| {
        let KnockParams { serial } = parse(params)?;
        if serial.trim().is_empty() {
            return Err(RpcError::new(code::INVALID_PARAMS, "expected a serial"));
        }
        Ok(json!(o.knock_via(serial.trim(), adb_path().is_some())))
    });
}

/// Plans the dialog's hooks and adds `vr.headset`, `vr.headset.answer` and
/// `vr.headset.knock`; with `watch` (a windowed player game, not a
/// replay) also starts the adb watcher and its knock listener. `settings` holds `vr.on_headset`;
/// without a store the default (Ask) stands for the run.
pub fn install(
    registry: &mut hooks::Registry,
    agent: &agent::Agent,
    settings: Option<Arc<Store>>,
    watch_adb: bool,
) -> anyhow::Result<()> {
    let store = settings.unwrap_or_else(|| Arc::new(Store::defaults(&[&VR_ON_HEADSET])));
    let offer = Arc::new(Offer::new(store));
    if registry.add(&offer.class())? && registry.add(&Driver(Arc::clone(&offer)))? {
        add_methods(agent, &offer);
        if watch_adb {
            watch(offer);
        }
    }
    Ok(())
}

/// The dialog as the screen audit draws it.
pub fn sample_page() -> ListPage {
    let offer = Arc::new(Offer::new(Arc::new(Store::defaults(&[&VR_ON_HEADSET]))));
    offer.page()
}

enum UiStep {
    Open,
    Close(u32),
}

struct Driver(Arc<Offer>);

impl Feature for Driver {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            "vr-headset",
            "Offer to switch to VR when the Quest app knocks",
        )
        .doc("docs/extensions/game/vr-head-look.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.calls_guest_slice(crate::ui_kit::lifecycle::GUEST_CALLS);
        b.calls_guest_slice(crate::ui_kit::dialog_tag::GUEST_CALLS);
        b.calls_guest_slice(GUEST_CALLS);
        self.0.texts.base.store(
            b.guest_alloc(IDS.len * SLOT_LEN, Permissions::RW)?,
            Ordering::SeqCst,
        );
        let offer = Arc::clone(&self.0);
        b.locale().source(SCREEN, move |id| offer.texts.address(id));
        let (guard, restore) = (Arc::clone(&self.0), Arc::clone(&self.0));
        b.snapshot(SnapshotPolicy::section_forbid_while(
            move || {
                guard
                    .state()
                    .question
                    .as_ref()
                    .is_some_and(|q| !matches!(q.screen, Screen::Queued | Screen::Gone))
                    .then(|| "VR headset dialog is open".into())
            },
            Vec::new,
            move |_, _| {
                restore.texts.rewrite_all();
                Ok(())
            },
        ));

        let offer = Arc::clone(&self.0);
        b.raw()
            .before(
                &points::UI_UPDATE,
                "open or close the VR headset question",
                move |c| {
                    let mut state = offer.state();
                    let Some(q) = state.question.as_mut() else {
                        return Ok(Flow::Continue);
                    };
                    let step = match q.screen {
                        Screen::Queued if !q.answered => {
                            let mem = c.ctx.runtime().memory();
                            let mem = ReadGm(&*mem);
                            // Not before the menus or a level run, nor over a
                            // dialog still being pushed.
                            if level_boot::active_mode(&mem).is_none()
                                || (0..=ui_watch::SHARED).any(|slot| {
                                    ui_watch::stack(&mem, ui_kit::dialog_tag::DIALOG_WINDOW, slot)
                                        .is_some_and(|stack| stack.pending != 0)
                                })
                            {
                                return Ok(Flow::Continue);
                            }
                            q.screen = Screen::Opening;
                            UiStep::Open
                        }
                        // Answered through the agent while on screen.
                        Screen::Open(at) if q.answered => {
                            q.screen = Screen::Closing(at);
                            UiStep::Close(at)
                        }
                        _ => return Ok(Flow::Continue),
                    };
                    drop(state);
                    let offer = Arc::clone(&offer);
                    c.answer_async(move |cx| {
                        Box::pin(async move {
                            let elapsed = cx.arg(0)?;
                            step_ui(&cx, &offer, step).await;
                            let out = cx
                                .call(GuestCall::new(points::UI_UPDATE.base).args([elapsed]))
                                .await?;
                            Ok(Ret::new(out.eax, 4))
                        })
                    })
                },
            )
            // The Live join link, a Theater film page, Forge's screens and a
            // lab request go first; the question waits a frame.
            .after_feature("live-join-link")
            .after_feature("theater-link")
            .after_feature("forge-screens")
            .after_feature("lab-takeover")
            .after_feature(crate::pause_change_map::FEATURE)
            .after_feature(crate::variant_quick::page::ROW_FEATURE)
            .after_feature("theater-pause-driver")
            .optional();
        Ok(())
    }
}

async fn step_ui(cx: &Cx, offer: &Arc<Offer>, step: UiStep) {
    match step {
        UiStep::Open => {
            // What the pads hold as the dialog is asked for is held from
            // before it: dropped until pressed again.
            offer.latch.arm((offer.pads)());
            let result = crate::lab_takeover::open(cx, SCREEN).await;
            if let Err(e) = &result {
                logging::info!(target: "vr_headset", "opening the dialog: {e}");
            }
            let mut state = offer.state();
            if let Some(q) = state.question.as_mut() {
                match result.unwrap_or(0) {
                    0 => {
                        // No dialog in this interface: the question goes,
                        // and the next knock asks again.
                        q.screen = Screen::Gone;
                        q.answered = true;
                    }
                    screen => {
                        q.screen = Screen::Open(screen);
                        q.pause = cx.write(CampaignPause::acquire);
                    }
                }
            }
        }
        UiStep::Close(screen) => {
            if let Err(e) = ui_kit::dialog_tag::close(cx, screen).await {
                logging::info!(target: "vr_headset", "closing the dialog: {e}");
                if let Some(pause) = offer.close(screen) {
                    cx.write(|m| pause.release(m));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
