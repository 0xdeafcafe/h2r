//! What is wrong between the editor and the game, by the row it marks.

use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::sync::LazyLock;

use map::TagId;
use scenario_edit::BlockKind;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Waiting,
    Reload,
    Mismatch,
    Refused,
}

impl Kind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Reload => "reload",
            Self::Mismatch => "mismatch",
            Self::Refused => "refused",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub kind: Kind,
    pub text: String,
    pub target: Value,
    /// The address used by Take and Overwrite for a conflicting field.
    pub at: Option<u32>,
    pub(super) placement: Option<(BlockKind, usize)>,
    pub(super) field: Option<String>,
}

impl Issue {
    pub(in crate::play) fn refused_move(why: &str) -> Self {
        Self {
            kind: Kind::Refused,
            text: why.to_owned(),
            target: json!({"panel": "pending"}),
            at: None,
            placement: None,
            field: None,
        }
    }

    pub fn wire(&self) -> Value {
        json!({"kind": self.kind.name(), "text": self.text, "target": self.target})
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct IssueIndex {
    rows: Vec<Issue>,
    pub(super) summary: Option<String>,
    placement_rows: HashMap<(BlockKind, usize), usize>,
    placement_fields: HashMap<(BlockKind, usize), HashMap<String, Vec<usize>>>,
    tag_rows: HashMap<TagId, usize>,
    tag_fields: HashMap<(TagId, u32), Vec<usize>>,
    waiting_tags: HashSet<TagId>,
}

impl Deref for IssueIndex {
    type Target = [Issue];

    fn deref(&self) -> &[Issue] {
        &self.rows
    }
}

impl IssueIndex {
    pub(crate) fn empty() -> &'static Self {
        static EMPTY: LazyLock<IssueIndex> = LazyLock::new(IssueIndex::default);
        &EMPTY
    }

    pub(super) fn new(rows: Vec<Issue>) -> Self {
        let mut index = Self {
            rows,
            ..Self::default()
        };
        for (n, issue) in index.rows.iter().enumerate() {
            let tag = issue.target["tag"]
                .as_u64()
                .and_then(|id| u32::try_from(id).ok())
                .map(TagId);
            if matches!(issue.kind, Kind::Waiting | Kind::Reload) {
                if let Some(id) = tag {
                    index.waiting_tags.insert(id);
                }
                continue;
            }
            let row_mark = if let Some(entry) = issue.placement {
                if let Some(field) = &issue.field {
                    index.placement_fields
                        .entry(entry)
                        .or_default()
                        .entry(field.clone())
                        .or_default()
                        .push(n);
                }
                index.placement_rows.entry(entry).or_insert(n)
            } else if let Some(id) = tag {
                if let Some(at) = issue.at {
                    index.tag_fields.entry((id, at)).or_default().push(n);
                }
                index.tag_rows.entry(id).or_insert(n)
            } else {
                continue;
            };
            if issue.kind == Kind::Refused || index.rows[*row_mark].kind != Kind::Refused {
                *row_mark = n;
            }
        }
        index.summary = index.summarize();
        index
    }

    pub(crate) fn placement_row(&self, block: BlockKind, index: usize) -> Option<&Issue> {
        self.placement_rows.get(&(block, index)).map(|&n| &self.rows[n])
    }

    pub(crate) fn placement_field(
        &self,
        block: BlockKind,
        index: usize,
        field: &str,
    ) -> impl Iterator<Item = &Issue> {
        self.placement_fields
            .get(&(block, index))
            .and_then(|fields| fields.get(field))
            .into_iter()
            .flatten()
            .map(|&n| &self.rows[n])
    }

    pub(crate) fn tag_row(&self, tag: TagId) -> Option<&Issue> {
        self.tag_rows.get(&tag).map(|&n| &self.rows[n])
    }

    pub(crate) fn tag_field(&self, tag: TagId, at: u32) -> impl Iterator<Item = &Issue> {
        self.tag_fields
            .get(&(tag, at))
            .into_iter()
            .flatten()
            .map(|&n| &self.rows[n])
    }

    pub(crate) fn tag_waiting(&self, tag: TagId) -> bool {
        self.waiting_tags.contains(&tag)
    }
}

impl IssueIndex {
    /// The largest issue count. A tie gives the actionable problem first.
    fn summarize(&self) -> Option<String> {
        let mut largest = 0;
        let mut summary = None;
        for kind in [Kind::Refused, Kind::Mismatch, Kind::Reload, Kind::Waiting] {
            let n = self.rows.iter().filter(|issue| issue.kind == kind).count();
            if n > largest {
                largest = n;
                let label = match (kind, n) {
                    (Kind::Refused, 1) => "write refused",
                    (Kind::Refused, _) => "writes refused",
                    (Kind::Mismatch, 1) => "field changed in game",
                    (Kind::Mismatch, _) => "fields changed in game",
                    (Kind::Reload, 1) => "needs a reload",
                    (Kind::Reload, _) => "need a reload",
                    (Kind::Waiting, 1) => "edit waiting",
                    (Kind::Waiting, _) => "edits waiting",
                };
                summary = Some(format!("{n} {label}"));
            }
        }
        summary
    }
}

