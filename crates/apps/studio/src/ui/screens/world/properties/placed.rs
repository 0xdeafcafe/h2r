//! The rows of the placements that are selected: the fields they share,
//! edited together. One that is not as the map came says what it was and
//! goes back; several that do not agree say so, and a value typed goes to
//! them all.

use std::hash::{DefaultHasher, Hash, Hasher};

use dear_imgui_rs::Ui;
use forge_doc::games;
use map::TagId;
use scenario_edit::layout::{FieldDef, FieldType, ITEM_GROUPS, Role};
use scenario_edit::session::FieldEdit;
use scenario_edit::{BlockKind, Scenario, TagRef, Value};

use super::{Steps, area, shown};
use crate::app::game_setup::game_content::Listed;
use crate::app::own_tags::{OwnAction, Use, shared_of};
use crate::app::props as said;
use crate::app::{Action, App, Doc, tag_api};
#[cfg(feature = "native")]
use crate::play::Apply;
#[cfg(feature = "native")]
use crate::play::issues::Kind;
#[cfg(feature = "native")]
use crate::play::live_object;
#[cfg(feature = "native")]
use crate::play::pair::Request;
use crate::theme;
use crate::ui::appears_in::{AppearsIn, Ask, Draft, Thing};
#[cfg(feature = "native")]
use crate::ui::issue_marks;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::button::{self, Button, Tool};
use crate::ui::kit::flags::{self, Flag};
use crate::ui::kit::field::{Change, Combo, DIFFER, Number, Shown, TagField, TagHit, TextField};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::layout::{self, Area, Len, Stick};
#[cfg(feature = "native")]
use crate::ui::screens::world::other_games;
use crate::ui::screens::world::{items, land, links, parts};
use crate::ui::shell::Cx;
use crate::ui::tags::class;
use crate::viewport::modal::Kind as Run;

/// The fields of the four slots that name a thing's game types.
const SLOTS: [&str; 4] = ["game type 1", "game type 2", "game type 3", "game type 4"];

/// Which band a field is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    What,
    Place,
    Back,
    More,
}

fn part(kind: BlockKind, f: &FieldDef) -> Part {
    match (f.role, f.name) {
        (Role::Position | Role::Rotation | Role::Facing | Role::Scale, _) => Part::Place,
        (Role::PaletteIndex, _) | (_, "name index" | "team" | "item") => Part::What,
        (_, "type") if kind == BlockKind::NetgameEquipment => Part::What,
        (_, "type" | "identifier" | "flags") if kind == BlockKind::NetgameFlags => Part::What,
        (_, "respawn time" | "abandon limit" | "respawn mode") => Part::Back,
        _ if f.ty == FieldType::TagRef => Part::What,
        _ => Part::More,
    }
}

/// What a field is called here, where that is not what its block calls it.
fn name(kind: BlockKind, f: &FieldDef, flag: Option<i64>) -> String {
    let own = match (f.role, f.name) {
        (Role::Rotation, _) => "Turn",
        (Role::Facing, _) => "Faces",
        (Role::Scale, _) => "Size",
        (_, "respawn time") => "After",
        (_, "respawn mode") => "Counting from",
        (_, "abandon limit") => "Left alone",
        (_, "type") if kind == BlockKind::NetgameEquipment => "Counts as",
        (_, "item") if kind == BlockKind::NetgameEquipment => "Gives",
        (_, "power group") => "Power",
        (_, "position group") => "Opens with",
        (_, "volume type") => "Heard in",
        (_, "light type") => "Shape",
        (_, "lightmap type") => "Lights",
        _ => return said::label(kind, f, flag),
    };
    own.to_owned()
}

/// What a field does, for its tooltip.
fn does(kind: BlockKind, f: &FieldDef, flag: Option<i64>) -> String {
    let own = match (f.role, f.name) {
        (Role::Position, _) => "Where it stands, in world units",
        (Role::Rotation, _) => "How far it rolls, pitches and turns, in degrees",
        (Role::Facing, _) => "Which way it faces: degrees from X towards Y",
        (Role::Scale, _) => "How big it is, against how it was made",
        (_, "type") if kind == BlockKind::NetgameEquipment => "Which settings of the game type apply to this item",
        (_, "respawn time") => "How long until it comes back. 0 uses the time in its collection",
        (_, "respawn mode") => "What starts the countdown until it comes back",
        (_, "abandon limit") => "How long it lies away from its place before it goes back",
        (_, "power group" | "position group") => "The machine group that works it: one switch can work several things",
        (_, "name index") => "What the level's scripts call it",
        (_, "device flags" | "control flags" | "machine flags") => "How it starts, and what can work it",
        (_, "lightmap type") => "What it lights: what moves, the level's baked light, or both",
        _ => {
            // Its last line is where the field is in the file.
            let help = said::help(kind, f, flag);
            return help.split_once('\n').map(|(does, _)| does.to_owned()).unwrap_or_else(|| "A setting of this kind of thing, as the level file has it".to_owned());
        }
    };
    own.to_owned()
}

fn unit(f: &FieldDef) -> &'static str {
    match said::unit(f) {
        "s" => "seconds",
        "wu" => "units",
        _ if f.name.ends_with("distance") => "units",
        _ if is_angle(f) => "\u{b0}",
        other => other,
    }
}

/// The degrees shown for an angle in radians, in (-180, 180].
fn degrees(rad: f32) -> f32 {
    let d = rad.to_degrees() % 360.0;
    if d > 180.0 {
        d - 360.0
    } else if d <= -180.0 {
        d + 360.0
    } else {
        d
    }
}

/// A turn is stored as Rz(yaw) · Ry(-pitch) · Rx(roll): which number of the
/// field the axis is, and which way it goes.
fn axis_component(turn: bool, axis: usize) -> (usize, f32) {
    if turn { [(2, 1.0), (1, -1.0), (0, 1.0)][axis] } else { (axis, 1.0) }
}

/// Changes with one key are one step to undo: a drag of a field of these.
pub(super) fn merge_key(selection: &[(BlockKind, usize)], field: &str) -> u64 {
    let mut h = DefaultHasher::new();
    ("studio-placed", selection, field).hash(&mut h);
    h.finish()
}

/// An angle in radians that no role says is one.
fn is_angle(f: &FieldDef) -> bool {
    f.ty == FieldType::F32 && (f.name.ends_with("cone angle") || f.name == "field of view")
}

fn bits(f: &FieldDef) -> bool {
    (f.ty == FieldType::U32 && f.name.contains("flags")) || f.name == "light flags"
}

const fn flag(bit: u32, name: &'static str, does: &'static str) -> Flag<'static> {
    Flag { bit, name, does }
}

