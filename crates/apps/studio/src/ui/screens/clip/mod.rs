//! A clip and its keys (docs/apps/studio/design/animation.md, "Clip"): him
//! as he moves ([`picture`]) over the clip's tracks ([`tracks`]), his clips
//! and his bones at the left ([`clips`], [`bones`]), what is at the playhead
//! and the clip itself at the right ([`side`]), and what is wrong with it
//! ([`check`]). A new clip asks how it starts ([`start`]).
//!
//! What it shows and does is the app's (`app::anim::bench`), which
//! `clip.view` and `clip.do` work on too.

mod bones;
mod check;
mod clips;
mod graph;
mod menus;
mod picture;
mod side;
mod start;
mod tracks;

use std::collections::BTreeSet;
use std::rc::Rc;

use anim_edit::AnimDoc;
use dear_imgui_rs::{Key, MouseButton, StyleVar, Ui};

use super::model::free;
use super::model::parts::short;
use super::lit_by;
use super::tag;
use crate::app::anim::bench::{Act, ClipPage, Showing, Tool as Does};
use crate::app::anim::node_label;
use crate::app::anim::view::Clip as Shown;
use crate::app::pose::Angle;
use crate::app::shell::Page;
use crate::app::tag_doc::TagEntry;
use crate::app::{App, frame};
use crate::ui::interact;
use crate::ui::kit::button::{Tool, check as check_box};
use crate::ui::kit::field::Combo;
use crate::ui::kit::form::Settings;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::{bar, feedback, run, tabs};
use crate::ui::kit::tokens::size;
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const CLIPS: &str = "clips";
const BONES: &str = "bones";
const TIMELINE: &str = "timeline";
const CHECK: &str = "check";
const PROPERTIES: &str = "properties";
const ALSO_PLAYS: &str = "also-plays";
const PREVIEW: &str = "graph-preview";

const SHOW_W: f32 = size::VALUE_ROW_NUMBER;

/// Do `act` to what is picked. What came of it is in the status bar.
fn act(app: &mut App, act: &Act) {
    let _said = app.clip_act(act);
}

/// Why a drag did nothing, until another does something.
fn tell(app: &mut App, done: Result<(), String>) {
    app.anim.bench.said = done.err().map(Err);
}

fn doc_of<'a>(app: &'a App, s: &Showing) -> Option<&'a AnimDoc> {
    app.anim_doc(s.doc?).ok()
}

fn bone_name(app: &App, s: &Showing, node: usize) -> String {
    doc_of(app, s).map_or_else(|| format!("bone {node}"), |d| node_label(d.nodes(), node))
}

/// The bones with a key at the playhead.
fn keyed_here(app: &App, s: &Showing) -> BTreeSet<usize> {
    let frame = app.anim.bench.frame();
    let Some(doc) = doc_of(app, s) else { return BTreeSet::new() };
    doc.channels().filter(|(.., keys)| keys.binary_search_by_key(&frame, |k| k.frame).is_ok()).map(|(n, ..)| n).collect()
}

/// The clip has no key yet.
fn nothing_keyed(app: &App, s: &Showing) -> bool {
    doc_of(app, s).is_some_and(|d| d.channels().next().is_none())
}

/// Why there is nothing to mirror: with no bone picked, a clip with no key
/// has no sides to swap.
fn no_mirror<'a>(app: &App, s: &'a Showing) -> Option<&'a str> {
    let bare = app.anim.bench.bones.is_empty() && nothing_keyed(app, s);
    s.why.as_deref().or(bare.then_some("Nothing is keyed yet. Pick a bone, or key the body first"))
}

/// The frames with a key on the bones picked, or on any with none picked.
fn stops(app: &App, s: &Showing) -> BTreeSet<usize> {
    let bones = &app.anim.bench.bones;
    let Some(doc) = doc_of(app, s) else { return BTreeSet::new() };
    doc.channels().filter(|(n, ..)| bones.is_empty() || bones.contains(n)).flat_map(|(.., keys)| keys).map(|k| k.frame).collect()
}

/// Put the playhead on frame `to`.
fn go(app: &mut App, s: &Showing, to: usize) {
    app.anim.bench.head.scrub(to as f32, s.frames);
}

/// The keys picked once more, from the playhead on.
fn duplicate(app: &mut App) {
    if app.anim.bench.keys.is_empty() {
        tell(app, Err("Pick the keys to copy first".to_owned()));
        return;
    }
    act(app, &Act::Copy {});
    act(app, &Act::Paste { across: false });
}

