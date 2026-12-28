//! **Build it here** (docs/apps/studio/design/model.md, "States"): the
//! pieces a thing's first model is put together of, on the squares of the
//! ground where the picture will be, with what is picked of them in
//! Properties. A piece of a game model comes first and an outline that is
//! drawn second. Nothing of the thing changes until it is built, which goes
//! to Shape. The pieces are `app::model_build`.
use std::sync::Arc;

use dear_imgui_rs::{Key, Ui};
use map::{FourCC, TagId};
use scenario_edit::geometry::Camera;

use super::parts::{actions, property, short, thousands, words_in};
use super::picture::texels;
use super::{Bench, Desk, free};
use crate::app::App;
use crate::app::art_reads::is_reading;
use crate::app::frame::plural;
use crate::app::map_pack::Picture;
use crate::app::model_build::{Body, Drawn, Inks, Pieces, SIZES, TALL, on_level, outline_refusal};
use crate::app::model_view::Orbit;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::field::{Change, Number, Vector};
use crate::ui::kit::form::band;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::marks::Over;
use crate::ui::kit::pad::Does;
use crate::ui::kit::row::Row;
use crate::ui::kit::stage::{Stage, StageHit};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::screens::pick::Pick;
use crate::ui::shell::Cx;

/// Where the picture is kept, and the longest it is drawn.
const KEPT: &str = "model-build";
const LONGEST: u32 = 1400;
/// The list of the models to take a piece of.
const LIST: &str = "##model-build-list";
/// How near a press is to the first corner to close the outline, in points.
const CLOSES: f32 = 10.0;

/// What the status bar says meanwhile.
pub(super) const HINT: &str = "Click a piece to pick it, and drag it along the ground. Nothing is changed until you build it. That is one step of Undo.";
/// Why the way to it rests, beside what rests bringing in a file.
pub(super) const REFUSAL: Option<&str> = None;

/// A piece that is dragged along the ground.
#[derive(Clone, Copy, Debug)]
struct Grab {
    piece: usize,
    /// Where it was taken hold of, and where the piece was then.
    from: [f32; 3],
    at: [f32; 3],
    moves: bool,
}

/// What the picture was drawn of: the pieces, from where, and how big.
type DrawnOf = (u64, Orbit, [u32; 2]);

#[derive(Default)]
pub(in crate::ui::screens) struct Build {
    pick: Pick,
    /// The model whose parts are listed.
    from: Option<Pieces>,
    /// The one whose bytes are on their way.
    wants: Option<TagId>,
    grab: Option<Grab>,
    picture: Option<(DrawnOf, Arc<Picture>)>,
}

/// Whether pieces are put together for `tag`.
pub(super) fn shows(app: &App, tag: TagId) -> bool {
    app.model_view.build.as_ref().is_some_and(|(on, body)| *on == tag && body.open)
}

/// `size` with its longer side no more than [`LONGEST`].
fn capped(size: [u32; 2]) -> [u32; 2] {
    let long = size[0].max(size[1]);
    if long <= LONGEST { size } else { size.map(|s| (s * LONGEST / long).max(1)) }
}

/// The picture is of what was before: it is drawn again.
fn again_soon(was: (u64, Orbit), body: &Body) {
    if was != (body.rev(), body.orbit) {
        crate::perf::keep_drawing("pieces put together");
    }
}

/// Closes the outline that is drawn, five squares tall.
fn close(cx: &mut Cx<'_, '_>, desk: &mut Desk, body: &mut Body) {
    let Some(round) = body.drawing.clone() else { return };
    let tall = body.square() * 5.0;
    match body.draw_piece(Drawn { round, tall }) {
        Ok(()) => (body.drawing, desk.refused) = (None, None),
        Err(why) => desk.said(cx.app, &why),
    }
}

impl Build {
    /// Shows the pieces put together for `tag`: those that were left, or
    /// a box, one unit across.
    pub(super) fn begin(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, tag: TagId) {
        desk.refused = None;
        match &mut cx.app.model_view.build {
            Some((on, body)) if *on == tag => body.open = true,
            other => {
                *other = Some((tag, Body::boxed()));
                (self.from, self.wants) = (None, None);
            }
        }
        (self.grab, self.picture) = (None, None);
        cx.show_pane("properties");
    }

    /// The pieces, in the place of the picture.
    pub(super) fn document(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk) {
        let Some((tag, mut body)) = cx.app.model_view.build.take() else { return };
        let was = (body.rev(), body.orbit);
        let ui = cx.ui;
        Area::here(ui, cx.room).draw(ui, |area| self.stage(cx, desk, &mut body, area));
        again_soon(was, &body);
        cx.app.model_view.build = Some((tag, body));
    }

