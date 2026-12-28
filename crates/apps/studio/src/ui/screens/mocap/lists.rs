//! The lists at the left: the cameras and what was recorded before, the
//! takes with what the camera guessed in each.

use std::collections::BTreeMap;

use dear_imgui_rs::{StyleVar, TextureId};
use dear_imgui_wgpu::ExternalTextureId;
use mocap_desk::Rules;

use super::super::model::parts::{actions, tools};
use super::super::parts::{fact, inset};
use super::{Folds, OUT, act, go, next_guess};
use crate::app::mocap::{Act, From, LINES, PARTS, Places, SEEN, Step, Taken, WHOLE, WORDS, part_words, seen, take_words};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool, check};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Pad;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::pose::{Who, short_name};
use crate::ui::shell::Cx;
use crate::viewport::Gpu;

#[cfg(feature = "native")]
const NO_DIALOG: &str = "There is no file dialog here: mocap.do's video takes a file";

/// Room for the picture of a take in its row.
const PICTURE: [f32; 2] = [68.0, 52.0];
/// The size of the stand-in for one, and how thick its bones are.
const DRAWN: [u32; 2] = [128, 96];
const THICK: i32 = 1;
const FACE: &str = "This version of ick does not film the face. The Lips page moves it from a sound";
const HANDS: &str = "This version of ick does not film the hands. Hands, at the right, says how they are held";

/// The picture of a take on the GPU, with what it is of.
struct Small {
    /// The capture, and whether it is a picture of the person.
    of: (String, bool),
    id: ExternalTextureId,
    /// Its width over its height.
    shape: f32,
}

#[derive(Default)]
pub(super) struct Lists {
    small: BTreeMap<u32, Small>,
    folds: Folds,
}

/// A row's room for a picture of `shape`, whole.
fn room_for(shape: f32) -> [f32; 2] {
    let [w, h] = PICTURE;
    if w / h > shape { [(h * shape).round().max(1.0), h] } else { [w, (w / shape).round().max(1.0)] }
}

/// The person of a frame in lines, for a take whose pictures are gone: `size`
/// large, on nothing.
fn drawn(places: &Places, size: [u32; 2]) -> Vec<u8> {
    let [w, h] = size.map(|v| v as i32);
    let mut out = vec![0; (w * h * 4) as usize];
    let at = |n: usize| places[n].map(|[x, y]| [x * w as f32, y * h as f32]);
    for (a, b) in LINES {
        let Some((a, b)) = at(a as usize).zip(at(b as usize)) else { continue };
        let steps = ((b[0] - a[0]).abs().max((b[1] - a[1]).abs()).ceil() as i32).clamp(1, w.max(h) * 2);
        for n in 0..=steps {
            let share = n as f32 / steps as f32;
            let [x, y] = [0, 1].map(|k| (a[k] + (b[k] - a[k]) * share) as i32);
            for (dx, dy) in (-THICK..=THICK).flat_map(|x| (-THICK..=THICK).map(move |y| (x, y))) {
                let (x, y) = (x + dx, y + dy);
                if (0..w).contains(&x) && (0..h).contains(&y) {
                    let at = ((y * w + x) * 4) as usize;
                    out[at..at + 4].copy_from_slice(&[255; 4]);
                }
            }
        }
    }
    out
}

/// The middle of a take as a picture: of the person while there is one, else
/// their bones.
fn middle(taken: &Taken) -> Option<([u32; 2], Vec<u8>)> {
    let n = taken.take.frames.len() / 2;
    if let Some(file) = taken.pictures.get(n) {
        let picture = image::load_from_memory_with_format(file, image::ImageFormat::Jpeg).ok()?;
        let [w, h] = DRAWN;
        let small = picture.thumbnail(w, h).to_rgba8();
        return Some(([small.width(), small.height()], small.into_raw()));
    }
    let frame = taken.take.frames.get(n)?;
    let places: Places = std::array::from_fn(|k| (frame.seen[k] >= SEEN).then_some(frame.flat[k]));
    let shape = taken.take.shape.map_or(1.0, |[w, h]| w as f32 / h.max(1) as f32);
    let size = if shape > 1.0 { [DRAWN[0], (DRAWN[0] as f32 / shape) as u32] } else { [(DRAWN[1] as f32 * shape) as u32, DRAWN[1]] }.map(|v| v.max(1));
    Some((size, drawn(&places, size)))
}

