//! The VR editor's own calls: the game's Video settings, the headset stream,
//! the weapon and its grip, the key map and the headset recording
//! (docs/apps/studio/vr-editor.md).
//!
//! The editor adds no new way to reach the game. It sits on the pieces the
//! Game panel already has:
//!
//! * **Graphics**: `settings.list {screen: "video"}` and `settings.set`, the
//!   registry Settings > Video is made from. Each change is one call; the
//!   row comes back as the game holds it, with the `pending` flag of a
//!   setting that waits for a restart.
//! * **Headset**: `vr.capture` of both eyes, asked again after each answer
//!   at the rate chosen ([`Stream`]). Nothing is asked while the stream is
//!   off or the headset service is.
//! * **Body and weapon**: the mirror camera's orbit ([`super::vr_bench`]),
//!   `sim.give` and the grip inspector ([`super::grip`]).
//! * **Keys**: [`super::vr_keys`]. Listening polls `vr.hands` for the pad
//!   and takes the first input pressed; the map is kept in
//!   `content/vr/bindings.yaml` and sent as `vr.bindings.set` when the game
//!   offers that method.
//! * **Record**: `vr.record.save` writes the game's ring of headset samples
//!   to a file; the replay is the bench's (`vr.replay`).
use std::path::PathBuf;
use std::time::{Duration, Instant};

use agent_proto::RpcError;
use agent_proto_vr::{VrHandsReply, VrRecordStatus, VrRecordingInfo, method};
use serde_json::{Value, json};

use super::Play;
use super::link::Purpose;
use super::vr::VrOp;
use super::vr_bench::{BenchOp, Weapon};
use super::vr_keys::{self, KeyMap};
use crate::app::App;

/// The method that applies a key map to the running game. The game does not
/// offer it yet; the map is saved and the editor says so.
pub const BINDINGS_SET: &str = "vr.bindings.set";
const SETTINGS_LIST: &str = "settings.list";
const SETTINGS_SET: &str = "settings.set";
const PAUSE_MENU: &str = "editor.pause_menu";

/// The stream's rate in frames a second, and what a press of the
/// rate control starts at.
pub const STREAM_FPS: (f32, f32) = (1.0, 10.0);
const STREAM_DEFAULT_FPS: f32 = 4.0;
/// How often the pad is read while a slot listens.
const LISTEN_EVERY: Duration = Duration::from_millis(80);

/// What the editor is asked to do.
#[derive(Clone, Debug, PartialEq)]
pub enum EditorOp {
    /// Read the Video settings; with a key and a value, set one.
    Graphics(Option<(String, Value)>),
    Stream {
        on: Option<bool>,
        fps: Option<f32>,
    },
    /// Give a weapon and open its grip for the hold edit.
    Weapon(String),
    Keys(KeysOp),
    Record(RecordOp),
    /// Open the game's own pause menu (`editor.pause_menu`).
    PauseMenu,
}

#[derive(Clone, Debug, PartialEq)]
pub enum KeysOp {
    /// Wait for a controller input and put the slot on it.
    Listen(String),
    Cancel,
    Bind { slot: String, input: String },
    Reset(Option<String>),
    /// The whole map, as an undo puts it back.
    Put(KeyMap),
    Save,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RecordOp {
    Status,
    /// Save the game's ring of headset samples, under this name or its own.
    Save(Option<String>),
}

/// How a setting's row is edited.
#[derive(Clone, Debug, PartialEq)]
pub enum RowKind {
    Bool,
    /// A whole number in `min..=max` with its usual steps.
    Int { min: i64, max: i64, steps: Vec<(i64, String)> },
    /// One of a list: number, name, label.
    Choice(Vec<(i64, String, String)>),
    /// The drawable size: set from Settings > Video, not here.
    Resolution,
}

/// One Video setting as the game lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: String,
    pub label: String,
    pub help: String,
    pub kind: RowKind,
    /// The value shown: a bool or a number.
    pub value: Value,
    /// `live`, `next_map` or `restart`.
    pub apply: String,
    /// The value waits for a restart or the next map.
    pub pending: bool,
    /// Why a press does nothing (set by a flag or the environment).
    pub locked: Option<String>,
}

