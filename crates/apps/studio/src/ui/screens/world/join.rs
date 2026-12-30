//! Join (docs/apps/studio/whole-levels.md, "Join"): what goes between two
//! areas that are dragged over in the picture. The drag, the colours and the
//! keys are `viewport::join_tool`'s; this is the pane beside it.
//!
//! ```text
//!  two areas ─┬─ Straight across ─────────────────► shown ─► Keep it ─► one thing
//!             └─ words, what goes along, Make four ─► options ─► Keep it
//! ```
//!
//! What asks an assistant is in `join/asks.rs`, which the browser has none
//! of.

#[cfg(feature = "native")]
mod asks;

use std::sync::Arc;

use join_pieces::{Made, Meets};
use scenario_edit::Session;
use scenario_edit::geometry::Vec3;

use super::hand::Hand;
use super::{land, open_edges, properties, takes};
use crate::app::App;
use crate::app::join::Looked;
use crate::app::join::work::{Between, SIDES, Stage};
use crate::app::world_tool::WorldTool;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::words::thousands;
use crate::ui::shell::{Cell, Cx, Pane, Place, Status};
use crate::viewport::join_tool::{Ask, Keys, Said, Scene, Side};
use crate::viewport::slice_tool::SIDES as INKS;

/// What the gold edges were found in: each thing with where it stands and
/// its faces.
type Stands = Vec<(u32, [u32; 4], usize)>;

/// What a drawn part of the scene was made of: the sides that are read, what
/// is shown of what is made, and what goes along.
type Of = (usize, usize, usize, Option<join_pieces::Ticked>);

pub(super) struct Join {
    open: [bool; 2],
    #[cfg(feature = "native")]
    asks: asks::Asks,
    stands: Stands,
    gold: Arc<Vec<[Vec3; 2]>>,
    of: Of,
    points: Arc<Vec<Vec3>>,
    ghost: Arc<Vec<[Vec3; 3]>>,
}

impl Default for Join {
    fn default() -> Self {
        Self {
            open: [true; 2],
            #[cfg(feature = "native")]
            asks: asks::Asks::default(),
            stands: Vec::new(),
            gold: Arc::default(),
            of: Of::default(),
            points: Arc::default(),
            ghost: Arc::default(),
        }
    }
}

/// "8.0 units apart, 0.6 up".
fn apart(looked: &Looked) -> String {
    let frame = &looked.join.frame;
    let up = match frame.rise {
        rise if rise.abs() < 0.05 => String::new(),
        rise => format!(", {:.1} {}", rise.abs(), if rise > 0.0 { "up" } else { "down" }),
    };
    format!("{:.1} units apart{up}", frame.length)
}

/// How a side is met: "Meets", or by how much it is short.
fn met(meets: &Meets) -> String {
    match meets {
        m if !m.is_met() => format!("{:.1} short", m.short),
        m if m.step.abs() > 0.05 => format!("Meets, {:.1} {}", m.step.abs(), if m.step > 0.0 { "over it" } else { "under it" }),
        _ => "Meets".to_owned(),
    }
}

/// The first side `made` stops short of, and by how much.
fn short(made: &Made) -> Option<(usize, f32)> {
    made.ends.iter().enumerate().find(|(_, m)| !m.is_met()).map(|(n, m)| (n, m.short))
}

/// What `made` is short of, in one line.
fn short_of(looked: &Looked, made: &Made) -> Option<String> {
    let (n, far) = short(made)?;
    Some(format!("It stops {far:.1} units short of {}. Fill closes that. It can be kept as it is.", looked.join.names[n]))
}

/// Says why, when it did not go.
fn or_say(cx: &mut Cx<'_, '_>, done: Result<(), String>) {
    if let Err(why) = done {
        cx.app.info(why);
    }
}

