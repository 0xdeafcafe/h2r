use super::*;
use std::collections::BTreeSet;

fn shared_port(a: &Place, b: &Place) {
    let col = (a.exit[0] / 32.) as i32;
    let edge = |p: &Place, c: i32, r: i32| -> Vec<f32> {
        let patch = p.patches.iter().find(|p| p.at == [c, r]).unwrap();
        (0..65)
            .map(|j| patch.z(if c == col { 0 } else { 64 }, j))
            .collect()
    };
    for row in -3..3 {
        assert_eq!(edge(a, col - 1, row), edge(b, col, row));
    }
}

#[test]
fn revising_a_destination_keeps_the_port_but_changes_both_approaches_and_the_landmark() {
    let origin = canyon().unwrap();
    let initial = build(1, &Design::default()).unwrap();
    let choice = Design {
        kind: Kind::Shore,
        side: Side::South,
        approach: Approach::Switchback,
        scale: Scale::Wide,
        exit: Exit::Pass,
    };
    let replacement = build(1, &choice).unwrap();
    shared_port(&origin, &initial);
    shared_port(&origin, &replacement);
    assert_eq!(initial.entry, replacement.entry);
    assert_eq!(initial.exit, replacement.exit);
    assert_ne!(initial.waypoints[10], replacement.waypoints[10]);
    assert_ne!(
        initial.report["alternative"][10],
        replacement.report["alternative"][10]
    );
    assert_ne!(initial.deck, replacement.deck);
    assert!(initial.instances.iter().any(|i| i.id.contains(".freight:")));
    assert!(
        replacement
            .instances
            .iter()
            .any(|i| i.id.contains(".pier:"))
    );
    assert!(
        initial
            .instances
            .iter()
            .filter(|i| i.id.contains(".cut."))
            .count()
            > replacement
                .instances
                .iter()
                .filter(|i| i.id.contains(".cut."))
                .count()
    );

    let mut previous = replacement;
    let mut cells = origin.patches.iter().map(|p| p.at).collect::<BTreeSet<_>>();
    let mut ids = origin
        .instances
        .iter()
        .map(|i| i.id.clone())
        .collect::<BTreeSet<_>>();
    for index in 1..=MAX_INDEX {
        if index > 1 {
            let next = build(
                index,
                &Design {
                    kind: Kind::Landing,
                    ..Design::default()
                },
            )
            .unwrap();
            shared_port(&previous, &next);
            previous = next;
        }
        assert_eq!(previous.gate.is_empty(), index == MAX_INDEX);
        assert_eq!(previous.arrivals.len(), 4);
        assert_eq!(previous.to_deck.first(), Some(&previous.yard));
        assert_eq!(previous.to_deck.last(), Some(&previous.deck));
        assert!(previous.patches.iter().all(|p| cells.insert(p.at)));
        assert!(previous.instances.iter().all(|i| ids.insert(i.id.clone())));
    }
    assert_eq!(cells.len(), 240);
    assert!(ids.len() <= 1024);
}

#[test]
fn only_reviewed_choices_and_reserved_slots_are_available() {
    for bad in [
        json!({"height":20}),
        json!({"kind":"unknown"}),
        json!({"side":[1,2]}),
        json!({"exit":"none"}),
    ] {
        assert!(serde_json::from_value::<Design>(bad).is_err());
    }
    let design: Design = serde_json::from_value(json!({})).unwrap();
    assert_eq!(design, Design::default());
    assert!(build(0, &design).is_err());
    assert!(build(MAX_INDEX + 1, &design).is_err());
}

#[test]
fn invalid_ground_and_obstructed_gates_are_rejected_before_publication() {
    let mut place = build(1, &Design::default()).unwrap();
    let alternative: Vec<Point> =
        serde_json::from_value(place.report["alternative"].clone()).unwrap();
    let height = &mut place.patches[0].heights[64];
    *height += 1;
    assert!(
        check::verify(&place, &alternative)
            .unwrap_err()
            .contains("seam")
    );
    place.patches[0].heights[64] -= 1;
    place.gate.clear();
    assert!(
        check::verify(&place, &alternative)
            .unwrap_err()
            .contains("blocked route")
    );
}