fn named_bits(f: &FieldDef) -> &'static [Flag<'static>] {
    const DEVICE: &[Flag<'static>] = &[
        flag(0, "Starts open", "It is open when the level starts"),
        flag(1, "Starts off", "It has no power when the level starts"),
        flag(2, "Changes once", "It opens or shuts one time and stays"),
        flag(3, "Runs backwards", "Its open and its shut are the other way round"),
        flag(4, "Not by hand", "Nobody can work it from any side"),
    ];
    const CONTROL: &[Flag<'static>] = &[flag(0, "From both sides", "It can be pressed from behind too")];
    const LIGHT: &[Flag<'static>] =
        &[flag(0, "Its own shape", "The shape below, not the one its tag has"), flag(2, "Cinematics only", "It is lit only while a scene plays")];
    match f.name {
        "device flags" => DEVICE,
        "control flags" => CONTROL,
        "light flags" => LIGHT,
        _ => &[],
    }
}

/// What a row asks for once the frame is drawn.
#[derive(Default)]
struct Asked {
    /// A field, its new value and whose undo step it is part of.
    edits: Vec<(&'static str, FieldEdit, &'static str)>,
    actions: Vec<Action>,
    #[cfg(feature = "native")]
    fix: Option<Apply>,
    /// **Put it back** beside Moved.
    #[cfg(feature = "native")]
    put_back: Option<Request>,
    say: Option<String>,
    /// **Steer in 3D** was pressed.
    steer: bool,
    rename: Option<String>,
    ground: Option<bool>,
    link: Option<links::End>,
}

struct Sheet<'a> {
    ui: &'a Ui,
    app: &'a App,
    scenario: &'a Scenario,
    all: &'a [(BlockKind, usize)],
    kind: BlockKind,
    index: usize,
    asked: Asked,
    raw: bool,
    item_find: String,
    /// Every game type, under the kind it plays with.
    listed: &'a [Listed],
    appears: Draft,
}

/// The values a field picks from, each with its words.
type Choices = Vec<(i64, String)>;

impl Sheet<'_> {
    /// What the map came with, in words, when one of them is not that now.
    fn was(&self, f: &FieldDef, values: &[Value]) -> Option<String> {
        let mut first = None;
        let mut changed = false;
        for (&(k, i), now) in self.all.iter().zip(values) {
            let Some(was) = self.scenario.shipped(k, i, f.name) else { continue };
            changed |= was != *now;
            first.get_or_insert(was);
        }
        let was = first.filter(|_| changed)?;
        Some(if self.all.len() > 1 { "each its own".to_owned() } else { self.words(f, was) })
    }

    /// A value as the row says it, and as the mark carries it to another.
    fn words(&self, f: &FieldDef, v: Value) -> String {
        match (f.role, v) {
            (Role::Rotation, Value::Vec3(r)) => {
                let shown: [f32; 3] = std::array::from_fn(|axis| {
                    let (k, sign) = axis_component(true, axis);
                    degrees(sign * r[k])
                });
                said::vector_text(shown)
            }
            (_, Value::Vec3(p)) => said::vector_text(p),
            (Role::Facing, Value::Float(x)) => format!("{:.1}", degrees(x)),
            (Role::Scale, Value::Float(x)) => format!("{}", if x == 0.0 { 1.0 } else { x }),
            (_, Value::Float(x)) if is_angle(f) => format!("{:.1}", x.to_degrees()),
            (_, Value::Float(x)) => format!("{x}"),
            (_, Value::Tag(r)) => self.tag_words(r),
            (_, Value::Int(x)) if said::is_byte_angle(f) => format!("{:.1}", said::byte_degrees(f, x)),
            (_, Value::Int(x)) => match self.choices(f).into_iter().find(|(v, _)| *v == x) {
                Some((_, words)) => words,
                None if !self.raw && f.name == "respawn mode" => "Never".to_owned(),
                None => x.to_string(),
            },
        }
    }

    /// Words of another row's mark, or typed ones, as a value of `f`.
    fn read(&self, f: &FieldDef, words: &str) -> Option<Value> {
        let number = || words.trim().parse::<f32>().ok().filter(|x| x.is_finite());
        match (f.role, f.ty) {
            (Role::Rotation, _) => {
                let shown = said::parse_vector(words)?;
                let mut v = [0.0; 3];
                for (axis, x) in shown.into_iter().enumerate() {
                    let (k, sign) = axis_component(true, axis);
                    v[k] = sign * x.to_radians();
                }
                Some(Value::Vec3(v))
            }
            (_, FieldType::Vec3) => said::parse_vector(words).map(Value::Vec3),
            (Role::Facing, _) => number().map(|x| Value::Float(x.to_radians())),
            (_, FieldType::F32) if is_angle(f) => number().map(|x| Value::Float(x.to_radians())),
            (_, FieldType::F32) => number().map(Value::Float),
            (_, FieldType::TagRef) => self.tags().into_iter().find(|(_, w)| w == words).map(|(r, _)| Value::Tag(r)),
            _ if said::is_byte_angle(f) => number().map(|x| Value::Int(said::degrees_byte(f, x))),
            _ => {
                let choices = self.choices(f);
                match choices.iter().find(|(_, w)| w == words) {
                    Some((v, _)) => Some(Value::Int(*v)),
                    None if choices.is_empty() => words.trim().parse().ok().map(Value::Int),
                    None => None,
                }
            }
        }
    }

    fn tag_words(&self, r: TagRef) -> String {
        if r.is_none() { "None".to_owned() } else { tag_api::path_name(self.scenario.tag_name(r.id).unwrap_or(""), r.group) }
    }

    /// What an item can be: every tag of the level that can be put down.
    /// Two of one name say their class too.
    fn tags(&self) -> Vec<(TagRef, String)> {
        let tags = self.scenario.tags.iter().filter(|(_, tag)| ITEM_GROUPS.contains(&tag.group.0));
        let mut list: Vec<(TagRef, String)> = tags
            .map(|(&id, tag)| {
                let r = TagRef { group: tag.group, id };
                (r, self.tag_words(r))
            })
            .collect();
        list.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.id.0.cmp(&b.0.id.0)));
        let names: Vec<String> = list.iter().map(|(_, words)| words.clone()).collect();
        for (n, (r, words)) in list.iter_mut().enumerate() {
            let twin = |at: Option<usize>| at.and_then(|at| names.get(at)).is_some_and(|other| *other == names[n]);
            if twin(n.checked_sub(1)) || twin(Some(n + 1)) {
                words.push_str(&format!(" ({})", crate::app::kinds::group_id(r.group)));
            }
        }
        list
    }

    /// The names a number of the file stands for. None for a plain one.
    fn choices(&self, f: &FieldDef) -> Choices {
        let named = |list: &[&str]| list.iter().enumerate().map(|(n, words)| (n as i64, (*words).to_owned())).collect();
        let flags = self.kind == BlockKind::NetgameFlags;
        match f.name {
            _ if f.role == Role::PaletteIndex => {
                let palette = &self.scenario.block(self.kind).palette;
                let none = std::iter::once((-1, "None".to_owned()));
                none.chain(palette.iter().enumerate().map(|(i, r)| (i as i64, self.tag_words(*r)))).collect()
            }
            "team" => said::team_choices(self.kind).into_iter().map(|team| (team, said::team_name(team))).collect(),
            "type" if !self.raw && self.kind == BlockKind::NetgameEquipment => named(&items::CLASSES),
            "respawn mode" if !self.raw => named(&["When it is taken", "When it is left", "Never"]),
            "type" if flags => said::FLAG_TYPES.map(|ty| (ty, said::flag_type_label(ty))).collect(),
            "flags" if flags => said::FLAG_RULES.map(|v| (v, said::flag_rules_label(v))).collect(),
            "power group" | "position group" => {
                let groups = self.scenario.block(BlockKind::DeviceGroups).len();
                let none = std::iter::once((-1, "None".to_owned()));
                none.chain((0..groups).map(|i| (i as i64, parts::called(self.app, BlockKind::DeviceGroups, i).0))).collect()
            }
            "volume type" => named(&["A ball", "A cylinder"]),
            "light type" => named(&["Ball", "Straight beam", "Projected", "Pyramid"]),
            "lightmap type" => named(&["What its tag says", "Only what moves", "What moves and the level", "Only the level"]),
            _ => Vec::new(),
        }
    }

    fn set(&mut self, f: &'static FieldDef, v: Value) {
        self.asked.edits.push((f.name, FieldEdit::Set(v), f.name));
    }

    fn open(&mut self, tag: TagId) {
        self.asked.actions.push(Action::OpenDoc(Doc::Tag(tag)));
    }

    fn row(&mut self, f: &'static FieldDef) {
        let ui = self.ui;
        let values = self.app.session.selection_values(f.name);
        let Some(&first) = values.first() else { return };
        let differ = values.iter().any(|v| *v != first);
        let flag = (self.kind == BlockKind::NetgameFlags).then(|| self.scenario.get(self.kind, self.index, "type").ok().and_then(Value::as_int)).flatten();
        let prefix = if self.raw { "placed-raw" } else { "placed" };
        let id = format!("{prefix}-{}", f.name.replace(' ', "-"));
        let name = if self.raw { said::label(self.kind, f, flag) } else { name(self.kind, f, flag) };
        let help = does(self.kind, f, flag);
        let tip = Tip::new(&name, &help);
        if f.name == "name index" {
            let called = |(k, i)| tag_api::placement_name(self.scenario, k, i);
            let own = called((self.kind, self.index));
            let words = if self.all.iter().any(|e| called(*e) != own) { DIFFER } else { own.unwrap_or("None") };
            shown(ui, &id, tip, words);
            return;
        }
        let was = self.was(f, &values);
        let change = if was.is_some() { Change::Everywhere } else { Change::None };
        let words = if differ { DIFFER.to_owned() } else { self.words(f, first) };
        let off = (!f.editable).then_some("Nothing in the game reads a change of it");
        let note = if differ && bits(f) { DIFFER } else { "" };
        let row = Property { id: &id, tip, change, was: was.as_deref().unwrap_or_default(), note, value: &words, off, ..Property::default() };
        let hit = row.show(ui, |w, _| {
            let _off = crate::ui::kit::touch::disabled::off(ui, off);
            self.field(f, first, &values, &Look { id: &id, tip, words: &words, differ, change, w });
        });
        if hit.reset {
            let key = merge_key(self.all, &format!("reset-{}", f.name));
            for &(block, index) in self.all {
                if let Some(value) = self.scenario.shipped(block, index, f.name) {
                    self.asked.actions.push(Action::SetField { block, index, field: f.name.to_owned(), value, merge: Some(key) });
                }
            }
        } else if let Some(value) = hit.copied.filter(|_| f.editable).and_then(|words| self.read(f, &words)) {
            self.set(f, value);
        }
        #[cfg(feature = "native")]
        self.problems(f);
    }

    /// What the running game says is wrong with the field.
    #[cfg(feature = "native")]
    fn problems(&mut self, f: &FieldDef) {
        let ui = self.ui;
        for &(k, i) in self.all {
            for issue in issue_marks::issues(self.app).placement_field(k, i, f.name) {
                if !matches!(issue.kind, Kind::Refused | Kind::Mismatch) {
                    continue;
                }
                parts::lines(ui, Icon::Warning, t::WARN, &issue.text);
                let Some(at) = issue.at.filter(|_| issue.kind == Kind::Mismatch) else { continue };
                land::action_row(ui, |w, buttons| {
                    let half = halves(w, 2);
                    if buttons.show(Button::new(&format!("take-{at:x}"), "Take the game's", "Keeps the value the game has now").width(half)) {
                        self.asked.fix = Some(Apply::Take(at));
                    }
                    if buttons.show(Button::new(&format!("overwrite-{at:x}"), "Send it again", "Writes this value over the game's").width(half)) {
                        self.asked.fix = Some(Apply::Overwrite(at));
                    }
                });
            }
        }
    }

    fn field(&mut self, f: &'static FieldDef, first: Value, values: &[Value], look: &Look<'_>) {
        let ui = self.ui;
        let number = |step: f32, decimals: usize| Number::new(look.id, look.tip, look.w).step(step, decimals).unit(unit(f)).change(look.change).differs(look.differ);
        match (f.role, first) {
            (Role::Rotation, Value::Vec3(v)) if !self.raw && items::named(self.kind)
                && values.iter().all(|value| value.as_vec3().is_some_and(|p| p[1] == 0.0 && p[2] == 0.0)) =>
            {
                let mut yaw = v[0].to_degrees().rem_euclid(360.0);
                if Number::new(&format!("{}-2", look.id), look.tip, look.w).step(0.5, 0).unit("°")
                    .change(look.change).differs(look.differ).show_meter(ui, &mut yaw, Some([0.0, 360.0]))
                {
                    self.asked.edits.push((f.name, FieldEdit::Component(0, yaw.to_radians()), f.name));
                }
            }
            (_, Value::Vec3(v)) => self.axes(f, v, values, look),
            (_, Value::Tag(r)) if self.kind == BlockKind::NetgameEquipment && !self.raw => self.item(f, look, r),
            (_, Value::Tag(r)) => {
                let tags = self.tags();
                let words: Vec<&str> = std::iter::once("None").chain(tags.iter().map(|(_, words)| words.as_str())).collect();
                let on = if r.is_none() { Some(0) } else { tags.iter().position(|(o, _)| *o == r).map(|n| n + 1) };
                if let Some(n) = self.reference(look, class::icon(r.group), &words, on, Some(r)) {
                    let to = n.checked_sub(1).map_or(TagRef::NONE, |n| tags[n].0);
                    self.set(f, Value::Tag(to));
                }
            }
            (Role::PaletteIndex, Value::Int(x)) => {
                let choices = self.choices(f);
                let words: Vec<&str> = choices.iter().map(|(_, words)| words.as_str()).collect();
                let on = choices.iter().position(|(v, _)| *v == x);
                let palette = &self.scenario.block(self.kind).palette;
                let tag = usize::try_from(x).ok().and_then(|i| palette.get(i)).copied();
                let icon = tag.or(palette.first().copied()).map_or(Icon::Crate, |r| class::icon(r.group));
                if let Some(n) = self.reference(look, icon, &words, on, tag) {
                    self.set(f, Value::Int(choices[n].0));
                }
            }
            (Role::Facing, Value::Float(x)) => {
                let mut to = degrees(x);
                if number(0.5, 1).show(ui, &mut to) {
                    self.set(f, Value::Float(to.to_radians()));
                }
            }
            (Role::Scale, Value::Float(x)) => {
                let mut to = if x == 0.0 { 1.0 } else { x };
                if number(0.01, 2).show(ui, &mut to) {
                    self.set(f, Value::Float(to.clamp(0.01, 100.0)));
                }
            }
            (_, Value::Float(x)) if is_angle(f) => {
                let mut to = x.to_degrees();
                if number(0.5, 1).show(ui, &mut to) {
                    self.set(f, Value::Float(to.to_radians()));
                }
            }
            (_, Value::Float(x)) => {
                let mut to = x;
                if number(0.05, 2).show(ui, &mut to) {
                    self.set(f, Value::Float(to));
                }
            }
            (_, Value::Int(x)) if bits(f) => {
                let mut now = x as u32;
                let was = (self.all.len() == 1).then(|| self.scenario.shipped(self.kind, self.index, f.name)).flatten().and_then(Value::as_int);
                if flags::flags(ui, look.id, &mut now, was.map(|x| x as u32), named_bits(f), look.w, None, None) {
                    let turned = now ^ x as u32;
                    let edits = (0..32).filter(|bit| turned & 1 << bit != 0).map(|bit| (f.name, FieldEdit::Bit(bit, now & 1 << bit != 0), f.name));
                    self.asked.edits.extend(edits);
                }
            }
            (_, Value::Int(x)) if said::is_byte_angle(f) => {
                let mut to = said::byte_degrees(f, x);
                if number(1.0, 1).show(ui, &mut to) {
                    self.set(f, Value::Int(said::degrees_byte(f, to)));
                }
            }
            (_, Value::Int(x)) => {
                let choices = self.choices(f);
                if choices.is_empty() {
                    let mut to = x as f32;
                    let meter = matches!(f.name, "respawn time" | "abandon limit").then_some([0.0, 120.0]);
                    if number(if meter.is_some() { 1.0 } else { 0.05 }, 0).show_meter(ui, &mut to, meter) {
                        let (least, most) = match f.ty {
                            FieldType::U8 => (0.0, 255.0),
                            FieldType::I16 => (-32768.0, 32767.0),
                            _ => (0.0, 65535.0),
                        };
                        self.set(f, Value::Int(to.round().clamp(least, most) as i64));
                    }
                    return;
                }
                let on = choices.iter().position(|(v, _)| *v == x).filter(|_| !look.differ);
                let words: Vec<&str> = choices.iter().map(|(_, words)| words.as_str()).collect();
                if let Some(n) = Combo::new(look.id, look.tip, look.words, look.w).change(look.change).choose(ui, &words, on.unwrap_or(usize::MAX)) {
                    self.set(f, Value::Int(choices[n].0));
                }
            }
        }
    }

    fn item(&mut self, f: &'static FieldDef, look: &Look<'_>, r: TagRef) {
        let ui = self.ui;
        let path = self.scenario.tag_name(r.id);
        let class = crate::app::kinds::group_id(r.group);
        let takes: Vec<_> = ITEM_GROUPS.iter().filter_map(|g| std::str::from_utf8(g).ok()).collect();
        let field = TagField {
            id: look.id, tip: look.tip, icon: items::Kind::of(self.scenario, self.index).icon(),
            path: if look.differ { DIFFER } else if r.is_none() { "" } else { path.unwrap_or(look.words) }, class: &class,
            missing: !r.is_none() && path.is_none() && !look.differ, takes: &takes,
            width: look.w, change: look.change, off: None,
        };
        let list = "##placed-item-list";
        match field.show_named(ui, look.words) {
            Some(TagHit::Open) if !look.differ => self.open(r.id),
            Some(TagHit::Clear) => self.set(f, Value::Tag(TagRef::NONE)),
            Some(TagHit::Pick) => {
                self.item_find.clear();
                menu::open_below(ui, list, false);
            }
            Some(TagHit::Drop(path)) => {
                let mut matches = self.tags().into_iter().filter(|(tag, _)| {
                    self.scenario.tag_name(tag.id).is_some_and(|p| p.eq_ignore_ascii_case(&path))
                });
                match (matches.next(), matches.next()) {
                    (Some((tag, _)), None) => self.set(f, Value::Tag(tag)),
                    _ => self.asked.say = Some("Choose the item from this level with Find".to_owned()),
                }
            }
            _ => {}
        }
        let Some(_menu) = menu::popup(ui, list) else { return };
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        let width = size::DIALOG_PREVIEW;
        crate::ui::kit::field::search(ui, "placed-item-find", Tip::new("Find", "Finds a collection or item by name"), "Find", &mut self.item_find, width);
        let query = self.item_find.trim().to_lowercase();
        let tags: Vec<_> = self.tags().into_iter().filter(|(tag, name)| {
            name.to_lowercase().contains(&query) || self.scenario.tag_name(tag.id).is_some_and(|p| p.to_lowercase().contains(&query))
        }).collect();
        let height = size::dialog_row() * tags.len().clamp(1, 14) as f32;
        let mut picked = None;
        Area::here(ui, [width, height]).scroll(ui, "##placed-item-choices", |col| col.put(|_| {
            if tags.is_empty() {
                menu::group(ui, "None by that name");
            }
            for (tag, name) in tags {
                let path = self.scenario.tag_name(tag.id).unwrap_or_default();
                if MenuRow::new(&format!("placed-item-{:x}", tag.id.0), &name).icon(class::icon(tag.group))
                    .does(path).check(tag == r && !look.differ).show(ui)
                {
                    picked = Some(tag);
                }
            }
        }));
        if let Some(tag) = picked {
            ui.close_current_popup();
            self.set(f, Value::Tag(tag));
        }
    }

    /// A list of tags, and the way to the one it says.
    fn reference(&mut self, look: &Look<'_>, icon: Icon, words: &[&str], on: Option<usize>, tag: Option<TagRef>) -> Option<usize> {
        let ui = self.ui;
        crate::ui::kit::bar::action_group_spaced(ui, 0.0, |row| {
            let field_w = (look.w - size::field()).max(1.0);
            let mut combo = Combo::new(look.id, look.tip, look.words, field_w).icon(icon).change(look.change);
            // The level names one it does not have.
            if on.is_none() && !look.differ {
                combo = combo.ink(t::ERROR);
            }
            let picked = row.item(field_w, |ui| combo.choose(ui, words, on.filter(|_| !look.differ).unwrap_or(usize::MAX)));
            let target = tag.filter(|r| !look.differ && !r.is_none() && self.scenario.tags.contains_key(&r.id));
            let off = target.is_none().then_some(if look.differ { "They do not have the same one" } else { "It names no tag of this level" });
            if row.item(size::field(), |ui| Tool::new(&format!("{}-open", look.id), Icon::FolderOpen, "Open", "Opens the tag in a tab").side(size::field()).off(off).show(ui))
                && let Some(r) = target
            {
                self.open(r.id);
            }
            picked
        })
    }

    /// A place, or a turn in degrees, a number to an axis. Each axis goes to
    /// all of them by itself.
    fn axes(&mut self, f: &'static FieldDef, v: [f32; 3], values: &[Value], look: &Look<'_>) {
        let ui = self.ui;
        let turn = f.role == Role::Rotation;
        let axes = if turn { ["roll", "pitch", "yaw"] } else { ["X", "Y", "Z"] };
        layout::across(ui, [look.w, size::field()], &[Len::REST; 3], space::icon(), |axis, cell| {
            let letter = axes[axis];
            let (k, sign) = axis_component(turn, axis);
            let differs = values.iter().any(|o| o.as_vec3().is_some_and(|o| o[k] != v[k]));
            let name = format!("{} {letter}", look.tip.name);
            let mut to = if turn { degrees(sign * v[k]) } else { v[k] };
            let (step, decimals) = if turn { (0.5, 1) } else { (0.05, 2) };
            let number = Number::new(&format!("{}-{axis}", look.id), Tip { name: &name, ..look.tip }, cell.width())
                .step(step, decimals)
                .change(look.change)
                .differs(differs)
                .show(ui, &mut to);
            if number {
                let to = if turn { sign * to.to_radians() } else { to };
                self.asked.edits.push((f.name, FieldEdit::Component(k, to), f.name));
            }
            cell.stick(Stick::Left, [theme::AXIS_EDGE, cell.height()]).paint(theme::AXES[axis]);
        });
    }

    /// **Appears in**: the kinds of game it is there for. False when its
    /// slots say something that is not one: they are then numbers.
    fn games(&mut self, open: &mut bool) -> bool {
        let ui = self.ui;
        let slots = |(k, i): (BlockKind, usize)| {
            let slots: Option<Vec<i16>> = SLOTS.iter().map(|name| self.scenario.get(k, i, name).ok()?.as_int()?.try_into().ok()).collect();
            games::decode(&slots?)
        };
        let Some(sets) = self.all.iter().map(|e| slots(*e)).collect::<Option<Vec<_>>>() else { return false };
        let Some(&set) = sets.first() else { return false };
        let mut selection = DefaultHasher::new();
        (self.app.session.world_rev(), self.all).hash(&mut selection);
        let band = AppearsIn {
            id: "placed-games",
            thing: Thing::Item,
            selection: selection.finish(),
            set,
            differ: sets.iter().any(|s| *s != set),
            games: self.listed,
        };
        form::band(ui, "placed-games-band", "Appears in", &band.note(), open);
        match open.then(|| band.body(ui, &mut self.appears)).flatten() {
            Some(Ask::Set(set)) => match games::encode(set) {
                Ok(slots) => {
                    let edits = SLOTS.into_iter().zip(slots).map(|(name, slot)| (name, FieldEdit::Set(Value::Int(slot.into())), "game types"));
                    self.asked.edits.extend(edits);
                }
                Err(why) => self.asked.say = Some(why.to_string()),
            },
            Some(Ask::Open(page)) => self.asked.actions.push(Action::Go(crate::app::shell::Dest::Key(page))),
            None => {}
        }
        true
    }

    /// The flags that go with this one, and a number none has.
    fn flag_group(&mut self) {
        let ui = self.ui;
        let int = |field| self.scenario.get(self.kind, self.index, field).ok().and_then(Value::as_int);
        let group = self.scenario.flag_group(self.index);
        let next = self.scenario.next_free_identifier(int("type").unwrap_or(-1));
        land::action_row(ui, |w, buttons| {
            let half = halves(w, 2);
            let words = format!("Select all {}", group.len());
            let off = (group.len() < 2).then_some("It is the only one of its number and type");
            if buttons.show(Button::new("placed-group", &words, "Selects every flag with this number and type").width(half).off(off)) {
                self.asked.actions.push(Action::SelectMany(group.iter().map(|&i| (self.kind, i)).collect()));
            }
            let off = (int("identifier") == Some(next)).then_some("It has the first number that is free");
            if buttons.show(Button::new("placed-free", &format!("Take number {next}"), "Gives it the first number no flag of its type has").width(half).off(off)) {
                self.asked.edits.push(("identifier", FieldEdit::Set(Value::Int(next)), "identifier"));
            }
        });
    }

    /// The ways to the ones of its kind before and after it.
    fn beside(&mut self, kind: BlockKind, index: usize) {
        let ui = self.ui;
        let around = said::neighbours(self.scenario.block(kind).len(), index);
        let off = around.is_none().then_some("It is the only one of its kind");
        let back = MenuRow::from_label("The one before##placed-previous").icon(Icon::Back).does("Selects the one of its kind before it, and goes there").off(off).show(ui);
        let on = MenuRow::from_label("The next one##placed-next").icon(Icon::Forward).does("Selects the next one of its kind, and goes there").off(off).show(ui);
        if let Some((before, after)) = around.filter(|_| back || on) {
            let to = if back { before } else { after };
            self.asked.actions.extend([Action::Select(Some((kind, to))), Action::FocusSelected]);
        }
    }

    fn tools(&mut self) {
        use crate::app::shortcuts::Command;
        let ui = self.ui;
        if ui.is_item_clicked_with_button(dear_imgui_rs::MouseButton::Right) {
            menu::open_here(ui, "##placement-actions");
        }
        if Tool::new("placed-tools", Icon::More, "Placement", "Go to, move or delete the selection").side(size::field()).show(ui) {
            menu::open_below(ui, "##placement-actions", false);
        }
        let Some(_menu) = menu::popup(ui, "##placement-actions") else { return };
        if MenuRow::from_label("Go to it###placed-go").icon(Icon::Target).does("Brings it to the middle of the picture")
            .key(Bound::Shell(Command::Frame)).show(ui)
        {
            self.asked.actions.push(Action::FocusSelected);
        }
        if let &[(kind, index)] = self.all {
            self.beside(kind, index);
        }
        if self.app.session.shared_fields().iter().any(|f| f.role == Role::Position) {
            menu::rule(ui);
            if MenuRow::from_label("Drop###placed-drop").icon(Icon::Drop).does("Lowers it onto the ground under it")
                .key(Bound::Shell(Command::SnapToGround)).show(ui)
            {
                self.asked.actions.push(crate::ui::snap_to_ground_action(self.app));
            }
            if MenuRow::from_label("Face me###placed-face").icon(Icon::Rotate).does("Turns it towards where you look from").show(ui) {
                self.asked.actions.push(Action::FacePoint(None));
            }
            let off = self.app.session.selected_transform().is_none().then_some("It has no place of its own");
            let does = "Goes to it, and you fly it through the level: W A S D, Q and E, or a controller. Return keeps it, Escape goes back";
            self.asked.steer |= MenuRow::from_label("Steer in 3D###placed-steer").icon(Icon::Steer).does(does).off(off).show(ui);
        }
        menu::rule(ui);
        self.own();
        let delete = MenuRow::from_label("Delete###placed-delete").icon(Icon::Delete).does("Takes it out of the level").key(Bound::Shell(Command::Delete));
        if delete.off(self.app.session.remove_selection_refusal()).show(ui) {
            self.asked.actions.push(Action::Delete);
        }
    }

    /// **Only here**: a copy of the tag for what is selected, or the shared
    /// tag again (docs/apps/studio/click-to-edit.md).
    fn own(&mut self) {
        let tags_of = |(block, index): (BlockKind, usize)| self.scenario.placed_tags(block, index);
        let named = tags_of((self.kind, self.index));
        // What names several tags has them given a copy each from their own
        // pages, where it is seen which.
        let [tag] = named.as_slice() else { return };
        let refusal = self.app.own_refusal();
        let same = self.all.iter().all(|one| tags_of(*one).as_slice() == [*tag]);
        let off = refusal.as_deref().or((!same).then_some("They are not all the same thing: give one of them a copy at a time"));
        let shared = shared_of(&self.app.tags, tag.id).is_some();
        let (id, words, icon, does) = if shared {
            ("placed-share", "Back to shared", Icon::Undo, "Gives it the tag the others of its kind have, and drops its copy and what was changed of it")
        } else {
            ("placed-own", "Only here", Icon::Pin, "Gives it a copy of its tag to change, so the others of its kind stay as they are")
        };
        if MenuRow::from_label(&format!("{words}###{id}")).icon(icon).does(does).off(off).show(self.ui) {
            let here = self.all.iter().map(|&(block, index)| Use::Placed { block, index }).collect();
            self.asked.actions.push(Action::Own(if shared { OwnAction::Share(tag.id) } else { OwnAction::Make { tag: tag.id, here: Some(here) } }));
        }
    }
}

