//! The globals by what each value does
//! (docs/apps/studio/globals-editor.md, "The page"): the rows of the area
//! picked in the tree at the left ([`tree`]), and what they come to in
//! [`comes_to`]. The words, units and homes are `game_values`', and the
//! reads and writes `app::globals`'.

pub(super) mod comes_to;
pub(super) mod tree;

use dear_imgui_rs::Ui;
use game_values::areas::{self, Area as Page, Body, Home, List, Note, Row};
use game_values::difficulty::{self, FOUR, Said};
use map::FourCC;
use serde_json::{Value, json};
use tags::registry::{Hint, Kind};

use crate::app::globals::Was;
use crate::app::tag_doc::ManyWrites;
use crate::app::{Action, TagAction};
use crate::fields::row::is_angle;
use crate::fields::write_action;
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Change, Number, Shown};
use crate::ui::kit::form::{self, Property, RowHit};
use crate::ui::kit::layout::{self, Area, Dock, Len, Stick};
use crate::ui::kit::row::Row as ListRow;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{over, text};
use crate::ui::screens::effect::plain::{self, Plainly, Read, TagAsked, TagRow};
use crate::ui::screens::parts::{Run, open_tag};
use crate::ui::screens::pick::Pick;
use crate::ui::shell::Cx;
use crate::ui::tags::class;

/// The columns of a row: its name, its field and what it was.
const NAME_W: f32 = 168.0;
const FIELD_W: f32 = 208.0;
const WAS_W: f32 = 84.0;
const GAP: f32 = 8.0;
/// The table of the four difficulties.
const FOUR_NAME_W: f32 = 196.0;
const FOUR_W: f32 = 84.0;
const FOUR_GAP: f32 = 4.0;
/// The elements of a list, beside their rows.
const LIST_W: f32 = 232.0;

const DRAG: &str = "Drag to change it, Esc puts it back.";

#[derive(Default)]
pub(super) struct Values {
    pick: Pick,
    run: Run,
    /// What the row the pointer is on is.
    said: String,
}

/// One row of the page: a value and its words.
struct Line<'a> {
    home: Home,
    path: String,
    part: Option<u8>,
    name: &'a str,
    does: &'a str,
    unit: &'a str,
    bar: Option<[f32; 2]>,
    step: f64,
    places: usize,
    note: Note,
}

impl<'a> Line<'a> {
    fn of(home: Home, under: &str, row: &'a Row) -> Self {
        let Row { name, does, path, part, unit, bar, step, places, note } = *row;
        Self { home, path: format!("{under}{path}"), part, name, does, unit, bar, step, places, note }
    }

    fn id(&self) -> String {
        let part = self.part.map_or_else(String::new, |p| format!("-{p}"));
        format!("globals-{}-{}{part}", FourCC(self.home.group()), self.path)
    }
}

/// A value as the page writes it.
fn words_of(value: &Value, angle: bool, places: usize) -> String {
    match value {
        Value::Number(n) => {
            let n = n.as_f64().unwrap_or_default();
            format!("{:.places$}", if angle { n.to_degrees() } else { n })
        }
        Value::Array(list) => list.iter().map(|v| words_of(v, angle, places)).collect::<Vec<_>>().join(", "),
        Value::String(words) => words.rsplit(['\\', ':']).next().unwrap_or(words).to_owned(),
        Value::Null => "none".to_owned(),
        other => other.to_string(),
    }
}

/// `disc 2.25`, or for what a package changes everywhere, `was 2.25`.
fn was_words(was: &Was, words: &str) -> String {
    format!("{} {words}", if was.disc { "disc" } else { "was" })
}

fn change_of(was: Option<&Was>) -> Change {
    was.map_or(Change::None, |w| if w.level { Change::Level } else { Change::Everywhere })
}

