//! The playback overlay sample (moved from `game-core`'s `ui_kit::animation::tests`): it needs the leaves' screens.

use crate::ui_kit::animation::Phase;
use crate::ui_kit::preview::From;
use crate::ui_kit::screens;
use crate::ui_kit::view::View;

#[test]
fn playback_overlay_samples_include_the_transport() {
    let spec = screens::sample(crate::ui_kit::screen_ids::OVERLAY).unwrap();
    let mut animated = From::Synthetic.animated_view(&spec, "playing").unwrap();
    let opacity = |view: &View| view.widget("transport.time").unwrap().alpha;
    let opening = opacity(animated.seek(Phase::In(6)));
    let rest = opacity(animated.seek(Phase::Rest));
    assert!(opening > 0 && opening < rest);
    assert_eq!(opacity(animated.seek(Phase::Out(14))), 0);
}

