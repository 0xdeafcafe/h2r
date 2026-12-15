//! The timeline and the frame-based curve view of one animation document.
//! Undo and Redo are the graph's tab's (`Action::UndoDoc`): a document's
//! keys are steps of it beside the tag's own writes.

use std::ops::RangeInclusive;

use anim_edit::{
    AnimDoc, Gesture, Interp, Key, angles_near, angles_to_rotation, rotation_to_angles, tangent_from_angles,
    tangent_to_angles,
};
use dear_imgui_rs::{Key as Shortcut, MouseButton, Ui};
use map::TagId;
use tags::anim_keys::Kind;

use crate::app::anim::{AnimRead, SkeletonRow, Transport, channel_value};
use crate::app::{Action, Doc};
use crate::fields::curve::Plot;
use crate::theme;
use crate::ui::cinematic_curves::{delete_pressed, pointer_allowed};

pub(super) struct TrackContext<'a> {
    pub captured: bool,
    pub overlay: bool,
    pub rest: Option<&'a [tags::anim_sample::NodeDefault]>,
}

const LABEL: f32 = 136.0;
const ROW: f32 = 21.0;
const AXES: [[f32; 4]; 3] = [theme::ACCENT, theme::OK, theme::WARN];

#[derive(Clone, Copy)]
struct Span {
    anchor: usize,
    head: usize,
}

impl Span {
    fn single(frame: usize) -> Self {
        Self {
            anchor: frame,
            head: frame,
        }
    }

    fn range(self) -> RangeInclusive<usize> {
        self.anchor.min(self.head)..=self.anchor.max(self.head)
    }

    fn map(self, f: impl Fn(usize) -> usize) -> Self {
        Self {
            anchor: f(self.anchor),
            head: f(self.head),
        }
    }
}

struct TimeDrag {
    gesture: Gesture,
    revision: u64,
    span: Span,
    track: Vec<Key>,
    at: f32,
    grabbed: usize,
}

#[derive(Clone, Copy)]
struct CurveKey {
    key: Key,
    value: [f32; 3],
    slope: [f32; 3],
}

struct CurveDrag {
    gesture: Gesture,
    revision: u64,
    key: CurveKey,
    axis: usize,
    handle: Handle,
    start_y: f32,
    plot: Plot,
}

#[derive(Clone, Copy)]
enum Handle {
    Value,
    Tangent(f32),
}

pub(super) struct State {
    pub node: usize,
    pub channel: Kind,
    curves: bool,
    pub(super) checking: bool,
    axis: usize,
    selection: Option<Span>,
    revision: Option<u64>,
    time_drag: Option<TimeDrag>,
    curve_drag: Option<CurveDrag>,
    scrubbing: bool,
    clipboard: Option<(Kind, Vec<Key>)>,
    time_scale: f32,
    problem: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            node: 0,
            channel: Kind::Translation,
            curves: false,
            checking: false,
            axis: 0,
            selection: None,
            revision: None,
            time_drag: None,
            curve_drag: None,
            scrubbing: false,
            clipboard: None,
            time_scale: 2.0,
            problem: None,
        }
    }
}

impl State {
    pub fn reset_selection(&mut self) {
        self.node = 0;
        self.revision = None;
        self.selection = None;
        self.problem = None;
        self.end_pointer_edit();
    }

    pub fn end_pointer_edit(&mut self) {
        self.time_drag = None;
        self.curve_drag = None;
        self.scrubbing = false;
    }

    /// An undo, API edit or pose change invalidates the selected frame
    /// range and any gesture captured from the old track.
    fn observe(&mut self, doc: &AnimDoc) {
        if self.revision.is_some_and(|rev| rev != doc.revision()) {
            self.selection = None;
            self.problem = None;
            self.end_pointer_edit();
        }
        self.revision = Some(doc.revision());
    }

    fn accept_pointer(&mut self, ui: &Ui, doc: &mut AnimDoc, captured: bool) -> bool {
        let allowed = pointer_allowed(ui, captured)
            && !ui.is_key_pressed_with_repeat(Shortcut::Escape, false);
        if !allowed {
            self.cancel_pointer_edit(doc);
        }
        allowed
    }

    fn cancel_pointer_edit(&mut self, doc: &mut AnimDoc) {
        self.scrubbing = false;
        if let Some(drag) = self.time_drag.take()
            && drag.revision == doc.revision()
        {
            self.record_result(doc.replace_keys(self.node, self.channel, drag.track, Some(drag.gesture)));
            self.selection = Some(drag.span);
        }
        if let Some(drag) = self.curve_drag.take()
            && drag.revision == doc.revision()
        {
            self.record_result(drag.apply(doc, self.node, self.channel, drag.start_y));
        }
    }

    pub fn select_track(&mut self, node: usize, channel: Kind) {
        if (self.node, self.channel) != (node, channel) {
            self.node = node;
            if self.channel != channel {
                self.axis = 0;
            }
            self.channel = channel;
            self.selection = None;
            self.problem = None;
            self.end_pointer_edit();
        }
    }

