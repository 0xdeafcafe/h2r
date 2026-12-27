//! A camera track (docs/apps/studio/camera-tracks.md, "The editor"): where the
//! camera stands behind a unit for every way it can look, as points one
//! after another from straight down to straight up. The picture shows them
//! from the side; the list, the values of the one picked and the checks are
//! in panes round it. The picture, the list, the World's handles and
//! `camera_track.*` share one selection and one undo
//! (`app::assets::camera_track`).

mod lists;
mod side;
#[cfg(test)]
mod tests;

use dear_imgui_rs::{Key, Ui};
use jma::camera_track::{self as ct, Point, Severity};

use crate::app::assets::CopyRefusal;
use crate::app::assets::camera_track::{self as track, Anchor, PointEdit};
use crate::app::patch_store::package_label;
use crate::app::shell::Page;
use crate::app::{App, Doc};
use crate::ui::interact;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::Number;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::sweep::{Grip, Place as Spot, Sweep};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::kit::{bar, feedback};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const POINT: &str = "point";
const TRACK: &str = "track";
const POINTS: &str = "points";
const CHECK: &str = "check";
const SOURCE: &str = "source";
/// The menu of the point that is picked.
const MENU: &str = "##track-point-menu";
/// Degrees a notch of the wheel turns the camera.
const NOTCH: f32 = 5.0;
/// The pitch under the picture, with the room round it.
const PITCH_H: f32 = size::FIELD + 2.0 * space::ICON;

/// The track in front, as this frame draws it.
#[derive(Clone, Debug)]
struct Now {
    doc: Doc,
    /// Its package's item.
    asset: String,
    package: String,
    /// Its tag's path.
    path: String,
    points: Vec<Point>,
    findings: Vec<ct::Finding>,
    on: Option<usize>,
    /// Which way the camera looks now, in degrees up.
    pitch: f32,
    anchor: Option<Anchor>,
    live: Option<String>,
    said: Option<String>,
}

#[derive(Default)]
pub(in crate::ui) struct CameraTrack {
    /// The frame it was last made ready in.
    frame: Option<usize>,
    now: Option<Now>,
    /// A track that could not be read, and why.
    refused: Option<(String, String)>,
    grip: Grip,
    /// A value of the point is being dragged or typed.
    holding: bool,
    side: side::Side,
    /// The column the points are in the order of, and whether from the top
    /// down.
    sorted: Option<(usize, bool)>,
}

fn doc(page: Page) -> Option<Doc> {
    let Page::Doc(doc) = page else { return None };
    Some(doc)
}

/// What can be done to the points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    After,
    Before,
    Remove,
    TradeBefore,
    TradeAfter,
    Flip,
}

impl Does {
    const ALL: [Does; 6] = [Does::After, Does::Before, Does::Remove, Does::TradeBefore, Does::TradeAfter, Does::Flip];

    /// Its id, its words, what it does and its icon.
    fn words(self) -> (&'static str, &'static str, &'static str, Option<Icon>) {
        match self {
            Does::After => ("after", "Add a point after", "Halfway to the next one", Some(Icon::Add)),
            Does::Before => ("before", "Add a point before", "Halfway to the one before", Some(Icon::Insert)),
            Does::Remove => ("remove", "Remove the point", "The camera goes straight from the one before to the one after", Some(Icon::Delete)),
            Does::TradeBefore => ("trade-before", "Trade places with the one before", "Each keeps its pitch, so they stay in order", None),
            Does::TradeAfter => ("trade-after", "Trade places with the one after", "Each keeps its pitch, so they stay in order", None),
            Does::Flip => ("flip", "Flip every point", "Turns every pitch over. A Halo 1 track falls where this game needs it to rise", Some(Icon::Mirror)),
        }
    }

