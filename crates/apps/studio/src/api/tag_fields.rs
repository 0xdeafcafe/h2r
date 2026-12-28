//! The studio-tags registry as the agent API's `tag.read`, `tag.set` and
//! `tag.block.*` ([`super::Provider`], registered in [`super::seams`]):
//! every field of any tag by its label, edited through the Tags tool's own
//! commands (`app::tag_api`, applied with `Action::Tag`), so an agent's
//! edit is the same undo step and the same saved patch as the window's.
//!
//! The scenario tag stays with the built-in methods: its placement blocks
//! are the Scenario tool's (`scenario.*`, `tag.set` paths
//! `<block>[<i>].<field>`), and the Tags tool reads it only.

use std::collections::BTreeMap;

use map::{FourCC, TagId};
use serde_json::{Value, json};
use studio_proto::{code, method as m};
use tags::registry::{Kind, Layout};

use super::scenario::refused;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::tag_api;
use crate::app::tag_rows;
use crate::app::tag_structure::{self as structure, Op};
use crate::app::{Action, BlockOp, NavAction, TagAction, ToolKind};
use crate::fields as panel;
use crate::fields::picker;
use crate::play::issues::IssueIndex;

/// The registry's provider.
#[derive(Default)]
pub struct TagFields;

const READ: MethodDef = MethodDef {
    name: m::TAG_READ,
    summary: "A tag as structured JSON: every field by its registry label (blocks as arrays of elements, data as hex), its access, and whether it is edited. `raw: true` gives the schema's structural view instead",
    params: r#"{"tag":"string (0x... id, group:name, name[.group], or a lone group)","depth?":"integer (raw view)","elements?":"integer (raw view)","hex?":"boolean (raw view)","raw?":"boolean"}"#,
    result: r#"{"id":"string","group":"string","name":"string","access":"edit|{read_only}|{none}","edited":"boolean","fields":"{label: value}"}"#,
    example: r#"{"tag":"itmc"}"#,
    planned: None,
};
const SET: MethodDef = MethodDef {
    name: m::TAG_SET,
    summary: "Set a field by its path from the tag's root (`parts[1].speed`, or `+0x14` for an unnamed one) to the JSON tag.read shows for it: numbers or arrays, enum names, flag-name lists, strings for string IDs, \"group:name\" or null for references. One undo step. The scenario's placements: <block>[<i>].<field>. `<field>#data` sets a data reference's payload (hex, any length). A write into data another tag holds is refused naming it until `shared: \"both\"` answers Edit both for the tab (tag.owners). A number outside the field's definition range (`range` in tag.data: degrees for an angle) is refused REFUSED, naming the range, unless `force: true`; nothing is clamped. `for` says whether the value is for `everywhere` or for the open `level` alone, whatever the document bar says (tag.level.reach); without it a field with a value of this level's own keeps it its own, and the reply says `for` when that is different from the document setting",
    params: r#"{"tag":"string","path":"string","value":"any","shared?":"\"both\"","for?":"\"everywhere\"|\"level\"","raw?":"boolean","force?":"boolean (write a value outside the field's range)"}"#,
    result: r#"{"path?":"string (the entry went elsewhere in a list the game searches by name)","for?":"everywhere|level","value":"any","raw?":"any","unit?":"string","raw_unit?":"string"}"#,
    example: r#"{"tag":"itmc","path":"+0x8","value":7}"#,
    planned: None,
};

const FIELDS: MethodDef = def(
    m::TAG_DATA,
    "The field panel's rows for a tag or one block element, as the Tags tool and the inspector draw them (fields::rows): the named rows, then the Unnamed fields group's (padding last). Each row has the label in words, the type in words, the unit, whether the field is named, editable (else read_only says why), edited (file_value is the file's value), when a change takes effect, the chip the row shows (only with a game connected) and the tag.set path. `unnamed: false` leaves the unnamed rows out. `view` is the field's definition `view=` word (a colour form or `function`), else null. `range` is the definition's `min=`/`max=`/`step=` in the shown unit (degrees for an angle), null without one; `out_of_range` flags a value outside it (it is never clamped). `drag` is how to show and slide a number: its unit in words, a sensible span and a step, each with where it is from (tag.units). `mark` is the row's change bar: unsaved, edited (a package changes it), unknown (a choice value nothing names) or null. An angle's value and file_value are degrees, its stored radians in raw (raw_unit radians); set to the degrees shown, it keeps its stored bits. `level` is set for a value of the open level's own (tag.level.read): what it is `everywhere` and the words that say so",
    r#"{"tag":"string|integer","path?":"string (block element, e.g. parts[0])","unnamed?":"boolean (default true)"}"#,
    r#"{"fields":"[{name,offset,kind,size,value,description,evidence,section,label,named,type,unit,axes?:[string],editable,read_only,edited,file_value,effect:{id,text,why},chip,live:{kind,text}|null,path,summary,view:string|null,range:{min,max,step,unit,words}|null,out_of_range:boolean,drag:{unit,word,from,scale,min,max,range_from,fills,step}|null,mark:string|null,level:{everywhere,text,why,unsaved}|null,raw?,raw_unit?,choices?:[{value,name}],bits?:[{bit,name}],groups?:[string],count?,capacity?,show_as?}]"}"#,
    r#"{"tag":"itmc"}"#,
);

fn fields(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let path = p.opt_str("path")?.unwrap_or_default();
    let unnamed = match p.get("unnamed") {
        None => Unnamed::All,
        Some(v) => match v.as_bool() {
            Some(true) => Unnamed::All,
            Some(false) => Unnamed::Without,
            None => return Err(err(code::INVALID_PARAMS, "unnamed: a boolean")),
        },
    };
    let doc = app.shown_tags();
    let (at, layout) = tag_api::field_element(doc, tag, path)
        .map_err(|reason| err(code::REFUSED, reason))?;
    let (mut shown, _) = rows(app, tag, path, at, &layout, unnamed);
    mark_level(&super::level_values::of_rows(app, tag), &mut shown);
    Ok(json!({ "fields": shown }))
}

/// The gold bar of `rows` and its grey words: a value of this level's own.
fn mark_level(levels: &BTreeMap<String, Value>, rows: &mut [Value]) {
    for row in rows {
        let of = row["path"].as_str().and_then(|p| levels.get(p));
        row["level"] = of.map_or(Value::Null, |v| json!({ "everywhere": v["everywhere"], "text": v["text"], "why": v["why"], "unsaved": v["unsaved"] }));
    }
}

/// Which of an element's unnamed rows [`rows`] gives.
#[derive(Clone, Copy)]
enum Unnamed {
    All,
    Without,
    /// As the panel opens the group by itself (`fields::row::opens`), with
    /// the focused field's address.
    AsShown { focus: Option<u32> },
}

/// The panel's rows of the element at `at` as JSON, in the panel's order,
/// for the open map's game link; and how many unnamed rows are left out.
/// `path` is the element's path from the root (empty for it). An unnamed
/// value's row says how it is shown (`show_as`).
fn rows(
    app: &App,
    tag: TagId,
    path: &str,
    at: u32,
    layout: &Layout,
    unnamed: Unnamed,
) -> (Vec<Value>, usize) {
    let doc = app.shown_tags();
    let (link, issues) = linked(app);
    let prefix = match tag_api::named_path(doc, tag, path) {
        Ok(p) if !p.is_empty() => format!("{p}."),
        _ => String::new(),
    };
    let cx = panel::row::Context {
        link,
        issues,
        prefix: &prefix,
    };
    let all = panel::rows(doc, tag, at, layout, &cx);
    let (named, hidden) = panel::row::split(&all);
    let open = match unnamed {
        Unnamed::All => true,
        Unnamed::Without => false,
        Unnamed::AsShown { focus } => {
            panel::row::opens(&hidden, app.tag_fields.unnamed, named.is_empty(), focus)
        }
    };
    let group = doc.tag(tag).map_or(FourCC(*b"????"), |t| t.group);
    let mut out: Vec<Value> = named.iter().map(|r| r.json(doc, tag, at)).collect();
    if !open {
        return (out, hidden.len());
    }
    for r in &hidden {
        let mut row = r.json(doc, tag, at);
        if let Kind::Unknown { len } = r.field.kind
            && let Some(b) = doc.read(tag, r.address, len)
        {
            let v = b.iter().rev().fold(0u32, |v, x| v << 8 | u32::from(*x));
            let key = panel::show_as_key(group, &prefix, r.field.offset);
            row["show_as"] = json!(panel::shown_as(&app.tag_fields, &key, r.field, v).id());
        }
        out.push(row);
    }
    (out, 0)
}

