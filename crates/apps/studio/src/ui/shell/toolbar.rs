//! The window's one toolbar (docs/apps/studio/frame.md, "The toolbar"):
//! history, files, undo, the game and what it is played as, then at the
//! right what waits on you and the package saves go to. Its commands are
//! the catalogue's (`app::commands::catalogue`), so a tool, its menu row
//! and its key are one command and are off for one reason.

use std::path::PathBuf;

use boot::editor_bots::{Difficulty, Request as Bots};
use dear_imgui_rs::{Key, Ui};

use super::row;
use crate::app::commands::catalogue;
use crate::app::world::GameAt;
use crate::app::{Action, App, crumbs, frame as chain};
use crate::play::Play;
use crate::play::mode::Mode;
use crate::play::{Apply, pair::Request};
use crate::theme;
use crate::ui::frame::Rect;
use crate::ui::kit::button::{self, Button, Split, Tool, ToolHit};
use crate::ui::kit::field::{self, Combo};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{bar, touch};
use crate::ui::native_menu::bound;
use crate::ui::play::{PAUSE, WalkPick};
use crate::ui::{Studio, chain_row, package_bar, package_dialogs, rebuild};
use crate::update::Restart;
use crate::viewport::Gpu;

/// The setup's and the package's combos, and the setup's in a narrow window.
const SETUP: f32 = 132.0;
const SETUP_NARROW: f32 = 90.0;
const PACKAGE: f32 = 168.0;
const PACKAGE_LEAST: f32 = 60.0;
/// The window's width under which the setup's combo is narrow.
const NARROW: f32 = 900.0;
/// The setup's game types: how wide they are, and how many show at once.
/// The rest scroll, so the rows under them are always in reach.
const TYPES: f32 = 240.0;
const TYPES_SHOWN: usize = 12;

/// What the toolbar keeps between frames.
#[derive(Default)]
pub(crate) struct State {
    /// The setup's list while it is open.
    setup: Setup,
}

#[derive(Default)]
struct Setup {
    /// The words typed to find a game type.
    find: String,
    /// The variants saved on disk, read when the list opens.
    saved: Option<Vec<(String, PathBuf)>>,
}

/// Something that waits on you, as a button at the toolbar's right.
struct Notice {
    id: String,
    words: String,
    does: String,
    off: Option<&'static str>,
    act: Act,
}

#[derive(Clone, Copy)]
enum Act {
    Restart(Restart),
    Reload,
    /// It only says how far something is.
    None,
}

impl Studio {
    pub(super) fn toolbar(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, r: Rect, actions: &mut Vec<Action>) {
        row(ui, "##studio-bar", r, || {
            let [x, y] = r.pos;
            let [w, h] = r.size;
            bar::top(ui, bar::Top::Tools, w);
            bar::grip(ui);
            self.history(ui, app, actions);
            bar::gap(ui);
            self.files(ui, app, gpu, y + h, actions);
            bar::gap(ui);
            self.command(ui, app, "undo", Icon::Undo, actions);
            bar::next(ui);
            self.command(ui, app, "redo", Icon::Redo, actions);
            bar::gap(ui);
            self.game(ui, app, if w < NARROW { SETUP_NARROW } else { SETUP }, actions);
            bar::gap(ui);
            let left = ui.cursor_screen_pos()[0];
            self.right(ui, app, left, x + w - space::EDGE, actions);
            super::account::popup(ui, app, [x + w - space::EDGE, y + h], actions);
            package_dialogs::import_dialog(ui, app);
        });
    }

    /// The tool of catalogue command `id`.
    fn command(&mut self, ui: &Ui, app: &mut App, id: &'static str, icon: Icon, actions: &mut Vec<Action>) {
        let d = catalogue::get(id);
        let why = catalogue::off(app, d);
        // The catalogue shows a key on one command alone, and Pause has it.
        let key = if id == "resume" { Bound::Panel(PAUSE) } else { bound(d) };
        if Tool::new(&format!("bar-{id}"), icon, d.label, d.explain).key(key).off(why.as_deref()).show(ui) {
            self.run_command(ui, app, id, actions);
        }
    }

