//! A thing with no model yet (docs/apps/studio/design/model.md, "States"):
//! the ways to start one where the picture will be, what it still needs in
//! Properties, and what the other panes say until then. Starting one is
//! `app::model_view::blank`.

use dear_imgui_rs::{Key, Ui};
use map::{FourCC, TagId};

use super::parts::{find, property, short, words_in};
use crate::app::edit_lines::tag_ref;
use crate::ui::tags::class;
use super::side::names_tag;
use super::{Desk, bring, build, free};
use crate::app::model_view::blank::{Need, What};
use crate::app::{Action, App, kinds};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::card::{CHOICE, Card};
use crate::ui::kit::field::{Combo, TextField};
use crate::ui::kit::form::band;
use crate::ui::kit::grid::{Cell, Cells, Grid, Heading};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Column, Len, Pad, Stick};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words;
use crate::ui::screens::pick::Pick;
use crate::ui::shell::Cx;

/// The list of what it can start from.
const LIST: &str = "##model-start-list";

/// What the status bar says meanwhile.
pub(super) const HINT: &str = "Return brings in a model. Tab to choose another way to start.";
pub(super) const CELL: &str = "Nothing to draw yet";
/// What a model that is brought in or built here gets with its shape.
const MADE: &str = "Made from the shape in one go";
/// Why its name and its kind stay.
const NAME_OFF: &str = "The level and the package know it by this name. New from this, on its tab, makes a copy with another";
const KIND_OFF: &str = "What it is was chosen when it was made. To make another kind of thing, start from one of that kind";

#[derive(Default)]
pub(super) struct Blank {
    pick: Pick,
    build: build::Build,
    folded: bool,
    typed: String,
    /// The headings of the empty Looks table.
    heads: Cells,
}

/// A tag's last name as words: `supply cart`.
fn called(app: &App, tag: TagId) -> String {
    app.shown_tags().tag(tag).map(|t| short(&t.name).replace('_', " ")).unwrap_or_default()
}

/// The icon and the words of something it needs, and what is said of it
/// without.
fn words_of(what: What) -> (Icon, &'static str, &'static str) {
    match what {
        What::Shape => (Icon::Mesh, "A shape", "Nothing to draw yet"),
        What::Shots => (Icon::Collide, "Something to bump into", "Shots pass through"),
        What::Moves => (Icon::Move, "Something to move by", "It stays where it is put"),
        What::Clips => (Icon::Film, "Clips", "It plays none"),
        What::Seats => (Icon::Players, "A place to sit", "Nobody can get in"),
    }
}

/// What is said of something it has. `from` is the thing it was taken from
/// and still has as that does.
fn has_words(need: &Need, from: Option<&str>) -> String {
    let words = match (&need.has, need.what) {
        (Some(n), What::Seats) if n == "1" => "1 seat".to_owned(),
        (Some(n), What::Seats) => format!("{n} seats"),
        (Some(_), _) if from.is_some() => String::new(),
        (Some(tag), _) => format!("Uses {}", short(tag)),
        (None, What::Moves) if from.is_some() => return format!("Drives like the {}", from.unwrap_or_default()),
        (None, what) => return words_of(what).2.to_owned(),
    };
    match from {
        Some(from) if words.is_empty() => format!("Taken from the {from}"),
        Some(from) => format!("Taken from the {from}, {words}"),
        None => words,
    }
}

