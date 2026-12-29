//! How far a build of a map is, in words (docs/apps/studio/editor-scenario.md,
//! "New maps"): the stages of the build, as `content_kit::stage::timing` names
//! them, and those only a starter map has.

use std::cell::Cell;

use content_kit::stage::timing;

/// Reading the ground's materials and the base map.
pub(crate) const DISC: &str = "disc";
/// Drawing the map's own sky, and cutting its pieces.
pub(crate) const SKY: &str = "sky";
/// Laying the clouds with depth, and what falls.
pub(crate) const CLOUDS: &str = "clouds";
/// Placing the spawns and what the pieces bring.
pub(crate) const PLACE: &str = "placements";

/// The steps of a build in order: what each is called, and its stages.
const STEPS: [(&str, &[&str]); 9] = [
    ("Drawing its sky", &[SKY]),
    ("Reading its ground from the disc", &[DISC]),
    ("Shaping what is drawn", &["gather", "faces"]),
    ("Making it solid", &["placed", "collision", "compile", "place", "finish"]),
    ("Lighting it", &["bitmaps", "dress", "light", "render", "structure"]),
    ("Taking the tags it needs", &["closure"]),
    ("Putting the map together", &["pack"]),
    ("Laying its clouds", &[CLOUDS]),
    ("Placing the spawns", &[PLACE]),
];

/// Runs `build`, telling `says` the step it is at, how many are done and of
/// how many. A step is told once, and none after a later one.
pub fn watched<T>(says: impl Fn(&str, usize, usize) + 'static, build: impl FnOnce() -> T) -> T {
    let reached = Cell::new(0);
    let hears = move |stage: &'static str| {
        let step = STEPS.iter().position(|(_, stages)| stages.contains(&stage));
        if let Some(step) = step.filter(|step| *step >= reached.get()) {
            reached.set(step + 1);
            says(STEPS[step].0, step, STEPS.len());
        }
    };
    timing::heard(hears, build)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    #[test]
    fn a_step_is_told_once_and_none_goes_back() {
        let told = Rc::new(RefCell::new(Vec::new()));
        let into = told.clone();
        let says = move |what: &str, done, of| into.borrow_mut().push((what.to_owned(), done, of));
        watched(says, || {
            for stage in [DISC, DISC, "gather", "faces", "collision", "faces", "nothing known", "pack", "dress"] {
                timing::starts(stage);
            }
        });
        let of = STEPS.len();
        let want = [
            ("Reading its ground from the disc", 1),
            ("Shaping what is drawn", 2),
            ("Making it solid", 3),
            ("Putting the map together", 6),
        ];
        assert_eq!(*told.borrow(), want.map(|(what, done)| (what.to_owned(), done, of)));
    }
}
