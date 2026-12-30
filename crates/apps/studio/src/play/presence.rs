//! Presentation leases on the paired game's control connection. A slow host gets
//! one outstanding call per feature. Its next replacement uses the latest selection.
mod camera;
pub(crate) mod gizmo;
pub(crate) mod placements;
pub(crate) use camera::{game_view, CameraMode, PlayerMove, SharedCamera};

use std::time::Duration;

use agent_proto::{RpcError, editor};
use editor::{Mark, MarkBox, MarkGeometry, MarkStyle};
use scenario_edit::geometry::{Bounds, Marker, glyph_bounds, glyph_of, scale, sub};
use serde_json::{Value, json};
use timeline::host_clock::Instant;

use super::{
    LinkState, Play,
    link::{Call, Purpose},
    select,
};
use crate::{App, app::Selection, theme};

const RENEW: Duration = Duration::from_secs(1);
const TAG_LIMIT: usize = 64;

#[derive(Debug, PartialEq)]
enum Target {
    Object(u32, MarkStyle),
    Box(MarkBox),
    /// The transform gizmo the Game panel's picture has under the pointer
    /// (`gizmo`): the game draws it.
    Gizmo(gizmo::GizmoMark),
    /// The placements' markers at this revision (`placements`): the game
    /// draws them. The geometry is in [`Presence::placed`], and goes only
    /// while the game does not hold the revision.
    Placements(u64),
}

impl Target {
    /// The entry as it travels without the placements' geometry.
    fn mark(&self) -> Mark {
        let (geometry, style) = match self {
            Self::Placements(rev) => return placements::mark(*rev, None),
            Self::Object(id, style) => (MarkGeometry::Object(format!("{id:08x}")), *style),
            Self::Box(frame) => (MarkGeometry::Box(frame.clone()), MarkStyle::Selected),
            Self::Gizmo(mark) => {
                // The free-move centre's colour: the handles take their axes'.
                let [r, g, b, _] = theme::TEXT;
                return Mark {
                    geometry: MarkGeometry::Gizmo(mark.wire()),
                    style: None,
                    color: [r, g, b],
                    label: None,
                    xray: None,
                };
            }
        };
        let [r, g, b, _] = match style {
            MarkStyle::Selected => theme::ACCENT,
            MarkStyle::Candidate => theme::WARN,
        };
        Mark {
            geometry,
            style: Some(style),
            color: [r, g, b],
            label: None,
            xray: None,
        }
    }

    fn is_gizmo(&self) -> bool {
        matches!(self, Self::Gizmo(_))
    }

    fn is_placements(&self) -> bool {
        matches!(self, Self::Placements(_))
    }
}

fn placement_box(app: &App, marker: &Marker) -> MarkBox {
    let bounds = app
        .session
        .scene()
        .and_then(|scene| scene.models.get(scene.model_of(marker)?))
        .map(|mesh| mesh.bounds)
        .filter(|b| !b.is_empty() && b.max.iter().zip(b.min).all(|(a, b)| *a > b))
        .unwrap_or_else(|| {
            let (lift, r) = glyph_bounds(glyph_of(marker.block));
            Bounds {
                min: [-r, -r, lift - r],
                max: [r, r, lift + r],
            }
        });
    MarkBox {
        origin: scenario_edit::scene::model_to_world(marker, bounds.min),
        forward: marker.axes[0],
        up: marker.axes[2],
        size: scale(sub(bounds.max, bounds.min), marker.scale),
    }
}

/// The selected trigger volume's box in world space, in the frame the
/// game's marks take (a corner, forward, up and full size along forward,
/// left and up).
fn volume_box(app: &App) -> Option<MarkBox> {
    let index = app.session.selected_volume()?;
    let volume = app.session.volumes()?.triggers.get(index)?;
    let frame = volume.frame;
    (volume.in_world() && frame.axes().is_some()).then_some(MarkBox {
        origin: frame.origin,
        forward: frame.forward,
        up: frame.up,
        size: frame.size,
    })
}

/// Keep handles numeric until a replacement actually goes over the socket.
fn targets(
    app: &App,
    selection: Option<Selection>,
    objects: &[agent_proto::live::Object],
    live: Option<u32>,
    candidate: Option<u32>,
    out: &mut Vec<Target>,
) {
    out.clear();
    if let Some(id) = live {
        out.push(Target::Object(id, MarkStyle::Selected));
    } else if let Some(frame) = volume_box(app) {
        out.push(Target::Box(frame));
    } else {
        match selection {
            Some(Selection::Placement(..)) => {
                for marker in app
                    .session
                    .markers()
                    .iter()
                    .filter(|m| app.session.is_selected((m.block, m.index)))
                    .take(editor::MAX_MARKS - usize::from(candidate.is_some()))
                {
                    let kind = scenario_edit::layout::block(marker.block).object_type;
                    let preview = app.pairing.previews.object(app, marker.block, marker.index);
                    let linked = app.pairing.placement_matches(&app.session, marker.block);
                    let object = objects.iter().find(|o| {
                        kind == Some(i16::from(o.kind))
                            && (preview == Some(o.id)
                                || (preview.is_none() && linked
                                    && o.placement.map(usize::from) == Some(marker.index)))
                    });
                    out.push(match object {
                        Some(o) => Target::Object(o.id, MarkStyle::Selected),
                        None => Target::Box(placement_box(app, marker)),
                    });
                }
            }
            Some(Selection::Tag(tag)) => {
                out.extend(
                    objects
                        .iter()
                        .filter(|o| o.tag == Some(tag.0))
                        .take(TAG_LIMIT)
                        .map(|o| Target::Object(o.id, MarkStyle::Selected)),
                );
            }
            None => {}
        }
    }
    if let Some(id) = candidate {
        out.push(Target::Object(id, MarkStyle::Candidate));
    }
}