impl Row {
    /// Reads one entry of `settings.list`'s answer.
    pub fn parse(v: &Value) -> Option<Self> {
        let s = |k: &str| v[k].as_str().map(str::to_owned);
        let kind = match v["kind"].as_str()? {
            "bool" => RowKind::Bool,
            "int" => RowKind::Int {
                min: v["min"].as_i64()?,
                max: v["max"].as_i64()?,
                steps: v["steps"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|x| Some((x["value"].as_i64()?, x["label"].as_str()?.to_owned()))).collect())
                    .unwrap_or_default(),
            },
            "choice" => RowKind::Choice(
                v["choices"]
                    .as_array()?
                    .iter()
                    .filter_map(|c| Some((c["value"].as_i64()?, c["name"].as_str()?.to_owned(), c["label"].as_str()?.to_owned())))
                    .collect(),
            ),
            "resolution" => RowKind::Resolution,
            _ => return None,
        };
        Some(Self {
            key: s("key")?,
            label: s("label")?,
            help: s("help").unwrap_or_default(),
            kind,
            value: v["value"].clone(),
            apply: s("apply").unwrap_or_default(),
            pending: v["pending"].as_bool().unwrap_or(false),
            locked: s("locked"),
        })
    }

    /// What the value reads as on the row: a bool's word, a choice's or a
    /// step's label, else the number.
    pub fn shown(&self) -> String {
        match (&self.kind, &self.value) {
            (RowKind::Bool, Value::Bool(b)) => if *b { "On" } else { "Off" }.into(),
            (RowKind::Choice(c), v) => c
                .iter()
                .find(|(n, ..)| v.as_i64() == Some(*n))
                .map_or_else(|| v.to_string(), |(.., label)| label.clone()),
            (RowKind::Int { steps, .. }, v) => steps
                .iter()
                .find(|(n, _)| v.as_i64() == Some(*n))
                .map_or_else(|| v.to_string(), |(_, label)| label.clone()),
            (_, v) => v.to_string(),
        }
    }

    pub fn json(&self) -> Value {
        json!({
            "key": self.key, "label": self.label, "help": self.help,
            "kind": match &self.kind {
                RowKind::Bool => "bool", RowKind::Int { .. } => "int",
                RowKind::Choice(_) => "choice", RowKind::Resolution => "resolution",
            },
            "value": self.value, "shown": self.shown(), "apply": self.apply,
            "pending": self.pending, "locked": self.locked,
        })
    }
}

/// Where a setting sits on the workspace's **Settings** tab
/// (docs/apps/studio/game-view.md, "Enable VR"): the VR rows in their
/// groups, then the game's other Video rows (the flat picture's: field of
/// view, lighting, shadows) under **Video**, as Settings > Video lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingGroup {
    Picture,
    Comfort,
    Input,
    Video,
}

impl SettingGroup {
    pub const ALL: [SettingGroup; 4] = [SettingGroup::Picture, SettingGroup::Comfort, SettingGroup::Input, SettingGroup::Video];

    pub fn label(self) -> &'static str {
        match self {
            SettingGroup::Picture => "Picture",
            SettingGroup::Comfort => "Comfort",
            SettingGroup::Input => "Input",
            SettingGroup::Video => "Video",
        }
    }

    /// The group of a setting's key: a VR row's own, else `Video` (the rows
    /// asked for are the Video screen's, so every other row is one of those).
    pub fn of(key: &str) -> SettingGroup {
        let vr = key.starts_with("vr.") || key.contains(".vr_") || key.starts_with("vr_");
        if !vr {
            return SettingGroup::Video;
        }
        let words = |list: &[&str]| list.iter().any(|w| key.contains(w));
        if words(&["resolution", "supersample", "foveat", "refresh", "sharpen", "bitrate", "codec"]) {
            SettingGroup::Picture
        } else if words(&["on_headset", "hand", "bind", "trigger", "stick", "grip", "input"]) {
            SettingGroup::Input
        } else {
            SettingGroup::Comfort
        }
    }
}

