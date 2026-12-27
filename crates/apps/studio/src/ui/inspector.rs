//! The scenario inspector: the selection's Properties, and the tags it
//! references.
//!
//! - A placement's Properties are `placement.rs`, drawn with the shared
//!   field controls of `ui/props.rs` (docs/apps/studio/editor-scenario.md,
//!   "Properties"): a readable header, then every field in one aligned
//!   column, the same for every kind.
//! - A trigger volume, a collision surface and a pathfinding pick are read
//!   here, each on the data-view kit: a page header with **Frame**, folds
//!   of fact rows, and a volume's box as the Properties panel's bars. A
//!   surface or bot polygon with something wrong says what, why and where,
//!   with **Frame it** (docs/apps/studio/editor-scenario.md, "Geometry
//!   picks").
//! - The referenced tag chain follows, with its fields.
//! - With a paired game on the map, the selected object's state there
//!   comes first (`live.rs`).
//! - While the viewport has picked the sky, the clouds or the sun, their
//!   panels (`sky.rs`) take the inspector's place.
//!
//! With many selected, only the fields every one has are shown; a field
//! whose values differ reads "Mixed", and an edit writes only what was
//! touched (one component of a vector, one bit of flags) to each. Every
//! edit is one undo step; a drag is one step however long.
mod area;
pub(crate) use area::merge_key as area_merge_key;
mod live;
mod placement;
mod sky;

use crate::ui::controls::{self, HeadAction, PageHead, WriteChip};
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
use crate::theme::{self, ButtonKind, icon};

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

