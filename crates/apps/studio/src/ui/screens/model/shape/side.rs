//! The Properties pane while a part's shape is worked on: where what is
//! picked is, the operation and its numbers, what it is made of, the part
//! itself, and what a save makes of it.

use std::collections::BTreeMap;
use std::rc::Rc;

use dear_imgui_rs::Ui;
use geometry_edit::mesh_edit::math::{self, Vec3};
use geometry_edit::mesh_edit::{Affine, FaceId, Mesh, MeshOp};
use geometry_edit::{DEFAULT_LOD_RATIOS, WriteClass};
use map::TagId;

use super::super::parts::{action_buttons, property, short, thousands, words_in};
use super::super::{Bench, Desk, Facts};
use super::ops::{self, Look, Op, Slot};
use super::{Now, Shape, act, step};
use crate::app::mesh_tool;
use crate::app::model_view::SetupEdit;
use crate::app::modeling::ModelAction;
use crate::app::rig::bones::BoneEdit;
use crate::app::{Action, App, tag_api};
use crate::ui::kit::button::{Button, Tone, Tool, check};
use crate::ui::kit::field::{Change, Combo, Vector};
use crate::ui::kit::form::{Property, band, band_with, layout as form};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout;
use crate::ui::kit::{menu, popup_anchor};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;

/// What is typed or dragged in Place is one step of Undo.
const PLACE_RUN: u64 = 0x5348_504c;

/// What the pane keeps between frames.
#[derive(Default)]
pub(super) struct State {
    /// The bands folded or opened by hand; the others are as they start.
    open: BTreeMap<&'static str, bool>,
    /// The turn being made, and whether something in Place is held.
    turned: [f32; 3],
    placing: bool,
    read: Option<((u64, TagId), Rc<Read>)>,
}

/// What the render model says of all its parts.
#[derive(Default)]
struct Read {
    materials: Vec<String>,
    bones: Vec<String>,
    /// The bone each section follows, for one that follows one bone whole.
    follows: Vec<Option<usize>>,
}

impl State {
    pub(super) fn placing(&self) -> bool {
        self.placing
    }

    fn band(&mut self, ui: &Ui, id: &'static str, words: &str, note: &str, starts: bool) -> bool {
        let mut open = self.open.get(id).copied().unwrap_or(starts);
        if band(ui, id, words, note, &mut open) {
            self.open.insert(id, open);
        }
        open
    }

    fn menu_band(&mut self, ui: &Ui, id: &'static str, words: &str, note: &str, popup: &str) -> bool {
        let mut open = self.open.get(id).copied().unwrap_or(true);
        if band_with(ui, id, words, note, &mut open, size::TOOL, || {
            if Tool::new(popup, Icon::More, "More", "Shows the other controls for this group").show(ui) {
                menu::open_below(ui, popup, false);
            }
        }) {
            self.open.insert(id, open);
        }
        if ui.is_popup_open(popup) {
            let width = size::RIGHT.0.min(ui.io().display_size()[0]);
            popup_anchor::next_popup_size([width, 0.0], [width, f32::MAX]);
        }
        open
    }

    fn read(&mut self, app: &App, mode: TagId) -> Rc<Read> {
        let key = (app.shown_tags().rev(), mode);
        if let Some((at, read)) = &self.read
            && *at == key
        {
            return read.clone();
        }
        let read = Rc::new(read_mode(&tag_api::read_tag(app.shown_tags(), mode).unwrap_or_default()));
        self.read = Some((key, read.clone()));
        read
    }
}

fn read_mode(mode: &serde_json::Value) -> Read {
    let rows = |field: &str| mode["fields"][field].as_array().cloned().unwrap_or_default();
    let words = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_owned();
    Read {
        materials: rows("materials").iter().map(|m| words(&m["shader"])).collect(),
        bones: rows("nodes").iter().map(|n| words(&n["name"])).collect(),
        follows: rows("sections").iter().map(|s| s["rigid_node_index"].as_i64().and_then(|n| usize::try_from(n).ok())).collect(),
    }
}

