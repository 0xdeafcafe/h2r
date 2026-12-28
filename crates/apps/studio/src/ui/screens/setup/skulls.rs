//! The Skulls page: a card for every skull, with the box that puts it in
//! the open set, and at the right the set's name and the skull picked.

use content::skull_set::{Dial, MAX_NAME, dials};
use dear_imgui_rs::{InputTextFlags, Key, MouseButton, PopupQueryFlags, Ui};

use super::{Destination, Kept, Question, many, none_saved, packages_read, property, saved_row, saves, send};
use crate::app::game_setup::skulls::{Card as Skull, Listed, SkullsEdit, cards};
use crate::app::game_setup::{Saved, SetupAction};
use crate::app::patch_store::package_label;
use crate::app::shell::Page;
use crate::app::{App, Doc};
use crate::ui::kit::button::{Button, Tool, check};
use crate::ui::kit::card::{CHOICE, Card};
use crate::ui::kit::field::{Change, Number, Search, TextField, search};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::kit::{bar, keys, tabs, things};
use crate::ui::screens::parts::{button, fact, opens, words_in};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

/// The narrowest a card is: they share the width that is left.
const CARD_W: f32 = 220.0;
const GAP: f32 = space::ICON;
const SHOW: [(&str, &str); 3] = [
    ("All", "Shows every skull"),
    ("In this set", "Shows only the skulls turned on in this set"),
    ("Multiplayer", "Shows the skulls a multiplayer game can use"),
];

fn matches(typed: &str, fields: &[&str]) -> bool {
    typed.split_whitespace().all(|word| fields.iter().any(|field| field.to_lowercase().contains(word)))
}

fn duplicate(cx: &mut Cx<'_, '_>) {
    let name = cx.app.skulls_copy_name(&cx.app.patch_package(None));
    edit(cx, SkullsEdit::Duplicate(name));
}

fn edit(cx: &mut Cx<'_, '_>, edit: SkullsEdit) {
    send(cx, SetupAction::Skulls(edit));
}

pub(in crate::ui) struct Skulls {
    sets: Kept<Vec<Listed>>,
    place: Kept<Destination>,
    filter: usize,
    find: String,
    find_set: String,
    focus_find: bool,
    /// The name or a dial is being written: one undo step until nobody is
    /// in it.
    writing: bool,
    /// Why what is typed can't be the name.
    wrong: Option<String>,
    /// The bands that are open: the set, the skull, its effect.
    open: [bool; 3],
}

impl Default for Skulls {
    fn default() -> Self {
        Self {
            sets: Kept::default(),
            place: Kept::default(),
            filter: 0,
            find: String::new(),
            find_set: String::new(),
            focus_find: false,
            writing: false,
            wrong: None,
            open: [true; 3],
        }
    }
}

impl Skulls {
    /// What the page keeps of the packages, read before it is drawn.
    fn turn(&mut self, cx: &mut Cx<'_, '_>) {
        if self.writing && !cx.ui.is_any_item_active() {
            self.writing = false;
            self.wrong = None;
            cx.app.game_setup.skulls.steps.seal();
        }
        let app = &*cx.app;
        let (target, written) = (app.patch_package(None), packages_read(app));
        self.sets.fit(format!("{target}|{written}"), || app.skull_sets());
        let page = &app.game_setup.skulls;
        self.place.fit(format!("{target}|{written}|{}|{:?}", page.set.name, page.source), || {
            let at = app.skulls_destination(&target);
            Destination { package: at.package, path: at.path, taken: at.taken.zip(at.copy) }
        });
    }

    fn question(cx: &mut Cx<'_, '_>) {
        let page = &cx.app.game_setup.skulls;
        let refusal = cx.app.setup_save_refusal(Saved::Skulls);
        let question = Question {
            popup: "Unsaved skull set###skulls-replace",
            id: "skulls-replace",
            name: &page.set.name,
            waiting: page.pending.is_some() && cx.app.edits.picker.is_none(),
            refusal: refusal.as_deref(),
            fix: "Go back to it",
        };
        if let Some(answer) = question.ask(cx.ui) {
            send(cx, SetupAction::ResolveSkulls(answer));
        }
    }

    /// The set: its name, and where Save writes it.
    fn set(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let count = cx.app.game_setup.skulls.set.on.len();
        if !opens(ui, "skulls-set", "Skull set", &many(count, "skull"), &mut self.open[0]) {
            return;
        }
        let set = cx.app.game_setup.skulls.set.clone();
        let tip = Tip::new("Name", "What the game's Skulls page calls it");
        let mut name = set.name.clone();
        let mut typed = false;
        property("skull-set-name", tip).show(ui, |w, _| typed = TextField::new("skull-set-name", tip, "My skulls", w).show(ui, &mut name));
        if typed {
            self.writing = true;
            let mut next = set.clone();
            next.name.clone_from(&name);
            // The set keeps the last name that can be one, and the field
            // what is typed.
            self.wrong = next.validate().err().map(|_| format!("A name is 1 to {MAX_NAME} characters"));
            if self.wrong.is_none() {
                edit(cx, SkullsEdit::Name(name));
            }
        }
        let wrong = self.wrong.clone().or_else(|| set.validate().err().map(|e| e.0));
        saves(cx, "skulls-save", Saved::Skulls, self.place.get(), wrong.as_deref());
    }

