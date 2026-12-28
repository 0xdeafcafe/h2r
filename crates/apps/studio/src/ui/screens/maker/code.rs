//! A picture or a sound that a script makes: the script and where it is, a
//! control for each value it takes, and what its last run made
//! (docs/apps/studio/asset-makers.md, "Make with code").

use std::path::{Path, PathBuf};
use std::sync::Arc;

use dear_imgui_rs::MouseButton;
use serde_json::Value;

use super::{AGAIN_KEY, GO_KEY, OPEN_KEY, keep, like::keep_button, open};
use crate::app::asset_maker::{check_code_name, made_word, recipe_dir};
use crate::app::map_pack::Picture;
use crate::app::new_asset::{Made, keep_words};
use crate::app::{App, picture_files};
use crate::asset_maker::code::{Output, Param, sandbox_available};
use crate::asset_maker::{CodeRun, CodeState};
use crate::theme;
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool, check, tick};
use crate::ui::kit::colour::{Colour, ColourField, Kept};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Combo, Slider, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Len, Pad, Stick};
use crate::ui::kit::tile::Small;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::screens::parts::opens;
use crate::ui::shell::Cx;

const KEY: &str = "maker-code";
const MAKES: [(&str, Made); 2] = [("A picture", Made::Bitmap), ("A sound", Made::Sound)];

#[derive(Default)]
pub(super) struct Code {
    /// What the last run drew, by the run.
    came: Option<(u64, Option<Arc<Picture>>)>,
    folded: bool,
}

/// The newest run of the script that is named.
fn last(app: &App) -> Option<&CodeRun> {
    app.maker.run(app.make_code_latest(Path::new(&app.maker.ui.script))?)
}

fn done(run: &CodeRun) -> Option<&Output> {
    match &run.state {
        CodeState::Done(Ok(made)) => Some(&made.output),
        _ => None,
    }
}

fn makes(run: &CodeRun) -> Made {
    if run.described.output == "wav" { Made::Sound } else { Made::Bitmap }
}

/// The file the last run made.
pub(super) fn output(app: &App) -> Option<PathBuf> {
    last(app).and_then(done).map(|o| o.path.clone())
}

/// How the last run went, for the status bar.
pub(super) fn state(app: &App) -> String {
    match last(app).map(|r| (r.id, r.state_name())) {
        None => "Not run yet".to_owned(),
        Some((id, "running")) => format!("Run {id} is going"),
        Some((id, "done")) => format!("Run {id} made {}", if last(app).is_some_and(|r| makes(r) == Made::Sound) { "a sound" } else { "a picture" }),
        Some((id, _)) => format!("Run {id} failed"),
    }
}

/// Why nothing can be asked for: it has no name yet, or no place.
fn unnamed(app: &App) -> Option<String> {
    let ui = &app.maker.ui;
    if ui.name.is_empty() {
        return Some("Say what it is called first".to_owned());
    }
    if check_code_name(&ui.name).is_err() {
        return Some("Its name has small letters, digits, - and _ alone".to_owned());
    }
    ui.script.trim().is_empty().then(|| "Say where its script is first".to_owned())
}

fn run_off(app: &App) -> Option<String> {
    if !sandbox_available() {
        return Some("A script runs only inside a sandbox, and this system has none".to_owned());
    }
    unnamed(app).or_else(|| last(app).filter(|r| r.state_name() == "running").map(|_| "It is running".to_owned()))
}

/// Runs the script with the values as they are.
pub(super) fn run(app: &mut App) {
    if run_off(app).is_none() {
        start(app);
    }
}

fn start(app: &mut App) {
    let ui = &mut app.maker.ui;
    ui.pending_run = false;
    let (script, name, values) = (PathBuf::from(&ui.script), ui.name.clone(), ui.values.clone());
    app.maker.ui.said = app.make_code_run(&script, &name, &values).err().map(|e| Err(e.why));
}

