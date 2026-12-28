//! The lists at the left: the cameras and what was recorded before, the
//! takes with what the camera guessed in each, and the clips he has.

use dear_imgui_rs::StyleVar;

use super::super::model::parts::tools;
use super::{OUT, act, go, next_guess};
use crate::app::mocap::{Act, From, Step, VIDEOS, part_words, take_words};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::pane_search;
use crate::ui::kit::row::{Row, group};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;

const NO_DIALOG: &str = "There is no file dialog here: mocap.do's video takes a file";

#[derive(Default)]
pub(super) struct Lists;

/// Ask for a video and make a take of it.
fn video(cx: &mut Cx<'_, '_>) {
    let dialog = crate::ui::file_dialog::FileDialog::new().set_title("A video of the movement").add_filter("Video", &VIDEOS);
    if let Some(file) = dialog.pick_file() {
        act(cx.app, &Act::Video { file });
    }
}

impl Lists {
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
            group(ui, "Cameras");
            for camera in bench.cameras.iter().flatten() {
                let on = matches!(&bench.from, Some(From::Camera(c)) if c.id == camera.id);
                let note = if on && bench.looking() { "on" } else { "" };
                let id = format!("mocap-camera-{}", camera.id);
                if Row::new(&id, &camera.name).icon(Icon::Camera).note(note).selected(on, cx.focused).does("Reads you with this camera").off(busy).show(ui).clicked {
                    asked = Some(Act::Camera { id: camera.id.clone() });
                }
            }
            if bench.cameras.as_ref().is_some_and(Vec::is_empty) {
                super::super::parts::words_in(ui, "None was found. Connect one, then Refresh.");
            }
            group(ui, "Or a video");
            let name = match &bench.from {
                Some(from @ From::Video(_)) => from.name(),
                _ => "Video file\u{2026}".to_owned(),
            };
            let off = busy.or((!cx.studio.dialogs).then_some(NO_DIALOG));
            let does = "Makes a take of a video of one person, up to five minutes. One let go over the window does too";
            open = Row::new("mocap-video", &name).subtitle("MP4 or MOV").icon(Icon::Film).does(does).off(off).show(ui).clicked;
            let kept = bench.kept.as_deref().unwrap_or_default();
            if !kept.is_empty() {
                group(ui, "Kept");
            }
            for name in kept {
                let id = format!("mocap-kept-{name}");
                let on = *name == bench.name;
                if Row::new(&id, name).icon(Icon::Record).selected(on, cx.focused).does("Opens it with its takes. The pictures of you were never kept").off(busy).show(ui).clicked && !on {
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
    pub(super) fn takes(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let front = cx.app.mocap.take;
        let busy = cx.app.mocap.busy().then_some(OUT);
        let none = busy.or(front.is_none().then_some("Record a take first"));
        tools(ui, || {
            let off = busy.or_else(|| cx.app.mocap.no_camera());
            if Tool::new("mocap-again", Icon::Record, "Record another", super::pictures::RECORD).off(off).show(ui) {
                act(cx.app, &Act::Record {});
            }
            bar::next(ui);
            let best = front.is_some() && cx.app.mocap.edits.now().best == front;
            if Tool::new("mocap-best", Icon::Star, "The best one", "Marks the take in front. It is the one that opens next time").switch(best).off(none).show(ui)
                && let Some(take) = front
            {
                act(cx.app, &Act::Best { take });
            }
            bar::next(ui);
            if Tool::new("mocap-remove", Icon::Delete, "Take it off the list", "Undo brings it back").off(none).show(ui)
                && let Some(take) = front
            {
                act(cx.app, &Act::Remove { take });
            }
        });
        let cleans = cx.app.mocap.step == Step::CleanUp;
        let solved = if cleans { cx.app.mocap_solved() } else { None };
        let h = (cx.room[1] - size::PANE_TOOLS).max(size::ROW);
        let room = [cx.room[0], h];
        let (mut pick, mut to) = (None, None);
        let mut next = false;
        scroll(ui, "##mocap-takes", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let bench = &cx.app.mocap;
            if bench.takes().next().is_none() {
                feedback::empty(ui, "mocap-none", Icon::Film, "No takes yet", "Every recording is a take, and all of them are kept", None, room);
                return;
            }
            let best = bench.edits.now().best;
            for taken in bench.takes() {
                let (id, name) = (format!("mocap-take-{}", taken.id), format!("Take {}", taken.id));
                let (words, long) = (take_words(&taken.take), super::secs(taken.length()));
                let icon = if best == Some(taken.id) { Icon::Star } else { Icon::Film };
                if Row::new(&id, &name).subtitle(&words).note(&long).icon(icon).selected(front == Some(taken.id), cx.focused).does("Puts it in front").off(busy).show(ui).clicked {
                    pick = Some(taken.id);
                }
            }
            let Some(solved) = &solved else { return };
            group(ui, &format!("Camera guessed {}", solved.guesses.len()));
            for (n, guess) in solved.guesses.iter().enumerate() {
                let id = format!("mocap-guess-{n}");
                let note = format!("{:.1} to {:.1} s", guess.from, guess.to);
                let does = "It was not seen here. The movement goes on from before it to after it";
                if Row::new(&id, part_words(guess.part)).icon(Icon::Warning).note(&note).does(does).show(ui).clicked {
                    to = Some(guess.from as f32);
                }
            }
            if !solved.guesses.is_empty() {
                let row = Row::new("mocap-next-guess", "The next one").icon(Icon::Forward).does("G goes there too");
                next = row.show(ui).clicked;
            }
        });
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

    /// His clips, for one to be replaced.
    pub(super) fn clips(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        pane_search(ui, room[0], |area| {
            let tip = Tip::new("Search his clips", "Shows only the clips with this in their name").key(Bound::None);
            search(ui, "mocap-find", tip, "Search his clips", &mut cx.app.mocap.put.find, area.width())
        });
        let h = (room[1] - size::PANE_SEARCH - space::ICON).max(size::ROW);
        let room = [room[0], h];
        let clips = match cx.app.mocap_clips() {
            Ok(clips) => clips,
            Err(why) => {
                feedback::empty(ui, "mocap-no-clips", Icon::Film, "No clips to list", &why, None, room);
                return;
            }
        };
        let find = cx.app.mocap.put.find.trim().to_lowercase();
        let rows: Vec<_> = clips.iter().filter(|c| find.is_empty() || c.name.to_lowercase().contains(&find)).collect();
        let over = cx.app.mocap.put.over;
        let mut picked = None;
        scroll(ui, "##mocap-clips", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            if rows.is_empty() {
                feedback::empty(ui, "mocap-no-clip", Icon::Search, "No clip like that", "Search for part of its name, such as idle", None, room);
                return;
            }
            crate::ui::kit::row::tree::clipped(ui, 0..rows.len(), None, |n| (0, None, over == Some(rows[n].index)), |n| {
                let clip = rows[n];
                let (id, note) = (format!("mocap-clip-{}", clip.index), clip.frames.to_string());
                let does = "Yours takes its place in your package. The one on the disc is left as it is";
                if Row::new(&id, &clip.name).tree(0, None).icon(Icon::Film).note(&note).selected(over == Some(clip.index), cx.focused).does(does).off(clip.error.as_deref()).show(ui).clicked {
                    picked = Some(clip.index);
                }
            });
        });
        if let Some(clip) = picked {
            act(cx.app, &Act::Over { clip: Some(clip) });
        }
    }
}