impl Values {
    pub(super) fn hint(&self) -> &str {
        &self.said
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        self.run.settle(ui);
        self.said.clear();
        let page = cx.app.globals_area();
        let room = Area::here(ui, cx.room);
        if !cx.app.globals.find.trim().is_empty() {
            return room.scroll(ui, "##globals-found", |body| body.put(|_| self.found(cx)));
        }
        match page.body {
            Body::Difficulty => {
                let mut dock = Dock::new(ui, room);
                dock.top(size::BAND, |head| four_head(ui, head));
                dock.fill(|rest| rest.scroll(ui, "##globals-four", |body| body.put(|_| self.difficulty(cx))));
            }
            Body::Armour => {
                let count = cx.app.globals_count(Home::Globals, areas::DAMAGES);
                let mut dock = Dock::new(ui, room);
                dock.left(Len::Is(LIST_W), |side| {
                    side.scroll(ui, "##globals-damages", |body| {
                        body.put(|_| {
                            let names: Vec<String> = (0..count).map(|n| name_of(cx, &format!("{}[{n}]", areas::DAMAGES))).collect();
                            elements(cx, areas::DAMAGES, &names);
                        });
                    });
                });
                dock.fill(|rest| rest.scroll(ui, "##globals-armour", |body| body.put(|_| self.armour(cx, count))));
            }
            Body::Rows if page.lists.is_empty() => {
                room.scroll(ui, "##globals-page", |body| body.put(|_| self.groups(cx, page)));
            }
            Body::Rows => {
                let mut dock = Dock::new(ui, room);
                dock.left(Len::Is(LIST_W), |side| side.scroll(ui, "##globals-lists", |body| body.put(|_| self.lists(cx, page))));
                dock.fill(|rest| {
                    rest.scroll(ui, "##globals-page", |body| {
                        body.put(|_| {
                            self.groups(cx, page);
                            for list in page.lists {
                                self.element(cx, list);
                            }
                        });
                    });
                });
            }
        }
    }

    /// The heading of a group, and whether it is open.
    fn heading(&self, cx: &mut Cx<'_, '_>, id: &'static str, name: &str, folded: bool, count: usize, home: Home) -> bool {
        let ui = cx.ui;
        let before = folded == cx.app.globals.flipped.contains(id);
        let mut open = before;
        let note = if folded { count.to_string() } else { String::new() };
        let key = format!("globals-band-{id}");
        let homes = (home != Home::Globals).then(|| cx.app.globals_homes(home).ok()).flatten().unwrap_or_default();
        let mut kept = homes.into_iter().filter_map(|tag| cx.app.shown_tags().tag(tag)).map(|t| (t.group, t.name.clone()));
        let first = kept.next();
        let called = |group, path: &str| format!("{}.{}", path.rsplit('\\').next().unwrap_or(path), class_word(group));
        // Multiplayer has a Chief and an Elite, and a value here is both's.
        let others: Vec<String> = kept.map(|(group, path)| called(group, &path)).collect();
        if let Some((group, path)) = first {
            let words = called(group, &path);
            let link = format!("{key}-home");
            let does = match others.is_empty() {
                true => "Opens the tag these values are kept in".to_owned(),
                false => format!("Opens the tag these values are kept in. A change goes into {} too", others.join(" and ")),
            };
            let link = Button::new(&link, &words, &does).icon(class::icon(group)).tone(Tone::Link).beside_field();
            let room = ui.calc_text_size("Kept in")[0].ceil() + space::WORD + link.natural(ui);
            let mut hit = false;
            form::band_with(ui, &key, name, &note, &mut open, room, || {
                bar::said(ui, "Kept in");
                bar::next(ui);
                hit = bar::centred(ui, size::FIELD, || link.show(ui));
            });
            if hit {
                open_tag(cx.app, group, &path, cx.actions);
            }
        } else {
            form::band(ui, &key, name, &note, &mut open);
        }
        if open != before && !cx.app.globals.flipped.remove(id) {
            cx.app.globals.flipped.insert(id);
        }
        open
    }