/// A VR line in the editor's words (design-standards.md, "Editor words"):
/// no method names, no `VR frame:` prefixes, the known causes said plainly.
pub fn plain_words(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    if lower.contains("no headset pose") {
        return "No headset is sending its pose. Put the headset on, or send a test pose.".into();
    }
    if lower.contains("not paired") || lower.contains("pair with a game") {
        return "No game is running. Start a VR test first.".into();
    }
    if lower.contains("dropped the sample as stale") {
        return "The game skipped a pose that arrived late.".into();
    }
    if lower.contains("does not offer") || lower.contains("method not found") || lower.contains("unknown method") {
        return "This game build can't do that.".into();
    }
    let mut rest = line.trim();
    for prefix in ["VR editor:", "VR:"] {
        if let Some(r) = rest.strip_prefix(prefix) {
            rest = r.trim();
        }
    }
    // `VR frame: …`, `VR capture: …`: a call's name before the colon.
    if let Some(r) = rest.strip_prefix("VR ")
        && let Some((head, tail)) = r.split_once(':')
        && !head.contains(' ')
    {
        rest = tail.trim();
    }
    let kept: Vec<&str> = rest.split(';').map(str::trim).filter(|c| !c.is_empty() && !names_a_method(c)).collect();
    let text = if kept.is_empty() { "The game didn't answer.".to_owned() } else { kept.join("; ") };
    let mut chars = text.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => text,
    }
}

/// Whether a clause names an agent method (`vr.pose.set`).
fn names_a_method(clause: &str) -> bool {
    clause.split_whitespace().any(|w| {
        let w = w.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        w.split('.').count() >= 2 && w.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
    })
}

/// The Video settings the editor edits in place.
#[derive(Default)]
pub struct Graphics {
    pub rows: Vec<Row>,
    /// A `settings.list` is asked for and has not come back.
    pub reading: bool,
    /// A list was read for this session.
    pub read: bool,
    /// `settings.set` calls in flight.
    sets: u32,
}

/// The headset stream into the editor's pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stream {
    pub on: bool,
    pub fps: f32,
    /// Frames drawn since it was switched on.
    pub frames: u64,
    asked_at: Option<Instant>,
}

impl Default for Stream {
    fn default() -> Self {
        Self { on: false, fps: STREAM_DEFAULT_FPS, frames: 0, asked_at: None }
    }
}

/// The key map: what the file holds, what is shown, and the slot that
/// listens for a press.
#[derive(Default)]
pub struct Keys {
    pub map: KeyMap,
    /// What `content/vr/bindings.yaml` held when it was read or saved.
    pub saved: KeyMap,
    loaded: bool,
    pub path: Option<PathBuf>,
    pub listening: Option<String>,
    /// The inputs that were down when listening began: a held input does not
    /// count until it is let go and pressed again.
    held: Option<Vec<&'static str>>,
    hands_pending: bool,
    next_hands: Option<Instant>,
    /// Whether the game offered `vr.bindings.set` for the last send.
    pub applied: Option<bool>,
}

impl Keys {
    pub fn dirty(&self) -> bool {
        self.map != self.saved
    }
}

/// The headset recording.
#[derive(Default)]
pub struct Record {
    pub status: Option<VrRecordStatus>,
    pub last: Option<VrRecordingInfo>,
}

/// The editor's state.
#[derive(Default)]
pub struct State {
    pub graphics: Graphics,
    pub stream: Stream,
    pub keys: Keys,
    pub record: Record,
    pub line: String,
    pub error: bool,
}

impl State {
    fn say(&mut self, line: impl Into<String>, error: bool) {
        self.line = line.into();
        self.error = error;
    }

    /// For `game.status` and `vr.editor.status`.
    pub fn view(&self) -> Value {
        json!({
            "graphics": {
                "read": self.graphics.read,
                "reading": self.graphics.reading,
                "rows": self.graphics.rows.iter().map(Row::json).collect::<Vec<_>>(),
            },
            "stream": {"on": self.stream.on, "fps": self.stream.fps, "frames": self.stream.frames},
            "keys": {
                "rows": self.keys.map.rows(),
                "listening": self.keys.listening,
                "dirty": self.keys.dirty(),
                "path": self.keys.path,
                "applied": self.keys.applied,
            },
            "record": {
                "status": self.record.status,
                "last": self.record.last,
            },
            "line": self.line,
            "error": self.error,
        })
    }
}

