//! One complete Library owner, independently of the visible filters.
use super::{App, MethodDef, P, Reply, code, def, err, index_of, json, m};
use crate::app::graph::objects::Part;
use crate::app::frame::LibraryScope;

pub(super) const METHOD: MethodDef = def(
    m::LIBRARY_OBJECT,
    "One Library object by address or exact name, with its parts. Shared rows count their owners. Other objects are links. The default scope is the open level, or all levels with none open. Set show to reveal it in Objects without opening its tag or changing the level.",
    r#"{"address?":"string","name?":"string","scope?":"scenario|all","show?":"boolean"}"#,
    r#"{"address":"string","name":"string","kind":"string","scope":"string","incomplete":"boolean","parts":"[{name,count,tags:[{address,owners,link}]}]"}"#,
    r#"{"address":"tag:weap:objects\\weapons\\rifle","scope":"all"}"#,
);

pub(super) fn read(app: &mut App, p: &P) -> Reply {
    let address = p.opt_str("address")?;
    let name = p.opt_str("name")?;
    let show = p.bool("show")?;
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
        .library_objects(index, true)
        .map_err(|why| err(code::REFUSED, why))?
        .ok_or_else(|| err(code::NOT_YET, "Reading tag references"))?;
    let mut found = book.objects.iter().filter(|object| {
        address.is_some_and(|a| a == book.addresses[object.root])
            || name.is_some_and(|n| {
                object.name.eq_ignore_ascii_case(n) || object.name.split_once(" (").is_some_and(|(base, _)| base.eq_ignore_ascii_case(n))
            })
    });
    let Some(object) = found.next() else {
        return Err(err(code::INVALID_PARAMS, "No such object in this scope"));
    };
    let others: Vec<&str> = found.map(|other| book.addresses[other.root].as_str()).collect();
    if !others.is_empty() {
        let first = book.addresses[object.root].as_str();
        return Err(err(code::INVALID_PARAMS, format!("Several objects have that name. Give the address of one: {first}, {}", others.join(", "))));
    }
    if show {
        let scope = if scope == "all" { LibraryScope::Everything } else { LibraryScope::Scenario };
        app.show_library(Some(scope));
        app.frame.tags_show_all = true;
        app.frame.tags_home.objects = true;
        app.frame.tags_home.show_object = Some(book.addresses[object.root].clone());
    }
    let parts: Vec<_> = object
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
        "address": book.addresses[object.root], "name": object.name,
        "kind": object.kind.label(), "scope": scope, "incomplete": book.incomplete,
        "parts": parts,
    }))
}