/// The material of every face picked: `None` with none picked, and
/// `Some(None)` when they are of several.
fn material(mesh: &Mesh) -> Option<Option<u16>> {
    let faces: Vec<FaceId> = mesh.selection().faces().filter(|&f| mesh.is_face(f)).collect();
    let first = mesh.face_material(*faces.first()?);
    Some(faces.iter().all(|f| mesh.face_material(*f) == first).then_some(first))
}

impl Shape {
    /// `map` of what is picked about `pivot`, and of the other side with it.
    fn mapped(&self, mesh: &Mesh, map: Affine, pivot: Vec3) -> Vec<MeshOp> {
        let mut ops = vec![MeshOp::Transform { matrix: map.rows, pivot: Some(pivot) }];
        if self.both {
            let about = map.about(pivot);
            let moves = ops::other_side(mesh, |p| about.apply(p));
            if !moves.is_empty() {
                ops.push(MeshOp::MoveVerts { moves });
            }
        }
        ops
    }

    /// Draws the pane.
    pub(in crate::ui::screens::model) fn side(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk) {
        let ui = cx.ui;
        let Some(now) = self.now() else {
            if let Some(not) = self.not() {
                words_in(ui, &format!("{}. {}.", not.words, not.hint));
            }
            // A hidden part is shown, or another picked, from here.
            if cx.app.session.is_open() && cx.app.browsing().is_none() {
                self.which(cx, f, desk, None);
            }
            return;
        };
        layout::column(ui, |column| {
            column.put(|_| self.place(cx, &now));
            column.put(|_| self.operation_band(cx, &now));
            let read = self.side.read(cx.app, now.target.tag);
            column.put(|_| self.material(cx, &now, &read));
            column.put(|_| {
                if self.side.menu_band(ui, "shape-part", "This part", "", "shape-lods") {
                    self.which(cx, f, desk, Some(&now));
                    self.part_of(cx, &now, &read);
                }
                if let Some(_popup) = menu::popup(ui, "shape-lods") {
                    self.lower_lods(cx, &now);
                }
            });
            column.put(|_| self.smooth(cx, &now));
            column.put(|_| self.checks(cx, &now));
        });
    }

    fn operation_band(&mut self, cx: &mut Cx<'_, '_>, now: &Now) {
        let ui = cx.ui;
        let op = self.op;
        let done = self.again(cx.app, now.target).is_some_and(|(done, _)| done == op);
        let note = if done { "done" } else { "" };
        if self.side.menu_band(ui, "shape-op", op.words(), note, "shape-operations") {
            self.operation(cx, now, op);
        }
        if let Some(_popup) = menu::popup(ui, "shape-operations") {
            let words = Op::ALL.map(Op::words);
            let on = Op::ALL.iter().position(|o| *o == op).unwrap_or_default();
            let tip = Tip::new("Do", "What is done to what is picked");
            property(ui, "shape-do", tip, "", None, |w| {
                if let Some(n) = Combo::new("shape-do-field", tip, op.words(), w).choose(ui, &words, on) {
                    self.op = Op::ALL[n];
                    ui.close_current_popup();
                }
            });
        }
    }

