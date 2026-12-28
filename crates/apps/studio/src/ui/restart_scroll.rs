//! Scrolling children restore without changing the window or widget focus.

use std::{cell::RefCell, collections::BTreeMap};

use dear_imgui_rs::Ui;

const SCROLL_LIMIT: usize = 1024;

pub(super) fn begin(scope: String, scroll: Scrolls) {
    ACTIVE.with_borrow_mut(|active| *active = Some((scope, scroll)));
}

pub(super) fn end() -> Option<Scrolls> {
    ACTIVE.take().map(|(_, scroll)| scroll)
}

#[derive(Default)]
pub(super) struct Scrolls {
    kept: BTreeMap<String, [f32; 2]>,
    pending: BTreeMap<String, u8>,
    dropped: Vec<String>,
}

impl Scrolls {
    pub(super) fn snapshot(&self) -> BTreeMap<String, [f32; 2]> {
        self.kept.clone()
    }

    pub(super) fn take_dropped(&mut self) -> Vec<String> {
        std::mem::take(&mut self.dropped)
    }

    pub(super) fn cancel(&mut self) {
        self.pending.clear();
    }

    pub(super) fn restore(values: BTreeMap<String, [f32; 2]>) -> Self {
        let kept: BTreeMap<_, _> = values
            .into_iter()
            .filter(|(key, pos)| {
                key.len() <= 4096 && pos.iter().all(|v| v.is_finite() && *v >= 0.0)
            })
            .take(SCROLL_LIMIT)
            .collect();
        let pending = kept.keys().cloned().map(|key| (key, 0)).collect();
        Self {
            kept,
            pending,
            dropped: Vec::new(),
        }
    }

    /// Wait for ImGui to measure the new child. A set scroll takes effect
    /// before the next draw, so its kept value must survive the setter frame.
    fn draw(&mut self, key: String, current: [f32; 2], max: [f32; 2]) -> Scroll {
        if let Some(attempt) = self.pending.get_mut(&key) {
            let target = self.kept[&key];
            if target == current {
                self.pending.remove(&key);
                return Scroll::Done;
            }
            if *attempt < 3 {
                *attempt += 1;
                return if target.into_iter().zip(max).all(|(v, m)| v <= m) {
                    Scroll::Apply(target)
                } else {
                    Scroll::Measure
                };
            }
            self.pending.remove(&key);
            self.dropped.push(key.clone());
        }
        if current == [0.0; 2] {
            self.kept.remove(&key);
        } else if self.kept.len() < SCROLL_LIMIT || self.kept.contains_key(&key) {
            self.kept.insert(key, current);
        }
        Scroll::Done
    }
}

#[derive(Debug, PartialEq)]
enum Scroll {
    Done,
    Measure,
    Apply([f32; 2]),
}

thread_local! {
    static ACTIVE: RefCell<Option<(String, Scrolls)>> = const { RefCell::new(None) };
}

/// Called inside a scrolling child. ImGui derives the ID from the child
/// label and its parent's stable ID stack. The page key disambiguates
/// children whose labels are reused across documents.
pub(super) fn scroll(ui: &Ui) {
    ACTIVE.with_borrow_mut(|active| {
        let Some((scope, scroll)) = active else {
            return;
        };
        let id = ui.get_id("##restart-scroll").raw();
        let key = format!("{scope}:{id:08x}");
        match scroll.draw(
            key,
            [ui.scroll_x(), ui.scroll_y()],
            [ui.scroll_max_x(), ui.scroll_max_y()],
        ) {
            Scroll::Done => {}
            Scroll::Measure => crate::perf::keep_drawing("restore scroll"),
            Scroll::Apply([x, y]) => {
                ui.set_scroll_x(x);
                ui.set_scroll_y(y);
                crate::perf::keep_drawing("restore scroll");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_scroll_until_the_child_measures_and_applies_it() {
        let key = "tag:weap:a:field-list".to_owned();
        let mut scroll = Scrolls::restore(BTreeMap::from([(key.clone(), [4.0, 60.0])]));
        assert_eq!(
            scroll.draw(key.clone(), [0.0; 2], [0.0; 2]),
            Scroll::Measure
        );
        assert_eq!(scroll.kept[&key], [4.0, 60.0]);
        assert_eq!(
            scroll.draw(key.clone(), [0.0; 2], [20.0, 80.0]),
            Scroll::Apply([4.0, 60.0])
        );
        assert_eq!(
            scroll.draw(key.clone(), [4.0, 60.0], [20.0, 80.0]),
            Scroll::Done
        );
        assert_eq!(
            scroll.draw(key.clone(), [0.0; 2], [20.0, 80.0]),
            Scroll::Done
        );
        assert!(!scroll.kept.contains_key(&key));
    }

    #[test]
    fn a_scroll_for_a_shorter_pane_is_reported_once_and_dropped() {
        let key = "history:list".to_owned();
        let mut scroll = Scrolls::restore(BTreeMap::from([(key.clone(), [0.0, 60.0])]));
        for _ in 0..3 {
            assert_eq!(
                scroll.draw(key.clone(), [0.0; 2], [0.0, 20.0]),
                Scroll::Measure
            );
        }
        for _ in 0..2 {
            assert_eq!(
                scroll.draw(key.clone(), [0.0; 2], [0.0, 20.0]),
                Scroll::Done
            );
        }
        assert_eq!(scroll.dropped, [key.clone()]);
        assert!(!scroll.kept.contains_key(&key));
    }
}