    fn groups(&mut self, cx: &mut Cx<'_, '_>, page: &'static Page) {
        for group in page.groups {
            if !self.heading(cx, group.id, group.name, group.folded, group.rows.len(), group.home) {
                continue;
            }
            // Why a whole group has nothing to show: its tag is not here.
            if let Err(why) = cx.app.globals_home(group.home) {
                feedback::message(cx.ui, Level::Info, &why, cx.ui.content_region_avail()[0]);
                continue;
            }
            for row in group.rows {
                self.line(cx, &Line::of(group.home, "", row));
            }
        }
        if page.id == areas::FIRST
            && let Some(why) = cx.app.globals_falls().and_then(|f| f.now.wrong())
        {
            feedback::message(cx.ui, Level::Warning, why, cx.ui.content_region_avail()[0]);
        }
    }

    /// The elements of each list of a page, to pick one of.
    fn lists(&mut self, cx: &mut Cx<'_, '_>, page: &'static Page) {
        for list in page.lists {
            let count = cx.app.globals_count(list.home, list.path);
            let mut open = !cx.app.globals.flipped.contains(list.id);
            let before = open;
            form::band(cx.ui, &format!("globals-list-{}", list.id), list.name, &count.to_string(), &mut open);
            if open != before && !cx.app.globals.flipped.remove(list.id) {
                cx.app.globals.flipped.insert(list.id);
            }
            if open {
                let names: Vec<String> = (0..count).map(|n| cx.app.globals_title(list, n)).collect();
                elements(cx, list.id, &names);
            }
        }
    }

    /// The rows of the element picked of `list`.
    fn element(&mut self, cx: &mut Cx<'_, '_>, list: &'static List) {
        let count = cx.app.globals_count(list.home, list.path);
        if count == 0 {
            return;
        }
        let n = cx.app.globals.element.get(list.id).copied().unwrap_or(0).min(count - 1);
        let title = cx.app.globals_title(list, n);
        // The heading's own id, or two lists of one page fold as one.
        if self.heading(cx, list.path, &format!("{}: {title}", list.one), false, list.rows.len(), list.home) {
            for row in list.rows {
                self.line(cx, &Line::of(list.home, &format!("{}[{n}].", list.path), row));
            }
        }
    }

    /// What each armour takes of the kind of damage picked.
    fn armour(&mut self, cx: &mut Cx<'_, '_>, count: usize) {
        let ui = cx.ui;
        if count == 0 {
            return feedback::quiet(ui, "This level has no table of damage", [ui.content_region_avail()[0], size::MESSAGE_ROW]);
        }
        let on = cx.app.globals.element.get(areas::DAMAGES).copied().unwrap_or(0).min(count - 1);
        let damage = format!("{}[{on}]", areas::DAMAGES);
        let title = name_of(cx, &damage);
        let rows = format!("{damage}.{}", areas::ARMOURS);
        let armours = cx.app.globals_count(Home::Globals, &rows);
        if !self.heading(cx, areas::ARMOURS, &title, false, armours, Home::Globals) {
            return;
        }
        for n in 0..armours {
            let at = format!("{rows}[{n}]");
            let name = name_of(cx, &at);
            let line = Line {
                home: Home::Globals,
                path: format!("{at}.{}", areas::ARMOUR_TIMES),
                part: None,
                name: &name,
                does: "Times the damage's own harm to this armour",
                unit: "\u{d7}",
                bar: Some([0.0, 2.0]),
                step: 0.01,
                places: 2,
                note: Note::None,
            };
            self.line(cx, &line);
        }
    }

    fn difficulty(&mut self, cx: &mut Cx<'_, '_>) {
        for group in difficulty::GROUPS {
            if self.heading(cx, group.id, group.name, group.folded, group.rows.len(), Home::Globals) {
                for row in group.rows {
                    self.four(cx, row);
                }
            }
        }
    }

