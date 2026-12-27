use super::*;

#[test]
fn each_tick_draws_as_its_shape() {
    let got: Vec<&str> = shapes(&[0, 40, 128, 255]).into_iter().map(Shape::name).collect();
    assert_eq!(got, ["closed", "narrow", "mid", "open"]);
}