/// Asks the assistant to write the script. A picture's is told what the game's own
/// one that was last worked on measures, never what it shows.
fn ask(app: &mut App) -> Result<String, String> {
    let ui = &app.maker.ui;
    let (name, script, made) = (ui.name.clone(), PathBuf::from(&ui.script), ui.makes);
    let like = match app.make_like_of().filter(|_| made == Made::Bitmap) {
        Some((bitmap, image)) => {
            let game = crate::api::tag_search_game_of(&app.make_bitmap_name(&bitmap)?).to_owned();
            let brief = if game == "halo2" { crate::api::reference::image_brief(app, None).ok().flatten() } else { None };
            Some((bitmap, image, game, brief))
        }
        None => None,
    };
    let like = like.as_ref().map(|(bitmap, image, game, brief)| (bitmap.as_str(), *image, game.as_str(), brief.clone()));
    let (words, _) = app.make_code_ask(&name, made_word(made), &script, like, None)?;
    app.ask_assistant(words)?;
    Ok("The assistant was asked to write it. Run it once it is saved".to_owned())
}

/// Has the assistant write the script, once it has a name and a place.
pub(super) fn have_written(app: &mut App) {
    if unnamed(app).is_none() {
        let said = ask(app);
        app.maker.ui.said = Some(said);
    }
}

pub(super) fn tools(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let why = run_off(cx.app);
    let go = Tool::new("maker-run", Icon::Play, "Run it", "Runs the script with the values at the right, in a sandbox that has no network");
    if go.key(Bound::Panel(GO_KEY)).off(why.as_deref()).show(ui) {
        run(cx.app);
    }
    bar::next(ui);
    let at = output(cx.app);
    let look = Tool::new("maker-open", Icon::Show, "Open what it made", "Opens the file in its own app");
    if look.key(Bound::Panel(OPEN_KEY)).off(at.is_none().then_some("It has made nothing yet")).show(ui)
        && let Some(at) = at
    {
        open(&at);
    }
    bar::gap(ui);
    let why = unnamed(cx.app);
    let chat = Tool::new("maker-ask", Icon::Script, "Have it written", "Asks the assistant for a script by that name, saved where you said");
    if chat.key(Bound::Panel(AGAIN_KEY)).off(why.as_deref()).show(ui) {
        have_written(cx.app);
    }
}

/// Whether the values that were changed are to be run now: not while one is
/// dragged, nor while the script runs.
fn due(pending: &mut bool, changed: bool, busy: bool) -> bool {
    *pending |= changed;
    !busy && std::mem::take(pending)
}

/// The control of one value of the script. What it was set to.
fn control(cx: &Cx<'_, '_>, p: &Param, now: &Value) -> Option<Value> {
    let ui = cx.ui;
    let words = if p.label.is_empty() { p.name.as_str() } else { p.label.as_str() };
    let id = format!("maker-value-{}", p.name);
    let row = format!("{id}-row");
    let tip = Tip::new(words, "A value the script takes. It runs again when it is changed").note(&p.name);
    let mut to = None;
    Property { id: &row, tip, ..Property::default() }.show(ui, |w, _| match p.kind.as_str() {
        "float" | "int" => {
            let whole = p.kind == "int";
            let ends = [p.min.unwrap_or(0.0) as f32, p.max.unwrap_or(1.0) as f32];
            let usual = p.default.as_f64().map_or(ends[0], |v| v as f32);
            let mut v = now.as_f64().map_or(usual, |v| v as f32);
            if (Slider { id: &id, tip, width: w, ends, decimals: if whole { 0 } else { 2 }, unit: "", usual, off: None }).show(ui, &mut v) {
                to = Some(if whole { Value::from(v.round() as i64) } else { Value::from(f64::from(v)) });
            }
        }
        "bool" => {
            let mut on = now.as_bool().unwrap_or(false);
            if tick(ui, &id, &tip, &mut on, None) {
                to = Some(Value::from(on));
            }
        }
        "choice" => {
            let names: Vec<&str> = p.options.iter().map(String::as_str).collect();
            let shown = now.as_str().unwrap_or("");
            let at = names.iter().position(|n| *n == shown).unwrap_or(usize::MAX);
            to = Combo::new(&id, tip, shown, w).choose(ui, &names, at).map(|n| Value::from(names[n]));
        }
        "color" => {
            let [r, g, b, _] = now.as_str().and_then(crate::fields::colour::parse_hex).unwrap_or(t::BLACK);
            let mut rgb = [r, g, b];
            if ColourField::new(&id, tip, w, Kept::Screen).show(ui, &mut rgb).changed {
                to = Some(Value::from(Colour::plain(rgb).hex().to_lowercase()));
            }
        }
        other => crate::ui::kit::field::note(ui, &format!("ick has no control for a {other}")),
    });
    to
}