    /// Every row with the words searched for, under the areas they are in.
    fn found(&mut self, cx: &mut Cx<'_, '_>) {
        let words = cx.app.globals.find.trim().to_lowercase();
        let has = |text: &str| text.to_lowercase().contains(&words);
        let mut any = false;
        for area in areas::all() {
            for group in area.groups {
                let rows: Vec<&Row> = group.rows.iter().filter(|r| has(r.name) || has(r.does)).collect();
                if rows.is_empty() || cx.app.globals_home(group.home).is_err() {
                    continue;
                }
                any = true;
                let mut open = true;
                form::band(cx.ui, &format!("globals-found-{}-{}", area.id, group.id), &format!("{}: {}", area.name, group.name), "", &mut open);
                for row in rows {
                    self.line(cx, &Line::of(group.home, "", row));
                }
            }
        }
        let four: Vec<_> = difficulty::rows().filter(|r| has(r.name) || has(r.does)).collect();
        if !four.is_empty() {
            any = true;
            let mut open = true;
            form::band(cx.ui, "globals-found-difficulty", "Difficulty", "", &mut open);
            for row in four {
                self.four(cx, row);
            }
        }
        if !any {
            feedback::quiet(cx.ui, "No value by that name", [cx.ui.content_region_avail()[0], size::MESSAGE_ROW]);
        }
    }

    /// A value in a row of the page.
    fn line(&mut self, cx: &mut Cx<'_, '_>, line: &Line<'_>) {
        let ui = cx.ui;
        // A level made by hand may have none of a list.
        let Ok((tag, _, field)) = cx.app.globals_field(line.home, &line.path) else { return };
        let was = cx.app.globals_was(line.home, &line.path, line.part);
        let off = cx.app.shown_tags().refusal(tag);
        let change = change_of(was.as_ref());
        let angle = is_angle(&field);
        let now = cx.app.globals_value(line.home, &line.path, line.part).unwrap_or(Value::Null);
        let shown = words_of(&now, angle, line.places);
        let said = was.as_ref().map(|w| was_words(w, &words_of(&w.value, angle, line.places))).unwrap_or_default();
        let id = line.id();
        let tip = Tip::new(line.name, line.does).note(&line.path);
        let property = Property { id: &id, tip, change, was: &said, value: &shown, off, ..Property::default() };
        let note = self.note(cx, line, now.as_f64().map(|v| v as f32));
        let mut hit = RowHit::default();
        let mut to: Option<Result<f32, Value>> = None;
        let width = ui.content_region_avail()[0];
        let height = size::form_row();
        let (from, until) = Area::here(ui, [width, height]).corners();
        let number = line.part.is_some() || matches!(field.kind, Kind::Float { count: 1, .. } | Kind::Int { count: 1, .. });
        layout::across(ui, [width, height], &[Len::Is(NAME_W), Len::Is(FIELD_W), Len::REST, Len::Is(WAS_W)], GAP, |n, slot| match n {
            0 => _ = property.lead(ui, slot.width(), &mut hit),
            1 => {
                _ = slot.stick(Stick::Left, [slot.width(), size::field()]).draw(ui, |area| {
                    let wide = area.width();
                    let field_id = format!("{id}-field");
                    if number && let Some(v) = now.as_f64() {
                        let mut v = if angle { (v as f32).to_degrees() } else { v as f32 };
                        let control = Number::new(&field_id, tip, wide).step(line.step as f32, line.places).unit(line.unit).change(change).off(off);
                        if control.show_meter(ui, &mut v, line.bar) {
                            to = Some(Ok(if angle { v.to_radians() } else { v }));
                        }
                    } else {
                        to = self.other(cx, line, &Plainly { id: &field_id, tip, choices: &[], angle, colour: matches!(field.kind, Kind::Float { count: 3, hint: Hint::Colour }), change, off }, &field.kind, tag, &shown, wide).map(Err);
                    }
                });
            }
            2 => words(ui, slot, t::DIM, &note),
            _ => property.was_at_end(ui, slot.width(), &said, &mut hit),
        });
        if over(ui, from, until) {
            let how = if number { DRAG } else { "" };
            self.said = format!("{}. {}. {how}", line.name, line.does).trim_end().to_owned();
        }
        match to {
            Some(Ok(value)) => self.write(cx, line, value),
            Some(Err(value)) => write_value(cx, line, &value),
            None if hit.reset => back(cx, line.home, &line.path, line.part),
            None => {}
        }
    }

