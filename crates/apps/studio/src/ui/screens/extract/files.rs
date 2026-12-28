//! The document: each tag with the files it will write, or those the last
//! run wrote. A tag opens to its files. What will be written is read from
//! the tags, a few a frame, and kept until the options, the folder or the
//! tags change.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dear_imgui_rs::Ui;
use map::TagId;

use super::list::{List, icon};
use super::{Does, View, folder_name, off};
use crate::app::App;
use crate::app::extract::{Item, Kind, Options, Planned, Written};
use crate::app::frame::plural;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len, Pad, Stick};
use crate::ui::kit::row::{Row, Rows};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::text;
use crate::ui::kit::{bar, form, words};
use crate::ui::screens::changes::parts::Sight;
use crate::ui::shell::Cx;

/// How much of a frame goes on reading what will be written.
const A_FRAME: Duration = Duration::from_millis(4);

/// A tag and its files, as the list draws them.
struct Line<'a> {
    /// `group:path`.
    id: &'a str,
    kind: Kind,
    /// What it stands as: how many files, or that it has not been read.
    note: String,
    files: &'a [PathBuf],
    notes: &'a [String],
    error: Option<&'a str>,
}

/// What a press on the list asks.
enum Hit {
    /// The icon at the right of a tag's row, by the row's number.
    Trail(usize),
    /// A file, to show it.
    File(PathBuf),
    Folder(PathBuf),
}

/// What the plans were made for.
#[derive(PartialEq)]
struct For {
    map: Option<String>,
    out: PathBuf,
    options: Options,
    rev: u64,
}

#[derive(Default)]
pub(super) struct Files {
    of: Option<For>,
    plans: HashMap<TagId, Planned>,
    /// A completed run's result fits in the toolbar on wide pages.
    pub(super) result_in_tools: bool,
    /// The tags whose files show, by their id.
    open: HashSet<String>,
    /// Results start expanded so the files can be inspected immediately.
    closed: HashSet<String>,
}

/// A file's path under the folder it goes in.
fn under<'a>(out: &Path, file: &'a Path) -> std::borrow::Cow<'a, str> {
    file.strip_prefix(out).unwrap_or(file).to_string_lossy()
}

fn short_name(tag: &str) -> &str {
    tag.rsplit([':', '/', '\\']).next().filter(|s| !s.is_empty()).unwrap_or(tag)
}

/// Names come from the writer suffixes, including a sound's range and take.
fn role(kind: Kind, leaf: &str) -> String {
    for (ending, what) in [
        (".bitmap.json", "Picture settings"), (".sound.json", "Sound settings"),
        (".materials.json", "Materials"), (".placements.json", "Placements"),
        (".strings.json", "Strings"), (".strings.csv", "Strings"),
        (".collision.glb", "Collision"), (".collision.obj", "Collision"),
        (".physics.glb", "Physics"), (".physics.obj", "Physics"),
        (".mtl", "Materials"), (".dds", "All sizes"), (".cross.png", "Cube cross"),
    ] {
        if leaf.ends_with(ending) {
            return what.into();
        }
    }
    let ext = leaf.rsplit('.').next().unwrap_or_default();
    match (kind, ext) {
        (Kind::Sound, "wav" | "flac") => {
            if let Some((_, rest)) = leaf.rsplit_once(".r")
                && let Some((range, take)) = rest.split_once(".p")
                && let (Ok(r), Ok(p)) = (range.parse::<u32>(), take.split('.').next().unwrap_or_default().parse::<u32>())
            {
                let take = p.saturating_add(1);
                return if r == 0 { format!("Take {take}") } else { format!("Range {}, take {take}", r.saturating_add(1)) };
            }
            "Sound"
        }
        (Kind::Bitmap, "png") => "Picture",
        (_, "png") => "Texture",
        (Kind::Structure, "glb" | "obj") => "Structure",
        (_, "glb" | "obj") => "Model",
        _ => "File",
    }.into()
}

fn failure(why: &str) -> &'static str {
    let lower = why.to_lowercase();
    if lower.contains("permission") || lower.contains("read-only") {
        "Choose a folder you can write to"
    } else if lower.contains("no space") {
        "There is no space left in this folder"
    } else if lower.contains("disc") {
        "This tag needs its original disc data"
    } else if lower.contains("samples") {
        "This sound has no readable samples"
    } else {
        "The tag could not be written. Point here for details"
    }
}

/// The line over the list: what it comes to, or how far a run is.
fn head(ui: &Ui, area: Area, words: &str, share: Option<f32>) {
    let label = area.pad(Pad::sides(space::EDGE, 0.0));
    let ([x, y], _) = label.corners();
    text(ui, &crate::theme::paint(), x, y, label.height(), label.width(), t::DIM, words);
    if share.is_some() {
        area.stick(Stick::Bottom, [area.width(), space::ICON]).draw(ui, |progress| {
            feedback::progress(ui, progress.width(), share);
        });
    }
}