    /// Back, with every place the editor has been behind it, and Forward.
    fn history(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        let d = catalogue::get("back");
        let why = catalogue::off(app, d);
        let mut tool = Tool::new("bar-back", Icon::Back, d.label, d.explain).key(bound(d)).off(why.as_deref());
        if app.frame.chain.links.len() > 1 {
            tool = tool.more();
        }
        let hit = tool.answer(ui);
        if hit == Some(ToolHit::Run) {
            self.run_command(ui, app, "back", actions);
        }
        button::fly_out(ui, "bar-history", hit == Some(ToolHit::More), || history_rows(ui, app));
        bar::next(ui);
        self.command(ui, app, "forward", Icon::Forward, actions);
    }

    /// New (its kinds behind it), Open with the levels under it, Save and
    /// Save all. `under` is the toolbar's lower edge.
    fn files(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, under: f32, actions: &mut Vec<Action>) {
        let d = catalogue::get("new-map");
        let hit = Tool::new("bar-new", Icon::New, d.label, d.explain).key(bound(d)).more().answer(ui);
        if hit == Some(ToolHit::Run) {
            self.run_command(ui, app, "new-map", actions);
        }
        button::fly_out(ui, "bar-new-kinds", hit == Some(ToolHit::More), || self.new_rows(ui, app, actions));
        bar::next(ui);
        let at = [ui.cursor_screen_pos()[0], under];
        let d = catalogue::get("maps");
        let pressed = Tool::new("bar-maps", Icon::Open, "Open a level", d.explain).key(bound(d)).show(ui);
        // The menu's Scenarios row and `shell.dialog` ask for it here too.
        if app.dialogs.take_want_if("scenarios", true) || pressed {
            ui.open_popup(chain_row::MAPS_POPUP);
        }
        chain_row::maps_popup(ui, app, &mut self.level_picker, &mut self.map_list, gpu, at);
        bar::next(ui);
        self.command(ui, app, "save", Icon::Save, actions);
        bar::next(ui);
        self.command(ui, app, "save-all", Icon::SaveAll, actions);
    }

    /// Play and the other ways to start, what it is played as, then Pause,
    /// Stop, Restart and the build of the game's own source.
    fn game(&mut self, ui: &Ui, app: &mut App, setup: f32, actions: &mut Vec<Action>) {
        let d = catalogue::get("play");
        let why = catalogue::off(app, d);
        let playing = app.pairing.input.captured();
        let named = app.play_with().map(|with| format!("Play with {}", with.name));
        let name = if playing { "Playing" } else { named.as_deref().unwrap_or("Play") };
        let tip = Tip::new(name, d.explain).key(bound(d));
        let hit = button::split(ui, "bar-play", Icon::Play, &tip, playing, why.as_deref());
        if hit == Some(Split::Main) {
            self.run_command(ui, app, "play", actions);
        }
        button::fly_out(ui, "bar-play-ways", hit == Some(Split::Menu), || self.play_rows(ui, app));
        self.silent(ui, app);
        bar::next(ui);
        self.setup(ui, app, setup);
        bar::next(ui);
        let view = self.play.play.displayed_link(app);
        if view.paused {
            self.command(ui, app, "resume", Icon::Play, actions);
        } else {
            self.command(ui, app, "pause", Icon::Pause, actions);
        }
        bar::next(ui);
        self.command(ui, app, "stop", Icon::Stop, actions);
        bar::next(ui);
        let off = (!view.can_stop).then_some("No game is running");
        if Tool::new("bar-restart", Icon::Repeat, "Restart the game", "Stops the game and starts it again on this level").off(off).show(ui) {
            self.restart_game();
        }
        // None where the running game is no build of a source here.
        for offer in rebuild::offers(app) {
            let builds = offer.id == "rebuild-game";
            let (icon, key) = if builds { (Icon::Refresh, bound(catalogue::get(offer.id))) } else { (Icon::Split, Bound::None) };
            bar::next(ui);
            if Tool::new(offer.id, icon, offer.words, &offer.does).key(key).on(builds && app.rebuild.busy()).off(offer.off).show(ui) {
                rebuild::press(app, &mut self.rebuild, offer.id);
            }
        }
    }