    /// The pieces of a model no tag has yet, over `area`: a new asset's
    /// (`ui::screens::asset`). `refused` is why the last thing was not done.
    #[cfg(feature = "native")]
    pub(in crate::ui::screens) fn stage_of(&mut self, cx: &mut Cx<'_, '_>, refused: &mut Option<String>, body: &mut Body, area: Area) {
        let was = (body.rev(), body.orbit);
        let mut desk = Desk::default();
        self.stage(cx, &mut desk, body, area);
        *refused = desk.refused.or(refused.take());
        again_soon(was, body);
    }

    /// Their properties, with no button that ends it. Why it can't be built
    /// yet.
    #[cfg(feature = "native")]
    pub(in crate::ui::screens) fn side_of(&mut self, cx: &mut Cx<'_, '_>, refused: &mut Option<String>, body: &mut Body) -> Option<String> {
        let was = (body.rev(), body.orbit);
        let mut desk = Desk::default();
        self.lists(cx, &mut desk, body);
        *refused = desk.refused.or(refused.take());
        again_soon(was, body);
        waits(body)
    }

    fn stage(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, body: &mut Body, area: Area) {
        let ui = cx.ui;
        let room = area.size();
        let (corner, _) = area.corners();
        let size = capped(texels(ui, room));
        let aspect = size[0] as f32 / size[1].max(1) as f32;
        let camera = body.orbit.camera(body.frame(), size);
        let key = (body.rev(), body.orbit, size);
        if self.picture.as_ref().is_none_or(|(was, _)| *was != key) {
            let canvas = body.picture(&camera, size, Inks { ground: Some(t::GROUND_LINE), picked: t::MESH_FACE });
            self.picture = Some((key, Arc::new(Picture { width: canvas.width, height: canvas.height, rgba: canvas.rgba })));
        }
        let picture = self.picture.as_ref().and_then(|(_, p)| cx.studio.map_list.picture(cx.gpu, KEPT, p));
        let does = if body.drawing.is_some() { "Click to put a corner of the outline down. Drag to turn it, scroll to go nearer" } else { "Click a piece to pick it, and drag the one that is picked along the ground. Drag to turn it, scroll to go nearer" };
        let stage = Stage { id: "model-build", tip: Tip::new("The pieces", does), picture, icon: Icon::Crate, words: "", busy: false };
        let hit = stage.show_as(ui, room, &[], Some(Does { slides: true, picked: Some("Shows it whole") }));
        let mouse = ui.io().mouse_pos();
        let uv = [0, 1].map(|i| (mouse[i] - corner[i]) / room[i].max(1.0));
        if body.drawing.is_some() {
            self.grab = None;
            if let Some(at) = hit.at {
                press(cx, desk, body, &camera, aspect, at);
            }
        } else {
            self.drags(body, &hit, &camera, aspect, uv);
            if let Some(at) = hit.at {
                body.pick(body.at(&camera, aspect, at).map(|(n, _)| n));
            }
        }
        if hit.moved() {
            // A drag is the piece's while there is one in hand.
            let turn = if self.grab.is_some() { hit.flown } else { hit.turn };
            body.orbit.slide(&camera, room, hit.slid);
            body.orbit.turn(turn, hit.nearer);
        }
        if hit.picked {
            body.fit();
        }
        if cx.focused && free(ui) {
            self.keys(cx, desk, body);
        }
        let over = Over::new(corner, room);
        outline(&over, body, &camera, aspect, hit.touch.hovered.then_some(uv));
        if body.drawing.is_some() {
            over.hint(ui, "Click to put corners down. Return, or a click on the first one, closes it");
        } else if body.pieces().is_empty() {
            over.hint(ui, "Take a piece of a game model at the right, or draw one");
        }
        if let (Some(n), Some((lo, hi))) = (body.picked(), body.bounds()) {
            let long = [0, 1, 2].map(|i| structure_import::model::length(hi[i] - lo[i])).join(" by ");
            over.facts(ui, &body.pieces()[n].name, &format!("all of it is {long}"));
        }
    }

