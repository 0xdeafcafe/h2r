//! The pose inspector: the selected node's three channels at the scrub
//! head, typed or dragged into keys, and the pose tools (key the node, its
//! branch or the whole pose, copy and paste a pose, clear a node). Every
//! write is one undo step of the graph's tab; a drag is one step however
//! long. The values and keying rules are `app::anim`'s, shared with
//! `anim.key_pose` and `anim.keys`.

use anim_edit::{AnimDoc, Gesture, angles_to_rotation, rotation_to_angles};
use dear_imgui_rs::{MouseButton, Ui};
use tags::anim_keys::Kind;
use tags::anim_sample::NodeDefault;

use crate::app::anim::{
    RangeEdit, ValueFrom, branch, channel_value, copy_pose, edit_range, key_values, node_label,
    parent_of, pose_values, tracks,
};
use crate::theme;
use crate::ui::controls;

/// What the inspector needs to know about the document beyond its keys.
pub(super) struct Context<'a> {
    pub frame: usize,
    pub channel: Kind,
    /// The document's keys are deltas over a base.
    pub overlay: bool,
    /// The selected model's rest pose, where a model uses the graph.
    pub rest: Option<&'a [NodeDefault]>,
}

/// Which nodes a pose tool keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scope {
    Node,
    Branch,
    Pose,
}

#[derive(Default)]
pub(super) struct Inspector {
    /// The field being dragged: its gesture, node, channel and frame.
    drag: Option<(Gesture, usize, Kind, usize)>,
    /// Copied pose: the frame it came from and its keyed channels.
    clipboard: Option<(usize, Vec<(usize, Kind, [f32; 4])>)>,
    /// The last tool's outcome, or why it was refused.
    said: Option<Result<String, String>>,
}

/// The numbers a channel shows: yaw, pitch and roll in degrees for a
/// rotation, x y z for a translation, the scale.
pub(super) fn shown_values(kind: Kind, value: [f32; 4]) -> Vec<f32> {
    match kind {
        Kind::Rotation => rotation_to_angles(value).to_vec(),
        Kind::Translation => value[..3].to_vec(),
        Kind::Scale => vec![value[0]],
    }
}

/// The key value the shown numbers stand for.
pub(super) fn stored_value(kind: Kind, shown: &[f32]) -> [f32; 4] {
    let at = |i: usize| shown.get(i).copied().unwrap_or(0.0);
    match kind {
        Kind::Rotation => angles_to_rotation([at(0), at(1), at(2)]),
        Kind::Translation => [at(0), at(1), at(2), 0.0],
        Kind::Scale => [at(0), 0.0, 0.0, 0.0],
    }
}

/// Where a channel's shown value comes from, faint at its header's right.
fn from_caption(from: ValueFrom) -> &'static str {
    match from {
        ValueFrom::Keys => "keys",
        ValueFrom::Identity => "adds nothing",
        ValueFrom::Rest => "model rest",
        ValueFrom::NoModel => "no model",
    }
}

/// A channel's heading.
pub(super) fn channel_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Rotation => "Rotation",
        Kind::Translation => "Translation",
        Kind::Scale => "Scale",
    }
}

/// What each of a channel's fields holds, for its tooltip.
pub(super) fn axis_names(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Rotation => &["Yaw (degrees)", "Pitch (degrees)", "Roll (degrees)"],
        Kind::Translation => &["X (world units)", "Y (world units)", "Z (world units)"],
        Kind::Scale => &["Uniform scale"],
    }
}

/// A field's drag speed a point and the places it shows.
fn field_format(kind: Kind) -> (f32, usize) {
    match kind {
        Kind::Rotation => (0.5, 1),
        Kind::Translation | Kind::Scale => (0.005, 3),
    }
}

/// The gap between a channel's fields.
const FIELD_GAP: f32 = 4.0;

/// One of three equal fields across `avail` points, `FIELD_GAP` apart. A
/// scale takes one column so its field lines up under X and yaw.
pub(super) fn field_width(avail: f32) -> f32 {
    ((avail - 2.0 * FIELD_GAP) / 3.0).max(40.0).floor()
}

/// The node's key count for its header pill.
pub(super) fn keys_caption(keys: usize) -> String {
    match keys {
        0 => "Unkeyed".to_owned(),
        1 => "1 key".to_owned(),
        n => format!("{n} keys"),
    }
}