    /// Beside Play once a sound was saved: the game is silent, and the way
    /// out of that.
    fn silent(&mut self, ui: &Ui, app: &App) {
        const WORDS: &str = "Game audio is off";
        if !app.saved_sound_is_silent() {
            return;
        }
        bar::next(ui);
        let [x, top] = ui.cursor_screen_pos();
        let words = ui.calc_text_size(WORDS)[0];
        touch::text(ui, &theme::paint(), x + space::WORD, top, size::TOOL, words, t::DIM, WORDS);
        let button = Button::new("bar-game-audio", "Turn on", "The game plays its sounds, so you hear the one you saved. A game at rest starts again");
        let at = x + space::WORD * 2.0 + words;
        ui.set_cursor_screen_pos([at, touch::mid(top, size::TOOL, size::BUTTON)]);
        let pressed = button.show(ui);
        // What follows is beside the tools, not the lower button.
        ui.set_cursor_screen_pos([at + button.natural(ui), top]);
        ui.dummy([space::WORD, size::TOOL]);
        if pressed {
            self.play.play.request(Request::GameAudio(true));
        }
    }

    pub(in crate::ui) fn restart_game(&mut self) {
        self.play.play.request(Request::EndGame);
        self.play.play.request(Request::StartOwn);
    }

    fn play_rows(&mut self, ui: &Ui, app: &mut App) {
        if let Some(name) = app.play_package_front().map(|with| with.name.clone()) {
            let with = app.play_with().is_some();
            let does = format!("Starts the level without {name}, from its next start on. Pick it again to play with it");
            if MenuRow::new("without-package", "Without the package").does(&does).check(!with).show(ui)
                && let Err(why) = app.set_play_with(!with)
            {
                app.error(why);
            }
            menu::rule(ui);
        }
        let view = self.play.play.displayed_link(app);
        let held = app.pairing.held && view.paired && matches!(app.game_at(), GameAt::Here);
        let ready = held || view.play_waits;
        let why = (!ready).then_some(if view.game_never { crate::play::pair::GAME_NEVER } else { "Wait until the live view of the level is ready" });
        for (id, words, does, pick) in [
            ("walk-here", "Walk here", "Puts a Spartan where the camera is", WalkPick::Plain),
            ("walk-superbounce", "Walk here with Superbounce", "The same, with the assist, the readout and the guide on", WalkPick::Superbounce),
            ("simulate", "Simulate", "Runs the level and leaves you the free camera", WalkPick::Simulate),
        ] {
            if MenuRow::new(id, words).does(does).off(why).show(ui) {
                self.play.walk_pick(app, pick, None);
            }
        }
        menu::rule(ui);
        let campaign = self.play.campaign(app);
        let (words, does) = if campaign {
            ("Launch the mission", "Starts it from its start as a normal game")
        } else {
            ("Launch a round", "Starts a normal game in the game type picked beside Play")
        };
        let why = (view.game_never || (!view.can_play && !held)).then_some("Wait until the live view of the level is ready");
        if MenuRow::new("launch", words).does(does).icon(Icon::Play).off(why).show(ui) {
            self.play.launch_chosen(app);
        }
        if !campaign {
            let words = format!("Launch in {}", crate::play::start::forge_label(app));
            if MenuRow::new("launch-forge", &words).does("Starts the level in Forge, with the map variant that is open").off(why).show(ui) {
                self.play.launch_forge(app);
            }
        }
    }

    /// What the open level is played as: "Slayer, 4 bots".
    pub(super) fn played_as(&mut self, app: &App) -> String {
        match app.session.map_name() {
            Some(_) if self.play.campaign(app) => "Mission".to_owned(),
            Some(doc) => setup_words(&app.pairing.modes.launch_mode(doc).label(), self.play.play.bots.map_or(0, |b| b.count)),
            None => String::new(),
        }
    }

    /// What the level is played as: its game type, its bots, how well they
    /// play. It counts from the next start.
    fn setup(&mut self, ui: &Ui, app: &mut App, width: f32) {
        let doc = app.session.map_name().map(str::to_owned);
        let mission = self.play.campaign(app);
        let why = match &doc {
            None => Some("Open a level first"),
            Some(_) if mission => Some("A mission plays as itself"),
            Some(_) => None,
        };
        let shown = self.played_as(app);
        let tip = Tip::new("Played as", "The game type, the bots and how well they play").note("From the next start");
        let (play, kept) = (&mut self.play.play, &mut self.chrome.toolbar.setup);
        let mut open = false;
        Combo::new("bar-setup", tip, &shown, width).bar().off(why).list(ui, || {
            open = true;
            if let Some(doc) = &doc {
                setup_rows(ui, app, play, kept, doc);
            }
        });
        crate::ui::play_setup::popup(ui, app);
        if !open {
            *kept = Setup::default();
        }
    }

