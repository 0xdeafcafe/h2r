//! The picked skull and set membership are independent.

use content::skull_set::{Dial, MAX_NAME, RETAIL, dials};
use dear_imgui_rs::{Key, TextureId};
use crate::app::game_setup::{LevelsFrom, campaign::Pickable};
use crate::app::shortcuts::{Context, Run};
use crate::ui::kit::{bar, feedback, field, menu, tabs};
use crate::ui::kit::coin::{Coin, SET_COIN, set_miniatures};
use crate::ui::kit::skull_art::Art;
use crate::ui::kit::tokens::size;
use crate::ui::kit::tips::Bound;

use super::{Destination, Kept, Question, many, packages_read, property, saves, send};
use crate::app::game_setup::skulls::{Card as Skull, Listed, SkullsEdit, cards};
use crate::app::game_setup::{Saved, SetupAction};
use crate::app::shell::Page;
use crate::app::{App, Doc};
use crate::ui::kit::button::{Button, Tool, tick};
use crate::ui::kit::card::{Card, PicturedChoice, Shot};
use crate::ui::kit::field::{Change, Number, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::touch::still;
use crate::ui::screens::parts::{button, fact, opens, words_in};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const FILTERS: [(&str, &str); 3] = [
    ("All", "Every skull"),
    ("In this set", "Only the skulls in the open set"),
    ("Multiplayer", "Skulls allowed in a multiplayer game"),
];

fn edit(cx: &mut Cx<'_, '_>, edit: SkullsEdit) {
    send(cx, SetupAction::Skulls(edit));
}

pub(in crate::ui) struct Skulls {
    sets: Kept<Vec<Listed>>,
    art: Art,
    levels: Option<(LevelsFrom, Vec<Pickable>)>,
    find: String,
    find_set: String,
    filter: usize,
    place: Kept<Destination>,
    /// The name or a dial is being written: one undo step until nobody is
    /// in it.
    writing: bool,
    /// Why what is typed can't be the name.
    wrong: Option<String>,
    /// The bands that are open: the set, the skull, its effect, where it is,
    /// the others in the set, then the game's skulls and ours.
    open: [bool; 7],
}

impl Default for Skulls {
    fn default() -> Self {
        Self { art: Art::default(), levels: None, find: String::new(), find_set: String::new(), filter: 0, sets: Kept::default(), place: Kept::default(), writing: false, wrong: None, open: [true; 7] }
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
        let from = cx.app.campaign_levels_from();
        if self.levels.as_ref().is_none_or(|(was, _)| *was != from) {
            self.levels = Some((from, cx.app.campaign_levels()));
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
    fn set(&mut self, cx: &mut Cx<'_, '_>, all: &[Skull]) {
        let ui = cx.ui;
        let gold = all.iter().filter(|s| s.on && s.gold).count();
        let silver = all.iter().filter(|s| s.on && !s.gold).count();
        if !opens(ui, "skulls-set", "Skull set", "", &mut self.open[0]) {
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
        let tiers = format!("{gold} gold, {silver} silver");
        fact(ui, "skull-set-difficulty", "Difficulty", "The gold and silver skulls in this set", &tiers);
        let wrong = self.wrong.clone().or_else(|| set.validate().err().map(|e| e.0));
        saves(cx, "skulls-save", Saved::Skulls, self.place.get(), wrong.as_deref());
    }

    /// The skull picked: whether the set has it, and what it does.
    fn skull(&mut self, cx: &mut Cx<'_, '_>, skull: &Skull) {
        let ui = cx.ui;
        if !opens(ui, "skulls-one", skull.name, "", &mut self.open[1]) {
            return;
        }
        let tip = Tip::new("In this set", "Turns the skull on in a game that plays the set");
        let mut on = skull.on;
        let mut hit = false;
        property("skull-on", tip).show(ui, |_, _| hit = tick(ui, "skull-on", &tip, &mut on, None));
        if hit {
            edit(cx, SkullsEdit::Switch { index: skull.index, on });
        }
        let tier = if skull.gold { "Gold · Harder" } else { "Silver · For fun" };
        fact(ui, "skull-tier", "Kind", "Gold skulls make the game harder, silver ones are for fun", tier);
        words_in(ui, skull.effect);
        let multiplayer = if skull.multiplayer { "Available" } else { "Unavailable" };
        fact(ui, "skull-multiplayer", "Multiplayer", "Whether a game type may turn it on", multiplayer);
        if skull.level.is_empty() { return; }
        if !opens(ui, "skulls-where", "Where to find it", "", &mut self.open[3]) {
            return;
        }
        let difficulty = if skull.legendary { "Legendary" } else { "Any difficulty" };
        let level = self.levels.as_ref().and_then(|(_, list)| list.iter().find(|l| l.game == "halo2" && l.name.eq_ignore_ascii_case(skull.level)));
        let photo = level.and_then(|level| super::missions::picture(cx, &level.game, &level.map));
        let why = level.and_then(|level| level.state.why()).or_else(|| cx.app.test_level_off().map(str::to_owned));
        let off = why.as_deref().or(level.is_none().then_some("The mission's level is unavailable"));
        let tip = Tip::new(skull.level, "Open this mission in the level editor");
        let mut open = false;
        if photo.is_some() {
            let shot = Shot { id: "skull-level-picture", tip, note: difficulty, picture: photo, icon: Icon::Level, off };
            let width = ui.content_region_avail()[0];
            open = shot.alone(ui, [width, width.min(size::SKULL_MISSION_PICTURE)]).clicked;
        }
        property("skull-mission", Tip::new("Mission", tip.does)).show(ui, |w, _| {
            let link = Button::new("skull-level", skull.level, tip.does).tone(crate::ui::kit::button::Tone::Link).off(off);
            open |= link.width(link.natural(ui).min(w)).show(ui);
        });
        if open && let Some(level) = level {
            cx.app.show_mission_level(&level.map, cx.actions);
        }
        fact(ui, "skull-level-difficulty", "Difficulty", "The difficulty needed to find this skull", difficulty);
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
            edit(cx, SkullsEdit::Defaults(skull.key));
            return;
        }
        for (key, value) in to {
            edit(cx, SkullsEdit::Dial { skull: skull.key.to_owned(), key: key.to_owned(), value });
        }
    }
}

fn grid(cx: &mut Cx<'_, '_>, art: &mut Art, skulls: &[&Skull], picked: usize, width: f32, (columns, height, bottom): (usize, f32, f32)) -> Option<SkullsEdit> {
    let ui = cx.ui;
    let least = (width / columns as f32).max(size::FORM_INLINE_MIN);
    let mut asked = None;
    layout::tiles(ui, width, [least, height], 0.0, skulls.len(), |n, cell| {
        let skull = skulls[n];
        let id = format!("skull-card-{}", skull.key);
        let selected = picked == skull.index;
        let coin = Coin {
            id: &id, tip: Tip::new(skull.name, skull.effect), member: skull.on, selected,
            art: art.get(cx, skull.index),
        };
        let pad = Pad { bottom, ..Default::default() };
        cell.pad(pad).draw(ui, |room| {
            let (hit, mut change) = coin.gallery(ui, room.size());
            if let Some(_menu) = menu::context(ui, &id, &hit) {
                change |= menu::MenuRow::new("skull-toggle", if skull.on { "Remove from set" } else { "Add to set" })
                    .does(skull.effect).key(Bound::Focused("Space")).show(ui);
            }
            if change {
                asked = Some(SkullsEdit::Switch { index: skull.index, on: !skull.on });
            } else if hit.clicked || hit.focused && !selected {
                asked = Some(SkullsEdit::Select(skull.index));
            }
        });
    });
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
        let (all, picked) = (cards(&page.set), page.selected);
        crate::ui::interact::offer_keys(cx.ui, Context::Skulls, |_, run| matches!(run, Run::Panel));
        let find = self.find.trim().to_lowercase();
        let filter = self.filter;
        let visible = |s: &&Skull| (match filter { 1 => s.on, 2 => s.multiplayer, _ => true })
            && find.split_whitespace().all(|word| [s.name, s.level, s.effect].iter().any(|v| v.to_lowercase().contains(word)));
        let mut asked = None;
        let ui = cx.ui;
        let room = cx.room;
        Area::here(ui, room).scroll(ui, "##skulls", |column| {
            let (retail, ours) = all.split_at(RETAIL.min(all.len()));
            let mut found = false;
            let groups = [
                ("Halo 2", retail, 5, size::SCREEN_STRIP[0], space::FIELD),
                ("Extra skulls", ours, 6, size::LIST_SIDE_MIN, 0.0),
            ];
            for (n, (words, skulls, cols, height, bottom)) in groups.into_iter().enumerate() {
                let shown: Vec<_> = skulls.iter().filter(visible).collect();
                if shown.is_empty() { continue; }
                found = true;
                if !column.put(|_| opens(ui, &format!("skulls-group-{n}"), words, &shown.len().to_string(), &mut self.open[5 + n])) {
                    continue;
                }
                column.inset(Pad::sides(space::EDGE, space::ICON), |column| {
                    let picked_edit = column.put(|width| grid(cx, &mut self.art, &shown, picked, width, (cols, height, bottom)));
                    asked = picked_edit.or(asked.take());
                });
            }
            if !found {
                let (title, hint) = if filter == 1 && find.is_empty() {
                    ("This set is empty", "Pick a skull and press Space to add it to the set.")
                } else {
                    ("No matching skulls", "Try a name, effect or mission.")
                };
                let reset = ("Show all skulls", "Clear the search and show every skull");
                if column.put(|width| feedback::empty(ui, "skull-reset", Icon::Search, title, hint, Some(reset), [width, room[1]])) {
                    self.find.clear();
                    self.filter = 0;
                }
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
                let mut dock = Dock::new(ui, Area::here(ui, room));
                dock.gap(space::EDGE);
                dock.search(|bar| {
                    field::search(ui, "set-find", Tip::new("Find a set", "Searches saved set names"), "Find a set", &mut self.find_set, bar.width());
                });
                let find = self.find_set.trim().to_lowercase();
                let list = dock.rest();
                list.scroll(ui, "##skull-sets", |column| {
                    let sets = self.sets.get().map(Vec::as_slice).unwrap_or_default();
                    if sets.is_empty() {
                        feedback::empty(ui, "skull-unsaved", Icon::Save, "No saved sets",
                            "Add the skulls you want, name the set in Properties and choose File > Save.", None, list.size());
                        return;
                    }
                    if !sets.iter().any(|l| l.set.name.to_lowercase().contains(&find)) {
                        if feedback::empty(ui, "skull-sets-reset", Icon::Search, "No matching sets", "",
                            Some(("Show all sets", "Clear the set search")), list.size())
                        {
                            self.find_set.clear();
                        }
                        return;
                    }
                    for (n, l) in sets.iter().enumerate() {
                        if !l.set.name.to_lowercase().contains(&find) { continue; }
                        let on = source.as_ref().is_some_and(|s| s.package == l.package && s.path == l.path);
                        let count = many(l.set.on.len(), "skull");
                        let pics: Vec<TextureId> = cards(&l.set).into_iter().filter(|s| s.on)
                            .filter_map(|s| self.art.get(cx, s.index)).collect();
                        let help = format!("{count} in {}", l.package);
                        let id = format!("skull-set-{n}");
                        let number = l.set.on.len().to_string();
                        let pitch = size::BODY_LINE + SET_COIN + space::FIELD + 2.0 * space::EDGE;
                        let hit = column.band(pitch, |set| {
                            if on {
                                set.paint(if cx.focused { t::SELECTED } else { t::SELECTED_IDLE });
                            }
                            let rows = set.pad(Pad::sides(0.0, space::EDGE)).rows(
                                &[Len::Is(size::BODY_LINE), Len::Is(SET_COIN)], space::FIELD,
                            );
                            let title = rows[0].draw(ui, |room| {
                                Row::new(&id, &l.set.name).list().pitch(size::BODY_LINE)
                                    .note(&number).does(&help).selected(on, cx.focused).show_width(ui, room.width())
                            });
                            if !pics.is_empty() {
                                rows[1].draw(ui, |members| still(ui, &format!("##{id}-members"), members.size(), || {
                                    let body = Area::here(ui, members.size()).pad(Pad::sides(space::EDGE, 0.0));
                                    set_miniatures(ui, body.corners().0, body.size(), &pics);
                                }));
                            }
                            title
                        }).flatten();
                        if !on && hit.is_some_and(|hit| hit.clicked || hit.opened) {
                            open = Some(SetupAction::OpenSkulls { package: l.package.clone(), path: l.path.clone() });
                        }
                    }
                });
                if let Some(open) = open {
                    send(cx, open);
                }
            }
            "about" => Area::here(ui, room).scroll(ui, "##skull-about", |_| {
                let page = &cx.app.game_setup.skulls;
                let all = cards(&page.set);
                let picked = page.selected;
                self.set(cx, &all);
                if let Some(skull) = all.get(picked) {
                    self.skull(cx, skull);
                    self.effect(cx, skull);
                }
                let mut others: Vec<_> = all.iter().filter(|s| s.on && s.index != picked).collect();
                if !others.is_empty() && !opens(ui, "skulls-others", "Also in this set", &others.len().to_string(), &mut self.open[4]) {
                    others.clear();
                }
                for other in others {
                    let id = format!("skull-member-{}", other.key);
                    let art = self.art.get(cx, other.index);
                    let card = Card {
                        id: &id, tip: Tip::new(other.name, "Select this skull").note(other.effect).picture(art),
                        note: other.effect, picture: art, icon: Icon::Skull, selected: false, off: None,
                    };
                    let format = PicturedChoice::SkullSetMember;
                    let room = [ui.content_region_avail()[0], format.height()];
                    let hit = card.pictured(ui, room, format, art.map(|texture| (texture, [1; 2])));
                    if hit.clicked {
                        edit(cx, SkullsEdit::Select(other.index));
                    }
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
        let io = ui.io();
        let keys = !io.want_text_input() && !ui.is_any_item_active() && !io.key_shift() && !io.key_alt()
            && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP);
        let cmd = io.key_ctrl() || io.key_super();
        let find_w = (cx.room[0] * 0.26).min(size::SCREEN_STRIP[1]);
        bar::tools(ui, "skulls-tools-more", cx.room[0], find_w, |end, _| match end {
            bar::End::Left => {
                let new = Tool::new("skulls-new", Icon::Add, "New set", "Starts an empty skull set").key(Bound::Panel("Start an empty skull set"));
                if new.show(ui) || keys && !cmd && ui.is_key_pressed_with_repeat(Key::N, false) {
                    edit(cx, SkullsEdit::New);
                }
                bar::next(ui);
                let copy = Button::new("skulls-copy", "Duplicate set…", "Copies the set and its effects under a free name")
                    .item_label("##skulls-copy").key(Bound::Panel("Duplicate the skull set"));
                if bar::centred(ui, size::button(), || copy.show(ui)) || keys && cmd && ui.is_key_pressed_with_repeat(Key::D, false) {
                    send(cx, SetupAction::DuplicateSkulls);
                }
                bar::gap(ui);
                if let Some(index) = tabs::switch(ui, "skull-filter", &FILTERS, self.filter) {
                    self.filter = index;
                }
            }
            bar::End::Right => {
                field::search(ui, "skull-find", Tip::new("Find a skull", "Searches names, effects and missions"), "Find a skull", &mut self.find, find_w);
            }
        });
    }

    fn status(&self, app: &App) -> Status {
        let on = app.game_setup.skulls.set.on.len();
        let cells = vec![Cell { id: "place", words: format!("{on} of {} selected", content::skull_set::KEYS.len()),
            does: "Show the set and where it saves in Properties", acts: true }];
        Status { hint: "Use the arrows to pick a skull. Space adds it to the set or takes it out.".into(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "place" {
            self.open[0] = true;
            cx.show_pane("about");
        }
    }
}