    /// Where what is picked is.
    fn place(&mut self, cx: &mut Cx<'_, '_>, now: &Now) {
        let ui = cx.ui;
        let open = self.side.menu_band(ui, "shape-place", "Place", "", "shape-place-more");
        let mesh = &now.mesh;
        let (Some(at), Some(pivot)) = (mesh_tool::selection_centre(mesh), self.stands(mesh)) else {
            if let Some(_popup) = menu::popup(ui, "shape-place-more") {
                words_in(ui, "Pick points, edges or faces in the picture to size them.");
            }
            if open {
                words_in(ui, "Pick points, edges or faces in the picture to move them.");
            }
            return;
        };
        if let Some(_popup) = menu::popup(ui, "shape-place-more") {
            let mut sized = None;
            let tip = Tip::new("Size", "Makes what is picked this much of its size. It is 100% again after");
            property(ui, "shape-sized", tip, "", None, |w| {
                sized = self.draft.number(ui, "shape-sized-field", tip, 100.0, w, |n| n.step(0.5, 1).unit("%").ends([1.0, 1000.0]));
            });
            if let Some(v) = sized {
                step(cx, now.target, self.mapped(mesh, Affine::scale([v / 100.0; 3]), pivot));
            }
        }
        if !open {
            return;
        }
        let vector = |id, tip, w, speed, decimals, unit| Vector { id, tip, width: w, speed, decimals, unit, steers: false, change: Change::None, off: None };
        let mut asked = Vec::new();
        let mut to = at;
        let tip = Tip::new("Move", "Where the middle of what is picked is, in units");
        property(ui, "shape-at", tip, "", None, |w| {
            if vector("shape-at-field", tip, w, 0.002, 2, "").show(ui, &mut to).changed {
                asked = self.mapped(mesh, Affine::translate(math::sub(to, at)), [0.0; 3]);
            }
        });
        let mut turned = self.side.turned;
        let tip = Tip::new("Turn", "Turns what is picked by this much, round each axis");
        property(ui, "shape-turned", tip, "", None, |w| {
            if vector("shape-turned-field", tip, w, 0.5, 1, "").show(ui, &mut turned).changed
                && let Some(k) = (0..3).find(|&k| turned[k] != self.side.turned[k])
            {
                let mut axis = [0.0; 3];
                axis[k] = 1.0;
                asked = self.mapped(mesh, Affine::rotate(axis, (turned[k] - self.side.turned[k]).to_radians()), pivot);
            }
        });
        self.side.turned = turned;
        if !asked.is_empty() {
            self.side.placing = true;
            cx.actions.push(Action::Model(ModelAction::Apply { target: now.target, ops: asked, merge: Some(PLACE_RUN) }));
        } else if self.side.placing && !ui.is_any_item_active() {
            (self.side.placing, self.side.turned) = (false, [0.0; 3]);
            cx.actions.push(Action::Model(ModelAction::Seal));
        }
    }

    /// Which operation, its numbers, and the button that does it.
    fn operation(&mut self, cx: &mut Cx<'_, '_>, now: &Now, op: Op) {
        let ui = cx.ui;
        self.numbers_of(cx, now, op);
        let off = op.off(&now.mesh, None);
        let button = Button::new("shape-do-it", op.words(), op.does()).tone(Tone::Primary).off(off);
        let button = op.key().map_or(button, |k| button.key(Bound::Own(k)));
        let mut run = false;
        Property { id: "shape-operation-action", tip: Tip::new("", op.does()), fixed: true, ..Property::default() }.show(ui, |width, _| {
            action_buttons(ui, width, space::FIELD, [button], |_| run = true);
        });
        if run {
            self.near = None;
            self.run(cx, now, op);
        }
    }

