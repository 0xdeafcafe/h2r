//! Every name of the map (docs/apps/studio/string-ids.md): where it comes
//! from, what uses it, and a new, renamed or merged one everywhere at once.
//!
//! A string ID joins things by name: a seat to the animations and markers
//! called the same. So a rename changes every field that holds the name,
//! as one undo step, and says what it cannot take with it
//! ([`Warning`]): fields of tags that are not written here, names built
//! from this one, a marker the game's own code asks for.
//!
//! - [`Index`] is every string ID field of every tag that has a name
//!   (`crates/tools/tag-document`), kept in the document until an edit writes
//!   one of them ([`TagDoc::string_uses`]).
//! - [`names`] lists the map's names, [`plan`] works out a rename or a
//!   merge with nothing changed, and [`App::string_apply`] runs it.
//! - The game finds some lists' entries by binary search over their string
//!   IDs ([`SORTED`]); every edit of one of those
//!   names puts its list back in order in the same step ([`keep_order`]).
use std::collections::{BTreeSet, HashMap};

use map::TagId;
use serde_json::{Value, json};
use tags::registry::{Kind, Layout};

pub use ::tag_document::string_ids::*;

use super::index_links::place;
use super::tag_doc::{TagDoc, TagWrite};
use super::tag_structure::{self as structure, Command, Op};
use super::{App, tag_api};
use crate::fields::row;

/// Uses a warning names; its count says how many there are.
const NAMED: usize = 8;

/// A field a name is picked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub tag: TagId,
    pub address: u32,
    pub label: String,
    /// Why it cannot be changed.
    pub off: Option<String>,
}

/// What a field asks of the window that lists the names
/// (`crate::ui::string_ids`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Show a name and what uses it, to pick one for the field.
    Show { name: String, field: Field },
    /// Show a name and its uses from a script reference.
    Inspect(String),
    /// **Rename it everywhere**.
    Rename(String),
    /// Browse and make names without a destination field.
    #[cfg(not(feature = "native"))]
    Browse,
}

/// Where a name comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The map's own string table.
    Game,
    /// Added since the map was opened, saved with it.
    Yours,
}

impl Origin {
    pub fn id(self) -> &'static str {
        match self {
            Self::Game => "game",
            Self::Yours => "yours",
        }
    }
}

/// A name as the list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    pub text: String,
    pub value: u32,
    pub from: Origin,
    pub uses: usize,
}

/// Which names a list asks for.
#[derive(Clone, Debug, Default)]
pub struct Asked<'a> {
    pub query: &'a str,
    pub from: Option<Origin>,
    /// Only names something uses, or only names nothing does.
    pub used: Option<bool>,
    /// The most used first, not the best match.
    pub by_uses: bool,
}

/// The map's names that match, best match first, with their uses in
/// `index`.
pub fn names(doc: &TagDoc, asked: &Asked, index: &Index) -> Vec<Name> {
    let mut out: Vec<Name> = doc
        .string_matches(asked.query, usize::MAX)
        .matches
        .into_iter()
        .filter(|m| !m.close && !m.text.is_empty())
        .map(|m| Name {
            uses: index.uses(m.value).len(),
            from: if m.added { Origin::Yours } else { Origin::Game },
            text: m.text,
            value: m.value,
        })
        .filter(|n| asked.from.is_none_or(|f| f == n.from) && asked.used.is_none_or(|u| u == (n.uses > 0)))
        .collect();
    if asked.by_uses {
        out.sort_by(|a, b| b.uses.cmp(&a.uses));
    }
    out
}

/// How many names the map has, those added included.
pub fn count(doc: &TagDoc) -> usize {
    doc.string_matches("", 0).total - usize::from(doc.string_id("").is_some())
}

/// The name `text`, or why there is none.
pub fn name(doc: &TagDoc, text: &str) -> Result<Name, String> {
    let value = doc.string_id(text).filter(|_| !text.is_empty()).ok_or_else(|| format!("the map has no name {text:?}"))?;
    Ok(Name {
        text: text.to_owned(),
        value,
        from: if doc.source_string(value) { Origin::Game } else { Origin::Yours },
        uses: doc.string_uses().uses(value).len(),
    })
}

