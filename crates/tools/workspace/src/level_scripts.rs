//! The scripts of a level document (docs/tools/scenario-edit/level-document.md,
//! "The scripts"): the map's own scripts the author changed, by their source.
//!
//! [`said`] says what took a map's tables to those the editor compiled, and
//! [`compile`] makes them again. The editor calls both, the build of a
//! package the second, and neither side has the game's executable when it
//! compiles: how a function is called comes from the map's own scripts
//! ([`Catalog::offilter(|_| ty == AI)map`]) and, for the ones they do not show, from the
//! document. [`said`] gives out the tables its document makes with it, and
//! the editor goes on with those. So the editor has what the build makes,
//! however many compiles it took, and a change the build could not make is an
//! error where it is made.
use std::io::{Read, Seek};

use content::level_doc::scripts::{CallDoc, DefineDoc, GLOBAL, SCRIPT, ScriptsDoc, kept_lines, source_hash};
pub use hs::table_writes::Writes;
use hs::table_writes::writes;
use hs::{Catalog, Datum, Expression, Item, ItemSource, Literal, Options, Scenario, Signature};

/// The word for a thing of the level: a script type's name and the thing's.
pub type Find<'a> = &'a dyn Fn(&str, &str) -> Option<u32>;

fn kind(item: Item) -> &'static str {
    match item {
        Item::Global(_) => GLOBAL,
        Item::Script(_) => SCRIPT,
    }
}

fn root(tables: &Scenario, item: Item) -> Option<Datum> {
    match item {
        Item::Global(i) => tables.globals().get(i).map(hs::Global::root),
        Item::Script(i) => tables.scripts().get(i).map(hs::Script::root),
    }
}

fn definitions(tables: &Scenario, catalog: &Catalog) -> Result<Vec<ItemSource>, String> {
    tables
        .decompile_each(catalog)
        .map_err(|e| format!("the map's scripts do not read: {e}"))
}

fn named<'d>(all: &'d [ItemSource], what: &str, name: &str) -> Option<&'d ItemSource> {
    all.iter().find(|d| kind(d.item) == what && d.name == name)
}

/// What the map's own scripts show of the game's functions.
fn shown(was: &Scenario) -> Result<Catalog, String> {
    Catalog::of_map(was).map_err(|e| format!("the map's scripts do not read: {e}"))
}

fn call(known: &Signature, catalog: &Catalog) -> Result<CallDoc, String> {
    let name = |t: &u16| catalog.type_name(*t).map(str::to_owned).map_err(|e| e.to_string());
    Ok(CallDoc {
        index: known.index,
        name: known.name.clone(),
        returns: name(&known.returns)?,
        takes: known.takes.as_ref().map(|t| t.iter().map(name).collect()).transpose()?,
    })
}

fn signature(call: &CallDoc, catalog: &Catalog) -> Result<Signature, String> {
    let index = |name: &String| {
        let at = catalog.types().iter().position(|t| t == name);
        at.map(|i| i as u16)
            .ok_or_else(|| format!("{}: {name:?} is not a type of a script", call.name))
    };
    Ok(Signature {
        index: call.index,
        name: call.name.clone(),
        returns: index(&call.returns)?,
        takes: call.takes.as_ref().map(|t| t.iter().map(index).collect()).transpose()?,
    })
}

/// The type of a name of the AI: a squad, a group of them or a start.
const AI: &str = "ai";

/// The starting locations of squads the map's own scripts name: the squad's
/// place, what a script calls the location after the squad's name, and the
/// word for it. Its own name is nowhere else that is read, so this is how one
/// is known again once its squad has another name.
fn squad_starts(was: &Scenario, own: &[ItemSource], catalog: &Catalog) -> Vec<(u32, String, u32)> {
    let start = |token: &hs::Token| {
        let Expression::Atom { source_type, literal: Literal::Symbol { bits, spelling, .. }, .. } = was.expression(token.datum).ok()? else {
            return None;
        };
        let is_start = bits != u32::MAX && bits >> 30 == 3 && catalog.type_name(source_type).is_ok_and(|t| t == AI);
        let (_, start) = spelling.split_once('/').filter(|_| is_start)?;
        Some(((bits >> 16) & 0x3fff, start.to_owned(), bits))
    };
    own.iter().flat_map(|d| &d.tokens).filter_map(start).collect()
}

