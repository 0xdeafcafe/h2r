//! Wall time of the stages of a build, as the reports carry it
//! (docs/apps/studio/structure-import.md, "Timings").

use std::cell::RefCell;
use std::rc::Rc;

use timeline::host_clock::Instant;

/// Who hears of the stages of the builds of this thread.
type Hears = Rc<dyn Fn(&'static str)>;

thread_local! {
    static HEARS: RefCell<Option<Hears>> = const { RefCell::new(None) };
}

/// Runs `f`, telling `hears` the name of each stage of a build as it starts.
/// One with many calls is told as often.
pub fn heard<T>(hears: impl Fn(&'static str) + 'static, f: impl FnOnce() -> T) -> T {
    /// Puts back who heard before, though `f` panics.
    struct Back(Option<Hears>);
    impl Drop for Back {
        fn drop(&mut self) {
            HEARS.set(self.0.take());
        }
    }
    let _back = Back(HEARS.replace(Some(Rc::new(hears))));
    f()
}

/// Says that `stage` starts, for work that no row of a report times.
pub fn starts(stage: &'static str) {
    // Not held while it is told: what hears may build something itself.
    let hears = HEARS.with_borrow(Clone::clone);
    if let Some(hears) = hears {
        hears(stage);
    }
}

/// How long one stage of a build took.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Timing {
    /// The stage's name.
    pub stage: &'static str,
    /// Wall time, summed over the stage's calls.
    pub seconds: f32,
    /// The calls the time sums, 1 for a stage that runs once.
    pub count: u32,
}

/// Adds `seconds` and `count` to the row of `stage`, or pushes the row.
pub fn add(rows: &mut Vec<Timing>, stage: &'static str, seconds: f32, count: u32) {
    match rows.iter_mut().find(|r| r.stage == stage) {
        Some(r) => {
            r.seconds += seconds;
            r.count += count;
        }
        None => rows.push(Timing { stage, seconds, count }),
    }
}

/// Runs `f` and adds its wall time to the row of `stage`, as one call.
pub fn timed<T>(rows: &mut Vec<Timing>, stage: &'static str, f: impl FnOnce() -> T) -> T {
    timed_by(rows, stage, 1, f)
}

/// [`timed`] counting `count` calls: 0 for a call that belongs to a stage
/// another call of which is counted.
pub fn timed_by<T>(rows: &mut Vec<Timing>, stage: &'static str, count: u32, f: impl FnOnce() -> T) -> T {
    starts(stage);
    let start = Instant::now();
    let out = f();
    add(rows, stage, start.elapsed().as_secs_f32(), count);
    out
}

/// Puts a `read` row of `seconds` first, and its time in the `total` row if
/// there is one: for a caller that read the file the build took.
pub fn with_read(rows: &mut Vec<Timing>, seconds: f32) {
    if let Some(t) = rows.iter_mut().find(|r| r.stage == "total") {
        t.seconds += seconds;
    }
    rows.insert(0, Timing { stage: "read", seconds, count: 1 });
}

/// The seconds of the rows named `stages`.
pub fn sum(rows: &[Timing], stages: &[&str]) -> f32 {
    rows.iter().filter(|r| stages.contains(&r.stage)).map(|r| r.seconds).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_of_one_stage_sum_into_one_row() {
        let mut rows = Vec::new();
        let a = timed(&mut rows, "a", || 1);
        let b = timed(&mut rows, "a", || 2);
        timed_by(&mut rows, "b", 0, || ());
        assert_eq!((a, b), (1, 2));
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].stage, rows[0].count), ("a", 2));
        assert_eq!(rows[1].count, 0);
        assert!(rows.iter().all(|r| r.seconds >= 0.0));
        assert!(sum(&rows, &["a", "b"]) >= rows[0].seconds);
    }

    #[test]
    fn whoever_hears_is_told_each_stage_and_then_no_more() {
        let told = Rc::new(RefCell::new(Vec::new()));
        let into = told.clone();
        let mut rows = Vec::new();
        timed(&mut rows, "before", || ());
        heard(move |s| into.borrow_mut().push(s), || {
            timed(&mut rows, "a", || starts("b"));
            timed(&mut rows, "a", || ());
        });
        timed(&mut rows, "after", || ());
        assert_eq!(*told.borrow(), ["a", "b", "a"]);
    }

    #[test]
    fn a_total_is_at_least_its_stages_and_a_read_comes_first() {
        let started = Instant::now();
        let mut rows = Vec::new();
        timed(&mut rows, "a", || std::thread::sleep(std::time::Duration::from_millis(2)));
        timed(&mut rows, "b", || std::thread::sleep(std::time::Duration::from_millis(2)));
        add(&mut rows, "total", started.elapsed().as_secs_f32(), 1);
        let others = sum(&rows, &["a", "b"]);
        assert!(sum(&rows, &["total"]) + 1e-4 >= others);
        let total = sum(&rows, &["total"]);
        with_read(&mut rows, 0.5);
        assert_eq!(rows[0].stage, "read");
        assert!((sum(&rows, &["total"]) - total - 0.5).abs() < 1e-6);
    }
}