/// The kinds of field a name joins, the most used first: the group and the
/// field's place without its entry numbers (`vehi`, `seats.label`), with
/// how many hold it.
pub fn joins(doc: &TagDoc, uses: &[Use]) -> Vec<(String, String, usize)> {
    let mut count: HashMap<(String, String), usize> = HashMap::new();
    for u in uses {
        let Some(t) = doc.tag(u.tag) else { continue };
        *count.entry((tags::defs::fourcc_text(t.group), place(&u.path))).or_default() += 1;
    }
    let mut out: Vec<_> = count.into_iter().map(|((g, p), n)| (g, p, n)).collect();
    out.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| (&a.0, &a.1).cmp(&(&b.0, &b.1))));
    out
}

/// Which of a name's uses a rename takes: all, or a tag's, or one field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Only {
    pub tag: Option<TagId>,
    /// The address of the one field to change, with its tag.
    pub address: Option<u32>,
}

impl Only {
    fn takes(&self, u: &Use) -> bool {
        self.tag.is_none_or(|t| t == u.tag) && self.address.is_none_or(|a| a == u.address)
    }
}

/// Something a rename or a merge would break, or change beside the fields
/// it writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    /// `kept` (fields that keep the old name, so they no longer match),
    /// `clash` (two entries of a list with one name), `built` (names
    /// with this one as a word in them, which stay) or `code` (the game's code asks for it).
    pub kind: &'static str,
    pub text: String,
    /// The fields it is about, the first few.
    pub uses: Vec<Use>,
    /// How many there are.
    pub count: usize,
}

impl Warning {
    pub fn json(&self, doc: &TagDoc) -> Value {
        json!({
            "kind": self.kind,
            "text": self.text,
            "count": self.count,
            "uses": self.uses.iter().map(|u| u.json(doc)).collect::<Vec<_>>(),
        })
    }
}

/// A rename or a merge, worked out with nothing changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub from: Vec<String>,
    pub to: String,
    /// `to` is not a name of the map yet: it is added.
    pub adds: bool,
    /// The fields it writes.
    pub change: Vec<Use>,
    /// Fields that hold a name of `from` and keep it, with why.
    pub keep: Vec<(Use, String)>,
    pub warnings: Vec<Warning>,
}

/// Work out giving every field that holds a name of `from` the name `to`.
/// A rename takes one name to one the map lacks, a `merge` several to one
/// it has: the other way round is refused, so neither is done by a slip.
pub fn plan(doc: &TagDoc, from: &[String], to: &str, merge: bool, only: &Only) -> Result<Plan, String> {
    let mut from: Vec<String> = from.to_vec();
    from.sort();
    from.dedup();
    if from.is_empty() {
        return Err("no name was given".into());
    }
    if from.iter().any(|f| f == to) {
        return Err(format!("{to:?} is the name already"));
    }
    let known = doc.string_id(to).filter(|_| !to.is_empty());
    match (known, merge) {
        (Some(_), false) if only.tag.is_none() => {
            return Err(format!("the map already has {to:?}: merge into it instead"));
        }
        (None, true) => return Err(format!("the map has no name {to:?} to merge into: rename instead")),
        (None, false) => {
            doc.check_new_string(to)?;
        }
        _ => {}
    }
    let index = doc.string_uses();
    // Every use of a name changes together, so data two tags share is no
    // question; for one tag's or one field's it is.
    let both = only.tag.is_none();
    let mut change: Vec<Use> = Vec::new();
    let mut keep: Vec<(Use, String)> = Vec::new();
    for text in &from {
        for u in index.uses(name(doc, text)?.value) {
            if !only.takes(u) {
                keep.push((u.clone(), "it is not part of this rename".to_owned()));
            } else if let Some(why) = doc.write_refusal(u.tag, u.address, 4, both) {
                keep.push((u.clone(), why));
            } else {
                change.push(u.clone());
            }
        }
    }
    // A field another tag's rename writes for it.
    keep.retain(|(k, _)| !change.iter().any(|u| doc.same_place((k.tag, k.address), (u.tag, u.address))));
    if only.tag.is_some() && change.is_empty() {
        return Err(match keep.iter().find(|(u, _)| only.takes(u)) {
            Some((_, why)) => why.clone(),
            None => format!("no field there holds {}", quoted(&from)),
        });
    }
    let mut warnings = Vec::new();
    // A field that keeps the name matched the ones renamed: only a warning
    // while there are some.
    if !change.is_empty() && !keep.is_empty() {
        let n = keep.len();
        warnings.push(Warning {
            kind: "kept",
            text: format!(
                "{n} field{} keep{} {}, so {} no longer match{} the {} renamed",
                if n == 1 { "" } else { "s" },
                if n == 1 { "s" } else { "" },
                quoted(&from),
                if n == 1 { "it" } else { "they" },
                if n == 1 { "es" } else { "" },
                change.len()
            ),
            uses: keep.iter().take(NAMED).map(|(u, _)| u.clone()).collect(),
            count: n,
        });
    }
    warnings.extend(clashes(doc, &change, known.map_or(&[][..], |v| index.uses(v)), to));
    warnings.extend(built(doc, &index, &from));
    warnings.extend(asked_by_code(doc, &change, &from, to));
    Ok(Plan { from, to: to.to_owned(), adds: known.is_none(), change, keep, warnings })
}