/// A side's row, and the way to let it go.
fn side(cx: &mut Cx<'_, '_>, n: usize) {
    let ui = cx.ui;
    let id = ["join-first", "join-second"][n];
    let [r, g, b, _] = INKS[n];
    let work = &cx.app.join.work;
    let Some(name) = work.side(n).map(|p| p.name.clone()) else {
        let does = "Drag roughly over the part of it that is to be joined. The edge there is found for you";
        return Row::new(id, SIDES[n]).list().swatch([r, g, b]).note("Not picked").does(does).says(ui);
    };
    let at_fault = matches!(work.between(), Between::Not(_, Some(side)) if *side == n);
    let mut row = Row::new(id, SIDES[n]).list().swatch([r, g, b]).note(&name).does("Drag over it again to pick another part. Hold Shift to add to it and Control to take away");
    if at_fault {
        row = row.icon(Icon::Warning).does("There is nothing of it here to join to: drag over another part");
    }
    let (_, let_go) = open_edges::row_with(ui, row, size::row(), id, ["Let go", "Lets this side go. The other one stays"]);
    if let_go {
        cx.app.join.work.let_go(n);
    }
}

/// Goes straight across, with nobody asked. `first` is the pane's one main
/// act, when nobody can be asked.
fn straight_button(cx: &mut Cx<'_, '_>, first: bool) {
    let ui = cx.ui;
    let why = cx.app.join_sides_off();
    let mut go = false;
    land::action_row(ui, |w, buttons| {
        let does = "Lays a floor from edge to edge, with walls and a roof where both sides have them. Nobody is asked for it";
        let button = Button::new("join-straight", "Straight across", does).tone(if first { Tone::Primary } else { Tone::Plain });
        go = buttons.show(button.off(why.as_deref()).width(w));
    });
    if go {
        let done = cx.app.join_straight();
        or_say(cx, done);
    }
}

/// How what is shown meets each side, with Fill where it is short.
fn ends(cx: &mut Cx<'_, '_>, looked: &Looked, made: &Made) {
    let ui = cx.ui;
    let mut fill = false;
    for (n, meets) in made.ends.iter().enumerate() {
        let id = ["join-end-first", "join-end-second"][n];
        let words = met(meets);
        let row = Row::new(id, &looked.join.names[n]).list().note(&words).does("How it ends at this side's edge");
        if meets.is_met() {
            let [r, g, b, _] = INKS[n];
            row.swatch([r, g, b]).says(ui);
            continue;
        }
        let row = row.icon(Icon::Warning);
        fill |= open_edges::row_with(ui, row, size::row(), id, ["Fill", "Takes its floor on to the edge, as wide and as thick as it is"]).1;
    }
    if fill {
        let done = cx.app.join_fill();
        or_say(cx, done);
    }
}

/// Keep it and Leave it, under what is shown.
fn keep_buttons(cx: &mut Cx<'_, '_>, again: bool) {
    let ui = cx.ui;
    let off = cx.app.structures_shut();
    let mut ask = None;
    land::action_row(ui, |w, buttons| {
        let count = 2.0 + f32::from(u8::from(again));
        let each = ((w - (count - 1.0) * space::word()) / count).floor().max(1.0);
        let keep = Button::new("join-keep", "Keep it", "Stands it in the map as one thing. One Undo takes it out").tone(Tone::Primary).key(Bound::Own("Return"));
        if buttons.show(keep.off(off).width(each)) {
            ask = Some(Ask::Keep);
        }
        let words = "Goes back to the two areas and your words, to change them and make four more";
        if again && buttons.show(Button::new("join-again", "Ask again", words).key(Bound::Own("Esc")).width(each)) {
            ask = Some(Ask::Back);
        }
        let leave = if again {
            Button::new("join-leave", "Leave it", "Lets the options, the two areas and your words go")
        } else {
            Button::new("join-leave", "Leave it", "Leaves the two areas as they are").key(Bound::Own("Esc"))
        };
        if buttons.show(leave.width(each)) {
            ask = Some(if again { Ask::Leave } else { Ask::Back });
        }
    });
    if let Some(ask) = ask {
        cx.studio.viewport.tools.join.asks(ask);
    }
}

