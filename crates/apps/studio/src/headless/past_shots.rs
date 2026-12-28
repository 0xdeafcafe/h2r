//! The History screen (docs/apps/studio/design/history.md) in every state, on
//! an invented history (`ui::screens::history::sample`), at 1440x900 and
//! 1000x700, each one PNG in `<temp>/studio-history-shots/`:
//! `<state>-<w>.png`. Each is checked for what overlaps, is cut or is out of
//! reach.
use super::narrow_pages::checked_to;
use super::*;
use crate::app::past::{Ask, Drawing, Past, Way};
use crate::app::App;
use crate::script::{Button, Step};
use crate::ui::past_sample as sample;

const SIZES: [[f32; 2]; 2] = [[1440.0, 900.0], [1000.0, 700.0]];
/// The page's own windows.
const PAGE: [&str; 2] = ["screen-history", "pane-history"];

fn dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("studio-history-shots");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Draw the page on `past` at both sizes, and look for `parts` on it.
fn state(name: &str, past: impl Fn() -> Past, parts: &[&str], also: impl Fn(&mut Headless, &mut App)) {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else { return };
        let t = crate::app::graph::tests::Temp::new(&format!("past-{name}-{}", size[0]));
        let mut app = App::new();
        app.set_data_root(t.path("data"));
        app.past = past();
        app.open_page("history").unwrap();
        h.frames(&mut app, 4).unwrap();
        also(&mut h, &mut app);
        checked_to(&mut h, &mut app, &dir().join(format!("{name}-{}.png", size[0])), &PAGE, |h| {
            for part in parts {
                assert!(h.scene.find(part).is_ok(), "{name} at {size:?}: no {part}");
            }
        });
    }
}

fn shot(name: &str, past: impl Fn() -> Past, parts: &[&str]) {
    state(name, past, parts, |_, _| {});
}

fn click(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.into(), Button::Left)).unwrap();
    h.frames(app, 3).unwrap();
}

#[test]
fn the_first_time_it_says_what_it_is_for_and_opens_a_level() {
    shot("first", sample::first, &["win:screen-history", "###history-first"]);
}

#[test]
fn a_day_with_the_ground_before_and_after() {
    shot("day-level", || sample::day("hill"), &["win:pane-history-list", "###history-hill", "###history-when", "###history-undo", "###history-look"]);
}

#[test]
fn the_comparison_switch_keeps_the_entry_and_its_values() {
    state("day-beside", || sample::day("hill"), &["###history-compare", "###history-when", "###history-undo"], |h, app| {
        click(h, app, "##history-way-1");
        assert_eq!(app.past.page.way, Way::Beside);
        assert_eq!(app.past.page.picked.as_deref(), Some("hill"));
        assert!(h.scene.find("###history-value-0").is_ok());
        h.step(app, &Step::Key(dear_imgui_rs::Key::Key1, 1)).unwrap();
        h.frames(app, 2).unwrap();
        assert_eq!(app.past.page.way, Way::Line);
        assert!(h.scene.find("###history-compare").is_ok());
    });
}

#[test]
fn a_model_before_and_after() {
    shot("model", || sample::day("rifle"), &["###history-compare", "###history-undo"]);
}

#[test]
fn values_with_their_bars_and_more_than_fit() {
    shot("values", || sample::day("harder"), &["###history-value-0", "###history-values-all"]);
}

#[test]
fn a_texture_near_enough_to_see_its_pixels_side_by_side() {
    let near = || {
        let mut past = sample::day("bricks");
        past.page.way = Way::Beside;
        past
    };
    state("texture", near, &["###history-compare"], |h, app| {
        click(h, app, "##history-nearer");
        click(h, app, "##history-nearer");
    });
}

#[test]
fn a_menu_before_and_after() {
    shot("menu", || sample::day("menu"), &["###history-compare"]);
}

#[test]
fn a_sky_before_and_after() {
    shot("sky", || sample::day("night"), &["###history-compare"]);
}

#[test]
fn a_sound_as_two_waves_that_play() {
    state("sound", || sample::day("sound"), &["##history-waves-play-0", "##history-waves-play-1"], |h, app| {
        click(h, app, "##history-waves-play-1");
        assert_eq!(app.past.asked, Some(Ask::Play(Some((1, 0.0)))));
        app.past.playing = Some((1, 0.4));
    });
}