/// How a field is drawn, whatever it holds.
struct Look<'a> {
    id: &'a str,
    tip: Tip<'a>,
    words: &'a str,
    differ: bool,
    change: Change,
    w: f32,
}

/// The width of one of `n` buttons side by side in `w`.
pub(super) fn halves(w: f32, n: usize) -> f32 {
    let n = n.max(1) as f32;
    ((w - (n - 1.0) * space::word()) / n).floor().max(1.0)
}

/// What the pane is called for the selection, and what it is.
fn head(app: &App, scenario: &Scenario, all: &[(BlockKind, usize)]) -> (String, String) {
    if let &[(kind, index)] = all {
        if items::named(kind) {
            return parts::called(app, kind, index);
        }
        let label = scenario.block(kind).def.label;
        return (said::title(scenario, kind, index).name, format!("{label} {index}"));
    }
    let mut kinds: Vec<BlockKind> = all.iter().map(|e| e.0).collect();
    kinds.sort();
    kinds.dedup();
    let what = if let [kind] = kinds.as_slice() { scenario.block(*kind).def.label.to_owned() } else { format!("{} kinds", kinds.len()) };
    (format!("{} things", all.len()), what)
}

pub(super) struct Placed {
    open: [bool; 8],
    pub(super) find: String,
    item_find: String,
    links_open: bool,
    /// Kinds of game ticked that the thing cannot be kept with yet.
    appears: Draft,
    steps: Steps,
}

