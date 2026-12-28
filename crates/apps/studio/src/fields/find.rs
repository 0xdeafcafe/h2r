//! The field panel's search and **Changed only**
//! (docs/apps/studio/tag-editing.md, "Finding a field"): which fields a
//! query's words name, over every element of every list from the element
//! shown, and the budget that stops the walk. `tag.view`'s `search` and
//! `changed`, the command pane and `tag.colours` serve [`find`].
//!
//! The tag page's search (`ui/screens/tag/find.rs`) asks three things apart:
//! [`Schema`], the names of every field of every layout once, with where
//! each lives and how many elements hold it (complete on any tag);
//! [`ValueWalk`], the values, walked a budget at a time with its frontier
//! (`searched` of `total`) and continued until the last element; and
//! [`changed`], the tag's change records, not a walk.

use std::sync::Arc;

use map::TagId;
use serde_json::Value;

use crate::app::TagDoc;
use crate::app::tag_changes::Record;
use crate::app::tag_api::{self, ElementStep};
use crate::fields::row::{self, Context, Link, Row};
use crate::play::issues::IssueIndex;
use tags::registry::{Field, Hint, Kind, Layout};

/// List elements the walk enters, at most.
pub const MAX_ELEMENTS: usize = 5_000;
/// Lists below the element shown the walk enters, at most.
pub const MAX_DEPTH: usize = 12;
/// What the panel prints when the budget stops the search.
pub const BUDGET: &str = "Search stopped after 5,000 list items. Open a list and search there.";

/// One field the search or **Changed only** found.
#[derive(Clone, Debug)]
pub struct Hit {
    /// The field's `tag.data` row, as the panel draws it in its own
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
/// command pane ranks hits by it ([`rank`]).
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

/// People search for the firing spread, the tag's fields name its angles
/// and errors. Keep the results attached to the fields the weapon stores.
fn weapon_search(doc: &TagDoc, tag: TagId, field: &str) -> Option<&'static str> {
    let keyword = match field {
        "minimum_error" | "error_angle" | "dual_minimum_error" | "dual_error_angle_min"
        | "dual_error_angle_max" | "distribution_angle" => "spread",
        "autoaim_angle" | "magnetism_angle" | "aim_magnetism_angle" | "deviation_angle" => "spread aim assist",
        _ => return None,
    };
    doc.tag(tag).filter(|tag| tag.group.0 == *b"weap").map(|_| keyword)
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
        if let Some(name) = weapon_search(self.doc, self.tag, &r.field.name) {
            out.push((On::Text, name.to_owned()));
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
    let angle = row::is_angle(r.field);
    let one = |v: &Value| match v {
        Value::Number(n) if angle => format!("{n}\u{b0}"),
        Value::Number(n) if float => n.as_f64().map_or_else(String::new, |f| (f as f32).to_string()),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    };
    let value = tag_api::value(doc, tag, at, r.field);
    // As the form shows them: angles in degrees, two ends as a range.
    let value = if angle { row::degrees_json(&value) } else { value };
    let ends = matches!(r.field.kind, Kind::Float { count: 2, hint: Hint::Angle | Hint::Bounds });
    match value {
        Value::Array(items) => items.iter().map(one).collect::<Vec<_>>().join(if ends { " to " } else { ", " }),
        v => one(&v),
    }
}

/// The path prefix of the element `steps` end at: empty for the root,
/// else ending in a dot (`parts[1].`).
fn prefix_of(steps: &[ElementStep]) -> String {
    steps
        .iter()
        .fold(String::new(), |acc, s| format!("{}{}[{}].", acc, s.field.name, s.index))
}

/// The element `steps` end at, or the tag's root: its address and layout.
fn scope_element(doc: &TagDoc, tag: TagId, steps: &[ElementStep]) -> Option<(u32, Arc<Layout>)> {
    match steps.last() {
        Some(s) => Some((s.at, s.layout.clone())),
        None => Some((doc.tag(tag)?.address, doc.layout(tag)?.clone())),
    }
}

/// One field of a tag's schema under a scope: every field of every
/// layout once, whatever number of elements hold it.
#[derive(Clone, Debug, PartialEq)]
pub struct SchemaField {
    /// The row's label (`Strip index`).
    pub label: String,
    /// The definition's name.
    pub name: String,
    /// Its path with each list as `[]` (`collision_bsp[].leaves[].strip_index`).
    pub pattern: String,
    /// The lists from the scope to its element, by label (`Collision BSP`,
    /// `Leaves`): the hit's crumbs.
    pub lists: Vec<String>,
    /// The `tag.set` path of the first element's field; none when no
    /// element holds it.
    pub first: Option<String>,
    /// How many elements hold it: 1 for a field of the scope's own element.
    pub elements: usize,
    pub named: bool,
    /// The definition's description, which a query matches too.
    pub doc: Option<String>,
    keyword: Option<&'static str>,
    flag_names: Vec<String>,
}

/// A name search's hit: the field's place in [`Schema::fields`] and what
/// the words matched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NameHit {
    pub at: usize,
    pub on: On,
}

