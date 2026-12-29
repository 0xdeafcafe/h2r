//! A character's bones, posed (docs/apps/studio/design/rig.md): the picture
//! with his skeleton over it ([`picture`]), the skeleton as a tree at its
//! left ([`bones`]), what is picked at its right ([`side`]) and the poses to
//! put him in ([`poses`]). Its second bench changes the bones themselves
//! ([`bench`]), and its third gives him a clip made on another skeleton
//! ([`matching`]).
//!
//! What it shows is the app's (`app::pose`), which `pose.*` works on too.
//! Every edit is one step of Undo, a drag of any length too.

mod act_out;
mod bench;
mod bones;
mod export;
mod matching;
pub(super) mod picture;
mod poses;
mod side;

pub(in crate::ui::screens) use side::Bands;

use std::collections::BTreeSet;
use std::rc::Rc;

use anim_edit::Gesture;
use dear_imgui_rs::{Key, MouseButton, StyleVar, Ui};
use tags::anim_keys::Kind;

use super::model::free;
use super::tag;
use crate::app::pose::{Angle, Character, RigBench, RigPane, Space, Step, Tool as Does};
use crate::app::pose_stage::Quality;
use crate::app::shell::{Dest, LinkPage, Page};
use crate::app::shortcuts::Command;
use crate::app::{Action, App, frame, pose_ik, stage_light};
use crate::theme;
use crate::ui::interact;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::Combo;
use crate::ui::kit::form::Settings;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, feedback, run, tabs};
use crate::ui::pose::{self, Who, short_name};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

/// How tall the poses start.
const POSES_H: f32 = size::SCREEN_STRIP[0];
const SHOW_W: f32 = size::VALUE_ROW_NUMBER;

/// The benches of the screen, as [`RigBench::ALL`] has them.
const BENCHES: [(&str, &str); 3] = [
    ("Pose", "Puts him in a pose, to keep or to save as a clip"),
    ("Bones", "Adds bones, and changes where they rest and what they hang from"),
    ("Match", "Gives him a clip that was made on another skeleton"),
];
/// How much of the room a bone that is gone to has round it, in model units.
const NEAR: f32 = 0.12;

/// What the parts of the screen have in hand together.
struct Hand {
    snap: bool,
    /// The other side does the same.
    mirror: bool,
    /// A hand or a foot is moved by itself, and its limb follows.
    hold: bool,
    /// The edit under way and its step: what does it, by name.
    drag: Option<(String, Gesture)>,
    /// The tree goes to the bone that was picked somewhere else.
    go: bool,
}

impl Default for Hand {
    fn default() -> Self {
        Self { snap: false, mirror: false, hold: true, drag: None, go: false }
    }
}

impl Hand {
    /// The step of the edit `by` makes: one for as long as it goes on.
    fn step(&mut self, app: &mut App, by: &str) -> Result<Gesture, String> {
        if let Some((what, step)) = &self.drag
            && what == by
        {
            return Ok(*step);
        }
        let step = app.pose_drag().map_err(|e| e.to_string())?;
        self.drag = Some((by.to_owned(), step));
        Ok(step)
    }

    /// Whether the edit `by` is under way.
    fn goes_on(&self, by: &str) -> bool {
        self.drag.as_ref().is_some_and(|(what, _)| what == by)
    }

    /// Option does the other of what the switch says.
    fn mirrors(&self, ui: &Ui) -> bool {
        self.mirror != ui.io().key_alt()
    }

    /// `node`'s own turn or place to `value`, by the field or handle `by`.
    fn put(&mut self, ui: &Ui, app: &mut App, by: &str, node: usize, kind: Kind, value: [f32; 4]) {
        let both = self.mirrors(ui);
        let done = self.step(app, by).and_then(|step| {
            app.pose_put(node, kind, value, step).and_then(|()| if both { app.pose_across(&[node], step) } else { Ok(()) }).map_err(|e| e.to_string())
        });
        tell(app, done);
    }

