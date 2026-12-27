use super::*;

fn rows() -> Vec<Item> {
    let layers = ["hills", "clouds", "moon", "stars"].map(|id| Item::Layer(id.to_owned()));
    std::iter::once(Item::Volume).chain(layers).collect()
}

fn names(picked: &Picked) -> Vec<&str> {
    picked.all().iter().map(|i| i.layer().unwrap_or("depth")).collect()
}

#[test]
fn a_run_goes_from_the_one_pressed_before_it() {
    let (rows, mut picked) = (rows(), Picked::default());
    picked.press(&rows[3], Press::One, &rows);
    picked.press(&rows[1], Press::Run, &rows);
    assert_eq!(names(&picked), ["hills", "clouds", "moon"]);
    assert_eq!(picked.lead(), Some(&rows[1]), "its numbers show");
    // The run turns about where it began, and does not grow from its end.
    picked.press(&rows[4], Press::Run, &rows);
    assert_eq!(names(&picked), ["moon", "stars"]);
}

#[test]
fn one_more_is_picked_and_let_go_of_with_command() {
    let (rows, mut picked) = (rows(), Picked::default());
    picked.press(&rows[2], Press::One, &rows);
    picked.press(&rows[0], Press::More, &rows);
    assert_eq!((names(&picked), picked.layers()), (vec!["clouds", "depth"], vec!["clouds".to_owned()]));
    picked.press(&rows[0], Press::More, &rows);
    assert_eq!((names(&picked), picked.lead()), (vec!["clouds"], Some(&rows[2])));
    picked.press(&rows[2], Press::More, &rows);
    assert!(picked.all().is_empty() && picked.lead().is_none());
}

#[test]
fn what_is_gone_from_the_sky_is_let_go_of() {
    let (rows, mut picked) = (rows(), Picked::default());
    picked.press(&rows[1], Press::One, &rows);
    picked.press(&rows[2], Press::Run, &rows);
    picked.keep(&rows[..2]);
    assert_eq!((names(&picked), picked.lead()), (vec!["hills"], Some(&rows[1])));
}

#[test]
fn each_way_a_drag_turns_has_a_name_of_its_own() {
    let names = Turns::ALL.map(Turns::name);
    assert!(names[0] != names[1] && names[1] != names[2] && names[0] != names[2]);
    assert_eq!(Turns::default(), Turns::ALL[0], "the sun, as the path in the picture does");
}