/// Start or end the part that repeats at the playhead.
fn repeat(app: &mut App, s: &Showing, end: usize) {
    let last = s.frames.saturating_sub(1);
    let bench = &mut app.anim.bench;
    let mut range = bench.range.unwrap_or([0, last]);
    range[end] = bench.frame().min(last);
    bench.range = (range[0] < range[1] && range != [0, last]).then_some(range);
}

/// Move the playhead on by `dt` seconds of play, inside the part that
/// repeats when it is there.
fn advance(app: &mut App, dt: f32, frames: usize) {
    let bench = &mut app.anim.bench;
    let was = bench.head.frame;
    match bench.range.filter(|r| was <= r[1] as f32) {
        Some([from, to]) => {
            bench.head.advance(dt, to + 1);
            // Round from its end is back at its start, not the clip's.
            if bench.head.playing && bench.head.frame < was {
                bench.head.frame = (bench.head.frame + from as f32).min(to as f32);
            }
        }
        None => bench.head.advance(dt, frames),
    }
}

/// Ask for a file and bring its clip in.
#[cfg(feature = "native")]
fn bring(app: &mut App) {
    let dialog = crate::ui::file_dialog::FileDialog::new().set_title("Bring in a clip").add_filter("Animation", &["glb", "gltf", "jma", "GLB", "GLTF", "JMA"]);
    if let Some(file) = dialog.pick_file() {
        act(app, &Act::Bring { file });
    }
}

/// Ask the page for a file, whose clip comes in once it is picked.
#[cfg(not(feature = "native"))]
fn bring(app: &mut App) {
    app.ask_clip();
}

/// Whether the keyboard is the Clip's: it is in front, and none of the panes
/// beside it with keys of their own has the focus.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    use interact::Panel;
    app.clip_in_front() && !matches!(interact::focused(), Some(Panel::Outliner | Panel::TagData | Panel::Library))
}

/// What there is to show of the graph in front.
enum Front {
    /// The map shown has no such tag.
    Missing,
    /// It does not read, and why.
    Unread(String),
    /// It has no clip.
    Nothing,
    Here(Showing),
}

/// The part of the screen that has the keyboard.
#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    Picture,
    /// The kit's timeline answers its own.
    Tracks,
    Beside,
}

#[derive(Default)]
pub(in crate::ui) struct Clip {
    front: Option<(usize, Rc<Front>)>,
    tag: Option<TagEntry>,
    beside: tag::side::Panes,
    /// What was picked, and the tool, in the last frame.
    was: (Option<usize>, Does),
    view: picture::View,
    clips: clips::Clips,
    graph: graph::Routes,
    bones: bones::Bones,
    tracks: tracks::Tracks,
    side: side::Side,
    /// How many things are wrong, after the pane's name.
    wrong: usize,
}

#[derive(serde::Deserialize, serde::Serialize)]
struct Restart {
    clip: String,
    model: Option<String>,
    frame: f32,
}

const RESTART: &str = "selected clip";

fn pressed(ui: &Ui, key: Key) -> bool {
    ui.is_key_pressed_with_repeat(key, false)
}