    /// What waits on you, then the package saves go to, right to left from
    /// `edge` and never past `left`.
    fn right(&mut self, ui: &Ui, app: &mut App, left: f32, edge: f32, actions: &mut Vec<Action>) {
        const LABEL: &str = "Saves to";
        let top = ui.cursor_screen_pos()[1];
        let label = ui.calc_text_size(LABEL)[0] + space::WORD;
        let worded = edge - left >= PACKAGE + label;
        let package = (edge - left - if worded { label } else { 0.0 }).min(PACKAGE);
        let mut end = edge;
        if package >= PACKAGE_LEAST {
            end -= package;
            ui.set_cursor_screen_pos([end, top]);
            package_bar::saves_to(ui, app, package, actions);
            if worded {
                end -= label;
                touch::text(ui, &theme::paint(), end, top, size::TOOL, label, t::DIM, LABEL);
            }
        }
        end -= space::WORD;
        let notices = self.notices(app);
        if notices.is_empty() {
            return;
        }
        let buttons: Vec<Button<'_>> = notices.iter().map(|n| Button::new(&n.id, &n.words, &n.does).off(n.off)).collect();
        let button_y = touch::mid(top, size::TOOL, size::BUTTON);
        let widths: Vec<f32> = buttons.iter().map(|b| b.natural(ui)).collect();
        let whole = widths.iter().sum::<f32>() + space::ICON * (widths.len() - 1) as f32;
        let mut pressed = None;
        if whole <= end - left {
            let mut x = end - whole;
            for ((notice, button), w) in notices.iter().zip(&buttons).zip(&widths) {
                ui.set_cursor_screen_pos([x, button_y]);
                if button.show(ui) {
                    pressed = Some(notice.act);
                }
                x += w + space::ICON;
            }
        } else if end - left >= size::TOOL {
            ui.set_cursor_screen_pos([end - size::TOOL, top]);
            let open = Tool::new("bar-notices", Icon::More, "What waits on you", "Lists what there is no room for here").show(ui);
            button::fly_out(ui, "bar-notices-list", open, || {
                for n in &notices {
                    if MenuRow::new(&n.id, &n.words).does(&n.does).off(n.off).show(ui) {
                        pressed = Some(n.act);
                    }
                }
            });
        }
        match pressed {
            Some(Act::Restart(Restart::Studio)) => actions.push(Action::RestartStudio),
            Some(Act::Restart(Restart::Game)) => self.restart_game(),
            Some(Act::Reload) => {
                self.play.play.request(Request::Apply(Apply::Reload));
            }
            Some(Act::None) | None => {}
        }
    }

    fn notices(&self, app: &App) -> Vec<Notice> {
        let mut out = Vec::new();
        if let Some(build) = &app.pairing.package_build {
            let does = if build.asked { "The game starts with it when it is done" } else { "Play starts at once when it is done" };
            out.push(Notice {
                id: "bar-package-build".into(),
                words: build.line(),
                does: does.into(),
                off: Some("It is under way. Stop calls it off"),
                act: Act::None,
            });
        }
        let waiting = app.waiting_count();
        if waiting > 0 {
            out.push(Notice {
                id: "bar-reload".into(),
                words: format!("Reload map ({waiting})"),
                does: format!("{}: the game keeps the old map until then", package_bar::waiting_text(waiting)),
                off: (!self.play.play.displayed_link(app).paired).then_some("Needs a game running"),
                act: Act::Reload,
            });
        }
        out.extend(app.update.bar_items().into_iter().map(|item| Notice {
            id: format!("update-{:?}", item.kind),
            words: item.label.into(),
            does: item.tip,
            off: None,
            act: Act::Restart(item.kind),
        }));
        out
    }
}

/// Every place the editor has been, the newest first.
fn history_rows(ui: &Ui, app: &mut App) {
    let here = app.loaded_map().map(str::to_owned);
    let mut go = None;
    for (i, link) in app.frame.chain.links.iter().enumerate().rev() {
        let name = crumbs::own_name(link, here.as_deref()).map_or_else(|| chain::display_name(&link.address, here.as_deref()), str::to_owned);
        let row = MenuRow::new(&format!("history-{i}"), &name).does(crumbs::kind_word(&link.address)).radio(app.frame.chain.cursor == Some(i)).show(ui);
        if row {
            go = Some(i);
        }
    }
    if let Some(i) = go {
        app.frame.chain.restore(Some(i));
    }
    menu::rule(ui);
    let only = app.frame.chain.links.len() < 2;
    if MenuRow::new("history-clear", "Clear history").does("Forgets every place but this one").off(only.then_some("There is only this one")).show(ui) {
        app.frame.chain.clear();
    }
}