    /// The skull picked: whether the set has it, and what it does.
    fn skull(&mut self, cx: &mut Cx<'_, '_>, skull: &Skull) {
        let ui = cx.ui;
        if !opens(ui, "skulls-one", skull.name, "", &mut self.open[1]) {
            return;
        }
        let tip = Tip::new("In the set", "Turns the skull on in a game that plays the set");
        let mut on = skull.on;
        let mut hit = false;
        let words = if on { "On" } else { "Off" };
        property("skull-on", tip).show(ui, |_, _| hit = check(ui, "skull-on", &Tip { name: words, ..tip }, &mut on, false, None));
        if hit {
            edit(cx, SkullsEdit::Switch { index: skull.index, on });
        }
        words_in(ui, skull.effect);
        let tier = if skull.gold { "Gold, harder" } else { "Silver, for fun" };
        fact(ui, "skull-tier", "Kind", "Gold skulls make the game harder, silver ones are for fun", tier);
        let ours = if skull.ours { "This game's" } else { "Halo 2's" };
        fact(ui, "skull-whose", "Made by", "Halo 2 has fifteen skulls. The others are this game's own", ours);
        let level = if skull.level.is_empty() { "Nowhere" } else { skull.level };
        fact(ui, "skull-level", "Found in", "The level it lies in", level);
        if skull.legendary {
            fact(ui, "skull-legendary", "Difficulty", "It is only there on this difficulty", "Legendary");
        }
        let multiplayer = if skull.multiplayer { "Yes" } else { "No" };
        fact(ui, "skull-multiplayer", "Multiplayer", "Whether a game type may turn it on", multiplayer);
    }

    /// The numbers of the effect of a skull of ours.
    fn effect(&mut self, cx: &mut Cx<'_, '_>, skull: &Skull) {
        let ui = cx.ui;
        let all: Vec<&'static Dial> = dials(skull.key).collect();
        if all.is_empty() || !opens(ui, "skulls-effect", "Effect", "", &mut self.open[2]) {
            return;
        }
        let set = cx.app.game_setup.skulls.set.clone();
        let mut to = Vec::new();
        for d in &all {
            let mut value = set.value(skull.key, d.key).unwrap_or(d.default);
            let changed = value != d.default;
            let places = if d.whole { 0 } else { 2 };
            let id = format!("dial-{}-{}", skull.key, d.key);
            let tip = Tip::new(d.label, d.help);
            let (was, now) = (format!("{:.places$}", d.default), format!("{value:.places$}"));
            let change = if changed { Change::Everywhere } else { Change::None };
            let mut moved = false;
            let hit = Property { id: &id, tip, change, was: &was, value: &now, ..Property::default() }.show(ui, |w, _| {
                moved = Number::new(&id, tip, w).step(1.0, places).ends([d.min, d.max]).unit(d.unit).change(change).show(ui, &mut value);
            });
            let copied = hit.copied.and_then(|text| text.trim().parse::<f32>().ok());
            if hit.reset {
                to.push((d.key, d.default));
            } else if moved || copied.is_some() {
                self.writing |= moved;
                let scale = 10f32.powi(places as i32);
                to.push((d.key, ((copied.unwrap_or(value) * scale).round() / scale).clamp(d.min, d.max)));
            }
        }
        let same = all.iter().all(|d| set.value(skull.key, d.key).is_none_or(|v| v == d.default));
        let back = Button::new("skull-dials-reset", "Defaults", "Puts every number of the effect back");
        if button(ui, back.off(same.then_some("They are the defaults already"))) {
            to = all.iter().map(|d| (d.key, d.default)).collect();
        }
        for (key, value) in to {
            edit(cx, SkullsEdit::Dial { skull: skull.key.to_owned(), key: key.to_owned(), value });
        }
    }
}

