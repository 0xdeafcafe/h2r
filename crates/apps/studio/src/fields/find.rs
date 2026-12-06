//! The field panel's search and **Changed only**
//! (docs/apps/studio/tag-editing.md, "Finding a field"): which fields a
//! query's words name, over every element of every list from the element
//! shown, and the budget that stops the walk. [`crate::ui::tags`] draws
//! the hits in the filter's place; `tag.find` and `tag.view`'s `search`
//! and `changed` serve them.

use std::sync::Arc;

use map::TagId;
use serde_json::Value;

use crate::app::TagDoc;
use crate::app::tag_api::{self, ElementStep};
use crate::fields::row::{self, Context, Link, Row};
use crate::play::issues::IssueIndex;
use tags::registry::{Field, Kind, Layout};

/// List elements the walk enters, at most.
pub const MAX_ELEMENTS: usize = 5_000;
/// Lists below the element shown the walk enters, at most.
pub const MAX_DEPTH: usize = 12;
/// What the panel prints when the budget stops the search.
pub const BUDGET: &str = "Search stopped after 5,000 list items. Open a list and search there.";

/// One field the search or **Changed only** found.
pub struct Hit {
    /// The field's `tag.fields` row, as the panel draws it in its own
    /// element (its `path` is from the tag's root).
    pub row: Value,
    /// The crumbs from the tag to the hit's element, as drawn.
    pub breadcrumbs: Vec<String>,
    /// The text the query's words matched (the label for an empty query
    /// and in **Changed only**).
    pub matched: String,
    /// What the words matched: [`On::Label`] for an empty query.
    pub on: On,
    /// The field's value as the hit list draws it ([`value_text`]).
    pub value: String,
}

/// Which of a field's texts held the query's words, best first: the
/// command bar ranks hits by it ([`rank`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum On {
    /// The label alone, word for word.
    Exact,
    /// The label (in words) alone.
    Label,
    /// The field's name or its path from the root alone.
    Name,
    /// The value text alone.
    Value,
    /// The description, the type words or the choice and switch names.
    Text,
    /// The words split across those.
    Spread,
}

impl On {
    /// The id `tag.find` and `command.list` report.
    pub fn id(self) -> &'static str {
        match self {
            On::Exact | On::Label => "label",
            On::Name => "name",
            On::Value => "value",
            On::Text => "text",
            On::Spread => "spread",
        }
    }
}

/// A query to the walk: its lowercase words, and whether it names
/// values only (it began with `=`).
struct Query {
    words: Vec<String>,
    values: bool,
}

impl Query {
    fn parse(text: &str) -> Query {
        let text = text.trim_start();
        let (values, text) = match text.strip_prefix('=') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        Query {
            words: text.split_whitespace().map(str::to_ascii_lowercase).collect(),
            values,
        }
    }
}

/// Hits best first ([`On`]), the walk's order kept within a class.
pub fn rank(hits: &mut [Hit]) {
    hits.sort_by_key(|h| h.on);
}

/// What a search found: the hits in the panel's order (fields in offset
/// order, lists in order, elements in order), and whether the walk
/// stopped at the budget.
pub struct Found {
    pub hits: Vec<Hit>,
    pub truncated: bool,
    /// The budget's sentence, when the walk stopped.
    pub why: Option<&'static str>,
}

impl Found {
    fn empty() -> Found {
        Found {
            hits: Vec::new(),
            truncated: false,
            why: None,
        }
    }
}

/// The fields of `tag` that `query`'s words name — or, `changed_only`,
/// that differ from the loaded file — walking every element of every
/// list from the element at `path` (the root when empty), to
/// [`MAX_DEPTH`] lists below it and [`MAX_ELEMENTS`] elements. `unnamed`
/// leaves the unnamed rows out. A `path` that names no element of the
/// tag is an error.
pub fn find(
    doc: &TagDoc,
    tag: TagId,
    path: &str,
    link: Link,
    issues: &IssueIndex,
    query: &str,
    changed_only: bool,
    unnamed: bool,
) -> Result<Found, String> {
    let mut steps = tag_api::element_steps(doc, tag, path)?;
    Ok(find_from(
        doc,
        tag,
        &mut steps,
        link,
        issues,
        query,
        changed_only,
        unnamed,
    ))
}