    /// Why it can't be done with point `on` picked, if it can't.
    fn off(self, points: &[Point], on: Option<usize>) -> Option<&'static str> {
        if self == Does::Flip {
            return points.is_empty().then_some("It has no points");
        }
        let Some(i) = on else { return Some("Pick a point first") };
        let full = points.len() >= *ct::RETAIL_POINTS.end();
        match self {
            Does::After | Does::Before if full => Some("A track has 13 points at most"),
            Does::After => track::between(points, i).is_none().then_some("It looks straight up: add one before it"),
            Does::Before if i == 0 => track::before_first(points).is_none().then_some("It looks straight down: add one after it"),
            Does::Remove => (points.len() <= *ct::RETAIL_POINTS.start()).then_some("A track has 9 points at least"),
            Does::TradeBefore => (i == 0).then_some("It is the first one"),
            Does::TradeAfter => (i + 1 >= points.len()).then_some("It is the last one"),
            Does::Before | Does::Flip => None,
        }
    }

    /// The edit, and the point that is picked after it.
    fn edit(self, points: &[Point], on: Option<usize>) -> Option<(PointEdit, Option<usize>)> {
        if self.off(points, on).is_some() {
            return None;
        }
        if self == Does::Flip {
            return Some((PointEdit::Flip, on));
        }
        let i = on?;
        Some(match self {
            Does::After => (PointEdit::Insert { after: Some(i) }, Some(i + 1)),
            Does::Before => (PointEdit::Insert { after: i.checked_sub(1) }, Some(i)),
            Does::Remove => (PointEdit::Remove(i), Some(i.min(points.len().saturating_sub(2)))),
            // The place that was picked stays picked.
            Does::TradeBefore => (PointEdit::Swap(i - 1), Some(i - 1)),
            Does::TradeAfter => (PointEdit::Swap(i), Some(i + 1)),
            Does::Flip => return None,
        })
    }
}

fn report(app: &mut App, r: Result<(), CopyRefusal>) {
    if let Err(e) = r {
        let why = track::refusal_text(&e);
        app.error(format!("Camera track: {why}"));
        track::with(|s| s.said = Some(why));
    }
}

/// `edit` as one step, written.
fn change(app: &mut App, asset: &str, edit: &PointEdit) -> bool {
    let done = app.camera_track_edit(asset, edit).map(drop);
    let landed = done.is_ok();
    report(app, done);
    landed
}

/// Does `does` to the point that is picked.
fn run(app: &mut App, asset: &str, does: Does) {
    let (points, on) = track::with(|e| (e.track.points.clone(), e.selected));
    let Some((edit, then)) = does.edit(&points, on) else { return };
    if change(app, asset, &edit) {
        track::with(|e| e.selected = then);
    }
}

fn pick(on: Option<usize>) {
    track::with(|e| e.selected = on);
}

/// The menu `id` of the point that is picked, here and in the World.
pub(crate) fn point_menu(ui: &Ui, app: &mut App, asset: &str, id: &str) {
    let Some(_menu) = menu::here(ui, id) else { return };
    let (points, on) = track::with(|e| (e.track.points.clone(), e.selected));
    let Some(i) = on.filter(|i| *i < points.len()) else { return };
    menu::group(ui, &format!("Point {i} of {}", points.len()));
    let mut asked = None;
    for does in Does::ALL {
        if does == Does::Flip {
            menu::rule(ui);
        }
        let (name, words, says, icon) = does.words();
        let id = format!("track-{name}");
        let mut row = MenuRow::new(&id, words).does(says).off(does.off(&points, on));
        if let Some(icon) = icon {
            row = row.icon(icon);
        }
        if does == Does::Remove {
            row = row.key(Bound::Focused("Delete"));
        }
        if row.show(ui) {
            asked = Some(does);
        }
    }
    if let Some(does) = asked {
        run(app, asset, does);
    }
}

/// A point in words.
fn said(i: usize, p: &Point) -> String {
    let [forward, left, up] = p.position;
    format!("Point {i}: {:.1}\u{b0}, {forward:.2} forward, {left:.2} left, {up:.2} up", p.pitch().to_degrees())
}

/// Something is wrong with point `i`.
fn wrong(findings: &[ct::Finding], i: usize) -> bool {
    findings.iter().any(|f| f.point == Some(i) && f.severity == Severity::Error)
}