    /// The hand or foot `end` to `to`, its limb following.
    fn reach(&mut self, ui: &Ui, app: &mut App, by: &str, end: usize, to: [f32; 3]) {
        let both = self.mirrors(ui);
        let done = self.step(app, by).and_then(|step| {
            app.pose_ik(end, to, None, Some(step)).map_err(|e| e.to_string())?;
            // One that stays where it is stays where it was put.
            let at = app.pose_world().ok().and_then(|w| Some(w.get(end)?.1));
            if let (Some(pin), Some(at)) = (app.pose.pins.iter_mut().find(|p| p.end == end), at) {
                pin.at = at;
            }
            match app.pose_limb(end).filter(|_| both) {
                Some(l) => app.pose_across(&[l.upper, l.lower], step).map_err(|e| e.to_string()),
                None => Ok(()),
            }
        });
        tell(app, done);
    }
}

/// Why an edit was not done, until another is.
fn tell(app: &mut App, done: Result<(), String>) {
    app.pose.said = done.err().map(Err);
}

/// The bones that are not at rest.
fn posed(app: &App, c: &Character) -> BTreeSet<usize> {
    app.anim_doc(c.doc).map(|d| d.channels().map(|(node, ..)| node).collect()).unwrap_or_default()
}

/// Whether the hand or foot `end` stays where it is.
fn stays(app: &App, end: usize) -> bool {
    app.pose.pins.iter().any(|p| p.end == end)
}

/// `end`, a limb's, is a hand and not a foot.
fn is_hand(app: &App, end: usize) -> bool {
    app.pose_bone_name(end).to_ascii_lowercase().contains("hand")
}

/// Why nothing can be done to the bone picked: none is.
fn unpicked(app: &App) -> Option<&'static str> {
    app.pose.selected.is_none().then_some("Pick a bone first")
}

/// The limb `node` ends, to keep it where it is; why not.
fn may_stay(app: &App) -> Result<usize, &'static str> {
    let node = app.pose.selected.ok_or("Pick a hand or a foot first")?;
    app.pose_limb(node).map(|l| l.end).ok_or("Only a hand or a foot can stay where it is")
}

fn stay(app: &mut App) {
    let done = match may_stay(app) {
        Ok(end) => app.pose_pin(end, !stays(app, end)).map(|_| ()).map_err(|e| e.to_string()),
        Err(why) => Err(why.to_owned()),
    };
    tell(app, done);
}

/// The bone picked, or everything when none is, on the other side.
fn mirror(app: &mut App, whole: bool) {
    let node = app.pose.selected.filter(|_| !whole);
    let done = app.pose_mirror(node).map(|_| ()).map_err(|e| e.to_string());
    tell(app, done);
}

/// The bone picked, or everything, back to rest.
fn rest(app: &mut App, whole: bool) {
    let node = app.pose.selected.filter(|_| !whole);
    if whole || node.is_some() {
        let done = app.pose_reset(node).map(|_| ()).map_err(|e| e.to_string());
        tell(app, done);
    }
}

/// The lamps he stands in.
fn rig_light(cx: &mut Cx<'_, '_>, width: f32) {
    let ui = cx.ui;
    let light = &mut cx.app.pose.light;
    let names: Vec<&str> = stage_light::PRESETS.iter().map(|p| p.label).collect();
    let shown = light.name();
    let tip = Tip::new("Lit by", "The light he stands in. Its pane changes each lamp").key(Bound::Own("L"));
    let field = Combo::new("rig-lit-by", tip, &shown, width).bar();
    if let Some(n) = field.choose(ui, &names, light.preset_shown().unwrap_or(names.len())) {
        light.pick(n);
    }
}

fn light_rows(cx: &mut Cx<'_, '_>) {
    cx.studio.pose.light_properties(cx.ui, cx.app, cx.gpu);
}

fn background_rows(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let rows = Settings::new(ui, &["Kind", "Backdrop"]);
    rows.show(ui, "Kind", |width| pose::PoseUi::backdrop_row(ui, cx.app, width));
    rows.show(ui, "Backdrop", |width| pose::PoseUi::backdrop_colour(ui, cx.app, width));
    if crate::ui::kit::button::Button::new("rig-stage-edit", "Adjust light and background",
        "Opens the individual lamps, light presets and background settings").icon(Icon::Sun).show(ui)
    {
        cx.app.pose.asked = Some(RigPane::Setting);
    }
}

type Picked = (Option<usize>, Does);

#[derive(serde::Deserialize, serde::Serialize)]
struct Restart {
    map: String,
    group: String,
    name: String,
}