fn quoted(names: &[String]) -> String {
    names.iter().map(|n| format!("{n:?}")).collect::<Vec<_>>().join(" and ")
}

/// The list an entry's own name is of, and its number: `seats[2].label` is
/// entry 2 of `seats`.
fn entry_of(path: &str) -> Option<(&str, &str, u32)> {
    let (entry, field) = path.rsplit_once('.')?;
    let (list, i) = entry.strip_suffix(']')?.rsplit_once('[')?;
    Some((list, field, i.parse().ok()?))
}

/// Whether `u` is the first field of entry `i` of `list`: the entry's own
/// name, not one of the names it refers to.
fn names_entry(doc: &TagDoc, u: &Use, list: &str, i: u32) -> bool {
    structure::list(doc, u.tag, list).is_ok_and(|l| l.address + i * l.child.size == u.address)
}

/// Entries of one list that would have one name between them.
fn clashes(doc: &TagDoc, change: &[Use], already: &[Use], to: &str) -> Vec<Warning> {
    let mut lists: HashMap<(TagId, &str, &str), Vec<&Use>> = HashMap::new();
    for u in change.iter().chain(already) {
        if let Some((list, field, i)) = entry_of(&u.path)
            && names_entry(doc, u, list, i)
        {
            lists.entry((u.tag, list, field)).or_default().push(u);
        }
    }
    let changed: BTreeSet<(u32, u32)> = change.iter().map(|u| (u.tag.0, u.address)).collect();
    let mut out: Vec<Warning> = lists
        .into_iter()
        .filter(|(_, v)| v.len() > 1)
        // Entries that had one name before have it after.
        .filter(|((tag, ..), v)| {
            let now: BTreeSet<Option<Vec<u8>>> = v.iter().map(|u| doc.read(*tag, u.address, 4)).collect();
            now.len() > 1 && v.iter().any(|u| changed.contains(&(tag.0, u.address)))
        })
        .map(|((tag, list, _), v)| {
            let which: Vec<String> = v.iter().filter_map(|u| entry_of(&u.path)).map(|(.., i)| i.to_string()).collect();
            Warning {
                kind: "clash",
                text: format!(
                    "{}: entries {} of {} would all be {to:?}",
                    tag_api::display_name(doc, tag),
                    which.join(", "),
                    row::words(place(list).rsplit('.').next().unwrap_or(list)),
                ),
                count: v.len(),
                uses: v.into_iter().take(NAMED).cloned().collect(),
            }
        })
        .collect();
    out.sort_by(|a, b| a.text.cmp(&b.text));
    out
}