impl Play {
    /// Whether the game draws the headset's eyes for the workspace's picture.
    pub fn can_stream_eyes(&self) -> bool {
        self.is_paired() && self.has_method(method::VR_CAPTURE)
    }

    fn editor_blocked(&self, name: &str) -> Option<String> {
        if !self.is_paired() {
            return Some("not paired".into());
        }
        self.require_method(name).err()
    }

    fn editor_fail(&mut self, app: &mut App, why: impl Into<String>) {
        let why = format!("VR editor: {}", why.into());
        app.error(why.clone());
        self.editor.say(why, true);
    }

    /// Once a frame: the Video settings when a game pairs, the next stream
    /// frame, the pad while a slot listens, and the forgetting when the
    /// session is gone.
    pub(super) fn editor_tick(&mut self, app: &mut App, now: Instant) {
        if !self.editor.keys.loaded {
            self.editor.keys.loaded = true;
            self.editor_read_keys(app);
        }
        if !self.is_paired() {
            let e = &mut self.editor;
            e.graphics = Graphics::default();
            e.stream.on = false;
            e.stream.asked_at = None;
            e.keys.hands_pending = false;
            e.keys.listening = None;
            e.record = Record::default();
            return;
        }
        if !self.editor.graphics.read && !self.editor.graphics.reading && self.has_method(SETTINGS_LIST) {
            self.editor_graphics(app, None);
        }
        if self.editor.stream.on && self.vr.on() && !self.vr.busy() {
            let every = Duration::from_secs_f32(1.0 / self.editor.stream.fps.clamp(STREAM_FPS.0, STREAM_FPS.1));
            if self.editor.stream.asked_at.is_none_or(|t| now >= t + every) {
                self.editor.stream.asked_at = Some(now);
                self.vr_request(app, VrOp::Frame);
            }
        }
        let keys = &self.editor.keys;
        if keys.listening.is_some() && !keys.hands_pending && keys.next_hands.is_none_or(|t| now >= t) {
            if let Some(why) = self.editor_blocked(method::VR_HANDS) {
                self.editor.keys.listening = None;
                return self.editor_fail(app, why);
            }
            self.editor.keys.hands_pending = true;
            self.editor.keys.next_hands = Some(now + LISTEN_EVERY);
            self.call(method::VR_HANDS, Value::Null, Purpose::VrEditor);
        }
    }

    /// One editor operation.
    pub(super) fn editor_request(&mut self, app: &mut App, op: EditorOp) {
        match op {
            EditorOp::Graphics(change) => self.editor_graphics(app, change),
            EditorOp::Stream { on, fps } => {
                if let Some(fps) = fps.filter(|f| f.is_finite()) {
                    self.editor.stream.fps = fps.clamp(STREAM_FPS.0, STREAM_FPS.1);
                }
                if let Some(on) = on {
                    if on && let Some(why) = self.editor_blocked(method::VR_CAPTURE) {
                        return self.editor_fail(app, why);
                    }
                    self.editor.stream.on = on;
                    self.editor.stream.asked_at = None;
                    if on {
                        self.editor.stream.frames = 0;
                    }
                }
                let s = self.editor.stream;
                self.editor.say(
                    if s.on { format!("Headset stream on, {:.0} frames a second", s.fps) } else { "Headset stream off".into() },
                    false,
                );
            }
            EditorOp::PauseMenu => {
                if let Some(why) = self.editor_blocked(PAUSE_MENU) {
                    return self.editor_fail(app, why);
                }
                self.call(PAUSE_MENU, Value::Null, Purpose::VrEditor);
            }
            EditorOp::Weapon(name) => self.editor_weapon(app, &name),
            EditorOp::Keys(op) => self.editor_keys(app, op),
            EditorOp::Record(RecordOp::Status) => {
                if let Some(why) = self.editor_blocked(method::VR_RECORD_STATUS) {
                    return self.editor_fail(app, why);
                }
                self.call(method::VR_RECORD_STATUS, Value::Null, Purpose::VrEditor);
            }
            EditorOp::Record(RecordOp::Save(name)) => {
                if let Some(why) = self.editor_blocked(method::VR_RECORD_SAVE) {
                    return self.editor_fail(app, why);
                }
                self.call(method::VR_RECORD_SAVE, json!({ "name": name }), Purpose::VrEditor);
            }
        }
    }

