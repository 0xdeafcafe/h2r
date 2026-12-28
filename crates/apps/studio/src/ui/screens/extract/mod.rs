//! Tag > Extract (docs/apps/studio/extract.md): the tags of the map in
//! front written out as files other tools read. They are picked in the
//! pane at the left ([`list`]), the document says what each will write and
//! what it wrote ([`files`]), and Properties has the folder and the
//! options of the kinds that are picked ([`options`]).
//!
//! The picks, the options and the run are the app's (`app::extract`), so a
//! run goes on whatever page is in front.

mod files;
mod list;
mod options;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use dear_imgui_rs::Key;

use super::model::free;
use crate::app::extract::Kind;
use crate::app::frame::Drawer;
use crate::app::panel_state::Fix;
use crate::app::shell::{LinkPage, Page};
use crate::app::{Action, App};
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, tabs};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const TAGS: &str = "tags";
const OPTIONS: &str = "options";

const VIEWS: [(&str, &str); 2] = [
    ("Picked", "What each tag that is picked will write (1)"),
    ("Written", "What the last run wrote, and what it could not (2)"),
];

const RUN: &str = "Writes the picked tags into the folder";
const ALL: &str = "Picks every tag the list shows, with those picked before";
const NONE: &str = "Clears every pick, including tags hidden by the filters";
const CHOOSE: &str = "Chooses where to save the extracted files";
const REVEAL: &str = "Opens the destination folder and creates it if needed";
const NO_DIALOGS: &str = "File pickers open in the window only";

/// A key of the screen and what it does. Its tools and its tooltips name
/// the same ones.
const KEYS: [(Key, Does); 9] = [
    (Key::Key1, Does::View(View::Picked)),
    (Key::Key2, Does::View(View::Written)),
    (Key::F, Does::Find),
    (Key::K, Does::Kind),
    (Key::A, Does::All),
    (Key::X, Does::Nothing),
    (Key::E, Does::Extract),
    (Key::O, Does::Choose),
    (Key::R, Does::Reveal),
];

/// What the document lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum View {
    #[default]
    Picked,
    Written,
}

/// Something the screen does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    View(View),
    Find,
    /// The list shows the next kind alone, and after the last all of them.
    Kind,
    /// Pick all that is shown.
    All,
    /// Pick nothing.
    Nothing,
    Extract,
    Cancel,
    Choose,
    Reveal,
    RevealDestination,
}

/// Why nothing can be written now.
fn off(app: &App) -> Option<&'static str> {
    if app.extract.job.is_some() {
        Some("An extraction is running")
    } else if app.extract.picked.is_empty() {
        Some("Pick tags at the left first")
    } else {
        None
    }
}

fn folder_name(path: &Path) -> String {
    std::env::home_dir()
        .and_then(|home| path.strip_prefix(home).ok())
        .map_or_else(|| path.display().to_string(), |tail| Path::new("~").join(tail).display().to_string())
}

fn reveal(app: &mut App, path: PathBuf) {
    app.dispatch(Action::RevealPath(path.display().to_string()));
}

#[derive(Default)]
pub(in crate::ui) struct Extract {
    list: list::List,
    files: files::Files,
    options: options::Options,
    view: View,
    /// The search is to have the keyboard.
    find: bool,
}

impl Extract {
    fn keys(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let io = ui.io();
        if !cx.focused || !free(ui) || io.key_ctrl() || io.key_super() || io.key_alt() {
            return;
        }
        for (key, does) in KEYS {
            if ui.is_key_pressed_with_repeat(key, false) {
                self.run(cx, does);
            }
        }
    }