/// What took the map's own tables `was` to `now`, and the tables that makes;
/// none and `was` when nothing did. `catalog` has the executable's functions,
/// with the names `now` calls them by. An error says which script a package
/// can't have, and why.
pub fn said(
    was: &Scenario,
    now: &Scenario,
    catalog: &Catalog,
    find: Find<'_>,
) -> Result<(Option<ScriptsDoc>, Scenario), String> {
    let own = definitions(was, catalog)?;
    let sources: Vec<&str> = own.iter().map(|d| d.source.as_str()).collect();
    let differs = |a: Datum, b: Datum| {
        hs::first_difference(was, a, now, b).map(|d| d.is_some()).map_err(|e| e.to_string())
    };
    let mut doc = ScriptsDoc::default();
    let mut changed = Vec::new();
    // No edit moves a definition or takes one out, so one is the map's own
    // that is at its place, whatever either is called.
    for d in &definitions(now, catalog)? {
        let Some(at) = root(now, d.item) else { continue };
        let before = own.iter().find(|o| o.item == d.item);
        if let Some(b) = before
            && b.source == d.source
            && let Some(was_at) = root(was, b.item)
            && !differs(was_at, at)?
        {
            continue;
        }
        changed.push(at);
        doc.defines.push(DefineDoc {
            kind: kind(d.item).to_owned(),
            name: d.name.clone(),
            was: before.map(|b| source_hash(&b.source)),
            from: before.filter(|b| b.name != d.name).map(|b| b.name.clone()),
            kept: kept_lines(&d.source, before.map(|b| b.source.as_str()), &sources),
            source: d.source.clone(),
        });
    }
    if changed.is_empty() {
        return Ok((None, was.clone()));
    }
    let shown = shown(was)?;
    let called = now.reached_builtins(changed).map_err(|e| e.to_string())?;
    for index in called {
        let known = catalog.signature(index).ok_or_else(|| format!("function {index} has no name"))?;
        if shown.signature(index).as_ref() != Some(&known) {
            doc.calls.push(call(&known, catalog)?);
        }
    }
    let made = compile(was, &doc, find)?;
    let again = definitions(&made, catalog)?;
    let lost = |d: &&DefineDoc| named(&again, &d.kind, &d.name).is_none_or(|a| a.source != d.source);
    if let Some(d) = doc.defines.iter().find(lost) {
        return Err(format!("the {} {} does not read back as it is written", d.kind, d.name));
    }
    Ok((Some(doc), made))
}

/// The map's own tables `was` with the scripts of `doc`. Nothing is made
/// unless all of them compile.
pub fn compile(was: &Scenario, doc: &ScriptsDoc, find: Find<'_>) -> Result<Scenario, String> {
    let mut catalog = shown(was)?;
    let own = definitions(was, &catalog)?;
    // One the level calls something else leaves its name to another.
    let lets_go = |what: &str, name: &str| doc.defines.iter().any(|d| d.kind == what && d.from.as_deref() == Some(name));
    for d in &doc.defines {
        let (what, name) = (&d.kind, &d.name);
        match (&d.was, named(&own, what, d.from.as_ref().unwrap_or(name))) {
            (Some(hash), Some(o)) if *hash != source_hash(&o.source) => {
                return Err(format!("the map's {what} {name} is not the one the level was edited over"));
            }
            (Some(_), None) => return Err(format!("the map has no {what} {name}, which the level changes")),
            (None, Some(_)) if !lets_go(what, name) => return Err(format!("the map has a {what} {name} already, and the level adds one")),
            _ => {}
        }
    }
    for c in &doc.calls {
        catalog.teach(&signature(c, &catalog)?).map_err(|e| e.to_string())?;
    }
    let starts = squad_starts(was, &own, &catalog);
    let start = |ty: &str, name: &str| {
        let (squad, start) = name.split_once('/').filter(|_| ty == "ai")?;
        let squad = find(ty, squad).filter(|word| word >> 30 == 0)?;
        starts.iter().find(|(of, called, _)| *of == squad && called.eq_ignore_ascii_case(start)).map(|(.., word)| *word)
    };
    let was = &with_names(was, &own, doc)?;
    let source = doc.source();
    let resolve = |_: u16, ty: &str, token: &[u8]| {
        let name = std::str::from_utf8(token).ok()?;
        find(ty, name).or_else(|| start(ty, name))
    };
    let options = Options {
        resolve: Some(&resolve),
        ..Options::default()
    };
    match hs::compile(was, &catalog, &source, &options) {
        Ok(made) => Ok(made.scenario),
        Err(messages) => Err(why_not(doc, &messages)),
    }
}