impl Blank {
    /// The ways to start one, in the middle of the picture's place.
    pub(super) fn document(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, tag: TagId) {
        if bring::shows(cx.app, tag) {
            return bring::draw(cx, desk, tag);
        }
        if build::shows(cx.app, tag) {
            return self.build.document(cx, desk);
        }
        let ui = cx.ui;
        let off = cx.app.no_model_start(tag);
        let no_file = cx.app.mesh_refusal(tag);
        let no_build = no_file.as_deref().or(build::REFUSAL);
        let missing = crate::app::model_view::blank::NO_MODEL_MAKER;
        let starts = [
            ("model-start-file", Icon::Download, "Bring in a model", "GLB, GLTF or OBJ, or drop it here", "Shows its size and any changes before it is taken", no_file.as_deref()),
            ("model-start-game", Icon::Vehicle, "Start from one in the game", "Copies its parts, looks, bones and damage", "Opens a list of what is on this level, to take the model of one", off.as_deref()),
            ("model-start-build", Icon::Crate, "Build it here", "Starts with a box, 1 unit across", "Puts boxes, outlines you draw and pull up, and parts of the game's own models together, then goes to Shape", no_build),
            ("model-start-words", Icon::Star, "Have one made", "From words, or from a picture of your own", missing, Some(missing)),
        ];
        let gap = space::word();
        let tall = size::BODY_LINE + space::icon() + (CHOICE + gap) * starts.len() as f32;
        let picture = Area::here(ui, cx.room).paint(t::THUMB);
        let stack = picture.inset(Stick::Centre, [size::MODEL_START, tall], Pad::sides(space::edge(), 0.0));
        let head = format!("What does the {} look like?", called(cx.app, tag));
        let enter = cx.focused && free(ui) && !ui.is_any_item_focused() && !ui.is_any_item_active()
            && [Key::Enter, Key::KeypadEnter].into_iter().any(|key| ui.is_key_pressed_with_repeat(key, false));
        let cards = |column: &mut Column<'_>| {
            column.gap(gap);
            column.band(size::BODY_LINE, |heading| {
                let _bold = words::push_bold(ui);
                words::body(ui, words::fit(ui, &head, heading.width()));
            });
            column.space(space::icon());
            for (id, icon, name, note, does, off) in starts {
                column.band(CHOICE, |area| {
                    let selected = id == "model-start-file";
                    let card = Card { id, tip: Tip::new(name, does), note, picture: None, icon, selected, off };
                    let hit = card.choice(ui, area.width());
                    if off.is_none() && (hit.clicked || hit.return_pressed(ui) || (selected && enter)) {
                        match id {
                            "model-start-file" => bring::begin(cx, desk, tag),
                            "model-start-build" => self.build.begin(cx, desk, tag),
                            "model-start-game" => self.pick.open(ui, LIST),
                            _ => {}
                        }
                    }
                });
            }
            self.picked(cx, desk, tag);
        };
        if stack.height() < tall {
            stack.scroll(ui, "##model-start-scroll", cards);
        } else {
            stack.draw(ui, |area| layout::column_wide(ui, area.width(), cards));
        }
    }

    /// The list while it is open, and starting from what is picked in it.
    fn picked(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, tag: TagId) {
        let doc = cx.app.shown_tags();
        let Some(group) = doc.tag(tag).map(|t| t.group) else { return };
        // Its own kind before the models by themselves.
        let groups = [group, FourCC(*b"hlmt")];
        let Some(path) = self.pick.show(cx.ui, doc, LIST, &groups, "") else { return };
        let from = groups.iter().find_map(|g| doc.tags().iter().find(|t| t.group == *g && t.name.eq_ignore_ascii_case(&path)).map(|t| t.id));
        let Some(from) = from else { return };
        let theirs = called(cx.app, from);
        match cx.app.start_model(tag, from) {
            Ok((_, copied)) => {
                (desk.refused, desk.brought) = (None, true);
                cx.app.info(if copied {
                    format!("It has a copy of the {theirs}'s model, which is its own to change")
                } else {
                    format!("It has the {theirs}'s model. A change to that changes both")
                });
            }
            Err(why) => desk.said(cx.app, &why),
        }
    }

    /// Properties: what it is, and what it still needs.
    pub(super) fn side(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, tag: TagId) {
        let ui = cx.ui;
        let Some((name, group)) = cx.app.shown_tags().tag(tag).map(|t| (t.name.clone(), t.group)) else { return };
        let tip = Tip::new("Name", &name);
        property(ui, "blank-identity", tip, "", Some(NAME_OFF), |w| {
            TextField::new("blank-name", tip, "", w).off(Some(NAME_OFF)).show(ui, &mut short(&name).to_owned());
        });
        let kind = kinds::group_label(group);
        let tip = Tip::new("Kind", "The kind of thing that uses the model");
        property(ui, "blank-kind", tip, "", Some(KIND_OFF), |w| {
            Combo::new("blank-kind-field", tip, &kind, w).icon(class::icon(group)).off(Some(KIND_OFF)).choose(ui, &[], 0);
        });
        if group.0 == *b"vehi" {
            self.drives(cx, desk, tag);
        }
        if build::shows(cx.app, tag) {
            return self.build.side(cx, desk);
        }
        self.needs(cx, desk, tag);
    }

    /// The vehicle whose speeds, turning, gears and grip it has.
    fn drives(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, tag: TagId) {
        let off = cx.app.model_locked();
        let now = cx.app.drives_like(tag).and_then(|id| tag_ref(cx.app.shown_tags(), id));
        let tip = Tip::new("Drives like", "Takes its speeds, turning, gears and grip from another vehicle of the level. Empty when it drives like none of them");
        match names_tag(cx, desk, "blank-drives", tip, &["vehi"], now.as_deref(), off.as_deref()) {
            Some(Some(path)) => {
                let from = find(cx.app.shown_tags(), &path).map(|t| t.id);
                let done = from.ok_or_else(|| format!("{} is not on the level", short(&path))).and_then(|from| cx.app.drive_like(tag, from));
                match done {
                    Ok(()) => {
                        desk.refused = None;
                        cx.app.info(format!("It drives like the {}", short(&path).replace('_', " ")));
                    }
                    Err(why) => desk.said(cx.app, &why),
                }
            }
            Some(None) => desk.said(cx.app, "A vehicle always drives some way. Pick the one it should drive like"),
            None => {}
        }
    }

    /// The list of what it needs: what it has is ticked, and the rest takes
    /// a tag.
    pub(super) fn needs(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, tag: TagId) {
        let ui = cx.ui;
        let needs = cx.app.model_needs(tag);
        let mut open = !self.folded;
        band(ui, "model-needs", "Still needs", "", &mut open);
        self.folded = !open;
        if !open {
            return;
        }
        // Until it has a model there is nothing for the rest to go on.
        let model = !cx.app.nothing_to_draw(tag);
        let off = cx.app.model_locked();
        let no_file = (!model).then(|| cx.app.mesh_refusal(tag)).flatten();
        let vehicle = cx.app.shown_tags().tag(tag).is_some_and(|t| t.group.0 == *b"vehi");
        layout::column(ui, |column| {
            for need in &needs {
                let (icon, words, _) = words_of(need.what);
                let words = if vehicle && need.what == What::Moves { "A weight and wheels" } else { words };
                let id = format!("need-{}", need.what.word());
                let from = cx.app.need_from(tag, need);
                let named = from.map(|from| called(cx.app, from));
                let note = if !model && need.what == What::Shots { MADE.to_owned() } else { has_words(need, named.as_deref()) };
                let source = need.has.as_deref().filter(|_| need.what == What::Moves)
                    .and_then(|path| find(cx.app.shown_tags(), path)).map(|t| t.id)
                    .or(from.filter(|_| need.what == What::Moves));
                let icon = if need.has.is_some() { Icon::Done } else { icon };
                let row = Row::new(&id, words).icon(icon).subtitle(&note).does("What a whole one has. It is ticked when this one has it");
                let action_id = format!("{id}-action");
                let button = if !model && need.what == What::Shape {
                    Some(Button::new(&action_id, "Pick", "Choose a file for the model").off(no_file.as_deref()))
                } else {
                    source.map(|_| Button::new(&action_id, "See", "Opens what it moves by"))
                };
                let pressed = column.band(size::TWO_LINE_ROW, |row_area| {
                    let pressed = if let Some(button) = button {
                        let button_w = button.natural(ui);
                        let area = row_area.pad(Pad { right: space::edge(), ..Pad::default() });
                        let cells = area.columns(&[Len::REST, Len::Is(button_w)], space::word());
                        cells[0].draw(ui, |cell| row.show_width(ui, cell.width()));
                        cells[1].stick(Stick::Right, [button_w, size::button()])
                            .draw(ui, |cell| button.width(cell.width()).show(ui)).unwrap_or_default()
                    } else {
                        row.show_width(ui, row_area.width());
                        false
                    };
                    row_area.stick(Stick::Bottom, [row_area.width(), 1.0]).paint(t::ROW_LINE);
                    pressed
                }).unwrap_or_default();
                if pressed {
                    if let Some(source) = source {
                        cx.actions.push(Action::OpenTagBeside(source));
                    } else {
                        bring::begin(cx, desk, tag);
                    }
                }
                let Some((_, class)) = need.what.field().filter(|_| model && need.has.is_none()) else { continue };
                let tip = Tip::new("Take from", "The tag of another thing to have it from. Its parts are matched by their place in the list");
                column.put(|_| {
                    if let Some(Some(from)) = names_tag(cx, desk, &format!("{id}-from"), tip, &[class], None, off.as_deref())
                        && let Err(why) = cx.app.fill_need(tag, need.what, &from)
                    {
                        desk.said(cx.app, &why);
                    }
                });
            }
        });
        if !model {
            words_in(ui, "Start from one in the game and most of these come with it.");
        } else if needs.iter().any(|n| n.what == What::Seats && n.has.is_none()) {
            words_in(ui, "Seats are added in its form, under Seats.");
        }
    }

    /// The Model pane until there is one.
    pub(super) fn tree(&mut self, ui: &Ui, width: f32) {
        super::tree::tools(ui, width, Some(CELL), Some(CELL));
        layout::column(ui, |column| {
            column.band(size::SEARCH, |bar| super::tree::find_model(ui, &mut self.typed, bar.width()));
            column.gap(space::ICON);
            column.put(|_| self.rows(ui));
        });
    }

    fn rows(&self, ui: &Ui) {
        let groups = [
            ("parts", "Parts", Icon::Crate),
            ("points", "Points", Icon::Target),
            ("materials", "Materials", Icon::Material),
            ("bones", "Bones", Icon::Bone),
            ("bumps", "What it bumps into", Icon::Collide),
            ("moves", "How it moves", Icon::Move),
        ];
        let search = self.typed.trim().to_lowercase();
        for (id, words, icon) in groups.into_iter().filter(|(_, words, _)| words.to_lowercase().contains(&search)) {
            Row::new(&format!("blank-{id}"), words).icon(icon).note("none").tree(0, None).dim(true).does("Fills once there is a model").show(ui);
        }
    }
}

