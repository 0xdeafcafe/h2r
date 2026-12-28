//! The rows of the thing picked at the right: one for each of its fields
//! ([`scenario_edit::encounters::fields`]), which knows what the map has,
//! marks a value that is not that, and puts it back.

use dear_imgui_rs::Ui;
use scenario_edit::{BlockKind, Scenario};
use scenario_edit::encounters::{EncounterState, Field, Index, Target, Ty, Val, fields};

use super::names::{self, COMBAT, Names, TEAMS};
use crate::app::EncounterAction;
use crate::ui::kit::field::{self, Change, Combo, Number, TagField, TagHit, TextField, Vector};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::rename::{self, Draft};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens as t;

/// A line that is being typed: whose, which row, and what is typed.
pub(super) type Typed = Option<(Target, String, String)>;

pub(super) struct Sheet<'a> {
    pub ui: &'a Ui,
    pub state: &'a EncounterState,
    pub scenario: Option<&'a Scenario>,
    pub open_tag: &'a mut Option<Result<map::TagId, String>>,
    pub names: &'a Names,
    pub typed: &'a mut Typed,
    pub naming: &'a mut Option<Draft<Target>>,
    /// What the rows ask for.
    pub acts: &'a mut Vec<EncounterAction>,
}

/// What a field drew: nothing new, a value, or one of a drag.
enum Edit {
    None,
    Set(Val),
    Drag(Val),
}

/// The names a field picks from, each with the value that says it.
type Choices = Vec<(i64, String)>;

/// The map's own bytes for `target`, when its place in its block is its
/// own: members and firing points move as others come and go.
fn shipped(state: &EncounterState, target: Target) -> Option<&[u8]> {
    match target {
        Target::Start(..) | Target::Position(..) => None,
        _ => state.source.raw(target),
    }
}

/// What a field is, without what its numbers mean: the rows show names.
fn does(field: &Field) -> &'static str {
    field.help.split(" (-1").next().unwrap_or(field.help)
}

fn unit(field: &Field) -> &'static str {
    match field.ty {
        Ty::Angle => "\u{b0}",
        _ if field.name == "delay" => "seconds",
        _ if field.name == "initial_movement_distance" => "units",
        _ => "",
    }
}

const fn icon(index: Index) -> Option<Icon> {
    match index {
        Index::Characters => Some(Icon::Encounter),
        Index::Weapons => Some(Icon::Weapon),
        Index::Groups => Some(Icon::Group),
        Index::Zones => Some(Icon::Layers),
        Index::Orders => Some(Icon::List),
        Index::Areas => Some(Icon::Marquee),
        Index::None => None,
    }
}