impl Code {
    /// The tag path that is offered.
    fn usual(app: &App) -> String {
        let ui = &app.maker.ui;
        if check_code_name(&ui.name).is_err() {
            return String::new();
        }
        format!("{}\\{}", if ui.makes == Made::Sound { "sound" } else { "bitmaps" }, ui.name)
    }

    /// Why what the last run made can't be kept: Keep writes the run's own
    /// name, script and values, so none of them may have changed since.
    fn keep_off(app: &mut App) -> Option<String> {
        let Some(run) = last(app) else { return Some("Run it first".to_owned()) };
        let ui = &app.maker.ui;
        if ui.pending_run || ui.values.iter().any(|(k, v)| run.params.get(k) != Some(v)) {
            return Some("It runs again first, with what you changed".to_owned());
        }
        let why = match run.state_name() {
            "running" => Some("It is running"),
            "done" => None,
            _ => Some("It made nothing"),
        };
        if let Some(why) = why {
            return Some(why.to_owned());
        }
        if run.name != ui.name {
            return Some("Its name changed: run it again".to_owned());
        }
        if run.script_changed() {
            return Some("The script changed: it runs again first".to_owned());
        }
        let made = makes(run);
        if made != ui.makes {
            let is = if made == Made::Sound { "a sound" } else { "a picture" };
            return Some(format!("The script makes {is}: say so at What it makes to keep it"));
        }
        let usual = Self::usual(app);
        match keep::target(app, made, &usual) {
            Err(why) => Some(why),
            Ok(Some(to)) if recipe_dir(&to.dir, &to.file).exists() && !app.maker.ui.replace_recipe => {
                Some("Another tag's recipe is there: change the tag, or replace it".to_owned())
            }
            Ok(_) => None,
        }
    }