    pub fn record_result(&mut self, result: Result<bool, String>) {
        self.problem = result.err();
    }

    /// Delete the selected keys of the selected track (the Delete button
    /// and key); whether there were any.
    pub fn delete_selection(&mut self, doc: &mut AnimDoc) -> bool {
        let Some(span) = self.selection.map(|s| s.range()) else {
            return false;
        };
        let (node, kind) = (self.node, self.channel);
        let all = doc.keys(node, kind);
        if !all.iter().any(|k| span.contains(&k.frame)) {
            return false;
        }
        let keys = all.iter().filter(|k| !span.contains(&k.frame)).copied().collect();
        self.record_result(doc.replace_keys(node, kind, keys, None));
        self.selection = None;
        true
    }

    /// Move the head to the selected track's previous (`-1`) or next key
    /// and select it (`[` and `]`).
    pub fn step_key(&mut self, doc: &AnimDoc, transport: &mut Transport, dir: i32) {
        self.observe(doc);
        let at = transport.frame.round() as usize;
        let keys = doc.keys(self.node, self.channel);
        let next = if dir < 0 {
            keys.iter().rev().find(|k| k.frame < at)
        } else {
            keys.iter().find(|k| k.frame > at)
        };
        if let Some(key) = next {
            transport.scrub(key.frame as f32, doc.frames());
            self.selection = Some(Span::single(key.frame));
        }
    }

    /// Undo and Redo, and the gizmo's channel. The graph's tab is the
    /// document: Undo takes the newest of its steps, this document's key or
    /// the tag's own write, as Cmd+Z does (docs/apps/studio/studio-flow.md,
    /// "Shared patterns"), so the buttons run `Action::UndoDoc` and
    /// `Action::RedoDoc` on it; `can` is what it can do. The action asked
    /// for.
    pub fn controls(&mut self, ui: &Ui, tag: TagId, can: (bool, bool)) -> Option<Action> {
        let mut asked = None;
        let disabled = theme::off_if(ui, !can.0, "Nothing to undo");
        if theme::icon_button(ui, theme::icon::UNDO, "anim-undo", "Undo", false) {
            asked = Some(Action::UndoDoc(Doc::Tag(tag)));
            self.problem = None;
        }
        drop(disabled);
        ui.same_line();
        let disabled = theme::off_if(ui, !can.1, "Nothing to redo");
        if theme::icon_button(ui, theme::icon::REDO, "anim-redo", "Redo", false) {
            asked = Some(Action::RedoDoc(Doc::Tag(tag)));
            self.problem = None;
        }
        drop(disabled);
        for (kind, label) in [
            (Kind::Translation, "Move"),
            (Kind::Rotation, "Rotate"),
            (Kind::Scale, "Scale"),
        ] {
            ui.same_line();
            if crate::ui::controls::named_tool(ui, label, &format!("anim-gizmo-{label}"), self.channel == kind)
                && self.channel != kind
            {
                self.select_track(self.node, kind);
            }
        }
        asked
    }

    pub fn draw(
        &mut self,
        ui: &Ui,
        doc: &mut AnimDoc,
        transport: &mut Transport,
        reduction: Option<&AnimRead>,
        rows: &[SkeletonRow],
        context: TrackContext<'_>,
    ) {
        self.observe(doc);
        let page = if self.checking { 2 } else { usize::from(self.curves) };
        if let Some(pick) = crate::ui::controls::segmented(ui, &["Timeline", "Curves", "Checks"], "anim-tab", page) {
            self.checking = pick == 2;
            self.curves = pick == 1;
        }
        if self.checking {
            return;
        }
        if let Some(read) = reduction {
            crate::ui::controls::same_line_if_fits(ui, "Source   ");
            if let Some(_menu) =
                crate::ui::controls::menu(ui, "Source", "anim-source", "Key reduction and import notes")
            {
                let t = read.keys.tolerance;
                ui.text_disabled(format!(
                    "Tolerance · {:.3}° / {:.4} units / {:.4} scale",
                    t.rotation.to_degrees(),
                    t.translation,
                    t.scale,
                ));
                for note in &read.notes {
                    ui.text_disabled(note);
                }
            }
        }
        if !self.curves && !doc.nodes().is_empty() && !rows.is_empty() {
            crate::ui::controls::same_line_if_fits(ui, "Keys     ");
            if let Some(_menu) = crate::ui::controls::menu(
                ui,
                "Keys",
                "anim-keys-menu",
                "Copy, paste, delete, time scale and interpolation",
            ) {
                self.timeline_tools(ui, doc, transport);
                self.interpolation(ui, doc, transport);
            }
        }
        if let Some(problem) = &self.problem {
            ui.text_colored(theme::WARN, problem);
        }
        if doc.nodes().is_empty() {
            crate::ui::states::empty(ui, "This graph has no nodes");
            return;
        }
        if self.curves {
            self.curves(ui, doc, transport, &context);
        } else if rows.is_empty() {
            crate::ui::states::empty(ui, "No node matches the skeleton's search");
        } else {
            crate::theme::fixed_pane(ui, "##anim-key-rows", [0.0, 0.0], || {
                self.timeline(ui, doc, transport, reduction, rows, context.captured);
            });
        }
        if self.curves {
            self.interpolation(ui, doc, transport);
        }
        self.revision = Some(doc.revision());
    }