/// The arrows follow the visible rows, including a short row at the
/// boundary between the two groups. Edits always use the original index.
fn navigate(ui: &Ui, cards: &[Skull], picked: usize, across: usize) -> Option<SkullsEdit> {
    if cards.is_empty() || keys::steering() {
        return None;
    }
    let at = cards.iter().position(|c| c.index == picked);
    if ui.is_key_pressed_with_repeat(Key::Space, false) {
        return at.map(|n| SkullsEdit::Switch { index: picked, on: !cards[n].on });
    }
    let key = [Key::LeftArrow, Key::RightArrow, Key::UpArrow, Key::DownArrow].into_iter().find(|&k| ui.is_key_pressed(k))?;
    let Some(at) = at else { return Some(SkullsEdit::Select(cards[0].index)) };
    let end = cards.len() - 1;
    let split = cards.partition_point(|c| !c.ours);
    let start = if at < split { 0 } else { split };
    let col = (at - start) % across;
    let next = match key {
        Key::LeftArrow => at.saturating_sub(1),
        Key::RightArrow => (at + 1).min(end),
        Key::UpArrow if at - col > start => at - across,
        Key::UpArrow if start > 0 => (((start - 1) / across) * across + col).min(start - 1),
        Key::DownArrow if at < split && at - col + across < split => (at + across).min(split - 1),
        Key::DownArrow if at < split && split <= end => (split + col).min(end),
        Key::DownArrow if at - col + across <= end => (at + across).min(end),
        _ => at,
    };
    (next != at).then_some(SkullsEdit::Select(cards[next].index))
}

/// The cards of one group. Only scroll when the keyboard moves the pick.
fn grid(cx: &Cx<'_, '_>, skulls: &[Skull], picked: usize, across: usize, reveal: bool) -> Option<SkullsEdit> {
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    let room = ui.content_region_avail()[0] - 2.0 * space::EDGE;
    let w = ((room + GAP) / across as f32 - GAP).floor();
    let mut asked = None;
    for (n, skull) in skulls.iter().enumerate() {
        let (column, line) = ((n % across) as f32, (n / across) as f32);
        ui.set_cursor_screen_pos([x + space::EDGE + column * (w + GAP), y + line * (CHOICE + GAP)]);
        let id = format!("skull-card-{}", skull.key);
        let card = Card {
            id: &id,
            tip: Tip::new(skull.name, skull.effect),
            note: skull.effect,
            picture: None,
            icon: Icon::Skull,
            selected: picked == skull.index,
            off: None,
        };
        let tick = if skull.on { Tip::new("Take it out", "Turns the skull off in the set") } else { Tip::new("Put it in", "Turns the skull on in the set") };
        let (on, boxed) = card.member(ui, w, skull.on, &tick);
        if reveal && picked == skull.index && !ui.is_item_visible() {
            ui.set_scroll_here_y(0.5);
        }
        if boxed || (on.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) {
            asked = Some(SkullsEdit::Switch { index: skull.index, on: !skull.on });
        } else if on.clicked {
            asked = Some(SkullsEdit::Select(skull.index));
        }
    }
    let lines = skulls.len().div_ceil(across) as f32;
    end_at(ui, [x, y + lines * (CHOICE + GAP)]);
    asked
}

