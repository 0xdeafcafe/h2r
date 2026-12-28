//! What a page asks the worker it has beside it to draw. The page's script
//! hands the asks on as they are, those of one map together.

use serde::{Deserialize, Serialize};

/// One picture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    /// What it is kept and answered as.
    pub id: String,
    /// The maps that have it, by their file names without `.map`: any of
    /// them does.
    pub maps: Vec<String>,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum What {
    /// The game's own for a kind of thing ([`crate::art::place`] of the id).
    Art,
    /// An object at rest. `leafy` when it is a plant.
    Object { group: String, path: String, leafy: bool },
    /// A shader's or a bitmap's first picture, whole.
    Sheet { group: String, path: String },
    /// An object of a level's own geometry: the level, its structure and the
    /// object's number there.
    Loose { spots: Vec<(String, u32, u32)> },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_hands_it_over_as_text() {
        let ask = Ask { id: "level:rock".into(), maps: vec!["zanzibar".into()], what: What::Loose { spots: vec![("zanzibar".into(), 0, 12)] } };
        let text = serde_json::to_string(&ask).unwrap();
        assert_eq!(text, r#"{"id":"level:rock","maps":["zanzibar"],"what":{"is":"loose","spots":[["zanzibar",0,12]]}}"#);
        assert_eq!(serde_json::from_str::<Ask>(&text).unwrap(), ask);
    }
}
