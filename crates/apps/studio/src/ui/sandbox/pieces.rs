//! The native sandbox HUD inspector. The selected session owns the widget
//! bytes and their history. State controls only change the preview inputs.

use std::cell::RefCell;

use dear_imgui_rs::Ui;
use h1_convert::health_hud::SEGMENTS;
use hud_edit::layout::{self, Field, Kind};
use hud_edit::place::Frame;
use hud_edit::shapes::{Anchor, held_by};
use hud_edit::state::{self, Grenade, Said, Source};
use hud_edit::{Hud, HudSession, HudState, Mode, Value, Widget, WidgetKey, WidgetKind};
use map::{FourCC, TagId};

use super::names;
use crate::app::{Action, App};
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Button, Tool};
use crate::ui::kit::card::Card;
use crate::ui::kit::field::{self, Change, Combo, Number, Shown, TextField};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self as place, Area, Dock, Len, Pad, Stick};
use crate::ui::kit::pane_head::PaneHead;
use crate::ui::kit::row::{Row, Rows};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{keys, words, works::Works};
use crate::ui::shell::Cx;

const UNAVAILABLE: &str = "Open a level with this HUD installed";
const PICK: &str = "Pick a piece in the list or on the HUD";
const HOLDS: [(&str, u16, u16); 8] = [
    ("Top right corner", 0, 0),
    ("Top left corner", 1, 0),
    ("Bottom left corner", 2, 0),
    ("Bottom right corner", 3, 0),
    ("Centre", 4, 0),
    ("Top centre", 1, tags::hud_fit::TOP),
    ("Bottom centre", 2, tags::hud_fit::BOTTOM),
    ("Screen centre", 1, tags::hud_fit::CENTRE),
];
const ALIGNMENTS: [&str; 3] = ["Start", "Centre", "End"];
const GRENADES: [(&str, Grenade); 4] =
    [("Frag", Grenade::Frag), ("Plasma", Grenade::Plasma), ("Spike", Grenade::Spike), ("Firebomb", Grenade::Firebomb)];
const BY: [(&str, &str); 2] = [
    ("Kinds", "Groups pieces by their names and what they read"),
    ("Layers", "Lists pieces in paint order, with the last painted at the top"),
];
const GROUPS: [&str; 6] = ["Vital signs", "Grenades", "Weapon", "Motion tracker", "Damage", "Other pieces"];
const SCALE: [&str; 3] = ["Full", "Half", "Quarter"];

struct View {
    search: String,
    layers: bool,
    groups: [bool; GROUPS.len()],
    with: bool,
    looks: bool,
    place: bool,
    behaviour: bool,
    gates: [bool; 2],
    error: Option<String>,
    target: Option<(usize, TagId, WidgetKey)>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            search: String::new(),
            layers: false,
            groups: [true; GROUPS.len()],
            with: true,
            looks: true,
            place: true,
            behaviour: true,
            gates: [false; 2],
            error: None,
            target: None,
        }
    }
}

thread_local! {
    static VIEW: RefCell<View> = RefCell::new(View::default());
}

pub(crate) fn pane(id: &str, cx: &mut Cx<'_, '_>) {
    if !matches!(id, "pieces" | "properties" | "state" | "behaviour") {
        return;
    }
    let ui = cx.ui;
    let game = cx.app.sandbox_design.game;
    let _scope = ui.push_id(&format!("sandbox-hud-{game}-{id}"));
    if cx.focused {
        shortcuts(id);
    }
    if id == "state" {
        return preview_state(cx, game);
    }
    if id == "behaviour" {
        return samples(cx);
    }

    let frame = super::playback::state(cx.app);
    VIEW.with(|view| {
        let view = &mut *view.borrow_mut();
        let Some(session) = cx.app.sandbox_design.sessions.get_mut(game).and_then(Option::as_mut) else {
            words::wrapped(ui, UNAVAILABLE);
            return;
        };
        let Some(hud) = session.hud() else {
            words::wrapped(ui, UNAVAILABLE);
            return;
        };
        let pick = cx.app.sandbox_design.pick;
        if id == "pieces" {
            let mut dock = Dock::new(ui, Area::here(ui, cx.room));
            let tip = Tip::new("The pieces", "Choose how they are listed");
            let head = PaneHead { id: "pieces-order", tip, sides: &BY, on: usize::from(view.layers), tools: 0.0 };
            let (side, _) = head.show(ui, &mut dock, || {}, |bar| field::search(
                ui,
                "search-pieces",
                Tip::new("Search the pieces", "Finds pieces by name or group"),
                "Search the pieces",
                &mut view.search,
                bar.width(),
            ));
            if let Some(n) = side {
                view.layers = n == 1;
            }
            let mut selected = None;
            dock.rest().scroll(ui, "##piece-rows", |column| column.put(|_| Rows::default().within(ui, || {
                selected = piece_rows(ui, session, hud, &frame, pick, cx.focused, view);
            })));
            if let Some(key) = selected {
                cx.app.sandbox_design.pick = Some(key);
            }
            return;
        }

        let Some(widget) = pick.and_then(|key| hud.widget(key)).cloned() else {
            words::wrapped(ui, PICK);
            return;
        };
        let target = Some((game, hud.id, widget.key));
        if view.target != target {
            view.target = target;
            view.error = None;
        }
        let _widget = ui.push_id(&piece_id(widget.key));
        Area::here(ui, cx.room).scroll(ui, "##piece-detail", |column| {
            column.put(|_| properties(ui, session, &widget, cx.app.hud.state.mode, view));
            column.put(|_| behaviour(ui, session, &widget, &frame, view, game));
            if let Some(error) = &view.error {
                column.put(|_| words::warning(ui, error));
            }
        });
    });
}

fn shortcuts(id: &str) {
    let (place, rows): (_, &'static [(&'static str, &'static str)]) = match id {
        "pieces" => ("Pieces", &[("Tab", "Move through the search and pieces"), ("Return", "Pick the focused piece")]),
        "properties" => (
            "Properties",
            &[
                ("Tab", "Move between fields"),
                ("Return", "Open a choice or keep a typed value"),
                ("Escape", "Cancel typing"),
            ],
        ),
        "behaviour" => (
            "Behaviour",
            &[
                ("Tab", "Move between controls"),
                ("Return", "Activate a control or keep a typed value"),
                ("Escape", "Cancel typing"),
            ],
        ),
        _ => (
            "State",
            &[
                ("Tab", "Move between preview inputs"),
                ("Return", "Activate a control or keep a typed value"),
                ("Escape", "Cancel typing"),
            ],
        ),
    };
    keys::here(|| {
        vec![Works {
            place,
            rows: rows.iter().copied().map(|(key, action)| (Bound::Own(key).chord(), (*action).to_owned())).collect(),
        }]
    });
}