    fn select_key(&mut self, node: usize, kind: Kind, frame: usize, extend: bool) {
        self.select_track(node, kind);
        self.selection = match (extend, self.selection) {
            (true, Some(s)) => Some(Span {
                anchor: s.anchor,
                head: frame,
            }),
            _ => Some(Span::single(frame)),
        };
    }

    fn timeline(
        &mut self,
        ui: &Ui,
        doc: &mut AnimDoc,
        transport: &mut Transport,
        reduction: Option<&AnimRead>,
        rows: &[SkeletonRow],
        captured: bool,
    ) {
        let width = ui.content_region_avail()[0].max(LABEL + 80.0);
        let frames = doc.frames();
        let last = frames.saturating_sub(1).max(1) as f32;
        let origin = ui.cursor_screen_pos();
        let track = width - LABEL - 8.0;
        let x = |f: f32| origin[0] + LABEL + f / last * track;
        let to_frame = |x: f32| (x - origin[0] - LABEL) / track * last;
        let height = ROW * (rows.len() + 2) as f32;
        ui.invisible_button("##anim-timeline", [width, height]);
        let mouse = ui.io().mouse_pos();
        let pointer = self.accept_pointer(ui, doc, captured);
        if pointer && delete_pressed(ui, ui.is_item_hovered(), captured)
            && rows.iter().any(|row| row.node == self.node)
        {
            self.delete_selection(doc);
        } else if pointer && ui.is_item_clicked() {
            let row = ((mouse[1] - origin[1]) / ROW) as usize;
            let at = to_frame(mouse[0]).round().clamp(0.0, (frames - 1) as f32) as usize;
            if let Some(node) = row.checked_sub(1).and_then(|r| rows.get(r)).map(|r| r.node) {
                let band = (((mouse[1] - origin[1]) / ROW).fract() * 3.0) as usize;
                let kind = Kind::ALL[band.min(2)];
                let hit = doc
                    .keys(node, kind)
                    .iter()
                    .min_by(|a, b| {
                        (x(a.frame as f32) - mouse[0])
                            .abs()
                            .total_cmp(&(x(b.frame as f32) - mouse[0]).abs())
                    })
                    .filter(|k| (x(k.frame as f32) - mouse[0]).abs() <= 5.0)
                    .copied();
                if let Some(key) = hit {
                    let extend = ui.io().key_shift();
                    let within = (self.node, self.channel) == (node, kind)
                        && self.selection.is_some_and(|s| s.range().contains(&key.frame));
                    if extend || !within {
                        self.select_key(node, kind, key.frame, extend);
                    }
                    if !extend && let Some(span) = self.selection {
                        self.time_drag = Some(TimeDrag {
                            gesture: doc.begin_gesture(),
                            revision: doc.revision(),
                            span,
                            track: doc.keys(node, kind).to_vec(),
                            at: to_frame(mouse[0]),
                            grabbed: key.frame,
                        });
                    }
                    transport.scrub(key.frame as f32, frames);
                } else {
                    self.select_track(node, kind);
                    self.selection = None;
                    if mouse[0] >= x(0.0) {
                        self.scrubbing = true;
                        transport.scrub(at as f32, frames);
                    }
                }
            } else if row == 0 {
                self.scrubbing = true;
                transport.scrub(at as f32, frames);
            }
        } else if pointer && ui.is_item_active() && ui.is_mouse_dragging_with_threshold(MouseButton::Left, 3.0) {
            if let Some(drag) = &mut self.time_drag
                && drag.revision == doc.revision()
            {
                let range = drag.span.range();
                let lo = -(*range.start() as isize);
                let hi = (frames - 1 - range.end()) as isize;
                let shift = ((to_frame(mouse[0]) - drag.at).round() as isize).clamp(lo, hi);
                let move_frame = |f: usize| f.saturating_add_signed(shift);
                let mut keys = drag.track.clone();
                for key in &mut keys {
                    if range.contains(&key.frame) {
                        key.frame = move_frame(key.frame);
                    }
                }
                keys.sort_unstable_by_key(|key| key.frame);
                let result = doc.replace_keys(self.node, self.channel, keys, Some(drag.gesture));
                if result.is_ok() {
                    drag.revision = doc.revision();
                    self.selection = Some(drag.span.map(move_frame));
                    transport.scrub(move_frame(drag.grabbed) as f32, frames);
                }
                self.record_result(result);
            } else if self.scrubbing && mouse[0] >= x(0.0) {
                transport.scrub(to_frame(mouse[0]).round(), frames);
            }
        }

        let dl = ui.get_window_draw_list();
        dl.add_rect(origin, [origin[0] + width, origin[1] + height], theme::RAISED)
            .filled(true)
            .build();
        for frame in (0..frames).step_by(ruler_step(frames, track)) {
            let fx = x(frame as f32);
            dl.add_line([fx, origin[1] + 15.0], [fx, origin[1] + height], theme::RULE)
                .build();
            dl.add_text([fx + 2.0, origin[1] + 2.0], theme::DIM, frame.to_string());
        }
        for (index, row) in rows.iter().enumerate() {
            let node = row.node;
            let top = origin[1] + ROW * (index + 1) as f32;
            if self.node == node {
                dl.add_rect([origin[0], top], [origin[0] + width, top + ROW], theme::SELECT)
                    .filled(true)
                    .build();
            }
            // The skeleton's depth, as an indent up to six levels.
            let label = 6.0 + row.depth.min(6) as f32 * 6.0;
            let colour = if self.node == node {
                theme::WIDGET_FOCUS
            } else if row.matched {
                theme::TEXT
            } else {
                theme::DIM
            };
            dl.add_text([origin[0] + label, top + 2.0], colour, &row.label);
            for (i, kind) in Kind::ALL.into_iter().enumerate() {
                let active = (self.node, self.channel) == (node, kind);
                let y = top + ROW * (i as f32 + 0.5) / 3.0;
                let colour = AXES[i];
                let keys = doc.keys(node, kind);
                if active {
                    dl.add_line([x(0.0), y], [x(last), y], theme::DIM).build();
                }
                if let (Some(a), Some(b)) = (keys.first(), keys.last()) {
                    let mut line = colour;
                    line[3] = 0.45;
                    dl.add_line([x(a.frame as f32), y], [x(b.frame as f32), y], line)
                        .build();
                }
                for key in keys {
                    let kx = x(key.frame as f32);
                    let selected = active && self.selection.is_some_and(|s| s.range().contains(&key.frame));
                    let marker = if selected { theme::WIDGET_FOCUS } else { colour };
                    dl.add_rect([kx - 2.5, y - 2.5], [kx + 2.5, y + 2.5], marker)
                        .filled(true)
                        .build();
                }
            }
        }
        if let Some(read) = reduction {
            let at = origin[1] + ROW * (rows.len() + 1) as f32;
            dl.add_text(
                [origin[0] + 6.0, at + 2.0],
                theme::DIM,
                format!(
                    "Events · {} frame, {} sound, {} effect",
                    read.events[0], read.events[1], read.events[2]
                ),
            );
        }
        let scrub = x(transport.frame.min(last));
        dl.add_line([scrub, origin[1]], [scrub, origin[1] + height], theme::WIDGET_FOCUS)
            .thickness(2.0)
            .build();
        ui.text_colored(AXES[0], "Rotation");
        ui.same_line();
        ui.text_colored(AXES[1], "Translation");
        ui.same_line();
        ui.text_colored(AXES[2], "Scale");
    }