/// Names in use made from one of `from` (`warthog_d_enter`,
/// `any:warthog_d`): the game reads the part, and a rename leaves them.
fn built(doc: &TagDoc, index: &Index, from: &[String]) -> Option<Warning> {
    let parts = |s: &str, of: &str| {
        s.match_indices(of).any(|(i, _)| {
            let edge = |c: Option<char>| c.is_none_or(|c| matches!(c, '_' | ':' | ' ' | '-'));
            edge(s[..i].chars().next_back()) && edge(s[i + of.len()..].chars().next())
        })
    };
    let mut names: Vec<(&str, &[Use])> = index
        .all()
        .filter_map(|(v, uses)| Some((doc.string(v)?, uses)))
        .filter(|(s, _)| from.iter().any(|f| s != f && f.len() > 2 && parts(s, f)) && !from.iter().any(|f| f == s))
        .collect();
    names.sort_unstable_by_key(|(s, _)| *s);
    let first = names.first()?.0;
    let more = names.len() - 1;
    Some(Warning {
        kind: "built",
        text: match more {
            0 => format!("{first:?} has it in its name and stays"),
            _ => format!("{first:?} and {more} more have it in their names and stay"),
        },
        count: names.len(),
        uses: names.iter().filter_map(|(_, u)| u.first()).take(NAMED).cloned().collect(),
    })
}

/// Markers the game's code asks for by a name written in it.
fn asked_by_code(doc: &TagDoc, change: &[Use], from: &[String], to: &str) -> Option<Warning> {
    from.iter().filter(|n| tags::engine_markers::ENGINE_MARKERS.contains(&n.as_str())).find_map(|name| {
        let markers: Vec<Use> = change
            .iter()
            .filter(|u| doc.tag(u.tag).is_some_and(|t| t.group.0 == *b"mode") && place(&u.path) == "marker_groups.name")
            .filter(|u| doc.read(u.tag, u.address, 4).is_some_and(|b| doc.string(word(&b)) == Some(name.as_str())))
            .cloned()
            .collect();
        (!markers.is_empty()).then(|| Warning {
            kind: "code",
            text: format!("the game's own code looks for the marker {name:?}, and will not find it as {to:?}"),
            count: markers.len(),
            uses: markers.into_iter().take(NAMED).collect(),
        })
    })
}

/// The order that puts `keys` ascending, equal ones as they are; none when
/// they are.
fn ascending(keys: &[i32]) -> Option<Vec<u32>> {
    if keys.is_sorted() {
        return None;
    }
    let mut order: Vec<u32> = (0..keys.len() as u32).collect();
    order.sort_by_key(|&i| keys[i as usize]);
    Some(order)
}

/// Put the lists the game searches ([`TagDoc::searched`]) whose entries
/// `change` renamed back in the order it searches them in. How many moved.
pub(crate) fn sort_lists(doc: &mut TagDoc, change: &[Use]) -> Result<usize, String> {
    let mut lists: Vec<(TagId, String)> = Vec::new();
    for u in change {
        let Some(group) = doc.tag(u.tag).map(|t| t.group.0) else { continue };
        let Some((list, ..)) = entry_of(&u.path) else { continue };
        if doc.searched.contains(&(group, place(list).as_str())) && !lists.iter().any(|(t, l)| *t == u.tag && l == list) {
            lists.push((u.tag, list.to_owned()));
        }
    }
    sort_all(doc, lists)
}

/// Sort each of `lists` by its entries' names, and note where its entries
/// went ([`TagDoc::sorted_path`]).
fn sort_all(doc: &mut TagDoc, mut lists: Vec<(TagId, String)>) -> Result<usize, String> {
    // The inner lists first: moving an outer one changes their paths.
    lists.sort_by_key(|(_, l)| std::cmp::Reverse(l.matches('.').count()));
    let mut moved = 0;
    for (tag, path) in lists {
        let list = structure::list(doc, tag, &path)?;
        if let Some(order) = ascending(&keys(doc, tag, &list)) {
            structure::apply(doc, &Command { tag, path: path.clone(), op: Op::Move(order.clone()) })?;
            doc.sorted.push((tag, path, order));
            moved += 1;
        }
    }
    Ok(moved)
}

/// The names `list`'s entries start with, as the game compares them.
fn keys(doc: &TagDoc, tag: TagId, list: &structure::List) -> Vec<i32> {
    (0..list.count)
        .filter_map(|i| doc.read(tag, list.address + i * list.child.size, 4))
        .map(|b| word(&b) as i32)
        .collect()
}

/// Whether the game finds the entries of `list` by their names.
pub(crate) fn is_searched(doc: &TagDoc, tag: TagId, list: &structure::List) -> bool {
    let Some(group) = doc.tag(tag).map(|t| t.group.0) else { return false };
    let path = place(&format!("{}{}", list.owner, list.field));
    doc.searched.contains(&(group, path.as_str()))
}