fn piece_id(key: WidgetKey) -> String {
    let kind = match key.kind {
        WidgetKind::Bitmap => "bitmap",
        WidgetKind::Text => "text",
    };
    format!("{kind}-{}", key.index)
}

fn group(hud: &Hud, widget: &Widget) -> usize {
    let name = widget.name.to_ascii_lowercase();
    let has = |any: &[&str]| any.iter().any(|needle| name.contains(needle));
    if has(&["motion_", "tracker", "radar", "blip", "sweep"]) {
        3
    } else if names::is_grenade(hud, widget) {
        1
    } else if has(&["damage", "warning", "hit_glow"]) && !has(&["shield", "health"]) {
        4
    } else if has(&["shield", "health", "vital"]) || widget.inputs().iter().any(|&n| matches!(n, 16 | 17)) {
        0
    } else if has(&["grenade", "frag", "plasma_gren", "spike_gren", "firebomb"])
        || widget.inputs().iter().any(|&n| matches!(n, 20 | 21 | 0x28 | 0x29))
    {
        1
    } else if has(&["ammo", "round", "weapon", "reload", "reticle", "crosshair", "scope", "aim"])
        || widget.inputs().iter().any(|&n| matches!(n, 0x2a | 0x31 | 0x36 | 0x38))
    {
        2
    } else {
        5
    }
}

fn piece_rows(
    ui: &Ui,
    session: &HudSession,
    hud: &Hud,
    st: &HudState,
    pick: Option<WidgetKey>,
    focused: bool,
    view: &mut View,
) -> Option<WidgetKey> {
    let search = view.search.trim().to_lowercase();
    let matches: Vec<_> = hud
        .widgets
        .iter()
        .filter_map(|widget| {
            let name = names::piece(hud, widget);
            let kind = group(hud, widget);
            (name.to_lowercase().contains(&search) || GROUPS[kind].to_lowercase().contains(&search))
                .then_some((widget, name, kind))
        })
        .collect();
    let mut next = None;
    let mut draw = |widget: &Widget, name: &str, depth| {
        let icon = match widget.key.kind {
            WidgetKind::Bitmap => Icon::Picture,
            WidgetKind::Text => Icon::Text,
        };
        let hidden = !session.shows(hud.id, widget, st);
        let note = if hidden { "Hidden" } else { "" };
        let hit = Row::new(&piece_id(widget.key), name)
            .icon(icon)
            .tree(depth, None)
            .selected(pick == Some(widget.key), focused)
            .changed(session.is_unsaved(hud.id, widget))
            .dim(hidden)
            .note(note)
            .does("Selects this piece on the HUD and shows its properties")
            .show(ui);
        if hit.clicked || hit.opened {
            next = Some(widget.key);
        }
    };
    if matches.is_empty() {
        words::wrapped(ui, if search.is_empty() { "This HUD has no pieces" } else { "No pieces match the search" });
    } else if view.layers {
        for (widget, name, _) in matches.iter().rev() {
            draw(widget, name, 0);
        }
    } else {
        for (kind, title) in GROUPS.into_iter().enumerate() {
            let count = matches.iter().filter(|(_, _, n)| *n == kind).count();
            if count == 0 {
                continue;
            }
            form::band(ui, title, title, &count.to_string(), &mut view.groups[kind]);
            if view.groups[kind] || !search.is_empty() {
                for (widget, name, _) in matches.iter().filter(|(_, _, n)| *n == kind) {
                    draw(widget, name, 1);
                }
            }
        }
    }
    if search.is_empty() && !session.with.is_empty() {
        let with: Vec<_> = session.with.iter().filter_map(|id| session.entry(*id)).collect();
        let title = "Drawn with it";
        form::band(ui, title, title, &with.len().to_string(), &mut view.with);
        if view.with {
            for (i, other) in with.iter().enumerate() {
                let does = format!("This HUD is drawn over the selected HUD. {}", other.name);
                Row::new(&format!("beside-{i}"), &names::weapon(&other.name)).icon(Icon::Weapon).tree(1, None).does(&does).show(ui);
            }
        }
    }
    next
}

/// Applies one field in the current sandbox session. Stored field keys
/// come from hud-edit; values are decimal, hexadecimal with 0x, or finite
/// decimal floats. Tag fields take a full tag name, datum or "null".
pub(crate) fn edit(app: &mut App, key: WidgetKey, field: &str, value: &str) -> Result<(), String> {
    app.sandbox_design
        .sessions
        .get_mut(app.sandbox_design.game)
        .and_then(Option::as_mut)
        .ok_or_else(|| UNAVAILABLE.to_owned())
        .and_then(|session| edit_session(session, key, field, value))
}

fn edit_session(session: &mut HudSession, key: WidgetKey, name: &str, value: &str) -> Result<(), String> {
    if session.hud().is_none_or(|hud| hud.widget(key).is_none()) {
        return Err("The selected HUD has no such piece".into());
    }
    let field =
        key.kind.fields().iter().find(|f| f.key == name).ok_or_else(|| "This piece has no such property".to_owned())?;
    let value = parse_value(field, value, session)?;
    session
        .set(key, field.key, value, false)
        .map_err(|_| format!("Enter a value that fits {}", field.label.to_lowercase()))
}

fn integer(words: &str) -> Option<i64> {
    match words.strip_prefix("0x").or_else(|| words.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => words.parse().ok(),
    }
}