    /// What a row says after its field.
    fn note(&self, cx: &Cx<'_, '_>, line: &Line<'_>, value: Option<f32>) -> String {
        if line.home == Home::Globals && line.path == "falling_damage[0].falling_damage" {
            let damage = cx.app.globals_falls().map(|f| f.now.damage);
            return damage.map_or_else(String::new, |[low, high]| format!("{low:.0} to {high:.0}"));
        }
        let top = if let Note::FullSpeedIn(path) = line.note { cx.app.globals_number(line.home, path, None) } else { None };
        value.map(|v| line.note.told(line.does, v, top)).unwrap_or_default()
    }

    /// A tag, a choice, options, a colour or several numbers: the value it
    /// was changed to.
    #[allow(clippy::too_many_arguments)]
    fn other(&mut self, cx: &mut Cx<'_, '_>, line: &Line<'_>, field: &Plainly<'_>, kind: &Kind, tag: map::TagId, shown: &str, wide: f32) -> Option<Value> {
        let ui = cx.ui;
        match plain::read(cx.app.shown_tags(), tag, &line.path) {
            Some((_, Read::Tag(groups, now))) => {
                let row = TagRow { id: field.id, tip: field.tip, now: &now, groups: &groups, path: &line.path, off: field.off, ask: false };
                match row.control(cx, wide, field.change, &mut self.pick)? {
                    TagAsked::To(group, path) => Some(json!(format!("{group}:{path}"))),
                    TagAsked::Clear => Some(Value::Null),
                    TagAsked::Reset => None,
                }
            }
            Some((_, Read::Plain(value))) => {
                let names: Vec<String> = match kind {
                    Kind::Enum { values, .. } => values.iter().map(|v| plain::said(v)).collect(),
                    Kind::Flags { bits, bytes } => {
                        (0..usize::from(*bytes) * 8).map(|n| bits.get(n).filter(|b| *b != "_").map_or_else(String::new, |b| plain::said(b))).collect()
                    }
                    _ => Vec::new(),
                };
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                plain::field(ui, &Plainly { choices: &names, ..*field }, &value, wide).map(|to| plain::to_json(&to))
            }
            // A name out of the map's own list: All fields has its picker.
            None => {
                Shown { change: field.change, ..Shown::new(field.id, field.tip.note("All fields changes it"), shown, wide) }.show(ui);
                None
            }
        }
    }

    /// Write a number, a fall's speed with its drop.
    fn write(&mut self, cx: &mut Cx<'_, '_>, line: &Line<'_>, value: f32) {
        match cx.app.globals_writes(line.home, &line.path, line.part, value) {
            Ok(mut writes) if writes.len() == 1 => {
                let w = writes.remove(0);
                cx.actions.push(write_action(w.tag, w.address, w.bytes, line.name));
            }
            Ok(writes) => {
                let Some(run) = self.run.typed() else { return };
                let writes = writes.into_iter().map(|w| (w.tag, w.address, w.bytes)).collect();
                cx.actions.push(Action::Tag(TagAction::WriteMany(ManyWrites { label: line.name.to_owned(), run, writes })));
            }
            Err(why) => cx.app.error(why),
        }
    }

