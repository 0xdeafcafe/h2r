//! Changing the bones he has, while he stands at rest: what the Properties
//! pane holds then, and what the tools and the handles do
//! (docs/apps/studio/design/rig.md, "Bones"). Each change is a step of the
//! map's Undo (`App::edit_bones`), a drag of any length too.

use std::collections::BTreeSet;
use std::rc::Rc;

use anim_edit::Bone;
use dear_imgui_rs::Ui;
use map::TagId;
use tags::anim_sample::Mat4;

use super::super::model::parts::{property, words_in};
use super::side::Bands;
use super::tell;
use crate::app::{Action, App, Doc};
use crate::app::pose::{Character, RigPane};
use crate::app::rig::bones::{BoneEdit, BoneFacts};
use crate::app::anim::grab::{matrix_rotation, parent_local};
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{Change, Combo, TextField, Vector};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::rename::{self, Draft as NameDraft};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::pose::short_name;
use crate::ui::shell::Cx;

/// How fast a turn and a place are dragged: degrees and model units a point.
const TURN_SPEED: f32 = 0.5;
const PLACE_SPEED: f32 = 0.002;
/// How far from the bone it hangs from a new one starts, in model units.
const OFF: f32 = 0.05;
const STILL: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

type Read = Rc<Result<BoneFacts, String>>;
/// A thing of a map: the map and the tag.
type Of = (Option<String>, TagId);

#[derive(Default)]
pub(super) struct Making {
    /// The body of the character in front.
    body: Option<(Of, TagId)>,
    /// What was read of a body, and which draft of the tags it is of.
    read: Option<(Of, u64, Read)>,
    /// What is dragged, and how many steps there were before it.
    drag: Option<(String, usize)>,
    /// The name being typed, by its bone.
    name: Option<NameDraft<(TagId, usize, String)>>,
    /// The name takes the keys.
    ask_name: bool,
    /// The turn as it is dragged: three angles come back from a turn as
    /// others than went in.
    turn: Option<(usize, [f32; 3])>,
    bands: Bands,
}

impl Making {
    /// His bones as they are by now.
    pub(super) fn facts(&mut self, app: &App, c: &Character) -> Read {
        let who = (c.map.clone(), c.object);
        if self.body.as_ref().map(|(of, _)| of) != Some(&who) {
            self.body = app.body_of(c.graph, c.object).or_else(|| app.body_named(c.object).ok()).map(|mode| (who, mode));
        }
        let Some((_, mode)) = self.body else {
            return Rc::new(Err("His body could not be read".to_owned()));
        };
        let (of, rev) = ((c.map.clone(), mode), app.shown_tags().rev());
        if let Some((was, at, read)) = &self.read
            && *was == of
            && *at == rev
        {
            return read.clone();
        }
        let read = Rc::new(app.bone_facts(mode));
        self.read = Some((of, rev, read.clone()));
        read
    }

    /// His bones as they were last asked for.
    pub(super) fn last(&self) -> Option<&BoneFacts> {
        self.read.as_ref().and_then(|(.., read)| read.as_ref().as_ref().ok())
    }

    /// The bones his file has not.
    pub(super) fn new_bones(&mut self, app: &App, c: &Character) -> BTreeSet<usize> {
        self.facts(app, c).as_ref().as_ref().map(|f| (f.own..f.rest.len()).collect()).unwrap_or_default()
    }

    /// Nothing is dragged any more.
    pub(super) fn settle(&mut self) {
        self.drag = None;
        self.turn = None;
    }

    /// Every step since `mark` steps were there goes back: what a key began
    /// was not kept.
    pub(super) fn take_back(&mut self, app: &mut App, mark: usize) {
        self.settle();
        if let Some((_, mode)) = self.body.clone().filter(|_| app.shown_tags().undo_len() > mark) {
            app.dispatch(Action::UndoDoc(Doc::Tag(mode)));
        }
    }

    /// Makes `edit`, and whether it could. What is dragged `by` one thing is
    /// one step for as long as it goes on.
    fn edit(&mut self, app: &mut App, by: Option<&str>, edit: BoneEdit) -> bool {
        let Some((_, mode)) = self.body else { return false };
        let since = by.map(|by| {
            let held = self.drag.as_ref().filter(|(what, _)| what == by).map(|(_, mark)| *mark);
            held.unwrap_or_else(|| {
                let mark = app.shown_tags().undo_len();
                self.drag = Some((by.to_owned(), mark));
                mark
            })
        });
        let done = app.edit_bones(mode, &[edit], since);
        let could = done.is_ok();
        tell(app, done.map(|_| ()));
        could
    }