fn parse_value(field: &Field, words: &str, session: &HudSession) -> Result<Value, String> {
    let words = words.trim();
    let value = match field.kind {
        Kind::StringId => return Err("This piece's string is read only".into()),
        Kind::TagRef => {
            if words == "null" {
                return Ok(Value::Tag(TagId::NULL));
            }
            let group = match field.key {
                "bitmap" => FourCC(*b"bitm"),
                _ => FourCC(*b"shad"),
            };
            let datum = integer(words).and_then(|raw| u32::try_from(raw).ok());
            if datum == Some(TagId::NULL.0) {
                return Ok(Value::Tag(TagId::NULL));
            }
            let tags = session.tags_of(group);
            let mut matches = tags.iter().filter(|(id, name)| Some(id.0) == datum || name == words);
            let tag = matches
                .next()
                .filter(|_| matches.next().is_none())
                .ok_or_else(|| "Choose a unique tag of the right kind from this level".to_owned())?;
            Value::Tag(tag.0)
        }
        Kind::F32 => words.parse().ok().map(Value::Float).ok_or_else(|| "Enter a finite number".to_owned())?,
        _ => integer(words).map(Value::Int).ok_or_else(|| "Enter a whole number".to_owned())?,
    };
    Widget::encode(field, value)
        .map(|_| value)
        .ok_or_else(|| format!("Enter a value that fits {}", field.label.to_lowercase()))
}

fn edit_field(session: &mut HudSession, widget: &Widget, field: &str, value: &str, view: &mut View) {
    view.error = edit_session(session, widget.key, field, value).err();
}

fn shown(ui: &Ui, id: &str, label: &str, value: &str, detail: &str) {
    let tip = Tip::new(label, detail);
    Property { id, tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
        Shown::new(id, tip, value, w).show(ui);
    });
}

fn properties(ui: &Ui, session: &mut HudSession, widget: &Widget, mode: Mode, view: &mut View) {
    form::band(ui, "piece-place", "Place", "", &mut view.place);
    let original = Widget { bytes: widget.original.clone(), ..widget.clone() };
    if view.place {
        placement(ui, session, widget, &original, view);
    }
    form::band(ui, "piece-looks", "Looks", "", &mut view.looks);
    if !view.looks {
        return;
    }
    match widget.key.kind {
        WidgetKind::Bitmap => {
            reference(ui, session, "picture", "Picture", widget.bitmap(), "The bitmap used by this piece");
            let index = mode.index();
            let key = ["seq0", "seq1", "seq2"][index];
            stored_row(
                ui,
                session,
                widget,
                &original,
                key,
                Tip::new("Image sequence", "Which sequence is used at the current screen size").note(SCALE[index]),
                view,
            );
        }
        WidgetKind::Text => {
            let text = session.string(widget.string());
            shown(ui, "piece-text", "String", text.as_deref().unwrap_or("Unavailable"), "The string this piece uses");
            choice(
                ui,
                session,
                widget,
                "justify",
                Tip::new("Alignment", "How the text lines up with its anchor"),
                &ALIGNMENTS,
                view,
            );
        }
    }
}

fn placement(ui: &Ui, session: &mut HudSession, widget: &Widget, original: &Widget, view: &mut View) {
    hold_field(ui, session, widget, view);

    Property {
        id: "offset-heading",
        tip: Tip::new("Offsets", "Distance from the anchor in screen pixels"),
        fixed: true,
        ..Property::default()
    }
    .show(ui, |width, _| {
        columns(ui, width, |n, ui, _| words::muted(ui, ["Across", "Down"][n]));
    });
    for (n, mode) in Mode::ALL.into_iter().enumerate() {
        let (x, y) = layout::offset_keys(mode);
        let id = format!("offset-{}", SCALE[n]);
        let tip = Tip::new(SCALE[n], "Offsets for this screen size");
        let fits = fitted_offset(widget, mode);
        let saved_fit = fitted_offset(original, mode);
        let (across, down) = widget.offset(mode);
        let (saved_across, saved_down) = original.offset(mode);
        let offsets = [across, down].map(i32::from);
        let saved = [saved_across, saved_down].map(i32::from);
        let mut next = [None, None];
        Property { id: &id, tip, fixed: true, ..Property::default() }.show(ui, |width, _| {
            columns(ui, width, |axis, ui, width| {
                let key = [x, y][axis];
                let label = ["Across", "Down"][axis];
                let does = ["Horizontal offset in pixels", "Vertical offset in pixels"][axis];
                let value = (offsets[axis] - fits[axis]).to_string();
                let old = (saved[axis] - saved_fit[axis]).to_string();
                let tip = Tip::new(label, does).note(SCALE[n]).key(Bound::Focused("Return"));
                next[axis] = entered(ui, key, tip, &value, change(&value, &old), width);
            });
        });
        for ((field, value), adjustment) in [x, y].into_iter().zip(next).zip(fits) {
            if let Some(value) = value {
                view.error = integer(value.trim())
                    .and_then(|offset| offset.checked_add(i64::from(adjustment)))
                    .ok_or_else(|| "Enter a whole number for the offset".to_owned())
                    .and_then(|offset| edit_session(session, widget.key, field, &offset.to_string()))
                    .err();
            }
        }
    }

}

fn columns(ui: &Ui, width: f32, mut draw: impl FnMut(usize, &Ui, f32)) {
    place::across(ui, [width, size::field()], &[Len::REST; 2], space::FIELD, |axis, cell| {
        draw(axis, ui, cell.width());
    });
}

fn reference(ui: &Ui, session: &HudSession, id: &str, label: &str, tag: Option<TagId>, does: &str) {
    let name = tag.map(|tag| session.tag_name(tag));
    let name = name.as_deref().unwrap_or("None");
    let tip = Tip::new(label, does).note(name);
    Property { id, tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
        Shown::new(id, tip, names::leaf(name), w).show(ui);
    });
}

fn choice(
    ui: &Ui,
    session: &mut HudSession,
    widget: &Widget,
    field: &str,
    tip: Tip<'_>,
    labels: &[&str],
    view: &mut View,
) {
    let code = match widget.get(field) {
        Some(Value::Int(code)) => code as usize,
        _ => return,
    };
    let value = labels.get(code).copied().unwrap_or("Unknown");
    let original = Widget { bytes: widget.original.clone(), ..widget.clone() };
    let old = match original.get(field) {
        Some(Value::Int(code)) => code as usize,
        _ => return,
    };
    let was = labels.get(old).copied().unwrap_or("Unknown");
    let changed = change(code, old);
    let mut next = None;
    let hit = Property { id: field, tip, value, was, change: changed, ..Property::default() }.show(ui, |w, _| {
        next = Combo::new(field, tip, value, w).change(changed).choose(ui, labels, code);
    });
    let copied = hit.copied.and_then(|name| labels.iter().position(|&label| label == name));
    if let Some(next) = next.or(copied).or_else(|| hit.reset.then_some(old)) {
        edit_field(session, widget, field, &next.to_string(), view);
    }
}