    /// A row of the table of the four difficulties.
    fn four(&mut self, cx: &mut Cx<'_, '_>, row: &'static difficulty::Row) {
        let ui = cx.ui;
        let Some(four) = cx.app.globals_four(row) else { return };
        let was: [Option<Was>; 4] = std::array::from_fn(|n| cx.app.globals_was(Home::Globals, &row.path(n), None));
        let off = cx.app.globals_tag().ok().and_then(|tag| cx.app.shown_tags().refusal(tag));
        let change = was.iter().flatten().map(|w| change_of(Some(w))).next().unwrap_or(Change::None);
        let id = format!("globals-four-{}", row.field);
        let tip = Tip::new(row.name, row.of);
        let property = Property { id: &id, tip, change, off, selected: cx.app.globals.row == Some(row.field), ..Property::default() };
        let end = difficulty::bar_end(four);
        let (times, unit, places) = match row.said {
            Said::Times => (1.0, "\u{d7}", 2),
            Said::Percent => (100.0, "%", 0),
        };
        let cells = [Len::Is(FOUR_NAME_W), Len::Is(FOUR_W), Len::Is(FOUR_W), Len::Is(FOUR_W), Len::Is(FOUR_W), Len::REST];
        let width = ui.content_region_avail()[0];
        let height = size::form_row();
        let (from, until) = Area::here(ui, [width, height]).corners();
        let mut hit = RowHit::default();
        let (mut to, mut put_back, mut on) = (None, None, None);
        layout::across(ui, [width, height], &cells, FOUR_GAP, |n, slot| match n {
            0 => _ = property.lead(ui, slot.width(), &mut hit),
            5 => {
                // What each changed cell was, then what the row does.
                let mut dock = Dock::new(ui, slot);
                let several = was.iter().flatten().count() > 1;
                for (n, was) in was.iter().enumerate() {
                    let Some(was) = was else { continue };
                    let mut said = was_words(was, row.shown(was.value.as_f64().unwrap_or_default() as f32).trim_end_matches('\u{d7}'));
                    if several {
                        said = format!("{} {said}", FOUR[n].0);
                    }
                    let id = format!("{id}-{n}");
                    let cell = Property { id: &id, tip, change: change_of(Some(was)), off, ..Property::default() };
                    let mut hit = RowHit::default();
                    let wide = ui.calc_text_size(&said)[0].ceil() + space::FIELD;
                    dock.left(Len::Is(wide), |area| cell.was_at_end(ui, area.width(), &said, &mut hit));
                    if hit.reset {
                        put_back = Some(n);
                    }
                }
                dock.gap(space::ICON);
                words(ui, dock.rest(), t::DIM, row.does);
            }
            n => {
                let n = n - 1;
                _ = slot.stick(Stick::Left, [slot.width(), size::field()]).draw(ui, |area| {
                    let id = format!("{id}-{}", FOUR[n].1);
                    let name = format!("{}, {}", row.name, FOUR[n].0.to_lowercase());
                    let tip = Tip::new(&name, row.of);
                    let mut v = four[n] * times;
                    let cell = Number::new(&id, tip, area.width()).step(0.01 * times, places).unit(unit).change(change_of(was[n].as_ref())).off(off);
                    if cell.show_meter(ui, &mut v, end.map(|end| [0.0, end * times])) {
                        to = Some((n, v / times));
                    }
                    let (a, b) = area.corners();
                    if over(ui, a, b) {
                        on = Some(format!("{name}. {}. {DRAG}", row.told(four[n])));
                    }
                });
            }
        });
        if over(ui, from, until) {
            self.said = on.unwrap_or_else(|| format!("{}. {}.", row.name, if row.does.is_empty() { row.of } else { row.does }));
        }
        if hit.selected || to.is_some() {
            cx.app.globals.row = Some(row.field);
        }
        if let Some((n, value)) = to {
            match cx.app.globals_writes(Home::Globals, &row.path(n), None, value) {
                Ok(writes) => {
                    let name = format!("{}, {}", row.name, FOUR[n].0.to_lowercase());
                    cx.actions.extend(writes.into_iter().map(|w| write_action(w.tag, w.address, w.bytes, &name)));
                }
                Err(why) => cx.app.error(why),
            }
        } else if let Some(n) = put_back {
            back(cx, Home::Globals, &row.path(n), None);
        }
    }
}

/// The word a kind of tag is known by after a dot: `biped`.
fn class_word(group: FourCC) -> &'static str {
    match &group.0 {
        b"bipd" => "biped",
        b"hlmt" => "model",
        b"jpt!" => "damage",
        b"mulg" => "multiplayer",
        _ => "globals",
    }
}

fn name_of(cx: &Cx<'_, '_>, at: &str) -> String {
    let value = cx.app.globals_value(Home::Globals, &format!("{at}.{}", areas::DAMAGE_NAME), None);
    let name = value.ok().and_then(|v| v.as_str().map(|s| plain::said(s))).unwrap_or_default();
    if name.is_empty() { "No name".to_owned() } else { name }
}

