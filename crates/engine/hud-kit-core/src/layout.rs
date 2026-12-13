//! Translate authored HUD fields as groups. Widget art, registrations,
//! bindings, relative edits and per-mode visibility come from the source.
//! Runtime and Studio compile the same translated model.

use crate::{Anchor, Hud, Origin};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::LazyLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub sensor: [i16; 2],
    pub split_sensor: [i16; 2],
    pub pogo_offset: [i16; 2],
    pub score_offset: [i16; 2],
}

static PROFILES: LazyLock<BTreeMap<String, Profile>> = LazyLock::new(|| {
    serde_yaml_ng::from_str(include_str!("../../../../content/modes/hud-layouts.yaml"))
        .expect("valid bundled HUD layouts")
});

impl Profile {
    pub fn named(id: &str) -> Option<Self> {
        PROFILES.get(id).copied()
    }

    /// Use the actual loaded map's sensor placements when available.
    /// Positions in the model are relative to the original safe frame.
    pub fn adapt(&self, source: &Hud) -> Hud {
        let mut result = source.clone();
        for e in &mut result.elements {
            if e.kind.is_channel() {
                continue;
            }
            let place = &mut e.at;
            let shift = |xy: &mut (i16, i16), split: bool| {
                let [dx, dy] = match place.anchor {
                    Anchor::BottomLeft => {
                        let ([x, y], [u, v]) = if split {
                            (self.split_sensor, [31, -31])
                        } else {
                            (self.sensor, [41, -42])
                        };
                        [x.saturating_sub(u), y.saturating_sub(v)]
                    }
                    Anchor::BottomRight => self.score_offset,
                    Anchor::TopRight => self.pogo_offset,
                    Anchor::TopLeft | Anchor::Centre => return,
                };
                xy.0 = xy.0.saturating_add(dx);
                xy.1 = xy.1.saturating_add(dy);
            };
            if place.origin == Origin::Anchor {
                shift(&mut place.full, false);
            }
            if place.split_origin.unwrap_or(place.origin) == Origin::Anchor {
                for pair in [&mut place.half, &mut place.quarter].into_iter().flatten() {
                    shift(pair, true);
                }
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views;

    #[test]
    fn native_frame_preserves_every_widget_and_translations_leave_channels_alone() {
        let neutral = Profile {
            sensor: [41, -42],
            split_sensor: [31, -31],
            pogo_offset: [0; 2],
            score_offset: [0; 2],
        };
        assert!(PROFILES.values().any(|p| *p == neutral));
        assert!(Profile::named("invalid").is_none());
        for view in views::all() {
            let hud = view.hud();
            assert_eq!(neutral.adapt(&hud), hud);
            for layout in PROFILES.values() {
                let mapped = layout.adapt(&hud);
                for (from, to) in hud.elements.iter().zip(&mapped.elements) {
                    if from.kind.is_channel() {
                        assert_eq!(from, to);
                    }
                    assert_eq!(from.at.half.is_some(), to.at.half.is_some());
                    assert_eq!(from.at.quarter.is_some(), to.at.quarter.is_some());
                }
            }
        }
    }

    #[test]
    fn sensor_fields_keep_their_authored_spacing_and_edits() {
        let mut hud = views::superbounce_readout::hud();
        let layout = Profile {
            sensor: [53, -39],
            split_sensor: [22, -31],
            pogo_offset: [0, 30],
            score_offset: [0, -4],
        };
        for e in &mut hud.elements {
            if e.at.anchor == Anchor::BottomLeft && !e.kind.is_channel() {
                e.at.full.0 += 3;
                e.at.half = Some((13, 7));
            }
        }
        let mapped = layout.adapt(&hud);
        let mut fields = 0;
        for e in &hud.elements {
            if e.at.anchor == Anchor::BottomLeft && !e.kind.is_channel() {
                fields += 1;
                let at = mapped.element(e.id).unwrap().at;
                assert_eq!(at.full, (e.at.full.0 + 12, e.at.full.1 + 3));
                assert_eq!(at.half, Some((4, 7)));
            }
        }
        assert!(fields > 9);
    }
}
