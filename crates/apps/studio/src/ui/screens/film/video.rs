//! Make the video: how it is made at the right, the video that is being made
//! in the middle, and those that are done at the left.

use std::sync::Arc;
use std::time::Duration;

use dear_imgui_rs::{StyleVar, Ui};
use film_desk::Edit;
use short_film::Shape as Sides;

use super::acting::tick;
use super::picture::{self, Pictures};
use super::{Shared, act, edit, secs};
use crate::app::App;
use crate::app::film::Act;
use crate::app::film::video::{Make, MakeSet, STRIP};
use crate::app::map_pack::Picture;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::Shown;
use crate::ui::kit::choice::{Film as Row, Line, Shape, frames};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len, Pad, Stick};
use crate::ui::kit::stage::Stage as Seen;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::kit::words::{body, muted, push_title};
use crate::ui::screens::model::parts::property;
use crate::ui::screens::parts::{fact, inset, on_glass, words_in};
use crate::ui::shell::Cx;

const LOOK_H: f32 = 48.0;
const SHAPE_H: f32 = 64.0;
const PICTURE_W: f32 = 856.0;
const STRIP_H: f32 = 38.0;
const ROW_PX: [u32; 2] = [172, 100];
const SIZES: [(u32, &str, &str); 3] = [(720, "720p", "Small, and quick to make"), (1080, "1080p", "As most screens show it"), (2160, "4K", "As large as a large screen shows it")];
const RATES: [(u32, &str, &str); 2] = [(30, "30", "As most videos have it"), (60, "60", "Smoother, and twice as long to make")];
const SHOWS: &str = if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in folder" };

/// A length of time in words: `20 seconds`, `1 min 44 s`.
fn long(time: Duration) -> String {
    match time.as_secs() {
        1 => "1 second".to_owned(),
        s @ 0..60 => format!("{s} seconds"),
        s => format!("{} min {} s", s / 60, s % 60),
    }
}

/// `about` this long, for what is only guessed.
fn about(seconds: f64) -> String {
    format!("About {}", long(Duration::from_secs_f64(seconds.max(1.0).round())))
}

fn facts(make: Make) -> String {
    let size = SIZES.iter().find(|(s, ..)| *s == make.size).map_or("", |(_, words, _)| words);
    format!("{size}, {}", if make.best { "best" } else { "quick look" })
}

fn shown(cx: &mut Cx<'_, '_>, key: &str, picture: Option<&Arc<Picture>>) -> Option<Shown> {
    let picture = picture?;
    let id = cx.studio.map_list.picture(cx.gpu, &format!("film-video/{key}"), picture)?;
    Some((id, [picture.width, picture.height]))
}

pub(super) fn hint(app: &App) -> String {
    if app.film.videos.waiting() {
        return "Reading the film's sounds first. Esc stops it.".to_owned();
    }
    let Some(now) = app.film.videos.now.as_ref().filter(|_| app.film.videos.running()) else {
        return "Pick how it is made, then press Make the video.".to_owned();
    };
    match &now.progress {
        Some(p) if !now.finishing => format!("Drawing {}, {} of {} frames. Esc stops it.", now.name, p.frame, p.frames),
        Some(_) => format!("Writing {}.", now.name),
        None => format!("Starting {}. Esc stops it.", now.name),
    }
}