pub(crate) fn merge_key(selection: &[(BlockKind, usize)], field: &str) -> u64 {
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

/// An issue's mark for a row drawn by hand (the Outliner's tree): the
/// words after its title and the title's ink.
pub(super) fn issue_mark(issue: Option<&Issue>) -> Option<(&'static str, [f32; 4])> {
    issue.and_then(|i| field_mark(i.kind)).map(|(tone, mark)| (mark, theme::link_colour(tone)))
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

/// A finding on the selected geometry: what is wrong, why it matters,
/// where it is, and the one step that goes there (**Frame it**, which
/// puts the selection in view). `warn` is a problem, in amber; else it is
/// worth knowing, in blue.
#[derive(Clone, Debug, PartialEq)]
struct Notice {
    warn: bool,
    what: String,
    why: String,
    at: String,
}

/// Ring points farther than this from their surface's plane are
/// reported, as Map Review's geometry check reports them
/// (`app/map_review/geometry.rs`).
const OFF_PLANE: f32 = 0.05;
/// A surface with less area than this blocks nothing.
const MIN_AREA: f32 = 1e-6;

fn vector(p: [f32; 3]) -> String {
    format!("{:.2}, {:.2}, {:.2}", p[0], p[1], p[2])
}

/// What is worth saying of a collision surface, worst first: corners
/// that are not numbers, too few corners, no area, corners off the plane,
/// and collision with nothing drawn over it.
fn surface_notices(s: &scenario_edit::collision_view::CollisionSurface) -> Vec<Notice> {
    use scenario_edit::collision_view::SurfaceClass;
    let name = crate::viewport::surface_label(s);
    let finite = s.plane.iter().chain(s.ring.iter().flatten()).all(|x| x.is_finite());
    if !finite {
        return vec![Notice {
            warn: true,
            what: "Its plane or corners are not numbers".into(),
            why: "Nothing collides with it, so players and shots pass through here. Rebuilding the BSP's \
                  collision from its geometry replaces it."
                .into(),
            at: name,
        }];
    }
    let at = format!("{name}, centred at {}", vector(s.center()));
    if s.ring.len() < 3 {
        let n = s.ring.len();
        return vec![Notice {
            warn: true,
            what: format!("Only {n} corner{}", if n == 1 { "" } else { "s" }),
            why: "A surface needs three corners to block anything, so this one is a gap in the collision.".into(),
            at,
        }];
    }
    let mut out = Vec::new();
    let n = s.normal();
    let off = s.ring.iter().map(|p| (n[0] * p[0] + n[1] * p[1] + n[2] * p[2] - s.plane[3]).abs()).fold(0.0, f32::max);
    if s.area() < MIN_AREA {
        out.push(Notice {
            warn: true,
            what: "It has no area".into(),
            why: "Its corners lie on one line, so it blocks nothing. Retail maps hold a few; it matters only \
                  where a player falls through."
                .into(),
            at: at.clone(),
        });
    } else if off > OFF_PLANE {
        out.push(Notice {
            warn: true,
            what: format!("Corners up to {off:.2} wu off its plane"),
            why: "The game collides with the plane, not the corners, so a player can stand above or sink into \
                  what is drawn here."
                .into(),
            at: at.clone(),
        });
    }
    if matches!(s.class, SurfaceClass::CollisionOnly) {
        out.push(Notice {
            warn: false,
            what: "Collision with nothing drawn over it".into(),
            why: "Players and shots stop at a surface they cannot see. Maps use these as invisible walls; \
                  anywhere else it marks a hole in the drawn geometry."
                .into(),
            at,
        });
    }
    out
}

/// The notices, each its glyph and what in its tone, then why and where
/// in dim, wrapped to the panel, then **Frame it**. Whether one was
/// pressed.
fn draw_notices(ui: &Ui, list: &[Notice]) -> bool {
    let mut frame = false;
    for (i, n) in list.iter().enumerate() {
        let (glyph, tone) = if n.warn { (icon::ALERT_TRIANGLE, theme::WARN) } else { (icon::INFO, theme::INFO) };
        controls::note(ui, &format!("{glyph}  {}", n.what), Some(tone));
        controls::note(ui, &n.why, None);
        controls::note(ui, &n.at, Some(theme::FAINT));
        frame |= controls::ghost(ui, "Frame it", &format!("geometry-notice-{i}"));
        ui.set_item_tooltip("Put it in the middle of the World (F)");
        ui.spacing();
    }
    frame
}

/// Facts in one label column, each value wrapped in it: `(label, unit,
/// value)`.
fn fact_rows(ui: &Ui, rows: &[(&str, &str, String)]) {
    let labels: Vec<(&str, &str)> = rows.iter().map(|(l, u, _)| (*l, *u)).collect();
    let column = controls::section_column(ui, &labels);
    for (label, unit, value) in rows {
        controls::fact_row(ui, label, unit, value, column, None);
    }
}

/// Why a collision surface or a navigation pick cannot be edited here.
const PICK_READ_ONLY: &str = "Read from the map's BSP. Edit collision through the BSP's geometry tools.";

/// The selected trigger volume: a header with **Frame** and **Delete**,
/// its box as X, Y, Z bars, its frame read only, and what uses it.
fn volume(ui: &Ui, app: &mut App, index: usize) {
    use scenario_edit::volumes::{Holder, VolumeKind};
    let Some(volumes) = app.session.volumes() else {
        return;
    };
    let v = volumes.triggers[index].clone();
    let title = volumes.label(index);
    let kinds: Vec<&str> = volumes
        .kinds(index)
        .into_iter()
        .map(|k| scenario_edit::layers::LayerId::Volume(k).label())
        .collect();
    let holders = volumes.holders(index);
    let refusal = app.session.volume_remove_refusal(VolumeKind::Trigger, index);
    let locked = app.session.scenario().and_then(|s| s.volume_refusal(VolumeKind::Trigger));
    let path = if kinds.is_empty() { format!("#{index}") } else { format!("#{index} \u{b7} {}", kinds.join(", ")) };
    let unplaced = "Its frame follows a placed object, which only a running game places";
    let buttons = [
        HeadAction { text: "Frame", id: "volume-frame", kind: ButtonKind::Secondary, off: (!v.in_world()).then_some(unplaced) },
        HeadAction { text: "Delete", id: "volume-delete", kind: ButtonKind::Danger, off: refusal.as_deref() },
    ];
    let mut actions = Vec::new();
    let head = PageHead { glyph: (icon::BOX, theme::DIM), title: &title, kind: "trigger volume", path: &path, write: None, actions: &buttons };
    match controls::page_header(ui, &head) {
        Some(0) => actions.push(Action::FocusSelected),
        Some(1) => actions.push(Action::RemoveVolume(VolumeKind::Trigger, index)),
        _ => {}
    }
    if !v.in_world() {
        controls::note(ui, &format!("{unplaced}, so the World does not draw it."), None);
    }
    let (mut edited, mut done) = (None, false);
    if controls::page_section(ui, "volume-box", "Box", None, true) {
        let why = locked.as_deref().or_else(|| (!v.in_world()).then_some(unplaced));
        let d = theme::off(ui, why);
        (edited, done) = volume_box(ui, &v.frame);
        d.end();
        if let Some(why) = &locked {
            controls::note(ui, why, None);
        }
        let mut rows = vec![
            ("Origin (corner)", "wu", vector(v.frame.origin)),
            ("Forward", "", vector(v.frame.forward)),
            ("Up", "", vector(v.frame.up)),
        ];
        if let Some(parent) = v.parent {
            rows.push(("Parent object name", "", format!("#{parent}")));
        }
        fact_rows(ui, &rows);
    }
    if controls::page_section(ui, "volume-uses", "Uses", Some(holders.len()), true) {
        if v.in_world() {
            bsp_link_menu(ui, app, index, &mut actions);
        }
        if holders.is_empty() {
            controls::note(ui, "No switches or kill triggers use this volume.", None);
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
            if theme::MenuEntry::new("Allow growing full blocks").icon(icon::PLUS).show(ui) {
                actions.push(Action::SetAllowGrowth(true));
            }
            return;
        }
        ui.text_disabled("From");
        for (from, label) in &names {
            if let Some(_from) = ui.begin_menu(label) {
                ui.text_disabled("To");
                for (to, name) in names.iter().filter(|(index, _)| index != from) {
                    if theme::MenuEntry::new(name).show(ui) {
                        actions.push(Action::LinkBsp(scenario_edit::volumes::BspSwitch {
                            volume, from: *from, to: *to,
                        }));
                    }
                }
            }
        }
    }
}

/// The box's centre, size and (when it stands upright) its facing, as the
/// Properties panel's bars: the new box when one changed, and whether a
/// drag ended.
fn volume_box(
    ui: &Ui,
    frame: &scenario_edit::volumes::Frame,
) -> (Option<scenario_edit::volumes::Frame>, bool) {
    use super::props::{self, Axis, Label};
    use scenario_edit::volumes::Frame;
    let (Some([forward, _, up]), Some(centre)) = (frame.axes(), frame.center()) else {
        return (None, false);
    };
    let mut done = false;
    let mut row = |id: &str, text: &str, help: &str, v: [f32; 3]| {
        props::label(ui, id, &Label { text, unit: "wu", help, mixed: false, shipped: None });
        let letters = ["X", "Y", "Z"];
        let axes: [Axis; 3] = std::array::from_fn(|k| Axis {
            id: format!("##volume-{id}-{k}"),
            value: v[k],
            mixed: false,
            letter: letters[k],
            tip: "",
        });
        let e = props::axes(ui, &axes, 0.05, 2);
        done |= e.done;
        e.changed.map(|(k, x)| {
            let mut v = v;
            v[k] = x;
            v
        })
    };
    let mut out = None;
    let new_centre = row("centre", "Centre", "The middle of the box", centre);
    let new_size = row("size", "Size", "The box's length along its forward, side and up axes", frame.size);
    let (centre, size) = (new_centre.unwrap_or(centre), new_size.unwrap_or(frame.size).map(|x| x.max(0.01)));
    if new_centre.is_some() || new_size.is_some() {
        out = Frame::around(centre, forward, up, size);
    }
    // An upright box turns by its facing here; any box turns with the
    // gizmo.
    if (up[2] - 1.0).abs() < 1e-4 {
        let yaw = forward[1].atan2(forward[0]).to_degrees();
        props::label(ui, "volume-facing", &Label { text: "Facing", unit: "\u{b0}", help: "The box's turn about the vertical", mixed: false, shipped: None });
        let e = props::number(ui, "##volume-facing", yaw, false, 0.0, 0.5, 1);
        if let Some((_, yaw)) = e.changed {
            let (s, c) = yaw.to_radians().sin_cos();
            out = Frame::around(centre, [c, s, 0.0], up, size);
        }
        done |= e.done;
    }
    (out, done)
}

/// The selected level collision surface, read only: a header with
/// **Frame**, its geometry kind, what is worth saying of it (each with
/// where it is and **Frame it**), its plane, flags and material, and its
/// ring under a closed fold.
fn surface(ui: &Ui, app: &mut App) {
    use scenario_edit::collision_view::SurfaceClass;
    let Some(s) = app.session.selected_surface_data().cloned() else {
        return;
    };
    let title = crate::viewport::surface_label(&s);
    let buttons = [HeadAction { text: "Frame", id: "surface-frame", kind: ButtonKind::Secondary, off: None }];
    let head = PageHead {
        glyph: (icon::BOX, theme::DIM),
        title: &title,
        kind: "collision surface",
        path: match s.class {
            SurfaceClass::Drawn => "Drawn: a render face covers it",
            SurfaceClass::CollisionOnly => "Collision only: nothing drawn covers it",
        },
        write: Some(WriteChip::ReadOnly(PICK_READ_ONLY)),
        actions: &buttons,
    };
    let mut frame = controls::page_header(ui, &head) == Some(0);
    let kind = crate::app::geometry_kind::GeometryKind::Collision;
    controls::mark_badge(ui, kind.mark(), kind.label(), kind.badge());
    ui.set_item_tooltip(kind.about());
    frame |= draw_notices(ui, &surface_notices(&s));
    if controls::page_section(ui, "surface-facts", "Surface", None, true) {
        let p = s.plane;
        let rows = [
            ("Plane", "", format!("{:.3}, {:.3}, {:.3}, d {:.3}", p[0], p[1], p[2], p[3])),
            ("Covered", "", format!("{:.0}%", s.covered * 100.0)),
            ("Flags", "", format!("0x{:02x}", s.flags)),
            ("Breakable surface", "", if s.breakable == 0xff { "None".to_owned() } else { s.breakable.to_string() }),
            ("Material", "", s.material.to_string()),
            ("Area", "wu\u{b2}", format!("{:.2}", s.area())),
        ];
        fact_rows(ui, &rows);
        controls::note(ui, "Flag bit 3 marks a breakable surface; the other bits are not decoded yet.", None);
    }
    if controls::page_section(ui, "surface-ring", "Corners", Some(s.ring.len()), false) {
        let rows: Vec<(String, String)> = s.ring.iter().enumerate().map(|(i, q)| (i.to_string(), vector(*q))).collect();
        let rows: Vec<(&str, &str, String)> = rows.iter().map(|(i, q)| (i.as_str(), "", q.clone())).collect();
        fact_rows(ui, &rows);
    }
    if frame {
        app.dispatch(Action::FocusSelected);
    }
}

/// The selected navigation thing, read only: a pathfinding sector's
/// flags and links, a bot polygon's links (and a notice when it lies
/// outside the map), a bot link's kind and ends, or a spot's state and
/// what the files say of it.
fn nav_pick(ui: &Ui, app: &mut App, pick: scenario_edit::nav_view::NavPick) {
    use scenario_edit::nav_view::NavPick;
    let title = crate::viewport::nav::label(&app.session, pick);
    let kind = match pick {
        NavPick::Sector(_) => "AI pathfinding sector",
        NavPick::BotPoly(_) => "bot polygon",
        NavPick::BotLink(_) => "bot link",
        NavPick::Spot(_) => "bot spot",
    };
    let buttons = [HeadAction { text: "Frame", id: "nav-frame", kind: ButtonKind::Secondary, off: None }];
    let head = PageHead {
        glyph: (icon::BOX, theme::DIM),
        title: &title,
        kind,
        path: "",
        write: Some(WriteChip::ReadOnly(PICK_READ_ONLY)),
        actions: &buttons,
    };
    let mut frame = controls::page_header(ui, &head) == Some(0);
    let v3 = vector;
    let mut rows: Vec<(&str, &str, String)> = Vec::new();
    let mut list: Vec<String> = Vec::new();
    let mut notices = Vec::new();
    let session = &app.session;
    match pick {
        NavPick::Sector(i) => {
            let Some(s) = session.pathfinding().and_then(|p| p.sectors.get(i)) else {
                return;
            };
            controls::note(ui, "Halo 2's own AI pathfinding: what the AI walks on.", None);
            rows.push(("Sector", "", s.sector.to_string()));
            rows.push(("Flags", "", format!("0x{:04x}", s.flags)));
            rows.push(("Hint", "", if s.hint == 0xffff { "None".into() } else { s.hint.to_string() }));
            rows.push(("Floor", "", if s.floor() { "Yes" } else { "No: a wall or ceiling" }.into()));
            rows.push(("Links", "", s.links.len().to_string()));
            let p = session.pathfinding().map(|p| p.links.as_slice()).unwrap_or_default();
            for &l in &s.links {
                let other = p
                    .iter()
                    .find(|k| k.bsp == s.bsp && k.link == l)
                    .and_then(|k| if k.left == Some(s.sector) { k.right } else { k.left });
                list.push(match other {
                    Some(o) => format!("Link {l}: to sector {o}"),
                    None => format!("Link {l}: an open edge"),
                });
            }
        }
        NavPick::BotPoly(i) => {
            let Some(b) = session.bot_nav() else { return };
            let Some(p) = b.polys.get(i) else { return };
            controls::note(ui, "The bots' own nav mesh polygon.", None);
            rows.push(("Polygon", "", p.poly.to_string()));
            rows.push(("Centre", "wu", v3(p.center())));
            rows.push(("Corners", "", p.verts.len().to_string()));
            if p.out_of_map {
                notices.push(Notice {
                    warn: true,
                    what: "Outside the playable map".into(),
                    why: "Only a glitch reaches it, so bots never plan a route through it.".into(),
                    at: format!("BSP {} bot polygon {}, centred at {}", p.bsp, p.poly, v3(p.center())),
                });
            }
            for l in b.links.iter().filter(|l| l.from == i || l.to == i) {
                let (dir, other) = if l.from == i { ("to", l.to) } else { ("from", l.from) };
                list.push(format!("{} {dir} polygon {}", l.kind.name(), b.polys[other].poly));
            }
        }
        NavPick::BotLink(i) => {
            let Some(b) = session.bot_nav() else { return };
            let Some(l) = b.links.get(i) else { return };
            let traversal = l.kind.traversal();
            rows.push(("Kind", "", l.kind.name().into()));
            rows.push(("From polygon", "", b.polys[l.from].poly.to_string()));
            rows.push(("To polygon", "", b.polys[l.to].poly.to_string()));
            rows.push(("One way", "", if l.one_way { "Yes" } else { "No" }.into()));
            rows.push((if traversal { "Takeoff" } else { "Crossing from" }, "wu", v3(l.a)));
            rows.push((if traversal { "Landing" } else { "Crossing to" }, "wu", v3(l.b)));
        }
        NavPick::Spot(i) => {
            let Some(s) = session.bot_nav().and_then(|b| b.spots.get(i)) else {
                return;
            };
            rows.push(("Kind", "", s.kind().name().into()));
            rows.push(("Source", "", s.source.into()));
            rows.push(("State", "", s.state().name().into()));
            rows.push(("Stand", "wu", v3(s.stand)));
            rows.push(("Score", "", format!("{:.2}", s.score)));
            if s.kind() != scenario_edit::nav_view::SpotKind::Crouch {
                rows.push(("Launch", "", format!("{:.2}", s.launch)));
                rows.push(("Fall", "", format!("{:.2}", s.fall)));
            }
            if let Some(line) = s.line {
                rows.push(("Learned", "", format!("{line}: {} of {} tries bounced", s.hits, s.tries)));
            }
            if s.trials > 0 {
                rows.push(("Verified", "", format!("{} of {} trials", s.ok, s.trials)));
            }
            rows.push(("Ghost run", "", if s.ghost { "Kept" } else { "None" }.into()));
        }
    }
    frame |= draw_notices(ui, &notices);
    if controls::page_section(ui, "nav-facts", "Navigation", None, true) {
        fact_rows(ui, &rows);
    }
    if !list.is_empty() && controls::page_section(ui, "nav-links", "Links", Some(list.len()), true) {
        for line in &list {
            controls::note(ui, line, Some(theme::TEXT));
        }
    }
    if frame {
        app.dispatch(Action::FocusSelected);
    }
}

/// Whether the inspector has a scene pick to show, in [`draw`]'s order: a
/// picked sky, clouds or sun, a trigger volume, a collision surface, a
/// navigation pick, a placement, a live object. The Outliner draws Properties only then
/// (`ui/outliner.rs`), so a pick on open sky or the sun shows there too.
pub fn has_scene_pick(app: &App) -> bool {
    app.pairing.environment.picked.is_some()
        || app.session.selected_volume().is_some()
        || app.session.selected_surface().is_some()
        || app.session.selected_nav().is_some()
        || app.session.selected_stood().is_some()
        || app.session.selected().is_some()
        || app.world_picked().is_some()
        || crate::play::select::selected_object(app).is_some()
}

/// Draw the inspector for the selection and apply its edits.
pub fn draw(ui: &Ui, fonts: &theme::Fonts, app: &mut App, state: &mut InspectorState) {
    if let Some(pick) = app.pairing.environment.picked {
        sky::draw(ui, app, &mut state.sky, pick);
        return;
    }
    if let Some(index) = app.session.selected_volume() {
        volume(ui, app, index);
        return;
    }
    if app.session.selected_surface().is_some() {
        surface(ui, app);
        return;
    }
    if let Some(pick) = app.session.selected_nav() {
        nav_pick(ui, app, pick);
        return;
    }
    // A pick in the World: what it is, over its tag's chain
    // (`ui/world_pick.rs`).
    if super::world_pick::inspector_head(ui, app) {
        return;
    }
    if live::section(ui, app) {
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
/// Tags tool shows a browsed map.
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
    // Edit both or Cancel on a write into shared data, answered here.
    let mut shared_answer = None;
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
            edit_notices(ui, app, &asked, &mut shared_answer);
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
    if let Some(both) = shared_answer {
        app.answer_shared(both);
    }
}

/// **Open in Tags**: the tag's full page, asked for. Editing here never
/// goes there by itself.
fn open_in_tags(ui: &Ui, t: &crate::app::tag_doc::TagEntry, actions: &mut Vec<Action>) {
    if controls::ghost(ui, "Open in Tags", &format!("inspector-open-in-tags-{:08x}", t.id.0)) {
        let key = format!("tag:{}:{}", tags::defs::fourcc_text(t.group), t.name);
        actions.push(Action::Go(crate::app::shell::Dest::Key(key)));
    }
    ui.set_item_tooltip("The tag's full page in the Tags editor; edits here need no page of their own");
}

/// What the side says about an edit to a tag it shows, in place: a write
/// into data the map shares with other tags asks **Edit both** here, as
/// the tag's page does (`ui/tags/receipt.rs`), and any other refusal is
/// said whole. Neither switches the page, the tab or the selection.
fn edit_notices(ui: &Ui, app: &App, shown: &[TagId], answer: &mut Option<bool>) {
    for &tag in shown {
        if let Some(ask) = app.shared_ask(tag) {
            let names = if ask.others.is_empty() { "another tag".to_owned() } else { ask.others.join(", ") };
            let _id = ui.push_id(tag.0 as usize);
            ui.text_wrapped(format!(
                "{} {} shares these bytes with {names}: an edit here changes {} too.",
                icon::COPY,
                tag_api::display_name(&app.tags, tag),
                if ask.others.len() > 1 { "them" } else { "it" }
            ));
            if controls::action(ui, "Edit both", "inspector-shared-both") {
                *answer = Some(true);
            }
            ui.set_item_tooltip("Edit the shared data for every tag that holds it, from here on; Save saves it");
            ui.same_line();
            if controls::ghost(ui, "Cancel", "inspector-shared-cancel") {
                *answer = Some(false);
            }
        }
        if let Some(why) = app.tag_refusal(tag) {
            states::failed(ui, "The edit was not made", why);
        }
    }
}

/// One row: Back and Forward, Undo and Redo of the tag's document, then
/// the trail of tags.
fn breadcrumbs(ui: &Ui, app: &App, location: &NavLocation, tag: TagId, actions: &mut Vec<Action>) {
    for (id, tip, forward, dir, action) in [
        ("tags-back", "Back", false, theme::Chevron::Left, NavAction::Back),
        ("tags-forward", "Forward", true, theme::Chevron::Right, NavAction::Forward),
    ] {
        let off = theme::off_if(ui, !app.can_navigate(forward), if forward { "Nothing to go forward to" } else { "Nothing to go back to" });
        if theme::chevron_button(ui, id, tip, dir) {
            actions.push(Action::Navigate(action));
        }
        off.end();
        ui.same_line_with_spacing(0.0, theme::TIGHT);
    }
    // The tag's document is the stack, as for every editor (docs/editor/
    // studio-flow.md, "Shared patterns"): its own writes and its editor's
    // steps, taken newest first.
    let can = app.doc_can(Doc::Tag(tag));
    for (glyph, id, tip, on, action) in [
        (icon::UNDO, "tags-undo", "Undo the last edit to this tag", can.0, Action::UndoDoc(Doc::Tag(tag))),
        (icon::REDO, "tags-redo", "Redo the edit to this tag", can.1, Action::RedoDoc(Doc::Tag(tag))),
    ] {
        let off = theme::off_if(ui, !on, if glyph == icon::UNDO { "Nothing to undo" } else { "Nothing to redo" });
        if controls::tool(ui, glyph, id, false, false) {
            actions.push(action);
        }
        off.end();
        if on {
            ui.set_item_tooltip(tip);
        }
        ui.same_line_with_spacing(0.0, theme::TIGHT);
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
    if t.elsewhere.is_none() {
        open_in_tags(ui, t, actions);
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
    if !node.via.is_empty() {
        ui.same_line();
    }
    open_in_tags(ui, t, actions);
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
pub(crate) fn axis_component(rotation: bool, axis: usize) -> (usize, f32) {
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

/// A float field with `decimals` shown, for the volume frame's rows.
fn drag_fmt(ui: &Ui, label: &str, width: f32, speed: f32, decimals: usize, value: &mut f32) -> bool {
    theme::number_f32(ui, label, value, width, speed, decimals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use scenario_edit::geometry::flag_type_name;
    use scenario_edit::layout;

    fn floor(ring: Vec<[f32; 3]>, class: scenario_edit::collision_view::SurfaceClass) -> scenario_edit::collision_view::CollisionSurface {
        scenario_edit::collision_view::CollisionSurface {
            bsp: 0,
            surface: 7,
            instance: None,
            plane: [0.0, 0.0, 1.0, 0.0],
            flags: 0,
            breakable: 0xff,
            material: 0,
            ring,
            class,
            covered: 1.0,
        }
    }

    #[test]
    fn a_sound_drawn_surface_says_nothing() {
        use scenario_edit::collision_view::SurfaceClass;
        let square = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
        assert!(surface_notices(&floor(square, SurfaceClass::Drawn)).is_empty());
    }

    #[test]
    fn each_surface_notice_says_what_why_and_where() {
        use scenario_edit::collision_view::SurfaceClass;
        let square = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
        // Collision with nothing over it: worth knowing, not a problem.
        let only = surface_notices(&floor(square.clone(), SurfaceClass::CollisionOnly));
        assert_eq!(only.len(), 1);
        assert!(!only[0].warn);
        assert!(only[0].why.contains("invisible walls"));
        assert_eq!(only[0].at, "BSP 0 collision surface 7, centred at 0.50, 0.50, 0.00");
        // A corner off the plane: a problem, by how far.
        let mut warped = square.clone();
        warped[2][2] = 0.3;
        let n = surface_notices(&floor(warped, SurfaceClass::Drawn));
        assert_eq!(n.len(), 1);
        assert!(n[0].warn);
        assert_eq!(n[0].what, "Corners up to 0.30 wu off its plane");
        // A line has no area; two corners are too few; NaN is not a number.
        let line = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]];
        assert_eq!(surface_notices(&floor(line, SurfaceClass::Drawn))[0].what, "It has no area");
        let two = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        assert_eq!(surface_notices(&floor(two, SurfaceClass::Drawn))[0].what, "Only 2 corners");
        let nan = vec![[f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]];
        let n = surface_notices(&floor(nan, SurfaceClass::CollisionOnly));
        assert_eq!(n.len(), 1, "a surface that is not numbers says only that");
        assert_eq!(n[0].at, "BSP 0 collision surface 7");
    }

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
