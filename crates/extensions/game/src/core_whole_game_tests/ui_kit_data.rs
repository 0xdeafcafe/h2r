//! Each screen drawn from its doc (moved from `game-core`'s `ui_kit::data::tests`): it needs the leaves' screens.

use crate::ui_kit::data::{design, present, screen};
use crate::ui_kit::preview::From;
use crate::ui_kit::screens::{self, NAMES};

/// The proof the move changed nothing: each screen in each state, its doc
/// laid over the spec its Rust builds, draws the view the Rust alone
/// draws.
#[test]
fn each_state_drawn_from_its_doc_is_the_view_rust_drew() {
    let from = From::Synthetic;
    let mut diffs = Vec::new();
    for name in NAMES {
        let Some(d) = screen(name) else { continue };
        for (state, spec) in screens::raw_states(name).unwrap() {
            let rust = from.view(&spec, &state).unwrap();
            let presented = present(&spec, &d, design()).unwrap_or_else(|e| panic!("{e}"));
            let yaml = from.view(&presented, &state).unwrap();
            if yaml != rust {
                let ids: Vec<&str> = rust
                    .widgets
                    .iter()
                    .filter(|w| yaml.widget(&w.id) != Some(w))
                    .map(|w| w.id.as_str())
                    .collect();
                diffs.push(format!("{name}/{state}: {ids:?}"));
            }
        }
    }
    assert!(diffs.is_empty(), "{diffs:#?}");
}

