//! Where the disc is: the first of the first steps while there is none, how
//! far its levels are read once it is answered, and the same again for a
//! disc whose tags were never read.

use std::path::{Path, PathBuf};

use cmd_import::Kind;
use dear_imgui_rs::{Key, Ui};

use super::levels::Levels;
use super::parts::{BORDER, OPEN_STEPS, actions, lines, write};
use crate::app::content_sources::{opens, source_id};
use crate::app::frame::plural;
use crate::app::level_catalog::ContentSummary;
use crate::app::workspace::disc_summary;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::file_dialog::FileDialog;
use crate::ui::file_dialog::NO_WINDOW;
use crate::ui::guide::STEPS;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{self, Area, Column, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::start::{self, Stage};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::line;
use crate::ui::kit::words;
use crate::ui::screens::games;
use crate::ui::shell::Cx;

/// The width of the field and the actions beside it.
const FORM_MAX: f32 = size::FORM_W + 2.0 * size::LABEL_W;
/// The space for the marker inset, a marker, and a word gap.
const STEP_INSET: Pad = Pad { left: 2.0 * size::ROW + space::WORD, top: 0.0, right: size::ROW, bottom: 0.0 };
const STEP_PAD: f32 = size::ROW * 0.5;
const PART: f32 = space::WORD + space::GROUP;
const SOURCE_GAME_MAX: f32 = size::LIST_SIDE_MIN - STEP_PAD;
const SOURCE_PATH_MAX: f32 = size::LEFT.1[0];

#[derive(Default)]
pub(super) struct Disc {
    /// It was asked for, not needed.
    asked: bool,
    /// The field takes the usual path on the next frame.
    fill: bool,
    /// The path in the field.
    path: String,
    /// Keep the field in place while the user is still typing a path.
    typing: bool,
    /// What is at a path: its maps and its bytes, or why it cannot be read.
    look: Option<(String, Result<(Vec<String>, u64), String>)>,
    /// Why the reading did not start.
    note: Option<String>,
    reading: Option<Reading>,
}

/// The disc that is being read.
struct Reading {
    path: PathBuf,
    /// Nothing could be opened before it: a level opens at its end.
    first: bool,
}

/// The name of the file or the folder at `path`.
fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

impl Disc {
    /// Ask for the disc on the page's next frame.
    pub(super) fn ask(&mut self) {
        (self.asked, self.fill, self.note) = (true, self.path.is_empty(), None);
    }

    /// Whether the page asks for the disc: there is none, it was asked for,
    /// or it is being read. With a session held the page leads with that,
    /// and says itself when its disc is gone.
    pub(super) fn shows(&self, app: &App, found: &ContentSummary) -> bool {
        let none = found.nothing_opens() && !app.session.is_open() && app.continue_check().is_none();
        self.asked || self.reading.is_some() || none || crate::api::tour_state::home_reading()
    }

    /// Whether this is the first disc there ever was: nothing else on the
    /// page can be done without it.
    pub(super) fn first(&self, found: &ContentSummary) -> bool {
        self.reading.as_ref().map_or(found.nothing_opens(), |r| r.first)
    }

    /// What is at the path in the field, read once.
    fn looked(&mut self) -> Option<&Result<(Vec<String>, u64), String>> {
        let path = self.path.trim();
        if path.is_empty() {
            return None;
        }
        if self.look.as_ref().is_none_or(|(p, _)| p != path) {
            self.note = None;
            self.look = Some((path.to_owned(), disc_summary(Path::new(path))));
        }
        self.look.as_ref().map(|(_, look)| look)
    }

    /// Read the levels of the disc in the field, and open it.
    fn begin(&mut self, cx: &mut Cx<'_, '_>, first: bool) {
        if !self.looked().is_some_and(Result::is_ok) {
            return;
        }
        let path = PathBuf::from(self.path.trim());
        if cx.app.source().map(editor_core::MapSource::path) != Some(path.as_path()) {
            cx.actions.push(Action::OpenSource(path.clone()));
        }
        match cx.app.workspace_extract(Some(path.clone()), None, false, None) {
            Ok(_) => self.reading = Some(Reading { path, first }),
            // It is open all the same. The page stays to say why.
            Err(why) => (self.asked, self.note) = (true, Some(why.to_string())),
        }
    }

    /// Ask with the system's own dialog. One that was picked is the answer,
    /// as one dropped on the window is.
    pub(super) fn choose(&mut self, cx: &mut Cx<'_, '_>, folder: bool, first: bool) {
        if !cx.studio.dialogs {
            return;
        }
        let picked = if folder {
            FileDialog::new().set_title("Choose a folder of maps").pick_folder()
        } else {
            FileDialog::new().set_title("Choose the Halo 2 disc").add_filter("Disc image or map", &["iso", "xiso", "map"]).pick_file()
        };
        if let Some(path) = picked {
            self.path = path.display().to_string();
            self.begin(cx, first);
        }
    }

    /// The question, or how far its answer is read. On a first run it is
    /// the first of the four steps, with the others under it. Whether
    /// Getting started was asked for.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, col: &mut Column<'_>, read: &Levels, found: &ContentSummary) -> bool {
        let ui = cx.ui;
        cx.app.frame.disc_asked = true;
        let first = self.first(found);
        if let Some(path) = cx.app.frame.disc_dropped.take() {
            self.path = path.display().to_string();
            self.begin(cx, first);
        }
        let running = cx.app.workspace.extraction();
        if let Some(done) = self.reading.take_if(|_| running.is_none()) {
            if cx.app.workspace.extraction_cancelled() {
                self.asked = true;
                return false;
            }
            self.asked = false;
            let idle = cx.app.loaded_map().is_none() && cx.app.front_doc().is_none();
            if let Some(level) = read.first().first().filter(|_| done.first && idle) {
                level.go(cx);
            }
            return false;
        }

        let steps = if first {
            col.put(|w| start::section_link(ui, "Getting started", &Button::new(OPEN_STEPS.0, OPEN_STEPS.1, OPEN_STEPS.2), w))
        } else {
            let back = Button::new("workspace-home-back", "Back", "Leaves the disc for now. What is being read goes on");
            if col.put(|w| start::section_link(ui, "Your Halo 2 disc", &back, w)) {
                (self.asked, self.reading, self.note) = (false, None, None);
            }
            false
        };
        match running {
            Some(so_far) => self.reads(cx, col, read, so_far),
            None => {
                if let Some((path, why)) = crate::api::tour_state::home_disc_refusal() {
                    let before = std::mem::replace(self, Self {
                        path: path.into(),
                        look: Some((path.into(), Err(why.into()))),
                        ..Self::default()
                    });
                    self.question(cx, col, first);
                    *self = before;
                } else {
                    self.question(cx, col, first);
                }
            }
        }
        divider(col, size::ICON);
        if first {
            for (n, item) in STEPS.iter().enumerate().skip(1) {
                step(ui, col, n, item.name, item.about);
                divider(col, STEP_PAD);
            }
        }
        steps
    }

    /// How far it is, in the place of the question.
    fn reads(&mut self, cx: &mut Cx<'_, '_>, col: &mut Column<'_>, read: &Levels, (done, of, last): (usize, usize, Option<String>)) {
        let ui = cx.ui;
        let file = self.reading.as_ref().map(|reading| reading.path.as_path())
            .or_else(|| cx.app.workspace.extraction_disc())
            .map_or_else(|| "your disc".to_owned(), file_name);
        let mut about = if of > 0 { format!("{done} of {}.", plural(of, "level", "levels")) } else { "Looking at what is on it.".to_owned() };
        if let Some(last) = last {
            about.push_str(&format!(" Now: {last}"));
        }
        step(ui, col, 0, &format!("Reading {file}"), "");
        let share = (of > 0).then(|| (done as f32 / of as f32).min(1.0));
        let first = read.first();
        let words = match first.first() {
            Some(level) => format!("{} is ready to open. The rest go on in the background.", level.title),
            None => "It is read once. You can go on with something else while it is.".to_owned(),
        };
        let open = first.first().map(|level| format!("Open {}", level.title));
        let mut buttons = Vec::new();
        if let Some(open) = &open {
            buttons.push(Button::new("start-first", open, "Opens the level now, while the rest is read").tone(Tone::Primary));
        }
        let cancel = crate::app::activity::CANCEL_DISC;
        let stop = buttons.len();
        buttons.push(Button::new("start-disc-cancel", "Stop", cancel).off(cx.app.workspace.extraction_cancel_off()));
        buttons.push(Button::new("start-later", "Later", "Goes on to Home. The reading goes on, under Running now"));
        let hit = under_step(ui, col, |inner| {
            inner.space(space::WORD);
            progress(ui, inner, &about, share);
            inner.space(space::WORD);
            lines(ui, inner, t::LABEL, &words);
            inner.space(PART);
            actions(ui, inner, &buttons)
        });
        match hit {
            Some(0) if open.is_some() => {
                if let Some(level) = first.first() {
                    level.go(cx);
                }
            }
            Some(n) if n == stop => cx.app.cancel_workspace_extract(),
            Some(_) => (self.asked, self.reading, self.note) = (false, None, None),
            None => {}
        }
    }

    fn question(&mut self, cx: &mut Cx<'_, '_>, col: &mut Column<'_>, first: bool) {
        let ui = cx.ui;
        if std::mem::take(&mut self.fill) {
            let open = cx.app.source().map(|s| s.path().to_owned());
            self.path = editor_core::default_disc(open).map(|p| p.display().to_string()).unwrap_or_default();
        }
        let about = "A disc image (.iso), or a folder with the game's maps in it. ick reads it where it is and never changes it.";
        if !self.typing && let Some(Err(why)) = self.looked() {
            let about = format!("{why}. ick needs the disc of Halo 2 for Xbox, or its folder of .map files.");
            let words = format!("{} is not a Halo disc", file_name(Path::new(self.path.trim())));
            col.inset(Pad { bottom: 0.0, ..Pad::all(PART) }, |issue| {
                issue.put(|w| start::outcome(ui, Level::Error.icon(), &words, &about.replace("..", "."), w));
                issue.space(space::WORD);
                self.field(cx, issue, first);
            });
            return;
        }
        step(ui, col, 0, "Add your Halo 2 disc", about);
        under_step(ui, col, |inner| {
            self.field(cx, inner, first);
            if let Some(why) = &self.note {
                inner.space(space::WORD);
                inner.put(|w| words::paragraph(ui, &format!("Its levels are not being read: {why}"), t::ERROR, w));
            }
            inner.space(PART);
            self.table(cx, inner, first);
        });
    }

    /// The path and its actions share a line where there is room.
    fn field(&mut self, cx: &mut Cx<'_, '_>, col: &mut Column<'_>, first: bool) {
        let ui = cx.ui;
        let ready = self.looked().map(Result::is_ok).filter(|ok| *ok || !self.typing);
        let no_dialogs = (!cx.studio.dialogs).then_some(NO_WINDOW);
        let words = if ready == Some(false) { "Choose another\u{2026}" } else { "Choose\u{2026}" };
        let read = Button::new("start-disc-use", "Use it", "Opens it and reads its levels").tone(Tone::Primary).key(Bound::Own("Return"));
        let file = Button::new("start-disc-file", words, "Choose a disc image, a map file or a folder of maps").off(no_dialogs);
        let all = if ready == Some(true) { vec![read, file] } else { vec![file.tone(Tone::Primary)] };
        let invalid = ready == Some(false);
        let tall = size::field();
        let mut sizes: Vec<_> = std::iter::once([col.width(), tall]).chain(all.iter().map(|b| [b.natural(ui), tall])).collect();
        if !invalid {
            let cells: Vec<_> = std::iter::once(Len::at_least(size::FORM_INLINE_MIN)).chain(sizes[1..].iter().map(|s| Len::Is(s[0]))).collect();
            sizes[0][0] = layout::solve(&cells, col.width(), space::WORD)[0].1;
        }

        let mut use_path = false;
        const PICK: &str = "home-choose-source";
        col.put(|w| {
            layout::flow(ui, w, [space::WORD, PART], &sizes, |n, cell| {
                if n == 0 {
                    use_path = self.path_input(ui, cell, invalid);
                } else if all[n - 1].beside_field().width(cell.width()).show(ui) {
                    if n == 1 && ready == Some(true) {
                        use_path = true;
                    } else {
                        menu::open_below(ui, PICK, false);
                    }
                }
            });
        });
        if let Some(_menu) = menu::popup(ui, PICK) {
            if MenuRow::new("start-disc-image", "Disc image or map…").icon(Icon::Disc).does("Picks a Halo 2 disc image or map file").show(ui) {
                self.choose(cx, false, first);
            }
            if MenuRow::new("start-disc-folder", "Folder…").icon(Icon::Folder).does("Picks a folder with the game's maps in it").show(ui) {
                self.choose(cx, true, first);
            }
        }
        self.says(cx, col);
        if use_path {
            self.begin(cx, first);
        }
    }

    fn path_input(&mut self, ui: &Ui, area: Area, invalid: bool) -> bool {
        let tip = Tip::new("Halo 2 disc", "A disc image, a map file or a folder of map files");
        TextField::new("start-disc", tip, "Drop it here, or type where it is", area.width()).show(ui, &mut self.path);
        self.typing = ui.is_item_active();
        let entered = ui.is_item_deactivated() && ui.is_key_pressed(Key::Enter);
        if invalid {
            let (top, foot) = area.corners();
            line(&theme::paint(), top, foot, t::ERROR);
        }
        entered
    }

    /// What is at the path.
    fn says(&mut self, cx: &mut Cx<'_, '_>, col: &mut Column<'_>) {
        let path = PathBuf::from(self.path.trim());
        let Some(Ok((maps, bytes))) = self.looked() else { return };
        col.space(space::WORD);
        let size = *bytes as f64 / 1_073_741_824.0;
        let mut words = format!("{}, {size:.1} GB to read.", plural(maps.len(), "level", "levels"));
        if let Some(pack) = pack_beside(&path) {
            words.push_str(&format!(" {} is beside it, and is read too.", file_name(&pack)));
        }
        lines(cx.ui, col, t::DIM, &words);
    }

    /// The games in the disc folder.
    fn table(&mut self, cx: &mut Cx<'_, '_>, col: &mut Column<'_>, first: bool) {
        let ui = cx.ui;
        let rows = sources(cx.app);
        if rows.is_empty() {
            let words = match cx.app.content_folder() {
                _ if cx.app.content_scanning() => "Looking for games\u{2026}".to_owned(),
                Some(folder) => format!("Or put it in {}, where ick looks for games.", folder.display()),
                None => "Or say where your discs are, and ick looks there each time.".to_owned(),
            };
            col.put(|w| words::paragraph(ui, &words, t::DIM, w));
            col.space(space::ICON);
            let off = (!cx.studio.dialogs).then_some(NO_WINDOW);
            let choose = Button::new("start-content-folder", "Look in another folder\u{2026}", "Picks a folder to look for games in").tone(Tone::Link).off(off);
            if col.put(|w| choose.width(choose.natural(ui).min(w)).show(ui)) {
                games::look_in(cx.app);
            }
            return;
        }
        let Some(row) = found(ui, col, &rows) else { return };
        if row.kind == Kind::Halo2Xbox {
            self.path = row.path.display().to_string();
            self.begin(cx, first);
        } else {
            cx.app.games_show(&row.id);
        }
    }
}

