//! `strings.list`, `strings.set`, `strings.reset` and `strings.draft.*`: every `unic` string of
//! the open map by name and language, searched (docs/apps/studio/rich-editors.md,
//! "Strings"), and the text a package overrides.
//!
//! The list is a read of `tags::Localization`: the text lives in the cache's
//! per-language tables, and each `unic` tag selects a span of them per
//! language. An edit is never written to the map: it is a line of the write
//! target's `strings/<map>.yaml`, the file of a `strings` item
//! (`workspace::strings`), which the map's build lays over the tables. The
//! list shows the write target's lines in place of the game's text and says
//! which rows they are. A staged edit (`strings.set {stage: true}`) is a
//! draft of the app (`app/string_drafts.rs`), written only by
//! `strings.draft.save`.

use std::collections::HashMap;
use std::path::Path;

use agent_proto::RpcError;
use content::package::{Kind, Maps};
use map::{FourCC, TagId};
use serde_json::{Map as Object, Value, json};
use studio_proto::{code, method as m};
use tags::localization::{Language, Localization, StringId, Unic};
use ::workspace::strings::{self as overrides, Override};

use super::scenario::tag_id;
use super::tags::{open_map, resolve};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::package_doc as doc;
use crate::app::patch_store::SCRATCH;
use crate::app::string_drafts::{DraftFilter, DraftKey};

const LIST: MethodDef = def(
    m::STRINGS_LIST,
    "Every unic string of the open map by name and language, searched by name or text",
    r#"{"tag?":"string|integer (one unic tag)","language?":"string (en ja de fr es it ko zh pt)","query?":"string (case-insensitive, in the name, the id or any shown text)","limit?":"integer (default 200, max 5000)","offset?":"integer"}"#,
    r#"{"languages":"[string]","package":"string (the write target the overrides are read from)","tags":"[{tag,name,counts:{language:integer}}]","total":"integer","offset":"integer","limit":"integer","truncated":"boolean","strings":"[{tag,tag_name,id,name,texts:{language:string},overridden:[string],originals:{language:string},shared:[{tag,tag_name}] (the other unic tags holding the key: a write changes it there too)}]","problems":"[string]","unavailable?":"string"}"#,
    "{}",
);

const SET: MethodDef = def(
    m::STRINGS_SET,
    "Override one string of the open map in one language: written as a line of the write target's strings/<map>.yaml (the package edits go to, scratch when none is chosen), which the map's build lays over the locale table; the game shows it from the map's next load. Every row of the key in that language changes, a key repeated across unic tags in each. Icons are private-use characters (U+E000 to U+F8FF) in the text. An id the map lacks in that language is REFUSED. With stage true nothing is written: the text is a draft for that map, language, id and package, which the Text pane shows and strings.draft.save writes",
    r#"{"id":"string (0x08000001 or a number, as strings.list gives it)","language":"string (en ja de fr es it ko zh pt)","text":"string (up to 255 UTF-16 units, the game UI buffer; no NUL)","package?":"string (default the write target)","stage?":"boolean (draft the text in the app, write nothing; strings.draft.save writes it)","map?":"string (the map the listing read, as strings.list gives it; REFUSED once another map is open)"}"#,
    r#"{"package":"string","file":"string","map":"string","id":"string","language":"string","text":"string","changed?":"boolean (false: the line already said it)","staged":"boolean","drafts?":"integer (drafts held, when staged)"}"#,
    r#"{"id":"0x08000001","language":"en","text":"Hello"}"#,
);

const RESET: MethodDef = def(
    m::STRINGS_RESET,
    "Take one string's override out of the write target: the game's own text shows again. The file and its item go with the last line; a string with no override answers removed false",
    r#"{"id":"string","language":"string","package?":"string (default the write target)","map?":"string (the map the listing read, as strings.list gives it; REFUSED once another map is open)"}"#,
    r#"{"package":"string","file":"string","map":"string","id":"string","language":"string","removed":"boolean"}"#,
    r#"{"id":"0x08000001","language":"en"}"#,
);

const DRAFT_LIST: MethodDef = def(
    m::STRINGS_DRAFT_LIST,
    "The unsaved string drafts the app holds (staged by strings.set or typed in the Text pane), by map, language, string id and package; any of map, language, id and package narrow them",
    r#"{"map?":"string","language?":"string","id?":"string","package?":"string"}"#,
    r#"{"count":"integer","drafts":"[{map,language,id,package,file,text}]"}"#,
    "{}",
);

const DRAFT_SAVE: MethodDef = def(
    m::STRINGS_DRAFT_SAVE,
    "Write the drafts named (any of map, language, id and package, or all true) as lines of each draft's own package; a written draft is spent, one that failed stays and is named in failed",
    r#"{"map?":"string","language?":"string","id?":"string","package?":"string","all?":"boolean (every draft)"}"#,
    r#"{"saved":"[{map,language,id,package,file,text,changed}]","failed":"[{map,language,id,package,file,text,error}]","remaining":"integer"}"#,
    r#"{"all":true}"#,
);

const DRAFT_DISCARD: MethodDef = def(
    m::STRINGS_DRAFT_DISCARD,
    "Drop the drafts named (any of map, language, id and package, or all true) without writing them",
    r#"{"map?":"string","language?":"string","id?":"string","package?":"string","all?":"boolean (every draft)"}"#,
    r#"{"discarded":"integer","remaining":"integer"}"#,
    r#"{"all":true}"#,
);

/// The longest text one override holds, in 16-bit units: the game's UI wrapper copies at most 255 (docs/formats/tags/localization.md).
pub(super) const MAX_TEXT: usize = 255;

/// The most rows one call returns.
const MAX_LIMIT: usize = 5000;
const DEFAULT_LIMIT: usize = 200;

pub(super) struct Strings;

impl Provider for Strings {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIST, SET, RESET, DRAFT_LIST, DRAFT_SAVE, DRAFT_DISCARD]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::STRINGS_LIST => Some(list(app, &P(params))),
            m::STRINGS_SET => Some(set(app, &P(params))),
            m::STRINGS_RESET => Some(reset(app, &P(params))),
            m::STRINGS_DRAFT_LIST => Some(draft_list(app, &P(params))),
            m::STRINGS_DRAFT_SAVE => Some(draft_save(app, &P(params))),
            m::STRINGS_DRAFT_DISCARD => Some(draft_discard(app, &P(params))),
            _ => None,
        }
    }
}

