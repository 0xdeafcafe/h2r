//! What is picked, in the Properties pane: where the bone is and what holds
//! it, then the character's face, who he is, and the clip his pose is saved
//! as.

use std::collections::BTreeMap;

use dear_imgui_rs::Ui;
use tags::anim_keys::Kind;

use super::super::model::parts::{property, words_in};
use super::picture::View;
use super::{Hand, is_hand, posed, stays, tell};
use crate::app::App;
use crate::app::anim::{DraftPlacement, Drive};
use crate::app::assets::CopyRefusal;
use crate::app::pose::{Character, Tool as Does, group_label};
use crate::app::pose_brow::{Brow, Part};
use crate::app::pose_clip::{FRAMES, MAX_FRAMES, action_for};
use crate::app::pose_ik::{self, Limb};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool, check};
use crate::ui::kit::field::{Change, Number, Slider, TextField, Vector};
use crate::ui::kit::form::{Property, band};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::pose::short_name;
use crate::ui::shell::Cx;

/// How fast a turn and a move are dragged: degrees and model units a point.
const TURN_SPEED: f32 = 0.5;
const MOVE_SPEED: f32 = 0.002;

/// The clip a pose is saved as.
struct ClipForm {
    name: String,
    frames: f32,
    placement: DraftPlacement,
}

impl Default for ClipForm {
    fn default() -> Self {
        Self { name: String::new(), frames: FRAMES as f32, placement: DraftPlacement::default() }
    }
}