fn divider(col: &mut Column<'_>, gap: f32) {
    col.space(gap);
    col.band(BORDER, |rule| rule.paint(t::ROW_LINE));
}

/// The open step has the title face. The later steps use two body lines
/// between their rules when the descriptions fit on one line.
fn step(ui: &Ui, col: &mut Column<'_>, n: usize, title: &str, about: &str) {
    let open = n == 0;
    let (stage, top, tall, colour) = if open {
        (Stage::Next, size::ICON, size::ROW, t::TEXT)
    } else {
        (Stage::Later, STEP_PAD, size::ICON, t::LABEL)
    };
    col.band(top + tall, |head| {
        let marker = head.pad(Pad { top: top - STEP_PAD, ..Pad::default() });
        marker.draw(ui, |area| start::step_open(ui, n, stage, "", "", area.width()));
        let title_area = head.pad(Pad { top, ..STEP_INSET });
        let _font = if open { Some(words::push_title_at(ui, size::ICON)) } else { words::push_bold(ui) };
        write(ui, title_area, colour, title);
    });
    if !about.is_empty() {
        col.inset(STEP_INSET, |body| {
            if open {
                body.space(PART);
            }
            lines(ui, body, if open { t::LABEL } else { t::DIM }, about);
            if open {
                body.space(space::WORD);
            }
        });
    }
}