/// The schema of a tag from an element (the search's scope): what
/// **Names** searches. Built once per tag revision and scope; a query only
/// filters it, so a name search is instant and complete on any tag.
#[derive(Clone, Debug, Default)]
pub struct Schema {
    pub fields: Vec<SchemaField>,
}

/// One element of a layout in [`Schema::of`]'s walk: its address, the
/// element of the layer above that holds it, and its index in that list.
struct Inst {
    at: u32,
    parent: u32,
    index: u32,
}

impl Schema {
    /// The schema under the element `steps` end at (the root when empty),
    /// to [`MAX_DEPTH`] lists below it, with each field's element count.
    pub fn of(doc: &TagDoc, tag: TagId, steps: &[ElementStep]) -> Schema {
        let mut out = Schema::default();
        let Some((at, layout)) = scope_element(doc, tag, steps) else {
            return out;
        };
        let base = prefix_of(steps);
        let mut b = SchemaWalk {
            doc,
            tag,
            base: &base,
            layers: vec![vec![Inst { at, parent: 0, index: 0 }]],
            names: vec![String::new()],
            lists: Vec::new(),
        };
        b.layout(&layout, "", &mut out.fields);
        out
    }

    /// The fields `query`'s words name (its label, name, path or
    /// description, or a flag's name), best first and in schema order
    /// within a class.
    /// `unnamed` keeps the fields no definition names. An empty query
    /// names none.
    pub fn find(&self, query: &str, unnamed: bool) -> Vec<NameHit> {
        let q = Query::parse(query);
        if q.words.is_empty() || q.values {
            return Vec::new();
        }
        let flags_query = q.words.join(" ");
        let mut out: Vec<NameHit> = self
            .fields
            .iter()
            .enumerate()
            .filter(|(_, f)| unnamed || f.named)
            .filter_map(|(at, f)| {
                let mut c = vec![(On::Label, f.label.clone()), (On::Name, f.name.clone()), (On::Name, f.pattern.clone())];
                if let Some(d) = &f.doc {
                    c.push((On::Text, d.clone()));
                }
                if let Some(keyword) = f.keyword {
                    c.push((On::Text, keyword.to_owned()));
                }
                let on = match_words(&q.words, &f.label, &c).map(|(on, _)| on);
                let flags = f.flag_names.iter().any(|name| crate::ui::kit::flags::name_matches(name, &flags_query));
                on.or(flags.then_some(On::Text)).map(|on| NameHit { at, on })
            })
            .collect();
        out.sort_by_key(|h| h.on);
        out
    }
}

struct SchemaWalk<'a> {
    doc: &'a TagDoc,
    tag: TagId,
    base: &'a str,
    /// The elements of each layout from the scope down: the scope's own
    /// element first.
    layers: Vec<Vec<Inst>>,
    /// Each layer's list field name (the scope's is empty).
    names: Vec<String>,
    lists: Vec<String>,
}

