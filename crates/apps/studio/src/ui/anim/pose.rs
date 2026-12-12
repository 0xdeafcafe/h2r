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

const LABEL: f32 = 108.0;

/// What the inspector needs to know about the document beyond its keys.
pub(super) struct Context<'a> {
    pub frame: usize,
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

fn from_caption(from: ValueFrom) -> &'static str {
    match from {
        ValueFrom::Keys => "keys",
        ValueFrom::Identity => "adds nothing",
        ValueFrom::Rest => "model rest",
        ValueFrom::NoModel => "no model",
    }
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

    /// The selected node's channels and the pose tools. The channel whose
    /// label was clicked, for the gizmo and the timeline to follow.
    pub fn draw(&mut self, ui: &Ui, doc: &mut AnimDoc, node: usize, cx: &Context) -> Option<Kind> {
        if node >= doc.nodes().len() {
            return None;
        }
        let mut picked = None;
        let nodes = doc.nodes();
        let parent = parent_of(nodes, node).map_or("root".to_owned(), |p| node_label(nodes, p));
        theme::section(
            ui,
            format!(
                "{} · frame {} · under {parent}",
                node_label(nodes, node),
                cx.frame
            ),
        );
        if cx.overlay {
            ui.text_disabled("Overlay: values are added over the base");
        } else if cx.rest.is_none() {
            ui.text_disabled("No model uses this graph: unkeyed channels show identity");
        }

        let dragging = ui.is_mouse_down(MouseButton::Left);
        for kind in Kind::ALL {
            let (value, from) =
                channel_value(doc, node, kind, cx.frame as f32, cx.overlay, cx.rest);
            let here = doc.key(node, kind, cx.frame).is_some();
            ui.align_text_to_frame_padding();
            let label = match kind {
                Kind::Rotation => "Rotation",
                Kind::Translation => "Translation",
                Kind::Scale => "Scale",
            };
            if controls::ghost(ui, label, &format!("anim-pose-pick-{}", kind.name())) {
                picked = Some(kind);
            }
            ui.same_line_with_pos(LABEL);
            let mut shown = shown_values(kind, value);
            let room = ui.content_region_avail()[0] - 150.0;
            let field_w = (room / 3.0).clamp(48.0, 96.0);
            let mut changed = false;
            for (axis, v) in shown.iter_mut().enumerate() {
                if axis > 0 {
                    ui.same_line();
                }
                let (speed, decimals) = match kind {
                    Kind::Rotation => (0.5, 1),
                    Kind::Translation => (0.005, 3),
                    Kind::Scale => (0.005, 3),
                };
                let id = format!("##anim-pose-{}-{axis}", kind.name());
                changed |= theme::number_f32(ui, &id, v, field_w, speed, decimals);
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
            ui.same_line();
            if here {
                ui.text_colored(theme::WIDGET_FOCUS, "\u{25c6}");
                ui.same_line();
                if controls::ghost(ui, "Remove", &format!("anim-pose-remove-{}", kind.name())) {
                    let span = tracks(doc, Some(&[node][..]), &[kind]);
                    self.said = Some(
                        edit_range(doc, &span, cx.frame, cx.frame, RangeEdit::Delete).map(|_| {
                            format!("Removed the {} key at frame {}", kind.name(), cx.frame)
                        }),
                    );
                }
            } else {
                ui.text_disabled("\u{25c7}");
                ui.same_line();
                if controls::ghost(ui, "Key", &format!("anim-pose-key-{}", kind.name())) {
                    self.key_channel(doc, node, kind, cx);
                    picked = Some(kind);
                }
            }
            ui.same_line();
            ui.text_disabled(from_caption(from));
        }
        if !dragging {
            self.drag = None;
        }

        for (scope, text, tip) in [
            (Scope::Node, "Key node", "anim-pose-key-node"),
            (Scope::Branch, "Key branch", "anim-pose-key-branch"),
            (Scope::Pose, "Key pose", "anim-pose-key-all"),
        ] {
            if controls::action(ui, text, tip) {
                self.key_scope(doc, node, scope, cx);
            }
            ui.same_line();
        }
        if controls::action(ui, "Copy pose", "anim-pose-copy") {
            let all: Vec<usize> = (0..doc.nodes().len()).collect();
            let copied = copy_pose(doc, cx.frame, &all);
            self.said = Some(Ok(format!(
                "Copied {} keyed channels at frame {}",
                copied.len(),
                cx.frame
            )));
            self.clipboard = Some((cx.frame, copied));
        }
        ui.same_line();
        let can_paste = self.clipboard.as_ref().is_some_and(|(_, v)| !v.is_empty());
        let disabled = ui.begin_disabled_with_cond(!can_paste);
        if controls::action(ui, "Paste pose", "anim-pose-paste")
            && let Some((from, values)) = &self.clipboard
        {
            let from = *from;
            self.said =
                Some(key_values(doc, cx.frame, values).map(|n| {
                    format!("Pasted frame {from}'s pose at frame {}: {n} keys", cx.frame)
                }));
        }
        drop(disabled);
        ui.same_line();
        let keyed = Kind::ALL.iter().any(|&k| !doc.keys(node, k).is_empty());
        let disabled = ui.begin_disabled_with_cond(!keyed);
        if controls::ghost(ui, "Clear node", "anim-pose-clear") {
            let span = tracks(doc, Some(&[node][..]), &Kind::ALL);
            let last = doc.frames().saturating_sub(1);
            self.said = Some(
                edit_range(doc, &span, 0, last, RangeEdit::Delete)
                    .map(|n| format!("Cleared {n} keys of {}", node_label(doc.nodes(), node))),
            );
        }
        drop(disabled);
        match &self.said {
            Some(Ok(text)) => ui.text_disabled(text),
            Some(Err(e)) => ui.text_colored(theme::WARN, e),
            None => ui.text_disabled("K keys the channel at the head · Shift+K keys the node"),
        }
        picked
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