/// Which row each of `widths` (a button and its spacing) lands on when
/// they wrap at `avail` points: a row takes buttons while they fit, and
/// always at least one.
pub(super) fn wrap_rows(widths: &[f32], avail: f32) -> Vec<usize> {
    let mut row = 0;
    let mut used = 0.0;
    widths
        .iter()
        .map(|&w| {
            if used > 0.0 && used + w > avail {
                row += 1;
                used = 0.0;
            }
            used += w;
            row
        })
        .collect()
}

/// A raised or primary button's width with the spacing after it
/// (`theme::button`).
fn raised_width(ui: &Ui, text: &str) -> f32 {
    ui.calc_text_size(text)[0]
        + 2.0 * theme::space().raised_button_pad
        + ui.clone_style().item_spacing()[0]
}

/// A ghost button's width (`theme::button`).
fn ghost_width(ui: &Ui, text: &str) -> f32 {
    ui.calc_text_size(text)[0] + 2.0 * theme::space().bar_control_pad
}

impl Inspector {
    /// The pose tool `scope` at the head: key the values shown.
    pub fn key_scope(&mut self, doc: &mut AnimDoc, node: usize, scope: Scope, cx: &Context) {
        let nodes = match scope {
            Scope::Node => vec![node],
            Scope::Branch => branch(doc.nodes(), node),
            Scope::Pose => (0..doc.nodes().len()).collect(),
        };
        let values = pose_values(doc, cx.frame, &nodes, &Kind::ALL, cx.overlay, cx.rest);
        self.said = Some(key_values(doc, cx.frame, &values).map(|n| {
            format!(
                "Keyed {n} channels of {} nodes at frame {}",
                nodes.len(),
                cx.frame
            )
        }));
    }

    /// Key one channel at the head with the value it shows (`K`).
    pub fn key_channel(&mut self, doc: &mut AnimDoc, node: usize, kind: Kind, cx: &Context) {
        let (value, _) = channel_value(doc, node, kind, cx.frame as f32, cx.overlay, cx.rest);
        self.said = Some(
            key_values(doc, cx.frame, &[(node, kind, value)])
                .map(|_| format!("Keyed {} at frame {}", kind.name(), cx.frame)),
        );
    }

    /// The selected node's channels and the pose tools, laid out for a
    /// narrow inspector column (about 285 pt) that scrolls: the node's
    /// heading, one block a channel (its header, then its fields across
    /// the column), the key tools wrapping under a Key heading with the
    /// rarer ones in More, and the last outcome. The channel whose label
    /// was clicked or whose value changed, for the gizmo and the timeline
    /// to follow.
    pub fn draw(&mut self, ui: &Ui, doc: &mut AnimDoc, node: usize, cx: &Context) -> Option<Kind> {
        if node >= doc.nodes().len() {
            return None;
        }
        self.heading(ui, doc, node, cx);
        let dragging = ui.is_mouse_down(MouseButton::Left);
        let mut picked = None;
        for kind in Kind::ALL {
            if let Some(k) = self.channel(ui, doc, node, kind, cx, dragging) {
                picked = Some(k);
            }
        }
        if !dragging {
            self.drag = None;
        }
        self.tools(ui, doc, node, cx);
        self.outcome(ui);
        picked
    }

    /// The node's name in bold, its key count in a pill at the right, then
    /// the frame and parent and what unkeyed values mean here.
    fn heading(&self, ui: &Ui, doc: &AnimDoc, node: usize, cx: &Context) {
        let nodes = doc.nodes();
        let keys: usize = Kind::ALL.iter().map(|&k| doc.keys(node, k).len()).sum();
        let pill = keys_caption(keys);
        let pill_w = theme::caption_width(ui, &pill) + 2.0 * theme::BADGE_PAD;
        let avail = ui.content_region_avail()[0];
        // Bold is wider than the body face the fit measures in.
        let name = theme::fit(
            ui,
            &node_label(nodes, node),
            (avail - pill_w - 24.0).max(40.0),
        );
        theme::section(ui, &name);
        let [_, y0] = ui.item_rect_min();
        let y1 = ui.item_rect_max()[1];
        let right = ui.cursor_screen_pos()[0] + avail;
        let tone = if keys > 0 {
            theme::ACCENT
        } else {
            theme::FAINT
        };
        theme::pill_at(
            ui,
            [right - pill_w, ((y0 + y1 - theme::pill_h()) * 0.5).round()],
            tone,
            &pill,
        );
        let parent = parent_of(nodes, node).map_or("root".to_owned(), |p| node_label(nodes, p));
        let line = format!("Frame {} · under {parent} · #{node}", cx.frame);
        ui.text_colored(theme::FAINT, theme::fit(ui, &line, avail));
        if cx.overlay {
            controls::note(ui, "Overlay: values add over the base", Some(theme::FAINT));
        } else if cx.rest.is_none() {
            controls::note(
                ui,
                "No model uses this graph: unkeyed channels show identity",
                Some(theme::FAINT),
            );
        }
    }

