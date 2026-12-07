use super::*;

#[test]
fn each_tick_draws_as_its_shape() {
    let got: Vec<&str> = shapes(&[0, 40, 128, 255]).into_iter().map(Shape::name).collect();
    assert_eq!(got, ["closed", "narrow", "mid", "open"]);
}

#[test]
fn a_clip_is_a_wave_of_the_same_samples() {
    let clip = Clip { rate: 22050, channels: 2, pcm: vec![1i16, -1, 2, -2].into() };
    let w = wave_of(&clip);
    assert_eq!((w.rate, w.channels, w.frames()), (22050, 2, 2));
    assert_eq!(w.pcm, [1, -1, 2, -2]);
}
