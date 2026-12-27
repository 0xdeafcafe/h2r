//! What a screen asks of the tags of every map, by the native build's
//! names. The page has read one map: a tag of it opens, and the searches of
//! the whole disc say why they are not here.

use map::TagId;

use super::{App, NavAction};

#[derive(Clone, Debug, PartialEq)]
pub enum DiscAction {
    /// Show a tag of `map`, at `field` when one is named.
    Open { map: String, tag: TagId, field: Option<String> },
    /// Look for the words in the values of every tag.
    Search { query: String, any: bool },
    Values,
}

/// Said of everything that reads more than the open map.
pub const ONE_MAP: &str = "The page reads one map at a time. h2studio looks through every level";

impl App {
    pub(super) fn run_disc(&mut self, action: DiscAction) -> Result<(), String> {
        match action {
            DiscAction::Open { map, tag, field } if self.loaded_map() == Some(map.as_str()) => {
                self.go_to_tag(NavAction::Go { tag, path: field, element: None })
            }
            DiscAction::Open { map, .. } => Err(format!("{map} is not the map that is open. {ONE_MAP}")),
            DiscAction::Search { .. } | DiscAction::Values => Err(format!("Not in the browser: {ONE_MAP}")),
        }
    }
}