    fn timeline_tools(&mut self, ui: &Ui, doc: &mut AnimDoc, transport: &mut Transport) {
        let (node, kind) = (self.node, self.channel);
        let selected = self.selection.map(|s| s.range());
        let keys = doc.keys(node, kind);
        let has_selected = selected
            .as_ref()
            .is_some_and(|span| keys.iter().any(|k| span.contains(&k.frame)));
        let disabled = theme::off_if(ui, !has_selected, "Select keys first");
        if crate::theme::ButtonKind::Secondary.draw(ui, "Copy##anim-keys")
            && let Some(span) = &selected
        {
            self.clipboard = Some((kind, keys.iter().filter(|k| span.contains(&k.frame)).copied().collect()));
        }
        drop(disabled);

        ui.same_line();
        let disabled = theme::off_if(ui, !self.clipboard.as_ref().is_some_and(|(held, _)| *held == kind), "Copy keys of this kind first");
        if crate::theme::ButtonKind::Secondary.draw(ui, "Paste at head##anim-keys")
            && let Some((held, copied)) = &self.clipboard
            && *held == kind
            && let Some(first) = copied.first()
        {
            let at = transport.frame.round() as usize;
            let mut keys = doc.keys(node, kind).to_vec();
            let end = at + copied.last().expect("nonempty clipboard").frame - first.frame;
            for key in copied {
                let mut key = *key;
                key.frame = at + key.frame - first.frame;
                match keys.binary_search_by_key(&key.frame, |k| k.frame) {
                    Ok(index) => keys[index] = key,
                    Err(index) => keys.insert(index, key),
                }
            }
            let result = doc.replace_keys(node, kind, keys, None);
            if result.is_ok() {
                self.selection = Some(Span { anchor: at, head: end });
            }
            self.record_result(result);
        }
        drop(disabled);

        ui.same_line();
        let disabled = theme::off_if(ui, !has_selected, "Select keys first");
        if crate::theme::ButtonKind::Danger.draw(ui, "Delete##anim-keys") {
            self.delete_selection(doc);
        }
        ui.set_next_item_width(90.0);
        ui.slider_f32("##anim-time-factor", &mut self.time_scale, 0.1, 4.0);
        ui.same_line();
        if crate::theme::ButtonKind::Secondary.draw(ui, "Scale time##anim-keys")
            && let Some(span) = &selected
        {
            let start = *span.start();
            let factor = self.time_scale;
            let scaled = |f| start + (((f - start) as f32) * factor).round() as usize;
            let mut keys = doc.keys(node, kind).to_vec();
            for key in &mut keys {
                if span.contains(&key.frame) {
                    key.frame = scaled(key.frame);
                    key.tangent = key.tangent.map(|v| v / factor);
                }
            }
            keys.sort_unstable_by_key(|k| k.frame);
            let result = doc.replace_keys(node, kind, keys, None);
            if result.is_ok() {
                self.selection = self.selection.map(|s| s.map(scaled));
            }
            self.record_result(result);
        }
        drop(disabled);
    }

