//! Where the disc is: the first of the first steps while there is none, how
//! far its levels are read once it is answered, and the same again for a
//! disc whose tags were never read.

use std::path::{Path, PathBuf};

use cmd_import::Kind;
use dear_imgui_rs::Key;

use super::levels::Levels;
use super::parts::{BORDER, LINE, OPEN_STEPS, Pen};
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
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::start::{self, INSET, Stage};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, line, mid, text, tight};
use crate::ui::kit::words;
use crate::ui::screens::games;
use crate::ui::shell::Cx;

/// The widest the question is.
const WIDE: f32 = 40.0 * LINE;
const STEP_WORDS: f32 = 2.0 * size::ROW + space::WORD;
const STEP_PAD: f32 = size::ROW / 2.0;
/// Between two parts of it.
const PART: f32 = INSET;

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
        self.asked || self.reading.is_some() || none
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
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen, read: &Levels, found: &ContentSummary) -> bool {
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
            pen.put(ui, |w| start::section_link(ui, "Getting started", &Button::new(OPEN_STEPS.0, OPEN_STEPS.1, OPEN_STEPS.2), w))
        } else {
            let back = Button::new("workspace-home-back", "Back", "Leaves the disc for now. What is being read goes on");
            if pen.put(ui, |w| start::section_link(ui, "Your Halo 2 disc", &back, w)) {
                (self.asked, self.reading, self.note) = (false, None, None);
            }
            false
        };
        match running {
            Some(so_far) => self.reads(cx, pen, read, so_far),
            None => self.question(cx, pen, first),
        }
        pen.gap(LINE + BORDER);
        pen.put(ui, |w| start::rule(ui, w));
        if first {
            for (n, step) in STEPS.iter().enumerate().skip(1) {
                Self::step(ui, pen, n, step.name, step.about);
                pen.gap(STEP_PAD + BORDER);
                pen.put(ui, |w| start::rule(ui, w));
            }
        }
        steps
    }

    /// Use the kit's numbered marker. The open step has the title face,
    /// while the later ones have two body lines and ten points of padding.
    fn step(ui: &dear_imgui_rs::Ui, pen: &mut Pen, n: usize, title: &str, about: &str) {
        let open = n == 0;
        let stage = if open { Stage::Next } else { Stage::Later };
        let y = pen.y + if open { LINE } else { STEP_PAD };
        ui.set_cursor_screen_pos([pen.x, y - STEP_PAD]);
        start::step_open(ui, n, stage, "", "", pen.w);
        let mut words = Pen { x: pen.x + STEP_WORDS, y, w: (pen.w - STEP_WORDS - size::ROW).max(1.0) };
        let dl = theme::paint();
        if open {
            let _title = words::push_title_at(ui, LINE);
            text(ui, &dl, words.x, y, size::ROW, words.w, t::TEXT, title);
            words.gap(size::ROW);
        } else {
            let _bold = words::push_bold(ui);
            text(ui, &dl, words.x, y, LINE, words.w, t::LABEL, title);
            words.gap(LINE);
        }
        if !about.is_empty() {
            if open {
                words.gap(PART);
            }
            words.lines(ui, if open { t::LABEL } else { t::DIM }, about);
            if open {
                words.gap(space::WORD);
            }
        }
        pen.y = words.y;
    }

    /// The room under a step's words.
    fn under(pen: &Pen) -> Pen {
        Pen { x: pen.x + STEP_WORDS, y: pen.y, w: (pen.w - STEP_WORDS - size::ROW).clamp(1.0, WIDE) }
    }

    /// How far it is, in the place of the question.
    fn reads(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen, read: &Levels, (done, of, last): (usize, usize, Option<String>)) {
        let ui = cx.ui;
        let file = self.reading.as_ref().map_or_else(|| "your disc".to_owned(), |r| file_name(&r.path));
        let mut about = if of > 0 { format!("{done} of {}.", plural(of, "level", "levels")) } else { "Looking at what is on it.".to_owned() };
        if let Some(last) = last {
            about.push_str(&format!(" Now: {last}"));
        }
        Self::step(ui, pen, 0, &format!("Reading {file}"), "");
        let mut inner = Self::under(pen);
        inner.gap(space::WORD);
        let share = (of > 0).then(|| (done as f32 / of as f32).min(1.0));
        let percent = share.map_or_else(String::new, |share| format!("{:.0}%", share * 100.0));
        let w = ui.calc_text_size(&percent)[0].ceil();
        let dl = theme::paint();
        text(ui, &dl, inner.x, inner.y, LINE, inner.w - w - space::WORD, t::DIM, &about);
        text(ui, &dl, inner.x + inner.w - w, inner.y, LINE, w, t::DIM, &percent);
        inner.gap(LINE + space::WORD);
        inner.put(ui, |w| feedback::progress_labelled(ui, [w, space::ICON], share, t::ACCENT, ""));
        inner.gap(space::WORD);
        let first = read.first();
        let words = match first.first() {
            Some(level) => format!("{} is ready to open. The rest go on in the background.", level.title),
            None => "It is read once. You can go on with something else while it is.".to_owned(),
        };
        inner.lines(ui, t::LABEL, &words);
        inner.gap(PART);
        let open = first.first().map(|level| format!("Open {}", level.title));
        let mut buttons = Vec::new();
        if let Some(open) = &open {
            buttons.push(Button::new("start-first", open, "Opens the level now, while the rest is read").tone(Tone::Primary));
        }
        let cancel = crate::app::activity::CANCEL_DISC;
        let stop = buttons.len();
        buttons.push(Button::new("start-disc-cancel", "Stop", cancel).off(cx.app.workspace.extraction_cancel_off()));
        buttons.push(Button::new("start-later", "Later", "Goes on to Home. The reading goes on, under Running now"));
        let hit = inner.button_row(ui, &buttons, false);
        pen.y = inner.y;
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

    fn question(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen, first: bool) {
        let ui = cx.ui;
        if std::mem::take(&mut self.fill) {
            let open = cx.app.source().map(|s| s.path().to_owned());
            self.path = editor_core::default_disc(open).map(|p| p.display().to_string()).unwrap_or_default();
        }
        let about = "A disc image (.iso), or a folder with the game's maps in it. ick reads it where it is and never changes it.";
        if !self.typing && let Some(Err(why)) = self.looked() {
            let about = format!("{why}. ick needs the disc of Halo 2 for Xbox, or its folder of .map files.");
            let words = format!("{} is not a Halo disc", file_name(Path::new(self.path.trim())));
            let mut issue = pen.inside(INSET);
            issue.gap(INSET);
            issue.put(ui, |w| start::outcome(ui, Level::Error.icon(), &words, &about.replace("..", "."), w));
            issue.gap(space::WORD);
            self.field(cx, &mut issue, first);
            pen.y = issue.y;
            return;
        }
        Self::step(ui, pen, 0, "Add your Halo 2 disc", about);
        let mut inner = Self::under(pen);
        self.field(cx, &mut inner, first);
        if let Some(why) = &self.note {
            inner.gap(space::WORD);
            inner.tell(ui, t::ERROR, &format!("Its levels are not being read: {why}"));
        }
        inner.gap(PART);
        self.table(cx, &mut inner, first);
        pen.y = inner.y;
    }

    /// The path, and the buttons beside it.
    fn field(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen, first: bool) {
        let ui = cx.ui;
        let ready = self.looked().map(Result::is_ok).filter(|ok| *ok || !self.typing);
        let no_dialogs = (!cx.studio.dialogs).then_some(NO_WINDOW);
        let words = if ready == Some(false) { "Choose another\u{2026}" } else { "Choose\u{2026}" };
        let read = Button::new("start-disc-use", "Use it", "Opens it and reads its levels").tone(Tone::Primary).key(Bound::Own("Return"));
        let file = Button::new("start-disc-file", words, "Choose a disc image, a map file or a folder of maps").off(no_dialogs);
        let all = if ready == Some(true) { vec![read, file] } else { vec![file.tone(Tone::Primary)] };
        let invalid = ready == Some(false);
        let taken: f32 = all.iter().map(|b| b.natural(ui) + space::WORD).sum();
        let room = if invalid { pen.w } else { (pen.w - taken).max(size::FORM_INLINE_MIN) };
        let y = pen.y;
        let tip = Tip::new("Halo 2 disc", "A disc image, a map file or a folder of map files");
        let entered = pen.put(ui, |_| {
            TextField::new("start-disc", tip, "Drop it here, or type where it is", room).show(ui, &mut self.path);
            self.typing = ui.is_item_active();
            ui.is_item_deactivated() && ui.is_key_pressed(Key::Enter)
        });
        if invalid {
            line(&theme::paint(), [pen.x, y], [pen.x + room, y + size::FIELD], t::ERROR);
        }
        let (mut x, buttons_y) = if invalid { (pen.x, y + size::FIELD + PART) } else { (pen.x + room + space::WORD, y) };
        let mut use_path = entered;
        const PICK: &str = "home-choose-source";
        for (n, button) in all.iter().enumerate() {
            ui.set_cursor_screen_pos([x, buttons_y]);
            if button.beside_field().show(ui) {
                if n == 0 && ready == Some(true) {
                    use_path = true;
                } else {
                    menu::open_below(ui, PICK, false);
                }
            }
            x += button.natural(ui) + space::WORD;
        }
        if let Some(_menu) = menu::popup(ui, PICK) {
            if MenuRow::new("start-disc-image", "Disc image or map…").icon(Icon::Disc).does("Picks a Halo 2 disc image or map file").show(ui) {
                self.choose(cx, false, first);
            }
            if MenuRow::new("start-disc-folder", "Folder…").icon(Icon::Folder).does("Picks a folder with the game's maps in it").show(ui) {
                self.choose(cx, true, first);
            }
        }
        pen.y = buttons_y + size::FIELD;
        self.says(cx, pen);
        if use_path {
            self.begin(cx, first);
        }
    }

    /// What is at the path.
    fn says(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen) {
        let path = PathBuf::from(self.path.trim());
        let Some(Ok((maps, bytes))) = self.looked() else { return };
        pen.gap(space::WORD);
        let size = *bytes as f64 / 1_073_741_824.0;
        let mut words = format!("{}, {size:.1} GB to read.", plural(maps.len(), "level", "levels"));
        if let Some(pack) = pack_beside(&path) {
            words.push_str(&format!(" {} is beside it, and is read too.", file_name(&pack)));
        }
        pen.lines(cx.ui, t::DIM, &words);
    }

    /// The games in the disc folder.
    fn table(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen, first: bool) {
        let ui = cx.ui;
        let rows = sources(cx.app);
        if rows.is_empty() {
            let words = match cx.app.content_folder() {
                _ if cx.app.content_scanning() => "Looking for games\u{2026}".to_owned(),
                Some(folder) => format!("Or put it in {}, where ick looks for games.", folder.display()),
                None => "Or say where your discs are, and ick looks there each time.".to_owned(),
            };
            pen.tell(ui, t::DIM, &words);
            pen.gap(space::ICON);
            let off = (!cx.studio.dialogs).then_some(NO_WINDOW);
            let choose = Button::new("start-content-folder", "Look in another folder\u{2026}", "Picks a folder to look for games in").tone(Tone::Link).off(off);
            if pen.put(ui, |_| choose.show(ui)) {
                games::look_in(cx.app);
            }
            return;
        }
        let Some(row) = found(ui, pen, &rows) else { return };
        if row.kind == Kind::Halo2Xbox {
            self.path = row.path.display().to_string();
            self.begin(cx, first);
        } else {
            cx.app.games_show(&row.id);
        }
    }
}