const VIEW: MethodDef = def(
    m::TAG_VIEW,
    "Drive the Tags tool's field panel and read what it shows. `tag` selects a tag in the Tags tool; `path` (a list element, `parts[1]`) shows that element as the whole panel, as Open alone does (empty for the root); `field` (a tag.set path) focuses a field, opening its lists and its Unnamed fields group (alone, from the root, and clearing the filters); `search` sets the filter row's Find a field (empty clears it); `find_pick` selects an exact Names result caption or wildcard pattern and keeps the search open; `changed` sets Changed only; `unnamed` sets Show unnamed fields; `compare` sets the toolbar's Compare (`off`, `saved`, `disc`: a row whose value differs shows the other with a Revert), answered as `compare`; `show_as` sets how an unnamed value is shown (`as` null for the guess), kept for that field of every tag of the kind; `tab` shows one of the tag's page `tabs` (its kind tab, `data`, `bytes`, `live`, `changes`) and `view` one of its kind tab's views (a weapon's `overview`, `vr_poses`; a view alone is the kind tab's), each refused naming the ones the tag has; the page in front takes the tab when it is the tag's; `aside_folded` puts away the panes beside a tag (Preview, Changes, Used by, Uses, History), giving the document their room, or shows them: the user's setting for every tag, saved with the layout, as Alt+Cmd+0 sets it. With none it only reads. `aside_folded` answers the setting. `tabs` are the tag's views in shortcut order, Changes marked `unsaved` with its count and Live `live` while a game takes the edits (`sending` while one is on its way); `tab` and `view` the tab shown, `default_tab` the one the tag opens on; `scope` the document scope (the package edits are saved into, the maps they reach); `state` `ready`, `missing` or `no_definition` (no layout: Bytes shows it); `read_only` why nothing here can be changed, null when it can. `path` is the element shown and `breadcrumbs` its crumbs as drawn, `rows` the rows the panel shows of it — with a search or Changed only on, the hit list's rows, each a `tag.data` row of the field it found — `unnamed_hidden` the unnamed rows in a folded group (0 with a filter on), `header` the tag facts in display order, with the search budget's sentence last when the walk stopped at 5,000 list items; `location` the tab's view of the tag (its tab, the selected field's address, the path bar's crumbs and the top row they name, each pane's scroll, the width class and the panes' rectangles), null for a tag no tab has shown",
    r#"{"tag?":"string|integer","path?":"string (a list element shown alone, parts[1]; empty for the root)","field?":"string","search?":"string","find_pick?":"string (exact Names result caption or pattern)","changed?":"boolean","unnamed?":"boolean","show_as?":"{path: string, as: decimal|whole_number|hex|null}","tab?":"string (a page tab id)","view?":"string (a view of the kind tab)","compare?":"off|saved|disc","aside_folded?":"boolean","preview?":"drive|damage|fire (expanded trial in data), shape (its numbers over its model) or local|game (effect picture)"}"#,
    r#"{"tag":"string|null","path":"string","breadcrumbs":"[string]","field":"string|null","search":"string (empty when none)","find_pick":"string|null (selected hit key)","changed":"boolean","unnamed":"boolean","rows":"[tag.data row]","unnamed_hidden":"integer","header":"[string]","tabs":"[{id,label,mark:{kind:unsaved,count}|{kind:live|sending}|null}]","tab":"string (the page tab shown)","view":"string|null (the view inside the kind tab)","default_tab":"string (the tab the tag opens on)","scope":"{package,label,reach,maps:integer|null}","state":"ready|missing|no_definition","read_only":"string|null (why nothing here can be changed)","aside_folded":"boolean","compare":"off|saved|disc","location":"{address,tab,selected:{tag,path,at,len}|null,path_bar:[string],top_row,scroll:{form},class:narrow|medium|wide,own_first,widths,panes:{path_bar,found,form}}|null"}"#,
    r#"{"tag":"itmc","search":"reload"}"#,
);

pub(super) fn view(app: &mut App, p: &P) -> Reply {
    if p.has("tag") {
        let id = resolve(app, p)?;
        app.perform(Action::Tag(TagAction::Select(id)), false)
            .map_err(refused)?;
        app.dispatch(Action::SetTool(ToolKind::Tags));
    }
    let selected = app.shown_tags().selected;
    let need = |what: &str| {
        selected.ok_or_else(|| err(code::INVALID_PARAMS, format!("{what}: select a tag first")))
    };
    let field = p.opt_str("field")?;
    let element = p.opt_str("path")?;
    if field.is_some() || element.is_some() {
        let what = if field.is_some() { "field" } else { "path" };
        let tag = need(what)?;
        if app.browsing().is_some() {
            return Err(err(
                code::REFUSED,
                format!("{what}: a browsed map's tag is shown from its root, not navigated"),
            ));
        }
        if let Some(field) = field {
            tag_api::field_focus(&app.tags, tag, field)
                .map_err(|e| err(code::INVALID_PARAMS, format!("{field}: {e}")))?;
            // A focused field is shown by its rows, not the hit list.
            app.tag_fields.search.clear();
            app.tag_fields.changed = false;
        }
        if let Some(e) = element {
            tag_api::element_steps(&app.tags, tag, e)
                .map_err(|why| err(code::INVALID_PARAMS, format!("path: {why}")))?;
        }
        // A field on its own is shown from the root.
        let go = NavAction::Go {
            tag,
            path: field.map(str::to_owned),
            element: element.map(str::to_owned),
        };
        app.perform(Action::Navigate(go), false).map_err(refused)?;
        app.dispatch(Action::SetTool(ToolKind::Tags));
    }
    if let Some(v) = p.get("search") {
        app.tag_fields.search = v
            .as_str()
            .ok_or_else(|| err(code::INVALID_PARAMS, "search: a string"))?
            .to_owned();
    }
    if let Some(v) = p.get("changed") {
        app.tag_fields.changed = v
            .as_bool()
            .ok_or_else(|| err(code::INVALID_PARAMS, "changed: a boolean"))?;
    }
    if let Some(v) = p.get("unnamed") {
        app.tag_fields.unnamed = v
            .as_bool()
            .ok_or_else(|| err(code::INVALID_PARAMS, "unnamed: a boolean"))?;
    }
    if let Some(choice) = p.get("show_as") {
        let tag = need("show_as")?;
        let (key, chosen) = show_as(app.shown_tags(), tag, choice)?;
        match chosen {
            Some(to) => app.tag_fields.show_as.insert(key, to),
            None => app.tag_fields.show_as.remove(&key),
        };
    }
    if let Some(v) = p.get("compare") {
        let word = v.as_str().unwrap_or_default();
        app.tag_fields.compare = panel::Compare::of_id(word)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("compare: {word:?} is not off, saved or disc")))?;
    }
    if let Some(v) = p.get("aside_folded") {
        app.frame.aside_folded = v
            .as_bool()
            .ok_or_else(|| err(code::INVALID_PARAMS, "aside_folded: a boolean"))?;
    }
    if p.has("tab") || p.has("view") {
        let tag = need(if p.has("tab") { "tab" } else { "view" })?;
        let view = p.opt_str("view")?;
        let shown = app.tag_tab_shown(tag).map(|s| s.tab);
        let want = match p.opt_str("tab")? {
            Some(t) => t.to_owned(),
            // A view alone is one of the kind tab's.
            None => app
                .tag_address(tag)
                .and_then(|a| crate::app::frame::kind_tab_of(&a))
                .map_or_else(|| shown.unwrap_or("data").to_owned(), |k| k.id.to_owned()),
        };
        app.show_tag_tab(tag, &want, view)
            .map_err(|why| err(code::REFUSED, why))?;
    }
    if let Some(target) = p.opt_str("find_pick")? {
        pick_named_result(app, need("find_pick")?, target)?;
    }
    let Some(tag) = selected else {
        return Ok(json!({
            "tag": null, "tabs": [], "tab": null, "view": null, "default_tab": null, "path": "", "breadcrumbs": [], "field": null,
            "search": app.tag_fields.search, "find_pick": null, "changed": app.tag_fields.changed,
            "unnamed": app.tag_fields.unnamed, "rows": [],
            "unnamed_hidden": 0, "header": [], "aside_folded": app.frame.aside_folded,
        }));
    };
    if let Some(name) = p.opt_str("preview")? {
        use crate::app::tag_view::PreviewRequest;
        use crate::play::try_it::Kind;
        let group = app.shown_tags().tag(tag).ok_or_else(|| err(code::REFUSED, "The level has no such tag"))?.group;
        let (tab, request) = if let Some(kind) = Kind::parse(name) {
            if !Kind::of(group).contains(&kind) && !(group.0 == *b"vehi" && kind == Kind::Fire) {
                return Err(err(code::REFUSED, "This tag has no such trial"));
            }
            ("data", PreviewRequest::Trial(kind))
        } else if matches!(name, "local" | "game") && group.0 == *b"effe" {
            let game = name == "game";
            if game && (!app.game_paired() || app.browsing().is_some() ||
                !app.pairing.shown.as_ref().is_some_and(|s| !s.stale && app.pairing.matches_sample(app, s))) {
                return Err(err(code::REFUSED, "Connect a running game on the same level first"));
            }
            ("effect", PreviewRequest::Effect { game })
        } else if name == "shape" {
            if !crate::app::steer::has_shapes(group) {
                return Err(err(code::REFUSED, "This kind of tag has no numbers with a shape over its model"));
            }
            ("data", PreviewRequest::Shape)
        } else {
            return Err(err(code::INVALID_PARAMS, "Choose drive, damage or fire for a trial, shape for its numbers over its model, or local or game for an effect"));
        };
        app.show_tag_tab(tag, tab, None).map_err(|why| err(code::REFUSED, why))?;
        app.frame.aside_folded = false;
        app.tag_views.preview = Some((app.art_map(), tag, request));
    }
    let levels = super::level_values::of_rows(app, tag);
    let doc = app.shown_tags();
    let (field, element) = match app.browsing() {
        None => {
            let location = app.nav_location();
            let here = location.tag() == Some(tag);
            (
                location.path.filter(|_| here),
                location.element.filter(|_| here).unwrap_or_default(),
            )
        }
        Some(_) => (None, String::new()),
    };
    let focus = field
        .as_deref()
        .and_then(|f| tag_api::field_focus(doc, tag, f).ok())
        .map(|f| f.address);
    let steps = tag_api::element_steps(doc, tag, &element).unwrap_or_default();
    let (at, layout) = match steps.last() {
        Some(s) => (s.at, s.layout.clone()),
        None => tag_api::field_element(doc, tag, "")
            .map_err(|reason| err(code::REFUSED, reason))?,
    };
    let element = steps.last().map_or(String::new(), |s| s.path.clone());
    let filtering = !app.tag_fields.search.is_empty() || app.tag_fields.changed;
    let (mut shown, unnamed_hidden, budget) = if filtering {
        // The hit list replaces the rows.
        let (link, issues) = linked(app);
        let mut walked = steps.clone();
        let found = panel::find::find_from(
            doc,
            tag,
            &mut walked,
            link,
            issues,
            &app.tag_fields.search,
            app.tag_fields.changed,
            app.tag_fields.unnamed,
        );
        let hits: Vec<Value> = found.hits.iter().map(|h| h.row.clone()).collect();
        (hits, 0, found.why.map(str::to_owned))
    } else {
        let (shown, hidden) = rows(app, tag, &element, at, &layout, Unnamed::AsShown { focus });
        (shown, hidden, None)
    };
    mark_level(&levels, &mut shown);
    let crumbs: Vec<String> = panel::row::breadcrumbs(doc, tag, &steps)
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    let mut header = crate::ui::tags::header(app, tag);
    if let Some(why) = budget {
        header.push(why);
    }
    let state = match doc.tag(tag) {
        None => "missing",
        Some(_) if crate::ui::tags::coverage(doc, tag).is_none() => "no_definition",
        Some(_) => "ready",
    };
    let editable = doc.tag(tag).is_some_and(|t| t.access == crate::app::tag_doc::Access::Edit);
    // The page's tabs (docs/apps/studio/tag-editing.md, "Tabs"), Changes
    // marked with the head's unsaved count and Live while a game takes edits.
    let address = app.tag_address(tag);
    let unsaved = match editable {
        true => crate::ui::tags::changes::unsaved(app, &mut Default::default(), tag),
        false => 0,
    };
    let unsaved = if unsaved == crate::ui::kit::view_head::UNCOUNTED { 0 } else { unsaved };
    let live = crate::ui::frame::live_mark(app, Some(tag));
    let tabs = address.as_ref().map_or_else(Vec::new, |a| crate::ui::frame::tabs_json(a, unsaved, live));
    let (shown_tab, shown_view) = app.tag_tab_shown(tag).map_or((None, None), |s| (Some(s.tab), s.view));
    let default_tab = address.as_ref().map(crate::app::frame::default_tab);
    let mut scope = crate::ui::frame::scope_json(app, tag);
    let read_only = scope.as_object_mut().and_then(|o| o.remove("read_only")).unwrap_or(Value::Null);
    Ok(json!({
        "tag": format!("{:#010x}", tag.0),
        "tabs": tabs,
        "tab": shown_tab,
        "view": shown_view,
        "default_tab": default_tab,
        "scope": scope,
        "state": state,
        "read_only": read_only,
        "path": element,
        "breadcrumbs": crumbs,
        "field": field,
        "search": app.tag_fields.search,
        "find_pick": app.tag_views.live.find.selected,
        "changed": app.tag_fields.changed,
        "unnamed": app.tag_fields.unnamed,
        "rows": shown,
        "unnamed_hidden": unnamed_hidden,
        "header": header,
        "aside_folded": app.frame.aside_folded,
        "compare": app.tag_fields.compare.id(),
        "location": super::tag_outline::location(app, tag),
    }))
}