/// Why no video can be picked.
fn no_dialog(cx: &Cx<'_, '_>) -> Option<&'static str> {
    #[cfg(feature = "native")]
    return (!cx.studio.dialogs).then_some(NO_DIALOG);
    #[cfg(not(feature = "native"))]
    {
        let _ = cx;
        None
    }
}

/// The browser lets the person pick one, and says its name.
#[cfg(not(feature = "native"))]
fn video(_: &mut Cx<'_, '_>) {
    body_camera::page::pick();
}

/// Ask for a video and make a take of it.
#[cfg(feature = "native")]
fn video(cx: &mut Cx<'_, '_>) {
    let dialog = crate::ui::file_dialog::FileDialog::new().set_title("A video of the movement").add_filter("Video", &crate::app::mocap::VIDEOS);
    if let Some(file) = dialog.pick_file() {
        act(cx.app, &Act::Video { file });
    }
}

impl Lists {
    /// The pictures of the takes on the list, each made once.
    fn pictures(&mut self, cx: &mut Cx<'_, '_>) -> BTreeMap<u32, (TextureId, [f32; 2])> {
        let bench = &cx.app.mocap;
        let takes: Vec<Taken> = bench.takes().cloned().collect();
        let gone: Vec<u32> = self.small.iter().filter(|(id, s)| !takes.iter().any(|t| t.id == **id && s.of == (bench.name.clone(), !t.pictures.is_empty()))).map(|(id, _)| *id).collect();
        for id in gone {
            if let Some(was) = self.small.remove(&id) {
                let _ = cx.gpu.renderer.unregister_external_texture(was.id);
            }
        }
        for taken in &takes {
            if self.small.contains_key(&taken.id) {
                continue;
            }
            let Some((size, rgba)) = middle(taken) else { continue };
            if let Some(id) = upload(cx.gpu, size, &rgba) {
                let shape = size[0] as f32 / size[1] as f32;
                self.small.insert(taken.id, Small { of: (bench.name.clone(), !taken.pictures.is_empty()), id, shape });
            }
        }
        self.small.iter().map(|(id, s)| (*id, (s.id.texture_id(), room_for(s.shape)))).collect()
    }