/// One `unic` tag to list.
struct Source {
    tag: String,
    name: Option<String>,
    unic: Unic,
}

/// Which of the strings to show.
struct Filter {
    /// One language, or all nine.
    language: Option<Language>,
    /// Lower case; matches a name, an id or any shown text.
    query: Option<String>,
    limit: usize,
    offset: usize,
}

fn list(app: &App, p: &P) -> Reply {
    let language = p
        .opt_str("language")?
        .map(|s| {
            s.parse::<Language>()
                .map_err(|e| err(code::INVALID_PARAMS, format!("language: {e}")))
        })
        .transpose()?;
    let limit = p.opt_usize("limit")?.unwrap_or(DEFAULT_LIMIT);
    if limit == 0 || limit > MAX_LIMIT {
        return Err(err(
            code::INVALID_PARAMS,
            format!("limit: 1..{MAX_LIMIT}, not {limit}"),
        ));
    }
    let filter = Filter {
        language,
        query: p.opt_str("query")?.map(str::to_lowercase),
        limit,
        offset: p.opt_usize("offset")?.unwrap_or(0),
    };
    let mut map = open_map(app)?;
    let unic = FourCC(*b"unic");
    let want = match p.get("tag") {
        Some(v) => {
            let t = resolve(&map, v)?;
            if t.group != unic {
                return Err(err(
                    code::INVALID_PARAMS,
                    format!("tag: {} is not a unic tag", tag_id(t.id)),
                ));
            }
            Some(t.id)
        }
        None => None,
    };
    let tags: Vec<(TagId, Option<String>)> = map
        .tags()
        .iter()
        .filter(|t| t.group == unic && want.is_none_or(|w| w == t.id))
        .map(|t| (t.id, t.name.clone()))
        .collect();
    let loc = match Localization::read(&mut map) {
        Ok(l) => l,
        // A map without locale tables (a converted or invented one) has
        // no strings: say why, with the same shape.
        Err(e) => {
            let mut v = rows(
                &Localization::from_tables(std::array::from_fn(|_| {
                    tags::localization::LocaleTable::decode(&[], Vec::new()).expect("empty table")
                })),
                &[],
                &[],
                &filter,
            );
            v["unavailable"] = json!(format!("the map's localization is not readable: {e}"));
            decorate(app, &mut v);
            return Ok(v);
        }
    };
    let mut sources = Vec::new();
    let mut problems = Vec::new();
    for (id, name) in tags {
        match loc.unic(&mut map, id) {
            Ok(unic) => sources.push(Source {
                tag: tag_id(id),
                name,
                unic,
            }),
            Err(e) => problems.push(format!("{}: {e}", tag_id(id))),
        }
    }
    let mut v = rows(&loc, map.strings(), &sources, &filter);
    if !problems.is_empty() {
        v["problems"]
            .as_array_mut()
            .expect("problems")
            .splice(0..0, problems.into_iter().map(Value::from));
    }
    decorate(app, &mut v);
    Ok(v)
}

/// The open map's name as a strings file is named: what a package item's
/// `maps` lists.
fn open_name(app: &App) -> Option<&str> {
    app.loaded_map().or_else(|| app.session.map_name())
}

/// The write target's overrides for the open map, laid over the listing.
fn decorate(app: &App, v: &mut Value) {
    let package = app.patch_package(None);
    let list = open_name(app)
        .map(|map| read_lenient(&app.data_root(), &package, map))
        .unwrap_or_default();
    v["package"] = json!(package);
    // The map the listing read: what a draft, Save and Reset of its rows
    // are keyed on (`strings.set` and `strings.reset` take it as `map`).
    v["map"] = json!(open_name(app));
    overlay(v, &list);
}

/// Show each override in place of the text it replaces: the row's `texts`
/// hold what the game will show, `overridden` names the languages that are
/// the package's, and `originals` the map's own text of each.
fn overlay(v: &mut Value, list: &[Override]) {
    let Some(rows) = v["strings"].as_array_mut() else {
        return;
    };
    for row in rows {
        let id = row["id"]
            .as_str()
            .and_then(|s| overrides::parse_id(s).ok());
        let mut overridden = Vec::new();
        let mut originals = Object::new();
        for o in list.iter().filter(|o| Some(o.id) == id) {
            let code = o.language.code();
            // A language this listing does not show, or the key lacks, has
            // no text to replace.
            let Some(own) = row["texts"].get(code).cloned() else {
                continue;
            };
            originals.insert(code.to_owned(), own);
            row["texts"][code] = json!(o.text);
            overridden.push(json!(code));
        }
        row["overridden"] = Value::Array(overridden);
        row["originals"] = Value::Object(originals);
    }
}

/// The overrides of `package` for `map`; none when the package or its
/// file is missing or does not read (a listing says nothing of it).
fn read_lenient(data: &Path, package: &str, map: &str) -> Vec<Override> {
    doc::item_file(data, package, Kind::Strings, &overrides::file_for(map))
        .ok()
        .flatten()
        .and_then(|t| overrides::parse(&t).ok())
        .unwrap_or_default()
}

/// The words `package` has for `map` in the place of its own.
pub(crate) fn saved(data: &Path, package: &str, map: &str) -> Vec<Override> {
    read_lenient(data, package, map)
}

/// [`read_lenient`] for a write: a file that does not read is refused, not
/// written over. The default `scratch` package may not exist yet.
fn read_strict(data: &Path, package: &str, map: &str) -> Result<Vec<Override>, RpcError> {
    if package == SCRATCH && doc::read(data, package).is_err() {
        return Ok(Vec::new());
    }
    let file = overrides::file_for(map);
    match doc::item_file(data, package, Kind::Strings, &file).map_err(super::packages::refuse)? {
        None => Ok(Vec::new()),
        Some(text) => overrides::parse(&text)
            .map_err(|e| err(code::REFUSED, format!("{package}/{file}: {e}"))),
    }
}

/// Write `list` as the strings file of `map` in `package`; an empty list
/// takes the file and its item out.
fn write_list(data: &Path, package: &str, map: &str, list: &[Override]) -> Result<(), RpcError> {
    let text = overrides::write(list).map_err(|e| err(code::FAILED, e))?;
    doc::put_item_file(
        data,
        package,
        Kind::Strings,
        &overrides::file_for(map),
        Maps::Names(vec![map.to_owned()]),
        &text,
    )
    .map(drop)
    .map_err(super::packages::refuse)
}