/// Keep the same schema hit selected as the Names list and use the same
/// navigation action as its row. The filter remains visible.
fn pick_named_result(app: &mut App, tag: TagId, target: &str) -> Result<(), agent_proto::RpcError> {
    use crate::app::tag_view::{FindMode, FindScope};
    use crate::fields::find::Schema;

    if app.browsing().is_some() {
        return Err(err(code::REFUSED, "find_pick needs a tag in the open level"));
    }
    let query = app.tag_fields.search.clone();
    if app.tag_fields.changed || query.trim().is_empty() || query.trim_start().starts_with('=') {
        return Err(err(code::INVALID_PARAMS, "find_pick needs a Names query"));
    }
    let schema = Schema::of(app.shown_tags(), tag, &[]);
    let hits = schema.find(&query, app.tag_fields.unnamed);
    let mut matched = hits.into_iter().map(|hit| &schema.fields[hit.at]).filter(|field| {
        field.pattern.eq_ignore_ascii_case(target) || field.label.eq_ignore_ascii_case(target)
    });
    let field = matched.next().ok_or_else(|| {
        err(code::INVALID_PARAMS, format!("no name result {target:?}"))
    })?;
    if matched.next().is_some() {
        return Err(err(code::INVALID_PARAMS, format!("name result {target:?} is ambiguous, use its pattern")));
    }
    let path = field.first.clone().ok_or_else(|| err(code::REFUSED, "the named field has no entries"))?;
    let go = NavAction::Go { tag, path: Some(path), element: None };
    app.perform(Action::Navigate(go), false).map_err(refused)?;
    app.tag_fields.search = query.clone();
    let find = &mut app.tag_views.live.find;
    find.mode = FindMode::Names;
    find.scope = FindScope::Tag;
    find.last_query = query;
    find.allow = Some(panel::find::MAX_ELEMENTS);
    find.selected = Some(format!("*{}", field.pattern));
    find.hidden = false;
    Ok(())
}

/// The game link the panel's rows are drawn for, and the issues they
/// show: none with no game connected.
pub(super) fn linked(app: &App) -> (panel::Link, &IssueIndex) {
    let link = panel::Link::of(app);
    let issues = match (link, &app.pairing.link) {
        (panel::Link::Off, _) | (_, None) => IssueIndex::empty(),
        (_, Some(l)) => l.issues.as_ref(),
    };
    (link, issues)
}

const FIND: MethodDef = def(
    m::TAG_FIND,
    "The fields of a tag the filter row's search names, or that differ from the loaded file, as the panel's hit list holds them (fields::find): every element of every list from `path` (the root by default) to 12 lists below it and 5,000 list items, in the panel's order (`ranked`: best match first, label, then name or path, then value, then other text). `query`'s words match the label, the name, the path, the description, the type words, the choice and switch names, and the value text (a number, a choice, switches, the referenced tag's row text); a query starting with `=` matches the value text only; `changed` keeps only edited fields (both together intersect); `unnamed` leaves the unnamed rows out; `limit` cuts the hits and sets `truncated` with the budget's `why`. `mode` asks as the tag page's search does (docs/apps/studio/tag-editing.md, \"Finding a field\"): `names` answers `fields`, each field of the schema once with its `pattern` (lists as `[]`), the `path` of its first element, its `lists` and how many `elements` hold it; `values` walks the values (`refs` for references only) from list element `from` (default 0) for `budget` list elements (default 5,000), answering the hits, `searched` (elements walked so far), `total` and `next`, the `from` that continues the walk (null past the last element); `changed` answers the tag's change records whose path or draft value holds the words",
    r#"{"tag":"string|integer","query?":"string","path?":"string (a list element to search within, parts[1]; default the root)","changed?":"boolean","unnamed?":"boolean (default true)","ranked?":"boolean (default false)","limit?":"integer","mode?":"names|values|refs|changed","from?":"integer (values, refs)","budget?":"integer (values, refs)"}"#,
    r#"{"hits":"[{path, breadcrumbs, label, type, value, value_text, matched, on: label|name|value|text|spread}]","truncated":"boolean","why":"string|null (the budget's sentence when the walk stopped)","fields?":"[{label, pattern, path, lists, elements, on}] (names)","searched?":"integer","total?":"integer","next?":"integer|null (values, refs)","changes?":"[{path, words, draft, state, why}] (changed)"}"#,
    r#"{"tag":"itmc","query":"reload"}"#,
);

fn find(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let query = p.opt_str("query")?.unwrap_or_default();
    let path = p.opt_str("path")?.unwrap_or_default();
    let changed = match p.get("changed") {
        None => false,
        Some(v) => v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "changed: a boolean"))?,
    };
    let unnamed = match p.get("unnamed") {
        None => true,
        Some(v) => v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "unnamed: a boolean"))?,
    };
    let ranked = match p.get("ranked") {
        None => false,
        Some(v) => v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "ranked: a boolean"))?,
    };
    let limit = p.opt_usize("limit")?;
    match p.opt_str("mode")? {
        None => {}
        Some(mode @ ("names" | "values" | "refs" | "changed")) => {
            return find_mode(app, p, tag, mode, query, path, unnamed);
        }
        Some(other) => {
            return Err(err(code::INVALID_PARAMS, format!("mode: names, values, refs or changed, not {other:?}")));
        }
    }
    let (link, issues) = linked(app);
    let mut found = panel::find::find(app.shown_tags(), tag, path, link, issues, query, changed, unnamed)
        .map_err(|e| err(code::INVALID_PARAMS, format!("path: {e}")))?;
    if ranked {
        panel::find::rank(&mut found.hits);
    }
    let total = found.hits.len();
    let shown = limit.unwrap_or(total).min(total);
    let hits: Vec<Value> = found.hits[..shown]
        .iter()
        .map(|h| {
            json!({
                "path": h.row["path"],
                "breadcrumbs": h.breadcrumbs,
                "label": h.row["label"],
                "type": h.row["type"],
                "value": h.row["value"],
                "value_text": h.value,
                "matched": h.matched,
                "on": h.on.id(),
            })
        })
        .collect();
    Ok(json!({
        "hits": hits,
        "truncated": shown < total || found.truncated,
        "why": found.why,
    }))
}

/// `tag.find` with a `mode`: the tag page's three searches
/// (`fields::find`'s `Schema`, `ValueWalk` and `changed`).
fn find_mode(app: &mut App, p: &P, tag: TagId, mode: &str, query: &str, path: &str, unnamed: bool) -> Reply {
    let steps = tag_api::element_steps(app.shown_tags(), tag, path).map_err(|e| err(code::INVALID_PARAMS, format!("path: {e}")))?;
    match mode {
        "names" => {
            let schema = panel::find::Schema::of(app.shown_tags(), tag, &steps);
            let fields: Vec<Value> = schema
                .find(query, unnamed)
                .into_iter()
                .map(|h| {
                    let f = &schema.fields[h.at];
                    json!({
                        "label": f.label,
                        "pattern": f.pattern,
                        "path": f.first,
                        "lists": f.lists,
                        "elements": f.elements,
                        "on": h.on.id(),
                    })
                })
                .collect();
            Ok(json!({ "hits": [], "truncated": false, "why": null, "fields": fields }))
        }
        "changed" => {
            let records = app.tag_records(Some(tag), false);
            let root = steps.last().map_or(String::new(), |s| s.path.clone());
            let changes: Vec<Value> = panel::find::changed(&records, tag, &root, query)
                .into_iter()
                .map(|r| {
                    json!({
                        "path": r.addr.path.as_str(),
                        "words": r.addr.path.words(),
                        "draft": r.draft,
                        "state": r.state.word(),
                        "why": r.state.why(),
                    })
                })
                .collect();
            Ok(json!({ "hits": [], "truncated": false, "why": null, "changes": changes }))
        }
        _ => {
            let from = p.opt_usize("from")?.unwrap_or(0);
            let budget = p.opt_usize("budget")?.unwrap_or(5_000).max(1);
            let (link, issues) = linked(app);
            let doc = app.shown_tags();
            let mut walk = panel::find::ValueWalk::new(doc, tag, steps, query, mode == "refs", unnamed);
            // The cursor: walk to `from` (its hits, the scope's own fields'
            // too, were answered by the call before), then `budget` more.
            let before = if from > 0 {
                walk.step(doc, link, issues, from);
                walk.hits.len()
            } else {
                0
            };
            walk.step(doc, link, issues, budget);
            let hits: Vec<Value> = walk.hits[before..]
                .iter()
                .map(|h| {
                    json!({
                        "path": h.row["path"],
                        "breadcrumbs": h.breadcrumbs,
                        "label": h.row["label"],
                        "type": h.row["type"],
                        "value": h.row["value"],
                        "value_text": h.value,
                        "matched": h.matched,
                        "on": h.on.id(),
                    })
                })
                .collect();
            Ok(json!({
                "hits": hits,
                "truncated": !walk.done,
                "why": null,
                "searched": walk.searched,
                "total": walk.total,
                "next": (!walk.done).then_some(walk.searched),
            }))
        }
    }
}