/// The form follows the words of the step and stops at the drawing's width.
fn under_step<T>(ui: &Ui, col: &mut Column<'_>, draw: impl FnOnce(&mut Column<'_>) -> T) -> T {
    col.inset(STEP_INSET, |words| words.put(|w| layout::column_wide(ui, w.min(FORM_MAX), draw)))
}

fn progress(ui: &Ui, col: &mut Column<'_>, about: &str, share: Option<f32>) {
    let percent = share.map_or_else(String::new, |share| format!("{:.0}%", share * 100.0));
    col.band(size::ICON, |row| {
        let mut row = Dock::new(ui, row);
        let amount = row.gap(space::WORD).cut(Edge::Right, Len::Is(ui.calc_text_size(&percent)[0].ceil()));
        write(ui, row.rest(), t::DIM, about);
        write(ui, amount, t::DIM, &percent);
    });
    col.space(space::WORD);
    col.put(|w| feedback::progress(ui, w, share));
}

/// The source table has a 24-point heading and 32-point rows.
fn found<'a>(ui: &Ui, col: &mut Column<'_>, rows: &'a [Source]) -> Option<&'a Source> {
    let tall = size::PANE_TITLE + size::DIALOG_TITLE * rows.len() as f32 + 2.0 * BORDER;
    col.band(tall, |table| {
        let (top, foot) = table.paint(t::PANE).corners();
        line(&theme::paint(), top, foot, t::LINE);
        let mut table = Dock::new(ui, table.pad(Pad::all(BORDER)));
        table.top(size::PANE_TITLE, |head| {
            write(ui, head.pad(Pad::sides(PART, 0.0)), t::LABEL, host_shell::words::fixed("Found on this Mac"));
            head.stick(Stick::Bottom, [head.width(), BORDER]).paint(t::LINE);
        });
        let mut hit = None;
        for (n, source) in rows.iter().enumerate() {
            table.top(size::DIALOG_TITLE, |row| {
                if source_row(ui, row, n, source) {
                    hit = Some(source);
                }
                if n + 1 < rows.len() {
                    row.stick(Stick::Bottom, [row.width(), BORDER]).paint(t::ROW_LINE);
                }
            });
        }
        hit
    })
    .flatten()
}