/// The setup in the toolbar's words: `Slayer, 4 bots`.
fn setup_words(mode: &str, bots: u8) -> String {
    match bots {
        0 => mode.to_owned(),
        1 => format!("{mode}, 1 bot"),
        n => format!("{mode}, {n} bots"),
    }
}

fn setup_rows(ui: &Ui, app: &mut App, play: &mut Play, kept: &mut Setup, doc: &str) {
    let on = app.pairing.modes.launch_mode(doc);
    let mut picked = None;
    let opening = ui.is_window_appearing();
    let tip = Tip::new("Find a game type", "Shows only the game types with these words");
    field::search(ui, "bar-setup-find", tip, "Find a game type", &mut kept.find, TYPES);
    let typed = !kept.find.trim().is_empty();
    let enter = typed && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter));
    let types = crate::ui::play::launch_entries(&kept.find);
    let tall = types.len().clamp(1, TYPES_SHOWN) as f32 * size::MENU_ROW;
    touch::scroll(ui, "##bar-setup-types", [TYPES, tall], || {
        if types.is_empty() {
            field::note(ui, "None by that name");
        }
        for (at, entry) in types.into_iter().enumerate() {
            let now = entry.mode == on;
            let hit = MenuRow::new(&entry.mode.id(), &entry.label).does("Plays the level as this").radio(now).show(ui);
            if opening && now {
                ui.set_scroll_here_y(0.5);
            }
            if hit || (enter && at == 0) {
                picked = Some(entry.mode);
            }
        }
    });
    if enter && picked.is_some() {
        ui.close_current_popup();
    }
    menu::rule(ui);
    let files = kept.saved.get_or_insert_with(|| app.variants_files_typed().into_iter().map(|(name, path, _)| (name, path)).collect());
    let none = files.is_empty().then_some("No variant is saved yet: save one in Game types");
    menu::sub(ui, "bar-variants", "Saved variants", "The variants in your game-variants folder", none, || {
        for (name, path) in files.iter() {
            let mode = Mode::Variant(path.clone());
            if MenuRow::new(&path.to_string_lossy(), name).does("Plays the level as this variant").radio(mode == on).show(ui) {
                picked = Some(mode);
            }
        }
    });
    if let Some(mode) = picked {
        app.pairing.modes.set(doc, mode);
    }
    let count = play.bots.map_or(0, |b| b.count);
    let skill = play.bots.map_or(Difficulty::default(), |b| b.difficulty);
    menu::sub(ui, "bar-bots", "Bots", "How many bots play, hosted on this Mac only", None, || {
        for n in 0..=15u8 {
            let words = if n == 0 { "None".to_owned() } else { n.to_string() };
            if MenuRow::new(&format!("bots-{n}"), &words).does("Bots in the game from its next start").radio(n == count).show(ui) {
                play.bots = Bots::new(n, skill).ok();
            }
        }
    });
    menu::sub(ui, "bar-skill", "How well they play", "The bots' skill", (count == 0).then_some("Add a bot first"), || {
        for d in Difficulty::ALL {
            if MenuRow::new(d.label(), d.label()).does("Mixed is Normal, Heroic and Easy in turn").radio(d == skill).show(ui) {
                play.bots = Bots::new(count, d).ok();
            }
        }
    });
    menu::rule(ui);
    if MenuRow::new("bar-loadout", "Sandbox and loadout").does("The rules and weapons it plays with, and what each player starts with").show(ui) {
        let _ = app.dialog_set("play-setup", true, &serde_json::Value::Null, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setup_reads_as_the_toolbar_says_it() {
        assert_eq!(setup_words("Slayer", 0), "Slayer");
        assert_eq!(setup_words("Slayer", 1), "Slayer, 1 bot");
        assert_eq!(setup_words("Slayer", 4), "Slayer, 4 bots");
    }

    /// Clearing keeps the place in front, so nothing on screen changes.
    #[test]
    fn a_cleared_history_keeps_the_place_in_front() {
        let mut app = App::new();
        for page in ["games", "strings", "fonts"] {
            app.open_page(page).unwrap();
        }
        let front = app.front_page();
        app.frame.chain.clear();
        assert_eq!(app.front_page(), front);
        assert!(app.frame.chain.links.len() <= 1);
    }
}