fn change<T: PartialEq>(value: T, old: T) -> Change {
    if value == old { Change::None } else { Change::Everywhere }
}

fn stored(widget: &Widget, key: &str) -> String {
    match widget.get(key) {
        Some(Value::Int(n)) if key.starts_with("show_") || key.starts_with("hide_") => {
            format!("0x{n:04x}")
        }
        Some(Value::Int(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn entered(ui: &Ui, id: &str, tip: Tip<'_>, value: &str, change: Change, width: f32) -> Option<String> {
    let mut next = value.to_owned();
    TextField::new(id, tip, "", width).select_all().on_return().change(change).show(ui, &mut next).then_some(next)
}

fn stored_row(
    ui: &Ui,
    session: &mut HudSession,
    widget: &Widget,
    original: &Widget,
    key: &str,
    tip: Tip<'_>,
    view: &mut View,
) {
    let value = stored(widget, key);
    let was = stored(original, key);
    let change = change(&value, &was);
    let tip = tip.key(Bound::Focused("Return"));
    let mut next = None;
    let hit = Property { id: key, tip, change, value: &value, was: &was, ..Property::default() }.show(ui, |w, _| {
        next = entered(ui, key, tip, &value, change, w);
    });
    if let Some(next) = next.or(hit.copied).or_else(|| hit.reset.then_some(was)) {
        edit_field(session, widget, key, &next, view);
    }
}

fn input_label(read: u8) -> String {
    match read {
        16 => "Shield".to_owned(),
        17 => "Health".to_owned(),
        n => match state::preview_input_name(n) {
            Some(name) => {
                let mut chars = name.chars();
                chars.next().into_iter().flat_map(char::to_uppercase).chain(chars).collect()
            }
            None => format!("Input {n}"),
        },
    }
}

const SHOW: [&str; 4] = ["show_a", "show_b", "show_c", "show_d"];
const HIDE: [&str; 4] = ["hide_a", "hide_b", "hide_c", "hide_d"];

fn conditions(widget: &Widget, fields: &[&str]) -> u32 {
    fields
        .iter()
        .map(|key| match widget.get(key) {
            Some(Value::Int(n)) => (n as u16).count_ones(),
            _ => 0,
        })
        .sum()
}

fn inputs(widget: &Widget) -> Vec<u8> {
    let mut reads: Vec<u8> = widget.inputs().into_iter().filter(|n| *n > 1).collect();
    if widget.key.kind == WidgetKind::Bitmap && widget.special() == layout::SPECIAL_SHIELD {
        reads.push(16);
    }
    reads.sort_unstable();
    reads.dedup();
    reads
}

fn behaviour(ui: &Ui, session: &mut HudSession, widget: &Widget, st: &HudState, view: &mut View, game: usize) {
    form::band(ui, "piece-behaviour", "Behaviour", "", &mut view.behaviour);
    if view.behaviour {
        for read in inputs(widget) {
            let (value, source) = st.input(read);
            let name = input_label(read);
            let value = match source {
                Source::Unknown => name.clone(),
                _ if matches!(read, 16 | 17 | 0x2a | 0x31 | 0x36 | 0x38) => format!("{name} · {:.0}%", value * 100.0),
                _ => format!("{name} · {value}"),
            };
            let explanation = match source {
                Source::Known(_) => "Value from the current preview",
                Source::Manual => "Value set in the preview inputs",
                Source::Unknown => "The game's source for this input is unknown. The preview uses 1",
            };
            shown(ui, &format!("reads-{read}"), "Reads", &value, explanation);
        }
        if halo_health(game, widget) {
            shown(ui, "piece-empty", "When empty", "No segments lit", "An empty meter has no lit segments");
            shown(ui, "piece-recovery", "Recovery", "Health packs", "Halo restores this health with health packs");
        }
        let shows = session.current.is_some_and(|hud| session.shows(hud, widget, st));
        let display = match (st.gate, shows) {
            (false, _) => "Show all pieces",
            (true, true) => "Shown",
            (true, false) => "Hidden",
        };
        shown(ui, "piece-visibility", "Visibility", display, "Whether this piece passes the preview's show and hide conditions");
    }
    for (index, (id, name, fields, labels, does)) in [
        ("piece-conditions", "Shows when", SHOW, ["Show when A", "Show when B", "Show when C", "Show when D"],
            "Any matching show flag lets the piece appear"),
        ("piece-hide", "Hides when", HIDE, ["Hide when A", "Hide when B", "Hide when C", "Hide when D"],
            "Any matching hide flag keeps the piece hidden"),
    ].into_iter().enumerate() {
        form::band(ui, id, name, &conditions(widget, &fields).to_string(), &mut view.gates[index]);
        if view.gates[index] {
            let original = Widget { bytes: widget.original.clone(), ..widget.clone() };
            for (field, label) in fields.into_iter().zip(labels) {
                stored_row(
                    ui,
                    session,
                    widget,
                    &original,
                    field,
                    Tip::new(label, does).note("Enter a flag mask in hexadecimal or decimal"),
                    view,
                );
            }
        }
    }
}

fn selected_widget(app: &App) -> Option<&Widget> {
    let desk = &app.sandbox_design;
    desk.sessions[desk.game].as_ref()?.hud()?.widget(desk.pick?)
}

fn halo_health(game: usize, widget: &Widget) -> bool {
    game == 0 && widget.name == "h1_health_meter" && widget.inputs().contains(&17)
}

pub(super) fn selected_vital(app: &App) -> Option<u8> {
    let reads = inputs(selected_widget(app)?);
    [17, 16].into_iter().find(|read| reads.contains(read))
}

pub(super) fn sample_title(app: &App) -> &'static str {
    match selected_vital(app) {
        Some(17) => "Health after a hit",
        Some(16) => "Shield after a hit",
        _ => "Behaviour",
    }
}

fn set_vital(base: &HudState, input: u8, value: f32) -> HudState {
    let mut next = base.clone();
    if input == 17 {
        next.body = value;
    } else {
        next.shield = value;
    }
    next.inputs.remove(&input);
    next
}

fn vital_presets(ui: &Ui, input: u8, base: &HudState) -> Option<HudState> {
    let presets = [
        ("full", "Full", 1.0),
        ("three-quarters", "75%", 0.75),
        ("half", "50%", 0.5),
        ("quarter", "25%", 0.25),
        ("empty", "Empty", 0.0),
    ];
    let button = |n: usize| Button::new(presets[n].0, presets[n].1, "Sets this level in the preview");
    let sizes: [_; 5] = std::array::from_fn(|n| [button(n).natural(ui), size::button()]);
    let mut next = None;
    place::flow(ui, ui.content_region_avail()[0], [space::tab(), space::FIELD], &sizes, |n, area| {
        if button(n).width(area.width()).show(ui) {
            next = Some(set_vital(base, input, presets[n].2));
        }
    });
    next
}

fn samples(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let Some(input) = selected_vital(cx.app) else {
        words::muted(ui, "Pick a shield or health meter to see its states");
        return;
    };
    let base = cx.app.hud.state.clone();
    let health = input == 17;
    let segmented = selected_widget(cx.app).is_some_and(|widget| halo_health(cx.app.sandbox_design.game, widget));
    let examples = if segmented {
        let whole = SEGMENTS as f32;
        [("Full", 1.0), ("6 segments", 6.0 / whole), ("4 segments", 4.0 / whole), ("2 segments", 2.0 / whole)]
    } else if health {
        [("Full", 1.0), ("75%", 0.75), ("50%", 0.5), ("25%", 0.25)]
    } else {
        [("Full", 1.0), ("Hit", 0.40), ("Empty", 0.0), ("Recharging", 0.40)]
    };
    let states = examples.map(|(_, value)| set_vital(&base, input, value));
    let pictures = super::canvas::vital_samples(cx, states);
    let frame = super::playback::state(cx.app);
    let recharge = cx.app.sandbox_design.playback.name() == Some("recharge");
    let current = frame.input(input).0;
    let gap = space::edge();
    let [sample_w, sample_h] = size::VITAL_SAMPLE;
    let card_h = sample_h + space::FIELD + size::row();
    Area::here(ui, cx.room).pad(Pad::all(gap)).scroll(ui, "sandbox-samples", |column| {
        column.put(|width| place::tiles(
            ui, width, [sample_w, card_h], gap, examples.len(),
            |i, tile| {
                let (label, value) = examples[i];
                let id = format!("sandbox-vital-sample-{i}");
                let is_recharge = !health && i == examples.len() - 1;
                let card = Card {
                    id: &id,
                    tip: Tip::new(label, "Shows this state of the meter in the preview"),
                    note: "",
                    picture: pictures[i],
                    icon: Icon::Picture,
                    selected: if is_recharge { recharge } else { !recharge && (current - value).abs() < 0.005 },
                    off: None,
                };
                let mut tile = Dock::new(ui, tile.stick(Stick::Top, [sample_w, card_h]));
                tile.gap(space::FIELD);
                let hit = tile.top(sample_h, |picture| card.plain(ui, picture.size()));
                tile.fill(|caption| {
                    let label = words::fit(ui, label, caption.width());
                    let width = ui.calc_text_size(&label)[0].ceil();
                    caption.stick(Stick::Top, [width, size::row()]).draw(ui, |_| words::muted(ui, label));
                });
                if hit.is_some_and(|hit| hit.clicked) {
                    cx.app.sandbox_design.follow_player = false;
                    if is_recharge {
                        if let Ok(playback) = cx.app.sandbox_design.playback.request(Some("recharge"), None) {
                            cx.app.sandbox_design.playback = playback;
                        }
                    } else {
                        cx.app.sandbox_design.playback = Default::default();
                        cx.actions.push(Action::HudState(Box::new(set_vital(&base, input, value))));
                    }
                }
            },
        ));
        column.put(|_| {
            let open = Tool::new("sandbox-sample-menu", Icon::More, "Preview options", "Set an exact level or play an example").show(ui);
            button::fly_out(ui, "sandbox-vital-options", open, || {
                if let Some(next) = vital_presets(ui, input, &base) {
                    cx.app.sandbox_design.follow_player = false;
                    cx.app.sandbox_design.playback = Default::default();
                    cx.actions.push(Action::HudState(Box::new(next)));
                }
                cx.app.sandbox_design.playback.controls(ui);
            });
        });
    });
}

fn preview_state(cx: &mut Cx<'_, '_>, game: usize) {
    let ui = cx.ui;
    let mode = cx.app.sandbox_design.mode;
    let weapons = mode == super::Mode::Weapons;
    let comparing = mode == super::Mode::Compare;
    let current = cx.app.hud.state.clone();
    let mut next = current.clone();
    let frame = super::playback::state(cx.app);
    let active = cx.app.sandbox_design.playback.name().is_some();
    let player = cx.app.hud_vitals();
    let player_off = player.is_none().then_some("No player is available in the paired game");
    let desk = &cx.app.sandbox_design;
    let held = desk.weapons.selected.and_then(|i| desk.weapons.rows.get(i)).map(|row| row.label.clone())
        .or_else(|| {
            let session = desk.sessions[game].as_ref()?;
            let owner = session.with.iter().filter_map(|&id| session.entry(id)).flat_map(|hud| &hud.owners)
                .find(|owner| owner.group.0 == *b"weap")?;
            Some(names::words(names::leaf(&owner.name)))
        });
    let mut use_game = false;
    Area::here(ui, cx.room).scroll(ui, "##state", |column| column.put(|width| {
        if !weapons && !comparing {
            bar::action_group_spaced(ui, space::TAB, |row| {
                use_game = row.show(Button::new("sandbox-state-take", "From the game", "Copy the player's shield and health once")
                    .off(player_off));
                let following = cx.app.sandbox_design.follow_player;
                let off = if following { None } else { player_off };
                let tip = Tip::new("Follow", "Keep shield and health in step with the player").key(Bound::Focused("Return"));
                let width = (size::CHECK + space::tab() + ui.calc_text_size(tip.name)[0]).ceil();
                row.item(width, |ui| {
                    button::check(ui, "sandbox-state-follow", &tip, &mut cx.app.sandbox_design.follow_player, false, off);
                });
                let held = cx.app.sandbox_design.hold_in_game;
                let (name, does) = if held {
                    ("Release", "Show the game's own HUD values again")
                } else {
                    ("Hold in game", "Show the preview values in the game's HUD")
                };
                if row.show(Button::new("sandbox-state-hold", name, does)
                    .key(Bound::Focused("Return")).off(super::hold_off(cx.app)))
                {
                    cx.app.sandbox_design.hold_in_game = !held;
                }
            });
        }
        let weapon = || {
            if let Some(name) = held.as_deref() {
                shown(ui, "state-held", "Weapon", name, "Select a different weapon in the Weapons pane");
            }
        };
        if comparing {
            weapon();
        }
        if weapons {
            ammunition(ui, &mut next);
        }
        if active || cx.app.sandbox_design.follow_player {
            let help = if active {
                "Stop playback to set this value by hand"
            } else if player.is_some() {
                "Turn Follow off to set this value by hand"
            } else {
                "Waiting for a paired player. Showing the values set by hand"
            };
            shown(ui, "clip-shield", "Shield", &format!("{:.0}%", frame.input(16).0 * 100.0), help);
            shown(ui, "clip-health", "Health", &format!("{:.0}%", frame.input(17).0 * 100.0), help);
        } else {
            vitals(ui, &mut next);
        }
        if !weapons && !comparing {
            weapon();
        }
        if game == 0 && !weapons {
            said(ui, &mut next);
        }
        if !weapons {
            ammunition(ui, &mut next);
            grenades(ui, game, &mut next, !comparing);
        }
        let check_width = |label| (size::CHECK + space::tab() + ui.calc_text_size(label)[0]).ceil();
        let sizes = [
            [check_width("Sight"), size::button()],
            [check_width("As the game"), size::button()],
            [size::TOOL, size::TOOL],
        ];
        place::flow(ui, width, [space::tab(), space::FIELD], &sizes, |control, _| match control {
            0 => {
                let mut zoomed = next.zoomed;
                if button::check(ui, "sight-enabled", &Tip::new("Sight", "Look through the weapon's sight"), &mut zoomed, false, None) {
                    next.set_sight_stage(u8::from(zoomed));
                }
            }
            1 => {
                button::check(
                    ui, "gate", &Tip::new("As the game", "Uses the HUD's show and hide conditions in the preview"),
                    &mut next.gate, false, None,
                );
            }
            _ => {
                let open = Tool::new("sandbox-state-menu", Icon::More, "State options", "Playback and additional preview inputs").show(ui);
                button::fly_out(ui, "sandbox-state-options", open, || {
                    additional_state(ui, game, &mut next);
                    if weapons {
                        grenades(ui, game, &mut next, true);
                    } else if comparing {
                        grenade_choice(ui, game, &mut next);
                    }
                    cx.app.sandbox_design.playback.controls(ui);
                });
            }
        });
    }));
    if use_game && let Some(vitals) = player {
        super::playback::set_player_vitals(&mut next, vitals);
    }
    if next != current {
        cx.actions.push(Action::HudState(Box::new(next)));
    }
}

fn preview_number(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut f32, max: f32, unit: &str, fill: Option<f32>) -> bool {
    let mut changed = false;
    Property { id, tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
        changed = Number::new(id, tip, w).ends([0.0, max]).step(1.0, 0).unit(unit)
            .show_meter(ui, value, fill.map(|end| [0.0, end]));
    });
    changed
}

fn preview_percent(ui: &Ui, id: &str, label: &str, does: &str, value: &mut f32, max: f32) -> bool {
    let mut percent = *value * 100.0;
    let changed = preview_number(ui, id, Tip::new(label, does), &mut percent, max, "%", Some(max));
    if changed {
        *value = percent / 100.0;
    }
    changed
}

fn preview_count(ui: &Ui, id: &str, label: &str, does: &str, value: u16, max: u16) -> Option<u16> {
    let mut count = f32::from(value);
    preview_number(ui, id, Tip::new(label, does), &mut count, f32::from(max), "", None).then_some(count.round() as u16)
}

fn vitals(ui: &Ui, st: &mut HudState) {
    let mut shield = st.shield.min(1.0);
    if preview_percent(ui, "shield", "Shield", "How much of the base shield remains", &mut shield, 100.0) {
        st.shield = shield;
        st.inputs.remove(&16);
    }
    if preview_percent(ui, "health", "Health", "How much health remains in the preview", &mut st.body, 100.0) {
        st.inputs.remove(&17);
    }
}

fn ammunition(ui: &Ui, st: &mut HudState) {
    let mut rounds = f32::from(st.rounds_loaded);
    let capacity = format!("of {}", st.magazine);
    if preview_number(
        ui, "rounds", Tip::new("Rounds", "Rounds loaded in the weapon"), &mut rounds,
        f32::from(u16::MAX), &capacity, Some(f32::from(st.magazine.max(1))),
    ) {
        st.rounds_loaded = rounds.round() as u16;
        st.inputs.remove(&0x36);
    }
    if let Some(next) = preview_count(ui, "spare", "Spare", "Rounds carried in reserve", st.rounds_reserve, u16::MAX) {
        st.rounds_reserve = next;
    }
}

/// Which of the words over the middle of Halo's screen the preview has the
/// player see: the game says one at a time, so each is a state of its own.
fn said(ui: &Ui, st: &mut HudState) {
    const NOTHING: &str = "Nothing";
    let labels: Vec<_> = std::iter::once(NOTHING).chain(Said::ALL.map(Said::name)).collect();
    let now = st.said();
    let picked = now.map_or(0, |said| 1 + Said::ALL.iter().position(|s| *s == said).unwrap_or(0));
    // Nothing loaded and nothing to throw: the game has two things to say.
    let both = now.is_none() && st.frags == 0 && st.plasmas == 0 && (st.rounds_loaded == 0 || st.rounds_reserve == 0);
    let tip = Tip::new("Says", "Puts the player where the HUD says this and nothing else: out of rounds, out of grenades, or with enough of both");
    Property { id: "hud-says", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
        let (words, picked) = if both { ("Several", labels.len()) } else { (labels[picked], picked) };
        if let Some(n) = Combo::new("hud-says", tip, words, w).choose(ui, &labels, picked) {
            st.set_said(n.checked_sub(1).map(|n| Said::ALL[n]));
        }
    });
}

fn grenade_types(game: usize, st: &HudState) -> &'static [(&'static str, Grenade)] {
    if game == 2 || matches!(st.grenade, Grenade::Spike | Grenade::Firebomb) { &GRENADES } else { &GRENADES[..2] }
}