/// A `show_as` param, `{path, as}`, as the settings key and the view (none
/// for the guess).
fn show_as(
    doc: &crate::app::TagDoc,
    tag: TagId,
    choice: &Value,
) -> Result<(String, Option<panel::View>), agent_proto::RpcError> {
    let bad = |why: String| err(code::INVALID_PARAMS, format!("show_as: {why}"));
    let path = choice
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| bad("give the unnamed value's path".into()))?;
    let (_, _, f) = tag_api::resolve(doc, tag, path).map_err(|e| bad(format!("{path}: {e}")))?;
    if !matches!(f.kind, Kind::Unknown { .. }) {
        return Err(bad(format!("{path} is not an unnamed value")));
    }
    let chosen = match choice.get("as") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_str()
                .and_then(panel::View::from_id)
                .ok_or_else(|| bad("as: decimal, whole_number, hex or null".into()))?,
        ),
    };
    let named = tag_api::named_path(doc, tag, path).map_err(bad)?;
    let prefix = named.rsplit_once('.').map_or(String::new(), |(e, _)| format!("{e}."));
    let group = doc.tag(tag).map_or(FourCC(*b"????"), |t| t.group);
    Ok((panel::show_as_key(group, &prefix, f.offset), chosen))
}

const CHOICES: MethodDef = def(
    m::TAG_CHOICES,
    "What the field panel lists in a picker: enum values, switches, reference targets or formats for unnamed values. A reference lists allowed kinds and tags, likely links with the number of comparable tags that use each, and recently linked tags. Query narrows by words in the name, group or path. Kind is a group code. Limit applies to the full tags list and sets truncated.",
    r#"{"tag":"string|integer","path":"string (a tag.set path)","query?":"string","kind?":"string (a group code)","limit?":"integer"}"#,
    r#"{"values?":"[{value,name}]","bits?":"[{bit,name,label,on}]","kinds?":"[{group,name}]","tags?":"[{id,group,name}]","likely?":"[{id: string|null,group,name,uses,off: string|null}]","likely_ready?":"boolean","likely_why?":"string|null","recent?":"[{id,group,name}]","text_why?":"string|null","truncated?":"boolean","views?":"[{id,name}]","shown?":"string"}"#,
    r#"{"tag":"itmc","path":"entries[0].object"}"#,
);

fn choices(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let path = p.str("path")?;
    let query = p.opt_str("query")?.unwrap_or_default();
    let limit = p.opt_usize("limit")?;
    let kind = match p.opt_str("kind")? {
        None => None,
        Some(k) => Some(
            tags::defs::parse_fourcc(k)
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("kind: {k} is not a group code")))?,
        ),
    };
    let doc = app.shown_tags();
    let (at, _, f) = tag_api::resolve(doc, tag, path)
        .map_err(|e| err(code::INVALID_PARAMS, format!("{path}: {e}")))?;
    let a = at + f.offset;
    let now = doc.read(tag, a, f.kind.width()).unwrap_or_default();
    let word = |n: usize| now.iter().take(n).rev().fold(0u64, |v, x| v << 8 | u64::from(*x));
    match &f.kind {
        Kind::Enum { values, .. } => {
            let listed: Vec<Value> = picker::values(values, query)
                .into_iter()
                .map(|c| json!({ "value": c.value, "name": c.name }))
                .collect();
            Ok(json!({ "values": listed }))
        }
        Kind::Flags { bytes: width, bits } => {
            let n = usize::from(*width);
            let v = word(n);
            let listed: Vec<Value> = picker::bits(bits, 8 * n as u32)
                .into_iter()
                .map(|b| {
                    let on = v >> b.bit & 1 == 1;
                    json!({ "bit": b.bit, "name": b.name, "label": b.label, "on": on })
                })
                .collect();
            Ok(json!({ "bits": listed }))
        }
        Kind::TagRef { groups } | Kind::Datum { groups } => {
            use crate::app::graph::LinkPeers;
            app.request_link_peers(tag);
            let doc = app.shown_tags();
            let kinds: Vec<Value> = picker::kinds(doc, groups)
                .into_iter()
                .map(|g| {
                    let name = panel::row::kind_words(doc, g);
                    json!({ "group": tags::defs::fourcc_text(g), "name": name })
                })
                .collect();
            let text = (!query.trim().is_empty()
                && kind.is_none_or(|group| &group.0 == b"unic")
                && (groups.is_empty() || groups.contains(&FourCC(*b"unic"))))
                .then(|| app.picker_text());
            let all = picker::tags_for(doc, Some(tag), groups, kind, query, text.as_ref().and_then(|r| r.as_ref().ok()));
            let shown = limit.unwrap_or(all.len()).min(all.len());
            let item = |t: &crate::app::tag_doc::TagEntry| json!({
                "id": format!("{:#010x}", t.id.0),
                "group": tags::defs::fourcc_text(t.group),
                "name": t.name,
            });
            let indexed = app.likely_links(tag, path);
            let (peers, why): (&[_], Option<&str>) = match &indexed {
                LinkPeers::Ready(links) => (links, None),
                LinkPeers::Reading => (&[], Some("Reading likely links")),
                LinkPeers::Unavailable(why) => (&[], Some(why)),
            };
            let (likely, recent) = picker::link_choices(&all, peers, &app.frame.recent_links, |key| {
                picker::external_match(doc, groups, kind, query, key)
            });
            let likely: Vec<_> = likely.into_iter().map(|link| json!({
                "id": link.tag.map(|t| format!("{:#010x}", t.id.0)),
                "group": tags::defs::fourcc_text(link.key.group),
                "name": link.key.path,
                "uses": link.uses,
                "off": link.tag.is_none().then_some(picker::EXTERNAL),
            })).collect();
            let recent: Vec<_> = recent.into_iter().map(item).collect();
            let listed: Vec<_> = all[..shown].iter().map(|t| item(t)).collect();
            Ok(json!({ "kinds": kinds, "tags": listed, "truncated": shown < all.len(),
                "likely": likely, "likely_ready": why.is_none(), "likely_why": why, "recent": recent,
                "text_why": text.and_then(Result::err) }))
        }
        Kind::StringId => Ok(tag_api::string_choices(doc, query, limit)),
        Kind::Unknown { len } => {
            let group = doc.tag(tag).map_or(FourCC(*b"????"), |t| t.group);
            let named = tag_api::named_path(doc, tag, path)
                .map_err(|e| err(code::INVALID_PARAMS, e))?;
            let prefix = named.rsplit_once('.').map_or(String::new(), |(e, _)| format!("{e}."));
            let kept = panel::show_as_key(group, &prefix, f.offset);
            let v = word(4) as u32;
            let listed: Vec<Value> = picker::views(*len)
                .into_iter()
                .map(|to| json!({ "id": to.id(), "name": to.words() }))
                .collect();
            let shown = panel::shown_as(&app.tag_fields, &kept, &f, v).id();
            Ok(json!({ "views": listed, "shown": shown }))
        }
        other => Err(err(
            code::INVALID_PARAMS,
            format!(
                "{path}: a {} field has no choices",
                panel::row::type_words(other).to_ascii_lowercase()
            ),
        )),
    }
}

const BYTES: MethodDef = def(
    m::TAG_BYTES,
    "The bytes of a tag's element (the root, or a block element such as `parts[1]`), of one field (a tag.set path) or of a range (`offset`, `len`), as the Bytes lens shows them: the address, the offset from the tag's start, the size, the bytes now and in the loaded file as hex, the element's field spans and the runs changed from the file. `structure` lists the fields over the bytes as the lens tints them (with block and data targets and referenced tags); `at` reads the bytes there as every type the inspector shows (`big` for big-endian); `find` with `find_as` (hex, text, i32, u32, f32, string_id, tag_ref, tag_id) finds every place in the tag",
    r#"{"tag":"string|integer","path?":"string (an element or a field; default the root)","offset?":"integer (a range from the tag's start, instead of path)","len?":"integer (default to the tag's end, at most 65536)","structure?":"bool","at?":"integer (an offset from the tag's start)","big?":"bool","find?":"string","find_as?":"string (default hex)"}"#,
    r#"{"address":"integer","offset":"integer","size":"integer","hex":"string","file_hex":"string|null","spans":"[{offset,size,name,named}]","changed":"[{offset,len}]","fields?":"[{offset,len,path,tone,type,value,target?:{offset,count},tag?}]","fields_truncated?":"bool","readings?":"{at,big,field,values:{i8,u8,i16,u16,i32,u32,i64,u64,f32,angle,string_id,tag_ref,tag_id,fourcc,string}}","find?":"{hits:[offset],truncated}"}"#,
    r#"{"tag":"itmc","offset":0,"len":64,"structure":true,"at":0}"#,
);

