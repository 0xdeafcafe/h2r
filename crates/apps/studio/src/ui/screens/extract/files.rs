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
use super::{Does, View, off};
use crate::app::App;
use crate::app::extract::{Item, Kind, Options, Planned, Written};
use crate::app::frame::plural;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll, text};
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
    /// The tags whose files show, by their id.
    open: HashSet<String>,
}

/// A file's path under the folder it goes in.
fn under<'a>(out: &Path, file: &'a Path) -> std::borrow::Cow<'a, str> {
    file.strip_prefix(out).unwrap_or(file).to_string_lossy()
}

/// The line over the list: what it comes to, or how far a run is.
fn head(ui: &Ui, words: &str, share: Option<f32>, room: [f32; 2]) -> [f32; 2] {
    let [x, y] = ui.cursor_screen_pos();
    let wide = room[0] - 2.0 * space::EDGE;
    text(ui, &crate::theme::paint(), x + space::EDGE, y, size::BAND, wide, t::DIM, words);
    if share.is_some() {
        ui.set_cursor_screen_pos([x, y + size::BAND - 3.0]);
        feedback::progress(ui, room[0], share);
    }
    end_at(ui, [x, y + size::BAND]);
    [room[0], (room[1] - size::BAND).max(1.0)]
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
        let tags = plural(lines.len(), "tag", "tags");
        let words = if whole {
            format!("{tags} will write {} into {}", plural(files, "file", "files"), out.display())
        } else {
            format!("Reading what {tags} will write")
        };
        let room = head(ui, &words, None, cx.room);
        let trail = (Icon::Remove, "Let it go", "Takes it out of what is picked");
        let hit = draw(ui, room, cx.focused, &out, &lines, trail, false, &mut self.open);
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
            let hint = "The files of a run list here, and why a tag has none";
            let pressed = feedback::empty(
                ui,
                "extract-no-run",
                Icon::Download,
                "Nothing was written yet",
                hint,
                Some(act),
                cx.room,
            );
            return pressed.then_some(does);
        }
        let out = extract.job.as_ref().map_or_else(|| cx.app.extract_out(), |job| job.out.clone());
        let lines: Vec<Line<'_>> = rows.iter().map(line_of).collect();
        let (words, share) = match cx.app.extract_progress() {
            Some((done, of, at)) => {
                (format!("Writing {at}, {} of {of}", (done + 1).min(of)), Some(done as f32 / of.max(1) as f32))
            }
            None => (came_to(rows), None),
        };
        let room = head(ui, &words, share, cx.room);
        let trail = (Icon::FolderOpen, host_shell::words::show_in_manager(), "Shows the first file it wrote");
        let path = match draw(ui, room, cx.focused, &out, &lines, trail, true, &mut self.open)? {
            Hit::Trail(n) => rows[n].files.first()?.clone(),
            Hit::File(path) => path,
        };
        super::reveal(cx.app, path);
        None
    }
}

fn line_of(row: &Written) -> Line<'_> {
    let note = match &row.error {
        Some(_) => "Not written".to_owned(),
        None => plural(row.files.len(), "file", "files"),
    };
    Line { id: &row.id, kind: row.kind, note, files: &row.files, notes: &row.notes, error: row.error.as_deref() }
}

/// What a run that ended came to.
fn came_to(rows: &[Written]) -> String {
    let files: usize = rows.iter().map(|r| r.files.len()).sum();
    let failed = rows.iter().filter(|r| r.error.is_some()).count();
    let mut words = format!("{} wrote {}", plural(rows.len() - failed, "tag", "tags"), plural(files, "file", "files"));
    if failed > 0 {
        words.push_str(&format!(", {failed} could not be written"));
    }
    words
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
    open: &mut HashSet<String>,
) -> Option<Hit> {
    let mut asked = None;
    scroll(ui, "##extract-files", room, || {
        let sight = Sight::of(ui);
        for (n, l) in lines.iter().enumerate() {
            let parts = !l.files.is_empty() || !l.notes.is_empty() || l.error.is_some();
            let mut is = parts && open.contains(l.id);
            if sight.has(ui, size::ROW) {
                let id = format!("extract-line-{n}");
                let look = if l.error.is_some() { Icon::Error } else { icon(l.kind) };
                let mut row =
                    Row::new(&id, l.id).tree(0, parts.then_some(is)).icon(look).note(&l.note).selected(false, focused);
                row = row.does(if parts { "Shows its files, and what is left out" } else { "Has no files" });
                if !made || !l.files.is_empty() {
                    row = row.trail(trail.0, trail.1, trail.2);
                }
                let hit = row.show(ui);
                if hit.trail {
                    asked = Some(Hit::Trail(n));
                } else if parts && (hit.clicked || hit.fold.is_some()) {
                    is = hit.fold.unwrap_or(!is);
                    if is {
                        open.insert(l.id.to_owned());
                    } else {
                        open.remove(l.id);
                    }
                }
            }
            if !is {
                continue;
            }
            for (m, file) in l.files.iter().enumerate() {
                if !sight.has(ui, size::ROW) {
                    continue;
                }
                let does = if made { "Shows it in the Finder" } else { "Will be written" };
                let id = format!("extract-file-{n}-{m}");
                let hit = Row::new(&id, &under(out, file)).tree(1, None).selected(false, focused).does(does).show(ui);
                if made && hit.clicked {
                    asked = Some(Hit::File(file.clone()));
                }
            }
            let said = l.error.map(|e| (Level::Error, e));
            let notes = l.notes.iter().map(|n| (Level::Info, n.as_str()));
            for (m, (level, words)) in said.into_iter().chain(notes).enumerate() {
                if sight.has(ui, size::ROW) {
                    let look = if level == Level::Error { Icon::Error } else { Icon::Info };
                    let does = if level == Level::Error { "Why it has no files" } else { "What its files leave out" };
                    Row::new(&format!("extract-note-{n}-{m}"), words)
                        .tree(1, None)
                        .icon(look)
                        .selected(false, focused)
                        .does(does)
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
    fn a_run_says_what_it_came_to_and_files_stand_under_their_folder() {
        let row = |files: &[&str], error: Option<&str>| Written {
            id: "snd!:a".into(),
            kind: Kind::Sound,
            files: files.iter().map(PathBuf::from).collect(),
            notes: Vec::new(),
            error: error.map(str::to_owned),
        };
        let rows = [row(&["/out/a.wav", "/out/a.json"], None), row(&[], Some("no samples"))];
        assert_eq!(came_to(&rows), "1 tag wrote 2 files, 1 could not be written");
        assert_eq!(came_to(&rows[..1]), "1 tag wrote 2 files");
        assert_eq!((line_of(&rows[0]).note.as_str(), line_of(&rows[1]).note.as_str()), ("2 files", "Not written"));
        assert_eq!(under(Path::new("/out"), Path::new("/out/a/b.wav")), "a/b.wav");
        assert_eq!(under(Path::new("/out"), Path::new("/else/b.wav")), "/else/b.wav");
    }
}