    /// The numbers of `op`: while it is the last thing done, that changes
    /// with them.
    fn numbers_of(&mut self, cx: &mut Cx<'_, '_>, now: &Now, op: Op) {
        let ui = cx.ui;
        let mut to: Option<(Slot, f32)> = None;
        let length = self.wide.max(0.01) * 0.02;
        for f in op.fields() {
            let id = format!("shape-{}", f.id);
            let field = format!("{id}-field");
            let tip = Tip::new(f.words, f.does);
            let v = self.numbers.get(f.slot);
            property(ui, &id, tip, "", None, |w| {
                let draft = &mut self.draft;
                let v = match f.look {
                    Look::Length { back } => draft.number(ui, &field, tip, v, w, |n| n.step(length, if op == Op::Pull { 2 } else { 3 }).unit("units").ends([if back { -100.0 } else { 0.0 }, 100.0])),
                    Look::Percent(ends) => draft.number(ui, &field, tip, v * 100.0, w, |n| n.step(0.5, 0).unit("%").ends(ends)).map(|v| v / 100.0),
                    Look::Count(ends) => draft.number(ui, &field, tip, v, w, |n| n.step(0.1, 0).ends(ends)).map(f32::round),
                    Look::Degrees(ends) => draft.number(ui, &field, tip, v, w, |n| n.step(0.5, 0).unit("\u{b0}").ends(ends)),
                    Look::Yes => {
                        let mut on = v > 0.5;
                        check(ui, &field, &tip, &mut on, false, None).then_some(f32::from(u8::from(on)))
                    }
                    Look::One(options) => {
                        let on = (v.round().max(0.0) as usize).min(options.len() - 1);
                        Combo::new(&field, tip, options[on], w).choose(ui, options, on).map(|n| n as f32)
                    }
                };
                if let Some(v) = v {
                    to = Some((f.slot, v));
                }
            });
        }
        if let Some((slot, v)) = to {
            self.number(cx, now.target, op, slot, v);
        }
    }

    /// What the faces picked are made of, and how it is wrapped round them.
    fn material(&mut self, cx: &mut Cx<'_, '_>, now: &Now, read: &Read) {
        let ui = cx.ui;
        if !self.side.band(ui, "shape-material", "Material", "", true) {
            return;
        }
        let of = material(&now.mesh);
        let off = of.is_none().then_some("Pick the faces first");
        let names: Vec<&str> = read.materials.iter().map(|m| short(m)).collect();
        let on = of.flatten().map_or(names.len(), usize::from);
        let shown = names.get(on).copied().unwrap_or(if of.is_some() { "Several" } else { "None" });
        let mut to = None;
        let tip = Tip::new("Made of", "The faces picked get this. The model's own materials are offered; Looks changes what each of them is");
        property(ui, "shape-made-of", Tip::new("", tip.does), "", off, |w| {
            to = Combo::new("shape-made-of-field", tip, shown, w).icon(Icon::Material).off(off).choose(ui, &names, on);
        });
        if let Some(material) = to.and_then(|n| u16::try_from(n).ok()) {
            step(cx, now.target, vec![MeshOp::SetMaterial { material }]);
        }
        let (mut again, mut open) = (false, false);
        let tip = Tip::new("Wrap", "How the picture sits on the faces");
        Property { id: "shape-wrap-actions", tip, fixed: true, ..Property::default() }.show(ui, |width, _| {
            let buttons = [
                Button::new("shape-unwrap", "Unwrap", Op::Unwrap.does()).off(off),
                Button::new("shape-open-wrap", "Open the wrap", "Goes to Wrap, where the picture is flat and the faces are moved on it. 4"),
            ];
            action_buttons(ui, width, space::FIELD, buttons, |n| {
                if n == 0 { again = true; } else { open = true; }
            });
        });
        if again {
            self.run(cx, now, Op::Unwrap);
        }
        if open {
            self.opens = of.flatten();
            cx.app.model_view.state.set_bench(Bench::Wrap);
            // The material is one of the model this bench is about.
            cx.app.model_view.state.show_hands(false);
        }
    }