impl Files {
    /// Read what is not known yet of the picked tags, for as long as a
    /// frame has. Whether all of it is known.
    fn plan(&mut self, app: &mut App, list: &List) -> bool {
        let now = For {
            map: app.shown_map_name().map(str::to_owned),
            out: app.extract_out(),
            options: app.extract.options.clone(),
            rev: app.shown_tags().rev(),
        };
        if self.of.as_ref() != Some(&now) {
            self.plans.clear();
        }
        let picked = &app.extract.picked;
        let missing: Vec<&Item> =
            picked.iter().filter(|t| !self.plans.contains_key(*t)).filter_map(|t| list.get(*t)).collect();
        let from = Instant::now();
        let mut whole = true;
        for item in missing {
            if from.elapsed() > A_FRAME {
                whole = false;
                break;
            }
            self.plans.insert(item.tag, app.extract_plan_item(item, &now.out, &now.options));
        }
        self.of = Some(now);
        whole
    }

    /// What the picked tags will write.
    pub(super) fn planned(&mut self, cx: &mut Cx<'_, '_>, list: &List) {
        let ui = cx.ui;
        let whole = self.plan(cx.app, list);
        if !whole {
            crate::api::server::wake();
        }
        let out = cx.app.extract_out();
        let items: Vec<&Item> = cx.app.extract.picked.iter().filter_map(|t| list.get(*t)).collect();
        let lines: Vec<Line<'_>> = items
            .iter()
            .map(|item| {
                let plan = self.plans.get(&item.tag);
                let (files, notes): (&[PathBuf], &[String]) = match plan {
                    Some(p) => (&p.files, &p.notes),
                    None => (&[], &[]),
                };
                let note = match plan {
                    None => "Reading".to_owned(),
                    Some(_) if files.is_empty() => "Nothing to write".to_owned(),
                    Some(_) => plural(files.len(), "file", "files"),
                };
                Line { id: &item.id, kind: item.kind, note, files, notes, error: None }
            })
            .collect();
        let files: usize = lines.iter().map(|l| l.files.len()).sum();
        let words = if whole {
            format!("{} to extract", plural(files, "file", "files"))
        } else {
            "Reading the selected tags".to_owned()
        };
        let mut document = Dock::new(ui, Area::here(ui, cx.room));
        document.top(size::BAND, |area| head(ui, area, &words, None));
        let trail = (Icon::Remove, "Clear pick", "Removes the tag from this selection");
        let hit = document.fill(|area| draw(ui, area.size(), cx.focused, &out, &lines, trail, false, None, &mut self.open)).flatten();
        if let Some(Hit::Trail(n)) = hit {
            let gone = items[n].tag;
            cx.app.extract.picked.retain(|t| *t != gone);
        }
    }

    /// What the run under way or the last one wrote.
    pub(super) fn written(&mut self, cx: &mut Cx<'_, '_>) -> Option<Does> {
        let ui = cx.ui;
        let extract = &cx.app.extract;
        let rows = extract.job.as_ref().map_or(&extract.last, |job| &job.results);
        if rows.is_empty() && extract.job.is_none() {
            let (act, does) = match off(cx.app) {
                None => (("Extract", super::RUN), Does::Extract),
                Some(_) => (("See what is picked", "Shows what each tag will write"), Does::View(View::Picked)),
            };
            let hint = "Extract tags to see the files here and check any errors.";
            let pressed = feedback::empty(
                ui,
                "extract-no-run",
                Icon::Download,
                "No files extracted yet",
                hint,
                Some(act),
                cx.room,
            );
            return pressed.then_some(does);
        }
        let out = cx.app.extract_result_root()?;
        let lines: Vec<Line<'_>> = rows.iter().map(line_of).collect();
        let mut document = Dock::new(ui, Area::here(ui, cx.room));
        if let Some((done, of, at)) = cx.app.extract_progress() {
            let fraction = done as f32 / of.max(1) as f32;
            document.top(size::BAND, |area| head(ui, area, &format!("Writing {at}"), Some(fraction)));
        } else if !self.result_in_tools {
            document.top(size::BAND, |area| head(ui, area, &result(rows).1, None));
        }
        let reveal_folder = document.top(size::TABLE_ROW, |area| destination(ui, area, out)).unwrap_or_default();
        if reveal_folder {
            return Some(Does::Reveal);
        }
        let trail = (Icon::FolderOpen, host_shell::words::show_in_manager(), "Shows the first file it wrote");
        let hit = document.fill(|area| draw(ui, area.size(), cx.focused, out, &lines, trail, true, cx.app.extract.selected_output.as_deref(), &mut self.closed)).flatten()?;
        let path = match hit {
            Hit::Trail(n) => rows[n].files.first()?.clone(),
            Hit::File(path) => {
                cx.app.extract.selected_output = Some(path.clone());
                path
            },
            Hit::Folder(path) => path,
        };
        super::reveal(cx.app, path);
        None
    }
}