/// A map name a file of a package can carry.
fn check_map(map: &str) -> Result<(), RpcError> {
    if map.is_empty() || !map.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(err(
            code::REFUSED,
            format!("map {map:?} cannot name a strings file: letters, digits, '_' and '-'"),
        ));
    }
    Ok(())
}

/// Make `o` the override of its string in `package`; whether the file
/// changed. A package that is not there is made when it is `scratch`.
fn put(data: &Path, package: &str, map: &str, o: Override) -> Result<bool, RpcError> {
    check_map(map)?;
    let mut list = read_strict(data, package, map)?;
    match list.iter_mut().find(|x| x.id == o.id && x.language == o.language) {
        Some(x) if x.text == o.text => return Ok(false),
        Some(x) => x.text = o.text,
        None => list.push(o),
    }
    if package == SCRATCH {
        doc::ensure_unsorted(data).map_err(super::packages::refuse)?;
    }
    write_list(data, package, map, &list)?;
    Ok(true)
}

/// Take the override of a string out of `package`; its text, if it had one.
fn take(
    data: &Path,
    package: &str,
    map: &str,
    id: StringId,
    language: Language,
) -> Result<Option<String>, RpcError> {
    check_map(map)?;
    let mut list = read_strict(data, package, map)?;
    let Some(at) = list.iter().position(|x| x.id == id && x.language == language) else {
        return Ok(None);
    };
    let own = list.remove(at);
    list.retain(|x| !(x.id == id && x.language == language));
    write_list(data, package, map, &list)?;
    Ok(Some(own.text))
}

fn id_param(p: &P) -> Result<StringId, RpcError> {
    overrides::parse_id(p.str("id")?).map_err(|e| err(code::INVALID_PARAMS, e))
}

fn language_param(p: &P) -> Result<Language, RpcError> {
    p.str("language")?
        .parse::<Language>()
        .map_err(|e| err(code::INVALID_PARAMS, format!("language: {e}")))
}

fn need_map(app: &App) -> Result<String, RpcError> {
    open_name(app).map(str::to_owned).ok_or_else(|| {
        err(
            code::NO_DOCUMENT,
            "no map is open: source.open a map, or doc.open {\"map\": ...}",
        )
    })
}

/// A write that names the map its listing read is refused once another
/// map is open: the row it shows is not the open map's.
fn same_map(p: &P, open: &str) -> Result<(), RpcError> {
    match p.opt_str("map")? {
        Some(listed) if !listed.eq_ignore_ascii_case(open) => Err(err(
            code::REFUSED,
            format!("the listing is of {listed} and {open} is open: strings.list again"),
        )),
        _ => Ok(()),
    }
}

/// The text of an override: up to the game's UI buffer, no NUL.
fn check_text(text: &str) -> Result<(), RpcError> {
    if text.encode_utf16().count() > MAX_TEXT || text.contains('\0') {
        return Err(err(
            code::INVALID_PARAMS,
            format!("text: up to {MAX_TEXT} UTF-16 units, with no NUL"),
        ));
    }
    Ok(())
}

/// The open map's name, when it holds string `id` in `language`: an
/// override of another key is a line the build skips.
fn check_key(app: &App, id: StringId, language: Language) -> Result<String, RpcError> {
    let map = need_map(app)?;
    let mut open = open_map(app)?;
    let loc = Localization::read(&mut open).map_err(|e| {
        err(
            code::REFUSED,
            format!("the map's localization is not readable: {e}"),
        )
    })?;
    if !loc.table(language).entries().iter().any(|e| e.id == id) {
        return Err(err(
            code::REFUSED,
            format!(
                "{map} has no string {} in {}: strings.list names them",
                overrides::id_text(id),
                language.code()
            ),
        ));
    }
    Ok(map)
}

fn draft_key(map: &str, package: &str, id: StringId, language: Language) -> DraftKey {
    DraftKey {
        map: map.to_owned(),
        language: language.code().to_owned(),
        id: overrides::id_text(id),
        package: package.to_owned(),
    }
}

fn draft_row(key: &DraftKey, text: &str) -> Value {
    json!({
        "map": key.map,
        "language": key.language,
        "id": key.id,
        "package": key.package,
        "file": overrides::file_for(&key.map),
        "text": text,
    })
}

/// Write one override to `package` and note the reload it waits on; whether
/// the file changed. The string's draft for that package is spent.
fn write_one(
    app: &mut App,
    map: &str,
    package: &str,
    id: StringId,
    language: Language,
    text: &str,
) -> Result<bool, RpcError> {
    let changed = put(
        &app.data_root(),
        package,
        map,
        Override {
            id,
            language,
            text: text.to_owned(),
        },
    )?;
    app.string_drafts.saved(&draft_key(map, package, id, language));
    if changed {
        app.packages_changed();
        app.note_reload(
            package,
            &format!("strings {map} {} {}", overrides::id_text(id), language.code()),
        );
    }
    Ok(changed)
}

fn set(app: &mut App, p: &P) -> Reply {
    let id = id_param(p)?;
    let language = language_param(p)?;
    let text = p.str("text")?;
    check_text(text)?;
    let stage = p.bool("stage")?;
    // A listing of another map is refused before its key is looked up.
    same_map(p, &need_map(app)?)?;
    let map = check_key(app, id, language)?;
    let package = p
        .opt_str("package")?
        .map(str::to_owned)
        .unwrap_or_else(|| app.patch_package(None));
    if stage {
        let key = draft_key(&map, &package, id, language);
        app.string_drafts.set(key.clone(), text.to_owned());
        return Ok(json!({
            "package": package,
            "file": overrides::file_for(&map),
            "map": map,
            "id": key.id,
            "language": language.code(),
            "text": text,
            "staged": true,
            "drafts": app.string_drafts.len(),
        }));
    }
    let changed = write_one(app, &map, &package, id, language, text)?;
    Ok(json!({
        "package": package,
        "file": overrides::file_for(&map),
        "map": map,
        "id": overrides::id_text(id),
        "language": language.code(),
        "text": text,
        "changed": changed,
        "staged": false,
    }))
}

/// A text that may be drafted (`tools::change`): its draft's key, and what
/// the string says now.
pub(super) struct Draftable {
    pub key: DraftKey,
    pub was: Option<String>,
}