#[derive(Clone, Copy, PartialEq)]
struct MarkInputs {
    selection: crate::app::SelectionRevision,
    placement_geometry: Option<u64>,
    previews: u64,
    sample: Option<(u64, u64)>,
    segment: Option<u64>,
    epoch: Option<u64>,
    matching: bool,
    live: Option<u32>,
    candidate: Option<u32>,
    /// The Game panel's Selection overlay (`play::overlays`).
    shown: bool,
    /// The gizmo the panel drew last frame, while the game takes it.
    gizmo: Option<gizmo::GizmoMark>,
    /// The revision of the placements' markers the panel made, while the
    /// game takes them.
    placements: Option<u64>,
}

#[derive(Default)]
pub(super) struct Presence {
    link_sent: Option<Instant>,
    link_pending: bool,
    no_indicator: bool,
    link_why: Option<String>,
    /// The reason in `link_why` is the link's own timeout.
    link_timeout: bool,
    marks_sent: Option<Instant>,
    marks_pending: bool,
    marks_why: Option<String>,
    marks_timeout: bool,
    marks_waiting: Option<String>,
    marks_refused: Vec<String>,
    // A replacement may have reached the game even if its reply was lost.
    // Keep renewing an empty set until the host acknowledges its clear.
    clear_required: bool,
    sent_epoch: Option<u64>,
    sent: Vec<Target>,
    desired: Vec<Target>,
    inputs: Option<MarkInputs>,
    last_check: Option<Instant>,
    selection: Option<Selection>,
    /// The game refused a set with a gizmo in it (an older game, or a host
    /// that cannot draw one): the panel draws its own, and none is sent again.
    gizmo_off: bool,
    /// The game refused a set with the placements' markers in it (an older
    /// game): the panel draws its own, and none are sent again.
    placements_off: bool,
    /// The revision the game last answered it holds: the set then names the
    /// revision alone.
    placements_held: Option<u64>,
    /// The geometry the placements entry stands for.
    placed: Option<std::sync::Arc<placements::Placed>>,
    /// The last revision whose geometry was measured against the game's
    /// request line limit, and its line's bytes when over it: then the
    /// panel draws the markers and the set goes without them
    /// ([`Presence::fit_placements`]).
    placements_over: Option<(u64, Option<usize>)>,
}

impl Presence {
    /// The set's entries as they go over the wire: the placements' geometry
    /// with the revision until the game answers it holds it.
    fn wire_marks(&self) -> Vec<Mark> {
        self.desired
            .iter()
            .map(|target| match (target, &self.placed) {
                (Target::Placements(rev), Some(placed)) if placed.rev == *rev && self.placements_held != Some(*rev) => {
                    placements::mark(*rev, Some(placed))
                }
                _ => target.mark(),
            })
            .collect()
    }

    /// Leaves the placements' entry out of the set when the set with its
    /// geometry is a request line over the game's limit
    /// (`agent_proto::MAX_REQUEST_LINE`): the game reads 1 MiB, closes the
    /// connection, and the link drops with `Broken pipe` while the set is
    /// still being written, then again on every reconnect, as the new link
    /// sends the geometry again. The panel draws the markers instead. Each
    /// revision is measured once; one that fits goes to the game again.
    fn fit_placements(&mut self) {
        let Some(rev) = self.desired.iter().find_map(|t| match t {
            Target::Placements(rev) => Some(*rev),
            _ => None,
        }) else {
            return;
        };
        // A held revision goes alone, with no geometry.
        if self.placements_held == Some(rev) || self.placed.as_ref().is_none_or(|p| p.rev != rev) {
            return;
        }
        let over = match self.placements_over {
            Some((measured, over)) if measured == rev => over,
            _ => {
                let params = json!({"marks": self.wire_marks(), "ttl_ms": editor::LINK_TTL_MS});
                let bytes = agent_proto::request_line_len(editor::method::MARKS, &params);
                let over = (bytes > agent_proto::MAX_REQUEST_LINE).then_some(bytes);
                self.placements_over = Some((rev, over));
                over
            }
        };
        if over.is_some() {
            self.desired.retain(|t| !t.is_placements());
        }
    }

    /// Why the panel draws the placements' markers when the game could:
    /// their geometry is too large for one request.
    fn placements_too_large(&self) -> Option<String> {
        let (rev, Some(bytes)) = self.placements_over? else { return None };
        self.placed.as_ref().filter(|p| p.rev == rev)?;
        Some(format!(
            "{}: the placements' markers are {:.1} MiB, over the game's {} MiB request limit: Studio draws them over the picture",
            editor::method::MARKS,
            bytes as f64 / f64::from(1u32 << 20),
            agent_proto::MAX_REQUEST_LINE >> 20,
        ))
    }

    pub(super) fn reasons(&self) -> impl Iterator<Item = &str> {
        self.link_why
            .iter()
            .chain(&self.marks_why)
            .chain(&self.marks_waiting)
            .chain(&self.marks_refused)
            .map(String::as_str)
    }

    /// This presence's lines for the pill menu (`play::notes`).
    pub(super) fn notes(&self, out: &mut super::notes::Notes) {
        use super::notes::{Note, NoteKind, TIMEOUT_LINE, plain};
        if self.link_timeout || self.marks_timeout {
            out.push(Note { kind: NoteKind::Timeout, line: TIMEOUT_LINE.into(), tip: None });
        }
        if let Some(why) = self.marks_waiting.as_deref() {
            let (line, tip) = plain(why);
            out.push(Note { kind: NoteKind::Waiting, line, tip });
        }
        let refusals = self
            .link_why.iter().filter(|_| !self.link_timeout)
            .chain(self.marks_why.iter().filter(|_| !self.marks_timeout))
            .chain(&self.marks_refused);
        for why in refusals {
            let (line, tip) = plain(why);
            out.push(Note { kind: NoteKind::Refused, line, tip });
        }
        if let Some(why) = self.placements_too_large() {
            let (line, tip) = plain(&why);
            out.push(Note { kind: NoteKind::Refused, line, tip });
        }
    }