/// Keep the action and level count visible as the game and path shrink.
fn source_row(ui: &Ui, row: Area, n: usize, source: &Source) -> bool {
    let id = format!("start-source-{n}");
    let about = format!("{}. {} · {} · {}", source.does, source.game, source.place, source.has);
    let link = Button::new(&id, source.act, &about).tone(Tone::Link).off(source.off);
    let mut dock = Dock::new(ui, row.pad(Pad::sides(PART, 0.0)));
    dock.gap(space::WORD);
    let act = dock.cut(Edge::Right, Len::Is(link.natural(ui)));
    let icon = dock.cut(Edge::Left, Len::Is(size::ICON)).stick(Stick::Left, [size::ICON; 2]);

    let count = ui.calc_text_size(&source.has)[0].ceil();
    let max = SOURCE_GAME_MAX + SOURCE_PATH_MAX + count + 2.0 * space::WORD;
    let mut details = Dock::new(ui, dock.rest().stick(Stick::TopLeft, [max, row.height()]));
    let amount = details.gap(space::WORD).cut(Edge::Right, Len::Is(count));
    let names = details.rest();
    let shares = [Len::Rest { weight: 3.0, least: 0.0 }, Len::Rest { weight: 2.0, least: 0.0 }];
    let game = layout::solve(&shares, names.width(), space::WORD)[0].1.min(SOURCE_GAME_MAX);
    let cells = names.columns(&[Len::Is(game), Len::REST], space::WORD);
    icon.draw(ui, |area| icon::draw(ui, source.icon, area.corners().0));
    write(ui, cells[0], t::TEXT, &source.game);
    write(ui, cells[1], t::DIM, &source.place);
    write(ui, amount, t::DIM, &source.has);
    act.stick(Stick::Right, [act.width(), size::button()]).draw(ui, |area| link.width(area.width()).show(ui)).unwrap_or(false)
}

