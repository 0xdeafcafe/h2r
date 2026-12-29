//! New short film: where it is, who is in it and what happens, with a
//! picture beside them of the film those make, moving.

use std::collections::BTreeSet;

use dear_imgui_rs::{StyleVar, Ui};
use film_view::{How, Quality};
use short_film::{Backdrop, Film, Starter};

use super::picture::{self, Pictures, thumb};
use super::{PLAIN, Shared, act, backdrop_words};
use crate::app::film::{Act, Draft, LENGTHS};
use crate::app::film::found::{Body, Found};
use crate::app::film::video::WHERE;
use crate::app::shell::LinkPage;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::card::Shown;
use crate::ui::kit::choice::{Card, Line};
use crate::ui::kit::feedback;
use crate::ui::kit::field::{Boxed, Number, Search};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::menu;
use crate::ui::kit::row::Row;
use crate::ui::kit::stage::Stage as Picture;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::kit::words::{Words, push_title};
use crate::ui::screens::parts::{glass_width, on_glass, texels, words_in};
use crate::ui::shell::Cx;

const PAGE_W: f32 = 1200.0;
const PICKS_W: f32 = 408.0;
const APART: f32 = 40.0;
const TOP: f32 = 80.0;
const HEAD_H: f32 = 48.0;
/// Over a part, and its heading.
const PART_GAP: f32 = 22.0;
const PART_H: f32 = 28.0;
const BACKDROP_H: f32 = 73.0;
const PERSON_H: f32 = 72.0;
const PLAY: f32 = 56.0;
const SMALL_PX: [u32; 2] = [260, 146];
const LIST: [f32; 2] = [300.0, 320.0];
/// The most that a list shows at once: a search finds the rest.
const LISTED: usize = 200;

/// What can happen in a new film, in the order of their keys.
pub(super) const WHAT: [(Starter, &str, &str, Icon, &str); 4] = [
    (Starter::TwoPeopleTalking, "Two people talking", "They face each other. One line each to fill in", Icon::Chat, "Act out what he does, or the first way to start"),
    (Starter::SomeoneWalksIn, "Someone walks in", "One waits, one comes to a mark", Icon::Target, "Give him an animation, or the second way to start"),
    (Starter::ADance, "A dance", "All of them, in time to the music", Icon::Sound, "Pose him by hand, or the third way to start"),
    (Starter::Nothing, "Nothing", "They stand there. The rest is yours", Icon::New, "Have him walk to a mark, or start with nothing"),
];

const LEVELS: &str = "##film-levels";
const PEOPLE: &str = "##film-anyone";

#[derive(Default)]
pub(super) struct Start {
    /// The picture is stopped here; it moves until somebody stops it.
    stopped: bool,
    at: f64,
    find: String,
    caret: bool,
    /// The people of the list whose other looks are shown.
    looks: BTreeSet<String>,
    /// The films that are kept, read as the page comes to the front.
    kept: Vec<String>,
    frame: usize,
}

/// A row of a list to search: what a press picks, and its name.
struct Pick {
    key: String,
    name: String,
    /// How deep it is under another, and whether those under it are shown.
    tree: Option<(usize, Option<bool>)>,
}

/// The people `find` finds. Without a search each body is one row, with its
/// other looks under it when it is in `open`.
fn everybody(found: &Found, find: &str, open: &BTreeSet<String>) -> Vec<Pick> {
    let pick = |b: &Body, tree| Pick { key: b.key(), name: b.name.clone(), tree };
    let rows = Found::matching(&found.people, find);
    if !find.trim().is_empty() {
        return rows.into_iter().take(LISTED).map(|b| pick(b, None)).collect();
    }
    let (each, more) = Found::folded(&rows);
    let mut picks = Vec::new();
    for body in each {
        let looks = more.iter().find(|of| of[0].model == body.model && of[0].group == body.group);
        let shown = open.contains(&body.key());
        picks.push(pick(body, Some((0, looks.map(|_| shown)))));
        picks.extend(looks.into_iter().flatten().filter(|_| shown).map(|b| pick(b, Some((1, None)))));
    }
    picks
}

fn draft(backdrop: Option<Backdrop>, who: Option<Vec<String>>, what: Option<Starter>) -> Act {
    Act::Draft { name: None, seconds: None, backdrop, who, what }
}