impl Default for Placed {
    fn default() -> Self {
        let mut open = [true; 8];
        open[3] = false;
        Self { open, find: String::new(), item_find: String::new(), links_open: true, appears: Draft::default(), steps: Steps::default() }
    }
}

/// Whether the open level is one the game types are played on.
fn multiplayer(app: &App) -> bool {
    app.session.cache_type() == Some(map::CacheType::Multiplayer)
}

impl Placed {
    pub(super) fn snapshot(ui: &Ui, app: &App) -> super::Snapshot {
        let all = app.session.selection();
        let mut out = super::Snapshot::default();
        let (Some(&(kind, index)), Some(scenario)) = (all.first(), app.session.scenario()) else { return out };
        let sheet = Sheet { ui, app, scenario, all: &all, kind, index, raw: false, item_find: String::new(), listed: &[], appears: Draft::default(), asked: Asked::default() };
        let (title, note) = head(app, scenario, &all);
        out.add("Name", title);
        out.add("Kind", note);
        if all.len() == 1 {
            for link in links::read(app, links::End::Placement((kind, index)), None) {
                out.add(&link.why, link.name);
            }
        }
        for f in app.session.shared_fields() {
            if f.name == "name index" {
                continue;
            }
            let values = app.session.selection_values(f.name);
            let Some(&v) = values.first() else { continue };
            let label = name(kind, f, None);
            if values.iter().any(|&value| v != value) {
                out.add(&label, DIFFER);
            } else {
                let words = sheet.words(f, v);
                if f.editable && all.iter().all(|(k, _)| *k == kind) {
                    out.fields.push((kind, f.name, v, format!("{label}  {words}")));
                }
                out.add(&label, words);
            }
        }
        out
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let all = cx.app.session.selection();
        let Some(&(kind, index)) = all.first() else { return };
        let mut asked = Asked::default();
        let room = cx.room;
        let mut edited = false;
        let listed = if multiplayer(cx.app) && self.open[7] { cx.app.game_types_by_kind() } else { Vec::new() };
        Area::here(ui, room).scroll(ui, "##world-properties-placed", |col| col.put(|_| {
            let app = &*cx.app;
            let Some(scenario) = app.session.scenario() else { return };
            let mut sheet = Sheet { ui, app, scenario, all: &all, kind, index, raw: false, item_find: std::mem::take(&mut self.item_find), listed: &listed, appears: self.appears, asked: std::mem::take(&mut asked) };
            self.sheet(&mut sheet);
            self.item_find = sheet.item_find;
            self.appears = sheet.appears;
            asked = sheet.asked;
            edited = !asked.edits.is_empty() || !asked.actions.is_empty();
            if self.find.trim().is_empty() && let [(BlockKind::NetgameFlags, index)] = all.as_slice() {
                edited |= area::draw(cx, *index, &mut self.open[4]);
            }
            // One vehicle of another game, or several of it.
            #[cfg(feature = "native")]
            let brought = {
                let of = |&(kind, index): &(BlockKind, usize)| cx.app.session.scenario()?.object_tag(kind, index).map(|t| t.id);
                let first = of(&all[0]);
                first.filter(|_| all.iter().all(|one| of(one) == first)).and_then(|tag| cx.app.brought_piece(tag))
            };
            #[cfg(feature = "native")]
            if let Some(id) = brought.filter(|id| self.find.trim().is_empty() && cx.app.physics_of(id).is_some()) {
                form::band(ui, "placed-physics", "How it moves", "", &mut self.open[6]);
                if self.open[6] {
                    other_games::physics(cx, &id);
                }
            }
        }));
        if let Some(name) = asked.rename
            && let Some(id) = cx.app.session.scenario().and_then(|s| s.block(kind).placement_id(index))
        {
            let world = cx.app.session.world_rev();
            let names = &mut cx.app.world.spawn_names;
            names.retain(|(rev, _), _| *rev == world);
            if name.is_empty() {
                names.remove(&(world, id));
            } else {
                names.insert((world, id), name);
            }
        }
        if let Some(ground) = asked.ground {
            cx.app.tool_options.gravity = ground;
            if ground {
                cx.actions.push(crate::ui::snap_to_ground_action(cx.app));
            }
        }
        if let Some(why) = asked.say {
            cx.app.info(why);
        }
        #[cfg(feature = "native")]
        if let Some(put_back) = asked.put_back {
            cx.app.pairing.requests.push(put_back);
        }
        #[cfg(feature = "native")]
        if let Some(fix) = asked.fix {
            cx.app.pairing.requests.push(Request::Apply(fix));
        }
        for (field, edit, step) in asked.edits {
            cx.actions.push(Action::EditSelection { field: field.to_owned(), edit, merge: merge_key(&all, step) });
        }
        cx.actions.extend(asked.actions);
        if let Some(target) = asked.link {
            links::visit(cx, target);
        }
        if asked.steer {
            cx.actions.push(Action::FocusSelected);
            cx.studio.viewport.begin_modal(ui, cx.app, Run::Steer, None);
        }
        self.steps.settle(cx, edited);
    }

