use super::*;

fn runs(key: &str, kind: Kind, share: Option<f32>) -> Runs {
    Runs { key: key.into(), kind, share }
}

/// A person who went to another window as the job began.
struct Desk {
    notices: Notices,
    now: Instant,
}

impl Desk {
    fn away() -> Self {
        let mut notices = Notices::default();
        notices.front(false);
        Self { notices, now: Instant::now() }
    }

    fn after(&mut self, s: u64, runs: &[Runs], end: Option<End>) -> Turn {
        self.now += Duration::from_secs(s);
        self.notices.turn(self.now, runs.to_vec(), |_| end)
    }

    /// `kind` runs for `s` seconds and ends.
    fn job(&mut self, kind: Kind, s: u64, end: Option<End>) -> Turn {
        self.after(0, &[runs("job:1", kind, None)], None);
        self.after(s, &[], end)
    }
}

#[test]
fn a_long_job_that_ends_while_somebody_is_away_is_told_once() {
    let mut desk = Desk::away();
    let turn = desk.job(Kind::Bake, 40, Some(End::Done));
    assert_eq!(turn.show, [("job:1".to_owned(), Kind::Bake.notice(End::Done))]);
    assert_eq!(turn.note, None, "nobody is there to read it");
    assert!(desk.after(1, &[], Some(End::Done)).show.is_empty());
    desk.notices.front(true);
    assert_eq!(desk.after(1, &[], None).note.as_deref(), Some("The light is done"));
    assert_eq!(desk.after(1, &[], None).note, None, "the note is said once");
}

#[test]
fn nothing_is_told_of_a_short_job_a_stopped_one_or_to_somebody_who_looks() {
    let mut desk = Desk::away();
    assert_eq!(desk.job(Kind::Build, 3, Some(End::Failed)).show, []);
    assert_eq!(desk.job(Kind::Build, 40, None).show, [], "it was stopped");
    desk.notices.front(true);
    let turn = desk.job(Kind::Build, 40, Some(End::Done));
    assert_eq!((turn.show, turn.note), (vec![], None));
}

#[test]
fn a_kind_that_is_off_is_not_told_and_the_rest_are() {
    let mut desk = Desk::away();
    assert!(Kind::ALL.into_iter().all(|kind| desk.notices.is_on(kind)), "all are on to begin with");
    desk.notices.set(Kind::Bake, false).unwrap();
    assert_eq!(desk.job(Kind::Bake, 40, Some(End::Done)).show, []);
    assert_eq!(desk.job(Kind::Share, 40, Some(End::Done)).show.len(), 1);
    desk.notices.set(Kind::Bake, true).unwrap();
    assert_eq!(desk.job(Kind::Bake, 40, Some(End::Done)).show.len(), 1);
}

#[test]
fn what_is_off_is_kept_for_the_next_run() {
    let dir = tempfile::tempdir().unwrap();
    let open = || Notices::with(Kept::at(dir.path(), FILE));
    open().set(Kind::Read, false).unwrap();
    let again = open();
    assert!(!again.is_on(Kind::Read) && again.is_on(Kind::Build));
}

#[test]
fn several_that_ended_are_one_note() {
    let mut desk = Desk::away();
    desk.job(Kind::Bake, 40, Some(End::Done));
    desk.job(Kind::Export, 40, Some(End::Failed));
    desk.notices.front(true);
    assert_eq!(desk.after(1, &[], None).note.as_deref(), Some("2 jobs ended while you were away, and 1 of them failed"));
}

#[test]
fn the_icon_shows_the_job_that_has_run_longest_and_any_job_keeps_the_machine_awake() {
    let mut desk = Desk::away();
    let build = runs("job:1", Kind::Build, Some(0.25));
    let turn = desk.after(0, &[build.clone()], None);
    assert_eq!((turn.progress, turn.awake), (None, true), "it may be over in a moment");
    let turn = desk.after(3, &[runs("job:2", Kind::Bake, None), build], None);
    assert_eq!((turn.progress, turn.awake), (Some(Progress::Share(0.25)), true));
    let turn = desk.after(3, &[runs("job:2", Kind::Bake, None)], None);
    assert_eq!((turn.progress, turn.awake), (Some(Progress::Running), true));
    assert_eq!(desk.after(1, &[], None), Turn::default());
}

#[test]
fn a_pressed_notice_goes_to_the_jobs_and_shows_that_one() {
    let mut app = App::new();
    app.notices.front(false);
    let now = Instant::now();
    app.notices.turn(now, vec![runs("job:7", Kind::Bake, None)], |_| None);
    app.notices.turn(now + Duration::from_secs(40), Vec::new(), |_| Some(End::Failed));
    app.notice_pressed("job:8");
    assert_eq!(app.jobs.focus, None, "it knows no such job");
    app.notice_pressed("job:7");
    assert_eq!(app.jobs.focus.as_deref(), Some("job:7"));
    assert_eq!(app.frame.drawer, Some(crate::app::frame::Drawer::Jobs));
}

#[test]
fn a_notice_is_words_with_no_name_and_no_path() {
    for kind in Kind::ALL {
        for end in [End::Done, End::Failed] {
            let Notice { title, words } = kind.notice(end);
            assert!(!title.is_empty() && !words.is_empty());
            assert!(title.len() <= 40, "{title} is cut on a lock screen");
            assert!(![title, words].iter().any(|w| w.contains(['/', '\\', '{', '~'])), "{title} {words}");
        }
    }
}