/// The video that is made now, then those that are done, the last first.
pub(super) fn list(cx: &mut Cx<'_, '_>, pictures: &mut Pictures) {
    let (ui, room) = (cx.ui, cx.room);
    scroll(ui, "##film-videos", room, || {
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        let videos = &cx.app.film.videos;
        let now = videos.now.clone().filter(|_| videos.running() && !videos.waiting());
        let done: Vec<(String, String)> = videos
            .finished()
            .iter()
            .map(|v| {
                let name = v.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let seconds = v.frames as f64 / f64::from(v.options.fps.max(1));
                (name, format!("{}, {:.1} MB", secs(seconds), v.bytes as f64 / 1e6))
            })
            .collect();
        if now.is_none() && done.is_empty() {
            let why = "Those made since ick was opened are listed here";
            feedback::empty(ui, "film-no-videos", Icon::Film, "No videos yet", why, None, room);
            return;
        }
        if let Some(now) = &now {
            let picture = shown(cx, "now", now.picture.as_ref());
            let (frame, all) = now.progress.as_ref().map_or((0, 0), |p| (p.frame, p.frames));
            let facts = format!("{}, drawing {frame} of {all}", facts(now.make));
            Row { id: "film-video-now", name: &now.name, facts: &facts, picture, done: Some(frame as f32 / all.max(1) as f32), selected: true, shows: SHOWS }.show(ui, room[0]);
        }
        let film = cx.app.film.desk.as_ref().map(|d| d.film().clone());
        for (n, (name, facts)) in done.iter().enumerate().rev() {
            // The picture is the film's own as it is now, when it is of it.
            let own = film.as_ref().filter(|f| name.starts_with(&f.name));
            let picture = own.and_then(|f| pictures.small(cx.gpu, "video-row", picture::of(cx.app.film.rev), f, f.range.from + f.range.duration() * 0.5, ROW_PX));
            let id = format!("film-video-{n}");
            let hit = Row { id: &id, name, facts, picture, done: None, selected: false, shows: SHOWS }.show(ui, room[0]);
            if hit.play || hit.row {
                act(cx.app, &Act::PlayVideo { n });
            } else if hit.other {
                act(cx.app, &Act::ShowVideo { n });
            }
        }
    });
}

