//! Every link of the menus' files has a button in Rust that asks for it,
//! and the other way round (`ui_kit::links`).

use std::collections::BTreeSet;

use crate::ui_kit::links::{LINKS, Link, listed};

fn all() -> Vec<Link> {
    LINKS.into_iter().chain(crate::forge_screens::links::ALL).chain([crate::theater_ui::FILM_LINK]).collect()
}

#[test]
fn a_link_of_a_file_is_one_rust_asks_for_and_none_is_left_out() {
    let rust: BTreeSet<String> = all().iter().map(|l| format!("{} {}", l.from, l.id)).collect();
    let files: BTreeSet<String> = listed().into_iter().collect();
    assert_eq!(rust.len(), all().len(), "a button is named once");
    assert_eq!(rust, files);
    let bad: Vec<String> = all().iter().filter_map(Link::wrong).collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn a_film_still_opens_its_page() {
    assert_eq!(crate::theater_ui::FILM_LINK.to(), "theater.film");
}