    fn interpolation(&mut self, ui: &Ui, doc: &mut AnimDoc, transport: &Transport) {
        let (node, kind) = (self.node, self.channel);
        let frame = transport.frame.round() as usize;
        let Some(key) = doc.key(node, kind, frame) else {
            return;
        };
        if let Some(_combo) = crate::theme::combo(ui, "##anim-interp", key.interp.name(), ui.content_region_avail()[0])
        {
            for mode in Interp::ALL {
                if crate::ui::controls::option_row(ui, mode.name(), key.interp == mode) {
                    self.record_result(doc.set_key(node, kind, frame, key.value, Some(mode)));
                }
            }
        }
    }

    fn curves(&mut self, ui: &Ui, doc: &mut AnimDoc, transport: &mut Transport, context: &TrackContext<'_>) {
        let node_label = doc.nodes()[self.node].name.as_deref().unwrap_or("Unnamed node");
        if let Some(_combo) = crate::theme::combo(ui, "##anim-curve-node", node_label, ui.content_region_avail()[0]) {
            for (i, node) in doc.nodes().iter().enumerate() {
                let label = node.name.clone().unwrap_or_else(|| format!("Node {i}"));
                if ui
                    .selectable_config(format!("{label}##curve-node-{i}"))
                    .selected(self.node == i)
                    .build()
                {
                    self.select_track(i, self.channel);
                }
            }
        }
        let kind = self.channel;
        let node = self.node;
        let axis_labels: &[&str] = match kind {
            Kind::Rotation => &["Yaw (°)", "Pitch (°)", "Roll (°)"],
            Kind::Translation => &["X", "Y", "Z"],
            Kind::Scale => &["Scale"],
        };
        for (axis, label) in axis_labels.iter().enumerate() {
            if axis > 0 {
                ui.same_line();
            }
            if self.axis == axis {
                ui.text_colored(AXES[axis], label);
            } else if crate::ui::controls::ghost(ui, label, &format!("anim-curve-axis-{axis}")) {
                self.axis = axis;
            }
        }

        let keys = doc.keys(node, kind);
        let last = doc.frames().saturating_sub(1).max(1) as f32;
        let points = if keys.is_empty() {
            let (rest, _) = channel_value(doc, node, kind, 0.0, context.overlay, context.rest);
            let v = frame_values(kind, rest, None);
            vec![(0.0, v), (last, v)]
        } else {
            curve_points(doc, node, kind)
        };
        let handles = curve_keys(doc, node, kind, &points);
        let plot = Plot {
            origin: ui.cursor_screen_pos(),
            size: [ui.content_region_avail()[0].max(72.0), 190.0],
            x: [0.0, last],
            y: self
                .curve_drag
                .as_ref()
                .map(|d| d.plot.y)
                .unwrap_or_else(|| plot_range(&points, axis_labels.len(), kind)),
        };
        ui.invisible_button("##anim-curve", plot.size);
        ui.set_item_tooltip("Select or scrub · Double-click to add · Drag to move · Esc cancels · Delete removes");
        plot.background(ui);
        for (axis, &colour) in AXES[..axis_labels.len()].iter().enumerate() {
            plot.line(ui, points.iter().map(|(f, v)| [*f, v[axis]]), colour);
        }
        let dl = ui.get_window_draw_list();
        for frame in (0..doc.frames()).step_by(ruler_step(doc.frames(), plot.size[0])) {
            let [x, y] = plot.point(frame as f32, plot.y[0]);
            dl.add_text([x + 2.0, y - 15.0], theme::DIM, frame.to_string());
        }
        let x = plot.point(transport.frame, plot.y[0])[0];
        dl.add_line(
            [x, plot.origin[1]],
            [x, plot.origin[1] + plot.size[1]],
            theme::WIDGET_FOCUS,
        )
        .build();

        let cursor = ui.io().mouse_pos();
        let mut hovered = None;
        let mut distance = 64.0;
        let axis = self.axis;
        let colour = AXES[axis];
        for (index, key) in handles.iter().enumerate() {
            let selected = self.selection.is_some_and(|s| s.range().contains(&key.key.frame));
            let point = plot.point(key.key.frame as f32, key.value[axis]);
            let mut hit = |point: [f32; 2], handle| {
                let d = (cursor[0] - point[0]).powi(2) + (cursor[1] - point[1]).powi(2);
                if d < distance {
                    distance = d;
                    hovered = Some((*key, axis, handle));
                }
            };
            hit(point, Handle::Value);
            let [x, y] = point;
            dl.add_rect(
                [x - 3.0, y - 3.0],
                [x + 3.0, y + 3.0],
                if selected { theme::WIDGET_FOCUS } else { colour },
            )
            .filled(true)
            .build();
            let smooth_out = keys.get(index + 1).filter(|_| key.key.interp == Interp::Smooth);
            let smooth_in = index
                .checked_sub(1)
                .and_then(|i| keys.get(i))
                .filter(|k| k.interp == Interp::Smooth);
            for neighbour in smooth_out.into_iter().chain(smooth_in).filter(|_| selected) {
                let length = (neighbour.frame as f32 - key.key.frame as f32) / 3.0;
                let end = plot.point(
                    key.key.frame as f32 + length,
                    key.value[axis] + key.slope[axis] * length,
                );
                dl.add_line(point, end, colour).build();
                dl.add_rect([end[0] - 3.0, end[1] - 3.0], [end[0] + 3.0, end[1] + 3.0], colour)
                    .build();
                hit(end, Handle::Tangent(length));
            }
        }
        drop(dl);
        let pointer = self.accept_pointer(ui, doc, context.captured);
        if pointer && delete_pressed(ui, ui.is_item_hovered(), context.captured) {
            self.delete_selection(doc);
        } else if pointer && ui.is_item_clicked() {
            if let Some((key, axis, handle)) = hovered {
                self.select_key(node, kind, key.key.frame, false);
                self.curve_drag = Some(CurveDrag {
                    gesture: doc.begin_gesture(),
                    revision: doc.revision(),
                    key,
                    axis,
                    handle,
                    start_y: cursor[1],
                    plot,
                });
                transport.scrub(key.key.frame as f32, doc.frames());
            } else {
                let frame = (((cursor[0] - plot.origin[0]) / plot.size[0] * last).round() as usize)
                    .min(doc.frames() - 1);
                transport.scrub(frame as f32, doc.frames());
                self.selection = None;
                if ui.is_mouse_double_clicked(MouseButton::Left) {
                    let [lo, hi] = plot.y.map(f64::from);
                    let t = f64::from(((cursor[1] - plot.origin[1]) / plot.size[1]).clamp(0.0, 1.0));
                    let value = ((1.0 - t) * hi + t * lo) as f32;
                    let result = self.insert(doc, context, &points, frame, value);
                    self.record_result(result);
                }
            }
        } else if pointer && ui.is_item_active()
            && ui.is_mouse_dragging_with_threshold(MouseButton::Left, 3.0)
            && let Some(drag) = &mut self.curve_drag
            && drag.revision == doc.revision()
        {
            let result = drag.apply(doc, node, kind, cursor[1]);
            drag.revision = doc.revision();
            self.record_result(result);
        }
    }