    /// One channel: its name (click to follow it), where the value comes
    /// from and its key state at the right, then its fields across the
    /// column. The channel picked or changed.
    fn channel(
        &mut self,
        ui: &Ui,
        doc: &mut AnimDoc,
        node: usize,
        kind: Kind,
        cx: &Context,
        dragging: bool,
    ) -> Option<Kind> {
        let mut picked = None;
        let (value, from) = channel_value(doc, node, kind, cx.frame as f32, cx.overlay, cx.rest);
        let here = doc.key(node, kind, cx.frame).is_some();
        let style = ui.clone_style();
        let gap = style.item_spacing()[0];
        if kind == Kind::ALL[0] {
            theme::section_gap(ui);
        } else {
            ui.dummy([0.0, 2.0]);
        }

        // Header: label left; source, diamond and verb right.
        let left = ui.cursor_pos()[0];
        let avail = ui.content_region_avail()[0];
        let label = channel_label(kind);
        ui.align_text_to_frame_padding();
        if controls::named_tool(
            ui,
            label,
            &format!("anim-pose-pick-{}", kind.name()),
            cx.channel == kind,
        ) {
            picked = Some(kind);
        }
        ui.set_item_tooltip(format!("Follow {} in the view and timeline", kind.name()));
        let verb = if here { "Remove" } else { "Key" };
        let source = from_caption(from);
        let verb_w = ghost_width(ui, verb);
        let diamond_w = 10.0;
        let source_w = ui.calc_text_size(source)[0];
        let label_w = ghost_width(ui, label);
        let cluster = diamond_w + 4.0 + verb_w;
        let with_source = label_w + gap + source_w + gap + cluster <= avail;
        let start = if with_source {
            cluster + source_w + gap
        } else {
            cluster
        };
        ui.same_line_with_pos(left + avail - start);
        if with_source {
            ui.text_colored(theme::FAINT, source);
            ui.same_line_with_spacing(0.0, gap);
        }
        let [left, top] = ui.cursor_screen_pos();
        let x = left + diamond_w * 0.5;
        let y = top + ui.text_line_height() * 0.5;
        ui.dummy([diamond_w, ui.text_line_height()]);
        let points = [[x, y - 4.], [x + 4., y], [x, y + 4.], [x - 4., y]];
        let dl = ui.get_window_draw_list();
        let [a, b, c, d] = points;
        if here {
            dl.add_quad_filled(a, b, c, d, theme::ACCENT);
        } else {
            dl.add_quad(a, b, c, d, theme::FAINT, 1.0, Default::default());
        }
        drop(dl);
        if !with_source {
            ui.set_item_tooltip(format!("Value from {source}"));
        } else if here {
            ui.set_item_tooltip(format!("Keyed at frame {}", cx.frame));
        }
        ui.same_line_with_spacing(0.0, 4.0);
        if here {
            if controls::ghost(ui, verb, &format!("anim-pose-remove-{}", kind.name())) {
                let span = tracks(doc, Some(&[node][..]), &[kind]);
                self.said = Some(
                    edit_range(doc, &span, cx.frame, cx.frame, RangeEdit::Delete)
                        .map(|_| format!("Removed the {} key at frame {}", kind.name(), cx.frame)),
                );
            }
            ui.set_item_tooltip(format!(
                "Remove the {} key at frame {}",
                kind.name(),
                cx.frame
            ));
        } else {
            if controls::ghost(ui, verb, &format!("anim-pose-key-{}", kind.name())) {
                self.key_channel(doc, node, kind, cx);
                picked = Some(kind);
            }
            ui.set_item_tooltip(format!("Key {} at frame {} (K)", kind.name(), cx.frame));
        }

        // Fields: three equal columns; a scale takes the first.
        let mut shown = shown_values(kind, value);
        let each = field_width(ui.content_region_avail()[0]);
        let (speed, decimals) = field_format(kind);
        let names = axis_names(kind);
        let mut changed = false;
        for (axis, v) in shown.iter_mut().enumerate() {
            if axis > 0 {
                ui.same_line_with_spacing(0.0, FIELD_GAP);
            }
            let id = format!("##anim-pose-{}-{axis}", kind.name());
            changed |= theme::number_f32(ui, &id, v, each, speed, decimals);
            if kind == Kind::Translation {
                let [x0, y0] = ui.item_rect_min();
                let y1 = ui.item_rect_max()[1];
                theme::paint()
                    .add_rect(
                        [x0 + 1.0, y0 + 4.0],
                        [x0 + 3.0, y1 - 4.0],
                        theme::AXES[axis.min(3)],
                    )
                    .rounding(1.0)
                    .filled(true)
                    .build();
            }
            if let Some(name) = names.get(axis) {
                ui.set_item_tooltip(format!("{name} · drag, or double-click to type"));
            }
        }
        if changed {
            let gesture = match self.drag {
                Some((g, n, k, f)) if dragging && (n, k, f) == (node, kind, cx.frame) => g,
                _ => {
                    let g = doc.begin_gesture();
                    self.drag = Some((g, node, kind, cx.frame));
                    g
                }
            };
            let stored = stored_value(kind, &shown);
            if let Err(e) =
                doc.set_key_during_gesture(node, kind, cx.frame, stored, None, Some(gesture))
            {
                self.said = Some(Err(e));
            }
            picked = picked.or(Some(kind));
        }
        picked
    }

