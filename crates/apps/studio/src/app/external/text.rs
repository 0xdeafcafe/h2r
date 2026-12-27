//! A level's HaloScript as one text (docs/apps/studio/guide/editor-guide.md,
//! "Scripts in VS Code and Zed"): what is written for an outside editor, the
//! context it is checked against, and which of its definitions differ from
//! the level's when it comes back. The native build keeps it as a file it
//! follows (`super::WorkingCopy`); in the browser it is a download and a file
//! that is picked (`app/browser/scripts.rs`).

use std::collections::{BTreeMap, BTreeSet};

use hs::ide::{self, Context, DefItem};
use hs::{Expression, GlobalIndex, Item, Literal, NameFrom};

use crate::app::scripts::Loaded;

/// Which definitions of a working copy differ from the map's, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// In both, with other tokens (layout and comments aside).
    pub changed: Vec<String>,
    /// Only in the working copy.
    pub added: Vec<String>,
    /// Only in the map.
    pub removed: Vec<String>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.added.is_empty() && self.removed.is_empty()
    }

    pub fn count(&self) -> usize {
        self.changed.len() + self.added.len() + self.removed.len()
    }

    /// `main and helper edited, intro added`.
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        for (names, what) in [
            (&self.changed, "edited"),
            (&self.added, "added"),
            (&self.removed, "removed"),
        ] {
            if !names.is_empty() {
                parts.push(format!("{} {what}", names.join(", ")));
            }
        }
        parts.join("; ")
    }
}

/// A map's name as a file name: letters, digits, `-`, `_` and `.`.
pub fn file_stem(map: &str) -> String {
    let s: String = map
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
        .collect();
    if s.is_empty() || s.starts_with('.') { format!("map{s}") } else { s }
}

/// What follows the map's name on the first line of [`working_text`].
const HEAD: &str = ": the map's scripts";

/// The map whose scripts [`working_text`] wrote `text` for, while its first
/// line still says.
pub fn written_of(text: &str) -> Option<&str> {
    let (map, _) = text.lines().next()?.strip_prefix("; ")?.split_once(HEAD)?;
    Some(map)
}

/// The working copy's text: a line saying what it is, then every global
/// and script as the Scripts tab shows it, a blank line between.
pub fn working_text(l: &Loaded) -> String {
    let mut out = format!("; {}{HEAD}, decompiled by ick. A save comes back to ick; the map keeps no comments or layout.\n", l.map);
    for e in &l.entries {
        out.push('\n');
        out.push_str(&e.source.source);
    }
    out
}