    fn identity(sheet: &mut Sheet<'_>, query: &str) -> bool {
        let &[(block, index)] = sheet.all else { return false };
        let ui = sheet.ui;
        let item = block == BlockKind::NetgameEquipment;
        let (name, note) = head(sheet.app, sheet.scenario, sheet.all);
        let mut found = false;
        if "name".contains(query) || name.to_lowercase().contains(query) {
            found = true;
            let tip = Tip::new("Name", if item {
                "Display name while this level is open. Clear it to use the automatic name"
            } else {
                "The placement's name in Level"
            });
            if item || block == BlockKind::DeviceGroups || sheet.scenario.block(block).def.field("name index").is_some() {
                let mut own = if items::named(block) { name.clone() } else { tag_api::placement_name(sheet.scenario, block, index).unwrap_or_default().to_owned() };
                let _entry = ui.push_id(&format!("{}-{}-{index}", sheet.app.session.world_rev(), block.name()));
                Property { id: "placed-name", tip, fixed: true, ..Default::default() }.show(ui, |w, _| {
                    if TextField::new("placed-name", tip, &name, w).on_return().select_all().show(ui, &mut own) {
                        let new = own.trim();
                        if item {
                            sheet.asked.rename = Some(new.to_owned());
                        } else {
                            sheet.asked.actions.push(Action::NameObject { block, index, name: (!new.is_empty()).then(|| new.to_owned()) });
                        }
                    }
                });
            } else {
                shown(ui, "placed-name", tip, &name);
            }
        }
        if "kind".contains(query) || note.to_lowercase().contains(query) {
            shown(ui, "placed-kind", Tip::new("Kind", "The kind of placement"), &note);
            found = true;
        }
        found
    }