/// Whether string `id` may say `text` in `language`, as [`set`] checks it.
/// Nothing is drafted.
pub(super) fn draftable(app: &App, id: &str, language: &str, text: &str) -> Result<Draftable, RpcError> {
    let params = json!({"id": id, "language": language});
    let (id, language) = (id_param(&P(&params))?, language_param(&P(&params))?);
    check_text(text)?;
    let map = check_key(app, id, language)?;
    let key = draft_key(&map, &app.patch_package(None), id, language);
    let was = match app.string_drafts.get(&key) {
        Some(draft) => Some(draft.to_owned()),
        None => {
            let listed = list(app, &P(&json!({"query": key.id, "language": key.language, "limit": MAX_LIMIT})))?;
            let rows = listed["strings"].as_array().into_iter().flatten();
            rows.filter(|row| row["id"] == key.id.as_str()).find_map(|row| row["texts"][&key.language].as_str().map(str::to_owned))
        }
    };
    Ok(Draftable { key, was })
}

fn reset(app: &mut App, p: &P) -> Reply {
    let id = id_param(p)?;
    let language = language_param(p)?;
    let map = need_map(app)?;
    same_map(p, &map)?;
    let package = p
        .opt_str("package")?
        .map(str::to_owned)
        .unwrap_or_else(|| app.patch_package(None));
    let own = take(&app.data_root(), &package, &map, id, language)?;
    let removed = own.is_some();
    // The game's own text shows again: a draft over the line is not wanted.
    let key = draft_key(&map, &package, id, language);
    match own {
        Some(own) => app.string_drafts.taken_out(&key, own),
        None => {
            app.string_drafts.remove(&key);
            app.string_drafts.wrote();
        }
    }
    if removed {
        app.packages_changed();
        app.note_reload(
            &package,
            &format!("strings {map} {} {}", overrides::id_text(id), language.code()),
        );
    }
    Ok(json!({
        "package": package,
        "file": overrides::file_for(&map),
        "map": map,
        "id": overrides::id_text(id),
        "language": language.code(),
        "removed": removed,
    }))
}

/// The drafts a call names: any of `map`, `language`, `id` and `package`
/// narrow them. A call that changes drafts names at least one, or `all`.
fn draft_filter(p: &P, changes: bool) -> Result<DraftFilter, RpcError> {
    let filter = DraftFilter {
        map: p.opt_str("map")?.map(str::to_owned),
        language: p
            .opt_str("language")?
            .map(|_| language_param(p).map(|l| l.code().to_owned()))
            .transpose()?,
        id: p
            .opt_str("id")?
            .map(|_| id_param(p).map(overrides::id_text))
            .transpose()?,
        package: p.opt_str("package")?.map(str::to_owned),
    };
    if changes && filter.is_empty() && !p.bool("all")? {
        return Err(err(
            code::INVALID_PARAMS,
            "name the drafts: map, language, id or package, or all: true",
        ));
    }
    Ok(filter)
}

fn draft_list(app: &App, p: &P) -> Reply {
    let filter = draft_filter(p, false)?;
    let drafts: Vec<Value> = app
        .string_drafts
        .matching(&filter)
        .iter()
        .map(|(k, t)| draft_row(k, t))
        .collect();
    Ok(json!({ "count": drafts.len(), "drafts": drafts }))
}

fn draft_save(app: &mut App, p: &P) -> Reply {
    let filter = draft_filter(p, true)?;
    let mut saved = Vec::new();
    let mut failed = Vec::new();
    for (key, text) in app.string_drafts.matching(&filter) {
        // The key was checked when it was staged. The text was not, when the
        // Text pane drafted it as it was typed: one over the game's buffer
        // stays a draft.
        let written = check_text(&text)
            .and_then(|()| overrides::parse_id(&key.id).map_err(|e| err(code::INVALID_PARAMS, e)))
            .and_then(|id| {
                let language = key
                    .language
                    .parse::<Language>()
                    .map_err(|e| err(code::INVALID_PARAMS, e.to_string()))?;
                write_one(app, &key.map, &key.package, id, language, &text)
            });
        match written {
            Ok(changed) => {
                let mut row = draft_row(&key, &text);
                row["changed"] = json!(changed);
                saved.push(row);
            }
            // A draft that did not write stays, for the next save.
            Err(e) => {
                let mut row = draft_row(&key, &text);
                row["error"] = json!(e.message);
                failed.push(row);
            }
        }
    }
    Ok(json!({
        "saved": saved,
        "failed": failed,
        "remaining": app.string_drafts.len(),
    }))
}

fn draft_discard(app: &mut App, p: &P) -> Reply {
    let filter = draft_filter(p, true)?;
    let discarded = app.string_drafts.discard(&filter);
    Ok(json!({ "discarded": discarded, "remaining": app.string_drafts.len() }))
}

fn id_name(id: StringId, names: &[Option<String>]) -> Option<String> {
    id.resolve(names).ok().flatten().map(str::to_owned)
}

/// The listing: one row per string key of each tag, in the order the key
/// first appears across the shown languages, with its text in each.
fn rows(loc: &Localization, names: &[Option<String>], sources: &[Source], f: &Filter) -> Value {
    let languages: Vec<Language> = match f.language {
        Some(l) => vec![l],
        None => Language::ALL.to_vec(),
    };
    let mut tag_rows = Vec::new();
    let mut problems = Vec::new();
    // Each tag's keys, in first-appearance order, and the languages it shows.
    let mut held: Vec<(Vec<StringId>, Vec<Language>)> = Vec::new();
    for s in sources {
        let mut counts = Object::new();
        let mut keys: Vec<StringId> = Vec::new();
        let mut shown: Vec<Language> = Vec::new();
        for &lang in &languages {
            match loc.entries_for(&s.unic, lang) {
                Ok(entries) => {
                    counts.insert(lang.code().into(), json!(entries.len()));
                    shown.push(lang);
                    for e in entries {
                        if !keys.contains(&e.id) {
                            keys.push(e.id);
                        }
                    }
                }
                Err(e) => problems.push(format!("{} {}: {e}", s.tag, lang.code())),
            }
        }
        tag_rows.push(json!({ "tag": s.tag, "name": s.name, "counts": counts }));
        held.push((keys, shown));
    }
    // The tags each key is in: a write changes it in every one.
    let mut tags_of: HashMap<u32, Vec<usize>> = HashMap::new();
    for (n, (keys, _)) in held.iter().enumerate() {
        for id in keys {
            tags_of.entry(id.0).or_default().push(n);
        }
    }
    let mut matched = Vec::new();
    for (this, (s, (keys, shown))) in sources.iter().zip(&held).enumerate() {
        for &id in keys {
            let mut texts = Object::new();
            for &lang in shown {
                if let Ok(Some(text)) = loc.text_in(&s.unic, id, lang) {
                    texts.insert(lang.code().into(), json!(text));
                }
            }
            let name = id_name(id, names);
            let hex = format!("{:#010x}", id.0);
            if let Some(q) = &f.query {
                let hit = name
                    .as_deref()
                    .is_some_and(|n| n.to_lowercase().contains(q))
                    || hex.contains(q.as_str())
                    || texts
                        .values()
                        .any(|t| t.as_str().is_some_and(|t| t.to_lowercase().contains(q)));
                if !hit {
                    continue;
                }
            }
            let shared: Vec<Value> = tags_of
                .get(&id.0)
                .into_iter()
                .flatten()
                .filter(|&&o| o != this)
                .map(|&o| json!({ "tag": sources[o].tag, "tag_name": sources[o].name }))
                .collect();
            matched.push(json!({
                "tag": s.tag, "tag_name": s.name, "id": hex, "name": name, "texts": texts,
                "shared": shared,
            }));
        }
    }
    let total = matched.len();
    let page: Vec<Value> = matched.into_iter().skip(f.offset).take(f.limit).collect();
    json!({
        "languages": Language::ALL.iter().map(|l| l.code()).collect::<Vec<_>>(),
        "tags": tag_rows,
        "total": total,
        "offset": f.offset,
        "limit": f.limit,
        "truncated": f.offset + page.len() < total,
        "strings": page,
        "problems": problems,
    })
}

