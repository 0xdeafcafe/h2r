//! The card file and the rows beside it (docs/apps/studio/visual-bible.md,
//! "The card"). A field a check judges is optional or defaulted here, so a
//! card that breaks a rule still reads and the check can name the rule.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

/// What a card shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Palette,
    Material,
    Assembly,
    Space,
    Application,
}

impl Kind {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Palette => "palette",
            Self::Material => "material",
            Self::Assembly => "assembly",
            Self::Space => "space",
            Self::Application => "application",
        }
    }
}

/// Whose look a card describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Faction {
    Human,
    Covenant,
    Forerunner,
    Shared,
}

impl Faction {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Covenant => "covenant",
            Self::Forerunner => "forerunner",
            Self::Shared => "shared",
        }
    }
}

/// Where a card is in review ("Review and approval").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Draft,
    Captured,
    Measured,
    Proposed,
    Approved,
    Stale,
    Retired,
}

impl State {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Captured => "captured",
            Self::Measured => "measured",
            Self::Proposed => "proposed",
            Self::Approved => "approved",
            Self::Stale => "stale",
            Self::Retired => "retired",
        }
    }
}

/// How a value is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Measured,
    Estimated,
    Authored,
}

impl Source {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Measured => "measured",
            Self::Estimated => "estimated",
            Self::Authored => "authored",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppliesTo {
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub edition: String,
    #[serde(default, rename = "use")]
    pub uses: Vec<String>,
}

/// One citation: a public source, or where on this machine's disc the card
/// was seen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum Evidence {
    Published {
        #[serde(default)]
        title: String,
        #[serde(default)]
        author: String,
        #[serde(default)]
        url: String,
        #[serde(default)]
        section: String,
        #[serde(default)]
        observation: String,
    },
    Local {
        #[serde(default)]
        map: String,
        #[serde(default)]
        bsp: u32,
        #[serde(default)]
        tags: Vec<String>,
    },
}

/// A capture recipe: an existing method and its exact params.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capture {
    pub id: String,
    pub method: String,
    #[serde(default)]
    pub params: Json,
    #[serde(default)]
    pub lighting: Option<String>,
}

/// A value a card holds. `authored` holds `value`; `measured` and
/// `estimated` hold only a `key` into `measures.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Value {
    #[serde(default)]
    pub source: Option<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Json>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default)]
    pub unit: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub text: String,
    #[serde(default)]
    pub uses: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    #[serde(default)]
    pub item: Option<u64>,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub application: Option<String>,
}

/// One `<id>.card.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    pub id: String,
    pub kind: Kind,
    pub faction: Faction,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub applies_to: AppliesTo,
    pub state: State,
    #[serde(default)]
    pub evidence: Vec<Evidence>,
    #[serde(default)]
    pub captures: Vec<Capture>,
    #[serde(default)]
    pub values: BTreeMap<String, Value>,
    #[serde(default)]
    pub feels: String,
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub avoid: Vec<String>,
    #[serde(default)]
    pub swaps: Vec<String>,
    #[serde(default)]
    pub bindings: BTreeMap<String, String>,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
    #[serde(default)]
    pub preserve: Vec<String>,
    #[serde(default)]
    pub check: Vec<String>,
    #[serde(default)]
    pub review: Review,
    #[serde(default)]
    pub index_revision: Option<String>,
}

impl Card {
    /// A card from its file's text.
    pub fn parse(text: &str) -> Result<Card, String> {
        serde_json::from_str(text).map_err(|e| e.to_string())
    }

    /// The map the card's `local` evidence names first: the map its
    /// `shad:` bindings resolve on.
    pub fn map(&self) -> Option<&str> {
        self.evidence.iter().find_map(|e| match e {
            Evidence::Local { map, .. } if !map.is_empty() => Some(map.as_str()),
            _ => None,
        })
    }

    /// The capture recipe `id` names.
    pub fn capture(&self, id: &str) -> Option<&Capture> {
        self.captures.iter().find(|c| c.id == id)
    }
}

/// A row of `measures.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub key: String,
    pub value: Json,
    pub unit: String,
    pub source: Source,
    pub method: String,
    #[serde(default)]
    pub capture: Option<String>,
    #[serde(default)]
    pub region: Option<Json>,
    #[serde(default)]
    pub note: Option<String>,
}

/// What one capture was made with, a row of `receipt.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureRow {
    pub id: String,
    pub method: String,
    pub params: Json,
    #[serde(default)]
    pub lighting: Option<String>,
    #[serde(default)]
    pub camera: Json,
    pub renderer: String,
    pub png: String,
    pub sha256: String,
}

/// `receipt.json`: the disc and renderer a card's captures were made on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub disc: String,
    pub renderer: String,
    #[serde(default)]
    pub captures: Vec<CaptureRow>,
}

/// The rows of a `measures.json` text: an array of [`Row`].
pub fn parse_rows(text: &str) -> Result<Vec<Row>, String> {
    serde_json::from_str(text).map_err(|e| e.to_string())
}
