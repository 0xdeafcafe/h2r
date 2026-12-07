//! The scenario inspector: the selection's fields, typed, edited together
//! when many placements are selected.
//!
//! - Position and rotation as X, Y and Z in world units and degrees;
//!   a facing in degrees; scale (0 reads as 1).
//! - The palette entry and the item reference as searchable combos.
//! - Flags fields as a checkbox per bit.
//! - A netgame flag's type by its viewport label or raw value, and its team.
//! - Netgame equipment's spawn settings under their own heading.
//!
//! With many selected, only the fields every one has are shown; a field
//! whose values differ says so, and an edit writes only what was touched
//! (one component of a vector, one bit of flags) to each. Every edit is one
//! undo step; a drag is one step however long.
mod area;

use crate::ui::controls;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use dear_imgui_rs::Ui;
use map::TagId;
use scenario_edit::geometry::flag_type_name;
use scenario_edit::layout::{FieldDef, FieldType, Role};
use scenario_edit::session::FieldEdit;
use scenario_edit::{BlockKind, Scenario, TagRef, Value};

use crate::app::mods::{ChangedBy, changed_by};
use crate::app::tag_api::{self, Chain, Node};
use crate::app::tag_doc::Access;
use crate::app::{Action, App, Doc, NavAction, NavLocation, Selection, TagDoc};
use crate::fields;
use crate::play::issues::{Issue, IssueIndex, Kind};
use crate::play::pair::Request;
use crate::play::{Apply, LinkTone};
use crate::app::panel_state::Panel;
use crate::ui::states;
use crate::theme::{self, icon};

/// Text typed into the searchable combos.
#[derive(Default)]
pub struct InspectorState {
    search: String,
    tag_panel: fields::PanelState,
    chain: Option<(u64, TagId, &'static str, Chain)>,
    tag_world: Option<u64>,
    focus: Option<(TagId, String)>,
    /// The where-used answer per tag, as computed for the document's
    /// revision and the scenario's block layout: what the chain's node
    /// headers count and the Where this is used lists draw. A palette
    /// field edit changes the answer without changing either; `tag.uses`
    /// always reads the live one.
    used: Option<(u64, u64, HashMap<TagId, tag_api::Uses>)>,
    /// The packages with a patch on each tag of the chain, in load order
    /// (`app::mods::changed_by`), read when the document's revision moves:
    /// a change to the packages by the API shows at the next edit or reopen.
    changed: Option<(u64, HashMap<TagId, Vec<ChangedBy>>)>,
}

/// A field's heading in the inspector.
pub fn section(kind: BlockKind, f: &FieldDef) -> &'static str {
    match f.role {
        Role::Position | Role::Rotation | Role::Facing | Role::Scale => "Transform",
        Role::PaletteIndex => "Object",
        Role::Plain if f.ty == FieldType::TagRef || f.name == "name index" => "Object",
        Role::Plain if kind == BlockKind::NetgameEquipment => "Spawn",
        Role::Plain => "Settings",
    }
}

/// Degrees shown for an angle in radians, in (-180, 180].
pub fn degrees(rad: f32) -> f32 {
    let d = rad.to_degrees() % 360.0;
    if d > 180.0 {
        d - 360.0
    } else if d <= -180.0 {
        d + 360.0
    } else {
        d
    }
}

/// Whether a field is drawn as a checkbox per bit.
pub fn is_flags(f: &FieldDef) -> bool {
    f.ty == FieldType::U32 && f.name.contains("flags")
}

fn merge_key(selection: &[(BlockKind, usize)], field: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ("studio-inspector", selection, field).hash(&mut h);
    h.finish()
}

pub(crate) fn issues(app: &App) -> &IssueIndex {
    app.pairing
        .link
        .as_ref()
        .map_or(IssueIndex::empty(), |link| link.issues.as_ref())
}

fn field_mark(kind: Kind) -> Option<(LinkTone, &'static str)> {
    match kind {
        Kind::Refused => Some((LinkTone::Error, "Refused")),
        Kind::Mismatch => Some((LinkTone::Warn, "Changed in game")),
        _ => None,
    }
}

pub(super) fn marked_row<T>(
    ui: &Ui,
    label: String,
    issue: Option<&Issue>,
    draw: impl FnOnce(String) -> T,
) -> T {
    if let Some(issue) = issue
        && let Some((tone, mark)) = field_mark(issue.kind)
    {
        let _colour =
            ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::link_colour(tone));
        let row = draw(format!("{label}  [{mark}]"));
        ui.set_item_tooltip("See Pending for details");
        row
    } else {
        draw(label)
    }
}

fn field_problem(ui: &Ui, issue: &Issue, resolution: &mut Option<Apply>) {
    let Some((tone, mark)) = field_mark(issue.kind) else {
        return;
    };
    theme::link_badge(ui, tone, mark);
    ui.text_wrapped(&issue.text);
    if issue.kind == Kind::Mismatch && let Some(at) = issue.at {
        let _id = ui.push_id(at as usize);
        if controls::ghost(ui, "Take the game's value", "take") {
            *resolution = Some(Apply::Take(at));
        }
        ui.same_line();
        if controls::ghost(ui, "Overwrite", "overwrite") {
            *resolution = Some(Apply::Overwrite(at));
        }
    }
}

pub(super) fn tag_field_marks<'a>(
    ui: &'a Ui,
    issues: &'a IssueIndex,
    resolution: &'a mut Option<Apply>,
) -> impl FnMut(TagId, u32) + 'a {
    move |tag, at| {
        for issue in issues.tag_field(tag, at) {
            field_problem(ui, issue, resolution);
        }
    }
}

/// The selected trigger volume: its frame, size and what names it, read
/// only.
fn volume(ui: &Ui, fonts: &theme::Fonts, app: &mut App, index: usize) {
    use scenario_edit::volumes::{Holder, VolumeKind};
    let Some(volumes) = app.session.volumes() else {
        return;
    };
    let v = volumes.triggers[index].clone();
    let f = ui.push_font(fonts.title);
    ui.text(format!("{}  {}", icon::BOX, volumes.label(index)));
    f.pop();
    let kinds: Vec<&str> = volumes
        .kinds(index)
        .into_iter()
        .map(|k| scenario_edit::layers::LayerId::Volume(k).label())
        .collect();
    ui.text_disabled(format!("Trigger volume #{index}   {}", kinds.join(", ")));
    let holders = volumes.holders(index);
    let mut actions = Vec::new();
    if v.in_world() {
        if ui.button(format!("{} Frame", icon::FOCUS)) {
            actions.push(Action::FocusSelected);
        }
        ui.same_line();
    } else {
        ui.text_wrapped(
            "Its frame is relative to a placed object, which only a running game places, \
             so it is not drawn.",
        );
    }
    let refusal = app
        .session
        .volume_remove_refusal(VolumeKind::Trigger, index);
    let d = ui.begin_disabled_with_cond(refusal.is_some());
    if ui.button(format!("{} Delete", icon::TRASH)) {
        actions.push(Action::RemoveVolume(VolumeKind::Trigger, index));
    }
    d.end();
    if let Some(why) = &refusal {
        ui.set_item_tooltip(why);
    }
    let locked = app
        .session
        .scenario()
        .and_then(|s| s.volume_refusal(VolumeKind::Trigger));

    theme::section(ui, "Box");
    let d = ui.begin_disabled_with_cond(locked.is_some() || !v.in_world());
    let (edited, done) = volume_box(ui, &v.frame);
    d.end();
    if let Some(why) = &locked {
        ui.text_disabled(why);
    }
    let xyz = |p: [f32; 3]| format!("{:.3}, {:.3}, {:.3}", p[0], p[1], p[2]);
    for (label, value) in [
        ("Origin (corner)", xyz(v.frame.origin)),
        ("Forward", xyz(v.frame.forward)),
        ("Up", xyz(v.frame.up)),
    ] {
        ui.label_text(label, value);
    }
    if let Some(parent) = v.parent {
        ui.label_text("Parent object name", parent.to_string());
    }
    theme::section(ui, "Uses");
    if v.in_world() {
        bsp_link_menu(ui, app, index, &mut actions);
    }
    if holders.is_empty() {
        ui.text_disabled("No switches or kill triggers use this volume.");
    }
    for h in holders {
        ui.bullet_text(match h {
            Holder::Kill(i) => format!("Kill trigger #{i}"),
            Holder::BspSwitch { index, from, to } => {
                format!("BSP switch #{index}, BSP {from} to {to}")
            }
        });
        if let Holder::Kill(i) = h {
            ui.same_line();
            if controls::ghost(ui, "Remove", &format!("kill-{i}")) {
                actions.push(Action::RemoveVolume(VolumeKind::Kill, i));
            }
            ui.set_item_tooltip("Remove the kill trigger; the volume stays a plain trigger");
        }
    }
    // Through the command layer, as the agent API's edits.
    if let Some(frame) = edited {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        ("studio-inspector-volume", index).hash(&mut h);
        app.dispatch(Action::SetVolumeFrame {
            index,
            frame,
            merge: Some(h.finish()),
        });
    }
    if done {
        app.dispatch(Action::SealEdit);
    }
    for action in actions {
        app.dispatch(action);
    }
}