    /// Moves the piece that is picked while it is dragged.
    fn drags(&mut self, body: &mut Body, hit: &StageHit, camera: &Camera, aspect: f32, uv: [f32; 2]) {
        if hit.touch.pressed {
            let under = body.at(camera, aspect, uv).filter(|(n, _)| body.picked() == Some(*n));
            self.grab = under.map(|(n, from)| Grab { piece: n, from, at: body.pieces()[n].at, moves: false });
        }
        let Some(grab) = self.grab.as_mut() else { return };
        if !hit.touch.held {
            self.grab = None;
            return;
        }
        // A press that has not gone far yet may be a click.
        grab.moves |= hit.turn != hit.flown;
        if grab.moves
            && let Some(to) = on_level(camera, aspect, uv, grab.from[2])
        {
            let at = [grab.at[0] + to[0] - grab.from[0], grab.at[1] + to[1] - grab.from[1], grab.at[2]];
            if body.pieces().get(grab.piece).is_some_and(|p| p.at != at) {
                body.change(grab.piece, |p| p.at = at);
            }
        }
    }

    fn keys(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, body: &mut Body) {
        let ui = cx.ui;
        let io = ui.io();
        let command = io.key_ctrl() || io.key_super();
        if let Some(round) = &mut body.drawing {
            if ui.is_key_pressed(Key::Backspace) {
                round.pop();
            } else if ui.is_key_pressed(Key::Escape) {
                body.drawing = None;
            } else if ui.is_key_pressed(Key::Enter) {
                close(cx, desk, body);
            }
            return;
        }
        let picked = body.picked();
        if command {
            if let Some(n) = picked.filter(|_| ui.is_key_pressed(Key::D)) {
                body.again(n);
            }
            return;
        }
        if ui.is_key_pressed(Key::F) {
            body.fit();
        }
        if let Some(n) = picked.filter(|_| ui.is_key_pressed(Key::Delete) || ui.is_key_pressed(Key::Backspace)) {
            body.remove(n);
        }
    }

    /// Properties: the pieces, what is picked of them, and building it.
    pub(super) fn side(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk) {
        let Some((tag, mut body)) = cx.app.model_view.build.take() else { return };
        let was = (body.rev(), body.orbit);
        let built = self.panel(cx, desk, tag, &mut body);
        again_soon(was, &body);
        if built {
            (self.from, self.picture) = (None, None);
        } else {
            cx.app.model_view.build = Some((tag, body));
        }
    }

    /// Whether it was built.
    fn panel(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, tag: TagId, body: &mut Body) -> bool {
        let ui = cx.ui;
        self.lists(cx, desk, body);
        let off = cx.app.mesh_refusal(tag).or_else(|| waits(body));
        let mut action = None;
        actions(ui, space::WORD, [
            Button::new("build-make", "Build it", "Makes one model of the pieces, each a part of it, and goes to Shape").tone(if off.is_none() { Tone::Primary } else { Tone::default() }).off(off.as_deref()),
            Button::new("build-back", "Not this", "Goes back to the ways to start one. The pieces stay until another level is opened"),
        ], |n| action = Some(n));
        if action == Some(1) {
            body.open = false;
        }
        action == Some(0) && self.make(cx, desk, tag, body)
    }

    /// The pieces, where more come from, and what is picked of them.
    fn lists(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, body: &mut Body) {
        let ui = cx.ui;
        let mut open = true;
        band(ui, "build-pieces", "Pieces", &body.pieces().len().to_string(), &mut open);
        self.pieces(cx, body);
        self.sources(cx, desk, body);
        if let Some(n) = body.picked() {
            numbers(ui, body, n);
        }
        if body.of_the_disc() {
            words_in(ui, "Pieces of the game's models come from your disc, so a package with this model stays on this machine. What you draw is yours.");
        }
    }

    fn make(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, tag: TagId, body: &Body) -> bool {
        match cx.app.build_model(tag, body) {
            Ok((_, changes)) => {
                (desk.refused, desk.brought) = (None, true);
                cx.app.model_view.state.set_bench(Bench::Shape);
                cx.app.info(said(&changes));
                true
            }
            Err(why) => {
                desk.said(cx.app, &why);
                false
            }
        }
    }

    fn pieces(&mut self, cx: &mut Cx<'_, '_>, body: &mut Body) {
        let ui = cx.ui;
        let picked = body.picked();
        let (mut pick, mut out) = (None, None);
        for (n, piece) in body.pieces().iter().enumerate() {
            let icon = if piece.drawn.is_some() { Icon::Extrude } else { Icon::Mesh };
            let id = format!("build-piece-{n}");
            let note = plural(piece.triangles(), "triangle", "triangles");
            let row = Row::new(&id, &piece.name).icon(icon).note(&note).list().selected(picked == Some(n), cx.focused);
            let hit = row.does("Picks it, to move, turn and size it").trail_on_hover(Icon::Remove, "Take it out", "Takes the piece out of what is built").show(ui);
            if hit.trail {
                out = Some(n);
            } else if hit.clicked {
                pick = Some(n);
            }
        }
        if let Some(n) = out {
            self.grab = None;
            body.remove(n);
        } else if pick.is_some() {
            body.pick(pick);
        }
        if body.pieces().is_empty() {
            words_in(ui, "None yet. Take a part of any model on the level, with its pictures, or draw one of your own.");
        }
    }