impl Blank {
    /// The Looks table before there are parts or looks to edit.
    pub(super) fn looks(&mut self, ui: &Ui, width: f32, words: &str) {
        let off = Some(CELL);
        let still = |words: &str, does: &str, icon, width| Heading { words: words.into(), does: does.into(), icon, width, ends: [width; 2], ..Heading::default() };
        let heads = [
            still("Part", "The parts of the model, once there is one", None, super::looks::PART_W),
            still("Health", "How much of the health each part holds", None, super::looks::HEALTH_W),
            still("default", "The star: the usual look, the one a new model starts with", Some(Icon::Star), super::looks::LOOK_W),
        ];
        layout::column_wide(ui, width, |column| {
            column.put(|width| {
                bar::pane_tools(ui, width, 0.0, |end| {
                    if end == bar::End::Left {
                        Tool::new("looks-add", Icon::Add, "New look", "Makes a look of what the picture shows, and waits for its name").off(off).show(ui);
                        bar::next(ui);
                        Tool::new("looks-duplicate", Icon::Duplicate, "Duplicate", "A copy of the look the picture wears, with every chance it has").off(off).show(ui);
                        bar::next(ui);
                        Tool::new("looks-delete", Icon::Delete, "Delete the look", "Takes the look the picture wears out of the model").off(off).show(ui);
                    }
                });
            });
            // A grid keeps room for a row under its headings.
            column.band(size::BAND + size::row(), |head| {
                let grid = Grid {
                    id: "model-blank-looks", rows: 0, heads: &heads, cell: &|_| Cell::default(), choices: &|_| Vec::new(), held: 0, menu: None,
                    add: Some(("New look", "Makes a look of what the picture shows, and waits for its name", off)),
                };
                grid.show(ui, &mut self.heads, head.size());
            });
            column.inset(Pad { bottom: space::edge(), ..Pad::sides(space::edge(), 0.0) }, |body| {
                body.put(|width| words::paragraph(ui, words, t::DIM, width));
            });
        });
    }
}