impl SchemaWalk<'_> {
    fn layout(&mut self, layout: &Layout, pattern: &str, out: &mut Vec<SchemaField>) {
        let depth = self.layers.len() - 1;
        for f in &layout.fields {
            let step = tag_api::step_name(layout, f);
            let held = self.layers[depth].len();
            out.push(SchemaField {
                label: row::label(f),
                name: f.name.clone(),
                pattern: format!("{pattern}{step}"),
                lists: self.lists.clone(),
                first: (held > 0).then(|| format!("{}{step}", self.path_of(depth, 0))),
                elements: held,
                named: f.named,
                doc: f.doc.clone(),
                keyword: weapon_search(self.doc, self.tag, &f.name),
                flag_names: match &f.kind {
                    Kind::Flags { bytes, bits } => bits.iter().enumerate()
                        .take(usize::from(*bytes) * 8)
                        .filter(|(_, name)| row::is_name(name))
                        .map(|(bit, _)| row::bit_text(bits, bit as u32))
                        .collect(),
                    _ => Vec::new(),
                },
            });
            let Kind::Block(child) = &f.kind else { continue };
            if depth >= MAX_DEPTH {
                continue;
            }
            let mut next = Vec::new();
            for (p, inst) in self.layers[depth].iter().enumerate() {
                if let Some((count, first)) = self.doc.block(self.tag, inst.at + f.offset, child) {
                    next.extend((0..count).map(|i| Inst { at: first + i * child.size, parent: p as u32, index: i }));
                }
            }
            self.layers.push(next);
            self.names.push(f.name.clone());
            self.lists.push(row::label(f));
            self.layout(child, &format!("{pattern}{}[].", f.name), out);
            self.lists.pop();
            self.names.pop();
            self.layers.pop();
        }
    }

    /// The path prefix of element `idx` of layer `layer` (`parts[0].`).
    fn path_of(&self, mut layer: usize, mut idx: usize) -> String {
        let mut parts = Vec::new();
        while layer > 0 {
            let inst = &self.layers[layer][idx];
            parts.push(format!("{}[{}].", self.names[layer], inst.index));
            idx = inst.parent as usize;
            layer -= 1;
        }
        parts.reverse();
        format!("{}{}", self.base, parts.concat())
    }
}

/// The list elements under the element at `at`, to [`MAX_DEPTH`] lists
/// below the scope: a [`ValueWalk`]'s `total`.
fn count_elements(doc: &TagDoc, tag: TagId, at: u32, layout: &Layout, depth: usize) -> usize {
    if depth >= MAX_DEPTH {
        return 0;
    }
    let mut n = 0;
    for f in &layout.fields {
        if let Kind::Block(child) = &f.kind
            && let Some((count, first)) = doc.block(tag, at + f.offset, child)
        {
            n += count as usize;
            for i in 0..count {
                n += count_elements(doc, tag, first + i * child.size, child, depth + 1);
            }
        }
    }
    n
}

/// An element being walked: its lists, the one walked and its next
/// element.
#[derive(Clone, Debug)]
struct Frame {
    prefix: String,
    lists: Vec<(Field, Arc<Layout>, row::List)>,
    list: usize,
    next: u32,
}

/// A value search over the elements under a scope, walked a budget of
/// elements at a time ([`Self::step`]) so the page stays responsive and
/// says how far it got: `searched` of `total`, the list it is in, the
/// hits so far. It never stops on its own short of the last element; the
/// page streams a first stretch and then waits for **Continue** or
/// **Search all**.
#[derive(Clone, Debug)]
pub struct ValueWalk {
    tag: TagId,
    words: Vec<String>,
    /// References only (the **Refs** chip).
    refs: bool,
    unnamed: bool,
    /// The scope's steps, then one per element entered.
    steps: Vec<ElementStep>,
    base: usize,
    stack: Vec<Frame>,
    started: bool,
    /// List elements walked.
    pub searched: usize,
    /// List elements under the scope.
    pub total: usize,
    pub hits: Vec<Hit>,
    pub done: bool,
}

impl ValueWalk {
    /// A walk under the element `steps` end at (the root when empty) for
    /// the values holding every word of `query` (a leading `=` is
    /// dropped). `refs` keeps references only, which an empty query lists
    /// all of; else an empty query finds nothing.
    pub fn new(doc: &TagDoc, tag: TagId, steps: Vec<ElementStep>, query: &str, refs: bool, unnamed: bool) -> ValueWalk {
        let total = scope_element(doc, tag, &steps).map_or(0, |(at, l)| count_elements(doc, tag, at, &l, 0));
        let base = steps.len();
        ValueWalk {
            tag,
            words: Query::parse(query).words,
            refs,
            unnamed,
            steps,
            base,
            stack: Vec::new(),
            started: false,
            searched: 0,
            total,
            hits: Vec::new(),
            done: false,
        }
    }