    /// Retry after a timeout: forget it and send the lease again at once.
    pub(super) fn retry(&mut self) {
        if self.link_timeout {
            self.link_why = None;
            self.link_timeout = false;
            self.link_sent = None;
        }
        if self.marks_timeout {
            self.marks_why = None;
            self.marks_timeout = false;
            self.marks_sent = None;
            self.sent.clear();
            self.inputs = None;
        }
    }

    pub(super) fn transport_lost(&mut self) {
        *self = Self {
            clear_required: self.clear_required,
            ..Default::default()
        };
    }
}

fn due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|t| now.saturating_duration_since(t) >= RENEW)
}

/// Windowed hosts can accept a lease before they present a frame with a camera.
fn waiting_for_frame(reason: &str) -> bool {
    reason == "no camera for the presented frame"
        || reason.split_ascii_whitespace().next()
            .is_some_and(|word| word.eq_ignore_ascii_case("waiting"))
}

impl Play {
    pub(super) fn update_presence(&mut self, app: &App, now: Instant) {
        self.closing_links.retain(super::link::ClosingLink::pending);
        // Whether the game draws the gizmo: the panel leaves its handles to it.
        if !self.is_paired() {
            app.pairing.gizmo.set_drawn_by_game(false);
            app.pairing.placements.set_drawn_by_game(false);
        }
        // Inside a map load the game refuses both (`code::LOADING`): they
        // are sent once it has loaded.
        if !self.is_paired()
            || self.game_load().is_some()
            || self.closing_links.iter().any(|old| Some(&old.endpoint) == self.endpoint())
        {
            return;
        }
        if self.has_method(editor::method::LINK)
            && !self.presence.link_pending
            && !self.presence.no_indicator
            && due(self.presence.link_sent, now)
        {
            let mode = match app.pairing.link.as_ref().map(|l| &l.state) {
                Some(LinkState::Editing { .. }) => editor::Mode::Edit,
                Some(LinkState::Blocked { .. } | LinkState::OtherMap { .. }) => {
                    editor::Mode::Blocked
                }
                _ => editor::Mode::View,
            };
            let text = app.pairing.link.as_ref().and_then(|link| link.issue_summary())
                .or_else(|| app.pairing.selection.enabled.then(|| "Aim select".into()));
            // A level's picture has none of it (`app::map_picture`).
            let params = if app.map_picture.framing() {
                json!(editor::LinkParams { clear: Some(true), ..Default::default() })
            } else {
                json!(editor::LinkParams {
                    editor: Some("h2studio".into()),
                    mode: Some(mode),
                    text,
                    ttl_ms: Some(editor::LINK_TTL_MS),
                    clear: None,
                })
            };
            self.call(editor::method::LINK, params, Purpose::Indicator);
            self.presence.link_sent = Some(now);
            self.presence.link_pending = true;
        }
        if !self.has_method(editor::method::MARKS) || self.presence.marks_pending {
            return;
        }

        let sample = app.pairing.shown.as_ref();
        let other_map = app
            .pairing
            .link
            .as_ref()
            .is_some_and(|link| matches!(link.state, LinkState::OtherMap { .. }));
        let matching = !other_map
            && sample.is_some_and(|s| self.edits.epoch.is_none_or(|epoch| epoch == s.epoch))
            && select::matching(app);
        let selection = app.selection_revision();
        if self
            .presence
            .inputs
            .is_none_or(|old| old.selection != selection)
        {
            self.presence.selection = app.selection();
        }
        let placed = app
            .pairing
            .placements
            .current(now)
            .filter(|_| !self.presence.placements_off);
        let inputs = MarkInputs {
            placements: placed.as_ref().map(|p| p.rev),
            selection,
            previews: app.pairing.previews.revision(),
            placement_geometry: matches!(self.presence.selection, Some(Selection::Placement(..)))
                .then(|| app.session.markers_rev()),
            sample: sample.map(|s| (s.epoch, s.tick)),
            segment: app.pairing.display.segment(),
            epoch: self.edits.epoch,
            matching,
            live: select::selected_object(app),
            candidate: app.pairing.selection.candidate.map(|h| h.object),
            shown: app.pairing.overlays.selection() && !app.map_picture.framing(),
            gizmo: app.pairing.gizmo.current(now).filter(|_| !self.presence.gizmo_off),
        };
        let renew = self.presence.clear_required && due(self.presence.marks_sent, now);
        if self.presence.inputs == Some(inputs)
            && !renew
            && !due(self.presence.last_check, now)
        {
            return;
        }
        self.presence.inputs = Some(inputs);
        self.presence.last_check = Some(now);
        // A host can offer marks without the binary stream. A matched edit.map
        // then locates authored boxes, even in a read-only session.
        let static_only = sample.is_none()
            && (self.presence.selection.is_some() || app.session.selected_volume().is_some())
            && self.map_refusal(app).is_none();
        if (matching || static_only) && inputs.shown {
            targets(
                app,
                self.presence.selection,
                sample.map_or(&[], |s| s.objects.as_slice()),
                inputs.live,
                inputs.candidate,
                &mut self.presence.desired,
            );
            // The placements' markers, then the gizmo last: a long
            // selection leaves them room.
            if let Some(placed) = placed.as_ref() {
                // In the World picture Studio traces one item's mesh itself.
                // Keep the box for an external game with no picture here.
                if let &[(kind, index)] = app.session.selection().as_slice()
                    && matches!(kind, scenario_edit::BlockKind::NetgameEquipment | scenario_edit::BlockKind::Weapons
                        | scenario_edit::BlockKind::Vehicles | scenario_edit::BlockKind::Equipment)
                    && app.layers.placement(kind) && app.layers.visible(scenario_edit::layers::LayerId::Objects)
                    && app.session.markers().iter().find(|m| (m.block, m.index) == (kind, index))
                        .is_some_and(|marker| app.session.placement_bounds(marker).is_some())
                {
                    self.presence.desired.retain(|t| !matches!(t, Target::Box(_)));
                }
                self.presence.desired.truncate(editor::MAX_MARKS - 2);
                self.presence.desired.push(Target::Placements(placed.rev));
                self.presence.placed = Some(placed.clone());
            }
            if let Some(mark) = inputs.gizmo {
                self.presence.desired.truncate(editor::MAX_MARKS - 1);
                self.presence.desired.push(Target::Gizmo(mark));
            }
        } else {
            self.presence.desired.clear();
        }
        self.presence.fit_placements();
        // Markers the game is not sent (the Selection overlay is off, or
        // the game is not on this level) are ones the panel draws.
        if inputs.placements.is_some() && !self.presence.desired.iter().any(Target::is_placements) {
            app.pairing.placements.set_drawn_by_game(false);
        }
        // A gizmo the game is not sent (the Selection overlay is off, or
        // the game is not on this level) is one the panel draws.
        if inputs.gizmo.is_some() && !self.presence.desired.iter().any(Target::is_gizmo) {
            app.pairing.gizmo.set_drawn_by_game(false);
        }
        let epoch = inputs.sample.map(|(epoch, _)| epoch).or(inputs.epoch);
        let changed = self.presence.sent != self.presence.desired
            || (!self.presence.desired.is_empty() && self.presence.sent_epoch != epoch);
        if !changed && !renew {
            return;
        }
        let params = json!({
            "marks": self.presence.wire_marks(),
            "ttl_ms": editor::LINK_TTL_MS,
        });
        self.call(editor::method::MARKS, params, Purpose::Marks);
        std::mem::swap(&mut self.presence.sent, &mut self.presence.desired);
        self.presence.sent_epoch = epoch;
        self.presence.marks_sent = Some(now);
        self.presence.marks_pending = true;
        self.presence.clear_required |= !self.presence.sent.is_empty();
    }