#[test]
fn a_script_by_its_lines() {
    shot("script", || sample::day("script"), &["###history-columns-0"]);
}

#[test]
fn a_script_in_one_column() {
    state("script-one", || sample::day("script"), &["###history-columns-1"], |h, app| click(h, app, "###history-columns-1"));
}

#[test]
fn months_of_work_with_save_points() {
    shot("months", sample::months, &["###history-when", "###history-hill"]);
}

#[test]
fn what_an_assistant_made_waits_to_be_kept_whole_or_in_part() {
    state("waiting", sample::waiting, &["###history-keep", "###history-undo", "###history-send", "###history-part"], |h, app| {
        click(h, app, "###history-part");
        assert!(app.past.details["outpost"].things[0].left_out, "a part is left out");
        click(h, app, "###history-part");
    });
}

#[test]
fn a_new_thing_says_it_was_not_there() {
    state("waiting-new", sample::waiting, &["###history-compare"], |h, app| {
        if h.scene.find("###history-thing-1").is_ok() {
            click(h, app, "###history-thing-1");
        } else {
            click(h, app, "###history-thing");
            click(h, app, "###menu-history-thing-1");
        }
        assert_eq!(app.past.page.thing, 1, "the added thing is picked");
        let thing = &app.past.details["outpost"].things[app.past.page.thing];
        assert!(matches!(&thing.sides, crate::app::past::Sides::Pictures { before: None, after: Some(_), .. }));
    });
}

#[test]
fn what_is_not_saved_stands_first() {
    shot("unsaved", sample::not_saved, &["###history-keep", "###history-moon"]);
}

#[test]
fn everything_as_it_was_then() {
    state("then", sample::then, &["###history-now", "###history-bring", "###history-only"], |_, app| {
        assert!(app.past.page.then.is_some());
    });
}

#[test]
fn a_clash_is_a_choice_and_not_a_refusal() {
    state("clash", sample::clash, &["###history-clash-0-0", "###history-clash-0-1", "###history-settle"], |h, app| {
        click(h, app, "###history-clash-1-0");
        assert_eq!(app.past.details["rifle"].clashes[1].takes_back, Some(false));
    });
}

#[test]
fn a_search_over_months() {
    shot("search", || sample::found("rifle"), &["##history-find", "###history-harder"]);
}

#[test]
fn a_search_that_finds_nothing_offers_everything() {
    state("search-nothing", || sample::found("warthog"), &["##history-find", "###history-all"], |_, _| {});
}

/// Down goes to the next entry, the strip of time looks at an earlier one,
/// and Escape comes back.
#[test]
fn the_keyboard_goes_through_the_list_and_back_to_now() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer(SIZES[0], 1.0) else { return };
    let mut app = App::new();
    app.past = sample::day("hill");
    app.open_page("history").unwrap();
    h.frames(&mut app, 4).unwrap();
    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::DownArrow, 1)).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert_eq!(app.past.page.picked.as_deref(), Some("night"));
    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::T, 1)).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert_eq!(app.past.page.then.as_deref(), Some("night"));
    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert_eq!(app.past.page.then, None);
}

/// However many entries there are, only those in sight are put on the page,
/// at the start of the list and far along it.
#[test]
fn of_twenty_thousand_entries_only_those_in_sight_are_drawn() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer(SIZES[0], 1.0) else { return };
    let mut app = App::new();
    app.past = sample::thousands();
    app.open_page("history").unwrap();
    for (picked, name) in [("many-0", "thousands"), ("many-15000", "thousands-far")] {
        app.past.pick(Some(picked.into()));
        h.frames(&mut app, 4).unwrap();
        let drawn = h.scene.items.iter().filter(|i| i.label.contains("###history-many-")).count();
        assert!((5..=40).contains(&drawn), "{drawn} entries are drawn at {picked}");
        assert!(h.scene.find(&format!("###history-{picked}")).is_ok(), "{picked} is not in sight");
        h.screenshot(&mut app, 2, &dir().join(format!("{name}-1440.png"))).unwrap();
    }
}

#[test]
fn pictures_on_their_way_have_their_room_and_none_says_why() {
    shot("drawing", || sample::drawn(Drawing::Coming), &["###history-value-0"]);
    shot("no-picture", || sample::drawn(Drawing::Failed("Open a level that has it to see it".into())), &["###history-value-0"]);
}