    /// Walk up to `budget` more list elements (the scope's own fields
    /// first). Sets `done` past the last.
    pub fn step(&mut self, doc: &TagDoc, link: Link, issues: &IssueIndex, budget: usize) {
        if self.done {
            return;
        }
        if !self.started {
            self.started = true;
            let Some((at, layout)) = scope_element(doc, self.tag, &self.steps) else {
                self.done = true;
                return;
            };
            let prefix = prefix_of(&self.steps);
            self.enter(doc, link, issues, at, &layout, prefix);
        }
        let mut spent = 0;
        while spent < budget {
            let depth = self.stack.len();
            let Some(top) = self.stack.last_mut() else { break };
            if top.list >= top.lists.len() || depth > MAX_DEPTH {
                self.stack.pop();
                if self.steps.len() > self.base {
                    self.steps.pop();
                }
                continue;
            }
            let (field, child, list) = &top.lists[top.list];
            if top.next >= list.count {
                top.list += 1;
                top.next = 0;
                continue;
            }
            let i = top.next;
            top.next += 1;
            let at = list.address + i * child.size;
            let path = format!("{}{}[{i}]", top.prefix, field.name);
            let (field, child) = (field.clone(), child.clone());
            self.steps.push(ElementStep { field, index: i, at, layout: child.clone(), path: path.clone() });
            self.searched += 1;
            spent += 1;
            self.enter(doc, link, issues, at, &child, format!("{path}."));
        }
        if self.stack.is_empty() {
            self.done = true;
        }
    }

    /// Match the element's rows and open it for its lists.
    fn enter(&mut self, doc: &TagDoc, link: Link, issues: &IssueIndex, at: u32, layout: &Arc<Layout>, prefix: String) {
        let mut lists = Vec::new();
        {
            let cx = Context { link, issues, prefix: &prefix };
            for r in row::rows(doc, self.tag, at, layout, &cx) {
                if let (Kind::Block(child), Some(list)) = (&r.field.kind, r.list) {
                    lists.push((r.field.clone(), child.clone(), list));
                }
                if (!self.unnamed && !r.field.named)
                    || (self.refs && !matches!(r.field.kind, Kind::TagRef { .. } | Kind::Datum { .. }))
                    || (self.words.is_empty() && !self.refs)
                {
                    continue;
                }
                let value = value_text(doc, self.tag, at, &r);
                let lowered = value.to_ascii_lowercase();
                if value.is_empty() || !self.words.iter().all(|w| lowered.contains(w.as_str())) {
                    continue;
                }
                self.hits.push(Hit {
                    row: r.json(doc, self.tag, at),
                    breadcrumbs: row::breadcrumbs(doc, self.tag, &self.steps).into_iter().map(|(t, _)| t).collect(),
                    matched: value.clone(),
                    on: On::Value,
                    value,
                });
            }
        }
        self.stack.push(Frame { prefix, lists, list: 0, next: 0 });
    }

    /// The list the walk is in, by label, for the frontier line
    /// (`Triangles`); none before it starts and after the last element.
    pub fn frontier(&self) -> Option<String> {
        self.stack
            .iter()
            .rev()
            .find_map(|f| f.lists.get(f.list).map(|(field, ..)| row::label(field)))
    }
}