    pub(super) fn presence_answer(
        &mut self,
        app: &mut App,
        purpose: Purpose,
        result: Result<Value, RpcError>,
    ) {
        if matches!(&result, Err(e) if e.code == agent_proto::code::LOADING) {
            // Refused by a game inside a map load: sent again after it.
            match purpose {
                Purpose::Indicator => {
                    self.presence.link_pending = false;
                    self.presence.link_sent = None;
                }
                Purpose::Marks => {
                    self.presence.marks_pending = false;
                    self.presence.marks_sent = None;
                    self.presence.sent.clear();
                }
                _ => {}
            }
            return;
        }
        match purpose {
            Purpose::Indicator => {
                let timeout = matches!(&result, Err(e) if super::link::timed_out(e));
                self.presence.link_pending = false;
                self.presence.no_indicator = matches!(&result, Ok(v) if v["shown"] == false);
                let why = match result {
                    Ok(v) if v["shown"] == true => None,
                    Ok(v) if v["shown"] == false => Some(
                        v["why"].as_str().unwrap_or("the host has no editor indicator").to_owned(),
                    ),
                    Ok(_) => Some("missing shown in the indicator reply".into()),
                    Err(e) => Some(e.to_string()),
                };
                let why = why.map(|reason| format!("{}: {reason}", editor::method::LINK));
                // A transient error keeps the lease on its normal renewal schedule.
                // Several failed renewals belong to one failure streak. A timeout
                // is the pill menu's one line, not a message of its own.
                if (self.presence.link_why.is_none() || self.presence.no_indicator)
                    && let Some(reason) = &why
                {
                    if timeout {
                        app.log_debug(reason.clone());
                    } else {
                        app.error(reason.clone());
                    }
                }
                self.presence.link_timeout = timeout && why.is_some();
                self.presence.link_why = why;
            }
            Purpose::Marks => {
                let timeout = matches!(&result, Err(e) if super::link::timed_out(e));
                self.presence.marks_pending = false;
                let reply = result.map_err(|e| e.to_string()).and_then(|v| {
                    serde_json::from_value::<editor::MarksResult>(v)
                        .map_err(|e| format!("unreadable marks reply: {e}"))
                });
                // The placements' markers: the game answers whether it holds
                // the revision, and the panel leaves the drawing to it once
                // it has them (`placements`). A game that does not know the
                // entry refuses the set: the panel draws its own and sends
                // none again. The entry's own refusal (a revision the game
                // does not hold) is not a problem to report: the set goes
                // again with the geometry.
                let placed_at = self.presence.sent.iter().position(Target::is_placements);
                let mut again = false;
                if let Some(at) = placed_at {
                    let rev = match self.presence.sent[at] {
                        Target::Placements(rev) => rev,
                        _ => unreachable!("position found a placements entry"),
                    };
                    match &reply {
                        Ok(r) if r.refused.iter().any(|m| m.index == at) => {
                            self.presence.placements_held = None;
                            app.pairing.placements.set_drawn_by_game(false);
                            again = true;
                        }
                        Ok(r) => {
                            self.presence.placements_held = Some(rev);
                            let drawn = r.drawn || r.why.as_deref().is_some_and(waiting_for_frame);
                            app.pairing.placements.set_drawn_by_game(drawn);
                        }
                        Err(_) if timeout => {}
                        Err(_) => {
                            app.pairing.placements.set_drawn_by_game(false);
                            self.presence.placements_held = None;
                            self.presence.placements_off = true;
                            again = true;
                        }
                    }
                }
                // The panel leaves the gizmo's handles to the game once the
                // game has drawn them, and takes them back when it cannot.
                // A refusal the placements' entry may have caused is theirs.
                if self.presence.sent.iter().any(Target::is_gizmo) {
                    match &reply {
                        // A windowed host that has not drawn this set yet is
                        // about to: a new set always waits for its frame.
                        Ok(r) if r.drawn || r.why.as_deref().is_some_and(waiting_for_frame) => {
                            app.pairing.gizmo.set_drawn_by_game(true);
                        }
                        Ok(_) => app.pairing.gizmo.set_drawn_by_game(false),
                        Err(_) if timeout => {}
                        Err(_) => {
                            app.pairing.gizmo.set_drawn_by_game(false);
                            // With the placements' markers in the set, they
                            // are the first suspect: the set goes again
                            // without them, and the gizmo is judged by it.
                            self.presence.gizmo_off |= placed_at.is_none();
                            // The next set goes again, without it.
                            self.presence.sent.clear();
                        }
                    }
                }
                let why = match reply {
                    Ok(reply) => {
                        let clear = self.presence.sent.is_empty();
                        let cleared = clear && reply.held == 0
                            && reply.refused.is_empty() && !reply.drawn;
                        if cleared {
                            self.presence.clear_required = false;
                        }
                        let refused: Vec<_> = reply.refused.iter().filter(|mark| Some(mark.index) != placed_at).map(|mark| {
                            format!("{}: mark {}: {}", editor::method::MARKS, mark.index, mark.why)
                        }).collect();
                        for reason in &refused {
                            if !self.presence.marks_refused.contains(reason) {
                                self.feedback.problem(app, reason.clone());
                            }
                        }
                        self.presence.marks_refused = refused;

                        self.presence.marks_waiting = None;
                        match reply.why {
                            _ if clear && !cleared => Some("the host did not acknowledge the marks clear".into()),
                            _ if clear || reply.drawn => None,
                            Some(why) if waiting_for_frame(&why) => {
                                self.presence.marks_waiting = Some(format!("{}: {why}", editor::method::MARKS));
                                None
                            }
                            problem => problem,
                        }
                    }
                    Err(reason) => Some(reason),
                };
                let why = why.map(|reason| format!("{}: {reason}", editor::method::MARKS));
                if self.presence.marks_why != why {
                    if let Some(reason) = &why {
                        if timeout {
                            app.log_debug(reason.clone());
                        } else {
                            self.feedback.problem(app, reason.clone());
                        }
                    }
                    self.presence.marks_why = why;
                }
                self.presence.marks_timeout = timeout && self.presence.marks_why.is_some();
                if again {
                    // The set goes again at once: with the geometry, or
                    // without the placements' markers.
                    self.presence.sent.clear();
                }
            }
            _ => {}
        }
    }