/// What a table at the foot says until there is one.
pub(super) fn foot(id: &str) -> Option<&'static str> {
    Some(match id {
        "looks" => "Parts show here once there is a model. Each look says which version of each part it wears.",
        "damage" => "Parts show here once there is a model. Each has a share of its health, and what shows as it wears down.",
        "bumps" => "What it moves by and what shots hit show here once there is a model.",
        "clips" | "port" => "Its clips show here once there is a model.",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_need_says_what_it_is_with_and_without() {
        let need = |what, has: Option<&str>| has_words(&Need { what, has: has.map(str::to_owned) }, None);
        let taken = |what, has: Option<&str>| has_words(&Need { what, has: has.map(str::to_owned) }, Some("warthog"));
        assert_eq!(taken(What::Seats, Some("4")), "Taken from the warthog, 4 seats");
        assert_eq!(taken(What::Moves, Some(r"phmo:objects\vehicles\warthog\warthog")), "Taken from the warthog");
        assert_eq!(taken(What::Moves, None), "Drives like the warthog");
        assert_eq!(taken(What::Shape, None), "Nothing to draw yet");
        assert_eq!(need(What::Seats, Some("1")), "1 seat");
        assert_eq!(need(What::Seats, Some("4")), "4 seats");
        assert_eq!(need(What::Moves, Some(r"phmo:objects\vehicles\warthog\warthog")), "Uses warthog");
        assert_eq!(need(What::Shape, None), "Nothing to draw yet");
    }

    #[test]
    fn every_table_says_something_until_there_is_a_model() {
        for id in ["looks", "damage", "bumps", "clips", "port"] {
            assert!(foot(id).is_some(), "{id}");
        }
        assert_eq!(foot("properties"), None);
    }
}