    fn ground(sheet: &mut Sheet<'_>) {
        let tip = Tip::new("On the ground", "Drop the selection now and rest new or nudged placements on the ground");
        let mut on = sheet.app.tool_options.gravity;
        let ui = sheet.ui;
        land::property(ui, "placed-ground", tip, None, |_| {
            if button::tick(ui, "placed-ground", &tip, &mut on, None) {
                sheet.asked.ground = Some(on);
            }
        });
    }

    fn sheet(&mut self, sheet: &mut Sheet<'_>) {
        let ui = sheet.ui;
        let fields = sheet.app.session.shared_fields();
        let kind = sheet.kind;
        let query = self.find.trim().to_lowercase();
        let multiplayer = multiplayer(sheet.app);
        let single_kind = sheet.all.iter().all(|(k, _)| *k == kind);
        let item = kind == BlockKind::NetgameEquipment && single_kind;
        let named = items::named(kind) && single_kind;
        let mut found = Self::identity(sheet, &query);
        let at = links::End::Placement((kind, sheet.index));
        let mut related = if sheet.all.len() == 1 { links::read(sheet.app, at, None) } else { Vec::new() };
        let link_handle = sheet.all.len() == 1 && at.handle(sheet.app, &related);
        if !query.is_empty() {
            let links_match = "links".contains(query.as_str());
            if !links_match {
                related.retain(|link| link.why.to_lowercase().contains(&query) || link.name.to_lowercase().contains(&query));
            }
            found |= !related.is_empty() || links_match && link_handle;
            sheet.asked.link = links::properties(ui, &mut self.links_open, &related, links_match && link_handle);
            if named && "on the ground".contains(query.as_str()) {
                Self::ground(sheet);
                found = true;
            }
            for &f in &fields {
                if SLOTS.contains(&f.name) || (sheet.all.len() == 1 && f.name == "name index") {
                    continue;
                }
                if f.name.contains(query.as_str()) || name(kind, f, None).to_lowercase().contains(query.as_str()) {
                    sheet.row(f);
                    found = true;
                }
            }
            if multiplayer && ["appears in", "game types"].iter().any(|words| words.contains(query.as_str())) && fields.iter().any(|f| f.name == SLOTS[0]) {
                found |= sheet.games(&mut self.open[7]);
            }
            if !found {
                land::say(ui, crate::ui::kit::feedback::Level::Info, "No matching field. Clear the search to see all properties.");
            }
            return;
        }
        let of = |which: Part| fields.iter().copied().filter(move |f| part(kind, f) == which).collect::<Vec<_>>();
        let (mut what, place, mut back, more) = (of(Part::What), of(Part::Place), of(Part::Back), of(Part::More));
        if item {
            what.sort_by_key(|f| f.name != "item");
            back.sort_by_key(|f| match f.name { "respawn time" => 0, "respawn mode" => 1, _ => 2 });
        }
        let (title, count) = if sheet.all.len() > 1 {
            head(sheet.app, sheet.scenario, sheet.all)
        } else if named {
            (items::title(kind, sheet.scenario, sheet.index).to_owned(), String::new())
        } else {
            (sheet.scenario.block(kind).def.label.to_owned(), String::new())
        };
        form::band_with(ui, "placed", &title, &count, &mut self.open[0], size::field(), || sheet.tools());
        if self.open[0] {
            for field in what {
                if sheet.all.len() != 1 || field.name != "name index" {
                    sheet.row(field);
                }
            }
            if sheet.kind == BlockKind::NetgameFlags && sheet.all.len() == 1 {
                sheet.flag_group();
            }
            #[cfg(not(feature = "native"))]
            if let &[(kind, index)] = sheet.all
                && let Some(why) = sheet.app.mark_why(kind, index)
            {
                parts::lines(ui, Icon::Info, t::TEXT, &why);
            }
        }
        sheet.asked.link = links::properties(ui, &mut self.links_open, &related, link_handle);
        if !place.is_empty() {
            form::band(ui, "placed-place", "Place", "", &mut self.open[1]);
            if self.open[1] {
                place.into_iter().for_each(|f| sheet.row(f));
                if named {
                    Self::ground(sheet);
                }
            }
        }
        if !back.is_empty() {
            form::band(ui, "placed-back", "Comes back", "", &mut self.open[2]);
            if self.open[2] {
                back.into_iter().for_each(|f| sheet.row(f));
            }
        }
        let slots = more.iter().any(|f| f.name == SLOTS[0]);
        let raw_slots = multiplayer && slots && !sheet.games(&mut self.open[7]);
        #[cfg(feature = "native")]
        self.in_the_game(ui, sheet.app, named, &mut sheet.asked.put_back);
        let rest: Vec<_> = if named { fields } else { more.into_iter().filter(|f| raw_slots || !SLOTS.contains(&f.name)).collect() };
        if !rest.is_empty() {
            form::band(ui, "placed-more", "Every field", &rest.len().to_string(), &mut self.open[3]);
            if self.open[3] {
                sheet.raw = named;
                rest.into_iter().for_each(|f| sheet.row(f));
                #[cfg(feature = "native")]
                if named && let Some(object) = live_object::selected(sheet.app) {
                    live_details(ui, &object, false);
                }
            }
        }
    }