/// A game in the disc folder, and the one thing to do about it.
struct Source {
    id: String,
    kind: Kind,
    path: PathBuf,
    icon: Icon,
    game: String,
    place: String,
    has: String,
    act: &'static str,
    does: &'static str,
    off: Option<&'static str>,
}

fn sources(app: &App) -> Vec<Source> {
    let Some(found) = app.content() else { return Vec::new() };
    let row = |s: &cmd_import::Source| {
        let own = s.kind == Kind::Halo2Xbox;
        let there = app.content_state(s) == "installed";
        let (act, does) = match (own, there) {
            (true, _) => ("Use this", "Opens it and reads its levels"),
            (false, true) => ("In Games", "Opens Games at it"),
            (false, false) => ("Later, in Games", "Opens Games at it, where its levels are converted"),
        };
        Source {
            id: source_id(s),
            kind: s.kind,
            path: s.path.clone(),
            icon: if own || there { Icon::Done } else { Icon::Disc },
            game: app.source_display_name(s),
            place: place(&found.folder, &s.path),
            has: plural(s.maps.len(), "level", "levels"),
            act,
            does,
            off: opens(s.kind).err(),
        }
    };
    let mut rows: Vec<Source> = found.scan.sources.iter().map(row).collect();
    // The one that is asked for comes first.
    rows.sort_by_key(|r| r.kind != Kind::Halo2Xbox);
    rows
}