    /// The cameras, a video in place of one, and the recordings kept.
    pub(super) fn cameras(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let busy = cx.app.mocap.busy().then_some(OUT);
        tools(ui, || {
            let bench = &cx.app.mocap;
            let on = bench.looking();
            let (name, does) = if on { ("Turn the camera off", "Lets go of it") } else { ("Turn the camera on", "Shows what it sees. Nothing is recorded yet") };
            if Tool::new("mocap-look", Icon::Camera, name, does).switch(on).off(busy.or_else(|| bench.no_camera())).show(ui) {
                act(cx.app, &Act::Look { on: !on });
            }
            bar::next(ui);
            if Tool::new("mocap-refresh", Icon::Refresh, "Refresh", "Looks for cameras again").off(busy).show(ui) {
                act(cx.app, &Act::Cameras {});
            }
            bar::next(ui);
            if Tool::new("mocap-new", Icon::Add, "New motion capture", "Starts another. This one is kept, with its takes").off(busy).show(ui) {
                act(cx.app, &Act::Open { name: None });
            }
        });
        let h = (cx.room[1] - size::PANE_TOOLS).max(size::ROW);
        let mut asked = None;
        let mut open = false;
        scroll(ui, "##mocap-cameras", [cx.room[0], h], || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let bench = &cx.app.mocap;
            for camera in bench.cameras.iter().flatten() {
                let on = matches!(&bench.from, Some(From::Camera(c)) if c.id == camera.id);
                let (words, warns) = if on { camera_words(bench.looking(), bench.live.as_ref()) } else { ("Press to use it".to_owned(), false) };
                let id = format!("mocap-camera-{}", camera.id);
                let row = Row::new(&id, &camera.name).subtitle(&words).strong().icon(Icon::Camera).selected(on, true).does("Reads you with this camera").off(busy);
                if (if warns { row.warns() } else { row }).show(ui).clicked {
                    asked = Some(Act::Camera { id: camera.id.clone() });
                }
            }
            if bench.cameras.as_ref().is_some_and(Vec::is_empty) {
                super::super::parts::words_in(ui, "None was found. Connect one, then Refresh.");
            }
            let name = match &bench.from {
                Some(from @ From::Video(_)) => from.name(),
                _ => "Video file\u{2026}".to_owned(),
            };
            let off = busy.or(no_dialog(cx));
            let does = "Makes a take of a video of one person, up to five minutes. One let go over the window does too";
            open = Row::new("mocap-video", &name).subtitle("MP4 or MOV").third("Drop one here", false).strong().selected(matches!(&bench.from, Some(From::Video(_))), true).icon(Icon::Film).does(does).off(off).show(ui).clicked;
            let kept = bench.kept.as_deref().unwrap_or_default();
            if kept.is_empty() || !self.folds.band(ui, "mocap-kept", "Kept", &kept.len().to_string()) {
                return;
            }
            for name in kept {
                let id = format!("mocap-kept-{name}");
                let on = *name == bench.name;
                if Row::new(&id, name).icon(Icon::Record).selected(on, true).does("Opens it with its takes. The pictures of you are there only when they were kept").off(busy).show(ui).clicked && !on {
                    asked = Some(Act::Open { name: Some(name.clone()) });
                }
            }
        });
        if let Some(what) = asked {
            act(cx.app, &what);
        }
        if open {
            video(cx);
        }
    }

    /// The takes, and in Clean up what the camera guessed in the one in
    /// front.
    pub(super) fn takes(&mut self, cx: &mut Cx<'_, '_>, who: &Who) {
        let ui = cx.ui;
        let small = self.pictures(cx);
        let front = cx.app.mocap.take;
        let busy = cx.app.mocap.busy().then_some(OUT);
        let none = busy.or(front.is_none().then_some("Record a take first"));
        tools(ui, || {
            let playing = cx.app.mocap.playing;
            let (icon, name) = if playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play it") };
            if Tool::new("mocap-take-play", icon, name, "Plays the take in front").off(none).show(ui) {
                super::toggle(cx.app);
            }
            bar::next(ui);
            let best = front.is_some() && cx.app.mocap.edits.now().best == front;
            if Tool::new("mocap-best", Icon::Star, "The best one", "Marks the take in front. It is the one that opens next time").switch(best).off(none).show(ui)
                && let Some(take) = front
            {
                act(cx.app, &Act::Best { take });
            }
            bar::next(ui);
            if Tool::new("mocap-remove", Icon::Delete, "Take it off the list", "The take in front goes. Undo brings it back").off(none).show(ui)
                && let Some(take) = front
            {
                act(cx.app, &Act::Remove { take });
            }
            bar::gap(ui);
            let off = busy.or_else(|| cx.app.mocap.no_camera());
            if Button::new("mocap-again", "Record another", super::pictures::RECORD).tone(Tone::Link).off(off).show(ui) {
                act(cx.app, &Act::Record {});
            }
        });
        let cleans = cx.app.mocap.step == Step::CleanUp;
        let solved = if cleans { cx.app.mocap_solved() } else { None };
        let h = (cx.room[1] - size::PANE_TOOLS).max(size::ROW);
        let room = [cx.room[0], h];
        let (mut pick, mut to) = (None, None);
        let mut next = false;
        let (mut right, mut star) = (None, None);
        let mut keep = None;
        scroll(ui, "##mocap-takes", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let bench = &cx.app.mocap;
            let recording = matches!(bench.state(), mocap_desk::State::Recording(_));
            if recording {
                let words = format!("{} so far", super::secs(bench.so_far().0 as f32));
                let name = format!("Take {}", bench.next_take());
                let row = Row::new("mocap-take-now", &name).icon(Icon::Record).subtitle("Recording").third(&words, false).pitch(PICTURE[1] + space::ICON).strong();
                row.selected(true, true).does("It is on the list once it stops").show(ui);
            }
            if bench.takes().next().is_none() && !recording {
                super::super::parts::words_in(ui, "No takes yet. Every recording is a take, and all of them are kept.");
            }
            let best = bench.edits.now().best;
            for taken in bench.takes() {
                let (id, name) = (format!("mocap-take-{}", taken.id), format!("Take {}", taken.id));
                let (words, long) = (take_words(&taken.take), super::secs(taken.length()));
                let (picture, side) = small.get(&taken.id).map_or((None, PICTURE), |(id, side)| (Some(*id), *side));
                // The one in front says how much of it is a guess.
                let guesses = solved.as_ref().filter(|_| front == Some(taken.id)).map_or(0, |s| s.guesses.len());
                let warns = words != WHOLE;
                let words = if guesses > 0 && !warns { format!("{guesses} guess{}", if guesses == 1 { "" } else { "es" }) } else { words };
                let row = Row::new(&id, &name).subtitle(&long).third(&words, warns).strong().picture_in(picture, side).pitch(PICTURE[1] + space::ICON);
                let row = if best == Some(taken.id) { row.trail(Icon::Star, "The best one", "It is the one that opens next time. Press to unmark it") } else { row.trail_on_hover(Icon::Star, "Mark it as the best", "It is the one that opens next time") };
                let hit = row.selected(front == Some(taken.id), true).does("Puts it in front").off(busy).show(ui);
                if hit.trail {
                    star = Some(taken.id);
                } else if hit.clicked {
                    pick = Some(taken.id);
                }
            }
            if !cleans {
                if self.folds.band(ui, "mocap-this-take", "This take", "") {
                    keep = this_take(cx, who);
                }
                return;
            }
            let Some(solved) = &solved else { return };
            if self.folds.band(ui, "mocap-guesses", "Camera guessed", &solved.guesses.len().to_string()) {
                for (n, guess) in solved.guesses.iter().enumerate() {
                    let id = format!("mocap-guess-{n}");
                    let note = format!("{:.1} s", guess.from);
                    let does = format!("It was not seen from {:.1} to {:.1} s. The movement goes on from before it to after it", guess.from, guess.to);
                    let row = Row::new(&id, part_words(guess.part)).icon(Icon::Warning).note(&note).does(&does).trail_on_hover(Icon::Star, "Looks right", "It stays as it is, and is off this list");
                    let hit = row.show(ui);
                    if hit.trail {
                        right = Some(n);
                    } else if hit.clicked {
                        to = Some(guess.from as f32);
                    }
                }
                if !solved.guesses.is_empty() {
                    let row = Row::new("mocap-next-guess", "The next one").icon(Icon::Forward).does("G goes there too");
                    next = row.show(ui).clicked;
                }
            }
            if self.folds.band(ui, "mocap-add", "Add to this take", "") {
                let face = Button::new("mocap-film-face", "Film the face", "Moves his face as yours does").icon(Icon::Camera).off(Some(FACE));
                let hands = Button::new("mocap-film-hands", "Film the hands", "Moves his fingers as yours do").icon(Icon::Hand).off(Some(HANDS));
                // Both are off: neither is ever pressed.
                actions(ui, space::ICON, [face, hands], |_| {});
            }
        });
        if let Some(guess) = right {
            act(cx.app, &Act::LooksRight { guess });
        }
        if let Some(keep) = keep {
            act(cx.app, &Act::Pictures { keep });
        }
        if let Some(take) = star {
            act(cx.app, &Act::Best { take });
        }
        if let Some(take) = pick {
            act(cx.app, &Act::Take { take });
        }
        if let Some(at) = to {
            go(cx.app, at);
        }
        if next {
            next_guess(cx.app);
        }
    }
}