    /// What it is doing in the running game.
    #[cfg(feature = "native")]
    fn in_the_game(&mut self, ui: &Ui, app: &App, named: bool, put_back: &mut Option<Request>) {
        let Some(object) = live_object::selected(app) else {
            if matches!(app.session.selection().as_slice(), [(BlockKind::NetgameEquipment, _)])
                && crate::play::select::matching(app) && super::super::view::in_play(app)
            {
                form::band(ui, "placed-live", "In the game", "running", &mut self.open[5]);
                if self.open[5] {
                    parts::lines(ui, Icon::Info, t::DIM, "The game does not report which object came from this spawn.");
                }
            }
            return;
        };
        form::band(ui, "placed-live", "In the game", if object.stale { "stopped" } else { "running" }, &mut self.open[5]);
        if !self.open[5] {
            return;
        }
        if named {
            use crate::play::select::{BIPED, VEHICLE};
            let tip = Tip::new("Health", "How much health it has left");
            let health = format!("{:.0}%", object.body * 100.0);
            land::property(ui, "placed-live-Health", tip, None, |width| {
                Shown::new("placed-live-Health", tip, &health, width).meter(ui, object.body, t::VALUE, "");
            });
            if let Some(sample) = &app.pairing.shown
                && sample.objects.iter().any(|o| o.id == object.id && o.kind == VEHICLE)
            {
                // A passenger is attached just like a driver. Never promote one by guesswork.
                let occupied = sample.objects.iter().any(|o| o.kind == BIPED && o.parent == Some(object.id));
                let driver = if occupied { "Seat unknown" } else { "Nobody" };
                shown(ui, "placed-live-driver", Tip::new("Driver", "The game reports occupants without their seats"), driver);
            }
            stale_warning(ui, &object);
        } else {
            live_rows(ui, &object);
        }
        if let Some(at) = object.position
            && let Some(entry) = app.session.selected()
            && let Some(marker) = app.session.markers().iter().find(|m| (m.block, m.index) == entry)
        {
            let moved = (0..3).map(|k| (at[k] - marker.position[k]).powi(2)).sum::<f32>().sqrt();
            let kind = app.pairing.shown.as_ref().and_then(|s| s.objects.iter().find(|o| o.id == object.id)).map(|o| o.kind);
            let off = if object.stale {
                Some("The game has stopped sending")
            } else if object.on.is_some() {
                Some("Something carries it: it goes where that goes")
            } else if moved < 0.05 {
                Some("It is where the level has it")
            } else {
                None
            };
            let tip = Tip::new("Moved", "Distance from its place in the level");
            land::property(ui, "placed-live-moved", tip, None, |width| {
                layout::across(ui, [width, size::FIELD], &[Len::REST; 2], space::WORD, |n, slot| {
                    if n == 0 {
                        Shown::new("placed-live-moved", tip, &format!("{moved:.1} units"), slot.width()).show(ui);
                        return;
                    }
                    let does = "Puts it where the level has it, turned as it is there. The level does not change";
                    if Button::new("placed-live-back", "Put it back", does).width(slot.width()).off(off).beside_field().show(ui)
                        && let Some(kind) = kind
                    {
                        let [forward, _, up] = marker.axes;
                        *put_back = Some(Request::PutBack { object: (object.id, kind), pos: marker.position, forward, up });
                    }
                });
            });
        }
    }
}