fn grenade_choice(ui: &Ui, game: usize, st: &mut HudState) {
    let grenades = grenade_types(game, st);
    let labels: Vec<_> = grenades.iter().map(|(name, _)| *name).collect();
    let selected = grenades.iter().position(|(_, grenade)| *grenade == st.grenade).unwrap_or(0);
    let tip = Tip::new("Selected", "Which grenade is selected in the preview");
    Property { id: "grenade", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
        if let Some(n) = Combo::new("grenade", tip, labels[selected], w).choose(ui, &labels, selected) {
            st.grenade = grenades[n].1;
        }
    });
}

fn grenades(ui: &Ui, game: usize, st: &mut HudState, selector: bool) {
    if selector {
        grenade_choice(ui, game, st);
    }
    for (read, (label, grenade)) in [20, 21, 0x28, 0x29].into_iter().zip(grenade_types(game, st)) {
        let current = st.input(read).0;
        if let Some(n) =
            preview_count(ui, label, label, "Grenades carried in the preview", current as u16, u8::MAX.into())
        {
            match grenade {
                Grenade::Frag => {
                    st.frags = n as u8;
                    st.inputs.remove(&read);
                }
                Grenade::Plasma => {
                    st.plasmas = n as u8;
                    st.inputs.remove(&read);
                }
                Grenade::Spike => st.set_spikes(n as u8),
                Grenade::Firebomb => st.set_firebombs(n as u8),
            }
        }
    }
}

