//! The two pictures of the page: the person, from the camera or from a take,
//! with the points of their face, and the character who says it as they do.
//! How they stand is the kit's ([`two_up`](crate::ui::kit::two_up)).

use dear_imgui_rs::{MouseButton, TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use mocap::face::FaceFrame;

use super::super::lips::picture::caption;
use super::super::live_picture::{Alone, LivePicture};
use super::super::parts::{glass_width, on_glass, texels};
use super::{act, guess_here, looks_right, next_guess, speaker};
use crate::app::App;
use crate::app::anim::PoseModel;
use crate::app::faces::{Act, Bench, From, Step};
use crate::app::lips::{HZ, Showing};
use crate::app::lipsync_face::{FaceRenderer, FaceView};
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Pad, Stick};
use crate::ui::kit::marks::Over;
use crate::ui::kit::stage::StageHit;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::text;
use crate::ui::kit::two_up::{Side, Stand};
use crate::ui::shell::Cx;
use crate::viewport::Gpu;

/// A camera's picture, for a take whose pictures are gone.
const WIDE: f32 = 16.0 / 9.0;
/// How high the count before a recording is.
const COUNT: f32 = 160.0;
/// What stands at the foot clears the slider between two pictures over each
/// other.
const CLEAR: f32 = 64.0;
/// A point the camera was less sure of than this is a guess.
const SURE: f32 = 0.45;

pub(super) const RECORD: &str = "Counts to three, then records you until you stop talking or press Space";

/// Which picture of the person is on the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shot {
    Live(u64),
    Take(u32, usize),
}

/// The character in a room of their own.
struct Large {
    id: ExternalTextureId,
    renderer: FaceRenderer,
    drawn: Option<(u64, FaceView, bool)>,
}

#[derive(Default)]
pub(super) struct Pictures {
    person: LivePicture<Shot>,
    /// The character with nothing behind them, to lie over the person.
    over: Alone,
    large: Option<Large>,
    /// Where the character is looked at from.
    view: FaceView,
}

/// The character in one frame.
#[derive(Default)]
struct Them {
    picture: Option<TextureId>,
    /// Where they lie over the person.
    laid: Option<[[f32; 2]; 2]>,
    name: String,
    /// Why there is no picture.
    words: String,
    /// Why their mouth does not move as the game's does.
    note: Option<&'static str>,
}

/// Points of a face joined in their order.
#[derive(Clone, Debug, PartialEq)]
struct Line {
    points: Vec<[f32; 2]>,
    closed: bool,
    guess: bool,
}

/// Everything the camera has of `face`. `mouth` is false where the mouth was
/// guessed whatever the points say.
fn lines_of(face: &FaceFrame, mirrored: bool, mouth: bool) -> Vec<Line> {
    let p = &face.points;
    let [a, b] = [&p.eyes[0], &p.eyes[1]];
    let open = [&p.contour, &p.brows[0], &p.brows[1], &p.nose, &p.nose_crest, &p.pupils[0], &p.pupils[1]];
    let all = open.into_iter().map(|r| (r, false, true)).chain([(a, true, true), (b, true, true), (&p.outer_lips, true, mouth), (&p.inner_lips, true, mouth)]);
    all.filter(|(region, ..)| !region.points.is_empty())
        .map(|(region, closed, sure)| Line {
            points: region.points.iter().map(|p| [if mirrored { 1.0 - p.picture[0] } else { p.picture[0] }, p.picture[1]]).collect(),
            closed,
            guess: !sure || region.confidence < SURE,
        })
        .collect()
}

fn draw_lines(lines: &[Line], area: Area) {
    let over = Over::new(area.corners().0, area.size());
    for line in lines {
        over.landmarks(&line.points, line.closed, line.guess);
    }
}

/// `[from, size]` with left and right swapped.
fn flipped([[x, y], [w, h]]: [[f32; 2]; 2]) -> [[f32; 2]; 2] {
    [[1.0 - x - w, y], [w, h]]
}

fn live(bench: &Bench) -> bool {
    matches!(bench.step, Step::SetUp | Step::Record)
}