/// What the running game says of a thing, a row each.
#[cfg(feature = "native")]
pub(super) fn live_rows(ui: &Ui, object: &live_object::LiveObject) {
    live_details(ui, object, true);
    stale_warning(ui, object);
}

#[cfg(feature = "native")]
fn live_details(ui: &Ui, object: &live_object::LiveObject, include_health: bool) {
    for (name, unit, value) in object.rows() {
        if !include_health && name == "Health" {
            continue;
        }
        let unit = match unit {
            "wu" => " units",
            "wu/s" => " units a second",
            other => other,
        };
        let id = format!("placed-live-{name}");
        let tip = Tip::new(name, "What the running game says of it now");
        land::property(ui, &id, tip, None, |w| {
            Shown::new(&id, tip, &format!("{value}{unit}"), w).show(ui);
        });
    }
}

#[cfg(feature = "native")]
fn stale_warning(ui: &Ui, object: &live_object::LiveObject) {
    if object.stale {
        parts::lines(ui, Icon::Warning, t::WARN, "The game has stopped sending. This is the last that came");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scenario_edit::layout::block;

    #[test]
    fn every_field_of_every_kind_has_a_band_a_name_and_says_what_it_does() {
        for kind in [BlockKind::Scenery, BlockKind::SoundScenery, BlockKind::NetgameFlags, BlockKind::NetgameEquipment, BlockKind::StartingLocations, BlockKind::Decals] {
            for f in block(kind).fields {
                assert!(!name(kind, f, None).is_empty());
                let does = does(kind, f, None);
                assert!(!does.contains("0x"), "{}: a tooltip is not where the file's bytes are said: {does}", f.name);
            }
        }
        let f = |kind, field| block(kind).field(field).unwrap();
        assert_eq!(part(BlockKind::NetgameFlags, f(BlockKind::NetgameFlags, "type")), Part::What);
        assert_eq!(part(BlockKind::NetgameEquipment, f(BlockKind::NetgameEquipment, "type")), Part::What);
        assert_eq!(part(BlockKind::NetgameEquipment, f(BlockKind::NetgameEquipment, "respawn time")), Part::Back);
        assert_eq!(part(BlockKind::Scenery, f(BlockKind::Scenery, "rotation")), Part::Place);
    }

    #[test]
    fn advanced_fields_start_folded_and_appears_in_is_open() {
        let placed = Placed::default();
        assert!(!placed.open[3]);
        assert!(placed.open[7]);
    }

    #[test]
    fn turns_are_in_the_order_the_axes_are_and_within_half_a_turn() {
        for (axis, stored) in [(2, 1.0), (1, -1.0), (0, 1.0)].into_iter().enumerate() {
            assert_eq!(axis_component(true, axis), stored);
            assert_eq!(axis_component(false, axis), (axis, 1.0));
        }
        use std::f32::consts::PI;
        for (rad, shown) in [(PI / 2.0, 90.0), (3.0 * PI / 2.0, -90.0), (-PI, 180.0), (4.0 * PI, 0.0)] {
            assert!((degrees(rad) - shown).abs() < 1e-3, "{rad}");
        }
    }

    #[test]
    fn a_step_to_undo_is_of_one_field_of_one_selection() {
        let (one, two) = ([(BlockKind::Weapons, 0)], [(BlockKind::Weapons, 0), (BlockKind::Weapons, 1)]);
        assert_eq!(merge_key(&one, "position"), merge_key(&one, "position"));
        assert_ne!(merge_key(&one, "position"), merge_key(&two, "position"));
        assert_ne!(merge_key(&one, "position"), merge_key(&one, "rotation"));
    }

    #[test]
    fn buttons_side_by_side_fill_the_column() {
        assert_eq!(halves(100.0 + space::word(), 2), 50.0);
        assert_eq!(halves(0.0, 2), 1.0);
    }
}
