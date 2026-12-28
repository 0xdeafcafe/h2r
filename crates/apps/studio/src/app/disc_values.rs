//! Disc-wide value search: the levels one at a time, each read by
//! `crates/tools/tag-document`'s `values`, on a thread of its own for the
//! window.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub use ::tag_document::values::*;

use super::App;
use super::disc_search::{self, DocInput};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::disc_search::Query;
    use crate::app::{TagDoc, tag_api};
    use serde_json::json;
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
}