impl Sheet<'_> {
    /// The rows of `target`'s fields that `which` answers to, in their
    /// order.
    pub(super) fn fields(&mut self, target: Target, which: impl Fn(&Field) -> bool) {
        for field in fields(target).iter().filter(|f| which(f)) {
            self.row(target, field);
        }
    }

    fn row(&mut self, target: Target, field: &'static Field) {
        let state = self.state;
        let Some(raw) = state.now.raw(target) else { return };
        let value = field.read(raw);
        let was = shipped(state, target).map(|raw| field.read(raw));
        let change = if was.as_ref().is_some_and(|w| *w != value) { Change::Everywhere } else { Change::None };
        let choices = self.choices(target, field);
        let (shown, old) = (words(&choices, field, &value), was.as_ref().map(|w| words(&choices, field, w)).unwrap_or_default());
        let id = format!("{}-{}", target.kind(), field.name);
        let label = match (target, field.name) {
            (Target::Start(..), "position") => "Stands at",
            (Target::Start(..), "facing") => "Faces",
            _ => field.label,
        };
        let tip = Tip::new(label, does(field));
        let tip = if field.name == "name" && !field.read_only { tip.key(Bound::Own("F2")) } else { tip };
        let row = Property { id: &id, tip, change, was: &old, value: &shown, ..Property::default() };
        let mut edit = Edit::None;
        let ui = self.ui;
        let hit = row.show(ui, |w, _| {
            edit = if field.read_only {
                let own = if field.ty == Ty::StringId { state.start_name(raw).unwrap_or("none") } else { shown.as_str() };
                field::note(ui, own);
                Edit::None
            } else {
                self.draw(target, field, &id, tip, &value, &shown, &choices, w, change)
            };
        });
        let copied = hit.copied.filter(|_| !field.read_only).and_then(|text| read(&choices, field, &text));
        if let Some(back) = was.filter(|_| hit.reset).or(copied) {
            edit = Edit::Set(back);
        }
        let fields = |v| vec![(field.name.to_owned(), v)];
        match edit {
            Edit::Set(v) if v != value => self.acts.push(EncounterAction::Set { target, fields: fields(v) }),
            Edit::Drag(v) if v != value => self.acts.push(EncounterAction::Gesture { target, fields: fields(v) }),
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, target: Target, field: &Field, id: &str, tip: Tip<'_>, value: &Val, shown: &str, choices: &Choices, w: f32, change: Change) -> Edit {
        let ui = self.ui;
        if let (Val::Int(v), false) = (value, choices.is_empty()) {
            let on = choices.iter().position(|(n, _)| n == v);
            let list: Vec<&str> = choices.iter().map(|(_, words)| words.as_str()).collect();
            // The palette index stays in the file. The reference carries the
            // full tag path even when a short name fits the inspector.
            if let Some(scenario) = self.scenario
                && let Some((palette, icon, class)) = match field.index {
                    Index::Characters => Some((self.state.now.characters.as_slice(), Icon::Encounter, "char")),
                    Index::Weapons => Some((scenario.block(BlockKind::Weapons).palette.as_slice(), Icon::Weapon, "weap")),
                    _ => None,
                }
                && let Ok(i) = usize::try_from(*v)
                && let Some(tag) = palette.get(i)
                && let Some(path) = scenario.tags.get(&tag.id).and_then(|info| info.name.as_deref())
            {
                let field = TagField { id, tip: tip.note(path), icon, path, class, missing: false, takes: &[class], width: w, change, off: None };
                let (hit, picked) = field.choose_named(ui, shown, &list, on.unwrap_or(list.len()));
                match hit {
                    Some(TagHit::Open) => *self.open_tag = Some(Ok(tag.id)),
                    Some(TagHit::Clear) => return Edit::Set(Val::Int(-1)),
                    Some(TagHit::Drop(path)) => {
                        if let Some(n) = palette.iter().position(|r| {
                            scenario.tags.get(&r.id).and_then(|info| info.name.as_deref()).is_some_and(|p| p.eq_ignore_ascii_case(&path))
                        }) {
                            return Edit::Set(Val::Int(n as i64));
                        }
                        *self.open_tag = Some(Err(format!("{path} is not in this level’s palette")));
                    }
                    _ => {}
                }
                return picked.map_or(Edit::None, |n| Edit::Set(Val::Int(choices[n].0)));
            }
            let mut combo = Combo::new(id, tip, shown, w).change(change);
            if let Some(icon) = icon(field.index) {
                combo = combo.icon(icon);
            }
            // The map names one it does not have.
            if on.is_none() {
                combo = combo.ink(t::ERROR);
            }
            return combo.choose(ui, &list, on.unwrap_or(list.len())).map_or(Edit::None, |n| Edit::Set(Val::Int(choices[n].0)));
        }
        let number = |x: &mut f32, step: f32, decimals: usize| Number::new(id, tip, w).step(step, decimals).unit(unit(field)).change(change).show(ui, x);
        match value {
            Val::Text(text) if field.name == "name" => self.name(target, id, tip, text, w, change),
            Val::Text(text) => self.text(target, id, tip, text, w, change),
            Val::Vec3(at) => {
                let mut to = *at;
                let at = Vector { id, tip, width: w, speed: 0.05, decimals: 2, unit: "", steers: false, change, off: None };
                if at.show(ui, &mut to).changed { Edit::Drag(Val::Vec3(to)) } else { Edit::None }
            }
            Val::Float(x) if field.ty == Ty::Angle => {
                let facing = field.name == "facing";
                let mut degrees = if facing { x.to_degrees().rem_euclid(360.0) } else { x.to_degrees() };
                let angle = Number::new(id, tip, w).step(0.5, if facing { 0 } else { 1 }).unit(unit(field)).change(change);
                if angle.show_meter(ui, &mut degrees, facing.then_some([0.0, 360.0])) {
                    Edit::Drag(Val::Float(degrees.to_radians()))
                } else {
                    Edit::None
                }
            }
            Val::Float(x) => {
                let mut to = *x;
                if number(&mut to, 0.05, 2) { Edit::Drag(Val::Float(to)) } else { Edit::None }
            }
            // All of its bits, which a dragged number would round off.
            Val::Int(bits) if field.ty == Ty::U32 => match self.text(target, id, tip, &format!("{bits:#x}"), w, change) {
                Edit::Set(Val::Text(text)) => hex(&text).map_or(Edit::None, |bits| Edit::Set(Val::Int(bits))),
                _ => Edit::None,
            },
            Val::Int(n) => {
                let mut to = *n as f32;
                let (least, most) = if field.ty == Ty::I16 { (-32768.0, 32767.0) } else { (0.0, 65535.0) };
                if number(&mut to, 0.05, 0) { Edit::Drag(Val::Int(to.round().clamp(least, most) as i64)) } else { Edit::None }
            }
        }
    }

    fn name(&mut self, target: Target, id: &str, tip: Tip<'_>, value: &str, w: f32, change: Change) -> Edit {
        let ui = self.ui;
        let existing = self.naming.take().filter(|draft| draft.of == target);
        let was_editing = existing.is_some();
        let mut draft = existing.unwrap_or_else(|| Draft::new(target, value).unfocused());
        let field = TextField::new(id, tip, "", w).change(change);
        match draft.show_checked(ui, field, |name| names::validate(self.state, target, name)) {
            Some(Some(name)) => Edit::Set(Val::Text(name)),
            Some(None) => Edit::None,
            None => {
                let f2 = rename::focused(ui);
                if f2 {
                    draft.focus();
                }
                if was_editing || ui.is_item_active() || f2 {
                    *self.naming = Some(draft);
                }
                Edit::None
            }
        }
    }

    /// A line of text, taken when it is left or Return is pressed.
    fn text(&mut self, target: Target, id: &str, tip: Tip<'_>, value: &str, w: f32, change: Change) -> Edit {
        let ui = self.ui;
        // One line is typed at a time, and it is the one with the keyboard.
        let typing = self.typed.take();
        let mut text = value.to_owned();
        let mine = typing.as_ref().is_some_and(|(of, row, _)| *of == target && row == id);
        if let Some((_, _, typed)) = typing.as_ref().filter(|_| mine) {
            text.clone_from(typed);
        }
        TextField::new(id, tip, "", w).change(change).show(ui, &mut text);
        if ui.is_item_active() {
            *self.typed = Some((target, id.to_owned(), text));
            return Edit::None;
        }
        if !mine {
            *self.typed = typing;
        }
        if ui.is_item_deactivated_after_edit() && text != value { Edit::Set(Val::Text(text)) } else { Edit::None }
    }

    /// The names `field` picks from. None for a number and for text.
    fn choices(&self, target: Target, field: &Field) -> Choices {
        let member = matches!(target, Target::Start(..));
        let none = match (field.index, member) {
            (Index::Characters | Index::Weapons, true) => "The squad's",
            (Index::Weapons, false) if field.name == "initial_weapon" => "The character's",
            _ => "None",
        };
        let list = |none: Option<&str>, names: &mut dyn Iterator<Item = &str>| -> Choices {
            let first = none.map(|words| (-1, words.to_owned()));
            first.into_iter().chain(names.enumerate().map(|(n, words)| (n as i64, words.to_owned()))).collect()
        };
        let of = |names: &[String]| list(Some(none), &mut names.iter().map(String::as_str));
        match (field.index, field.name) {
            (Index::Characters, _) => of(&self.names.characters),
            (Index::Weapons, _) => of(&self.names.weapons),
            (Index::Groups, _) => of(&self.names.groups),
            (Index::Zones, _) => of(&self.names.zones),
            (Index::Orders, _) => of(&self.names.orders),
            (Index::Areas, _) => {
                let Target::Position(z, _) = target else { return Vec::new() };
                let zone = &self.state.now.zones[z];
                (0..zone.areas.len()).map(|a| (a as i64, zone.area_name(a).unwrap_or_default())).collect()
            }
            (Index::None, "vehicle") => of(&self.names.vehicles),
            (Index::None, "team") => list(None, &mut TEAMS.into_iter()),
            (Index::None, "force_combat_status") => list(None, &mut COMBAT.into_iter()),
            (Index::None, _) => Vec::new(),
        }
    }
}

