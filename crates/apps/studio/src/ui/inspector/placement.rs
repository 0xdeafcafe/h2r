//! The Properties panel for placements (docs/apps/studio/editor-scenario.md,
//! "Properties"): the header that names the selection, then its fields in
//! one aligned column with the controls of [`crate::ui::props`], the same
//! for every kind. With many selected, the fields they share are edited
//! together and a field whose values differ reads "Mixed".
//!
//! Every edit goes through the command layer, as the agent API's do: a
//! field's value as [`Action::EditSelection`] (a drag is one undo step),
//! Reset as [`Action::SetField`] per placement under one merge key, and
//! the commands ([`Action::SnapToGround`], [`Action::FacePoint`],
//! [`Action::SelectMany`] for a flag's group) as themselves.
use dear_imgui_rs::Ui;
use scenario_edit::layout::{FieldDef, FieldType, Role};
use scenario_edit::session::FieldEdit;
use scenario_edit::{BlockKind, Scenario, TagRef, Value};

use super::{InspectorState, axis_component, degrees, field_problem, flag_bits, is_flags, issues, merge_key, section};
use crate::app::interact::{Clip, ClipAction, Source};
use crate::app::props as words;
use crate::app::shortcuts::{self, Command as K};
use crate::app::{Action, App, NavAction, tag_api};
use crate::play::pair::Request;
use crate::theme::{self, icon};
use crate::ui::controls;
use crate::ui::props::{self, Axis, Choice, Edited, Label, Mark};

/// What every row reads besides its own field.
struct Ctx<'a> {
    scenario: &'a Scenario,
    kind: BlockKind,
    index: usize,
    selection: &'a [(BlockKind, usize)],
    /// The tool options' translate and angular steps.
    step: f32,
    angle: f32,
    game: Option<variants::GameType>,
    /// A vector the clipboard holds, for Paste.
    pasted: Option<[f32; 3]>,
}