    fn run(&mut self, cx: &mut Cx<'_, '_>, does: Does) {
        let app = &mut *cx.app;
        match does {
            Does::View(view) => self.view = view,
            Does::Find => {
                self.find = true;
                cx.show_pane(TAGS);
            }
            Does::Kind => {
                app.extract.kinds = match app.extract.kinds.as_slice() {
                    [k] => Kind::ALL.iter().position(|x| x == k).and_then(|n| Kind::ALL.get(n + 1).copied()),
                    _ => Some(Kind::ALL[0]),
                }
                .into_iter()
                .collect();
            }
            Does::All => self.list.pick_shown(app),
            Does::Nothing => app.extract.picked.clear(),
            Does::Extract => match off(app) {
                Some(why) => app.info(why),
                None => {
                    let picked = app.extract.picked.clone();
                    let (out, options) = (app.extract_out(), app.extract.options.clone());
                    match app.extract_start(&picked, out, options) {
                        Ok(_) => self.view = View::Written,
                        Err(why) => app.extract.note = Some(why),
                    }
                }
            },
            Does::Cancel => app.cancel_extract(),
            Does::Choose if !cx.studio.dialogs => app.info(NO_DIALOGS),
            Does::Choose => {
                let ask = crate::ui::file_dialog::FileDialog::new().set_title("Choose the folder for the files");
                if let Some(dir) = ask.pick_folder() {
                    app.extract.out = dir.display().to_string();
                }
            }
            Does::Reveal | Does::RevealDestination => {
                if does == Does::Reveal && self.view == View::Written
                    && let Some(root) = app.extract_result_root().map(PathBuf::from)
                {
                    if root.is_dir() {
                        reveal(app, root);
                    } else {
                        app.info("The folder from this run is no longer available");
                    }
                    return;
                }
                let out = app.extract_out();
                match std::fs::create_dir_all(&out) {
                    Ok(()) => reveal(app, out),
                    Err(why) => app.error(format!("{}: {why}", out.display())),
                }
            }
        }
    }
}