/// The map's own tables with the names the level gave them. One takes a name
/// another has only once that one has let it go, and of some that wait for
/// each other's one is first put aside under a name of nobody's.
fn with_names(was: &Scenario, own: &[ItemSource], doc: &ScriptsDoc) -> Result<Scenario, String> {
    let mut out = was.clone();
    let known = |d: &DefineDoc| {
        let o = d.from.as_ref().and_then(|from| named(own, &d.kind, from));
        o.ok_or_else(|| format!("the map has no {} for {}, which the level gives another name", d.kind, d.name))
    };
    let mut left: Vec<&DefineDoc> = doc.defines.iter().filter(|d| d.from.is_some()).collect();
    let mut aside = Vec::new();
    while !left.is_empty() {
        let before = left.len();
        let mut why = String::new();
        let mut refused = Vec::new();
        for d in left {
            let o = known(d)?;
            match out.with_definition_named(o.item, &d.name) {
                Ok((next, _)) => out = next,
                Err(e) => {
                    why = format!("the {} {} can't be called {}: {e}", d.kind, o.name, d.name);
                    refused.push(d);
                }
            }
        }
        if refused.len() == before {
            let Some(d) = refused.iter().find(|d| !aside.contains(&(&d.kind, &d.name))) else { return Err(why) };
            aside.push((&d.kind, &d.name));
            let item = known(d)?.item;
            let is_free = |name: &String| out.name_refusal(matches!(item, Item::Global(_)), name).is_none();
            let spare = (0..).map(|n| format!("aside_{n}")).find(is_free).expect("the names have no end");
            out = out.with_definition_named(item, &spare).map_err(|e| e.to_string())?.0;
        }
        left = refused;
    }
    Ok(out)
}

/// Why `doc` does not compile: its first problem, and how many more.
fn why_not(doc: &ScriptsDoc, messages: &[hs::Message]) -> String {
    let Some(m) = messages.first() else {
        return "the level's scripts do not compile".to_owned();
    };
    let more = match messages.len() - 1 {
        0 => String::new(),
        n => format!(", and {n} more"),
    };
    match doc.at_line(m.line) {
        Some((d, line)) => format!("the {} {} does not compile: {} in {line}{more}", d.kind, d.name, m.text),
        None => format!("the level's scripts do not compile: {}{more}", m.text),
    }
}

/// What a save of `map` writes for `doc`: how an editor that opens the map
/// lays the package's scripts over it.
pub fn lay<R: Read + Seek>(map: &mut map::Map<R>, doc: &ScriptsDoc, find: Find<'_>) -> Result<Writes, String> {
    let read = |e: hs::Error| format!("the map's scripts do not read: {e}");
    let (base, header) = Scenario::read_header(map).map_err(read)?;
    let was = Scenario::read(map).map_err(read)?;
    let now = compile(&was, doc, find)?;
    writes(&header, base, &was, &now).map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "level_scripts_tests.rs"]
mod tests;