const RESET: MethodDef = def(
    m::TAG_RESET,
    "Put a field back to its value in the loaded file, as a press on what a changed field was does: one undo step, none when it already has that value. Lists and data are refused (put back their elements or bytes)",
    r#"{"tag":"string|integer","path":"string (a tag.set path)"}"#,
    r#"{"value":"any (the field's value now)","path?":"string (the entry went elsewhere in a list the game searches by name)"}"#,
    r#"{"tag":"itmc","path":"respawn_time"}"#,
);

fn bytes(app: &mut App, p: &P) -> Reply {
    use crate::app::byte_map::{self, FindMode, Query};
    let tag = resolve(app, p)?;
    let path = p.opt_str("path")?.unwrap_or_default();
    let word = |k: &str| -> Result<Option<u32>, agent_proto::RpcError> {
        p.opt_u64(k)?
            .map(|n| u32::try_from(n).map_err(|_| err(code::INVALID_PARAMS, format!("{k}: {n} is too big"))))
            .transpose()
    };
    let offset = word("offset")?;
    if offset.is_some() && !path.is_empty() {
        return Err(err(code::INVALID_PARAMS, "path or offset, not both"));
    }
    let len = word("len")?;
    if len.is_some() && offset.is_none() {
        return Err(err(code::INVALID_PARAMS, "len goes with offset"));
    }
    let find = match p.opt_str("find")? {
        Some(text) => {
            let id = p.opt_str("find_as")?.unwrap_or("hex");
            let mode = FindMode::by_id(id).ok_or_else(|| {
                let ids: Vec<&str> = FindMode::ALL.iter().map(|m| m.id()).collect();
                err(code::INVALID_PARAMS, format!("find_as: one of {}", ids.join(", ")))
            })?;
            Some((text, mode))
        }
        None => None,
    };
    let q = Query {
        path,
        range: offset.map(|o| (o, len)),
        fields: p.bool("structure")?,
        at: word("at")?,
        big: p.bool("big")?,
        find,
    };
    byte_map::bytes_json(app.shown_tags(), tag, &q).map_err(|e| err(code::INVALID_PARAMS, format!("{path}: {e}")))
}

fn reset(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let path = p.str("path")?;
    if app.session.scenario().is_some_and(|s| s.tag == tag) {
        return Err(err(code::REFUSED, "the scenario's fields are the Scenario tool's"));
    }
    let action = tag_api::reset(app.shown_tags(), tag, path)
        .map_err(|e| err(code::INVALID_PARAMS, format!("{path}: {e}")))?;
    let mut moved = path.to_owned();
    if let Some(action) = action {
        perform(app, action)?;
        moved = app.shown_tags().sorted_path(tag, path);
    }
    let (at, _, f) = tag_api::resolve(app.shown_tags(), tag, &moved)
        .map_err(|e| err(code::REFUSED, e))?;
    let mut reply = json!({ "value": tag_api::value(app.shown_tags(), tag, at, &f) });
    if moved != path {
        reply["path"] = json!(moved);
    }
    Ok(reply)
}

const ELEMENTS: MethodDef = def(
    m::TAG_ELEMENTS,
    "A list's entries as rows to read: each with its index, a readable title (a name, string ID, reference or palette name, else the element type), its field path and the two `facts` that tell it from the others (app::tag_rows: the choices, switches, names and numbers that vary most across the list, `text` as the row reads it: `Magazine 1`, `Automatic`). `filter` keeps the rows whose index, title or facts hold all its words. `offset` and `limit` page them, or `around` puts that entry in the middle of the page (without a filter); `offset` in the reply is where the page starts. A page reads its own rows only, however long the list",
    r#"{"tag":"string|integer","path":"string (a list, parts or parts[0].bones)","filter?":"string","offset?":"integer","limit?":"integer","around?":"integer (an entry's index)"}"#,
    r#"{"count":"integer","capacity":"integer","offset":"integer","elements":"[{index,title,path,facts:[{field,label,text}]}]","truncated":"boolean"}"#,
    r#"{"tag":"itmc","path":"entries"}"#,
);

/// Rows a page around an entry has when no `limit` says.
const PAGE: usize = 50;

fn elements(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let path = p.str("path")?;
    let filter = p.opt_str("filter")?.unwrap_or_default();
    let limit = p.opt_usize("limit")?;
    let doc = app.shown_tags();
    let bad = |e: String| err(code::INVALID_PARAMS, format!("{path}: {e}"));
    let list = structure::list(doc, tag, path).map_err(bad)?;
    let named = tag_api::named_path(doc, tag, path).map_err(bad)?;
    let (offset, limit) = match p.opt_usize("around")? {
        None => (p.opt_usize("offset")?.unwrap_or(0), limit.unwrap_or(usize::MAX)),
        Some(_) if !filter.trim().is_empty() || p.has("offset") => {
            return Err(bad("around: finds an entry in the whole list, without a filter or an offset".into()));
        }
        Some(i) if i >= list.count as usize => {
            return Err(bad(format!("around: the list has {} entries", list.count)));
        }
        Some(i) => {
            let limit = limit.unwrap_or(PAGE);
            (tag_rows::offset_around(list.count, i as u32, limit), limit)
        }
    };
    let page = tag_rows::page(doc, tag, &list, filter, offset, limit);
    Ok(json!({
        "count": list.count,
        "capacity": list.capacity,
        "offset": offset,
        "elements": tag_rows::rows_json(&page, &named),
        "truncated": page.more,
    }))
}

const CHAIN: MethodDef = MethodDef {
    name: m::TAG_CHAIN,
    summary: "The inspector's tag tree for a placement or tag, including in-memory tag edits; each node's `uses` counts the placements and tags that use it — what an edit to it changes (tag.uses lists them)",
    params: r#"{"block?":"string","index?":"integer","tag?":"string|integer","depth?":"integer (default 3, max 8)"}"#,
    result: r#"{"root":"{tag,group,name,display_name,via,label,where,cache,variant,cycle,uses:{placements,tags},children:[node]}|null","truncated":"boolean"}"#,
    example: r#"{"block":"weapons","index":0}"#,
    planned: None,
};

const USES: MethodDef = def(
    m::TAG_USES,
    "Where a tag is used (tag_api::uses): the tags that refer to it — transitively, so the object tags whose chains run through it are named, each entry with the field path one step closer to it — and the placements whose palette entry reaches it, from the reverse reference index cached in the document (a reference edit rebuilds it; a block edit changes the placements). `highlight: true` outlines the placements in the viewport until the next highlight or selection. The live objects whose definition reaches it are read when a game is paired",
    r#"{"tag":"string|integer","highlight?":"boolean"}"#,
    r#"{"tags":"[{tag, group, name, display_name, via}]","placements":"[{block, index}]","objects":"[]"}"#,
    r#"{"tag":"itmc"}"#,
);

fn uses(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let highlight = match p.get("highlight") {
        None => None,
        Some(v) => Some(
            v.as_bool()
                .ok_or_else(|| err(code::INVALID_PARAMS, "highlight: a boolean"))?,
        ),
    };
    let scenario = app.session.scenario();
    let found = tag_api::uses(app.shown_tags(), scenario, tag);
    let answer = found.json(app.shown_tags());
    if let Some(on) = highlight {
        let placements = if on { found.placements.iter().map(|p| (p.kind, p.index)).collect() } else { Default::default() };
        app.set_highlighted_uses(placements);
    }
    Ok(answer)
}

fn chain(app: &mut App, p: &P) -> Reply {
    let depth = p.opt_u64("depth")?.unwrap_or(tag_api::DEFAULT_DEPTH as u64);
    if depth > tag_api::MAX_DEPTH as u64 {
        return Err(err(code::INVALID_PARAMS, format!("depth: at most {}", tag_api::MAX_DEPTH)));
    }
    let (doc, root) = match (p.has("block"), p.has("index"), p.get("tag")) {
        (true, true, None) => {
            let (kind, index) = p.entry(app)?;
            sync_open_tags(app)?;
            let root = tag_api::placement_root(super::scenario::open(app)?, kind, index);
            (&app.tags, root)
        }
        (false, false, Some(want)) => {
            if app.browsing().is_none() {
                sync_open_tags(app)?;
            }
            let doc = app.shown_tags();
            let id = tag_api::lookup(doc, want).map_err(|e| err(code::INVALID_PARAMS, e))?;
            (doc, Some((id, "")))
        }
        _ => return Err(err(code::INVALID_PARAMS, "supply block and index, or tag")),
    };
    Ok(tag_api::chain(doc, root, depth as usize).json(doc, app.session.scenario()))
}

pub(super) fn sync_open_tags(app: &mut App) -> Result<(), agent_proto::RpcError> {
    super::scenario::open(app)?;
    app.sync_tags();
    if let Some(e) = &app.tags.error {
        return Err(err(code::FAILED, format!("the tag editor could not read the map: {e}")));
    }
    Ok(())
}

/// The most blank elements one `tag.block.insert` makes.
const MOST_INSERTED: usize = 4096;

const BLOCK_INSERT: MethodDef = def(
    m::TAG_BLOCK_INSERT,
    "Insert a blank element into a tag block at `index`, or `count` of them (up to 4096), as the form's Insert does before the element shown: the element there and the later ones move up, and `index` equal to the count appends. One undo step with the index fields into the list (`renumbered`). Refused with the reason where the block has no room in its source (and growth is off), past the count, and on the scenario's placement lists (scenario.add)",
    r#"{"tag":"string|integer","path":"string (a block, parts or parts[0].bones)","index":"integer","count?":"integer (default 1)"}"#,
    r#"{"count":"integer|null (the block's elements now)","index":"integer (the first new element)"}"#,
    r#"{"tag":"weap","path":"parts","index":0}"#,
);

const BLOCK_CLEAR: MethodDef = def(
    m::TAG_BLOCK_CLEAR,
    "Remove every element of a tag block, as the form's Delete all does: one undo step, and the block keeps the room it had in its source. Refused on a block with no elements and on the scenario's placement lists (scenario.delete)",
    r#"{"tag":"string|integer","path":"string (a block)"}"#,
    r#"{"count":"integer|null (0)","removed":"integer"}"#,
    r#"{"tag":"weap","path":"parts"}"#,
);