/// [`find`] over the element the caller already stepped to: the Tags
/// tool's shown element. `steps` is the element's path from the root
/// (empty for it); the walk fills it further as it descends.
pub fn find_from(
    doc: &TagDoc,
    tag: TagId,
    steps: &mut Vec<ElementStep>,
    link: Link,
    issues: &IssueIndex,
    query: &str,
    changed_only: bool,
    unnamed: bool,
) -> Found {
    let Some(t) = doc.tag(tag) else {
        return Found::empty();
    };
    let Some(root) = doc.layout(tag) else {
        return Found::empty();
    };
    let (at, layout) = match steps.last() {
        Some(s) => (s.at, s.layout.clone()),
        None => (t.address, root.clone()),
    };
    let prefix = steps.iter().fold(String::new(), |acc, s| {
        format!("{}{}[{}].", acc, s.field.name, s.index)
    });
    let mut walk = Walk {
        doc,
        tag,
        link,
        issues,
        query: Query::parse(query),
        changed_only,
        unnamed,
        hits: Vec::new(),
        elements: 0,
        truncated: false,
    };
    walk.element(at, &layout, &prefix, steps, 0);
    let why = walk.truncated.then_some(BUDGET);
    Found {
        hits: walk.hits,
        truncated: walk.truncated,
        why,
    }
}

/// The walk: an element's rows, then each list's elements.
struct Walk<'a> {
    doc: &'a TagDoc,
    tag: TagId,
    link: Link,
    issues: &'a IssueIndex,
    query: Query,
    changed_only: bool,
    unnamed: bool,
    hits: Vec<Hit>,
    /// List elements entered.
    elements: usize,
    truncated: bool,
}

impl Walk<'_> {
    fn element(
        &mut self,
        at: u32,
        layout: &Arc<Layout>,
        prefix: &str,
        steps: &mut Vec<ElementStep>,
        depth: usize,
    ) {
        let cx = Context {
            link: self.link,
            issues: self.issues,
            prefix,
        };
        for r in row::rows(self.doc, self.tag, at, layout, &cx) {
            let value = value_text(self.doc, self.tag, at, &r);
            if let Some((on, matched)) = self
                .match_of(&r, &value)
                .filter(|_| self.unnamed || r.field.named)
                .filter(|_| !self.changed_only || r.edited)
            {
                self.hits.push(Hit {
                    on,
                    value,
                    breadcrumbs: row::breadcrumbs(self.doc, self.tag, steps)
                        .into_iter()
                        .map(|(text, _)| text)
                        .collect(),
                    row: r.json(self.doc, self.tag, at),
                    matched,
                });
            }
            if let (Kind::Block(child), Some(list)) = (&r.field.kind, r.list) {
                self.list(r.field, child, list, prefix, steps, depth);
            }
        }
    }

    /// One list's elements, in order, until the budget.
    fn list(
        &mut self,
        field: &Field,
        child: &Arc<Layout>,
        list: row::List,
        prefix: &str,
        steps: &mut Vec<ElementStep>,
        depth: usize,
    ) {
        if depth >= MAX_DEPTH {
            return;
        }
        for i in 0..list.count {
            if self.elements >= MAX_ELEMENTS {
                self.truncated = true;
                return;
            }
            self.elements += 1;
            let at = list.address + i * child.size;
            let step = if prefix.is_empty() {
                format!("{}[{i}]", field.name)
            } else {
                format!("{prefix}{}[{i}]", field.name)
            };
            steps.push(ElementStep {
                field: field.clone(),
                index: i,
                at,
                layout: child.clone(),
                path: step.clone(),
            });
            let inner = format!("{step}.");
            self.element(at, child, &inner, steps, depth + 1);
            steps.pop();
        }
    }

    /// Whether every word of the query is in the row's candidates, and
    /// the best candidate that alone holds them all (the label when the
    /// words are split across candidates) with its class. An empty query
    /// matches every field, by its label; an `=` query matches the value
    /// text only.
    fn match_of(&self, r: &Row, value: &str) -> Option<(On, String)> {
        let candidates = if self.query.values {
            vec![(On::Value, value.to_owned())]
        } else {
            self.candidates(r, value)
        };
        match_words(&self.query.words, &r.label, &candidates)
    }

    /// The texts a query's words are matched against, in order: the
    /// label, the name and path, the description, the type words, the
    /// choice and switch names, and the value text (for a reference, the
    /// referenced tag's row text).
    fn candidates(&self, r: &Row, value: &str) -> Vec<(On, String)> {
        let mut out = vec![
            (On::Label, r.label.clone()),
            (On::Name, r.field.name.clone()),
            (On::Name, r.path.clone()),
        ];
        if let Some(doc) = &r.field.doc {
            out.push((On::Text, doc.clone()));
        }
        out.push((On::Text, r.type_words.to_owned()));
        let names = match &r.field.kind {
            Kind::Enum { values, .. } => values.as_slice(),
            Kind::Flags { bits, .. } => bits.as_slice(),
            _ => &[],
        };
        out.extend(names.iter().filter(|n| row::is_name(n)).map(|n| (On::Text, n.clone())));
        if !value.is_empty() {
            out.push((On::Value, value.to_owned()));
        }
        out
    }
}