fn destination(ui: &Ui, area: Area, out: &Path) -> bool {
    let full = out.to_string_lossy();
    let reveal = Button::new("extract-written-root-trail", "Show folder", "Opens the folder this run wrote into")
        .item_label("##extract-written-root-trail").tone(Tone::Link);
    let mut row = Dock::new(ui, area.pad(Pad::sides(space::icon(), 0.0)));
    let left = row.rest().width() - reveal.natural(ui) - space::WORD;
    let root = row.left(Len::Is(left.max(1.0)), |area| {
        let _bold = words::push_bold(ui);
        let room = area.width() - size::ICON - 2.0 * space::icon() - space::WORD;
        let shown = words::fit_middle(ui, &folder_name(out), room);
        Row::new("extract-written-root", &shown).list().pitch(size::TABLE_ROW).icon(Icon::FolderOpen)
            .does(&full).show_width(ui, area.width()).clicked
    }).unwrap_or_default();
    let open = row.fill(|_| bar::centred(ui, size::BUTTON, || reveal.show(ui))).unwrap_or_default();
    root || open
}

fn line_of(row: &Written) -> Line<'_> {
    let note = match &row.error {
        Some(_) => "Not written".to_owned(),
        None => plural(row.files.len(), "file", "files"),
    };
    Line { id: &row.id, kind: row.kind, note, files: &row.files, notes: &row.notes, error: row.error.as_deref() }
}

/// What a run that ended came to.
pub(super) fn result(rows: &[Written]) -> (Level, String) {
    let failed = rows.iter().filter(|r| r.error.is_some()).count();
    let good = plural(rows.len() - failed, "tag", "tags");
    if failed == 0 {
        let files = plural(rows.iter().map(|row| row.files.len()).sum(), "file", "files");
        (Level::Done, format!("{good} wrote {files}"))
    } else {
        (Level::Error, format!("{good} extracted, {failed} failed"))
    }
}

