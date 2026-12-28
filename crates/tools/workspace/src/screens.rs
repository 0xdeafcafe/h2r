//! Screen docs and retail edit files (docs/extensions/game/ui-in-maps.md).

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Seek};
use std::path::Path;
use std::sync::Arc;

use content::package::Maps;
use content::patch::{OverlayView, Reader};
use game::ui_kit::inject::settings::{self, SettingsDoc};
use game::ui_kit::{data, icons, inject, parts, retail_edits};
use map::{FourCC, Map};
use map::build::TagSet;
use tags::ui::SCREEN;


const SILY: FourCC = FourCC(*b"sily");

/// What an item adds to the UI templates: screens, or setting pages.
enum Plan {
    Screens(Vec<inject::Entry>),
    Settings(Vec<SettingsDoc>),
}

use crate::build::{Cx, Failure};
use crate::builders::Job;
use crate::{MAX_FILE_BYTES, MapUnpin};

fn plan(job: &Job<'_>) -> Result<Vec<inject::Entry>, Failure> {
    let text = std::str::from_utf8(job.source).map_err(|e| e.to_string())?;
    let design = data::DesignDoc::parse(text).map_err(|e| e.to_string())?;
    // A screen is laid out with the package's own design, icons and parts,
    // and a tool that checks a package has none installed.
    data::with_design(design.clone(), || {
        let listed = |path: &str| -> Result<Option<&str>, Failure> {
            if !job.item.inputs.iter().any(|p| p == path) {
                return Ok(None);
            }
            let bytes = job.files.get(path).ok_or_else(|| format!("{path}: missing file"))?;
            Ok(Some(std::str::from_utf8(bytes).map_err(|e| format!("{path}: {e}"))?))
        };
        if let Some(text) = listed("icons.yaml")? {
            icons::offer(icons::Icons::parse(text).map_err(|e| e.to_string())?);
        }
        let parts = match listed("parts.yaml")? {
            Some(text) => parts::Parts::parse(text, None).map_err(|e| e.to_string())?,
            None => parts::Parts::default(),
        };
        parts::with_parts(Arc::new(parts), || entries(job, design))
    })
}

fn entries(job: &Job<'_>, design: data::DesignDoc) -> Result<Vec<inject::Entry>, Failure> {
    let mut docs = BTreeMap::new();
    for path in &job.item.inputs {
        if matches!(path.as_str(), "icons.yaml" | "parts.yaml") {
            continue;
        }
        if path == "links.yaml" {
            let bytes = job.files.get(path).ok_or("links.yaml: missing links file")?;
            let text = std::str::from_utf8(bytes).map_err(|e| format!("{path}: {e}"))?;
            data::links::parse_shared(text).map_err(|e| e.to_string())?;
            continue;
        }
        let file = Path::new(path);
        let name = file
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|_| file.extension().is_some_and(|ext| ext == "yaml"))
            .ok_or_else(|| format!("{path}: expected a screen YAML file"))?;
        let bytes = job
            .files
            .get(path)
            .ok_or_else(|| format!("{path}: missing screen file"))?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(format!("{path}: over the {MAX_FILE_BYTES} bytes a file may be").into());
        }
        let text = std::str::from_utf8(bytes).map_err(|e| format!("{path}: {e}"))?;
        let doc = data::ScreenDoc::parse(name, text, &design).map_err(|e| e.to_string())?;
        if docs.insert(name.to_owned(), doc).is_some() {
            return Err(format!("{path}: duplicate screen {name:?}").into());
        }
    }
    let entries = inject::package_plan(design, &docs)?;
    if entries.is_empty() {
        return Err("the item has no screen with a game ID".into());
    }
    Ok(entries)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    plan(job).map(|_| ())
}

pub fn apply(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    let plan = Plan::Screens(plan(job)?);
    apply_plan(cx, plan)
}

fn apply_plan(cx: &mut Cx<'_>, plan: Plan) -> Result<(), Failure> {
    // An earlier screen edit can move or grow the template. Materialize the
    // current set, then pin that snapshot so the injected panes' references
    // still point into the same template blocks when the final map is laid out.
    let Some(base) = cx.base else {
        let (map, _) = cx
            .set
            .build()
            .map_err(|e| format!("laying out UI templates: {e}"))?;
        let mut map = Map::from_reader(Cursor::new(map))
            .map_err(|e| format!("reading UI templates: {e}"))?;
        return pin_again(cx, &mut map, &plan, false);
    };
    // A streamed set is laid out over the file it was decomposed from and
    // pinned again with its prefix left there; the snapshot is that file,
    // as an overlay over the base (docs/runtime/vfs/storage.md).
    let (file, _) = crate::onto::lay_over(cx.set, base, cx.state.snapshot_over.as_ref())
        .map_err(|e| format!("laying out UI templates: {e}"))?;
    let mut source = base;
    let mut map = Map::from_reader(Reader::new(OverlayView {
        overlay: &file,
        base: &mut source,
    }))
    .map_err(|e| format!("reading UI templates: {e}"))?;
    pin_again(cx, &mut map, &plan, true)?;
    drop(map);
    cx.state.snapshot_over = Some(file);
    Ok(())
}

