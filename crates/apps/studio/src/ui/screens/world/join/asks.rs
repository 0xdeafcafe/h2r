//! The part of the Join pane that asks an assistant: the words, what goes
//! along, who is asked, the wait, and the options that come. Nothing is sent
//! but by a press on **Make four**.

use std::sync::Arc;
use std::time::{Duration, Instant};

use dear_imgui_rs::{TextureId, Ui};
use join_pieces::{MAX_DISTANCE, Made, Ticked};

use crate::app::App;
use crate::app::join::small::{self, PIXELS};
use crate::app::join::work::Between;
use crate::app::join::{Looked, Turn};
use crate::app::map_pack::Picture;
use crate::app::plan_draft::encode_png;
use crate::assistant::conversation::Choice;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field;
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Pad};
use crate::ui::kit::tile::{Layer, Plate, Small};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::world::{land, properties, takes};
use crate::ui::shell::Cx;
use crate::viewport::slice_tool::SIDES as INKS;

/// How tall the box for the words is, in rows.
const LINES: f32 = 4.0;
/// The narrowest an option's picture gets.
const TILE: f32 = 120.0;
/// The most pixels across the picture of the view that goes along.
const SENT: u32 = 1024;
/// How near is ticked again with.
const NEAR: f32 = 2.0;

/// An option's picture: of which run, which of its four, and of how many
/// faces, since Fill gives it more.
struct Seen {
    of: (u64, usize, usize),
    picture: Arc<Picture>,
}

pub(super) struct Asks {
    /// What goes between, What goes with it, Who makes it, From your words,
    /// Between, Asked for, Options, Limits.
    open: [bool; 8],
    seen: Vec<Seen>,
    /// Make is there to press, for someone who can answer.
    drawn: bool,
}

impl Default for Asks {
    fn default() -> Self {
        Self { open: [true, true, true, false, true, false, true, false], seen: Vec::new(), drawn: false }
    }
}