    /// The part and the version of it.
    fn which(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, now: Option<&Now>) {
        let ui = cx.ui;
        let parts: Vec<&str> = f.setup.regions.iter().map(|r| r.name.as_str()).collect();
        let part = desk.part.clone().unwrap_or_default();
        let on = parts.iter().position(|p| *p == part).unwrap_or(parts.len());
        let mut to = None;
        let tip = Tip::new("Part", "The part whose shape is worked on. A click on another in the picture picks it");
        property(ui, "shape-which", tip, "", None, |w| to = Combo::new("shape-which-field", tip, parts.get(on).copied().unwrap_or("None"), w).choose(ui, &parts, on));
        if let Some(n) = to {
            desk.pick(Some(parts[n].to_owned()));
        }
        let versions = f.setup.versions(&part).to_vec();
        let words: Vec<&str> = versions.iter().map(String::as_str).collect();
        let on = now.and_then(|n| versions.iter().position(|v| *v == n.version)).unwrap_or(versions.len());
        let mut to = None;
        let tip = Tip::new("Version", "The one worked on, and shown in place of the look's until Show every part");
        property(ui, "shape-version", tip, "", None, |w| to = Combo::new("shape-version-field", tip, words.get(on).copied().unwrap_or("None"), w).choose(ui, &words, on));
        if let Some(n) = to {
            desk.edit(cx.app, f, SetupEdit::Pick { region: part, permutation: Some(versions[n].clone()) });
        }
    }

    /// The bone it goes with, and its copies for further away.
    fn part_of(&mut self, cx: &mut Cx<'_, '_>, now: &Now, read: &Read) {
        let ui = cx.ui;
        let section = now.sections[now.copy];
        let follows = read.follows.get(section).copied().flatten();
        let off = follows.is_none().then_some("Its points follow several bones: the Rig screen has their weights");
        let bones: Vec<&str> = read.bones.iter().map(String::as_str).collect();
        let on = follows.unwrap_or(bones.len());
        let mut to = None;
        let tip = Tip::new("Follows", "The bone the whole part moves with");
        property(ui, "shape-follows", tip, "", off, |w| to = Combo::new("shape-follows-field", tip, bones.get(on).copied().unwrap_or("Several"), w).off(off).choose(ui, &bones, on));
        if let Some(bone) = to {
            let edit = BoneEdit::Follow { section, bone: anim_edit::Bone::Number(bone) };
            self.why = cx.app.edit_bones(now.target.tag, &[edit], None).err();
            if let Some(why) = &self.why {
                cx.app.info(why.clone());
            }
        }
        let tip = Tip::new("Seen from", "The level draws a plainer copy from further away. This is the one you change");
        property(ui, "shape-seen-from", tip, "", None, |w| self.seen_from(cx, "shape-seen-row", w, false));
    }

    fn lower_lods(&mut self, cx: &mut Cx<'_, '_>, now: &Now) {
        let ui = cx.ui;
        let further = now.sections.len() > now.copy + 1;
        let off = (!further).then_some("There is no copy for further away");
        let tip = Tip::new("Further away", "This one is drawn from further away too, in place of the plainer copies");
        property(ui, "shape-lower", tip, "", off, |_| {
            let mut on = cx.app.modeling.session.uses_for_lower_lods(now.target);
            if check(ui, "shape-lower-field", &Tip::new("The same", tip.does), &mut on, false, off) {
                cx.actions.push(Action::Model(ModelAction::UseForLowerLods { target: now.target, on }));
            }
        });
        if act(ui, "shape-make-lower", "Make the plainer copies", "Fills every copy for further away with this one, each with half the faces of the one before", off) {
            cx.actions.push(Action::Model(ModelAction::AutoLowerLods { target: now.target, ratios: DEFAULT_LOD_RATIOS.to_vec() }));
        }
    }

    /// Which edges look round.
    fn smooth(&mut self, cx: &mut Cx<'_, '_>, now: &Now) {
        let ui = cx.ui;
        let note = format!("{:.0}\u{b0}", self.numbers.get(Slot::Round));
        // Its numbers are above while it is the operation shown.
        if self.op == Op::Smooth || !self.side.band(ui, "shape-smooth", Op::Smooth.words(), &note, false) {
            return;
        }
        self.numbers_of(cx, now, Op::Smooth);
        let off = Op::Smooth.off(&now.mesh, None);
        if form::action_row(ui, size::LABEL_W + space::tab(), |row| row.show(Button::new("shape-smooth-it", "Smooth", Op::Smooth.does()).off(off))) {
            self.run(cx, now, Op::Smooth);
        }
    }