/// Picture `n` of the take `app` has in front, for a page or a list.
pub(super) fn beside(app: &App, take: u32, n: usize) -> Option<image::RgbaImage> {
    let taken = app.faces.takes().find(|t| t.id == take)?;
    let (_, file) = taken.pictures.get(n)?;
    Some(image::load_from_memory_with_format(file, image::ImageFormat::Jpeg).ok()?.to_rgba8())
}

impl Pictures {
    /// The picture of the person now, and its shape.
    fn person(&mut self, app: &App, gpu: &mut Gpu<'_>) -> Option<(TextureId, f32)> {
        let bench = &app.faces;
        let shot = if live(bench) {
            bench.picture.as_ref().map(|(n, _)| Shot::Live(*n))
        } else {
            bench.taken().and_then(|t| Some(Shot::Take(t.id, t.picture(bench.head())?)))
        };
        let Some(shot) = shot else {
            self.person.clear(gpu);
            return None;
        };
        if !self.person.is(&shot) {
            match shot {
                Shot::Live(_) => {
                    let (_, p) = bench.picture.as_ref()?;
                    self.person.put(gpu, shot, [p.width, p.height], &p.rgba)?;
                }
                Shot::Take(take, n) => {
                    let p = beside(app, take, n)?;
                    self.person.put(gpu, shot, [p.width(), p.height()], &p)?;
                }
            }
        }
        self.person.shown()
    }