/// Where a source is, from the disc folder on: "disc / halo2.iso".
fn place(folder: &Path, path: &Path) -> String {
    let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Ok(inside) = path.strip_prefix(folder) else { return path.display().to_string() };
    let parts = std::iter::once(name).chain(inside.components().map(|c| c.as_os_str().to_string_lossy().into_owned()));
    parts.filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" / ")
}

/// A Map Pack image beside the disc, if one is there.
fn pack_beside(disc: &Path) -> Option<PathBuf> {
    let files = std::fs::read_dir(disc.parent()?).ok()?;
    files.flatten().map(|e| e.path()).find(|p| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_lowercase();
        p != disc && name.contains("mappack") && name.ends_with(".iso")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_is_placed_from_the_disc_folder_on() {
        let folder = Path::new("/games/disc");
        assert_eq!(place(folder, Path::new("/games/disc/halo2.iso")), "disc / halo2.iso");
        assert_eq!(place(folder, Path::new("/games/disc/ce/maps")), "disc / ce / maps");
        assert_eq!(place(folder, folder), "disc");
        assert_eq!(place(folder, Path::new("/elsewhere/halo2.iso")), "/elsewhere/halo2.iso");
    }

    #[test]
    fn a_map_pack_beside_the_disc_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let disc = dir.path().join("halo2.iso");
        std::fs::write(&disc, b"").unwrap();
        assert_eq!(pack_beside(&disc), None);
        let pack = dir.path().join("Halo2_MapPack.iso");
        std::fs::write(&pack, b"").unwrap();
        assert_eq!(pack_beside(&disc), Some(pack));
    }
}
