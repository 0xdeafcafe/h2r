//! Match: a clip made on another skeleton, given to him. Its bones stand in
//! a table beside the picture, each with the one of his it is, and what is
//! still to be said of one is gold. The picture has him in the clip as it is
//! matched, and the Properties say how it is fitted and make it one of his.

use std::sync::Arc;

use dear_imgui_rs::{StyleVar, Ui};

use super::super::model::parts::{property, words_in};
use super::side::Bands;
use super::tell;
use crate::app::App;
use crate::app::anim::HZ;
use crate::app::assets::CopyRefusal;
use crate::app::pose::Character;
use crate::app::rig::matching::{Opened, Worked, because, name_of};
#[cfg(feature = "native")]
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::{Button, Tone, Tool, check};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::field::{Change, Combo, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::pane::Splitter;
use crate::ui::kit::row::{self, ChoiceRow, Column};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{Touch, still};
use crate::ui::kit::{bar, feedback};
use crate::ui::pose::short_name;
use crate::ui::shell::{Cell, Cx};

/// How wide the table starts, and the least it and the picture take.
const TABLE_W: f32 = size::RIG_MATCH_COLUMNS[0] + size::RIG_MATCH_COLUMNS[1] + size::RIG_MATCH_COLUMNS[2];
const TABLE_LEAST: f32 = size::RIGHT.0;
const PICTURE_LEAST: f32 = size::LEFT.0;

/// His bones, as the tree lets them be carried.
const HIS: &str = "rig-his-bones";
const LEAVE: &str = "Leave it out";
const OPEN: (&str, &str) = ("Open a file...", "A .glb or .gltf with a clip made on another skeleton");

/// The match, and his bones by name.
struct Now {
    open: Arc<Opened>,
    worked: Arc<Worked>,
    his: Vec<String>,
}

impl Now {
    fn of(app: &mut App) -> Result<Self, String> {
        let worked = app.match_worked()?;
        let open = app.pose.matching.open().cloned().ok_or("no clip is open")?;
        let bones = app.pose_nodes().map_err(|e| e.to_string())?.len();
        let his = (0..bones).map(|n| app.pose_bone_name(n)).collect();
        Ok(Self { open, worked, his })
    }

    /// The list a bone of the clip's is picked in: to leave it out, and his.
    /// What was picked for it, answered as `match_choose` takes it.
    fn pick(&self, source: usize, list: impl FnOnce(&str, Option<Icon>, &[&str], usize) -> Option<usize>) -> Option<Option<usize>> {
        let row = self.worked.row(source)?;
        let (shown, icon, on) = match (row.target, row.why) {
            (Some(n), _) => (self.his[n].as_str(), Some(Icon::Bone), n + 1),
            (None, Some(_)) => (LEAVE, None, 0),
            (None, None) => ("pick one...", None, self.his.len() + 1),
        };
        let mut names = vec![LEAVE];
        names.extend(self.his.iter().map(String::as_str));
        list(shown, icon, &names, on).map(|n| n.checked_sub(1))
    }
}

/// Lets a bone of the tree be carried to a row.
pub(super) fn carry(ui: &Ui, on: &Touch, node: usize, name: &str) {
    drag::carry(ui, on, || Carried {
        what: Cargo::Entry { of: HIS.to_owned(), key: node.to_string() },
        name: name.to_owned(),
        icon: Icon::Bone,
        picture: None,
        count: 1,
    });
}

/// `24 of 26 matched`.
fn matched(worked: &Worked) -> String {
    format!("{} of {} matched", worked.found(), worked.matched.rows.len())
}

/// What is left to say, for the status bar. `left`: the bones by name.
fn left_words(left: &[&str]) -> String {
    const COUNTS: [&str; 9] = ["One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine"];
    let Some(before) = left.len().checked_sub(1) else {
        return "Every bone has its place. Play the clip, then make it one of his.".to_owned();
    };
    let count = COUNTS.get(before).map_or_else(|| left.len().to_string(), |w| (*w).to_owned());
    let what = if left.iter().all(|n| anim_edit::is_finger(n)) { "finger" } else { "bone" };
    if before == 0 {
        format!("{count} {what} has nowhere to go. Leave it out, or pick a bone for it.")
    } else {
        format!("{count} {what}s have nowhere to go. Leave them out, or pick a bone for them.")
    }
}

/// `62 frames, 2.07 s`.
fn length(frames: usize) -> String {
    let seconds = frames as f32 / HZ;
    format!("{}, {seconds:.2} s", crate::app::frame::plural(frames, "frame", "frames"))
}

/// Asks for a file and opens it.
#[cfg(feature = "native")]
fn ask(app: &mut App) {
    let picked = FileDialog::new().set_title("Open a clip").add_filter("glTF", &["glb", "gltf"]).pick_file();
    if let Some(path) = picked {
        let done = app.match_open(&path);
        tell(app, done);
    }
}

/// Asks the page for a file, which opens it as it comes.
#[cfg(not(feature = "native"))]
fn ask(app: &mut App) {
    app.ask_match();
}

#[derive(Default)]
pub(super) struct Table {
    /// Only the rows that nothing was found for.
    only: bool,
    bands: Bands,
    /// How wide it was made by hand.
    wide: Option<f32>,
    /// What the status bar says of it: the hint, and how much is matched.
    said: Option<(String, String)>,
}

impl Table {
    /// The file, and which of its clips he plays.
    fn source(cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let open = app.pose.matching.open().cloned();
        let shown = open.as_ref().map_or_else(|| "No file".to_owned(), |o| o.file());
        let files = app.pose.matching.files.clone();
        let (mut asks, mut go) = (false, None);
        bar::word(ui, "From");
        Combo::new("rig-match-file", Tip::new("From", "The file the clip is in"), &shown, size::COMBO_MIN).icon(Icon::Film).bar().list(ui, || {
                for (n, path) in files.iter().enumerate() {
                    let on = open.as_ref().is_some_and(|o| o.path == *path);
                    let folder = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
                    if MenuRow::new(&format!("rig-match-file-{n}"), &name_of(path)).does(&folder).radio(on).show(ui) {
                        go = Some(path.clone());
                    }
                }
                if !files.is_empty() {
                    menu::rule(ui);
                }
                asks = MenuRow::new("rig-match-open", OPEN.0).does(OPEN.1).icon(Icon::FolderOpen).show(ui);
        });
        if let Some(path) = go {
            let done = app.match_open(&path);
            tell(app, done);
        }
        if asks {
            ask(app);
        }
        let off = open.is_none().then_some("Open a file first");
        let clips: Vec<&str> = open.iter().flat_map(|o| o.clips.iter().map(String::as_str)).collect();
        let on = open.as_ref().map_or(0, |o| o.clip);
        let tip = Tip::new("Clip", "Which of the file's clips he plays");
        bar::next(ui);
        bar::word(ui, "Clip");
        let field = Combo::new("rig-match-clip", tip, clips.get(on).copied().unwrap_or(""), size::COMBO_MIN).bar().off(off);
        if let Some(n) = field.choose(ui, &clips, on) {
            let done = app.match_clip(n);
            tell(app, done);
        }
    }

    /// The clip's transport, after the switch that brings the bench in front.
    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        bar::gap(ui);
        Self::source(cx);
        bar::gap(ui);
        let m = &mut cx.app.pose.matching;
        let off = m.open().is_none().then_some("Open a file first");
        let frames = m.frames().max(1);
        let play = &mut m.play;
        if Tool::new("rig-match-start", Icon::ToStart, "To the start", "Holds the clip at its first frame").off(off).show(ui) {
            crate::ui::kit::touch::acted("to_the_start");
            play.scrub(0.0, frames);
        }
        bar::next(ui);
        let (icon, name, does) = if play.playing { (Icon::Pause, "Pause", "Holds the clip where it is") } else { (Icon::Play, "Play", "Plays the clip on him") };
        if Tool::new("rig-match-play", icon, name, does).key(Bound::Own("K")).off(off).show(ui) {
            play.toggle(frames);
        }
        bar::next(ui);
        if Tool::new("rig-match-loop", Icon::Repeat, "Again and again", "Starts over when it ends").switch(play.looping).off(off).show(ui) {
            play.looping = !play.looping;
        }
    }

    /// How wide the table is in a document `w` wide.
    pub(super) fn width(&self, w: f32) -> f32 {
        let [least, most] = Self::ends(w);
        self.wide.unwrap_or(TABLE_W).clamp(least, most).round()
    }

    fn ends(w: f32) -> [f32; 2] {
        let least = TABLE_LEAST.min(w * 0.6);
        [least, (w - PICTURE_LEAST).max(least)]
    }

    /// The line between the picture and the table, in a document `room` big.
    pub(super) fn splitter(&mut self, ui: &Ui, room: [f32; 2]) {
        let mut wide = self.width(room[0]);
        let line = Splitter { id: "rig-match-width", upright: true, length: room[1], after: true, usual: &[TABLE_W], ends: Self::ends(room[0]) };
        if line.show(ui, &mut wide) {
            self.wide = (wide != TABLE_W).then_some(wide);
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, c: &Character) {
        use crate::ui::kit::layout::{Area, Dock};
        let (ui, room) = (cx.ui, cx.room);
        self.said = None;
        if cx.app.pose.matching.open().is_none() {
            let hint = "Open a clip made on another skeleton. His bones are found for it by name and by place";
            if feedback::empty(ui, "rig-no-clip", Icon::Film, "No clip to match", hint, Some(OPEN), room) {
                ask(cx.app);
            }
            return;
        }
        let moved = cx.app.match_follow();
        let now = match Now::of(cx.app) {
            Ok(now) => now,
            Err(why) => {
                feedback::empty(ui, "rig-no-match", Icon::Warning, "The clip could not be matched", &why, None, room);
                return;
            }
        };
        let left: Vec<&str> = now.worked.left().map(|s| now.open.labels[s].as_str()).collect();
        let count = matched(&now.worked);
        self.said = Some((left_words(&left), count.clone()));
        still(ui, "##rig-match", room, || {
            let mut pane = Dock::new(ui, Area::here(ui, room));
            pane.top(size::PANE_TOOLS, |head| self.top(ui, cx.app, &count, head.width()));
            let to = format!("To the {}", short_name(&c.name));
            let from = format!("From {}", now.open.file());
            let width = room[0].min(TABLE_W) / TABLE_W;
            let columns = [
                (from.as_str(), size::RIG_MATCH_COLUMNS[0] * width),
                (to.as_str(), size::RIG_MATCH_COLUMNS[1] * width),
                ("Because", 0.0),
            ].map(|(title, width)| Column { title, width, right: false });
            pane.top(size::BAND, |_| row::table_head(ui, "rig-match-head", &columns, None));
            pane.rest().scroll(ui, "##rig-match-rows", |column| {
                column.put(|_| self.rows(ui, cx.app, &now, &columns, cx.focused, moved));
            });
        });
    }

    /// What stands over the table.
    fn top(&mut self, ui: &Ui, app: &mut App, count: &str, w: f32) {
        let wide = ui.calc_text_size(count)[0].ceil() + space::EDGE;
        bar::pane_bar(ui, "rig-match-commands", w, wide, |end, room| {
            if end == bar::End::Right {
                let count = crate::ui::kit::words::fit(ui, count, room);
                bar::said(ui, &count);
                return;
            }
            let does = "Finds every bone again, whatever was picked by hand";
            if Button::new("rig-match-again", "Match by name and place", does).icon(Icon::Refresh).beside_field().show(ui) {
                let done = app.match_again();
                tell(app, done);
            }
            bar::gap(ui);
            check(ui, "rig-match-only", &Tip::new("Only what is left", "Shows only the bones that nothing was found for"), &mut self.only, false, None);
        });
    }

    fn rows(&mut self, ui: &Ui, app: &mut App, now: &Now, columns: &[Column<'_>], focused: bool, moved: bool) {
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        let picked = app.pose.matching.picked;
        let shown = now.worked.matched.rows.iter().filter(|m| !self.only || m.why.is_none());
        let mut any = false;
        for m in shown {
            any = true;
            let label = now.open.labels[m.source].as_str();
            let id = format!("rig-match-{}", m.source);
            let line = ChoiceRow {
                icon: Icon::Bone,
                columns,
                cells: &[label, "", because(m, label)],
                at: 1,
                asks: m.why.is_none(),
                selected: picked == Some(m.source),
                focused,
            };
            let mut chosen = None;
            let on = line.show(ui, &id, |w, ink| {
                chosen = now.pick(m.source, |shown, icon, names, at| {
                    let id = format!("{id}-to");
                    let tip = Tip::new("Which bone it is", "The one of his that does what this one does");
                    let combo = Combo::new(&id, tip, shown, w).ink(ink).cell();
                    icon.map_or(combo, |i| combo.icon(i)).choose(ui, names, at)
                });
            });
            let takes = |c: &Carried| match &c.what {
                Cargo::Entry { of, .. } if of == HIS => Some(Ok(format!("{} is {label}", c.name))),
                _ => None,
            };
            if let Some(Carried { what: Cargo::Entry { key, .. }, .. }) = drag::land(ui, on.min, on.max, takes) {
                chosen = key.parse().ok().map(Some);
            }
            if moved && picked == Some(m.source) {
                ui.set_scroll_here_y(0.5);
            }
            if on.clicked {
                app.match_pick(m.source);
            }
            if let Some(to) = chosen {
                choose(app, m.source, Some(to));
            }
        }
        if !any {
            let hint = "Every bone has one of his, or is left out";
            feedback::empty(ui, "rig-match-done", Icon::Bone, "Nothing is left", hint, None, [ui.content_region_avail()[0], 5.0 * size::ROW]);
        }
    }

    /// The Properties: the bone picked, how the clip is fitted, and what is
    /// made of it.
    pub(super) fn side(&mut self, cx: &mut Cx<'_, '_>, c: &Character) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        if app.pose.matching.open().is_none() {
            return words_in(ui, "Open a clip made on another skeleton to match it to him.");
        }
        let now = match Now::of(app) {
            Ok(now) => now,
            Err(why) => return words_in(ui, &why),
        };
        self.bone(ui, app, &now);
        self.whole(ui, app, c);
        self.makes(ui, app, &now);
    }

    fn bone(&mut self, ui: &Ui, app: &mut App, now: &Now) {
        let Some(m) = app.pose.matching.picked.and_then(|s| now.worked.row(s)) else {
            if self.bands.show(ui, "rig-match-one", "Bone", "none picked", true) {
                words_in(ui, "Click a row, or a bone in the picture, to pick it.");
            }
            return;
        };
        let label = &now.open.labels[m.source];
        let title = if m.target.is_some() || m.why.is_some() { "Match" } else { "No match" };
        if !self.bands.show(ui, "rig-match-one", title, label, true) {
            return;
        }
        let by_hand = m.why == Some(anim_edit::Why::Choice);
        let tip = Tip::new("Goes to", "The bone of his that does what this one does");
        let mut chosen = None;
        let goes = Property { id: "rig-match-goes", tip, change: if by_hand { Change::Everywhere } else { Change::None }, was: "found by itself", ..Property::default() };
        let hit = goes.show(ui, |w, _| {
            let picked = now.pick(m.source, |shown, icon, names, at| {
                let combo = Combo::new("rig-match-goes-field", tip, shown, w);
                icon.map_or(combo, |i| combo.icon(i)).choose(ui, names, at)
            });
            chosen = picked.map(Some);
        });
        if hit.reset {
            chosen = Some(None);
        }
        if let Some(&n) = now.worked.follow.get(&m.source) {
            let tip = Tip::new("Or follow", "The nearest bone of his that is free");
            property(ui, "rig-match-follow", tip, "", None, |_| {
                if Button::new("rig-match-follow-field", &now.his[n], tip.does).beside_field().show(ui) {
                    chosen = Some(Some(Some(n)));
                }
            });
        }
        if let Some(to) = chosen {
            choose(app, m.source, to);
        }
    }

    fn whole(&mut self, ui: &Ui, app: &mut App, c: &Character) {
        if !self.bands.show(ui, "rig-match-whole", "Whole clip", "", true) {
            return;
        }
        let mut fit = app.pose.matching.fit();
        let his = format!("The {}'s height", short_name(&c.name));
        let sizes = [his.as_str(), "The clip's own size"];
        let on = usize::from(fit.size.is_some());
        let tip = Tip::new("Fits to", "How far a step goes: as far as his legs are long, or as far as it did");
        property(ui, "rig-match-size", tip, "", None, |w| {
            if let Some(n) = Combo::new("rig-match-size-field", tip, sizes[on], w).choose(ui, &sizes, on) {
                fit.size = (n == 1).then(App::match_own_size);
            }
        });
        let tip = Tip::new("Feet", "A foot that stands does not slide");
        property(ui, "rig-match-feet", tip, "", None, |_| {
            check(ui, "rig-match-feet-field", &Tip::new("stay on the ground", tip.does), &mut fit.feet, false, None);
        });
        let tip = Tip::new("Hands", "Hands go where theirs went, so that two that met still meet");
        property(ui, "rig-match-hands", tip, "", None, |_| {
            check(ui, "rig-match-hands-field", &Tip::new("keep their reach", tip.does), &mut fit.hands, false, None);
        });
        let ways = ["The pelvis", "Stays on the spot"];
        let on = usize::from(!fit.walks);
        let tip = Tip::new("Walks by", "What carries him along as he goes");
        property(ui, "rig-match-walks", tip, "", None, |w| {
            if let Some(n) = Combo::new("rig-match-walks-field", tip, ways[on], w).choose(ui, &ways, on) {
                fit.walks = n == 0;
            }
        });
        app.pose.matching.set_fit(fit);
    }

    fn makes(&mut self, ui: &Ui, app: &mut App, now: &Now) {
        if !self.bands.show(ui, "rig-match-makes", "Makes", "", true) {
            return;
        }
        let tip = Tip::new("Clip", "What the clip is called. A word and a colon before it say how he stands when it plays: posing:wave");
        property(ui, "rig-match-name", tip, "", None, |w| {
            TextField::new("rig-match-name-field", tip, "Name the clip", w).show(ui, &mut app.pose.matching.name);
        });
        let words = length(now.open.frames());
        super::super::parts::fact(ui, "rig-match-length", "Length", "As long as it was: 30 frames are a second", &words);
        let refused = now.worked.made.as_ref().err();
        let named = !app.pose.matching.name.trim().is_empty();
        let off = refused.map(String::as_str).or_else(|| (!named).then_some("Name the clip first"));
        let does = "Adds it to the clips he has, in the package you save to";
        let make = crate::ui::kit::layout::column(ui, |column| {
            column.inset(crate::ui::kit::layout::Pad::all(space::ICON), |inner| {
                inner.put(|w| Button::new("rig-match-make", "Make the clip", does).tone(Tone::Primary).width(w).beside_field().off(off).show(ui))
            })
        });
        let to = format!("Saves to {}.", app.write_target_name());
        words_in(ui, refused.unwrap_or(&to));
        for note in now.worked.made.iter().flat_map(|made| &made.notes) {
            words_in(ui, note);
        }
        if make {
            let name = app.pose.matching.name.trim().to_owned();
            let made = app.save_package(None).and_then(|package| {
                app.match_make(&package).map(|clip| clip.made(&name)).map_err(|e| match e {
                    CopyRefusal::Params(why) | CopyRefusal::Refused(why) | CopyRefusal::Failed(why) => why,
                })
            });
            app.pose.said = Some(made);
        }
    }

    /// What the status bar has: the hint, and its cells.
    pub(super) fn status(&self) -> (String, Vec<Cell>) {
        let Some((hint, count)) = &self.said else {
            return ("Open a clip made on another skeleton to give it to him.".to_owned(), Vec::new());
        };
        let cells = vec![
            Cell { id: "matched", words: count.clone(), does: "How many of the clip's bones have one of his", acts: false },
            Cell { id: "kept", words: "Remembered for the next clip from this kind of file".to_owned(), does: "What you pick is kept by the names of the bones", acts: false },
        ];
        (hint.clone(), cells)
    }
}

/// Says which of his bones `source` is, and picks it.
fn choose(app: &mut App, source: usize, to: Option<Option<usize>>) {
    let done = app.match_choose(source, to);
    let fine = done.is_ok();
    tell(app, done);
    if fine {
        app.match_pick(source);
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::app::pose::RigBench;
    use crate::app::shell::LinkPage;
    use crate::app::tag_tests;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button as Mouse, Step};

    /// The middle of the part whose label ends with `id`, as a step clicks.
    fn part(h: &Headless, id: &str) -> Option<String> {
        let [x0, y0, x1, y1] = h.scene.items.iter().find(|i| i.label.ends_with(id))?.rect;
        Some(format!("{},{}", (x0 + x1) * 0.5, (y0 + y1) * 0.5))
    }

    fn press(h: &mut Headless, app: &mut App, id: &str) {
        let at = part(h, id).unwrap_or_else(|| panic!("{id} is not drawn"));
        h.step(app, &Step::Click(at, Mouse::Left)).unwrap();
        frames(h, app);
    }

    fn frames(h: &mut Headless, app: &mut App) {
        for _ in 0..3 {
            h.frame(app, 1.0 / 60.0).unwrap();
        }
    }

    /// On the invented stickman: no file, a file whose bone is found, its
    /// row picked, and what stands in the Properties for it.
    #[test]
    fn a_clip_is_matched_in_the_window() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let t = crate::app::shell_tests::Temp::new("rig-match");
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        let (mut app, ..) = tag_tests::app_with_registry(&t.0, crate::api::anim::tests::anim_map(true), tag_tests::registry());
        let stickman = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"bipd").unwrap().id;
        // The level comes forward as it opens, before the page is asked for.
        frames(&mut h, &mut app);
        app.pose_open(stickman).unwrap();
        app.open_link_page(LinkPage::Pose);
        frames(&mut h, &mut app);
        press(&mut h, &mut app, "###rig-bench-2");
        assert_eq!(app.pose.bench, RigBench::Match);
        assert!(part(&h, "###rig-match-head-0").is_none(), "nothing is open yet");

        let file = crate::api::anim::transfer_tests::gltf(&t.0, ["Body", "Arm"], 1);
        app.match_open(std::path::Path::new(&file)).unwrap();
        frames(&mut h, &mut app);
        assert!(part(&h, "###rig-match-0").is_none(), "the bone that does not move is not asked for");
        press(&mut h, &mut app, "###rig-match-1");
        assert_eq!((app.pose.matching.picked, app.pose.selected), (Some(1), Some(1)), "his bone lights with the clip's");
        for id in ["###rig-match-1-to", "###rig-match-goes-field", "###rig-match-make"] {
            assert!(part(&h, id).is_some(), "{id}");
        }
        // The clip's transport has no room in the bar: it is under the arrow.
        press(&mut h, &mut app, "##rig-more");
        assert!(part(&h, "##rig-match-play").is_some());
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
        frames(&mut h, &mut app);

        // With everything found, only what is left is nothing.
        press(&mut h, &mut app, "rig-match-only");
        assert!(part(&h, "###rig-match-1").is_none());
    }

    #[test]
    fn what_is_left_is_said_in_a_sentence() {
        assert_eq!(left_words(&["LeftHandPinky1", "RightHandPinky1"]), "Two fingers have nowhere to go. Leave them out, or pick a bone for them.");
        assert_eq!(left_words(&["Tail"]), "One bone has nowhere to go. Leave it out, or pick a bone for it.");
        assert!(left_words(&["Tail"; 12]).starts_with("12 bones have"));
        assert!(left_words(&[]).starts_with("Every bone"));
    }

    #[test]
    fn a_length_is_in_frames_and_seconds() {
        assert_eq!(length(62), "62 frames, 2.07 s");
        assert_eq!(length(1), "1 frame, 0.03 s");
    }

    #[test]
    fn the_table_leaves_the_picture_room() {
        let table = Table::default();
        assert_eq!(table.width(1100.0), TABLE_W);
        assert_eq!(table.width(700.0), 460.0);
        assert!(table.width(300.0) < 300.0);
    }
}