    /// The character as they are now: `room` large, or alone to lie over the
    /// person, whose picture is `shape` times as wide as high.
    fn them(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2], over: Option<f32>) -> Them {
        let Some((actor, name)) = speaker(cx.app) else {
            let words = "Nobody is known to say this line. Choose who under Speaker on Set up".to_owned();
            return Them { name: "The character".to_owned(), words, ..Them::default() };
        };
        let face = match cx.app.faces_drawn(actor) {
            Ok(face) => face,
            Err(words) => return Them { name, words, ..Them::default() },
        };
        let mut them = Them { name, note: face.note, ..Them::default() };
        them.picture = match over {
            Some(shape) => {
                them.laid = cx.app.faces_laid(&face, shape);
                self.over.draw(cx.gpu, &face.model, face.mark, &face.camera)
            }
            None => self.large(cx.gpu, &face.model, face.mark, texels(cx.ui, room), cx.app.lit()),
        };
        if them.picture.is_none() {
            them.words = "The face could not be drawn".to_owned();
        }
        them
    }

    fn large(&mut self, gpu: &mut Gpu<'_>, model: &PoseModel, mark: u64, size: [u32; 2], lit: bool) -> Option<TextureId> {
        if self.large.as_ref().is_none_or(|l| !l.renderer.matches(model, size)) {
            if let Some(was) = self.large.take() {
                let _ = gpu.renderer.unregister_external_texture(was.id);
            }
            let renderer = FaceRenderer::new(gpu.device, gpu.queue, model, size);
            let id = gpu.renderer.register_external_texture(&renderer.texture().create_view(&Default::default())).ok()?;
            self.large = Some(Large { id, renderer, drawn: None });
        }
        let large = self.large.as_mut()?;
        let of = (mark, self.view, lit);
        if large.drawn != Some(of) {
            large.renderer.set_lit(lit);
            large.renderer.render(gpu.device, gpu.queue, model, &self.view);
            large.drawn = Some(of);
        }
        Some(large.id.texture_id())
    }

    fn turn(&mut self, ui: &Ui, hit: &StageHit) {
        // None was drawn: nothing was asked of it.
        if hit.nearer <= 0.0 {
            return;
        }
        if hit.moved() {
            self.view.yaw -= hit.turn[0];
            self.view.pitch = (self.view.pitch + hit.turn[1]).clamp(-1.4, 1.4);
            self.view.zoom = (self.view.zoom / hit.nearer).clamp(0.2, 8.0);
        }
        if hit.picked || (hit.touch.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) {
            self.view = FaceView::default();
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, line: &Showing) {
        let bench = &cx.app.faces;
        match bench.step {
            Step::SetUp if bench.picture.is_none() => off(cx),
            Step::PutIn => self.given(cx, line),
            _ => self.both(cx, line),
        }
    }

    /// The character alone, with only what the line gets.
    fn given(&mut self, cx: &mut Cx<'_, '_>, line: &Showing) {
        let (ui, room) = (cx.ui, cx.room);
        let all = Area::here(ui, room);
        let them = self.them(cx, room, None);
        let hit = character(&them, false).alone(ui, room, |area| {
            chip(ui, "face-them", area, Stick::TopLeft, None, &[(them.name.as_str(), t::TEXT), ("As the line will have it", t::LABEL)]);
        });
        self.turn(ui, &hit);
        self.said(cx, line, all);
    }

    /// Both of them, as the page has them stand.
    fn both(&mut self, cx: &mut Cx<'_, '_>, line: &Showing) {
        let (ui, room) = (cx.ui, cx.room);
        let all = Area::here(ui, room);
        let person = self.person(cx.app, cx.gpu);
        let seen = cx.app.faces_person().cloned();
        let shape = person.map(|(_, shape)| shape).or(seen.as_ref().map(|f| f.aspect).filter(|a| *a > 0.0)).unwrap_or(WIDE);
        let bench = &cx.app.faces;
        let (stand, mirror, step) = (bench.two.stand, bench.mirror, bench.step);
        let size = bench.two.sizes(room)[1];
        let guess = if step == Step::CleanUp { guess_here(cx.app) } else { None };
        let lines = seen.filter(|_| cx.app.faces.points).map(|face| lines_of(&face, mirror, guess.is_none())).unwrap_or_default();
        let them = self.them(cx, size, (stand == Stand::Over).then_some(shape));
        let laid = them.laid.map(|at| if mirror { flipped(at) } else { at });
        let (from, does) = named(&cx.app.faces);
        let words = no_person(&cx.app.faces);
        let mut you = person_side(person, mirror, words);
        you.shape = Some(shape);
        let lies = them.picture.is_some() && laid.is_some();
        let together = format!("You and {}", them.name);
        let mut yours = all;
        let mut theirs = all;
        let shown = cx.app.faces.two.show(ui, "face", room, [you, character(&them, mirror)], laid, |n, area| {
            if n == 0 {
                yours = area;
            } else {
                theirs = area;
            }
            // Over each other, the points are over both.
            if n == usize::from(stand == Stand::Over && lies) {
                draw_lines(&lines, yours);
            }
            // The small one has its name from the kit.
            match (stand, n) {
                (Stand::Over, 0) => chip(ui, "face-you", all, Stick::TopLeft, None, &[(together.as_str(), t::TEXT), (from.as_str(), t::LABEL)]),
                (Stand::Side | Stand::First, 0) => chip(ui, "face-you", area, Stick::TopLeft, None, &[("You", t::TEXT), (from.as_str(), t::LABEL)]),
                (Stand::Side | Stand::Second, 1) => {
                    // The line at the top needs the room while it is said.
                    let at = if stand == Stand::Side && step != Step::CleanUp { Stick::BottomLeft } else { Stick::TopLeft };
                    chip(ui, "face-them", area, at, None, &[(them.name.as_str(), t::TEXT), (does.as_str(), t::LABEL)]);
                    if step != Step::CleanUp && stand == Stand::Side {
                        chip(ui, "face-look", area, Stick::BottomRight, None, &[("Drag to look round", t::LABEL)]);
                    }
                }
                _ => {}
            }
        });
        if stand != Stand::Over {
            self.turn(ui, &shown.hits[1]);
        }
        if step == Step::CleanUp {
            let on = if stand == Stand::Side { theirs } else { all };
            guessed(cx, on, them.note);
        } else {
            self.said(cx, line, all);
            over(cx, yours, all);
        }
    }

    /// The line at the top, the word that is said in gold.
    fn said(&self, cx: &mut Cx<'_, '_>, line: &Showing, all: Area) {
        let bench = &cx.app.faces;
        if !bench.text || bench.count().is_some() {
            return;
        }
        let top = all.pad(Pad { top: space::EDGE, ..Pad::sides(space::EDGE, 0.0) });
        if live(bench) {
            // As fast as the line itself says it.
            let tick = if bench.recording() { f64::from(bench.so_far().0 * HZ) } else { 0.0 };
            let (words, whole) = (&line.sheet.words, cx.app.faces_text());
            return caption(cx.ui, words, &whole, tick, Stick::Top, top);
        }
        let tick = f64::from(bench.head() * HZ);
        let (words, whole) = (cx.app.faces_words(), cx.app.faces_text());
        caption(cx.ui, &words, &whole, tick, Stick::Top, top);
    }
}