/// The changes of `tag` under the element at `within` (`""` for the whole
/// tag) whose path in words, path or draft value holds every word of
/// `query` (an empty query keeps all): **Changed** reads the change
/// records (`App::tag_records`), never a walk, so it is complete on any
/// tag, a structure BSP's last triangle included.
pub fn changed<'r>(records: &'r [Record], tag: TagId, within: &str, query: &str) -> Vec<&'r Record> {
    let words = Query::parse(query).words;
    records
        .iter()
        .filter(|r| r.addr.tag == tag)
        .filter(|r| {
            let p = r.addr.path.as_str();
            within.is_empty()
                || p.strip_prefix(within).is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[', '#']))
        })
        .filter(|r| {
            if words.is_empty() {
                return true;
            }
            let text = format!("{} {} {}", r.addr.path.words(), r.addr.path.as_str(), r.draft).to_ascii_lowercase();
            words.iter().all(|w| text.contains(w.as_str()))
        })
        .collect()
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

    /// The tag page's three searches on the invented weapon grown to 900
    /// parts (`app/tag_tests.rs`): the shape of a structure BSP's 19,365
    /// triangles, at a size a test builds in a moment.
    mod page {
        use std::path::PathBuf;

        use serde_json::json;
        use tags::registry::Registry;

        use super::super::*;
        use crate::App;
        use crate::app::{Action, BlockOp, tag_structure, tag_tests};

        const PARTS: usize = 900;

        fn registry() -> &'static Registry {
            static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
            R.get_or_init(|| {
                let schema = tags::schema::Schema::parse("group scnr 0x10 align 4\n").unwrap();
                let mut defs = tags::defs::Defs::default();
                defs.parse_into(
                    "find",
                    "\
group weap 0x10
  0x0 f32 speed
  0x4 flags16 flags bits=loud|quiet
  0x6 i16 favourite
  0x8 block parts 0xc align 4
    0x0 u32 frames
    0x4 f32 weight
    0x8 u32 value
",
                )
                .unwrap();
                Registry::build(&schema, &defs)
            })
        }

        struct Temp(PathBuf);
        impl Temp {
            fn new(tag: &str) -> Self {
                let dir = std::env::temp_dir().join(format!("h2studio-find-{tag}-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                Temp(dir)
            }
        }
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        fn weap() -> TagId {
            tag_tests::weap_id()
        }

        fn grown(t: &Temp) -> App {
            let (mut app, ..) = tag_tests::app_with_registry(&t.0, tag_tests::map_at_end(), registry());
            app.dispatch(Action::SetAllowGrowth(true));
            let l = tag_structure::list(&app.tags, weap(), "parts").unwrap();
            while app.tags.pair(weap(), l.pair).unwrap().0 < PARTS as u32 {
                app.tags.block_op(weap(), l.pair, &l.child, &BlockOp::Add).unwrap();
            }
            app
        }

        fn set(app: &mut App, path: &str, v: serde_json::Value) {
            let a = tag_api::set_field(&app.tags, weap(), path, &v).unwrap();
            app.dispatch(Action::Tag(a));
        }

        #[test]
        fn a_field_every_element_holds_is_one_name_hit_with_its_count() {
            let t = Temp::new("names");
            let app = grown(&t);
            let schema = Schema::of(&app.tags, weap(), &[]);
            let hits = schema.find("weight", true);
            assert_eq!(hits.len(), 1, "{hits:?}");
            let f = &schema.fields[hits[0].at];
            assert_eq!((f.label.as_str(), f.pattern.as_str()), ("Weight", "parts[].weight"));
            assert_eq!(f.elements, PARTS, "where it lives and how many elements hold it");
            assert_eq!(f.lists, ["Parts"]);
            assert_eq!(f.first.as_deref(), Some("parts[0].weight"));
            // A field of the tag's own element is held once; a value query
            // names no field.
            let speed = schema.find("speed", true);
            assert_eq!(schema.fields[speed[0].at].elements, 1);
            assert!(schema.find("=7", true).is_empty());
            assert!(schema.find("", true).is_empty());
        }

        #[test]
        fn a_value_walk_reports_its_frontier_and_continues_to_the_last_element() {
            let t = Temp::new("values");
            let mut app = grown(&t);
            set(&mut app, "parts[899].value", json!(4242));
            let issues = IssueIndex::empty();
            let mut walk = ValueWalk::new(&app.tags, weap(), Vec::new(), "4242", false, true);
            assert_eq!(walk.total, PARTS);
            walk.step(&app.tags, Link::Off, issues, 500);
            assert_eq!(walk.searched, 500);
            assert!(walk.searched < walk.total && !walk.done, "the frontier is short of the end");
            assert_eq!(walk.frontier().as_deref(), Some("Parts"));
            assert!(walk.hits.is_empty());
            walk.step(&app.tags, Link::Off, issues, 500);
            assert_eq!(walk.searched, walk.total);
            assert!(walk.done && walk.frontier().is_none());
            let paths: Vec<_> = walk.hits.iter().map(|h| h.row["path"].clone()).collect();
            assert_eq!(paths, [json!("parts[899].value")]);
            assert_eq!(walk.hits[0].value, "4242");
            // Refs keeps references only: this weapon has none.
            let mut refs = ValueWalk::new(&app.tags, weap(), Vec::new(), "", true, true);
            refs.step(&app.tags, Link::Off, issues, usize::MAX);
            assert!(refs.done && refs.hits.is_empty());
        }

        #[test]
        fn changed_reads_the_records_and_finds_the_last_element() {
            let t = Temp::new("changed");
            let mut app = grown(&t);
            set(&mut app, "parts[899].value", json!(4242));
            set(&mut app, "speed", json!(9.5));
            let records = app.tag_records(Some(weap()), false);
            let all: Vec<&str> = changed(&records, weap(), "", "").iter().map(|r| r.addr.path.as_str()).collect();
            assert!(all.contains(&"parts[899].value"), "{all:?}");
            assert!(all.contains(&"speed"), "{all:?}");
            let within: Vec<&str> = changed(&records, weap(), "parts[899]", "").iter().map(|r| r.addr.path.as_str()).collect();
            assert!(within.contains(&"parts[899].value") && !within.contains(&"speed"), "{within:?}");
            let named = changed(&records, weap(), "", "speed");
            assert!(named.iter().all(|r| r.addr.path.as_str() == "speed") && !named.is_empty());
        }
    }
}
