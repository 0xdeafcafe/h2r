//! What one write to a document is, as every write path reports it: what it
//! touched, where, and its class, which decides how a running game takes it
//! (docs/apps/studio/live-editors.md, "One write, three deliveries").
//! Studio's `app/live.rs` carries it out.
use map::TagId;
use serde_json::Value;

/// What a change touched, which decides its route.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Class {
    /// Fixed bytes of a tag the game holds: `edit.batch` at the next tick.
    Field,
    /// Pixels, vertices, indices, sound samples: the raw edits
    /// (docs/apps/studio/realtime-edits.md), at the next frame.
    Raw,
    /// A block grown or shrunk, data resized, a tag or a string added: a
    /// build of the project and a load of it.
    Shape,
    /// Content the game draws from host data: the host's own reload.
    Host,
}

impl Class {
    pub const ALL: [Self; 4] = [Self::Field, Self::Raw, Self::Shape, Self::Host];

    /// The API's id (`mirror.pending` rows' `class`, `tag.kinds`).
    pub fn id(self) -> &'static str {
        match self {
            Self::Field => "field",
            Self::Raw => "raw",
            Self::Shape => "shape",
            Self::Host => "host",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.id() == id)
    }

    /// The class of a Pending row by its `doc`, before a write path says
    /// otherwise: geometry, pixels and collision are Raw, host sources are
    /// Host, and the tag, scenario and object rows are Field (their
    /// layout rows are marked Shape where they are made).
    pub fn of_doc(doc: &str) -> Self {
        match doc {
            "geometry" | "bitmaps" | "collision" => Self::Raw,
            "host" => Self::Host,
            _ => Self::Field,
        }
    }

    /// A Pending row's class: its `class`, else its `doc`'s.
    pub fn of_row(row: &Value) -> Self {
        row["class"]
            .as_str()
            .and_then(Self::from_id)
            .unwrap_or_else(|| Self::of_doc(row["doc"].as_str().unwrap_or_default()))
    }
}

/// Which host source a Host change came from, and so which reload the
/// game runs for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Host {
    /// A game type script: `rules.reload`.
    Rules,
    /// A shader override: `render.reload`.
    Shader,
    /// Our screens' YAML: `ui.reload`, its params `{screens: {<name>: "<yaml>"}}`.
    Ui,
    /// HUD kit records: `hud.kit.reload`.
    HudKit,
    /// A host sound.
    Sound,
}

impl Host {
    pub fn id(self) -> &'static str {
        match self {
            Self::Rules => "rules",
            Self::Shader => "shader",
            Self::Ui => "ui",
            Self::HudKit => "hud_kit",
            Self::Sound => "sound",
        }
    }

    /// Why a change of a host sound waits in Pending: no method reloads it.
    pub const NO_RELOAD: &str = "the game has no reload for this host source; reload the map";
}

/// One write, as every write path reports it.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// The tag written, when the write is to one.
    pub tag: Option<TagId>,
    /// The `(address, length)` runs written; empty when the write path
    /// reports a document revision rather than bytes.
    pub ranges: Vec<(u32, u32)>,
    pub class: Class,
    /// For a Host change, its source.
    pub host: Option<Host>,
    /// For a Host change, the reload's params (`rules.reload`'s script).
    pub params: Value,
    /// What was done, in words (the undo step's label, the document).
    pub label: String,
}

impl Change {
    pub fn new(
        class: Class,
        tag: Option<TagId>,
        ranges: Vec<(u32, u32)>,
        label: impl Into<String>,
    ) -> Self {
        Self {
            tag,
            ranges,
            class,
            host: None,
            params: Value::Null,
            label: label.into(),
        }
    }

    /// A Host change from `host`, reloaded with `params`.
    pub fn host(host: Host, params: Value, label: impl Into<String>) -> Self {
        Self {
            host: Some(host),
            params,
            ..Self::new(Class::Host, None, Vec::new(), label)
        }
    }
}

/// Changes kept before a frame takes them: a write path that is never
/// drained (no window, no pairing) keeps no more than this many.
pub const KEEP: usize = 1024;