/// The video that is made, large; before there is one, the film itself.
pub(super) fn centre(cx: &mut Cx<'_, '_>, pictures: &mut Pictures) {
    let (ui, room) = (cx.ui, cx.room);
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
    let Some(film) = cx.app.film.desk.as_ref().map(|d| d.film().clone()) else { return };
    let (running, waiting) = (cx.app.film.videos.running(), cx.app.film.videos.waiting());
    let now = cx.app.film.videos.now.clone().filter(|_| !waiting);
    let make = now.as_ref().filter(|_| running).map_or(cx.app.film.make, |n| n.make);
    let (w, h) = make.options().size();
    let below = 6.0 * space::EDGE + size::BIG_BUTTON + STRIP_H + 3.0 * size::BODY_LINE;
    let wide = PICTURE_W.min(room[0] - 4.0 * space::EDGE).max(0.0);
    let high = (wide * 9.0 / 16.0).min(room[1] - below).max(0.0);
    let whole = Area::here(ui, room).stick(Stick::Centre, [wide, high + below]);
    let mut dock = Dock::new(ui, whole);
    dock.top(high, |area| {
        area.paint(t::BLACK);
        // The video's own shape, in the frame.
        let by = (area.width() / w as f32).min(area.height() / h as f32);
        let inside = area.stick(Stick::Centre, [w as f32 * by, h as f32 * by]);
        let picture = if running {
            shown(cx, "large", now.as_ref().and_then(|n| n.picture.as_ref()))
        } else {
            let at = cx.app.film.desk.as_ref().map_or(0.0, |d| d.head);
            let size = [inside.width() as u32, inside.height() as u32].map(|v| v.max(2));
            pictures.small(cx.gpu, "video", picture::of((cx.app.film.rev, at.to_bits())), &film, at, size)
        };
        let tip = Tip::new("The video", if running { "The last frame that was drawn" } else { "The film at the playhead, in the video's shape" });
        inside.draw(ui, |a| Seen { id: "film-video-picture", tip, picture: picture.map(|(id, _)| id), icon: Icon::Film, words: "", busy: running && picture.is_none() }.show_as(ui, a.size(), &[], None));
        if let Some(p) = now.as_ref().filter(|_| running).and_then(|n| n.progress.as_ref()) {
            let frame = format!("Frame {} of {}", p.frame, p.frames);
            let time = secs(p.frame as f64 / f64::from(make.fps));
            on_glass(ui, "film-video-frame", area.pad(Pad::all(space::EDGE)).corners().0, None, &[(frame.as_str(), t::TEXT), (time.as_str(), t::DIM)]);
        }
    });
    dock.top(2.0 * space::EDGE, |_| {});
    if !running {
        let words = match now.as_ref().and_then(|n| n.ended.as_ref().map(|e| (n, e))) {
            Some((n, Ok(took))) => format!("{} is made. It took {}. It is in the list at the left.", n.name, long(*took)),
            Some((_, Err(why))) => format!("{why}."),
            None => "Nothing is being made. Press Make the video at the right.".to_owned(),
        };
        dock.fill(|_| words_in(ui, &words));
        return;
    }
    let progress = now.as_ref().and_then(|n| n.progress.as_ref());
    let done = progress.map(|p| p.frame as f32 / p.frames.max(1) as f32);
    dock.top(size::BIG_BUTTON, |area| {
        let stop = Button::new("film-stop-video", "Stop", "Stops it. Nothing of this video is kept").icon(Icon::Stop).key(Bound::Panel("Stop the recording, the walk or the video")).big();
        let cut = area.columns(&[Len::Is(80.0), Len::REST, Len::Is(stop.natural(ui))], space::WORD);
        cut[0].draw(ui, |_| {
            let _title = push_title(ui);
            body(ui, done.map_or_else(|| "0%".to_owned(), |d| format!("{:.0}%", d * 100.0)));
        });
        cut[1].draw(ui, |_| {
            let left = progress.and_then(|p| p.time_left).map(|l| format!("{} left", about(l.as_secs_f64())));
            body(ui, if waiting { "Reading the film's sounds" } else { left.as_deref().unwrap_or("Reading the levels it needs") });
            if let Some(n) = &now {
                muted(ui, format!("{} so far", long(n.started.elapsed())));
            }
        });
        if cut[2].draw(ui, |a| stop.width(a.width()).show(ui)) == Some(true) {
            act(cx.app, &Act::StopRender {});
        }
    });
    dock.top(2.0 * space::EDGE, |area| feedback::progress(ui, area.width(), done));
    let strip: Vec<Option<Shown>> = now.as_ref().map(|n| n.strip.iter().enumerate().map(|(k, p)| shown(cx, &format!("strip-{k}"), p.as_ref())).collect()).unwrap_or_default();
    dock.top(STRIP_H, |area| frames(ui, area, STRIP, |k| strip.get(k).copied().flatten()));
    dock.top(space::EDGE, |_| {});
    dock.fill(|_| words_in(ui, "You can keep working. The video uses the film as it was when you pressed Make the video."));
}