/// The context `h2 hs lsp` checks the working copy against: the
/// executable's types, script kinds and builtins (named as the Scripts tab
/// names them), the game globals the scripts name, and the scenario's
/// object names, trigger volumes and the other names the scripts spell.
pub fn context(l: &Loaded, scenario: Option<&scenario_edit::Scenario>) -> Context {
    use hs::casts::types::{OBJECT_NAME, SCENERY_NAME};
    let catalog = &l.catalog;
    let ty = |t: u16| catalog.type_name(t).unwrap_or("?").to_owned();
    let doc = l.doc.as_ref().and_then(|(_, d)| d.as_ref().ok());
    let builtins = (0..l.naming.len())
        .filter_map(|i| {
            let f = catalog.function(i as u16).ok()?;
            let name = l.naming.name(i).map(str::to_owned);
            let from = l.naming.from(i);
            let described = match from {
                Some(NameFrom::Doc(d)) => doc.and_then(|doc| doc.functions.get(d)),
                _ => name
                    .as_deref()
                    .and_then(|n| doc.and_then(|doc| doc.functions.iter().find(|e| e.name == n))),
            };
            Some(ide::BuiltinInfo {
                index: i as u32,
                name,
                returns: ty(f.return_type()),
                parameters: f.parameters().iter().map(|&p| ty(p)).collect(),
                own_arguments: f.flags() & 2 != 0,
                usage: f.usage().map(str::to_owned),
                doc: described.map(|e| e.description.clone()).filter(|d| !d.is_empty()),
                from: from.map(|f| match f {
                    NameFrom::Map => "map".to_owned(),
                    NameFrom::Doc(_) => "doc".to_owned(),
                }),
            })
        })
        .collect();
    let object_types: Vec<String> = (OBJECT_NAME..=SCENERY_NAME)
        .filter_map(|t| catalog.type_name(t).ok().map(str::to_owned))
        .collect();
    let mut names: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut externals: BTreeMap<String, String> = BTreeMap::new();
    for e in &l.entries {
        for t in e.source.tokens.iter().filter(|t| !t.head) {
            match l.tables.expression(t.datum) {
                Ok(Expression::Global {
                    index: GlobalIndex::External(_),
                    name,
                    result_type,
                }) => {
                    externals.insert(name.to_owned(), ty(result_type));
                }
                Ok(Expression::Atom {
                    source_type,
                    literal: Literal::Symbol { spelling, .. },
                    ..
                }) => {
                    let key = if (OBJECT_NAME..=SCENERY_NAME).contains(&source_type) {
                        "object_name".to_owned()
                    } else {
                        ty(source_type)
                    };
                    names.entry(key).or_default().insert(spelling.to_owned());
                }
                _ => {}
            }
        }
    }
    if let Some(s) = scenario {
        let objects = names.entry("object_name".to_owned()).or_default();
        objects.extend((0..s.names.len()).filter_map(|i| s.names.name(i).map(str::to_owned)));
        let volumes = names.entry("trigger_volume".to_owned()).or_default();
        volumes.extend(s.volumes.triggers.iter().filter_map(|v| v.name.clone()));
        let ai = s.script_names().into_iter().filter(|r| {
            matches!(r.kind, scenario_edit::NameKind::Squad | scenario_edit::NameKind::SquadGroup)
        });
        names.entry("ai".to_owned()).or_default().extend(ai.map(|r| r.name));
    }
    let kinds = catalog.script_kinds();
    Context {
        version: ide::CONTEXT_VERSION,
        map: l.map.clone(),
        types: catalog.types().to_vec(),
        script_kinds: kinds.to_vec(),
        typed_kinds: kinds
            .iter()
            .enumerate()
            .filter(|(i, _)| hs::script_kind_has_type(*i as u16))
            .map(|(_, k)| k.clone())
            .collect(),
        builtins,
        external_globals: externals
            .into_iter()
            .map(|(name, type_name)| ide::NamedType { name, type_name })
            .collect(),
        object_types,
        names: names.into_iter().map(|(k, v)| (k, v.into_iter().collect())).collect(),
    }
}

/// Which definitions of `text` differ from the map's.
pub fn changes(l: &Loaded, text: &str, ctx: &Context) -> Changes {
    let theirs = ide::definitions(text, ctx);
    let item = |i: Item| match i {
        Item::Global(_) => DefItem::Global,
        Item::Script(_) => DefItem::Script,
    };
    let mut out = Changes::default();
    for e in &l.entries {
        match theirs
            .iter()
            .find(|d| d.item == item(e.source.item) && d.name == e.source.name)
        {
            None => out.removed.push(e.source.name.clone()),
            Some(d) if ide::normalise(&d.text) != ide::normalise(&e.source.source) => {
                out.changed.push(e.source.name.clone())
            }
            Some(_) => {}
        }
    }
    for d in &theirs {
        if !l
            .entries
            .iter()
            .any(|e| item(e.source.item) == d.item && e.source.name == d.name)
        {
            out.added.push(d.name.clone());
        }
    }
    out
}

/// The definitions of `text` that `changes` says were changed or added, as
/// source to compile: the ones it holds unchanged are left out, so their
/// nodes are not touched.
pub fn edits(text: &str, ctx: &Context, changes: &Changes) -> String {
    let wanted: Vec<&String> = changes.changed.iter().chain(&changes.added).collect();
    let changed = ide::definitions(text, ctx).into_iter().filter(|d| wanted.contains(&&d.name)).map(|d| d.text);
    changed.collect::<Vec<_>>().join("\n")
}
