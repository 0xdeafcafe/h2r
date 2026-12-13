//! The scenario inspector: the selection's Properties, and the tags it
//! references.
//!
//! - A placement's Properties are `placement.rs`, drawn with the shared
//!   field controls of `ui/props.rs` (docs/apps/studio/editor-scenario.md,
//!   "Properties"): a readable header, then every field in one aligned
//!   column, the same for every kind.
//! - A trigger volume, a collision surface and a pathfinding pick are read
//!   here.
//! - The referenced tag chain follows, with its fields.
//! - While the viewport has picked the sky, the clouds or the sun, their
//!   panels (`sky.rs`) take the inspector's place.
//!
//! With many selected, only the fields every one has are shown; a field
//! whose values differ reads "Mixed", and an edit writes only what was
//! touched (one component of a vector, one bit of flags) to each. Every
//! edit is one undo step; a drag is one step however long.
mod area;
mod placement;
mod sky;

use crate::ui::controls;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use dear_imgui_rs::Ui;
use map::TagId;
use scenario_edit::layout::{FieldDef, FieldType, Role};
use scenario_edit::session::FieldEdit;
use scenario_edit::{BlockKind, Value};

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
    /// The Sky, Clouds and Sun panels' state.
    sky: sky::SkyUi,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TagScope<'a> {
    ScenarioEditable,
    ScenarioReadOnly(&'static str),
    SharedPayload { map: &'a str, reason: &'static str },
    Unavailable(&'static str),
}

fn tag_scope<'a>(access: &Access, elsewhere: Option<&'a str>) -> TagScope<'a> {
    match access {
        Access::Edit => TagScope::ScenarioEditable,
        Access::Read(reason) => TagScope::ScenarioReadOnly(reason),
        Access::None(reason) => match elsewhere {
            Some(map) => TagScope::SharedPayload { map, reason },
            None => TagScope::Unavailable(reason),
        },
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
        if crate::theme::ButtonKind::Secondary.draw(ui, format!("{} Frame", icon::FOCUS)) {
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
    if crate::theme::ButtonKind::Danger.draw(ui, format!("{} Delete", icon::TRASH)) {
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
        ui.same_line_with_pos(super::props::LABEL);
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
        ui.same_line_with_pos(super::props::LABEL);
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
    let kind = crate::app::geometry_kind::GeometryKind::Collision;
    super::controls::mark_badge(ui, kind.mark(), kind.label(), kind.badge());
    ui.set_item_tooltip(kind.about());
    ui.text_disabled(match s.class {
        SurfaceClass::Drawn => "Drawn: a render face covers it",
        SurfaceClass::CollisionOnly => "Collision only: nothing drawn covers it",
    });
    if crate::theme::ButtonKind::Secondary.draw(ui, format!("{} Frame", icon::FOCUS)) {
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
    if crate::theme::ButtonKind::Secondary.draw(ui, format!("{} Frame", icon::FOCUS)) {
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
    if let Some(pick) = app.pairing.environment.picked {
        sky::draw(ui, app, &mut state.sky, pick);
        return;
    }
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
    if app.session.scenario().is_none() {
        return;
    }
    // The placement's Properties (`placement.rs`); a reference followed
    // from it shows that tag next frame.
    if placement::draw(ui, fonts, app, state, kind, index) {
        return;
    }
    let selection = app.session.selection();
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
    breadcrumbs(ui, app, location, tag, &mut actions);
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

/// One row: Back and Forward, Undo and Redo of the tag's document, then
/// the trail of tags.
fn breadcrumbs(ui: &Ui, app: &App, location: &NavLocation, tag: TagId, actions: &mut Vec<Action>) {
    for (id, tip, forward, dir, action) in [
        ("tags-back", "Back", false, theme::Chevron::Left, NavAction::Back),
        ("tags-forward", "Forward", true, theme::Chevron::Right, NavAction::Forward),
    ] {
        let off = ui.begin_disabled_with_cond(!app.can_navigate(forward));
        if theme::chevron_button(ui, id, tip, dir) {
            actions.push(Action::Navigate(action));
        }
        off.end();
        ui.same_line_with_spacing(0.0, 2.0);
    }
    // The tag's document is the stack, as for every editor (docs/editor/
    // studio-flow.md, "Shared patterns"): its own writes and its editor's
    // steps, taken newest first.
    let can = app.doc_can(Doc::Tag(tag));
    for (glyph, id, tip, on, action) in [
        (icon::UNDO, "tags-undo", "Undo the last edit to this tag", can.0, Action::UndoDoc(Doc::Tag(tag))),
        (icon::REDO, "tags-redo", "Redo the edit to this tag", can.1, Action::RedoDoc(Doc::Tag(tag))),
    ] {
        let off = ui.begin_disabled_with_cond(!on);
        if controls::tool(ui, glyph, id, false, false) {
            actions.push(action);
        }
        off.end();
        ui.set_item_tooltip(tip);
        ui.same_line_with_spacing(0.0, 2.0);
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
        ui.text_disabled(controls::fit_text(ui, path, ui.content_region_avail()[0]));
        ui.set_item_tooltip(path);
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
        ui.label_text("Open scenario", map);
    }
    ui.label_text("Payload", format!("{} bytes", t.size));
    match tag_scope(&t.access, t.elsewhere.as_deref()) {
        TagScope::ScenarioEditable => ui.label_text("Scope", "Scenario tag · editable"),
        TagScope::ScenarioReadOnly(reason) => {
            ui.label_text("Scope", "Scenario tag · read only");
            ui.text_disabled(reason);
        }
        TagScope::SharedPayload { map, reason } => {
            ui.label_text("Scope", format!("Shared payload · {map}"));
            ui.text_disabled(reason);
        }
        TagScope::Unavailable(reason) => {
            ui.label_text("Scope", "Scenario tag · unavailable");
            ui.text_disabled(reason);
        }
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
            // What an edit to it changes: the count of its uses, on one
            // line, whole on hover.
            let words = used.get(&id).map_or_else(
                || "Edits affect every placement and tag that uses this tag.".to_owned(),
                shared_words,
            );
            ui.text_disabled(controls::fit_text(ui, &words, ui.content_region_avail()[0]));
            ui.set_item_tooltip(&words);
        }
        Access::Read(why) | Access::None(why) => {
            ui.text_disabled(controls::fit_text(ui, why, ui.content_region_avail()[0]));
            ui.set_item_tooltip(why);
        }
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
        if controls::ghost(ui, "Revert for this scenario", &format!("revert{asset}")) {
            actions.push(Action::RevertAsset { asset });
        }
    } else if rows.iter().any(|r| !r.forked && r.change == "edit")
        && controls::ghost(ui, "Fork for this scenario", &format!("fork{asset}"))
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
/// Placement rotations are stored as Rz(yaw) · Ry(−pitch) · Rx(roll).
/// Map the labelled axis to its stored component and rotation direction.
fn axis_component(rotation: bool, axis: usize) -> (usize, f32) {
    if rotation { [(2, 1.0), (1, -1.0), (0, 1.0)][axis] } else { (axis, 1.0) }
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

#[cfg(test)]
mod tests {
    use super::*;
    use scenario_edit::geometry::flag_type_name;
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
    fn tag_scope_names_editability_and_shared_payload_source() {
        assert_eq!(tag_scope(&Access::Edit, None), TagScope::ScenarioEditable);
        assert_eq!(
            tag_scope(&Access::Read("scenario-owned"), None),
            TagScope::ScenarioReadOnly("scenario-owned")
        );
        assert_eq!(
            tag_scope(&Access::None("no data"), Some("shared")),
            TagScope::SharedPayload {
                map: "shared",
                reason: "no data",
            }
        );
        assert_eq!(
            tag_scope(&Access::None("no data"), None),
            TagScope::Unavailable("no data")
        );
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

/// A float field with `decimals` shown, for the volume frame's rows.
fn drag_fmt(ui: &Ui, label: &str, width: f32, speed: f32, decimals: usize, value: &mut f32) -> bool {
    theme::number_f32(ui, label, value, width, speed, decimals)
}