/// How it is made.
pub(super) fn make(cx: &mut Cx<'_, '_>, shared: &mut Shared) {
    let (ui, room) = (cx.ui, cx.room);
    scroll(ui, "##film-make", room, || {
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        let Some(desk) = &cx.app.film.desk else { return };
        let (seconds, subtitles) = (desk.length(), desk.film().subtitles);
        let make = cx.app.film.make;
        let mut set = MakeSet::default();
        let took = |best: bool| cx.app.film.videos.about(Make { best, ..make }, seconds).map(about);
        let [quick, best] = [took(false), took(true)];
        let halves = |high: f32, count: usize| {
            let area = Area::here(ui, [ui.content_region_avail()[0], high + 2.0 * space::EDGE]);
            let inside = area.pad(Pad::all(space::EDGE)).columns(&vec![Len::REST; count], space::EDGE);
            (area, inside)
        };
        let (area, cells) = halves(LOOK_H, 2);
        area.draw(ui, |_| {
            for (cell, (id, name, under, on)) in cells.iter().zip([("film-quick", "Quick look", &quick, false), ("film-best", "Best", &best, true)]) {
                let does = if on { "Every frame with all its light and shadow" } else { "Rougher light and shadow, to see how it goes" };
                let line = Line { id, icon: None, name, under: under.as_deref().unwrap_or(""), does, key: Bound::None, selected: make.best == on, off: None };
                if cell.draw(ui, |a| line.show_high(ui, a.width(), LOOK_H).clicked) == Some(true) {
                    set.best = Some(on);
                }
            }
        });
        let (area, cells) = halves(SHAPE_H, 3);
        area.draw(ui, |_| {
            let all = [
                ("film-wide", Tip::new("Wide", "For a screen on its side"), [16.0, 9.0], Sides::Wide),
                ("film-square", Tip::new("Square", "As tall as it is wide"), [1.0, 1.0], Sides::Square),
                ("film-tall", Tip::new("Tall", "For a phone held upright"), [9.0, 16.0], Sides::Tall),
            ];
            for (cell, (id, tip, sides, shape)) in cells.iter().zip(all) {
                if cell.draw(ui, |a| Shape { id, tip, sides, selected: make.shape == shape }.show(ui, a.size()).clicked) == Some(true) {
                    set.shape = Some(shape);
                }
            }
        });
        let tip = Tip::new("Size", "How many dots high the picture is");
        property(ui, "film-size-row", tip, "", None, |_| {
            let on = SIZES.iter().position(|(s, ..)| *s == make.size).unwrap_or(1);
            set.size = tabs::switch(ui, "film-size", &SIZES.map(|(_, words, does)| (words, does)), on).map(|n| SIZES[n].0);
        });
        let tip = Tip::new("Frames a second", "How many pictures each second has");
        property(ui, "film-fps-row", tip, "", None, |_| {
            let on = RATES.iter().position(|(r, ..)| *r == make.fps).unwrap_or(0);
            set.fps = tabs::switch(ui, "film-fps", &RATES.map(|(_, words, does)| (words, does)), on).map(|n| RATES[n].0);
        });
        let off = (!subtitles).then_some("The film's subtitles are off: turn them on for the film first");
        set.subtitles = tick(ui, "film-make-subtitles", "Subtitles on the picture", "What is said, at the foot of the video", make.subtitles && subtitles, off);
        if !subtitles && inset(ui, Pad::sides(space::EDGE, space::ICON), |w| Button::new("film-subtitles-on", "Turn the film's subtitles on", "Each line that has a subtitle shows it").width(w).show(ui)) {
            edit(cx.app, &Edit::Subtitles { on: true }, None);
        }
        set.sound = tick(ui, "film-make-sound", "Voices, sounds and music", "Off makes a video without sound", make.sound, None);
        let larger = Some("The pictures are drawn with the disc's own textures for now");
        tick(ui, "film-larger", "Larger textures", "The sharper copies that were made of the disc's textures", false, larger);
        if set != MakeSet::default() {
            act(cx.app, &Act::Make { set });
        }
        if shared.band(ui, "film-goes-in", "What goes in it", "") {
            words_in(ui, "The people, props, sounds and music are from your Halo 2 disc.");
            words_in(ui, "A voice you typed for is made on this Mac. It is not the actor.");
            words_in(ui, "It is saved on this Mac. ick does not send it anywhere.");
        }
        fact(ui, "film-comes-to", "Comes to", "How long the video is, and what kind of file", &format!("{}, MP4", secs(seconds)));
        let off = if cx.app.film.videos.running() {
            Some("A video is being made")
        } else if cx.app.film.gpu.is_none() {
            Some("There is no graphics device to draw it with")
        } else {
            None
        };
        let button = Button::new("film-make-video", "Make the video", "Draws every frame, mixes the sound and saves an MP4 with the film").icon(Icon::Film).tone(Tone::Primary).big().off(off);
        if inset(ui, Pad::sides(space::EDGE, space::EDGE), |w| button.width(w).show(ui)) {
            act(cx.app, &Act::Render {});
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_said_as_a_person_says_it() {
        assert_eq!(long(Duration::from_secs(1)), "1 second");
        assert_eq!(long(Duration::from_secs(20)), "20 seconds");
        assert_eq!(long(Duration::from_secs(104)), "1 min 44 s");
        assert_eq!(about(0.2), "About 1 second");
        assert_eq!(facts(Make { size: 2160, ..Make::default() }), "4K, best");
    }
}