impl Screen for Extract {
    fn id(&self) -> &'static str {
        "extract"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Extract)
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![
            // Leave room for a tick and a type icon beside each name.
            Pane::new(TAGS, "Tags", Icon::Crate, Place::Left).size_when_front(size::EXTRACT_TAGS),
            Pane::new(OPTIONS, "Properties", Icon::Settings, Place::Right),
        ]
    }

    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
        (id == TAGS).then_some(())?;
        Some(format!("Tags in {}", app.name_of_map(app.shown_map_name()?)))
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some(TAGS),
            Place::Right => Some(OPTIONS),
            _ => None,
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.list.read(cx.app);
        self.keys(cx);
        if id == TAGS {
            let find = std::mem::take(&mut self.find);
            self.list.draw(cx, find, self.view);
        } else if let Some(does) = self.options.draw(cx, &self.list) {
            self.run(cx, does);
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.list.read(cx.app);
        if let Some(tags) = cx.app.extract.show_written.take() {
            cx.app.extract.picked = tags.into_iter().filter(|tag| self.list.get(*tag).is_some()).collect();
            self.view = View::Written;
        }
        let ui = cx.ui;
        let mut asked = None;
        let extract = &cx.app.extract;
        let rows = extract.job.as_ref().map_or(&extract.last, |job| &job.results);
        let files: usize = rows.iter().map(|row| row.files.len()).sum();
        let picked = format!("Picked {}", extract.picked.len());
        let written = format!("Written {files}");
        let views = [(picked.as_str(), VIEWS[0].1), (written.as_str(), VIEWS[1].1)];
        let run = Button::new("extract-run", "Extract", RUN)
            .tone(Tone::Primary)
            .icon(Icon::Download)
            .key(Bound::Own("E"))
            .off(off(cx.app));
        let all = Button::new("extract-all", "Pick all shown", ALL).key(Bound::Own("A")).off(self.list.shown().is_empty().then_some("No tag is shown"));
        let none = Button::new("extract-none", "Clear picks", NONE).key(Bound::Own("X")).off(extract.picked.is_empty().then_some("Nothing is picked"));
        let finished = self.view == View::Written && extract.job.is_none() && !rows.is_empty();
        let report = finished.then(|| {
            let (level, words) = files::result(rows);
            let width = size::ICON + space::icon() + ui.calc_text_size(&words)[0].ceil();
            (level, words, width)
        }).filter(|(_, _, width)| {
            let left = tabs::switch_width(ui, &views) + run.natural(ui) + all.natural(ui) + none.natural(ui);
            left + 2.0 * bar::GAP + bar::NEXT + 2.0 * space::icon() + space::WORD + *width <= cx.room[0]
        });
        self.files.result_in_tools = report.is_some();
        let right = report.as_ref().map_or(0.0, |r| r.2);
        bar::tools(ui, "extract-more", cx.room[0], right, |end, _| {
            if end == bar::End::Right {
                if let Some((level, words, width)) = &report {
                    bar::centred(ui, size::row(), || feedback::message(ui, *level, words, *width));
                }
                return;
            }
            if let Some(n) = tabs::switch(ui, "extract-view", &views, self.view as usize) {
                asked = Some(Does::View([View::Picked, View::Written][n]));
            }
            bar::gap(ui);
            if bar::centred(ui, size::BUTTON, || run.show(ui)) {
                asked = Some(Does::Extract);
            }
            if cx.app.extract.job.is_some() {
                bar::next(ui);
                if Button::new("extract-cancel", "Cancel", crate::app::activity::CANCEL_EXTRACT).show(ui) {
                    asked = Some(Does::Cancel);
                }
            }
            bar::gap(ui);
            if bar::centred(ui, size::BUTTON, || all.show(ui)) {
                asked = Some(Does::All);
            }
            bar::next(ui);
            if bar::centred(ui, size::BUTTON, || none.show(ui)) {
                asked = Some(Does::Nothing);
            }
        });
        if let Some(does) = asked {
            self.run(cx, does);
        }
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        interact::panel(ui, interact::Panel::Page);
        self.list.read(cx.app);
        self.keys(cx);
        if self.view == View::Written {
            if let Some(does) = self.files.written(cx) {
                self.run(cx, does);
            }
            return;
        }
        if self.list.all().is_empty() {
            let act = Some(("Choose a level", "Goes to Home, which lists the levels"));
            let (title, hint) = if cx.app.shown_map_name().is_some() {
                ("Nothing to extract", "This level has no tags that Extract can write. Choose another level.")
            } else {
                ("No level is open", "Open a level or browse one in the Library to list its sounds, models and pictures.")
            };
            if feedback::empty(ui, "extract-no-map", Icon::Package, title, hint, act, cx.room) {
                cx.studio.run_fix(ui, cx.app, Fix::ShowLevels, cx.actions);
            }
            return;
        }
        if cx.app.extract.picked.is_empty() {
            let act = Some(("Find tags", "Focuses the search in the Tags pane", Bound::Own("F")));
            let hint = "Tick tags on the left to preview their files, then choose Extract to save them.";
            if feedback::empty_keyed(ui, "extract-no-pick", Icon::Crate, "Choose tags to extract", hint, act, cx.room) {
                self.run(cx, Does::Find);
            }
            return;
        }
        self.files.planned(cx, &self.list);
    }

    fn status(&self, app: &App) -> Status {
        let mut cells = Vec::new();
        if let Some((done, of, _)) = app.extract_progress() {
            cells.push(Cell {
                id: "run",
                words: format!("Writing {} of {of}", (done + 1).min(of)),
                does: "The run that is under way. Press to see it in Output",
                acts: true,
            });
        }
        let n = app.extract.picked.len();
        if n > 0 {
            let picked = crate::app::frame::plural(n, "tag", "tags");
            cells.push(Cell { id: "picked", words: format!("{picked} picked"), does: "Preview the files before extracting", acts: self.view == View::Written });
        }
        if self.view == View::Written && app.extract.job.is_none() && !app.extract.last.is_empty() {
            let count = app.extract.last.iter().map(|row| row.files.len()).sum();
            let files = crate::app::frame::plural(count, "file", "files");
            cells.push(Cell { id: "written", words: format!("{files} written"), does: "Files from the last run", acts: false });
        }
        if let Some(map) = app.shown_map_name() {
            cells.push(Cell { id: "level", words: app.name_of_map(map), does: "The level whose tags are listed", acts: false });
        }
        let hint = if self.list.all().is_empty() {
            "Choose a level in Picked to see its tags."
        } else if n == 0 {
            "Shift-click picks a range. F finds tags and K cycles through kinds."
        } else if self.view == View::Written {
            "Space picks a tag. E writes the files. Click a file to show it in its folder."
        } else {
            "Space picks a tag. E writes the files. Choose formats in Properties."
        };
        Status { hint: hint.into(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "run" => {
                cx.app.frame.drawer = Some(Drawer::Jobs);
                cx.app.jobs.focus = Some("extract".into());
            }
            "picked" => self.view = View::Picked,
            _ => {}
        }
    }
}