    pub(super) fn keep(&mut self, app: &mut App) {
        if Self::keep_off(app).is_some() {
            return;
        }
        let Some(id) = last(app).map(|r| r.id) else { return };
        let (tag, made, replace) = (keep::tag(app, &Self::usual(app)), app.maker.ui.makes, app.maker.ui.replace_recipe);
        let done = keep::into(app).and_then(|package| {
            let kept = app.make_code_keep_as(made, id, &package, &tag, replace);
            kept.map_err(|e| keep_words(&e))
        });
        let ui = &mut app.maker.ui;
        ui.said = done.err().map(Err);
        ui.replace_recipe = false;
        ui.check.clear();
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2]) {
        let ui = cx.ui;
        Area::here(ui, room).paint(theme::VIEWPORT_BG).draw(ui, |area| self.preview(cx, area));
    }

    fn preview(&mut self, cx: &mut Cx<'_, '_>, area: Area) {
        let ui = cx.ui;
        let room = area.size();
        let Some(run) = last(cx.app) else {
            let hint = "Say at the right what it is called and where its script is, then Run it. The assistant can write the script";
            feedback::empty(ui, "maker-code-none", Icon::Script, "A script of yours draws the picture or writes the sound", hint, None, room);
            return;
        };
        let id = run.id;
        match &run.state {
            CodeState::Running(_) => {
                crate::perf::keep_drawing(KEY);
                feedback::empty(ui, "maker-code-runs", Icon::Play, "It is running", "It has no network, and writes nowhere but its own folder", None, room);
            }
            CodeState::Done(Err(e)) => {
                let words = format!("Run {id} made nothing: {}", e.why);
                feedback::empty(ui, "maker-code-failed", Icon::Error, &words, e.log.lines().last().unwrap_or(""), None, room);
            }
            CodeState::Done(Ok(made)) if made.output.kind == "wav" => {
                let secs = made.output.frames as f64 / f64::from(made.output.rate.max(1));
                let file = made.output.path.clone();
                let words = format!("Run {id} made a sound of {secs:.1} seconds");
                if feedback::empty(ui, "maker-code-sound", Icon::Sound, &words, "", Some(("Hear it", "Opens the sound in its own app (O)")), room) {
                    open(&file);
                }
            }
            CodeState::Done(Ok(made)) => {
                let output = &made.output;
                let drew = self.picture(id, &output.path);
                let picture = drew.and_then(|p| cx.studio.map_list.picture(cx.gpu, KEY, p));
                let size = [output.width, output.height];
                let does = format!("What run {id} drew, {} \u{d7} {}. Press it to open the file", size[0], size[1]);
                let small = Small { id: "maker-drew", tip: Tip::new("What it made", &does), picture, size, on: false };
                let frame = area.pad(Pad::all(space::edge()));
                let side = frame.width().min(frame.height()).min(size::DIALOG_WIDTH);
                frame.stick(Stick::Centre, [side; 2]).draw(ui, |preview| {
                    if small.show_in(ui, preview.size()).clicked {
                        open(&output.path);
                    }
                });
            }
        }
    }

    fn picture(&mut self, id: u64, path: &Path) -> Option<&Arc<Picture>> {
        if self.came.as_ref().is_none_or(|(of, _)| *of != id) {
            let read = picture_files::open(path).ok();
            let picture = read.map(|(_, c)| Arc::new(Picture { width: c.width, height: c.height, rgba: c.rgba }));
            self.came = Some((id, picture));
        }
        self.came.as_ref().and_then(|(_, p)| p.as_ref())
    }

    pub(super) fn rows(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let tip = Tip::new("Name", "What the script and what it makes are called: small letters, digits, - and _");
        Property { id: "maker-name-row", tip, ..Property::default() }.show(ui, |w, _| {
            TextField::new("maker-name", tip, "rust_plate", w).show(ui, &mut cx.app.maker.ui.name);
        });
        let now = MAKES.iter().position(|(_, m)| *m == cx.app.maker.ui.makes).unwrap_or(0);
        let tip = Tip::new("What it makes", "A picture is kept as a bitmap, a sound as a sound");
        Property { id: "maker-makes-row", tip, value: MAKES[now].0, ..Property::default() }.show(ui, |w, _| {
            if let Some(n) = Combo::new("maker-makes", tip, MAKES[now].0, w).choose(ui, &MAKES.map(|(name, _)| name), now) {
                cx.app.maker.ui.makes = MAKES[n].1;
                cx.app.maker.ui.check.clear();
            }
        });
        Self::script(cx);
        self.values(cx);
        let usual = Self::usual(cx.app);
        keep::rows(cx, &usual);
        self.keeping(cx, &usual);
    }

    fn script(cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let tip = Tip::new("Script", "Where the script is on this Mac: one Go file");
        Property { id: "maker-script-row", tip, ..Property::default() }.show(ui, |width, _| {
            let off = (!cx.studio.dialogs).then_some("File pickers open in the window only");
            let choose = Button::new("maker-script-choose", "Choose\u{2026}", "Picks the script").beside_field().off(off);
            let choose_width = choose.natural(ui);
            let field_height = size::field();
            let gap = space::icon();
            let mut to = cx.app.maker.ui.script.clone();
            let mut set = false;
            let controls = |n, cell: Area| {
                if n == 0 {
                    set = TextField::new("maker-script", tip, "/path/to/rust_plate.go", cell.width()).show(ui, &mut to);
                } else if choose.width(cell.width()).show(ui)
                    && let Some(file) = FileDialog::new().set_title("Choose a script").add_filter("Go", &["go"]).pick_file()
                {
                    (to, set) = (file.display().to_string(), true);
                }
            };
            if width < size::VALUE_ROW_INLINE + choose_width + gap {
                layout::flow(ui, width, [gap; 2], &[[width, field_height], [choose_width, field_height]], controls);
            } else {
                layout::across(ui, [width, field_height], &[Len::REST, Len::Is(choose_width)], gap, controls);
            }
            if set {
                let ui = &mut cx.app.maker.ui;
                (ui.script, ui.said) = (to, None);
                ui.values.clear();
                ui.pending_run = false;
            }
        });
    }

    /// A control for each value the script says it takes.
    fn values(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(run) = last(cx.app) else { return };
        let (params, was, running) = (run.described.params.clone(), run.params.clone(), run.state_name() == "running");
        let mut open = !self.folded;
        let mut changed = false;
        if !params.is_empty() && opens(ui, "maker-values", "Its values", &params.len().to_string(), &mut open) {
            for p in &params {
                let now = cx.app.maker.ui.values.get(&p.name).or_else(|| was.get(&p.name)).unwrap_or(&p.default).clone();
                if let Some(to) = control(cx, p, &now) {
                    cx.app.maker.ui.values.insert(p.name.clone(), to);
                    changed = true;
                }
            }
        }
        self.folded = !open;
        let busy = running || ui.is_mouse_down(MouseButton::Left);
        if due(&mut cx.app.maker.ui.pending_run, changed, busy) {
            start(cx.app);
        }
    }

    /// What Keep writes, or why it can't, and Keep.
    fn keeping(&mut self, cx: &mut Cx<'_, '_>, usual: &str) {
        let ui = cx.ui;
        let made = cx.app.maker.ui.makes;
        let to = last(cx.app).is_some().then(|| keep::target(cx.app, made, usual).ok().flatten()).flatten();
        if let Some(to) = to {
            let dir = recipe_dir(&to.dir, &to.file);
            let at = hostfs::slash_path(dir.strip_prefix(&to.dir).unwrap_or(&dir));
            keep::words(cx, Level::Info, &format!("Keep adds {} and {}, and the script, its values and its record in {at}/", to.tag, to.file));
            if dir.exists() {
                keep::words(cx, Level::Warning, &format!("{at}/ has another tag's recipe"));
                let tip = Tip::new("Replace that recipe", "This one takes the place of the recipe that made the other tag");
                layout::column(ui, |column| {
                    column.inset(Pad::sides(space::edge(), space::GROUP), |column| {
                        column.put(|_| check(ui, "maker-replace", &tip, &mut cx.app.maker.ui.replace_recipe, false, None));
                    });
                });
            }
        }
        keep::kept(cx, last(cx.app).and_then(|r| r.kept.as_ref()));
        let off = Self::keep_off(cx.app);
        if keep_button(ui, "Puts what the script made in the package, with the script and its values beside it", off.as_deref()) {
            self.keep(cx.app);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_values_run_once_when_the_script_and_the_pointer_are_free() {
        let mut pending = false;
        for _ in 0..10 {
            assert!(!due(&mut pending, true, true));
        }
        assert!(!due(&mut pending, false, true));
        assert!(due(&mut pending, false, false));
        assert!(!due(&mut pending, false, false));
        assert!(due(&mut pending, true, false));
    }
}
