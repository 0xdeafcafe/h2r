//! The game's functions, at the right: what each takes and answers, and
//! where its name comes from. A press puts one in at the cursor.

use std::path::PathBuf;

use dear_imgui_rs::{ListClipper, Ui};
use hs::NameFrom;

use super::shown;
use crate::app::scripts::Loaded;
use crate::app::scripts::nav::code;
use crate::app::{Action, App, ScriptAction};
#[cfg(feature = "native")]
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::parts::{opens, words_in};
use crate::ui::shell::Cx;

/// A function: its index, how it is called and what it answers.
struct Line {
    index: usize,
    call: String,
    returns: String,
}

/// What the rows were made for: the level, the compiles, the listing and
/// what is searched for.
type Of = (String, u64, Option<PathBuf>, String);

#[derive(Default)]
pub(super) struct Builtins {
    find: String,
    names: bool,
    of: Option<Of>,
    rows: Vec<Line>,
}

fn lines(l: &Loaded, find: &str) -> Vec<Line> {
    let want = find.trim().to_lowercase();
    let line = |index: usize| {
        let call = l.naming.call_form(&l.catalog, index).ok()?;
        let f = l.catalog.function(index as u16).ok()?;
        let returns = l.catalog.type_name(f.return_type()).unwrap_or("?").to_owned();
        let hit = want.is_empty() || call.to_lowercase().contains(&want) || returns.to_lowercase().contains(&want);
        hit.then_some(Line { index, call, returns })
    };
    (0..l.naming.len()).filter_map(line).collect()
}

/// Where the name of the function `index` comes from, and what is known
/// of it.
fn about(l: &Loaded, index: usize) -> String {
    let mut words = match l.naming.from(index) {
        Some(NameFrom::Map) => "Named by a call in this level's scripts.".to_owned(),
        Some(NameFrom::Doc(d)) => {
            let mut words = "Named by the listing: what it takes and answers match.".to_owned();
            if let Some(Ok(doc)) = l.doc.as_ref().map(|(_, doc)| doc)
                && let Some(e) = doc.functions.get(d)
                && !e.description.is_empty()
            {
                words = format!("{}\n{words}", e.description);
            }
            words
        }
        None => "No script calls it and no listing fits it, so it has only its number.".to_owned(),
    };
    if let Ok(f) = l.catalog.function(index as u16) {
        if f.flags() & 2 != 0 {
            words.push_str("\nIt reads its own arguments: it can take more than is shown.");
        }
        if let Some(usage) = f.usage() {
            words.push_str(&format!("\nThe game says: {usage}"));
        }
    }
    words
}

/// The listing names come from: which, what it gave, and the way to
/// another.
fn listing(ui: &Ui, app: &App, l: &Loaded, dialogs: bool) -> Option<ScriptAction> {
    let w = ui.content_region_avail()[0] - 2.0 * space::EDGE;
    words_in(
        ui,
        "A level names only the functions it calls. A script listing (hs_doc.txt) of the Halo 2 editing kit names more. It is read from your copy and never kept.",
    );
    let say = |level, words: &str| {
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::EDGE, y]);
        feedback::explain(ui, level, words, w);
        end_at(ui, [x, ui.item_rect_max()[1] + space::ICON]);
    };
    match &l.doc {
        None => {}
        Some((_, Err(why))) => say(Level::Error, &format!("The listing could not be read: {why}")),
        Some((path, Ok(doc))) => {
            // Where the page keeps it says nothing to its reader.
            let name = path.file_name().filter(|_| !cfg!(feature = "native"));
            words_in(ui, &name.map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned()));
            if let Some(r) = &l.naming.report {
                say(Level::Done, &format!("{} functions got a name from its {} entries", r.named, r.functions));
                if !r.disagree.is_empty() {
                    say(Level::Warning, &format!("{} entries take other types than the game does: {}", r.disagree.len(), r.disagree.join(", ")));
                }
            }
            if !doc.unreadable.is_empty() {
                say(Level::Warning, &format!("{} of its lines did not read", doc.unreadable.len()));
            }
        }
    }
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
    let mut act = None;
    let off = (!dialogs).then_some("This window has no file dialogs");
    if Button::new("builtins-doc", "Choose a listing", "Names more of the functions from a script listing").off(off).show(ui) {
        #[cfg(feature = "native")]
        if let Some(path) = FileDialog::new().set_title("Script listing (hs_doc.txt)").add_filter("Text", &["txt"]).pick_file() {
            act = Some(ScriptAction::SetDoc(Some(path)));
        }
        #[cfg(not(feature = "native"))]
        {
            act = Some(ScriptAction::PickDoc);
        }
    }
    if app.scripts.doc_path.is_some() {
        ui.same_line_with_spacing(0.0, space::WORD);
        if Button::new("builtins-doc-clear", "Clear", "Goes back to the names in the level").show(ui) {
            act = Some(ScriptAction::SetDoc(None));
        }
    }
    end_at(ui, [x, y + space::ICON + size::BUTTON + space::EDGE]);
    act
}

impl Builtins {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let app = &*cx.app;
        let Ok(l) = app.scripts_loaded() else { return };
        let tip = Tip::new("Search the functions", "Looks at their names, what they take and what they answer");
        search(ui, "builtins-find", tip, "Search functions", &mut self.find, room[0]);
        let of = (l.map.clone(), app.scripts.compiles, app.scripts.doc_path.clone(), self.find.clone());
        if self.of.as_ref() != Some(&of) {
            self.rows = lines(l, &self.find);
            self.of = Some(of);
        }
        let [x, y] = ui.cursor_screen_pos();
        let h = (room[1] - size::SEARCH).max(size::ROW);
        let editing = shown(app, |_, _, _| ()).is_some();
        let (mut put, mut act) = (None, None);
        scroll(ui, "##builtins-rows", [room[0], h], || {
            let named = (0..l.naming.len()).filter(|&i| l.naming.from(i).is_some()).count();
            if opens(ui, "builtins-names", "Names", &format!("{named} of {}", l.naming.len()), &mut self.names) {
                act = listing(ui, app, l, cx.studio.dialogs);
            }
            if self.rows.is_empty() {
                words_in(ui, "No function has that in it");
            }
            let seen = ListClipper::new(self.rows.len()).items_height(size::ROW).begin(ui);
            for line in seen.iter().filter_map(|n| self.rows.get(n)) {
                let id = format!("builtin-{}", line.index);
                let does = about(l, line.index);
                let row = Row::new(&id, &line.call).list().icon(Icon::Reference).note(&line.returns).dim(l.naming.from(line.index).is_none()).does(&does);
                if row.show(ui).clicked && editing {
                    put = Some(line.call.clone());
                }
            }
        });
        end_at(ui, [x, y + h]);
        if let Some(call) = put {
            shown(app, |_, _, d| d.apply(code::insert(&d.text, d.caret.at, &call)));
        }
        cx.actions.extend(act.map(Action::Script));
    }
}
