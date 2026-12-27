//! The ids every tool takes and answers: one spelling for one thing.

use agent_proto::RpcError;
use map::TagId;
use scenario_edit::BlockKind;
use studio_proto::code;

use super::super::params::{block_kind, block_name};
use super::super::{err, scenario, tag_fields};
use crate::app::{App, kinds, tag_api};

/// What an id names.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Id {
    Tag(TagId),
    /// A block of the level's placements, or one of it.
    Placed(BlockKind, Option<usize>),
    /// The level's squads, or one of them.
    Squad(Option<usize>),
    /// A string of the level, as `strings.list` names it.
    Text(String),
    Strings,
    Level,
    Package(Option<String>),
    /// The notes on the package edits go to, or one of them.
    Notes(Option<u32>),
    /// A level of the disc.
    Map(String),
    Guide(String),
    Doc(String),
    Method(String),
}

/// The id of a placement.
pub(crate) fn placed(kind: BlockKind, index: usize) -> String {
    format!("{}[{index}]", block_name(kind))
}

/// The id of a tag: its group and its path, as `find` answers it (`sky:`,
/// though the group ends in a space).
pub(crate) fn tag(app: &App, id: TagId) -> String {
    match app.shown_tags().tag(id) {
        Some(t) => format!("{}:{}", kinds::group_id(t.group), t.name),
        None => format!("{:#010x}", id.0),
    }
}

/// The same for a tag another method has named.
pub(crate) fn named(app: &App, key: &str) -> String {
    tag_api::find_tag(app.shown_tags(), key).map_or_else(|| key.to_owned(), |id| tag(app, id))
}

/// `name[3]` as its name and its number.
fn indexed(text: &str) -> Option<(&str, usize)> {
    let (name, rest) = text.split_once('[')?;
    Some((name, rest.strip_suffix(']')?.parse().ok()?))
}

/// What `text` names. A placement, a squad and a tag are ones the open level
/// has; what is not says how to find what is.
pub(crate) fn parse(app: &mut App, text: &str) -> Result<Id, RpcError> {
    let text = text.trim();
    match text {
        "level" => return Ok(Id::Level),
        "package" => return Ok(Id::Package(None)),
        "strings" => return Ok(Id::Strings),
        "notes" => return Ok(Id::Notes(None)),
        "squads" => return Ok(Id::Squad(None)),
        "" => return Err(err(code::INVALID_PARAMS, "id is empty: context and find answer ids")),
        _ => {}
    }
    if let Some((kind, name)) = text.split_once(':') {
        let name = || name.to_owned();
        match kind {
            "string" => return Ok(Id::Text(name())),
            "package" => return Ok(Id::Package(Some(name()))),
            "note" => {
                let id = name().parse().map_err(|_| err(code::INVALID_PARAMS, format!("{text:?} is no note: read notes answers them")))?;
                return Ok(Id::Notes(Some(id)));
            }
            "map" => return Ok(Id::Map(name())),
            "guide" => return Ok(Id::Guide(name())),
            "doc" => return Ok(Id::Doc(name())),
            "method" => return Ok(Id::Method(name())),
            _ => {}
        }
    }
    // A tag by its key before a block by its name: no key has brackets.
    if let Some((name, index)) = indexed(text) {
        if matches!(name, "squad" | "squads") {
            let there = app.session.encounters().map_or(0, |e| e.now.squads.len());
            return if index < there { Ok(Id::Squad(Some(index))) } else { Err(past("squad", index, there)) };
        }
        let kind = block_kind(name)?;
        let there = scenario::open(app)?.block(kind).len();
        return if index < there { Ok(Id::Placed(kind, Some(index))) } else { Err(past(&block_name(kind), index, there)) };
    }
    if !text.contains(':')
        && let Ok(kind) = block_kind(text)
    {
        scenario::open(app)?;
        return Ok(Id::Placed(kind, None));
    }
    if app.browsing().is_none() {
        tag_fields::sync_open_tags(app)?;
    }
    let key = text.strip_prefix("tag:").unwrap_or(text);
    tag_api::lookup(app.shown_tags(), &serde_json::Value::from(key))
        .map(Id::Tag)
        .map_err(|why| err(code::INVALID_PARAMS, format!("{why}. An id is group:path of a tag of the open level, block[index], squad[index] or string:0x...: find answers them")))
}

fn past(what: &str, index: usize, there: usize) -> RpcError {
    err(code::INVALID_PARAMS, format!("no {what}[{index}]: there are {there}, from 0"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_with_a_number_is_an_element() {
        assert_eq!(indexed("vehicles[3]"), Some(("vehicles", 3)));
        assert_eq!(indexed("vehicles"), None);
        assert_eq!(indexed("vehicles[x]"), None);
        assert_eq!(indexed("vehicles[3"), None);
    }
}