/// A value as the row and its mark say it.
fn words(choices: &Choices, field: &Field, value: &Val) -> String {
    match value {
        Val::Int(v) => match choices.iter().find(|(n, _)| n == v) {
            Some((_, words)) => words.clone(),
            None if field.ty == Ty::U32 => format!("{v:#x}"),
            None => v.to_string(),
        },
        Val::Float(x) if field.ty == Ty::Angle => format!("{:.1}{}", x.to_degrees(), unit(field)),
        Val::Float(x) => format!("{x:.2} {}", unit(field)).trim_end().to_owned(),
        Val::Vec3([x, y, z]) => format!("{x:.2}, {y:.2}, {z:.2}"),
        Val::Text(text) => text.clone(),
    }
}

/// What [`words`] wrote, for a value carried from another row.
fn read(choices: &Choices, field: &Field, text: &str) -> Option<Val> {
    if !choices.is_empty() {
        return choices.iter().find(|(_, words)| words == text).map(|(n, _)| Val::Int(*n));
    }
    let number = |text: &str| text.trim().trim_end_matches(unit(field)).trim().parse::<f32>().ok().filter(|x| x.is_finite());
    match field.ty {
        Ty::U32 => hex(text).map(Val::Int),
        Ty::I16 | Ty::U16 => text.trim().parse().ok().map(Val::Int),
        Ty::Angle => number(text).map(|x| Val::Float(x.to_radians())),
        Ty::F32 => number(text).map(Val::Float),
        Ty::Vec3 => {
            let axes: Vec<f32> = text.split(',').map(number).collect::<Option<_>>()?;
            axes.try_into().ok().map(Val::Vec3)
        }
        Ty::Name => Some(Val::Text(text.to_owned())),
        Ty::StringId => None,
    }
}