fn additional_state(ui: &Ui, game: usize, st: &mut HudState) {
    let mut extra = st.extra_shield();
    if (game == 2 || extra > 0.0)
        && preview_percent(ui, "extra-shield", "Overshield", "The additional shield above a full base shield", &mut extra, 300.0)
    {
        st.set_extra_shield(extra);
        st.inputs.remove(&16);
    }
    if let Some(next) = preview_count(ui, "capacity", "Magazine", "How many rounds fit in the magazine", st.magazine, u16::MAX) {
        st.magazine = next;
        st.inputs.remove(&0x36);
    }
    let tip = Tip::new("Sight", "The sight stage used in the preview");
    let sights = ["No sight", "First stage", "Second stage"];
    let stage = st.sight_stage().map(usize::from).unwrap_or(sights.len());
    let sight = sights.get(stage).copied().unwrap_or("Zoomed");
    Property { id: "sight", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
        if let Some(to) = Combo::new("sight", tip, sight, w).choose(ui, &sights, stage) {
            st.set_sight_stage(to as u8);
        }
    });
}

fn fitted_offset(widget: &Widget, mode: Mode) -> [i32; 2] {
    let frame = Frame::for_mode(mode);
    let half_w = (i32::from(frame.right) - i32::from(frame.left)) / 2;
    let half_h = (i32::from(frame.bottom) - i32::from(frame.top)) / 2;
    match (widget.anchor(), held_by(widget.anchor(), widget.flags())) {
        (1 | 2, Anchor::Top | Anchor::Bottom) => [half_w, 0],
        (1, Anchor::Centre) => [half_w, half_h],
        _ => [0, 0],
    }
}