#[cfg(test)]
mod tests {
    use tags::localization::{LanguageRange, LocaleTable};

    use super::*;
    use crate::api::Api;

    /// A table of (id, text) rows, texts laid out one after another.
    fn table(rows: &[(u32, &str)]) -> LocaleTable {
        let mut index = Vec::new();
        let mut blob = Vec::new();
        for (id, text) in rows {
            index.extend(id.to_le_bytes());
            index.extend((blob.len() as u32).to_le_bytes());
            blob.extend(text.as_bytes());
            blob.push(0);
        }
        LocaleTable::decode(&index, blob).unwrap()
    }

    /// The names the keys are made from: an id is the name's length over
    /// the index.
    fn names() -> Vec<Option<String>> {
        ["", "greeting", "farewell", "title"]
            .map(|n| Some(n.to_owned()))
            .to_vec()
    }
    const GREETING: u32 = 0x0800_0001;
    const FAREWELL: u32 = 0x0800_0002;
    const TITLE: u32 = 0x0500_0003;

    /// Invented: English has three strings, Japanese and German two, the
    /// rest none.
    fn localization() -> Localization {
        let mut tables: [LocaleTable; 9] = std::array::from_fn(|_| table(&[]));
        tables[Language::English as usize] = table(&[
            (GREETING, "Hello"),
            (FAREWELL, "Goodbye"),
            (TITLE, "Welcome"),
        ]);
        tables[Language::Japanese as usize] =
            table(&[(GREETING, "こんにちは"), (TITLE, "ようこそ")]);
        tables[Language::German as usize] =
            table(&[(GREETING, "Hallo"), (FAREWELL, "Auf Wiedersehen")]);
        Localization::from_tables(tables)
    }

    fn unic(spans: &[(Language, i16, i16)]) -> Unic {
        let mut u = Unic::decode(&[0; Unic::SIZE]).unwrap();
        for &(l, start, count) in spans {
            u.ranges[l as usize] = LanguageRange { start, count };
        }
        u
    }

    fn sources() -> Vec<Source> {
        vec![
            Source {
                tag: "0xe0000001".into(),
                name: Some("ui\\menu".into()),
                unic: unic(&[
                    (Language::English, 0, 3),
                    (Language::Japanese, 0, 2),
                    (Language::German, 0, 2),
                ]),
            },
            // Only the English title, from the middle of its table.
            Source {
                tag: "0xe0000002".into(),
                name: Some("ui\\title".into()),
                unic: unic(&[(Language::English, 2, 1)]),
            },
        ]
    }

    fn filter(language: Option<Language>, query: Option<&str>) -> Filter {
        Filter {
            language,
            query: query.map(str::to_lowercase),
            limit: 200,
            offset: 0,
        }
    }

    fn strings(v: &Value) -> &Vec<Value> {
        v["strings"].as_array().unwrap()
    }

    #[test]
    fn lists_every_string_by_name_with_its_text_in_each_language() {
        let v = rows(&localization(), &names(), &sources(), &filter(None, None));
        assert_eq!(v["languages"].as_array().unwrap().len(), 9);
        assert_eq!(v["total"], 4);
        assert_eq!(v["truncated"], false);
        let rows = strings(&v);
        let greeting = &rows[0];
        assert_eq!(greeting["name"], "greeting");
        assert_eq!(greeting["id"], "0x08000001");
        assert_eq!(greeting["tag_name"], "ui\\menu");
        assert_eq!(
            greeting["texts"],
            json!({"en": "Hello", "ja": "こんにちは", "de": "Hallo"})
        );
        // A language without the key has no text, not an empty one.
        assert_eq!(rows[1]["name"], "farewell");
        assert_eq!(
            rows[1]["texts"],
            json!({"en": "Goodbye", "de": "Auf Wiedersehen"})
        );
        assert_eq!(rows[2]["texts"], json!({"en": "Welcome", "ja": "ようこそ"}));
        // The second tag selects its span only.
        assert_eq!(rows[3]["tag"], "0xe0000002");
        assert_eq!(rows[3]["texts"], json!({"en": "Welcome"}));
        let tag = &v["tags"][0];
        assert_eq!(
            tag["counts"],
            json!({"en": 3, "ja": 2, "de": 2, "fr": 0, "es": 0, "it": 0, "ko": 0, "zh": 0, "pt": 0})
        );
    }

    #[test]
    fn one_language_lists_only_its_strings() {
        let l = localization();
        let ja = rows(
            &l,
            &names(),
            &sources(),
            &filter(Some(Language::Japanese), None),
        );
        assert_eq!(ja["total"], 2);
        assert_eq!(strings(&ja)[0]["texts"], json!({"ja": "こんにちは"}));
        assert_eq!(strings(&ja)[1]["name"], "title");
        let de = rows(
            &l,
            &names(),
            &sources(),
            &filter(Some(Language::German), None),
        );
        assert_eq!(
            strings(&de)
                .iter()
                .map(|r| r["name"].clone())
                .collect::<Vec<_>>(),
            [json!("greeting"), json!("farewell")]
        );
        // A language the tags have nothing in lists nothing.
        let fr = rows(
            &l,
            &names(),
            &sources(),
            &filter(Some(Language::French), None),
        );
        assert_eq!(fr["total"], 0);
    }

