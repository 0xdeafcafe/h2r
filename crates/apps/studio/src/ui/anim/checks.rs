//! The Animation window's checks: `anim.check`'s measures (codec
//! quantisation per node, the loop seam, named feet under the ground) run
//! on the open document, the worst first, each row a jump to its node and
//! frame. A result goes stale when the keys change after it.

use anim_edit::{Check, NodeCheck};
use dear_imgui_rs::Ui;

use crate::app::anim::{AnimError, node_label};
use crate::theme;
use crate::ui::controls;

/// A seam or quantisation error under these does not show as a problem:
/// a tenth of a degree, a thousandth of a unit and of scale (the default
/// key tolerance of `anim.read`).
const DEGREES: f32 = 0.1;
const UNITS: f32 = 0.001;

/// How many rows a list shows.
const SHOWN: usize = 6;

/// A row to jump to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Jump {
    pub node: usize,
    pub frame: Option<usize>,
}

#[derive(Default)]
pub(super) struct Checks {
    /// The document checked, its revision then, and the answer.
    result: Option<(u64, u64, Result<Check, AnimError>)>,
}

/// One measured node: its index and the error in degrees, units, scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Measure {
    pub node: usize,
    pub degrees: f32,
    pub units: f32,
    pub scale: f32,
}

impl Measure {
    fn of(n: &NodeCheck) -> Self {
        Self {
            node: n.node,
            degrees: n.rotation.to_degrees(),
            units: n.translation,
            scale: n.scale,
        }
    }

    fn over(&self) -> bool {
        self.degrees > DEGREES || self.units > UNITS || self.scale > UNITS
    }

    fn text(&self) -> String {
        format!(
            "{:.3}° · {:.4} u · {:.4} s",
            self.degrees, self.units, self.scale
        )
    }
}

/// The measures over the thresholds, the worst first (by degrees, then
/// units, then scale).
pub(super) fn worst(nodes: &[NodeCheck]) -> Vec<Measure> {
    let mut out: Vec<Measure> = nodes
        .iter()
        .map(Measure::of)
        .filter(Measure::over)
        .collect();
    out.sort_by(|a, b| {
        b.degrees
            .total_cmp(&a.degrees)
            .then(b.units.total_cmp(&a.units))
            .then(b.scale.total_cmp(&a.scale))
    });
    out
}

impl Checks {
    /// Forget a result for another document.
    pub fn keep_for(&mut self, doc: u64) {
        if self.result.as_ref().is_some_and(|r| r.0 != doc) {
            self.result = None;
        }
    }

    pub fn set(&mut self, doc: u64, revision: u64, check: Result<Check, AnimError>) {
        self.result = Some((doc, revision, check));
    }

    /// The section: Run, then the result. Whether Run was asked for, and
    /// a row clicked.
    pub fn draw(
        &mut self,
        ui: &Ui,
        nodes: &[anim_edit::Node],
        revision: u64,
        looping: bool,
    ) -> (bool, Option<Jump>) {
        theme::section(ui, "Checks");
        let run = controls::action(ui, "Run checks", "anim-checks-run");
        let mut jump = None;
        let Some((_, at, result)) = &self.result else {
            ui.same_line();
            ui.text_disabled("Codec quantisation, the loop seam and feet under the ground");
            return (run, None);
        };
        if *at != revision {
            ui.same_line();
            ui.text_colored(theme::WARN, "The keys changed since this check");
        }
        let check = match result {
            Ok(check) => check,
            Err(e) => {
                ui.text_colored(theme::WARN, e.to_string());
                return (run, None);
            }
        };
        let mut row = |ui: &Ui, id: String, text: String, to: Jump| {
            if ui.selectable(format!("{text}##{id}")) {
                jump = Some(to);
            }
        };

        let quantised = worst(&check.nodes);
        if quantised.is_empty() {
            ui.text_colored(theme::OK, "Codec: every node within 0.1° and 0.001");
        } else {
            ui.text_colored(
                theme::WARN,
                format!("Codec: {} nodes lose detail", quantised.len()),
            );
            for m in quantised.iter().take(SHOWN) {
                let text = format!("{} · {}", node_label(nodes, m.node), m.text());
                row(
                    ui,
                    format!("anim-check-q-{}", m.node),
                    text,
                    Jump {
                        node: m.node,
                        frame: None,
                    },
                );
            }
        }

        let seam = worst(&check.loop_seam);
        match (seam.is_empty(), looping) {
            (true, _) => ui.text_colored(theme::OK, "Loop seam: the first and last frames meet"),
            (false, true) => ui.text_colored(
                theme::WARN,
                format!(
                    "Loop seam: {} nodes jump between the last and first frames",
                    seam.len()
                ),
            ),
            (false, false) => ui.text_disabled(format!(
                "Loop seam: {} nodes differ end to start (matters only when it loops)",
                seam.len()
            )),
        }
        for m in seam.iter().take(SHOWN) {
            let text = format!("{} · {}", node_label(nodes, m.node), m.text());
            row(
                ui,
                format!("anim-check-seam-{}", m.node),
                text,
                Jump {
                    node: m.node,
                    frame: Some(0),
                },
            );
        }

        if !check.feet_checked {
            ui.text_disabled("Feet: no model, or no node named foot");
        } else if check.feet_below_ground.is_empty() {
            ui.text_colored(theme::OK, "Feet: none under the ground");
        } else {
            ui.text_colored(
                theme::WARN,
                format!(
                    "Feet: under the ground on {} frames",
                    check.feet_below_ground.len()
                ),
            );
            for c in check.feet_below_ground.iter().take(SHOWN) {
                let text = format!(
                    "{} · frame {} · z {:.3}",
                    node_label(nodes, c.node),
                    c.frame,
                    c.z
                );
                row(
                    ui,
                    format!("anim-check-foot-{}-{}", c.node, c.frame),
                    text,
                    Jump {
                        node: c.node,
                        frame: Some(c.frame),
                    },
                );
            }
        }
        (run, jump)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measure(node: usize, rotation_degrees: f32, translation: f32) -> NodeCheck {
        NodeCheck {
            node,
            rotation: rotation_degrees.to_radians(),
            translation,
            scale: 0.0,
        }
    }

    #[test]
    fn the_worst_nodes_come_first_and_small_errors_drop() {
        let nodes = [
            measure(0, 0.01, 0.0),
            measure(1, 2.0, 0.0),
            measure(2, 0.0, 0.5),
            measure(3, 5.0, 0.0),
        ];
        let rows: Vec<_> = worst(&nodes).iter().map(|m| m.node).collect();
        assert_eq!(rows, [3, 1, 2]);
        assert!((worst(&nodes)[0].degrees - 5.0).abs() < 1e-4);
    }

    #[test]
    fn a_result_is_forgotten_for_another_document() {
        let mut checks = Checks::default();
        checks.set(1, 0, Err(AnimError::Refused("invented".to_owned())));
        checks.keep_for(1);
        assert!(checks.result.is_some());
        checks.keep_for(2);
        assert!(checks.result.is_none());
    }
}