    /// Sample at the snapped frame, on the same Euler branch as the
    /// plot. The pointer supplies only the active component. A frame
    /// already occupied selects its key without replacing it.
    fn insert(
        &mut self,
        doc: &mut AnimDoc,
        context: &TrackContext<'_>,
        points: &[(f32, [f32; 3])],
        frame: usize,
        value: f32,
    ) -> Result<bool, String> {
        let (node, kind) = (self.node, self.channel);
        if doc.key(node, kind, frame).is_some() {
            self.selection = Some(Span::single(frame));
            return Ok(false);
        }
        let (sample, _) = channel_value(doc, node, kind, frame as f32, context.overlay, context.rest);
        let before = points.partition_point(|(f, _)| *f <= frame as f32);
        let previous = before.checked_sub(1).map(|i| points[i].1);
        let mut axes = frame_values(kind, sample, previous);
        axes[self.axis] = value;
        let mut stored = super::pose::stored_value(kind, &axes);
        if kind == Kind::Rotation && stored.iter().zip(sample).map(|(a, b)| a * b).sum::<f32>() < 0.0 {
            stored = stored.map(|v| -v);
        }
        let interp = doc.keys(node, kind).iter().rev().find(|k| k.frame < frame).map(|k| k.interp);
        let result = doc.set_key(node, kind, frame, stored, interp)?;
        self.selection = Some(Span::single(frame));
        Ok(result)
    }
}