const BLOCK_MOVE: MethodDef = def(
    m::TAG_BLOCK_MOVE,
    "Move an element of a tag block to another index, or a chunk of it (`indices` in place of `from`: they go together in the list's order, the first to `to`), as dragging it in the form's element strip does (and its Move up and Move down): the others keep their order, nothing is added or removed, one undo step, the index fields into the list following their elements (`renumbered`). Refused with the reason on a tag that is not written here, past the count, where it already is, and on the scenario's placement lists",
    r#"{"tag":"string|integer","path":"string (a block, parts or parts[0].bones)","from?":"integer","indices?":"[integer]","to":"integer"}"#,
    r#"{"count":"integer|null (the block's elements)","index":"integer (where the element, or the chunk's first, is now)"}"#,
    r#"{"tag":"weap","path":"parts","from":0,"to":1}"#,
);

const TABLE: MethodDef = def(
    m::TAG_TABLE,
    "A page of a list's element table, as the Tags tool's form draws it (fields::table): the rows `from` to `from + count` in the table's order, each with its real index, its title (equal titles told apart by the first field that differs), its columns' values with fixed strings decoded as text and whether it differs from the file. `columns` picks the fields shown (the first four scalar or fixed text fields by default), `filter` keeps the rows whose index, title or columns hold every word (`=0.65` matches a value), `changed` only the changed elements, and `sort` orders by `index`, `title` or a field (a leading `-` sorts down); sorting is a view and the indices stay the list's. `matched` counts the rows kept; `opens` is how the form opens the list by its count (empty, element, or a list). The head: `head` the count and room (`893 of 2,048`), `destination` where its commands' changes are kept (package or export_map), `full`, and `commands`, why Add, Insert, Duplicate and Delete at element `at` are off (null for one that is on). `index_fields` lists the fields that hold an index into the list. `compare: [a, b]` adds the two elements' fields side by side",
    r#"{"tag":"string|integer","path":"string (a list, parts or parts[0].bones)","columns?":"[string]","filter?":"string","changed?":"boolean","sort?":"string (index, title or a field name; -name sorts down)","from?":"integer","count?":"integer (default 50)","at?":"integer (the element the commands act on, default 0)","compare?":"[integer, integer]"}"#,
    r#"{"count":"integer","capacity":"integer","matched":"integer","opens":"empty|element|list","columns":"[string]","rows":"[{index,title,cells,changed}]","head":"string","destination":"package|export_map","full":"boolean","commands":"{add,insert,duplicate,delete: string|null}","index_fields":"[{path,value}]","compare?":"{differing,rows:[{field,label,left,right,differs}]}"}"#,
    r#"{"tag":"weap","path":"parts"}"#,
);

/// `tag.table`: a page of a list's element table and its head.
fn table(app: &mut App, p: &P) -> Reply {
    use panel::table::{Sort, SortBy, View};
    let tag = resolve(app, p)?;
    let path = p.str("path")?;
    let doc = app.shown_tags();
    let bad = |e: String| err(code::INVALID_PARAMS, format!("{path}: {e}"));
    let l = structure::list(doc, tag, path).map_err(bad)?;
    let list = panel::row::List { count: l.count, address: l.address, capacity: l.capacity };
    let mut view = View {
        filter: p.opt_str("filter")?.unwrap_or_default().to_owned(),
        changed_only: p.bool("changed")?,
        ..View::default()
    };
    if let Some(columns) = p.get("columns") {
        let names: Vec<String> = columns
            .as_array()
            .ok_or_else(|| bad("columns is a list of field names".into()))?
            .iter()
            .map(|v| v.as_str().map(str::to_owned).ok_or_else(|| bad("columns is a list of field names".into())))
            .collect::<Result<_, _>>()?;
        if let Some(unknown) = names.iter().find(|n| !l.child.fields.iter().any(|f| &f.name == *n)) {
            return Err(bad(format!("no field {unknown} in its elements")));
        }
        view.columns = Some(names);
    }
    if let Some(sort) = p.opt_str("sort")? {
        let (descending, key) = match sort.strip_prefix('-') {
            Some(key) => (true, key),
            None => (false, sort),
        };
        let by = match key {
            "index" => SortBy::Index,
            "title" => SortBy::Title,
            name if l.child.fields.iter().any(|f| f.name == name) => SortBy::Field(name.to_owned()),
            name => return Err(bad(format!("sort by index, title or a field of its elements, not {name}"))),
        };
        view.sort = Some(Sort { by, descending });
    }
    let from = p.opt_usize("from")?.unwrap_or(0);
    let count = p.opt_usize("count")?.unwrap_or(50);
    let at = p.opt_usize("at")?.unwrap_or(0) as u32;
    let page = panel::table::page(doc, tag, l.pair, &list, &l.child, &view, from, count);
    let mut out = page.json();
    let why = |op: BlockOp| structure::refusal(doc, tag, &l, &Op::Block(op));
    out["head"] = json!(structure::count_words(l.count, l.capacity));
    out["destination"] = json!(structure::destination(doc, tag, &l, &Op::Block(BlockOp::Add)).id());
    out["full"] = json!(structure::is_full(doc, tag, &l));
    out["commands"] = json!({
        "add": why(BlockOp::Add),
        "insert": why(BlockOp::Insert(at)),
        "duplicate": why(BlockOp::Duplicate(at)),
        "delete": why(BlockOp::Remove(at)),
    });
    out["index_fields"] = structure::index_refs(doc, tag, path)
        .iter()
        .map(|r| json!({ "path": r.path, "value": r.value }))
        .collect();
    if let Some(pair) = p.get("compare") {
        let two: Vec<u32> = pair
            .as_array()
            .filter(|a| a.len() == 2)
            .map(|a| a.iter().filter_map(Value::as_u64).map(|i| i as u32).collect())
            .unwrap_or_default();
        let [a, b] = two[..] else {
            return Err(bad("compare is two element indices".into()));
        };
        if a >= l.count || b >= l.count {
            return Err(bad(format!("compare indices run from 0 to {}", l.count.saturating_sub(1))));
        }
        let side = |i: u32| panel::compare::Side { tag, at: l.address + i * l.child.size };
        out["compare"] = panel::compare::json(&panel::compare::lines(doc, &l.child, side(a), side(b)));
    }
    Ok(out)
}

/// Run a list command the way the form's bar does (`app::tag_structure`:
/// a deep copy, the index fields into the list renumbered, one undo step);
/// a refusal is `REFUSED` with its reason and changes nothing.
fn list_command(app: &mut App, tag: TagId, path: &str, op: Op) -> Result<structure::Outcome, agent_proto::RpcError> {
    app.structure(structure::Command { tag, path: path.to_owned(), op })
        .map_err(|e| err(code::REFUSED, format!("{path}: {e}")))
}

/// A list command's reply with what it did besides: the index fields it
/// `renumbered`, the index numbers in pasted elements left `unchecked` and
/// what a copy `copied`, each only when there was any; and `sorted` with the
/// new entry's real `index` when the game searches the list by name.
pub(super) fn with_outcome(mut reply: Value, done: &structure::Outcome) -> Value {
    if done.sorted {
        reply["index"] = json!(done.index);
        reply["sorted"] = json!(true);
    }
    if done.renumbered > 0 {
        reply["renumbered"] = json!(done.renumbered);
    }
    if done.unchecked > 0 {
        reply["unchecked"] = json!(done.unchecked);
    }
    if !done.copied.is_empty() {
        reply["copied"] = json!({
            "lists": done.copied.lists,
            "elements": done.copied.elements,
            "data": done.copied.data,
        });
    }
    reply
}

const REFERENCE: MethodDef = def(
    m::TAG_REFERENCE,
    "A tag reference row as the field panel draws it (fields::reference): the tag it names (`target`, null for no tag; `missing` when the map lacks the tag its datum names), its `state` (set, none, unused for a reserved zero, which is shown only and has no Clear, or missing), the row's `text`, the `kinds` it takes, and `buttons`, why each of its four buttons is off (null for one that is on): `pick` (the ... dialog; tag.choices lists it and tag.set picks), `open` (tag.open), `import` (a bundle over the tag it names; tag.import with `tag`) and `clear`. `clear: true` presses Clear first: the reference names no tag and keeps its kind, one undo step, none when it names no tag already",
    r#"{"tag":"string|integer","path":"string (a tag.set path to a tag reference)","clear?":"boolean"}"#,
    r#"{"target":"{id,group,name}|null","missing":"boolean","state":"set|none|unused|missing","text":"string","placeholder":"string","kinds":"[{group,name}]","buttons":"{pick,open,import,clear: string|null}","cleared?":"boolean (with clear: whether a step was made)"}"#,
    r#"{"tag":"weap","path":"parts[0].item"}"#,
);

const FORM: MethodDef = def(
    m::TAG_FORM,
    "Drive and read the Tags tool's one-page form (fields::form) for a tag's element (`path`, a list element such as parts[1]; the root by default). `open` and `close` take list paths of that element to open or fold (`open` on an empty list does nothing); `all` opens or folds every list of the element (`closed` folds the lists inside them too); `element` picks the element a list shows, and opens the bar. Its optional `picked` includes the index shown. Give `search` to open the drop-down with that text on the next draw, an empty string for all entries. A side list stays beside the fields. With none it only reads. `blocks` is the element's bars in the page's order: each list's path, label, count and capacity, whether it is open, the element shown (`element`, `element_text` as the drop-down reads, `position` as `1 of 2`) and `buttons`, why each of Add, Insert, Duplicate, Delete and Delete all is off (null for one that is on; tag.block.add, .insert, .duplicate, .remove and .clear run them). `level` is what a list holds of the open level's own (tag.level.list has each value; tag.data's rows say it for a field): how many `values`, its nested lists' included, whether its `entries` are the level's own, and the words that say so; null for none. `notes` is the section notes the page shows in boxes. `in_project` is whether the tag differs from the disc's (its first edit brought it into the project; the head's scope chip and the Changes tab show its edits)",
    r#"{"tag":"string|integer","path?":"string","open?":"[string]","close?":"[string]","all?":"open|closed","element?":"{path: string, index: integer, picked?: [integer], search?: string}"}"#,
    r#"{"tag":"string","path":"string","in_project":"boolean","blocks":"[{path,label,count,capacity,open,element:integer|null,element_text:string|null,position,buttons:{add,insert,duplicate,delete,delete_all},level:{values,entries:boolean,text}|null}]","notes":"[{section,title,text}]"}"#,
    r#"{"tag":"weap","open":["parts"]}"#,
);