fn upload(gpu: &mut Gpu<'_>, size: [u32; 2], rgba: &[u8]) -> Option<ExternalTextureId> {
    super::pictures::texture(gpu, size, rgba).map(|(_, id)| id)
}

/// What a camera says of itself in the list, and whether that asks to be
/// looked at. `live` is what it sees now.
fn camera_words(looking: bool, live: Option<&mocap::Frame>) -> (String, bool) {
    if !looking {
        return ("It is off".to_owned(), false);
    }
    let Some(frame) = live else { return ("Looking for you".to_owned(), false) };
    match PARTS.iter().find(|(_, joints)| !seen(frame, joints)) {
        Some((part, _)) => (format!("{part} out of view"), true),
        None => ("Sees all of you".to_owned(), false),
    }
}

/// What the recording is of and how it ends. The answer is whether the
/// pictures are to be kept, when that changed.
fn this_take(cx: &Cx<'_, '_>, who: &Who) -> Option<bool> {
    let ui = cx.ui;
    let bench = &cx.app.mocap;
    let from = bench.from.as_ref().map_or("None".to_owned(), From::name);
    fact(ui, "mocap-take-from", "Camera", "Chosen under Set up", &from);
    let whose = if let Who::Here(c) | Who::Away(c, _) = who { short_name(&c.name) } else { "Nobody" };
    fact(ui, "mocap-take-who", "Character", "Picked at the foot of Set up", whose);
    let ends = Rules::CAMERA.limit.map_or("No".to_owned(), |limit| format!("at {limit:.0} s"));
    fact(ui, "mocap-take-ends", "Stops by itself", "And when you walk out of view. The take is kept", &ends);
    let mut keep = bench.edits.now().pictures;
    let tip = Tip::new("Keep the pictures", WORDS.keep);
    let hit = inset(ui, Pad::sides(space::EDGE, space::ICON), |_| {
        let pressed = keep;
        check(ui, "mocap-keep-pictures", &tip, &mut keep, pressed, WORDS.keep_off)
    });
    hit.then_some(keep)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_whole_in_its_row() {
        assert_eq!(room_for(17.0 / 13.0), PICTURE);
        assert_eq!(room_for(2.0), [68.0, 34.0]);
        assert_eq!(room_for(0.5), [26.0, 52.0]);
    }

    #[test]
    fn a_camera_says_what_it_does_not_see() {
        let mut there = mocap::Frame { seen: [1.0; mocap::JOINTS], ..mocap::Frame::default() };
        assert_eq!(camera_words(false, Some(&there)), ("It is off".to_owned(), false));
        assert_eq!(camera_words(true, None), ("Looking for you".to_owned(), false));
        assert_eq!(camera_words(true, Some(&there)), ("Sees all of you".to_owned(), false));
        there.seen[mocap::Joint::LeftAnkle as usize] = 0.1;
        assert_eq!(camera_words(true, Some(&there)), ("Legs and feet out of view".to_owned(), true));
    }

    #[test]
    fn a_take_without_pictures_is_its_bones() {
        let mut places: Places = [None; mocap::JOINTS];
        (places[mocap::Joint::Root as usize], places[mocap::Joint::Spine as usize]) = (Some([0.5, 0.75]), Some([0.5, 0.25]));
        let rgba = drawn(&places, [16, 16]);
        let lit = |x: usize, y: usize| rgba[(y * 16 + x) * 4 + 3] > 0;
        assert!(lit(8, 8) && !lit(2, 8) && !lit(8, 1));
        places[0] = Some([9.0, -9.0]);
        assert_eq!(drawn(&places, [16, 16]).len(), 16 * 16 * 4, "a joint out of the picture is no harm");
    }
}