fn hex(text: &str) -> Option<i64> {
    let digits = text.trim();
    let digits = digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")).unwrap_or(digits);
    u32::from_str_radix(digits, 16).ok().map(i64::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(target: Target, name: &str) -> &'static Field {
        fields(target).iter().find(|f| f.name == name).unwrap()
    }

    #[test]
    fn a_value_carried_to_another_row_reads_back() {
        let squad = Target::Squad(0);
        let choices: Choices = vec![(-1, "None".into()), (0, "grunt".into())];
        for (choices, field, value) in [
            (&choices, field(squad, "character"), Val::Int(0)),
            (&Vec::new(), field(squad, "normal_count"), Val::Int(3)),
            (&Vec::new(), field(squad, "squad_flags"), Val::Int(0x8000_0001)),
            (&Vec::new(), field(squad, "delay"), Val::Float(1.5)),
            (&Vec::new(), field(Target::Start(0, 0), "position"), Val::Vec3([1.0, -2.5, 3.0])),
            (&Vec::new(), field(squad, "name"), Val::Text("hall".into())),
        ] {
            let text = words(choices, field, &value);
            assert_eq!(read(choices, field, &text), Some(value), "{}: {text}", field.name);
        }
        assert_eq!(read(&choices, field(squad, "character"), "hunter"), None, "one the map has none of");
    }

    #[test]
    fn a_row_says_what_a_field_is_and_not_its_numbers() {
        assert_eq!(does(field(Target::Squad(0), "initial_order")), "The order it starts with");
        assert!(!does(field(Target::Start(0, 0), "character")).contains("-1"));
    }
}