fn person_side(person: Option<(TextureId, f32)>, mirrored: bool, words: &str) -> Side<'_> {
    Side {
        id: "face-person",
        name: "You",
        does: "What the camera sees, with the points of your face over it. A gold one is a guess",
        picture: person.map(|(picture, _)| picture),
        shape: None,
        mirrored,
        icon: Icon::Camera,
        // Over a picture they would stand at its foot.
        words: if person.is_some() { "" } else { words },
    }
}

fn character(them: &Them, mirrored: bool) -> Side<'_> {
    Side {
        id: "face-character",
        name: &them.name,
        does: "Drag to look round, scroll to go nearer. A double click looks from the front",
        picture: them.picture,
        shape: None,
        mirrored,
        icon: Icon::Players,
        words: &them.words,
    }
}

/// Where the picture of the person is from, and what the character does.
fn named(bench: &Bench) -> (String, String) {
    if live(bench) {
        return (bench.from.as_ref().map(From::name).unwrap_or_default(), "Copies you live".to_owned());
    }
    let take = bench.taken().map_or(String::new(), |t| format!("Take {}", t.id));
    (take, format!("{:.2} s", bench.head()))
}

fn no_person(bench: &Bench) -> &'static str {
    match bench.step {
        Step::SetUp | Step::Record if bench.looking() => "Waiting for the first picture",
        Step::SetUp | Step::Record => "The camera is off. Record turns it on",
        _ => "This take has no pictures: they are never written to a file. The points of your face are all there",
    }
}

/// Words on glass at the `side` of `area`.
fn chip(ui: &Ui, id: &str, area: Area, side: Stick, level: Option<Level>, words: &[(&str, [f32; 4])]) {
    let at = area.inset(side, [glass_width(ui, level, words), size::TOOL], Pad::all(space::EDGE));
    on_glass(ui, id, at.corners().0, level, words);
}

/// The camera is off: turn it on, or open a video.
fn off(cx: &mut Cx<'_, '_>) {
    let (ui, room) = (cx.ui, cx.room);
    let bench = &cx.app.faces;
    if bench.looking() {
        feedback::empty(ui, "face-waits", Icon::Camera, "Waiting for the first picture", "The first time, macOS asks whether ick may use the camera and the microphone", None, room);
        return;
    }
    let none = bench.no_camera();
    let (words, hint, press) = match none {
        Some(why) => ("No camera to turn on", why, ("Refresh", "Looks for cameras again")),
        None => (
            "The camera is off",
            "Sit where it sees your face, or let a video go here. Pictures and voice stay on this Mac",
            ("Turn on the camera", "Shows what it sees, and listens. Nothing is recorded yet"),
        ),
    };
    if feedback::empty(ui, "face-on", Icon::Camera, words, hint, Some(press), room) {
        act(cx.app, &if none.is_some() { Act::Cameras {} } else { Act::Look { on: true } });
    }
}

/// What is said over the pictures while it is live: the count, that it
/// records, that nobody is seen, and Record.
fn over(cx: &mut Cx<'_, '_>, person: Area, all: Area) {
    let ui = cx.ui;
    let bench = &cx.app.faces;
    if let Some((n, words)) = bench.count() {
        person.stick(Stick::Centre, [person.width(), COUNT + size::TOOL]).overlay(ui, |area| {
            let ([x, y], _) = area.corners();
            let middle = |size: f32, words: &str| {
                let _font = ui.push_font_with_size(theme::BOLD_FONT.get(), size);
                let wide = ui.calc_text_size(words)[0];
                let top = if size == COUNT { y } else { y + COUNT };
                text(ui, &theme::paint(), x + (area.width() - wide) * 0.5, top, size.max(theme::TITLE_SIZE), wide + 1.0, t::TEXT, words);
            };
            middle(COUNT, &n.to_string());
            middle(theme::TITLE_SIZE, words);
        });
    }
    if bench.recording() {
        chip(ui, "face-recording", all, Stick::TopRight, None, &[("Recording", t::DIALOG_ERROR)]);
    }
    if bench.looking() && bench.picture.is_some() && bench.live.is_none() {
        let words = [("Your face is not in the picture", t::TEXT)];
        let pad = Pad { top: 2.0 * space::EDGE + 2.0 * size::TOOL, ..Pad::all(space::EDGE) };
        let at = person.inset(Stick::Top, [glass_width(ui, Some(Level::Warning), &words), size::TOOL], pad);
        on_glass(ui, "face-unseen", at.corners().0, Some(Level::Warning), &words);
    }
    if bench.busy() {
        return;
    }
    let button = Button::new("face-record", "Record", RECORD).icon(Icon::Record).tone(Tone::Primary).big().key(Bound::Panel("Record, stop, or play the take")).off(bench.no_camera());
    let foot = if bench.two.stand == Stand::Over { CLEAR } else { 2.0 * space::EDGE };
    let place = [button.natural(ui), size::dialog_button_height()];
    let mut pressed = false;
    all.inset(Stick::Bottom, place, Pad { bottom: foot, ..Pad::sides(space::EDGE, space::EDGE) }).overlay_controls(ui, "##face-record-at", |_| {
        pressed = button.show(ui);
    });
    if pressed {
        act(cx.app, &Act::Record {});
    }
}

