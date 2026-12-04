//! Every registered screen's content (moved from `game-core`'s `ui_kit::content::tests`): it needs the leaves' screens.

use crate::ui_kit::content::{Finding, check, controls};
use crate::ui_kit::preview;

#[test]
fn every_registered_page_and_state_has_complete_content() {
    use crate::ui_kit::screens::{self, NAMES};

    let mut issues = Vec::new();
    for name in NAMES {
        let states = screens::live(name).expect("registered page").state_names();
        assert!(!states.is_empty(), "{name}");
        for state in states {
            for issue in audit_state(name, &state) {
                issues.push(format!("{name}/{state} {}: {issue}", issue.kind));
            }
        }
    }
    assert!(issues.is_empty(), "{}", issues.join("\n"));
}

/// Start each route from the same named state. Only the offline model is
/// driven: pages can decline probes that would use a worker or perform I/O.
fn audit_state(name: &str, state: &str) -> Vec<Finding> {
    use crate::ui_kit::{input::Input, page::Live, screens};

    let open = || -> Box<dyn Live> {
        let mut live = screens::live(name).expect("registered page");
        assert!(live.go(state), "{name}/{state}");
        live
    };
    let start = open().spec();
    let modal_rows = start.dialog.as_ref().map(|d| &d.rows);
    let row_count = modal_rows.unwrap_or(&start.rows).len();
    let mut reached = vec![None; row_count];
    for direction in [Input::Down, Input::Up] {
        let mut live = open();
        let mut visited = vec![false; row_count];
        for distance in 0..row_count {
            let spec = live.spec();
            let Some(seen) = visited.get_mut(spec.focus) else {
                break;
            };
            if spec.name != start.name || *seen {
                break;
            }
            *seen = true;
            reached[spec.focus].get_or_insert((direction, distance));
            let _ = live.audit_press(direction);
        }
    }
    let flags: Vec<_> = reached.iter().map(Option::is_some).collect();
    let mut out = controls::check_reachability(&start, &flags);
    let mut audit = |nav: Option<(Input, usize)>| {
        let go = || {
            let mut live = open();
            if let Some((direction, distance)) = nav {
                for _ in 0..distance {
                    let _ = live.audit_press(direction);
                }
            }
            live
        };
        let spec = go().spec();
        let source = preview::From::Synthetic;
        let view = source.view(&spec, state).unwrap();
        let results: Vec<_> = [
            Input::A,
            Input::B,
            Input::Up,
            Input::Down,
            Input::Left,
            Input::Right,
            Input::Start,
            Input::Back,
            Input::X,
            Input::Y,
        ]
        .into_iter()
        .filter(|&input| controls::promises_input(&spec, input))
        .filter_map(|input| go().audit_press(input).map(|handled| (input, handled)))
        .collect();
        for finding in check(&spec, &view, source.source())
            .into_iter()
            .chain(controls::check_prompt_effects(&spec, &results))
        {
            if !out.contains(&finding) {
                out.push(finding);
            }
        }
    };
    audit(None);
    for nav in reached
        .into_iter()
        .flatten()
        .filter(|(_, distance)| *distance != 0)
    {
        audit(Some(nav));
    }
    out
}