impl Clip {
    /// What is in front, asked once a frame before any part draws.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) -> Rc<Front> {
        let at = cx.ui.frame_count();
        if let Some((frame, front)) = &self.front
            && *frame == at
        {
            return front.clone();
        }
        let front = Rc::new(self.look(cx));
        self.front = Some((at, front.clone()));
        front
    }

    fn look(&mut self, cx: &mut Cx<'_, '_>) -> Front {
        let was = self.tag.as_ref().map(|entry| entry.id);
        self.tag = tag::entry(cx.app).cloned();
        let Some(entry) = self.tag.clone() else { return Front::Missing };
        if was.is_some() && was != Some(entry.id) {
            self.graph = graph::Routes::default();
        }
        self.beside.sync(cx, &entry);
        let page = cx.app.anim.bench.page;
        if self.graph.mode() != page as usize && cx.app.clip_graph() == Some(entry.id) {
            self.graph.show(page as usize);
            cx.show_pane(if page == ClipPage::Clip { BONES } else { CLIPS });
        }
        let ui = cx.ui;
        let app = &mut *cx.app;
        app.clip_follow(entry.id);
        if let Some(Err(why)) = &app.anim.bench.info {
            return Front::Unread(why.clone());
        }
        let identity = crate::app::graph::Address::tag(&::tags::repo::TagKey::new(entry.group, &entry.name)).to_string();
        let mut frame = None;
        if let Some(info) = app.clip_info()
            && let Some(record) = cx.studio.tags.open_preview::<Restart>(app, RESTART, &identity)
            && cx.studio.tags.restart_selection_allowed()
        {
            let mut matching = info.animations.iter().filter(|clip| clip.name == record.clip);
            if let Some(clip) = matching.next().filter(|_| matching.next().is_none()) {
                app.clip_restore(Shown::Retail(clip.index));
                frame = Some(record.frame);
                if let Some(model) = record.model {
                    let mut matching = info.users.iter().enumerate().filter(|(_, row)| row.name == model);
                    if let Some((at, _)) = matching.next().filter(|_| matching.next().is_none()) {
                        app.anim.bench.model = at;
                    } else {
                        app.info(format!("Restart: {identity} dropped the missing or ambiguous clip model {model}."));
                    }
                }
            } else {
                app.info(format!("Restart: {identity} dropped the missing or ambiguous clip {}.", record.clip));
            }
        }
        let shown = app.clip_showing().or_else(|| {
            // The clip shown went away: the first there is.
            let own = app.clip_info().is_some_and(|i| !i.animations.is_empty());
            let new = app.anim_docs(entry.id).first().copied().filter(|_| !own);
            app.clip_pick(new.map_or(Shown::Retail(0), Shown::Draft));
            app.clip_showing()
        });
        app.clip_hold(shown.as_ref());
        let Some(s) = shown else { return Front::Nothing };
        if let Some(graph) = app.clip_graph_read() {
            self.graph.follow(&graph, s.retail());
        }
        if let Some(frame) = frame {
            app.anim.bench.head.scrub(frame, s.frames);
        }
        if s.retail().is_some() {
            cx.studio.tags.keep_preview(RESTART, &Restart {
                clip: s.summary.name.clone(),
                model: s.model.clone(),
                frame: app.anim.bench.head.frame,
            });
        }
        if !ui.is_mouse_down(MouseButton::Left) && !ui.is_any_item_active() && !self.view.goes() {
            app.clip_let_go();
        }
        advance(app, ui.io().delta_time(), s.frames);
        let now = (app.anim.bench.lead, app.anim.bench.hands.tool);
        if self.was != now {
            self.was = now;
            app.anim.bench.said = None;
        }
        self.wrong = app.clip_found(&s).map_or(0, |f| f.list.len());
        Front::Here(s)
    }

    /// The page's keys (`app::shortcuts`, "Clip"), in the part that has the
    /// keyboard.
    fn keys(&mut self, cx: &mut Cx<'_, '_>, s: &Showing, at: At) {
        let ui = cx.ui;
        let io = ui.io();
        // What a key began has them all until it is over.
        if !cx.focused || !free(ui) || ui.is_any_item_active() || io.key_alt() || self.view.goes() {
            return;
        }
        let shift = io.key_shift();
        let app = &mut *cx.app;
        if io.key_super() || io.key_ctrl() {
            if pressed(ui, Key::C) {
                act(app, &Act::Copy {});
            } else if pressed(ui, Key::V) {
                act(app, &Act::Paste { across: shift });
            } else if pressed(ui, Key::D) && at != At::Tracks {
                duplicate(app);
            } else if pressed(ui, Key::DownArrow) {
                cx.show_pane(BONES);
            } else if pressed(ui, Key::UpArrow) {
                cx.show_pane(CLIPS);
            }
            return;
        }
        if shift {
            if pressed(ui, Key::Z) {
                app.step_object_light(false);
            }
            if pressed(ui, Key::T)
                && let Some(swing) = self.view.swing()
            {
                app.object_clock.step(swing, false);
            }
            if pressed(ui, Key::K) {
                self.tracks.ask(app.anim.bench.frame());
                cx.show_pane(TIMELINE);
            }
            return;
        }
        if self.view.begins(ui, app, s) {
            return;
        }
        if pressed(ui, Key::Z) {
            cx.actions.push(app.other_light());
        }
        if pressed(ui, Key::T) && self.view.swing().is_some() {
            let runs = app.object_clock.runs();
            app.object_clock.run(!runs);
        }
        let hands = &mut app.anim.bench.hands;
        if pressed(ui, Key::Q) {
            hands.tool = Does::Pick;
        }
        for (key, on) in [(Key::H, &mut hands.bones), (Key::C, &mut hands.hold), (Key::A, &mut hands.key_as_i_go)] {
            if pressed(ui, key) {
                *on = !*on;
            }
        }
        for (key, angle) in [Key::Key1, Key::Key2, Key::Key3, Key::Key4].into_iter().zip(Angle::ALL) {
            if pressed(ui, key) {
                app.anim.bench.view.turn_to(angle);
            }
        }
        if pressed(ui, Key::Key0) {
            app.anim.bench.view.reset();
        }
        if pressed(ui, Key::M) {
            act(app, &Act::Mirror {});
        }
        for (key, on) in [(Key::J, false), (Key::L, true)] {
            if ui.is_key_pressed(key) {
                let (now, all) = (app.anim.bench.frame(), stops(app, s));
                let to = if on { all.range(now + 1..).next() } else { all.range(..now).next_back() };
                if let Some(to) = to.copied() {
                    go(app, s, to);
                }
            }
        }
        if at == At::Tracks {
            return;
        }
        if pressed(ui, Key::Space) {
            app.anim.bench.head.toggle(s.frames);
        }
        if pressed(ui, Key::Home) {
            go(app, s, 0);
        }
        if pressed(ui, Key::End) {
            go(app, s, s.frames.saturating_sub(1));
        }
        for (key, by) in [(Key::Comma, -1), (Key::Period, 1)] {
            if ui.is_key_pressed(key) {
                app.anim.bench.head.step(by, s.frames);
            }
        }
        for (key, end) in [(Key::I, 0), (Key::O, 1)] {
            if pressed(ui, key) {
                repeat(app, s, end);
            }
        }
        if pressed(ui, Key::K) {
            act(app, &Act::Key {});
        }
        if pressed(ui, Key::F) {
            self.view.fit(app);
        }
        if pressed(ui, Key::Delete) || pressed(ui, Key::Backspace) {
            self.tracks.delete(app);
        }
        if pressed(ui, Key::Escape) {
            let bench = &mut app.anim.bench;
            // The keys first, then the bones.
            if bench.keys.is_empty() { bench.pick_bone(None) } else { bench.keys.clear() }
        }
        if at == At::Picture {
            picture::View::walk(ui, app, s);
        }
    }

    fn hand_tools(&mut self, cx: &mut Cx<'_, '_>, s: &Showing) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let off = s.why.as_deref();
        if Tool::new("clip-key-here", Icon::Key, "Key it here", "Keys the bones picked as they stand at this frame, or the whole body with none picked").key(Bound::Panel("Key what is picked here, or the whole body")).off(off).show(ui) {
            act(app, &Act::Key {});
        }
        bar::next(ui);
        let hands = &mut app.anim.bench.hands;
        let does = "A bone you turn, move or size gets a key at this frame. Off, it changes for the whole clip";
        let tip = Tip::new("Key as I go", does).key(Bound::Panel("Key as I go, or not"));
        bar::centred(ui, size::CHECK, || check_box(ui, "clip-as-i-go", &tip, &mut hands.key_as_i_go, false, off));
        bar::gap(ui);
        for (n, (id, icon, name, does, key, on)) in [
            ("clip-both", Icon::Mirror, "Both sides", "The other side does the same. Option does the other while it is down", Bound::None, &mut hands.mirror),
            ("clip-hold", Icon::Link, "Hold", "A hand or a foot is dragged where it should be, and the limb follows", Bound::Panel("Move a hand or a foot with its limb, or alone"), &mut hands.hold),
            ("clip-turns", Icon::Snap, "Snap", "Turns by 5 degrees at a time. Command does the other while it is down", Bound::None, &mut hands.snap),
        ].into_iter().enumerate() {
            if n > 0 {
                bar::next(ui);
            }
            if Tool::new(id, icon, name, does).key(key).switch(*on).show(ui) {
                *on = !*on;
            }
        }
        bar::gap(ui);
        Self::wearer(cx);
    }

    /// Who wears the clip and what he holds, on the bar.
    fn wearer(cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let names: Vec<String> = app.clip_info().map(|i| i.users.iter().map(|u| short(&u.name).to_owned()).collect()).unwrap_or_default();
        let shown: Vec<&str> = names.iter().map(String::as_str).collect();
        let on = app.anim.bench.model;
        let tip = Tip::new("On", "Who the clip is seen and checked on");
        let none = shown.is_empty().then_some("Nobody in this level plays these clips");
        bar::word(ui, "On");
        let field = Combo::new("clip-on", tip, shown.get(on).copied().unwrap_or("Nobody"), size::COMBO_MIN).bar().off(none);
        if let Some(n) = field.choose(ui, &shown, on) {
            app.clip_wearer(n);
        }
        bar::next(ui);
        bar::word(ui, "Holding");
        Self::holding(ui, app, size::COMBO_MIN, true);
    }

    /// What an overlay goes over.
    fn over(&mut self, cx: &mut Cx<'_, '_>, s: &Showing, rows: &Settings) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let mut to_clips = false;
        if s.overlay() {
            let info = app.clip_info();
            let under = s.base.and_then(|i| Some(info.as_ref()?.animations.get(i)?.name.as_str()));
            let tip = Tip::new("Over", "The clip this one is added to");
            rows.show(ui, "Over", |width| {
                Combo::new("clip-over", tip, under.unwrap_or("Nothing"), width).list(ui, || {
                    if MenuRow::new("clip-over-none", "Nothing").does("Shows what the clip adds by itself").radio(s.base.is_none()).show(ui) {
                        app.anim.bench.base = None;
                    }
                    to_clips = MenuRow::new("clip-over-pick", "Another\u{2026}").does("Open Clips. The plus chooses the clip below").show(ui);
                });
            });
        }
        if to_clips {
            cx.show_pane(CLIPS);
        }
    }

    fn holding(ui: &Ui, app: &mut App, width: f32, on_bar: bool) {
        let current = app.anim.bench.weapon;
        let off = app.clip_hand_marker().err();
        let tags = app.shown_tags();
        let mut weapons: Vec<_> = tags.tags().iter().filter(|t| t.group.0 == *b"weap")
            .map(|t| (t.id, t.name.as_str())).collect();
        weapons.sort_unstable_by_key(|(_, name)| *name);
        let options: Vec<_> = std::iter::once("None").chain(weapons.iter().map(|(_, name)| *name)).collect();
        let on = current.and_then(|id| weapons.iter().position(|(tag, _)| *tag == id)).map_or(0, |n| n + 1);
        let tip = Tip::new("Holding", "Choose a weapon to show in the character's right hand");
        let field = Combo::new("clip-holding", tip, short(options[on]), width).off(off.as_deref());
        let field = if on_bar { field.bar() } else { field };
        if let Some(n) = field.choose(ui, &options, on) {
            let weapon = n.checked_sub(1).map(|i| weapons[i].0);
            let done = app.clip_hold_weapon(weapon);
            tell(app, done);
        }
    }

    fn settings(&mut self, cx: &mut Cx<'_, '_>, s: &Showing) {
        let ui = cx.ui;
        let swing = self.view.swing();
        let mut labels = Vec::new();
        labels.extend(s.overlay().then_some("Over"));
        labels.push("Brightness");
        labels.extend(swing.map(|_| "Time"));
        let rows = Settings::new(ui, &labels);
        self.over(cx, s, &rows);
        rows.show(ui, "Brightness", |width| lit_by::brightness(cx, "clip-brightness", width));
        if let Some(swing) = swing {
            rows.show(ui, "Time", |width| lit_by::time_field(cx, "clip-time", width, swing));
        }
    }

    fn show_menu(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let tip = Tip::new("Show", "What stands over him, and where he is seen from");
        Combo::new("clip-show", tip, "Show", SHOW_W).bar().list(ui, || {
            let app = &mut *cx.app;
            let shown = &mut app.anim.bench.hands.bones;
            if MenuRow::new("clip-show-bones", "Bones").does("His bones, over him").key(Bound::Panel("Show his bones, or not")).check(*shown).show(ui) {
                *shown = !*shown;
            }
            menu::rule(ui);
            for (angle, key) in Angle::ALL.into_iter().zip(["1", "2", "3", "4"]) {
                if MenuRow::new(angle.name(), angle.label()).does("Looks at him from there").key(Bound::Own(key)).show(ui) {
                    app.anim.bench.view.turn_to(angle);
                }
            }
            if menus::fit(ui) {
                self.view.fit(app);
            }
        });
    }

    fn view_tools(&mut self, cx: &mut Cx<'_, '_>, s: &Showing) {
        let ui = cx.ui;
        lit_by::lit_from(cx, "clip-lit-from", size::COMBO_MIN, Bound::Panel("The next light"), true);
        bar::gap(ui);
        Settings::popup(ui, "clip-settings", || self.settings(cx, s));
        bar::next(ui);
        if self.view.swing().is_some() {
            lit_by::run_tool(cx, "clip-runs", Bound::Panel("What moves in his materials runs, or stops"));
            bar::next(ui);
        }
        let key = Bound::Panel("The light on, or his plain colours. After G or R: along Z");
        if Tool::new("clip-light", Icon::Light, "Light", "Shows the light or his plain colours").switch(cx.app.lit()).key(key).show(ui) {
            cx.actions.push(cx.app.other_light());
        }
        bar::gap(ui);
        self.shared_tools(cx, Some(s.tag));
    }

    /// The end of the bar, the same over the picture and over the graph.
    fn shared_tools(&mut self, cx: &mut Cx<'_, '_>, id: Option<map::TagId>) {
        self.show_menu(cx);
        bar::next(cx.ui);
        if let Some(link) = tag::front(cx.app).map(|(link, _)| link.clone()) {
            tag::bar::whole(cx, &link, id);
        }
    }

    /// The picture or the graph, at the start of the bar over both.
    fn display(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(n) = tabs::switch(cx.ui, "clip-display", &graph::MODES, self.graph.mode()) else { return };
        cx.app.anim.bench.page = ClipPage::ALL[n];
        self.graph.show(n);
        cx.show_pane(if n == 0 { BONES } else { CLIPS });
    }

    /// What a drag does with the tool in hand.
    fn hint(&self, app: &App, s: &Showing) -> String {
        let hands = app.anim.bench.hands;
        let bones = &app.anim.bench.bones;
        if self.view.goes() {
            return run::HOW.to_owned();
        }
        if let Some(why) = &s.why {
            return why.clone();
        }
        if nothing_keyed(app, s) {
            return "K keys the whole body at this frame.".to_owned();
        }
        let Some(lead) = app.anim.bench.lead.filter(|_| !bones.is_empty()) else {
            return "Click a bone to pick it. Drag to turn him, scroll to go nearer.".to_owned();
        };
        let goes = if hands.key_as_i_go { "It keys as you go." } else { "It changes for the whole clip." };
        match hands.tool {
            Does::Pick => "Click another bone, or walk them with the arrows. Drag to turn him.".to_owned(),
            Does::Turn => format!("Drag a ring to turn {}, or press R and point. {goes}", bone_name(app, s, lead)),
            Does::Move if hands.hold => format!("Drag a hand or a foot where it should be: the limb follows. {goes}"),
            Does::Move => format!("Drag an arrow to move {}, or press G and point. {goes}", bone_name(app, s, lead)),
            Does::Size => format!("Drag the cube to size {}, or press S and point. {goes}", bone_name(app, s, lead)),
        }
    }

    /// The graph plays nothing yet.
    fn nothing(&mut self, cx: &mut Cx<'_, '_>) {
        let act_words = Some(("New clip", "A clip of 60 frames with nothing in it. Clips has ones of other bodies to start from"));
        if feedback::empty(cx.ui, "clip-none", Icon::Film, "Nothing plays yet", "Make a clip, or take one from another body in the Clips pane", act_words, cx.room) {
            act(cx.app, &clips::new());
        }
    }
}