/// The order that puts `list` right for the game, when it is one the game
/// searches and is out of order.
pub(crate) fn search_order(doc: &TagDoc, tag: TagId, list: &structure::List) -> Option<Vec<u32>> {
    is_searched(doc, tag, list).then(|| ascending(&keys(doc, tag, list))).flatten()
}

/// Whether `order` leaves the entries of a list the game searches where it
/// finds them; true of any other list.
pub(crate) fn order_is_searchable(doc: &TagDoc, tag: TagId, list: &structure::List, order: &[u32]) -> bool {
    if !is_searched(doc, tag, list) {
        return true;
    }
    let keys = keys(doc, tag, list);
    let after: Vec<i32> = order.iter().filter_map(|&i| keys.get(i as usize).copied()).collect();
    after.is_sorted()
}

/// After a direct edit (a field set, pasted or taken back to the disc's
/// value): sort the searched lists with an entry whose name the steps past
/// `mark` wrote. How many moved; the caller makes it all one step.
pub(crate) fn keep_order(doc: &mut TagDoc, mark: usize) -> Result<usize, String> {
    let mut lists: Vec<(TagId, String)> = Vec::new();
    for (tag, spans) in doc.written_since(mark) {
        let Some((group, at, layout)) =
            doc.tag(tag).map(|t| (t.group.0, t.address)).and_then(|(g, a)| Some((g, a, doc.layout(tag)?.clone())))
        else {
            continue;
        };
        for (_, path) in doc.searched.iter().filter(|(g, _)| *g == group) {
            let steps: Vec<&str> = path.split('.').collect();
            named_lists(doc, tag, at, &layout, &steps, "", &spans, &mut lists);
        }
    }
    lists.sort_unstable();
    lists.dedup();
    sort_all(doc, lists)
}

/// The lists at `steps` below the element at `at` with an entry whose name
/// one of `spans` (address, length) covers.
#[allow(clippy::too_many_arguments)]
fn named_lists(
    doc: &TagDoc,
    tag: TagId,
    at: u32,
    layout: &Layout,
    steps: &[&str],
    prefix: &str,
    spans: &[(u32, u32)],
    out: &mut Vec<(TagId, String)>,
) {
    let Some((step, rest)) = steps.split_first() else { return };
    let Some(f) = layout.fields.iter().find(|f| f.name == *step) else { return };
    let Kind::Block(child) = &f.kind else { return };
    let Some((n, first)) = doc.block(tag, at + f.offset, child) else { return };
    let path = format!("{prefix}{}", tag_api::step_name(layout, f));
    for i in 0..n {
        let entry = first + i * child.size;
        if !rest.is_empty() {
            named_lists(doc, tag, entry, child, rest, &format!("{path}[{i}]."), spans, out);
        } else if spans.iter().any(|&(a, len)| a < entry + 4 && entry < a.saturating_add(len)) {
            out.push((tag, path));
            return;
        }
    }
}

/// What a rename or a merge did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Done {
    /// Fields written, and the tags they are in.
    pub fields: usize,
    pub tags: usize,
    /// Lists put back in the order the game searches them in.
    pub sorted: usize,
}

impl App {
    /// Add `text` to the map's names, for no field yet: one undo step.
    pub(crate) fn string_add(&mut self, text: &str) -> Result<u32, String> {
        let mut value = 0;
        self.tag_step(format!("new name {text:?}"), |app| {
            value = app.shown_tags_mut().add_string(text)?;
            Ok(())
        })?;
        self.names_changed();
        Ok(value)
    }

    /// The step just made changed the names of the open level: the Strings
    /// page has it in its place among the words.
    fn names_changed(&mut self) {
        if self.browsing().is_some() {
            return;
        }
        if let Some((_, serial)) = self.tags.undo_steps().last() {
            self.string_drafts.names_changed(*serial);
        }
    }

    /// The change of the level's names that Undo (`undo`), or Redo, takes
    /// next on the Strings page: it is next there and on the map.
    pub(super) fn names_next(&self, undo: bool) -> Option<u64> {
        self.string_drafts.next_names(undo).filter(|serial| self.map_next_serial(undo) == Some(*serial))
    }