    #[test]
    fn search_matches_a_name_an_id_or_the_text_in_any_shown_language() {
        let l = localization();
        let by = |lang, q| rows(&l, &names(), &sources(), &filter(lang, Some(q)));
        // By name, case-insensitively.
        let r = by(None, "FARE");
        assert_eq!(r["total"], 1);
        assert_eq!(strings(&r)[0]["name"], "farewell");
        // By the German text, which only the German column has.
        let r = by(None, "wiedersehen");
        assert_eq!(r["total"], 1);
        assert_eq!(strings(&r)[0]["name"], "farewell");
        // By Japanese text.
        assert_eq!(by(None, "ようこそ")["total"], 1);
        // By id.
        assert_eq!(by(None, "0x08000001")["total"], 1);
        // A text in a language that is not shown does not match.
        assert_eq!(by(Some(Language::English), "hallo")["total"], 0);
        assert_eq!(by(Some(Language::German), "hallo")["total"], 1);
        // A miss is an empty list, not an error.
        assert_eq!(by(None, "nothing like this")["total"], 0);
    }

    #[test]
    fn a_page_says_when_there_is_more() {
        let mut f = filter(None, None);
        f.limit = 3;
        let v = rows(&localization(), &names(), &sources(), &f);
        assert_eq!(
            (
                v["total"].clone(),
                strings(&v).len(),
                v["truncated"].clone()
            ),
            (json!(4), 3, json!(true))
        );
        f.offset = 3;
        let v = rows(&localization(), &names(), &sources(), &f);
        assert_eq!(
            (strings(&v).len(), v["truncated"].clone()),
            (1, json!(false))
        );
    }

    #[test]
    fn an_unnamed_id_lists_by_its_value_and_a_bad_range_is_a_problem() {
        let mut s = sources();
        // The name list is shorter than the ids' indices.
        let short = vec![Some(String::new())];
        let v = rows(&localization(), &short, &s, &filter(None, None));
        assert_eq!(strings(&v)[0]["name"], Value::Null);
        assert_eq!(strings(&v)[0]["id"], "0x08000001");
        // A range past the table is named, and the other languages stay.
        s[0].unic.ranges[Language::German as usize] = LanguageRange { start: 1, count: 9 };
        let v = rows(&localization(), &names(), &s, &filter(None, None));
        let problems = v["problems"].as_array().unwrap();
        assert_eq!(problems.len(), 1);
        assert!(problems[0].as_str().unwrap().starts_with("0xe0000001 de:"));
        assert_eq!(
            strings(&v)[0]["texts"],
            json!({"en": "Hello", "ja": "こんにちは"})
        );
    }

    #[test]
    fn the_method_checks_its_params_and_needs_a_map() {
        let mut app = App::new();
        let mut api = Api::new();
        let bad = api
            .call(&mut app, m::STRINGS_LIST, json!({"language": "xx"}))
            .unwrap_err();
        assert_eq!(bad.code, code::INVALID_PARAMS);
        let bad = api
            .call(&mut app, m::STRINGS_LIST, json!({"limit": 0}))
            .unwrap_err();
        assert_eq!(bad.code, code::INVALID_PARAMS);
        let none = api.call(&mut app, m::STRINGS_LIST, json!({})).unwrap_err();
        assert_eq!(none.code, code::NO_DOCUMENT);
    }

    #[test]
    fn set_and_reset_check_their_params_and_need_a_map() {
        let mut app = App::new();
        let mut api = Api::new();
        let ok = json!({"id": "0x08000001", "language": "en", "text": "Hi"});
        let with = |k: &str, v: Value| {
            let mut p = ok.clone();
            p[k] = v;
            p
        };
        for (params, wants) in [
            (with("id", json!("nope")), code::INVALID_PARAMS),
            (with("language", json!("xx")), code::INVALID_PARAMS),
            (with("text", json!("a\0b")), code::INVALID_PARAMS),
            (with("text", json!("x".repeat(MAX_TEXT + 1))), code::INVALID_PARAMS),
            (ok.clone(), code::NO_DOCUMENT),
        ] {
            let got = api.call(&mut app, m::STRINGS_SET, params).unwrap_err();
            assert_eq!(got.code, wants, "{}", got.message);
        }
        let got = api
            .call(&mut app, m::STRINGS_RESET, json!({"id": "0x08000001"}))
            .unwrap_err();
        assert_eq!(got.code, code::INVALID_PARAMS);
        let got = api
            .call(&mut app, m::STRINGS_RESET, json!({"id": "0x08000001", "language": "en"}))
            .unwrap_err();
        assert_eq!(got.code, code::NO_DOCUMENT);
    }

    #[test]
    fn an_override_shows_in_place_of_the_text_it_replaces() {
        let mut v = rows(&localization(), &names(), &sources(), &filter(None, None));
        let list = vec![
            Override {
                id: StringId(GREETING),
                language: Language::English,
                text: "Hey \u{e100}".into(),
            },
            // The key has no French text here: nothing to replace.
            Override {
                id: StringId(GREETING),
                language: Language::French,
                text: "Salut".into(),
            },
        ];
        overlay(&mut v, &list);
        let greeting = &strings(&v)[0];
        assert_eq!(greeting["texts"]["en"], "Hey \u{e100}");
        assert_eq!(greeting["texts"]["ja"], "こんにちは");
        assert_eq!(greeting["overridden"], json!(["en"]));
        assert_eq!(greeting["originals"], json!({"en": "Hello"}));
        // A row with no override says so, in the same shape.
        let farewell = &strings(&v)[1];
        assert_eq!(farewell["overridden"], json!([]));
        assert_eq!(farewell["originals"], json!({}));
        assert_eq!(farewell["texts"]["en"], "Goodbye");
    }