impl CameraTrack {
    /// The track in front opened and read, once a frame by whichever part
    /// draws first.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, app) = (cx.ui, &mut *cx.app);
        if self.frame.replace(ui.frame_count()) == Some(ui.frame_count()) {
            return;
        }
        self.now = None;
        let Some((doc, asset)) = doc(cx.page).and_then(|d| Some((d, app.camera_track_tab(d)?))) else { return };
        if app.camera_track_opened().as_deref() != Some(asset.as_str()) {
            if self.refused.as_ref().is_some_and(|(of, _)| *of == asset) {
                return;
            }
            (self.grip, self.holding) = (Grip::default(), false);
            if let Err(e) = app.camera_track_open(&asset) {
                self.refused = Some((asset, track::refusal_text(&e)));
                return;
            }
        }
        self.refused = None;
        if self.holding && !ui.is_any_item_active() {
            self.holding = false;
            app.camera_track_end_gesture();
        }
        let package = app.source_asset(doc).map(|s| s.package.clone()).unwrap_or_default();
        self.now = Some(track::with(|e| Now {
            doc,
            asset,
            package,
            path: e.open.as_ref().map(|(_, key)| key.path.clone()).unwrap_or_default(),
            findings: ct::check(&e.track.points),
            on: e.selected.filter(|i| *i < e.track.points.len()),
            points: e.track.points.clone(),
            pitch: e.pitch,
            anchor: e.anchor,
            live: e.live.clone(),
            said: e.said.clone(),
        }));
    }

    /// The points from the side, and the camera on its way through them.
    fn picture(&mut self, cx: &mut Cx<'_, '_>, now: &Now, size: [f32; 2]) {
        let ui = cx.ui;
        let spots: Vec<Spot> = now
            .points
            .iter()
            .enumerate()
            .map(|(i, p)| Spot { at: [p.position[0], p.position[2]], faces: p.pitch(), wrong: wrong(&now.findings, i) })
            .collect();
        let camera = track::sample(&now.points, now.pitch).map(|at| Spot { at: [at[0], at[2]], faces: now.pitch.to_radians(), wrong: false });
        let said = |i: usize| now.points.get(i).map(|p| said(i, p)).unwrap_or_default();
        let sweep = Sweep {
            id: "track-side",
            name: "From the side",
            does: "Drag a point to move it, or Shift and an arrow. The wheel turns the camera",
            places: &spots,
            now: camera,
            middle: "camera marker",
            ways: "Forward is right, up is up, in world units. Green is the camera now",
            said: &said,
        };
        let hit = sweep.show(ui, size, now.on, &mut self.grip);
        if let Some(on) = hit.picked {
            pick(on);
        }
        if let Some((i, [forward, up])) = hit.moved
            && let Some(p) = now.points.get(i)
        {
            cx.app.camera_track_gesture(i, [forward, p.position[1], up]);
        }
        if hit.done {
            cx.app.camera_track_end_gesture();
        }
        if hit.turned != 0.0 {
            crate::api::camera_track::scrub_at(now.pitch + hit.turned * NOTCH);
        }
        if hit.touch.key(ui, Key::Delete) {
            run(cx.app, &now.asset, Does::Remove);
        }
        if hit.menu {
            menu::open_here(ui, MENU);
        }
        point_menu(ui, cx.app, &now.asset, MENU);
    }
}

/// Which way the camera looks, under the picture.
fn pitch(ui: &Ui, now: &Now, width: f32) {
    let tip = Tip::new("Camera's pitch", "Turns the camera from straight down to straight up, here and in the level").note("-90 to 90");
    let mut v = now.pitch;
    if Number::new("track-pitch", tip, width).step(1.0, 1).unit("\u{b0} up").ends([-90.0, 90.0]).show(ui, &mut v) {
        crate::api::camera_track::scrub_at(v);
    }
}