    /// Why there can't be one more under the bone picked.
    pub(super) fn full(&mut self, app: &App, c: &Character) -> Option<String> {
        if app.pose.selected.is_none() {
            return Some("Pick the bone it hangs from first".to_owned());
        }
        match self.facts(app, c).as_ref() {
            Ok(f) => f.room.clone().err(),
            Err(why) => Some(why.clone()),
        }
    }

    /// Why the bone picked can't be taken out.
    pub(super) fn stays(&mut self, app: &App, c: &Character) -> Option<String> {
        let Some(node) = app.pose.selected else { return Some("Pick a bone first".to_owned()) };
        match self.facts(app, c).as_ref() {
            Ok(f) => f.stays(node),
            Err(why) => Some(why.clone()),
        }
    }

    /// One more, under the bone picked. Its name takes the keys.
    pub(super) fn add(&mut self, app: &mut App, c: &Character) -> bool {
        if let Some(why) = self.full(app, c) {
            tell(app, Err(why));
            return false;
        }
        let read = self.facts(app, c);
        let (Ok(f), Some(parent)) = (read.as_ref(), app.pose.selected) else { return false };
        let edit = BoneEdit::Add { name: f.free_name(), parent: Bone::Number(parent), at: [OFF, 0.0, 0.0], turn: STILL };
        let made = self.edit(app, None, edit);
        if made {
            app.pose.selected = Some(f.rest.len());
            self.ask();
        }
        made
    }

    pub(super) fn add_tool(&mut self, cx: &mut Cx<'_, '_>, c: &Character, id: &str) {
        let full = self.full(cx.app, c);
        let does = "A bone under the one picked, at the end of his list: his clips and his skin stay as they are";
        if Tool::new(id, Icon::Add, "Add a bone", does).key(Bound::Own("A")).off(full.as_deref()).show(cx.ui) && self.add(cx.app, c) {
            cx.show_pane(RigPane::Properties.id());
        }
    }

    pub(super) fn remove_tool(&mut self, cx: &mut Cx<'_, '_>, c: &Character, id: &str) {
        let stays = self.stays(cx.app, c);
        let does = "Takes the bone picked out, once no clip, marker, part or skin has it";
        if Tool::new(id, Icon::Delete, "Take it out", does).key(Bound::Own("Delete")).off(stays.as_deref()).show(cx.ui) {
            self.remove(cx.app, c);
        }
    }

    /// The name of the bone picked takes the keys.
    pub(super) fn ask(&mut self) {
        self.ask_name = true;
    }

    /// Takes the bone picked out, and picks what it hung from.
    pub(super) fn remove(&mut self, app: &mut App, c: &Character) {
        if let Some(why) = self.stays(app, c) {
            return tell(app, Err(why));
        }
        let read = self.facts(app, c);
        let (Ok(f), Some(node)) = (read.as_ref(), app.pose.selected) else { return };
        if self.edit(app, None, BoneEdit::Remove { bone: Bone::Number(node) }) {
            app.pose.selected = usize::try_from(f.rest[node].parent).ok();
        }
    }

    /// A ring or an arrow took bone `node` to `world`; `above` is where the
    /// bone it hangs from stands.
    pub(super) fn drag(&mut self, app: &mut App, node: usize, turns: bool, world: [f32; 16], above: Option<Mat4>) {
        let local = match parent_local(world, above) {
            Ok(local) => local,
            Err(why) => return tell(app, Err(why)),
        };
        let (at, turn) = if turns { (None, Some(turn_of(&local))) } else { (Some([local[12], local[13], local[14]]), None) };
        self.edit(app, Some("gizmo"), BoneEdit::Move { bone: Bone::Number(node), at, turn });
    }