/// The list. `trail` is the icon at the right of a tag that has files, and
/// `made` says the files are there to be shown.
#[allow(clippy::too_many_arguments)]
fn draw(
    ui: &Ui,
    room: [f32; 2],
    focused: bool,
    out: &Path,
    lines: &[Line<'_>],
    trail: (Icon, &str, &str),
    made: bool,
    selected: Option<&Path>,
    toggled: &mut HashSet<String>,
) -> Option<Hit> {
    let mut asked = None;
    Rows::default().actions().scroll(ui, "##extract-files", room, || {
        let sight = Sight::of(ui);
        for (n, l) in lines.iter().enumerate() {
            let parts = !l.files.is_empty() || !l.notes.is_empty() || l.error.is_some();
            let mut is = parts && (made != toggled.contains(l.id));
            let height = if made { size::BAND } else { size::TABLE_ROW };
            if sight.has(ui, height) {
                let id = format!("extract-line-{n}");
                let (toggled_row, action) = if made {
                    let trail_id = format!("{id}-trail");
                    let reveal = Button::new(&trail_id, trail.1, trail.2).icon(trail.0).tone(Tone::Link);
                    let show = !l.files.is_empty();
                    let width = if show { reveal.natural(ui) } else { 0.0 };
                    let mut action = false;
                    let flipped = form::band_with(ui, &id, short_name(l.id), &l.note, &mut is, width, || {
                        action = reveal.show(ui);
                    });
                    (flipped, action)
                } else {
                    let look = if l.error.is_some() { Icon::Error } else { icon(l.kind) };
                    let hit = Row::new(&id, short_name(l.id)).tree(0, parts.then_some(is)).pitch(height).icon(look).note(&l.note)
                        .selected(false, focused).does(l.id).trail(trail.0, trail.1, trail.2).show(ui);
                    let flipped = hit.clicked || hit.fold.is_some();
                    if flipped {
                        is = hit.fold.unwrap_or(!is);
                    }
                    (flipped, hit.trail || hit.at.key(ui, dear_imgui_rs::Key::Delete))
                };
                if action {
                    asked = Some(Hit::Trail(n));
                } else if parts && toggled_row {
                    if is != made {
                        toggled.insert(l.id.to_owned());
                    } else {
                        toggled.remove(l.id);
                    }
                }
            }
            if !is {
                continue;
            }
            let mut previous = None;
            for (m, file) in l.files.iter().enumerate() {
                let folder = file.parent().unwrap_or(out);
                if previous != Some(folder) && folder != out && sight.has(ui, size::TABLE_ROW) {
                    let relative = format!("{}{}", under(out, folder), std::path::MAIN_SEPARATOR);
                    let full = folder.to_string_lossy();
                    let id = format!("extract-dir-{n}-{m}");
                    let row = Row::new(&id, &relative).pitch(size::TABLE_ROW).icon(Icon::Folder).dim(true).does(&full);
                    let hit = if made { row.list() } else { row.tree(1, None) }.show(ui);
                    if made && hit.clicked {
                        asked = Some(Hit::Folder(folder.to_owned()));
                    }
                }
                previous = Some(folder);
                if !sight.has(ui, size::TABLE_ROW) {
                    continue;
                }
                let id = format!("extract-file-{n}-{m}");
                let full = file.to_string_lossy();
                let leaf = file.file_name().and_then(|f| f.to_str()).unwrap_or(&full);
                let role = role(l.kind, leaf);
                let image = match file.extension().and_then(|ext| ext.to_str()) {
                    Some("json" | "csv" | "mtl") => Icon::Text,
                    Some("dds") => Icon::Layers,
                    Some("png") => Icon::Picture,
                    _ if role == "Collision" => Icon::Volume,
                    _ if role == "Physics" => Icon::Mesh,
                    _ => icon(l.kind),
                };
                let depth = if made { 0 } else if folder == out { 1 } else { 2 };
                let mut row = Row::new(&id, leaf).tree(depth, None).pitch(size::TABLE_ROW).icon(image)
                    .role(&role, size::FILE_ROLE).selected(selected == Some(file.as_path()), focused).does(&full);
                if made {
                    row = row.trail(Icon::FolderOpen, host_shell::words::show_in_manager(), "Reveals this file");
                }
                let hit = row.show(ui);
                if made && (hit.clicked || hit.trail) {
                    asked = Some(Hit::File(file.clone()));
                }
            }
            let said = l.error.map(|e| (Level::Error, e));
            let notes = l.notes.iter().map(|n| (Level::Info, n.as_str()));
            for (m, (level, words)) in said.into_iter().chain(notes).enumerate() {
                if sight.has(ui, size::TABLE_ROW) {
                    let look = if level == Level::Error { Icon::Error } else { Icon::Info };
                    let summary = if level == Level::Error { failure(words) } else { words };
                    Row::new(&format!("extract-note-{n}-{m}"), summary)
                        .tree(1, None)
                        .pitch(size::TABLE_ROW)
                        .icon(look)
                        .selected(false, focused)
                        .does(words)
                        .show(ui);
                }
            }
        }
    });
    asked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_keep_distinct_files_and_sound_takes_clear() {
        assert_eq!(short_name(r"mode:objects\vehicles\jeep"), "jeep");
        assert_eq!(role(Kind::Sound, "start.r0.p1.engine.wav"), "Take 2");
        assert_eq!(role(Kind::Sound, "start.r1.p1.engine.wav"), "Range 2, take 2");
        assert_eq!(role(Kind::Sound, "start.sound.json"), "Sound settings");
        assert_eq!(role(Kind::Model, "jeep.physics.glb"), "Physics");
        assert_eq!(role(Kind::Model, "jeep.collision.obj"), "Collision");
        assert_eq!(role(Kind::Model, "jeep.textures.png"), "Texture");
    }

    #[test]
    fn a_run_says_what_it_came_to_and_files_stand_under_their_folder() {
        let row = |files: &[&str], error: Option<&str>| Written {
            id: "snd!:a".into(),
            kind: Kind::Sound,
            files: files.iter().map(PathBuf::from).collect(),
            notes: Vec::new(),
            error: error.map(str::to_owned),
        };
        let rows = [row(&["/out/a.wav", "/out/a.json"], None), row(&[], Some("no samples"))];
        assert_eq!(result(&rows), (Level::Error, "1 tag extracted, 1 failed".to_owned()));
        assert_eq!(result(&rows[..1]), (Level::Done, "1 tag wrote 2 files".to_owned()));
        assert_eq!((line_of(&rows[0]).note.as_str(), line_of(&rows[1]).note.as_str()), ("2 files", "Not written"));
        assert_eq!(under(Path::new("/out"), Path::new("/out/a/b.wav")), "a/b.wav");
        assert_eq!(under(Path::new("/out"), Path::new("/else/b.wav")), "/else/b.wav");
    }
}