/// Inject `plan`'s screens into `map`, the current set laid out, and pin
/// that map as the set from here on (`streamed`: its prefix left in the
/// file, `TagSet::from_map_streamed`).
fn pin_again<R: Read + Seek>(
    cx: &mut Cx<'_>,
    map: &mut Map<R>,
    plan: &Plan,
    streamed: bool,
) -> Result<(), Failure> {
    let facts = match plan {
        Plan::Screens(entries) => inject::tag::read_facts(map, entries)
            .map(Facts::Screens)
            .map_err(|e| format!("{e:#}"))?,
        Plan::Settings(_) => settings::read_facts(map)
            .map(Facts::Settings)
            .map_err(|e| format!("{e:#}"))?,
    };
    let pinned = if streamed {
        TagSet::from_map_streamed(map)
    } else {
        TagSet::from_map(map)
    };
    let mut set = pinned.map_err(|e| format!("pinning UI templates: {e}"))?;
    let result = match (&facts, plan) {
        (Facts::Screens(f), Plan::Screens(entries)) => {
            let r = inject::tag::add_screens_to(&mut set, f, entries)
                .map_err(|e| format!("{e:#}"))?;
            Made {
                group: SCREEN,
                injected: r.injected.into_iter().map(|(n, _)| n).collect(),
                skipped: r.skipped,
                changed: r.changed,
                templates: r.templates,
            }
        }
        (Facts::Settings(f), Plan::Settings(docs)) => {
            let r = settings::add_settings_to(&mut set, f, docs).map_err(|e| format!("{e:#}"))?;
            Made {
                group: SILY,
                injected: r.injected,
                skipped: Vec::new(),
                changed: r.changed,
                templates: r.templates,
            }
        }
        _ => unreachable!("the facts are read for the plan"),
    };

    for name in &result.injected {
        cx.check_free(&Cx::key(result.group, name))?;
    }
    for id in result.changed {
        let entry = set.tag(id).ok_or("a changed UI tag left the set")?;
        let name = set.slots[id.index()]
            .name
            .as_deref()
            .ok_or("a changed UI tag has no name")?;
        let key = Cx::key(entry.group, name);
        cx.touch(id)?;
        cx.note_changed(&key);
    }
    let unpin = MapUnpin::new(map).map(|u| u.preserving(result.templates));
    cx.pin_snapshot(set, unpin);
    for name in result.injected {
        let key = Cx::key(result.group, &name);
        let id = cx.find(&key).ok_or("an injected tag left the set")?;
        cx.note_added(&key, id);
    }
    for (name, why) in result.skipped {
        eprintln!("package {:?}: {name} not added: {why}", cx.package);
    }
    Ok(())
}

/// The facts a [`Plan`] reads from the templates.
enum Facts {
    Screens(inject::tag::Facts),
    Settings(settings::Facts),
}

/// What either generator made, in one shape.
struct Made {
    group: FourCC,
    injected: Vec<String>,
    skipped: Vec<(String, String)>,
    changed: Vec<map::TagId>,
    templates: std::collections::BTreeSet<map::TagId>,
}

fn settings_docs(job: &Job<'_>) -> Result<Vec<SettingsDoc>, Failure> {
    let path = job
        .item
        .source
        .as_deref()
        .ok_or("expected a settings YAML file")?;
    let name = Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|_| path.ends_with(".yaml"))
        .ok_or_else(|| format!("{path}: expected a settings YAML file"))?;
    if job.source.len() as u64 > MAX_FILE_BYTES {
        return Err(format!("{path}: over the {MAX_FILE_BYTES} bytes a file may be").into());
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("{path}: {e}"))?;
    let docs = vec![SettingsDoc::parse(name, text)?];
    settings::check_all(&docs)?;
    Ok(docs)
}

pub fn check_settings(job: &Job<'_>) -> Result<(), Failure> {
    settings_docs(job).map(|_| ())
}

pub fn apply_settings(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    let plan = Plan::Settings(settings_docs(job)?);
    apply_plan(cx, plan)
}

fn edit_file(job: &Job<'_>) -> Result<retail_edits::EditFile, Failure> {
    let source = job
        .item
        .source
        .as_deref()
        .ok_or("expected a screen edit file")?;
    let text = std::str::from_utf8(job.source).map_err(|e| e.to_string())?;
    let name = source
        .strip_suffix(".yaml")
        .ok_or("expected a screen edit YAML file")?;
    let file = retail_edits::parse(name, text)?;
    let maps_match = match &job.item.maps {
        Maps::Names(names) => {
            matches!(names.as_slice(), [name] if name.eq_ignore_ascii_case(&file.map))
        }
        Maps::Scope(_) => false,
    };
    if !maps_match {
        return Err(format!("maps must name only {:?}, the edit file's map", file.map).into());
    }
    Ok(file)
}

pub fn check_edits(job: &Job<'_>) -> Result<(), Failure> {
    edit_file(job).map(|_| ())
}

pub fn apply_edits(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    let file = edit_file(job)?;
    let id = cx
        .set
        .slots
        .iter()
        .find_map(|slot| {
            let tag = slot.tag.as_ref()?;
            (tag.group == SCREEN && slot.name.as_ref()?.eq_ignore_ascii_case(&file.screen))
                .then_some(tag.id)
        })
        .ok_or_else(|| format!("the map has no screen tag {}", file.screen))?;
    let key = Cx::key(
        SCREEN,
        cx.set.slots[id.index()]
            .name
            .as_deref()
            .ok_or("a screen has no name")?,
    );
    let mut block = cx.read_block(id)?;
    retail_edits::apply::edit_block(&mut block, &file)?;
    cx.touch(id)?;
    cx.write_block(id, &key, block)?;
    cx.set.check_tag_memory = false;
    Ok(())
}