/// The bands folded or opened by hand; the others are as they start.
#[derive(Default)]
pub(super) struct Bands(BTreeMap<&'static str, bool>);

impl Bands {
    /// A band, and whether what is under it shows.
    pub(super) fn show(&mut self, ui: &Ui, id: &'static str, words: &str, note: &str, starts: bool) -> bool {
        let mut open = self.0.get(id).copied().unwrap_or(starts);
        if band(ui, id, words, note, &mut open) {
            self.0.insert(id, open);
        }
        open
    }
}

#[derive(Default)]
pub(super) struct Side {
    bands: Bands,
    /// The turn as it is dragged, by its bone: three angles come back from a
    /// turn as others than went in.
    turn: Option<(usize, [f32; 3])>,
    /// Each side of the brows has its own.
    apart: bool,
    clip: ClipForm,
}

/// A button as wide as a field.
fn press(ui: &Ui, id: &str, words: &str, does: &str, w: f32, icon: Icon, off: Option<&str>) -> bool {
    Button::new(id, words, does).icon(icon).width(w).beside_field().off(off).show(ui)
}

/// The hand on the left side or the right.
fn hand_of(app: &App, left: bool) -> Option<usize> {
    let nodes = app.pose_nodes().ok()?;
    let ends = pose_ik::limbs(nodes).into_iter().map(|l| l.end);
    ends.filter(|end| is_hand(app, *end)).find(|end| on_side(&app.pose_bone_name(*end), left))
}

/// Whether a bone's name says it is on that side: `l_hand`, `right hand`.
fn on_side(name: &str, left: bool) -> bool {
    let name = name.to_ascii_lowercase();
    let mut words = name.split(|c: char| !c.is_ascii_alphanumeric());
    words.any(|w| if left { matches!(w, "l" | "left") } else { matches!(w, "r" | "right") })
}

/// The limb `node` is a part of.
fn limb_of(app: &App, node: usize) -> Option<Limb> {
    pose_ik::limbs(app.pose_nodes().ok()?).into_iter().find(|l| [l.upper, l.lower, l.end].contains(&node))
}

impl Side {
    /// Goes to the clip his pose is saved as.
    pub(super) fn to_clip(&mut self) {
        self.bands.0.insert("rig-clip", true);
    }

    fn band(&mut self, ui: &Ui, id: &'static str, words: &str, note: &str, starts: bool) -> bool {
        self.bands.show(ui, id, words, note, starts)
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, c: &Character, hand: &mut Hand, view: &View) {
        let ui = cx.ui;
        match cx.app.pose.selected {
            Some(node) => {
                self.place(ui, cx.app, hand, node);
                if let Some(l) = limb_of(cx.app, node) {
                    self.holds(ui, cx.app, hand, l);
                }
            }
            None => self.quick(ui, cx.app),
        }
        self.face(ui, cx.app, hand, view);
        self.character(ui, cx.app, c);
        self.as_clip(ui, cx.app, c);
    }

    /// The bones most often posed, while none is picked.
    fn quick(&mut self, ui: &Ui, app: &mut App) {
        if !self.band(ui, "rig-pick", "Bone", "none picked", true) {
            return;
        }
        words_in(ui, "Click a bone in the picture or in the tree to pick it.");
        let head = app.pose_nodes().ok().and_then(pose_ik::head_and_neck).map(|(head, _)| head);
        let quick = [("Head", Icon::Target, head), ("Left hand", Icon::Bone, hand_of(app, true)), ("Right hand", Icon::Bone, hand_of(app, false))];
        for (n, (words, icon, bone)) in quick.into_iter().enumerate() {
            let Some(bone) = bone else { continue };
            let tip = Tip::new(words, "Picks it");
            property(ui, &format!("rig-pick-{n}"), tip, "", None, |w| {
                if press(ui, &format!("rig-pick-{n}-field"), &app.pose_bone_name(bone), "Picks it", w, icon, None) {
                    app.pose.selected = Some(bone);
                }
            });
        }
    }

    /// How far the bone is turned and moved from rest.
    fn place(&mut self, ui: &Ui, app: &mut App, hand: &mut Hand, node: usize) {
        let name = app.pose_bone_name(node);
        if !self.band(ui, "rig-place", "Place", &name, true) {
            return;
        }
        let Ok((turned, moved)) = app.pose_off_rest(node) else { return };
        let keyed = app.pose_keyed(node).unwrap_or_default();
        let change = |on: bool| if on { Change::Everywhere } else { Change::None };
        if !hand.goes_on("turn") {
            self.turn = None;
        }
        let tip = Tip::new("Turn", "How far it is turned from rest, about its own X, Y and Z").note("degrees");
        let [z, y, x] = anim_edit::rotation_to_angles(turned);
        let mut angles = self.turn.filter(|(n, _)| *n == node).map_or([x, y, z], |(_, a)| a);
        let mut changed = false;
        let hit = Property { id: "rig-turn-by", tip, change: change(keyed[0]), was: "at rest", ..Property::default() }.show(ui, |w, label| {
            let field = Vector { id: "rig-turn-by-field", tip, width: w, speed: TURN_SPEED, decimals: 1, unit: "", steers: false, change: change(keyed[0]), off: None };
            changed = field.show(ui, &mut angles).changed | field.drag_all(ui, label, &mut angles);
        });
        if hit.reset {
            let done = app.pose_rest(&[node], &[Kind::Rotation]);
            tell(app, done.map_err(|e| e.to_string()));
        } else if changed {
            self.turn = Some((node, angles));
            let [x, y, z] = angles;
            if let Ok((turn, _)) = app.pose_on_rest(node, anim_edit::angles_to_rotation([z, y, x]), moved) {
                hand.put(ui, app, "turn", node, Kind::Rotation, turn);
            }
        }
        let tip = Tip::new("Move", "How far it is from where it rests, in the bone it hangs from").note("model units");
        let mut to = moved;
        let mut changed = false;
        let hit = Property { id: "rig-move-by", tip, change: change(keyed[1]), was: "at rest", ..Property::default() }.show(ui, |w, label| {
            let field = Vector { id: "rig-move-by-field", tip, width: w, speed: MOVE_SPEED, decimals: 3, unit: "", steers: false, change: change(keyed[1]), off: None };
            changed = field.show(ui, &mut to).changed | field.drag_all(ui, label, &mut to);
        });
        if hit.reset {
            let done = app.pose_rest(&[node], &[Kind::Translation]);
            tell(app, done.map_err(|e| e.to_string()));
        } else if changed
            && let Ok((_, at)) = app.pose_on_rest(node, turned, to)
        {
            hand.put(ui, app, "move", node, Kind::Translation, at);
        }
    }

    /// The limb the bone is of: whether its end stays, and which way it
    /// bends.
    fn holds(&mut self, ui: &Ui, app: &mut App, hand: &mut Hand, l: Limb) {
        let (what, bend, from) = if is_hand(app, l.end) { ("Hand", "Elbow", "shoulder") } else { ("Foot", "Knee", "hip") };
        if !self.band(ui, "rig-hold", "Hold", &app.pose_bone_name(l.end), true) {
            return;
        }
        let name = format!("{what} stays");
        let tip = Tip::new(&name, "It stays where it is while the rest of him moves").key(Bound::Own("P"));
        property(ui, "rig-stays", tip, "", None, |_| {
            let mut on = stays(app, l.end);
            if check(ui, "rig-stays-field", &Tip::new("where it is", tip.does), &mut on, false, None) {
                let done = app.pose_pin(l.end, on).map(|_| ()).map_err(|e| e.to_string());
                tell(app, done);
            }
        });
        let Ok(world) = app.pose_world() else { return };
        let (root, end) = (world[l.upper].1, world[l.end].1);
        let Ok(pole) = app.pose_pole(l) else { return };
        let name = format!("{bend} points");
        let does = format!("The place it bends to, from the {from}");
        let tip = Tip::new(&name, &does).note("model units");
        let mut to: [f32; 3] = std::array::from_fn(|k| pole[k] - root[k]);
        let mut changed = false;
        Property { id: "rig-pole", tip, ..Property::default() }.show(ui, |w, label| {
            let field = Vector { id: "rig-pole-field", tip, width: w, speed: MOVE_SPEED, decimals: 2, unit: "", steers: false, change: Change::None, off: None };
            changed = field.show(ui, &mut to).changed | field.drag_all(ui, label, &mut to);
        });
        if changed {
            let pole = std::array::from_fn(|k| root[k] + to[k]);
            let done = hand.step(app, "pole").and_then(|step| app.pose_ik(l.end, end, Some(pole), Some(step)).map_err(|e| e.to_string()));
            tell(app, done);
        }
    }

    fn face(&mut self, ui: &Ui, app: &mut App, hand: &mut Hand, view: &View) {
        let drive = view.face.as_ref().map(|f| f.drive.clone());
        let brows = app.pose_brows().unwrap_or_default();
        let head = app.pose_nodes().ok().and_then(pose_ik::head_and_neck);
        let still = matches!(drive, None | Some(Drive::None));
        if still && brows.is_empty() && head.is_none() {
            return;
        }
        if !self.band(ui, "rig-face", "Face", "", true) {
            return;
        }
        let off = still.then_some("Nothing in his clips opens his mouth, and he has no jaw");
        let how = match &drive {
            Some(Drive::Jaw(bone)) => format!("Turns {bone}. The game itself has no clip that opens it"),
            _ => "How far his mouth is open, as the game opens it when he talks".to_owned(),
        };
        let tip = Tip::new("Jaw", &how);
        property(ui, "rig-jaw", tip, "", off, |w| {
            let mut open = app.pose.mouth.weight * 100.0;
            if (Slider { id: "rig-jaw-field", tip, width: w, ends: [0.0, 100.0], decimals: 0, unit: "%", usual: 0.0, off }).show(ui, &mut open) {
                let done = app.pose_mouth((open / 100.0).clamp(0.0, 1.0)).map(|_| ()).map_err(|e| e.to_string());
                tell(app, done);
            }
        });
        if !brows.is_empty() {
            self.brows(ui, app, hand, &brows);
        }
        if let Some((head, neck)) = head {
            looks(ui, app, head, neck);
        }
        if !still {
            says(ui, app);
        }
    }

    /// A slider for each end of the brows: both sides at once, or each its
    /// own.
    fn brows(&mut self, ui: &Ui, app: &mut App, hand: &mut Hand, have: &[(Brow, f32)]) {
        let rows: Vec<(String, Option<bool>, Part)> = Part::ALL
            .into_iter()
            .flat_map(|part| {
                let end = part.name();
                if self.apart {
                    vec![(format!("Left {end}"), Some(true), part), (format!("Right {end}"), Some(false), part)]
                } else {
                    vec![(format!("Brows {end}"), None, part)]
                }
            })
            .collect();
        for (name, side, part) in rows {
            let on: Vec<(usize, f32)> = have.iter().filter(|(b, _)| b.part == part && side.is_none_or(|left| b.left == left)).map(|(b, w)| (b.node, *w)).collect();
            if on.is_empty() {
                continue;
            }
            let tip = Tip::new(&name, "Raises this end of the brow, or lowers it");
            let id = format!("rig-brow-{}", name.to_lowercase().replace(' ', "-"));
            let mut raised = on.iter().map(|w| w.1).sum::<f32>() / on.len() as f32 * 100.0;
            let mut changed = false;
            property(ui, &format!("{id}-row"), tip, "", None, |w| {
                changed = (Slider { id: &id, tip, width: w, ends: [-100.0, 100.0], decimals: 0, unit: "%", usual: 0.0, off: None }).show(ui, &mut raised);
            });
            if changed {
                let set: Vec<(usize, f32)> = on.iter().map(|w| (w.0, (raised / 100.0).clamp(-1.0, 1.0))).collect();
                let done = hand.step(app, &id).and_then(|step| app.pose_brow(&set, Some(step)).map_err(|e| e.to_string()));
                tell(app, done);
            }
        }
        let tip = Tip::new("Brows apart", "Each side of the brows has its own");
        property(ui, "rig-brows-apart", tip, "", None, |_| {
            check(ui, "rig-brows-apart-field", &Tip::new("each its own", tip.does), &mut self.apart, false, None);
        });
    }

    fn character(&mut self, ui: &Ui, app: &mut App, c: &Character) {
        if !self.band(ui, "rig-who", "Character", group_label(&c.group), app.pose.selected.is_none()) {
            return;
        }
        let does = if cfg!(feature = "native") { "Picks another, from every level" } else { "Picks another, from the open level" };
        property(ui, "rig-who-row", Tip::new("Who", &c.name), "", None, |w| {
            if press(ui, "rig-who-field", short_name(&c.name), does, w, Icon::Players, None) {
                app.pose_open_picker();
            }
        });
        if let Some(map) = &c.map {
            words_in(ui, &format!("From {map}."));
        }
    }

    /// The clip his pose is saved as.
    fn as_clip(&mut self, ui: &Ui, app: &mut App, c: &Character) {
        if !self.band(ui, "rig-clip", "As a clip", "", false) {
            return;
        }
        let form = &mut self.clip;
        let tip = Tip::new("Name", "What the clip is called. The same name again writes this pose into the same clip");
        property(ui, "rig-clip-name", tip, "", None, |w| {
            TextField::new("rig-clip-name-field", tip, "Name the clip", w).show(ui, &mut form.name);
        });
        let action = action_for(&form.name);
        let tip = Tip::new("Plays as", "What the game and scripts play it by");
        property(ui, "rig-clip-action", tip, "", None, |w| {
            TextField::new("rig-clip-action-field", tip, if action.is_empty() { "As the name" } else { &action }, w).show(ui, &mut form.placement.action);
        });
        let tip = Tip::new("Length", "How long he holds the pose: 30 frames are a second");
        property(ui, "rig-clip-length", tip, "", None, |w| {
            Number::new("rig-clip-length-field", tip, w).step(1.0, 0).unit(" frames").ends([1.0, MAX_FRAMES as f32]).show(ui, &mut form.frames);
        });
        for (id, name, does, value) in [
            ("rig-clip-mode", "While he", "How he moves when it plays: crouch, combat, or any", &mut form.placement.mode),
            ("rig-clip-class", "Holding", "The kind of weapon he holds: rifle, pistol, or any", &mut form.placement.class),
            ("rig-clip-type", "Of the type", "The weapon itself, by the name its clips have, or any", &mut form.placement.weapon_type),
        ] {
            let tip = Tip::new(name, does);
            property(ui, id, tip, "", None, |w| {
                TextField::new(&format!("{id}-field"), tip, "any", w).show(ui, value);
            });
        }
        let off = if posed(app, c).is_empty() {
            Some("Pose him first")
        } else {
            form.name.trim().is_empty().then_some("Name the clip first")
        };
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
        let wide = ui.content_region_avail()[0] - space::EDGE;
        let save = press(ui, "rig-clip-save", "Save as a clip", "Adds it to the clips he has, in the package you save to", wide, Icon::Film, off);
        end_at(ui, [x, y + size::FIELD + 2.0 * space::ICON]);
        words_in(ui, &format!("Saves to {}.", app.write_target_name()));
        if save {
            let name = form.name.trim().to_owned();
            let frames = form.frames.round().max(1.0) as usize;
            let saved = app.save_package(None).and_then(|package| {
                app.pose_save_animation(&name, frames, &form.placement, &package).map(|clip| clip.line(&name)).map_err(|e| match e {
                    CopyRefusal::Params(why) | CopyRefusal::Refused(why) | CopyRefusal::Failed(why) => why,
                })
            });
            app.pose.said = Some(saved);
        }
    }
}

/// What he looks at: ahead, or the point that was put for him.
fn looks(ui: &Ui, app: &mut App, head: usize, neck: Option<usize>) {
    let put = app.pose.look.is_some();
    let tip = Tip::new("Looks at", "The head and the neck turn to a point: the tool puts it in the picture").key(Bound::Own("V"));
    let change = if put { Change::Everywhere } else { Change::None };
    let hit = Property { id: "rig-looks", tip, change, was: "ahead", ..Property::default() }.show(ui, |w, _| {
        if press(ui, "rig-looks-field", if put { "A point" } else { "Ahead" }, "Takes the tool that moves the point he looks at", w, Icon::Target, None) {
            app.pose.tool = Does::Look;
        }
    });
    if hit.reset {
        app.pose.look = None;
        let bones: Vec<usize> = [Some(head), neck].into_iter().flatten().collect();
        let done = app.pose_rest(&bones, &[Kind::Rotation]).map_err(|e| e.to_string());
        tell(app, done);
    }
}

/// The sound his mouth follows, and where in it he is.
fn says(ui: &Ui, app: &mut App) {
    let sound = app.pose.mouth.sound.clone();
    let shown = sound.as_ref().map_or("Nothing", |(_, name)| short_name(name));
    let tip = Tip::new("Says", "A sound his mouth follows");
    property(ui, "rig-says", tip, "", None, |w| {
        let w = if sound.is_some() { w - size::field() - space::FIELD } else { w };
        bar::action_group_spaced(ui, space::FIELD, |row| {
            if row.item(w, |ui| press(ui, "rig-says-field", shown, "Picks a sound for his mouth to follow", w, Icon::Sound, None)) {
                app.pose.sounds.open = true;
                app.pose.sounds.rows = Some(Ok(app.pose_sounds()));
            }
            if let Some((id, _)) = &sound {
                row.item(size::field(), |ui| play(ui, app, *id));
            }
        });
    });
    let length = app.pose.mouth.ticks.map(|t| t as f32 / tags::sound::MOUTH_HZ as f32);
    let (Some((id, _)), Some(length)) = (sound, length.filter(|l| *l > 0.0)) else {
        return;
    };
    let tip = Tip::new("At", "Where in the sound he is").note("seconds");
    property(ui, "rig-says-at", tip, "", None, |w| {
        let mut at = app.pose.mouth.at_ms as f32 / 1000.0;
        if (Slider { id: "rig-says-at-field", tip, width: w, ends: [0.0, length], decimals: 2, unit: " s", usual: 0.0, off: None }).show(ui, &mut at) {
            app.sound_stop();
            let done = app.pose_lipsync(id, (at.max(0.0) * 1000.0) as u64).map(|_| ());
            tell(app, done);
        }
    });
}

/// Plays the sound his mouth follows, from where he is in it.
fn play(ui: &Ui, app: &mut App, id: map::TagId) {
    let state = app.sound_state();
    let playing = state.playing && state.tag == Some(id);
    if playing {
        let _ = app.pose_lipsync(id, state.position_ms);
        crate::perf::keep_drawing("the mouth follows a sound");
    }
    let (icon, name, does) = if playing { (Icon::Stop, "Stop", "Stops the sound") } else { (Icon::Play, "Play", "Plays the sound, and his mouth with it") };
    if !Tool::new("rig-says-play", icon, name, does).side(size::FIELD).show(ui) {
        return;
    }
    if playing {
        app.sound_stop();
        return;
    }
    let mouth = &app.pose.mouth;
    let length = mouth.ticks.map(|t| t as u64 * 1000 / u64::from(tags::sound::MOUTH_HZ));
    // From the start when it is at its end.
    let from = if length.is_some_and(|l| mouth.at_ms + 50 >= l) { 0 } else { mouth.at_ms };
    if let Err(why) = app.sound_play(id, 0, 0, from) {
        tell(app, Err(why.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_side_is_a_word_of_the_name() {
        assert!(on_side("l_hand", true) && on_side("Left Hand", true) && on_side("bip01 r hand", false));
        assert!(!on_side("l_hand", false) && !on_side("collar", true), "a letter in a word is no side");
    }

    #[test]
    fn a_clip_starts_as_a_second_for_anyone() {
        let form = ClipForm::default();
        assert_eq!((form.frames, form.placement.mode.as_str()), (30.0, "any"));
    }
}