/// "1:12".
fn clock(took: Duration) -> String {
    let secs = took.as_secs();
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// How a turn stands, for its row.
fn stands(looked: &Looked, turn: &Turn) -> String {
    match turn {
        Turn::Waiting => "Waits its turn".to_owned(),
        Turn::Making => "Being made".to_owned(),
        Turn::In(made) => line(looked, made),
        Turn::Not(_) => "Did not work out".to_owned(),
        Turn::Stopped => "Stopped".to_owned(),
    }
}

/// What is short of an option, in one line.
fn line(looked: &Looked, made: &Made) -> String {
    super::short(made).map_or_else(|| "Meets both".to_owned(), |(n, far)| format!("{far:.1} short of {}", looked.join.names[n]))
}

/// The view as it is on screen, with the two sides painted in it.
fn view(cx: &mut Cx<'_, '_>) -> Result<Vec<u8>, String> {
    let of_game = cx.studio.play.show_engine_picture(cx.app);
    let camera = *cx.app.session.camera();
    let pairing = &mut cx.app.pairing;
    let picture = if of_game { pairing.picture.as_mut() } else { pairing.level_view.picture_mut() };
    let none = "The picture of the view could not be had. Take it off what goes with it, or try again";
    let frame = picture.and_then(|p| p.snapshot(Instant::now())).filter(|f| !f.rgba.is_empty()).ok_or(none)?;
    let whole = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(frame.width, frame.height, frame.rgba.as_slice()).ok_or(none)?;
    let wide = frame.width.clamp(1, SENT);
    let high = (u64::from(frame.height) * u64::from(wide) / u64::from(frame.width.max(1))).max(1) as u32;
    let mut rgba = image::imageops::thumbnail(&whole, wide, high).into_raw();
    let work = &cx.app.join.work;
    let cells = |n: usize| work.side(n).map(|p| p.cells.as_slice()).unwrap_or_default();
    small::tint(&mut rgba, [wide, high], camera, [(cells(0), INKS[0]), (cells(1), INKS[1])]);
    encode_png(&rgba, [wide, high])
}

/// The press on Make four, and the only way there is to it: what is ticked
/// goes to whoever is asked.
fn make(cx: &mut Cx<'_, '_>) {
    let sends = cx.app.join.work.ticked.picture && cx.app.join_picture_off().is_none() && cx.studio.play.last_picture(cx.app).is_some();
    let picture = match sends.then(|| view(cx)).transpose() {
        Ok(picture) => picture,
        Err(why) => return cx.app.info(why),
    };
    let Some(asked) = cx.app.join_asked(picture) else { return };
    // Where there is no window a press is a tool's (`shell.press`), not a
    // person's, and nothing of a disc goes along.
    let sent = if cx.app.no_window { cx.app.join_make_api(asked) } else { cx.app.join_make_window(asked) };
    match sent {
        Ok(_) => cx.app.join_made_begun(),
        Err(why) => cx.app.info(why.to_string()),
    }
}

fn connect(app: &mut App) {
    app.assistant.connect = true;
    app.frame.assistant.front = true;
}

/// The way to where an assistant is connected.
fn connections(cx: &mut Cx<'_, '_>) {
    let mut pressed = false;
    land::acts(cx.ui, |_| {
        pressed = Button::new("join-connections", "Connections...", "Opens the assistant's connections").tone(Tone::Link).show(cx.ui);
    });
    if pressed {
        connect(cx.app);
    }
}

impl Asks {
    /// Whether what is ticked would go to someone: its points are drawn then.
    pub(super) fn is_drawn(&self) -> bool {
        self.drawn
    }

    /// The words, what goes along, and who is asked.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        self.drawn = matches!(cx.app.join.work.between(), Between::Ready(_));
        self.words(cx);
        self.along(cx);
        self.who(cx);
        let off = cx.app.join_make_off();
        let there = cx.app.join_has_options();
        let mut pressed = [false; 2];
        land::action_row(cx.ui, |w, buttons| {
            let each = if there { land::half(w) } else { w };
            let does = "Sends your words and what is ticked, and brings four ways to join the two areas. Nothing of the map changes until you keep one";
            pressed[0] = buttons.show(Button::new("join-make", "Make four", does).tone(Tone::Primary).off(off.as_deref()).width(each));
            if there {
                let does = "Goes back to those that were made between these two areas. Nobody is asked";
                pressed[1] = buttons.show(Button::new("join-back", "Last options", does).width(each));
            }
        });
        if pressed[0] {
            make(cx);
        }
        if pressed[1] {
            cx.app.join_options();
        }
    }

    fn words(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        form::band(ui, "join-asks", "What goes between", "", &mut self.open[0]);
        if !self.open[0] {
            return;
        }
        let words = &mut cx.app.join.work.words;
        let tip = Tip::new("What goes between", "Say how the two areas are to be joined, in your own words");
        let hint = "A covered bridge with a window half way, wide enough for a Warthog";
        layout::column(ui, |column| {
            column.inset(Pad::sides(space::EDGE, space::GROUP), |body| {
                body.put(|w| {
                    field::area_hint(ui, "join-words", tip, words, [w, LINES * size::row()], hint);
                });
            });
        });
    }

    fn along(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        form::band(ui, "join-along", "What goes with it", "", &mut self.open[1]);
        if !self.open[1] {
            return;
        }
        let seen = cx.studio.play.last_picture(cx.app);
        let off = cx.app.join_picture_off().or(seen.is_none().then_some("There is no picture of the view yet"));
        let mut ticked = cx.app.join.work.ticked;
        let row = |id, name, does| Property { id, tip: Tip::new(name, does), ..Property::default() };
        form::names_whole(ui, ["This view", "The two edges", "Around them", "Material names"], || {
            let does = "What you see of the level, with the two areas in their colours";
            let mut sends = ticked.picture && off.is_none();
            if (Property { off, ..row("join-view", "This view", does) }).tick_says(ui, &mut sends, "as a picture") {
                ticked.picture = sends;
            }
            if let Some((picture, pixels)) = seen.filter(|_| sends) {
                land::acts(ui, |w| {
                    let wide = w.min(TILE);
                    let high = (wide * pixels[1] as f32 / pixels[0].max(1) as f32).round();
                    let tip = Tip::new("This view", "It goes along as it is when you press Make four. Turn the view to send another");
                    Small { id: "join-view-picture", tip, picture: Some(picture), size: pixels, on: false }.show_in(ui, [wide, high]);
                });
            }
            let does = "Where the two edges run. How wide, how high and how far apart they are goes along either way";
            row("join-edges", "The two edges", does).tick_says(ui, &mut ticked.edges, "their points");
            around(ui, &mut ticked);
            let does = "What the level's materials are called, so that what is made wears them";
            row("join-materials", "Material names", does).tick_says(ui, &mut ticked.materials, "so it matches");
        });
        cx.app.join.work.ticked = ticked;
    }

    fn who(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        form::band(ui, "join-who", "Who makes it", "", &mut self.open[2]);
        if !self.open[2] {
            return;
        }
        let choice = cx.app.join_choice();
        let on = Choice::ALL.iter().position(|c| *c == choice).unwrap_or(0);
        let tip = Tip::new("Made by", "Who is asked. It is one of those you have connected");
        if let Some(n) = land::one_of(ui, "join-by", tip, &Choice::ALL.map(Choice::label), on) {
            cx.app.join_choose(Choice::ALL[n]);
        }
        let choice = cx.app.join_choice();
        let standing = cx.app.assistant_standing(choice);
        if !standing.ready() {
            land::say(ui, Level::Warning, &format!("{}: {}", choice.label(), standing.words().to_lowercase()));
            return connections(cx);
        }
        let words = match cx.app.join_receiver(choice) {
            "This computer" => "Make four asks a model on this computer. Nothing leaves it.".to_owned(),
            who => format!("Make four sends your words and what is ticked to {who}."),
        };
        land::say(ui, Level::Info, &words);
    }

    /// Nobody is connected: a folded line under what works without one.
    pub(super) fn nobody(&mut self, cx: &mut Cx<'_, '_>) {
        self.drawn = false;
        form::band(cx.ui, "join-nobody", "From your words", "no AI connected", &mut self.open[3]);
        if !self.open[3] {
            return;
        }
        land::say(cx.ui, Level::Info, "With an assistant connected you can also say what goes between, and pick from four options");
        connections(cx);
    }

    /// The four: while they are made, and once they are in.
    pub(super) fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(run) = cx.app.join_run() else { return cx.app.join_back() };
        let (id, looked, turns, by) = (run.id, run.looked.clone(), run.turns.clone(), run.choice.label());
        self.pictures(id, &looked, &turns);
        let working = cx.app.join_is_working();
        self.between(cx, &looked, working);
        self.asked_for(cx, by);
        let now = cx.app.join.work.shown();
        let there = turns.iter().filter(|t| matches!(t, Turn::In(_))).count();
        let note = if working { format!("{there} of {} are in", turns.len()) } else { which(&turns, now, there) };
        self.heading(cx, &note, there);
        if self.open[6] {
            if working {
                self.waiting(cx, id, (looked.as_ref(), turns.as_slice()), by);
            } else {
                self.tiles(cx, id, (looked.as_ref(), turns.as_slice()));
            }
            self.shown(cx, &looked, &turns, working);
        }
        if there > 0 {
            takes::draw(cx, "join-options-limits", &mut self.open[7]);
        }
    }

    fn between(&mut self, cx: &mut Cx<'_, '_>, looked: &Looked, working: bool) {
        let ui = cx.ui;
        let note = if working { "being made" } else { "not kept yet" };
        form::band(ui, "join-between", "Join", note, &mut self.open[4]);
        if self.open[4] {
            properties::shown(ui, "join-names", Tip::new("Between", "What it goes from and to"), &looked.join.names.join(" and "));
            properties::shown(ui, "join-apart", Tip::new("Apart", "How far it is from edge to edge").note("World units"), &super::apart(looked));
        }
    }

    fn asked_for(&mut self, cx: &mut Cx<'_, '_>, by: &str) {
        let ui = cx.ui;
        form::band(ui, "join-asked", "Asked for", by, &mut self.open[5]);
        if self.open[5] {
            land::say(ui, Level::Info, cx.app.join.work.words.trim());
        }
    }

    /// The band of the options, with Previous and Next at its end.
    fn heading(&mut self, cx: &mut Cx<'_, '_>, note: &str, there: usize) {
        let ui = cx.ui;
        let off = (there < 2).then_some("There is no other to show");
        let mut by = 0;
        form::band_with(ui, "join-options", "Options", note, &mut self.open[6], 2.0 * size::TOOL, || {
            layout::across(ui, [2.0 * size::TOOL, size::TOOL], &[layout::Len::REST; 2], 0.0, |n, _| {
                let (id, icon, name, does, key, step) = [
                    ("join-options-previous", Icon::Back, "Previous", "Shows the option before", "[", -1),
                    ("join-options-next", Icon::Forward, "Next", "Shows the next option", "]", 1),
                ][n];
                if Tool::new(id, icon, name, does).key(Bound::Own(key)).off(off).show(ui) {
                    by = step;
                }
            });
        });
        if by != 0 {
            cx.app.join_step(by);
        }
    }

    /// Four rows while some are not in yet, and Stop.
    fn waiting(&mut self, cx: &mut Cx<'_, '_>, id: u64, (looked, turns): (&Looked, &[Turn]), by: &str) {
        crate::perf::keep_drawing("the options of a join");
        let ui = cx.ui;
        let now = cx.app.join.work.shown();
        for (n, turn) in turns.iter().enumerate() {
            let picture = self.texture(cx, id, n);
            let made = match turn {
                Turn::In(made) => Some(made),
                _ => None,
            };
            let name = made.map_or_else(|| format!("Option {}", n + 1), |m| m.answer.name.clone());
            let does = match turn {
                Turn::In(_) => "Shows it between the two areas",
                Turn::Not(why) => why,
                Turn::Stopped => "It was stopped before it was in",
                Turn::Waiting | Turn::Making => "It shows here once it is in",
            };
            let layer = Layer {
                id: ROWS[n],
                tip: Tip::new(&name, does),
                note: &stands(looked, turn),
                share: "",
                picture,
                icon: if matches!(turn, Turn::Not(_)) { Icon::Warning } else { Icon::Join },
                selected: made.is_some() && n == now,
                focused: true,
                shown: None,
            };
            if layer.show(ui).clicked {
                cx.app.join_show(n);
            }
        }
        let took = cx.app.join_took().map(clock).unwrap_or_default();
        land::progress(ui, None);
        land::say(ui, Level::Info, &format!("{by}: {took} so far. You can go on working."));
        let mut stop = false;
        land::action_row(ui, |w, buttons| {
            stop = buttons.show(Button::new("join-stop", "Stop", "Stops those that are not in. Those that are stay").icon(Icon::Stop).key(Bound::Own("Esc")).width(w));
        });
        if stop {
            cx.app.join_stop();
        }
    }

    /// The options as pictures, two beside each other.
    fn tiles(&mut self, cx: &mut Cx<'_, '_>, id: u64, (looked, turns): (&Looked, &[Turn])) {
        let ui = cx.ui;
        let now = cx.app.join.work.shown();
        let pictures: Vec<_> = (0..turns.len()).map(|n| self.texture(cx, id, n)).collect();
        let mut show = None;
        layout::column(ui, |column| {
            column.inset(Pad::sides(space::EDGE, space::GROUP), |body| {
                body.put(|w| {
                    let gap = space::edge();
                    let wide = ((w - gap) * 0.5).floor().max(TILE.min(w));
                    layout::tiles(ui, w, [wide, Plate::height(wide)], gap, turns.len(), |n, _| {
                        let name = match &turns[n] {
                            Turn::In(made) if super::short(made).is_none() => format!("{}  {} faces", n + 1, made.faces.len()),
                            _ => format!("Option {}", n + 1),
                        };
                        let words = stands(looked, &turns[n]);
                        let does = match &turns[n] {
                            Turn::Not(why) => why,
                            _ => &words,
                        };
                        let short = match &turns[n] {
                            Turn::In(made) => super::short(made).map(|(_, far)| format!("{far:.1} short")),
                            _ => None,
                        };
                        let plate = Plate {
                            id: ROWS[n],
                            tip: Tip::new(&name, does),
                            picture: pictures[n],
                            nothing: if matches!(turns[n], Turn::In(_)) { "" } else { &words },
                            mark: short.as_deref().map(|words| (Icon::Warning, words)),
                            selected: n == now && matches!(turns[n], Turn::In(_)),
                        };
                        if plate.show_as(ui, wide, PIXELS).clicked {
                            show = Some(n);
                        }
                    });
                });
            });
        });
        if let Some(n) = show {
            cx.app.join_show(n);
        }
    }

    /// The one in the picture: how it ends, and Keep it.
    fn shown(&mut self, cx: &mut Cx<'_, '_>, looked: &Looked, turns: &[Turn], working: bool) {
        let ui = cx.ui;
        let n = cx.app.join.work.shown();
        let Some(Turn::In(made)) = turns.get(n) else {
            if working {
                return;
            }
            land::say(ui, Level::Warning, "None of them is there to keep. Point at one to see why");
            let mut back = false;
            land::action_row(ui, |w, buttons| {
                back = buttons.show(Button::new("join-again", "Ask again", "Goes back to the two areas and your words").key(Bound::Own("Esc")).width(w));
            });
            if back {
                cx.app.join_back();
            }
            return;
        };
        let shapes = match made.answer.shapes.len() {
            1 => "one shape".to_owned(),
            n => format!("{n} shapes"),
        };
        properties::shown(ui, "join-option", Tip::new("In the picture", "The option that is shown, and what it is made of"), &format!("Option {}: {}, {shapes}", n + 1, made.answer.name));
        super::ends(cx, looked, made);
        super::keep_buttons(cx, true);
    }

    /// Draws the pictures that are missing, one a frame.
    fn pictures(&mut self, id: u64, looked: &Looked, turns: &[Turn]) {
        self.seen.retain(|seen| seen.of.0 == id);
        for (n, turn) in turns.iter().enumerate() {
            let Turn::In(made) = turn else { continue };
            let of = (id, n, made.faces.len());
            if self.seen.iter().any(|seen| seen.of == of) {
                continue;
            }
            self.seen.retain(|seen| seen.of.1 != n);
            self.seen.push(Seen { of, picture: Arc::new(small::picture(looked, made)) });
            return crate::perf::keep_drawing("the pictures of the options");
        }
    }

    fn texture(&self, cx: &mut Cx<'_, '_>, id: u64, n: usize) -> Option<TextureId> {
        let seen = self.seen.iter().find(|seen| (seen.of.0, seen.of.1) == (id, n))?;
        cx.studio.map_list.picture(cx.gpu, ROWS[n], &seen.picture)
    }
}

