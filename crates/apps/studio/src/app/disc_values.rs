//! Disc-wide value search. Read one map at a time and reuse the field
//! decoder so enum, flag, string and reference values match the tag form.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use serde_json::{Value, json};
use tags::registry::{Kind, Layout};

use super::disc_search::{self, DocInput, Query};
use super::tag_api;
use super::tag_doc::{Access, TagEntry};
use super::{App, TagDoc};

/// A reference in a matching field, in the same map as its owner.
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub tag: u32,
    pub group: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub map: String,
    pub tag: u32,
    pub group: String,
    pub name: String,
    pub path: String,
    pub field: String,
    pub value: Value,
    pub display: String,
    pub target: Option<Reference>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Results {
    pub hits: Vec<Hit>,
    pub truncated: bool,
    pub problems: Vec<String>,
}

impl Results {
    pub fn json(&self) -> Value {
        json!({
            "hits": self.hits.iter().map(|h| json!({
                "map": h.map, "tag": h.tag, "group": h.group, "name": h.name,
                "path": h.path, "field": h.field, "value": h.value, "display": h.display,
                "target": h.target.as_ref().map(|r| json!({"tag": r.tag, "group": r.group})),
            })).collect::<Vec<_>>(),
            "truncated": self.truncated,
            "problems": self.problems,
        })
    }
}

/// Search on request. A result limit stops the scan at the first omitted
/// match. Missing or unreadable maps are identified in the response.
pub fn search(app: &App, text: &str, any: bool, limit: usize) -> Result<Results, String> {
    let query = parse(text, any, limit)?;
    let cancelled = AtomicBool::new(false);
    let mut results = Results::default();
    for map in disc_search::map_names(app) {
        if !query.includes_map(&map) {
            continue;
        }
        if let Err(e) = disc_search::with_doc(app, &map, |doc| {
            scan_map(&mut results, &map, doc, &query, any, limit, &cancelled)
        }) {
            results.problems.push(format!("{map}: {e}"));
        }
        if results.truncated {
            break;
        }
    }
    Ok(results)
}

fn parse(text: &str, any: bool, limit: usize) -> Result<Query, String> {
    let query = Query::parse(text, any);
    if query.terms().is_empty() && !query.names_fields() {
        return Err("Type a field value to search for.".into());
    }
    if limit == 0 {
        return Err("The result limit must be at least one.".into());
    }
    Ok(query)
}

/// The window keeps drawing while this job scans. Dropping it cancels
/// between elements or maps and prevents a stale result replacing the UI.
pub struct Job {
    rx: Receiver<Results>,
    cancelled: Arc<AtomicBool>,
}

impl Job {
    pub fn start(app: &App, text: &str, any: bool, limit: usize) -> Result<Self, String> {
        let query = parse(text, any, limit)?;
        let maps: Vec<_> = disc_search::map_names(app)
            .into_iter()
            .filter(|map| query.includes_map(map))
            .map(|map| {
                let input = DocInput::capture(app, &map);
                (map, input)
            })
            .collect();
        let registry = app.tags.registry();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancelled);
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("disc-value-search".into())
            .spawn(move || {
                let mut results = Results::default();
                for (map, input) in maps {
                    if stop.load(Ordering::Relaxed) || results.truncated {
                        break;
                    }
                    match input.open(registry) {
                        Ok(doc) => scan_map(&mut results, &map, &doc, &query, any, limit, &stop),
                        Err(error) => results.problems.push(format!("{map}: {error}")),
                    }
                }
                let _ = tx.send(results);
            })
            .map_err(|e| format!("Could not start value search: {e}"))?;
        Ok(Self { rx, cancelled })
    }

    pub fn poll(&self) -> Option<Result<Results, String>> {
        match self.rx.try_recv() {
            Ok(results) => Some(Ok(results)),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("The value search stopped.".into())),
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

fn scan_map(
    results: &mut Results,
    map: &str,
    doc: &TagDoc,
    query: &Query,
    any: bool,
    limit: usize,
    cancelled: &AtomicBool,
) {
    let mut scan = Scan::new(query, any, limit, results, cancelled);
    for tag in doc.tags() {
        if scan.stopped() {
            break;
        }
        let group = super::kinds::group_id(tag.group);
        if matches!(tag.access, Access::None(_)) || !query.includes(map, &group) {
            continue;
        }
        if let Some(layout) = doc.layout(tag.id) {
            let mut field_path = String::new();
            let root = Root {
                doc,
                tag,
                map,
                group: &group,
            };
            scan.element(&root, tag.address, layout, tag.size, &mut field_path);
            if scan.results.truncated {
                break;
            }
        }
    }
}

/// Whether a field holds nothing: zeroes, or a reference to no tag.
fn unset(kind: &Kind, bytes: &[u8]) -> bool {
    let all = |bytes: &[u8], with: u8| bytes.iter().all(|b| *b == with);
    match kind {
        Kind::TagRef { .. } => bytes.get(4..8).is_none_or(|id| all(id, 0xff) || all(id, 0)),
        Kind::Datum { .. } => all(bytes, 0xff) || all(bytes, 0),
        _ => all(bytes, 0),
    }
}

struct Root<'a> {
    doc: &'a TagDoc,
    tag: &'a TagEntry,
    group: &'a str,
    map: &'a str,
}