    /// The worker issues only these final calls on the original socket before
    /// closing it. Queued edits must never escape an unpair or socket switch.
    pub(super) fn close_presence(&mut self) {
        let hud = self.sandbox_hold.close();
        let lights = self.lights_back();
        let Some(link) = self.link.take() else { return };
        let mut calls = Vec::new();
        if self.has_method(editor::method::MARKS) && self.presence.clear_required {
            calls.push(Call {
                method: editor::method::MARKS.into(),
                params: json!({"marks":[]}),
                purpose: Purpose::Marks,
            });
        }
        if self.has_method(editor::method::LINK)
            && self.presence.link_sent.is_some()
            && !self.presence.no_indicator
        {
            calls.push(Call {
                method: editor::method::LINK.into(),
                params: json!({"clear":true}),
                purpose: Purpose::Indicator,
            });
        }
        calls.extend(hud);
        calls.extend(lights);
        self.closing_links.push(link.close_with(calls));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_proto::live::Object;
    use scenario_edit::{BlockKind, Reference, geometry::rotation};

    #[test]
    fn tag_selection_limits_matching_objects_and_keeps_the_candidate_style() {
        let objects: Vec<_> = (1..80)
            .map(|id| Object {
                id,
                tag: Some(if id == 1 { 9 } else { 42 }),
                ..Default::default()
            })
            .collect();
        let mut marks = Vec::new();
        targets(
            &App::new(),
            Some(Selection::Tag(map::TagId(42))),
            &objects,
            None,
            Some(79),
            &mut marks,
        );
        assert_eq!(marks.len(), TAG_LIMIT + 1);
        assert_eq!(marks[0], Target::Object(2, MarkStyle::Selected));
        assert_eq!(
            marks[TAG_LIMIT - 1],
            Target::Object(65, MarkStyle::Selected)
        );
        assert_eq!(
            marks.last(),
            Some(&Target::Object(79, MarkStyle::Candidate))
        );
        assert_ne!(marks[0].mark().color, marks[TAG_LIMIT].mark().color);
    }

    #[test]
    fn a_drag_updates_the_mark_box_and_unrelated_edits_keep_a_loose_handle_selected() {
        use crate::app::{Action, NavAction};
        use crate::play::{Conn, testing::Temp};
        use scenario_edit::fixture;

        let temp = Temp::new("presence-drag-selection");
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        app.dispatch(Action::OpenSource(temp.map("example")));
        let tag = fixture::id(2);
        app.pairing.stream_map = json!({
            "epoch": 1, "name": "example", "checksum": app.session.source_checksum()
        });
        app.pairing.shown = Some(live_mirror::Sample {
            epoch: 1,
            tick: 1,
            stale: false,
            cameras: Vec::new(),
            players: Vec::new(),
            objects: [51, 59]
                .map(|id| Object {
                    id,
                    tag: Some(tag.0),
                    ..Default::default()
                })
                .to_vec(),
        });
        let now = Instant::now();
        let mut play = Play::new();
        play.conn = Conn::Connected;
        play.methods = Some([editor::method::MARKS.to_owned()].into_iter().collect());
        let acknowledge = |play: &mut Play, app: &mut App| {
            play.presence_answer(
                app,
                Purpose::Marks,
                Ok(json!({"held":1,"drawn":true,"refused":[]})),
            );
        };
        app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
        select::update(&mut app, std::time::Instant::now());
        play.update_presence(&app, now);
        let [Target::Box(before)] = play.presence.sent.as_slice() else {
            panic!("expected the authored placement's box");
        };
        let origin = before.origin;
        acknowledge(&mut play, &mut app);

        // Run the gizmo's real drag path with a fixed stream tick and lease clock.
        let selection = app.selection_revision();
        let markers = app.session.markers_rev();
        app.dispatch(Action::GestureSet {
            position: [9., 8., 7.],
            ypr: [0.; 3],
        });
        assert!(app.session.in_gesture());
        assert!(app.session.markers_rev() > markers);
        assert_eq!(app.selection_revision(), selection);
        play.update_presence(&app, now);
        let [Target::Box(after)] = play.presence.sent.as_slice() else {
            panic!("expected the moved box");
        };
        assert_ne!(after.origin, origin);
        acknowledge(&mut play, &mut app);

        // Aim can pick a loose weapon during a drag. Its definition is the
        // inspector subject, while only its own salted handle is marked.
        let picked = select::apply(
            &app,
            select::Hit {
                object: 59,
                placement: None,
                tag: Some(tag.0),
                point: [0.; 3],
                distance: 1.,
            },
            false,
        );
        app.stage_dispatch(picked);
        play.update_presence(&app, now);
        assert_eq!(app.selection(), Some(Selection::Tag(tag)));
        assert_eq!(
            play.presence.sent,
            [Target::Object(59, MarkStyle::Selected)]
        );
        acknowledge(&mut play, &mut app);
        let selection = app.selection_revision();
        let markers = app.session.markers_rev();
        app.dispatch(Action::MovePlacement {
            block: BlockKind::Weapons,
            index: 0,
            position: [4., 3., 2.],
            ypr: None,
        });
        app.dispatch(Action::EndGesture);
        select::update(&mut app, std::time::Instant::now());
        assert!(app.session.markers_rev() > markers);
        assert_eq!(selection, app.selection_revision());
        assert_eq!(select::selected_object(&app), Some(59));
        play.update_presence(&app, now);
        assert_eq!(
            play.presence.sent,
            [Target::Object(59, MarkStyle::Selected)]
        );
        assert!(
            !play.presence.marks_pending,
            "an unrelated drag edit must not replace the loose object mark"
        );

        app.dispatch(Action::Navigate(NavAction::SelectTag(tag)));
        play.update_presence(&app, now);
        assert_eq!(
            play.presence.sent,
            [
                Target::Object(51, MarkStyle::Selected),
                Target::Object(59, MarkStyle::Selected),
            ]
        );
    }

    #[test]
    fn the_panels_gizmo_goes_to_the_game_last_and_comes_back_when_the_game_refuses_it() {
        use crate::app::Action;
        use crate::play::{Conn, testing::Temp};
        use editor::{GizmoHandle, GizmoTool};
        use gizmo::GizmoMark;

        let temp = Temp::new("presence-gizmo");
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        app.dispatch(Action::OpenSource(temp.map("example")));
        app.pairing.stream_map = json!({
            "epoch": 1, "name": "example", "checksum": app.session.source_checksum()
        });
        app.pairing.shown = Some(live_mirror::Sample {
            epoch: 1,
            tick: 1,
            stale: false,
            cameras: Vec::new(),
            players: Vec::new(),
            objects: Vec::new(),
        });
        let now = Instant::now();
        let mut play = Play::new();
        play.conn = Conn::Connected;
        play.methods = Some([editor::method::MARKS.to_owned()].into_iter().collect());
        app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
        select::update(&mut app, std::time::Instant::now());
        let mark = GizmoMark {
            origin: [1., 2., 3.],
            axes: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            tool: GizmoTool::Translate,
            size: 2.0,
            hot: Some(GizmoHandle::X),
            active: None,
            only: None,
        };
        app.pairing.gizmo.show(mark, now);
        play.update_presence(&app, now);
        assert_eq!(play.presence.sent.last(), Some(&Target::Gizmo(mark)), "after the selection's own marks");
        let wire = serde_json::to_value(Target::Gizmo(mark).mark()).unwrap();
        assert_eq!(wire["gizmo"]["tool"], "translate");
        assert_eq!(wire["gizmo"]["hot"], "x");
        assert_eq!(wire["gizmo"]["size"], 2.0);

        // A windowed game that has not drawn the set yet will: the panel
        // stops drawing the handles.
        assert!(!app.pairing.gizmo.drawn_by_game());
        let waiting = json!({
            "held": 2, "drawn": false, "why": "waiting for a guest frame with this mark set",
            "refused": []
        });
        play.presence_answer(&mut app, Purpose::Marks, Ok(waiting));
        assert!(app.pairing.gizmo.drawn_by_game());

        // A new hot handle is a new set, sent when the last one is answered.
        let held = GizmoMark { hot: None, active: Some(GizmoHandle::Y), ..mark };
        app.pairing.gizmo.show(held, now);
        play.update_presence(&app, now);
        assert_eq!(play.presence.sent.last(), Some(&Target::Gizmo(held)));

        // A game that cannot draw one (here, an older one) refuses the set:
        // the panel draws its own again and sends no gizmo after it.
        let refusal = RpcError::new(agent_proto::code::INVALID_PARAMS, "unknown field `gizmo`");
        play.presence_answer(&mut app, Purpose::Marks, Err(refusal));
        assert!(!app.pairing.gizmo.drawn_by_game());
        assert!(play.presence.gizmo_off);
        play.update_presence(&app, now);
        assert!(!play.presence.sent.is_empty());
        assert!(!play.presence.sent.iter().any(Target::is_gizmo));
    }

    /// A paired game on the open map with a placement selected, and what the
    /// panel made of the placements' markers at revision `rev`.
    fn placements_rig(name: &str) -> (crate::play::testing::Temp, App, Play, Instant) {
        use crate::app::Action;
        use crate::play::{Conn, testing::Temp};

        let temp = Temp::new(name);
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        app.dispatch(Action::OpenSource(temp.map("example")));
        app.pairing.stream_map = json!({
            "epoch": 1, "name": "example", "checksum": app.session.source_checksum()
        });
        app.pairing.shown = Some(live_mirror::Sample {
            epoch: 1,
            tick: 1,
            stale: false,
            cameras: Vec::new(),
            players: Vec::new(),
            objects: Vec::new(),
        });
        let now = Instant::now();
        let mut play = Play::new();
        play.conn = Conn::Connected;
        play.methods = Some([editor::method::MARKS.to_owned()].into_iter().collect());
        app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
        select::update(&mut app, std::time::Instant::now());
        (temp, app, play, now)
    }

    fn made(rev: u64) -> std::sync::Arc<placements::Placed> {
        std::sync::Arc::new(placements::Placed { rev, geometry: editor::PlacementGeometry::default() })
    }

    /// The placements entry of the set last sent, as it went over the wire
    /// (`sent` swapped into `desired` for the look: it is what `wire_marks`
    /// reads at the call).
    fn sent_placements(play: &mut Play) -> serde_json::Value {
        std::mem::swap(&mut play.presence.sent, &mut play.presence.desired);
        let wire = serde_json::to_value(play.presence.wire_marks()).unwrap();
        std::mem::swap(&mut play.presence.sent, &mut play.presence.desired);
        wire.as_array()
            .unwrap()
            .iter()
            .find_map(|m| m.get("placements").cloned())
            .expect("the set carries the placements entry")
    }

    #[test]
    fn the_placements_go_with_their_geometry_once_and_by_revision_after() {
        let (_temp, mut app, mut play, now) = placements_rig("presence-placements");
        app.pairing.placements.show(&made(1), now);
        play.update_presence(&app, now);
        assert_eq!(play.presence.sent.iter().filter(|t| t.is_placements()).count(), 1);
        assert_eq!(play.presence.sent.last(), Some(&Target::Placements(1)), "after the selection's own marks");
        // The first set carries the geometry; the game answers it holds it.
        assert!(sent_placements(&mut play).get("geometry").is_some());
        let waiting = json!({"held": 2, "drawn": false, "why": "waiting for a guest frame with this mark set", "refused": []});
        play.presence_answer(&mut app, Purpose::Marks, Ok(waiting));
        assert_eq!(play.presence.placements_held, Some(1));
        assert!(app.pairing.placements.drawn_by_game(), "the panel leaves them to the game");

        // The same revision again (a renewal, or a camera move) is the revision alone.
        let later = now + Duration::from_secs(2);
        app.pairing.placements.show(&made(1), later);
        play.update_presence(&app, later);
        assert!(sent_placements(&mut play).get("geometry").is_none());
        assert_eq!(sent_placements(&mut play)["rev"], 1);

        // Changed marks are a new revision, and its geometry goes.
        play.presence_answer(&mut app, Purpose::Marks, Ok(json!({"held": 2, "drawn": true, "refused": []})));
        app.pairing.placements.show(&made(2), later);
        play.update_presence(&app, later);
        assert_eq!(play.presence.sent.last(), Some(&Target::Placements(2)));
        assert!(sent_placements(&mut play).get("geometry").is_some());
    }

    /// Placements' geometry whose set is a request line over the game's
    /// 1 MiB limit is not sent: the game would close the link while the set
    /// is written (`Broken pipe`) and again on every reconnect. The panel
    /// draws the markers, the pill menu says why, and a revision that fits
    /// goes to the game again.
    #[test]
    fn placements_over_the_games_line_limit_stay_the_panels_and_the_link_is_kept() {
        let (_temp, mut app, mut play, now) = placements_rig("presence-placements-too-large");
        // Thousands of marker triangles: well over 1 MiB of JSON.
        let vertex = [1234.5677, -2345.6787, 12.345678, 1234.5677, -2345.6787, 12.345678, 0.47058824, 0.7058824, 0.9411765, 0.35];
        let huge = std::sync::Arc::new(placements::Placed {
            rev: 1,
            geometry: editor::PlacementGeometry { fills: vec![vertex; 30_000], ..Default::default() },
        });
        app.pairing.placements.set_drawn_by_game(true);
        app.pairing.placements.show(&huge, now);
        play.update_presence(&app, now);
        assert!(!play.presence.sent.is_empty(), "the selection's own marks still go");
        assert!(!play.presence.sent.iter().any(Target::is_placements), "no line over the limit is sent");
        let line = agent_proto::request_line_len(
            editor::method::MARKS,
            &json!({"marks": play.presence.sent.iter().map(Target::mark).collect::<Vec<_>>(), "ttl_ms": editor::LINK_TTL_MS}),
        );
        assert!(line <= agent_proto::MAX_REQUEST_LINE);
        assert!(!app.pairing.placements.drawn_by_game(), "the panel draws them");
        assert!(play.presence.placements_too_large().is_some_and(|why| why.contains("request limit")));

        // The same revision is not measured or sent again.
        play.presence_answer(&mut app, Purpose::Marks, Ok(json!({"held": 1, "drawn": true, "refused": []})));
        let later = now + Duration::from_secs(2);
        app.pairing.placements.show(&huge, later);
        play.update_presence(&app, later);
        assert!(!play.presence.sent.iter().any(Target::is_placements));

        // A smaller revision (another selection) fits, and the game draws it.
        play.presence_answer(&mut app, Purpose::Marks, Ok(json!({"held": 1, "drawn": true, "refused": []})));
        app.pairing.placements.show(&made(2), later);
        play.update_presence(&app, later);
        assert_eq!(play.presence.sent.last(), Some(&Target::Placements(2)));
        assert!(sent_placements(&mut play).get("geometry").is_some());
        assert!(play.presence.placements_too_large().is_none());
    }

    #[test]
    fn a_game_that_does_not_hold_the_revision_is_sent_it_again_and_an_old_game_gets_the_overlay() {
        let (_temp, mut app, mut play, now) = placements_rig("presence-placements-refused");
        app.pairing.placements.show(&made(1), now);
        play.update_presence(&app, now);
        let at = play.presence.sent.iter().position(Target::is_placements).unwrap();
        // The game restarted and holds nothing: it refuses the entry by index.
        play.presence.placements_held = Some(1);
        let refusal = json!({
            "held": 1, "drawn": true,
            "refused": [{"index": at, "why": "placements revision 1 is not held: send its geometry"}]
        });
        play.presence_answer(&mut app, Purpose::Marks, Ok(refusal));
        assert_eq!(play.presence.placements_held, None);
        assert!(!app.pairing.placements.drawn_by_game());
        assert!(play.presence.marks_refused.is_empty(), "not a problem to report");
        let later = now + Duration::from_secs(2);
        app.pairing.placements.show(&made(1), later);
        play.update_presence(&app, later);
        assert!(sent_placements(&mut play).get("geometry").is_some(), "the set goes again with the geometry");

        // An older game does not know the entry: the set is refused, the panel
        // draws its own, and no placements are sent again.
        let unknown = RpcError::new(agent_proto::code::INVALID_PARAMS, "unknown field `placements`");
        play.presence_answer(&mut app, Purpose::Marks, Err(unknown));
        assert!(play.presence.placements_off);
        assert!(!play.presence.gizmo_off, "the placements are the first suspect, not the gizmo");
        assert!(!app.pairing.placements.drawn_by_game());
        let last = later + Duration::from_secs(2);
        app.pairing.placements.show(&made(1), last);
        play.update_presence(&app, last);
        assert!(!play.presence.sent.is_empty());
        assert!(!play.presence.sent.iter().any(Target::is_placements));
    }

    #[test]
    fn a_placement_uses_its_linked_handle_or_an_oriented_box() {
        let mut app = App::new();
        let entry = (BlockKind::Vehicles, 3);
        let marker = Marker {
            block: entry.0,
            index: entry.1,
            position: [1., 4., 7.],
            axes: rotation([std::f32::consts::FRAC_PI_2, 0., 0.]),
            scale: 2.,
            object: None,
        };
        app.session.open_reference(Reference {
            name: "invented".into(),
            markers: vec![marker],
            world: Vec::new(),
            scene: None,
        });
        app.session.select(Some(entry));
        let mut marks = Vec::new();
        let subject = Some(Selection::Placement(entry.0, entry.1));
        let mut object = Object {
            id: 93,
            kind: 1,
            placement: Some(3),
            ..Default::default()
        };
        targets(&app, subject, &[object], None, None, &mut marks);
        assert_eq!(marks, [Target::Object(93, MarkStyle::Selected)]);
        object.kind = 2; // Other object kinds can repeat the same placement index.
        targets(&app, subject, &[object], None, None, &mut marks);
        let [Target::Box(frame)] = marks.as_slice() else {
            panic!("expected a placement box")
        };
        assert_eq!(frame.forward, marker.axes[0]);
        assert_eq!(frame.up, marker.axes[2]);
        let radius = glyph_bounds(glyph_of(marker.block)).1;
        assert_eq!(frame.size, [4. * radius; 3]);
        assert_eq!(
            frame.origin,
            scenario_edit::scene::model_to_world(&marker, [-radius; 3])
        );
    }

    /// A selected trigger volume is marked in the game as its own box, in
    /// place of the placements and tags; a placement replaces it.
    #[test]
    fn a_selected_volume_is_marked_as_its_box() {
        use crate::app::Action;
        use crate::play::testing::Temp;
        use scenario_edit::fixture;

        let temp = Temp::new("presence-volume");
        let map = temp.0.join("volumes.map");
        std::fs::write(&map, fixture::fixture_with_volumes()).unwrap();
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        app.dispatch(Action::OpenSource(map));
        let before = app.selection_revision();
        app.dispatch(Action::SelectVolume(Some(1)));
        assert_ne!(app.selection_revision(), before, "the marks are resent");
        let mut marks = Vec::new();
        targets(&app, app.selection(), &[], None, Some(7), &mut marks);
        let (origin, forward, size) = fixture::VOLUMES[1];
        assert_eq!(
            marks,
            [
                Target::Box(MarkBox {
                    origin,
                    forward,
                    up: [0., 0., 1.],
                    size,
                }),
                Target::Object(7, MarkStyle::Candidate),
            ]
        );
        app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
        targets(&app, app.selection(), &[], None, None, &mut marks);
        let [Target::Box(placement)] = marks.as_slice() else {
            panic!("expected the placement's box");
        };
        assert_ne!(placement.origin, origin);
    }

    #[test]
    fn renewal_precedes_expiry_and_a_dropped_socket_retains_only_its_clear() {
        let now = Instant::now();
        assert!(due(None, now));
        assert!(!due(Some(now), now + RENEW - Duration::from_millis(1)));
        assert!(due(Some(now), now + RENEW));
        assert!(RENEW < Duration::from_millis(editor::LINK_TTL_MS));
        let mut state = Presence {
            marks_pending: true,
            clear_required: true,
            link_pending: true,
            link_sent: Some(now),
            link_why: Some("first host had no window".into()),
            ..Default::default()
        };
        state.transport_lost();
        assert!(state.clear_required);
        assert!(!state.marks_pending && !state.link_pending);
        assert!(state.link_sent.is_none() && state.link_why.is_none());
    }
}

#[cfg(all(test, unix))]
mod indicator_tests;