/// `tag.reference`: the row, after its Clear when asked.
fn reference(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let path = p.str("path")?;
    let clear = p.bool("clear")?;
    let mut cleared = None;
    if clear {
        let action = panel::reference::clear_action(app.shown_tags(), tag, path)
            .map_err(|e| err(code::REFUSED, format!("{path}: {e}")))?;
        cleared = Some(action.is_some());
        if let Some(action) = action {
            perform(app, action)?;
        }
    }
    let mut row = panel::reference::row_json(app.shown_tags(), tag, path)
        .map_err(|e| err(code::INVALID_PARAMS, format!("{path}: {e}")))?;
    if let Some(cleared) = cleared {
        row["cleared"] = json!(cleared);
    }
    Ok(row)
}

/// `tag.form`: the form's state for an element, after the changes asked.
fn form(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let path = p.opt_str("path")?.unwrap_or_default();
    let bad = |what: &str, why: String| err(code::INVALID_PARAMS, format!("{what}: {why}"));
    let doc = app.shown_tags();
    let (at, layout) =
        tag_api::field_element(doc, tag, path).map_err(|e| err(code::REFUSED, e))?;
    let element = tag_api::named_path(doc, tag, path).map_err(|e| bad("path", e))?;
    let prefix = if element.is_empty() {
        String::new()
    } else {
        format!("{element}.")
    };
    // The lists of the element, by path, with their counts.
    let lists: Vec<(String, u32)> =
        panel::form::bars(doc, tag, at, &layout, &prefix, &app.tag_fields.form)
            .into_iter()
            .map(|b| (b.path, b.count))
            .collect();
    let list = |what: &str, given: &str| -> Result<(String, u32), agent_proto::RpcError> {
        let named = tag_api::named_path(doc, tag, given).map_err(|e| bad(what, e))?;
        lists
            .iter()
            .find(|(path, _)| *path == named)
            .cloned()
            .ok_or_else(|| bad(what, format!("{given} is not a list of this element")))
    };
    let paths = |what: &str| -> Result<Vec<(String, u32)>, agent_proto::RpcError> {
        let Some(v) = p.get(what) else {
            return Ok(Vec::new());
        };
        let given = v
            .as_array()
            .ok_or_else(|| bad(what, "a list of list paths".into()))?;
        given
            .iter()
            .map(|g| {
                let g = g
                    .as_str()
                    .ok_or_else(|| bad(what, "a list of list paths".into()))?;
                list(what, g)
            })
            .collect()
    };
    let open = paths("open")?;
    let close = paths("close")?;
    let all = match p.opt_str("all")? {
        None => None,
        Some("open") => Some(true),
        Some("closed") => Some(false),
        Some(other) => return Err(bad("all", format!("{other}: open or closed"))),
    };
    let pick = match p.get("element") {
        None => None,
        Some(v) => {
            let given = v
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| bad("element", "give the list's path".into()))?;
            let index = v
                .get("index")
                .and_then(Value::as_u64)
                .ok_or_else(|| bad("element", "give the element's index".into()))?;
            let (named, count) = list("element", given)?;
            if index >= u64::from(count) {
                return Err(bad("element", format!("{given} has {count} elements")));
            }
            let index = index as u32;
            let mut picked = vec![index];
            if let Some(values) = v.get("picked") {
                let invalid = || bad("element", "picked must list valid indices including the entry shown".into());
                picked = values.as_array().ok_or_else(invalid)?.iter().map(|value| {
                    let i = value.as_u64().filter(|i| *i < u64::from(count)).ok_or_else(invalid)?;
                    Ok(i as u32)
                }).collect::<Result<Vec<_>, agent_proto::RpcError>>()?;
                picked.sort_unstable();
                picked.dedup();
                if !picked.contains(&index) {
                    return Err(invalid());
                }
            }
            let search = match v.get("search") {
                None => None,
                Some(Value::String(text)) if count > 1 => Some(text.clone()),
                Some(_) => return Err(bad("element", "search takes text on a list of at least two entries".into())),
            };
            Some((named, index, picked, search))
        }
    };
    let shown = &mut app.tag_fields.form;
    match all {
        Some(true) => {
            for (path, _) in &lists {
                shown.set_open(tag, path, true);
            }
        }
        Some(false) => shown.fold_under(tag, &prefix),
        None => {}
    }
    for (path, _) in &open {
        shown.set_open(tag, path, true);
    }
    for (path, _) in &close {
        shown.set_open(tag, path, false);
    }
    if let Some((path, index, picked, search)) = pick {
        shown.set_element(tag, &path, index);
        shown.set_open(tag, &path, true);
        shown.picker = Some(panel::form::Picker { tag, path, picked, search });
    }
    let paths: Vec<String> = lists.into_iter().map(|(path, _)| path).collect();
    // None of a map without a name of its own.
    let levels = app.list_levels(tag, &paths).unwrap_or_default();
    let doc = app.shown_tags();
    let blocks: Vec<Value> =
        panel::form::bars(doc, tag, at, &layout, &prefix, &app.tag_fields.form)
            .iter()
            .map(|b| {
                let mut row = b.json();
                row["level"] = levels.get(&b.path).map_or(Value::Null, |l| json!({ "values": l.values, "entries": l.entries, "text": l.words() }));
                row
            })
            .collect();
    Ok(json!({
        "tag": format!("{:#010x}", tag.0),
        "path": element,
        "in_project": doc.in_project(tag),
        "blocks": blocks,
        "notes": panel::form::notes(&layout),
    }))
}

fn block_def(name: &'static str, summary: &'static str, params: &'static str, example: &'static str) -> MethodDef {
    def(name, summary, params, r#"{"count":"integer|null (the block's elements now)"}"#, example)
}

impl Provider for TagFields {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            READ,
            SET,
            CHAIN,
            FIELDS,
            VIEW,
            super::tag_outline::OUTLINE,
            super::tag_steer::READ,
            super::tag_steer::SET,
            CHOICES,
            BYTES,
            RESET,
            ELEMENTS,
            FIND,
            super::tag_names::NAMES,
            super::tag_units::UNITS,
            super::tag_picture::PICTURE,
            USES,
            block_def(
                m::TAG_BLOCK_ADD,
                "Add an element to a tag block (path from the root, `parts` or `parts[0].bones`), where the block has room in its source; refused with the reason otherwise",
                r#"{"tag":"string","path":"string (a block)","like?":"integer"}"#,
                r#"{"tag":"scnr","path":"starting_locations","like":0}"#,
            ),
            block_def(
                m::TAG_BLOCK_REMOVE,
                "Remove an element of a tag block, or a chunk of it (`indices`, in any order, or the range `from` to `to`, in place of `index`), as one undo step with the index fields into the list (`renumbered` counts them); a signed one that named a removed element is set to -1",
                r#"{"tag":"string","path":"string (a block)","index?":"integer","indices?":"[integer]","from?":"integer","to?":"integer"}"#,
                r#"{"tag":"scnr","path":"netgame_flags","index":0}"#,
            ),
            block_def(
                m::TAG_BLOCK_DUPLICATE,
                "Duplicate an element of a tag block, or a chunk of it (`indices` or the range `from` to `to`, in place of `index`), whose copies go together after its last element, from `index` in the reply on: deep copies, their nested lists and data copied into new room of their own (the reply's `copied` counts them; refused with the reason where they cannot be), the index fields into the list renumbered in the same undo step (`renumbered`)",
                r#"{"tag":"string","path":"string (a block)","index?":"integer","indices?":"[integer]","from?":"integer","to?":"integer"}"#,
                r#"{"tag":"scnr","path":"starting_locations","index":0}"#,
            ),
            BLOCK_INSERT,
            BLOCK_CLEAR,
            BLOCK_MOVE,
            TABLE,
            REFERENCE,
            FORM,
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &serde_json::Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::TAG_DATA => return Some(fields(app, &p)),
            m::TAG_VIEW => return Some(view(app, &p)),
            m::TAG_UNITS => return Some(super::tag_units::units(app, &p)),
            m::TAG_PICTURE => return Some(super::tag_picture::picture(app, &p)),
            m::TAG_OUTLINE => return Some(super::tag_outline::outline(app, &p)),
            m::TAG_STEER_READ => return Some(super::tag_steer::read(app, &p)),
            m::TAG_STEER_SET => return Some(super::tag_steer::set(app, &p)),
            m::TAG_CHOICES => return Some(choices(app, &p)),
            m::TAG_BYTES => return Some(bytes(app, &p)),
            m::TAG_RESET => return Some(reset(app, &p)),
            m::TAG_ELEMENTS => return Some(elements(app, &p)),
            m::TAG_FIND => return Some(find(app, &p)),
            m::TAG_NAMES => return Some(super::tag_names::names(app, &p)),
            m::TAG_CHAIN => return Some(chain(app, &p)),
            m::TAG_USES => return Some(uses(app, &p)),
            m::TAG_REFERENCE => return Some(reference(app, &p)),
            m::TAG_FORM => return Some(form(app, &p)),
            m::TAG_TABLE => return Some(table(app, &p)),
            _ => {}
        }
        if ![
            m::TAG_READ,
            m::TAG_SET,
            m::TAG_BLOCK_ADD,
            m::TAG_BLOCK_REMOVE,
            m::TAG_BLOCK_DUPLICATE,
            m::TAG_BLOCK_INSERT,
            m::TAG_BLOCK_CLEAR,
            m::TAG_BLOCK_MOVE,
        ]
        .contains(&method)
        {
            return None;
        }
        if method == m::TAG_READ && p.bool("raw").unwrap_or(false) {
            return None;
        }
        let id = match resolve(app, &p) {
            Ok(id) => id,
            Err(e) => return Some(Err(e)),
        };
        // The open map's scenario tag's edits are the Scenario tool's (a
        // browsed map's scenario is edited here, as its other tags are).
        if method != m::TAG_READ
            && app.browsing().is_none()
            && app.session.scenario().is_some_and(|s| s.tag == id)
        {
            // The built-in methods run the others as `scenario.*` calls;
            // these two have none to run as.
            if matches!(method, m::TAG_BLOCK_INSERT | m::TAG_BLOCK_CLEAR | m::TAG_BLOCK_MOVE) {
                return Some(Err(err(
                    code::REFUSED,
                    "the scenario's placement lists are the Scenario tool's: scenario.add and \
                     scenario.delete change them",
                )));
            }
            return None;
        }
        Some(self.run(app, method, &p, id))
    }
}