fn bsp_link_menu(ui: &Ui, app: &App, volume: usize, actions: &mut Vec<Action>) {
    let Some(scenario) = app.session.scenario() else { return };
    let Ok(bsps) = scenario.structure_bsps() else { return };
    let Ok(volume) = i16::try_from(volume) else { return };
    if bsps.len() < 2 {
        return;
    }
    let names = bsps.iter().enumerate().filter_map(|(index, id)| {
        let index = i16::try_from(index).ok()?;
        let name = scenario.tags.get(id).and_then(|tag| tag.name.as_deref())
            .and_then(|path| path.rsplit(['/', '\\']).next());
        Some((index, name.map_or_else(|| format!("BSP {index}"), |name| format!("{name} · {index}"))))
    }).collect::<Vec<_>>();
    if let Some(_menu) = super::controls::menu(ui, "Link BSPs", "link-bsp", "Choose which BSP the player leaves and enters") {
        let block = scenario.volume_block(scenario_edit::volumes::VolumeKind::BspSwitch);
        if !app.session.allow_growth() && block.len() >= block.capacity() {
            if ui.menu_item("Allow growing full blocks") {
                actions.push(Action::SetAllowGrowth(true));
            }
            return;
        }
        ui.text_disabled("From");
        for (from, label) in &names {
            if let Some(_from) = ui.begin_menu(label) {
                ui.text_disabled("To");
                for (to, name) in names.iter().filter(|(index, _)| index != from) {
                    if ui.menu_item(name) {
                        actions.push(Action::LinkBsp(scenario_edit::volumes::BspSwitch {
                            volume, from: *from, to: *to,
                        }));
                    }
                }
            }
        }
    }
}

/// The box's centre, size and (when it stands upright) its facing, as
/// drags: the new box when one changed, and whether a drag ended.
fn volume_box(
    ui: &Ui,
    frame: &scenario_edit::volumes::Frame,
) -> (Option<scenario_edit::volumes::Frame>, bool) {
    use scenario_edit::volumes::Frame;
    let (Some([forward, _, up]), Some(mut centre)) = (frame.axes(), frame.center()) else {
        return (None, false);
    };
    let mut size = frame.size;
    let mut done = false;
    let mut row = |name: &str, v: &mut [f32; 3]| {
        ui.align_text_to_frame_padding();
        ui.text_disabled(name);
        ui.same_line_with_pos(LABEL);
        let gap = 3.0;
        let width = (ui.content_region_avail()[0] - ui.calc_text_size("wu")[0] - 3.0 * gap) / 3.0;
        let mut changed = false;
        for (k, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
            if k > 0 {
                ui.same_line_with_spacing(0.0, gap);
            }
            ui.text_colored(theme::AXES[k], axis);
            ui.same_line_with_spacing(0.0, gap);
            let number_w = (width - ui.calc_text_size(axis)[0] - gap).max(1.0);
            changed |= drag_fmt(ui, &format!("##volume-{name}-{k}"), number_w, 0.05, 2, &mut v[k]);
            done |= ui.is_item_deactivated_after_edit();
        }
        ui.same_line_with_spacing(0.0, gap);
        ui.text_colored(theme::FAINT, "wu");
        changed
    };
    let mut out = None;
    if row("centre", &mut centre) {
        out = Frame::around(centre, forward, up, size);
    }
    if row("size", &mut size) {
        size = size.map(|x| x.max(0.01));
        out = Frame::around(centre, forward, up, size);
    }
    // An upright box turns by its facing here; any box turns with the
    // gizmo.
    if (up[2] - 1.0).abs() < 1e-4 {
        ui.align_text_to_frame_padding();
        ui.text_disabled("facing");
        ui.same_line_with_pos(LABEL);
        let mut yaw = forward[1].atan2(forward[0]).to_degrees();
        let number_w = ui.content_region_avail()[0] - ui.calc_text_size("°")[0] - 3.0;
        if drag_fmt(ui, "##volume-facing", number_w, 0.5, 1, &mut yaw) {
            let (s, c) = yaw.to_radians().sin_cos();
            out = Frame::around(centre, [c, s, 0.0], up, size);
        }
        done |= ui.is_item_deactivated_after_edit();
        ui.same_line_with_spacing(0.0, 3.0);
        ui.text_colored(theme::FAINT, "°");
    }
    (out, done)
}

/// The selected level collision surface, read only: its class, plane,
/// raw flags, material and ring.
fn surface(ui: &Ui, fonts: &theme::Fonts, app: &mut App) {
    use scenario_edit::collision_view::SurfaceClass;
    let Some(s) = app.session.selected_surface_data().cloned() else {
        return;
    };
    let f = ui.push_font(fonts.title);
    ui.text(format!(
        "{}  {}",
        icon::BOX,
        crate::viewport::surface_label(&s)
    ));
    f.pop();
    ui.text_disabled(match s.class {
        SurfaceClass::Drawn => "Drawn: a render face covers it",
        SurfaceClass::CollisionOnly => "Collision only: nothing drawn covers it",
    });
    if ui.button(format!("{} Frame", icon::FOCUS)) {
        app.dispatch(Action::FocusSelected);
    }
    theme::section(ui, "Surface");
    let p = s.plane;
    for (label, value) in [
        (
            "Plane",
            format!("{:.3}, {:.3}, {:.3}, d {:.3}", p[0], p[1], p[2], p[3]),
        ),
        ("Covered", format!("{:.0}%", s.covered * 100.0)),
        ("Flags", format!("0x{:02x}", s.flags)),
        (
            "Breakable surface",
            if s.breakable == 0xff {
                "none".to_owned()
            } else {
                s.breakable.to_string()
            },
        ),
        ("Material", s.material.to_string()),
        ("Area", format!("{:.2}", s.area())),
    ] {
        ui.label_text(label, value);
    }
    ui.text_disabled("Bit 3 of the flags is breakable; what the others stop is not established.");
    theme::section(ui, "Ring");
    for (i, q) in s.ring.iter().enumerate() {
        ui.text(format!("{i}: {:.3}, {:.3}, {:.3}", q[0], q[1], q[2]));
    }
}