    /// What a save makes of it.
    fn checks(&mut self, cx: &mut Cx<'_, '_>, now: &Now) {
        let ui = cx.ui;
        let local = self.is_local(cx.app, now.target);
        let said = self.check(cx.app, now.target).cloned();
        let edited = said.as_ref().is_some_and(|c| c.class != WriteClass::Unchanged);
        let own = self.own(cx.app, now.target).cloned();
        let refused = said.as_ref().and_then(|c| c.refused.clone()).or_else(|| own.as_ref()?.as_ref().err().cloned());
        let wrong = refused.is_some();
        let note = if wrong { "can't be saved" } else if edited { "changed" } else { "nothing wrong" };
        if !self.side.band(ui, "shape-check", "Check", note, wrong) {
            return;
        }
        if !local {
            words_in(ui, "Its shape is in a file every level shares. A save gives this level a copy of its own, and the others keep the game's. The package has the game's shape in it then, so it can't be shared.");
        }
        if let Some(why) = refused {
            words_in(ui, &why);
        }
        if let Some(c) = &said {
            words_in(ui, &format!("{} points, {} faces, {} points moved.", thousands(c.verts), thousands(c.faces), thousands(c.moved)));
        }
        if own.as_ref().is_some_and(Result::is_ok) {
            words_in(ui, "A save puts its shape in the model's file. What shots hit and what it bumps by are made from it again when the level is next opened or played.");
        } else if edited && let Some(why) = cx.app.geometry_save_refusal() {
            words_in(ui, &why);
        }
        // No game runs beside a page.
        #[cfg(feature = "native")]
        if let Some(game) = cx.app.modeling_in_game(now.target) {
            words_in(ui, &game.line());
            if let Some(hint) = game.hint() {
                words_in(ui, hint);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry_edit::mesh_edit::{SelectHow, SelectMode, fixtures};
    use serde_json::json;
    use crate::ui::screens::model::shape::ops::Numbers;

    #[test]
    fn the_parts_rows_are_read_by_section() {
        let mode = json!({ "fields": {
            "materials": [{ "shader": "shad:objects\\a\\hull" }],
            "nodes": [{ "name": "frame" }, { "name": "wheel" }],
            "sections": [{ "rigid_node_index": 1 }, { "rigid_node_index": -1 }],
        } });
        let read = read_mode(&mode);
        assert_eq!(read.materials.iter().map(|m| short(m)).collect::<Vec<_>>(), ["hull"]);
        assert_eq!(read.bones, ["frame", "wheel"]);
        assert_eq!(read.follows, [Some(1), None], "the other follows several");
    }

    #[test]
    fn faces_of_several_materials_have_none_to_show() {
        let mut m = fixtures::cube(1.0);
        m.apply(&MeshOp::Mode { mode: SelectMode::Face }).unwrap();
        m.apply(&MeshOp::SelectNone).unwrap();
        assert_eq!(material(&m), None);
        let first = m.face_ids().next().unwrap();
        m.apply(&MeshOp::Select { ids: vec![first.0], how: SelectHow::Set }).unwrap();
        m.apply(&MeshOp::SetMaterial { material: 3 }).unwrap();
        assert_eq!(material(&m), Some(Some(3)));
        m.apply(&MeshOp::SelectAll).unwrap();
        assert_eq!(material(&m), Some(None));
    }

    #[test]
    fn both_sides_are_mapped_in_one_step() {
        let m = {
            let mut m = fixtures::cube(1.0);
            m.apply(&MeshOp::SelectAll).unwrap();
            m
        };
        let mut shape = Shape { numbers: Numbers::for_size(1.0), ..Shape::default() };
        assert_eq!(shape.mapped(&m, Affine::translate([0.0, 0.0, 1.0]), [0.0; 3]).len(), 1);
        shape.both = true;
        assert!(shape.mapped(&m, Affine::translate([0.0, 0.0, 1.0]), [0.0; 3]).len() <= 2);
    }
}
