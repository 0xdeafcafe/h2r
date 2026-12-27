//! The Changes account of the open map's tags (docs/apps/studio/editor-tags.md,
//! "The document"): one [`Record`] per field, list element or data payload
//! that differs, with its three values (Disc, the map as shipped; Saved,
//! with the enabled packages; Draft, what the tab shows), its state, the
//! package and patch that hold it, and the tags that own its bytes.
//!
//! The records come from the edit records ([`super::edit_lines`] over the
//! `TagDoc` overlay, its Saved layer and the element origins) and from the
//! packages' patches of the tag, never from a walk of the form. The
//! Changes lens, the drawer, the write chip's count and `tag.changes` read
//! the same records, so their counts are the same numbers.
use map::TagId;
use serde::Serialize;
use serde_json::{Value, json};

use super::field_addr::FieldAddr;

/// What holds a change that no package can, in words.
pub const NEEDS: &str = if cfg!(feature = "native") { "Export map" } else { "a patched copy" };

/// Where a change stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", content = "why", rename_all = "snake_case")]
pub enum State {
    /// Draft differs from Saved.
    Unsaved,
    /// Saved (an enabled package's patch gives it) and the draft agrees.
    Saved,
    /// Save wrote it, and the package's build skips it on this map: why,
    /// in the field's own notation (`expected 0, map has 4`).
    Skipped(String),
    /// No patch can hold it: Export map writes it with the whole map.
    NeedsExport(String),
    /// The patch that holds it is off.
    Off,
    /// Save could not write it: why.
    Failed(String),
}

impl State {
    /// The word the lens and the API show.
    pub fn word(&self) -> &'static str {
        match self {
            Self::Unsaved => "unsaved",
            Self::Saved => "saved",
            Self::Skipped(_) => "skipped",
            Self::NeedsExport(_) => "needs_export",
            Self::Off => "off",
            Self::Failed(_) => "failed",
        }
    }

    /// Whether the change is still the draft's alone (not clean): every
    /// state but Saved and Off.
    pub fn is_unsaved(&self) -> bool {
        !matches!(self, Self::Saved | Self::Off)
    }

    pub fn why(&self) -> Option<&str> {
        match self {
            Self::Skipped(w) | Self::NeedsExport(w) | Self::Failed(w) => Some(w),
            _ => None,
        }
    }
}

/// One change (module docs). `disc`, `saved` and `draft` are the values in
/// the form `tag.read` shows them; a list element added or removed has
/// `{"element": "added"}` or `{"element": "removed"}` on the side that has
/// it and null on the other; a data payload shows `{"length", "sha256"}`
/// (its length and the SHA-256 of its bytes).
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub addr: FieldAddr,
    pub disc: Value,
    pub saved: Value,
    pub draft: Value,
    pub state: State,
    /// The package that holds it (Saved), or that the next Save writes.
    pub package: Option<String>,
    /// The patch that holds it, when one does.
    pub patch: Option<String>,
    /// Whether it is for every map or the open one alone
    /// (`app/level_values.rs`); none for a list's entries.
    pub reach: Option<super::level_values::Reach>,
    /// Every tag whose bytes it changes: one, or several for shared data.
    pub owners: Vec<TagId>,
}

impl Record {
    /// The record as `tag.changes` answers it; `name` names a tag.
    pub fn json(&self, name: &dyn Fn(TagId) -> String) -> Value {
        json!({
            "tag": name(self.addr.tag),
            "path": self.addr.path.as_str(),
            "words": self.addr.path.words(),
            "at": format!("{:#x}", self.addr.at),
            "len": self.addr.len,
            "disc": self.disc,
            "saved": self.saved,
            "draft": self.draft,
            "state": self.state.word(),
            "why": self.state.why(),
            "package": self.package,
            "patch": self.patch,
            "for": self.reach.map(super::level_values::word),
            "owners": self.owners.iter().map(|t| name(*t)).collect::<Vec<_>>(),
        })
    }
}