impl Screen for Skulls {
    fn id(&self) -> &'static str {
        "skulls"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Doc(Doc::Skulls)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        self.turn(cx);
        Self::question(cx);
        let page = &cx.app.game_setup.skulls;
        let (mut all, mut picked) = (cards(&page.set), page.selected);
        let find = self.find.to_lowercase();
        all.retain(|c| {
            let shown = match self.filter {
                1 => c.on,
                2 => c.multiplayer,
                _ => true,
            };
            shown && matches(&find, &[c.name, c.effect, c.level])
        });
        let ui = cx.ui;
        let io = ui.io();
        let ours = cx.focused
            && !io.want_text_input()
            && !ui.is_any_item_active()
            && !io.key_alt()
            && !io.key_shift()
            && !ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP);
        let command = io.key_super() || io.key_ctrl();
        if ours && command && ui.is_key_pressed_with_repeat(Key::D, false) {
            duplicate(cx);
        } else if ours && !command && ui.is_key_pressed_with_repeat(Key::N, false) {
            edit(cx, SkullsEdit::New);
        } else if ours && !command && ui.is_key_pressed_with_repeat(Key::Slash, false) {
            self.focus_find = true;
        }
        let mut asked = None;
        scroll(ui, "##skulls", cx.room, || {
            if all.is_empty() {
                let why = if self.filter == 1 && find.trim().is_empty() {
                    "This set is empty. Choose All to add a skull."
                } else {
                    "No skulls match. Try another word or choose All."
                };
                words_in(ui, why);
                return;
            }
            let room = ui.content_region_avail()[0] - 2.0 * space::EDGE;
            let across = ((room + GAP) / (CARD_W + GAP)).floor().max(1.0) as usize;
            if ours && !command {
                asked = navigate(ui, &all, picked, across);
            }
            let reveal = if let Some(SkullsEdit::Select(n)) = &asked {
                picked = *n;
                true
            } else {
                false
            };
            let (retail, extra) = all.split_at(all.partition_point(|c| !c.ours));
            for (words, skulls) in [("Halo 2", retail), ("Extra skulls", extra)] {
                if skulls.is_empty() {
                    continue;
                }
                things::group(ui, words, &skulls.len().to_string(), ui.content_region_avail()[0]);
                asked = asked.take().or(grid(cx, skulls, picked, across, reveal));
            }
        });
        if let Some(asked) = asked {
            edit(cx, asked);
        }
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("sets", "Skull sets", Icon::List, Place::Left), Pane::new("about", "Properties", Icon::Settings, Place::Right)]
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let room = cx.room;
        match id {
            "sets" => {
                let source = cx.app.game_setup.skulls.source.clone();
                let mut open = None;
                let hint = "Find a set";
                let tip = Tip::new(hint, "Looks through the names of saved sets");
                search(ui, "skulls-find-set", tip, hint, &mut self.find_set, room[0]);
                let find = self.find_set.to_lowercase();
                let height = (room[1] - size::SEARCH - space::ICON).max(1.0);
                scroll(ui, "##skull-sets", [room[0], height], || {
                    let sets = self.sets.get().map(Vec::as_slice).unwrap_or_default();
                    let mut package = None;
                    for (n, l) in sets.iter().enumerate() {
                        if !matches(&find, &[&l.set.name]) {
                            continue;
                        }
                        if package != Some(&l.package) {
                            package = Some(&l.package);
                            things::group(ui, package_label(&l.package), "", ui.content_region_avail()[0]);
                        }
                        let on = source.as_ref().is_some_and(|s| s.package == l.package && s.path == l.path);
                        let count = many(l.set.on.len(), "skull");
                        if saved_row(cx, &format!("skull-set-{n}"), &l.set.name, &count, (l.package.as_str(), l.path.as_str()), on) {
                            open = Some(SetupAction::OpenSkulls { package: l.package.clone(), path: l.path.clone() });
                        }
                    }
                    if sets.is_empty() {
                        none_saved(ui);
                    } else if package.is_none() {
                        words_in(ui, "No set matches that name.");
                    }
                });
                if let Some(open) = open {
                    send(cx, open);
                }
            }
            "about" => scroll(ui, "##skull-about", room, || {
                let page = &cx.app.game_setup.skulls;
                let skull = cards(&page.set).into_iter().nth(page.selected);
                self.set(cx);
                if let Some(skull) = skull {
                    self.skull(cx, &skull);
                    self.effect(cx, &skull);
                }
            }),
            _ => {}
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let right = (cx.room[0] * 0.26).clamp(96.0, 220.0);
        bar::tools(ui, "skulls-more", cx.room[0], right, |end, room| match end {
            bar::End::Left => {
                let new = Tool::new("skulls-new", Icon::New, "New", "Starts a skull set with nothing in it");
                if new.key(Bound::Own("N")).show(ui) {
                    edit(cx, SkullsEdit::New);
                }
                bar::next(ui);
                let name = "Duplicate set";
                let does = "Copies the set and its dials into a new draft. Save writes a separate file.";
                let key = Bound::Own("Cmd+D");
                let copy = Button::new("skulls-copy", name, does).icon(Icon::Duplicate).key(key);
                let wide = size::TOOL + bar::NEXT + copy.natural(ui) + bar::GAP + tabs::switch_width(ui, &SHOW);
                let hit = if room >= wide {
                    bar::centred(ui, size::button(), || copy.show(ui))
                } else {
                    Tool::new("skulls-copy", Icon::Duplicate, name, does).key(key).show(ui)
                };
                if hit {
                    duplicate(cx);
                }
                bar::gap(ui);
                if let Some(choice) = tabs::switch(ui, "skulls-show", &SHOW, self.filter) {
                    self.filter = choice;
                }
            }
            bar::End::Right => bar::centred(ui, size::SEARCH, || {
                let hint = "Find a skull";
                let tip = Tip::new(hint, "Looks through the names, effects and levels of the skulls shown").key(Bound::Own("/"));
                let find = Search { tip, ..Search::new("skulls-find", hint, room) };
                find.input(ui, &mut self.find, &mut false, std::mem::take(&mut self.focus_find), InputTextFlags::empty());
            }),
        });
    }

    fn status(&self, app: &App) -> Status {
        let on = app.game_setup.skulls.set.on.len();
        let total = content::skull_set::KEYS.len();
        let mut cells = vec![Cell { id: "on", words: format!("{on} of {total} selected"), does: "The skulls the set turns on", acts: false }];
        if let Some(place) = self.place.get() {
            cells.push(Cell { id: "place", words: place.words(), does: "Where Save writes the set", acts: true });
        }
        Status { hint: "Use the arrows to pick a skull. Space adds it to the set or takes it out.".into(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "place" {
            self.open[0] = true;
            cx.show_pane("about");
        }
    }
}