    /// Where the pieces come from: the models of the game, and then drawing.
    fn sources(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, body: &mut Body) {
        let ui = cx.ui;
        let first = if body.pieces().is_empty() { Tone::Primary } else { Tone::default() };
        let outline = if let Some(round) = &body.drawing {
            Button::new("build-close", "Close it", "Joins the last corner to the first and pulls the outline up").key(Bound::Own("Return")).off(outline_refusal(round))
        } else {
            Button::new("build-draw", "Draw one", "Click corners on the ground, and pull the outline up").icon(Icon::Extrude)
        };
        actions(ui, space::ICON, [
            Button::new("build-take", "Take a piece", "Lists the models of the level, to take parts of one").icon(Icon::Search).tone(first),
            outline,
            Button::new("build-box", "Add a box", "Puts a box one unit across in the middle").icon(Icon::Crate),
        ], |n| {
            if n == 0 {
                self.pick.open(ui, LIST);
            } else if n == 2 {
                body.drawing = None;
                body.add_box();
            } else if body.drawing.is_some() {
                close(cx, desk, body);
            } else {
                body.drawing = Some(Vec::new());
                body.pick(None);
            }
        });
        if let Some(path) = self.pick.show(ui, cx.app.shown_tags(), LIST, &[FourCC(*b"hlmt")], "") {
            let doc = cx.app.shown_tags();
            let from = doc.tags().iter().find(|t| t.group == FourCC(*b"hlmt") && t.name.eq_ignore_ascii_case(&path)).map(|t| t.id);
            match from {
                Some(from) => self.wants = Some(from),
                None => desk.said(cx.app, &format!("{} is not on the level", short(&path))),
            }
        }
        if let Some(from) = self.wants {
            match cx.app.pieces_of(from) {
                Err(why) if is_reading(&why) => {
                    crate::perf::keep_drawing("parts of a model");
                    words_in(ui, &why);
                }
                got => {
                    self.wants = None;
                    match got {
                        Ok(from) => (self.from, desk.refused) = (Some(from), None),
                        Err(why) => desk.said(cx.app, &why),
                    }
                }
            }
        }
        let Some(from) = &self.from else { return };
        let mut open = true;
        let count = from.list().count();
        band(ui, "build-parts", &format!("Parts of the {}", from.name), &count.to_string(), &mut open);
        let mut take = None;
        if count > 1 && Row::new("build-part-all", "All of it").icon(Icon::Volume).list().does("Takes every part, as one piece").show(ui).clicked {
            take = Some(None);
        }
        for (n, (name, triangles)) in from.list().enumerate() {
            let id = format!("build-part-{n}");
            if Row::new(&id, name).icon(Icon::Add).note(&thousands(triangles)).list().does("Takes this part, where it is in its model").show(ui).clicked {
                take = Some(Some(n));
            }
        }
        if let Some(part) = take {
            body.drawing = None;
            body.add(from, part);
        }
    }
}

/// Why `body` can't be made a model yet.
fn waits(body: &Body) -> Option<String> {
    if body.pieces().is_empty() {
        return Some("There is no piece yet".to_owned());
    }
    body.drawing.is_some().then(|| "Close the outline first, or leave it with Escape".to_owned())
}

/// What is said once it is built.
fn said(changes: &[String]) -> String {
    const SAID: usize = 2;
    let mut words = "It is built. Save puts it in your package".to_owned();
    if !changes.is_empty() {
        words += &format!(". Changed to make it a model: {}", changes.iter().take(SAID).cloned().collect::<Vec<_>>().join("; "));
    }
    if changes.len() > SAID {
        words += &format!("; and {} more", changes.len() - SAID);
    }
    words
}