fn hold_field(ui: &Ui, session: &mut HudSession, widget: &Widget, view: &mut View) {
    let labels = HOLDS.map(|(label, _, _)| label);
    let original = Widget { bytes: widget.original.clone(), ..widget.clone() };
    let (at, old) = (hold_index(widget).unwrap_or(labels.len()), hold_index(&original).unwrap_or(labels.len()));
    let value = labels.get(at).copied().unwrap_or("Unknown");
    let was = labels.get(old).copied().unwrap_or("Unknown");
    let changed = change(at, old);
    let tip = Tip::new(
        "Held to",
        "The point the offsets are measured from. Changing it keeps the piece in place in the preview",
    );
    let mut next = None;
    let hit = Property { id: "held-to", tip, value, was, change: changed, ..Property::default() }.show(ui, |w, _| {
        next = Combo::new("held-to", tip, value, w).change(changed).choose(ui, &labels, at);
    });
    let next = next.or_else(|| hit.copied.and_then(|name| labels.iter().position(|&label| label == name)));
    if let Some((_, anchor, fit)) = next.or_else(|| hit.reset.then_some(old)).and_then(|n| HOLDS.get(n)).copied() {
        view.error = set_hold(session, widget, anchor, fit).err();
    }
}

fn hold_index(widget: &Widget) -> Option<usize> {
    let fit = widget.flags() & tags::hud_fit::MASK;
    let known = matches!(fit, tags::hud_fit::TOP | tags::hud_fit::CENTRE | tags::hud_fit::BOTTOM);
    let fit = if known { fit } else { 0 };
    HOLDS.iter().position(|&(_, anchor, flags)| (anchor, flags) == (widget.anchor(), fit))
}

pub(super) fn hold_name(widget: &Widget) -> Option<&'static str> {
    Some(HOLDS[hold_index(widget)?].0)
}

fn set_hold(session: &mut HudSession, widget: &Widget, anchor: u16, fit: u16) -> Result<(), String> {
    let fields =
        crate::app::hud_doc::held_to(widget, anchor).ok_or_else(|| "The piece has no supported anchor".to_owned())?;
    let mut bytes = widget.bytes.clone();
    let mut flags = widget.flags();
    if fit != 0
        || matches!(flags & tags::hud_fit::MASK, tags::hud_fit::TOP | tags::hud_fit::CENTRE | tags::hud_fit::BOTTOM)
    {
        flags = (flags & !tags::hud_fit::MASK) | fit;
    }
    for (key, value) in fields.into_iter().chain([("flags", Value::Int(flags.into()))]) {
        let field = widget
            .key
            .kind
            .fields()
            .iter()
            .find(|f| f.key == key)
            .ok_or_else(|| "The piece has no placement property".to_owned())?;
        let encoded = Widget::encode(field, value).ok_or_else(|| "The offsets do not fit at this anchor".to_owned())?;
        bytes[Widget::value_range(field)].copy_from_slice(&encoded);
    }
    session
        .write(widget.address, &bytes, "where the piece is held", None)
        .map(|_| ())
        .map_err(|_| "The anchor could not be changed".to_owned())
}

