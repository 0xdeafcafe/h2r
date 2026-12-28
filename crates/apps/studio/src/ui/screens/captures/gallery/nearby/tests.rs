use std::path::Path;

use super::*;
use crate::app::App;
use crate::app::films::tests::{write_film, write_png};
use crate::app::films::{Clip, ShotMeta, Sort, clips_file};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button as Mouse, Step};

fn widget(id: &str) -> String {
    format!("pane-captures-list>##{id}")
}

fn row(key: &Key) -> String {
    format!("captures-list>###{}", row_id(key))
}

fn click(h: &mut Headless, app: &mut App, part: String) {
    h.step(app, &Step::Click(part, Mouse::Left)).unwrap();
}

fn gallery(test: impl FnOnce(&mut Headless, &mut App, [Key; 4])) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = Temp::new("captures-nearby");
    let root = dir.0.join("data");
    std::fs::create_dir_all(root.join("films/screenshots")).unwrap();
    let [long, short] = ["long", "short"].map(|name| root.join(format!("films/{name}.h2film")));
    write_film(&long, "lockout", 30 * 120);
    write_film(&short, "ascension", 30 * 60);
    let shot = root.join("films/screenshots/tower.png");
    write_png(&shot, 64, 36, &ShotMeta { map: Some("lockout".into()), ..ShotMeta::default() }.texts());
    boot::theater_ui::adapter::update_clips(&clips_file(&root), |clips| {
        clips.push(Clip { film: "long".into(), from_tick: 30, to_tick: 60, title: "Over the bridge".into() });
    }).unwrap();
    let mut app = App::new();
    app.set_data_root(root.clone());
    app.films.rescan_now(&root);
    app.films.sort = Sort::Longest;
    let clip = Key::of_clip(&app.films.clips[0]);
    app.show_film(&long);
    h.frames(&mut app, 4).unwrap();
    test(&mut h, &mut app, [long.into(), short.into(), shot.into(), clip]);
}

#[test]
fn first_mount_groups_picture_rows_and_keeps_the_library_filters() {
    gallery(|h, app, [long, short, shot, clip]| {
        for (id, _) in HEADS {
            assert!(h.scene.find(&widget(id)).is_ok(), "{id} should be on the first mount");
        }
        let (long_rect, _) = h.scene.find(&row(&long)).unwrap();
        let (short_rect, _) = h.scene.find(&row(&short)).unwrap();
        assert_eq!(short_rect[1] - long_rect[1], crate::ui::kit::card::CHOICE);
        assert!(h.scene.find(&widget(REFRESH)).is_ok());

        app.films.kind = Kind::Shots;
        app.films.only.map = Some("lockout".into());
        app.films.search = "tower".into();
        click(h, app, widget(FIND_ID));
        h.step(app, &Step::Type("ASCENSION".into())).unwrap();
        assert!(h.scene.find(&row(&short)).is_ok());
        for hidden in [long, shot, clip] {
            assert!(h.scene.find(&row(&hidden)).is_err(), "{hidden:?} should be filtered out");
        }
        click(h, app, widget("captures-all"));
        assert_eq!(app.films.kind, Kind::Shots);
        assert_eq!(app.films.only.map.as_deref(), Some("lockout"));
        assert_eq!(app.films.search, "tower");
        assert_eq!(app.films.items().len(), 1);
        assert!(h.scene.find("win:pane-captures-show").is_ok());
    });
}

#[test]
fn a_fold_hides_its_rows_and_keys_open_the_next_film_without_playing() {
    gallery(|h, app, [long, short, _, clip]| {
        let films = widget(HEADS[0].0);
        click(h, app, films.clone());
        assert!(h.scene.find(&row(&long)).is_err());
        assert!(h.scene.find(&row(&clip)).is_ok());
        click(h, app, films);
        assert!(h.scene.find(&row(&long)).is_ok());

        click(h, app, row(&long));
        h.step(app, &Step::Key(K::DownArrow, 1)).unwrap();
        assert_eq!(app.films.selected(), Some(&short));
        h.step(app, &Step::Key(K::Enter, 1)).unwrap();
        let at = app.frame.chain.current().unwrap();
        let crate::app::graph::Address::Other { kind, rest } = &at.address else {
            panic!("expected a film address, got {:?}", at.address);
        };
        assert_eq!(kind, crate::app::films::FILM);
        assert_eq!(Path::new(rest), short.file().unwrap());
        assert!(app.pairing.requests.is_empty());
        let captures = crate::app::shell::Page::Link(crate::app::shell::LinkPage::Films);
        assert_eq!(app.page_title(captures), "Slayer on Ascension");
        app.open_page("home").unwrap();
        assert_eq!(app.page_title(captures), "Slayer on Ascension");
        app.open_films();
        assert_eq!(app.page_title(captures), "Captures");
    });
}

#[test]
fn a_click_inspects_a_clip_and_refresh_starts_a_scan() {
    gallery(|h, app, [_, _, _, clip]| {
        click(h, app, row(&clip));
        assert_eq!(app.films.selected(), Some(&clip));
        assert!(h.scene.find("win:pane-captures-properties").is_ok());
        assert!(app.pairing.requests.is_empty());

        let (_, at) = h.scene.find(&widget(REFRESH)).unwrap();
        h.mouse(at, true);
        h.frames(app, 1).unwrap();
        h.mouse(at, false);
        h.frames(app, 1).unwrap();
        assert!(app.films.scanning());
        assert!(h.scene.find(&row(&clip)).is_ok());
    });
}
