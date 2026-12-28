//! An editable relationship along the trailing edge of a tree.

use dear_imgui_rs::{MouseButton, Ui, WindowHoveredFlags};

use super::{RowHit, tree};
use crate::theme::{self, Paint};
use crate::ui::kit::{
    drag::{self, Cargo, Carried},
    icon::Icon,
    selection::Bounds,
    tokens as t,
};

pub(super) const GUTTER: f32 = 16.0;
const DOT: f32 = 3.0;

pub(crate) struct Links<K> {
    scope: String,
    source: Option<K>,
    rows: Vec<(K, Bounds)>,
}

impl<K: Copy + PartialEq> Links<K> {
    pub(crate) fn new(scope: String, source: Option<K>) -> Self {
        Self {
            scope,
            source,
            rows: Vec::new(),
        }
    }

    pub(crate) fn source(&self, key: K) -> bool {
        self.source == Some(key)
    }

    /// The bounds are retained even for a row outside the scroll clip.
    pub(crate) fn row(&mut self, ui: &Ui, key: K, id: &str, name: &str, hit: &RowHit) {
        if self.source.is_none() && !drag::carries(&self.scope) {
            return;
        }
        self.rows.push((key, hit.extent));
        if let Some(dot) = &hit.link {
            drag::carry(ui, dot, || Carried {
                what: Cargo::Entry {
                    of: self.scope.clone(),
                    key: id.to_owned(),
                },
                name: name.to_owned(),
                icon: Icon::Link,
                picture: None,
                count: 1,
            });
        }
    }

    pub(crate) fn draw(&self, targets: impl Fn(K) -> bool) {
        let middle = |a: Bounds| (a[0][1] + a[1][1]) * 0.5;
        let Some((_, source)) = self.rows.iter().find(|(key, _)| Some(*key) == self.source) else {
            return;
        };
        let [[left, top], [right, bottom]] = tree::viewport();
        let edge = source[1][0].min(right);
        if bottom - top < 2.0 * DOT || edge - left < GUTTER {
            return;
        }
        let source = middle(*source);
        let y = |point: f32| point.clamp(top + DOT, bottom - DOT);
        let pin = edge - 10.0;
        let spine = edge - 4.0;
        let ink = theme::ink(t::TREE_LINK);
        let dl = theme::paint();
        tree::labels(|| {
            for (_, bounds) in self.rows.iter().filter(|(k, _)| targets(*k)) {
                let other = middle(*bounds);
                if (source < top && other < top) || (source > bottom && other > bottom) {
                    continue;
                }
                dl.add_polyline(
                    vec![
                        [pin, y(source)],
                        [spine, y(source)],
                        [spine, y(other)],
                        [pin, y(other)],
                    ],
                    ink,
                )
                .thickness(1.5)
                .build();
                endpoint(&dl, pin, other, top, bottom, ink);
            }
            if (top..=bottom).contains(&source) {
                endpoint(&dl, pin, source, top, bottom, theme::ink(t::ON_SELECTED));
            } else if self.rows.iter().any(|(key, bounds)| {
                let other = middle(*bounds);
                targets(*key)
                    && if source < top {
                        other >= top
                    } else {
                        other <= bottom
                    }
            }) {
                endpoint(&dl, pin, source, top, bottom, ink);
            }
        });
    }

    /// The document validates and prepares the edit before the drop takes it.
    pub(crate) fn land<T>(
        &self,
        ui: &Ui,
        check: impl FnOnce(&str, K) -> Result<T, String>,
    ) -> Option<Result<T, String>> {
        if !drag::carries(&self.scope)
            || !ui
                .is_window_hovered_with_flags(WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM)
        {
            return None;
        }
        let [a, b] = tree::viewport();
        let target = self
            .rows
            .iter()
            .find(|(_, [min, max])| ui.is_mouse_hovering_rect(*min, *max));
        let [min, max] = target.map_or([a, b], |(_, rect)| *rect);
        let mut result = None;
        let accepted = drag::land(ui, min, max, |carried| {
            let Cargo::Entry { key, .. } = &carried.what else {
                return None;
            };
            let checked = target.map_or_else(
                || Err("Drop the link onto a level entry".to_owned()),
                |(at, _)| check(key, *at),
            );
            let feedback = checked
                .as_ref()
                .map(|_| "Link these entries".to_owned())
                .map_err(Clone::clone);
            result = Some(checked);
            Some(feedback)
        });
        if accepted.is_some()
            || (ui.is_mouse_released(MouseButton::Left) && matches!(result, Some(Err(_))))
        {
            result
        } else {
            None
        }
    }
}

fn endpoint(dl: &Paint, x: f32, y: f32, top: f32, bottom: f32, ink: [f32; 4]) {
    if y < top {
        dl.triangle(
            [x, top],
            [x - DOT, top + 2.0 * DOT],
            [x + DOT, top + 2.0 * DOT],
            ink,
        );
    } else if y > bottom {
        dl.triangle(
            [x, bottom],
            [x - DOT, bottom - 2.0 * DOT],
            [x + DOT, bottom - 2.0 * DOT],
            ink,
        );
    } else {
        dl.add_circle([x, y], DOT, ink).build();
    }
}