/// Stands what is shown in the map, and takes Select with it in hand.
fn keep(cx: &mut Cx<'_, '_>) {
    let kept = cx.app.join_keep_shown().and_then(|id| {
        cx.app.take_world_tool(WorldTool::Select)?;
        cx.app.structure_name(id)
    });
    match kept {
        Ok(name) => cx.app.info(format!("{name} is one thing of the map now. \u{2318}Z takes it out.")),
        Err(why) => cx.app.info(why),
    }
}

impl Join {
    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        match cx.app.join.work.stage() {
            Stage::Asking => self.asking(cx),
            Stage::Straight => self.straight(cx),
            #[cfg(feature = "native")]
            Stage::Options => self.asks.options(cx),
            #[cfg(not(feature = "native"))]
            Stage::Options => {}
        }
    }

    fn sides(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let note = cx.app.join.work.looked().map_or_else(|| "two areas".to_owned(), |looked| apart(looked));
        form::band(ui, "join", "Join", &note, &mut self.open[0]);
        if !self.open[0] {
            return;
        }
        side(cx, 0);
        side(cx, 1);
        if let Some(why) = cx.app.structures_shut() {
            return land::say(ui, Level::Info, why);
        }
        match cx.app.join.work.between().clone() {
            Between::Nothing if cx.app.join.work.next_side() == Some(0) => land::say(ui, Level::Info, "Drag roughly over each side. You don't have to hit the edge itself"),
            Between::Nothing => land::say(ui, Level::Info, "Now drag roughly over the other side"),
            Between::Reading => {
                crate::perf::keep_drawing("the two sides of a join");
                land::progress(ui, None);
            }
            Between::Ready(_) => {}
            Between::Not(why, _) => land::say(ui, Level::Warning, &why),
        }
    }

    fn asking(&mut self, cx: &mut Cx<'_, '_>) {
        self.sides(cx);
        if cx.app.join.work.next_side().is_some() {
            return;
        }
        #[cfg(feature = "native")]
        let has_anyone = {
            let has = cx.app.join_has_anyone() != Some(false);
            if has {
                self.asks.draw(cx);
            }
            has
        };
        #[cfg(not(feature = "native"))]
        let has_anyone = false;
        form::band(cx.ui, "join-plain", "Without words", "", &mut self.open[1]);
        if self.open[1] {
            straight_button(cx, !has_anyone);
        }
        #[cfg(feature = "native")]
        if !has_anyone {
            self.asks.nobody(cx);
        }
    }

    /// What goes straight across, before it is kept.
    fn straight(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some((looked, made)) = cx.app.join_shown().map(|(looked, made)| (looked.clone(), made.clone())) else { return };
        form::band(ui, "join-shown", "Straight across", "not kept yet", &mut self.open[0]);
        if self.open[0] {
            properties::shown(ui, "join-names", Tip::new("Between", "What it goes from and to"), &looked.join.names.join(" and "));
            properties::shown(ui, "join-apart", Tip::new("Apart", "How far it is from edge to edge").note("World units"), &apart(&looked));
            properties::shown(ui, "join-faces", Tip::new("New faces", "Drawn and solid, in a thing of their own"), &thousands(made.faces.len()));
            ends(cx, &looked, &made);
            keep_buttons(cx, false);
        }
        takes::draw(cx, "join-limits", &mut self.open[1]);
        #[cfg(feature = "native")]
        if cx.app.join_has_anyone() == Some(false) {
            self.asks.nobody(cx);
        }
    }

    /// Puts what the picture shows together, each part of it again only when
    /// what it is made of is another.
    fn scene(&mut self, app: &App) -> Scene {
        let work = &app.join.work;
        let shown = app.join_shown();
        let stage = work.stage();
        let looked = shown.map(|(looked, _)| looked).or(work.looked());
        let picks = stage == Stage::Asking;
        let along = (picks && work.next_side().is_none() && self.sends()).then_some(work.ticked);
        let of = (looked.map_or(0, |l| Arc::as_ptr(l) as usize), shown.map_or(0, |(_, made)| made.faces.as_ptr() as usize), shown.map_or(0, |(_, made)| made.faces.len()), along);
        if std::mem::replace(&mut self.of, of) != of {
            let points = looked.zip(along).map(|(looked, along)| looked.join.points(&along));
            self.points = Arc::new(points.unwrap_or_default());
            let faces = shown.iter().flat_map(|(_, made)| &made.faces).map(|f| f.corners.map(|c| c.position));
            self.ghost = Arc::new(faces.collect());
        }
        if picks {
            self.follow_gold(app);
        }
        let side = |n: usize| {
            let picked = work.side(n)?;
            let edge = looked.map(|l| l.join.lips[n].outline.clone()).unwrap_or_default();
            Some(Side { cells: if picks { picked.cells.clone() } else { Arc::default() }, edge, at: picked.middle, name: picked.name.clone() })
        };
        Scene {
            open: if picks && work.next_side().is_some() { self.gold.clone() } else { Arc::default() },
            sides: [side(0), side(1)],
            points: self.points.clone(),
            ghost: self.ghost.clone(),
            solid: stage == Stage::Options,
            said: said(shown),
            keys: keys(app),
        }
    }

    /// Whether there is anyone the points would go to.
    #[cfg(feature = "native")]
    fn sends(&self) -> bool {
        self.asks.is_drawn()
    }

    #[cfg(not(feature = "native"))]
    fn sends(&self) -> bool {
        false
    }

    fn follow_gold(&mut self, app: &App) {
        let stands = stands(&app.session);
        if self.stands != stands {
            self.gold = Arc::new(app.standing.open_lines());
            self.stands = stands;
        }
    }
}