/// The elements of the list `id`, one of which is picked.
fn elements(cx: &mut Cx<'_, '_>, id: &'static str, names: &[String]) {
    let on = cx.app.globals.element.get(id).copied().unwrap_or(0).min(names.len().saturating_sub(1));
    for (n, name) in names.iter().enumerate() {
        let key = format!("globals-element-{id}-{n}");
        let hit = ListRow::new(&key, name).selected(n == on, cx.focused).does("Shows its values").show(cx.ui);
        if hit.clicked || hit.opened {
            cx.app.globals.element.insert(id, n);
        }
    }
}

fn words(ui: &Ui, area: Area, ink: [f32; 4], words: &str) {
    let ([x, y], _) = area.corners();
    text(ui, &theme::paint(), x, y, area.height(), area.width(), ink, words);
}

fn four_head(ui: &Ui, head: Area) {
    let cells = [Len::Is(FOUR_NAME_W), Len::Is(FOUR_W), Len::Is(FOUR_W), Len::Is(FOUR_W), Len::Is(FOUR_W), Len::REST];
    let area = head.paint(t::WINDOW);
    layout::across(ui, area.size(), &cells, FOUR_GAP, |n, slot| match n {
        0 => {}
        5 => words(ui, slot, t::DIM, "What it does"),
        n => words(ui, slot, t::TEXT, FOUR[n - 1].0),
    });
}

fn write_value(cx: &mut Cx<'_, '_>, line: &Line<'_>, value: &Value) {
    if let Err(why) = cx.app.globals_set(line.home, &line.path, line.part, value) {
        cx.app.error(why);
    }
}

fn back(cx: &mut Cx<'_, '_>, home: Home, path: &str, part: Option<u8>) {
    if let Err(why) = cx.app.globals_back(home, path, part) {
        cx.app.error(why);
    }
}

/// The page's name in the bar: `Globals`, then the area.
pub(super) fn crumbs(cx: &mut Cx<'_, '_>, area: Area) {
    let ui = cx.ui;
    let page = cx.app.globals_area();
    let first = Button::new("globals-home", "Globals", "Goes to the first page of the globals").tone(Tone::Link).beside_field();
    let mut dock = Dock::new(ui, area);
    let hit = dock.left(Len::Is(first.natural(ui)), |_| bar::centred(ui, size::FIELD, || first.show(ui))).unwrap_or_default();
    dock.gap(space::ICON);
    let name = format!("\u{203a}  {}", page.name);
    words(ui, dock.rest(), t::TEXT, &name);
    if hit {
        cx.app.globals.area = None;
        cx.app.globals.find.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_values::areas::FALL_HURTS;

    #[test]
    fn a_value_is_said_with_its_places_and_its_angle_in_degrees() {
        assert_eq!(words_of(&json!(2.25), false, 2), "2.25");
        assert_eq!(words_of(&json!(std::f64::consts::PI), true, 0), "180");
        assert_eq!(words_of(&json!("jpt!:globals\\falling"), false, 2), "falling");
        assert_eq!(words_of(&json!([1.0, 2.0]), false, 1), "1.0, 2.0");
    }

    #[test]
    fn what_it_was_names_the_disc_only_when_it_is_the_discs() {
        let was = Was { level: true, disc: true, value: json!(2.25) };
        assert_eq!(was_words(&was, "2.25"), "disc 2.25");
        assert_eq!(was_words(&Was { disc: false, ..was.clone() }, "2.25"), "was 2.25");
        assert_eq!(change_of(Some(&was)), Change::Level);
        assert_eq!(change_of(None), Change::None);
    }

    #[test]
    fn the_two_speeds_of_a_fall_are_two_rows() {
        let page = areas::by_id(areas::FIRST).unwrap();
        let ids: Vec<String> = page.groups.iter().flat_map(|g| g.rows.iter().map(|r| Line::of(g.home, "", r).id())).collect();
        let mut one = ids.clone();
        one.sort();
        one.dedup();
        assert_eq!(one.len(), ids.len(), "every row has an id of its own");
        assert!(ids.iter().any(|id| id.contains(FALL_HURTS) && id.ends_with("-1")));
    }
}