impl Screen for CameraTrack {
    fn id(&self) -> &'static str {
        "camera-track"
    }

    fn shows(&self, app: &App, page: Page) -> bool {
        doc(page).is_some_and(|d| app.camera_track_tab(d).is_some())
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        interact::panel(ui, interact::Panel::Page);
        self.ready(cx);
        let Some(now) = self.now.clone() else {
            let why = self.refused.as_ref().map_or("", |(_, why)| why.as_str());
            let act = Some(("Read it again", "Reads its file, after it was put right elsewhere"));
            if feedback::empty(ui, "track-again", Icon::Warning, "This camera track could not be read", why, act, room) {
                self.refused = None;
            }
            return;
        };
        let [x, y] = ui.cursor_screen_pos();
        let high = (room[1] - PITCH_H).max(1.0);
        self.picture(cx, &now, [room[0], high]);
        ui.set_cursor_screen_pos([x + space::EDGE, y + high + space::ICON]);
        pitch(ui, &now, (room[0] - 2.0 * space::EDGE).max(1.0));
        end_at(ui, [x, y + room[1]]);
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![
            Pane::new(POINT, "Point", Icon::Point, Place::Right),
            Pane::new(TRACK, "Track", Icon::Camera, Place::Right),
            Pane::new(POINTS, "Points", Icon::List, Place::Foot),
            Pane::new(CHECK, "Check", Icon::Done, Place::Foot),
            Pane::new(SOURCE, "Source", Icon::Text, Place::Foot),
        ]
    }

    fn note(&self, _app: &App, id: &str) -> Option<String> {
        let now = self.now.as_ref()?;
        match id {
            POINTS => Some(now.points.len().to_string()),
            CHECK => (!now.findings.is_empty()).then(|| now.findings.len().to_string()),
            _ => None,
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        let Some(now) = self.now.clone() else { return };
        match id {
            POINT => self.point(cx, &now),
            TRACK => self.track(cx, &now),
            POINTS => self.points(cx, &now),
            CHECK => lists::check(cx, &now),
            SOURCE => lists::source(cx, &now),
            _ => {}
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        let Some(now) = self.now.clone() else { return };
        let ui = cx.ui;
        for does in [Does::After, Does::Before, Does::Remove, Does::Flip] {
            let (name, words, says, icon) = does.words();
            match does {
                Does::After => {}
                Does::Flip => bar::gap(ui),
                _ => bar::next(ui),
            }
            let id = format!("track-{name}");
            let mut tool = Tool::new(&id, icon.unwrap_or(Icon::Point), words, says).off(does.off(&now.points, now.on));
            if does == Does::Remove {
                tool = tool.key(Bound::Focused("Delete"));
            }
            if tool.show(ui) {
                run(cx.app, &now.asset, does);
            }
        }
        bar::gap(ui);
        let shown = now.anchor.is_some();
        let off = side::no_ride(cx.app).filter(|_| !shown);
        if Tool::new("track-ride", Icon::Level, "Show it in the level", side::RIDES).switch(shown).off(off).show(ui) {
            side::ride(cx.app, !shown);
        }
        bar::next(ui);
        let live = now.live.is_some();
        if Tool::new("track-live", Icon::Controller, "Follow it on the game", side::LIVE).switch(live).show(ui) {
            side::follow(&now, !live);
        }
    }

    fn status(&self, _app: &App) -> Status {
        let Some(now) = &self.now else { return Status::default() };
        let mut cells = vec![
            Cell { id: "pitch", words: format!("{:.0}\u{b0} up", now.pitch), does: "Which way the camera looks now", acts: false },
            Cell { id: "to", words: format!("Written to {}", package_label(&now.package)), does: "Every change is written to its package as it is made", acts: false },
        ];
        if !now.findings.is_empty() {
            let words = if now.findings.len() == 1 { "1 thing to check".to_owned() } else { format!("{} things to check", now.findings.len()) };
            cells.insert(0, Cell { id: CHECK, words, does: "Lists what is wrong with it", acts: true });
        }
        let hint = match now.on {
            Some(_) => "Drag the point to move it. A right click has more. Shift and an arrow moves it a little",
            None => "Press a point to pick it. The wheel turns the camera",
        };
        Status { hint: hint.to_owned(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == CHECK {
            cx.show_pane(CHECK);
        }
    }
}