/// One count per state: the lens label, the drawer button and the write
/// chip's menu show these numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub unsaved: usize,
    pub saved: usize,
    pub skipped: usize,
    pub needs_export: usize,
    pub off: usize,
    pub failed: usize,
}

impl Counts {
    pub fn of(records: &[Record]) -> Self {
        let mut c = Self::default();
        for r in records {
            match r.state {
                State::Unsaved => c.unsaved += 1,
                State::Saved => c.saved += 1,
                State::Skipped(_) => c.skipped += 1,
                State::NeedsExport(_) => c.needs_export += 1,
                State::Off => c.off += 1,
                State::Failed(_) => c.failed += 1,
            }
        }
        c
    }

    /// Changes the draft holds that no package does: what `● 3 unsaved`
    /// on the write chip counts.
    pub fn not_clean(&self) -> usize {
        self.unsaved + self.skipped + self.needs_export + self.failed
    }
}

/// The storage owners of some bytes (docs/apps/studio/editor-tags.md, "The
/// document"; `TagDoc::owners`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Owners {
    /// The tags whose bytes they are: the tag whose payload holds them,
    /// and the tag that reaches them when that is another (shared data).
    pub tags: Vec<TagId>,
    /// The scenario's bytes: the World tool saves them.
    pub world: bool,
    /// Why nothing may write them, when nothing may.
    pub read_only: Option<&'static str>,
}

impl Owners {
    /// Several tags own the bytes.
    pub fn shared(&self) -> bool {
        self.tags.len() > 1
    }
}

/// What Save did, line by line, verified from the package's build receipt
/// for the open map (docs/apps/studio/guide/editor-guide-maps.md).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SaveReceipt {
    /// The package written.
    pub package: String,
    /// This Save's journal change, when the package changed.
    #[serde(skip)]
    pub(crate) change: Option<super::package_journal::ChangeRef>,
    /// The maps the new patches reach, in words.
    pub reach: String,
    /// Lines whose patch the build applies on the open map.
    pub applied: usize,
    /// Each line the build skips there, with why.
    pub skipped: Vec<String>,
    /// Each change no patch can hold: Export map writes it.
    pub needs_export: Vec<String>,
    /// Each line that could not be written, with why.
    pub failed: Vec<String>,
    /// Saved changes of the tags that other packages hold (`tag-a (2)`).
    pub elsewhere: Vec<String>,
}

impl SaveReceipt {
    /// Every change Save was asked for is applied.
    pub fn clean(&self) -> bool {
        self.skipped.is_empty() && self.needs_export.is_empty() && self.failed.is_empty()
    }

    pub fn json(&self) -> Value {
        json!({
            "package": self.package,
            "reach": self.reach,
            "applied": self.applied,
            "skipped": self.skipped,
            "needs_export": self.needs_export,
            "failed": self.failed,
            "elsewhere": self.elsewhere,
            "clean": self.clean(),
        })
    }

    /// The receipt in one line: `saved 12 changes to tag-b; 1 skipped: ...`.
    pub fn line(&self) -> String {
        self.line_to(&self.package)
    }

    /// [`Self::line`] with the package by `name`, as a screen names it
    /// (`App::package_name`).
    pub fn line_to(&self, name: &str) -> String {
        let n = |k: usize| if k == 1 { "1 change".to_owned() } else { format!("{k} changes") };
        let mut parts = vec![format!("saved {} to {name} ({})", n(self.applied), self.reach)];
        if !self.skipped.is_empty() {
            parts.push(format!("{} skipped: {}", self.skipped.len(), self.skipped.join("; ")));
        }
        if !self.needs_export.is_empty() {
            parts.push(format!(
                "{} need {NEEDS}: {}",
                self.needs_export.len(),
                self.needs_export.join("; ")
            ));
        }
        if !self.failed.is_empty() {
            parts.push(format!("{} failed: {}", self.failed.len(), self.failed.join("; ")));
        }
        parts.extend(self.elsewhere.iter().cloned());
        parts.join("; ")
    }
}