    pub(super) fn side(&mut self, cx: &mut Cx<'_, '_>, c: &Character) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let read = self.facts(app, c);
        let f = match read.as_ref() {
            Ok(f) => f,
            Err(why) => return words_in(ui, why),
        };
        match app.pose.selected.filter(|n| *n < f.rest.len()) {
            Some(node) => {
                self.bone(ui, app, f, node);
                self.place(ui, app, f, node);
                self.parts(ui, app, f, node);
            }
            None => {
                if self.bands.show(ui, "rig-one", "Bone", "none picked", true) {
                    words_in(ui, "Click a bone in the picture or in the tree to change it.");
                }
            }
        }
        if self.bands.show(ui, "rig-kin", "In these models", &f.models.len().to_string(), true) {
            words_in(ui, "They share his body or his clips, so their bones change with his.");
            for (n, name) in f.models.iter().enumerate() {
                Row::new(&format!("rig-kin-{n}"), short_name(name)).icon(Icon::Players).list().does(name).show(ui);
            }
        }
    }

    /// Its name, and the bone it hangs from.
    fn bone(&mut self, ui: &Ui, app: &mut App, f: &BoneFacts, node: usize) {
        if !self.bands.show(ui, "rig-one", "Bone", &format!("number {node}"), true) {
            return;
        }
        let now = named(f, node);
        if let Some((_, mode)) = self.body {
            let target = (mode, node, now.clone());
            if self.name.as_ref().is_none_or(|draft| draft.of != target) {
                self.name = Some(NameDraft::new(target, &now).unfocused());
            }
            let draft = self.name.as_mut().expect("bone name draft");
            if std::mem::take(&mut self.ask_name) {
                draft.focus();
            }
            let tip = Tip::new("Name", "Clips from another character find the bone by it").key(Bound::Own("F2"));
            let mut finished = false;
            property(ui, "rig-name", tip, "", None, |w| {
                let field = TextField::new("rig-name-field", tip, "Name the bone", w);
                let result = draft.show_checked(ui, field, |name| {
                    let edit = BoneEdit::Rename { bone: Bone::Number(node), name: name.to_owned() };
                    app.edit_bones(mode, &[edit], None).map(drop)
                });
                finished = result.is_some();
                if !finished && rename::focused(ui) {
                    draft.focus();
                }
            });
            if finished {
                self.name = None;
            }
        }

        let above = usize::try_from(f.rest[node].parent).ok();
        let root = above.is_none().then_some("It is the first bone: the others hang from it");
        let may = f.hangs(node);
        let names: Vec<String> = may.iter().map(|&n| named(f, n)).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let on = may.iter().position(|&n| Some(n) == above).unwrap_or(may.len());
        let shown = above.map_or_else(|| "nothing".to_owned(), |n| named(f, n));
        let tip = Tip::new("Hangs from", "The bone that takes it along. Another one leaves it where it stands");
        let mut to = None;
        property(ui, "rig-above", tip, "", root, |w| {
            to = Combo::new("rig-above-field", tip, &shown, w).icon(Icon::Bone).off(root).choose(ui, &names, on);
        });
        if let Some(parent) = to.and_then(|n| may.get(n)).filter(|n| Some(**n) != above) {
            self.edit(app, None, BoneEdit::Link { bone: Bone::Number(node), parent: Bone::Number(*parent) });
        }
    }

    /// Where it rests, from the bone it hangs from.
    fn place(&mut self, ui: &Ui, app: &mut App, f: &BoneFacts, node: usize) {
        if !self.bands.show(ui, "rig-rests", "At rest", "", true) {
            return;
        }
        let rest = &f.rest[node];
        let bone = || Bone::Number(node);
        let tip = Tip::new("Place", "Where it rests, from the bone it hangs from. What hangs from it goes with it, and his skin stays").note("model units");
        let mut at = rest.at;
        let mut changed = false;
        Property { id: "rig-rest-at", tip, ..Property::default() }.show(ui, |w, label| {
            let field = Vector { id: "rig-rest-at-field", tip, width: w, speed: PLACE_SPEED, decimals: 3, unit: "", steers: false, change: Change::None, off: None };
            changed = field.show(ui, &mut at).changed | field.drag_all(ui, label, &mut at);
        });
        if changed {
            self.edit(app, Some("place"), BoneEdit::Move { bone: bone(), at: Some(at), turn: None });
        }
        let tip = Tip::new("Turn", "How it stands at rest, about X, Y and Z of the bone it hangs from").note("degrees");
        let [z, y, x] = anim_edit::rotation_to_angles(rest.turn);
        let mut angles = self.turn.filter(|(n, _)| *n == node).map_or([x, y, z], |(_, a)| a);
        let mut changed = false;
        Property { id: "rig-rest-turn", tip, ..Property::default() }.show(ui, |w, label| {
            let field = Vector { id: "rig-rest-turn-field", tip, width: w, speed: TURN_SPEED, decimals: 1, unit: "", steers: false, change: Change::None, off: None };
            changed = field.show(ui, &mut angles).changed | field.drag_all(ui, label, &mut angles);
        });
        if changed {
            self.turn = Some((node, angles));
            let [x, y, z] = angles;
            self.edit(app, Some("turn"), BoneEdit::Move { bone: bone(), at: None, turn: Some(anim_edit::angles_to_rotation([z, y, x])) });
        }
    }

    /// The parts of him that go with the bone whole, and one more.
    fn parts(&mut self, ui: &Ui, app: &mut App, f: &BoneFacts, node: usize) {
        let with: Vec<_> = f.parts.iter().filter(|p| p.bone == node).collect();
        if !self.bands.show(ui, "rig-parts", "Parts that go with it", &with.len().to_string(), !with.is_empty()) {
            return;
        }
        for p in &with {
            let does = format!("Section {}. All of it goes with the bone", p.section);
            Row::new(&format!("rig-part-{}", p.section), &p.name).icon(Icon::Mesh).list().does(&does).show(ui);
        }
        let others: Vec<_> = f.parts.iter().filter(|p| p.bone != node).collect();
        let names: Vec<String> = others.iter().map(|p| format!("{}, with {}", p.name, named(f, p.bone))).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let none = others.is_empty().then_some("Each part of him has weights of its own, or goes with this bone already");
        let tip = Tip::new("One more", "The part goes with this bone in place of the one it goes with now");
        let mut to = None;
        property(ui, "rig-part-more", tip, "", none, |w| {
            to = Combo::new("rig-part-more-field", tip, "pick a part", w).icon(Icon::Mesh).off(none).choose(ui, &names, names.len());
        });
        if let Some(part) = to.and_then(|n| others.get(n)) {
            self.edit(app, None, BoneEdit::Follow { section: part.section, bone: Bone::Number(node) });
        }
    }
}