    fn temp(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("h2s-strings-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn over(language: Language, text: &str) -> Override {
        Override {
            id: StringId(GREETING),
            language,
            text: text.to_owned(),
        }
    }

    #[test]
    fn an_override_is_a_line_of_the_package_and_a_reset_takes_it_out() {
        let data = temp("put");
        let file = data
            .join(::workspace::PACKAGES_DIR)
            .join(SCRATCH)
            .join("strings")
            .join("tiny.yaml");
        // Nothing is written until the first override; scratch is made then.
        assert!(read_lenient(&data, SCRATCH, "tiny").is_empty());
        assert!(take(&data, SCRATCH, "tiny", StringId(GREETING), Language::English).unwrap().is_none());
        assert!(!file.exists());
        assert!(put(&data, SCRATCH, "tiny", over(Language::English, "Hi \u{e100}")).unwrap());
        assert!(file.is_file());
        // The same line again changes nothing; a new text and a second
        // language do.
        assert!(!put(&data, SCRATCH, "tiny", over(Language::English, "Hi \u{e100}")).unwrap());
        assert!(put(&data, SCRATCH, "tiny", over(Language::English, "Hello \u{e101}")).unwrap());
        assert!(put(&data, SCRATCH, "tiny", over(Language::German, "Hallo")).unwrap());
        let list = read_lenient(&data, SCRATCH, "tiny");
        assert_eq!(
            list.iter().map(|o| (o.language, o.text.as_str())).collect::<Vec<_>>(),
            [(Language::English, "Hello \u{e101}"), (Language::German, "Hallo")]
        );
        // The package holds one item for the map, and its builder accepts it.
        let loaded = doc::loaded(&data, SCRATCH).unwrap();
        let items = &loaded.package.manifest.items;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, Kind::Strings);
        assert_eq!(items[0].maps, Maps::Names(vec!["tiny".into()]));
        assert!(::workspace::check_package(&loaded).is_empty());
        // A reset takes one line, then the last takes the file and the item.
        assert!(take(&data, SCRATCH, "tiny", StringId(GREETING), Language::English).unwrap().is_some());
        assert!(take(&data, SCRATCH, "tiny", StringId(GREETING), Language::English).unwrap().is_none());
        assert_eq!(read_lenient(&data, SCRATCH, "tiny").len(), 1);
        assert!(take(&data, SCRATCH, "tiny", StringId(GREETING), Language::German).unwrap().is_some());
        assert!(!file.exists());
        assert!(doc::loaded(&data, SCRATCH).unwrap().package.manifest.items.is_empty());
        // A map name that is not a file name is refused.
        assert_eq!(
            put(&data, SCRATCH, "../x", over(Language::English, "x")).unwrap_err().code,
            code::REFUSED
        );
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_strings_file_that_does_not_read_is_refused_not_written_over() {
        let data = temp("broken");
        put(&data, SCRATCH, "tiny", over(Language::English, "Hi")).unwrap();
        let file = data
            .join(::workspace::PACKAGES_DIR)
            .join(SCRATCH)
            .join("strings")
            .join("tiny.yaml");
        std::fs::write(&file, "strings: [oops").unwrap();
        let got = put(&data, SCRATCH, "tiny", over(Language::English, "Again")).unwrap_err();
        assert_eq!(got.code, code::REFUSED);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "strings: [oops");
        assert!(read_lenient(&data, SCRATCH, "tiny").is_empty());
        let _ = std::fs::remove_dir_all(&data);
    }

    fn draft(map: &str, language: &str, package: &str, id: u32) -> DraftKey {
        DraftKey {
            map: map.into(),
            language: language.into(),
            id: format!("{id:#010x}"),
            package: package.into(),
        }
    }

    #[test]
    fn a_write_for_another_maps_listing_is_refused() {
        let other = json!({"map": "beta"});
        assert_eq!(same_map(&P(&other), "alpha").unwrap_err().code, code::REFUSED);
        assert!(same_map(&P(&json!({"map": "Alpha"})), "alpha").is_ok());
        assert!(same_map(&P(&json!({})), "alpha").is_ok(), "a call that names no map writes the open one");
    }

    #[test]
    fn staging_needs_a_map_and_a_valid_text_like_a_write() {
        let mut app = App::new();
        let mut api = Api::new();
        let ok = json!({"id": "0x08000001", "language": "en", "text": "Hi", "stage": true});
        let got = api.call(&mut app, m::STRINGS_SET, ok.clone()).unwrap_err();
        assert_eq!(got.code, code::NO_DOCUMENT);
        let mut long = ok.clone();
        long["text"] = json!("x".repeat(MAX_TEXT + 1));
        let got = api.call(&mut app, m::STRINGS_SET, long).unwrap_err();
        assert_eq!(got.code, code::INVALID_PARAMS);
        assert!(app.string_drafts.is_empty());
    }