impl Screen for Clip {
    fn id(&self) -> &'static str {
        "clip"
    }

    fn shows(&self, app: &App, _page: Page) -> bool {
        app.clip_in_front()
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let Some(entry) = tag::entry(app) else { return Vec::new() };
        if self.graph.showing() {
            let mut panes = vec![
                Pane::new(CLIPS, "Clips", Icon::Film, Place::Left),
                Pane::new(BONES, "Bones", Icon::Bone, Place::Left),
                Pane::new(PREVIEW, "Preview", Icon::Show, Place::Right),
                Pane::new(PROPERTIES, "Properties", Icon::Settings, Place::Below).size(graph::PROPERTIES_HEIGHT),
                Pane::new(ALSO_PLAYS, "Also plays", Icon::Film, Place::Foot).size(graph::LIST_HEIGHT),
            ];
            // Beside Properties, under the preview.
            panes.extend(tag::side::panes(entry.group, false).into_iter().filter(|pane| pane.place == Place::Below));
            return panes;
        }
        let empty = self.front.as_ref().is_some_and(|(_, front)| match front.as_ref() {
            Front::Here(s) => s.tag == entry.id && nothing_keyed(app, s),
            _ => false,
        });
        let height = if empty { start::TIMELINE } else { tracks::HIGH };
        let mut panes = vec![
            Pane::new(CLIPS, "Clips", Icon::Film, Place::Left).size(size::LEFT.0),
            Pane::new(BONES, "Bones", Icon::Bone, Place::Left).size(size::LEFT.0),
            Pane::new(TIMELINE, "Timeline", Icon::Clock, Place::Foot).size(height),
            Pane::new(CHECK, "Check", Icon::Warning, Place::Foot).size(height),
        ];
        if !app.frame.aside_folded {
            panes.push(Pane::new(PROPERTIES, "Properties", Icon::Settings, Place::Right).size(size::RIGHT.0));
            panes.extend(tag::side::panes(entry.group, false));
        }
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left if self.graph.showing() => Some(CLIPS),
            Place::Right if self.graph.showing() => Some(PREVIEW),
            Place::Below if self.graph.showing() => Some(PROPERTIES),
            Place::Foot if self.graph.showing() => Some(ALSO_PLAYS),
            Place::Left => Some(BONES),
            Place::Right => Some(PROPERTIES),
            Place::Foot => Some(TIMELINE),
            _ => None,
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        match id {
            CHECK => (self.wrong > 0).then(|| self.wrong.to_string()),
            ALSO_PLAYS => app.clip_graph_read().map(|graph| self.graph.overlay_count(&graph).to_string()),
            _ => self.beside.note(id),
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let front = self.ready(cx);
        if id == ALSO_PLAYS {
            if let Some(graph) = cx.app.clip_graph_read() {
                self.graph.overlays(cx, &graph);
            }
            return;
        }
        if id == PREVIEW {
            if let Some(why) = self.graph.unavailable {
                feedback::empty(cx.ui, "clip-route-unavailable", Icon::Film, why, "", None, cx.room);
            } else if let Front::Here(s) = front.as_ref() {
                let (ui, room) = (cx.ui, cx.room);
                let mut pane = Dock::new(ui, Area::here(ui, room));
                pane.top(size::FIELD, |_| {
                    Settings::new(ui, &["Holding"]).show(ui, "Holding", |width| Self::holding(ui, cx.app, width, false));
                });
                pane.fill(|picture| {
                    cx.room = picture.size();
                    self.view.preview(cx, s);
                });
                cx.room = room;
            }
            return;
        }
        if id == PROPERTIES && self.graph.showing()
            && let Some(graph) = cx.app.clip_graph_read()
            && self.graph.properties(cx, &graph)
        {
            return;
        }
        let own = [CLIPS, BONES, TIMELINE, CHECK, PROPERTIES].contains(&id);
        if !own {
            if let Some(entry) = self.tag.clone() {
                self.beside.draw(id, cx, &entry);
            }
            return;
        }
        // The clips of a graph with none are where the first one is made.
        let s = match front.as_ref() {
            Front::Here(s) => Some(s),
            Front::Nothing if id == CLIPS => None,
            _ => return,
        };
        let _tight = cx.ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        let Some(s) = s else { return self.clips.draw(cx, None) };
        self.keys(cx, s, if id == TIMELINE { At::Tracks } else { At::Beside });
        match id {
            CLIPS => self.clips.draw(cx, Some(s)),
            BONES => self.bones.draw(cx, s, &self.view),
            TIMELINE => self.tracks.draw(cx, s, &self.view),
            CHECK => check::draw(cx, s),
            _ => self.side.draw(cx, s),
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: !self.graph.showing() }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let front = self.ready(cx);
        let graph = cx.app.clip_graph_read();
        if self.graph.showing() && let Some(graph) = &graph {
            let id = self.tag.as_ref().map(|t| t.id);
            let right = SHOW_W + bar::next_width() + size::TOOL;
            bar::tools(cx.ui, "clip-graph-tools", cx.room[0], right, |end, _| match end {
                bar::End::Left => {
                    self.display(cx);
                    bar::gap(cx.ui);
                    self.graph.tools(cx.ui, graph);
                }
                bar::End::Right => self.shared_tools(cx, id),
            });
            return;
        }
        let Front::Here(s) = front.as_ref() else {
            if let Some((link, id)) = tag::front(cx.app).map(|(link, _)| (link.clone(), self.tag.as_ref().map(|t| t.id))) {
                tag::bar::whole(cx, &link, id);
            }
            return;
        };
        let tools = 3.0 + f32::from(u8::from(self.view.swing().is_some()));
        let right = SHOW_W + size::COMBO_MIN + 2.0 * bar::gap_width() + tools * size::TOOL + (tools - 1.0) * bar::next_width();
        bar::tools(cx.ui, "clip-more", cx.room[0], right, |end, _| match end {
            bar::End::Left => {
                if graph.is_some() {
                    self.display(cx);
                    bar::gap(cx.ui);
                }
                self.hand_tools(cx, s);
            }
            bar::End::Right => self.view_tools(cx, s),
        });
    }

    fn strip(&mut self, cx: &mut Cx<'_, '_>) {
        let front = self.ready(cx);
        let Front::Here(s) = front.as_ref() else { return };
        let ui = cx.ui;
        let app = &mut *cx.app;
        let off = s.why.as_deref();
        for (tool, id, icon, name, does, key) in [
            (Does::Pick, "clip-pick", Icon::Select, "Pick", "Picks bones and turns the picture, and changes nothing", "Pick bones and change nothing"),
            (Does::Turn, "clip-turn", Icon::Rotate, "Turn", "Rings round the bone turn it. The key starts it at the pointer", "Turn the bone picked with the pointer: X, Y or Z, degrees, Return keeps"),
            (Does::Move, "clip-move", Icon::Move, "Move", "Arrows move the bone, or a whole limb by its hand or foot. The key starts it at the pointer", "Move the bone picked with the pointer: X, Y or Z, a number, Return keeps"),
            (Does::Size, "clip-size", Icon::Scale, "Size", "A cube on the bone makes it bigger or smaller. The key starts it at the pointer", "Size the bone picked with the pointer: a factor, Return keeps"),
        ] {
            let off = off.filter(|_| tool != Does::Pick);
            if Tool::new(id, icon, name, does).key(Bound::Panel(key)).on(app.anim.bench.hands.tool == tool).off(off).show(ui) {
                app.anim.bench.hands.tool = tool;
            }
        }
        bar::strip_gap(ui);
        let shown = &mut app.anim.bench.hands.bones;
        if Tool::new("clip-bones", Icon::Bone, "Bones", "Shows his bones over him").key(Bound::Panel("Show his bones, or not")).switch(*shown).show(ui) {
            *shown = !*shown;
        }
        if Tool::new("clip-mirror", Icon::Mirror, "Mirror it", "Gives the other side what the bones picked have here, or swaps the sides of the whole clip with none picked").key(Bound::Panel("Mirror what is picked, or the whole clip")).off(no_mirror(app, s)).show(ui) {
            act(app, &Act::Mirror {});
        }
        bar::strip_gap(ui);
        Tool::new("clip-act", Icon::Record, "Act it out", "Take a character in the game and record what you do").off(Some(start::NOT_RECORDED)).show(ui);
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        let front = self.ready(cx);
        if self.graph.showing() && let Some(graph) = cx.app.clip_graph_read() {
            if cx.focused && free(cx.ui) && pressed(cx.ui, Key::Space)
                && let Front::Here(s) = front.as_ref()
            {
                cx.app.anim.bench.head.toggle(s.frames);
            }
            self.graph.draw(cx, &graph);
            return;
        }
        match front.as_ref() {
            Front::Missing => tag::missing(cx),
            Front::Unread(why) => {
                feedback::empty(cx.ui, "clip-unread", Icon::Warning, "Its clips could not be read", why, None, cx.room);
            }
            Front::Nothing => self.nothing(cx),
            Front::Here(s) => {
                self.keys(cx, s, At::Picture);
                if start::shows(cx.app, s) {
                    let ui = cx.ui;
                    let room = cx.room;
                    let preview = start::split(room);
                    let area = Area::here(ui, room);
                    let mut page = Dock::new(ui, area);
                    if preview > 0.0 {
                        page.left(Len::Is(preview), |left| {
                            cx.room = left.size();
                            self.view.draw(cx, s);
                        });
                    } else {
                        area.draw(ui, |_| self.view.draw(cx, s));
                    }
                    page.fill(|choices| {
                        cx.room = choices.size();
                        start::draw(cx, s, &mut self.clips);
                    });
                    cx.room = room;
                } else {
                    self.view.draw(cx, s);
                }
            }
        }
    }

    fn status(&self, app: &App) -> Status {
        if self.graph.showing() && let Some(graph) = app.clip_graph_read() {
            let (clips, ways) = self.graph.counts(&graph);
            let words = format!("{}, {}", frame::plural(clips, "clip", "clips"), frame::plural(ways, "way", "ways"));
            let mut cells = vec![Cell { id: "clip-graph-counts", words, does: "Clips and transitions used by the selected graph set", acts: false }];
            if let Some(tag) = app.clip_graph() {
                cells.extend(tag::cells(app, tag));
            }
            let hint = match &app.anim.bench.said {
                Some(Ok(words) | Err(words)) => words.clone(),
                None if self.graph.mode() == 1 => "Drag from one clip to another to say how it gets there. Space plays the selected clip.".into(),
                None => "Choose a way to preview its clip. Space plays the selected clip.".into(),
            };
            return Status { hint, cells };
        }
        let Some(Front::Here(s)) = self.front.as_ref().map(|(_, front)| front.as_ref()) else { return Status::default() };
        let mut cells = Vec::new();
        let words = format!("frame {} of {}", app.anim.bench.frame(), s.frames.saturating_sub(1));
        cells.push(Cell { id: "clip-frame", words, does: "Where the playhead is. Press to go to the start", acts: true });
        if nothing_keyed(app, s) {
            cells.push(Cell { id: "clip-empty", words: "Nothing keyed".to_owned(), does: "No bone has a key yet: he stands at rest", acts: false });
        }
        let state = s.doc.and_then(|d| app.anim_doc_status(d).ok());
        if state.is_some_and(|d| d.edited || (!d.source_clip && d.saved.is_none())) {
            let does = "The clip's keys are only here until they are saved into the package";
            cells.push(Cell { id: "clip-unsaved", words: "Not saved".to_owned(), does, acts: false });
        }
        cells.extend(tag::cells(app, s.tag));
        let hint = match &app.anim.bench.said {
            Some(Ok(words) | Err(words)) => words.clone(),
            None => self.hint(app, s),
        };
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "clip-frame" => {
                crate::ui::kit::touch::acted("to_the_start");
                cx.app.anim.bench.head.scrub(0.0, 1);
            }
            "live" => tag::show(cx.app, "live"),
            "problems" => cx.app.frame.drawer = Some(frame::Drawer::Problems),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