const ROWS: [&str; 4] = ["join-option-1", "join-option-2", "join-option-3", "join-option-4"];

/// "2 of 4", of those that are in.
fn which(turns: &[Turn], now: usize, there: usize) -> String {
    if there == 0 {
        return "none".to_owned();
    }
    let at = turns.iter().take(now + 1).filter(|t| matches!(t, Turn::In(_))).count().max(1);
    format!("{at} of {there}")
}

/// The points near the edges: ticked, and how near.
fn around(ui: &Ui, ticked: &mut Ticked) {
    let does = "Where the level is near the two edges, so that what is made keeps clear of it";
    let mut on = ticked.around.is_some();
    if (Property { id: "join-around", tip: Tip::new("Around them", does), ..Property::default() }).tick_says(ui, &mut on, "the points nearby") {
        ticked.around = on.then_some(NEAR);
    }
    let Some(near) = &mut ticked.around else { return };
    let tip = Tip::new("How near", "How far from the two edges a point may be and still go along").note("World units");
    land::number(ui, "join-near", tip, NEAR, near, |n| n.ends([0.0, MAX_DISTANCE]).step(0.05, 1));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_and_the_place_among_the_options_read_as_words() {
        assert_eq!([5, 72, 600].map(|s| clock(Duration::from_secs(s))), ["0:05", "1:12", "10:00"]);
        let turns = [Turn::Stopped, Turn::Stopped, Turn::Stopped, Turn::Stopped];
        assert_eq!(which(&turns, 0, 0), "none");
    }
}