impl CurveDrag {
    fn apply(&self, doc: &mut AnimDoc, node: usize, kind: Kind, mouse_y: f32) -> Result<bool, String> {
        let frame = self.key.key.frame;
        let axis = self.axis;
        let gesture = Some(self.gesture);
        if mouse_y == self.start_y {
            // Return to the exact source value if the pointer returns.
            // A large rotation drag can cross hemispheres. Restore the
            // original quaternion sign and tangent without renormalising.
            let mut keys = doc.keys(node, kind).to_vec();
            let i = keys.binary_search_by_key(&frame, |key| key.frame)
                .map_err(|_| "The key changed during the drag".to_owned())?;
            keys[i] = self.key.key;
            return doc.replace_keys(node, kind, keys, gesture);
        }
        let value = self.key.value;
        let change = self.plot.delta_y(self.start_y - mouse_y);
        match self.handle {
            Handle::Value => {
                let mut next = value;
                next[axis] += change;
                let stored = if kind == Kind::Rotation {
                    angles_to_rotation(next)
                } else {
                    [next[0], next[1], next[2], 0.0]
                };
                doc.set_key_during_gesture(node, kind, frame, stored, None, gesture)
            }
            Handle::Tangent(length) => {
                let mut next = self.key.slope;
                next[axis] += change / length;
                let tangent = if kind == Kind::Rotation {
                    tangent_from_angles(self.key.key.value, value, next)
                } else {
                    [next[0], next[1], next[2], 0.0]
                };
                doc.set_tangent(node, kind, frame, tangent, gesture)
            }
        }
    }
}

fn frame_values(kind: Kind, value: [f32; 4], previous: Option<[f32; 3]>) -> [f32; 3] {
    if kind == Kind::Rotation {
        previous.map_or_else(|| rotation_to_angles(value), |prev| angles_near(value, prev))
    } else {
        [value[0], value[1], value[2]]
    }
}

/// Sample the actual interpolation, including exact keys and samples
/// immediately to the left of step boundaries.
fn curve_points(doc: &AnimDoc, node: usize, kind: Kind) -> Vec<(f32, [f32; 3])> {
    let last = (doc.frames() - 1) as f32;
    let mut frames: Vec<_> = (0..=192).map(|f| last * f as f32 / 192.0).collect();
    let keys = doc.keys(node, kind);
    frames.extend(keys.iter().map(|k| k.frame as f32));
    for pair in keys.windows(2) {
        let [a, b] = [pair[0].frame as f32, pair[1].frame as f32];
        match pair[0].interp {
            Interp::Step => frames.push(b - 1.0 / 64.0),
            Interp::Smooth => frames.extend([a + (b - a) / 3.0, b - (b - a) / 3.0]),
            Interp::Linear => {}
        }
    }
    frames.sort_unstable_by(f32::total_cmp);
    frames.dedup();
    let mut points = Vec::with_capacity(frames.len());
    let mut previous = None;
    for frame in frames {
        if let Some(value) = doc.value_at(node, kind, frame) {
            let value = frame_values(kind, value, previous);
            points.push((frame, value));
            previous = Some(value);
        }
    }
    points
}

fn curve_keys(doc: &AnimDoc, node: usize, kind: Kind, points: &[(f32, [f32; 3])]) -> Vec<CurveKey> {
    doc.keys(node, kind)
        .iter()
        .filter_map(|&key| {
            let i = points.binary_search_by(|p| p.0.total_cmp(&(key.frame as f32))).ok()?;
            let value = points[i].1;
            let slope = if kind == Kind::Rotation {
                tangent_to_angles(key.value, value, key.tangent)
            } else {
                [key.tangent[0], key.tangent[1], key.tangent[2]]
            };
            Some(CurveKey { key, value, slope })
        })
        .collect()
}

fn plot_range(points: &[(f32, [f32; 3])], axes: usize, kind: Kind) -> [f32; 2] {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for &(_, values) in points {
        for &v in &values[..axes] {
            lo = lo.min(f64::from(v));
            hi = hi.max(f64::from(v));
        }
    }
    let minimum = match kind {
        Kind::Rotation => 15.0,
        Kind::Translation => 0.25,
        Kind::Scale => 0.1,
    };
    let pad = ((hi - lo) * 0.12).max(lo.abs().max(hi.abs()) * 1e-6).max(minimum);
    let limit = f64::from(f32::MAX);
    [(lo - pad).max(-limit) as f32, (hi + pad).min(limit) as f32]
}