/// The selected navigation thing, read only: a pathfinding sector's
/// flags and links, a bot polygon's links, a bot link's kind and ends, or
/// a spot's state and what the files say of it.
fn nav_pick(ui: &Ui, fonts: &theme::Fonts, app: &mut App, pick: scenario_edit::nav_view::NavPick) {
    use scenario_edit::nav_view::NavPick;
    let f = ui.push_font(fonts.title);
    ui.text(format!(
        "{}  {}",
        icon::BOX,
        crate::viewport::nav::label(app, pick)
    ));
    f.pop();
    if ui.button(format!("{} Frame", icon::FOCUS)) {
        app.dispatch(Action::FocusSelected);
    }
    let v3 = |p: [f32; 3]| format!("{:.3}, {:.3}, {:.3}", p[0], p[1], p[2]);
    let mut rows: Vec<(&str, String)> = Vec::new();
    let mut list: Vec<String> = Vec::new();
    let session = &app.session;
    match pick {
        NavPick::Sector(i) => {
            let Some(s) = session.pathfinding().and_then(|p| p.sectors.get(i)) else {
                return;
            };
            ui.text_disabled("Halo 2's own AI pathfinding: what the AI walks on.");
            rows.push(("Sector", s.sector.to_string()));
            rows.push(("Flags", format!("0x{:04x}", s.flags)));
            rows.push((
                "Hint",
                if s.hint == 0xffff {
                    "none".into()
                } else {
                    s.hint.to_string()
                },
            ));
            rows.push((
                "Floor",
                if s.floor() {
                    "yes"
                } else {
                    "no (a wall or ceiling)"
                }
                .into(),
            ));
            rows.push(("Links", s.links.len().to_string()));
            let p = session
                .pathfinding()
                .map(|p| p.links.as_slice())
                .unwrap_or_default();
            for &l in &s.links {
                let other = p
                    .iter()
                    .find(|k| k.bsp == s.bsp && k.link == l)
                    .and_then(|k| {
                        if k.left == Some(s.sector) {
                            k.right
                        } else {
                            k.left
                        }
                    });
                list.push(match other {
                    Some(o) => format!("link {l}: to sector {o}"),
                    None => format!("link {l}: edge"),
                });
            }
        }
        NavPick::BotPoly(i) => {
            let Some(b) = session.bot_nav() else { return };
            let Some(p) = b.polys.get(i) else { return };
            ui.text_disabled("The bots' own nav mesh polygon.");
            rows.push(("Polygon", p.poly.to_string()));
            rows.push(("Centre", v3(p.center())));
            rows.push(("Corners", p.verts.len().to_string()));
            rows.push((
                "In the map",
                if p.out_of_map {
                    "no: only a glitch reaches it"
                } else {
                    "yes"
                }
                .into(),
            ));
            for l in b.links.iter().filter(|l| l.from == i || l.to == i) {
                let (dir, other) = if l.from == i {
                    ("to", l.to)
                } else {
                    ("from", l.from)
                };
                list.push(format!(
                    "{} {dir} polygon {}",
                    l.kind.name(),
                    b.polys[other].poly
                ));
            }
        }
        NavPick::BotLink(i) => {
            let Some(b) = session.bot_nav() else { return };
            let Some(l) = b.links.get(i) else { return };
            rows.push(("Kind", l.kind.name().into()));
            rows.push(("From polygon", b.polys[l.from].poly.to_string()));
            rows.push(("To polygon", b.polys[l.to].poly.to_string()));
            rows.push(("One way", if l.one_way { "yes" } else { "no" }.into()));
            rows.push((
                if l.kind.traversal() {
                    "Takeoff"
                } else {
                    "Crossing from"
                },
                v3(l.a),
            ));
            rows.push((
                if l.kind.traversal() {
                    "Landing"
                } else {
                    "Crossing to"
                },
                v3(l.b),
            ));
        }
        NavPick::Spot(i) => {
            let Some(s) = session.bot_nav().and_then(|b| b.spots.get(i)) else {
                return;
            };
            rows.push(("Kind", s.kind().name().into()));
            rows.push(("Source", s.source.into()));
            rows.push(("State", s.state().name().into()));
            rows.push(("Stand", v3(s.stand)));
            rows.push(("Score", format!("{:.2}", s.score)));
            if s.kind() != scenario_edit::nav_view::SpotKind::Crouch {
                rows.push(("Launch", format!("{:.2}", s.launch)));
                rows.push(("Fall", format!("{:.2}", s.fall)));
            }
            if let Some(line) = s.line {
                rows.push((
                    "Learned",
                    format!("{line}: {} of {} tries bounced", s.hits, s.tries),
                ));
            }
            if s.trials > 0 {
                rows.push(("Verified", format!("{} of {} trials", s.ok, s.trials)));
            }
            rows.push(("Ghost run", if s.ghost { "kept" } else { "none" }.into()));
        }
    }
    theme::section(ui, "Navigation");
    for (label, value) in rows {
        ui.label_text(label, value);
    }
    if !list.is_empty() {
        theme::section(ui, "Links");
        for line in list {
            ui.text(line);
        }
    }
}