/// The first-run table. Shrink the path first and keep the action visible.
fn found<'a>(ui: &dear_imgui_rs::Ui, pen: &mut Pen, rows: &'a [Source]) -> Option<&'a Source> {
    let dl = theme::paint();
    let top = [pen.x, pen.y];
    let tall = size::DIALOG_TITLE;
    let end = [pen.x + pen.w, pen.y + 2.0 * BORDER + size::PANE_TITLE + tall * rows.len() as f32];
    fill(&dl, top, end, t::PANE);
    line(&dl, top, end, t::LINE);
    let mut inner = pen.inside(INSET + BORDER);
    inner.gap(BORDER);
    let title = host_shell::words::fixed("Found on this Mac");
    text(ui, &dl, inner.x, inner.y, size::PANE_TITLE, inner.w, t::LABEL, title);
    inner.gap(size::PANE_TITLE);
    let mut hit = None;
    for (n, row) in rows.iter().enumerate() {
        let id = format!("start-source-{n}");
        let about = format!("{}. {} · {} · {}", row.does, row.game, row.place, row.has);
        let link = Button::new(&id, row.act, &about).tone(Tone::Link).off(row.off);
        let right = inner.x + inner.w - link.natural(ui);
        let name = inner.x + size::ICON + space::WORD;
        let count = ui.calc_text_size(&row.has)[0].ceil();
        let gap = space::WORD;
        let room = (right - name - count - 3.0 * gap).max(0.0);
        let game = (room * 0.6).min(15.0 * STEP_PAD);
        let place = (room - game).min(size::LEFT.1[0]);
        let y = inner.y;
        fill(&dl, [pen.x + BORDER, y - BORDER], [end[0] - BORDER, y], if n == 0 { t::LINE } else { t::ROW_LINE });
        icon::draw(ui, row.icon, [inner.x, mid(y, tall, size::ICON)]);
        text(ui, &dl, name, y, tall, game, t::TEXT, &row.game);
        text(ui, &dl, name + game + gap, y, tall, place, t::DIM, &row.place);
        text(ui, &dl, name + game + place + 2.0 * gap, y, tall, count, t::DIM, &row.has);
        ui.set_cursor_screen_pos([right, mid(y, tall, size::BUTTON)]);
        if tight(ui, || link.show(ui)) {
            hit = Some(row);
        }
        inner.gap(tall);
    }
    pen.y = end[1];
    hit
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
