//! A run that is kept apart leaves the machine alone. A process of its own:
//! the switch holds for all of one. It fails if one of these goes past
//! `keep_apart` to the system: the file is there and would be opened, and the
//! sign-in would be kept.
use host_shell::{clipboard, files, vault};

#[test]
fn nothing_outside_is_reached_once_kept_apart() {
    host_shell::keep_apart();
    let here = std::env::current_exe().unwrap();
    let why = files::open(&here).unwrap_err();
    if host_shell::can(host_shell::Offer::OpenFile).is_ok() {
        assert!(why.contains("this run"), "{why}");
    }
    assert!(files::reveal(&here).is_err());
    assert!(files::open_link("https://example.com").unwrap_err().contains("this run"));
    assert_eq!((clipboard::count(), clipboard::put(&[]), clipboard::take()), (None, None, None));
    assert!(vault::keep("h2-test-apart", "none", "secret").is_err());
    assert!(vault::find("h2-test-apart").is_err() && vault::has("h2-test-apart").is_err());
    assert_eq!(vault::read("h2-test-apart", "none"), None);
}