/// What the rows asked for this frame.
#[derive(Default)]
struct Out {
    edits: Vec<(&'static str, FieldEdit)>,
    actions: Vec<Action>,
    done: bool,
    jump: Option<map::TagId>,
}

/// The facing dial's snap, in degrees (Shift turns freely).
const DIAL_SNAP: f32 = 15.0;

/// Draws the panel and dispatches its edits. Returns whether a reference
/// was followed (the inspector then shows that tag, not this placement's).
pub(super) fn draw(ui: &Ui, fonts: &theme::Fonts, app: &mut App, state: &mut InspectorState, kind: BlockKind, index: usize) -> bool {
    let selection = app.session.selection();
    let Some(scenario) = app.session.scenario() else {
        return false;
    };
    let mut out = Out::default();
    header(ui, fonts, app, scenario, kind, index, &selection, &mut out.actions);

    let pasted = match app.clip() {
        Some(Clip::Text(text)) => words::parse_vector(text),
        Some(Clip::Field { value, .. }) => words::parse_vector(&value.to_string()),
        _ => None,
    };
    let ctx = Ctx {
        scenario,
        kind,
        index,
        selection: &selection,
        step: app.tool_options.nudge,
        angle: app.tool_options.angle_nudge,
        game: crate::viewport::mirror::edited_game_type(app),
        pasted,
    };
    let mut fields = app.session.shared_fields();
    let groups = ["Object", "Transform", "Spawn", "Settings"];
    fields.sort_by_key(|f| groups.iter().position(|&group| group == section(kind, f)));
    let has_position = fields.iter().any(|f| f.role == Role::Position);
    let issues = issues(app);
    let mut resolution = None;
    let mut heading = "";
    let mut expanded = true;
    let _density = theme::density(ui, theme::Density::Compact);
    for f in fields {
        let values = app.session.selection_values(f.name);
        let Some(&first) = values.first() else {
            continue;
        };
        let h = section(kind, f);
        if h != heading {
            if heading == "Transform" && expanded && has_position {
                transform_commands(ui, &mut out.actions);
            }
            expanded = theme::fold(ui, h, true);
            heading = h;
        }
        if !expanded {
            continue;
        }
        let _id = ui.push_id(f.name);
        let disabled = theme::off_if(ui, !f.editable, "This field is read only");
        row(ui, &ctx, f, first, &values, state, &mut out);
        disabled.end();
        for &(k, i) in &selection {
            for issue in issues.placement_field(k, i, f.name) {
                if selection.len() > 1 {
                    ui.text_disabled(tag_api::placement_label(scenario, k, i));
                }
                field_problem(ui, issue, &mut resolution);
            }
        }
    }
    if heading == "Transform" && expanded && has_position {
        transform_commands(ui, &mut out.actions);
    }
    drop(_density);
    if let Some(action) = resolution {
        app.pairing.requests.push(Request::Apply(action));
    }
    // A netgame flag's area (a hill, territory or site), or Convert to area
    // for a retail hill's corners.
    if selection.len() == 1 && kind == BlockKind::NetgameFlags {
        super::area::rows(ui, app, index);
    }
    for (field, edit) in out.edits {
        app.dispatch(Action::EditSelection {
            field: field.to_owned(),
            edit,
            merge: merge_key(&selection, field),
        });
    }
    let seal = out.done || !out.actions.is_empty();
    for action in out.actions {
        app.dispatch(action);
    }
    if seal {
        app.dispatch(Action::SealEdit);
    }
    if let Some(id) = out.jump {
        app.dispatch(Action::Navigate(NavAction::Open(vec![id])));
        return true;
    }
    false
}

/// The header: the type glyph and a readable name, where it sits among
/// its kind, and the commands on the whole placement (previous and next
/// of its kind, frame, copy).
#[allow(clippy::too_many_arguments)]
fn header(
    ui: &Ui,
    fonts: &theme::Fonts,
    app: &App,
    scenario: &Scenario,
    kind: BlockKind,
    index: usize,
    selection: &[(BlockKind, usize)],
    actions: &mut Vec<Action>,
) {
    let single = selection.len() == 1;
    let left = ui.cursor_pos()[0];
    let right = left + ui.content_region_avail()[0];
    let h = theme::control_h();
    let tools = if single { 4.0 } else { 2.0 };
    let tools_w = tools * h + (tools - 1.0) * 2.0;
    let (glyph, name, detail) = if single {
        let t = words::title(scenario, kind, index);
        (theme::type_glyph::placement(kind), t.name, t.detail)
    } else {
        let mut kinds: Vec<BlockKind> = selection.iter().map(|e| e.0).collect();
        kinds.sort();
        kinds.dedup();
        let names: Vec<&str> = kinds.iter().map(|k| scenario.block(*k).def.label).collect();
        (
            (icon::LAYERS, theme::DIM),
            format!("{} placements", selection.len()),
            format!("{}: the fields they share, edited together", names.join(", ")),
        )
    };
    // The name is the object's identity: it wraps rather than cuts. When
    // it does not fit beside the tools, the tools take their own line
    // under it, right-aligned.
    let beside = {
        let _title = ui.push_font(fonts.title);
        ui.align_text_to_frame_padding();
        theme::type_glyph::lead(ui, glyph);
        let beside = ui.cursor_pos()[0] + ui.calc_text_size(&name)[0] <= right - tools_w - 8.0;
        let _wrap = ui.push_text_wrap_pos(if beside { 0.0 } else { right });
        ui.text(&name);
        beside
    };
    if beside {
        ui.same_line_with_pos(right - tools_w);
    } else {
        ui.set_cursor_pos([right - tools_w, ui.cursor_pos()[1]]);
    }
    let blocks = scenario.block(kind).len();
    if single {
        let around = words::neighbours(blocks, index);
        let off = theme::off_if(ui, around.is_none(), "No other placement of this kind");
        let noun = scenario.block(kind).def.label;
        if theme::chevron_button(ui, "props-previous", &format!("Previous of {noun}"), theme::Chevron::Left)
            && let Some((prev, _)) = around
        {
            actions.push(Action::Select(Some((kind, prev))));
            actions.push(Action::FocusSelected);
        }
        ui.same_line_with_spacing(0.0, 2.0);
        if theme::chevron_button(ui, "props-next", &format!("Next of {noun}"), theme::Chevron::Right)
            && let Some((_, next)) = around
        {
            actions.push(Action::Select(Some((kind, next))));
            actions.push(Action::FocusSelected);
        }
        off.end();
        ui.same_line_with_spacing(0.0, 2.0);
    }
    if controls::tool(ui, icon::FOCUS, "props-frame", false, false) {
        actions.push(Action::FocusSelected);
    }
    ui.set_item_tooltip("Frame the selection (F)");
    ui.same_line_with_spacing(0.0, 2.0);
    if controls::tool(ui, icon::COPY, "props-copy", false, false) {
        actions.push(Action::Clipboard(ClipAction::Copy(Source::Selection)));
    }
    ui.set_item_tooltip("Copy the placement (Cmd+C). Paste puts a copy at the pointer (Cmd+V)");

    // Where it sits, ending in the block and index (`Netgame flags #0`):
    // faint, wrapped so the index is never cut away.
    {
        let _wrap = ui.push_text_wrap_pos(0.0);
        theme::caption_label(ui, &detail);
    }
    let named: usize = selection.iter().map(|&(k, i)| scenario.names_of(k, i).len()).sum();
    if named > 0 {
        // Worth knowing, not a problem: said in blue, with what it means.
        let names = if named == 1 { "a scenario object name".to_owned() } else { format!("{named} scenario object names") };
        controls::note(ui, &format!("{}  Scripts reach it by {names}", icon::INFO), Some(theme::INFO));
        ui.set_item_tooltip("Scripts find it by this name; delete it and a script that uses it fails");
    }
    // Creation fields reach a running game on its next spawn: said only
    // while a game is linked, where it matters.
    if app.pairing.link.is_some() {
        theme::link_badge(ui, crate::play::LinkTone::View, crate::play::tag_sync::Effect::NextSpawn.chip());
        ui.set_item_tooltip("Creation fields apply on the next spawn");
    }
}

/// The Transform section's commands on the whole selection.
fn transform_commands(ui: &Ui, actions: &mut Vec<Action>) {
    props::indent(ui);
    if controls::ghost(ui, "Snap to ground", "props-ground") {
        actions.push(Action::SnapToGround { align: None });
    }
    ui.set_item_tooltip("Put each selected placement on the surface straight below it (End)");
    ui.same_line_with_spacing(0.0, 4.0);
    if controls::ghost(ui, "Face camera", "props-face") {
        actions.push(Action::FacePoint(None));
    }
    ui.set_item_tooltip("Turn each selected placement to face the camera");
}

/// The value the map shipped, as the reset mark names it, when it
/// differs from what a selected placement holds now: `None` when none
/// was changed (or none came with the map).
fn shipped(ctx: &Ctx, f: &FieldDef, values: &[Value]) -> Option<String> {
    let mut first = None;
    let mut changed = false;
    for (&(k, i), now) in ctx.selection.iter().zip(values) {
        let Some(was) = ctx.scenario.shipped(k, i, f.name) else {
            continue;
        };
        first.get_or_insert(was);
        changed |= was != *now;
    }
    let was = first.filter(|_| changed)?;
    Some(if ctx.selection.len() > 1 { "each one's own".to_owned() } else { shown(f, was) })
}

/// A value as the reset mark's tooltip says it.
fn shown(f: &FieldDef, v: Value) -> String {
    match (f.role, v) {
        (Role::Position, Value::Vec3(p)) => words::vector_text(p),
        (Role::Rotation, Value::Vec3(r)) => format!("{:.1}°, {:.1}°, {:.1}°", degrees(r[2]), degrees(-r[1]), degrees(r[0])),
        (Role::Facing, Value::Float(x)) => format!("{:.1}°", degrees(x)),
        (_, Value::Float(x)) => format!("{x}"),
        (_, Value::Int(x)) if f.name == "team" => words::team_name(x),
        (_, Value::Int(x)) if words::is_half_turn(f) => half_turn_text(x),
        (_, Value::Int(x)) => x.to_string(),
        (_, Value::Vec3(p)) => words::vector_text(p),
        (_, Value::Tag(r)) if r.is_none() => "none".to_owned(),
        (_, Value::Tag(_)) => "its first reference".to_owned(),
    }
}

/// A decal's angle byte in degrees.
fn half_turn_text(raw: i64) -> String {
    format!("{:.1}°", words::half_turn_degrees(raw))
}

/// Reset: every selected placement's own shipped value, one undo step.
fn reset(ctx: &Ctx, f: &FieldDef, out: &mut Out) {
    let key = merge_key(ctx.selection, &format!("reset-{}", f.name));
    for &(block, index) in ctx.selection {
        if let Some(value) = ctx.scenario.shipped(block, index, f.name) {
            out.actions.push(Action::SetField { block, index, field: f.name.to_owned(), value, merge: Some(key) });
        }
    }
}

/// A palette or tag reference's shown name and glyph mark, shared by the
/// row's label placement and its value menu.
fn reference_preview(ctx: &Ctx, f: &FieldDef, first: Value, mixed: bool) -> Option<(String, Mark)> {
    if mixed {
        return Some(("Mixed".to_owned(), Mark::None));
    }
    let shown = |r: TagRef| {
        (tag_api::path_name(ctx.scenario.tag_name(r.id).unwrap_or(""), r.group), glyph(theme::type_glyph::tag(r.group)))
    };
    match (f.role, first) {
        (Role::PaletteIndex, Value::Int(x)) => {
            let palette = &ctx.scenario.block(ctx.kind).palette;
            let entry = usize::try_from(x).ok().and_then(|i| palette.get(i)).filter(|r| !r.is_none());
            Some(match entry {
                Some(r) => shown(*r),
                None if x < 0 => ("None".into(), Mark::None),
                None => (format!("Missing entry {x}"), Mark::None),
            })
        }
        (_, Value::Tag(r)) => Some(if r.is_none() { ("None".into(), Mark::None) } else { shown(r) }),
        _ => None,
    }
}

/// The row of field `f`, whose first selected value is `first`.
#[allow(clippy::too_many_arguments)]
fn row(ui: &Ui, ctx: &Ctx, f: &'static FieldDef, first: Value, values: &[Value], state: &mut InspectorState, out: &mut Out) {
    let mixed = values.iter().any(|v| *v != first);
    let flag_type = (ctx.kind == BlockKind::NetgameFlags)
        .then(|| ctx.scenario.get(ctx.kind, ctx.index, "type").ok().and_then(Value::as_int))
        .flatten();
    let text = words::label(ctx.kind, f, flag_type);
    let help = words::help(ctx.kind, f, flag_type);
    let was = shipped(ctx, f, values);
    let menu_id = format!("##row-menu-{}", f.name);
    if f.name == "name index" {
        let name = tag_api::placement_name(ctx.scenario, ctx.kind, ctx.index);
        let differ = ctx.selection.iter().any(|&(k, i)| tag_api::placement_name(ctx.scenario, k, i) != name);
        props::label(ui, f.name, &Label { text: &text, unit: "", help: &help, mixed: differ, shipped: None });
        match name {
            Some(name) if !differ => ui.text(name),
            _ if differ => ui.text_disabled("Mixed"),
            _ => ui.text_disabled("Unnamed"),
        }
        ui.set_item_tooltip(format!("Name index {}", first.as_int().unwrap_or(-1)));
        return;
    }
    if is_flags(f) {
        // A checkbox per bit under its own fold, as before: the schema
        // names no bit.
        let x = first.as_int().unwrap_or(0);
        let count = (x as u32).count_ones();
        let title = format!("{text} · {count} set{}", if mixed { ", mixed" } else { "" });
        if theme::fold(ui, format!("{title}###{}-bits", f.name), false)
            && let Some(e) = flag_bits(ui, f, x, values)
        {
            out.edits.push((f.name, e));
        }
        return;
    }
    let label = Label { text: &text, unit: words::unit(f), help: &help, mixed, shipped: was.as_deref() };
    let reserve = 2.0 * (theme::control_h() + 2.0);
    let preview = reference_preview(ctx, f, first, mixed);
    let hit = match (f.role, &preview) {
        (Role::Position | Role::Rotation, _) => props::transform_label(ui, f.name, &label),
        (_, Some((shown, mark))) => props::menu_label(ui, f.name, &label, shown, *mark, reserve),
        _ => props::label(ui, f.name, &label),
    };
    if hit.reset {
        reset(ctx, f, out);
    }
    let mut menu = hit.menu;
    match (f.role, first) {
        (Role::Position, Value::Vec3(v)) => {
            let axis = |k: usize, letter| Axis {
                id: format!("##{}-{k}", f.name),
                value: v[k],
                mixed: values.iter().any(|x| x.as_vec3().is_some_and(|x| x[k] != v[k])),
                letter,
                tip: "",
            };
            let decimals = if ctx.step < 0.05 { 3 } else { 2 };
            let e = props::transform_axes(ui, &[axis(0, "X"), axis(1, "Y"), axis(2, "Z")], (ctx.step * 0.5).max(0.001), decimals);
            take(e, out, |(k, x)| (f.name, FieldEdit::Component(k, x)));
            menu |= e.menu;
        }
        (Role::Rotation, Value::Vec3(v)) => {
            let tips = ["Roll", "Pitch (down is positive in the map)", "Yaw"];
            let axis = |axis: usize, letter| {
                let (k, sign) = axis_component(true, axis);
                Axis {
                    id: format!("##{}-{k}", f.name),
                    value: degrees(sign * v[k]),
                    mixed: values.iter().any(|x| x.as_vec3().is_some_and(|x| x[k] != v[k])),
                    letter,
                    tip: tips[axis],
                }
            };
            let e = props::transform_axes(ui, &[axis(0, "X"), axis(1, "Y"), axis(2, "Z")], 0.5, 1);
            take(e, out, |(axis, x)| {
                let (k, sign) = axis_component(true, axis);
                (f.name, FieldEdit::Component(k, sign * x.to_radians()))
            });
            menu |= e.menu;
        }
        (Role::Facing, Value::Float(x)) => {
            let d = degrees(x);
            let size = ui.frame_height();
            let (turned, ended) = props::dial(ui, &format!("{}-dial", f.name), d, DIAL_SNAP, size);
            menu |= props::right_clicked(ui);
            if let Some(deg) = turned {
                out.edits.push((f.name, FieldEdit::Set(Value::Float(deg.to_radians()))));
            }
            out.done |= ended;
            ui.same_line_with_spacing(0.0, 4.0);
            let e = props::number(ui, &format!("##{}-facing", f.name), d, mixed, 0.0, 0.5, 1);
            take(e, out, |(_, deg)| (f.name, FieldEdit::Set(Value::Float(deg.to_radians()))));
            menu |= e.menu;
        }
        (Role::Scale, Value::Float(x)) => {
            let s = if x == 0.0 { 1.0 } else { x };
            let e = props::number(ui, &format!("##{}-scale", f.name), s, mixed, 0.0, 0.01, 2);
            take(e, out, |(_, s)| (f.name, FieldEdit::Set(Value::Float(s.clamp(0.01, 100.0)))));
            menu |= e.menu;
        }
        (Role::PaletteIndex, Value::Int(x)) => {
            let palette = &ctx.scenario.block(ctx.kind).palette;
            let entry = |i: i64| usize::try_from(i).ok().and_then(|i| palette.get(i)).filter(|r| !r.is_none());
            let choice = |i: i64| match entry(i) {
                Some(r) => Choice {
                    value: i,
                    text: tag_api::path_name(ctx.scenario.tag_name(r.id).unwrap_or(""), r.group),
                    note: i.to_string(),
                    group: String::new(),
                    mark: glyph(theme::type_glyph::tag(r.group)),
                },
                None => Choice {
                    value: i,
                    text: if i < 0 { "None".into() } else { format!("Missing entry {i}") },
                    note: String::new(),
                    group: String::new(),
                    mark: Mark::None,
                },
            };
            let choices: Vec<Choice> = (-1..palette.len() as i64).map(choice).collect();
            let target = entry(x).copied().filter(|r| !mixed && ctx.scenario.tags.contains_key(&r.id));
            let (shown_text, shown_mark) = preview.clone().unwrap_or_default();
            if let Some(i) = props::menu(ui, &format!("{}-palette", f.name), &shown_text, shown_mark, "", (!mixed).then_some(x), &choices, &mut state.search, reserve) {
                out.edits.push((f.name, FieldEdit::Set(Value::Int(i))));
                out.done = true;
            }
            menu |= props::right_clicked(ui);
            reference_tools(ui, f, target.map(|r| r.id), x == -1 && !mixed, Value::Int(-1), out);
        }
        (_, Value::Tag(r)) => {
            let text = |r: TagRef| tag_api::path_name(ctx.scenario.tag_name(r.id).unwrap_or(""), r.group);
            let mut tags: Vec<(TagRef, String)> = ctx
                .scenario
                .tags
                .iter()
                .filter(|(_, t)| scenario_edit::layout::ITEM_GROUPS.contains(&t.group.0))
                .map(|(&id, t)| {
                    let o = TagRef { group: t.group, id };
                    (o, text(o))
                })
                .collect();
            tags.sort_by(|a, b| a.1.cmp(&b.1));
            // A menu choice is a number: the position in this list.
            let choices: Vec<Choice> = std::iter::once(Choice {
                value: -1,
                text: "None".into(),
                note: String::new(),
                group: String::new(),
                mark: Mark::None,
            })
            .chain(tags.iter().enumerate().map(|(i, (o, t))| Choice {
                value: i as i64,
                text: t.clone(),
                note: crate::app::kinds::group_id(o.group).to_string(),
                group: String::new(),
                mark: glyph(theme::type_glyph::tag(o.group)),
            }))
            .collect();
            let at = if r.is_none() { Some(-1) } else { tags.iter().position(|(o, _)| *o == r).map(|i| i as i64) };
            let (shown_text, shown_mark) = preview.unwrap_or_default();
            if let Some(i) = props::menu(ui, &format!("{}-tag", f.name), &shown_text, shown_mark, "", at.filter(|_| !mixed), &choices, &mut state.search, reserve) {
                let picked = usize::try_from(i).ok().and_then(|i| tags.get(i)).map_or(TagRef::NONE, |t| t.0);
                out.edits.push((f.name, FieldEdit::Set(Value::Tag(picked))));
                out.done = true;
            }
            menu |= props::right_clicked(ui);
            let target = (!mixed && !r.is_none() && ctx.scenario.tags.contains_key(&r.id)).then_some(r.id);
            reference_tools(ui, f, target, r.is_none() && !mixed, Value::Tag(TagRef::NONE), out);
        }
        (_, Value::Int(x)) if ctx.kind == BlockKind::NetgameFlags && f.name == "type" => {
            let choices = flag_type_choices(ctx.game);
            let shown_text = if mixed { "Mixed".to_owned() } else { words::flag_type_label(x) };
            let mark = if mixed { Mark::None } else { flag_type_mark(x) };
            if let Some(v) = props::menu(ui, "flag-type", &shown_text, mark, "", (!mixed).then_some(x), &choices, &mut state.search, 0.0) {
                out.edits.push((f.name, FieldEdit::Set(Value::Int(v))));
                out.done = true;
            }
            menu |= props::right_clicked(ui);
        }
        (_, Value::Int(x)) if ctx.kind == BlockKind::NetgameFlags && f.name == "flags" => {
            let choices: Vec<Choice> = words::FLAG_RULES
                .map(|v| Choice {
                    value: v,
                    text: words::flag_rules_label(v),
                    note: v.to_string(),
                    group: String::new(),
                    mark: Mark::None,
                })
                .collect();
            let shown_text = if mixed { "Mixed".to_owned() } else { words::flag_rules_label(x) };
            if let Some(v) = props::menu(ui, "flag-rules", &shown_text, Mark::None, "", (!mixed).then_some(x), &choices, &mut state.search, 0.0) {
                out.edits.push((f.name, FieldEdit::Set(Value::Int(v))));
                out.done = true;
            }
            menu |= props::right_clicked(ui);
        }
        (_, Value::Int(x)) if f.name == "team" => {
            let mut values: Vec<i64> = words::team_choices(ctx.kind);
            if !values.contains(&x) {
                values.push(x);
            }
            let choices: Vec<Choice> = values
                .into_iter()
                .map(|t| Choice {
                    value: t,
                    text: words::team_name(t),
                    note: t.to_string(),
                    group: String::new(),
                    mark: Mark::Swatch(words::team_swatch(t)),
                })
                .collect();
            let (shown_text, mark) = if mixed {
                ("Mixed".to_owned(), Mark::None)
            } else {
                (words::team_name(x), Mark::Swatch(words::team_swatch(x)))
            };
            if let Some(v) = props::menu(ui, "team", &shown_text, mark, "", (!mixed).then_some(x), &choices, &mut state.search, 0.0) {
                out.edits.push((f.name, FieldEdit::Set(Value::Int(v))));
                out.done = true;
            }
            menu |= props::right_clicked(ui);
        }
        (_, Value::Int(x)) if ctx.kind == BlockKind::NetgameFlags && f.name == "identifier" => {
            let (v, e) = props::integer(ui, &format!("##{}-int", f.name), x, mixed, 72.0, (-0x8000, 0x7fff));
            if let Some(v) = v {
                out.edits.push((f.name, FieldEdit::Set(Value::Int(v))));
            }
            out.done |= e.done;
            menu |= e.menu;
            let group = ctx.scenario.flag_group(ctx.index);
            let ty = flag_type.unwrap_or(-1);
            let next = ctx.scenario.next_free_identifier(ty);
            ui.same_line_with_spacing(0.0, 8.0);
            ui.align_text_to_frame_padding();
            let at = group.iter().position(|&i| i == ctx.index).map_or(0, |p| p + 1);
            let says = match group.len() {
                0 | 1 => "Only this one".to_owned(),
                n => format!("{at} of {n} flags"),
            };
            ui.text_colored(theme::FAINT, &says);
            ui.set_item_tooltip(format!("The flags with this {} and type: {:?}", text.to_lowercase(), group));
            props::indent(ui);
            let off = theme::off_if(ui, group.len() <= 1, "No other flag shares this type");
            if controls::ghost(ui, &format!("Select all {}", group.len()), "props-group") {
                out.actions.push(Action::SelectMany(group.iter().map(|&i| (ctx.kind, i)).collect()));
            }
            off.end();
            ui.set_item_tooltip("Select every flag of the group, this one first");
            ui.same_line_with_spacing(0.0, 4.0);
            let off = theme::off_if(ui, next == x && !mixed, "Already the first free number");
            if controls::ghost(ui, &format!("Next free: {next}"), "props-next-free") {
                out.edits.push((f.name, FieldEdit::Set(Value::Int(next))));
                out.done = true;
            }
            off.end();
            ui.set_item_tooltip(format!("Set it to {next}, the first {} no flag of this type uses", text.to_lowercase()));
        }
        (_, Value::Int(x)) if words::is_half_turn(f) => {
            let (v, e) = props::half_turn(ui, &format!("##{}-turn", f.name), x, mixed);
            if let Some(v) = v {
                out.edits.push((f.name, FieldEdit::Set(Value::Int(v))));
            }
            out.done |= e.done;
            menu |= e.menu;
        }
        (_, Value::Int(x)) => {
            let (lo, hi) = match f.ty {
                FieldType::U8 => (0i64, 0xff),
                FieldType::I16 => (-0x8000, 0x7fff),
                FieldType::U16 => (0, 0xffff),
                _ => (0, 0xffff_ffff),
            };
            let (v, e) = props::integer(ui, &format!("##{}-int", f.name), x, mixed, 0.0, (lo, hi));
            if let Some(v) = v {
                out.edits.push((f.name, FieldEdit::Set(Value::Int(v))));
            }
            out.done |= e.done;
            menu |= e.menu;
            if f.name == "respawn time" && x == 0 && !mixed {
                ui.set_item_tooltip("0: the collection's default");
            }
        }
        (_, Value::Float(x)) => {
            let e = props::number(ui, &format!("##{}-float", f.name), x, mixed, 0.0, 0.01, 3);
            take(e, out, |(_, x)| (f.name, FieldEdit::Set(Value::Float(x))));
            menu |= e.menu;
        }
        (_, Value::Vec3(v)) => {
            let axis = |k: usize, letter| Axis {
                id: format!("##{}-{k}", f.name),
                value: v[k],
                mixed: values.iter().any(|x| x.as_vec3().is_some_and(|x| x[k] != v[k])),
                letter,
                tip: "",
            };
            let e = props::axes(ui, &[axis(0, "X"), axis(1, "Y"), axis(2, "Z")], 0.05, 2);
            take(e, out, |(k, x)| (f.name, FieldEdit::Component(k, x)));
            menu |= e.menu;
        }
    }
    if menu {
        ui.open_popup(&menu_id);
    }
    row_menu(ui, ctx, f, first, was.is_some(), &menu_id, out);
}

/// A number row's edit into the panel's edits.
fn take(e: Edited, out: &mut Out, edit: impl FnOnce((usize, f32)) -> (&'static str, FieldEdit)) {
    if let Some(changed) = e.changed {
        out.edits.push(edit(changed));
    }
    out.done |= e.done;
}

fn glyph((shape, colour): theme::type_glyph::Glyph) -> Mark {
    Mark::Glyph(shape, colour)
}

/// A flag type's mark: its mode's glyph in the flags' colour.
fn flag_type_mark(ty: i64) -> Mark {
    let colour = theme::type_glyph::placement(BlockKind::NetgameFlags).1;
    let shape = match ty {
        0 | 1 => icon::FLAG,
        2 | 3 => icon::ZAP,
        4 => icon::CROSSHAIR,
        7 => icon::SEND,
        8 => icon::INBOX,
        10 => icon::SHIELD,
        11..=18 => icon::FOCUS,
        _ => icon::FILE,
    };
    Mark::Glyph(shape, colour)
}

/// The flag type menu: the edited game type's types first, then every
/// other under its mode.
fn flag_type_choices(game: Option<variants::GameType>) -> Vec<Choice> {
    let first = game.filter(|g| !matches!(g, variants::GameType::Script | variants::GameType::Other(_)));
    let choice = |ty: i64, group: String| Choice {
        value: ty,
        text: words::flag_type_label(ty),
        note: ty.to_string(),
        group,
        mark: flag_type_mark(ty),
    };
    let mut out = Vec::new();
    if let Some(g) = first {
        let group = format!("For {}", g.label());
        out.extend(words::FLAG_TYPES.filter(|&ty| words::flag_type_serves(ty, Some(g))).map(|ty| choice(ty, group.clone())));
    }
    for mode in words::FLAG_MODES {
        out.extend(
            words::FLAG_TYPES
                .filter(|&ty| words::flag_mode(ty) == mode)
                .filter(|&ty| first.is_none_or(|g| !words::flag_type_serves(ty, Some(g))))
                .map(|ty| choice(ty, mode.to_owned())),
        );
    }
    out
}

/// Open and Clear after a reference's menu, as icons.
fn reference_tools(ui: &Ui, f: &'static FieldDef, target: Option<map::TagId>, empty: bool, clear: Value, out: &mut Out) {
    ui.same_line_with_spacing(0.0, 2.0);
    let off = theme::off_if(ui, target.is_none(), "Nothing to open: no tag is set");
    if controls::tool(ui, icon::FOLDER_OPEN, &format!("open-{}", f.name), false, false) {
        out.jump = target;
    }
    off.end();
    ui.set_item_tooltip("Open the tag it names");
    ui.same_line_with_spacing(0.0, 2.0);
    let off = theme::off(ui, if !f.editable { Some("This field is read only") } else if empty { Some("Nothing to clear") } else { None });
    if controls::tool(ui, icon::CLOSE, &format!("clear-{}", f.name), false, false) {
        out.edits.push((f.name, FieldEdit::Set(clear)));
        out.done = true;
    }
    off.end();
    ui.set_item_tooltip("Clear it");
}

/// A menu row of the right-click menu, with its icon.
fn entry<'a>(label: &'a str, glyph: &'a str) -> theme::MenuEntry<'a> {
    theme::MenuEntry::new(label).icon(glyph)
}

/// The row's right-click menu: copy and paste a vector, quick values,
/// the Transform commands, and Reset.
#[allow(clippy::too_many_arguments)]
fn row_menu(ui: &Ui, ctx: &Ctx, f: &'static FieldDef, first: Value, edited: bool, id: &str, out: &mut Out) {
    let Some(_menu) = crate::ui::controls::begin_popup_below(ui, id) else {
        return;
    };
    let copy = |text: String| Action::Clipboard(ClipAction::Copy(Source::Text(text)));
    match (f.role, first) {
        (Role::Position, Value::Vec3(v)) => {
            if entry("Copy position", icon::COPY).show(ui) {
                out.actions.push(copy(words::vector_text(v)));
            }
            let why = if !f.editable { Some("This field is read only") } else if ctx.pasted.is_none() { Some("Copy a position first") } else { None };
            if entry("Paste position", icon::PLUS).why(why).show(ui)
                && let Some(p) = ctx.pasted
            {
                out.edits.push((f.name, FieldEdit::Set(Value::Vec3(p))));
                out.done = true;
            }
            let snap = shortcuts::text(K::SnapToGround);
            if entry("Snap to ground", icon::CROSSHAIR).key(&snap).show(ui) {
                out.actions.push(Action::SnapToGround { align: None });
            }
        }
        (Role::Rotation, Value::Vec3(r)) => {
            let shown = [degrees(r[2]), degrees(-r[1]), degrees(r[0])];
            if entry("Copy turn", icon::COPY).show(ui) {
                out.actions.push(copy(words::vector_text(shown)));
            }
            let why = if !f.editable { Some("This field is read only") } else if ctx.pasted.is_none() { Some("Copy a turn first") } else { None };
            if entry("Paste turn", icon::PLUS).why(why).show(ui)
                && let Some([x, y, z]) = ctx.pasted
            {
                let stored = [z.to_radians(), -y.to_radians(), x.to_radians()];
                out.edits.push((f.name, FieldEdit::Set(Value::Vec3(stored))));
                out.done = true;
            }
            if entry("Level it (pitch and roll 0)", icon::ROTATE).show(ui) {
                out.edits.push((f.name, FieldEdit::Component(1, 0.0)));
                out.edits.push((f.name, FieldEdit::Component(2, 0.0)));
                out.done = true;
            }
            if entry("Face camera", icon::EYE).show(ui) {
                out.actions.push(Action::FacePoint(None));
            }
        }
        (Role::Facing, _) => {
            for (name, deg) in [("Face +X (0°)", 0.0f32), ("Face +Y (90°)", 90.0), ("Face −X (180°)", 180.0), ("Face −Y (−90°)", -90.0)] {
                if entry(name, icon::ROTATE).show(ui) {
                    out.edits.push((f.name, FieldEdit::Set(Value::Float(deg.to_radians()))));
                    out.done = true;
                }
            }
            let left = format!("Turn {}° left", ctx.angle);
            if entry(&left, icon::ROTATE).show(ui) {
                out.edits.push((f.name, FieldEdit::Set(Value::Float(turned(first, ctx.angle)))));
                out.done = true;
            }
            let right = format!("Turn {}° right", ctx.angle);
            if entry(&right, icon::ROTATE).show(ui) {
                out.edits.push((f.name, FieldEdit::Set(Value::Float(turned(first, -ctx.angle)))));
                out.done = true;
            }
            if entry("Face camera", icon::EYE).show(ui) {
                out.actions.push(Action::FacePoint(None));
            }
        }
        (_, Value::Int(x)) => {
            let text = if words::is_half_turn(f) { half_turn_text(x) } else { x.to_string() };
            if entry(&format!("Copy {text}"), icon::COPY).show(ui) {
                out.actions.push(copy(text.trim_end_matches('°').to_owned()));
            }
        }
        (_, Value::Float(x)) if entry(&format!("Copy {x}"), icon::COPY).show(ui) => {
            out.actions.push(copy(x.to_string()));
        }
        _ => {}
    }
    ui.separator();
    let why = if !f.editable { Some("This field is read only") } else if !edited { Some("Already the map's value") } else { None };
    if entry("Reset to the map's value", icon::UNDO).why(why).danger().show(ui) {
        reset(ctx, f, out);
    }
}

/// A facing value turned by `deg` degrees, in radians.
fn turned(v: Value, deg: f32) -> f32 {
    let now = v.as_f32().unwrap_or(0.0);
    words::snap_degrees(degrees(now) + deg, 0.0).to_radians()
}