/// [`Walk::match_of`] over given candidates: `None` unless every word is
/// in one candidate or another; else the best class whose candidate
/// alone holds every word (a label equal to the whole query is
/// [`On::Exact`]), or [`On::Spread`] with the label.
fn match_words(words: &[String], label: &str, candidates: &[(On, String)]) -> Option<(On, String)> {
    if words.is_empty() {
        return Some((On::Label, label.to_owned()));
    }
    let lowered: Vec<String> = candidates.iter().map(|(_, c)| c.to_ascii_lowercase()).collect();
    if !words.iter().all(|w| lowered.iter().any(|t| t.contains(w.as_str()))) {
        return None;
    }
    let whole = words.join(" ");
    candidates
        .iter()
        .zip(lowered.iter())
        .filter(|(_, t)| words.iter().all(|w| t.contains(w.as_str())))
        .map(|((on, c), t)| {
            let on = if *on == On::Label && *t == whole { On::Exact } else { *on };
            (on, c.clone())
        })
        .min_by_key(|(on, _)| *on)
        .or_else(|| Some((On::Spread, label.to_owned())))
}

/// A row's value as text, as the hit list draws it: the row's summary
/// (a choice, switches, a referenced tag, a list's or data's size), else
/// a number or a string id; empty for padding and BSP bytes.
pub fn value_text(doc: &TagDoc, tag: TagId, at: u32, r: &Row) -> String {
    if let Some(s) = &r.summary {
        return s.clone();
    }
    if matches!(r.field.kind, Kind::Pad { .. } | Kind::Bsp | Kind::Block(_) | Kind::Data) {
        return String::new();
    }
    let float = matches!(r.field.kind, Kind::Float { .. });
    let one = |v: &Value| match v {
        Value::Number(n) if float => n.as_f64().map_or_else(String::new, |f| (f as f32).to_string()),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    };
    match tag_api::value(doc, tag, at, r.field) {
        Value::Array(items) => items.iter().map(one).collect::<Vec<_>>().join(", "),
        v => one(&v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(q: &str) -> Vec<String> {
        Query::parse(q).words
    }

    fn cands() -> Vec<(On, String)> {
        vec![
            (On::Label, "Rounds per second".into()),
            (On::Name, "rounds_per_second".into()),
            (On::Name, "barrels[0].rounds_per_second".into()),
            (On::Text, "Decimal number".into()),
            (On::Value, "7.5".into()),
        ]
    }

    #[test]
    fn a_match_names_its_best_class() {
        let c = cands();
        let on = |q: &str| match_words(&words(q), "Rounds per second", &c).map(|(on, _)| on);
        assert_eq!(on("rounds per second"), Some(On::Exact));
        assert_eq!(on("rounds"), Some(On::Label));
        assert_eq!(on("barrels"), Some(On::Name));
        assert_eq!(on("7.5"), Some(On::Value));
        assert_eq!(on("decimal"), Some(On::Text));
        assert_eq!(on("barrels 7.5"), Some(On::Spread));
        assert_eq!(on("shield"), None);
        assert_eq!(on(""), Some(On::Label));
    }

    #[test]
    fn an_equals_query_names_values_only() {
        let q = Query::parse("  = Auto  ");
        assert!(q.values);
        assert_eq!(q.words, ["auto"]);
        assert!(!Query::parse("auto").values);
    }
}