struct Scan<'a> {
    results: &'a mut Results,
    query: &'a Query,
    limit: usize,
    any: bool,
    cancelled: &'a AtomicBool,
    /// Skip decoding numeric or hex blobs when the query cannot occur
    /// in their printed representation.
    numeric: bool,
    hex: bool,
}

/// The target comes from the complete map-local datum, even when two tags
/// have the same path. The raw API value is retained separately.
pub(crate) fn reference_display(
    doc: &TagDoc,
    kind: &Kind,
    bytes: &[u8],
) -> Option<(String, Option<Reference>)> {
    let datum = match kind {
        Kind::TagRef { .. } => bytes.get(4..8)?,
        Kind::Datum { .. } => bytes.get(..4)?,
        _ => return None,
    };
    let id = map::TagId(u32::from_le_bytes(datum.try_into().ok()?));
    let target = doc.tag(id).map(|t| Reference {
        tag: t.id.0,
        group: super::kinds::group_id(t.group),
    });
    Some((tag_api::display_name(doc, id), target))
}

impl<'a> Scan<'a> {
    fn new(
        query: &'a Query,
        any: bool,
        limit: usize,
        results: &'a mut Results,
        cancelled: &'a AtomicBool,
    ) -> Self {
        let plausible = |accept: fn(u8) -> bool| {
            let mut terms = query.terms().iter().map(|term| term.bytes().all(accept));
            if any {
                terms.any(|ok| ok)
            } else {
                terms.all(|ok| ok)
            }
        };
        Self {
            results,
            query,
            limit,
            any,
            cancelled,
            numeric: plausible(|b| b.is_ascii_digit() || b"-+.e[],nul".contains(&b)),
            hex: plausible(|b| b.is_ascii_hexdigit()),
        }
    }

    fn stopped(&self) -> bool {
        self.results.truncated || self.cancelled.load(Ordering::Relaxed)
    }