/// What the camera did not see at the playhead, and what to do about it.
fn guessed(cx: &mut Cx<'_, '_>, theirs: Area, note: Option<&'static str>) {
    let ui = cx.ui;
    let bench = &cx.app.faces;
    if bench.taken().is_none_or(|t| t.guesses.is_empty()) {
        if let Some(note) = note {
            chip(ui, "face-note", theirs, Stick::BottomLeft, Some(Level::Warning), &[(note, t::TEXT)]);
        }
        return;
    }
    let guess = guess_here(cx.app);
    let foot = if cx.app.faces.two.stand == Stand::Over { CLEAR } else { space::EDGE };
    let pad = Pad { bottom: foot, ..Pad::all(space::EDGE) };
    let none = guess.is_none().then_some("Go to a guess first: G does");
    let right = Button::new("face-right", "Looks right", "Keeps your face here as it was guessed").icon(Icon::Done).beside_field().key(Bound::Panel("This guess looks right")).off(none);
    let next = Button::new("face-next-guess", "Next guess", "Goes to the next part the camera did not see").icon(Icon::Forward).beside_field().key(Bound::Panel("The next guess"));
    let wide = right.natural(ui) + next.natural(ui) + bar::next_width() + 2.0 * space::ICON;
    if let Some(guess) = guess {
        let words = [(guess.why.sentence(), t::TEXT)];
        let long = glass_width(ui, Some(Level::Warning), &words);
        // Over the buttons where there is no room beside them.
        let up = if long + wide + 3.0 * space::EDGE > theirs.width() { size::TOOL + space::EDGE } else { 0.0 };
        let at = theirs.inset(Stick::BottomLeft, [long, size::TOOL], Pad { bottom: foot + up, ..pad });
        on_glass(ui, "face-guess", at.corners().0, Some(Level::Warning), &words);
    }
    let (mut fine, mut on) = (false, false);
    theirs.inset(Stick::BottomRight, [wide, size::TOOL], pad).overlay_controls(ui, "##face-guess-at", |area| {
        bar::plate(ui, area.size());
        area.pad(Pad::sides(space::ICON, 0.0)).draw(ui, |_| {
            bar::action_group_spaced(ui, bar::next_width(), |row| {
                fine = row.show(right);
                on = row.show(next);
            });
        });
    });
    if fine {
        looks_right(cx.app);
    }
    if on {
        next_guess(cx.app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mirror_swaps_left_and_right_of_them_too() {
        assert_eq!(flipped([[0.125, 0.25], [0.25, 0.5]]), [[0.625, 0.25], [0.25, 0.5]]);
    }

    #[test]
    fn the_lips_are_gold_where_they_were_guessed() {
        let face = face_desk::made_up::face(0.0, face_desk::made_up::Look::default());
        let sure = lines_of(&face, false, true);
        assert!(!sure.is_empty() && sure.iter().all(|l| !l.guess), "it was made to be seen well");
        let guessed = lines_of(&face, false, false);
        assert_eq!(guessed.iter().filter(|l| l.guess).count(), 2, "the lips and nothing else");
        let mirrored = lines_of(&face, true, true);
        assert!((mirrored[0].points[0][0] + sure[0].points[0][0] - 1.0).abs() < 1e-6);
    }
}