    /// The Key heading, then Key node (primary), Key branch, Key pose and
    /// More (copy, paste, clear), wrapping to the column.
    fn tools(&mut self, ui: &Ui, doc: &mut AnimDoc, node: usize, cx: &Context) {
        theme::group_header(ui, "Key");
        let avail = ui.content_region_avail()[0] + ui.clone_style().item_spacing()[0];
        let verbs = [
            (
                Scope::Node,
                "Key node",
                "anim-pose-key-node",
                "Key all three channels of this node (Shift+K)",
            ),
            (
                Scope::Branch,
                "Key branch",
                "anim-pose-key-branch",
                "Key this node and every node below it",
            ),
            (
                Scope::Pose,
                "Key pose",
                "anim-pose-key-all",
                "Key every node at this frame",
            ),
        ];
        let mut widths: Vec<f32> = verbs.iter().map(|v| raised_width(ui, v.1)).collect();
        widths.push(controls::menu_width(ui, "More"));
        let rows = wrap_rows(&widths, avail);
        for (i, (scope, text, id, tip)) in verbs.into_iter().enumerate() {
            if i > 0 && rows[i] == rows[i - 1] {
                ui.same_line();
            }
            let clicked = if scope == Scope::Node {
                controls::primary_action_off(ui, text, id, None)
            } else {
                controls::action(ui, text, id)
            };
            ui.set_item_tooltip(tip);
            if clicked {
                self.key_scope(doc, node, scope, cx);
            }
        }
        if rows[3] == rows[2] {
            ui.same_line();
        }
        let can_paste = self.clipboard.as_ref().is_some_and(|(_, v)| !v.is_empty());
        let keyed = Kind::ALL.iter().any(|&k| !doc.keys(node, k).is_empty());
        let Some(_list) = controls::menu(ui, "More", "anim-pose-more", "Copy, paste and clear")
        else {
            return;
        };
        if ui.selectable("Copy pose") {
            let all: Vec<usize> = (0..doc.nodes().len()).collect();
            let copied = copy_pose(doc, cx.frame, &all);
            self.said = Some(Ok(format!(
                "Copied {} keyed channels at frame {}",
                copied.len(),
                cx.frame
            )));
            self.clipboard = Some((cx.frame, copied));
        }
        let paste = match &self.clipboard {
            Some((from, _)) if can_paste => format!("Paste frame {from}'s pose"),
            _ => "Paste pose".to_owned(),
        };
        if ui.selectable_config(&paste).disabled(!can_paste).build()
            && let Some((from, values)) = &self.clipboard
        {
            let from = *from;
            self.said =
                Some(key_values(doc, cx.frame, values).map(|n| {
                    format!("Pasted frame {from}'s pose at frame {}: {n} keys", cx.frame)
                }));
        }
        ui.separator();
        if ui.selectable_config("Clear node").disabled(!keyed).build() {
            let span = tracks(doc, Some(&[node][..]), &Kind::ALL);
            let last = doc.frames().saturating_sub(1);
            self.said = Some(
                edit_range(doc, &span, 0, last, RangeEdit::Delete)
                    .map(|n| format!("Cleared {n} keys of {}", node_label(doc.nodes(), node))),
            );
        }
    }

