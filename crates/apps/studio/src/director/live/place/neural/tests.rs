use super::*;
use crate::director::live::place::{Approach, Exit, Scale};

#[test]
fn curated_preferences_are_well_formed_and_overrides_are_strict() {
    Preferences::parse(None).unwrap();
    let row = json!({"id":"fork","feature":"fork_span","target":0.8,"weight":1.});
    for bad in [
        Value::Null,
        json!([]),
        json!([row, row]),
        json!(vec![row.clone(); 33]),
        json!([["fork", "fork_span", 0.8, 1.]]),
    ] {
        assert!(Preferences::parse(Some(&bad)).is_err());
    }
    for (field, value) in [
        ("id", json!("")),
        ("id", json!("bad id")),
        ("feature", json!("slot")),
        ("target", json!(1.01)),
        ("weight", json!(0.)),
        ("weight", json!(10.1)),
        ("extra", json!(true)),
    ] {
        let mut bad = row.clone();
        bad[field] = value;
        assert!(Preferences::parse(Some(&json!([bad]))).is_err());
    }
}

#[test]
fn measured_features_follow_the_solved_routes_and_roof() {
    let layout = Layout::destination(1, Design::default());
    let ground = layout.ground().unwrap();
    let tunnel = layout.with_ground(ground.clone()).unwrap();
    let pass = Layout::destination(
        1,
        Design {
            exit: Exit::Pass,
            ..Design::default()
        },
    )
    .with_ground(ground)
    .unwrap();
    let a = features(&tunnel).unwrap();
    let b = features(&pass).unwrap();
    assert_eq!(&a[..6], &b[..6]);
    assert!(a[6] > b[6]);
    assert_eq!(a[1], 0.);
    assert_eq!(a[2], 23. / 48.);
    assert!(a[4] > 0. && a[5] > 0.);
    let shore = Layout::destination(
        1,
        Design {
            kind: Kind::Shore,
            ..Design::default()
        },
    )
    .solve()
    .unwrap();
    let shore_relief = features(&shore).unwrap()[4];
    assert!(a[4] < 1. && shore_relief < 1.);
    assert_ne!(
        a[4], shore_relief,
        "freight and shore need distinct rim relief"
    );
    let wide = Layout::destination(
        1,
        Design {
            approach: Approach::Switchback,
            scale: Scale::Wide,
            ..Design::default()
        },
    )
    .solve()
    .unwrap();
    let c = features(&wide).unwrap();
    assert!(c[0] > a[0] && c[1] > a[1] && c[2] > a[2]);
    assert_ne!(a[3], c[3]);
}

#[test]
fn training_replays_and_the_held_out_family_cannot_change_weights() {
    let mut rows = Vec::new();
    for kind in [Kind::Freight, Kind::Landing] {
        for approach in [Approach::Split, Approach::Switchback] {
            let layout = Layout::destination(
                2,
                Design {
                    kind,
                    approach,
                    ..Design::default()
                },
            );
            rows.push(Candidate::new(&layout, &layout.solve().unwrap()).unwrap());
        }
    }
    let fit = |candidates, target: f64| {
        let prefs = json!([{"id":"bend","feature":"road_bend","target":target,"weight":1.}]);
        train(candidates, Preferences::parse(Some(&prefs)).unwrap()).unwrap()
    };
    let report = fit(rows.clone(), 1.);
    assert_eq!(report, fit(rows.clone(), 1.));
    let metrics = &report["metrics"];
    assert_eq!(metrics["train"]["pairs"], 1);
    assert_eq!(metrics["held_out"]["pairs"], 1);
    assert_eq!(metrics["held_out"]["correct"], 1);
    assert_eq!(metrics["cross"]["pairs"], 2);
    assert_eq!(metrics["cross"]["correct"], 2);
    assert_eq!(metrics["slots"][0]["winner_regret"], 0.);
    assert!(
        metrics["train"]["log_loss"].as_f64().unwrap()
            < metrics["initial_train"]["log_loss"].as_f64().unwrap()
    );
    let reversed = fit(rows.clone(), 0.);
    assert_ne!(
        report["ranking"][0]["design"]["approach"],
        reversed["ranking"][0]["design"]["approach"]
    );
    // Duplicates remain visible in the ranking without changing either
    // the learned model or the weight of an evaluation pair.
    rows.push(rows[0].clone());
    rows.push(rows[2].clone());
    let bigger = fit(rows.clone(), 1.);
    assert_eq!(bigger["ranking"].as_array().unwrap().len(), 6);
    assert_eq!(bigger["metrics"]["train_candidates"], 3);
    assert_eq!(bigger["metrics"]["held_out_candidates"], 3);
    assert_eq!(bigger["metrics"]["train_unique"], 2);
    assert_eq!(bigger["metrics"]["held_out_unique"], 2);
    for key in ["train", "held_out", "cross", "slots"] {
        assert_eq!(metrics[key], bigger["metrics"][key]);
    }
    assert_eq!(report["model"], bigger["model"]);

    // A feature vector shared between families counts once in each.
    // Its tied cross comparison supplies no label.
    let mut shared = rows[0].clone();
    shared.design.kind = Kind::Landing;
    rows.push(shared.clone());
    rows.push(shared);
    let overlap = fit(rows, 1.);
    assert_eq!(overlap["metrics"]["overlap"], 1);
    assert_eq!(overlap["metrics"]["slots"][0]["overlap"], 1);
    assert_eq!(overlap["metrics"]["held_out_unique"], 3);
    assert_eq!(overlap["metrics"]["held_out"]["pairs"], 2);
    assert_eq!(overlap["metrics"]["cross"]["pairs"], 3);
    assert_eq!(overlap["model"], report["model"]);

    let wire = serde_json::to_string(&report["model"]).unwrap();
    let mut exported: Value = serde_json::from_str(&wire).unwrap();
    let model = Model::parse(&exported).unwrap();
    assert_eq!(model, Model::parse(&report["model"]).unwrap());
    for row in report["ranking"].as_array().unwrap() {
        let x = serde_json::from_value(row["features"].clone()).unwrap();
        assert_eq!(json!(model.score(x)), row["score"]);
    }
    assert_eq!(exported["normalization"]["max"][4], 96.);
    exported["normalization"]["max"][4] = json!(48.);
    assert!(Model::parse(&exported).is_err());
}