fn stands(session: &Session) -> Stands {
    let each = session.stood().iter().map(|s| {
        let [x, y, z] = s.position.map(f32::to_bits);
        (s.id, [x, y, z, s.yaw.to_bits()], Arc::as_ptr(&s.faces) as usize)
    });
    each.collect()
}

/// Where what is shown stops short.
fn said(shown: Option<(&Arc<Looked>, &Made)>) -> Vec<Said> {
    let Some((looked, made)) = shown else { return Vec::new() };
    let one = |(n, m): (usize, &Meets)| {
        let [a, b] = looked.join.lips[n].line;
        let at = std::array::from_fn(|k| 0.5 * (a[k] + b[k]));
        Said { at, words: format!("{:.1} short of {}", m.short, looked.join.names[n]), warns: true }
    };
    made.ends.iter().enumerate().filter(|(_, m)| !m.is_met()).map(one).collect()
}

fn keys(app: &App) -> Keys {
    let work = &app.join.work;
    if app.join_shown().is_none() {
        return match work.stage() {
            _ if app.join_is_working() => Keys::Making,
            Stage::Asking if work.next_side() != Some(0) || work.side(1).is_some() => Keys::Added,
            _ => Keys::Picking,
        };
    }
    let there = |t: &crate::app::join::Turn| matches!(t, crate::app::join::Turn::In(_));
    let all = app.join_turns().iter().filter(|t| there(t)).count();
    if work.stage() == Stage::Straight || all == 0 {
        return Keys::Shown(None);
    }
    let n = app.join_turns().iter().take(work.shown() + 1).filter(|t| there(t)).count();
    Keys::Shown(Some([n, all]))
}

impl Hand for Join {
    fn tool(&self) -> WorldTool {
        WorldTool::Join
    }

    fn icon(&self) -> Icon {
        Icon::Join
    }