    fn editor_graphics(&mut self, app: &mut App, change: Option<(String, Value)>) {
        let name = if change.is_some() { SETTINGS_SET } else { SETTINGS_LIST };
        if let Some(why) = self.editor_blocked(name) {
            return self.editor_fail(app, why);
        }
        match change {
            None => {
                self.editor.graphics.reading = true;
                self.call(SETTINGS_LIST, json!({"screen": "video"}), Purpose::VrEditor);
            }
            Some((key, value)) => {
                // A key the Video screen does not hold is not this page's to set.
                if self.editor.graphics.read && !self.editor.graphics.rows.iter().any(|r| r.key == key) {
                    return self.editor_fail(app, format!("{key} is not a Video setting"));
                }
                self.editor.graphics.sets += 1;
                self.call(SETTINGS_SET, json!({"key": key, "value": value}), Purpose::VrEditor);
            }
        }
    }

    /// Gives a weapon and opens its grip file for the hold edit.
    fn editor_weapon(&mut self, app: &mut App, name: &str) {
        let known = self
            .bench
            .weapons
            .iter()
            .find(|w| w.name == name || w.tag.eq_ignore_ascii_case(name))
            .cloned();
        let Some(Weapon { name, .. }) = known else {
            let names = self.bench.weapons.iter().map(|w| w.name.as_str()).collect::<Vec<_>>().join(", ");
            return self.editor_fail(app, format!("no weapon {name:?} in content/vr/grips: {names}"));
        };
        self.bench_request(app, BenchOp::Give(name.clone()));
        let Some(root) = self.bench.root().map(std::path::Path::to_owned) else { return };
        let path = root.join("grips").join(format!("{name}.grip.yaml"));
        match self.grip_open(&path) {
            Ok(()) => self.editor.say(format!("{name}: its grip is open for the hold edit"), false),
            Err(why) => self.editor_fail(app, why),
        }
    }

    fn editor_read_keys(&mut self, app: &mut App) {
        let Some(root) = self.bench.root().map(std::path::Path::to_owned) else { return };
        let path = root.join("bindings.yaml");
        self.editor.keys.path = Some(path.clone());
        let Ok(text) = std::fs::read_to_string(&path) else { return };
        match KeyMap::parse(&text) {
            Ok(map) => {
                self.editor.keys.saved = map.clone();
                self.editor.keys.map = map;
            }
            Err(why) => self.editor_fail(app, format!("{}: {why}", path.display())),
        }
    }