/// Draw the inspector for the selection and apply its edits.
pub fn draw(ui: &Ui, fonts: &theme::Fonts, app: &mut App, state: &mut InspectorState) {
    if let Some(index) = app.session.selected_volume() {
        volume(ui, fonts, app, index);
        return;
    }
    if app.session.selected_surface().is_some() {
        surface(ui, fonts, app);
        return;
    }
    if let Some(pick) = app.session.selected_nav() {
        nav_pick(ui, fonts, app, pick);
        return;
    }
    let location = app.nav_location();
    let (kind, index) = match location.selection() {
        Some(Selection::Placement(kind, index)) => (kind, index),
        Some(Selection::Tag(_)) => {
            tags(ui, app, state, &location, None);
            return;
        }
        None => {
            state.focus = None;
            state.tag_panel.clear_field_focus();
            states::panel(ui, app, Panel::Inspector);
            return;
        }
    };
    let selection = app.session.selection();
    let Some(scenario) = app.session.scenario() else {
        return;
    };
    let f = ui.push_font(fonts.title);
    if selection.len() == 1 {
        theme::type_glyph::lead(ui, theme::type_glyph::placement(kind));
        ui.text(crate::app::tag_api::placement_label(scenario, kind, index));
    } else {
        ui.text(format!("{} {} placements", icon::LAYERS, selection.len()));
    }
    f.pop();
    let block = scenario.block(kind);
    if selection.len() == 1 {
        ui.text_disabled(format!("{} #{index}", block.def.label));
    } else {
        let mut kinds: Vec<BlockKind> = selection.iter().map(|e| e.0).collect();
        kinds.dedup();
        let names: Vec<&str> = kinds.iter().map(|k| scenario.block(*k).def.label).collect();
        ui.text_disabled(format!(
            "{}; the fields they share, edited together",
            names.join(", ")
        ));
    }
    let named: usize = selection
        .iter()
        .map(|&(k, i)| scenario.names_of(k, i).len())
        .sum();
    if named > 0 {
        ui.text_colored(
            theme::WARN,
            format!("{} named by {named} scenario object name(s)", icon::ALERT),
        );
        ui.set_item_tooltip(
            "Deleting this placement leaves its script name unassigned",
        );
    }

    theme::link_badge(
        ui,
        crate::play::LinkTone::View,
        crate::play::tag_sync::Effect::NextSpawn.chip(),
    );
    ui.set_item_tooltip(
        "Creation fields apply on the next spawn",
    );
    let mut fields = app.session.shared_fields();
    let groups = ["Object", "Transform", "Spawn", "Settings"];
    fields.sort_by_key(|f| groups.iter().position(|&group| group == section(kind, f)));
    let mut edits: Vec<(&'static str, FieldEdit)> = Vec::new();
    let mut jump = None;
    let issues = issues(app);
    let mut resolution = None;
    let mut done = false;
    let mut heading = "";
    let mut expanded = true;
    for f in fields {
        let values = app.session.selection_values(f.name);
        let Some(&first) = values.first() else {
            continue;
        };
        let mixed = values.iter().any(|v| *v != first);
        let h = section(kind, f);
        if h != heading {
            expanded = theme::fold(ui, h, true);
            heading = h;
        }
        if !expanded {
            continue;
        }
        if f.name == "name index" {
            let name = tag_api::placement_name(scenario, kind, index);
            let mixed_names = selection.iter().any(|&(k, i)| tag_api::placement_name(scenario, k, i) != name);
            label(ui, f, "name", mixed_names);
            ui.text(name.unwrap_or("Unnamed"));
            ui.set_item_tooltip(format!("Scenario object name (read only). Name index: {}", first.as_int().unwrap_or(-1)));
            continue;
        }
        let d = ui.begin_disabled_with_cond(!f.editable);
        if let Some(e) = field_row(ui, scenario, kind, f, first, &values, mixed, state, &mut done) {
            edits.push((f.name, e));
        }
        done |= ui.is_item_deactivated_after_edit();
        d.end();
        let reference = match (f.role, first) {
            (Role::PaletteIndex, Value::Int(slot)) => {
                let target = usize::try_from(slot).ok().and_then(|i| block.palette.get(i).copied());
                Some((target, Value::Int(-1), slot == -1))
            }
            (_, Value::Tag(reference)) => Some((Some(reference), Value::Tag(TagRef::NONE), reference.is_none())),
            _ => None,
        };
        if let Some((target, clear, empty)) = reference {
            let width = ui.calc_text_size("Open")[0] + ui.calc_text_size("Clear")[0]
                + 4.0 * theme::space().bar_control_pad + 8.0;
            let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
            if ui.item_rect_max()[0] + width <= right {
                ui.same_line_with_spacing(0.0, 4.0);
            } else {
                ui.set_cursor_pos_x(LABEL);
            }
            let target = target.filter(|r| !mixed && scenario.tags.contains_key(&r.id));
            let off = ui.begin_disabled_with_cond(target.is_none());
            if controls::ghost(ui, "Open", &format!("open-{}", f.name)) {
                jump = target.map(|r| r.id);
            }
            off.end();
            ui.same_line_with_spacing(0.0, 4.0);
            let off = ui.begin_disabled_with_cond(!f.editable || (empty && !mixed));
            if controls::ghost(ui, "Clear", &format!("clear-{}", f.name)) {
                edits.push((f.name, FieldEdit::Set(clear)));
                done = true;
            }
            off.end();
        }
        for &(k, i) in &selection {
            for issue in issues.placement_field(k, i, f.name) {
                if selection.len() > 1 {
                    ui.text_disabled(crate::app::tag_api::placement_label(scenario, k, i));
                }
                field_problem(ui, issue, &mut resolution);
            }
        }
    }
    if let Some(action) = resolution {
        app.pairing.requests.push(Request::Apply(action));
    }
    // A netgame flag's area (a hill, territory or site), or Convert to area
    // for a retail hill's corners.
    if selection.len() == 1 && kind == BlockKind::NetgameFlags {
        area::rows(ui, app, index);
    }
    // Through the command layer, as the agent API's edits.
    for (field, edit) in edits {
        app.dispatch(Action::EditSelection {
            field: field.to_owned(),
            edit,
            merge: merge_key(&selection, field),
        });
    }
    if done {
        app.dispatch(Action::SealEdit);
    }
    if let Some(id) = jump {
        app.dispatch(Action::Navigate(NavAction::Open(vec![id])));
        return;
    }
    if selection.len() == 1 || location.tag().is_some() {
        let root = app.session.scenario().and_then(|s| tag_api::placement_root(s, kind, index));
        tags(ui, app, state, &location, root);
    }
}

/// Route the field panel's commands to the open map, even when the separate
/// Tags tool has a read-only browse open.
pub(crate) fn tag_action(action: Action) -> Action {
    match action {
        Action::Tag(action) => Action::InspectorTag(action),
        action => action,
    }
}

fn tags(
    ui: &Ui,
    app: &mut App,
    state: &mut InspectorState,
    location: &NavLocation,
    placement_root: Option<(TagId, &'static str)>,
) {
    let root = location.tag().map(|id| (id, "")).or(placement_root);
    let Some((tag, via)) = root else {
        state.focus = None;
        state.tag_panel.clear_field_focus();
        return;
    };
    if location.tag().is_none() {
        if !theme::fold(ui, "Referenced tag", false) {
            return;
        }
    } else {
        theme::section(ui, "Tags");
    }
    app.sync_tags();
    let doc = &app.tags;
    if let Some(error) = &doc.error {
        states::failed(ui, "The map's tags could not be read", error);
        return;
    }
    if state.tag_world != doc.for_rev {
        state.tag_world = doc.for_rev;
        state.tag_panel = fields::PanelState::default();
        state.focus = None;
    }
    let focus = location.tag().zip(location.path.clone());
    if state.focus != focus {
        state.tag_panel.clear_field_focus();
        if let Some((tag, path)) = &focus
            && let Ok(field) = tag_api::field_focus(doc, *tag, path)
        {
            state.tag_panel.focus_field(*tag, field);
        }
        state.focus = focus;
    }
    let mut actions = Vec::new();
    let mut resolution = None;
    let issues = issues(app);
    state.tag_panel.follow(app);
    breadcrumbs(ui, app, location, &mut actions);
    // The tag's document is the stack, as for every editor (docs/editor/
    // studio-flow.md, "Shared patterns"): its own writes and its editor's
    // steps, taken newest first.
    let can = app.doc_can(Doc::Tag(tag));
    let undo = ui.begin_disabled_with_cond(!can.0);
    if ui.button("Undo tag edit") {
        actions.push(Action::UndoDoc(Doc::Tag(tag)));
    }
    undo.end();
    ui.same_line();
    let redo = ui.begin_disabled_with_cond(!can.1);
    if ui.button("Redo tag edit") {
        actions.push(Action::RedoDoc(Doc::Tag(tag)));
    }
    redo.end();
    let rev = doc.rev();
    if !state.chain.as_ref().is_some_and(|(r, t, v, _)| (*r, *t, *v) == (rev, tag, via)) {
        state.chain = Some((rev, tag, via, tag_api::chain(doc, root, tag_api::DEFAULT_DEPTH)));
    }
    // The where-used answers for every node of the chain, cached by the
    // document's revision and the scenario's block layout.
    let scenario = app.session.scenario();
    let scenario_key = scenario.map(|s| {
        s.blocks
            .iter()
            .map(|b| b.layout_rev().wrapping_mul(31).wrapping_add(b.len() as u64))
            .fold(0u64, |a, x| a.wrapping_mul(31).wrapping_add(x))
    });
    let key = (rev, scenario_key.unwrap_or(0));
    if !state.used.as_ref().is_some_and(|(r, s, _)| (*r, *s) == key) {
        state.used = Some((key.0, key.1, HashMap::new()));
    }
    if !state.changed.as_ref().is_some_and(|(r, _)| *r == rev) {
        state.changed = Some((rev, HashMap::new()));
    }
    let map_name = app.session.map_name().map(str::to_owned);
    if let Some((_, _, _, chain)) = &state.chain {
        if let Some(node) = &chain.root {
            let mut asked = Vec::new();
            collect_tags(node, &mut asked);
            if let Some((_, answers)) = &mut state.changed {
                let missing: Vec<TagId> = asked
                    .iter()
                    .copied()
                    .filter(|t| !answers.contains_key(t))
                    .collect();
                if !missing.is_empty() {
                    let set = crate::app::assets::read_set(&app.data_root());
                    for tag in missing {
                        let rows = doc
                            .tag(tag)
                            .filter(|t| !t.name.starts_with('#'))
                            .map(|t| tags::repo::TagKey::new(t.group, t.name.clone()))
                            .map(|key| changed_by(&set, &key, map_name.as_deref(), None))
                            .unwrap_or_default();
                        answers.insert(tag, rows);
                    }
                }
            }
            if let Some((_, _, answers)) = &mut state.used {
                for tag in asked {
                    answers
                        .entry(tag)
                        .or_insert_with(|| tag_api::uses(doc, scenario, tag));
                }
            }
            let mut trail = location.trail.clone();
            // tag_node appends its own ID.
            trail.pop();
            if state.tag_panel.has_field_focus(tag) {
                ui.set_next_item_open(true);
            }
            let used = state.used.as_ref().map(|(_, _, m)| m).unwrap();
            let changed = state.changed.as_ref().map(|(_, m)| m).unwrap();
            if matches!(location.selection(), Some(Selection::Tag(_))) {
                selected_tag(
                    ui, doc, node, &mut trail, &mut state.tag_panel, used, changed,
                    map_name.as_deref(), &mut actions, issues, &mut resolution,
                );
            } else {
                tag_node(
                    ui, doc, node, &mut trail, &mut state.tag_panel, used, changed,
                    map_name.as_deref(), &mut actions, issues, &mut resolution,
                );
            }
        }
        if chain.truncated {
            ui.text_disabled("Tag chain limited to the first references.");
        }
    }
    if let Some(action) = resolution {
        app.pairing.requests.push(Request::Apply(action));
    }
    state.tag_panel.store(app);
    for action in actions {
        app.dispatch(tag_action(action));
    }
}

fn breadcrumbs(ui: &Ui, app: &App, location: &NavLocation, actions: &mut Vec<Action>) {
    for (label, forward, action) in [
        ("Back", false, NavAction::Back),
        ("Forward", true, NavAction::Forward),
    ] {
        let _disabled = ui.begin_disabled_with_cond(!app.can_navigate(forward));
        if controls::ghost(ui, &label, &label) {
            actions.push(Action::Navigate(action));
        }
        ui.same_line();
    }
    if location.trail.is_empty() {
        ui.new_line();
        return;
    }
    if matches!(location.selection(), Some(Selection::Placement(..))) {
        if controls::ghost(ui, "Placement", "Placement") {
            actions.push(Action::Navigate(NavAction::Open(Vec::new())));
        }
        ui.same_line();
    }
    for (i, &tag) in location.trail.iter().enumerate() {
        let _id = ui.push_id(i);
        let name = tag_api::display_name(&app.tags, tag);
        let label = match app.tags.tag(tag) {
            Some(t) => {
                theme::type_glyph::lead(ui, theme::type_glyph::tag(t.group));
                format!("{name}.{}", crate::app::kinds::group_id(t.group))
            }
            None => name,
        };
        if controls::ghost(ui, &label, &label) {
            actions.push(Action::Navigate(NavAction::Open(location.trail[..=i].to_vec())));
        }
        if i + 1 < location.trail.len() {
            controls::crumb_separator(ui);
        }
    }
    if let Some(path) = &location.path {
        ui.text_disabled(path);
    }
}

/// Overview and routes for a selected tag. Placement inspectors keep the
/// expandable chain, while direct tag selection starts with the tag itself.
fn selected_tag(
    ui: &Ui,
    doc: &TagDoc,
    node: &Node,
    trail: &mut Vec<TagId>,
    panel: &mut fields::PanelState,
    used: &HashMap<TagId, tag_api::Uses>,
    changed: &HashMap<TagId, Vec<ChangedBy>>,
    map: Option<&str>,
    actions: &mut Vec<Action>,
    issues: &IssueIndex,
    resolution: &mut Option<Apply>,
) {
    let id = node.tag;
    let Some(t) = doc.tag(id) else {
        ui.text_disabled(format!("Missing tag {:#010x}", id.0));
        return;
    };
    theme::section(ui, "Overview");
    theme::type_glyph::lead(ui, theme::type_glyph::tag(t.group));
    ui.text(tag_api::display_name(doc, id));
    ui.label_text("Category", crate::app::kinds::group_id(t.group));
    ui.label_text("Path", &t.name);
    ui.label_text("Tag ID", format!("{:#010x}", id.0));
    if let Some(map) = map {
        ui.label_text("Open map", map);
    }
    ui.label_text("Payload", format!("{} bytes", t.size));
    match &t.access {
        Access::Edit => ui.text_disabled("Editable in this map."),
        Access::Read(why) | Access::None(why) => ui.text_disabled(why),
    }
    if let Some(uses) = used.get(&id) {
        ui.text_wrapped(shared_words(uses));
    }
    if let Some(cache) = &t.elsewhere {
        ui.text_disabled(format!("Payload found in {cache}."));
        if controls::ghost(ui, &format!("Show in {cache}"), &format!("Show in {cache}")) {
            actions.push(Action::BrowseSharedTag(id));
        }
    }
    trail.push(id);
    if let Some(uses) = used.get(&id)
        && !(uses.tags.is_empty() && uses.placements.is_empty())
        && let Some(_list) = theme::tree_node(ui, "Where this is used", "Where this is used", dear_imgui_rs::TreeNodeFlags::empty())
    {
        for u in &uses.tags {
            if controls::ghost(ui, &tag_api::display_name(doc, u.tag), &format!("used{:08x}", u.tag.0)) {
                let mut to = trail.clone();
                to.push(u.tag);
                actions.push(Action::Navigate(NavAction::Open(to)));
            }
            ui.set_item_tooltip(&u.via);
        }
        for p in &uses.placements {
            let label = scenario_edit::layout::BLOCKS.iter().find(|d| d.kind == p.kind)
                .map_or_else(|| format!("{:?}", p.kind), |d| d.label.to_string());
            if controls::ghost(ui, &format!("{label} {}", p.index), &format!("used-{label}-{}", p.index)) {
                actions.push(Action::Select(Some((p.kind, p.index))));
            }
        }
    }
    if let Some(_history) = theme::tree_node(ui, "History", "History", dear_imgui_rs::TreeNodeFlags::empty()) {
        ui.text_disabled("Package changes affecting this tag, in load order.");
        match changed.get(&id) {
            Some(rows) if !rows.is_empty() => changed_by_rows(ui, &t.name, t.group, rows, map, actions),
            _ => ui.text_disabled("No package changes found for this tag."),
        }
        if controls::ghost(ui, "Open project history", "Open project history") {
            actions.push(Action::HistoryWindow(true));
        }
    }
    if panel.has_field_focus(id) {
        ui.set_next_item_open(true);
    }
    if let Some(_data) = theme::tree_node(ui, "Tag data", "Tag data", dear_imgui_rs::TreeNodeFlags::empty()) {
        if !matches!(t.access, Access::None(_)) && doc.layout(id).is_some_and(|layout| layout.size <= t.size) {
            if let Some(problem) = &panel.problem {
                states::failed(ui, "The edit was not made", problem);
            }
            fields::panel_with_marks(ui, doc, id, &[], panel, actions,
                fields::PanelRoot::Inspector(trail), &mut tag_field_marks(ui, issues, resolution));
            if let Some(r) = panel.selected_row(doc, id)
                && let Some(text) = r.field.doc.as_deref().filter(|s| !s.is_empty())
            {
                ui.text(&r.label);
                ui.text_wrapped(text);
            }
        } else {
            ui.text_disabled("Tag fields are unavailable for this payload.");
        }
    }
    if let Some(_resources) = theme::tree_node(ui, "Resources", "Resources", dear_imgui_rs::TreeNodeFlags::empty()) {
        match tag_api::resources(doc, id) {
            Ok(res) => {
                let data = res["data"].as_array();
                let raw = res["raw"].as_array();
                if data.is_none_or(|a| a.is_empty()) && raw.is_none_or(|a| a.is_empty()) {
                    ui.text_disabled("No resource descriptors found in this tag's layout.");
                }
                for d in data.into_iter().flatten().take(32) {
                    ui.text_wrapped(format!("Data: {} · {} bytes", d["path"].as_str().unwrap_or(""), d["size"]));
                }
                for r in raw.into_iter().flatten().take(32) {
                    ui.text_wrapped(format!("Raw: {} · {} +{:#x} · {} bytes", r["path"].as_str().unwrap_or(""), r["file"].as_str().unwrap_or(""), r["offset"].as_u64().unwrap_or_default(), r["size"]));
                }
                if res["truncated"] == true || data.is_some_and(|a| a.len() > 32) || raw.is_some_and(|a| a.len() > 32) {
                    ui.text_disabled("More resources are not listed here.");
                }
            }
            Err(why) => ui.text_disabled(format!("Resources unavailable: {why}")),
        }
    }
    if !node.children.is_empty() && let Some(_refs) = theme::tree_node(ui, "Referenced tags", "Referenced tags", dear_imgui_rs::TreeNodeFlags::empty()) {
        for child in &node.children {
            tag_node(ui, doc, child, trail, panel, used, changed, map, actions, issues, resolution);
        }
    }
    trail.pop();
}

fn tag_node(
    ui: &Ui,
    doc: &TagDoc,
    node: &Node,
    trail: &mut Vec<TagId>,
    panel: &mut fields::PanelState,
    used: &HashMap<TagId, tag_api::Uses>,
    changed: &HashMap<TagId, Vec<ChangedBy>>,
    map: Option<&str>,
    actions: &mut Vec<Action>,
    issues: &IssueIndex,
    resolution: &mut Option<Apply>,
) {
    let _id = ui.push_id(node.via.as_str());
    let id = node.tag;
    let Some(t) = doc.tag(id) else {
        ui.text_disabled(format!("{} references missing tag {:#010x}", node.via, id.0));
        return;
    };
    let label = tag_api::display_name(doc, id);
    theme::type_glyph::lead(ui, theme::type_glyph::tag(t.group));
    ui.text_disabled(crate::app::kinds::group_id(t.group));
    ui.same_line();
    let label = if t.elsewhere.is_some() {
        format!("{label} (in shared)")
    } else {
        label
    };
    let label = match node.shortcut {
        Some(role) => format!("{role} · {label}"),
        None => label,
    };
    let issue = issues.tag_row(id);
    let item = marked_row(ui, label, issue, |label| {
        theme::tree_node(
            ui,
            &format!("tag{:08x}", id.0),
            &label,
            if node.via.is_empty() { dear_imgui_rs::TreeNodeFlags::DEFAULT_OPEN } else { dear_imgui_rs::TreeNodeFlags::empty() },
        )
    });
    if issue.is_none() && !node.via.is_empty() && ui.is_item_hovered() {
        ui.set_item_tooltip(&node.via);
    }
    let Some(_node) = item else { return };
    match &t.access {
        Access::Edit => {
            // What an edit to it changes: the count of its uses.
            ui.text_disabled(used.get(&id).map_or_else(
                || "Edits affect every placement and tag that uses this tag.".to_owned(),
                shared_words,
            ));
        }
        Access::Read(why) | Access::None(why) => ui.text_disabled(why),
    }
    if let Some(cache) = &t.elsewhere {
        if controls::ghost(ui, &format!("Show in {cache}"), &format!("Show in {cache}")) {
            actions.push(Action::BrowseSharedTag(id));
        }
        return;
    }
    trail.push(id);
    if !node.via.is_empty() && controls::ghost(ui, "Focus tag", "Focus tag") {
        let end = trail.iter().position(|&tag| tag == id).unwrap() + 1;
        actions.push(Action::Navigate(NavAction::Open(trail[..end].to_vec())));
    }
    if let Some(variant) = &node.variant {
        ui.text_disabled(format!("Variant {variant}"));
    }
    // Where this is used: the placements whose palette reaches the tag
    // and the tags that refer to it, each row a jump or a selection.
    if let Some(uses) = used.get(&id)
        && !(uses.tags.is_empty() && uses.placements.is_empty())
        && let Some(_list) = theme::tree_node(ui, "Where this is used", "Where this is used", dear_imgui_rs::TreeNodeFlags::empty())
    {
        for u in &uses.tags {
            let label = tag_api::display_name(doc, u.tag);
            if controls::ghost(ui, &label, &format!("used{:08x}", u.tag.0)) {
                let mut to = trail.clone();
                to.push(u.tag);
                actions.push(Action::Navigate(NavAction::Open(to)));
            }
            if ui.is_item_hovered() {
                ui.set_item_tooltip(&u.via);
            }
        }
        for p in &uses.placements {
            let label = scenario_edit::layout::BLOCKS
                .iter()
                .find(|d| d.kind == p.kind)
                .map_or_else(|| format!("{:?}", p.kind), |d| d.label.to_string());
            if controls::ghost(ui, &format!("{label} {}", p.index), &format!("used-{label}-{}", p.index)) {
                actions.push(Action::Select(Some((p.kind, p.index))));
            }
        }
    }
    if let Some(rows) = changed.get(&id)
        && !rows.is_empty()
    {
        changed_by_rows(ui, &t.name, t.group, rows, map, actions);
    }
    if !matches!(t.access, Access::None(_))
        && doc.layout(id).is_some_and(|layout| layout.size <= t.size)
    {
        if let Some(problem) = &panel.problem {
            states::failed(ui, "The edit was not made", problem);
        }
        fields::panel_with_marks(
            ui,
            doc,
            id,
            &[],
            panel,
            actions,
            fields::PanelRoot::Inspector(trail),
            &mut tag_field_marks(ui, issues, resolution),
        );
        // The selected row's description (a click on a row selects it).
        if let Some(r) = panel.selected_row(doc, id)
            && let Some(text) = r.field.doc.as_deref().filter(|s| !s.is_empty())
        {
            ui.text(&r.label);
            ui.text_wrapped(text);
        }
    }
    for child in node.children.iter().filter(|child| child.shortcut.is_some()) {
        tag_node(
            ui, doc, child, trail, panel, used, changed, map, actions, issues, resolution,
        );
    }
    if node.children.iter().any(|child| child.shortcut.is_none())
        && let Some(_refs) = theme::tree_node(ui, "All references", "All references", dear_imgui_rs::TreeNodeFlags::empty())
    {
        for child in node.children.iter().filter(|child| child.shortcut.is_none()) {
            tag_node(
            ui, doc, child, trail, panel, used, changed, map, actions, issues, resolution,
        );
        }
    }
    trail.pop();
}

/// **Changed by**: the packages with a patch on the tag, in load order
/// (docs/apps/studio/studio-redesign.md, "The shell"), each field's value with
/// the one that wins plain and the others dimmed. **Fork for this map**
/// writes the lines that reach the open map into a fork of the edit
/// target; **Revert for this map** takes that fork out.
pub(super) fn changed_by_rows(
    ui: &Ui,
    name: &str,
    group: map::FourCC,
    rows: &[ChangedBy],
    map: Option<&str>,
    actions: &mut Vec<Action>,
) {
    let asset = format!("tag:{}:{name}", tags::defs::fourcc_text(group));
    let Some(_list) = theme::tree_node(ui, "##changed", &format!("Changed by ({})", rows.len()), dear_imgui_rs::TreeNodeFlags::empty()) else {
        return;
    };
    for r in rows {
        let scope = if r.forked {
            format!("fork for {}", r.maps)
        } else {
            r.maps.clone()
        };
        ui.text(format!("{} (item {}, {scope})", r.package, r.item));
        if r.change != "edit" {
            ui.text_disabled(format!("  {}", r.change));
        }
        for f in &r.fields {
            let line = format!("  {} = {}", f.path, f.value);
            if f.wins {
                ui.text(line);
            } else {
                ui.text_disabled(format!("{line} (overridden)"));
            }
        }
    }
    let Some(map) = map else { return };
    let forked = rows
        .iter()
        .any(|r| r.forked && r.maps.eq_ignore_ascii_case(map));
    if forked {
        if controls::ghost(ui, "Revert for this map", &format!("revert{asset}")) {
            actions.push(Action::RevertAsset { asset });
        }
    } else if rows.iter().any(|r| !r.forked && r.change == "edit")
        && controls::ghost(ui, "Fork for this map", &format!("fork{asset}"))
    {
        actions.push(Action::ForkAsset { asset });
    }
}

/// The node header's count of a tag's uses, in the design's words
/// ("shared by 14 placements, 3 tags").
fn shared_words(uses: &tag_api::Uses) -> String {
    let p = uses.placements.len();
    let t = uses.tags.len();
    let mut parts = Vec::new();
    if p > 0 {
        parts.push(format!("{p} placement{}", if p == 1 { "" } else { "s" }));
    }
    if t > 0 {
        parts.push(format!("{t} tag{}", if t == 1 { "" } else { "s" }));
    }
    if parts.is_empty() {
        "Not used by anything else.".to_owned()
    } else {
        format!("Edits affect every use: shared by {}.", parts.join(", "))
    }
}

/// Every tag a chain node covers, itself and its children.
fn collect_tags(node: &Node, out: &mut Vec<TagId>) {
    out.push(node.tag);
    for child in &node.children {
        collect_tags(child, out);
    }
}

/// The label column's width.
const LABEL: f32 = 96.0;

fn label(ui: &Ui, f: &FieldDef, text: &str, mixed: bool) {
    ui.align_text_to_frame_padding();
    let name = if mixed { format!("{text} *") } else { text.to_owned() };
    let help_x = LABEL - ui.calc_text_size("?")[0] - 4.0;
    let room = (help_x - ui.cursor_pos()[0] - 4.0).max(1.0);
    ui.text_disabled(controls::fit_text(ui, &name, room));
    ui.same_line_with_pos(help_x);
    ui.text_colored(theme::FAINT, "?");
    let note = if mixed {
        "\nThe selected placements differ here (the first one's value is shown)."
    } else {
        ""
    };
    ui.set_item_tooltip(format!("{} at {:#x}  {}{note}", f.name, f.offset, f.evidence));
    ui.same_line_with_pos(LABEL);
}

/// One field's row; returns the edit made.
fn field_row(
    ui: &Ui,
    scenario: &Scenario,
    kind: BlockKind,
    f: &FieldDef,
    value: Value,
    values: &[Value],
    mixed: bool,
    state: &mut InspectorState,
    done: &mut bool,
) -> Option<FieldEdit> {
    let id = |s: &str| format!("##{}-{}", f.name, s);
    match (f.role, value) {
        (Role::Facing, Value::Float(x)) => {
            label(ui, f, "facing", mixed);
            let mut d = degrees(x);
            let number_w = ui.content_region_avail()[0] - ui.calc_text_size("°")[0] - 3.0;
            let edit = drag_fmt(ui, &id("facing"), number_w, 0.5, 1, &mut d)
                .then(|| FieldEdit::Set(Value::Float(d.to_radians())));
            *done |= ui.is_item_deactivated_after_edit();
            ui.same_line_with_spacing(0.0, 3.0);
            ui.text_colored(theme::FAINT, "°");
            edit
        }
        (Role::Scale, Value::Float(x)) => {
            label(ui, f, "scale", mixed);
            let mut s = if x == 0.0 { 1.0 } else { x };
            let r = theme::number_f32(ui, &id("scale"), &mut s, ui.content_region_avail()[0], 0.01, 2)
                .then(|| FieldEdit::Set(Value::Float(s.clamp(0.01, 100.0))));
            ui.set_item_tooltip("0 in the map reads as 1");
            r
        }
        (Role::PaletteIndex, Value::Int(x)) => {
            label(ui, f, "type", mixed);
            let palette = &scenario.block(kind).palette;
            let name = |i: i64| -> String {
                usize::try_from(i)
                    .ok()
                    .and_then(|i| palette.get(i))
                    .filter(|r| !r.is_none())
                    .map(|r| {
                        let name = tag_api::path_name(scenario.tag_name(r.id).unwrap_or(""), r.group);
                        format!("{i}: {name}")
                    })
                    .unwrap_or_else(|| if i < 0 { "No entry".into() } else { format!("Missing palette entry {i}") })
            };
            let options: Vec<(i64, String)> =
                (-1..palette.len() as i64).map(|i| (i, name(i))).collect();
            search_combo(ui, &id("palette"), &name(x), x, &options, state)
                .map(|i| FieldEdit::Set(Value::Int(i)))
        }
        (_, Value::Tag(r)) => {
            label(ui, f, f.name, mixed);
            let text = |r: TagRef| {
                if r.is_none() {
                    "none".to_owned()
                } else {
                    format!(
                        "{}  [{}]",
                        tag_api::path_name(scenario.tag_name(r.id).unwrap_or(""), r.group),
                        crate::app::kinds::group_id(r.group)
                    )
                }
            };
            let mut options: Vec<(TagRef, String)> = scenario
                .tags
                .iter()
                .filter(|(_, t)| scenario_edit::layout::ITEM_GROUPS.contains(&t.group.0))
                .map(|(&id, t)| {
                    let o = TagRef { group: t.group, id };
                    (o, text(o))
                })
                .collect();
            options.sort_by(|a, b| a.1.cmp(&b.1));
            search_combo(ui, &id("tag"), &text(r), r, &options, state)
                .map(|t| FieldEdit::Set(Value::Tag(t)))
        }
        (_, Value::Int(x)) if is_flags(f) => {
            // The placement schema exposes raw bits. Number every checkbox so the
            // displayed field and the bit written by a multi-edit agree.
            let count = (x as u32).count_ones();
            let title = format!("{} · {count} set{}", f.name, if mixed { " *" } else { "" });
            if theme::fold(ui, format!("{title}###{}-bits", f.name), true) {
                flag_bits(ui, f, x, values)
            } else {
                None
            }
        }
        (_, Value::Int(x)) if kind == BlockKind::NetgameFlags && f.name == "type" => {
            label(ui, f, "type", mixed);
            let text = |v: i64| match flag_type_name(v) {
                Some(n) => format!("{v}: {n}"),
                None => v.to_string(),
            };
            let options: Vec<(i64, String)> = (0..=18).map(|v| (v, text(v))).collect();
            let r = search_combo(ui, &id("flagtype"), &text(x), x, &options, state)
                .map(|v| FieldEdit::Set(Value::Int(v)));
            ui.set_item_tooltip("Unidentified flag types are shown by their raw value");
            r
        }
        (_, Value::Int(mut x)) => {
            label(ui, f, f.name, mixed);
            let mut width = ui.content_region_avail()[0];
            if f.name == "respawn time" {
                width -= ui.calc_text_size("s")[0] + 3.0;
            }
            ui.set_next_item_width(-1.0);
            let (lo, hi) = match f.ty {
                FieldType::U8 => (0i64, 0xff),
                FieldType::I16 => (-0x8000, 0x7fff),
                FieldType::U16 => (0, 0xffff),
                _ => (0, 0xffff_ffff),
            };
            let r = theme::number_i64(ui, &id("int"), &mut x, width, 0.1, lo, hi)
                .then_some(FieldEdit::Set(Value::Int(x)));
            match (f.name, kind) {
                ("respawn time", _) => {
                    ui.set_item_tooltip("0 uses the collection's default");
                    *done |= ui.is_item_deactivated_after_edit();
                    ui.same_line_with_spacing(0.0, 3.0);
                    ui.text_colored(theme::FAINT, "s");
                }
                ("team", BlockKind::NetgameFlags) => ui.set_item_tooltip("Team 8 is neutral"),
                ("identifier", BlockKind::NetgameFlags) => {
                    ui.set_item_tooltip("Teleporter channel or territory index")
                }
                _ => {}
            }
            r
        }
        (_, Value::Float(mut x)) => {
            label(ui, f, f.name, mixed);
            ui.set_next_item_width(-1.0);
            theme::number_f32(ui, &id("float"), &mut x, ui.content_region_avail()[0], 0.01, 3)
                .then_some(FieldEdit::Set(Value::Float(x)))
        }
        (_, Value::Vec3(v)) => {
            vector_row(ui, f, values, mixed, v, done)
        }
    }
}

/// A float number field of `width`, `decimals` places (`theme::number_f32`).
fn drag_fmt(ui: &Ui, label: &str, width: f32, speed: f32, decimals: usize, value: &mut f32) -> bool {
    theme::number_f32(ui, label, value, width, speed, decimals)
}

/// Placement rotations are stored as Rz(yaw) · Ry(−pitch) · Rx(roll).
/// Map the labelled axis to its stored component and rotation direction.
fn axis_component(rotation: bool, axis: usize) -> (usize, f32) {
    if rotation { [(2, 1.0), (1, -1.0), (0, 1.0)][axis] } else { (axis, 1.0) }
}

fn vector_row(
    ui: &Ui,
    f: &FieldDef,
    values: &[Value],
    mixed: bool,
    v: [f32; 3],
    done: &mut bool,
) -> Option<FieldEdit> {
    let rotation = f.role == Role::Rotation;
    let unit = match f.role {
        Role::Position => "wu",
        Role::Rotation => "°",
        _ => "",
    };
    label(ui, f, f.name, mixed);
    let gap = 3.0;
    let unit_width = if unit.is_empty() { 0.0 } else { ui.calc_text_size(unit)[0] + gap };
    let width = (ui.content_region_avail()[0] - unit_width - 2.0 * gap) / 3.0;
    let mut out = None;
    for (axis, name) in ["X", "Y", "Z"].into_iter().enumerate() {
        let (k, sign) = axis_component(rotation, axis);
        if axis > 0 {
            ui.same_line_with_spacing(0.0, gap);
        }
        let differs = values.iter().any(|x| x.as_vec3().is_some_and(|x| x[k] != v[k]));
        let label = if differs { format!("{name}*") } else { name.to_owned() };
        ui.text_colored(theme::AXES[axis], &label);
        if rotation {
            ui.set_item_tooltip(["Roll", "Negative pitch", "Yaw"][axis]);
        }
        ui.same_line_with_spacing(0.0, gap);
        let mut x = if rotation { degrees(sign * v[k]) } else { v[k] };
        let number_w = (width - ui.calc_text_size(&label)[0] - gap).max(1.0);
        let speed = if rotation { 0.5 } else { 0.05 };
        if drag_fmt(ui, &format!("##{}-{k}", f.name), number_w, speed, 2, &mut x) {
            let value = if rotation { sign * x.to_radians() } else { x };
            out = Some(FieldEdit::Component(k, value));
        }
        *done |= ui.is_item_deactivated_after_edit();
    }
    if !unit.is_empty() {
        ui.same_line_with_spacing(0.0, gap);
        ui.text_colored(theme::FAINT, unit);
    }
    out
}

/// Up to eight bits per row. Show the difference in text for a mixed bit.
fn flag_bits(ui: &Ui, f: &FieldDef, first: i64, values: &[Value]) -> Option<FieldEdit> {
    let pitch = 24.0 + ui.calc_text_size("31*")[0] + 4.0;
    let columns = ((ui.content_region_avail()[0] / pitch).floor() as u32).clamp(1, 8);
    let left = ui.cursor_pos()[0];
    let mut out = None;
    for bit in 0..32u32 {
        if bit % columns != 0 {
            ui.same_line_with_pos(left + (bit % columns) as f32 * pitch);
        }
        let mask = 1i64 << bit;
        let mut on = first & mask != 0;
        let mixed = values.iter().any(|v| v.as_int().is_some_and(|x| (x & mask != 0) != on));
        let mark = if mixed { "*" } else { "" };
        if theme::checkbox(ui, &format!("{bit}{mark}##{}-bit{bit}", f.name), &mut on) {
            out = Some(FieldEdit::Bit(bit, on));
        }
        ui.set_item_tooltip(format!("Bit {bit}{}", if mixed { " (mixed selection)" } else { "" }));
    }
    out
}

/// A combo whose popup starts with a search box: only options whose text
/// has every typed word are listed.
fn search_combo<T: Copy + PartialEq>(
    ui: &Ui,
    id: &str,
    preview: &str,
    current: T,
    options: &[(T, String)],
    state: &mut InspectorState,
) -> Option<T> {
    ui.set_next_item_width(-1.0);
    let mut chosen = None;
    if let Some(_c) = theme::combo(ui, &id, &preview, 160.0) {
        if ui.is_window_appearing() {
            state.search.clear();
            ui.set_keyboard_focus_here();
        }
        ui.set_next_item_width(-1.0);
        ui.input_text(format!("{id}-search"), &mut state.search)
            .hint(format!("{} Search", icon::SEARCH))
            .build();
        for (option_index, (value, text)) in options
            .iter().enumerate()
            .filter(|(_, (_, t))| crate::ui::outliner::matches(&state.search, "", t, usize::MAX))
        {
            if ui
                .selectable_config(format!("{text}##option-{option_index}"))
                .selected(*value == current)
                .build()
            {
                chosen = Some(*value);
            }
        }
    }
    chosen.filter(|v| *v != current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use scenario_edit::layout;

    #[test]
    fn conflict_buttons_follow_the_selected_placement() {
        let temp = crate::play::testing::Temp::new("inspector-conflict");
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        app.dispatch(Action::OpenSource(temp.map("example")));
        app.pairing.pending.push(serde_json::json!({
            "target": {"block": "netgame_flags", "index": 0},
            "field": "position", "at": 123, "conflict": true, "why": "the game changed the field"
        }));
        app.pairing.link = Some(crate::play::Play::new().link_view(&app).into());

        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut ctx, fonts) = crate::context(None);
        ctx.font_atlas().try_claim_legacy_renderer().unwrap().build();
        ctx.io_mut().set_display_size([600.0, 800.0]);
        ctx.io_mut().set_delta_time(1.0 / 60.0);
        let mut state = InspectorState::default();
        for (kind, marked) in [
            (BlockKind::NetgameFlags, true),
            (BlockKind::StartingLocations, false),
        ] {
            app.dispatch(Action::Select(Some((kind, 0))));
            let ui = ctx.frame();
            crate::probe::begin();
            ui.window("Placement inspector")
                .size([580.0, 780.0], dear_imgui_rs::Condition::Always)
                .build(|| draw(ui, &fonts, &mut app, &mut state));
            let items = crate::probe::items();
            for label in ["Take the game's value###take", "Overwrite###overwrite"] {
                assert_eq!(
                    items.iter().any(|item| item.label == label),
                    marked,
                    "{kind:?} {label}"
                );
            }
            let _ = ctx.render_legacy();
        }
    }

    #[test]
    fn inline_xyz_rotations_address_roll_negative_pitch_and_yaw() {
        for (axis, &(stored, sign)) in [(2, 1.0), (1, -1.0), (0, 1.0)].iter().enumerate() {
            assert_eq!(axis_component(true, axis), (stored, sign));
            assert_eq!(axis_component(false, axis), (axis, 1.0));
        }
    }

    #[test]
    fn angles_show_between_minus_and_plus_half_a_turn() {
        assert!((degrees(std::f32::consts::FRAC_PI_2) - 90.0).abs() < 1e-4);
        assert!((degrees(3.0 * std::f32::consts::FRAC_PI_2) + 90.0).abs() < 1e-3);
        assert!((degrees(-std::f32::consts::PI) - 180.0).abs() < 1e-3);
        assert!((degrees(4.0 * std::f32::consts::PI)).abs() < 1e-3);
    }

    #[test]
    fn fields_fall_under_their_headings() {
        let flags = layout::block(BlockKind::NetgameEquipment);
        let heading = |k: BlockKind, name: &str| section(k, layout::block(k).field(name).unwrap());
        assert_eq!(heading(BlockKind::Weapons, "position"), "Transform");
        assert_eq!(heading(BlockKind::Weapons, "rotation"), "Transform");
        assert_eq!(heading(BlockKind::Weapons, "scale"), "Transform");
        assert_eq!(heading(BlockKind::Weapons, "palette index"), "Object");
        assert_eq!(heading(BlockKind::NetgameEquipment, "item"), "Object");
        assert_eq!(
            heading(BlockKind::NetgameEquipment, "respawn time"),
            "Spawn"
        );
        assert_eq!(heading(BlockKind::StartingLocations, "team"), "Settings");
        assert!(is_flags(flags.field("flags").unwrap()));
        assert!(is_flags(
            layout::block(BlockKind::Weapons)
                .field("placement flags")
                .unwrap()
        ));
        assert!(!is_flags(flags.field("respawn time").unwrap()));
    }

    #[test]
    fn netgame_flag_types_are_named_where_the_enum_names_them() {
        assert_eq!(flag_type_name(0), Some("CTF flag spawn"));
        assert_eq!(flag_type_name(4), Some("Oddball spawn"));
        assert_eq!(flag_type_name(12), Some("Hill marker"));
        assert_eq!(flag_type_name(18), Some("Hill marker"));
        assert_eq!(flag_type_name(19), None);
    }

    #[test]
    fn merge_keys_follow_the_selection_and_the_field() {
        let a = [(BlockKind::Weapons, 0)];
        let b = [(BlockKind::Weapons, 0), (BlockKind::Weapons, 1)];
        assert_eq!(merge_key(&a, "position"), merge_key(&a, "position"));
        assert_ne!(merge_key(&a, "position"), merge_key(&b, "position"));
        assert_ne!(merge_key(&a, "position"), merge_key(&a, "rotation"));
    }
}