    #[test]
    fn drafts_list_save_to_their_own_package_and_discard_by_filter() {
        let data = temp("drafts");
        let mut app = App::new();
        app.set_data_root(data.clone());
        let mut api = Api::new();
        app.string_drafts.set(draft("tiny", "en", SCRATCH, GREETING), "Hi".into());
        app.string_drafts.set(draft("tiny", "de", SCRATCH, GREETING), "Hallo".into());
        app.string_drafts.set(draft("other", "en", SCRATCH, FAREWELL), "Bye".into());
        // Reading them back, whole and narrowed.
        let all = api.call(&mut app, m::STRINGS_DRAFT_LIST, json!({})).unwrap();
        assert_eq!(all["count"], 3);
        let de = api
            .call(&mut app, m::STRINGS_DRAFT_LIST, json!({"map": "tiny", "language": "de"}))
            .unwrap();
        assert_eq!(de["drafts"][0]["text"], "Hallo");
        assert_eq!(de["drafts"][0]["id"], "0x08000001");
        assert_eq!(de["count"], 1);
        // Staging wrote nothing.
        assert!(read_lenient(&data, SCRATCH, "tiny").is_empty());
        // A change names what it changes.
        for method in [m::STRINGS_DRAFT_SAVE, m::STRINGS_DRAFT_DISCARD] {
            let got = api.call(&mut app, method, json!({})).unwrap_err();
            assert_eq!(got.code, code::INVALID_PARAMS);
        }
        assert_eq!(app.string_drafts.len(), 3);
        // Save one map's drafts: its lines are written, the other map's stay.
        let saved = api
            .call(&mut app, m::STRINGS_DRAFT_SAVE, json!({"map": "tiny"}))
            .unwrap();
        assert_eq!(saved["saved"].as_array().unwrap().len(), 2);
        assert_eq!(saved["failed"], json!([]));
        assert_eq!(saved["remaining"], 1);
        let list = read_lenient(&data, SCRATCH, "tiny");
        assert_eq!(
            list.iter().map(|o| (o.language, o.text.as_str())).collect::<Vec<_>>(),
            [(Language::English, "Hi"), (Language::German, "Hallo")]
        );
        assert!(read_lenient(&data, SCRATCH, "other").is_empty());
        // Discard drops the rest without writing it.
        let gone = api
            .call(&mut app, m::STRINGS_DRAFT_DISCARD, json!({"all": true}))
            .unwrap();
        assert_eq!(gone["discarded"], 1);
        assert!(app.string_drafts.is_empty());
        assert!(read_lenient(&data, SCRATCH, "other").is_empty());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_draft_is_written_to_its_own_package() {
        let data = temp("packages");
        let mut app = App::new();
        app.set_data_root(data.clone());
        let mut api = Api::new();
        // The same string drafted for two packages is two drafts.
        app.string_drafts.set(draft("tiny", "en", SCRATCH, GREETING), "Scratch".into());
        doc::new(&data, "mine", "Mine").unwrap();
        app.string_drafts.set(draft("tiny", "en", "mine", GREETING), "Mine".into());
        assert_eq!(app.string_drafts.len(), 2);
        api.call(&mut app, m::STRINGS_DRAFT_SAVE, json!({"package": "mine"})).unwrap();
        assert_eq!(read_lenient(&data, "mine", "tiny")[0].text, "Mine");
        assert!(read_lenient(&data, SCRATCH, "tiny").is_empty());
        assert_eq!(app.string_drafts.len(), 1);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn save_on_the_strings_page_writes_the_group_it_lists_alone() {
        use crate::app::Action;
        use crate::app::string_drafts::DraftGroup;
        let data = temp("shown");
        let mut app = App::new();
        app.set_data_root(data.clone());
        doc::new(&data, "mine", "Mine").unwrap();
        // A draft left in another package and another language, and one in view.
        app.string_drafts.set(draft("tiny", "en", SCRATCH, GREETING), "Scratch".into());
        app.string_drafts.set(draft("tiny", "de", "mine", GREETING), "Hallo".into());
        app.string_drafts.set(draft("tiny", "en", "mine", GREETING), "Mine".into());
        app.string_drafts.listed = Some(DraftGroup { map: "tiny".into(), language: "en".into(), package: "mine".into() });
        let before = app.string_drafts.revision();
        app.dispatch(Action::SaveStrings);
        let mine = read_lenient(&data, "mine", "tiny");
        assert_eq!(mine.iter().map(|o| (o.language, o.text.as_str())).collect::<Vec<_>>(), [(Language::English, "Mine")]);
        assert!(read_lenient(&data, SCRATCH, "tiny").is_empty(), "another package's draft is not written");
        assert_eq!(app.string_drafts.len(), 2, "the drafts out of view stay");
        assert!(app.string_drafts.get(&draft("tiny", "de", "mine", GREETING)).is_some());
        // The write moved the revision: the page lists again and shows it.
        assert!(app.string_drafts.revision() > before);
        // Save all writes the rest.
        app.dispatch(Action::SaveAllStrings);
        assert!(app.string_drafts.is_empty());
        assert_eq!(read_lenient(&data, SCRATCH, "tiny")[0].text, "Scratch");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_row_names_the_other_tags_that_hold_its_key() {
        let shared = |v: &Value, tag: &str, name: &str| {
            strings(v)
                .iter()
                .find(|r| r["tag"] == tag && r["name"] == name)
                .map(|r| r["shared"].clone())
                .unwrap()
        };
        // The title is in both tags' English spans: each row names the other.
        let en = rows(&localization(), &names(), &sources(), &filter(Some(Language::English), None));
        assert_eq!(shared(&en, "0xe0000001", "title"), json!([{"tag": "0xe0000002", "tag_name": "ui\\title"}]));
        assert_eq!(shared(&en, "0xe0000002", "title"), json!([{"tag": "0xe0000001", "tag_name": "ui\\menu"}]));
        // A key in one tag only shares with none.
        assert_eq!(shared(&en, "0xe0000001", "greeting"), json!([]));
        // The second tag has no Japanese span: in Japanese the title is the first tag's alone.
        let ja = rows(&localization(), &names(), &sources(), &filter(Some(Language::Japanese), None));
        assert_eq!(shared(&ja, "0xe0000001", "title"), json!([]));
        // A page that leaves the other tag's row out still names it: the write reaches it.
        let mut f = filter(Some(Language::English), None);
        (f.offset, f.limit) = (2, 1);
        let page = rows(&localization(), &names(), &sources(), &f);
        assert_eq!(strings(&page).len(), 1);
        assert_eq!(shared(&page, "0xe0000001", "title")[0]["tag"], "0xe0000002");
    }

    #[test]
    fn a_draft_saves_up_to_the_games_buffer_and_one_past_it_stays() {
        let data = temp("limit");
        let mut app = App::new();
        app.set_data_root(data.clone());
        let mut api = Api::new();
        // An icon is one UTF-16 unit, so 254 letters and an icon fill the buffer.
        let full = format!("{}\u{e100}", "x".repeat(MAX_TEXT - 1));
        assert_eq!(full.encode_utf16().count(), MAX_TEXT);
        app.string_drafts.set(draft("tiny", "en", SCRATCH, GREETING), full.clone());
        // A character past U+FFFF is two units: 254 letters and one go over.
        let over = format!("{}\u{1f600}", "x".repeat(MAX_TEXT - 1));
        assert_eq!(over.encode_utf16().count(), MAX_TEXT + 1);
        app.string_drafts.set(draft("tiny", "de", SCRATCH, GREETING), over);
        let done = api.call(&mut app, m::STRINGS_DRAFT_SAVE, json!({"all": true})).unwrap();
        assert_eq!(done["saved"].as_array().unwrap().len(), 1);
        assert_eq!(done["failed"][0]["language"], "de");
        assert!(done["failed"][0]["error"].as_str().unwrap().contains("UTF-16"));
        // The long one stays a draft and wrote nothing.
        assert_eq!(done["remaining"], 1);
        assert!(app.string_drafts.get(&draft("tiny", "de", SCRATCH, GREETING)).is_some());
        let list = read_lenient(&data, SCRATCH, "tiny");
        assert_eq!(list.iter().map(|o| (o.language, o.text.as_str())).collect::<Vec<_>>(), [(Language::English, full.as_str())]);
        assert!(check_text(&"x".repeat(MAX_TEXT)).is_ok());
        assert!(check_text(&"x".repeat(MAX_TEXT + 1)).is_err());
        let _ = std::fs::remove_dir_all(&data);
    }
}