    fn editor_keys(&mut self, app: &mut App, op: KeysOp) {
        match op {
            KeysOp::Listen(slot) => {
                if vr_keys::slot(&slot).is_none() {
                    return self.editor_fail(app, format!("no slot {slot:?}"));
                }
                if let Some(why) = self.editor_blocked(method::VR_HANDS) {
                    return self.editor_fail(app, why);
                }
                let name = vr_keys::slot(&slot).map_or("", |s| s.name);
                self.editor.keys.listening = Some(slot);
                self.editor.keys.held = None;
                self.editor.keys.next_hands = None;
                self.editor.say(format!("Press the button for {name} on the controller"), false);
            }
            KeysOp::Cancel => {
                self.editor.keys.listening = None;
                self.editor.say("Rebind cancelled", false);
            }
            KeysOp::Bind { slot, input } => {
                self.editor.keys.listening = None;
                match self.editor.keys.map.bind(&slot, &input) {
                    Ok(swapped) => {
                        let line = match swapped {
                            Some(other) => format!("{slot} is on {input}; {other} took the input it left"),
                            None => format!("{slot} is on {input}"),
                        };
                        self.editor.say(line, false);
                        self.editor_send_keys();
                    }
                    Err(why) => self.editor_fail(app, why),
                }
            }
            KeysOp::Reset(slot) => match self.editor.keys.map.reset(slot.as_deref()) {
                Ok(()) => {
                    self.editor.say(
                        slot.map_or_else(|| "Every key is back on the headset's own".into(), |s| format!("{s} is back on its own input")),
                        false,
                    );
                    self.editor_send_keys();
                }
                Err(why) => self.editor_fail(app, why),
            },
            KeysOp::Put(map) => {
                self.editor.keys.listening = None;
                self.editor.keys.map = map;
                self.editor_send_keys();
            }
            KeysOp::Save => {
                // The directory is found again here: it may have moved since the file was read.
                let path = self.bench.root().map(|r| r.join("bindings.yaml"));
                self.editor.keys.path = path.clone();
                let Some(path) = path else {
                    return self.editor_fail(app, "content/vr is not found from the working directory");
                };
                let old = std::fs::read_to_string(&path).unwrap_or_default();
                let text = self.editor.keys.map.render(&old);
                match std::fs::write(&path, text) {
                    Ok(()) => {
                        self.editor.keys.saved = self.editor.keys.map.clone();
                        app.info(format!("VR keys saved to {}", path.display()));
                        self.editor.say(format!("Saved to {}", path.display()), false);
                    }
                    Err(e) => self.editor_fail(app, format!("{}: {e}", path.display())),
                }
            }
        }
    }

    /// Sends the map to the game that offers `vr.bindings.set`; without it
    /// the map waits for a save and the editor says the game has not taken it.
    fn editor_send_keys(&mut self) {
        let can = self.is_paired() && self.has_method(BINDINGS_SET);
        self.editor.keys.applied = Some(can);
        if can {
            let bindings = self.editor.keys.map.json();
            self.call(BINDINGS_SET, json!({ "bindings": bindings }), Purpose::VrEditor);
        } else {
            self.editor.line.push_str("; the game does not take a key map live yet: save it for the next build");
        }
    }

    /// The game's answer to an editor call.
    pub(super) fn editor_answer(&mut self, app: &mut App, name: &str, result: Result<Value, RpcError>) {
        match name {
            SETTINGS_LIST => self.editor.graphics.reading = false,
            SETTINGS_SET => self.editor.graphics.sets = self.editor.graphics.sets.saturating_sub(1),
            method::VR_HANDS => self.editor.keys.hands_pending = false,
            _ => {}
        }
        let reply = match result {
            Ok(v) => v,
            Err(e) => {
                if name == SETTINGS_LIST {
                    // One failed read is not asked again until the next pairing.
                    self.editor.graphics.read = true;
                }
                return self.editor_fail(app, format!("{name}: {}", e.message));
            }
        };
        match name {
            SETTINGS_LIST => {
                self.editor.graphics.read = true;
                self.editor.graphics.rows = reply["settings"]
                    .as_array()
                    .map(|a| a.iter().filter_map(Row::parse).collect())
                    .unwrap_or_default();
                let n = self.editor.graphics.rows.len();
                self.editor.say(format!("{n} Video settings"), false);
            }
            SETTINGS_SET => {
                if let Some(row) = Row::parse(&reply) {
                    let said = reply["said"].as_str().unwrap_or("").to_owned();
                    match self.editor.graphics.rows.iter_mut().find(|r| r.key == row.key) {
                        Some(at) => *at = row,
                        None => self.editor.graphics.rows.push(row),
                    }
                    self.editor.say(said, false);
                }
            }
            PAUSE_MENU => self.editor.say("The pause menu is asked for on the game", false),
            method::VR_HANDS => self.editor_pad(app, reply),
            method::VR_RECORD_STATUS => match serde_json::from_value::<VrRecordStatus>(reply) {
                Ok(s) => {
                    self.editor.say(format!("The game holds {:.0} s of headset motion ({} samples)", s.span_s, s.samples), false);
                    self.editor.record.status = Some(s);
                }
                Err(e) => self.editor.say(format!("The record status does not read: {e}"), true),
            },
            method::VR_RECORD_SAVE => match serde_json::from_value::<VrRecordingInfo>(reply) {
                Ok(info) => {
                    self.editor.say(format!("Saved {}: {} samples, {:.1} s", info.name, info.samples, info.span_s), false);
                    self.vr.picked = Some(info.name.clone());
                    self.editor.record.last = Some(info);
                    self.vr_request(app, VrOp::Recordings);
                }
                Err(e) => self.editor.say(format!("The saved recording does not read: {e}"), true),
            },
            BINDINGS_SET => {
                self.editor.say("The game took the key map", false);
            }
            _ => {}
        }
    }