    /// Takes that step. `false` with none to take.
    pub(super) fn names_step(&mut self, undo: bool) -> bool {
        let Some(serial) = self.names_next(undo) else { return false };
        self.map_step(undo);
        // One that is refused is still there.
        if self.map_next_serial(undo) != Some(serial) {
            self.string_drafts.names_stepped(serial, undo);
        }
        true
    }

    /// Run a rename or a merge as one undo step: all of it, or none.
    pub(crate) fn string_apply(&mut self, plan: &Plan) -> Result<Done, String> {
        if plan.change.is_empty() {
            return Err(match plan.keep.first() {
                Some((_, why)) => format!("no field that uses {} can be changed: {why}", quoted(&plan.from)),
                None => format!("nothing uses {}: add {:?} as a new name", quoted(&plan.from), plan.to),
            });
        }
        let label = match plan.adds {
            true => format!("rename {} to {:?}", quoted(&plan.from), plan.to),
            false => format!("merge {} into {:?}", quoted(&plan.from), plan.to),
        };
        let mut sorted = 0;
        self.tag_step(label, |app| {
            let doc = app.shown_tags_mut();
            let value = match doc.string_id(&plan.to) {
                Some(v) => v,
                None => doc.add_string(&plan.to)?,
            };
            for u in &plan.change {
                doc.write_all(TagWrite {
                    tag: u.tag,
                    address: u.address,
                    bytes: value.to_le_bytes().to_vec(),
                    label: format!("{} {:?}", u.path, plan.to),
                    merge: None,
                })?;
            }
            sorted = sort_lists(doc, &plan.change)?;
            Ok(())
        })?;
        self.names_changed();
        Ok(Done { fields: plan.change.len(), tags: tags_of(&plan.change), sorted })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_go_back_in_the_order_the_game_searches() {
        assert_eq!(ascending(&[1, 2, 2, 9]), None);
        assert_eq!(ascending(&[5, 1, 5, 3]), Some(vec![1, 3, 0, 2]));
        assert_eq!(ascending(&[]), None);
        // The game compares them signed: a name of 128 letters is first.
        assert_eq!(ascending(&[0x0100_0001, 0x8000_0002_u32 as i32]), Some(vec![1, 0]));
    }

    /// What draws never reads the level: the uses are counted on another
    /// thread and come in.
    #[test]
    fn asking_for_the_uses_scans_nothing_here() {
        use crate::app::tag_tests as t;
        let dir = std::env::temp_dir().join(format!("h2studio-string-uses-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = t::app_with_registry(&dir, t::map(), t::names_registry());
        let set = tag_api::set_field(&app.tags, t::weap_id(), "label", &json!("gunner")).unwrap();
        app.dispatch(super::super::Action::Tag(set));
        let before = SCANS.with(std::cell::Cell::get);
        let first = app.tags.string_uses_kept();
        assert!(first.counting);
        let kept = (0..500)
            .map(|_| {
                std::thread::sleep(std::time::Duration::from_millis(10));
                app.tags.string_uses_kept()
            })
            .find(|kept| !kept.counting)
            .expect("the count came in");
        assert_eq!(SCANS.with(std::cell::Cell::get), before, "nothing was read here");
        let gunner = app.tags.string_id("gunner").unwrap();
        assert_eq!(kept.used(gunner), Some(1));
        assert_eq!(app.tags.string_uses().uses(gunner).len(), 1);
        assert_eq!(SCANS.with(std::cell::Cell::get), before, "and what came in is the count");

        // The browser's way: a few tags each look, and the same count.
        let index = Index::in_slices(app.tags.search_snapshot());
        assert!(index.same(&app.tags.string_uses()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_use_reads_as_words() {
        let u = Use { tag: TagId(1), path: "seats[2].label".into(), address: 0 };
        assert_eq!(u.place(), "Seats 2 \u{203a} Label");
        assert_eq!(entry_of(&u.path), Some(("seats", "label", 2)));
        assert_eq!(entry_of("label"), None);
        assert_eq!(entry_of("modes[1].classes[0].name"), Some(("modes[1].classes", "name", 0)));
    }
}