/// The `tag` param: `group:name` as the Tags tool writes it, else as the
/// built-in methods take it. A browsed map's tags resolve in it.
pub(super) fn resolve(app: &mut App, p: &P) -> Result<TagId, agent_proto::RpcError> {
    if app.browsing().is_some() {
        let want = p.get("tag").cloned().unwrap_or(Value::Null);
        return tag_api::lookup(app.shown_tags(), &want).map_err(|e| err(code::INVALID_PARAMS, e));
    }
    sync_open_tags(app)?;
    if let Some(s) = p.get("tag").and_then(Value::as_str)
        && let Some(id) = tag_api::find_tag(&app.tags, s)
    {
        return Ok(id);
    }
    let map = super::tags::open_map(app)?;
    let want = p.get("tag").cloned().unwrap_or(Value::Null);
    Ok(super::tags::resolve(&map, &want)?.id)
}

impl TagFields {
    fn run(&self, app: &mut App, method: &str, p: &P, id: TagId) -> Reply {
        let failed = |e: String| err(code::REFUSED, e);
        match method {
            m::TAG_READ => tag_api::read_tag(app.shown_tags(), id).map_err(failed),
            m::TAG_SET => {
                let path = p.str("path")?;
                let mut value = p.get("value").cloned().unwrap_or(Value::Null);
                // An angle takes the degrees the row and `tag.data` show,
                // its stored radians with `raw: true` (finding 15).
                let raw = p.bool("raw")?;
                let angle = tag_api::resolve(app.shown_tags(), id, path)
                    .ok()
                    .filter(|(_, _, f)| panel::row::is_angle(f))
                    .map(|(at, _, f)| tag_api::value(app.shown_tags(), id, at, &f));
                if let Some(stored) = &angle
                    && !raw
                {
                    value = panel::row::radians_keeping(&value, stored);
                }
                let angle = angle.is_some();
                // `shared: "both"`: the tab's answer Edit both, so a write into
                // data another tag holds goes through (tag.owners names them).
                match p.opt_str("shared")? {
                    None => {}
                    Some("both") => app.shown_tags_mut().allow_shared(id),
                    Some(other) => {
                        return Err(err(code::INVALID_PARAMS, format!("shared: \"both\" edits the data with the tags that share it, not {other:?}")));
                    }
                }
                // A number out of the field's definition range is refused,
                // with the range, unless forced (app/field_range.rs).
                if !p.bool("force")?
                    && let Ok((_, _, f)) = tag_api::resolve(app.shown_tags(), id, path)
                    && let Some(why) = crate::app::field_range::refusal(&f, &crate::app::field_range::numbers(&value))
                {
                    return Err(err(code::REFUSED, why));
                }
                let action = tag_api::set_field(app.shown_tags(), id, path, &value)
                    .map_err(|e| err(code::INVALID_PARAMS, format!("{path}: {e}")))?;
                let reach = super::level_values::reach_param(p, "for")?;
                perform(app, action)?;
                // A name of a list the game searches takes its entry to where
                // that name goes: the reply says where it is.
                let moved = app.shown_tags().sorted_path(id, path);
                let went = (moved != path).then(|| moved.clone());
                let path = moved.as_str();
                // A payload answers as its data reference reads: hex.
                let field = path.strip_suffix(crate::app::field_addr::FieldPath::DATA).unwrap_or(path);
                let (at, _, f) = tag_api::resolve(app.shown_tags(), id, field).map_err(failed)?;
                let stored = tag_api::value(app.shown_tags(), id, at, &f);
                if matches!(f.kind, Kind::TagRef { .. } | Kind::Datum { .. })
                    && let Some(tag) = stored.as_str().and_then(|name| tag_api::find_tag(app.shown_tags(), name))
                {
                    app.remember_link(tag);
                }
                let mut reply = if angle {
                    json!({ "value": panel::row::degrees_json(&stored), "raw": stored, "unit": "degrees", "raw_unit": "radians" })
                } else {
                    json!({ "value": stored })
                };
                if let Some(to) = &went {
                    reply["path"] = json!(to);
                }
                if let Some(r) = reach {
                    app.ask_reach(id, path, r).map_err(failed)?;
                }
                // Whose value it is, asked for or not the header's.
                if let Ok(v) = app.field_values(id, path)
                    && let Some(r) = v.reach.filter(|r| reach.is_some() || *r != app.reach_in_force(app.shown_of(), &v.tag_ref))
                {
                    reply["for"] = json!(crate::app::level_values::word(r));
                }
                Ok(reply)
            }
            m::TAG_BLOCK_MOVE => {
                let path = p.str("path")?;
                let to = p.usize("to")? as u32;
                let chunk = match p.has("indices") {
                    true => structure::picked(&super::interact::indices(p)?),
                    false => vec![p.usize("from")? as u32],
                };
                let n = block_count(app, id, path).unwrap_or(0) as u32;
                if let Some(past) = chunk.iter().chain([&to]).find(|&&i| i >= n) {
                    return Err(err(code::REFUSED, format!("{path}: no element {past} in a list of {n}")));
                }
                let first = chunk.first().copied().ok_or_else(|| err(code::INVALID_PARAMS, "indices: name an element"))?;
                let order = panel::form::moved_order(n, &chunk, to);
                let index = order.iter().position(|&i| i == first);
                let done = list_command(app, id, path, Op::Move(order))?;
                Ok(with_outcome(json!({ "count": block_count(app, id, path), "index": index }), &done))
            }
            m::TAG_BLOCK_REMOVE if p.has("indices") || p.has("from") => {
                let path = p.str("path")?;
                let gone = structure::picked(&super::interact::indices(p)?);
                let removed = gone.len();
                let done = list_command(app, id, path, Op::Remove(gone))?;
                Ok(with_outcome(json!({ "count": done.count, "removed": removed }), &done))
            }
            m::TAG_BLOCK_DUPLICATE if p.has("indices") || p.has("from") => {
                let path = p.str("path")?;
                let done = list_command(app, id, path, Op::Duplicate(super::interact::indices(p)?))?;
                Ok(with_outcome(json!({ "count": done.count, "index": done.index }), &done))
            }
            m::TAG_BLOCK_INSERT if p.has("count") => {
                let path = p.str("path")?;
                let (at, count) = (p.usize("index")? as u32, p.usize("count")?);
                if count == 0 || count > MOST_INSERTED {
                    return Err(err(code::INVALID_PARAMS, format!("count: 1 to {MOST_INSERTED}")));
                }
                let done = list_command(app, id, path, Op::Insert { at, count: count as u32 })?;
                Ok(with_outcome(json!({ "count": done.count, "index": at }), &done))
            }
            _ => {
                let path = p.str("path")?;
                let op = match method {
                    m::TAG_BLOCK_ADD => match p.opt_usize("like")? {
                        Some(i) => BlockOp::Duplicate(i as u32),
                        None => BlockOp::Add,
                    },
                    m::TAG_BLOCK_REMOVE => BlockOp::Remove(p.usize("index")? as u32),
                    m::TAG_BLOCK_INSERT => BlockOp::Insert(p.usize("index")? as u32),
                    m::TAG_BLOCK_CLEAR => BlockOp::Clear,
                    _ => BlockOp::Duplicate(p.usize("index")? as u32),
                };
                let before = tag_api::resolve(app.shown_tags(), id, path)
                    .ok()
                    .and_then(|(at, _, f)| app.shown_tags().pair(id, at + f.offset))
                    .map(|(n, _)| n);
                let asked = op.clone();
                let done = list_command(app, id, path, Op::Block(op))?;
                let count = block_count(app, id, path);
                let reply = match asked {
                    BlockOp::Insert(index) => json!({ "count": count, "index": index }),
                    BlockOp::Clear => json!({ "count": count, "removed": before }),
                    _ => json!({ "count": count }),
                };
                Ok(with_outcome(reply, &done))
            }
        }
    }
}

/// The elements the block at `path` has now: its pair's count, not the
/// length of a read, which stops at `tag_api`'s preview of a long list.
fn block_count(app: &App, id: TagId, path: &str) -> Option<usize> {
    let (at, _, f) = tag_api::resolve(app.shown_tags(), id, path).ok()?;
    let Kind::Block(child) = &f.kind else {
        return None;
    };
    app.shown_tags().block(id, at + f.offset, child).map(|(n, _)| n as usize)
}

/// Applies a Tags tool command the way the window does, with its outcome.
pub(super) fn perform(app: &mut App, action: crate::app::TagAction) -> Result<(), agent_proto::RpcError> {
    let (of, mark) = (app.shown_of(), app.shown_tags().undo_len());
    app.perform(Action::Tag(action), false).map_err(|r| {
        // A refused command changes nothing: a step it made before the
        // refusal came is taken back.
        app.roll_back_tags_of(of, mark);
        match r {
            crate::app::Refused::Failed(e) => err(code::REFUSED, e),
            other => refused(other),
        }
    })?;
    // End the step: the next call is its own undo step.
    let _ = app.perform(Action::Tag(crate::app::TagAction::Seal), false);
    Ok(())
}