    /// The pad as the game holds it: the first input pressed while a slot
    /// listens becomes that slot's.
    fn editor_pad(&mut self, app: &mut App, reply: Value) {
        let Some(slot) = self.editor.keys.listening.clone() else { return };
        let Ok(hands) = serde_json::from_value::<VrHandsReply>(reply) else {
            return self.editor_fail(app, "the pad answer does not read");
        };
        if !hands.pad_live {
            self.editor.say("No controller input: the headset is not posting a pad", true);
            return;
        }
        let down = hands.pad.as_ref().map(vr_keys::pressed).unwrap_or_default();
        let keys = &mut self.editor.keys;
        // What is down at the first read is not a press; it counts after a release.
        let Some(held) = keys.held.as_mut() else {
            keys.held = Some(down);
            return;
        };
        held.retain(|i| down.contains(i));
        if let Some(input) = down.iter().find(|i| !held.contains(i)) {
            self.editor_keys(app, KeysOp::Bind { slot, input: (*input).to_owned() });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_tab_groups_vr_rows_and_keeps_the_flat_video_rows() {
        assert_eq!(SettingGroup::of("graphics.vr_resolution"), SettingGroup::Picture);
        assert_eq!(SettingGroup::of("vr.world_scale"), SettingGroup::Comfort);
        assert_eq!(SettingGroup::of("vr.on_headset"), SettingGroup::Input);
        for flat in ["graphics.fov", "graphics.lighting", "graphics.shadows", "graphics.vsync"] {
            assert_eq!(SettingGroup::of(flat), SettingGroup::Video, "{flat}");
        }
    }

    #[test]
    fn vr_lines_read_in_the_editors_words() {
        let frame = plain_words("VR frame: no headset pose is held; post one with vr.pose.set");
        assert!(!frame.contains("vr.pose.set") && !frame.starts_with("VR frame"), "{frame}");
        assert!(frame.starts_with("No headset"), "{frame}");
        assert_eq!(plain_words("VR capture: the eye ring is empty; see vr.stream.status"), "The eye ring is empty");
        assert_eq!(plain_words("VR editor: not paired"), "No game is running. Start a VR test first.");
        assert_eq!(plain_words("VR on, port 8771"), "VR on, port 8771");
    }

    #[test]
    fn a_row_reads_what_the_game_lists() {
        let fov = Row::parse(&json!({
            "key": "graphics.fov", "label": "Field of View", "help": "", "apply": "live",
            "kind": "int", "min": 60, "max": 110,
            "steps": [{"value": 70, "label": "70"}, {"value": 90, "label": "90"}],
            "value": 90, "running": 90, "pending": false,
        }))
        .unwrap();
        assert_eq!((fov.shown().as_str(), fov.apply.as_str()), ("90", "live"));
        let light = Row::parse(&json!({
            "key": "graphics.lighting", "label": "Lighting", "apply": "restart", "kind": "choice",
            "choices": [{"value": 0, "name": "retail", "label": "Retail"}, {"value": 1, "name": "evolved", "label": "Evolved"}],
            "value": 1, "pending": true, "locked": "environment",
        }))
        .unwrap();
        assert_eq!(light.shown(), "Evolved");
        assert!(light.pending && light.locked.as_deref() == Some("environment"));
        let sync = Row::parse(&json!({"key": "k", "label": "Sync", "kind": "bool", "value": true})).unwrap();
        assert_eq!(sync.shown(), "On");
        assert!(Row::parse(&json!({"key": "k", "label": "x", "kind": "mystery"})).is_none());
    }
}