const RESTART: &str = "rig character";

#[derive(Default)]
pub(in crate::ui) struct Rig {
    hand: Hand,
    who: Option<(usize, Rc<Who>)>,
    /// What was picked, and the tool, in the last frame.
    was: Picked,
    /// The bench it was on in the last frame.
    bench: RigBench,
    making: bench::Making,
    table: matching::Table,
    view: picture::View,
    bones: bones::Bones,
    side: side::Side,
    poses: poses::Poses,
    /// What is beside the character's own tag: its changes, its links and
    /// its history.
    beside: tag::side::Panes,
}

impl Rig {
    /// Who is in front, asked once a frame before any part draws.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) -> Rc<Who> {
        let ui = cx.ui;
        let frame = ui.frame_count();
        if let Some((at, who)) = &self.who
            && *at == frame
        {
            return who.clone();
        }
        let studio = &mut *cx.studio;
        if let Some(record) = studio.tags.open_preview::<Restart>(cx.app, RESTART, "rig")
            && studio.tags.restart_selection_allowed()
        {
            let object = (cx.app.shown_map_name() == Some(record.map.as_str())).then(|| {
                let mut matching = cx.app.shown_tags().tags().iter().filter(|t| {
                    t.group.0.as_slice() == record.group.as_bytes() && t.name.eq_ignore_ascii_case(&record.name)
                });
                matching.next().filter(|_| matching.next().is_none()).map(|t| t.id)
            }).flatten();
            if let Some(object) = object {
                cx.app.pose_show(&record.map, object);
            } else {
                cx.app.info(format!("Restart: the rig character {} is unavailable in {}.", record.name, record.map));
            }
        }
        let who = Rc::new(studio.pose.who(cx.app, cx.gpu, &mut studio.map_list));
        if let Who::Here(character) = who.as_ref()
            && let Some(entry) = cx.app.shown_tags().tag(character.object).cloned()
        {
            self.beside.sync(cx, &entry);
        }
        let studio = &mut *cx.studio;
        if matches!(who.as_ref(), Who::Here(_)) {
            let _ = cx.app.pose_presets();
        }
        if let Who::Here(character) = who.as_ref()
            && let Some(map) = &character.map
        {
            studio.tags.keep_preview(RESTART, &Restart {
                map: map.clone(),
                group: character.group.clone(),
                name: character.name.clone(),
            });
        }
        self.who = Some((frame, who.clone()));
        if !ui.is_mouse_down(MouseButton::Left) && !ui.is_any_item_active() && !self.view.goes() {
            self.hand.drag = None;
            self.making.settle();
        }
        if self.bench != cx.app.pose.bench {
            self.bench = cx.app.pose.bench;
            cx.app.pose.said = None;
            if self.bench == RigBench::Bones && cx.app.pose.tool == Does::Look {
                cx.app.pose.tool = Does::Move;
            }
        }
        if self.bench == RigBench::Match {
            // Once a frame, whichever part draws first.
            let m = &mut cx.app.pose.matching;
            let frames = m.frames();
            m.play.advance(ui.io().delta_time(), frames);
        }
        let now = (cx.app.pose.selected, cx.app.pose.tool);
        if self.was != now {
            self.hand.go |= self.was.0 != now.0;
            self.was = now;
            cx.app.pose.said = None;
        }
        if let Some(pane) = cx.app.pose.asked.take() {
            cx.show_pane(pane.id());
        }
        who
    }

    /// The keys of its own, in the part that has the keyboard. The ones that
    /// walk the bones are the picture's, and what a key began has them all.
    fn keys(&mut self, cx: &mut Cx<'_, '_>, c: &Character, picture: bool) {
        let ui = cx.ui;
        if !cx.focused || !free(ui) || self.view.goes() {
            return;
        }
        let io = ui.io();
        if io.key_ctrl() || io.key_super() {
            return;
        }
        let (shift, alt) = (io.key_shift(), io.key_alt());
        let bench = cx.app.pose.bench;
        let (posing, making) = (bench == RigBench::Pose, bench == RigBench::Bones);
        if making && !alt {
            self.making_keys(cx, c);
        }
        let app = &mut *cx.app;
        if alt {
            if posing && ui.is_key_pressed(Key::R) {
                rest(app, shift);
            }
            return;
        }
        if bench == RigBench::Match && ui.is_key_pressed(Key::K) && app.pose.matching.open().is_some() {
            let frames = app.pose.matching.frames();
            app.pose.matching.play.toggle(frames);
        }
        if posing || making {
            self.view.begins(ui, app, &self.hand);
        }
        if posing && ui.is_key_pressed(Key::V) {
            app.pose.tool = Does::Look;
        }
        if ui.is_key_pressed(Key::H) {
            app.pose.bones_hidden = !app.pose.bones_hidden;
        }
        if posing && ui.is_key_pressed(Key::P) {
            stay(app);
        }
        if posing && ui.is_key_pressed(Key::M) {
            mirror(app, shift);
        }
        if ui.is_key_pressed(Key::L) {
            app.pose.light.step(shift);
        }
        if ui.is_key_pressed(Key::Period) || (shift && ui.is_key_pressed(Key::F)) {
            self.view.fit(app);
        } else if ui.is_key_pressed(Key::F) {
            self.view.whole(app);
        }
        for (key, angle) in [Key::Key1, Key::Key2, Key::Key3, Key::Key4].into_iter().zip(Angle::ALL) {
            if ui.is_key_pressed(key) {
                app.pose.view.turn_to(angle);
            }
        }
        if ui.is_key_pressed(Key::Key0) {
            app.pose.view.reset();
        }
        if !picture {
            return;
        }
        for (key, step) in [(Key::UpArrow, Step::Parent), (Key::DownArrow, Step::Child), (Key::LeftArrow, Step::Previous), (Key::RightArrow, Step::Next)] {
            if ui.is_key_pressed(key) {
                let _ = app.pose_select_step(step);
            }
        }
        if ui.is_key_pressed(Key::Escape) {
            app.pose.selected = None;
        }
    }

    /// The keys that change the bones he has.
    fn making_keys(&mut self, cx: &mut Cx<'_, '_>, c: &Character) {
        let ui = cx.ui;
        let named = if ui.is_key_pressed(Key::A) {
            self.making.add(cx.app, c)
        } else if crate::ui::kit::rename::pressed(ui) && cx.app.pose.selected.is_some() {
            self.making.ask();
            true
        } else {
            false
        };
        if named {
            cx.show_pane(RigPane::Properties.id());
        }
        if ui.is_key_pressed(Key::Delete) || ui.is_key_pressed(Key::Backspace) {
            self.making.remove(cx.app, c);
        }
    }

    fn show_rows(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        if MenuRow::new("rig-show-bones", "Bones").does("His bones, over him").key(Bound::Own("H")).check(!app.pose.bones_hidden).show(ui) {
            app.pose.bones_hidden = !app.pose.bones_hidden;
        }
        menu::rule(ui);
        for (angle, key) in Angle::ALL.into_iter().zip(["1", "2", "3", "4"]) {
            if MenuRow::new(angle.name(), angle.label()).does("Looks at him from there").key(Bound::Own(key)).show(ui) {
                app.pose.view.turn_to(angle);
            }
        }
        if MenuRow::new("rig-show-fit", "Fit it").does("Moves until the bone picked, or all of him, fills the picture").icon(Icon::Fit).key(Bound::Own(".")).show(ui) {
            self.view.fit(app);
        }
        menu::rule(ui);
        if MenuRow::new("rig-show-setting", "Light and background").does("What lights him, and what he stands against").icon(Icon::Sun).show(ui) {
            app.pose.asked = Some(RigPane::Setting);
        }
    }

    fn hand_tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let pose = &mut cx.app.pose;
        if let Some(n) = tabs::switch(ui, "rig-bench", &BENCHES, pose.bench as usize) {
            pose.bench = RigBench::ALL[n];
        }
        if pose.bench == RigBench::Match {
            return self.table.tools(cx);
        }
        bar::gap(ui);
        let snap = Tool::new("rig-snap", Icon::Snap, "Snap", "Turns by 5 degrees at a time. Command does the other while it is down");
        if snap.switch(self.hand.snap).show(ui) {
            self.hand.snap = !self.hand.snap;
        }
        if pose.bench == RigBench::Bones {
            return;
        }
        bar::next(ui);
        let both = Tool::new("rig-both", Icon::Mirror, "Both sides", "The other side does the same. Option does the other while it is down");
        if both.switch(self.hand.mirror).show(ui) {
            self.hand.mirror = !self.hand.mirror;
        }
        bar::next(ui);
        let hold = Tool::new("rig-hold", Icon::Link, "Hold", "A hand or a foot is dragged where it should be, and the limb follows");
        if hold.switch(self.hand.hold).show(ui) {
            self.hand.hold = !self.hand.hold;
        }
        bar::gap(ui);
        export::button(cx);
        act_out::button(cx);
    }

    fn turn_about(cx: &mut Cx<'_, '_>, width: f32) {
        let names = ["The bone", "The scene"];
        let on = usize::from(cx.app.pose.space == Space::World);
        let tip = Tip::new("Turn about", "Aligns the handles with the bone or the scene");
        let combo = Combo::new("rig-about", tip, names[on], width).bar();
        if let Some(n) = combo.choose(cx.ui, &names, on) {
            cx.app.pose.space = if n == 1 { Space::World } else { Space::Local };
        }
    }

    /// Which of his model's looks he is in.
    fn look(cx: &mut Cx<'_, '_>, width: f32) {
        let looks = cx.app.pose_looks();
        let off = match &looks {
            Err(why) => Some(why.as_str()),
            Ok((looks, _)) => (looks.names.len() < 2).then_some("His model has the one look"),
        };
        let none = Default::default();
        let (all, on) = looks.as_ref().map_or((&none, 0), |(all, on)| (all, *on));
        let names: Vec<&str> = all.names.iter().map(String::as_str).collect();
        let tip = Tip::new("Look", "Which of his model's looks he is drawn in. His tag keeps its own");
        let field = Combo::new("rig-wears", tip, names.get(on).copied().unwrap_or("Its own"), width).bar().off(off);
        if let Some(n) = field.choose(cx.ui, &names, on) {
            let done = cx.app.pose_wear(names[n]);
            tell(cx.app, done);
        }
    }

    fn view_tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if cx.app.pose.bench != RigBench::Match {
            bar::word(ui, "Turn about");
            Self::turn_about(cx, size::COMBO_MIN);
            bar::gap(ui);
        }
        bar::word(ui, "Look");
        Self::look(cx, size::COMBO_MIN);
        bar::gap(ui);
        rig_light(cx, size::COMBO_MIN);
        bar::gap(ui);
        let tip = Tip::new("Show", "What stands over him, where he is seen from, and what he stands against");
        Combo::new("rig-show", tip, "Show", SHOW_W).bar().list(ui, || self.show_rows(cx));
        bar::gap(ui);
        if Tool::new("rig-light", Icon::Light, "Light", "Shows the light or his plain colours").switch(cx.app.lit()).show(ui) {
            cx.actions.push(cx.app.other_light());
        }
    }

    /// The tools at the picture's left while his bones are changed.
    fn making_strip(&mut self, cx: &mut Cx<'_, '_>, c: &Character) {
        let ui = cx.ui;
        for (tool, id, icon, name, does, key) in [
            (Does::Rotate, "rig-turn", Icon::Rotate, "Turn", "Rings round the bone turn it at rest. The key starts it at the pointer", "R"),
            (Does::Move, "rig-move", Icon::Move, "Move", "Arrows move where the bone rests. The key starts it at the pointer", "G"),
        ] {
            if Tool::new(id, icon, name, does).key(Bound::Own(key)).on(cx.app.pose.tool == tool).show(ui) {
                cx.app.pose.tool = tool;
            }
        }
        bar::strip_gap(ui);
        self.making.add_tool(cx, c, "rig-bone-add");
        self.making.remove_tool(cx, c, "rig-bone-remove");
        bar::strip_gap(ui);
        let pose = &mut cx.app.pose;
        if Tool::new("rig-bones", Icon::Bone, "Bones", "Shows his bones over him").key(Bound::Own("H")).switch(!pose.bones_hidden).show(ui) {
            pose.bones_hidden = !pose.bones_hidden;
        }
        if Tool::new("rig-fit", Icon::Fit, "Fit it", "Moves until the bone picked, or all of him, fills the picture").key(Bound::Own(".")).show(ui) {
            crate::ui::kit::touch::acted("fit");
            self.view.fit(cx.app);
        }
    }

    /// The light and the background, in the cards they have.
    fn setting(&mut self, cx: &mut Cx<'_, '_>) {
        let _dense = crate::ui::kit::tokens::density::density(cx.ui, crate::ui::kit::tokens::density::Density::Compact);
        let studio = &mut *cx.studio;
        crate::ui::kit::pane::window::inset(cx.ui, "##rig-setting", cx.room, || pose::setting(cx.ui, cx.app, cx.gpu, &mut studio.pose));
    }

    /// The picture, and at its right the clip's bones and his.
    fn matched(&mut self, cx: &mut Cx<'_, '_>, c: &Character) {
        use crate::ui::kit::layout::{self, Len};
        let (ui, room) = (cx.ui, cx.room);
        let columns = [Len::REST, Len::Is(size::PANE_GAP), Len::Is(self.table.width(room[0]))];
        layout::across(ui, room, &columns, 0.0, |n, cell| {
            cx.room = cell.size();
            match n {
                0 => self.view.draw(cx, c, &mut self.hand, &mut self.making),
                1 => self.table.splitter(ui, room),
                _ => self.table.draw(cx, c),
            }
        });
        cx.room = room;
    }

    /// What a drag does with the tool in hand.
    fn hint(&self, app: &App) -> &'static str {
        if self.view.goes() {
            return run::HOW;
        }
        if app.pose.bench == RigBench::Bones {
            return match (app.pose.selected, app.pose.tool) {
                (None, _) => "Click a bone to change it. He stands at rest while his bones are changed.",
                (Some(_), Does::Rotate) => "Drag a ring to turn the bone at rest, or press R and point. What hangs from it goes with it, and his skin stays.",
                (Some(_), _) => "Drag an arrow to move where the bone rests, or press G and point. What hangs from it goes with it, and his skin stays.",
            };
        }
        match (app.pose.tool, app.pose.selected) {
            (Does::Look, _) => "Drag the point, and the head and neck turn to it.",
            (_, None) => "Click a bone to pick it. Drag to turn him, scroll to go nearer.",
            (Does::Rotate, _) => "Drag a ring to turn the bone, or press R and point. Option turns the other side too.",
            (Does::Move, Some(node)) if self.hand.hold && app.pose_limb(node).is_some() => "Drag the hand or foot, and the limb follows. Pull the diamond to bend it. P pins it.",
            (Does::Move, _) => "Drag an arrow to move the bone, or press G and point. Option moves the other side too.",
        }
    }
}