/// A press while an outline is drawn: another corner, or the end of it.
fn press(cx: &mut Cx<'_, '_>, desk: &mut Desk, body: &mut Body, camera: &Camera, aspect: f32, at: [f32; 2]) {
    let room = cx.room;
    let round = body.drawing.as_deref().unwrap_or_default();
    let first = round.first().and_then(|p| camera.project([p[0], p[1], 0.0], aspect));
    if round.len() > 2 && first.is_some_and(|p| ((p[0] - at[0]) * room[0]).hypot((p[1] - at[1]) * room[1]) < CLOSES) {
        return close(cx, desk, body);
    }
    let Some(to) = on_level(camera, aspect, at, 0.0).map(|p| body.snapped(p)) else { return };
    if let Some(round) = body.drawing.as_mut().filter(|r| r.last() != Some(&to)) {
        round.push(to);
    }
}

/// The outline so far, with the line the next corner would make.
fn outline(over: &Over, body: &Body, camera: &Camera, aspect: f32, uv: Option<[f32; 2]>) {
    let Some(round) = &body.drawing else { return };
    let on = |p: &[f32; 2]| camera.project([p[0], p[1], 0.0], aspect);
    let next = uv.and_then(|uv| on_level(camera, aspect, uv, 0.0)).map(|p| body.snapped(p));
    let dots: Vec<[f32; 2]> = round.iter().filter_map(on).collect();
    let sides: Vec<_> = round.windows(2).filter_map(|w| Some([on(&w[0])?, on(&w[1])?])).collect();
    over.lines(&sides, t::ACCENT, true);
    if let (Some(last), Some(next)) = (dots.last(), next.as_ref().and_then(on)) {
        over.dashed(&[[*last, next]], t::ACCENT);
    }
    over.dots(&dots, t::ACCENT);
    if let Some(next) = next.as_ref().and_then(on) {
        over.dots(&[next], t::MARK);
    }
}

/// Where the piece that is picked is, how it is turned and how big it is.
fn numbers(ui: &Ui, body: &mut Body, n: usize) {
    let piece = &body.pieces()[n];
    let mut open = true;
    band(ui, "build-picked", &piece.name, "", &mut open);
    let (mut at, mut turn, mut size) = (piece.at, piece.turn, piece.size);
    let mut tall = piece.drawn.as_ref().map(|d| d.tall);
    let mut changed = false;
    let tip = Tip::new("Place", "How far it is from where it was: forward, left and up, in world units");
    property(ui, "build-place", tip, "", None, |w| {
        let place = Vector { id: "build-place-field", tip, width: w, speed: 0.005, decimals: 3, unit: "", steers: false, change: Change::None, off: None };
        changed |= place.show(ui, &mut at).changed;
    });
    let tip = Tip::new("Turn", "Turned about its own middle, seen from above");
    property(ui, "build-turn", tip, "", None, |w| changed |= Number::new("build-turn-field", tip, w).step(1.0, 1).unit("\u{b0}").show(ui, &mut turn));
    let tip = Tip::new("Size", "Times as big as it was, from its foot");
    property(ui, "build-size", tip, "", None, |w| changed |= Number::new("build-size-field", tip, w).step(0.01, 2).unit("\u{d7}").ends(SIZES).show(ui, &mut size));
    if changed {
        body.change(n, |p| (p.at, p.turn, p.size) = (at, turn, size));
    }
    if let Some(tall) = &mut tall {
        let tip = Tip::new("Tall", "How far the outline is pulled up, in world units");
        let mut pulled = false;
        property(ui, "build-tall", tip, "", None, |w| pulled = Number::new("build-tall-field", tip, w).step(0.005, 3).ends(TALL).show(ui, tall));
        if pulled {
            body.pull(n, *tall);
        }
    }
    actions(ui, space::ICON, [
        Button::new("build-again", "Another like it", "Puts a copy of it beside it").icon(Icon::Duplicate).key(Bound::Own("Cmd+D")),
        Button::new("build-out", "Take it out", "Takes the piece out of what is built").icon(Icon::Remove).key(Bound::Own("Delete")),
    ], |action| {
        if action == 0 {
            body.again(n);
        } else {
            body.remove(n);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_no_longer_than_it_need_be() {
        assert_eq!(capped([800, 600]), [800, 600]);
        assert_eq!(capped([2800, 1400]), [1400, 700]);
        assert_eq!(capped([4000, 1]), [1400, 1]);
    }

    #[test]
    fn what_was_changed_is_said_with_no_more_than_two_of_it() {
        assert!(!said(&[]).contains("Changed"));
        let all = ["a", "b", "c"].map(str::to_owned);
        assert!(said(&all[..2]).ends_with("a; b"));
        assert!(said(&all).ends_with("a; b; and 1 more"));
    }
}