    /// The last tool's outcome, wrapped, or the keys while there is none.
    fn outcome(&self, ui: &Ui) {
        match &self.said {
            Some(Ok(text)) => controls::note(ui, text, None),
            Some(Err(e)) => controls::note(ui, e, Some(theme::WARN)),
            None => {
                theme::key_hint(ui, "K", "key channel");
                ui.same_line_with_spacing(0.0, 12.0);
                let room = ui.content_region_avail()[0];
                let need =
                    theme::caption_width(ui, "Shift+K") + 14.0 + ui.calc_text_size("key node")[0];
                if need > room {
                    ui.new_line();
                }
                theme::key_hint(ui, "Shift+K", "key node");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_edit::Node;
    use tags::anim_keys::distance;

    #[test]
    fn shown_numbers_round_trip_to_the_stored_key() {
        let q = angles_to_rotation([30.0, -20.0, 75.0]);
        let back = stored_value(Kind::Rotation, &shown_values(Kind::Rotation, q));
        assert!(distance(Kind::Rotation, back, q) < 1e-4, "{back:?} {q:?}");
        let t = [1.0, -2.0, 0.5, 0.0];
        assert_eq!(
            stored_value(Kind::Translation, &shown_values(Kind::Translation, t)),
            t
        );
        assert_eq!(shown_values(Kind::Scale, [1.5, 0.0, 0.0, 0.0]), [1.5]);
    }

    #[test]
    fn three_fields_fill_a_285_point_inspector() {
        // 285 pt less the window padding.
        let avail = 265.0;
        let each = field_width(avail);
        assert!(3.0 * each + 2.0 * FIELD_GAP <= avail, "{each}");
        assert!(each >= 80.0, "a translation's 0.000 fits: {each}");
        assert_eq!(field_width(60.0), 40.0, "a field never shrinks below 40");
    }

    #[test]
    fn every_shown_number_has_an_axis_name() {
        for kind in Kind::ALL {
            let shown = shown_values(kind, stored_value(kind, &[0.0; 3]));
            assert_eq!(axis_names(kind).len(), shown.len(), "{kind:?}");
            assert!(!channel_label(kind).is_empty());
        }
    }

    #[test]
    fn tools_wrap_to_the_column_one_button_at_least() {
        assert_eq!(wrap_rows(&[80.0, 90.0, 80.0, 60.0], 400.0), [0, 0, 0, 0]);
        assert_eq!(wrap_rows(&[80.0, 90.0, 80.0, 60.0], 275.0), [0, 0, 0, 1]);
        assert_eq!(wrap_rows(&[80.0, 90.0, 80.0, 60.0], 180.0), [0, 0, 1, 1]);
        assert_eq!(
            wrap_rows(&[300.0, 50.0], 100.0),
            [0, 1],
            "a wide button still takes a row"
        );
        assert!(wrap_rows(&[], 100.0).is_empty());
    }

    #[test]
    fn the_key_pill_counts_keys() {
        assert_eq!(keys_caption(0), "Unkeyed");
        assert_eq!(keys_caption(1), "1 key");
        assert_eq!(keys_caption(12), "12 keys");
    }

    #[test]
    fn a_pose_tool_keys_its_scope_in_one_step() {
        let mut doc = AnimDoc::new(
            "invented".to_owned(),
            4,
            vec![
                Node {
                    name: Some("root".into()),
                    parent: -1,
                },
                Node {
                    name: Some("arm".into()),
                    parent: 0,
                },
                Node {
                    name: Some("hand".into()),
                    parent: 1,
                },
            ],
        )
        .unwrap();
        let rest = [NodeDefault {
            parent: -1,
            rotation: [0.0, 0.0, 0.0, 1.0],
            translation: [0.0, 0.0, 2.0],
            scale: 1.0,
        }; 3];
        let cx = Context {
            channel: Kind::Rotation,
            frame: 1,
            overlay: false,
            rest: Some(&rest[..]),
        };
        let mut inspector = Inspector::default();
        inspector.key_scope(&mut doc, 1, Scope::Branch, &cx);
        assert!(
            matches!(&inspector.said, Some(Ok(_))),
            "{:?}",
            inspector.said
        );
        assert!(doc.keys(0, Kind::Translation).is_empty());
        assert_eq!(
            doc.key(2, Kind::Translation, 1).unwrap().value,
            [0.0, 0.0, 2.0, 0.0]
        );
        assert!(doc.undo());
        assert!(!doc.can_undo(), "the branch was one step");

        inspector.key_channel(&mut doc, 0, Kind::Scale, &Context { frame: 9, ..cx });
        assert!(
            matches!(&inspector.said, Some(Err(_))),
            "frame 9 is past the clip"
        );
        assert!(!doc.can_undo());
    }
}