/// What bone `n` is called, or its number.
fn named(f: &BoneFacts, n: usize) -> String {
    f.rest.get(n).and_then(|b| b.name.clone()).unwrap_or_else(|| format!("bone {n}"))
}

/// Under which bone `node` hangs, in words.
pub(super) fn hangs(f: &BoneFacts, node: usize) -> String {
    match f.rest.get(node).map(|b| usize::try_from(b.parent)) {
        Some(Ok(parent)) => format!("hangs from {}", named(f, parent)),
        Some(Err(_)) => "the first bone".to_owned(),
        None => String::new(),
    }
}

/// How many more bones there is room for.
pub(super) fn room(f: &BoneFacts) -> String {
    match &f.room {
        Ok(more) => format!("Room for {more} more"),
        Err(_) => "No room for another".to_owned(),
    }
}

fn turn_of(local: &[f32; 16]) -> [f32; 4] {
    let axis = |c: usize| [local[4 * c], local[4 * c + 1], local[4 * c + 2]];
    let size = axis(0).iter().map(|v| v * v).sum::<f32>().sqrt();
    matrix_rotation([axis(0), axis(1), axis(2)], if size > 0.0 { size } else { 1.0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::rig::bones::RestBone;

    fn facts() -> BoneFacts {
        let bone = |name: &str, parent| RestBone { name: Some(name.to_owned()), parent, at: [0.0; 3], turn: STILL };
        let rest = vec![bone("pelvis", -1), bone("spine", 0), bone("new_bone", 1)];
        BoneFacts { rest, own: 2, room: Ok(29), models: Vec::new(), parts: Vec::new() }
    }

    #[test]
    fn a_bone_says_what_it_hangs_from_and_whether_it_can_go() {
        let f = facts();
        assert_eq!(hangs(&f, 0), "the first bone");
        assert_eq!(hangs(&f, 2), "hangs from spine");
        assert_eq!(hangs(&f, 9), "");
        assert!(f.stays(1).is_some_and(|why| why.contains("came with the character")));
        assert_eq!(f.stays(2), None);
        assert_eq!(f.hangs(1), [0], "not from itself nor what is under it");
        assert!(f.hangs(0).is_empty(), "the first bone hangs from nothing");
        assert_eq!(f.free_name(), "new_bone_2");
    }

    #[test]
    fn the_room_left_is_told() {
        let mut f = facts();
        assert_eq!(room(&f), "Room for 29 more");
        f.room = Err("full".to_owned());
        assert_eq!(room(&f), "No room for another");
    }

    #[test]
    fn a_handles_turn_is_read_back() {
        let half = std::f32::consts::FRAC_1_SQRT_2;
        // A quarter turn about Z, as columns.
        let local = [0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 3.0, 0.0, 0.0, 1.0];
        let turn = turn_of(&local);
        assert!(turn.iter().zip([0.0, 0.0, half, half]).all(|(a, b)| (a - b).abs() < 1e-5), "{turn:?}");
    }
}