    fn element(
        &mut self,
        root: &Root<'_>,
        at: u32,
        layout: &Layout,
        available: u32,
        path: &mut String,
    ) {
        // Some maps use a shorter root layout. Decode only whole fields
        // inside the tag and read the overlay once for this element.
        let size = available.min(layout.size);
        let Some(bytes) = root.doc.read(root.tag.id, at, size) else {
            return;
        };
        let prefix = path.len();
        for f in &layout.fields {
            if self.stopped() {
                break;
            }
            // A field of another name can still be a list that has it.
            if !matches!(f.kind, Kind::Block(_)) && !self.query.includes_field(&f.name) {
                continue;
            }
            let width = f.kind.width();
            let Some(end) = f.offset.checked_add(width).filter(|&end| end <= size) else {
                continue;
            };
            match &f.kind {
                Kind::Pad { .. } => continue,
                Kind::Float { .. }
                | Kind::Int { .. }
                | Kind::Unknown { .. }
                | Kind::Raw
                | Kind::RawSize { .. }
                | Kind::Word
                    if !self.numeric =>
                {
                    continue;
                }
                Kind::Bsp | Kind::Data if !self.hex => continue,
                Kind::Block(child) => {
                    let Some(pair) = at.checked_add(f.offset) else {
                        continue;
                    };
                    let Some((count, start)) = root.doc.block(root.tag.id, pair, child) else {
                        continue;
                    };
                    if child.size == 0 || count == 0 {
                        continue;
                    }
                    path.push_str(&f.name);
                    let list = path.len();
                    for i in 0..count {
                        let Some(address) = i
                            .checked_mul(child.size)
                            .and_then(|offset| start.checked_add(offset))
                        else {
                            break;
                        };
                        use std::fmt::Write;
                        write!(path, "[{i}].").unwrap();
                        self.element(root, address, child, child.size, path);
                        path.truncate(list);
                        if self.stopped() {
                            break;
                        }
                    }
                    path.truncate(prefix);
                    continue;
                }
                _ => {}
            }
            let field_bytes = &bytes[f.offset as usize..end as usize];
            // With no words, every tag that sets the field.
            if self.query.terms().is_empty() && unset(&f.kind, field_bytes) {
                continue;
            }
            let value = tag_api::value_of(root.doc, root.tag.id, at, f, field_bytes);
            let reference = reference_display(root.doc, &f.kind, field_bytes);
            let raw = match &value {
                Value::Null if reference.is_none() => continue,
                Value::String(s) => s.clone(),
                _ => value.to_string(),
            };
            let text = raw.to_lowercase();
            let named = reference.as_ref().map(|(name, _)| name.to_lowercase());
            let mut matches = self.query.terms().iter().map(|word| {
                text.contains(word.as_str())
                    || named.as_ref().is_some_and(|n| n.contains(word.as_str()))
            });
            let matched = if self.any {
                matches.any(|ok| ok)
            } else {
                matches.all(|ok| ok)
            };
            if !matched {
                continue;
            }
            if self.results.hits.len() == self.limit {
                self.results.truncated = true;
                break;
            }
            let (display, target) = reference.unwrap_or_else(|| {
                if matches!(f.kind, Kind::StringId)
                    && root
                        .doc
                        .string(u32::from_le_bytes(
                            field_bytes.try_into().expect("string ID is four bytes"),
                        ))
                        .is_none()
                {
                    ("Unknown string ID".into(), None)
                } else {
                    (raw, None)
                }
            });
            self.results.hits.push(Hit {
                map: root.map.to_owned(),
                tag: root.tag.id.0,
                group: root.group.to_owned(),
                name: tag_api::display_name(root.doc, root.tag.id),
                path: root.tag.name.clone(),
                field: format!("{path}{}", f.name),
                display,
                target,
                value,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{TagAction, tag_tests};
    use scenario_edit::fixture::{META, META_FILE, put};

    fn doc(bytes: Vec<u8>) -> TagDoc {
        let mut map = map::Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
        let mut doc = TagDoc::new(tag_tests::registry());
        doc.load(&mut map).unwrap();
        doc
    }

    fn find(doc: &TagDoc, q: &str, limit: usize) -> Results {
        let mut results = Results::default();
        scan_map(
            &mut results,
            "example",
            doc,
            &Query::parse(q, false),
            false,
            limit,
            &AtomicBool::new(false),
        );
        results
    }

    #[test]
    fn nested_values_follow_edits_and_reference_paths() {
        let mut doc = doc(tag_tests::map());
        let tag = tag_tests::weap_id();
        let edit = tag_api::set_field(&doc, tag, "parts[1].value", &json!(62418)).unwrap();
        let TagAction::Write(write) = edit else {
            panic!("expected a field write")
        };
        doc.write(write).unwrap();

        let found = find(&doc, "62418 group:weap in:example", 1);
        assert_eq!(found.hits.len(), 1);
        assert!(!found.truncated);
        let hit = &found.hits[0];
        assert_eq!(
            (hit.tag, hit.field.as_str(), &hit.value),
            (tag.0, "parts[1].value", &json!(62418))
        );
        let kit = find(&doc, "kit", 10).hits.remove(0);
        assert_eq!(kit.field, "parts[0].item");
        assert_eq!(kit.display, "kit");
        assert_eq!(
            kit.target,
            Some(Reference {
                tag: scenario_edit::fixture::id(3).0,
                group: "itmc".into(),
            })
        );
        let blank = find(&doc, "no tag group:weap", 10);
        assert!(blank.hits.iter().any(|h| h.field == "parts[1].item"
            && h.display == "No tag"
            && h.value.is_null()
            && h.target.is_none()));
        // A field by its name, in the tags of a class, whatever it holds.
        let set = find(&doc, "group:weap field:item", 10).hits;
        assert!(set.iter().all(|h| h.field.rsplit('.').next() == Some("item")) && set.iter().any(|h| h.display == "kit"));
        assert!(set.iter().all(|h| h.display != "No tag"), "a reference to nothing does not set it");
        assert!(find(&doc, "62418 field:item", 10).hits.is_empty());
        assert!(find(&doc, "62418 in:another", 1).hits.is_empty());
        assert!(find(&doc, "62418 group:itmc", 1).hits.is_empty());
    }

    #[test]
    fn missing_reference_keeps_its_raw_value_without_a_jump() {
        let mut bytes = tag_tests::map();
        put(&mut bytes, META_FILE + 0x1114, 0xdeadbeef);
        let result = find(&doc(bytes), "missing tag group:weap", 10);
        let hit = result
            .hits
            .iter()
            .find(|h| h.field == "parts[0].item")
            .unwrap();
        assert_eq!(hit.display, "Missing tag");
        assert_eq!(hit.value, json!("0xdeadbeef"));
        assert!(hit.target.is_none());
    }

    #[test]
    fn scans_past_the_tag_read_preview_and_reports_omitted_hits() {
        let mut bytes = tag_tests::map();
        let addr = 0x1400;
        put(&mut bytes, META_FILE + 0x1108, 70);
        put(&mut bytes, META_FILE + 0x110c, META + addr as u32);
        for i in [66, 69] {
            put(&mut bytes, META_FILE + addr + i * 12 + 8, 123456);
        }
        let doc = doc(bytes);
        let limited = find(&doc, "group:weap 123456", 1);
        assert!(limited.truncated);
        assert_eq!(limited.hits[0].field, "parts[66].value");
        let full = find(&doc, "group:weap 123456", 2);
        assert!(!full.truncated);
        assert_eq!(full.hits[1].field, "parts[69].value");
    }

    #[test]
    fn only_actual_enum_and_flag_values_match() {
        let doc = doc(tag_tests::map());
        assert_eq!(find(&doc, "AUTO", 1).hits[0].field, "mode");
        assert_eq!(find(&doc, "loud", 1).hits[0].field, "flags");
        assert!(find(&doc, "quiet", 10).hits.is_empty());
    }

    #[test]
    fn window_job_reads_other_maps_and_keeps_the_edits_from_submit_time() {
        use crate::app::{Action, ToolKind};
        let temp = std::env::temp_dir().join(format!(
            "h2-studio-disc-values-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&temp).unwrap();
        let (mut app, _, bytes) = tag_tests::app(&temp);
        std::fs::write(temp.join("second.map"), bytes).unwrap();
        app.dispatch(Action::OpenSource(temp.clone()));
        app.dispatch(Action::SelectMap("example".into()));
        app.dispatch(Action::SetTool(ToolKind::Tags));
        app.sync_tags();
        let tag = tag_tests::weap_id();
        let write = |doc: &mut TagDoc, value| {
            let TagAction::Write(edit) =
                tag_api::set_field(doc, tag, "parts[0].value", &json!(value)).unwrap()
            else {
                panic!("expected a field write")
            };
            doc.write(edit).unwrap();
        };
        write(&mut app.tags, 62418);
        let query = "group:weap 62418 auto";
        let expected = search(&app, query, true, 10).unwrap();
        let job = Job::start(&app, query, true, 10).unwrap();
        write(&mut app.tags, 80012);
        let found = job.rx.recv().unwrap();
        assert_eq!(found, expected);
        assert!(found.problems.is_empty());
        assert!(
            found
                .hits
                .iter()
                .any(|h| h.map == "example" && h.value == 62418)
        );
        assert!(
            found
                .hits
                .iter()
                .any(|h| h.map == "second" && h.value == "auto")
        );
        assert!(search(&app, query, false, 10).unwrap().hits.is_empty());
        drop(app);
        std::fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn filters_alone_and_empty_limits_are_refused() {
        assert!(parse("group:weap in:example", false, 10).is_err());
        assert!(parse("auto", true, 0).is_err());
    }
}