/// A heading of the picks at the right.
fn part(ui: &Ui, area: Area, words: &str, link: Option<Button<'_>>) -> bool {
    let wide = link.as_ref().map_or(0.0, |l| l.natural(ui).min(area.width() * 0.6));
    let cut = area.columns(&[Len::REST, Len::Is(wide)], space::WORD);
    cut[0].draw(ui, |_| {
        let _title = crate::ui::kit::words::push_medium(ui);
        crate::ui::kit::words::coloured(ui, Words::Strong.colour(), words);
    });
    link.is_some_and(|l| cut[1].draw(ui, |area| l.width(area.width()).show(ui)).unwrap_or(false))
}

impl Start {
    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>, shared: &mut Shared, pictures: &mut Pictures) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##film-start", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let wide = PAGE_W.min(room[0] - 2.0 * APART);
            let film = cx.app.film_preview().cloned();
            let draft = cx.app.film.draft.clone();
            let rows = 1 + draft.who.len() / 4;
            let picks = 3.0 * (PART_H + PART_GAP) + Card::height(BACKDROP_H) + rows as f32 * (Card::height(PERSON_H) + space::EDGE) + WHAT.len() as f32 * (crate::ui::kit::choice::LINE + space::ICON);
            let whole = Area::here(ui, [room[0], TOP + HEAD_H + picks.max(room[1] - TOP - HEAD_H)]);
            let mut page = Dock::new(ui, whole.stick(Stick::Top, [wide, whole.height()]));
            page.top(TOP, |_| {});
            page.top(HEAD_H, |area| {
                let head = {
                    let _title = push_title(ui);
                    ui.calc_text_size("New short film")[0].ceil()
                };
                let cut = area.columns(&[Len::Is(head), Len::REST], 2.0 * space::EDGE);
                cut[0].draw(ui, |_| {
                    let _title = push_title(ui);
                    crate::ui::kit::words::body(ui, "New short film");
                });
                cut[1].pad(Pad { top: space::EDGE, ..Pad::all(0.0) }).draw(ui, |_| crate::ui::kit::words::muted(ui, "Pick three things. You can change them all later."));
            });
            let sides = page.rest().columns(&[Len::at_least(240.0), Len::Is(PICKS_W.min(wide * 0.5))], APART);
            sides[0].draw(ui, |area| self.preview(cx, shared, pictures, area, &film, &draft));
            sides[1].draw(ui, |area| self.picks(cx, shared, pictures, area, &draft));
        });
    }

    /// The film the picks make, and the two things typed for it.
    fn preview(&mut self, cx: &mut Cx<'_, '_>, shared: &mut Shared, pictures: &mut Pictures, area: Area, film: &Result<Film, String>, draft: &Draft) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, area);
        dock.top((area.width() * 9.0 / 16.0).round(), |area| {
            if !self.stopped && film.is_ok() {
                self.at = (self.at + f64::from(ui.io().delta_time())) % draft.seconds.max(1.0);
                crate::perf::keep_drawing("a new film's picture");
            }
            let size = texels(ui, area.size());
            let how = How { quality: Quality::Quick, ..How::default() };
            let shown = film.as_ref().ok().and_then(|film| {
                let of = picture::of((format!("{draft:?}"), self.at.to_bits()));
                pictures.large(cx.gpu, "start", of, size, how, || picture::moment(film, film.range.from + self.at, size))
            });
            let reading = !pictures.reading.is_empty() && film.is_ok();
            let words = match film {
                Err(why) => why.clone(),
                Ok(_) => match &pictures.why {
                    Some(why) => why.clone(),
                    None if !pictures.missing.is_empty() => pictures.missing.join(". "),
                    None if reading => format!("Reading {}", pictures.reading.join(", ")),
                    None => String::new(),
                },
            };
            let tip = Tip::new("How it starts", "The film these three make, before anything is changed").only_says();
            Picture { id: "film-start-picture", tip, picture: shown.map(|(id, _)| id), icon: Icon::Film, words: &words, busy: reading }.show_as(ui, area.size(), &[], None);
            let inside = area.pad(Pad::all(space::EDGE));
            let what = WHAT.iter().find(|w| w.0 == draft.what).map_or("", |w| w.1);
            let place = backdrop_words(&draft.backdrop);
            on_glass(ui, "film-start-what", inside.corners().0, None, &[(what, t::TEXT), (place.as_str(), t::DIM)]);
            let long = format!("How it starts, {:.0} seconds", draft.seconds);
            let long = [(long.as_str(), t::DIM)];
            let at = inside.stick(Stick::BottomRight, [glass_width(ui, None, &long), size::TOOL]).corners().0;
            on_glass(ui, "film-start-long", at, None, &long);
            if film.is_ok() {
                area.stick(Stick::Centre, [PLAY; 2]).overlay_controls(ui, "film-start-over", |over| {
                    over.paint(t::WINDOW);
                    let (icon, name) = if self.stopped { (Icon::Play, "Play") } else { (Icon::Pause, "Pause") };
                    if Tool::new("film-start-play", icon, name, "Moves the picture, or holds it still").side(PLAY).show(ui) {
                        self.stopped = !self.stopped;
                    }
                });
                let (a, b) = area.stick(Stick::Bottom, [area.width(), 3.0]).corners();
                feedback::progress_at(ui, a, b, Some((self.at / draft.seconds.max(1.0)) as f32));
            }
        });
        dock.top(2.5 * space::EDGE, |_| {});
        dock.top(size::BIG_BUTTON, |area| self.typed(cx, shared, area, draft));
        let why = match &cx.app.film.said {
            Some(Err(why)) => Some(format!("{why}.")),
            _ => None,
        };
        dock.top(2.5 * space::EDGE, |_| {
            if let Some(why) = &why {
                words_in(ui, why);
            }
        });
        dock.fill(|area| self.kept(cx, area));
    }

    /// The films made before, to go on with.
    fn kept(&mut self, cx: &mut Cx<'_, '_>, area: Area) {
        let (ui, now) = (cx.ui, cx.ui.frame_count());
        if self.frame + 1 != now {
            self.kept = cx.app.film_names();
        }
        self.frame = now;
        if self.kept.is_empty() {
            return;
        }
        let mut dock = Dock::new(ui, area);
        dock.top(PART_H, |area| part(ui, area, "Or go on with one you made", None));
        let mut open = None;
        dock.fill(|area| {
            scroll(ui, "##film-kept", area.size(), || {
                for name in &self.kept {
                    if Row::new(&format!("film-kept-{name}"), name).icon(Icon::Film).does("Opens it as it was saved").show(ui).clicked {
                        open = Some(name.clone());
                    }
                }
            });
        });
        if let Some(name) = open {
            act(cx.app, &Act::Open { name });
        }
    }

    fn typed(&mut self, cx: &mut Cx<'_, '_>, shared: &mut Shared, area: Area, draft: &Draft) {
        let ui = cx.ui;
        let off = cx.app.film_start_off();
        let start = Button::new("film-start", "Start", "Makes the film and opens its stage").icon(Icon::Film).tone(Tone::Primary).big().key(Bound::Focused("Return")).off(off.as_deref());
        let cancel = Button::new("film-cancel", "Cancel", "Closes this page. Nothing is made").big();
        let word = |words: &str| ui.calc_text_size(words)[0].ceil();
        let parts = [Len::Is(word("Name")), Len::Is(240.0_f32.min(area.width() * 0.3)), Len::Is(word("Length")), Len::Is(88.0), Len::REST, Len::Is(cancel.natural(ui)), Len::Is(start.natural(ui).max(176.0_f32.min(area.width() * 0.25)))];
        let cut = area.columns(&parts, space::WORD + space::ICON);
        let beside = |n: usize, high: f32| cut[n].stick(Stick::Left, [cut[n].width(), high]);
        beside(0, size::BODY_LINE).draw(ui, |_| crate::ui::kit::words::body(ui, "Name"));
        beside(2, size::BODY_LINE).draw(ui, |_| crate::ui::kit::words::body(ui, "Length"));
        let tip = Tip::new("Name", "What the film and its file are called");
        let name = beside(1, size::FIELD).draw(ui, |a| shared.typed.show(ui, "film-name", &Boxed { tip, width: a.width(), ..Boxed::default() }, "soda", &draft.name)).flatten();
        if let Some(name) = name {
            act(cx.app, &Act::Draft { name: Some(name), seconds: None, backdrop: None, who: None, what: None });
        }
        let tip = Tip::new("Length", "How long the film is. It can be made longer later");
        let mut long = draft.seconds as f32;
        let changed = beside(3, size::FIELD).draw(ui, |a| Number::new("film-length", tip, a.width()).step(0.1, 0).unit("s").ends(LENGTHS.map(|s| s as f32)).show(ui, &mut long));
        if changed == Some(true) {
            act(cx.app, &Act::Draft { name: None, seconds: Some(f64::from(long)), backdrop: None, who: None, what: None });
        }
        if cut[5].draw(ui, |a| cancel.width(a.width()).show(ui)) == Some(true) {
            cx.app.film.draft = Draft::default();
            cx.app.close_link_page(LinkPage::ShortFilm);
        }
        if cut[6].draw(ui, |a| start.width(a.width()).show(ui)) == Some(true) {
            act(cx.app, &Act::Start {});
        }
    }

    fn picks(&mut self, cx: &mut Cx<'_, '_>, shared: &mut Shared, pictures: &mut Pictures, area: Area, draft: &Draft) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, area);
        let link = Button::new("film-more-places", "Another level or backdrop", "Every level of the disc that is open").tone(Tone::Link);
        if dock.top(PART_H, |area| part(ui, area, "Where", Some(link))) == Some(true) {
            self.open(ui, LEVELS);
        }
        dock.top(Card::height(BACKDROP_H), |area| self.places(cx, shared, pictures, area, draft));
        dock.top(PART_GAP, |_| {});
        dock.top(PART_H, |area| part(ui, area, "Who", None));
        self.who(cx, &mut dock, draft);
        dock.top(PART_GAP, |_| {});
        dock.top(PART_H, |area| part(ui, area, "What happens", None));
        for (n, (what, name, under, icon, key)) in WHAT.iter().enumerate() {
            let line = Line { id: &format!("film-what-{}", n + 1), icon: Some(*icon), name, under, does: "Everything it puts in can be changed afterwards", key: Bound::Panel(key), selected: draft.what == *what, off: None };
            if dock.top(crate::ui::kit::choice::LINE, |area| line.show(ui, area.width()).clicked) == Some(true) {
                act(cx.app, &self::draft(None, None, Some(*what)));
            }
            dock.top(space::ICON, |_| {});
        }
        self.lists(cx, shared, draft);
    }

    fn open(&mut self, ui: &Ui, popup: &str) {
        self.find.clear();
        self.caret = true;
        menu::open_below(ui, popup, false);
    }

    fn places(&mut self, cx: &mut Cx<'_, '_>, shared: &mut Shared, pictures: &mut Pictures, area: Area, draft: &Draft) {
        let ui = cx.ui;
        let level = shared.level.as_ref().map(|l| format!("Reading {l}")).or_else(|| matches!(draft.backdrop, Backdrop::Level { .. }).then(|| backdrop_words(&draft.backdrop)));
        let mut empty = |id: &str, backdrop: Backdrop| -> Option<Shown> {
            let mut film = Film::new("where");
            film.backdrop = backdrop;
            pictures.small(cx.gpu, &format!("start/{id}"), picture::of((id, format!("{:?}", film.backdrop))), &film, 0.0, SMALL_PX)
        };
        let grid = empty("grid", Backdrop::NeonGrid);
        let plain = empty("plain", PLAIN);
        let there = if let Backdrop::Level { .. } = &draft.backdrop { empty("level", draft.backdrop.clone()) } else { None };
        let name = level.as_deref().unwrap_or("A level");
        let on = |n: usize| match draft.backdrop {
            Backdrop::NeonGrid => n == 0,
            Backdrop::PlainStage { .. } => n == 1,
            Backdrop::Level { .. } => n == 2,
        };
        let all = [
            ("film-grid", Tip::new("Neon grid", "A dark floor with lines of light"), grid, Icon::Grid),
            ("film-plain", Tip::new("Plain stage", "One plain colour all round"), plain, Icon::Ground),
            ("film-level", Tip::new(name, "Stands them in a level of your disc"), there, Icon::Level),
        ];
        for (n, (cell, (id, tip, picture, icon))) in area.columns(&[Len::REST; 3], space::EDGE).into_iter().zip(all).enumerate() {
            let card = Card { id, tip, picture, icon, selected: on(n), off: None };
            let hit = cell.draw(ui, |a| card.show(ui, a.width(), BACKDROP_H).clicked);
            match (n, hit) {
                (0, Some(true)) => act(cx.app, &self::draft(Some(Backdrop::NeonGrid), None, None)),
                (1, Some(true)) => act(cx.app, &self::draft(Some(PLAIN), None, None)),
                (_, Some(true)) => self.open(ui, LEVELS),
                _ => {}
            }
        }
    }

    /// Whoever is picked, four in a row, and Add someone in what is left.
    fn who(&mut self, cx: &mut Cx<'_, '_>, dock: &mut Dock<'_>, draft: &Draft) {
        let ui = cx.ui;
        let count = cx.app.film_found().people.len();
        let reading = cx.app.film.found.reading();
        let high = Card::height(PERSON_H);
        let people: Vec<_> = draft.who.iter().filter_map(|who| cx.app.film.found.person(who)).cloned().collect();
        let (mut out, mut more) = (None, false);
        let rows = 1 + people.len() / 4;
        for row in 0..rows {
            let area = dock.cut(Edge::Top, Len::Is(high));
            let cells = area.columns(&[Len::REST; 4], space::EDGE);
            let from = row * 4;
            for (n, body) in people.iter().enumerate().skip(from).take(4) {
                let picture = thumb(cx, body);
                let id = format!("film-who-{}", body.key());
                let card = Card { id: &id, tip: Tip::new(&body.name, "He is in it. A press takes him out"), picture, icon: Icon::Players, selected: true, off: None };
                if cells[n - from].draw(ui, |a| card.show(ui, a.width(), PERSON_H).clicked) == Some(true) {
                    out = Some(n);
                }
            }
            if row + 1 == rows {
                let first = people.len() - from;
                let (a, _) = cells[first].corners();
                let (_, b) = cells[3].corners();
                let under = if count == 0 && reading { "Reading who is on the disc".to_owned() } else { format!("{count} people and creatures") };
                let off = (count == 0 && !reading).then_some(WHERE.empty);
                let line = Line { id: "film-add-someone", icon: Some(Icon::Add), name: "Add someone", under: &under, does: "Everybody the disc has, to search", key: Bound::None, selected: false, off };
                more = Area::new(a, [b[0] - a[0], b[1] - a[1]]).draw(ui, |a| line.show_high(ui, a.width(), a.height()).clicked) == Some(true);
            }
            dock.top(space::EDGE, |_| {});
        }
        if more {
            self.open(ui, PEOPLE);
        }
        if let Some(n) = out {
            let mut who: Vec<String> = people.iter().map(Body::key).collect();
            who.remove(n);
            act(cx.app, &self::draft(None, Some(who), None));
        }
    }

    /// The two lists to search, under what opened them.
    fn lists(&mut self, cx: &mut Cx<'_, '_>, shared: &mut Shared, draft: &Draft) {
        let ui = cx.ui;
        if let Some(_popup) = menu::popup(ui, LEVELS) {
            let words = self.find.to_lowercase();
            let rows: Vec<Pick> = cx.app.film.found.levels.iter().filter(|l| l.to_lowercase().contains(words.trim())).map(|l| Pick { key: l.clone(), name: l.clone(), tree: None }).collect();
            if let Some(level) = self.list(ui, "film-level", "Search the levels", &rows, "This disc has no level with that in its name") {
                shared.level = Some(level);
                ui.close_current_popup();
            }
        }
        if let Some(_popup) = menu::popup(ui, PEOPLE) {
            let rows = everybody(&cx.app.film.found, &self.find, &self.looks);
            if let Some(somebody) = self.list(ui, "film-anyone", "Search people and creatures", &rows, "Nobody read so far has that in his name") {
                let mut who = draft.who.clone();
                who.push(somebody);
                act(cx.app, &self::draft(None, Some(who), None));
                ui.close_current_popup();
            }
        }
    }

    fn list(&mut self, ui: &Ui, id: &str, hint: &str, rows: &[Pick], none: &str) -> Option<String> {
        let mut dock = Dock::new(ui, Area::here(ui, LIST));
        dock.top(size::PANE_SEARCH, |a| Search::new(&format!("{id}-find"), hint, a.width()).show(ui, &mut self.find, &mut self.caret));
        let mut picked = None;
        dock.fill(|area| {
            scroll(ui, &format!("##{id}-list"), area.size(), || {
                if rows.is_empty() {
                    words_in(ui, &format!("{none}."));
                }
                for Pick { key, name, tree } in rows {
                    let row = format!("{id}-{key}");
                    let row = Row::new(&row, name).does(key);
                    let hit = tree.map_or(row, |(depth, open)| row.tree(depth, open)).show(ui);
                    if hit.fold.is_some() {
                        if !self.looks.remove(key) {
                            self.looks.insert(key.clone());
                        }
                    } else if hit.clicked {
                        picked = Some(key.clone());
                    }
                }
            });
        });
        picked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_way_to_start_is_picked_once() {
        for (n, one) in WHAT.iter().enumerate() {
            assert!(WHAT.iter().skip(n + 1).all(|other| other.0 != one.0 && other.1 != one.1 && other.4 != one.4));
        }
    }
}