#[test]
fn edits_use_the_selected_game_session_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hudtest.map");
    let (bytes, player, _, bitmap) = hud_edit::fixture::build();
    std::fs::write(&path, bytes).unwrap();
    let open = || {
        let mut s = HudSession::open_with(scenario_edit::MapSource::file(&path), "Fixture", None).unwrap();
        s.select(player).unwrap();
        s
    };
    let mut app = App::new();
    app.sandbox_design.sessions[0] = Some(open());
    app.sandbox_design.sessions[2] = Some(open());
    app.sandbox_design.game = 2;
    let key = WidgetKey { kind: WidgetKind::Bitmap, index: 1 };

    edit(&mut app, key, "x0", "-92").unwrap();
    edit(&mut app, key, "show_a", "0x04").unwrap();
    edit(&mut app, key, "bitmap", &format!("0x{:08x}", bitmap.0)).unwrap();
    assert!(edit(&mut app, key, "x0", "32768").is_err());
    assert!(edit(&mut app, key, "rx0", "NaN").is_err());
    assert!(edit(&mut app, key, "bitmap", "invented\\hud\\player").is_err());
    assert!(edit(&mut app, key, "name", "replacement").is_err());
    assert_eq!(
        app.sandbox_design.sessions[0].as_ref().unwrap().hud().unwrap().widget(key).unwrap().offset(Mode::Full),
        (0, -56)
    );

    let session = app.sandbox_design.sessions[2].as_mut().unwrap();
    let meter = session.hud().unwrap().widget(key).unwrap();
    assert_eq!(meter.offset(Mode::Full), (-92, -56));
    assert_eq!(meter.get("show_a"), Some(Value::Int(4)));
    assert_eq!(session.history().count(), 2);
    session.undo().unwrap();
    session.undo().unwrap();
    assert_eq!(session.hud().unwrap().widget(key).unwrap().offset(Mode::Full), (0, -56));
    assert!(!session.is_dirty());
}

#[test]
fn holding_a_piece_to_the_top_centre_keeps_its_position_and_has_one_undo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hudtest.map");
    let (bytes, player, _, _) = hud_edit::fixture::build();
    std::fs::write(&path, bytes).unwrap();
    let mut session = HudSession::open_with(scenario_edit::MapSource::file(&path), "Fixture", None).unwrap();
    session.select(player).unwrap();
    let widget = session.hud().unwrap().widgets[0].clone();
    set_hold(&mut session, &widget, 1, tags::hud_fit::TOP).unwrap();
    let moved = session.hud().unwrap().widget(widget.key).unwrap();
    assert_eq!(held_by(moved.anchor(), moved.flags()), Anchor::Top);
    assert_eq!(fitted_offset(moved, Mode::Full), [272, 0]);
    for mode in Mode::ALL {
        let frame = Frame::for_mode(mode);
        assert_eq!(
            hud_edit::place::widget_point(&frame, widget.anchor(), widget.offset(mode)),
            hud_edit::place::widget_point(&frame, moved.anchor(), moved.offset(mode)),
        );
    }
    assert_eq!(session.history().count(), 1);
    session.undo().unwrap();
    assert_eq!(session.hud().unwrap().widget(widget.key), Some(&widget));
}

#[test]
fn clicking_a_piece_and_typing_an_offset_marks_the_piece_changed() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use dear_imgui_rs::{Condition, Key};

    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut headless = Headless::new([900.0, 600.0], 1.0).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hudtest.map");
    let (bytes, player, _, _) = hud_edit::fixture::build();
    std::fs::write(&path, bytes).unwrap();
    let mut session = HudSession::open_with(scenario_edit::MapSource::file(&path), "Fixture", None).unwrap();
    session.select(player).unwrap();
    let mut view = View::default();
    let state = HudState::default();
    let mut picked = None;
    let draw = |h: &mut Headless, s: &mut HudSession, picked: &mut Option<WidgetKey>, view: &mut View| {
        h.draw(|ui| {
            ui.window("Pieces###sandbox-pieces-test")
                .position([20.0, 20.0], Condition::Always)
                .size([250.0, 440.0], Condition::Always)
                .build(|| {
                    if let Some(next) = piece_rows(ui, s, s.hud().unwrap(), &state, *picked, true, view) {
                        *picked = Some(next);
                    }
                });
            ui.window("Properties###sandbox-properties-test")
                .position([280.0, 20.0], Condition::Always)
                .size([300.0, 440.0], Condition::Always)
                .build(|| {
                    if let Some(w) = picked.and_then(|key| s.hud()?.widget(key)).cloned() {
                        properties(ui, s, &w, state.mode, view);
                    }
                });
        })
        .unwrap();
    };
    let point = |label: &str| {
        let [x0, y0, x1, y1] =
            crate::probe::items().into_iter().find(|item| item.label.ends_with(label)).expect(label).rect;
        [(x0 + x1) / 2.0, (y0 + y1) / 2.0]
    };
    crate::probe::want(vec!["##x0".to_owned()]);
    draw(&mut headless, &mut session, &mut picked, &mut view);
    let at = point("###bitmap-1");
    for down in [false, true, false] {
        headless.mouse(at, down);
        draw(&mut headless, &mut session, &mut picked, &mut view);
    }
    let key = picked.expect("the piece row picked a widget");
    assert_eq!(key, WidgetKey { kind: WidgetKind::Bitmap, index: 1 });
    let at = point("##x0");
    crate::probe::want(Vec::new());
    for down in [false, true, false] {
        headless.mouse(at, down);
        draw(&mut headless, &mut session, &mut picked, &mut view);
    }
    headless.type_text("32");
    draw(&mut headless, &mut session, &mut picked, &mut view);
    headless.hold(Key::Enter, true);
    draw(&mut headless, &mut session, &mut picked, &mut view);
    headless.hold(Key::Enter, false);
    draw(&mut headless, &mut session, &mut picked, &mut view);
    assert_eq!(session.hud().unwrap().widget(key).unwrap().offset(Mode::Full), (32, -56));
    assert!(crate::probe::says("sandbox-pieces-test", "Meter *"));
    assert_eq!(session.history().count(), 1);
}

#[test]
fn the_preview_gate_and_the_behaviour_counts_use_the_widget_masks() {
    let mut bytes = vec![0; WidgetKind::Bitmap.size()];
    bytes[layout::bitmap::STATE..layout::bitmap::STATE_END].copy_from_slice(&hud_edit::fixture::FRAG_STATE);
    let widget = Widget {
        key: WidgetKey { kind: WidgetKind::Bitmap, index: 0 },
        address: 0,
        original: bytes.clone(),
        bytes,
        name: "Frag count".into(),
    };
    let mut st = HudState { gate: true, ..HudState::default() };
    let shown = |st: &HudState| state::shown(widget.state(), st.masks());
    assert!(shown(&st));
    assert_eq!(conditions(&widget, &SHOW), 1);
    st.grenade = Grenade::Plasma;
    assert!(!shown(&st));
}
