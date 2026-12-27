use serde_json::json;

use super::*;
use crate::Key;

fn read(v: serde_json::Value) -> Result<MouthKeys, String> {
    serde_json::from_value(v).map_err(|e| e.to_string())
}

#[test]
fn the_shapes_are_in_the_order_of_their_names() {
    let names = Shape::ALL.map(Shape::name);
    assert!(names.windows(2).all(|n| n[0] < n[1]), "{names:?}");
    assert!(Shape::ALL.windows(2).all(|s| s[0] < s[1]));
    for (i, shape) in Shape::ALL.into_iter().enumerate() {
        assert_eq!(shape as usize, i);
        assert_eq!(Shape::parse(shape.name()), Some(shape));
        assert_eq!(serde_json::to_value(shape).unwrap(), json!(shape.name()));
    }
}

#[test]
fn a_file_is_read_and_written_the_same() {
    let file = json!({
        "open": {"keys": [{"at": 0.0, "value": 0.0}, {"at": 4.0, "value": 0.8, "ease": "ease_in_out"}, {"at": 9.0, "value": 0.1}]},
        "teeth": {"keys": [{"at": 9.0, "value": 0.0}, {"at": 11.0, "value": 1.0}, {"at": 13.0, "value": 0.0}]},
        "wide": 0.25,
    });
    let mouth = read(file.clone()).unwrap();
    assert_eq!(serde_json::to_value(&mouth).unwrap(), file);
    assert_eq!(mouth.end(), Some(13.0));
    assert_eq!(read(json!({})).unwrap(), MouthKeys::default());
    assert_eq!(MouthKeys::default().end(), None);
}

#[test]
fn a_wrong_name_or_weight_is_refused() {
    assert!(read(json!({"opne": 1.0})).unwrap_err().contains("opne"));
    let past = json!({"round": {"keys": [{"at": 2.0, "value": 1.5}]}});
    let said = read(past).unwrap_err();
    assert!(said.contains("round: the key at 2 is 1.5"), "{said}");
    let said = read(json!({"wide": -0.5})).unwrap_err();
    assert!(said.contains("wide is -0.5"), "{said}");
    let mut mouth = MouthKeys::default();
    assert!(mouth.set(Shape::Open, Keyed::Fixed(2.0)).is_err());
    assert!(mouth.is_empty());
}

#[test]
fn a_mouth_is_changed_in_place_and_then_checked() {
    let mut mouth = read(json!({"open": 0.25, "wide": 0.5})).unwrap();
    for (shape, weight) in &mut mouth {
        if *shape == Shape::Wide {
            *weight = Keyed::Fixed(1.5);
        }
    }
    let (open, wide) = (mouth.get(Shape::Open), mouth.get(Shape::Wide));
    assert_eq!(
        (open, wide),
        (Some(&Keyed::Fixed(0.25)), Some(&Keyed::Fixed(1.5)))
    );
    let said = mouth.check().unwrap_err().to_string();
    assert_eq!(said, "wide is 1.5: a weight is 0 to 1");
    // Amounts are written by the shapes' names.
    let mut amounts = Amounts::default();
    amounts.set(Shape::Open, 0.5);
    assert_eq!(
        serde_json::to_value(amounts).unwrap(),
        json!({"closed": 0.0, "open": 0.5, "round": 0.0, "teeth": 0.0, "wide": 0.0})
    );
}

#[test]
fn weights_past_one_are_shared_out() {
    let mouth = read(json!({"open": 1.0, "wide": 1.0})).unwrap();
    let at = mouth.weights_at(3.0);
    assert_eq!(at.get(Shape::Open), 0.5);
    assert_eq!(at.get(Shape::Wide), 0.5);
    assert_eq!(at.get(Shape::Round), 0.0);
    assert!((mouth.jaw_at(3.0, &Amounts::JAW) - 0.65).abs() < 1e-12);
    // Under one they are what they say.
    let mouth = read(json!({"round": 0.5})).unwrap();
    assert_eq!(mouth.weights_at(0.0).get(Shape::Round), 0.5);
    assert_eq!(mouth.bytes(2, &Amounts::JAW), [51, 51]);
    // Pressed lips keep the jaw shut.
    let mouth = read(json!({"closed": 1.0})).unwrap();
    assert_eq!(mouth.bytes(1, &Amounts::JAW), [0]);
}

#[test]
fn a_games_curve_comes_back_as_the_same_bytes() {
    let curve: Vec<u8> = vec![0, 0, 13, 200, 255, 254, 100, 101, 102, 103, 7, 0, 0, 0, 90];
    let mouth = MouthKeys::from_bytes(&curve, 0.0).unwrap();
    assert_eq!(
        mouth.iter().map(|(s, _)| s).collect::<Vec<_>>(),
        [Shape::Open]
    );
    assert_eq!(mouth.bytes(curve.len(), &Amounts::JAW), curve);
    // Room for error takes fewer keys and stays inside it.
    let loose = MouthKeys::from_bytes(&curve, 0.1).unwrap();
    let keys = |m: &MouthKeys| m.get(Shape::Open).unwrap().curve().unwrap().keys().len();
    assert!(keys(&loose) < keys(&mouth));
    for (was, is) in curve.iter().zip(loose.bytes(curve.len(), &Amounts::JAW)) {
        assert!(was.abs_diff(is) <= 26, "{was} {is}");
    }
    assert!(MouthKeys::from_bytes(&[], 0.0).unwrap().is_empty());
    assert_eq!(
        MouthKeys::from_bytes(&[9], 0.0)
            .unwrap()
            .bytes(1, &Amounts::JAW),
        [9]
    );
}

#[test]
fn a_face_may_open_its_jaw_by_other_amounts() {
    let mut mouth = MouthKeys::default();
    let keys = vec![Key::new(0.0, 0.0), Key::new(10.0, 1.0)];
    let weight = Keyed::Curve(Curve::new(keys).unwrap());
    mouth.set(Shape::Round, weight).unwrap();
    let mut jaw = Amounts::JAW;
    jaw.set(Shape::Round, 0.8);
    assert!((mouth.jaw_at(5.0, &jaw) - 0.4).abs() < 1e-12);
    assert!((mouth.jaw_at(5.0, &Amounts::JAW) - 0.2).abs() < 1e-12);
}
