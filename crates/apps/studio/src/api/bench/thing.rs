//! One complete Library owner, independently of the visible filters.
use super::{App, MethodDef, P, Reply, code, def, err, index_of, json, m};
use crate::app::graph::things::Part;

pub(super) const METHOD: MethodDef = def(
    m::LIBRARY_THING,
    "One Library thing by address or exact name, with its parts. Shared rows count their owners. Other things are links. The default scope is the open level, or all levels with none open.",
    r#"{"address?":"string","name?":"string","scope?":"scenario|all"}"#,
    r#"{"address":"string","name":"string","kind":"string","scope":"string","incomplete":"boolean","parts":"[{name,count,tags:[{address,owners,link}]}]"}"#,
    r#"{"address":"tag:weap:objects\\weapons\\rifle","scope":"all"}"#,
);

pub(super) fn read(app: &mut App, p: &P) -> Reply {
    let address = p.opt_str("address")?;
    let name = p.opt_str("name")?;
    if address.is_some() == name.is_some() {
        return Err(err(code::INVALID_PARAMS, "Give either an address or a name"));
    }
    let scope = p.opt_str("scope")?.unwrap_or(if app.session.is_open() { "scenario" } else { "all" });
    let index = match scope {
        "scenario" if app.session.is_open() => None,
        "scenario" => return Err(err(code::REFUSED, "Open a level first")),
        "all" => Some(index_of(app)?),
        _ => return Err(err(code::INVALID_PARAMS, "Scope must be scenario or all")),
    };
    app.sync_tags();
    let book = app
        .library_things(index, true)
        .map_err(|why| err(code::REFUSED, why))?
        .ok_or_else(|| err(code::NOT_YET, "Reading tag references"))?;
    let mut found = book.things.iter().filter(|thing| {
        address.is_some_and(|a| a == book.addresses[thing.root])
            || name.is_some_and(|n| {
                thing.name.eq_ignore_ascii_case(n) || thing.name.split_once(" (").is_some_and(|(base, _)| base.eq_ignore_ascii_case(n))
            })
    });
    let Some(thing) = found.next() else {
        return Err(err(code::INVALID_PARAMS, "No such thing in this scope"));
    };
    if found.next().is_some() {
        return Err(err(code::INVALID_PARAMS, "Several things have that name. Give a tag address"));
    }
    let parts: Vec<_> = thing
        .parts
        .iter()
        .map(|(part, ids)| {
            let tags: Vec<_> = ids
                .iter()
                .map(|&id| {
                    json!({
                        "address": book.addresses[id],
                        "owners": book.owners[id],
                        "link": *part == Part::Links,
                    })
                })
                .collect();
            json!({"name": part.label(), "count": tags.len(), "tags": tags})
        })
        .collect();
    Ok(json!({
        "address": book.addresses[thing.root], "name": thing.name,
        "kind": thing.kind.label(), "scope": scope, "incomplete": book.incomplete,
        "parts": parts,
    }))
}