impl Screen for Rig {
    fn id(&self) -> &'static str {
        "rig"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        matches!(page, Page::Link(LinkPage::Pose))
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let mut panes = vec![
            Pane::new(RigPane::Bones.id(), "Bones", Icon::Bone, Place::Left),
            Pane::new(RigPane::Properties.id(), "Properties", Icon::Settings, Place::Right),
            Pane::new(RigPane::Setting.id(), "Light and background", Icon::Sun, Place::Right),
        ];
        // Beside Properties, under it.
        if let Some((_, who)) = &self.who
            && let Who::Here(character) = who.as_ref()
            && let Some(entry) = app.shown_tags().tag(character.object)
        {
            panes.extend(tag::side::panes(entry.group, false).into_iter().filter(|pane| pane.place == Place::Below));
        }
        // At rest he takes no pose.
        if app.pose.bench == RigBench::Pose {
            panes.push(Pane::new(RigPane::Poses.id(), "Poses", Icon::Players, Place::Foot).size(POSES_H));
        }
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some(RigPane::Bones.id()),
            Place::Right => Some(RigPane::Properties.id()),
            Place::Foot => Some(RigPane::Poses.id()),
            _ => None,
        }
    }

    fn note(&self, _app: &App, id: &str) -> Option<String> {
        self.beside.note(id)
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let who = self.ready(cx);
        let Who::Here(c) = who.as_ref() else { return };
        if !RigPane::ALL.map(RigPane::id).contains(&id) {
            if let Some(entry) = cx.app.shown_tags().tag(c.object).cloned() {
                self.beside.draw(id, cx, &entry);
            }
            return;
        }
        self.keys(cx, c, false);
        let bench = cx.app.pose.bench;
        if id == RigPane::Setting.id() {
            return self.setting(cx);
        }
        let _tight = cx.ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        match id {
            id if id == RigPane::Bones.id() => self.bones.draw(cx, c, &mut self.hand, &self.view, &mut self.making),
            id if id == RigPane::Poses.id() => self.poses.draw(cx),
            _ if bench == RigBench::Bones => self.making.side(cx, c),
            _ if bench == RigBench::Match => self.table.side(cx, c),
            _ => self.side.draw(cx, c, &mut self.hand, &self.view),
        }
    }

    fn bars(&self, app: &App) -> Bars {
        Bars { tools: true, strip: app.pose.bench != RigBench::Match }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        if !matches!(self.ready(cx).as_ref(), Who::Here(_)) {
            return;
        }
        let named = |words: &str| cx.ui.calc_text_size(words)[0].ceil() + 2.0 * crate::ui::kit::tokens::space::icon() + size::COMBO_MIN + bar::gap_width();
        let about = if cx.app.pose.bench == RigBench::Match { 0.0 } else { named("Turn about") };
        let right = about + named("Look") + size::COMBO_MIN + SHOW_W + 2.0 * bar::gap_width() + size::TOOL;
        bar::tools(cx.ui, "rig-more", cx.room[0], right, |end, _| match end {
            bar::End::Left => self.hand_tools(cx),
            bar::End::Right => self.view_tools(cx),
        });
    }

    fn strip(&mut self, cx: &mut Cx<'_, '_>) {
        let who = self.ready(cx);
        let Who::Here(c) = who.as_ref() else { return };
        if cx.app.pose.bench == RigBench::Bones {
            return self.making_strip(cx, c);
        }
        let ui = cx.ui;
        let app = &mut *cx.app;
        let faceless = app.pose_nodes().is_ok_and(|n| pose_ik::head_and_neck(n).is_none()).then_some("It has no head to turn");
        for (tool, id, icon, name, does, key, off) in [
            (Does::Rotate, "rig-turn", Icon::Rotate, "Turn", "Rings round the bone turn it. The key starts it at the pointer", "R", None),
            (Does::Move, "rig-move", Icon::Move, "Move", "Arrows move the bone, or a whole limb by its hand or foot. The key starts it at the pointer", "G", None),
            (Does::Look, "rig-look", Icon::Target, "Look at", "A point the head and neck turn to", "V", faceless),
        ] {
            if Tool::new(id, icon, name, does).key(Bound::Own(key)).on(app.pose.tool == tool).off(off).show(ui) {
                app.pose.tool = tool;
            }
        }
        bar::strip_gap(ui);
        if Tool::new("rig-bones", Icon::Bone, "Bones", "Shows his bones over him").key(Bound::Own("H")).switch(!app.pose.bones_hidden).show(ui) {
            app.pose.bones_hidden = !app.pose.bones_hidden;
        }
        let end = may_stay(app);
        let kept = end.is_ok_and(|end| stays(app, end));
        let does = "The hand or foot picked stays where it is while the rest of him moves";
        if Tool::new("rig-stay", Icon::Pin, "Stay", does).key(Bound::Own("P")).switch(kept).off(end.err()).show(ui) {
            stay(app);
        }
        bar::strip_gap(ui);
        if Tool::new("rig-fit", Icon::Fit, "Fit it", "Moves until the bone picked, or all of him, fills the picture").key(Bound::Own(".")).show(ui) {
            crate::ui::kit::touch::acted("fit");
            self.view.fit(app);
        }
        if Tool::new("rig-mirror", Icon::Mirror, "Mirror it", "Gives the other side the same as the bone picked, or swaps the sides when none is").key(Bound::Own("M")).show(ui) {
            mirror(app, false);
        }
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        let who = self.ready(cx);
        let (ui, room) = (cx.ui, cx.room);
        let studio = &mut *cx.studio;
        pose::dialogs(ui, cx.app, cx.gpu, &mut studio.map_list, &mut studio.pose);
        match who.as_ref() {
            Who::NoSource => {
                let act = Some(("Open Home", "Goes to where a game or a level is opened", Bound::Shell(Command::Home)));
                if feedback::empty_keyed(ui, "rig-no-game", Icon::Disc, "No game is open", "Its characters are what is posed here", act, room) {
                    cx.actions.push(Action::Go(Dest::Key("home".into())));
                }
            }
            Who::Coming => {
                feedback::empty(ui, "rig-comes", Icon::Players, "Loading character", "Reading the model and skeleton from the disc", None, room);
            }
            Who::Nobody => crate::ui::kit::pane::window::inset(ui, "##rig-choose", room, || pose::choose(ui, cx.app, cx.gpu, &mut studio.map_list, &mut studio.pose)),
            Who::Away(c, why) => {
                let words = format!("{} is not here", short_name(&c.name));
                let show = c.map.as_ref().map(|m| (format!("Show {m}"), m));
                let act = show.as_ref().map(|(words, _)| (words.as_str(), "Goes back to the level he is in"));
                if feedback::empty(ui, "rig-away", Icon::Players, &words, why, act, room)
                    && let Some((_, map)) = show
                {
                    cx.app.pose_show(map, c.object);
                }
            }
            Who::Here(c) => {
                self.keys(cx, c, true);
                if cx.app.pose.bench == RigBench::Match {
                    self.matched(cx, c);
                } else if !self.poses.draw_preview(cx, c) {
                    let area = crate::ui::kit::layout::Area::here(cx.ui, cx.room);
                    let (corner, end) = area.corners();
                    self.view.draw(cx, c, &mut self.hand, &mut self.making);
                    self.poses.accept_drop(cx, c, [corner, end]);
                }
            }
        }
    }

    fn status(&self, app: &App) -> Status {
        let Some(Who::Here(c)) = self.who.as_ref().map(|(_, who)| who.as_ref()) else { return Status::default() };
        let said = |usual: String| match &app.pose.said {
            Some(Ok(words) | Err(words)) => words.clone(),
            None => usual,
        };
        if app.pose.bench == RigBench::Match {
            let (hint, cells) = self.table.status();
            return Status { hint: said(hint), cells };
        }
        let mut cells = Vec::new();
        let bones = app.pose_nodes().map_or(0, <[_]>::len);
        let count = frame::plural(bones, "bone", "bones");
        let words = if app.pose.selected.is_some() { format!("1 of {count}") } else { count };
        cells.push(Cell { id: "bones", words, does: "How many bones he has, and how many are picked", acts: false });
        let making = app.pose.bench == RigBench::Bones;
        if !making && let Some(n) = app.saved_pose_count() {
            let words = frame::plural(n, "saved pose", "saved poses");
            cells.push(Cell { id: "saved-poses", words, does: "Poses saved to the shelf", acts: false });
        }
        if let Some(f) = self.making.last().filter(|_| making) {
            let does = "How many bones can be added to him: his clips count them, in words of 32";
            cells.push(Cell { id: "room", words: bench::room(f), does, acts: false });
        }
        if !making && !posed(app, c).is_empty() {
            let does = "A pose is only here and in your list of poses. Press to save it as a clip";
            cells.push(Cell { id: "unsaved", words: "Not in the game until you save it as a clip".to_owned(), does, acts: true });
        }
        if app.pose.shown.quality() == Some(Quality::Preview) {
            let does = "The game's own picture of him is not here. Press to ask for it again";
            cells.push(Cell { id: "quality", words: "Shown plainly".to_owned(), does, acts: true });
        }
        Status { hint: said(self.hint(app).to_owned()), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "unsaved" => {
                self.side.to_clip();
                cx.show_pane(RigPane::Properties.id());
            }
            "quality" => cx.studio.pose.retry(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_holds_and_works_one_side_until_told() {
        let hand = Hand::default();
        assert!(hand.hold && !hand.mirror && !hand.snap);
        assert!(!hand.goes_on("turn"));
    }

    #[test]
    fn each_half_has_its_words() {
        for (n, bench) in RigBench::ALL.into_iter().enumerate() {
            assert_eq!(BENCHES[n].0.to_lowercase(), bench.id());
            assert_eq!(bench as usize, n);
        }
    }

    #[test]
    fn each_pane_pose_panel_names_is_on_the_screen() {
        let ids: Vec<&str> = Rig::default().panes(&App::new()).iter().map(|p| p.id).collect();
        assert_eq!(ids, RigPane::ALL.map(RigPane::id));
    }
}