    fn name(&self) -> &'static str {
        "Join"
    }

    fn does(&self) -> &'static str {
        "Makes what goes between two areas you drag over"
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("join", "Join", Icon::Join, Place::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        Area::here(ui, room).scroll(ui, "##join-pane", |body| body.put(|_| self.draw(cx)));
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let work = &app.join.work;
        if let Some((looked, made)) = app.join_shown() {
            return Some((made.answer.name.clone(), apart(looked)));
        }
        let looked = work.looked()?;
        Some((looked.join.names.join(" and "), apart(looked)))
    }

    fn status(&self, app: &App) -> Status {
        let work = &app.join.work;
        let hint = match (work.stage(), app.join_shown()) {
            (Stage::Options, Some((looked, made))) => {
                let through = "[ and ] go through the options. Return keeps the one that is shown. Escape goes back to your words.";
                short_of(looked, made).unwrap_or_else(|| through.to_owned())
            }
            (Stage::Options, None) => "The options show here as they come. Escape stops those that are not in.".to_owned(),
            (Stage::Straight, _) => "Return keeps it. Escape leaves it.".to_owned(),
            (Stage::Asking, _) if work.next_side() == Some(0) => "Drag roughly over each side. Escape puts the tool away.".to_owned(),
            (Stage::Asking, _) if work.next_side().is_some() => "Drag roughly over the other side. Shift adds to the first, Control takes away, Escape lets it go.".to_owned(),
            #[cfg(feature = "native")]
            (Stage::Asking, _) if self.sends() => "The white points go along with it. Drag over a side again to pick another part of it.".to_owned(),
            (Stage::Asking, _) => "Drag over a side again to pick another part of it. Escape lets one go.".to_owned(),
        };
        let cells = match keys(app) {
            Keys::Shown(Some([n, all])) => {
                let cell = |id, words: String, does, acts| Cell { id, words, does, acts };
                vec![
                    cell("join-previous", "Previous".to_owned(), "Shows the option before. The key is [", true),
                    cell("join-which", format!("{n} of {all}"), "Which option is in the picture", false),
                    cell("join-next", "Next".to_owned(), "Shows the next option. The key is ]", true),
                ]
            }
            _ => Vec::new(),
        };
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "join-previous" => cx.app.join_step(-1),
            "join-next" => cx.app.join_step(1),
            _ => {}
        }
    }

    fn taken(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.disarm();
    }

    /// The sides, the words and the options stay for when it is taken again.
    fn put_away(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.tools.join.put_away();
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        cx.app.follow_join();
        cx.app.join_show_first();
        let scene = self.scene(cx.app);
        let holds = cx.app.join.work.holds();
        let tool = &mut cx.studio.viewport.tools.join;
        (tool.on, tool.holds, tool.scene) = (true, holds, scene);
    }

    fn drawn(&mut self, cx: &mut Cx<'_, '_>) {
        match cx.studio.viewport.tools.join.asked() {
            Some(Ask::Drag(drag, way)) => {
                let done = cx.app.join_drag(&drag, way).map(drop);
                or_say(cx, done);
            }
            Some(Ask::Step(by)) => cx.app.join_step(by),
            Some(Ask::Keep) => keep(cx),
            Some(Ask::Back) => cx.app.join_back(),
            Some(Ask::Leave) => cx.app.join_leave(),
            None => {}
        }
    }
}

/// What a kept one was made of, in Properties, while it is known.
pub(super) fn made_of(cx: &mut Cx<'_, '_>, id: u32, open: &mut bool) {
    let ui = cx.ui;
    let Some(kept) = cx.app.join_kept(id).cloned() else { return };
    form::band(ui, "joined", "Joined", "", open);
    if !*open {
        return;
    }
    properties::shown(ui, "joined-between", Tip::new("Between", "What it goes from and to"), &kept.between.join(" and "));
    let who = kept.who.as_deref().unwrap_or("Nobody: straight across");
    properties::shown(ui, "joined-by", Tip::new("Made by", "Who made it"), who);
    if !kept.words.is_empty() {
        properties::shown(ui, "joined-words", Tip::new("Asked for", "What was said of it"), &kept.words);
    }
    let mut again = false;
    land::action_row(ui, |w, buttons| {
        again = buttons.show(Button::new("joined-again", "Ask again", "Takes Join with the same two areas and your words. This one stays").width(w));
    });
    if again {
        let done = cx.app.join_again(id);
        or_say(cx, done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_end_says_whether_it_meets_and_by_how_much_it_does_not() {
        let end = |short, step| met(&Meets { short, step });
        assert_eq!([end(0.0, 0.0), end(0.9, 0.0), end(0.0, 0.2)], ["Meets", "0.9 short", "Meets, 0.2 over it"]);
    }
}