/// The first 1, 2 or 5 times a power of ten which leaves room for its label.
fn ruler_step(frames: usize, width: f32) -> usize {
    let per_frame = width / frames.saturating_sub(1).max(1) as f32;
    for scale in [1, 10, 100, 1000, 10000] {
        for count in [1, 2, 5] {
            if (count * scale) as f32 * per_frame >= 40.0 {
                return count * scale;
            }
        }
    }
    frames.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_edit::Node;

    fn clip() -> AnimDoc {
        AnimDoc::new("invented".into(), 5, vec![Node { name: None, parent: -1 }]).unwrap()
    }

    fn context() -> TrackContext<'static> {
        TrackContext { captured: false, overlay: false, rest: None }
    }

    #[test]
    fn insert_samples_the_other_axes_and_does_not_replace_a_key() {
        let mut doc = clip();
        let kind = Kind::Translation;
        doc.set_key(0, kind, 0, [1., 2., 3., 0.], Some(Interp::Linear)).unwrap();
        doc.set_key(0, kind, 4, [5., 6., 7., 0.], None).unwrap();
        let original = doc.keys(0, kind).to_vec();
        let mut st = State { axis: 1, ..State::default() };
        let points = curve_points(&doc, 0, kind);
        assert!(st.insert(&mut doc, &context(), &points, 2, 42.).unwrap());
        assert_eq!(doc.key(0, kind, 2).unwrap().value, [3., 42., 5., 0.]);
        let revision = doc.revision();
        assert!(!st.insert(&mut doc, &context(), &points, 4, 99.).unwrap());
        assert_eq!(st.selection.unwrap().head, 4);
        assert_eq!(doc.revision(), revision);
        assert!(doc.undo());
        assert_eq!(doc.keys(0, kind), original);
    }

    #[test]
    fn first_key_uses_the_model_rest_pose_or_overlay_identity() {
        let rest = [tags::anim_sample::NodeDefault {
            parent: -1,
            rotation: [0., 0., 0., 1.],
            translation: [4., 5., 6.],
            scale: 1.,
        }];
        for (overlay, expected) in [(false, [9., 5., 6., 0.]), (true, [9., 0., 0., 0.])] {
            let mut doc = clip();
            let cx = TrackContext { overlay, rest: Some(&rest), ..context() };
            let mut st = State::default();
            st.insert(&mut doc, &cx, &[], 1, 9.).unwrap();
            assert_eq!(doc.key(0, Kind::Translation, 1).unwrap().value, expected);
        }
    }

    #[test]
    fn rotation_insertion_keeps_the_sampled_hemisphere_and_unwrapped_axes() {
        let mut doc = clip();
        let kind = Kind::Rotation;
        for (frame, yaw) in [(0, 175.), (4, 185.)] {
            let q = angles_to_rotation([yaw, 40., 18.]).map(|v| -v);
            doc.set_key(0, kind, frame, q, Some(Interp::Smooth)).unwrap();
        }
        let mut st = State { channel: kind, axis: 1, ..State::default() };
        let points = curve_points(&doc, 0, kind);
        let sample = doc.value_at(0, kind, 3.).unwrap();
        let before = angles_near(sample, [185., 40., 18.]);
        st.insert(&mut doc, &context(), &points, 3, 28.).unwrap();
        let key = doc.key(0, kind, 3).unwrap();
        assert_eq!(key.interp, Interp::Smooth);
        assert!(key.value.iter().zip(sample).map(|(a,b)| a*b).sum::<f32>() > 0.);
        let after = angles_near(key.value, before);
        assert!((after[0] - before[0]).abs() < 0.01 && after[0] > 180.);
        assert!((after[1] - 28.).abs() < 0.01);
        assert!((after[2] - before[2]).abs() < 0.01);
    }

    #[test]
    fn cancel_restores_the_track_but_never_overwrites_an_external_edit() {
        let mut doc = clip();
        let kind = Kind::Translation;
        doc.set_key(0, kind, 1, [1.; 4], None).unwrap();
        let original = doc.keys(0, kind).to_vec();
        let serial = doc.step_serial();
        let mut st = State::default();
        for external in [false, true] {
            let gesture = doc.begin_gesture();
            let mut draft = original.clone();
            draft[0].frame = 2;
            doc.replace_keys(0, kind, draft, Some(gesture)).unwrap();
            st.observe(&doc);
            st.selection = Some(Span::single(2));
            st.time_drag = Some(TimeDrag {
                gesture, revision: doc.revision(), span: Span::single(1),
                track: original.clone(), at: 1., grabbed: 1,
            });
            if external {
                doc.set_key(0, kind, 2, [7.; 4], None).unwrap();
                st.observe(&doc);
                assert!(st.time_drag.is_none() && st.selection.is_none());
                st.cancel_pointer_edit(&mut doc);
                assert_eq!(doc.key(0, kind, 2).unwrap().value[0], 7.);
            } else {
                st.cancel_pointer_edit(&mut doc);
                assert_eq!(doc.keys(0, kind), original);
                assert_eq!(doc.step_serial(), serial);
                assert_eq!(st.selection.unwrap().head, 1);
            }
        }
    }

    #[test]
    fn drawing_a_rotation_curve_preserves_the_stored_quaternions() {
        let mut doc = clip();
        let kind = Kind::Rotation;
        for (frame, yaw) in [(0, 175.0), (4, 185.0)] {
            doc.set_key(0, kind, frame, angles_to_rotation([yaw, 40.0, 18.0]), None)
                .unwrap();
        }
        let original = doc.keys(0, kind).to_vec();
        let revision = doc.revision();
        let plot = curve_points(&doc, 0, kind);
        let handles = curve_keys(&doc, 0, kind, &plot);
        assert!((handles[1].value[0] - 185.0).abs() < 0.01);
        assert_eq!(doc.keys(0, kind), original);
        assert_eq!(doc.revision(), revision);
    }
}
